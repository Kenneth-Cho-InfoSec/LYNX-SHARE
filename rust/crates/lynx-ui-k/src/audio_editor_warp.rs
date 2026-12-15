//! The audio editor's warp-lane command decisions.
//!
//! Port of the pure orchestration in `src/ui/AudioEditor.cpp` around `core/WarpTools.h`, `core/WarpEdit.h`,
//! `core/WarpView.h` and `core/AutoWarp.h`: which segment the tempo box shows, the points "Insert warp markers"
//! uses, the range "Quantize audio" works on, the marker-drag snapping and clamping (file time and the beat-time
//! view), the Auto-warp / "Warp from here" analysis options, and the 1.1.1 offset of the clip. The sampler edits and
//! the menu itself are the engine's / the host's.

use lynx_core::song::meter::PPQ;
use lynx_core::song::{SamplerSettings, WarpPoint};
use lynx_engine::audio_edit as ae;
use lynx_engine::time_stretch::SampleData;
use lynx_engine_g::{auto_warp, warp_edit, warp_tools, warp_view};

/// `warpSegment`: the segment whose tempo the box shows (the selected marker's, else the first); `-1` before two
/// markers.
pub fn warp_segment(marker_count: usize, selected: i32) -> i32 {
    if marker_count < 2 {
        return -1;
    }
    (if selected < 0 { 0 } else { selected }).clamp(0, marker_count as i32 - 2)
}

/// `insertWarpMarkers`' points: the attacks inside the selection, or its edges when there is none. `None` for an
/// empty selection or a bad rate.
pub fn insert_points(attacks: &[f64], selection: ae::Range, sample_rate: f64) -> Option<Vec<f64>> {
    if selection.empty() || !(sample_rate > 0.0) {
        return None;
    }
    let from = selection.start as f64 / sample_rate;
    let to = selection.end as f64 / sample_rate;
    let at: Vec<f64> = attacks.iter().copied().filter(|a| *a >= from && *a <= to).collect();
    Some(if at.is_empty() { vec![from, to] } else { at })
}

/// `quantizeWarp`'s range in seconds: the selection, else the whole file.
pub fn quantize_span(frames: i64, sample_rate: f64, selection: ae::Range) -> (f64, f64) {
    if selection.empty() {
        (0.0, frames as f64 / sample_rate)
    } else {
        (selection.start as f64 / sample_rate, selection.end as f64 / sample_rate)
    }
}

/// `loopBars` (the "Warp as N-bar loop" item): the nearest power of two of bars.
pub fn warp_bars(file_seconds: f64, song_bpm: f64, beats_per_bar: f64) -> f64 {
    warp_tools::loop_bars(file_seconds, song_bpm, beats_per_bar)
}

/// A plain marker drag in file time (`warpMouseDrag`, not Shift): the marker's new beat, snapped to a sixteenth
/// within 6 px and held between its neighbours. `None` for the fixed first marker or a bad index.
pub fn stretch_drag_beat(
    before: &[WarpPoint],
    index: i32,
    pointer_seconds: f64,
    x: f64,
    x_of_seconds: impl Fn(f64) -> f64,
    alt: bool,
) -> Option<f64> {
    if index <= 0 || index as usize >= before.len() {
        return None;
    }
    let mut beat = warp_tools::stretch_drag_beat(before, pointer_seconds);
    let sixteenth = (beat * 4.0).round() / 4.0;
    if !alt && (x_of_seconds(warp_edit::seconds_at(before, sixteenth)) - x).abs() <= 6.0 {
        beat = sixteenth;
    }
    let lo = before[index as usize - 1].beats + warp_edit::MIN_BEAT_GAP;
    let hi = if index as usize + 1 < before.len() {
        before[index as usize + 1].beats - warp_edit::MIN_BEAT_GAP
    } else {
        1.0e6
    };
    Some(beat.clamp(lo, hi.max(lo)))
}

/// A Shift marker drag in file time (`warpMouseDrag`, slides): the marker keeps its beat and ties it to a new file
/// time, snapped to an attack within 6 px and held between its neighbours. `None` for the first marker or a bad
/// index.
#[allow(clippy::too_many_arguments)]
pub fn slide_drag_seconds(
    markers: &[WarpPoint],
    index: i32,
    pointer_seconds: f64,
    attacks: &[f64],
    x: f64,
    x_of_seconds: impl Fn(f64) -> f64,
    alt: bool,
    file_seconds: f64,
) -> Option<f64> {
    if index <= 0 || index as usize >= markers.len() {
        return None;
    }
    let mut seconds = pointer_seconds;
    if !alt {
        for &a in attacks {
            if (x_of_seconds(a) - x).abs() <= 6.0 {
                seconds = a;
                break;
            }
        }
    }
    let lo = markers[index as usize - 1].seconds + warp_edit::MIN_SECOND_GAP;
    let hi = if index as usize + 1 < markers.len() {
        markers[index as usize + 1].seconds - warp_edit::MIN_SECOND_GAP
    } else {
        file_seconds
    };
    Some(seconds.clamp(lo, hi.max(lo)))
}

/// `warpMouseDragInBeats`, plain drag: the marker's beat in the beat-time view, a sixteenth within 6 px.
pub fn stretch_drag_beat_in_beats(
    axis: &warp_view::BeatAxis,
    before: &[WarpPoint],
    index: i32,
    pointer_beat: f64,
    fpp: f64,
    alt: bool,
) -> Option<f64> {
    if index <= 0 || index as usize >= before.len() || !(fpp > 0.0) {
        return None;
    }
    let mut beat = pointer_beat;
    let sixteenth = (beat * 4.0).round() / 4.0;
    let pixels = (axis.unit_of_beat(sixteenth) - axis.unit_of_beat(beat)).abs() / fpp;
    if !alt && pixels <= 6.0 {
        beat = sixteenth;
    }
    warp_view::stretch_preview(before, index, beat).get(index as usize).map(|p| p.beats)
}

/// `warpMouseDragInBeats`, Shift drag: the audio slides under the marker, an attack within 6 px lands on it.
#[allow(clippy::too_many_arguments)]
pub fn slide_drag_seconds_in_beats(
    axis: &warp_view::BeatAxis,
    before: &[WarpPoint],
    index: i32,
    down_beat: f64,
    pointer_beat: f64,
    attacks: &[f64],
    sample_rate: f64,
    fpp: f64,
    alt: bool,
) -> Option<f64> {
    if index <= 0 || index as usize >= before.len() || !(fpp > 0.0) {
        return None;
    }
    let mut seconds = warp_view::slide_drag_seconds(before, index, down_beat, pointer_beat);
    if !alt {
        let mut best = 6.0;
        for &a in attacks {
            let d = (axis.unit_of_frame(a * sample_rate) - axis.unit_of_frame(seconds * sample_rate)).abs() / fpp;
            if d <= best {
                best = d;
                seconds = a;
            }
        }
    }
    warp_view::slide_preview(before, index, seconds).get(index as usize).map(|p| p.seconds)
}

/// Which "Warp from here" variant runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarpFromHere {
    /// Auto-warp the audio after the point.
    Auto,
    /// Auto-warp it starting at the song's tempo.
    StartAtSongTempo,
    /// One tempo for the rest.
    Straight,
    /// Force the song's tempo from the point.
    SongTempo,
}

/// An analysis's markers and the tempo they start from.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpAnalysis {
    pub markers: Vec<WarpPoint>,
    pub bpm: f64,
}

/// The audio from `seconds` on (`SampleData` sliced at the frame, as "Warp from here" analyses it).
pub fn sample_from(sample: &SampleData, seconds: f64) -> SampleData {
    let from = (seconds * sample.sample_rate).round() as i64;
    let from = from.clamp(0, sample.frames()) as usize;
    SampleData {
        sample_rate: sample.sample_rate,
        left: sample.left[from..].to_vec(),
        right: if sample.right.is_empty() { Vec::new() } else { sample.right[from..].to_vec() },
        ..SampleData::default()
    }
}

/// The Auto-warp analysis of a whole sample (`autoWarp`): the tempo in its file name when known.
pub fn auto_warp(sample: &SampleData, song_bpm: f64, beats_per_bar: f64, file_name: &str) -> Option<WarpAnalysis> {
    if sample.frames() <= 0 || !(sample.sample_rate > 0.0) {
        return None;
    }
    let o = auto_warp::Options {
        song_bpm,
        beats_per_bar,
        known_bpm: auto_warp::bpm_in_name(file_name),
        ..auto_warp::Options::default()
    };
    let r = auto_warp::analyse(sample, o);
    (r.markers.len() >= 2).then_some(WarpAnalysis { markers: r.markers, bpm: r.bpm })
}

/// The analysis "Warp from here" runs for variants 0…2; `SongTempo` is [`warp_song_tempo_from_here`]. `None` when
/// there is no audio or fewer than two markers came back.
pub fn warp_from_here(
    sample: &SampleData,
    seconds: f64,
    song_bpm: f64,
    beats_per_bar: f64,
    variant: WarpFromHere,
) -> Option<WarpAnalysis> {
    if variant == WarpFromHere::SongTempo || sample.frames() <= 0 || !(sample.sample_rate > 0.0) {
        return None;
    }
    let mut o = auto_warp::Options { song_bpm, beats_per_bar, ..auto_warp::Options::default() };
    if variant == WarpFromHere::StartAtSongTempo {
        o.known_bpm = song_bpm;
    }
    if variant == WarpFromHere::Straight {
        o.track_bars = 1.0e12; // never bar by bar: one tempo
    }
    let r = auto_warp::analyse(&sample_from(sample, seconds), o);
    (r.markers.len() >= 2).then_some(WarpAnalysis { markers: r.markers, bpm: r.bpm })
}

/// The `SongTempo` variant: the song's tempo is forced from `seconds` on.
pub fn warp_song_tempo_from_here(sampler: &mut SamplerSettings, seconds: f64, file_seconds: f64, bpm: f64) -> bool {
    warp_tools::warp_tempo_from_here(sampler, seconds, file_seconds, bpm)
}

/// "Set 1.1.1 here": the audio at `seconds` becomes beat 0, keeping the tempo. Returns the played beat of file 0.
pub fn set_one_one_one(sampler: &mut SamplerSettings, seconds: f64) -> f64 {
    warp_tools::set_one_one_one(sampler, seconds)
}

/// The clip offset "Set 1.1.1 here" gives the clip the editor opened from (ticks, never negative).
pub fn one_one_one_clip_offset(sampler: &SamplerSettings, file_seconds: f64, clip_stretch: f64) -> i64 {
    let played = warp_tools::played_beat_of_zero(sampler, file_seconds);
    ((played * PPQ as f64 * clip_stretch.clamp(0.01, 100.0)).round() as i64).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wp(seconds: f64, beats: f64) -> WarpPoint {
        WarpPoint { seconds, beats }
    }

    fn four_seconds() -> Vec<WarpPoint> {
        vec![wp(0.0, 0.0), wp(1.0, 3.0), wp(2.0, 5.0), wp(4.0, 8.0)]
    }

    fn clicks(seconds: f64, rate: f64, every: f64) -> SampleData {
        let frames = (seconds * rate) as usize;
        let mut left = vec![0.0f32; frames];
        let mut at = 0.0;
        while (at * rate) as usize + 8 < frames {
            let i = (at * rate) as usize;
            for k in 0..8 {
                left[i + k] = (1.0 - k as f32 / 8.0) * 0.8;
            }
            at += every;
        }
        SampleData { sample_rate: rate, left, ..SampleData::default() }
    }

    #[test]
    fn the_tempo_box_follows_the_selected_segment() {
        assert_eq!(warp_segment(0, 3), -1);
        assert_eq!(warp_segment(1, 3), -1);
        assert_eq!(warp_segment(5, -1), 0);
        assert_eq!(warp_segment(5, 0), 0);
        assert_eq!(warp_segment(5, 2), 2);
        assert_eq!(warp_segment(5, 9), 3, "the last segment starts at count - 2");
    }

    #[test]
    fn marker_points_are_the_attacks_inside_or_the_selection_edges() {
        let attacks = [0.1, 0.5, 1.0, 2.0];
        let sel = |a, b| ae::Range::new(a, b);
        assert_eq!(insert_points(&attacks, sel(100, 1000), 1000.0), Some(vec![0.1, 0.5, 1.0]));
        assert_eq!(insert_points(&attacks, sel(1000, 2000), 1000.0), Some(vec![1.0, 2.0]));
        assert_eq!(insert_points(&attacks, sel(300, 400), 1000.0), Some(vec![0.3, 0.4]));
        assert_eq!(insert_points(&attacks, sel(300, 300), 1000.0), None);
    }

    #[test]
    fn quantize_uses_the_selection_or_the_whole_file() {
        let rate = 1000.0;
        assert_eq!(quantize_span(5000, rate, ae::Range::new(0, 0)), (0.0, 5.0));
        assert_eq!(quantize_span(5000, rate, ae::Range::new(1000, 2500)), (1.0, 2.5));
    }

    #[test]
    fn the_loop_bars_law_matches_live() {
        // Warp190cgTests.inc: 3.7 s at 120 bpm in 4/4 is 2 bars, 7 s is 4, 0.5 s is 1; in 3/4 4.5 s is 4
        assert_eq!(warp_bars(3.7, 120.0, 4.0), 2.0);
        assert_eq!(warp_bars(7.0, 120.0, 4.0), 4.0);
        assert_eq!(warp_bars(0.5, 120.0, 4.0), 1.0);
        assert_eq!(warp_bars(4.5, 120.0, 3.0), 4.0);
    }

    #[test]
    fn a_file_time_stretch_drag_snaps_to_a_sixteenth_then_clamps() {
        let w = four_seconds();
        let x_of = |s: f64| s * 100.0;
        // beat 5.25 is at 2 + (0.25 / 3) * 2 s = 2.1667 s: x 216 is within 6 px, so it snaps exactly
        let beat = stretch_drag_beat(&w, 2, 2.1667, 216.0, x_of, false).unwrap();
        assert_eq!(beat, 5.25);
        // Alt: no snap
        let free = stretch_drag_beat(&w, 2, 2.1667, 216.0, x_of, true).unwrap();
        assert!((free - 5.25).abs() < 1e-3 && free != 5.25);
        // between the neighbours: at most the next marker less the minimum gap, at least the previous plus it
        let hi = stretch_drag_beat(&w, 2, 100.0, 0.0, x_of, true).unwrap();
        assert!((hi - (w[3].beats - warp_edit::MIN_BEAT_GAP)).abs() < 1e-12);
        let lo = stretch_drag_beat(&w, 2, -100.0, 0.0, x_of, true).unwrap();
        assert!((lo - (w[1].beats + warp_edit::MIN_BEAT_GAP)).abs() < 1e-12);
        // the first marker never moves
        assert_eq!(stretch_drag_beat(&w, 0, 1.0, 0.0, x_of, true), None);
    }

    #[test]
    fn a_slide_drag_snaps_to_an_attack_then_clamps() {
        let w = four_seconds();
        let x_of = |s: f64| s * 100.0;
        let attacks = [0.9, 2.5];
        // 2.5 s is 5 px from x 245: it lands on the attack
        assert_eq!(slide_drag_seconds(&w, 2, 2.4, &attacks, 245.0, x_of, false, 4.0), Some(2.5));
        // Alt: the pointer's own time
        assert_eq!(slide_drag_seconds(&w, 2, 2.4, &attacks, 245.0, x_of, true, 4.0), Some(2.4));
        // held between its neighbours, and inside the file
        assert_eq!(slide_drag_seconds(&w, 2, -5.0, &attacks, 0.0, x_of, true, 4.0), Some(w[1].seconds + warp_edit::MIN_SECOND_GAP));
        assert_eq!(slide_drag_seconds(&w, 2, 10.0, &attacks, 0.0, x_of, true, 4.0), Some(w[3].seconds - warp_edit::MIN_SECOND_GAP));
        let end = [wp(0.0, 0.0), wp(1.0, 1.0)];
        assert_eq!(slide_drag_seconds(&end, 1, 10.0, &[], 0.0, x_of, true, 2.5), Some(2.5), "the last marker ends at the file");
        assert_eq!(slide_drag_seconds(&w, 0, 1.0, &attacks, 0.0, x_of, true, 4.0), None);
    }

    #[test]
    fn a_beat_view_stretch_drag_snaps_and_previews() {
        let w = four_seconds();
        let axis = warp_view::make_axis(&w, 400.0, 100.0);
        assert!(axis.valid());
        let fpp = 0.5; // units a pixel
        let pointer = 5.03;
        let snapped = stretch_drag_beat_in_beats(&axis, &w, 2, pointer, fpp, false).unwrap();
        assert_eq!(snapped, 5.0, "within 6 px of the sixteenth");
        let free = stretch_drag_beat_in_beats(&axis, &w, 2, pointer, fpp, true).unwrap();
        assert!((free - warp_view::stretch_preview(&w, 2, pointer)[2].beats).abs() < 1e-12);
        assert_eq!(stretch_drag_beat_in_beats(&axis, &w, 0, pointer, fpp, true), None);
    }

    #[test]
    fn a_beat_view_slide_drag_snaps_to_an_attack() {
        let w = four_seconds();
        let axis = warp_view::make_axis(&w, 400.0, 100.0);
        let before = warp_view::slide_drag_seconds(&w, 2, 5.0, 5.2);
        let attacks = [before];
        let snapped = slide_drag_seconds_in_beats(&axis, &w, 2, 5.0, 5.2, &attacks, 100.0, 0.5, false).unwrap();
        assert!((snapped - warp_view::slide_preview(&w, 2, before)[2].seconds).abs() < 1e-12);
    }

    #[test]
    fn auto_warp_reads_the_name_and_needs_audio() {
        let sample = clicks(2.0, 8000.0, 0.5);
        let r = auto_warp(&sample, 120.0, 4.0, "loop 100 bpm").expect("a loop");
        assert!(r.markers.len() >= 2 && r.markers[0].seconds == 0.0);
        assert!((r.bpm - 100.0).abs() < 0.01, "the name's tempo: {}", r.bpm);
        assert_eq!(auto_warp(&SampleData::default(), 120.0, 4.0, "x"), None);
    }

    #[test]
    fn warp_from_here_slices_then_analyses() {
        let sample = clicks(2.0, 8000.0, 0.5);
        let tail = sample_from(&sample, 0.5);
        assert_eq!(tail.frames(), sample.frames() - 4000);
        assert_eq!(tail.left[0], sample.left[4000]);
        // the straight variant locks one tempo; the song-tempo one starts at 120
        let straight = warp_from_here(&sample, 0.25, 120.0, 4.0, WarpFromHere::Straight).expect("a tempo");
        assert!(straight.markers.len() >= 2);
        let known = warp_from_here(&sample, 0.25, 120.0, 4.0, WarpFromHere::StartAtSongTempo).expect("a tempo");
        assert!((known.bpm - 120.0).abs() < 0.5, "known tempo: {}", known.bpm);
        // the song-tempo variant edits the sampler instead
        let mut s = SamplerSettings::default();
        warp_edit::ensure_markers(&mut s, 4.0, 120.0);
        assert!(warp_song_tempo_from_here(&mut s, 1.0, 4.0, 90.0));
        assert!(warp_from_here(&sample, 0.0, 120.0, 4.0, WarpFromHere::SongTempo).is_none());
    }

    #[test]
    fn one_one_one_moves_the_markers_and_the_clip_offset() {
        let mut s = SamplerSettings::default();
        warp_edit::ensure_markers(&mut s, 4.0, 120.0);
        // the audio at 0.5 s (beat 1) becomes beat 0: file 0 then plays at beat 1
        assert!((set_one_one_one(&mut s, 0.5) - 1.0).abs() < 1e-9);
        assert_eq!(one_one_one_clip_offset(&s, 4.0, 1.0), PPQ);
        assert_eq!(one_one_one_clip_offset(&s, 4.0, 2.0), 2 * PPQ);
        // the stretch is held in its own limits
        assert_eq!(one_one_one_clip_offset(&s, 4.0, 1000.0), 100 * PPQ);
    }
}
