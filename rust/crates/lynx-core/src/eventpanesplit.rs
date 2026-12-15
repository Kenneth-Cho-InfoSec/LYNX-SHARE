//! Round 190fz: the divider between the Piano roll's note grid and its event editor (the velocity / event
//! lane), as FL Studio 2026 has it (REA of FLEngine_x64.dll):
//!  - TEventEditForm.Splitter is a TQuickSplitter 10 px tall, cursor crVSplit, hint "Right-click /
//!    shift+enter for alternate size".
//!  - The splitter keeps its place as a fraction of its travel (0 = the grid folded away, 1 = the event
//!    editor folded away), so a taller or shorter window keeps the proportion.
//!  - SplitterChanging: within 23 px (half of 46, times the UI scale) of either end the bar snaps to that
//!    end and folds the pane away; otherwise each pane keeps at least 46 px.
//!  - TQuickSplitter mouse: left-drag moves it, a left double-click or a right-click (on release) swaps the
//!    place with the "spare" one (alternate size), a middle-click goes back to the default place.
//!    Shift+Enter and a double-click on the event target panel also swap.
//!  - Remembered for the Piano roll window kind, not per project: FL writes SplitterAspect (default 0.8)
//!    and SplitterSpareAspect (default 1.0).
//!  - While it moves, FL's hint bar shows the place as a percentage ("80%").
//! Pure logic, no JUCE: the Piano roll lays out and draws it, the tests check the rules here.
//!
//! Port of `core/EventPaneSplit.h` (header-only in the C++).

pub const BAR_THICKNESS: i32 = 10; // the divider bar's height (FL: Splitter.Height = 10)
pub const MIN_PANE: i32 = 46; // the least a pane keeps while it shows (FL: round (46 * scale))
pub const SNAP_ZONE: i32 = MIN_PANE / 2; // closer than this to an end: the pane folds away (FL: 23)
pub const DEFAULT_ASPECT: f32 = 0.8; // FL's SplitterAspect default for the Piano roll
pub const DEFAULT_SPARE: f32 = 1.0; // FL's SplitterSpareAspect default: the alternate size hides the event editor

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    pub aspect: f32, // the bar's place in its travel, 0..1
    pub spare: f32,  // the alternate place (a negative value: none, the default place is used)
}

impl Default for State {
    fn default() -> Self {
        Self { aspect: DEFAULT_ASPECT, spare: DEFAULT_SPARE }
    }
}

pub fn clamp_aspect(a: f32) -> f32 {
    if a.is_finite() { a.clamp(0.0, 1.0) } else { DEFAULT_ASPECT }
}

/// The bar's top for a wanted one, with FL's SplitterChanging rule; `top` is the end where the grid is folded
/// away and `bottom` the end where the event editor is (the bar's top at `bottom` = the bar lies on the
/// window's bottom edge).
pub fn clamp_bar(wanted_in: i32, top: i32, bottom: i32) -> i32 {
    if bottom <= top {
        return top;
    }
    let mut wanted = wanted_in;
    if wanted < top + SNAP_ZONE {
        return top;
    }
    wanted = wanted.max(top + MIN_PANE);
    if wanted > bottom - SNAP_ZONE {
        return bottom;
    }
    top.max(wanted.min(bottom - MIN_PANE))
}

/// FL's TQuickSplitter: the fraction a bar top stands for (0.5 when there is no travel).
pub fn aspect_of(bar_top: i32, top: i32, bottom: i32) -> f32 {
    if bottom <= top {
        return 0.5;
    }
    clamp_aspect((bar_top - top) as f32 / (bottom - top) as f32)
}

/// The bar top of a fraction (rounded, then the SplitterChanging rule).
pub fn bar_top_of(aspect: f32, top: i32, bottom: i32) -> i32 {
    if bottom <= top {
        return top;
    }
    let offset = (clamp_aspect(aspect) * (bottom - top) as f32).round() as i32; // std::lround
    clamp_bar(top + offset, top, bottom)
}

/// Right-click / double-click / Shift+Enter: swaps the place with the spare one. `current` is the fraction
/// of where the bar is now. Without a spare place it goes to the default place (and remembers none, as FL).
pub fn toggle_alternate(s: &mut State, current: f32) {
    if s.spare < 0.0 {
        s.aspect = DEFAULT_ASPECT;
        return;
    }
    let spare = s.spare;
    s.spare = clamp_aspect(current);
    s.aspect = clamp_aspect(spare);
}

/// Middle-click on the bar: the default place (FL: the splitter's default fraction); the spare place stays.
pub fn reset_to_default(s: &mut State) {
    s.aspect = DEFAULT_ASPECT;
}

/// The percentage FL's hint bar shows while the bar moves.
pub fn percent_of(aspect: f32) -> i32 {
    (clamp_aspect(aspect) * 100.0).round() as i32
}

fn number(v: f32) -> String {
    // The shortest text that reads back as the same float (std::to_chars in the C++); Rust's Display for f32
    // is also a shortest round-trip representation ("0.8", "1", "0.4375").
    format!("{v}")
}

/// The settings file's text: "aspect=0.8\nspare=1\n"; unknown lines are ignored, missing values keep FL's defaults.
pub fn to_text(s: &State) -> String {
    let spare = if s.spare < 0.0 { -1.0 } else { clamp_aspect(s.spare) };
    format!("aspect={}\nspare={}\n", number(clamp_aspect(s.aspect)), number(spare))
}

/// A float read the way `std::istringstream >> float` reads it: the longest numeric prefix (so "0,5" reads 0,
/// and "abc" reads nothing). "nan"/"inf" read as the non-finite values and are then rejected by the caller,
/// exactly as in the C++ `!std::isfinite(value)` guard.
fn parse_stream_float(text: &str) -> Option<f32> {
    let t = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    for (word, value) in [("nan", f32::NAN), ("inf", f32::INFINITY), ("infinity", f32::INFINITY)] {
        let w = if lower.starts_with('-') { &lower[1..] } else if lower.starts_with('+') { &lower[1..] } else { &lower[..] };
        if w.starts_with(word) {
            return Some(if lower.starts_with('-') { -value } else { value });
        }
    }
    let bytes = t.as_bytes();
    let mut i = 0usize;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut digits = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    t[..i].parse::<f32>().ok()
}

/// The settings text back (see `to_text`); a negative spare stays -1 (none), other values clamp to 0..1.
pub fn from_text(text: &str) -> State {
    let mut s = State::default();
    for line in text.split('\n') {
        let Some(eq) = line.find('=') else { continue };
        let key = &line[..eq];
        let Some(value) = parse_stream_float(&line[eq + 1..]).filter(|v| v.is_finite()) else { continue };
        if key == "aspect" {
            s.aspect = clamp_aspect(value);
        } else if key == "spare" {
            s.spare = if value < 0.0 { -1.0 } else { clamp_aspect(value) };
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // evpane190fz_fl_defaults (EvPane190fzTests.inc)
    #[test]
    fn fl_defaults() {
        assert_eq!(BAR_THICKNESS, 10);
        assert_eq!(MIN_PANE, 46);
        assert_eq!(SNAP_ZONE, 23);
        let s = State::default();
        assert_eq!(s.aspect, 0.8);
        assert_eq!(s.spare, 1.0);
        assert_eq!(percent_of(s.aspect), 80);
    }

    // evpane190fz_clamp_snaps_and_keeps_46_px (EvPane190fzTests.inc)
    #[test]
    fn clamp_snaps_and_keeps_46px() {
        let (top, bottom) = (70, 690); // a 700 px Piano roll: the bar runs from under the ruler to the bottom edge
        assert_eq!(clamp_bar(top, top, bottom), top);
        assert_eq!(clamp_bar(top + 22, top, bottom), top); // inside the snap zone: the grid folds away
        assert_eq!(clamp_bar(top + 23, top, bottom), top + 46); // outside it: the grid keeps 46 px
        assert_eq!(clamp_bar(top + 40, top, bottom), top + 46);
        assert_eq!(clamp_bar(400, top, bottom), 400); // anywhere in the middle
        assert_eq!(clamp_bar(bottom - 46, top, bottom), bottom - 46);
        assert_eq!(clamp_bar(bottom - 30, top, bottom), bottom - 46); // the event editor keeps 46 px
        assert_eq!(clamp_bar(bottom - 23, top, bottom), bottom - 46);
        assert_eq!(clamp_bar(bottom - 22, top, bottom), bottom); // inside the snap zone: the event editor folds away
        assert_eq!(clamp_bar(bottom + 50, top, bottom), bottom);
        assert_eq!(clamp_bar(-500, top, bottom), top);
        assert_eq!(clamp_bar(300, 100, 100), 100); // no travel (a tiny window)
        assert_eq!(clamp_bar(300, 100, 50), 100);
    }

    // evpane190fz_place_is_a_fraction_of_the_travel (EvPane190fzTests.inc)
    #[test]
    fn place_is_a_fraction_of_the_travel() {
        let (top, bottom) = (70, 690);
        assert_eq!(aspect_of(top, top, bottom), 0.0);
        assert_eq!(aspect_of(bottom, top, bottom), 1.0);
        assert_eq!(aspect_of(bottom + 100, top, bottom), 1.0);
        assert_eq!(aspect_of(10, 10, 10), 0.5); // (FL: 0.5 when Min == Max)
        assert_eq!(bar_top_of(0.8, top, bottom), top + 496); // FL's default: the event editor gets the bottom fifth
        assert_eq!(bar_top_of(1.0, top, bottom), bottom);
        assert_eq!(bar_top_of(0.0, top, bottom), top);
        assert_eq!(bar_top_of(0.02, top, bottom), top); // the snap rule applies to a remembered place too
        assert_eq!(bar_top_of(2.0, top, bottom), bottom); // (clamped to 0..1)
        for y in top + 46..=bottom - 46 {
            // every place a drag can leave round-trips
            assert_eq!(bar_top_of(aspect_of(y, top, bottom), top, bottom), y);
        }
        // a taller window keeps the proportion
        let a = aspect_of(400, top, bottom);
        let taller = bar_top_of(a, top, bottom + 300);
        assert!(((taller - top) as f32 / (bottom + 300 - top) as f32 - a).abs() < 0.002);
    }

    // evpane190fz_alternate_size_and_default (EvPane190fzTests.inc)
    #[test]
    fn alternate_size_and_default() {
        let mut s = State::default();
        toggle_alternate(&mut s, 0.8); // the first right-click: the spare place (1.0) = the event editor folded away
        assert_eq!((s.aspect, s.spare), (1.0, 0.8));
        toggle_alternate(&mut s, 1.0); // and back
        assert_eq!((s.aspect, s.spare), (0.8, 1.0));
        s.aspect = 0.45; // after a drag the swap remembers the dragged place
        toggle_alternate(&mut s, 0.45);
        assert_eq!((s.aspect, s.spare), (1.0, 0.45));
        toggle_alternate(&mut s, 1.0);
        assert_eq!((s.aspect, s.spare), (0.45, 1.0));
        reset_to_default(&mut s); // middle-click: the default place, the spare one stays
        assert_eq!((s.aspect, s.spare), (0.8, 1.0));
        let mut none = State { aspect: 0.3, spare: -1.0 }; // no spare place (FL: -1): the default place, nothing remembered
        toggle_alternate(&mut none, 0.3);
        assert_eq!((none.aspect, none.spare), (0.8, -1.0));
    }

    // evpane190fz_settings_text_round_trip (EvPane190fzTests.inc)
    #[test]
    fn settings_text_round_trip() {
        let s = State { aspect: 0.4375, spare: 1.0 };
        assert_eq!(from_text(&to_text(&s)), s);
        for y in 0..=620 {
            // every place a drag gives reads back exactly
            let dragged = State { aspect: aspect_of(70 + y, 70, 690), spare: 1.0 };
            assert_eq!(from_text(&to_text(&dragged)), dragged, "y={y}");
        }
        assert_eq!(to_text(&State::default()), "aspect=0.8\nspare=1\n");
        assert_eq!(from_text(""), State::default()); // no file: FL's defaults
        assert_eq!(from_text("aspect=abc\nspare=\n"), State::default()); // unreadable values keep the defaults
        assert!(from_text("aspect=0,5\n").aspect == 0.0 || from_text("aspect=0,5\n").aspect == 0.8); // never 0.5 from a comma
        assert_eq!(from_text("aspect=7\nspare=-3\n"), State { aspect: 1.0, spare: -1.0 });
        assert_eq!(from_text("junk\nspare=0.25\r\naspect=0.6\n"), State { aspect: 0.6, spare: 0.25 });
        assert_eq!(from_text("aspect=nan\n").aspect, 0.8);
    }

    #[test]
    fn percent_and_non_finite_edges() {
        assert_eq!(percent_of(0.0), 0);
        assert_eq!(percent_of(1.0), 100);
        assert_eq!(percent_of(2.0), 100); // clamped first
        assert_eq!(percent_of(f32::NAN), 80); // clampAspect falls back to the default place
        assert_eq!(clamp_aspect(f32::INFINITY), DEFAULT_ASPECT);
        assert_eq!(clamp_aspect(-0.25), 0.0);
        assert_eq!(from_text("aspect=inf\nspare=1e2\n"), State { aspect: 0.8, spare: 1.0 });
        // a spare written from a negative state reads back as -1 (none), never as a place
        assert_eq!(to_text(&State { aspect: 0.3, spare: -1.0 }), "aspect=0.3\nspare=-1\n");
        assert_eq!(from_text("aspect=0.3\nspare=-1\n").spare, -1.0);
    }
}
