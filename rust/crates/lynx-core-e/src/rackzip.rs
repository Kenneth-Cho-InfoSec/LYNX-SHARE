//! FL's zipped channels: neighbours share one half-row strip, each channel a bar in its colour.
//! Port of `core/RackZip.h` (round 190mk, details DE-38). Pure layout, no UI.

pub const BAR_HEIGHT: i32 = 5;
pub const BAR_GAP: i32 = 14;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub top: Vec<i32>,    // per row (the "add channel" row last)
    pub height: Vec<i32>, // its height (0: hidden by the filter)
    pub slot: Vec<i32>,   // a zipped row: its place in its strip (0 = the first); else -1
    pub first: Vec<i32>,  // a zipped row: the strip's first row; else the row itself
    pub total: i32,       // the rows' height, the "add channel" row included
}

// `zipped[r]` / `shown[r]` for every channel row; the "add channel" row (index zipped.len()) is a
// normal row.
pub fn layout(zipped: &[bool], shown: &[bool], row_height: i32, start_y: i32) -> Layout {
    let count = zipped.len() as i32;
    let mut l = Layout {
        top: vec![start_y; count as usize + 1],
        height: vec![0; count as usize + 1],
        slot: vec![-1; count as usize + 1],
        first: vec![0; count as usize + 1],
        total: 0,
    };
    let mut y = start_y;
    let mut strip_first = -1;
    let mut strip_slots = 0;
    for r in 0..count {
        l.first[r as usize] = r;
        let visible = if (r as usize) < shown.len() { shown[r as usize] } else { true };
        if !visible {
            l.top[r as usize] = y; // (a hidden row neither breaks nor starts a strip)
            continue;
        }
        if zipped[r as usize] {
            if strip_first < 0 {
                strip_first = r;
                strip_slots = 0;
                l.height[r as usize] = row_height / 2;
                l.top[r as usize] = y;
                y += row_height / 2;
            } else {
                l.top[r as usize] = l.top[strip_first as usize];
                l.height[r as usize] = row_height / 2;
            }
            l.slot[r as usize] = strip_slots;
            strip_slots += 1;
            l.first[r as usize] = strip_first;
            continue;
        }
        strip_first = -1;
        l.top[r as usize] = y;
        l.height[r as usize] = row_height;
        y += row_height;
    }
    l.first[count as usize] = count;
    l.top[count as usize] = y;
    l.height[count as usize] = row_height;
    l.total = y + row_height - start_y;
    l
}

// The row under y (the "add channel" row = count; a strip: its first row), -1 above the first row;
// past the last: count + n.
pub fn row_at(l: &Layout, y: i32, row_height: i32) -> i32 {
    let count = l.top.len() as i32 - 1;
    if count < 0 || y < l.top[0] {
        return -1;
    }
    for r in 0..=count {
        let i = r as usize;
        if l.height[i] > 0 && y >= l.top[i] && y < l.top[i] + l.height[i] {
            return l.first[i];
        }
    }
    let below = y - l.top[count as usize];
    count + if row_height > 0 { below / row_height } else { 0 }
}

// In a strip that starts at `first`: the zipped row whose bar spans x (bars from `bars_left`, each
// `bar_width` wide), -1 between / past the bars.
pub fn bar_at(l: &Layout, first: i32, x: i32, bars_left: i32, bar_width: i32) -> i32 {
    if first < 0 || first as usize >= l.slot.len() || l.slot[first as usize] != 0 || bar_width <= 0 || x < bars_left {
        return -1;
    }
    let pitch = bar_width + BAR_GAP;
    let index = (x - bars_left) / pitch;
    if (x - bars_left) % pitch >= bar_width {
        return -1;
    }
    for r in first..l.slot.len() as i32 {
        if l.first[r as usize] == first && l.slot[r as usize] == index {
            return r;
        }
    }
    -1
}

// FL's bar shading: the channel colour at the top, about 32 darker per component at the bottom
// (0xAARRGGBB).
pub fn bar_bottom(top: u32) -> u32 {
    let down = |shift: u32| {
        let v = ((top >> shift) & 0xff) as i32 - 32;
        (if v < 0 { 0 } else { v } as u32) << shift
    };
    (top & 0xff00_0000) | down(16) | down(8) | down(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Details190mkTests.inc: details190mk_rack_zip_layout
    #[test]
    fn details190mk_rack_zip_layout() {
        // rows: 0 normal, 1 + 2 zipped (one strip), 3 normal, 4 zipped alone, add row
        let zipped = [false, true, true, false, true];
        let shown = [true; 5];
        let l = layout(&zipped, &shown, 30, 4);
        assert!(l.top[0] == 4 && l.height[0] == 30);
        assert!(l.top[1] == 34 && l.height[1] == 15 && l.slot[1] == 0);
        assert!(l.top[2] == 34 && l.slot[2] == 1 && l.first[2] == 1);
        assert!(l.top[3] == 49 && l.height[3] == 30);
        assert!(l.top[4] == 79 && l.slot[4] == 0 && l.first[4] == 4);
        assert!(l.top[5] == 94 && l.total == 94 + 30 - 4);
        assert_eq!(row_at(&l, 40, 30), 1);
        assert_eq!(row_at(&l, 50, 30), 3);
        assert_eq!(row_at(&l, 100, 30), 5);
        assert_eq!(row_at(&l, 2, 30), -1);
        // bars: 150 wide from x 100, 14 apart
        assert_eq!(bar_at(&l, 1, 100, 100, 150), 1);
        assert_eq!(bar_at(&l, 1, 249, 100, 150), 1);
        assert_eq!(bar_at(&l, 1, 255, 100, 150), -1); // (the gap)
        assert_eq!(bar_at(&l, 1, 264, 100, 150), 2);
        assert_eq!(bar_at(&l, 1, 430, 100, 150), -1); // (no third bar)
        assert_eq!(bar_at(&l, 3, 100, 100, 150), -1); // (not a strip)
        // a hidden row (filter) between two zipped rows does not split their strip
        let h = layout(&[true, false, true], &[true, false, true], 30, 4);
        assert!(h.first[2] == 0 && h.slot[2] == 1 && h.top[3] == 4 + 15);
        // no zipped row: FL's 30 px rows, as before
        let plain = layout(&[false, false], &[true, true], 30, 4);
        assert!(plain.top[1] == 34 && plain.top[2] == 64);
        assert_eq!(bar_bottom(0xff9c332c), 0xff7c130c); // FL's red (156,51,44) -> (124,19,12)
    }
}
