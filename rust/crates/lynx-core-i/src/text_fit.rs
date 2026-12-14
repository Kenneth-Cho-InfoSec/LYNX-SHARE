//! Port of `src/core/TextFit.h`: two small fitting rules for translated texts (no JUCE; the UI measures, these decide).
//!
//! - WG-11: the Pattern toolbar's menu titles in a long language set the hint column's width and pushed toolbar panels
//!   out; before a panel drops, the titles take a smaller size of the condensed face, never below 0.9.
//! - WG-31: a knob caption keeps >= 4 px from its neighbours; longer than its box, it takes the 9 px caption face, on
//!   two lines when it has words to break and its page gave it the room.

/// The scale (<= 1) that fits menu titles of `text_width` px (their `padding` and one px a title for the rounding on top,
/// + 8 px of air after the bar) into `room - panels` px; never below `min_scale`, 1 when they fit as they are.
pub fn menu_squeeze(room: i32, panels: i32, text_width: i32, padding: i32, items: i32, min_scale: f64) -> f64 {
    if text_width <= 0 {
        return 1.0;
    }
    // i64 free and a sanitised bound: f64::clamp panics on NaN or min > max, and i32 inputs can overflow
    let free = room as i64 - panels as i64 - 8 - padding as i64 - items as i64;
    let lo = if min_scale.is_nan() { 1.0 } else { min_scale.clamp(0.0, 1.0) };
    (free as f64 / text_width as f64).clamp(lo, 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionFit {
    /// the caption face (`min_scale` < 1 would allow that much squeeze; LYNX draws text at 1)
    Normal,
    /// the 9 px face on one line (then "…")
    SmallFace,
    /// the 9 px face on two lines
    TwoLines,
}

/// `normal_width`: the caption's width in the caption face; `width`: the width it may take (the knob pitch less 2 px a
/// side).
pub fn caption_fit(normal_width: f32, width: f32, has_space: bool, two_lines_allowed: bool, min_scale: f32) -> CaptionFit {
    if normal_width * min_scale <= width {
        return CaptionFit::Normal;
    }
    if has_space && two_lines_allowed { CaptionFit::TwoLines } else { CaptionFit::SmallFace }
}

#[cfg(test)]
mod tests {
    use super::*;

    // textfit190oo_menu_squeeze_keeps_the_panels_at_1920 (the TextFit part; the toolbar layout lives in the UI)
    #[test]
    fn menu_squeeze_keeps_the_panels_at_1920() {
        const ROOM: i32 = 1904;
        const PANELS: i32 = 1549;
        const ITEMS: i32 = 8;
        const PADDING: i32 = 8 * ITEMS;

        // the condensed titles (~300 px of text) squeezed just enough: every panel stays, the squeeze is >= 0.9
        let scale = menu_squeeze(ROOM, PANELS, 300, PADDING, ITEMS, 0.9);
        assert!(scale >= 0.9 && scale < 1.0);

        // English's titles fit as they are: no squeeze; a menu far too long stops at 0.9 (a panel may drop then)
        assert_eq!(menu_squeeze(ROOM, PANELS, 222, PADDING, ITEMS, 0.9), 1.0);
        assert_eq!(menu_squeeze(ROOM, PANELS, 500, PADDING, ITEMS, 0.9), 0.9);
        assert_eq!(menu_squeeze(ROOM, PANELS, 0, PADDING, ITEMS, 0.9), 1.0);
    }

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed
    }

    // TextFit takes numbers, not text, so "arbitrary input never panics" means arbitrary sizes here.
    #[test]
    fn menu_squeeze_stays_in_range_and_falls_with_a_longer_menu() {
        let mut seed = 42u64;
        for _ in 0..300 {
            let room = (lcg(&mut seed) % 4000) as i32;
            let panels = (lcg(&mut seed) % 4000) as i32;
            let padding = (lcg(&mut seed) % 200) as i32;
            let items = (lcg(&mut seed) % 50) as i32;
            let min = 0.5 + (lcg(&mut seed) % 50) as f64 / 100.0; // 0.5 .. < 1.0
            let mut previous = 1.0;
            for width in [1, 7, 100, 333, 1000, 10000] {
                let s = menu_squeeze(room, panels, width, padding, items, min);
                assert!(s >= min && s <= 1.0);
                assert!(s <= previous + 1e-12, "{s} > {previous}");
                previous = s;
            }
            assert_eq!(menu_squeeze(room, panels, 0, padding, items, min), 1.0);
        }
    }

    #[test]
    fn caption_fit_only_gets_roomier_with_more_space() {
        let mut seed = 7u64;
        for _ in 0..300 {
            let normal = (lcg(&mut seed) % 200) as f32;
            let width = (lcg(&mut seed) % 200) as f32;
            let space = lcg(&mut seed) % 2 == 0;
            let two = lcg(&mut seed) % 2 == 0;
            let fit = caption_fit(normal, width, space, two, 1.0);
            if fit == CaptionFit::Normal {
                assert_eq!(caption_fit(normal, width + 50.0, space, two, 1.0), CaptionFit::Normal);
                assert_eq!(caption_fit(normal * 0.5, width, space, two, 1.0), CaptionFit::Normal);
            } else {
                assert_ne!(caption_fit(normal, width - 50.0, space, two, 1.0), CaptionFit::Normal);
                assert_ne!(caption_fit(normal * 2.0, width, space, two, 1.0), CaptionFit::Normal);
            }
        }
        // degenerate widths never panic
        let _ = caption_fit(f32::NAN, 10.0, true, true, 1.0);
        let _ = caption_fit(f32::INFINITY, f32::NEG_INFINITY, false, false, 1.0);
    }

    #[test]
    fn extreme_inputs_never_panic_and_the_scale_stays_in_range() {
        let mut seed = 0xabcd_1234u64;
        let mins = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0, 0.9, 1.0, 1.5];
        for _ in 0..300 {
            let raw = |seed: &mut u64| lcg(seed) as u32 as i32;
            let (room, panels, padding, items, width) = (raw(&mut seed), raw(&mut seed), raw(&mut seed), raw(&mut seed), raw(&mut seed));
            for &min in &mins {
                let s = menu_squeeze(room, panels, width, padding, items, min);
                assert!((0.0..=1.0).contains(&s), "min={min} -> {s}");
                if min.is_nan() || min >= 1.0 {
                    assert_eq!(s, 1.0, "min={min} disables the squeeze");
                } else if min >= 0.0 {
                    assert!(s >= min && s <= 1.0, "min={min} -> {s}");
                }
            }
            // arbitrary f32 bit patterns (NaN, infinities, negatives) never panic caption_fit
            let bits = |seed: &mut u64| f32::from_bits(lcg(seed) as u32);
            let _ = caption_fit(bits(&mut seed), bits(&mut seed), lcg(&mut seed) % 2 == 0, lcg(&mut seed) % 2 == 0, bits(&mut seed));
        }
        // regression: i32 overflow in `room - panels - ...` and clamp(min > 1 / NaN)
        assert_eq!(menu_squeeze(i32::MAX, -1, 100, 0, 0, 0.9), 1.0);
        assert_eq!(menu_squeeze(i32::MIN, i32::MAX, 100, i32::MAX, i32::MAX, 0.9), 0.9);
        assert_eq!(menu_squeeze(1000, 0, 100, 0, 0, 1.5), 1.0);
        assert_eq!(menu_squeeze(1000, 0, 100, 0, 0, f64::NAN), 1.0);
        // no text (or a negative width) is never squeezed, whatever the other inputs
        for &min in &mins {
            assert_eq!(menu_squeeze(i32::MIN, i32::MAX, 0, i32::MAX, i32::MAX, min), 1.0);
            assert_eq!(menu_squeeze(0, 0, -5, 0, 0, min), 1.0);
        }
    }

    #[test]
    fn width_monotonicity_holds_in_every_argument() {
        let mut seed = 12345u64;
        for _ in 0..200 {
            let room = (lcg(&mut seed) % 4000) as i32;
            let panels = (lcg(&mut seed) % 2000) as i32;
            let padding = (lcg(&mut seed) % 200) as i32;
            let items = (lcg(&mut seed) % 50) as i32;
            let min = (lcg(&mut seed) % 100) as f64 / 100.0; // 0 .. < 1
            // wider text squeezes at least as much; more room at least as little
            let mut by_width = 1.0;
            for width in [1, 7, 100, 333, 1000, 100_000, i32::MAX] {
                let s = menu_squeeze(room, panels, width, padding, items, min);
                assert!(s <= by_width + 1e-12, "{s} > {by_width}");
                by_width = s;
            }
            let mut by_room = 0.0;
            for r in [0, 100, 1000, 4000, i32::MAX] {
                let s = menu_squeeze(r, panels, 500, padding, items, min);
                assert!(s + 1e-12 >= by_room, "{s} < {by_room}");
                by_room = s;
            }
            for extra in [1, 10, 500] {
                assert!(menu_squeeze(room, panels + extra, 500, padding, items, min) <= menu_squeeze(room, panels, 500, padding, items, min) + 1e-12);
                assert!(menu_squeeze(room, panels, 500, padding + extra, items, min) <= menu_squeeze(room, panels, 500, padding, items, min) + 1e-12);
                assert!(menu_squeeze(room, panels, 500, padding, items + extra, min) <= menu_squeeze(room, panels, 500, padding, items, min) + 1e-12);
            }
            // caption_fit: once Normal, a roomier box (or narrower caption, or smaller min_scale) stays Normal,
            // and once not Normal it stays not Normal the other way
            let normal = (lcg(&mut seed) % 200) as f32;
            let mut seen_normal = false;
            for width in [0.0f32, 10.0, 46.0, 100.0, 199.0, 1000.0] {
                let is_normal = caption_fit(normal, width, true, true, 1.0) == CaptionFit::Normal;
                assert!(!seen_normal || is_normal, "Normal must persist as width grows");
                seen_normal |= is_normal;
            }
            let mut seen_not_normal = false;
            for n in [0.0f32, 10.0, 46.0, 100.0, 199.0, 1000.0] {
                let is_normal = caption_fit(n, 46.0, true, true, 1.0) == CaptionFit::Normal;
                assert!(!seen_not_normal || !is_normal, "non-Normal must persist as the caption grows");
                seen_not_normal |= !is_normal;
            }
            let mut seen_not_normal = false;
            for m in [0.0f32, 0.5, 0.8, 1.0] {
                let is_normal = caption_fit(normal, 46.0, true, true, m) == CaptionFit::Normal;
                assert!(!seen_not_normal || !is_normal, "a larger min_scale must not restore Normal");
                seen_not_normal |= !is_normal;
            }
        }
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

    #[test]
    fn caption_fit_edges() {
        // no caption: fits even a zero-width box (only a negative box refuses it)
        assert_eq!(caption_fit(0.0, 0.0, false, false, 1.0), CaptionFit::Normal);
        assert_eq!(caption_fit(0.0, -1.0, false, false, 1.0), CaptionFit::SmallFace);
        // one character (7 px) fits 7 px exactly, not 6.9
        assert_eq!(caption_fit(7.0, 7.0, false, false, 1.0), CaptionFit::Normal);
        assert_eq!(caption_fit(7.0, 6.9, false, false, 1.0), CaptionFit::SmallFace);
        // a huge caption is never Normal in a finite box
        assert_ne!(caption_fit(1e30, 1000.0, true, true, 1.0), CaptionFit::Normal);
        // min_scale 0 makes any caption with a non-negative box Normal (0 <= box)
        for w in [0.0, 10.0, 1e30] {
            assert_eq!(caption_fit(w, 0.0, false, false, 0.0), CaptionFit::Normal);
        }
        // non-finite: NaN never compares <=, infinity does
        assert_eq!(caption_fit(f32::NAN, 10.0, true, false, 1.0), CaptionFit::SmallFace);
        assert_eq!(caption_fit(f32::INFINITY, f32::INFINITY, true, false, 1.0), CaptionFit::Normal);
        assert_eq!(caption_fit(10.0, f32::NAN, true, false, 1.0), CaptionFit::SmallFace);
        // two lines only with both a word break and the room
        assert_eq!(caption_fit(100.0, 10.0, true, true, 1.0), CaptionFit::TwoLines);
        assert_eq!(caption_fit(100.0, 10.0, true, false, 1.0), CaptionFit::SmallFace);
        assert_eq!(caption_fit(100.0, 10.0, false, true, 1.0), CaptionFit::SmallFace);
    }

    // Duplicate audit: lynx-ui-n's toolbar_layout test (crates/lynx-ui-n/src/toolbar_layout.rs:1793)
    // recomputes menuSqueeze inline as ((room - panels - 8 - padding - items) / width).clamp(0.9, 1.0)
    // in i32/f64 instead of calling this function. Pin the two spellings together on inputs where the
    // inline i32 spelling cannot overflow (the 1920 toolbar case and generated neighbours of it).
    #[test]
    fn menu_squeeze_matches_the_toolbar_layout_inline_formula() {
        let inline = |room: i32, panels: i32, width: i32, padding: i32, items: i32| {
            ((room - panels - 8 - padding - items) as f64 / width as f64).clamp(0.9, 1.0)
        };
        let mut seed = 4242u64;
        for _ in 0..500 {
            let room = 1000 + (lcg(&mut seed) % 2000) as i32;
            let panels = (lcg(&mut seed) % 2000) as i32;
            let padding = (lcg(&mut seed) % 200) as i32;
            let items = (lcg(&mut seed) % 50) as i32;
            let width = 1 + (lcg(&mut seed) % 5000) as i32;
            assert_eq!(menu_squeeze(room, panels, width, padding, items, 0.9), inline(room, panels, width, padding, items));
        }
        // the audit's own case: 1904 - 1549 - 8 - 64 - 8 = 275 over 300 px of titles
        assert_eq!(menu_squeeze(1904, 1549, 300, 64, 8, 0.9), inline(1904, 1549, 300, 64, 8));
    }

    // Duplicate audit: lynx-ui-h's FrameKnob spells captionFit split in two
    // (crates/lynx-ui-h/src/frame_knob.rs:54-61: needs = normal > knob - 4 && has_space;
    // uses = needs && height >= 70). On finite widths it must agree with captionFit at
    // min_scale 1: TwoLines exactly when they say the second line is taken. (NaN widths are
    // the one divergence: captionFit treats NaN as not fitting, the split rule's `>` as fitting;
    // covered by caption_fit_edges.)
    #[test]
    fn caption_fit_agrees_with_the_frame_knob_split_rule() {
        let mut seed = 99_001u64;
        for _ in 0..500 {
            let normal = (lcg(&mut seed) % 400) as f32 / 2.0;
            let knob = (lcg(&mut seed) % 400) as f32 / 2.0;
            let has_space = lcg(&mut seed) % 2 == 0;
            let tall = lcg(&mut seed) % 2 == 0;
            let needs = normal > knob - 4.0 && has_space;
            let uses = needs && tall;
            let fit = caption_fit(normal, knob - 4.0, has_space, tall, 1.0);
            assert_eq!(fit == CaptionFit::TwoLines, uses, "{normal} {knob} {has_space} {tall}");
            if !needs {
                assert_eq!(fit == CaptionFit::Normal, normal <= knob - 4.0);
            }
        }
        // the boundary both spellings share: exactly the box fits, one step over does not
        assert_eq!(caption_fit(46.0, 50.0 - 4.0, true, true, 1.0), CaptionFit::Normal);
        assert_eq!(caption_fit(46.5, 50.0 - 4.0, true, true, 1.0), CaptionFit::TwoLines);
        assert_eq!(caption_fit(46.5, 50.0 - 4.0, false, true, 1.0), CaptionFit::SmallFace);
        assert_eq!(caption_fit(46.5, 50.0 - 4.0, true, false, 1.0), CaptionFit::SmallFace);
    }

    #[test]
    fn menu_squeeze_edges() {
        // one-character title with no room left: the floor
        assert_eq!(menu_squeeze(100, 100, 1, 0, 0, 0.9), 0.9);
        // exactly the room: no squeeze; zero or negative free room: the floor
        assert_eq!(menu_squeeze(108, 0, 100, 0, 0, 0.9), 1.0);
        assert_eq!(menu_squeeze(8, 0, 100, 0, 0, 0.9), 0.9);
        assert_eq!(menu_squeeze(0, 0, 100, 0, 0, 0.9), 0.9);
        // huge text stays at the floor; extreme input ratios are 1, not an overflow
        assert_eq!(menu_squeeze(1904, 1549, i32::MAX, 64, 8, 0.9), 0.9);
        assert_eq!(menu_squeeze(i32::MAX, i32::MIN, 300, i32::MIN, i32::MIN, 0.9), 1.0);
        // min_scale is clamped to [0, 1]: a negative one asks for 0
        assert_eq!(menu_squeeze(0, 0, 100, 0, 0, -5.0), 0.0);
        assert_eq!(menu_squeeze(i32::MIN, i32::MAX, 1, i32::MAX, i32::MAX, -5.0), 0.0);
        // away from the clamps, half the text width doubles the scale (the ratio is preserved)
        let narrow = menu_squeeze(500, 200, 400, 0, 0, 0.3);
        let wide = menu_squeeze(500, 200, 800, 0, 0, 0.3);
        assert!(narrow > 0.3 && narrow < 1.0, "{narrow}");
        assert!((narrow - 2.0 * wide).abs() < 1e-12, "{narrow} {wide}");
    }
}
