//! The audio editor's view, selection and per-column peak laws.
//!
//! Port of the pure parts of `src/ui/AudioEditor.cpp`: `clampView`, `maxFpp`, `zoomToFit`, `zoomAround`, `zoomTo`,
//! `centreViewOnOverview`, `framesRange`, `selectBeside`, `selectZoomedPart`, `selectRegionStep` and
//! `zoomOnSelectionEdge`. The JUCE window, its painting and the document edits stay with the host; the beat-time
//! axis is [`crate::audio_editor_time`] / `lynx_engine_g::warp_view`, so these laws work in file frames.

use crate::wave_analysis::Summary;
use lynx_engine::audio_edit as ae;

/// The editor's closest zoom (`1.0 / 32.0` frames a pixel).
pub const MIN_FPP: f64 = 1.0 / 32.0;

/// A horizontal view: its left edge in frames and its frames per pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    pub start: f64,
    pub fpp: f64,
}

/// The widest useful zoom: the whole file in the window, at least one frame a pixel.
pub fn max_fpp(frames: i64, width: i32) -> f64 {
    (frames as f64 / width.max(1) as f64).max(1.0)
}

impl View {
    pub fn new(start: f64, fpp: f64) -> Self {
        Self { start, fpp }
    }

    /// `clampView`: the zoom inside its limits, then the view inside the file.
    pub fn clamped(self, frames: i64, width: i32) -> Self {
        let fpp = self.fpp.clamp(MIN_FPP, max_fpp(frames, width));
        let visible = width as f64 * fpp;
        let start = self.start.clamp(0.0, (frames as f64 - visible).max(0.0));
        Self { start, fpp }
    }

    /// `zoomToFit`: the whole file.
    pub fn fit(frames: i64, width: i32) -> Self {
        Self { start: 0.0, fpp: max_fpp(frames, width) }.clamped(frames, width)
    }

    /// `zoomAround`: zoom by `factor` keeping the frame under `x` in place (`wave_x` is the body's left edge).
    pub fn around(self, x: f32, wave_x: f32, factor: f64, frames: i64, width: i32) -> Self {
        let frame = self.start + (x - wave_x) as f64 * self.fpp;
        let zoomed = Self { start: self.start, fpp: self.fpp * factor }.clamped(frames, width);
        Self { start: frame - (x - wave_x) as f64 * zoomed.fpp, fpp: zoomed.fpp }.clamped(frames, width)
    }

    /// `zoomTo`: a frame range across the window; an empty range changes nothing.
    pub fn of_range(self, range: ae::Range, frames: i64, width: i32) -> Self {
        if range.empty() {
            return self;
        }
        let fpp = (range.end - range.start) as f64 / width.max(1) as f64;
        Self { start: range.start as f64, fpp }.clamped(frames, width)
    }

    /// `centreViewOnOverview`: put the frame under the overview's `x` in the middle of the window.
    pub fn centred_on_overview(self, x: f32, overview_x: f32, overview_width: i32, frames: i64, width: i32) -> Self {
        let f = (x - overview_x) as f64 / overview_width.max(1) as f64 * frames as f64;
        Self { start: f - width as f64 * self.fpp * 0.5, fpp: self.fpp }.clamped(frames, width)
    }
}

/// `framesRange`: the min / max of frames `[from, to)` of `channel`, exact from the samples or from the summary when
/// asked (wide stretches). `None` outside the audio.
pub fn frames_range(audio: &ae::Audio, summary: Option<&Summary>, channel: i32, from: f64, to: f64, from_summary: bool) -> Option<(f32, f32)> {
    let frames = audio.frames();
    if frames <= 0 || to <= 0.0 || from >= frames as f64 || channel < 0 || channel as usize >= audio.num_channels() {
        return None;
    }
    if from_summary {
        if let Some(s) = summary {
            let p = s.query(from, to, if audio.num_channels() > 1 { channel } else { -1 });
            return p.valid.then_some((p.lo, p.hi));
        }
    }
    let data = &audio.channels[channel as usize];
    let a = (from.floor() as i64).clamp(0, frames - 1);
    let b = (to.ceil() as i64).clamp(a + 1, frames);
    let mut lo = data[a as usize];
    let mut hi = lo;
    for &v in &data[a as usize + 1..b as usize] {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    Some((lo, hi))
}

/// `selectBeside`: from the selection to the file's edge on that side; an empty selection stays.
pub fn select_beside(selection: ae::Range, frames: i64, before: bool) -> ae::Range {
    if selection.empty() {
        return selection;
    }
    if before {
        ae::Range::new(0, selection.start)
    } else {
        ae::Range::new(selection.end, frames)
    }
}

/// `selectZoomedPart`: the frames the window shows, rounded and held inside the file.
pub fn select_zoomed_part(view: View, width: i32, frames: i64) -> ae::Range {
    let from = (view.start.round() as i64).clamp(0, frames);
    let to = ((view.start + width as f64 * view.fpp).round() as i64).clamp(from, frames);
    ae::Range::new(from, to)
}

/// What `selectRegionStep` leaves: the selection and cursor, and the view after it (a zoom when the region is wider
/// than the window, else a scroll that centres it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionStep {
    pub selection: ae::Range,
    pub cursor: i64,
    pub view: View,
}

/// `selectRegionStep`: the region before / after the selected one, wrapping; an unknown selection starts from the
/// first (forward) or the last (backward) region.
pub fn select_region_step(
    markers: &[ae::Marker],
    selection: ae::Range,
    step: i32,
    view: View,
    frames: i64,
    width: i32,
) -> Option<RegionStep> {
    let regions: Vec<usize> = markers.iter().enumerate().filter(|(_, m)| m.is_region()).map(|(i, _)| i).collect();
    if regions.is_empty() {
        return None;
    }
    let n = regions.len() as i32;
    let mut at = -1;
    for (i, &index) in regions.iter().enumerate() {
        let m = &markers[index];
        if m.start == selection.start && m.end == selection.end {
            at = i as i32;
            break;
        }
    }
    let to = if step > 0 { (at + 1).rem_euclid(n) } else if at <= 0 { n - 1 } else { at - 1 };
    let m = &markers[regions[to as usize]];
    let selection = ae::Range::new(m.start, m.end);
    let cursor = m.start;
    let visible = width as f64 * view.fpp;
    let mut view = view;
    if (m.start as f64) < view.start || (m.end as f64) > view.start + visible {
        if (m.end - m.start) as f64 > visible {
            view = view.of_range(selection, frames, width);
        } else {
            view = View { start: m.start as f64 - (visible - (m.end - m.start) as f64) * 0.5, fpp: view.fpp }.clamped(frames, width);
        }
    }
    Some(RegionStep { selection, cursor, view })
}

/// `zoomOnSelectionEdge`: the closest zoom around one end of the selection; `None` without a selection.
pub fn zoom_on_selection_edge(selection: ae::Range, left: bool, frames: i64, width: i32) -> Option<View> {
    if selection.empty() {
        return None;
    }
    let frame = if left { selection.start } else { selection.end } as f64;
    let clamped = View { start: 0.0, fpp: MIN_FPP }.clamped(frames, width);
    let view = View { start: frame - width as f64 * clamped.fpp * 0.5, fpp: clamped.fpp };
    Some(view.clamped(frames, width))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wave_analysis::analyse;

    fn audio(frames: usize, rate: f64) -> ae::Audio {
        ae::Audio { channels: vec![vec![0.0; frames]], sample_rate: rate }
    }

    fn marker(start: i64, end: i64) -> ae::Marker {
        ae::Marker { start, end, ..ae::Marker::default() }
    }

    #[test]
    fn the_view_clamps_its_zoom_and_place() {
        // 1000 frames in 100 px: 10 frames a pixel at most
        assert_eq!(max_fpp(1000, 100), 10.0);
        assert_eq!(max_fpp(10, 100), 1.0); // never finer than a frame a pixel at the widest
        assert_eq!(View::new(-5.0, 0.0).clamped(1000, 100), View::new(0.0, MIN_FPP));
        assert_eq!(View::new(5000.0, 100.0).clamped(1000, 100), View::new(0.0, 10.0));
        // the file is 1000 frames, 100 px at 2 frames a pixel: the last left edge is 800
        assert_eq!(View::new(900.0, 2.0).clamped(1000, 100), View::new(800.0, 2.0));
        assert_eq!(View::fit(1000, 100), View::new(0.0, 10.0));
    }

    #[test]
    fn zoom_around_keeps_the_frame_under_the_mouse() {
        let v = View::new(100.0, 2.0);
        // x 50 px into the body, at 2 frames a pixel: frame 200
        let z = v.around(150.0, 100.0, 2.0, 1000, 100);
        assert_eq!(z.fpp, 4.0);
        assert_eq!(z.start + 50.0 * z.fpp, 200.0);
        // the clamp still holds it inside
        let edge = View::new(0.0, 2.0).around(100.0, 100.0, 0.5, 1000, 100);
        assert_eq!(edge, View::new(0.0, 1.0));
    }

    #[test]
    fn zoom_to_a_range_and_the_overview() {
        let v = View::new(0.0, 2.0);
        assert_eq!(v.of_range(ae::Range::new(0, 0), 1000, 100), v, "empty: unchanged");
        let z = v.of_range(ae::Range::new(200, 400), 1000, 100);
        assert_eq!(z, View::new(200.0, 2.0));
        // the overview is the whole file: its middle put in the middle of the window
        let c = View::new(0.0, 5.0).centred_on_overview(50.0, 0.0, 100, 1000, 100);
        assert_eq!(c, View::new(250.0, 5.0));
    }

    #[test]
    fn the_column_range_is_exact_or_from_the_summary() {
        let mut a = audio(100, 1000.0);
        a.channels[0] = (0..100).map(|i| i as f32 - 50.0).collect();
        // exact: frames [10, 20) are -40 … -31
        assert_eq!(frames_range(&a, None, 0, 10.0, 20.0, false), Some((-40.0, -31.0)));
        // a fractional span grows to the frames it touches
        assert_eq!(frames_range(&a, None, 0, 10.5, 11.2, false), Some((-40.0, -39.0)));
        // outside: nothing
        assert_eq!(frames_range(&a, None, 0, -10.0, 0.0, false), None);
        assert_eq!(frames_range(&a, None, 0, 100.0, 120.0, false), None);
        assert_eq!(frames_range(&a, None, 1, 0.0, 10.0, false), None, "no such channel");
        let s = analyse(&a.channels[0], &[], 100, 1000.0, None);
        let p = frames_range(&a, Some(&s), 0, 10.0, 20.0, true).expect("summary");
        assert!(p.0 <= -31.0 && p.1 >= -40.0);
        assert_eq!(frames_range(&a, Some(&s), 0, 100.0, 120.0, true), None, "past the end");
    }

    #[test]
    fn selections_go_beside_and_to_the_zoomed_part() {
        let s = ae::Range::new(100, 200);
        assert_eq!(select_beside(s, 1000, true), ae::Range::new(0, 100));
        assert_eq!(select_beside(s, 1000, false), ae::Range::new(200, 1000));
        let empty = ae::Range::new(50, 50);
        assert_eq!(select_beside(empty, 1000, true), empty);
        // the window shows 100 frames from 20.4: rounded and clamped
        assert_eq!(select_zoomed_part(View::new(20.4, 1.0), 100, 1000), ae::Range::new(20, 120));
        assert_eq!(select_zoomed_part(View::new(980.0, 1.0), 100, 1000), ae::Range::new(980, 1000));
    }

    #[test]
    fn region_steps_wrap_zoom_and_centre() {
        let markers = [marker(0, 100), marker(150, 150), marker(200, 300), marker(400, 500)];
        let view = View::new(0.0, 1.0); // 100 px shows 100 frames
        // forward from the first: the second region
        let r = select_region_step(&markers, ae::Range::new(0, 100), 1, view, 1000, 100).unwrap();
        assert_eq!(r.selection, ae::Range::new(200, 300));
        assert_eq!(r.cursor, 200);
        // it is not in view: wider than 100 frames, so a zoom to it
        assert_eq!(r.view, View::new(200.0, 1.0));
        // from the last, forward wraps to the first
        assert_eq!(select_region_step(&markers, ae::Range::new(400, 500), 1, view, 1000, 100).unwrap().selection, ae::Range::new(0, 100));
        // backward from the first wraps to the last; an unknown selection goes to the last backward
        assert_eq!(select_region_step(&markers, ae::Range::new(0, 100), -1, view, 1000, 100).unwrap().selection, ae::Range::new(400, 500));
        assert_eq!(select_region_step(&markers, ae::Range::new(9, 9), -1, view, 1000, 100).unwrap().selection, ae::Range::new(400, 500));
        assert_eq!(select_region_step(&markers, ae::Range::new(9, 9), 1, view, 1000, 100).unwrap().selection, ae::Range::new(0, 100));
        // a narrow region outside the view scrolls to centre it
        let narrow = select_region_step(&[marker(0, 10), marker(500, 520)], ae::Range::new(0, 10), 1, view, 1000, 100).unwrap();
        assert_eq!(narrow.view, View::new(460.0, 1.0));
        // one already in view keeps the view
        let inside = select_region_step(&[marker(0, 10), marker(40, 60)], ae::Range::new(0, 10), 1, view, 1000, 100).unwrap();
        assert_eq!(inside.view, view);
        // no regions: nothing
        assert_eq!(select_region_step(&[marker(1, 1)], ae::Range::new(0, 0), 1, view, 1000, 100), None);
    }

    #[test]
    fn zoom_on_a_selection_edge_is_the_closest_zoom() {
        assert_eq!(zoom_on_selection_edge(ae::Range::new(0, 0), true, 1000, 100), None);
        // 1/32 frames a pixel over 100 px: 3.125 frames, centred on the edge
        let v = zoom_on_selection_edge(ae::Range::new(100, 200), true, 1000, 100).unwrap();
        assert_eq!(v.fpp, MIN_FPP);
        assert!((v.start - (100.0 - 50.0 * MIN_FPP)).abs() < 1e-12);
        // at the file's start the clamp stops it at 0
        let edge = zoom_on_selection_edge(ae::Range::new(1, 200), true, 1000, 100).unwrap();
        assert_eq!(edge.start, 0.0);
    }
}
