//! Translation of the EBU R128 cases of `tests/Loudness190amTests.inc`
//! (`extras190am_loudness_matches_ebu_3341`) against the public `Meter` API.
//! Skipped: the `MasterLoudness` wrapper cases (`extras190am_loudness_off_measures_nothing`,
//! `..._reset_and_rate_change`, `..._text`): `MasterLoudness` / `MeterBank` are not ported; the meter
//! itself is.

use lynx_dsp::loudness::Meter;

// `seconds` of a stereo 1 kHz sine at `dbfs`, pushed in uneven blocks as a device would;
// continues at sample `at`.
fn push_tone(m: &mut Meter, sample_rate: f64, seconds: f64, dbfs: f64, at: &mut i64) {
    let gain = 10.0f64.powf(dbfs / 20.0);
    let sizes = [512usize, 37, 441, 1024, 1];
    let mut l = vec![0.0f32; 1024];
    let mut r = vec![0.0f32; 1024];
    let mut left = (seconds * sample_rate).round() as i64;
    let mut b = 0;
    while left > 0 {
        let n = left.min(sizes[b % 5] as i64) as usize;
        for i in 0..n {
            let v = (gain * (2.0 * std::f64::consts::PI * 1000.0 * (*at + i as i64) as f64 / sample_rate).sin()) as f32;
            l[i] = v;
            r[i] = v;
        }
        m.process(&l[..n], &r[..n], n);
        *at += n as i64;
        left -= n as i64;
        b += 1;
    }
}

#[test]
fn extras190am_loudness_matches_ebu_3341() {
    for sr in [44100.0, 48000.0, 96000.0] {
        // case 1: a stereo 1 kHz sine at -23 dBFS for 20 s = -23.0 LUFS (M, S and I), tolerance 0.1 LU
        {
            let mut m = Meter::new();
            m.prepare(sr);
            let mut at = 0;
            push_tone(&mut m, sr, 20.0, -23.0, &mut at);
            assert!((m.momentary() + 23.0).abs() < 0.1, "{sr}: M {}", m.momentary());
            assert!((m.short_term_loudness() + 23.0).abs() < 0.1, "{sr}: S {}", m.short_term_loudness());
            assert!((m.integrated_loudness() + 23.0).abs() < 0.1, "{sr}: I {}", m.integrated_loudness());
            assert!((m.true_peak_db() + 23.0).abs() < 0.1, "{sr}: TP {}", m.true_peak_db());
        }
        // case 3: -36 dBFS 10 s, -23 dBFS 60 s, -36 dBFS 10 s: the relative gate leaves -23.0 LUFS
        {
            let mut m = Meter::new();
            m.prepare(sr);
            let mut at = 0;
            push_tone(&mut m, sr, 10.0, -36.0, &mut at);
            push_tone(&mut m, sr, 60.0, -23.0, &mut at);
            push_tone(&mut m, sr, 10.0, -36.0, &mut at);
            assert!((m.integrated_loudness() + 23.0).abs() < 0.1, "{sr}: I {}", m.integrated_loudness());
            assert!((m.short_term_loudness() + 36.0).abs() < 0.1, "{sr}: S {}", m.short_term_loudness()); // the last 3 s
        }
        // case 5: -26 dBFS 20 s, -20 dBFS 20.1 s, -26 dBFS 20 s = -23.0 LUFS
        {
            let mut m = Meter::new();
            m.prepare(sr);
            let mut at = 0;
            push_tone(&mut m, sr, 20.0, -26.0, &mut at);
            push_tone(&mut m, sr, 20.1, -20.0, &mut at);
            push_tone(&mut m, sr, 20.0, -26.0, &mut at);
            assert!((m.integrated_loudness() + 23.0).abs() < 0.1, "{sr}: I {}", m.integrated_loudness());
            assert!((m.true_peak_db() + 20.0).abs() < 0.1, "{sr}: TP {}", m.true_peak_db()); // the highest since the start
        }
    }
}
