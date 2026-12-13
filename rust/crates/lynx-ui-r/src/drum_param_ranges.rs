//! Port of `src/core/DrumParamRanges.h`: the raw range of every automatable parameter of FL's drum and
//! physical-model generators, by the engine's own parameter index. The editor's control tables stay in core.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub valid: bool,
    pub low: f32,
    pub high: f32,
    pub integer: bool,
}

pub const NONE: Range = Range { valid: false, low: 0.0, high: 1.0, integer: false };
pub const UNIT: Range = Range { valid: true, low: 0.0, high: 1.0, integer: false };
pub const FLAG: Range = Range { valid: true, low: 0.0, high: 1.0, integer: true };

pub const fn ints(low: f32, high: f32) -> Range {
    Range { valid: true, low, high, integer: true }
}

impl Range {
    /// Automation value 0…1 → raw value (linear, rounded for whole-number controls).
    pub fn raw(&self, value01: f32) -> f32 {
        let v = value01.clamp(0.0, 1.0);
        let r = self.low + v * (self.high - self.low);
        if self.integer { r.round() } else { r }
    }
}

pub fn fruit_kick(i: i32) -> Range {
    const R: [Range; 6] = [ints(-2400.0, 3600.0), ints(-1200.0, 1200.0), ints(0.0, 256.0), ints(0.0, 256.0), ints(0.0, 64.0), ints(0.0, 128.0)];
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
        25..=31 => ints(-50.0, 50.0),
        _ => ints(0.0, 127.0), // 5…9, 11…14, 17, 19…21, 33
    }
}

pub fn sakura(i: i32) -> Range {
    if i == 7 || i == 12 || i == 21 || i == 23 || (55..=63).contains(&i) || i == 70 || i == 74 {
        return FLAG;
    }
    if (79..79 + 32).contains(&i) {
        return match (i - 79) % 4 {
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
    fn ranges_by_engine() {
        assert_eq!(fruit_kick(0), ints(-2400.0, 3600.0));
        assert_eq!(fruit_kick(6), NONE);
        assert_eq!(plucked(4), ints(0.0, 1.0));
        assert_eq!(plucked(-1), NONE);
        assert_eq!(drumpad(0), FLAG);
        assert_eq!(drumpad(30), ints(0.0, 28.0));
        assert_eq!(drumpad(37), UNIT);
        assert_eq!(drumpad(38), NONE);
        assert_eq!(drumaxx(0), UNIT);
        assert_eq!(drumaxx(2), FLAG);
        assert_eq!(drumaxx(5), FLAG); // drumpad(0)
        assert_eq!(drumaxx(43), NONE);
        assert_eq!(drumaxx(0x2c1), UNIT);
        assert_eq!(drumaxx(0x2c3), FLAG);
        assert_eq!(bass_drum(22), UNIT);
        assert_eq!(bass_drum(23), NONE);
        assert_eq!(drum_synth(0), ints(0.0, 128.0));
        assert_eq!(drum_synth(1), ints(-64.0, 64.0));
        assert_eq!(drum_synth(24), ints(0.0, 5.0));
        assert_eq!(drum_synth(34), NONE);
        assert_eq!(drum_synth(25), ints(-50.0, 50.0));
        assert_eq!(drum_synth(5), ints(0.0, 127.0));
        assert_eq!(drum_synth(120 * 38), NONE);
        assert_eq!(sakura(7), FLAG);
        assert_eq!(sakura(79), ints(0.0, 8.0));
        assert_eq!(sakura(80), UNIT);
        assert_eq!(sakura(81), FLAG);
        assert_eq!(sakura(82), ints(0.0, 14.0));
        assert_eq!(sakura(111), ints(0.0, 6.0));
        assert_eq!(sakura(77), UNIT);
        assert_eq!(sakura(78), NONE);
        assert_eq!(sakura(114), NONE);
    }

    #[test]
    fn automation_maps_to_the_raw_range() {
        assert_eq!(ints(0.0, 128.0).raw(0.5), 64.0);
        assert_eq!(UNIT.raw(0.5), 0.5);
        assert_eq!(FLAG.raw(0.5), 1.0);
        assert_eq!(ints(-50.0, 50.0).raw(0.0), -50.0);
        assert_eq!(ints(-50.0, 50.0).raw(1.0), 50.0);
        assert_eq!(ints(-50.0, 50.0).raw(2.0), 50.0); // clamped
        assert_eq!(NONE.raw(0.5), 0.5);
    }
}
