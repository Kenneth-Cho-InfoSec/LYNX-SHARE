//! Port of the title layout of `src/ui/PluginSkin.cpp` (round 170k2, 190in): the look of a
//! plugin name per style, the size it fits at, the narrowest box that shows it whole, and the
//! one-line / "Fruity" over the rest / ellipsis decision. Measuring and drawing the glyphs are
//! host glue: the caller passes its font's width.

use crate::skin::Style;

/// Smaller than this a header name stops reading as a title.
pub const TITLE_MIN_SIZE: f32 = 10.0;

/// The prefix that may go to a small line above the name.
const KNOWN_PREFIX: &str = "Fruity ";

/// How a style sets a plugin's name (its size for a box this high, kerning, capitals, padding).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleLook {
    pub nominal: f32,
    pub kerning: f32,
    pub pad: f32,
    pub upper: bool,
}

pub fn title_look(style: Style, height: f32) -> TitleLook {
    match style {
        Style::Neon => TitleLook {
            nominal: (height * 0.74).clamp(14.0, 21.0),
            kerning: 0.06,
            pad: 4.0,
            upper: false,
        },
        Style::Hardware => TitleLook {
            nominal: (height * 0.56).clamp(12.0, 16.0),
            kerning: 0.08,
            pad: 16.0,
            upper: true,
        },
        Style::Vivid => TitleLook {
            nominal: (height * 0.72).clamp(14.0, 20.0),
            kerning: 0.03,
            pad: 3.5,
            upper: true,
        },
        _ => TitleLook {
            nominal: (height * 0.62).clamp(13.0, 18.0),
            kerning: 0.02,
            pad: 2.0,
            upper: false,
        },
    }
}

/// The width of `name` at `size` in `look`'s font, padding included. `measure(size, text, kerning)`
/// is the host's string width (JUCE's `GlyphArrangement::getStringWidth`).
pub fn title_width(look: &TitleLook, name: &str, size: f32, measure: impl Fn(f32, &str, f32) -> f32) -> f32 {
    let text = if look.upper { name.to_uppercase() } else { name.to_string() };
    measure(size, &text, look.kerning) + look.pad
}

/// The largest size from the style's own down to `min_size` at which the name fits `width`; 0 when
/// even `min_size` does not.
pub fn fitting_size(
    look: &TitleLook,
    name: &str,
    width: f32,
    min_size: f32,
    measure: impl Fn(f32, &str, f32) -> f32,
) -> f32 {
    let mut size = look.nominal;
    while size >= min_size - 0.01 {
        // (a pixel of slack: drawText rounds its own way)
        if title_width(look, name, size, &measure) <= width - 1.0 {
            return size;
        }
        size -= 0.5;
    }
    0.0
}

/// The prefix that may go to a small line above the name ("Fruity" of "Fruity Blood Overdrive"),
/// or 0. Needs a real name after it.
pub fn title_prefix_length(name: &str) -> usize {
    let n = KNOWN_PREFIX.len();
    let starts = name.len() >= n
        && name.is_char_boundary(n)
        && name[..n].eq_ignore_ascii_case(KNOWN_PREFIX);
    if starts && name.chars().count() > n + 2 { n } else { 0 }
}

/// The narrowest box that still shows the whole name: the widest any style needs at the smallest
/// title size (a window's minimum size does not change with the style).
pub fn title_min_width(name: &str, height: f32, measure: impl Fn(f32, &str, f32) -> f32) -> f32 {
    let prefix = title_prefix_length(name);
    let mut most = 0.0f32;
    for style in [Style::Glow, Style::Neon, Style::Hardware, Style::Vivid] {
        let width = if prefix > 0 && height >= 20.0 && style != Style::Hardware {
            // round 190in: one-line badge
            let low = title_look(style, height * 0.7);
            title_width(&low, &name[prefix..], TITLE_MIN_SIZE, &measure)
        } else {
            title_width(&title_look(style, height), name, TITLE_MIN_SIZE, &measure)
        };
        most = most.max(width);
    }
    most.ceil() + 2.0
}

/// What the title does with the name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TitlePlan {
    /// One line at `size`; `clipped` when even that needs an ellipsis.
    OneLine { size: f32, clipped: bool },
    /// The known prefix on a small line above the rest of the name.
    TwoLines {
        prefix_size: f32,
        /// Where the prefix line starts (the box is trimmed by the host).
        prefix_left: f32,
        prefix_width: f32,
        rest_size: f32,
    },
}

/// What the last title did (the shots read it).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct TitleFit {
    /// The name's width at the style's size.
    pub need: f32,
    /// The box's width.
    pub have: f32,
    /// The size used.
    pub size: f32,
    pub lines: i32,
    /// Drawn with an ellipsis.
    pub clipped: bool,
}

/// `titleText`'s decision for `name` in a `width` × `height` box: one line at the style's size or
/// a little smaller, else the prefix above the rest, else one line at the smallest size.
pub fn title_plan(
    style: Style,
    name: &str,
    width: f32,
    height: f32,
    measure: impl Fn(f32, &str, f32) -> f32,
) -> (TitlePlan, TitleFit) {
    let look = title_look(style, height);
    let mut fit = TitleFit {
        need: title_width(&look, name, look.nominal, &measure),
        have: width,
        size: look.nominal,
        lines: 1,
        clipped: false,
    };
    // 1. one line, the style's size or a little smaller
    let first_min = TITLE_MIN_SIZE.max(look.nominal * 0.75);
    let size = fitting_size(&look, name, width, first_min, &measure);
    if size > 0.0 {
        fit.size = size;
        return (TitlePlan::OneLine { size, clipped: false }, fit);
    }
    // 2. a known prefix ("Fruity") on a small line above, the rest below it (round 190in, design190ia
    // FW-10: not for the Hardware style, whose badge has one form: one line, the whole FL name)
    let prefix = title_prefix_length(name);
    if prefix > 0 && height >= 20.0 && style != Style::Hardware {
        let rest = &name[prefix..];
        let low_look = title_look(style, height - height * 0.36);
        let size = fitting_size(&low_look, rest, width, TITLE_MIN_SIZE, &measure);
        if size > 0.0 {
            let top_height = height * 0.36;
            let prefix_size = (top_height * 0.95).max(8.0);
            let prefix_text = name[..prefix].trim().to_uppercase();
            let prefix_width = measure(prefix_size, &prefix_text, 0.12) + 4.0;
            fit.size = size;
            fit.lines = 2;
            return (
                TitlePlan::TwoLines {
                    prefix_size,
                    prefix_left: if low_look.pad > 8.0 { 4.0 } else { 1.0 },
                    prefix_width,
                    rest_size: size,
                },
                fit,
            );
        }
    }
    // 3. one line at the smallest title size (ellipsis only when even that does not fit)
    let size = TITLE_MIN_SIZE.max(fitting_size(&look, name, width, TITLE_MIN_SIZE, &measure));
    fit.size = size;
    fit.clipped = title_width(&look, name, size, &measure) > width + 0.5;
    (TitlePlan::OneLine { size, clipped: fit.clipped }, fit)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host font where every character is 0.6 em wide and kerning widens the line by its factor.
    fn mono(size: f32, text: &str, kerning: f32) -> f32 {
        size * 0.6 * text.chars().count() as f32 * (1.0 + kerning)
    }

    #[test]
    fn look_clamps_each_style() {
        let h = 30.0;
        assert_eq!(title_look(Style::Neon, h).nominal, 21.0); // 22.2 clamped
        assert_eq!(title_look(Style::Hardware, h).nominal, 16.0); // 16.8 clamped
        assert_eq!(title_look(Style::Vivid, h).nominal, 20.0); // 21.6 clamped
        assert_eq!(title_look(Style::Glow, h).nominal, 18.0); // 18.6 clamped
        assert_eq!(title_look(Style::Themed, h), title_look(Style::Glow, h)); // default branch
        // a short header hits the floors, a tall one the ceilings
        assert_eq!(title_look(Style::Neon, 10.0).nominal, 14.0);
        assert_eq!(title_look(Style::Hardware, 10.0).nominal, 12.0);
        assert_eq!(title_look(Style::Vivid, 10.0).nominal, 14.0);
        assert_eq!(title_look(Style::Glow, 10.0).nominal, 13.0);
        assert_eq!(title_look(Style::Neon, 100.0).nominal, 21.0);
        // capitals and padding belong to the style
        assert!(title_look(Style::Hardware, h).upper);
        assert!(title_look(Style::Vivid, h).upper);
        assert!(!title_look(Style::Glow, h).upper);
        assert_eq!(title_look(Style::Hardware, h).pad, 16.0);
        assert_eq!(title_look(Style::Vivid, h).pad, 3.5);
    }

    #[test]
    fn only_a_real_fruity_name_has_a_prefix() {
        assert_eq!(title_prefix_length("Fruity Blood Overdrive"), 7);
        assert_eq!(title_prefix_length("fruity compressor"), 7);
        assert_eq!(title_prefix_length("Blood Overdrive"), 0);
        // the rest must be a name, not two more letters
        assert_eq!(title_prefix_length("Fruity X"), 0);
        assert_eq!(title_prefix_length("Fruity"), 0);
    }

    #[test]
    fn fitting_steps_down_by_half_a_point() {
        let look = title_look(Style::Glow, 18.0); // nominal 13, pad 2, kerning .02
        let name = "EQ";
        // width(size) = size * 0.6 * 2 * 1.02 + 2 = 1.224 * size + 2
        assert_eq!(fitting_size(&look, name, 20.0, TITLE_MIN_SIZE, mono), 13.0);
        assert_eq!(fitting_size(&look, name, 10.0, TITLE_MIN_SIZE, mono), 0.0); // 1.224 * 10 + 2 > 9
        // the shortest width that fits at the minimum: 1.224 * 10.5 + 2 <= w - 1
        assert_eq!(fitting_size(&look, name, 15.0, TITLE_MIN_SIZE, mono), 0.0);
        assert_eq!(fitting_size(&look, name, 15.5, TITLE_MIN_SIZE, mono), 10.0);
        assert_eq!(fitting_size(&look, name, 16.0, TITLE_MIN_SIZE, mono), 10.5);
        assert_eq!(fitting_size(&look, name, 120.0, TITLE_MIN_SIZE, mono), 13.0);
    }

    #[test]
    fn min_width_is_the_widest_style_at_the_smallest_size() {
        // "Fruity Blood Overdrive", height 30: Hardware is the only style that does not use the
        // prefix line, and the full name in its wide badge is the widest need.
        let name = "Fruity Blood Overdrive";
        let h = 30.0;
        let hw = title_look(Style::Hardware, h);
        let need = title_width(&hw, name, TITLE_MIN_SIZE, mono);
        assert_eq!(title_min_width(name, h, mono), need.ceil() + 2.0);
        // without a prefix the whole name is measured in every style
        let plain = "Blood Overdrive";
        let most = [Style::Glow, Style::Neon, Style::Hardware, Style::Vivid]
            .into_iter()
            .map(|s| title_width(&title_look(s, h), plain, TITLE_MIN_SIZE, mono))
            .fold(0.0f32, f32::max);
        assert_eq!(title_min_width(plain, h, mono), most.ceil() + 2.0);
    }

    #[test]
    fn plan_one_line_shrinks_then_keeps_the_style() {
        let (plan, fit) = title_plan(Style::Glow, "Fruity Blood Overdrive", 300.0, 30.0, mono);
        assert_eq!(plan, TitlePlan::OneLine { size: 18.0, clipped: false });
        assert_eq!((fit.lines, fit.clipped, fit.have), (1, false, 300.0));
        assert_eq!(fit.size, 18.0);
        assert_eq!(fit.need, title_width(&title_look(Style::Glow, 30.0), "Fruity Blood Overdrive", 18.0, mono));
    }

    #[test]
    fn plan_two_lines_when_the_prefix_fits_the_rest() {
        // 170 px: the whole name cannot fit, even at the first pass's minimum
        let (plan, fit) = title_plan(Style::Glow, "Fruity Blood Overdrive", 170.0, 30.0, mono);
        let low_look = title_look(Style::Glow, 30.0 - 30.0 * 0.36);
        let rest_size = fitting_size(&low_look, "Blood Overdrive", 170.0, TITLE_MIN_SIZE, mono);
        assert_eq!(fit.lines, 2);
        assert_eq!(fit.size, rest_size);
        match plan {
            TitlePlan::TwoLines { prefix_size, prefix_left, prefix_width, rest_size: r } => {
                assert_eq!(r, rest_size);
                assert_eq!(prefix_size, (30.0f32 * 0.36 * 0.95).max(8.0));
                assert_eq!(prefix_left, if low_look.pad > 8.0 { 4.0 } else { 1.0 });
                assert_eq!(prefix_width, mono(prefix_size, "FRUITY", 0.12) + 4.0);
            }
            other => panic!("expected two lines, got {other:?}"),
        }
        // the Hardware badge never splits
        let (hardware, _) = title_plan(Style::Hardware, "Fruity Blood Overdrive", 170.0, 30.0, mono);
        assert!(matches!(hardware, TitlePlan::OneLine { .. }));
        // below 20 px there is no room for the small line either
        let (short, _) = title_plan(Style::Glow, "Fruity Blood Overdrive", 170.0, 19.0, mono);
        assert!(matches!(short, TitlePlan::OneLine { .. }));
    }

    #[test]
    fn plan_marks_a_clipped_fallback() {
        // a name without a prefix: the two-line path cannot help, so the fallback decides
        let (plan, fit) = title_plan(Style::Glow, "Blood Overdrive", 80.0, 30.0, mono);
        assert_eq!(plan, TitlePlan::OneLine { size: TITLE_MIN_SIZE, clipped: true });
        assert_eq!((fit.size, fit.lines, fit.clipped), (TITLE_MIN_SIZE, 1, true));
        // the same smallest size, just inside half a pixel of slack: no ellipsis
        let (plan, fit) = title_plan(Style::Glow, "Blood Overdrive", 100.0, 30.0, mono);
        assert_eq!(plan, TitlePlan::OneLine { size: 10.5, clipped: false });
        assert!(!fit.clipped);
        assert!(fit.need > 100.0); // the width at the style's size is wider than the box
    }
}
