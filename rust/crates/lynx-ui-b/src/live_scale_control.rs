//! Port of `src/core/LiveScaleControl.h`: Live 12's three-part scale control in the Clip-launch bar.
//!
//! The scale switch, the root chooser and the mode chooser edit the one project key. The geometry is
//! pure data; the painting stays with the host.

use std::sync::atomic::{AtomicBool, Ordering};

static SHOWN: AtomicBool = AtomicBool::new(true);

/// Whether the control is shown (on by default since round 190qk).
pub fn shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

pub fn set_shown(on: bool) {
    SHOWN.store(on, Ordering::Relaxed);
}

pub const TOGGLE_WIDTH: i32 = 18;
pub const GAP: i32 = 2;
pub const ROOT_SHARE: i32 = 52;
pub const MODE_SHARE: i32 = 70;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub toggle_x: i32,
    pub toggle_w: i32,
    pub root_x: i32,
    pub root_w: i32,
    pub mode_x: i32,
    pub mode_w: i32,
}

/// The three parts in a box `width` px wide: the switch keeps its 18 px (less only in a very narrow
/// box), the choosers share the rest as Live's 44 : 66.
pub fn split(width: i32) -> Parts {
    let width = width.max(0);
    let mut p = Parts::default();
    p.toggle_w = TOGGLE_WIDTH.min(width / 4);
    let rest = (width - p.toggle_w - 2 * GAP).max(0);
    p.root_w = rest * ROOT_SHARE / (ROOT_SHARE + MODE_SHARE);
    p.mode_w = rest - p.root_w;
    p.root_x = p.toggle_w + GAP;
    p.mode_x = p.root_x + p.root_w + GAP;
    p
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Toggle = 0,
    Root = 1,
    Mode = 2,
}

/// The part under x (a gap belongs to the part on its right, so no click is lost).
pub fn part_at(x: i32, width: i32) -> Part {
    let p = split(width);
    if x < p.toggle_x + p.toggle_w {
        Part::Toggle
    } else if x < p.root_x + p.root_w {
        Part::Root
    } else {
        Part::Mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Lanes190ooTests.inc
    #[test]
    fn lanes190oo_live_scale_control_parts() {
        assert!(shown()); // a LYNX extra: on by default since round 190qk
        // the key box's 145 px: the 18 px switch, then root and mode as Live's 44 : 66, 2 px apart
        let p = split(145);
        assert!(p.toggle_x == 0 && p.toggle_w == 18);
        assert!(p.root_x == 20 && p.root_w == 52);
        assert!(p.mode_x == 74 && p.mode_w == 71);
        assert_eq!(p.mode_x + p.mode_w, 145);
        // every x is one of the three (a gap goes to the part on its right)
        assert_eq!(part_at(0, 145), Part::Toggle);
        assert_eq!(part_at(17, 145), Part::Toggle);
        assert_eq!(part_at(18, 145), Part::Root);
        assert_eq!(part_at(71, 145), Part::Root);
        assert_eq!(part_at(72, 145), Part::Mode);
        assert_eq!(part_at(144, 145), Part::Mode);
        // a narrow box keeps all three (the switch gives way first)
        let n = split(40);
        assert!(n.toggle_w == 10 && n.root_w + n.mode_w == 26 && n.root_w > 0 && n.mode_w > 0);
        assert!(split(0).mode_w == 0 && split(-5).toggle_w == 0);
    }
}
