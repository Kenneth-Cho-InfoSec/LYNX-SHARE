//! LYNX's one dialog system, the rules without JUCE: the title row and body geometry, whole-device-pixel bands, the
//! sentence with its highlighted name, the button access letters and widths, the button row, the window height and the
//! scrolling area of a window shorter than its parts. Port of the pure logic of `src/ui/DialogFrame.h` (and
//! `src/core/DialogRules.h`); the JUCE window and painting are host glue.

use crate::window_places::Rect;

pub const TITLE_ROW_HEIGHT: i32 = 44;
pub const ACCENT_STRIP: i32 = 3;
pub const PADDING: i32 = 24;
pub const BUTTON_HEIGHT: i32 = 28;
pub const MIN_BUTTON_WIDTH: i32 = 76;
pub const BUTTON_GAP: i32 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// A top-level dialog window: square corners.
    #[default]
    Window,
    /// A card inside the main window: rounded, with a shadow.
    Overlay,
    /// The tour's coachmark: rounded, with a shadow and the accent outline (no strip).
    Coach,
}

/// The title row of a card (below the strip, above the divider).
pub fn title_row(card: Rect) -> Rect {
    Rect::new(card.x, card.y + ACCENT_STRIP, card.w, TITLE_ROW_HEIGHT - ACCENT_STRIP)
}

/// The area under the title row.
pub fn body_of(card: Rect) -> Rect {
    Rect::new(card.x, card.y + TITLE_ROW_HEIGHT + 1, card.w, (card.h - TITLE_ROW_HEIGHT - 1).max(0))
}

/// The rows a band takes on whole device pixels (a 1 px hairline stays one device row per whole scale step).
pub fn band_rows(height: f32, scale: f32) -> f32 {
    if height <= 1.0 {
        scale.floor().max(1.0)
    } else {
        (height * scale).round().max(1.0)
    }
}

/// A band snapped to whole device pixels: (left, top, width, rows). At a whole scale it is the plain band.
pub fn band_pixels(x: f32, y: f32, width: f32, height: f32, scale: f32) -> (f32, f32, f32, f32) {
    if scale <= 0.0 || (scale - scale.round()).abs() < 0.01 {
        return (x, y, width, height);
    }
    let left = (x * scale).round();
    let right = ((x + width) * scale).round();
    let top = (y * scale).round();
    (left / scale, top / scale, (right - left) / scale, band_rows(height, scale) / scale)
}

/// One run of a sentence: plain text, or the file name in the accent colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emphasis {
    Plain,
    Accent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentencePart {
    pub text: String,
    pub emphasis: Emphasis,
}

/// "Save changes to {0}?" split so the name is highlighted; without a `{0}` the whole text is plain.
pub fn sentence(text: &str, name: &str) -> Vec<SentencePart> {
    let Some(at) = text.find("{0}") else {
        return vec![SentencePart { text: text.to_string(), emphasis: Emphasis::Plain }];
    };
    let mut out = Vec::new();
    if at > 0 {
        out.push(SentencePart { text: text[..at].to_string(), emphasis: Emphasis::Plain });
    }
    out.push(SentencePart { text: name.to_string(), emphasis: Emphasis::Accent });
    if at + 3 < text.len() {
        out.push(SentencePart { text: text[at + 3..].to_string(), emphasis: Emphasis::Plain });
    }
    out
}

/// A dialog button's access letter: the first letter of its text no other button took (lower case), with aliases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccessButton {
    pub text: String,
    pub aliases: String,
    pub letter_index: i32,
}

impl AccessButton {
    pub fn new(text: &str, aliases: &str) -> Self {
        Self { text: text.to_string(), aliases: aliases.to_lowercase(), letter_index: -1 }
    }

    pub fn letter(&self) -> Option<char> {
        if self.letter_index >= 0 && (self.letter_index as usize) < self.text.chars().count() {
            self.text.chars().nth(self.letter_index as usize).map(|c| c.to_ascii_lowercase())
        } else {
            None
        }
    }
}

/// Gives every button its access letter, in order: the first letter (or digit) no other button took.
pub fn assign_access_letters(buttons: &mut [AccessButton]) {
    for i in 0..buttons.len() {
        let text: Vec<char> = buttons[i].text.chars().collect();
        for (at, c) in text.iter().enumerate() {
            let c = c.to_ascii_lowercase();
            if !c.is_alphanumeric() {
                continue;
            }
            let taken = buttons.iter().enumerate().any(|(j, other)| {
                j != i && (other.letter() == Some(c) || other.aliases.contains(c))
            });
            if !taken {
                buttons[i].letter_index = at as i32;
                break;
            }
        }
    }
}

/// The width of a dialog button: its text plus 32, at least 76.
pub fn button_width_for(text: &str, text_width: f32) -> i32 {
    (text_width.ceil() as i32 + 32).max(MIN_BUTTON_WIDTH).max(if text.is_empty() { MIN_BUTTON_WIDTH } else { 0 })
}

/// The buttons' row at the bottom right (or centred), in order.
pub fn button_row(bounds: Rect, widths: &[i32], centred: bool) -> Vec<Rect> {
    let row = Rect::new(bounds.x + PADDING, bounds.y + bounds.h - 20 - BUTTON_HEIGHT, bounds.w - 2 * PADDING, BUTTON_HEIGHT);
    let total: i32 = widths.iter().sum::<i32>() + BUTTON_GAP * (widths.len().saturating_sub(1) as i32);
    let mut x = if centred { row.x + (row.w - total) / 2 } else { row.x + row.w - total };
    let mut out = Vec::new();
    for w in widths {
        out.push(Rect::new(x, row.y, *w, BUTTON_HEIGHT));
        x += w + BUTTON_GAP;
    }
    out
}

/// The window's height from its parts: title row, sentence, contents and buttons, with margins.
pub fn dialog_height(sentence_height: i32, has_sentence: bool, has_icon: bool, contents: &[i32], has_buttons: bool) -> i32 {
    let mut h = TITLE_ROW_HEIGHT + 1 + 20;
    if has_sentence {
        h += sentence_height.max(if has_icon { 32 } else { 0 }) + 16;
    }
    for c in contents {
        h += *c + 12;
    }
    if has_buttons {
        h += 8 + BUTTON_HEIGHT;
    }
    h + 20
}

/// A dialog window shorter than its parts: the scrolling area between the title row and the button row.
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

/// No area when the parts fit, or when the window has no room for one (under 8 px).
pub fn scroll_area(content_top: i32, content_bottom: i32, limit: i32) -> ScrollArea {
    if content_bottom <= limit || limit - content_top < 8 {
        return ScrollArea::default();
    }
    ScrollArea { top: content_top, height: limit - content_top, content_height: content_bottom - content_top }
}

/// Where the sentence starts after the round sign: (icon box, text area).
pub fn sentence_areas(area: Rect, has_icon: bool, text_height: i32) -> (Option<Rect>, Rect) {
    let mut text = area;
    if !has_icon {
        return (None, text);
    }
    let box_ = Rect::new(text.x, text.y, 32.min(text.w), 32.min(text.h));
    text.x += 32;
    text.w = (text.w - 32).max(0);
    text.x += 14;
    text.w = (text.w - 14).max(0);
    if text_height < 32 {
        text.y += (32 - text_height) / 2;
    }
    (Some(box_), text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_geometry() {
        let card = Rect::new(10, 20, 400, 300);
        assert_eq!(title_row(card), Rect::new(10, 23, 400, 41));
        assert_eq!(body_of(card), Rect::new(10, 65, 400, 255));
        assert_eq!(body_of(Rect::new(0, 0, 10, 10)), Rect::new(0, 45, 10, 0));
    }

    #[test]
    fn bands_snap_to_device_pixels() {
        assert_eq!(band_rows(3.0, 1.0), 3.0);
        assert_eq!(band_rows(3.0, 1.5), 5.0);
        assert_eq!(band_rows(1.0, 1.5), 1.0);
        assert_eq!(band_rows(1.0, 2.0), 2.0);
        assert_eq!(band_pixels(10.0, 20.0, 3.0, 3.0, 2.0), (10.0, 20.0, 3.0, 3.0));
        let (x, y, w, r) = band_pixels(10.0, 20.0, 3.0, 1.0, 1.5);
        assert!((x - 10.0).abs() < 1.0e-6 && (y - 20.0).abs() < 1.0e-6);
        assert!(w > 0.0 && (r - 1.0 / 1.5).abs() < 1.0e-6);
    }

    #[test]
    fn the_sentence_highlights_the_name() {
        assert_eq!(
            sentence("Save changes to {0}?", "Song.lynx"),
            vec![
                SentencePart { text: "Save changes to ".into(), emphasis: Emphasis::Plain },
                SentencePart { text: "Song.lynx".into(), emphasis: Emphasis::Accent },
                SentencePart { text: "?".into(), emphasis: Emphasis::Plain },
            ]
        );
        assert_eq!(sentence("Nothing here", "x"), vec![SentencePart { text: "Nothing here".into(), emphasis: Emphasis::Plain }]);
        assert_eq!(sentence("{0} at the end", "name").len(), 2);
    }

    #[test]
    fn access_letters_are_unique() {
        let mut buttons = vec![AccessButton::new("Save", "y"), AccessButton::new("Discard", "n"), AccessButton::new("Cancel", "")];
        assign_access_letters(&mut buttons);
        assert_eq!(buttons[0].letter(), Some('s'));
        assert_eq!(buttons[1].letter(), Some('d'));
        assert_eq!(buttons[2].letter(), Some('c'));
        // a conflict moves to the next letter
        let mut same = vec![AccessButton::new("Save", ""), AccessButton::new("Support", "")];
        assign_access_letters(&mut same);
        assert_eq!(same[0].letter(), Some('s'));
        assert_eq!(same[1].letter(), Some('u'));
        // the alias takes a letter too
        let mut alias = vec![AccessButton::new("Yes", "y"), AccessButton::new("Apply", "")];
        assign_access_letters(&mut alias);
        assert_eq!(alias[0].letter(), Some('y')); // "Yes" gets y, then "Apply" cannot
        assert_eq!(alias[1].letter_index, 0); // "Apply" keeps a (the alias y took no a)
    }

    #[test]
    fn button_widths_and_the_row() {
        assert_eq!(button_width_for("OK", 10.0), 76);
        assert_eq!(button_width_for("A long button", 100.0), 132);
        let bounds = Rect::new(0, 0, 400, 300);
        let row = button_row(bounds, &[80, 100], false);
        assert_eq!(row.len(), 2);
        assert_eq!(row[1].x + row[1].w, 400 - 24);
        assert_eq!(row[0].x, row[1].x - 8 - 80);
        let centred = button_row(bounds, &[80, 100], true);
        let total = 80 + 8 + 100;
        assert_eq!(centred[0].x, 24 + (400 - 48 - total) / 2);
    }

    #[test]
    fn the_height_from_the_parts() {
        assert_eq!(dialog_height(0, false, false, &[], false), 44 + 1 + 20 + 20);
        assert_eq!(dialog_height(20, true, false, &[], true), 44 + 1 + 20 + 20 + 16 + 8 + 28 + 20);
        assert_eq!(dialog_height(10, true, true, &[], false), 44 + 1 + 20 + 32 + 16 + 20); // the icon's height wins
        assert_eq!(dialog_height(0, false, false, &[50, 30], false), 44 + 1 + 20 + 50 + 12 + 30 + 12 + 20);
    }

    #[test]
    fn the_scroll_area_only_when_the_parts_do_not_fit() {
        assert_eq!(scroll_area(45, 200, 260), ScrollArea::default());
        let a = scroll_area(45, 300, 260);
        assert!(a.scrolls());
        assert_eq!(a, ScrollArea { top: 45, height: 215, content_height: 255 });
        assert_eq!(scroll_area(45, 300, 50), ScrollArea::default()); // no room
        assert_eq!(scroll_area(45, 300, 52), ScrollArea::default()); // 7 px is under the 8 px rule
    }

    #[test]
    fn the_sentence_sits_after_the_sign() {
        let area = Rect::new(10, 20, 300, 40);
        let (icon, text) = sentence_areas(area, false, 20);
        assert_eq!(icon, None);
        assert_eq!(text, area);
        let (icon, text) = sentence_areas(area, true, 32);
        assert_eq!(icon, Some(Rect::new(10, 20, 32, 32)));
        assert_eq!(text, Rect::new(56, 20, 254, 40));
        let (_, short) = sentence_areas(area, true, 10);
        assert_eq!(short.y, 20 + (32 - 10) / 2);
    }
}
