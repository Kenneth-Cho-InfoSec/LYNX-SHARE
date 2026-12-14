//! The non-drawing logic of `FrameKnob` in `src/ui/ChannelSettings.cpp`: the value a knob shows while
//! automation plays, its normalised arc value, the header look's geometry and its caption fitting.
//!
//! The knob itself (drag, wheel, menu, painting) is the host's; these are the laws it applies.

use crate::geom::RectF;

/// The header look's knob diameter and the caption's top, px (C++ `headerKnob` / `headerCaptionTop`).
pub const HEADER_KNOB: f32 = 30.0;
pub const HEADER_CAPTION_TOP: f32 = 34.0;

/// What a knob's automation target means for the shown value (the C++ `shownValue` branches).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShownKind {
    /// Any other target: the automation value itself.
    #[default]
    Plain,
    /// A pan target: FL's 0…1 shown as −1…1.
    Pan,
    /// The Levels adjustment: 0…1 over the knob's own range.
    Adjust,
    /// The channel's PITCH: 0…1 over FL's ±48 semitones (the knob shows semitones).
    Pitch,
}

/// The value a knob shows for an automation value, or `None` when the target has no special mapping
/// (the caller then keeps the knob's own getter).
///
/// `pitch` is the PITCH knob's shown semitones when the host can compute it (`channelPitchShift` plus
/// `channelPitchSemitones`); `None` falls back to the raw automation value as the C++ does when the
/// channel is gone.
pub fn shown_automation(kind: ShownKind, value: f32, minimum: f64, maximum: f64, pitch: Option<f64>) -> Option<f64> {
    match kind {
        ShownKind::Plain => None,
        ShownKind::Pan => Some(value as f64 * 2.0 - 1.0),
        ShownKind::Adjust => Some(minimum + value as f64 * (maximum - minimum)),
        ShownKind::Pitch => Some(pitch.unwrap_or(value as f64)),
    }
}

/// The knob's arc value for a shown value: 0…1 over its range (0 for an empty range).
pub fn value01(shown: f64, minimum: f64, maximum: f64) -> f32 {
    ((shown - minimum) / (maximum - minimum).max(1e-9)).clamp(0.0, 1.0) as f32
}

/// The header look's digit badge: 40 px wide (28 when it joins a knob at its left), 26 px tall, 5 px down.
pub fn badge_area(width: f32, join_left: bool) -> RectF {
    let w = if join_left { 28.0 } else { 40.0 };
    RectF::new(if join_left { 0.0 } else { width / 2.0 - w / 2.0 }, 5.0, w, 26.0)
}

/// Whether a caption needs two lines in a knob of `knob_width`: it keeps 2 px a side, and only a
/// caption with a word break can take the second line (C++ `captionNeedsTwoLines`).
pub fn caption_needs_two_lines(normal_width: f32, knob_width: f32, has_space: bool) -> bool {
    normal_width > knob_width - 4.0 && has_space
}

/// Whether the caption is drawn on two lines: it was laid out for two and the knob is tall enough.
pub fn caption_uses_two_lines(two_line_caption: bool, height: f32) -> bool {
    two_line_caption && height >= 70.0
}

/// The value line under a knob: a text in several units keeps only its first when it does not fit
/// (C++ `paint`: the hint bar keeps the whole).
pub fn squeezed_value_text<'a>(text: &'a str, area_width: f32, text_width: f32) -> &'a str {
    if text.contains(' ') && text_width > area_width {
        text.split(' ').next().unwrap_or(text)
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automation_values_follow_the_target() {
        assert_eq!(shown_automation(ShownKind::Plain, 0.5, 0.0, 1.0, None), None);
        assert_eq!(shown_automation(ShownKind::Pan, 0.5, -1.0, 1.0, None), Some(0.0));
        assert_eq!(shown_automation(ShownKind::Pan, 0.25, -1.0, 1.0, None), Some(-0.5));
        // the Levels adjustment: 0…1 over the knob's range (0…2 for the volume multiplier)
        assert_eq!(shown_automation(ShownKind::Adjust, 0.5, 0.0, 2.0, None), Some(1.0));
        assert_eq!(shown_automation(ShownKind::Adjust, 0.25, -24.0, 24.0, None), Some(-12.0));
        // PITCH: the host's semitones, else the raw value
        assert_eq!(shown_automation(ShownKind::Pitch, 0.5, -48.0, 48.0, Some(3.5)), Some(3.5));
        assert_eq!(shown_automation(ShownKind::Pitch, 0.5, -48.0, 48.0, None), Some(0.5));
    }

    #[test]
    fn arc_value_is_clamped_to_the_range() {
        assert_eq!(value01(0.5, 0.0, 1.0), 0.5);
        assert_eq!(value01(-1.0, 0.0, 1.0), 0.0);
        assert_eq!(value01(2.0, 0.0, 1.0), 1.0);
        assert_eq!(value01(0.0, 0.0, 0.0), 0.0); // an empty range never divides by zero
    }

    #[test]
    fn the_header_badge_joins_or_centres() {
        assert_eq!(badge_area(100.0, false), RectF::new(30.0, 5.0, 40.0, 26.0));
        assert_eq!(badge_area(100.0, true), RectF::new(0.0, 5.0, 28.0, 26.0));
        assert_eq!(badge_area(0.0, false), RectF::new(-20.0, 5.0, 40.0, 26.0));
    }

    #[test]
    fn caption_fitting_keeps_two_px_a_side() {
        // fits: no second line
        assert!(!caption_needs_two_lines(42.0, 50.0, true));
        // too wide, with a word break: two lines
        assert!(caption_needs_two_lines(60.0, 50.0, true));
        // too wide, one word: the small face instead
        assert!(!caption_needs_two_lines(60.0, 50.0, false));
        // exactly the box: fits
        assert!(!caption_needs_two_lines(46.0, 50.0, true));
        // the second line only with the room (the page must give 70 px)
        assert!(caption_uses_two_lines(true, 70.0));
        assert!(!caption_uses_two_lines(true, 64.0));
        assert!(!caption_uses_two_lines(false, 90.0));
    }

    #[test]
    fn a_value_in_several_units_shows_its_first_when_squeezed() {
        assert_eq!(squeezed_value_text("100% 0.0dB 1.00", 100.0, 120.0), "100%");
        assert_eq!(squeezed_value_text("100% 0.0dB 1.00", 100.0, 80.0), "100% 0.0dB 1.00");
        assert_eq!(squeezed_value_text("Centered", 10.0, 90.0), "Centered"); // no space: nothing to drop
        assert_eq!(squeezed_value_text("", 10.0, 90.0), "");
    }
}
