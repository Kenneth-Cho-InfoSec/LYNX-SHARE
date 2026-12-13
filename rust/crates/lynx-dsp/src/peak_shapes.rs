//! Port of `src/core/PeakShapes.h`.
//!
//! LYNX's extra LFO shapes for the Peak Controller, a LYNX extra next to FL's own five
//! (Sine, Triangle, Square, Saw, Random), which stay the default so FL projects play
//! exactly as in FL.
//!
//! Stored in the slot's hidden parameter `extraShapeParam` (after FL's twelve):
//! - 0 = none: FL's Shape plays, with exactly the code it always had;
//! - 1..11 = the shapes below (table revision 1). The ids never change.
//!
//! FL's Phase, Tension, Speed and the song lock apply to every shape.

pub const EXTRA_SHAPE_PARAM: usize = 12; // EffectSlot::params index (FL's 12: Base ... Ramp)
pub const REVISION: i32 = 1;
pub const COUNT: i32 = 11; // ids 1..count
pub const ID_SCALE: f32 = 64.0; // the stored value = id / 64 (room for later revisions)

pub mod id {
    pub const NONE: i32 = 0;
    pub const RAMP_DOWN: i32 = 1; // falling saw (FL's Saw rises)
    pub const EXP_RISE: i32 = 2; // slow start, fast end: e^(k.x) curve
    pub const EXP_FALL: i32 = 3; // a hit that decays: the sidechain / pumping curve
    pub const TRI_SKEW: i32 = 4; // a triangle with its top at 1/4 (fast rise, slow fall)
    pub const HALF_SINE: i32 = 5; // the positive half of a sine, every period (a bounce)
    pub const PULSE25: i32 = 6; // high for the first quarter only
    pub const STEPS4: i32 = 7; // a rising staircase of 4 steps
    pub const STEPS8: i32 = 8;
    pub const STEPS16: i32 = 9;
    pub const SMOOTH_RANDOM: i32 = 10; // a new random value every period, glided to with a cosine curve
    pub const RANDOM_X4: i32 = 11; // sample & hold four times a period
}

/// names as the editor shows them (English; translated by the UI), index = id - 1
pub fn name(id: i32) -> &'static str {
    const NAMES: [&str; COUNT as usize] = [
        "Ramp down",
        "Exp rise",
        "Exp fall",
        "Triangle skew",
        "Half sine",
        "Pulse 25%",
        "Steps 4",
        "Steps 8",
        "Steps 16",
        "Smooth random",
        "Random x4",
    ];
    if id >= 1 && id <= COUNT { NAMES[(id - 1) as usize] } else { "" }
}

/// the stored value -> the id (0 for anything that is not a known id of this revision: FL's shape plays)
pub fn id_of(stored: f32) -> i32 {
    let id = ((stored as f64) * (ID_SCALE as f64)).round() as i32;
    if id >= 1 && id <= COUNT { id } else { 0 }
}

pub fn value_of(id: i32) -> f32 {
    if id >= 1 && id <= COUNT { id as f32 / ID_SCALE } else { 0.0 }
}

/// a reproducible value in -1..1 for a whole number (FL's Random table is a fixed list too)
pub fn noise(n: u32, seed: u32) -> f64 {
    let mut h = n.wrapping_mul(2654435761) ^ seed;
    h ^= h >> 15;
    h = h.wrapping_mul(2246822519);
    h ^= h >> 13;
    h = h.wrapping_mul(3266489917);
    h ^= h >> 16;
    (h & 0xffffff) as f64 / 0x800000 as f64 - 1.0
}

/// shape `id` at phase φ (0..1) of period `period` (its whole-cycle count), as 0..1
pub fn wave(id: i32, phase: f64, period: u32) -> f64 {
    let pi = 3.141592653589793;
    let x = if phase < 0.0 {
        0.0
    } else if phase >= 1.0 {
        0.999999999
    } else {
        phase
    };
    match id {
        id::RAMP_DOWN => 1.0 - x,
        id::EXP_RISE => ((4.0 * x).exp() - 1.0) / (4.0f64.exp() - 1.0),
        id::EXP_FALL => ((4.0 * (1.0 - x)).exp() - 1.0) / (4.0f64.exp() - 1.0),
        id::TRI_SKEW => {
            if x < 0.25 {
                x / 0.25
            } else {
                (1.0 - x) / 0.75
            }
        }
        id::HALF_SINE => (pi * x).sin(),
        id::PULSE25 => {
            if x < 0.25 {
                1.0
            } else {
                0.0
            }
        }
        id::STEPS4 => (x * 4.0).floor() / 3.0,
        id::STEPS8 => (x * 8.0).floor() / 7.0,
        id::STEPS16 => (x * 16.0).floor() / 15.0,
        id::SMOOTH_RANDOM => {
            let a = noise(period, 0x5eed);
            let b = noise(period.wrapping_add(1), 0x5eed);
            let t = 0.5 - 0.5 * (pi * x).cos();
            (a + (b - a) * t + 1.0) * 0.5
        }
        id::RANDOM_X4 => (noise(period.wrapping_mul(4).wrapping_add((x * 4.0) as u32), 0x4a11) + 1.0) * 0.5,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_value_round_trips() {
        for id in 0..=12 {
            let stored = value_of(id);
            assert_eq!(id_of(stored), if id == 0 || id > COUNT { 0 } else { id });
        }
        assert_eq!(id_of(0.0), 0);
        assert_eq!(id_of(0.9), 0);
        assert_eq!(id_of(-1.0), 0);
    }

    #[test]
    fn wave_ranges() {
        for id in 1..=COUNT {
            for i in 0..64 {
                let v = wave(id, i as f64 / 64.0, 7);
                assert!((0.0..=1.0).contains(&v), "id={id} v={v}");
            }
        }
        assert_eq!(wave(0, 0.3, 1), 0.0);
        assert_eq!(wave(id::RAMP_DOWN, 0.0, 0), 1.0);
        assert_eq!(wave(id::PULSE25, 0.3, 0), 0.0);
    }

    #[test]
    fn random_shapes_are_reproducible() {
        assert_eq!(wave(id::SMOOTH_RANDOM, 0.4, 3), wave(id::SMOOTH_RANDOM, 0.4, 3));
        assert_eq!(wave(id::RANDOM_X4, 0.4, 3), wave(id::RANDOM_X4, 0.4, 3));
        assert_ne!(wave(id::RANDOM_X4, 0.1, 3), wave(id::RANDOM_X4, 0.4, 3));
    }

    #[test]
    fn names() {
        assert_eq!(name(1), "Ramp down");
        assert_eq!(name(COUNT), "Random x4");
        assert_eq!(name(0), "");
        assert_eq!(name(COUNT + 1), "");
    }
}
