//! The parameter texts of `src/core/PocketReverb.cpp`: Pocket Reverb Classic,
//! Pocket Reverb 2 and Pocket Reverb, plus the modules' pure routing laws.
//!
//! The C++ shares one integer control table per plug-in and formats the values in
//! FLM's units; this port keeps the tables, the control quantisation and the texts.
//! Also ported here: each module's parameter → plate setter-id map (`*_target`),
//! the DECAY shaping, Reverb 2's tempo-synced DELAY law, and the plate's
//! `idControl` / `scaled` helpers. The plate and gate audio engines and the
//! three module wrappers (`PocketReverbClassic`, `PocketReverb2`, `PocketReverb`)
//! are ported below, in single precision with FLM's operation order.

use std::any::Any;

use lynx_dsp::denormals::ScopedFlushDenormals;
use lynx_dsp::effects::{Effect, EffectParams};

/// A control's range (C++ `Range`): only the ends are used by the texts.
struct Range {
    lo: f32,
    hi: f32,
}

const fn r(lo: f32, hi: f32) -> Range {
    Range { lo, hi }
}

// The C++ `enum Control` order.
const INPUT: usize = 0;
const LOW_CUT: usize = 1;
const HIGH_CUT: usize = 2;
const PREDELAY: usize = 3;
const ROOM: usize = 4;
const DIFFUSION: usize = 5;
const BASS: usize = 6;
const CROSSOVER: usize = 7;
const DECAY: usize = 8;
const DAMPING: usize = 9;
const SEPARATION: usize = 10;
const DRY: usize = 11;
const EARLY: usize = 12;
const WET: usize = 13;

// The legacy Reverb's table (also Reverb Classic's); Reverb 2's differs in the
// predelay and the four level maxima (C++ `legacyTable` / `reverb2Table`).
const LEGACY: [Range; 18] = [
    r(-361.0, 60.0), r(19.0, 3000.0), r(5.0, 221.0), r(0.0, 250.0), r(1.0, 100.0), r(0.0, 100.0),
    r(2.0, 30.0), r(25.0, 2000.0), r(1.0, 200.0), r(5.0, 221.0), r(0.0, 200.0), r(-361.0, 60.0),
    r(-361.0, 60.0), r(-361.0, 60.0), r(0.0, 1.0), r(0.0, 1.0), r(0.0, 1.0), r(0.0, 1.0),
];
const REVERB2: [Range; 18] = [
    r(-361.0, 0.0), r(19.0, 3000.0), r(5.0, 221.0), r(0.0, 1000.0), r(1.0, 100.0), r(0.0, 100.0),
    r(2.0, 30.0), r(25.0, 2000.0), r(1.0, 200.0), r(5.0, 221.0), r(0.0, 200.0), r(-361.0, 0.0),
    r(-361.0, 0.0), r(-361.0, 0.0), r(0.0, 1.0), r(0.0, 1.0), r(0.0, 1.0), r(0.0, 1.0),
];

/// FLM's integer control from a 0…1 value (C++ `control`): ⌊(hi − lo)·v + lo + ½⌋ in single precision.
fn ctl(table: &[Range; 18], k: usize, v: f32) -> i32 {
    let v = v.clamp(0.0, 1.0);
    let r = &table[k];
    ((r.hi - r.lo) * v + r.lo + 0.5).floor() as i32
}

fn seconds(tenths: i32) -> String {
    format!("{:.1} s", tenths as f64 * 0.1)
}
fn tenths_db(t: i32) -> String {
    if t <= -361 { "-inf dB".into() } else { format!("{:.1} dB", t as f64 * 0.1) }
}
fn cut_khz(c: i32, off_at_top: bool) -> String {
    if off_at_top && c >= 221 { "Off".into() } else { format!("{:.1} kHz", c as f64 * 0.1) }
}
fn on_off(v: f32) -> String {
    if v >= 0.5 { "On".into() } else { "Off".into() }
}
fn percent(v: f32) -> String {
    format!("{:.0}%", v as f64 * 100.0)
}
fn pan_text(v: f32) -> String {
    let p = ((2.0 * v - 1.0) * 100.0).round() as i32;
    if p == 0 {
        "Centre".into()
    } else if p < 0 {
        format!("{:.0}% L", (p as f64).abs())
    } else {
        format!("{:.0}% R", p as f64)
    }
}

/// Pocket Reverb Classic's parameter text (C++ `reverbClassicParamText`).
pub fn classic_param_text(param: i32, v: f32) -> String {
    let t = &LEGACY;
    match param {
        0 => seconds(ctl(t, DECAY, v * v * v)),
        1 => cut_khz(ctl(t, DAMPING, v), true),
        2 => tenths_db(ctl(t, WET, v)),
        3 => format!("{:.0} ms", ctl(t, PREDELAY, v) as f64),
        4 => format!("{:.0}", ctl(t, ROOM, v) as f64),
        5 => format!("{:.0}%", ctl(t, DIFFUSION, v) as f64),
        6 => format!("{:.0}%", ctl(t, SEPARATION, v) as f64),
        7 => {
            let c = ctl(t, LOW_CUT, v);
            if c <= 19 { "Off".into() } else { format!("{c:.0} Hz") }
        }
        8 => cut_khz(ctl(t, HIGH_CUT, v), true),
        9 => tenths_db(ctl(t, INPUT, v)),
        10 => tenths_db(ctl(t, EARLY, v)),
        11 => tenths_db(ctl(t, DRY, v)),
        12..=15 => if v >= 0.5 { "Muted".into() } else { "On".into() },
        16 => format!("x{:.1}", ctl(t, BASS, v) as f64 * 0.1),
        17 => format!("{:.0} Hz", ctl(t, CROSSOVER, v) as f64),
        18 => format!("{:.2} Hz", (v * 9.9 + 0.1) as f64),
        _ => percent(v),
    }
}

/// Pocket Reverb 2's parameter text (C++ `reverb2ParamText`).
pub fn reverb2_param_text(param: i32, v: f32) -> String {
    let t = &REVERB2;
    match param {
        0 => cut_khz(ctl(t, HIGH_CUT, v), true),
        1 => {
            let c = ctl(t, LOW_CUT, v);
            if c <= 19 { "Off".into() } else { format!("{c:.0} Hz") }
        }
        2 => format!("{:.0}", ctl(t, ROOM, v) as f64),
        3 => seconds(ctl(t, DECAY, v)),
        4 => format!("{:.0}%", ctl(t, DIFFUSION, v) as f64),
        5 => cut_khz(ctl(t, DAMPING, v), true),
        6..=8 => format!("{:.0}%", v as f64 * 125.0),
        9 | 11 => on_off(v),
        10 => format!("{:.0} ms", ctl(t, PREDELAY, v) as f64),
        13 => format!("x{:.1}", ctl(t, BASS, v) as f64 * 0.1),
        14 => format!("{:.0}%", v as f64 * 200.0),
        15 => format!("{:.2} Hz", (v * v * v * 9.9 + 0.1) as f64),
        16 => format!("{:.0} Hz", ctl(t, CROSSOVER, v) as f64),
        17 => pan_text(v),
        _ => percent(v),
    }
}

/// Pocket Reverb's parameter text (C++ `reverbParamText`).
pub fn reverb_param_text(param: i32, v: f32) -> String {
    let t = &LEGACY;
    match param {
        0 => seconds(ctl(t, DECAY, v * v * v)),
        1 => cut_khz(ctl(t, DAMPING, v), true),
        3 => pan_text(v),
        4 => percent(v * v),
        5 => format!("{:.0} ms", ctl(t, PREDELAY, v) as f64),
        6 => format!("{:.0}", ctl(t, ROOM, v) as f64),
        7 => format!("{:.0}%", ctl(t, DIFFUSION, v) as f64),
        8 => format!("{:.0}%", ctl(t, SEPARATION, v) as f64),
        9 => {
            let c = ctl(t, LOW_CUT, v);
            if c <= 19 { "Off".into() } else { format!("{c:.0} Hz") }
        }
        10 => cut_khz(ctl(t, HIGH_CUT, v), true),
        11 => format!("{:.2} Hz", (v * 9.9 + 0.1) as f64),
        _ => percent(v),
    }
}

// -----------------------------------------------------------------------------------------------------
// The modules' routing laws (the `Base` subclasses in PocketReverb.cpp): module
// parameter k (FLM's k + 1) → plate setter id; −1 = the module uses it itself.

// Parameter counts (PocketFx.h `reverbClassicParams` / `reverb2Params` / `reverbParams`).
pub const CLASSIC_PARAMS: i32 = 20;
pub const REVERB2_PARAMS: i32 = 18;
pub const REVERB_PARAMS: i32 = 15;

/// Inner setter id → control (ids 0…9 and 14…17 are the control itself; 10 dry,
/// 11 early reflections, 12 wet, 13 width/separation). Ids 18 (mod amount) and
/// 19 (mod speed) are not controls and map to themselves.
pub fn id_control(id: i32) -> i32 {
    match id {
        10 => DRY as i32,
        11 => EARLY as i32,
        12 => WET as i32,
        13 => SEPARATION as i32,
        _ => id,
    }
}

/// Inner setter ids that reach the plate's modulation, not a control.
pub const ID_MOD_AMOUNT: i32 = 18;
pub const ID_MOD_SPEED: i32 = 19;

/// A room length × one of FLM's line / tap constants / 20000, in 64 bits (at
/// device rates above ~480 kHz the 32-bit product wrapped; round 190eb).
pub fn scaled(room: i32, n: i32) -> i32 {
    (room as i64 * n as i64 / 20000) as i32
}

/// Reverb Classic (module 12): FLM 1 DECAY … 20 MOD AMOUNT → plate ids
/// (21 is unused, hence the trailing −1).
pub fn classic_target(k: i32) -> i32 {
    const IDS: [i32; 21] = [8, 9, 12, 3, 4, 5, 13, 1, 2, 0, 11, 10, 14, 15, 16, 17, 6, 7, 19, 18, -1];
    if (0..21).contains(&k) { IDS[k as usize] } else { -1 }
}

/// Reverb 2 (module 35): 1 HIGH CUT, 2 LOW CUT, 3 SIZE, 4 DECAY, 5 DIFFUSION,
/// 6 DAMPING, 13 MOD, 14 BASS, 16 SPEED, 17 CROSS reach the plate; 7 DRY, 8 ER,
/// 9 WET, 10 SIDE, 12 TEMPO, 15 SEPARATION, 18 PAN are the module's; 11 DELAY
/// is set by `synced_delay`.
pub fn reverb2_target(k: i32) -> i32 {
    const IDS: [i32; 18] = [2, 1, 4, 8, 5, 9, -1, -1, -1, -1, -1, -1, 18, 6, -1, 19, 7, -1];
    if (0..18).contains(&k) { IDS[k as usize] } else { -1 }
}

/// Reverb (module 32): 1 DECAY, 2 HIGH DAMP, 6 PREDELAY, 7 ROOM, 8 DIFFUSION,
/// 9 WIDTH, 10 LO-CUT, 11 HI-CUT, 12 MOD SPEED, 13 MOD AMOUNT reach the plate;
/// 3 MIX, 4 PAN, 5 EARLY REFL., 14 wet level, 15 dry level are the module's.
pub fn reverb_target(k: i32) -> i32 {
    const IDS: [i32; 15] = [8, 9, -1, -1, -1, 3, 4, 5, 13, 1, 2, 19, 18, -1, -1];
    if (0..15).contains(&k) { IDS[k as usize] } else { -1 }
}

/// Reverb Classic/Reverb shaping: DECAY (k = 0) is cubed, everything else passes.
pub fn classic_shape(k: i32, v: f32) -> f32 {
    if k == 0 { v * v * v } else { v }
}

/// Reverb (32) shaping: DECAY (k = 0) is cubed, everything else passes.
pub fn reverb_shape(k: i32, v: f32) -> f32 {
    if k == 0 { v * v * v } else { v }
}

/// Reverb 2's DELAY with TEMPO: a whole number of 1/16 beats (`delay` × 16,
/// rounded), shortened until it fits in 1000 ms. Returns seconds.
pub fn synced_delay(delay: f32, bpm: f64) -> f32 {
    let mut steps = (delay * 16.0).round();
    let mut v = 0.0f32;
    loop {
        v = (1.0f32 / 16.0) * steps;
        steps -= 1.0;
        v = ((v as f64) * (1.0 / bpm) * (1.0 / 1000.0) * 60000.0) as f32;
        if v <= 1.0 || steps < 0.0 {
            break;
        }
    }
    v
}

// -----------------------------------------------------------------------------------------------------
// The plate, gate and module wrappers (PocketReverb.cpp's Plate / Gate / Base / Classic /
// Reverb2Fx / ReverbFx). Everything runs in single precision with FLM's operation order.

const PI: f64 = 3.141592653589793;
const MUTE_INPUT: usize = 14;
const MUTE_DRY: usize = 15;
const MUTE_EARLY: usize = 16;
const MUTE_WET: usize = 17;
const CONTROLS: usize = 18;

struct FullRange { lo: f32, hi: f32, init: f32 }
const fn fr(lo: f32, hi: f32, init: f32) -> FullRange { FullRange { lo, hi, init } }

const LEGACY_FULL: [FullRange; 18] = [
    fr(-361.0, 60.0, 0.0), fr(19.0, 3000.0, 75.0), fr(5.0, 221.0, 40.0), fr(0.0, 250.0, 0.0),
    fr(1.0, 100.0, 50.0), fr(0.0, 100.0, 100.0), fr(2.0, 30.0, 10.0), fr(25.0, 2000.0, 500.0),
    fr(1.0, 200.0, 15.0), fr(5.0, 221.0, 40.0), fr(0.0, 200.0, 100.0), fr(-361.0, 60.0, 0.0),
    fr(-361.0, 60.0, -35.0), fr(-361.0, 60.0, -120.0), fr(0.0, 1.0, 0.0), fr(0.0, 1.0, 0.0),
    fr(0.0, 1.0, 0.0), fr(0.0, 1.0, 0.0),
];
const REVERB2_FULL: [FullRange; 18] = [
    fr(-361.0, 0.0, 0.0), fr(19.0, 3000.0, 75.0), fr(5.0, 221.0, 40.0), fr(0.0, 1000.0, 0.0),
    fr(1.0, 100.0, 50.0), fr(0.0, 100.0, 100.0), fr(2.0, 30.0, 10.0), fr(25.0, 2000.0, 500.0),
    fr(1.0, 200.0, 15.0), fr(5.0, 221.0, 40.0), fr(0.0, 200.0, 100.0), fr(-361.0, 0.0, 0.0),
    fr(-361.0, 0.0, -35.0), fr(-361.0, 0.0, -120.0), fr(0.0, 1.0, 0.0), fr(0.0, 1.0, 0.0),
    fr(0.0, 1.0, 0.0), fr(0.0, 1.0, 0.0),
];

const LINE_N: [i32; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
const TAP_LN: [i32; 7] = [266, 2974, 1913, 2496, 1690, 187, 1566];
const TAP_RN: [i32; 7] = [353, 3627, 1728, 3173, 1811, 335, 621];
const ER_LN: [i32; 8] = [1102, 2904, 3784, 4873, 5878, 7470, 9062, 9263];
const ER_RN: [i32; 8] = [837, 1423, 2865, 3938, 5278, 5978, 7532, 9263];
const MOD_SIZE: usize = 2048;
const CHUNK: usize = 512;

fn fill_value() -> f32 { f32::from_bits(0x0da24260) }

fn control_full(r: &FullRange, v: f32) -> i32 {
    let v = v.clamp(0.0, 1.0);
    ((r.hi - r.lo) * v + r.lo + 0.5).floor() as i32
}

enum RunOut<'a> {
    Four { a: &'a mut [f32], b: &'a mut [f32], c: &'a mut [f32], d: &'a mut [f32] },
    InPlace { l: &'a mut [f32], r: &'a mut [f32] },
}

/// FLM's plate ("fxReverb").
pub struct Plate {
    table: &'static [FullRange; CONTROLS],
    cube: bool,
    ctl: [i32; CONTROLS],
    mod_amount_in: f32,
    mod_speed_in: f32,
    fs_d: f64,
    fs_i: i32,
    dirty: bool,
    line: Vec<Vec<f32>>,
    lens: [i32; 12],
    pos: [i32; 12],
    tl: [i32; 7],
    tr: [i32; 7],
    el: [i32; 8],
    erw: [i32; 8],
    pre: Vec<f32>,
    er: Vec<f32>,
    mods: Vec<Vec<f32>>,
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
    pre_len: i32,
    pre_p: i32,
    er_p: i32,
    er_mask: i32,
    mod_w: [i32; 2],
    stored_room: i32,
    g_in: f32,
    g_dry: f32,
    g_er: f32,
    wet_target: f32,
    wet_now: f32,
    sigma: f32,
    c_lc: f32,
    c_hc: f32,
    c4: f32,
    c8: f32,
    c_t1: f32,
    c_t2: f32,
    g: f32,
    c_shelf: f32,
    c_allpass: f32,
    c_damp: f32,
    w_l0: f32,
    w_r0: f32,
    hc: f32,
    lc_y: f32,
    lc_x: f32,
    sh_a1: f32,
    sh_a2: f32,
    sh_b1: f32,
    sh_b2: f32,
    damp_a: f32,
    damp_b: f32,
    mod_phase: f32,
    mod_now: f32,
    mod_smooth: f32,
}

impl Plate {
    pub fn new(reverb2: bool, cube: bool) -> Self {
        let table: &'static [FullRange; CONTROLS] = if reverb2 { &REVERB2_FULL } else { &LEGACY_FULL };
        let mut ctl = [0i32; CONTROLS];
        for k in 0..CONTROLS { ctl[k] = table[k].init as i32; }
        Plate {
            table, cube, ctl,
            mod_amount_in: 0.0, mod_speed_in: 0.0,
            fs_d: 44100.0, fs_i: 44100, dirty: true,
            line: vec![Vec::new(); 12], lens: [1; 12], pos: [0; 12],
            tl: [0; 7], tr: [0; 7], el: [0; 8], erw: [0; 8],
            pre: Vec::new(), er: Vec::new(), mods: vec![Vec::new(), Vec::new()],
            scratch_l: Vec::new(), scratch_r: Vec::new(),
            pre_len: 1, pre_p: 0, er_p: 0, er_mask: 0, mod_w: [0, 0], stored_room: -1,
            g_in: 1.0, g_dry: 1.0, g_er: 0.0, wet_target: 0.0, wet_now: -1000.0, sigma: 100.0,
            c_lc: 0.0, c_hc: 1.0, c4: 0.0, c8: 0.0, c_t1: 0.0, c_t2: 0.0, g: 0.0,
            c_shelf: 0.0, c_allpass: 0.0, c_damp: 1.0, w_l0: 0.0, w_r0: 0.0,
            hc: 0.0, lc_y: 0.0, lc_x: 0.0, sh_a1: 0.0, sh_a2: 0.0, sh_b1: 0.0, sh_b2: 0.0,
            damp_a: 0.0, damp_b: 0.0, mod_phase: 0.0, mod_now: 0.0, mod_smooth: 0.0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.fs_d = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.fs_i = self.fs_d as i32;
        let max_room = (115 * self.fs_i) / 115;
        for k in 0..12 {
            let n = scaled(max_room, LINE_N[k]).max(1) as usize;
            self.line[k] = vec![0.0; n];
        }
        let pre_n = ((self.fs_i as i64 * self.table[PREDELAY].hi as i64 / 1000) as i32).max(1) as usize + 1;
        self.pre = vec![0.0; pre_n];
        let need = (0.316 * self.fs_d) as i32 + 2;
        let mut size = 1i32;
        while size < need { size <<= 1; }
        self.er = vec![0.0; size as usize];
        self.er_mask = size - 1;
        for m in 0..2 { self.mods[m] = vec![0.0; MOD_SIZE]; }
        self.mod_smooth = 1.0f32 - 0.01f32.powf((1.0 / (self.fs_d * 0.1)) as f32);
        self.stored_room = -1;
        self.dirty = true;
        self.flush();
    }

    /// FLM's flush: the delay memory to the fill value, the filters to zero, the wet gain "unset".
    pub fn flush(&mut self) {
        let f = fill_value();
        for b in &mut self.line { b.fill(f); }
        self.pre.fill(f);
        self.er.fill(f);
        for m in &mut self.mods { m.fill(f); }
        self.hc = 0.0; self.lc_y = 0.0; self.lc_x = 0.0;
        self.sh_a1 = 0.0; self.sh_a2 = 0.0; self.sh_b1 = 0.0; self.sh_b2 = 0.0;
        self.damp_a = 0.0; self.damp_b = 0.0;
        self.wet_now = -1000.0;
    }

    pub fn set(&mut self, id: i32, v: f32) {
        let v = v.clamp(0.0, 1.0);
        if id == ID_MOD_AMOUNT {
            self.mod_amount_in = v;
        } else if id == ID_MOD_SPEED {
            self.mod_speed_in = v;
        } else {
            let k = id_control(id);
            if (0..CONTROLS as i32).contains(&k) {
                self.ctl[k as usize] = control_full(&self.table[k as usize], v);
            }
        }
        self.dirty = true;
    }

    pub fn value(&self, k: usize) -> i32 { self.ctl[k] }

    fn update(&mut self) {
        self.dirty = false;
        let fs = self.fs_d as f32;
        let fsd = fs as f64;
        let inv = 1.0f32 / fs;
        let level = |k: usize, ctl: &[i32; CONTROLS], table: &'static [FullRange; CONTROLS]| -> f32 {
            if (table[k].lo as i32) < ctl[k] { 10.0f32.powf(ctl[k] as f32 * 0.005) } else { 0.0 }
        };
        self.g_in = if self.ctl[MUTE_INPUT] != 0 { 0.0 } else { level(INPUT, &self.ctl, self.table) };
        if (self.ctl[LOW_CUT] as f32) > self.table[LOW_CUT].lo {
            let f = (fs * 0.5).min(self.ctl[LOW_CUT] as f32);
            let t = ((f as f64 * PI / fsd) as f32).tan();
            self.c_lc = (t - 1.0) / (t + 1.0);
        } else {
            self.c_lc = 0.0;
        }
        let one_pole = |arg: f32| -> f32 {
            let y = 2.0f32 - arg.cos();
            1.0 - (y - (y * y - 1.0).sqrt())
        };
        if (self.ctl[HIGH_CUT] as f32) < self.table[HIGH_CUT].hi {
            let mut x = self.ctl[HIGH_CUT] as f32 * 100.0;
            x += x;
            self.c_hc = one_pole((x as f64 * PI / fsd) as f32);
        } else {
            self.c_hc = 1.0;
        }
        self.pre_len = ((self.fs_i as i64 * self.ctl[PREDELAY] as i64 / 1000) as i32)
            .clamp(1, self.pre.len() as i32);
        self.pre_p %= self.pre_len;

        let rs = ((self.ctl[ROOM] + 15) * self.fs_i) / 115;
        for k in 0..12 {
            self.lens[k] = scaled(rs, LINE_N[k]).clamp(1, self.line[k].len() as i32);
            self.pos[k] %= self.lens[k];
        }
        for k in 0..7 {
            self.tl[k] = scaled(rs, TAP_LN[k]);
            self.tr[k] = scaled(rs, TAP_RN[k]);
        }
        let x8 = (((self.ctl[ROOM] + 3) * self.fs_i) / 103) as f32;
        for k in 0..8 {
            self.el[k] = (ER_LN[k] as f32 * 3.4013603e-05 * x8) as i32;
            self.erw[k] = (ER_RN[k] as f32 * 3.4013603e-05 * x8) as i32;
        }
        let m = if self.el[0] < self.erw[0] { self.el[0] } else { self.erw[0] } as f32;
        self.w_l0 = if self.el[0] != 0 { (m * 0.5) / self.el[0] as f32 } else { 0.0 };
        self.w_r0 = if self.erw[0] != 0 { (m * 0.36) / self.erw[0] as f32 } else { 0.0 };
        if self.ctl[ROOM] != self.stored_room {
            self.stored_room = self.ctl[ROOM];
            for k in 0..12 {
                let n = self.lens[k] as usize;
                self.line[k][..n].fill(0.0);
            }
            self.er.fill(0.0);
        }

        let dif = self.ctl[DIFFUSION] as f32 * 0.01;
        if dif == 0.0 {
            self.c4 = 0.0; self.c8 = 0.0; self.c_t1 = 0.0; self.c_t2 = 0.0;
        } else {
            self.c4 = ((self.lens[0] + self.lens[1]) as f32 * (-49.34111f32 / dif) * inv).exp();
            self.c8 = ((-31.398888f32 / dif) * (self.lens[2] + self.lens[3]) as f32 * inv).exp();
            self.c_t1 = ((self.lens[4] + self.lens[8]) as f32 * -3.4538777f32 / fs * (2.857143f32 / dif)).exp();
            self.c_t2 = (-3.4538777f32 / fs * (self.lens[6] + self.lens[10]) as f32 * (1.9607843f32 / dif)).exp();
        }
        let dd = self.ctl[DECAY] as f32 * 0.1;
        let s = (self.lens[11] + self.lens[9] + self.lens[7] + self.lens[5]) as f32 / fs * -6.9077554f32;
        self.g = (s / dd).exp().powf(0.25);
        let rho = (10.0f32 / (self.ctl[BASS] as f32 * dd) * s).exp().powf(0.25) / self.g;
        self.c_shelf = (rho - 1.0) * 0.5;
        let rho_c = rho.min(1.0);
        let t = ((self.ctl[CROSSOVER] as f32 as f64) * PI * (1.0 / fsd)) as f32;
        let t = t.tan();
        self.c_allpass = (t - rho_c) / (rho_c + t);
        if (self.ctl[DAMPING] as f32) < self.table[DAMPING].hi {
            let mut x = self.ctl[DAMPING] as f32 * 100.0;
            x += x;
            self.c_damp = one_pole((x as f64 * PI * (1.0 / fsd)) as f32);
        } else {
            self.c_damp = 1.0;
        }
        self.g_dry = if self.ctl[MUTE_DRY] != 0 { 0.0 } else { level(DRY, &self.ctl, self.table) };
        self.g_er = if self.ctl[MUTE_EARLY] != 0 { 0.0 } else { level(EARLY, &self.ctl, self.table) * 0.5 };
        self.wet_target = if self.ctl[MUTE_WET] != 0 { 0.0 } else { level(WET, &self.ctl, self.table) * 0.3 };
        self.sigma = self.ctl[SEPARATION] as f32;
    }

    fn all_pass(&mut self, k: usize, x: f32, c_back: f32, c_fwd: f32) -> f32 {
        let q = self.pos[k] as usize;
        let y = self.line[k][q] - c_fwd * x;
        self.line[k][q] = c_back * y + x;
        let mut nq = self.pos[k] - 1;
        if nq < 0 { nq = self.lens[k] - 1; }
        self.pos[k] = nq;
        y
    }

    fn tap(&self, k: usize, off: i32) -> f32 {
        let len = self.lens[k];
        let mut j = off + self.pos[k];
        if j >= len { j -= len; }
        self.line[k][j as usize]
    }

    /// Reverb 2 / Reverb (32): input → A/B = the full output after the width stage, C/D = the raw early reflections.
    pub fn process4(&mut self, in_l: &[f32], in_r: &[f32], a: &mut [f32], b: &mut [f32], c: &mut [f32], d: &mut [f32], n: usize) {
        self.run(in_l, in_r, RunOut::Four { a, b, c, d }, n);
    }

    /// The legacy Reverb: in place, the plate's output and the dry added onto the buffer.
    pub fn process_in_place(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let mut sl = std::mem::take(&mut self.scratch_l);
        let mut sr = std::mem::take(&mut self.scratch_r);
        sl.clear(); sl.extend_from_slice(&l[..n]);
        sr.clear(); sr.extend_from_slice(&r[..n]);
        self.run(&sl, &sr, RunOut::InPlace { l, r }, n);
        self.scratch_l = sl;
        self.scratch_r = sr;
    }

    fn run(&mut self, in_l: &[f32], in_r: &[f32], mut out: RunOut, n: usize) {
        if self.dirty { self.update(); }
        let g = self.g;
        let t1 = 1.0f32 - g;
        let w60 = t1 * 0.6 + g;
        let w25 = t1 * 0.25 + g;
        let w70 = t1 * 0.7 + g;
        let w50 = t1 * 0.5 + g;
        let w20 = t1 * 0.2 + g;
        let speed = if self.cube { self.mod_speed_in * self.mod_speed_in * self.mod_speed_in } else { self.mod_speed_in };
        let rate = speed * 9.9 + 0.1;
        let depth_target = self.mod_amount_in * 0.0045351475f32 * self.fs_i as f32;
        let fs_f = self.fs_i as f32;
        let (c4, c8, c_t1, c_t2, c_shelf, c_allpass, c_damp) =
            (self.c4, self.c8, self.c_t1, self.c_t2, self.c_shelf, self.c_allpass, self.c_damp);
        let (g_in, g_dry, g_er, wet_target, sigma) = (self.g_in, self.g_dry, self.g_er, self.wet_target, self.sigma);
        let (c_lc, c_hc, w_l0, w_r0) = (self.c_lc, self.c_hc, self.w_l0, self.w_r0);
        let er_mask = self.er_mask;
        let pre_len = self.pre_len;
        const MOD_MASK: i32 = MOD_SIZE as i32 - 1;

        for i in 0..n {
            // modulation: the sine of the phase before its advance, the depth before its glide
            let cur = self.mod_now;
            let arg = self.mod_phase * 6.2831855f32;
            let ph = self.mod_phase + rate / fs_f;
            self.mod_phase = ph - ph as i32 as f32;
            let sn = arg.sin();
            let diff = depth_target - cur;
            let dly = (sn + 1.0) * 0.5 * cur;
            self.mod_now = if diff.abs() >= 0.01 { diff * self.mod_smooth + cur + 1.0e-30 } else { depth_target };

            let xl = g_in * in_l[i];
            let xr = g_in * in_r[i];
            let mut a = (((xr + xl) * 0.5 + 1.0e-30) - self.hc) * c_hc + self.hc;
            self.hc = a;
            let lc = (a - self.lc_y) * c_lc + self.lc_x;
            self.lc_x = a;
            self.lc_y = lc;
            if c_lc != 0.0 { a = (a - lc) * 0.5 + 1.0e-30; }

            let (mut erl, mut err) = (0.0f32, 0.0f32);
            if g_er != 0.0 {
                erl = self.er[((self.el[0] + self.er_p) & er_mask) as usize] * w_l0;
                err = self.er[((self.erw[0] + self.er_p) & er_mask) as usize] * w_r0;
            }
            // input diffusion: the second and fourth stages feed forward through c8
            let y0 = self.all_pass(0, a, c4, c4);
            let y1 = self.all_pass(1, y0, c4, c8);
            self.er[self.er_p as usize] = y1;
            self.er_p -= 1;
            if self.er_p < 0 { self.er_p = er_mask; }
            let y2 = self.all_pass(2, y1, c4, c4);
            let y3 = self.all_pass(3, y2, c4, c8);
            let mut z = self.pre[self.pre_p as usize];
            self.pre[self.pre_p as usize] = y3;
            self.pre_p -= 1;
            if self.pre_p < 0 { self.pre_p = pre_len - 1; }
            z += 1.0e-20;

            let whole = dly as i32;
            let fr = dly - whole as f32;
            // tank, half A
            let u = self.line[11][self.pos[11] as usize] * g;
            let f = (u - self.sh_a2) * c_allpass + self.sh_a1;
            self.sh_a1 = u; self.sh_a2 = f;
            let v = ((((f + u) * c_shelf + u) + z) - self.damp_a) * c_damp + self.damp_a;
            self.damp_a = v;
            self.mods[0][self.mod_w[0] as usize] = v;
            self.mod_w[0] = (self.mod_w[0] + 1) & MOD_MASK;
            let j = self.mod_w[0] - whole;
            let mut r = fr * self.mods[0][((j - 2) & MOD_MASK) as usize]
                + (1.0 - fr) * self.mods[0][((j - 1) & MOD_MASK) as usize];
            let mut w = self.all_pass(4, r, c_t1, c_t1);
            r = self.line[5][self.pos[5] as usize];
            self.line[5][self.pos[5] as usize] = w;
            self.pos[5] -= 1;
            if self.pos[5] < 0 { self.pos[5] = self.lens[5] - 1; }
            w = self.all_pass(6, r * g, c_t2, c_t2);
            self.line[7][self.pos[7] as usize] = w;
            self.pos[7] -= 1;
            if self.pos[7] < 0 { self.pos[7] = self.lens[7] - 1; }
            // tank, half B
            let u = self.line[7][self.pos[7] as usize] * g;
            let f = (u - self.sh_b2) * c_allpass + self.sh_b1;
            self.sh_b1 = u; self.sh_b2 = f;
            let v = ((((f + u) * c_shelf + u) + z) - self.damp_b) * c_damp + self.damp_b;
            self.damp_b = v;
            self.mods[1][self.mod_w[1] as usize] = v;
            self.mod_w[1] = (self.mod_w[1] + 1) & MOD_MASK;
            let j = self.mod_w[1] - whole;
            r = (1.0 - fr) * self.mods[1][((j - 1) & MOD_MASK) as usize]
                + fr * self.mods[1][((j - 2) & MOD_MASK) as usize];
            w = self.all_pass(8, r, c_t1, c_t1);
            r = self.line[9][self.pos[9] as usize];
            self.line[9][self.pos[9] as usize] = w;
            self.pos[9] -= 1;
            if self.pos[9] < 0 { self.pos[9] = self.lens[9] - 1; }
            w = self.all_pass(10, r * g, c_t2, c_t2);
            self.line[11][self.pos[11] as usize] = w;
            self.pos[11] -= 1;
            if self.pos[11] < 0 { self.pos[11] = self.lens[11] - 1; }

            // the wet gain glides (in double) by 0.001 per sample, from "unset" straight to its target
            let mut wg = self.wet_now;
            if wg < -99.0 { wg = wet_target; }
            self.wet_now = ((wet_target - wg) as f64 * 0.001 + wg as f64) as f32;
            let wet_now = self.wet_now;
            let tap_l = (((((self.tap(9, self.tl[0]) - w25 * self.tap(9, self.tl[1]))
                             - w70 * self.tap(10, self.tl[2])) - w20 * self.tap(11, self.tl[3]))
                            + w60 * self.tap(5, self.tl[4])) + self.tap(6, self.tl[5]))
                           + w50 * self.tap(7, self.tl[6]);
            let tap_r = (((((w25 * self.tap(5, self.tr[1]) + self.tap(5, self.tr[0]))
                             - w70 * self.tap(6, self.tr[2])) - w20 * self.tap(7, self.tr[3]))
                            - w60 * self.tap(9, self.tr[4])) + self.tap(10, self.tr[5]))
                          + w50 * self.tap(11, self.tr[6]);
            let l = g_er * erl + wet_now * tap_l;
            let rr = g_er * err + wet_now * tap_r;
            let sum = rr + l;
            let side = (l - rr) * sigma * 0.01;
            match &mut out {
                RunOut::Four { a, b, c, d } => {
                    a[i] = sum + side;
                    b[i] = sum - side;
                    c[i] = erl;
                    d[i] = err;
                }
                RunOut::InPlace { l: io_l, r: io_r } => {
                    io_l[i] = ((sum + side) + xl * g_dry) + io_l[i];
                    io_r[i] = (xr * g_dry + (sum - side)) + io_r[i];
                }
            }
        }
    }
}

/// FLM's module gate: a module that has had no input and a quiet output (≤ 1e-5)
/// for half a second stops and is reset; it starts again with the next input.
pub struct Gate {
    limit: u32,
    count: u32,
    stopped: bool,
}

impl Default for Gate {
    fn default() -> Self { Gate { limit: 22050, count: 22051, stopped: false } }
}

impl Gate {
    pub fn new() -> Self { Self::default() }
    pub fn prepare(&mut self, fs: f64) {
        self.limit = (0.5 * fs) as u32;
        self.count = self.limit + 1;
        self.stopped = false;
    }
    pub fn reset(&mut self) {
        self.count = self.limit + 1;
        self.stopped = false;
    }
    /// true = run the module on this block
    pub fn begin(&mut self, l: &[f32], r: &[f32], n: usize) -> bool {
        let mut active = false;
        for i in 0..n {
            if l[i] != 0.0 || r[i] != 0.0 { active = true; break; }
        }
        if active {
            self.count = 0;
            return true;
        }
        if self.count > self.limit { return false; }
        self.count += n as u32;
        if self.count <= self.limit {
            true
        } else {
            self.stopped = true; // (FLM resets the module at its next call)
            false
        }
    }
    pub fn heard(&mut self, l: &[f32], r: &[f32], n: usize) {
        for i in 0..n {
            if l[i].abs() > 1.0e-5 || r[i].abs() > 1.0e-5 {
                self.count = 0;
                return;
            }
        }
    }
    pub fn take_stop(&mut self) -> bool {
        let s = self.stopped;
        self.stopped = false;
        s
    }
}

/// Shared host side of the three modules: parameter changes reach the plate as
/// FLM's setter calls; processing runs in 512-frame chunks through the gate.
pub struct ReverbBase {
    pub plate: Plate,
    pub gate: Gate,
    pub count: i32,
    pub last: [f32; 24],
    a: Vec<f32>,
    b: Vec<f32>,
    c: Vec<f32>,
    d: Vec<f32>,
    mono_r: Vec<f32>,
    fs: f64,
    // Reverb 2's delay state and Reverb (32)'s gliding gains, held here so the
    // render closures can reach them through the base (C++ subclass members).
    reverb2_last_delay: f32,
    reverb2_last_synced: bool,
    reverb2_last_bpm: f64,
    reverb_gains: [f32; 4],
}

impl ReverbBase {
    pub fn new(reverb2: bool, cube: bool, count: i32) -> Self {
        ReverbBase {
            plate: Plate::new(reverb2, cube),
            gate: Gate::new(),
            count,
            last: [-1.0; 24],
            a: Vec::new(), b: Vec::new(), c: Vec::new(), d: Vec::new(), mono_r: Vec::new(),
            fs: 44100.0, reverb2_last_delay: -1.0, reverb2_last_synced: false, reverb2_last_bpm: 0.0,
            reverb_gains: [-1.0; 4],
        }
    }
    pub fn prepare_common(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.plate.prepare(self.fs);
        self.gate.prepare(self.fs);
        for buf in [&mut self.a, &mut self.b, &mut self.c, &mut self.d, &mut self.mono_r] {
            *buf = vec![0.0; CHUNK];
        }
    }
    fn reset_common(&mut self) {
        self.plate.flush();
        self.gate.reset();
    }
    /// `target` / `shape` are the module's plate-id map and value shaping.
    pub fn apply(&mut self, p: &EffectParams, target: fn(i32) -> i32, shape: fn(i32, f32) -> f32) {
        for k in 0..self.count {
            if p[k as usize] != self.last[k as usize] {
                self.last[k as usize] = p[k as usize];
                let id = target(k);
                if id >= 0 { self.plate.set(id, shape(k, p[k as usize])); }
            }
        }
    }
    pub fn process_chunks<A, R, K>(
        &mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64,
        apply: &mut A, render: &mut R, reset_module: &mut K,
    ) where
        A: FnMut(&mut Self, &EffectParams, f64),
        R: FnMut(&mut Self, &mut [f32], &mut [f32], usize),
        K: FnMut(&mut Self),
    {
        let _ftz = ScopedFlushDenormals::new();
        let mut at = 0usize;
        while at < n {
            let m = CHUNK.min(n - at);
            if self.gate.take_stop() {
                self.plate.flush();
                reset_module(self);
            }
            apply(self, p, bpm);
            let l = &mut left[at..at + m];
            let r = &mut right[at..at + m];
            if self.gate.begin(l, r, m) {
                render(self, l, r, m);
                self.gate.heard(l, r, m);
            }
            at += m;
        }
    }

}

fn ident_shape(_k: i32, v: f32) -> f32 { v }

/// The three modules' parameter defaults (Effects.cpp's pocket reverb infos, round 190dw).
pub const CLASSIC_DEFAULTS: [f32; 20] = [
    0.4, 0.8, 0.4, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.499, 0.0,
];
pub const REVERB2_DEFAULTS: [f32; 18] = [
    0.16, 0.0187, 0.5, 0.068, 1.0, 0.16, 0.8, 0.8, 0.56, 0.0, 0.0, 0.0, 0.0, 0.28, 0.5, 0.33, 0.2405, 0.5,
];
pub const REVERB_DEFAULTS: [f32; 15] = [
    0.4, 0.8, 0.4, 0.5, 0.25, 0.0, 1.0, 1.0, 0.5, 0.0, 1.0, 0.499, 0.0, 1.0, 1.0,
];

/// Reverb (legacy, module 12): the plate in place; the input always passes at unity.
pub struct PocketReverbClassic { base: ReverbBase }
impl PocketReverbClassic {
    pub fn new() -> Self { PocketReverbClassic { base: ReverbBase::new(false, false, CLASSIC_PARAMS) } }
    fn process_inner(&mut self, left: &mut [f32], right: Option<&mut [f32]>, n: usize, p: &EffectParams, bpm: f64) {
        let mut apply = |s: &mut ReverbBase, p: &EffectParams, _bpm: f64| s.apply(p, classic_target, classic_shape);
        let mut render = |s: &mut ReverbBase, l: &mut [f32], r: &mut [f32], m: usize| s.plate.process_in_place(l, r, m);
        let mut resetm = |_s: &mut ReverbBase| {};
        match right {
            Some(r) => self.base.process_chunks(left, r, n, p, bpm, &mut apply, &mut render, &mut resetm),
            None => {
                let mut rc = left[..n].to_vec();
                self.base.process_chunks(left, &mut rc, n, p, bpm, &mut apply, &mut render, &mut resetm);
            }
        }
    }
    /// Mono input, played as both sides (the C++ null-right path).
    pub fn process_mono(&mut self, left: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.process_inner(left, None, n, p, bpm);
    }
}
impl Default for PocketReverbClassic { fn default() -> Self { Self::new() } }
impl Effect for PocketReverbClassic {
    fn prepare(&mut self, sample_rate: f64) { self.base.prepare_common(sample_rate); }
    fn reset(&mut self) { self.base.reset_common(); }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.process_inner(left, Some(right), n, p, bpm);
    }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}

/// Reverb 2 (module 35): the plate at 0 dB, mixed by the module.
pub struct PocketReverb2 { base: ReverbBase }
impl PocketReverb2 {
    pub fn new() -> Self {
        let mut fx = PocketReverb2 { base: ReverbBase::new(true, true, REVERB2_PARAMS) };
        for id in [0, 10, 11, 12] { fx.base.plate.set(id, 1.0); }
        fx
    }
    fn process_inner(&mut self, left: &mut [f32], right: Option<&mut [f32]>, n: usize, p: &EffectParams, bpm: f64) {
        let mut apply = |s: &mut ReverbBase, p: &EffectParams, bpm: f64| {
            s.apply(p, reverb2_target, ident_shape);
            // DELAY: free (0…1000 ms), or with TEMPO a whole number of 1/16 beats
            let delay = p[10];
            let tempo = p[11];
            let synced = tempo >= 0.5 && bpm > 0.0;
            if delay != s.reverb2_last_delay || synced != s.reverb2_last_synced || (synced && bpm != s.reverb2_last_bpm) {
                s.reverb2_last_delay = delay;
                s.reverb2_last_synced = synced;
                s.reverb2_last_bpm = bpm;
                s.plate.set(3, if synced { synced_delay(delay, bpm) } else { delay });
            }
        };
        let mut render = |s: &mut ReverbBase, l: &mut [f32], r: &mut [f32], m: usize| {
            let side = s.last[9] > 0.5;
            if side {
                for v in r[..m].iter_mut() { *v = -*v; }
            }
            s.plate.process4(l, r, &mut s.a, &mut s.b, &mut s.c, &mut s.d, m);
            let pan = s.last[17];
            let pan_r = (pan * 2.0).min(1.0);
            let pan_l = ((1.0 - pan) + (1.0 - pan)).min(1.0);
            let sep = s.last[14];
            let g_dry = s.last[6] * 1.25;
            let g_er = s.last[7] * 1.25;
            let g_wet = s.last[8] * 1.25;
            for i in 0..m {
                let mut wl = g_wet * s.a[i] + g_er * s.c[i];
                let mut wr = g_wet * s.b[i] + g_er * s.d[i];
                if sep >= 0.5 {
                    let mid = (wr + wl) * 0.5;
                    let mut sd = (wl - wr) * 0.5;
                    sd = sd - ((wl - wr) * sep - sd);
                    wr = mid - sd;
                    wl = sd + mid;
                } else {
                    wl = wl - (0.5 - sep) * wr;
                    wr = wr - (0.5 - sep) * wl;
                }
                if side { r[i] = -r[i]; }
                l[i] = g_dry * l[i] + wl * pan_l;
                r[i] = g_dry * r[i] + wr * pan_r;
            }
        };
        let mut resetm = |s: &mut ReverbBase| { s.reverb2_last_delay = -1.0; };
        match right {
            Some(r) => self.base.process_chunks(left, r, n, p, bpm, &mut apply, &mut render, &mut resetm),
            None => {
                let mut rc = left[..n].to_vec();
                self.base.process_chunks(left, &mut rc, n, p, bpm, &mut apply, &mut render, &mut resetm);
            }
        }
    }
    /// Mono input, played as both sides (the C++ null-right path).
    pub fn process_mono(&mut self, left: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.process_inner(left, None, n, p, bpm);
    }
}
impl Default for PocketReverb2 { fn default() -> Self { Self::new() } }
impl Effect for PocketReverb2 {
    fn prepare(&mut self, sample_rate: f64) {
        self.base.prepare_common(sample_rate);
        self.base.reverb2_last_delay = -1.0;
    }
    fn reset(&mut self) {
        self.base.reset_common();
        self.base.reverb2_last_delay = -1.0;
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.process_inner(left, Some(right), n, p, bpm);
    }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}

/// Reverb (module 32): the legacy controls on the plate, mixed by the module,
/// the four gains gliding by 0.01 per sample.
pub struct PocketReverb { base: ReverbBase }
impl PocketReverb {
    pub fn new() -> Self {
        PocketReverb { base: ReverbBase::new(false, false, REVERB_PARAMS) }
    }
    fn process_inner(&mut self, left: &mut [f32], right: Option<&mut [f32]>, n: usize, p: &EffectParams, bpm: f64) {
        let mut apply = |s: &mut ReverbBase, p: &EffectParams, _bpm: f64| s.apply(p, reverb_target, reverb_shape);
        let mut render = |s: &mut ReverbBase, l: &mut [f32], r: &mut [f32], m: usize| {
            s.plate.process4(l, r, &mut s.a, &mut s.b, &mut s.c, &mut s.d, m);
            let mix = s.last[2];
            let wet_scale = (mix + mix).min(1.0);
            let dry_scale = if mix > 0.5 { 2.0 - (mix + mix) } else { 1.0 };
            let wet_level = s.last[13] * wet_scale;
            let dry_t = s.last[14] * dry_scale;
            let pan = s.last[3];
            let wet_rt = (pan * 2.0).clamp(0.0, 1.0) * wet_level;
            let wet_lt = ((1.0 - pan) + (1.0 - pan)).clamp(0.0, 1.0) * wet_level;
            let er_t = s.last[4] * s.last[4];
            let (mut g_dry, mut g_wet_l, mut g_wet_r, mut g_er) =
                (s.reverb_gains[0], s.reverb_gains[1], s.reverb_gains[2], s.reverb_gains[3]);
            if g_dry < 0.0 { g_dry = dry_t; }
            if g_wet_l < 0.0 { g_wet_l = wet_lt; }
            if g_wet_r < 0.0 { g_wet_r = wet_rt; }
            if g_er < 0.0 { g_er = er_t; }
            for i in 0..m {
                l[i] = (g_wet_l * s.a[i] + g_dry * l[i]) + g_er * s.c[i];
                r[i] = (s.b[i] * g_wet_r + r[i] * g_dry) + s.d[i] * g_er;
                if g_dry != dry_t { g_dry = (dry_t - g_dry) * 0.01 + g_dry; }
                if g_wet_l != wet_lt { g_wet_l = (wet_lt - g_wet_l) * 0.01 + g_wet_l; }
                if g_wet_r != wet_rt { g_wet_r = (wet_rt - g_wet_r) * 0.01 + g_wet_r; }
                if g_er != er_t { g_er = (er_t - g_er) * 0.01 + g_er; }
            }
            s.reverb_gains = [g_dry, g_wet_l, g_wet_r, g_er];
        };
        let mut resetm = |s: &mut ReverbBase| { s.reverb_gains = [-1.0; 4]; };
        match right {
            Some(r) => self.base.process_chunks(left, r, n, p, bpm, &mut apply, &mut render, &mut resetm),
            None => {
                let mut rc = left[..n].to_vec();
                self.base.process_chunks(left, &mut rc, n, p, bpm, &mut apply, &mut render, &mut resetm);
            }
        }
    }
    /// Mono input, played as both sides (the C++ null-right path).
    pub fn process_mono(&mut self, left: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.process_inner(left, None, n, p, bpm);
    }
}
impl Default for PocketReverb { fn default() -> Self { Self::new() } }
impl Effect for PocketReverb {
    fn prepare(&mut self, sample_rate: f64) {
        self.base.prepare_common(sample_rate);
        self.base.reverb_gains = [-1.0; 4];
    }
    fn reset(&mut self) {
        self.base.reset_common();
        self.base.reverb_gains = [-1.0; 4];
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.process_inner(left, Some(right), n, p, bpm);
    }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}


#[cfg(test)]
mod tests {
    use super::*;

    // C++ oracle: lynx::pocket::{reverbClassicParamText,reverb2ParamText,reverbParamText}
    // (PocketReverb.cpp, liblynx_core.a)
    #[test]
    fn classic_oracle_texts() {
        for (p, v, want) in [
            (0, 0.5, "2.6 s"), (0, 1.0, "20.0 s"), (1, 0.5, "11.3 kHz"), (1, 1.0, "Off"),
            (2, 0.5, "-15.0 dB"), (3, 0.5, "125 ms"), (4, 0.5, "51"), (5, 0.5, "50%"),
            (6, 0.5, "100%"), (7, 0.0, "Off"), (7, 0.5, "1510 Hz"), (8, 0.5, "11.3 kHz"),
            (9, 0.5, "-15.0 dB"), (10, 0.5, "-15.0 dB"), (11, 0.5, "-15.0 dB"),
            (12, 0.5, "Muted"), (13, 0.0, "On"), (16, 0.5, "x1.6"), (17, 0.5, "1013 Hz"),
            (18, 0.5, "5.05 Hz"),
        ] {
            assert_eq!(classic_param_text(p, v), want, "param {p} at {v}");
        }
    }

    #[test]
    fn reverb2_oracle_texts() {
        for (p, v, want) in [
            (0, 0.5, "11.3 kHz"), (1, 0.5, "1510 Hz"), (2, 0.5, "51"), (3, 0.5, "10.1 s"),
            (4, 0.5, "50%"), (5, 0.5, "11.3 kHz"), (6, 0.5, "62%"), (9, 0.5, "On"),
            (10, 0.5, "500 ms"), (11, 0.0, "Off"), (13, 0.5, "x1.6"), (14, 0.5, "100%"),
            (15, 0.5, "1.34 Hz"), (16, 0.5, "1013 Hz"), (17, 0.5, "Centre"), (18, 0.5, "50%"),
        ] {
            assert_eq!(reverb2_param_text(p, v), want, "param {p} at {v}");
        }
    }

    #[test]
    fn reverb_oracle_texts() {
        for (p, v, want) in [
            (0, 0.5, "2.6 s"), (1, 0.5, "11.3 kHz"), (3, 0.5, "Centre"), (4, 0.5, "25%"),
            (5, 0.5, "125 ms"), (6, 0.5, "51"), (7, 0.5, "50%"), (8, 0.5, "100%"),
            (9, 0.5, "1510 Hz"), (10, 0.5, "11.3 kHz"), (11, 0.5, "5.05 Hz"), (12, 0.5, "50%"),
        ] {
            assert_eq!(reverb_param_text(p, v), want, "param {p} at {v}");
        }
    }

    // Routing laws, from PocketReverb.cpp's Base subclasses and
    // PocketReverb190dwTests.inc (param counts, the decay law, tempo delay).
    #[test]
    fn routing_target_maps() {
        assert_eq!((CLASSIC_PARAMS, REVERB2_PARAMS, REVERB_PARAMS), (20, 18, 15));
        let classic: Vec<i32> = (0..21).map(classic_target).collect();
        assert_eq!(classic, [8, 9, 12, 3, 4, 5, 13, 1, 2, 0, 11, 10, 14, 15, 16, 17, 6, 7, 19, 18, -1]);
        let reverb2: Vec<i32> = (0..18).map(reverb2_target).collect();
        assert_eq!(reverb2, [2, 1, 4, 8, 5, 9, -1, -1, -1, -1, -1, -1, 18, 6, -1, 19, 7, -1]);
        let reverb: Vec<i32> = (0..15).map(reverb_target).collect();
        assert_eq!(reverb, [8, 9, -1, -1, -1, 3, 4, 5, 13, 1, 2, 19, 18, -1, -1]);
        assert_eq!((classic_target(-1), classic_target(21), reverb2_target(18), reverb_target(15)), (-1, -1, -1, -1));
    }

    #[test]
    fn decay_is_cubed() {
        assert_eq!(classic_shape(0, 0.5), 0.125);
        assert_eq!(reverb_shape(0, 0.5), 0.125);
        assert_eq!(classic_shape(1, 0.5), 0.5);
        assert_eq!(reverb_shape(14, 0.25), 0.25);
        // PocketReverb190dwTests.inc: DECAY ∛(19/199) → control 20 = 2.0 s.
        let dec = (19.0f32 / 199.0).cbrt();
        assert!((reverb_shape(0, dec) - 19.0 / 199.0).abs() < 1e-6);
        assert_eq!(reverb_param_text(0, dec), "2.0 s");
    }

    #[test]
    fn tempo_synced_delay_law() {
        // 4/16 beat at 120 BPM = 125 ms (the test's synced == free 0.125).
        assert!((synced_delay(0.25, 120.0) - 0.125).abs() < 1e-6);
        // 16/16 beat at 30 BPM = 2000 ms → shortened to 8/16 = 1000 ms.
        assert!((synced_delay(1.0, 30.0) - 1.0).abs() < 1e-6);
        assert_eq!(synced_delay(0.0, 120.0), 0.0);
        assert!((synced_delay(0.125, 120.0) - 0.0625).abs() < 1e-6);
        assert!((synced_delay(1.0, 120.0) - 0.5).abs() < 1e-6);
    }

    // Engine tests from PocketReverb190dwTests.inc (round 190dw), with the
    // modules' default parameter values from Effects.cpp.
    fn run_engine<F: Effect>(mut fx: F, defaults: &[f32], changes: &[(usize, f32)],
                             mut l: Vec<f32>, mut r: Vec<f32>, fs: f64, bpm: f64) -> (Vec<f32>, Vec<f32>) {
        fx.prepare(fs);
        let mut p: EffectParams = [0.0; 192];
        p[..defaults.len()].copy_from_slice(defaults);
        for &(k, v) in changes { p[k] = v; }
        let n = l.len();
        let mut at = 0;
        while at < n {
            let m = 256.min(n - at);
            fx.process(&mut l[at..at + m], &mut r[at..at + m], m, &p, bpm);
            at += m;
        }
        (l, r)
    }
    fn impulse(n: usize, at: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[at] = 1.0; r[at] = 1.0;
        (l, r)
    }

    #[test]
    fn engine_texts_190dw() {
        assert_eq!(classic_param_text(0, 0.4), "1.4 s");
        assert_eq!(reverb_param_text(0, 0.4), "1.4 s");
        assert_eq!(reverb2_param_text(3, 0.068), "1.5 s");
        assert_eq!(reverb2_param_text(0, 1.0), "Off");
        assert_eq!(reverb2_param_text(10, 0.1525), "153 ms");
        assert_eq!(classic_param_text(3, 1.0), "250 ms");
        assert_eq!(classic_param_text(2, 0.0), "-inf dB");
    }

    #[test]
    fn engine_silence_and_dry_190dw() {
        let n = 48000;
        let (l, r) = run_engine(PocketReverbClassic::new(), &CLASSIC_DEFAULTS, &[], vec![0.0; n], vec![0.0; n], 48000.0, 120.0);
        assert!(l.iter().all(|v| *v == 0.0) && r.iter().all(|v| *v == 0.0));
        let (l, r) = run_engine(PocketReverb2::new(), &REVERB2_DEFAULTS, &[], vec![0.0; n], vec![0.0; n], 48000.0, 120.0);
        assert!(l.iter().all(|v| *v == 0.0) && r.iter().all(|v| *v == 0.0));
        let (l, r) = run_engine(PocketReverb::new(), &REVERB_DEFAULTS, &[], vec![0.0; n], vec![0.0; n], 48000.0, 120.0);
        assert!(l.iter().all(|v| *v == 0.0) && r.iter().all(|v| *v == 0.0));
        // legacy: the plate adds onto the buffer, so the input passes at unity
        let (l, r) = impulse(n, 1000);
        let (l, r) = run_engine(PocketReverbClassic::new(), &CLASSIC_DEFAULTS, &[], l, r, 48000.0, 120.0);
        assert_eq!(l[1000], 1.0); assert_eq!(r[1000], 1.0);
        // Reverb 2 with ER and WET at 0: out = 1.25 * DRY * in = in at DRY 0.8
        let (l, r) = impulse(n, 1000);
        let (l, r) = run_engine(PocketReverb2::new(), &REVERB2_DEFAULTS, &[(6, 0.8), (7, 0.0), (8, 0.0)], l, r, 48000.0, 120.0);
        assert!((l[1000] - 1.0).abs() < 1e-6 && (r[1000] - 1.0).abs() < 1e-6);
        let rest: f32 = (0..n).filter(|&i| i != 1000).map(|i| l[i].abs() + r[i].abs()).sum();
        assert!(rest < 1e-20, "rest {rest}");
        // Reverb (32) with MIX 0: dry only; MIX 1: no dry
        let (l, _r) = impulse(n, 1000);
        let (l, _) = run_engine(PocketReverb::new(), &REVERB_DEFAULTS, &[(2, 0.0), (4, 0.0)], l, vec![0.0; n], 48000.0, 120.0);
        assert!((l[1000] - 1.0).abs() < 1e-6);
        let (l, _r) = impulse(n, 1000);
        let (l, _) = run_engine(PocketReverb::new(), &REVERB_DEFAULTS, &[(2, 1.0), (4, 0.0)], l, vec![0.0; n], 48000.0, 120.0);
        assert!(l[1000].abs() < 1e-6);
    }

    #[test]
    fn engine_reverb2_early_reflection_law_190dw() {
        let fs = 48000.0;
        let (n, at) = (4096usize, 300usize);
        let (l, r) = impulse(n, at);
        let (l, r) = run_engine(PocketReverb2::new(), &REVERB2_DEFAULTS,
                                &[(0, 1.0), (1, 0.0), (2, 0.5), (4, 1.0), (6, 0.0), (7, 1.0), (8, 0.0)],
                                l, r, fs, 120.0);
        let fs_i = 48000i32;
        let room = 51i32;
        let rs = ((room + 15) * fs_i) / 115;
        let (l0, l1, l2, l3) = (rs * 142 / 20000, rs * 107 / 20000, rs * 379 / 20000, rs * 277 / 20000);
        let inv = 1.0f32 / fs as f32;
        let c4 = ((l0 + l1) as f32 * -49.34111f32 * inv).exp();
        let c8 = (-31.398888f32 * (l2 + l3) as f32 * inv).exp();
        let x8 = (((room + 3) * fs_i) / 103) as f32;
        let ol = (1102.0f32 * 3.4013603e-05 * x8) as i32;
        let orr = (837.0f32 * 3.4013603e-05 * x8) as i32;
        let m = ol.min(orr) as f32;
        let want_l = 1.25f32 * c4 * c8 * (m * 0.5 / ol as f32);
        let want_r = 1.25f32 * c4 * c8 * (m * 0.36 / orr as f32);
        assert_eq!((ol, orr), (943, 716));
        assert!((l[at + ol as usize] - want_l).abs() < 1e-6 * want_l.abs() + 1e-9, "{} vs {}", l[at + ol as usize], want_l);
        assert!((r[at + orr as usize] - want_r).abs() < 1e-6 * want_r.abs() + 1e-9);
        for i in 0..at + orr as usize { assert!(r[i].abs() < 1e-20, "r[{i}] = {}", r[i]); }
    }

    fn decay_slope(x: &[f32], from: usize, fs: f64) -> f64 {
        let n = x.len() - from;
        let mut e = vec![0.0f64; n + 1];
        for i in (0..n).rev() { e[i] = e[i + 1] + x[from + i] as f64 * x[from + i] as f64; }
        let e0 = e[0];
        let (mut a, mut b) = (-1i32, -1i32);
        for i in 0..n {
            let db = 10.0 * (e[i] / e0 + 1e-300).log10();
            if a < 0 && db <= -10.0 { a = i as i32; }
            if b < 0 && db <= -40.0 { b = i as i32; break; }
        }
        if a < 0 || b < 0 { 0.0 } else { -30.0 / ((b - a) as f64 / fs) }
    }

    #[test]
    fn engine_decay_law_and_rates_190dw() {
        for fs in [44100.0, 48000.0, 96000.0] {
            let n = (fs * 3.0) as usize;
            let at = 100usize;
            let dec = (19.0f32 / 199.0).cbrt();
            let (l, r) = impulse(n, at);
            let (l, r) = run_engine(PocketReverb::new(), &REVERB_DEFAULTS,
                                    &[(0, dec), (1, 1.0), (2, 1.0), (4, 0.0), (10, 1.0)], l, r, fs, 120.0);
            assert_eq!(reverb_param_text(0, dec), "2.0 s");
            let mono: Vec<f32> = (0..n).map(|i| l[i] + r[i]).collect();
            let slope = decay_slope(&mono, at + (0.1 * fs) as usize, fs);
            let want = -60.0 / 2.0 * 15553.0 / (15553.0 + 6036.0);
            assert!((slope - want).abs() < 0.05 * want.abs(), "fs {fs}: slope {slope} vs {want}");
            assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        }
    }

    #[test]
    fn engine_reverb2_tempo_delay_190dw() {
        let n = 96000;
        let run2 = |changes: &[(usize, f32)], bpm: f64| {
            let (l, r) = impulse(n, 10);
            run_engine(PocketReverb2::new(), &REVERB2_DEFAULTS, changes, l, r, 48000.0, bpm)
        };
        let synced = run2(&[(10, 0.25), (11, 1.0)], 120.0);
        let free = run2(&[(10, 0.125), (11, 0.0)], 120.0);
        assert_eq!(synced, free);
        let slow = run2(&[(10, 1.0), (11, 1.0)], 30.0);
        let top = run2(&[(10, 1.0), (11, 0.0)], 30.0);
        assert_eq!(slow.0, top.0);
        assert_ne!(slow.0, synced.0);
    }

    #[test]
    fn engine_extremes_finite_190dw() {
        // deterministic pseudo-noise in [-1, 1) (the C++ uses mt19937; the law checked is finiteness/boundedness)
        let mut state = 190u32;
        let mut noise = move || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / 8388608.0 - 1.0
        };
        let n = 48000;
        let nl: Vec<f32> = (0..n).map(|_| noise()).collect();
        let nr: Vec<f32> = (0..n).map(|_| noise()).collect();
        for v in [0.0f32, 1.0] {
            let check = |l: Vec<f32>, r: Vec<f32>, out: (Vec<f32>, Vec<f32>)| {
                let _ = (l, r);
                assert!(out.0.iter().chain(&out.1).all(|x| x.is_finite() && x.abs() < 1e4));
            };
            let out = run_engine(PocketReverbClassic::new(), &CLASSIC_DEFAULTS,
                                 &(0..20).map(|k| (k, v)).collect::<Vec<_>>(), nl.clone(), nr.clone(), 44100.0, 140.0);
            check(nl.clone(), nr.clone(), out);
            let out = run_engine(PocketReverb2::new(), &REVERB2_DEFAULTS,
                                 &(0..18).map(|k| (k, v)).collect::<Vec<_>>(), nl.clone(), nr.clone(), 44100.0, 140.0);
            check(nl.clone(), nr.clone(), out);
            let out = run_engine(PocketReverb::new(), &REVERB_DEFAULTS,
                                 &(0..15).map(|k| (k, v)).collect::<Vec<_>>(), nl.clone(), nr.clone(), 44100.0, 140.0);
            check(nl.clone(), nr.clone(), out);
        }
    }

    #[test]
    fn plate_id_and_room_helpers() {
        assert_eq!(id_control(10), DRY as i32);
        assert_eq!(id_control(11), EARLY as i32);
        assert_eq!(id_control(12), WET as i32);
        assert_eq!(id_control(13), SEPARATION as i32);
        assert_eq!((id_control(0), id_control(9), id_control(18)), (0, 9, ID_MOD_AMOUNT));
        // PocketReverb190dwTests.inc: room 51 at 48 kHz → rs = 66·48000/115 = 27547;
        // the first tank lines rs·142/107/379/277 / 20000.
        let rs = (66 * 48000) / 115;
        assert_eq!(rs, 27547);
        assert_eq!([scaled(rs, 142), scaled(rs, 107), scaled(rs, 379), scaled(rs, 277)], [195, 147, 522, 381]);
        assert_eq!(scaled(768000, 9263), 355699); // 64-bit product, no i32 wrap
    }
}
