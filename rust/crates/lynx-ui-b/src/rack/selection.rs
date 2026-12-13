//! Port of `ChannelSelection` from `src/core/RackOps.h`: the Channel Rack's selected rows and Shift anchor.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelSelection {
    pub rows: Vec<i32>,
    /// Start of Shift+click ranges.
    pub anchor: i32,
}

impl ChannelSelection {
    pub fn contains(&self, row: i32) -> bool {
        self.rows.contains(&row)
    }

    pub fn select_only(&mut self, row: i32) {
        self.rows = vec![row];
        self.anchor = row;
    }

    /// Ctrl+click / right-click on the selector.
    pub fn toggle(&mut self, row: i32) {
        if let Some(i) = self.rows.iter().position(|&r| r == row) {
            if self.rows.len() > 1 {
                // one channel always stays selected (it is the keyboard/MIDI target)
                self.rows.remove(i);
            }
        } else {
            self.rows.push(row);
            self.rows.sort_unstable();
        }
        self.anchor = row;
    }

    /// Shift+click: anchor..row.
    pub fn extend_to(&mut self, row: i32) {
        let (lo, hi) = if self.anchor <= row { (self.anchor, row) } else { (row, self.anchor) };
        self.rows = (lo..=hi).collect();
    }

    pub fn select_all(&mut self, count: i32) {
        self.rows = (0..count).collect();
    }

    /// After channels were removed.
    pub fn clamp(&mut self, count: i32) {
        self.rows.retain(|&r| r >= 0 && r < count);
        if self.rows.is_empty() && count > 0 {
            self.rows = vec![self.anchor.clamp(0, count - 1)];
        }
        self.anchor = self.anchor.clamp(0, (count - 1).max(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_click_rules() {
        let mut s = ChannelSelection::default();
        s.select_only(5);
        assert_eq!((s.rows.clone(), s.anchor), (vec![5], 5));
        s.toggle(2);
        assert_eq!(s.rows, vec![2, 5]);
        s.toggle(5);
        assert_eq!(s.rows, vec![2]);
        assert_eq!(s.anchor, 5);
        s.extend_to(0);
        assert_eq!(s.rows, vec![0, 1, 2, 3, 4, 5]);
        s.anchor = 3;
        s.extend_to(1);
        assert_eq!(s.rows, vec![1, 2, 3]);
        s.select_all(4);
        assert_eq!(s.rows, vec![0, 1, 2, 3]);
        s.clamp(2);
        assert_eq!(s.rows, vec![0, 1]);
        assert!(s.contains(1) && !s.contains(2));
    }
}
