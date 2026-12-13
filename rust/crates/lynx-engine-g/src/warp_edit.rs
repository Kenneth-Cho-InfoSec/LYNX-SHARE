//! Port of `src/core/WarpEdit.h`.
//!
//! Editing a channel's warp markers: the core of the Playlist's marker drags and the audio editor's Warp markers mode.
//! A channel's markers map its file's seconds to content beats. They always include the file's start (beat 0, never
//! moved) and its end. The channel's stretchBeats is kept equal to the end's beat.

use lynx_core::song::clip::Clip;
use lynx_core::song::meter::PPQ;
use lynx_core::song::{clipops, ClipKind, SamplerSettings, Song, WarpPoint};
use lynx_engine::time_stretch::warp_stretch_map;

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
    let a = w[i - 1];
    let b = w[i];
    a.beats + (seconds - a.seconds) * (b.beats - a.beats) / (b.seconds - a.seconds).max(1.0e-12)
}

/// The file time played at content beat `beats` (the inverse of beatAt, straight beyond the end markers).
pub fn seconds_at(w: &[WarpPoint], beats: f64) -> f64 {
    if w.len() < 2 {
        return beats;
    }
    let mut i = 1;
    while i + 1 < w.len() && beats > w[i].beats {
        i += 1;
    }
    let a = w[i - 1];
    let b = w[i];
    a.seconds + (beats - a.beats) * (b.seconds - a.seconds) / (b.beats - a.beats).max(1.0e-12)
}

/// Markers to edit: the existing ones, or the start and the end of a file of `fileSeconds` at the channel's tempo (its
/// stretchBeats, else `bpm`). Returns false for no file length.
pub fn ensure_markers(s: &mut SamplerSettings, file_seconds: f64, bpm: f64) -> bool {
    if !(file_seconds > 0.0) {
        return false;
    }
    if s.warp.len() >= 2 {
        return true;
    }
    let beats = if s.stretch_beats > 0.0 {
        s.stretch_beats as f64
    } else {
        file_seconds * bpm.max(1.0) / 60.0
    };
    s.warp = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: file_seconds, beats }];
    s.stretch_beats = beats as f32;
    s.keep_pitch = true;
    true
}

/// stretchBeats follows the markers: the beat at the file's end (`fileSeconds`; 0 = the last marker's beat)
pub fn sync_length(s: &mut SamplerSettings, file_seconds: f64) {
    if s.warp.len() >= 2 {
        let beats = if file_seconds > 0.0 {
            beat_at(&s.warp, file_seconds) - beat_at(&s.warp, 0.0)
        } else {
            s.warp.last().unwrap().beats
        };
        s.stretch_beats = beats.max(MIN_BEAT_GAP) as f32;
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

/// Marker `index` moved to beat `beats` (the audio around it stretches); kept between its neighbours. The start
/// marker never moves. Returns the beat it got.
pub fn move_marker(s: &mut SamplerSettings, index: i32, beats: f64, file_seconds: f64) -> f64 {
    let n = s.warp.len() as i32;
    if index <= 0 || index >= n {
        return if index == 0 && !s.warp.is_empty() { s.warp[0].beats } else { 0.0 };
    }
    let i = index as usize;
    let lo = s.warp[i - 1].beats + MIN_BEAT_GAP;
    let hi = if (index + 1) < n { s.warp[i + 1].beats - MIN_BEAT_GAP } else { 1.0e6 };
    let m = &mut s.warp[i];
    m.beats = beats.clamp(lo, hi.max(lo));
    let got = m.beats;
    sync_length(s, file_seconds);
    got
}

/// Marker `index` removed (not the start or the end). Returns false when it can't be.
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
        let first = s.warp[0];
        let last = *s.warp.last().unwrap();
        s.warp = vec![first, last];
    }
}

/// The markers as the channel plays them: content beats scaled so the file fills stretchBeats from beat 0 (the same
/// normalisation as the render). Empty unless they bend the tempo.
pub fn played_markers(s: &SamplerSettings, file_seconds: f64) -> Vec<WarpPoint> {
    if !s.keep_pitch
        || s.stretch_beats <= 0.0
        || s.warp.len() < 3
        || !(file_seconds > 0.0)
        || warp_stretch_map(&s.warp, file_seconds * 1000.0, 1000.0, s.stretch_beats as f64 * 1000.0).is_empty()
    {
        return Vec::new();
    }
    let b0 = beat_at(&s.warp, 0.0);
    let b1 = beat_at(&s.warp, file_seconds);
    if !(b1 > b0) {
        return Vec::new();
    }
    let scale = s.stretch_beats as f64 / (b1 - b0);
    s.warp.iter().map(|p| WarpPoint { seconds: p.seconds, beats: (p.beats - b0) * scale }).collect()
}

/// The markers to show and edit on a Playlist clip: playedMarkers, or, for a warped channel whose markers keep one
/// tempo (playedMarkers is then empty), the same normalisation of its own markers. Empty when the channel is not warped.
pub fn editable_markers(s: &SamplerSettings, file_seconds: f64) -> Vec<WarpPoint> {
    let played = played_markers(s, file_seconds);
    if !played.is_empty() {
        return played;
    }
    if !s.keep_pitch || s.stretch_beats <= 0.0 || s.warp.len() < 2 || !(file_seconds > 0.0) {
        return Vec::new();
    }
    let b0 = beat_at(&s.warp, 0.0);
    let b1 = beat_at(&s.warp, file_seconds);
    if !(b1 > b0) {
        return Vec::new();
    }
    let scale = s.stretch_beats as f64 / (b1 - b0);
    s.warp.iter().map(|p| WarpPoint { seconds: p.seconds, beats: (p.beats - b0) * scale }).collect()
}

/// The Playlist tick where content beat `beats` of audio clip `c` plays (the clip's own stretch included)
pub fn clip_tick_of_beat(c: &Clip, beats: f64) -> f64 {
    c.start as f64 - (c.offset as f64 + c.offset_fraction as f64) + beats * PPQ as f64 * c.stretch.clamp(0.01, 100.0)
}

/// The channel to edit for audio clip `clip`: its own, or a copy of it when other clips play that channel too (the
/// clip moves to the copy). -1 for no audio clip.
pub fn channel_for_clip_edit(song: &mut Song, clip: i32) -> i32 {
    if clip < 0 || clip as usize >= song.playlist.size() || song.playlist[clip as usize].kind != ClipKind::Audio {
        return -1;
    }
    let channel = song.playlist[clip as usize].channel;
    let shared = song.playlist.iter().filter(|c| c.kind == ClipKind::Audio && c.channel == channel).count();
    if shared > 1 { clipops::make_audio_unique(song, &[clip]) } else { channel }
}
