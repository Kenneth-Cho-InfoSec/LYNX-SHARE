//! The Song model's note. Port of the `Note` struct of `Song.h`.

use crate::notecurves::NoteCurvesRef;

use super::meter::TICKS_PER_STEP;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub start: i64,
    pub length: i64,
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    pub pan: f32,
    pub fine_pitch: f32,
    pub muted: bool,
    pub slide: bool,
    pub porta: bool,
    pub held: bool,
    pub release: f32,
    pub mod_x: f32,
    pub mod_y: f32,
    pub colour: i32,
    pub group: i32,
    pub repeat: i32,
    pub chance: f32,
    pub velocity_range: f32,
    pub chance_group: i32,
    pub chance_one: bool,
    pub curves: NoteCurvesRef,
    pub ratchets: i32,
    pub ratchet_velocity: f32,
    pub condition: u8,
    pub cycle: u8,
    pub cycle_mask: u16,
}

impl Default for Note {
    fn default() -> Self {
        Self {
            start: 0,
            length: TICKS_PER_STEP,
            channel: 0,
            key: 60,
            velocity: 0.78,
            pan: 0.0,
            fine_pitch: 0.0,
            muted: false,
            slide: false,
            porta: false,
            held: false,
            release: 0.5,
            mod_x: 0.5,
            mod_y: 0.5,
            colour: 0,
            group: 0,
            repeat: 0,
            chance: 1.0,
            velocity_range: 0.0,
            chance_group: 0,
            chance_one: false,
            curves: NoteCurvesRef::new(),
            ratchets: 0,
            ratchet_velocity: 0.0,
            condition: 0,
            cycle: 0,
            cycle_mask: 0,
        }
    }
}

impl Note {
    pub fn has_chance(&self) -> bool {
        self.chance < 1.0 || self.velocity_range != 0.0 || self.chance_group != 0
    }
    pub fn held_step(&self) -> bool {
        self.held && self.length == TICKS_PER_STEP && !self.slide
    }
    pub fn has_ratchets(&self) -> bool {
        self.ratchets > 1
    }
    pub fn has_condition(&self) -> bool {
        self.condition != 0 || self.cycle > 1
    }
}

pub const NOTE_COLOUR_COUNT: i32 = 16;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_defaults_and_flags() {
        let n = Note::default();
        assert_eq!(n.length, TICKS_PER_STEP);
        assert_eq!((n.key, n.velocity), (60, 0.78));
        assert!(!n.has_chance() && !n.has_ratchets() && !n.has_condition());
        assert!(!n.held_step());
        assert!(Note { chance: 0.5, ..Default::default() }.has_chance());
        assert!(Note { velocity_range: 0.1, ..Default::default() }.has_chance());
        assert!(Note { chance_group: 1, ..Default::default() }.has_chance());
        assert!(Note { held: true, ..Default::default() }.held_step());
        assert!(!Note { held: true, slide: true, ..Default::default() }.held_step());
        assert!(!Note { held: true, length: 1, ..Default::default() }.held_step());
        assert!(Note { ratchets: 2, ..Default::default() }.has_ratchets());
        assert!(Note { condition: 1, ..Default::default() }.has_condition());
        assert!(Note { cycle: 2, ..Default::default() }.has_condition());
    }
}
