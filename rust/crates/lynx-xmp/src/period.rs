//! Period / note conversions, ported from `src/period.c`.

use crate::module::PeriodMode;

pub const PERIOD_BASE: f64 = 13696.0;
pub const C4_PERIOD: f64 = 428.0;
pub const C4_PAL_RATE: f64 = 8287.0;

/// `libxmp_note_to_period`: `n` is the period exponent note (0..=119),
/// `f` the finetune in 1/128 semitone units.
pub fn note_to_period(mode: PeriodMode, n: f64, f: f64) -> f64 {
    let d = n + f / 128.0;
    match mode {
        PeriodMode::Linear => (240.0 - d) * 16.0,
        PeriodMode::Amiga => PERIOD_BASE / 2f64.powf(d / 12.0),
    }
}

/// `libxmp_period_to_note`, used by the MOD loader.
pub fn period_to_note(p: f64) -> i32 {
    if p <= 0.0 {
        return 0;
    }
    (12.0 * (PERIOD_BASE / p).log2()).round() as i32
}

/// The mixer step (sample frames per output frame):
/// `step = C4_PERIOD * c5spd / (rate * period)`.
pub fn period_to_step(c5spd: f64, period: f64, rate: f64) -> f64 {
    if period < 1.0 {
        return 0.0;
    }
    C4_PERIOD * c5spd / rate / period
}
