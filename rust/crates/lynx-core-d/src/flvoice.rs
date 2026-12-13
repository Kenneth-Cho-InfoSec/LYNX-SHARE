//! The part of FL's voice settings that the control-menu helpers use: one articulator (FL's 17-int
//! record) and the sampler's FL voice block. Port of the relevant part of `src/core/FlVoiceSettings.h`.

pub const PAN: usize = 0;
pub const VOLUME: usize = 1;
pub const CUTOFF: usize = 2; // FL's "Mod X"
pub const RESONANCE: usize = 3; // FL's "Mod Y"
pub const PITCH: usize = 4;
pub const TARGET_COUNT: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Articulator {
    pub flags: i32, // bit 0: envelope times follow the tempo; bit 1: the LFO's; bit 5: global LFO
    pub envelope: bool,
    pub delay: i32,
    pub attack: i32,
    pub hold: i32,
    pub decay: i32,
    pub sustain: i32,
    pub release: i32,
    pub amount: i32,
    pub lfo_delay: i32,
    pub lfo_attack: i32,
    pub lfo_amount: i32,
    pub lfo_speed: i32,
    pub lfo_shape: i32,
    pub attack_tension: i32,
    pub decay_tension: i32,
    pub release_tension: i32,
}

impl Default for Articulator {
    fn default() -> Self {
        Self {
            flags: 0,
            envelope: false,
            delay: 100,
            attack: 20000,
            hold: 20000,
            decay: 30000,
            sustain: 50,
            release: 20000,
            amount: 0,
            lfo_delay: 100,
            lfo_attack: 20000,
            lfo_amount: 0,
            lfo_speed: 32950,
            lfo_shape: 0,
            attack_tension: 0,
            decay_tension: 0,
            release_tension: 0,
        }
    }
}

impl Articulator {
    pub fn envelope_tempo(&self) -> bool {
        (self.flags & 1) != 0
    }
    pub fn lfo_tempo(&self) -> bool {
        (self.flags & 2) != 0
    }
    pub fn lfo_global(&self) -> bool {
        (self.flags & 0x20) != 0
    }
    pub fn set_flag(&mut self, bit: i32, on: bool) {
        self.flags = if on { self.flags | bit } else { self.flags & !bit };
    }

    // The 17-int record, in the .flp 0xDA order.
    pub fn to_record(&self) -> [i32; 17] {
        [
            self.flags,
            if self.envelope { -1 } else { 0 },
            self.delay,
            self.attack,
            self.hold,
            self.decay,
            self.sustain,
            self.release,
            self.amount,
            self.lfo_delay,
            self.lfo_attack,
            self.lfo_amount,
            self.lfo_speed,
            self.lfo_shape,
            self.attack_tension,
            self.decay_tension,
            self.release_tension,
        ]
    }

    pub fn from_record(r: &[i32; 17]) -> Self {
        Self {
            flags: r[0],
            envelope: r[1] != 0,
            delay: r[2],
            attack: r[3],
            hold: r[4],
            decay: r[5],
            sustain: r[6],
            release: r[7],
            amount: r[8],
            lfo_delay: r[9],
            lfo_attack: r[10],
            lfo_amount: r[11],
            lfo_speed: r[12],
            lfo_shape: r[13],
            attack_tension: r[14],
            decay_tension: r[15],
            release_tension: r[16],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub articulators: [Articulator; TARGET_COUNT],
    pub mod_x: i32,
    pub mod_y: i32,
    pub filter_type: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            articulators: [Articulator::default(); TARGET_COUNT],
            mod_x: 256,
            mod_y: 0,
            filter_type: 0,
        }
    }
}
