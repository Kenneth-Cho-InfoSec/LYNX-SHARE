//! Round 190oo (O-5, design review CS-8's full form; LYNX extra, on by default since round 190qk): Live 12's
//! three-part scale control in the Clip-launch control bar instead of the one key box — the scale switch ("♭#",
//! drawn as LYNX vectors), the root chooser ("C ▾") and the mode chooser ("Major ▾"), the two choosers dimmed while
//! the switch is off (design190ia/shots/ref/live-arrangement-audiolane.png: 17 + 44 + 66 px with 2 px gaps at Live's
//! 100 %). It edits the one project key (core/ProjectKey.h): the switch on = a key is set; off = none. While it is
//! off the choosers keep the key last shown (not saved, as Live keeps its root and mode while Scale Mode is off) and
//! the switch brings it back.
//! No JUCE: tested in tests/Lanes190ooTests.inc; ui/Toolbar.cpp (KeyPanel) paints it, ui/MainComponent.cpp wires it.
//!
//! Port of `core/LiveScaleControl.h`. The C++ `shown` was an inline variable set from ui-options.txt
//! ("liveScaleControl"); here the default (on, round 190qk) is a constant and the setting read stays with the UI."""

/// On by default (round 190qk) — ui-options.txt `liveScaleControl`.
pub const SHOWN: bool = true;

pub const TOGGLE_WIDTH: i32 = 18;
pub const GAP: i32 = 2;
pub const ROOT_SHARE: i32 = 52;
pub const MODE_SHARE: i32 = 70; // (the choosers split the rest as Live's 44 : 66, rounded up)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Parts {
    pub toggle_x: i32,
    pub toggle_w: i32,
    pub root_x: i32,
    pub root_w: i32,
    pub mode_x: i32,
    pub mode_w: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Toggle = 0,
    Root = 1,
    Mode = 2,
}

/// The three parts in a box `width` px wide (the key box's ~145 px): the switch keeps its 18 px (less only in a very
/// narrow box), the choosers share the rest.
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

    // lanes190oo_live_scale_control_parts (Lanes190ooTests.inc; the LynxExtras listing
    // "controlBar.liveScale" -> "ui-options.txt:liveScaleControl" lives with the extras table)
    #[test]
    fn live_scale_control_parts() {
        assert!(SHOWN); // a LYNX extra: on by default since round 190qk
        // the key box's 145 px: the 18 px switch, then root and mode as Live's 44 : 66, 2 px apart
        let p = split(145);
        assert_eq!((p.toggle_x, p.toggle_w), (0, 18));
        assert_eq!((p.root_x, p.root_w), (20, 52));
        assert_eq!((p.mode_x, p.mode_w), (74, 71));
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
        assert_eq!(n.toggle_w, 10);
        assert_eq!(n.root_w + n.mode_w, 26);
        assert!(n.root_w > 0 && n.mode_w > 0);
        assert_eq!(split(0).mode_w, 0);
        assert_eq!(split(-5).toggle_w, 0);
    }

    #[test]
    fn parts_tile_the_box_without_overlap() {
        for w in 0..400 {
            let p = split(w);
            assert_eq!(p.toggle_x, 0);
            assert_eq!(p.root_x, p.toggle_x + p.toggle_w + GAP);
            assert_eq!(p.mode_x, p.root_x + p.root_w + GAP);
            // below ~16 px the two gaps alone overflow the box (the C++ adds them unconditionally)
            if w >= 16 {
                assert_eq!(p.mode_x + p.mode_w, w, "width {w}");
            }
            assert!(p.toggle_w >= 0 && p.root_w >= 0 && p.mode_w >= 0, "width {w}");
        }
    }
}
