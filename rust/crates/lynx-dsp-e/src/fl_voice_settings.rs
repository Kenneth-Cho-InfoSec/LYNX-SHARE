//! Port of `src/core/FlVoiceSettings.h`: the settings of FL's plugin voice processor block.
//!
//! Edits the 364-byte block a generator carries (five articulators: pan, volume, Mod X/cutoff,
//! Mod Y/resonance, pitch; each an envelope and an LFO) and the channel filter. Fields keep FL's
//! own units, so a block read and written back is the same bytes.

use crate::fl_voice_processor;

pub const SNAPSHOT_SIZE: usize = 364;
pub const TARGET_COUNT: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Target {
    Pan = 0,
    Volume = 1,
    /// FL's "Mod X"
    Cutoff = 2,
    /// FL's "Mod Y"
    Resonance = 3,
    Pitch = 4,
}

/// One articulator: FL's 17-int record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Articulator {
    /// bit 0: envelope times follow the tempo; bit 1: the LFO's; bit 5: global LFO; others kept
    pub flags: i32,
    /// the envelope is on
    pub envelope: bool,
    /// times: FL's knob values, 100 (none) .. 65536
    pub delay: i32,
    pub attack: i32,
    pub hold: i32,
    pub decay: i32,
    pub sustain: i32, // 0..128
    pub release: i32,
    /// -128..128 (pitch: cents)
    pub amount: i32,
    pub lfo_delay: i32,
    pub lfo_attack: i32,
    /// -128..128 (pitch: cents)
    pub lfo_amount: i32,
    pub lfo_speed: i32,
    /// 0 sine, 1 triangle, 2 pulse
    pub lfo_shape: i32,
    /// -128..128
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub articulators: [Articulator; TARGET_COUNT],
    /// the filter's cutoff and resonance, 0..256
    pub mod_x: i32,
    pub mod_y: i32,
    /// 0 fast LP, 1 LP, 2 BP, 3 HP, 4 BS, 5 LP x2, 6 SVF LP, 7 SVF LP x2
    pub filter_type: i32,
}

impl Default for Settings {
    fn default() -> Self {
        // Match C++ read(defaultSnapshot()): defaults come from the block, not the Rust struct defaults.
        read(&fl_voice_processor::default_snapshot())
    }
}

fn read_i32(bytes: &[u8], at: usize) -> i32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&bytes[at..at + 4]);
    i32::from_le_bytes(b)
}

fn write_i32(bytes: &mut [u8], at: usize, v: i32) {
    bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// The settings of a block (one that is not 364 bytes long reads as the plugins' defaults).
pub fn read(block: &[u8]) -> Settings {
    let mut bytes = fl_voice_processor::default_snapshot();
    if block.len() == bytes.len() {
        bytes.copy_from_slice(block);
    }

    let mut s = Settings {
        articulators: [Articulator::default(); TARGET_COUNT],
        mod_x: 0,
        mod_y: 0,
        filter_type: 0,
    };
    for k in 0..TARGET_COUNT {
        let base = 0x44 * k;
        let mut r = [0i32; 17];
        for (i, slot) in r.iter_mut().enumerate() {
            *slot = read_i32(&bytes, base + i * 4);
        }
        let a = &mut s.articulators[k];
        a.flags = r[0];
        a.envelope = r[1] != 0;
        a.delay = r[2];
        a.attack = r[3];
        a.hold = r[4];
        a.decay = r[5];
        a.sustain = r[6];
        a.release = r[7];
        a.amount = r[8];
        a.lfo_delay = r[9];
        a.lfo_attack = r[10];
        a.lfo_amount = r[11];
        a.lfo_speed = r[12];
        a.lfo_shape = r[13];
        a.attack_tension = r[14];
        a.decay_tension = r[15];
        a.release_tension = r[16];
    }
    s.mod_x = read_i32(&bytes, 0x15c);
    s.mod_y = read_i32(&bytes, 0x160);
    s.filter_type = read_i32(&bytes, 0x168);
    s
}

/// Writes the settings into the block: an untouched field keeps its bytes (FL writes -1 for an
/// envelope that is on, and a block may hold other truthy values), and so do the bytes the
/// settings do not cover.
pub fn write(block: &mut Vec<u8>, s: &Settings) {
    if block.len() != SNAPSHOT_SIZE {
        let defaults = fl_voice_processor::default_snapshot();
        block.clear();
        block.extend_from_slice(&defaults);
    }
    for k in 0..TARGET_COUNT {
        let base = 0x44 * k;
        let a = &s.articulators[k];
        let mut r = [0i32; 17];
        for (i, slot) in r.iter_mut().enumerate() {
            *slot = read_i32(block, base + i * 4);
        }
        let was_on = r[1] != 0;
        if was_on != a.envelope {
            r[1] = if a.envelope { -1 } else { 0 };
        }
        r[0] = a.flags;
        r[2] = a.delay;
        r[3] = a.attack;
        r[4] = a.hold;
        r[5] = a.decay;
        r[6] = a.sustain;
        r[7] = a.release;
        r[8] = a.amount;
        r[9] = a.lfo_delay;
        r[10] = a.lfo_attack;
        r[11] = a.lfo_amount;
        r[12] = a.lfo_speed;
        r[13] = a.lfo_shape;
        r[14] = a.attack_tension;
        r[15] = a.decay_tension;
        r[16] = a.release_tension;
        for (i, v) in r.iter().enumerate() {
            write_i32(block, base + i * 4, *v);
        }
    }
    write_i32(block, 0x15c, s.mod_x);
    write_i32(block, 0x160, s.mod_y);
    write_i32(block, 0x168, s.filter_type);
}

/// FL's Misc > Levels adjustment Mod X / Mod Y offsets (-1..1 = FL's -256..256) on a 364-byte
/// block's Mod X / Mod Y (0..256): the two raw values add up. No offset: the block as it is.
pub fn add_level_offsets(block: &mut [u8], mod_x_offset: f32, mod_y_offset: f32) {
    fn add(block: &mut [u8], at: usize, offset: f32) {
        if offset == 0.0 {
            return;
        }
        let v = read_i32(block, at);
        let delta = (offset * 256.0).round() as i32;
        let v = (v + delta).clamp(0, 256);
        write_i32(block, at, v);
    }
    if block.len() < SNAPSHOT_SIZE {
        return;
    }
    add(block, 0x15c, mod_x_offset);
    add(block, 0x160, mod_y_offset);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_block_round_trips_byte_identical() {
        let def = fl_voice_processor::default_snapshot();
        let s = read(&def);
        let mut out = def.to_vec();
        write(&mut out, &s);
        assert_eq!(&out[..], &def[..]);
    }

    #[test]
    fn short_block_reads_as_defaults() {
        let from_empty = read(&[]);
        let from_def = read(&fl_voice_processor::default_snapshot());
        assert_eq!(from_empty, from_def);
    }

    #[test]
    fn write_resets_wrong_sized_block_to_defaults_then_applies() {
        let mut s = read(&fl_voice_processor::default_snapshot());
        s.mod_x = 123;
        s.articulators[Target::Pitch as usize].amount = 42;
        let mut block = vec![0u8; 10];
        write(&mut block, &s);
        assert_eq!(block.len(), SNAPSHOT_SIZE);
        let back = read(&block);
        assert_eq!(back.mod_x, 123);
        assert_eq!(back.articulators[Target::Pitch as usize].amount, 42);
        // other fields match defaults
        let def = read(&fl_voice_processor::default_snapshot());
        assert_eq!(back.mod_y, def.mod_y);
        assert_eq!(back.articulators[0], {
            let mut a = def.articulators[0];
            // unchanged
            a
        });
    }

    #[test]
    fn write_preserves_truthy_envelope_value() {
        // Build a block where envelope-on is stored as 42 (truthy, not -1).
        let mut block = fl_voice_processor::default_snapshot().to_vec();
        // articulator 0, field 1 (envelope) is at offset 4
        write_i32(&mut block, 4, 42);
        let mut s = read(&block);
        assert!(s.articulators[0].envelope);
        // keep envelope on -> should preserve the original 42
        s.articulators[0].amount = 7;
        write(&mut block, &s);
        assert_eq!(read_i32(&block, 4), 42);
        // turn envelope off -> becomes 0
        s.articulators[0].envelope = false;
        write(&mut block, &s);
        assert_eq!(read_i32(&block, 4), 0);
        // turn on again -> becomes -1 (C++ convention)
        s.articulators[0].envelope = true;
        write(&mut block, &s);
        assert_eq!(read_i32(&block, 4), -1);
    }

    #[test]
    fn write_preserves_unknown_bytes_outside_settings() {
        let mut block = fl_voice_processor::default_snapshot().to_vec();
        // last 4 bytes are beyond the named fields (0x168 is filterType, last named field at 0x168..0x16c)
        let tail = block.len() - 4;
        block[tail] = 0xDE;
        block[tail + 1] = 0xAD;
        block[tail + 2] = 0xBE;
        block[tail + 3] = 0xEF;
        let s = read(&block);
        write(&mut block, &s);
        assert_eq!(&block[tail..], &[0xDE, 0xAD, 0xBE, 0xEF]);
    }

    #[test]
    fn flag_helpers_match_bits() {
        let mut a = Articulator::default();
        assert!(!a.envelope_tempo());
        assert!(!a.lfo_tempo());
        assert!(!a.lfo_global());
        a.set_flag(1, true);
        assert!(a.envelope_tempo());
        a.set_flag(2, true);
        assert!(a.lfo_tempo());
        a.set_flag(0x20, true);
        assert!(a.lfo_global());
        a.set_flag(2, false);
        assert!(!a.lfo_tempo());
        assert!(a.envelope_tempo());
        assert!(a.lfo_global());
    }

    #[test]
    fn add_level_offsets_clamps_and_rounds() {
        let mut block = fl_voice_processor::default_snapshot().to_vec();
        // set known base
        write_i32(&mut block, 0x15c, 100);
        write_i32(&mut block, 0x160, 200);
        add_level_offsets(&mut block, 0.5, -0.25); // +128, -64
        assert_eq!(read_i32(&block, 0x15c), 228);
        assert_eq!(read_i32(&block, 0x160), 136);

        // clamp high/low
        add_level_offsets(&mut block, 1.0, -2.0);
        assert_eq!(read_i32(&block, 0x15c), 256);
        assert_eq!(read_i32(&block, 0x160), 0);

        // zero offset is a no-op (preserves exact bytes)
        let before = block.clone();
        add_level_offsets(&mut block, 0.0, 0.0);
        assert_eq!(block, before);
    }

    #[test]
    fn add_level_offsets_ignores_short_block() {
        let mut block = vec![0u8; 10];
        add_level_offsets(&mut block, 1.0, 1.0); // should not panic
        assert_eq!(block, vec![0u8; 10]);
    }

    #[test]
    fn all_articulator_fields_round_trip() {
        let mut s = read(&fl_voice_processor::default_snapshot());
        s.mod_x = 11;
        s.mod_y = 22;
        s.filter_type = 6;
        for (i, a) in s.articulators.iter_mut().enumerate() {
            a.flags = (i as i32) * 3 + 1;
            a.envelope = i % 2 == 0;
            a.delay = 101 + i as i32;
            a.attack = 1000 + i as i32;
            a.hold = 2000 + i as i32;
            a.decay = 3000 + i as i32;
            a.sustain = 10 + i as i32;
            a.release = 4000 + i as i32;
            a.amount = -64 + i as i32 * 10;
            a.lfo_delay = 500 + i as i32;
            a.lfo_attack = 600 + i as i32;
            a.lfo_amount = 30 - i as i32 * 10;
            a.lfo_speed = 7000 + i as i32;
            a.lfo_shape = (i % 3) as i32;
            a.attack_tension = -10 + i as i32;
            a.decay_tension = -20 + i as i32;
            a.release_tension = -30 + i as i32;
        }
        let mut block = fl_voice_processor::default_snapshot().to_vec();
        write(&mut block, &s);
        let back = read(&block);
        assert_eq!(back, s);
    }
}
