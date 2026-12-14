//! Port of the queue rules of `src/ui/Notices.cpp` / `src/ui/Notices.h`: LYNX's non-blocking notices, without JUCE.
//!
//! A notice is a card at the main window's lower right and the same words in the hint bar. At most three show, newest
//! at the bottom; one with the same `id` as a shown one replaces it. The card widgets, the fonts and the drawing are
//! the host's.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Info,
    Done,
    Problem,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    pub kind: Kind,
    /// one line: what happened
    pub text: String,
    /// a second line: a file name, what to do (optional)
    pub detail: String,
    /// the button's caption (optional)
    pub action_text: Option<String>,
    /// 0: 6 s, a problem 10 s
    pub hold_ms: i32,
    /// the same id replaces the notice shown (e.g. "plugin.missing")
    pub id: String,
}

/// The card's colour band (the host maps it to a theme colour).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stripe {
    Accent,
    LedOn,
    Warning,
}

impl Notice {
    /// The colour band: done is FL's LED, a problem the warning colour, anything else the accent.
    pub fn stripe(&self) -> Stripe {
        match self.kind {
            Kind::Done => Stripe::LedOn,
            Kind::Problem => Stripe::Warning,
            Kind::Info => Stripe::Accent,
        }
    }

    /// How long the card stays (`restart`).
    pub fn hold(&self) -> i32 {
        if self.hold_ms > 0 {
            self.hold_ms
        } else if self.kind == Kind::Problem {
            10_000
        } else {
            6_000
        }
    }

    /// The hint bar's hold for the same words (a problem 6 s, anything else 4 s).
    pub fn hint_hold(&self) -> i32 {
        if self.kind == Kind::Problem { 6_000 } else { 4_000 }
    }

    /// Whether the hint bar shows a warning mark for it.
    pub fn hint_warning(&self) -> bool {
        self.kind == Kind::Problem
    }
}

/// What the host window list says about one window, in the order the windows were added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostState {
    pub showing: bool,
    pub focused: bool,
}

/// The window notices show in: the focused showing one, else the first showing one, else the first.
pub fn choose_host(hosts: &[HostState]) -> Option<usize> {
    if hosts.is_empty() {
        return None;
    }
    hosts
        .iter()
        .position(|h| h.showing && h.focused)
        .or_else(|| hosts.iter().position(|h| h.showing))
        .or(Some(0))
}

/// An integer rectangle (JUCE's `Rectangle<int>`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub const CARD_WIDTH: i32 = 380;
/// The cards sit over the hint bar's height from the bottom edge.
pub const BOTTOM_INSET: i32 = 52;
pub const CARD_GAP: i32 = 8;
/// The close button's size (its top-right corner).
pub const CLOSE_SIZE: (i32, i32) = (24, 22);
pub const ACTION_HEIGHT: i32 = 24;

/// The card's ideal height from the measured text heights (the fonts are the host's): 14 above the first line,
/// 3 between the lines, 8 above an action button, 12 below everything, and at least 44.
pub fn card_ideal_height(text_height: i32, detail_height: Option<i32>, has_action: bool) -> i32 {
    let mut h = 14 + text_height;
    if let Some(detail) = detail_height {
        h += 3 + detail;
    }
    if has_action {
        h += 8 + ACTION_HEIGHT;
    }
    (h + 12).max(44)
}

/// Where the card's text goes (`textArea`): 20 in from the sides, 12 from the top and bottom, another 20 off the
/// right for the close button.
pub fn card_text_area(width: i32, height: i32) -> Rect {
    Rect { x: 20, y: 12, w: width - 40 - 20, h: height - 24 }
}

/// The close button's top-right corner (`resized`).
pub fn card_close_bounds(width: i32) -> Rect {
    Rect { x: width - 30, y: 6, w: CLOSE_SIZE.0, h: CLOSE_SIZE.1 }
}

/// The action button at the lower left of the text area, `text_width` + 24 wide (never past the card's right inset).
pub fn card_action_bounds(width: i32, height: i32, text_width: i32) -> Rect {
    Rect {
        x: 20,
        y: height - 12 - ACTION_HEIGHT,
        w: (text_width + 24).min(width - 40),
        h: ACTION_HEIGHT,
    }
}

/// One card's widget geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardLayout {
    pub text_area: Rect,
    pub close: Rect,
    /// The action button, when the notice has one (`action_text_width` is its caption's measured width).
    pub action: Option<Rect>,
}

/// The card's geometry for a `width` x `height` card; `action_text_width` is the action caption's measured width,
/// `None` when there is no action.
pub fn card_layout(width: i32, height: i32, action_text_width: Option<i32>) -> CardLayout {
    CardLayout {
        text_area: card_text_area(width, height),
        close: card_close_bounds(width),
        action: action_text_width.map(|text_width| card_action_bounds(width, height, text_width)),
    }
}

/// The notice queue.
#[derive(Debug, Default)]
pub struct Notices {
    cards: Vec<Notice>,
    host_shown: Option<usize>,
}

impl Notices {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cards(&self) -> &[Notice] {
        &self.cards
    }

    pub fn host_shown(&self) -> Option<usize> {
        self.host_shown
    }

    /// Shows `notice` in `host` (from [`choose_host`]). False when there is no host: nothing shows.
    pub fn notify(&mut self, notice: Notice, host: Option<usize>) -> bool {
        let Some(host) = host else {
            return false;
        };
        if self.host_shown != Some(host) {
            self.clear();
            self.host_shown = Some(host);
        }
        if !notice.id.is_empty() {
            self.cards.retain(|c| c.id != notice.id);
        }
        while self.cards.len() >= 3 {
            self.cards.remove(0);
        }
        self.cards.push(notice);
        true
    }

    /// Closes the card at `index`.
    pub fn remove(&mut self, index: usize) {
        if index < self.cards.len() {
            self.cards.remove(index);
        }
    }

    pub fn clear(&mut self) {
        self.cards.clear();
    }

    /// Where each card goes, oldest first: the lower right of a `host_w` x `host_h` window, the newest at the bottom.
    /// `heights` are the cards' ideal heights, in the same order as [`cards`](Self::cards).
    pub fn layout(&self, host_w: i32, host_h: i32, heights: &[i32]) -> Vec<Rect> {
        let mut out = vec![Rect::default(); self.cards.len()];
        let mut bottom = host_h - BOTTOM_INSET;
        for i in (0..self.cards.len()).rev() {
            let h = heights.get(i).copied().unwrap_or(0);
            out[i] = Rect {
                x: host_w - CARD_WIDTH - 16,
                y: bottom - h,
                w: CARD_WIDTH,
                h,
            };
            bottom -= h + CARD_GAP;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(id: &str, kind: Kind) -> Notice {
        Notice { kind, id: id.into(), text: id.into(), ..Default::default() }
    }

    #[test]
    fn at_most_three_newest_at_the_bottom() {
        let mut n = Notices::new();
        for id in ["a", "b", "c", "d"] {
            assert!(n.notify(notice(id, Kind::Info), Some(0)));
        }
        assert_eq!(n.cards().iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b", "c", "d"]);
        let layout = n.layout(1000, 700, &[44, 50, 60]);
        // the newest (d) is at the bottom
        assert_eq!(layout[2].y, 700 - BOTTOM_INSET - 60);
        assert_eq!(layout[1].y, layout[2].y - CARD_GAP - 50);
        assert_eq!(layout[0].y, layout[1].y - CARD_GAP - 44);
        assert!(layout.iter().all(|r| r.x == 1000 - CARD_WIDTH - 16 && r.w == CARD_WIDTH));
    }

    #[test]
    fn same_id_replaces() {
        let mut n = Notices::new();
        n.notify(notice("plugin.missing", Kind::Problem), Some(0));
        n.notify(notice("file.saved", Kind::Done), Some(0));
        let mut again = notice("plugin.missing", Kind::Problem);
        again.text = "still missing".into();
        n.notify(again, Some(0));
        assert_eq!(n.cards().len(), 2);
        assert_eq!(n.cards()[0].id, "file.saved");
        assert_eq!(n.cards()[1].text, "still missing");
    }

    #[test]
    fn a_new_host_clears_and_no_host_shows_nothing() {
        let mut n = Notices::new();
        assert!(!n.notify(notice("a", Kind::Info), None));
        assert!(n.cards().is_empty());
        n.notify(notice("a", Kind::Info), Some(0));
        n.notify(notice("b", Kind::Info), Some(1));
        assert_eq!(n.cards().len(), 1);
        assert_eq!(n.host_shown(), Some(1));
        n.remove(0);
        assert!(n.cards().is_empty());
    }

    #[test]
    fn the_host_is_the_focused_showing_window() {
        let states = |v: &[(bool, bool)]| v.iter().map(|&(showing, focused)| HostState { showing, focused }).collect::<Vec<_>>();
        assert_eq!(choose_host(&[]), None);
        assert_eq!(choose_host(&states(&[(true, false), (true, true), (true, false)])), Some(1));
        assert_eq!(choose_host(&states(&[(false, false), (true, false), (true, false)])), Some(1));
        assert_eq!(choose_host(&states(&[(false, false), (false, false)])), Some(0));
    }

    #[test]
    fn holds() {
        assert_eq!(notice("", Kind::Info).hold(), 6_000);
        assert_eq!(notice("", Kind::Problem).hold(), 10_000);
        assert_eq!(Notice { hold_ms: 1_500, ..notice("", Kind::Info) }.hold(), 1_500);
        assert_eq!(notice("", Kind::Problem).hint_hold(), 6_000);
        assert_eq!(notice("", Kind::Done).hint_hold(), 4_000);
        assert!(notice("", Kind::Problem).hint_warning());
        assert!(!notice("", Kind::Done).hint_warning());
    }

    /// Derived from `NoticeCard::idealHeight` and `NoticeCard::resized` in `src/ui/Notices.cpp`.
    #[test]
    fn the_card_geometry_follows_its_lines() {
        // the text area: 20 in, 12 up and down, 20 more off the right for the close button
        assert_eq!(card_text_area(380, 100), Rect { x: 20, y: 12, w: 320, h: 76 });
        assert_eq!(card_close_bounds(380), Rect { x: 350, y: 6, w: 24, h: 22 });
        // the action button: at the text's left edge, 12 above the bottom, its caption + 24, never past the inset
        assert_eq!(card_action_bounds(380, 100, 50), Rect { x: 20, y: 64, w: 74, h: 24 });
        assert_eq!(card_action_bounds(380, 100, 1000), Rect { x: 20, y: 64, w: 340, h: 24 });
        // no action: no button
        assert_eq!(card_layout(380, 100, None).action, None);
        assert_eq!(card_layout(380, 100, Some(50)).action, Some(Rect { x: 20, y: 64, w: 74, h: 24 }));

        // one line: 14 + 20 + 12; a short one keeps the 44 floor
        assert_eq!(card_ideal_height(20, None, false), 46);
        assert_eq!(card_ideal_height(5, None, false), 44);
        // a detail line and the action button each add their gap and height
        assert_eq!(card_ideal_height(20, Some(10), false), 14 + 20 + 3 + 10 + 12);
        assert_eq!(card_ideal_height(20, Some(10), true), 14 + 20 + 3 + 10 + 8 + 24 + 12);
    }

    /// Derived from `NoticeCard::stripe` in `src/ui/Notices.cpp`.
    #[test]
    fn the_stripe_shows_the_kind() {
        assert_eq!(notice("", Kind::Info).stripe(), Stripe::Accent);
        assert_eq!(notice("", Kind::Done).stripe(), Stripe::LedOn);
        assert_eq!(notice("", Kind::Problem).stripe(), Stripe::Warning);
    }
}
