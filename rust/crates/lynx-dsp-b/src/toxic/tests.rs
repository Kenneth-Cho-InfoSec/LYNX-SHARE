//! Toxic tests: state parsing plus deterministic golden vectors captured from the C++ engine.

use super::*;

#[test]
fn default_state_parses() {
    let s = default_state();
    let p = parse_state(&s).expect("the default state parses");
    assert_eq!(p.p[1], 0.0);
    assert_eq!(wave_of(&p, 0), 1); // sine
    assert!(!needs_dll(&p));
    assert_eq!(param_offset(&s, 0), PARAMS_AT as i32);
    assert_eq!(param_offset(&s, PARAM_COUNT as i32), -1);
    assert!(parse_state(b"").is_none());
}

#[test]
fn params_table_is_sorted_and_has_the_wheels() {
    let t = toxic_params();
    assert!(t.windows(2).all(|w| w[0].index < w[1].index));
    assert!(find_engine_param(t, 306).is_some());
    assert_eq!(step_text(-26), "---");
    assert_eq!(step_text(-25), "SUS");
    assert_eq!(step_text(7), "7");
    assert_eq!(mod_source_name(2), "LFO 1");
    assert_eq!(mod_source_name(9), "CC 2");
}

// --------------------------------------------------------------------------------------------- golden vectors
// Captured from the C++ engine (src/core/Toxic.cpp) built in this tree: FNV-1a 64 over the little-endian bit
// patterns of the interleaved output, the first 16 samples and the per-channel RMS.

fn put(st: &mut [u8], i: usize, v: f32) {
    let at = param_offset(st, i as i32);
    assert!(at >= 0, "parameter {i} is in the state");
    st[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
}

fn fnv(y: &[f32]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for fv in y {
        let u = fv.to_bits();
        for b in 0..4 {
            h ^= ((u >> (8 * b)) & 0xff) as u64;
            h = h.wrapping_mul(1099511628211);
        }
    }
    h
}

fn rms(y: &[f32], len: usize, right: bool) -> f64 {
    let mut e = 0.0f64;
    let mut i = if right { 1 } else { 0 };
    while i < y.len() {
        e += y[i] as f64 * y[i] as f64;
        i += 2;
    }
    (e / len as f64).sqrt()
}

fn note(start: i32, key: i32, ivol: f64, fvol: f64, fpan: f64, pofs: f64, release: i32) -> RefNote {
    RefNote { start, key, init_vol: ivol, final_vol: fvol, final_pan: fpan, pitch_cents: pofs, release }
}

#[allow(clippy::too_many_arguments)]
fn check(name: &str, st: &[u8], notes: &[RefNote], sr: f64, len: i32, effects: bool, hash: u64, first: &[u32], rl: f64, rr: f64) {
    let y = render_reference(st, notes, sr, len, "", 512, 125.0, 0, effects);
    assert_eq!(y.len(), 2 * len as usize, "{name}: length");
    let got = fnv(&y);
    assert_eq!(got, hash, "{name}: output hash {got:016x} != golden {hash:016x}");
    let bits: Vec<u32> = y.iter().take(first.len()).map(|v| v.to_bits()).collect();
    assert_eq!(bits, first, "{name}: first samples");
    assert!((rms(&y, len as usize, false) - rl).abs() < 1e-9, "{name}: left RMS");
    assert!((rms(&y, len as usize, true) - rr).abs() < 1e-9, "{name}: right RMS");
}

const FIRST_DEFAULT: [u32; 16] = [
    0x00000000, 0x00000000, 0xb40b1681, 0xb40b1681, 0xb58cfe47, 0xb58cfe47, 0xb6715e98, 0xb6715e98, 0xb710ee2a, 0xb710ee2a,
    0xb78f39ac, 0xb78f39ac, 0xb7fa2165, 0xb7fa2165, 0xb8487609, 0xb8487609,
];

#[test]
fn golden_default_c4() {
    let st = default_state();
    check(
        "t_default_c4",
        &st,
        &[note(0, 60, 0.8, 1.0, 0.0, 0.0, -1)],
        44100.0,
        4096,
        true,
        0x02186f10430f2403,
        &FIRST_DEFAULT,
        0.088464512093687067,
        0.088464512093687067,
    );
}

#[test]
fn golden_chord_release() {
    let st = default_state();
    check(
        "t_chord_release",
        &st,
        &[note(0, 60, 0.8, 1.0, 0.0, 0.0, 3000), note(500, 67, 0.6, 0.9, -0.3, 0.0, 4000)],
        44100.0,
        8192,
        true,
        0xb2605d20ad609a78,
        &FIRST_DEFAULT,
        0.07852750217942743,
        0.064487676182663364,
    );
}

fn edited_state() -> Vec<u8> {
    let mut st = default_state();
    put(&mut st, 302, 3.0); // unison voices
    put(&mut st, 15, 0.7); // cutoff
    put(&mut st, 16, 0.5); // resonance
    put(&mut st, 109, 0.5); // FM 1 to 1
    put(&mut st, 31, 0.6); // osc 1 coarse
    put(&mut st, 227, 1.0); // EQ on
    put(&mut st, 236, 1.0); // fx 1 on
    put(&mut st, 314, 1.0); // slot 1 type chorus
    put(&mut st, 42, 0.5); // chorus wet
    st
}

#[test]
fn golden_edit_fx() {
    let st = edited_state();
    check(
        "t_edit_fx",
        &st,
        &[note(0, 60, 0.8, 1.0, 0.0, 0.0, 4000), note(2000, 64, 0.7, 0.8, 0.2, 0.0, -1)],
        44100.0,
        8192,
        true,
        0x4402b4ffc1d266b2,
        &[0x00000000, 0x00000000, 0xb45a1c31, 0xb45a1c31, 0xb5ddcb14, 0xb5ddcb14, 0xb6be1c06, 0xb6be1c06, 0xb764ba2b, 0xb764ba2b, 0xb7e29564, 0xb7e29564, 0xb8467725, 0xb8467725, 0xb89fa3d4, 0xb89fa3d4],
        0.16960958377630947,
        0.18793627655690226,
    );
}

#[test]
fn golden_voices_only() {
    let st = edited_state();
    check(
        "t_voices_only",
        &st,
        &[note(0, 60, 0.8, 1.0, 0.0, 0.0, 4000), note(2000, 64, 0.7, 0.8, 0.2, 0.0, -1)],
        44100.0,
        8192,
        false,
        0x354a8f9fc1e18915,
        &[0x00000000, 0x00000000, 0xb45a1c31, 0xb45a1c31, 0xb5ddcb14, 0xb5ddcb14, 0xb6be1c05, 0xb6be1c05, 0xb764ba2c, 0xb764ba2c, 0xb7e29567, 0xb7e29567, 0xb8467727, 0xb8467727, 0xb89fa3d7, 0xb89fa3d7],
        0.15479818404103504,
        0.18158438334021376,
    );
}

#[test]
fn golden_48k() {
    let st = default_state();
    check(
        "t_48k",
        &st,
        &[note(0, 57, 0.9, 1.0, 0.0, 0.0, -1)],
        48000.0,
        2048,
        true,
        0xc7d94cc1f609fca7,
        &[0x00000000, 0x00000000, 0xb3f7b5d7, 0xb3f7b5d7, 0xb57b3e6c, 0xb57b3e6c, 0xb657350b, 0xb657350b, 0xb7015509, 0xb7015509, 0xb77fe142, 0xb77fe142, 0xb7dfb264, 0xb7dfb264, 0xb83383ae, 0xb83383ae],
        0.091785363911216666,
        0.091785363911216666,
    );
}

#[test]
fn golden_sequencer() {
    let mut st = default_state();
    put(&mut st, 157, 1.0); // seq play
    put(&mut st, 162, 0.25);
    for i in 0..8 {
        put(&mut st, 163 + i, 0.5 + 0.04 * i as f32);
    }
    check(
        "t_seq",
        &st,
        &[note(0, 60, 0.8, 1.0, 0.0, 0.0, -1), note(100, 64, 0.8, 1.0, 0.0, 0.0, -1), note(200, 67, 0.8, 1.0, 0.0, 0.0, -1)],
        44100.0,
        8192,
        true,
        0xba35db24a4856293,
        &[0x00000000, 0x00000000, 0xb40b1681, 0xb40b1681, 0xb58cff9c, 0xb58cff9c, 0xb671656f, 0xb671656f, 0xb710f667, 0xb710f667, 0xb78f4748, 0xb78f4748, 0xb7fa4532, 0xb7fa4532, 0xb8489e6a, 0xb8489e6a],
        0.088965795733161865,
        0.088965795733161865,
    );
}

