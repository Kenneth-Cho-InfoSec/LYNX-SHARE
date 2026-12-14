//! Port of `src/core/ActivityLight.h`.
//!
//! Channel rack activity light (round 190ih, PLAN R4: DC-8, DE-6). A typing-keyboard note lights the
//! channel's selector brightly at note-on, dims while held, and goes dark after release. The light
//! follows every note the channel plays (song, pattern, typing keyboard, MIDI, Piano roll preview),
//! not only steps.
//!
//! One step per UI frame (the rack's 30 Hz timer). `strikes` is the engine's per-channel counter of
//! blocks that struck a note: a change is a new note-on, even one shorter than a frame. With
//! animations off the light is steady: on while a note sounds (or for the one frame of a short
//! note), off otherwise.

pub const PEAK: f32 = 1.0;
/// A held note dims to this.
pub const HELD: f32 = 0.4;
/// Per frame, towards `HELD` (about 0.13 s to settle at 30 Hz).
pub const HOLD_DECAY: f32 = 0.78;
/// Per frame after the release (dark in about 0.15 s).
pub const RELEASE_DECAY: f32 = 0.55;
/// Below this the light is out.
pub const OFF: f32 = 0.04;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    pub level: f32,
    pub seen: u32,
    /// The first look only learns the counter (opening the rack lights nothing).
    pub primed: bool,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            level: 0.0,
            seen: 0,
            primed: false,
        }
    }
}

impl Light {
    pub const fn new() -> Self {
        Self {
            level: 0.0,
            seen: 0,
            primed: false,
        }
    }
}

/// Advances one frame; returns the new level (0 ..= 1).
pub fn step(light: &mut Light, strikes: u32, sounding: bool, fade: bool) -> f32 {
    let struck = light.primed && strikes != light.seen;
    light.seen = strikes;
    light.primed = true;
    if !fade {
        light.level = if struck || sounding { PEAK } else { 0.0 };
    } else if struck {
        light.level = PEAK;
    } else if sounding {
        light.level = if light.level > HELD {
            HELD + (light.level - HELD) * HOLD_DECAY
        } else {
            light.level
        };
    } else {
        let next = light.level * RELEASE_DECAY;
        light.level = if next < OFF { 0.0 } else { next };
    }
    light.level
}

/// The drawn shade (a repaint only when it changes).
pub fn shade(level: f32) -> i32 {
    (level * 24.0 + 0.5) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    // C++: tests/Details190ihTests.inc
    // details190ih_rack_activity_light_lights_dims_and_fades
    #[test]
    fn details190ih_rack_activity_light_lights_dims_and_fades() {
        let mut a = Light::new();
        // the first look learns the counter: opening the rack lights nothing
        assert_eq!(step(&mut a, 5, false, true), 0.0);
        // note-on
        assert_eq!(step(&mut a, 6, true, true), PEAK);
        let mut last = PEAK;
        // held: dims towards `held`, never below
        for _ in 0..30 {
            let v = step(&mut a, 6, true, true);
            assert!(v <= last && v >= HELD);
            last = v;
        }
        assert!((last - HELD).abs() < 0.01);
        // released: fades out
        let mut frames = 0;
        while step(&mut a, 6, false, true) > 0.0 && frames < 60 {
            frames += 1;
        }
        assert!(frames > 0 && frames < 10);
        // a note shorter than a frame: the counter moved
        assert_eq!(step(&mut a, 7, false, true), PEAK);
        assert!(step(&mut a, 7, false, true) < PEAK);

        // Animations off: steady
        let mut b = Light::new();
        step(&mut b, 0, false, false);
        assert_eq!(step(&mut b, 1, true, false), PEAK);
        assert_eq!(step(&mut b, 1, true, false), PEAK);
        assert_eq!(step(&mut b, 1, false, false), 0.0);
        // the one frame of a short note
        assert_eq!(step(&mut b, 2, false, false), PEAK);
        assert_eq!(step(&mut b, 2, false, false), 0.0);
        assert_eq!(shade(0.0), 0);
        assert_eq!(shade(PEAK), 24);
    }

    #[test]
    fn shade_rounds_like_cpp() {
        assert_eq!(shade(0.5), 12);
        assert_eq!(shade(0.04), 1);
        assert_eq!(shade(0.039), 1); // 0.936 + 0.5 -> 1
    }

    #[test]
    fn held_does_not_grow_when_already_below_held() {
        let mut l = Light {
            level: 0.2,
            seen: 1,
            primed: true,
        };
        // sounding, no strike, fade on: level <= HELD stays as-is
        let v = step(&mut l, 1, true, true);
        assert_eq!(v, 0.2);
    }
}
