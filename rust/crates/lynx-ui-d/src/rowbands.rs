//! The Piano roll's row bands. Port of `src/core/RowBands.h`: FL lights the rows (keys) of the
//! selected notes across the whole Piano roll, so a chord can be read against the notes elsewhere
//! in the pattern. No JUCE.

use lynx_core::song::Note;

/// The keys 0..127 of the notes at some indices, as a 128-bit set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowBands(u128);

impl RowBands {
    pub fn test(&self, key: i32) -> bool {
        (0..128).contains(&key) && self.0 & (1u128 << key) != 0
    }

    pub fn set(&mut self, key: i32) {
        if (0..128).contains(&key) {
            self.0 |= 1u128 << key;
        }
    }

    pub fn count(&self) -> u32 {
        self.0.count_ones()
    }

    pub fn none(&self) -> bool {
        self.0 == 0
    }
}

/// The keys of the notes at `indices` (indices out of range are skipped).
pub fn of(notes: &[Note], indices: &[i32]) -> RowBands {
    let mut rows = RowBands::default();
    for &i in indices {
        if i >= 0 && (i as usize) < notes.len() {
            rows.set(notes[i as usize].key);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190lwTests.inc: issues190lw_selected_note_rows_are_banded
    #[test]
    fn selected_note_rows_are_banded() {
        let notes = [
            Note { key: 60, ..Default::default() },
            Note { key: 64, ..Default::default() },
            Note { key: 67, ..Default::default() },
            Note { key: 60, ..Default::default() },
        ];
        let bands = of(&notes, &[0, 2, 3, 9, -1]);
        assert!(bands.test(60) && bands.test(67) && !bands.test(64));
        assert_eq!(bands.count(), 2);
        assert!(of(&notes, &[]).none());
    }
}
