//! PoiZone tests: the parameter/wheel helpers plus deterministic golden vectors captured from the C++ engine.

use super::*;

#[test]
fn default_state_is_usable_and_has_constructor_values() {
    let s = default_state();
    assert_eq!(state_header(&s), Some(PARAM_COUNT));
    assert!(state_usable(&s));
    assert_eq!(param(&s, 1), Some(1.0));
    assert_eq!(param(&s, 76), Some(12.0));
    assert_eq!(param(&s, 0x51), Some(-1.0)); // a MIDI-controller slot
    assert_eq!(param(&s, -1), None);
    assert_eq!(param(&s, 200), None);
    assert_eq!(param_offset(&s, 0), 12);
    assert_eq!(param_offset(&s, 155), 12 + 4 * 155);
}

#[test]
fn params_table_has_the_wheels_and_bend_range() {
    let t = poizone_params();
    assert!(find_engine_param(t, MOD_WHEEL_PARAM).is_some());
    assert!(find_engine_param(t, BEND_WHEEL_PARAM).is_some());
    assert_eq!(find_engine_param(t, 78).unwrap().name, "Bend range");
    assert_eq!(find_engine_param(t, BEND_WHEEL_PARAM).unwrap().name, "Pitch bend");
    // sorted by index
    assert!(t.windows(2).all(|w| w[0].index < w[1].index));
}

#[test]
fn wheels_default_and_round_trip() {
    let mut m: Vec<f32> = Vec::new();
    assert_eq!(wheels_of(&m), (0.0, 0.5)); // mod wheel 0, bend centred
    assert!(set_wheel(&mut m, MOD_WHEEL_PARAM, 0.25));
    assert!(set_wheel(&mut m, BEND_WHEEL_PARAM, 1.0));
    assert_eq!(wheels_of(&m), (0.25, 1.0));
    assert!(!set_wheel(&mut m, 78, 1.0));
}

#[test]
fn engine_param_raw_and_normalised() {
    let p = EngineParam { index: 78, name: "Bend range".into(), low: 0.0, high: 23.0, stepped: true };
    assert_eq!(p.raw(0.5), 12.0); // rounded for stepped parameters
    assert_eq!(p.normalised(23.0), 1.0);
    assert_eq!(p.normalised(-1.0), 0.0);
}

// --------------------------------------------------------------------------------------------- golden vectors
// Captured from the C++ engine (src/core/PoiZone.cpp) built in this tree: FNV-1a 64 over the little-endian
// bit patterns of the interleaved output, the first 16 samples and the per-channel RMS.

fn set_state_param(st: &mut [u8], i: usize, v: f32) {
    st[12 + 4 * i..16 + 4 * i].copy_from_slice(&v.to_le_bytes());
}

fn fnv(y: &[f32]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for f in y {
        let u = f.to_bits();
        for b in 0..4 {
            h ^= ((u >> (8 * b)) & 0xff) as u64;
            h = h.wrapping_mul(1099511628211);
        }
    }
    h
}

fn first_bits(y: &[f32], n: usize) -> Vec<u32> {
    y.iter().take(n).map(|f| f.to_bits()).collect()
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

fn check(name: &str, st: &[u8], notes: &[RefNote], sr: f64, len: i32, block: i32, bpm: f64, max_poly: i32, pan_law: bool, hash: u64, first: &[u32], rl: f64, rr: f64) {
    let y = render_reference(st, notes, sr, len, block, bpm, max_poly, pan_law);
    assert_eq!(y.len(), 2 * len as usize, "{name}: length");
    let got = fnv(&y);
    assert_eq!(got, hash, "{name}: output hash {got:016x} != golden {hash:016x}");
    assert_eq!(first_bits(&y, first.len()), first, "{name}: first samples");
    assert!((rms(&y, len as usize, false) - rl).abs() < 1e-9, "{name}: left RMS");
    assert!((rms(&y, len as usize, true) - rr).abs() < 1e-9, "{name}: right RMS");
}

#[test]
fn golden_default_c4() {
    let st = default_state();
    check(
        "default_c4",
        &st,
        &[RefNote { start: 0, key: 60, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }],
        44100.0,
        2048,
        512,
        120.0,
        0,
        false,
        0x0e37d266612b67a7,
        &[0xb605cdb9, 0xb605cdb9, 0xb88a78c7, 0xb88a78c7, 0xb96f8591, 0xb96f8591, 0xb9cd07b7, 0xb9cd07b7, 0xba1d333f, 0xba1d333f, 0xba6121c5, 0xba6121c5, 0xba958ec9, 0xba958ec9, 0xbabe69eb, 0xbabe69eb],
        0.1416877633304956,
        0.1416877633304956,
    );
}

#[test]
fn golden_fx_unison_two_notes() {
    let mut st = default_state();
    set_state_param(&mut st, 31, 1.0); // delay on
    set_state_param(&mut st, 39, 1.0); // chorus on
    set_state_param(&mut st, 75, 3.0); // unison voices index 3 -> 4 voices
    set_state_param(&mut st, 9, 0.3); // noise
    set_state_param(&mut st, 18, 0.7); // cutoff
    set_state_param(&mut st, 19, 0.5); // resonance
    set_state_param(&mut st, 26, 0.5); // LFO amount
    set_state_param(&mut st, 42, 0.5); // chorus wet
    set_state_param(&mut st, 38, 0.5); // delay wet
    check(
        "fx_unison_two_notes",
        &st,
        &[
            RefNote { start: 0, key: 60, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: 1500 },
            RefNote { start: 300, key: 64, init_vol: 0.6, final_vol: 0.9, final_pan: -0.3, pitch_cents: 0.0, release: 2500 },
        ],
        44100.0,
        4096,
        512,
        120.0,
        0,
        false,
        0xae6d02072ea7146a,
        &[0xb6beedec, 0xb6beedec, 0xb94f90d2, 0xb94f90d2, 0xb9c0036d, 0xb9c0036d, 0xba0cfbaa, 0xba0cfbaa, 0xbab0d919, 0xbab0d919, 0xba95d290, 0xba95d290, 0xbb0c62e1, 0xbb0c62e1, 0xbb279c6b, 0xbb279c6b],
        0.14385107599831498,
        0.1414010322151516,
    );
}

#[test]
fn golden_gate_arp() {
    let mut st = default_state();
    set_state_param(&mut st, 47, 0.8); // gate mix
    set_state_param(&mut st, 48, 0.5); // gate smooth
    set_state_param(&mut st, 69, 0.75); // arp on, mode 2
    set_state_param(&mut st, 77, 2.0); // arp speed index 2 -> 2.0
    set_state_param(&mut st, 70, 0.5); // arp range
    check(
        "gate_arp",
        &st,
        &[
            RefNote { start: 0, key: 60, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 },
            RefNote { start: 100, key: 64, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 },
            RefNote { start: 200, key: 67, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 },
        ],
        44100.0,
        4096,
        512,
        120.0,
        0,
        false,
        0x65cd270cdd584433,
        &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        0.12122249008716818,
        0.12122249008716818,
    );
}

#[test]
fn golden_sr48000() {
    let st = default_state();
    check(
        "sr48000",
        &st,
        &[RefNote { start: 0, key: 57, init_vol: 0.9, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }],
        48000.0,
        1024,
        512,
        120.0,
        0,
        false,
        0x9219f2e41009afdf,
        &[0xb600e1ef, 0xb600e1ef, 0xb895dd5a, 0xb895dd5a, 0xb98bfa3f, 0xb98bfa3f, 0xb9f07c8e, 0xb9f07c8e, 0xba346008, 0xba346008, 0xba819455, 0xba819455, 0xbaac630f, 0xbaac630f, 0xbada7d2c, 0xbada7d2c],
        0.1427595342959187,
        0.1427595342959187,
    );
}

#[test]
fn golden_pan_law() {
    let st = default_state();
    check(
        "pan_law",
        &st,
        &[RefNote { start: 0, key: 62, init_vol: 0.7, final_vol: 0.7, final_pan: 0.5, pitch_cents: 30.0, release: -1 }],
        44100.0,
        1024,
        512,
        120.0,
        0,
        true,
        0x697633f23bcb2d6b,
        &[0xb5077eaf, 0xb5a38e86, 0xb78c3903, 0xb8294384, 0xb8728e2e, 0xb9126521, 0xb8cfa38b, 0xb97aa458, 0xb91f3775, 0xb9c03107, 0xb9640e38, 0xba09a4ba, 0xb99788b6, 0xba36eaf4, 0xb9c0fd56, 0xba68f586],
        0.034854936913123746,
        0.084148052201574952,
    );
}

#[test]
fn golden_mono_glide() {
    let mut st = default_state();
    set_state_param(&mut st, 44, 1.0); // mono
    set_state_param(&mut st, 45, 1.0); // octaver
    set_state_param(&mut st, 46, 0.5); // glide time
    check(
        "mono_glide",
        &st,
        &[
            RefNote { start: 0, key: 60, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: 3000 },
            RefNote { start: 400, key: 67, init_vol: 0.8, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 },
        ],
        44100.0,
        4096,
        512,
        120.0,
        0,
        false,
        0xa6f1aff099590c93,
        &[0xb605cdb9, 0xb605cdb9, 0xb88a78c7, 0xb88a78c7, 0xb96f8591, 0xb96f8591, 0xb9cd07b7, 0xb9cd07b7, 0xba1d333f, 0xba1d333f, 0xba6121c5, 0xba6121c5, 0xba958ec9, 0xba958ec9, 0xbabe69eb, 0xbabe69eb],
        0.14086359764927581,
        0.14086359764927581,
    );
}
