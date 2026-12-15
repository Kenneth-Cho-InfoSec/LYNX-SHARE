//! Port of `src/core/HarmorBank.cpp`: LYNX's own Harmor bank. Each preset designs a `Patch` (two parts, the
//! global block) and is written as the plugin state from the documented layout (REA_rodada11 §4.1,
//! REA_rodada34 §1: parameters by index, 43 articulators, 26 shaping curves). Harmor is additive: the presets
//! need no FL data.

#![allow(dead_code)] // the helper names every panel field; a preset uses a subset

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_b::harmor_patch;
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

const PART_PARAMS: usize = 386;
const GLOBAL_PARAMS: usize = 53;

#[derive(Clone)]
struct Envelope {
    on: bool,
    attack: f64,
    decay: f64,
    sustain: f64,
    release: f64,
}

impl Default for Envelope {
    fn default() -> Self {
        Self { on: false, attack: 0.0, decay: 0.0, sustain: 1.0, release: 0.1 }
    }
}

type Points = Vec<(f64, f64)>; // step from the point before, value

#[derive(Clone)]
struct Part {
    on: bool,
    p: [i32; PART_PARAMS],
    combo: [i32; 19], // the integers of the 0x4B block
    volume: Envelope,
    filter: Envelope, // articulators 1 and 4 (filter 1's envelope: p56 is its amount)
    curves: Vec<Points>,
}

impl Default for Part {
    fn default() -> Self {
        let mut p = [0i32; PART_PARAMS];
        for (i, v) in [
            (9, 1024),
            (11, 1000),
            (12, 1000),
            (18, 500),
            (20, 1000),
            (28, 500),
            (29, 256),
            (34, 1),
            (37, 128),
            (38, 128),
            (40, 10000),
            (41, 1),
            (42, 10000),
            (43, 1),
            (44, 6000),
            (46, 500),
            (49, -200),
            (52, 8192),
            (54, 250),
            (59, 250),
            (64, 8192),
            (66, 250),
            (71, 250),
            (75, 1000),
            (78, 5000),
            (89, 1000),
            (92, 1000),
            (94, 1000),
        ] {
            p[i] = v;
        }
        for a in 0..31 {
            // the knobs of articulators 0…30: the envelope's four, the LFO's four
            for k in 0..8 {
                p[95 + 8 * a + k] = if k == 2 { 0 } else if k < 4 { 128 } else if k == 4 { 40898 } else { 0 };
            }
        }
        let mut combo = [0i32; 19];
        combo[2] = 100; // amplitude glide
        combo[7] = 1; // harmonics in a row (not octaves)
        combo[10] = 200; // phaser
        combo[15] = 100; // resonance shapes
        combo[16] = 100;
        let flat = |y: f64| vec![(0.0, y), (1.0, y)];
        let level = [0.25, 0.5, 0.25, 0.25, 0.5, 0.0, 0.5, 0.5, 0.5, 0.5, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 0.5, 0.25, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let mut curves: Vec<Points> = level.iter().map(|&y| flat(y)).collect();
        curves[5] = vec![(0.0, 1.0), (0.4, 0.0), (0.6, 0.0)]; // the first harmonics are the protected ones
        curves[7] = vec![(0.0, 0.5), (1.0, 1.0)];
        curves[10] = vec![(0.0, 1.0), (1.0, 0.0)];
        curves[11] = curves[10].clone();
        curves[14] = vec![(0.0, 1.0), (1.0, 0.6)]; // a pluck: high harmonics die first
        curves[15] = vec![(0.0, 0.0), (0.5, 1.0), (0.5, 0.0)];
        Self { on: true, p, combo, volume: Envelope::default(), filter: Envelope::default(), curves }
    }
}

impl Part {
    /// Level of harmonic `h` (1 = its natural 1/h) of timbre `t`, the first `count` of them; what follows is `rest`.
    fn timbre(&mut self, t: usize, count: i32, level: impl Fn(i32) -> f64, rest: f64) {
        let y = |v: f64| 0.25 * v.clamp(0.0, 16.0).sqrt();
        let mut c = Points::new();
        for h in 1..=count {
            c.push((if h == 1 { 0.0 } else { 1.0 / 515.0 }, y(level(h))));
        }
        c.push((1.0 / 515.0, y(rest)));
        c.push(((515.0 - count as f64) / 515.0, y(rest)));
        self.curves[2 + t] = c;
    }
}

#[derive(Clone)]
struct Patch {
    a: Part,
    b: Part,
    g: [i32; GLOBAL_PARAMS],
}

impl Default for Patch {
    fn default() -> Self {
        let mut g = [0i32; GLOBAL_PARAMS];
        for (i, v) in [
            (0, 256),
            (1, 256),
            (2, 256),
            (10, 500),
            (11, 1000),
            (12, 1000),
            (15, 1000),
            (20, 1000),
            (21, 1100),
            (24, 1050),
            (26, 50),
            (27, 64),
            (28, 440),
            (29, 800),
            (30, 0),
            (31, 400),
            (33, 400),
            (34, 300),
            (35, 64),
            (36, 64),
            (37, 64),
            (38, 500),
            (41, 400),
            (42, 144),
            (44, 600),
            (47, 1050),
        ] {
            g[i] = v;
        }
        let mut b = Part::default();
        b.on = false;
        Self { a: Part::default(), b, g }
    }
}

#[derive(Default)]
struct Writer {
    out: Vec<u8>,
}

impl Writer {
    fn i(&mut self, v: i32) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn f(&mut self, v: f32) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn d(&mut self, v: f64) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    /// header: flags, on, decay point, loop point, sustain point
    fn curve(&mut self, kind: i32, points: &[(f64, f64)], header: [i32; 5]) {
        self.i(kind);
        self.i(3);
        self.i(points.len() as i32);
        for &(dx, y) in points {
            self.d(dx);
            self.d(y);
            self.f(0.0); // tension
            self.i(0); // plain segment, no arpeggio mark
        }
        for h in header {
            self.i(h);
        }
    }
    fn articulator(&mut self, k: usize, e: &Envelope) {
        // the neutral value of a map: 1 where articulators multiply, the middle where they add (REA_rodada34 §1.12)
        const ADDING: [usize; 14] = [0, 4, 5, 12, 13, 15, 17, 18, 24, 27, 29, 33, 36, 40];
        let neutral = if ADDING.contains(&k) { 0.5 } else { 1.0 };
        self.i(3);
        self.i(0);
        self.f(1.0);
        self.f(1.0);
        if e.on {
            let bottom = if neutral == 0.5 { 0.5 } else { 0.0 };
            let at = |v: f64| bottom + (1.0 - bottom) * v;
            // a step of 1 lasts half a second
            self.curve(
                1,
                &[
                    (0.0, at(if e.attack > 0.0 { 0.0 } else { 1.0 })),
                    (2.0 * e.attack, at(1.0)),
                    (2.0 * e.decay, at(e.sustain)),
                    (2.0 * e.release, at(0.0)),
                ],
                [0, 1, 1, -1, 2],
            );
        } else {
            let y = if neutral == 0.5 { 0.5 } else { 1.0 };
            self.curve(1, &[(0.0, y)], [0, 0, -1, -1, -1]);
        }
        for v in [128, 128, 0, 128] {
            self.i(v);
        }
        self.curve(2, &[(0.0, 0.75)], [0, 0, -1, -1, -1]);
        for v in [40898, 0, 0, 0, 0] {
            self.i(v);
        }
        for _ in 0..9 {
            self.curve(3, &[(0.0, neutral), (1.0, neutral)], [0, -1, -1, -1, -1]);
        }
    }
    fn part(&mut self, part: &Part) {
        let size_at = self.out.len();
        self.i(0);
        for v in part.p {
            self.i(v);
        }
        for m in 0..12 {
            self.i(m); // the modules in their natural order
        }
        let mut combos = [0u8; 0x4b];
        for (i, v) in part.combo.iter().take(17).enumerate() {
            combos[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        combos[0x30..0x34].copy_from_slice(&1.0f32.to_le_bytes()); // EQ mix
        combos[0x44] = if part.on { 1 } else { 0 };
        self.out.extend_from_slice(&combos);
        for k in 0..43 {
            let e = if k == 1 {
                &part.volume
            } else if k == 4 {
                &part.filter
            } else {
                &Envelope::default()
            };
            self.articulator(k, e);
        }
        for c in &part.curves {
            self.curve(3, c, [0, -1, -1, -1, -1]);
        }
        // an empty image (REA_rodada75 §1.1): version, mode, loop mode, gain, loop start / end / crossfade, columns, rows,
        // three planes of no pixels; then no file name
        for _ in 0..3 {
            self.i(0);
        }
        self.f(0.0);
        for v in [-1.0, -1.0, 0.0] {
            self.d(v);
        }
        for _ in 0..2 + 3 {
            self.i(0);
        }
        self.out.push(0);
        let size = (self.out.len() - size_at - 4) as i32;
        self.out[size_at..size_at + 4].copy_from_slice(&size.to_le_bytes());
    }
}

fn write(patch: &Patch) -> Vec<u8> {
    let mut w = Writer::default();
    w.i(0x130003);
    w.i(7); // part A, part B, the global block
    w.part(&patch.a);
    w.part(&patch.b);
    for v in patch.g {
        w.i(v);
    }
    for v in 0..6 {
        w.i(v); // the effects in their natural order
    }
    let mut rest = [0u8; 0x3d];
    rest[24..28].copy_from_slice(&200i32.to_le_bytes()); // control rate: 2 ms
    rest[0x39] = 1; // smoothed X / Y / Z
    w.out.extend_from_slice(&rest);
    w.out.push(0); // no text
    w.out.push(1);
    w.out
}

fn make(
    name: &str,
    category: &str,
    design: impl FnOnce(&mut Patch),
    tags: &[&str],
) -> BankPreset {
    let mut patch = Patch::default();
    design(&mut patch);
    let params = ParamTable::from_pairs(
        patch.a.p.iter().enumerate().map(|(i, &v)| (i as i32, v as f32)).chain(
            patch.g.iter().enumerate().map(|(i, &v)| ((PART_PARAMS + i) as i32, v as f32)),
        ),
    );
    let state = write(&patch);
    BankPreset::new(name, category, tags.iter().map(|t| (*t).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear(); // (no compressor preset)
        c.sample_path.clear();
    })
}

fn volume(p: &mut Part, a: f64, d: f64, s: f64, r: f64) {
    p.volume = Envelope { on: true, attack: a, decay: d, sustain: s, release: r };
}

/// Filter 1 closed to `knob` (0…1), opened by its envelope by `amount` (0…1).
fn lowpass(p: &mut Part, knob: f64, amount: f64, resonance: f64, a: f64, d: f64, s: f64, r: f64) {
    p.p[52] = (8192.0 * knob).round() as i32;
    p.p[56] = (1000.0 * amount).round() as i32;
    p.p[57] = (1000.0 * resonance).round() as i32;
    p.filter = Envelope { on: amount > 0.0, attack: a, decay: d, sustain: s, release: r };
}

fn unison(p: &mut Part, voices: i32, detune: i32, pan: i32) {
    p.p[34] = voices;
    p.p[35] = 1;
    p.p[37] = pan;
    p.p[38] = detune;
    p.p[0] = 0;
    p.p[1] = 1000; // random start
}

fn chorus(p: &mut Patch) {
    p.g[32] = 3;
}

fn reverb(p: &mut Patch, wet: i32) {
    p.g[22] = 1;
    p.g[31] = wet;
}

fn delay(p: &mut Patch) {
    p.g[39] = 1;
    p.g[40] = 2;
    p.g[44] = 500;
}

fn bell(h: i32, at: f64, width: f64) -> f64 {
    (-0.5 * (h as f64 - at) * (h as f64 - at) / (width * width)).exp()
}

/// `lynx::banks::harmorBank`.
pub fn bank() -> Vec<BankPreset> {
    let odd = |h: i32| if h % 2 != 0 { 1.0 } else { 0.0 };
    vec![
        make("Plain Saw", "Init", |p| { volume(&mut p.a, 0.002, 0.2, 1.0, 0.1); p.g[11] = 357; }, &[]),
        make("Soft Square", "Init", |p| { p.a.timbre(0, 64, odd, 0.0); volume(&mut p.a, 0.002, 0.2, 1.0, 0.1); p.g[11] = 471; }, &[]),
        make("Sub Weight", "Bass", |p| { p.a.timbre(0, 12, |h| 1.0 / h as f64, 0.0); p.a.p[5] = 600; volume(&mut p.a, 0.003, 0.4, 0.8, 0.08); p.g[11] = 751; }, &["sub"]),
        make("Filter Bass", "Bass", |p| { lowpass(&mut p.a, 0.22, 0.35, 0.25, 0.0, 0.35, 0.15, 0.2); volume(&mut p.a, 0.002, 0.5, 0.8, 0.08); p.g[11] = 793; }, &[]),
        make("Rubber Bass", "Bass", |p| { p.a.timbre(0, 64, odd, 0.0); lowpass(&mut p.a, 0.2, 0.3, 0.2, 0.0, 0.18, 0.0, 0.1); volume(&mut p.a, 0.002, 0.3, 0.7, 0.06); p.g[11] = 793; }, &["short"]),
        make("Wide Reese", "Bass", |p| { unison(&mut p.a, 5, 120, 160); lowpass(&mut p.a, 0.45, 0.0, 0.1, 0.0, 0.0, 0.0, 0.0); volume(&mut p.a, 0.01, 0.3, 1.0, 0.15); p.a.p[13] = 400; p.g[11] = 773; }, &["detuned"]),
        make("Formant Bass", "Bass", |p| { p.a.timbre(0, 24, |h| 0.4 + 3.0 * bell(h, 6.0, 1.5) + 2.0 * bell(h, 14.0, 2.0), 0.0); volume(&mut p.a, 0.003, 0.4, 0.8, 0.1); p.g[11] = 720; }, &[]),
        make("Straight Lead", "Lead", |p| { unison(&mut p.a, 3, 60, 128); volume(&mut p.a, 0.004, 0.3, 0.9, 0.12); p.a.p[45] = 60; delay(p); p.g[11] = 471; }, &[]),
        make("Seven Saws", "Lead", |p| { unison(&mut p.a, 7, 150, 192); volume(&mut p.a, 0.005, 0.4, 0.9, 0.2); reverb(p, 350); p.g[11] = 533; }, &["supersaw"]),
        make("Hollow Lead", "Lead", |p| { p.a.timbre(0, 96, odd, 0.0); p.a.p[45] = 80; volume(&mut p.a, 0.01, 0.4, 0.85, 0.15); p.g[11] = 576; }, &[]),
        make("Stretched Lead", "Lead", |p| { p.a.p[26] = 60; unison(&mut p.a, 2, 40, 128); volume(&mut p.a, 0.004, 0.3, 0.9, 0.15); p.g[11] = 468; }, &["prism"]),
        make("Pluck Saw", "Pluck", |p| { p.a.p[75] = 620; volume(&mut p.a, 0.001, 1.2, 0.0, 0.4); p.g[11] = 601; }, &[]),
        make("Pluck Stack", "Pluck", |p| { p.a.p[75] = 560; unison(&mut p.a, 5, 110, 180); volume(&mut p.a, 0.001, 1.0, 0.0, 0.3); delay(p); p.g[11] = 549; }, &[]),
        make("Glass Pluck", "Pluck", |p| { p.a.timbre(0, 32, |h| if h == 1 { 1.0 } else if h % 5 == 0 { 2.5 } else { 0.1 }, 0.0); volume(&mut p.a, 0.001, 0.8, 0.0, 0.5); reverb(p, 450); p.g[11] = 716; }, &[]),
        make("Drawbars", "Keys", |p| { p.a.timbre(0, 16, |h| if [1, 2, 3, 4, 6, 8].contains(&h) { 0.7 * h as f64 } else { 0.0 }, 0.0); p.a.p[5] = 500; volume(&mut p.a, 0.004, 0.1, 1.0, 0.05); chorus(p); p.g[11] = 190; }, &["organ"]),
        make("Soft Keys", "Keys", |p| { p.a.timbre(0, 12, |h| 1.0 / (h * h) as f64 + if h == 7 { 0.5 } else { 0.0 }, 0.0); volume(&mut p.a, 0.002, 1.6, 0.1, 0.4); p.g[11] = 793; }, &[]),
        make("Tine Bell", "Keys", |p| { p.a.p[42] = 14100; p.a.timbre(0, 12, |h| if [1, 3, 6].contains(&h) { 1.0 } else { 0.05 }, 0.0); volume(&mut p.a, 0.001, 2.0, 0.0, 1.5); reverb(p, 400); p.g[11] = 722; }, &["inharmonic"]),
        make("Slow Saws", "Pad", |p| { unison(&mut p.a, 7, 110, 192); lowpass(&mut p.a, 0.5, 0.15, 0.05, 1.5, 2.0, 0.6, 1.5); volume(&mut p.a, 0.8, 1.0, 1.0, 1.2); reverb(p, 500); p.g[11] = 791; }, &[]),
        make("Blurred Pad", "Pad", |p| { p.a.p[21] = 1050; p.a.p[22] = 1050; p.a.p[23] = 1500; unison(&mut p.a, 5, 80, 180); volume(&mut p.a, 0.4, 1.0, 1.0, 1.5); reverb(p, 500); p.g[11] = 627; }, &["blur"]),
        make("Voices Aah", "Pad", |p| { p.a.timbre(0, 40, |h| 0.15 + 2.5 * bell(h, 3.0, 1.5) + 2.0 * bell(h, 6.0, 1.5) + 1.2 * bell(h, 14.0, 3.0), 0.02); unison(&mut p.a, 6, 70, 170); volume(&mut p.a, 0.4, 1.0, 1.0, 0.8); reverb(p, 500); p.g[11] = 381; }, &["choir"]),
        make("Phased Pad", "Pad", |p| { p.a.p[76] = 800; p.a.p[78] = 4000; p.a.p[80] = 1500; unison(&mut p.a, 4, 90, 170); volume(&mut p.a, 0.5, 1.0, 1.0, 1.0); chorus(p); p.g[11] = 458; }, &["phaser"]),
        make("Two Layers", "Pad", |p| { p.b.on = true; unison(&mut p.a, 5, 100, 180); volume(&mut p.a, 0.6, 1.0, 1.0, 1.0); p.b.timbre(0, 64, odd, 0.0); p.b.p[40] = 20000; volume(&mut p.b, 1.2, 1.0, 0.8, 1.2); reverb(p, 400); p.g[11] = 581; }, &["part B"]),
        make("Bent Metal", "FX", |p| { p.a.p[26] = 500; p.a.timbre(0, 40, |h| if h % 3 == 1 { 1.0 } else { 0.2 }, 0.0); volume(&mut p.a, 0.001, 2.5, 0.0, 2.0); reverb(p, 500); p.g[11] = 637; }, &["prism"]),
        make("Octave Cloud", "FX", |p| { p.a.combo[7] = 0; p.a.p[42] = 30000; p.a.timbre(0, 24, |h| 0.3 * h as f64, 0.0); p.a.p[13] = 600; unison(&mut p.a, 4, 60, 180); volume(&mut p.a, 0.2, 1.0, 1.0, 1.0); reverb(p, 500); p.g[11] = 595; }, &["octaves"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Harmor's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Harmor, factory);
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_dsp_b::harmor;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 24);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Harmor, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let state = channel.plugin_state.vec();
            assert!(harmor::harmor_state_usable(state), "{}", preset.name);
            let parsed = harmor::parse_harmor_state(state).unwrap();
            for (index, value) in preset.params.iter() {
                let got = if index < PART_PARAMS as i32 {
                    parsed.parts[0].p[index as usize]
                } else {
                    parsed.g[index as usize - PART_PARAMS]
                };
                assert_eq!(got as f32, value, "{} param {index}", preset.name);
            }
            assert!(channel.model_params.is_empty(), "{}", preset.name);
            assert!(channel.sample_path.is_empty(), "{}", preset.name);
        }
    }

    #[test]
    fn two_layers_writes_both_parts() {
        let preset = bank().into_iter().find(|p| p.name == "Two Layers").unwrap();
        let mut channel = ChannelDef::default();
        preset.apply(&mut channel);
        let s = harmor::parse_harmor_state(channel.plugin_state.vec()).unwrap();
        assert!(s.parts[0].present && s.parts[1].present);
        assert_eq!(s.parts[1].p[40], 20000);
        assert_eq!(s.parts[0].p[34], 5); // unison voices
        assert_eq!(s.g[22], 1); // reverb on
        assert_eq!(s.g[31], 400);
    }

    #[test]
    fn the_part_layout_is_the_cpp_writers() {
        let preset = bank().into_iter().find(|p| p.name == "Plain Saw").unwrap();
        let mut channel = ChannelDef::default();
        preset.apply(&mut channel);
        let s = harmor::parse_harmor_state(channel.plugin_state.vec()).unwrap();
        assert_eq!(s.version, 0x13);
        // the documented neutral knobs and the articulator defaults
        assert_eq!((s.parts[0].p[9], s.parts[0].p[11], s.parts[0].p[52]), (1024, 1000, 8192));
        assert_eq!(s.parts[0].order, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert_eq!(s.parts[0].misc[0x44], 1); // part A on
        assert_eq!(s.parts[1].misc[0x44], 0); // part B off
        assert_eq!(s.g[0], 256);
        assert_eq!(s.gmisc[0x39], 1); // smoothed X / Y / Z
        // part B is written but off
        assert!(!s.parts[1].p.iter().all(|&v| v == 0));
    }

    #[test]
    fn the_filter_helper_writes_knob_amount_and_envelope() {
        let preset = bank().into_iter().find(|p| p.name == "Filter Bass").unwrap();
        let mut channel = ChannelDef::default();
        preset.apply(&mut channel);
        let s = harmor::parse_harmor_state(channel.plugin_state.vec()).unwrap();
        assert_eq!(s.parts[0].p[52], (8192.0f64 * 0.22).round() as i32);
        assert_eq!(s.parts[0].p[56], 350);
        assert_eq!(s.parts[0].p[57], 250);
        let env = &s.parts[0].arts[4].parts[0];
        assert_eq!(env.hdr[1], 1); // on
        assert_eq!(env.pts.len(), 4);
    }

    #[test]
    fn the_timbre_curve_has_one_point_per_harmonic() {
        let preset = bank().into_iter().find(|p| p.name == "Soft Square").unwrap();
        let mut channel = ChannelDef::default();
        preset.apply(&mut channel);
        let s = harmor::parse_harmor_state(channel.plugin_state.vec()).unwrap();
        let c = &s.parts[0].shp[2]; // the first timbre
        assert_eq!(c.pts.len(), 64 + 2);
        assert_eq!(c.pts[0].dx, 0.0);
        assert_eq!(c.pts[1].dx, (1.0f32 / 515.0f32) as f64);
        // the odd harmonics at their level, the even ones at zero
        assert!(c.pts[0].y > 0.0); // harmonic 1
        assert_eq!(c.pts[1].y, 0.0); // harmonic 2
        assert!(c.pts[2].y > 0.0); // harmonic 3
    }

    #[test]
    fn the_derived_patch_reads_the_bank_state() {
        // the Harmor engine's own patch builder accepts every bank state
        for preset in bank() {
            let mut channel = ChannelDef::default();
            preset.apply(&mut channel);
            let s = harmor::parse_harmor_state(channel.plugin_state.vec()).unwrap();
            let patch = harmor_patch::build_patch(&s, 44100.0, 120.0, 1);
            assert!(patch.present[0] && patch.present[1], "{}", preset.name);
            assert!(patch.parts[0].enabled, "{}", preset.name);
            assert_eq!(patch.parts[1].enabled, preset.name == "Two Layers", "{}", preset.name);
        }
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_banks::has_bank(InstrumentKind::Harmor));
        assert_eq!(lynx_banks::bank_of(InstrumentKind::Harmor).unwrap().len(), 24);
    }
}
