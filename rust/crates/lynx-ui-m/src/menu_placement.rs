//! Port of `src/core/MenuPlacement.h`: where a popup submenu goes and which display a menu chain lives on, without
//! JUCE.
//!
//! Tests from `tests/Polish167pTests.inc`, `tests/Menus168zTests.inc` and `tests/DanceFix190cjTests.inc`.

use crate::window_fit::Box;

/// Where a submenu goes: `parent` is the parent menu window, `item` the item that opened it (screen coordinates),
/// `w` x `h` the submenu's size, `border` the menu windows' border, `screen` the usable screen area.
///
/// The submenu sits beside the parent's outer edge, its first item level with the item that opened it, growing
/// downwards; it moves up only as much as the screen needs, and goes to the left (of the parent, or of the item's
/// column when that is not the first one) when the right has no room.
pub fn place_submenu(parent: Box, item: Box, w: i32, h: i32, border: i32, screen: Box) -> Box {
    let right = screen.x + screen.w;
    let bottom = screen.y + screen.h;
    let x = if parent.x + parent.w + w <= right {
        parent.x + parent.w // beside the outer edge (the usual case)
    } else {
        let left = if item.x - parent.x > border + item.w / 2 { item.x } else { parent.x };
        if left - w >= screen.x {
            left - w // beside the left edge of the parent, or of the item's own column
        } else {
            (right - w).max(screen.x) // no room on either side: as far right as it fits
        }
    };
    let mut y = item.y - border; // first item level with the item
    if y + h > bottom {
        y = bottom - h; // up only as much as the screen needs
    }
    y = y.max(screen.y);
    Box::new(x, y, w, h)
}

/// Which display a menu chain lives on: the display of the ROOT menu, so every submenu stays on the monitor of the
/// window it came from. The display that contains the root menu's centre; several (overlapping rectangles): the one
/// that holds most of the root menu, then the first; none: the one that holds most of it; none at all: the nearest.
/// Empty rectangles are skipped. -1 when there is no display.
pub fn display_for(displays: &[Box], root: Box) -> i32 {
    let cx = root.x as i64 + root.w as i64 / 2;
    let cy = root.y as i64 + root.h as i64 / 2;
    let overlap = |d: &Box| -> i64 {
        let w = (root.x as i64 + root.w as i64).min(d.x as i64 + d.w as i64) - (root.x as i64).max(d.x as i64);
        let h = (root.y as i64 + root.h as i64).min(d.y as i64 + d.h as i64) - (root.y as i64).max(d.y as i64);
        if w > 0 && h > 0 { w * h } else { 0 }
    };
    let distance = |d: &Box| -> i64 {
        let dx = (d.x as i64 - cx).max(0).max(cx - (d.x as i64 + d.w as i64 - 1));
        let dy = (d.y as i64 - cy).max(0).max(cy - (d.y as i64 + d.h as i64 - 1));
        dx * dx + dy * dy
    };
    // rank: contains the centre, then most overlap, then nearest (ties: the first)
    let better = |a: &Box, b: &Box| -> bool {
        let (ca, cb) = (distance(a) == 0, distance(b) == 0);
        if ca != cb {
            return ca;
        }
        if overlap(a) != overlap(b) {
            return overlap(a) > overlap(b);
        }
        distance(a) < distance(b)
    };
    let mut best: i32 = -1;
    for (i, d) in displays.iter().enumerate() {
        if d.w > 0 && d.h > 0 && (best < 0 || better(d, &displays[best as usize])) {
            best = i as i32;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polish167p_submenu_beside_outer_edge() {
        let screen = Box::new(0, 0, 1920, 1040);
        // a two-column menu at x 195..525; "Insert" in the first column at y 398
        let parent = Box::new(195, 170, 330, 470);
        let insert = Box::new(200, 398, 315, 21);
        // beside the OUTER edge, first item level with "Insert" (border 4), downwards
        assert_eq!(place_submenu(parent, insert, 165, 375, 4, screen), Box::new(525, 394, 165, 375));
        // near the bottom: up only as much as needed
        assert_eq!(
            place_submenu(parent, Box::new(200, 900, 315, 21), 165, 375, 4, screen),
            Box::new(525, 665, 165, 375)
        );
        // no room on the right: beside the left edge
        assert_eq!(
            place_submenu(Box::new(1600, 100, 300, 400), Box::new(1605, 200, 290, 21), 200, 300, 4, screen),
            Box::new(1400, 196, 200, 300)
        );
        // taller than the screen: from its top
        assert_eq!(place_submenu(parent, insert, 165, 1200, 4, screen).y, 0);
        // a second monitor on the left (negative x)
        assert_eq!(
            place_submenu(
                Box::new(-1500, 300, 300, 400),
                Box::new(-1495, 350, 290, 21),
                200,
                300,
                4,
                Box::new(-1920, 0, 1920, 1040)
            ),
            Box::new(-1200, 346, 200, 300)
        );
    }

    #[test]
    fn menus168z_submenu_display_is_the_root_menus() {
        // the reporter's monitors: 2560 x 1440 primary, a 1920 x 1080 on its right, a 1920 x 1080 below it
        let displays = [
            Box::new(0, 0, 2560, 1440),
            Box::new(2560, 60, 1920, 1080),
            Box::new(310, 1440, 1920, 1080),
        ];
        // the Channel Rack's two-column menu on the primary
        let root = Box::new(300, 380, 800, 640);
        assert_eq!(display_for(&displays, root), 0);
        let primary = displays[0];
        // the MIDI CC #0..#31 submenu: tall, near the primary's right edge, reaching below the primary
        let cc_list = Box::new(1700, 10, 380, 1520);
        // CC #22's submenu (650 x 320): beside the CC list's LEFT edge, inside the primary
        let sub = place_submenu(cc_list, Box::new(1705, 1250, 370, 23), 650, 320, 4, primary);
        assert_eq!(sub, Box::new(1050, 1120, 650, 320));
        // any item of the CC list, any submenu size that fits: always inside the root menu's display
        for item_y in (10..1500).step_by(23) {
            for (w, h) in [(650, 320), (200, 900), (1200, 200)] {
                let s = place_submenu(cc_list, Box::new(1705, item_y, 370, 23), w, h, 4, primary);
                assert!(s.x >= primary.x && s.x + s.w <= primary.x + primary.w);
                assert!(s.y >= primary.y && s.y + s.h <= primary.y + primary.h);
            }
        }

        // a menu opened from a window on the right monitor stays there
        assert_eq!(display_for(&displays, Box::new(3000, 300, 500, 400)), 1);
        let right = displays[1];
        let s = place_submenu(Box::new(4100, 300, 350, 600), Box::new(4105, 500, 340, 21), 400, 300, 4, right);
        assert!(s.x >= right.x && s.x + s.w <= right.x + right.w && s.y >= right.y && s.y + s.h <= right.y + right.h);
        assert_eq!(s.x, 4100 - 400);
        // ... and from the one below
        assert_eq!(display_for(&displays, Box::new(400, 1500, 600, 500)), 2);
        // a root menu across two monitors: the one with its centre
        assert_eq!(display_for(&displays, Box::new(2300, 400, 600, 300)), 1);

        // a confused display list (overlapping rectangles): most of the root menu, then the first
        let overlapping = [Box::new(0, 0, 1920, 1080), Box::new(0, 0, 2560, 1440)];
        assert_eq!(display_for(&overlapping, Box::new(1000, 600, 1200, 600)), 1);
        assert_eq!(display_for(&overlapping, Box::new(100, 100, 400, 300)), 0);
        assert_eq!(
            display_for(&[Box::new(0, 0, 2560, 1440), Box::new(0, 0, 1920, 1080)], Box::new(100, 100, 400, 300)),
            0
        );
        // a root menu outside every display: the nearest; no display at all: none
        assert_eq!(display_for(&displays, Box::new(5000, 200, 100, 100)), 1);
        assert_eq!(display_for(&[], root), -1);
        assert_eq!(display_for(&[Box::new(0, 0, 0, 0)], root), -1);
        // negative coordinates (a monitor on the left of the primary)
        assert_eq!(
            display_for(&[Box::new(0, 0, 1920, 1080), Box::new(-1920, 0, 1920, 1080)], Box::new(-900, 300, 300, 400)),
            1
        );
    }

    /// Derived from `tests/Menus168zTests.inc` (`menus168z2_reporter_layout_with_scales`): the real layouts at every
    /// UI zoom stay on their monitor, and a phantom 0,0 copy of a monitor touching no other does not pull a menu onto
    /// the primary.
    #[test]
    fn menus168z2_reporter_layout_with_scales() {
        // `k`: JUCE's logical coordinates = X pixels / k (k = JUCE's scale: the monitor scale it reads, times the UI zoom)
        let scaled = |d: &[Box], k: f64| -> Vec<Box> {
            d.iter()
                .map(|b| {
                    Box::new(
                        (b.x as f64 / k) as i32,
                        (b.y as f64 / k) as i32,
                        (b.w as f64 / k) as i32,
                        (b.h as f64 / k) as i32,
                    )
                })
                .collect()
        };
        let layouts: [&[Box]; 3] = [
            // "Apply scaling themselves" (Plasma's default): X pixels = logical x 1.15, the 100 % monitor drawn 2208 x 1242
            &[Box::new(0, 0, 2560, 1440), Box::new(2560, 0, 2208, 1242), Box::new(309, 1440, 1920, 1080)],
            // "Scaled by the system": X pixels = KDE's logical pixels
            &[Box::new(0, 0, 2226, 1252), Box::new(2226, 0, 1920, 1080), Box::new(269, 1252, 1670, 939)],
            // JUCE reading 1 for the 27" monitors and 2 for a dense laptop panel below (round(dpi / 96) per output)
            &[Box::new(0, 0, 2560, 1440), Box::new(2560, 0, 1920, 1080), Box::new(309, 1440, 960, 540)],
        ];
        for zoom in [1.0, 1.15, 1.25, 2.0] {
            // LYNX's UI zoom (JUCE's global scale)
            for physical in layouts {
                let displays = scaled(physical, zoom);
                for (m, &screen) in displays.iter().enumerate() {
                    // a window's two-column menu near the monitor's bottom right (Channel Rack of an undocked window)
                    let root_w = 800.min(screen.w / 2);
                    let root_h = 640.min(screen.h * 2 / 3);
                    let root = Box::new(
                        screen.x + screen.w - root_w - 10,
                        screen.y + screen.h - root_h - 10,
                        root_w,
                        root_h,
                    );
                    assert_eq!(display_for(&displays, root), m as i32);
                    // the chain: Automate MIDI controller > MIDI CC 0-31 > MIDI CC #nn, each one beside the previous
                    let mut parent = root;
                    for level in 0..3 {
                        let h = (if level == 1 { 32 * 23 } else { 9 * 23 }).min(screen.h);
                        let mut row = 0;
                        while row * 23 + 23 <= parent.h {
                            let item = Box::new(parent.x + 4, parent.y + 4 + row * 23, parent.w - 8, 23);
                            let s = place_submenu(parent, item, 380, h, 4, screen);
                            assert!(s.x >= screen.x && s.x + s.w <= screen.x + screen.w);
                            assert!(s.y >= screen.y && s.y + s.h <= screen.y + screen.h);
                            row += 7;
                        }
                        parent = place_submenu(
                            parent,
                            Box::new(parent.x + 4, parent.y + parent.h / 2, parent.w - 8, 23),
                            380,
                            h,
                            4,
                            screen,
                        );
                    }
                }
            }
        }
        // a phantom JUCE 8.0.4 made of a monitor touching no other: a root menu on the real right monitor is not pulled
        // onto the primary by a 0,0 copy
        let with_gap = [Box::new(0, 0, 2560, 1440), Box::new(2562, 0, 2208, 1242)];
        assert_eq!(display_for(&with_gap, Box::new(3000, 400, 600, 400)), 1);
    }

    #[test]
    fn dancefix190cj_submenu_next_to_its_item() {
        let screen = Box::new(0, 0, 1920, 1040);
        // the Mixer's insert menu: two columns of 520 at x 760..1808; "Disk recording" in the second column
        let parent = Box::new(760, 120, 1048, 700);
        let item = Box::new(1284, 610, 520, 21);
        let sub = place_submenu(parent, item, 560, 260, 4, screen);
        // it ends where its item's column begins
        assert_eq!(sub.x + sub.w, item.x);
        assert_eq!(sub, Box::new(724, 606, 560, 260));
        // an item of the first column: beside the parent's left edge
        assert_eq!(
            place_submenu(parent, Box::new(764, 610, 516, 21), 560, 260, 4, screen),
            Box::new(200, 606, 560, 260)
        );
        // room on the right: beside the outer edge whatever the column
        assert_eq!(place_submenu(parent, item, 100, 260, 4, screen).x, 1808);
        assert_eq!(place_submenu(parent, Box::new(764, 610, 516, 21), 100, 260, 4, screen).x, 1808);
        // no room at the item's left either: as far right as it fits, on the screen
        let wide = place_submenu(parent, item, 1500, 260, 4, screen);
        assert_eq!(wide.x, 420);
        assert!(wide.x + wide.w <= 1920);
        // every case stays on the screen
        for w in (100..=1900).step_by(150) {
            for x in [764, 1284] {
                let s = place_submenu(parent, Box::new(x, 610, 516, 21), w, 260, 4, screen);
                assert!(s.x >= 0 && s.x + s.w <= 1920);
            }
        }
    }

    /// `placeSubmenu` keeps its size and stays on the screen whenever it fits; the item's column is chosen
    /// only past the exact half-item threshold, and room on the right always wins.
    #[test]
    fn submenu_edges_and_laws() {
        let screen = Box::new(0, 0, 1920, 1040);
        let (right, bottom) = (screen.x + screen.w, screen.y + screen.h);
        for parent_x in [0, 300, 600, 800] {
            for dx in [0, 100, 520, 700] {
                for w in [100, 560, 1500, 2000] {
                    for h in [100, 260, 1200] {
                        for item_y in [-200, 0, 500, 1000] {
                            let parent = Box::new(parent_x, -200, 1048, 900);
                            let item = Box::new(parent_x + dx, item_y, 315, 21);
                            let s = place_submenu(parent, item, w, h, 4, screen);
                            assert_eq!((s.w, s.h), (w, h));
                            assert!(s.y >= screen.y);
                            if h <= screen.h {
                                assert!(s.y + s.h <= bottom);
                            } else {
                                assert_eq!(s.y, screen.y);
                            }
                            if w <= screen.w {
                                assert!(s.x >= screen.x && s.x + s.w <= right, "{parent_x} {dx} {w}");
                            } else {
                                assert_eq!(s.x, screen.x);
                            }
                            if parent.x + parent.w + w <= right {
                                assert_eq!(s.x, parent.x + parent.w);
                            }
                        }
                    }
                }
            }
        }
        // exactly the half-item threshold belongs to the parent's edge; one pixel past it to the item's column
        let parent = Box::new(1000, 0, 400, 600);
        let half = 4 + 315 / 2;
        assert_eq!(place_submenu(parent, Box::new(1000 + half, 100, 315, 21), 600, 260, 4, screen).x, 400);
        assert_eq!(place_submenu(parent, Box::new(1000 + half + 1, 100, 315, 21), 600, 260, 4, screen).x, 562);
        // room on the right: the outer edge, whichever column the item is in
        let roomy = Box::new(1000, 0, 200, 600);
        assert_eq!(place_submenu(roomy, Box::new(1190, 100, 315, 21), 600, 260, 4, screen).x, 1200);
    }

    /// `displayFor`'s ranking: a display holding the centre first, then most overlap, then nearest; empty
    /// rectangles skipped, ties to the first.
    #[test]
    fn display_ranking_edges() {
        let root = Box::new(0, 0, 200, 200); // centre (100, 100)
        // a tiny display holding the centre beats a much larger overlap that misses it
        let small = Box::new(90, 90, 20, 20);
        let big = Box::new(0, 0, 200, 100);
        assert_eq!(display_for(&[big, small], root), 1);
        // two holding it: the larger overlap
        assert_eq!(display_for(&[Box::new(90, 90, 200, 200), Box::new(0, 0, 200, 200)], root), 1);
        // none holding it: the larger overlap
        let far = Box::new(500, 500, 200, 200);
        assert_eq!(display_for(&[Box::new(450, 450, 30, 30), Box::new(400, 400, 150, 150)], far), 1);
        // no overlap at all: the nearest; a tie is the first
        assert_eq!(display_for(&[Box::new(-1000, 0, 100, 100), Box::new(300, 0, 100, 100)], root), 1);
        assert_eq!(display_for(&[Box::new(300, 0, 100, 100), Box::new(300, 0, 100, 100)], root), 0);
        // an empty rectangle is skipped even when it sits on the centre
        assert_eq!(display_for(&[Box::new(0, 0, 0, 0), Box::new(300, 0, 100, 100)], root), 1);
        // no displays, or only empty ones: none
        assert_eq!(display_for(&[], root), -1);
        assert_eq!(display_for(&[Box::new(0, 0, 0, 100), Box::new(0, 0, 100, -1)], root), -1);
    }
}
