//! The Chord lane: chords over the song as blocks, and the time edits that keep them in step.
//! Port of `core/ChordLane.h` (the model and time commands).

use super::project::SongChord;

pub fn wrap12(n: i32) -> i32 {
    n.rem_euclid(12)
}

// The chord that holds `tick` (start <= tick < end), or -1.
pub fn index_at(list: &[SongChord], tick: i64) -> i32 {
    let at = list.partition_point(|c| c.start <= tick);
    if at == 0 {
        return -1;
    }
    let i = at - 1;
    if tick < list[i].end() { i as i32 } else { -1 }
}

pub fn index_of_uid(list: &[SongChord], uid: u64) -> i32 {
    list.iter().position(|c| c.uid == uid).map(|i| i as i32).unwrap_or(-1)
}

pub fn new_uid(list: &[SongChord]) -> u64 {
    list.iter().map(|c| c.uid).max().unwrap_or(0) + 1
}

// Sorted, no empty chord, no overlap, a uid on each, root / bass wrapped into 0..11 (bass = root becomes -1).
pub fn normalize(list: &mut Vec<SongChord>) {
    list.retain(|c| c.length > 0 && c.start >= 0);
    list.sort_by_key(|c| c.start);
    for i in 0..list.len().saturating_sub(1) {
        if list[i].end() > list[i + 1].start {
            list[i].length = list[i + 1].start - list[i].start;
        }
    }
    list.retain(|c| c.length > 0);
    for i in 0..list.len() {
        list[i].root = wrap12(list[i].root);
        list[i].quality = list[i].quality.clamp(0, 6);
        list[i].bass = if list[i].bass < 0 || wrap12(list[i].bass) == list[i].root { -1 } else { wrap12(list[i].bass) };
        let uid = list[i].uid;
        if uid == 0 || list.iter().filter(|o| o.uid == uid).count() > 1 {
            list[i].uid = new_uid(list);
        }
    }
}

// [from, to) leaves the lane's chords: what lies inside goes (one inside it is cut in two), nothing moves.
pub fn clear_range(list: &mut Vec<SongChord>, from: i64, to: i64) {
    if to <= from {
        return;
    }
    let mut out = Vec::new();
    for c in list.iter() {
        if c.end() <= from || c.start >= to {
            out.push(c.clone());
            continue;
        }
        if c.start < from {
            let mut left = c.clone();
            left.length = from - c.start;
            out.push(left);
        }
        if c.end() > to {
            let mut right = c.clone();
            right.start = to;
            right.length = c.end() - to;
            right.uid = 0; // (a new block)
            out.push(right);
        }
    }
    *list = out;
    normalize(list);
}

// Puts `chord` on the lane over [chord.start, chord.end()): what was there gives way. Its index.
pub fn put(list: &mut Vec<SongChord>, mut chord: SongChord) -> i32 {
    if chord.length <= 0 {
        return -1;
    }
    clear_range(list, chord.start, chord.end());
    chord.uid = new_uid(list);
    let uid = chord.uid;
    list.push(chord);
    normalize(list);
    index_of_uid(list, uid)
}

// `length` ticks open at `at`: chords from there on move right; one that holds `at` inside grows.
pub fn insert_time(list: &mut [SongChord], at: i64, length: i64) {
    if length <= 0 {
        return;
    }
    for c in list.iter_mut() {
        if c.start >= at {
            c.start += length;
        } else if c.end() > at {
            c.length += length;
        }
    }
}

// [from, to) leaves the arrangement: what of a chord lies inside goes, later ones move left.
pub fn delete_time(list: &mut Vec<SongChord>, from: i64, to: i64) {
    if to <= from {
        return;
    }
    let cut = to - from;
    for c in list.iter_mut() {
        let (start, end) = (c.start, c.end());
        let keep_start = if start < from { start } else if start < to { from } else { start - cut };
        let keep_end = if end <= from { end } else if end <= to { from } else { end - cut };
        c.start = keep_start;
        c.length = keep_end - keep_start;
    }
    list.retain(|c| c.length > 0);
    normalize(list); // (two chords that met at the cut stay two)
}

// The chords of [from, to), cut to it, starts counted from `from`.
pub fn piece(list: &[SongChord], from: i64, to: i64) -> Vec<SongChord> {
    let mut out = Vec::new();
    for c in list {
        let a = c.start.max(from);
        let b = c.end().min(to);
        if b <= a {
            continue;
        }
        let mut x = c.clone();
        x.start = a - from;
        x.length = b - a;
        x.uid = 0;
        out.push(x);
    }
    out
}

// Places a piece at `at` (the time is open already), over what is there.
pub fn paste_piece(list: &mut Vec<SongChord>, at: i64, part: &[SongChord]) {
    for c in part {
        let mut c = c.clone();
        c.start += at;
        put(list, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(start: i64, length: i64, root: i32) -> SongChord {
        SongChord { start, length, root, uid: 0, ..Default::default() }
    }

    #[test]
    fn the_lane_stays_sorted_and_whole() {
        let mut list = vec![];
        put(&mut list, chord(100, 50, 0));
        put(&mut list, chord(0, 50, 2));
        put(&mut list, chord(80, 100, 4)); // overlaps the first
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].start, list[0].length), (0, 50));
        assert_eq!((list[1].start, list[1].length), (80, 100));
        assert!(list.iter().all(|c| c.uid != 0));
        assert_eq!(index_at(&list, 90), 1);
        assert_eq!(index_at(&list, 60), -1);
        assert_eq!(index_at(&list, 10), 0);
        // a chord inside another is cut in two
        clear_range(&mut list, 100, 110);
        assert_eq!(list.len(), 3);
        assert_eq!(list[1].end(), 100);
        assert_eq!(list[2].start, 110);
    }

    #[test]
    fn time_moves_the_chords() {
        let mut list = vec![chord(0, 100, 0), chord(100, 100, 2)];
        insert_time(&mut list, 50, 25);
        assert_eq!((list[0].length, list[1].start), (125, 125));
        delete_time(&mut list, 0, 25);
        assert_eq!(list[0].start, 0);
        assert_eq!(list[0].length, 100);
        assert_eq!(list[1].start, 100);
        let part = piece(&list, 25, 75);
        assert_eq!(part.len(), 1);
        assert_eq!((part[0].start, part[0].length), (0, 50));
        assert_eq!(part[0].uid, 0);
        let mut target = vec![];
        paste_piece(&mut target, 200, &part);
        assert_eq!(target[0].start, 200);
        assert_ne!(target[0].uid, 0);
    }
}
