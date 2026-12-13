//! Slice of `src/ui/AudioEditor.cpp`: the waveform view's zoom/scroll laws (frames per pixel, clamped
//! so the whole sample always fits and the view never scrolls past it) and the brace/selection shapes.
//! The document edits themselves are `core/AudioEdit`'s; the window stays host glue.

/// The waveform view: `fpp` frames per pixel from `view_start`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioView {
    pub view_start: f64,
    pub fpp: f64,
}

/// The loosest zoom: the whole sample across the wave area (never below 1 frame per pixel).
pub fn max_fpp(frames: i64, width_px: i32) -> f64 {
    (frames as f64 / (width_px.max(1) as f64)).max(1.0)
}

/// The tightest zoom: 1/32 frame per pixel.
pub const MIN_FPP: f64 = 1.0 / 32.0;

impl AudioView {
    /// Clamps the zoom into [1/32, fit] and the scroll so the view stays inside the sample.
    pub fn clamp(&mut self, frames: i64, width_px: i32) {
        self.fpp = self.fpp.clamp(MIN_FPP, max_fpp(frames, width_px));
        let visible = width_px.max(0) as f64 * self.fpp;
        self.view_start = self.view_start.clamp(0.0, ((frames as f64) - visible).max(0.0));
    }

    /// Zoom to fit: the whole sample, scrolled to its start.
    pub fn zoom_to_fit(&mut self, frames: i64, width_px: i32) {
        self.fpp = max_fpp(frames, width_px);
        self.view_start = 0.0;
        self.clamp(frames, width_px);
    }

    /// The frame at a pixel offset from the wave area's left (rounded, clamped to the sample).
    pub fn frame_at(&self, x_offset_px: f64, frames: i64) -> i64 {
        (self.view_start + x_offset_px * self.fpp).round().clamp(0.0, frames.max(0) as f64) as i64
    }

    /// The pixel offset of a frame inside the wave area.
    pub fn x_of(&self, frame: f64) -> f64 {
        (frame - self.view_start) / self.fpp
    }
}

/// A frame selection `[start, end)`, both clamped into the sample and ordered.
pub fn clamp_selection(start: i64, end: i64, frames: i64) -> (i64, i64) {
    let (a, b) = (start.clamp(0, frames.max(0)), end.clamp(0, frames.max(0)));
    (a.min(b), a.max(b))
}

/// Which part of the loop brace a drag holds (0 = released without writing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BracePart {
    Release,
    LoopStart,
    LoopEnd,
    Brace,
    Start,
    End,
}

impl BracePart {
    pub fn from_code(code: i32) -> Option<BracePart> {
        Some(match code {
            0 => BracePart::Release,
            1 => BracePart::LoopStart,
            2 => BracePart::LoopEnd,
            3 => BracePart::Brace,
            4 => BracePart::Start,
            5 => BracePart::End,
            _ => return None,
        })
    }
}

/// The beat-time view choice: -1 = as the workflow (beats in Clip-launch, file time otherwise),
/// 0 = file time, 1 = beats. Anything else falls back to file time.
pub fn beat_time(choice: i32) -> i32 {
    match choice {
        -1 | 0 | 1 => choice,
        _ => 0,
    }
}

/// Whether the beat axis replaces file time for a warped clip (the Warp markers menu's "Show the
/// audio in beats", or the workflow's beat view).
pub fn shows_beats(choice: i32, clip_launch_workflow: bool, warped: bool) -> bool {
    warped && (beat_time(choice) == 1 || (choice == -1 && clip_launch_workflow))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_zoom_and_scroll_laws() {
        // 900 px wide, 90000 frames: fit is 100 fpp; zooming in clamps at 1/32 and the scroll at the end
        let mut v = AudioView { view_start: 99999.0, fpp: 0.0 };
        v.clamp(90_000, 900);
        assert_eq!(v.fpp, MIN_FPP);
        assert_eq!(v.view_start, 90_000.0 - 900.0 * MIN_FPP);
        v.zoom_to_fit(90_000, 900);
        assert_eq!((v.fpp, v.view_start), (100.0, 0.0));
        assert_eq!(v.frame_at(450.0, 90_000), 45_000);
        assert_eq!(v.x_of(45_000.0), 450.0);
        assert_eq!(v.frame_at(99_000.0, 90_000), 90_000, "clamped to the sample");
        // a sample narrower than the area: fit is 1 fpp and the viewStart can only be 0
        let mut w = AudioView { view_start: 50.0, fpp: 5.0 };
        w.clamp(100, 900);
        assert_eq!((w.fpp, w.view_start), (1.0, 0.0));
        assert_eq!(max_fpp(0, 0), 1.0);
    }

    #[test]
    fn selection_and_brace_shapes() {
        assert_eq!(clamp_selection(500, 100, 1000), (100, 500));
        assert_eq!(clamp_selection(-5, 2000, 1000), (0, 1000));
        assert_eq!(BracePart::from_code(3), Some(BracePart::Brace));
        assert_eq!(BracePart::from_code(9), None);
        assert_eq!(beat_time(7), 0);
        assert!(shows_beats(-1, true, true));
        assert!(!shows_beats(-1, false, true));
        assert!(shows_beats(1, false, true));
        assert!(!shows_beats(1, true, false), "unwarped audio has no beat axis");
    }
}
