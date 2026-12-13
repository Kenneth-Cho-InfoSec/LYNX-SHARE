//! FL's note repeat and LYNX's ratchets. Port of `src/core/NoteRepeat.h`.

use super::meter::PPQ;
use super::note::Note;

pub const RATE_COUNT: i32 = 14;

// FL's rate names, as its hint bar shows them (index 0 = no repeat).
pub fn rate_name(index: i32) -> &'static str {
    const NAMES: [&str; 15] = [
        "No repeat",
        "1/4 (Beat)",
        "1/8 dotted",
        "1/4 triplet",
        "1/8",
        "1/16 dotted",
        "1/8 triplet",
        "1/16 (Step)",
        "1/32 dotted",
        "1/16 triplet",
        "1/32 (Half step)",
        "1/64 dotted",
        "1/32 triplet",
        "1/64 (Quarter step)",
        "1/64 triplet",
    ];
    if (0..=RATE_COUNT).contains(&index) {
        NAMES[index as usize]
    } else {
        ""
    }
}

// The time between two strikes, in LYNX ticks: 0 for no repeat.
pub fn interval(index: i32) -> i64 {
    const TICKS_960: [i64; 14] = [960, 720, 640, 480, 360, 320, 240, 180, 160, 120, 90, 80, 60, 40];
    if (1..=RATE_COUNT).contains(&index) {
        PPQ as i64 * TICKS_960[(index - 1) as usize] / 960
    } else {
        0
    }
}

pub const MAX_RATCHETS: i32 = 8;

pub fn ratchet_count(note: &Note) -> i32 {
    if note.repeat == 0 && note.ratchets > 1 {
        note.ratchets.min(MAX_RATCHETS)
    } else {
        1
    }
}

// The strikes of a note that plays from `start` for `length` ticks. `full` = the note's whole played
// length for ratchets (-1 = `length`).
pub fn for_each_strike<F: FnMut(i64, i64, i32)>(
    note: &Note,
    start: i64,
    length: i64,
    mut strike: F,
    max_strikes: i32,
    full: i64,
) {
    let step = interval(note.repeat);
    if step <= 0 || length <= step {
        let n = ratchet_count(note);
        if n > 1 {
            let whole = if full > 0 { full.max(length) } else { length };
            if whole >= n as i64 {
                for k in 0..n {
                    let from = start + whole * k as i64 / n as i64;
                    if from >= start + length {
                        break;
                    }
                    let to = (start + whole * (k as i64 + 1) / n as i64).min(start + length);
                    strike(from, (to - from).max(1), k);
                }
                return;
            }
        }
        strike(start, length, 0);
        return;
    }
    let mut k = 0;
    let mut t = 0;
    while t < length && k < max_strikes {
        strike(start + t, step.min(length - t), k);
        t += step;
        k += 1;
    }
}

pub fn strike_count(note: &Note, length: i64) -> i32 {
    let step = interval(note.repeat);
    if step <= 0 || length <= step {
        return if length >= ratchet_count(note) as i64 { ratchet_count(note) } else { 1 };
    }
    ((length + step - 1) / step).min(4096) as i32
}

// Strike k's velocity factor of `count` strikes.
pub fn strike_gain(note: &Note, k: i32, count: i32) -> f32 {
    if note.ratchet_velocity == 0.0 || count <= 1 || k <= 0 {
        return 1.0;
    }
    1.0 + note.ratchet_velocity * k.min(count - 1) as f32 / (count - 1) as f32
}

pub fn strike_velocity(velocity: f32, gain: f32) -> f32 {
    if gain == 1.0 { velocity } else { (velocity * gain).clamp(1.0 / 127.0, 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_names_and_intervals() {
        assert_eq!(rate_name(0), "No repeat");
        assert_eq!(rate_name(1), "1/4 (Beat)");
        assert_eq!(rate_name(14), "1/64 triplet");
        assert_eq!(rate_name(15), "");
        assert_eq!(interval(0), 0);
        assert_eq!(interval(1), PPQ as i64);
        assert_eq!(interval(7), PPQ as i64 * 240 / 960);
    }

    #[test]
    fn strikes_follow_the_rate() {
        let note = Note { repeat: 4, length: 4 * PPQ as i64, ..Default::default() };
        let mut got = Vec::new();
        for_each_strike(&note, 0, 4 * PPQ as i64, |at, len, k| got.push((at, len, k)), 4096, -1);
        assert_eq!(got.len(), 8); // 1/8 over four beats
        assert_eq!(got[0], (0, PPQ as i64 / 2, 0));
        assert_eq!(strike_count(&note, 4 * PPQ as i64), 8);
    }

    #[test]
    fn ratchets_split_the_length() {
        let note = Note { ratchets: 4, length: 100, ..Default::default() };
        assert_eq!(ratchet_count(&note), 4);
        let mut got = Vec::new();
        for_each_strike(&note, 10, 100, |at, len, k| got.push((at, len, k)), 4096, -1);
        assert_eq!(got.len(), 4);
        assert_eq!(got[0], (10, 25, 0));
        assert_eq!(got[3], (85, 25, 3));
        // a ratchet count above FL's eight is cut
        let many = Note { ratchets: 20, ..Default::default() };
        assert_eq!(ratchet_count(&many), MAX_RATCHETS);
    }

    #[test]
    fn velocity_bend() {
        let note = Note { ratchet_velocity: 0.5, ..Default::default() };
        assert_eq!(strike_gain(&note, 0, 3), 1.0);
        assert_eq!(strike_gain(&note, 2, 3), 1.5);
        assert_eq!(strike_velocity(0.8, 1.0), 0.8);
        assert_eq!(strike_velocity(0.0, 2.0), 1.0 / 127.0);
        assert_eq!(strike_velocity(0.8, 3.0), 1.0);
    }
}
