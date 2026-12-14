//! Port of src/flp/Flp.cpp and Flp.h: reader for .flp (FL Studio) projects, written from scratch based on the
//! behavioral analysis in docs/ANALISE_FL_STUDIO.md and tests with real files.

use std::collections::BTreeMap;
use std::fmt;

pub const fn version(major: u32, minor: u32, patch: u32) -> u32 {
    major * 1_000_000 + minor * 1_000 + patch
}

#[derive(Debug, Clone)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

fn rd_u16(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}
fn rd_u32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}
fn rd_i32(d: &[u8], o: usize) -> i32 {
    rd_u32(d, o) as i32
}
fn rd_u64(d: &[u8], o: usize) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&d[o..o + 8]);
    u64::from_le_bytes(b)
}
fn rd_i64(d: &[u8], o: usize) -> i64 {
    rd_u64(d, o) as i64
}
fn rd_f32(d: &[u8], o: usize) -> f32 {
    f32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}
fn rd_f64(d: &[u8], o: usize) -> f64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&d[o..o + 8]);
    f64::from_le_bytes(b)
}

// ---------------------------------------------------------------------------
// Level 1: raw events

#[derive(Clone, Debug, Default)]
pub struct Event<'a> {
    pub id: u32,        // 1-byte ID, or 32-bit extended ID (escape 0xAC)
    pub value: u32,     // u8/u16/u32 payload (empty for data events)
    pub data: &'a [u8], // variable-size payload (view over the buffer)
}

impl Event<'_> {
    // Size class: 0 = u8, 1 = u16, 2 = u32, 3 = data
    pub fn size_class(&self) -> i32 {
        ((if self.id > 0xFF { self.id >> 24 } else { self.id }) >> 6) as i32
    }
    pub fn is_data(&self) -> bool {
        self.size_class() == 3
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub format: u16, // 0 = project
    pub channel_count: u16,
    pub ppq: u16,
}

impl Default for Header {
    fn default() -> Self {
        Self { format: 0, channel_count: 0, ppq: 96 }
    }
}

/// Iterates over the events of a .flp buffer.
pub struct EventReader<'a> {
    bytes: &'a [u8],
    pos: usize,
    hdr: Header,
    version_number: u32, // of the 0xC7 version text, as parse_version_number gives it
    scrambled: bool,
}

impl<'a> EventReader<'a> {
    pub fn new(file: &'a [u8]) -> Result<Self, Error> {
        if file.len() < 22 || &file[0..4] != b"FLhd" {
            return Err(Error("not a .flp file (missing FLhd header)".into()));
        }
        let header_size = rd_u32(file, 4) as usize;
        if header_size < 6 || 8 + header_size + 8 > file.len() {
            return Err(Error("invalid FLhd header".into()));
        }
        let hdr = Header { format: rd_u16(file, 8), channel_count: rd_u16(file, 10), ppq: rd_u16(file, 12) };
        let mut pos = 8 + header_size;
        if &file[pos..pos + 4] != b"FLdt" {
            return Err(Error("missing FLdt chunk".into()));
        }
        pos += 8; // the declared FLdt size is not reliable; we read to the end of the file
        Ok(Self { bytes: file, pos, hdr, version_number: 0, scrambled: false })
    }

    pub fn header(&self) -> Header {
        self.hdr
    }

    pub fn is_scrambled(&self) -> bool {
        self.scrambled
    }

    /// The next event, or `None` at the end of the data. `Err` if the file is truncated.
    pub fn next(&mut self) -> Result<Option<Event<'a>>, Error> {
        if self.pos >= self.bytes.len() {
            return Ok(None);
        }
        let need = |pos: usize, n: usize| -> Result<(), Error> {
            if pos + n > self.bytes.len() { Err(Error(format!("file truncated at offset {pos}"))) } else { Ok(()) }
        };
        let mut out = Event::default();
        out.id = self.bytes[self.pos] as u32;
        self.pos += 1;
        if out.id == 0xAC {
            need(self.pos, 4)?;
            out.id = rd_u32(self.bytes, self.pos);
            self.pos += 4;
        }

        // A trial-saved project (REA round 190gy): value byte j is XORed with (0x79 − the value's file offset +
        // 3·j) mod 256. Event IDs, the 0xAC escape, data sizes and data payloads are written as they are.
        let unscramble = |scrambled: bool, start: usize, size: usize, mut raw: u32| -> u32 {
            if !scrambled {
                return raw;
            }
            let mut key = (0x79u32.wrapping_sub(start as u32)) as u8;
            for j in 0..size {
                raw ^= (key as u32) << (8 * j);
                key = key.wrapping_add(3);
            }
            raw
        };

        match out.size_class() {
            0 => {
                need(self.pos, 1)?;
                out.value = unscramble(self.scrambled, self.pos, 1, self.bytes[self.pos] as u32);
                self.pos += 1;
            }
            1 => {
                need(self.pos, 2)?;
                out.value = unscramble(self.scrambled, self.pos, 2, rd_u16(self.bytes, self.pos) as u32);
                self.pos += 2;
            }
            2 => {
                need(self.pos, 4)?;
                out.value = unscramble(self.scrambled, self.pos, 4, rd_u32(self.bytes, self.pos));
                self.pos += 4;
            }
            _ => {
                let mut size: u64 = 0;
                let mut shift = 0;
                loop {
                    need(self.pos, 1)?;
                    if shift > 28 {
                        return Err(Error(format!("invalid size varint at offset {}", self.pos)));
                    }
                    let b = self.bytes[self.pos];
                    self.pos += 1;
                    size |= ((b & 0x7F) as u64) << shift;
                    if b & 0x80 == 0 {
                        break;
                    }
                    shift += 7;
                }
                need(self.pos, size as usize)?;
                out.data = &self.bytes[self.pos..self.pos + size as usize];
                self.pos += size as usize;
            }
        }

        if out.id == 0xC7 {
            // the version text (ASCII); the scrambling only exists from FL 20.99.1 on
            let mut text = String::new();
            for &c in out.data {
                if c == 0 {
                    break;
                }
                text.push(c as char);
            }
            self.version_number = parse_version_number(&text);
        } else if out.id == 0x1C && out.value == 0 && self.version_number >= version(20, 99, 1) {
            self.scrambled = true; // 0x1C = "saved by a registered FL"; FL writes it before turning the scrambling on
        }

        Ok(Some(out))
    }
}

// ---------------------------------------------------------------------------
// Level 2: project model

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum ChannelType {
    #[default]
    Sampler = 0,
    Native = 1,
    Instrument = 2,
    Layer = 3,
    AudioClip = 4,
    AutomationClip = 5,
    Unknown = 255,
}

impl ChannelType {
    fn from_value(v: u32) -> Self {
        match v {
            0 => Self::Sampler,
            1 => Self::Native,
            2 => Self::Instrument,
            3 => Self::Layer,
            4 => Self::AudioClip,
            5 => Self::AutomationClip,
            _ => Self::Unknown,
        }
    }
}

/// Point of an automation clip (event 0xEA). Positions in beats (quarter notes).
#[derive(Clone, Copy, Debug, Default)]
pub struct AutomationPoint {
    pub position: f64, // absolute, with the file's deltas already summed
    pub value: f64,    // 0..1
    pub tension: f32,  // -1..1
    pub curve: u8,     // 0 = single curve, 1 = double, 2 = hold, 10 = smooth...
}

impl AutomationPoint {
    pub fn new(position: f64, value: f64, tension: f32, curve: u8) -> Self {
        Self { position, value, tension, curve }
    }
}

/// The rest of event 0xEA after the points: the header's LFO level and mode, the main envelope's tail and FL's
/// automation clip LFO. The defaults are what FL writes for a clip whose LFO was never touched.
#[derive(Clone, Debug)]
pub struct AutomationLfo {
    pub present: bool,
    pub level: i32,
    pub mode: u8,
    pub main_flags: i32,
    pub main_enabled: i32,
    pub main_loop: [i32; 3],
    pub adsr: [i32; 4],
    pub points: Vec<AutomationPoint>,
    pub raw_points: Vec<u8>,
    pub flags: i32,
    pub enabled: i32,
    pub lfo_loop: [i32; 3],
    pub speed: i32,
    pub tension: i32,
    pub skew: i32,
    pub pulse_width: i32,
    pub phase: u32,
}

impl Default for AutomationLfo {
    fn default() -> Self {
        Self {
            present: false,
            level: 64,
            mode: 0,
            main_flags: 1,
            main_enabled: -1,
            main_loop: [-1, -1, -1],
            adsr: [128, 128, 0, 128],
            points: vec![AutomationPoint::new(0.0, 1.0, 0.0, 0)],
            raw_points: Vec::new(),
            flags: 1,
            enabled: 0,
            lfo_loop: [-1, -1, -1],
            speed: 45819,
            tension: 0,
            skew: 0,
            pulse_width: 0,
            phase: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Envelope {
    pub present: bool,
    pub enabled: bool,
    pub flags: i32,
    pub delay: i32,
    pub attack: i32,
    pub hold: i32,
    pub decay: i32,
    pub sustain: i32,
    pub release: i32,
    pub amount: i32, // target: ±128 (cutoff/resonance/volume), ±64 (pan), ±2400 cents (pitch)
    pub lfo_delay: i32,
    pub lfo_attack: i32,
    pub lfo_amount: i32,
    pub lfo_speed: i32,
    pub lfo_shape: i32,
    pub raw: [u8; 68], // the record as FL wrote it (first 68 bytes)
    pub raw_size: i32,
}

impl Default for Envelope {
    fn default() -> Self {
        Self {
            present: false,
            enabled: false,
            flags: 0,
            delay: 100,
            attack: 20000,
            hold: 20000,
            decay: 30000,
            sustain: 128,
            release: 20000,
            amount: 0,
            lfo_delay: 100,
            lfo_attack: 20000,
            lfo_amount: 0,
            lfo_speed: 32950,
            lfo_shape: 0,
            raw: [0; 68],
            raw_size: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Tracking {
    pub present: bool,
    pub mid: i32,
    pub pan: i32,
    pub mod_x: i32,
    pub mod_y: i32,
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub index: i32,
    pub channel_type: ChannelType,
    pub name: String,
    pub plugin_name: String,
    pub sample_path: String,
    pub mixer_track: i32,
    pub enabled: bool,
    pub automation: Vec<AutomationPoint>,
    pub automation_lfo: AutomationLfo,

    pub colour: u32,
    pub filter_group: i32,
    pub has_levels: bool,
    pub pan: i32,
    pub volume: i32,
    pub pitch_cents: i32,
    pub mod_x: i32,
    pub mod_y: i32,
    pub filter_type: i32,
    pub has_level_adjust: bool,
    pub pan_adj: i32,
    pub vol_adj: i32,
    pub adj_unknown: i32,
    pub mod_x_adj: i32,
    pub mod_y_adj: i32,

    pub plugin_state: Vec<u8>,
    pub wrapper_flags: i32,

    pub layer_children: Vec<i32>,
    pub layer_flags: i32,
    pub layer_fade: i32,
    pub key_region_low: i32,
    pub key_region_high: i32,

    pub swing_mix: i32,
    pub cut_group: i32,
    pub cut_by: i32,
    pub root_note: i32,
    pub fine_tune: i32,
    pub max_voices: i32,
    pub slide_time: i32,
    pub mono_flag: bool,
    pub porta_flag: bool,

    pub envelopes: [Envelope; 5],
    pub envelope_count: i32,

    pub time_shift: i32,
    pub echo_feedback: i32,
    pub echo_pan: i32,
    pub echo_pitch: i32,
    pub echoes: i32,
    pub echo_time: i32,
    pub echo_mod_x: i32,
    pub echo_mod_y: i32,
    pub tracking: [Tracking; 2],
    pub tracking_count: i32,
    pub delay_flags: i32,
    pub main_pitch: bool,
    pub add_to_key: bool,
    pub arp_slide: bool,
    pub full_porta: bool,
    pub arp_direction: i32,
    pub arp_range: i32,
    pub arp_chord: i32,
    pub arp_time: i32,
    pub arp_gate: i32,
    pub arp_repeat: i32,
    pub time_gate: i32,
    pub pitch_range: i32,

    pub stretch_time_raw: u32,
    pub stretch_pitch: i32,
    pub stretch_mul: i32,
    pub stretch_mode: i32,
    pub stretch_time: f32,
    pub sample_start: f64,
    pub sample_end: f64,
    pub start_offset: f64,

    pub fx_flags: i32,
    pub fade_in: i32,
    pub fade_out: i32,
    pub remove_dc: bool,
    pub normalize: bool,
    pub reverse_polarity: bool,
    pub declick_mode: i32,
    pub crossfade: i32,
    pub trim: i32,
    pub sample_flags: i32,
    pub loop_points_old: bool,
    pub ping_pong: bool,
    pub loop_start: i64,
    pub loop_end: i64,
    pub boost: i32,
    pub eq: i32,
    pub ring_mix: i32,
    pub ring_freq: i32,
    pub stereo_delay: i32,
    pub cutoff: i32,
    pub resonance: i32,
    pub reverb: i32,
    pub reverb_type: i32,
    pub pogo: i32,
    pub solo_lock: bool,
    pub ghost_shown: bool,
    pub icon: i32,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            index: 0,
            channel_type: ChannelType::Unknown,
            name: String::new(),
            plugin_name: String::new(),
            sample_path: String::new(),
            mixer_track: -1,
            enabled: true,
            automation: Vec::new(),
            automation_lfo: AutomationLfo::default(),
            colour: 0,
            filter_group: -1,
            has_levels: false,
            pan: 6400,
            volume: 10000,
            pitch_cents: 0,
            mod_x: 256,
            mod_y: 0,
            filter_type: 0,
            has_level_adjust: false,
            pan_adj: 0,
            vol_adj: 12800,
            adj_unknown: 0,
            mod_x_adj: 0,
            mod_y_adj: 0,
            plugin_state: Vec::new(),
            wrapper_flags: -1,
            layer_children: Vec::new(),
            layer_flags: 0,
            layer_fade: 0,
            key_region_low: 0,
            key_region_high: 256,
            swing_mix: 128,
            cut_group: 0,
            cut_by: 0,
            root_note: -1,
            fine_tune: 0,
            max_voices: 0,
            slide_time: 820,
            mono_flag: false,
            porta_flag: false,
            envelopes: std::array::from_fn(|_| Envelope::default()),
            envelope_count: 0,
            time_shift: 0,
            echo_feedback: 0,
            echo_pan: 6400,
            echo_pitch: 0,
            echoes: 4,
            echo_time: 144,
            echo_mod_x: 128,
            echo_mod_y: 128,
            tracking: [Tracking::default(); 2],
            tracking_count: 0,
            delay_flags: 0,
            main_pitch: true,
            add_to_key: false,
            arp_slide: false,
            full_porta: true,
            arp_direction: 0,
            arp_range: 1,
            arp_chord: -1,
            arp_time: 1024,
            arp_gate: 48,
            arp_repeat: 1,
            time_gate: 1447,
            pitch_range: 2,
            stretch_time_raw: 0,
            stretch_pitch: 0,
            stretch_mul: 0,
            stretch_mode: 0,
            stretch_time: 0.0,
            sample_start: 0.0,
            sample_end: 1.0,
            start_offset: 0.0,
            fx_flags: 0,
            fade_in: 0,
            fade_out: 0,
            remove_dc: false,
            normalize: false,
            reverse_polarity: false,
            declick_mode: 0,
            crossfade: 0,
            trim: 0,
            sample_flags: -1,
            loop_points_old: false,
            ping_pong: false,
            loop_start: -1,
            loop_end: -1,
            boost: 0,
            eq: 128,
            ring_mix: 0,
            ring_freq: 128,
            stereo_delay: 2048,
            cutoff: 1024,
            resonance: 0,
            reverb: 0,
            reverb_type: 1,
            pogo: 256,
            solo_lock: false,
            ghost_shown: true,
            icon: 0,
        }
    }
}

impl Channel {
    pub fn use_loop_points(&self) -> bool {
        if self.sample_flags >= 0 { (self.sample_flags & 8) != 0 } else { self.loop_points_old }
    }

    /// Seconds for an envelope time value. With sync (flags & 1), in beats.
    pub fn envelope_time(v: i32) -> f64 {
        if v < 101 { 0.0 } else { 0.064 * (1000.0f64.powf(v as f64 / 65536.0) - 1.0) }
    }
}

/// Address of an automatable parameter (FL's controlID), already in the current format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControlId {
    pub raw: u32,
}

impl ControlId {
    pub fn new(raw: u32) -> Self {
        Self { raw }
    }
    pub fn is_channel(&self) -> bool {
        self.raw < 0x1000_0000
    }
    pub fn is_mixer(&self) -> bool {
        self.raw >= 0x7000_0000
    }
    pub fn channel(&self) -> i32 {
        (self.raw >> 16) as i32
    }
    pub fn track(&self) -> i32 {
        ((self.raw - 0x7000_0000) >> 22) as i32
    }
    pub fn slot(&self) -> i32 {
        ((self.raw >> 16) & 0x3F) as i32
    }
    pub fn param(&self) -> i32 {
        (self.raw & 0xFFFF) as i32
    }

    pub const MIXER_VOLUME: i32 = 0x1FC0;
    pub const MIXER_PAN: i32 = 0x1FC1;
    pub const MIXER_STEREO: i32 = 0x1FC2;
    pub const MIXER_EQ_BASE: i32 = 0x1FD0;
    pub const MIXER_SEND_BASE: i32 = 0x2000;
    pub const PLUGIN_PARAM_BASE: i32 = 0x8000;
    pub const MAIN_VOLUME: u32 = 0x4000_0000;
    pub const TEMPO: u32 = 0x4000_0005;

    pub fn is_tempo(&self) -> bool {
        self.raw == Self::TEMPO
    }
}

/// Stored value of a parameter (event 0xE1).
#[derive(Clone, Copy, Debug, Default)]
pub struct ControlValue {
    pub id: ControlId,
    pub value: i32,
}

/// A pattern event (event 0xDF, 12 B records {u32 tick, u32 controlID, i32 value}).
#[derive(Clone, Copy, Debug, Default)]
pub struct ControlEvent {
    pub tick: u32,
    pub id: ControlId,
    pub value: i32,
}

/// Links an automation clip (channel) to a parameter (event 0xE3).
#[derive(Clone, Debug, Default)]
pub struct AutomationLink {
    pub channel: i32,
    pub target: ControlId,
    pub formula: String, // "" = FL's default "Input"
}

/// Links a controller's output to a parameter.
#[derive(Clone, Copy, Debug, Default)]
pub struct ControllerLink {
    pub source: ControlId,
    pub target: ControlId,
}

#[derive(Clone, Copy, Debug)]
pub struct Note {
    pub position: u32,
    pub length: u32,
    pub channel: u16,
    pub key: u16,
    pub flags: u16,
    pub group: u16,
    pub fine_pitch: u8,
    pub release: u8,
    pub pan: u8,
    pub velocity: u8,
    pub mod_x: u8,
    pub mod_y: u8,
    pub extra: u8,
    pub repeats: u8,
}

impl Default for Note {
    fn default() -> Self {
        Self {
            position: 0,
            length: 0,
            channel: 0,
            key: 60,
            flags: 0,
            group: 0,
            fine_pitch: 120,
            release: 64,
            pan: 64,
            velocity: 100,
            mod_x: 128,
            mod_y: 128,
            extra: 0,
            repeats: 0,
        }
    }
}

impl Note {
    pub fn muted(&self) -> bool {
        (self.extra & 0x20) != 0
    }
    pub fn porta(&self) -> bool {
        (self.extra & 0x10) != 0
    }
    pub fn slide(&self) -> bool {
        (self.flags & 0xF) == 8
    }
}

#[derive(Clone, Debug)]
pub struct TimeMarker {
    pub position: u32,
    pub marker_type: i32,
    pub numerator: i32,
    pub denominator: i32,
    pub name: String,
    pub key_root: i32,
    pub key_scale: i32,
    pub key_mask: i32,
}

impl Default for TimeMarker {
    fn default() -> Self {
        Self {
            position: 0,
            marker_type: 0,
            numerator: 4,
            denominator: 4,
            name: String::new(),
            key_root: 0,
            key_scale: -1,
            key_mask: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Pattern {
    pub index: i32,
    pub name: String,
    pub colour: Option<u32>,
    pub notes: Vec<Note>,
    pub control_events: Vec<ControlEvent>,
    pub loop_on: bool,
    pub loop_mode: i32,
    pub channel_loops: Vec<(i32, i32)>,
    pub markers: Vec<TimeMarker>,
    pub fixed_length: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaylistItemKind {
    Pattern,
    ChannelClip,
}

#[derive(Clone, Debug)]
pub struct PlaylistItem {
    pub position: u32,
    pub length: u32,
    pub track: i32,
    pub kind: PlaylistItemKind,
    pub index: i32,
    pub flags: u16,
    pub pattern_start_tick: i32,
    pub pattern_end_tick: i32,
    pub start_offset: f32,
    pub end_offset: f32,
    pub fade_in_ms: f32,
    pub fade_out_ms: f32,
    pub fade_in_tension: f32,
    pub fade_out_tension: f32,
    pub fade_flags: u32,
    pub gain: f32,
    pub pitch: f32,
    pub reversed: bool,
    pub stretch: f64,
    pub ghosts_hidden: bool,
}

impl PlaylistItem {
    pub const MUTED_FLAG: u16 = 0x2000;
    pub const DEFAULT_FLAGS: u16 = 0x40;
    pub fn muted(&self) -> bool {
        (self.flags & Self::MUTED_FLAG) != 0
    }
}

impl Default for PlaylistItem {
    fn default() -> Self {
        Self {
            position: 0,
            length: 0,
            track: 0,
            kind: PlaylistItemKind::Pattern,
            index: 0,
            flags: 0,
            pattern_start_tick: -1,
            pattern_end_tick: -1,
            start_offset: 0.0,
            end_offset: 0.0,
            fade_in_ms: 0.0,
            fade_out_ms: 0.0,
            fade_in_tension: 0.0,
            fade_out_tension: 0.0,
            fade_flags: 0,
            gain: 1.0,
            pitch: 0.0,
            reversed: false,
            stretch: 1.0,
            ghosts_hidden: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlaylistTrackInfo {
    pub index: i32,
    pub name: String,
    pub enabled: bool,
    pub colour: u32,
    pub height_scale: f32,
    pub grouped: bool,
    pub expanded: bool,
    pub locked_height: i32,
    pub locked_to_content: bool,
    pub mode: i32,
    pub mixer_track: i32,
    pub channel: i32,
    pub icon: i32,
    pub motion: i32,
    pub press: i32,
    pub trigger_sync: i32,
    pub position_sync: i32,
    pub queue: bool,
    pub tolerant: bool,
}

impl Default for PlaylistTrackInfo {
    fn default() -> Self {
        Self {
            index: 0,
            name: String::new(),
            enabled: true,
            colour: 0x485156,
            height_scale: 1.0,
            grouped: false,
            expanded: true,
            locked_height: -1,
            locked_to_content: false,
            mode: 0,
            mixer_track: -1,
            channel: -1,
            icon: 0,
            motion: 0,
            press: 0,
            trigger_sync: 5,
            position_sync: 0,
            queue: false,
            tolerant: true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Arrangement {
    pub index: i32,
    pub name: String,
    pub items: Vec<PlaylistItem>,
    pub tracks: Vec<PlaylistTrackInfo>,
    pub markers: Vec<TimeMarker>,
    pub row_zoom: i32, // -1 = not in the file
}

impl Arrangement {
    pub fn new() -> Self {
        Self { row_zoom: -1, ..Default::default() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MixerSlot {
    pub index: i32,
    pub plugin: String,
    pub state: Vec<u8>,
    pub wrapper_flags: i32,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct MixerInsert {
    pub index: i32,
    pub name: String,
    pub flags: u32,
    pub colour: u32,
    pub routes: Vec<i32>,
    pub has_routes: bool,
    pub output: i32,
    pub input: i32,
    pub latency_ms: f32,
    pub latency_bypass: i32,
    pub record_source: i32,
    pub monitor: i32,
    pub icon: i32,
    pub colour_set: i32,
    pub slots: Vec<MixerSlot>,
}

impl Default for MixerInsert {
    fn default() -> Self {
        Self {
            index: 0,
            name: String::new(),
            flags: 0x4C,
            colour: 0,
            routes: Vec::new(),
            has_routes: false,
            output: -2,
            input: -1,
            latency_ms: 0.0,
            latency_bypass: 0,
            record_source: -1,
            monitor: -1,
            icon: 0,
            colour_set: -1,
            slots: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub header: Header,
    pub version: String,
    pub version_number: u32,
    pub tempo: f64,
    pub beats_per_bar: i32,
    pub beat_unit: i32,
    pub swing: i32,
    pub current_pattern: i32,
    pub song_mode: i32,
    pub show_info: bool,
    pub current_arrangement: i32,
    pub main_pitch: i32,
    pub play_truncated_notes: bool,
    pub auto_pdc: bool,
    pub compensate_automations: bool,
    pub time_signature_mode: bool,
    pub mixer_track_count: i32,
    pub scale_highlight: i32,
    pub scale_root: i32,
    pub has_scale_highlight: bool,
    pub data_folder: String,
    pub fast_declick: bool,
    pub created_days: f64,
    pub work_days: f64,
    pub performance_mode: bool,
    pub trial_saved: bool,
    pub pan_law: i32,
    pub flags_a9: u32,
    pub auto_crossfades: bool,
    pub title: String,
    pub artist: String,
    pub genre: String,
    pub url: String,
    pub comments: String,

    pub channels: Vec<Channel>,
    pub filter_groups: Vec<String>,
    pub patterns: Vec<Pattern>,
    pub arrangements: Vec<Arrangement>,
    pub mixer: Vec<MixerInsert>,
    pub controls: Vec<ControlValue>,
    pub init_controls: Vec<ControlEvent>,
    pub automation_links: Vec<AutomationLink>,
    pub controller_links: Vec<ControllerLink>,
    pub warnings: Vec<String>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            header: Header::default(),
            version: String::new(),
            version_number: 0,
            tempo: 140.0,
            beats_per_bar: 4,
            beat_unit: 4,
            swing: 0,
            current_pattern: 0,
            song_mode: -1,
            show_info: false,
            current_arrangement: -1,
            main_pitch: 0,
            play_truncated_notes: false,
            auto_pdc: true,
            compensate_automations: true,
            time_signature_mode: false,
            mixer_track_count: 0,
            scale_highlight: -1,
            scale_root: 0,
            has_scale_highlight: false,
            data_folder: String::new(),
            fast_declick: false,
            created_days: 0.0,
            work_days: 0.0,
            performance_mode: false,
            trial_saved: false,
            pan_law: 0,
            flags_a9: 0,
            auto_crossfades: false,
            title: String::new(),
            artist: String::new(),
            genre: String::new(),
            url: String::new(),
            comments: String::new(),
            channels: Vec::new(),
            filter_groups: Vec::new(),
            patterns: Vec::new(),
            arrangements: Vec::new(),
            mixer: Vec::new(),
            controls: Vec::new(),
            init_controls: Vec::new(),
            automation_links: Vec::new(),
            controller_links: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

impl Project {
    pub fn find_pattern(&self, index: i32) -> Option<&Pattern> {
        self.patterns.iter().find(|p| p.index == index)
    }
    pub fn find_channel(&self, index: i32) -> Option<&Channel> {
        self.channels.iter().find(|c| c.index == index)
    }
}

pub fn parse_version_number(text: &str) -> u32 {
    let mut parts = [0u32; 3];
    let mut part = 0usize;
    for c in text.chars() {
        if c == '.' {
            part += 1;
            if part == 3 {
                break;
            }
        } else if c.is_ascii_digit() {
            parts[part] = parts[part] * 10 + (c as u32 - '0' as u32);
        } else {
            break;
        }
    }
    version(parts[0], parts[1], parts[2])
}

pub fn normalize_control_id(raw: u32) -> ControlId {
    let mut raw = raw;
    // before 24.2.99 the mixer class was 0x2... (FL adds 0x50000000 on load) and the sends were at 0x1F40 + destination.
    if (raw >> 28) == 2 || (raw >> 28) == 3 {
        raw = raw.wrapping_add(0x5000_0000);
        let p = raw & 0xFFFF;
        if (0x1F40..0x1FC0).contains(&p) {
            raw = (raw & 0xFFFF_0000) | (ControlId::MIXER_SEND_BASE + (p - 0x1F40) as i32) as u32;
        }
    }
    ControlId::new(raw)
}

pub fn playlist_record_size(version_number: u32, payload_size: usize, flags_a9: u32) -> usize {
    // before 20.99.1 the record is 32 B; after it the file flags (0xA9) choose the layout:
    // bit 1 off -> 60 B, bit 1 on and bit 3 off -> 80 B, bits 1 and 3 on -> 88 B.
    let mut preferred = 32usize;
    if version_number >= version(20, 99, 1) {
        if flags_a9 & 2 != 0 {
            preferred = if flags_a9 & 8 != 0 { 88 } else { 80 };
        } else if flags_a9 != 0 {
            preferred = 60;
        } else {
            preferred = if version_number < version(24, 2, 99) { 60 } else { 80 };
        }
    }
    if payload_size % preferred == 0 {
        return preferred;
    }
    for size in [88usize, 80, 60, 32] {
        if payload_size % size == 0 {
            return size;
        }
    }
    0
}

pub fn read_saved_version(head: &[u8]) -> String {
    let u32_at = |at: usize| -> u32 {
        head[at] as u32 | (head[at + 1] as u32) << 8 | (head[at + 2] as u32) << 16 | (head[at + 3] as u32) << 24
    };
    if head.len() < 22 || &head[0..4] != b"FLhd" {
        return String::new();
    }
    let mut p = 8 + u32_at(4) as usize;
    if p + 8 > head.len() || &head[p..p + 4] != b"FLdt" {
        return String::new();
    }
    p += 8;
    for _ in 0..64 {
        if p >= head.len() {
            break;
        }
        let id = head[p];
        p += 1;
        if id < 0x40 {
            p += 1;
        } else if id < 0x80 {
            p += 2;
        } else if id < 0xC0 {
            p += 4;
        } else {
            let mut n = 0usize;
            let mut shift = 0;
            while p < head.len() && shift < 35 {
                let b = head[p];
                p += 1;
                n |= ((b & 0x7F) as usize) << shift;
                shift += 7;
                if b & 0x80 == 0 {
                    break;
                }
            }
            if p + n > head.len() {
                return String::new();
            }
            if id == 0xC7 {
                let mut v = String::new();
                for i in 0..n {
                    if head[p + i] == 0 {
                        break;
                    }
                    v.push(head[p + i] as char);
                }
                return v;
            }
            p += n;
        }
    }
    String::new()
}

fn append_utf8(out: &mut String, cp: u32) {
    if let Some(c) = char::from_u32(cp) {
        out.push(c);
    }
}

fn decode_utf16(s: &[u8]) -> String {
    let mut out = String::with_capacity(s.len() / 2);
    let mut i = 0usize;
    while i + 1 < s.len() {
        let mut cp = rd_u16(s, i) as u32;
        if cp == 0 {
            break;
        }
        if (0xD800..0xDC00).contains(&cp) && i + 3 < s.len() {
            let low = rd_u16(s, i + 2) as u32;
            if (0xDC00..0xE000).contains(&low) {
                cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                i += 2;
            }
        }
        append_utf8(&mut out, cp);
        i += 2;
    }
    out
}

fn decode_ansi(s: &[u8]) -> String {
    let mut out = String::new();
    for &b in s {
        if b == 0 {
            break;
        }
        append_utf8(&mut out, b as u32); // treat as Latin-1
    }
    out
}

fn find_or_add<T: Indexed>(items: &mut Vec<T>, index: i32) -> &mut T {
    let pos = match items.iter().position(|item| item.index() == index) {
        Some(p) => p,
        None => {
            items.push(T::new_with_index(index));
            items.len() - 1
        }
    };
    &mut items[pos]
}

trait Indexed {
    fn index(&self) -> i32;
    fn new_with_index(index: i32) -> Self;
}

impl Indexed for Channel {
    fn index(&self) -> i32 {
        self.index
    }
    fn new_with_index(index: i32) -> Self {
        Self { index, ..Default::default() }
    }
}
impl Indexed for Pattern {
    fn index(&self) -> i32 {
        self.index
    }
    fn new_with_index(index: i32) -> Self {
        Self { index, loop_mode: 1, ..Default::default() }
    }
}
impl Indexed for Arrangement {
    fn index(&self) -> i32 {
        self.index
    }
    fn new_with_index(index: i32) -> Self {
        Self { index, row_zoom: -1, ..Default::default() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileKind {
    Project,
    ChannelPreset,
    MixerPreset,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Global,
    Channel,
    Arrangement,
    Mixer,
}

// FL 11 and older: the step sequencer's steps are per-channel, per-pattern step grids. Rows in FL's order.
struct OldStepGrids {
    grids: BTreeMap<(i32, i32), Vec<u8>>,
}

impl OldStepGrids {
    const ROWS: usize = 10;
    const STEPS: usize = 2048;
    const DEFAULTS: [u8; 10] = [64, 100, 64, 128, 128, 120, 0, 0, 60, 0];
    // row indices
    const PAN: usize = 0;
    const VELOCITY: usize = 1;
    const MOD_X: usize = 3;
    const MOD_Y: usize = 4;
    const FINE_PITCH: usize = 5;
    const SHIFT: usize = 7;
    const KEY: usize = 8;
    const ON: usize = 9;

    fn new() -> Self {
        Self { grids: BTreeMap::new() }
    }

    fn grid(&mut self, pattern: i32, channel: i32) -> &mut Vec<u8> {
        let g = self.grids.entry((pattern, channel)).or_default();
        if g.is_empty() {
            g.resize(Self::ROWS * Self::STEPS, 0);
            for r in 0..Self::ROWS {
                g[r * Self::STEPS..(r + 1) * Self::STEPS].fill(Self::DEFAULTS[r]);
            }
        }
        g
    }

    // a value equal to the row's default does not create a grid
    fn set(&mut self, pattern: i32, channel: i32, row: usize, step: usize, value: i32) {
        let exists = self.grids.contains_key(&(pattern, channel));
        if !exists && value as u8 == Self::DEFAULTS[row] {
            return;
        }
        self.grid(pattern, channel)[row * Self::STEPS + step] = value as u8;
    }
}

fn parse_events(file: &[u8], kind: FileKind) -> Result<Project, Error> {
    let channel_preset = kind == FileKind::ChannelPreset;
    let mixer_preset = kind == FileKind::MixerPreset;
    let mut reader = EventReader::new(file)?;
    let mut project = Project::default();
    project.header = reader.header();

    if project.header.format != 0 && kind == FileKind::Project {
        project.warnings.push(format!("format {} is not a project", project.header.format));
    }

    // Events are contextual: a NewChannel/NewPattern/Arrangement determines who the following events belong to,
    // until the next selector.
    let mut section = Section::Global;
    let mut current_channel: i32 = -1;
    let mut current_pattern: i32 = -1;
    let mut current_arrangement: i32 = -1;
    let mut in_pattern = false;
    // the list the last 0x94 marker was written to (C++'s lastMarkers pointer)
    let mut marker_target: Option<MarkerTarget> = None;

    if channel_preset {
        section = Section::Channel;
        current_channel = 0;
    }
    let mut preset_source_track = -1;
    let mut preset_has_name = false;
    if mixer_preset {
        section = Section::Mixer;
        project.mixer.resize(2, MixerInsert::default());
        project.mixer[1].index = 1;
    }
    let mut has_fine_tempo = false;
    let mut has_time_signature = false;
    let mut take_denominator = false;
    let mut pending_insert_name = String::new();
    let mut pending_slot_plugin = String::new();
    let mut pending_slot_name = String::new();
    let mut pending_slot_state: Vec<u8> = Vec::new();
    let mut pending_slot_index: i32 = -1;
    let mut pending_slot_flags: i32 = -1;
    let mut pending_insert_colour: u32 = 0;
    let mut pending_insert_icon: i32 = 0;
    let mut pending_insert_colour_set: i32 = -1;

    let mut old_steps = OldStepGrids::new();
    let mut step_pattern: i32 = -1;
    let mut in_marker_tail = false;
    let mut formula_link: i32 = -1;

    // helpers that need project.version_number
    macro_rules! text_of {
        ($e:expr) => {
            if project.version_number > version(11, 5, 4) { decode_utf16($e.data) } else { decode_ansi($e.data) }
        };
    }

    // closeOldSlot
    macro_rules! close_old_slot {
        () => {
            if pending_slot_index >= 0 && !pending_slot_plugin.is_empty() && !project.mixer.is_empty() {
                project.mixer.last_mut().unwrap().slots.push(MixerSlot {
                    index: pending_slot_index,
                    plugin: std::mem::take(&mut pending_slot_plugin),
                    state: std::mem::take(&mut pending_slot_state),
                    wrapper_flags: pending_slot_flags,
                    name: std::mem::take(&mut pending_slot_name),
                });
            }
            if pending_slot_index >= 0 {
                pending_slot_plugin.clear();
                pending_slot_name.clear();
                pending_slot_state.clear();
            }
            pending_slot_index = -1;
            pending_slot_flags = -1;
        };
    }

    let mut e;
    loop {
        match reader.next()? {
            Some(ev) => e = ev,
            None => break,
        }
        let link_before = formula_link;
        formula_link = -1;
        if in_marker_tail
            && e.id != 0x21
            && e.id != 0x22
            && e.id != 0xCD
            && e.id != 0x2E
            && e.id != 0x2D
            && e.id != 0xA8
            && e.id != 0x65
        {
            in_marker_tail = false;
        }
        if in_marker_tail && e.id == 0x2D {
            continue;
        }
        let _ = link_before;

        match e.id {
            0xC7 => {
                project.version = decode_ansi(e.data);
                project.version_number = parse_version_number(&project.version);
            }
            0x1F => project.performance_mode = e.value != 0,
            0x1C => project.trial_saved = e.value == 0,
            0x9C => {
                project.tempo = e.value as f64 / 1000.0;
                has_fine_tempo = true;
            }
            0x0B => project.swing = e.value as i32,
            0x43 => {
                if section == Section::Global {
                    project.current_pattern = if (1..=999).contains(&e.value) { e.value as i32 } else { 1 };
                }
            }
            0x09 => {
                if section == Section::Global {
                    project.song_mode = if e.value == 1 { 1 } else { 0 };
                }
            }
            0x0A => {
                if section == Section::Global {
                    project.show_info = e.value == 1;
                }
            }
            0x64 => project.current_arrangement = e.value as i32,
            0xED => {
                if section == Section::Global && e.data.len() >= 16 {
                    let created = rd_f64(e.data, 0);
                    let work = rd_f64(e.data, 8);
                    project.created_days = if created.is_finite() { created } else { 0.0 };
                    project.work_days = if work.is_finite() && work > 0.0 { work } else { 0.0 };
                }
            }
            0x1E => {
                if section == Section::Global {
                    project.play_truncated_notes = e.value > 0;
                }
            }
            0x50 => {
                if section == Section::Global {
                    project.main_pitch = (e.value as u16) as i16 as i32;
                }
            }
            0x28 => project.fast_declick = e.value > 0,
            0x9B => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).icon = e.value as i32;
                }
            }
            0x1D => project.auto_pdc = e.value > 0,
            0x27 => project.compensate_automations = e.value > 0,
            0x23 => project.time_signature_mode = e.value == 1,
            0x67 => {
                if (3..=502).contains(&e.value) {
                    project.mixer_track_count = e.value as i32;
                }
            }
            0xF3 => {
                if e.data.len() >= 8 {
                    project.scale_highlight = rd_i32(e.data, 0);
                    project.scale_root = rd_i32(e.data, 4);
                    project.has_scale_highlight = true;
                }
            }
            0xCA => project.data_folder = text_of!(e),
            0xA4 => {
                if current_pattern >= 0 {
                    find_or_add(&mut project.patterns, current_pattern).fixed_length = e.value;
                }
            }
            0x46 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).fx_flags = e.value as i32;
                }
            }
            0x4C => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).fade_in = e.value as i32;
                }
            }
            0x4B => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).fade_out = e.value as i32;
                }
            }
            0x4A => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).boost = e.value as i32;
                }
            }
            0x45 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).eq = e.value as i32;
                }
            }
            0x83 => {
                if section == Section::Channel {
                    let c = find_or_add(&mut project.channels, current_channel);
                    c.ring_mix = (e.value & 0xffff) as i32;
                    c.ring_freq = ((e.value >> 16) & 0xffff) as i32;
                }
            }
            0x55 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).stereo_delay = e.value as i32;
                }
            }
            0x47 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).cutoff = e.value as i32;
                }
            }
            0x53 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).resonance = e.value as i32;
                }
            }
            0x8B => {
                if section == Section::Channel {
                    let c = find_or_add(&mut project.channels, current_channel);
                    c.reverb = (e.value & 0xffff) as i32;
                    c.reverb_type = ((e.value >> 16) & 0xffff) as i32;
                }
            }
            0x56 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).pogo = e.value as i32;
                }
            }
            0x20 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).solo_lock = e.value != 0;
                }
            }
            0x32 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).ghost_shown = e.value != 0;
                }
            }
            0x8F => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).sample_flags = e.value as i32;
                }
            }
            0x13 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).loop_points_old = true;
                }
            }
            0x14 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).ping_pong = e.value != 0;
                }
            }
            0xFB => {
                if section == Section::Channel && e.data.len() >= 20 && rd_i32(e.data, 0) == 2 {
                    let a = rd_i64(e.data, 4);
                    let b = rd_i64(e.data, 12);
                    if a >= 0 && b >= a && b != i64::MAX {
                        let c = find_or_add(&mut project.channels, current_channel);
                        c.loop_start = a;
                        c.loop_end = b;
                    }
                }
            }
            0x17 => project.pan_law = e.value as i32,
            0xA9 => project.flags_a9 = e.value,
            0x2C => {
                if section == Section::Global {
                    project.auto_crossfades = e.value != 0;
                }
            }
            0x61 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).swing_mix = e.value as i32;
                }
            }
            0x5E => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).layer_children.push(e.value as i32);
                }
            }
            0x90 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).layer_flags = e.value as i32;
                }
            }
            0x59 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).time_shift = e.value as i32;
                }
            }
            0x8A => {
                if section == Section::Channel {
                    let c = find_or_add(&mut project.channels, current_channel);
                    c.echo_mod_x = (e.value & 0xFFFF) as i32;
                    c.echo_mod_y = ((e.value >> 16) & 0xFFFF) as i32;
                }
            }
            0xD1 => {
                if section == Section::Channel && e.data.len() >= 20 {
                    let c = find_or_add(&mut project.channels, current_channel);
                    c.echo_feedback = rd_i32(e.data, 0);
                    c.echo_pan = rd_i32(e.data, 4);
                    c.echo_pitch = rd_i32(e.data, 8);
                    c.echoes = rd_i32(e.data, 12);
                    c.echo_time = rd_i32(e.data, 16);
                }
            }
            0xE4 => {
                if section == Section::Channel && e.data.len() >= 16 {
                    let c = find_or_add(&mut project.channels, current_channel);
                    if c.tracking_count < 2 {
                        let idx = c.tracking_count as usize;
                        let t = &mut c.tracking[idx];
                        t.present = true;
                        t.mid = rd_i32(e.data, 0);
                        t.pan = rd_i32(e.data, 4);
                        t.mod_x = rd_i32(e.data, 8);
                        t.mod_y = rd_i32(e.data, 12);
                        c.tracking_count += 1;
                    }
                }
            }
            0x84 => {
                if section == Section::Channel {
                    let c = find_or_add(&mut project.channels, current_channel);
                    c.cut_group = (e.value & 0xFFFF) as i32;
                    c.cut_by = (e.value >> 16) as i32;
                }
            }
            0x87 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).root_note = e.value as i32;
                }
            }
            0x8E => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).fine_tune = e.value as i32;
                }
            }
            0xDD => {
                if section == Section::Channel && e.data.len() >= 4 {
                    let c = find_or_add(&mut project.channels, current_channel);
                    c.max_voices = rd_i32(e.data, 0);
                    if e.data.len() >= 9 {
                        c.slide_time = rd_i32(e.data, 4);
                        c.mono_flag = (e.data[8] & 1) != 0;
                        c.porta_flag = (e.data[8] & 2) != 0;
                    }
                }
            }
            0xDA => {
                if section == Section::Channel && e.data.len() >= 32 {
                    let c = find_or_add(&mut project.channels, current_channel);
                    if c.envelope_count < 5 {
                        let env = &mut c.envelopes[c.envelope_count as usize];
                        env.present = true;
                        env.flags = rd_i32(e.data, 0);
                        env.enabled = rd_i32(e.data, 4) != 0;
                        env.delay = rd_i32(e.data, 8);
                        env.attack = rd_i32(e.data, 12);
                        env.hold = rd_i32(e.data, 16);
                        env.decay = rd_i32(e.data, 20);
                        env.sustain = rd_i32(e.data, 24);
                        env.release = rd_i32(e.data, 28);
                        env.raw_size = e.data.len().min(68) as i32;
                        env.raw[..env.raw_size as usize].copy_from_slice(&e.data[..env.raw_size as usize]);
                        if e.data.len() >= 36 {
                            env.amount = rd_i32(e.data, 32);
                        }
                        if e.data.len() >= 0x38 {
                            env.lfo_delay = rd_i32(e.data, 0x24);
                            env.lfo_attack = rd_i32(e.data, 0x28);
                            env.lfo_amount = rd_i32(e.data, 0x2C);
                            env.lfo_speed = rd_i32(e.data, 0x30);
                            env.lfo_shape = rd_i32(e.data, 0x34);
                        }
                    }
                    c.envelope_count += 1;
                }
            }
            0xD7 => {
                if section == Section::Channel && e.data.len() >= 0x70 {
                    let c = find_or_add(&mut project.channels, current_channel);
                    c.delay_flags = e.data[10] as i32;
                    c.main_pitch = e.data[11] != 0;
                    c.arp_direction = rd_i32(e.data, 40);
                    c.arp_range = rd_i32(e.data, 44);
                    c.arp_chord = rd_i32(e.data, 48);
                    c.arp_time = rd_i32(e.data, 52);
                    c.arp_gate = rd_i32(e.data, 56);
                    c.arp_slide = e.data[60] != 0;
                    c.full_porta = e.data[62] != 0;
                    c.add_to_key = e.data[63] != 0;
                    c.time_gate = rd_u16(e.data, 64) as i32;
                    c.key_region_low = rd_i32(e.data, 0x44);
                    c.key_region_high = rd_i32(e.data, 0x48);
                    c.layer_fade = rd_i32(e.data, 0x4C);
                    c.arp_repeat = rd_i32(e.data, 92);
                    if e.data.len() >= 116 {
                        c.pitch_range = rd_i32(e.data, 112);
                    }
                    c.stretch_time_raw = rd_u32(e.data, 0x60);
                    c.stretch_pitch = rd_i32(e.data, 0x64);
                    c.stretch_mul = rd_i32(e.data, 0x68);
                    c.stretch_mode = rd_i32(e.data, 0x6C);
                    c.remove_dc = e.data[0x09] != 0;
                    if e.data.len() >= 0x5C {
                        c.normalize = e.data[0x50] != 0;
                        c.reverse_polarity = e.data[0x51] != 0;
                        c.declick_mode = e.data[0x53] as i32;
                        c.crossfade = rd_i32(e.data, 0x54);
                        c.trim = rd_i32(e.data, 0x58);
                    }
                    if e.data.len() >= 0x98 {
                        c.sample_start = rd_f64(e.data, 0x80);
                        c.sample_end = rd_f64(e.data, 0x88);
                        c.start_offset = rd_f64(e.data, 0x90);
                    }
                }
            }
            0x11 => {
                if !has_time_signature && (1..=32).contains(&e.value) {
                    project.beats_per_bar = e.value as i32;
                    has_time_signature = true;
                    take_denominator = true;
                }
            }
            0x12 => {
                if take_denominator && (1..=16).contains(&e.value) {
                    project.beat_unit = e.value as i32;
                }
                take_denominator = false;
            }
            0x42 => {
                if !has_fine_tempo {
                    project.tempo = e.value as f64;
                }
            }
            0xC2 => project.title = text_of!(e),
            0xC3 => project.comments = text_of!(e),
            0xCF => project.artist = text_of!(e),
            0xCE => project.genre = text_of!(e),
            0xC5 => project.url = text_of!(e),
            0x41 => {
                step_pattern = e.value.min(999) as i32;
                current_pattern = e.value as i32;
                find_or_add(&mut project.patterns, current_pattern);
                in_pattern = true;
                marker_target = None;
            }
            0x48 | 0x49 | 0x4D | 0x4E | 0x57 | 0x58 | 0x5B | 0x5C => {
                if current_channel < 0 || step_pattern < 0 {
                    continue;
                }
                let step = (e.value & 0xFF) as usize;
                let mut value = (e.value >> 8) as i32;
                let mut row = OldStepGrids::ON;
                match e.id {
                    0x48 => row = OldStepGrids::VELOCITY,
                    0x49 => row = OldStepGrids::PAN,
                    0x4D => row = OldStepGrids::KEY,
                    0x4E => row = OldStepGrids::FINE_PITCH,
                    0x57 => {
                        row = OldStepGrids::MOD_Y;
                        if project.version_number < version(2, 2, 0) {
                            value = (value >> 1) + 0x50;
                        }
                        if project.version_number < version(3, 2, 2) {
                            value = ((((value - 0x50) * 0x80) / 0x50) + 0x80).clamp(0, 0xFF);
                        }
                    }
                    0x58 => row = OldStepGrids::MOD_X,
                    0x5C => {
                        row = OldStepGrids::SHIFT;
                        if project.version_number < version(2, 1, 0) {
                            value = value * 0x30 / 0xFF;
                        }
                    }
                    _ => {}
                }
                old_steps.set(step_pattern, current_channel, row, step, value);
            }
            0x44 => {
                if current_channel >= 0 && step_pattern >= 0 {
                    let g = old_steps.grid(step_pattern, current_channel);
                    for bit in (0..16).rev() {
                        if (e.value >> bit) & 1 != 0 {
                            g[OldStepGrids::ON * OldStepGrids::STEPS + bit as usize] = 1;
                        }
                    }
                }
            }
            0xC1 => {
                if current_pattern >= 0 {
                    let t = text_of!(e);
                    find_or_add(&mut project.patterns, current_pattern).name = t;
                }
            }
            0x1A => {
                if current_pattern >= 0 {
                    find_or_add(&mut project.patterns, current_pattern).loop_on = e.value != 0;
                }
            }
            0xA2 => {
                if current_pattern >= 0 && (1..=3).contains(&e.value) {
                    find_or_add(&mut project.patterns, current_pattern).loop_mode = e.value as i32;
                }
            }
            0xA0 => {
                if current_pattern >= 0 {
                    find_or_add(&mut project.patterns, current_pattern).channel_loops.push((e.value as i32, 0));
                }
            }
            0xA1 => {
                if current_pattern >= 0 {
                    let p = find_or_add(&mut project.patterns, current_pattern);
                    if let Some(last) = p.channel_loops.last_mut() {
                        last.1 = e.value as i32;
                    }
                }
            }
            0x96 => {
                if current_pattern >= 0 {
                    find_or_add(&mut project.patterns, current_pattern).colour =
                        Some(((e.value & 0xFF) << 16) | (e.value & 0xFF00) | ((e.value >> 16) & 0xFF));
                }
            }
            0xE0 => {
                if current_pattern < 0 {
                    continue;
                }
                const NOTE_RECORD_SIZE: usize = 24;
                if e.data.len() % NOTE_RECORD_SIZE != 0 {
                    project.warnings.push(format!(
                        "notes of pattern {current_pattern} have an unexpected size; ignored"
                    ));
                    continue;
                }
                let mut notes = Vec::new();
                let mut o = 0;
                while o < e.data.len() {
                    let mut n = Note::default();
                    n.position = rd_u32(e.data, o);
                    n.flags = rd_u16(e.data, o + 4);
                    n.channel = rd_u16(e.data, o + 6);
                    n.length = rd_u32(e.data, o + 8);
                    n.key = rd_u16(e.data, o + 12);
                    n.group = rd_u16(e.data, o + 14);
                    n.fine_pitch = e.data[o + 16];
                    n.repeats = e.data[o + 17];
                    n.extra = e.data[o + 19];
                    n.release = e.data[o + 18];
                    n.pan = e.data[o + 20];
                    n.velocity = e.data[o + 21];
                    n.mod_x = e.data[o + 22];
                    n.mod_y = e.data[o + 23];
                    notes.push(n);
                    o += NOTE_RECORD_SIZE;
                }
                find_or_add(&mut project.patterns, current_pattern).notes.extend(notes);
            }
            0x40 => {
                in_pattern = false;
                marker_target = None;
                section = Section::Channel;
                current_channel = e.value as i32;
                find_or_add(&mut project.channels, current_channel);
            }
            0x00 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).enabled = e.value != 0;
                }
            }
            0xD4 => {
                if section == Section::Mixer && e.data.len() >= 8 {
                    if mixer_preset && preset_source_track < 0 {
                        preset_source_track = rd_i32(e.data, 0);
                    }
                    pending_slot_index = rd_i32(e.data, 4);
                    pending_slot_flags = if e.data.len() >= 18 { rd_u16(e.data, 16) as i32 } else { -1 };
                } else if section == Section::Channel && e.data.len() >= 18 {
                    find_or_add(&mut project.channels, current_channel).wrapper_flags = rd_u16(e.data, 16) as i32;
                }
            }
            0x15 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).channel_type = ChannelType::from_value(e.value);
                }
            }
            0x16 => {
                if section == Section::Channel {
                    let c = find_or_add(&mut project.channels, current_channel);
                    if c.mixer_track < 0 {
                        c.mixer_track = e.value as i32;
                    }
                }
            }
            0x68 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).mixer_track = e.value as i32;
                }
            }
            0xCB => {
                let t = text_of!(e);
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).name = t;
                } else if section == Section::Mixer && !pending_slot_plugin.is_empty() {
                    pending_slot_name = t;
                }
            }
            0xC0 => {
                if section == Section::Channel {
                    let t = text_of!(e);
                    let c = find_or_add(&mut project.channels, current_channel);
                    if c.name.is_empty() {
                        c.name = t;
                    }
                }
            }
            0xC9 => {
                if section == Section::Channel {
                    let t = text_of!(e);
                    let c = find_or_add(&mut project.channels, current_channel);
                    if c.plugin_name.is_empty() {
                        c.plugin_name = t;
                    }
                } else if section == Section::Mixer {
                    close_old_slot!();
                    pending_slot_plugin = text_of!(e);
                }
            }
            0x62 => {
                if section == Section::Mixer && !project.mixer.is_empty() && !pending_slot_plugin.is_empty() {
                    project.mixer.last_mut().unwrap().slots.push(MixerSlot {
                        index: e.value as i32,
                        plugin: std::mem::take(&mut pending_slot_plugin),
                        state: std::mem::take(&mut pending_slot_state),
                        wrapper_flags: pending_slot_flags,
                        name: std::mem::take(&mut pending_slot_name),
                    });
                }
                pending_slot_plugin.clear();
                pending_slot_name.clear();
                pending_slot_state.clear();
                pending_slot_index = -1;
                pending_slot_flags = -1;
            }
            0xD5 => {
                if section == Section::Channel {
                    let c = find_or_add(&mut project.channels, current_channel);
                    if c.plugin_state.is_empty() {
                        c.plugin_state = e.data.to_vec();
                    }
                } else if section == Section::Mixer {
                    pending_slot_state = e.data.to_vec();
                }
            }
            0xC4 => {
                if section == Section::Channel {
                    let t = text_of!(e);
                    find_or_add(&mut project.channels, current_channel).sample_path = t;
                }
            }
            0x63 => {
                in_pattern = false;
                marker_target = None;
                section = Section::Arrangement;
                current_arrangement = e.value as i32;
                find_or_add(&mut project.arrangements, current_arrangement);
            }
            0xF1 => {
                if section == Section::Arrangement {
                    let t = text_of!(e);
                    find_or_add(&mut project.arrangements, current_arrangement).name = t;
                }
            }
            0xF2 => {
                if e.data.len() >= 28 {
                    let index = rd_u32(e.data, 0) as i32;
                    let zoom = rd_i32(e.data, 24);
                    for a in &mut project.arrangements {
                        if a.index == index && (0..=4096).contains(&zoom) {
                            a.row_zoom = zoom;
                        }
                    }
                }
            }
            0x94 => {
                if in_pattern && current_pattern >= 0 {
                    let p = find_or_add(&mut project.patterns, current_pattern);
                    p.markers.push(TimeMarker {
                        position: e.value & 0xFFFFFF,
                        marker_type: (e.value >> 24) as i32,
                        numerator: 4,
                        denominator: 4,
                        name: String::new(),
                        key_root: 0,
                        key_scale: -1,
                        key_mask: 0,
                    });
                    marker_target = Some(MarkerTarget::Pattern(current_pattern));
                } else {
                    if current_arrangement < 0 {
                        current_arrangement = 0;
                        find_or_add(&mut project.arrangements, current_arrangement);
                    }
                    find_or_add(&mut project.arrangements, current_arrangement).markers.push(TimeMarker {
                        position: e.value & 0xFFFFFF,
                        marker_type: (e.value >> 24) as i32,
                        numerator: 4,
                        denominator: 4,
                        name: String::new(),
                        key_root: 0,
                        key_scale: -1,
                        key_mask: 0,
                    });
                    marker_target = Some(MarkerTarget::Arrangement(current_arrangement));
                }
                in_marker_tail = true;
            }
            0x2E | 0xA8 | 0x65 => {
                if in_marker_tail {
                    if let Some(m) = marker_back_mut(&mut project, marker_target) {
                        match e.id {
                            0x2E => m.key_root = e.value as i32,
                            0xA8 => m.key_scale = e.value as i32,
                            _ => m.key_mask = e.value as i32,
                        }
                    }
                    continue;
                }
            }
            0x21 | 0x22 => {
                if let Some(m) = marker_back_mut(&mut project, marker_target) {
                    if e.id == 0x21 {
                        m.numerator = e.value as i32;
                    } else {
                        m.denominator = e.value as i32;
                    }
                }
            }
            0xCD => {
                let t = text_of!(e);
                if let Some(m) = marker_back_mut(&mut project, marker_target) {
                    m.name = t;
                }
            }
            0xE9 => {
                in_pattern = false;
                marker_target = None;
                if current_arrangement < 0 {
                    current_arrangement = 0;
                    find_or_add(&mut project.arrangements, current_arrangement);
                }
                let record_size = playlist_record_size(project.version_number, e.data.len(), project.flags_a9);
                if record_size == 0 {
                    project.warnings.push("playlist items with unexpected size; ignored".into());
                    continue;
                }
                let track_count: i32 = if project.version_number < version(12, 9, 0) { 199 } else { 500 };
                const PLAYLIST_PATTERN_BASE: u16 = 20480;
                let mut items = Vec::new();
                let mut o = 0;
                while o + record_size <= e.data.len() {
                    let mut item = PlaylistItem::default();
                    item.position = rd_u32(e.data, o);
                    let base = rd_u16(e.data, o + 4);
                    let index = rd_u16(e.data, o + 6);
                    item.length = rd_u32(e.data, o + 8);
                    let reversed_track = rd_u16(e.data, o + 12);
                    item.flags = rd_u16(e.data, o + 18);
                    item.start_offset = rd_f32(e.data, o + 24);
                    item.end_offset = rd_f32(e.data, o + 28);
                    item.pattern_start_tick = rd_i32(e.data, o + 24);
                    item.pattern_end_tick = rd_i32(e.data, o + 28);

                    if record_size >= 60 {
                        let finite_or = |v: f32, fb: f32| if v.is_finite() { v } else { fb };
                        item.fade_in_ms = finite_or(rd_f32(e.data, o + 0x24), 0.0).max(0.0);
                        item.fade_out_ms = finite_or(rd_f32(e.data, o + 0x2C), 0.0).max(0.0);
                        item.gain = finite_or(rd_f32(e.data, o + 0x34), 1.0).max(0.0);
                    }
                    if record_size >= 88 {
                        let finite_or = |v: f32| if v.is_finite() { v } else { 0.0 };
                        let fades = rd_u32(e.data, o + 0x38);
                        item.fade_flags = fades;
                        item.fade_in_ms = if fades & 1 != 0 { item.fade_in_ms } else { 0.0 };
                        item.fade_out_ms = if fades & 2 != 0 { item.fade_out_ms } else { 0.0 };
                        item.fade_in_tension =
                            if item.fade_in_ms > 0.0 { finite_or(rd_f32(e.data, o + 0x28)) } else { 0.0 };
                        item.fade_out_tension =
                            if item.fade_out_ms > 0.0 { finite_or(rd_f32(e.data, o + 0x30)) } else { 0.0 };
                    }
                    if record_size >= 80 {
                        let pitch = rd_f32(e.data, o + 0x3C);
                        item.pitch = if pitch.is_finite() { pitch.clamp(-12.0, 12.0) } else { 0.0 };
                        item.reversed = (rd_u32(e.data, o + 0x48) & 1) != 0;
                        let stretch = rd_f64(e.data, o + 0x40);
                        item.stretch = if stretch.is_finite() && stretch > 0.0 { stretch.clamp(0.01, 100.0) } else { 1.0 };
                    }
                    let pattern_base = if base != 0 { base } else { PLAYLIST_PATTERN_BASE };
                    if index > pattern_base {
                        item.kind = PlaylistItemKind::Pattern;
                        item.index = (index - pattern_base) as i32;
                        if record_size >= 60 {
                            item.ghosts_hidden = rd_u32(e.data, o + 0x24) == 1;
                            item.fade_in_ms = 0.0;
                        }
                    } else {
                        item.kind = PlaylistItemKind::ChannelClip;
                        item.index = index as i32;
                    }
                    item.track = if (reversed_track as i32) < track_count {
                        track_count - 1 - reversed_track as i32
                    } else {
                        reversed_track as i32
                    };
                    items.push(item);
                    o += record_size;
                }
                find_or_add(&mut project.arrangements, current_arrangement).items.extend(items);
            }
            0x91 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).filter_group = e.value as i32;
                }
            }
            0xE7 => project.filter_groups.push(text_of!(e)),
            0x80 => {
                if section == Section::Channel {
                    find_or_add(&mut project.channels, current_channel).colour =
                        ((e.value & 0xFF) << 16) | (e.value & 0xFF00) | ((e.value >> 16) & 0xFF);
                }
            }
            0xDB => {
                if section == Section::Channel && e.data.len() >= 12 {
                    let c = find_or_add(&mut project.channels, current_channel);
                    c.has_levels = true;
                    c.pan = rd_i32(e.data, 0);
                    c.volume = rd_i32(e.data, 4);
                    c.pitch_cents = rd_i32(e.data, 8);
                    if e.data.len() >= 24 {
                        c.mod_x = rd_i32(e.data, 12);
                        c.mod_y = rd_i32(e.data, 16);
                        c.filter_type = rd_i32(e.data, 20);
                    }
                }
            }
            0xE5 => {
                if section == Section::Channel && e.data.len() >= 8 {
                    let scale = if project.version_number != 0 && project.version_number < version(5, 3, 7) { 100 } else { 1 };
                    let c = find_or_add(&mut project.channels, current_channel);
                    c.has_level_adjust = true;
                    c.pan_adj = rd_i32(e.data, 0) * scale;
                    c.vol_adj = rd_i32(e.data, 4) * scale;
                    if e.data.len() >= 20 {
                        c.adj_unknown = rd_i32(e.data, 8);
                        c.mod_x_adj = rd_i32(e.data, 12);
                        c.mod_y_adj = rd_i32(e.data, 16);
                    }
                }
            }
            0xEE => {
                if current_arrangement >= 0 && e.data.len() >= 13 {
                    let mut t = PlaylistTrackInfo::default();
                    t.index = rd_u32(e.data, 0) as i32 - 1;
                    let c = rd_u32(e.data, 4);
                    t.colour = ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF);
                    t.enabled = e.data[12] != 0;
                    t.icon = rd_u32(e.data, 8) as i32;
                    if e.data.len() >= 17 {
                        let h = rd_f32(e.data, 13);
                        if h.is_finite() && (0.0..1000.0).contains(&h) {
                            t.height_scale = h;
                        }
                    }
                    if e.data.len() >= 22 {
                        t.locked_height = rd_i32(e.data, 17);
                        t.locked_to_content = e.data[21] != 0;
                    }
                    if e.data.len() >= 46 {
                        t.motion = rd_u32(e.data, 22) as i32;
                        t.press = rd_u32(e.data, 26) as i32;
                        t.trigger_sync = rd_u32(e.data, 30) as i32;
                        t.queue = rd_u32(e.data, 34) != 0;
                        t.tolerant = rd_u32(e.data, 38) != 0;
                        t.position_sync = rd_u32(e.data, 42) as i32;
                    }
                    if e.data.len() >= 62 {
                        t.grouped = e.data[46] != 0;
                        t.expanded = e.data[61] != 0;
                        t.mode = rd_u32(e.data, 49) as i32;
                        t.mixer_track = rd_i32(e.data, 53);
                        t.channel = rd_i32(e.data, 57);
                    }
                    find_or_add(&mut project.arrangements, current_arrangement).tracks.push(t);
                }
            }
            0x2B => {
                if current_arrangement >= 0 {
                    let a = find_or_add(&mut project.arrangements, current_arrangement);
                    if e.value == 0 {
                        if let Some(t) = a.tracks.last_mut() {
                            t.colour = 0x485156;
                        }
                    }
                }
            }
            0xEF => {
                if current_arrangement >= 0 {
                    let t = text_of!(e);
                    let a = find_or_add(&mut project.arrangements, current_arrangement);
                    if let Some(last) = a.tracks.last_mut() {
                        last.name = t;
                    }
                }
            }
            0xD8 | 0xDF => {
                let old_plugin_param = |raw: u32, vn: u32| -> u32 {
                    let p = raw & 0xFFFF;
                    if vn > 0 && vn < version(12, 0, 0) && raw < 0x1000_0000 && (0x2000..0x8000).contains(&p) {
                        raw + 0x6000
                    } else {
                        raw
                    }
                };
                let vn = project.version_number;
                let mut list = Vec::new();
                let mut o = 0;
                while o + 12 <= e.data.len() {
                    list.push(ControlEvent {
                        tick: rd_u32(e.data, o),
                        id: ControlId::new(old_plugin_param(normalize_control_id(rd_u32(e.data, o + 4)).raw, vn)),
                        value: rd_i32(e.data, o + 8),
                    });
                    o += 12;
                }
                if e.id == 0xD8 {
                    project.init_controls.extend(list);
                } else if current_pattern >= 0 {
                    find_or_add(&mut project.patterns, current_pattern).control_events.extend(list);
                }
            }
            0xE1 => {
                let old_plugin_param = |raw: u32, vn: u32| -> u32 {
                    let p = raw & 0xFFFF;
                    if vn > 0 && vn < version(12, 0, 0) && raw < 0x1000_0000 && (0x2000..0x8000).contains(&p) {
                        raw + 0x6000
                    } else {
                        raw
                    }
                };
                let vn = project.version_number;
                let mixer = mixer_preset;
                let mut o = 0;
                while o + 12 <= e.data.len() {
                    let mut raw = rd_u32(e.data, o + 4);
                    let mut value = rd_i32(e.data, o + 8);
                    if mixer && vn < version(8, 0, 0) && ((raw >> 28) == 2 || (raw >> 28) == 3) {
                        let param = raw & 0xFFFF;
                        if (0x1F60..0x1FA0).contains(&param) {
                            raw = (raw & 0xFFFF_0000) | (param + 0x60);
                            if param <= 0x1F61 {
                                value *= 100;
                            }
                        } else if param == 0x1F01 {
                            value *= 100;
                        }
                    }
                    project.controls.push(ControlValue { id: ControlId::new(old_plugin_param(normalize_control_id(raw).raw, vn)), value });
                    o += 12;
                }
            }
            0xE3 => {
                let old_plugin_param = |raw: u32, vn: u32| -> u32 {
                    let p = raw & 0xFFFF;
                    if vn > 0 && vn < version(12, 0, 0) && raw < 0x1000_0000 && (0x2000..0x8000).contains(&p) {
                        raw + 0x6000
                    } else {
                        raw
                    }
                };
                let vn = project.version_number;
                let mut o = 0;
                while o + 20 <= e.data.len() {
                    if rd_u32(e.data, o + 12) & 8 != 0 {
                        let source = old_plugin_param(rd_u32(e.data, o), vn);
                        let target = ControlId::new(old_plugin_param(normalize_control_id(rd_u32(e.data, o + 8)).raw, vn));
                        if (source & 0xFFFF) >= 0x8000 {
                            project.controller_links.push(ControllerLink { source: normalize_control_id(source), target });
                            formula_link = -1;
                        } else {
                            project.automation_links.push(AutomationLink { channel: (source >> 16) as i32, target, formula: String::new() });
                            formula_link = project.automation_links.len() as i32 - 1;
                        }
                    }
                    o += 20;
                }
            }
            0xE6 => {
                if link_before >= 0 && (link_before as usize) < project.automation_links.len() {
                    let mut formula = text_of!(e);
                    while formula.ends_with('\0') {
                        formula.pop();
                    }
                    let upper: String = formula.chars().filter(|&c| c != ' ').map(|c| c.to_ascii_uppercase()).collect();
                    project.automation_links[link_before as usize].formula = if upper == "INPUT" { String::new() } else { formula };
                }
            }
            0xEA => {
                const AUTOMATION_HEADER_SIZE: usize = 21;
                const AUTOMATION_POINT_SIZE: usize = 24;
                if section != Section::Channel || e.data.len() < AUTOMATION_HEADER_SIZE {
                    continue;
                }
                let count = rd_u32(e.data, 17) as usize;
                if AUTOMATION_HEADER_SIZE + count * AUTOMATION_POINT_SIZE > e.data.len() {
                    project.warnings.push(format!("automation of channel {current_channel} truncated; ignored"));
                    continue;
                }
                let mut position = 0.0f64;
                let mut points = Vec::with_capacity(count);
                for i in 0..count {
                    let o = AUTOMATION_HEADER_SIZE + i * AUTOMATION_POINT_SIZE;
                    position += rd_f64(e.data, o);
                    points.push(AutomationPoint::new(
                        position,
                        rd_f64(e.data, o + 8),
                        rd_f32(e.data, o + 16),
                        e.data[o + 20],
                    ));
                }
                let mut lfo = AutomationLfo::default();
                lfo.level = rd_i32(e.data, 4);
                lfo.mode = e.data[8];
                let tail = AUTOMATION_HEADER_SIZE + count * AUTOMATION_POINT_SIZE;
                if e.data.len() >= tail + 112 {
                    let lfo_points = rd_u32(e.data, tail + 44) as usize;
                    let end = tail + 48 + lfo_points * AUTOMATION_POINT_SIZE + 40;
                    if lfo_points >= 1 && lfo_points < 100000 && end == e.data.len() && rd_i32(e.data, tail + 36) == 5 {
                        let i32_at = |at: usize| rd_i32(e.data, at);
                        lfo.present = true;
                        lfo.main_flags = i32_at(tail);
                        lfo.main_enabled = i32_at(tail + 4);
                        for k in 0..3 {
                            lfo.main_loop[k] = i32_at(tail + 8 + 4 * k);
                        }
                        for k in 0..4 {
                            lfo.adsr[k] = i32_at(tail + 20 + 4 * k);
                        }
                        let first = tail + 48;
                        lfo.raw_points = e.data[first..first + lfo_points * AUTOMATION_POINT_SIZE].to_vec();
                        lfo.points.clear();
                        let mut at = 0.0f64;
                        for k in 0..lfo_points {
                            let o = first + k * AUTOMATION_POINT_SIZE;
                            at += rd_f64(e.data, o);
                            lfo.points.push(AutomationPoint::new(at, rd_f64(e.data, o + 8), rd_f32(e.data, o + 16), e.data[o + 20]));
                        }
                        let o = first + lfo_points * AUTOMATION_POINT_SIZE;
                        lfo.flags = i32_at(o);
                        lfo.enabled = i32_at(o + 4);
                        for k in 0..3 {
                            lfo.lfo_loop[k] = i32_at(o + 8 + 4 * k);
                        }
                        lfo.speed = i32_at(o + 20);
                        lfo.tension = i32_at(o + 24);
                        lfo.skew = i32_at(o + 28);
                        lfo.pulse_width = i32_at(o + 32);
                        lfo.phase = rd_u32(e.data, o + 36);
                    }
                }
                let c = find_or_add(&mut project.channels, current_channel);
                c.automation = points;
                c.automation_lfo = lfo;
            }
            0xEB => {
                if section == Section::Mixer {
                    close_old_slot!();
                }
                if section == Section::Mixer && !project.mixer.is_empty() {
                    let vn = project.version_number;
                    let insert = project.mixer.last_mut().unwrap();
                    insert.has_routes = true;
                    insert.routes.clear();
                    for i in 0..e.data.len() {
                        if e.data[i] == 0 {
                            continue;
                        }
                        let mut target = i as i32;
                        if vn < version(8, 5, 0) && target > 64 {
                            target += 35;
                        } else if vn < version(12, 9, 0) && target > 103 {
                            target += 397;
                        } else if vn < version(24, 2, 99) && target > 125 {
                            target += 375;
                        }
                        insert.routes.push(target);
                    }
                }
            }
            0x93 => {
                if section == Section::Mixer && !project.mixer.is_empty() {
                    project.mixer.last_mut().unwrap().output = e.value as i32;
                }
            }
            0x31 => {
                if section == Section::Mixer && !project.mixer.is_empty() {
                    project.mixer.last_mut().unwrap().latency_bypass = e.value.min(2) as i32;
                }
            }
            0xA5 => {
                if section == Section::Mixer && !project.mixer.is_empty() {
                    project.mixer.last_mut().unwrap().record_source = e.value.min(5) as i32;
                }
            }
            0x9A => {
                if section == Section::Mixer && !project.mixer.is_empty() {
                    project.mixer.last_mut().unwrap().input = (e.value as i32).max(-1);
                }
            }
            0x95 => {
                pending_insert_colour = ((e.value & 0xFF) << 16) | (e.value & 0xFF00) | ((e.value >> 16) & 0xFF);
                if mixer_preset {
                    project.mixer[1].colour = pending_insert_colour;
                }
            }
            0x5F => pending_insert_icon = e.value as i32,
            0x2A => pending_insert_colour_set = if e.value != 0 { 1 } else { 0 },
            0xA6 => {
                if section == Section::Mixer && !project.mixer.is_empty() {
                    project.mixer.last_mut().unwrap().monitor = e.value.min(3) as i32;
                }
            }
            0xCC => {
                pending_insert_name = text_of!(e);
                if mixer_preset {
                    project.mixer[1].name = pending_insert_name.clone();
                    preset_has_name = true;
                }
            }
            0xEC => {
                if section == Section::Mixer && !mixer_preset {
                    close_old_slot!();
                }
                in_pattern = false;
                marker_target = None;
                section = Section::Mixer;
                if mixer_preset {
                    let insert = &mut project.mixer[1];
                    insert.icon = pending_insert_icon;
                    insert.colour_set = pending_insert_colour_set;
                    if e.data.len() >= 8 {
                        insert.flags = rd_u32(e.data, 4);
                    }
                    if e.data.len() >= 4 {
                        let ms = rd_f32(e.data, 0);
                        insert.latency_ms = if ms.is_finite() { ms } else { 0.0 };
                    }
                } else {
                    let mut insert = MixerInsert::default();
                    insert.index = project.mixer.len() as i32;
                    insert.name = std::mem::take(&mut pending_insert_name);
                    insert.colour = pending_insert_colour;
                    insert.icon = pending_insert_icon;
                    insert.colour_set = pending_insert_colour_set;
                    if e.data.len() >= 8 {
                        insert.flags = rd_u32(e.data, 4);
                    }
                    if e.data.len() >= 4 {
                        let ms = rd_f32(e.data, 0);
                        insert.latency_ms = if ms.is_finite() { ms } else { 0.0 };
                    }
                    project.mixer.push(insert);
                }
                pending_insert_name.clear();
                pending_insert_colour = 0;
                pending_insert_icon = 0;
                pending_insert_colour_set = -1;
            }
            _ => {}
        }
    }

    if section == Section::Mixer {
        close_old_slot!();
    }

    if mixer_preset {
        // the controls of the track the preset was saved from become insert 1's; the others are not part of it
        if preset_source_track < 0 {
            let mut count: BTreeMap<i32, i32> = BTreeMap::new();
            for c in &project.controls {
                if c.id.is_mixer() {
                    *count.entry(c.id.track()).or_insert(0) += 1;
                }
            }
            let mut most = 0;
            for (&track, &n) in &count {
                if n > most {
                    most = n;
                    preset_source_track = track;
                }
            }
        }
        let kept: Vec<ControlValue> = project
            .controls
            .iter()
            .filter(|c| c.id.is_mixer() && c.id.track() == preset_source_track)
            .map(|c| ControlValue {
                id: ControlId::new(c.id.raw - ((preset_source_track as u32) << 22) + (1u32 << 22)),
                value: c.value,
            })
            .collect();
        project.controls = kept;
        if !preset_has_name {
            project.mixer[1].name.clear();
        }
        project.mixer.resize(2, MixerInsert::default());
    }

    // the stretch time is int in files without bit 0 of 0xA9, float in newer ones
    for ch in &mut project.channels {
        if project.flags_a9 & 1 == 0 {
            ch.stretch_time = ch.stretch_time_raw as i32 as f32;
        } else {
            ch.stretch_time = f32::from_bits(ch.stretch_time_raw);
        }
        if !ch.stretch_time.is_finite() || ch.stretch_time < 0.0 {
            ch.stretch_time = 0.0;
        }
    }

    // FL's loader, for a project older than 11.5.0: each step that is on becomes a step note.
    if project.version_number < version(11, 5, 0) && !old_steps.grids.is_empty() {
        let step_ticks = (project.header.ppq / 4).max(1) as i32;
        let swing_offset = ((step_ticks as u32 * project.swing.max(0) as u32) >> 8) as i32;
        let n = OldStepGrids::STEPS;
        let entries: Vec<((i32, i32), Vec<u8>)> = old_steps.grids.into_iter().collect();
        for ((pat, chan), g) in entries {
            if !(1..=999).contains(&pat) {
                continue;
            }
            let mut notes = Vec::new();
            for s in 0..n {
                let on = g[OldStepGrids::ON * n + s];
                if on & 1 == 0 {
                    continue;
                }
                let mut note = Note::default();
                note.position = (s as i32 * step_ticks
                    + g[OldStepGrids::SHIFT * n + s] as i32 * step_ticks / 48
                    + if s & 1 != 0 { swing_offset } else { 0 }) as u32;
                note.flags = 0x4000;
                note.channel = chan as u16;
                note.length = 0;
                note.key = g[OldStepGrids::KEY * n + s] as u16;
                note.fine_pitch = g[OldStepGrids::FINE_PITCH * n + s];
                note.release = 64;
                note.extra = if on & 0x40 != 0 { 0x10 } else { 0 };
                note.pan = g[OldStepGrids::PAN * n + s];
                note.velocity = g[OldStepGrids::VELOCITY * n + s];
                note.mod_x = g[OldStepGrids::MOD_X * n + s];
                note.mod_y = g[OldStepGrids::MOD_Y * n + s];
                notes.push(note);
            }
            find_or_add(&mut project.patterns, pat).notes.extend(notes);
        }
    }

    for p in &mut project.patterns {
        p.notes.sort_by_key(|n| n.position); // stable_sort
    }

    Ok(project)
}

#[derive(Clone, Copy)]
enum MarkerTarget {
    Pattern(i32),
    Arrangement(i32),
}

// The markers list last targeted by 0x94: a pattern's (in_pattern) or an arrangement's.
fn marker_back_mut(project: &mut Project, target: Option<MarkerTarget>) -> Option<&mut TimeMarker> {
    match target? {
        MarkerTarget::Pattern(index) => find_or_add(&mut project.patterns, index).markers.last_mut(),
        MarkerTarget::Arrangement(index) => find_or_add(&mut project.arrangements, index).markers.last_mut(),
    }
}

pub fn parse_project(file: &[u8], channel_preset: bool) -> Result<Project, Error> {
    parse_events(file, if channel_preset { FileKind::ChannelPreset } else { FileKind::Project })
}

pub fn parse_mixer_preset(file: &[u8]) -> Result<Project, Error> {
    parse_events(file, FileKind::MixerPreset)
}

pub fn looks_like_mixer_preset(file: &[u8]) -> bool {
    let Ok(mut reader) = EventReader::new(file) else { return false };
    let mut mixer = false;
    loop {
        match reader.next() {
            Ok(Some(e)) => {
                if e.id == 0x40 || e.id == 0x41 {
                    return false;
                }
                if e.id == 0xEC || e.id == 0x62 || e.id == 0xCC {
                    mixer = true;
                }
            }
            Ok(None) => return mixer,
            Err(_) => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flp_write::{write_project, WriteOptions};

    #[test]
    fn version_numbers() {
        assert_eq!(parse_version_number("21.2.3.4060"), version(21, 2, 3));
        assert_eq!(parse_version_number("20.99.1"), version(20, 99, 1));
        assert_eq!(parse_version_number("26.1.7.5654"), version(26, 1, 7));
        assert_eq!(parse_version_number(""), 0);
    }

    #[test]
    fn playlist_record_sizes() {
        // before 20.99.1: 32 B; then 60, 80 or 88 by the file flags
        assert_eq!(playlist_record_size(version(20, 8, 0), 32 * 3, 0), 32);
        assert_eq!(playlist_record_size(version(21, 0, 0), 60 * 3, 0), 60);
        assert_eq!(playlist_record_size(version(21, 0, 0), 80 * 3, 2), 80);
        assert_eq!(playlist_record_size(version(25, 2, 99), 88 * 3, 2 | 8), 88);
        assert_eq!(playlist_record_size(version(24, 3, 0), 80 * 3, 0), 80);
        // a payload that fits none of them
        assert_eq!(playlist_record_size(version(21, 0, 0), 61 * 3, 0), 0);
    }

    // FlpMute182eTests.inc flp182e_clip_mute_flag_round_trips_for_every_clip_kind: FL's clip mute is bit 0x2000
    #[test]
    fn playlist_item_mute_flag_round_trips() {
        let mut p = sample_project();
        for (k, item) in p.arrangements[0].items.iter_mut().enumerate() {
            item.flags = PlaylistItem::DEFAULT_FLAGS | if k % 2 == 1 { PlaylistItem::MUTED_FLAG } else { 0 };
        }
        let bytes = write_project(&p, &WriteOptions::default());
        let back = parse_project(&bytes, false).unwrap();
        let items = &back.arrangements[0].items;
        assert_eq!(items.len(), 6);
        for (k, item) in items.iter().enumerate() {
            assert_eq!(item.muted(), k % 2 == 1, "item {k}");
            // the rest of the flags stay FL's default
            assert_eq!(item.flags & !PlaylistItem::MUTED_FLAG, PlaylistItem::DEFAULT_FLAGS);
        }
    }

    #[test]
    fn control_ids_normalise() {
        // old mixer class and send range
        assert_eq!(normalize_control_id(0x2000_1F41).raw, 0x7000_2001);
        // old mixer class, non-send parameter
        assert_eq!(normalize_control_id(0x2000_1FC0).raw, 0x7000_1FC0);
        // already current
        assert_eq!(normalize_control_id(0x7000_2001).raw, 0x7000_2001);
        assert_eq!(normalize_control_id(0x0000_8000).raw, 0x0000_8000);
        assert!(ControlId::new(0x7000_2001).is_mixer());
        assert!(ControlId::new(0x0000_8000).is_channel());
        assert!(ControlId::new(ControlId::TEMPO).is_tempo());
    }

    #[test]
    fn saved_version_from_the_head() {
        let mut file = Vec::new();
        file.extend_from_slice(b"FLhd");
        file.extend_from_slice(&6u32.to_le_bytes());
        file.extend_from_slice(&0u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&96u16.to_le_bytes());
        file.extend_from_slice(b"FLdt");
        file.extend_from_slice(&0u32.to_le_bytes());
        let text = b"21.2.3.4060\0";
        file.push(0xC7);
        file.push(text.len() as u8);
        file.extend_from_slice(text);
        assert_eq!(read_saved_version(&file), "21.2.3.4060");
        assert_eq!(read_saved_version(b"not an flp"), "");
    }

    fn sample_project() -> Project {
        let mut p = Project::default();
        p.tempo = 127.5;
        p.header.ppq = 96;
        let names = ["808 Kick", "808 Clap", "808 HiHat", "808 Snare"];
        for (i, name) in names.iter().enumerate() {
            let mut c = Channel::default();
            c.index = i as i32;
            c.channel_type = ChannelType::Sampler;
            c.name = name.to_string();
            c.sample_path = format!("%FLStudioFactoryData%\\Data\\Patches\\Packs\\Legacy\\Drums\\Dance\\Basic {name}.wav");
            c.mixer_track = i as i32 + 1;
            p.channels.push(c);
        }
        let mut pat = Pattern { index: 1, loop_mode: 1, ..Default::default() };
        for n in 0..9u32 {
            let mut note = Note::default();
            note.position = n * 36;
            note.length = 24 + n;
            note.channel = (n % 4) as u16;
            note.key = (48 + n) as u16;
            note.velocity = (90 + n) as u8;
            pat.notes.push(note);
        }
        p.patterns.push(pat);
        let mut a = Arrangement::new();
        a.name = "Arrangement".into();
        for i in 0..6u32 {
            let mut item = PlaylistItem::default();
            item.position = i * 384 + i * 13;
            item.length = 384;
            item.index = 1;
            a.items.push(item);
        }
        p.arrangements.push(a);
        p
    }

    // FL's trial save as REA round 190gy found it in FLEngine: from the event after 0x1C = 0 on, value byte j of
    // every u8 / u16 / u32 event is XORed with (0x79 − the value's file offset + 3·j).
    fn as_trial_save(mut file: Vec<u8>, scramble: bool) -> Vec<u8> {
        let le32 = |file: &Vec<u8>, at: usize| {
            file[at] as u32
                | (file[at + 1] as u32) << 8
                | (file[at + 2] as u32) << 16
                | (file[at + 3] as u32) << 24
        };
        let mut p = 8 + le32(&file, 4) as usize + 8;
        let mut on = false;
        while p < file.len() {
            let mut id = file[p] as u32;
            p += 1;
            if id == 0xAC {
                id = le32(&file, p);
                p += 4;
            }
            let cls = (if id > 0xFF { id >> 24 } else { id }) >> 6;
            if cls < 3 {
                let size = match cls {
                    0 => 1,
                    1 => 2,
                    _ => 4,
                };
                if id == 0x1C {
                    file[p] = 0;
                }
                if on {
                    let mut key = 0x79u32.wrapping_sub(p as u32) as u8;
                    for j in 0..size {
                        file[p + j] ^= key;
                        key = key.wrapping_add(3);
                    }
                }
                if id == 0x1C && scramble {
                    on = true;
                }
                p += size;
            } else {
                let mut n = 0usize;
                let mut shift = 0;
                loop {
                    let b = file[p];
                    p += 1;
                    n |= ((b & 0x7F) as usize) << shift;
                    shift += 7;
                    if b & 0x80 == 0 {
                        break;
                    }
                }
                p += n;
            }
        }
        file
    }

    fn check_same(a: &Project, b: &Project) {
        assert!((a.tempo - b.tempo).abs() < 1.0e-9);
        assert_eq!(a.channels.len(), b.channels.len());
        for (x, y) in a.channels.iter().zip(&b.channels) {
            assert_eq!(x.index, y.index);
            assert_eq!(x.channel_type, y.channel_type);
            assert_eq!(x.name, y.name);
            assert_eq!(x.sample_path, y.sample_path);
            assert_eq!(x.mixer_track, y.mixer_track);
        }
        assert_eq!(a.patterns.len(), b.patterns.len());
        if let (Some(x), Some(y)) = (a.patterns.first(), b.patterns.first()) {
            assert_eq!(x.index, y.index);
            assert_eq!(x.notes.len(), y.notes.len());
            for (n, m) in x.notes.iter().zip(&y.notes) {
                assert!(n.position == m.position && n.length == m.length && n.channel == m.channel);
                assert!(n.key == m.key && n.velocity == m.velocity);
            }
        }
        assert_eq!(a.arrangements.len(), b.arrangements.len());
        if let (Some(x), Some(y)) = (a.arrangements.first(), b.arrangements.first()) {
            assert_eq!(x.items.len(), y.items.len());
            for (n, m) in x.items.iter().zip(&y.items) {
                assert!(n.position == m.position && n.length == m.length);
            }
        }
        assert_eq!(a.mixer.len(), b.mixer.len());
    }

    #[test]
    fn trial_save_reads_as_the_registered_save_and_writer_matches() {
        let options = WriteOptions { version: "25.2.5.5319".into(), build: 5319, ..Default::default() };
        let plain = write_project(&sample_project(), &options);
        let trial = as_trial_save(plain.clone(), true);
        assert_ne!(trial, plain);
        let a = parse_project(&plain, false).unwrap();
        let b = parse_project(&trial, false).unwrap();
        assert!((b.tempo - 127.5).abs() < 1.0e-9);
        assert!(b.trial_saved);
        assert!(!a.trial_saved);
        check_same(&a, &b);

        // the reader says so, and only from 0x1C = 0 on
        let mut reader = EventReader::new(&trial).unwrap();
        let mut saw_registered = false;
        let mut scrambled_before = false;
        while let Some(e) = reader.next().unwrap() {
            if e.id == 0x1C {
                saw_registered = true;
                assert_eq!(e.value, 0);
            } else if !saw_registered {
                scrambled_before = scrambled_before || reader.is_scrambled();
            }
        }
        assert!(saw_registered);
        assert!(!scrambled_before);
        assert!(reader.is_scrambled());

        // the writer produces exactly FL's trial save
        let mut p = sample_project();
        p.trial_saved = true;
        assert_eq!(write_project(&p, &options), trial);
    }

    #[test]
    fn automation_clip_round_trip() {
        let mut p = Project::default();
        let mut c = Channel { index: 0, channel_type: ChannelType::AutomationClip, ..Default::default() };
        c.automation = vec![
            AutomationPoint::new(0.0, 0.25, 0.0, 0),
            AutomationPoint::new(4.0, 0.5, -0.5, 1),
            AutomationPoint::new(9.5, 1.0, 0.25, 2),
        ];
        c.automation_lfo.level = -20;
        c.automation_lfo.mode = 1;
        c.automation_lfo.speed = 1234;
        c.automation_lfo.flags = 3;
        c.automation_lfo.enabled = -1;
        c.automation_lfo.phase = 42;
        p.channels.push(c);
        let bytes = write_project(&p, &WriteOptions::default());
        let back = parse_project(&bytes, false).unwrap();
        let ch = &back.channels[0];
        assert_eq!(ch.automation.len(), 3);
        for (x, y) in ch.automation.iter().zip(&[0.0, 4.0, 9.5]) {
            assert!((x.position - y).abs() < 1e-9);
        }
        assert!((ch.automation[2].value - 1.0).abs() < 1e-12);
        assert!(ch.automation_lfo.present);
        assert_eq!(ch.automation_lfo.level, -20);
        assert_eq!(ch.automation_lfo.mode, 1);
        assert_eq!(ch.automation_lfo.speed, 1234);
        assert_eq!(ch.automation_lfo.flags, 3);
        assert_eq!(ch.automation_lfo.enabled, -1);
        assert_eq!(ch.automation_lfo.phase, 42);
    }

    #[test]
    fn mixer_preset_detection() {
        // a mixer preset has the mixer's own events and no channel or pattern
        let mut p = Project::default();
        p.channels.push(Channel::default());
        let bytes = write_project(&p, &WriteOptions::default());
        assert!(!looks_like_mixer_preset(&bytes));
        assert!(!looks_like_mixer_preset(b"garbage"));
    }

    #[test]
    fn mutated_flp_bytes_do_not_panic() {
        // A small written project, then deterministic truncations and byte flips: always a Result, never a panic.
        let mut source = Project::default();
        source.channels.push(Channel::default());
        source.patterns.push(Pattern::default());
        let base = write_project(&source, &WriteOptions::default());
        let mut rng = 0xfeed_face_dead_beefu64;
        let mut next = || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            rng >> 33
        };
        for _ in 0..300 {
            let mut bytes = base.clone();
            let cut = (next() as usize) % (bytes.len() + 1);
            bytes.truncate(cut);
            for _ in 0..4 {
                if bytes.is_empty() {
                    break;
                }
                let at = (next() as usize) % bytes.len();
                bytes[at] ^= (next() as u8) | 1;
            }
            let _ = parse_project(&bytes, false);
        }
    }
}
