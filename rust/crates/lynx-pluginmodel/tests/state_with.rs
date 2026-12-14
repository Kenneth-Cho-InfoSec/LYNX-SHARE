//! `StateParams.cpp` `Table::with` (the state write side), checked against the
//! C++ reference: for every control of each state-backed effect the C++ table
//! writes a value into the reference state, reads it back and formats it; the
//! FNV-1a hash below of (index, raw, read-back, text, written state) must match
//! the value the C++ dumper produced from the same input state.
//!
//! The input states are the C++-built reference states (the same vectors the
//! value tests use), kept in `tests/data`. Fruity Delay Bank's write side
//! (its `fldbank` parser living in `pluginlayout.rs`) is covered below and
//! in `tests/state_sweep.rs`.

use lynx_core::song::mixer::EffectKind;
use lynx_pluginmodel::{pluginlayout as pl, state_params};

fn unhex(text: &str) -> Vec<u8> {
    text.trim().as_bytes().chunks(2).map(|pair| {
        let digit = |b: u8| (b as char).to_digit(16).unwrap() as u8;
        (digit(pair[0]) << 4) | digit(pair[1])
    }).collect()
}

/// LYNX's Maximus container: "LXMX", version 1, build 0, mix, FL state
/// (version word, then the 59 raw parameters i·1234).
fn maximus_state() -> Vec<u8> {
    let mut slot = b"LXMX".to_vec();
    slot.extend_from_slice(&[1, 0]);
    slot.extend_from_slice(&500i32.to_le_bytes());
    slot.extend_from_slice(&3i32.to_le_bytes());
    for i in 0..59 {
        slot.extend_from_slice(&((i * 1234) as i32).to_le_bytes());
    }
    slot
}

fn mix(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash = (*hash ^ u64::from(byte)).wrapping_mul(1099511628211);
    }
}

/// The C++ dump's hash: every control's write, read-back, text and state.
fn reference_hash(kind: EffectKind, state: &[u8]) -> u64 {
    let count = pl::param_count(kind);
    let table = state_params(kind);
    let n = table.len();
    let mut hash: u64 = 1469598103934665603;
    for (index, control) in table.iter().enumerate() {
        let param = (0..count).find(|p| pl::state_index(kind, *p) == index as i32).unwrap();
        let span = i64::from(control.maximum) - i64::from(control.minimum);
        let raw = control.minimum + (span * (index as i64 + 1) / (n as i64 + 1)) as i32;
        let written = pl::state_with(kind, param, state, raw).unwrap();
        let got = pl::state_read(kind, param, &written);
        let text = pl::state_text(kind, param, got.unwrap_or(0)).unwrap();
        mix(&mut hash, &(index as i32).to_le_bytes());
        mix(&mut hash, &raw.to_le_bytes());
        mix(&mut hash, &got.unwrap_or(0x8000_0000u32 as i32).to_le_bytes());
        mix(&mut hash, text.as_bytes());
        mix(&mut hash, &[0xff]);
        mix(&mut hash, &written);
        mix(&mut hash, &[0xfe]);
    }
    hash
}

#[test]
fn write_side_matches_the_cpp_reference() {
    let cases = [
        (EffectKind::Maximus, maximus_state(), 0xcd50_d10e_74bf_a99c),
        (EffectKind::MultibandDelay, unhex(include_str!("data/multibanddelay.hex")), 0x2827_dd4c_1052_2196),
        (EffectKind::Equo, unhex(include_str!("data/equo.hex")), 0x2df1_5b99_c6a7_d75a),
        (EffectKind::Convolver, unhex(include_str!("data/convolver.hex")), 0x73ef_17ea_53a0_319b),
        (EffectKind::Vocodex, unhex(include_str!("data/vocodex.hex")), 0x0973_d1a0_f804_1e22),
        (EffectKind::LovePhilter, unhex(include_str!("data/lovephilter.hex")), 0x4795_20ea_d11b_7935),
    ];
    for (kind, state, expected) in cases {
        assert_eq!(reference_hash(kind, &state), expected, "{kind:?}");
    }
}

#[test]
fn text_round_trips_through_the_write_side() {
    let state = unhex(include_str!("data/multibanddelay.hex"));
    for param in 0..pl::param_count(EffectKind::MultibandDelay) {
        let Some(raw) = pl::state_read(EffectKind::MultibandDelay, param, &state) else { continue };
        let written = pl::state_with(EffectKind::MultibandDelay, param, &state, raw).unwrap();
        let read_back = pl::state_read(EffectKind::MultibandDelay, param, &written).unwrap();
        assert_eq!(read_back, raw, "{param}");
        assert_eq!(
            pl::state_text(EffectKind::MultibandDelay, param, raw),
            pl::state_text(EffectKind::MultibandDelay, param, read_back)
        );
    }
}

#[test]
fn fruity_delay_bank_write_side() {
    // An empty state is FL's default state; the write side serialises version 16.
    let written = pl::state_with(EffectKind::FruityDelayBank, 12, &[], 960).unwrap();
    assert_eq!(pl::state_read(EffectKind::FruityDelayBank, 12, &written), Some(960));
    // Bank 8's "send to next" is not automatable (its state entry is the
    // "B8 Unused" placeholder, StateParams.cpp): the state is returned unchanged.
    let send = pl::param_index(EffectKind::FruityDelayBank, "B8 Unused");
    assert_eq!(pl::state_with(EffectKind::FruityDelayBank, send, &written, 1).unwrap(), written);
    // A kind with no state controls has no write side either.
    assert_eq!(pl::state_with(EffectKind::Eq, 0, &[], 0), None);
}
