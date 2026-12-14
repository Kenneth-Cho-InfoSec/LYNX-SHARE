//! Translation of the Multiband Delay cases of `tests/PanelsTests105.inc`
//! (`state_params_band_tables` multiband part, at the `mbdelay::State` raw-cell level the
//! C++ table's `with()` writes, and `band_table_effects_take_state_edits`)
//! against the public `lynx_fx::multiband_delay_fx` API.
//! Skipped: the state-parameter *name/text* table assertions (`table->index("Bank 3 volume 6")`,
//! `table->text(...) == "50%"`) — that table lives in `lynx-pluginmodel`, whose `lynx-core-d`
//! dependency does not compile in this workspace; the Fruity Delay Bank cases (its engine/state
//! table is not public in these crates), the EQUO/Convolver/Maximus parts of
//! `state_params_band_tables`, and `round105_layouts_are_fl_arrangements` (other modules).

use lynx_dsp::effects::{Effect, EffectParams, MAX_EFFECT_PARAMS};
use lynx_fx::multiband_delay_fx as mbd;

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut seed = seed;
    (0..n)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (((seed >> 8) as f32) / 16777216.0 - 0.5) * 0.5
        })
        .collect()
}

fn energy(l: &[f32], r: &[f32]) -> f64 {
    l.iter().zip(r.iter()).map(|(a, b)| (*a as f64) * (*a as f64) + (*b as f64) * (*b as f64)).sum()
}

#[test]
fn state_params_band_tables_multiband_delay_cells() {
    // bank*48 + target*16 + band cells, then globals at 384..395, editor target/bank after
    assert_eq!(mbd::NUM_BANKS * 48 + 2, 8 * 48 + 2);
    let parsed = mbd::parse(&mbd::serialize(&mbd::State::default())).expect("default state parses");
    let cell = 2 * 48 + 1 * 16 + 5; // Bank 3, volume target, band 6
    assert_eq!(parsed.raw[cell], 1 << 30);
    let mut edited = parsed.clone();
    edited.raw[cell] = 1 << 29;
    assert_eq!(mbd::parse(&mbd::serialize(&edited)).unwrap().raw[cell], 1 << 29);
    let mut sel = parsed.clone();
    sel.target_sel = 2;
    assert_eq!(mbd::parse(&mbd::serialize(&sel)).unwrap().target_sel, 2);
    // a volume cell at half scale reads back as 0.5 through the engine value law
    let mut half = parsed;
    half.raw[cell] = 1 << 29;
    assert_eq!(mbd::engine_value(&half, cell as i32), 0.5);
}

#[test]
fn band_table_effects_take_state_edits() {
    // Multiband Delay: every volume cell of every bank at 0 -> the wet path falls silent, mix fully wet
    const N: usize = 512;
    let l = noise(N, 3);
    let r = noise(N, 4);
    let mut state = mbd::State::default();
    let mut fx = mbd::make(&mbd::serialize(&state), None);
    fx.prepare(44100.0);
    let mut params = [0.0f32; MAX_EFFECT_PARAMS];
    let p: &mut EffectParams = &mut params;
    mbd::to_params(&state, p);
    // Mix (param 7: "100% wet" in param_text terms) fully wet, Feedback (param 2) off,
    // as plugui::paramIndex(...) gives in the C++
    params[7] = 1.0;
    params[2] = 0.0;
    for _ in 0..8 {
        let (mut x, mut y) = (l.clone(), r.clone());
        fx.process(&mut x, &mut y, N, &params, 120.0);
    }
    for bank in 0..8 {
        for band in 0..16 {
            state.raw[bank * 48 + 16 + band] = 0;
        }
    }
    assert!(fx.accept_state(&mbd::serialize(&state)));
    let mut tail = 0.0;
    for b in 0..200 {
        let (mut x, mut y) = (l.clone(), r.clone());
        fx.process(&mut x, &mut y, N, &params, 120.0);
        if b >= 190 {
            tail += energy(&x, &y);
        }
    }
    assert!(tail < 1e-4 * energy(&l, &r), "tail {tail}");
}
