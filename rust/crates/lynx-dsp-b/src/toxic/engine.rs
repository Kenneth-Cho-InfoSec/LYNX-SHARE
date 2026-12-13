//! Toxic Biohazard's engine: the oscillator bank, the voice, the six operators, the ladder filter, the sequencer and
//! arpeggiator. Port of `class Engine` / `struct Voice` / `struct Osc` in `src/core/Toxic.cpp`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::fx::ToxicFxRack;
use super::{
    acb, build_table, defaults, fm_cell, ladder_table, lfo_amount_a, lfo_amount_b, saturate, shift_law, tlaw, BuiltinSpectra,
    Op, Patch, SeqEvent, WaveTable, BLOCK_LEN, MAX_LANES, PARAM_COUNT, VOICE_COUNT,
};
use crate::host_slide::{fmax, fmax64, fmin64};
use crate::il_fx_kit::i32_;
use crate::il_fx_kit::powf_crt as powf32;


// ---------------------------------------------------------------------------------------------------- oscillator bank
#[derive(Clone, Copy)]
pub struct Route {
    pub dst: usize,
    pub src: usize,
    pub amount: f32,
}

pub struct Osc {
    pub k: f32,
    pub t: f32,
    pub dt: f32,
    pub ph: [u32; MAX_LANES],
    pub inc: [i32; MAX_LANES],
    pub dinc: [i32; MAX_LANES],
    pub etgt: [f32; MAX_LANES],
    pub e: [f32; MAX_LANES],
    pub ecoef: [f32; MAX_LANES],
    pub l0: [f32; MAX_LANES],
    pub l1: [f32; MAX_LANES],
    pub l2: [f32; MAX_LANES],
    pub l3: [f32; MAX_LANES],
    pub glt: [f32; MAX_LANES],
    pub gl: [f32; MAX_LANES],
    pub grt: [f32; MAX_LANES],
    pub gr: [f32; MAX_LANES],
    pub m: [f32; MAX_LANES],
    pub out: [f32; MAX_LANES],
    pub tab: [Option<(usize, usize)>; MAX_LANES],
    pub routes: Vec<Route>,
}

impl Default for Osc {
    fn default() -> Self {
        Self {
            k: 1.0,
            t: 0.0,
            dt: 0.0,
            ph: [0; MAX_LANES],
            inc: [0; MAX_LANES],
            dinc: [0; MAX_LANES],
            etgt: [0.0; MAX_LANES],
            e: [0.0; MAX_LANES],
            ecoef: [0.0; MAX_LANES],
            l0: [0.0; MAX_LANES],
            l1: [0.0; MAX_LANES],
            l2: [0.0; MAX_LANES],
            l3: [0.0; MAX_LANES],
            glt: [0.0; MAX_LANES],
            gl: [0.0; MAX_LANES],
            grt: [0.0; MAX_LANES],
            gr: [0.0; MAX_LANES],
            m: [20.0; MAX_LANES],
            out: [0.0; MAX_LANES],
            tab: [None; MAX_LANES],
            routes: Vec::with_capacity(6 * 6 * 8),
        }
    }
}

impl Osc {
    pub fn init_lane(&mut self, i: usize, init: f32, phase: f32, random: bool, rng: &mut u32) {
        let init = if init <= 1e-7 { 1e-7 } else { init };
        *rng = rng.wrapping_mul(0xbb38435).wrapping_add(0x3619636b);
        self.ph[i] = if random { *rng } else { (phase as f64 * 4294967295.0) as i64 as u32 };
        self.inc[i] = 0;
        self.dinc[i] = 0;
        self.etgt[i] = init;
        self.e[i] = init;
        self.ecoef[i] = 0.0;
        self.l0[i] = 0.0;
        self.l1[i] = 0.0;
        self.l2[i] = 0.0;
        self.l3[i] = 0.0;
        self.glt[i] = 0.0;
        self.gl[i] = 0.0;
        self.grt[i] = 0.0;
        self.gr[i] = 0.0;
        self.m[i] = 20.0;
        self.out[i] = 0.0;
    }

    pub fn set_lane(
        &mut self,
        i: usize,
        gl: f32,
        gr: f32,
        tg: f32,
        coef: f32,
        h1: f32,
        c1: f32,
        c2: f32,
        c3: f32,
        freq: f64,
        table: Option<(usize, usize)>,
        fs: f32,
        blk: i32,
    ) {
        let e7 = 1e-7f32;
        let gl = if gl > e7 { gl } else { e7 };
        let tg = if tg > e7 { tg } else { e7 };
        let gr = if gr > e7 { gr } else { e7 };
        self.etgt[i] = tg;
        self.ecoef[i] = coef;
        self.l0[i] = h1;
        self.l1[i] = c1;
        self.l2[i] = c2;
        self.l3[i] = c3;
        self.glt[i] = gl;
        if self.gl[i] < e7 {
            self.gl[i] = gl;
        }
        self.grt[i] = gr;
        if self.gr[i] < e7 {
            self.gr[i] = gr;
        }
        let mut fq = if freq > 0.0 { freq } else { 0.0 };
        let lim = fs as f64 * 0.49;
        if fq > lim {
            fq = lim;
        }
        self.tab[i] = table;
        let target = -i32_((fq / fs as f64) * -4294967295.0);
        let dd = target as i64 - self.inc[i] as i64;
        self.dinc[i] = (dd / blk as i64) as i32;
    }

    pub fn render(&mut self, n: usize, lanes: usize, out_l: &mut [f32], out_r: &mut [f32], tables: &[Arc<WaveTable>; 8]) {
        let g = (lanes as i32 + 3) / 4 * 4;
        let g = g as usize;
        let kk = self.k * 0.001;
        let mut y = [0.0f32; MAX_LANES];
        let mut gl = [0.0f32; MAX_LANES];
        let mut gr = [0.0f32; MAX_LANES];
        for s in 0..n {
            let tt = self.t;
            for i in 0..g {
                let rd = (i32_((16777215.0_f32 * self.m[i]) as f64) as u32)
                    .wrapping_mul(256)
                    .wrapping_add(self.ph[i]);
                self.ph[i] = self.ph[i].wrapping_add(self.inc[i] as u32);
                self.inc[i] = (self.inc[i] as u32).wrapping_add(self.dinc[i] as u32) as i32;
                let seg = (rd >> 24) as usize;
                let fr = ((rd & 0xffffff) as i32) as f32 * 5.96046448e-08;
                let eo = self.e[i];
                let mut en = (self.etgt[i] - eo) * self.ecoef[i] + eo;
                if en > 1.0 {
                    en = 1.0;
                }
                self.e[i] = en;
                let mut w = 0.0f32;
                if let Some((ti, lvl)) = self.tab[i] {
                    let c = &tables[ti].level(lvl)[4 * seg..];
                    w = ((c[3] * fr + c[2]) * fr + c[1]) * fr + c[0];
                }
                let lev = ((tt * self.l3[i] + self.l2[i]) * tt + self.l1[i]) * tt + self.l0[i];
                y[i] = (w * eo) * lev;
                self.out[i] = y[i];
                gl[i] = self.gl[i];
                gr[i] = self.gr[i];
                self.gl[i] = (self.glt[i] - gl[i]) * kk + gl[i];
                self.gr[i] = (self.grt[i] - gr[i]) * kk + gr[i];
            }
            let mut acc_l = 0.0f32;
            let mut acc_r = 0.0f32;
            let mut q = 0;
            while q < g {
                let sl = ((gl[q + 1] * y[q + 1] + gl[q] * y[q]) + gl[q + 2] * y[q + 2]) + gl[q + 3] * y[q + 3];
                let sr = ((y[q + 1] * gr[q + 1] + y[q] * gr[q]) + y[q + 2] * gr[q + 2]) + y[q + 3] * gr[q + 3];
                if q == 0 {
                    acc_l = sl;
                    acc_r = sr;
                } else {
                    acc_l = sl + acc_l;
                    acc_r = sr + acc_r;
                }
                q += 4;
            }
            out_l[s] = acc_l;
            out_r[s] = acc_r;
            for i in 0..g {
                self.m[i] = 20.0;
            }
            self.t = tt + self.dt;
            for r in &self.routes {
                self.m[r.dst] = self.out[r.src] * r.amount + self.m[r.dst];
            }
        }
    }
}

// --------------------------------------------------------------------------------------------------------- voice
pub struct Voice {
    pub note: i32,
    pub rdet: f32,
    pub fs: f32,
    pub vel: f32,
    pub glrate: f32,
    pub glp: f32,
    pub released: bool,
    pub counter: u32,
    pub osc: Osc,
    pub buf_l: [f32; BLOCK_LEN],
    pub buf_r: [f32; BLOCK_LEN],
    pub c0: f32,
    pub c1: f32,
    pub c2: f32,
    pub beta: f32,
    pub ct: [f32; 4],
    pub amp: f32,
    pub ampt: f32,
    pub ampk: f32,
    pub fe: f32,
    pub fet: f32,
    pub fek: f32,
    pub ea: f32,
    pub res: f32,
    pub st: [f32; 16],
    pub u: f64,
    pub uinc: f64,
    pub el: f64,
    pub rc: f64,
    pub hist: [[f32; 6]; 4],
    pub vels: f32,
    pub start: bool,
    pub blk: i32,
    pub fade: i32,
    pub nl: i32,
    pub nuni: i32,
    pub lfo: [f64; 2],
    pub lfov: [f64; 2],
    pub aa: f32,
    pub ad: f32,
    pub as_: f32,
    pub ar: f32,
    pub fa: f32,
    pub fd: f32,
    pub fs_: f32,
    pub fr: f32,
    pub oen: [bool; 6],
    pub oinit: [f32; 6],
    pub oa: [f32; 6],
    pub od: [f32; 6],
    pub os: [f32; 6],
    pub or: [f32; 6],
    pub ovs: [f32; 6],
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            note: -1,
            rdet: 0.0,
            fs: 44100.0,
            vel: 0.0,
            glrate: 0.0,
            glp: 48.0,
            released: false,
            counter: 0,
            osc: Osc::default(),
            buf_l: [0.0; BLOCK_LEN],
            buf_r: [0.0; BLOCK_LEN],
            c0: -20.0,
            c1: -20.0,
            c2: -20.0,
            beta: -20.0,
            ct: [0.0, 0.0, 0.0, 1.0],
            amp: 0.0,
            ampt: 0.0,
            ampk: 0.0,
            fe: 0.0,
            fet: 0.0,
            fek: 0.0,
            ea: 0.0,
            res: 0.0,
            st: [0.0; 16],
            u: -1.0,
            uinc: 0.0,
            el: 0.0,
            rc: 0.0,
            hist: [[0.0; 6]; 4],
            vels: -20.0,
            start: true,
            blk: BLOCK_LEN as i32,
            fade: 0,
            nl: 0,
            nuni: 1,
            lfo: [0.0; 2],
            lfov: [0.0; 2],
            aa: 0.0,
            ad: 0.0,
            as_: 0.0,
            ar: 0.0,
            fa: 0.0,
            fd: 0.0,
            fs_: 0.0,
            fr: 0.0,
            oen: [false; 6],
            oinit: [0.0; 6],
            oa: [0.0; 6],
            od: [0.0; 6],
            os: [0.0; 6],
            or: [0.0; 6],
            ovs: [0.0; 6],
        }
    }
}

impl Voice {
    // FUN_18003a730
    pub fn reset(&mut self) {
        self.note = -1;
        self.c0 = -20.0;
        self.c1 = -20.0;
        self.c2 = -20.0;
        self.beta = -20.0;
        self.ct = [0.0, 0.0, 0.0, 1.0];
        self.amp = 0.0;
        self.ampt = 0.0;
        self.ampk = 0.0;
        self.fe = 0.0;
        self.fet = 0.0;
        self.fek = 0.0;
        self.ea = 0.0;
        self.st = [0.0; 16];
        self.uinc = 0.0;
        self.u = -1.0;
        self.hist = [[0.0; 6]; 4];
        self.el = 0.0;
        self.rc = 0.0;
        self.vels = -20.0;
        self.start = true;
        self.blk = BLOCK_LEN as i32;
        self.fade = 0;
        self.lfo = [0.0; 2];
        self.lfov = [0.0; 2];
        self.res = 0.0;
        self.nl = 0;
    }
    // FUN_180026980
    pub fn glide(&mut self, n: i32) {
        let f2 = self.note as f32;
        let mut f1 = self.glp;
        if f1 < f2 {
            f1 = n as f32 * self.glrate + f1;
            self.glp = f1;
            if f2 < f1 {
                self.glp = f2;
                return;
            }
        }
        if f1 <= f2 {
            return;
        }
        f1 = f1 - n as f32 * self.glrate;
        self.glp = f1;
        if f2 <= f1 {
            return;
        }
        self.glp = f2;
    }
    // FUN_1800394d0
    pub fn op_env(&self, i: usize, tgt: &mut f32, coef: &mut f32) {
        let fq = self.fs as f64;
        if self.fade != 0 {
            *tgt = self.oinit[i];
            *coef = (147.00000000000003 / fq) as f32;
            return;
        }
        if self.rc <= -1.0 {
            if self.el < self.oa[i] as f64 {
                *tgt = 5.0;
                *coef = (8.82 / (self.oa[i] as f64 * 39.441975 * fq)) as f32;
            } else {
                *tgt = self.os[i];
                *coef = (8.82 / ((self.od[i] * self.fs) as f64)) as f32;
            }
            return;
        }
        *tgt = self.oinit[i];
        *coef = (8.82 / ((self.or[i] * self.fs) as f64)) as f32;
    }
    // FUN_180038ef6
    pub fn ladder(&mut self, x: f32, o: usize, k: f32, p: f32, r: f32, one_b: f32, b: f32) -> f32 {
        let v = x - self.st[o + 7] * (self.res * r);
        let u = saturate(v);
        let p0 = self.st[o];
        self.st[o] = u;
        let s1 = (u + p0) * p - k * self.st[o + 4];
        self.st[o + 4] = s1;
        let p1 = self.st[o + 1];
        self.st[o + 1] = s1;
        let s2 = (s1 + p1) * p - k * self.st[o + 5];
        self.st[o + 5] = s2;
        let p2 = self.st[o + 2];
        self.st[o + 2] = s2;
        let s3 = (s2 + p2) * p - k * self.st[o + 6];
        self.st[o + 6] = s3;
        let p3 = self.st[o + 3];
        self.st[o + 3] = s3;
        let s4 = (s3 + p3) * p - self.st[o + 7] * k;
        self.st[o + 7] = s4;
        (((self.c0 * u + self.c1 * s3) + self.c2 * s4) * one_b) + b * x
    }
}

// --------------------------------------------------------------------------------------------------------- engine
#[derive(Clone)]
pub struct Pattern {
    pub step: [i32; 64],
    pub dual: bool,
    pub ping_pong: bool,
    pub random: bool,
    pub swing: bool,
    pub steps: i32,
}

impl Default for Pattern {
    fn default() -> Self {
        Self { step: [0; 64], dual: false, ping_pong: false, random: false, swing: false, steps: 16 }
    }
}

#[derive(Clone, Copy, Default)]
pub struct ArpStep {
    pub note: [i32; 8],
    pub vel: [f32; 8],
}

#[derive(Clone)]
pub struct Arp {
    pub stopped: bool,
    pub toggle: bool,
    pub due: bool,
    pub up: bool,
    pub num_steps: i32,
    pub mode: i32,
    pub pos: i32,
    pub gain: f32,
    pub rate: f64,
    pub swing: f64,
    pub phase: f64,
    pub lane: [i8; 8],
    pub steps: [ArpStep; 64],
}

impl Default for Arp {
    fn default() -> Self {
        Self {
            stopped: true,
            toggle: false,
            due: true,
            up: true,
            num_steps: 0,
            mode: 0,
            pos: -2,
            gain: 1.0,
            rate: 1.0,
            swing: 0.0,
            phase: 0.0,
            lane: [-1; 8],
            steps: [ArpStep::default(); 64],
        }
    }
}

pub struct Engine {
    pub fs: f64,
    pub tempo: f64,
    pub raw: [f32; PARAM_COUNT],
    pub ops: [Op; 6],
    pub tables: [Arc<WaveTable>; 8],
    pub builtins: Arc<BuiltinSpectra>,
    pub patch: Patch,
    pub lr: [[f32; 2]; 128],
    pub ptab: [f32; 128],
    pub ccvel: f32,
    pub rng: u32,
    pub gain: f32,
    pub transpose: f32,
    pub uni_dtn: f32,
    pub uni_pan: f32,
    pub glide_t: f32,
    pub velcurve: f32,
    pub pbrange: f32,
    pub amp_a: f64,
    pub amp_d: f64,
    pub amp_s: f64,
    pub amp_r: f64,
    pub fa: f64,
    pub fd: f64,
    pub fs_: f64,
    pub fr: f64,
    pub egf2p: f64,
    pub l2p: f64,
    pub lfohz: [f64; 2],
    pub lfosync: [i32; 2],
    pub lfofree: [bool; 2],
    pub tg: [f64; 6],
    pub sm: [f32; 6],
    pub fmode: i32,
    pub poly: i32,
    pub unison: i32,
    pub glmode: i32,
    pub npoly_event: i32,
    pub cctype: [i32; 8],
    pub cctgt: [i32; 8],
    pub ccamt: [f32; 8],
    pub host_vel: [f32; 128],
    pub cc: [f32; 128],
    pub aftertouch: f32,
    pub bend_source: f32,
    pub cc_link: [u8; 294],
    pub seq_on: bool,
    pub pat: Pattern,
    pub arp: Arp,
    pub seq_rng: u32,
    pub trace: Option<Rc<RefCell<Vec<SeqEvent>>>>,
    pub clock: i64,
    pub lfoph: [f64; 2],
    pub lforate: [f64; 2],
    pub voices: Vec<Voice>,
    pub lastnote: i32,
    pub counter: u32,
    pub vtab: [i32; 128],
    pub gl: f32,
    pub gr: f32,
    pub fx: ToxicFxRack,
    pub effects: bool,
}

pub const K_CUT: usize = 0;
pub const K_RES: usize = 1;
pub const K_KT: usize = 2;
pub const K_VT: usize = 3;
pub const K_EGA: usize = 4;
pub const K_L1A: usize = 5;
pub const K_COUNT: usize = 6;

const MULT: [f64; 10] = [
    0.0,
    0.066666666666666666,
    0.033333333333333333,
    0.022222222222222223,
    0.016666666666666666,
    0.0083333333333333332,
    0.0055555555555555558,
    0.0041666666666666666,
    0.0020833333333333333,
    0.0010416666666666667,
];

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            fs: 44100.0,
            tempo: 125.0,
            raw: [0.0; PARAM_COUNT],
            ops: std::array::from_fn(|_| Op::default()),
            tables: std::array::from_fn(|_| Arc::new(WaveTable { c: vec![0.0; 128 * 1024] })),
            builtins: super::builtin_spectra(""),
            patch: Patch::default(),
            lr: [[0.0; 2]; 128],
            ptab: [0.0; 128],
            ccvel: 0.0,
            rng: 22222,
            gain: 1.0,
            transpose: 0.0,
            uni_dtn: 0.0,
            uni_pan: 0.0,
            glide_t: 0.0,
            velcurve: 1.0,
            pbrange: 2.0,
            amp_a: 0.0,
            amp_d: 0.0,
            amp_s: 0.0,
            amp_r: 0.0,
            fa: 0.0,
            fd: 0.0,
            fs_: 0.0,
            fr: 0.0,
            egf2p: 0.0,
            l2p: 0.0,
            lfohz: [0.01, 0.01],
            lfosync: [0, 0],
            lfofree: [false, false],
            tg: [0.0; 6],
            sm: [0.0; 6],
            fmode: 0,
            poly: 32,
            unison: 1,
            glmode: 0,
            npoly_event: 0,
            cctype: [0; 8],
            cctgt: [-1; 8],
            ccamt: [0.0; 8],
            host_vel: [0.0; 128],
            cc: [0.0; 128],
            aftertouch: 0.0,
            bend_source: 0.0,
            cc_link: [0xff; 294],
            seq_on: false,
            pat: Pattern::default(),
            arp: Arp::default(),
            seq_rng: 2222,
            trace: None,
            clock: 0,
            lfoph: [0.0; 2],
            lforate: [0.0; 2],
            voices: (0..VOICE_COUNT).map(|_| Voice::default()).collect(),
            lastnote: -1,
            counter: 0,
            vtab: [0; 128],
            gl: 0.0,
            gr: 0.0,
            fx: ToxicFxRack::new(),
            effects: true,
        };
        e.cc[7] = 1.0;
        e.cc[10] = 0.5;
        e
    }

    // FUN_180030110
    fn lfo_read(&self, j: usize, phase: f64) -> f32 {
        let tb = self.tables[6 + j].level(0);
        let x = phase as f32 * 255.0;
        let i = i32_(x as f64).clamp(0, 255) as usize;
        let fr = x - i as f32;
        let c = &tb[4 * i..];
        (((fr * c[3] + c[2]) * fr) + c[1]) * fr + c[0]
    }
    fn cc_source(&self, t: i32) -> f32 {
        if t == 1 {
            return self.ccvel;
        }
        if t == 2 {
            return self.lfo_read(0, self.lfoph[0] as f32 as f64);
        }
        if t == 3 {
            return self.lfo_read(1, self.lfoph[1] as f32 as f64);
        }
        if t == 4 {
            return self.aftertouch;
        }
        if t == 5 {
            return self.bend_source;
        }
        if (7..135).contains(&t) {
            return self.cc[(t - 7) as usize];
        }
        0.0
    }
    // FUN_1800413f0
    pub fn modded(&self, idx: i32, mut x: f32) -> f32 {
        if idx < 0 || idx >= 294 {
            return x;
        }
        for k in 0..8 {
            if self.cctype[k] != 0 && self.cctgt[k] == idx {
                x = self.cc_source(self.cctype[k]) * self.ccamt[k] + x;
            }
        }
        if x <= 0.0 {
            x = 0.0;
        }
        if 1.0 <= x {
            x = 1.0;
        }
        x
    }
    fn set_wave(&mut self, k: usize, w: i32) {
        if w == 0 {
            self.tables[k] = build_table(&self.patch.drawn[k]);
        } else if (1..=32).contains(&w) {
            self.tables[k] = build_table(&self.builtins.waves[w as usize]);
        }
    }
    fn set_op(&mut self, idx: i32, x: f32) {
        let r = (idx - 25) % 6;
        let base = idx - r;
        let ri = r as usize;
        match base {
            25 => {
                self.ops[ri].enable = x > 0.5;
                return;
            }
            31 => {
                self.ops[ri].coarse = acb(x, -99, 99) as f32;
                return;
            }
            37 => {
                self.ops[ri].fine = (acb(x, -99, 99) as f64 * 0.01) as f32;
                return;
            }
            43 => {
                self.ops[ri].shift = shift_law(x);
                return;
            }
            49 => {
                self.ops[ri].free = x != 0.0;
                return;
            }
            55 => {
                self.ops[ri].phase = x;
                return;
            }
            61 => {
                self.ops[ri].vs = x;
                return;
            }
            67 => {
                self.ops[ri].init = x * x;
                return;
            }
            73 => {
                self.ops[ri].a = tlaw(x) as f32;
                return;
            }
            79 => {
                self.ops[ri].d = tlaw(x) as f32;
                return;
            }
            85 => {
                self.ops[ri].s = x * x;
                return;
            }
            91 => {
                self.ops[ri].r = tlaw(x) as f32;
                return;
            }
            97 => {
                self.ops[ri].pan = x;
                return;
            }
            103 => {
                self.ops[ri].mix = x * x;
                return;
            }
            _ => {}
        }
        if (109..145).contains(&idx) {
            self.ops[ri].fm[((idx - 109) / 6) as usize] = fm_cell(x);
        } else if (145..151).contains(&idx) {
            self.ops[ri].l1 = if r == 0 || r == 4 { lfo_amount_a(x) } else { lfo_amount_b(x) };
        } else if (151..157).contains(&idx) {
            self.ops[ri].l2 = if r == 0 || r == 4 { lfo_amount_a(x) } else { lfo_amount_b(x) };
        }
    }
    // FUN_18003dcc0
    pub fn set_param(&mut self, idx: i32, xin: f32) {
        let x = self.modded(idx, xin);
        match idx {
            0 => {
                self.gain = powf32(10.0, x * 3.0 - 1.5);
                return;
            }
            2 => {
                self.transpose = acb(x, -24, 24) as f32;
                return;
            }
            3 => {
                self.amp_a = tlaw(x);
                return;
            }
            4 => {
                self.amp_d = tlaw(x);
                return;
            }
            5 => {
                self.amp_s = (x * x) as f64;
                return;
            }
            6 => {
                self.amp_r = tlaw(x) * 0.34999999999999998 + 0.02;
                return;
            }
            7 => {
                self.velcurve = fmax((x + x) + 1.0, 0.0);
                return;
            }
            8 => {
                self.uni_dtn = x;
                return;
            }
            9 => {
                self.uni_pan = x.clamp(0.0, 1.0);
                return;
            }
            10 => {
                let v = (x * x) * x;
                self.glide_t = if v as f64 >= 0.0001 { v } else { 9.99999975e-05 };
                return;
            }
            11 => {
                self.egf2p = acb(x, -24, 24) as f64 * 0.083333333333333329;
                return;
            }
            12 => {
                self.l2p = (x * x) as f64 * 0.083333333333333329;
                return;
            }
            13 | 14 => {
                self.lfohz[(idx - 13) as usize] = ((x * x) * x) as f64 * 20.0 + 0.01;
                return;
            }
            15 => {
                self.tg[K_CUT] = x as f64;
                return;
            }
            16 => {
                self.tg[K_RES] = x as f64;
                return;
            }
            17 => {
                self.tg[K_KT] = x as f64;
                return;
            }
            18 => {
                self.tg[K_VT] = x as f64;
                return;
            }
            19 => {
                self.fa = tlaw(x);
                return;
            }
            20 => {
                self.fd = tlaw(x);
                return;
            }
            21 => {
                self.fs_ = (x * x) as f64;
                return;
            }
            22 => {
                self.fr = tlaw(x);
                return;
            }
            23 => {
                let v = (x + x) - 1.0;
                let w = v * v;
                self.tg[K_EGA] = if v < 0.0 { -w } else { w } as f64;
                return;
            }
            24 => {
                let v = x * ((x as f64).sqrt() as f32);
                let w = v * v;
                self.tg[K_L1A] = if v < 0.0 { -w } else { w } as f64;
                return;
            }
            295 => {
                self.pbrange = acb(x, 0, 12) as f32;
                return;
            }
            296 => {
                self.lfosync[0] = i32_(x as f64);
                return;
            }
            297 => {
                self.lfofree[0] = x != 0.0;
                return;
            }
            298 => {
                self.lfosync[1] = i32_(x as f64);
                return;
            }
            299 => {
                self.lfofree[1] = x != 0.0;
                return;
            }
            300 => {
                self.fmode = i32_(x as f64).min(3);
                return;
            }
            301 => {
                self.poly = i32_(x as f64);
                return;
            }
            302 => {
                self.unison = (i32_(x as f64) + 1).clamp(1, 8);
                return;
            }
            303 => {
                self.glmode = i32_(x as f64) & 0xff;
                return;
            }
            _ => {}
        }
        if (25..157).contains(&idx) {
            self.set_op(idx, x);
        } else if (157..227).contains(&idx) {
            self.seq_param(idx, x);
        } else if (306..=313).contains(&idx) {
            self.set_wave((idx - 306) as usize, i32_(x as f64));
        } else if (316..=323).contains(&idx) {
            self.cctype[(idx - 316) as usize] = i32_(x as f64);
        } else if (324..=331).contains(&idx) {
            self.cctgt[(idx - 324) as usize] = i32_(x as f64) - 1;
        } else if (332..=339).contains(&idx) {
            self.ccamt[(idx - 332) as usize] = (acb(x, -99, 100) as f64 * 0.01) as f32;
        } else if idx == 1 || (227..294).contains(&idx) || idx == 304 || idx == 305 || idx == 314 || idx == 315 {
            self.fx_param(idx, x);
        }
    }
    fn fx_param(&mut self, idx: i32, mut x: f32) {
        if !self.effects && (idx == 1 || idx == 227 || idx == 236 || idx == 237) {
            x = 0.0;
        }
        self.fx.set_param(idx, x);
    }
    pub fn load(&mut self, p: &[f32; PARAM_COUNT]) {
        self.raw = *p;
        self.tg = [0.0; 6];
        self.lfohz = [0.01, 0.01];
        self.lfosync = [0; 2];
        self.lfofree = [false; 2];
        self.cctype = [0; 8];
        self.cctgt = [-1; 8];
        self.ccamt = [0.0; 8];
        self.pbrange = 2.0;
        self.fmode = 0;
        self.poly = 32;
        self.unison = 1;
        self.glmode = 0;
        let sine = build_table(&self.builtins.waves[1]);
        self.tables = std::array::from_fn(|_| sine.clone());
        for i in 316..340 {
            let v = p[i];
            self.set_param(i as i32, v);
        }
        for i in 0..316 {
            let v = p[i];
            self.set_param(i as i32, v);
        }
    }
    fn reapply_cc(&mut self) {
        for k in 0..8 {
            if self.cctype[k] != 0 && self.cctgt[k] >= 0 {
                let t = self.cctgt[k] as usize;
                let v = self.raw[t];
                self.set_param(t as i32, v);
            }
        }
    }
    fn out_gain(&self) -> f32 {
        (self.gain * 1.0) * 0.5
    }

    // FUN_180040ff0 + FUN_180024e80
    pub fn rate_set(&mut self, rate: f64) {
        {
            let sustain = self.cc[64];
            self.cc[64] = 0.0;
            for k in 0..128 {
                self.note_off(k);
            }
            self.cc[64] = sustain;
        }
        self.fs = rate;
        for k in 0..K_COUNT {
            self.sm[k] = self.tg[k] as f32;
        }
        for op in &mut self.ops {
            op.shift_s = op.shift;
        }
        self.lfoph = [0.0; 2];
        for v in &mut self.voices {
            v.fs = self.fs as f32;
            v.reset();
            v.glp = 48.0;
        }
        self.gl = self.out_gain();
        self.gr = self.gl;
        self.lastnote = -1;
        self.fx.set_sample_rate(self.fs);
        self.arp_reset();
        self.arp_stop();
    }

    // instance as FL creates it: constructor values, the rate, then the saved state (§1.2)
    pub fn init(&mut self, rate: f64, p: &Patch, spectra: Arc<BuiltinSpectra>, with_effects: bool) {
        self.builtins = spectra;
        self.patch = p.clone();
        self.effects = with_effects;
        self.fx = ToxicFxRack::new();
        self.rng = 22222;
        self.counter = 0;
        self.vtab = [0; 128];
        self.host_vel = [0.0; 128];
        self.cc = [0.0; 128];
        self.cc[7] = 1.0;
        self.cc[10] = 0.5;
        self.aftertouch = 0.0;
        self.bend_source = 0.0;
        self.cc_link = p.link;
        self.seq_on = false;
        self.pat = Pattern::default();
        self.arp = Arp::default();
        self.seq_rng = 2222;
        for v in &mut self.voices {
            v.counter = 0;
            v.released = false;
        }
        let d = defaults();
        self.load(&d);
        self.rate_set(rate);
        let pp = p.p.clone();
        self.load(&pp);
    }

    // FUN_18002f9f0
    pub fn mip_level(&self, k: usize, freq: f64, rate: f64) -> usize {
        let mut lvl = 0i32;
        if rate * 0.00390625 < freq {
            lvl = (128 - i32_((0.5 / freq) * rate)).clamp(0, 127);
        }
        let _ = k;
        lvl as usize
    }
    pub fn hz_pitch(p: f32) -> f32 {
        (2.0f64.powf(((p - 57.0) * 0.0833333358) as f64) * 220.0) as f32
    }
    // FUN_180024bd0 with the polyphony event
    pub fn max_voices(&self) -> i32 {
        let np = if self.npoly_event != 0 { self.npoly_event } else { 32 };
        let mut p = if self.poly >= 1 { self.poly } else { 1 };
        if p < 1 || p > 32 {
            p = 32;
        }
        p.min(np).min(VOICE_COUNT as i32)
    }
    fn seq_random(&mut self) -> f32 {
        self.seq_rng = self.seq_rng.wrapping_mul(0xbb38435).wrapping_add(0x3619636b);
        self.seq_rng as f32 * 2.32830644e-10
    }

    // vtable 0x1c8: FUN_1800250b0 / FUN_1800256a0 (velocity 0 = off)
    pub fn synth_note(&mut self, key: i32, vel: f32) {
        if let Some(tr) = &self.trace {
            tr.borrow_mut().push(SeqEvent { sample: self.clock, key, velocity: vel });
        }
        self.vtab[key as usize] = i32_((vel * 127.0) as f64);
        if vel == 0.0 {
            self.synth_off(key);
            return;
        }
        self.seq_random();
        let mut start = key as f32;
        if 0.0 <= self.lastnote as f32 as f64 {
            start = self.lastnote as f32;
        }
        let fs = self.fs;
        let glide_t = self.glide_t;
        if self.poly == 0 {
            let head_off = self.voices[0].note < 0 || self.voices[0].released;
            if (self.glmode == 1 || self.glmode == 3) && head_off {
                start = key as f32;
            }
            let old = self.voices[0].note;
            let was = self.voices[0].released;
            let glp = self.voices[0].glp;
            let rate = if self.glmode == 0 || self.glmode == 1 {
                (12.0 / (fs * glide_t as f64)) as f32
            } else {
                ((key as f32 - glp).abs() as f64 / (fs * glide_t as f64)) as f32
            };
            self.voices[0].counter = self.counter;
            self.counter = self.counter.wrapping_add(1);
            self.voices[0].note = key;
            self.voices[0].rdet = 0.0;
            self.voices[0].released = false;
            self.voices[0].glrate = rate;
            if old < 0 || was {
                let pw = powf32(vel, self.velcurve);
                self.voices[0].vel = pw;
                self.voices[0].glp = start;
                if (glide_t as f64) < 0.001 {
                    self.voices[0].glp = self.voices[0].note as f32;
                }
                self.voice_begin(0);
            }
            self.lastnote = key;
            return;
        }
        if self.glmode == 1 || self.glmode == 3 {
            start = key as f32;
            let mut best = 128;
            for nt in 0..128 {
                if self.vtab[nt] != 0 && nt as i32 != key && (key - nt as i32).abs() < best {
                    best = (key - nt as i32).abs();
                    start = nt as f32;
                }
            }
        }
        let lim = self.max_voices() as usize;
        let mut chosen: Option<usize> = None;
        let mut oldest = 0usize;
        let mut old_rel = 0usize;
        for i in 0..lim {
            let v = &self.voices[i];
            if v.note < 0 {
                chosen = Some(i);
                break;
            }
            if !v.released {
                if v.counter < self.voices[oldest].counter {
                    oldest = i;
                }
            } else if v.counter < self.voices[old_rel].counter {
                old_rel = i;
            }
        }
        let idx = chosen.unwrap_or(if self.voices[old_rel].released { old_rel } else { oldest });
        let rate = if self.glmode == 0 || self.glmode == 1 {
            (12.0 / (fs * glide_t as f64)) as f32
        } else {
            ((key as f32 - start).abs() as f64 / (fs * glide_t as f64)) as f32
        };
        self.voices[idx].counter = self.counter;
        self.counter = self.counter.wrapping_add(1);
        self.voices[idx].note = key;
        self.voices[idx].rdet = 0.0;
        self.voices[idx].vel = powf32(vel, self.velcurve);
        self.voices[idx].glp = start;
        self.voices[idx].released = false;
        if (glide_t as f64) < 0.001 {
            let k = self.voices[idx].note;
            self.voices[idx].glp = k as f32;
        }
        self.voices[idx].glrate = rate;
        self.voice_begin(idx);
        self.lastnote = key;
    }

    pub fn synth_off(&mut self, key: i32) {
        self.vtab[key as usize] = 0;
        if self.poly == 0 {
            let mut best = 128;
            let mut found = -1;
            for nt in 0..128 {
                if self.vtab[nt] != 0 && (key - nt as i32).abs() < best {
                    best = (key - nt as i32).abs();
                    found = nt as i32;
                }
            }
            for j in 0..VOICE_COUNT {
                if self.voices[j].note == key {
                    if found >= 0 {
                        self.voices[j].counter = self.counter;
                        self.counter = self.counter.wrapping_add(1);
                        self.voices[j].note = found;
                        self.voices[j].glrate = (12.0 / (self.fs * self.glide_t as f64)) as f32;
                        self.lastnote = found;
                    } else {
                        self.voices[j].released = true;
                        self.voice_release(j);
                    }
                }
            }
            return;
        }
        for j in 0..VOICE_COUNT {
            if self.voices[j].note == key {
                self.voices[j].released = true;
                self.voice_release(j);
            }
        }
    }

    // FUN_180007a20 (vtable 0x08)
    pub fn note_on(&mut self, key: i32, vel7: i32) {
        self.host_vel[key as usize] = vel7 as f32 * 0.00787401572;
        if vel7 != 0 {
            self.key_down(key);
        } else {
            self.key_up(key);
        }
    }
    // FUN_180007a60 (vtable 0x10)
    pub fn note_off(&mut self, key: i32) {
        self.host_vel[key as usize] = 0.0;
        self.key_up(key);
    }
    // FUN_180041140 = FUN_180025f80 + the pattern rebuild
    fn key_down(&mut self, key: i32) {
        let vel = self.host_vel[key as usize];
        self.vtab[key as usize] = i32_((vel * 127.0) as f64);
        if !self.seq_on {
            self.synth_note(key, vel);
        }
        self.rebuild();
    }
    // FUN_180041170 = FUN_180025fe0 + the pattern rebuild
    fn key_up(&mut self, key: i32) {
        if self.cc[64] == 0.0 {
            self.vtab[key as usize] = 0;
            if !self.seq_on {
                self.synth_note(key, 0.0);
            }
        }
        self.rebuild();
    }
    // FUN_180025f00, FUN_180025d20 CC123, FUN_180024e80
    fn release_all_keys(&mut self) {
        let sustain = self.cc[64];
        self.cc[64] = 0.0;
        for k in 0..128 {
            self.note_off(k);
        }
        self.cc[64] = sustain;
    }

    // FUN_180007aa0 -> FUN_1800411a0
    pub fn control_change(&mut self, number: i32, value7: i32) {
        if !(0..=127).contains(&number) || number == 7 || number == 10 || number == 32 {
            return;
        }
        self.cc[number as usize] = value7.clamp(0, 127) as f32 * 0.00787401572;
        self.cc_changed(number);
    }
    fn cc_changed(&mut self, number: i32) {
        self.cc_side_effects(number);
        if number != 7 && number != 10 && number != 32 {
            self.reapply_cc();
        }
    }
    // FUN_180025d20
    fn cc_side_effects(&mut self, number: i32) {
        if number == 64 {
            if self.cc[64] == 0.0 {
                for k in 0..128 {
                    if self.host_vel[k] == 0.0 && self.vtab[k] != 0 {
                        self.key_up(k as i32);
                    }
                }
            }
        } else if number == 121 {
            self.cc = [0.0; 128];
            self.cc[7] = 1.0;
            self.cc[10] = 0.5;
            for i in 0..127 {
                if i != 32 && i != 64 && i != 121 && i != 123 {
                    self.cc_changed(i);
                }
            }
        } else if number == 123 {
            self.release_all_keys();
        } else {
            for i in 0..294 {
                if self.cc_link[i] as i8 as i32 == number {
                    self.raw[i] = self.cc[number as usize];
                    let v = self.cc[number as usize];
                    self.set_param(i as i32, v);
                }
            }
        }
    }
    // FUN_180007b00
    pub fn channel_pressure(&mut self, value7: i32) {
        self.aftertouch = value7.clamp(0, 127) as f32 * 0.00787401572;
        self.reapply_cc();
    }

    // ------------------------------------------------------------------------------ the step sequencer
    // FUN_180040240
    fn seq_param(&mut self, idx: i32, x: f32) {
        if idx >= 163 {
            self.pat.step[(idx - 163) as usize] = acb(x, -26, 24).clamp(-26, 24);
            self.rebuild();
            return;
        }
        let on = 0.5 <= x;
        match idx {
            157 => {
                self.seq_play(on);
                return;
            }
            158 => self.pat.swing = on,
            159 => self.pat.ping_pong = on,
            160 => self.pat.random = on,
            161 => self.pat.dual = on,
            _ => self.pat.steps = acb(x, 1, 64),
        }
        self.rebuild();
    }
    // FUN_180025f00
    fn seq_play(&mut self, on: bool) {
        if self.seq_on == on {
            return;
        }
        self.release_all_keys();
        self.seq_on = on;
    }
    // FUN_18001bed0
    fn arp_release(&mut self) {
        for j in 0..8 {
            let l = self.arp.lane[j];
            if l >= 0 {
                self.synth_note(l as i32, 0.0);
                self.arp.lane[j] = -1;
            }
        }
    }
    // FUN_18001bde0
    pub fn arp_reset(&mut self) {
        self.arp.phase = 0.0;
        self.arp.toggle = false;
        self.arp.due = true;
        self.arp.pos = -2;
        self.arp.up = true;
        self.arp.lane = [-1; 8];
    }
    // FUN_18001c110
    pub fn arp_stop(&mut self) {
        if !self.arp.stopped {
            self.arp.stopped = true;
            self.arp_release();
            self.arp_reset();
        }
    }
    // FUN_18001c140
    fn arp_start(&mut self) {
        if self.arp.stopped {
            self.arp.stopped = false;
            self.arp_release();
            self.arp_reset();
        }
    }

    // FUN_18002ed20: the pattern built from the held keys
    fn rebuild(&mut self) {
        let mut low = 0usize;
        loop {
            if self.host_vel[low] != 0.0 {
                break;
            }
            low += 1;
            if low > 127 {
                self.arp_stop();
                return;
            }
        }
        self.arp.gain = fmax(self.host_vel[low], 0.0).min(1.0); // FUN_18001be90
        self.arp_start();
        let mut pc = [false; 24];
        for k in 0..128 {
            if self.host_vel[k] != 0.0 {
                pc[k % 12] = true;
                pc[k % 12 + 12] = true;
            }
        }
        let mut typ = -1i32;
        let mut root = 0i32;
        for k in 0..12 {
            if pc[k] {
                typ = 0;
                root = k as i32;
            }
        }
        {
            let scan = |iv: &[i32], t: i32, typ: &mut i32, root: &mut i32| {
                for k in 0..12 {
                    let mut all = pc[k];
                    for i in iv {
                        all = all && pc[k + *i as usize];
                    }
                    if all {
                        *typ = t;
                        *root = k as i32;
                    }
                }
            };
            scan(&[3], 1, &mut typ, &mut root);
            scan(&[4], 2, &mut typ, &mut root);
            scan(&[3, 7], 1, &mut typ, &mut root);
            scan(&[4, 7], 2, &mut typ, &mut root);
            scan(&[3, 10], 3, &mut typ, &mut root);
            scan(&[4, 10], 4, &mut typ, &mut root);
            scan(&[3, 7, 10], 3, &mut typ, &mut root);
            scan(&[4, 7, 10], 4, &mut typ, &mut root);
            scan(&[3, 11], 5, &mut typ, &mut root);
            scan(&[4, 11], 6, &mut typ, &mut root);
            scan(&[3, 7, 11], 5, &mut typ, &mut root);
            scan(&[4, 7, 11], 6, &mut typ, &mut root);
            scan(&[3, 6], 7, &mut typ, &mut root);
        }
        const SCALES: [[i8; 24]; 8] = [
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            [0, 1, 2, 3, 3, 5, 6, 7, 8, 8, 10, 10, 0, 1, 2, 3, 3, 5, 6, 7, 8, 8, 10, 10],
            [0, 1, 2, 4, 4, 5, 6, 7, 9, 9, 11, 11, 0, 1, 2, 4, 4, 5, 6, 7, 9, 9, 11, 11],
            [0, 1, 2, 3, 3, 5, 6, 7, 8, 10, 10, 10, -2, 1, 2, 3, 3, 5, 6, 7, 8, 10, 10, 10],
            [0, 1, 2, 4, 4, 5, 6, 7, 8, 10, 10, 10, -2, 1, 2, 4, 4, 5, 6, 7, 8, 10, 10, 10],
            [0, 1, 2, 3, 3, 5, 6, 7, 8, 11, 11, 11, -1, 1, 2, 3, 3, 5, 6, 7, 8, 11, 11, 11],
            [0, 1, 2, 4, 4, 5, 6, 7, 8, 11, 11, 11, -1, 1, 2, 4, 4, 5, 6, 7, 8, 11, 11, 11],
            [0, 1, 2, 3, 3, 5, 6, 6, 8, 8, 10, 10, 0, 1, 2, 3, 3, 5, 6, 6, 8, 8, 10, 10],
        ];
        let ti = if (1..=7).contains(&typ) { typ as usize } else { 0 };
        let tbl = &SCALES[ti];
        for i in 0..64 {
            self.arp.steps[i].note = [-1; 8];
            self.arp.steps[i].vel = [1.0; 8];
            self.arp.steps[i].note[0] = Self::step_note(self.pat.step[i], tbl, root, (low / 12) as i32);
        }
        if self.pat.dual {
            self.arp.num_steps = self.pat.steps.min(32);
            for k in 0..32 {
                self.arp.steps[k].note[1] = self.arp.steps[k + 32].note[0];
                self.arp.steps[k].vel[1] = self.arp.steps[k + 32].vel[0];
            }
        } else {
            self.arp.num_steps = self.pat.steps.clamp(1, 128);
        }
        self.arp.mode = if self.pat.random { 3 } else if self.pat.ping_pong { 2 } else { 0 };
        self.arp.swing = if self.pat.swing { 0.25 } else { 0.0 };
    }

    // a step value as a note: -26 rest, -25 hold, otherwise a scale degree
    pub fn step_note(v: i32, tbl: &[i8; 24], root: i32, octave: i32) -> i32 {
        if v == -26 {
            return -1;
        }
        if v == -25 {
            return -2;
        }
        let mut oct = v / 12;
        let mut idx = v - 12 * oct;
        if v < 0 {
            oct = (v + 1) / 12 - 1;
            idx = v - 12 * oct;
        }
        let mut note = root + tbl[if oct == 0 { idx } else { 12 + idx } as usize] as i32 + (oct + octave) * 12;
        if note < 0 {
            note += ((!note) / 12) * 12 + 12;
        }
        if note > 120 {
            note += (9 - ((note / 12) & 0xff)) * 12;
        }
        note
    }

    // FUN_18001bbb0
    fn arp_tick(&mut self, n: i32) {
        if self.arp.stopped {
            return;
        }
        if self.arp.due {
            self.arp.due = false;
            let steps = self.arp.num_steps;
            if self.arp.mode == 0 {
                if self.arp.pos >= steps || self.arp.pos < 0 {
                    self.arp.pos = 0;
                }
            } else if self.arp.mode == 1 {
                if self.arp.pos < 0 {
                    self.arp.pos = steps - 1;
                }
            } else if self.arp.mode == 2 {
                let mut p = self.arp.pos;
                if p < -1 {
                    p = 0;
                    self.arp.up = true;
                } else if p < 0 {
                    p = 1;
                    self.arp.up = true;
                }
                if steps - 1 < p {
                    p = steps - 2;
                    self.arp.up = false;
                }
                if p < 0 {
                    p = 0;
                }
                if steps - 1 < p {
                    p = steps - 1;
                }
                self.arp.pos = p;
            } else {
                let rr = self.seq_random();
                let mut p = (rr * steps as f32) as i32;
                if p < 0 {
                    p = 0;
                }
                if steps <= p {
                    p = steps - 1;
                }
                self.arp.pos = p;
            }
            let pos = self.arp.pos.clamp(0, 63) as usize;
            let st = self.arp.steps[pos];
            let gain = self.arp.gain;
            for l in 0..8 {
                let note = st.note[l].min(127);
                let vel = st.vel[l] * gain;
                if note == -2 {
                    continue;
                }
                let lane = self.arp.lane[l];
                if lane >= 0 {
                    self.synth_note(lane as i32, 0.0);
                }
                self.arp.lane[l] = note as i8;
                if note >= 0 {
                    self.synth_note(note, vel);
                }
            }
            if self.arp.mode == 0 {
                self.arp.pos += 1;
            } else if self.arp.mode == 1 {
                self.arp.pos -= 1;
            } else if self.arp.mode == 2 {
                self.arp.pos += if self.arp.up { 1 } else { -1 };
            }
        }
        let mut toggle = self.arp.toggle;
        let dur = if !toggle { self.arp.swing + 1.0 } else { 1.0 - self.arp.swing };
        let mut ph = n as f64 * ((0.066666666666666666 / self.arp.rate * self.tempo) / self.fs) + self.arp.phase;
        self.arp.phase = ph;
        if dur <= ph {
            loop {
                toggle = !toggle;
                ph -= dur;
                if dur > ph {
                    break;
                }
            }
            self.arp.phase = ph;
            self.arp.due = true;
            self.arp.toggle = toggle;
        }
    }

    // a free-running LFO keeps moving while no voice plays (§1.3)
    pub fn lfo_running(&self) -> bool {
        let used = self.ops.iter().any(|o| o.l1 != 0.0 || o.l2 != 0.0)
            || self.tg[K_L1A] > 1.0000000116860974e-07
            || self.l2p != 0.0
            || self.cctype.iter().any(|&t| t == 2 || t == 3);
        used && (self.lfofree[0] || self.lfofree[1])
    }
    pub fn any_active(&self) -> bool {
        self.voices.iter().any(|v| v.note >= 0)
    }

    // FUN_1800406d0
    pub fn process(&mut self, n: usize, l: &mut [f32], r: &mut [f32]) {
        if self.seq_on {
            self.arp_tick(n as i32);
        }
        let c = ((4410.0 / self.fs) as f32) as f64;
        for k in 0..K_COUNT {
            let mut t = self.tg[k];
            if k != K_EGA && t < 1.0000000116860974e-07 {
                t = 1.0000000116860974e-07;
            }
            let mut v = ((t - self.sm[k] as f64) * c + self.sm[k] as f64) as f32;
            if -1e-9 < v && v < 1e-9 {
                v = 0.0;
            }
            self.sm[k] = v;
        }
        for op in &mut self.ops {
            op.shift_s = (op.shift - op.shift_s) * c + op.shift_s;
        }
        let active = self.any_active();
        for j in 0..2 {
            if !active && !self.lfofree[j] {
                self.lfoph[j] = 0.0;
            }
            let mut hz = self.lfohz[j];
            let m = self.lfosync[j];
            if (1..=9).contains(&m) {
                hz = self.tempo * MULT[m as usize];
            }
            self.lforate[j] = hz / self.fs;
            let mut ph = n as f64 * self.lforate[j] + self.lfoph[j];
            if ph > 1.0 {
                ph -= 1.0;
            }
            self.lfoph[j] = ph;
        }
        for k in 0..8 {
            if (self.cctype[k] == 2 || self.cctype[k] == 3) && self.cctgt[k] >= 0 {
                let t = self.cctgt[k] as usize;
                let v = self.raw[t];
                self.set_param(t as i32, v);
            }
        }
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        for idx in 0..VOICE_COUNT {
            if self.voices[idx].note >= 0 {
                self.voice_render(idx, l, r, n);
            }
        }
        self.fx.set_tempo(self.tempo);
        self.fx.process(l, r, n);
        self.clock += n as i64;
        let g = self.out_gain();
        for i in 0..n {
            l[i] = l[i] * self.gl;
            r[i] = r[i] * self.gr;
            self.gl = ((g - self.gl) as f64 * 0.0050000000000000001 + self.gl as f64) as f32;
            self.gr = ((g - self.gr) as f64 * 0.0050000000000000001 + self.gr as f64) as f32;
        }
    }

    // ------------------------------------------------------------------------------------------------ voice
    fn voice_pitch(&self, idx: usize) -> f32 {
        let v = &self.voices[idx];
        let mut p = self.transpose + v.glp;
        p = p + 0.0;
        p = p + self.ptab[v.note as usize];
        p = p + 0.0;
        p = p + v.rdet;
        p = p + self.pbrange * 0.0;
        p + 0.0
    }
    fn voice_begin(&mut self, idx: usize) {
        self.ccvel = self.voices[idx].vel;
        self.reapply_cc();
        let fade = if self.voices[idx].el != 0.0 {
            i32_(self.voices[idx].fs as f64 * (9.07029462e-05f32 as f64)) & 0xff
        } else {
            0
        };
        self.voices[idx].fade = fade;
        self.voices[idx].rc = -1.0;
        self.voices[idx].el = 0.0;
        let floor1 = |v: f32| if v >= 0.001 { v } else { 0.001 };
        let (amp_a, amp_d, amp_s, fa, fd, fs_) = (self.amp_a, self.amp_d, self.amp_s, self.fa, self.fd, self.fs_);
        let nuni = self.unison;
        let ops = self.ops.clone();
        let lfoph = self.lfoph;
        let v = &mut self.voices[idx];
        v.aa = floor1(amp_a as f32);
        v.ad = floor1(amp_d as f32);
        v.as_ = amp_s as f32;
        v.fa = floor1(fa as f32);
        v.fd = floor1(fd as f32);
        v.fs_ = fs_ as f32;
        v.nuni = nuni;
        for i in 0..6 {
            v.oen[i] = ops[i].enable;
            v.oinit[i] = ops[i].init;
            v.oa[i] = floor1(ops[i].a);
            v.od[i] = floor1(ops[i].d);
            v.os[i] = ops[i].s;
            v.ovs[i] = ops[i].vs;
        }
        v.lfo = lfoph;
    }
    fn voice_release(&mut self, idx: usize) {
        let ar = self.amp_r;
        let fr = self.fr;
        let ops = self.ops.clone();
        let v = &mut self.voices[idx];
        v.ar = if (ar as f32) as f64 >= 0.01 { ar as f32 } else { 0.01 };
        v.fr = if fr as f32 >= 0.001 { fr as f32 } else { 0.001 };
        for i in 0..6 {
            v.or[i] = if ops[i].r >= 0.001 { ops[i].r } else { 0.001 };
        }
        v.rc = 0.0;
    }
    fn voice_block(&mut self, idx: usize, n: i32) -> bool {
        self.voices[idx].glide(n);
        self.voices[idx].osc.k = 44100.0 / self.voices[idx].fs;
        self.voices[idx].osc.t = 0.0;
        self.voices[idx].osc.dt = 1.0 / n as f32;
        for j in 0..2 {
            let mut ph = n as f64 * self.lforate[j] + self.voices[idx].lfo[j];
            if ph >= 1.0 {
                ph -= 1.0;
            }
            self.voices[idx].lfo[j] = ph;
            self.voices[idx].lfov[j] = self.lfo_read(j, ph) as f64;
        }
        if self.voices[idx].start {
            let mut lane = 0;
            let nuni = self.voices[idx].nuni;
            for i in 0..6 {
                if self.voices[idx].oen[i] {
                    for _ in 0..nuni {
                        let init = self.voices[idx].oinit[i];
                        let phase = self.ops[i].phase;
                        let free = self.ops[i].free;
                        let mut rng = self.rng;
                        self.voices[idx].osc.init_lane(lane, init, phase, free, &mut rng);
                        self.rng = rng;
                        lane += 1;
                    }
                }
            }
        }
        let mut vt = self.voices[idx].vel;
        if self.voices[idx].vels >= 0.0 {
            vt = ((vt - self.voices[idx].vels) as f64 * 0.05 + self.voices[idx].vels as f64) as f32;
        }
        self.voices[idx].vels = vt;
        if vt.abs() < 1e-9 {
            self.voices[idx].vels = 0.0;
        }
        let bt = n as f64 * 2.2675736961451248e-05;
        if !self.voice_amp_stage(idx, bt) {
            return false;
        }
        self.voice_ops_setup(idx, n);
        self.voice_filter_setup(idx, n);
        if self.voices[idx].fade == 0 {
            self.voices[idx].el += bt;
        }
        if self.voices[idx].nl == 0 {
            self.voices[idx].reset();
            return false;
        }
        self.voices[idx].start = false;
        if self.voices[idx].fade != 0 {
            self.voices[idx].fade -= 1;
        }
        true
    }
    // FUN_1800393b0
    fn voice_amp_stage(&mut self, idx: usize, bt: f64) -> bool {
        let fq = self.voices[idx].fs as f64;
        let v = &mut self.voices[idx];
        if v.fade != 0 {
            v.ampt = 0.0;
            v.ampk = (147.00000000000003 / fq) as f32;
            return true;
        }
        if v.rc > -1.0 {
            if (v.ar as f64) < v.rc {
                v.reset();
                return false;
            }
            v.rc += bt;
            v.ampk = (8.82 / ((v.ar * v.fs) as f64)) as f32;
            v.ampt = 1e-7;
            return true;
        }
        if v.el < v.aa as f64 {
            v.ampt = 5.0;
            v.ampk = (8.82 / (v.aa as f64 * 39.441975 * fq)) as f32;
            return true;
        }
        v.ampt = v.as_;
        v.ampk = (8.82 / ((v.fs * v.ad) as f64)) as f32;
        if v.as_ < 1e-7 {
            v.ampt = 1e-7;
        }
        true
    }
    fn voice_ops_setup(&mut self, idx: usize, n: i32) {
        self.voices[idx].osc.routes.clear();
        let nu = self.voices[idx].nuni;
        let r = (self.uni_dtn as f64 * (0.083333333333333329 / nu as f64) + 1.0) as f32;
        let base = powf32(r, (nu - 1) as f32 * -0.5);
        let mut lanes_of = [0i32; 6];
        let mut count = 0i32;
        for i in 0..6 {
            if self.voices[idx].oen[i] {
                lanes_of[i] = count;
                count += nu;
            }
        }
        for i in 0..6 {
            if !self.voices[idx].oen[i] {
                continue;
            }
            let op = self.ops[i].clone();
            let mut gl2 = (1.0 - op.pan) * op.mix;
            gl2 = gl2 + gl2;
            let mut gr2 = op.mix * op.pan;
            gr2 = gr2 + gr2;
            let (mut etg, mut ecoef) = (0.0f32, 0.0f32);
            self.voices[idx].op_env(i, &mut etg, &mut ecoef);
            let lf0 = self.voices[idx].lfov[0];
            let lf1 = self.voices[idx].lfov[1];
            let vs = self.voices[idx].vels;
            let mut lv = ((op.l1 as f64 * lf0 + 1.0 + op.l2 as f64 * lf1)
                * ((vs - 0.5) * op.vs + 0.5) as f64) as f32;
            if !op.enable {
                lv = 9.99999975e-06;
            }
            let (h0, h1, h2);
            if self.voices[idx].start {
                h0 = 0.0;
                h1 = 0.0;
                h2 = lv;
            } else {
                h0 = self.voices[idx].hist[1][i];
                h1 = self.voices[idx].hist[2][i];
                h2 = self.voices[idx].hist[3][i];
            }
            self.voices[idx].hist[0][i] = h0;
            self.voices[idx].hist[1][i] = h1;
            self.voices[idx].hist[2][i] = h2;
            self.voices[idx].hist[3][i] = lv;
            let c1v = (h2 - h0) * 0.5;
            let c3v = (h1 - h2) * 1.5 + (lv - h0) * 0.5;
            let c2v = ((h0 - h1) + c1v) - c3v;
            let mut d = self.l2p * lf1 + ((op.fine + op.coarse) as f64) * 0.083333333333333329;
            d = 2.0f64.powf(d + self.voices[idx].fe as f64 * self.egf2p);
            let pf = Self::hz_pitch(self.voice_pitch(idx));
            let f0 = d * pf as f64 * base as f64;
            let fsh = op.shift_s;
            let lvl = self.mip_level(i, f0 + fsh, self.fs);
            let mut mul = 1.0f32;
            for u in 0..nu as usize {
                let f;
                if u == 0 {
                    f = f0 + fsh;
                } else {
                    mul = if u > 1 { mul * r } else { r };
                    f = mul as f64 * f0 + fsh;
                }
                let mut sp = 0.0f32;
                if nu > 1 {
                    sp = (u as f32 / (nu - 1) as f32) * 2.0;
                    sp = sp - 1.0;
                }
                sp = sp * self.uni_pan;
                let mut cr = 1.0 - sp;
                cr = if cr > 0.0 { cr.min(1.0) } else { 0.0 };
                let mut cl = sp + 1.0;
                cl = if cl > 0.0 { cl.min(1.0) } else { 0.0 };
                let note = self.voices[idx].note as usize;
                let g_r = ((cr * self.lr[note][1]) * 0.5) * gr2;
                let g_l = ((cl * self.lr[note][0]) * 0.5) * gl2;
                let ln = (lanes_of[i] + u as i32) as usize;
                self.voices[idx].osc.set_lane(ln, g_l, g_r, etg, ecoef, h1, c1v, c2v, c3v, f, Some((i, lvl)), self.fs as f32, n);
                for j in 0..6 {
                    if self.voices[idx].oen[j] && (op.fm[j] as f64) > 1e-05 {
                        let amount = op.fm[j] + op.fm[j];
                        let dst = (lanes_of[j] + u as i32) as usize;
                        self.voices[idx].osc.routes.push(Route { dst, src: ln, amount });
                    }
                }
            }
        }
        self.voices[idx].nl = count;
        let endp = (count + 3) / 4 * 4;
        for ln in count..endp {
            let mut rng = self.rng;
            self.voices[idx].osc.init_lane(ln as usize, 0.0, 0.0, false, &mut rng);
            self.rng = rng;
            self.voices[idx].osc.tab[ln as usize] = None;
        }
    }
    fn voice_filter_setup(&mut self, idx: usize, n: i32) {
        let sm = self.sm;
        let mut rs = sm[K_RES] as f64;
        let ea = sm[K_EGA] * 65535.0;
        let pitch = self.voice_pitch(idx);
        let vels = self.voices[idx].vels;
        let lf0 = self.voices[idx].lfov[0];
        let vfs = self.voices[idx].fs as f64;
        let mut d = (pitch as f64 - 60.0) * 0.01;
        d = d * sm[K_KT] as f64;
        d = d + sm[K_VT] as f64 * (vels as f64 - 1.0) * 0.5;
        let d7 = sm[K_L1A] as f64 * lf0;
        let fq = vfs;
        let tgv;
        let kk;
        if self.voices[idx].fade == 0 {
            if self.voices[idx].rc > -1.0 {
                tgv = 0.0;
                kk = 8.82 / ((vfs as f32 * self.voices[idx].fr) as f64);
            } else if self.voices[idx].fa as f64 <= self.voices[idx].el {
                tgv = self.voices[idx].fs_ + 1e-7;
                kk = 8.82 / ((vfs as f32 * self.voices[idx].fd) as f64);
            } else {
                tgv = 5.0;
                kk = 8.82 / (self.voices[idx].fa as f64 * 39.441975 * fq);
            }
        } else {
            tgv = 0.0;
            kk = 147.00000000000003 / fq;
        }
        self.voices[idx].fet = tgv;
        self.voices[idx].fek = kk as f32;
        let target = (d + (d7 + sm[K_CUT] as f64)) * 65535.0;
        if self.voices[idx].u < 0.0 {
            self.voices[idx].u = target;
        }
        self.voices[idx].ct = [0.0, 0.0, 0.0, 1.0];
        rs = if rs > 0.0 { rs.min(1.0) } else { 0.0 };
        self.voices[idx].uinc = (target - self.voices[idx].u) / n as f64;
        self.voices[idx].res = rs as f32;
        self.voices[idx].ea = ea;
        match self.fmode {
            1 => self.voices[idx].ct = [0.0, 0.0, 1.0, 1e-7],
            2 => self.voices[idx].ct = [0.0, 1.0, -1.0, 1e-7],
            3 => self.voices[idx].ct = [1.0, 0.0, -1.0, 1e-7],
            _ => {}
        }
        let ct = self.voices[idx].ct;
        let v = &mut self.voices[idx];
        if v.c0 < -2.0 {
            v.c0 = ct[0];
        }
        if v.c1 < -2.0 {
            v.c1 = ct[1];
        }
        if v.c2 < -2.0 {
            v.c2 = ct[2];
        }
        if v.beta < -2.0 {
            v.beta = ct[3];
        }
    }
    // FUN_180038d00
    fn voice_render(&mut self, idx: usize, out_l: &mut [f32], out_r: &mut [f32], mut n: usize) {
        let table = ladder_table();
        let mut p = 0usize;
        while n > 0 && self.voices[idx].note >= 0 {
            if self.voices[idx].blk == BLOCK_LEN as i32 && !self.voice_block(idx, BLOCK_LEN as i32) {
                return;
            }
            let m = self.voices[idx].blk.min(n as i32) as usize;
            self.voices[idx].blk -= m as i32;
            if self.voices[idx].blk == 0 {
                self.voices[idx].blk = BLOCK_LEN as i32;
            }
            n -= m;
            let lanes = self.voices[idx].nl as usize;
            {
                let Voice { osc, buf_l, buf_r, .. } = &mut self.voices[idx];
                osc.render(m, lanes, buf_l, buf_r, &self.tables);
            }
            for i in 0..m {
                let v = &mut self.voices[idx];
                let xl = v.buf_l[i];
                let xr = v.buf_r[i];
                let b = v.beta;
                let mut e = v.fe;
                let mut yl = xl;
                let mut yr = xr;
                if !(b >= 0.999998987) {
                    let one_b = 1.0 - b;
                    let ix = i32_((e * v.ea) as f64 + v.u).clamp(0, 65535) as usize;
                    let c = &table.t[3 * ix..];
                    v.u = v.u + v.uinc;
                    yl = v.ladder(xl, 0, c[0], c[1], c[2], one_b, b);
                    yr = v.ladder(xr, 8, c[0], c[1], c[2], one_b, b);
                }
                e = (v.fet - e) * v.fek + e;
                v.fe = if e > 1.0 { 1.0 } else { e };
                let k5 = 0.00499999989;
                v.c0 = (v.ct[0] - v.c0) * k5 + v.c0;
                v.c1 = (v.ct[1] - v.c1) * k5 + v.c1;
                v.c2 = (v.ct[2] - v.c2) * k5 + v.c2;
                v.beta = (v.ct[3] - b) * k5 + b;
                if -1e-9 < v.c0 && v.c0 < 1e-9 {
                    v.c0 = 0.0;
                }
                if -1e-9 < v.c1 && v.c1 < 1e-9 {
                    v.c1 = 0.0;
                }
                if -1e-9 < v.c2 && v.c2 < 1e-9 {
                    v.c2 = 0.0;
                }
                let a = v.amp;
                let na = (v.ampt - a) * v.ampk + a;
                v.amp = if na > 1.0 { 1.0 } else { na };
                out_l[p] = yl * a + out_l[p];
                out_r[p] = yr * a + out_r[p];
                p += 1;
            }
        }
    }
}
