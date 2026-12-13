//! Port of `src/core/WarpTools.h`.
//!
//! Warp commands on a channel's markers: the commands of Ableton Live's sample editor. They work on
//! `SamplerSettings::warp` (file seconds → content beats) after `warpedit::ensure_markers`; the caller ends with
//! `warpedit::sync_length`. Everything stays piecewise linear, which is what the offline stretcher renders.

use std::collections::BTreeMap;

use lynx_core::song::clip::Clip;
use lynx_core::song::{SamplerSettings, WarpPoint};

use crate::warp_edit::{self, MIN_BEAT_GAP, MIN_SECOND_GAP};

/// The segment (index of its left marker) that holds file time `seconds`; the end segments reach beyond the end.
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

/// The tempo the audio of segment `index` is taken to have: its beats per minute of file time.
pub fn segment_bpm(w: &[WarpPoint], index: i32) -> f64 {
    if w.len() < 2 {
        return 0.0;
    }
    let i = index.clamp(0, w.len() as i32 - 2) as usize;
    let seconds = w[i + 1].seconds - w[i].seconds;
    if seconds > 0.0 { 60.0 * (w[i + 1].beats - w[i].beats) / seconds } else { 0.0 }
}

/// Segment `index` set to `bpm`: the markers after it keep their own tempos (they move in beats with the segment's end).
pub fn set_segment_bpm(s: &mut SamplerSettings, index: i32, bpm: f64) -> bool {
    if s.warp.len() < 2 || index < 0 || index + 1 >= s.warp.len() as i32 || !(bpm > 0.0) {
        return false;
    }
    let i = index as usize;
    let beats = ((s.warp[i + 1].seconds - s.warp[i].seconds) * bpm / 60.0).max(MIN_BEAT_GAP);
    let shift = s.warp[i].beats + beats - s.warp[i + 1].beats;
    for m in &mut s.warp[i + 1..] {
        m.beats += shift;
    }
    true
}

/// Live's ×2 and ÷2: every marker sits on `factor` times its beat (beat 0 stays).
pub fn scale_tempo(s: &mut SamplerSettings, factor: f64) -> bool {
    if s.warp.len() < 2 || !(factor > 0.0) {
        return false;
    }
    for m in &mut s.warp {
        m.beats *= factor;
    }
    true
}

/// ÷2 / ×2 on the clip the markers were scaled for: the clip's length (its end, and its loop length in a slot) and
/// where it starts in the audio scale by the same factor, so it holds the same audio. Fades stay inside the clip.
pub fn scale_clip(c: &mut Clip, factor: f64) {
    if !(factor > 0.0) {
        return;
    }
    c.length = (((c.length as f64) * factor).round() as i64).max(1);
    let exact = (c.offset as f64 + c.offset_fraction as f64) * factor;
    let whole = (exact + 0.5).floor();
    c.offset = (whole as i64).max(0);
    c.offset_fraction = if c.offset > 0 { (exact - whole) as f32 } else { 0.0 };
    c.fade_in = c.fade_in.min(c.length);
    c.fade_out = c.fade_out.min(c.length - c.fade_in);
}

/// A plain drag's beat: the beat the pointer's place played on before the drag (`before`: the markers then).
pub fn stretch_drag_beat(before: &[WarpPoint], pointer_seconds: f64) -> f64 {
    warp_edit::beat_at(before, pointer_seconds)
}

/// Shift + drag: the marker keeps its beat and is tied to file time `seconds` (between its neighbours).
pub fn slide_marker(s: &mut SamplerSettings, index: i32, seconds: f64) -> bool {
    if index <= 0 || index >= s.warp.len() as i32 {
        return false;
    }
    let i = index as usize;
    let lo = s.warp[i - 1].seconds + MIN_SECOND_GAP;
    let hi = if i + 1 < s.warp.len() { s.warp[i + 1].seconds - MIN_SECOND_GAP } else { 1.0e9 };
    s.warp[i].seconds = seconds.clamp(lo, hi.max(lo));
    true
}

/// "Set 1.1.1 Here": the audio at `seconds` becomes beat 0. Returns the shift in beats (what the point's beat was).
pub fn set_one_one_one(s: &mut SamplerSettings, seconds: f64) -> f64 {
    if s.warp.len() < 2 {
        return 0.0;
    }
    let shift = warp_edit::beat_at(&s.warp, seconds);
    for m in &mut s.warp {
        m.beats -= shift;
    }
    shift
}

/// Where content beat 0 plays, in beats from the file's start as the channel plays it: the offset a clip needs to
/// start on 1.1.1. Negative when beat 0 lies before the file.
pub fn played_beat_of_zero(s: &SamplerSettings, file_seconds: f64) -> f64 {
    if s.warp.len() < 2 || !(file_seconds > 0.0) {
        return 0.0;
    }
    let b0 = warp_edit::beat_at(&s.warp, 0.0);
    let b1 = warp_edit::beat_at(&s.warp, file_seconds);
    if !(b1 > b0) {
        return 0.0;
    }
    let scale = if s.stretch_beats > 0.0 { s.stretch_beats as f64 / (b1 - b0) } else { 1.0 };
    -b0 * scale
}

/// The markers up to `seconds` and one at `seconds` on the beat it plays on now: the part a "from here" command keeps.
pub fn head_up_to(w: &[WarpPoint], seconds: f64) -> Vec<WarpPoint> {
    let mut head: Vec<WarpPoint> = w.iter().copied().filter(|m| m.seconds < seconds - MIN_SECOND_GAP).collect();
    head.push(WarpPoint { seconds, beats: warp_edit::beat_at(w, seconds) });
    head
}

/// "Warp <tempo> BPM From Here": the markers after `seconds` go; from there the audio is taken to be at `bpm`.
pub fn warp_tempo_from_here(s: &mut SamplerSettings, seconds: f64, file_seconds: f64, bpm: f64) -> bool {
    if s.warp.len() < 2 || !(bpm > 0.0) || seconds < 0.0 || !(file_seconds > seconds + MIN_SECOND_GAP) {
        return false;
    }
    let mut out = head_up_to(&s.warp, seconds);
    let beats = out.last().unwrap().beats + (file_seconds - seconds) * bpm / 60.0;
    out.push(WarpPoint { seconds: file_seconds, beats });
    s.warp = out;
    true
}

/// "Warp From Here" and its variants: the markers after `seconds` are replaced by `tail`, the markers an analysis of
/// the audio from `seconds` on gave (their seconds count from `seconds`, their beats from anywhere).
pub fn warp_tail_from_here(s: &mut SamplerSettings, seconds: f64, file_seconds: f64, tail: &[WarpPoint]) -> bool {
    if s.warp.len() < 2 || tail.len() < 2 || seconds < 0.0 || !(file_seconds > seconds + MIN_SECOND_GAP) {
        return false;
    }
    let mut out = head_up_to(&s.warp, seconds);
    let here = out.last().unwrap().beats;
    let zero = warp_edit::beat_at(tail, 0.0);
    for m in tail {
        let p = WarpPoint { seconds: seconds + m.seconds, beats: here + (m.beats - zero) };
        if p.seconds > out.last().unwrap().seconds + MIN_SECOND_GAP
            && p.beats > out.last().unwrap().beats + MIN_BEAT_GAP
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

/// The beats "Warp as N-Bar Loop" offers for a file of `fileSeconds`: whole bars, a power of two of them, nearest its
/// length at the song's tempo.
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

/// Markers at each of `seconds` (file times), each on the beat it plays on now: nothing moves.
pub fn insert_markers(s: &mut SamplerSettings, seconds: &[f64]) -> i32 {
    let mut added = 0;
    for &t in seconds {
        added += if warp_edit::add_marker(s, t) >= 0 { 1 } else { 0 };
    }
    added
}

/// Quantize audio: each of `points` (file times: the attacks) between `from` and `to` gets a marker and moves towards
/// the nearest line of a grid of `gridBeats`, by `amount` (0…1).
pub fn quantize(s: &mut SamplerSettings, points: &[f64], from: f64, to: f64, grid_beats: f64, amount: f64) -> i32 {
    if s.warp.len() < 2 || !(grid_beats > 0.0) || !(to > from) {
        return 0;
    }
    let amount = amount.clamp(0.0, 1.0);
    let first = s.warp[0].seconds;
    let last = s.warp.last().unwrap().seconds;
    let mut times: Vec<f64> =
        points.iter().copied().filter(|&t| t >= from && t <= to && t > first + MIN_SECOND_GAP && t < last - MIN_SECOND_GAP).collect();
    let mut kept: Vec<WarpPoint> = Vec::new();
    for (k, m) in s.warp.iter().enumerate() {
        let inside = k > 0 && k + 1 < s.warp.len() && m.seconds >= from && m.seconds <= to;
        if !inside {
            kept.push(*m);
        } else if !times.iter().any(|t| (t - m.seconds).abs() < MIN_SECOND_GAP) {
            times.push(m.seconds);
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // one point per grid line: the nearest
    struct Pick {
        seconds: f64,
        beat: f64,
        distance: f64,
    }
    let mut lines: BTreeMap<i64, Pick> = BTreeMap::new();
    for t in times {
        let beat = warp_edit::beat_at(&s.warp, t);
        let line = (beat / grid_beats).round() as i64;
        let distance = (beat - line as f64 * grid_beats).abs();
        match lines.get(&line) {
            Some(p) if distance >= p.distance => {}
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
