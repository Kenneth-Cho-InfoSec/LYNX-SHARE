//! The Channel rack's activity light (round 190ih, PLAN R4: DC-8, DE-6): bright at note-on, dimmer while held,
//! dark after the release. One step per UI frame. Port of `core/ActivityLight.h`.

pub const PEAK: f32 = 1.0;
pub const HELD: f32 = 0.4;
pub const HOLD_DECAY: f32 = 0.78;
pub const RELEASE_DECAY: f32 = 0.55;
pub const OFF: f32 = 0.04;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    pub level: f32,
    pub seen: u32,
    pub primed: bool,
}

impl Light {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Advances one frame; returns the new level (0..1).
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
        light.level = if light.level * RELEASE_DECAY < OFF { 0.0 } else { light.level * RELEASE_DECAY };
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

    // details190ih_rack_activity_light_lights_dims_and_fades
    #[test]
    fn lights_dims_and_fades() {
        let mut a = Light::new();
        assert_eq!(step(&mut a, 5, false, true), 0.0); // the first look learns the counter
        assert_eq!(step(&mut a, 6, true, true), PEAK); // note-on
        let mut last = PEAK;
        for _ in 0..30 {
            let v = step(&mut a, 6, true, true);
            assert!(v <= last && v >= HELD);
            last = v;
        }
        assert!((last - HELD).abs() < 0.01);
        let mut frames = 0;
        while step(&mut a, 6, false, true) > 0.0 && frames < 60 {
            frames += 1;
        }
        assert!(frames > 0 && frames < 10);
        assert_eq!(step(&mut a, 7, false, true), PEAK); // a note shorter than a frame
        assert!(step(&mut a, 7, false, true) < PEAK);
        // Animations off: steady
        let mut b = Light::new();
        step(&mut b, 0, false, false);
        assert_eq!(step(&mut b, 1, true, false), PEAK);
        assert_eq!(step(&mut b, 1, true, false), PEAK);
        assert_eq!(step(&mut b, 1, false, false), 0.0);
        assert_eq!(step(&mut b, 2, false, false), PEAK);
        assert_eq!(step(&mut b, 2, false, false), 0.0);
        assert_eq!(shade(0.0), 0);
        assert_eq!(shade(PEAK), 24);
    }
}
