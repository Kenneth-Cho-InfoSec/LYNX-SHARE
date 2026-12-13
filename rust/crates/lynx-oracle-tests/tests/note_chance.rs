//! Translation of `tests/NoteChance187cTests.inc`: the velocity range's distribution, probability groups and
//! the reproducibility of the draws, against the public `plays` / `realised` API.
//! Skipped C++ cases: the .als round trips (the ALS exporter/importer is a different module), the render test
//! (needs RackRenderer) and `nc187c_group_tools` (`notetools` is not ported).

use lynx_core::song::notechance::{context, plays, realised, Roll};
use lynx_core::song::Note;

fn roll<'a>(notes: &'a [Note], index: usize, seed: u32) -> Roll<'a> {
    Roll::new(context(seed, 0, 0), &notes[index], notes, index)
}

fn plays_pass(notes: &[Note], index: usize, seed: u32, pass: i64) -> Option<f32> {
    let mut v = 0.0;
    plays(&roll(notes, index, seed), pass, &mut v).then_some(v)
}

#[test]
fn nc187c_velocity_range_is_even_between_velocity_and_velocity_plus_range() {
    const PASSES: i64 = 10000;
    // Live's manual: +20 on velocity 60 plays between 60 and 80; a negative range goes down
    for range in [20.0f32 / 127.0, -30.0 / 127.0] {
        let notes = [Note { velocity: 60.0 / 127.0, chance: 1.0, velocity_range: range, ..Default::default() }];
        let mut sum = 0.0;
        let (mut lo, mut hi) = (2.0f64, -1.0f64);
        let mut quarter = [0i32; 4];
        let mut count = 0;
        for pass in 0..PASSES {
            let v = plays_pass(&notes, 0, 99, pass).expect("chance 1 plays");
            count += 1;
            sum += v as f64;
            lo = lo.min(v as f64);
            hi = hi.max(v as f64);
            let u = ((v as f64) - 60.0 / 127.0) / range as f64;
            quarter[((u * 4.0) as i32).clamp(0, 3) as usize] += 1;
        }
        assert_eq!(count, PASSES);
        let mean = sum / PASSES as f64;
        let expected = 60.0 / 127.0 + range as f64 * 0.5;
        assert!((mean - expected).abs() < 0.01 * range.abs() as f64 + 0.002, "{range}: mean {mean} expected {expected}");
        assert!(lo.min(hi) >= (60.0f64.min(60.0 + range as f64 * 127.0)) / 127.0 - 1e-6);
        assert!(lo.max(hi) <= (60.0f64.max(60.0 + range as f64 * 127.0)) / 127.0 + 1e-6);
        let sigma = (PASSES as f64 * 0.25 * 0.75).sqrt();
        for q in quarter {
            assert!((q as f64 - PASSES as f64 / 4.0).abs() < 4.0 * sigma, "{range}: quarter {q}");
        }
    }
    // never below Live's lowest velocity (1) nor above 127
    let notes = [
        Note { velocity: 5.0 / 127.0, chance: 1.0, velocity_range: -1.0, ..Default::default() },
        Note { velocity: 120.0 / 127.0, chance: 1.0, velocity_range: 1.0, ..Default::default() },
    ];
    for index in 0..2 {
        for pass in 0..500 {
            let v = plays_pass(&notes, index, 0, pass).expect("chance 1 plays");
            assert!((1.0 / 127.0 - 1e-6..=1.0).contains(&v), "{v}");
        }
    }
}

#[test]
fn nc187c_probability_groups_play_all_and_play_one() {
    const PASSES: i64 = 10000;
    // Play all, chance 0.5: each pass plays the three notes or none
    {
        let notes: Vec<Note> = (0..3).map(|_| Note { chance: 0.5, chance_group: 1, ..Default::default() }).collect();
        let mut all = 0;
        let mut mixed = 0;
        for pass in 0..PASSES {
            let played: Vec<bool> = (0..3).map(|i| plays_pass(&notes, i, 7, pass).is_some()).collect();
            let n = played.iter().filter(|&&p| p).count();
            if n == 3 {
                all += 1;
            } else if n != 0 {
                mixed += 1;
            }
        }
        assert_eq!(mixed, 0);
        let sigma = (PASSES as f64 * 0.25).sqrt();
        assert!((all as f64 - PASSES as f64 / 2.0).abs() < 4.0 * sigma, "{all}");
    }
    // Play one, chance 1: exactly one note a pass, each a third of the time; another group and a free note beside it
    {
        let mut notes: Vec<Note> = (0..6).map(|_| Note { chance: 1.0, ..Default::default() }).collect();
        for n in &mut notes[0..3] {
            n.chance_group = 1;
            n.chance_one = true;
        }
        for n in &mut notes[3..5] {
            n.chance_group = 2;
            n.chance_one = true;
        }
        let mut by_key = [0i32; 6];
        let mut exactly_one = true;
        for pass in 0..PASSES {
            let played: Vec<bool> = (0..6).map(|i| plays_pass(&notes, i, 7, pass).is_some()).collect();
            for (i, &p) in played.iter().enumerate() {
                if p {
                    by_key[i] += 1;
                }
            }
            let g1 = played[0..3].iter().filter(|&&p| p).count();
            let g2 = played[3..5].iter().filter(|&&p| p).count();
            exactly_one = exactly_one && g1 == 1 && g2 == 1 && played[5];
        }
        assert!(exactly_one);
        let third = (PASSES as f64 * (1.0 / 3.0) * (2.0 / 3.0)).sqrt();
        for k in &by_key[0..3] {
            assert!((*k as f64 - PASSES as f64 / 3.0).abs() < 4.0 * third, "{k}");
        }
        let half = (PASSES as f64 * 0.25).sqrt();
        for k in &by_key[3..5] {
            assert!((*k as f64 - PASSES as f64 / 2.0).abs() < 4.0 * half, "{k}");
        }
    }
}

#[test]
fn nc187c_draws_are_reproducible_and_seeded() {
    let notes = [
        Note { start: 0, key: 60, velocity: 0.5, chance: 0.5, velocity_range: 0.2, ..Default::default() },
        Note { start: 192, key: 62, velocity: 0.6, chance: 0.3, ..Default::default() },
        Note { start: 576, key: 64, velocity: 0.4, chance: 0.7, velocity_range: -0.1, ..Default::default() },
    ];
    let draws = |notes: &[Note], seed: u32| -> Vec<Vec<Option<f32>>> {
        (0..64).map(|pass| (0..notes.len()).map(|i| plays_pass(notes, i, seed, pass)).collect()).collect()
    };
    let a = draws(&notes, 2026);
    assert_eq!(draws(&notes, 2026), a); // the draw belongs to the pass, not to the block
    assert_ne!(draws(&notes, 2027), a); // another seed plays otherwise
    // an edit to one note leaves the others' draws alone
    let mut edited = notes.clone();
    edited[2].velocity = 0.9;
    let b = draws(&edited, 2026);
    for pass in 0..64 {
        assert_eq!(a[pass][0].is_some(), b[pass][0].is_some());
        assert_eq!(a[pass][1].is_some(), b[pass][1].is_some());
    }
    // the realised notes (MIDI export): the first pass as it plays, without draws left on them
    let real = realised(&notes, 2026, 0, 0);
    assert!(real.len() <= notes.len());
    assert!(real.iter().all(|n| !n.has_chance()));
    assert_eq!(realised(&notes, 2026, 0, 0).len(), real.len());
}
