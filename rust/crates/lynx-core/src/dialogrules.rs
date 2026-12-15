//! LYNX's one dialog system, the rules without JUCE (round 190oo, design review 2: WG-6 and WG-22),
//! and issue #402's scrolling area. Port of `core/DialogRules.h`.

// WG-6: the order of a dialog's buttons, left to right, as indices of the order they were added in.
// `primary` is the Return button (-1: none), `cancel` the Escape one (-1: none). LYNX's order: the
// other buttons as added, then Cancel, the primary at the far right. `as_added` keeps the order
// they were added in (FL's message windows: Yes | No).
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

// WG-6: the dialog's one accent button (its index, -1: none): the Return one; a box without one
// has its first button as the default unless that first one is the Escape button.
pub fn primary_button(count: i32, return_index: i32, escape_index: i32) -> i32 {
    if return_index >= 0 && return_index < count {
        return return_index;
    }
    if count >= 2 && escape_index != 0 { 0 } else { -1 }
}

// WG-22: the device rows a horizontal band `height` logical px tall takes at `scale`: a hairline
// (1 px or less) one row per whole scale step, a thicker band its height rounded, never under one.
pub fn band_rows(height: f32, scale: f32) -> f32 {
    if height <= 1.0 { scale.floor().max(1.0) } else { (height * scale).round().max(1.0) }
}

// Issue #402: a dialog window shorter than its parts scrolls them in an area from `content_top`
// (under the title row) to `limit` (8 px above the button row); `content_bottom` is where they end
// at full height. No area (height 0) when they fit, or when there is no room for one.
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

pub fn scroll_area(content_top: i32, content_bottom: i32, limit: i32) -> ScrollArea {
    if content_bottom <= limit || limit - content_top < 8 {
        return ScrollArea::default();
    }
    ScrollArea { top: content_top, height: limit - content_top, content_height: content_bottom - content_top }
}

#[cfg(test)]
mod tests {
    use super::*;

    // dialog190oo_ok_cancel_put_the_primary_at_the_far_right
    #[test]
    fn ok_cancel_put_the_primary_at_the_far_right() {
        // JUCE's OK / Cancel box: OK (0, Return) and Cancel (1, Escape) -> Cancel | OK
        assert_eq!(button_order(2, 0, 1, false), vec![1, 0]);
        // the sample Pitch window: OK (Return), Reset, Cancel (Escape) -> Reset | Cancel | OK
        assert_eq!(button_order(3, 0, 2, false), vec![1, 2, 0]);
        // without a primary: as added, Cancel last
        assert_eq!(button_order(3, -1, 2, false), vec![0, 1, 2]);
        // a notice: one OK that is both Return and Escape (the primary)
        assert_eq!(button_order(1, 0, -1, false), vec![0]);
        // the record question: Cancel alone (Escape)
        assert_eq!(button_order(1, -1, 0, false), vec![0]);
        assert!(button_order(0, -1, -1, false).is_empty());
    }

    // dialog190oo_one_accent_button_the_return_default
    #[test]
    fn one_accent_button_the_return_default() {
        assert_eq!(primary_button(2, 0, 1), 0); // OK / Cancel: OK (Return)
        assert_eq!(primary_button(3, 0, 2), 0); // Pitch: OK (Return), Reset, Cancel
        assert_eq!(primary_button(1, 0, -1), 0); // a notice's OK (Return and Escape)
        assert_eq!(primary_button(3, -1, 2), 0); // JUCE's three-button box: the first takes the focus and Return
        assert_eq!(primary_button(1, -1, 0), -1); // the record question's lone Cancel stays secondary
        assert_eq!(primary_button(2, -1, 0), -1); // a first button that is the Escape one is no default
        assert_eq!(primary_button(0, -1, -1), -1);
    }

    // dialog190oo_fl_messages_keep_their_order
    #[test]
    fn fl_messages_keep_their_order() {
        // FL's Yes | No (Yes = Return, No = Escape) stays as FL shows it
        assert_eq!(button_order(2, 0, 1, true), vec![0, 1]);
        assert_eq!(button_order(3, 0, 2, true), vec![0, 1, 2]);
    }

    // dialog190oo_bands_land_on_whole_device_rows
    #[test]
    fn bands_land_on_whole_device_rows() {
        assert_eq!(band_rows(3.0, 1.5), 5.0); // the strip @150 (was 4.5 rows)
        assert_eq!(band_rows(1.0, 1.5), 1.0); // the divider @150 (was 1.5 rows)
        assert_eq!(band_rows(3.0, 1.25), 4.0);
        assert_eq!(band_rows(1.0, 1.25), 1.0);
        assert_eq!(band_rows(3.0, 2.0), 6.0); // whole scales as before
        assert_eq!(band_rows(1.0, 2.0), 2.0);
        assert_eq!(band_rows(1.0, 2.5), 2.0);
        assert_eq!(band_rows(1.0, 0.75), 1.0); // never under one row
    }

    // crashes190vl_402_dialog_parts_scroll_above_the_buttons
    #[test]
    fn dialog_parts_scroll_above_the_buttons() {
        // at the full height the parts fit: no scrolling area
        assert!(!scroll_area(45, 520, 520).scrolls());
        assert!(!scroll_area(45, 300, 520).scrolls());
        // one pixel short: they scroll, from under the title row to 8 px above the buttons
        let short_by_one = scroll_area(45, 520, 519);
        assert!(short_by_one.scrolls() && short_by_one.top == 45 && short_by_one.height == 474 && short_by_one.content_height == 475);
        // yannik's About, 219 px tall: the button row at 219 - 48
        let about = scroll_area(45, 560, 219 - 48 - 8);
        assert!(about.scrolls() && about.height == 118 && about.content_height == 515 && about.top + about.height <= 219 - 48);
        // no room at all for an area (under 8 px)
        assert!(!scroll_area(45, 560, 50).scrolls());
        assert!(!scroll_area(45, 560, 30).scrolls());
        assert!(scroll_area(45, 560, 53).scrolls() && scroll_area(45, 560, 53).height == 8);
    }
}
