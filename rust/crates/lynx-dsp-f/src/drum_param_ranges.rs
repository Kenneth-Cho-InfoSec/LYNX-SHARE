//! Port of `src/core/DrumParamRanges.h`: the raw range of every automatable parameter of FL's drum and
//! physical-model generators, by the engine's own parameter index (the Min / Max of the control in the
//! plugin's FL editor form).
//!
//! Header-only in the C++ so the engines (and the stand-alone render tools that link one engine) map an
//! automation value 0…1 to the raw value without the editor tables of `core/DrumControls`.

/// A control's raw range.
#[derive(Clone, Copy, Debug, Default)]
pub struct Range {
    pub valid: bool,
    pub low: f32,
    pub high: f32,
    pub integer: bool,
}

impl Range {
    /// Automation value 0…1 → raw value (linear, rounded for whole-number controls).
    pub fn raw(&self, value01: f32) -> f32 {
        let v = if value01 <= 0.0 {
            0.0
        } else if value01 >= 1.0 {
            1.0
        } else {
            value01
        };
        let r = self.low + v * (self.high - self.low);
        if self.integer { r.round() } else { r }
    }
}

pub const NONE: Range = Range { valid: false, low: 0.0, high: 1.0, integer: false };
pub const UNIT: Range = Range { valid: true, low: 0.0, high: 1.0, integer: false };
pub const FLAG: Range = Range { valid: true, low: 0.0, high: 1.0, integer: true };

pub const fn ints(low: f32, high: f32) -> Range {
    Range { valid: true, low, high, integer: true }
}

pub fn fruit_kick(i: i32) -> Range {
    const R: [Range; 6] = [
        ints(-2400.0, 3600.0),
        ints(-1200.0, 1200.0),
        ints(0.0, 256.0),
        ints(0.0, 256.0),
        ints(0.0, 64.0),
        ints(0.0, 128.0),
    ];
    if (0..6).contains(&i) { R[i as usize] } else { NONE }
}

pub fn plucked(i: i32) -> Range {
    const R: [Range; 5] = [ints(0.0, 256.0), ints(0.0, 128.0), ints(0.0, 1.0), ints(0.0, 1.0), ints(0.0, 1.0)];
    if (0..5).contains(&i) { R[i as usize] } else { NONE }
}

/// Drumpad's 38 (Drumaxx's pads hold the same set at pad·44 + 5).
pub fn drumpad(i: i32) -> Range {
    if i == 0 {
        return FLAG;
    }
    if (30..=33).contains(&i) {
        return ints(0.0, 28.0); // velocity modulation targets
    }
    if i > 0 && i < 38 { UNIT } else { NONE }
}

pub fn drumaxx(i: i32) -> Range {
    if (0..16 * 44).contains(&i) {
        let j = i % 44;
        if j == 0 || j == 1 {
            return UNIT; // volume, pan
        }
        if j == 2 || j == 3 {
            return FLAG; // mute, solo
        }
        return if (5..43).contains(&j) { drumpad(j - 5) } else { NONE };
    }
    if i == 0x2c1 || (0x2c4..=0x2cb).contains(&i) || i == 0x2cd || i == 0x2ce {
        return UNIT; // master, EQ bands, limiter gain / release
    }
    if i == 0x2c3 || i == 0x2cc { FLAG } else { NONE }
}

pub fn bass_drum(i: i32) -> Range {
    if (0..23).contains(&i) { UNIT } else { NONE }
}

/// DrumSynth Live: patch slot·38 + j (120 slots).
pub fn drum_synth(i: i32) -> Range {
    if !(0..120 * 38).contains(&i) {
        return NONE;
    }
    let j = i % 38;
    match j {
        0 | 35 | 37 => ints(0.0, 128.0),
        1 => ints(-64.0, 64.0),
        2 | 3 | 16 => ints(-50.0, 50.0),
        4 | 10 => ints(0.0, 1000.0),
        15 => ints(-1.0, 17.0),
        18 | 23 => ints(0.0, 100.0),
        22 | 32 => ints(0.0, 1.0),
        24 => ints(0.0, 5.0),
        34 | 36 => NONE,
        _ if (25..=31).contains(&j) => ints(-50.0, 50.0),
        _ => ints(0.0, 127.0), // 5…9, 11…14, 17, 19…21, 33
    }
}

pub fn sakura(i: i32) -> Range {
    if i == 7 || i == 12 || i == 21 || i == 23 || (55..=63).contains(&i) || i == 70 || i == 74 {
        return FLAG;
    }
    if (79..79 + 32).contains(&i) {
        let j = (i - 79) % 4;
        return match j {
            0 => ints(0.0, 8.0),
            1 => UNIT,
            2 => FLAG,
            _ => ints(0.0, 14.0),
        };
    }
    if i == 111 {
        return ints(0.0, 6.0);
    }
    if i == 112 {
        return ints(0.0, 9.0);
    }
    if (0..78).contains(&i) || i == 113 { UNIT } else { NONE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_map_and_round() {
        assert!(bass_drum(0).valid && !bass_drum(23).valid);
        let r = fruit_kick(0); // -2400…3600, whole numbers
        assert_eq!(r.raw(0.0), -2400.0);
        assert_eq!(r.raw(1.0), 3600.0);
        assert_eq!(r.raw(0.5), 600.0);
        assert_eq!(drum_synth(38 * 4 + 4).raw(0.5), 500.0);
        // the same pad set at pad·44 + 5
        assert_eq!(drumaxx(44 * 3 + 5).raw(0.5), drumpad(0).raw(0.5));
        assert!(drumpad(0).integer && drumpad(1).valid);
        assert!(!drumaxx(0x2c2).valid);
    }
}
