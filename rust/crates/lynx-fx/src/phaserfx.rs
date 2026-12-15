//! Port of `src/core/FruityPhaser.cpp` (FL's Fruity Phaser): the control texts,
//! the saved state, and the audio engine (LFO, all-pass cascade, feedback).

use std::any::Any;
use std::sync::OnceLock;

use lynx_dsp::effects::{Effect, EffectParams};

pub const PARAMS: usize = 9;
pub const MAX_STAGES: i32 = 23;
pub const DEFAULT_RAW: [i32; PARAMS] = [2500, 100, 800, 0, 512, 7, 400, 512, 4000];
pub const RAW_MAX: [i32; PARAMS] = [5000, 1000, 1000, 1024, 1024, 22, 1000, 1024, 5000];

/// FL's saved state: nine raw controls.
pub type State = [i32; PARAMS];

const PARAM_NAMES: [&str; PARAMS] = [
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

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// FL's saved state: i32 version (1; FL reads only versions below 2), then nine i32 controls.
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 4 * PARAMS || i32_at(d, 0) >= 2 {
        return None;
    }
    let mut s = [0i32; PARAMS];
    for k in 0..PARAMS {
        s[k] = i32_at(d, 4 + 4 * k);
    }
    Some(s)
}

pub fn serialize(s: &State) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 4 * PARAMS);
    out.extend_from_slice(&1i32.to_le_bytes());
    for v in s {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub fn to_params(s: &State, p: &mut [f32]) {
    for k in 0..PARAMS {
        p[k] = norm(s[k], RAW_MAX[k]);
    }
}

pub fn from_params(p: &[f32]) -> State {
    let mut s = [0i32; PARAMS];
    for k in 0..PARAMS {
        s[k] = raw_from(p[k], RAW_MAX[k]);
    }
    s
}

pub fn param_name(param: i32) -> &'static str {
    if param >= 0 && param < PARAMS as i32 {
        PARAM_NAMES[param as usize]
    } else {
        ""
    }
}

fn raw_from(v: f32, hi: i32) -> i32 {
    (v.clamp(0.0, 1.0) as f64 * hi as f64).round() as i32
}

fn norm(raw: i32, hi: i32) -> f32 {
    (raw as f64 / hi as f64).clamp(0.0, 1.0) as f32
}

/// LFO rate in Hz of a sweep control, in the small or large frequency range.
pub fn sweep_hz(sweep01: f32, large: bool) -> f32 {
    let a = ((sweep01 * 4.0) as f64).exp();
    let b = 4.0f64.exp();
    (((a - 1.0) / (b - 1.0)) * if large { 10.0 } else { 2.0 }) as f32
}

pub fn sweep_text(sweep01: f32, large: bool) -> String {
    let raw = raw_from(sweep01, RAW_MAX[0]);
    format!("{:.3} Hz", sweep_hz(norm(raw, RAW_MAX[0]), large) as f64)
}

/// The C++ `phaserfx::paramText`.
pub fn param_text(param: i32, value01: f32) -> String {
    let p = param.clamp(0, PARAMS as i32 - 1) as usize;
    let raw = raw_from(value01, RAW_MAX[p]);
    let x = norm(raw, RAW_MAX[p]);
    match p {
        0 => sweep_text(x, false),
        3 => if x > 0.5 { "large".into() } else { "small".into() },
        4 => format!("{:.0}°", x as f64 * 180.0),
        5 => format!("{}", (raw + 1).clamp(3, MAX_STAGES)),
        7 => format!("{}% wet", 100 - ((x * 100.0) as f64).round_ties_even() as i32),
        8 => {
            let g = x as f64 * 2.0;
            if g <= 0.0 { "-inf dB".into() } else { format!("{:+.1} dB", 20.0 * g.log10()) }
        }
        _ => format!("{}%", (100.0 * x as f64).round() as i32),
    }
}

// ------------------------------------------------------------------------------------------------ engine

const TABLE: usize = 4096;

struct Tables {
    sine: [f32; TABLE],
    slope: [f32; TABLE],
    frac: [f32; TABLE],
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = Tables { sine: [0.0; TABLE], slope: [0.0; TABLE], frac: [0.0; TABLE] };
        for i in 0..TABLE {
            t.frac[i] = (i as f64 / 4096.0) as f32;
            t.sine[i] = ((((i as f64 / 4096.0) * 6.283185307).sin() + 1.0) * 0.5) as f32;
        }
        for i in 0..TABLE - 1 {
            t.slope[i] = t.sine[i + 1] - t.sine[i];
        }
        t.slope[TABLE - 1] = t.sine[0] - t.sine[TABLE - 1];
        t
    })
}

fn wrap_add(a: i32, b: i32) -> i32 {
    a.wrapping_add(b)
}

fn chain(out: &mut [f32; MAX_STAGES as usize], in0: &mut [f32; MAX_STAGES as usize], stages: i32, x: f32, c: f32) {
    let mut prev = out[0];
    out[0] = c * (x - out[0]) + in0[0];
    in0[0] = x;
    for k in 1..stages as usize {
        let old = out[k];
        out[k] = c * (out[k - 1] - old) + prev;
        prev = old;
    }
}

/// FL's Fruity Phaser engine: interleaved stereo, rendered in place.
pub struct Engine {
    raw: State,
    v: [f32; PARAMS],
    rate: f32,
    scale: f32,
    stages: i32,
    out_l: [f32; MAX_STAGES as usize],
    in_l: [f32; MAX_STAGES as usize],
    out_r: [f32; MAX_STAGES as usize],
    in_r: [f32; MAX_STAGES as usize],
    last_l: f32,
    last_r: f32,
    phase_l: i32,
    phase_r: i32,
}

impl Default for Engine {
    fn default() -> Self {
        let mut e = Self {
            raw: DEFAULT_RAW,
            v: [0.0; PARAMS],
            rate: 0.0,
            scale: 0.0,
            stages: 8,
            out_l: [0.0; MAX_STAGES as usize],
            in_l: [0.0; MAX_STAGES as usize],
            out_r: [0.0; MAX_STAGES as usize],
            in_r: [0.0; MAX_STAGES as usize],
            last_l: 0.0,
            last_r: 0.0,
            phase_l: 0,
            phase_r: 0,
        };
        e.set_rate(44100);
        e.load(&DEFAULT_RAW);
        e.reset();
        e
    }
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_rate(&mut self, sample_rate: i32) {
        self.scale = ((4096.0 / (sample_rate.max(1) as f32) as f64) * 4096.0) as f32;
    }

    pub fn set_param(&mut self, index: i32, value: i32) {
        if index >= 0 && index < PARAMS as i32 {
            let k = index as usize;
            self.raw[k] = value;
            self.v[k] = ((value as f64) * (1.0 / RAW_MAX[k] as f64)).clamp(0.0, 1.0) as f32;
            if index == 0 {
                self.rate = sweep_hz(self.v[0], self.v[3] as f64 > 0.5);
            } else if index == 3 {
                self.set_param(0, self.raw[0]);
            } else if index == 5 {
                self.stages = (value + 1).clamp(3, MAX_STAGES);
            }
        }
    }

    pub fn load(&mut self, s: &State) {
        for i in 0..PARAMS {
            self.set_param(i as i32, s[i]);
        }
    }

    pub fn reset(&mut self) {
        self.out_l.fill(0.0);
        self.in_l.fill(0.0);
        self.out_r.fill(0.0);
        self.in_r.fill(0.0);
        self.last_l = 0.0;
        self.last_r = 0.0;
        self.phase_l = 0;
        self.phase_r = wrap_add(self.phase_l, self.stereo_offset());
    }

    pub fn param(&self, index: i32) -> i32 {
        if index >= 0 && index < PARAMS as i32 {
            self.raw[index as usize]
        } else {
            0
        }
    }

    fn stereo_offset(&self) -> i32 {
        (self.v[4] as f64 * 8388608.0).round_ties_even() as i32
    }

    fn lfo(&self, phase: i32) -> f32 {
        let t = tables();
        let u = phase as u32;
        let k = ((u >> 12) & 4095) as usize;
        t.sine[k] + t.frac[(u & 4095) as usize] * t.slope[k]
    }

    /// One FL render call (the right LFO is re-aligned to the left one at its start).
    pub fn render(&mut self, io: &mut [f32], n: usize) {
        let fb = (self.v[6] as f64 * 0.99) as f32;
        let dry = 1.0f32 - self.v[6] * self.v[6];
        let gain = (self.v[8] as f64 * 2.0 * (dry as f64).sqrt()) as f32;
        let min_depth = self.v[1];
        let range = self.v[2] - self.v[1];
        let dry_wet = self.v[7];
        let inc = (self.rate * self.scale) as f64;
        let inc = inc.round_ties_even() as i32;
        self.phase_r = wrap_add(self.phase_l, self.stereo_offset());

        for i in 0..n {
            let l = io[2 * i];
            let r = io[2 * i + 1];
            let cl = -min_depth - self.lfo(self.phase_l) * range;
            self.phase_l = wrap_add(self.phase_l, inc);
            let cr = -min_depth - self.lfo(self.phase_r) * range;
            self.phase_r = wrap_add(self.phase_r, inc);
            chain(&mut self.out_l, &mut self.in_l, self.stages, l + self.last_l * fb, cl);
            chain(&mut self.out_r, &mut self.in_r, self.stages, r + self.last_r * fb, cr);
            self.last_l = self.out_l[self.stages as usize - 1];
            self.last_r = self.out_r[self.stages as usize - 1];
            io[2 * i] = (dry_wet * (l - self.last_l) + self.last_l) * gain;
            io[2 * i + 1] = (dry_wet * (r - self.last_r) + self.last_r) * gain;
        }
    }
}

/// The `Effect` wrapper: 512-frame calls like FL.
pub struct PhaserEffect {
    engine: Engine,
    buf: [f32; 1024],
}

impl Default for PhaserEffect {
    fn default() -> Self {
        Self { engine: Engine::new(), buf: [0.0; 1024] }
    }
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
            self.engine.render(&mut self.buf, m);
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

pub fn make() -> Box<dyn Effect> {
    Box::new(PhaserEffect::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn sweep_law() {
        assert_eq!(sweep_hz(0.0, false), 0.0);
        assert!(near(sweep_hz(1.0, false), 2.0));
        assert!(near(sweep_hz(1.0, true), 10.0));
    }

    fn engine_run(state: State, fs: i32) -> Vec<f32> {
        let mut e = Engine::new();
        e.set_rate(fs);
        e.load(&state);
        e.reset();
        let mut io = vec![0.0f32; 8192];
        for n in 0..4096 {
            io[2 * n] = ((((n * 37) % 200) as i32 - 100) as f64 / 60.0) as f32;
            io[2 * n + 1] = ((((n * 53) % 170) as i32 - 85) as f64 / 70.0) as f32;
        }
        for o in (0..4096).step_by(512) {
            e.render(&mut io[2 * o..2 * (o + 512)], 512);
        }
        io
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() <= 2.0e-5 * b.abs().max(1.0)
    }

    #[test]
    fn engine_matches_cpp_goldens() {
        // C++ `fruity_phaser_engine`: the installation DLL's goldens on four presets.
        let cases: [(State, i32, [(usize, f32, f32); 5]); 4] = [
            (
                [2500, 100, 800, 0, 512, 7, 400, 512, 4000],
                44100,
                [
                    (100, 0.243106663, -1.63760519),
                    (1000, -2.36990547, 0.841273248),
                    (2047, 1.21970272, -1.66379488),
                    (3000, -2.80603957, -1.03600585),
                    (4095, 1.80225599, 0.845855355),
                ],
            ),
            (
                [417, 995, 1000, 0, 1024, 3, 705, 0, 2943],
                48000,
                [
                    (100, -0.360522032, -0.0510774851),
                    (1000, -0.788047731, 0.324495822),
                    (2047, 0.304549545, 0.0850031748),
                    (3000, -0.79305625, 0.114482567),
                    (4095, -0.67624253, -0.0348635167),
                ],
            ),
            (
                [2448, 510, 417, 1024, 1024, 16, 508, 0, 2500],
                44100,
                [
                    (100, 1.66273713, -0.0830700323),
                    (1000, -1.47920549, -0.0849421024),
                    (2047, -0.157817751, -1.06916845),
                    (3000, -0.703828216, -0.0190049056),
                    (4095, 0.768234849, -0.965515852),
                ],
            ),
            (
                [5000, 0, 1000, 700, 0, 22, 950, 300, 5000],
                44100,
                [
                    (100, 0.0809119642, -0.521223426),
                    (1000, 1.07321298, 0.681761861),
                    (2047, 0.790922821, -0.205452889),
                    (3000, -1.91779351, 0.599423349),
                    (4095, -1.18747222, 1.03711367),
                ],
            ),
        ];
        for (state, fs, gold) in cases {
            let io = engine_run(state, fs);
            for (i, l, r) in gold {
                assert!(close(io[2 * i], l) && close(io[2 * i + 1], r), "preset {state:?} frame {i}");
            }
        }
    }

    #[test]
    fn engine_control_laws() {
        let mut e = Engine::new();
        assert_eq!(e.param(0), DEFAULT_RAW[0]);
        assert_eq!(e.param(5), DEFAULT_RAW[5]);
        assert_eq!(e.param(-1), 0);
        assert_eq!(e.param(PARAMS as i32), 0);
        e.set_param(5, 0);
        assert_eq!(e.param(5), 0);
        e.set_param(-1, 123);
        e.set_param(PARAMS as i32, 123);
        assert_eq!(e.param(0), DEFAULT_RAW[0]);
        let s = [417, 995, 1000, 0, 1024, 3, 705, 0, 2943];
        e.load(&s);
        for i in 0..PARAMS {
            assert_eq!(e.param(i as i32), s[i]);
        }
    }

    #[test]
    fn effect_processes_in_512_frame_calls() {
        let mut p = [0.0f32; PARAMS];
        to_params(&DEFAULT_RAW, &mut p);
        let mut e = Engine::new();
        e.set_rate(44100);
        e.load(&from_params(&p));
        e.reset();

        let n = 700;
        let mut left: Vec<f32> = (0..n).map(|i| ((i * 37) % 200) as f32 / 100.0 - 1.0).collect();
        let right: Vec<f32> = (0..n).map(|i| ((i * 53) % 170) as f32 / 100.0 - 0.85).collect();
        let mut fx = make();
        fx.prepare(44100.0);
        let mut params = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        for i in 0..PARAMS {
            params[i] = p[i];
        }
        let mut r = right.clone();
        fx.process(&mut left, &mut r, n, &params, 120.0);

        // same blocking as the wrapper: 512 then 188
        let mut io = vec![0.0f32; 2 * n];
        for i in 0..n {
            io[2 * i] = ((i * 37) % 200) as f32 / 100.0 - 1.0;
            io[2 * i + 1] = ((i * 53) % 170) as f32 / 100.0 - 0.85;
        }
        e.render(&mut io[..1024], 512);
        e.render(&mut io[1024..], n - 512);
        for i in 0..n {
            assert_eq!(left[i], io[2 * i]);
            assert_eq!(r[i], io[2 * i + 1]);
        }
    }

    #[test]
    fn state_roundtrip() {
        let raw = [417, 995, 1000, 0, 1024, 3, 705, 0, 2943];
        let bytes = serialize(&raw);
        assert_eq!(bytes.len(), 4 + 4 * PARAMS);
        assert_eq!(i32_at(&bytes, 0), 1);
        assert_eq!(parse(&bytes), Some(raw));

        let mut p = [0.0f32; PARAMS];
        to_params(&raw, &mut p);
        assert_eq!(from_params(&p), raw);
    }

    #[test]
    fn parse_rejects_short_and_later_versions() {
        let mut bytes = serialize(&DEFAULT_RAW);
        assert_eq!(parse(&bytes[..4 + 4 * PARAMS - 1]), None);
        bytes[0] = 2; // FL reads only versions below 2
        assert_eq!(parse(&bytes), None);
        bytes[0] = 1;
        bytes.push(0xAA); // trailing bytes are ignored
        assert_eq!(parse(&bytes), Some(DEFAULT_RAW));
    }

    #[test]
    fn param_names_clamp() {
        assert_eq!(param_name(-1), "");
        assert_eq!(param_name(0), "Sweep freq.");
        assert_eq!(param_name(8), "Out gain");
        assert_eq!(param_name(PARAMS as i32), "");
    }

    #[test]
    fn param_text_edge_cases() {
        // C++ tests: the stage count is raw + 1 clamped to 3..=23
        assert_eq!(param_text(5, 11.0 / 22.0), "12");
        assert_eq!(param_text(5, 0.0), "3");
        assert_eq!(param_text(5, 1.0), "23");
        assert_eq!(param_text(7, 0.0), "100% wet");
        assert_eq!(param_text(8, 0.5), "+0.0 dB");
        assert_eq!(param_text(3, 0.0), "small");
        assert_eq!(param_text(4, 1.0), "180°");
        assert_eq!(param_text(1, 1.0), "100%");
        // out-of-range controls clamp like the C++
        assert_eq!(param_text(-1, 0.5), param_text(0, 0.5));
        assert_eq!(param_text(9, 1.0), "+6.0 dB");
        assert_eq!(sweep_text(0.0, true), "0.000 Hz");
        assert_eq!(sweep_text(1.0, false), "2.000 Hz");
    }

    #[test]
    fn param_texts() {
        let x = norm(raw_from(0.5, RAW_MAX[0]), RAW_MAX[0]) as f64;
        let small = ((x * 4.0).exp() - 1.0) / (4.0f64.exp() - 1.0) * 2.0;
        assert_eq!(param_text(0, 0.5), format!("{small:.3} Hz"));
        assert_eq!(param_text(3, 0.4), "small");
        assert_eq!(param_text(3, 0.6), "large");
        assert_eq!(param_text(4, 0.5), "90°");
        assert_eq!(param_text(5, 0.0), "3");
        assert_eq!(param_text(5, 1.0), "23");
        assert_eq!(param_text(7, 0.5), "50% wet");
        assert_eq!(param_text(8, 0.0), "-inf dB");
        assert_eq!(param_text(8, 1.0), "+6.0 dB");
        assert_eq!(param_text(1, 0.5), "50%");
    }
}
