//! Port of `src/ui/Notices.cpp`: LYNX's non-blocking notices. The card model (kind, stripe, height, hold time, the
//! hover that keeps it), the small queue (at most three, an id replaces its card, a host switch clears it), the stacking
//! at the window's lower right, and the two worded notices. Drawing and the real timers are host glue.

use crate::render::{Paint, Rect};

pub const CARD_WIDTH: i32 = 380;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoticeKind {
    #[default]
    Info,
    Done,
    Problem,
}

#[derive(Clone, Debug, Default)]
pub struct Notice {
    pub kind: NoticeKind,
    /// one line: what happened
    pub text: String,
    /// a second line: a file name, what to do
    pub detail: String,
    /// the button's caption
    pub action_text: String,
    /// 0: 6 s, a problem 10 s
    pub hold_ms: i32,
    /// the same id replaces the notice shown
    pub id: String,
}

impl Notice {
    pub fn hold(&self) -> i32 {
        if self.hold_ms > 0 {
            self.hold_ms
        } else if self.kind == NoticeKind::Problem {
            10_000
        } else {
            6_000
        }
    }

    pub fn has_action(&self) -> bool {
        !self.action_text.is_empty()
    }

    pub fn stripe(&self) -> StripeColour {
        match self.kind {
            NoticeKind::Done => StripeColour::LedOn,
            NoticeKind::Problem => StripeColour::Warning,
            NoticeKind::Info => StripeColour::Accent,
        }
    }
}

/// Which theme colour the card's stripe takes (the host resolves it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripeColour {
    LedOn,
    Warning,
    Accent,
}

/// One card as the window shows it.
#[derive(Clone, Debug)]
pub struct NoticeCard {
    pub notice: Notice,
    pub hovered: bool,
    /// ms left before it closes by itself (the host counts it down; hovering stops it)
    pub remaining_ms: i32,
}

impl NoticeCard {
    pub fn new(notice: Notice) -> Self {
        let remaining_ms = notice.hold();
        Self { notice, hovered: false, remaining_ms }
    }

    /// `idealHeight`: the text(s), the action button and the padding, at least 44.
    pub fn ideal_height(&self, text_height: impl Fn(&str) -> i32) -> i32 {
        let mut h = 14 + text_height(&self.notice.text);
        if !self.notice.detail.is_empty() {
            h += 3 + text_height(&self.notice.detail);
        }
        if self.notice.has_action() {
            h += 8 + 24;
        }
        (h + 12).max(44)
    }

    pub fn text_area(&self, height: i32) -> Rect {
        Rect::new(20, 12, CARD_WIDTH - 60, height - 24)
    }

    pub fn close_button(&self) -> Rect {
        Rect::new(CARD_WIDTH - 30, 6, 24, 22)
    }

    pub fn action_button(&self, height: i32, text_width: i32) -> Rect {
        let w = (text_width + 24).min(CARD_WIDTH - 40);
        Rect::new(self.text_area(height).x, height - 12 - 24, w, 24)
    }

    pub fn mouse_enter(&mut self) {
        self.hovered = true;
    }

    pub fn mouse_exit(&mut self) {
        self.hovered = false;
        self.remaining_ms = self.notice.hold();
    }

    /// The timer tick: closes unless the mouse is over it. Returns whether it should close now.
    pub fn tick(&mut self, elapsed_ms: i32) -> bool {
        if self.hovered {
            return false;
        }
        self.remaining_ms -= elapsed_ms;
        self.remaining_ms <= 0
    }

    /// The card's painting: background, stripe, texts and the button (the widgets are host glue).
    pub fn paint(&self, p: &mut impl Paint, height: i32, bg3: u32, border_strong: u32, text_primary: u32, text_secondary: u32, stripe: u32, text_height: impl Fn(&str) -> i32) {
        p.fill_rounded_rect(Rect::new(0, 0, CARD_WIDTH, height), 6.0, bg3);
        p.stroke_rounded_rect(Rect::new(0, 0, CARD_WIDTH, height), 6.0, border_strong);
        p.fill_rounded_rect(Rect::new(6, 6, 4, height - 12), 2.0, stripe);
        let mut r = self.text_area(height);
        let th = text_height(&self.notice.text);
        p.draw_text(Rect::new(r.x, r.y, r.w, th), &self.notice.text, text_primary, false);
        r.y += th;
        if !self.notice.detail.is_empty() {
            r.y += 3;
            let dh = text_height(&self.notice.detail);
            p.draw_text(Rect::new(r.x, r.y, r.w, dh), &self.notice.detail, text_secondary, false);
        }
    }
}

/// The notice queue: at most three cards, newest at the bottom.
#[derive(Clone, Debug, Default)]
pub struct Notices {
    pub cards: Vec<NoticeCard>,
    /// the host window the cards belong to
    pub host_shown: Option<u64>,
}

pub const MAX_CARDS: usize = 3;

impl Notices {
    /// `notify`: a notice for a new host clears the old ones, an id replaces its card, and only three show.
    /// Returns whether the notice was added.
    pub fn notify(&mut self, notice: Notice, host: Option<u64>) -> bool {
        match host {
            None => return false,
            Some(h) => {
                if self.host_shown != Some(h) {
                    self.clear();
                    self.host_shown = Some(h);
                }
            }
        }
        if !notice.id.is_empty() {
            if let Some(i) = self.cards.iter().position(|c| c.notice.id == notice.id) {
                self.cards.remove(i);
            }
        }
        while self.cards.len() >= MAX_CARDS {
            self.cards.remove(0);
        }
        self.cards.push(NoticeCard::new(notice));
        true
    }

    /// A card closed (its own button or its timer): removed later, once its button is off the stack.
    pub fn remove(&mut self, id: &str) -> bool {
        if let Some(i) = self.cards.iter().position(|c| c.notice.id == id || c.notice.text == id) {
            self.cards.remove(i);
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.cards.clear();
    }

    /// `place`: the lower right, 52 px over the bottom (the hint bar), the newest at the bottom.
    pub fn place(&self, window: Rect, mut ideal_height: impl FnMut(&NoticeCard) -> i32) -> Vec<Rect> {
        let mut bottom = window.h - 52;
        let mut out = Vec::new();
        for card in self.cards.iter().rev() {
            let h = ideal_height(card);
            out.push(Rect::new(window.w - CARD_WIDTH - 16, bottom - h, CARD_WIDTH, h));
            bottom -= h + 8;
        }
        out
    }

    pub fn count(&self) -> usize {
        self.cards.len()
    }

    pub fn card(&self, index: usize) -> Option<&NoticeCard> {
        self.cards.get(index)
    }
}

/// "Couldn't open <plugin>" with its detail and, when the Plugin manager can open, its button.
pub fn plugin_not_loaded(plugin_name: &str, has_manager: bool) -> Notice {
    Notice {
        kind: NoticeKind::Problem,
        id: "plugin.notLoaded".into(),
        text: if plugin_name.is_empty() { "Couldn't open this plugin".into() } else { format!("Couldn't open {plugin_name}") },
        detail: "It isn't installed on this computer, or it hasn't been scanned yet. Its slot stays as it is in the project.".into(),
        action_text: if has_manager { "Plugin manager...".into() } else { String::new() },
        ..Notice::default()
    }
}

/// "Saved <what>" with the file's name and, when it exists, "Show in folder".
pub fn saved_file(what: &str, file_name: &str, exists: bool) -> Notice {
    Notice {
        kind: NoticeKind::Done,
        id: "file.saved".into(),
        text: what.into(),
        detail: file_name.into(),
        action_text: if exists { "Show in folder".into() } else { String::new() },
        ..Notice::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NullPaint;

    fn notice(id: &str) -> Notice {
        Notice { id: id.into(), text: format!("text {id}"), ..Notice::default() }
    }

    #[test]
    fn hold_times_follow_the_kind() {
        assert_eq!(Notice::default().hold(), 6000);
        assert_eq!(Notice { kind: NoticeKind::Problem, ..Notice::default() }.hold(), 10000);
        assert_eq!(Notice { hold_ms: 500, ..Notice::default() }.hold(), 500);
        assert_eq!(Notice { kind: NoticeKind::Done, ..Notice::default() }.stripe(), StripeColour::LedOn);
        assert_eq!(Notice { kind: NoticeKind::Problem, ..Notice::default() }.stripe(), StripeColour::Warning);
        assert_eq!(Notice::default().stripe(), StripeColour::Accent);
    }

    #[test]
    fn an_id_replaces_its_card() {
        let mut n = Notices::default();
        assert!(n.notify(notice("a"), Some(1)));
        assert!(n.notify(notice("b"), Some(1)));
        assert!(n.notify(notice("a"), Some(1)));
        assert_eq!(n.count(), 2);
        assert_eq!(n.card(1).unwrap().notice.id, "a");
    }

    #[test]
    fn at_most_three_and_the_oldest_goes() {
        let mut n = Notices::default();
        for id in ["a", "b", "c", "d"] {
            n.notify(notice(id), Some(1));
        }
        assert_eq!(n.count(), 3);
        assert_eq!(n.card(0).unwrap().notice.id, "b");
        assert_eq!(n.card(2).unwrap().notice.id, "d");
    }

    #[test]
    fn a_new_host_clears_the_cards() {
        let mut n = Notices::default();
        n.notify(notice("a"), Some(1));
        n.notify(notice("b"), Some(2));
        assert_eq!(n.count(), 1);
        assert_eq!(n.host_shown, Some(2));
        assert!(!n.notify(notice("c"), None), "no host: nothing shows");
        assert_eq!(n.count(), 1);
    }

    #[test]
    fn cards_stack_up_from_the_lower_right() {
        let mut n = Notices::default();
        n.notify(Notice { text: "one".into(), ..Notice::default() }, Some(1));
        n.notify(Notice { text: "two".into(), ..Notice::default() }, Some(1));
        let rects = n.place(Rect::new(0, 0, 1000, 800), |_| 60);
        assert_eq!(rects[0], Rect::new(1000 - 380 - 16, 800 - 52 - 60, 380, 60), "the newest at the bottom");
        assert_eq!(rects[1], Rect::new(1000 - 380 - 16, 800 - 52 - 60 - 8 - 60, 380, 60));
    }

    #[test]
    fn hover_keeps_a_card_and_leaving_restarts_it() {
        let mut card = NoticeCard::new(notice("a"));
        assert!(!card.tick(1000));
        card.mouse_enter();
        assert!(!card.tick(99_999));
        assert_eq!(card.remaining_ms, 5000);
        card.mouse_exit();
        assert_eq!(card.remaining_ms, 6000);
        assert!(card.tick(6000));
    }

    #[test]
    fn card_height_and_buttons() {
        let plain = NoticeCard::new(Notice { text: "hi".into(), ..Notice::default() });
        assert_eq!(plain.ideal_height(|_| 18), 44);
        let with_action = NoticeCard::new(Notice { text: "hi".into(), detail: "f.wav".into(), action_text: "Show".into(), ..Notice::default() });
        assert_eq!(with_action.ideal_height(|_| 18), 14 + 18 + 3 + 18 + 8 + 24 + 12);
        assert_eq!(plain.close_button(), Rect::new(CARD_WIDTH - 30, 6, 24, 22));
        assert_eq!(with_action.action_button(100, 40), Rect::new(20, 64, 64, 24));
    }

    #[test]
    fn the_worded_notices() {
        let n = plugin_not_loaded("Serum", true);
        assert_eq!(n.text, "Couldn't open Serum");
        assert_eq!(n.action_text, "Plugin manager...");
        assert!(n.id == "plugin.notLoaded" && n.kind == NoticeKind::Problem);
        assert_eq!(plugin_not_loaded("", false).text, "Couldn't open this plugin");
        let s = saved_file("Saved a copy", "a.lynx", true);
        assert_eq!(s.detail, "a.lynx");
        assert_eq!(s.action_text, "Show in folder");
        assert_eq!(saved_file("Saved", "b.lynx", false).action_text, "");
    }

    #[test]
    fn removing_by_id() {
        let mut n = Notices::default();
        n.notify(notice("a"), Some(1));
        assert!(n.remove("a"));
        assert!(!n.remove("a"));
        assert_eq!(n.count(), 0);
    }

    #[test]
    fn card_paints_headless() {
        let card = NoticeCard::new(Notice { text: "hi".into(), detail: "d".into(), ..Notice::default() });
        card.paint(&mut NullPaint, 70, 0xff222222, 0xff444444, 0xffffffff, 0xffaaaaaa, 0xff00ff00, |_| 18);
    }
}
