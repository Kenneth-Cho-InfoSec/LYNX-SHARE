//! Full parity sweep of the state-backed effects' controls against the C++
//! `stateparams::Table`: for every control and four raw values (minimum,
//! default, maximum, midpoint), `text` → `with` → `get` → `text` must
//! round-trip, and the per-effect FNV-1a hash of the whole sweep must equal the
//! C++ dumper's.
//!
//! The hashes were produced by a C++ program that linked `liblynx_core.a`,
//! called `stateparams::tableFor(kind)` on the same reference states and mixed,
//! per control and raw value: index, raw-value ordinal, requested raw,
//! `get(state)`, `text(state, get)`, 0xff, `get(written)`, `text(written, get)`,
//! 0xfe, and the written state bytes.

use lynx_core::song::mixer::EffectKind;
use lynx_pluginmodel::{pluginlayout as pl, state_params};

fn unhex(text: &str) -> Vec<u8> {
    text.trim().as_bytes().chunks(2).map(|pair| {
        let digit = |b: u8| (b as char).to_digit(16).unwrap() as u8;
        (digit(pair[0]) << 4) | digit(pair[1])
    }).collect()
}

fn mix(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(1099511628211);
    }
    hash
}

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

fn sweep(kind: EffectKind, state: &[u8]) -> u64 {
    let table = state_params(kind);
    let count = pl::param_count(kind);
    let mut hash: u64 = 1469598103934665603;
    for (index, control) in table.iter().enumerate() {
        let param = (0..count)
            .find(|param| pl::state_index(kind, *param) == index as i32)
            .unwrap_or_else(|| panic!("{kind:?}: no parameter for state control {index}"));
        let raws = [
            control.minimum,
            control.default,
            control.maximum,
            ((i64::from(control.minimum) + i64::from(control.maximum)) / 2) as i32,
        ];
        for (ordinal, raw) in raws.into_iter().enumerate() {
            let first = pl::state_read(kind, param, state)
                .unwrap_or_else(|| panic!("{kind:?} {index}: state does not parse"));
            let first_text = pl::state_text_in_state(kind, param, state, first).unwrap();
            let written = pl::state_with(kind, param, state, raw).unwrap();
            let got = pl::state_read(kind, param, &written).unwrap();
            let text = pl::state_text_in_state(kind, param, &written, got).unwrap();

            assert_eq!(got, raw.clamp(control.minimum, control.maximum), "{kind:?} {index}: get != clamped raw");
            assert_eq!(
                pl::state_text_in_state(kind, param, state, raw).unwrap(),
                text,
                "{kind:?} {index}: text does not round-trip for raw {raw}"
            );
            assert_eq!(pl::state_with(kind, param, &written, raw).unwrap(), written, "{kind:?} {index}: write not idempotent");

            let mut line: u64 = 1469598103934665603;
            line = mix(line, &(index as i32).to_le_bytes());
            line = mix(line, &(ordinal as i32).to_le_bytes());
            line = mix(line, &raw.to_le_bytes());
            line = mix(line, &first.to_le_bytes());
            line = mix(line, first_text.as_bytes());
            line = mix(line, &[0xff]);
            line = mix(line, &got.to_le_bytes());
            line = mix(line, text.as_bytes());
            line = mix(line, &[0xfe]);
            line = mix(line, &written);
            hash = mix(hash, &line.to_le_bytes());
        }
    }
    hash
}

#[test]
fn every_control_round_trips_like_the_cpp_reference() {
    let cases = [
        ("Maximus", EffectKind::Maximus, maximus_state(), 0x5ab9_d979_9796_309d),
        ("FruityDelayBank", EffectKind::FruityDelayBank, unhex(include_str!("data/fruitydelaybank.hex")), 0xe22f_7c1b_7b21_feb6),
        ("MultibandDelay", EffectKind::MultibandDelay, unhex(include_str!("data/multibanddelay.hex")), 0xbb2e_589c_97e2_f9c6),
        ("Equo", EffectKind::Equo, unhex(include_str!("data/equo.hex")), 0xc042_155c_70f5_5f5e),
        ("Convolver", EffectKind::Convolver, unhex(include_str!("data/convolver.hex")), 0x4ed4_c152_83bf_f33d),
        ("Vocodex", EffectKind::Vocodex, unhex(include_str!("data/vocodex.hex")), 0xe1f6_91cd_a323_a7b0),
        ("LovePhilter", EffectKind::LovePhilter, unhex(include_str!("data/lovephilter.hex")), 0xbf7d_ef82_721f_e7c3),
    ];
    for (label, kind, state, expected) in cases {
        assert_eq!(sweep(kind, &state), expected, "{label}");
    }
}
