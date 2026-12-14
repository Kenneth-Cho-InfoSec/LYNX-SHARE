//! The parameter text of `src/core/FruityPhaser.cpp` (FL's Fruity Phaser).
//!
//! The engine is not part of this helper; the text reads the same raw-control
//! quantisation the engine uses.

pub const PARAMS: usize = 9;
pub const MAX_STAGES: i32 = 23;
pub const DEFAULT_RAW: [i32; PARAMS] = [2500, 100, 800, 0, 512, 7, 400, 512, 4000];
pub const RAW_MAX: [i32; PARAMS] = [5000, 1000, 1000, 1024, 1024, 22, 1000, 1024, 5000];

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
