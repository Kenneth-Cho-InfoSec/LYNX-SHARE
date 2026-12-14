//! Port of the pure-logic part of `src/core/XyController.{h,cpp}`: FL's Fruity X-Y
//! Controller and X-Y-Z Controller parameter laws, the `Mover` (target smoothing),
//! the X-Y-Z FL curves, and the FL state import (`fromFl`). The audio `Effect`
//! wrapper itself stays in the DSP crates; a slot's FL input curves are exposed via
//! [`input_curves_of`] / [`targets_with_input_curves`], which mirror its target law.
//!
//! Parameters (EffectSlot::params, 0..1), per axis a (X 0, Y 1, Z 2): 4a + 0 level
//! (the goal), + 1 min, + 2 max, + 3 tension (0.5 = straight); then speed and
//! acceleration (X-Y: 8, 9; X-Y-Z: 12, 13), X-Y-Z curve modes at 14, 15, 16.

use lynx_core::cowvector::CowVector;
use lynx_core::flcurve;
use lynx_core::song::mixer::{EffectKind, EffectSlot, MAX_EFFECT_PARAMS};

/// X-Y-Z only: a hidden parameter after the named ones (not saved while 0).
/// 1 = the slot's FL state holds the axes' INPUT curves and the level of each
/// axis goes through its input curve before the smoother, as FL's does.
pub const FL_INPUT_CURVES: usize = 17;

pub fn axes_of(kind: EffectKind) -> i32 {
    match kind {
        EffectKind::XyController => 2,
        EffectKind::XyzController => 3,
        _ => 0,
    }
}

pub fn is_xy_controller(kind: EffectKind) -> bool {
    axes_of(kind) > 0
}

pub fn level(axis: i32) -> usize {
    (4 * axis) as usize
}

pub fn minimum(axis: i32) -> usize {
    (4 * axis + 1) as usize
}

pub fn maximum(axis: i32) -> usize {
    (4 * axis + 2) as usize
}

pub fn tension(axis: i32) -> usize {
    (4 * axis + 3) as usize
}

pub fn speed(kind: EffectKind) -> usize {
    (4 * axes_of(kind)) as usize
}

pub fn acceleration(kind: EffectKind) -> usize {
    (4 * axes_of(kind) + 1) as usize
}

/// X-Y-Z only: each axis' output curve mode (FL's point mode, value = mode / 12),
/// after speed and acceleration: 14, 15, 16.
pub fn curve_mode(axis: i32) -> usize {
    (14 + axis) as usize
}

pub fn curve_mode_value(mode: i32) -> f32 {
    mode as f32 / 12.0f32
}

pub fn curve_mode_of(value: f32) -> i32 {
    let v = if value.is_finite() { value * 12.0f32 } else { 0.0f32 };
    (v as f64).round().clamp(0.0, (flcurve::MODE_COUNT - 1) as f64) as i32
}

pub fn param_count(kind: EffectKind) -> i32 {
    if kind == EffectKind::XyzController {
        curve_mode(2) as i32 + 1
    } else {
        axes_of(kind) * 4 + 2
    }
}

/// One point of an FL curve (the X-Y-Z's input / output curves): the segment that
/// ends at it has its mode and tension.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CurvePoint {
    pub x: f64,
    pub y: f64,
    pub tension: f32,
    pub mode: i32,
}

fn i32_at(d: &[u8], at: usize) -> i32 {
    if at + 4 <= d.len() {
        i32::from_le_bytes(d[at..at + 4].try_into().unwrap())
    } else {
        0
    }
}

/// FL's X-Y-Z curves from its state (version 3), read in order: 11 x i32, flags,
/// combo, then per axis 8 bytes and two curves (input, output), each i32 3, i32 3,
/// i32 points, 24 bytes per point (f64 x, f64 y, f32 tension, u8 mode, 2 bytes,
/// i8 sign) and a 20-byte tail. [axis][0 input, 1 output]; empty when the state
/// does not parse.
pub fn fl_curves(d: &[u8]) -> Vec<[Vec<CurvePoint>; 2]> {
    let mut axes: Vec<[Vec<CurvePoint>; 2]> = Vec::new();
    if d.len() < 56 {
        return axes;
    }
    let mut pos = 56usize;
    for _a in 0..3 {
        let mut curves: [Vec<CurvePoint>; 2] = [Vec::new(), Vec::new()];
        pos += 8; // (the axis' joystick assignment and flags)
        for curve in curves.iter_mut() {
            if pos + 12 > d.len() {
                return Vec::new();
            }
            let kind = i32_at(d, pos);
            let version = i32_at(d, pos + 4);
            let points = i32_at(d, pos + 8);
            if kind != 3 || version != 3 {
                // (FL's envelope record header, i32 3, i32 3, in every state seen)
                return Vec::new();
            }
            pos += 12;
            if points < 0 || points > 1024 || pos + 24 * (points as usize) + 20 > d.len() {
                return Vec::new();
            }
            for _k in 0..points {
                let x = f64::from_le_bytes(d[pos..pos + 8].try_into().unwrap());
                let y = f64::from_le_bytes(d[pos + 8..pos + 16].try_into().unwrap());
                let tension = f32::from_le_bytes(d[pos + 16..pos + 20].try_into().unwrap());
                let mode = d[pos + 20] as i32;
                if !x.is_finite() || !y.is_finite() || !tension.is_finite() {
                    return Vec::new();
                }
                curve.push(CurvePoint { x, y, tension, mode });
                pos += 24;
            }
            pos += 20; // (the curve's tail)
        }
        axes.push(curves);
    }
    axes
}

/// An FL curve's value at x (the shared envelope evaluator's walk: before the
/// first point its value, segment by segment with its end point's mode / tension,
/// a segment of no length is passed at once, after the last point its value).
/// Empty: x.
pub fn evaluate(curve: &[CurvePoint], x: f64) -> f64 {
    if curve.is_empty() {
        return x;
    }
    let mut left = x - curve.first().unwrap().x;
    if left <= 0.0 {
        return curve.first().unwrap().y;
    }
    for i in 1..curve.len() {
        let a = &curve[i - 1];
        let b = &curve[i];
        let dx = b.x - a.x;
        if dx <= 0.0 {
            // (a jump: passed at once)
            continue;
        }
        if left < dx {
            return a.y
                + (b.y - a.y)
                    * flcurve::shape(
                        b.mode.clamp(0, flcurve::MODE_COUNT - 1),
                        b.tension.clamp(-1.0f32, 1.0f32),
                        left / dx,
                    );
        }
        left -= dx;
    }
    curve.last().unwrap().y
}

/// Whether a curve is FL's straight (0, 0) -> (1, 1).
pub fn is_identity(c: &[CurvePoint]) -> bool {
    c.len() == 2
        && c[0].x == 0.0
        && c[0].y == 0.0
        && c[1].x == 1.0
        && c[1].y == 1.0
        && c[1].tension == 0.0f32
        && matches!(c[1].mode, flcurve::SINGLE_CURVE | flcurve::SINGLE_CURVE2 | flcurve::SINGLE_CURVE3)
}

/// The default parameters (goal centred, full range, straight, FL's default
/// speed / acceleration).
pub fn defaults(kind: EffectKind) -> [f32; MAX_EFFECT_PARAMS] {
    let mut p = [0.0f32; MAX_EFFECT_PARAMS];
    for a in 0..axes_of(kind) {
        p[level(a)] = 0.5;
        p[minimum(a)] = 0.0;
        p[maximum(a)] = 1.0;
        p[tension(a)] = 0.5;
    }
    if axes_of(kind) > 0 {
        p[speed(kind)] = 0.5;
        p[acceleration(kind)] = 0.5;
    }
    p
}

/// The X-Y Controller's tension curve: t = (tension - 0.5) x 256 in -128...128,
/// k = 0.1 (1001^(|t|/128) - 1); t > 0: 1 - ((k + 1)^(1 - p) - 1)/k (concave),
/// t < 0: ((k + 1)^p - 1)/k (convex), t = 0: p.
pub fn shape(position: f64, tension01: f32) -> f64 {
    let p = position.clamp(0.0, 1.0);
    let t = ((tension01 as f64 - 0.5) * 256.0).clamp(-128.0, 128.0);
    if t.abs() < 0.5 {
        return p;
    }
    let k = 0.1 * (1001.0f64.powf(t.abs() / 128.0) - 1.0);
    if t > 0.0 {
        1.0 - ((k + 1.0).powf(1.0 - p) - 1.0) / k
    } else {
        ((k + 1.0).powf(p) - 1.0) / k
    }
}

/// An axis' output for a position 0..1: min + shape(position) x (max - min),
/// clipped to 0..1. The X-Y-Z Controller's shape is its output curve's (FL's
/// envelope point law with the axis' curve mode and tension, param 0..1 = FL's -1...1).
pub fn output(kind: EffectKind, params: &[f32; MAX_EFFECT_PARAMS], axis: i32, position: f64) -> f32 {
    let lo = params[minimum(axis)] as f64;
    let hi = params[maximum(axis)] as f64;
    let f = if kind == EffectKind::XyzController {
        flcurve::shape(
            curve_mode_of(params[curve_mode(axis)]),
            params[tension(axis)] * 2.0f32 - 1.0f32,
            position.clamp(0.0, 1.0),
        )
    } else {
        shape(position, params[tension(axis)])
    };
    (lo + (hi - lo) * f).clamp(0.0, 1.0) as f32
}

/// The target's movement towards the goal (per axis), one step per block of
/// `seconds`. The laws are FL's, per tick of a 96 PPQ song at `bpm`.
#[derive(Clone, Copy, Debug)]
pub struct Mover {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub stage1: [f64; 3],
    pub stage2: [f64; 3], // (X-Y-Z: the smoother's first stages)
    pub ticks: f64,       // (the fraction of a tick left from the last block)
    pub started: bool,
}

impl Default for Mover {
    fn default() -> Self {
        Self {
            position: [0.5, 0.5, 0.5],
            velocity: [0.0; 3],
            stage1: [0.5, 0.5, 0.5],
            stage2: [0.5, 0.5, 0.5],
            ticks: 0.0,
            started: false,
        }
    }
}

const TICKS_PER_BEAT: f64 = 96.0;

impl Mover {
    pub fn step(&mut self, params: &[f32; MAX_EFFECT_PARAMS], kind: EffectKind, seconds: f64, bpm: f64) {
        let axes = axes_of(kind);
        if !self.started {
            for a in 0..axes {
                let v = params[level(a)] as f64;
                self.position[a as usize] = v;
                self.stage1[a as usize] = v;
                self.stage2[a as usize] = v;
            }
            self.velocity = [0.0; 3];
            self.started = true;
            return;
        }
        self.ticks += seconds * bpm.max(10.0) / 60.0 * TICKS_PER_BEAT;
        let whole = self.ticks.min(4096.0) as i32;
        self.ticks -= self.ticks.floor();
        if whole <= 0 {
            return;
        }

        if kind == EffectKind::XyController {
            // FL's X-Y Controller: one 2-D point with a velocity. Speed (FL
            // 1024...2048) sets the pull A, acceleration (256...1024) the inertia
            // D; near the goal (< 0.3) the inertia fades out so it lands without
            // overshoot.
            let speed_raw = 1024.0 + 1024.0 * params[speed(kind)] as f64;
            let accel_raw = 256.0 + 768.0 * params[acceleration(kind)] as f64;
            let pull = if speed_raw >= 2047.5 {
                1.0
            } else {
                (1.0e8f64.powf(speed_raw / 2304.0) - 1.0) * 1.0e-8 + 1.0e-4
            };
            let inertia = if accel_raw >= 1023.5 {
                0.0
            } else {
                (1.0 - (1001.0f64.powf(accel_raw / 1024.0) - 1.0) * 0.001).max(0.0)
            };
            let gx = params[level(0)] as f64;
            let gy = params[level(1)] as f64;
            for _t in 0..whole {
                let dx = gx - self.position[0];
                let dy = gy - self.position[1];
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < 1.0e-9 && self.velocity[0].abs() + self.velocity[1].abs() < 1.0e-9 {
                    self.position[0] = gx;
                    self.position[1] = gy;
                    self.velocity = [0.0; 3];
                    break;
                }
                let d = if dist < 0.3 {
                    inertia * (1.0 - (10.0f64.powf(10.0 * (1.0 - dist / 0.3)) - 1.0) * 1.0e-10)
                } else {
                    inertia
                };
                let step_length = (pull * (1.0 - inertia)).min(dist);
                let (ux, uy) = if dist > 0.0 { (dx / dist, dy / dist) } else { (0.0, 0.0) };
                self.velocity[0] = self.velocity[0] * d + ux * step_length;
                self.velocity[1] = self.velocity[1] * d + uy * step_length;
                self.position[0] = (self.position[0] + self.velocity[0]).clamp(0.0, 1.0);
                self.position[1] = (self.position[1] + self.velocity[1]).clamp(0.0, 1.0);
            }
            return;
        }

        // FL's X-Y-Z Controller: per axis, up to three one-pole stages in series.
        // Time T = (17^(P9/4096) - 1) * 24 ticks (LYNX's Speed s: P9 = 4096 (1 - s));
        // acceleration acc (LYNX's Accel a: acc = 1 + 4a) splits it: n = round
        // (acc + 0.5) stages, the first n - 1 of T / sqrt(acc), the last of that
        // x (1 - (n - acc)); a stage's coefficient is 0.01^(1 / Ts) per tick.
        let p9 = 4096.0 * (1.0 - params[speed(kind)] as f64);
        let total = (17.0f64.powf(p9 / 4096.0) - 1.0) * 24.0;
        let acc = 1.0 + 4.0 * params[acceleration(kind)] as f64;
        let n = (acc + 0.49999).round().clamp(1.0, 3.0) as i32;
        let mut coefficient = [0.0f64; 3];
        for i in 0..3i32 {
            let mut ts = total / acc.sqrt();
            if i == n - 1 {
                ts *= 1.0 - (n as f64 - acc);
            } else if i > n - 1 {
                ts = 0.0;
            }
            coefficient[i as usize] = if ts > 0.0 { 0.01f64.powf(1.0 / ts) } else { 0.0 };
        }
        for a in 0..axes {
            let goal = params[level(a)] as f64;
            let (y0, y1, y2) = (&mut self.stage1[a as usize], &mut self.stage2[a as usize], &mut self.position[a as usize]);
            if total <= 0.0 {
                *y0 = goal;
                *y1 = goal;
                *y2 = goal;
                continue;
            }
            for _t in 0..whole {
                *y0 = goal + (*y0 - goal) * coefficient[0];
                *y1 = *y0 + (*y1 - *y0) * coefficient[1];
                *y2 = *y1 + (*y2 - *y1) * coefficient[2];
            }
            if (*y2 - goal).abs() < 1.526e-6 && (*y0 - goal).abs() < 1.526e-6 {
                *y0 = goal;
                *y1 = goal;
                *y2 = goal;
            }
        }
    }
}

/// The FL input curves an X-Y-Z slot carries (round 190pt): empty per axis when
/// the switch is off, the state does not parse, or the curve is straight.
pub fn input_curves_of(slot: &EffectSlot) -> [Vec<CurvePoint>; 3] {
    let mut input: [Vec<CurvePoint>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    if slot.kind != EffectKind::XyzController || slot.params[FL_INPUT_CURVES] < 0.5 {
        return input;
    }
    let curves = fl_curves(slot.state.as_slice());
    for (a, axis) in curves.iter().enumerate().take(3) {
        if !is_identity(&axis[0]) && !axis[0].is_empty() {
            input[a] = axis[0].clone();
        }
    }
    input
}

/// The params the smoother sees when input curves are in effect: each axis level
/// replaced by its input curve's value (empty curves leave the level alone).
pub fn targets_with_input_curves(
    params: &[f32; MAX_EFFECT_PARAMS],
    input: &[Vec<CurvePoint>; 3],
) -> [f32; MAX_EFFECT_PARAMS] {
    let mut targets = *params;
    for a in 0..3 {
        if !input[a as usize].is_empty() {
            targets[level(a)] = evaluate(&input[a as usize], params[level(a)] as f64) as f32;
        }
    }
    targets
}

/// FL's saved state (0xD5) -> LYNX's slot (None when it doesn't parse). X-Y: i32
/// version + 10 x i32 parameters (levels / min / max 0...65536, tension -128...128,
/// speed, acceleration); X-Y-Z: version 3 (levels, speed, acceleration, each axis'
/// output curve: its ends as Min / Max, its point's mode and tension; round 190pt:
/// the curves read in order, flInputCurves set when an input curve is not straight).
pub fn from_fl(plugin_name: &str, d: &[u8]) -> Option<EffectSlot> {
    if plugin_name == "Fruity X-Y Controller" {
        if d.len() < 44 {
            return None;
        }
        let mut slot = EffectSlot::default();
        slot.kind = EffectKind::XyController;
        slot.params = defaults(slot.kind);
        let raw = |i: i32| i32_at(d, 4 + 4 * i as usize);
        for a in 0..2 {
            slot.params[level(a)] = (raw(4 * a) as f32 / 65536.0f32).clamp(0.0, 1.0);
            slot.params[minimum(a)] = (raw(4 * a + 1) as f32 / 65536.0f32).clamp(0.0, 1.0);
            slot.params[maximum(a)] = (raw(4 * a + 2) as f32 / 65536.0f32).clamp(0.0, 1.0);
            slot.params[tension(a)] = (raw(4 * a + 3) as f32 / 256.0f32 + 0.5f32).clamp(0.0, 1.0);
        }
        // SPD 1024...2048, ACC 256...1024
        slot.params[speed(slot.kind)] = ((raw(8) - 1024) as f32 / 1024.0f32).clamp(0.0, 1.0);
        slot.params[acceleration(slot.kind)] = ((raw(9) - 256) as f32 / 768.0f32).clamp(0.0, 1.0);
        slot.state = CowVector::from_vec(d.to_vec()); // FL's own bytes kept
        return Some(slot);
    }
    if plugin_name == "Fruity X-Y-Z Controller" {
        // version 3: 11 x i32 (0...2 levels 0...65536, 3...5 per-axis speed,
        // 6...8 per-axis acceleration (1024 = 1), 9 the smoothing time, 10
        // joystick), flags, combo, then per axis: joystick, flags and two curves
        if d.len() < 48 {
            return None;
        }
        let mut slot = EffectSlot::default();
        slot.kind = EffectKind::XyzController;
        slot.params = defaults(slot.kind);
        let raw = |i: i32| i32_at(d, 4 + 4 * i as usize);
        for a in 0..3 {
            slot.params[level(a)] = (raw(a) as f32 / 65536.0f32).clamp(0.0, 1.0);
        }
        slot.params[speed(slot.kind)] = (1.0f32 - raw(9) as f32 / 4096.0f32).clamp(0.0, 1.0);
        slot.params[acceleration(slot.kind)] = ((raw(6) as f32 / 1024.0f32 - 1.0f32) / 4.0f32).clamp(0.0, 1.0);
        // each axis' output curve: its ends become Min / Max, its last point's
        // mode and tension the axis' curve. Round 190pt: the curves are read in
        // order (a 3-point curve moves the ones after it), and an input curve
        // that is not straight sets flInputCurves.
        let curves = fl_curves(d);
        for a in 0..curves.len().min(3) {
            let out = &curves[a][1];
            if out.len() >= 2 {
                let a32 = a as i32;
                slot.params[minimum(a32)] = out.first().unwrap().y.clamp(0.0, 1.0) as f32;
                slot.params[maximum(a32)] = out.last().unwrap().y.clamp(0.0, 1.0) as f32;
                if out.last().unwrap().mode < flcurve::MODE_COUNT {
                    slot.params[tension(a32)] = out.last().unwrap().tension.clamp(-1.0, 1.0) * 0.5f32 + 0.5f32;
                    slot.params[curve_mode(a32)] = curve_mode_value(out.last().unwrap().mode);
                }
            }
            if !curves[a][0].is_empty() && !is_identity(&curves[a][0]) {
                slot.params[FL_INPUT_CURVES] = 1.0;
            }
        }
        for a in 0..3i32 {
            if !curves.is_empty() {
                break;
            }
            // (a state whose curves are not FL's records: the fixed places, as before)
            let curve = 56 + (a as usize) * (8 + 160) + 8 + 80;
            if curve + 80 > d.len() || i32_at(d, curve + 8) < 2 {
                continue;
            }
            let points = i32_at(d, curve + 8).min(2) as usize;
            let last = curve + 12 + 24 * (points - 1);
            let y0 = f64::from_le_bytes(d[curve + 12 + 8..curve + 12 + 16].try_into().unwrap());
            let y1 = f64::from_le_bytes(d[last + 8..last + 16].try_into().unwrap());
            let tension_val = f32::from_le_bytes(d[last + 16..last + 20].try_into().unwrap());
            let mode = d[last + 20] as i32;
            if y0.is_finite() && y1.is_finite() {
                slot.params[minimum(a)] = y0.clamp(0.0, 1.0) as f32;
                slot.params[maximum(a)] = y1.clamp(0.0, 1.0) as f32;
            }
            if tension_val.is_finite() && mode < flcurve::MODE_COUNT {
                slot.params[tension(a)] = tension_val.clamp(-1.0, 1.0) * 0.5f32 + 0.5f32;
                slot.params[curve_mode(a)] = curve_mode_value(mode);
            }
        }
        slot.state = CowVector::from_vec(d.to_vec());
        return Some(slot);
    }
    None
}

/// The text a parameter shows ("X level 50%", "Tension +32").
pub fn param_text(kind: EffectKind, param: i32, value: f32) -> String {
    let axes = axes_of(kind);
    if kind == EffectKind::XyzController && param >= curve_mode(0) as i32 && param <= curve_mode(2) as i32 {
        return flcurve::mode_name(curve_mode_of(value)).to_string();
    }
    if param >= 0 && param < axes * 4 {
        let v = value as f64;
        if param % 4 == 3 && kind == EffectKind::XyzController {
            // FL's point tension -1...1 as ±100 %
            return format!("{:+}%", ((v - 0.5) * 200.0).round() as i32);
        }
        if param % 4 == 3 {
            return format!("{:+}", ((v - 0.5) * 256.0).round() as i32);
        }
        return format!("{:.0}%", v * 100.0);
    }
    format!("{:.0}%", value as f64 * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i32s(values: &[i32]) -> Vec<u8> {
        let mut d = Vec::new();
        for v in values {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d
    }

    // From tests/Layer164Tests.inc `xy164_shape_and_output`.
    #[test]
    fn shape_and_output() {
        assert!((shape(0.3, 0.5) - 0.3).abs() < 1e-9);
        for t in [0.0f32, 0.25, 0.75, 1.0] {
            assert!(shape(0.0, t).abs() < 1e-9 && (shape(1.0, t) - 1.0).abs() < 1e-9);
        }
        assert!(shape(0.5, 1.0) > 0.5 && shape(0.5, 0.0) < 0.5);
        let mut p = defaults(EffectKind::XyController);
        p[minimum(1)] = 0.2;
        p[maximum(1)] = 0.6;
        assert!((output(EffectKind::XyController, &p, 1, 0.5) - 0.4).abs() < 1e-6);
        // min above max inverts the axis
        p[minimum(1)] = 1.0;
        p[maximum(1)] = 0.0;
        assert!((output(EffectKind::XyController, &p, 1, 0.25) - 0.75).abs() < 1e-6);
    }

    // From tests/Layer164Tests.inc `xy164_effect_follows_goal`, at Mover level
    // (the C++ test drives the audio effect; position/output are its control outputs).
    #[test]
    fn mover_follows_goal() {
        for kind in [EffectKind::XyController, EffectKind::XyzController] {
            assert_eq!(param_count(kind), if kind == EffectKind::XyzController { 17 } else { 10 });
            let mut params = defaults(kind);
            assert_eq!(params[level(0)], 0.5);
            let mut mover = Mover::default();
            mover.step(&params, kind, 512.0 / 44100.0, 120.0); // first block: snap to goal
            assert!((mover.position[0] - 0.5).abs() < 1e-9);
            assert!((output(kind, &params, 0, mover.position[0]) - 0.5).abs() < 1e-6);
            // the goal jumps: the target moves there smoothly (never past it) and arrives
            params[level(0)] = 1.0;
            let mut last = 0.5f64;
            let mut blocks = 0;
            while mover.position[0] < 1.0 && blocks < 2000 {
                mover.step(&params, kind, 512.0 / 44100.0, 120.0);
                assert!(mover.position[0] >= last && mover.position[0] <= 1.0);
                last = mover.position[0];
                blocks += 1;
            }
            assert!(blocks > 2 && blocks < 2000, "blocks={blocks}");
            assert!((output(kind, &params, 0, mover.position[0]) - 1.0).abs() < 1e-6);
            assert!((output(kind, &params, 1, mover.position[1]) - 0.5).abs() < 1e-6); // Y untouched
        }
        // faster speed arrives sooner
        let time = |spd: f32| {
            let mut params = defaults(EffectKind::XyController);
            params[speed(EffectKind::XyController)] = spd;
            let mut mover = Mover::default();
            mover.step(&params, EffectKind::XyController, 256.0 / 44100.0, 120.0);
            params[level(0)] = 0.0;
            let mut blocks = 0;
            while mover.position[0] > 0.0 && blocks < 100000 {
                mover.step(&params, EffectKind::XyController, 256.0 / 44100.0, 120.0);
                blocks += 1;
            }
            blocks
        };
        assert!(time(0.9) < time(0.2));
    }

    // From tests/Layer164Tests.inc `xy164_fl_state`.
    #[test]
    fn fl_state_xy() {
        let mut d = vec![0u8; 44];
        let values: [i32; 11] = [1, 16384, 0, 65536, 64, 65536, 6553, 58982, 0, 1536, 640];
        for (i, v) in values.iter().enumerate() {
            d[i * 4..i * 4 + 4].copy_from_slice(&(*v).to_le_bytes());
        }
        let slot = from_fl("Fruity X-Y Controller", &d).unwrap();
        assert_eq!(slot.kind, EffectKind::XyController);
        assert!((slot.params[0] - 0.25).abs() < 1e-4 && (slot.params[3] - 0.75).abs() < 1e-4);
        assert!((slot.params[4] - 1.0).abs() < 1e-4 && (slot.params[5] - 0.1).abs() < 1e-3);
        assert!((slot.params[8] - 0.5).abs() < 1e-4 && (slot.params[9] - 0.5).abs() < 1e-4);
        assert_eq!(slot.state.as_slice(), d.as_slice());
        // the output equals the constant value the old import applied
        for o in 0..2 {
            let constant = crate::fl_effects::controller_constant_output("Fruity X-Y Controller", &d, o).unwrap();
            let want = output(slot.kind, &slot.params, o, slot.params[level(o)] as f64);
            assert!((constant - want).abs() < 1e-3, "o={o} constant={constant} want={want}");
        }
        assert!(from_fl("Fruity X-Y Controller", &d[..43]).is_none());
        assert!(from_fl("Fruity X-Y-Z Controller", &d[..44]).is_none()); // < 48 bytes
        assert!(from_fl("No such plugin", &d).is_none());
    }

    // From tests/Dash165Tests.inc `xyz165_curve_modes`.
    #[test]
    fn xyz_curve_modes() {
        let kind = EffectKind::XyzController;
        assert_eq!(param_count(kind), 17);
        assert_eq!(param_count(EffectKind::XyController), 10);
        let mut p = defaults(kind);
        assert_eq!(curve_mode_of(p[curve_mode(0)]), flcurve::SINGLE_CURVE);
        assert!((output(kind, &p, 0, 0.3) - 0.3).abs() < 1e-6);
        p[curve_mode(2)] = curve_mode_value(flcurve::STAIRS);
        p[tension(2)] = 1.0;
        p[maximum(2)] = 0.8;
        assert_eq!(output(kind, &p, 2, 0.2), 0.0);
        assert!((output(kind, &p, 2, 0.8) - 0.8).abs() < 1e-6);
        p[tension(0)] = 0.75; // FL's +0.5
        assert!((output(kind, &p, 0, 0.5) - flcurve::shape(flcurve::SINGLE_CURVE, 0.5, 0.5) as f32).abs() < 1e-6);
        assert_eq!(param_text(kind, curve_mode(2) as i32, p[curve_mode(2)]), "Stairs");
        assert_eq!(param_text(kind, tension(0) as i32, 0.75), "+50%");
        assert_eq!(param_text(EffectKind::XyController, tension(0) as i32, 0.75), "+64");
        assert_eq!(param_text(kind, level(0) as i32, 0.5), "50%");
        for m in 0..flcurve::MODE_COUNT {
            assert_eq!(curve_mode_of(curve_mode_value(m)), m);
        }
    }

    // From tests/Dash165Tests.inc `xyz165_fl_state_curve_tension_and_mode`
    // (the state carries no FL curve records, so the fixed places are read).
    #[test]
    fn fl_state_xyz_fixed_places() {
        let mut d = vec![0u8; 56 + 3 * (8 + 160)];
        d[0..4].copy_from_slice(&3i32.to_le_bytes());
        for a in 0..3usize {
            let curve = 56 + a * (8 + 160) + 8 + 80;
            d[curve + 8..curve + 12].copy_from_slice(&2i32.to_le_bytes());
            let t = if a == 0 { 0.65f32 } else if a == 1 { -0.28 } else { 0.0 };
            d[curve + 12..curve + 20].copy_from_slice(&0.0f64.to_le_bytes());
            d[curve + 20..curve + 28].copy_from_slice(&0.1f64.to_le_bytes());
            d[curve + 36..curve + 44].copy_from_slice(&1.0f64.to_le_bytes());
            d[curve + 44..curve + 52].copy_from_slice(&0.9f64.to_le_bytes());
            d[curve + 52..curve + 56].copy_from_slice(&t.to_le_bytes());
            d[curve + 56] = (if a == 2 { flcurve::WAVE } else { flcurve::SINGLE_CURVE }) as u8;
        }
        let slot = from_fl("Fruity X-Y-Z Controller", &d).unwrap();
        assert_eq!(slot.kind, EffectKind::XyzController);
        assert!((slot.params[tension(0)] - (0.65f32 * 0.5 + 0.5)).abs() < 1e-6);
        assert!((slot.params[tension(1)] - (-0.28f32 * 0.5 + 0.5)).abs() < 1e-6);
        assert_eq!(curve_mode_of(slot.params[curve_mode(2)]), flcurve::WAVE);
        assert!((slot.params[minimum(0)] - 0.1).abs() < 1e-6 && (slot.params[maximum(0)] - 0.9).abs() < 1e-6);
        let want = 0.1 + 0.8 * flcurve::shape(flcurve::SINGLE_CURVE, 0.65, 0.5);
        assert!((output(slot.kind, &slot.params, 0, 0.5) - want as f32).abs() < 1e-5);
    }

    fn xyz_state(levels: [i32; 3], curves: [[Vec<(f64, f64, f64)>; 2]; 3]) -> Vec<u8> {
        // From tests/PatcherXyz190ptTests.inc `xyzState`: 11 parameters, flags,
        // combo, then per axis 8 bytes and two curves with 20-byte tails.
        let mut d = i32s(&[3]);
        for k in 0..11 {
            d.extend_from_slice(&i32s(&[if k < 3 { levels[k] } else { 0 }]));
        }
        d.extend_from_slice(&i32s(&[6, 0x90]));
        for axis in curves.iter() {
            d.extend_from_slice(&[0u8; 8]);
            for curve in axis.iter() {
                d.extend_from_slice(&i32s(&[3, 3, curve.len() as i32]));
                for (k, &(x, y, t)) in curve.iter().enumerate() {
                    d.extend_from_slice(&x.to_le_bytes());
                    d.extend_from_slice(&y.to_le_bytes());
                    d.extend_from_slice(&(t as f32).to_le_bytes());
                    // 24-byte point: mode byte at +20 (0 = single curve), 2 pad, sign at +23
                    d.extend_from_slice(&[0, 0, 0]);
                    d.push(if k == 0 {
                        0
                    } else if t == 0.0 {
                        2
                    } else if t > 0.0 {
                        1
                    } else {
                        0xFF
                    });
                }
                d.extend_from_slice(&i32s(&[0, -1, -1, -1, -1]));
            }
        }
        d
    }

    // From tests/PatcherXyz190ptTests.inc `patcherxyz190pt_xyz_state_and_input_curves`
    // (pure parts; the effect run is replaced by the target law + Mover).
    #[test]
    fn xyz_state_and_input_curves() {
        let straight = vec![(0.0, 0.0, 0.0), (1.0, 1.0, 0.0)];
        let d = xyz_state(
            [4522, 4522, 52264],
            [
                [
                    vec![(0.0, 1.0, 0.0), (0.5, 0.5, 0.0), (0.5, 0.5, 0.0)],
                    straight.clone(),
                ],
                [
                    vec![(0.0, 0.5, 0.0), (0.5, 0.5, 0.0), (0.5, 1.0, 0.0)],
                    vec![(0.0, 0.1, 0.0), (1.0, 0.9, 0.0)],
                ],
                [vec![(0.0, 0.5, 0.0), (1.0, 1.0, 0.0)], straight.clone()],
            ],
        );
        assert_eq!(d.len(), 608); // (FL's own size for such a state, Stroll Up's mapper1)
        let curves = fl_curves(&d);
        assert_eq!(curves.len(), 3);
        assert_eq!(curves[0][0].len(), 3);
        assert_eq!(curves[1][1].len(), 2);
        assert!((evaluate(&curves[0][0], 0.25) - 0.75).abs() < 1e-12);
        assert_eq!(evaluate(&curves[0][0], 0.9), 0.5);
        assert_eq!(evaluate(&curves[1][0], 0.49), 0.5);
        assert_eq!(evaluate(&curves[1][0], 0.5), 1.0);
        assert_eq!(evaluate(&curves[1][0], 0.7), 1.0);
        assert!((evaluate(&curves[2][0], 0.7975) - 0.89875).abs() < 1e-12);
        assert!(is_identity(&curves[0][1]) && !is_identity(&curves[0][0]));
        // a tension bends the segment with FL's single-curve law
        let bent = [
            CurvePoint { x: 0.0, y: 0.8, tension: 0.0, mode: 0 },
            CurvePoint { x: 1.0, y: 0.9375, tension: -0.057, mode: 0 },
        ];
        assert_eq!((160.0 * evaluate(&bent, 0.674561)).round() as i32, 141);

        let slot = from_fl("Fruity X-Y-Z Controller", &d).unwrap();
        assert_eq!(slot.params[FL_INPUT_CURVES], 1.0);
        assert!((slot.params[minimum(1)] - 0.1).abs() < 1e-6 && (slot.params[maximum(1)] - 0.9).abs() < 1e-6);
        assert_eq!(slot.params[minimum(0)], 0.0);
        assert_eq!(slot.params[maximum(0)], 1.0);

        // the level goes through the input curve, then the output curve:
        // X 0.069 -> 0.931; Y 0.069 -> 0.5 -> 0.1 + 0.8 * 0.5
        let input = input_curves_of(&slot);
        assert!(!input[0].is_empty() && !input[1].is_empty() && !input[2].is_empty());
        let targets = targets_with_input_curves(&slot.params, &input);
        let mut mover = Mover::default();
        // first step snaps the target to the (curved) goals, as the effect's first block
        mover.step(&targets, EffectKind::XyzController, 256.0 / 44100.0, 120.0);
        for _ in 0..4 {
            mover.step(&targets, EffectKind::XyzController, 256.0 / 44100.0, 120.0);
        }
        assert!((output(EffectKind::XyzController, &targets, 0, mover.position[0]) - (1.0f32 - 4522.0 / 65536.0)).abs() < 1e-5);
        assert!((output(EffectKind::XyzController, &targets, 1, mover.position[1]) - 0.5).abs() < 1e-5);
        // a Patcher cable into the Y level: past the jump
        let mut moved_params = slot.params;
        moved_params[level(1)] = 0.75;
        let moved = targets_with_input_curves(&moved_params, &input);
        let mut mover2 = Mover::default();
        mover2.step(&moved, EffectKind::XyzController, 256.0 / 44100.0, 120.0);
        assert!((output(EffectKind::XyzController, &moved, 1, mover2.position[1]) - 0.9).abs() < 1e-5);

        // a state whose input curves are all straight sets nothing
        let plain_state = xyz_state(
            [32768, 32768, 32768],
            [
                [straight.clone(), straight.clone()],
                [straight.clone(), straight.clone()],
                [straight.clone(), straight.clone()],
            ],
        );
        assert_eq!(plain_state.len(), 560);
        let s = from_fl("Fruity X-Y-Z Controller", &plain_state).unwrap();
        assert_eq!(s.params[FL_INPUT_CURVES], 0.0);
        assert!(input_curves_of(&s).iter().all(|c| c.is_empty()));
    }
}
