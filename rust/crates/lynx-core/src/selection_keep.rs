//! Keep an editor's selection over an undo/redo by content, not by index.
//! Port of `src/core/SelectionKeep.h`.

use std::collections::BTreeMap;

/// Remap selected indices from `before` to `after` by key equality.
///
/// - an item whose key is still there keeps its selection (duplicates count);
/// - changed items are paired in order when counts match (a move/transpose);
/// - when items were added/removed, only kept ones stay selected unless
///   `select_restored` is true, in which case newly-appeared items are selected.
pub fn remap<K: Ord + Clone>(
    before: &[K],
    selected: &[usize],
    after: &[K],
    select_restored: bool,
) -> Vec<usize> {
    let mut chosen = vec![false; before.len()];
    for &i in selected {
        if i < before.len() {
            chosen[i] = true;
        }
    }

    let mut after_count: BTreeMap<K, i32> = BTreeMap::new();
    let mut before_count: BTreeMap<K, i32> = BTreeMap::new();
    let mut kept_chosen: BTreeMap<K, i32> = BTreeMap::new();
    for k in after {
        *after_count.entry(k.clone()).or_insert(0) += 1;
    }

    let mut gone: Vec<usize> = Vec::new(); // old items with no equal new one, in index order
    for (i, k) in before.iter().enumerate() {
        *before_count.entry(k.clone()).or_insert(0) += 1;
        let a = after_count.entry(k.clone()).or_insert(0);
        if *a > 0 {
            *a -= 1;
            if chosen[i] {
                *kept_chosen.entry(k.clone()).or_insert(0) += 1;
            }
        } else {
            gone.push(i);
        }
    }

    let mut out: Vec<usize> = Vec::new();
    let mut appeared: Vec<usize> = Vec::new(); // new items with no equal old one, in index order
    for (j, k) in after.iter().enumerate() {
        let b = before_count.entry(k.clone()).or_insert(0);
        if *b > 0 {
            *b -= 1;
            let s = kept_chosen.entry(k.clone()).or_insert(0);
            if *s > 0 {
                *s -= 1;
                out.push(j);
            }
        } else {
            appeared.push(j);
        }
    }

    if gone.len() == appeared.len() {
        for n in 0..gone.len() {
            if chosen[gone[n]] {
                out.push(appeared[n]);
            }
        }
    }
    if select_restored && appeared.len() > gone.len() {
        out.extend_from_slice(&appeared);
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct NoteKey {
        channel: i32,
        key: i32,
        start: i64,
        length: i64,
    }

    fn note_keys(starts: &[i64]) -> Vec<NoteKey> {
        starts
            .iter()
            .map(|&s| NoteKey { channel: 0, key: 60, start: s, length: 48 })
            .collect()
    }

    #[test]
    fn q5fix190rs_selection_kept_by_content_over_undo_of_a_move() {
        let original = note_keys(&[0, 96, 192, 288, 384, 480, 576, 672]);
        let mut moved = original.clone();
        let mut tracked: Vec<usize> = vec![3, 4];
        moved[3].start += 336; // 288 -> 624, 384 -> 720: past the note at 576
        moved[4].start += 336;
        // sortTracking (by key) and track the selection, like the C++ test
        {
            let mut order: Vec<usize> = (0..moved.len()).collect();
            order.sort_by(|&a, &b| moved[a].cmp(&moved[b]));
            let mut new_index = vec![0usize; order.len()];
            let mut sorted = Vec::with_capacity(order.len());
            for (j, &old) in order.iter().enumerate() {
                new_index[old] = j;
                sorted.push(moved[old].clone());
            }
            moved = sorted;
            for t in tracked.iter_mut() {
                *t = new_index[*t];
            }
        }
        assert_eq!(tracked, vec![5usize, 7]); // moved notes now sit at 5 and 7

        // the old rule (by index) would have selected 5 and 7 of the restored pattern: the notes at 480 and 672
        let undone = remap(&moved, &tracked, &original, false);
        assert_eq!(undone, vec![3, 4]);
        let redone = remap(&original, &undone, &moved, false);
        assert_eq!(redone, vec![5, 7]);

        // untouched selection stays
        assert_eq!(remap(&original, &[0, 6], &original, false), vec![0, 6]);

        // undone paste (items removed) keeps only the items still there
        let mut pasted = original.clone();
        pasted.push(NoteKey { channel: 0, key: 72, start: 1000, length: 48 });
        assert_eq!(remap(&pasted, &[1, 8], &original, false), vec![1]);

        // transposition of every note undone: each keeps its own selection
        let mut up = original.clone();
        for n in &mut up {
            n.key += 12;
        }
        assert_eq!(remap(&up, &[2, 5], &original, false), vec![2, 5]);

        // duplicates: two equal notes, one selected, one selected after
        let mut twins = original.clone();
        twins.push(twins[2].clone());
        let twin_keys = twins.clone();
        assert_eq!(remap(&twin_keys, &[8], &twin_keys, false).len(), 1);
    }

    #[test]
    fn q5fix190rs_playlist_selection_kept_by_content_over_undo_of_a_move() {
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
        struct ClipKey { track: i32, kind: i32, source: i32, start: i64, length: i64 }
        let before = vec![
            ClipKey { track: 0, kind: 0, source: 1, start: 0, length: 384 },
            ClipKey { track: 0, kind: 0, source: 1, start: 384, length: 384 },
            ClipKey { track: 1, kind: 0, source: 2, start: 0, length: 384 },
            ClipKey { track: 2, kind: 0, source: 3, start: 0, length: 384 },
        ];
        // clip 1 dragged to track 3 and re-sorted to the end; then undone
        let moved = vec![
            before[0].clone(),
            before[2].clone(),
            before[3].clone(),
            ClipKey { track: 3, kind: 0, source: 1, start: 384, length: 384 },
        ];
        assert_eq!(remap(&moved, &[3], &before, false), vec![1]);
        assert_eq!(remap(&before, &[1], &moved, false), vec![3]);
    }

    #[test]
    fn restored_items_selected_when_requested() {
        // delete undone => more new items than gone: select what came back
        let before = vec![1, 2, 3];
        let after_delete = vec![1, 3];
        // undo delete (after_delete -> before) with select_restored
        let sel = remap(&after_delete, &[], &before, true);
        assert_eq!(sel, vec![1]); // the restored "2" at index 1
    }
}
