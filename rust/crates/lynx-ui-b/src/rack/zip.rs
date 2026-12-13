//! Port of `src/core/RackZip.h`: FL's zipped channels share one half-row strip, the bars side by side.

pub const BAR_HEIGHT: i32 = 5;
pub const BAR_GAP: i32 = 14;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// Per row (the "add channel" row last): its top, before the graph lane's offset.
    pub top: Vec<i32>,
    /// Its height (0: hidden by the filter).
    pub height: Vec<i32>,
    /// A zipped row: its place in its strip (0 = the first, which holds the strip); else -1.
    pub slot: Vec<i32>,
    /// A zipped row: the strip's first row; else the row itself.
    pub first: Vec<i32>,
    /// The rows' height, the "add channel" row included.
    pub total: i32,
}

/// `zipped[r]` / `shown[r]` for every channel row; the "add channel" row (index `zipped.len()`) is a normal row.
pub fn layout(zipped: &[bool], shown: &[bool], row_height: i32, start_y: i32) -> Layout {
    let count = zipped.len();
    let mut l = Layout {
        top: vec![start_y; count + 1],
        height: vec![0; count + 1],
        slot: vec![-1; count + 1],
        first: vec![0; count + 1],
        total: 0,
    };
    let mut y = start_y;
    let mut strip_first: i32 = -1;
    let mut strip_slots = 0;
    for r in 0..count {
        l.first[r] = r as i32;
        let visible = shown.get(r).copied().unwrap_or(true);
        if !visible {
            l.top[r] = y; // (a hidden row neither breaks nor starts a strip)
            continue;
        }
        if zipped[r] {
            if strip_first < 0 {
                strip_first = r as i32;
                strip_slots = 0;
                l.height[r] = row_height / 2;
                l.top[r] = y;
                y += row_height / 2;
            } else {
                l.top[r] = l.top[strip_first as usize];
                l.height[r] = row_height / 2;
            }
            l.slot[r] = strip_slots;
            strip_slots += 1;
            l.first[r] = strip_first;
            continue;
        }
        strip_first = -1;
        l.top[r] = y;
        l.height[r] = row_height;
        y += row_height;
    }
    l.first[count] = count as i32;
    l.top[count] = y;
    l.height[count] = row_height;
    l.total = y + row_height - start_y;
    l
}

/// The row under `y` (the "add channel" row = count; a strip: its first row), -1 above the first row; past the last:
/// `count + n`.
pub fn row_at(l: &Layout, y: i32, row_height: i32) -> i32 {
    let count = l.top.len() as i32 - 1;
    if count < 0 || y < l.top[0] {
        return -1;
    }
    for r in 0..=count as usize {
        if l.height[r] > 0 && y >= l.top[r] && y < l.top[r] + l.height[r] {
            return l.first[r];
        }
    }
    let below = y - l.top[count as usize];
    count + if row_height > 0 { below / row_height } else { 0 }
}

/// In a strip that starts at `first`: the zipped row whose bar spans `x` (bars from `bars_left`, each `bar_width`
/// wide), -1 between / past the bars.
pub fn bar_at(l: &Layout, first: i32, x: i32, bars_left: i32, bar_width: i32) -> i32 {
    if first < 0 || first as usize >= l.slot.len() || l.slot[first as usize] != 0 || bar_width <= 0 || x < bars_left {
        return -1;
    }
    let pitch = bar_width + BAR_GAP;
    let index = (x - bars_left) / pitch;
    if (x - bars_left) % pitch >= bar_width {
        return -1;
    }
    for r in first as usize..l.slot.len() {
        if l.first[r] == first && l.slot[r] == index {
            return r as i32;
        }
    }
    -1
}

/// FL's bar shading: the channel colour at the top, about 32 darker per component at the bottom (0xAARRGGBB).
pub fn bar_bottom(top: u32) -> u32 {
    let down = |c: u32, shift: u32| {
        let v = ((c >> shift) & 0xff) as i32 - 32;
        (if v < 0 { 0 } else { v } as u32) << shift
    };
    (top & 0xff00_0000) | down(top, 16) | down(top, 8) | down(top, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Details190mkTests.inc
    #[test]
    fn details190mk_rack_zip_layout() {
        let zipped = [false, true, true, false, true];
        let shown = [true; 5];
        let l = layout(&zipped, &shown, 30, 4);
        assert_eq!((l.top[0], l.height[0]), (4, 30));
        assert_eq!((l.top[1], l.height[1], l.slot[1]), (34, 15, 0));
        assert_eq!((l.top[2], l.slot[2], l.first[2]), (34, 1, 1));
        assert_eq!((l.top[3], l.height[3]), (49, 30));
        assert_eq!((l.top[4], l.slot[4], l.first[4]), (79, 0, 4));
        assert_eq!(l.top[5], 94);
        assert_eq!(l.total, 94 + 30 - 4);
        assert_eq!(row_at(&l, 40, 30), 1);
        assert_eq!(row_at(&l, 50, 30), 3);
        assert_eq!(row_at(&l, 100, 30), 5);
        assert_eq!(row_at(&l, 2, 30), -1);
        assert_eq!(bar_at(&l, 1, 100, 100, 150), 1);
        assert_eq!(bar_at(&l, 1, 249, 100, 150), 1);
        assert_eq!(bar_at(&l, 1, 255, 100, 150), -1);
        assert_eq!(bar_at(&l, 1, 264, 100, 150), 2);
        assert_eq!(bar_at(&l, 1, 430, 100, 150), -1);
        assert_eq!(bar_at(&l, 3, 100, 100, 150), -1);
        let h = layout(&[true, false, true], &[true, false, true], 30, 4);
        assert_eq!((h.first[2], h.slot[2], h.top[3]), (0, 1, 4 + 15));
        let plain = layout(&[false, false], &[true, true], 30, 4);
        assert_eq!((plain.top[1], plain.top[2]), (34, 64));
        assert_eq!(bar_bottom(0xff9c332c), 0xff7c130c);
    }
}
