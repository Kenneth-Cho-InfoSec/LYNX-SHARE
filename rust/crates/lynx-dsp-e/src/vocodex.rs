//! Port of `src/core/Vocodex.{h,cpp}`: FL's Vocodex.
//!
//! The state (FL's raw slot state: 13 envelope maps, the 20 controls, the options
//! block, the map-axis bytes, the internal-carrier tone and notes), the map
//! editing in FL's own layout, FL's envelope reader (every curve mode), the
//! install-data trailer and the control ranges are ported here, with the band
//! vocoder engine (`Engine`).
//!
//! The `Effect` wrapper (`VocodexEffect`, `make` / `make_with_params`) is ported
//! with its input routing, live-control following and state hand-over. The two
//! hosted stages it binds to are not, so they stay absent exactly as in FL when
//! their install data is missing: the internal Sytrus carrier is never built
//! (`makeInternalCarrier` without a preset is null, so an internal-carrier
//! state passes the modulator through) and the Soundgoodizer stage never runs
//! (no Maximus preset / approximation effects), whatever the SG control says.

use std::array;
use std::cmp::Ordering;

use lynx_fx::delphi_math as dmath;

const LN2: f64 = 0.69314718055994529;
const PI: f64 = 3.14159265358979323846;
/// voices v = −4…1 at index v + 4 (v ≤ 0 analyse the modulator, v = 1 the carrier)
const MAX_VOICES: usize = 6;
const MAX_ORDER: usize = 4;
/// signal levels: 0 = 2× up-sampled, 1 = native rate, 2… = successive halves
const LEVEL_COUNT: usize = 6;
const SMOOTHER_STAGES: usize = 8;
/// Draft re-blocking (and its latency)
const FIFO_FRAMES: usize = 16;
/// ln 0.01: a smoother stage covers 99 % of a step in t samples
const LN_HUNDREDTH: f64 = -4.6051701859880918;
/// 2⁻²⁴: state values below it are flushed to 0
const TINY: f32 = 5.9604644775390625e-08;
const NO_TAIL: usize = usize::MAX;

// --- FL's frequency scale (REA_rodada20 §4.2.3): map y ↔ Hz ---------------------------------------

#[derive(Clone, Copy, Debug)]
struct FreqScale {
    a: f64,
    b: f64,
    p: f64,
    k4: f64,
    k5: f64,
    k6: f64,
    k7: f64,
}

impl FreqScale {
    fn new() -> Self {
        let a = (0.057762265046662105 * -33.0f64).exp() * 440.0;
        let b = (0.057762265046662105 * 67.0f64).exp() * 440.0;
        let p2 = 1.0;
        let p = (2.0f64.ln() / (b * 2.0 / a).ln()) * p2 + a * (1.0 / b) * (1.0 - p2);
        let q = (p2 * b) / a;
        let l3 = (q + 1.0).ln();
        Self { a, b, p, k4: 1.0 / l3, k5: (1.0 / (1.0 - p)) * l3, k6: q / (b - a), k7: 1.0 / q }
    }
    fn to_hz(self, y: f64) -> f64 {
        if self.p <= y {
            (((y - self.p) * self.k5).exp() - 1.0) * (self.b - self.a) * self.k7 + self.a
        } else {
            (y * self.a) / self.p
        }
    }
    fn to_y(self, f: f64) -> f64 {
        if self.a <= f {
            self.p + ((f - self.a) * self.k6 + 1.0).ln() * self.k4 * (1.0 - self.p)
        } else {
            (f * self.p) / self.a
        }
    }
}

fn freq_scale() -> FreqScale {
    FreqScale::new()
}

/// maps 1 (pan), 2 (gain offset) and 10 (pitch) are read centred (y − 0.5)
const MAP_CENTRE: [f64; 13] = [0.0, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0];

// --- the maps: FL's envelope library (REA_rodada35 §12) -------------------------------------------

/// "phase ≥ 1" as the library tests it: the high word of the double compared unsigned
/// (a negative phase passes too)
fn phase_wrap(x: f64) -> bool {
    ((x.to_bits() >> 32) as u32) > 0x3fef_ffff
}

fn below_half(x: f64) -> bool {
    ((x.to_bits() >> 32) as u32) < 0x3fe0_0000
}

fn bits_of(f: f32) -> u32 {
    f.to_bits()
}

fn round_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

// A map prepared for reading: Δx in double, levels in float (as FL keeps them), and per point the curve constants
struct MapReader {
    pts: Vec<Pt>,
    offset: f64,
}

#[derive(Clone, Copy)]
struct Pt {
    dx: f64,
    y: f32,
    t: f32,
    mode: u8,
    sign: i8,
    /// the curve constants (mode 0/1: k, 1/|k|, ln(|k| + 1))
    p4: f32,
    p5: f32,
    p6: f32,
}

impl Default for Pt {
    fn default() -> Self {
        Self { dx: 0.0, y: 0.0, t: 0.0, mode: 0, sign: 0, p4: 0.0, p5: 0.0, p6: 0.0 }
    }
}

/// FL's envelope cursor: the segment it is in, its phase and rate, the segment's start level and step, the value
#[derive(Clone, Copy, Default)]
struct Cursor {
    idx: usize,
    phase: f64,
    rate: f64,
    start: f64,
    delta: f64,
    value: f64,
}

impl MapReader {
    fn empty() -> Self {
        Self { pts: vec![Pt::default()], offset: 0.0 }
    }

    fn new(m: &Map, centre: f64) -> Self {
        let mut pts = Vec::with_capacity(m.x.len());
        let mut prev_y = 0.0f32;
        let mut prev_x = 0.0f64;
        for i in 0..m.x.len() {
            let mut p = Pt::default();
            p.dx = m.x[i] - prev_x;
            prev_x = m.x[i];
            p.y = m.y.get(i).copied().unwrap_or(0.0) as f32;
            if p.y.is_nan() {
                p.y = prev_y; // a NaN level takes the previous point's
            }
            prev_y = p.y;
            p.t = m.tension.get(i).copied().unwrap_or(0.0);
            p.mode = m.mode.get(i).copied().unwrap_or(0);
            pts.push(p);
        }
        if pts.is_empty() {
            pts.push(Pt::default());
        }
        let mut r = Self { pts, offset: centre };
        r.normalise();
        r.prepare();
        r
    }

    fn begin(&self) -> Cursor {
        let mut c = Cursor::default();
        if self.pts[0].dx == 0.0 {
            c.rate = 1.0;
            c.phase = 1.0;
        } else {
            c.rate = 1.0 / self.pts[0].dx;
        }
        c.start = self.level(0);
        c.value = c.start;
        c
    }

    fn advance(&self, c: &mut Cursor, by: f64) {
        let n = self.pts.len() as i64;
        c.phase += by * c.rate;
        while phase_wrap(c.phase) {
            let prev = c.idx;
            c.phase = if c.rate == 0.0 { by } else { (c.phase - 1.0) / c.rate };
            c.start = self.level(c.idx as i64);
            if (c.idx as i64) < n - 1 {
                c.idx += 1;
            }
            c.delta = self.level(c.idx as i64) - c.start;
            if prev == c.idx {
                c.phase = 0.0;
                c.rate = 0.0;
            } else {
                let dx = self.pts[c.idx].dx;
                if dx <= 0.0 {
                    c.rate = 1.0;
                    c.phase += 1.0;
                } else {
                    c.rate = 1.0 / dx;
                    c.phase *= c.rate;
                }
            }
        }
        c.value = c.start + self.shape(c.idx as i64, c.phase) * c.delta;
    }

    /// FL's map read: a cursor set at the start, then advanced by x
    fn at(&self, x: f64) -> f64 {
        let mut c = self.begin();
        self.advance(&mut c, x);
        c.value
    }

    /// the sign byte FL computes for each point (saved with it): 0, ±1 = sign of the tension, 2 = a straight segment
    fn sign_of(&self, i: usize) -> i8 {
        self.pts.get(i).map_or(0, |p| p.sign)
    }

    fn level(&self, i: i64) -> f64 {
        self.pts[i as usize].y as f64 - self.offset
    }

    /// a point at x = 0 when the first Δx is positive, then every Δx scaled so the map spans 0…1
    fn normalise(&mut self) {
        if self.pts[0].dx > 0.0 {
            let mut p0 = Pt::default();
            p0.y = self.pts[0].y;
            self.pts.insert(0, p0);
        }
        let total: f64 = self.pts.iter().map(|p| p.dx).sum();
        if 0.0 < total {
            let f = 1.0 / total;
            if f != 1.0 {
                for p in &mut self.pts {
                    p.dx *= f;
                }
            }
        } else {
            let mut end = Pt::default();
            end.dx = 1.0 - total;
            end.y = self.pts.last().unwrap().y;
            self.pts.push(end);
        }
    }

    fn step_count(p: &Pt) -> i32 {
        if p.mode > 7 || ((0x78u32 >> p.mode) & 1) == 0 {
            // stairs, smooth stairs, pulse, wave
            return -1;
        }
        let a = (1.0 - (p.t.abs() as f64) * 0.6) as f32 as f64;
        let mut n = round_even(
            (dmath::exp(a * dmath::ln(1000001.0)) - 1.0) as f32 as f64 * 0.001,
        ) as i32;
        if p.mode == CURVE_STAIRS && p.t >= 0.0 {
            n += 1;
        }
        n
    }

    fn prepare(&mut self) {
        const EPS: f32 = 5.960464477539063e-08;
        let n = self.pts.len();
        for i in 0..n {
            if self.pts[i].dx < 0.0 {
                self.pts[i].dx = 0.0;
            }
            if i == 0 {
                continue;
            }
            let t = self.pts[i].t;
            self.pts[i].sign = if (bits_of(t) & 0x7fff_ffff) == 0 {
                0
            } else if t.is_sign_negative() {
                -1
            } else {
                1
            };
            let mode = self.pts[i].mode;
            let cnt = Self::step_count(&self.pts[i]);
            if mode == 10 {
                self.prepare_smooth(i, EPS);
            } else {
                let p = &mut self.pts[i];
                match mode {
                    0 | 1 => {
                        let e = (dmath::exp((t.abs() as f64) * dmath::ln(1000001.0)) - 1.0) as f32;
                        let k = e
                            * if t > 0.0 {
                                1.0
                            } else if t < 0.0 {
                                -1.0
                            } else {
                                0.0
                            };
                        p.p4 = k;
                        if k != 0.0 {
                            p.p5 = (1.0 / (k as f64).abs()) as f32;
                            p.p6 = dmath::ln((k as f64).abs() + 1.0) as f32;
                        }
                    }
                    3 => {
                        let sg = if t < 0.0 { -1 } else { 1 };
                        p.p6 = sg as f32 * 0.5;
                        p.p4 = (cnt + 1) as f32;
                        p.p5 = 1.0 / (p.p4 - sg as f32);
                    }
                    4 => {
                        p.p4 = (cnt + 1) as f32;
                        p.p5 = 1.0 / p.p4;
                    }
                    5 => {
                        let sg = if t < 0.0 { -1 } else { 1 };
                        p.p6 = sg as f32 * 0.5;
                        p.p4 = ((cnt + 1) * 2) as f32;
                        p.p5 = 6.2831855;
                    }
                    6 => {
                        p.p4 = cnt as f32 + 0.5;
                        p.p5 = 6.2831855;
                        if cnt == 0 && p.sign > 0 {
                            p.sign = 2;
                        }
                    }
                    7 | 8 => p.p4 = t,
                    9 => p.p4 = (t as f64).abs() as f32,
                    11 | 12 => {
                        let mut d = (t as f64).abs() * 0.9;
                        if d <= 1.52587890625e-05 {
                            d = 1.52587890625e-05;
                        }
                        let u = 1.0 - d;
                        p.p4 = (1.0 - u * u * u) as f32;
                        p.p5 = (1.0 - p.p4) / p.p4;
                        p.p6 = p.p5;
                        if p.sign > 0 {
                            p.p5 = -p.p5;
                            p.p6 = p.p5 - 1.0;
                        }
                        if mode == 12 {
                            p.p5 = (p.p5 as f64 * 0.5) as f32;
                            p.p6 = (p.p6 as f64 * 0.5) as f32;
                        }
                    }
                    _ => {}
                }
            }
            // straight when the tension is 0: single/double curve (all three), half sine, smooth
            let p = &mut self.pts[i];
            if p.mode < 16 && ((0x1b83u32 >> p.mode) & 1) != 0 && t == 0.0 {
                p.sign = 2;
            }
        }
    }

    /// mode 10: slopes from the neighbouring points (those that are "smooth" too)
    fn prepare_smooth(&mut self, i: usize, eps: f32) {
        let n = self.pts.len();
        let p = self.pts[i];
        let h = if (eps as f64) < p.dx { p.dx } else { eps as f64 };
        let y1 = p.y as f64;
        let mut y0 = y1;
        let mut ypp = y1;
        let mut rp = 1.0;
        if i >= 1 {
            y0 = self.pts[i - 1].y as f64;
            ypp = y0;
            if self.pts[i - 1].mode == 10 {
                rp = self.pts[i - 1].dx / h;
                if i >= 2 {
                    ypp = self.pts[i - 2].y as f64;
                }
            }
        }
        let mut rn = 1.0;
        let mut yn = y1;
        if i + 1 < n && self.pts[i + 1].mode == 10 {
            rn = self.pts[i + 1].dx / h;
            yn = self.pts[i + 1].y as f64;
        }
        let d = y1 - y0;
        if !((eps as f64) <= d.abs()) {
            self.pts[i].sign = 2;
            return;
        }
        let a = (ypp - y0) / d;
        let b = (yn - y0) / d;
        rp = if rp > eps as f64 { rp } else { eps as f64 };
        rn = if rn > eps as f64 { rn } else { eps as f64 };
        let sr = (b - 1.0) / rn;
        let sl = -a / rp;
        let one = 1.0 / 1.0;
        let q = &mut self.pts[i];
        q.p4 = 0.0;
        if 0.0f32 < (sr as f32) * (one as f32) {
            let w1 = rn as f32 * 2.0 + 1.0;
            let w2 = rn as f32 + 2.0;
            q.p4 = ((sr as f32) * (one as f32) * (w1 + w2)) / (w1 * (sr as f32) + w2 * (one as f32));
        }
        q.p5 = 0.0;
        if 0.0f32 < (one as f32) * (sl as f32) {
            let w1 = 1.0f32 * 2.0 + rp as f32;
            let w2 = 1.0f32 + rp as f32 * 2.0;
            q.p5 = ((one as f32) * (sl as f32) * (w1 + w2)) / (w1 * (one as f32) + w2 * (sl as f32));
        }
        q.p6 = (1.0 - (q.t as f64).abs()) as f32;
    }

    fn single_k(p: &Pt, x: f64) -> f64 {
        let kb = bits_of(p.p4);
        if kb == 0 {
            return x;
        }
        if (kb & 0x8000_0000) == 0 {
            1.0 - (dmath::exp((1.0 - x) * p.p6 as f64) - 1.0) * p.p5 as f64
        } else {
            (dmath::exp(x * p.p6 as f64) - 1.0) * p.p5 as f64
        }
    }

    /// the fraction (0…1) of the segment ending at point i, at phase ph
    fn shape(&self, i: i64, ph: f64) -> f64 {
        if i < 0 || i as usize >= self.pts.len() {
            return 0.0;
        }
        let p = &self.pts[i as usize];
        if p.sign == 2 {
            return ph;
        }
        let p4 = p.p4 as f64;
        let p5 = p.p5 as f64;
        let p6 = p.p6 as f64;
        match p.mode {
            0 => Self::single_k(p, ph),
            1 => {
                if below_half(ph) {
                    Self::single_k(p, ph * 2.0) * 0.5
                } else {
                    1.0 - Self::single_k(p, (1.0 - ph) * 2.0) * 0.5
                }
            }
            3 => ((round_even(ph * p4 - p6) as f32) * p.p5) as f64,
            4 => {
                let v = ph * p4 - 0.5;
                let k = round_even(v - 0.5) as i32;
                let mut d = (v - k as f64) * 2.0 - 1.0;
                if p.sign < 0 {
                    let z = 1.0 - d.abs();
                    d = (1.0 - z * z * z) * if d.is_sign_negative() { -1.0 } else { 1.0 };
                } else {
                    d = d * d * d;
                }
                (k as f64 + d * 0.5 + 1.0) * p5
            }
            5 => (round_even(ph * p4 - p6) & 1) as f64,
            6 => {
                if p.sign < 0 {
                    (dmath::sin((ph * p4 + 0.75) * p5) + 1.0) * 0.5
                } else {
                    let v = ph * p4 - 0.5;
                    let k = round_even(v - 0.5);
                    ((v - k as f64) * 2.0 - 1.0).abs()
                }
            }
            7 => {
                let d = if p.sign > 0 { 1.0 - ph } else { ph };
                let d3 = d * d * d;
                ph - (d3 * d3 - d) * p4
            }
            8 => {
                if below_half(ph) {
                    let x = ph * 2.0;
                    let d = if p.sign > 0 { 1.0 - x } else { x };
                    let d3 = d * d * d;
                    (x - (d3 * d3 - d) * p4) * 0.5
                } else {
                    let x = (1.0 - ph) * 2.0;
                    let d = if p.sign > 0 { 1.0 - x } else { x };
                    let d3 = d * d * d;
                    1.0 - (x - (d3 * d3 - d) * p4) * 0.5
                }
            }
            9 => {
                let q = 1.5707963705062866; // π/2 in float
                let d = if p.sign < 1 { 1.0 - dmath::cos(ph * q) } else { dmath::sin(ph * q) };
                ph - (ph - d) * p4
            }
            10 => {
                let x2 = ph * ph;
                let x1 = ph - 1.0;
                ph + ((((x2 * 3.0 - x2 * 2.0 * ph) + x2 * x1 * p4) + ph * x1 * x1 * p5) - ph) * p6
            }
            11 => {
                if p.sign < 1 {
                    p5 / (1.0 - p4 * ph) - p6
                } else {
                    p5 / (1.0 - p4 * (1.0 - ph)) - p6
                }
            }
            12 => {
                if below_half(ph) {
                    if p.sign < 1 {
                        p5 / (1.0 - p4 * ph * 2.0) - p6
                    } else {
                        p5 / (1.0 - p4 * (1.0 - ph * 2.0)) - p6
                    }
                } else {
                    let x = (1.0 - ph) * 2.0;
                    if p.sign < 1 {
                        (1.0 - p5 / (1.0 - p4 * x)) + p6
                    } else {
                        (1.0 - p5 / (1.0 - p4 * (1.0 - x))) + p6
                    }
                }
            }
            _ => 0.0, // hold (and unknown modes): the level stays until the point
        }
    }
}

// 2^x for the float exponents of the engine: integer exponents by repeated products, others through exp
fn pow_float(base: f32, x: f32) -> f32 {
    if x == 0.0 {
        return 1.0;
    }
    let r = x.round_ties_even();
    if r == x {
        let k = r as i32;
        let mut p = 1.0f64;
        let mut b = base as f64;
        let mut a = if k < 0 { -k } else { k };
        while a != 0 {
            if (a & 1) != 0 {
                p *= b;
            }
            b *= b;
            a >>= 1;
        }
        return (if k < 0 { 1.0 / p } else { p }) as f32;
    }
    (x as f64 * (base as f64).ln()).exp() as f32
}

/// (11^l − 1)/10 with l = v·scale
fn curve11(v: i32, scale: f32) -> f64 {
    let l = v as f32 * scale;
    if l == 1.0 {
        return 1.0;
    }
    ((dmath::exp((l * 2.39789534f32) as f64) - 1.0) * 0.100000001f32 as f64) as f32 as f64
}

/// (7^l − 1)/6
fn curve7(l: f32) -> f32 {
    if l == 1.0 {
        return 1.0;
    }
    ((dmath::exp((l * 1.9459101f32) as f64) - 1.0) * 0.166666672f32 as f64) as f32
}

/// (3^(2m) − 1)/2
fn curve3(m: f64) -> f64 {
    let h = (m * 2.0) as f32;
    if h == 1.0 {
        return 1.0;
    }
    ((dmath::exp((h * 1.09861231f32) as f64) - 1.0) * 0.5f32 as f64) as f32 as f64
}

fn flush_to_float(v: f64) -> f64 {
    let mut f = v as f32;
    if f.abs() < TINY {
        f = 0.0;
    }
    f as f64
}

// --- state ------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// −1…1 (0 = straight for the curve modes)
    pub tension: Vec<f32>,
    /// FL's curve mode 0…12 (see `MapCurve`)
    pub mode: Vec<u8>,
}

/// FL's point "Mode" menu (the envelope editor's point menu, in FL's order): value = the mode stored in the point
pub mod map_curve {
    pub const CURVE_SINGLE: u8 = 0;
    pub const CURVE_DOUBLE: u8 = 1;
    pub const CURVE_HOLD: u8 = 2;
    pub const CURVE_STAIRS: u8 = 3;
    pub const CURVE_SMOOTH_STAIRS: u8 = 4;
    pub const CURVE_PULSE: u8 = 5;
    pub const CURVE_WAVE: u8 = 6;
    pub const CURVE_SINGLE2: u8 = 7;
    pub const CURVE_DOUBLE2: u8 = 8;
    pub const CURVE_HALF_SINE: u8 = 9;
    pub const CURVE_SMOOTH: u8 = 10;
    pub const CURVE_SINGLE3: u8 = 11;
    pub const CURVE_DOUBLE3: u8 = 12;
}
pub use map_curve::*;

/// One point of a map as an editor sees it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapPoint {
    pub x: f64,
    pub y: f64,
    pub tension: f32,
    pub mode: u8,
}

impl MapPoint {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y, tension: 0.0, mode: CURVE_SINGLE }
    }
}

/// FL's captions and defaults for the 13 maps
#[derive(Clone, Copy, Debug)]
pub struct MapInfo {
    pub name: &'static str,
    pub group: &'static str,
    pub centred: bool,
    pub default_level: f64,
}

pub fn map_info(map: i32) -> &'static MapInfo {
    static INFOS: [MapInfo; 13] = [
        MapInfo { name: "Band gain multiplier", group: "Equalizer", centred: false, default_level: 0.5 },
        MapInfo { name: "Band panning", group: "Equalizer", centred: true, default_level: 0.5 },
        MapInfo { name: "Band gain offset", group: "Equalizer", centred: true, default_level: 0.5 },
        MapInfo { name: "Modulator noise level", group: "Equalizer", centred: false, default_level: 0.0 },
        MapInfo { name: "Modulator pass-through", group: "Equalizer", centred: false, default_level: 0.0 },
        MapInfo { name: "Hold", group: "Envelope follower", centred: false, default_level: 0.5 },
        MapInfo { name: "Envelope attack", group: "Envelope follower", centred: false, default_level: 0.5 },
        MapInfo { name: "Envelope release", group: "Envelope follower", centred: false, default_level: 0.5 },
        MapInfo { name: "Band distribution", group: "Spectral distribution", centred: false, default_level: 0.0 },
        MapInfo { name: "Band width", group: "Spectral distribution", centred: false, default_level: 0.5 },
        MapInfo { name: "Modulator pitch shift", group: "Spectral distribution", centred: true, default_level: 0.5 },
        MapInfo { name: "Saturation mix", group: "Envelope saturation", centred: false, default_level: 0.0 },
        MapInfo { name: "Saturation curve", group: "Envelope saturation", centred: false, default_level: 0.0 },
    ];
    &INFOS[map.clamp(0, 12) as usize]
}

/// A new instance's map (FL's constructor)
pub fn default_map(map: i32) -> Vec<MapPoint> {
    let map = map.clamp(0, 12);
    if map == 8 {
        // E2 (440·2^(−29/12) Hz) … 20 kHz on FL's frequency scale
        let scale = freq_scale();
        let low = (0.057762265046662105 * -29.0f64).exp() * 440.0;
        return vec![
            MapPoint::new(0.0, scale.to_y(low) as f32 as f64),
            MapPoint::new(1.0, scale.to_y(20000.0) as f32 as f64),
        ];
    }
    if map == 12 {
        // the identity curve
        return vec![MapPoint::new(0.0, 0.0), MapPoint::new(1.0, 1.0)];
    }
    let y = map_info(map).default_level;
    vec![MapPoint::new(0.0, y), MapPoint::new(1.0, y)]
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    /// 0 gain, 1 pan, 2 gain offset, 3 gate, 4 mod pass, 5/6/7 hold/att/rel, 8 band
    /// distribution, 9 band width, 10 pitch, 11 saturation mix, 12 saturation curve
    pub maps: [Map; 13],
    pub params: [i32; 20],
    /// 0 PEAK, 1 RMS
    pub hold_mode: i32,
    /// filter order K (1…4)
    pub order: i32,
    /// extra analysis voices U (0…4)
    pub unison: i32,
    pub bands: i32,
    /// 0 = Draft button on
    pub draft_field: i32,
    /// 0 = own input, k = k-th side input, CarIn < 0 = internal synth
    pub mod_in: i32,
    pub car_in: i32,
    pub lr_encoding: bool,
    pub min_times: bool,
    pub to_mod: bool,
    pub threaded: bool,
    pub subtractive_gate: bool,
    pub to_noise: bool,
    pub from_car: bool,
    pub from_consonants: bool,
    /// per map: 0 = read at the band frequency, 1 = at the pitch-shifted one
    pub map_axis: [u8; 13],
    /// internal carrier synth preset
    pub tone: String,
    /// notes latched on the internal carrier's keyboard
    pub notes: Vec<i32>,
    /// byte offset of `params` in the parsed state (the options block follows at +80)
    pub params_at: usize,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 8,
            maps: array::from_fn(|_| Map::default()),
            params: [0; 20],
            hold_mode: 0,
            order: 2,
            unison: 0,
            bands: 47,
            draft_field: 1,
            mod_in: 0,
            car_in: 0,
            lr_encoding: false,
            min_times: true,
            to_mod: false,
            threaded: true,
            subtractive_gate: true,
            to_noise: false,
            from_car: false,
            from_consonants: false,
            map_axis: [0; 13],
            tone: String::new(),
            notes: Vec::new(),
            params_at: 0,
        }
    }
}

impl State {
    pub fn draft(&self) -> bool {
        self.draft_field == 0
    }
    pub fn internal_carrier(&self) -> bool {
        self.car_in < 0 && !self.lr_encoding
    }
}

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn f64_at(d: &[u8], o: usize) -> f64 {
    f64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}

pub fn parse_state(d: &[u8]) -> Option<State> {
    if d.len() < 4 {
        return None;
    }
    let mut s = State::default();
    let mut version = i32_at(d, 0) as u32;
    if version > 0xffff {
        version >>= 16;
    }
    if !(5..=8).contains(&version) {
        // older blocks are laid out differently
        return None;
    }
    s.version = version as i32;
    let mut o = 4usize;
    for m in &mut s.maps {
        if o + 12 > d.len() {
            return None;
        }
        let n = i32_at(d, o + 8);
        if n < 0 || n > 4096 || o + 12 + 24 * n as usize + 20 > d.len() {
            return None;
        }
        o += 12;
        let mut x = 0.0;
        for _ in 0..n {
            x += f64_at(d, o);
            m.x.push(x);
            m.y.push(f64_at(d, o + 8));
            let mut t = [0u8; 4];
            t.copy_from_slice(&d[o + 16..o + 20]);
            m.tension.push(f32::from_le_bytes(t));
            m.mode.push(d[o + 20]);
            o += 24;
        }
        o += 20;
    }
    if o + 20 * 4 + 0x24 > d.len() {
        return None;
    }
    s.params_at = o;
    for p in &mut s.params {
        *p = i32_at(d, o);
        o += 4;
    }
    s.hold_mode = i32_at(d, o).clamp(0, 1);
    s.order = i32_at(d, o + 4).clamp(1, MAX_ORDER as i32);
    s.unison = i32_at(d, o + 8).clamp(0, 4);
    s.bands = i32_at(d, o + 12).clamp(5, 100);
    s.draft_field = i32_at(d, o + 16);
    s.mod_in = i32_at(d, o + 20);
    s.car_in = i32_at(d, o + 24);
    s.lr_encoding = d[o + 28] != 0;
    s.min_times = d[o + 29] != 0;
    s.to_mod = d[o + 30] != 0;
    s.threaded = d[o + 31] != 0;
    s.subtractive_gate = d[o + 32] != 0;
    s.to_noise = d[o + 33] != 0;
    s.from_car = d[o + 34] != 0;
    s.from_consonants = d[o + 35] != 0;
    o += 0x24;
    if o + 13 <= d.len() {
        s.map_axis.copy_from_slice(&d[o..o + 13]);
        o += 13;
        if o < d.len() && o + 1 + d[o] as usize <= d.len() {
            let len = d[o] as usize;
            s.tone = String::from_utf8_lossy(&d[o + 1..o + 1 + len]).into_owned();
            o += 1 + len;
            if o + 4 <= d.len() {
                let k = i32_at(d, o);
                o += 4;
                for _ in 0..k.min(128) {
                    if o + 4 > d.len() {
                        break;
                    }
                    s.notes.push(i32_at(d, o));
                    o += 4;
                }
            }
        }
    }
    Some(s)
}

// --- map editing ------------------------------------------------------------------------------------

fn to_map(points: &[MapPoint]) -> Map {
    let mut m = Map::default();
    for p in points {
        m.x.push(p.x);
        m.y.push(p.y);
        m.tension.push(p.tension);
        m.mode.push(p.mode);
    }
    m
}

/// byte offset and length of each of the 13 map records in FL's state
fn map_records(d: &[u8]) -> Option<[(usize, usize); 13]> {
    parse_state(d)?;
    let mut out = [(0usize, 0usize); 13];
    let mut o = 4usize;
    for r in &mut out {
        let n = i32_at(d, o + 8);
        *r = (o, 12 + 24 * n as usize + 20);
        o += r.1;
    }
    Some(out)
}

/// FL's state and LYNX's install-data trailer that follows it
fn split_trailer(slot_state: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let fl = split_install_data(slot_state).0;
    let trailer = slot_state[fl.len()..].to_vec();
    (fl, trailer)
}

pub fn map_points(map: &Map) -> Vec<MapPoint> {
    let mut out = Vec::with_capacity(map.x.len());
    for i in 0..map.x.len() {
        out.push(MapPoint {
            x: map.x[i],
            y: map.y.get(i).copied().unwrap_or(0.0),
            tension: map.tension.get(i).copied().unwrap_or(0.0),
            mode: map.mode.get(i).copied().unwrap_or(CURVE_SINGLE),
        });
    }
    out
}

pub fn read_maps(slot_state: &[u8]) -> Option<[Vec<MapPoint>; 13]> {
    let s = parse_state(&split_install_data(slot_state).0)?;
    Some(array::from_fn(|m| map_points(&s.maps[m])))
}

pub fn with_map(slot_state: &[u8], map: i32, points: &[MapPoint]) -> Vec<u8> {
    let (fl, trailer) = split_trailer(slot_state);
    let Some(records) = map_records(&fl) else {
        return slot_state.to_vec();
    };
    if !(0..=12).contains(&map) || points.is_empty() {
        return slot_state.to_vec();
    }

    // FL's editor keeps the ends at 0 and 1, levels in 0…1
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(Ordering::Equal));
    if pts.len() == 1 {
        pts.push(pts[0]);
    }
    for p in &mut pts {
        p.x = if p.x.is_finite() { p.x.clamp(0.0, 1.0) } else { 0.0 };
        p.y = if p.y.is_finite() { p.y.clamp(0.0, 1.0) as f32 as f64 } else { 0.0 };
        p.tension = if p.tension.is_finite() { p.tension.clamp(-1.0, 1.0) } else { 0.0 };
        p.mode = p.mode.min(CURVE_DOUBLE3);
    }
    pts.first_mut().unwrap().x = 0.0;
    pts.last_mut().unwrap().x = 1.0;
    pts.first_mut().unwrap().tension = 0.0;
    pts.first_mut().unwrap().mode = CURVE_SINGLE;

    // the sign byte FL saves with each point is the one its loader computes (2 = a straight segment)
    let reader = MapReader::new(&to_map(&pts), 0.0);
    let (at, length) = records[map as usize];
    let mut rec = fl[at..at + 12].to_vec();
    let n = pts.len() as i32;
    rec[8..12].copy_from_slice(&n.to_le_bytes());
    let mut prev_x = 0.0;
    for (i, p) in pts.iter().enumerate() {
        let mut b = [0u8; 24];
        let dx = p.x - prev_x;
        prev_x = p.x;
        b[0..8].copy_from_slice(&dx.to_le_bytes());
        b[8..16].copy_from_slice(&p.y.to_le_bytes());
        b[16..20].copy_from_slice(&p.tension.to_le_bytes());
        b[20] = p.mode;
        b[23] = if i == 0 { 0 } else { reader.sign_of(i) as u8 };
        rec.extend_from_slice(&b);
    }
    rec.extend_from_slice(&fl[at + length - 20..at + length]);

    let mut out = fl[..at].to_vec();
    out.extend_from_slice(&rec);
    out.extend_from_slice(&fl[at + length..]);
    if parse_state(&out).is_none() {
        return slot_state.to_vec();
    }
    out.extend_from_slice(&trailer);
    out
}

/// The per-map "Follows modulator pitch shift" switch (the 13 option bytes)
pub fn with_map_follows_pitch(slot_state: &[u8], map: i32, follows: bool) -> Vec<u8> {
    if !(0..=12).contains(&map) {
        return slot_state.to_vec();
    }
    let fl = split_install_data(slot_state).0;
    let Some(s) = parse_state(&fl) else {
        return slot_state.to_vec();
    };
    let at = s.params_at + 80 + 0x24 + map as usize;
    if at >= fl.len() {
        return slot_state.to_vec();
    }
    let mut out = slot_state.to_vec();
    out[at] = follows as u8;
    out
}

/// The map's value at x as the engine reads it (FL's envelope stepper, every curve mode),
/// level − 0.5 for centred maps
pub fn map_value(map: &Map, x: f64, centred: bool) -> f64 {
    MapReader::new(map, if centred { 0.5 } else { 0.0 }).at(x)
}

// --- install data (LYNX's trailer after FL's state) --------------------------------------------------

const DATA_TAG: [u8; 8] = *b"LXVXDATA";

fn put_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn get_u32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstallData {
    /// Plugins/Fruity/Effects/Vocodex/Data/SG.dat (a Maximus state)
    pub sg_dat: Vec<u8>,
    /// the Sytrus state of Synthesizer/Data/Presets/<tone>.fst
    pub carrier_state: Vec<u8>,
}

pub fn append_install_data(mut fl_state: Vec<u8>, data: &InstallData) -> Vec<u8> {
    fn record(body: &mut Vec<u8>, tag: u32, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        put_u32(body, tag);
        put_u32(body, bytes.len() as u32);
        body.extend_from_slice(bytes);
    }
    let mut body = Vec::new();
    record(&mut body, 1, &data.sg_dat);
    record(&mut body, 2, &data.carrier_state);
    if body.is_empty() {
        return fl_state;
    }
    fl_state.extend_from_slice(&body);
    put_u32(&mut fl_state, body.len() as u32);
    fl_state.extend_from_slice(&DATA_TAG);
    fl_state
}

/// FL's state alone and the appended data (empty when there is none)
pub fn split_install_data(slot_state: &[u8]) -> (Vec<u8>, InstallData) {
    let mut data = InstallData::default();
    let n = slot_state.len();
    if n < 12 || slot_state[n - 8..] != DATA_TAG {
        return (slot_state.to_vec(), data);
    }
    let len = get_u32(&slot_state[n - 12..]) as usize;
    if len > n - 12 {
        return (slot_state.to_vec(), data);
    }
    let begin = n - 12 - len;
    let mut at = begin;
    while at + 8 <= n - 12 {
        let tag = get_u32(&slot_state[at..]);
        let size = get_u32(&slot_state[at + 4..]) as usize;
        at += 8;
        if size > n - 12 - at {
            break;
        }
        let bytes = slot_state[at..at + size].to_vec();
        if tag == 1 {
            data.sg_dat = bytes;
        } else if tag == 2 {
            data.carrier_state = bytes;
        }
        at += size;
    }
    (slot_state[..begin].to_vec(), data)
}

// --- controls ---------------------------------------------------------------------------------------

pub const PARAM_COUNT: usize = 20;
/// parameter `live_controls = 1` switches the 20 controls on (FL's automation of them)
pub const LIVE_CONTROLS: usize = PARAM_COUNT;

pub fn control_range(k: i32) -> (i32, i32) {
    // [EXEC] Vocodex_x64.dll's ProcessParam (REC_FromMIDI 0 / 2^30, read back with REC_GetValue), round 190pt
    const RANGES: [(i32, i32); PARAM_COUNT] = [
        (0, 2000),
        (0, 1000),
        (0, 16000),
        (0, 65536),
        (0, 16000),
        (0, 65536),
        (0, 12800),
        (0, 65536),
        (0, 10000),
        (0, 10000),
        (0, 2000),
        (0, 10000),
        (0, 2000),
        (0, 1),
        (5, 1000),
        (0, 100),
        (0, 4000),
        (-1200, 1200),
        (0, 1000),
        (-256, 256),
    ];
    if k >= 0 && (k as usize) < PARAM_COUNT {
        RANGES[k as usize]
    } else {
        (0, 1)
    }
}

pub fn controls_to_params(state: &State, params: &mut [f32]) {
    for k in 0..PARAM_COUNT {
        let (lo, hi) = control_range(k as i32);
        let v = (state.params[k] - lo) as f64 / (hi - lo) as f64;
        params[k] = (v as f32).clamp(0.0, 1.0);
    }
    params[LIVE_CONTROLS] = 1.0;
}

// --- biquads ----------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
struct Biquad {
    /// design frequency (Hz) and band width (octaves)
    f: f32,
    bw: f32,
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    /// x1 L/R, x2 L/R, y1 L/R, y2 L/R
    s: [f64; 8],
}

impl Biquad {
    /// band-pass with a constant 0 dB peak; w0 = 2π/fs
    fn band_pass(&mut self, w0: f64) {
        let w = self.f as f64 * w0;
        let sn = w.sin();
        let cs = w.cos();
        let x = 0.34657359027997264 * self.bw as f64 * w / sn;
        let alpha = sn * ((x.exp() - (-x).exp()) * 0.5);
        let d = 1.0 / (alpha + 1.0);
        self.a1 = d * cs * -2.0;
        self.a2 = d * (1.0 - alpha);
        self.b1 = 0.0;
        self.b0 = d * alpha;
        self.b2 = d * -alpha;
    }

    /// low-pass / high-pass with α = sin ω · q
    fn low_high_pass(&mut self, high: bool, w0: f64, q: f64) {
        let w = self.f as f64 * w0;
        let sn = w.sin();
        let cs = w.cos();
        let alpha = sn * q;
        let d = 1.0 / (alpha + 1.0);
        self.a1 = d * cs * -2.0;
        self.a2 = d * (1.0 - alpha);
        if !high {
            self.b1 = d * (1.0 - cs);
            self.b0 = self.b1 * 0.5f32 as f64;
        } else {
            self.b1 = d * -(cs + 1.0);
            self.b0 = -self.b1 * 0.5f32 as f64;
        }
        self.b2 = self.b0;
    }

    /// stereo, 64-bit signal (band filters: b1 = 0)
    fn run64(&mut self, input: &[f64], out: &mut [f64], n: usize) {
        let [mut x1l, mut x1r, mut x2l, mut x2r, mut y1l, mut y1r, mut y2l, mut y2r] = self.s;
        for k in 0..n {
            let xl = input[2 * k];
            let xr = input[2 * k + 1];
            let yl = xl * self.b0 + ((x2l * self.b2 - y2l * self.a2) - y1l * self.a1);
            let yr = xr * self.b0 + ((x2r * self.b2 - y2r * self.a2) - y1r * self.a1);
            out[2 * k] = yl;
            out[2 * k + 1] = yr;
            x2l = x1l;
            x2r = x1r;
            x1l = xl;
            x1r = xr;
            y2l = y1l;
            y2r = y1r;
            y1l = yl;
            y1r = yr;
        }
        self.s = [x1l, x1r, x2l, x2r, y1l, y1r, y2l, y2r];
    }

    /// the same recurrence in place (the C++ chains a cascade over one buffer)
    fn run64_in_place(&mut self, buf: &mut [f64], n: usize) {
        let [mut x1l, mut x1r, mut x2l, mut x2r, mut y1l, mut y1r, mut y2l, mut y2r] = self.s;
        for k in 0..n {
            let xl = buf[2 * k];
            let xr = buf[2 * k + 1];
            let yl = xl * self.b0 + ((x2l * self.b2 - y2l * self.a2) - y1l * self.a1);
            let yr = xr * self.b0 + ((x2r * self.b2 - y2r * self.a2) - y1r * self.a1);
            buf[2 * k] = yl;
            buf[2 * k + 1] = yr;
            x2l = x1l;
            x2r = x1r;
            x1l = xl;
            x1r = xr;
            y2l = y1l;
            y2r = y1r;
            y1l = yl;
            y1r = yr;
        }
        self.s = [x1l, x1r, x2l, x2r, y1l, y1r, y2l, y2r];
    }

    /// stereo, float signal; the state is rounded to float once per call
    fn run32(&mut self, input: &[f32], out: &mut [f32], n: usize) {
        let [mut x1l, mut x1r, mut x2l, mut x2r, mut y1l, mut y1r, mut y2l, mut y2r] = self.s;
        for k in 0..n {
            let xl = input[2 * k] as f64;
            let xr = input[2 * k + 1] as f64;
            let yl = xl * self.b0 + (((x1l * self.b1 - y2l * self.a2) + x2l * self.b2) - y1l * self.a1);
            let yr = xr * self.b0 + (((x1r * self.b1 - y2r * self.a2) + x2r * self.b2) - y1r * self.a1);
            out[2 * k] = yl as f32;
            out[2 * k + 1] = yr as f32;
            x2l = x1l;
            x2r = x1r;
            x1l = xl;
            x1r = xr;
            y2l = y1l;
            y2r = y1r;
            y1l = yl;
            y1r = yr;
        }
        self.s = [x1l, x1r, x2l, x2r, y1l, y1r, y2l, y2r];
        for v in &mut self.s {
            *v = flush_to_float(*v);
        }
    }

    fn run32_in_place(&mut self, buf: &mut [f32], n: usize) {
        let [mut x1l, mut x1r, mut x2l, mut x2r, mut y1l, mut y1r, mut y2l, mut y2r] = self.s;
        for k in 0..n {
            let xl = buf[2 * k] as f64;
            let xr = buf[2 * k + 1] as f64;
            let yl = xl * self.b0 + (((x1l * self.b1 - y2l * self.a2) + x2l * self.b2) - y1l * self.a1);
            let yr = xr * self.b0 + (((x1r * self.b1 - y2r * self.a2) + x2r * self.b2) - y1r * self.a1);
            buf[2 * k] = yl as f32;
            buf[2 * k + 1] = yr as f32;
            x2l = x1l;
            x2r = x1r;
            x1l = xl;
            x1r = xr;
            y2l = y1l;
            y2r = y1r;
            y1l = yl;
            y1r = yr;
        }
        self.s = [x1l, x1r, x2l, x2r, y1l, y1r, y2l, y2r];
        for v in &mut self.s {
            *v = flush_to_float(*v);
        }
    }

    fn run32_mono_in_place(&mut self, buf: &mut [f32], n: usize) {
        let [mut x1, _, mut x2, _, mut y1, _, mut y2, _] = self.s;
        for k in 0..n {
            let x = buf[k] as f64;
            let y = x * self.b0 + (((x1 * self.b1 - y2 * self.a2) + x2 * self.b2) - y1 * self.a1);
            buf[k] = y as f32;
            x2 = x1;
            x1 = x;
            y2 = y1;
            y1 = y;
        }
        self.s[0] = x1;
        self.s[2] = x2;
        self.s[4] = y1;
        self.s[6] = y2;
        for v in &mut self.s {
            *v = flush_to_float(*v);
        }
    }
}

// --- polyphase all-pass half-band pair (two 3-section all-pass chains) -------------------------------

const HALF_A: [f64; 3] = [0.14737711360104661, 0.48246854276970014, 0.88300502576937312];
const HALF_B: [f64; 3] = [0.039151597734460045, 0.30264684832849342, 0.6746159185469639];

#[derive(Clone, Copy, Default)]
struct HalfBand {
    s: [[f64; 2]; 12],
}

impl HalfBand {
    fn clear(&mut self) {
        self.s = [[0.0; 2]; 12];
    }

    fn round_state(&mut self) {
        for i in 0..6 {
            for c in 0..2 {
                self.s[i][c] = flush_to_float(self.s[i][c]);
            }
        }
    }

    /// n frames in → 2n frames out
    fn up(&mut self, input: &[f32], out: &mut [f32], n: usize) {
        for k in 0..n {
            for c in 0..2 {
                let x = input[2 * k + c] as f64;
                let t0 = self.s[6][c] + (x - self.s[0][c]) * HALF_A[0];
                self.s[6][c] = x;
                self.s[0][c] = t0;
                let t3 = self.s[9][c] + (x - self.s[3][c]) * HALF_B[0];
                self.s[9][c] = x;
                self.s[3][c] = t3;
                let t1 = self.s[7][c] + (self.s[0][c] - self.s[1][c]) * HALF_A[1];
                self.s[7][c] = self.s[0][c];
                self.s[1][c] = t1;
                let t4 = self.s[10][c] + (self.s[3][c] - self.s[4][c]) * HALF_B[1];
                self.s[10][c] = self.s[3][c];
                self.s[4][c] = t4;
                let t2 = self.s[8][c] + (self.s[1][c] - self.s[2][c]) * HALF_A[2];
                self.s[2][c] = t2;
                let t5 = self.s[11][c] + (self.s[4][c] - self.s[5][c]) * HALF_B[2];
                self.s[5][c] = t5;
                out[4 * k + 2 + c] = t2 as f32;
                out[4 * k + c] = t5 as f32;
                self.s[8][c] = self.s[1][c];
                self.s[11][c] = self.s[4][c];
            }
        }
        self.round_state();
    }

    /// 2n frames in → n frames out
    fn down(&mut self, input: &[f32], out: &mut [f32], n: usize) {
        for k in 0..n {
            for c in 0..2 {
                let x0 = input[4 * k + c] as f64;
                let x1 = input[4 * k + 2 + c] as f64;
                let t0 = self.s[6][c] + (x0 - self.s[0][c]) * HALF_A[0];
                self.s[6][c] = x0;
                self.s[0][c] = t0;
                let t3 = self.s[9][c] + (x1 - self.s[3][c]) * HALF_B[0];
                self.s[9][c] = x1;
                self.s[3][c] = t3;
                let t1 = self.s[7][c] + (self.s[0][c] - self.s[1][c]) * HALF_A[1];
                self.s[7][c] = self.s[0][c];
                self.s[1][c] = t1;
                let t4 = self.s[10][c] + (self.s[3][c] - self.s[4][c]) * HALF_B[1];
                self.s[10][c] = self.s[3][c];
                self.s[4][c] = t4;
                let t2 = self.s[8][c] + (self.s[1][c] - self.s[2][c]) * HALF_A[2];
                self.s[8][c] = self.s[1][c];
                self.s[2][c] = t2;
                let t5 = self.s[11][c] + (self.s[4][c] - self.s[5][c]) * HALF_B[2];
                self.s[11][c] = self.s[4][c];
                self.s[5][c] = t5;
                out[2 * k + c] = ((t5 + t2) * 0.5) as f32;
            }
        }
        self.round_state();
    }
}

// --- followers --------------------------------------------------------------------------------------

/// maximum over the current sample and the W − 1 previous ones (van Herk / Gil-Werman)
#[derive(Clone, Debug, Default)]
struct SlidingMax {
    window: usize,
    /// the current chunk's inputs at [0, pos), the previous chunk's at [pos, W)
    ring: Vec<f32>,
    /// [q] = max of the previous chunk's inputs q…W − 1; [W] = −∞
    suffix: Vec<f32>,
    pos: usize,
    /// samples still to come whose window holds a NaN
    nan_left: usize,
    /// max of the current chunk's inputs so far
    run: f32,
}

impl SlidingMax {
    fn setup(&mut self, w: i32) {
        self.window = w.max(1) as usize;
        self.ring = vec![0.0; self.window];
        self.suffix = vec![0.0; self.window + 1];
        self.clear();
    }
    fn clear(&mut self) {
        self.ring.fill(0.0);
        self.suffix.fill(0.0);
        if let Some(last) = self.suffix.last_mut() {
            *last = f32::NEG_INFINITY;
        }
        self.pos = 0;
        self.nan_left = 0;
        self.run = 0.0;
    }
    fn take_over(&mut self, o: &SlidingMax) -> bool {
        if o.window != self.window || o.ring.len() != self.ring.len() || o.suffix.len() != self.suffix.len() {
            return false;
        }
        self.ring.copy_from_slice(&o.ring);
        self.suffix.copy_from_slice(&o.suffix);
        self.pos = o.pos;
        self.nan_left = o.nan_left;
        self.run = o.run;
        true
    }

    fn process(&mut self, e: &mut [f32]) {
        let w = self.window;
        if w <= 1 {
            return;
        }
        let n = e.len();
        let mut k = 0;
        while k < n {
            let seg = (n - k).min(w - self.pos);
            let x = &mut e[k..k + seg];
            let mut nan = self.nan_left > 0;
            for v in x.iter() {
                nan |= *v != *v;
            }
            let mut g = if self.pos == 0 { x[0] } else { self.run };
            if !nan {
                for i in 0..seg {
                    let j = self.pos + i;
                    let v = x[i];
                    self.ring[j] = v;
                    g = if g < v { v } else { g };
                    let t = self.suffix[j + 1];
                    x[i] = if g < t { t } else { g };
                }
            } else {
                for i in 0..seg {
                    let j = self.pos + i;
                    let v = x[i];
                    self.ring[j] = v;
                    g = if g < v { v } else { g };
                    if v != v {
                        self.nan_left = w;
                    } else {
                        let mut m = v;
                        for d in 1..w {
                            let idx = if j >= d { j - d } else { j + w - d };
                            let u = self.ring[idx];
                            if u != u {
                                break;
                            }
                            m = if m < u { u } else { m };
                        }
                        x[i] = m;
                    }
                    if self.nan_left > 0 {
                        self.nan_left -= 1;
                    }
                }
            }
            self.run = g;
            self.pos += seg;
            k += seg;
            if self.pos == w {
                let mut m = self.ring[w - 1];
                self.suffix[w - 1] = m;
                for q in (0..w - 1).rev() {
                    let u = self.ring[q];
                    m = if m < u { u } else { m };
                    self.suffix[q] = m;
                }
                self.pos = 0;
            }
        }
    }
}

/// √(mean over W samples of the input) with a double running sum and a float ring
#[derive(Clone, Debug, Default)]
struct MovingRms {
    window: usize,
    pos: usize,
    ring: Vec<f32>,
    sum: f64,
    scale: f32,
}

impl MovingRms {
    fn setup(&mut self, w: i32) {
        self.window = w.max(1) as usize;
        self.ring = vec![0.0; self.window];
        self.scale = (1.0 / (self.window * 2) as f64) as f32;
        self.clear();
    }
    fn clear(&mut self) {
        self.ring.fill(0.0);
        self.pos = 0;
        self.sum = 0.0;
    }
    /// e: L² + R² in, rms out
    fn run(&mut self, e: &mut [f32]) {
        let mut s = self.sum;
        let mut p = self.pos;
        for v in e.iter_mut() {
            p += 1;
            if self.window <= p {
                p = 0;
            }
            s = (s - self.ring[p] as f64) + *v as f64;
            self.ring[p] = *v;
            *v = (s * self.scale as f64) as f32;
        }
        self.sum = s;
        self.pos = p;
        for v in e.iter_mut() {
            *v = v.max(0.0).sqrt();
        }
    }
}

/// one-pole attack/release stage, running value in double precision
#[derive(Clone, Copy, Debug, Default)]
struct Smoother {
    ca: f64,
    cr: f64,
    y: f64,
    single: bool,
}

impl Smoother {
    // the stage-by-stage reference; the engine uses the one-pass `run_smoothers`
    #[allow(dead_code)]
    fn run(&mut self, e: &mut [f32]) {
        let mut v = self.y;
        if !self.single {
            for x in e.iter_mut() {
                let xf = *x as f64;
                let c = if xf >= v { self.ca } else { self.cr };
                v = xf + c * (v - xf);
                *x = v as f32;
            }
        } else {
            for x in e.iter_mut() {
                let xf = *x as f64;
                v = (v - xf) * self.ca + xf;
                *x = v as f32;
            }
        }
        if !((TINY as f64) < v.abs()) {
            v = 0.0;
        }
        self.y = v;
    }
}

/// count stages of a smoother over e[0…n) in one pass
fn run_smoothers(stages: &mut [Smoother; SMOOTHER_STAGES], count: usize, e: &mut [f32]) {
    if count == 0 {
        return;
    }
    let mut v = [0.0f64; SMOOTHER_STAGES];
    let mut ca = [0.0f64; SMOOTHER_STAGES];
    let mut cr = [0.0f64; SMOOTHER_STAGES];
    for i in 0..SMOOTHER_STAGES {
        v[i] = stages[i].y;
        ca[i] = stages[i].ca;
        cr[i] = stages[i].cr;
    }
    for x in e.iter_mut() {
        let mut f = *x;
        for i in 0..count {
            let x = f as f64;
            let c = if x >= v[i] { ca[i] } else { cr[i] };
            v[i] = (v[i] - x) * c + x;
            f = v[i] as f32;
        }
        *x = f;
    }
    for i in 0..count {
        let mut y = v[i];
        if !((TINY as f64) < y.abs()) {
            y = 0.0;
        }
        stages[i].y = y;
    }
}

/// stage count round(order + 0.5), each stage t/√order, the last one scaled by its fractional part
fn setup_smoother(
    stages: &mut [Smoother; SMOOTHER_STAGES],
    mut att: f64,
    mut att_order: f64,
    mut rel: f64,
    rel_order: f64,
) -> usize {
    if att_order <= 1.0 {
        att_order = 1.0;
    }
    let ro = if 1.0 < rel_order { rel_order } else { 1.0 };
    let n1 = (att_order + 0.5).round_ties_even() as i32;
    let n2 = (ro + 0.5).round_ties_even() as i32;
    let n = n1.max(n2).min(SMOOTHER_STAGES as i32) as usize;
    att /= att_order.sqrt();
    rel /= ro.sqrt();
    for i in 0..n {
        let i = i as i32;
        if n1 - 1 <= i {
            att = if i < n1 { att * (1.0 - (n1 as f64 - att_order)) } else { 0.0 };
        }
        if n2 - 1 <= i {
            rel = if i < n2 { rel * (1.0 - (n2 as f64 - ro)) } else { 0.0 };
        }
        let mut ca = 0.0;
        let mut cr = 0.0;
        if 0.0 < att {
            ca = (LN_HUNDREDTH / att.max(1.0)).exp();
        }
        if 0.0 < rel {
            cr = (LN_HUNDREDTH / rel.max(1.0)).exp();
        }
        let st = &mut stages[i as usize];
        st.ca = ca;
        st.cr = cr;
        st.single = ca == cr;
        st.y = 0.0;
    }
    n
}

// --- gain ramps: linear over the block, slope limited to 44.1/fs per sample --------------------------

fn ramp(current: &mut f32, target: f32, max_slope: f32, n: usize, start: &mut f32) -> f32 {
    *start = *current;
    let mut d = target - *start;
    if d != 0.0 {
        *current = target;
        d /= n as f32;
        if max_slope < d.abs() {
            d = max_slope.copysign(d);
            *current = *start + d * n as f32;
            if current.abs() < 1e-30 {
                *current = 0.0;
            }
        }
    }
    d
}

/// per-sample gains of a ramp, two interleaved accumulators (even/odd samples) as the engine sums them
fn ramp_gains(g: f32, d: f32, n: usize, gg: &mut [f32]) {
    let mut ge = g + 0.0;
    let mut go = g + d;
    let d2 = d + d;
    let mut k = 0;
    while k + 8 <= n {
        gg[k] = ge;
        gg[k + 1] = go;
        gg[k + 2] = ge + d2;
        gg[k + 3] = go + d2;
        gg[k + 4] = gg[k + 2] + d2;
        gg[k + 5] = gg[k + 3] + d2;
        gg[k + 6] = gg[k + 4] + d2;
        gg[k + 7] = gg[k + 5] + d2;
        ge = gg[k + 6] + d2;
        go = gg[k + 7] + d2;
        k += 8;
    }
    while k < n {
        gg[k] = ge;
        ge += d;
        k += 1;
    }
}

// --- the uniform generator of the installation's IPP (ippsRandUniform_Direct_32f32), bit-exact --------

fn rand_uniform(out: &mut [f32], n: usize, lo: f32, hi: f32, seed: &mut u32) {
    const INC: u32 = 0x3c6e_f373;
    const MUL: u32 = 69069;
    let scale = (hi - lo) as f64 * 2.3283064365387e-10;
    let offset = (lo + hi) as f64 * 0.5;
    let mut r10 = *seed;
    let mut lcg = 0x436c_bae9u32;
    let mut r14 = r10.wrapping_mul(MUL).wrapping_add(INC);
    let mut r12 = r14.wrapping_mul(MUL).wrapping_add(INC);
    let mut borrow: i32 = -1;
    let mut i = 0;
    for _ in 0..n / 2 {
        let t = (r14.wrapping_sub(r12).wrapping_add(borrow as u32)) as i32;
        borrow = if t < 0 { -1 } else { 0 };
        let x1 = (t as u32).wrapping_sub(if borrow != 0 { 18 } else { 0 });
        lcg = lcg.wrapping_mul(MUL);
        let o1 = x1.wrapping_add(lcg).wrapping_add(INC) as i32;
        let t2 = (r10.wrapping_sub(r14).wrapping_add(borrow as u32)) as i32;
        borrow = if t2 < 0 { -1 } else { 0 };
        let x2 = (t2 as u32).wrapping_sub(if borrow != 0 { 18 } else { 0 });
        lcg = lcg.wrapping_add(INC).wrapping_mul(MUL);
        let o2 = x2.wrapping_add(lcg).wrapping_add(INC) as i32;
        lcg = lcg.wrapping_add(INC);
        out[i] = (o1 as f64 * scale + offset) as f32;
        out[i + 1] = (o2 as f64 * scale + offset) as f32;
        i += 2;
        r12 = r10;
        r14 = x1;
        r10 = x2;
    }
    let mut last = r10;
    if (n & 1) != 0 {
        let t = (r14.wrapping_sub(r12).wrapping_add(borrow as u32)) as i32;
        last = (t as u32).wrapping_sub(if t < 0 { 18 } else { 0 });
        lcg = lcg.wrapping_mul(MUL);
        out[i] = ((last.wrapping_add(lcg).wrapping_add(INC) as i32) as f64 * scale + offset) as f32;
    }
    *seed = last;
}

// --- Draft FIFOs (frames of interleaved stereo) ------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Fifo {
    buf: [f32; 2 * FIFO_FRAMES],
    pos: usize,
}

impl Default for Fifo {
    fn default() -> Self {
        Self { buf: [0.0; 2 * FIFO_FRAMES], pos: 0 }
    }
}

impl Fifo {
    /// input side: releases whole multiples of 16 frames into `out`; returns how many
    fn push(&mut self, input: &[f32], out: &mut [f32], n: usize) -> usize {
        let k = (FIFO_FRAMES - self.pos).min(n);
        self.buf[2 * self.pos..2 * (self.pos + k)].copy_from_slice(&input[..2 * k]);
        self.pos += k;
        if self.pos < FIFO_FRAMES {
            return 0;
        }
        out[..2 * FIFO_FRAMES].copy_from_slice(&self.buf);
        let r = (n - k) % FIFO_FRAMES;
        let m = n - k - r;
        out[2 * FIFO_FRAMES..2 * FIFO_FRAMES + 2 * m].copy_from_slice(&input[2 * k..2 * (k + m)]);
        self.buf[..2 * r].copy_from_slice(&input[2 * (k + m)..2 * (k + m + r)]);
        self.pos = r;
        FIFO_FRAMES + m
    }

    /// output side: `nout` frames from what is queued, then from `in` (nin frames); the rest is queued
    fn pull(&mut self, input: &[f32], nin: usize, out: &mut [f32], nout: usize) {
        let k = self.pos.min(nout);
        out[..2 * k].copy_from_slice(&self.buf[..2 * k]);
        self.buf.copy_within(2 * k..2 * FIFO_FRAMES, 0);
        self.pos -= k;
        let c = (nout - k).min(nin);
        out[2 * k..2 * (k + c)].copy_from_slice(&input[..2 * c]);
        let rest = nin - c;
        self.buf[2 * self.pos..2 * (self.pos + rest)].copy_from_slice(&input[2 * c..2 * (c + rest)]);
        self.pos += rest;
    }
}

// --- the band voices --------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Voice {
    oct: f64,
    width: f64,
    f: f64,
    bwf: f64,
    pitch: f64,
    pitch_map: f64,
    gain_map: f64,
    pan_map: f64,
    offset_map: f64,
    pan: f32,
    gain: f32,
    inv: f32,
    threshold: f32,
    gain_l: f32,
    gain_r: f32,
    oversample: i32,
    filters: [Biquad; MAX_ORDER],
    peak: SlidingMax,
    rms: MovingRms,
    smoother: [Smoother; SMOOTHER_STAGES],
    stages: usize,
    last: f32,
}

#[derive(Clone)]
struct Band {
    voices: [Voice; MAX_VOICES],
    mod_pass: f64,
    sat_mix: f64,
    hold_mul: f64,
    att_mul: f64,
    rel_mul: f64,
    saturate: bool,
    offset: f32,
    carrier_gain: f32,
    level: usize,
}

impl Default for Band {
    fn default() -> Self {
        Self {
            voices: array::from_fn(|_| Voice::default()),
            mod_pass: 0.0,
            sat_mix: 0.0,
            hold_mul: 1.0,
            att_mul: 1.0,
            rel_mul: 1.0,
            saturate: false,
            offset: 0.0,
            carrier_gain: 0.0,
            level: 0,
        }
    }
}

fn silent(x: &[f32], n: usize) -> bool {
    for v in &x[..2 * n] {
        if v.abs() > 9.99999997e-07 {
            return false;
        }
    }
    true
}

fn saturate_table(t: &[i16], size: usize, e: &mut [f32], dry: f32, wet_gain: f32, sc: f32) {
    // FL's kernel runs on the x87 in extended precision, here f64 (see PORTING.md)
    let t = &t[1..];
    let scale = sc as f64 * size as f64;
    let wet = wet_gain as f64 * 3.0517578125e-05f64;
    let dry_gain = dry as f64;
    for v in e.iter_mut() {
        let x = *v as f64;
        let f = x * scale;
        let mut y = 0.0f64;
        if f.abs() < 2147483648.0 {
            let i = f.trunc() as i64;
            let fr = f - i as f64;
            let j = i.unsigned_abs().min(size as u64) as usize;
            let a = t[j] as f64;
            let b = t[j + 1] as f64;
            y = if i >= 0 { a + (b - a) * fr } else { -(a - (b - a) * fr) };
        }
        *v = (x * dry_gain + y * wet) as f32;
    }
}

fn add_ramped(src: &[f32], start: f32, d: f32, out: &mut [f32], gains: &mut [f32], m: usize) {
    if d == 0.0 {
        if start != 0.0 {
            if start == 1.0 {
                for k in 0..2 * m {
                    out[k] += src[k];
                }
            } else {
                for k in 0..2 * m {
                    out[k] = src[k] * start + out[k];
                }
            }
        }
    } else {
        ramp_gains(start, d, m, gains);
        for k in 0..m {
            out[2 * k] = src[2 * k] * gains[k] + out[2 * k];
            out[2 * k + 1] = src[2 * k + 1] * gains[k] + out[2 * k + 1];
        }
    }
}

// --- the engine -------------------------------------------------------------------------------------

pub struct Engine {
    st: State,
    fs: f64,
    w0: f64,
    max_block: usize,
    max_slope: f32,
    draft: bool,
    /// signal levels in use: 5 with Draft, 1 without
    levels: usize,

    bands: Vec<Band>,
    band_count: usize,
    unison: i32,
    order: usize,
    wet: f32,
    wet_now: f32,
    car_pass: f32,
    car_pass_now: f32,
    mod_pass: f32,
    mod_pass_now: f32,
    noise_amp: f32,
    width_factor: f32,
    flat: f64,
    att_order: f64,
    rel_order: f64,
    mod_hp_filters: [Biquad; 2],
    car_lp_filters: [Biquad; 2],
    noise_hp_filters: [Biquad; 2],
    mod_hp_count: usize,
    car_lp_count: usize,
    noise_hp_count: usize,
    analysis: [[HalfBand; LEVEL_COUNT]; 2],
    synthesis: [HalfBand; LEVEL_COUNT],
    tail: usize,
    tail_count: i32,
    tail_max: f32,

    // contour: consonant (zero-crossing) detector and/or carrier → 12 ms peak → 16/44 ms smoother
    contour: bool,
    contour_peak: SlidingMax,
    contour_smoother: [Smoother; SMOOTHER_STAGES],
    contour_stages: usize,
    consonant_hp: Biquad,
    zc_window: usize,
    zc_pos: usize,
    zc_count: i32,
    zc_offset: f32,
    zc_prev: f32,
    zc_ring: Vec<i32>,

    seed: u32,
    /// index 0 and size + 2 are guards
    sat_table: Vec<i16>,
    sat_size: usize,

    fifo_in: [Fifo; 2],
    fifo_out: Fifo,
    /// after a Flush the gains jump to their targets
    snap: bool,

    level: [[Vec<f64>; LEVEL_COUNT]; 2],
    acc: [Vec<f64>; LEVEL_COUNT],
    touched: [bool; LEVEL_COUNT],
    tmp64b: Vec<f64>,
    voice_out: Vec<f64>,
    os_out: Vec<f64>,
    tmp32: Vec<f32>,
    env: Vec<f32>,
    env_sum: Vec<f32>,
    x32a: Vec<f32>,
    x32b: Vec<f32>,
    voc: Vec<f32>,
    out_buf: Vec<f32>,
    mod_pass_buf: Vec<f32>,
    car_pass_buf: Vec<f32>,
    noise: Vec<f32>,
    contour_buf: Vec<f32>,
    mono: Vec<f32>,
    car_buf: Vec<f32>,
    mod_buf: Vec<f32>,
    gains: Vec<f32>,

    maps: [MapReader; 13],

    reuse_bands: bool,
    keep_all_filters: bool,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            st: State::default(),
            fs: 44100.0,
            w0: 0.0,
            max_block: 0,
            max_slope: 0.001,
            draft: false,
            levels: 1,
            bands: Vec::new(),
            band_count: 0,
            unison: 0,
            order: 2,
            wet: 0.0,
            wet_now: 0.0,
            car_pass: 0.0,
            car_pass_now: 0.0,
            mod_pass: 0.0,
            mod_pass_now: 0.0,
            noise_amp: 0.0,
            width_factor: 0.0,
            flat: 0.0,
            att_order: 1.0,
            rel_order: 1.0,
            mod_hp_filters: [Biquad::default(); 2],
            car_lp_filters: [Biquad::default(); 2],
            noise_hp_filters: [Biquad::default(); 2],
            mod_hp_count: 0,
            car_lp_count: 0,
            noise_hp_count: 0,
            analysis: [[HalfBand::default(); LEVEL_COUNT]; 2],
            synthesis: [HalfBand::default(); LEVEL_COUNT],
            tail: NO_TAIL,
            tail_count: 0,
            tail_max: 0.0,
            contour: false,
            contour_peak: SlidingMax::default(),
            contour_smoother: [Smoother::default(); SMOOTHER_STAGES],
            contour_stages: 0,
            consonant_hp: Biquad::default(),
            zc_window: 1,
            zc_pos: 0,
            zc_count: 0,
            zc_offset: 0.0,
            zc_prev: 0.0,
            zc_ring: Vec::new(),
            seed: 0,
            sat_table: Vec::new(),
            sat_size: 0x3fff,
            fifo_in: [Fifo::default(); 2],
            fifo_out: Fifo::default(),
            snap: false,
            level: array::from_fn(|_| array::from_fn(|_| Vec::new())),
            acc: array::from_fn(|_| Vec::new()),
            touched: [false; LEVEL_COUNT],
            tmp64b: Vec::new(),
            voice_out: Vec::new(),
            os_out: Vec::new(),
            tmp32: Vec::new(),
            env: Vec::new(),
            env_sum: Vec::new(),
            x32a: Vec::new(),
            x32b: Vec::new(),
            voc: Vec::new(),
            out_buf: Vec::new(),
            mod_pass_buf: Vec::new(),
            car_pass_buf: Vec::new(),
            noise: Vec::new(),
            contour_buf: Vec::new(),
            mono: Vec::new(),
            car_buf: Vec::new(),
            mod_buf: Vec::new(),
            gains: Vec::new(),
            maps: array::from_fn(|_| MapReader::empty()),
            reuse_bands: false,
            keep_all_filters: false,
        }
    }

    fn map(&self, m: usize, x: f64) -> f64 {
        self.maps[m].at(x)
    }

    fn voice_buf(voice_out: &mut [f64], slot: usize) -> &mut [f64] {
        let stride = voice_out.len() / MAX_VOICES;
        &mut voice_out[slot * stride..(slot + 1) * stride]
    }

    fn setup_bands(&mut self) {
        let n = self.st.bands;
        let fat = self.st.unison;
        let nbands = n as usize;
        self.band_count = nbands;
        self.unison = fat;
        self.order = self.st.order as usize;
        let mut bands = std::mem::take(&mut self.bands);
        if !(self.reuse_bands && bands.len() == nbands) {
            bands = vec![Band::default(); nbands];
        }
        let scale = freq_scale();
        let p = self.st.params;
        self.width_factor = ((((p[14] as f32 * 0.00100000005f32) as f64 * 5.0f64.ln()).exp() - 1.0) as f32) * 0.5f32;
        self.flat = (p[15] as f32 * 0.00999999978f32) as f64;
        self.att_order = pow_float(2.0, p[10] as f32 * 0.00100000005f32) as f64;
        self.rel_order = pow_float(2.0, p[12] as f32 * 0.00100000005f32) as f64;
        let c2 = (0.057762265046662105 * -33.0f64).exp() * 440.0;
        let order = self.order;
        let flat = self.flat;
        let inv_order_span = if order > 1 { 1.0 / (order - 1) as f64 } else { 0.0 };
        // unison detune per voice (v = 0, −1, −2, …) for U = 1…4
        const DETUNE: [f32; 30] = [
            0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0, 0.0, -1.0,
            0.333333343, -0.333333343, 1.0, 0.0, -1.0, 0.5, 0.0, -0.5, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        let hold_mode = self.st.hold_mode;
        let map_axis = self.st.map_axis;
        let subtractive = self.st.subtractive_gate;
        let min_times = self.st.min_times;
        let fs = self.fs;
        let w0 = self.w0;

        for v in -fat..2 {
            let mut g0 = (hold_mode == 1) as i32 as f64 * 0.5 + 1.0;
            if order > 1 {
                g0 /= order as f64 - flat * (order - 1) as f64;
            }
            let q = (4.0 / (nbands as f64).sqrt()).sqrt();
            g0 = g0 * q * pow_float(2.0, (order - 1) as f32) as f64 * 3.0;
            for b in 0..nbands {
                let slot = (v + 4) as usize;
                let mut f = scale.to_hz(self.map(8, b as f64 / (nbands - 1) as f64));
                if f <= 20.0 {
                    f = 20.0;
                }
                let mut pos = [scale.to_y(f), scale.to_y(f)];
                bands[b].voices[slot].f = f;
                if v < 1 {
                    let pitch_map = self.map(10, pos[0]) * -2.0;
                    let mut t = pitch_map;
                    if fat > 0 {
                        t += (DETUNE[(fat * 5 + (-v)) as usize] * p[18] as f32 * 0.00100000005f32) as f64;
                    }
                    let pitch = (((p[17] as f64 * -0.0008333333333333334) + t) * LN2).exp();
                    pos[1] = scale.to_y(f * pitch);
                    let gain_map = curve3(self.map(0, pos[map_axis[0] as usize]));
                    let pan_map = self.map(1, pos[map_axis[1] as usize]) * 2.0;
                    let offset_map = {
                        let m = self.map(2, pos[map_axis[2] as usize]) * 2.0;
                        let e = (m.abs() as f32 as f64 * 1025.0f64.ln()).exp();
                        let sign = if m == 0.0 { 0.0 } else if m < 0.0 { -1.0 } else { 1.0 };
                        (((e - 1.0) as f32 / 1024.0f32) * sign as f32) as f64
                    };
                    {
                        let m = self.map(11, pos[map_axis[11] as usize]);
                        if m == 0.0 {
                            bands[b].saturate = false;
                        } else {
                            bands[b].saturate = true;
                            bands[b].sat_mix = m;
                        }
                    }
                    bands[b].hold_mul =
                        pow_float(2.0, (self.map(5, pos[map_axis[5] as usize]) * 6.0) as f32) as f64 * 0.125;
                    bands[b].att_mul =
                        pow_float(2.0, (self.map(6, pos[map_axis[6] as usize]) * 6.0) as f32) as f64 * 0.125;
                    bands[b].rel_mul =
                        pow_float(2.0, (self.map(7, pos[map_axis[7] as usize]) * 6.0) as f32) as f64 * 0.125;
                    bands[b].mod_pass =
                        (curve3(self.map(4, pos[map_axis[4] as usize])) as f32 * 0.5f32) as f64;
                    let threshold = {
                        let m = self.map(3, pos[1]); // the gate map is always read at the shifted position
                        let e = (m as f32 as f64 * 1025.0f64.ln()).exp();
                        ((e - 1.0) as f32 as f64 * 0.0009765625) as f32
                    };
                    let u = &mut bands[b].voices[slot];
                    u.pitch_map = pitch_map;
                    u.pitch = pitch;
                    u.gain_map = gain_map;
                    u.pan_map = pan_map;
                    u.offset_map = offset_map;
                    u.threshold = threshold;
                    u.bwf = pow_float(2.0, p[16] as f32 * 0.00100000005f32) as f64 * 0.25;
                    u.gain = (g0 * u.gain_map) as f32;
                    u.pan = u.pan_map as f32;
                    let off = u.offset_map as f32;
                    bands[b].offset = off;
                    if map_axis[9] != 0 {
                        pos[0] = pos[1];
                    }
                } else {
                    let u = &mut bands[b].voices[slot];
                    u.gain = g0 as f32;
                    u.pitch = 1.0;
                    u.bwf = 1.0;
                }
                let w9 = pow_float(2.0, (self.map(9, pos[0]) * 4.0) as f32);
                let u = &mut bands[b].voices[slot];
                u.bwf = u.bwf * self.width_factor as f64 * 0.25 * w9 as f64;
                u.oct = (u.f / c2).ln() * 1.4426950408889634;
            }
            for b in 0..nbands {
                let slot = (v + 4) as usize;
                let oct = bands[b].voices[slot].oct;
                let mut d = 0.0;
                if b > 0 {
                    d = 0.0 + (bands[b - 1].voices[slot].oct - oct).abs();
                }
                if b < nbands - 1 {
                    d += (bands[b + 1].voices[slot].oct - oct).abs();
                    if b > 0 {
                        d *= 0.5f32 as f64;
                    }
                }
                let bwf = bands[b].voices[slot].bwf;
                d *= bwf;
                let mut w = 0.016666666666666666;
                if 0.016666666666666666 <= d {
                    w = if 8.0 < d { 8.0 } else { d };
                }
                let g = (1.0 / w).sqrt();
                if v < 1 {
                    bands[b].mod_pass = bands[b].mod_pass * g0 * g * 0.25;
                }
                let u = &mut bands[b].voices[slot];
                u.width = w;
                u.gain = (u.gain as f64 * g) as f32;
                let mut gg = u.gain;
                if gg <= 1.52587890625e-05 {
                    gg = 1.52587890625e-05;
                }
                u.inv = 1.0 / gg;
                u.threshold *= u.inv;
                if subtractive {
                    u.threshold = -u.threshold;
                }
                for i in 0..order {
                    let qq = &mut u.filters[i];
                    let ww = u.width * order as f64;
                    let mut bw = 2.0;
                    if ww < 2.0 {
                        bw = ww;
                    }
                    qq.bw = bw as f32;
                    let mut off = 0.0;
                    if order > 1 {
                        qq.bw = (qq.bw as f64 / (flat * 0.5 + 1.0)) as f32;
                        off = ((i % order) as f64 * inv_order_span - 0.5) * flat * qq.bw as f64;
                        if order == 3 {
                            if i != 1 {
                                qq.bw *= 0.5;
                            }
                        } else if order == 4 && (i == 0 || i == 3) {
                            qq.bw = (qq.bw as f64 * 0.36363636363636365) as f32;
                        }
                    }
                    let pitch = u.pitch;
                    let oct = u.oct;
                    qq.f = (c2 * pitch * ((oct + off) * LN2).exp()) as f32;
                    qq.s = [0.0; 8];
                }
            }
        }

        let time_of = |value: i32| -> f64 {
            ((dmath::exp((value as f32 * 9.99999975e-05f32) as f64 * 501.0f64.ln()) - 1.0) as f32) as f64
        };
        let att = time_of(p[9]) * 2.0 * 0.001;
        let rel = time_of(p[11]) * 2.0 * 0.001 * fs * 2.0;
        let hold_t = time_of(p[8]) * 2.0 * 0.001 * fs * 0.25;
        self.tail_max = 0.0;
        for b in 0..nbands {
            let carrier_gain = bands[b].voices[5].gain;
            bands[b].carrier_gain = carrier_gain;
            bands[b].offset *= carrier_gain;

            // oversampling per voice (any edge above 11 050 Hz) and, in Draft, the band's octave level
            let mut rr = 0.0;
            for v in -fat..2 {
                let slot = (v + 4) as usize;
                let u = &mut bands[b].voices[slot];
                let mut mx = 0.0;
                for i in 0..order {
                    let e = u.filters[i].f as f64 * (((u.filters[i].bw * 2.0f32) as f64) * LN2).exp();
                    if mx <= e {
                        mx = e;
                    }
                }
                u.oversample = (11050.0 < mx) as i32 + 1;
                let mut r = 11050.0;
                if u.oversample < 2 {
                    r = rr;
                    if rr <= mx {
                        r = mx;
                    }
                }
                rr = r;
            }
            let mut level = 0usize;
            if self.draft {
                while level < 4 && (rr * (1u32 << (level + 1)) as f64) < 11050.0 {
                    level += 1;
                }
            }
            bands[b].level = level;
            let dec = 1.0 / (1u32 << level) as f64;

            for v in -fat..1 {
                let slot = (v + 4) as usize;
                let band_saturate = bands[b].saturate;
                let band_hold_mul = bands[b].hold_mul;
                let band_att_mul = bands[b].att_mul;
                let band_rel_mul = bands[b].rel_mul;
                let carrier_filter0 = bands[b].voices[5].filters[0];
                let u = &mut bands[b].voices[slot];
                if fat > 0 {
                    u.pan = (u.pan as f64
                        + (((b as i32 - v) % (fat + 1)) as f64 / fat as f64 - 0.5)
                            * p[19] as f64
                            * 0.0078125f32 as f64)
                        as f32;
                }
                let gs = if band_saturate { 1.0 } else { u.gain as f64 };
                let pan = u.pan.clamp(-1.0, 1.0);
                let gain = (gs * carrier_gain as f64 / (fat + 1) as f64) as f32;
                if !pan.is_sign_negative() {
                    u.gain_r = gain;
                    u.gain_l = (1.0f32 - pan) * gain;
                } else {
                    u.gain_l = gain;
                    u.gain_r = (pan + 1.0f32) * gain;
                }

                let mut min_t = 0.0;
                if min_times {
                    let qq = u.filters[0];
                    let e = qq.f as f64 * ((-3.0f32 - qq.bw) as f64 * LN2).exp();
                    let mut c = 40.0;
                    if 40.0 <= e {
                        c = if 16000.0 < e { 16000.0 } else { e };
                    }
                    min_t = fs / c;
                    if hold_mode == 1 {
                        min_t *= 2.0;
                    }
                }
                let mut hold_s = hold_t * band_hold_mul;
                if hold_s <= min_t {
                    hold_s = min_t;
                }
                hold_s *= dec;
                if hold_mode == 0 {
                    u.peak.setup(hold_s.round_ties_even() as i32);
                } else {
                    u.rms.setup(hold_s.round_ties_even() as i32);
                }

                let mut min_t2 = 0.0;
                if min_times {
                    let qq = carrier_filter0;
                    let e = qq.f as f64 * ((qq.bw as f32 * -1.0f32) as f64 * LN2).exp();
                    let mut c = 40.0;
                    if 40.0 <= e {
                        c = if 800.0 < e { 800.0 } else { e };
                    }
                    min_t2 = fs / c;
                }
                let mut a = att * fs * band_att_mul;
                if a <= min_t2 {
                    a = min_t2;
                }
                let mut rl = rel * band_rel_mul;
                if rl <= min_t2 {
                    rl = min_t2;
                }
                rl *= dec;
                u.stages = setup_smoother(&mut u.smoother, a * dec, self.att_order, rl, self.rel_order);
                u.last = 0.0;
                let t = (hold_s + rl) as f32;
                if self.tail_max <= t {
                    self.tail_max = t;
                }
            }
            for v in -fat..2 {
                let slot = (v + 4) as usize;
                let u = &mut bands[b].voices[slot];
                let oversample = u.oversample;
                for i in 0..order {
                    let qq = &mut u.filters[i];
                    let mut f2 = ((qq.f * (1u32 << level) as f32) / oversample as f32) as f64;
                    let cap = fs * 0.4;
                    if cap <= f2 {
                        f2 = cap;
                    }
                    qq.f = f2 as f32;
                    qq.band_pass(w0);
                }
            }
        }
        self.bands = bands;
    }

    fn setup_pass_filters(&mut self) {
        const Q: [f64; 2] = [0.356510361215121, 0.943792598854838];
        let hz = |v: i32| -> f32 {
            ((((v as f64 * 375.0f64.ln()) / (2.0f64.ln() * 65536.0)) * LN2).exp() * 40.0) as f32
        };
        let w0 = self.w0;
        let p = self.st.params;
        let design = |f: &mut [Biquad; 2], count: &mut usize, on: bool, high: bool, v: i32| {
            *count = if on { 2 } else { 0 };
            for i in 0..2 {
                if !on {
                    break;
                }
                f[i] = Biquad::default();
                f[i].f = hz(v);
                f[i].low_high_pass(high, w0, Q[i]);
            }
        };
        design(&mut self.mod_hp_filters, &mut self.mod_hp_count, p[3] != 0, true, p[3]);
        design(&mut self.car_lp_filters, &mut self.car_lp_count, p[5] != 0x10000, false, p[5]);
        design(&mut self.noise_hp_filters, &mut self.noise_hp_count, p[7] != 0, true, p[7]);
    }

    /// 16 384-step shaping table from the saturation-curve map (log-spaced x)
    fn setup_saturation(&mut self) {
        let n = self.sat_size;
        self.sat_table = vec![0i16; n + 4];
        let step = 4.0 / n as f64;
        let mut x = 0.0;
        let mut cursor = self.maps[12].begin(); // one cursor stepped along the table, as FL builds it
        for i in 0..=n {
            let m = curve3(cursor.value);
            let v = (m * 8191.75).round_ties_even().clamp(-32768.0, 32767.0);
            self.sat_table[1 + i] = v as i16;
            let l = dmath::ln(((((i + 1) as f64 * step) as f32) * 2.0f32 + 1.0f32) as f64);
            let next = ((l * 0.91023922f64) as f32) as f64 * 0.5;
            self.maps[12].advance(&mut cursor, next - x);
            x = next;
        }
        self.sat_table[0] = self.sat_table[1];
        self.sat_table[n + 2] = self.sat_table[n + 1];
    }

    fn clear(&mut self) {
        for b in 0..self.bands.len() {
            for v in -self.unison..2 {
                let u = &mut self.bands[b].voices[(v + 4) as usize];
                for f in &mut u.filters {
                    f.s = [0.0; 8];
                }
                u.peak.clear();
                u.rms.clear();
                for sm in &mut u.smoother {
                    sm.y = 0.0;
                }
                u.last = 0.0;
            }
        }
        for filters in [&mut self.mod_hp_filters, &mut self.car_lp_filters, &mut self.noise_hp_filters] {
            for f in filters {
                f.s = [0.0; 8];
            }
        }
        for side in &mut self.analysis {
            for h in side {
                h.clear();
            }
        }
        for h in &mut self.synthesis {
            h.clear();
        }
        self.contour_peak.clear();
        for sm in &mut self.contour_smoother {
            sm.y = 0.0;
        }
        self.consonant_hp.s = [0.0; 8];
        self.zc_ring.fill(0);
        self.zc_pos = 0;
        self.zc_count = 0;
        self.zc_prev = 0.0;
        self.fifo_in = [Fifo::default(); 2];
        self.fifo_out = Fifo::default();
        self.fifo_out.pos = FIFO_FRAMES; // 16 zero frames queued: the Draft latency
        self.seed = 0;
        self.tail_count = 0;
    }

    pub fn take_over(&mut self, o: &Engine) -> bool {
        if o.fs != self.fs
            || o.draft != self.draft
            || o.band_count != self.band_count
            || o.order != self.order
            || o.unison != self.unison
            || o.st.hold_mode != self.st.hold_mode
            || o.max_block != self.max_block
            || o.bands.len() != self.bands.len()
        {
            return false;
        }
        for b in 0..self.bands.len() {
            if self.bands[b].level != o.bands[b].level && !self.keep_all_filters {
                continue; // (filtered at another octave level: that band starts afresh)
            }
            for v in -self.unison..2 {
                let slot = (v + 4) as usize;
                let u = &mut self.bands[b].voices[slot];
                let ou = &o.bands[b].voices[slot];
                if u.oversample == ou.oversample || self.keep_all_filters {
                    for i in 0..self.order {
                        u.filters[i].s = ou.filters[i].s;
                    }
                }
                u.peak.take_over(&ou.peak);
                if u.rms.window == ou.rms.window && u.rms.ring.len() == ou.rms.ring.len() {
                    u.rms.ring.copy_from_slice(&ou.rms.ring);
                    u.rms.pos = ou.rms.pos;
                    u.rms.sum = ou.rms.sum;
                }
                for k in 0..u.smoother.len() {
                    u.smoother[k].y = ou.smoother[k].y;
                }
                u.last = ou.last;
            }
        }
        for i in 0..2 {
            self.mod_hp_filters[i].s = o.mod_hp_filters[i].s;
            self.car_lp_filters[i].s = o.car_lp_filters[i].s;
            self.noise_hp_filters[i].s = o.noise_hp_filters[i].s;
        }
        self.analysis = o.analysis;
        self.synthesis = o.synthesis;
        let zc_ok = self.zc_ring.len() == o.zc_ring.len();
        if self.contour
            && o.contour
            && self.contour_peak.window == o.contour_peak.window
            && zc_ok
            && self.contour_peak.take_over(&o.contour_peak)
        {
            self.zc_ring.copy_from_slice(&o.zc_ring);
            self.contour_smoother = o.contour_smoother;
            self.consonant_hp.s = o.consonant_hp.s;
            self.zc_pos = o.zc_pos;
            self.zc_count = o.zc_count;
            self.zc_prev = o.zc_prev;
        }
        self.fifo_in = o.fifo_in;
        self.fifo_out = o.fifo_out;
        self.seed = o.seed;
        self.tail_count = o.tail_count;
        // the gains glide to the new targets
        self.wet_now = o.wet_now;
        self.car_pass_now = o.car_pass_now;
        self.mod_pass_now = o.mod_pass_now;
        self.snap = o.snap;
        true
    }

    /// the band filters of voices −fat…0 (the modulator, signal 1) and 1 (the carrier, signal 0) of one band
    fn filter_voices(
        band: &mut Band,
        fat: i32,
        lvl: usize,
        n: usize,
        order: usize,
        level: &[[Vec<f64>; LEVEL_COUNT]; 2],
        voice_out: &mut [f64],
        os_out: &mut [f64],
    ) {
        let os_size = os_out.len() / MAX_VOICES;
        let mut nt = 0;
        for slot in (4 - fat as usize)..MAX_VOICES {
            let u = &mut band.voices[slot];
            let sig = if slot == MAX_VOICES - 1 { 0 } else { 1 };
            if u.oversample < 2 {
                let out = Self::voice_buf(voice_out, slot);
                let mut first = true;
                for i in 0..order {
                    if first {
                        u.filters[i].run64(&level[sig][lvl + 1], out, n);
                        first = false;
                    } else {
                        u.filters[i].run64_in_place(out, n);
                    }
                }
            } else {
                let out = &mut os_out[nt * os_size..(nt + 1) * os_size];
                nt += 1;
                let mut first = true;
                for i in 0..order {
                    if first {
                        u.filters[i].run64(&level[sig][0], out, 2 * n);
                        first = false;
                    } else {
                        u.filters[i].run64_in_place(out, 2 * n);
                    }
                }
            }
        }
        // 2× copies, brought back by averaging pairs
        let mut nt = 0;
        for slot in (4 - fat as usize)..MAX_VOICES {
            if band.voices[slot].oversample >= 2 {
                let t = &os_out[nt * os_size..(nt + 1) * os_size];
                nt += 1;
                let out = Self::voice_buf(voice_out, slot);
                for k in 0..n {
                    out[2 * k] = (t[4 * k] + t[4 * k + 2]) * 0.5;
                    out[2 * k + 1] = (t[4 * k + 1] + t[4 * k + 3]) * 0.5;
                }
            }
        }
    }

    /// acc[lv] (+)= a·b, or a·scale without b
    fn accumulate(acc: &mut [Vec<f64>; LEVEL_COUNT], touched: &mut [bool; LEVEL_COUNT], lv: usize, a: &[f64], b: Option<&[f64]>, scale: f64, n2: usize) {
        let d = &mut acc[lv];
        let first = !touched[lv];
        match b {
            Some(b) => {
                if first {
                    for k in 0..n2 {
                        d[k] = a[k] * b[k];
                    }
                } else {
                    for k in 0..n2 {
                        d[k] += a[k] * b[k];
                    }
                }
            }
            None => {
                if first {
                    for k in 0..n2 {
                        d[k] = a[k] * scale;
                    }
                } else {
                    for k in 0..n2 {
                        d[k] += a[k] * scale;
                    }
                }
            }
        }
        touched[lv] = true;
    }

    pub fn prepare(&mut self, state: &State, sample_rate: f64, max_block_frames: usize, draft_mode: bool) {
        self.st = state.clone();
        self.fs = sample_rate;
        self.max_block = max_block_frames.max(16);
        self.w0 = 2.0 * PI / sample_rate;
        self.max_slope = (44.1 / sample_rate) as f32;
        self.draft = draft_mode;
        self.levels = if draft_mode { 5 } else { 1 };
        let p = self.st.params;
        self.wet = curve7(p[0] as f32 * 0.00100000005f32);
        self.car_pass = curve11(p[4], 7.81249983e-05f32) as f32;
        self.contour = (self.st.to_mod || self.st.to_noise) && (self.st.from_car || self.st.from_consonants);
        self.mod_pass = curve11(p[2], 7.81249983e-05f32) as f32;
        if self.st.to_mod && self.st.from_car {
            self.mod_pass = if p[13] == 1 { 0.0 } else { self.mod_pass * 4.0 };
        }
        self.noise_amp = curve7(p[6] as f32 * 7.81249983e-05f32) * 0.5;
        if self.st.to_noise && self.st.from_car {
            self.noise_amp *= 4.0;
        }
        for m in 0..13 {
            self.maps[m] = MapReader::new(&self.st.maps[m], MAP_CENTRE[m]);
        }
        self.setup_bands();
        self.setup_pass_filters();
        self.setup_saturation();
        if self.contour {
            self.contour_peak.setup((sample_rate * 0.012).round_ties_even() as i32);
            self.contour_stages = setup_smoother(
                &mut self.contour_smoother,
                sample_rate * 0.016,
                3.0,
                sample_rate * 0.044,
                3.0,
            );
            self.consonant_hp = Biquad::default();
            self.consonant_hp.f = 90.0;
            let sn = ((self.consonant_hp.f as f64) * self.w0).sin();
            self.consonant_hp.low_high_pass(true, self.w0, sn / sn);
            self.zc_offset = (0.115129255f32 as f64 * -42.0f64).exp() as f32; // 10^(−42/20)
            self.zc_window = 1.max((8.0 * 0.001 * sample_rate).round_ties_even() as i32) as usize;
            self.zc_ring = vec![0; self.zc_window];
        }

        let n = self.max_block + 64;
        for side in &mut self.level {
            for v in side {
                *v = vec![0.0; 4 * n];
            }
        }
        for v in &mut self.acc {
            *v = vec![0.0; 4 * n];
        }
        self.tmp64b = vec![0.0; 4 * n];
        self.voice_out = vec![0.0; MAX_VOICES * 4 * n];
        self.os_out = vec![0.0; MAX_VOICES * 4 * n];
        for v in [&mut self.tmp32, &mut self.x32a, &mut self.x32b] {
            *v = vec![0.0; 4 * n];
        }
        for v in [
            &mut self.env,
            &mut self.env_sum,
            &mut self.voc,
            &mut self.out_buf,
            &mut self.mod_pass_buf,
            &mut self.car_pass_buf,
            &mut self.noise,
            &mut self.contour_buf,
            &mut self.mono,
            &mut self.car_buf,
            &mut self.mod_buf,
            &mut self.gains,
        ] {
            *v = vec![0.0; 2 * n];
        }

        self.tail = if self.st.params[6] == 0 && !self.st.internal_carrier() {
            (sample_rate * 0.5 + self.tail_max as f64 + 16.0).round_ties_even() as usize
        } else {
            NO_TAIL
        };
        self.clear();
        self.snap = false;
        // FL fades the output in when the plugin is created
        self.wet_now = 0.0;
        self.car_pass_now = 0.0;
        self.mod_pass_now = 0.0;
    }

    pub fn flush(&mut self) {
        self.clear();
        self.snap = true;
    }

    pub fn take_over_in_place(&mut self, old: &Engine) -> bool {
        self.keep_all_filters = true;
        let ok = self.take_over(old);
        self.keep_all_filters = false;
        ok
    }

    pub fn latency_samples(&self) -> usize {
        if self.draft { FIFO_FRAMES } else { 0 }
    }

    pub fn max_block(&self) -> usize {
        self.max_block
    }

    pub fn reconfigure(&mut self, state: &State) {
        // what prepare computes from the controls, on the buffers prepare sized
        // (the layout is the same: maps, options, band count, order, unison, Draft)
        self.st.params = state.params;
        let p = self.st.params;
        self.wet = curve7(p[0] as f32 * 0.00100000005f32);
        self.car_pass = curve11(p[4], 7.81249983e-05f32) as f32;
        self.mod_pass = curve11(p[2], 7.81249983e-05f32) as f32;
        if self.st.to_mod && self.st.from_car {
            self.mod_pass = if p[13] == 1 { 0.0 } else { self.mod_pass * 4.0 };
        }
        self.noise_amp = curve7(p[6] as f32 * 7.81249983e-05f32) * 0.5;
        if self.st.to_noise && self.st.from_car {
            self.noise_amp *= 4.0;
        }
        self.reuse_bands = true; // (same band count: the voices keep their buffers' capacity)
        self.setup_bands();
        self.reuse_bands = false;
        self.setup_pass_filters();
        self.tail = if p[6] == 0 && !self.st.internal_carrier() {
            (self.fs * 0.5 + self.tail_max as f64 + 16.0).round_ties_even() as usize
        } else {
            NO_TAIL
        };
        self.clear();
        self.snap = false;
        self.wet_now = 0.0;
        self.car_pass_now = 0.0;
        self.mod_pass_now = 0.0;
    }

    pub fn process(&mut self, own: &[f32], input_mod: &[f32], input_car: &[f32], dst: &mut [f32], n: usize) {
        let fat = self.unison;
        // tail bypass: both inputs silent for long enough → the own input passes and processing is frozen
        if self.tail != NO_TAIL {
            if !silent(input_car, n) || !silent(input_mod, n) {
                self.tail_count = self.tail as i32;
            } else {
                self.tail_count -= n as i32;
            }
            if self.tail_count <= -(n as i32) {
                if !std::ptr::eq(dst.as_ptr(), own.as_ptr()) {
                    dst[..2 * n].copy_from_slice(&own[..2 * n]);
                }
                self.snap = true;
                return;
            }
        }

        // the scratch buffers, owned for the duration of the call (the C++ aliases them freely)
        let mut car_buf = std::mem::take(&mut self.car_buf);
        let mut mod_buf = std::mem::take(&mut self.mod_buf);
        let mut out_buf = std::mem::take(&mut self.out_buf);
        let mut noise = std::mem::take(&mut self.noise);
        let mut contour_buf = std::mem::take(&mut self.contour_buf);
        let mut mono = std::mem::take(&mut self.mono);
        let mut env = std::mem::take(&mut self.env);
        let mut env_sum = std::mem::take(&mut self.env_sum);
        let mut tmp32 = std::mem::take(&mut self.tmp32);
        let mut x32a = std::mem::take(&mut self.x32a);
        let mut x32b = std::mem::take(&mut self.x32b);
        let mut voc = std::mem::take(&mut self.voc);
        let mut mod_pass_buf = std::mem::take(&mut self.mod_pass_buf);
        let mut car_pass_buf = std::mem::take(&mut self.car_pass_buf);
        let mut gains = std::mem::take(&mut self.gains);
        let mut tmp64b = std::mem::take(&mut self.tmp64b);
        let mut voice_out = std::mem::take(&mut self.voice_out);
        let mut os_out = std::mem::take(&mut self.os_out);
        let mut level: [[Vec<f64>; LEVEL_COUNT]; 2] = std::mem::take(&mut self.level);
        let mut acc: [Vec<f64>; LEVEL_COUNT] = std::mem::take(&mut self.acc);

        let mut m = n;
        let c_slice: &[f32];
        let m_slice: &[f32];
        if self.draft {
            m = self.fifo_in[0].push(input_car, &mut car_buf, n);
            self.fifo_in[1].push(input_mod, &mut mod_buf, n);
            c_slice = &car_buf;
            m_slice = &mod_buf;
        } else {
            c_slice = input_car;
            m_slice = input_mod;
        }
        let c = c_slice;
        let md = m_slice;

        if m > 0 {
            // contour
            let mut cont: Option<&[f32]> = None;
            if self.contour {
                let from_consonants = self.st.from_consonants;
                let from_car = self.st.from_car;
                let freeze = self.st.params[13];
                if from_consonants {
                    if freeze == 0 {
                        for k in 0..m {
                            mono[k] = md[2 * k] + md[2 * k + 1];
                        }
                        self.consonant_hp.run32_mono_in_place(&mut mono, m);
                        for k in 0..m {
                            mono[k] += self.zc_offset;
                        }
                        for k in 0..m {
                            let y = mono[k];
                            self.zc_pos += 1;
                            if self.zc_window <= self.zc_pos {
                                self.zc_pos = 0;
                            }
                            let c = (y * self.zc_prev < 0.0) as i32;
                            self.zc_prev = y;
                            self.zc_count = self.zc_count - self.zc_ring[self.zc_pos] + c;
                            self.zc_ring[self.zc_pos] = c;
                            mono[k] = self.zc_count as f32;
                        }
                        for k in 0..m {
                            let mut v = mono[k] * 0.00625;
                            v *= v;
                            if v > 1.0 {
                                v = 1.0;
                            }
                            contour_buf[2 * k] = v;
                            contour_buf[2 * k + 1] = v;
                        }
                    } else {
                        contour_buf[..2 * m].fill(0.0);
                    }
                }
                if from_car {
                    if !from_consonants {
                        // src = C
                        for k in 0..m {
                            let a = c[2 * k].abs();
                            let b = c[2 * k + 1].abs();
                            mono[k] = if a <= b { b } else { a };
                        }
                    } else {
                        for k in 0..2 * m {
                            contour_buf[k] *= c[k];
                        }
                        for k in 0..m {
                            let a = contour_buf[2 * k].abs();
                            let b = contour_buf[2 * k + 1].abs();
                            mono[k] = if a <= b { b } else { a };
                        }
                    }
                } else {
                    for k in 0..m {
                        let a = contour_buf[2 * k].abs();
                        let b = contour_buf[2 * k + 1].abs();
                        mono[k] = if a <= b { b } else { a };
                    }
                }
                self.contour_peak.process(&mut mono[..m]);
                run_smoothers(&mut self.contour_smoother, self.contour_stages, &mut mono[..m]);
                for k in 0..m {
                    contour_buf[2 * k] = mono[k];
                    contour_buf[2 * k + 1] = mono[k];
                }
                cont = Some(&contour_buf[..2 * m]);
            }

            // carrier noise (band filters only)
            let mut ca: &[f32] = c;
            if self.noise_amp != 0.0 {
                rand_uniform(&mut noise, 2 * m, -self.noise_amp, self.noise_amp, &mut self.seed);
                // the cascaded filters run in place (the C++ passes the same buffer)
                for i in 0..self.noise_hp_count {
                    self.noise_hp_filters[i].run32_in_place(&mut noise, m);
                }
                if self.st.to_noise {
                    if let Some(cont) = cont {
                        for k in 0..2 * m {
                            noise[k] = cont[k] * noise[k];
                        }
                    }
                }
                for k in 0..2 * m {
                    noise[k] = c[k] + noise[k];
                }
                ca = &noise;
            }

            // analysis levels
            let sig = [ca, md];
            let levels = self.levels;
            for i in 0..2 {
                self.analysis[i][0].up(sig[i], &mut x32a, m);
                for k in 0..4 * m {
                    level[i][0][k] = x32a[k] as f64;
                }
                for k in 0..2 * m {
                    level[i][1][k] = sig[i][k] as f64;
                }
                let mut len = m;
                for j in 2..=levels {
                    len >>= 1;
                    if j == 2 {
                        self.analysis[i][j].down(sig[i], &mut x32b, len);
                    } else {
                        // (the C++ reuses x32a as the next stage's input)
                        self.analysis[i][j].down(&x32a, &mut x32b, len);
                    }
                    for k in 0..2 * len {
                        level[i][j][k] = x32b[k] as f64;
                    }
                    x32a[..2 * len].copy_from_slice(&x32b[..2 * len]);
                }
            }

            // bands
            self.touched.fill(false);
            let band_count = self.band_count;
            let order = self.order;
            let hold_mode = self.st.hold_mode;
            for b in 0..band_count {
                let lv = self.bands[b].level;
                let nb = m >> lv;
                Self::filter_voices(&mut self.bands[b], fat, lv, nb, order, &level, &mut voice_out, &mut os_out);
                let mod_pass = self.bands[b].mod_pass;
                let saturate = self.bands[b].saturate;
                let sat_mix = self.bands[b].sat_mix;
                let stride = voice_out.len() / MAX_VOICES;
                for v in -fat..1 {
                    let slot = (v + 4) as usize;
                    let fo = &voice_out[slot * stride..(slot + 1) * stride];
                    if mod_pass != 0.0 {
                        Self::accumulate(&mut acc, &mut self.touched, lv + 1, fo, None, mod_pass, 2 * nb);
                    }
                    for k in 0..2 * nb {
                        tmp32[k] = fo[k] as f32;
                    }
                    let u = &mut self.bands[b].voices[slot];
                    if hold_mode == 0 {
                        for k in 0..nb {
                            let a = tmp32[2 * k].abs();
                            let c = tmp32[2 * k + 1].abs();
                            env[k] = if a <= c { c } else { a };
                        }
                        u.peak.process(&mut env[..nb]);
                    } else {
                        for k in 0..nb {
                            let a = tmp32[2 * k];
                            let mut c = tmp32[2 * k + 1];
                            c *= c;
                            env[k] = a * a + c;
                        }
                        u.rms.run(&mut env[..nb]);
                    }
                    let threshold = u.threshold;
                    if threshold != 0.0 {
                        if !self.st.subtractive_gate {
                            for k in 0..nb {
                                if env[k] < threshold {
                                    env[k] = 0.0;
                                }
                            }
                        } else {
                            for k in 0..nb {
                                env[k] += threshold;
                                if env[k] < 0.0 {
                                    env[k] = 0.0;
                                }
                            }
                        }
                    }
                    if self.st.params[13] == 0 {
                        if saturate {
                            let g4 = u.gain as f64 * 0.25;
                            saturate_table(
                                &self.sat_table,
                                self.sat_size,
                                &mut env[..nb],
                                (g4 * 4.0 * (1.0 - sat_mix)) as f32,
                                (4.0 * sat_mix) as f32,
                                g4 as f32,
                            );
                        }
                        let stages = u.stages;
                        run_smoothers(&mut u.smoother, stages, &mut env[..nb]);
                        if nb > 0 {
                            u.last = env[nb - 1];
                        }
                    } else {
                        for k in 0..nb {
                            env[k] = u.last;
                        }
                    }
                    let (gl, gr) = (u.gain_l, u.gain_r);
                    if v == -fat {
                        for k in 0..nb {
                            env_sum[2 * k] = env[k] * gl;
                            env_sum[2 * k + 1] = env[k] * gr;
                        }
                    } else {
                        for k in 0..nb {
                            env_sum[2 * k] = env[k] * gl + env_sum[2 * k];
                            env_sum[2 * k + 1] = env[k] * gr + env_sum[2 * k + 1];
                        }
                    }
                }
                let offset = self.bands[b].offset;
                if offset != 0.0 {
                    for k in 0..2 * nb {
                        env_sum[k] += offset;
                    }
                    if offset < 0.0 {
                        for k in 0..2 * nb {
                            if env_sum[k] < 0.0 {
                                env_sum[k] = 0.0;
                            }
                        }
                    }
                }
                for k in 0..2 * nb {
                    tmp64b[k] = env_sum[k] as f64;
                }
                let carrier = &voice_out[(MAX_VOICES - 1) * stride..MAX_VOICES * stride];
                Self::accumulate(&mut acc, &mut self.touched, lv + 1, &tmp64b[..2 * nb], Some(&carrier[..2 * nb]), 0.0, 2 * nb);
            }

            // pass-through (written to the output base)
            {
                let mut cp: &[f32] = c;
                if self.car_pass != 0.0 || self.car_pass_now != 0.0 {
                    if self.car_lp_count > 0 {
                        self.car_lp_filters[0].run32(cp, &mut car_pass_buf, m);
                        for i in 1..self.car_lp_count {
                            self.car_lp_filters[i].run32_in_place(&mut car_pass_buf, m);
                        }
                        cp = &car_pass_buf;
                    }
                }
                if self.snap {
                    self.car_pass_now = self.car_pass;
                }
                let mut start = 0.0;
                let d = ramp(&mut self.car_pass_now, self.car_pass, self.max_slope, m, &mut start);
                if d == 0.0 {
                    if start == 0.0 {
                        out_buf[..2 * m].fill(0.0);
                    } else if start == 1.0 {
                        out_buf[..2 * m].copy_from_slice(&cp[..2 * m]);
                    } else {
                        for k in 0..2 * m {
                            out_buf[k] = cp[k] * start;
                        }
                    }
                } else {
                    ramp_gains(start, d, m, &mut gains);
                    for k in 0..m {
                        out_buf[2 * k] = cp[2 * k] * gains[k];
                        out_buf[2 * k + 1] = cp[2 * k + 1] * gains[k];
                    }
                }
            }
            {
                if self.snap {
                    self.mod_pass_now = self.mod_pass;
                }
                if self.mod_pass != 0.0 || self.mod_pass_now != 0.0 {
                    let mut filtered = false;
                    for i in 0..self.mod_hp_count {
                        if i == 0 {
                            self.mod_hp_filters[i].run32(md, &mut mod_pass_buf, m);
                        } else {
                            self.mod_hp_filters[i].run32_in_place(&mut mod_pass_buf, m);
                        }
                        filtered = true;
                    }
                    if self.st.to_mod {
                        if let Some(cont) = cont {
                            if !filtered {
                                mod_pass_buf[..2 * m].copy_from_slice(&md[..2 * m]);
                            }
                            for k in 0..2 * m {
                                mod_pass_buf[k] = cont[k] * mod_pass_buf[k];
                            }
                        }
                    }
                    let mut start = 0.0;
                    let d = ramp(&mut self.mod_pass_now, self.mod_pass, self.max_slope, m, &mut start);
                    let mm: &[f32] = if filtered || (self.st.to_mod && cont.is_some()) { &mod_pass_buf } else { md };
                    add_ramped(mm, start, d, &mut out_buf, &mut gains, m);
                }
            }

            // synthesis: the level sums from the coarsest one up
            {
                let levels = self.levels;
                let mut len = m >> (levels - 1);
                let mut a = &mut x32a;
                let mut b2 = &mut x32b;
                for j in (1..=levels).rev() {
                    let d = &acc[j];
                    let t = self.touched[j];
                    if j == levels {
                        for k in 0..2 * len {
                            a[k] = if t { d[k] as f32 } else { 0.0 };
                        }
                    } else {
                        for k in 0..2 * len {
                            let x = if t { d[k] as f32 } else { 0.0 };
                            a[k] = x + a[k];
                        }
                    }
                    if j > 1 {
                        self.synthesis[j].up(a, b2, len);
                        std::mem::swap(&mut a, &mut b2);
                        len <<= 1;
                    }
                }
                voc[..2 * m].copy_from_slice(&a[..2 * m]);
            }
            {
                if self.snap {
                    self.wet_now = self.wet;
                }
                let mut start = 0.0;
                let d = ramp(&mut self.wet_now, self.wet, self.max_slope, m, &mut start);
                add_ramped(&voc, start, d, &mut out_buf, &mut gains, m);
            }
            self.snap = false;
        }

        if self.draft {
            self.fifo_out.pull(&out_buf, m, dst, n);
        } else {
            dst[..2 * n].copy_from_slice(&out_buf[..2 * n]);
        }

        self.car_buf = car_buf;
        self.mod_buf = mod_buf;
        self.out_buf = out_buf;
        self.noise = noise;
        self.contour_buf = contour_buf;
        self.mono = mono;
        self.env = env;
        self.env_sum = env_sum;
        self.tmp32 = tmp32;
        self.x32a = x32a;
        self.x32b = x32b;
        self.voc = voc;
        self.mod_pass_buf = mod_pass_buf;
        self.car_pass_buf = car_pass_buf;
        self.gains = gains;
        self.tmp64b = tmp64b;
        self.voice_out = voice_out;
        self.os_out = os_out;
        self.level = level;
        self.acc = acc;
    }
}

/// test hook: the band followers' sliding maximum (window W: the current input and the W − 1 before it)
/// run over the input in blocks of the given length, from a cleared state
pub fn sliding_max_for_test(window: i32, input: &[f32], block: usize) -> Vec<f32> {
    let mut sm = SlidingMax::default();
    sm.setup(window);
    let mut x = input.to_vec();
    let block = block.max(1);
    let mut at = 0;
    while at < x.len() {
        let len = block.min(x.len() - at);
        sm.process(&mut x[at..at + len]);
        at += block;
    }
    x
}

// --- the Effect wrapper (`VocodexEffect`, Vocodex.cpp) -----------------------------------------------

/// the `sg` control index (the Soundgoodizer stage is built with the effect and never followed live)
const SG_PARAM: usize = 1;
/// `VocodexEffect::chunk`: `process` re-blocks at this many frames
const EFFECT_CHUNK: usize = 2048;

fn raw_of(k: usize, v: f32) -> i32 {
    let (lo, hi) = control_range(k as i32);
    lo + ((v.clamp(0.0, 1.0) as f64) * (hi - lo) as f64).round_ties_even() as i32
}

struct Running {
    st: State,
    engine: Engine,
    spare: Option<Engine>, // (round 190pt: liveControls only)
}

/// FL's Vocodex as an `Effect`: the band engine with own / side / internal-carrier
/// routing in 2048-frame chunks, the live parameter→control following and the
/// off-audio-thread state hand-over. The internal Sytrus carrier and the
/// Soundgoodizer stage are absent (see the module doc), which is FL's behaviour
/// without their install data: `runs_engine` is then false for an
/// internal-carrier state and the modulator passes through.
pub struct VocodexEffect {
    cur: Option<Running>,
    pending: Option<Running>, // set up by accept_state, taken by process
    retired: Option<Running>, // replaced by process, freed by accept_state / prepare
    accepted: State,          // the last state taken
    trailer: Vec<u8>,         // the install data the (absent) carrier / SG stage were built from
    rate: f64,
    side: [Option<(Option<Vec<f32>>, Option<Vec<f32>>)>; 2],
    use_side: [bool; 2],
    live: bool, // the slot's parameters drive the controls
    last_raw: [i32; PARAM_COUNT],
    own_buf: Vec<f32>,
    mod_buf: Vec<f32>,
    car_buf: Vec<f32>,
    out_buf: Vec<f32>,
    zeros: Vec<f32>,
}

impl VocodexEffect {
    fn new(slot_state: &[u8], live_params: Option<&lynx_dsp::effects::EffectParams>) -> Self {
        let mut fx = Self {
            cur: None,
            pending: None,
            retired: None,
            accepted: State::default(),
            trailer: Vec::new(),
            rate: 0.0,
            side: [None, None],
            use_side: [false, false],
            live: false,
            last_raw: [0; PARAM_COUNT],
            own_buf: vec![0.0; 2 * EFFECT_CHUNK],
            mod_buf: vec![0.0; 2 * EFFECT_CHUNK],
            car_buf: vec![0.0; 2 * EFFECT_CHUNK],
            out_buf: vec![0.0; 2 * EFFECT_CHUNK],
            zeros: vec![0.0; 2 * EFFECT_CHUNK],
        };
        let (raw, _data) = split_install_data(slot_state);
        if let Some(parsed) = parse_state(&raw) {
            fx.accepted = parsed.clone();
            fx.trailer = slot_state[raw.len()..].to_vec();
            // the parameters' controls as they are now are where the effect starts from
            fx.live = live_params.is_some();
            fx.last_raw = parsed.params;
            if let Some(p) = live_params {
                for k in 0..PARAM_COUNT {
                    fx.last_raw[k] = raw_of(k, p[k]);
                }
            }
            fx.cur = Some(Running { st: parsed, engine: Engine::new(), spare: None });
        }
        fx
    }

    fn runs_engine(&self) -> bool {
        // (no internal carrier is ever built: see the module doc)
        matches!(&self.cur, Some(c) if !c.st.internal_carrier())
    }
}

/// `vocodex::make(state)`: the effect from its state alone.
pub fn make(slot_state: &[u8]) -> VocodexEffect {
    VocodexEffect::new(slot_state, None)
}

/// `vocodex::make(state, params)`: with `liveControls` set, the parameters drive the controls.
pub fn make_with_params(slot_state: &[u8], params: &lynx_dsp::effects::EffectParams) -> VocodexEffect {
    VocodexEffect::new(slot_state, (params[LIVE_CONTROLS] >= 0.5).then_some(params))
}

fn interleave_pair(a: &[f32], a_at: usize, b: &[f32], b_at: usize, to: &mut [f32], len: usize) {
    for k in 0..len {
        to[2 * k] = a.get(a_at + k).copied().unwrap_or(0.0);
        to[2 * k + 1] = b.get(b_at + k).copied().unwrap_or(0.0);
    }
}

/// Where a routed input comes from in one chunk (FL's `input` lambda).
#[derive(Clone, Copy)]
enum InputSource {
    Own,
    Zeros,
    Side(usize),
}

fn resolve_input<'a>(
    src: InputSource,
    own: &'a [f32],
    zeros: &'a [f32],
    to: &'a mut [f32],
    sides: &'a [Option<(Option<Vec<f32>>, Option<Vec<f32>>)>; 2],
    done: usize,
    len: usize,
) -> &'a [f32] {
    match src {
        InputSource::Own => own,
        InputSource::Zeros => zeros,
        InputSource::Side(usize::MAX) => to, // lrEncoding: already filled by the caller
        InputSource::Side(w) => {
            let (l, r) = sides[w].as_ref().unwrap();
            interleave_pair(l.as_deref().unwrap(), done, r.as_deref().unwrap(), done, to, len);
            to
        }
    }
}

fn input_source(index: i32, which: usize, used: &[bool; 2], sides: &[Option<(Option<Vec<f32>>, Option<Vec<f32>>)>; 2]) -> InputSource {
    if index == 0 || !used[which] {
        return InputSource::Own;
    }
    match &sides[which] {
        Some((Some(_), Some(_))) => InputSource::Side(which),
        _ => InputSource::Zeros, // a routed side input with a missing channel is silence
    }
}

impl lynx_dsp::effects::Effect for VocodexEffect {
    fn prepare(&mut self, sr: f64) {
        self.pending = None; // (set up for the previous rate)
        self.retired = None;
        self.rate = sr;
        if self.runs_engine() {
            let cur = self.cur.as_mut().unwrap();
            cur.engine.prepare(&cur.st, sr, EFFECT_CHUNK, cur.st.draft());
            if self.live {
                // (the engine a control change is set up in)
                let mut spare = Engine::new();
                spare.prepare(&cur.st, sr, EFFECT_CHUNK, cur.st.draft());
                cur.spare = Some(spare);
            }
        }
        // no carrier and no SG stage to prepare (see the module doc)
    }

    fn reset(&mut self) {
        if self.runs_engine() {
            self.cur.as_mut().unwrap().engine.flush();
        }
    }

    fn latency_samples(&self) -> i32 {
        if !self.runs_engine() {
            return 0;
        }
        self.cur.as_ref().unwrap().engine.latency_samples() as i32
    }

    fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        self.side[0] = Some((left.map(|s| s.to_vec()), right.map(|s| s.to_vec())));
        self.use_side[0] = true;
    }

    fn set_sidechain2(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        self.side[1] = Some((left.map(|s| s.to_vec()), right.map(|s| s.to_vec())));
        self.use_side[1] = true;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &lynx_dsp::effects::EffectParams, bpm: f64) {
        let _ = bpm; // only the (absent) Sytrus carrier reads the tempo
        let sides = std::mem::take(&mut self.side);
        let used = std::mem::replace(&mut self.use_side, [false, false]);
        if self.cur.is_none() {
            return;
        }
        // an edited state set up off the audio thread: it continues the running signal
        if self.retired.is_none() {
            if let Some(mut next) = self.pending.take() {
                next.engine.take_over(&self.cur.as_ref().unwrap().engine);
                let old = std::mem::replace(&mut self.cur, Some(next));
                self.retired = old;
            }
        }
        // FL's automation of the controls (liveControls): a control whose parameter moved is FL's
        // ProcessParam, then FL's band set-up on the running signal
        if self.live && self.runs_engine() {
            let cur = self.cur.as_mut().unwrap();
            if let Some(spare) = cur.spare.as_mut() {
                let mut changed = false;
                for k in 0..PARAM_COUNT {
                    if k == SG_PARAM {
                        continue; // (the SG stage is built with the effect: not followed)
                    }
                    let raw = raw_of(k, params[k]);
                    if raw == self.last_raw[k] {
                        continue;
                    }
                    self.last_raw[k] = raw;
                    if cur.st.params[k] != raw {
                        cur.st.params[k] = raw;
                        changed = true;
                    }
                }
                if changed {
                    spare.reconfigure(&cur.st);
                    spare.take_over_in_place(&cur.engine);
                    std::mem::swap(&mut cur.engine, spare);
                }
            }
        }

        let VocodexEffect { cur, own_buf, mod_buf, car_buf, out_buf, zeros, .. } = self;
        let cur = cur.as_mut().unwrap();
        let (lr_encoding, mod_in, car_in) = (cur.st.lr_encoding, cur.st.mod_in, cur.st.car_in);

        let mut done = 0usize;
        while done < n {
            let len = EFFECT_CHUNK.min(n - done);
            interleave_pair(left, done, right, done, own_buf, len);

            let (mod_src, car_src) = if lr_encoding {
                // own input L → modulator, R → carrier (both channels)
                for k in 0..len {
                    mod_buf[2 * k] = left[done + k];
                    mod_buf[2 * k + 1] = left[done + k];
                    car_buf[2 * k] = right[done + k];
                    car_buf[2 * k + 1] = right[done + k];
                }
                (InputSource::Side(usize::MAX), InputSource::Side(usize::MAX))
            } else {
                let m = input_source(mod_in, 0, &used, &sides);
                if car_in < 0 {
                    // no internal carrier: the modulator passes
                    let mono: &[f32] = match m {
                        InputSource::Own => own_buf,
                        InputSource::Zeros => zeros,
                        InputSource::Side(w) => {
                            let (l, r) = sides[w].as_ref().unwrap();
                            interleave_pair(l.as_deref().unwrap(), done, r.as_deref().unwrap(), done, mod_buf, len);
                            mod_buf
                        }
                    };
                    for k in 0..len {
                        left[done + k] = mono[2 * k];
                        right[done + k] = mono[2 * k + 1];
                    }
                    done += len;
                    continue;
                }
                (m, input_source(car_in, 1, &used, &sides))
            };

            let mod_slice: &[f32] = resolve_input(mod_src, own_buf, zeros, mod_buf, &sides, done, len);
            let car_slice: &[f32] = resolve_input(car_src, own_buf, zeros, car_buf, &sides, done, len);
            cur.engine.process(own_buf, mod_slice, car_slice, out_buf, len);
            for k in 0..len {
                left[done + k] = out_buf[2 * k];
                right[done + k] = out_buf[2 * k + 1];
            }
            done += len;
        }
        // no SG stage to run on the output (see the module doc)
    }

    fn accept_state(&mut self, slot_state: &[u8]) -> bool {
        if self.cur.is_none() || self.rate <= 0.0 || !self.runs_engine() {
            return false;
        }
        self.retired = None;
        if self.pending.is_some() {
            return false;
        }
        let (raw, _data) = split_install_data(slot_state);
        let Some(s) = parse_state(&raw) else { return false };
        if slot_state.len() < raw.len() || slot_state[raw.len()..] != self.trailer[..] {
            return false;
        }
        let a = &self.accepted;
        if s.draft() != a.draft()
            || s.bands != a.bands
            || s.order != a.order
            || s.unison != a.unison
            || s.hold_mode != a.hold_mode
            || s.internal_carrier() != a.internal_carrier()
            || s.params[SG_PARAM] != a.params[SG_PARAM]
            || (s.internal_carrier() && (s.tone != a.tone || s.notes != a.notes))
        {
            return false;
        }
        let mut next = Running { st: s.clone(), engine: Engine::new(), spare: None };
        next.engine.prepare(&next.st, self.rate, EFFECT_CHUNK, next.st.draft());
        if self.live {
            let mut spare = Engine::new();
            spare.prepare(&next.st, self.rate, EFFECT_CHUNK, next.st.draft());
            next.spare = Some(spare);
        }
        self.pending = Some(next);
        self.accepted = s;
        true
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new FL instance's state ... with 24 bands, Draft off, modulator on side input 1, carrier on side input 2
    fn fl_state() -> Vec<u8> {
        let mut d = Vec::new();
        let i32v = |d: &mut Vec<u8>, v: i32| d.extend_from_slice(&v.to_le_bytes());
        i32v(&mut d, (8 << 16) | 3);
        for m in 0..13 {
            let pts = default_map(m);
            i32v(&mut d, 3);
            i32v(&mut d, 3);
            i32v(&mut d, pts.len() as i32);
            let mut prev = 0.0;
            for (i, p) in pts.iter().enumerate() {
                let dx = p.x - prev;
                prev = p.x;
                d.extend_from_slice(&dx.to_le_bytes());
                d.extend_from_slice(&p.y.to_le_bytes());
                let rest: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, if i == 0 { 0 } else { 2 }];
                d.extend_from_slice(&rest);
            }
            for v in [0, -1, -1, -1, -1] {
                i32v(&mut d, v);
            }
        }
        for v in [1000, 0, 0, 55000, 0, 28000, 0, 55000, 1666, 1115, 0, 3500, 0, 0, 349, 100, 2000, 0, 250, 128] {
            i32v(&mut d, v);
        }
        for v in [0, 2, 0, 24, 1, 1, 2] {
            i32v(&mut d, v);
        }
        d.extend_from_slice(&[0, 1, 1, 1, 1, 1, 0, 1]);
        let mut axis = [0u8; 13];
        axis[3] = 1;
        axis[4] = 1;
        d.extend_from_slice(&axis);
        d.push(0); // no tone
        i32v(&mut d, 1);
        i32v(&mut d, 60);
        d
    }

    #[test]
    fn maps_read_and_write_in_fl_layout() {
        let fl = fl_state();
        assert!(parse_state(&fl).is_some());
        // a slot state carries LYNX's install-data trailer after FL's state: kept as it is
        let data = InstallData { sg_dat: vec![1, 2, 3, 4, 5], carrier_state: vec![] };
        let slot = append_install_data(fl.clone(), &data);
        let maps = read_maps(&slot).unwrap();
        for m in 0..13 {
            assert_eq!(maps[m], default_map(m as i32));
        }
        assert_eq!(map_info(3).name, "Modulator noise level");
        assert!(!map_info(3).centred);
        assert!(map_info(10).centred);

        let gate = [
            MapPoint::new(0.0, 0.1),
            MapPoint { x: 0.35, y: 0.6, tension: 0.45, mode: CURVE_SINGLE },
            MapPoint { x: 0.7, y: 0.25, tension: -0.8, mode: CURVE_DOUBLE3 },
            MapPoint { x: 1.0, y: 0.9, tension: 0.0, mode: CURVE_HOLD },
        ];
        let edited = with_map(&slot, 3, &gate);
        let back = read_maps(&edited).unwrap();
        for m in 0..13 {
            if m != 3 {
                assert_eq!(back[m], maps[m]);
            }
        }
        let g = &back[3];
        assert_eq!(g.len(), 4);
        for i in 0..g.len().min(gate.len()) {
            assert!((g[i].x - gate[i].x).abs() < 1e-15);
            assert_eq!(g[i].y, gate[i].y as f32 as f64);
            assert_eq!(g[i].tension, gate[i].tension);
            assert_eq!(g[i].mode, gate[i].mode);
        }
        // the rest of FL's state and the trailer are untouched
        let (fl_edited, data_edited) = split_install_data(&edited);
        assert_eq!(data_edited.sg_dat, data.sg_dat);
        let a = parse_state(&fl).unwrap();
        let b = parse_state(&fl_edited).unwrap();
        assert_eq!(a.params, b.params);
        assert_eq!(a.bands, b.bands);
        assert_eq!(a.map_axis, b.map_axis);
        assert_eq!(a.subtractive_gate, b.subtractive_gate);
        assert_eq!(a.notes, b.notes);
        assert_eq!(fl.len() - a.params_at, fl_edited.len() - b.params_at);
        assert_eq!(&fl[a.params_at..], &fl_edited[b.params_at..]);
        // FL's point bytes: mode, then the sign FL's loader computes (2 = straight; −1/1 = the tension's sign)
        let at = |map: usize| {
            let mut o = 4;
            for _ in 0..map {
                let n = i32_at(&fl_edited, o + 8);
                o += 12 + 24 * n as usize + 20;
            }
            o + 12
        };
        let p3 = at(3);
        assert_eq!(fl_edited[p3 + 24 + 20], CURVE_SINGLE);
        assert_eq!(fl_edited[p3 + 24 + 23], 1);
        assert_eq!(fl_edited[p3 + 48 + 20], CURVE_DOUBLE3);
        assert_eq!(fl_edited[p3 + 48 + 23], 0xff);
        assert_eq!(fl_edited[p3 + 72 + 20], CURVE_HOLD);
        assert_eq!(fl_edited[p3 + 72 + 23], 0);
        let p0 = at(0);
        assert_eq!(fl_edited[p0 + 24 + 23], 2);
        assert_eq!(fl_edited[p0 + 23], 0);

        // the editor's points are tidied as FL's editor keeps them: sorted, ends at 0 and 1, levels in 0…1
        let tidy = read_maps(&with_map(
            &fl,
            5,
            &[
                MapPoint::new(0.8, 1.7),
                MapPoint { x: 0.2, y: 0.4, tension: 3.0, mode: 40 },
                MapPoint::new(0.5, -2.0),
            ],
        ))
        .unwrap();
        let t = &tidy[5];
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].x, 0.0);
        assert_eq!(t[0].y, 0.4f32 as f64);
        assert_eq!(t[0].tension, 0.0);
        assert_eq!(t[0].mode, CURVE_SINGLE);
        assert_eq!(t[1].x, 0.5);
        assert_eq!(t[1].y, 0.0);
        assert_eq!(t[2].x, 1.0);
        assert_eq!(t[2].y, 1.0);
        assert_eq!(with_map(&fl, 13, &gate), fl);
        assert_eq!(with_map(&[1, 2, 3], 3, &gate), vec![1, 2, 3]);

        // "Follows modulator pitch shift" per map
        let follow = with_map_follows_pitch(&slot, 9, true);
        assert_eq!(parse_state(&split_install_data(&follow).0).unwrap().map_axis[9], 1);
        assert_eq!(split_install_data(&follow).1.sg_dat, data.sg_dat);
    }

    #[test]
    fn map_reads_as_fl() {
        let mut line = Map { x: vec![0.0, 1.0], y: vec![0.0, 0.5], tension: vec![0.0, 0.0], mode: vec![0, 0] };
        assert!((map_value(&line, 0.25, false) - 0.125).abs() < 1e-15);
        assert_eq!(map_value(&line, 0.0, false), 0.0);
        assert_eq!(map_value(&line, 1.0, false), 0.5);
        assert!((map_value(&line, 0.5, true) + 0.25).abs() < 1e-15);
        line.y = vec![0.1, 0.1];
        assert_eq!(map_value(&line, 0.3, false), 0.1f32 as f64);
        // a single curve bends toward the end point's side; the hold mode keeps the level until the point
        let mut bent = line.clone();
        bent.y = vec![0.0, 1.0];
        bent.tension = vec![0.0, 0.5];
        assert!(map_value(&bent, 0.5, false) > 0.9);
        bent.tension[1] = -0.5;
        assert!(map_value(&bent, 0.5, false) < 0.1);
        bent.mode[1] = CURVE_HOLD;
        assert_eq!(map_value(&bent, 0.999, false), 0.0);
        assert_eq!(map_value(&bent, 1.0, false), 1.0);
        // a first point after 0 gets one at 0; the map is stretched to span 0…1
        let shifted = Map { x: vec![0.5, 2.0], y: vec![0.2, 0.8], tension: vec![], mode: vec![] };
        assert_eq!(map_value(&shifted, 0.1, false), 0.2f32 as f64);
        assert!((map_value(&shifted, 0.625, false) - 0.5).abs() < 1e-7);
    }

    /// tests.cpp's `VocodexSpec`
    struct VocodexSpec {
        params: [i32; 20],
        block: [i32; 7],
        flags: [u8; 8],
    }

    impl Default for VocodexSpec {
        fn default() -> Self {
            Self {
                params: [1000, 0, 0, 0, 0, 65536, 0, 0, 0, 2000, 0, 3000, 0, 0, 1000, 0, 2000, 0, 0, 0],
                block: [0, 2, 0, 24, 1, 1, 2],
                flags: [0, 1, 0, 1, 1, 0, 0, 0],
            }
        }
    }

    impl VocodexSpec {
        fn bytes(&self) -> Vec<u8> {
            let mut d = Vec::new();
            d.extend_from_slice(&((8 << 16) as i32).to_le_bytes());
            for m in 0..13 {
                let y0: f64 = if m == 8 { 0.1429 } else if m == 3 || m == 4 || m == 11 { 0.0 } else { 0.5 };
                let y1: f64 = if m == 8 { 0.9918 } else { y0 };
                d.extend_from_slice(&1i32.to_le_bytes());
                d.extend_from_slice(&0i32.to_le_bytes());
                d.extend_from_slice(&2i32.to_le_bytes());
                for (dx, y) in [(0.0f64, y0), (1.0f64, y1)] {
                    d.extend_from_slice(&dx.to_le_bytes());
                    d.extend_from_slice(&y.to_le_bytes());
                    d.extend_from_slice(&0i32.to_le_bytes()); // tension (f32 0), flags
                    d.extend_from_slice(&0i32.to_le_bytes());
                }
                d.extend_from_slice(&[0u8; 20]);
            }
            for v in self.params {
                d.extend_from_slice(&v.to_le_bytes());
            }
            for v in self.block {
                d.extend_from_slice(&v.to_le_bytes());
            }
            d.extend_from_slice(&self.flags);
            d.extend_from_slice(&[0u8; 13]);
            d.push(3);
            d.extend_from_slice(b"PWM");
            d.extend_from_slice(&1i32.to_le_bytes());
            d.extend_from_slice(&60i32.to_le_bytes());
            d
        }
    }

    #[test]
    fn state_parse_and_conversion() {
        let mut spec = VocodexSpec::default();
        spec.block = [1, 3, 2, 40, 0, 2, 1];
        spec.params[17] = -1200;
        let raw = spec.bytes();
        let s = parse_state(&raw).unwrap();
        assert_eq!(s.version, 8);
        assert_eq!((s.hold_mode, s.order, s.unison, s.bands), (1, 3, 2, 40));
        assert!(s.draft());
        assert_eq!((s.mod_in, s.car_in), (2, 1));
        assert!(s.min_times);
        assert!(s.subtractive_gate);
        assert!(!s.lr_encoding);
        assert_eq!(s.params[17], -1200);
        assert_eq!(s.params[5], 65536);
        assert_eq!(s.maps[8].x.len(), 2);
        assert!((s.maps[8].y[1] - 0.9918).abs() < 1e-12);
        assert_eq!(s.maps[8].x[1], 1.0);
        assert_eq!(s.tone, "PWM");
        assert_eq!(s.notes, vec![60]);
        assert!(parse_state(&[1, 2, 3]).is_none());
    }

    #[test]
    fn control_ranges_and_conversion() {
        assert_eq!(control_range(11), (0, 10000));
        assert_eq!(control_range(17), (-1200, 1200));
        assert_eq!(control_range(19), (-256, 256));
        assert_eq!(control_range(14), (5, 1000));
        let mut s = State::default();
        s.params[14] = 5 + 995 / 2;
        s.params[17] = 0;
        let mut p = [0.0f32; PARAM_COUNT + 1];
        controls_to_params(&s, &mut p);
        assert!((p[14] - 497.0 / 995.0).abs() < 1e-6);
        assert_eq!(p[17], 0.5);
        assert_eq!(p[LIVE_CONTROLS], 1.0);
    }
    // --- round 173d3: the engine's sound (tests/Vocodex173d3Tests.inc) ---------------------------------

    fn with_subtractive(mut d: Vec<u8>, on: bool) -> Vec<u8> {
        let s = parse_state(&d).unwrap();
        d[s.params_at + 80 + 32] = on as u8;
        d
    }

    struct Case {
        maps: Vec<(i32, Vec<MapPoint>)>,
        subtractive: bool,
    }

    fn cases() -> Vec<Case> {
        let mut every = vec![MapPoint::new(0.0, 0.3)];
        for m in 0..13 {
            every.push(MapPoint {
                x: (m + 1) as f64 / 13.0,
                y: if m % 2 == 0 { 0.8 } else { 0.2 },
                tension: if m % 2 == 0 { 0.4 } else { -0.6 },
                mode: m as u8,
            });
        }
        let gate = vec![
            MapPoint::new(0.0, 0.05),
            MapPoint { x: 0.6, y: 0.45, tension: 0.7, mode: CURVE_SINGLE },
            MapPoint { x: 1.0, y: 0.2, tension: -0.5, mode: CURVE_SINGLE3 },
        ];
        vec![
            Case {
                maps: vec![
                    (0, vec![MapPoint::new(0.0, 0.2), MapPoint { x: 0.5, y: 0.9, tension: 0.6, mode: CURVE_SINGLE }, MapPoint { x: 1.0, y: 0.3, tension: -0.4, mode: CURVE_DOUBLE }]),
                    (1, vec![MapPoint::new(0.0, 0.2), MapPoint { x: 0.4, y: 0.8, tension: 0.5, mode: CURVE_HALF_SINE }, MapPoint { x: 1.0, y: 0.5, tension: -0.3, mode: CURVE_SINGLE2 }]),
                    (9, vec![MapPoint::new(0.0, 0.3), MapPoint { x: 0.5, y: 0.7, tension: 0.5, mode: CURVE_SINGLE2 }, MapPoint { x: 1.0, y: 0.5, tension: -0.5, mode: CURVE_DOUBLE2 }]),
                ],
                subtractive: true,
            },
            Case { maps: vec![(0, every)], subtractive: true },
            Case { maps: vec![(3, gate.clone())], subtractive: true },
            Case { maps: vec![(3, gate)], subtractive: false },
            Case {
                maps: vec![
                    (8, vec![MapPoint::new(0.0, 0.14293710887432098), MapPoint { x: 1.0, y: 0.9917563796043396, tension: 0.5, mode: CURVE_SINGLE3 }]),
                    (10, vec![MapPoint::new(0.0, 0.5), MapPoint { x: 0.4, y: 0.62, tension: 0.8, mode: CURVE_HALF_SINE }, MapPoint { x: 1.0, y: 0.45, tension: -0.3, mode: CURVE_SMOOTH }]),
                    (5, vec![MapPoint::new(0.0, 0.2), MapPoint { x: 1.0, y: 0.8, tension: 0.6, mode: CURVE_DOUBLE2 }]),
                    (6, vec![MapPoint::new(0.0, 0.7), MapPoint { x: 1.0, y: 0.2, tension: -0.6, mode: CURVE_DOUBLE3 }]),
                    (7, vec![MapPoint::new(0.0, 0.3), MapPoint { x: 0.5, y: 0.9, tension: 0.9, mode: CURVE_STAIRS }, MapPoint { x: 1.0, y: 0.4, tension: -0.2, mode: CURVE_SMOOTH_STAIRS }]),
                ],
                subtractive: true,
            },
            Case {
                maps: vec![
                    (12, vec![MapPoint::new(0.0, 0.0), MapPoint { x: 0.3, y: 0.6, tension: 0.2, mode: CURVE_SMOOTH }, MapPoint { x: 0.7, y: 0.8, tension: -0.4, mode: CURVE_SMOOTH }, MapPoint { x: 1.0, y: 1.0, tension: 0.3, mode: CURVE_SMOOTH }]),
                    (11, vec![MapPoint::new(0.0, 0.6), MapPoint::new(1.0, 0.6)]),
                ],
                subtractive: true,
            },
        ]
    }

    fn case_state(c: &Case) -> Vec<u8> {
        let mut d = with_subtractive(fl_state(), c.subtractive);
        for (m, pts) in &c.maps {
            d = with_map(&d, *m, pts);
        }
        d
    }

    const FRAMES: usize = 22050;
    const BLOCK: usize = 512;

    /// modulator (noise in bursts plus a buzz) and carrier (four saws), interleaved stereo, exactly reproducible
    fn signals() -> (Vec<f32>, Vec<f32>) {
        let mut md = vec![0.0f32; 2 * FRAMES];
        let mut car = vec![0.0f32; 2 * FRAMES];
        let mut seed: u32 = 12345;
        for i in 0..FRAMES {
            let on = (i / 2756) % 2 == 0;
            for c in 0..2 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 * (1.0 / 16777216.0) - 0.5;
                let buzz = (2.0 * (i as f64 * 180.0 / 44100.0).fract() - 1.0) as f32;
                md[2 * i + c] = if on { noise * 0.4 + buzz * 0.1 } else { buzz * 0.02 };
            }
            let mut sum = 0.0f64;
            for hz in [110.0f64, 165.0, 220.5, 330.0] {
                sum += 2.0 * (i as f64 * hz / 44100.0).fract() - 1.0;
            }
            car[2 * i] = (sum * 0.15) as f32;
            car[2 * i + 1] = (sum * 0.12) as f32;
        }
        (md, car)
    }

    fn render(state: &[u8]) -> Vec<f32> {
        let (md, car) = signals();
        let mut out = vec![0.0f32; 2 * FRAMES];
        let zero = vec![0.0f32; 2 * BLOCK];
        let s = parse_state(state).unwrap();
        let mut engine = Engine::new();
        engine.prepare(&s, 44100.0, BLOCK, false);
        let mut n0 = 0;
        while n0 < FRAMES {
            let n = BLOCK.min(FRAMES - n0);
            engine.process(&zero, &md[2 * n0..], &car[2 * n0..], &mut out[2 * n0..], n);
            n0 += n;
        }
        out
    }

    fn fnv(d: &[u8]) -> u64 {
        let mut h: u64 = 1469598103934665603;
        for b in d {
            h = (h ^ *b as u64).wrapping_mul(1099511628211);
        }
        h
    }

    #[test]
    fn curved_maps_sound_as_fl() {
        struct Golden {
            state: u64,
            rms: [f64; 4],
            samples: [f32; 4],
        }
        let goldens = [
            Golden { state: 15946570036355901964, rms: [0.41697350372581704, 0.40250024664787848, 0.41079888802134185, 0.38672088401054927], samples: [-0.33589157462120056, 0.6732884049415588, -0.4243902862071991, 0.28848084807395935] },
            Golden { state: 8516061042520654654, rms: [0.43923508731425526, 0.42150361284147569, 0.42225131201870147, 0.4055286433496692], samples: [-0.47705158591270447, 0.46338701248168945, -0.5948057174682617, 0.08836816996335983] },
            Golden { state: 12647735120715589970, rms: [0.27014621678241224, 0.25782503824061404, 0.26106825246308674, 0.24747458379883669], samples: [-0.30332496762275696, 0.3792390823364258, -0.3252479135990143, 0.12093021720647812] },
            Golden { state: 1354245273333509063, rms: [0.28636205947729265, 0.27425236154523353, 0.27726687029153879, 0.26310255748134664], samples: [-0.3207556903362274, 0.40440285205841064, -0.3398796319961548, 0.10561837255954742] },
            Golden { state: 3544612616161804085, rms: [0.177896366880338, 0.18621166326653524, 0.17985351197522506, 0.17320155816502233], samples: [-0.22764179110527039, -0.13280075788497925, -0.1532435268163681, -0.035218797624111176] },
            Golden { state: 7922560855850245719, rms: [0.60176180234467125, 0.564071801672552, 0.57265390282346618, 0.54054125590555424], samples: [-0.670004665851593, 0.8169585466384888, -0.7954597473144531, 0.301006555557251] },
        ];
        let cs = cases();
        assert_eq!(goldens.len(), cs.len());
        let mut plain = Vec::new();
        for (ci, c) in cs.iter().enumerate() {
            let state = case_state(c);
            let g = &goldens[ci];
            assert_eq!(fnv(&state), g.state, "case {ci} state");
            let out = render(&state);
            for q in 0..4 {
                let (from, to) = (q * FRAMES / 4, (q + 1) * FRAMES / 4);
                let mut e = 0.0f64;
                for i in 2 * from..2 * to {
                    e += out[i] as f64 * out[i] as f64;
                }
                let e = (e / (2.0 * (to - from) as f64)).sqrt();
                let d = (e - g.rms[q]).abs();
                assert!(d <= 1e-6 * g.rms[q] + 1e-9, "case {ci} quarter {q}: {e} vs {} (d {d})", g.rms[q]);
            }
            let at = [3000usize, 9000, 15000, 21000];
            for k in 0..4 {
                let d = (out[2 * at[k]] - g.samples[k]).abs();
                assert!(d <= 2e-6 * g.rms[3] as f32 + 1e-7, "case {ci} sample {k}: {} vs {} (d {d})", out[2 * at[k]], g.samples[k]);
            }
            if ci == 2 {
                plain = out.clone();
            }
            if ci == 3 {
                // the subtractive switch changes what the gate map does
                let diff: f64 = out.iter().zip(&plain).map(|(a, b)| (*a as f64 - *b as f64).abs()).sum();
                assert!(diff > 1.0);
            }
        }
    }

    fn saw(n: usize, hz: f64, fs: f64) -> Vec<f32> {
        (0..n).map(|i| ((2.0 * ((i as f64 * hz / fs).fract()) - 1.0) * 0.4) as f32).collect()
    }

    #[test]
    fn draft_latency_and_pass_through() {
        // carrier pass-through at unit gain only (Wet 0): after a Flush the gains snap, so the output is the carrier,
        // 16 samples late in Draft
        let mut spec = VocodexSpec::default();
        spec.params[0] = 0; // Wet
        spec.params[4] = 12800; // CarVol = 1
        for draft_field in [1, 0] {
            spec.block[4] = draft_field;
            let s = parse_state(&spec.bytes()).unwrap();
            let mut engine = Engine::new();
            engine.prepare(&s, 44100.0, 300, s.draft());
            assert_eq!(engine.latency_samples(), if draft_field == 0 { 16 } else { 0 });
            engine.flush();
            let sw = saw(3000, 220.0, 44100.0);
            let mut car = vec![0.0f32; 6000];
            let md = vec![0.0f32; 6000];
            let mut out = vec![0.0f32; 6000];
            for i in 0..3000 {
                car[2 * i] = sw[i];
                car[2 * i + 1] = sw[i];
            }
            const SIZES: [usize; 7] = [300, 37, 128, 1, 255, 16, 299];
            let (mut done, mut k) = (0usize, 0usize);
            while done < 3000 {
                let n = SIZES[k % 7].min(3000 - done);
                engine.process(&md[2 * done..], &md[2 * done..], &car[2 * done..], &mut out[2 * done..], n);
                done += n;
                k += 1;
            }
            let lag = engine.latency_samples();
            let mut max_error = 0.0f32;
            for i in lag..3000 {
                max_error = max_error.max((out[2 * i] - sw[i - lag]).abs());
            }
            assert_eq!(max_error, 0.0);
        }
    }

    #[test]
    fn tail_bypass_and_noise() {
        // both inputs silent for longer than 0.5 s + hold + release: the own input passes unchanged
        let spec = VocodexSpec::default();
        let s = parse_state(&spec.bytes()).unwrap();
        let mut engine = Engine::new();
        engine.prepare(&s, 44100.0, 512, false);
        let zero = vec![0.0f32; 1024];
        let own: Vec<f32> = (0..1024).map(|i| 0.25 * (0.01 * i as f64).sin() as f32).collect();
        let mut out = vec![0.0f32; 1024];
        for _ in 0..80 {
            engine.process(&own, &zero, &zero, &mut out, 512);
        }
        assert_eq!(out, own);

        // carrier noise: the IPP-compatible generator restarts from the same seed after a Flush
        let mut spec = VocodexSpec::default();
        spec.params[6] = 9000;
        let noisy = parse_state(&spec.bytes()).unwrap();
        let mut a = Engine::new();
        a.prepare(&noisy, 44100.0, 512, false);
        let md: Vec<f32> = (0..1024).map(|i| 0.3 * (0.05 * i as f64).sin() as f32).collect();
        let mut first = vec![0.0f32; 1024];
        let mut second = vec![0.0f32; 1024];
        a.flush();
        a.process(&own, &md, &zero, &mut first, 512);
        a.flush();
        a.process(&own, &md, &zero, &mut second, 512);
        assert_eq!(first, second);
        let energy: f64 = first.iter().map(|v| *v as f64 * *v as f64).sum();
        assert!(energy > 1e-6 && energy.is_finite());
    }

    // --- round beatfl190kr: the sliding maximum against the monotonic queue (tests/Harm190krTests.inc) ---

    struct MaxQueue {
        window: usize,
        value: Vec<f32>,
        when: Vec<u32>,
        head: usize,
        count: usize,
        clock: u32,
    }

    impl MaxQueue {
        fn new(w: i32) -> Self {
            let window = w.max(1) as usize;
            Self { window, value: vec![0.0; window], when: vec![0; window], head: 0, count: 0, clock: 0 }
        }
        fn run(&mut self, e: &mut [f32]) {
            if self.window <= 1 {
                return;
            }
            for v in e.iter_mut() {
                while self.count > 0 && self.clock - self.when[self.head] >= self.window as u32 {
                    self.head = if self.head + 1 == self.window { 0 } else { self.head + 1 };
                    self.count -= 1;
                }
                let x = *v;
                while self.count > 0 {
                    let mut back = self.head + self.count - 1;
                    if back >= self.window {
                        back -= self.window;
                    }
                    if self.value[back] > x {
                        break;
                    }
                    self.count -= 1;
                }
                let mut pos = self.head + self.count;
                if pos >= self.window {
                    pos -= self.window;
                }
                self.value[pos] = x;
                self.when[pos] = self.clock;
                self.count += 1;
                *v = self.value[self.head];
                self.clock += 1;
            }
        }
    }

    #[test]
    fn sliding_max_matches_the_queue() {
        let mut cases = 0;
        let mut same = 0;
        for w in [1i32, 2, 3, 7, 30, 41, 69, 81, 300] {
            for block in [1usize, 7, 30, 64, 480] {
                for kind in 0..3 {
                    let mut seed = (w as u32) * 31 + block as u32 * 7 + kind;
                    let mut x = vec![0.0f32; 3000];
                    for i in 0..x.len() {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        let u = (seed >> 8) as f32 / 16777216.0;
                        let t = i as f32;
                        x[i] = if (i / 200) % 3 == 0 {
                            0.0
                        } else if i % 50 < 10 {
                            0.5
                        } else {
                            (t * 0.01).sin().abs() * u
                        };
                        if kind == 1 && i % 997 == 500 {
                            x[i] = f32::NAN;
                        }
                        if kind == 2 && (1200..1203).contains(&i) {
                            x[i] = f32::NAN;
                        }
                    }
                    let mut reference = x.clone();
                    let mut q = MaxQueue::new(w);
                    let mut at = 0;
                    while at < reference.len() {
                        let len = block.min(reference.len() - at);
                        q.run(&mut reference[at..at + len]);
                        at += block;
                    }
                    let got = sliding_max_for_test(w, &x, block);
                    cases += 1;
                    if got.iter().zip(&reference).all(|(a, b)| a.to_bits() == b.to_bits()) {
                        same += 1;
                    }
                }
            }
        }
        assert_eq!(same, cases);
    }

    // --- the Effect wrapper (Vocodex.cpp `VocodexEffect`; the live-controls test is
    // `patcherxyz190pt_vocodex_follows_its_controls` on the FL demo state, here on `fl_state()`) ---

    use lynx_dsp::effects::Effect as _;

    fn render_wrapper(live: bool, move_controls: bool) -> Vec<f32> {
        let state = fl_state();
        let parsed = parse_state(&state).unwrap();
        let mut params = [0.0f32; 192];
        if live {
            controls_to_params(&parsed, &mut params[..PARAM_COUNT + 1]);
        }
        let mut fx = make_with_params(&state, &params);
        fx.prepare(44100.0);
        let mut out = Vec::new();
        for b in 0..120 {
            if move_controls && b == 40 {
                params[11] = 0.4764; // release
                params[17] = 0.25; // modulator pitch: -600 of -1200..1200
            }
            let mut l = vec![0.0f32; 512];
            let mut r = vec![0.0f32; 512];
            let mut ml = vec![0.0f32; 512];
            let mut mr = vec![0.0f32; 512];
            for i in 0..512 {
                let t = (b * 512 + i) as f32;
                let saw = 0.2 * (2.0 * (t * 130.81 / 44100.0).fract() - 1.0);
                l[i] = saw;
                r[i] = saw;
                let pulse = if (b * 512 + i) % 300 == 0 { 0.8 } else { 0.0 };
                ml[i] = pulse;
                mr[i] = pulse;
            }
            fx.set_sidechain(Some(&ml), Some(&mr));
            // carrier on side input 2 is the own input's saw shape, routed explicitly
            let cl: Vec<f32> = l.iter().copied().collect();
            let cr: Vec<f32> = r.iter().copied().collect();
            fx.set_sidechain2(Some(&cl), Some(&cr));
            fx.process(&mut l, &mut r, 512, &params, 120.0);
            out.extend_from_slice(&l);
        }
        out
    }

    #[test]
    fn wrapper_follows_its_controls_live() {
        let state_path = render_wrapper(false, false);
        let live_still = render_wrapper(true, false);
        let live_moved = render_wrapper(true, true);
        let old_moved = render_wrapper(false, true);
        assert_eq!(state_path, live_still, "nothing moved: the same samples");
        assert_eq!(state_path, old_moved, "without liveControls the parameters are ignored");
        assert_ne!(live_moved, state_path);
        assert_eq!(live_moved[..40 * 512], state_path[..40 * 512], "identical until the change");
        assert!(live_moved.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn wrapper_rejects_invalid_state_and_passes_modulator_without_carrier() {
        let mut fx = make(&[1, 2, 3]);
        fx.prepare(44100.0);
        let mut l = vec![0.5f32; 64];
        let mut r = vec![-0.25f32; 64];
        let before = (l.clone(), r.clone());
        fx.process(&mut l, &mut r, 64, &[0.0; 192], 120.0);
        assert_eq!((l, r), before);
        assert_eq!(fx.latency_samples(), 0);
        assert!(!fx.accept_state(&fl_state()));

        // CarIn < 0 with no Sytrus carrier built: the modulator (own input) passes
        let mut d = fl_state();
        let at = parse_state(&d).unwrap().params_at + 80 + 24;
        d[at..at + 4].copy_from_slice(&(-1i32).to_le_bytes());
        let mut fx = make(&d);
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 0);
        let own_l: Vec<f32> = (0..64).map(|i| i as f32 * 0.01).collect();
        let own_r: Vec<f32> = (0..64).map(|i| -i as f32 * 0.02).collect();
        let mut l = own_l.clone();
        let mut r = own_r.clone();
        fx.process(&mut l, &mut r, 64, &[0.0; 192], 120.0);
        assert_eq!(l, own_l);
        assert_eq!(r, own_r);
        assert!(!fx.accept_state(&d)); // runsEngine() false: no hand-over
    }

    #[test]
    fn wrapper_sidechain_fallback_and_silence() {
        // modIn = 1 (side input 1), carIn = 2 (side input 2) in `fl_state()`
        let run = |mode: u8| -> Vec<f32> {
            let mut fx = make(&fl_state());
            fx.prepare(44100.0);
            let mut l = vec![0.3f32; 512];
            let mut r = vec![0.3f32; 512];
            let pulse: Vec<f32> = (0..512).map(|i| if i % 97 == 0 { 0.8 } else { 0.0 }).collect();
            let car: Vec<f32> = (0..512).map(|i| (i as f32 * 0.01).sin() * 0.4).collect();
            match mode {
                0 => {} // no sidechain set: modulator falls back to the own input
                1 => {
                    fx.set_sidechain(Some(&pulse), Some(&pulse));
                }
                2 => {
                    fx.set_sidechain(None, None); // routed but silent
                }
                _ => {
                    fx.set_sidechain(Some(&vec![0.0; 512]), Some(&vec![0.0; 512]));
                }
            }
            fx.set_sidechain2(Some(&car), Some(&car));
            fx.process(&mut l, &mut r, 512, &[0.0; 192], 120.0);
            assert!(l.iter().all(|v| v.is_finite()));
            l
        };
        assert_ne!(run(0), run(1), "the routed modulator differs from the own-input fallback");
        assert_eq!(run(2), run(3), "an unresolved side input is silence");
    }

    #[test]
    fn wrapper_accept_state_handover_rules() {
        let state = fl_state();
        let mut fx = make(&state);
        assert!(!fx.accept_state(&state), "not prepared yet (rate 0)");
        fx.prepare(44100.0);

        // a map edit (same layout) is taken, but only one pending hand-over at a time
        let edited = with_map(&state, 3, &[MapPoint::new(0.0, 0.1), MapPoint::new(1.0, 0.9)]);
        assert!(fx.accept_state(&edited));
        assert!(!fx.accept_state(&edited), "previous one not taken yet");
        let mut l = vec![0.0f32; 128];
        let mut r = vec![0.0f32; 128];
        fx.process(&mut l, &mut r, 128, &[0.0; 192], 120.0); // takes the pending state

        // a layout change (band count) rebuilds: refused
        let mut d = edited.clone();
        let at = parse_state(&d).unwrap().params_at + 80 + 12;
        d[at..at + 4].copy_from_slice(&25i32.to_le_bytes());
        assert!(!fx.accept_state(&d));

        // a different install-data trailer is refused
        let other = append_install_data(state.clone(), &InstallData { sg_dat: vec![9], carrier_state: vec![] });
        assert!(!fx.accept_state(&other));

        // garbage is refused
        assert!(!fx.accept_state(&[1, 2, 3]));

        // an option-byte change (same layout) is taken
        let s = parse_state(&edited).unwrap();
        let mut d = edited.clone();
        d[s.params_at + 80 + 32] = 0; // subtractiveGate off
        assert!(fx.accept_state(&d));
    }

    #[test]
    fn wrapper_latency_follows_draft() {
        let mut fx = make(&fl_state());
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 0);
        let mut d = fl_state();
        let at = parse_state(&d).unwrap().params_at + 80 + 16;
        d[at..at + 4].copy_from_slice(&0i32.to_le_bytes()); // Draft on
        let mut fx = make(&d);
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 16);
    }
}
