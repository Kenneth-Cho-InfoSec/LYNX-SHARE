//! Port of the Kiln Channel of `src/core/MixSuite.{h,cpp}` (`makeKiln`): one console channel on the
//! DRIVE section's measured console models (Input / Output trims, Console step, Drive, the console's
//! noise, a Group bypass shared by the group, Main in / out). LYNX's own code; the drive tables are
//! the measured node positions of `RidgeDriveTables.inc`.

use std::any::Any;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use crate::biquad::Biquad;
use crate::effects::{Effect, EffectParams};
use crate::mixsuite::{biquad_mag, db_to_gain, lin, Meters, PI};
use crate::oversampler::Oversampler;

// ---- Kiln parameters (MixSuite.h kiln::Param) --------------------------------------------------

pub const KILN_INPUT: usize = 0;
pub const KILN_OUTPUT: usize = 1;
pub const KILN_CONSOLE: usize = 2;
pub const KILN_DRIVE: usize = 3;
pub const KILN_NOISE_REDUCTION: usize = 4;
pub const KILN_GROUP: usize = 5;
pub const KILN_GROUP_BYPASS: usize = 6;
pub const KILN_MAIN_IN: usize = 7;
pub const KILN_MAIN_OUT: usize = 8;
pub const KILN_IO_LINK: usize = 9;
pub const KILN_IO_GROUP: usize = 10;
pub const KILN_PARAMS: usize = 11;

pub fn trim_db(v: f32) -> f64 {
    lin(v, -18.0, 18.0)
}
pub fn main_db(v: f32) -> f64 {
    lin(v, -24.0, 24.0)
}
pub fn drive_db(v: f32) -> f64 {
    lin(v, 0.0, 18.0)
}
pub fn console_step(v: f32) -> i32 {
    (v * 5.0).round().clamp(0.0, 5.0) as i32
}
pub fn console_value(step: i32) -> f32 {
    step.clamp(0, 5) as f32 / 5.0
}
pub fn group_of(v: f32) -> i32 {
    (v * 8.0).round().clamp(0.0, 8.0) as i32
}
pub fn console_name(step: i32) -> &'static str {
    const NAMES: [&str; 6] = ["British E", "British G", "American A", "British N", "Y", "Tube"];
    NAMES[step.clamp(0, 5) as usize]
}
pub fn linked_edit(p: &EffectParams, param: i32, value: f32) -> Vec<(i32, f32)> {
    let mut edits = vec![(param, value)];
    if param == KILN_INPUT as i32 && p[KILN_IO_LINK] >= 0.5 {
        edits.push((KILN_OUTPUT as i32, (p[KILN_OUTPUT] - (value - p[KILN_INPUT])).clamp(0.0, 1.0)));
    }
    edits
}

// ---- the DRIVE section's measured console models ------------------------------------------------

#[derive(Clone, Copy, Default)]
struct DriveNode {
    t_db: f32,
    p: f32,
    k: f32,
    o_db: f32,
    a_db: f32,
    c2: f32,
    bell_db: f32,
    shelf_db: f32,
}

#[derive(Clone, Copy)]
struct DriveModelDef {
    lo: f64,
    hi: f64,
    nodes: i32,
    node: &'static [DriveNode],
    bell_hz: f64,
    bell_q: f64,
    shelf_hz: f64,
    lp_hz: f64,
    lp_q: f64,
    lp_sections: i32,
    hp_hz: f64,
    hp_q: f64,
    bell2_hz: f64,
    bell2_q: f64,
    bell2_db: f64,
    ap_hz: f64,
    pre_mask: i32,
    pre_lp_hz: f64,
    pre_lp_q: f64,
    pre_shelf_db: f64,
}

const DRIVE_SATURATE: usize = 0;
const DRIVE_CONSOLE_E: usize = 1;
const DRIVE_MODELS: usize = 9;

const DRIVE0: [DriveNode; 1] = [DriveNode { t_db: -4.0, p: 1.7, k: 0.9906, o_db: 0.9, a_db: 0.0, c2: 0.0, bell_db: 0.0, shelf_db: 0.0 }];
const DRIVE1: [DriveNode; 5] = [
    DriveNode { t_db: 26.0, p: 2.0, k: 0.9976, o_db: 0.46, a_db: 0.0, c2: 0.0, bell_db: -1.28, shelf_db: -0.45 },
    DriveNode { t_db: 18.5, p: 2.4, k: 0.996, o_db: 0.59, a_db: 0.0, c2: 0.0, bell_db: -1.28, shelf_db: -0.45 },
    DriveNode { t_db: 25.0, p: 1.8, k: 0.9935, o_db: 0.81, a_db: 0.0, c2: 0.0, bell_db: -1.28, shelf_db: -0.45 },
    DriveNode { t_db: 17.0, p: 2.2, k: 0.9895, o_db: 1.16, a_db: 0.0, c2: 0.0, bell_db: -1.28, shelf_db: -0.45 },
    DriveNode { t_db: 9.0, p: 3.0, k: 0.9834, o_db: 1.72, a_db: 0.0, c2: 0.0, bell_db: -1.28, shelf_db: -0.45 },
];
const DRIVE2: [DriveNode; 5] = [
    DriveNode { t_db: 26.5, p: 2.2, k: 0.9976, o_db: 0.1, a_db: 0.0, c2: 0.0, bell_db: -1.4, shelf_db: -0.17 },
    DriveNode { t_db: 29.0, p: 2.0, k: 0.996, o_db: 0.23, a_db: 0.0, c2: 0.0, bell_db: -1.4, shelf_db: -0.17 },
    DriveNode { t_db: 27.5, p: 2.0, k: 0.9935, o_db: 0.44, a_db: 0.0, c2: 0.0, bell_db: -1.4, shelf_db: -0.17 },
    DriveNode { t_db: 29.5, p: 1.8, k: 0.9896, o_db: 0.79, a_db: 0.0, c2: 0.0, bell_db: -1.4, shelf_db: -0.17 },
    DriveNode { t_db: 12.0, p: 3.4, k: 0.9836, o_db: 1.35, a_db: 0.0, c2: 0.0, bell_db: -1.4, shelf_db: -0.17 },
];
const DRIVE3: [DriveNode; 5] = [
    DriveNode { t_db: 29.0, p: 1.5, k: 1.0, o_db: 0.423, a_db: 0.0, c2: 0.000438, bell_db: -0.42, shelf_db: 0.22 },
    DriveNode { t_db: 29.0, p: 1.5, k: 1.0, o_db: 0.425, a_db: 0.0, c2: 0.000735, bell_db: -0.2, shelf_db: 0.22 },
    DriveNode { t_db: 29.0, p: 1.5, k: 1.0, o_db: 0.43, a_db: 0.0, c2: 0.00123, bell_db: 0.3, shelf_db: 0.22 },
    DriveNode { t_db: 29.0, p: 1.5, k: 1.0, o_db: 0.438, a_db: 0.0, c2: 0.00207, bell_db: 0.88, shelf_db: 0.22 },
    DriveNode { t_db: 29.0, p: 1.5, k: 1.0, o_db: 0.452, a_db: 0.0, c2: 0.00347, bell_db: 1.64, shelf_db: 0.22 },
];
const DRIVE4: [DriveNode; 5] = [
    DriveNode { t_db: 12.68, p: 2.0, k: 1.0, o_db: 0.077, a_db: 0.0, c2: 0.000075, bell_db: 5.45, shelf_db: 0.23 },
    DriveNode { t_db: 10.49, p: 2.0, k: 1.0, o_db: 0.149, a_db: 0.0, c2: 0.000125, bell_db: 5.45, shelf_db: 0.23 },
    DriveNode { t_db: 8.31, p: 2.0, k: 1.0, o_db: 0.268, a_db: 0.0, c2: 0.00021, bell_db: 5.45, shelf_db: 0.23 },
    DriveNode { t_db: 6.19, p: 2.0, k: 1.0, o_db: 0.464, a_db: 0.0, c2: 0.00035, bell_db: 5.45, shelf_db: 0.23 },
    DriveNode { t_db: 4.11, p: 2.0, k: 1.0, o_db: 0.783, a_db: 0.0, c2: 0.00057, bell_db: 5.45, shelf_db: 0.23 },
];
const DRIVE5: [DriveNode; 5] = [
    DriveNode { t_db: 29.0, p: 2.0, k: 0.99979, o_db: 0.175, a_db: 0.0, c2: 0.0, bell_db: -0.5, shelf_db: 0.23 },
    DriveNode { t_db: 29.0, p: 2.0, k: 0.99965, o_db: 0.159, a_db: 0.0, c2: 0.0, bell_db: -0.5, shelf_db: 0.38 },
    DriveNode { t_db: 29.0, p: 2.0, k: 0.99941, o_db: 0.134, a_db: 0.0, c2: 0.0, bell_db: -0.5, shelf_db: 0.62 },
    DriveNode { t_db: 29.0, p: 2.0, k: 0.99902, o_db: 0.094, a_db: 0.0, c2: 0.0, bell_db: -0.5, shelf_db: 1.02 },
    DriveNode { t_db: 29.0, p: 2.0, k: 0.99833, o_db: 0.038, a_db: 0.0, c2: 0.0, bell_db: -0.5, shelf_db: 1.65 },
];
const DRIVE6: [DriveNode; 5] = [
    DriveNode { t_db: 29.0, p: 0.9, k: 1.0, o_db: -0.48, a_db: 3.0, c2: 0.0, bell_db: 0.15, shelf_db: 0.35 },
    DriveNode { t_db: 12.0, p: 1.2, k: 1.0, o_db: -0.23, a_db: 3.0, c2: 0.0, bell_db: 0.15, shelf_db: 0.35 },
    DriveNode { t_db: 2.0, p: 1.5, k: 1.0, o_db: 0.19, a_db: 3.0, c2: 0.0, bell_db: 0.15, shelf_db: 0.35 },
    DriveNode { t_db: 0.0, p: 1.5, k: 1.0, o_db: 0.84, a_db: 3.0, c2: 0.0, bell_db: 0.15, shelf_db: 0.35 },
    DriveNode { t_db: -2.0, p: 1.5, k: 1.0, o_db: 1.83, a_db: 3.0, c2: 0.0, bell_db: 0.15, shelf_db: 0.35 },
];
const DRIVE7: [DriveNode; 3] = [
    DriveNode { t_db: -5.0, p: 1.9, k: 0.769, o_db: -2.22, a_db: 0.0, c2: 0.0, bell_db: 16.34, shelf_db: -7.17 },
    DriveNode { t_db: -13.0, p: 1.9, k: 0.769, o_db: 1.08, a_db: 1.5, c2: 0.0, bell_db: 16.34, shelf_db: -7.17 },
    DriveNode { t_db: -25.0, p: 2.0, k: 0.770, o_db: 4.37, a_db: 3.0, c2: 0.0, bell_db: 16.34, shelf_db: -7.17 },
];
const DRIVE8: [DriveNode; 3] = [
    DriveNode { t_db: -7.5, p: 2.0, k: 0.669, o_db: 6.46, a_db: 3.0, c2: 0.0, bell_db: 7.50, shelf_db: 3.5 },
    DriveNode { t_db: -24.0, p: 2.1, k: 0.670, o_db: 12.85, a_db: 3.0, c2: 0.0, bell_db: 7.50, shelf_db: 3.5 },
    DriveNode { t_db: -39.0, p: 2.0, k: 0.693, o_db: 18.92, a_db: 3.0, c2: 0.0, bell_db: 7.50, shelf_db: 3.5 },
];

const fn dm(
    lo: f64, hi: f64, nodes: i32, node: &'static [DriveNode], bell_hz: f64, bell_q: f64, shelf_hz: f64, lp_hz: f64, lp_q: f64,
    lp_sections: i32, hp_hz: f64, hp_q: f64, bell2_hz: f64, bell2_q: f64, bell2_db: f64, ap_hz: f64, pre_mask: i32, pre_lp_hz: f64,
    pre_lp_q: f64, pre_shelf_db: f64,
) -> DriveModelDef {
    DriveModelDef {
        lo, hi, nodes, node, bell_hz, bell_q, shelf_hz, lp_hz, lp_q, lp_sections, hp_hz, hp_q, bell2_hz, bell2_q, bell2_db, ap_hz,
        pre_mask, pre_lp_hz, pre_lp_q, pre_shelf_db,
    }
}

const DRIVE_MODEL_DEFS: [DriveModelDef; DRIVE_MODELS] = [
    dm(-24.0, 24.0, 1, &DRIVE0, 1000.0, 0.7, 10000.0, 0.0, 0.707, 0, 0.0, 0.707, 1000.0, 0.7, 0.0, 0.0, 0, 0.0, 0.707, 0.0),
    dm(0.0, 18.0, 5, &DRIVE1, 10.0, 0.4, 6724.0, 0.0, 0.707, 0, 0.0, 0.707, 1000.0, 0.7, 0.0, 0.0, 0, 0.0, 0.707, 0.0),
    dm(0.0, 18.0, 5, &DRIVE2, 10.0, 0.72, 9010.0, 0.0, 0.707, 0, 0.0, 0.707, 1000.0, 0.7, 0.0, 0.0, 0, 0.0, 0.707, 0.0),
    dm(0.0, 18.0, 5, &DRIVE3, 23.0, 0.93, 1500.0, 0.0, 0.707, 0, 0.0, 0.707, 1000.0, 0.7, 0.0, 28.4, 0, 0.0, 0.707, 0.0),
    dm(0.0, 18.0, 5, &DRIVE4, 15.4, 0.41, 4592.0, 0.0, 0.707, 0, 0.0, 0.707, 1000.0, 0.7, 0.0, 63.8, 0, 0.0, 0.707, 0.0),
    dm(0.0, 18.0, 5, &DRIVE5, 19.0, 1.5, 2390.0, 0.0, 0.707, 0, 0.0, 0.707, 1000.0, 0.7, 0.0, 0.0, 0, 0.0, 0.707, 0.0),
    dm(0.0, 18.0, 5, &DRIVE6, 66.0, 1.0, 1705.0, 0.0, 0.707, 0, 0.0, 0.707, 1000.0, 0.7, 0.0, 0.0, 0, 0.0, 0.707, 0.0),
    dm(0.0, 11.0, 3, &DRIVE7, 48.6, 0.19, 553.0, 2416.0, 1.10, 1, 47.8, 0.34, 4710.0, 0.49, 15.0, 0.0, 0, 4000.0, 0.85, 0.0),
    dm(0.0, 11.0, 3, &DRIVE8, 55.5, 0.39, 1273.0, 5187.0, 0.99, 2, 30.0, 0.28, 1198.0, 1.51, 4.39, 0.0, 8, 0.0, 0.707, 16.98),
];

fn drive_node_at(model: i32, v: f32) -> DriveNode {
    let m = &DRIVE_MODEL_DEFS[model.clamp(0, DRIVE_MODELS as i32 - 1) as usize];
    if model == DRIVE_SATURATE as i32 {
        let mut n = m.node[0];
        n.t_db = (n.t_db as f64 - lin(v, m.lo, m.hi)) as f32;
        return n;
    }
    let x = v.clamp(0.0, 1.0) as f64 * (m.nodes - 1) as f64;
    let i = (x as i32).min(m.nodes - 2) as usize;
    let t = (x - i as f64) as f32;
    let a = m.node[i];
    let b = m.node[i + 1];
    let mix = |u: f32, w: f32| u + (w - u) * t;
    DriveNode {
        t_db: mix(a.t_db, b.t_db),
        p: mix(a.p, b.p),
        k: mix(a.k, b.k),
        o_db: mix(a.o_db, b.o_db),
        a_db: mix(a.a_db, b.a_db),
        c2: mix(a.c2, b.c2),
        bell_db: mix(a.bell_db, b.bell_db),
        shelf_db: mix(a.shelf_db, b.shelf_db),
    }
}

#[derive(Clone, Copy)]
struct DriveShape {
    t: f64,
    p: f64,
    k: f64,
    o: f64,
    r: f64,
    c2: f64,
    ip: f64,
}

impl Default for DriveShape {
    fn default() -> Self {
        Self { t: 1.0, p: 2.0, k: 1.0, o: 1.0, r: 1.0, c2: 0.0, ip: 0.5 }
    }
}

impl DriveShape {
    fn set(&mut self, n: &DriveNode) {
        self.t = 10.0f64.powf(n.t_db as f64 / 20.0);
        self.p = (n.p as f64).max(0.3);
        self.ip = 1.0 / self.p;
        self.k = n.k as f64;
        self.o = 10.0f64.powf(n.o_db as f64 / 20.0);
        self.r = 10.0f64.powf(n.a_db as f64 / 20.0);
        self.c2 = n.c2 as f64;
    }
    fn run(&self, x: f64) -> f64 {
        let tt = if x >= 0.0 { self.t } else { self.t * self.r };
        let u = x / tt;
        let mut y = self.o * tt * u / (1.0 + u.abs().powf(self.p)).powf(self.ip);
        if y < 0.0 {
            y *= self.k;
        }
        y + self.c2 * y * y
    }
}

pub fn drive_model_index(v: f32) -> i32 {
    (v * (DRIVE_MODELS - 1) as f32).round().clamp(0.0, (DRIVE_MODELS - 1) as f32) as i32
}
pub fn drive_model_value(model: i32) -> f32 {
    model.clamp(0, DRIVE_MODELS as i32 - 1) as f32 / (DRIVE_MODELS - 1) as f32
}
pub fn drive_model_name(model: i32) -> &'static str {
    const NAMES: [&str; DRIVE_MODELS] = ["Saturate", "Console E", "Console G", "Console A", "Console N", "Console Y", "Tube", "Guitar amp", "Bass amp"];
    NAMES[model.clamp(0, DRIVE_MODELS as i32 - 1) as usize]
}
pub fn drive_amount_units(model: i32, v: f32) -> f64 {
    let m = &DRIVE_MODEL_DEFS[model.clamp(0, DRIVE_MODELS as i32 - 1) as usize];
    lin(v, m.lo, m.hi)
}
pub fn drive_amount_value(model: i32, units: f64) -> f32 {
    let m = &DRIVE_MODEL_DEFS[model.clamp(0, DRIVE_MODELS as i32 - 1) as usize];
    ((units - m.lo) / (m.hi - m.lo)).clamp(0.0, 1.0) as f32
}
pub fn drive_input_db(v: f32) -> f64 {
    lin(v, -24.0, 24.0)
}
pub fn drive_trim_db(v: f32) -> f64 {
    lin(v, -24.0, 24.0)
}
pub fn drive_curve(p: &EffectParams, x: f64) -> f64 {
    let mut s = DriveShape::default();
    let model = drive_model_index(p[DRIVE_MODEL]);
    s.set(&drive_node_at(model, p[DRIVE_AMOUNT]));
    s.run(x * db_to_gain(drive_input_db(p[DRIVE_INPUT]))) * db_to_gain(drive_trim_db(p[DRIVE_TRIM]))
}

// the DRIVE section's own parameter indices (MixSuite.h Param)
const DRIVE_MODEL: usize = 16;
const DRIVE_AMOUNT: usize = 17;
const DRIVE_INPUT: usize = 18;
const DRIVE_TRIM: usize = 19;
const DRIVE_MIX: usize = 20;

const TABLE_SIZE: usize = 4097;
const TABLE_RANGE: f64 = 4.0;
const RING_SIZE: usize = 1024;
const CHUNK: usize = 256;

const PRE_BELL: i32 = 1;
const PRE_SHELF: i32 = 2;
const PRE_HP: i32 = 8;
const PRE_BELL2: i32 = 16;

fn lookup(table: &[f32; TABLE_SIZE], shape: &DriveShape, x: f32) -> f32 {
    let pos = (x as f64 + TABLE_RANGE) * ((TABLE_SIZE - 1) as f64 / (2.0 * TABLE_RANGE));
    if pos <= 0.0 || pos >= TABLE_SIZE as f64 - 1.0 {
        return shape.run(x as f64) as f32;
    }
    let i = pos as usize;
    let t = (pos - i as f64) as f32;
    table[i] + (table[i + 1] - table[i]) * t
}

pub(crate) struct DriveStage {
    sr: f64,
    os: [Oversampler; 2],
    table: [f32; TABLE_SIZE],
    shape: DriveShape,
    bell: Biquad,
    bell2: Biquad,
    shelf: Biquad,
    lp: Biquad,
    lp2: Biquad,
    hp: Biquad,
    ap: Biquad,
    pre_lp: Biquad,
    emph_shelf: Biquad,
    bell2_on: bool,
    hp_on: bool,
    ap_on: bool,
    pre_lp_on: bool,
    pre_shelf_on: bool,
    built: bool,
    lp_sections: i32,
    pre: i32,
    tone_norm: f32,
    pre_norm: f32,
    last_model: i32,
    last_amount: f32,
    dc: [f64; 2],
    dc_in: [f64; 2],
    dc_coef: f64,
    dry: [[f32; RING_SIZE]; 2],
    dry_pos: usize,
}

impl DriveStage {
    pub(crate) fn new() -> Self {
        Self {
            sr: 44100.0,
            os: [Oversampler::new(), Oversampler::new()],
            table: [0.0; TABLE_SIZE],
            shape: DriveShape::default(),
            bell: Biquad::new(),
            bell2: Biquad::new(),
            shelf: Biquad::new(),
            lp: Biquad::new(),
            lp2: Biquad::new(),
            hp: Biquad::new(),
            ap: Biquad::new(),
            pre_lp: Biquad::new(),
            emph_shelf: Biquad::new(),
            bell2_on: false,
            hp_on: false,
            ap_on: false,
            pre_lp_on: false,
            pre_shelf_on: false,
            built: false,
            lp_sections: 0,
            pre: 0,
            tone_norm: 1.0,
            pre_norm: 1.0,
            last_model: -1,
            last_amount: -1.0,
            dc: [0.0; 2],
            dc_in: [0.0; 2],
            dc_coef: 0.9997,
            dry: [[0.0; RING_SIZE]; 2],
            dry_pos: 0,
        }
    }

    pub(crate) fn latency() -> i32 {
        Oversampler::latency()
    }

    pub(crate) fn prepare(&mut self, rate: f64) {
        self.sr = rate;
        self.dc_coef = (-2.0 * PI * 2.0 / rate).exp();
        for o in &mut self.os {
            o.set_factor(4);
        }
        self.reset();
    }

    pub(crate) fn reset(&mut self) {
        for o in &mut self.os {
            o.reset();
        }
        for b in [
            &mut self.bell,
            &mut self.bell2,
            &mut self.shelf,
            &mut self.lp,
            &mut self.lp2,
            &mut self.hp,
            &mut self.ap,
            &mut self.pre_lp,
            &mut self.emph_shelf,
        ] {
            b.reset();
        }
        self.dc = [0.0; 2];
        self.dc_in = [0.0; 2];
        self.dry = [[0.0; RING_SIZE]; 2];
        self.dry_pos = 0;
        self.built = false;
    }

    pub(crate) fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, model: i32, amount: f32, in_gain: f32, trim: f32, mix: f32) {
        if !self.built || model != self.last_model || (amount - self.last_amount).abs() > 2e-4 {
            self.rebuild(model, amount);
        }
        let mut start = 0usize;
        while start < n {
            let m = CHUNK.min(n - start);
            self.run(&mut l[start..start + m], &mut r[start..start + m], m, in_gain, trim, mix);
            start += m;
        }
    }

    fn rebuild(&mut self, model: i32, amount: f32) {
        self.last_model = model;
        self.last_amount = amount;
        self.built = true;
        let node = drive_node_at(model, amount);
        let mut s = DriveShape::default();
        s.set(&node);
        for i in 0..TABLE_SIZE {
            self.table[i] = s.run(-TABLE_RANGE + 2.0 * TABLE_RANGE * i as f64 / (TABLE_SIZE - 1) as f64) as f32;
        }
        self.shape = s;
        let m = &DRIVE_MODEL_DEFS[model as usize];
        self.bell.peaking(self.sr, m.bell_hz.min(self.sr * 0.45), m.bell_q, node.bell_db as f64);
        self.shelf.shelf(self.sr, m.shelf_hz.min(self.sr * 0.45), node.shelf_db as f64, true, 1.0);
        self.bell2_on = m.bell2_db.abs() > 1e-6;
        self.bell2.peaking(self.sr, m.bell2_hz.min(self.sr * 0.45), m.bell2_q, m.bell2_db);
        self.lp_sections = if m.lp_hz > 0.0 { m.lp_sections } else { 0 };
        self.lp.filter(self.sr, 0, if m.lp_hz > 0.0 { m.lp_hz } else { 20000.0 }.min(self.sr * 0.45), m.lp_q);
        self.lp2 = self.lp;
        self.pre_lp_on = m.pre_lp_hz > 0.0 && self.lp_sections == 1;
        if self.pre_lp_on {
            self.pre_lp.filter(self.sr, 0, m.pre_lp_hz.min(self.sr * 0.45), m.pre_lp_q);
            let gain = self.lp.b0 / self.pre_lp.b0;
            self.lp.b0 = gain;
            self.lp.b1 = gain * self.pre_lp.a1;
            self.lp.b2 = gain * self.pre_lp.a2;
        }
        self.pre = m.pre_mask;
        self.pre_shelf_on = m.pre_shelf_db.abs() > 1e-6;
        self.emph_shelf.shelf(self.sr, m.shelf_hz.min(self.sr * 0.45), m.pre_shelf_db, true, 1.0);
        self.hp_on = m.hp_hz > 0.0;
        self.hp.filter(self.sr, 1, m.hp_hz.max(1.0), m.hp_q);
        self.ap_on = m.ap_hz > 0.0;
        if self.ap_on {
            let k = (PI * m.ap_hz.min(self.sr * 0.45) / self.sr).tan();
            self.ap.b0 = (1.0 - k) / (1.0 + k);
            self.ap.b1 = -1.0;
            self.ap.b2 = 0.0;
            self.ap.a1 = (k - 1.0) / (k + 1.0);
            self.ap.a2 = 0.0;
        }
        let w = 2.0 * PI * 1000.0 / self.sr;
        let mut g = 1.0;
        let mut gp = 1.0;
        let part = |b: &Biquad, bit: i32, g: &mut f64, gp: &mut f64| {
            if self.pre & bit != 0 {
                *gp *= biquad_mag(b, w);
            } else {
                *g *= biquad_mag(b, w);
            }
        };
        part(&self.bell, PRE_BELL, &mut g, &mut gp);
        part(&self.shelf, PRE_SHELF, &mut g, &mut gp);
        if self.bell2_on {
            part(&self.bell2, PRE_BELL2, &mut g, &mut gp);
        }
        for _ in 0..self.lp_sections {
            g *= biquad_mag(&self.lp, w);
        }
        if self.pre_lp_on {
            gp *= biquad_mag(&self.pre_lp, w);
        }
        if self.pre_shelf_on {
            gp *= biquad_mag(&self.emph_shelf, w);
        }
        if self.hp_on {
            part(&self.hp, PRE_HP, &mut g, &mut gp);
        }
        self.tone_norm = (1.0 / g.max(1e-6)) as f32;
        self.pre_norm = (1.0 / gp.max(1e-6)) as f32;
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], n: usize, in_gain: f32, trim: f32, mix: f32) {
        let lat = Self::latency() as usize;
        let mut dry_chunk = [[0.0f32; CHUNK]; 2];
        for i in 0..n {
            let idx = (self.dry_pos + i) & (RING_SIZE - 1);
            let read = (self.dry_pos + i + RING_SIZE - lat) & (RING_SIZE - 1);
            self.dry[0][idx] = l[i];
            self.dry[1][idx] = r[i];
            dry_chunk[0][i] = self.dry[0][read];
            dry_chunk[1][i] = self.dry[1][read];
            l[i] *= in_gain;
            r[i] *= in_gain;
        }
        self.dry_pos = (self.dry_pos + n) & (RING_SIZE - 1);
        if self.pre != 0 || self.pre_lp_on || self.pre_shelf_on {
            if self.pre_shelf_on {
                self.emph_shelf.process_block(l, r, n);
            }
            if self.pre & PRE_BELL != 0 {
                self.bell.process_block(l, r, n);
            }
            if self.pre & PRE_SHELF != 0 {
                self.shelf.process_block(l, r, n);
            }
            if self.bell2_on && (self.pre & PRE_BELL2 != 0) {
                self.bell2.process_block(l, r, n);
            }
            if self.pre_lp_on {
                self.pre_lp.process_block(l, r, n);
            }
            if self.hp_on && (self.pre & PRE_HP != 0) {
                self.hp.process_block(l, r, n);
            }
            for i in 0..n {
                l[i] *= self.pre_norm;
                r[i] *= self.pre_norm;
            }
        }
        let table = self.table;
        let shape = self.shape;
        self.os[0].process(l, n, |x| lookup(&table, &shape, x));
        self.os[1].process(r, n, |x| lookup(&table, &shape, x));
        for i in 0..n {
            let x = l[i] as f64;
            let y = x - self.dc_in[0] + self.dc_coef * self.dc[0];
            self.dc_in[0] = x;
            self.dc[0] = y;
            l[i] = y as f32;
            let x = r[i] as f64;
            let y = x - self.dc_in[1] + self.dc_coef * self.dc[1];
            self.dc_in[1] = x;
            self.dc[1] = y;
            r[i] = y as f32;
        }
        if self.pre & PRE_BELL == 0 {
            self.bell.process_block(l, r, n);
        }
        if self.pre & PRE_SHELF == 0 {
            self.shelf.process_block(l, r, n);
        }
        if self.bell2_on && (self.pre & PRE_BELL2 == 0) {
            self.bell2.process_block(l, r, n);
        }
        if self.lp_sections > 0 {
            self.lp.process_block(l, r, n);
        }
        if self.lp_sections > 1 {
            self.lp2.process_block(l, r, n);
        }
        if self.hp_on && (self.pre & PRE_HP == 0) {
            self.hp.process_block(l, r, n);
        }
        if self.ap_on {
            self.ap.process_block(l, r, n);
        }
        let wet = trim * self.tone_norm * mix;
        for i in 0..n {
            l[i] = l[i] * wet + (1.0 - mix) * dry_chunk[0][i];
            r[i] = r[i] * wet + (1.0 - mix) * dry_chunk[1][i];
        }
    }
}

// ---- Kiln Channel ------------------------------------------------------------------------------

static KILN_GROUP_BYPASS_VOTES: [AtomicI32; 9] = [const { AtomicI32::new(0) }; 9];

pub struct KilnChannel {
    drive: DriveStage,
    meters: Meters,
    sides: [AtomicU32; 4],
    noise_l: u32,
    noise_r: u32,
    voted_group: i32,
    voted_on: bool,
}

impl Default for KilnChannel {
    fn default() -> Self {
        Self::new()
    }
}

impl KilnChannel {
    pub fn new() -> Self {
        Self {
            drive: DriveStage::new(),
            meters: Meters::new(),
            sides: [const { AtomicU32::new(0) }; 4],
            noise_l: 0x9e3779b9,
            noise_r: 0x7f4a7c15,
            voted_group: 0,
            voted_on: false,
        }
    }

    pub fn prepare(&mut self, rate: f64) {
        self.drive.prepare(rate);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.drive.reset();
    }

    pub fn latency_samples(&self) -> i32 {
        DriveStage::latency()
    }

    pub fn control_output(&self, k: usize) -> f32 {
        if (4..8).contains(&k) {
            f32::from_bits(self.sides[k - 4].load(Ordering::Relaxed))
        } else {
            self.meters.read(k)
        }
    }

    fn gauss(st: &mut u32) -> f32 {
        let mut sum = 0.0f32;
        for _ in 0..4 {
            *st ^= *st << 13;
            *st ^= *st >> 17;
            *st ^= *st << 5;
            sum += (*st >> 8) as f32 * (1.0 / 16777216.0);
        }
        (sum - 2.0) * 1.7320508
    }

    fn vote(&mut self, group: i32, on: bool) {
        if group == self.voted_group && on == self.voted_on {
            return;
        }
        if self.voted_on && self.voted_group > 0 {
            KILN_GROUP_BYPASS_VOTES[self.voted_group as usize].fetch_sub(1, Ordering::Relaxed);
        }
        if on && group > 0 {
            KILN_GROUP_BYPASS_VOTES[group as usize].fetch_add(1, Ordering::Relaxed);
        }
        self.voted_group = group;
        self.voted_on = on;
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        let group = group_of(p[KILN_GROUP]);
        let own_bypass = p[KILN_GROUP_BYPASS] >= 0.5;
        self.vote(group, own_bypass);
        let bypassed = if group > 0 {
            KILN_GROUP_BYPASS_VOTES[group as usize].load(Ordering::Relaxed) > 0
        } else {
            own_bypass
        };
        let main_in = db_to_gain(main_db(p[KILN_MAIN_IN])) as f32;
        let main_out = db_to_gain(main_db(p[KILN_MAIN_OUT])) as f32;
        for i in 0..n {
            l[i] *= main_in;
            r[i] *= main_in;
        }
        let in_peak = Meters::peak(l, r, n);
        self.sides[0].store(Meters::peak(l, l, n).to_bits(), Ordering::Relaxed);
        self.sides[1].store(Meters::peak(r, r, n).to_bits(), Ordering::Relaxed);
        let step = console_step(p[KILN_CONSOLE]);
        let model = DRIVE_CONSOLE_E as i32 + step;
        self.drive.process(
            l,
            r,
            n,
            model,
            if bypassed { 0.0 } else { p[KILN_DRIVE] },
            if bypassed { 1.0 } else { db_to_gain(trim_db(p[KILN_INPUT])) as f32 },
            if bypassed { 1.0 } else { db_to_gain(trim_db(p[KILN_OUTPUT])) as f32 },
            if bypassed { 0.0 } else { 1.0 },
        );
        if !bypassed && p[KILN_NOISE_REDUCTION] < 0.5 {
            const NOISE_DB: [f64; 6] = [-113.9, -113.9, -110.0, -109.8, -101.6, -101.9];
            let sigma = db_to_gain(NOISE_DB[step as usize] + trim_db(p[KILN_OUTPUT])) as f32;
            for i in 0..n {
                l[i] += sigma * Self::gauss(&mut self.noise_l);
                r[i] += sigma * Self::gauss(&mut self.noise_r);
            }
        }
        for i in 0..n {
            l[i] *= main_out;
            r[i] *= main_out;
        }
        self.meters.set(0.0, 0.0, in_peak, Meters::peak(l, r, n));
        self.sides[2].store(Meters::peak(l, l, n).to_bits(), Ordering::Relaxed);
        self.sides[3].store(Meters::peak(r, r, n).to_bits(), Ordering::Relaxed);
    }
}

impl Effect for KilnChannel {
    fn prepare(&mut self, sample_rate: f64) {
        KilnChannel::prepare(self, sample_rate);
    }
    fn reset(&mut self) {
        KilnChannel::reset(self);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let n = n.min(left.len()).min(right.len());
        KilnChannel::process(self, left, right, n, params);
    }
    fn latency_samples(&self) -> i32 {
        self.latency_samples()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_kiln() -> KilnChannel {
    KilnChannel::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(set: &[(usize, f32)]) -> (Vec<f32>, Vec<f32>) {
        let mut fx = KilnChannel::new();
        let mut p = [0.0f32; 192];
        for &(i, v) in set {
            p[i] = v;
        }
        fx.prepare(48000.0);
        let n = 2048;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            l[i] = (0.5 * (i as f64 * 0.05).sin()) as f32;
            r[i] = (0.4 * (i as f64 * 0.07).cos()) as f32;
        }
        for s in (0..n).step_by(512) {
            fx.process(&mut l[s..s + 512], &mut r[s..s + 512], 512, &p);
        }
        (l, r)
    }

    fn check(set: &[(usize, f32)], golden: &[(usize, f32, f32)]) {
        let (l, r) = run(set);
        for &(i, gl, gr) in golden {
            assert!((l[i] - gl).abs() <= 2e-5, "frame {i} L: {} vs {gl}", l[i]);
            assert!((r[i] - gr).abs() <= 2e-5, "frame {i} R: {} vs {gr}", r[i]);
        }
    }

    // Reference: the C++ Kiln Channel (MixSuite.cpp), same parameters, input and block size.
    #[test]
    fn engine_goldens() {
        check(
            &[(KILN_INPUT, 0.6), (KILN_OUTPUT, 0.4), (KILN_CONSOLE, 0.5), (KILN_DRIVE, 0.5), (KILN_MAIN_IN, 0.5), (KILN_MAIN_OUT, 0.5)],
            &[
                (100, 0.187088281, -0.39142561),
                (500, -0.27201885, 0.402960151),
                (1000, -0.192396984, -0.374823898),
                (1500, -0.126964405, 0.278247893),
                (2047, -0.304281175, 0.0677417889),
            ],
        );
        check(
            &[(KILN_INPUT, 0.3), (KILN_OUTPUT, 0.7), (KILN_CONSOLE, 0.0), (KILN_DRIVE, 0.8), (KILN_NOISE_REDUCTION, 1.0), (KILN_MAIN_IN, 0.6), (KILN_MAIN_OUT, 0.4)],
            &[
                (100, 0.437652707, -0.457430989),
                (500, -0.157169953, 0.447176307),
                (1000, -0.0816745237, -0.450234264),
                (1500, -0.00576118799, 0.374247164),
                (2047, -0.456317693, 0.159320444),
            ],
        );
        check(
            &[(KILN_INPUT, 0.6), (KILN_OUTPUT, 0.4), (KILN_CONSOLE, 0.5), (KILN_DRIVE, 0.5), (KILN_GROUP_BYPASS, 1.0), (KILN_MAIN_IN, 0.5), (KILN_MAIN_OUT, 0.5)],
            &[
                (100, 0.389036596, -0.39998585),
                (500, -0.127985209, 0.385939777),
                (1000, -0.0628880933, -0.3937819),
                (1500, 0.00331549207, 0.325775504),
                (2047, -0.401098222, 0.141236484),
            ],
        );
    }

    #[test]
    fn parameter_laws() {
        assert_eq!(console_step(0.0), 0);
        assert_eq!(console_step(0.5), 3); // lround(2.5) = 3
        assert_eq!(console_step(1.0), 5);
        assert_eq!(group_of(0.5), 4);
        assert_eq!(group_of(1.0), 8);
        assert_eq!(console_name(3), "British N");
        assert_eq!(drive_model_name(DRIVE_CONSOLE_E as i32), "Console E");
        assert!((trim_db(0.5)).abs() < 1e-12);
        assert_eq!(main_db(1.0), 24.0);
        assert_eq!(drive_db(1.0), 18.0);
        let mut p = [0.0f32; 192];
        p[KILN_INPUT] = 0.4;
        p[KILN_OUTPUT] = 0.7;
        p[KILN_IO_LINK] = 1.0;
        let e = linked_edit(&p, KILN_INPUT as i32, 0.5);
        assert_eq!(e[0], (KILN_INPUT as i32, 0.5));
        assert!((e[1].1 - 0.6).abs() < 1e-6);
        assert_eq!(linked_edit(&p, KILN_INPUT as i32, 0.5).len(), 2);
        p[KILN_IO_LINK] = 0.0;
        assert_eq!(linked_edit(&p, KILN_INPUT as i32, 0.5).len(), 1);
    }
}
