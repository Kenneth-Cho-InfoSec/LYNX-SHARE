//! The toolbar's and the workspace's switches of the Playlist view group (LYNX extras, round
//! 190so; each kept in ui-options.txt by the app): `toolbarextras` (the output meter's peak
//! values, the second smaller time readout) and `emptyworkspace` (a double click on the empty
//! workspace shows the Playlist). Port of `src/core/ViewExtras.h`.

pub mod toolbarextras {
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    static METER_VALUES: AtomicBool = AtomicBool::new(true);
    static SECONDARY_TIME: AtomicBool = AtomicBool::new(false);
    static SECONDARY_UNIT: AtomicI32 = AtomicI32::new(Secondary::Automatic as i32);
    static PINNED_ACTIONS: AtomicBool = AtomicBool::new(true);
    static KEYBOARD_MIDDLE_CLICK: AtomicBool = AtomicBool::new(true);
    static HEADER_ROOM: AtomicBool = AtomicBool::new(true);

    /// The output meter's held peaks as numbers beside its bars (on by default).
    pub fn meter_values() -> bool {
        METER_VALUES.load(Ordering::Relaxed)
    }
    pub fn set_meter_values(on: bool) {
        METER_VALUES.store(on, Ordering::Relaxed);
    }

    /// The second readout's switch (Settings › LYNX extras).
    pub fn secondary_time() -> bool {
        SECONDARY_TIME.load(Ordering::Relaxed)
    }
    pub fn set_secondary_time(on: bool) {
        SECONDARY_TIME.store(on, Ordering::Relaxed);
    }

    // The second readout's unit (the time display's right-click menu › Secondary time unit).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(i32)]
    pub enum Secondary {
        None = 0,
        Automatic,
        Bars,
        Clock,
        Smpte,
        Beats,
    }

    pub fn secondary_unit() -> Secondary {
        unit_from_int(SECONDARY_UNIT.load(Ordering::Relaxed))
    }
    pub fn set_secondary_unit(unit: Secondary) {
        SECONDARY_UNIT.store(unit as i32, Ordering::Relaxed);
    }

    // What the second readout shows for a main display showing time (`main_shows_time`: M:S:CS or
    // SMPTE) or bars. `automatic`: the other kind of the main display's.
    pub fn resolve(unit: Secondary, main_shows_time: bool) -> Secondary {
        if unit == Secondary::Automatic {
            if main_shows_time { Secondary::Bars } else { Secondary::Clock }
        } else {
            unit
        }
    }

    // Round 190ss: pinned palette actions as toolbar buttons, the typing-keyboard button's
    // middle click, and the wider linked header's room — all on by default, taking no FL gesture.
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

    pub fn unit_to_int(s: Secondary) -> i32 {
        s as i32
    }

    pub fn unit_from_int(v: i32) -> Secondary {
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
}

pub mod emptyworkspace {
    use std::sync::atomic::{AtomicBool, Ordering};

    static DOUBLE_CLICK: AtomicBool = AtomicBool::new(true);

    /// A double click on the empty workspace shows the Playlist (on by default).
    pub fn double_click() -> bool {
        DOUBLE_CLICK.load(Ordering::Relaxed)
    }
    pub fn set_double_click(on: bool) {
        DOUBLE_CLICK.store(on, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::emptyworkspace;
    use super::toolbarextras::{self, Secondary};

    // playlistview190so_extras_listed_and_defaults_match (the switch lines)
    #[test]
    fn view_switch_defaults() {
        assert!(toolbarextras::meter_values());
        assert!(!toolbarextras::secondary_time());
        assert_eq!(toolbarextras::resolve(Secondary::Automatic, false), Secondary::Clock);
        assert_eq!(toolbarextras::resolve(Secondary::Automatic, true), Secondary::Bars);
        assert_eq!(toolbarextras::resolve(Secondary::Smpte, false), Secondary::Smpte);
        assert_eq!(toolbarextras::unit_from_int(99), Secondary::Automatic);
        assert_eq!(toolbarextras::unit_to_int(Secondary::Beats), 5);
        assert_eq!(toolbarextras::unit_from_int(-1), Secondary::Automatic);
        assert_eq!(toolbarextras::secondary_unit(), Secondary::Automatic);
        assert!(toolbarextras::pinned_actions() && toolbarextras::keyboard_middle_click() && toolbarextras::header_room());
        assert!(emptyworkspace::double_click());
        toolbarextras::set_secondary_time(true);
        toolbarextras::set_secondary_unit(Secondary::Smpte);
        assert!(toolbarextras::secondary_time());
        assert_eq!(toolbarextras::secondary_unit(), Secondary::Smpte);
        toolbarextras::set_secondary_time(false);
        toolbarextras::set_secondary_unit(Secondary::Automatic);
    }
}
