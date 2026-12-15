//! The audio editor's scrub shuttle and noise-threshold strip.
//!
//! Port of the pure parts of `src/ui/AudioEditor.cpp`: `scrubMouseDown` / `scrubMouseDrag` / `endScrub` (the speed
//! law itself is [`crate::edison_view`]'s), the threshold strip's gain ↔ y mapping and falling peak
//! (`stripGainAt`, `stripY`, `stripTick`), and the noise threshold (`shownNoiseThreshold`, `gateThreshold`,
//! `acquireThreshold` over `lynx_engine::audio_edit_tools::acquire_noise_threshold`). The preview playback, the
//! slot parameter writes and the painting stay with the host.

use crate::edison_view;
use lynx_engine::audio_edit as ae;
use lynx_engine::audio_edit_tools;

/// FL's threshold strip floor, in dB.
pub const STRIP_FLOOR_DB: f32 = -60.0;

/// `Decibels::decibelsToGain(db, minDb)`: 0 at or below `minDb`, else `10^(db/20)`.
pub fn decibels_to_gain(db: f32, min_db: f32) -> f32 {
    if db <= min_db {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// `Decibels::gainToDecibels(gain, minDb)`: `minDb` for a non-positive gain, else `20*log10(gain)` floored at `minDb`.
pub fn gain_to_decibels(gain: f32, min_db: f32) -> f32 {
    if gain <= 0.0 {
        min_db
    } else {
        (20.0 * gain.log10()).max(min_db)
    }
}

/// The strip's drawable span: its `(y, height)` reduced by 2 px top and bottom, as `stripGainAt` / `stripY` use.
pub type StripSpan = (f32, f32);

/// `stripGainAt(y)`: the gain at a strip y (the floor at the bottom).
pub fn strip_gain_at(y: f32, span: StripSpan) -> f32 {
    let (top, height) = (span.0 + 2.0, (span.1 - 4.0).max(0.0));
    let fraction = ((y - top) / height.max(1.0)).clamp(0.0, 1.0);
    decibels_to_gain(STRIP_FLOOR_DB * fraction, STRIP_FLOOR_DB - 1.0)
}

/// `stripY(gain)`: the strip y of a gain, its dB clamped to the strip's range.
pub fn strip_y(gain: f32, span: StripSpan) -> f32 {
    let (top, bottom) = (span.0 + 2.0, span.0 + span.1 - 2.0);
    let height = (bottom - top).max(0.0);
    let db = gain_to_decibels(gain, STRIP_FLOOR_DB).clamp(STRIP_FLOOR_DB, 0.0);
    top + height * db / STRIP_FLOOR_DB
}

/// `stripTick`'s level law: the peak held, falling by 15% a tick; below 1e-4 reads as silence. Returns the new
/// level and whether the strip needs a repaint (its line moved a pixel, or silence flickered).
pub fn strip_tick(peak: f32, level: f32, span: StripSpan) -> (f32, bool) {
    let next = peak.max(level * 0.85);
    let repaint = (strip_y(next, span) - strip_y(level, span)).abs() >= 1.0 || (next < 1.0e-4) != (level < 1.0e-4);
    (if next < 1.0e-4 { 0.0 } else { next }, repaint)
}

/// The threshold the editor shows: the one acquired here (≥ 0), else the slot's own in slot mode, else −1 (none).
pub fn shown_noise_threshold(acquired: f32, slot_mode: bool, slot_threshold: f32) -> f32 {
    if acquired >= 0.0 {
        acquired
    } else if slot_mode {
        slot_threshold
    } else {
        -1.0
    }
}

/// `gateThreshold`: the gate's threshold — the slot's own when nothing was acquired here in slot mode, a little
/// over the acquired one, else −48 dB under the audio's peak.
pub fn gate_threshold(acquired: f32, slot_mode: bool, slot_threshold: f32, doc: &ae::Document) -> f32 {
    if acquired < 0.0 && slot_mode {
        return slot_threshold;
    }
    if acquired >= 0.0 {
        return acquired * 1.12;
    }
    ae::peak(&doc.audio, ae::Range::default()) * decibels_to_gain(-48.0, f32::NEG_INFINITY)
}

/// What `acquireThreshold` did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AcquireOutcome {
    /// Empty audio: nothing happens.
    Refused,
    /// No selection: the host shows "Select a part with only the background noise first".
    NeedsSelection,
    /// Measured (the host writes it to the slot parameter in slot mode).
    Acquired(f32),
}

/// `acquireThreshold`: measure the noise in the selection (`ae::acquireNoiseThreshold`).
pub fn acquire_threshold(doc: &ae::Document, selection: ae::Range) -> AcquireOutcome {
    if doc.audio.empty() {
        return AcquireOutcome::Refused;
    }
    if selection.empty() {
        return AcquireOutcome::NeedsSelection;
    }
    AcquireOutcome::Acquired(audio_edit_tools::acquire_noise_threshold(&doc.audio, selection))
}

/// The scrub shuttle's state (`scrubbing`, `scrubSpeedNow`, `scrubLastX`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scrub {
    pub scrubbing: bool,
    pub speed: f64,
    pub last_x: i32,
}

/// What a scrub press starts: the frame the preview plays from (the playhead while playing, else the cursor).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrubStart {
    pub frame: i64,
}

impl Scrub {
    /// `scrubMouseDown`: refused for empty audio, while recording, in slot mode, or without the left button.
    /// On success the speed resets to paused and the drag pixel is remembered.
    pub fn down(
        &mut self,
        audio_empty: bool,
        recording: bool,
        slot_mode: bool,
        left_button: bool,
        playing: bool,
        playhead: i64,
        cursor: i64,
        screen_x: i32,
    ) -> Option<ScrubStart> {
        if audio_empty || recording || slot_mode || !left_button {
            return None;
        }
        let frame = if playing && playhead >= 0 { playhead } else { cursor };
        self.scrubbing = true;
        self.speed = 0.0;
        self.last_x = screen_x;
        Some(ScrubStart { frame })
    }

    /// `scrubMouseDrag`: fold the pixels moved since the last event into the speed; the host feeds the preview
    /// speed and shows the text ("Paused" at 0, else [`edison_view::scrub_text`]'s).
    pub fn drag(&mut self, screen_x: i32) -> Option<(f64, String)> {
        if !self.scrubbing {
            return None;
        }
        let moved = screen_x - self.last_x;
        self.last_x = screen_x;
        self.speed = edison_view::scrub_speed(self.speed, moved as f64, 1.0);
        let text = if self.speed == 0.0 { "Paused".to_string() } else { edison_view::scrub_text(self.speed) };
        Some((self.speed, text))
    }

    /// `endScrub`: stop scrubbing (speed back to 0); `false` when it was not scrubbing.
    pub fn end(&mut self) -> bool {
        if !self.scrubbing {
            return false;
        }
        self.scrubbing = false;
        self.speed = 0.0;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_maps_gain_to_y_and_back() {
        let span = (100.0f32, 104.0f32); // height 104, reduced span 100
        // at the top: 0 dB = unity; at the bottom: the floor
        assert!((strip_gain_at(102.0, span) - 1.0).abs() < 1e-6);
        assert!((strip_gain_at(202.0, span) - decibels_to_gain(-60.0, -61.0)).abs() < 1e-9);
        // clamped outside
        assert!((strip_gain_at(0.0, span) - 1.0).abs() < 1e-6);
        assert_eq!(strip_y(1.0, span), 102.0);
        assert!((strip_y(0.001, span) - 202.0).abs() < 0.01, "-60 dB is the floor");
        assert_eq!(strip_y(0.0, span), 202.0, "silence sits at the floor");
        // round trip through the middle
        let y = strip_y(0.1, span); // -20 dB: a third down
        assert!((y - (102.0 + 100.0 / 3.0)).abs() < 0.01);
        assert!((strip_gain_at(y, span) - 0.1).abs() < 1e-5);
    }

    #[test]
    fn the_strip_peak_falls_and_repaints_on_a_pixel_move() {
        let span = (0.0f32, 104.0f32);
        let (level, repaint) = strip_tick(0.5, 0.0, span);
        assert_eq!(level, 0.5);
        assert!(repaint, "silence to sound repaints");
        let (level, repaint) = strip_tick(0.0, level, span);
        assert!((level - 0.425).abs() < 1e-7, "falls 15%");
        assert!(repaint, "the line moved");
        // a tiny level under 1e-4 snaps to silence and repaints once
        let (level, repaint) = strip_tick(0.0, 0.00005, span);
        assert_eq!(level, 0.0);
        assert!(repaint);
        let (level, repaint) = strip_tick(0.0, 0.0, span);
        assert_eq!((level, repaint), (0.0, false));
    }

    #[test]
    fn thresholds_follow_the_acquired_and_slot_values() {
        assert_eq!(shown_noise_threshold(0.02, true, 0.5), 0.02);
        assert_eq!(shown_noise_threshold(-1.0, true, 0.5), 0.5);
        assert_eq!(shown_noise_threshold(-1.0, false, 0.5), -1.0);
        let mut d = ae::Document::new();
        d.audio = ae::Audio { channels: vec![vec![0.01; 100]], sample_rate: 1000.0 };
        // slot mode with nothing acquired: the slot's own
        assert_eq!(gate_threshold(-1.0, true, 0.03, &d), 0.03);
        // acquired: a little over it, in and out of slot mode
        assert!((gate_threshold(0.02, false, 0.0, &d) - 0.0224).abs() < 1e-7);
        // nothing acquired: -48 dB under the peak (0.01 * 10^(-48/20))
        let expect = 0.01f32 * 10f32.powf(-48.0 / 20.0);
        assert!((gate_threshold(-1.0, false, 0.0, &d) - expect).abs() < 1e-9);
    }

    #[test]
    fn acquiring_measures_the_selection() {
        let mut d = ae::Document::new();
        d.audio = ae::Audio {
            channels: vec![(0..1000).map(|i| if i % 2 == 0 { 0.001 } else { -0.001 }).collect()],
            sample_rate: 1000.0,
        };
        assert_eq!(acquire_threshold(&d, ae::Range::default()), AcquireOutcome::NeedsSelection);
        match acquire_threshold(&d, ae::Range::new(0, 1000)) {
            AcquireOutcome::Acquired(g) => assert!(g > 0.0 && g < 0.01, "around the noise level, got {g}"),
            other => panic!("expected Acquired, got {other:?}"),
        }
        let empty = ae::Document::new();
        assert_eq!(acquire_threshold(&empty, ae::Range::new(0, 10)), AcquireOutcome::Refused);
    }

    #[test]
    fn scrub_press_drag_and_release() {
        let mut s = Scrub::default();
        // refusals: empty audio, recording, slot mode, no left button
        assert_eq!(s.down(true, false, false, true, false, -1, 100, 500), None);
        assert_eq!(s.down(false, true, false, true, false, -1, 100, 500), None);
        assert_eq!(s.down(false, false, true, true, false, -1, 100, 500), None);
        assert_eq!(s.down(false, false, false, false, false, -1, 100, 500), None);
        assert!(!s.scrubbing);
        // from the cursor when idle, from the playhead while playing
        assert_eq!(s.down(false, false, false, true, false, -1, 100, 500), Some(ScrubStart { frame: 100 }));
        assert_eq!(s.speed, 0.0, "starts paused");
        // drag right: 40 px = +1.0x; the status text is the scrub text
        let (speed, text) = s.drag(540).unwrap();
        assert!((speed - 1.0).abs() < 1e-12);
        assert!(text.contains("1.0 x"));
        // drag back left past zero
        let (speed, text) = s.drag(500).unwrap();
        assert_eq!(speed, 0.0);
        assert_eq!(text, "Paused");
        let (speed, _) = s.drag(460).unwrap();
        assert!((speed + 1.0).abs() < 1e-12);
        // huge drags clamp at ±16
        let (speed, _) = s.drag(100_000).unwrap();
        assert_eq!(speed, 16.0);
        // release stops and zeroes; a second release does nothing
        assert!(s.end());
        assert!(!s.scrubbing && s.speed == 0.0);
        assert!(!s.end());
        assert_eq!(s.drag(600), None);
        // while playing, start at the playhead
        let mut s2 = Scrub::default();
        assert_eq!(s2.down(false, false, false, true, true, 777, 100, 0), Some(ScrubStart { frame: 777 }));
        // playing with no playhead yet: the cursor
        let mut s3 = Scrub::default();
        assert_eq!(s3.down(false, false, false, true, true, -1, 100, 0), Some(ScrubStart { frame: 100 }));
    }
}
