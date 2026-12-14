//! Translation of `tests/LynxDrums190syTests.inc` against the public
//! `lynx_dsp_f::lynx_drums` API.
//! Translated: defaults bit-identical to the old engine (reference kept verbatim below),
//! parameters change the sound, automation moves the engine live, tables/ranges/storage.
//! Skipped: `drums190sy_pages_show_every_parameter` (PluginLayout / plugui instrument layouts
//! for the drum kinds are not reachable as the C++ `plugui::instrumentLayout` table here),
//! `drums190sy_banks` (`banks::bankOf`/`withPreset` for these kinds is not in a public Rust
//! module) and `drums190sy_blx_drum_track_keeps_the_default_sound` (the BLX importer's
//! drum-track mapping is not public in `lynx-formats`).

use lynx_dsp_f::lynx_drums as ld;
use ld::{DrumEngine, DrumKind, Settings, PARAM_COUNT};

// ---- the drum engine before round 190sy (Instruments.cpp at d79cd3725), verbatim apart from names ----

#[derive(Clone)]
struct Noise {
    state: u32,
}
impl Noise {
    fn new() -> Self {
        Self { state: 0x1234_5678 }
    }
    fn next(&mut self) -> f32 {
        let mut s = self.state;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.state = s;
        (s as i32) as f32 * (1.0 / 2147483648.0)
    }
}

fn old_decay(seconds: f64, sr: f64) -> f32 {
    (0.001f64.ln() / (seconds * sr)).exp() as f32
}

fn old_pan(pan: f32, left: &mut f32, right: &mut f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * 3.14159265f32;
    *left = angle.cos() * 1.41421356;
    *right = angle.sin() * 1.41421356;
}

#[derive(Clone)]
struct OldVoice {
    active: bool,
    level: f32,
    velocity: f32,
    phase: f64,
    pitch_env: f64,
    filter_state: f32,
    last_noise: f32,
    last_high_pass: f32,
    age: i32,
    pan_l: f32,
    pan_r: f32,
    pitch_ratio: f64,
}
impl Default for OldVoice {
    fn default() -> Self {
        Self {
            active: false,
            level: 0.0,
            velocity: 0.0,
            phase: 0.0,
            pitch_env: 0.0,
            filter_state: 0.0,
            last_noise: 0.0,
            last_high_pass: 0.0,
            age: 0,
            pan_l: 1.0,
            pan_r: 1.0,
            pitch_ratio: 1.0,
        }
    }
}

struct OldDrum {
    kind: DrumKind,
    sample_rate: f64,
    decay: f32,
    pitch_decay: f64,
    voices: [OldVoice; 4],
    noise: Noise,
    next_pan: f32,
    next_cents: f32,
}

impl OldDrum {
    fn new(kind: DrumKind) -> Self {
        Self {
            kind,
            sample_rate: 44100.0,
            decay: 0.999,
            pitch_decay: 0.999,
            voices: std::array::from_fn(|_| OldVoice::default()),
            noise: Noise::new(),
            next_pan: 0.0,
            next_cents: 0.0,
        }
    }
    fn prepare(&mut self, sr: f64) {
        self.sample_rate = sr;
        let decay_seconds = match self.kind {
            DrumKind::Kick => 0.45,
            DrumKind::Snare => 0.22,
            DrumKind::Clap => 0.30,
            DrumKind::Hat => 0.06,
        };
        self.decay = old_decay(decay_seconds, sr);
        self.pitch_decay = old_decay(if self.kind == DrumKind::Kick { 0.08 } else { 0.03 }, sr) as f64;
        for v in &mut self.voices {
            v.active = false;
        }
    }
    fn note_on(&mut self, velocity: f32) {
        let mut target = 0usize;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                target = i;
                break;
            }
            if v.age > self.voices[target].age {
                target = i;
            }
        }
        let v = &mut self.voices[target];
        *v = OldVoice::default();
        v.active = true;
        v.level = 1.0;
        v.velocity = velocity;
        v.pitch_env = 1.0;
        if self.next_pan != 0.0 {
            let (mut l, mut r) = (0.0, 0.0);
            old_pan(self.next_pan, &mut l, &mut r);
            v.pan_l = l;
            v.pan_r = r;
        }
        if self.next_cents != 0.0 {
            v.pitch_ratio = 2.0f64.powf(self.next_cents as f64 / 1200.0);
        }
        self.next_pan = 0.0;
        self.next_cents = 0.0;
    }
    fn set_next(&mut self, pan: f32, cents: f32) {
        self.next_pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
        self.next_cents = if cents.is_finite() { cents.clamp(-4800.0, 4800.0) } else { 0.0 };
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32], gl: f32, gr: f32) {
        for vi in 0..4 {
            if !self.voices[vi].active {
                continue;
            }
            for i in 0..left.len() {
                // borrow split: velocity/pan read after next_sample mutates the voice
                let vel = self.voices[vi].velocity;
                let (pl, pr) = (self.voices[vi].pan_l, self.voices[vi].pan_r);
                let s = self.next_sample(vi) * vel;
                left[i] += s * gl * pl;
                right[i] += s * gr * pr;
            }
            if self.voices[vi].level < 0.0005 {
                self.voices[vi].active = false;
            }
        }
    }
    fn next_sample(&mut self, vi: usize) -> f32 {
        const TWO_PI: f64 = 6.283185307179586;
        let kind = self.kind;
        let sr = self.sample_rate;
        let decay = self.decay;
        let pitch_decay = self.pitch_decay;
        // compute following C++ order, working on locals copied from the voice
        let mut out = 0.0f32;
        match kind {
            DrumKind::Kick => {
                let v = &mut self.voices[vi];
                let hz = (45.0 + 110.0 * v.pitch_env) * v.pitch_ratio;
                v.phase += TWO_PI * hz / sr;
                out = v.phase.sin() as f32 * v.level;
            }
            DrumKind::Snare => {
                let tone = {
                    let v = &mut self.voices[vi];
                    let hz = (180.0 + 60.0 * v.pitch_env) * v.pitch_ratio;
                    v.phase += TWO_PI * hz / sr;
                    v.phase.sin() as f32 * v.pitch_env as f32
                };
                let n = self.noise_next();
                let v = &mut self.voices[vi];
                let noise = high_pass(v, n);
                out = (0.5f32 * tone + 0.7f32 * noise) * v.level;
            }
            DrumKind::Hat => {
                let n = self.noise_next();
                let v = &mut self.voices[vi];
                out = 0.8 * high_pass(v, n) * v.level;
            }
            DrumKind::Clap => {
                let burst = {
                    let v = &self.voices[vi];
                    let ms = v.age as f64 * 1000.0 / sr;
                    if ms < 30.0 { (-(ms % 10.0) / 2.0).exp() as f32 } else { 1.0 }
                };
                let n = self.noise_next();
                let v = &mut self.voices[vi];
                out = 0.8 * band_pass(v, n) * v.level * burst;
            }
        }
        let v = &mut self.voices[vi];
        v.level *= decay;
        v.pitch_env *= pitch_decay;
        v.age += 1;
        out
    }
    fn noise_next(&mut self) -> f32 {
        self.noise.next()
    }
}

fn high_pass(v: &mut OldVoice, x: f32) -> f32 {
    let y = 0.85f32 * (v.filter_state + x - v.last_noise);
    v.last_noise = x;
    v.filter_state = y;
    y
}
fn band_pass(v: &mut OldVoice, x: f32) -> f32 {
    let hp = high_pass(v, x);
    let y = 0.5f32 * (hp + v.last_high_pass);
    v.last_high_pass = hp;
    y
}

// hits at these samples (velocity, pan, cents): overlaps, a stolen voice, panned and detuned notes
struct Hit {
    at: usize,
    velocity: f32,
    pan: f32,
    cents: f32,
}
const HITS: &[Hit] = &[
    Hit { at: 0, velocity: 1.0, pan: 0.0, cents: 0.0 },
    Hit { at: 3000, velocity: 0.6, pan: 0.0, cents: 0.0 },
    Hit { at: 3100, velocity: 0.8, pan: -0.5, cents: 0.0 },
    Hit { at: 9000, velocity: 0.9, pan: 0.3, cents: 250.0 },
    Hit { at: 9050, velocity: 0.4, pan: 0.0, cents: -700.0 },
    Hit { at: 9100, velocity: 1.0, pan: 0.0, cents: 0.0 },
    Hit { at: 9150, velocity: 0.7, pan: 1.0, cents: 0.0 },
    Hit { at: 30000, velocity: 1.0, pan: 0.0, cents: 0.0 },
];

enum Step<'a> {
    Hit(&'a Hit),
    Block(&'a mut [f32], &'a mut [f32]),
}

fn render_with<F>(length: usize, block: usize, mut step: F) -> Vec<f32>
where
    F: for<'a> FnMut(Step<'a>),
{
    let mut out = vec![0.0f32; length * 2];
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let mut next = 0usize;
    let mut pos = 0usize;
    while pos < length {
        let n = block.min(length - pos);
        while next < HITS.len() && HITS[next].at < pos + n {
            step(Step::Hit(&HITS[next]));
            next += 1;
        }
        for x in l.iter_mut() {
            *x = 0.0;
        }
        for x in r.iter_mut() {
            *x = 0.0;
        }
        step(Step::Block(&mut l[..n], &mut r[..n]));
        for i in 0..n {
            out[2 * (pos + i)] = l[i];
            out[2 * (pos + i) + 1] = r[i];
        }
        pos += block;
    }
    out
}

fn old_render(kind: DrumKind, rate: f64, length: usize, block: usize) -> Vec<f32> {
    let mut d = OldDrum::new(kind);
    d.prepare(rate);
    render_with(length, block, |step| match step {
        Step::Hit(h) => {
            d.set_next(h.pan, h.cents);
            d.note_on(h.velocity);
        }
        Step::Block(l, r) => d.render(l, r, 0.8, 0.7),
    })
}

// mode 0: no configure; 1: configured from empty values; 2: configured with defaults written out
fn new_render(kind: DrumKind, rate: f64, length: usize, block: usize, mode: i32, model: Option<&[f32]>) -> Vec<f32> {
    let mut d = DrumEngine::new(kind);
    let mut owned: Vec<f32> = Vec::new();
    let m: &[f32] = match model {
        Some(m) => m,
        None => {
            if mode >= 1 {
                if mode == 2 {
                    let mut c = Vec::new();
                    for p in ld::params(kind) {
                        ld::set_value(&mut c, kind, p.index, ld::default_value(kind, p.index));
                    }
                    owned = c;
                }
                d.configure(&owned);
            }
            &[]
        }
    };
    if mode >= 1 && model.is_some() {
        d.configure(m);
    }
    d.prepare(rate);
    render_with(length, block, |step| match step {
        Step::Hit(h) => {
            d.set_next_note_expression(h.pan, h.cents);
            d.note_on(h.velocity);
        }
        Step::Block(l, r) => d.render(l, r, 0.8, 0.7),
    })
}

fn bit_identical(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn energy(a: &[f32]) -> f64 {
    a.iter().map(|v| (*v as f64) * (*v as f64)).sum()
}
fn energy_range(a: &[f32], from: usize, to: usize) -> f64 {
    a[from..to.min(a.len())].iter().map(|v| (*v as f64) * (*v as f64)).sum()
}

#[test]
fn drums190sy_defaults_render_bit_identical_to_the_old_engine() {
    for kind in DrumKind::ALL {
        for rate in [44100.0, 48000.0, 96000.0] {
            for block in [64usize, 512] {
                let old = old_render(kind, rate, 48000, block);
                assert!(energy(&old) > 1.0, "reference plays: {:?} {rate} {block}", kind);
                for mode in 0..=2 {
                    let now = new_render(kind, rate, 48000, block, mode, None);
                    assert!(
                        bit_identical(&old, &now),
                        "{} rate {rate} block {block} mode {mode} differs",
                        ld::drum_name(kind)
                    );
                }
            }
        }
    }
}

#[test]
fn drums190sy_parameters_change_the_sound() {
    for kind in DrumKind::ALL {
        let base = new_render(kind, 44100.0, 30000, 256, 1, None);
        for p in ld::params(kind) {
            let mut c: Vec<f32> = Vec::new();
            let d = ld::default_value(kind, p.index);
            let target = if (d - p.high).abs() > (d - p.low).abs() { p.high } else { p.low };
            assert!(ld::set_value(&mut c, kind, p.index, target));
            let moved = new_render(kind, 44100.0, 30000, 256, 1, Some(&c));
            assert!(!bit_identical(&base, &moved), "{}: {} changes nothing", ld::drum_name(kind), p.name);
        }
        let mut silent: Vec<f32> = Vec::new();
        assert!(ld::set_value(&mut silent, kind, ld::param::LEVEL, 0.0));
        assert_eq!(energy(&new_render(kind, 44100.0, 30000, 256, 1, Some(&silent))), 0.0);
        let mut longer: Vec<f32> = Vec::new();
        assert!(ld::set_value(
            &mut longer,
            kind,
            ld::param::AMP_DECAY,
            ld::default_value(kind, ld::param::AMP_DECAY) * 3.0
        ));
        // the tail after the first hit's first 50 ms, before the next hit at sample 3000
        let e_long = energy_range(&new_render(kind, 44100.0, 3000, 256, 1, Some(&longer)), 2 * 2205, 2 * 3000);
        let e_base = energy_range(&new_render(kind, 44100.0, 3000, 256, 1, None), 2 * 2205, 2 * 3000);
        assert!(e_long > e_base, "{}: {e_long} !> {e_base}", ld::drum_name(kind));
    }
}

#[test]
fn drums190sy_automation_moves_the_engine_live() {
    // set_parameter (0..1 over the range) acts on the next block without a rebuild
    let mut kick = DrumEngine::new(DrumKind::Kick);
    kick.prepare(44100.0);
    kick.note_on(1.0);
    let mut l = vec![0.0f32; 256];
    let mut r = vec![0.0f32; 256];
    kick.render(&mut l, &mut r, 1.0, 1.0);
    kick.set_parameter(ld::param::LEVEL, 0.0); // Level 0 %
    l.iter_mut().for_each(|x| *x = 0.0);
    r.iter_mut().for_each(|x| *x = 0.0);
    kick.render(&mut l, &mut r, 1.0, 1.0);
    assert!(l.iter().all(|v| *v == 0.0));
    kick.set_parameter(ld::param::SNAPS, 1.0); // not a kick parameter: ignored
    kick.set_parameter(ld::param::LEVEL, 0.5); // 100 %
    l.iter_mut().for_each(|x| *x = 0.0);
    r.iter_mut().for_each(|x| *x = 0.0);
    kick.render(&mut l, &mut r, 1.0, 1.0);
    assert!(l.iter().any(|v| *v != 0.0));
}

#[test]
fn drums190sy_tables_ranges_and_storage() {
    assert_eq!(ld::params(DrumKind::Kick).len(), 5);
    assert_eq!(ld::params(DrumKind::Snare).len(), 8);
    assert_eq!(ld::params(DrumKind::Clap).len(), 5);
    assert_eq!(ld::params(DrumKind::Hat).len(), 3);
    for kind in DrumKind::ALL {
        let mut model: Vec<f32> = Vec::new();
        let mut previous: i32 = -1;
        for p in ld::params(kind) {
            assert!((p.index as i32) > previous && p.index < PARAM_COUNT, "sorted, in the index space");
            previous = p.index as i32;
            let d = ld::default_value(kind, p.index);
            assert!(d.is_finite() && d >= p.low && d <= p.high);
            // empty values read as the defaults
            assert_eq!(ld::value(&model, kind, p.index), d);
        }
        for p in ld::params(kind) {
            // a value01 write reads back as raw(0.25), out of range clamps
            assert!(ld::set_value(&mut model, kind, p.index, p.raw(0.25)));
            assert!((ld::value(&model, kind, p.index) - p.raw(0.25)).abs() < 1e-3);
            assert!(ld::set_value(&mut model, kind, p.index, p.high * 10.0) && ld::value(&model, kind, p.index) == p.high);
        }
        assert_eq!(model.len(), PARAM_COUNT);
        // a parameter the drum doesn't have is refused (NaN default = no such parameter)
        for i in 0..PARAM_COUNT {
            if !ld::default_value(kind, i).is_finite() {
                assert!(!ld::set_value(&mut model, kind, i, 1.0));
            }
        }
    }
    // the exact defaults (the old engine's constants)
    let s = ld::settings_of(DrumKind::Snare, &[]);
    assert_eq!(s.max_hz - s.min_hz, 60.0);
    assert_eq!(s.min_hz, 180.0);
    assert_eq!(s.amp_decay_ms / 1000.0, 0.22);
    assert_eq!(s.pitch_decay_ms / 1000.0, 0.03);
    assert_eq!(s.body, 0.5f32);
    assert_eq!(s.snap, 0.7f32);
    assert_eq!(s.high_pass, 0.85f32);
    assert_eq!(s.level, 1.0f32);
    let _: Settings = s;
    let k = ld::settings_of(DrumKind::Kick, &[]);
    assert_eq!(k.max_hz - k.min_hz, 110.0);
    assert_eq!(k.min_hz, 45.0);
    assert_eq!(k.amp_decay_ms / 1000.0, 0.45);
    assert_eq!(k.pitch_decay_ms / 1000.0, 0.08);
    let c = ld::settings_of(DrumKind::Clap, &[]);
    assert_eq!((c.snaps as f64) * c.spread_ms, 30.0);
    assert_eq!(c.spread_ms, 10.0);
    assert_eq!(c.amp_decay_ms / 1000.0, 0.3);
    assert_eq!(ld::settings_of(DrumKind::Hat, &[]).amp_decay_ms / 1000.0, 0.06);
}
