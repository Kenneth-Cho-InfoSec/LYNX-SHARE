//! Morphine tests: state parsing plus deterministic golden vectors captured from the C++ engine.

use super::*;

const DEFAULT_STATE: &[u8] = include_bytes!("../../tests/data/morphine_default.bin");

#[test]
fn state_parsing_round_trip() {
    // no state at all
    assert!(parse_state(b"").is_none());
    assert!(parse_state(b"SSLF").is_none());
    let p = parse_state(DEFAULT_STATE).expect("the bank's default Morphine state parses");
    assert!(!p.gens[0].zones.is_empty());
    assert_eq!(param_offset(DEFAULT_STATE, 0), p.global_offset);
    assert_eq!(param_offset(DEFAULT_STATE, 40), -1);
    assert_eq!(param_offset(DEFAULT_STATE, -1), -1);
}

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
fn check(
    name: &str,
    st: &[u8],
    notes: &[RefNote],
    sr: f64,
    len: i32,
    rate_change: bool,
    hash: u64,
    first: &[u32],
    rl: f64,
    rr: f64,
) {
    let y = render_reference(st, notes, sr, len, "", 512, 120.0, rate_change);
    assert_eq!(y.len(), 2 * len as usize, "{name}: length");
    let got = fnv(&y);
    assert_eq!(got, hash, "{name}: output hash {got:016x} != golden {hash:016x}");
    let bits: Vec<u32> = y.iter().take(first.len()).map(|v| v.to_bits()).collect();
    assert_eq!(bits, first, "{name}: first samples");
    assert!((rms(&y, len as usize, false) - rl).abs() < 1e-9, "{name}: left RMS");
    assert!((rms(&y, len as usize, true) - rr).abs() < 1e-9, "{name}: right RMS");
}

#[test]
fn golden_default_c4() {
    check(
        "m_default_c4",
        DEFAULT_STATE,
        &[note(0, 60, 0.8, 1.0, 0.0, 0.0, -1)],
        44100.0,
        4096,
        false,
        0xfdf0408c48d23c9f,
        &[0x00000000, 0x00000000, 0xb2037e36, 0xb2037e36, 0xb3024642, 0xb3024642, 0xb390e702, 0xb390e702, 0xb3fe2d85, 0xb3fe2d85, 0xb4438b44, 0xb4438b44, 0xb48a5e15, 0xb48a5e15, 0xb4b8b9c2, 0xb4b8b9c2],
        0.0036857156286919227,
        0.0064507520383519498,
    );
}

#[test]
fn golden_chord_release() {
    check(
        "m_chord_release",
        DEFAULT_STATE,
        &[note(0, 60, 0.8, 1.0, 0.0, 0.0, 3000), note(500, 67, 0.6, 0.9, -0.3, 0.0, 4000)],
        44100.0,
        8192,
        false,
        0x65cef71544f7081b,
        &[0x00000000, 0x00000000, 0xb2037e36, 0xb2037e36, 0xb3024642, 0xb3024642, 0xb390e702, 0xb390e702, 0xb3fe2d85, 0xb3fe2d85, 0xb4438b44, 0xb4438b44, 0xb48a5e15, 0xb48a5e15, 0xb4b8b9c2, 0xb4b8b9c2],
        0.0098097837412001662,
        0.0088365742996094603,
    );
}

#[test]
fn golden_rate48_rate_change() {
    check(
        "m_rate48",
        DEFAULT_STATE,
        &[note(0, 57, 0.9, 1.0, 0.0, 0.0, -1)],
        48000.0,
        2048,
        true,
        0xb5cd720948053166,
        &[0x00000000, 0x00000000, 0xb259167e, 0xb259167e, 0xb356bdee, 0xb356bdee, 0xb3eeae0a, 0xb3eeae0a, 0xb4515a95, 0xb4515a95, 0xb4a13344, 0xb4a13344, 0xb4e482a8, 0xb4e482a8, 0xb518e8dc, 0xb518e8dc],
        0.0024428873523325663,
        0.0022454051619005769,
    );
}

#[test]
fn golden_fx_edit() {
    let mut st = DEFAULT_STATE.to_vec();
    put(&mut st, 3, 31.0); // polyphony 32
    put(&mut st, 2, 0.0); // glide off
    put(&mut st, 1, 0.35); // glide time
    put(&mut st, 16, 1.0); // chorus on
    put(&mut st, 22, 1.0); // delay on
    put(&mut st, 26, 1.0); // reverb on
    put(&mut st, 7, 0.5); // overdrive
    check(
        "m_fx_edit",
        &st,
        &[note(0, 60, 0.8, 1.0, 0.0, 0.0, 4000), note(2000, 64, 0.7, 0.8, 0.2, 0.0, -1)],
        44100.0,
        8192,
        false,
        0x6c214f26fb2b58d9,
        &[0x00000000, 0x00000000, 0x00000000, 0x00000000, 0xb2fd197a, 0xb2fd197a, 0xb37c8e8e, 0xb37c8e8e, 0xb41d83e1, 0xb41d83e1, 0xb47b8067, 0xb47b8067, 0xb4ac8e04, 0xb4ac8e04, 0xb4ead48a, 0xb4ead48a],
        0.021963119415804651,
        0.037224443720232293,
    );
}

#[test]
fn golden_mono_glide() {
    let mut st = DEFAULT_STATE.to_vec();
    put(&mut st, 3, 0.0); // mono
    put(&mut st, 2, 3.0); // glide mode 3
    put(&mut st, 1, 0.5);
    check(
        "m_mono_glide",
        &st,
        &[note(0, 60, 0.8, 1.0, 0.0, 0.0, 3000), note(400, 67, 0.8, 1.0, 0.0, 0.0, -1)],
        44100.0,
        8192,
        false,
        0x9280b2f2f2498aa1,
        &[0x00000000, 0x00000000, 0xb2037e36, 0xb2037e36, 0xb3024642, 0xb3024642, 0xb390e702, 0xb390e702, 0xb3fe2d85, 0xb3fe2d85, 0xb4438b44, 0xb4438b44, 0xb48a5e15, 0xb48a5e15, 0xb4b8b9c2, 0xb4b8b9c2],
        0.017417716569176758,
        0.010988454074842445,
    );
}
