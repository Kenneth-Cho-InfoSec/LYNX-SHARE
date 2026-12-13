//! PoiZone's voice engine (§1–§4 of REA_rodada44): envelopes, LFO, the voice pool, the oscillators, the 4-pole
//! filter at 8x oversampling, the decimator, the gate and the arpeggiator. Port of `class Engine` and the small
//! structs above it in `src/core/PoiZone.cpp`.

use super::fx::{Chorus, Delay, Gate, Shelf};
use super::{clampf, fl, fmax, fmax64, fmin, fmin64, i32_, lcg, powf32, u01};

pub const VOICE_COUNT: usize = 1024;
pub const CHUNK_MAX: usize = 64;

#[inline]
fn curve(t: f64, a: f64, b: f64, c: f64) -> f64 {
    let mut t = t;
    if c != 0.0 {
        let p = 10.0f64.powf(t * c);
        t = 1.0 - p * (1.0 - t);
    }
    (b - a) * t + a
}

// ------------------------------------------------------------------------------------------------- envelope (§3.2)
#[derive(Clone, Copy, Default)]
pub struct Env {
    pub rate: f64,
    pub peak: f64,
    pub rel_target: f64,
    pub start: f64,
    pub inc_a: f64,
    pub inc_d: f64,
    pub sus: f64,
    pub inc_r: f64,
    pub stage: i32,
    pub pos: f64,
    pub cur: f64,
    pub rel_from: f64,
    pub ca: f64,
    pub cd: f64,
    pub cr: f64,
    pub done: bool,
}

impl Env {
    pub fn new() -> Self {
        Self { done: true, ..Default::default() }
    }
    pub fn init(&mut self, mut a: f64, mut d: f64, s: f64, ca: f64, cd: f64, cr: f64, r: f64, pk: f64) {
        self.rate = r;
        self.peak = pk;
        self.rel_target = 0.0;
        self.start = if self.done { 0.0 } else { self.cur };
        if a <= 0.001 {
            a = 0.001;
        }
        if d <= 0.001 {
            d = 0.001;
        }
        self.ca = ca;
        self.cr = cr;
        self.done = false;
        self.stage = 0;
        self.sus = pk * s;
        self.pos = 0.0;
        self.cd = cd;
        self.inc_a = 1.0 / (a * self.rate);
        self.inc_d = 1.0 / (d * self.rate);
        self.set_release(0.0);
    }
    pub fn set_release(&mut self, mut r: f64) {
        if self.stage != 2 {
            if r <= 0.001 {
                r = 0.001;
            }
            self.inc_r = 1.0 / (r * self.rate);
        }
    }
    pub fn release(&mut self) {
        if self.stage != 2 {
            self.rel_from = self.cur;
            self.stage = 2;
            self.pos = 0.0;
        }
    }
    pub fn tick(&mut self, n: i32) -> f32 {
        self.cur = 0.0;
        let mut v = 0.0;
        if self.stage == 0 {
            let t = n as f64 * self.inc_a + self.pos;
            self.pos = t;
            if t >= 1.0 {
                v = self.peak;
                self.cur = v;
                self.stage = 1;
                self.pos = 0.0;
            } else {
                v = curve(t, self.start, self.peak, self.ca);
                self.cur = v;
            }
        } else if self.stage == 1 {
            let t = n as f64 * self.inc_d + self.pos;
            self.pos = t;
            if t >= 1.0 {
                v = self.sus;
                if v == 0.0 && self.rel_target == 0.0 {
                    self.stage = 2;
                    self.done = true;
                    v = self.sus;
                }
                self.cur = v;
                self.pos = 1.0;
            } else {
                v = curve(t, self.peak, self.sus, self.cd);
                self.cur = v;
            }
        } else if self.stage == 2 {
            let t = n as f64 * self.inc_r + self.pos;
            self.pos = t;
            if t >= 1.0 {
                self.done = true;
                v = self.rel_target;
                self.cur = v;
                self.pos = 1.0;
            } else {
                v = curve(t, self.rel_from, self.rel_target, self.cr);
                self.cur = v;
            }
        }
        if v < 0.0 {
            self.cur = 0.0;
            return 0.0;
        }
        v as f32
    }
}

// ------------------------------------------------------------------------------------------------------ LFO (§3.3)
#[derive(Clone, Copy)]
pub struct Lfo {
    pub rate: f64,
    pub phase: f64,
    pub rnd: f64,
    pub sync: f64,
    pub shape: i32,
    pub retrig: bool,
}

impl Default for Lfo {
    fn default() -> Self {
        Self { rate: 1.0, phase: 0.0, rnd: 0.0, sync: -1.0, shape: 2, retrig: false }
    }
}

impl Lfo {
    pub fn tick(&mut self, fs: f64, tempo: f64, n: i32, rng3: &mut u32) -> f32 {
        let mut r = self.rate;
        if self.sync > 0.0 {
            r = (0.066666666666666666 / self.sync) * tempo;
        }
        let old = self.phase;
        let mut p = (r / fs) * n as f64 + old;
        p = p - i32_(p) as f64;
        self.phase = p;
        match self.shape {
            0 => p as f32,
            1 => {
                if p < 0.5 { 1.0 } else { 0.0 }
            }
            2 => {
                let d = p + p;
                if d > 1.0 { (2.0 - d) as f32 } else { d as f32 }
            }
            3 => (p * 6.2831853071795862).cos() as f32,
            4 => {
                if p < old {
                    *rng3 = lcg(*rng3);
                    self.rnd = *rng3 as f64 * 2.3283064370807974e-10;
                }
                self.rnd as f32
            }
            _ => 0.0,
        }
    }
}

// ---------------------------------------------------------------------------------------------------- voice (§2)
#[derive(Clone)]
pub struct Voice {
    pub note: i32,
    pub uni_i: i32,
    pub uni_n: i32,
    pub drift: f32,
    pub vel: f32,
    pub x28: f32,
    pub grate: f32,
    pub gpos: f32,
    pub released: bool,
    pub counter: u32,
    pub pa1: f32,
    pub pa2: f32,
    pub pb1: f32,
    pub pb2: f32,
    pub inc_a: f32,
    pub lv_a: f32,
    pub dlv_a: f32,
    pub inc_b: f32,
    pub lv_b: f32,
    pub dlv_b: f32,
    pub xin: [f32; 4],
    pub y: [f32; 4],
    pub g: f32,
    pub k: f32,
    pub res: f32,
    pub m9c: f32,
    pub ma0: f32,
    pub ma4: f32,
    pub nlv: f32,
    pub dnlv: f32,
    pub amp: Env,
    pub eg: Env,
    pub g130: f32,
    pub d134: f32,
    pub g138: f32,
    pub d13c: f32,
    pub g140: f32,
    pub g144: f32,
    pub dc: f32,
    pub lfo: Lfo,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            note: -1,
            uni_i: 0,
            uni_n: 1,
            drift: 0.0,
            vel: 0.0,
            x28: 0.0,
            grate: 0.0,
            gpos: 0.0,
            released: false,
            counter: 0,
            pa1: 0.0,
            pa2: 0.0,
            pb1: 0.0,
            pb2: 0.0,
            inc_a: 0.0,
            lv_a: 0.0,
            dlv_a: 0.0,
            inc_b: 0.0,
            lv_b: 0.0,
            dlv_b: 0.0,
            xin: [0.0; 4],
            y: [0.0; 4],
            g: 0.0,
            k: 0.0,
            res: 0.0,
            m9c: 0.0,
            ma0: 0.0,
            ma4: 0.0,
            nlv: 0.0,
            dnlv: 0.0,
            amp: Env::new(),
            eg: Env::new(),
            g130: 0.0,
            d134: 0.0,
            g138: 0.0,
            d13c: 0.0,
            g140: 0.0,
            g144: 0.0,
            dc: 0.0,
            lfo: Lfo::default(),
        }
    }
}

impl Voice {
    fn glide(&mut self, n: i32) {
        let mut g = self.gpos;
        let t = self.note as f32;
        if g < t {
            g = (n as f32 * self.grate) + g;
            self.gpos = g;
            if t < g {
                self.gpos = t;
                return;
            }
        }
        if g <= t {
            return;
        }
        g = g - n as f32 * self.grate;
        self.gpos = g;
        if t <= g {
            return;
        }
        self.gpos = t;
    }
}

#[inline]
fn phase2(p1: f32, pw: f32) -> f32 {
    let mut p2 = p1 - (0.98999999999999999 - pw as f64 * 0.48999999999999999) as f32;
    if p2 < 0.0 {
        p2 = p2 + 1.0;
    }
    p2
}

// ------------------------------------------------------------------------------------------------- engine (§1–§4)
pub struct Engine {
    // three process-global LCGs of the DLL, started as in a freshly loaded DLL (§2.2)
    pub rng1: u32,
    pub rng2: u32,
    pub rng3: u32,
    pub voices: Vec<Voice>, // [0, 1024) the engine's list in order; [1024] the padding voice
    pub active: Vec<i32>,
    pub inactive: Vec<i32>,
    pub list_dirty: bool,
    pub fs: f64,
    pub fs8: f64,
    pub tempo: f64,
    pub ampc: f32,
    pub host_tl: [f32; 128],
    pub host_tr: [f32; 128],
    pub host_t: [f32; 128],
    pub host_fc: [f32; 128],
    pub host_fr: [f32; 128],
    // synthesizer section
    pub pitch_ofs: f32,
    pub glide_t: f32,
    pub vel_curve: f32,
    pub pb_range: f32,
    pub drift_amt: f32,
    pub uni_detune: f32,
    pub uni_pan: f32,
    pub gain: f32,
    pub cc7: f32,
    pub cc10: f32,
    pub x3904: f32,
    pub mw: f32,
    pub pb: f32,
    pub sustain: f32,
    pub glide_mode: i32,
    pub poly: i32,
    pub max_voices: i32,
    pub npoly: i32,
    pub unison: i32,
    pub last_note: i32,
    pub octaver: bool,
    pub mono: bool,
    pub counter: u32,
    pub held: [i32; 128],
    pub vel_tab: [f32; 128],
    pub mg_l: f32,
    pub mg_r: f32,
    // PoiZone section
    pub shape_a: f32,
    pub pw_a: f32,
    pub shape_b: f32,
    pub pw_b: f32,
    pub det_b: f32,
    pub bal: f32,
    pub noise: f32,
    pub egamt: f32,
    pub eg_a: f32,
    pub eg_d: f32,
    pub eg_s: f32,
    pub eg_r: f32,
    pub cut: f32,
    pub reso: f32,
    pub kbd: f32,
    pub veltrk: f32,
    pub amp_a: f32,
    pub amp_d: f32,
    pub amp_s: f32,
    pub amp_r: f32,
    pub lfoamt: f32,
    pub mwamt: f32,
    pub fine: f32,
    pub transp: f32,
    pub sem_b: i32,
    pub eg_dest: i32,
    pub fmode: i32,
    pub lfo_dest: i32,
    pub mw_dest: i32,
    pub sync_on: bool,
    pub ring: bool,
    pub lfo: Lfo,
    pub s_pw_a: f32,
    pub s_pw_b: f32,
    pub s_bal: f32,
    pub s_noise: f32,
    pub s_lfo_amt: f32,
    pub s_eg_amt: f32,
    pub s_mw_amt: f32,
    pub s_cut: f32,
    pub dec: [f32; 3],
    pub dst_l: [f32; 4],
    pub dst_r: [f32; 4],
    pub p: [f32; 160],
    // effects
    pub sh_l: Shelf,
    pub sh_r: Shelf,
    pub chorus: Chorus,
    pub delay: Delay,
    pub gate: Gate,
    pub playing: bool,
    pub songpos: f64,
    // arpeggiator (§4.3)
    pub arp_on: bool,
    pub arp_stopped: bool,
    pub arp_toggle: bool,
    pub arp_pending: bool,
    pub arp_mode: i32,
    pub arp_range: i32,
    pub arp_count: i32,
    pub arp_idx: i32,
    pub arp_dir: i32,
    pub arp_div: f64,
    pub arp_swing: f64,
    pub arp_phase: f64,
    pub arp_cur: [i32; 8],
    pub arp_note: [i32; 128],
    pub arp_vel: [f32; 128],
    pub buf_l: [f32; CHUNK_MAX * 8],
    pub buf_r: [f32; CHUNK_MAX * 8],
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            rng1: 22222,
            rng2: 2222,
            rng3: 2222,
            voices: vec![Voice::default(); VOICE_COUNT + 1],
            active: Vec::with_capacity(VOICE_COUNT + 1),
            inactive: Vec::with_capacity(VOICE_COUNT + 1),
            list_dirty: true,
            fs: 44100.0,
            fs8: 352800.0,
            tempo: 120.0,
            ampc: 0.0,
            host_tl: [0.0; 128],
            host_tr: [0.0; 128],
            host_t: [0.0; 128],
            host_fc: [0.0; 128],
            host_fr: [0.0; 128],
            pitch_ofs: 0.0,
            glide_t: 1e-4,
            vel_curve: 1.0,
            pb_range: 0.0,
            drift_amt: 0.01,
            uni_detune: 0.1,
            uni_pan: 0.0,
            gain: 1.0,
            cc7: 1.0,
            cc10: 0.5,
            x3904: 0.5,
            mw: 0.0,
            pb: 0.0,
            sustain: 0.0,
            glide_mode: 1,
            poly: 0,
            max_voices: 64,
            npoly: 0,
            unison: 1,
            last_note: -1,
            octaver: false,
            mono: false,
            counter: 0,
            held: [0; 128],
            vel_tab: [0.0; 128],
            mg_l: 0.0,
            mg_r: 0.0,
            shape_a: 0.0,
            pw_a: 0.0,
            shape_b: 0.0,
            pw_b: 0.0,
            det_b: 0.0,
            bal: 0.0,
            noise: 0.0,
            egamt: 0.0,
            eg_a: 0.0,
            eg_d: 0.0,
            eg_s: 0.0,
            eg_r: 0.0,
            cut: 0.0,
            reso: 0.0,
            kbd: 0.0,
            veltrk: 0.0,
            amp_a: 0.0,
            amp_d: 0.0,
            amp_s: 0.0,
            amp_r: 0.0,
            lfoamt: 0.0,
            mwamt: 0.0,
            fine: 0.0,
            transp: 0.0,
            sem_b: 0,
            eg_dest: 0,
            fmode: 0,
            lfo_dest: 0,
            mw_dest: 0,
            sync_on: false,
            ring: false,
            lfo: Lfo::default(),
            s_pw_a: 0.0,
            s_pw_b: 0.0,
            s_bal: 0.0,
            s_noise: 0.0,
            s_lfo_amt: 0.0,
            s_eg_amt: 0.0,
            s_mw_amt: 0.0,
            s_cut: 0.0,
            dec: [0.0; 3],
            dst_l: [0.0; 4],
            dst_r: [0.0; 4],
            p: [0.0; 160],
            sh_l: Shelf::default(),
            sh_r: Shelf::default(),
            chorus: Chorus::default(),
            delay: Delay::default(),
            gate: Gate::default(),
            playing: false,
            songpos: 0.0,
            arp_on: false,
            arp_stopped: true,
            arp_toggle: false,
            arp_pending: true,
            arp_mode: 0,
            arp_range: 1,
            arp_count: 0,
            arp_idx: -2,
            arp_dir: 1,
            arp_div: 1.0,
            arp_swing: 0.0,
            arp_phase: 0.0,
            arp_cur: [0; 8],
            arp_note: [-1; 128],
            arp_vel: [1.0; 128],
            buf_l: [0.0; CHUNK_MAX * 8],
            buf_r: [0.0; CHUNK_MAX * 8],
        };
        for j in 0..e.voices.len() {
            // the constructor gives every voice two random start phases (§2.2)
            e.rng1 = lcg(e.rng1);
            let a = clampf(u01(e.rng1), 0.0, 1.0);
            e.rng1 = lcg(e.rng1);
            let b = clampf(u01(e.rng1), 0.0, 1.0);
            e.voices[j].pa1 = a;
            e.voices[j].pa2 = a;
            e.voices[j].pb1 = b;
            e.voices[j].pb2 = b;
            e.reset_voice(j);
        }
        e.arp_reset();
        e
    }

    fn reset_voice_in(&mut self, v: &mut Voice) {
        reset_voice_fields(v);
        self.list_dirty = true;
    }
    pub fn reset_voice(&mut self, idx: usize) {
        let mut v = self.voices[idx].clone();
        self.reset_voice_in(&mut v);
        self.voices[idx] = v;
    }
    pub fn kill_voice(&mut self, idx: usize) {
        kill_voice_in(&mut self.voices[idx]);
        self.list_dirty = true;
    }

    // constructor tail and the wrapper's first rate set (§1.1)
    pub fn construct(&mut self) {
        for i in 0x51..0x9b {
            self.set_param(i, -1.0);
        }
        for i in 0..0x51 {
            self.set_param(i, Self::default_param(i));
        }
        self.set_rate(44100.0);
    }

    pub fn default_param(i: i32) -> f32 {
        match i {
            1 | 5 | 12 | 13 | 14 | 18 | 23 | 24 | 37 | 49 | 51 | 53 | 54 | 55 | 57 | 59 | 61 | 62 | 63 | 77 => 1.0,
            6 | 10 | 15 | 16 | 17 | 26 | 34 | 38 | 40 | 41 | 43 | 68 => 0.5,
            28 => 0.20000000298023224,
            29 => 0.10000000149011612,
            32 | 33 => 0.4285714328289032,
            35 => 0.30000001192092896,
            42 => 0.4000000059604645,
            76 => 12.0,
            _ => 0.0,
        }
    }

    // ---- parameters (§1.3)
    fn x4curve(v: f32, lo: f32, hi: f32) -> f32 {
        let mut t = (((v * v) * (v * v)) * (hi - lo)) + lo;
        t = if t <= lo { lo } else { t };
        t = if t >= hi { hi } else { t };
        t * 0.00100000005
    }
    fn sel(v: f32, scale: f32, bias: f32, hi: i32) -> i32 {
        i32_(((v * scale) + bias) as f64).clamp(0, hi)
    }

    pub fn set_param(&mut self, i: i32, v: f32) {
        if (0..160).contains(&i) {
            self.p[i as usize] = v;
        }
        if (0x51..0x51 + 0x4a).contains(&i) {
            return;
        }
        match i {
            0 => self.shape_a = if v != 0.0 { 1.0 } else { 0.0 },
            1 => self.pw_a = v,
            2 => self.sync_on = v != 0.0,
            3 => self.ring = v != 0.0,
            4 => self.shape_b = if v != 0.0 { 1.0 } else { 0.0 },
            5 => self.pw_b = v,
            6 => self.sem_b = -24 - i32_((v * -48.0) as f64),
            7 => self.det_b = v * 0.5,
            8 => self.bal = v,
            9 => self.noise = v,
            10 => self.egamt = (v + v) - 1.0,
            11 => self.eg_a = Self::x4curve(v, 5.0, 50000.0),
            12 => self.eg_d = Self::x4curve(v, 5.0, 50000.0),
            13 => self.eg_s = v,
            14 => self.eg_r = Self::x4curve(v, 5.0, 50000.0),
            15 => self.gain = powf32(10.0, (v * 1.5) - 1.0),
            16 => {
                self.fine = (v + v) - 1.0;
                self.pitch_ofs = self.fine + self.transp;
            }
            17 => {
                self.transp = (-24 - i32_((v * -48.0) as f64)) as f32;
                self.pitch_ofs = self.transp + self.fine;
            }
            18 => self.cut = v,
            19 => self.reso = v,
            20 => self.kbd = v,
            21 => self.veltrk = v,
            22 => self.amp_a = Self::x4curve(v, 1.0, 5000.0),
            23 => self.amp_d = Self::x4curve(v, 5.0, 20000.0),
            24 => self.amp_s = clampf(v * v, 0.0, 1.0),
            25 => self.amp_r = Self::x4curve(v, 15.0, 10000.0),
            26 => self.lfoamt = (v + v) - 1.0,
            27 => self.lfo.retrig = v != 0.0,
            28 => {
                let mut t = (((v * v) * v) * (v * v)) * 30.0;
                t = fmin(fmax(t, 0.0), 30.0);
                self.lfo.rate = fmax64(t as f64, 0.0);
            }
            29 => self.uni_detune = v * 1.5,
            30 => self.uni_pan = clampf(v, 0.0, 1.0),
            31 => {
                self.delay.reset();
                self.delay.on = v != 0.0;
            }
            32 => self.delay.set_time(0, v),
            33 => self.delay.set_time(1, v),
            34 => self.delay.set_fb(v),
            35 => self.delay.set_mod(v),
            36 => self.delay.set_hpf(v),
            37 => self.delay.set_lpf(v),
            38 => self.delay.set_wet(v),
            39 => self.chorus.on = v != 0.0,
            40 => self.chorus.set_rate_param(v),
            41 => self.chorus.set_depth(v),
            42 => self.chorus.set_wet(v),
            43 => self.mwamt = (v + v) - 1.0,
            44 => self.set_mono(v != 0.0),
            45 => self.octaver = v != 0.0,
            46 => {
                let mut t = clampf((v * v) * v, 0.0, 1.0);
                t = t + t;
                self.glide_t = if (t as f64) < 0.0001 { 9.99999975e-05 } else { t };
            }
            47 => self.gate.mix = clampf(v, 0.0, 1.0),
            48 => self.gate.set_smooth(v),
            49..=64 => self.gate.steps[(i - 49) as usize] = 1.0 - i32_(v as f64) as f32,
            65 => self.eg_dest = Self::sel(v, 4.0, 0.00039999999, 4),
            66 => self.fmode = Self::sel(v, 2.0, 0.000199999995, 2),
            67 => self.lfo_dest = Self::sel(v, 5.0, 0.000499999966, 5),
            68 => self.lfo.shape = Self::sel(v, 4.0, 0.00039999999, 4),
            69 => {
                let m = i32_(((v * 4.0) + 0.00039999999) as f64).clamp(0, 4);
                self.set_arp(m != 0, m - 1);
            }
            70 => self.arp_range = (Self::sel(v, 3.0, 0.000299999985, 3) + 1).clamp(1, 4),
            71 => self.mw_dest = Self::sel(v, 4.0, 0.00039999999, 4),
            72 | 73 => {
                let a = self.p[72];
                let b = self.p[73];
                self.glide_mode = if a == 0.0 { if b == 0.0 { 0 } else { 2 } } else if b == 0.0 { 1 } else { 3 };
            }
            75 => {
                const U: [i32; 7] = [1, 2, 3, 4, 8, 12, 16];
                let k = i32_(v as f64);
                if (0..=6).contains(&k) {
                    self.unison = U[k as usize].min(16);
                }
            }
            76 => {
                let p = i32_(v as f64) + 1;
                self.poly = if p >= 1 && p <= self.max_voices { p } else { self.max_voices };
            }
            77 | 79 => {
                const D: [f64; 7] = [0.5, 1.0, 2.0, 3.0, 4.0, 8.0, 16.0];
                let k = i32_(v as f64);
                if (0..=6).contains(&k) {
                    if i == 77 {
                        self.arp_div = fmax64(D[k as usize], 0.25);
                    } else {
                        self.gate.div = D[k as usize];
                    }
                }
            }
            78 => self.pb_range = (i32_(v as f64) + 1) as f32,
            80 => {
                const D: [f64; 11] = [-1.0, 1.0, 2.0, 3.0, 4.0, 8.0, 12.0, 16.0, 32.0, 64.0, 128.0];
                self.lfo.sync = D[i32_(v as f64).clamp(0, 10) as usize];
            }
            157 => self.mw = v,
            158 => self.pb = (v + v) - 1.0,
            _ => {}
        }
    }

    pub fn all_notes_off_raw(&mut self) {
        let sus = self.sustain;
        self.sustain = 0.0;
        for k in 0..128 {
            self.note_off(k);
        }
        self.sustain = sus;
    }
    pub fn set_mono(&mut self, m: bool) {
        if self.mono != m {
            self.mono = m;
            self.all_notes_off_raw();
        }
    }
    pub fn set_arp(&mut self, on: bool, mode: i32) {
        if self.arp_on != on {
            self.all_notes_off_raw();
            self.arp_on = on;
        }
        if on {
            self.arp_mode = mode.clamp(0, 3);
        }
    }

    pub fn load_state(&mut self, s: &[u8]) {
        let Some(n) = super::state_header(s) else { return };
        for i in 0..n {
            let v = f32::from_le_bytes([s[12 + 4 * i], s[13 + 4 * i], s[14 + 4 * i], s[15 + 4 * i]]);
            self.set_param(i as i32, v);
        }
    }

    // ---- sample rate (§1.1)
    pub fn set_rate(&mut self, r: f64) {
        self.fs = r;
        self.all_notes_off_raw();
        for j in 0..self.voices.len() {
            let mut v = self.voices[j].clone();
            self.reset_voice_in(&mut v);
            v.gpos = 48.0;
            self.voices[j] = v;
        }
        self.mg_l = self.master_gain(false);
        self.mg_r = self.master_gain(true);
        self.last_note = -1;
        self.arp_reset();
        if !self.arp_stopped {
            self.arp_stopped = true;
            self.arp_all_notes_off();
            self.arp_reset();
        }
        self.delay.set_rate(self.fs);
        self.chorus.set_rate(self.fs);
        self.sh_l.set_rate(self.fs as f32);
        self.sh_r.set_rate(self.fs as f32);
        self.sh_l.reset();
        self.sh_r.reset();
        self.delay.reset();
        self.chorus.reset();
        self.fs8 = self.fs * 8.0;
        self.ampc = (self.fs * 6.8027210884353747e-08) as f32;
        let w = (self.fs * 0.26179938779914941) / self.fs;
        let sn = w.sin();
        let cs = w.cos();
        let r1 = 1.0 / (sn + 2.0);
        self.dec[0] = fl(((1.0 - cs) / (sn * 0.5 + 2.0)) as f32);
        self.dec[1] = fl(((cs * -4.0) * r1) as f32);
        self.dec[2] = fl(((2.0 - sn) * r1) as f32);
        self.lfo.phase = 0.0;
        self.s_pw_a = self.pw_a;
        self.s_pw_b = self.pw_b;
        self.s_bal = self.bal;
        self.s_noise = self.noise;
        self.s_lfo_amt = self.lfoamt;
        self.s_eg_amt = self.egamt;
        self.s_mw_amt = self.mwamt;
        self.s_cut = self.cut;
        self.dst_l = [0.0; 4];
        self.dst_r = [0.0; 4];
        self.sh_l.reset();
        self.sh_r.reset();
        self.delay.reset();
        self.chorus.reset();
    }

    pub fn master_gain(&self, right: bool) -> f32 {
        let mut g = (self.gain * self.cc7) * 0.5;
        let mut f = (((self.cc10 - 0.5) + self.cc10) - 0.5) + (self.x3904 + self.x3904);
        f = clampf(f, 0.0, 2.0);
        if g <= 0.0 {
            return 0.0;
        }
        if !right {
            if 1.0 < f {
                return g * (2.0 - f);
            }
        } else if f < 1.0 {
            g = g * f;
        }
        g
    }

    // ---- notes (§2.3)
    pub fn max_alloc(&self) -> i32 {
        let n = if self.npoly <= self.poly { self.npoly } else { self.poly };
        (n * self.unison).min(VOICE_COUNT as i32)
    }

    pub fn note_on(&mut self, note: i32, vel7: i32) {
        let v = vel7 as f32 * 0.007874015718698502;
        self.vel_tab[note as usize] = v;
        if vel7 == 0 {
            self.note_off_raw(note);
            return;
        }
        self.held[note as usize] = i32_((v * 127.0) as f64);
        if self.arp_on {
            self.arp_event();
            return;
        }
        self.voice_event(note, v);
    }
    pub fn note_off(&mut self, note: i32) {
        self.vel_tab[note as usize] = 0.0;
        self.note_off_raw(note);
    }
    fn note_off_raw(&mut self, note: i32) {
        if self.sustain != 0.0 {
            return;
        }
        self.held[note as usize] = 0;
        if self.arp_on {
            self.arp_event();
            return;
        }
        self.voice_event(note, 0.0);
    }
    fn voice_event(&mut self, note: i32, vel: f32) {
        self.held[note as usize] = i32_((vel * 127.0) as f64);
        if self.poly == 0 {
            return;
        }
        if self.mono {
            self.mono_event(note, vel);
        } else {
            self.poly_event(note, vel);
        }
    }

    fn start_voice(&mut self, idx: usize) {
        let (aa, ad, as_, ea, ed, es) = (self.amp_a, self.amp_d, self.amp_s, self.eg_a, self.eg_d, self.eg_s);
        let fs8 = self.fs8;
        let lfo = self.lfo;
        let v = &mut self.voices[idx];
        v.amp.init(aa as f64, ad as f64, as_ as f64, 0.0, -2.5, -2.5, fs8, v.vel as f64);
        v.eg.done = true;
        v.eg.init(ea as f64, ed as f64, es as f64, -2.0, -2.0, -2.0, fs8, 1.0);
        v.lfo = lfo;
        if v.lfo.retrig {
            v.lfo.phase = 0.0;
        }
        self.list_dirty = true;
    }
    fn release_voice(&mut self, idx: usize) {
        let (ar, er) = (self.amp_r, self.eg_r);
        let v = &mut self.voices[idx];
        v.amp.set_release(ar as f64);
        v.eg.set_release(er as f64);
        v.amp.release();
        v.eg.release();
    }
    fn drift_draw(&mut self) -> f32 {
        self.rng2 = lcg(self.rng2);
        u01(self.rng2) - 1.0
    }

    fn poly_event(&mut self, note: i32, vel: f32) {
        if vel == 0.0 {
            for j in 0..VOICE_COUNT {
                if self.voices[j].note == note {
                    self.voices[j].released = true;
                    self.release_voice(j);
                }
            }
            return;
        }
        let r = self.drift_draw();
        let mut frm = note;
        if 0.0 <= self.last_note as f32 as f64 {
            frm = self.last_note;
        }
        let mut from = frm as f32;
        if self.glide_mode == 1 || self.glide_mode == 3 {
            from = note as f32;
            let mut best = -1;
            let mut bd = 0x80;
            for k in 0..128 {
                if self.held[k] != 0 && k as i32 != note && (note - k as i32).abs() < bd {
                    bd = (note - k as i32).abs();
                    best = k as i32;
                }
            }
            if best >= 0 {
                from = best as f32;
            }
        }
        let lim = self.max_alloc();
        for u in 0..self.unison {
            let mut chosen: Option<usize> = None;
            let mut old_held = 0usize;
            let mut old_rel = 0usize;
            for j in 0..lim as usize {
                let v = &self.voices[j];
                if v.note < 0 {
                    chosen = Some(j);
                    break;
                }
                if !v.released {
                    if v.counter < self.voices[old_held].counter {
                        old_held = j;
                    }
                } else if v.counter < self.voices[old_rel].counter {
                    old_rel = j;
                }
            }
            let idx = chosen.unwrap_or(if self.voices[old_rel].released { old_rel } else { old_held });
            let counter = self.counter;
            self.counter = self.counter.wrapping_add(1);
            let glide_t = self.glide_t;
            let fs = self.fs;
            let drift_amt = self.drift_amt;
            let vel_curve = self.vel_curve;
            let unison = self.unison;
            let glide_mode = self.glide_mode;
            let v = &mut self.voices[idx];
            v.counter = counter;
            v.note = note;
            v.uni_i = u;
            v.uni_n = unison;
            v.drift = (r + r) * drift_amt;
            v.vel = powf32(vel, vel_curve);
            v.gpos = from;
            v.released = false;
            if (glide_t as f64) < 0.001 {
                v.gpos = v.note as f32;
            }
            if glide_mode == 0 || glide_mode == 1 {
                v.grate = (12.0 / (fs * glide_t as f64)) as f32;
            } else {
                v.grate = ((v.note as f32 - v.gpos).abs() as f64 / (fs * glide_t as f64)) as f32;
            }
            self.start_voice(idx);
        }
        self.last_note = note;
    }

    fn mono_event(&mut self, note: i32, vel: f32) {
        if vel == 0.0 {
            let mut best = -1;
            let mut bd = 0x80;
            for k in 0..128 {
                if self.held[k] != 0 && (note - k as i32).abs() < bd {
                    bd = (note - k as i32).abs();
                    best = k as i32;
                }
            }
            for j in 0..VOICE_COUNT {
                if self.voices[j].note != note {
                    continue;
                }
                if best >= 0 {
                    let counter = self.counter;
                    self.counter = self.counter.wrapping_add(1);
                    let glide_t = self.glide_t;
                    let fs = self.fs;
                    let v = &mut self.voices[j];
                    v.counter = counter;
                    v.note = best;
                    v.grate = (12.0 / (fs * glide_t as f64)) as f32;
                    self.last_note = best;
                } else {
                    self.voices[j].released = true;
                    self.release_voice(j);
                }
            }
            return;
        }
        let r = self.drift_draw();
        let mut frm = note;
        if 0.0 <= self.last_note as f32 as f64 {
            frm = self.last_note;
        }
        let mut from = frm as f32;
        let head_off = self.voices[0].note < 0 || self.voices[0].released;
        if (self.glide_mode == 1 || self.glide_mode == 3) && head_off {
            from = note as f32;
        }
        let unison = self.unison;
        let glide_mode = self.glide_mode;
        let glide_t = self.glide_t;
        let fs = self.fs;
        let drift_amt = self.drift_amt;
        let vel_curve = self.vel_curve;
        for u in 0..unison as usize {
            let was_off = self.voices[u].note < 0 || self.voices[u].released;
            let counter = self.counter;
            self.counter = self.counter.wrapping_add(1);
            let v = &mut self.voices[u];
            v.counter = counter;
            v.note = note;
            v.drift = (r + r) * drift_amt;
            v.released = false;
            v.uni_i = u as i32;
            v.uni_n = unison;
            if glide_mode == 0 || glide_mode == 1 {
                v.grate = (12.0 / (fs * glide_t as f64)) as f32;
            } else {
                v.grate = ((v.note as f32 - v.gpos).abs() as f64 / (fs * glide_t as f64)) as f32;
            }
            if was_off {
                v.vel = powf32(vel, vel_curve);
                v.gpos = from;
                if (glide_t as f64) < 0.001 {
                    v.gpos = v.note as f32;
                }
                self.start_voice(u);
            }
        }
        self.last_note = note;
    }

    // ---- arpeggiator (§4.3)
    pub fn arp_reset(&mut self) {
        self.arp_phase = 0.0;
        self.arp_toggle = false;
        self.arp_pending = true;
        self.arp_idx = -2;
        self.arp_dir = 1;
        self.arp_cur = [-1; 8];
    }
    pub fn arp_all_notes_off(&mut self) {
        for j in 0..8 {
            let c = self.arp_cur[j];
            if c >= 0 {
                self.voice_event(c, 0.0);
                self.arp_cur[j] = -1;
            }
        }
    }
    fn arp_event(&mut self) {
        let mut keys = [0i32; 128];
        let mut n = 0;
        for k in 0..128 {
            if self.vel_tab[k] != 0.0 {
                keys[n] = k as i32;
                n += 1;
            }
        }
        if n == 0 {
            if !self.arp_stopped {
                self.arp_stopped = true;
                self.arp_all_notes_off();
                self.arp_reset();
            }
            return;
        }
        if self.arp_stopped {
            self.arp_stopped = false;
            self.arp_all_notes_off();
            self.arp_reset();
        }
        for i in 0..n {
            for o in 0..self.arp_range {
                let idx = (i as i32 + o * n as i32).clamp(0, 127) as usize;
                self.arp_note[idx] = keys[i] + 12 * o;
                self.arp_vel[idx] = self.vel_tab[keys[i] as usize];
            }
        }
        self.arp_count = (self.arp_range * n as i32).clamp(1, 128);
    }
    fn arp_tick(&mut self, n: i32) {
        if self.arp_stopped {
            return;
        }
        if self.arp_pending {
            self.arp_pending = false;
            let c = self.arp_count;
            match self.arp_mode {
                0 => {
                    if c <= self.arp_idx || self.arp_idx < 0 {
                        self.arp_idx = 0;
                    }
                }
                1 => {
                    if self.arp_idx < 0 {
                        self.arp_idx = c - 1;
                    }
                }
                2 => {
                    let mut i1 = self.arp_idx;
                    if i1 < -1 {
                        self.arp_idx = 0;
                        self.arp_dir = 1;
                        i1 = 0;
                    } else if i1 < 0 {
                        i1 = 1;
                        self.arp_idx = 1;
                        self.arp_dir = 1;
                    }
                    let i2 = c - 1;
                    if i2 < i1 {
                        i1 = c - 2;
                        self.arp_dir = 0;
                        self.arp_idx = i1;
                    }
                    if i1 < 0 {
                        self.arp_idx = 0;
                        i1 = 0;
                    }
                    if i2 < i1 {
                        self.arp_idx = i2;
                    }
                }
                _ => {
                    self.rng2 = lcg(self.rng2);
                    let mut i = i32_(u01(self.rng2) as f64 * c as f64);
                    self.arp_idx = i;
                    if i < 0 {
                        self.arp_idx = 0;
                        i = 0;
                    }
                    if c <= i {
                        self.arp_idx = c - 1;
                    }
                }
            }
            let mut note = -1;
            let mut vl = 1.0f32;
            if self.arp_idx >= 0 && self.arp_idx < 128 {
                note = self.arp_note[self.arp_idx as usize];
                vl = self.arp_vel[self.arp_idx as usize];
            }
            for j in 0..8 {
                let nn = if j == 0 { note.min(0x7f) } else { -1 };
                if self.arp_cur[j] >= 0 {
                    let c = self.arp_cur[j];
                    self.voice_event(c, 0.0);
                }
                self.arp_cur[j] = nn;
                if nn >= 0 {
                    self.voice_event(nn, vl * 1.0);
                }
            }
            if self.arp_mode == 0 {
                self.arp_idx += 1;
            } else if self.arp_mode == 1 {
                self.arp_idx -= 1;
            } else if self.arp_mode == 2 {
                self.arp_idx = if self.arp_dir != 0 { self.arp_idx + 1 } else { self.arp_idx - 1 };
            }
        }
        let per = if !self.arp_toggle { self.arp_swing + 1.0 } else { 1.0 - self.arp_swing };
        let mut ph = n as f64 * (((0.066666666666666666 / self.arp_div) * self.tempo) / self.fs) + self.arp_phase;
        self.arp_phase = ph;
        if per <= ph {
            let mut t = self.arp_toggle;
            while per <= ph {
                t = !t;
                ph = ph - per;
            }
            self.arp_phase = ph;
            self.arp_pending = true;
            self.arp_toggle = t;
        }
    }

    // ---- per-voice control values (§3)
    fn pitch(&self, v: &Voice) -> f32 {
        let oct = if self.octaver && (v.uni_i & 1) != 0 { 12.0 } else { 0.0 };
        let mut spread = 0.0;
        if v.uni_n > 1 {
            spread = ((v.uni_i as f32 * self.uni_detune) / (v.uni_n - 1) as f32) - self.uni_detune * 0.5;
        }
        let mut t = self.pitch_ofs + v.gpos;
        t = t + (spread + self.host_t[v.note as usize]);
        t = t + oct;
        t = t + v.drift;
        t = t + self.pb_range * self.pb;
        t = t + v.x28;
        t
    }
    fn freq(&self, v: &Voice) -> f32 {
        let p = (self.pitch(v) - 57.0) * 0.0833333358;
        ((2.0f64).powf(p as f64) * 220.0) as f32
    }
    fn pan_gain(&self, idx: usize, right: bool) -> f32 {
        let v = &self.voices[idx];
        let mut f = 0.0;
        if v.uni_n > 1 {
            f = v.uni_i as f32 / (v.uni_n - 1) as f32;
            f = (f + f) - 1.0;
        }
        f = f * self.uni_pan;
        if right {
            (clampf(1.0 - f, 0.0, 1.0) * self.host_tr[v.note as usize]) * 0.5
        } else {
            (clampf(f + 1.0, 0.0, 1.0) * self.host_tl[v.note as usize]) * 0.5
        }
    }

    fn block(&mut self, idx: usize, n8: i32) {
        self.voices[idx].glide(n8);
        if self.voices[idx].amp.done {
            self.kill_voice(idx);
            return;
        }
        let egv = self.voices[idx].eg.tick(n8);
        self.voices[idx].lfo.rate = self.lfo.rate;
        self.voices[idx].lfo.shape = self.lfo.shape;
        self.voices[idx].lfo.sync = self.lfo.sync;
        let mut rng3 = self.rng3;
        let mut lv = self.voices[idx].lfo.tick(self.fs8, self.tempo as f32 as f64, n8, &mut rng3);
        self.rng3 = rng3;
        if self.mw_dest == 1 {
            lv = lv * (self.s_mw_amt * self.mw);
        }
        let av = self.voices[idx].amp.tick(n8) * 10.0;
        let mut pan = 0.5;
        if self.lfo_dest == 5 {
            pan = ((lv * self.s_lfo_amt) + 1.0) * 0.5;
        }
        pan = clampf(pan, 0.0, 1.0);
        let inv = 1.0 / n8 as f32;
        let gl = self.pan_gain(idx, false);
        let d = (((gl * av) * pan) - self.voices[idx].g130) * inv;
        self.voices[idx].d134 = d;
        let gr = self.pan_gain(idx, true);
        let d2 = (((gr * av) * (1.0 - pan)) - self.voices[idx].g138) * inv;
        self.voices[idx].d13c = d2;
        {
            let v = &mut self.voices[idx];
            v.g130 = fl(v.g130);
            v.d134 = fl(d);
            v.g138 = fl(v.g138);
            v.d13c = fl(d2);
            v.g140 = fl(v.g140);
            v.g144 = fl(v.g144);
        }
        let nl = self.voices[idx].nlv;
        let dnlv = fl((self.s_noise - nl) * inv);
        self.voices[idx].dnlv = dnlv;
        self.voices[idx].nlv = fl(nl);
        self.osc_a(idx, n8, egv, lv);
        self.osc_b(idx, n8, egv, lv);
        self.filt(idx, egv, lv);
    }

    fn osc_a(&mut self, idx: usize, n8: i32, egv: f32, lv: f32) {
        let mut f = self.freq(&self.voices[idx]);
        let mut pw = self.s_pw_a;
        if self.eg_dest == 1 || self.eg_dest == 2 {
            let x = ((i32_((self.s_eg_amt * 24.0) as f64) as f32) * egv) * 0.0833333358;
            f = ((2.0f64).powf(x as f64) * f as f64) as f32;
        }
        if self.eg_dest == 3 || self.eg_dest == 4 {
            pw = pw + egv * self.s_eg_amt;
        }
        if self.lfo_dest == 1 || self.lfo_dest == 2 {
            let l = self.s_lfo_amt;
            let mut x = ((l * l) * (l * l)) * lv;
            x = if l > 0.0 { x * 2.0 } else { x * -2.0 };
            f = f * powf32(2.0, x);
        }
        if self.lfo_dest == 3 || self.lfo_dest == 4 {
            pw = pw + lv * self.s_lfo_amt;
        }
        if self.mw_dest == 2 {
            let m = self.s_mw_amt;
            f = f * powf32(2.0, (((m * m) * m) * self.mw) * 2.0);
        } else if self.mw_dest == 3 || self.mw_dest == 4 {
            pw = pw + self.s_mw_amt * self.mw;
        }
        f = if f > 0.0 { f } else { 0.0 };
        pw = clampf(pw, 0.0, 1.0);
        if f as f64 > self.fs8 * 0.5 {
            f = (self.fs8 * 0.5) as f32;
        }
        let inc = (f as f64 / self.fs8) as f32;
        self.voices[idx].inc_a = inc;
        let lv0 = self.voices[idx].lv_a;
        let dlv = fl((((1.0 - self.s_bal) * (1.0 - self.s_noise)) - lv0) / n8 as f32);
        self.voices[idx].dlv_a = dlv;
        self.voices[idx].lv_a = fl(lv0);
        let p1 = self.voices[idx].pa1;
        let p2 = phase2(p1, pw);
        self.voices[idx].inc_a = fl(inc);
        self.voices[idx].pa1 = fl(p1);
        self.voices[idx].pa2 = fl(p2);
    }

    fn osc_b(&mut self, idx: usize, n8: i32, egv: f32, lv: f32) {
        let x = ((self.sem_b as f32) + self.det_b) * 0.0833333358;
        let mut f = (self.freq(&self.voices[idx]) as f64 * (2.0f64).powf(x as f64)) as f32;
        let mut pw = self.s_pw_b;
        if self.eg_dest == 2 {
            let yv = ((i32_((self.s_eg_amt * 24.0) as f64) as f32) * egv) * 0.0833333358;
            f = ((2.0f64).powf(yv as f64) * f as f64) as f32;
        } else if self.eg_dest == 4 {
            pw = pw + egv * self.s_eg_amt;
        }
        if self.lfo_dest == 2 {
            let l = self.s_lfo_amt;
            let mut yv = ((l * l) * (l * l)) * lv;
            yv = if l > 0.0 { yv * 2.0 } else { yv * -2.0 };
            f = f * powf32(2.0, yv);
        } else if self.lfo_dest == 4 {
            pw = pw + lv * self.s_lfo_amt;
        }
        if self.mw_dest == 4 {
            pw = pw + self.s_mw_amt * self.mw;
        }
        f = if f > 0.0 { f } else { 0.0 };
        pw = clampf(pw, 0.0, 1.0);
        if f as f64 > self.fs8 * 0.5 {
            f = (self.fs8 * 0.5) as f32;
        }
        let inc = (f as f64 / self.fs8) as f32;
        self.voices[idx].inc_b = inc;
        let lv0 = self.voices[idx].lv_b;
        let dlv = fl((((1.0 - self.s_noise) * self.s_bal) - lv0) / n8 as f32);
        self.voices[idx].dlv_b = dlv;
        self.voices[idx].lv_b = fl(lv0);
        let p1 = self.voices[idx].pb1;
        let p2 = phase2(p1, pw);
        self.voices[idx].inc_b = fl(inc);
        self.voices[idx].pb1 = fl(p1);
        self.voices[idx].pb2 = fl(p2);
    }

    fn filt(&mut self, idx: usize, egv: f32, lv: f32) {
        let p = self.pitch(&self.voices[idx]);
        let mut x = ((p - 56.0) * self.kbd) as f64 * 0.0083999999999999995;
        x = x + (((self.voices[idx].vel as f64) - 0.5) * self.veltrk as f64) * 0.5;
        x = x + self.host_fc[self.voices[idx].note as usize] as f64;
        if self.eg_dest == 0 {
            let a = self.s_eg_amt;
            let t = ((a * a) * egv) as f64;
            x = if a > 0.0 { x + t } else { x - t };
        }
        if self.lfo_dest == 0 {
            let a = self.s_lfo_amt;
            let t = ((a * a) * lv) as f64;
            x = if a > 0.0 { x + t } else { x - t };
        }
        if self.mw_dest == 0 {
            let a = self.s_mw_amt;
            let t = ((a * a) * self.mw) as f64;
            x = if a > 0.0 { x + t } else { x - t };
        }
        x = self.s_cut as f64 * 1.1000000000000001 + x;
        x = fmin64(fmax64(x, 0.0), 0.91000000000000003);
        let w = (2.0f64).powf(x * 10.0 + 6.0) / self.fs8;
        let kk = ((w * 3.6000000000000001 - (w * 1.6000000000000001) * w) - 1.0) as f32;
        self.voices[idx].k = kk;
        self.voices[idx].g = (kk + 1.0) * 0.5;
        let ex = (1.3862490000000001 - x * 1.5233505494505493).exp() + 1.0;
        let mut r = self.host_fr[self.voices[idx].note as usize] as f64 + self.reso as f64;
        r = fmin64(fmax64(r, 0.0), 1.0);
        self.voices[idx].res = ((ex * r) * 2.0534400000000002) as f32;
        let mut a11 = 0.0f32;
        let mut a0 = 0.0f32;
        let mut a1 = 0.0f32;
        if self.fmode == 0 {
            a11 = 1.0;
        } else if self.fmode == 1 {
            a0 = 1.0;
        } else if self.fmode == 2 {
            a1 = 1.0;
        }
        a0 = a0 * 3.0;
        self.voices[idx].ma4 = a1;
        self.voices[idx].ma0 = -a0;
        self.voices[idx].m9c = (a11 - a1) + a0;
    }

    // ---- one engine chunk (§1.2)
    pub fn process(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let c = 0.0399999991f32;
        self.s_pw_a = ((self.pw_a - self.s_pw_a) * c) + self.s_pw_a;
        self.s_pw_b = ((self.pw_b - self.s_pw_b) * c) + self.s_pw_b;
        self.s_bal = ((self.bal - self.s_bal) * c) + self.s_bal;
        self.s_noise = ((self.noise - self.s_noise) * c) + self.s_noise;
        self.s_lfo_amt = ((self.lfoamt - self.s_lfo_amt) * c) + self.s_lfo_amt;
        self.s_eg_amt = ((self.egamt - self.s_eg_amt) * c) + self.s_eg_amt;
        self.s_mw_amt = ((self.mwamt - self.s_mw_amt) * c) + self.s_mw_amt;
        self.s_cut = ((self.cut - self.s_cut) * c) + self.s_cut;
        if self.list_dirty {
            self.active.clear();
            self.inactive.clear();
            for j in 0..VOICE_COUNT {
                if self.voices[j].note >= 0 {
                    self.active.push(j as i32);
                } else {
                    self.inactive.push(j as i32);
                }
            }
            self.inactive.push(VOICE_COUNT as i32);
            self.list_dirty = false;
        }
        let n8 = (n * 8) as i32;
        out_l[..n].fill(0.0);
        out_r[..n].fill(0.0);
        let cnt = self.active.len();
        if cnt > 0 {
            let na = self.active.len();
            fn at(active: &[i32], inactive: &[i32], k: usize) -> usize {
                if k < active.len() { active[k] as usize } else { inactive[k - active.len()] as usize }
            }
            let _ = na;
            let mut k = 0usize;
            let mut rem = cnt as i32;
            let mut first = true;
            while rem > 0 {
                if rem < 2 {
                    let idx = at(&self.active, &self.inactive, k);
                    self.block(idx, n8);
                    self.render1(idx, n8, first);
                    first = false;
                    k += 1;
                    rem -= 1;
                } else {
                    let group = [
                        at(&self.active, &self.inactive, k),
                        at(&self.active, &self.inactive, k + 1),
                        at(&self.active, &self.inactive, k + 2),
                        at(&self.active, &self.inactive, k + 3),
                    ];
                    for &idx in &group {
                        if self.voices[idx].note >= 0 {
                            self.block(idx, n8);
                        }
                    }
                    self.render4(group, n8, first);
                    first = false;
                    k += 4;
                    rem -= 4;
                }
            }
            self.decimate(out_l, out_r, n);
        }
        self.run_gate(out_l, out_r, n, cnt);
        for i in 0..n {
            // FX (§5): shelves, chorus, delay
            out_l[i] = self.sh_l.tick(out_l[i]);
            out_r[i] = self.sh_r.tick(out_r[i]);
        }
        self.delay.tempo = self.tempo;
        let (tl, tr) = (self.delay.tl, self.delay.tr);
        self.delay.set_time(0, tl);
        self.delay.set_time(1, tr);
        self.chorus.run(out_l, out_r, n);
        self.delay.run(out_l, out_r, n);
        if self.arp_on {
            self.arp_tick(n as i32);
        }
        let tl = self.master_gain(false);
        let tr = self.master_gain(true);
        let kk = 0.00499999989f32;
        for i in 0..n {
            out_l[i] = self.mg_l * out_l[i];
            out_r[i] = out_r[i] * self.mg_r;
            self.mg_l = ((tl - self.mg_l) * kk) + self.mg_l;
            self.mg_r = ((tr - self.mg_r) * kk) + self.mg_r;
        }
        let mut rng3 = self.rng3;
        self.lfo.tick(self.fs, self.tempo, n as i32, &mut rng3);
        self.rng3 = rng3;
    }

    fn run_gate(&mut self, l: &mut [f32], r: &mut [f32], n: usize, nvoices: usize) {
        let playing = self.playing;
        let tempo = self.tempo;
        let fs = self.fs;
        let gt = &mut self.gate;
        if nvoices == 0 {
            gt.reset();
            return;
        }
        if playing {
            let d = (self.songpos * 4.0) / gt.div;
            let u = d as i64 as u32;
            gt.step = (u & 15) as i32;
            gt.ph = d - u as i32 as f64;
        }
        if 0.00100000005f32 > gt.mix {
            return;
        }
        let mut inc = 1.0;
        if gt.div > 0.0 {
            inc = (0.066666666666666666 / gt.div) * tempo;
        }
        inc = inc / fs;
        for i in 0..n {
            let p = inc + gt.ph;
            gt.ph = p;
            if p > 1.0 {
                let st = gt.step + 1;
                gt.step = if st > 15 { 0 } else { st };
                gt.ph = p - 1.0;
            }
            let mut g = (((1.0 - gt.steps[gt.step as usize] * gt.mix) - gt.g) * gt.smooth) + gt.g;
            gt.g = g;
            if g < 9.99999997e-07 && g > -9.99999997e-07 {
                gt.g = 0.0;
                g = 0.0;
            }
            l[i] = g * l[i];
            r[i] = r[i] * gt.g;
        }
    }

    fn render1(&mut self, idx: usize, n8: i32, first: bool) {
        let ac = self.ampc;
        let sha = self.shape_a;
        let shb = self.shape_b;
        let sync_on = self.sync_on;
        let ring = self.ring;
        let mut r = self.rng1;
        for i in 0..n8 as usize {
            let v = &mut self.voices[idx];
            let mut a1 = v.pa1 - v.inc_a;
            let mut a2 = v.pa2 - v.inc_a;
            let mut b1 = v.pb1 - v.inc_b;
            let mut b2 = v.pb2 - v.inc_b;
            let nl = v.nlv;
            r = lcg(r);
            let nz = ((r as f64 * 2.3283064370807974e-10) as f32 - 0.125) * nl;
            if a1 < 0.0 {
                a1 = a1 + 1.0;
            }
            if a2 < 0.0 {
                a2 = a2 + 1.0;
            }
            let mut w = 0.0f32;
            if b1 < 0.0 {
                b1 = b1 + 1.0;
                w = 1.0;
            }
            if b2 < 0.0 {
                b2 = b2 + 1.0;
            }
            if sync_on {
                let t = a1 * w;
                a2 = a2 - t;
                a1 = a1 - t;
            }
            v.pa1 = a1;
            v.pa2 = a2;
            v.pb1 = b1;
            v.pb2 = b2;
            let b = b1 - b2 * shb;
            let mut a = a1 - a2 * sha;
            let xb = v.lv_b * b;
            if ring {
                a = b * a;
            }
            let mut x = v.lv_a * a;
            x = x + xb;
            x = x + nz;
            x = x - 0.419999987;
            x = x - v.y[3] * v.res;
            if x < 0.0 {
                x = x / (((x * x) * 3.0) + 1.0);
            }
            let kk = v.k;
            let gg = v.g;
            let y0 = ((x + v.xin[0]) * gg) - kk * v.y[0];
            v.xin[0] = x;
            v.y[0] = y0;
            let y1 = ((y0 + v.xin[1]) * gg) - kk * v.y[1];
            v.xin[1] = y0;
            v.y[1] = y1;
            let y2 = ((y1 + v.xin[2]) * gg) - kk * v.y[2];
            v.xin[2] = y1;
            v.y[2] = y2;
            let y3 = ((y2 + v.xin[3]) * gg) - kk * v.y[3];
            v.xin[3] = y2;
            v.y[3] = y3;
            let mut o = ((y2 * v.ma0) + (y3 * v.m9c)) + (x * v.ma4);
            let dcn = ((o - v.dc) * 9.99999975e-05) + v.dc;
            o = o - dcn;
            v.dc = fl(dcn);
            v.g130 = v.g130 + v.d134;
            v.g138 = v.g138 + v.d13c;
            v.nlv = nl + v.dnlv;
            v.lv_a = v.lv_a + v.dlv_a;
            v.lv_b = v.lv_b + v.dlv_b;
            v.g140 = ((v.g130 - v.g140) * ac) + v.g140;
            v.g144 = ((v.g138 - v.g144) * ac) + v.g144;
            let l = o * v.g140;
            let rr = o * v.g144;
            if first {
                self.buf_l[i] = l;
                self.buf_r[i] = rr;
            } else {
                self.buf_l[i] = l + self.buf_l[i];
                self.buf_r[i] = rr + self.buf_r[i];
            }
        }
        self.rng1 = r;
    }

    fn render4(&mut self, group: [usize; 4], n8: i32, first: bool) {
        let ac = self.ampc;
        let sha = self.shape_a;
        let shb = self.shape_b;
        let sync_on = self.sync_on;
        let ring = self.ring;
        let mut r = self.rng1;
        for i in 0..n8 as usize {
            let mut nzs = [0.0f32; 4];
            let mut ls = [0.0f32; 4];
            let mut rs = [0.0f32; 4];
            for z in &mut nzs {
                r = lcg(r);
                *z = (r as f64 * 2.3283064370807974e-10) as f32 - 0.125;
            }
            for j in 0..4 {
                let v = &mut self.voices[group[j]];
                let mut a1 = v.pa1 - v.inc_a;
                let mut a2 = v.pa2 - v.inc_a;
                let mut b1 = v.pb1 - v.inc_b;
                let mut b2 = v.pb2 - v.inc_b;
                let nz = nzs[j] * v.nlv;
                if a1 <= 0.0 {
                    a1 = a1 + 1.0;
                }
                if a2 <= 0.0 {
                    a2 = a2 + 1.0;
                }
                let mut w = 0.0f32;
                if b2 <= 0.0 {
                    b2 = b2 + 1.0;
                }
                if b1 <= 0.0 {
                    b1 = b1 + 1.0;
                    w = 1.0;
                }
                if sync_on {
                    let t = w * a1;
                    a2 = a2 - t;
                    a1 = a1 - t;
                }
                v.pa1 = a1;
                v.pa2 = a2;
                v.pb1 = b1;
                v.pb2 = b2;
                let a = a1 - sha * a2;
                let b = b1 - shb * b2;
                let mut x;
                if ring {
                    x = ((b * v.lv_a) * a) + (b * v.lv_b);
                } else {
                    x = (b * v.lv_b) + (a * v.lv_a);
                }
                x = nz + x;
                x = x - 0.419999987;
                x = x - v.res * v.y[3];
                v.nlv = v.nlv + v.dnlv;
                v.lv_a = v.lv_a + v.dlv_a;
                v.lv_b = v.lv_b + v.dlv_b;
                let m = if x <= 0.0 { 1.0f32 } else { 0.0 };
                x = x / ((((m * 3.0) * x) * x) + 1.0);
                let kk = v.k;
                let gg = v.g;
                let y0 = ((x + v.xin[0]) * gg) - kk * v.y[0];
                v.xin[0] = x;
                v.y[0] = y0;
                let y1 = ((y0 + v.xin[1]) * gg) - kk * v.y[1];
                v.xin[1] = y0;
                v.y[1] = y1;
                let y2 = ((y1 + v.xin[2]) * gg) - kk * v.y[2];
                v.xin[2] = y1;
                v.y[2] = y2;
                let y3 = ((y2 + v.xin[3]) * gg) - kk * v.y[3];
                v.xin[3] = y2;
                v.y[3] = y3;
                let mut o = ((v.ma4 * x) + (v.ma0 * y2)) + (v.m9c * y3);
                v.dc = v.dc + (o - v.dc) * 9.99999975e-05;
                o = o - v.dc;
                v.g130 = v.g130 + v.d134;
                v.g138 = v.g138 + v.d13c;
                rs[j] = o * v.g144;
                ls[j] = o * v.g140;
                v.g140 = v.g140 + (v.g130 - v.g140) * ac;
                v.g144 = v.g144 + (v.g138 - v.g144) * ac;
            }
            let l = ((ls[1] + ls[0]) + ls[2]) + ls[3];
            let rr = ((rs[1] + rs[0]) + rs[2]) + rs[3];
            if first {
                self.buf_l[i] = l;
                self.buf_r[i] = rr;
            } else {
                self.buf_l[i] = l + self.buf_l[i];
                self.buf_r[i] = rr + self.buf_r[i];
            }
        }
        self.rng1 = r;
        // the SSE code writes the oscillator level lanes back in reverse voice order (§2.6)
        let la = [self.voices[group[0]].lv_a, self.voices[group[1]].lv_a, self.voices[group[2]].lv_a, self.voices[group[3]].lv_a];
        let lb = [self.voices[group[0]].lv_b, self.voices[group[1]].lv_b, self.voices[group[2]].lv_b, self.voices[group[3]].lv_b];
        for j in 0..4 {
            self.voices[group[j]].lv_a = la[3 - j];
            self.voices[group[j]].lv_b = lb[3 - j];
        }
    }

    fn decimate(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let g = self.dec[0];
        let a1 = self.dec[1];
        let a2 = self.dec[2];
        dec_channel(g, a1, a2, &mut self.dst_l, &self.buf_l, out_l, n);
        dec_channel(g, a1, a2, &mut self.dst_r, &self.buf_r, out_r, n);
    }

    pub fn any_active(&self) -> bool {
        self.voices[..VOICE_COUNT].iter().any(|v| v.note >= 0)
    }
}

fn dec_channel(g: f32, a1: f32, a2: f32, st: &mut [f32; 4], buf: &[f32], out: &mut [f32], n: usize) {
    let mut xo = st[0];
    let mut xm = st[1];
    let mut yo = st[2];
    let mut yn = st[3];
    for i in 0..n {
        for j in 0..8 {
            let x = buf[i * 8 + j];
            let yv = ((((x + xo) + (xm + xm)) * g) - yn * a1) - yo * a2;
            xo = xm;
            xm = x;
            yo = yn;
            yn = yv;
        }
        out[i] = yn;
        xo = fl(xo);
        xm = fl(xm);
        yo = fl(yo);
        yn = fl(yn);
    }
    st[0] = xo;
    st[1] = xm;
    st[2] = yo;
    st[3] = yn;
}

fn reset_voice_fields(v: &mut Voice) {
    v.xin = [0.0; 4];
    v.y = [0.0; 4];
    v.g = 0.0;
    v.k = 0.0;
    v.res = 0.0;
    v.m9c = 0.0;
    v.ma0 = 0.0;
    v.ma4 = 0.0;
    v.nlv = 0.0;
    v.inc_a = 0.0;
    v.lv_a = 0.0;
    v.inc_b = 0.0;
    v.lv_b = 0.0;
    kill_voice_in(v);
}

fn kill_voice_in(v: &mut Voice) {
    v.g130 = 0.0;
    v.d134 = 0.0;
    v.g138 = 0.0;
    v.d13c = 0.0;
    v.g140 = 0.0;
    v.g144 = 0.0;
    v.dlv_a = 0.0;
    v.dlv_b = 0.0;
    v.dnlv = 0.0;
    v.amp.done = true;
    v.eg.done = true;
    v.note = -1;
}
