//! Port of `src/core/Diptych.h` - LYNX's stereo "dimension" chorus.
//!
//! Two bucket-brigade delay lines swept by one triangle LFO in opposite phase, with
//! companding, pre/de-emphasis, BBD saturation and clock-dependent loss. Clean-room design from
//! public descriptions; header-only DSP.

use std::f64::consts::PI;

pub const MODE: usize = 0;
pub const INPUT: usize = 1;
pub const MIX: usize = 2;
pub const CROSS: usize = 3;
pub const NOISE: usize = 4;
pub const INPUT_MODE: usize = 5;
pub const OUTPUT: usize = 6;
pub const COUNT: usize = 7;

#[derive(Clone, Copy, Debug)]
pub struct ModeSpec {
    pub name: &'static str,
    pub rate_hz: f64,
    pub base_ms: f64,
    pub sweep_ms: f64,
}

pub const MODES: [ModeSpec; 7] = [
    ModeSpec { name: "1", rate_hz: 0.25, base_ms: 3.0, sweep_ms: 0.6 },
    ModeSpec { name: "2", rate_hz: 0.25, base_ms: 3.5, sweep_ms: 1.2 },
    ModeSpec { name: "3", rate_hz: 0.35, base_ms: 4.0, sweep_ms: 1.8 },
    ModeSpec { name: "4", rate_hz: 0.5, base_ms: 4.5, sweep_ms: 2.4 },
    ModeSpec { name: "1+4", rate_hz: 0.5, base_ms: 5.1, sweep_ms: 3.0 },
    ModeSpec { name: "2+4", rate_hz: 0.5, base_ms: 5.7, sweep_ms: 3.6 },
    ModeSpec { name: "3+4", rate_hz: 0.5, base_ms: 6.3, sweep_ms: 4.2 },
];
pub const MODE_COUNT: usize = 7;

pub fn offset_ms(m: &ModeSpec) -> f64 { 0.5 * (1.0 + m.sweep_ms) }
pub fn mode_of(v: f32) -> i32 { ((v as f64 * (MODE_COUNT - 1) as f64).round() as i32).clamp(0, MODE_COUNT as i32 - 1) }
pub fn mode_value(m: i32) -> f32 { m.clamp(0, MODE_COUNT as i32 - 1) as f32 / (MODE_COUNT - 1) as f32 }
pub fn input_db(v: f32) -> f64 { -12.0 + 36.0 * v.clamp(0.0, 1.0) as f64 }
pub fn input_value(db: f64) -> f32 { ((db + 12.0) / 36.0).clamp(0.0, 1.0) as f32 }
pub fn output_db(v: f32) -> f64 { -12.0 + 24.0 * v.clamp(0.0, 1.0) as f64 }
pub fn output_value(db: f64) -> f32 { ((db + 12.0) / 24.0).clamp(0.0, 1.0) as f32 }
pub fn mono_input(v: f32) -> bool { v >= 0.5 }
pub fn dry_gain(v: f32) -> f64 { (1.0f64).min(2.0 * (1.0 - v.clamp(0.0, 1.0) as f64)) }
pub fn wet_gain(v: f32) -> f64 { (1.0f64).min(2.0 * v.clamp(0.0, 1.0) as f64) }
pub fn noise_rms(v: f32) -> f64 { 0.005 * v.clamp(0.0, 1.0) as f64 }

pub const COMP_REF: f64 = 0.1;
pub const COMP_MAX_GAIN: f64 = 15.848931924611133;
pub const DETECTOR_SECONDS: f64 = 0.012;
pub const EMPHASIS_LOW_HZ: f64 = 1600.0;
pub const EMPHASIS_HIGH_HZ: f64 = 6400.0;
pub const FILTER_HZ: f64 = 10000.0;
pub const BBD_STAGES: i32 = 1024;
pub const CLOCK_LOSS_DIVIDER: f64 = 6.0;
pub const CLIP_BIAS: f64 = 0.05;
pub const SMOOTH_SECONDS: f64 = 0.02;
pub const DELAY_SMOOTH_SECONDS: f64 = 0.08;
pub const SILENT_FLOOR: f64 = 3.1622776601683795e-8;
pub const CLIP_HEADROOM: f64 = 2.0;

pub fn clip(u: f64) -> f64 { u / (1.0 + u * u).sqrt() }
pub fn clip_root(u: f64) -> f64 { (1.0 + u * u).sqrt() }

#[derive(Clone, Copy, Debug, Default)]
pub struct Compander {
    pub k: f64,
    pub env_in: f64,
    pub env_out: f64,
}

impl Compander {
    pub fn prepare(&mut self, rate: f64) { self.k = 1.0 - (-1.0 / (DETECTOR_SECONDS * rate)).exp(); }
    pub fn reset(&mut self) { self.env_in = 0.0; self.env_out = 0.0; }
    pub fn compress_gain(&mut self, x: f64) -> f64 {
        self.env_in += (x.abs() - self.env_in) * self.k;
        let floor_level = COMP_REF / (COMP_MAX_GAIN * COMP_MAX_GAIN);
        (COMP_REF / self.env_in.max(floor_level)).sqrt()
    }
    pub fn expand_gain(&mut self, z: f64) -> f64 {
        self.env_out += (z.abs() - self.env_out) * self.k;
        (self.env_out / COMP_REF).min(COMP_MAX_GAIN)
    }
}

#[derive(Clone, Copy, Debug)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Default for Biquad {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }
}

impl Biquad {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

#[derive(Clone, Copy, Debug)]
struct FirstOrder {
    b0: f64,
    b1: f64,
    a1: f64,
    z: f64,
}

impl Default for FirstOrder {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, a1: 0.0, z: 0.0 }
    }
}

impl FirstOrder {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z;
        self.z = self.b1 * x - self.a1 * y;
        y
    }
}

const HALF_TAPS: usize = 6;

#[derive(Clone, Copy, Debug, Default)]
struct Oversampler {
    in_: [f64; 16],
    mid: [f64; 16],
    side: [f64; 16],
    in_at: usize,
    mid_at: usize,
}

#[derive(Clone, Copy, Debug)]
struct Line {
    os: Oversampler,
    pre: FirstOrder,
    de: FirstOrder,
    aa1: Biquad,
    aa2: Biquad,
    rc1: Biquad,
    rc2: Biquad,
    last_clip_in: f64,
    last_clip_root: f64,
    loss: f64,
    loss_k: f64,
    dc: f64,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            os: Oversampler::default(),
            pre: FirstOrder::default(),
            de: FirstOrder::default(),
            aa1: Biquad::default(),
            aa2: Biquad::default(),
            rc1: Biquad::default(),
            rc2: Biquad::default(),
            last_clip_in: CLIP_BIAS,
            last_clip_root: clip_root(CLIP_BIAS),
            loss: 0.0,
            loss_k: 1.0,
            dc: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Targets {
    in_: f64,
    out: f64,
    dry: f64,
    wet: f64,
    cross: f64,
    mono: f64,
    noise: f64,
    base: f64,
    half: f64,
    inc: f64,
    offset: f64,
}

impl Default for Targets {
    fn default() -> Self {
        Self { in_: 1.0, out: 1.0, dry: 1.0, wet: 1.0, cross: 1.0, mono: 0.0, noise: 0.0, base: 0.0, half: 0.0, inc: 0.0, offset: 0.0 }
    }
}

pub const LINE_SIZE: usize = 4096;

pub struct Engine {
    rate: f64,
    smooth_k: f64,
    delay_k: f64,
    dc_k: f64,
    phase: f64,
    wet_latency: f64,
    oversample: bool,
    hb: [f64; HALF_TAPS],
    loss_chunk: i32,
    loss_count: i32,
    lines: [[f32; LINE_SIZE]; 2],
    write: usize,
    companders: [Compander; 2],
    st: [Line; 2],
    delays: [f64; 2],
    now: Targets,
    primed: bool,
    asleep: bool,
    lfo_held: bool,
    silent: i64,
    seed: u32,
    meter_in: f32,
    meter_out: f32,
    meter_line: f32,
    meter_comp: f32,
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
            smooth_k: 0.0,
            delay_k: 0.0,
            dc_k: 0.0,
            phase: 0.0,
            wet_latency: 0.0,
            oversample: true,
            hb: [0.0; HALF_TAPS],
            loss_chunk: 16,
            loss_count: 0,
            lines: [[0.0; LINE_SIZE]; 2],
            write: 0,
            companders: [Compander::default(); 2],
            st: [Line::default(); 2],
            delays: [0.0; 2],
            now: Targets::default(),
            primed: false,
            asleep: false,
            lfo_held: false,
            silent: 0,
            seed: 0x2545_f491,
            meter_in: 0.0,
            meter_out: 0.0,
            meter_line: 0.0,
            meter_comp: 0.0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
        self.smooth_k = 1.0 - (-1.0 / (SMOOTH_SECONDS * self.rate)).exp();
        self.delay_k = 1.0 - (-1.0 / (DELAY_SMOOTH_SECONDS * self.rate)).exp();
        for c in &mut self.companders {
            c.prepare(self.rate);
        }
        self.design_filters();
        self.dc_k = 1.0 - (-2.0 * PI * 8.0 / self.rate).exp();
        self.loss_chunk = ((self.rate / 3000.0).round() as i32).max(8);
        self.reset();
    }

    pub fn reset(&mut self) {
        for l in &mut self.lines {
            l.fill(0.0);
        }
        self.write = 0;
        self.phase = 0.0;
        for c in &mut self.companders {
            c.reset();
        }
        for s in &mut self.st {
            Self::clear_line(s);
        }
        self.seed = 0x2545_f491;
        self.primed = false;
        self.loss_count = 0;
        self.silent = 0;
        self.asleep = false;
        self.meter_in = 0.0;
        self.meter_out = 0.0;
        self.meter_line = 0.0;
        self.meter_comp = 0.0;
    }

    pub fn tail_samples(&self) -> i32 { ((0.4 + 0.012) * self.rate).round() as i32 }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32; COUNT]) {
        let m = MODES[mode_of(p[MODE]) as usize];
        let target = Targets {
            in_: 10.0f64.powf(input_db(p[INPUT]) / 20.0),
            out: 10.0f64.powf(output_db(p[OUTPUT]) / 20.0),
            dry: dry_gain(p[MIX]),
            wet: wet_gain(p[MIX]),
            cross: p[CROSS].clamp(0.0, 1.0) as f64,
            mono: if mono_input(p[INPUT_MODE]) { 1.0 } else { 0.0 },
            noise: noise_rms(p[NOISE]) * 1.7320508075688772,
            base: m.base_ms * 1.0e-3 * self.rate,
            half: 0.5 * m.sweep_ms * 1.0e-3 * self.rate,
            inc: m.rate_hz / self.rate,
            offset: offset_ms(&m) * 1.0e-3 * self.rate,
        };
        if !self.primed {
            self.now = target;
            self.primed = true;
        }

        let mut quiet = true;
        for i in 0..n {
            if !(l[i] == 0.0 && r[i] == 0.0) {
                quiet = false;
                break;
            }
        }
        if quiet {
            self.silent += n as i64;
            if self.asleep || self.silent > self.tail_samples() as i64 {
                if !self.asleep {
                    self.sleep();
                }
                self.phase = (self.phase + self.now.inc * n as f64) % 1.0;
                self.now = target;
                self.meter_in = 0.0;
                self.meter_out = 0.0;
                self.meter_line = 0.0;
                self.meter_comp = 0.0;
                return;
            }
        } else {
            self.silent = 0;
            self.asleep = false;
        }

        let mut peak_in = 0.0f32;
        let mut peak_out = 0.0f32;
        let mut peak_line = 0.0f32;
        let mut comp_db = 0.0f64;
        for i in 0..n {
            self.now.in_ += (target.in_ - self.now.in_) * self.smooth_k;
            self.now.out += (target.out - self.now.out) * self.smooth_k;
            self.now.dry += (target.dry - self.now.dry) * self.smooth_k;
            self.now.wet += (target.wet - self.now.wet) * self.smooth_k;
            self.now.cross += (target.cross - self.now.cross) * self.smooth_k;
            self.now.mono += (target.mono - self.now.mono) * self.smooth_k;
            self.now.noise += (target.noise - self.now.noise) * self.smooth_k;
            self.now.base += (target.base - self.now.base) * self.delay_k;
            self.now.half += (target.half - self.now.half) * self.delay_k;
            self.now.offset += (target.offset - self.now.offset) * self.delay_k;
            self.now.inc += (target.inc - self.now.inc) * self.delay_k;

            let xl = l[i] as f64;
            let xr = r[i] as f64;
            let mid = 0.5 * (xl + xr);
            let dry_l = xl + (mid - xl) * self.now.mono;
            let dry_r = xr + (mid - xr) * self.now.mono;
            peak_in = peak_in.max((dry_l.abs().max(dry_r.abs()) * self.now.in_) as f32);

            if !self.lfo_held {
                self.phase += self.now.inc;
            }
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            let tri = if self.phase < 0.5 { 4.0 * self.phase - 1.0 } else { 3.0 - 4.0 * self.phase };
            self.delays[0] = self.now.base + self.now.offset + self.now.half * tri;
            self.delays[1] = self.now.base - self.now.offset - self.now.half * tri;

            self.loss_count -= 1;
            if self.loss_count <= 0 {
                self.loss_count = self.loss_chunk;
                self.update_loss();
            }

            let mut wet_out = [0.0f64; 2];
            let feed = [dry_l * self.now.in_, dry_r * self.now.in_];
            for k in 0..2 {
                let g = self.companders[k].compress_gain(feed[k]);
                if k == 0 {
                    comp_db = g;
                }
                let mut u = feed[k] * g;
                u = self.st[k].pre.run(u);
                u = self.st[k].aa1.run(u);
                u = self.st[k].aa2.run(u);
                peak_line = peak_line.max(u.abs() as f32);
                let y = if self.oversample { self.saturate2x(k, u) } else { Self::saturate(&mut self.st[k], u) };
                self.lines[k][self.write] = y as f32;
                let mut z = self.read(k, self.delays[k] - self.wet_latency);
                self.st[k].loss += (z - self.st[k].loss) * self.st[k].loss_k;
                z = self.st[k].loss;
                if self.companders[k].env_in > SILENT_FLOOR && self.now.noise > 0.0 {
                    z += self.now.noise * self.next_noise();
                }
                z = self.st[k].rc1.run(z);
                z = self.st[k].rc2.run(z);
                z = self.st[k].de.run(z);
                z *= self.companders[k].expand_gain(z);
                self.st[k].dc += (z - self.st[k].dc) * self.dc_k;
                wet_out[k] = (z - self.st[k].dc) / self.now.in_;
            }
            self.write = (self.write + 1) & (LINE_SIZE - 1);

            let wet = self.now.wet / (1.0 + self.now.cross);
            let out_l = (dry_l * self.now.dry + wet * (wet_out[0] - self.now.cross * wet_out[1])) * self.now.out;
            let out_r = (dry_r * self.now.dry + wet * (wet_out[1] - self.now.cross * wet_out[0])) * self.now.out;
            l[i] = out_l as f32;
            r[i] = out_r as f32;
            peak_out = peak_out.max(l[i].abs().max(r[i].abs()));
        }
        self.flush_denormals();
        self.meter_in = peak_in;
        self.meter_out = peak_out;
        self.meter_line = peak_line;
        self.meter_comp = (20.0 * comp_db.max(1.0e-6).log10()) as f32;
    }

    pub fn input_peak(&self) -> f32 { self.meter_in }
    pub fn output_peak(&self) -> f32 { self.meter_out }
    pub fn compander_db(&self) -> f32 { self.meter_comp }
    pub fn line_peak(&self) -> f32 { self.meter_line }
    pub fn delay_samples(&self, line: i32) -> f64 { self.delays[line.clamp(0, 1) as usize] }
    pub fn lfo_phase(&self) -> f64 { self.phase }
    pub fn sleeping(&self) -> bool { self.asleep }
    pub fn hold_lfo(&mut self, hold: bool) { self.lfo_held = hold; }

    fn bias_out() -> f64 { clip(CLIP_BIAS) }

    fn design_filters(&mut self) {
        {
            let beta = 7.0;
            let i0 = |x: f64| {
                let mut sum = 1.0;
                let mut term = 1.0;
                for k in 1..40 {
                    let q = x / (2.0 * k as f64);
                    term *= q * q;
                    sum += term;
                }
                sum
            };
            let half = 2 * HALF_TAPS - 1;
            for j in 0..HALF_TAPS {
                let m = 2 * j + 1;
                let rr = m as f64 / (half + 1) as f64;
                let w = i0(beta * (1.0 - rr * rr).max(0.0).sqrt()) / i0(beta);
                self.hb[j] = (PI * m as f64 / 2.0).sin() / (PI * m as f64) * w;
            }
            let sum: f64 = self.hb.iter().sum();
            for h in &mut self.hb {
                *h *= 0.25 / sum;
            }
            self.oversample = self.rate < 80000.0;
            self.wet_latency = if self.oversample { 2.0 * HALF_TAPS as f64 } else { 0.0 };
        }
        let warp = |hz: f64, rate: f64| 2.0 * rate * (PI * hz.min(0.45 * rate) / rate).tan();
        let k = 2.0 * self.rate;
        let w1 = warp(EMPHASIS_LOW_HZ, self.rate);
        let w2 = warp(EMPHASIS_HIGH_HZ, self.rate);
        let g = w2 / w1;
        let mut pre = FirstOrder::default();
        pre.b0 = g * (k + w1) / (k + w2);
        pre.b1 = g * (w1 - k) / (k + w2);
        pre.a1 = (w2 - k) / (k + w2);
        let mut de = FirstOrder::default();
        de.b0 = 1.0 / pre.b0;
        de.b1 = pre.a1 / pre.b0;
        de.a1 = pre.b1 / pre.b0;
        let fc = FILTER_HZ.min(0.42 * self.rate);
        let lp = |q: f64| {
            let w = 2.0 * PI * fc / self.rate;
            let cw = w.cos();
            let al = w.sin() / (2.0 * q);
            let a0 = 1.0 + al;
            Biquad {
                b0: (1.0 - cw) * 0.5 / a0,
                b1: (1.0 - cw) / a0,
                b2: (1.0 - cw) * 0.5 / a0,
                a1: -2.0 * cw / a0,
                a2: (1.0 - al) / a0,
                z1: 0.0,
                z2: 0.0,
            }
        };
        for s in &mut self.st {
            s.pre = pre;
            s.de = de;
            s.aa1 = lp(0.54119610014619698);
            s.rc1 = s.aa1;
            s.aa2 = lp(1.3065629648763766);
            s.rc2 = s.aa2;
        }
    }

    fn saturate(s: &mut Line, u: f64) -> f64 {
        let v = u * (1.0 / CLIP_HEADROOM) + CLIP_BIAS;
        let root = clip_root(v);
        let y = ((v + s.last_clip_in) / (root + s.last_clip_root) - Self::bias_out()) * CLIP_HEADROOM;
        s.last_clip_in = v;
        s.last_clip_root = root;
        y
    }

    fn saturate2x(&mut self, k: usize, u: f64) -> f64 {
        let in_at = self.st[k].os.in_at;
        self.st[k].os.in_[in_at] = u;
        let x = |o: &Oversampler, back: usize| o.in_[(o.in_at + 16 - back) & 15];
        let mut odd = 0.0;
        for j in 0..HALF_TAPS {
            odd += self.hb[j] * (x(&self.st[k].os, HALF_TAPS + j) + x(&self.st[k].os, HALF_TAPS - 1 - j));
        }
        let even = x(&self.st[k].os, HALF_TAPS);
        self.st[k].os.in_at = (self.st[k].os.in_at + 1) & 15;
        let y0 = Self::saturate(&mut self.st[k], even);
        let y1 = Self::saturate(&mut self.st[k], 2.0 * odd);
        let mid_at = self.st[k].os.mid_at;
        self.st[k].os.mid[mid_at] = y0;
        self.st[k].os.side[mid_at] = y1;
        let m = |o: &Oversampler, back: usize| o.mid[(o.mid_at + 16 - back) & 15];
        let sd = |o: &Oversampler, back: usize| o.side[(o.mid_at + 16 - back) & 15];
        let mut out = 0.5 * m(&self.st[k].os, HALF_TAPS);
        for j in 0..HALF_TAPS {
            out += self.hb[j] * (sd(&self.st[k].os, HALF_TAPS + 1 + j) + sd(&self.st[k].os, HALF_TAPS - j));
        }
        self.st[k].os.mid_at = (self.st[k].os.mid_at + 1) & 15;
        out
    }

    fn update_loss(&mut self) {
        for k in 0..2 {
            let seconds = self.delays[k].max(1.0) / self.rate;
            let fc = (BBD_STAGES as f64 / (2.0 * seconds) / CLOCK_LOSS_DIVIDER).min(0.45 * self.rate);
            self.st[k].loss_k = 1.0 - (-2.0 * PI * fc / self.rate).exp();
        }
    }

    fn read(&self, k: usize, d: f64) -> f64 {
        let d = d.clamp(1.0, LINE_SIZE as f64 - 4.0);
        let whole = d as i64;
        let t = d - whole as f64;
        let b = &self.lines[k];
        let at = |back: i64| b[(self.write as i64 - back).rem_euclid(LINE_SIZE as i64) as usize] as f64;
        let ym1 = at(whole - 1);
        let y0 = at(whole);
        let y1 = at(whole + 1);
        let y2 = at(whole + 2);
        let c1 = 0.5 * (y1 - ym1);
        let c2 = ym1 - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
        let c3 = 0.5 * (y2 - ym1) + 1.5 * (y0 - y1);
        ((c3 * t + c2) * t + c1) * t + y0
    }

    fn next_noise(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f64 * (2.0 / 4294967296.0) - 1.0
    }

    fn flush_denormals(&mut self) {
        for s in &mut self.st {
            for b in [&mut s.aa1, &mut s.aa2, &mut s.rc1, &mut s.rc2] {
                if b.z1.abs() < 1.0e-30 {
                    b.z1 = 0.0;
                }
                if b.z2.abs() < 1.0e-30 {
                    b.z2 = 0.0;
                }
            }
            if s.pre.z.abs() < 1.0e-30 {
                s.pre.z = 0.0;
            }
            if s.de.z.abs() < 1.0e-30 {
                s.de.z = 0.0;
            }
            if s.loss.abs() < 1.0e-30 {
                s.loss = 0.0;
            }
            if s.dc.abs() < 1.0e-30 {
                s.dc = 0.0;
            }
        }
        for c in &mut self.companders {
            if c.env_in.abs() < 1.0e-30 {
                c.env_in = 0.0;
            }
            if c.env_out.abs() < 1.0e-30 {
                c.env_out = 0.0;
            }
        }
    }

    fn clear_line(s: &mut Line) {
        for b in [&mut s.aa1, &mut s.aa2, &mut s.rc1, &mut s.rc2] {
            b.z1 = 0.0;
            b.z2 = 0.0;
        }
        s.pre.z = 0.0;
        s.de.z = 0.0;
        s.loss = 0.0;
        s.dc = 0.0;
        s.last_clip_in = CLIP_BIAS;
        s.last_clip_root = clip_root(CLIP_BIAS);
        s.os = Oversampler::default();
    }

    fn sleep(&mut self) {
        for line in &mut self.lines {
            line.fill(0.0);
        }
        for s in &mut self.st {
            Self::clear_line(s);
        }
        for c in &mut self.companders {
            c.reset();
        }
        self.asleep = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knob_laws_and_modes() {
        assert_eq!(mode_of(0.0), 0);
        assert_eq!(mode_of(1.0), 6);
        assert_eq!(MODES[6].name, "3+4");
        assert_eq!(input_db(1.0), 24.0);
        assert_eq!(output_db(0.5), 0.0);
        assert_eq!(dry_gain(0.5), 1.0);
        assert_eq!(wet_gain(0.25), 0.5);
        assert_eq!(dry_gain(1.0), 0.0);
        assert_eq!(noise_rms(0.5), 0.0025);
    }

    #[test]
    fn compander_round_trips_in_steady_state() {
        let mut c = Compander::default();
        c.prepare(48000.0);
        // settle on a steady level, then compress and expand
        for _ in 0..100000 {
            c.compress_gain(0.2);
        }
        let g = c.compress_gain(0.2);
        let y = 0.2 * g;
        let mut e = 0.0;
        for _ in 0..100000 {
            e = c.expand_gain(y);
        }
        assert!((y * e - 0.2).abs() < 1e-3, "{}", y * e);
    }

    #[test]
    fn engine_runs_and_is_stable() {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let mut p = [0.0f32; COUNT];
        p[MIX] = 0.5;
        p[CROSS] = 1.0;
        p[INPUT] = 0.5;
        p[OUTPUT] = 0.5;
        p[NOISE] = 0.3;
        let n = 8192;
        let mut l: Vec<f32> = (0..n).map(|i| (i as f32 * 0.04).sin() * 0.4).collect();
        let mut r: Vec<f32> = (0..n).map(|i| (i as f32 * 0.02).cos() * 0.4).collect();
        e.process(&mut l, &mut r, n, &p);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert!(e.meter_out >= 0.0);
        // silence sleeps after the tail
        let mut zl = vec![0.0f32; 48000];
        let mut zr = vec![0.0f32; 48000];
        e.process(&mut zl, &mut zr, 48000, &p);
        assert!(e.sleeping());
    }
}
