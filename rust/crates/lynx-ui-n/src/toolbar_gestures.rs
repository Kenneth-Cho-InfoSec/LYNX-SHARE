//! The toolbar widgets' gestures as small state machines. Port of the `mouseDown` / `mouseUp` decisions in
//! `src/ui/Toolbar.cpp` for the output monitor, the Link toggle, the key panel, the master knob, the pinned
//! actions and the time display. The JUCE events and the drawing are host glue.

use crate::livescale;

/// A press on the output monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputClick {
    /// A press on the peak numbers resets them.
    ResetValues,
    /// Anywhere else on a left press: the next display mode.
    NextMode,
}

pub fn output_click(left: bool, values_area_contains: bool) -> Option<OutputClick> {
    if !left {
        return None;
    }
    Some(if values_area_contains { OutputClick::ResetValues } else { OutputClick::NextMode })
}

/// A press on the Link toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkPress {
    Menu,
    Toggle,
}

pub fn link_press(popup: bool, arrow_contains: bool, left: bool) -> Option<LinkPress> {
    if popup || arrow_contains {
        Some(LinkPress::Menu)
    } else if left {
        Some(LinkPress::Toggle)
    } else {
        None
    }
}

/// A press on the key panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPress {
    /// One of Live's three parts (the switch, root, mode).
    Part(i32),
    /// The key menu.
    Menu,
}

pub fn key_press(three_parts: bool, left: bool, popup: bool, x: i32, width: i32) -> Option<KeyPress> {
    if three_parts && left && !popup {
        return Some(KeyPress::Part(match livescale::part_at(x, width) {
            livescale::Part::Toggle => 0,
            livescale::Part::Root => 1,
            livescale::Part::Mode => 2,
        }));
    }
    if left || popup {
        Some(KeyPress::Menu)
    } else {
        None
    }
}

/// A press on the master knob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MasterPress {
    Menu,
    Reset,
    Slider(f32),
    Drag,
}

pub fn master_press(available: bool, popup: bool, reset: bool, slider: bool, rail_hit: bool, x: f32) -> Option<MasterPress> {
    if !available {
        return None;
    }
    if popup {
        return Some(MasterPress::Menu);
    }
    if reset {
        return Some(MasterPress::Reset);
    }
    if slider && rail_hit {
        return Some(MasterPress::Slider(x));
    }
    Some(MasterPress::Drag)
}

/// A press on the pinned actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinnedPress {
    More,
    Menu(i32),
    BarMenu,
    Press(i32),
}

pub fn pinned_press(more_contains: bool, chip: i32, popup: bool) -> PinnedPress {
    if more_contains {
        return PinnedPress::More;
    }
    if popup {
        return if chip >= 0 { PinnedPress::Menu(chip) } else { PinnedPress::BarMenu };
    }
    PinnedPress::Press(chip)
}

/// What releasing a pinned chip does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinnedRelease {
    Move(i32, i32),
    Run(i32),
    None,
}

pub fn pinned_release(from: i32, dragging: bool, drag_to: i32, chip_at_release: i32, popup: bool, enabled: bool) -> PinnedRelease {
    if dragging {
        return match crate::toolbar_misc::pinned_drop(from, drag_to) {
            Some((a, b)) => PinnedRelease::Move(a, b),
            None => PinnedRelease::None,
        };
    }
    if from >= 0 && from == chip_at_release && !popup && enabled {
        PinnedRelease::Run(from)
    } else {
        PinnedRelease::None
    }
}

/// A click on the time display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimePress {
    Menu,
    NextMode,
}

pub fn time_press(popup: bool) -> TimePress {
    if popup { TimePress::Menu } else { TimePress::NextMode }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_and_link() {
        assert_eq!(output_click(true, false), Some(OutputClick::NextMode));
        assert_eq!(output_click(true, true), Some(OutputClick::ResetValues));
        assert_eq!(output_click(false, true), None);
        assert_eq!(link_press(false, false, true), Some(LinkPress::Toggle));
        assert_eq!(link_press(false, true, true), Some(LinkPress::Menu));
        assert_eq!(link_press(true, false, false), Some(LinkPress::Menu));
        assert_eq!(link_press(false, false, false), None);
    }

    #[test]
    fn key_and_master() {
        assert_eq!(key_press(true, true, false, 0, 145), Some(KeyPress::Part(0)));
        assert_eq!(key_press(true, true, false, 100, 145), Some(KeyPress::Part(2)));
        assert_eq!(key_press(true, false, true, 0, 145), Some(KeyPress::Menu));
        assert_eq!(key_press(false, true, false, 0, 145), Some(KeyPress::Menu));
        assert_eq!(key_press(false, false, false, 0, 145), None);
        assert_eq!(master_press(false, false, false, false, false, 0.0), None);
        assert_eq!(master_press(true, true, false, false, false, 0.0), Some(MasterPress::Menu));
        assert_eq!(master_press(true, false, true, false, false, 0.0), Some(MasterPress::Reset));
        assert_eq!(master_press(true, false, false, true, true, 12.0), Some(MasterPress::Slider(12.0)));
        assert_eq!(master_press(true, false, false, true, false, 12.0), Some(MasterPress::Drag));
        assert_eq!(master_press(true, false, false, false, false, 12.0), Some(MasterPress::Drag));
    }

    #[test]
    fn pinned_and_time() {
        assert_eq!(pinned_press(true, 3, false), PinnedPress::More);
        assert_eq!(pinned_press(false, 3, true), PinnedPress::Menu(3));
        assert_eq!(pinned_press(false, -1, true), PinnedPress::BarMenu);
        assert_eq!(pinned_press(false, 2, false), PinnedPress::Press(2));
        assert_eq!(pinned_release(1, true, 3, 1, false, true), PinnedRelease::Move(1, 2));
        assert_eq!(pinned_release(1, true, 2, 1, false, true), PinnedRelease::None);
        assert_eq!(pinned_release(1, false, -1, 1, false, true), PinnedRelease::Run(1));
        assert_eq!(pinned_release(1, false, -1, 1, false, false), PinnedRelease::None);
        assert_eq!(pinned_release(1, false, -1, 2, false, true), PinnedRelease::None);
        assert_eq!(pinned_release(1, false, -1, 1, true, true), PinnedRelease::None);
        assert_eq!(time_press(false), TimePress::NextMode);
        assert_eq!(time_press(true), TimePress::Menu);
    }
}
