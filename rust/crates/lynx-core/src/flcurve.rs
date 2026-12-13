//! FL Studio's envelope / curve point law: the shape of the segment that ends at a point, from that
//! point's mode and tension (−1…1). Port of `src/core/FlCurve.cpp`.

pub const SINGLE_CURVE: i32 = 0;
pub const DOUBLE_CURVE: i32 = 1;
pub const HOLD: i32 = 2;
pub const STAIRS: i32 = 3;
pub const SMOOTH_STAIRS: i32 = 4;
pub const PULSE: i32 = 5;
pub const WAVE: i32 = 6;
pub const SINGLE_CURVE2: i32 = 7;
pub const DOUBLE_CURVE2: i32 = 8;
pub const HALF_SINE: i32 = 9;
pub const SMOOTH: i32 = 10;
pub const SINGLE_CURVE3: i32 = 11;
pub const DOUBLE_CURVE3: i32 = 12;
pub const MODE_COUNT: i32 = 13;

fn ln_million() -> f64 {
    1_000_001.0f64.ln()
}

// FL's Round: to the nearest, ties to even (the FPU's mode)
fn round_fl(v: f64) -> f64 {
    v.round_ties_even()
}

// The segment's prepared form (FL computes it once per point).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub mode: i32,
    pub sign: i32, // −1, 0, +1 (the tension's sign); 2 = straight
    pub c0: f32,
    pub c1: f32,
    pub c2: f32,
}

impl Default for Segment {
    fn default() -> Self {
        Self { mode: SINGLE_CURVE, sign: 2, c0: 0.0, c1: 0.0, c2: 0.0 }
    }
}

// the single-curve law of modes 0 / 1: c0 = the tension (its sign), c1 = 1 / k, c2 = ln (k + 1),
// k = 1000001^|t| − 1
fn single(s: &Segment, x: f64) -> f64 {
    if s.c0 == 0.0f32 {
        return x;
    }
    if s.c0 > 0.0f32 {
        1.0 - (((1.0 - x) * s.c2 as f64).exp() - 1.0) * s.c1 as f64
    } else {
        ((x * s.c2 as f64).exp() - 1.0) * s.c1 as f64
    }
}

// FL's step / period count of modes 3…6: round (0.001 (1000001^(1 − 0.6 |t|) − 1)) (+ 1 for stairs
// with t ≥ 0).
pub fn count(mode: i32, tension: f32) -> i32 {
    if mode < STAIRS || mode > WAVE {
        return -1;
    }
    let e = (1.0 - (tension.abs() as f64) * 0.6) as f32;
    let n = round_fl(((e as f64 * ln_million()).exp() - 1.0) as f32 as f64 * 0.001) as i32;
    if mode == STAIRS && tension >= 0.0f32 {
        n + 1
    } else {
        n
    }
}

pub fn prepare(mode: i32, tension: f32) -> Segment {
    let mut s = Segment::default();
    s.mode = mode.clamp(0, MODE_COUNT - 1);
    let t = if tension.is_finite() { tension.clamp(-1.0, 1.0) } else { 0.0 };
    s.sign = if t == 0.0 { 0 } else if t < 0.0 { -1 } else { 1 };
    let n = count(s.mode, t);
    let side = if t < 0.0 { -1.0f32 } else { 1.0f32 };
    match s.mode {
        SINGLE_CURVE | DOUBLE_CURVE => {
            let k = ((t.abs() as f64) * ln_million()).exp() - 1.0;
            s.c0 = t;
            s.c1 = if k > 0.0 { (1.0 / k) as f32 } else { 0.0 };
            s.c2 = (k + 1.0).ln() as f32;
        }
        STAIRS => {
            s.c2 = side * 0.5;
            s.c0 = (n + 1) as f32;
            s.c1 = 1.0 / (s.c0 - side);
        }
        SMOOTH_STAIRS => {
            s.c0 = (n + 1) as f32;
            s.c1 = 1.0 / s.c0;
        }
        PULSE => {
            s.c2 = side * 0.5;
            s.c0 = ((n + 1) * 2) as f32;
            s.c1 = 6.2831855;
        }
        WAVE => {
            s.c0 = n as f32 + 0.5;
            s.c1 = 6.2831855;
            if n == 0 && s.sign > 0 {
                s.sign = 2;
            }
        }
        SINGLE_CURVE2 | DOUBLE_CURVE2 => s.c0 = t,
        HALF_SINE => s.c0 = t.abs(),
        SINGLE_CURVE3 | DOUBLE_CURVE3 => {
            let a = ((t.abs() as f64) * 0.9).max(1.52587890625e-05);
            let b = 1.0 - a;
            s.c0 = (1.0 - b * b * b) as f32;
            s.c1 = (1.0f32 - s.c0) / s.c0;
            s.c2 = s.c1;
            if s.sign > 0 {
                s.c1 = -s.c1;
                s.c2 = s.c1 - 1.0;
            }
            if s.mode == DOUBLE_CURVE3 {
                s.c1 = (s.c1 as f64 * 0.5) as f32;
                s.c2 = (s.c2 as f64 * 0.5) as f32;
            }
        }
        _ => s.sign = 2, // smooth (needs its neighbours), hold
    }
    // zero tension is straight in modes 0, 1, 7, 8, 9, 11, 12 (FL's mask 0x1B83)
    if t == 0.0 && ((0x1B83u32 >> s.mode) & 1) != 0 {
        s.sign = 2;
    }
    if s.mode == HOLD {
        s.sign = 0;
    }
    s
}

// Mode 10, "Smooth": a cubic Hermite segment from y0 to y1 over dx, the end slopes from the
// neighbouring segments (only from neighbours that are Smooth themselves).
#[derive(Clone, Copy, Debug)]
pub struct SmoothSide {
    pub smooth: bool, // that neighbour segment exists and is in Smooth mode
    pub dx: f64,      // its length (any unit, the same as the segment's)
    pub y: f64,       // before: the level where it starts; after: the level where it ends
    pub has_y: bool,  // before only: false when there is no point before the neighbour's start
}

impl Default for SmoothSide {
    fn default() -> Self {
        Self { smooth: false, dx: 0.0, y: 0.0, has_y: true }
    }
}

pub fn prepare_smooth(
    tension: f32,
    dx: f64,
    y0: f64,
    y1: f64,
    before: &SmoothSide,
    after: &SmoothSide,
) -> Segment {
    const EPS: f64 = 5.960464477539063e-08; // 2^-24
    let mut s = Segment::default();
    s.mode = SMOOTH;
    let t = if tension.is_finite() { tension.clamp(-1.0, 1.0) } else { 0.0 };
    s.sign = if t == 0.0 { 0 } else if t < 0.0 { -1 } else { 1 };
    let h = if dx > EPS { dx } else { EPS };
    let mut rp = 1.0;
    let mut ypp = y0;
    if before.smooth {
        rp = before.dx / h;
        if before.has_y {
            ypp = before.y;
        }
    }
    let mut rn = 1.0;
    let mut yn = y1;
    if after.smooth {
        rn = after.dx / h;
        yn = after.y;
    }
    let d = y1 - y0;
    if !(d.abs() >= EPS) {
        // a flat segment is straight
        s.sign = 2;
        return s;
    }
    let a = (ypp - y0) / d;
    let b = (yn - y0) / d;
    rp = if rp > EPS { rp } else { EPS };
    rn = if rn > EPS { rn } else { EPS };
    // the neighbours' slopes in this segment's units; each end takes a weighted harmonic mean with
    // this segment's own slope (1), and 0 when the two disagree in direction (no overshoot)
    let sr = ((b - 1.0) / rn) as f32;
    let sl = (-a / rp) as f32;
    if sr > 0.0 {
        let w1 = rn as f32 * 2.0 + 1.0;
        let w2 = rn as f32 + 2.0;
        s.c0 = (sr * (w1 + w2)) / (w1 * sr + w2);
    }
    if sl > 0.0 {
        let w1 = 2.0 + rp as f32;
        let w2 = 1.0 + rp as f32 * 2.0;
        s.c1 = (sl * (w1 + w2)) / (w1 + w2 * sl);
    }
    s.c2 = (1.0 - t.abs() as f64) as f32;
    s
}

pub fn evaluate(s: &Segment, x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    if s.sign == 2 && s.mode != HOLD {
        return x;
    }
    match s.mode {
        SINGLE_CURVE => single(s, x),
        DOUBLE_CURVE => {
            if x < 0.5 {
                single(s, x * 2.0) * 0.5
            } else {
                1.0 - single(s, (1.0 - x) * 2.0) * 0.5
            }
        }
        HOLD => 0.0,
        STAIRS => round_fl(x * s.c0 as f64 - s.c2 as f64) * s.c1 as f64,
        SMOOTH_STAIRS => {
            let mut d = x * s.c0 as f64 - 0.5;
            let i = round_fl(d - 0.5);
            d = (d - i) * 2.0 - 1.0;
            if s.sign < 0 {
                let e = 1.0 - d.abs();
                d = (1.0 - e * e * e) * if d < 0.0 { -1.0 } else { 1.0 };
            } else {
                d = d * d * d;
            }
            (i + d * 0.5 + 1.0) * s.c1 as f64
        }
        PULSE => ((round_fl(x * s.c0 as f64 - s.c2 as f64) as i64) & 1) as f64,
        WAVE => {
            if s.sign < 0 {
                (((x * s.c0 as f64 + 0.75) * s.c1 as f64).sin() + 1.0) * 0.5
            } else {
                let d = x * s.c0 as f64 - 0.5;
                let i = round_fl(d - 0.5);
                ((d - i) * 2.0 - 1.0).abs()
            }
        }
        SINGLE_CURVE2 => {
            let u = if s.sign > 0 { 1.0 - x } else { x };
            let u3 = u * u * u;
            x - (u3 * u3 - u) * s.c0 as f64
        }
        DOUBLE_CURVE2 => {
            if x < 0.5 {
                let y = x * 2.0;
                let u = if s.sign > 0 { 1.0 - y } else { y };
                let u3 = u * u * u;
                (y - (u3 * u3 - u) * s.c0 as f64) * 0.5
            } else {
                let y = (1.0 - x) * 2.0;
                let u = if s.sign > 0 { 1.0 - y } else { y };
                let u3 = u * u * u;
                1.0 - (y - (u3 * u3 - u) * s.c0 as f64) * 0.5
            }
        }
        HALF_SINE => {
            let g = if s.sign < 1 {
                1.0 - (x * 1.5707963705062866).cos()
            } else {
                (x * 1.5707963705062866).sin()
            };
            x - (x - g) * s.c0 as f64
        }
        SINGLE_CURVE3 => {
            if s.sign < 1 {
                s.c1 as f64 / (1.0 - s.c0 as f64 * x) - s.c2 as f64
            } else {
                s.c1 as f64 / (1.0 - s.c0 as f64 * (1.0 - x)) - s.c2 as f64
            }
        }
        DOUBLE_CURVE3 => {
            if x < 0.5 {
                let y = x * 2.0;
                if s.sign < 1 {
                    s.c1 as f64 / (1.0 - s.c0 as f64 * y) - s.c2 as f64
                } else {
                    s.c1 as f64 / (1.0 - s.c0 as f64 * (1.0 - y)) - s.c2 as f64
                }
            } else {
                let y = (1.0 - x) * 2.0;
                if s.sign < 1 {
                    1.0 - s.c1 as f64 / (1.0 - s.c0 as f64 * y) + s.c2 as f64
                } else {
                    1.0 - s.c1 as f64 / (1.0 - s.c0 as f64 * (1.0 - y)) + s.c2 as f64
                }
            }
        }
        SMOOTH => {
            let x2 = x * x;
            let x1 = x - 1.0;
            x + ((((x2 * 3.0 - x2 * 2.0 * x) + x2 * x1 * s.c0 as f64) + x * x1 * x1 * s.c1 as f64) - x)
                * s.c2 as f64
        }
        _ => x,
    }
}

pub fn shape(mode: i32, tension: f32, x: f64) -> f64 {
    evaluate(&prepare(mode, tension), x)
}

pub fn mode_name(mode: i32) -> &'static str {
    const NAMES: [&str; MODE_COUNT as usize] = [
        "Single curve",
        "Double curve",
        "Hold",
        "Stairs",
        "Smooth stairs",
        "Pulse",
        "Wave",
        "Single curve 2",
        "Double curve 2",
        "Half sine",
        "Smooth",
        "Single curve 3",
        "Double curve 3",
    ];
    NAMES[mode.clamp(0, MODE_COUNT - 1) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    // The documented law written out again, apart from this module (from Curves190bwTests.inc).
    fn law(mode: i32, t: f64, x: f64) -> f64 {
        let pi = 3.14159265358979323846;
        let k = 1_000_001.0f64.powf(t.abs()) - 1.0;
        let single = |u: f64| {
            if t == 0.0 {
                return u;
            }
            if t > 0.0 {
                1.0 - ((k + 1.0).powf(1.0 - u) - 1.0) / k
            } else {
                ((k + 1.0).powf(u) - 1.0) / k
            }
        };
        let mut n = round_fl(0.001 * ((1_000_001.0f64.powf((1.0 - 0.6 * t.abs()) as f32 as f64)) - 1.0) as f32 as f64) as i32;
        let side = if t < 0.0 { -1.0 } else { 1.0 };
        let six = |u: f64| {
            let v = if t > 0.0 { 1.0 - u } else { u };
            u - (v.powf(6.0) - v) * t
        };
        let a = (t.abs() * 0.9).max(1.0 / 65536.0);
        let p = 1.0 - (1.0 - a).powi(3);
        let hyper = |u: f64| {
            if t == 0.0 {
                return u;
            }
            let q = (1.0 - p) / p;
            if t > 0.0 {
                1.0 + q - q / (1.0 - p * (1.0 - u))
            } else {
                q / (1.0 - p * u) - q
            }
        };
        match mode {
            SINGLE_CURVE => single(x),
            DOUBLE_CURVE => {
                if x < 0.5 {
                    single(2.0 * x) * 0.5
                } else {
                    1.0 - single(2.0 * (1.0 - x)) * 0.5
                }
            }
            HOLD => 0.0,
            STAIRS => {
                if t >= 0.0 {
                    n += 1;
                }
                round_fl(x * (n + 1) as f64 - side * 0.5) / (n as f64 + 1.0 - side)
            }
            SMOOTH_STAIRS => {
                let d = x * (n + 1) as f64 - 0.5;
                let i = round_fl(d - 0.5);
                let mut f = (d - i) * 2.0 - 1.0;
                f = if t < 0.0 {
                    (1.0 - (1.0 - f.abs()).powi(3)) * if f < 0.0 { -1.0 } else { 1.0 }
                } else {
                    f * f * f
                };
                (i + f * 0.5 + 1.0) / (n + 1) as f64
            }
            PULSE => ((round_fl(x * 2.0 * (n + 1) as f64 - side * 0.5) as i64) & 1) as f64,
            WAVE => {
                if t < 0.0 {
                    return (((x * (n as f64 + 0.5) + 0.75) * 2.0 * pi).sin() + 1.0) * 0.5;
                }
                if n == 0 {
                    return x;
                }
                let d = x * (n as f64 + 0.5) - 0.5;
                ((d - round_fl(d - 0.5)) * 2.0 - 1.0).abs()
            }
            SINGLE_CURVE2 => six(x),
            DOUBLE_CURVE2 => {
                if x < 0.5 {
                    six(2.0 * x) * 0.5
                } else {
                    1.0 - six(2.0 * (1.0 - x)) * 0.5
                }
            }
            HALF_SINE => {
                let g = if t > 0.0 { (x * pi * 0.5).sin() } else { 1.0 - (x * pi * 0.5).cos() };
                x - (x - g) * t.abs()
            }
            SINGLE_CURVE3 => hyper(x),
            DOUBLE_CURVE3 => {
                if x < 0.5 {
                    hyper(2.0 * x) * 0.5
                } else {
                    1.0 - hyper(2.0 * (1.0 - x)) * 0.5
                }
            }
            _ => x,
        }
    }

    #[test]
    fn curves190bw_every_mode_follows_fls_law() {
        let tensions: [f32; 9] = [-1.0, -0.725, -0.4, -0.28, 0.0, 0.28, 0.5, 0.65, 1.0];
        for m in 0..MODE_COUNT {
            if m == SMOOTH {
                continue;
            }
            for &t in &tensions {
                let mut tick = 7;
                while tick < 3840 {
                    let x = tick as f64 / 3840.0;
                    let want = law(m, t as f64, x);
                    let got = shape(m, t, x);
                    let mut d = (got - want).abs();
                    if (STAIRS..=PULSE).contains(&m) && d > 1e-4 {
                        d = (got - law(m, t as f64, x - 1e-4))
                            .abs()
                            .min((got - law(m, t as f64, x + 1e-4)).abs());
                    }
                    assert!(d < 2e-5, "mode {m} tension {t} x {x}: got {got} want {want}");
                    tick += 61;
                }
                // the ends (the step / oscillator modes do not end at 1 by design)
                if !(HOLD..=WAVE).contains(&m) {
                    assert!((shape(m, t, 0.0) - 0.0).abs() < 1e-5, "mode {m} x=0");
                    assert!((shape(m, t, 1.0) - 1.0).abs() < 1e-5, "mode {m} t {t} x=1");
                }
            }
        }
        // values worked by hand
        assert_eq!(shape(HOLD, 0.3, 3839.0 / 3840.0), 0.0);
        assert!((shape(SINGLE_CURVE2, 1.0, 0.5) - (0.5 - (1.0 / 64.0 - 0.5))).abs() < 1e-6);
        assert!((shape(HALF_SINE, 1.0, 0.5) - 0.70710678).abs() < 1e-6);
        assert!((shape(WAVE, -1.0, 0.5) - 0.5).abs() < 1e-6); // half a sine period, at its middle
    }

    #[test]
    fn curves190bw_smooth_takes_its_slopes_from_smooth_neighbours() {
        // three points on a line: first segment starts flat, ends with the line's slope, 2x² − x³
        let before = SmoothSide::default();
        let after = SmoothSide { smooth: true, dx: 1000.0, y: 1.0, has_y: true };
        for x in [0.1, 0.25, 0.5, 0.8] {
            let s = prepare_smooth(0.0, 1000.0, 0.0, 0.5, &before, &after);
            let want = 2.0 * x * x - x * x * x;
            assert!((evaluate(&s, x) - want).abs() < 1e-6, "x {x}");
        }
        // a lone Smooth segment has flat ends: the smoothstep 3x² − 2x³
        let s = prepare_smooth(0.0, 1000.0, 0.0, 1.0, &SmoothSide::default(), &SmoothSide::default());
        assert!((evaluate(&s, 0.25) - (3.0 * 0.0625 - 2.0 * 0.015625)).abs() < 1e-6);
        // the tension pulls the curve back to the straight line (full tension: straight)
        let s = prepare_smooth(0.5, 1000.0, 0.0, 1.0, &SmoothSide::default(), &SmoothSide::default());
        assert!((evaluate(&s, 0.25) - (0.25 + 0.5 * (3.0 * 0.0625 - 2.0 * 0.015625 - 0.25))).abs() < 1e-6);
        let s = prepare_smooth(-1.0, 1000.0, 0.0, 1.0, &SmoothSide::default(), &SmoothSide::default());
        assert!((evaluate(&s, 0.25) - 0.25).abs() < 1e-6);
        // a flat Smooth segment stays flat
        let s = prepare_smooth(0.0, 500.0, 0.4, 0.4, &SmoothSide::default(), &SmoothSide::default());
        assert_eq!(evaluate(&s, 0.5), 0.5);
        assert_eq!(s.sign, 2);
    }
}
