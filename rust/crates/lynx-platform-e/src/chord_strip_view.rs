//! Pure geometry of `src/ui/ChordStripView.h` (FL's Chord progression tool): the panel heights, the
//! areas of its top bar / ruler / tab / blocks / bottom bar, a block's rectangle from its tick range,
//! the note-line box and key mapping, the key range, and what the mouse is over. The `juce::Component`
//! and the painting stay in the host.

use crate::clip_grid::RectI;

pub const TOP_BAR_HEIGHT: i32 = 34;
pub const RULER_HEIGHT: i32 = 16;
pub const TAB_HEIGHT: i32 = 19;
pub const BLOCKS_HEIGHT: i32 = 124;
pub const BOTTOM_HEIGHT: i32 = 26;
pub const ALT_HEIGHT: i32 = 86;

/// The part of the view under the mouse (`ChordStripView::Part`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    None,
    Spanner,
    Generate,
    Mode,
    Tab,
    Block,
    Alt,
}

/// A hovered part and, for a mode or a block, its index (-1 when none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hover {
    pub part: Part,
    pub index: i32,
}

impl Default for Hover {
    fn default() -> Self {
        Self { part: Part::None, index: -1 }
    }
}

/// `ChordStripView`'s geometry at a view width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewGeometry {
    pub width: i32,
}

impl ViewGeometry {
    pub const fn new(width: i32) -> Self {
        Self { width }
    }

    pub const fn preferred_height() -> i32 {
        TOP_BAR_HEIGHT + RULER_HEIGHT + TAB_HEIGHT + BLOCKS_HEIGHT + BOTTOM_HEIGHT + 4
    }

    pub const fn top_bar(&self) -> RectI {
        RectI::new(0, 0, self.width, TOP_BAR_HEIGHT)
    }

    pub const fn spanner_area(&self) -> RectI {
        RectI::new(self.top_bar().centre_x() - 110, 6, 24, 24)
    }

    pub const fn generate_area(&self) -> RectI {
        RectI::new(self.top_bar().centre_x() - 80, 5, 96, 26)
    }

    pub const fn mode_area(&self, m: i32) -> RectI {
        RectI::new(self.top_bar().centre_x() + 22 + m * 26, 7, 22, 22)
    }

    pub const fn ruler_area(&self) -> RectI {
        RectI::new(0, TOP_BAR_HEIGHT, self.width, RULER_HEIGHT)
    }

    pub const fn tab_area(&self) -> RectI {
        RectI::new(0, TOP_BAR_HEIGHT + RULER_HEIGHT, self.width, TAB_HEIGHT)
    }

    pub const fn tab_text_area(&self) -> RectI {
        self.tab_area().with_width(220)
    }

    pub const fn blocks_area(&self) -> RectI {
        RectI::new(0, TOP_BAR_HEIGHT + RULER_HEIGHT + TAB_HEIGHT, self.width, BLOCKS_HEIGHT)
    }

    pub const fn bottom_area(&self) -> RectI {
        RectI::new(0, self.blocks_area().bottom(), self.width, BOTTOM_HEIGHT)
    }

    pub const fn names_switch_area(&self) -> RectI {
        RectI::new(self.width - 62, self.bottom_area().y + 5, 52, 17)
    }

    /// `tickToX`: the whole strip across the viewer, FL's Zoom.
    pub fn tick_to_x(&self, t: f64, total: i64) -> i32 {
        let total = total.max(1) as f64;
        (2.0 + t / total * f64::from(self.width - 4)).round() as i32
    }

    /// `blockArea (i)`: from the block's start tick to the next block's start.
    pub fn block_area(&self, start: i64, next: i64, total: i64) -> RectI {
        let a = self.blocks_area();
        let x0 = self.tick_to_x(start as f64, total);
        let x1 = self.tick_to_x(next as f64, total);
        RectI::new(x0 + 1, a.y + 1, (x1 - x0 - 1).max(8), a.h - 2)
    }

    /// `blockAt`: the block under `p`, -1 when none. `starts` are the blocks' start ticks and the
    /// strip's end (one more than the blocks).
    pub fn block_at(&self, p: (i32, i32), starts: &[i64], total: i64) -> i32 {
        for i in 0..starts.len().saturating_sub(1) {
            let r = self.block_area(starts[i], starts[i + 1], total);
            if r.contains(p.0, p.1) {
                return i as i32;
            }
        }
        -1
    }

    /// The box of a block's note lines: inset 6 px, below the top 22 and above the bottom 24.
    pub const fn note_lines(block: RectI) -> RectI {
        block.reduced(6, 0).with_trimmed_top(22).with_trimmed_bottom(24)
    }

    /// `keyY`: a key's y in the note lines, the lowest key at the bottom.
    pub fn key_y(lines: RectI, key: i32, low: i32, high: i32) -> f32 {
        lines.bottom() as f32
            - (key - low) as f32 / (high - low).max(1) as f32 * lines.h as f32
    }

    /// `keyRange`: every shown key padded by 2, or C3..C5 when there is none.
    pub fn key_range(keys: &[i32]) -> (i32, i32) {
        let mut low = 128;
        let mut high = -1;
        for &k in keys {
            low = low.min(k);
            high = high.max(k);
        }
        if high < low {
            return (48, 72);
        }
        (low - 2, high + 2)
    }

    /// `setHover`'s decision: the area under `p`, a block only when no other part took it.
    pub fn hover_at(&self, p: (i32, i32), starts: &[i64], total: i64) -> Hover {
        let mut part = Part::None;
        let mut index = -1;
        if self.spanner_area().contains(p.0, p.1) {
            part = Part::Spanner;
        } else if self.generate_area().contains(p.0, p.1) {
            part = Part::Generate;
        } else if self.tab_text_area().contains(p.0, p.1) {
            part = Part::Tab;
        } else {
            for m in 0..3 {
                if self.mode_area(m).contains(p.0, p.1) {
                    part = Part::Mode;
                    index = m;
                }
            }
        }
        if part == Part::None {
            let i = self.block_at(p, starts, total);
            if i >= 0 {
                part = Part::Block;
                index = i;
            }
        }
        Hover { part, index }
    }

    /// The static sub-areas of a block.
    pub const fn lock_area(r: RectI) -> RectI {
        RectI::new(r.x + 4, r.y + 4, 14, 14)
    }

    pub const fn inversion_area(r: RectI) -> RectI {
        RectI::new(r.right() - 30, r.y + 4, 26, 14)
    }

    pub const fn regen_area(r: RectI) -> RectI {
        RectI::new(r.x + 4, r.bottom() - 18, 14, 14)
    }

    pub const fn alt_arrow_area(r: RectI) -> RectI {
        RectI::new(r.centre_x() - 8, r.bottom() - 18, 16, 14)
    }

    pub const fn bass_area(r: RectI) -> RectI {
        RectI::new(r.right() - 18, r.bottom() - 18, 14, 14)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_and_areas() {
        assert_eq!((TOP_BAR_HEIGHT, RULER_HEIGHT, TAB_HEIGHT, BLOCKS_HEIGHT, BOTTOM_HEIGHT, ALT_HEIGHT), (34, 16, 19, 124, 26, 86));
        assert_eq!(ViewGeometry::preferred_height(), 34 + 16 + 19 + 124 + 26 + 4);
        let v = ViewGeometry::new(800);
        assert_eq!(v.top_bar(), RectI::new(0, 0, 800, 34));
        assert_eq!(v.spanner_area(), RectI::new(290, 6, 24, 24));
        assert_eq!(v.generate_area(), RectI::new(320, 5, 96, 26));
        assert_eq!(v.mode_area(0), RectI::new(422, 7, 22, 22));
        assert_eq!(v.mode_area(2), RectI::new(474, 7, 22, 22));
        assert_eq!(v.ruler_area(), RectI::new(0, 34, 800, 16));
        assert_eq!(v.tab_area(), RectI::new(0, 50, 800, 19));
        assert_eq!(v.tab_text_area(), RectI::new(0, 50, 220, 19));
        assert_eq!(v.blocks_area(), RectI::new(0, 69, 800, 124));
        assert_eq!(v.bottom_area(), RectI::new(0, 193, 800, 26));
        assert_eq!(v.names_switch_area(), RectI::new(738, 198, 52, 17));
    }

    #[test]
    fn ticks_and_blocks() {
        let v = ViewGeometry::new(204); // x = 2 + t / total * 200
        assert_eq!(v.tick_to_x(0.0, 100), 2);
        assert_eq!(v.tick_to_x(50.0, 100), 102);
        assert_eq!(v.tick_to_x(100.0, 100), 202);
        assert_eq!(v.tick_to_x(1.0, 0), 202); // the total is at least 1: 2 + 200
        assert_eq!(v.tick_to_x(0.0, -5), 2);
        // blocksArea is y 69, h 124
        assert_eq!(v.block_area(0, 50, 100), RectI::new(3, 70, 99, 122));
        assert_eq!(v.block_area(50, 100, 100), RectI::new(103, 70, 99, 122));
        // a sliver keeps at least 8 px
        assert_eq!(v.block_area(0, 1, 100), RectI::new(3, 70, 8, 122));
        // hit testing uses those rectangles
        let starts = [0, 50, 100];
        assert_eq!(v.block_at((10, 80), &starts, 100), 0);
        assert_eq!(v.block_at((150, 80), &starts, 100), 1);
        assert_eq!(v.block_at((10, 69), &starts, 100), -1); // above the blocks
        assert_eq!(v.block_at((50, 200), &starts, 100), -1); // below them
        assert_eq!(v.block_at((10, 80), &[0], 100), -1); // no block
    }

    #[test]
    fn note_lines_and_keys() {
        let block = RectI::new(3, 70, 99, 122);
        let lines = ViewGeometry::note_lines(block);
        assert_eq!(lines, RectI::new(9, 92, 87, 76));
        assert_eq!(ViewGeometry::key_y(lines, 48, 48, 72), 168.0); // the lowest at the bottom
        assert_eq!(ViewGeometry::key_y(lines, 72, 48, 72), 92.0);
        assert_eq!(ViewGeometry::key_y(lines, 60, 48, 72), 130.0);
        assert_eq!(ViewGeometry::key_y(lines, 60, 60, 60), 168.0); // one key: the divisor is at least 1
        assert_eq!(ViewGeometry::key_range(&[]), (48, 72));
        assert_eq!(ViewGeometry::key_range(&[60, 64, 67, 48]), (46, 69));
        assert_eq!(ViewGeometry::key_range(&[0]), (-2, 2));
    }

    #[test]
    fn hover_parts() {
        let v = ViewGeometry::new(800);
        let starts = [0, 50, 100];
        assert_eq!(v.hover_at((300, 10), &starts, 100), Hover { part: Part::Spanner, index: -1 });
        assert_eq!(v.hover_at((350, 10), &starts, 100), Hover { part: Part::Generate, index: -1 });
        assert_eq!(v.hover_at((100, 55), &starts, 100), Hover { part: Part::Tab, index: -1 });
        assert_eq!(v.hover_at((448, 10), &starts, 100), Hover { part: Part::Mode, index: 1 });
        // the tab text area is only 220 wide: past it, a mode check comes before the blocks
        assert_eq!(v.hover_at((600, 55), &starts, 100).part, Part::None);
        // a block, from its area (blocks y 69..193)
        assert_eq!(v.hover_at((10, 80), &starts, 100), Hover { part: Part::Block, index: 0 });
        assert_eq!(v.hover_at((500, 80), &starts, 100), Hover { part: Part::Block, index: 1 });
        assert_eq!(v.hover_at((10, 300), &starts, 100), Hover::default());
    }

    #[test]
    fn block_sub_areas() {
        let r = RectI::new(100, 200, 50, 40);
        assert_eq!(ViewGeometry::lock_area(r), RectI::new(104, 204, 14, 14));
        assert_eq!(ViewGeometry::inversion_area(r), RectI::new(120, 204, 26, 14));
        assert_eq!(ViewGeometry::regen_area(r), RectI::new(104, 222, 14, 14));
        assert_eq!(ViewGeometry::alt_arrow_area(r), RectI::new(117, 222, 16, 14));
        assert_eq!(ViewGeometry::bass_area(r), RectI::new(132, 222, 14, 14));
    }
}
