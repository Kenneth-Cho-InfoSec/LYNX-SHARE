//! Note conditions and cycles, and ratchets as notes. Port of `src/core/NoteConditions.h`.

use super::note::Note;
use super::noterepeat;

pub const MAX_CYCLE: i32 = 16;

pub const ALWAYS: u8 = 0;
pub const FIRST_PASS: u8 = 1;
pub const NOT_FIRST: u8 = 2;
pub const FILL: u8 = 3;
pub const NOT_FILL: u8 = 4;
pub const COUNT: u8 = 5;

// Does a note with a condition play on `pass` (0 = the first) of its loop, with Fill on or off?
pub fn plays(n: &Note, pass: i64, fill: bool) -> bool {
    match n.condition {
        FIRST_PASS => {
            if pass != 0 {
                return false;
            }
        }
        NOT_FIRST => {
            if pass == 0 {
                return false;
            }
        }
        FILL => {
            if !fill {
                return false;
            }
        }
        NOT_FILL => {
            if fill {
                return false;
            }
        }
        _ => {}
    }
    if n.cycle > 1 {
        let length = (n.cycle as i32).min(MAX_CYCLE) as i64;
        let i = ((pass % length) + length) % length;
        if ((n.cycle_mask as u32 >> i) & 1) == 0 {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preset {
    pub condition: u8,
    pub cycle: u8,
    pub mask: u16,
}

pub const MAX_PRESET_CYCLE: i32 = 8;
pub const PRESET_COUNT: i32 = 5 + (MAX_PRESET_CYCLE * (MAX_PRESET_CYCLE + 1)) / 2 - 1;

pub fn preset(index: i32) -> Preset {
    if index <= 0 {
        return Preset::default();
    }
    if index < 5 {
        return Preset { condition: index as u8, cycle: 0, mask: 0 };
    }
    let mut i = index - 5;
    for b in 2..=MAX_PRESET_CYCLE {
        if i < b {
            return Preset { condition: ALWAYS, cycle: b as u8, mask: 1u16 << i };
        }
        i -= b;
    }
    Preset::default()
}

// The preset a note's condition is, -1 = none.
pub fn preset_of(n: &Note) -> i32 {
    if !n.has_condition() {
        return 0;
    }
    for i in 1..PRESET_COUNT {
        let p = preset(i);
        let matches = if p.cycle > 1 {
            p.cycle == n.cycle && p.mask == (n.cycle_mask & ((1u16 << n.cycle) - 1))
        } else {
            n.cycle <= 1
        };
        if p.condition == n.condition && matches {
            return i;
        }
    }
    -1
}

pub fn apply(n: &mut Note, p: &Preset) {
    n.condition = p.condition;
    n.cycle = p.cycle;
    n.cycle_mask = if p.cycle > 1 { p.mask } else { 0 };
}

// "2:4", "2+4:4"; "" without a cycle.
pub fn cycle_text(cycle: i32, mask: u16) -> String {
    if cycle <= 1 {
        return String::new();
    }
    let mut passes = String::new();
    for i in 0..cycle.min(MAX_CYCLE) {
        if (mask >> i) & 1 != 0 {
            if !passes.is_empty() {
                passes.push('+');
            }
            passes.push_str(&(i + 1).to_string());
        }
    }
    format!("{}:{}", if passes.is_empty() { "-".to_string() } else { passes }, cycle)
}

// "2:4", "2+4:4", "1,3/4", "2 4 of 4" -> the cycle and its mask; false when it isn't one. "" = no cycle.
pub fn parse_cycle(text: &str, cycle: &mut u8, mask: &mut u16) -> bool {
    let mut numbers = Vec::new();
    let mut value: i32 = -1;
    let extended = format!("{text} ");
    for c in extended.chars() {
        if c.is_ascii_digit() {
            value = (if value < 0 { 0 } else { value * 10 }) + (c as i32 - '0' as i32);
        } else if value >= 0 {
            numbers.push(value);
            value = -1;
        }
        if value > 999 {
            return false;
        }
    }
    if numbers.is_empty() {
        if text.chars().any(|c| c != ' ' && c != '\t') {
            return false;
        }
        *cycle = 0;
        *mask = 0;
        return true;
    }
    if numbers.len() < 2 {
        return false;
    }
    let length = *numbers.last().unwrap();
    if !(2..=MAX_CYCLE).contains(&length) {
        return false;
    }
    let mut bits = 0u16;
    for &n in &numbers[..numbers.len() - 1] {
        if n < 1 || n > length {
            return false;
        }
        bits |= 1u16 << (n - 1);
    }
    *cycle = length as u8;
    *mask = bits;
    true
}

pub fn occurrence_name(condition: i32) -> &'static str {
    match condition as u8 {
        FIRST_PASS => "First pass",
        NOT_FIRST => "Not first",
        FILL => "Fill",
        NOT_FILL => "Not fill",
        _ => "Always",
    }
}

// The strikes a note plays as notes of their own (exports to formats without ratchets).
pub fn ratchet_notes(n: &Note) -> Vec<Note> {
    let mut out = Vec::new();
    let count = noterepeat::ratchet_count(n);
    if count <= 1 || n.length < count as i64 {
        out.push(n.clone());
        return out;
    }
    noterepeat::for_each_strike(
        n,
        n.start,
        n.length,
        |at, length, k| {
            let mut s = n.clone();
            s.start = at;
            s.length = length;
            s.velocity = noterepeat::strike_velocity(n.velocity, noterepeat::strike_gain(n, k, count));
            s.ratchets = 0;
            s.ratchet_velocity = 0.0;
            out.push(s);
        },
        4096,
        -1,
    );
    out
}

// The notes with every ratchet made a note of its own, sorted by start; `baked` counts them.
pub fn with_ratchets_as_notes(notes: &[Note], baked: Option<&mut i32>) -> Vec<Note> {
    let mut out = Vec::with_capacity(notes.len());
    let mut count = 0;
    for n in notes {
        if noterepeat::ratchet_count(n) > 1 && n.length >= noterepeat::ratchet_count(n) as i64 {
            count += 1;
            out.extend(ratchet_notes(n));
        } else {
            out.push(n.clone());
        }
    }
    if count > 0 {
        out.sort_by_key(|n| n.start);
    }
    if let Some(baked) = baked {
        *baked = count;
    }
    out
}

// FL's repeat rate that plays a note's ratchets exactly; 0 = none.
pub fn fl_rate_for(n: &Note) -> i32 {
    let count = noterepeat::ratchet_count(n);
    if count <= 1 || n.ratchet_velocity != 0.0 || n.length % count as i64 != 0 {
        return 0;
    }
    for rate in 1..=noterepeat::RATE_COUNT {
        if noterepeat::interval(rate) == n.length / count as i64 {
            return rate;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_and_cycles() {
        let mut n = Note::default();
        assert!(plays(&n, 0, false));
        n.condition = FIRST_PASS;
        assert!(plays(&n, 0, false) && !plays(&n, 1, false));
        n.condition = FILL;
        assert!(!plays(&n, 0, false) && plays(&n, 0, true));
        n.condition = NOT_FILL;
        assert!(plays(&n, 0, false) && !plays(&n, 0, true));
        n.condition = ALWAYS;
        n.cycle = 4;
        n.cycle_mask = 0b0101;
        assert!(plays(&n, 0, false) && !plays(&n, 1, false) && plays(&n, 4, false));
    }

    #[test]
    fn presets_and_cycle_text() {
        assert_eq!(preset(1).condition, FIRST_PASS);
        assert_eq!(preset(5), Preset { condition: ALWAYS, cycle: 2, mask: 1 });
        assert_eq!(preset(7), Preset { condition: ALWAYS, cycle: 3, mask: 1 });
        assert_eq!(preset(PRESET_COUNT - 1).cycle, 8);
        let mut n = Note { condition: ALWAYS, cycle: 4, cycle_mask: 0b0100, ..Default::default() };
        let p = preset_of(&n);
        assert!(p >= 0);
        assert_eq!(preset_of(&Note { cycle: 4, cycle_mask: 0b1010, ..Default::default() }), -1);
        let mut m = Note::default();
        apply(&mut m, &preset(p));
        assert_eq!((m.cycle, m.cycle_mask), (n.cycle, n.cycle_mask));
        assert_eq!(cycle_text(4, 0b1010), "2+4:4");
        assert_eq!(cycle_text(1, 0), "");
        let (mut c, mut mask) = (0u8, 0u16);
        assert!(parse_cycle("2+4:4", &mut c, &mut mask));
        assert_eq!((c, mask), (4, 0b1010));
        assert!(parse_cycle("", &mut c, &mut mask));
        assert_eq!(c, 0);
        assert!(!parse_cycle("9:17", &mut c, &mut mask));
        assert!(!parse_cycle("x", &mut c, &mut mask));
        assert_eq!(occurrence_name(FIRST_PASS as i32), "First pass");
    }

    #[test]
    fn ratchets_become_notes() {
        let n = Note { ratchets: 4, length: 100, ..Default::default() };
        assert_eq!(ratchet_notes(&n).len(), 4);
        let mut baked = 0;
        let out = with_ratchets_as_notes(&[n, Note::default()], Some(&mut baked));
        assert_eq!(baked, 1);
        assert_eq!(out.len(), 5);
        // a rate in FL's table plays them exactly
        let exact = Note { ratchets: 4, length: 4 * super::super::meter::PPQ as i64 / 2, ..Default::default() };
        assert_eq!(fl_rate_for(&exact), 4); // 1/8: half a beat per strike
    }
}
