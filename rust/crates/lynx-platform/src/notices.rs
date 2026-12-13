//! LYNX's notices: the small non-blocking cards at the main window's lower right (at most three, newest at the bottom,
//! one per id), their height and place, how long they stay, and the usual wordings. Port of the JUCE-free logic of
//! `src/ui/Notices.cpp`; the card widget and the hint bar are host glue.

use crate::value_control::{Hint, HintMark};
use crate::window_places::Rect;

pub const CARD_WIDTH: i32 = 380;
pub const MAX_CARDS: usize = 3;
/// The cards sit this far over the bottom edge (the hint bar's height).
pub const BOTTOM_INSET: i32 = 52;
pub const CARD_GAP: i32 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Info,
    Done,
    Problem,
}

/// A notice: one line of what happened, an optional second line, one optional button.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    pub kind: Kind,
    pub text: String,
    pub detail: String,
    pub action_text: String,
    /// The action id the host runs (None: no button).
    pub action: Option<String>,
    /// 0: 6 s (a problem 10 s).
    pub hold_ms: i32,
    /// The same id replaces the notice shown.
    pub id: String,
}

impl Notice {
    pub fn new(kind: Kind, text: &str) -> Self {
        Self { kind, text: text.to_string(), ..Self::default() }
    }

    pub fn with_detail(mut self, detail: &str) -> Self {
        self.detail = detail.to_string();
        self
    }

    pub fn with_action(mut self, text: &str, action: &str) -> Self {
        self.action_text = text.to_string();
        self.action = Some(action.to_string());
        self
    }

    pub fn with_id(mut self, id: &str) -> Self {
        self.id = id.to_string();
        self
    }

    /// How long it stays (0: by kind).
    pub fn hold(&self) -> i32 {
        if self.hold_ms > 0 {
            self.hold_ms
        } else if self.kind == Kind::Problem {
            10_000
        } else {
            6_000
        }
    }

    /// The colour band's kind.
    pub fn stripe(&self) -> Stripe {
        match self.kind {
            Kind::Done => Stripe::LedOn,
            Kind::Problem => Stripe::Warning,
            Kind::Info => Stripe::Accent,
        }
    }

    /// The hint bar's copy of it (the problem marked with a warning sign).
    pub fn hint(&self) -> Hint {
        Hint {
            text: self.text.clone(),
            value: self.detail.clone(),
            automatable: false,
            has_menu: false,
            mark: if self.kind == Kind::Problem { HintMark::Warning } else { HintMark::None },
        }
    }

    pub fn hint_hold(&self) -> i32 {
        if self.kind == Kind::Problem { 6000 } else { 4000 }
    }

    pub fn text_area(&self, card_height: i32) -> Rect {
        Rect::new(20, 12, (CARD_WIDTH - 20 - 20).max(0), (card_height - 24).max(0))
    }

    /// The card's height: the two texts (wrapped to the width) plus the action's row.
    pub fn ideal_height(&self, text_height: impl Fn(&str, bool) -> i32) -> i32 {
        let mut h = 14 + text_height(&self.text, true);
        if !self.detail.is_empty() {
            h += 3 + text_height(&self.detail, false);
        }
        if self.action.is_some() {
            h += 8 + 24;
        }
        (h + 12).max(44)
    }

    /// The card's place: the newest at the bottom, each above the one after it.
    pub fn place(cards: &[Notice], window: Rect, text_height: impl Fn(&str, bool) -> i32) -> Vec<Rect> {
        let mut out = vec![Rect::default(); cards.len()];
        let mut bottom = window.y + window.h - BOTTOM_INSET;
        for (i, card) in cards.iter().enumerate().rev() {
            let h = card.ideal_height(&text_height);
            out[i] = Rect::new(window.x + window.w - CARD_WIDTH - 16, bottom - h, CARD_WIDTH, h);
            bottom -= h + CARD_GAP;
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stripe {
    LedOn,
    Warning,
    Accent,
}

/// The window notices show in: the one in front, else the first showing, else the first.
pub fn choose_host(hosts: &[(bool, bool)]) -> Option<usize> {
    hosts.iter().position(|(showing, focused)| *showing && *focused)
        .or_else(|| hosts.iter().position(|(showing, _)| *showing))
        .or(if hosts.is_empty() { None } else { Some(0) })
}

/// The shown cards: adding replaces one with the same id, keeps at most three (the oldest goes).
#[derive(Clone, Debug, Default)]
pub struct Notices {
    pub cards: Vec<Notice>,
}

impl Notices {
    /// Adds a notice; returns the ones it replaced or dropped (the host closes their cards).
    pub fn notify(&mut self, notice: Notice) -> Vec<Notice> {
        let mut gone = Vec::new();
        if !notice.id.is_empty() {
            if let Some(at) = self.cards.iter().position(|c| c.id == notice.id) {
                gone.push(self.cards.remove(at));
            }
        }
        while self.cards.len() >= MAX_CARDS {
            gone.push(self.cards.remove(0));
        }
        self.cards.push(notice);
        gone
    }

    /// Removes one card (its own button, or the timer).
    pub fn remove(&mut self, index: usize) -> Option<Notice> {
        if index < self.cards.len() { Some(self.cards.remove(index)) } else { None }
    }

    pub fn clear(&mut self) {
        self.cards.clear();
    }

    pub fn count(&self) -> usize {
        self.cards.len()
    }
}

/// A plugin window could not open.
pub fn plugin_not_loaded(plugin_name: &str, can_open_manager: bool) -> Notice {
    let text = if plugin_name.is_empty() { "Couldn't open this plugin".to_string() } else { format!("Couldn't open {plugin_name}") };
    let mut n = Notice::new(Kind::Problem, &text)
    .with_detail("It isn't installed on this computer, or it hasn't been scanned yet. Its slot stays as it is in the project.")
    .with_id("plugin.notLoaded");
    if can_open_manager {
        n = n.with_action("Plugin manager...", "plugin.manager");
    }
    n
}

/// A file was written.
pub fn saved_file(what: &str, file_name: &str, file_exists: bool) -> Notice {
    let mut n = Notice::new(Kind::Done, what).with_detail(file_name).with_id("file.saved");
    if file_exists {
        n = n.with_action("Show in folder", "file.reveal");
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(text: &str, big: bool) -> i32 {
        ((text.chars().count() as i32 + 59) / 60) * if big { 18 } else { 14 }
    }

    #[test]
    fn the_card_height_follows_its_parts() {
        let short = Notice::new(Kind::Info, "Saved");
        assert_eq!(short.ideal_height(measure), 14 + 18 + 12);
        let long = Notice::new(Kind::Info, &"x".repeat(130));
        assert_eq!(long.ideal_height(measure), 14 + 3 * 18 + 12);
        let with_detail = short.clone().with_detail("copy.lynx");
        assert_eq!(with_detail.ideal_height(measure), 14 + 18 + 3 + 14 + 12);
        let with_action = with_detail.with_action("Show in folder", "file.reveal");
        assert_eq!(with_action.ideal_height(measure), 14 + 18 + 3 + 14 + 8 + 24 + 12);
        assert_eq!(Notice::new(Kind::Info, "").ideal_height(|_, _| 0), 44);
    }

    #[test]
    fn cards_stack_from_the_bottom() {
        let cards = vec![Notice::new(Kind::Info, "a"), Notice::new(Kind::Info, "b"), Notice::new(Kind::Problem, "c")];
        let window = Rect::new(0, 0, 1000, 700);
        let places = Notice::place(&cards, window, measure);
        assert_eq!(places.len(), 3);
        // the newest at the bottom
        assert_eq!(places[2].y + places[2].h, window.h - BOTTOM_INSET);
        assert_eq!(places[1].y + places[1].h + CARD_GAP, places[2].y);
        assert_eq!(places[0].y + places[0].h + CARD_GAP, places[1].y);
        assert_eq!(places[0].x, 1000 - CARD_WIDTH - 16);
        // a problem's card is taller (it stays longer and its text may wrap)
        assert!(cards[2].ideal_height(measure) < cards[1].ideal_height(measure) + 100);
    }

    #[test]
    fn the_hold_is_by_kind() {
        assert_eq!(Notice::new(Kind::Info, "x").hold(), 6000);
        assert_eq!(Notice::new(Kind::Done, "x").hold(), 6000);
        assert_eq!(Notice::new(Kind::Problem, "x").hold(), 10000);
        assert_eq!(Notice { hold_ms: 1234, ..Notice::new(Kind::Problem, "x") }.hold(), 1234);
        assert_eq!(Notice::new(Kind::Done, "x").stripe(), Stripe::LedOn);
        assert_eq!(Notice::new(Kind::Problem, "x").stripe(), Stripe::Warning);
        assert_eq!(Notice::new(Kind::Info, "x").stripe(), Stripe::Accent);
    }

    #[test]
    fn the_hint_copy_marks_a_problem() {
        let h = Notice::new(Kind::Problem, "Couldn't open X").with_detail("not installed").hint();
        assert_eq!(h.text, "Couldn't open X");
        assert_eq!(h.value, "not installed");
        assert_eq!(h.mark, HintMark::Warning);
        assert_eq!(Notice::new(Kind::Info, "x").hint().mark, HintMark::None);
        assert_eq!(Notice::new(Kind::Problem, "x").hint_hold(), 6000);
        assert_eq!(Notice::new(Kind::Info, "x").hint_hold(), 4000);
    }

    #[test]
    fn the_window_notices_show_in() {
        assert_eq!(choose_host(&[]), None);
        assert_eq!(choose_host(&[(false, false), (true, false), (true, true)]), Some(2));
        assert_eq!(choose_host(&[(false, false), (true, false)]), Some(1));
        assert_eq!(choose_host(&[(false, false)]), Some(0));
    }

    #[test]
    fn an_id_replaces_and_three_are_kept() {
        let mut notices = Notices::default();
        assert!(notices.notify(Notice::new(Kind::Info, "1")).is_empty());
        notices.notify(Notice::new(Kind::Info, "2"));
        notices.notify(Notice::new(Kind::Info, "3"));
        let gone = notices.notify(Notice::new(Kind::Info, "4"));
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].text, "1");
        assert_eq!(notices.count(), 3);
        // the same id replaces the shown one
        notices.notify(Notice::new(Kind::Done, "saved").with_id("file.saved"));
        let gone = notices.notify(Notice::new(Kind::Done, "saved again").with_id("file.saved"));
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].text, "saved");
        assert_eq!(notices.cards.last().unwrap().text, "saved again");
        assert_eq!(notices.remove(0).unwrap().text, "3");
        assert!(notices.remove(99).is_none());
        notices.clear();
        assert_eq!(notices.count(), 0);
    }

    #[test]
    fn the_usual_wordings() {
        let n = plugin_not_loaded("Serum", true);
        assert_eq!(n.text, "Couldn't open Serum");
        assert_eq!(n.action_text, "Plugin manager...");
        assert_eq!(n.id, "plugin.notLoaded");
        assert!(plugin_not_loaded("", false).action.is_none());
        assert_eq!(plugin_not_loaded("", false).text, "Couldn't open this plugin");
        let saved = saved_file("Saved a copy", "song.lynx", true);
        assert_eq!(saved.kind, Kind::Done);
        assert_eq!(saved.detail, "song.lynx");
        assert_eq!(saved.action, Some("file.reveal".to_string()));
        assert!(saved_file("x", "y", false).action.is_none());
    }
}
