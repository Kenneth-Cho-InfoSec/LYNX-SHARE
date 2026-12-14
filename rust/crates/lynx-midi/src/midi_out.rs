//! The engine-facing MIDI Out instrument. Port of the `MidiOutDevice` part of
//! `core/MidiOut.cpp` on `lynx-instruments`' `Instrument` framework: the knob, patch
//! and reset messages it sends, and its hardware-port note queue.

use std::collections::VecDeque;

use lynx_core::midiout::{self, State, CONTROL_COUNT, PROGRAM_PARAM, RESET_CUT_NOTES};
use lynx_core::song::channel::ChannelDef;
use lynx_instruments::{HardwareMidi, Instrument, NoteIdentity};

const UNSET: i64 = i64::MIN;
const SEND_BIT: i32 = 1 << 20;

pub struct MidiOutInstrument {
    state: State,
    last_state: State,
    configured: bool,
    song_value: [i32; CONTROL_COUNT],
    wanted: [i64; CONTROL_COUNT],
    sent: [i64; CONTROL_COUNT],
    held: [i32; CONTROL_COUNT],
    forced: [bool; CONTROL_COUNT],
    program_pending: bool,
    automated_program: i32,
    reset_pending: u8,
    cut_pending: bool,
    pan_now: i32,
    volume_now: i32,
    bend_now: i32,
    last_pan: i32,
    last_volume: i32,
    last_bend: i32,
    last_sent_pan: i32,
    last_sent_volume: i32,
    last_sent_bend: i32,
    pending: VecDeque<u32>,
    identity: NoteIdentity,
    // the hardware outputs
    hardware: bool,
    fl_velocity: bool,
    note_source: u8,
    next_colour: i32,
    hw_pos: i32,
    hw: VecDeque<HardwareMidi>,
    hw_held: [u16; 128],
}

impl MidiOutInstrument {
    pub fn new() -> Self {
        Self {
            state: State::new(),
            last_state: State::new(),
            configured: false,
            song_value: [0; CONTROL_COUNT],
            wanted: [UNSET; CONTROL_COUNT],
            sent: [UNSET; CONTROL_COUNT],
            held: [-1; CONTROL_COUNT],
            forced: [false; CONTROL_COUNT],
            program_pending: false,
            automated_program: -1,
            reset_pending: 1, // (a new MIDI Out sends its setup once, as FL's does when it is created)
            cut_pending: false,
            pan_now: -1,
            volume_now: -1,
            bend_now: -1,
            last_pan: -1,
            last_volume: -1,
            last_bend: -1,
            last_sent_pan: -1,
            last_sent_volume: -1,
            last_sent_bend: -1,
            pending: VecDeque::new(),
            identity: NoteIdentity::default(),
            hardware: false,
            fl_velocity: false,
            note_source: 0,
            next_colour: -1,
            hw_pos: 0,
            hw: VecDeque::new(),
            hw_held: [0; 128],
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    // The state with automation's forced controls switched on and the automated patch.
    fn effective_state(&self) -> State {
        let mut s = self.state.clone();
        for i in 0..CONTROL_COUNT {
            if self.forced[i] && s.controls[i].assigned() {
                s.controls[i].active = true;
            }
        }
        if self.automated_program >= 0 {
            s.program = self.automated_program;
        }
        s
    }

    fn channel_now(&self) -> u8 {
        if self.configured { self.state.channel as u8 & 15 } else { 0 }
    }

    fn take_level(level: &mut i32) -> Option<(i32, bool)> {
        let v = std::mem::replace(level, -1);
        if v < 0 {
            return None;
        }
        Some((v & (SEND_BIT - 1), (v & SEND_BIT) != 0))
    }

    fn hw_push(&mut self, status: u8, data1: i32, data2: i32) {
        if self.hw.len() >= 512 {
            return; // (full until the rack takes them: dropped, never allocated)
        }
        let source = self.note_source;
        self.hw.push_back(HardwareMidi {
            sample: self.hw_pos,
            size: if data2 < 0 { 2 } else { 3 },
            source,
            bytes: [status, (data1 & 127) as u8, (data2.max(0) & 127) as u8],
        });
    }

    fn release_key(&mut self, key: i32) {
        if !(0..128).contains(&key) {
            return;
        }
        let mask = std::mem::take(&mut self.hw_held[key as usize]);
        for ch in 0..16 {
            if mask >> ch & 1 != 0 {
                self.hw_push(0x80 | ch as u8, key, 0);
            }
        }
    }

    pub fn request_reset(&mut self, all_controllers_first: bool) {
        self.reset_pending = if all_controllers_first { 2 } else { 1 };
    }
}

impl Default for MidiOutInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl Instrument for MidiOutInstrument {
    fn prepare(&mut self, _sample_rate: f64) {}
    fn note_on(&mut self, key: i32, velocity: f32) {
        let colour = std::mem::replace(&mut self.next_colour, -1);
        if !self.hardware || !(0..128).contains(&key) {
            return;
        }
        let ch = if self.state.map_note_colour && colour >= 0 { colour } else { self.channel_now() as i32 } & 15;
        let v = if self.fl_velocity {
            ((velocity.clamp(0.0, 1.0) * 128.0).round() as i32).clamp(1, 127)
        } else {
            ((velocity.clamp(0.0, 1.0) * 127.0).round() as i32).clamp(1, 127)
        };
        if (self.hw_held[key as usize] >> ch & 1) != 0 {
            self.hw_push(0x80 | ch as u8, key, 0); // (the same key again on the same channel: the old one ends first)
        }
        self.hw_held[key as usize] |= 1 << ch;
        self.hw_push(0x90 | ch as u8, key, v);
    }
    fn note_off(&mut self, key: i32) {
        self.next_colour = -1;
        self.release_key(key);
    }
    fn all_notes_off(&mut self) {
        for key in 0..128 {
            self.release_key(key);
        }
    }
    fn render(&mut self, _left: &mut [f32], _right: &mut [f32], n: usize, _gain_left: f32, _gain_right: f32) {
        self.hw_pos += n as i32;
    }
    fn begin_chunk(&mut self, _n: usize) {
        self.hw_pos = 0;
    }
    fn idle(&self) -> bool {
        true
    }
    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }
    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
    fn set_fl_wrapper_velocity(&mut self, on: bool) {
        self.fl_velocity = on;
    }
    fn set_next_note_colour(&mut self, colour: i32) {
        self.next_colour = if colour < 0 { -1 } else { colour & 15 };
    }
    fn set_note_source(&mut self, source: i32) {
        self.note_source = source.clamp(0, 255) as u8;
    }
    fn set_hardware_midi(&mut self, on: bool) {
        if self.hardware && !on {
            self.all_notes_off();
        }
        if on && !self.hardware {
            self.hw_pos = 0;
        }
        self.hardware = on;
    }
    fn take_hardware_midi(&mut self, out: &mut [HardwareMidi], max: usize) -> usize {
        let n = max.min(self.hw.len()).min(out.len());
        for slot in out.iter_mut().take(n) {
            *slot = self.hw.pop_front().unwrap();
        }
        self.hw_pos = 0;
        n
    }
    fn midi_message(&mut self, bytes: &[u8]) {
        if !self.hardware || bytes.len() < 2 {
            return;
        }
        let status = bytes[0] & 0xF0;
        if status != 0xB0 && status != 0xD0 && status != 0xC0 && status != 0xA0 {
            return;
        }
        let d2 = if status == 0xD0 || status == 0xC0 { -1 } else if bytes.len() > 2 { bytes[2] as i32 & 127 } else { 0 };
        let ch = self.channel_now();
        self.hw_push(status | ch, bytes[1] as i32 & 127, d2);
    }

    fn configure(&mut self, channel: &ChannelDef, _bpm: f64) {
        let s = midiout::state_of(channel.plugin_state.as_slice());
        let first = !self.configured;
        self.configured = true;
        if first || s != self.last_state {
            for i in 0..CONTROL_COUNT {
                if !first && self.state.controls[i].active && !s.controls[i].active {
                    self.forced[i] = false;
                }
                if first || s.values[i] != self.song_value[i] {
                    self.song_value[i] = s.values[i];
                    if !first {
                        self.wanted[i] = s.values[i] as i64;
                    }
                }
            }
            let program_changed = !first && s.program != self.last_state.program;
            if program_changed {
                self.automated_program = -1;
            }
            self.last_state = s.clone();
            self.state = s;
            if program_changed {
                self.program_pending = true;
            }
        }
        let pan = midiout::pan_value(channel.pan);
        let volume = midiout::volume_value(channel.volume);
        if pan != self.last_pan || volume != self.last_volume {
            let first_levels = self.last_pan < 0;
            let send = self.state.send_pan_vol_pitch && !first_levels;
            if pan != self.last_pan {
                self.pan_now = pan | if send { SEND_BIT } else { 0 };
            }
            if volume != self.last_volume {
                self.volume_now = volume | if send { SEND_BIT } else { 0 };
            }
            self.last_pan = pan;
            self.last_volume = volume;
        }
    }

    fn set_live_pitch(&mut self, cents: f32) {
        // (bend_value saturates in cents, but its i32 sum overflows on extreme input: a value whose
        // scaled bend does not fit an int falls back to the centre like a non-finite one)
        let offset = cents as f64 * 8192.0 / 1200.0;
        let cents = if cents.is_finite() && offset >= i32::MIN as f64 && offset <= i32::MAX as f64 {
            cents.clamp(-2400.0, 2400.0)
        } else {
            0.0
        };
        let bend = midiout::bend_value(cents);
        if bend == self.last_bend {
            return;
        }
        let first = self.last_bend < 0;
        self.last_bend = bend;
        self.bend_now = bend | if first { 0 } else { SEND_BIT };
    }

    fn set_parameter(&mut self, k: i32, v: f32) {
        if k < 0 || k > CONTROL_COUNT as i32 || !v.is_finite() || !self.configured {
            return;
        }
        if k == PROGRAM_PARAM {
            let program = midiout::program_from_normal(v);
            if program != self.automated_program {
                self.automated_program = program;
                self.program_pending = true;
            }
            return;
        }
        let i = (k - 1) as usize;
        let c = self.state.controls[i].clone();
        if !c.assigned() {
            return;
        }
        if !c.active {
            self.forced[i] = true; // FL: automation or a link switches a deactivated control on again
        }
        // (a preset can carry any i32 min/max: span in i64 so the conversion cannot overflow)
        let span = c.max as i64 - c.min as i64;
        let value = (c.min as i64 + (v.clamp(0.0, 1.0) as f64 * span as f64).round() as i64)
            .clamp(c.min.min(c.max) as i64, c.min.max(c.max) as i64) as i32;
        if self.wanted[i] != value as i64 {
            self.wanted[i] = value as i64;
        }
    }

    fn parameter_value(&self, k: i32) -> f32 {
        if k == PROGRAM_PARAM {
            return midiout::normal_from_program(if self.automated_program >= 0 { self.automated_program } else { self.state.program });
        }
        if k >= 1 && k <= CONTROL_COUNT as i32 {
            let i = (k - 1) as usize;
            let value = if self.wanted[i] != UNSET { self.wanted[i] as i32 } else { self.state.values[i] };
            let c = &self.state.controls[i];
            let span = c.max as i64 - c.min as i64;
            if span == 0 {
                return 0.0;
            }
            return (((value as i64 - c.min as i64) as f64 / span as f64) as f32).clamp(0.0, 1.0);
        }
        -1.0
    }

    fn transport_started(&mut self) {
        self.reset_pending = 1;
    }
    fn transport_stopped(&mut self) {
        self.all_notes_off();
        self.cut_pending = true;
    }
    fn panic(&mut self) {
        self.transport_stopped();
    }

    fn take_midi_messages(&mut self, out: &mut [u32], max: usize) -> usize {
        if !self.configured {
            return 0;
        }
        let mut msgs: Vec<u32> = self.pending.drain(..).collect();

        if std::mem::take(&mut self.cut_pending) {
            let s = self.effective_state();
            if s.reset_flags & RESET_CUT_NOTES != 0 {
                for i in 0..CONTROL_COUNT {
                    if self.held[i] >= 0 {
                        let c = s.controls[i].clone();
                        let ch = if c.channel >= 0 { c.channel as u8 } else { s.channel as u8 } & 15;
                        msgs.push(midiout::pack(0x80 | ch as i32, self.held[i], c.number.max(0)));
                        self.held[i] = -1;
                    }
                }
            }
        }

        let pan = Self::take_level(&mut self.pan_now);
        let volume = Self::take_level(&mut self.volume_now);
        let bend = Self::take_level(&mut self.bend_now);
        if let Some((v, _)) = pan {
            self.last_sent_pan = v;
        }
        if let Some((v, _)) = volume {
            self.last_sent_volume = v;
        }
        if let Some((v, _)) = bend {
            self.last_sent_bend = v;
        }
        if self.state.send_pan_vol_pitch {
            let ch = self.state.channel & 15;
            if let Some((v, true)) = pan {
                msgs.push(midiout::pack(0xB0 | ch, 10, v));
            }
            if let Some((v, true)) = volume {
                msgs.push(midiout::pack(0xB0 | ch, 7, v));
            }
            if let Some((v, true)) = bend {
                msgs.push(midiout::pack(0xE0 | ch, v & 127, (v >> 7) & 127));
            }
        }

        if self.reset_pending != 0 {
            let reset = std::mem::take(&mut self.reset_pending);
            self.program_pending = false;
            let mut s = self.effective_state();
            // ("Send pan, volume and pitch" off: the pitch bend range is not sent either, the level still is)
            if !s.send_pan_vol_pitch {
                s.reset_flags &= !midiout::RESET_BEND_RANGE;
            }
            if reset == 2 {
                msgs.push(midiout::reset_all_controllers(&s));
            }
            for i in 0..CONTROL_COUNT {
                if self.wanted[i] != UNSET {
                    s.values[i] = self.wanted[i] as i32;
                }
                self.sent[i] = self.wanted[i];
            }
            msgs.extend(midiout::reset_messages(&s, self.last_sent_pan, self.last_sent_volume, self.last_sent_bend, &mut self.held));
        }

        if std::mem::take(&mut self.program_pending) {
            let s = self.effective_state();
            msgs.extend(midiout::program_messages(&s));
        }

        for i in 0..CONTROL_COUNT {
            let w = self.wanted[i];
            if w == UNSET || w == self.sent[i] {
                continue;
            }
            self.sent[i] = w;
            let s = self.effective_state();
            msgs.extend(midiout::control_messages(&s, i as i32, w as i32, &mut self.held[i]));
        }

        let n = msgs.len().min(max).min(out.len());
        out[..n].copy_from_slice(&msgs[..n]);
        if n < msgs.len() {
            self.pending.extend(msgs[n..].iter().copied()); // the rest next time
        }
        n
    }
}

pub fn make_instrument() -> MidiOutInstrument {
    MidiOutInstrument::new()
}

pub fn request_reset(instrument: &mut MidiOutInstrument, all_controllers_first: bool) {
    instrument.request_reset(all_controllers_first);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_instrument_sends_its_setup_and_knob_changes() {
        let mut s = State::new();
        s.channel = 1;
        s.reset_flags = 0;
        let mut c = lynx_core::midiout::Control { number: 74, active: true, ..Default::default() };
        c.min = 0;
        c.max = 127;
        s.controls[0] = c;
        let mut c = lynx_core::midiout::Control { number: 71, active: false, ..Default::default() };
        c.min = 0;
        c.max = 127;
        s.controls[1] = c;
        let channel = ChannelDef {
            instrument: lynx_core::song::channel::InstrumentKind::MidiOut,
            plugin_state: lynx_core::cowvector::CowVector::from_vec(midiout::write(&s)),
            ..Default::default()
        };
        let mut in_ = make_instrument();
        in_.configure(&channel, 48000.0);
        let mut out = [0u32; 128];
        let max = out.len();
        let n = in_.take_midi_messages(&mut out, max);
        let first = &out[..n];
        assert!(first.contains(&midiout::pack(0xB1, 74, 0,)));
        assert!(!first.iter().any(|m| m >> 8 & 0x7F == 71));
        let max = out.len();
        assert_eq!(in_.take_midi_messages(&mut out, max), 0);

        // the editor turns the knob: the song's value goes out
        s.values[0] = 50;
        let channel = ChannelDef {
            instrument: lynx_core::song::channel::InstrumentKind::MidiOut,
            plugin_state: lynx_core::cowvector::CowVector::from_vec(midiout::write(&s)),
            ..Default::default()
        };
        in_.configure(&channel, 48000.0);
        let max = out.len();
        let n = in_.take_midi_messages(&mut out, max);
        assert_eq!(&out[..n], &[midiout::pack(0xB1, 74, 50)]);

        // automation of the deactivated control switches it on (FL)
        in_.set_parameter(2, 1.0);
        let max = out.len();
        let n = in_.take_midi_messages(&mut out, max);
        assert_eq!(&out[..n], &[midiout::pack(0xB1, 71, 127)]);

        // the patch parameter (the "Send program change" option on)
        s.reset_flags = midiout::RESET_PROGRAM;
        let channel = ChannelDef {
            instrument: lynx_core::song::channel::InstrumentKind::MidiOut,
            plugin_state: lynx_core::cowvector::CowVector::from_vec(midiout::write(&s)),
            ..Default::default()
        };
        in_.configure(&channel, 48000.0);
        let max = out.len();
        let _ = in_.take_midi_messages(&mut out, max);
        in_.set_parameter(PROGRAM_PARAM, midiout::normal_from_program(10));
        let max = out.len();
        let n = in_.take_midi_messages(&mut out, max);
        assert_eq!(&out[..n], &[midiout::pack(0xC1, 9, 0)]);

        // the Reset button: CC 121 first, then the reset
        request_reset(&mut in_, true);
        let max = out.len();
        let n = in_.take_midi_messages(&mut out, max);
        let reset = &out[..n];
        assert!(!reset.is_empty());
        assert_eq!(reset[0], midiout::pack(0xB1, 121, 0));
        assert!(reset.contains(&midiout::pack(0xB1, 74, 50)));
    }

    #[test]
    fn hardware_notes_pair_each_off_with_its_on() {
        let mut in_ = make_instrument();
        in_.set_hardware_midi(true);
        in_.note_on(60, 0.8);
        in_.note_off(60);
        let mut out = [HardwareMidi::default(); 8];
        let max = out.len();
        let n = in_.take_hardware_midi(&mut out, max);
        assert_eq!(n, 2);
        assert_eq!(out[0].bytes[0] & 0xF0, 0x90);
        assert_eq!(out[1].bytes[0] & 0xF0, 0x80);
    }
}
