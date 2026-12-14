//! The start-up support note rules: after the 10th start, once, a small card offers to support LYNX
//! SHARE. "Not now" shows it again 30 starts later; "Don't show again" (or the settings box off) never.
//! Runs that are not a person's start (test mode, CI) neither count nor show it.
//!
//! Port of `core/SupportNote.h` (the rules only; the card, the file and the menus are app side).

/// The note may show from the 10th start on.
pub const FIRST_START: i32 = 10;
/// "Not now" (or a note left without an answer): 30 more starts.
pub const LATER_STARTS: i32 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    /// the person's starts counted so far
    pub launches: i32,
    /// the start from which the note may show
    pub next_at: i32,
    /// Settings › General › "Show the support note"; "Don't show again" turns it off
    pub show: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            launches: 0,
            next_at: FIRST_START,
            show: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// "Support": the Support window opens; the note has done its job and doesn't come back
    Support,
    /// "Not now": again after 30 more starts
    NotNow,
    /// "Don't show again": off (the Settings box shows it unticked)
    Never,
}

/// A start of the app. `quiet_run` = not a person's start (test mode, CI, a test / snapshot mode):
/// nothing is counted and nothing shown. Otherwise the start is counted; true = the note is due.
pub fn count_start(s: &mut State, quiet_run: bool) -> bool {
    if quiet_run {
        return false;
    }
    if s.launches < 1_000_000_000 {
        s.launches += 1;
    }
    s.show && s.launches >= s.next_at
}

/// The card was put on screen: left without an answer, it comes back as after "Not now".
pub fn note_shown(s: &mut State) {
    s.next_at = s.launches + LATER_STARTS;
}

pub fn choose(s: &mut State, c: Choice) {
    match c {
        Choice::NotNow => s.next_at = s.launches + LATER_STARTS,
        Choice::Support | Choice::Never => s.show = false,
    }
}

/// The settings box: on again counts from now.
pub fn set_show(s: &mut State, on: bool) {
    if on && !s.show && s.next_at <= s.launches {
        s.next_at = s.launches + LATER_STARTS;
    }
    s.show = on;
}

/// The card may come up only at a quiet moment: no dialog or overlay in front, nothing playing or
/// recording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    /// a modal window, the setup wizard, the Welcome screen or tour card
    pub dialog_open: bool,
    pub playing: bool,
    pub recording: bool,
    /// the main window is on screen (not minimised)
    pub window_showing: bool,
}

impl Moment {
    pub fn new() -> Self {
        Self {
            window_showing: true,
            ..Self::default()
        }
    }
}

pub fn can_show_now(m: &Moment) -> bool {
    m.window_showing && !m.dialog_open && !m.playing && !m.recording
}

pub fn to_text(s: &State) -> String {
    format!(
        "launches={}\nnext={}\nshow={}\n",
        s.launches,
        s.next_at,
        if s.show { "1" } else { "0" }
    )
}

/// `std::from_chars` for a non-negative int: leading digits only, fallback on no digit, negative or
/// overflow.
fn number(v: &str, fallback: i32) -> i32 {
    let bytes = v.as_bytes();
    let mut i = 0;
    let negative = bytes.first() == Some(&b'-');
    if negative {
        i += 1;
    }
    let start = i;
    let mut n: i64 = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        n = n * 10 + i64::from(bytes[i] - b'0');
        if n > i64::from(i32::MAX) + 1 {
            return fallback;
        }
        i += 1;
    }
    if i == start {
        return fallback;
    }
    let value = if negative { -n } else { n };
    if value < 0 || value > i64::from(i32::MAX) {
        return fallback;
    }
    value as i32
}

/// Unknown lines are skipped; a missing or broken file gives the defaults (a first start).
pub fn from_text(text: &str) -> State {
    let mut s = State::default();
    let mut rest = text;
    while !rest.is_empty() {
        let (mut line, after) = match rest.find('\n') {
            Some(end) => (&rest[..end], &rest[end + 1..]),
            None => (rest, ""),
        };
        rest = after;
        line = line.trim_end_matches(['\r', ' ']);
        let Some(eq) = line.find('=') else {
            continue;
        };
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

/// Not a person's start: test mode, a CI machine or the no-note variable.
pub fn quiet_environment(test_mode: bool, ci: &str, github_actions: &str, no_note: &str) -> bool {
    let on = |v: &str| !v.is_empty() && v != "0" && v != "false";
    test_mode || on(ci) || on(github_actions) || on(no_note)
}
