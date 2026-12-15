//! The synthetic loop corpus of `tests/LoopCorpus190kx.h`: drums, tonal parts, mixed loops and one-shots with
//! known tempo and key, for the accuracy tests of the loop analysis.

use lynx_engine::time_stretch::SampleData;

pub const RATE: f64 = 44100.0;
const TWO_PI: f64 = 6.283185307179586;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Drums,
    Tonal,
    Mixed,
    OneShot,
}

#[derive(Clone)]
pub struct Item {
    pub name: String,
    pub style: String,
    pub kind: Kind,
    pub bpm: f64,
    pub half_time_feel: bool,
    pub key_root: i32,
    pub minor: bool,
    pub beats: f64,
    pub audio: SampleData,
}

pub struct Rng {
    s: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self { s: seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) }
    }
    pub fn next(&mut self) -> u32 {
        self.s = self.s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.s >> 33) as u32
    }
    pub fn uniform(&mut self) -> f64 {
        self.next() as f64 / 2147483648.0
    }
    pub fn bipolar(&mut self) -> f64 {
        self.uniform() * 2.0 - 1.0
    }
    pub fn below(&mut self, n: i32) -> i32 {
        (self.next() % n as u32) as i32
    }
}

fn add_kick(out: &mut [f32], at: usize, gain: f32) {
    let n = (0.35 * RATE) as usize;
    let mut phase = 0.0;
    for i in 0..n {
        if at + i >= out.len() {
            break;
        }
        let t = i as f64 / RATE;
        let f = 48.0 + 110.0 * (-t * 30.0).exp();
        phase += TWO_PI * f / RATE;
        out[at + i] += gain
            * ((phase.sin() * (-t * 9.0).exp() + if i < 60 { 0.3 * (1.0 - i as f64 / 60.0) } else { 0.0 }) as f32);
    }
}

fn add_snare(out: &mut [f32], at: usize, gain: f32, rng: &mut Rng) {
    let n = (0.2 * RATE) as usize;
    let mut lp = 0.0;
    for i in 0..n {
        if at + i >= out.len() {
            break;
        }
        let t = i as f64 / RATE;
        let noise = rng.bipolar();
        lp += 0.5 * (noise - lp);
        out[at + i] += gain
            * ((0.7 * lp * (-t * 22.0).exp() + 0.4 * (TWO_PI * 185.0 * t).sin() * (-t * 30.0).exp()) as f32);
    }
}

fn add_hat(out: &mut [f32], at: usize, gain: f32, rng: &mut Rng, open: bool) {
    let n = ((if open { 0.25 } else { 0.05 }) * RATE) as usize;
    let mut prev = 0.0;
    for i in 0..n {
        if at + i >= out.len() {
            break;
        }
        let t = i as f64 / RATE;
        let noise = rng.bipolar();
        let hp = noise - prev;
        prev = noise;
        out[at + i] += gain * (0.35 * hp * (-t * (if open { 12.0 } else { 70.0 })).exp()) as f32;
    }
}

#[derive(Clone, Copy)]
struct Timbre {
    harmonics: i32,
    odd_only: bool,
    decay: f64,
    attack: f64,
    bright: f64,
}

fn add_tone(out: &mut [f32], at: usize, seconds: f64, midi: i32, gain: f32, tb: &Timbre, detune_cents: f64) {
    let f0 = 440.0 * 2.0f64.powf((midi as f64 - 69.0 + detune_cents / 100.0) / 12.0);
    let n = (seconds * RATE) as usize;
    let release = (0.03 * RATE) as usize;
    let attack = ((tb.attack * RATE) as usize).max(1);
    let decay_step = (-tb.decay / RATE).exp();
    let total = (n + release).min(if at < out.len() { out.len() - at } else { 0 });
    let mut env = vec![0.0f64; total];
    let mut d = 1.0;
    for (i, e) in env.iter_mut().enumerate() {
        let mut v = (i as f64 / attack as f64).min(1.0) * d;
        if i >= n {
            v *= 1.0 - (i - n) as f64 / release as f64;
        }
        *e = v;
        d *= decay_step;
    }
    for k in 1..=tb.harmonics {
        if tb.odd_only && k % 2 == 0 {
            continue;
        }
        let f = f0 * k as f64;
        if f > 9000.0 {
            break;
        }
        let a = gain as f64 / (k as f64).powf(tb.bright);
        let w = TWO_PI * f / RATE;
        let (cr, ci) = (w.cos(), w.sin());
        let (mut re, mut im) = (1.0, 0.0);
        for i in 0..total {
            out[at + i] += (a * env[i] * im) as f32;
            let nr = re * cr - im * ci;
            im = re * ci + im * cr;
            re = nr;
            if i & 1023 == 0 {
                let m = 1.0 / (re * re + im * im).sqrt();
                re *= m;
                im *= m;
            }
        }
    }
}

fn scale(minor: bool) -> [i32; 7] {
    if minor { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] }
}

fn triad(root: i32, minor: bool, degree: i32, base: i32) -> [i32; 3] {
    let s = scale(minor);
    let mut out = [0; 3];
    for (i, o) in out.iter_mut().enumerate() {
        let d = degree + 2 * i as i32;
        *o = base + root + s[(d % 7) as usize] + 12 * (d / 7);
    }
    out
}

fn progression(minor: bool, which: i32) -> Vec<i32> {
    const MAJ: [[i32; 4]; 4] = [[0, 4, 5, 3], [0, 3, 4, 0], [1, 4, 0, 5], [0, 5, 3, 4]];
    const MIN: [[i32; 4]; 4] = [[0, 5, 2, 6], [0, 3, 4, 0], [0, 6, 5, 6], [0, 3, 6, 2]];
    let list: &[[i32; 4]] = if minor { &MIN } else { &MAJ };
    list[(which.rem_euclid(list.len() as i32)) as usize].to_vec()
}

fn frame_at(beat: f64, bpm: f64) -> usize {
    (beat * 60.0 / bpm * RATE).round() as usize
}

fn drum_pattern(out: &mut [f32], style: &str, bpm: f64, bars: i32, rng: &mut Rng, gain: f32) {
    let at = |beat: f64, rng: &mut Rng| -> usize {
        let mut f = frame_at(beat, bpm) as f64;
        f += rng.bipolar() * 0.003 * RATE;
        f.max(0.0) as usize
    };
    for bar in 0..bars {
        let b0 = 4.0 * bar as f64;
        if style == "house" {
            for q in 0..4 {
                add_kick(out, at(b0 + q as f64, rng), 0.9 * gain);
                add_hat(out, at(b0 + q as f64 + 0.5, rng), 0.8 * gain, rng, q % 2 == 1);
            }
            add_snare(out, at(b0 + 1.0, rng), 0.6 * gain, rng);
            add_snare(out, at(b0 + 3.0, rng), 0.6 * gain, rng);
            for s in 0..16 {
                if s % 2 == 1 {
                    add_hat(out, at(b0 + s as f64 * 0.25, rng), 0.3 * gain, rng, false);
                }
            }
        } else if style == "rock" {
            add_kick(out, at(b0, rng), 0.9 * gain);
            add_kick(out, at(b0 + 2.0, rng), 0.9 * gain);
            if bar % 2 == 1 {
                add_kick(out, at(b0 + 2.5, rng), 0.7 * gain);
            }
            add_snare(out, at(b0 + 1.0, rng), 0.8 * gain, rng);
            add_snare(out, at(b0 + 3.0, rng), 0.8 * gain, rng);
            for e in 0..8 {
                add_hat(out, at(b0 + e as f64 * 0.5, rng), if e % 2 == 1 { 0.4 } else { 0.6 } * gain, rng, false);
            }
        } else if style == "boombap" || style == "shuffle" {
            let swing = if style == "shuffle" { 0.66 } else { 0.58 };
            add_kick(out, at(b0, rng), 0.9 * gain);
            add_kick(out, at(b0 + 1.0 + swing, rng), 0.6 * gain);
            add_kick(out, at(b0 + 2.75, rng), 0.7 * gain);
            add_snare(out, at(b0 + 1.0, rng), 0.8 * gain, rng);
            add_snare(out, at(b0 + 3.0, rng), 0.8 * gain, rng);
            for q in 0..4 {
                add_hat(out, at(b0 + q as f64, rng), 0.5 * gain, rng, false);
                add_hat(out, at(b0 + q as f64 + swing, rng), 0.35 * gain, rng, false);
            }
        } else if style == "trap" {
            add_kick(out, at(b0, rng), 1.0 * gain);
            add_kick(out, at(b0 + 1.75, rng), 0.8 * gain);
            add_kick(out, at(b0 + 3.5, rng), 0.6 * gain);
            add_snare(out, at(b0 + 2.0, rng), 0.9 * gain, rng);
            for s in 0..16 {
                if s >= 12 && bar % 2 == 1 {
                    add_hat(out, at(b0 + s as f64 * 0.25, rng), 0.35 * gain, rng, false);
                    add_hat(out, at(b0 + s as f64 * 0.25 + 0.125, rng), 0.25 * gain, rng, false);
                    continue;
                }
                add_hat(out, at(b0 + s as f64 * 0.25, rng), if s % 2 == 1 { 0.25 } else { 0.4 } * gain, rng, false);
            }
        } else if style == "dnb" {
            add_kick(out, at(b0, rng), 1.0 * gain);
            add_kick(out, at(b0 + 2.5, rng), 0.8 * gain);
            add_snare(out, at(b0 + 1.0, rng), 0.9 * gain, rng);
            add_snare(out, at(b0 + 3.0, rng), 0.9 * gain, rng);
            for e in 0..8 {
                add_hat(out, at(b0 + e as f64 * 0.5, rng), if e % 2 == 1 { 0.45 } else { 0.3 } * gain, rng, false);
            }
        } else {
            add_kick(out, at(b0, rng), 1.0 * gain);
            add_kick(out, at(b0 + 1.5, rng), 0.7 * gain);
            add_kick(out, at(b0 + 2.25, rng), 0.6 * gain);
            add_snare(out, at(b0 + 1.0, rng), 0.9 * gain, rng);
            add_snare(out, at(b0 + 3.0, rng), 0.9 * gain, rng);
            for s in 0..16 {
                add_hat(
                    out,
                    at(b0 + s as f64 * 0.25, rng),
                    if s % 4 == 0 { 0.45 } else if s % 2 == 1 { 0.25 } else { 0.35 } * gain,
                    rng,
                    false,
                );
            }
        }
    }
}

fn tonal_part(out: &mut [f32], part: &str, root: i32, minor: bool, bpm: f64, bars: i32, prog: i32, rng: &mut Rng, gain: f32) {
    let prg = progression(minor, prog);
    let beat_sec = 60.0 / bpm;
    let sc = scale(minor);
    let saw = Timbre { harmonics: 10, odd_only: false, decay: 0.8, attack: 0.008, bright: 1.0 };
    let square = Timbre { harmonics: 9, odd_only: true, decay: 1.2, attack: 0.004, bright: 1.0 };
    let keys = Timbre { harmonics: 5, odd_only: false, decay: 2.5, attack: 0.003, bright: 1.6 };
    let pluck = Timbre { harmonics: 12, odd_only: false, decay: 5.0, attack: 0.002, bright: 1.1 };
    let pad = Timbre { harmonics: 8, odd_only: false, decay: 0.2, attack: 0.25, bright: 1.3 };
    for bar in 0..bars {
        let degree = prg[(bar % prg.len() as i32) as usize];
        let chord = triad(root, minor, degree, 48 + if root >= 6 { -12 } else { 0 } + 12);
        let b0 = 4.0 * bar as f64;
        if part == "chords" || part == "pad" {
            for n in chord {
                let det = rng.bipolar() * 6.0;
                add_tone(out, frame_at(b0, bpm), 4.0 * beat_sec * 0.98, n, 0.18 * gain, if part == "pad" { &pad } else { &keys }, det);
            }
        } else if part == "stabs" {
            for e in 0..8 {
                if e != 3 && e != 7 {
                    for n in chord {
                        add_tone(out, frame_at(b0 + e as f64 * 0.5, bpm), 0.4 * beat_sec, n, 0.12 * gain, &saw, 0.0);
                    }
                }
            }
        } else if part == "bass" {
            let low = 36 + ((root + sc[degree as usize]) % 12);
            const PATTERN: [i32; 8] = [0, -1, 0, 0, -1, 0, 7, 0];
            for (e, &pat) in PATTERN.iter().enumerate() {
                if pat >= 0 {
                    let note = low + if pat == 7 && minor { 7 } else { pat };
                    add_tone(out, frame_at(b0 + e as f64 * 0.5, bpm), 0.45 * beat_sec, note, 0.35 * gain, &square, 0.0);
                }
            }
        } else if part == "arp" {
            for s in 0..16 {
                const ORDER: [usize; 4] = [0, 1, 2, 1];
                let n = chord[ORDER[s % 4]] + if s >= 8 { 12 } else { 0 };
                add_tone(out, frame_at(b0 + s as f64 * 0.25, bpm), 0.22 * beat_sec, n, 0.15 * gain, &pluck, 0.0);
            }
        } else {
            let mut pos = 0.0f64;
            while pos < 4.0 - 1e-9 {
                let len = if rng.uniform() < 0.5 { 0.5 } else { 1.0 };
                let midi = if bar == bars - 1 && pos >= 3.0 {
                    60 + root
                } else if pos.fract().abs() < 1e-9 {
                    chord[rng.below(3) as usize] + 12
                } else {
                    60 + root + sc[rng.below(7) as usize]
                };
                add_tone(out, frame_at(b0 + pos, bpm), len * beat_sec * 0.9, midi, 0.2 * gain, &saw, 0.0);
                pos += len;
            }
        }
    }
}

fn finish(mut mono: Vec<f32>, stereo: bool) -> SampleData {
    let mut peak = 0.0f32;
    for v in &mono {
        peak = peak.max(v.abs());
    }
    if peak > 0.0 {
        for v in &mut mono {
            *v *= 0.8 / peak;
        }
    }
    let mut s = SampleData { sample_rate: RATE, ..Default::default() };
    s.left = mono.clone();
    if stereo {
        s.right = mono;
    }
    s
}

pub fn drums(style: &str, bpm: f64, bars: i32, seed: u64) -> Item {
    let mut rng = Rng::new(seed);
    let mut it = Item {
        name: String::new(),
        style: style.to_string(),
        kind: Kind::Drums,
        bpm,
        half_time_feel: style == "trap",
        key_root: -1,
        minor: false,
        beats: 4.0 * bars as f64,
        audio: SampleData::default(),
    };
    let mut buf = vec![0.0f32; frame_at(it.beats, bpm)];
    drum_pattern(&mut buf, style, bpm, bars, &mut rng, 1.0);
    it.audio = finish(buf, seed % 2 == 0);
    it.name = format!("drums-{style}-{}", bpm.round() as i32);
    it
}

pub fn note_name(pc: i32) -> &'static str {
    const NAMES: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
    NAMES[pc.rem_euclid(12) as usize]
}

pub fn tonal(part: &str, root: i32, minor: bool, bpm: f64, bars: i32, seed: u64) -> Item {
    let mut rng = Rng::new(seed);
    let mut it = Item {
        name: String::new(),
        style: part.to_string(),
        kind: Kind::Tonal,
        bpm,
        half_time_feel: false,
        key_root: root,
        minor,
        beats: 4.0 * bars as f64,
        audio: SampleData::default(),
    };
    let mut buf = vec![0.0f32; frame_at(it.beats, bpm)];
    if part == "band" {
        tonal_part(&mut buf, "bass", root, minor, bpm, bars, (seed % 4) as i32, &mut rng, 1.0);
        tonal_part(&mut buf, "chords", root, minor, bpm, bars, (seed % 4) as i32, &mut rng, 1.0);
        tonal_part(&mut buf, "melody", root, minor, bpm, bars, (seed % 4) as i32, &mut rng, 1.0);
    } else {
        tonal_part(&mut buf, part, root, minor, bpm, bars, (seed % 4) as i32, &mut rng, 1.0);
    }
    it.audio = finish(buf, seed % 3 == 0);
    it.name = format!("tonal-{part}-{}{}-{}", note_name(root), if minor { "m" } else { "" }, bpm.round() as i32);
    it
}

pub fn mixed(style: &str, root: i32, minor: bool, bpm: f64, bars: i32, seed: u64) -> Item {
    let mut rng = Rng::new(seed);
    let mut it = Item {
        name: String::new(),
        style: style.to_string(),
        kind: Kind::Mixed,
        bpm,
        half_time_feel: style == "trap",
        key_root: root,
        minor,
        beats: 4.0 * bars as f64,
        audio: SampleData::default(),
    };
    let mut buf = vec![0.0f32; frame_at(it.beats, bpm)];
    drum_pattern(&mut buf, style, bpm, bars, &mut rng, 0.8);
    tonal_part(&mut buf, "bass", root, minor, bpm, bars, (seed % 4) as i32, &mut rng, 0.8);
    tonal_part(&mut buf, if seed % 2 == 1 { "stabs" } else { "chords" }, root, minor, bpm, bars, (seed % 4) as i32, &mut rng, 0.8);
    if seed % 3 == 0 {
        tonal_part(&mut buf, "melody", root, minor, bpm, bars, (seed % 4) as i32, &mut rng, 0.7);
    }
    it.audio = finish(buf, true);
    it.name = format!("mixed-{style}-{}{}-{}", note_name(root), if minor { "m" } else { "" }, bpm.round() as i32);
    it
}

pub fn one_shot(chord: bool, root: i32, seed: u64) -> Item {
    let mut rng = Rng::new(seed);
    let mut it = Item {
        name: String::new(),
        style: if chord { "chord-hit".into() } else { "drum-hit".into() },
        kind: Kind::OneShot,
        bpm: 0.0,
        half_time_feel: false,
        key_root: -1,
        minor: false,
        beats: 0.0,
        audio: SampleData::default(),
    };
    let mut buf = vec![0.0f32; (2.5 * RATE) as usize];
    if chord {
        for n in triad(root, false, 0, 60) {
            add_tone(&mut buf, 0, 2.3, n, 0.2, &Timbre { harmonics: 8, odd_only: false, decay: 1.0, attack: 0.004, bright: 1.2 }, 0.0);
        }
    } else {
        add_kick(&mut buf, 0, 1.0);
        add_snare(&mut buf, 0, 0.3, &mut rng);
    }
    it.audio = finish(buf, false);
    it.name = format!("oneshot-{}-{}", it.style, note_name(root));
    it
}

/// The whole corpus, or the small subset the unit tests use. `only` keeps matching groups.
pub fn corpus(small: bool, only: &str) -> Vec<Item> {
    let mut out = Vec::new();
    let wanted = |tag: &str| only.is_empty() || tag.contains(only) || only.contains(tag);
    let mut seed = 190u64;
    const RANGES: [(&str, f64, f64); 7] = [
        ("house", 112.0, 130.0),
        ("rock", 70.0, 180.0),
        ("boombap", 70.0, 100.0),
        ("trap", 130.0, 160.0),
        ("dnb", 160.0, 180.0),
        ("halftime", 70.0, 95.0),
        ("shuffle", 80.0, 140.0),
    ];
    const TEMPOS: [f64; 44] = [
        70.0, 72.0, 75.0, 78.0, 80.0, 84.0, 85.0, 88.0, 90.0, 92.0, 95.0, 98.0, 100.0, 102.0, 105.0, 108.0, 110.0, 112.0,
        115.0, 118.0, 120.0, 122.0, 124.0, 125.0, 126.0, 128.0, 130.0, 132.0, 135.0, 138.0, 140.0, 142.0, 145.0, 148.0,
        150.0, 155.0, 160.0, 165.0, 170.0, 172.0, 174.0, 175.0, 178.0, 180.0,
    ];
    let mut k = 0;
    for &(style, lo, hi) in &RANGES {
        for &bpm in &TEMPOS {
            let take = bpm >= lo && bpm <= hi && (!small || k % 5 == 0);
            if bpm >= lo && bpm <= hi {
                k += 1;
            }
            if take {
                seed += 1;
                if wanted(&format!("drums-{style}")) {
                    out.push(drums(style, bpm, if bpm >= 150.0 { 8 } else if bpm < 85.0 { 2 } else { 4 }, seed));
                }
            }
        }
    }
    const PARTS: [&str; 7] = ["chords", "bass", "melody", "arp", "stabs", "pad", "band"];
    let mut t = 0;
    for part in PARTS {
        for root in 0..12 {
            for minor in [false, true] {
                seed += 1;
                if small && t % 5 != 0 {
                    t += 1;
                    continue;
                }
                t += 1;
                let bpm = 80.0 + ((root * 7 + if minor { 3 } else { 0 }) % 13) as f64 * 5.0;
                if wanted(&format!("tonal-{part}")) {
                    out.push(tonal(part, root, minor, bpm, 4, seed));
                }
            }
        }
    }
    const STYLES: [&str; 6] = ["house", "boombap", "trap", "rock", "dnb", "halftime"];
    let mut m = 0;
    for style in STYLES {
        for root in 0..12 {
            for minor in [false, true] {
                seed += 1;
                if (root + if minor { 5 } else { 0 }) % 3 != 0 {
                    continue;
                }
                let take = !small || m % 4 == 0;
                m += 1;
                if !take {
                    continue;
                }
                let (mut lo, mut hi) = (80.0, 140.0);
                for &(s, l, h) in &RANGES {
                    if s == style {
                        lo = l;
                        hi = h;
                    }
                }
                let bpm = (lo + (hi - lo) * ((root * 5 + if minor { 1 } else { 0 }) % 9) as f64 / 8.0).round();
                if wanted(&format!("mixed-{style}")) {
                    out.push(mixed(style, root, minor, bpm, if bpm >= 150.0 { 8 } else if bpm < 85.0 { 2 } else { 4 }, seed));
                }
            }
        }
    }
    for i in 0..(if small { 2 } else { 6 }) {
        seed += 1;
        if wanted("oneshot") {
            out.push(one_shot(i % 2 == 1, i * 5 % 12, seed));
        }
    }
    out
}
