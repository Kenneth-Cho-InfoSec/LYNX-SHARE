//! The start page: its recent-project list (the search filter, FL's "ago" and size texts), the templates' user order,
//! the keyboard row movement, and the card's layout geometry. Port of `src/core/StartPage.h` and the JUCE-free logic
//! of `src/ui/StartPage.cpp`; the widgets are host glue.

use crate::search_query;
use crate::window_places::Rect;

pub const CARD_WIDTH: i32 = 900;
pub const CARD_HEIGHT: i32 = 600;
pub const PAD: i32 = 20;
pub const ROW_HEIGHT: i32 = 64;
pub const TEMPLATE_ROW_HEIGHT: i32 = 50;
pub const FOOTER_HEIGHT: i32 = 44;
pub const CAPTION_HEIGHT: i32 = 28;

/// Whether the page opens at this start: switched on, no file given, no first-run card and not a command-line run.
pub fn show_at_start(on: bool, file_given: bool, first_run_card: bool, command_line_mode: bool) -> bool {
    on && !file_given && !first_run_card && !command_line_mode
}

/// A project in the recent list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent {
    pub path: String,
    pub name: String,
    pub folder: String,
    /// Last change in ms since 1970 (0: unknown).
    pub modified_ms: i64,
    pub exists: bool,
    pub bytes: i64,
}

/// Lower-case ASCII.
pub fn lowered(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

/// A search lowered for matching, with the OR / AND / NOT words kept.
pub fn lowered_query(query: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let mut flush = |out: &mut String, word: &mut String| {
        if matches!(word.as_str(), "OR" | "AND" | "NOT") {
            out.push_str(word);
        } else {
            out.push_str(&lowered(word));
        }
        word.clear();
    };
    for c in query.chars() {
        if c == ' ' {
            flush(&mut out, &mut word);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut out, &mut word);
    out
}

/// The entries a search keeps, in their order (words in any order, OR, -word, "a phrase" over name and folder).
/// Missing files stay listed unless `hide_missing`.
pub fn filter(recent: &[Recent], query: &str, hide_missing: bool) -> Vec<usize> {
    let q = lowered_query(query);
    let mut out = Vec::new();
    for (i, r) in recent.iter().enumerate() {
        if hide_missing && !r.exists {
            continue;
        }
        if q.trim().is_empty() || search_query::matches(&q, &lowered(&format!("{} {}", r.name, r.folder))) {
            out.push(i);
        }
    }
    out
}

/// How long ago a project changed, in FL's Welcome window's words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ago {
    pub kind: AgoKind,
    pub days: i32,
    pub hours: i32,
    pub minutes: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgoKind {
    #[default]
    Unknown,
    Seconds,
    Minutes,
    Hours,
    Days,
}

pub fn ago(now_ms: i64, then_ms: i64) -> Ago {
    if then_ms <= 0 {
        return Ago::default();
    }
    let d = if now_ms > then_ms { now_ms - then_ms } else { 0 };
    let total_minutes = d / 60_000;
    let days = (d / (24 * 3600 * 1000)) as i32;
    let hours = (total_minutes / 60 % 24) as i32;
    let minutes = (total_minutes % 60) as i32;
    let kind = if days >= 1 {
        AgoKind::Days
    } else if hours > 0 {
        AgoKind::Hours
    } else if minutes > 0 {
        AgoKind::Minutes
    } else {
        AgoKind::Seconds
    };
    Ago { kind, days, hours, minutes }
}

/// FL's date column: "seconds ago", "7m ago", "3h 25m ago", "1 day ago" / "N days ago".
pub fn when_text(now: i64, then: i64) -> String {
    let a = ago(now, then);
    match a.kind {
        AgoKind::Seconds => "seconds ago".to_string(),
        AgoKind::Minutes => format!("{}m ago", a.minutes),
        AgoKind::Hours => format!("{}h {}m ago", a.hours, a.minutes),
        AgoKind::Days => {
            if a.days == 1 {
                "1 day ago".to_string()
            } else {
                format!("{} days ago", a.days)
            }
        }
        AgoKind::Unknown => String::new(),
    }
}

/// FL's size text ("179 KB": KB from 1 KB, MB from 1 MB, one decimal under 10 MB).
pub fn size_text(bytes: i64) -> String {
    if bytes < 1024 {
        return format!("{} B", bytes.max(0));
    }
    if bytes < 1024 * 1024 {
        return format!("{} KB", bytes / 1024);
    }
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb < 10.0 {
        let tenths = (mb * 10.0 + 0.5) as i32;
        return format!("{}.{} MB", tenths / 10, tenths % 10);
    }
    format!("{} MB", (mb + 0.5) as i64)
}

/// The row the keyboard moves to: Up / Down by one, Page Up / Down by `page`, kept inside 0..count-1 (-1: none).
pub fn move_row(row: i32, delta: i32, count: i32) -> i32 {
    if count <= 0 {
        return -1;
    }
    if row < 0 {
        return if delta >= 0 { 0 } else { count - 1 };
    }
    let to = row + delta;
    if to < 0 {
        0
    } else if to >= count {
        count - 1
    } else {
        to
    }
}

/// The user's order of the templates: the saved names first in that order, the others after in the list's order.
pub fn ordered_entries(names: &[String], saved: &[String]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut taken = vec![false; names.len()];
    for s in saved {
        for (i, n) in names.iter().enumerate() {
            if !taken[i] && n == s {
                taken[i] = true;
                out.push(i);
                break;
            }
        }
    }
    for (i, t) in taken.iter().enumerate() {
        if !t {
            out.push(i);
        }
    }
    out
}

/// `order` with the entry at position `from` moved to `to`; the names in their new order (what is saved).
pub fn moved_entry(names: &[String], mut order: Vec<usize>, from: i32, to: i32) -> Vec<String> {
    let n = order.len() as i32;
    if from >= 0 && from < n && to >= 0 && to < n && from != to {
        let item = order[from as usize];
        order.remove(from as usize);
        order.insert(to as usize, item);
    }
    order.iter().filter(|i| (**i as usize) < names.len()).map(|i| names[*i].clone()).collect()
}

/// The card's geometry inside an area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardLayout {
    pub card: Rect,
    pub left_panel: Rect,
    pub right_panel: Rect,
    pub footer: Rect,
    pub at_start_toggle: Rect,
}

pub fn card_layout(area: Rect) -> CardLayout {
    let area = Rect::new(area.x + 16, area.y + 16, (area.w - 32).max(0), (area.h - 32).max(0));
    let w = CARD_WIDTH.min(area.w);
    let h = CARD_HEIGHT.min(area.h);
    let card = Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h);
    let body = Rect::new(card.x + PAD, card.y + 45 + PAD - 6, (card.w - 2 * PAD).max(0), (card.h - 45 - FOOTER_HEIGHT - 2 * (PAD - 6)).max(0));
    let left = Rect::new(body.x, body.y, (body.w - PAD) / 2, body.h);
    let right = Rect::new(left.x + left.w + PAD, body.y, (body.w - left.w - PAD).max(0), body.h);
    let footer = Rect::new(card.x + PAD, card.y + card.h - FOOTER_HEIGHT, (card.w - 2 * PAD).max(0), FOOTER_HEIGHT);
    let toggle_w = 360.min(footer.w / 2);
    let at_start = Rect::new(footer.x, footer.y + (footer.h - 26) / 2, toggle_w, 26);
    CardLayout { card, left_panel: left, right_panel: right, footer, at_start_toggle: at_start }
}

/// The first recent row (1 while "Other projects..." shows: only without a search).
pub fn first_recent_row(search_text: &str) -> i32 {
    if search_text.trim().is_empty() { 1 } else { 0 }
}

/// The count caption beside "Recent projects".
pub fn count_text(shown: usize, total: usize, search_text: &str) -> String {
    if search_text.trim().is_empty() { total.to_string() } else { format!("{} of {}", shown, total) }
}

/// The row an open request lands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Open {
    None,
    Dialog,
    Recent(usize),
}

pub fn open_selected(row: i32, shown: &[usize], first_recent: i32) -> Open {
    if row >= 0 && row < first_recent {
        return Open::Dialog;
    }
    let index = row - first_recent;
    if index < 0 || index as usize >= shown.len() {
        return Open::None;
    }
    Open::Recent(shown[index as usize])
}

/// A key on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    PageUp,
    PageDown,
    Enter,
    Escape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    None,
    Move(i32),
    Open,
    ClearSearch,
    Close,
}

pub fn key_action(key: Key, search_text: &str) -> KeyAction {
    match key {
        Key::Up => KeyAction::Move(-1),
        Key::Down => KeyAction::Move(1),
        Key::PageUp => KeyAction::Move(-6),
        Key::PageDown => KeyAction::Move(6),
        Key::Enter => KeyAction::Open,
        Key::Escape => {
            if search_text.is_empty() { KeyAction::Close } else { KeyAction::ClearSearch }
        }
    }
}

/// The drag description of a template row ("lynx.startpage.template:<row>"), and the row it names.
pub fn drag_description(row: i32) -> String {
    format!("lynx.startpage.template:{}", row)
}

pub fn dragged_row(description: &str) -> i32 {
    match description.strip_prefix("lynx.startpage.template:") {
        Some(n) => n.parse().unwrap_or(-1),
        None => -1,
    }
}

/// The template row under a y in the template list (clamped: 1..=count, 0 is "New project...").
pub fn template_row_at(local_y: i32, list_top: i32, count: i32) -> i32 {
    let row = (local_y - list_top) / TEMPLATE_ROW_HEIGHT;
    if row < 0 {
        1
    } else {
        row.clamp(1, count.max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_opens_only_on_a_plain_start() {
        assert!(show_at_start(true, false, false, false));
        assert!(!show_at_start(false, false, false, false));
        assert!(!show_at_start(true, true, false, false));
        assert!(!show_at_start(true, false, true, false));
        assert!(!show_at_start(true, false, false, true));
    }

    fn recents() -> Vec<Recent> {
        vec![
            Recent { path: "/p/Beats/Night Drive.lynx".into(), name: "Night Drive".into(), folder: "/p/Beats".into(), modified_ms: 1000, exists: true, bytes: 0 },
            Recent { path: "/p/Vocals/Demo Vocal.flp".into(), name: "Demo Vocal".into(), folder: "/p/Vocals".into(), modified_ms: 900, exists: false, bytes: 0 },
            Recent { path: "/p/Beats/Trap Idea 2.lynx".into(), name: "Trap Idea 2".into(), folder: "/p/Beats".into(), modified_ms: 800, exists: true, bytes: 0 },
        ]
    }

    #[test]
    fn the_search_keeps_the_browser_syntax() {
        let list = recents();
        assert_eq!(filter(&list, "", false), vec![0, 1, 2]);
        assert_eq!(filter(&list, "  ", false), vec![0, 1, 2]);
        assert_eq!(filter(&list, "", true), vec![0, 2]);
        assert_eq!(filter(&list, "beats", false), vec![0, 2]); // the folder counts
        assert_eq!(filter(&list, "DRIVE night", false), vec![0]); // any order, any case
        assert_eq!(filter(&list, "beats -trap", false), vec![0]);
        assert_eq!(filter(&list, "vocal OR trap", false), vec![1, 2]);
        assert!(filter(&list, "nothing here", false).is_empty());
    }

    #[test]
    fn fls_ago_and_size_texts() {
        const MINUTE: i64 = 60_000;
        const HOUR: i64 = 60 * MINUTE;
        const DAY: i64 = 24 * HOUR;
        let now = 1000 * DAY + 5;
        assert_eq!(ago(now, now - 20_000).kind, AgoKind::Seconds);
        assert_eq!((ago(now, now - 7 * MINUTE).kind, ago(now, now - 7 * MINUTE).minutes), (AgoKind::Minutes, 7));
        let h = ago(now, now - 3 * HOUR - 25 * MINUTE);
        assert_eq!((h.kind, h.hours, h.minutes), (AgoKind::Hours, 3, 25));
        assert_eq!((ago(now, now - DAY - 1).kind, ago(now, now - DAY - 1).days), (AgoKind::Days, 1));
        assert_eq!(ago(now, now - 400 * DAY).days, 400);
        assert_eq!(ago(now, 0).kind, AgoKind::Unknown);
        assert_eq!(ago(now, now + DAY).kind, AgoKind::Seconds);
        assert_eq!(when_text(now, now - DAY - 1), "1 day ago");
        assert_eq!(when_text(now, now - 7 * MINUTE), "7m ago");
        assert_eq!(size_text(500), "500 B");
        assert_eq!(size_text(179 * 1024 + 300), "179 KB");
        assert_eq!(size_text(3 * 1024 * 1024 + 300_000), "3.3 MB");
        assert_eq!(size_text(25 * 1024 * 1024), "25 MB");
    }

    #[test]
    fn the_keys_move_inside_the_rows() {
        assert_eq!(move_row(-1, 1, 3), 0);
        assert_eq!(move_row(-1, -1, 3), 2);
        assert_eq!(move_row(0, -1, 3), 0);
        assert_eq!(move_row(1, 1, 3), 2);
        assert_eq!(move_row(2, 8, 3), 2);
        assert_eq!(move_row(0, 1, 0), -1);
        assert_eq!(key_action(Key::Up, ""), KeyAction::Move(-1));
        assert_eq!(key_action(Key::PageDown, ""), KeyAction::Move(6));
        assert_eq!(key_action(Key::Enter, ""), KeyAction::Open);
        assert_eq!(key_action(Key::Escape, "x"), KeyAction::ClearSearch);
        assert_eq!(key_action(Key::Escape, ""), KeyAction::Close);
    }

    #[test]
    fn the_templates_keep_the_users_order() {
        let names: Vec<String> = ["Demo", "Default", "Hip hop", "Pop"].iter().map(|s| s.to_string()).collect();
        assert_eq!(ordered_entries(&names, &[]), vec![0, 1, 2, 3]);
        let saved: Vec<String> = ["Pop", "Gone", "Demo"].iter().map(|s| s.to_string()).collect();
        assert_eq!(ordered_entries(&names, &saved), vec![3, 0, 1, 2]);
        assert_eq!(moved_entry(&names, vec![0, 1, 2, 3], 0, 2), vec!["Default", "Hip hop", "Demo", "Pop"]);
        assert_eq!(moved_entry(&names, vec![0, 1, 2, 3], 2, 0), vec!["Hip hop", "Demo", "Default", "Pop"]);
        assert_eq!(moved_entry(&names, vec![0, 1, 2, 3], 0, 9), vec!["Demo", "Default", "Hip hop", "Pop"]);
    }

    #[test]
    fn the_card_and_its_panels() {
        let l = card_layout(Rect::new(0, 0, 1000, 800));
        assert_eq!(l.card, Rect::new(50, 100, 900, 600));
        let l = card_layout(Rect::new(0, 0, 500, 400));
        assert_eq!(l.card, Rect::new(16, 16, 468, 368)); // the area, 16 px in
        assert_eq!(l.left_panel.w, (l.right_panel.x - PAD - l.left_panel.x).max(0));
        assert!(l.left_panel.x < l.right_panel.x);
        assert_eq!(l.footer.y, l.card.y + l.card.h - FOOTER_HEIGHT);
        assert_eq!(l.at_start_toggle.h, 26);
        assert!(l.at_start_toggle.w <= l.footer.w / 2);
    }

    #[test]
    fn rows_and_opens() {
        assert_eq!(first_recent_row(""), 1);
        assert_eq!(first_recent_row("x"), 0);
        assert_eq!(count_text(1, 3, "x"), "1 of 3");
        assert_eq!(count_text(3, 3, ""), "3");
        let shown = vec![2, 0];
        assert_eq!(open_selected(0, &shown, 1), Open::Dialog);
        assert_eq!(open_selected(1, &shown, 1), Open::Recent(2));
        assert_eq!(open_selected(3, &shown, 1), Open::None);
        assert_eq!(open_selected(-1, &shown, 1), Open::None);
        assert_eq!(open_selected(0, &shown, 0), Open::Recent(2));
    }

    #[test]
    fn template_drag_rows() {
        assert_eq!(drag_description(4), "lynx.startpage.template:4");
        assert_eq!(dragged_row("lynx.startpage.template:4"), 4);
        assert_eq!(dragged_row("other"), -1);
        assert_eq!(dragged_row("lynx.startpage.template:no"), -1);
        assert_eq!(template_row_at(0, 0, 3), 1);
        assert_eq!(template_row_at(2 * TEMPLATE_ROW_HEIGHT + 1, 0, 3), 2);
        assert_eq!(template_row_at(100 * TEMPLATE_ROW_HEIGHT, 0, 3), 3);
        assert_eq!(template_row_at(-10, 0, 3), 1);
    }
}
