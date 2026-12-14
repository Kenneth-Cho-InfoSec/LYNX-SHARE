//! Port of `src/core/ActivityLight.h`: the Channel rack's activity light (round 190ih).
//!
//! A typing-keyboard note lights the channel's selector brightly at note-on, it dims while the
//! note is held and goes dark after the release. The light follows every note the channel plays
//! (song, pattern, typing keyboard, MIDI, Piano roll preview), not only the steps. One step per
//! UI frame (the rack's 30 Hz timer); `strikes` is the engine's per-channel counter of blocks
//! that struck a note: a change is a new note-on, even one shorter than a frame. With
//! Animations off the light is steady: on while a note sounds (or for the one frame of a short
//! note), off otherwise.

pub const PEAK: f32 = 1.0; // at note-on
pub const HELD: f32 = 0.4; // a held note dims to this
pub const HOLD_DECAY: f32 = 0.78; // per frame, towards `HELD` (≈ 0.13 s to settle at 30 Hz)
pub const RELEASE_DECAY: f32 = 0.55; // per frame after the release (dark in ≈ 0.15 s)
pub const OFF: f32 = 0.04; // below this the light is out

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    pub level: f32,
    pub seen: u32,
    /// The first look only learns the counter (opening the rack lights nothing).
    pub primed: bool,
}

/// Advances one frame; returns the new level (0 … 1).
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
        light.level = if light.level * RELEASE_DECAY < OFF {
            0.0
        } else {
            light.level * RELEASE_DECAY
        };
    }
    light.level
}

/// The drawn shade (a repaint only when it changes).
pub fn shade(level: f32) -> i32 {
    (level * 24.0f32 + 0.5f32) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Details190ihTests.inc: details190ih_rack_activity_light_lights_dims_and_fades
    #[test]
    fn details190ih_rack_activity_light_lights_dims_and_fades() {
        let mut a = Light::default();
        assert_eq!(step(&mut a, 5, false, true), 0.0); // first look learns the counter
        assert_eq!(step(&mut a, 6, true, true), PEAK); // note-on
        let mut last = PEAK;
        for _ in 0..30 {
            // held: dims towards `HELD`, never below
            let v = step(&mut a, 6, true, true);
            assert!(v <= last && v >= HELD);
            last = v;
        }
        assert!((last - HELD).abs() < 0.01f32);
        let mut frames = 0;
        while step(&mut a, 6, false, true) > 0.0 && frames < 60 {
            // released: fades out
            frames += 1;
        }
        assert!(frames > 0 && frames < 10);
        assert_eq!(step(&mut a, 7, false, true), PEAK); // a note shorter than a frame
        assert!(step(&mut a, 7, false, true) < PEAK);
        // Animations off: steady
        let mut b = Light::default();
        step(&mut b, 0, false, false);
        assert_eq!(step(&mut b, 1, true, false), PEAK);
        assert_eq!(step(&mut b, 1, true, false), PEAK);
        assert_eq!(step(&mut b, 1, false, false), 0.0);
        assert_eq!(step(&mut b, 2, false, false), PEAK); // the one frame of a short note
        assert_eq!(step(&mut b, 2, false, false), 0.0);
        assert_eq!(shade(0.0), 0);
        assert_eq!(shade(PEAK), 24);
    }
}
