//! The Playlist's stretch / warp marker state from `src/ui/PlaylistStretch190st.inc`: which marker a point is on,
//! where a double click on the flag strip lands in the file, snapping one marker to the grid, and the marker menu.
//! The marker edits are pure state; the drawing and the popup are the host.

use lynx_core::song::clip::Clip;
use lynx_core::song::meter::PPQ;
use lynx_core::song::{SamplerSettings, WarpPoint};
/// The markers as the clip plays them (editable ones too); empty when the channel is not warped.
// `warp_edit` / `warp_tools` / `stretch_grip` are ported in `lynx-engine-g`, but that crate does not build in this
// workspace right now, so the laws the Playlist state needs are kept here (the same maths). Move them back once it
// builds.
pub const MIN_BEAT_GAP: f64 = 1.0 / 64.0;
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

/// The file time played at content beat `beats` (the inverse of [`beat_at`]).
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

/// The Playlist tick where content beat `beats` of `clip` plays (the clip's own stretch included).
pub fn clip_tick_of_beat(clip: &Clip, beats: f64) -> f64 {
    clip.start as f64 - (clip.offset as f64 + clip.offset_fraction as f64) + beats * PPQ as f64 * clip.stretch.clamp(0.01, 100.0)
}

/// The markers as the clip plays them (editable ones too); empty when the channel is not warped.
pub fn clip_warp_markers(sampler: &SamplerSettings, file_seconds: f64) -> Vec<WarpPoint> {
    if !sampler.keep_pitch || sampler.stretch_beats <= 0.0 || sampler.warp.len() < 2 || !(file_seconds > 0.0) {
        return Vec::new();
    }
    let (b0, b1) = (beat_at(&sampler.warp, 0.0), beat_at(&sampler.warp, file_seconds));
    if !(b1 > b0) {
        return Vec::new();
    }
    let scale = sampler.stretch_beats as f64 / (b1 - b0);
    sampler.warp.iter().map(|p| WarpPoint { seconds: p.seconds, beats: (p.beats - b0) * scale }).collect()
}

/// The stretch grip's band height under a clip's title.
pub const GRIP_BAND_HEIGHT: i32 = 8;
/// Shift (drag) / Alt (wheel, keys): a tenth.
pub const GRIP_FINE_FACTOR: f64 = 0.1;
pub const GRIP_MIN_STRETCH: f64 = 0.01;
pub const GRIP_MAX_STRETCH: f64 = 100.0;

/// The new length of a clip whose audio point `grab` ticks from its start is dropped `target` ticks from its start,
/// within the clip stretch's range around `stretch`. 0: no change.
pub fn grip_length(length: i64, grab: f64, target: f64, stretch: f64) -> i64 {
    if length <= 0 || !(grab > 0.0) || !(target > 0.0) {
        return 0;
    }
    let ratio = (target / grab).clamp(GRIP_MIN_STRETCH / stretch.max(1.0e-9), GRIP_MAX_STRETCH / stretch.max(1.0e-9));
    ((length as f64 * ratio).round() as i64).max(1)
}

/// The target of a grip drag: `fine` is a tenth of the move.
pub fn grip_target(grab_tick: f64, down_tick: f64, pointer_tick: f64, fine: bool) -> f64 {
    if fine { grab_tick + (pointer_tick - down_tick) * GRIP_FINE_FACTOR } else { pointer_tick }
}

/// The new length for `notches` steps of `step` ticks at the point `grab` ticks from the start.
pub fn grip_length_for_steps(length: i64, grab: f64, step: f64, notches: f64, stretch: f64) -> i64 {
    grip_length(length, grab, grab + step * notches, stretch)
}

fn clamped_stretch(clip: &Clip) -> f64 {
    clip.stretch.clamp(0.01, 100.0)
}

/// The marker of the flag strip at `x` (the title height `top`), or -1. The start marker (0) is never a hit.
pub fn warp_marker_at(markers: &[WarpPoint], clip: &Clip, x: i32, y: i32, top: f32, tick_to_x: impl Fn(f64) -> f64) -> i32 {
    if markers.len() < 3 {
        return -1;
    }
    if (y as f32) < top - 1.0 || (y as f32) > top + 8.0 {
        return -1;
    }
    let mut best = -1;
    let mut best_dx = 5.0;
    for k in 1..markers.len() {
        let dx = (tick_to_x(clip_tick_of_beat(clip, markers[k].beats)) - x as f64).abs();
        if dx <= best_dx {
            best_dx = dx;
            best = k as i32;
        }
    }
    best
}

/// The marker whose line is within 5 px of `x`, anywhere on the clip's body (Alt+drag), or -1.
#[allow(clippy::too_many_arguments)]
pub fn warp_marker_near(markers: &[WarpPoint], clip: &Clip, x: i32, y: i32, top: i32, bottom: i32, tick_to_x: impl Fn(f64) -> f64) -> i32 {
    if markers.len() < 2 {
        return -1;
    }
    if y < top || y > bottom {
        return -1;
    }
    let mut best = -1;
    let mut best_dx = 5.0;
    for k in 1..markers.len() {
        let dx = (tick_to_x(clip_tick_of_beat(clip, markers[k].beats)) - x as f64).abs();
        if dx <= best_dx {
            best_dx = dx;
            best = k as i32;
        }
    }
    best
}

/// A double click on the flag strip: the file second there, or -1 (no markers, wrong strip, outside the file).
pub fn warp_strip_seconds(markers: &[WarpPoint], clip: &Clip, x: i32, y: i32, top: f32, file_seconds: f64, x_to_tick: impl Fn(i32) -> f64) -> f64 {
    if markers.len() < 2 {
        return -1.0;
    }
    if (y as f32) < top - 1.0 || (y as f32) > top + 8.0 {
        return -1.0;
    }
    let beats = (x_to_tick(x) - clip_tick_of_beat(clip, 0.0)) / (PPQ as f64 * clamped_stretch(clip));
    let seconds = seconds_at(markers, beats);
    if seconds > 0.0 && seconds < file_seconds { seconds } else { -1.0 }
}

/// The beat a marker takes when snapped: the tick of its line snapped to the grid, back in content beats.
pub fn snapped_marker_beats(clip: &Clip, marker_beats: f64, snap_line: impl Fn(f64) -> i64) -> f64 {
    let tick = snap_line(clip_tick_of_beat(clip, marker_beats)) as f64;
    (tick - clip_tick_of_beat(clip, 0.0)) / (PPQ as f64 * clamped_stretch(clip))
}

/// The secant speed of each stretch between two markers, as REAPER's rate labels show it.
pub fn stretch_speeds(markers: &[WarpPoint], bpm: f64, clip_stretch: f64) -> Vec<f64> {
    let mut out = Vec::new();
    for pair in markers.windows(2) {
        let seconds = pair[1].seconds - pair[0].seconds;
        let beats = pair[1].beats - pair[0].beats;
        if seconds.abs() < 1.0e-12 || beats.abs() < 1.0e-12 {
            out.push(1.0);
            continue;
        }
        let file_bpm = 60.0 * beats / seconds;
        out.push(if file_bpm > 0.0 { file_bpm / (bpm.max(1.0) * clip_stretch.max(0.01)) } else { 1.0 });
    }
    out
}

/// One row of a marker's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerCommand {
    Remove,
    SnapToGrid,
    RemoveAll,
}

/// The marker menu's rows and what is enabled: the end marker can't be removed.
pub fn marker_menu(marker: i32, marker_count: usize) -> Vec<(MarkerCommand, bool)> {
    let last = marker + 1 >= marker_count as i32;
    vec![(MarkerCommand::Remove, !last), (MarkerCommand::SnapToGrid, true), (MarkerCommand::RemoveAll, true)]
}


// ---- the marker commands -----------------------------------------------------------------------------------------
// `warp_edit` / `warp_tools` are ported in `lynx-engine-g`, which does not build right now: these are the same laws,
// kept here until it does. The host's sample analysis comes in through [`SampleAnalysis`].

/// What the host's sample analysis gives the marker commands.
pub trait SampleAnalysis {
    /// Auto-warp markers for the file at the song tempo.
    fn warp_markers(&self, file_seconds: f64, bpm: f64) -> Vec<WarpPoint>;
    /// The file's attack times, in seconds (Quantize audio).
    fn attacks(&self) -> Vec<f64>;
}

/// Markers to edit: the existing ones, or the start and the end of the file at the channel's tempo.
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

/// `stretch_beats` follows the markers (the beat at the file's end).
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

/// A marker at file time `seconds`, on the beat it plays on now. Returns its index, or -1.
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

/// Marker `index` moved to `beats`, between its neighbours; the start marker never moves.
pub fn move_marker(s: &mut SamplerSettings, index: i32, beats: f64, file_seconds: f64) -> f64 {
    let n = s.warp.len() as i32;
    if index <= 0 || index >= n {
        return if index == 0 && !s.warp.is_empty() { s.warp[0].beats } else { 0.0 };
    }
    let i = index as usize;
    let lo = s.warp[i - 1].beats + MIN_BEAT_GAP;
    let hi = if index + 1 < n { s.warp[i + 1].beats - MIN_BEAT_GAP } else { 1.0e6 };
    let m = &mut s.warp[i];
    m.beats = beats.clamp(lo, hi.max(lo));
    let got = m.beats;
    sync_length(s, file_seconds);
    got
}

/// Marker `index` removed (not the start or the end).
pub fn remove_marker(s: &mut SamplerSettings, index: i32, file_seconds: f64) -> bool {
    if index <= 0 || index + 1 >= s.warp.len() as i32 {
        return false;
    }
    s.warp.remove(index as usize);
    sync_length(s, file_seconds);
    true
}

/// A press on the stretch grip: the grabbed point of the clip's audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GripPress {
    pub down_tick: f64,
    pub grab: f64,
}

/// Whether a clip's stretch grip is active (`gripActive`): the STRETCH switch on for this layout, an
/// audio clip of a real channel that does not play backwards.
#[allow(clippy::too_many_arguments)]
pub fn grip_active(
    index: i32,
    playlist_len: usize,
    stretch_on_resize: bool,
    layout_enabled: bool,
    is_audio: bool,
    channel: i32,
    channel_count: usize,
    plays_backwards: bool,
) -> bool {
    if index < 0 || index as usize >= playlist_len || !stretch_on_resize || !layout_enabled {
        return false;
    }
    is_audio && channel >= 0 && (channel as usize) < channel_count && !plays_backwards
}

/// The grip band under a clip's title (`gripBand`): (x, y, width, height).
pub fn grip_band(clip: (f32, f32, f32, f32), title_height: f32, band_height: i32) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = clip;
    (x, y + title_height, w, (band_height as f32).min((h - title_height).max(0.0)))
}

fn in_rect(r: (f32, f32, f32, f32), p: (f32, f32)) -> bool {
    p.0 >= r.0 && p.1 >= r.1 && p.0 < r.0 + r.2 && p.1 < r.1 + r.3
}

/// What a press on the grip starts (`gripMouseDown`), or none.
#[allow(clippy::too_many_arguments)]
pub fn grip_press(
    left: bool,
    popup: bool,
    active: bool,
    band: (f32, f32, f32, f32),
    at: (f32, f32),
    marker_at: i32,
    down_tick: f64,
    clip_start: i64,
) -> Option<GripPress> {
    if !left || popup || !active || !in_rect(band, at) || marker_at > 0 {
        return None;
    }
    let grab = down_tick - clip_start as f64;
    if grab < 1.0 {
        return None;
    }
    Some(GripPress { down_tick, grab })
}

/// The stretched length a grip drag asks for (`gripMouseDrag`), or none when it does not change.
#[allow(clippy::too_many_arguments)]
pub fn grip_drag_length(
    down_tick: f64,
    pointer_tick: f64,
    shift: bool,
    alt: bool,
    grid: i64,
    snap: impl Fn(f64) -> i64,
    length0: i64,
    grab: f64,
    stretch0: f64,
    clip_start: i64,
) -> Option<i64> {
    let mut target = grip_target(down_tick, down_tick, pointer_tick, shift);
    if !shift && !alt {
        target = snap(target + grid as f64 / 2.0) as f64;
    }
    let length = grip_length(length0, grab, target - clip_start as f64, stretch0);
    (length > 0 && length != length0).then_some(length)
}

/// The three numbers of the grip's hint (`gripText`): from and to beats, and their ratio.
pub fn grip_text_values(grip_length0: i64, length: i64, ppq: f64) -> (f64, f64, f64) {
    let from = if grip_length0 > 0 { grip_length0 } else { length };
    (from as f64 / ppq, length as f64 / ppq, length as f64 / from.max(1) as f64)
}

/// What a wheel over the grip does (`gripWheel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GripWheel {
    /// Not the grip's wheel: the host handles it (scroll / zoom).
    Ignore,
    /// The grip took the wheel but the length does not change.
    Handled,
    /// The grip takes the wheel and the clip becomes this long.
    Resize(i64),
}

/// The wheel's decision for a clip under the pointer.
#[allow(clippy::too_many_arguments)]
pub fn grip_wheel(
    ctrl: bool,
    shift: bool,
    delta_y: f32,
    active: bool,
    in_band: bool,
    alt: bool,
    grid: i64,
    length: i64,
    grab: f64,
    stretch: f64,
) -> GripWheel {
    if delta_y == 0.0 || ctrl || shift || !active || !in_band {
        return GripWheel::Ignore;
    }
    let step = grid as f64 * if alt { GRIP_FINE_FACTOR } else { 1.0 };
    let new_length = grip_length_for_steps(length, grab, step, if delta_y > 0.0 { 1.0 } else { -1.0 }, stretch);
    if new_length <= 0 || new_length == length {
        GripWheel::Handled
    } else {
        GripWheel::Resize(new_length)
    }
}

/// All markers between the start and the end removed.
pub fn clear_markers(s: &mut SamplerSettings, file_seconds: f64) {
    if s.warp.len() > 2 {
        s.warp = vec![s.warp[0], *s.warp.last().unwrap()];
        sync_length(s, file_seconds);
    }
}

/// "Edit stretch markers": the channel gets its start and end markers at its current timing.
pub fn begin_edit(s: &mut SamplerSettings, file_seconds: f64, bpm: f64) -> bool {
    ensure_markers(s, file_seconds, bpm)
}

/// Auto-warp: the analysis's markers become the channel's warp markers. Returns how many were placed.
pub fn auto_warp(s: &mut SamplerSettings, analysis: &dyn SampleAnalysis, file_seconds: f64, bpm: f64) -> i32 {
    if !(file_seconds > 0.0) {
        return 0;
    }
    let markers = analysis.warp_markers(file_seconds, bpm);
    if markers.len() < 2 {
        return 0;
    }
    ensure_markers(s, file_seconds, bpm);
    let count = markers.len() as i32;
    s.warp = markers;
    s.keep_pitch = true;
    sync_length(s, file_seconds);
    count
}

/// Quantize audio: each attack between 0 and the file's end gets a marker and moves towards the nearest grid line.
pub fn quantize_attacks(s: &mut SamplerSettings, analysis: &dyn SampleAnalysis, file_seconds: f64, bpm: f64, grid_beats: f64, amount: f64) -> i32 {
    if !(file_seconds > 0.0) {
        return 0;
    }
    ensure_markers(s, file_seconds, bpm);
    let placed = quantize(s, &analysis.attacks(), 0.0, file_seconds, grid_beats, amount);
    sync_length(s, file_seconds);
    placed
}

/// A marker at file time `seconds` (a double click on the flag strip). Returns its index, or -1.
pub fn add_marker_at(s: &mut SamplerSettings, seconds: f64, file_seconds: f64, bpm: f64) -> i32 {
    if !(file_seconds > 0.0) || seconds <= 0.0 || seconds >= file_seconds {
        return -1;
    }
    let played = editable_markers(s, file_seconds);
    if played.len() >= 2 {
        s.warp = played;
    }
    ensure_markers(s, file_seconds, bpm);
    let added = add_marker(s, seconds);
    sync_length(s, file_seconds);
    added
}

/// Every marker between the start and the end removed (the menu's "Remove all").
pub fn remove_all(s: &mut SamplerSettings, file_seconds: f64) {
    clear_markers(s, file_seconds);
}

/// The markers as the clip plays them, or (for a warped channel keeping one tempo) its own normalised markers.
pub fn editable_markers(s: &SamplerSettings, file_seconds: f64) -> Vec<WarpPoint> {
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

/// Each of `points` between `from` and `to` gets a marker and moves towards the nearest line of a grid of
/// `grid_beats`, by `amount` (0…1).
pub fn quantize(s: &mut SamplerSettings, points: &[f64], from: f64, to: f64, grid_beats: f64, amount: f64) -> i32 {
    use std::collections::BTreeMap;
    if s.warp.len() < 2 || !(grid_beats > 0.0) || !(to > from) {
        return 0;
    }
    let amount = amount.clamp(0.0, 1.0);
    let first = s.warp[0].seconds;
    let last = s.warp.last().unwrap().seconds;
    let mut times: Vec<f64> = points.iter().copied().filter(|&t| t >= from && t <= to && t > first + MIN_SECOND_GAP && t < last - MIN_SECOND_GAP).collect();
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
    struct Pick {
        seconds: f64,
        beat: f64,
        distance: f64,
    }
    let mut lines: BTreeMap<i64, Pick> = BTreeMap::new();
    for t in times {
        let beat = beat_at(&s.warp, t);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> Clip {
        Clip { start: 1000, offset: 0, length: 1000, stretch: 1.0, ..Default::default() }
    }
    fn markers() -> Vec<WarpPoint> {
        vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 1.0, beats: 1.0 }, WarpPoint { seconds: 2.0, beats: 2.0 }]
    }
    fn tick_to_x(t: f64) -> f64 {
        1000.0 + t * PPQ as f64
    }
    fn x_to_tick(x: i32) -> f64 {
        (x as f64 - 1000.0) / PPQ as f64
    }

    #[test]
    fn marker_hit_testing() {
        let c = clip();
        let m = markers();
        let x = tick_to_x(clip_tick_of_beat(&c, 1.0)) as i32;
        assert_eq!(warp_marker_at(&m, &c, x, 11, 10.0, tick_to_x), 1);
        assert_eq!(warp_marker_at(&m, &c, x, 20, 10.0, tick_to_x), -1); // below the strip
        assert_eq!(warp_marker_at(&m[..2], &c, x, 11, 10.0, tick_to_x), -1); // no marker to edit
        assert_eq!(warp_marker_at(&m, &c, x + 40, 11, 10.0, tick_to_x), -1); // too far
        // the body-wide variant
        assert_eq!(warp_marker_near(&m, &c, x, 20, 10, 200, tick_to_x), 1);
        assert_eq!(warp_marker_near(&m, &c, x, 5, 10, 200, tick_to_x), -1);
        // the flag strip's file second
        let s = warp_strip_seconds(&m, &c, x, 11, 10.0, 2.0, x_to_tick);
        assert!((s - 1.0).abs() < 1e-9);
        assert_eq!(warp_strip_seconds(&m, &c, x, 11, 10.0, 0.5, x_to_tick), -1.0);
    }

    #[test]
    fn snapping_and_speeds() {
        let c = Clip { start: 0, length: 960, stretch: 1.0, ..Default::default() };
        let snapped = snapped_marker_beats(&c, 0.9, |_| 2 * PPQ);
        assert!((snapped - 2.0).abs() < 1e-9);
        let m = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 2.0, beats: 1.0 }];
        let speeds = stretch_speeds(&m, 120.0, 1.0);
        assert_eq!(speeds.len(), 1);
        assert!((speeds[0] - 0.25).abs() < 1e-9); // the file's half beat per second against 2 beats per second
    }

    #[test]
    fn the_marker_menu() {
        assert_eq!(marker_menu(1, 3), vec![(MarkerCommand::Remove, true), (MarkerCommand::SnapToGrid, true), (MarkerCommand::RemoveAll, true)]);
        assert!(!marker_menu(2, 3)[0].1);
    }

    struct FakeAnalysis;
    impl SampleAnalysis for FakeAnalysis {
        fn warp_markers(&self, _file_seconds: f64, _bpm: f64) -> Vec<WarpPoint> {
            vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 1.0, beats: 1.0 }, WarpPoint { seconds: 2.0, beats: 2.0 }]
        }
        fn attacks(&self) -> Vec<f64> {
            vec![0.5, 1.5]
        }
    }

    #[test]
    fn marker_commands() {
        let mut s = SamplerSettings::default();
        assert!(begin_edit(&mut s, 2.0, 120.0));
        assert_eq!(s.warp.len(), 2);
        assert!(s.keep_pitch);
        assert!(!begin_edit(&mut s, 0.0, 120.0));
        assert_eq!(add_marker(&mut s, 1.0), 1);
        assert_eq!(add_marker(&mut s, 0.0), -1); // on the start
        let got = move_marker(&mut s, 1, 0.5, 2.0);
        assert!((got - 0.5).abs() < 1e-9);
        assert_eq!(move_marker(&mut s, 0, 0.5, 2.0), 0.0); // the start never moves
        assert!(remove_marker(&mut s, 1, 2.0));
        assert!(!remove_marker(&mut s, 1, 2.0)); // the end stays
        remove_all(&mut s, 2.0);
        assert_eq!(s.warp.len(), 2);

        let mut s = SamplerSettings::default();
        assert_eq!(auto_warp(&mut s, &FakeAnalysis, 2.0, 120.0), 3);
        assert_eq!(s.warp.len(), 3);
        assert!(add_marker_at(&mut s, 0.5, 2.0, 120.0) >= 0);
        assert_eq!(add_marker_at(&mut s, 3.0, 2.0, 120.0), -1);
        assert_eq!(add_marker_at(&mut s, 0.0, 2.0, 120.0), -1);

        let mut s = SamplerSettings::default();
        assert_eq!(quantize_attacks(&mut s, &FakeAnalysis, 2.0, 120.0, 1.0, 1.0), 2);
        assert_eq!(s.warp.len(), 4);
    }

    #[test]
    fn grip_active_needs_the_switch_and_a_forward_audio_clip() {
        assert!(grip_active(0, 3, true, true, true, 0, 2, false));
        assert!(!grip_active(-1, 3, true, true, true, 0, 2, false));
        assert!(!grip_active(3, 3, true, true, true, 0, 2, false));
        assert!(!grip_active(0, 3, false, true, true, 0, 2, false)); // STRETCH off
        assert!(!grip_active(0, 3, true, false, true, 0, 2, false)); // not this layout
        assert!(!grip_active(0, 3, true, true, false, 0, 2, false)); // not audio
        assert!(!grip_active(0, 3, true, true, true, -1, 2, false));
        assert!(!grip_active(0, 3, true, true, true, 2, 2, false));
        assert!(!grip_active(0, 3, true, true, true, 0, 2, true)); // reversed
    }

    #[test]
    fn grip_band_sits_under_the_title() {
        assert_eq!(grip_band((10.0, 20.0, 100.0, 50.0), 12.0, 8), (10.0, 32.0, 100.0, 8.0));
        // a short clip: never past its bottom, never negative
        assert_eq!(grip_band((0.0, 0.0, 10.0, 14.0), 12.0, 8), (0.0, 12.0, 10.0, 2.0));
        assert_eq!(grip_band((0.0, 0.0, 10.0, 5.0), 12.0, 8), (0.0, 12.0, 10.0, 0.0));
    }

    #[test]
    fn grip_press_starts_only_inside_the_band() {
        let band = (0.0, 12.0, 100.0, 8.0);
        let p = grip_press(true, false, true, band, (50.0, 15.0), 0, 150.0, 100);
        assert_eq!(p, Some(GripPress { down_tick: 150.0, grab: 50.0 }));
        assert_eq!(grip_press(true, false, true, band, (50.0, 11.0), 0, 150.0, 100), None); // above the band
        assert_eq!(grip_press(true, false, true, band, (100.0, 15.0), 0, 150.0, 100), None); // right edge is outside
        assert_eq!(grip_press(false, false, true, band, (50.0, 15.0), 0, 150.0, 100), None);
        assert_eq!(grip_press(true, true, true, band, (50.0, 15.0), 0, 150.0, 100), None);
        assert_eq!(grip_press(true, false, false, band, (50.0, 15.0), 0, 150.0, 100), None);
        assert_eq!(grip_press(true, false, true, band, (50.0, 15.0), 1, 150.0, 100), None); // a marker's own drag
        assert_eq!(grip_press(true, false, true, band, (50.0, 15.0), 0, 100.5, 100), None); // grab under a tick
    }

    #[test]
    fn grip_drag_snaps_and_clamps() {
        // nearest grid (snapDown of the half-step), then the stretch law
        let snap = |t: f64| (t / 96.0).floor() as i64 * 96;
        assert_eq!(grip_drag_length(480.0, 550.0, false, false, 96, snap, 960, 480.0, 1.0, 0), Some(1152)); // 576 is the nearest line
        assert_eq!(grip_drag_length(480.0, 200.0, false, false, 96, snap, 960, 480.0, 1.0, 0), Some(384)); // 192 is the nearest line
        // Alt: no snap
        assert_eq!(grip_drag_length(480.0, 550.0, false, true, 96, snap, 960, 480.0, 1.0, 0), Some(grip_length(960, 480.0, 550.0, 1.0)));
        // Shift: fine, a tenth of the move, and no snap
        assert_eq!(grip_drag_length(480.0, 580.0, true, false, 96, snap, 960, 480.0, 1.0, 0), Some(grip_length(960, 480.0, 490.0, 1.0)));
        // no change
        assert_eq!(grip_drag_length(480.0, 480.0, false, true, 96, snap, 960, 480.0, 1.0, 0), None);
        // a target at or before the start is no length
        assert_eq!(grip_drag_length(480.0, 0.0, false, true, 96, snap, 960, 480.0, 1.0, 0), None);
    }

    #[test]
    fn grip_text_is_beats_and_ratio() {
        let (from, to, ratio) = grip_text_values(0, 1920, 960.0);
        assert_eq!((from, to, ratio), (2.0, 2.0, 1.0));
        let (from, to, ratio) = grip_text_values(960, 1920, 960.0);
        assert_eq!((from, to, ratio), (1.0, 2.0, 2.0));
        let (_, _, ratio) = grip_text_values(0, 100, 960.0);
        assert!((ratio - 1.0).abs() < 1e-9); // from falls back to length
    }

    #[test]
    fn grip_wheel_steps_one_grid_line() {
        assert_eq!(grip_wheel(false, false, 1.0, true, true, false, 96, 960, 480.0, 1.0), GripWheel::Resize(1152));
        assert_eq!(grip_wheel(false, false, -1.0, true, true, false, 96, 960, 480.0, 1.0), GripWheel::Resize(768));
        // the shortest clip cannot get shorter: the wheel is taken, the length stays
        assert_eq!(grip_wheel(false, false, -1.0, true, true, false, 96, 1, 480.0, 1.0), GripWheel::Handled);
        assert_eq!(grip_wheel(false, false, 1.0, true, true, true, 96, 960, 480.0, 1.0), GripWheel::Resize(grip_length_for_steps(960, 480.0, 9.6, 1.0, 1.0)));
        assert_eq!(grip_wheel(false, false, 0.0, true, true, false, 96, 960, 480.0, 1.0), GripWheel::Ignore);
        assert_eq!(grip_wheel(true, false, 1.0, true, true, false, 96, 960, 480.0, 1.0), GripWheel::Ignore); // Ctrl zooms
        assert_eq!(grip_wheel(false, true, 1.0, true, true, false, 96, 960, 480.0, 1.0), GripWheel::Ignore); // Shift scrolls
        assert_eq!(grip_wheel(false, false, 1.0, false, true, false, 96, 960, 480.0, 1.0), GripWheel::Ignore);
        assert_eq!(grip_wheel(false, false, 1.0, true, false, false, 96, 960, 480.0, 1.0), GripWheel::Ignore);
    }
}
