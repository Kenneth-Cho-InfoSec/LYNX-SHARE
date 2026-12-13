//! Translation of `details190mf_multiband_band_meters` from `tests/Details190mfTests.inc`,
//! against the public Fruity Multiband API.
//! Skipped: the other cases in that file (meter law, loop bars, Gross Beat draw) belong to other modules.

use lynx_dsp::effects::{Effect, EffectParams, MAX_EFFECT_PARAMS};
use lynx_dsp::fruity_multiband::{make, to_params, State};

#[test]
fn details190mf_multiband_band_meters() {
    let mut plain = make(None);
    let mut metered = make(None);
    let mut params: EffectParams = [0.0; MAX_EFFECT_PARAMS];
    to_params(&State::default(), &mut params);
    plain.prepare(44100.0);
    metered.prepare(44100.0);
    metered.set_meters_shown(true);
    assert_eq!(plain.control_output(0), 0.0);
    assert_eq!(plain.control_output(2), 1.0);
    let mut same = true;
    for block in 0..40 {
        let mut l1 = vec![0.0f32; 256];
        let mut r1 = vec![0.0f32; 256];
        for i in 0..256 {
            l1[i] = 0.9 * (0.02 * (block * 256 + i) as f32).sin();
            r1[i] = l1[i];
        }
        let mut l2 = l1.clone();
        let mut r2 = r1.clone();
        metered.set_meters_shown(true);
        plain.process(&mut l1, &mut r1, 256, &params, 120.0);
        metered.process(&mut l2, &mut r2, 256, &params, 120.0);
        same = same && l1 == l2 && r1 == r2;
    }
    assert!(same);
    let mut any = 0.0f32;
    for b in 0..3 {
        any = any.max(metered.control_output(b * 3));
        let level = metered.control_output(b * 3 + 2);
        assert!(level > 0.0 && level <= 1.0, "band {b}: {level}");
    }
    assert!(any > 0.05, "{any}"); // (a 140 Hz sine lands in the low band)
    assert_eq!(plain.control_output(0), 0.0); // (not shown: nothing measured)
}
