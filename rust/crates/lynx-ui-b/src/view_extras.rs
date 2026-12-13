//! Port of `src/core/ViewExtras.h`: toolbar and workspace switches of the Playlist view group.

use std::sync::atomic::{AtomicBool, Ordering};

/// The second time readout's unit (`Secondary time unit` in the time display's right-click menu).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum Secondary {
    None = 0,
    #[default]
    Automatic = 1,
    Bars = 2,
    Clock = 3,
    Smpte = 4,
    Beats = 5,
}

pub const METER_VALUES_DEFAULT: bool = true;
pub const SECONDARY_TIME_DEFAULT: bool = false;
pub const PINNED_ACTIONS_DEFAULT: bool = true;
pub const KEYBOARD_MIDDLE_CLICK_DEFAULT: bool = true;
pub const HEADER_ROOM_DEFAULT: bool = true;
pub const EMPTY_WORKSPACE_DOUBLE_CLICK_DEFAULT: bool = true;

static METER_VALUES: AtomicBool = AtomicBool::new(METER_VALUES_DEFAULT);
static SECONDARY_TIME: AtomicBool = AtomicBool::new(SECONDARY_TIME_DEFAULT);
static PINNED_ACTIONS: AtomicBool = AtomicBool::new(PINNED_ACTIONS_DEFAULT);
static KEYBOARD_MIDDLE_CLICK: AtomicBool = AtomicBool::new(KEYBOARD_MIDDLE_CLICK_DEFAULT);
static HEADER_ROOM: AtomicBool = AtomicBool::new(HEADER_ROOM_DEFAULT);
static EMPTY_WORKSPACE_DOUBLE_CLICK: AtomicBool = AtomicBool::new(EMPTY_WORKSPACE_DOUBLE_CLICK_DEFAULT);

pub fn meter_values() -> bool {
    METER_VALUES.load(Ordering::Relaxed)
}
pub fn set_meter_values(on: bool) {
    METER_VALUES.store(on, Ordering::Relaxed);
}

pub fn secondary_time() -> bool {
    SECONDARY_TIME.load(Ordering::Relaxed)
}
pub fn set_secondary_time(on: bool) {
    SECONDARY_TIME.store(on, Ordering::Relaxed);
}

pub fn pinned_actions() -> bool {
    PINNED_ACTIONS.load(Ordering::Relaxed)
}
pub fn set_pinned_actions(on: bool) {
    PINNED_ACTIONS.store(on, Ordering::Relaxed);
}

pub fn keyboard_middle_click() -> bool {
    KEYBOARD_MIDDLE_CLICK.load(Ordering::Relaxed)
}
pub fn set_keyboard_middle_click(on: bool) {
    KEYBOARD_MIDDLE_CLICK.store(on, Ordering::Relaxed);
}

pub fn header_room() -> bool {
    HEADER_ROOM.load(Ordering::Relaxed)
}
pub fn set_header_room(on: bool) {
    HEADER_ROOM.store(on, Ordering::Relaxed);
}

pub fn empty_workspace_double_click() -> bool {
    EMPTY_WORKSPACE_DOUBLE_CLICK.load(Ordering::Relaxed)
}
pub fn set_empty_workspace_double_click(on: bool) {
    EMPTY_WORKSPACE_DOUBLE_CLICK.store(on, Ordering::Relaxed);
}

/// What the second readout shows for a main display showing time (`main_shows_time`: M:S:CS or SMPTE) or bars.
pub const fn resolve(unit: Secondary, main_shows_time: bool) -> Secondary {
    if matches!(unit, Secondary::Automatic) {
        if main_shows_time { Secondary::Bars } else { Secondary::Clock }
    } else {
        unit
    }
}

pub const fn unit_to_int(s: Secondary) -> i32 {
    s as i32
}

pub const fn unit_from_int(v: i32) -> Secondary {
    match v {
        0 => Secondary::None,
        1 => Secondary::Automatic,
        2 => Secondary::Bars,
        3 => Secondary::Clock,
        4 => Secondary::Smpte,
        5 => Secondary::Beats,
        _ => Secondary::Automatic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/PlaylistView190soTests.inc
    #[test]
    fn playlistview190so_view_extras() {
        assert!(empty_workspace_double_click());
        assert!(meter_values());
        assert!(!secondary_time());
        assert_eq!(resolve(Secondary::Automatic, false), Secondary::Clock);
        assert_eq!(resolve(Secondary::Automatic, true), Secondary::Bars);
        assert_eq!(resolve(Secondary::Smpte, false), Secondary::Smpte);
        assert_eq!(unit_from_int(99), Secondary::Automatic);
        assert_eq!(unit_to_int(Secondary::Beats), 5);
    }

    // tests/Custom190ssTests.inc
    #[test]
    fn custom190ss_toolbar_and_header_defaults() {
        assert!(pinned_actions());
        assert!(keyboard_middle_click());
        assert!(header_room());
    }
}
