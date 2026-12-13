//! The Chord lane: chords over the song as blocks, and the time edits that keep them in step.
//! Port of `core/ChordLane.h` (the model and time commands).

use super::channel::ChannelDef;
use super::project::SongChord;
use super::song::Song;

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

pub const FOLLOW_OFF: u8 = 0;
pub const FOLLOW_CHORD_TONES: u8 = 1;
pub const FOLLOW_BASS: u8 = 2;

// The triad of a quality, above the root (core/ScaleKeys.h's qualityIntervals).
pub fn quality_mask(quality: i32) -> i32 {
    match quality {
        1 => (1 << 0) | (1 << 3) | (1 << 7),
        2 => (1 << 0) | (1 << 4) | (1 << 8),
        3 => (1 << 0) | (1 << 3) | (1 << 6),
        4 => (1 << 0) | (1 << 2) | (1 << 7),
        5 => (1 << 0) | (1 << 5) | (1 << 7),
        6 => (1 << 0) | (1 << 7),
        _ => (1 << 0) | (1 << 4) | (1 << 7),
    }
}

// The chord's pitch classes as a 12-bit mask (bit 0 = C); the bass note is one of them.
pub fn pitch_classes(c: &SongChord) -> i32 {
    let mut rel = quality_mask(c.quality);
    for &e in &c.extensions {
        if e > 0 {
            rel |= 1 << (e % 12);
        }
    }
    let mut mask = 0;
    for i in 0..12 {
        if rel & (1 << i) != 0 {
            mask |= 1 << wrap12(c.root + i);
        }
    }
    if c.bass >= 0 {
        mask |= 1 << wrap12(c.bass);
    }
    mask
}

// `key` moved onto `chord` as `mode` asks (the octave it is in is kept as far as the nearest note allows).
pub fn follow(key: i32, chord: &SongChord, mode: u8) -> i32 {
    if mode == FOLLOW_OFF {
        return key;
    }
    let mask = if mode == FOLLOW_BASS {
        1 << wrap12(if chord.bass >= 0 { chord.bass } else { chord.root })
    } else {
        pitch_classes(chord)
    };
    if mask == 0 {
        return key;
    }
    for d in 0..=6 {
        if key - d >= 0 && mask & (1 << wrap12(key - d)) != 0 {
            return key - d;
        }
        if key + d <= 127 && mask & (1 << wrap12(key + d)) != 0 {
            return key + d;
        }
    }
    key
}

// The key a note of `channel` plays at song tick `tick`: moved onto the chord there when the channel follows the lane.
pub fn played_key(song: &Song, channel: Option<&ChannelDef>, key: i32, tick: i64) -> i32 {
    let Some(channel) = channel else { return key };
    if channel.follow_chords == FOLLOW_OFF {
        return key;
    }
    let list = song.chords_ref();
    let i = index_at(list, tick);
    if i < 0 {
        return key;
    }
    follow(key, &list[i as usize], channel.follow_chords).clamp(0, 127)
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
    fn following_the_chords_moves_notes_onto_them() {
        let f = chord(0, 100, 5); // F major
        assert_eq!(pitch_classes(&SongChord { quality: 0, extensions: vec![10], ..f.clone() }), (1 << 5) | (1 << 9) | (1 << 0) | (1 << 3));
        // the nearest chord tone (a tie goes down)
        assert_eq!(follow(64, &f, FOLLOW_CHORD_TONES), 65);
        assert_eq!(follow(62, &f, FOLLOW_CHORD_TONES), 60);
        assert_eq!(follow(67, &f, FOLLOW_CHORD_TONES), 65);
        assert_eq!(follow(69, &f, FOLLOW_CHORD_TONES), 69);
        // bass: the nearest bass note
        assert_eq!(follow(64, &f, FOLLOW_BASS), 65);
        assert_eq!(follow(59, &f, FOLLOW_BASS), 53);
        assert_eq!(follow(64, &f, FOLLOW_OFF), 64);
        let f_over_a = SongChord { bass: 9, ..f.clone() };
        assert_eq!(follow(60, &f_over_a, FOLLOW_BASS), 57);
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
