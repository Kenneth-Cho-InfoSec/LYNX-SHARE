//! The MIDI controller layer: what a controller profile drives and the code that runs a
//! profile against it. Port of `core/ControllerSession.{h,cpp}`.
//!
//! ```text
//! device bytes ─► Hub::input ─► Session ─► Surface (transport, mixer bank, Channel Rack, plugin page, pads)
//! device bytes ◄─ Hub::refresh ◄─ Session ◄─ Surface (LEDs, motor faders, display text; only what changed)
//! ```
//!
//! The `Surface` is LYNX seen from a controller; the app implements it and tests use a fake
//! one. Links made by hand come first: a controller the user linked with "Link to MIDI
//! controller" is not taken by the profile.

use std::collections::BTreeMap;
use std::rc::Rc;

use lynx_core::controllerprofile::{
    Action, Command, Display, DisplayRow, DisplayText, Encoding, Feedback, FeedbackLine, MessageKind, Profile, ValueMode,
    SELECTED_STRIP,
};
use lynx_core::preferences::{self, PickupState, DEFAULT_PICKUP_TOLERANCE};

fn clamp01(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

fn is_ring(e: Encoding) -> bool {
    e != Encoding::Plain
}

// a held state shown by an LED (not a position)
fn is_led(f: Feedback) -> bool {
    !matches!(
        f,
        Feedback::MixerVolume
            | Feedback::MixerPan
            | Feedback::MasterVolume
            | Feedback::ChannelVolume
            | Feedback::ChannelPan
            | Feedback::PluginParam
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Volume,
    Pan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Mute,
    Solo,
    Arm,
}

// LYNX as a controller sees it. Values are 0…1 as automation and MIDI links use them (a pan's
// centre is 0.5). Mixer track 0 is the Master, 1… are the inserts.
pub trait Surface {
    // transport and other buttons
    fn command(&mut self, c: Command);
    fn lit(&self, c: Command) -> bool; // play: playing, stop: stopped, record, loop: pattern mode, metronome
    fn jog(&mut self, steps: i32); // the song position, in beats

    // mixer
    fn mixer_tracks(&self) -> i32;
    fn selected_mixer_track(&self) -> i32;
    fn select_mixer_track(&mut self, track: i32);
    fn mixer_name(&self, track: i32) -> String;
    fn mixer_value(&self, track: i32, p: Param) -> f32;
    fn set_mixer_value(&mut self, track: i32, p: Param, value: f32);
    fn mixer_switch(&self, track: i32, s: Switch) -> bool;
    fn set_mixer_switch(&mut self, track: i32, s: Switch, on: bool);

    // Channel Rack
    fn channels(&self) -> i32;
    fn selected_channel(&self) -> i32;
    fn select_channel(&mut self, channel: i32);
    fn channel_name(&self, channel: i32) -> String;
    fn channel_value(&self, channel: i32, p: Param) -> f32;
    fn set_channel_value(&mut self, channel: i32, p: Param, value: f32);
    fn channel_muted(&self, channel: i32) -> bool;
    fn set_channel_muted(&mut self, channel: i32, muted: bool);

    // the focused plugin (the selected channel's instrument) and its parameters
    fn plugin_name(&self) -> String;
    fn plugin_params(&self) -> i32;
    fn plugin_param_name(&self, index: i32) -> String;
    fn plugin_param(&self, index: i32) -> f32;
    fn set_plugin_param(&mut self, index: i32, value: f32);

    // pads: notes into the selected channels, and the selected channel's steps in the current pattern
    fn play_note(&mut self, key: i32, velocity: f32, on: bool);
    fn steps(&self) -> i32;
    fn step(&self, index: i32) -> bool;
    fn set_step(&mut self, index: i32, on: bool);

    // a controller the user linked by hand (project or global link): the profile leaves it alone
    fn linked_by_hand(&self, cc: i32, channel: i32) -> bool;

    // around the messages of one timer tick (the app applies the values set in between as one edit)
    fn begin_batch(&mut self) {}
    fn end_batch(&mut self) {}
}

// What the devices of one group share (a Mackie Control and its extenders move as one bank).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    pub mixer_bank: i32, // strip 0 of the first unit is insert 1 + mixerBank
    pub channel_bank: i32,
    pub page: i32, // the plugin parameter page
    pub layer: i32,
    pub strips: i32, // all units together
}

impl Default for Shared {
    fn default() -> Self {
        Self { mixer_bank: 0, channel_bank: 0, page: 0, layer: 0, strips: 8 }
    }
}

// The messages a profile takes, for a quick test on the MIDI thread (every layer's lines).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Claims {
    notes: [u128; 16],
    ccs: [u128; 16],
    bend: u16,
}

impl Claims {
    pub fn new(profile: &Profile) -> Self {
        let mut c = Self::default();
        for b in &profile.bindings {
            let m = &b.message;
            for e in 0..m.count {
                let number = if m.channel_range { m.number } else { m.number + e };
                let first = if m.channel < 0 { 0 } else if m.channel_range { m.channel + e } else { m.channel };
                let last = if m.channel < 0 { 15 } else { first };
                let mut ch = first;
                while ch <= last && ch < 16 {
                    if ch >= 0 {
                        let ch = ch as usize;
                        match m.kind {
                            MessageKind::Note => {
                                if (0..128).contains(&number) {
                                    c.notes[ch] |= 1u128 << number;
                                }
                            }
                            MessageKind::Cc => {
                                if (0..128).contains(&number) {
                                    c.ccs[ch] |= 1u128 << number;
                                }
                            }
                            MessageKind::Bend => c.bend |= 1u16 << ch,
                        }
                    }
                    ch += 1;
                }
            }
        }
        c
    }

    // A short message (status + data). Notes off count as their note. False for anything else.
    pub fn has(&self, bytes: &[u8]) -> bool {
        if bytes.len() < 2 {
            return false;
        }
        let ch = (bytes[0] & 0x0F) as usize;
        let d1 = (bytes[1] & 0x7F) as usize;
        match bytes[0] & 0xF0 {
            0x80 | 0x90 => self.notes[ch] >> d1 & 1 != 0,
            0xB0 => self.ccs[ch] >> d1 & 1 != 0,
            0xE0 => self.bend >> ch & 1 != 0,
            _ => false,
        }
    }

    // The same, leaving out the controllers linked by hand: `linked_low` / `linked_high` have a
    // bit per CC number (0…63, 64…127) that a project or global MIDI link uses.
    pub fn takes(&self, bytes: &[u8], linked_low: u64, linked_high: u64) -> bool {
        if !self.has(bytes) {
            return false;
        }
        if bytes[0] & 0xF0 == 0xB0 {
            let cc = bytes[1] & 0x7F;
            let linked = if cc & 64 != 0 { linked_high } else { linked_low };
            if (linked >> (cc & 63)) & 1 != 0 {
                return false; // linked by hand: the link has it
            }
        }
        true
    }
}

// --- text -------------------------------------------------------------------------------------

pub fn volume_text(v: f32) -> String {
    format!("{}%", (clamp01(v) * 100.0).round() as i32)
}

pub fn pan_text(v: f32) -> String {
    let p = ((clamp01(v) - 0.5) * 200.0).round() as i32;
    if p == 0 {
        "C".to_string()
    } else if p < 0 {
        format!("L{}", -p)
    } else {
        format!("R{p}")
    }
}

pub fn display_ascii(utf8: &str, width: i32) -> String {
    // U+00C0…U+00FF without their accents
    const LATIN: &[u8] = b"AAAAAAACEEEEIIIIDNOOOOOxOUUUUYTsaaaaaaaceeeeiiiidnooooo/ouuuuyty";
    let bytes = utf8.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() && out.len() < width.max(0) as usize {
        let c = bytes[i];
        let mut cp = c as u32;
        let mut len = 1usize;
        if c >= 0xF0 {
            cp = (c & 0x07) as u32;
            len = 4;
        } else if c >= 0xE0 {
            cp = (c & 0x0F) as u32;
            len = 3;
        } else if c >= 0xC0 {
            cp = (c & 0x1F) as u32;
            len = 2;
        } else if c >= 0x80 {
            i += 1;
            continue; // (a stray continuation byte)
        }
        let mut k = 1;
        while k < len && i + k < bytes.len() {
            cp = (cp << 6) | (bytes[i + k] & 0x3F) as u32;
            k += 1;
        }
        i += len;
        if (0x20..0x7F).contains(&cp) {
            out.push(cp as u8 as char);
        } else if (0xC0..=0xFF).contains(&cp) {
            out.push(LATIN[(cp - 0xC0) as usize] as char);
        } else if cp >= 0x20 {
            out.push('?');
        }
    }
    let want = width.max(0) as usize;
    if out.len() < want {
        out.extend(std::iter::repeat_n(' ', want - out.len()));
    } else {
        out.truncate(want);
    }
    out
}

// --- Session ----------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum SetTarget {
    Mixer(i32, Param),
    Master,
    Channel(i32, Param),
    Plugin(i32),
}

fn set_value(surface: &mut dyn Surface, target: SetTarget, v: f32) {
    match target {
        SetTarget::Mixer(t, p) => surface.set_mixer_value(t, p, v),
        SetTarget::Master => surface.set_mixer_value(0, Param::Volume, v),
        SetTarget::Channel(c, p) => surface.set_channel_value(c, p, v),
        SetTarget::Plugin(p) => surface.set_plugin_param(p, v),
    }
}

pub type Send<'a> = &'a mut dyn FnMut(&[u8]);

// One device running one profile.
pub struct Session {
    prof: Rc<Profile>,
    offset: i32,
    pickups: Vec<Vec<PickupState>>, // [binding][element]
    sent: Vec<Vec<i32>>,           // [feedback line][element], −1 = nothing sent yet
    shown: BTreeMap<(i32, i32), String>, // (row, cell) -> the text on the display
    touched: u64,                 // mixer strips whose fader is held
    master_touched: bool,
    opened: bool,
}

impl Session {
    pub fn new(profile: Rc<Profile>, unit_offset: i32) -> Self {
        let pickups = profile
            .bindings
            .iter()
            .map(|b| vec![PickupState::new(); b.message.count.max(1) as usize])
            .collect();
        let sent = profile
            .feedback
            .iter()
            .map(|f| vec![-1; f.message.count.max(1) as usize])
            .collect();
        Self {
            prof: profile,
            offset: unit_offset,
            pickups,
            sent,
            shown: BTreeMap::new(),
            touched: 0,
            master_touched: false,
            opened: false,
        }
    }

    pub fn profile(&self) -> &Profile {
        &self.prof
    }
    pub fn unit_offset(&self) -> i32 {
        self.offset
    }

    fn mixer_track(&self, strip: i32, surface: &dyn Surface, shared: &Shared) -> i32 {
        let t = if strip == SELECTED_STRIP {
            surface.selected_mixer_track()
        } else {
            1 + shared.mixer_bank + self.offset + strip
        };
        if t >= 0 && t < surface.mixer_tracks() { t } else { -1 }
    }

    fn channel_index(&self, strip: i32, surface: &dyn Surface, shared: &Shared) -> i32 {
        let c = if strip == SELECTED_STRIP {
            surface.selected_channel()
        } else {
            shared.channel_bank + self.offset + strip
        };
        if c >= 0 && c < surface.channels() { c } else { -1 }
    }

    fn param_index(&self, strip: i32, surface: &dyn Surface, shared: &Shared) -> i32 {
        if strip < 0 {
            return -1;
        }
        let i = shared.page * self.prof.strips + self.offset + strip;
        if i < surface.plugin_params() { i } else { -1 }
    }

    // The bank, page or layer moved: absolute controls have to reach their new targets' values again.
    pub fn targets_moved(&mut self) {
        for line in &mut self.pickups {
            for s in line {
                s.caught = false;
                s.last_set = -1.0;
            }
        }
    }

    // The device opened: the profile's init messages, then everything the device shows.
    pub fn open(&mut self, surface: &dyn Surface, shared: &Shared, send: Send) {
        for m in &self.prof.init {
            send(m);
        }
        for line in &mut self.sent {
            line.fill(-1);
        }
        self.shown.clear();
        self.touched = 0;
        self.master_touched = false;
        self.opened = true;
        self.refresh(surface, shared, send);
    }

    // The device closes: LEDs off, display cleared, the profile's exit messages.
    pub fn close(&mut self, send: Send) {
        if !self.opened {
            return;
        }
        for i in 0..self.prof.feedback.len() {
            let f = self.prof.feedback[i].clone();
            if f.message.kind == MessageKind::Bend {
                continue; // (a motor fader stays where it is)
            }
            let rest = if is_led(f.what) { f.off } else { 0 };
            for e in 0..f.message.count {
                if self.sent[i][e as usize] >= 0 && self.sent[i][e as usize] != rest {
                    self.send_value(&f, e, rest, send);
                }
            }
        }
        // the display: blank what was written
        let d = self.prof.display.clone();
        if !d.write.is_empty() {
            let shown = std::mem::take(&mut self.shown);
            for ((row, cell), text) in shown {
                let blank = " ".repeat(text.len());
                if text == blank {
                    continue;
                }
                let mut bytes = Vec::new();
                for &token in &d.write {
                    match token {
                        Display::POS => bytes.push(((row * d.cells * d.width + cell * d.width) & 0x7F) as u8),
                        Display::ROW => bytes.push((row & 0x7F) as u8),
                        Display::CELL => bytes.push((cell & 0x7F) as u8),
                        Display::TEXT => bytes.extend_from_slice(blank.as_bytes()),
                        _ => bytes.push(token as u8),
                    }
                }
                send(&bytes);
            }
        }
        for m in &self.prof.exit {
            send(m);
        }
        for line in &mut self.sent {
            line.fill(-1);
        }
        self.opened = false;
    }

    // A message from the device. Returns false when the profile has nothing for it (it then plays as before).
    pub fn input(&mut self, bytes: &[u8], surface: &mut dyn Surface, shared: &mut Shared) -> bool {
        if bytes.len() < 2 {
            return false;
        }
        let ch = (bytes[0] & 0x0F) as i32;
        let mut kind = MessageKind::Note;
        let mut num = (bytes[1] & 0x7F) as i32;
        let mut value = if bytes.len() > 2 { (bytes[2] & 0x7F) as i32 } else { 0 };
        let mut is14 = false;
        match bytes[0] & 0xF0 {
            0x80 => value = 0,
            0x90 => {}
            0xB0 => kind = MessageKind::Cc,
            0xE0 => {
                if bytes.len() < 3 {
                    return false;
                }
                kind = MessageKind::Bend;
                value = (bytes[1] & 0x7F) as i32 | ((bytes[2] & 0x7F) as i32) << 7;
                num = 0;
                is14 = true;
            }
            _ => return false,
        }
        if kind == MessageKind::Cc && surface.linked_by_hand(num, ch) {
            return false; // the user's own link comes first
        }

        let mut known = false;
        for i in 0..self.prof.bindings.len() {
            let b = self.prof.bindings[i].clone();
            let e = b.message.element(kind, ch, num);
            if e < 0 {
                continue;
            }
            known = true;
            if (b.layer >= 0 && b.layer != shared.layer) || (b.value >= 0 && b.value != value) {
                continue;
            }
            let before = shared.clone();

            // continuous targets: the value now and how to set it
            let mut current = -1.0f32;
            let mut target: Option<SetTarget> = None;
            let strip = if b.strip == SELECTED_STRIP { SELECTED_STRIP } else { b.strip + e };
            match b.action {
                Action::MixerVolume | Action::MixerPan => {
                    let t = self.mixer_track(strip, surface, shared);
                    if t >= 0 {
                        let p = if b.action == Action::MixerVolume { Param::Volume } else { Param::Pan };
                        current = surface.mixer_value(t, p);
                        target = Some(SetTarget::Mixer(t, p));
                    }
                }
                Action::MasterVolume => {
                    if surface.mixer_tracks() > 0 {
                        current = surface.mixer_value(0, Param::Volume);
                        target = Some(SetTarget::Master);
                    }
                }
                Action::ChannelVolume | Action::ChannelPan => {
                    let c = self.channel_index(strip, surface, shared);
                    if c >= 0 {
                        let p = if b.action == Action::ChannelVolume { Param::Volume } else { Param::Pan };
                        current = surface.channel_value(c, p);
                        target = Some(SetTarget::Channel(c, p));
                    }
                }
                Action::PluginParam => {
                    let p = self.param_index(strip, surface, shared);
                    if p >= 0 {
                        current = surface.plugin_param(p);
                        target = Some(SetTarget::Plugin(p));
                    }
                }
                _ => {}
            }

            let delta = match b.mode {
                ValueMode::Absolute => 0,
                ValueMode::RelativeSign => {
                    if value & 0x40 != 0 { -(value & 0x3F) } else { value & 0x3F }
                }
                ValueMode::RelativeTwos => {
                    if value & 0x7F < 64 { value & 0x7F } else { (value & 0x7F) - 128 }
                }
                ValueMode::RelativeOffset => (value & 0x7F) - 64,
            };
            let pressed = value > 0;

            if let Some(t) = target {
                if b.mode != ValueMode::Absolute {
                    if delta != 0 {
                        set_value(surface, t, clamp01(current + delta as f32 * b.step));
                    }
                } else {
                    let v = if is14 { value as f32 / 16383.0 } else { value as f32 / 127.0 };
                    let state = &mut self.pickups[i][e as usize];
                    if !b.pickup || preferences::pickup_update(state, current, v, DEFAULT_PICKUP_TOLERANCE) {
                        set_value(surface, t, v);
                    }
                }
                return true;
            }

            match b.action {
                Action::Command => {
                    if pressed {
                        surface.command(command_of(b.arg));
                    }
                }
                Action::Jog => {
                    if delta != 0 {
                        surface.jog(delta);
                    }
                }
                Action::MixerMute | Action::MixerSolo | Action::MixerArm => {
                    let t = self.mixer_track(strip, surface, shared);
                    if t >= 0 && pressed {
                        let s = if b.action == Action::MixerMute {
                            Switch::Mute
                        } else if b.action == Action::MixerSolo {
                            Switch::Solo
                        } else {
                            Switch::Arm
                        };
                        surface.set_mixer_switch(t, s, !surface.mixer_switch(t, s));
                    }
                }
                Action::MixerSelect => {
                    let t = self.mixer_track(strip, surface, shared);
                    if t >= 0 && pressed {
                        surface.select_mixer_track(t);
                    }
                }
                Action::MixerTouch => {
                    if (0..64).contains(&strip) {
                        let bit = 1u64 << strip;
                        if pressed { self.touched |= bit } else { self.touched &= !bit }
                        if !pressed {
                            self.invalidate_motor(Feedback::MixerVolume, strip); // the motor goes to LYNX's value on release
                        }
                    }
                }
                Action::MasterTouch => {
                    self.master_touched = pressed;
                    if !pressed {
                        self.invalidate_motor(Feedback::MasterVolume, 0);
                    }
                }
                Action::MixerBankLeft | Action::MixerStripLeft => {
                    if pressed {
                        let step = if b.action == Action::MixerBankLeft { shared.strips } else { 1 };
                        shared.mixer_bank = (shared.mixer_bank - step).max(0);
                    }
                }
                Action::MixerBankRight | Action::MixerStripRight => {
                    let step = if b.action == Action::MixerBankRight { shared.strips } else { 1 };
                    let next = shared.mixer_bank + step;
                    if pressed && next < surface.mixer_tracks() - 1 {
                        shared.mixer_bank = next;
                    }
                }
                Action::ChannelMute => {
                    let c = self.channel_index(strip, surface, shared);
                    if c >= 0 && pressed {
                        surface.set_channel_muted(c, !surface.channel_muted(c));
                    }
                }
                Action::ChannelSelect => {
                    let c = self.channel_index(strip, surface, shared);
                    if c >= 0 && pressed {
                        surface.select_channel(c);
                    }
                }
                Action::ChannelBankLeft => {
                    if pressed {
                        shared.channel_bank = (shared.channel_bank - shared.strips).max(0);
                    }
                }
                Action::ChannelBankRight => {
                    if pressed && shared.channel_bank + shared.strips < surface.channels() {
                        shared.channel_bank += shared.strips;
                    }
                }
                Action::ChannelPrevious | Action::ChannelNext => {
                    if pressed && surface.channels() > 0 {
                        let step = if b.action == Action::ChannelNext { 1 } else { -1 };
                        surface.select_channel((surface.selected_channel() + step).clamp(0, surface.channels() - 1));
                    }
                }
                Action::PluginPageLeft => {
                    if pressed {
                        shared.page = (shared.page - 1).max(0);
                    }
                }
                Action::PluginPageRight => {
                    if pressed && (shared.page + 1) * self.prof.strips < surface.plugin_params() {
                        shared.page += 1;
                    }
                }
                Action::PadNote => {
                    surface.play_note((b.key + e).clamp(0, 127), value as f32 / 127.0, pressed);
                }
                Action::PadStep => {
                    let index = b.strip + e;
                    if pressed && index >= 0 && index < surface.steps() {
                        surface.set_step(index, !surface.step(index));
                    }
                }
                Action::Layer => {
                    if pressed {
                        shared.layer = b.arg;
                    }
                }
                _ => {}
            }
            if before.mixer_bank != shared.mixer_bank
                || before.channel_bank != shared.channel_bank
                || before.page != shared.page
                || before.layer != shared.layer
            {
                self.targets_moved();
            }
            return true;
        }
        known // (a line of another layer: taken, nothing to do)
    }

    fn invalidate_motor(&mut self, what: Feedback, strip: i32) {
        for i in 0..self.prof.feedback.len() {
            let f = self.prof.feedback[i].clone();
            if f.what != what {
                continue;
            }
            let e = if what == Feedback::MasterVolume { 0 } else { strip - f.strip };
            if e >= 0 && e < f.message.count {
                self.sent[i][e as usize] = -1;
            }
        }
    }

    fn feedback_value(&self, f: &FeedbackLine, element: i32, surface: &dyn Surface, shared: &Shared) -> i32 {
        let strip = if f.strip == SELECTED_STRIP { SELECTED_STRIP } else { f.strip + element };
        let led = |on: bool| if on { f.on } else { f.off };
        let mut value = -1.0f32; // a position 0…1 (−1: nothing there)
        match f.what {
            Feedback::Command => return led(surface.lit(command_of(f.arg))),
            Feedback::Layer => return led(shared.layer == f.arg),
            Feedback::MixerMute | Feedback::MixerSolo | Feedback::MixerArm => {
                let t = self.mixer_track(strip, surface, shared);
                let s = if f.what == Feedback::MixerMute {
                    Switch::Mute
                } else if f.what == Feedback::MixerSolo {
                    Switch::Solo
                } else {
                    Switch::Arm
                };
                return led(t >= 0 && surface.mixer_switch(t, s));
            }
            Feedback::MixerSelect => {
                let t = self.mixer_track(strip, surface, shared);
                return led(t >= 0 && t == surface.selected_mixer_track());
            }
            Feedback::ChannelMute => {
                let c = self.channel_index(strip, surface, shared);
                return led(c >= 0 && surface.channel_muted(c));
            }
            Feedback::ChannelSelect => {
                let c = self.channel_index(strip, surface, shared);
                return led(c >= 0 && c == surface.selected_channel());
            }
            Feedback::PadStep => {
                let index = f.strip + element;
                return led(index >= 0 && index < surface.steps() && surface.step(index));
            }
            Feedback::MixerVolume | Feedback::MixerPan => {
                let t = self.mixer_track(strip, surface, shared);
                if t >= 0 {
                    value = surface.mixer_value(t, if f.what == Feedback::MixerVolume { Param::Volume } else { Param::Pan });
                }
            }
            Feedback::MasterVolume => {
                if surface.mixer_tracks() > 0 {
                    value = surface.mixer_value(0, Param::Volume);
                }
            }
            Feedback::ChannelVolume | Feedback::ChannelPan => {
                let c = self.channel_index(strip, surface, shared);
                if c >= 0 {
                    value = surface.channel_value(c, if f.what == Feedback::ChannelVolume { Param::Volume } else { Param::Pan });
                }
            }
            Feedback::PluginParam => {
                let p = self.param_index(strip, surface, shared);
                if p >= 0 {
                    value = surface.plugin_param(p);
                }
            }
        }

        if is_ring(f.encoding) {
            if value < 0.0 {
                return 0; // ring off
            }
            let v = clamp01(value);
            match f.encoding {
                Encoding::RingDot => return 1 + (v * 10.0).round() as i32,
                Encoding::RingPan => return 0x10 | (1 + (v * 10.0).round() as i32),
                Encoding::RingWrap => return 0x20 | (1 + (v * 10.0).round() as i32),
                Encoding::RingSpread => return 0x30 | (1 + (v * 5.0).round() as i32),
                Encoding::Plain => {}
            }
        }
        let v = clamp01(value.max(0.0));
        if f.message.kind == MessageKind::Bend {
            return ((v * 1023.0).round() as i32) << 4; // 10 bits, as motor faders resolve
        }
        (v * 127.0).round() as i32
    }

    fn send_value(&self, f: &FeedbackLine, element: i32, value: i32, send: Send) {
        let m = &f.message;
        let ch = (if m.channel_range { m.channel + element } else { m.channel }) as u8 & 0x0F;
        let num = (if m.channel_range { m.number } else { m.number + element }) as u8 & 0x7F;
        let mut bytes = [0u8; 3];
        match m.kind {
            MessageKind::Note => {
                bytes[0] = 0x90 | ch;
                bytes[1] = num;
                bytes[2] = value as u8 & 0x7F;
            }
            MessageKind::Cc => {
                bytes[0] = 0xB0 | ch;
                bytes[1] = num;
                bytes[2] = value as u8 & 0x7F;
            }
            MessageKind::Bend => {
                bytes[0] = 0xE0 | ch;
                bytes[1] = value as u8 & 0x7F;
                bytes[2] = ((value >> 7) & 0x7F) as u8;
            }
        }
        send(&bytes);
    }

    fn display_text(&self, row: &DisplayRow, cell: i32, surface: &dyn Surface, shared: &Shared) -> String {
        match row.what {
            DisplayText::MixerName | DisplayText::MixerVolume | DisplayText::MixerPan => {
                let t = self.mixer_track(cell, surface, shared);
                if t < 0 {
                    return String::new();
                }
                if row.what == DisplayText::MixerName {
                    surface.mixer_name(t)
                } else if row.what == DisplayText::MixerVolume {
                    volume_text(surface.mixer_value(t, Param::Volume))
                } else {
                    pan_text(surface.mixer_value(t, Param::Pan))
                }
            }
            DisplayText::ChannelName | DisplayText::ChannelVolume | DisplayText::ChannelPan => {
                let c = self.channel_index(cell, surface, shared);
                if c < 0 {
                    return String::new();
                }
                if row.what == DisplayText::ChannelName {
                    surface.channel_name(c)
                } else if row.what == DisplayText::ChannelVolume {
                    volume_text(surface.channel_value(c, Param::Volume))
                } else {
                    pan_text(surface.channel_value(c, Param::Pan))
                }
            }
            DisplayText::PluginParamName | DisplayText::PluginParamValue => {
                let p = self.param_index(cell, surface, shared);
                if p < 0 {
                    return String::new();
                }
                if row.what == DisplayText::PluginParamName { surface.plugin_param_name(p) } else { volume_text(surface.plugin_param(p)) }
            }
            DisplayText::SelectedMixerName => {
                let t = surface.selected_mixer_track();
                if t >= 0 && t < surface.mixer_tracks() { surface.mixer_name(t) } else { String::new() }
            }
            DisplayText::SelectedChannelName => {
                let c = surface.selected_channel();
                if c >= 0 && c < surface.channels() { surface.channel_name(c) } else { String::new() }
            }
            DisplayText::PluginName => surface.plugin_name(),
            DisplayText::LayerName => {
                if shared.layer >= 0 && shared.layer < self.prof.layers.len() as i32 {
                    self.prof.layers[shared.layer as usize].clone()
                } else {
                    String::new()
                }
            }
            DisplayText::Text => row.text.clone(),
        }
    }

    // Sends what changed since the last call.
    pub fn refresh(&mut self, surface: &dyn Surface, shared: &Shared, send: Send) {
        if !self.opened {
            return;
        }
        for i in 0..self.prof.feedback.len() {
            let f = self.prof.feedback[i].clone();
            if f.layer >= 0 && f.layer != shared.layer {
                self.sent[i].fill(-1); // (sent again when its layer comes back)
                continue;
            }
            for e in 0..f.message.count {
                let strip = f.strip + e;
                if f.what == Feedback::MixerVolume && strip >= 0 && strip < 64 && self.touched & (1u64 << strip) != 0 {
                    continue; // a held fader is the user's
                }
                if f.what == Feedback::MasterVolume && self.master_touched {
                    continue;
                }
                let v = self.feedback_value(&f, e, surface, shared);
                if v == self.sent[i][e as usize] {
                    continue;
                }
                self.sent[i][e as usize] = v;
                self.send_value(&f, e, v, send);
            }
        }

        let d = self.prof.display.clone();
        if d.write.is_empty() {
            return;
        }
        for r in 0..d.rows.len() {
            let row = d.rows[r].clone();
            if row.layer >= 0 && row.layer != shared.layer {
                continue;
            }
            let per_cell = matches!(
                row.what,
                DisplayText::MixerName
                    | DisplayText::MixerVolume
                    | DisplayText::MixerPan
                    | DisplayText::ChannelName
                    | DisplayText::ChannelVolume
                    | DisplayText::ChannelPan
                    | DisplayText::PluginParamName
                    | DisplayText::PluginParamValue
            );
            let cells = if per_cell { d.cells } else { 1 };
            let width = if per_cell { d.width } else { d.width * d.cells };
            for c in 0..cells {
                // (cells side by side keep a gap between their texts)
                let text = if per_cell && d.cells > 1 {
                    display_ascii(&self.display_text(&row, c, surface, shared), width - 1) + " "
                } else {
                    display_ascii(&self.display_text(&row, c, surface, shared), width)
                };
                if !per_cell {
                    for k in 1..d.cells {
                        self.shown.remove(&(row.row, k));
                    }
                }
                let last = self.shown.entry((row.row, if per_cell { c } else { 0 })).or_default();
                if text == *last {
                    continue;
                }
                *last = text.clone();
                let mut bytes = Vec::new();
                for &token in &d.write {
                    match token {
                        Display::POS => bytes.push(((row.row * d.cells * d.width + c * d.width) & 0x7F) as u8),
                        Display::ROW => bytes.push((row.row & 0x7F) as u8),
                        Display::CELL => bytes.push((c & 0x7F) as u8),
                        Display::TEXT => bytes.extend_from_slice(text.as_bytes()),
                        _ => bytes.push(token as u8),
                    }
                }
                send(&bytes);
            }
        }
    }
}

fn command_of(arg: i32) -> Command {
    const ALL: [Command; 12] = [
        Command::Play,
        Command::Stop,
        Command::Record,
        Command::Loop,
        Command::Metronome,
        Command::TapTempo,
        Command::Rewind,
        Command::Forward,
        Command::Undo,
        Command::PreviousPattern,
        Command::NextPattern,
        Command::Count,
    ];
    ALL.get(arg.max(0) as usize).copied().unwrap_or(Command::Play)
}

// --- Hub --------------------------------------------------------------------------------------

// Every connected device with a profile.
#[derive(Default)]
pub struct Hub {
    entries: Vec<Entry>,
    groups: BTreeMap<String, Shared>, // (a device without a group: its own, keyed by the input name)
}

struct Entry {
    input: String,
    group: String,
    session: Session,
}

#[derive(Clone)]
pub struct Device {
    pub input: String, // the input port's name (the session's key)
    pub profile: Option<Rc<Profile>>,
}

fn group_key(d: &Device) -> String {
    match &d.profile {
        Some(p) if !p.group.is_empty() => p.group.clone(),
        _ => format!("\u{1}{}", d.input),
    }
}

impl Hub {
    // The devices now (in the Settings list's order). Sessions of devices that stay are kept; units
    // of one group take their strips in this order. Devices without a profile are left out.
    pub fn configure(&mut self, devices: &[Device], surface: &dyn Surface, send: &mut dyn FnMut(&str, &[u8])) {
        struct Wanted {
            device: Device,
            group: String,
            offset: i32,
        }
        // the wanted sessions: each unit's offset within its group
        let mut wanted: Vec<Wanted> = Vec::new();
        let mut totals: BTreeMap<String, i32> = BTreeMap::new();
        for d in devices {
            if d.profile.is_none() || d.input.is_empty() {
                continue;
            }
            if wanted.iter().any(|w| w.device.input == d.input) {
                continue;
            }
            let key = group_key(d);
            let offset = *totals.get(&key).unwrap_or(&0);
            wanted.push(Wanted { device: d.clone(), group: key.clone(), offset });
            *totals.entry(key).or_insert(0) += d.profile.as_ref().unwrap().strips;
        }

        let mut old = std::mem::take(&mut self.entries);
        let mut next: Vec<Entry> = Vec::new();
        let mut fresh: Vec<usize> = Vec::new();
        for w in &wanted {
            let profile = w.device.profile.as_ref().unwrap();
            let found = old.iter().position(|e| {
                e.input == w.device.input
                    && e.group == w.group
                    && std::ptr::eq(e.session.profile(), profile.as_ref())
                    && e.session.unit_offset() == w.offset
            });
            if let Some(pos) = found {
                next.push(old.remove(pos));
            } else {
                fresh.push(next.len());
                next.push(Entry {
                    input: w.device.input.clone(),
                    group: w.group.clone(),
                    session: Session::new(w.device.profile.clone().unwrap(), w.offset),
                });
            }
        }
        // the ones that go
        for e in &mut old {
            let input = e.input.clone();
            e.session.close(&mut |bytes| send(&input, bytes));
        }
        self.entries = next;

        self.groups.retain(|k, _| totals.contains_key(k));
        for (key, strips) in &totals {
            self.groups.entry(key.clone()).or_default().strips = *strips;
        }
        for i in fresh {
            let input = self.entries[i].input.clone();
            let shared = self.groups.get(&self.entries[i].group).cloned().unwrap_or_default();
            self.entries[i].session.open(surface, &shared, &mut |bytes| send(&input, bytes));
        }
    }

    pub fn close_all(&mut self, send: &mut dyn FnMut(&str, &[u8])) {
        for e in &mut self.entries {
            let input = e.input.clone();
            e.session.close(&mut |bytes| send(&input, bytes));
        }
        self.entries.clear();
        self.groups.clear();
    }

    pub fn has(&self, input: &str) -> bool {
        self.session(input).is_some()
    }

    pub fn session(&self, input: &str) -> Option<&Session> {
        self.entries.iter().find(|e| e.input == input).map(|e| &e.session)
    }

    pub fn shared(&self, group: &str) -> Option<&Shared> {
        self.groups.get(group)
    }

    pub fn input(&mut self, device: &str, bytes: &[u8], surface: &mut dyn Surface) -> bool {
        let mut result: Option<(bool, bool, String)> = None;
        for e in &mut self.entries {
            if e.input == device {
                let shared = self.groups.entry(e.group.clone()).or_default();
                let before = shared.clone();
                let handled = e.session.input(bytes, surface, shared);
                let changed = before.mixer_bank != shared.mixer_bank
                    || before.channel_bank != shared.channel_bank
                    || before.page != shared.page
                    || before.layer != shared.layer;
                result = Some((handled, changed, e.group.clone()));
                break;
            }
        }
        if let Some((handled, changed, group)) = result {
            if changed {
                for other in &mut self.entries {
                    if other.group == group {
                        other.session.targets_moved();
                    }
                }
            }
            return handled;
        }
        false
    }

    pub fn refresh(&mut self, surface: &dyn Surface, send: &mut dyn FnMut(&str, &[u8])) {
        for e in &mut self.entries {
            let input = e.input.clone();
            let shared = self.groups.get(&e.group).cloned().unwrap_or_default();
            e.session.refresh(surface, &shared, &mut |bytes| send(&input, bytes));
        }
    }
}
