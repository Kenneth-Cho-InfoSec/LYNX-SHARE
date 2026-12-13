//! LYNX's one dialog system, the rules without JUCE. Port of `src/core/DialogRules.h`.

/// The order of a dialog's buttons, left to right, as indices of the order they were added in.
///
/// `primary` is the Return button (-1: none), `cancel` the Escape one (-1: none). LYNX's order:
/// the other buttons as added, then Cancel, the primary at the far right. `as_added` keeps the
/// order they were added in (FL's message windows: Yes | No).
pub fn button_order(count: i32, primary: i32, cancel: i32, as_added: bool) -> Vec<i32> {
    let mut order = Vec::new();
    for i in 0..count {
        if as_added || (i != primary && i != cancel) {
            order.push(i);
        }
    }
    if !as_added {
        if cancel >= 0 && cancel < count && cancel != primary {
            order.push(cancel);
        }
        if primary >= 0 && primary < count {
            order.push(primary);
        }
    }
    order
}

/// Which button is the dialog's one accent button (its index, -1: none): the Return one.
///
/// A box without one (JUCE's three-button boxes, the plugin crash prompt) has its first button as
/// the default, the one the keyboard focus and so Return go to, unless that first one is the
/// Escape button (the record question's lone Cancel).
pub fn primary_button(count: i32, return_index: i32, escape_index: i32) -> i32 {
    if return_index >= 0 && return_index < count {
        return return_index;
    }
    if count >= 2 && escape_index != 0 { 0 } else { -1 }
}

/// The device rows a horizontal band `height` logical px tall takes at `scale`.
///
/// A whole number, so it lands on whole physical pixels: a hairline (1 px or less) one row per
/// whole scale step (1 @150, 2 @200), a thicker band its height rounded (the 3 px strip: 5 rows
/// @150, 6 @200), never less than one row.
pub fn band_rows(height: f32, scale: f32) -> f32 {
    if height <= 1.0 {
        scale.floor().max(1.0)
    } else {
        (height * scale).round().max(1.0)
    }
}

/// A scroll area for a dialog window shorter than its parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollArea {
    pub top: i32,
    pub height: i32,
    pub content_height: i32,
}

impl ScrollArea {
    pub fn scrolls(&self) -> bool {
        self.height > 0
    }
}

/// The parts scroll in an area from `content_top` (under the title row) to `limit` (8 px above the
/// button row); `content_bottom` is where they end at full height. No area (height 0) when they fit,
/// or when the window has no room for one (under 8 px): the window then shows what it can.
pub fn scroll_area(content_top: i32, content_bottom: i32, limit: i32) -> ScrollArea {
    if content_bottom <= limit || limit - content_top < 8 {
        return ScrollArea::default();
    }
    ScrollArea {
        top: content_top,
        height: limit - content_top,
        content_height: content_bottom - content_top,
    }
}

#[cfg(test)]
mod tests {
    // tests/DialogRules190ooTests.inc
    use super::*;

    #[test]
    fn dialog190oo_ok_cancel_put_the_primary_at_the_far_right() {
        assert_eq!(button_order(2, 0, 1, false), vec![1, 0]);
        assert_eq!(button_order(3, 0, 2, false), vec![1, 2, 0]);
        assert_eq!(button_order(3, -1, 2, false), vec![0, 1, 2]);
        assert_eq!(button_order(3, 0, 2, false), vec![1, 2, 0]);
        assert_eq!(button_order(1, 0, -1, false), vec![0]);
        assert_eq!(button_order(1, -1, 0, false), vec![0]);
        assert!(button_order(0, -1, -1, false).is_empty());
    }

    #[test]
    fn dialog190oo_one_accent_button_the_return_default() {
        assert_eq!(primary_button(2, 0, 1), 0);
        assert_eq!(primary_button(3, 0, 2), 0);
        assert_eq!(primary_button(1, 0, -1), 0);
        assert_eq!(primary_button(3, -1, 2), 0);
        assert_eq!(primary_button(1, -1, 0), -1);
        assert_eq!(primary_button(2, -1, 0), -1);
        assert_eq!(primary_button(0, -1, -1), -1);
    }

    #[test]
    fn dialog190oo_fl_messages_keep_their_order() {
        assert_eq!(button_order(2, 0, 1, true), vec![0, 1]);
        assert_eq!(button_order(3, 0, 2, true), vec![0, 1, 2]);
    }

    #[test]
    fn dialog190oo_bands_land_on_whole_device_rows() {
        assert_eq!(band_rows(3.0, 1.5), 5.0);
        assert_eq!(band_rows(1.0, 1.5), 1.0);
        assert_eq!(band_rows(3.0, 1.25), 4.0);
        assert_eq!(band_rows(1.0, 1.25), 1.0);
        assert_eq!(band_rows(3.0, 2.0), 6.0);
        assert_eq!(band_rows(1.0, 2.0), 2.0);
        assert_eq!(band_rows(1.0, 2.5), 2.0);
        assert_eq!(band_rows(1.0, 0.75), 1.0);
    }

    // tests/Crashes190vlTests.inc (issue #402)
    #[test]
    fn crashes190vl_402_dialog_parts_scroll_above_the_buttons() {
        assert!(!scroll_area(45, 520, 520).scrolls());
        assert!(!scroll_area(45, 300, 520).scrolls());
        let short_by_one = scroll_area(45, 520, 519);
        assert!(short_by_one.scrolls());
        assert_eq!((short_by_one.top, short_by_one.height, short_by_one.content_height), (45, 474, 475));
        let about = scroll_area(45, 560, 219 - 48 - 8);
        assert!(about.scrolls() && about.height == 118 && about.content_height == 515);
        assert!(about.top + about.height <= 219 - 48);
        assert!(!scroll_area(45, 560, 50).scrolls());
        assert!(!scroll_area(45, 560, 30).scrolls());
        assert!(scroll_area(45, 560, 53).scrolls() && scroll_area(45, 560, 53).height == 8);
    }
}
