//! Port of `core/DockStack.h`: the stacking rules of the windows docked in LYNX's main window, kept apart from the
//! native window code so they can be tested anywhere.

/// A rectangle in physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// The docked window a mouse click belongs to. `ancestry` is the clicked native window and its parents, innermost
/// first; `is_docked` tells which of them is a docked window that comes in front when clicked. -1: none.
pub fn clicked_window<W, F: Fn(&W) -> bool>(ancestry: &[W], is_docked: F) -> i32 {
    for (i, w) in ancestry.iter().enumerate() {
        if is_docked(w) {
            return i as i32;
        }
    }
    -1
}

/// Whether a click inside a docked window needs the system's notice to the parent (a view made by another thread or
/// process, which the UI thread's message hook never sees). A window of the UI thread itself is left to the hook.
pub fn click_needs_parent_notice(clicked_thread: u64, ui_thread: u64) -> bool {
    clicked_thread != 0 && clicked_thread != ui_thread
}

/// Whether `target` has to be raised: a sibling above it counts unless `stays_above` says it is one that is always in
/// front. `bottom_up`: the siblings from the bottom of the stacking order up. A window not among them is not raised.
pub fn needs_raise<W: PartialEq, S: Fn(&W) -> bool>(bottom_up: &[W], target: &W, stays_above: S) -> bool {
    let mut found = false;
    for w in bottom_up {
        if !found {
            found = w == target;
            continue;
        }
        if !stays_above(w) {
            return true;
        }
    }
    false
}

/// Whether the desktop list already has `wanted` after `main`: `index_of` gives a window's place in the list (-1 when
/// it is not there).
pub fn list_matches<W, I: Fn(&W) -> i32>(main: &W, wanted: &[W], index_of: I) -> bool {
    let mut last = index_of(main);
    for w in wanted {
        let at = index_of(w);
        if at <= last {
            return false;
        }
        last = at;
    }
    true
}

/// The open / close fade of a floating panel: a panel that is a child window of the main window fades only where the
/// window alpha does not flash (elsewhere round 190i's fade stays); Animations off: never.
pub fn panel_fades(animations_on: bool, panel_is_child_window: bool, windows_alpha_flashes: bool) -> bool {
    animations_on && !(panel_is_child_window && windows_alpha_flashes)
}

/// A docked window's place in its parent's physical pixels: the position and the size rounded each on its own, as JUCE
/// does for its own windows, so a window that only moves keeps its size at any scale.
pub fn physical_place(x: i32, y: i32, w: i32, h: i32, scale: f64) -> PhysicalRect {
    let r = |v: f64| v.round() as i32;
    PhysicalRect {
        x: r(x as f64 * scale),
        y: r(y as f64 * scale),
        w: r(w as f64 * scale),
        h: r(h as f64 * scale),
    }
}

/// A docked window whose size in pixels is within a pixel of its exact size keeps it when it is placed again.
pub fn keeps_size(native_w: i32, native_h: i32, w: i32, h: i32, scale: f64) -> bool {
    ((native_w as f64) - w as f64 * scale).abs() < 1.0
        && ((native_h as f64) - h as f64 * scale).abs() < 1.0
}

/// The editors above each window of `bottom_up` (their indices, nearest first). An anchor gets none.
///
/// `anchor_of(w)` is the in-main-window editor that `w` is the anchor of (-1: an ordinary native window); `shown(e)`:
/// that editor is visible.
pub fn editors_above<W, A: Fn(&W) -> i32, S: Fn(i32) -> bool>(
    bottom_up: &[W],
    anchor_of: A,
    shown: S,
) -> Vec<Vec<i32>> {
    let mut out = vec![Vec::new(); bottom_up.len()];
    let mut above: Vec<i32> = Vec::new(); // (top-down while walking down)
    for k in (0..bottom_up.len()).rev() {
        let editor = anchor_of(&bottom_up[k]);
        if editor >= 0 {
            if shown(editor) {
                above.insert(0, editor); // (nearest first)
            }
            continue;
        }
        out[k] = above.clone();
    }
    out
}

/// An editor's rectangle in physical pixels, each edge rounded to the nearest pixel boundary, as the main window's
/// aliased clip of that component is.
pub fn editor_rect(x: f64, y: f64, w: f64, h: f64, scale: f64) -> PhysicalRect {
    let r = |v: f64| v.round() as i32;
    let left = r(x * scale);
    let top = r(y * scale);
    PhysicalRect { x: left, y: top, w: r((x + w) * scale) - left, h: r((y + h) * scale) - top }
}

/// The editors' rectangles that meet `window`, in its own coordinates (its top-left at 0, 0), clipped to it.
pub fn holes_in(window: &PhysicalRect, editors: &[PhysicalRect]) -> Vec<PhysicalRect> {
    let mut out = Vec::new();
    for e in editors {
        let l = e.x.max(window.x);
        let t = e.y.max(window.y);
        let rr = (e.x + e.w).min(window.x + window.w);
        let b = (e.y + e.h).min(window.y + window.h);
        if rr > l && b > t {
            out.push(PhysicalRect { x: l - window.x, y: t - window.y, w: rr - l, h: b - t });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn set(items: &[&str]) -> HashSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    /// Derived from `tests/Win190evTests.inc`.
    #[test]
    fn a_click_finds_the_docked_window() {
        let docked = set(&["frame", "editor"]);
        let is_docked = |w: &String| docked.contains(w);
        let ancestry = ["knob".to_string(), "view".to_string(), "frame".to_string(), "main".to_string()];
        assert_eq!(clicked_window(&ancestry, is_docked), 2);
        let ancestry = ["editor".to_string(), "main".to_string()];
        assert_eq!(clicked_window(&ancestry, is_docked), 0);
        let ancestry = ["rack".to_string(), "main".to_string()];
        assert_eq!(clicked_window(&ancestry, is_docked), -1);
        let empty: [String; 0] = [];
        assert_eq!(clicked_window(&empty, is_docked), -1);
    }

    /// Derived from `tests/Win190evTests.inc`.
    #[test]
    fn a_clicked_window_rises_above_panels_but_not_overlays() {
        let stack: Vec<String> = ["playlist", "rack", "settings", "mixer", "dancer", "wizard"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let in_front = set(&["dancer", "wizard"]);
        let stays_above = |w: &String| in_front.contains(w);
        let w = |s: &str| s.to_string();
        assert!(needs_raise(&stack, &w("settings"), stays_above));
        assert!(needs_raise(&stack, &w("rack"), stays_above));
        assert!(!needs_raise(&stack, &w("mixer"), stays_above));
        assert!(!needs_raise(&stack, &w("wizard"), stays_above));
        assert!(!needs_raise(&stack, &w("gone"), stays_above));
        // a hidden sibling above covers nothing
        let hidden_too = set(&["dancer", "wizard", "mixer"]);
        assert!(!needs_raise(&stack, &w("settings"), |x: &String| hidden_too.contains(x)));
    }

    /// Derived from `tests/Win190evTests.inc`.
    #[test]
    fn the_desktop_list_is_reordered_only_when_it_differs() {
        let screen: Vec<String> = ["playlist", "rack", "plugin", "dialog"].iter().map(|s| s.to_string()).collect();
        let check = |names: &[&str]| {
            let list: Vec<String> = names.iter().map(|s| s.to_string()).collect();
            let index_of = |w: &String| list.iter().position(|x| x == w).map(|i| i as i32).unwrap_or(-1);
            list_matches(&"main".to_string(), &screen, index_of)
        };
        assert!(check(&["main", "playlist", "rack", "plugin", "dialog"]));
        // the main window came to the front of JUCE's list (a click in it): the list must be put back
        assert!(!check(&["playlist", "rack", "plugin", "dialog", "main"]));
        // two children swapped in the list against the screen
        assert!(!check(&["main", "rack", "playlist", "plugin", "dialog"]));
        // a window missing from the list
        assert!(!check(&["main", "playlist", "plugin", "dialog"]));
    }

    /// Derived from `tests/Win190evTests.inc`.
    #[test]
    fn docked_panels_do_not_fade_where_the_window_alpha_flashes() {
        assert!(!panel_fades(true, true, true));
        assert!(panel_fades(true, false, true));
        assert!(panel_fades(true, true, false));
        assert!(!panel_fades(false, true, false));
        assert!(!panel_fades(false, false, true));
    }

    /// Derived from `tests/U190heTests.inc`.
    #[test]
    fn a_click_of_another_thread_needs_the_parent_notice() {
        assert!(click_needs_parent_notice(4242, 17));
        assert!(!click_needs_parent_notice(17, 17));
        assert!(!click_needs_parent_notice(0, 17));
    }

    /// Derived from `tests/U190hxTests.inc`.
    #[test]
    fn a_place_rounds_position_and_size_on_their_own() {
        for scale in [1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 0.8, 0.9, 1.875] {
            for width in [97, 100, 101, 333, 640] {
                let first = physical_place(0, 0, width, 211, scale);
                for x in -40..=400 {
                    let r = physical_place(x, x / 3, width, 211, scale);
                    assert_eq!((r.w, r.h), (first.w, first.h));
                    assert!((r.x as f64 - x as f64 * scale).abs() <= 0.5 + 1e-9);
                    assert!((r.y as f64 - (x / 3) as f64 * scale).abs() <= 0.5 + 1e-9);
                }
            }
        }
        // the reporter's case: 150 % interface, a 101-unit window at x = 0 and x = 1
        assert_eq!(physical_place(0, 0, 101, 50, 1.5).w, physical_place(1, 0, 101, 50, 1.5).w);
        // at 100 % nothing changes
        let exact = physical_place(13, 27, 400, 300, 1.0);
        assert_eq!((exact.x, exact.y, exact.w, exact.h), (13, 27, 400, 300));
    }

    /// Derived from `tests/U190klTests.inc`.
    #[test]
    fn a_size_within_a_pixel_is_kept() {
        // Gross Beat at 150 %: 1047 units = 1570.5 px; made at 1570 px, placed at 1571: kept
        assert!(keeps_size(1570, 1137, 1047, 758, 1.5));
        assert!(keeps_size(1571, 1137, 1047, 758, 1.5));
        // a real resize is not kept; nor one pixel at 100 %
        assert!(!keeps_size(1570, 1137, 1048, 758, 1.5));
        assert!(!keeps_size(1570, 1137, 1046, 758, 1.5));
        assert!(!keeps_size(400, 300, 401, 300, 1.0));
        assert!(keeps_size(400, 300, 400, 300, 1.0));
        for scale in [1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 0.8, 0.9, 1.875] {
            for w in (50..1300).step_by(7) {
                let p = physical_place(0, 0, w, 211, scale);
                assert!(keeps_size(p.w, p.h, w, 211, scale));
                // a one-unit change is never kept from 150 % (a unit is 1.5 px or more there)
                assert!(!keeps_size(p.w, p.h, w + 1, 211, scale) || scale < 1.5);
            }
        }
        // a window resized unit by unit never lags its exact size by a pixel or more
        for scale in [0.8, 0.9, 1.1, 1.25, 1.5, 1.75] {
            let mut native = physical_place(0, 0, 300, 200, scale).w;
            for w in 300..700 {
                if !keeps_size(native, (200.0 * scale).round() as i32, w, 200, scale) {
                    native = physical_place(0, 0, w, 200, scale).w;
                }
                assert!((native as f64 - w as f64 * scale).abs() < 1.0);
            }
        }
    }

    /// Derived from `tests/D190jyTests.inc`.
    #[test]
    fn editors_above_each_window() {
        // bottom up: Playlist (P), anchor of editor 0 (A0), Channel rack (R), anchor of editor 1 (A1), plugin window (W)
        let windows = vec![b'P' as i32, b'A' as i32 * 100, b'R' as i32, b'A' as i32 * 100 + 1, b'W' as i32];
        let anchor_of = |w: &i32| if *w >= b'A' as i32 * 100 { *w - b'A' as i32 * 100 } else { -1 };
        let both = editors_above(&windows, anchor_of, |_| true);
        assert_eq!(both.len(), windows.len());
        assert_eq!(both[0], vec![0, 1]); // the Playlist is below both editors (nearest first)
        assert!(both[1].is_empty()); // (an anchor gets nothing)
        assert_eq!(both[2], vec![1]); // the rack was raised above editor 0: it covers it
        assert!(both[3].is_empty());
        assert!(both[4].is_empty()); // the plugin window in front of everything
        // a hidden editor makes no holes
        let hidden = editors_above(&windows, anchor_of, |e| e != 1);
        assert_eq!(hidden[0], vec![0]);
        assert!(hidden[2].is_empty());
        // no editors at all: nothing anywhere
        let plain = vec![b'P' as i32, b'R' as i32];
        for h in editors_above(&plain, anchor_of, |_| true) {
            assert!(h.is_empty());
        }
    }

    /// Derived from `tests/D190jyTests.inc`.
    #[test]
    fn holes_are_the_editor_rects_clipped_to_each_window() {
        let panel = PhysicalRect { x: 100, y: 50, w: 400, h: 300 };
        let editors = [
            PhysicalRect { x: 150, y: 80, w: 100, h: 60 },
            PhysicalRect { x: 450, y: 300, w: 200, h: 200 },
            PhysicalRect { x: 600, y: 10, w: 50, h: 50 },
        ];
        let holes = holes_in(&panel, &editors);
        assert_eq!(holes.len(), 2);
        assert_eq!(holes[0], PhysicalRect { x: 50, y: 30, w: 100, h: 60 }); // (the window's own coordinates)
        assert_eq!(holes[1], PhysicalRect { x: 350, y: 250, w: 50, h: 50 });
        // touching edges only: no hole
        let touching = [PhysicalRect { x: 500, y: 50, w: 10, h: 10 }, PhysicalRect { x: 100, y: 350, w: 10, h: 10 }];
        assert!(holes_in(&panel, &touching).is_empty());
    }

    /// Derived from `tests/D190jyTests.inc`.
    #[test]
    fn an_editor_rect_is_rounded_edge_by_edge() {
        // 100 %: exact
        assert_eq!(editor_rect(13.0, 27.0, 400.0, 300.0, 1.0), PhysicalRect { x: 13, y: 27, w: 400, h: 300 });
        // 150 %: each edge to the nearest pixel (101 units from x = 1: 1.5 -> 2, 153 -> 153: 151 px)
        let r = editor_rect(1.0, 0.0, 101.0, 50.0, 1.5);
        assert_eq!((r.x, r.w, r.y, r.h), (2, 151, 0, 75));
        // the edges never leave a gap or an overlap between two editors side by side
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for x in 0..40 {
                let a = editor_rect(x as f64, 0.0, 37.0, 10.0, scale);
                let b = editor_rect(x as f64 + 37.0, 0.0, 20.0, 10.0, scale);
                assert_eq!(a.x + a.w, b.x);
            }
        }
    }

    /// The stacking helpers' edges: the innermost docked window wins, a target not in the list is never
    /// raised, and an empty wanted list matches even when the main window is missing.
    #[test]
    fn stacking_helper_edges() {
        let docked = set(&["editor", "frame"]);
        let is_docked = |w: &String| docked.contains(w);
        let ancestry = ["editor".to_string(), "frame".to_string(), "main".to_string()];
        assert_eq!(clicked_window(&ancestry, is_docked), 0);
        assert_eq!(clicked_window(&ancestry, |_: &String| false), -1);

        let v = |s: &str| s.to_string();
        let stack = vec![v("a"), v("b"), v("c")];
        assert!(!needs_raise(&[], &v("a"), |_| false));
        assert!(!needs_raise(&[v("a")], &v("a"), |_| false));
        assert!(!needs_raise(&stack, &v("c"), |_| false)); // nothing above it
        assert!(needs_raise(&stack, &v("a"), |_| false));
        assert!(!needs_raise(&stack, &v("a"), |_| true)); // everything above stays in front
        assert!(!needs_raise(&stack, &v("gone"), |_| false));
        assert!(needs_raise(&stack, &v("a"), |w| w != "b")); // c stays, b does not

        let list = vec![v("main"), v("a"), v("b")];
        let index_of = |w: &String| list.iter().position(|x| x == w).map(|i| i as i32).unwrap_or(-1);
        assert!(list_matches(&v("main"), &[], index_of));
        assert!(list_matches(&v("gone"), &[], index_of)); // nothing wanted: nothing to reorder
        assert!(list_matches(&v("main"), &[v("a"), v("b")], index_of));
        assert!(!list_matches(&v("main"), &[v("b"), v("a")], index_of));
        assert!(!list_matches(&v("main"), &[v("a"), v("a")], index_of));
        assert!(!list_matches(&v("main"), &[v("a"), v("gone")], index_of));
    }

    /// Editors are listed nearest first, hidden anchors leave no entry, and holes clip with negative
    /// coordinates too; an editor's rectangle rounds both edges.
    #[test]
    fn editor_geometry_edges() {
        // bottom up: anchor of hidden 0, plain, anchor of shown 1, anchor of hidden 2, plain, anchor of shown 3
        let windows = [0, -1, 1, 2, -1, 3];
        let anchor_of = |w: &i32| *w;
        let shown = |e: i32| e == 1 || e == 3;
        let above = editors_above(&windows, anchor_of, shown);
        assert!(above[0].is_empty());
        assert_eq!(above[1], vec![1, 3]);
        assert!(above[2].is_empty() && above[3].is_empty());
        assert_eq!(above[4], vec![3]);
        assert!(above[5].is_empty());
        assert!(editors_above(&[], anchor_of, shown).is_empty());

        let window = PhysicalRect { x: -100, y: -50, w: 100, h: 50 };
        let editors = [
            PhysicalRect { x: -120, y: -60, w: 40, h: 30 },
            PhysicalRect { x: 0, y: -50, w: 10, h: 10 }, // touches the right edge only
            PhysicalRect { x: -50, y: -50, w: 0, h: 10 }, // empty
            PhysicalRect { x: -150, y: -100, w: 200, h: 200 }, // covers it all
        ];
        assert_eq!(
            holes_in(&window, &editors),
            [
                PhysicalRect { x: 0, y: 0, w: 20, h: 20 },
                PhysicalRect { x: 0, y: 0, w: 100, h: 50 },
            ]
        );
        assert_eq!(editor_rect(-1.0, -2.0, 10.0, 20.0, 1.5), PhysicalRect { x: -2, y: -3, w: 16, h: 30 });
        assert_eq!(editor_rect(5.0, 5.0, 10.0, 10.0, 0.0), PhysicalRect { x: 0, y: 0, w: 0, h: 0 });
    }

    /// Rounding is `lround`'s (halves away from zero), and a size exactly one pixel off is not kept.
    #[test]
    fn place_rounding_boundaries() {
        assert_eq!(physical_place(-1, -1, 1, 1, 1.5), PhysicalRect { x: -2, y: -2, w: 2, h: 2 });
        assert_eq!(physical_place(1, 1, 1, 1, 0.5), PhysicalRect { x: 1, y: 1, w: 1, h: 1 });
        assert_eq!(physical_place(1, 1, 1, 1, 0.0), PhysicalRect { x: 0, y: 0, w: 0, h: 0 });
        assert!(keeps_size(100, 100, 100, 100, 1.0));
        assert!(!keeps_size(101, 100, 100, 100, 1.0)); // exactly 1.0 is not within a pixel
        assert!(keeps_size(3, 3, 2, 2, 1.5));
        assert!(!keeps_size(4, 3, 2, 2, 1.5));
    }
}
