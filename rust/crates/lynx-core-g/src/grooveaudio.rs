//! Live's groove pool on audio clips: extract a groove from a clip's attacks and commit it as warp markers.
//! Port of `core/GrooveAudio.h` (round 190kc, 0.1.30).
//!
//! Header-only in the C++ (the message thread: Extract, Commit), not on the audio thread. LYNX finds an audio
//! clip's attacks as the audio editor's Quantize audio does (`clipwarp::attacks`); each attack is a "note" of the
//! clip at its place, its level the attack's peak.
//!
//! `clipwarp::attacks` / `fileSeconds` are ported in `lynx-engine-g`, which this crate does not depend on, so the
//! few lines are repeated here (as `samplerpage` repeats `CopyName`'s helpers): the mono mix of `leftData` /
//! `rightData` fed to `lynx-engine`'s `detect_attacks` at 6 dB. The `WarpEdit` marker arithmetic `commit` needs
//! (`beatAt`, `ensureMarkers`, `addMarker`, `moveMarker`, `syncLength`) is likewise repeated from `core/WarpEdit.h`
//! with its constants; both copies in `lynx-ui-b` (`warp`) and `lynx-engine-g` (`warp_edit`) do the same. The
//! groove pool itself (`extract`, `apply`, `randomBits`, `ofClip`) is `lynx-core`'s `song::groove`.

use lynx_core::song::clip::ClipKind;
use lynx_core::song::groove;
use lynx_core::song::meter::PPQ;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::{ClipGrid, Groove, GrooveBase};
use lynx_core::song::{Clip, Note, SamplerSettings, Song, WarpPoint};
use lynx_engine::time_stretch::{detect_attacks, SampleData};

/// One attack of an audio clip, as a groove note: its place in the file and in the clip, its level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub seconds: f64, // in the file
    pub tick: i64,    // from the clip's start (its playing portion)
    pub level: f32,   // the attack's peak, the loudest attack of the clip = 1
}

// ---- the WarpEdit.h pieces commit uses (see the module note) ----

const MIN_BEAT_GAP: f64 = 1.0 / 64.0; // markers stay at least a 64th of a beat apart
const MIN_SECOND_GAP: f64 = 0.001;

/// The content beat at file time `seconds` (straight beyond the end markers).
fn beat_at(w: &[WarpPoint], seconds: f64) -> f64 {
    if w.len() < 2 {
        return seconds;
    }
    let mut i = 1;
    while i + 1 < w.len() && seconds > w[i].seconds {
        i += 1;
    }
    let (a, b) = (w[i - 1], w[i]);
    a.beats + (seconds - a.seconds) * (b.beats - a.beats) / (b.seconds - a.seconds).max(1.0e-12)
}

/// Markers to edit: the existing ones, or the start and the end of a file at the channel's tempo.
/// Returns false for no file length.
fn ensure_markers(s: &mut SamplerSettings, file_seconds: f64, bpm: f64) -> bool {
    if !(file_seconds > 0.0) {
        return false;
    }
    if s.warp.len() >= 2 {
        return true;
    }
    let beats = if s.stretch_beats > 0.0 { s.stretch_beats as f64 } else { file_seconds * bpm.max(1.0) / 60.0 };
    s.warp = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: file_seconds, beats }];
    s.stretch_beats = beats as f32;
    s.keep_pitch = true;
    true
}

/// `stretchBeats` follows the markers: the beat at the file's end (0 = the last marker's beat).
fn sync_length(s: &mut SamplerSettings, file_seconds: f64) {
    if s.warp.len() >= 2 {
        s.stretch_beats = (if file_seconds > 0.0 {
            beat_at(&s.warp, file_seconds) - beat_at(&s.warp, 0.0)
        } else {
            s.warp.last().unwrap().beats
        })
        .max(MIN_BEAT_GAP) as f32;
    }
}

/// A marker at file time `seconds`, on the beat it plays on now. Returns its index, or -1 (too close to another).
fn add_marker(s: &mut SamplerSettings, seconds: f64) -> i32 {
    if s.warp.len() < 2
        || seconds <= s.warp[0].seconds + MIN_SECOND_GAP
        || seconds >= s.warp.last().unwrap().seconds - MIN_SECOND_GAP
    {
        return -1;
    }
    let at = s.warp.partition_point(|p| p.seconds < seconds);
    if (s.warp[at].seconds - seconds).abs() < MIN_SECOND_GAP
        || (s.warp[at - 1].seconds - seconds).abs() < MIN_SECOND_GAP
    {
        return -1;
    }
    let beats = beat_at(&s.warp, seconds);
    s.warp.insert(at, WarpPoint { seconds, beats });
    at as i32
}

/// Marker `index` moved to beat `beats`, kept between its neighbours; the start never moves.
fn move_marker(s: &mut SamplerSettings, index: i32, beats: f64, file_seconds: f64) -> f64 {
    if index <= 0 || index as usize >= s.warp.len() {
        return if index == 0 { s.warp.first().map(|p| p.beats).unwrap_or(0.0) } else { 0.0 };
    }
    let i = index as usize;
    let lo = s.warp[i - 1].beats + MIN_BEAT_GAP;
    let hi = if i + 1 < s.warp.len() { s.warp[i + 1].beats - MIN_BEAT_GAP } else { 1.0e6 };
    let m = &mut s.warp[i];
    m.beats = beats.clamp(lo, hi.max(lo));
    let got = m.beats;
    sync_length(s, file_seconds);
    got
}

// ---- clipwarp::attacks / fileSeconds (see the module note) ----

/// The file's length in seconds (0 without a rate).
pub fn file_seconds(sample: &SampleData) -> f64 {
    if sample.sample_rate > 0.0 { sample.frames() as f64 / sample.sample_rate } else { 0.0 }
}

/// The attacks of the file (seconds), as the audio editor finds them for Quantize audio.
pub fn attacks(sample: &SampleData) -> Vec<f64> {
    let frames = sample.frames();
    if frames == 0 || !(sample.sample_rate > 0.0) {
        return Vec::new();
    }
    let mut mono = sample.left.clone();
    if sample.is_stereo() {
        for i in 0..mono.len() {
            mono[i] = 0.5 * (mono[i] + sample.right[i]);
        }
    }
    detect_attacks(&mono, sample.sample_rate, 6.0).into_iter().map(|a| a as f64 / sample.sample_rate).collect()
}

// ---- launcher::clipAt / settingsAt, as ClipLauncher.cpp's clipIndexAt has them ----
// (`lynx-core`'s `groove::clip_at` follows the empty-slot stop marker instead: `length <= 0`.)

fn clip_index_at(grid: &ClipGrid, track: i32, scene: i32) -> Option<usize> {
    grid.clips.iter().position(|c| {
        c.track == track
            && c.length > 0
            && c.grid_slot >= 0
            && (c.grid_slot as usize) < grid.slots.len()
            && grid.slots[c.grid_slot as usize].scene == scene
    })
}

fn settings_groove_clear(grid: &mut ClipGrid, track: i32, scene: i32) {
    if let Some(i) = clip_index_at(grid, track, scene) {
        let slot = grid.clips[i].grid_slot;
        if slot >= 0 && (slot as usize) < grid.slots.len() {
            grid.slots[slot as usize].groove = 0;
        }
    }
}

// ---- GrooveAudio.h ----

/// The beats of the file at `seconds`: the channel's warp markers when it is warped, else the file at `bpm`.
pub fn content_beat(s: &SamplerSettings, seconds: f64, bpm: f64) -> f64 {
    if s.keep_pitch && s.warp.len() >= 2 {
        return beat_at(&s.warp, seconds) - beat_at(&s.warp, 0.0);
    }
    seconds * bpm.max(1.0) / 60.0
}

/// The attacks in the clip's playing portion, in order.
pub fn hits_of(song: &Song, clip: &Clip, sample: &SampleData) -> Vec<Hit> {
    let mut out = Vec::new();
    if clip.kind != ClipKind::Audio
        || clip.channel < 0
        || clip.channel as usize >= song.channels.len()
        || clip.length <= 0
        || !(sample.sample_rate > 0.0)
    {
        return out;
    }
    let s = &song.channels[clip.channel as usize].sampler;
    let stretch = clip.stretch.clamp(0.01, 100.0);
    let mut loudest = 0.0f32;
    let left = sample.left_data();
    // (the left channel again for a mono file)
    let right: &[f32] = if sample.is_stereo() { sample.right_data() } else { sample.left_data() };
    let frames = sample.frames() as usize;
    for t in attacks(sample) {
        let tick = (content_beat(s, t, song.bpm) * PPQ as f64 * stretch
            - (clip.offset as f64 + clip.offset_fraction as f64))
            .round() as i64;
        if tick < 0 || tick >= clip.length {
            continue;
        }
        // the attack's level: its peak in the 30 ms after it
        let from = (t * sample.sample_rate).max(0.0) as usize;
        let to = (from + (0.03 * sample.sample_rate) as usize).min(frames);
        let mut peak = 0.0f32;
        for i in from..to {
            peak = peak.max(left[i].abs()).max(right[i].abs());
        }
        out.push(Hit { seconds: t, tick, level: peak });
        loudest = loudest.max(peak);
    }
    for h in &mut out {
        h.level = if loudest > 0.0 { (h.level / loudest).clamp(1.0 / 127.0, 1.0) } else { 1.0 };
    }
    out
}

/// Extract Groove from an audio clip: one point per occupied Base slot (the loudest attack's place and level), over
/// the clip's length, as from a MIDI clip's notes (`groove::extract`).
pub fn extract(song: &Song, clip: &Clip, sample: &SampleData, base: GrooveBase, name: &str) -> Groove {
    let mut hits = Pattern::default();
    for h in hits_of(song, clip, sample) {
        let mut n = Note::default();
        n.start = h.tick;
        n.velocity = h.level;
        hits.notes.push(n);
    }
    groove::extract(&hits, clip.length, base, name)
}

/// Commit on the audio clip of grid slot (track, scene): a warp marker at each attack in its playing portion, on the
/// beat the groove plays it on (timing, quantise and the random part as of pass 0, the way MIDI notes are committed);
/// the groove leaves the slot. The channel gets its own copy first when other clips play it, so they keep their
/// timing. A clip that was not warped is warped from here on (Live: grooves need Warp). Returns the markers placed;
/// -1 when the slot has no audio clip with a groove.
pub fn commit(song: &mut Song, track: i32, scene: i32, sample: &SampleData) -> i32 {
    let Some(grid) = &song.clip_grid else { return -1 };
    let Some(found) = clip_index_at(grid, track, scene) else { return -1 };
    let found_clip = grid.clips[found].clone();
    if found_clip.kind != ClipKind::Audio
        || found_clip.channel < 0
        || found_clip.channel as usize >= song.channels.len()
    {
        return -1;
    }
    let Some(g) = groove::of_clip(song, &found_clip).cloned() else { return -1 };
    let hits = hits_of(song, &found_clip, sample);
    let channel = found_clip.channel;
    // the channel to write: its own, or a copy when another clip (grid or arrangement) plays it
    let mut uses = 0;
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.kind == ClipKind::Audio && c.channel == channel {
                uses += 1;
            }
        }
    });
    let mut clip_index = found;
    let write_channel = if uses > 1 {
        let mut copy = song.channels[channel as usize].clone();
        copy.name += " (groove)";
        song.channels.push(copy);
        let new_channel = song.channels.len() as i32 - 1;
        // (the vector of channels grew; the grid's clips did not move) — the C++ re-find takes the last match
        let Some(grid) = song.clip_grid.as_ref() else { return -1 };
        let mut at = None;
        for (i, c) in grid.clips.iter().enumerate() {
            if c.track == track
                && c.grid_slot >= 0
                && (c.grid_slot as usize) < grid.slots.len()
                && grid.slots[c.grid_slot as usize].scene == scene
            {
                at = Some(i);
            }
        }
        let Some(i) = at else { return -1 };
        clip_index = i;
        song.clip_grid.as_mut().unwrap().clips[i].channel = new_channel;
        new_channel
    } else {
        channel
    };
    let clip = song.clip_grid.as_ref().unwrap().clips[clip_index].clone();
    let seconds = file_seconds(sample);
    let bpm = song.bpm;
    let amount = song.grooves.amount;
    let seed = song.chance_seed;
    let stretch = clip.stretch.clamp(0.01, 100.0);
    let offset = clip.offset as f64 + clip.offset_fraction as f64;
    let s = &mut song.channels[write_channel as usize].sampler;
    if !ensure_markers(s, seconds, bpm) {
        return -1;
    }
    s.keep_pitch = true;
    let b0 = beat_at(&s.warp, 0.0);
    let mut placed = 0;
    for (i, hit) in hits.iter().enumerate() {
        let played = groove::apply(&g, amount, hit.tick, hit.level, groove::random_bits(seed, i, 0));
        let beat = b0 + (played.start as f64 + offset) / (PPQ as f64 * stretch);
        let index = add_marker(s, hit.seconds);
        if index < 0 {
            continue;
        }
        move_marker(s, index, beat, seconds);
        placed += 1;
    }
    sync_length(s, seconds);
    if let Some(grid) = &mut song.clip_grid {
        settings_groove_clear(grid, track, scene);
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::{ChannelDef, InstrumentKind};
    use lynx_core::song::project::{ClipGridSlot, GroovePoint};

    const RATE: f64 = 44100.0;

    /// Two bursts (0.25 s loud, 0.75 s half as loud) in two seconds of audio, as in `lynx-engine`'s
    /// `detect_attacks_finds_clicks`.
    fn bursts(stereo: bool) -> SampleData {
        let mut left = vec![0.0f32; 2 * RATE as usize];
        for (at, amp) in [(11025usize, 0.8f32), (33075, 0.4)] {
            for i in 0..2000 {
                left[at + i] += amp * (-(i as f32) / 300.0).exp() * (0.3 * i as f32).sin();
            }
        }
        let mut d = SampleData::default();
        d.sample_rate = RATE;
        d.right = if stereo { left.clone() } else { Vec::new() };
        d.left = left;
        d
    }

    /// One audio channel and a grid audio clip of `length` ticks on it; 120 bpm, so a second is 1920 ticks.
    fn song_with_grid_clip(length: i64) -> Song {
        let mut song = Song::default();
        song.bpm = 120.0;
        let mut ch = ChannelDef::default();
        ch.instrument = InstrumentKind::AudioClip;
        ch.name = "Loop".to_string();
        song.channels.push(ch);
        let mut slot = ClipGridSlot::default();
        slot.scene = 0;
        let mut clip = Clip::default();
        clip.kind = ClipKind::Audio;
        clip.channel = 0;
        clip.track = 0;
        clip.length = length;
        clip.grid_slot = 0;
        clip.stretch = 1.0;
        song.clip_grid = Some(ClipGrid { clips: vec![clip], slots: vec![slot], ..Default::default() });
        song
    }

    fn grid_clip(song: &Song) -> Clip {
        song.clip_grid.as_ref().unwrap().clips[0].clone()
    }

    // GrooveAudio.h contentBeat: the warp path only with keepPitch and two markers, and bpm clamped to 1.
    #[test]
    fn content_beat_edges() {
        let mut s = SamplerSettings::default();
        assert_eq!(content_beat(&s, 2.0, 120.0), 4.0);
        assert_eq!(content_beat(&s, 2.0, -5.0), 2.0 / 60.0); // bpm < 1 counts as 1
        s.keep_pitch = true;
        s.warp = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 1.0, beats: 2.0 }];
        assert_eq!(content_beat(&s, 0.5, 120.0), 1.0); // warped: half a second is one beat
        s.warp.truncate(1);
        assert_eq!(content_beat(&s, 1.0, 60.0), 1.0); // one marker: the file at bpm
    }

    #[test]
    fn hits_of_finds_the_attacks_in_the_playing_portion() {
        // 2 s at 120 bpm = 3840 ticks; the bursts sit at ticks 480 and 1440
        let song = song_with_grid_clip(3840);
        let clip = grid_clip(&song);
        for stereo in [false, true] {
            let hits = hits_of(&song, &clip, &bursts(stereo));
            assert_eq!(hits.len(), 2, "stereo={stereo}");
            assert!((hits[0].tick - 480).abs() <= 20, "tick {}", hits[0].tick);
            assert!((hits[1].tick - 1440).abs() <= 20, "tick {}", hits[1].tick);
            assert_eq!(hits[0].level, 1.0); // the loudest attack of the clip = 1
            assert!((hits[1].level - 0.5).abs() < 0.05, "level {}", hits[1].level);
        }

        // an offset drops the attacks before the playing portion and shifts the rest
        let mut song = song_with_grid_clip(3840);
        song.clip_grid.as_mut().unwrap().clips[0].offset = 960; // half a second in
        let hits = hits_of(&song, &grid_clip(&song), &bursts(false));
        assert_eq!(hits.len(), 1);
        assert!((hits[0].tick - 480).abs() <= 20, "tick {}", hits[0].tick);

        // stretch scales the tick
        let mut song = song_with_grid_clip(3840);
        song.clip_grid.as_mut().unwrap().clips[0].stretch = 2.0;
        let hits = hits_of(&song, &grid_clip(&song), &bursts(false));
        assert!((hits[0].tick - 960).abs() <= 40, "tick {}", hits[0].tick);
    }

    #[test]
    fn hits_of_guards() {
        let song = song_with_grid_clip(3840);
        let mut clip = grid_clip(&song);
        clip.kind = ClipKind::Pattern;
        assert!(hits_of(&song, &clip, &bursts(false)).is_empty());
        let mut clip = grid_clip(&song);
        clip.channel = 9;
        assert!(hits_of(&song, &clip, &bursts(false)).is_empty());
        let mut clip = grid_clip(&song);
        clip.length = 0;
        assert!(hits_of(&song, &clip, &bursts(false)).is_empty());
        let clip = grid_clip(&song);
        let mut silent = SampleData::default();
        silent.sample_rate = RATE;
        silent.left = vec![0.0; 1024];
        assert!(hits_of(&song, &clip, &silent).is_empty());
        // no rate: no hits (and file_seconds 0)
        let mut no_rate = bursts(false);
        no_rate.sample_rate = 0.0;
        assert!(hits_of(&song, &clip, &no_rate).is_empty());
        assert_eq!(file_seconds(&no_rate), 0.0);
        assert_eq!(file_seconds(&bursts(false)), 2.0);
    }

    #[test]
    fn extract_makes_one_point_per_occupied_slot() {
        let song = song_with_grid_clip(3840);
        let clip = grid_clip(&song);
        let g = extract(&song, &clip, &bursts(false), GrooveBase::Sixteenth, "From audio");
        assert_eq!(g.name, "From audio");
        assert_eq!(g.base, GrooveBase::Sixteenth);
        assert_eq!(g.length, 3840);
        assert_eq!(g.points.len(), 2);
        let near = |p: &GroovePoint, tick: i64| (p.tick - tick).abs() <= 20;
        assert!(near(&g.points[0], 480), "point {:?}", g.points[0]);
        assert!(near(&g.points[1], 1440), "point {:?}", g.points[1]);
        assert_eq!(g.points[0].velocity, 1.0);
        assert!((g.points[1].velocity - 0.5).abs() < 0.05, "velocity {}", g.points[1].velocity);
        // a clip with no attacks extracts an empty groove
        let mut silent = SampleData::default();
        silent.sample_rate = RATE;
        silent.left = vec![0.0; 2048];
        assert!(extract(&song, &clip, &silent, GrooveBase::Sixteenth, "None").points.is_empty());
    }

    fn groove_on_slot(song: &mut Song) {
        let mut g = Groove::default();
        g.name = "Late".to_string();
        g.base = GrooveBase::Sixteenth;
        g.length = 3840;
        g.timing = 1.0;
        g.points = vec![GroovePoint { tick: 480, velocity: 1.0 }, GroovePoint { tick: 1440, velocity: 0.5 }];
        let id = groove::add(&mut song.grooves, g);
        song.clip_grid.as_mut().unwrap().slots[0].groove = id;
    }

    #[test]
    fn commit_places_warp_markers_and_clears_the_slot_groove() {
        let mut song = song_with_grid_clip(3840);
        groove_on_slot(&mut song);
        let placed = commit(&mut song, 0, 0, &bursts(false));
        assert!(placed > 0, "placed {placed}");
        let s = &song.channels[0].sampler;
        assert!(s.keep_pitch); // a clip that was not warped is warped from here on
        assert_eq!(s.warp.len() as i32, 2 + placed);
        assert_eq!(song.clip_grid.as_ref().unwrap().slots[0].groove, 0);
        // committing again: the slot has no groove any more
        assert_eq!(commit(&mut song, 0, 0, &bursts(false)), -1);
    }

    #[test]
    fn commit_copies_a_shared_channel_first() {
        let mut song = song_with_grid_clip(3840);
        groove_on_slot(&mut song);
        // a Playlist clip plays the same channel: the grid clip must get its own copy
        let mut other = Clip::default();
        other.kind = ClipKind::Audio;
        other.channel = 0;
        other.length = 3840;
        song.playlist.push(other);
        let placed = commit(&mut song, 0, 0, &bursts(false));
        assert!(placed > 0);
        assert_eq!(song.channels.len(), 2);
        assert_eq!(song.channels[1].name, "Loop (groove)");
        assert_eq!(grid_clip(&song).channel, 1);
        assert!(song.channels[0].sampler.warp.is_empty()); // the other clip keeps its timing
        assert!(!song.channels[1].sampler.warp.is_empty());
    }

    #[test]
    fn commit_guards() {
        // no grid at all
        let mut song = song_with_grid_clip(3840);
        song.clip_grid = None;
        assert_eq!(commit(&mut song, 0, 0, &bursts(false)), -1);
        // an empty slot / a pattern clip / a clip with no groove
        let mut song = song_with_grid_clip(3840);
        assert_eq!(commit(&mut song, 3, 0, &bursts(false)), -1);
        assert_eq!(commit(&mut song, 0, 7, &bursts(false)), -1);
        assert_eq!(commit(&mut song, 0, 0, &bursts(false)), -1); // no groove on the slot
        song.clip_grid.as_mut().unwrap().clips[0].kind = ClipKind::Pattern;
        groove_on_slot(&mut song);
        assert_eq!(commit(&mut song, 0, 0, &bursts(false)), -1);
        // a file with no length: ensureMarkers refuses, -1, and the groove stays on the slot
        let mut song = song_with_grid_clip(3840);
        groove_on_slot(&mut song);
        let mut no_rate = bursts(false);
        no_rate.sample_rate = 0.0;
        assert_eq!(commit(&mut song, 0, 0, &no_rate), -1);
        assert_ne!(song.clip_grid.as_ref().unwrap().slots[0].groove, 0);
    }
}
