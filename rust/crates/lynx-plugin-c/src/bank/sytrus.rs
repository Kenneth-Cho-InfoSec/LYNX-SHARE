//! Port of `src/core/SytrusBank.cpp`: LYNX's own Sytrus bank. A preset designs operators, filters and the modulation
//! matrix; the state is written from the documented Sytrus layout (REA_rodada11 §1, REA_rodada31 §0/§4/§7) as
//! version 25 with zlib stored blocks. Sytrus reads no FL data.

#![allow(dead_code)]

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_b::ogun::zlib_stored;
use lynx_dsp_b::sytrus;
use lynx_platform::lynx_banks;

use super::{set_plugin_state, trims, BankPreset, ParamTable};

#[derive(Default)]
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
struct Adsr {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

impl Default for Adsr {
    fn default() -> Self {
        Self { attack: 0.0, decay: 0.5, sustain: 1.0, release: 0.1 }
    }
}

const fn adsr(attack: f32, decay: f32, sustain: f32, release: f32) -> Adsr {
    Adsr { attack, decay, sustain, release }
}

type Table = Vec<f32>;

#[derive(Clone)]
struct Operator {
    ratio: f32,
    shape: i32,
    volume: i32,
    tension: i32,
    pitch_range: i32,
    table: Table,
    env_on: bool,
    env: Adsr,
    pitch_start: f32,
    pitch_time: f32,
    velocity: f32,
    lfo_depth: f32,
    pluck: bool,
}

impl Default for Operator {
    fn default() -> Self {
        Self {
            ratio: 1.0,
            shape: 0,
            volume: 256,
            tension: 0,
            pitch_range: 1200,
            table: Table::new(),
            env_on: false,
            env: Adsr::default(),
            pitch_start: 0.5,
            pitch_time: 0.0,
            velocity: 0.0,
            lfo_depth: 0.0,
            pluck: false,
        }
    }
}

#[derive(Clone)]
struct Filter {
    order: i32,
    typ: i32,
    cutoff: i32,
    resonance: i32,
    env_amount: i32,
    env_on: bool,
    env: Adsr,
    lfo_depth: f32,
    lfo_speed: i32,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            order: 0,
            typ: 3,
            cutoff: 256,
            resonance: 0,
            env_amount: 128,
            env_on: false,
            env: Adsr::default(),
            lfo_depth: 0.0,
            lfo_speed: 45000,
        }
    }
}

#[derive(Clone, Copy)]
struct Point {
    dt: f64,
    y: f64,
    tension: f32,
}

fn point(dt: f64, y: f64) -> Point {
    Point { dt, y, tension: 0.0 }
}
fn point_t(dt: f64, y: f64, tension: f32) -> Point {
    Point { dt, y, tension }
}

#[derive(Clone)]
struct Sytrus {
    op: [Operator; 6],
    filter: [Filter; 3],
    fm: [i32; 81],
    rm: [i32; 81],
    master: i32,
    pitch: i32,
    unison: i32,
    uni_pan: i32,
    uni_pitch: i32,
    uni_phase: i32,
    chorus: i32,
    delay: bool,
    reverb: bool,
    reverb_wet: i32,
    reverb_decay: i32,
    delay_time: i32,
    delay_feedback: i32,
    delay_volume: i32,
}

impl Default for Sytrus {
    fn default() -> Self {
        Self {
            op: std::array::from_fn(|_| Operator::default()),
            filter: std::array::from_fn(|_| Filter::default()),
            fm: [0; 81],
            rm: [0; 81],
            master: 100,
            pitch: 0,
            unison: 1,
            uni_pan: 64,
            uni_pitch: 24,
            uni_phase: 64,
            chorus: 0,
            delay: false,
            reverb: false,
            reverb_wet: 60,
            reverb_decay: 30,
            delay_time: 144,
            delay_feedback: 50,
            delay_volume: 64,
        }
    }
}

impl Sytrus {
    /// ±256: how much operator / filter `from` goes to `to`
    fn modulate(&mut self, from: usize, to: usize, amount: i32) {
        self.fm[to * 9 + from] = amount;
    }
    fn ring(&mut self, from: usize, to: usize, amount: i32) {
        self.rm[to * 9 + from] = amount;
    }
    fn out(&mut self, unit: usize, amount: i32) {
        self.fm[unit * 9 + 8] = amount;
    }
    fn fx(&mut self, unit: usize, amount: i32) {
        self.fm[unit * 9 + 7] = amount;
    }
    fn pan(&mut self, unit: usize, amount: i32) {
        self.fm[unit * 9 + 6] = amount;
    }
    fn to_filter(&mut self, op_index: usize, filter_index: usize, amount: i32) {
        self.modulate(op_index, 6 + filter_index, amount);
    }

    /// An envelope part: kind (1 envelope, 2 LFO, 3 map), version 3, points, header.
    fn part(s: &mut Bytes, kind: i32, points: &[Point], on: bool, decay: i32, sustain: i32) {
        s.i(kind);
        s.i(3);
        s.i(points.len() as i32);
        for p in points {
            s.d(p.dt);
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

    fn adsr(e: Adsr) -> Vec<Point> {
        vec![
            point(0.0, 0.0),
            point(e.attack as f64, 1.0),
            point_t(e.decay as f64, e.sustain as f64, -0.3),
            point_t(e.release as f64, 0.0, -0.3),
        ]
    }

    fn articulator(s: &mut Bytes, a: &Art) {
        s.i(3);
        s.f(0.0);
        s.f(1.0);
        s.f(a.lfo_depth);
        let env = if a.env.is_empty() { Self::adsr(adsr(0.75, 1.5, 0.5, 0.25)) } else { a.env.clone() };
        Self::part(s, 1, &env, a.env_on, a.decay, a.sustain);
        for v in [128, 128, 0, 128] {
            s.i(v);
        }
        // the LFO's own amplitude envelope: there from the start
        Self::part(s, 2, &[point(0.0, 1.0), point(0.5, 1.0)], a.lfo_depth != 0.0, -1, 1);
        for v in [a.lfo_speed, 0, 0, 0, 0] {
            s.i(v);
        }
        let flat = if a.additive { 0.5 } else { 1.0 };
        for m in 0..6 {
            if m == 1 && a.velocity > 0.0 {
                Self::part(s, 3, &[point(0.0, flat * (1.0 - a.velocity as f64)), point(1.0, flat)], true, -1, -1);
            } else {
                Self::part(s, 3, &[point(0.0, flat), point(1.0, flat)], false, -1, -1);
            }
        }
    }

    fn operator_unit(s: &mut Bytes, o: &Operator) {
        for v in [0, o.volume, o.pitch_range, 0, 0, 0, 0, 0, 0, 0] {
            s.i(v);
        }
        s.i((o.ratio * 20000.0).round() as i32);
        s.i(0);
        s.i(128);
        for h in 0..256 {
            s.f(if o.table.is_empty() { if h == 0 { 1.0 } else { 0.0 } } else { o.table.get(h).copied().unwrap_or(0.0) });
        }
        for _ in 0..256 {
            s.f(0.0);
        }
        for v in [o.shape, o.tension, 0, 0, 128] {
            s.i(v);
        }
        for k in 0..8 {
            s.u8(if k == 6 && o.pluck { 1 } else { 0 });
        }
        // 0 panning, 1 volume, 2 input modulation, 3 pitch, 4 phase, 5 plucked damp
        for k in 0..6 {
            let mut a = Art::default();
            a.additive = k == 0 || k == 3 || k == 4;
            if k == 1 {
                a.env_on = o.env_on;
                if o.env_on {
                    a.env = Self::adsr(o.env);
                }
                a.velocity = o.velocity;
            }
            if k == 3 {
                if o.pitch_time > 0.0 {
                    a.env_on = true;
                    a.env = vec![point(0.0, o.pitch_start as f64), point_t(o.pitch_time as f64, 0.5, -0.6)];
                    a.decay = -1;
                    a.sustain = 1;
                }
                a.lfo_depth = o.lfo_depth;
            }
            Self::articulator(s, &a);
        }
    }

    fn filter_unit(s: &mut Bytes, f: &Filter) {
        for v in [f.order, f.env_amount, f.cutoff, f.resonance, 128, 0, 0, 128, 0, 0] {
            s.i(v);
        }
        s.i(0);
        for _ in 0..9 {
            s.f(0.0);
        }
        s.i(0);
        s.i(f.typ); // no waveshaper; the filter's type
        Self::part(s, 3, &[point(0.0, 0.0), point(1.0, 1.0)], true, -1, -1);
        s.u8(0);
        // 0 panning, 1 volume, 2 cutoff, 3 resonance, 4 low / gain, 5 band, 6 high, 7 waveshaper
        for k in 0..8 {
            let mut a = Art::default();
            a.additive = k == 0 || k == 2 || k == 3;
            if k == 2 {
                a.env_on = f.env_on;
                if f.env_on {
                    a.env = vec![
                        point(0.0, 0.5),
                        point(f.env.attack as f64, 1.0),
                        point_t(f.env.decay as f64, 0.5 + 0.5 * f.env.sustain as f64, -0.4),
                        point_t(f.env.release as f64, 0.5, -0.3),
                    ];
                }
                a.lfo_depth = f.lfo_depth;
                a.lfo_speed = f.lfo_speed;
            }
            Self::articulator(s, &a);
        }
    }

    fn state(&self) -> Vec<u8> {
        let mut s = Bytes::default();
        let mut main = [0i32; 200];
        main[0] = self.master;
        main[2] = self.pitch;
        for k in 0..81 {
            main[3 + k] = self.fm[k];
            main[84 + k] = self.rm[k];
        }
        let global = [128, 128, 0, 128, 128, 128, 0, 128];
        main[165..173].copy_from_slice(&global);
        let uni = [self.unison, self.uni_pan, 128, self.uni_pitch, 0, self.uni_phase, 0];
        main[173..180].copy_from_slice(&uni);
        let cho = [0, self.chorus, 400, 300, 40, 64, 64, 100, 0];
        main[180..189].copy_from_slice(&cho);
        main[189] = -1;
        main[190] = 256;
        main[191] = 256;
        main[195] = 0;
        main[196] = 1; // oversampling: ×1 live, ×2 export
        for v in main {
            s.i(v);
        }
        s.b.resize(962, 0); // 800 bytes of integers, then the 162 mutes
        s.i(0);
        for _ in 0..3 {
            s.u8(0);
        }
        for _ in 0..9 {
            s.u8(0);
        }
        for k in 0..3 {
            s.i(self.delay_feedback);
            s.i(self.delay_time);
            s.i(0);
            s.i(self.delay_volume);
            s.i(2);
            s.u8(1);
            s.u8(0);
            s.u8(if k == 0 && self.delay { 1 } else { 0 }); // tempo, serial, on
        }
        for v in [120, 120, 10, 55, 80, self.reverb_decay, 100, 2, self.reverb_wet] {
            s.i(v);
        }
        s.u8(if self.reverb { 1 } else { 0 });
        s.u8(0);
        s.i(0); // no EQ
        for k in 0..3 {
            s.i(0);
            s.i(32768);
            s.i(32768);
            s.i(k);
        }
        s.u8(0); // no text
        for u in 0..10 {
            if u < 6 {
                Self::operator_unit(&mut s, &self.op[u]);
            } else if u < 9 {
                Self::filter_unit(&mut s, &self.filter[u - 6]);
            } else {
                for _ in 0..10 {
                    s.i(0);
                }
                let mut a = Art::default();
                a.additive = true;
                Self::articulator(&mut s, &a);
                Self::articulator(&mut s, &Art::default());
            }
        }
        s.u8(0);
        s.u8(0);
        let zip = zlib_stored(&s.b);
        let mut out = Vec::with_capacity(4 + zip.len());
        out.extend_from_slice(&0x0019_0003u32.to_le_bytes()); // version 25
        out.extend_from_slice(&zip);
        out
    }
}

#[derive(Clone)]
struct Art {
    additive: bool,
    env_on: bool,
    env: Vec<Point>,
    sustain: i32,
    decay: i32,
    lfo_depth: f32,
    velocity: f32,
    lfo_speed: i32,
}

impl Default for Art {
    fn default() -> Self {
        Self {
            additive: false,
            env_on: false,
            env: Vec::new(),
            sustain: 2,
            decay: 1,
            lfo_depth: 0.0,
            velocity: 0.0,
            lfo_speed: 45000,
        }
    }
}

const SAW: i32 = 256;
const SQUARE: i32 = 384;
const TRIANGLE: i32 = 128;
const PULSE: i32 = 470;

fn make(name: &str, category: &str, tags: &[&str], design: impl FnOnce(&mut Sytrus)) -> BankPreset {
    let mut s = Sytrus::default();
    design(&mut s);
    // the level knob's law: (3^(v / 128) - 1) / 2, with the preset's trim
    let x = 128.0
        * (((3.0f64.powf(s.master as f64 / 128.0) - 1.0) * 10.0f64.powf(trims::trim_db("Sytrus", name) / 20.0)) + 1.0)
            .ln()
        / 3.0f64.ln();
    s.master = x.clamp(1.0, 128.0).round() as i32;
    let state = s.state();
    let params = ParamTable::from_pairs(sytrus::parse_state(&state).unwrap().main.chunks_exact(4).enumerate().map(|(i, b)| {
        (i as i32, i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32)
    }));
    BankPreset::new(name, category, tags.iter().map(|t| (*t).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
        c.sample_path.clear();
    })
}

fn voice(shape: i32, ratio: f32, env: Adsr, volume: i32) -> Operator {
    Operator { shape, ratio, volume, env_on: true, env, ..Operator::default() }
}

fn modulator(ratio: f32, env: Adsr, volume: i32, velocity: f32) -> Operator {
    let mut o = voice(0, ratio, env, volume);
    o.velocity = velocity;
    o
}

fn low_pass(cutoff: i32, resonance: i32, order: i32, env_amount: i32, env: Adsr) -> Filter {
    Filter {
        order,
        typ: 3,
        cutoff,
        resonance,
        env_amount,
        env_on: env_amount > 0,
        env,
        ..Filter::default()
    }
}

/// `lynx::banks::sytrusBank`.
pub fn bank() -> Vec<BankPreset> {
    let pad = adsr(0.6, 1.0, 0.9, 1.2);
    let pluck = adsr(0.001, 0.45, 0.0, 0.3);
    let bell = adsr(0.001, 2.2, 0.0, 1.5);
    let keys = adsr(0.001, 1.4, 0.2, 0.3);
    let bass = adsr(0.001, 0.35, 0.6, 0.08);
    let organ = adsr(0.004, 0.1, 1.0, 0.06);
    vec![
        make("Pure Sine", "Init", &[], |s| { s.op[0] = voice(0, 1.0, Adsr::default(), 256); s.out(0, 256); }),
        make("Warm Saws", "Lead", &["saw"], |s| {
            s.op[0] = voice(SAW, 1.0, Adsr::default(), 256);
            s.op[1] = voice(SAW, 1.004, Adsr::default(), 256);
            s.filter[0] = low_pass(170, 20, 2, 40, adsr(0.002, 0.3, 0.2, 0.2));
            s.to_filter(0, 0, 190);
            s.to_filter(1, 0, 190);
            s.out(6, 256);
        }),
        make("Nine Saws", "Lead", &["supersaw"], |s| {
            s.op[0] = voice(SAW, 1.0, Adsr::default(), 256);
            s.unison = 9;
            s.uni_pitch = 40;
            s.uni_pan = 100;
            s.out(0, 256);
            s.fx(0, 120);
            s.delay = true;
            s.master = 90;
        }),
        make("Square Solo", "Lead", &["square"], |s| {
            s.op[0] = voice(SQUARE, 1.0, Adsr::default(), 256);
            s.op[1] = voice(SQUARE, 0.5, adsr(0.002, 0.6, 0.8, 0.15), 128);
            s.op[0].lfo_depth = 0.02;
            s.filter[0] = low_pass(190, 30, 2, 0, adsr(0.002, 0.3, 0.2, 0.2));
            s.to_filter(0, 0, 256);
            s.to_filter(1, 0, 256);
            s.out(6, 220);
            s.fx(6, 140);
            s.delay = true;
        }),
        make("FM Brass", "Lead", &["fm", "brass"], |s| {
            s.op[0] = voice(0, 1.0, adsr(0.04, 0.4, 0.85, 0.15), 256);
            s.op[1] = modulator(1.0, adsr(0.07, 0.5, 0.6, 0.15), 256, 0.5);
            s.modulate(1, 0, 150);
            s.modulate(1, 1, 90);
            s.out(0, 256);
        }),
        make("Ring Lead", "Lead", &["ring"], |s| {
            s.op[0] = voice(SAW, 1.0, Adsr::default(), 256);
            s.op[1] = voice(0, 2.5, Adsr::default(), 256);
            s.ring(1, 0, 160);
            s.out(0, 230);
            s.fx(0, 120);
            s.reverb = true;
        }),
        make("Electric Tines", "Keys", &["fm", "electric piano"], |s| {
            s.op[0] = voice(0, 1.0, keys, 256);
            s.op[1] = modulator(14.0, adsr(0.001, 0.25, 0.0, 0.1), 256, 0.5);
            s.op[2] = voice(0, 1.0, keys, 160);
            s.op[3] = modulator(1.0, keys, 200, 0.5);
            s.modulate(1, 0, 70);
            s.modulate(3, 2, 110);
            s.out(0, 256);
            s.out(2, 256);
            s.fx(0, 120);
            s.chorus = 3;
        }),
        make("Glass Bell", "Keys", &["fm", "bell"], |s| {
            s.op[0] = voice(0, 1.0, bell, 256);
            s.op[1] = modulator(3.5, adsr(0.001, 1.6, 0.0, 1.0), 256, 0.5);
            s.op[2] = voice(0, 2.0, bell, 110);
            s.op[3] = modulator(7.01, adsr(0.001, 0.8, 0.0, 0.5), 256, 0.5);
            s.modulate(1, 0, 110);
            s.modulate(3, 2, 90);
            s.out(0, 256);
            s.out(2, 256);
            s.fx(0, 200);
            s.fx(2, 200);
            s.reverb = true;
        }),
        make("Tubular", "Keys", &["fm", "bell"], |s| {
            s.op[0] = voice(0, 1.0, bell, 256);
            s.op[1] = modulator(1.414, adsr(0.001, 1.8, 0.1, 1.2), 256, 0.5);
            s.modulate(1, 0, 150);
            s.out(0, 256);
            s.fx(0, 200);
            s.reverb = true;
            s.reverb_decay = 50;
        }),
        make("Drawbars", "Keys", &["additive", "organ"], |s| {
            s.op[0] = voice(0, 1.0, organ, 256);
            s.op[0].table = vec![1.0, 0.8, 0.6, 0.4, 0.0, 0.3, 0.0, 0.35];
            s.op[1] = voice(0, 0.5, organ, 180);
            s.out(0, 200);
            s.out(1, 190);
            s.fx(0, 160);
            s.chorus = 3;
        }),
        make("Clav Bite", "Keys", &["pulse"], |s| {
            s.op[0] = voice(PULSE, 1.0, adsr(0.001, 0.6, 0.1, 0.06), 256);
            s.filter[0] = low_pass(110, 70, 2, 110, adsr(0.001, 0.15, 0.1, 0.1));
            s.to_filter(0, 0, 256);
            s.out(6, 256);
        }),
        make("Sub Sine", "Bass", &["sub"], |s| {
            s.op[0] = voice(0, 0.5, bass, 256);
            s.op[1] = modulator(0.5, bass, 200, 0.2);
            s.modulate(1, 0, 60);
            s.out(0, 256);
        }),
        make("FM Growl", "Bass", &["fm"], |s| {
            s.op[0] = voice(0, 0.5, bass, 256);
            s.op[1] = modulator(0.5, adsr(0.001, 0.25, 0.5, 0.1), 256, 0.5);
            s.op[2] = modulator(1.0, adsr(0.001, 0.2, 0.4, 0.1), 256, 0.5);
            s.modulate(1, 0, 170);
            s.modulate(2, 1, 130);
            s.modulate(2, 2, 80);
            s.out(0, 256);
        }),
        make("Saw Bass", "Bass", &["saw"], |s| {
            s.op[0] = voice(SAW, 0.5, bass, 256);
            s.op[1] = voice(SQUARE, 0.25, bass, 140);
            s.filter[0] = low_pass(135, 60, 2, 90, adsr(0.001, 0.2, 0.2, 0.1));
            s.to_filter(0, 0, 256);
            s.to_filter(1, 0, 180);
            s.out(6, 256);
        }),
        make("Reese", "Bass", &["detuned"], |s| {
            s.op[0] = voice(SAW, 0.5, bass, 256);
            s.op[1] = voice(SAW, 0.503, bass, 256);
            s.unison = 3;
            s.uni_pitch = 50;
            s.filter[0] = low_pass(165, 10, 2, 0, adsr(0.002, 0.3, 0.2, 0.2));
            s.to_filter(0, 0, 220);
            s.to_filter(1, 0, 220);
            s.out(6, 256);
        }),
        make("Wobble", "Bass", &["lfo"], |s| {
            s.op[0] = voice(SAW, 0.5, bass, 256);
            s.filter[0] = low_pass(150, 80, 2, 0, adsr(0.002, 0.3, 0.2, 0.2));
            s.filter[0].lfo_depth = 0.25;
            s.filter[0].lfo_speed = 42000;
            s.to_filter(0, 0, 256);
            s.out(6, 256);
        }),
        make("Wide Pad", "Pad", &["slow"], |s| {
            s.op[0] = voice(SAW, 1.0, pad, 256);
            s.op[1] = voice(TRIANGLE, 0.5, pad, 180);
            s.unison = 7;
            s.uni_pitch = 45;
            s.uni_pan = 110;
            s.filter[0] = low_pass(170, 10, 2, 40, adsr(0.8, 1.5, 0.5, 1.0));
            s.to_filter(0, 0, 190);
            s.to_filter(1, 0, 190);
            s.out(6, 220);
            s.fx(6, 200);
            s.reverb = true;
            s.reverb_decay = 50;
        }),
        make("Choral Sines", "Pad", &["additive"], |s| {
            s.op[0] = voice(0, 1.0, pad, 256);
            s.op[0].table = vec![1.0, 0.5, 0.35, 0.5, 0.2, 0.1, 0.15, 0.08];
            s.unison = 5;
            s.uni_pitch = 30;
            s.uni_pan = 100;
            s.out(0, 200);
            s.fx(0, 220);
            s.chorus = 4;
            s.reverb = true;
        }),
        make("FM Haze", "Pad", &["fm"], |s| {
            s.op[0] = voice(0, 1.0, pad, 256);
            s.op[1] = modulator(2.0, adsr(1.5, 2.0, 0.5, 1.0), 256, 0.0);
            s.op[2] = voice(0, 1.003, pad, 256);
            s.op[3] = modulator(3.0, adsr(2.0, 2.0, 0.4, 1.0), 256, 0.0);
            s.modulate(1, 0, 90);
            s.modulate(3, 2, 80);
            s.pan(0, -120);
            s.pan(2, 120);
            s.out(0, 256);
            s.out(2, 256);
            s.fx(0, 180);
            s.fx(2, 180);
            s.reverb = true;
        }),
        make("Saw Pluck", "Pluck", &["short"], |s| {
            s.op[0] = voice(SAW, 1.0, pluck, 256);
            s.op[1] = voice(SAW, 2.006, pluck, 120);
            s.filter[0] = low_pass(90, 30, 2, 120, adsr(0.001, 0.18, 0.0, 0.15));
            s.to_filter(0, 0, 220);
            s.to_filter(1, 0, 220);
            s.out(6, 256);
            s.fx(6, 140);
            s.delay = true;
        }),
        make("FM Pluck", "Pluck", &["fm"], |s| {
            s.op[0] = voice(0, 1.0, pluck, 256);
            s.op[1] = modulator(3.0, adsr(0.001, 0.12, 0.0, 0.1), 256, 0.5);
            s.modulate(1, 0, 160);
            s.out(0, 256);
            s.fx(0, 140);
            s.delay = true;
        }),
        make("Marimba Wood", "Pluck", &["percussive"], |s| {
            s.op[0] = voice(0, 1.0, adsr(0.001, 0.35, 0.0, 0.2), 256);
            s.op[1] = voice(0, 4.0, adsr(0.001, 0.08, 0.0, 0.05), 130);
            s.op[2] = modulator(10.0, adsr(0.001, 0.03, 0.0, 0.02), 256, 0.5);
            s.modulate(2, 0, 80);
            s.out(0, 256);
            s.out(1, 256);
            s.fx(0, 120);
            s.reverb = true;
        }),
        make("Laser Drop", "FX", &["pitch"], |s| {
            s.op[0] = voice(SQUARE, 1.0, adsr(0.001, 0.8, 0.0, 0.3), 256);
            s.op[0].pitch_range = 4800;
            s.op[0].pitch_start = 1.0;
            s.op[0].pitch_time = 0.6;
            s.out(0, 200);
            s.fx(0, 180);
            s.delay = true;
            s.reverb = true;
        }),
        make("Metal Storm", "FX", &["noise"], |s| {
            s.op[0] = voice(0, 1.0, adsr(0.4, 2.0, 0.4, 1.5), 256);
            s.op[1] = modulator(2.73, adsr(0.6, 2.0, 0.7, 1.0), 256, 0.5);
            s.op[2] = modulator(5.13, adsr(1.0, 2.0, 0.8, 1.0), 256, 0.5);
            s.modulate(1, 0, 220);
            s.modulate(2, 1, 200);
            s.modulate(1, 2, 120);
            s.out(0, 190);
            s.fx(0, 200);
            s.reverb = true;
            s.reverb_decay = 70;
        }),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Sytrus's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Sytrus, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 24);
        for preset in &bank {
            let mut c = ChannelDef { instrument: InstrumentKind::Sytrus, ..ChannelDef::default() };
            preset.apply(&mut c);
            let state = c.plugin_state.vec();
            assert!(sytrus::state_usable(state), "{}", preset.name);
            let parsed = sytrus::parse_state(state).unwrap();
            for (index, value) in preset.params.iter() {
                assert_eq!(parsed.mget(index) as f32, value, "{} param {index}", preset.name);
            }
            assert!(c.model_params.is_empty(), "{}", preset.name);
            assert!(c.sample_path.is_empty(), "{}", preset.name);
        }
    }

    #[test]
    fn pure_sine_is_one_operator_to_the_output() {
        let mut c = ChannelDef::default();
        bank().into_iter().find(|p| p.name == "Pure Sine").unwrap().apply(&mut c);
        let s = sytrus::parse_state(c.plugin_state.vec()).unwrap();
        assert_eq!(s.ver, 25);
        assert_eq!(s.mget(3 + 0 * 9 + 8), 256); // operator 0 → output
        assert_eq!(s.mget(3 + 0 * 9 + 0), 0); // no FM into it
    }

    #[test]
    fn nine_saws_sets_the_unison_block() {
        let mut c = ChannelDef::default();
        bank().into_iter().find(|p| p.name == "Nine Saws").unwrap().apply(&mut c);
        let s = sytrus::parse_state(c.plugin_state.vec()).unwrap();
        assert_eq!((s.mget(173), s.mget(174), s.mget(176)), (9, 100, 40));
        assert_eq!(s.mget(3 + 0 * 9 + 7), 120); // the FX send
    }

    #[test]
    fn a_filter_preset_writes_cutoff_and_routing() {
        let mut c = ChannelDef::default();
        bank().into_iter().find(|p| p.name == "Warm Saws").unwrap().apply(&mut c);
        let s = sytrus::parse_state(c.plugin_state.vec()).unwrap();
        assert_eq!(s.mget(3 + 6 * 9 + 0), 190); // operator 0 → filter 0
        assert_eq!(s.mget(3 + 6 * 9 + 1), 190);
        assert_eq!(s.mget(3 + 6 * 9 + 8), 256); // filter 0 → output
    }

    #[test]
    fn the_delay_and_reverb_switches_are_written() {
        let mut c = ChannelDef::default();
        bank().into_iter().find(|p| p.name == "Ring Lead").unwrap().apply(&mut c);
        let s = sytrus::parse_state(c.plugin_state.vec()).unwrap();
        assert_eq!(s.delay[0][22], 0); // delay off
        assert_eq!(s.rev[36], 1); // reverb on
    }

    #[test]
    fn a_modulator_table_lands_in_the_operator() {
        let mut c = ChannelDef::default();
        bank().into_iter().find(|p| p.name == "Drawbars").unwrap().apply(&mut c);
        let s = sytrus::parse_state(c.plugin_state.vec()).unwrap();
        let unit = &s.units[0];
        assert_eq!(sytrus::op_int(unit, 0), 20000); // the ratio (after the ten p ints)
        assert!(unit.op.len() >= 12 + 4 * 256);
        let h = |i: usize| f32::from_le_bytes(unit.op[12 + 4 * i..16 + 4 * i].try_into().unwrap());
        assert_eq!(h(0), 1.0);
        assert_eq!(h(1), 0.8);
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_banks::has_bank(InstrumentKind::Sytrus));
        assert_eq!(lynx_banks::bank_of(InstrumentKind::Sytrus).unwrap().len(), 24);
    }
}
