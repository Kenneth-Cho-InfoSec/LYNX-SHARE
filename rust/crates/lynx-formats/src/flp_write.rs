//! Port of src/flp/FlpWrite.cpp and FlpWrite.h: writer for .flp (FL Studio) projects, the inverse of flp::parse_project.
//! It writes a Project the way FL Studio 2026 (26.1.x) saves one: the same events, in the same order, with FL's own
//! defaults for everything the model leaves out.

use crate::flp::{
    AutomationPoint, Channel, ChannelType, ControlEvent, MixerInsert, Pattern, PlaylistItem, PlaylistItemKind,
    PlaylistTrackInfo, Project, TimeMarker,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct WriteOptions {
    // what the file says saved it (event 0xC7 and the build number 0x9F)
    pub version: String,
    pub build: u32,
    // mixer track records written: FL 2026's default mixer is 127
    pub min_mixer_tracks: i32,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self { version: "26.1.7.5654".into(), build: 5654, min_mixer_tracks: 127 }
    }
}

// Event IDs (the same as the reader's; names describe the meaning)
mod ev {
    pub const CHANNEL_ENABLED: u32 = 0x00;
    pub const SONG_MODE: u32 = 0x09;
    pub const SHOW_INFO: u32 = 0x0A;
    pub const SWING: u32 = 0x0B;
    pub const TIME_SIG_NUMERATOR: u32 = 0x11;
    pub const TIME_SIG_DENOMINATOR: u32 = 0x12;
    pub const SAMPLE_PING_PONG: u32 = 0x14;
    pub const SAMPLE_LOOP_RECORD: u32 = 0xFB;
    pub const CHANNEL_TYPE: u32 = 0x15;
    pub const PAN_LAW: u32 = 0x17;
    pub const REGISTERED: u32 = 0x1C;
    pub const AUTO_PDC: u32 = 0x1D;
    pub const PLAY_TRUNCATED: u32 = 0x1E;
    pub const PERFORMANCE_MODE: u32 = 0x1F;
    pub const CHANNEL_SOLO_LOCK: u32 = 0x20;
    pub const MARKER_NUMERATOR: u32 = 0x21;
    pub const MARKER_DENOMINATOR: u32 = 0x22;
    pub const TIME_SETTING: u32 = 0x23;
    pub const ARRANGEMENT_FLAG: u32 = 0x24;
    pub const SAVED25: u32 = 0x25;
    pub const MIXER_FLAG26: u32 = 0x26;
    pub const COMPENSATE_AUTOMATIONS: u32 = 0x27;
    pub const FAST_DECLICK: u32 = 0x28;
    pub const CHANNEL29: u32 = 0x29;
    pub const MIXER_COLOUR_SET: u32 = 0x2A;
    pub const PLAYLIST_TRACK_COLOUR_SET: u32 = 0x2B;
    pub const AUTO_CROSSFADES: u32 = 0x2C;
    pub const END2F: u32 = 0x2F;
    pub const CHANNEL30: u32 = 0x30;
    pub const MIXER_LATENCY_BYPASS: u32 = 0x31;
    pub const CHANNEL_GHOST: u32 = 0x32;
    pub const CHANNEL33: u32 = 0x33;
    pub const PATTERN34: u32 = 0x34;
    pub const NEW_CHANNEL: u32 = 0x40;
    pub const NEW_PATTERN: u32 = 0x41;
    pub const CURRENT_PATTERN: u32 = 0x43;
    pub const CHANNEL_EQ: u32 = 0x45;
    pub const CHANNEL_FX_FLAGS: u32 = 0x46;
    pub const CHANNEL_CUTOFF: u32 = 0x47;
    pub const CHANNEL_BOOST: u32 = 0x4A;
    pub const CHANNEL_FADE_OUT: u32 = 0x4B;
    pub const CHANNEL_FADE_IN: u32 = 0x4C;
    pub const MAIN_PITCH: u32 = 0x50;
    pub const CHANNEL_RESONANCE: u32 = 0x53;
    pub const CHANNEL_STEREO_DELAY: u32 = 0x55;
    pub const CHANNEL_POGO: u32 = 0x56;
    pub const CHANNEL_TIME_SHIFT: u32 = 0x59;
    pub const LAYER_CHILD: u32 = 0x5E;
    pub const MIXER_ICON: u32 = 0x5F;
    pub const CHANNEL_SWING_MIX: u32 = 0x61;
    pub const MIXER_SLOT_INDEX: u32 = 0x62;
    pub const ARRANGEMENT: u32 = 0x63;
    pub const CURRENT_ARRANGEMENT: u32 = 0x64;
    pub const MIXER_TRACK_COUNT: u32 = 0x67;
    pub const CHANNEL_MIXER_TRACK: u32 = 0x68;
    pub const CHANNEL_COLOUR: u32 = 0x80;
    pub const CHANNEL_RING_MOD: u32 = 0x83;
    pub const CHANNEL_CUT_GROUPS: u32 = 0x84;
    pub const MIXER_SELECTED: u32 = 0x85;
    pub const SAMPLE_ROOT_NOTE: u32 = 0x87;
    pub const CHANNEL_ECHO_MOD_XY: u32 = 0x8A;
    pub const CHANNEL_REVERB: u32 = 0x8B;
    pub const CHANNEL_FINE_TUNE: u32 = 0x8E;
    pub const SAMPLE_FLAGS: u32 = 0x8F;
    pub const LAYER_FLAGS: u32 = 0x90;
    pub const CHANNEL_FILTER_GROUP: u32 = 0x91;
    pub const FILTER_GROUP_CURRENT: u32 = 0x92;
    pub const MIXER_OUTPUT: u32 = 0x93;
    pub const TIME_MARKER: u32 = 0x94;
    pub const MIXER_COLOUR: u32 = 0x95;
    pub const PATTERN_COLOUR: u32 = 0x96;
    pub const MIXER_INPUT: u32 = 0x9A;
    pub const CHANNEL_ICON: u32 = 0x9B;
    pub const TEMPO: u32 = 0x9C;
    pub const PATTERN9D: u32 = 0x9D;
    pub const PATTERN9E: u32 = 0x9E;
    pub const BUILD: u32 = 0x9F;
    pub const PATTERN_LOOP_CHANNEL: u32 = 0xA0;
    pub const PATTERN_LOOP_SETTING: u32 = 0xA1;
    pub const PATTERN_LOOP_MODE: u32 = 0xA2;
    pub const PATTERN_LENGTH: u32 = 0xA4;
    pub const MIXER_RECORD_SOURCE: u32 = 0xA5;
    pub const MIXER_MONITOR: u32 = 0xA6;
    pub const GLOBAL_A7: u32 = 0xA7;
    pub const FILE_FLAGS: u32 = 0xA9;
    pub const CHANNEL_AA: u32 = 0xAA;
    pub const PATTERN_AB: u32 = 0xAB;
    pub const PATTERN_NAME: u32 = 0xC1;
    pub const TITLE: u32 = 0xC2;
    pub const COMMENTS: u32 = 0xC3;
    pub const SAMPLE_PATH: u32 = 0xC4;
    pub const URL: u32 = 0xC5;
    pub const VERSION: u32 = 0xC7;
    pub const PLUGIN_INTERNAL_NAME: u32 = 0xC9;
    pub const DATA_FOLDER: u32 = 0xCA;
    pub const CHANNEL_NAME: u32 = 0xCB;
    pub const MIXER_NAME: u32 = 0xCC;
    pub const MARKER_NAME: u32 = 0xCD;
    pub const GENRE: u32 = 0xCE;
    pub const ARTIST: u32 = 0xCF;
    pub const CHANNEL_ECHO: u32 = 0xD1;
    pub const PLUGIN_NEW: u32 = 0xD4;
    pub const PLUGIN_STATE: u32 = 0xD5;
    pub const CHANNEL_PARAMS: u32 = 0xD7;
    pub const INIT_CONTROLS: u32 = 0xD8;
    pub const CHANNEL_ENVELOPE: u32 = 0xDA;
    pub const CHANNEL_LEVELS: u32 = 0xDB;
    pub const CHANNEL_POLYPHONY: u32 = 0xDD;
    pub const PATTERN_EVENTS: u32 = 0xDF;
    pub const PATTERN_NOTES: u32 = 0xE0;
    pub const CONTROL_VALUES: u32 = 0xE1;
    pub const AUTOMATION_LINK: u32 = 0xE3;
    pub const CHANNEL_TRACKING: u32 = 0xE4;
    pub const LINK_FORMULA: u32 = 0xE6;
    pub const CHANNEL_LEVEL_ADJUST: u32 = 0xE5;
    pub const FILTER_GROUP_NAME: u32 = 0xE7;
    pub const PLAYLIST_ITEMS: u32 = 0xE9;
    pub const AUTOMATION_POINTS: u32 = 0xEA;
    pub const MIXER_ROUTES: u32 = 0xEB;
    pub const MIXER_PARAMS: u32 = 0xEC;
    pub const PROJECT_TIMES: u32 = 0xED;
    pub const PLAYLIST_TRACK: u32 = 0xEE;
    pub const PLAYLIST_TRACK_NAME: u32 = 0xEF;
    pub const ARRANGEMENT_NAME: u32 = 0xF1;
    pub const PLAYLIST_F2: u32 = 0xF2;
    pub const SCALE_HIGHLIGHT: u32 = 0xF3;
    pub const PATTERN_FC: u32 = 0xFC;
    pub const PATTERN_FD: u32 = 0xFD;
}

const PLAYLIST_PATTERN_BASE: u16 = 20480;
const PLAYLIST_TRACKS: i32 = 500;

// FL 2026's default channel record 0xD7 (a new Sampler channel, FL 26.1.7)
const CHANNEL_PARAMS_DEFAULT: [u8; 168] = [
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01, 0xff, 0xff, 0xff, 0xff, 0x3c, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x80, 0x3f,
    0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x00, 0x04, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x01, 0x00, 0xa7, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0xfe, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0xf0, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xe0, 0x3f,
];

fn bgr(rgb: u32) -> u32 {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

// the file offset of the first event
const EVENTS_OFFSET: usize = 4 + 4 + 6 + 4 + 4;

struct Out {
    bytes: Vec<u8>,
    // A trial save: from the event after 0x1C = 0 on, value byte j of every u8 / u16 / u32 event is XORed with
    // (0x79 − the value's file offset + 3·j) mod 256; event IDs, data sizes and data bytes stay as they are.
    scramble: bool,
}

impl Out {
    fn new() -> Self {
        Self { bytes: Vec::new(), scramble: false }
    }
    fn value(&mut self, id: u32, v: u32, size: usize) {
        self.bytes.push(id as u8);
        let mut key = (0x79u32.wrapping_sub((EVENTS_OFFSET + self.bytes.len()) as u32)) as u8;
        for k in 0..size {
            let byte = (v >> (8 * k)) as u8;
            self.bytes.push(if self.scramble { byte ^ key } else { byte });
            key = key.wrapping_add(3);
        }
    }
    fn u8(&mut self, id: u32, v: u32) {
        self.value(id, v, 1);
    }
    fn u16(&mut self, id: u32, v: u32) {
        self.value(id, v, 2);
    }
    fn u32(&mut self, id: u32, v: u32) {
        self.value(id, v, 4);
    }
    fn data(&mut self, id: u32, d: &[u8]) {
        self.bytes.push(id as u8);
        let mut size = d.len();
        loop {
            let b = (size & 0x7F) as u8;
            size >>= 7;
            self.bytes.push(if size != 0 { b | 0x80 } else { b });
            if size == 0 {
                break;
            }
        }
        self.bytes.extend_from_slice(d);
    }
    fn text(&mut self, id: u32, s: &str) {
        let t = utf16_text(s);
        self.data(id, &t);
    }
}

#[derive(Clone, Default)]
struct Blob {
    b: Vec<u8>,
}

impl Blob {
    fn from(v: Vec<u8>) -> Self {
        Self { b: v }
    }
    fn put(&mut self, bytes: &[u8]) {
        self.b.extend_from_slice(bytes);
    }
    fn put_u8(&mut self, v: u8) {
        self.b.push(v);
    }
    fn put_u16(&mut self, v: u16) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_u32(&mut self, v: u32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_i32(&mut self, v: i32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_i64(&mut self, v: i64) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_f32(&mut self, v: f32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn put_f64(&mut self, v: f64) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn at_u16(&mut self, offset: usize, v: u16) {
        if offset + 2 <= self.b.len() {
            self.b[offset..offset + 2].copy_from_slice(&v.to_le_bytes());
        }
    }
    fn at_u32(&mut self, offset: usize, v: u32) {
        if offset + 4 <= self.b.len() {
            self.b[offset..offset + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    fn at_i32(&mut self, offset: usize, v: i32) {
        if offset + 4 <= self.b.len() {
            self.b[offset..offset + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    fn at_f32(&mut self, offset: usize, v: f32) {
        if offset + 4 <= self.b.len() {
            self.b[offset..offset + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    fn at_f64(&mut self, offset: usize, v: f64) {
        if offset + 8 <= self.b.len() {
            self.b[offset..offset + 8].copy_from_slice(&v.to_le_bytes());
        }
    }
}

fn ansi_text(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

// one 0xD4 plugin record (13 × i32)
fn plugin_record(track: i32, slot: i32, plugin: bool, flags: i32) -> Vec<u8> {
    let mut r = Blob::default();
    r.put_i32(track);
    r.put_i32(slot);
    r.put_i32(if plugin { 2 } else { -1 });
    r.put_i32(0);
    r.put_i32(flags);
    r.put_i32(if plugin { 0 } else { 3 });
    for _ in 0..3 {
        r.put_i32(0);
    }
    r.put_i32(0x88);
    r.put_i32(0xb2);
    r.put_i32(0);
    r.put_i32(0);
    r.b
}

fn control_records(list: &[ControlEvent]) -> Vec<u8> {
    let mut b = Blob::default();
    for e in list {
        b.put_u32(e.tick);
        b.put_u32(e.id.raw);
        b.put_i32(e.value);
    }
    b.b
}

fn write_markers(out: &mut Out, markers: &[TimeMarker]) {
    for m in markers {
        out.u32(ev::TIME_MARKER, (((m.marker_type & 0xFF) as u32) << 24) | (m.position & 0xFFFFFF));
        if m.marker_type == 8 {
            out.u8(ev::MARKER_NUMERATOR, m.numerator.clamp(1, 32) as u32);
            out.u8(ev::MARKER_DENOMINATOR, m.denominator.clamp(1, 32) as u32);
        }
        if m.marker_type == 12 {
            out.u8(ev::MARKER_NUMERATOR, 4);
            out.u8(ev::MARKER_DENOMINATOR, 4);
            out.u8(0x2E, m.key_root.clamp(0, 11) as u32);
            out.u8(0x2D, 0);
            out.u32(0xA8, m.key_scale as u32);
            out.u16(0x65, (m.key_mask & 0xFFF) as u32);
        }
        out.text(ev::MARKER_NAME, &m.name);
    }
}

fn envelope_record(env: &crate::flp::Envelope, record: i32) -> Vec<u8> {
    if env.present && env.raw_size >= 68 {
        return env.raw[..68].to_vec();
    }
    let d = default_envelope(record);
    if !env.present {
        return d;
    }
    let mut b = Blob::from(d);
    b.at_i32(0, env.flags);
    b.at_i32(4, if env.enabled { 1 } else { 0 });
    b.at_i32(8, env.delay);
    b.at_i32(12, env.attack);
    b.at_i32(16, env.hold);
    b.at_i32(20, env.decay);
    b.at_i32(24, env.sustain);
    b.at_i32(28, env.release);
    b.at_i32(32, env.amount);
    b.at_i32(0x24, env.lfo_delay);
    b.at_i32(0x28, env.lfo_attack);
    b.at_i32(0x2C, env.lfo_amount);
    b.at_i32(0x30, env.lfo_speed);
    b.at_i32(0x34, env.lfo_shape);
    b.b
}

fn channel_params(c: &Channel) -> Vec<u8> {
    let mut b = Blob::from(default_channel_params());
    b.b[0x09] = if c.remove_dc { 1 } else { 0 };
    b.b[10] = c.delay_flags as u8;
    b.b[11] = if c.main_pitch { 1 } else { 0 };
    b.at_i32(40, c.arp_direction);
    b.at_i32(44, c.arp_range);
    b.at_i32(48, c.arp_chord);
    b.at_i32(52, c.arp_time);
    b.at_i32(56, c.arp_gate);
    b.b[60] = if c.arp_slide { 1 } else { 0 };
    b.b[62] = if c.full_porta { 1 } else { 0 };
    b.b[63] = if c.add_to_key { 1 } else { 0 };
    b.at_u16(64, c.time_gate.clamp(0, 0xFFFF) as u16);
    b.at_i32(0x44, c.key_region_low);
    b.at_i32(0x48, c.key_region_high);
    b.at_i32(0x4C, c.layer_fade);
    b.b[0x50] = if c.normalize { 1 } else { 0 };
    b.b[0x51] = if c.reverse_polarity { 1 } else { 0 };
    b.b[0x53] = c.declick_mode as u8;
    b.at_i32(0x54, c.crossfade);
    b.at_i32(0x58, c.trim);
    b.at_i32(92, c.arp_repeat);
    b.at_f32(0x60, c.stretch_time); // (file flags bit 0: a float)
    b.at_i32(0x64, c.stretch_pitch);
    b.at_i32(0x68, c.stretch_mul);
    b.at_i32(0x6C, c.stretch_mode);
    b.at_i32(112, c.pitch_range);
    b.at_f64(0x80, c.sample_start);
    b.at_f64(0x88, c.sample_end);
    b.at_f64(0x90, c.start_offset);
    b.b
}

fn write_channel(out: &mut Out, c: &Channel) {
    out.u16(ev::NEW_CHANNEL, c.index as u32);
    out.u8(ev::CHANNEL_TYPE, if c.channel_type == ChannelType::Unknown { ChannelType::Sampler } else { c.channel_type } as u32);
    out.text(ev::PLUGIN_INTERNAL_NAME, &c.plugin_name);
    let plugin = !c.plugin_name.is_empty();
    let flags = if c.wrapper_flags >= 0 { c.wrapper_flags } else if plugin { 0x150 } else { 0x50 };
    out.data(ev::PLUGIN_NEW, &plugin_record(0, 0, plugin, flags));
    out.text(ev::CHANNEL_NAME, &c.name);
    out.u32(ev::CHANNEL_ICON, c.icon as u32);
    if c.colour != 0 {
        out.u32(ev::CHANNEL_COLOUR, bgr(c.colour));
    }
    out.u8(ev::CHANNEL29, 0);
    if !c.plugin_state.is_empty() {
        out.data(ev::PLUGIN_STATE, &c.plugin_state);
    }
    out.u8(ev::CHANNEL_ENABLED, if c.enabled { 1 } else { 0 });
    {
        let mut e = Blob::default();
        e.put_i32(c.echo_feedback);
        e.put_i32(c.echo_pan);
        e.put_i32(c.echo_pitch);
        e.put_i32(c.echoes);
        e.put_i32(c.echo_time);
        out.data(ev::CHANNEL_ECHO, &e.b);
    }
    out.u32(ev::CHANNEL_ECHO_MOD_XY, (c.echo_mod_x as u32 & 0xFFFF) | ((c.echo_mod_y as u32 & 0xFFFF) << 16));
    out.u32(ev::CHANNEL_REVERB, (c.reverb as u32 & 0xFFFF) | ((c.reverb_type as u32 & 0xFFFF) << 16));
    out.u16(ev::CHANNEL_TIME_SHIFT, c.time_shift as u32);
    out.u16(ev::CHANNEL_SWING_MIX, c.swing_mix as u32);
    out.u8(ev::CHANNEL30, 0);
    out.u16(ev::CHANNEL_EQ, c.eq as u32);
    out.u16(ev::CHANNEL_POGO, c.pogo as u32);
    out.u16(ev::CHANNEL_CUTOFF, c.cutoff as u32);
    out.u16(ev::CHANNEL_RESONANCE, c.resonance as u32);
    out.u16(ev::CHANNEL_BOOST, c.boost as u32);
    out.u16(ev::CHANNEL_FADE_OUT, c.fade_out as u32);
    out.u16(ev::CHANNEL_FADE_IN, c.fade_in as u32);
    out.u16(ev::CHANNEL_STEREO_DELAY, c.stereo_delay as u32);
    out.u32(ev::CHANNEL_RING_MOD, (c.ring_mix as u32 & 0xFFFF) | ((c.ring_freq as u32 & 0xFFFF) << 16));
    out.u16(ev::CHANNEL_FX_FLAGS, c.fx_flags as u32);
    out.u16(ev::CHANNEL_MIXER_TRACK, c.mixer_track.max(0) as u32);
    out.u8(ev::CHANNEL_GHOST, if c.ghost_shown { 1 } else { 0 });
    {
        let mut l = Blob::default();
        l.put_i32(c.pan);
        l.put_i32(c.volume);
        l.put_i32(c.pitch_cents);
        l.put_i32(c.mod_x);
        l.put_i32(c.mod_y);
        l.put_i32(c.filter_type);
        out.data(ev::CHANNEL_LEVELS, &l.b);
    }
    {
        let mut a = Blob::default();
        a.put_i32(c.pan_adj);
        a.put_i32(c.vol_adj);
        a.put_i32(c.adj_unknown);
        a.put_i32(c.mod_x_adj);
        a.put_i32(c.mod_y_adj);
        out.data(ev::CHANNEL_LEVEL_ADJUST, &a.b);
    }
    {
        let mut p = Blob::default();
        p.put_i32(c.max_voices);
        p.put_i32(c.slide_time);
        p.put_u8(((if c.mono_flag { 1 } else { 0 }) | (if c.porta_flag { 2 } else { 0 })) as u8);
        out.data(ev::CHANNEL_POLYPHONY, &p.b);
    }
    out.data(ev::CHANNEL_PARAMS, &channel_params(c));
    out.u32(ev::CHANNEL_CUT_GROUPS, (c.cut_group as u32 & 0xFFFF) | ((c.cut_by as u32) << 16));
    out.u32(ev::LAYER_FLAGS, c.layer_flags as u32);
    for &child in &c.layer_children {
        out.u16(ev::LAYER_CHILD, child as u32);
    }
    out.u32(ev::CHANNEL_FILTER_GROUP, c.filter_group.max(0) as u32);
    if c.channel_type == ChannelType::AutomationClip {
        let lfo = &c.automation_lfo;
        let mut a = Blob::default();
        a.put_u32(1);
        a.put_i32(lfo.level);
        a.b.push(lfo.mode);
        a.put_u32(4);
        a.put_u32(3);
        a.put_u32(c.automation.len() as u32);
        let mut previous = 0.0f64;
        for p in &c.automation {
            a.put_f64(p.position - previous);
            previous = p.position;
            a.put_f64(p.value);
            a.put_f32(p.tension);
            a.b.push(p.curve);
            a.b.push(0);
            a.b.push(0);
            a.b.push(0);
        }
        // the main envelope's tail, the A/D/S/R knobs, then the LFO (kind 5, version 3, its points, its knobs)
        a.put_i32(lfo.main_flags);
        a.put_i32(lfo.main_enabled);
        for &v in &lfo.main_loop {
            a.put_i32(v);
        }
        for &v in &lfo.adsr {
            a.put_i32(v);
        }
        a.put_i32(5);
        a.put_i32(3);
        let lfo_points: Vec<AutomationPoint> =
            if lfo.points.is_empty() { vec![AutomationPoint::new(0.0, 1.0, 0.0, 0)] } else { lfo.points.clone() };
        a.put_u32(lfo_points.len() as u32);
        if lfo.raw_points.len() == lfo_points.len() * 24 {
            a.put(&lfo.raw_points); // as read: byte for byte
        } else {
            let mut last = 0.0f64;
            for p in &lfo_points {
                a.put_f64(p.position - last);
                last = p.position;
                a.put_f64(p.value);
                a.put_f32(p.tension);
                a.b.push(p.curve);
                a.b.push(0);
                a.b.push(0);
                a.b.push(0);
            }
        }
        a.put_i32(lfo.flags);
        a.put_i32(lfo.enabled);
        for &v in &lfo.lfo_loop {
            a.put_i32(v);
        }
        a.put_i32(lfo.speed);
        a.put_i32(lfo.tension);
        a.put_i32(lfo.skew);
        a.put_i32(lfo.pulse_width);
        a.put_u32(lfo.phase);
        out.data(ev::AUTOMATION_POINTS, &a.b);
    }
    out.u8(ev::CHANNEL_SOLO_LOCK, if c.solo_lock { 1 } else { 0 });
    // the loop record where FL's saver puts it, after 0x20; only for moved loop points, as FL
    if c.loop_start >= 0 && c.loop_end >= c.loop_start {
        let mut b = Blob::default();
        b.put_i32(2);
        b.put_i64(c.loop_start);
        b.put_i64(c.loop_end);
        b.put_f64(-1.0);
        b.put_i32(-1);
        b.put_u8(0);
        b.put_i32(i32::MAX);
        b.put_i32(i32::MAX);
        b.put_u8(if c.use_loop_points() { 1 } else { 0 });
        b.put_u8(0);
        out.data(ev::SAMPLE_LOOP_RECORD, &b.b);
    }
    for k in 0..2 {
        let t = &c.tracking[k];
        let mut b = Blob::default();
        b.put_i32(if t.present { t.mid } else if k == 0 { 100 } else { 60 });
        b.put_i32(if t.present { t.pan } else { 0 });
        b.put_i32(if t.present { t.mod_x } else { 0 });
        b.put_i32(if t.present { t.mod_y } else { 0 });
        out.data(ev::CHANNEL_TRACKING, &b.b);
    }
    for k in 0..5 {
        let r = envelope_record(&c.envelopes[k], k as i32);
        out.data(ev::CHANNEL_ENVELOPE, &r);
    }
    if c.root_note >= 0 {
        out.u32(ev::SAMPLE_ROOT_NOTE, c.root_note as u32);
    }
    if c.fine_tune != 0 {
        out.u32(ev::CHANNEL_FINE_TUNE, c.fine_tune as u32);
    }
    out.u32(ev::SAMPLE_FLAGS, if c.sample_flags >= 0 { c.sample_flags as u32 } else { 2 });
    out.u8(ev::SAMPLE_PING_PONG, if c.ping_pong { 1 } else { 0 });
    if !c.sample_path.is_empty() {
        out.text(ev::SAMPLE_PATH, &c.sample_path);
    }
    out.u32(ev::CHANNEL_AA, 0xFFFF_FFFF);
    out.u8(ev::CHANNEL33, 0);
}

fn write_pattern_info(out: &mut Out, p: &Pattern) {
    out.u16(ev::NEW_PATTERN, p.index as u32);
    if !p.name.is_empty() {
        out.text(ev::PATTERN_NAME, &p.name);
    }
    if let Some(colour) = p.colour {
        out.u32(ev::PATTERN_COLOUR, bgr(colour));
    }
    out.u32(ev::PATTERN9D, 0xFFFF_FFFF);
    out.u32(ev::PATTERN9E, 0xFFFF_FFFF);
    write_markers(out, &p.markers);
    if p.loop_on {
        out.u8(0x1A, 1);
    }
    if p.loop_on || !p.channel_loops.is_empty() {
        out.u32(ev::PATTERN_LOOP_MODE, p.loop_mode.clamp(1, 3) as u32);
        for &(channel, setting) in &p.channel_loops {
            out.u32(ev::PATTERN_LOOP_CHANNEL, channel as u32);
            out.u32(ev::PATTERN_LOOP_SETTING, setting as u32);
        }
    }
    out.u32(ev::PATTERN_LENGTH, p.fixed_length);
    out.u8(ev::PATTERN34, 0);
    out.u32(ev::PATTERN_AB, 0);
    out.text(ev::PATTERN_FC, "");
    out.text(ev::PATTERN_FD, "0,0,0,0,0,0,0,0,0,0,0,0");
}

fn playlist_records(items: &[PlaylistItem]) -> Vec<u8> {
    let mut b = Blob::default();
    let mut serial: u32 = 0;
    for item in items {
        b.put_u32(item.position);
        b.put_u16(PLAYLIST_PATTERN_BASE);
        let index = if item.kind == PlaylistItemKind::Pattern {
            PLAYLIST_PATTERN_BASE as i32 + item.index
        } else {
            item.index
        };
        b.put_u16(index as u16);
        b.put_u32(item.length);
        b.put_u16((PLAYLIST_TRACKS - 1 - item.track.clamp(0, PLAYLIST_TRACKS - 1)) as u16);
        b.put_u16(0);
        b.put_u16(120);
        b.put_u16(if item.flags != 0 { item.flags } else { 0x40 });
        b.put_u32(0x80806440);
        if item.kind == PlaylistItemKind::Pattern {
            b.put_i32(item.pattern_start_tick);
            b.put_i32(item.pattern_end_tick);
        } else {
            b.put_f32(item.start_offset);
            b.put_f32(item.end_offset);
        }
        serial += 1;
        b.put_u32(serial);
        if item.kind == PlaylistItemKind::Pattern && item.ghosts_hidden {
            b.put_u32(1); // +0x24
        } else {
            b.put_f32(item.fade_in_ms); // +0x24
        }
        b.put_f32(item.fade_in_tension); // +0x28
        b.put_f32(item.fade_out_ms); // +0x2C
        b.put_f32(item.fade_out_tension); // +0x30
        b.put_f32(item.gain); // +0x34
        // +0x38: a written fade is manual; a manual fade of length 0 stays manual
        b.put_u32(
            item.fade_flags
                | (if item.fade_in_ms > 0.0 { 1 } else { 0 })
                | (if item.fade_out_ms > 0.0 { 2 } else { 0 }),
        );
        b.put_f32(item.pitch); // +0x3C
        b.put_f64(item.stretch); // +0x40
        b.put_u32(if item.reversed { 1 } else { 0 }); // +0x48
        b.put_i32(-1); // +0x4C
        b.put_u32(0); // +0x50
        b.put_u32(0); // +0x54
    }
    b.b
}

fn playlist_track_record(t: &PlaylistTrackInfo) -> Vec<u8> {
    let mut b = Blob::from(default_playlist_track(t.index));
    b.at_u32(4, bgr(t.colour));
    b.at_u32(8, t.icon as u32);
    b.b[12] = if t.enabled { 1 } else { 0 };
    b.at_f32(13, t.height_scale);
    b.at_i32(17, t.locked_height);
    b.b[21] = if t.locked_to_content { 1 } else { 0 };
    b.at_u32(22, t.motion as u32);
    b.at_u32(26, t.press as u32);
    b.at_u32(30, t.trigger_sync as u32);
    b.at_u32(34, if t.queue { 1 } else { 0 });
    b.at_u32(38, if t.tolerant { 1 } else { 0 });
    b.at_u32(42, t.position_sync as u32);
    b.b[46] = if t.grouped { 1 } else { 0 };
    b.at_u32(49, t.mode as u32);
    b.at_i32(53, t.mixer_track);
    b.at_i32(57, t.channel);
    b.b[61] = if t.expanded { 1 } else { 0 };
    b.b
}

// FL's default control values of mixer track `t`: slot on + mix 100 % for the 10 slots, level 12800 (0 dB), pan 0,
// separation 0, the EQ's gains 0, frequencies and widths
fn default_track_controls(values: &mut BTreeMap<u32, i32>, order: &mut Vec<u32>, t: i32) {
    let base = 0x7000_0000u32 + ((t as u32) << 22);
    let mut put = |id: u32, v: i32| {
        if !values.contains_key(&id) {
            values.insert(id, v);
            order.push(id);
        }
    };
    for slot in 0..10u32 {
        put(base + (slot << 16) + 0x1F00, 1);
        put(base + (slot << 16) + 0x1F01, 12800);
    }
    put(base + 0x1FC0, 12800);
    put(base + 0x1FC1, 0);
    put(base + 0x1FC2, 0);
    for band in 0..3u32 {
        put(base + 0x1FD0 + band, 0);
    }
    let hz = [5777i32, 33145, 55825];
    for band in 0..3u32 {
        put(base + 0x1FD8 + band, hz[band as usize]);
    }
    for band in 0..3u32 {
        put(base + 0x1FE0 + band, 17500);
    }
}

pub fn utf16_text(utf8: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut unit = |u: u32| {
        out.push((u & 0xFF) as u8);
        out.push(((u >> 8) & 0xFF) as u8);
    };
    for mut cp in utf8.chars().map(|c| c as u32) {
        if cp >= 0x10000 {
            cp -= 0x10000;
            unit(0xD800 + (cp >> 10));
            unit(0xDC00 + (cp & 0x3FF));
        } else {
            unit(cp);
        }
    }
    unit(0);
    out
}

pub fn default_channel_params() -> Vec<u8> {
    CHANNEL_PARAMS_DEFAULT.to_vec()
}

pub fn default_envelope(record: i32) -> Vec<u8> {
    // FL 2026's five articulator records of a new channel: delay 100, attack / hold 20000, decay 30000, sustain 50,
    // release 20000, LFO delay 100, attack 20000, speed 32950; the volume record (1) has flags 4 and −101 at +64
    let mut b = Blob::default();
    b.put_i32(if record == 1 { 4 } else { 0 });
    b.put_i32(0);
    b.put_i32(100);
    b.put_i32(20000);
    b.put_i32(20000);
    b.put_i32(30000);
    b.put_i32(50);
    b.put_i32(20000);
    b.put_i32(0);
    b.put_i32(100);
    b.put_i32(20000);
    b.put_i32(0);
    b.put_i32(32950);
    b.put_i32(0);
    b.put_i32(0);
    b.put_i32(0);
    b.put_i32(if record == 1 { -101 } else { 0 });
    b.b
}

pub fn default_playlist_track(index: i32) -> Vec<u8> {
    let mut b = Blob::default();
    b.put_u32(index as u32 + 1);
    b.put_u32(0x565148); // FL's default grey (0x485156 as 0x00BBGGRR)
    b.put_u32(0);
    b.put_u8(1);
    b.put_f32(1.0);
    b.put_i32(-16);
    b.put_u8(0);
    b.put_u32(0);
    b.put_u32(0);
    b.put_u32(5);
    b.put_u32(0);
    b.put_u32(1);
    b.put_u32(0);
    b.put_u8(0);
    b.put_u8(0);
    b.put_u8(0);
    b.put_u32(0);
    b.put_i32(-1);
    b.put_i32(-1);
    b.put_u8(1);
    b.b.resize(70, 0);
    b.b
}

pub fn write_project(p: &Project, options: &WriteOptions) -> Vec<u8> {
    let mut out = Out::new();

    // --- the project ---
    out.data(ev::VERSION, &ansi_text(&options.version));
    out.u32(ev::BUILD, options.build);
    out.u32(ev::FILE_FLAGS, 15); // stretch times as floats, 88-byte playlist records
    out.u8(ev::REGISTERED, if p.trial_saved { 0 } else { 1 });
    out.scramble = p.trial_saved;
    out.u8(ev::SAVED25, 1);
    out.u32(ev::TEMPO, (p.tempo.clamp(10.0, 522.0) * 1000.0).round() as u32);
    out.u16(ev::CURRENT_PATTERN, if p.current_pattern > 0 { p.current_pattern } else { 1 }.clamp(1, 999) as u32);
    out.u8(ev::SONG_MODE, if p.song_mode == 1 { 1 } else { 0 });
    out.u8(ev::SWING, p.swing.clamp(0, 128) as u32);
    out.u16(ev::MAIN_PITCH, (p.main_pitch.clamp(-1200, 1200) as i16) as u16 as u32);
    out.u8(ev::TIME_SIG_NUMERATOR, p.beats_per_bar.clamp(1, 32) as u32);
    out.u8(ev::TIME_SIG_DENOMINATOR, p.beat_unit as u32);
    out.u8(ev::TIME_SETTING, if p.time_signature_mode { 1 } else { 0 });
    out.u8(ev::PAN_LAW, p.pan_law as u32);
    out.u8(ev::AUTO_CROSSFADES, if p.auto_crossfades { 1 } else { 0 });
    out.u8(ev::PLAY_TRUNCATED, if p.play_truncated_notes { 1 } else { 0 });
    out.u8(ev::SHOW_INFO, if p.show_info { 1 } else { 0 });
    out.text(ev::TITLE, &p.title);
    out.text(ev::GENRE, &p.genre);
    out.text(ev::ARTIST, &p.artist);
    out.u32(ev::GLOBAL_A7, 0);
    out.text(ev::DATA_FOLDER, &p.data_folder);
    {
        let comments = p.comments.replace('\n', "\r"); // (FL saves CR line breaks)
        out.text(ev::COMMENTS, &comments);
    }
    if !p.url.is_empty() {
        out.text(ev::URL, &p.url);
    }
    {
        let mut t = Blob::default();
        t.put_f64(p.created_days);
        t.put_f64(p.work_days);
        out.data(ev::PROJECT_TIMES, &t.b);
    }
    for name in &p.filter_groups {
        out.text(ev::FILTER_GROUP_NAME, name);
    }
    if p.filter_groups.is_empty() {
        out.text(ev::FILTER_GROUP_NAME, "Unsorted");
    }
    out.u32(ev::FILTER_GROUP_CURRENT, 0xFFFF_FFFF);
    out.data(ev::INIT_CONTROLS, &control_records(&p.init_controls));

    // --- the patterns' notes and events (FL writes them before the channels) ---
    for pattern in &p.patterns {
        if pattern.notes.is_empty() && pattern.control_events.is_empty() {
            continue;
        }
        out.u16(ev::NEW_PATTERN, pattern.index as u32);
        if !pattern.control_events.is_empty() {
            out.data(ev::PATTERN_EVENTS, &control_records(&pattern.control_events));
        }
        if !pattern.notes.is_empty() {
            let mut notes = pattern.notes.clone();
            notes.sort_by_key(|n| n.position); // stable_sort
            let mut b = Blob::default();
            for n in &notes {
                b.put_u32(n.position);
                b.put_u16(n.flags);
                b.put_u16(n.channel);
                b.put_u32(n.length);
                b.put_u16(n.key);
                b.put_u16(n.group);
                b.put_u8(n.fine_pitch);
                b.put_u8(n.repeats);
                b.put_u8(n.release);
                b.put_u8(n.extra);
                b.put_u8(n.pan);
                b.put_u8(n.velocity);
                b.put_u8(n.mod_x);
                b.put_u8(n.mod_y);
            }
            out.data(ev::PATTERN_NOTES, &b.b);
        }
    }

    // automation clip and controller links (0xE3)
    if !p.automation_links.is_empty() || !p.controller_links.is_empty() {
        for link in &p.automation_links {
            let mut b = Blob::default();
            b.put_u32((link.channel as u32) << 16);
            b.put_u32(0);
            b.put_u32(link.target.raw);
            b.put_u32(8);
            b.put_u32(0x1D5);
            out.data(ev::AUTOMATION_LINK, &b.b);
            if !link.formula.is_empty() {
                out.text(ev::LINK_FORMULA, &link.formula);
            }
        }
        for link in &p.controller_links {
            let mut b = Blob::default();
            b.put_u32(link.source.raw);
            b.put_u32(0);
            b.put_u32(link.target.raw);
            b.put_u32(8);
            b.put_u32(0x1D5);
            out.data(ev::AUTOMATION_LINK, &b.b);
        }
    }

    // --- the channels; the patterns' names, colours and settings after the first one, as FL does ---
    let mut pattern_info_written = false;
    for c in &p.channels {
        write_channel(&mut out, c);
        if !pattern_info_written {
            for pattern in &p.patterns {
                if !pattern.name.is_empty()
                    || pattern.colour.is_some()
                    || !pattern.markers.is_empty()
                    || pattern.loop_on
                    || !pattern.channel_loops.is_empty()
                    || pattern.fixed_length != 0
                {
                    write_pattern_info(&mut out, pattern);
                }
            }
            pattern_info_written = true;
        }
    }
    if !pattern_info_written {
        for pattern in &p.patterns {
            if !pattern.name.is_empty()
                || pattern.colour.is_some()
                || !pattern.markers.is_empty()
                || pattern.loop_on
                || !pattern.channel_loops.is_empty()
                || pattern.fixed_length != 0
            {
                write_pattern_info(&mut out, pattern);
            }
        }
    }

    // --- the arrangements ---
    for a in &p.arrangements {
        out.u16(ev::ARRANGEMENT, a.index as u32);
        out.text(ev::ARRANGEMENT_NAME, if a.name.is_empty() { "Arrangement" } else { a.name.as_str() });
        out.u8(ev::ARRANGEMENT_FLAG, 0);
        let mut items = a.items.clone();
        items.sort_by_key(|x| x.position); // stable_sort
        out.data(ev::PLAYLIST_ITEMS, &playlist_records(&items));
        write_markers(&mut out, &a.markers);
        let mut described: BTreeMap<i32, &PlaylistTrackInfo> = BTreeMap::new();
        for t in &a.tracks {
            if t.index >= 0 && t.index < PLAYLIST_TRACKS {
                described.insert(t.index, t);
            }
        }
        for t in 0..PLAYLIST_TRACKS {
            let mut info = PlaylistTrackInfo { index: t, ..Default::default() };
            if let Some(d) = described.get(&t) {
                info = (*d).clone();
            }
            out.data(ev::PLAYLIST_TRACK, &playlist_track_record(&info));
            if !info.name.is_empty() {
                out.text(ev::PLAYLIST_TRACK_NAME, &info.name);
            }
            out.u8(ev::PLAYLIST_TRACK_COLOUR_SET, if (info.colour & 0xFFFFFF) != 0x485156 { 1 } else { 0 });
        }
    }
    // the Playlist's view settings record FL writes after the arrangements, one per arrangement
    for i in 0..std::cmp::max(1, p.arrangements.len()) {
        let a = p.arrangements.get(i);
        let mut v = Blob::default();
        v.put_u32(a.map(|a| a.index as u32).unwrap_or(0));
        v.put_u32(0);
        v.put_u32(0);
        v.put_u32(0);
        v.put_u32(0x4020_0000);
        v.put_u32(0);
        v.put_u32(match a {
            Some(a) if a.row_zoom >= 0 => a.row_zoom as u32,
            _ => 16,
        });
        out.data(ev::PLAYLIST_F2, &v.b);
    }
    out.u16(ev::CURRENT_ARRANGEMENT, p.current_arrangement.max(0) as u32);
    out.u8(ev::AUTO_PDC, if p.auto_pdc { 1 } else { 0 });
    out.u8(ev::COMPENSATE_AUTOMATIONS, if p.compensate_automations { 1 } else { 0 });
    out.u8(ev::FAST_DECLICK, if p.fast_declick { 1 } else { 0 });
    out.u8(ev::PERFORMANCE_MODE, if p.performance_mode { 1 } else { 0 });
    out.u8(ev::MIXER_FLAG26, 1);

    // --- the mixer: Master, the inserts and FL's "current" track ---
    let described = if p.mixer.is_empty() { 1 } else { p.mixer.last().unwrap().index + 1 };
    let tracks = std::cmp::max(described + 1, options.min_mixer_tracks).clamp(3, 502);
    out.u16(ev::MIXER_TRACK_COUNT, tracks as u32);
    let mut inserts: BTreeMap<i32, &MixerInsert> = BTreeMap::new();
    for m in &p.mixer {
        if m.index >= 0 && m.index < tracks {
            inserts.insert(m.index, m);
        }
    }
    for t in 0..tracks {
        let mut insert = MixerInsert { index: t, flags: if t == 0 { 0x0C } else { 0x4C }, ..Default::default() };
        if t > 0 {
            insert.routes = vec![0]; // FL's default, routed to the Master
        }
        // the last record is FL's "Current" track: no route to the Master
        let current = t > 0 && t == tracks - 1;
        if current {
            insert.flags = 0x0C;
            insert.routes.clear();
            insert.monitor = 1;
        }
        if let Some(m) = inserts.get(&t) {
            insert = (*m).clone();
        }
        if insert.icon > 0 {
            out.u16(ev::MIXER_ICON, insert.icon as u32);
        }
        if insert.colour != 0 {
            out.u32(ev::MIXER_COLOUR, bgr(insert.colour));
        }
        if !insert.name.is_empty() {
            out.text(ev::MIXER_NAME, &insert.name);
        }
        out.u8(ev::MIXER_COLOUR_SET, if insert.colour_set > 0 || (insert.colour_set < 0 && insert.colour != 0) { 1 } else { 0 });
        {
            let mut b = Blob::default();
            b.put_f32(insert.latency_ms);
            b.put_u32(insert.flags);
            b.put_u32(0);
            out.data(ev::MIXER_PARAMS, &b.b);
        }
        let mut slots: BTreeMap<i32, &crate::flp::MixerSlot> = BTreeMap::new();
        for s in &insert.slots {
            if s.index >= 0 && s.index < 10 {
                slots.insert(s.index, s);
            }
        }
        for s in 0..10 {
            if let Some(slot) = slots.get(&s) {
                out.text(ev::PLUGIN_INTERNAL_NAME, &slot.plugin);
                let wrapper = slot.plugin == "Fruity Wrapper";
                let flags = if slot.wrapper_flags >= 0 {
                    slot.wrapper_flags
                } else if wrapper {
                    0x140
                } else {
                    0x160
                };
                out.data(ev::PLUGIN_NEW, &plugin_record(t, s, true, flags));
                if !slot.name.is_empty() {
                    out.text(ev::CHANNEL_NAME, &slot.name);
                }
                out.u32(ev::CHANNEL_ICON, 0);
                out.u32(ev::CHANNEL_COLOUR, bgr(0x5C656A));
                out.u8(ev::CHANNEL29, 0);
                out.data(ev::PLUGIN_STATE, &slot.state);
            }
            out.u16(ev::MIXER_SLOT_INDEX, s as u32);
        }
        {
            let mut routes: Vec<u8> = Vec::new();
            for &r in &insert.routes {
                if r >= 0 && r < tracks && r != t {
                    if routes.len() <= r as usize {
                        routes.resize(r as usize + 1, 0);
                    }
                    routes[r as usize] = 1;
                }
            }
            if routes.is_empty() {
                routes.push(0);
            }
            out.data(ev::MIXER_ROUTES, &routes);
        }
        out.u32(ev::MIXER_RECORD_SOURCE, if insert.record_source >= 0 { insert.record_source as u32 } else { 3 });
        out.u32(ev::MIXER_MONITOR, if insert.monitor >= 0 { insert.monitor as u32 } else { 0 });
        out.u8(ev::MIXER_LATENCY_BYPASS, insert.latency_bypass as u32);
        out.u32(ev::MIXER_INPUT, insert.input as u32);
        out.u32(
            ev::MIXER_OUTPUT,
            if insert.output != -2 { insert.output as u32 } else if t == 0 { 0 } else { (-1i32) as u32 },
        );
    }

    // --- control values: FL's defaults for every track, then the project's own ---
    {
        let mut values: BTreeMap<u32, i32> = BTreeMap::new();
        let mut order: Vec<u32> = Vec::new();
        values.insert(0x4000_0000, 12800); // the main volume
        order.push(0x4000_0000);
        for t in 0..tracks - 1 {
            // (not the "Current" track: FL writes none for it)
            default_track_controls(&mut values, &mut order, t);
        }
        for c in &p.controls {
            if !values.contains_key(&c.id.raw) {
                order.push(c.id.raw);
            }
            values.insert(c.id.raw, c.value);
        }
        let mut b = Blob::default();
        for id in order {
            b.put_u32(0);
            b.put_u32(id);
            b.put_i32(values[&id]);
        }
        out.data(ev::CONTROL_VALUES, &b.b);
    }
    out.u32(ev::MIXER_SELECTED, 0);
    {
        let mut s = Blob::default();
        s.put_i32(if p.has_scale_highlight { p.scale_highlight } else { -2 });
        s.put_i32(if p.has_scale_highlight { p.scale_root } else { 0 });
        out.data(ev::SCALE_HIGHLIGHT, &s.b);
    }
    out.u8(ev::END2F, 0);

    // --- header + data chunk ---
    let mut file: Vec<u8> = Vec::new();
    let put32 = |file: &mut Vec<u8>, v: u32| file.extend_from_slice(&v.to_le_bytes());
    let put16 = |file: &mut Vec<u8>, v: u16| file.extend_from_slice(&v.to_le_bytes());
    file.extend_from_slice(b"FLhd");
    put32(&mut file, 6);
    put16(&mut file, 0);
    put16(&mut file, p.channels.len() as u16);
    put16(&mut file, if p.header.ppq > 0 { p.header.ppq } else { 96 });
    file.extend_from_slice(b"FLdt");
    put32(&mut file, out.bytes.len() as u32);
    file.extend_from_slice(&out.bytes);
    file
}
