//! Translation of `mixsuite96_oversampler_latency_and_identity` from `tests/MixSuiteTests96.inc`,
//! against the public Oversampler API.
//! Skipped: the other cases in that file (the effect responses) need the full MixSuite effect graph.

use lynx_dsp::oversampler::Oversampler;

fn sine(hz: f64, amp: f64, n: usize, sr: f64) -> Vec<f32> {
    (0..n).map(|i| (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / sr).sin()) as f32).collect()
}

fn db(a: f64) -> f64 {
    20.0 * a.max(1e-15).log10()
}

#[test]
fn mixsuite96_oversampler_latency_and_identity() {
    let latency = Oversampler::latency();
    assert!(latency > 0 && latency < 64);
    for factor in [2, 4, 8] {
        let mut os = Oversampler::new();
        os.set_factor(factor);
        assert_eq!(os.factor(), factor);
        let mut x = vec![0.0f32; 4096];
        x[100] = 1.0;
        let n = x.len();
        os.process(&mut x, n, |v| v);
        let peak = x
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap())
            .map(|(i, _)| i)
            .unwrap();
        assert_eq!(peak, 100 + latency as usize);
        assert!(x[peak] > 0.8 && x[peak] < 1.0, "{}", x[peak]); // a band-limited impulse

        // a 1 kHz sine comes back delayed by exactly the latency (passband ripple only)
        let s = sine(1000.0, 0.5, 8192, 44100.0);
        let mut y = s.clone();
        let mut os2 = Oversampler::new();
        os2.set_factor(factor);
        let n = y.len();
        os2.process(&mut y, n, |v| v);
        let mut err = 0.0f64;
        for i in 1000..y.len() {
            err = err.max((y[i] - s[i - latency as usize]).abs() as f64);
        }
        assert!(db(err / 0.5) < -60.0, "{factor}x: {} dB", db(err / 0.5));
    }
}
