//! Round 190oo (design review 2): two small fitting rules for translated texts (no JUCE; the UI
//! measures, these decide). Port of `core/TextFit.h`.

// The scale (<= 1) that fits menu titles of `text_width` px (their padding and one px a title for
// the rounding on top, + 8 px of air after the bar) into `room - panels` px; never below
// `min_scale`, 1 when they fit as they are.
pub fn menu_squeeze(room: i32, panels: i32, text_width: i32, padding: i32, items: i32, min_scale: f64) -> f64 {
    if text_width <= 0 {
        return 1.0;
    }
    let free = room - panels - 8 - padding - items;
    (free as f64 / text_width as f64).clamp(min_scale, 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionFit {
    Normal,    // the caption face (`min_scale` < 1 would allow that much squeeze; LYNX draws text at 1)
    SmallFace, // the 9 px face on one line (then "…")
    TwoLines,  // the 9 px face on two lines
}

// `normal_width`: the caption's width in the caption face; `box`: the width it may take (the knob
// pitch less 2 px a side).
pub fn caption_fit(normal_width: f32, box_width: f32, has_space: bool, two_lines_allowed: bool, min_scale: f32) -> CaptionFit {
    if normal_width * min_scale <= box_width {
        return CaptionFit::Normal;
    }
    if has_space && two_lines_allowed {
        CaptionFit::TwoLines
    } else {
        CaptionFit::SmallFace
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // textfit190oo_menu_squeeze_keeps_the_panels_at_1920 (the TextFit lines; the toolbar layout is another slice)
    #[test]
    fn menu_squeeze_keeps_the_panels_at_1920() {
        const ROOM: i32 = 1904;
        const PANELS: i32 = 1549;
        const PADDING: i32 = 8 * 8; // 8 items
        const ITEMS: i32 = 8;
        // the condensed titles (~300 px of text) squeezed just enough: every panel stays, the squeeze is >= 0.9
        let scale = menu_squeeze(ROOM, PANELS, 300, PADDING, ITEMS, 0.9);
        assert!(scale >= 0.9 && scale < 1.0);
        // English's titles fit as they are: no squeeze; a menu far too long stops at 0.9 (a panel may drop then)
        assert_eq!(menu_squeeze(ROOM, PANELS, 222, PADDING, ITEMS, 0.9), 1.0);
        assert_eq!(menu_squeeze(ROOM, PANELS, 500, PADDING, ITEMS, 0.9), 0.9);
        assert_eq!(menu_squeeze(ROOM, PANELS, 0, PADDING, ITEMS, 0.9), 1.0);
    }

    // textfit190oo_knob_captions
    #[test]
    fn knob_captions() {
        // the Misc page: 50 px pitch, 46 px for the caption
        assert_eq!(caption_fit(40.0, 46.0, true, true, 1.0), CaptionFit::Normal); // en "CUT GROUP"
        assert_eq!(caption_fit(57.0, 46.0, false, true, 1.0), CaptionFit::SmallFace); // de "WIEDERHOLEN"
        assert_eq!(caption_fit(57.0, 46.0, false, true, 0.8), CaptionFit::Normal); // (the old 80 % rule, when asked)
        assert_eq!(caption_fit(46.0, 46.0, false, true, 1.0), CaptionFit::Normal); // fits exactly
        assert_eq!(caption_fit(69.0, 46.0, true, true, 1.0), CaptionFit::TwoLines); // ru "ГРУППА ОБРЕЗКИ"
        assert_eq!(caption_fit(69.0, 46.0, true, false, 1.0), CaptionFit::SmallFace); // no room for a second line
        assert_eq!(caption_fit(65.0, 46.0, false, true, 1.0), CaptionFit::SmallFace); // one long word never breaks
    }
}
