//! Port of the layout and answer state of `src/ui/InlineTypeIn.h` (FL's in-place type-in): the ✓ / ✕ areas, the
//! finished-once state, and where the box opens. The text editor widget is the host.

use crate::window_places::Rect;

pub const BOX_HEIGHT: i32 = 28;
pub const HINT_HEIGHT: i32 = 22;

/// The ✓ area under the box.
pub fn tick_area() -> Rect {
    Rect::new(4, BOX_HEIGHT, 18, HINT_HEIGHT)
}

/// The ✕ area, after the ✓.
pub fn cross_area() -> Rect {
    Rect::new(22, BOX_HEIGHT, 18, HINT_HEIGHT)
}

/// Where the box opens: at `over` when given, else its bottom-right corner 10 px past the mouse, kept inside the host.
pub fn placement(mouse_in_host: (i32, i32), host: Rect, width: i32, over: Option<(i32, i32)>) -> Rect {
    let height = BOX_HEIGHT + HINT_HEIGHT;
    let r = match over {
        Some((x, y)) => Rect::new(x, y, width, height),
        None => Rect::new(mouse_in_host.0 + 10 - width, mouse_in_host.1 + 10 - height, width, height),
    };
    r.constrained_within(host)
}

/// The box's answer: finished once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    done: bool,
}

impl Answer {
    pub fn is_finished(&self) -> bool {
        self.done
    }

    /// The first finish wins; later ones (Enter after Esc, a focus change) give None.
    pub fn finish(&mut self, ok: bool, text: &str) -> Option<(bool, String)> {
        if self.done {
            return None;
        }
        self.done = true;
        Some((ok, text.to_owned()))
    }

    /// A click elsewhere cancels.
    pub fn focus_changed(&mut self, focused_is_editor: bool, focused_is_self: bool, text: &str) -> Option<(bool, String)> {
        if focused_is_editor || focused_is_self {
            return None;
        }
        self.finish(false, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_and_placement() {
        assert_eq!(tick_area(), Rect::new(4, 28, 18, 22));
        assert_eq!(cross_area(), Rect::new(22, 28, 18, 22));
        let host = Rect::new(0, 0, 800, 600);
        // at the mouse: the box's bottom-right is 10 px past it
        assert_eq!(placement((400, 300), host, 202, None), Rect::new(208, 260, 202, 50));
        // kept inside at the edges
        assert_eq!(placement((0, 0), host, 202, None), Rect::new(0, 0, 202, 50));
        assert_eq!(placement((799, 599), host, 202, None), Rect::new(598, 550, 202, 50));
        // a given area wins
        assert_eq!(placement((400, 300), host, 202, Some((100, 120))), Rect::new(100, 120, 202, 50));
        // a host smaller than the box shrinks it
        assert_eq!(placement((0, 0), Rect::new(0, 0, 100, 40), 202, None), Rect::new(0, 0, 100, 40));
    }

    #[test]
    fn one_answer_only() {
        let mut a = Answer::default();
        assert!(!a.is_finished());
        assert_eq!(a.finish(true, "12"), Some((true, "12".into())));
        assert!(a.is_finished());
        assert_eq!(a.finish(false, "13"), None);
        let mut b = Answer::default();
        assert_eq!(b.focus_changed(true, false, "x"), None);
        assert_eq!(b.focus_changed(false, true, "x"), None);
        assert_eq!(b.focus_changed(false, false, "x"), Some((false, "x".into())));
        assert_eq!(b.focus_changed(false, false, "y"), None);
    }
}
