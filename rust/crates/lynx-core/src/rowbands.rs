//! Issue #205 (round 190lw): the Piano roll's row bands. FL lights the rows (keys) of the selected
//! notes across the whole Piano roll, so a chord can be read against the notes elsewhere in the
//! pattern. Port of `core/RowBands.h`.

use crate::song::note::Note;

// The keys (0..127) of the notes at `indices` (indices out of range are skipped).
pub fn of(notes: &[Note], indices: &[i32]) -> [bool; 128] {
    let mut rows = [false; 128];
    for &i in indices {
        if i >= 0 && (i as usize) < notes.len() {
            let key = notes[i as usize].key;
            if (0..128).contains(&key) {
                rows[key as usize] = true;
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    // issues190lw_selected_note_rows_are_banded
    #[test]
    fn selected_note_rows_are_banded() {
        let mut notes = vec![Note::default(); 4];
        notes[0].key = 60;
        notes[1].key = 64;
        notes[2].key = 67;
        notes[3].key = 60;
        let bands = of(&notes, &[0, 2, 3, 9, -1]);
        assert!(bands[60] && bands[67] && !bands[64]);
        assert_eq!(bands.iter().filter(|b| **b).count(), 2);
        assert!(of(&notes, &[]).iter().all(|b| !b));
    }
}
