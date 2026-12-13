//! MIDI messages as automatable "parameters" of a hosted plugin.
//! Port of `src/core/MidiControls.cpp`.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use crate::midiout;

pub const CC_BASE: i32 = 0x1000; // + CC number 0…127
pub const PRESSURE_BASE: i32 = 0x1080; // + MIDI channel 0…15
pub const PITCH_BEND_BASE: i32 = 0x1090; // + MIDI channel 0…15 (LYNX)
pub const END: i32 = 0x10A0;
pub const COUNT: usize = (END - CC_BASE) as usize;

pub fn is_midi_param(param: i32) -> bool {
    param >= CC_BASE && param < END
}
pub fn is_cc(param: i32) -> bool {
    param >= CC_BASE && param < PRESSURE_BASE
}
pub fn is_pressure(param: i32) -> bool {
    param >= PRESSURE_BASE && param < PITCH_BEND_BASE
}
pub fn is_pitch_bend(param: i32) -> bool {
    param >= PITCH_BEND_BASE && param < END
}

// The value a controller rests at before anything moved it (0..1): the GM reset values.
pub fn default_value(param: i32) -> f32 {
    if is_pitch_bend(param) {
        return 0.5;
    }
    if is_cc(param) {
        match param - CC_BASE {
            7 => return 100.0 / 127.0,
            8 | 10 => return 64.0 / 127.0,
            11 => return 1.0,
            _ => {}
        }
    }
    0.0
}

// The 7-bit (pitch bend: 14-bit) value sent for an automation value 0..1.
pub fn quantise(param: i32, v: f32) -> i32 {
    let v = if v.is_finite() { v.min(1.0).max(0.0) } else { 0.0 };
    if is_pitch_bend(param) {
        (v * 16383.0).round() as i32
    } else {
        (v * 127.0).round() as i32
    }
}

// The short MIDI message for a value (status, data 1, data 2); `midi_channel` 0…15 is used for the CCs.
// Empty if `param` is not a MIDI index.
pub fn message(param: i32, value: i32, midi_channel: i32) -> Vec<u8> {
    if is_cc(param) {
        return vec![(0xB0 | (midi_channel & 15)) as u8, (param - CC_BASE) as u8, (value & 127) as u8];
    }
    if is_pressure(param) {
        return vec![(0xD0 | (param - PRESSURE_BASE)) as u8, (value & 127) as u8];
    }
    if is_pitch_bend(param) {
        return vec![
            (0xE0 | (param - PITCH_BEND_BASE)) as u8,
            (value & 127) as u8,
            ((value >> 7) & 127) as u8,
        ];
    }
    Vec::new()
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MidiOutSettings {
    pub channel: i32,
    pub port: i32,
    pub program: i32,
    pub bank_msb: i32,
    pub bank_lsb: i32,
}

impl MidiOutSettings {
    pub fn new() -> Self {
        Self { channel: 0, port: 0, program: 0, bank_msb: -1, bank_lsb: -1 }
    }
}

pub fn parse_midi_out(d: &[u8]) -> MidiOutSettings {
    let mut s = MidiOutSettings::new();
    if let Some(state) = midiout::parse(d) {
        s.channel = state.channel;
        s.port = state.port;
        s.program = state.program;
        s.bank_msb = state.bank_msb;
        s.bank_lsb = state.bank_lsb;
    }
    s
}

pub fn write_midi_out(d: &[u8], s: &MidiOutSettings) -> Vec<u8> {
    // (the whole FL state is kept: controls, pages, options)
    let mut state = midiout::state_of(d);
    state.channel = s.channel.clamp(0, 15);
    state.port = s.port.clamp(0, 255);
    state.program = s.program.clamp(0, 128);
    state.bank_msb = s.bank_msb.clamp(-1, 127);
    state.bank_lsb = s.bank_lsb.clamp(-1, 127);
    midiout::write(&state)
}

// The standard name of a CC number ("" when it has none).
pub fn cc_name(cc: i32) -> &'static str {
    match cc {
        0 => "Bank select MSB",
        1 => "Modulation wheel",
        2 => "Breath controller",
        4 => "Foot controller",
        5 => "Portamento time",
        6 => "Data entry MSB",
        7 => "Main volume",
        8 => "Balance",
        10 => "Pan",
        11 => "Expression controller",
        12 => "Control 1",
        13 => "Control 2",
        16 => "General purpose controller 1",
        17 => "General purpose controller 2",
        18 => "General purpose controller 3",
        19 => "General purpose controller 4",
        32 => "Bank select LSB",
        33 => "Modulation wheel LSB",
        34 => "Breath controller LSB",
        36 => "Foot controller LSB",
        37 => "Portamento time LSB",
        38 => "Data entry LSB",
        39 => "Main volume LSB",
        40 => "Balance LSB",
        42 => "Pan LSB",
        43 => "Expression controller LSB",
        44 => "Control 1 LSB",
        45 => "Control 2 LSB",
        48 => "General purpose controller 1 LSB",
        49 => "General purpose controller 2 LSB",
        50 => "General purpose controller 3 LSB",
        51 => "General purpose controller 4 LSB",
        64 => "Damper pedal (sustain)",
        65 => "Portamento",
        66 => "Sostenuto",
        67 => "Soft pedal",
        68 => "Legato footswitch",
        69 => "Hold 2",
        70 => "Sound variation",
        71 => "Harmonic content",
        72 => "Release time",
        73 => "Attack time",
        74 => "Brightness",
        75 => "Sound controller 6",
        76 => "Sound controller 7",
        77 => "Sound controller 8",
        78 => "Sound controller 9",
        79 => "Sound controller 10",
        80 => "General purpose controller 5",
        81 => "General purpose controller 6",
        82 => "General purpose controller 7",
        83 => "General purpose controller 8",
        84 => "Portamento control",
        91 => "Reverb depth",
        92 => "Tremolo depth",
        93 => "Chorus depth",
        94 => "Celeste depth",
        95 => "Phaser depth",
        96 => "Data increment",
        97 => "Data decrement",
        98 => "NRPN LSB",
        99 => "NRPN MSB",
        100 => "RPN LSB",
        101 => "RPN MSB",
        120 => "All sound off",
        121 => "Reset all controllers",
        122 => "Local control on/off",
        123 => "All notes off",
        124 => "Omni mode off",
        125 => "Omni mode on",
        126 => "Mono mode on",
        127 => "Poly mode on",
        _ => "",
    }
}

pub fn param_name(param: i32) -> String {
    if is_cc(param) {
        let cc = param - CC_BASE;
        let mut name = format!("MIDI CC #{cc}");
        let standard = cc_name(cc);
        if !standard.is_empty() {
            name += &format!(" ({standard})");
        }
        return name;
    }
    if is_pressure(param) {
        return format!("MIDI Channel {} Aftertouch", param - PRESSURE_BASE + 1);
    }
    if is_pitch_bend(param) {
        return format!("MIDI Channel {} Pitch Bend", param - PITCH_BEND_BASE + 1);
    }
    String::new()
}

// The MIDI side of one hosted plugin: values wanted by automation / links / the UI and those already sent.
pub struct State {
    wanted: [AtomicI32; COUNT],
    sent: std::sync::Mutex<[i32; COUNT]>,
    dirty: AtomicBool,
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    pub fn new() -> Self {
        Self {
            wanted: std::array::from_fn(|_| AtomicI32::new(-1)),
            sent: std::sync::Mutex::new([-1; COUNT]),
            dirty: AtomicBool::new(false),
        }
    }

    // Any thread. Returns false if `param` is not a MIDI index.
    pub fn set(&self, param: i32, value: f32) -> bool {
        if !is_midi_param(param) {
            return false;
        }
        let q = quantise(param, value);
        if self.wanted[(param - CC_BASE) as usize].swap(q, Ordering::Relaxed) != q {
            self.dirty.store(true, Ordering::Release);
        }
        true
    }

    // The value last asked for (0..1), or the controller's default.
    pub fn value(&self, param: i32) -> f32 {
        if !is_midi_param(param) {
            return 0.0;
        }
        let q = self.wanted[(param - CC_BASE) as usize].load(Ordering::Relaxed);
        if q < 0 {
            return default_value(param);
        }
        if is_pitch_bend(param) {
            q as f32 / 16383.0
        } else {
            q as f32 / 127.0
        }
    }

    // A host queue dropped a block; replay requested controls on the next flush.
    pub fn resend(&self) {
        self.sent.lock().unwrap().fill(-1);
        self.dirty.store(true, Ordering::Release);
    }

    // Calls `emit(bytes)` for each controller whose value changed since the last call.
    pub fn flush<E: FnMut(&[u8])>(&self, midi_channel: i32, mut emit: E) {
        if !self.dirty.swap(false, Ordering::Acquire) {
            return;
        }
        let mut sent = self.sent.lock().unwrap();
        for k in 0..COUNT {
            let q = self.wanted[k].load(Ordering::Relaxed);
            if q < 0 || q == sent[k] {
                continue;
            }
            sent[k] = q;
            let bytes = message(CC_BASE + k as i32, q, midi_channel);
            if !bytes.is_empty() {
                emit(&bytes);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_control_parameters() {
        assert!(is_cc(CC_BASE) && is_cc(PRESSURE_BASE - 1));
        assert!(is_pressure(PRESSURE_BASE) && is_pitch_bend(PITCH_BEND_BASE));
        assert!(!is_midi_param(END) && !is_midi_param(CC_BASE - 1));
        assert_eq!(default_value(CC_BASE + 7), 100.0 / 127.0);
        assert_eq!(default_value(CC_BASE + 8), 64.0 / 127.0);
        assert_eq!(default_value(CC_BASE + 10), 64.0 / 127.0);
        assert_eq!(default_value(CC_BASE + 11), 1.0);
        assert_eq!(default_value(CC_BASE + 1), 0.0);
        assert_eq!(default_value(PITCH_BEND_BASE), 0.5);
        assert_eq!(quantise(CC_BASE + 1, 0.5), 64);
        assert_eq!(quantise(PITCH_BEND_BASE, 0.5), 8192);
        assert_eq!(quantise(CC_BASE + 1, 2.0), 127);
        assert_eq!(message(CC_BASE + 74, 100, 2), vec![0xB2, 74, 100]);
        assert_eq!(message(PRESSURE_BASE + 3, 33, 0), vec![0xD3, 33]);
        assert_eq!(message(PITCH_BEND_BASE + 1, 0x1234, 0), vec![0xE1, 0x34, 0x24]);
        assert!(message(0, 1, 0).is_empty());
        assert_eq!(param_name(CC_BASE + 64), "MIDI CC #64 (Damper pedal (sustain))");
        assert_eq!(param_name(PRESSURE_BASE + 2), "MIDI Channel 3 Aftertouch");
        assert_eq!(param_name(PITCH_BEND_BASE), "MIDI Channel 1 Pitch Bend");
    }

    #[test]
    fn midi_control_state_sends_only_changes() {
        let s = State::new();
        assert!(!s.set(0, 1.0));
        assert!(s.set(CC_BASE + 74, 0.5));
        let mut out: Vec<Vec<u8>> = Vec::new();
        s.flush(1, |b| out.push(b.to_vec()));
        assert_eq!(out, vec![vec![0xB1, 74, 64]]);
        out.clear();
        s.flush(1, |b| out.push(b.to_vec()));
        assert!(out.is_empty());
        s.resend();
        s.flush(1, |b| out.push(b.to_vec()));
        assert_eq!(out, vec![vec![0xB1, 74, 64]]);
        assert!((s.value(CC_BASE + 74) - 64.0 / 127.0).abs() < 1e-6);
        assert_eq!(s.value(CC_BASE + 1), 0.0);
    }

    #[test]
    fn midi_out_settings_read_and_write_the_fl_state() {
        let mut st = midiout::State::new();
        st.channel = 3;
        st.port = 7;
        st.program = 42;
        st.bank_msb = 2;
        st.bank_lsb = 5;
        let bytes = midiout::write(&st);
        let s = parse_midi_out(&bytes);
        assert_eq!((s.channel, s.port, s.program, s.bank_msb, s.bank_lsb), (3, 7, 42, 2, 5));
        let edited = MidiOutSettings { channel: 9, port: 300, program: 200, bank_msb: -5, bank_lsb: 300 };
        let back = midiout::state_of(&write_midi_out(&bytes, &edited));
        assert_eq!((back.channel, back.port, back.program, back.bank_msb, back.bank_lsb), (9, 255, 128, -1, 127));
    }
}
