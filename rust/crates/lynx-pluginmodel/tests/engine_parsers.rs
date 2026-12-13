//! The Maximus and Vocodex state readers delegate to lynx-core-d's real
//! parsers (maximusfx::unpack, vocodex::parse_state); Convolver delegates to
//! lynx-fx's convolver_fx parser and Love Philter uses the full readDoc port
//! in pluginlayout_state.rs. Valid reference vectors are in stateparams.rs,
//! synthetic full-field cases in pluginlayout_state.rs tests; here the
//! reject-to-default paths.

use lynx_core::song::mixer::EffectKind;
use lynx_pluginmodel::effectstate::state_value01;

fn i32s(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn close(got: f32, want: f32) {
    assert!((got - want).abs() < 1e-6, "{got} != {want}");
}

/// LYNX's Maximus container: "LXMX", version 1, build, mix i32, FL state
/// (version word, then the 59 raw parameters).
fn maximus_slot(mix: i32, params: &[i32]) -> Vec<u8> {
    let mut slot = b"LXMX".to_vec();
    slot.push(1);
    slot.push(0);
    slot.extend_from_slice(&mix.to_le_bytes());
    slot.extend_from_slice(&3i32.to_le_bytes());
    slot.extend_from_slice(&i32s(params));
    slot
}

#[test]
fn maximus_reads_through_the_core_d_container_parser() {
    let mut params = vec![0i32; 59];
    params[0] = 32768; // Low band frequency: half of 0..65536
    params[1] = 1; // Low band slope: top of 0..1
    params[5] = 250; // LMH mix in the FL state
    let slot = maximus_slot(500, &params);
    close(state_value01(EffectKind::Maximus, &slot[..], 0), 0.5);
    close(state_value01(EffectKind::Maximus, &slot[..], 1), 1.0);
    // Parameter 5 is the container mix while it is set (>= 0).
    close(state_value01(EffectKind::Maximus, &slot[..], 5), 0.5);
    // Mix -1 means the state's own parameter 5.
    let slot = maximus_slot(-1, &params);
    close(state_value01(EffectKind::Maximus, &slot[..], 5), 0.25);
    // Out of range: no such control.
    close(state_value01(EffectKind::Maximus, &slot[..], 59), 0.0);
}

#[test]
fn maximus_rejects_bad_containers_to_the_table_defaults() {
    let mut params = vec![0i32; 59];
    params[0] = 32768;
    // Wrong magic (the "LXM " header of the stateparams.rs vector, which the
    // C++ reference also rejects): control 5 falls back to its default 1000.
    let mut slot = maximus_slot(500, &params);
    slot[3] = b' ';
    close(state_value01(EffectKind::Maximus, &slot[..], 5), 1.0);
    close(state_value01(EffectKind::Maximus, &slot[..], 0), 19800.0 / 65536.0);
    // Bad container version and bad build byte reject the same way.
    let mut slot = maximus_slot(500, &params);
    slot[4] = 2;
    close(state_value01(EffectKind::Maximus, &slot[..], 5), 1.0);
    let mut slot = maximus_slot(500, &params);
    slot[5] = 2;
    close(state_value01(EffectKind::Maximus, &slot[..], 5), 1.0);
    // Truncated FL state: controls past the end fall back, earlier ones read.
    let slot = maximus_slot(500, &params[..2]);
    close(state_value01(EffectKind::Maximus, &slot[..], 0), 0.5);
    close(state_value01(EffectKind::Maximus, &slot[..], 58), 0.0);
}

/// FL's Vocodex state: version, 13 one-point maps, 20 controls, then the
/// options block (7 i32 + 8 switch bytes).
fn vocodex_state(params: [i32; 20], options: [i32; 7], switches: [u8; 8]) -> Vec<u8> {
    let mut d = 8i32.to_le_bytes().to_vec();
    for _ in 0..13 {
        let mut header = [0u8; 12];
        header[8..12].copy_from_slice(&1i32.to_le_bytes());
        d.extend_from_slice(&header);
        d.extend_from_slice(&0.25f64.to_le_bytes());
        d.extend_from_slice(&0.5f64.to_le_bytes());
        d.extend_from_slice(&0.0f32.to_le_bytes());
        d.extend_from_slice(&[0u8; 4]);
        d.extend_from_slice(&[0u8; 20]);
    }
    d.extend_from_slice(&i32s(&params));
    d.extend_from_slice(&i32s(&options));
    d.extend_from_slice(&switches);
    d
}

#[test]
fn vocodex_reads_through_the_core_d_state_parser() {
    let mut params = [0i32; 20];
    params[0] = 1000; // Wet: half of 0..2000
    params[13] = 1; // Freeze: top of 0..1
    // hold, order, unison, bands, draft field, mod in, car in
    let options = [1, 4, 4, 100, 0, 3, 2];
    // lr, min times, to mod, threaded, subtractive gate, to noise, from car, from consonants
    let switches = [1, 0, 1, 0, 1, 0, 1, 0];
    let state = vocodex_state(params, options, switches);
    close(state_value01(EffectKind::Vocodex, &state[..], 0), 0.5);
    close(state_value01(EffectKind::Vocodex, &state[..], 13), 1.0);
    close(state_value01(EffectKind::Vocodex, &state[..], 20), 1.0); // Hold mode
    close(state_value01(EffectKind::Vocodex, &state[..], 21), 1.0); // Order 4 of 1..4
    close(state_value01(EffectKind::Vocodex, &state[..], 22), 1.0); // Unison 4 of 0..4
    close(state_value01(EffectKind::Vocodex, &state[..], 23), 1.0); // Bands 100 of 5..100
    close(state_value01(EffectKind::Vocodex, &state[..], 24), 1.0); // Draft field 0, inverted
    close(state_value01(EffectKind::Vocodex, &state[..], 25), 3.0 / 8.0); // Mod input
    close(state_value01(EffectKind::Vocodex, &state[..], 26), 3.0 / 9.0); // Car input 2 of -1..8
    for (index, want) in [(27, 1.0), (28, 0.0), (29, 1.0), (30, 0.0), (31, 1.0), (32, 0.0), (33, 1.0), (34, 0.0)] {
        close(state_value01(EffectKind::Vocodex, &state[..], index), want);
    }
    // Draft field set: the inverted control flips to 0.
    let mut options = options;
    options[4] = 1;
    let state = vocodex_state(params, options, switches);
    close(state_value01(EffectKind::Vocodex, &state[..], 24), 0.0);
    // The parser clamps the options to their table ranges.
    let state = vocodex_state(params, [99, 99, 99, 9999, 0, 0, 0], switches);
    close(state_value01(EffectKind::Vocodex, &state[..], 20), 1.0);
    close(state_value01(EffectKind::Vocodex, &state[..], 21), 1.0);
    close(state_value01(EffectKind::Vocodex, &state[..], 23), 1.0);
}

#[test]
fn vocodex_strips_the_install_data_trailer_and_rejects_bad_versions() {
    let mut params = [0i32; 20];
    params[0] = 2000;
    let mut state = vocodex_state(params, [0, 2, 0, 47, 1, 0, 0], [0; 8]);
    // LYNX trailer: payload length, then "LXVXDATA".
    let trailer = [9u8; 9];
    let mut slot = state.clone();
    slot.extend_from_slice(&(trailer.len() as u32).to_le_bytes());
    slot.extend_from_slice(&trailer);
    slot.extend_from_slice(b"LXVXDATA");
    close(state_value01(EffectKind::Vocodex, &slot[..], 0), 1.0);
    // Without the tag the trailer bytes are just trailing state, still read.
    close(state_value01(EffectKind::Vocodex, &state[..], 0), 1.0);
    // Version 4 is not a Vocodex state: the Wet default (1000 of 0..2000) shows.
    state[0] = 4;
    close(state_value01(EffectKind::Vocodex, &state[..], 0), 0.5);
}

#[test]
fn parsers_reject_bad_states_to_the_table_defaults() {
    // Convolver: bad blob magic -> EQ knob default 1000.
    close(state_value01(EffectKind::Convolver, b"nope" as &[u8], 3), 1.0);
    close(state_value01(EffectKind::Convolver, b"nope" as &[u8], 4), 0.0);
    // Love Philter: version 99 is out of range, so the
    // Smooth global shows its table default 1.
    let mut bad = 99i32.to_le_bytes().to_vec();
    bad.extend_from_slice(&[0u8; 64]);
    close(state_value01(EffectKind::LovePhilter, &bad[..], 0), 1.0);
    close(state_value01(EffectKind::LovePhilter, &bad[..], 5), 0.0);
}
