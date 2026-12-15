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

pub const SNAPSHOT_SIZE: usize = 364;

/// The plugins' default voice block: five articulators (the volume one has flags 4 and release tension
/// -101) and Mod X 256, everything else zero.
pub fn default_snapshot() -> [u8; SNAPSHOT_SIZE] {
    let mut s = [0u8; SNAPSHOT_SIZE];
    for k in 0..TARGET_COUNT {
        let r: [i32; 17] = [
            if k == 1 { 4 } else { 0 },
            0,
            100,
            20000,
            20000,
            30000,
            50,
            20000,
            0,
            100,
            20000,
            0,
            32950,
            0,
            0,
            0,
            if k == 1 { -101 } else { 0 },
        ];
        for (i, v) in r.iter().enumerate() {
            put_i32(&mut s, 0x44 * k + 4 * i, *v);
        }
    }
    put_i32(&mut s, 0x15c, 256);
    s
}

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_ne_bytes(d[at..at + 4].try_into().unwrap())
}

fn put_i32(d: &mut [u8], at: usize, v: i32) {
    d[at..at + 4].copy_from_slice(&v.to_ne_bytes());
}

/// The settings of a 364-byte voice block; any other length reads as the plugins' defaults.
pub fn read(block: &[u8]) -> Settings {
    let defaults = default_snapshot();
    let bytes: &[u8] = if block.len() == SNAPSHOT_SIZE { block } else { &defaults };
    let mut s = Settings::default();
    for k in 0..TARGET_COUNT {
        let mut r = [0i32; 17];
        for (i, v) in r.iter_mut().enumerate() {
            *v = i32_at(bytes, 0x44 * k + 4 * i);
        }
        s.articulators[k] = Articulator::from_record(&r);
    }
    s.mod_x = i32_at(bytes, 0x15c);
    s.mod_y = i32_at(bytes, 0x160);
    s.filter_type = i32_at(bytes, 0x168);
    s
}

/// Writes the settings into the block: an untouched field keeps its bytes (FL writes -1 for an envelope
/// that is on, and a block may hold other truthy values), and so do the bytes the settings do not cover.
pub fn write(block: &mut Vec<u8>, s: &Settings) {
    if block.len() != SNAPSHOT_SIZE {
        *block = default_snapshot().to_vec();
    }
    for k in 0..TARGET_COUNT {
        let at = 0x44 * k;
        let mut r = [0i32; 17];
        for (i, v) in r.iter_mut().enumerate() {
            *v = i32_at(block, at + 4 * i);
        }
        let a = &s.articulators[k];
        if (r[1] != 0) != a.envelope {
            r[1] = if a.envelope { -1 } else { 0 };
        }
        let rec = a.to_record();
        r[0] = rec[0];
        r[2..].copy_from_slice(&rec[2..]);
        for (i, v) in r.iter().enumerate() {
            put_i32(block, at + 4 * i, *v);
        }
    }
    put_i32(block, 0x15c, s.mod_x);
    put_i32(block, 0x160, s.mod_y);
    put_i32(block, 0x168, s.filter_type);
}

/// FL's Misc › Levels adjustment Mod X / Mod Y offsets on the voice block's raw filter values
/// (`FlVoiceSettings.h::addLevelOffsets`): -1..1 = FL's -256..256, added to the raw 0..256 value and clamped.
/// A zero offset leaves the block byte for byte. A block too short for a field leaves that field as it is.
pub fn add_level_offsets(block: &mut [u8], mod_x_offset: f32, mod_y_offset: f32) {
    const MOD_X_AT: usize = 0x15c;
    const MOD_Y_AT: usize = 0x160;
    let add = |block: &mut [u8], at: usize, offset: f32| {
        if offset == 0.0 || at + 4 > block.len() {
            return;
        }
        let mut v = i32::from_ne_bytes(block[at..at + 4].try_into().unwrap());
        v = (v + (offset * 256.0).round() as i32).clamp(0, 256);
        block[at..at + 4].copy_from_slice(&v.to_ne_bytes());
    };
    add(block, MOD_X_AT, mod_x_offset);
    add(block, MOD_Y_AT, mod_y_offset);
}

#[cfg(test)]
mod tests {
    use super::*;

    // Derived from src/core/FlVoiceSettings.h: the plugins' defaults.
    #[test]
    fn defaults_are_fls() {
        let a = Articulator::default();
        assert_eq!(a.to_record(), [0, 0, 100, 20000, 20000, 30000, 50, 20000, 0, 100, 20000, 0, 32950, 0, 0, 0, 0]);
        assert!(!a.envelope && !a.envelope_tempo() && !a.lfo_tempo() && !a.lfo_global());
        let s = Settings::default();
        assert_eq!((s.mod_x, s.mod_y, s.filter_type), (256, 0, 0));
        assert_eq!(s.articulators, [Articulator::default(); TARGET_COUNT]);
    }

    // The 17-int .flp 0xDA record: envelope off is 0, on is -1 (any nonzero reads as on).
    #[test]
    fn record_round_trips_in_flp_order() {
        let mut a = Articulator::default();
        a.flags = 0x23;
        a.envelope = true;
        a.delay = 1;
        a.attack = 2;
        a.hold = 3;
        a.decay = 4;
        a.sustain = 5;
        a.release = 6;
        a.amount = 7;
        a.lfo_delay = 8;
        a.lfo_attack = 9;
        a.lfo_amount = 10;
        a.lfo_speed = 11;
        a.lfo_shape = 12;
        a.attack_tension = 13;
        a.decay_tension = 14;
        a.release_tension = 15;
        let r = a.to_record();
        assert_eq!(r.len(), 17);
        assert_eq!(r, [0x23, -1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
        assert_eq!(Articulator::from_record(&r), a);

        let mut off = a;
        off.envelope = false;
        assert_eq!(off.to_record()[1], 0);
        let mut truthy = r;
        truthy[1] = 7; // FL keeps other truthy values in the block; the model only knows on/off
        assert!(Articulator::from_record(&truthy).envelope);
    }

    // flags: bit 0 envelope tempo, bit 1 LFO tempo, bit 5 global LFO; other bits kept.
    #[test]
    fn flags_keep_the_other_bits() {
        let mut a = Articulator { flags: 0x40, ..Default::default() };
        assert!(!a.envelope_tempo() && !a.lfo_tempo() && !a.lfo_global());
        a.set_flag(1, true);
        a.set_flag(2, true);
        a.set_flag(0x20, true);
        assert_eq!(a.flags, 0x63);
        assert!(a.envelope_tempo() && a.lfo_tempo() && a.lfo_global());
        a.set_flag(2, false);
        assert_eq!(a.flags, 0x61);
        assert!(a.envelope_tempo() && !a.lfo_tempo() && a.lfo_global());
    }

    // Derived from src/core/FlVoiceSettings.h addLevelOffsets: the raw Mod X / Mod Y add the offset x 256,
    // clamped to 0..256; 0 leaves the block byte for byte.
    fn block(mod_x: i32, mod_y: i32) -> Vec<u8> {
        let mut b = vec![0x5au8; 364];
        b[0x15c..0x160].copy_from_slice(&mod_x.to_ne_bytes());
        b[0x160..0x164].copy_from_slice(&mod_y.to_ne_bytes());
        b
    }
    fn at(b: &[u8], i: usize) -> i32 {
        i32::from_ne_bytes(b[i..i + 4].try_into().unwrap())
    }

    #[test]
    fn level_offsets_add_clamp_and_keep_the_rest() {
        let original = block(100, 200);
        let mut b = original.clone();
        add_level_offsets(&mut b, 0.0, 0.0);
        assert_eq!(b, original); // no offset: the block as it is, byte for byte

        add_level_offsets(&mut b, 0.5, -0.5);
        assert_eq!((at(&b, 0x15c), at(&b, 0x160)), (228, 72));
        assert_eq!(&b[..0x15c], &original[..0x15c]);
        assert_eq!(&b[0x164..], &original[0x164..]);

        let mut b = block(250, 10);
        add_level_offsets(&mut b, 0.5, -1.0);
        assert_eq!((at(&b, 0x15c), at(&b, 0x160)), (256, 0)); // clamped to FL's 0..256

        let mut b = block(100, 0);
        add_level_offsets(&mut b, 0.001953125, 0.0); // 0.5: lround rounds half away from zero
        assert_eq!(at(&b, 0x15c), 101);

        let mut short = vec![0u8; 0x162]; // Mod X complete, Mod Y cut
        short[0x15c..0x160].copy_from_slice(&100i32.to_ne_bytes());
        add_level_offsets(&mut short, 0.5, 1.0);
        assert_eq!(at(&short, 0x15c), 228);
        assert_eq!(&short[0x160..], &[0u8; 2]);
    }

    // Derived from tests/Slicer190fTests.inc (slicer190f_voice_settings_round_trip): the defaults.
    #[test]
    fn voice_block_defaults_are_fls() {
        let d = read(&[]);
        assert!(!d.articulators[VOLUME].envelope && d.articulators[VOLUME].flags == 4);
        assert_eq!(d.articulators[VOLUME].release_tension, -101);
        assert_eq!((d.mod_x, d.mod_y, d.filter_type), (256, 0, 0));
        assert_eq!(d.articulators[PITCH].lfo_speed, 32950);
        assert_eq!(d.articulators[PAN].sustain, 50);
        assert_eq!(read(&[1, 2, 3]), d); // any other length reads as the defaults
    }

    // Derived from tests/Slicer190fTests.inc: read then write is the block again, and FL's truthy
    // envelope value survives while the switch is on.
    #[test]
    fn voice_block_round_trips_and_keeps_untouched_bytes() {
        let mut b = default_snapshot().to_vec();
        put_i32(&mut b, 0x44 + 4, 7); // the volume envelope: on, as a value other than -1
        put_i32(&mut b, 0x44 + 4 * 3, 12345); // its attack
        put_i32(&mut b, 0x44, 0x2A); // its flags
        put_i32(&mut b, 0x15c, 111);
        put_i32(&mut b, 0x160, 222);
        put_i32(&mut b, 0x168, 5);
        b[0x154] = 0xAB; // bytes the settings do not cover
        b[0x166] = 0xCD;

        let s = read(&b);
        assert!(s.articulators[VOLUME].envelope && s.articulators[VOLUME].attack == 12345);
        assert_eq!((s.mod_x, s.mod_y, s.filter_type), (111, 222, 5));

        let mut out = b.clone();
        write(&mut out, &s);
        assert_eq!(out, b); // the truthy envelope stays, every byte is kept

        let mut off = s;
        off.articulators[VOLUME].envelope = false;
        write(&mut out, &off);
        assert_eq!(i32_at(&out, 0x44 + 4), 0); // the switch changed: FL's 0

        let mut short = vec![0u8; 10]; // a bad block starts from the defaults
        write(&mut short, &s);
        assert_eq!(short.len(), SNAPSHOT_SIZE);
        assert_eq!(read(&short), s);
    }
}
