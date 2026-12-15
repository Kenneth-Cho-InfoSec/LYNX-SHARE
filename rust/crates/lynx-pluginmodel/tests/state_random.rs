//! Randomized state parity for the seven state-backed effects: deterministic
//! pseudo-random *valid* states per effect (a chain of `with` writes from the
//! reference state, plus a directly generated state with out-of-range stored
//! values where the format allows it), then for every control at five raw
//! values (minimum, default, maximum, midpoint, one pseudo-random) the
//! FNV-1a hash of (state, get, text, with, get, text, written state) must
//! equal the C++ `stateparams::Table` dumper's. The generators and the sweep
//! PRNG are mirrored in the dumper, so both sides feed identical bytes.
//!
//! Round-trip invariants are asserted on the same cases: `with` then `get`
//! returns the clamped raw, `text` round-trips through the write, and the
//! write is idempotent.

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

/// xorshift64* — mirrored in the C++ dumper.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(2685821657736338717)
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
}

fn put32(v: &mut [u8], at: usize, x: i32) {
    v[at..at + 4].copy_from_slice(&x.to_le_bytes());
}

fn maximus_ref() -> Vec<u8> {
    let mut slot = b"LXMX".to_vec();
    slot.extend_from_slice(&[1, 0]);
    slot.extend_from_slice(&500i32.to_le_bytes());
    slot.extend_from_slice(&3i32.to_le_bytes());
    for i in 0..59 {
        slot.extend_from_slice(&((i * 1234) as i32).to_le_bytes());
    }
    slot
}

fn ref_state(kind: EffectKind) -> Vec<u8> {
    match kind {
        EffectKind::Maximus => maximus_ref(),
        EffectKind::FruityDelayBank => unhex(include_str!("data/fruitydelaybank.hex")),
        EffectKind::MultibandDelay => unhex(include_str!("data/multibanddelay.hex")),
        EffectKind::Equo => unhex(include_str!("data/equo.hex")),
        EffectKind::Convolver => unhex(include_str!("data/convolver.hex")),
        EffectKind::Vocodex => unhex(include_str!("data/vocodex.hex")),
        _ => unhex(include_str!("data/lovephilter.hex")),
    }
}

fn param_of(kind: EffectKind, index: usize) -> i32 {
    let count = pl::param_count(kind);
    (0..count).find(|p| pl::state_index(kind, *p) == index as i32)
        .unwrap_or_else(|| panic!("{kind:?}: no parameter for state control {index}"))
}

/// A valid state reached by a chain of `with` writes from the reference state.
fn gen_chain(kind: EffectKind, seed: u64, steps: usize) -> Vec<u8> {
    let table = state_params(kind);
    let mut state = ref_state(kind);
    let mut rng = Rng(seed);
    for _ in 0..steps {
        let index = (rng.next() % table.len() as u64) as usize;
        let c = &table[index];
        let raw = rng.range(i64::from(c.minimum) - 7, i64::from(c.maximum) + 7) as i32;
        state = pl::state_with(kind, param_of(kind, index), &state, raw)
            .unwrap_or_else(|| panic!("{kind:?}: chain write at {index} returned None"));
    }
    state
}

/// A directly built state: stored values may sit outside the controls'
/// ranges (the parsers clamp some of them, exactly as the C++ does).
fn gen_direct(kind: EffectKind, seed: u64) -> Vec<u8> {
    let mut rng = Rng(seed);
    let table = state_params(kind);
    match kind {
        EffectKind::Maximus => {
            let mut st = b"LXMX".to_vec();
            st.push(1);
            st.push(rng.range(0, 1) as u8);
            st.extend_from_slice(&(rng.range(-2, 1500) as i32).to_le_bytes());
            st.extend_from_slice(&3i32.to_le_bytes());
            for _ in 0..59 {
                st.extend_from_slice(&(rng.range(-20000, 70000) as i32).to_le_bytes());
            }
            st
        }
        EffectKind::FruityDelayBank => {
            let mut st = vec![0u8; 4 + 4 * 133 + 32 * 8];
            put32(&mut st, 0, rng.range(15, 16) as i32);
            for c in 0..133usize {
                let v = if c < 4 {
                    rng.range(-20, 180)
                } else if c < 131 {
                    let e = &table[(c - 4) / 16 * 27 + (c - 4) % 16];
                    rng.range(i64::from(e.minimum), i64::from(e.maximum))
                } else if c == 131 {
                    rng.range(-1, 10)
                } else {
                    rng.range(-1, 4)
                };
                put32(&mut st, 4 + 4 * c, v as i32);
            }
            for b in 0..8usize {
                let base = 4 + 4 * 133 + 32 * b;
                for (k, off) in [(16usize, 0usize), (17, 4), (18, 8), (19, 12)] {
                    let e = &table[b * 27 + k];
                    put32(&mut st, base + off, rng.range(i64::from(e.minimum), i64::from(e.maximum)) as i32);
                }
                st[base + 16] = rng.range(0, 3) as u8;
                let e = &table[b * 27 + 21];
                put32(&mut st, base + 17, rng.range(i64::from(e.minimum) - 1, i64::from(e.maximum) + 1) as i32);
                let e = &table[b * 27 + 22];
                put32(&mut st, base + 21, rng.range(i64::from(e.minimum) - 2, i64::from(e.maximum) + 3) as i32);
                put32(&mut st, base + 25, rng.range(-200, 200) as i32);
                st[base + 29] = rng.range(0, 3) as u8;
                st[base + 30] = rng.range(0, 3) as u8;
                st[base + 31] = rng.range(0, 3) as u8;
            }
            st
        }
        EffectKind::MultibandDelay => {
            let mut st = Vec::new();
            macro_rules! put { ($v:expr) => { st.extend_from_slice(&($v as i32).to_le_bytes()) }; }
            put!(7);
            put!(393);
            for _ in 0..384 {
                put!(rng.range(-100, (1i64 << 30) + 100) as i32);
            }
            for _ in 0..9 {
                put!(rng.range(-1000, 1000) as i32);
            }
            put!(rng.range(-2, 5) as i32);
            put!(rng.range(-2, 10) as i32);
            for _ in 0..3 {
                st.push((rng.next() % 256) as u8);
            }
            for _ in 0..48 {
                put!(rng.range(-1, 2) as i32);
            }
            st
        }
        EffectKind::Equo => {
            let mut st = ref_state(kind);
            for i in 0..837 {
                let f = rng.range(-2000, 4000) as f32 / 1000.0;
                st[748 + 4 * i..748 + 4 * i + 4].copy_from_slice(&f.to_le_bytes());
            }
            st
        }
        EffectKind::Convolver => {
            let blob = ref_state(kind);
            let (mut fl, ir) = lynx_fx::convolver_fx::unpack_blob(&blob).expect("convolver unpack");
            let parsed = lynx_fx::convolver_fx::parse_state(&fl).expect("convolver parse");
            for i in 0..4 {
                let v = rng.range(-2000, 2000) as i32;
                put32(&mut fl, parsed.knobs_at + 4 * (i + 1), v);
            }
            fl[parsed.flags_at + 3] = rng.range(0, 255) as u8;
            lynx_fx::convolver_fx::pack_blob(&fl, &ir)
        }
        EffectKind::Vocodex => {
            let mut st = ref_state(kind);
            // FL state length: strip the install-data trailer, as the reader does.
            let fl_len = {
                let len = st.len();
                if len < 12 || &st[len - 8..] != b"LXVXDATA" {
                    len
                } else {
                    let trailer = u32::from_le_bytes(st[len - 12..len - 8].try_into().unwrap()) as usize;
                    if trailer > len - 12 { len } else { len - 12 - trailer }
                }
            };
            let parsed = lynx_core_d::fl_exact::vocodex::parse_state(&st[..fl_len]).expect("vocodex parse");
            let base = parsed.params_at;
            // (offset, minimum, maximum) of the integer fields, StateParams.cpp vcxFields.
            const FIELDS: &[(usize, i64, i64)] = &[
                (0, 0, 2000), (4, 0, 1000), (8, 0, 16000), (12, 0, 65536), (16, 0, 16000), (20, 0, 65536),
                (24, 0, 12800), (28, 0, 65536), (32, 0, 10000), (36, 0, 10000), (40, 0, 2000), (44, 0, 10000),
                (48, 0, 2000), (52, 0, 1), (56, 5, 1000), (60, 0, 100), (64, 0, 4000), (68, -1200, 1200),
                (72, 0, 1000), (76, -256, 256), (80, 0, 1), (84, 1, 4), (88, 0, 4), (92, 5, 100),
                (96, 0, 1), (100, 0, 8), (104, -1, 8),
            ];
            for &(at, lo, hi) in FIELDS {
                put32(&mut st, base + at, rng.range(lo - 3, hi + 3) as i32);
            }
            for at in 108..=115 {
                st[base + at] = rng.range(0, 255) as u8;
            }
            st
        }
        _ => ref_state(kind),
    }
}

fn sweep(kind: EffectKind, state: &[u8], seed: u64, label: &str, failures: &mut Vec<String>) -> u64 {
    let table = state_params(kind);
    let mut hash: u64 = 1469598103934665603;
    hash = mix(hash, state);
    let mut srng = Rng(seed ^ 0xA5A5_F00D_1234_5678);
    for (index, control) in table.iter().enumerate() {
        let param = param_of(kind, index);
        let rraw = srng.range(i64::from(control.minimum) - 9, i64::from(control.maximum) + 9) as i32;
        let raws = [control.minimum, control.default, control.maximum,
                    ((i64::from(control.minimum) + i64::from(control.maximum)) / 2) as i32, rraw];
        for (ordinal, raw) in raws.into_iter().enumerate() {
            let first = pl::state_read(kind, param, state);
            let first_text = first.and_then(|f| pl::state_text_in_state(kind, param, state, f));
            let written_opt = pl::state_with(kind, param, state, raw);
            let written = written_opt.clone().unwrap_or_else(|| state.to_vec());
            let got = written_opt.as_deref().and_then(|w| pl::state_read(kind, param, w));
            let text = got.and_then(|g| pl::state_text_in_state(kind, param, &written, g));

            // Invariants (the hash below is the C++ parity check).
            if first.is_some() && first_text.is_none() {
                failures.push(format!("{label} idx={index}: text(first) is None"));
            }
            match (written_opt.as_ref(), got) {
                (None, _) => failures.push(format!("{label} idx={index} ord={ordinal} raw={raw}: with is None")),
                (Some(_), None) => failures.push(format!("{label} idx={index} ord={ordinal} raw={raw}: get(written) is None")),
                (Some(w), Some(g)) => {
                    let clamped = raw.clamp(control.minimum, control.maximum);
                    if g != clamped {
                        failures.push(format!("{label} idx={index} ord={ordinal} raw={raw}: get={g} != clamped {clamped}"));
                    }
                    if first_text.is_some() {
                        let before = pl::state_text_in_state(kind, param, state, clamped);
                        if before != text {
                            failures.push(format!("{label} idx={index} ord={ordinal} raw={raw}: text {before:?} != {text:?}"));
                        }
                    }
                    match pl::state_with(kind, param, w, raw) {
                        Some(w2) if w2 == *w => {}
                        _ => failures.push(format!("{label} idx={index} ord={ordinal}: write not idempotent")),
                    }
                }
            }

            let mut line: u64 = 1469598103934665603;
            line = mix(line, &(index as i32).to_le_bytes());
            line = mix(line, &(ordinal as i32).to_le_bytes());
            line = mix(line, &raw.to_le_bytes());
            line = mix(line, &first.unwrap_or(i32::MIN).to_le_bytes());
            line = mix(line, first_text.as_deref().unwrap_or("").as_bytes());
            line = mix(line, &[0xff]);
            line = mix(line, &got.unwrap_or(i32::MIN).to_le_bytes());
            line = mix(line, text.as_deref().unwrap_or("").as_bytes());
            line = mix(line, &[0xfe]);
            line = mix(line, &written);
            hash = mix(hash, &line.to_le_bytes());
        }
    }
    hash
}

#[test]
fn randomized_states_match_the_cpp_reference() {
    let cases: [(EffectKind, u64, u64); 7] = [
        (EffectKind::Maximus, 0xa297_5e6f_59b5_6882, 0xf709_478e_2fe3_820a),
        (EffectKind::FruityDelayBank, 0xf217_d9a1_7352_9f2f, 0xcd7b_d2f3_8f89_fcae),
        (EffectKind::MultibandDelay, 0x8f87_929e_6db9_a04a, 0xce75_e104_ad7d_b53b),
        (EffectKind::Equo, 0x7b47_5c14_cd3b_53a9, 0xab4c_0200_b19f_e733),
        (EffectKind::Convolver, 0x9379_71d5_6534_1a93, 0xa147_1850_8a16_23bf),
        (EffectKind::Vocodex, 0xd4d6_2173_67cf_88da, 0x0994_f51d_8ddb_b3d1),
        (EffectKind::LovePhilter, 0xbc8e_adae_455b_2cbc, 0x6f8c_c848_9112_88a4),
    ];
    let mut failures: Vec<String> = Vec::new();
    let mut mismatches: Vec<String> = Vec::new();
    for (ord, (kind, chain_hash, direct_hash)) in cases.iter().enumerate() {
        for case in 0..2u64 {
            let seed = 0x5DEE_CE66D_u64.wrapping_add(7919 * ord as u64).wrapping_add(104729 * case);
            let label = format!("{kind:?} case{case}");
            let state = if *kind == EffectKind::LovePhilter {
                gen_chain(*kind, seed, 64)
            } else if case == 0 {
                gen_chain(*kind, seed, 48)
            } else {
                gen_direct(*kind, seed)
            };
            let got = sweep(*kind, &state, seed, &label, &mut failures);
            let expected = if case == 0 { *chain_hash as u64 } else { *direct_hash as u64 };
            if got != expected {
                mismatches.push(format!("{label}: hash {got:#018x} != cpp {expected:#018x}"));
            }
        }
    }
    assert!(mismatches.is_empty(), "hash mismatches:\n{}", mismatches.join("\n"));
    assert!(failures.is_empty(), "invariant failures ({}):\n{}", failures.len(),
        failures.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}
