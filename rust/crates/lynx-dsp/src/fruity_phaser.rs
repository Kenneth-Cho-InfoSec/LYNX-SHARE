//! Port of `src/core/FruityPhaser.{h,cpp}`: FL Studio's Fruity Phaser as a LYNX mixer effect.
//!
//! FL's saved state is only its nine controls, which become the slot parameters
//! (value = raw / max) so the LYNX editor and automation can change them. Single-precision
//! arithmetic follows the order FL's plugin performs it; coefficients FL computes in double
//! are computed in double here too.

use std::any::Any;
use std::sync::OnceLock;

use crate::effects::{Effect, EffectParams};

pub const PARAMS: usize = 9;
pub const MAX_STAGES: usize = 23;
pub type State = [i32; PARAMS];
pub const DEFAULTS: State = [2500, 100, 800, 0, 512, 7, 400, 512, 4000];
pub const RAW_MAX: State = [5000, 1000, 1000, 1024, 1024, 22, 1000, 1024, 5000];

fn raw_from(v01: f32, hi: i32) -> i32 {
    ((v01 as f64).clamp(0.0, 1.0) * hi as f64).round() as i32
}

fn norm(raw: i32, hi: i32) -> f32 {
    ((raw as f64 / hi as f64).clamp(0.0, 1.0)) as f32
}

fn round_even(x: f64) -> i32 {
    x.round_ties_even() as i32
}

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// The LFO: a raised sine of 4096 entries, its slopes and the fractional-position table.
struct Tables {
    sine: [f32; 4096],
    slope: [f32; 4096],
    frac: [f32; 4096],
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut sine = [0.0f32; 4096];
        let mut slope = [0.0f32; 4096];
        let mut frac = [0.0f32; 4096];
        for i in 0..4096 {
            frac[i] = (i as f64 / 4096.0) as f32;
            let phase = (i as f64 / 4096.0) * 6.283185307;
            sine[i] = ((phase.sin() + 1.0) * 0.5) as f32;
        }
        for i in 0..4095 {
            slope[i] = sine[i + 1] - sine[i];
        }
        slope[4095] = sine[0] - sine[4095];
        Tables { sine, slope, frac }
    })
}

/// LFO rate in Hz of a sweep control (0..1) in the small (`false`) or large (`true`) range.
pub fn sweep_hz(sweep01: f32, large: bool) -> f32 {
    let a = ((sweep01 * 4.0f32) as f64).exp();
    let b = 4.0f64.exp();
    (((a - 1.0) / (b - 1.0)) * (if large { 10.0 } else { 2.0 })) as f32
}

pub fn sweep_text(sweep01: f32, large: bool) -> String {
    format!("{:.3} Hz", sweep_hz(norm(raw_from(sweep01, RAW_MAX[0]), RAW_MAX[0]), large) as f64)
}

/// FL's saved state: i32 version (1; FL reads only versions below 2), then nine i32 controls.
pub fn parse(state: &[u8]) -> Option<State> {
    if state.len() < 4 + 4 * PARAMS || i32_at(state, 0) >= 2 {
        return None;
    }
    let mut s = [0i32; PARAMS];
    for i in 0..PARAMS {
        s[i] = i32_at(state, 4 + 4 * i);
    }
    Some(s)
}

pub fn serialize(s: &State) -> Vec<u8> {
    let mut out = vec![0u8; 4 + 4 * PARAMS];
    out[0..4].copy_from_slice(&1i32.to_le_bytes());
    for i in 0..PARAMS {
        out[4 + 4 * i..8 + 4 * i].copy_from_slice(&s[i].to_le_bytes());
    }
    out
}

pub fn to_params(s: &State, p: &mut [f32]) {
    for i in 0..PARAMS.min(p.len()) {
        p[i] = norm(s[i], RAW_MAX[i]);
    }
}

pub fn from_params(p: &[f32]) -> State {
    let mut s = [0i32; PARAMS];
    for i in 0..PARAMS {
        s[i] = raw_from(p.get(i).copied().unwrap_or(0.0), RAW_MAX[i]);
    }
    s
}

pub fn param_name(param: i32) -> &'static str {
    const NAMES: [&str; PARAMS] = [
        "Sweep freq.",
        "Min depth",
        "Max depth",
        "Freq. range",
        "Stereo",
        "Stages",
        "Feedback",
        "Dry-wet",
        "Out gain",
    ];
    if param >= 0 && (param as usize) < PARAMS {
        NAMES[param as usize]
    } else {
        ""
    }
}

pub fn param_text(param: i32, value01: f32) -> String {
    let p = param.clamp(0, PARAMS as i32 - 1) as usize;
    let raw = raw_from(value01, RAW_MAX[p]);
    let x = norm(raw, RAW_MAX[p]);
    match p {
        0 => sweep_text(x, false), // the small range
        3 => {
            if x > 0.5f32 {
                "large".to_string()
            } else {
                "small".to_string()
            }
        }
        4 => format!("{:.0}°", x as f64 * 180.0),
        5 => format!("{}", (raw + 1).clamp(3, MAX_STAGES as i32)),
        7 => format!("{}% wet", 100 - ((x * 100.0f32) as f64).round_ties_even() as i32),
        8 => {
            let g = x as f64 * 2.0;
            if g <= 0.0 {
                "-inf dB".to_string()
            } else {
                format!("{:+.1} dB", 20.0 * g.log10())
            }
        }
        _ => format!("{}%", (100.0 * x as f64).round() as i32),
    }
}

/// The plugin object: FL's control changes, sample rate, reset and the render (interleaved stereo).
#[derive(Clone)]
pub struct Engine {
    raw: State,
    v: [f32; PARAMS],
    rate: f32,  // LFO rate (Hz)
    scale: f32, // phase units per Hz and sample: (4096 / fs) * 4096
    stages: usize,
    // all-pass states: each stage's last output and the last input of the first stage (left, right)
    out_l: [f32; MAX_STAGES],
    in_l: [f32; MAX_STAGES],
    out_r: [f32; MAX_STAGES],
    in_r: [f32; MAX_STAGES],
    last_l: f32,
    last_r: f32,
    phase_l: i32,
    phase_r: i32,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            raw: DEFAULTS,
            v: [0.0; PARAMS],
            rate: 0.0,
            scale: 0.0,
            stages: 8,
            out_l: [0.0; MAX_STAGES],
            in_l: [0.0; MAX_STAGES],
            out_r: [0.0; MAX_STAGES],
            in_r: [0.0; MAX_STAGES],
            last_l: 0.0,
            last_r: 0.0,
            phase_l: 0,
            phase_r: 0,
        };
        e.set_rate(44100);
        e.load(&DEFAULTS);
        e.reset();
        e
    }

    fn stereo_offset(&self) -> i32 {
        round_even(self.v[4] as f64 * 8388608.0)
    }

    fn set_one(&mut self, i: usize, value: i32) {
        self.raw[i] = value;
        self.v[i] = ((value as f64 * (1.0 / RAW_MAX[i] as f64)).clamp(0.0, 1.0)) as f32;
        if i == 0 {
            self.rate = sweep_hz(self.v[0], self.v[3] as f64 > 0.5);
        } else if i == 3 {
            let raw0 = self.raw[0];
            self.set_one(0, raw0);
        } else if i == 5 {
            self.stages = (value + 1).clamp(3, MAX_STAGES as i32) as usize;
        }
    }

    fn lfo(&self, phase: i32) -> f32 {
        let t = tables();
        let u = phase as u32;
        let k = ((u >> 12) & 4095) as usize;
        t.sine[k] + t.frac[(u & 4095) as usize] * t.slope[k]
    }

    // a cascade of first-order all-passes y = c*(x - y1) + x1
    fn chain(out: &mut [f32; MAX_STAGES], in0: &mut [f32; MAX_STAGES], x: f32, c: f32, stages: usize) {
        let mut prev = out[0];
        out[0] = c * (x - out[0]) + in0[0];
        in0[0] = x;
        for k in 1..stages {
            let old = out[k];
            out[k] = c * (out[k - 1] - old) + prev;
            prev = old;
        }
    }

    pub fn set_rate(&mut self, sample_rate: i32) {
        self.scale = ((4096.0 / (sample_rate.max(1) as f32 as f64)) * 4096.0) as f32;
    }

    pub fn set_param(&mut self, index: i32, raw: i32) {
        if index >= 0 && (index as usize) < PARAMS {
            self.set_one(index as usize, raw);
        }
    }

    /// Every control in order, like FL's state load.
    pub fn load(&mut self, s: &State) {
        for i in 0..PARAMS {
            self.set_one(i, s[i]);
        }
    }

    /// All-pass states and LFO phases cleared.
    pub fn reset(&mut self) {
        self.out_l.fill(0.0);
        self.in_l.fill(0.0);
        self.out_r.fill(0.0);
        self.in_r.fill(0.0);
        self.last_l = 0.0;
        self.last_r = 0.0;
        self.phase_l = 0;
        self.phase_r = self.phase_l.wrapping_add(self.stereo_offset());
    }

    pub fn param(&self, index: i32) -> i32 {
        if index >= 0 && (index as usize) < PARAMS {
            self.raw[index as usize]
        } else {
            0
        }
    }

    /// One FL render call (the right LFO is re-aligned to the left one at its start);
    /// `io` is interleaved stereo, `n` frames. In may equal out (in-place).
    pub fn render(&mut self, io: &mut [f32], n: usize) {
        let fb = (self.v[6] as f64 * 0.99) as f32;
        let gain = ((self.v[8] as f64 * 2.0)
            * ((1.0f32 - self.v[6] * self.v[6]) as f64).sqrt()) as f32;
        let min_depth = self.v[1];
        let range = self.v[2] - self.v[1];
        let dry_wet = self.v[7];
        let inc = round_even(self.rate as f64 * self.scale as f64);
        self.phase_r = self.phase_l.wrapping_add(self.stereo_offset());

        for i in 0..n {
            let l = io[2 * i];
            let r = io[2 * i + 1];
            let cl = -min_depth - self.lfo(self.phase_l) * range;
            self.phase_l = self.phase_l.wrapping_add(inc);
            let cr = -min_depth - self.lfo(self.phase_r) * range;
            self.phase_r = self.phase_r.wrapping_add(inc);
            let xl = l + self.last_l * fb;
            let xr = r + self.last_r * fb;
            Self::chain(&mut self.out_l, &mut self.in_l, xl, cl, self.stages);
            Self::chain(&mut self.out_r, &mut self.in_r, xr, cr, self.stages);
            self.last_l = self.out_l[self.stages - 1];
            self.last_r = self.out_r[self.stages - 1];
            io[2 * i] = (dry_wet * (l - self.last_l) + self.last_l) * gain;
            io[2 * i + 1] = (dry_wet * (r - self.last_r) + self.last_r) * gain;
        }
    }
}

/// The `Effect` wrapper (`phaserfx::make()` in C++).
pub struct PhaserEffect {
    engine: Engine,
    buf: [f32; 1024],
}

impl Default for PhaserEffect {
    fn default() -> Self {
        Self::new()
    }
}

impl PhaserEffect {
    pub fn new() -> Self {
        Self { engine: Engine::new(), buf: [0.0; 1024] }
    }
}

pub fn make() -> PhaserEffect {
    PhaserEffect::new()
}

impl Effect for PhaserEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.engine.set_rate(sample_rate.round() as i32);
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = from_params(params);
        for i in 0..PARAMS {
            if s[i] != self.engine.param(i as i32) {
                self.engine.set_param(i as i32, s[i]);
            }
        }
        let mut o = 0;
        while o < n {
            let m = 512.min(n - o);
            for i in 0..m {
                self.buf[2 * i] = left[o + i];
                self.buf[2 * i + 1] = right[o + i];
            }
            self.engine.render(&mut self.buf[..2 * m], m);
            for i in 0..m {
                left[o + i] = self.buf[2 * i];
                right[o + i] = self.buf[2 * i + 1];
            }
            o += m;
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_signal() -> Vec<f32> {
        let mut v = vec![0.0f32; 8192];
        for n in 0..4096 {
            v[2 * n] = (((n * 37) % 200) as f32 - 100.0) / 60.0;
            v[2 * n + 1] = (((n * 53) % 170) as f32 - 85.0) / 70.0;
        }
        v
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() <= 2.0e-5f32 * b.abs().max(1.0)
    }

    // Goldens from tests.cpp `fruity_phaser_engine` (FL DLL, 512-frame calls).
    fn phase(s: State, fs: i32, gold: &[(usize, f32, f32)]) {
        let inp = test_signal();
        let mut e = Engine::new();
        e.set_rate(fs);
        e.load(&s);
        e.reset();
        let mut io = inp.clone();
        for o in (0..4096).step_by(512) {
            e.render(&mut io[2 * o..2 * o + 1024], 512);
        }
        for &(i, l, r) in gold {
            assert!(close(io[2 * i], l), "frame {i} L: {} vs {l}", io[2 * i]);
            assert!(close(io[2 * i + 1], r), "frame {i} R: {} vs {r}", io[2 * i + 1]);
        }
    }

    #[test]
    fn engine_goldens() {
        phase(
            [2500, 100, 800, 0, 512, 7, 400, 512, 4000],
            44100,
            &[
                (100, 0.243106663, -1.63760519),
                (1000, -2.36990547, 0.841273248),
                (2047, 1.21970272, -1.66379488),
                (3000, -2.80603957, -1.03600585),
                (4095, 1.80225599, 0.845855355),
            ],
        );
        phase(
            [417, 995, 1000, 0, 1024, 3, 705, 0, 2943],
            48000,
            &[
                (100, -0.360522032, -0.0510774851),
                (1000, -0.788047731, 0.324495822),
                (2047, 0.304549545, 0.0850031748),
                (3000, -0.79305625, 0.114482567),
                (4095, -0.67624253, -0.0348635167),
            ],
        );
        phase(
            [2448, 510, 417, 1024, 1024, 16, 508, 0, 2500],
            44100,
            &[
                (100, 1.66273713, -0.0830700323),
                (1000, -1.47920549, -0.0849421024),
                (2047, -0.157817751, -1.06916845),
                (3000, -0.703828216, -0.0190049056),
                (4095, 0.768234849, -0.965515852),
            ],
        );
        phase(
            [5000, 0, 1000, 700, 0, 22, 950, 300, 5000],
            44100,
            &[
                (100, 0.0809119642, -0.521223426),
                (1000, 1.07321298, 0.681761861),
                (2047, 0.790922821, -0.205452889),
                (3000, -1.91779351, 0.599423349),
                (4095, -1.18747222, 1.03711367),
            ],
        );
    }

    #[test]
    fn controls_and_texts() {
        assert!((sweep_hz(0.5, false) - 0.238405839).abs() < 1.0e-6);
        assert!((sweep_hz(1.0, true) - 10.0).abs() < 1.0e-5);
        assert_eq!(sweep_text(1.0, true), "10.000 Hz");
        assert_eq!(param_text(5, 11.0f32 / 22.0), "12");
        assert_eq!(param_text(5, 0.0), "3");
        assert_eq!(param_text(7, 0.0), "100% wet");
        assert_eq!(param_text(8, 0.5), "+0.0 dB");
        assert_eq!(param_text(3, 0.0), "small");
        assert_eq!(param_text(3, 1.0), "large");
        assert_eq!(param_text(4, 0.5), "90°");
        assert_eq!(param_text(8, 0.0), "-inf dB");
        assert_eq!(param_text(1, 0.5), "50%");
        assert_eq!(param_name(0), "Sweep freq.");
        assert_eq!(param_name(8), "Out gain");
        assert_eq!(param_name(9), "");
        assert_eq!(param_name(-1), "");
    }

    #[test]
    fn state_round_trip_and_version_rejection() {
        let ouch: State = [417, 995, 1000, 0, 1024, 3, 705, 0, 2943];
        let bytes = serialize(&ouch);
        assert_eq!(parse(&bytes), Some(ouch));
        let mut p = [0.0f32; PARAMS];
        to_params(&ouch, &mut p);
        assert_eq!(from_params(&p), ouch);
        assert_eq!(parse(&bytes[..20]), None);
        let mut v2 = bytes.clone();
        v2[0] = 2; // FL reads only versions below 2
        assert_eq!(parse(&v2), None);
    }

    #[test]
    fn effect_wrapper_matches_engine_golden() {
        let ouch: State = [417, 995, 1000, 0, 1024, 3, 705, 0, 2943];
        let inp = test_signal();
        let mut l: Vec<f32> = (0..4096).map(|n| inp[2 * n]).collect();
        let mut r: Vec<f32> = (0..4096).map(|n| inp[2 * n + 1]).collect();
        let mut params: EffectParams = [0.0; 192];
        to_params(&ouch, &mut params[..PARAMS]);
        let mut fx = make();
        fx.prepare(48000.0);
        fx.process(&mut l, &mut r, 4096, &params, 120.0);
        assert!(close(l[1000], -0.788047731));
        assert!(close(r[4095], -0.0348635167));
    }

    #[test]
    fn reset_restores_determinism() {
        let inp = test_signal();
        let mut e = Engine::new();
        e.load(&DEFAULTS);
        e.reset();
        let mut a = inp.clone();
        e.render(&mut a, 4096);
        e.reset();
        let mut b = inp;
        e.render(&mut b, 4096);
        assert_eq!(a, b);
        assert_eq!(e.param(0), DEFAULTS[0]);
        assert_eq!(e.param(9), 0);
        assert_eq!(e.param(-1), 0);
    }
}
