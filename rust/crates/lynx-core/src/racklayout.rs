//! Channel rack geometry shared by its painting and its hit test (issue #116, round 190lw).
//! Port of `core/RackLayout.h`.

// The dashed "+ add channel" box in the row after the last channel: the only place that opens the
// add menu, as FL's + button. `row_top` is that row's top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Box {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Box {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height
    }
}

pub fn add_channel_box(name_left: i32, name_width: i32, row_top: i32, row_height: i32) -> Box {
    Box { x: name_left, y: row_top + 3, width: name_width, height: row_height - 6 }
}

#[cfg(test)]
mod tests {
    use super::*;

    // rack116_add_menu_opens_only_from_its_box
    #[test]
    fn add_menu_opens_only_from_its_box() {
        let b = add_channel_box(100, 150, 400, 28); // nameLeft, nameWidth, the add row's top, the row height
        assert!(b.contains(175, 414)); // the middle of the drawn box
        assert!(b.contains(100, 403) && b.contains(249, 424));
        assert!(!b.contains(99, 414)); // the mute / pan / volume columns left of it
        assert!(!b.contains(250, 414)); // right of it (the step grid side)
        assert!(!b.contains(175, 401) && !b.contains(175, 425)); // the row's edges above and below the box
    }
}
