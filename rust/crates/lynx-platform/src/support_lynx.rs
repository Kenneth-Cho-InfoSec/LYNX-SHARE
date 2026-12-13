//! The start-up support note: its rules (after the 10th start, once, at a quiet moment), the persisted state text, the
//! card's geometry and the waiting state machine. Port of `src/ui/SupportLynx.cpp` plus the header-only rules of
//! `src/core/SupportNote.h`; painting the card and opening the Support window / Ko-fi page are host glue.

use crate::window_places::Rect;
use crate::paths::settings_file;
use std::path::PathBuf;

pub const FIRST_START: i32 = 10;
pub const LATER_STARTS: i32 = 30;
pub const CARD_WIDTH: i32 = 360;
pub const CARD_HEIGHT: i32 = 112;
/// How long the note waits for a quiet moment before giving up for this start.
pub const WAIT_LIMIT_MS: f64 = 120_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub launches: i32,
    pub next_at: i32,
    pub show: bool,
}

impl Default for State {
    fn default() -> Self {
        Self { launches: 0, next_at: FIRST_START, show: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Support,
    NotNow,
    Never,
}

impl State {
    pub fn count_start(&mut self, quiet_run: bool) -> bool {
        if quiet_run {
            return false;
        }
        if self.launches < 1_000_000_000 {
            self.launches += 1;
        }
        self.show && self.launches >= self.next_at
    }
    pub fn note_shown(&mut self) {
        self.next_at = self.launches + LATER_STARTS;
    }
    pub fn choose(&mut self, c: Choice) {
        match c {
            Choice::NotNow => self.next_at = self.launches + LATER_STARTS,
            Choice::Support | Choice::Never => self.show = false,
        }
    }
    pub fn set_show(&mut self, on: bool) {
        if on && !self.show && self.next_at <= self.launches {
            self.next_at = self.launches + LATER_STARTS;
        }
        self.show = on;
    }
    pub fn to_text(&self) -> String {
        format!("launches={}\nnext={}\nshow={}\n", self.launches, self.next_at, if self.show { 1 } else { 0 })
    }
    pub fn from_text(text: &str) -> Self {
        let mut s = State::default();
        let number = |v: &str, fallback: i32| -> i32 {
            // C++ from_chars: a whole non-negative int, else the fallback.
            if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                return fallback;
            }
            v.parse::<i32>().map(|n| if n >= 0 { n } else { fallback }).unwrap_or(fallback)
        };
        for raw in text.split('\n') {
            let line = raw.trim_end_matches(['\r', ' ']);
            let Some(eq) = line.find('=') else { continue };
            let (key, value) = (&line[..eq], &line[eq + 1..]);
            match key {
                "launches" => s.launches = number(value, 0),
                "next" => s.next_at = number(value, FIRST_START),
                "show" => s.show = value != "0",
                _ => {}
            }
        }
        s
    }
}

pub fn state_file() -> PathBuf {
    settings_file("support-note.txt")
}

pub fn load_state() -> State {
    let text = std::fs::read_to_string(state_file()).unwrap_or_default();
    State::from_text(&text)
}

pub fn save_state(s: &State) {
    let f = state_file();
    if let Some(parent) = f.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&f, s.to_text());
}

pub fn note_enabled() -> bool {
    load_state().show
}

/// Settings › General › "Show the support note".
pub fn set_note_enabled(on: bool) {
    let mut s = load_state();
    if s.show == on {
        return;
    }
    s.set_show(on);
    save_state(&s);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    pub dialog_open: bool,
    pub playing: bool,
    pub recording: bool,
    pub window_showing: bool,
}

impl Moment {
    pub fn new() -> Self {
        Self { window_showing: true, ..Self::default() }
    }
}

pub fn can_show_now(m: &Moment) -> bool {
    m.window_showing && !m.dialog_open && !m.playing && !m.recording
}

/// Not a person's start: test mode, CI, or LYNX_NO_SUPPORT_NOTE ("" / "0" / "false" count as unset).
pub fn quiet_environment(test_mode: bool, ci: &str, github_actions: &str, no_note: &str) -> bool {
    let on = |v: &str| !v.is_empty() && v != "0" && v != "false";
    test_mode || on(ci) || on(github_actions) || on(no_note)
}

/// The card's buttons, left to right in FL's row: Support, Not now, Don't show again.
pub fn card_buttons() -> [Choice; 3] {
    [Choice::Support, Choice::NotNow, Choice::Never]
}

/// The card in the main window's bottom-right corner, above `bottom_inset` (the hint bar).
pub fn card_place(parent_w: i32, parent_h: i32, bottom_inset: i32) -> Rect {
    Rect::new(parent_w - CARD_WIDTH - 16, parent_h - bottom_inset - CARD_HEIGHT - 12, CARD_WIDTH, CARD_HEIGHT)
}

/// The start-up note's waiting state: begin counts the start; a tick shows the card at the first quiet moment,
/// steps aside when playback/a dialog starts, and gives up after [`WAIT_LIMIT_MS`].
#[derive(Clone, Copy, Debug, Default)]
pub struct StartupNote {
    pub waiting: bool,
    pub showing: bool,
    pub wait_started_ms: f64,
}

impl StartupNote {
    pub fn new() -> Self {
        Self::default()
    }
    /// Returns true when the note is due and waiting began (the caller then arms its timer and saves the state).
    pub fn begin(&mut self, state: &mut State, quiet_run: bool, now_ms: f64) -> bool {
        let due = state.count_start(quiet_run);
        if quiet_run || !due {
            return false;
        }
        self.waiting = true;
        self.wait_started_ms = now_ms;
        true
    }
    /// One timer tick. `Shown` = put the card up now (the caller advances the state with `note_shown`);
    /// `SteppedAside` = take the card down; `GaveUp` = stop waiting for this start.
    pub fn tick(&mut self, moment: &Moment, now_ms: f64) -> Tick {
        if self.showing {
            if !can_show_now(moment) {
                self.showing = false;
                return Tick::SteppedAside;
            }
            return Tick::Still;
        }
        if !self.waiting {
            return Tick::Idle;
        }
        if can_show_now(moment) {
            self.waiting = false;
            self.showing = true;
            return Tick::Shown;
        }
        if now_ms - self.wait_started_ms > WAIT_LIMIT_MS {
            self.waiting = false;
            return Tick::GaveUp;
        }
        Tick::Still
    }
    pub fn close(&mut self) {
        self.showing = false;
    }
    pub fn choose(&mut self, state: &mut State, c: Choice) {
        state.choose(c);
        self.showing = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Idle,
    Still,
    Shown,
    SteppedAside,
    GaveUp,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_to_tenth_start_and_quiet_runs_count_nothing() {
        // tests/SupportNote (core): quietEnvironment + countStart
        let mut s = State::default();
        assert!(!s.count_start(true));
        assert_eq!(s.launches, 0);
        for _ in 0..9 {
            assert!(!s.count_start(false));
        }
        assert!(s.count_start(false));
        assert_eq!(s.launches, 10);
    }

    #[test]
    fn choices_reschedule_or_hide() {
        let mut s = State { launches: 10, next_at: 10, show: true };
        s.note_shown();
        assert_eq!(s.next_at, 40);
        s.choose(Choice::Support);
        assert!(!s.show);
        let mut s2 = State { launches: 5, ..Default::default() };
        s2.choose(Choice::NotNow);
        assert_eq!(s2.next_at, 35);
        assert!(s2.show);
        let mut s3 = State { launches: 5, ..Default::default() };
        s3.choose(Choice::Never);
        assert!(!s3.show);
    }

    #[test]
    fn set_show_on_again_counts_from_now() {
        let mut s = State { launches: 50, next_at: 10, show: false };
        s.set_show(true);
        assert!(s.show);
        assert_eq!(s.next_at, 80);
        // already future: unchanged
        let mut s2 = State { launches: 5, next_at: 100, show: false };
        s2.set_show(true);
        assert_eq!(s2.next_at, 100);
        // turning off never moves the mark
        s2.set_show(false);
        assert_eq!(s2.next_at, 100);
    }

    #[test]
    fn state_text_round_trip_and_broken_lines() {
        let s = State { launches: 12, next_at: 42, show: false };
        assert_eq!(s.to_text(), "launches=12\nnext=42\nshow=0\n");
        assert_eq!(State::from_text(&s.to_text()), s);
        let d = State::from_text("junk\nlaunches=x\nnext=-3\nshow=1 \r\nother=9\n");
        assert_eq!(d, State { launches: 0, next_at: FIRST_START, show: true });
        assert_eq!(State::from_text(""), State::default());
    }

    #[test]
    fn quiet_environment_reads_the_flags() {
        assert!(quiet_environment(true, "", "", ""));
        assert!(quiet_environment(false, "true", "", ""));
        assert!(quiet_environment(false, "", "1", ""));
        assert!(quiet_environment(false, "", "", "yes"));
        assert!(!quiet_environment(false, "", "", ""));
        assert!(!quiet_environment(false, "0", "false", ""));
    }

    #[test]
    fn waits_for_quiet_then_steps_aside_on_playback() {
        let mut n = StartupNote::new();
        let mut s = State { launches: 9, ..Default::default() };
        assert!(n.begin(&mut s, false, 1_000.0));
        assert_eq!(s.launches, 10);
        let busy = Moment { playing: true, ..Moment::new() };
        assert_eq!(n.tick(&busy, 2_000.0), Tick::Still);
        assert_eq!(n.tick(&Moment::new(), 3_000.0), Tick::Shown);
        s.note_shown();
        assert_eq!(s.next_at, 40);
        assert_eq!(n.tick(&busy, 4_000.0), Tick::SteppedAside);
        assert!(!n.showing);
        assert_eq!(n.tick(&Moment::new(), 5_000.0), Tick::Idle);
    }

    #[test]
    fn gives_up_after_two_minutes_without_quiet() {
        let mut n = StartupNote::new();
        let mut s = State { launches: 9, ..Default::default() };
        assert!(n.begin(&mut s, false, 0.0));
        let busy = Moment { dialog_open: true, ..Moment::new() };
        assert_eq!(n.tick(&busy, WAIT_LIMIT_MS), Tick::Still);
        assert_eq!(n.tick(&busy, WAIT_LIMIT_MS + 1.0), Tick::GaveUp);
        assert!(!n.waiting);
    }

    #[test]
    fn card_geometry() {
        assert_eq!(card_place(1200, 800, 28), Rect::new(824, 632, 360, 112));
        assert_eq!(card_buttons(), [Choice::Support, Choice::NotNow, Choice::Never]);
        assert!(can_show_now(&Moment::new()));
        assert!(!can_show_now(&Moment { recording: true, ..Moment::new() }));
        assert!(!can_show_now(&Moment { window_showing: false, ..Moment::new() }));
    }
}
