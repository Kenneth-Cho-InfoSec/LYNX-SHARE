//! Port of `src/core/RackLayout.h`: the Channel Rack geometry shared by its painting and its hit test.

use crate::geom::Rect;

/// The dashed "+ add channel" box in the row after the last channel: the only place that opens the add menu.
pub fn add_channel_box(name_left: i32, name_width: i32, row_top: i32, row_height: i32) -> Rect {
    Rect::new(name_left, row_top + 3, name_width, row_height - 6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_channel_box_is_the_button_area_inside_the_row() {
        let b = add_channel_box(100, 150, 30, 30);
        assert_eq!((b.x, b.y, b.w, b.h), (100, 33, 150, 24));
        assert!(b.contains(100, 33) && b.contains(249, 56));
        assert!(!b.contains(99, 33) && !b.contains(250, 33) && !b.contains(100, 57));
    }
}
