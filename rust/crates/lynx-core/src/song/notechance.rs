//! Note Chance, Velocity Range and probability groups. Port of `src/core/NoteChance.h`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::note::Note;
use super::noteconditions;
use super::noterepeat;

pub fn mix(x: u64) -> u64 {
    let mut x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

// [0, 1) from a hash.
pub fn unit(h: u64) -> f64 {
    (h >> 11) as f64 * (1.0 / 9007199254740992.0)
}

// The place a note plays from: the seed, the clip (or 0 for the pattern itself) and its pass.
pub fn context(seed: u32, clip: u64, pass: i64) -> u64 {
    mix((seed as u64).wrapping_mul(0x0000_0100_0000_01B3) ^ mix(clip) ^ mix((pass as u64).wrapping_add(0x51ED27)))
}

// One note in a context: everything a draw needs.
#[derive(Clone, Copy)]
pub struct Roll<'a> {
    pub place: u64,
    pub note: &'a Note,
    pub notes: &'a [Note],
    pub index: usize,
    pub pass_base: i64,
    pub pass_stride: i64,
    pub fill: bool,
    pub gain: f32,
}

impl<'a> Roll<'a> {
    pub fn new(place: u64, note: &'a Note, notes: &'a [Note], index: usize) -> Self {
        Self { place, note, notes, index, pass_base: 0, pass_stride: 1, fill: false, gain: 1.0 }
    }
}

static FILL_SWITCH: AtomicBool = AtomicBool::new(false);

pub fn fill_switch() -> bool {
    FILL_SWITCH.load(Ordering::Relaxed)
}
pub fn set_fill_switch(on: bool) {
    FILL_SWITCH.store(on, Ordering::Relaxed);
}

pub fn rolls(n: &Note) -> bool {
    n.has_chance() || n.has_condition()
}

pub fn note_identity(n: &Note) -> u64 {
    ((n.channel as u32 as u64) << 40) ^ (((n.key & 0xFF) as u64) << 32) ^ (n.start as u64)
}

// The member rank of notes[index] in its group and the group's size.
pub fn group_rank(notes: &[Note], index: usize, rank: &mut i32, count: &mut i32) {
    *rank = 0;
    *count = 0;
    let g = notes[index].chance_group;
    for (i, n) in notes.iter().enumerate() {
        if n.chance_group == g {
            if i < index {
                *rank += 1;
            }
            *count += 1;
        }
    }
}

// Does occurrence `pass` of the note play, and at which velocity?
pub fn plays(r: &Roll, pass: i64, velocity: &mut f32) -> bool {
    let n = r.note;
    *velocity = noterepeat::strike_velocity(n.velocity, r.gain);
    if n.has_condition() && !noteconditions::plays(n, r.pass_base + pass * r.pass_stride, r.fill) {
        return false;
    }
    if !n.has_chance() {
        return true;
    }
    let occurrence = mix(r.place ^ mix((pass as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93)));
    if n.chance_group > 0 {
        let group = mix(occurrence ^ (0xC0FFEEu64.wrapping_add(n.chance_group as u64)));
        if unit(group) >= n.chance as f64 {
            return false;
        }
        if n.chance_one && r.index < r.notes.len() {
            let (mut rank, mut count) = (0, 1);
            group_rank(r.notes, r.index, &mut rank, &mut count);
            if count > 1 && (mix(group ^ 0x0E0E0E) % count as u64) != rank as u64 {
                return false;
            }
        }
    } else if n.chance < 1.0 && unit(mix(occurrence ^ note_identity(n))) >= n.chance as f64 {
        return false;
    }
    if n.velocity_range != 0.0 {
        let u = unit(mix(occurrence ^ note_identity(n) ^ 0x7E1D3A));
        *velocity = noterepeat::strike_velocity(
            ((n.velocity as f64 + n.velocity_range as f64 * u) as f32).clamp(1.0 / 127.0, 1.0),
            r.gain,
        );
    }
    true
}

// The notes of a pattern as its first pass plays them.
pub fn realised(notes: &[Note], seed: u32, clip: u64, pass: i64) -> Vec<Note> {
    let mut out = Vec::with_capacity(notes.len());
    let place = context(seed, clip, 0);
    let mut ratcheted = false;
    for (i, n) in notes.iter().enumerate() {
        let mut v = 0.0;
        if !plays(&Roll::new(place, n, notes, i), pass, &mut v) {
            continue;
        }
        let mut n = n.clone();
        n.velocity = v;
        n.chance = 1.0;
        n.velocity_range = 0.0;
        n.chance_group = 0;
        n.chance_one = false;
        n.condition = noteconditions::ALWAYS;
        n.cycle = 0;
        n.cycle_mask = 0;
        ratcheted = ratcheted || n.has_ratchets();
        out.push(n);
    }
    if ratcheted { noteconditions::with_ratchets_as_notes(&out, None) } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roll<'a>(notes: &'a [Note], index: usize) -> Roll<'a> {
        Roll::new(context(7, 0, 0), &notes[index], notes, index)
    }

    #[test]
    fn hash_is_reproducible_and_seeded() {
        assert_eq!(context(7, 0, 0), context(7, 0, 0));
        assert_ne!(context(7, 0, 0), context(8, 0, 0));
        let u = unit(mix(123));
        assert!((0.0..1.0).contains(&u));
    }

    #[test]
    fn chance_statistics() {
        for p in [0.3f32, 0.5, 0.9] {
            let notes = [Note { chance: p, ..Default::default() }];
            let mut played = 0;
            for pass in 0..10000 {
                let mut v = 0.0;
                if plays(&roll(&notes, 0), pass, &mut v) {
                    played += 1;
                }
            }
            let sigma = (10000.0 * p as f64 * (1.0 - p as f64)).sqrt();
            assert!((played as f64 - 10000.0 * p as f64).abs() < 4.0 * sigma, "{p}: {played}");
        }
        let never = [Note { chance: 0.0, ..Default::default() }];
        let always = [Note { chance: 1.0, ..Default::default() }];
        assert!((0..100).all(|pass| {
            let mut v = 0.0;
            !plays(&roll(&never, 0), pass, &mut v) && plays(&roll(&always, 0), pass, &mut v)
        }));
    }

    #[test]
    fn velocity_range_stays_in_bounds() {
        let notes = [Note { velocity: 60.0 / 127.0, velocity_range: 20.0 / 127.0, ..Default::default() }];
        let mut sum = 0.0;
        for pass in 0..10000 {
            let mut v = 0.0;
            assert!(plays(&roll(&notes, 0), pass, &mut v));
            assert!((60.0 / 127.0..=80.0 / 127.0).contains(&v));
            sum += v as f64;
        }
        let mean = sum / 10000.0;
        assert!((mean - (60.0 + 10.0) as f64 / 127.0).abs() < 0.01);
        let low = [Note { velocity: 5.0 / 127.0, velocity_range: -1.0, ..Default::default() }];
        for pass in 0..1000 {
            let mut v = 0.0;
            plays(&roll(&low, 0), pass, &mut v);
            assert!(v >= 1.0 / 127.0 - 1e-6 && v <= 1.0);
        }
    }

    #[test]
    fn groups_play_all_or_one() {
        let notes: Vec<Note> =
            (0..3).map(|i| Note { chance: 0.5, chance_group: 1, ..Default::default() }).collect();
        for pass in 0..1000 {
            let got: Vec<bool> = (0..3)
                .map(|i| {
                    let mut v = 0.0;
                    plays(&roll(&notes, i), pass, &mut v)
                })
                .collect();
            assert!(got.iter().all(|&x| x == got[0]));
        }
        let one: Vec<Note> =
            (0..3).map(|i| Note { chance: 1.0, chance_group: 2, chance_one: true, ..Default::default() }).collect();
        for pass in 0..1000 {
            let got = (0..3)
                .filter(|&i| {
                    let mut v = 0.0;
                    plays(&roll(&one, i), pass, &mut v)
                })
                .count();
            assert_eq!(got, 1);
        }
    }

    #[test]
    fn conditions_see_the_pass() {
        let notes = [Note { condition: noteconditions::FIRST_PASS, ..Default::default() }];
        let mut v = 0.0;
        assert!(plays(&roll(&notes, 0), 0, &mut v));
        assert!(!plays(&roll(&notes, 0), 1, &mut v));
        let mut r = roll(&notes, 0);
        r.pass_base = 5;
        assert!(!plays(&r, 0, &mut v));
    }

    #[test]
    fn realised_clears_the_draw_fields() {
        let notes = [
            Note { chance: 0.5, velocity_range: 0.1, condition: noteconditions::FIRST_PASS, ..Default::default() },
            Note { ratchets: 2, length: 100, ..Default::default() },
        ];
        let out = realised(&notes, 1, 0, 0);
        assert!(out.iter().all(|n| n.chance == 1.0 && n.velocity_range == 0.0 && n.cycle == 0));
    }
}
