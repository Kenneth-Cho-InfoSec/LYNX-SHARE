//! Port of `src/core/PickerSelection.h`: the Playlist picker's multi-selection and FL's
//! multi-pattern render plan, without JUCE (tests/Gap169kTests.inc).
//!
//! FL evidence (docs/analise/REA_rodada169k.md §2.1–2.2):
//! - PickerPanelMouseDown / MouseUp: a right-button press on an entry that is not selected
//!   (Ctrl up) clears the selection, then selects the entry and opens the menu (so a
//!   right-click on one of several picked patterns keeps them all). A left-button release:
//!   neither Ctrl nor Shift → only that entry; Ctrl → toggles it (an entry selected at the
//!   press is deselected); Shift with a selection → the range from the first selected entry
//!   to the clicked one is added, in that order.
//! - PSPatQuickRenderMenuClick: a Patterns-menu render opened from the picker renders every
//!   picked pattern in selection order; empty ones are skipped, then "Pattern is empty,
//!   nothing to render." when only one was picked, else "Empty patterns were ignored.".
//!   (The renderable test and applying the render stay with `QuickRender.h`'s crate.)

/// The picked entries (pattern indices) in the order they were picked; the first one is the
/// Shift anchor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub items: Vec<i32>,
}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn contains(&self, item: i32) -> bool {
        self.items.contains(&item)
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn add(&mut self, item: i32) {
        if !self.contains(item) {
            self.items.push(item);
        }
    }

    pub fn remove(&mut self, item: i32) {
        self.items.retain(|&i| i != item);
    }
}

/// Right button pressed on `item` (FL's mouse-down, button 1).
pub fn right_down(s: &mut Selection, item: i32, ctrl: bool) {
    if !ctrl && !s.contains(item) {
        s.clear();
    }
    s.add(item);
}

/// Left button pressed on `item`: whether a Ctrl+click release must deselect it (FL's
/// +0x6f6 flag).
pub fn left_down_deselects(s: &Selection, item: i32, ctrl: bool) -> bool {
    ctrl && s.contains(item)
}

/// Left button released on `item` (FL's mouse-up, button 0). `deselect` =
/// `left_down_deselects` at the press.
pub fn left_up(s: &mut Selection, item: i32, ctrl: bool, shift: bool, deselect: bool) {
    if !ctrl && !shift {
        s.clear();
    }
    if ctrl && deselect {
        s.remove(item);
        return;
    }
    if shift && !s.items.is_empty() {
        let anchor = s.items[0];
        let step = if item < anchor { -1 } else { 1 };
        let mut i = anchor;
        while i != item {
            s.add(i);
            i += step;
        }
    }
    s.add(item);
}

/// Drops entries that no longer exist (patterns deleted since).
pub fn clamp(s: &mut Selection, count: i32) {
    s.items.retain(|&i| i >= 0 && i < count);
}

/// What a render of the picked patterns does: the ones to render (selection order) and
/// whether some were skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderPlan {
    pub render: Vec<i32>,
    pub skipped: i32,
    pub picked: i32,
}

pub fn plan_render<F: Fn(i32) -> bool>(picked: &[i32], renderable: F) -> RenderPlan {
    let mut plan = RenderPlan {
        picked: picked.len() as i32,
        ..RenderPlan::default()
    };
    for &p in picked {
        if renderable(p) {
            plan.render.push(p);
        } else {
            plan.skipped += 1;
        }
    }
    plan
}

/// FL's warning after the loop: none, or which text (1 = "Pattern is empty, nothing to
/// render.", 2 = "Empty patterns were ignored.").
pub fn skipped_warning(plan: &RenderPlan) -> i32 {
    if plan.skipped == 0 {
        0
    } else if plan.picked == 1 {
        1
    } else {
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Gap169kTests.inc: gap169k_picker_selection_like_fl
    #[test]
    fn gap169k_picker_selection_like_fl() {
        let mut s = Selection::new();
        // plain click: only that one (PickerPanelMouseUp, no Ctrl / Shift)
        let d0 = left_down_deselects(&s, 3, false);
        left_up(&mut s, 3, false, false, d0);
        assert_eq!(s.items, vec![3]);
        left_up(&mut s, 5, false, false, false);
        assert_eq!(s.items, vec![5]);
        // Ctrl+click adds, Ctrl+click on a picked one takes it out
        let d1 = left_down_deselects(&s, 1, true);
        left_up(&mut s, 1, true, false, d1);
        assert_eq!(s.items, vec![5, 1]);
        let d = left_down_deselects(&s, 5, true);
        assert!(d);
        left_up(&mut s, 5, true, false, d);
        assert_eq!(s.items, vec![1]);
        // Shift+click: the range from the first picked one to the clicked one, in that order
        left_up(&mut s, 4, false, true, false);
        assert_eq!(s.items, vec![1, 2, 3, 4]);
        let mut back = Selection::new();
        back.add(6);
        left_up(&mut back, 3, false, true, false);
        assert_eq!(back.items, vec![6, 5, 4, 3]);
        // Shift with nothing picked: just that one
        let mut none = Selection::new();
        left_up(&mut none, 2, false, true, false);
        assert_eq!(none.items, vec![2]);
        // right-click on a picked one keeps the selection; on another one (no Ctrl) only
        // that one; Ctrl adds
        right_down(&mut s, 2, false);
        assert_eq!(s.items, vec![1, 2, 3, 4]);
        right_down(&mut s, 7, true);
        assert_eq!(s.items, vec![1, 2, 3, 4, 7]);
        right_down(&mut s, 9, false);
        assert_eq!(s.items, vec![9]);
        // deleted patterns drop out
        let mut c = Selection {
            items: vec![0, 4, 2, 7],
        };
        clamp(&mut c, 4);
        assert_eq!(c.items, vec![0, 2]);
    }

    // tests/Gap169kTests.inc: gap169k_render_plan_and_warnings (plan/warning half;
    // patterns 0 and 2 renderable, as in the C++ fixture. The QuickRender apply half
    // stays with its own crate.)
    #[test]
    fn gap169k_render_plan_and_warnings() {
        let renderable = |p: i32| p == 0 || p == 2;
        // picked order is kept, empty ones skipped: "Empty patterns were ignored."
        let plan = plan_render(&[2, 1, 0, 3], renderable);
        assert_eq!(plan.render, vec![2, 0]);
        assert_eq!(plan.skipped, 2);
        assert_eq!(skipped_warning(&plan), 2);
        // one picked and empty: "Pattern is empty, nothing to render."
        let plan = plan_render(&[1], renderable);
        assert!(plan.render.is_empty());
        assert_eq!(skipped_warning(&plan), 1);
        // all full: no warning
        let plan = plan_render(&[0, 2], renderable);
        assert_eq!(skipped_warning(&plan), 0);
    }
}
