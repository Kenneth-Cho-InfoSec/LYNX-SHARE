//! The Piano roll's event-editor divider. Port of `src/core/EventPaneSplit.h`: the splitter keeps
//! its place as a fraction of its travel, snaps to either end, folds a pane away, swaps with a
//! spare place and remembers it as text. Pure logic, no JUCE.

pub const BAR_THICKNESS: i32 = 10; // the divider bar's height (FL: Splitter.Height = 10)
pub const MIN_PANE: i32 = 46; // the least a pane keeps while it shows (FL: round (46 * scale))
pub const SNAP_ZONE: i32 = MIN_PANE / 2; // closer than this to an end: the pane folds away (FL: 23)
pub const DEFAULT_ASPECT: f32 = 0.8; // FL's SplitterAspect default for the Piano roll
pub const DEFAULT_SPARE: f32 = 1.0; // FL's SplitterSpareAspect default: the alternate size hides the event editor

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    /// The bar's place in its travel, 0..1.
    pub aspect: f32,
    /// The alternate place (a negative value: none, the default place is used).
    pub spare: f32,
}

impl Default for State {
    fn default() -> Self {
        Self { aspect: DEFAULT_ASPECT, spare: DEFAULT_SPARE }
    }
}

pub fn clamp_aspect(a: f32) -> f32 {
    if a.is_finite() {
        a.clamp(0.0, 1.0)
    } else {
        DEFAULT_ASPECT
    }
}

/// The bar's top for a wanted one, with FL's SplitterChanging rule; `top` is the end where the grid
/// is folded away and `bottom` the end where the event editor is.
pub fn clamp_bar(wanted: i32, top: i32, bottom: i32) -> i32 {
    if bottom <= top {
        return top;
    }
    if wanted < top + SNAP_ZONE {
        return top;
    }
    let wanted = wanted.max(top + MIN_PANE);
    if wanted > bottom - SNAP_ZONE {
        return bottom;
    }
    top.max(wanted.min(bottom - MIN_PANE))
}

/// The fraction a bar top stands for (0.5 when there is no travel).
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
    clamp_bar(top + (clamp_aspect(aspect) * (bottom - top) as f32).round() as i32, top, bottom)
}

/// Right-click / double-click / Shift+Enter: swaps the place with the spare one. `current` is the
/// fraction of where the bar is now. Without a spare place it goes to the default place.
pub fn toggle_alternate(s: &mut State, current: f32) {
    if s.spare < 0.0 {
        s.aspect = DEFAULT_ASPECT;
        return;
    }
    let spare = s.spare;
    s.spare = clamp_aspect(current);
    s.aspect = clamp_aspect(spare);
}

/// Middle-click on the bar: the default place; the spare place stays.
pub fn reset_to_default(s: &mut State) {
    s.aspect = DEFAULT_ASPECT;
}

/// The percentage FL's hint bar shows while the bar moves.
pub fn percent_of(aspect: f32) -> i32 {
    (clamp_aspect(aspect) * 100.0).round() as i32
}

/// The settings file's text: `aspect=0.8\nspare=1\n`.
pub fn to_text(s: &State) -> String {
    // Rust's Display for f32 is the shortest text that reads back as the same float, as std::to_chars.
    let aspect = clamp_aspect(s.aspect);
    let spare = if s.spare < 0.0 { -1.0 } else { clamp_aspect(s.spare) };
    format!("aspect={aspect}\nspare={spare}\n")
}

/// Reads [`to_text`]'s text; unknown lines are ignored, missing values keep FL's defaults.
pub fn from_text(text: &str) -> State {
    let mut s = State::default();
    for line in text.lines() {
        let Some(eq) = line.find('=') else { continue };
        let key = &line[..eq];
        let Ok(value) = line[eq + 1..].trim().parse::<f32>() else { continue };
        if !value.is_finite() {
            continue;
        }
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

    // tests/EvPane190fzTests.inc: evpane190fz_fl_defaults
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

    // tests/EvPane190fzTests.inc: evpane190fz_clamp_snaps_and_keeps_46_px
    #[test]
    fn clamp_snaps_and_keeps_46_px() {
        let (top, bottom) = (70, 690);
        assert_eq!(clamp_bar(top, top, bottom), top);
        assert_eq!(clamp_bar(top + 22, top, bottom), top);
        assert_eq!(clamp_bar(top + 23, top, bottom), top + 46);
        assert_eq!(clamp_bar(top + 40, top, bottom), top + 46);
        assert_eq!(clamp_bar(400, top, bottom), 400);
        assert_eq!(clamp_bar(bottom - 46, top, bottom), bottom - 46);
        assert_eq!(clamp_bar(bottom - 30, top, bottom), bottom - 46);
        assert_eq!(clamp_bar(bottom - 23, top, bottom), bottom - 46);
        assert_eq!(clamp_bar(bottom - 22, top, bottom), bottom);
        assert_eq!(clamp_bar(bottom + 50, top, bottom), bottom);
        assert_eq!(clamp_bar(-500, top, bottom), top);
        assert_eq!(clamp_bar(300, 100, 100), 100);
        assert_eq!(clamp_bar(300, 100, 50), 100);
    }

    // tests/EvPane190fzTests.inc: evpane190fz_place_is_a_fraction_of_the_travel
    #[test]
    fn place_is_a_fraction_of_the_travel() {
        let (top, bottom) = (70, 690);
        assert_eq!(aspect_of(top, top, bottom), 0.0);
        assert_eq!(aspect_of(bottom, top, bottom), 1.0);
        assert_eq!(aspect_of(bottom + 100, top, bottom), 1.0);
        assert_eq!(aspect_of(10, 10, 10), 0.5);
        assert_eq!(bar_top_of(0.8, top, bottom), top + 496);
        assert_eq!(bar_top_of(1.0, top, bottom), bottom);
        assert_eq!(bar_top_of(0.0, top, bottom), top);
        assert_eq!(bar_top_of(0.02, top, bottom), top);
        assert_eq!(bar_top_of(2.0, top, bottom), bottom);
        for y in (top + 46)..=(bottom - 46) {
            assert_eq!(bar_top_of(aspect_of(y, top, bottom), top, bottom), y);
        }
        // a taller window keeps the proportion
        let a = aspect_of(400, top, bottom);
        let taller = bar_top_of(a, top, bottom + 300);
        assert!(((taller - top) as f32 / (bottom + 300 - top) as f32 - a).abs() < 0.002);
    }

    // tests/EvPane190fzTests.inc: evpane190fz_alternate_size_and_default
    #[test]
    fn alternate_size_and_default() {
        let mut s = State::default();
        toggle_alternate(&mut s, 0.8);
        assert_eq!(s.aspect, 1.0);
        assert_eq!(s.spare, 0.8);
        toggle_alternate(&mut s, 1.0);
        assert_eq!(s.aspect, 0.8);
        assert_eq!(s.spare, 1.0);
        s.aspect = 0.45;
        toggle_alternate(&mut s, 0.45);
        assert_eq!(s.aspect, 1.0);
        assert_eq!(s.spare, 0.45);
        toggle_alternate(&mut s, 1.0);
        assert_eq!(s.aspect, 0.45);
        assert_eq!(s.spare, 1.0);
        reset_to_default(&mut s);
        assert_eq!(s.aspect, 0.8);
        assert_eq!(s.spare, 1.0);
        let mut none = State { aspect: 0.3, spare: -1.0 };
        toggle_alternate(&mut none, 0.3);
        assert_eq!(none.aspect, 0.8);
        assert_eq!(none.spare, -1.0);
    }

    // tests/EvPane190fzTests.inc: evpane190fz_settings_text_round_trip
    #[test]
    fn settings_text_round_trip() {
        let s = State { aspect: 0.4375, spare: 1.0 };
        assert_eq!(from_text(&to_text(&s)), s);
        for y in 0..=620 {
            let dragged = State { aspect: aspect_of(70 + y, 70, 690), spare: 1.0 };
            assert_eq!(from_text(&to_text(&dragged)), dragged);
        }
        assert_eq!(to_text(&State::default()), "aspect=0.8\nspare=1\n");
        assert_eq!(from_text(""), State::default());
        assert_eq!(from_text("aspect=abc\nspare=\n"), State::default());
        let comma = from_text("aspect=0,5\n").aspect;
        assert!(comma == 0.0 || comma == 0.8);
        assert_eq!(from_text("aspect=7\nspare=-3\n"), State { aspect: 1.0, spare: -1.0 });
        assert_eq!(from_text("junk\nspare=0.25\r\naspect=0.6\n"), State { aspect: 0.6, spare: 0.25 });
        assert_eq!(from_text("aspect=nan\n").aspect, 0.8);
    }
}
