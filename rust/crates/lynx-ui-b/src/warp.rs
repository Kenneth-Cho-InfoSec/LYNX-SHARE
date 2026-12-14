//! Port of `src/core/WarpEdit.h` and `src/core/WarpTools.h`: editing a channel's warp markers (the Playlist's marker
//! drags and the audio editor's Warp markers mode) and Live's warp commands. The markers map a file's seconds to
//! content beats (`SamplerSettings::warp`); the JUCE editor stays the host. The offline stretcher (the map that bends)
//! is `lynx-engine`'s; this crate keeps the marker arithmetic.

use lynx_core::song::channel::SamplerSettings;
use lynx_core::song::clipops::make_audio_unique;
use lynx_core::song::meter::PPQ;
use lynx_core::song::values::WarpPoint;
use lynx_core::song::{Clip, ClipKind, Song};

pub const MIN_BEAT_GAP: f64 = 1.0 / 64.0; // markers stay at least a 64th of a beat apart
pub const MIN_SECOND_GAP: f64 = 0.001;

/// The content beat at file time `seconds` (straight beyond the end markers).
pub fn beat_at(w: &[WarpPoint], seconds: f64) -> f64 {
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

/// The file time played at content beat `beats` (the inverse of `beat_at`).
pub fn seconds_at(w: &[WarpPoint], beats: f64) -> f64 {
    if w.len() < 2 {
        return beats;
    }
    let mut i = 1;
    while i + 1 < w.len() && beats > w[i].beats {
        i += 1;
    }
    let (a, b) = (w[i - 1], w[i]);
    a.seconds + (beats - a.beats) * (b.seconds - a.seconds) / (b.beats - a.beats).max(1.0e-12)
}

/// Whether the markers bend the tempo (the C++ test is the stretcher's map being non-empty): an interior marker off
/// the straight line between the ends.
pub fn markers_bend(w: &[WarpPoint], file_seconds: f64) -> bool {
    if w.len() < 2 || !(file_seconds > 0.0) {
        return false;
    }
    let (b0, b1) = (w[0].beats, beat_at(w, file_seconds));
    w.iter().any(|p| {
        p.seconds > 0.0
            && p.seconds < file_seconds
            && (p.beats - (b0 + (b1 - b0) * p.seconds / file_seconds)).abs() > 1.0e-9
    })
}

/// Markers to edit: the existing ones, or the start and the end of a file at the channel's tempo.
pub fn ensure_markers(s: &mut SamplerSettings, file_seconds: f64, bpm: f64) -> bool {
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
pub fn sync_length(s: &mut SamplerSettings, file_seconds: f64) {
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
pub fn add_marker(s: &mut SamplerSettings, seconds: f64) -> i32 {
    if s.warp.len() < 2 || seconds <= s.warp[0].seconds + MIN_SECOND_GAP || seconds >= s.warp.last().unwrap().seconds - MIN_SECOND_GAP {
        return -1;
    }
    let at = s.warp.partition_point(|p| p.seconds < seconds);
    if (s.warp[at].seconds - seconds).abs() < MIN_SECOND_GAP || (s.warp[at - 1].seconds - seconds).abs() < MIN_SECOND_GAP {
        return -1;
    }
    let beats = beat_at(&s.warp, seconds);
    s.warp.insert(at, WarpPoint { seconds, beats });
    at as i32
}

/// Marker `index` moved to beat `beats`, kept between its neighbours; the start never moves.
pub fn move_marker(s: &mut SamplerSettings, index: i32, beats: f64, file_seconds: f64) -> f64 {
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

/// Marker `index` removed (not the start or the end).
pub fn remove_marker(s: &mut SamplerSettings, index: i32) -> bool {
    if index <= 0 || index + 1 >= s.warp.len() as i32 {
        return false;
    }
    s.warp.remove(index as usize);
    true
}

/// All markers between the start and the end removed: one tempo again.
pub fn clear_markers(s: &mut SamplerSettings) {
    if s.warp.len() > 2 {
        s.warp = vec![s.warp[0], *s.warp.last().unwrap()];
    }
}

/// The markers as the channel plays them: content beats scaled so the file fills `stretchBeats` from beat 0. Empty
/// unless they bend the tempo.
pub fn played_markers(s: &SamplerSettings, file_seconds: f64) -> Vec<WarpPoint> {
    if !s.keep_pitch || s.stretch_beats <= 0.0 || s.warp.len() < 3 || !(file_seconds > 0.0) || !markers_bend(&s.warp, file_seconds) {
        return Vec::new();
    }
    let (b0, b1) = (beat_at(&s.warp, 0.0), beat_at(&s.warp, file_seconds));
    if !(b1 > b0) {
        return Vec::new();
    }
    let scale = s.stretch_beats as f64 / (b1 - b0);
    s.warp.iter().map(|p| WarpPoint { seconds: p.seconds, beats: (p.beats - b0) * scale }).collect()
}

/// The markers to show and edit on a Playlist clip: `played_markers`, or the same normalisation when they keep one
/// tempo. Empty when the channel is not warped.
pub fn editable_markers(s: &SamplerSettings, file_seconds: f64) -> Vec<WarpPoint> {
    let played = played_markers(s, file_seconds);
    if !played.is_empty() {
        return played;
    }
    if !s.keep_pitch || s.stretch_beats <= 0.0 || s.warp.len() < 2 || !(file_seconds > 0.0) {
        return Vec::new();
    }
    let (b0, b1) = (beat_at(&s.warp, 0.0), beat_at(&s.warp, file_seconds));
    if !(b1 > b0) {
        return Vec::new();
    }
    let scale = s.stretch_beats as f64 / (b1 - b0);
    s.warp.iter().map(|p| WarpPoint { seconds: p.seconds, beats: (p.beats - b0) * scale }).collect()
}

/// The Playlist tick where content beat `beats` of audio clip `c` plays (the clip's own stretch included).
pub fn clip_tick_of_beat(c: &Clip, beats: f64) -> f64 {
    c.start as f64 - (c.offset as f64 + c.offset_fraction as f64) + beats * PPQ as f64 * (c.stretch as f64).clamp(0.01, 100.0)
}

/// The channel to edit for audio clip `clip`: its own, or a copy when other clips play that channel too.
pub fn channel_for_clip_edit(song: &mut Song, clip: i32) -> i32 {
    if clip < 0 || clip as usize >= song.playlist.size() || song.playlist[clip as usize].kind != ClipKind::Audio {
        return -1;
    }
    let channel = song.playlist[clip as usize].channel;
    let shared = song.playlist.iter().filter(|c| c.kind == ClipKind::Audio && c.channel == channel).count();
    if shared > 1 { make_audio_unique(song, &[clip]) } else { channel }
}

// --- WarpTools ---

/// The segment (index of its left marker) that holds file time `seconds`.
pub fn segment_at(w: &[WarpPoint], seconds: f64) -> i32 {
    if w.len() < 2 {
        return -1;
    }
    let mut i = 0;
    while i + 2 < w.len() as i32 && seconds >= w[i as usize + 1].seconds {
        i += 1;
    }
    i
}

/// The tempo the audio of segment `index` is taken to have (beats per minute of file time); 0 without markers.
pub fn segment_bpm(w: &[WarpPoint], index: i32) -> f64 {
    if w.len() < 2 {
        return 0.0;
    }
    let i = index.clamp(0, w.len() as i32 - 2) as usize;
    let seconds = w[i + 1].seconds - w[i].seconds;
    if seconds > 0.0 { 60.0 * (w[i + 1].beats - w[i].beats) / seconds } else { 0.0 }
}

/// Segment `index` set to `bpm`: the markers after it keep their own tempos.
pub fn set_segment_bpm(s: &mut SamplerSettings, index: i32, bpm: f64) -> bool {
    if s.warp.len() < 2 || index < 0 || index + 1 >= s.warp.len() as i32 || !(bpm > 0.0) {
        return false;
    }
    let i = index as usize;
    let beats = ((s.warp[i + 1].seconds - s.warp[i].seconds) * bpm / 60.0).max(MIN_BEAT_GAP);
    let shift = s.warp[i].beats + beats - s.warp[i + 1].beats;
    for k in i + 1..s.warp.len() {
        s.warp[k].beats += shift;
    }
    true
}

/// Live's ×2 and ÷2: every marker's beat is scaled (beat 0 stays).
pub fn scale_tempo(s: &mut SamplerSettings, factor: f64) -> bool {
    if s.warp.len() < 2 || !(factor > 0.0) {
        return false;
    }
    for m in &mut s.warp {
        m.beats *= factor;
    }
    true
}

/// The clip's length, offset and fades scaled as its markers were.
pub fn scale_clip(c: &mut Clip, factor: f64) {
    if !(factor > 0.0) {
        return;
    }
    c.length = ((c.length as f64 * factor).round() as i64).max(1);
    let exact = (c.offset as f64 + c.offset_fraction as f64) * factor;
    let whole = (exact + 0.5).floor();
    c.offset = (whole as i64).max(0);
    c.offset_fraction = if c.offset > 0 { (exact - whole) as f32 } else { 0.0 };
    c.fade_in = c.fade_in.min(c.length);
    c.fade_out = c.fade_out.min(c.length - c.fade_in);
}

/// A plain marker drag's beat: the beat the pointer's place played on before the drag.
pub fn stretch_drag_beat(before: &[WarpPoint], pointer_seconds: f64) -> f64 {
    beat_at(before, pointer_seconds)
}

/// Shift + drag: the marker keeps its beat, the audio under it slides.
pub fn slide_marker(s: &mut SamplerSettings, index: i32, seconds: f64) -> bool {
    if index <= 0 || index as usize >= s.warp.len() {
        return false;
    }
    let i = index as usize;
    let lo = s.warp[i - 1].seconds + MIN_SECOND_GAP;
    let hi = if i + 1 < s.warp.len() { s.warp[i + 1].seconds - MIN_SECOND_GAP } else { 1.0e9 };
    s.warp[i].seconds = seconds.clamp(lo, hi.max(lo));
    true
}

/// "Set 1.1.1 Here": the audio at `seconds` becomes beat 0. Returns the shift in beats.
pub fn set_one_one_one(s: &mut SamplerSettings, seconds: f64) -> f64 {
    if s.warp.len() < 2 {
        return 0.0;
    }
    let shift = beat_at(&s.warp, seconds);
    for m in &mut s.warp {
        m.beats -= shift;
    }
    shift
}

/// Where content beat 0 plays, in beats from the file's start as the channel plays it.
pub fn played_beat_of_zero(s: &SamplerSettings, file_seconds: f64) -> f64 {
    if s.warp.len() < 2 || !(file_seconds > 0.0) {
        return 0.0;
    }
    let (b0, b1) = (beat_at(&s.warp, 0.0), beat_at(&s.warp, file_seconds));
    if !(b1 > b0) {
        return 0.0;
    }
    let scale = if s.stretch_beats > 0.0 { s.stretch_beats as f64 / (b1 - b0) } else { 1.0 };
    -b0 * scale
}

/// The markers up to `seconds` and one at `seconds` on the beat it plays on now.
pub fn head_up_to(w: &[WarpPoint], seconds: f64) -> Vec<WarpPoint> {
    let mut head: Vec<WarpPoint> = w.iter().copied().filter(|m| m.seconds < seconds - MIN_SECOND_GAP).collect();
    head.push(WarpPoint { seconds, beats: beat_at(w, seconds) });
    head
}

/// "Warp <tempo> BPM From Here": the markers after `seconds` go; from there the audio runs at `bpm`.
pub fn warp_tempo_from_here(s: &mut SamplerSettings, seconds: f64, file_seconds: f64, bpm: f64) -> bool {
    if s.warp.len() < 2 || !(bpm > 0.0) || seconds < 0.0 || !(file_seconds > seconds + MIN_SECOND_GAP) {
        return false;
    }
    let mut out = head_up_to(&s.warp, seconds);
    out.push(WarpPoint { seconds: file_seconds, beats: out.last().unwrap().beats + (file_seconds - seconds) * bpm / 60.0 });
    s.warp = out;
    true
}

/// "Warp From Here" and its variants: the markers after `seconds` are replaced by an analysis `tail`.
pub fn warp_tail_from_here(s: &mut SamplerSettings, seconds: f64, file_seconds: f64, tail: &[WarpPoint]) -> bool {
    if s.warp.len() < 2 || tail.len() < 2 || seconds < 0.0 || !(file_seconds > seconds + MIN_SECOND_GAP) {
        return false;
    }
    let mut out = head_up_to(&s.warp, seconds);
    let here = out.last().unwrap().beats;
    let zero = beat_at(tail, 0.0);
    for m in tail {
        let p = WarpPoint { seconds: seconds + m.seconds, beats: here + (m.beats - zero) };
        let last = *out.last().unwrap();
        if p.seconds > last.seconds + MIN_SECOND_GAP
            && p.beats > last.beats + MIN_BEAT_GAP
            && p.seconds <= file_seconds + MIN_SECOND_GAP
        {
            out.push(p);
        }
    }
    if out.len() < 2 || out.last().unwrap().seconds < seconds + MIN_SECOND_GAP * 2.0 {
        return false;
    }
    s.warp = out;
    true
}

/// The bars "Warp as N-Bar Loop" offers for a file: whole bars, a power of two, nearest its length at the song tempo.
pub fn loop_bars(file_seconds: f64, song_bpm: f64, beats_per_bar: f64) -> f64 {
    let bar = beats_per_bar.max(1.0) * 60.0 / song_bpm.clamp(10.0, 999.0);
    (file_seconds / bar).max(1.0e-9).log2().round().max(0.0).exp2()
}

/// "Warp as N-Bar Loop": one tempo, the whole file lasts `beats`.
pub fn warp_as_loop(s: &mut SamplerSettings, file_seconds: f64, beats: f64) -> bool {
    if !(file_seconds > 0.0) || !(beats > 0.0) {
        return false;
    }
    s.warp = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: file_seconds, beats }];
    s.keep_pitch = true;
    true
}

/// Markers at each of `seconds`, each on the beat it plays on now. Returns how many were added.
pub fn insert_markers(s: &mut SamplerSettings, seconds: &[f64]) -> i32 {
    seconds.iter().map(|&t| if add_marker(s, t) >= 0 { 1 } else { 0 }).sum()
}

/// Quantize audio: each attack between `from` and `to` gets a marker and moves towards the nearest grid line by
/// `amount` (0…1); one point per grid line, the nearest. Returns the markers placed.
pub fn quantize(s: &mut SamplerSettings, points: &[f64], from: f64, to: f64, grid_beats: f64, amount: f64) -> i32 {
    if s.warp.len() < 2 || !(grid_beats > 0.0) || !(to > from) {
        return 0;
    }
    let amount = amount.clamp(0.0, 1.0);
    let (first, last) = (s.warp[0].seconds, s.warp.last().unwrap().seconds);
    let mut times: Vec<f64> = points
        .iter()
        .copied()
        .filter(|&t| t >= from && t <= to && t > first + MIN_SECOND_GAP && t < last - MIN_SECOND_GAP)
        .collect();
    let mut kept: Vec<WarpPoint> = Vec::new();
    for (k, m) in s.warp.iter().enumerate() {
        let inside = k > 0 && k + 1 < s.warp.len() && m.seconds >= from && m.seconds <= to;
        if !inside {
            kept.push(*m);
        } else if !times.iter().any(|&t| (t - m.seconds).abs() < MIN_SECOND_GAP) {
            times.push(m.seconds);
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    struct Pick {
        seconds: f64,
        beat: f64,
        distance: f64,
    }
    let mut lines: std::collections::BTreeMap<i64, Pick> = std::collections::BTreeMap::new();
    for t in times {
        let beat = beat_at(&s.warp, t);
        let line = (beat / grid_beats).round() as i64;
        let distance = (beat - line as f64 * grid_beats).abs();
        match lines.get(&line) {
            Some(p) if p.distance <= distance => {}
            _ => {
                lines.insert(line, Pick { seconds: t, beat, distance });
            }
        }
    }
    let mut placed = 0;
    for (line, pick) in lines {
        let target = if amount >= 1.0 { line as f64 * grid_beats } else { pick.beat + amount * (line as f64 * grid_beats - pick.beat) };
        let at = kept.partition_point(|p| p.seconds < pick.seconds);
        if at == 0 || at == kept.len() {
            continue;
        }
        if pick.seconds - kept[at - 1].seconds < MIN_SECOND_GAP
            || kept[at].seconds - pick.seconds < MIN_SECOND_GAP
            || target < kept[at - 1].beats + MIN_BEAT_GAP
            || target > kept[at].beats - MIN_BEAT_GAP
        {
            continue;
        }
        kept.insert(at, WarpPoint { seconds: pick.seconds, beats: target });
        placed += 1;
    }
    s.warp = kept;
    placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::InstrumentKind;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1.0e-9
    }

    fn four_seconds() -> SamplerSettings {
        let mut s = SamplerSettings::default();
        ensure_markers(&mut s, 4.0, 120.0);
        s
    }

    // tests/AlsImport175aTests.inc
    #[test]
    fn als175a_warp_marker_editing() {
        let mut s = SamplerSettings::default();
        assert!(!ensure_markers(&mut s, 0.0, 120.0));
        assert!(ensure_markers(&mut s, 4.0, 120.0));
        assert_eq!(s.warp.len(), 2);
        assert_eq!(s.warp[1], WarpPoint { seconds: 4.0, beats: 8.0 });
        assert_eq!(s.stretch_beats, 8.0);
        assert!(s.keep_pitch);

        let i = add_marker(&mut s, 1.0);
        assert_eq!(i, 1);
        assert_eq!(s.warp.len(), 3);
        assert!(near(s.warp[1].beats, 2.0));
        assert_eq!(add_marker(&mut s, 1.0005), -1);
        assert!(near(move_marker(&mut s, 1, 3.0, 0.0), 3.0));
        assert!(near(beat_at(&s.warp, 0.5), 1.5));
        assert!(near(move_marker(&mut s, 1, 9.0, 0.0), 8.0 - MIN_BEAT_GAP));
        assert_eq!(move_marker(&mut s, 0, 2.0, 0.0), 0.0);
        assert_eq!(s.warp[0].beats, 0.0);
        move_marker(&mut s, 2, 10.0, 0.0);
        assert_eq!(s.stretch_beats, 10.0);
        assert!(!remove_marker(&mut s, 0) && !remove_marker(&mut s, 2));
        assert!(remove_marker(&mut s, 1) && s.warp.len() == 2);
        add_marker(&mut s, 2.0);
        move_marker(&mut s, 1, 7.0, 0.0);
        assert!(markers_bend(&s.warp, 4.0));
        clear_markers(&mut s);
        assert_eq!(s.warp.len(), 2);
    }

    #[test]
    fn als175a_warp_edits_one_clip_only() {
        let mut song = Song::default();
        let ch = lynx_core::song::ChannelDef { instrument: InstrumentKind::AudioClip, name: "Loop".into(), sample_path: "/x/loop.wav".into(), ..Default::default() };
        song.channels.push(ch);
        for k in 0..2 {
            song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, start: k * 3840, length: 3840, ..Default::default() });
        }
        let own = channel_for_clip_edit(&mut song, 0);
        assert_eq!(own, 1);
        assert_eq!(song.channels.size(), 2);
        assert_eq!((song.playlist[0].channel, song.playlist[1].channel), (1, 0));
        assert_eq!(channel_for_clip_edit(&mut song, 1), 0);
        assert_eq!(song.channels.size(), 2);
        assert_eq!(channel_for_clip_edit(&mut song, 5), -1);
    }

    #[test]
    fn als175a_warp_markers_as_played() {
        let mut s = SamplerSettings::default();
        s.keep_pitch = true;
        s.stretch_beats = 8.0;
        s.warp = vec![
            WarpPoint { seconds: 0.0, beats: 0.0 },
            WarpPoint { seconds: 1.0, beats: 2.0 },
            WarpPoint { seconds: 2.0, beats: 8.0 },
        ];
        let p = played_markers(&s, 2.0);
        assert_eq!(p.len(), 3);
        assert!(near(p[1].beats, 2.0));
        assert!(near(seconds_at(&p, 5.0), 1.5));
        s.warp[1].beats = 4.0;
        assert!(played_markers(&s, 2.0).is_empty());
        s.warp[1].beats = 2.0;
        s.keep_pitch = false;
        assert!(played_markers(&s, 2.0).is_empty());
        let c = Clip { start: 3840, offset: 960, ..Default::default() };
        assert!(near(clip_tick_of_beat(&c, 2.0), 4800.0));
    }

    // tests/Warp190cgTests.inc
    #[test]
    fn warp190cg_segment_tempo_and_x2() {
        let mut s = four_seconds();
        assert!(near(segment_bpm(&s.warp, 0), 120.0));
        let i = add_marker(&mut s, 1.0);
        move_marker(&mut s, i, 3.0, 4.0);
        assert!(near(segment_bpm(&s.warp, 0), 180.0) && near(segment_bpm(&s.warp, 1), 100.0));
        assert!(near(segment_bpm(&s.warp, 2), 100.0));
        assert_eq!((segment_at(&s.warp, 0.5), segment_at(&s.warp, 1.0), segment_at(&s.warp, 9.0)), (0, 1, 1));
        assert_eq!(segment_bpm(&[], 0), 0.0);

        assert!(scale_tempo(&mut s, 2.0));
        sync_length(&mut s, 4.0);
        assert!(near(segment_bpm(&s.warp, 0), 360.0) && near(s.warp[1].beats, 6.0) && s.stretch_beats == 16.0);
        assert!(scale_tempo(&mut s, 0.5));
        sync_length(&mut s, 4.0);
        assert!(near(s.warp[1].beats, 3.0) && s.stretch_beats == 8.0);
        assert!(!scale_tempo(&mut s, 0.0));

        assert!(set_segment_bpm(&mut s, 0, 120.0));
        assert!(near(s.warp[1].beats, 2.0) && near(segment_bpm(&s.warp, 1), 100.0) && near(s.warp[2].beats, 7.0));
        assert!(!set_segment_bpm(&mut s, 2, 120.0) && !set_segment_bpm(&mut s, 0, 0.0));
    }

    #[test]
    fn warp190cg_set_1_1_1_here() {
        let mut s = four_seconds();
        assert!(near(set_one_one_one(&mut s, 0.5), 1.0));
        assert!(near(s.warp[0].beats, -1.0) && near(s.warp[1].beats, 7.0) && near(segment_bpm(&s.warp, 0), 120.0));
        assert!(near(beat_at(&s.warp, 0.5), 0.0));
        sync_length(&mut s, 4.0);
        assert_eq!(s.stretch_beats, 8.0);
        assert!(near(played_beat_of_zero(&s, 4.0), 1.0));
    }

    #[test]
    fn warp190cg_warp_from_here() {
        let mut s = four_seconds();
        s.warp = vec![
            WarpPoint { seconds: 0.0, beats: 0.0 },
            WarpPoint { seconds: 1.0, beats: 3.0 },
            WarpPoint { seconds: 2.0, beats: 5.0 },
            WarpPoint { seconds: 4.0, beats: 8.0 },
        ];
        assert!(warp_tempo_from_here(&mut s, 1.5, 4.0, 90.0));
        assert_eq!(s.warp.len(), 4);
        assert_eq!(s.warp[1], WarpPoint { seconds: 1.0, beats: 3.0 });
        assert!(near(s.warp[2].seconds, 1.5) && near(s.warp[2].beats, 4.0));
        assert!(near(s.warp[3].seconds, 4.0) && near(s.warp[3].beats, 7.75) && near(segment_bpm(&s.warp, 2), 90.0));
        assert!(warp_tempo_from_here(&mut s, 1.0, 4.0, 120.0) && s.warp.len() == 3 && near(s.warp[2].beats, 9.0));
        assert!(warp_tempo_from_here(&mut s, 0.0, 4.0, 60.0) && s.warp.len() == 2 && near(s.warp[1].beats, 4.0));
        assert!(!warp_tempo_from_here(&mut s, 4.0, 4.0, 60.0) && !warp_tempo_from_here(&mut s, -1.0, 4.0, 60.0));

        s.warp = vec![
            WarpPoint { seconds: 0.0, beats: 0.0 },
            WarpPoint { seconds: 1.0, beats: 3.0 },
            WarpPoint { seconds: 2.0, beats: 5.0 },
            WarpPoint { seconds: 4.0, beats: 8.0 },
        ];
        let tail = vec![WarpPoint { seconds: 0.1, beats: 0.0 }, WarpPoint { seconds: 0.7, beats: 1.0 }, WarpPoint { seconds: 1.3, beats: 2.0 }];
        assert!(warp_tail_from_here(&mut s, 1.0, 4.0, &tail));
        assert_eq!(s.warp.len(), 5);
        assert!(near(s.warp[1].beats, 3.0));
        assert!(near(s.warp[2].seconds, 1.1) && near(s.warp[2].beats, 3.0 + 0.1 / 0.6));
    }

    #[test]
    fn warp190cg_quantize_puts_the_attacks_on_the_grid() {
        // a 2 s file at 120 bpm (4 beats); bursts played late or early around the eighth notes
        let at = [0.27, 0.48, 0.79, 1.02, 1.23, 1.52];
        let grid = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5];
        let mut s = SamplerSettings::default();
        ensure_markers(&mut s, 2.0, 120.0);
        assert_eq!(quantize(&mut s, &at, 0.0, 2.0, 0.5, 1.0), 6);
        sync_length(&mut s, 2.0);
        assert_eq!(s.warp.len(), 8);
        assert!(near(s.stretch_beats as f64, 4.0));
        for k in 0..at.len() {
            assert!(near(beat_at(&s.warp, at[k]), grid[k] * 2.0));
        }

        // half the amount: half the way; a range: only the attacks inside it
        let mut half = SamplerSettings::default();
        ensure_markers(&mut half, 2.0, 120.0);
        assert_eq!(quantize(&mut half, &at, 0.7, 1.1, 0.5, 0.5), 2);
        assert_eq!(half.warp.len(), 4);
        assert!(near(beat_at(&half.warp, 0.79), 0.5 * (1.58 + 1.5)));
        assert!(near(beat_at(&half.warp, 1.02), 0.5 * (2.04 + 2.0)));

        // no grid, an empty range or a file without markers: nothing
        let mut none = SamplerSettings::default();
        ensure_markers(&mut none, 2.0, 120.0);
        assert_eq!(quantize(&mut none, &at, 0.0, 2.0, 0.0, 1.0), 0);
        assert_eq!(quantize(&mut none, &at, 1.0, 1.0, 0.5, 1.0), 0);
        assert_eq!(quantize(&mut SamplerSettings::default(), &at, 0.0, 2.0, 0.5, 1.0), 0);
    }

    // tests/Warp190cgTests.inc
    #[test]
    fn warp190cy_marker_drag_stretches_and_shift_drag_slides() {
        let mut s = four_seconds(); // 8 beats over 4 s
        let m = add_marker(&mut s, 2.0); // on beat 4
        assert_eq!(m, 1);
        assert!(near(s.warp[1].beats, 4.0));
        let before = s.warp.clone();
        // plain drag: the pointer at 3 s, where beat 6 played: the marker's audio now plays on beat 6
        let beat = stretch_drag_beat(&before, 3.0);
        assert!(near(beat, 6.0));
        move_marker(&mut s, m, beat, 4.0);
        assert!(near(s.warp[1].seconds, 2.0) && near(s.warp[1].beats, 6.0));
        assert!(near(segment_bpm(&s.warp, 0), 180.0) && near(segment_bpm(&s.warp, 1), 60.0));
        assert!(near(s.warp.last().unwrap().beats, 8.0)); // the end stays
        // Shift + drag: the marker keeps beat 6 and is tied to the audio at 1 s instead
        assert!(slide_marker(&mut s, m, 1.0));
        assert!(near(s.warp[1].seconds, 1.0) && near(s.warp[1].beats, 6.0));
        // kept between its neighbours; not the start marker
        assert!(slide_marker(&mut s, m, 9.0) && s.warp[1].seconds < s.warp[2].seconds);
        assert!(!slide_marker(&mut s, 0, 1.0) && !slide_marker(&mut s, 7, 1.0));
    }

    #[test]
    fn warp_commands_scale_a_clip_and_place_markers() {
        let mut c = Clip { length: 3840, offset: 960, offset_fraction: 0.5, fade_in: 1000, fade_out: 1000, ..Default::default() };
        scale_clip(&mut c, 0.5);
        assert_eq!(c.length, 1920);
        assert_eq!((c.offset, c.fade_in, c.fade_out), (480, 1000, 920));
        let mut s = four_seconds();
        assert_eq!(insert_markers(&mut s, &[1.0, 1.0, 3.0]), 2);
        assert_eq!(s.warp.len(), 4);
        assert_eq!(loop_bars(2.0, 120.0, 4.0), 1.0);
        assert_eq!(loop_bars(3.5, 120.0, 4.0), 2.0);
        assert!(warp_as_loop(&mut s, 4.0, 4.0));
        assert_eq!(s.warp.len(), 2);
        assert_eq!(s.warp[1].beats, 4.0);
        assert!(s.keep_pitch);
    }
}
