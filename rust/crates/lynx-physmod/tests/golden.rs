//! Golden vectors from the C++ reference for the LYNX Model engine.
//!
//! `golden/data.rs` holds the cases and the expected summaries; the summaries
//! are 16 decimated left-channel samples, the peak, and four segment RMS values.
//! The C++ reference is `build-cpp/physmodrender`'s engine sources compiled
//! with `-O3 -ffp-contract=off`.

#[path = "golden/data.rs"]
pub mod data;

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_physmod::{banks, lynx_model as lm};

/// The documented tolerance: absolute plus relative.
pub const TOL_ABS: f64 = 1e-5;
pub const TOL_REL: f64 = 1e-5;

/// One case's render summary, exactly as the C++ reference computed it.
pub fn summary(case: &data::Case) -> Vec<f64> {
    let bank = banks::bank_of(InstrumentKind::LynxModel).unwrap();
    let mut channel = ChannelDef::default();
    channel.instrument = InstrumentKind::LynxModel;
    bank[case.preset].apply(&mut channel);
    let mut state: Vec<f64> = channel.model_params.iter().map(|&x| x as f64).collect();
    if case.position >= 0.0 {
        state[lm::p::POSITION] = case.position as f64;
    }
    let mut notes = vec![lm::RefNote {
        start: 0,
        key: 60,
        velocity: case.velocity,
        release: if case.release < 0.0 { -1 } else { (case.release as f64 * case.rate).round() as i32 },
        cents: case.cents,
    }];
    if case.second_start >= 0 {
        notes.push(lm::RefNote {
            start: case.second_start,
            key: case.second_key,
            velocity: case.second_velocity,
            release: -1,
            cents: 0.0,
        });
    }
    let length = (case.seconds * case.rate).round() as i32;
    let x = lm::render_reference(&state, &notes, case.rate, length, case.block as i32, None);
    let mono: Vec<f64> = x.iter().step_by(2).map(|&v| v as f64).collect();
    let n = mono.len();
    let mut out = Vec::with_capacity(21);
    for i in 0..16 {
        out.push(mono[i * (n - 1) / 15]);
    }
    out.push(mono.iter().fold(0.0f64, |p, v| p.max(v.abs())));
    for seg in 0..4 {
        let a = n * seg / 4;
        let b = n * (seg + 1) / 4;
        let acc: f64 = mono[a..b].iter().map(|v| v * v).sum();
        out.push(if b > a { (acc / (b - a) as f64).sqrt() } else { 0.0 });
    }
    out
}

/// The largest absolute error of one case.
pub fn max_error(case: &data::Case) -> f64 {
    let got = summary(case);
    let want = data::EXPECTED[data::CASES.iter().position(|c| c.name == case.name).unwrap()];
    got.iter().zip(want).map(|(g, w)| (g - w).abs()).fold(0.0, f64::max)
}

#[test]
fn golden_renders_match_cpp_reference() {
    assert_eq!(data::CASES.len(), data::EXPECTED.len());
    for (case, want) in data::CASES.iter().zip(data::EXPECTED.iter().copied()) {
        let got = summary(case);
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            let err = (g - w).abs();
            assert!(
                err <= TOL_ABS + TOL_REL * w.abs(),
                "{} value {i}: got {g:e}, want {w:e} (error {err:e})",
                case.name
            );
        }
    }
}

// The measured errors in PORTING.md must be the current ones.
#[test]
fn tolerance_table_is_current() {
    let doc = include_str!("../PORTING.md");
    for case in data::CASES {
        let row = format!("| {} | {:.3e} |", case.name, max_error(case));
        assert!(doc.contains(&row), "PORTING.md is missing or has an old row: {row}");
    }
}

