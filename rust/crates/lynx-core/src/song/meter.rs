//! The song's meter and the mixer fader rail helpers. Port of the `Meter` block of `Song.h`.

// Song.h's ticks per quarter note (the local view of the model this module needs).
pub const PPQ: i64 = 960;
pub const STEPS_PER_BEAT: i32 = 4;
pub const TICKS_PER_STEP: i64 = PPQ / STEPS_PER_BEAT as i64;

// `beats` beats of a 1/`unit` note per bar. LYNX's ticks count quarter notes at the tempo, so a
// bar lasts 4 * beats / unit quarters and a beat 4 / unit quarters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meter {
    pub beats: i32,
    pub unit: i32,
}

impl Default for Meter {
    fn default() -> Self {
        Self { beats: 4, unit: 4 }
    }
}

impl Meter {
    pub const fn new(beats_per_bar: i32, beat_unit: i32) -> Self {
        Self { beats: beats_per_bar, unit: beat_unit }
    }
    pub fn beat(&self) -> i64 {
        PPQ * 4 / if (1..=16).contains(&self.unit) { self.unit as i64 } else { 4 }
    }
    pub fn bar(&self) -> i64 {
        self.beat() * if self.beats > 0 { self.beats as i64 } else { 1 }
    }
}

// The denominators a meter may have; anything else becomes the nearest of them (0 or less: 4).
pub fn meter_unit(unit: i32) -> i32 {
    if unit <= 0 {
        4
    } else if unit < 2 {
        1
    } else if unit < 3 {
        2
    } else if unit < 6 {
        4
    } else if unit < 12 {
        8
    } else {
        16
    }
}

pub const MAX_MIXER_TRACKS: i32 = 501;
pub const UNITY_FADER: f32 = 0.8;
pub const MAX_FADER_GAIN: f32 = 1.9031;

// A press on a mixer fader's rail: the cap steps towards the mouse, one step at once and one every
// ~64 ms while the button is held.
pub const FADER_RAIL_STEP: f32 = 0.0056;
pub const FADER_RAIL_REPEAT_MS: i32 = 64;
pub const FADER_RAIL_FIRST_REPEAT_MS: i32 = FADER_RAIL_REPEAT_MS;

// How many steps a press held `held_ms` has taken: one at once, then one per period.
pub fn fader_rail_steps_for_hold(held_ms: i32) -> i32 {
    if held_ms < FADER_RAIL_FIRST_REPEAT_MS {
        1
    } else {
        2 + (held_ms - FADER_RAIL_FIRST_REPEAT_MS) / FADER_RAIL_REPEAT_MS
    }
}

pub fn fader_rail_step_towards(value: f32, target: f32) -> f32 {
    let distance = target - value;
    if distance > FADER_RAIL_STEP {
        value + FADER_RAIL_STEP
    } else if distance < -FADER_RAIL_STEP {
        value - FADER_RAIL_STEP
    } else {
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_beats_and_bars() {
        let four_four = Meter::default();
        assert_eq!(four_four.beat(), PPQ);
        assert_eq!(four_four.bar(), PPQ * 4);
        let six_eight = Meter::new(6, 8);
        assert_eq!(six_eight.beat(), PPQ / 2);
        assert_eq!(six_eight.bar(), PPQ * 3);
        assert_eq!(Meter::new(7, 16).bar(), 7 * (PPQ / 4));
        assert_eq!(Meter::new(4, 0).beat(), PPQ); // (an odd unit: 4)
        assert_eq!(Meter::new(0, 4).bar(), PPQ); // (no beats: one)
        assert_eq!(meter_unit(0), 4);
        assert_eq!(meter_unit(-3), 4);
        assert_eq!(meter_unit(1), 1);
        assert_eq!(meter_unit(3), 4);
        assert_eq!(meter_unit(6), 8);
        assert_eq!(meter_unit(12), 16);
    }

    #[test]
    fn fader_rail_steps() {
        assert_eq!(fader_rail_steps_for_hold(0), 1);
        assert_eq!(fader_rail_steps_for_hold(63), 1);
        assert_eq!(fader_rail_steps_for_hold(64), 2);
        assert_eq!(fader_rail_steps_for_hold(100), 2);
        assert_eq!(fader_rail_steps_for_hold(160), 3);
        assert_eq!(fader_rail_steps_for_hold(400), 7);
        assert_eq!(fader_rail_step_towards(0.0, 0.5), FADER_RAIL_STEP);
        assert_eq!(fader_rail_step_towards(0.5, 0.0), 0.5 - FADER_RAIL_STEP);
        assert_eq!(fader_rail_step_towards(0.0, 0.001), 0.001);
    }
}
