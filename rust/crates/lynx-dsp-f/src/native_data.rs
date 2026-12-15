//! Port of the parts of `src/core/NativeData.{h,cpp}` + `NativeDataSets.cpp` that this crate's engines
//! fall back to: LYNX's own BassDrum table / noises and DrumSynth waves, generated from textbook formulas
//! (no FL data). All deterministic; double math as in the C++. Also the remaining pure-logic generators
//! of `NativeDataSets.cpp` (pulse cycles, saws, bass string, guitar picks/chords, glide lengths,
//! triangle / white noise, the Morphine noise layer) and `toxicHarmonic` of `NativeWavesGms.cpp`;
//! `gmsWave` lives in `lynx-editors`. Also `NativeData.cpp`'s FL-install locating
//! (`setFactoryData` / `factoryData` / `locate`).

use std::sync::Mutex;

pub const SCHEME: &str = "lynxdata:";
/// The level of the own BassDrum set (`bassDrumLevel`).
pub const BASS_DRUM_LEVEL: f64 = 0.856;
/// `bassPulseLevel` (Transistor Bass pulse cycles).
pub const BASS_PULSE_LEVEL: f64 = 0.88;
/// `miniSynthLevel` (the falling saw's Fourier series).
pub const MINI_SYNTH_LEVEL: f64 = 0.865;
/// `sawerLevel` (Sawer's falling-saw cycle).
pub const SAWER_LEVEL: f64 = 0.507;
/// `keplerNoiseLevel` (Kepler's white noise).
pub const KEPLER_NOISE_LEVEL: f64 = 1.32;
/// `bassStringLevel` (BooBass' plucked string).
pub const BASS_STRING_LEVEL: f64 = 1.17;

const PI: f64 = std::f64::consts::PI;

/// True for a reserved `lynxdata:` path.
pub fn is_own(path: &str) -> bool {
    path.starts_with(SCHEME)
}

/// The own sets of `NativeData.cpp`'s `ownSets` table: engine name → newest
/// revision (every set is revision 1). Names are the C++ table's, keyed by
/// string here as elsewhere in this module.
pub const OWN_SETS: [(&str, i64); 13] = [
    ("transistorbass", 1),
    ("minisynth", 1),
    ("sawer", 1),
    ("bassdrum", 1),
    ("gms", 1),
    ("morphine", 1),
    ("kepler", 1),
    ("toxic", 1),
    ("drumsynth", 1),
    ("boobass", 1),
    ("slayer", 1),
    ("keplerexo", 1),
    ("flkeys", 1),
];

fn own_revision_of(name: &str) -> i64 {
    OWN_SETS.iter().find(|(n, _)| *n == name).map(|&(_, r)| r).unwrap_or(0)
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

static FACTORY_DATA: Mutex<String> = Mutex::new(String::new());

/// Serialises the tests that set the process-wide factory folder (`set_factory_data` above).
#[cfg(test)]
pub(crate) static FACTORY_TEST_LOCK: Mutex<()> = Mutex::new(());

fn factory_lock() -> std::sync::MutexGuard<'static, String> {
    FACTORY_DATA.lock().unwrap_or_else(|e| e.into_inner())
}

/// This computer's FL installation (`FlPathRoots::factoryData`; "" = none).
pub fn set_factory_data(folder: &str) {
    *factory_lock() = folder.to_string();
}

/// The FL installation set by [`set_factory_data`].
pub fn factory_data() -> String {
    factory_lock().clone()
}

fn exists(path: &str) -> bool {
    !path.is_empty() && std::path::Path::new(path).exists()
}

fn ascii_lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// `tail` ("\Plugins\Fruity\…", either separator) under `root`, its names matched ignoring case
/// (FL writes them for a case-insensitive file system); "" when it is not there.
fn under(root: &str, tail: &str) -> String {
    let separator = if root.contains('\\') { '\\' } else { '/' };
    let mut at = root.trim_end_matches(['/', '\\']).to_string();
    let mut part = String::new();
    let mut step = |part: &mut String, at: &mut String| -> bool {
        if part.is_empty() {
            return true;
        }
        if part == "." || part == ".." {
            // never out of the installation
            return false;
        }
        let mut next = format!("{at}{separator}{part}");
        if !exists(&next) {
            let mut found = false;
            if let Ok(entries) = std::fs::read_dir(&*at) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if ascii_lower(&name) == ascii_lower(part) {
                        next = format!("{at}{separator}{name}");
                        found = true;
                        break;
                    }
                }
            }
            if !found {
                return false;
            }
        }
        *at = next;
        part.clear();
        true
    };
    for c in tail.chars() {
        if c != '/' && c != '\\' {
            part.push(c);
        } else if !step(&mut part, &mut at) {
            return String::new();
        }
    }
    if step(&mut part, &mut at) { at } else { String::new() }
}

/// The file (or folder) to read for a channel's path: itself when it exists, else the same file of
/// this computer's FL installation (matched from "Plugins\Fruity\" on), else the path unchanged.
/// Reserved paths come back unchanged.
pub fn locate(path: &str) -> String {
    if path.is_empty() || is_own(path) || exists(path) {
        return path.to_string();
    }
    // FL's spelling on a system with '/' separators
    if path.contains('\\') {
        let local = path.replace('\\', "/");
        if exists(&local) {
            return local;
        }
    }
    let plain = ascii_lower(path).replace('\\', "/");
    const MARKER: &str = "/plugins/fruity/";
    let Some(at) = plain.rfind(MARKER) else { return path.to_string() };
    let root = factory_data();
    if root.is_empty() {
        return path.to_string();
    }
    let there = under(&root, &path[at..]);
    if there.is_empty() { path.to_string() } else { there }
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

/// Transistor Bass' "303 Pulse": `count` single cycles at `rate`, longest first, one per semitone
/// from 16.35 Hz up: the engine's saw through a saturating transistor stage and a 10 Hz coupling,
/// zero mean (`bassPulseCycles`).
pub fn bass_pulse_cycles(rate: f64, count: i32) -> Vec<Vec<f32>> {
    const LOWEST: f64 = 16.351597831287414; // C0
    let gain = 10.0f64.powf(36.9 / 20.0);
    const OVER: i32 = 16;
    let mut out = Vec::new();
    for k in 0..count {
        let hz = LOWEST * (2.0f64).powf(k as f64 / 12.0);
        let n = ((rate / hz).round() as i32).max(8) as usize;
        let shape = |p: f64| {
            let p = p - p.floor();
            -(gain * (1.0 - 2.0 * p) + 4.37).tanh()
        };
        let mut x = vec![0.0f64; n];
        for i in 0..n {
            let (mut v, mut w) = (0.0, 0.0);
            for j in -OVER + 1..OVER {
                let g = 0.5 + 0.5 * (PI * j as f64 / OVER as f64).cos();
                v += g * shape((i as f64 + j as f64 / OVER as f64) / n as f64);
                w += g;
            }
            x[i] = v / w;
        }
        // the high-pass in its steady state: run until it repeats
        let a = (-2.0 * PI * 10.0 / rate).exp();
        let turns = 2 + (14.0 * rate / (2.0 * PI * 10.0) / n as f64).ceil() as i32;
        let mut cycle = vec![0.0f32; n];
        let (mut y, mut last) = (0.0f64, *x.last().unwrap_or(&0.0));
        for _ in 0..turns {
            for i in 0..n {
                y = a * (y + x[i] - last);
                last = x[i];
                cycle[i] = y as f32;
            }
        }
        let sum: f64 = cycle.iter().map(|&v| v as f64).sum();
        for v in cycle.iter_mut() {
            *v = ((*v as f64 - sum / n as f64) * BASS_PULSE_LEVEL) as f32;
        }
        out.push(cycle);
    }
    out
}

/// MiniSynth's oscillator: 1024 cosine amplitudes and phases, the Fourier series of a falling saw
/// (`fallingSaw`): returns `(amplitude, phase)`.
pub fn falling_saw() -> (Vec<f32>, Vec<f32>) {
    let mut amplitude = vec![0.0f32; 1024];
    let phase = vec![(-0.5 * PI) as f32; 1024];
    for h in 1..=1024 {
        amplitude[h - 1] = (MINI_SYNTH_LEVEL / (PI * h as f64)) as f32;
    }
    (amplitude, phase)
}

fn make_saw_cycle() -> Vec<f32> {
    const N: usize = 8192;
    const HARMONICS: usize = 2048;
    let sine: Vec<f64> = (0..N).map(|i| (2.0 * PI * i as f64 / N as f64).sin()).collect();
    let mut x = vec![0.0f64; N];
    for h in 1..=HARMONICS {
        let a = (0.5 + 0.5 * (PI * h as f64 / (HARMONICS + 1) as f64).cos()) * 2.0 / (PI * h as f64);
        for i in 0..N {
            x[i] += a * sine[((h * i) as u64 & (N as u64 - 1)) as usize];
        }
    }
    x.iter().map(|&v| (v * SAWER_LEVEL) as f32).collect()
}

/// Sawer's oscillator: one cycle of 8192 points of a band-limited falling saw (`sawCycle`).
pub fn saw_cycle() -> Vec<f32> {
    use std::sync::OnceLock;
    static CYCLE: OnceLock<Vec<f32>> = OnceLock::new();
    CYCLE.get_or_init(make_saw_cycle).clone()
}

/// One zone of `bass_string` (BooBass): its root above C0 and the attack / loop samples.
pub struct BassZone {
    pub semitone: i32,
    pub attack: Vec<f32>,
    pub loop_: Vec<f32>,
}

/// BooBass: the six zones of its multisample, an electric bass string computed as a plucked
/// string's partials (`bassString`).
pub fn bass_string() -> Vec<BassZone> {
    const RATE: f64 = 16000.0;
    let mut zones = Vec::new();
    for semitone in [16, 21, 26, 31, 36, 41] {
        let hz = 16.351597831287414 * (2.0f64).powf(semitone as f64 / 12.0);
        let cycles = (0.7 * hz).floor();
        let n = (cycles * RATE / hz).round() as usize;
        let top = (0.45 * RATE / hz) as i32;
        let top = top.min(40);
        let partial = |h: i32, t: f64| {
            let hf = h as f64;
            let pluck = (PI * hf * 0.17).sin() / hf;
            let rest = (PI * hf * 0.17).sin() / (hf * hf) * (-hf / 9.0).exp();
            rest + (pluck - rest) * (-t * (4.0 + 1.6 * hf)).exp()
        };
        let mut attack = vec![0.0f32; n + 1];
        for (i, a) in attack.iter_mut().enumerate() {
            let t = i as f64 / RATE;
            let mut v = 0.0;
            for h in 1..=top {
                v += partial(h, t) * (2.0 * PI * h as f64 * cycles * i as f64 / n as f64).sin();
            }
            *a = (BASS_STRING_LEVEL * v * (1.0 - (-t / 0.0015).exp())) as f32;
        }
        let mut loop_ = vec![0.0f32; 2048];
        for (i, l) in loop_.iter_mut().enumerate() {
            let mut v = 0.0;
            for h in 1..=top {
                v += partial(h, 0.7) * (2.0 * PI * h as f64 * i as f64 / 2048.0).sin();
            }
            *l = (BASS_STRING_LEVEL * v) as f32;
        }
        zones.push(BassZone { semitone, attack, loop_: loop_ });
    }
    zones
}

/// FL Slayer: a pick's push on a string, by index (harder picks are shorter and brighter),
/// as 16-bit samples (`guitarPick`).
pub fn guitar_pick(index: i32) -> Vec<i16> {
    let hardness = (index % 7) as f64 / 6.0;
    let length = 0.012 + 0.010 * (index / 7) as f64;
    let n = ((44100.0 * length * 2.5) as i32).max(0) as usize;
    let mut seed = 0x51ed27u32.wrapping_add(991u32.wrapping_mul(index as u32));
    let (mut a, mut b, mut top) = (0.0f64, 0.0f64, 1.0e-9f64);
    let mut x = vec![0.0f64; n];
    for (i, xi) in x.iter_mut().enumerate() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let c = 0.12 + 0.7 * hardness;
        a += c * (seed as i32 as f64 / 2147483648.0 - a);
        b += c * (a - b);
        let t = i as f64 / 44100.0;
        *xi = b * (-t / length).exp() * (1.0 - (-t / 0.0004).exp());
        top = top.max(xi.abs());
    }
    x.iter().map(|&v| (v / top * 24000.0).round() as i16).collect()
}

/// FL Slayer: the chord of `root` as semitones (root–fifth–octave–third shape) (`guitarChord`).
pub fn guitar_chord(root: i32) -> Vec<i32> {
    [0, 7, 12, 16, 19, 24].iter().map(|&d| root + d).collect()
}

/// FL Slayer: the note lengths of the two glide modes, in twelfths of a beat (`glideLengths`).
pub fn glide_lengths(dynamic: bool) -> Vec<f32> {
    if dynamic {
        vec![8.0, 4.0, 2.5, 2.0, 1.3, 1.0, 0.5]
    } else {
        vec![3.0, 6.0, 9.0, 12.0, 18.0, 24.0, 48.0]
    }
}

/// Kepler: a triangle LFO (one cycle, −1…1, rising from 0) (`triangleCycle`).
pub fn triangle_cycle(points: usize) -> Vec<f32> {
    (0..points)
        .map(|i| {
            let p = i as f64 / points as f64;
            (if p < 0.25 { 4.0 * p } else if p < 0.75 { 2.0 - 4.0 * p } else { 4.0 * p - 4.0 }) as f32
        })
        .collect()
}

/// Kepler: white noise as 16-bit samples (`whiteNoise16`).
pub fn white_noise16(points: usize) -> Vec<i16> {
    let mut seed = 0x13579bdu32;
    (0..points)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed as i32 as f64 / 2147483648.0 * 32767.0 * 0.35 * KEPLER_NOISE_LEVEL).round() as i16
        })
        .collect()
}

/// Morphine: the noise layer of that name, at 44.1 kHz (`noiseLayer`): a word that says a hit
/// or a click gives `drum_noise`; "brown" or "low" gives brown noise; else steady white noise,
/// two seconds that loop.
pub fn noise_layer(name: &str) -> Vec<f32> {
    let n = name.to_lowercase();
    for word in ["hit", "click", "clap", "pop", "pluck", "metal", "bell", "conga", "castanet", "drop"] {
        if n.contains(word) {
            return drum_noise(name);
        }
    }
    let brown = n.contains("brown") || n.contains("low");
    let mut seed = 0x2468aceu32;
    let mut low = 0.0f64;
    (0..88200)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let white = seed as i32 as f64 / 2147483648.0;
            low += 0.02 * (white - low);
            (if brown { 5.0 * low } else { 0.5 * white }) as f32
        })
        .collect()
}

fn toxic_amplitude(w: i32, n: i32) -> f64 {
    let hf = n as f64;
    let odd = if n & 1 != 0 { 1.0 } else { 0.0 };
    let formant = |centre: f64, width: f64| (-(hf - centre) * (hf - centre) / (2.0 * width * width)).exp();
    if w == 2 {
        1.0 / hf
    } else if w == 3 {
        odd / hf
    } else if w == 4 {
        odd / (hf * hf)
    } else if w <= 8 {
        (PI * hf * (0.40 - 0.07 * (w - 5) as f64)).sin().abs() / hf
    } else if w <= 12 {
        (-hf / (4.0 * (w - 8) as f64)).exp() / hf
    } else if w <= 16 {
        if n <= 16 && (n & (n - 1)) == 0 {
            (0.9 - 0.12 * (w - 13) as f64).powf(hf.log2())
        } else if n == 3 * (w - 12) {
            0.3
        } else {
            0.0
        }
    } else if w <= 21 {
        (formant(2.0 + 2.0 * (w - 17) as f64, 1.5) + 0.5 * formant(8.0 + 3.0 * (w - 17) as f64, 2.0)) / hf.sqrt()
    } else if w <= 25 {
        if n == 1 {
            1.0
        } else if n == 3 + (w - 22) * 2 {
            0.6
        } else if n == 7 + (w - 22) * 4 {
            0.4
        } else if n == 17 + (w - 22) * 5 {
            0.25
        } else {
            0.0
        }
    } else if w <= 29 {
        (1.0 + (hf * (0.5 + 0.35 * (w - 26) as f64)).cos()) / (2.0 * hf.powf(0.8))
    } else {
        (if n * (w * 7 + 3) % 11 < 5 { 1.0 } else { 0.1 }) / hf.sqrt()
    }
}

/// Toxic Biohazard's built-in waves 2…32: amplitude of harmonic `h` (1…128) of LYNX's own wave
/// `wave`, each wave scaled so the cycle peaks near 1 (`toxicHarmonic`); 0 outside.
pub fn toxic_harmonic(wave: i32, harmonic: i32) -> f32 {
    if !(2..=32).contains(&wave) || !(1..=128).contains(&harmonic) {
        return 0.0;
    }
    let sum: f64 = (1..=128).map(|h| toxic_amplitude(wave, h).powi(2)).sum();
    let g = 0.67 / sum.max(1.0e-9).sqrt();
    (g * toxic_amplitude(wave, harmonic)) as f32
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
        // The full ownSets table of NativeData.cpp (all revision 1).
        for (name, rev) in OWN_SETS {
            assert!(has_own_set(name), "{name}");
            assert_eq!(own_path(name), format!("lynxdata:{name}/{rev}"));
            assert_eq!(own_revision(name, &format!("lynxdata:{name}/1")), rev);
            assert_eq!(own_revision(name, &format!("lynxdata:{name}/9")), rev); // later = newest
        }
        assert!(!has_own_set("no-such-engine"));
        assert_eq!(own_path("no-such-engine"), "");
        assert_eq!(own_revision("no-such-engine", "lynxdata:no-such-engine/1"), 0);
        assert_eq!(own_path("drumsynth"), "lynxdata:drumsynth/1");
        assert_eq!(own_path("bassdrum"), "lynxdata:bassdrum/1");
        assert_eq!(own_path("morphine"), "lynxdata:morphine/1");
        assert_eq!(own_path("keplerexo"), "lynxdata:keplerexo/1");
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

    /// Port of the C++ `noflnatives190rh_paths` locate checks (`tests/Noflnatives190rhTests.inc`):
    /// a file of FL's named where FL was on another computer is found in this computer's
    /// installation, names ignoring case, and never outside it.
    #[test]
    fn fl_install_locating() {
        let _guard = FACTORY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use std::fs;
        let tag = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        );
        let root = std::env::temp_dir().join(format!("lynx-noflnatives-{tag}"));
        let folder = root.join("Plugins").join("Fruity").join("Generators").join("Transistor Bass");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Engine_x64.dll");
        fs::write(&file, b"x").unwrap();
        let outside = root.parent().unwrap().join(format!("lynx-noflnatives-outside-{tag}.txt"));
        fs::write(&outside, b"x").unwrap();

        struct Installation(String);
        impl Drop for Installation {
            fn drop(&mut self) {
                set_factory_data(&self.0);
            }
        }

        let before = factory_data();
        let _restore = Installation(before);
        set_factory_data(&root.to_string_lossy());
        let here = file.to_string_lossy().into_owned();
        let elsewhere = "D:\\Music\\FL Studio 2025\\Plugins\\Fruity\\Generators\\transistor bass\\engine_x64.dll";
        let found = locate(elsewhere);
        assert!(std::path::Path::new(&found).exists(), "{found}");
        assert!(fs::canonicalize(&found).unwrap() == fs::canonicalize(&file).unwrap());
        assert_eq!(locate(&here), here); // where it is
        let own = own_path("bassdrum");
        assert_eq!(locate(&own), own);
        assert_eq!(locate(""), "");
        let gone = "D:\\FL\\Plugins\\Fruity\\Generators\\Nope\\x.dll";
        let other = "D:\\Samples\\kick.wav";
        assert_eq!(locate(gone), gone);
        assert_eq!(locate(other), other);
        let out = format!("D:\\FL\\Plugins\\Fruity\\..\\..\\..\\{}", outside.file_name().unwrap().to_string_lossy());
        assert_eq!(locate(&out), out); // never out of the installation

        set_factory_data("");
        assert_eq!(locate(gone), gone);

        fs::remove_file(&outside).unwrap();
        fs::remove_dir_all(&root).unwrap();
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

    /// Port of the C++ `noflnatives190rh_transistor_bass_pulse_cycles` checks (44100/55 kept
    /// whole; the 192000/57 case is sampled at the first cycles to bound the test's cost).
    #[test]
    fn bass_pulse_cycles_are_zero_mean_and_shrink() {
        for (rate, count) in [(44100.0, 55), (192000.0, 3)] {
            let cycles = bass_pulse_cycles(rate, count);
            assert_eq!(cycles.len(), count as usize);
            for (k, c) in cycles.iter().enumerate() {
                let (sum, energy): (f64, f64) =
                    c.iter().fold((0.0, 0.0), |(s, e), &v| (s + v as f64, e + (v as f64).powi(2)));
                assert!((sum / c.len() as f64).abs() < 1e-4, "rate {rate} cycle {k} mean {}", sum / c.len() as f64);
                let rms = (energy / c.len() as f64).sqrt();
                assert!((0.4..1.3).contains(&rms), "rate {rate} cycle {k} rms {rms}");
                assert!(k == 0 || c.len() < cycles[k - 1].len(), "longest first");
                assert!(c.iter().all(|v| v.is_finite()));
            }
        }
        assert!(bass_pulse_cycles(44100.0, 0).is_empty());
    }

    #[test]
    fn falling_saw_series() {
        let (amp, phase) = falling_saw();
        assert_eq!(amp.len(), 1024);
        assert_eq!(phase.len(), 1024);
        assert!((amp[0] - (MINI_SYNTH_LEVEL / PI) as f32).abs() < 1e-9);
        assert!((amp[1023] - (MINI_SYNTH_LEVEL / (PI * 1024.0)) as f32).abs() < 1e-12);
        assert!(phase.iter().all(|&p| p == (-0.5 * PI) as f32));
    }

    #[test]
    fn saw_cycle_shape() {
        let x = saw_cycle();
        assert_eq!(x.len(), 8192);
        assert_eq!(x[0], 0.0);
        assert!(x.iter().all(|v| v.is_finite()));
        let peak = x.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        assert!((0.45..0.6).contains(&peak), "peak {peak}"); // C++ value 0.5129…
        assert_eq!(x, saw_cycle());
    }

    #[test]
    fn bass_string_zones() {
        let zones = bass_string();
        assert_eq!(zones.len(), 6);
        let semis: Vec<i32> = zones.iter().map(|z| z.semitone).collect();
        assert_eq!(semis, [16, 21, 26, 31, 36, 41]);
        for z in &zones {
            assert_eq!(z.loop_.len(), 2048);
            assert!(!z.attack.is_empty());
            assert_eq!(z.attack[0], 0.0); // the (1 − exp(−t/0.0015)) onset factor at t = 0
            assert!(z.attack.iter().chain(&z.loop_).all(|v| v.is_finite()));
            let peak = z.loop_.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
            assert!(peak > 0.05 && peak < 2.0, "semitone {} loop peak {peak}", z.semitone);
        }
        assert_eq!(bass_string()[0].attack.len(), zones[0].attack.len());
    }

    #[test]
    fn guitar_picks_chords_and_glides() {
        for index in [0, 3, 6, 7, 13, 28] {
            let p = guitar_pick(index);
            let expect_len = (44100.0 * (0.012 + 0.010 * (index / 7) as f64) * 2.5) as usize;
            assert_eq!(p.len(), expect_len, "index {index}");
            // peak-normalised to ±24000 by construction
            assert_eq!(p.iter().map(|v| v.unsigned_abs()).max(), Some(24000), "index {index}");
            assert_eq!(p, guitar_pick(index));
        }
        assert_eq!(guitar_chord(0), [0, 7, 12, 16, 19, 24]);
        assert_eq!(guitar_chord(40), [40, 47, 52, 56, 59, 64]);
        assert_eq!(glide_lengths(false), [3.0, 6.0, 9.0, 12.0, 18.0, 24.0, 48.0]);
        assert_eq!(glide_lengths(true), [8.0, 4.0, 2.5, 2.0, 1.3, 1.0, 0.5]);
    }

    #[test]
    fn triangle_and_white_noise() {
        assert_eq!(triangle_cycle(4), [0.0, 1.0, 0.0, -1.0]);
        assert!(triangle_cycle(0).is_empty());
        let w = white_noise16(8);
        assert_eq!(w.len(), 8);
        // pinned by the C++ seed/step (0x13579bd, LCG 1664525/1013904223, ×32767×0.35×1.32)
        assert_eq!(w[..3], [14915, -2873, -14361]);
        assert_eq!(w, white_noise16(8));
    }

    #[test]
    fn noise_layer_dispatch() {
        // a hit word delegates to drumNoise (0.8 s, peak 0.9)
        let hit = noise_layer("Stick Hit");
        assert_eq!(hit.len(), 35280);
        let peak = hit.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        assert!((peak - 0.9).abs() < 1e-6);
        for name in ["brown wash", "Low Rumble", "steady"] {
            let x = noise_layer(name);
            assert_eq!(x.len(), 88200, "{name}"); // two seconds at 44.1 kHz
            assert!(x.iter().all(|v| v.is_finite()), "{name}");
            assert_eq!(x, noise_layer(name), "{name}");
        }
    }

    #[test]
    fn toxic_harmonics() {
        // wave 2 (saw): 0.67 / sqrt(Σ 1/h²) at h = 1
        assert!((toxic_harmonic(2, 1) - 0.523637).abs() < 1e-6, "{}", toxic_harmonic(2, 1));
        assert_eq!(toxic_harmonic(3, 2), 0.0); // square: even harmonics silent
        assert_eq!(toxic_harmonic(4, 2), 0.0); // triangle likewise
        for w in 2..=32 {
            for h in [1, 2, 3, 5, 64, 128] {
                assert!(toxic_harmonic(w, h).is_finite(), "wave {w} h {h}");
            }
        }
        assert_eq!(toxic_harmonic(1, 1), 0.0);
        assert_eq!(toxic_harmonic(33, 1), 0.0);
        assert_eq!(toxic_harmonic(2, 0), 0.0);
        assert_eq!(toxic_harmonic(2, 129), 0.0);
    }
}
