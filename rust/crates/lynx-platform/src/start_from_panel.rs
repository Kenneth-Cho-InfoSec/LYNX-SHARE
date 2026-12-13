//! The "Start from" panel's model: its entries, the card's geometry, each row's line of text, the selection and key
//! handling, and the background preview's state (a render, then playback, with an older render dropped when a newer
//! one starts). Port of the JUCE-free logic of `src/ui/StartFromPanel.cpp`; the list, buttons and audio are host glue.

use crate::window_places::Rect;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Demo,
    LynxDefault,
    BuiltIn,
    User,
}

/// What the list offers. `bpm` 0: not read yet (a user's file is read when first needed).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub kind: Kind,
    pub name: String,
    pub demo: i32,
    pub bpm: f64,
    pub channels: i32,
    pub bars: i32,
    /// It has notes or clips: there is something to preview.
    pub playable: bool,
}

/// The card inside the panel: at most 620 x 520, 12 px in, centred, at least 320 x 300.
pub fn card(bounds: Rect) -> Rect {
    let w = 620.min(bounds.w - 24).max(320);
    let h = 520.min(bounds.h - 24).max(300);
    Rect::new(bounds.x + (bounds.w - w) / 2, bounds.y + (bounds.h - h) / 2, w, h)
}

/// A row's second line: its kind, tempo, and whether it can play or how long it is.
pub fn row_line(e: &Entry) -> String {
    let mut line = match e.kind {
        Kind::Demo => "Demo song".to_string(),
        Kind::User => "Your template".to_string(),
        _ => "Template".to_string(),
    };
    if e.bpm > 0.0 {
        line.push_str(&format!("  -  {} BPM", e.bpm.round() as i64));
        if !e.playable {
            line.push_str("  -  Empty: nothing to play yet");
        } else if e.bars > 1 {
            line.push_str(&format!("  -  {} bars", e.bars));
        }
    }
    line
}

/// A key the panel gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Escape,
    Return,
    Up,
    Down,
    Space,
}

/// What a key does (the host runs it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    Open(i32),
    Select(i32),
    TogglePreview(i32),
}

/// The render's state, shared with the worker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Render {
    #[default]
    Idle,
    Rendering,
    Ready,
    Failed,
}

/// The panel's state.
#[derive(Clone, Debug, Default)]
pub struct StartFrom {
    pub list: Vec<Entry>,
    pub selected: i32,
    pub previewing: i32,
    pub rendering: i32,
    /// The preview was seen sounding (its end is then its going silent).
    pub heard: bool,
    /// The render request the state belongs to (an older one is dropped).
    pub serial: u64,
    pub render: Render,
}

impl StartFrom {
    pub fn new(list: Vec<Entry>) -> Self {
        Self { list, selected: 0, previewing: -1, rendering: -1, serial: 0, ..Self::default() }
    }

    pub fn can_open(&self) -> bool {
        self.selected >= 0 && (self.selected as usize) < self.list.len()
    }

    /// Selects a row; a row not read yet is described now (the host reads its song).
    pub fn select(&mut self, index: i32, describe: impl FnOnce(&mut Entry)) {
        if index < 0 || index as usize >= self.list.len() {
            return;
        }
        self.selected = index;
        let e = &mut self.list[index as usize];
        if e.bpm <= 0.0 {
            describe(e);
        }
    }

    /// The Enter / double-click action: open the selected entry.
    pub fn open_selected(&self) -> Action {
        if self.can_open() { Action::Open(self.selected) } else { Action::None }
    }

    pub fn key(&mut self, key: Key) -> Action {
        match key {
            Key::Escape => Action::Close,
            Key::Return => self.open_selected(),
            Key::Up | Key::Down => {
                if self.list.is_empty() {
                    return Action::None;
                }
                let step = if key == Key::Down { 1 } else { -1 };
                let next = (self.selected + step).clamp(0, self.list.len() as i32 - 1);
                Action::Select(next)
            }
            Key::Space => Action::TogglePreview(self.selected),
        }
    }

    /// A click outside the card closes the panel.
    pub fn mouse_up(&self, at: (i32, i32), bounds: Rect) -> Action {
        let c = card(bounds);
        if at.0 >= c.x && at.0 < c.x + c.w && at.1 >= c.y && at.1 < c.y + c.h {
            Action::None
        } else {
            Action::Close
        }
    }

    /// Starts a preview: the old one stops, a new render gets a new serial.
    pub fn begin_preview(&mut self, index: i32) -> u64 {
        self.stop_preview();
        self.rendering = index;
        self.serial += 1;
        self.render = Render::Rendering;
        self.serial
    }

    /// Stops the preview (and drops a render still running).
    pub fn stop_preview(&mut self) {
        self.serial += 1;
        self.previewing = -1;
        self.rendering = -1;
        self.render = Render::Idle;
    }

    /// The worker finished a render: `applied` false when a newer request has replaced it.
    pub fn render_finished(&mut self, serial: u64, ok: bool) -> bool {
        if serial != self.serial || self.rendering < 0 {
            return false;
        }
        self.render = if ok { Render::Ready } else { Render::Failed };
        true
    }

    /// Takes a finished render: plays it, or fails the row. Returns the entry to play.
    pub fn take_ready(&mut self) -> Option<i32> {
        if self.rendering < 0 || self.render != Render::Ready {
            return None;
        }
        let index = self.rendering;
        self.rendering = -1;
        self.previewing = index;
        self.heard = false;
        self.render = Render::Idle;
        Some(index)
    }

    /// One timer tick: the preview that ran out goes back to Play. True when its row changed.
    pub fn tick(&mut self, sounding: bool) -> bool {
        self.heard = self.heard || sounding;
        if self.previewing >= 0 && self.heard && !sounding {
            self.previewing = -1;
            return true;
        }
        false
    }

    /// The row's button icon: pause while it plays, "more" while it renders, else play.
    pub fn button_of(&self, index: i32) -> &'static str {
        if self.previewing == index {
            "pause"
        } else if self.rendering == index {
            "more"
        } else {
            "play"
        }
    }

    /// A known entry with nothing to play shows no button.
    pub fn button_visible(&self, index: i32) -> bool {
        match self.list.get(index.max(0) as usize) {
            Some(e) => e.bpm <= 0.0 || e.playable,
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: Kind, bpm: f64, playable: bool, bars: i32) -> Entry {
        Entry { kind, name: name.into(), bpm, playable, bars, ..Entry::default() }
    }

    fn panel() -> StartFrom {
        StartFrom::new(vec![
            entry("LYNX demo song", Kind::Demo, 128.0, true, 4),
            entry("Default", Kind::LynxDefault, 140.0, true, 1),
            entry("Empty", Kind::BuiltIn, 120.0, false, 0),
            entry("User", Kind::User, 0.0, false, 0),
        ])
    }

    #[test]
    fn the_card_is_centred_and_bounded() {
        assert_eq!(card(Rect::new(0, 0, 1000, 800)), Rect::new(190, 140, 620, 520));
        assert_eq!(card(Rect::new(0, 0, 200, 200)), Rect::new(-60, -50, 320, 300)); // the minimum, centred
        assert_eq!(card(Rect::new(0, 0, 700, 600)), Rect::new(40, 40, 620, 520));
    }

    #[test]
    fn row_lines_name_the_kind_tempo_and_length() {
        assert_eq!(row_line(&entry("x", Kind::Demo, 128.0, true, 4)), "Demo song  -  128 BPM  -  4 bars");
        assert_eq!(row_line(&entry("x", Kind::User, 0.0, false, 0)), "Your template");
        assert_eq!(row_line(&entry("x", Kind::BuiltIn, 120.0, false, 0)), "Template  -  120 BPM  -  Empty: nothing to play yet");
        assert_eq!(row_line(&entry("x", Kind::LynxDefault, 140.0, true, 1)), "Template  -  140 BPM"); // a one-bar loop names no length
    }

    #[test]
    fn selection_reads_an_unread_entry_once() {
        let mut p = panel();
        p.select(3, |e| {
            e.bpm = 100.0;
            e.bars = 2;
        });
        assert_eq!(p.selected, 3);
        assert_eq!(p.list[3].bpm, 100.0);
        p.select(3, |_| panic!("read twice"));
        p.select(99, |_| panic!("out of range"));
        assert_eq!(p.selected, 3);
    }

    #[test]
    fn keys_open_move_and_toggle() {
        let mut p = panel();
        assert_eq!(p.key(Key::Down), Action::Select(1));
        assert_eq!(p.key(Key::Up), Action::Select(0));
        assert_eq!(p.key(Key::Up), Action::Select(0)); // clamped
        assert_eq!(p.key(Key::Return), Action::Open(0));
        assert_eq!(p.key(Key::Space), Action::TogglePreview(0));
        assert_eq!(p.key(Key::Escape), Action::Close);
        let mut empty = StartFrom::new(Vec::new());
        assert_eq!(empty.key(Key::Down), Action::None);
        assert_eq!(empty.key(Key::Return), Action::None);
        assert!(!empty.can_open());
    }

    #[test]
    fn a_click_outside_the_card_closes() {
        let p = panel();
        let bounds = Rect::new(0, 0, 1000, 800);
        assert_eq!(p.mouse_up((500, 400), bounds), Action::None);
        assert_eq!(p.mouse_up((0, 0), bounds), Action::Close);
    }

    #[test]
    fn a_new_preview_drops_the_old_render() {
        let mut p = panel();
        let first = p.begin_preview(0);
        assert_eq!(p.render, Render::Rendering);
        let second = p.begin_preview(1);
        assert_ne!(first, second);
        assert!(!p.render_finished(first, true)); // the old one is dropped
        assert!(p.render_finished(second, true));
        assert_eq!(p.take_ready(), Some(1));
        assert_eq!(p.previewing, 1);
        assert_eq!(p.button_of(1), "pause");
        // the preview ends by itself
        assert!(!p.tick(false));
        assert!(!p.tick(true));
        assert!(p.tick(false));
        assert_eq!(p.previewing, -1);
        assert_eq!(p.button_of(1), "play");
        // a failed render shows nothing and keeps the row
        let third = p.begin_preview(2);
        assert!(p.render_finished(third, false));
        assert_eq!(p.take_ready(), None);
        assert_eq!(p.render, Render::Failed);
        p.stop_preview();
        assert_eq!(p.render, Render::Idle);
        assert_eq!(p.rendering, -1);
    }

    #[test]
    fn the_button_visibility_follows_the_entry() {
        let p = panel();
        assert!(p.button_visible(0));
        assert!(!p.button_visible(2)); // known, nothing to play
        assert!(p.button_visible(3)); // not read yet
        assert!(!p.button_visible(9));
        assert_eq!(p.button_of(0), "play");
    }
}
