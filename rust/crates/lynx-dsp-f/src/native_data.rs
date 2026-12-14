//! Port of the parts of `src/core/NativeData.{h,cpp}` + `NativeDataSets.cpp` that this crate's engines
//! fall back to: LYNX's own BassDrum table / noises and DrumSynth waves, generated from textbook formulas
//! (no FL data). All deterministic; double math as in the C++.

pub const SCHEME: &str = "lynxdata:";
/// The level of the own BassDrum set (`bassDrumLevel`).
pub const BASS_DRUM_LEVEL: f64 = 0.856;

/// True for a reserved `lynxdata:` path.
pub fn is_own(path: &str) -> bool {
    path.starts_with(SCHEME)
}

/// The own sets this crate knows: engine name → newest revision.
fn own_revision_of(name: &str) -> i64 {
    match name {
        "bassdrum" | "drumsynth" => 1,
        _ => 0,
    }
}

/// True when this crate has a native-data set for `engine`.
pub fn has_own_set(engine: &str) -> bool {
    own_revision_of(engine) != 0
}

/// `lynxdata:<engine>/1` for an engine with an own set, else "".
pub fn own_path(engine: &str) -> String {
    let r = own_revision_of(engine);
    if r == 0 {
        String::new()
    } else {
        format!("{SCHEME}{engine}/{r}")
    }
}

/// The revision of `path` for `engine` (later revisions count as the newest known), 0 when not its path.
pub fn own_revision(engine: &str, path: &str) -> i64 {
    let newest = own_revision_of(engine);
    if newest == 0 || !is_own(path) {
        return 0;
    }
    let head = format!("{SCHEME}{engine}/");
    let Some(tail) = path.strip_prefix(&head) else { return 0 };
    if tail.is_empty() {
        return 0;
    }
    let mut n: i64 = 0;
    for c in tail.bytes() {
        if !c.is_ascii_digit() || n > 100_000 {
            return 0;
        }
        n = n * 10 + (c - b'0') as i64;
    }
    n.min(newest)
}

/// True for a path naming a file of FL's plugins ("...\Plugins\Fruity\..."), either separator / case.
pub fn is_fl_file(path: &str) -> bool {
    let plain = path.to_lowercase().replace('\\', "/");
    plain.contains("/plugins/fruity/")
}

/// The name of one of LYNX's own noises ("LYNX Hiss"; a file of the user's would have an extension).
pub fn is_own_noise(name: &str) -> bool {
    name.starts_with("LYNX ") && !name.contains('.')
}

/// One cycle of a sine at the plugin's rendered level.
pub fn sine_cycle(points: usize) -> Vec<f32> {
    (0..points)
        .map(|i| (BASS_DRUM_LEVEL * (2.0 * std::f64::consts::PI * i as f64 / points as f64).sin()) as f32)
        .collect()
}

fn white(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    (*seed as i32 as f64) / 2147483648.0
}

/// BassDrum noise at 44.1 kHz: metal / clap / crush-crunched by name, else decaying hiss; peak-normalised ×0.9.
pub fn drum_noise(name: &str) -> Vec<f32> {
    let n = name.to_lowercase();
    let has = |w: &str| n.contains(w);
    let rate = 44100.0f64;
    let length = (0.8 * rate) as usize;
    let mut x = vec![0.0f64; length];
    let mut seed = 0x1234567u32;
    if has("metal") {
        // six square waves at the TR-808 cymbal oscillators' frequencies, high-passed, decaying
        const HZ: [f64; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
        let mut last = 0.0;
        let mut y = 0.0;
        let a = (-2.0 * std::f64::consts::PI * 3000.0 / rate).exp();
        for (i, xi) in x.iter_mut().enumerate() {
            let t = i as f64 / rate;
            let mut v = 0.0;
            for &f in &HZ {
                v += if (t * f) % 1.0 < 0.5 { 1.0 } else { -1.0 };
            }
            y = a * (y + v - last);
            last = v;
            *xi = y * (-t / 0.12).exp();
        }
    } else if has("clap") {
        // noise through a 1 kHz band-pass under three bursts 10 ms apart and a tail
        let mut low = 0.0;
        let mut band = 0.0;
        let f = 2.0 * (std::f64::consts::PI * 1000.0 / rate).sin();
        for (i, xi) in x.iter_mut().enumerate() {
            let t = i as f64 / rate;
            let high = white(&mut seed) - low - band;
            band += f * high;
            low += f * band;
            let mut e = 0.0f64;
            for k in 0..3 {
                if t >= 0.01 * k as f64 {
                    e = e.max((-(t - 0.01 * k as f64) / 0.004).exp());
                }
            }
            if t >= 0.03 {
                e = e.max(0.8 * (-(t - 0.03) / 0.06).exp());
            }
            *xi = band * e;
        }
    } else if has("crush") || has("crunch") || has("bit") {
        let mut held = 0.0;
        for (i, xi) in x.iter_mut().enumerate() {
            if i % 12 == 0 {
                held = (white(&mut seed) * 8.0).round() / 8.0; // C++ std::round (half away from zero)
            }
            *xi = held * (-(i as f64) / rate / 0.15).exp();
        }
    } else {
        for (i, xi) in x.iter_mut().enumerate() {
            *xi = white(&mut seed) * (-(i as f64) / rate / 0.12).exp();
        }
    }
    let mut top = 1.0e-9f64;
    for &v in &x {
        top = top.max(v.abs());
    }
    x.iter().map(|&v| (v / top * 0.9) as f32).collect()
}

/// DrumSynth Live's wave `wave` (0…17) as `points` samples at 22.05 kHz: metal, cowbell, hats, cymbals,
/// noises, clicks (the TR-808 cymbal / cowbell circuits), peak-normalised ×0.8.
pub fn drum_synth_wave(wave: i32, points: usize) -> Vec<f32> {
    let rate = 22050.0f64;
    let mut seed = 0x9e3779b9u32.wrapping_add(77u32.wrapping_mul(wave as u32));
    let square = |p: f64| if p - p.floor() < 0.5 { 1.0 } else { -1.0 };
    const METAL: [f64; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
    let mut low = 0.0;
    let mut x = Vec::with_capacity(points.max(1));
    for i in 0..points.max(1) {
        let t = i as f64 / rate;
        let v = if wave == 0 || wave == 2 || wave == 5 || wave == 6 {
            let shift = if wave == 0 { 1.0 } else if wave == 2 { 1.5 } else if wave == 5 { 2.1 } else { 1.8 };
            let mut m = 0.0;
            for &f in &METAL {
                m += square(t * f * shift * (1.0 + 0.03 * wave as f64)) / 6.0;
            }
            (if wave == 5 { 0.4 } else { 0.8 }) * m + (if wave == 5 { 0.6 } else { 0.2 }) * white(&mut seed)
        } else if wave == 1 {
            0.5 * square(t * 540.0) + 0.5 * square(t * 800.0)
        } else if wave == 3 || wave == 4 {
            let nw = white(&mut seed);
            low += 0.5 * (nw - low);
            (nw - low) * (-t / (if wave == 3 { 0.06 } else { 0.5 })).exp()
        } else {
            let nw = white(&mut seed);
            let a = 0.1 + 0.07 * (wave - 7) as f64;
            low += a * (nw - low);
            (if wave % 3 == 0 { low * 2.0 } else if wave % 3 == 1 { nw - low } else { nw })
                * (-t / (0.03 + 0.03 * (wave - 7) as f64)).exp()
        };
        x.push(v);
    }
    let mut top = 1.0e-9f64;
    for &v in &x {
        top = top.max(v.abs());
    }
    x.iter().map(|&v| (0.8 * v / top) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_paths_and_revisions() {
        assert!(is_own("lynxdata:drumsynth/1"));
        assert!(!is_own("C:\\drumsynth_eng_x64.dll"));
        assert!(has_own_set("drumsynth"));
        assert!(has_own_set("bassdrum"));
        assert!(!has_own_set("morphine"));
        assert_eq!(own_path("drumsynth"), "lynxdata:drumsynth/1");
        assert_eq!(own_path("bassdrum"), "lynxdata:bassdrum/1");
        assert_eq!(own_path("morphine"), "");
        assert_eq!(own_revision("drumsynth", "lynxdata:drumsynth/1"), 1);
        assert_eq!(own_revision("drumsynth", "lynxdata:drumsynth/9"), 1); // later counts as newest
        assert_eq!(own_revision("drumsynth", "lynxdata:bassdrum/1"), 0);
        assert_eq!(own_revision("drumsynth", "lynxdata:drumsynth/"), 0);
        assert_eq!(own_revision("drumsynth", "lynxdata:drumsynth/1x"), 0);
        assert!(is_fl_file("C:\\Program Files\\Image-Line\\FL Studio\\Plugins\\Fruity\\DrumSynth Live\\drumsynth_eng_x64.dll"));
        assert!(!is_fl_file("/home/x/plugins/other/x.dll"));
        assert!(is_own_noise("LYNX Hiss"));
        assert!(!is_own_noise("LYNX Hiss.wav"));
        assert!(!is_own_noise("Hiss"));
    }

    #[test]
    fn sine_cycle_is_a_full_period() {
        let s = sine_cycle(4);
        assert_eq!(s.len(), 4);
        assert!(s[0] == 0.0 && (s[1] - 0.856).abs() < 1e-7 && s[2].abs() < 1e-6 && (s[3] + 0.856).abs() < 1e-7);
        assert!(sine_cycle(0).is_empty());
    }

    #[test]
    fn drum_noise_shapes() {
        for name in ["LYNX Metal", "LYNX Clap", "LYNX Crush", "LYNX Hiss", "anything"] {
            let x = drum_noise(name);
            assert_eq!(x.len(), 35280, "{name}"); // 0.8 s at 44.1 kHz
            let peak = x.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
            assert!((peak - 0.9).abs() < 1e-6, "{name} peak {peak}");
            assert!(x[0].abs() < peak || name.contains("Metal") || name.contains("Crush"), "{name}");
        }
        // deterministic
        assert_eq!(drum_noise("LYNX Hiss"), drum_noise("LYNX Hiss"));
    }

    #[test]
    fn drum_synth_waves_are_normalised_and_deterministic() {
        for w in 0..18 {
            let x = drum_synth_wave(w, 64);
            assert_eq!(x.len(), 64);
            let peak = x.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
            assert!((peak - 0.8).abs() < 1e-6, "wave {w} peak {peak}");
            assert!(x.iter().all(|v| v.is_finite()));
        }
        assert_eq!(drum_synth_wave(1, 32), drum_synth_wave(1, 32));
        // the cowbell (wave 1) is a pure ±square mix: bounded by construction
        assert!(drum_synth_wave(1, 8).iter().all(|&v| v.abs() <= 0.8 + 1e-7));
    }
}
