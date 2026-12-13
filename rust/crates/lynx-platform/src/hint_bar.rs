//! The hint bar's text: markup parsing (`[LMB]`, `[Ctrl]` tokens), the plain-text form, the item layout into one or
//! two lines, and the posted / notice hint state. Port of the JUCE-free logic of `src/ui/HintBar.cpp` (plus the
//! header-only `src/core/HintMarkup.h` it reads); the bar's paint and its JUCE tooltip window are host glue.

use crate::value_control::Hint;
use crate::window_places::Rect;

// --- markup (core/HintMarkup.h) ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentKind {
    Text,
    Mouse,
    Key,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub kind: SegmentKind,
    pub value: String,
}

pub fn is_mouse_token(t: &str) -> bool {
    matches!(t, "LMB" | "2xLMB" | "RMB" | "MMB" | "Wheel")
}

pub fn is_token(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 10
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-')
}

/// Splits text into runs of text and glyph tokens (adjacent text merged).
pub fn parse(text: &str) -> Vec<Segment> {
    fn add_text(out: &mut Vec<Segment>, s: &str) {
        if s.is_empty() {
            return;
        }
        if let Some(last) = out.last_mut() {
            if last.kind == SegmentKind::Text {
                last.value.push_str(s);
                return;
            }
        }
        out.push(Segment { kind: SegmentKind::Text, value: s.to_string() });
    }
    let mut out: Vec<Segment> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < text.len() {
        let Some(open) = text[i..].find('[').map(|p| p + i) else {
            add_text(&mut out, &text[i..]);
            break;
        };
        let Some(close) = text[open + 1..].find(']').map(|p| p + open + 1) else {
            add_text(&mut out, &text[i..]);
            break;
        };
        let token = &text[open + 1..close];
        if !is_token(token) {
            add_text(&mut out, &text[i..=open]);
            i = open + 1;
            continue;
        }
        add_text(&mut out, &text[i..open]);
        out.push(Segment {
            kind: if is_mouse_token(token) { SegmentKind::Mouse } else { SegmentKind::Key },
            value: token.to_string(),
        });
        i = close + 1;
        let _ = bytes;
    }
    out
}

/// The text without markup ("[Ctrl][LMB]" -> "Ctrl+click"); `words` names LMB, 2xLMB, RMB, MMB and Wheel.
pub fn plain(text: &str, words: &[&str]) -> String {
    const MICE: [&str; 5] = ["LMB", "2xLMB", "RMB", "MMB", "Wheel"];
    let segments = parse(text);
    let mut out = String::new();
    for (i, s) in segments.iter().enumerate() {
        match s.kind {
            SegmentKind::Text => out.push_str(&s.value),
            SegmentKind::Key => {
                out.push_str(&s.value);
                if i + 1 < segments.len() && segments[i + 1].kind != SegmentKind::Text {
                    out.push('+');
                }
            }
            SegmentKind::Mouse => {
                if let Some(m) = MICE.iter().position(|m| *m == s.value) {
                    out.push_str(words.get(m).copied().unwrap_or(&s.value));
                }
            }
        }
    }
    out
}

// --- the bar's layout ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Word,
    Mouse,
    Key,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: ItemKind,
    pub text: String,
    pub gap: f32,
    pub width: f32,
    /// The hint's subject ("Volume" in "Volume: drag...").
    pub title: bool,
}

pub fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x2e80..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef)
}

/// Closing punctuation stays on the previous line.
pub fn no_line_start(c: char) -> bool {
    const MARKS: &str = "、。，．：；！？）」』】〉》ー";
    MARKS.contains(c) || matches!(c, ')' | ',' | '.' | ':' | ';' | '!' | '?')
}

/// The hint text as drawable items. `width` measures a run of text in the given font (the host's glyphs).
pub fn make_items(text: &str, width: impl Fn(&str, bool) -> f32, glyph: f32) -> Vec<(Item, bool)> {
    // (Item, is_key_font)
    let mut items = Vec::new();
    let space = width(" ", false);
    let mut title_end = -1i32;
    {
        let colon = text.find(": ").map(|i| i as i32);
        let wide = text.find('：').map(|i| i as i32);
        let colon = match (colon, wide) {
            (Some(c), Some(w)) => Some(c.min(w)),
            (c, w) => c.or(w),
        };
        let dash = text.find(" - ").map(|i| i as i32);
        let bracket = text.find('[').map(|i| i as i32);
        let first = match (colon, dash) {
            (Some(c), Some(d)) => Some(c.min(d)),
            (c, d) => c.or(d),
        };
        if let Some(first) = first {
            if first > 0 && first < 48 && bracket.map_or(true, |b| first < b) {
                title_end = first + if Some(first) == colon { 1 } else { 0 };
            }
        }
    }
    let mut consumed = 0i32;
    let mut pending_gap = 0.0f32;
    for segment in parse(text) {
        if segment.kind != SegmentKind::Text {
            let key = segment.kind == SegmentKind::Key;
            let w = if key {
                width(&segment.value, true) + 8.0
            } else {
                glyph + if segment.value == "2xLMB" { width("x2", true) + 1.0 } else { 0.0 }
            };
            items.push((
                Item { kind: if key { ItemKind::Key } else { ItemKind::Mouse }, text: segment.value.clone(), gap: pending_gap, width: w, title: false },
                key,
            ));
            pending_gap = 0.0;
            consumed += segment.value.len() as i32 + 2;
            continue;
        }
        let value = segment.value;
        let chars: Vec<char> = value.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let mut spaces = 0;
            while i < chars.len() && chars[i] == ' ' {
                spaces += 1;
                i += 1;
            }
            pending_gap += if spaces == 0 { 0.0 } else if spaces == 1 { space } else { space * 2.5 };
            let start = i;
            while i < chars.len() && chars[i] != ' ' {
                i += 1;
            }
            let mut from = start;
            while from < i {
                let mut to = from + 1;
                if !is_cjk(chars[from]) {
                    while to < i && !is_cjk(chars[to]) {
                        to += 1;
                    }
                }
                while to < i && no_line_start(chars[to]) {
                    to += 1;
                }
                let piece: String = chars[from..to].iter().collect();
                let title = title_end > 0 && consumed + (from as i32) < title_end;
                items.push((Item { kind: ItemKind::Word, width: width(&piece, false), text: piece, gap: pending_gap, title }, false));
                pending_gap = 0.0;
                from = to;
            }
        }
        consumed += value.chars().count() as i32;
    }
    items
}

/// Splits items into at most `max_lines` lines of `width`; `None` if they do not fit.
pub fn lay_out(items: &[(Item, bool)], width: f32, max_lines: usize) -> Option<Vec<Vec<(Item, bool)>>> {
    let mut lines: Vec<Vec<(Item, bool)>> = vec![Vec::new()];
    let mut x = 0.0f32;
    let mut i = 0;
    while i < items.len() {
        let mut end = i + 1;
        while end < items.len() && (items[end - 1].0.kind != ItemKind::Word || (items[end].0.kind != ItemKind::Word && items[end].0.gap == 0.0)) {
            end += 1;
        }
        let mut chunk_width = 0.0f32;
        for j in i..end {
            chunk_width += if j == i { 0.0 } else { items[j].0.gap } + items[j].0.width;
        }
        let needed = if lines.last().unwrap().is_empty() { 0.0 } else { items[i].0.gap } + chunk_width;
        if !lines.last().unwrap().is_empty() && x + needed > width {
            if lines.len() == max_lines {
                return None;
            }
            lines.push(Vec::new());
            x = 0.0;
        }
        for j in i..end {
            let mut item = items[j].clone();
            if lines.last().unwrap().is_empty() {
                item.0.gap = 0.0;
            }
            x += item.0.gap + item.0.width;
            lines.last_mut().unwrap().push(item);
        }
        i = end;
    }
    if x <= width { Some(lines) } else { None }
}

// --- posted hints -------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct Posted {
    hint: Hint,
    until: f64,
}

#[derive(Clone, Debug, Default)]
pub struct HintState {
    posted: Posted,
    notice: Posted,
}

impl HintState {
    pub fn post(&mut self, hint: Hint, hold_ms: i32, now_ms: f64) {
        self.posted = Posted { hint, until: now_ms + hold_ms as f64 };
    }

    /// A message a gesture's end or a hover does not replace.
    pub fn post_notice(&mut self, hint: Hint, hold_ms: i32, now_ms: f64) {
        self.notice = Posted { hint, until: now_ms + hold_ms as f64 };
    }

    pub fn clear(&mut self) {
        self.posted = Posted::default();
    }

    pub fn shown(&self, now_ms: f64) -> Option<Hint> {
        if self.notice.until > 0.0 && now_ms < self.notice.until && !self.notice.hint.is_empty() {
            return Some(self.notice.hint.clone());
        }
        if self.posted.until > 0.0 && now_ms < self.posted.until && !self.posted.hint.is_empty() {
            return Some(self.posted.hint.clone());
        }
        None
    }
}

/// The gesture words of a value control's hint.
pub fn value_gestures() -> &'static str {
    "[LMB] drag  [Ctrl] fine  [Wheel] step  [Alt][LMB] reset  [2xLMB] type  [RMB] menu"
}

/// Replaces an old gesture phrase by [`value_gestures`] (the phrases stay translated in the app).
pub fn with_markup(text: &str, old_phrase: &str, gestures: &str) -> String {
    if !old_phrase.is_empty() && text.contains(old_phrase) {
        text.replace(old_phrase, gestures)
    } else {
        text.to_string()
    }
}

// --- quick tips ---------------------------------------------------------------------------------

pub const TIP_HEIGHT: i32 = 20;
const TIP_PAD_X: f32 = 7.0;
const TIP_GAP: f32 = 8.0;
const TIP_CAP_PAD: f32 = 8.0;
const TIP_WRAP_WIDTH: f32 = 560.0;

/// The bubble's size (the tip is "name" or "name\tkey"; a long one wraps).
pub fn quick_tip_size(tip: &str, measure: impl Fn(&str, bool) -> f32) -> Rect {
    let wraps = !tip.contains('\t') && measure(tip, false) + 2.0 * TIP_PAD_X > TIP_WRAP_WIDTH;
    if wraps {
        // one line per ~TIP_WRAP_WIDTH of text (the host's text layout does the real wrap)
        let lines = ((measure(tip, false) / (TIP_WRAP_WIDTH - 2.0 * TIP_PAD_X)).ceil() as i32).max(1);
        return Rect::new(0, 0, TIP_WRAP_WIDTH.ceil() as i32 + 2, lines * 15 + 10);
    }
    let (name, key) = match tip.split_once('\t') {
        Some((n, k)) => (n, k),
        None => (tip, ""),
    };
    let mut w = measure(name, false) + 2.0 * TIP_PAD_X;
    if !key.is_empty() {
        w += TIP_GAP + measure(key, true) + TIP_CAP_PAD;
    }
    Rect::new(0, 0, w.ceil() as i32 + 2, TIP_HEIGHT)
}

/// The bubble's place: under the control, above it when there is no room, kept inside `area`.
pub fn quick_tip_bounds(tip: &str, target: Rect, area: Rect, measure: impl Fn(&str, bool) -> f32) -> Rect {
    let size = quick_tip_size(tip, measure);
    let mut x = target.x + target.w / 2 - size.w / 2;
    let mut y = target.y + target.h + 5;
    if y + size.h > area.y + area.h {
        y = target.y - 5 - size.h;
    }
    x = x.clamp(area.x, area.x + (area.w - size.w).max(0));
    y = y.clamp(area.y, area.y + (area.h - size.h).max(0));
    Rect::new(x, y, size.w, size.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_control::HintMark;

    fn measure(text: &str, key: bool) -> f32 {
        text.chars().count() as f32 * if key { 8.0 } else { 7.0 }
    }

    #[test]
    fn markup_tokens_parse_as_the_core_does() {
        let segments = parse("Volume: [LMB] drag [Ctrl][F5] [nope nope] [x]");
        assert_eq!(segments[0], Segment { kind: SegmentKind::Text, value: "Volume: ".into() });
        assert_eq!(segments[1], Segment { kind: SegmentKind::Mouse, value: "LMB".into() });
        assert_eq!(segments[2], Segment { kind: SegmentKind::Text, value: " drag ".into() });
        assert_eq!(segments[3].kind, SegmentKind::Key);
        assert_eq!(segments[4].value, "F5");
        // "[nope nope]" is not a token: its bracket stays text, then [x] is one
        assert!(segments.iter().any(|s| s.kind == SegmentKind::Text && s.value.contains("[nope nope] ")));
        assert_eq!(segments.last().unwrap(), &Segment { kind: SegmentKind::Key, value: "x".into() });
        assert!(is_token("Ctrl+Shift") && !is_token("nope nope") && !is_token(""));
        assert!(is_mouse_token("2xLMB") && !is_mouse_token("Ctrl"));
    }

    #[test]
    fn plain_writes_plus_only_between_tokens() {
        let words = ["click", "double-click", "right-click", "middle-click", "wheel"];
        assert_eq!(plain("[Ctrl][LMB] fine", &words), "Ctrl+click fine");
        assert_eq!(plain("[Alt]+[LMB]", &words), "Alt+click");
        assert_eq!(plain("[RMB] menu [Wheel]", &words), "right-click menu wheel");
        assert_eq!(plain("no markup", &words), "no markup");
    }

    #[test]
    fn items_split_words_keys_and_the_title() {
        let items = make_items("Volume: [LMB] drag [Ctrl] fine  [Wheel] step", measure, 15.0);
        let words: Vec<_> = items.iter().map(|(i, _)| i.text.as_str()).collect();
        assert_eq!(words, ["Volume:", "LMB", "drag", "Ctrl", "fine", "Wheel", "step"]);
        assert!(items[0].0.title && !items[2].0.title);
        assert_eq!(items[3].0.kind, ItemKind::Key);
        assert_eq!(items[5].0.kind, ItemKind::Mouse);
        assert_eq!(items[3].0.width, measure("Ctrl", true) + 8.0);
        // two spaces = a wider break
        assert_eq!(items[5].0.gap, measure(" ", false) * 2.5);
    }

    #[test]
    fn cjk_breaks_per_character_and_keeps_punctuation() {
        let items = make_items("音量：[LMB]", measure, 15.0);
        let words: Vec<_> = items.iter().filter(|(i, _)| i.kind == ItemKind::Word).map(|(i, _)| i.text.as_str()).collect();
        assert_eq!(words, ["音", "量："]); // the punctuation stays with the previous item
    }

    #[test]
    fn layout_wraps_and_reports_when_it_does_not_fit() {
        let items = make_items("[LMB] drag  [Ctrl] fine  [Wheel] step", measure, 15.0);
        let wide = lay_out(&items, 1000.0, 1).unwrap();
        assert_eq!(wide.len(), 1);
        let two = lay_out(&items, 90.0, 3).unwrap();
        assert!(two.len() > 1 && two.len() <= 3);
        assert!(lay_out(&items, 5.0, 1).is_none());
    }

    #[test]
    fn posted_and_notice_hints_expire() {
        let mut state = HintState::default();
        let hint = Hint { text: "drag".into(), value: "50%".into(), ..Hint::default() };
        state.post(hint.clone(), 100, 1000.0);
        assert_eq!(state.shown(1050.0), Some(hint.clone()));
        assert_eq!(state.shown(1150.0), None);
        state.post(hint.clone(), 100, 1000.0);
        let notice = Hint { text: "saved".into(), mark: HintMark::Warning, ..Hint::default() };
        state.post_notice(notice.clone(), 500, 1050.0);
        assert_eq!(state.shown(1100.0), Some(notice)); // the notice wins
        assert_eq!(state.shown(1600.0), None);
        state.post(hint.clone(), 100, 2000.0);
        state.clear();
        assert_eq!(state.shown(2000.0), None);
    }

    #[test]
    fn gesture_phrase_and_quick_tip_geometry() {
        assert_eq!(with_markup("x drag (Ctrl: fine), wheel, Alt+click resets y", "drag (Ctrl: fine), wheel, Alt+click resets", value_gestures()),
                   format!("x {} y", value_gestures()));
        assert_eq!(with_markup("plain", "nothing", value_gestures()), "plain");
        let size = quick_tip_size("Volume\tCtrl+V", measure);
        assert_eq!(size.h, TIP_HEIGHT);
        assert_eq!(size.w, (measure("Volume", false) + 2.0 * TIP_PAD_X + TIP_GAP + measure("Ctrl+V", true) + TIP_CAP_PAD).ceil() as i32 + 2);
        let bounds = quick_tip_bounds("tip", Rect::new(100, 100, 20, 10), Rect::new(0, 0, 400, 300), measure);
        assert_eq!(bounds.y, 115);
        // no room below: above
        let above = quick_tip_bounds("tip", Rect::new(100, 290, 20, 10), Rect::new(0, 0, 400, 300), measure);
        assert!(above.y + above.h <= 290);
    }
}
