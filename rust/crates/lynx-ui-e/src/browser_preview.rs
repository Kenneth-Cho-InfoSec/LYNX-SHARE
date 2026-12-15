//! The pure progress math of `BrowserComponent::PreviewStrip` (`src/ui/BrowserComponent.cpp`):
//! `position()` and `isPlaying()`. The engine's preview timing and the strip's drawing stay in
//! the host.

use crate::browser_send::DEFAULT_SECONDS;

/// Everything `PreviewStrip::position()` reads. `started` is `startedAt > 0`; `elapsed` is
/// `(now - startedAt)` in seconds; `in_time` is the engine's progress when its timing matches
/// this file and is `pending` or `inTime` (else `None`). `start_fraction` is already clamped
/// to 0..1 by `show()` in C++.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PositionInput {
    pub midi: bool,
    /// `midiPreview != nullptr && midiPreview->isPlaying (file)`.
    pub midi_playing_this_file: bool,
    /// `midiPreview->progress()`.
    pub midi_progress: f64,
    pub started: bool,
    pub seconds: f64,
    pub start_fraction: f64,
    pub play_full: bool,
    pub full_sample_preview: bool,
    pub elapsed: f64,
    pub in_time: Option<f64>,
}

/// The end of the played part as a fraction of the file: the whole file when `play_full` or
/// "Full sample preview", else FL's five seconds from `start_fraction` (never past the file).
pub fn limit(seconds: f64, start_fraction: f64, play_full: bool, full_sample_preview: bool) -> f64 {
    if play_full || full_sample_preview {
        seconds
    } else {
        seconds.min(DEFAULT_SECONDS + start_fraction * seconds)
    }
}

/// `PreviewStrip::position()`: 0 when nothing plays, 1 when it finished, else where it is.
pub fn position(i: PositionInput) -> f64 {
    if i.midi {
        return if i.midi_playing_this_file {
            i.midi_progress
        } else if i.started {
            1.0
        } else {
            0.0
        };
    }
    if !i.started || i.seconds <= 0.0 {
        return 0.0;
    }
    // "Preview in time": the engine says where the stretched preview is.
    if let Some(p) = i.in_time {
        return if p < 0.0 {
            1.0
        } else {
            p.clamp(1.0e-6, 1.0 - 1.0e-6)
        };
    }
    if i.start_fraction * i.seconds + i.elapsed
        >= limit(i.seconds, i.start_fraction, i.play_full, i.full_sample_preview)
    {
        return 1.0;
    }
    (i.start_fraction + i.elapsed / i.seconds).clamp(0.0, 1.0)
}

/// `PreviewStrip::isPlaying()`: started and not finished.
pub fn is_playing(position: f64) -> bool {
    position > 0.0 && position < 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(elapsed: f64) -> PositionInput {
        PositionInput {
            started: true,
            seconds: 12.0,
            elapsed,
            ..PositionInput::default()
        }
    }

    // BrowserComponent.cpp: PreviewStrip::position / isPlaying
    #[test]
    fn browser_preview_stops_at_five_seconds_unless_full() {
        assert!(!is_playing(position(audio(0.0))));
        assert!(is_playing(position(audio(2.5))));
        assert!((position(audio(2.5)) - 2.5 / 12.0).abs() < 1e-12);
        // exactly five seconds is the end (`>= limit`), and it stays there
        assert_eq!(position(audio(5.0)), 1.0);
        assert_eq!(position(audio(6.0)), 1.0);
        assert!(!is_playing(position(audio(5.0))));
        // "Full sample preview" plays the file
        let full = PositionInput {
            full_sample_preview: true,
            ..audio(6.0)
        };
        assert!((position(full) - 0.5).abs() < 1e-12);
        assert_eq!(
            position(PositionInput {
                full_sample_preview: true,
                ..audio(12.0)
            }),
            1.0
        );
    }

    #[test]
    fn browser_preview_shift_click_starts_late_and_keeps_the_five_seconds() {
        // 12 s file from the middle: the limit is 5 + 0.5 * 12 = 11 s, so 6 s of it reaches the end
        let half = PositionInput {
            start_fraction: 0.5,
            ..audio(0.0)
        };
        assert!((position(half) - 0.5).abs() < 1e-12);
        assert!((position(PositionInput { elapsed: 3.0, ..half }) - 0.75).abs() < 1e-12);
        assert_eq!(position(PositionInput { elapsed: 6.0, ..half }), 1.0);
        assert_eq!(limit(12.0, 0.5, false, false), 11.0);
        // near the end the file itself is the limit: min (seconds, ...)
        assert_eq!(limit(12.0, 0.9, false, false), 12.0);
        assert_eq!(limit(3.0, 0.0, false, false), 3.0);
        assert_eq!(limit(12.0, 0.0, true, false), 12.0);
        // Alt+Click (to the end) from the middle
        assert!((position(PositionInput {
            play_full: true,
            elapsed: 6.0,
            ..half
        }) - 1.0)
            .abs()
            < 1e-12);
    }

    #[test]
    fn browser_preview_position_of_midi_and_of_the_engine_timing() {
        // MIDI: the player's progress while it plays this file, else 1 once started, 0 before
        let midi = PositionInput {
            midi: true,
            midi_playing_this_file: true,
            midi_progress: 0.4,
            ..PositionInput::default()
        };
        assert!((position(midi) - 0.4).abs() < 1e-12);
        assert!(is_playing(position(midi)));
        assert_eq!(
            position(PositionInput {
                midi_playing_this_file: false,
                started: true,
                ..midi
            }),
            1.0
        );
        assert_eq!(
            position(PositionInput {
                midi_playing_this_file: false,
                started: false,
                ..midi
            }),
            0.0
        );
        // "Preview in time": a negative engine progress means finished; else clamped off the ends
        assert_eq!(position(PositionInput { in_time: Some(-1.0), ..audio(1.0) }), 1.0);
        assert_eq!(position(PositionInput { in_time: Some(0.0), ..audio(1.0) }), 1.0e-6);
        assert_eq!(
            position(PositionInput { in_time: Some(1.0), ..audio(1.0) }),
            1.0 - 1.0e-6
        );
        assert_eq!(position(PositionInput { in_time: Some(0.5), ..audio(1.0) }), 0.5);
        // not started, or a file of no length: nothing to show
        assert_eq!(position(PositionInput::default()), 0.0);
        assert_eq!(
            position(PositionInput {
                started: true,
                seconds: 0.0,
                elapsed: 1.0,
                ..PositionInput::default()
            }),
            0.0
        );
    }
}
