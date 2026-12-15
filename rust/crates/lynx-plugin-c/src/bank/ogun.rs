//! Port of `src/core/OgunBank.cpp`: LYNX's own Ogun and Autogun banks. Ogun's state is written here from the
//! documented layout (REA_rodada37 §1.3): a 64-int parameter block, the delay / EQ switches, 13 articulators
//! with their envelopes and maps, and the four shaping maps, wrapped as zlib stored blocks with version 18.
//! Autogun is the same engine at a quarter of the level: its bank is written 12 dB louder, as far as the level
//! knob goes, and keeps the channel's own sample path.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_b::ogun;
use lynx_platform::lynx_banks;

use super::{set_plugin_state, trims, BankPreset, ParamTable};

const PARAM_COUNT: usize = 64;

#[derive(Default, Clone)]
struct Bytes {
    b: Vec<u8>,
}

impl Bytes {
    fn i(&mut self, v: i32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn f(&mut self, v: f32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn d(&mut self, v: f64) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn u8(&mut self, v: u8) {
        self.b.push(v);
    }
}

#[derive(Clone, Copy)]
struct Point {
    dx: f64,
    y: f64,
    tension: f32,
}

fn point(dx: f64, y: f64) -> Point {
    Point { dx, y, tension: 0.0 }
}

fn point_t(dx: f64, y: f64, tension: f32) -> Point {
    Point { dx, y, tension }
}

fn curve(s: &mut Bytes, kind: i32, points: &[Point], on: bool, decay: i32, sustain: i32) {
    s.i(kind);
    s.i(3);
    s.i(points.len() as i32);
    for p in points {
        s.d(p.dx);
        s.d(p.y);
        s.f(p.tension);
        for _ in 0..4 {
            s.u8(0);
        }
    }
    s.i(0);
    s.i(if on { -1 } else { 0 });
    s.i(decay);
    s.i(-1);
    s.i(sustain);
}

#[derive(Clone, Copy)]
struct Adsr {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

impl Default for Adsr {
    fn default() -> Self {
        Self { attack: 0.0, decay: 0.5, sustain: 1.0, release: 0.2 }
    }
}

#[derive(Clone)]
struct Ogun {
    p: [i32; PARAM_COUNT],
    volume: Adsr,
    volume_on: bool,
    cutoff_on: bool,
    pitch_on: bool,
    cutoff: Adsr,
    cutoff_amount: f32,
    pitch_drop: f32,
    pitch_time: f32,
    pattern: [u8; 4],
    impulse: Vec<Point>, // the Impulse EQ (empty = flat)
    delay: bool,
}

impl Default for Ogun {
    fn default() -> Self {
        let mut p = [0i32; PARAM_COUNT];
        p[0] = 100;
        p[3] = 256;
        p[4] = 256;
        p[5] = 100;
        p[6] = 4000;
        p[7] = 1500;
        p[8] = 0;
        p[9] = 0;
        p[10] = 1;
        p[11] = 2;
        p[12] = 1;
        p[13] = 64;
        p[14] = 128;
        p[15] = 40;
        p[16] = 64;
        p[17] = 256;
        p[18] = 0;
        p[20] = 400;
        p[21] = 300;
        p[22] = 40;
        p[23] = 64;
        p[24] = 64;
        p[25] = 64;
        p[26] = 50;
        p[27] = 144;
        p[29] = 64;
        p[30] = 2;
        p[31] = 120;
        p[32] = 120;
        p[33] = 10;
        p[34] = 55;
        p[35] = 80;
        p[36] = 40;
        p[37] = 100;
        p[38] = 2;
        p[39] = 60;
        for k in [43, 44, 45, 46, 47, 48] {
            p[k] = 32768;
        }
        p[52] = 12;
        p[54] = 2; // richness (4095 partials), quality
        p[62] = 0x1ae;
        p[63] = 0;
        Self {
            p,
            volume: Adsr::default(),
            volume_on: false,
            cutoff_on: false,
            pitch_on: false,
            cutoff: Adsr::default(),
            cutoff_amount: 0.5,
            pitch_drop: 0.0,
            pitch_time: 0.1,
            pattern: [0; 4],
            impulse: Vec::new(),
            delay: false,
        }
    }
}

impl Ogun {
    /// A byte of the plugin object at its plug offset (the parameter block is 0x12c on).
    fn byte(&mut self, plugin_offset: i32, v: u8) {
        let at = (plugin_offset - 0x12c) as usize;
        let word = at / 4;
        let shift = 8 * (at % 4) as u32;
        let mask = 0xffu32 << shift;
        self.p[word] = ((self.p[word] as u32 & !mask) | (v as u32) << shift) as i32;
    }
    fn seeds(&mut self, one: i32, two: i32, morph: i32) {
        self.p[10] = one;
        self.p[11] = two;
        self.p[9] = morph;
    }
    fn times(&mut self, pre: i32, decay: i32, release: i32) {
        self.p[5] = pre;
        self.p[6] = decay;
        self.p[7] = release;
    }
    fn unison(&mut self, voices: i32, pitch: i32, pan: i32) {
        self.p[12] = voices;
        self.p[15] = pitch;
        self.p[13] = pan;
    }
    fn filter(&mut self, frequency: i32, resonance: i32, order: i32) {
        self.p[17] = frequency;
        self.p[18] = resonance;
        self.p[49] = 0;
        self.p[50] = order;
    }
    fn reverb(&mut self, wet: i32) {
        self.p[53] = 1;
        self.p[39] = wet;
    }

    /// The parameter block with the switches `state` writes into it.
    fn patched(&self) -> Self {
        let mut copy = self.clone();
        copy.byte(0x209, 1); // a key played again cuts its own voice
        copy.byte(0x20b, 1); // the pitch follows the key
        copy.byte(0x20e, 1); // declick
        copy.byte(0x225, 1); // level kept by the Impulse / Decay maps
        for k in 0..4usize {
            for j in 0..4i32 {
                copy.byte(0x214 + 4 * k as i32 + j, if j == 0 { copy.pattern[k] } else { 0 });
            }
        }
        copy
    }

    fn state(&self) -> Vec<u8> {
        let copy = self.patched();
        let mut s = Bytes::default();
        for v in copy.p {
            s.i(v);
        }
        s.u8(1);
        s.u8(if copy.delay { 1 } else { 0 });
        s.u8(0);
        for k in 0..3 {
            s.i(k);
        }
        s.u8(0); // no comment
        const ADDITIVE: [bool; 13] = [false, true, true, true, false, false, false, false, false, true, false, true, true];
        for (k, &add) in ADDITIVE.iter().enumerate() {
            let neutral = if add { 0.5 } else { 1.0 };
            s.i(3);
            s.f(0.0);
            s.f(if k == 1 { copy.cutoff_amount } else { 1.0 });
            s.f(0.0);
            let on = (k == 0 && copy.volume_on) || (k == 1 && copy.cutoff_on) || (k == 3 && copy.pitch_on);
            let e = if k == 1 { copy.cutoff } else { copy.volume };
            if k == 3 {
                curve(
                    &mut s,
                    1,
                    &[point(0.0, 0.5 + 0.5 * copy.pitch_drop as f64), point_t(copy.pitch_time as f64, 0.5, -0.6)],
                    on,
                    -1,
                    1,
                );
            } else if add {
                curve(
                    &mut s,
                    1,
                    &[
                        point(0.0, 0.5),
                        point(e.attack as f64, 1.0),
                        point_t(e.decay as f64, 0.5 + 0.5 * e.sustain as f64, -0.4),
                        point_t(e.release as f64, 0.5, -0.3),
                    ],
                    on,
                    1,
                    2,
                );
            } else {
                curve(
                    &mut s,
                    1,
                    &[
                        point(0.0, 0.0),
                        point(e.attack as f64, 1.0),
                        point_t(e.decay as f64, e.sustain as f64, -0.3),
                        point_t(e.release as f64, 0.0, -0.3),
                    ],
                    on,
                    1,
                    2,
                );
            }
            s.i(128);
            s.i(128);
            s.i(0);
            s.i(128);
            curve(&mut s, 2, &[point(0.0, 1.0), point(0.5, 1.0)], false, -1, 1);
            s.i(32768);
            s.i(0);
            s.i(0);
            s.i(0);
            s.i(0);
            for _ in 0..4 {
                curve(&mut s, 3, &[point(0.0, neutral), point(1.0, neutral)], false, -1, -1);
            }
        }
        curve(&mut s, 3, &[point(0.0, 0.0), point(1.0, 0.0)], false, -1, -1); // forced harmonics: none
        let impulse = if copy.impulse.is_empty() { vec![point(0.0, 0.5), point(1.0, 0.5)] } else { copy.impulse.clone() };
        curve(&mut s, 3, &impulse, true, -1, -1); // Impulse EQ
        curve(&mut s, 3, &[point(0.0, 0.5), point(1.0, 0.5)], true, -1, -1); // Decay EQ
        curve(&mut s, 3, &[point(0.0, 0.5), point(1.0, 0.5)], true, -1, -1); // Release EQ

        let zip = ogun::zlib_stored(&s.b);
        let mut out = Vec::with_capacity(4 + zip.len());
        out.extend_from_slice(&0x0012_0003u32.to_le_bytes()); // version 18
        out.extend_from_slice(&zip);
        out
    }
}

/// The level knob's law: `(3^(v / 128) - 1) / 2`, with the preset's trim (and Autogun's extra 12 dB) folded in.
fn level(v: i32, name: &str, extra_db: f64) -> i32 {
    let x = 128.0
        * (((3.0f64.powf(v as f64 / 128.0) - 1.0) * 10.0f64.powf((trims::trim_db("Ogun", name) + extra_db) / 20.0))
            + 1.0)
            .ln()
        / 3.0f64.ln();
    x.clamp(1.0, 128.0).round() as i32
}

fn make(
    name: &str,
    category: &str,
    design: impl FnOnce(&mut Ogun),
    tags: &[&str],
    extra_db: f64,
    keep_path: bool,
) -> BankPreset {
    let mut o = Ogun::default();
    design(&mut o);
    o.p[0] = level(o.p[0], name, extra_db);
    let params = ParamTable::from_pairs(o.patched().p.iter().enumerate().map(|(i, &v)| (i as i32, v as f32)));
    let state = o.state();
    BankPreset::new(name, category, tags.iter().map(|t| (*t).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        let path = keep_path.then(|| c.sample_path.clone());
        set_plugin_state(c, state.clone());
        c.model_params.clear();
        match path {
            Some(path) => c.sample_path = path,
            None => c.sample_path.clear(),
        }
    })
}

const DARK: [Point; 3] = [
    Point { dx: 0.0, y: 0.9, tension: 0.0 },
    Point { dx: 0.35, y: 0.5, tension: -0.3 },
    Point { dx: 0.65, y: 0.1, tension: 0.0 },
];
const BRIGHT: [Point; 2] = [Point { dx: 0.0, y: 0.4, tension: 0.0 }, Point { dx: 1.0, y: 0.75, tension: 0.0 }];
const MIDDLE: [Point; 3] = [
    Point { dx: 0.0, y: 0.2, tension: 0.0 },
    Point { dx: 0.4, y: 0.8, tension: 0.0 },
    Point { dx: 0.6, y: 0.15, tension: 0.0 },
];

fn build(extra_db: f64, keep_path: bool) -> Vec<BankPreset> {
    vec![
        make("Iron Bell", "Metal", |o| { o.seeds(11, 29, 400); o.times(0, 6000, 4000); o.p[8] = 200; o.reverb(60); }, &["bell"], extra_db, keep_path),
        make("Glass Rod", "Metal", |o| { o.seeds(57, 0, 0); o.times(0, 5000, 3000); o.impulse = BRIGHT.to_vec(); o.reverb(50); }, &["bell"], extra_db, keep_path),
        make("Gong", "Metal", |o| { o.seeds(204, 77, 600); o.times(300, 9000, 6000); o.p[8] = 500; o.p[52] = 14; o.impulse = DARK.to_vec(); }, &["long"], extra_db, keep_path),
        make("Small Plate", "Metal", |o| { o.seeds(830, 12, 0); o.times(0, 1800, 900); o.impulse = BRIGHT.to_vec(); }, &["short"], extra_db, keep_path),
        make("Spring Rod", "Metal", |o| { o.seeds(91, 402, 500); o.times(0, 3500, 1500); o.unison(3, 60, 100); }, &["detuned"], extra_db, keep_path),
        make("Dark Chime", "Metal", |o| { o.seeds(6, 88, 300); o.times(100, 7000, 5000); o.impulse = DARK.to_vec(); o.reverb(80); }, &["bell"], extra_db, keep_path),
        make("Saw Choir", "Pad", |o| { o.seeds(3, 0, 0); o.times(1000, 10000, 5000); o.unison(5, 50, 100); o.p[8] = -600; o.filter(150, 20, 2); o.reverb(60); }, &["wide"], extra_db, keep_path),
        make("Frost Pad", "Pad", |o| { o.seeds(41, 310, 500); o.times(1000, 9000, 6000); o.unison(4, 40, 100); o.volume_on = true; o.volume = Adsr { attack: 0.7, decay: 1.0, sustain: 0.9, release: 1.2 }; o.reverb(90); }, &["slow"], extra_db, keep_path),
        make("Deep Air", "Pad", |o| { o.seeds(900, 45, 700); o.times(1000, 10000, 6000); o.unison(3, 30, 100); o.impulse = DARK.to_vec(); o.volume_on = true; o.volume = Adsr { attack: 1.0, decay: 1.0, sustain: 1.0, release: 1.5 }; o.reverb(80); }, &["slow"], extra_db, keep_path),
        make("Wire Pad", "Pad", |o| { o.seeds(512, 513, 300); o.times(800, 8000, 4000); o.unison(7, 70, 100); o.p[19] = 4; o.volume_on = true; o.volume = Adsr { attack: 0.5, decay: 1.0, sustain: 0.8, release: 1.0 }; }, &["chorus"], extra_db, keep_path),
        make("Bright Sweep", "Pad", |o| { o.seeds(70, 7, 0); o.times(1000, 9000, 4000); o.unison(4, 50, 100); o.filter(70, 40, 2); o.cutoff_on = true; o.cutoff_amount = 1.0; o.cutoff = Adsr { attack: 2.0, decay: 2.0, sustain: 0.4, release: 1.0 }; o.reverb(60); }, &["filter"], extra_db, keep_path),
        make("Metal Bass", "Bass", |o| { o.p[1] = -12; o.seeds(15, 0, 0); o.times(0, 1500, 500); o.p[8] = -700; o.p[52] = 9; o.impulse = DARK.to_vec(); }, &["short"], extra_db, keep_path),
        make("Scrape Bass", "Bass", |o| { o.p[1] = -12; o.seeds(620, 34, 600); o.times(0, 3000, 800); o.unison(3, 40, 100); o.filter(110, 60, 2); o.cutoff_on = true; o.cutoff_amount = 0.8; o.cutoff = Adsr { attack: 0.01, decay: 0.4, sustain: 0.2, release: 0.2 }; }, &["filter"], extra_db, keep_path),
        make("Sub Plate", "Bass", |o| { o.p[1] = -24; o.seeds(2, 5, 0); o.times(0, 4000, 700); o.p[52] = 8; o.impulse = DARK.to_vec(); }, &["sub"], extra_db, keep_path),
        make("Steel Pluck", "Pluck", |o| { o.seeds(33, 0, 0); o.times(0, 1200, 700); o.p[8] = -400; o.delay = true; }, &["short"], extra_db, keep_path),
        make("Harp Wire", "Pluck", |o| { o.seeds(18, 240, 250); o.times(0, 2500, 1500); o.p[8] = -800; o.impulse = MIDDLE.to_vec(); o.reverb(50); }, &["string"], extra_db, keep_path),
        make("Muted Tine", "Pluck", |o| { o.seeds(77, 0, 0); o.times(0, 700, 300); o.impulse = DARK.to_vec(); }, &["short"], extra_db, keep_path),
        make("Koto Rust", "Pluck", |o| { o.seeds(441, 9, 350); o.times(0, 1800, 800); o.pitch_on = true; o.pitch_drop = 0.06; o.pitch_time = 0.05; o.delay = true; }, &["string"], extra_db, keep_path),
        make("Trash Hat", "Drum", |o| { o.seeds(1234, 4321, 500); o.times(0, 500, 200); o.p[8] = 900; o.p[52] = 15; o.impulse = BRIGHT.to_vec(); o.byte(0x20b, 0); }, &["noise"], extra_db, keep_path),
        make("Clank", "Drum", |o| { o.seeds(999, 0, 0); o.times(0, 350, 150); o.p[8] = 400; o.impulse = MIDDLE.to_vec(); }, &["short"], extra_db, keep_path),
        make("Sheet Hit", "Drum", |o| { o.seeds(321, 654, 700); o.times(0, 1500, 900); o.p[8] = 800; o.p[52] = 14; o.reverb(70); }, &["long"], extra_db, keep_path),
        make("Tank Drop", "FX", |o| { o.seeds(808, 80, 400); o.times(0, 6000, 4000); o.pitch_on = true; o.pitch_drop = 0.8; o.pitch_time = 1.5; o.reverb(90); }, &["pitch"], extra_db, keep_path),
        make("Rail Drone", "FX", |o| { o.p[1] = -12; o.seeds(64, 4096, 500); o.times(1000, 10000, 8000); o.unison(9, 120, 100); o.p[52] = 14; o.reverb(100); }, &["long"], extra_db, keep_path),
        make("Ghost Metal", "FX", |o| { o.seeds(27, 72, 900); o.times(1000, 9000, 7000); o.unison(5, 200, 100); o.volume_on = true; o.volume = Adsr { attack: 1.5, decay: 2.0, sustain: 0.6, release: 2.0 }; o.delay = true; o.reverb(100); }, &["slow"], extra_db, keep_path),
    ]
}

/// `lynx::banks::ogunBank`.
pub fn bank() -> Vec<BankPreset> {
    build(0.0, false)
}

/// `lynx::banks::autogunBank`.
pub fn autogun_bank() -> Vec<BankPreset> {
    build(12.0, true)
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

fn autogun_factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&autogun_bank())
}

/// Registers Ogun's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Ogun, factory);
}

/// Registers Autogun's bank with the platform registry.
pub fn register_autogun() {
    super::register(InstrumentKind::Autogun, autogun_factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 24);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Ogun, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let state = channel.plugin_state.vec();
            assert!(ogun::ogun_state_usable(state), "{}", preset.name);
            let parsed = ogun::parse_state(state, false).unwrap();
            assert_eq!(parsed.version, 18, "{}", preset.name);
            for (index, value) in preset.params.iter() {
                assert_eq!(parsed.p[index as usize] as f32, value, "{} param {index}", preset.name);
            }
            assert!(channel.model_params.is_empty(), "{}", preset.name);
            assert!(channel.sample_path.is_empty(), "{}", preset.name);
        }
    }

    #[test]
    fn iron_bell_keeps_the_cpp_design_and_the_trim_law() {
        // core/OgunBank.cpp: seeds (11, 29) with 400 morph, times (0, 6000, 4000), +200, reverb;
        // the level knob: trim "Ogun" "Iron Bell" -6.1 dB → 60
        let preset = bank().into_iter().find(|p| p.name == "Iron Bell").unwrap();
        let mut channel = ChannelDef::default();
        preset.apply(&mut channel);
        let s = ogun::parse_state(channel.plugin_state.vec(), false).unwrap();
        assert_eq!((s.p[10], s.p[11], s.p[9]), (11, 29, 400));
        assert_eq!((s.p[5], s.p[6], s.p[7]), (0, 6000, 4000));
        assert_eq!(s.p[8], 200);
        assert_eq!((s.p[53], s.p[39]), (1, 60));
        assert_eq!(s.p[0], 60);
        assert_eq!(s.b358, [1, 0, 0]); // delay off
    }

    #[test]
    fn the_plain_patch_is_the_cpp_test_patch() {
        // tests/Sytrus288_190suTests.inc `ogunP`: the neutral Ogun patch of LYNX's own bank
        let o = Ogun::default();
        assert_eq!(o.p[0], 100);
        assert_eq!((o.p[3], o.p[4]), (256, 256));
        assert_eq!((o.p[10], o.p[11], o.p[9]), (1, 2, 0));
        assert_eq!((o.p[12], o.p[13], o.p[15]), (1, 64, 40));
        assert_eq!((o.p[17], o.p[18]), (256, 0));
        assert_eq!((o.p[52], o.p[54]), (12, 2));
        assert_eq!((o.p[62], o.p[63]), (0x1ae, 0));
        assert_eq!(&o.p[43..49], &[32768; 6]);
        // the C++ patch's overrides: P[2] = 7 and the byte at +0x211 (the tests' own marker)
        let mut cpp = o.clone();
        cpp.p[2] = 7;
        cpp.byte(0x211, 1);
        assert_eq!(cpp.p[2], 7);
        assert_eq!(cpp.p[57], 256);
        // state() sets the four switches the bank writes and leaves +0x211 alone
        let s = ogun::parse_state(&o.state(), false).unwrap();
        assert_eq!(s.p[2], 0);
        assert_eq!((s.byte(0x209), s.byte(0x20b), s.byte(0x20e), s.byte(0x225)), (1, 1, 1, 1));
        assert_eq!(s.byte(0x211), 0);
    }

    #[test]
    fn the_impulse_map_is_written() {
        let bright = bank().into_iter().find(|p| p.name == "Glass Rod").unwrap();
        let mut c = ChannelDef::default();
        bright.apply(&mut c);
        let s = ogun::parse_state(c.plugin_state.vec(), false).unwrap();
        let m = &s.maps[1];
        assert!(m.enabled != 0);
        assert_eq!((m.pts[0].dx, m.pts[0].y), (0.0, 0.4f32 as f64));
        assert_eq!((m.pts[1].dx, m.pts[1].y), (1.0, 0.75));

        let flat = bank().into_iter().find(|p| p.name == "Iron Bell").unwrap();
        flat.apply(&mut c);
        let s = ogun::parse_state(c.plugin_state.vec(), false).unwrap();
        assert_eq!((s.maps[1].pts[0].y, s.maps[1].pts[1].y), (0.5, 0.5));
    }

    #[test]
    fn autogun_is_twelve_db_louder_and_keeps_the_sample_path() {
        let ogun = bank();
        let autogun = autogun_bank();
        assert_eq!(autogun.len(), ogun.len());
        for (a, b) in ogun.iter().zip(&autogun) {
            assert_eq!(a.name, b.name);
            let mut ca = ChannelDef::default();
            let mut cb = ChannelDef { sample_path: "keep.wav".to_owned(), ..ChannelDef::default() };
            a.apply(&mut ca);
            b.apply(&mut cb);
            assert_eq!(cb.sample_path, "keep.wav");
            assert!(ca.sample_path.is_empty());
            let pa = ogun::parse_state(ca.plugin_state.vec(), false).unwrap();
            let pb = ogun::parse_state(cb.plugin_state.vec(), true).unwrap();
            assert!(ogun::autogun_state_usable(cb.plugin_state.vec()), "{}", b.name);
            assert!(pb.p[0] >= pa.p[0], "{}", b.name);
        }
        // Iron Bell: -6.1 dB → 60, +12 dB → 128 (the knob's top)
        let p = |bank: Vec<BankPreset>| {
            let mut c = ChannelDef::default();
            bank.into_iter().find(|x| x.name == "Iron Bell").unwrap().apply(&mut c);
            ogun::parse_state(c.plugin_state.vec(), true).unwrap().p[0]
        };
        assert_eq!((p(bank()), p(autogun_bank())), (60, 128));
    }

    #[test]
    fn delay_and_envelopes_reach_the_state() {
        let mut c = ChannelDef::default();
        bank().into_iter().find(|p| p.name == "Steel Pluck").unwrap().apply(&mut c);
        let s = ogun::parse_state(c.plugin_state.vec(), false).unwrap();
        assert_eq!(s.b358[1], 1); // the delay switch

        bank().into_iter().find(|p| p.name == "Frost Pad").unwrap().apply(&mut c);
        let s = ogun::parse_state(c.plugin_state.vec(), false).unwrap();
        assert_eq!(s.arts[0].env.enabled, -1); // the volume envelope on
        assert_eq!(s.arts[0].env.pts.len(), 4);
    }

    #[test]
    fn the_registry_takes_both_banks() {
        register();
        register_autogun();
        assert!(lynx_banks::has_bank(InstrumentKind::Ogun));
        assert!(lynx_banks::has_bank(InstrumentKind::Autogun));
        assert_eq!(lynx_banks::bank_of(InstrumentKind::Ogun).unwrap().len(), 24);
        assert_eq!(lynx_banks::bank_of(InstrumentKind::Autogun).unwrap().len(), 24);
    }
}
