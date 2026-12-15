//! Port of `src/core/MorphineBank.cpp`: LYNX's own Morphine bank, written from the documented chunks of the plugin's
//! state ("SSLF" + the Mor0 chunk tree, the layout of `lynx-dsp-b`'s Morphine reader). Morphine is additive: the
//! presets are spectra over time.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{set_plugin_state, trims, BankPreset, ParamTable};

type Spectrum = Box<dyn Fn(i32) -> f64>;

struct Frame {
    duration: i32,
    amp: Spectrum,
    detune: Option<Spectrum>,
}

struct Generator {
    frames: Vec<Frame>,
    level: f64,
    loop_start: i32,
    loop_end: i32,
    loop_mode: i32,
    rate: f32,
    pwm_mode: i32,
    pwm_rate: f32,
    detune_range: f32,
    pan_range: f32,
}

impl Default for Generator {
    fn default() -> Self {
        Self {
            frames: vec![Frame { duration: 100, amp: Box::new(|h| if h == 1 { 1.0 } else { 0.0 }), detune: None }],
            level: 1.0,
            loop_start: 0,
            loop_end: 0,
            loop_mode: 0,
            rate: 0.5,
            pwm_mode: 0,
            pwm_rate: 0.3,
            detune_range: 1.0,
            pan_range: 0.0,
        }
    }
}

struct Morphine {
    generators: [Generator; 4],
    /// the morph path: X, Y, duration (A = (0, 1), B = (1, 1), C = (1, 0))
    line: Vec<[f32; 3]>,
    line_loops: bool,
    a: [f32; 40],
    noise: String,
}

impl Default for Morphine {
    fn default() -> Self {
        let mut a = [0.0f32; 40];
        a[0] = 0.62;
        a[3] = -1.0;
        a[4] = 0.2;
        a[5] = 0.5;
        a[6] = 0.5;
        a[8] = 0.2;
        a[9] = 0.1;
        a[10] = 0.4;
        a[11] = 0.9;
        a[12] = 0.3;
        a[13] = 0.4;
        a[14] = 0.5;
        a[15] = 0.15;
        a[17] = 0.5;
        a[18] = 0.6;
        a[19] = 0.1;
        a[20] = 0.45;
        a[21] = 0.5;
        a[23] = 0.5;
        a[24] = 0.4;
        a[25] = 0.6;
        for k in 27..35 {
            a[k] = 0.5;
        }
        a[37] = 0.5;
        Self { generators: std::array::from_fn(|_| Generator::default()), line: vec![[0.0, 1.0, 100.0]], line_loops: false, a, noise: String::new() }
    }
}

impl Morphine {
    fn envelope(&mut self, attack: f32, decay: f32, sustain: f32, release: f32) {
        self.a[9] = attack;
        self.a[10] = decay;
        self.a[11] = sustain;
        self.a[12] = release;
    }
    fn chorus(&mut self) {
        self.a[16] = 1.0;
    }
    fn delay(&mut self) {
        self.a[22] = 1.0;
    }
    fn reverb(&mut self, mix: f32) {
        self.a[26] = 1.0;
        self.a[25] = mix;
    }

    /// The state the plugin saves: "SSLF" + the Mor0 tree.
    fn state(&self, name: &str) -> Vec<u8> {
        let mut s = Bytes::new();
        s.tag("Mor0");
        s.tag("MPR0");
        for g in &self.generators {
            let bytes = generator(g);
            s.sized(&bytes);
        }
        let mut ml = Bytes::new();
        ml.tag("MML0");
        ml.i(self.line.len() as i32);
        ml.i(12);
        let mut total = 0i32;
        for p in &self.line {
            ml.f(p[0] as f64);
            ml.f(p[1] as f64);
            ml.i(p[2] as i32);
            total += p[2] as i32;
        }
        let mut mo = Bytes::new();
        mo.i(0x54);
        mo.i(0);
        mo.i(if self.line_loops { total - self.line.last().unwrap()[2] as i32 } else { 0 });
        mo.i(if self.line_loops { 3 } else { 0 });
        mo.i(0);
        for _ in 0..4 {
            mo.f(1.0); // mixes
        }
        for _ in 0..4 {
            mo.f(0.5); // pans
        }
        for _ in 0..4 {
            mo.i(0); // mutes
        }
        mo.f(0.5);
        mo.f(0.5);
        mo.f(0.5);
        mo.i(0);
        ml.add(&mo.b);
        s.sized(&ml.b);

        let mut md = Bytes::new();
        md.tag("MMD0");
        md.i(4);
        for _ in 0..4 {
            let flat = eg_flat();
            md.sized(&flat);
        }
        let mut mx = Bytes::new();
        mx.i(0x94);
        for _ in 0..24 {
            mx.i(0); // sources, destinations: none
        }
        for _ in 0..12 {
            mx.f(0.5);
        }
        md.add(&mx.b);
        s.sized(&md.b);

        let mut g = Bytes::new();
        g.i(0x5c4);
        for v in self.a {
            g.f(v as f64);
        }
        g.f(0.5);
        g.f(3.0); // noise ratio, noise loop mode
        write_text(&mut g.b, &self.noise, 1024);
        g.b.resize(1200, 0);
        write_text(&mut g.b, name, 256);
        g.f(0.0);
        g.f(1.0);
        g.f(0.0);
        g.f(0.0);
        g.f(0.0); // noise filter off
        s.add(&g.b);

        let mut out = b"SSLF".to_vec();
        let mut sized = Bytes::new();
        sized.sized(&s.b);
        out.extend_from_slice(&sized.b);
        out
    }
}

struct Bytes {
    b: Vec<u8>,
}

impl Bytes {
    fn new() -> Self {
        Self { b: Vec::new() }
    }
    fn i(&mut self, v: i32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn f(&mut self, v: f64) {
        self.b.extend_from_slice(&(v as f32).to_le_bytes());
    }
    fn tag(&mut self, t: &str) {
        let b = t.as_bytes();
        for k in (0..4).rev() {
            self.b.push(*b.get(k).unwrap_or(&0));
        }
    }
    fn add(&mut self, other: &[u8]) {
        self.b.extend_from_slice(other);
    }
    fn sized(&mut self, other: &[u8]) {
        self.i(other.len() as i32);
        self.add(other);
    }
}

fn write_text(dst: &mut Vec<u8>, t: &str, size: usize) {
    let b = t.as_bytes();
    for i in 0..size {
        dst.push(if i < b.len() && i + 1 < size { b[i] } else { 0 });
    }
}

fn array(s: &mut Bytes, value: impl Fn(i32) -> f32) {
    for k in (0..128).step_by(8) {
        let mut mask = 0u8;
        for j in 0..8 {
            if value(k + j).abs() > 1.0e-6 {
                mask |= 1 << j;
            }
        }
        s.b.push(mask);
        for j in 0..8 {
            if (mask >> j) & 1 != 0 {
                s.f(value(k + j) as f64);
            }
        }
    }
}

/// `Morphine::partials`: amplitudes as cube roots, pan, then detune in harmonic numbers.
fn partials(f: &Frame, gain: f64) -> Vec<u8> {
    let mut s = Bytes::new();
    s.tag("MBP0");
    array(&mut s, |k| ((gain * (f.amp)(k + 1)).max(0.0)).cbrt() as f32);
    array(&mut s, |_| 0.0);
    array(&mut s, |k| f.detune.as_ref().map_or(0.0, |d| (d)(k + 1)) as f32);
    s.b
}

fn generator(g: &Generator) -> Vec<u8> {
    let mut sp = Bytes::new();
    sp.tag("MSP0");
    sp.i(g.frames.len() as i32);
    let mut loudest = 1.0e-9f64;
    for f in &g.frames {
        let mut e = 0.0;
        for h in 1..=128 {
            let a = (f.amp)(h).max(0.0);
            e += a * a;
        }
        loudest = loudest.max(e.sqrt());
    }
    let gain = g.level * (0.5 / loudest).min(1.0 / 0.35);
    for f in &g.frames {
        sp.i(f.duration);
        sp.f(1.0);
        let p = partials(f, gain);
        sp.sized(&p);
    }
    let mut opt = Bytes::new();
    opt.i(0x424);
    opt.i(g.loop_start);
    opt.i(g.loop_end);
    opt.i(0);
    opt.i(g.loop_mode);
    opt.f(g.rate as f64);
    opt.f(0.5);
    opt.f(0.5);
    opt.i(0);
    for _ in 0..128 {
        opt.f(0.3); // velocity sensitivity per partial
    }
    for _ in 0..128 {
        opt.f(1.0); // gain per partial
    }
    sp.add(&opt.b);
    let mut zh = Bytes::new();
    zh.tag("MZH0");
    zh.i(1);
    zh.i(128);
    zh.f(1.0);
    zh.sized(&sp.b);
    let mut vc = Bytes::new();
    vc.tag("MVC0");
    vc.sized(&zh.b);
    let mut o = Bytes::new();
    o.i(28);
    o.f(g.pwm_rate as f64);
    o.i(g.pwm_mode);
    o.f(0.0);
    o.i(0);
    o.f(g.detune_range as f64);
    o.f(g.pan_range as f64);
    vc.add(&o.b);
    vc.b
}

fn eg_flat() -> Vec<u8> {
    let mut s = Bytes::new();
    s.tag("MEG0");
    s.i(2);
    s.i(8);
    s.f(1.0);
    s.i(100);
    s.f(1.0);
    s.i(100);
    let mut o = Bytes::new();
    o.i(0x2c);
    o.i(0);
    o.i(0);
    o.i(0);
    o.f(0.0);
    o.i(0);
    o.f(0.5);
    o.i(0);
    o.f(0.5);
    o.f(0.5);
    o.i(0);
    s.add(&o.b);
    s.b
}

// ---- the parameter table of a state (the A block), for round-trip checks -----------------------------------------

fn read_i32(state: &[u8], at: &mut usize) -> Option<i32> {
    let bytes = state.get(*at..*at + 4)?;
    *at += 4;
    Some(i32::from_le_bytes(bytes.try_into().ok()?))
}

fn read_f32(state: &[u8], at: &mut usize) -> Option<f32> {
    let bytes = state.get(*at..*at + 4)?;
    *at += 4;
    Some(f32::from_le_bytes(bytes.try_into().ok()?))
}

fn take_tag(state: &[u8], at: &mut usize, tag: &str) -> bool {
    let b = tag.as_bytes();
    let Some(found) = state.get(*at..*at + 4) else { return false };
    if (0..4).any(|k| found[k] != b[3 - k]) {
        return false;
    }
    *at += 4;
    true
}

fn skip_sized(state: &[u8], at: &mut usize) -> Option<()> {
    let n = read_i32(state, at)?;
    if n < 0 {
        return None;
    }
    *at = at.checked_add(n as usize)?;
    (state.len() >= *at).then_some(())
}

/// The 40 A parameters of a Morphine state (the `g` chunk's table).
pub fn state_params(state: &[u8]) -> Option<[f32; 40]> {
    if state.len() < 8 || &state[0..4] != b"SSLF" {
        return None;
    }
    let mut at = 4usize;
    let tree = read_i32(state, &mut at)?;
    if tree < 0 || at.checked_add(tree as usize)? > state.len() {
        return None;
    }
    if !take_tag(state, &mut at, "Mor0") || !take_tag(state, &mut at, "MPR0") {
        return None;
    }
    for _ in 0..4 {
        skip_sized(state, &mut at)?; // generators
    }
    skip_sized(state, &mut at)?; // morph line
    skip_sized(state, &mut at)?; // modulation matrix
    if read_i32(state, &mut at)? != 0x5c4 {
        return None;
    }
    let mut a = [0.0f32; 40];
    for v in &mut a {
        *v = read_f32(state, &mut at)?;
    }
    Some(a)
}

// ---- spectra ------------------------------------------------------------------------------------------------------

fn formant(h: f64, centre: f64, width: f64) -> f64 {
    (-(h - centre) * (h - centre) / (2.0 * width * width)).exp()
}

fn power(slope: f64, cut: f64) -> Spectrum {
    Box::new(move |h| (h as f64).powf(-slope) * (-(h as f64) / cut).exp())
}

fn odd(slope: f64, cut: f64) -> Spectrum {
    Box::new(move |h| if h & 1 != 0 { (h as f64).powf(-slope) * (-(h as f64) / cut).exp() } else { 0.0 })
}

fn vowel(a: f64, b: f64) -> Spectrum {
    Box::new(move |h| (formant(h as f64, a, 1.6) + 0.6 * formant(h as f64, b, 2.2) + 0.3 * formant(h as f64, 1.0, 0.8)) / (h as f64).sqrt())
}

fn list(v: Vec<f64>) -> Spectrum {
    Box::new(move |h| {
        let i = (h - 1) as usize;
        v.get(i).copied().unwrap_or(0.0)
    })
}

fn scaled(s: Spectrum, g: f64) -> Spectrum {
    Box::new(move |h| g * s(h))
}

fn inharmonic(amount: f64) -> Spectrum {
    Box::new(move |h| amount * ((h - 1) * (h - 1)) as f64)
}

// ---- the presets ---------------------------------------------------------------------------------------------------

fn make(name: &str, category: &str, design: impl FnOnce(&mut Morphine), tags: &[&str]) -> BankPreset {
    let mut m = Morphine::default();
    design(&mut m);
    let trim = 10.0f64.powf(trims::trim_db("Morphine", name) / 20.0);
    for g in &mut m.generators {
        g.level *= trim;
    }
    let state = m.state(name);
    let params = state_params(&state)
        .map(|a| ParamTable::from_pairs(a.iter().enumerate().map(|(i, v)| (i as i32, *v))))
        .unwrap_or_default();
    let has_noise = !m.noise.is_empty();
    BankPreset::new(
        name,
        category,
        tags.iter().map(|s| (*s).to_owned()).collect(),
        params,
        move |c: &mut ChannelDef| {
            set_plugin_state(c, state.clone());
            c.model_params.clear();
            c.sample_path = if has_noise { super::own_data_path(InstrumentKind::Morphine) } else { String::new() };
        },
    )
}

/// `lynx::banks::morphineBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![
        make("Sine to Saw", "Pad", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 150, amp: power(4.0, 1.0e9), detune: None },
                Frame { duration: 150, amp: power(1.4, 30.0), detune: None },
                Frame { duration: 100, amp: power(1.1, 60.0), detune: None },
            ];
            m.generators[0].loop_start = 150;
            m.generators[0].loop_end = 300;
            m.generators[0].loop_mode = 3;
            m.envelope(0.35, 0.5, 1.0, 0.5);
            m.chorus();
            m.reverb(0.6);
        }, &["evolving"]),
        make("Vowel Walk", "Pad", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 120, amp: vowel(3.0, 8.0), detune: None },
                Frame { duration: 120, amp: vowel(5.0, 11.0), detune: None },
                Frame { duration: 120, amp: vowel(2.0, 14.0), detune: None },
                Frame { duration: 60, amp: vowel(4.0, 9.0), detune: None },
            ];
            m.generators[0].loop_end = 360;
            m.generators[0].loop_mode = 3;
            m.envelope(0.3, 0.5, 1.0, 0.45);
            m.chorus();
            m.reverb(0.6);
        }, &["voice"]),
        make("Two Worlds", "Pad", |m| {
            m.generators[0].frames = vec![Frame { duration: 100, amp: odd(1.2, 24.0), detune: None }];
            m.generators[1].frames = vec![Frame { duration: 100, amp: power(1.1, 40.0), detune: None }];
            m.line = vec![[0.0, 1.0, 250.0], [1.0, 1.0, 250.0], [0.0, 1.0, 100.0]];
            m.line_loops = true;
            m.envelope(0.35, 0.5, 1.0, 0.5);
            m.chorus();
            m.reverb(0.6);
        }, &["morph"]),
        make("Glass Drift", "Pad", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 200, amp: list(vec![1.0, 0.0, 0.3, 0.0, 0.25, 0.0, 0.12]), detune: Some(inharmonic(0.004)) },
                Frame { duration: 200, amp: list(vec![1.0, 0.2, 0.0, 0.3, 0.0, 0.2, 0.0, 0.15]), detune: Some(inharmonic(0.008)) },
            ];
            m.generators[0].loop_end = 200;
            m.generators[0].loop_mode = 3;
            m.envelope(0.4, 0.5, 1.0, 0.55);
            m.reverb(0.8);
        }, &["glass"]),
        make("PWM Strings", "Pad", |m| {
            m.generators[0].frames = vec![Frame { duration: 100, amp: power(1.0, 45.0), detune: None }];
            m.generators[0].pwm_mode = 2;
            m.generators[0].pwm_rate = 0.25;
            m.envelope(0.3, 0.5, 1.0, 0.4);
            m.chorus();
            m.reverb(0.6);
        }, &["strings"]),
        make("Breath Choir", "Pad", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 150, amp: vowel(2.0, 6.0), detune: None },
                Frame { duration: 150, amp: vowel(3.0, 7.0), detune: None },
            ];
            m.generators[0].loop_end = 150;
            m.generators[0].loop_mode = 3;
            m.noise = "LYNX Air".to_owned();
            m.a[36] = 0.35;
            m.envelope(0.22, 0.5, 1.0, 0.35);
            m.reverb(0.6);
        }, &["voice", "noise"]),
        make("Organ Full", "Keys", |m| {
            m.generators[0].frames = vec![Frame {
                duration: 100,
                amp: list(vec![1.0, 0.9, 0.7, 0.6, 0.0, 0.5, 0.0, 0.5, 0.0, 0.0, 0.0, 0.2, 0.0, 0.0, 0.0, 0.3]),
                detune: None,
            }];
            m.envelope(0.05, 0.3, 1.0, 0.12);
            m.chorus();
        }, &["organ"]),
        make("Tine Piano", "Keys", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 8, amp: list(vec![1.0, 0.3, 0.1, 0.05, 0.02, 0.02, 0.2, 0.1]), detune: Some(inharmonic(0.003)) },
                Frame { duration: 40, amp: list(vec![1.0, 0.15, 0.05]), detune: None },
                Frame { duration: 250, amp: list(vec![0.7, 0.06]), detune: None },
                Frame { duration: 100, amp: list(vec![0.25]), detune: None },
            ];
            m.envelope(0.0, 0.55, 0.3, 0.35);
            m.chorus();
        }, &["electric piano"]),
        make("Glass Bell", "Keys", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 30, amp: list(vec![1.0, 0.0, 0.6, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.3]), detune: Some(inharmonic(0.011)) },
                Frame { duration: 300, amp: list(vec![0.7, 0.0, 0.25, 0.0, 0.0, 0.1]), detune: Some(inharmonic(0.011)) },
                Frame { duration: 100, amp: list(vec![0.2]), detune: None },
            ];
            m.envelope(0.0, 0.65, 0.0, 0.6);
            m.reverb(0.8);
        }, &["bell"]),
        make("Wooden Bars", "Pluck", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 4, amp: list(vec![1.0, 0.0, 0.0, 0.6, 0.0, 0.0, 0.0, 0.0, 0.0, 0.35]), detune: None },
                Frame { duration: 25, amp: list(vec![0.8, 0.0, 0.0, 0.15]), detune: None },
                Frame { duration: 60, amp: list(vec![0.3]), detune: None },
            ];
            m.envelope(0.0, 0.42, 0.0, 0.3);
            m.reverb(0.5);
        }, &["marimba"]),
        make("Harp Glow", "Pluck", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 10, amp: power(1.2, 20.0), detune: None },
                Frame { duration: 60, amp: power(2.0, 12.0), detune: None },
                Frame { duration: 200, amp: power(3.0, 1.0e9), detune: None },
            ];
            m.envelope(0.0, 0.55, 0.0, 0.45);
            m.reverb(0.6);
        }, &["string"]),
        make("Digital Pluck", "Pluck", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 5, amp: odd(0.7, 40.0), detune: None },
                Frame { duration: 25, amp: odd(1.4, 12.0), detune: None },
                Frame { duration: 60, amp: odd(2.5, 1.0e9), detune: None },
            ];
            m.envelope(0.0, 0.4, 0.0, 0.3);
            m.delay();
        }, &["square"]),
        make("Saw Lead", "Lead", |m| {
            m.generators[0].frames = vec![Frame { duration: 100, amp: power(1.0, 60.0), detune: None }];
            m.a[3] = 0.0;
            m.a[1] = 0.35;
            m.envelope(0.05, 0.4, 1.0, 0.25);
            m.delay();
        }, &["mono"]),
        make("Hollow Lead", "Lead", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 40, amp: odd(1.0, 30.0), detune: None },
                Frame { duration: 100, amp: odd(1.4, 18.0), detune: None },
            ];
            m.envelope(0.08, 0.4, 1.0, 0.25);
            m.delay();
        }, &["square"]),
        make("Talking Lead", "Lead", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 20, amp: vowel(2.0, 9.0), detune: None },
                Frame { duration: 25, amp: vowel(6.0, 12.0), detune: None },
                Frame { duration: 60, amp: vowel(3.0, 7.0), detune: None },
            ];
            m.generators[0].loop_end = 45;
            m.generators[0].loop_mode = 3;
            m.envelope(0.05, 0.4, 1.0, 0.25);
        }, &["voice"]),
        make("Fifth Lead", "Lead", |m| {
            m.generators[0].frames = vec![Frame {
                duration: 100,
                amp: Box::new(|h| {
                    let h = h as f64;
                    (if h as i32 % 2 == 0 { 1.0 / h } else { 0.0 }) + (if h as i32 % 3 == 0 { 0.8 / h } else { 0.0 })
                }),
                detune: None,
            }];
            m.envelope(0.06, 0.4, 1.0, 0.25);
            m.chorus();
        }, &["fifth"]),
        make("Round Bass", "Bass", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 12, amp: power(1.1, 14.0), detune: None },
                Frame { duration: 60, amp: power(2.0, 6.0), detune: None },
            ];
            m.a[5] = 0.25;
            m.envelope(0.0, 0.45, 0.7, 0.2);
        }, &["soft"]),
        make("Reed Bass", "Bass", |m| {
            m.generators[0].frames = vec![Frame { duration: 100, amp: power(1.0, 24.0), detune: None }];
            m.generators[0].pwm_mode = 2;
            m.generators[0].pwm_rate = 0.15;
            m.a[5] = 0.25;
            m.envelope(0.0, 0.4, 0.9, 0.2);
        }, &["pwm"]),
        make("Driven Bass", "Bass", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 30, amp: power(1.0, 24.0), detune: None },
                Frame { duration: 60, amp: power(1.4, 12.0), detune: None },
            ];
            m.a[5] = 0.25;
            m.a[7] = 0.35;
            m.envelope(0.0, 0.4, 0.8, 0.2);
        }, &["overdrive"]),
        make("Gong Cloud", "FX", |m| {
            m.generators[0].frames = vec![
                Frame { duration: 60, amp: power(0.6, 40.0), detune: Some(inharmonic(0.02)) },
                Frame { duration: 300, amp: power(1.0, 20.0), detune: Some(inharmonic(0.023)) },
                Frame { duration: 200, amp: power(2.0, 1.0e9), detune: Some(inharmonic(0.02)) },
            ];
            m.envelope(0.1, 0.75, 0.0, 0.7);
            m.reverb(0.9);
        }, &["metal"]),
        make("Wind Tone", "FX", |m| {
            m.generators[0].frames = vec![Frame { duration: 200, amp: scaled(power(3.0, 1.0e9), 0.5), detune: None }];
            m.noise = "LYNX Air".to_owned();
            m.a[36] = 0.8;
            m.envelope(0.4, 0.5, 1.0, 0.5);
            m.reverb(0.8);
        }, &["noise"]),
        make("Spectral Rise", "FX", |m| {
            for k in 0..8 {
                m.generators[0].frames.push(Frame {
                    duration: 60,
                    amp: Box::new(move |h| formant(h as f64, 1.0 + 3.0 * k as f64, 1.5)),
                    detune: None,
                });
            }
            m.generators[0].frames.remove(0);
            m.envelope(0.2, 0.5, 1.0, 0.5);
            m.delay();
            m.reverb(0.6);
        }, &["evolving"]),
        make("Morph Triangle", "Keys", |m| {
            m.generators[0].frames = vec![Frame { duration: 100, amp: power(1.1, 30.0), detune: None }];
            m.generators[1].frames = vec![Frame { duration: 100, amp: odd(1.1, 20.0), detune: None }];
            m.generators[2].frames = vec![Frame { duration: 100, amp: vowel(3.0, 9.0), detune: None }];
            m.line = vec![[0.0, 1.0, 80.0], [1.0, 1.0, 80.0], [1.0, 0.0, 80.0], [0.0, 1.0, 50.0]];
            m.line_loops = true;
            m.envelope(0.1, 0.4, 1.0, 0.35);
            m.chorus();
        }, &["morph"]),
        make("Detuned Choir", "Pad", |m| {
            m.generators[0].frames = vec![
                Frame {
                    duration: 150,
                    amp: vowel(2.0, 7.0),
                    detune: Some(Box::new(|h| 0.02 * (h as f64 * 2.1).sin())),
                },
                Frame {
                    duration: 150,
                    amp: vowel(3.0, 9.0),
                    detune: Some(Box::new(|h| -0.02 * (h as f64 * 1.7).sin())),
                },
            ];
            m.generators[0].loop_end = 150;
            m.generators[0].loop_mode = 3;
            m.envelope(0.35, 0.5, 1.0, 0.5);
            m.chorus();
            m.reverb(0.6);
        }, &["voice"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Morphine's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Morphine, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 24);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Morphine, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert!(!channel.plugin_state.is_empty(), "{}", preset.name);
            let read = state_params(channel.plugin_state.vec()).unwrap();
            for (index, value) in preset.params.iter() {
                assert_eq!(read[index as usize], value, "{} param {index}", preset.name);
            }
            assert!(channel.model_params.is_empty());
        }
    }

    #[test]
    fn the_noise_presets_name_a_sample_path() {
        let bank = bank();
        for name in ["Breath Choir", "Wind Tone"] {
            let p = bank.iter().find(|p| p.name == name).unwrap();
            let mut channel = ChannelDef { instrument: InstrumentKind::Morphine, ..ChannelDef::default() };
            p.apply(&mut channel);
            assert_eq!(channel.sample_path, "lynxdata:morphine/1", "{name}");
        }
        let p = bank.iter().find(|p| p.name == "Saw Lead").unwrap();
        let mut channel = ChannelDef { instrument: InstrumentKind::Morphine, ..ChannelDef::default() };
        p.apply(&mut channel);
        assert!(channel.sample_path.is_empty());
    }

    #[test]
    fn a_bad_state_has_no_table() {
        assert!(state_params(&[]).is_none());
        assert!(state_params(b"nope").is_none());
        assert!(state_params(b"SSLF\x00\x00\x00\x00").is_none());
    }

    #[test]
    fn partials_writes_only_the_nonzero_harmonics() {
        // C++ array(): one mask byte per 8 harmonics, then a float for each set bit.
        let frame = Frame { duration: 1, amp: list(vec![1.0, 0.0, 0.3, -1.0]), detune: Some(list(vec![0.0, 0.5])) };
        let b = partials(&frame, 1.0);
        assert_eq!(&b[0..4], b"0PBM"); // tag "MBP0", pushed reversed
        assert_eq!(b.len(), 4 + (16 + 2 * 4) + 16 + (16 + 4));
        // amplitudes: h1 and h3 set, the negative h4 is clamped to 0
        assert_eq!(b[4], 0b0000_0101);
        assert_eq!(f32::from_le_bytes(b[5..9].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(b[9..13].try_into().unwrap()), (0.3f64).cbrt() as f32);
        assert_eq!(b[13], 0); // no h9..h16
        // pan: all zero, so 16 mask bytes and no floats
        assert!(b[28..44].iter().all(|&x| x == 0));
        // detune: 0 at h1, 0.5 at h2, 0 after
        assert_eq!(b[44], 0b0000_0010);
        assert_eq!(f32::from_le_bytes(b[45..49].try_into().unwrap()), 0.5);
    }

    #[test]
    fn state_params_ignores_trailing_bytes() {
        // The C++ reader never requires the cursor to reach the end.
        let state = Morphine::default().state("Trailing");
        let a = state_params(&state).unwrap();
        let mut extended = state.clone();
        extended.extend_from_slice(&[1, 2, 3, 4]);
        assert_eq!(state_params(&extended), Some(a));
    }

    #[test]
    fn state_params_rejects_a_broken_tree() {
        let state = Morphine::default().state("Broken");
        assert!(state_params(&state).is_some());

        let mut bad = state.clone();
        bad[4..8].copy_from_slice(&(-1i32).to_le_bytes()); // negative tree size
        assert!(state_params(&bad).is_none());

        let mut bad = state.clone();
        bad[8..12].copy_from_slice(b"xxxx"); // not Mor0
        assert!(state_params(&bad).is_none());

        let mut bad = state.clone();
        bad[12..16].copy_from_slice(b"xxxx"); // not MPR0
        assert!(state_params(&bad).is_none());

        let mut bad = state.clone();
        bad.truncate(state.len() - 1500); // tree size now points past the end
        assert!(state_params(&bad).is_none());

        // walk the sized chunks to the A marker and corrupt it
        let mut at = 8;
        at += 8; // Mor0, MPR0
        for _ in 0..6 {
            let n = i32::from_le_bytes(state[at..at + 4].try_into().unwrap());
            at += 4 + n as usize;
        }
        assert_eq!(i32::from_le_bytes(state[at..at + 4].try_into().unwrap()), 0x5c4);
        let mut bad = state.clone();
        bad[at..at + 4].copy_from_slice(&0i32.to_le_bytes());
        assert!(state_params(&bad).is_none());
    }

    #[test]
    fn the_state_is_framed_and_the_text_fields_keep_a_terminator() {
        let state = Morphine::default().state("Framed");
        assert_eq!(&state[0..4], b"SSLF");
        let tree = i32::from_le_bytes(state[4..8].try_into().unwrap());
        assert_eq!(tree as usize, state.len() - 8);
        assert_eq!(&state[8..12], b"0roM");
        assert_eq!(&state[12..16], b"0RPM");

        // C++ text(): write at most size - 1 bytes, then NUL padding.
        let mut dst = Vec::new();
        write_text(&mut dst, "abcdef", 4);
        assert_eq!(dst, b"abc\0");
        write_text(&mut dst, "xy", 8);
        assert_eq!(&dst[4..], b"xy\0\0\0\0\0\0");
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Morphine));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Morphine, "Morphine").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Morphine);
        assert!(!default.plugin_state.is_empty());
    }
}
