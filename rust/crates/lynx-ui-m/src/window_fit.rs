//! Port of `src/core/WindowFit.h`: keeping a window reachable on its screen, without JUCE.
//!
//! Tests from `tests/Ui163Tests.inc`, `tests/Misc164Tests.inc` and `tests/QaFix190bjTests.inc`.

/// An integer rectangle (JUCE's `Rectangle<int>`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Box {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Box {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
}

/// Where a window whose outer rectangle (frame included) is `outer` goes inside the usable screen `area`: moved as
/// little as possible so it fits; when it is wider than the screen its right end (the close button) stays on the
/// screen; its title bar is never above the screen. The size is kept.
pub fn place(outer: Box, area: Box) -> Box {
    let (mut x, mut y) = (outer.x, outer.y);
    if x + outer.w > area.x + area.w {
        x = area.x + area.w - outer.w;
    }
    if x < area.x && outer.w <= area.w {
        x = area.x;
    }
    if y + outer.h > area.y + area.h {
        y = area.y + area.h - outer.h;
    }
    y = y.max(area.y);
    Box { x, y, ..outer }
}

/// The size of a fixed-size window's content when it must fit the usable screen, the scroll bar taking `scroll_bar`
/// px beside it. A content that fits keeps its size (`scrolls` false).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollFit {
    pub w: i32,
    pub h: i32,
    pub scrolls_v: bool,
    pub scrolls_h: bool,
}

impl ScrollFit {
    pub fn scrolls(&self) -> bool {
        self.scrolls_v || self.scrolls_h
    }
}

pub fn scroll_fit(
    content_w: i32,
    content_h: i32,
    area_w: i32,
    area_h: i32,
    frame_w: i32,
    frame_h: i32,
    scroll_bar: i32,
) -> ScrollFit {
    let max_w = (area_w - frame_w).max(100);
    let max_h = (area_h - frame_h).max(100);
    let mut fit = ScrollFit {
        scrolls_v: content_h > max_h,
        ..Default::default()
    };
    // a vertical scroll bar needs room beside the content; without the room, the content scrolls sideways too
    let want_w = content_w + if fit.scrolls_v { scroll_bar } else { 0 };
    fit.scrolls_h = want_w > max_w;
    fit.w = want_w.min(max_w);
    fit.h = (content_h + if fit.scrolls_h { scroll_bar } else { 0 }).min(max_h);
    if fit.scrolls_h && !fit.scrolls_v && content_h + scroll_bar > max_h {
        fit.scrolls_v = true;
    }
    fit
}

/// A window's frame (the title bar and borders around the content).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Which edge is being dragged (the edge moves, the opposite one stays).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drag {
    pub top: bool,
    pub left: bool,
    pub bottom: bool,
    pub right: bool,
}

/// A resizable window whose CONTENT keeps a fixed aspect ratio: `proposed` is the window's outer box, the result is
/// the outer box whose content is the `base_w` x `base_h` editor scaled by a factor in `[min_scale, max_scale]`.
/// A drag on the top or bottom edge alone sizes by the height, any other by the width.
pub fn aspect_content(
    proposed: Box,
    frame: Frame,
    base_w: i32,
    base_h: i32,
    min_scale: f64,
    max_scale: f64,
    drag: Drag,
) -> Box {
    let base_w = base_w.max(1);
    let base_h = base_h.max(1);
    let content_w = proposed.w - frame.left - frame.right;
    let content_h = proposed.h - frame.top - frame.bottom;
    let by_height = (drag.top || drag.bottom) && !(drag.left || drag.right);
    let scale = if by_height {
        content_h as f64 / base_h as f64
    } else {
        content_w as f64 / base_w as f64
    }
    .clamp(min_scale, max_scale);
    let w = (base_w as f64 * scale + 0.5) as i32;
    let h = (base_h as f64 * scale + 0.5) as i32;
    let mut out = Box::new(
        proposed.x,
        proposed.y,
        w + frame.left + frame.right,
        h + frame.top + frame.bottom,
    );
    if drag.left {
        out.x = proposed.x + proposed.w - out.w;
    }
    if drag.top {
        out.y = proposed.y + proposed.h - out.h;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui163_window_fit() {
        let screen = Box::new(0, 0, 1280, 700);
        // inside: unchanged
        assert_eq!(place(Box::new(100, 100, 600, 400), screen), Box::new(100, 100, 600, 400));
        // taller than the screen, centred (title bar above the top): the title bar comes back on the screen
        assert_eq!(place(Box::new(100, -150, 600, 1000), screen), Box::new(100, 0, 600, 1000));
        // off the right edge: moved back left
        assert_eq!(place(Box::new(1000, 50, 600, 300), screen), Box::new(680, 50, 600, 300));
        // wider than the screen: the right end (close button) stays on it
        assert_eq!(place(Box::new(0, 0, 1600, 300), screen), Box::new(-320, 0, 1600, 300));
        // below the bottom: moved up; above the top: down
        assert_eq!(place(Box::new(10, 600, 300, 200), screen), Box::new(10, 500, 300, 200));
        assert_eq!(place(Box::new(10, -40, 300, 200), Box::new(0, 30, 1280, 670)), Box::new(10, 30, 300, 200));
        // a second monitor at negative x
        assert_eq!(place(Box::new(-2000, 10, 400, 300), Box::new(-1920, 0, 1920, 1040)), Box::new(-1920, 10, 400, 300));
    }

    #[test]
    fn misc164_fixed_window_scrolls_when_taller_than_the_screen() {
        // fits: kept as it is
        let f = scroll_fit(700, 540, 1280, 690, 16, 40, 12);
        assert!(!f.scrolls() && f.w == 700 && f.h == 540);
        // 150% zoom of a 1080p screen: a 760 px tall settings page scrolls, the bar beside it
        let f = scroll_fit(700, 760, 1280, 690, 16, 40, 12);
        assert!(f.scrolls_v && !f.scrolls_h && f.h == 650 && f.w == 712);
        // too wide as well: both ways, never larger than the screen
        let f = scroll_fit(1400, 900, 1280, 690, 16, 40, 12);
        assert!(f.scrolls_v && f.scrolls_h && f.w == 1264 && f.h == 650);
        // only too wide: the horizontal bar may push it over the height
        let f = scroll_fit(1400, 645, 1280, 690, 16, 40, 12);
        assert!(f.scrolls_h && f.scrolls_v && f.h == 650);
        let f = scroll_fit(1400, 300, 1280, 690, 16, 40, 12);
        assert!(f.scrolls_h && !f.scrolls_v && f.h == 312 && f.w == 1264);
    }

    #[test]
    fn qafix190bj_aspect_on_content() {
        let frame = Frame { left: 8, top: 31, right: 8, bottom: 8 };
        let content = |b: Box| Box::new(0, 0, b.w - frame.left - frame.right, b.h - frame.top - frame.bottom);

        // the default size: the window's content is the editor, 950 x 618
        let opened = aspect_content(Box::new(100, 100, 966, 657), frame, 950, 618, 0.7, 2.0, Drag::default());
        assert_eq!(opened, Box::new(100, 100, 966, 657));
        assert_eq!(content(opened), Box::new(0, 0, 950, 618));
        // moved (same size): unchanged
        assert_eq!(
            aspect_content(Box::new(400, 20, 966, 657), frame, 950, 618, 0.7, 2.0, Drag::default()),
            Box::new(400, 20, 966, 657)
        );
        // the top edge dragged down: sized by the height, the bottom edge stays
        let from_top = aspect_content(
            Box::new(100, 150, 966, 607),
            frame,
            950,
            618,
            0.7,
            2.0,
            Drag { top: true, ..Default::default() },
        );
        assert_eq!(content(from_top).h, 568);
        assert_eq!(content(from_top).w, 873);
        assert_eq!(from_top.y + from_top.h, 150 + 607);
        assert_eq!(from_top.x, 100);
        // the left edge dragged out: sized by the width, the right edge stays
        let from_left = aspect_content(
            Box::new(50, 100, 1016, 657),
            frame,
            950,
            618,
            0.7,
            2.0,
            Drag { left: true, ..Default::default() },
        );
        assert_eq!(content(from_left).w, 1000);
        assert_eq!(content(from_left).h, 651);
        assert_eq!(from_left.x + from_left.w, 50 + 1016);
        // the corner: sized by the width; every size keeps the ratio within a pixel
        let corner = aspect_content(
            Box::new(100, 100, 1300, 700),
            frame,
            950,
            618,
            0.7,
            2.0,
            Drag { bottom: true, right: true, ..Default::default() },
        );
        assert!((content(corner).h as f64 - 618.0 * content(corner).w as f64 / 950.0).abs() <= 1.0);
        // the limits: 70 % and 200 % of the editor
        assert_eq!(
            content(aspect_content(Box::new(0, 0, 200, 200), frame, 950, 618, 0.7, 2.0, Drag::default())),
            Box::new(0, 0, 665, 433)
        );
        assert_eq!(
            content(aspect_content(Box::new(0, 0, 3000, 2000), frame, 950, 618, 0.7, 2.0, Drag::default())),
            Box::new(0, 0, 1900, 1236)
        );
        // no frame (Linux without a known frame size, the snapshots): the content is the box
        assert_eq!(
            aspect_content(Box::new(0, 0, 950, 600), Frame::default(), 950, 618, 0.7, 2.0, Drag::default()),
            Box::new(0, 0, 950, 618)
        );
    }

    /// `place` keeps the size and always keeps the right end on the screen; a window no wider (taller) than
    /// the screen also stays inside it.
    #[test]
    fn place_edges_keep_the_size_and_reach() {
        let area = Box::new(-100, -50, 800, 600);
        let (right, bottom) = (area.x + area.w, area.y + area.h);
        for (x, y, w, h) in [
            (area.x, area.y, area.w, area.h),
            (area.x - 50, area.y - 20, area.w, area.h),
            (area.x, area.y, area.w + 1, area.h + 1),
            (right, bottom, 10, 10),
            (area.x + 1, area.y + 1, 1, 1),
            (-5000, 5000, 300, 200),
        ] {
            let out = place(Box::new(x, y, w, h), area);
            assert_eq!((out.w, out.h), (w, h));
            assert!(out.x + out.w <= right, "{x} {w}");
            assert!(out.y >= area.y);
            if w <= area.w {
                assert!(out.x >= area.x && out.x + out.w <= right);
            }
            if h <= area.h {
                assert!(out.y + out.h <= bottom);
            }
        }
        // exactly the screen's size: pulled fully inside
        assert_eq!(place(Box::new(area.x - 50, area.y - 20, area.w, area.h), area), Box::new(area.x, area.y, area.w, area.h));
        // one wider: the right end stays, the title bar is still at the top
        assert_eq!(place(Box::new(area.x, area.y, area.w + 1, area.h + 1), area), Box::new(area.x - 1, area.y, area.w + 1, area.h + 1));
    }

    /// `scrollFit`'s edges and laws: a 100 px floor, exact limits do not scroll, and a bar found late does
    /// not resize what was already measured.
    #[test]
    fn scroll_fit_edges_and_laws() {
        // the screen smaller than the frame: the 100 px floor
        let f = scroll_fit(50, 50, 10, 10, 40, 40, 12);
        assert_eq!((f.w, f.h, f.scrolls_v, f.scrolls_h), (50, 50, false, false));
        // exactly at the limits: no scroll; one past: both
        assert_eq!(scroll_fit(200, 100, 200, 100, 0, 0, 12), ScrollFit { w: 200, h: 100, scrolls_v: false, scrolls_h: false });
        assert_eq!(scroll_fit(201, 101, 200, 100, 0, 0, 12), ScrollFit { w: 200, h: 100, scrolls_v: true, scrolls_h: true });
        // the horizontal bar pushes the height over: the vertical one is found after w / h were measured
        let late = scroll_fit(250, 95, 200, 100, 0, 0, 10);
        assert_eq!((late.w, late.h, late.scrolls_v, late.scrolls_h), (200, 100, true, true));
        // a zero bar never does that
        let zero = scroll_fit(250, 95, 200, 100, 0, 0, 0);
        assert_eq!((zero.w, zero.h, zero.scrolls_v, zero.scrolls_h), (200, 95, false, true));

        for content_w in [0, 50, 120, 200, 250] {
            for content_h in [0, 50, 95, 100, 150] {
                for (area_w, area_h, bar) in [(200, 100, 10), (80, 80, 12), (300, 200, 0)] {
                    let max_w = (area_w - 16).max(100);
                    let max_h = (area_h - 40).max(100);
                    let f = scroll_fit(content_w, content_h, area_w, area_h, 16, 40, bar);
                    assert!(f.w <= max_w && f.h <= max_h);
                    assert_eq!(f.scrolls(), f.scrolls_v || f.scrolls_h);
                    assert!(!f.scrolls_h || f.w == max_w);
                    assert!(!f.scrolls_v || f.h == max_h);
                    if !f.scrolls() {
                        assert_eq!((f.w, f.h), (content_w, content_h));
                    }
                }
            }
        }
    }

    /// `aspectContent`'s anchors: the dragged edge moves, the opposite stays; every result keeps the
    /// content's ratio within a pixel, inside the scale limits.
    #[test]
    fn aspect_content_anchors_and_laws() {
        let frame = Frame { left: 8, top: 31, right: 8, bottom: 8 };
        // a zero or negative base counts as 1: the content is one pixel at the 200 % limit
        for base in [0, -5] {
            let out = aspect_content(Box::new(10, 20, 100, 100), Frame::default(), base, base, 0.5, 2.0, Drag::default());
            assert_eq!(out, Box::new(10, 20, 2, 2));
        }
        // content smaller than nothing (a frame wider than the box): the 70 % floor
        let tiny = aspect_content(Box::new(0, 0, 5, 5), frame, 950, 618, 0.7, 2.0, Drag::default());
        assert_eq!((tiny.w - 16, tiny.h - 39), (665, 433));

        for w in [100, 966, 1300, 3000] {
            for h in [100, 657, 900] {
                for top in [false, true] {
                    for left in [false, true] {
                        for bottom in [false, true] {
                            for right in [false, true] {
                                let proposed = Box::new(100, 100, w, h);
                                let drag = Drag { top, left, bottom, right };
                                let out = aspect_content(proposed, frame, 950, 618, 0.7, 2.0, drag);
                                let (cw, ch) = (out.w - frame.left - frame.right, out.h - frame.top - frame.bottom);
                                let scale = cw as f64 / 950.0;
                                assert!(scale >= 0.7 - 0.01 && scale <= 2.0 + 0.01, "{scale}");
                                assert!((ch as f64 - 618.0 * scale).abs() <= 1.0, "{cw} {ch}");
                                if left {
                                    assert_eq!(out.x + out.w, proposed.x + proposed.w);
                                } else {
                                    assert_eq!(out.x, proposed.x);
                                }
                                if top {
                                    assert_eq!(out.y + out.h, proposed.y + proposed.h);
                                } else {
                                    assert_eq!(out.y, proposed.y);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
