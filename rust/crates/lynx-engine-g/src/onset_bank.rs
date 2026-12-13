//! Port of `tests/OnsetBank190ik.h` and its Beats detector gate: a labelled onset bank made by LYNX's own code
//! (additive synthesis and noise, nothing recorded), for the PitchAware detector's F-measure per category.

use std::collections::BTreeMap;

use lynx_engine::time_stretch as ts;

const PI: f64 = std::f64::consts::PI;

struct Case {
    #[allow(dead_code)]
    name: String,
    category: String,
    sample_rate: f64,
    signal: Vec<f32>,
    onsets: Vec<f64>, // seconds
}

struct Lcg {
    s: u32,
}

impl Lcg {
    fn next(&mut self) -> f64 {
        self.s = self.s.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.s >> 8) as f64) / 16777216.0
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

// a harmonic tone along a pitch track (Hz per frame) and a level track, with a fixed vowel-like spectral envelope
fn add_tone(y: &mut [f32], sr: f64, f0: &[f64], amp: &[f64], brightness: f64) {
    let n = y.len();
    let mut acc = vec![0.0f64; n];
    let mut ph = vec![0.0f64; n];
    let mut phase = 0.0f64;
    for i in 0..n {
        phase += 2.0 * PI * f0[i] / sr;
        if phase > 2.0 * PI * 1e6 {
            phase %= 2.0 * PI;
        }
        ph[i] = phase;
    }
    for k in 1..=40 {
        for i in 0..n {
            let f = k as f64 * f0[i];
            if f > 0.45 * sr || amp[i] == 0.0 {
                continue;
            }
            let taper = ((0.45 * sr - f) / (0.1 * sr)).clamp(0.0, 1.0);
            let formant = 1.0 / (1.0 + ((f - 800.0) / 500.0).powi(2)) + 0.4 / (1.0 + ((f - 2400.0) / 700.0).powi(2)) + 0.05;
            acc[i] += amp[i] * taper * (1.0 / k as f64).powf(brightness) * formant * (k as f64 * ph[i]).sin();
        }
    }
    for i in 0..n {
        y[i] += acc[i] as f32;
    }
}

fn add_pluck(y: &mut [f32], sr: f64, at: f64, hz: f64, level: f64, decay: f64, harmonics: i32) {
    let start = (at * sr) as usize;
    for i in start..y.len() {
        let t = (i - start) as f64 / sr;
        if t > decay * 7.0 {
            break;
        }
        let env = level * (-t / decay).exp() * 1.0f64.min(t / 0.002);
        let mut v = 0.0;
        for k in 1..=harmonics {
            if (k as f64) * hz >= 0.45 * sr {
                break;
            }
            v += (-t * 1.5 * k as f64 / decay * 0.1).exp() / k as f64 * (2.0 * PI * k as f64 * hz * t).sin();
        }
        y[i] += (env * v) as f32;
    }
}

fn add_drum(y: &mut [f32], sr: f64, at: f64, kind: i32, level: f64, rnd: &mut Lcg) {
    let start = (at * sr) as usize;
    let (mut lp, mut prev, mut phase) = (0.0f64, 0.0f64, 0.0f64);
    for i in start..y.len() {
        let t = (i - start) as f64 / sr;
        if t > 0.6 {
            break;
        }
        let noise = rnd.range(-1.0, 1.0);
        let v = if kind == 0 {
            // kick: falling sine
            phase += 2.0 * PI * (50.0 + 90.0 * (-t / 0.03).exp()) / sr;
            phase.sin() * (-t / 0.18).exp() + 0.3 * noise * (-t / 0.004).exp()
        } else if kind == 1 {
            // snare: tone + noise
            lp += 0.5 * (noise - lp);
            0.5 * (2.0 * PI * 190.0 * t).sin() * (-t / 0.06).exp() + 0.8 * lp * (-t / 0.12).exp()
        } else {
            // hat: high-passed noise
            let hp = noise - prev;
            prev = noise;
            0.5 * hp * (-t / 0.035).exp()
        };
        y[i] += (level * v * 1.0f64.min(t / 0.0005)) as f32;
    }
}

fn bank(variants: usize) -> Vec<Case> {
    let mut cases = Vec::new();
    for variant in 0..variants as u32 {
        let sr = if variant % 2 == 0 { 44100.0 } else { 48000.0 };
        let mut rnd = Lcg { s: 190u32.wrapping_add(977u32.wrapping_mul(variant)) };
        let seconds = 6.0;
        let n = (seconds * sr) as usize;
        let tag = variant.to_string();

        // drums
        {
            let mut c = Case { name: format!("drums{tag}"), category: "drums".into(), sample_rate: sr, signal: vec![0.0; n], onsets: Vec::new() };
            let step = 60.0 / rnd.range(90.0, 140.0) / 2.0;
            let mut t = 0.1;
            while t < seconds - 0.6 {
                let beat = ((t - 0.1) / step).round() as i32;
                let kind = if beat % 4 == 0 { 0 } else if beat % 4 == 2 { 1 } else { 2 };
                if !(kind == 2 && rnd.next() < 0.3) {
                    let level = rnd.range(0.25, 0.8);
                    add_drum(&mut c.signal, sr, t, kind, level, &mut rnd);
                    c.onsets.push(t);
                }
                t += step;
            }
            cases.push(c);
        }
        // drums over a plucked bass line
        {
            let mut c = Case { name: format!("drumbass{tag}"), category: "drumbass".into(), sample_rate: sr, signal: vec![0.0; n], onsets: Vec::new() };
            let step = 60.0 / rnd.range(90.0, 130.0) / 2.0;
            let mut t = 0.1;
            while t < seconds - 0.6 {
                let beat = ((t - 0.1) / step).round() as i32;
                let hit = beat % 2 == 0;
                let bass = hit || rnd.next() < 0.5;
                if hit {
                    let level = rnd.range(0.3, 0.7);
                    add_drum(&mut c.signal, sr, t, if beat % 4 == 0 { 0 } else { 1 }, level, &mut rnd);
                }
                if bass {
                    let hz = 55.0 * 2f64.powf((rnd.range(0.0, 12.0) as i32) as f64 / 12.0);
                    add_pluck(&mut c.signal, sr, t, hz, 0.35, 0.25, 8);
                    c.onsets.push(t);
                }
                t += step;
            }
            cases.push(c);
        }
        // plucks
        {
            let mut c = Case { name: format!("plucks{tag}"), category: "plucks".into(), sample_rate: sr, signal: vec![0.0; n], onsets: Vec::new() };
            let mut t = 0.1;
            while t < seconds - 0.8 {
                // (the draws in a fixed order: g++'s, which made the round's bank)
                let decay = rnd.range(0.2, 0.6);
                let level = rnd.range(0.15, 0.4);
                let hz = 220.0 * 2f64.powf((rnd.range(-7.0, 12.0) as i32) as f64 / 12.0);
                add_pluck(&mut c.signal, sr, t, hz, level, decay, 20);
                c.onsets.push(t);
                t += rnd.range(0.15, 0.5);
            }
            cases.push(c);
        }
        // legato steps
        {
            let mut c = Case { name: format!("legato{tag}"), category: "legato".into(), sample_rate: sr, signal: vec![0.0; n], onsets: vec![0.1] };
            let mut f0 = vec![0.0f64; n];
            let mut amp = vec![0.0f64; n];
            let note = rnd.range(-5.0, 5.0);
            let t = 0.1;
            let mut next = t + rnd.range(0.3, 0.7);
            let (mut from, mut to) = (note, note);
            let (mut move_start, mut move_len) = (0.0, 0.0);
            for i in 0..n {
                let ti = i as f64 / sr;
                if ti >= next && next < seconds - 0.4 {
                    from = to;
                    let dir = if from > 5.0 {
                        -1.0
                    } else if from < -7.0 {
                        1.0
                    } else if rnd.next() < 0.5 {
                        -1.0
                    } else {
                        1.0
                    };
                    to = from + dir * (rnd.range(1.0, 8.0) as i32) as f64;
                    move_start = ti;
                    move_len = rnd.range(0.005, 0.020);
                    c.onsets.push(ti + 0.5 * move_len);
                    next = ti + rnd.range(0.3, 0.7);
                }
                let u = if move_len > 0.0 { ((ti - move_start) / move_len).clamp(0.0, 1.0) } else { 1.0 };
                let st = from + (to - from) * u + 0.15 * (2.0 * PI * 5.5 * ti).sin();
                f0[i] = 220.0 * 2f64.powf(st / 12.0);
                amp[i] = if ti < t { 0.0 } else { 0.1 * 1.0f64.min((ti - t) / 0.01) * 1.0f64.min((seconds - ti) / 0.05) };
            }
            add_tone(&mut c.signal, sr, &f0, &amp, 1.0);
            cases.push(c);
        }
        // glides and vibrato (only the first onset)
        {
            let mut c = Case { name: format!("glides{tag}"), category: "glides".into(), sample_rate: sr, signal: vec![0.0; n], onsets: vec![0.1] };
            let mut f0 = vec![0.0f64; n];
            let mut amp = vec![0.0f64; n];
            let mut from = rnd.range(-4.0, 4.0);
            let mut to = from;
            let (mut move_start, mut move_len) = (0.0, 1.0);
            let mut next = 0.5;
            for i in 0..n {
                let ti = i as f64 / sr;
                if ti >= next && next < seconds - 1.0 {
                    from = to;
                    let dir = if from > 2.0 {
                        -1.0
                    } else if from < -2.0 {
                        1.0
                    } else if rnd.next() < 0.5 {
                        -1.0
                    } else {
                        1.0
                    };
                    to = from + dir * rnd.range(2.0, 9.0);
                    move_start = ti;
                    move_len = rnd.range(0.15, 0.5);
                    next = ti + move_len + rnd.range(0.4, 0.9);
                }
                let u = ((ti - move_start) / move_len).clamp(0.0, 1.0);
                let shape = 0.5 - 0.5 * (PI * u).cos();
                let vib = (if ti % 2.0 > 1.0 { 0.5 } else { 0.2 }) * (2.0 * PI * 5.0 * ti).sin();
                f0[i] = 220.0 * 2f64.powf((from + (to - from) * shape + vib) / 12.0);
                amp[i] = if ti < 0.1 { 0.0 } else { 0.1 * 1.0f64.min((ti - 0.1) / 0.01) * 1.0f64.min((seconds - ti) / 0.05) };
            }
            add_tone(&mut c.signal, sr, &f0, &amp, 1.0);
            cases.push(c);
        }
        // low glides: a bass voice / cello range (70…130 Hz)
        {
            let mut c = Case { name: format!("lowglide{tag}"), category: "lowglide".into(), sample_rate: sr, signal: vec![0.0; n], onsets: vec![0.1] };
            let mut f0 = vec![0.0f64; n];
            let mut amp = vec![0.0f64; n];
            let mut from = rnd.range(-2.0, 2.0);
            let mut to = from;
            let (mut move_start, mut move_len) = (0.0, 1.0);
            let mut next = 0.5;
            for i in 0..n {
                let ti = i as f64 / sr;
                if ti >= next && next < seconds - 1.0 {
                    from = to;
                    let dir = if from > 2.0 {
                        -1.0
                    } else if from < -2.0 {
                        1.0
                    } else if rnd.next() < 0.5 {
                        -1.0
                    } else {
                        1.0
                    };
                    to = from + dir * rnd.range(2.0, 7.0);
                    move_start = ti;
                    move_len = rnd.range(0.15, 0.5);
                    next = ti + move_len + rnd.range(0.4, 0.9);
                }
                let u = ((ti - move_start) / move_len).clamp(0.0, 1.0);
                let shape = 0.5 - 0.5 * (PI * u).cos();
                let vib = 0.4 * (2.0 * PI * 5.0 * ti).sin();
                f0[i] = 98.0 * 2f64.powf((from + (to - from) * shape + vib) / 12.0);
                amp[i] = if ti < 0.1 { 0.0 } else { 0.1 * 1.0f64.min((ti - 0.1) / 0.01) * 1.0f64.min((seconds - ti) / 0.05) };
            }
            add_tone(&mut c.signal, sr, &f0, &amp, 1.0);
            cases.push(c);
        }
        // sung: steps, glides, re-articulations, vibrato
        {
            let mut c = Case { name: format!("sung{tag}"), category: "sung".into(), sample_rate: sr, signal: vec![0.0; n], onsets: vec![0.1] };
            let mut f0 = vec![0.0f64; n];
            let mut amp = vec![0.0f64; n];
            let mut from = rnd.range(-3.0, 3.0);
            let mut to = from;
            let (mut move_start, mut move_len) = (0.0, 1.0);
            let mut next = 0.6;
            let mut dip = -1.0;
            for i in 0..n {
                let ti = i as f64 / sr;
                if ti >= next && next < seconds - 0.5 {
                    let kind = rnd.range(0.0, 3.0) as i32;
                    from = to;
                    if kind == 0 {
                        // step
                        let dir = if from > 3.0 {
                            -1.0
                        } else if from < -3.0 {
                            1.0
                        } else if rnd.next() < 0.5 {
                            -1.0
                        } else {
                            1.0
                        };
                        to = from + dir * (rnd.range(1.0, 6.0) as i32) as f64;
                        move_start = ti;
                        move_len = rnd.range(0.006, 0.02);
                        c.onsets.push(ti + 0.5 * move_len);
                    } else if kind == 1 {
                        // glide
                        let dir = if from > 3.0 {
                            -1.0
                        } else if from < -3.0 {
                            1.0
                        } else if rnd.next() < 0.5 {
                            -1.0
                        } else {
                            1.0
                        };
                        to = from + dir * rnd.range(2.0, 7.0);
                        move_start = ti;
                        move_len = rnd.range(0.15, 0.35);
                    } else {
                        // re-articulation: a 40 ms dip, same pitch
                        dip = ti;
                        c.onsets.push(ti + 0.040);
                    }
                    next = ti + move_len.max(0.05) + rnd.range(0.35, 0.7);
                }
                let u = ((ti - move_start) / move_len).clamp(0.0, 1.0);
                let shape = if move_len < 0.05 { u } else { 0.5 - 0.5 * (PI * u).cos() };
                f0[i] = 220.0 * 2f64.powf((from + (to - from) * shape + 0.2 * (2.0 * PI * 5.2 * ti).sin()) / 12.0);
                let mut a = if ti < 0.1 { 0.0 } else { 0.1 * 1.0f64.min((ti - 0.1) / 0.01) * 1.0f64.min((seconds - ti) / 0.05) };
                if dip >= 0.0 && ti >= dip && ti < dip + 0.050 {
                    a *= if ti < dip + 0.030 { 1.0 - 0.95 * (ti - dip) / 0.030 } else { 0.05 + 0.95 * (ti - dip - 0.030) / 0.020 };
                }
                amp[i] = a;
            }
            add_tone(&mut c.signal, sr, &f0, &amp, 1.0);
            cases.push(c);
        }
        // chords
        {
            let mut c = Case { name: format!("chords{tag}"), category: "chords".into(), sample_rate: sr, signal: vec![0.0; n], onsets: Vec::new() };
            let mut t = 0.1;
            while t < seconds - 1.0 {
                let root = rnd.range(-6.0, 6.0) as i32 as f64;
                for interval in [0.0, 4.0, 7.0, 12.0] {
                    let decay = rnd.range(0.4, 0.9);
                    add_pluck(&mut c.signal, sr, t, 196.0 * 2f64.powf((root + interval) / 12.0), 0.12, decay, 20);
                }
                c.onsets.push(t);
                t += rnd.range(0.5, 1.1);
            }
            cases.push(c);
        }
    }
    cases
}

#[derive(Clone, Copy, Default)]
struct Score {
    tp: i32,
    fp: i32,
    fn_: i32,
}

impl Score {
    fn f(&self) -> f64 {
        if self.tp == 0 { 0.0 } else { 2.0 * self.tp as f64 / (2 * self.tp + self.fp + self.fn_) as f64 }
    }
}

// one-to-one matching within ±tolerance: true positives, false positives, false negatives
fn score(truth: &[f64], found: &[f64], tolerance: f64) -> Score {
    let mut s = Score::default();
    let mut used = vec![false; found.len()];
    for &t in truth {
        let mut best = -1i32;
        for j in 0..found.len() {
            if !used[j] && (found[j] - t).abs() <= tolerance && (best < 0 || (found[j] - t).abs() < (found[best as usize] - t).abs()) {
                best = j as i32;
            }
        }
        if best >= 0 {
            used[best as usize] = true;
            s.tp += 1;
        } else {
            s.fn_ += 1;
        }
    }
    for &u in &used {
        s.fp += if u { 0 } else { 1 };
    }
    s
}

#[test]
fn warp190ik_pitch_aware_detector_gate_on_the_onset_bank() {
    let mut per: BTreeMap<String, [Score; 3]> = BTreeMap::new();
    for c in bank(4) {
        for law in 0..3u8 {
            let cuts = ts::beats_cuts_of_law(&c.signal, c.sample_rate, law);
            let t: Vec<f64> = cuts.iter().map(|&x| x as f64 / c.sample_rate).collect();
            let s = score(&c.onsets, &t, 0.030);
            let p = per.entry(c.category.clone()).or_insert([Score::default(); 3]);
            p[law as usize].tp += s.tp;
            p[law as usize].fp += s.fp;
            p[law as usize].fn_ += s.fn_;
            // the older laws are the older cuts
            if law < 2 {
                assert_eq!(cuts, ts::beats_cuts(&c.signal, c.sample_rate, law == 1), "{} law {law}", c.name);
            }
        }
    }
    // the gate: nothing worse in any category, the tonal ones much better
    for (category, s) in &per {
        assert!(s[2].f() >= s[1].f(), "{category}");
    }
    assert!(per["legato"][2].f() >= 0.9 && per["legato"][2].f() > per["legato"][1].f() + 0.3);
    assert!(per["sung"][2].f() > per["sung"][1].f());
    assert!(per["glides"][2].fp <= per["glides"][1].fp);
    assert!(per["lowglide"][2].fp < per["lowglide"][1].fp);
    assert_eq!(per["drums"][2].f(), 1.0);
}
