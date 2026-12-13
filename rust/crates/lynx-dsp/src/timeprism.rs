//! Port of `src/core/Timeprism.h` - LYNX's spectral freezer and delay.
//!
//! The input is cut into overlapping spectra; a freezer holds a spectrum and keeps playing
//! it (by hand, every interval or at detected onsets, cross-faded or with fades, up to eight
//! at once), and a spectral delay sends every frequency through its own delay time with
//! feedback that moves the repeats in frequency. Clean-room from rendered behaviour.

use crate::complex::C32;
use crate::spectral_core::{Fft, Rand, Stft, PI};
use std::f32::consts::PI as PI32;

pub const TIME: usize = 0;
pub const FEEDBACK: usize = 1;
pub const SHIFT: usize = 2;
pub const TILT: usize = 3;
pub const SPRAY: usize = 4;
pub const DELAY_MIX: usize = 5;
pub const MIX: usize = 6;
pub const MASK: usize = 7;
pub const STEREO: usize = 8;
pub const INPUT: usize = 9;
pub const DELAY_ON: usize = 10;
pub const TIME_UNIT: usize = 11;
pub const DIVISIONS: usize = 12;
pub const SIXTEENTHS: usize = 13;
pub const FREEZER_ON: usize = 14;
pub const FREEZE: usize = 15;
pub const FREEZE_MODE: usize = 16;
pub const RETRIGGER: usize = 17;
pub const SYNC_UNITS: usize = 18;
pub const INTERVAL: usize = 19;
pub const INTERVAL_BEATS: usize = 20;
pub const FADE_TYPE: usize = 21;
pub const FADE_IN: usize = 22;
pub const FADE_OUT: usize = 23;
pub const CROSSFADE: usize = 24;
pub const SENSITIVITY: usize = 25;
pub const RESOLUTION: usize = 26;
pub const ORDER: usize = 27;
pub const COUNT: usize = 28;

pub fn on(v: f32) -> bool { v >= 0.5 }
fn log_law(v: f32, lo: f64, hi: f64) -> f64 { lo * (hi / lo).powf(v.clamp(0.0, 1.0) as f64) }
fn log_value(x: f64, lo: f64, hi: f64) -> f32 { ((x.max(lo) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32 }
fn step_of(v: f32, steps: i32) -> i32 { ((v * (steps - 1) as f32).round() as i32).clamp(0, steps - 1) }
fn step_value(i: i32, steps: i32) -> f32 { if steps > 1 { i.clamp(0, steps - 1) as f32 / (steps - 1) as f32 } else { 0.0 } }
fn lin_law(v: f32, lo: f64, hi: f64) -> f64 { lo + (hi - lo) * v.clamp(0.0, 1.0) as f64 }
fn lin_value(x: f64, lo: f64, hi: f64) -> f32 { ((x - lo) / (hi - lo)).clamp(0.0, 1.0) as f32 }

pub fn interval_seconds(v: f32) -> f64 { log_law(v, 0.02, 10.0) }
pub fn fade_in_seconds(v: f32) -> f64 { log_law(v, 0.002, 10.0) }
pub fn fade_out_seconds(v: f32) -> f64 { log_law(v, 0.02, 10.0) }
pub fn time_seconds(v: f32) -> f64 { log_law(v, 0.01, 3.0) }
pub fn tilt_of(v: f32) -> f64 { lin_law(v, -2.0, 2.0) }
pub fn spray_of(v: f32) -> f64 { lin_law(v, 0.0, 0.4) }
pub fn mask_of(v: f32) -> f64 { lin_law(v, -1.0, 1.0) }
pub fn shift_hz(v: f32) -> f64 { lin_law(v, -400.0, 400.0) }
pub fn resolution_of(v: f32) -> i32 { step_of(v, 4) }

pub fn division_beats(index: i32) -> f64 {
    const BARS: [f64; 22] = [
        8.0, 6.0, 4.0, 3.0, 2.0, 1.5, 1.0, 0.75, 0.5, 0.375, 1.0 / 3.0, 0.3125, 0.25, 0.1875, 1.0 / 6.0, 0.125,
        1.0 / 12.0, 0.0625, 1.0 / 24.0, 0.03125, 1.0 / 48.0, 0.015625,
    ];
    4.0 * BARS[(21 - index.clamp(0, 21)) as usize]
}

pub fn delay_seconds(p: &[f32; COUNT], bpm: f64) -> f64 {
    let beat = 60.0 / bpm.max(1.0);
    match step_of(p[TIME_UNIT], 5) {
        1 => division_beats(step_of(p[DIVISIONS], 22)) * beat,
        2 => (1 + step_of(p[SIXTEENTHS], 16)) as f64 * 0.25 * beat,
        3 => (1 + step_of(p[SIXTEENTHS], 16)) as f64 * 0.25 * beat * 2.0 / 3.0,
        4 => (1 + step_of(p[SIXTEENTHS], 16)) as f64 * 0.25 * beat * 1.5,
        _ => time_seconds(p[TIME]),
    }
}

pub fn frame_size_of(resolution: i32) -> usize { 512usize << resolution.clamp(0, 3) }
pub const MAX_FRAME: usize = 4096;
pub const MAX_DELAY_SECONDS: f64 = 3.0 + 0.4 + 2.0;

pub fn mask_weight(x: f64, mask: f64) -> f64 {
    if mask >= 0.0 { x.max(0.0).powf(mask) } else { (1.0 - x).max(0.0).powf(1.6 * -mask) }
}
pub fn tilt_offset(x: f64, tilt: f64, mask: f64) -> f64 {
    tilt.abs() * if tilt >= 0.0 { x } else { 1.0 - x } * mask_weight(x, mask)
}

const SLOTS: usize = 8;
const BLOCK: usize = 256;

#[derive(Clone, Copy, Default)]
struct Freeze {
    active: bool,
    slot: usize,
    level: f32,
    in_step: f32,
    out_step: f32,
    hold_left: f64,
    stage: i32,
}

fn princarg(x: f32) -> f32 {
    let tp = 2.0 * PI as f32;
    x - tp * (x / tp).round()
}

fn arg(c: C32) -> f32 {
    c.imag().atan2(c.real())
}

pub struct Engine {
    rate: f64,
    stft: [Stft; 5],
    current: i32,
    ring_cells: usize,
    ring_l: Vec<C32>,
    ring_r: Vec<C32>,
    tmp_l: Vec<C32>,
    tmp_r: Vec<C32>,
    frozen_mag_l: Vec<f32>,
    frozen_mag_r: Vec<f32>,
    frozen_dph_l: Vec<f32>,
    frozen_dph_r: Vec<f32>,
    phase_l: Vec<f32>,
    phase_r: Vec<f32>,
    last_ph_l: Vec<f32>,
    last_ph_r: Vec<f32>,
    last_mag: Vec<f32>,
    delay_off_l: Vec<i32>,
    delay_off_r: Vec<i32>,
    spray_l: Vec<f32>,
    spray_r: Vec<f32>,
    freezes: [Freeze; SLOTS],
    dry: Vec<[f32; 2]>,
    pad: Vec<[f32; 2]>,
    dry_pos: usize,
    pad_pos: usize,
    frame_index: i64,
    since_freeze: f64,
    last_flux: f32,
    shift_phase: f64,
    refine_slot: i32,
    refine_left: i32,
    refine_best: f32,
    frame_total: f32,
    manual_held: bool,
    ever_frozen: bool,
    rng: Rand,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            rate: 48000.0,
            stft: std::array::from_fn(|_| Stft::default()),
            current: 3,
            ring_cells: 0,
            ring_l: Vec::new(), ring_r: Vec::new(), tmp_l: Vec::new(), tmp_r: Vec::new(),
            frozen_mag_l: Vec::new(), frozen_mag_r: Vec::new(), frozen_dph_l: Vec::new(), frozen_dph_r: Vec::new(),
            phase_l: Vec::new(), phase_r: Vec::new(), last_ph_l: Vec::new(), last_ph_r: Vec::new(), last_mag: Vec::new(),
            delay_off_l: Vec::new(), delay_off_r: Vec::new(), spray_l: Vec::new(), spray_r: Vec::new(),
            freezes: [Freeze::default(); SLOTS],
            dry: Vec::new(), pad: Vec::new(),
            dry_pos: 0, pad_pos: 0, frame_index: 0, since_freeze: 0.0, last_flux: 0.0, shift_phase: 0.0,
            refine_slot: -1, refine_left: 0, refine_best: 0.0, frame_total: 0.0,
            manual_held: false, ever_frozen: false,
            rng: Rand { s: 0x2468ace },
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
        for r in 0..5 {
            self.stft[r].prepare(frame_size_of(r as i32));
        }
        self.ring_cells = (2.0 * MAX_DELAY_SECONDS * self.rate) as usize + MAX_FRAME * 8;
        self.ring_l = vec![C32::default(); self.ring_cells];
        self.ring_r = vec![C32::default(); self.ring_cells];
        let bins = MAX_FRAME / 2 + 1;
        for v in [
            &mut self.frozen_mag_l, &mut self.frozen_mag_r, &mut self.frozen_dph_l, &mut self.frozen_dph_r,
            &mut self.phase_l, &mut self.phase_r, &mut self.last_ph_l, &mut self.last_ph_r, &mut self.last_mag,
        ] {
            v.resize(bins * SLOTS, 0.0);
        }
        self.delay_off_l = vec![0; bins];
        self.delay_off_r = vec![0; bins];
        self.spray_l = vec![0.0; bins];
        self.spray_r = vec![0.0; bins];
        self.tmp_l = vec![C32::default(); bins];
        self.tmp_r = vec![C32::default(); bins];
        self.dry = vec![[0.0; 2]; MAX_FRAME];
        self.pad = vec![[0.0; 2]; MAX_FRAME];
        self.reset();
    }

    pub fn reset(&mut self) {
        for s in &mut self.stft {
            s.reset();
        }
        self.ring_l.fill(C32::default());
        self.ring_r.fill(C32::default());
        self.freezes = [Freeze::default(); SLOTS];
        self.frame_index = 0;
        self.since_freeze = 0.0;
        self.refine_slot = -1;
        self.refine_left = 0;
        self.refine_best = 0.0;
        self.frame_total = 0.0;
        self.last_flux = 0.0;
        self.manual_held = false;
        self.ever_frozen = false;
        self.dry_pos = 0;
        self.pad_pos = 0;
        self.dry.fill([0.0; 2]);
        self.pad.fill([0.0; 2]);
        self.rng.s = 0x2468ace;
        for k in 0..self.spray_l.len() {
            self.spray_l[k] = self.rng.uni();
            self.spray_r[k] = self.rng.uni();
        }
    }

    pub fn latency(&self) -> i32 {
        MAX_FRAME as i32
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32; COUNT], bpm: f64) {
        let res = resolution_of(p[RESOLUTION]);
        if res != self.current {
            self.current = res;
            self.stft[res as usize].reset();
            self.ring_l.fill(C32::default());
            self.ring_r.fill(C32::default());
            self.freezes = [Freeze::default(); SLOTS];
            self.pad_pos = 0;
            self.pad.fill([0.0; 2]);
        }
        let n_frame = frame_size_of(res);
        let bins = n_frame / 2 + 1;
        let hop = n_frame / 4;
        let in_gain = p[INPUT].clamp(0.0, 1.0);
        let wet = p[MIX].clamp(0.0, 1.0) as f64;
        let dry_gain = Self::dry_law(wet) as f32;
        let wet_gain = Self::wet_law(wet) as f32;
        let mut pos = 0;
        while pos < n {
            let c = BLOCK.min(n - pos);
            let mut dl = [0.0f32; BLOCK];
            let mut dr = [0.0f32; BLOCK];
            for i in 0..c {
                let d = &mut self.dry[self.dry_pos];
                dl[i] = d[0];
                dr[i] = d[1];
                *d = [l[pos + i], r[pos + i]];
                self.dry_pos = (self.dry_pos + 1) % MAX_FRAME;
                l[pos + i] *= in_gain;
                r[pos + i] *= in_gain;
            }
            let mut s = std::mem::take(&mut self.stft[res as usize]);
            {
                let mut frame = |lf: &mut [C32], rf: &mut [C32]| self.frame(lf, rf, n_frame, hop, bins, p, bpm);
                s.process(&mut l[pos..pos + c], &mut r[pos..pos + c], c, &mut frame);
            }
            self.stft[res as usize] = s;
            for i in 0..c {
                if n_frame < MAX_FRAME {
                    let w = &mut self.pad[self.pad_pos];
                    let (wl, wr) = (w[0], w[1]);
                    *w = [l[pos + i], r[pos + i]];
                    self.pad_pos = (self.pad_pos + 1) % (MAX_FRAME - n_frame);
                    l[pos + i] = wl;
                    r[pos + i] = wr;
                }
                l[pos + i] = l[pos + i] * wet_gain + dl[i] * dry_gain;
                r[pos + i] = r[pos + i] * wet_gain + dr[i] * dry_gain;
            }
            pos += BLOCK;
        }
    }

    pub fn dry_law(w: f64) -> f64 { (w * PI * 0.5).cos() }
    pub fn wet_law(w: f64) -> f64 { (w * PI * 0.5).sin() }

    fn hop_seconds(&self, hop: usize) -> f64 { hop as f64 / self.rate }

    fn capture(&mut self, l: &[C32], r: &[C32], bins: usize, hop: usize, n: usize, fade_in_s: f64, fade_out_s: f64, hold: f64, envelope: bool) {
        let mut slot = -1i32;
        for i in 0..SLOTS {
            if !self.freezes[i].active {
                slot = i as i32;
                break;
            }
        }
        if slot < 0 {
            slot = 0;
            for i in 1..SLOTS {
                if self.freezes[i].level < self.freezes[slot as usize].level {
                    slot = i as i32;
                }
            }
        }
        let slot = slot as usize;
        let hop_s = self.hop_seconds(hop);
        if !envelope {
            for f in &mut self.freezes {
                if f.active {
                    f.stage = 2;
                    f.out_step = (hop_s / fade_in_s.max(hop_s)) as f32;
                }
            }
        }
        self.store(slot, l, r, bins, hop, n);
        self.refine_slot = slot as i32;
        self.refine_left = 4;
        self.refine_best = self.frame_total;
        let f = &mut self.freezes[slot];
        f.active = true;
        f.slot = slot;
        f.level = 0.0;
        f.stage = 0;
        f.in_step = (hop_s / fade_in_s.max(hop_s)) as f32;
        f.out_step = (hop_s / fade_out_s.max(hop_s)) as f32;
        f.hold_left = hold;
    }

    fn store(&mut self, slot: usize, l: &[C32], r: &[C32], bins: usize, hop: usize, n: usize) {
        let o = slot * bins;
        for k in 0..bins {
            let expected = 2.0 * PI * k as f64 * hop as f64 / n as f64;
            let ph_l = arg(l[k]);
            let ph_r = arg(r[k]);
            self.frozen_mag_l[o + k] = l[k].norm();
            self.frozen_mag_r[o + k] = r[k].norm();
            self.frozen_dph_l[o + k] = (expected + princarg(ph_l - self.last_ph_l[k] - expected as f32) as f64) as f32;
            self.frozen_dph_r[o + k] = (expected + princarg(ph_r - self.last_ph_r[k] - expected as f32) as f64) as f32;
            self.phase_l[o + k] = ph_l;
            self.phase_r[o + k] = ph_r;
        }
    }

    fn freezer(&mut self, l: &mut [C32], r: &mut [C32], bins: usize, hop: usize, n: usize, p: &[f32; COUNT], bpm: f64) {
        let hop_s = self.hop_seconds(hop);
        let mut flux = 0.0f32;
        let mut total = 1.0e-9f32;
        for k in 1..bins {
            let m = l[k].norm() + r[k].norm();
            flux += (m - self.last_mag[k]).max(0.0);
            total += m;
            self.last_mag[k] = m;
        }
        self.frame_total = total;
        if self.refine_left > 0 && self.refine_slot >= 0 {
            self.refine_left -= 1;
            if total > self.refine_best {
                self.refine_best = total;
                self.store(self.refine_slot as usize, l, r, bins, hop, n);
            }
        }
        let onset_value = flux / total;
        let manual = !on(p[FREEZE_MODE]);
        let envelope = on(p[FADE_TYPE]);
        let fade_in_s = fade_in_seconds(p[FADE_IN]);
        let fade_out_s = fade_out_seconds(p[FADE_OUT]);
        self.since_freeze += hop_s;
        if manual {
            let want = on(p[FREEZE]) && (self.manual_held || total > 1.0e-4 * n as f32);
            if want && !self.manual_held {
                self.capture(l, r, bins, hop, n, fade_in_s, fade_out_s, 1.0e12, false);
            }
            if !want && self.manual_held {
                for f in &mut self.freezes {
                    if f.active {
                        f.stage = 2;
                    }
                }
            }
            self.manual_held = want;
        } else {
            let sync = on(p[RETRIGGER]);
            let every = if sync {
                if on(p[SYNC_UNITS]) {
                    division_beats(step_of(p[INTERVAL_BEATS], 22)) * 60.0 / bpm.max(1.0)
                } else {
                    interval_seconds(p[INTERVAL])
                }
            } else {
                0.0
            };
            let mut trigger = false;
            if !on(p[FREEZE]) {
                trigger = false;
            } else if sync {
                trigger = self.since_freeze >= every - 0.5 * hop_s;
            } else {
                let threshold = 0.6f32 * (1.0 - p[SENSITIVITY].clamp(0.0, 0.999)).powi(2) + 0.02;
                trigger = onset_value > threshold && self.last_flux <= threshold && self.since_freeze > 0.05;
                self.last_flux = onset_value;
            }
            if trigger {
                self.since_freeze = 0.0;
                if envelope {
                    self.capture(l, r, bins, hop, n, fade_in_s, fade_out_s, 0.0, true);
                } else {
                    let xf = if sync { p[CROSSFADE].clamp(0.0, 1.0) as f64 * every } else { fade_in_s }.max(hop_s);
                    self.capture(l, r, bins, hop, n, xf, xf, 1.0e12, false);
                }
            }
        }
        for k in 0..bins {
            self.last_ph_l[k] = arg(l[k]);
            self.last_ph_r[k] = arg(r[k]);
        }
        let mut any = false;
        for f in &self.freezes {
            any = any || f.active;
        }
        if !any {
            if manual || !on(p[FREEZE]) {
                return;
            }
            for k in 0..bins {
                l[k] = C32::default();
                r[k] = C32::default();
            }
            return;
        }
        self.ever_frozen = true;
        self.tmp_l[..bins].fill(C32::default());
        self.tmp_r[..bins].fill(C32::default());
        for si in 0..SLOTS {
            if !self.freezes[si].active {
                continue;
            }
            match self.freezes[si].stage {
                0 => {
                    self.freezes[si].level = 1.0f32.min(self.freezes[si].level + self.freezes[si].in_step);
                    if self.freezes[si].level >= 1.0 {
                        self.freezes[si].stage = 1;
                    }
                }
                1 => {
                    self.freezes[si].hold_left -= hop_s;
                    if self.freezes[si].hold_left <= 0.0 {
                        self.freezes[si].stage = 2;
                    }
                }
                _ => {
                    self.freezes[si].level -= self.freezes[si].out_step;
                    if self.freezes[si].level <= 0.0 {
                        self.freezes[si].level = 0.0;
                        self.freezes[si].active = false;
                    }
                }
            }
            if !self.freezes[si].active {
                continue;
            }
            let g = self.freezes[si].level;
            let o = self.freezes[si].slot * bins;
            for k in 0..bins {
                let pl = princarg(self.phase_l[o + k] + self.frozen_dph_l[o + k]);
                let pr = princarg(self.phase_r[o + k] + self.frozen_dph_r[o + k]);
                self.phase_l[o + k] = pl;
                self.phase_r[o + k] = pr;
                self.tmp_l[k] += C32::polar(self.frozen_mag_l[o + k] * g, pl);
                self.tmp_r[k] += C32::polar(self.frozen_mag_r[o + k] * g, pr);
            }
        }
        for k in 0..bins {
            l[k] = self.tmp_l[k];
            r[k] = self.tmp_r[k];
        }
    }

    fn delay_times(&mut self, bins: usize, hop: usize, n: usize, p: &[f32; COUNT], bpm: f64, max_frames: i32) {
        let t = delay_seconds(p, bpm);
        let tl = tilt_of(p[TILT]);
        let sp = spray_of(p[SPRAY]);
        let mk = mask_of(p[MASK]);
        let st = p[STEREO].clamp(0.0, 1.0) as f64;
        let hop_s = self.hop_seconds(hop);
        let tilt_r = tl * (1.0 - 2.0 * st);
        for k in 0..bins {
            let hz = ((k as f64) * self.rate / n as f64).max(1.0);
            let x = (hz / 20.0).log2() / 10.0;
            let x = x.clamp(0.0, 1.0);
            let w = mask_weight(x, mk);
            let spray_ls = sp * w * self.spray_l[k] as f64;
            let spray_rs = sp * w * ((1.0 - st) * self.spray_l[k] as f64 + st * self.spray_r[k] as f64);
            let dl = t + tilt_offset(x, tl, mk) + spray_ls;
            let dr = t + tilt_offset(x, tilt_r, mk) + spray_rs;
            self.delay_off_l[k] = ((dl / hop_s).round() as i32).clamp(1, max_frames - 1);
            self.delay_off_r[k] = ((dr / hop_s).round() as i32).clamp(1, max_frames - 1);
        }
    }

    fn delay(&mut self, l: &mut [C32], r: &mut [C32], bins: usize, hop: usize, n: usize, p: &[f32; COUNT], bpm: f64) {
        let max_frames = (self.ring_cells / bins) as i32;
        self.delay_times(bins, hop, n, p, bpm, max_frames);
        let fb = p[FEEDBACK].clamp(0.0, 1.0);
        let dmix = p[DELAY_MIX].clamp(0.0, 1.0) as f64;
        let dry = Self::dry_law(dmix) as f32;
        let wet = Self::wet_law(dmix) as f32;
        let slot = (self.frame_index % max_frames as i64) as usize;
        let hz = shift_hz(p[SHIFT]);
        let whole = (hz * n as f64 / self.rate).round() as i32;
        self.shift_phase = (self.shift_phase + 2.0 * PI * hz * hop as f64 / self.rate) % (2.0 * PI);
        let turn = C32::polar(1.0, self.shift_phase as f32);
        for k in 0..bins {
            let ia = (((self.frame_index - self.delay_off_l[k] as i64) % max_frames as i64 + max_frames as i64)
                % max_frames as i64) as usize;
            let ib = (((self.frame_index - self.delay_off_r[k] as i64) % max_frames as i64 + max_frames as i64)
                % max_frames as i64) as usize;
            self.tmp_l[k] = self.ring_l[ia * bins + k];
            self.tmp_r[k] = self.ring_r[ib * bins + k];
        }
        for k in 0..bins {
            let (mut sl, mut sr) = (C32::default(), C32::default());
            if whole == 0 && hz == 0.0 {
                sl = self.tmp_l[k];
                sr = self.tmp_r[k];
            } else {
                let from = k as i32 - whole;
                if from > 0 && from < bins as i32 - 1 {
                    sl = self.tmp_l[from as usize] * turn;
                    sr = self.tmp_r[from as usize] * turn;
                }
            }
            self.ring_l[slot * bins + k] = l[k] + sl * fb;
            self.ring_r[slot * bins + k] = r[k] + sr * fb;
            l[k] = l[k] * dry + sl * wet;
            r[k] = r[k] * dry + sr * wet;
        }
    }

    fn frame(&mut self, l: &mut [C32], r: &mut [C32], n: usize, hop: usize, bins: usize, p: &[f32; COUNT], bpm: f64) {
        let fz = on(p[FREEZER_ON]);
        let dl = on(p[DELAY_ON]);
        if on(p[ORDER]) {
            if dl {
                self.delay(l, r, bins, hop, n, p, bpm);
            }
            if fz {
                self.freezer(l, r, bins, hop, n, p, bpm);
            }
        } else {
            if fz {
                self.freezer(l, r, bins, hop, n, p, bpm);
            }
            if dl {
                self.delay(l, r, bins, hop, n, p, bpm);
            }
        }
        self.frame_index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laws_and_beat_divisions() {
        assert_eq!(frame_size_of(0), 512);
        assert_eq!(frame_size_of(3), 4096);
        assert_eq!(resolution_of(1.0), 3);
        assert_eq!(delay_seconds(&[0.0; COUNT], 120.0), time_seconds(0.0));
        // the shortest menu entry is 1/64 note (0.015625 bars) and the longest 8 bars
        assert!((division_beats(0) - 4.0 * 0.015625).abs() < 1e-12);
        assert!((division_beats(21) - 32.0).abs() < 1e-12);
        assert!((mask_weight(0.5, 0.0) - 1.0).abs() < 1e-12);
        assert!(tilt_offset(0.9, 1.0, 1.0) > tilt_offset(0.1, 1.0, 1.0));
    }

    #[test]
    fn engine_freezes_and_delays_without_blowing_up() {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let mut p = [0.0f32; COUNT];
        p[RESOLUTION] = 0.0; // 512
        p[FREEZER_ON] = 1.0;
        p[FREEZE] = 1.0;
        p[FREEZE_MODE] = 1.0;
        p[RETRIGGER] = 1.0;
        p[SYNC_UNITS] = 0.0;
        p[INTERVAL] = 0.0;
        p[DELAY_ON] = 1.0;
        p[DELAY_MIX] = 0.5;
        p[MIX] = 1.0;
        p[INPUT] = 1.0;
        p[FEEDBACK] = 0.5;
        p[TIME] = 0.3;
        let n = 8192;
        let mut l: Vec<f32> = (0..n).map(|i| (i as f32 * 0.03).sin() * 0.4).collect();
        let mut r: Vec<f32> = (0..n).map(|i| (i as f32 * 0.02).cos() * 0.4).collect();
        e.process(&mut l, &mut r, n, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert!(l.iter().any(|v| v.abs() > 1e-4));
    }
}
