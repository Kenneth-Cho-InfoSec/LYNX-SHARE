//! Port of src/core/FlmFormat.cpp and FlmFormat.h: FL Studio Mobile project files (.flm, also .songtmpl templates),
//! the file's structure as data, plus the writer. Clean-room, from docs/analise/FLM_FORMAT.md.

pub const TICKS_PER_BEAT: i32 = 128; // clip starts and event times

// A sample reference (a drum-kit sample, an audio clip's sample)
#[derive(Clone, Debug)]
pub struct SampleRef {
    pub name: String,      // MAIN: the sample's display name
    pub root: String,      // PTH1: "@L@" (the user's library) or "@R@" (the app's resources); empty = no PTH1
    pub path: String,      // PTH1: relative to the root, '/' separated
    pub saved_path: String, // PRST: the absolute path on the device that saved the file
    pub rel_name: String,  // PRST: the relative name
    pub stretch_mode: i32, // STR1
    pub stretch: f64,      // STR1: time-stretch ratio
    pub pitch: f64,        // STR1: semitones
    pub params: Vec<f32>,  // PRMS: the slot's eleven parameters
    // MAIN's tail
    pub reverse: bool,     // the slot plays its sample backwards
    pub time_shift: f64,   // beats added to every drum note of the slot
    pub cut_group: i32,    // 0 = none, 1…3 = "Cut group A / B / C"
    pub polyphonic: bool,  // false: a new hit silences the slot's own voices
    // LINk: the slot's id in its drum set and the channel it plays into (−1 = its own rack)
    pub slot_id: i32,
    pub output_channel: i32,
    pub legacy_stretch: bool, // the stretch and pitch came from STRC (no STR1)
}

impl Default for SampleRef {
    fn default() -> Self {
        Self {
            name: String::new(),
            root: String::new(),
            path: String::new(),
            saved_path: String::new(),
            rel_name: String::new(),
            stretch_mode: 0,
            stretch: 1.0,
            pitch: 0.0,
            params: Vec::new(),
            reverse: false,
            time_shift: 0.0,
            cut_group: 0,
            polyphonic: true,
            slot_id: -1,
            output_channel: -1,
            legacy_stretch: false,
        }
    }
}

impl SampleRef {
    pub fn param(&self, index: i32, fallback: f32) -> f32 {
        if index >= 0 && (index as usize) < self.params.len() { self.params[index as usize] } else { fallback }
    }
}

// A sample slot's parameters
pub mod samplepad {
    pub const LEVEL: usize = 0;
    pub const PAN: usize = 1;
    pub const SPEED: usize = 2;
    pub const MUTE: usize = 3;
    pub const SOLO: usize = 4;
    pub const LENGTH: usize = 5;
    pub const EG_ATTACK: usize = 6;
    pub const EG_DECAY: usize = 7;
    pub const EG_SUSTAIN: usize = 8;
    pub const EG_RELEASE: usize = 9;
    pub const START: usize = 10;
    pub const COUNT: usize = 11;
    pub const DEFAULTS: [f32; COUNT] = [0.853125, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.5];
}

// One EVN2 record (20 bytes)
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub tick: u32,        // inside the clip, ticks_per_beat per beat
    pub length: f64,      // beats
    pub key: i32,         // MIDI key, kit sample index on drum lanes; < 0 on automation lanes
    pub velocity: u8,     // byte 14: the module's note-on velocity = byte / 255
    pub pan: u8,          // byte 15: pan = byte / 255 (127 is the editors' centre)
    pub value: u16,       // bytes 16–17: automation value 0…65535; notes: pitch p = u16 / 65534
    pub repeat: i8,       // byte 18: n > 0 = n more hits inside its 1/16 step
    pub slide: u8,        // byte 19: ≠ 0 = a slide note
}

impl Default for Event {
    fn default() -> Self {
        Self { tick: 0, length: 0.0, key: 0, velocity: 200, pan: 127, value: 0x7FFF, repeat: 0, slide: 0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub start_tick: u32,
    pub length: f64,       // CLHd: length on the timeline, beats (0 = one loop)
    pub loop_length: f64,  // CLHd: the content repeats every this many beats
    pub offset: f64,       // CLHd: start offset into the content / sample, beats
    pub content_id: u32,   // CLHd: clips of one lane with the same id share their content
    pub source_length: f64, // CLHd: the whole source in beats
    pub flag: u8,
    pub events: Vec<Event>,
    pub sample: Option<SampleRef>, // CLSm (audio clips)
}

impl Clip {
    pub fn timeline_length(&self) -> f64 {
        if self.length > 0.0 { self.length } else { self.loop_length }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneKind {
    Notes,
    Automation,
    Audio,
    Drums,
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct Lane {
    pub raw_kind: u32,
    pub target_module: i32, // automation: the module instance id (0 = the rack itself)
    pub target_param: i32,  // automation: the parameter index
    pub name: String,
    pub swing: f64, // DESc f64 at 12: the step track's swing 0…1
    pub clips: Vec<Clip>,
}

impl Lane {
    pub fn holds_notes(&self) -> bool {
        ((self.raw_kind >> 8) & 1) != 0
    }
    pub fn kind(&self) -> LaneKind {
        match self.raw_kind & 0xFF {
            0 => LaneKind::Notes,
            1 => LaneKind::Automation,
            2 => LaneKind::Audio,
            3 => LaneKind::Drums,
            _ => LaneKind::Other,
        }
    }
}

// Rack and channel kinds
pub const KIND_MASTER: u32 = 0x000;
pub const KIND_BUS: u32 = 0x080;
pub const KIND_NORMAL: u32 = 0x100;

#[derive(Clone, Debug)]
pub struct Channel {
    pub kind: u32,
    pub name: String,     // CHHD's display name
    pub type_name: String, // "DW Sampler 3", "Audio 4"
    pub user_name: String,
    pub order: f64,       // display order
    pub hue: f32,         // CHHD +1036: the channel's colour as a hue 0…1 (−1 = not in the file)
    pub channel_id: i32,
    pub sends: Vec<Vec<u32>>, // SEND chunks, raw 32-bit words
    pub header_flags: [u32; 2], // CHHD +1056: two booleans (inferred mute / solo)
    pub lanes: Vec<Lane>,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            kind: KIND_NORMAL,
            name: String::new(),
            type_name: String::new(),
            user_name: String::new(),
            order: 0.0,
            hue: -1.0,
            channel_id: -1,
            sends: Vec::new(),
            header_flags: [0, 0],
            lanes: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Module {
    pub module_type: u32,
    pub instance_id: u32,
    pub bypass_flag: bool, // ADD1 byte 0
    pub key_low: i32,
    pub key_high: i32,
    pub desc_name: String,
    pub desc_folder: String,
    pub preset_file: String,
    pub preset_name: String,
    pub params: Vec<f32>,
    pub reserved: Vec<f32>,
    pub custom: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CcLink {
    pub cc: i32,
    pub module: i32,
    pub param: i32,
}

#[derive(Clone, Debug)]
pub struct Rack {
    pub kind: u32,
    pub params: Vec<f32>,
    pub pads: Vec<u8>,
    pub kit: Vec<SampleRef>,
    pub modules: Vec<Module>,
    pub cc_links: Vec<CcLink>,
}

impl Default for Rack {
    fn default() -> Self {
        Self { kind: KIND_NORMAL, params: Vec::new(), pads: Vec::new(), kit: Vec::new(), modules: Vec::new(), cc_links: Vec::new() }
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub title: String,
    pub tempo: f64,
    pub numerator: i32,
    pub denominator: i32,
    pub root: u32,
    pub scale: u32,
    pub app_version: String,
    pub created: String,
    pub saved: String,
    pub author: String,
    pub original_name: String,
    pub notes: String,
    pub edit_seconds: f64,
    pub chord_set_json: String,
    pub loop_start: f64,
    pub loop_end: f64,
    pub key_sharps: bool,
    pub extra_chunks: Vec<(String, Vec<u8>)>,
    pub racks: Vec<Rack>,
    pub channels: Vec<Channel>,
    pub unknown_chunks: i32,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            title: String::new(),
            tempo: 120.0,
            numerator: 4,
            denominator: 4,
            root: 0,
            scale: 0,
            app_version: String::new(),
            created: String::new(),
            saved: String::new(),
            author: String::new(),
            original_name: String::new(),
            notes: String::new(),
            edit_seconds: 0.0,
            chord_set_json: String::new(),
            loop_start: 0.0,
            loop_end: 0.0,
            key_sharps: true,
            extra_chunks: Vec::new(),
            racks: Vec::new(),
            channels: Vec::new(),
            unknown_chunks: 0,
        }
    }
}

// ---------------------------------------------------------------------------
// reading

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, ok: true }
    }
    fn has(&self, n: usize) -> bool {
        self.pos + n <= self.data.len()
    }
    fn left(&self) -> usize {
        if self.pos < self.data.len() { self.data.len() - self.pos } else { 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if !self.has(n) {
            self.ok = false;
            self.pos = self.data.len();
            return None;
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }
    fn u8(&mut self, f: u8) -> u8 {
        self.take(1).map(|b| b[0]).unwrap_or(f)
    }
    fn u16(&mut self, f: u16) -> u16 {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(f)
    }
    fn u32(&mut self, f: u32) -> u32 {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(f)
    }
    fn i32(&mut self, f: i32) -> i32 {
        self.u32(f as u32) as i32
    }
    fn f32(&mut self, f: f32) -> f32 {
        self.take(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(f)
    }
    fn f64(&mut self, f: f64) -> f64 {
        self.take(8).map(|b| f64::from_le_bytes(b.try_into().unwrap())).unwrap_or(f)
    }
    // a NUL-padded text field of `size` bytes
    fn fixed(&mut self, size: usize) -> String {
        match self.take(size) {
            Some(b) => {
                let end = b.iter().position(|&c| c == 0).unwrap_or(size);
                String::from_utf8_lossy(&b[..end]).into_owned()
            }
            None => String::new(),
        }
    }
    fn counted(&mut self, length: usize) -> String {
        let length = length.min(self.left());
        let b = &self.data[self.pos..self.pos + length];
        self.pos += length;
        String::from_utf8_lossy(b).into_owned()
    }
    fn lp32(&mut self) -> String {
        if !self.has(4) {
            self.ok = false;
            return String::new();
        }
        let n = self.u32(0) as usize;
        self.counted(n)
    }
}

fn tag_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn is_tag(b: &[u8], at: usize) -> bool {
    at + 4 <= b.len() && tag_char(b[at]) && tag_char(b[at + 1]) && tag_char(b[at + 2]) && tag_char(b[at + 3])
}

#[derive(Clone, Copy)]
struct Chunk<'a> {
    tag: &'a str,
    body: &'a [u8],
}

// the chunks of a container body from `at`; stops at padding, a bad tag or a chunk past the end (`overrun` set)
fn chunks_of<'a>(b: &'a [u8], mut at: usize, overrun: &mut bool) -> Vec<Chunk<'a>> {
    let mut out = Vec::new();
    while at + 8 <= b.len() && is_tag(b, at) {
        let size = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        if size > b.len() - at - 8 {
            *overrun = true;
            break;
        }
        let tag_start = at;
        out.push(Chunk { tag: tag_str(&b[tag_start..tag_start + 4]), body: &b[at + 8..at + 8 + size] });
        at += 8 + size;
    }
    out
}

fn tag_str(b: &[u8]) -> &str {
    std::str::from_utf8(b).unwrap_or("????")
}

// a versioned container magic: two digits + two letters ("10KR", "20HC")
fn is_magic(b: &[u8], at: usize, letters: &[u8; 2]) -> bool {
    at + 4 <= b.len()
        && b[at].is_ascii_digit()
        && b[at + 1].is_ascii_digit()
        && b[at + 2] == letters[0]
        && b[at + 3] == letters[1]
}

fn floats_of(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn u32s_of(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn slashes(s: &str) -> String {
    s.replace('\\', "/")
}

fn read_sample(body: &[u8]) -> SampleRef {
    let mut s = SampleRef::default();
    let start = if is_magic(body, 0, b"LS") { 4 } else { 0 };
    let mut have_str1 = false;
    for c in chunks_of(body, start, &mut false) {
        let mut r = Reader::new(c.body);
        match c.tag {
            "MAIN" => {
                r.u32(0);
                r.f64(0.0);
                s.name = r.fixed(512);
                r.fixed(512); // folder
                if r.has(15) {
                    s.reverse = r.u8(0) != 0;
                    let shift = r.f64(0.0);
                    r.f32(0.0);
                    s.cut_group = r.u8(0) as i32;
                    s.polyphonic = r.u8(0) != 0;
                    s.time_shift = if shift.is_finite() { shift } else { 0.0 };
                }
            }
            "LINk" => {
                s.slot_id = r.i32(-1);
                r.i32(-1);
                r.u16(0);
                s.output_channel = if r.has(4) { r.i32(-1) } else { -1 };
            }
            "PATH" => {
                // the legacy fixed path (FLM still reads it; drum templates and old kits)
                let path = r.fixed(2048);
                if s.saved_path.is_empty() && !path.is_empty() {
                    s.saved_path = path;
                }
            }
            "STRC" => {
                // the legacy stretch: mode, ratio, pitch as a ratio (STR1 wins when both are there)
                let mode = r.u8(0) as i32;
                let stretch = r.f64(1.0);
                let ratio = r.f64(1.0);
                if r.ok && !have_str1 {
                    s.stretch_mode = mode;
                    s.stretch = stretch;
                    s.pitch = if ratio > 0.0 && ratio.is_finite() { 12.0 * ratio.log2() } else { 0.0 };
                    s.legacy_stretch = true;
                }
            }
            "PTH1" => {
                let n = r.u16(0) as usize;
                let text = r.counted(n);
                match text.find('\0') {
                    Some(nul) => {
                        s.root = text[..nul].to_string();
                        s.path = slashes(&text[nul + 1..]);
                    }
                    None => s.path = slashes(&text),
                }
            }
            "PRST" => {
                s.saved_path = r.lp32();
                s.rel_name = slashes(&r.lp32());
            }
            "STR1" => {
                let mode1 = r.u8(0) as i32;
                let stretch = r.f64(1.0);
                let pitch = r.f64(0.0);
                if r.ok {
                    s.stretch_mode = mode1;
                    s.stretch = stretch;
                    s.pitch = pitch;
                    s.legacy_stretch = false;
                    have_str1 = true;
                }
            }
            "PRMS" => s.params = floats_of(c.body),
            _ => {}
        }
    }
    s
}

fn read_module(body: &[u8]) -> Module {
    let mut m = Module { key_high: 127, ..Default::default() };
    let mut head = Reader::new(body);
    m.module_type = head.u32(0);
    m.instance_id = head.u32(0);
    for c in chunks_of(body, 8, &mut false) {
        let mut r = Reader::new(c.body);
        match c.tag {
            "ADD1" => {
                m.bypass_flag = r.u8(0) != 0;
                let lo = r.u8(0) as i32;
                let hi = r.u8(127) as i32;
                m.key_low = lo.min(hi).min(127);
                m.key_high = lo.max(hi).min(127);
            }
            "DESC" => {
                m.desc_name = r.fixed(256);
                m.desc_folder = r.fixed(256);
            }
            "PRST" => {
                m.preset_file = r.lp32();
                m.preset_name = slashes(&r.lp32());
            }
            "PRMS" => m.params = floats_of(c.body),
            "SMPR" => m.reserved = floats_of(c.body),
            "CSTM" => m.custom = c.body.to_vec(),
            _ => {}
        }
    }
    m
}

fn read_rack(body: &[u8]) -> Rack {
    let mut rack = Rack::default();
    let mut r = Reader::new(body);
    rack.kind = r.u32(0);
    if !is_magic(body, 4, b"KR") {
        return rack;
    }
    for c in chunks_of(body, 8, &mut false) {
        match c.tag {
            "RPRM" => rack.params = floats_of(c.body),
            "RSMP" => {
                let start = if is_magic(c.body, 0, b"MS") { 8 } else { 0 }; // magic + u32
                for s in chunks_of(c.body, start, &mut false) {
                    match s.tag {
                        "PADS" => rack.pads = s.body.to_vec(),
                        "SMPl" | "SMPL" => rack.kit.push(read_sample(s.body)),
                        _ => {}
                    }
                }
            }
            "RMOd" | "RMOD" => rack.modules.push(read_module(c.body)),
            "CCLK" => {
                // (cc, module instance, parameter) triples
                let mut f = Reader::new(c.body);
                while f.has(12) {
                    rack.cc_links.push(CcLink { cc: f.i32(0), module: f.i32(0), param: f.i32(0) });
                }
            }
            _ => {}
        }
    }
    rack
}

fn read_clip(body: &[u8]) -> Clip {
    let mut clip = Clip::default();
    let mut r = Reader::new(body);
    clip.start_tick = r.u32(0);
    let start = if is_magic(body, 4, b"LC") { 8 } else { 4 };
    for c in chunks_of(body, start, &mut false) {
        let mut f = Reader::new(c.body);
        match c.tag {
            "CLHd" => {
                clip.length = f.f64(0.0);
                clip.loop_length = f.f64(0.0);
                clip.offset = f.f64(0.0);
                clip.content_id = f.u32(0);
                clip.source_length = f.f64(0.0);
                clip.flag = f.u8(0);
            }
            "EVN2" => {
                let record_size = f.u16(0) as usize;
                if record_size < 18 {
                    continue;
                }
                while f.has(record_size) {
                    let mut e = Reader::new(&c.body[f.pos..f.pos + record_size]);
                    f.pos += record_size;
                    let mut ev = Event::default();
                    ev.tick = e.u32(0);
                    ev.length = e.f64(0.0);
                    ev.key = e.u16(0) as i16 as i32;
                    ev.velocity = e.u8(200);
                    ev.pan = e.u8(127);
                    ev.value = e.u16(0x7FFF);
                    ev.repeat = e.u8(0) as i8;
                    ev.slide = e.u8(0);
                    clip.events.push(ev);
                }
            }
            "CLSm" => clip.sample = Some(read_sample(c.body)),
            _ => {}
        }
    }
    clip
}

fn read_lane(body: &[u8]) -> Lane {
    let mut lane = Lane { target_module: -1, target_param: -1, ..Default::default() };
    for c in chunks_of(body, 0, &mut false) {
        match c.tag {
            "DESc" => {
                let mut r = Reader::new(c.body);
                lane.raw_kind = r.u32(0);
                lane.target_module = r.i32(-1);
                lane.target_param = r.i32(-1);
                lane.swing = r.f64(0.0);
                if !lane.swing.is_finite() {
                    lane.swing = 0.0;
                }
                r.u32(0);
                r.u32(0);
                lane.name = r.fixed(1024);
            }
            "CLIP" => lane.clips.push(read_clip(c.body)),
            _ => {}
        }
    }
    lane
}

fn read_channel(body: &[u8]) -> Channel {
    let mut ch = Channel::default();
    let mut r = Reader::new(body);
    ch.kind = r.u32(0);
    if !is_magic(body, 4, b"HC") {
        return ch;
    }
    for c in chunks_of(body, 8, &mut false) {
        let mut f = Reader::new(c.body);
        match c.tag {
            "CHHD" => {
                ch.name = f.fixed(1024);
                f.u32(0);
                ch.order = f.f64(ch.order);
                if !f.has(1084 - f.pos) {
                    continue; // (an older channel header ends here)
                }
                ch.hue = f.f32(-1.0);
                f.f64(0.0);
                f.f64(0.0);
                ch.header_flags[0] = f.u32(0);
                ch.header_flags[1] = f.u32(0);
                f.pos += 16; // the channel's GUID
                ch.channel_id = f.i32(-1);
                ch.type_name = f.lp32();
                ch.user_name = f.lp32();
            }
            "SEND" => ch.sends.push(u32s_of(c.body)),
            "TRKH" => ch.lanes.push(read_lane(c.body)),
            _ => {}
        }
    }
    ch
}

fn read_head(body: &[u8], p: &mut Project) {
    let mut r = Reader::new(body);
    r.u32(0);
    r.u32(0);
    p.title = r.fixed(256);
    p.tempo = r.f64(120.0);
    p.loop_start = r.f64(0.0);
    p.loop_end = r.f64(0.0);
    r.f64(0.0); // (a legacy field the app skips)
    r.pos += 4 * 8 + 16; // view state and the project GUID
    if !r.has(8) {
        return;
    }
    p.root = r.u32(0); // +344 is the root 0..11, +348 the scale index
    p.scale = r.u32(0);
    p.key_sharps = r.u8(0) != 0;
    r.u8(0);
    r.u32(0); // the channel-id counter
    if r.has(4) {
        p.app_version = r.lp32();
    }
}

fn read_meta(body: &[u8], p: &mut Project) {
    let mut r = Reader::new(body);
    p.created = r.fixed(256);
    p.edit_seconds = r.f64(0.0);
    p.author = r.fixed(256);
    p.original_name = r.fixed(256);
    r.u8(0);
    p.notes = r.fixed(2048);
    p.saved = r.fixed(256);
}

// ---------------------------------------------------------------------------
// module registry

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleCategory {
    Unknown = 0,
    Generator = 1,
    DelayReverb = 2,
    Dynamics = 3,
    EqFilter = 4,
    Modulation = 5,
    NoteEffect = 6,
}

const REGISTRY: &[(u32, &str, ModuleCategory)] = &[
    (0, "MiniSynth", ModuleCategory::Generator),
    (1, "DW Sampler", ModuleCategory::Generator),
    (2, "GMSynth", ModuleCategory::Generator),
    (3, "Equalizer", ModuleCategory::EqFilter),
    (4, "MultiFX", ModuleCategory::Modulation),
    (5, "Limiter (legacy)", ModuleCategory::Dynamics),
    (6, "Distortion", ModuleCategory::Dynamics),
    (7, "Graphic EQ", ModuleCategory::EqFilter),
    (8, "Compressor", ModuleCategory::Dynamics),
    (9, "Filter", ModuleCategory::EqFilter),
    (10, "Autoduck (legacy)", ModuleCategory::Dynamics),
    (11, "Chorus", ModuleCategory::Modulation),
    (12, "Reverb (legacy)", ModuleCategory::DelayReverb),
    (13, "Flanger", ModuleCategory::Modulation),
    (14, "Phaser", ModuleCategory::Modulation),
    (15, "Stereoizer", ModuleCategory::EqFilter),
    (16, "Trance Delay", ModuleCategory::DelayReverb),
    (18, "Tape Delay", ModuleCategory::DelayReverb),
    (19, "Transistor Bass", ModuleCategory::Generator),
    (20, "Leveller", ModuleCategory::Dynamics),
    (23, "SuperSaw", ModuleCategory::Generator),
    (24, "Tuner", ModuleCategory::Modulation),
    (25, "Pitcher", ModuleCategory::Modulation),
    (26, "Analyzer", ModuleCategory::Modulation),
    (27, "Gate", ModuleCategory::Dynamics),
    (28, "Limiter", ModuleCategory::Dynamics),
    (29, "Autoduck", ModuleCategory::Dynamics),
    (30, "Tuned EQ", ModuleCategory::EqFilter),
    (32, "Reverb", ModuleCategory::DelayReverb),
    (33, "Slicer", ModuleCategory::Generator),
    (34, "Spacer", ModuleCategory::EqFilter),
    (35, "Reverb 2", ModuleCategory::DelayReverb),
    (36, "Multiband Compressor", ModuleCategory::Dynamics),
    (39, "3x Osc", ModuleCategory::Generator),
    (40, "Comb Filter", ModuleCategory::EqFilter),
    (41, "Waveshaper", ModuleCategory::Dynamics),
    (42, "Tape Stop", ModuleCategory::Modulation),
    (43, "Wow & Flutter", ModuleCategory::Modulation),
    (44, "Spreader", ModuleCategory::EqFilter),
    (45, "Pitcher 2", ModuleCategory::Modulation),
    (46, "Tremolo", ModuleCategory::Modulation),
    (47, "Note Echo", ModuleCategory::NoteEffect),
    (48, "Transpose", ModuleCategory::NoteEffect),
    (49, "Randomizer", ModuleCategory::NoteEffect),
    (50, "Scale", ModuleCategory::NoteEffect),
    (51, "Arpeggiator", ModuleCategory::NoteEffect),
    (52, "SoundFont Player", ModuleCategory::Generator),
];

fn registered(module_type: u32) -> Option<&'static (u32, &'static str, ModuleCategory)> {
    REGISTRY.iter().find(|r| r.0 == module_type)
}

pub fn module_name(module_type: u32) -> Option<&'static str> {
    registered(module_type).map(|r| r.1)
}

pub fn module_category(module_type: u32) -> ModuleCategory {
    registered(module_type).map(|r| r.2).unwrap_or(ModuleCategory::Unknown)
}

pub fn is_generator(module_type: u32) -> bool {
    module_category(module_type) == ModuleCategory::Generator
}

pub fn channel_colour(hue: f32) -> u32 {
    // CSeqChannel::MakeChannelColor: HSL with the hue 0.73·h + 0.83 (one wrap), saturation 0.9, lightness 0.63
    let h0 = hue.clamp(0.0, 1.0) * 0.73 + 0.83;
    let h0 = if h0 > 1.0 { h0 - 1.0 } else { h0 };
    let s = 0.9f32;
    let l = 0.63f32;
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let channel = |mut t: f32| -> u32 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (4.0 - 6.0 * t)
        } else {
            p
        };
        (v.clamp(0.0, 1.0) * 255.0).round() as u32
    };
    let r = channel(h0 + 1.0 / 3.0);
    let g = channel(h0);
    let b = channel(h0 - 1.0 / 3.0);
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

pub fn is_flm_data(data: &[u8]) -> bool {
    if data.len() < 12 || &data[0..4] != b"10LF" {
        return false;
    }
    if !is_tag(data, 4) {
        return false;
    }
    let first = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    first <= data.len() - 12
}

/// The whole project. `racks_only`: an FLM body with racks and no channels (the Rack plugins' state).
pub fn parse(bytes: &[u8], racks_only: bool) -> Result<Project, String> {
    if !is_flm_data(bytes) {
        return Err("not an FL Studio Mobile project".into());
    }
    let mut overrun = false;
    let top = chunks_of(bytes, 4, &mut overrun);
    if overrun {
        return Err("the project file is damaged (a chunk runs past its end)".into());
    }
    let mut p = Project::default();
    for c in top {
        match c.tag {
            "HEAD" => read_head(c.body, &mut p),
            "META" => read_meta(c.body, &mut p),
            "TDIV" => {
                if c.body.len() >= 2 && (1..=32).contains(&c.body[0]) && (1..=32).contains(&c.body[1]) {
                    p.numerator = c.body[0] as i32;
                    p.denominator = c.body[1] as i32;
                }
            }
            "KEYB" => {
                let mut r = Reader::new(c.body);
                p.chord_set_json = r.lp32();
            }
            "RACK" => p.racks.push(read_rack(c.body)),
            "CHNL" => p.channels.push(read_channel(c.body)),
            _ => p.unknown_chunks += 1,
        }
    }
    if p.channels.is_empty() && !racks_only {
        return Err("the project has no channels".into());
    }
    Ok(p)
}

// ---------------------------------------------------------------------------
// the writer

struct Writer {
    out: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self { out: Vec::new() }
    }
    fn u8(&mut self, v: u8) {
        self.out.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
    }
    fn text(&mut self, four: &str) {
        self.bytes(&four.as_bytes()[..4.min(four.len())]);
    }
    // a NUL-padded field of `size` bytes (the text cut to size − 1, so it always ends with a NUL)
    fn fixed(&mut self, s: &str, size: usize) {
        let n = s.len().min(size - 1);
        self.bytes(&s.as_bytes()[..n]);
        self.out.resize(self.out.len() + (size - n), 0);
    }
    fn lp32(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.bytes(s.as_bytes());
    }
    fn floats(&mut self, v: &[f32]) {
        for &f in v {
            self.f32(f);
        }
    }
    // a chunk: the tag, a size placeholder, the body, then the size patched
    fn chunk<F: FnOnce(&mut Writer)>(&mut self, tag: &str, body: F) {
        self.text(tag);
        let at = self.out.len();
        self.u32(0);
        body(self);
        let size = (self.out.len() - at - 4) as u32;
        self.out[at..at + 4].copy_from_slice(&size.to_le_bytes());
    }
}

// 16 bytes from a text (FNV-1a, four rounds): the GUIDs FLM keeps per song and channel, made reproducible
fn guid(w: &mut Writer, seed: &str) {
    let mut h: u32 = 2166136261;
    for k in 0..4u32 {
        for c in seed.bytes() {
            h = (h ^ c as u32).wrapping_mul(16777619);
        }
        h = (h ^ k).wrapping_mul(16777619);
        w.u32(h);
    }
}

fn backslashes(s: &str) -> String {
    s.replace('/', "\\")
}

fn write_sample(w: &mut Writer, s: &SampleRef, slot: i32, index: i32) {
    w.text("20LS");
    w.chunk("MAIN", |w| {
        w.u32(0xFFFF_FFFF);
        w.f64(index as f64);
        w.fixed(&s.name, 512);
        w.fixed("", 512);
        w.u8(if s.reverse { 1 } else { 0 });
        w.f64(s.time_shift);
        w.f32(0.5);
        w.u8(s.cut_group.clamp(0, 3) as u8);
        w.u8(if s.polyphonic { 1 } else { 0 });
    });
    w.chunk("LINk", |w| {
        w.i32(if s.slot_id >= 0 { s.slot_id } else { slot });
        w.i32(-1);
        w.u16(0xFFFF);
        w.i32(s.output_channel);
    });
    // the legacy stretch first (FLM 5 still writes both; STR1 wins on read)
    w.chunk("STRC", |w| {
        w.u8(s.stretch_mode as u8);
        w.f64(s.stretch);
        w.f64((s.pitch / 12.0).exp2());
        w.f32((s.pitch / 48.0 + 0.5) as f32);
        w.f32(0.5);
    });
    w.chunk("STR1", |w| {
        w.u8(s.stretch_mode as u8);
        w.f64(s.stretch);
        w.f64(s.pitch);
    });
    if !s.path.is_empty() || !s.root.is_empty() {
        w.chunk("PTH1", |w| {
            let mut t = s.root.clone();
            t.push('\0');
            t += &backslashes(&s.path);
            let n = t.len().min(0xFFFF);
            w.u16(n as u16);
            w.bytes(&t.as_bytes()[..n]);
        });
    }
    w.chunk("PRST", |w| {
        w.lp32(&s.saved_path);
        w.lp32(&backslashes(&s.rel_name));
    });
    let mut p = samplepad::DEFAULTS.to_vec();
    for (k, slot) in p.iter_mut().enumerate() {
        if k < s.params.len() {
            *slot = s.params[k];
        }
    }
    w.chunk("PRMS", |w| w.floats(&p));
}

fn write_module(w: &mut Writer, m: &Module) {
    w.u32(m.module_type);
    w.u32(m.instance_id);
    w.chunk("HEAD", |w| {
        w.u32(m.module_type);
        w.u32(0);
        w.u8(1);
    });
    w.chunk("DESC", |w| {
        w.fixed(if m.desc_name.is_empty() { "Default" } else { m.desc_name.as_str() }, 256);
        w.fixed(if m.desc_folder.is_empty() { "Default" } else { m.desc_folder.as_str() }, 256);
        w.u32(0);
    });
    w.chunk("PRST", |w| {
        w.lp32(&m.preset_file);
        w.lp32(&backslashes(if m.preset_name.is_empty() { "Default/Default" } else { m.preset_name.as_str() }));
    });
    w.chunk("ADD1", |w| {
        w.u8(if m.bypass_flag { 1 } else { 0 });
        w.u8(m.key_low.clamp(0, 127) as u8);
        w.u8(m.key_high.clamp(0, 127) as u8);
    });
    w.chunk("PRMS", |w| w.floats(&m.params));
    let mut reserved = [0.5f32, 1.0, 0.5];
    for (k, slot) in reserved.iter_mut().enumerate() {
        if k < m.reserved.len() {
            *slot = m.reserved[k];
        }
    }
    w.chunk("SMPR", |w| w.floats(&reserved));
    if !m.custom.is_empty() {
        w.chunk("CSTM", |w| w.bytes(&m.custom));
    }
}

fn write_rack(w: &mut Writer, rack: &Rack) {
    w.u32(rack.kind);
    w.text("10KR");
    let mut next: u32 = 1;
    for m in &rack.modules {
        next = next.max(m.instance_id.wrapping_add(1));
    }
    w.chunk("RHED", |w| {
        w.u32(0xFFFF_FFFF);
        w.u32(next);
        w.u32(0);
        w.i32(-1);
    });
    let mut params = [0.853125f32, 0.5, 0.0, 0.0, 0.5, 0.0];
    for (k, slot) in params.iter_mut().enumerate() {
        if k < rack.params.len() {
            *slot = rack.params[k];
        }
    }
    w.chunk("RPRM", |w| w.floats(&params));
    w.chunk("RSMP", |w| {
        w.text("10MS");
        w.u32(rack.kit.len() as u32);
        w.chunk("PADS", |w| {
            for k in 0..22 {
                w.u8(if k < rack.pads.len() { rack.pads[k] } else { k as u8 });
            }
        });
        for (k, sample) in rack.kit.iter().enumerate() {
            w.chunk("SMPl", |w| write_sample(w, sample, k as i32 + 1, k as i32));
        }
    });
    for m in &rack.modules {
        w.chunk("RMOd", |w| write_module(w, m));
    }
    if !rack.cc_links.is_empty() {
        w.chunk("CCLK", |w| {
            for l in &rack.cc_links {
                w.i32(l.cc);
                w.i32(l.module);
                w.i32(l.param);
            }
        });
    }
}

fn write_clip(w: &mut Writer, clip: &Clip) {
    w.u32(clip.start_tick);
    w.text("20LC");
    w.chunk("CLHd", |w| {
        w.f64(clip.length);
        w.f64(clip.loop_length);
        w.f64(clip.offset);
        w.u32(clip.content_id);
        w.f64(clip.source_length);
        w.u8(clip.flag);
    });
    w.chunk("ZOOM", |w| {
        for _ in 0..4 {
            w.f64(0.0);
        }
    });
    if let Some(sample) = &clip.sample {
        w.chunk("CLSm", |w| write_sample(w, sample, 1, -1));
    }
    w.chunk("EVN2", |w| {
        w.u16(20);
        for e in &clip.events {
            w.u32(e.tick);
            w.f64(e.length);
            w.u16(e.key as i16 as u16);
            w.u8(e.velocity);
            w.u8(e.pan);
            w.u16(e.value);
            w.u8(e.repeat as u8);
            w.u8(e.slide);
        }
    });
}

fn write_channel(w: &mut Writer, ch: &Channel, song_seed: &str, index: usize) {
    w.u32(ch.kind);
    w.text("20HC");
    w.chunk("CHHD", |w| {
        w.fixed(&ch.name, 1024);
        w.u32(0);
        w.f64(ch.order);
        w.f32(if ch.hue >= 0.0 { ch.hue.clamp(0.0, 1.0) } else { 0.0 });
        // (inferred view values; FLM 4.7's templates hold these on the master and zeros elsewhere)
        w.f64(if ch.kind == KIND_MASTER { 0.0125 } else { 0.0 });
        w.f64(if ch.kind == KIND_MASTER { 28.0 } else { 0.0 });
        w.u32(ch.header_flags[0]);
        w.u32(ch.header_flags[1]);
        let seed = format!("{song_seed}|channel|{index}|{}", ch.name);
        guid(w, &seed);
        w.i32(ch.channel_id);
        w.lp32(&ch.type_name);
        w.lp32(&ch.user_name);
        w.lp32("");
    });
    for words in &ch.sends {
        w.chunk("SEND", |w| {
            for &x in words {
                w.u32(x);
            }
        });
    }
    for lane in &ch.lanes {
        w.chunk("TRKH", |w| {
            w.chunk("DESc", |w| {
                w.u32(lane.raw_kind);
                w.i32(lane.target_module);
                w.i32(lane.target_param);
                w.f64(lane.swing);
                w.u32(0);
                w.u32(0);
                w.fixed(&lane.name, 1024);
            });
            for clip in &lane.clips {
                w.chunk("CLIP", |w| write_clip(w, clip));
            }
        });
    }
}

pub fn write(p: &Project) -> Vec<u8> {
    let mut w = Writer::new();
    w.text("10LF");
    let seed = format!("{}|{}", p.title, p.created);
    let mut max_id: i32 = 0;
    for c in &p.channels {
        max_id = max_id.max(c.channel_id);
    }
    w.chunk("HEAD", |w| {
        w.u32(1);
        w.u32(0);
        w.fixed(&p.title, 256);
        w.f64(p.tempo);
        w.f64(p.loop_start.min(p.loop_end));
        w.f64(p.loop_start.max(p.loop_end));
        w.f64(0.0);
        // the view (inferred: the playlist's scroll and zoom): a template's zoom, so the song opens framed
        w.f64(0.0);
        w.f64(0.0);
        w.f64(0.00909978337585926);
        w.f64(0.007574860006570816);
        let g = format!("{seed}|song");
        guid(w, &g);
        w.u32(p.root);
        w.u32(p.scale);
        w.u8(if p.key_sharps { 1 } else { 0 });
        w.u8(1);
        w.u32((max_id + 1).clamp(1, 0xFFF) as u32);
        w.lp32(if p.app_version.is_empty() { "5.0.4" } else { p.app_version.as_str() });
    });
    if !p.chord_set_json.is_empty() {
        w.chunk("KEYB", |w| w.lp32(&p.chord_set_json));
    }
    w.chunk("META", |w| {
        w.fixed(&p.created, 256);
        w.f64(p.edit_seconds);
        w.fixed(&p.author, 256);
        w.fixed(if p.original_name.is_empty() { &p.title } else { &p.original_name }, 256);
        w.u8(0);
        w.fixed(&p.notes, 2048);
        w.fixed(&p.saved, 256);
    });
    w.chunk("TDIV", |w| {
        w.u8(p.numerator.clamp(1, 32) as u8);
        w.u8(p.denominator.clamp(1, 32) as u8);
    });
    for (tag, body) in &p.extra_chunks {
        if tag.len() == 4 {
            let tag = tag.clone();
            w.chunk(&tag, |w| w.bytes(body));
        }
    }
    for rack in &p.racks {
        w.chunk("RACK", |w| write_rack(w, rack));
    }
    for (i, ch) in p.channels.iter().enumerate() {
        w.chunk("CHNL", |w| write_channel(w, ch, &seed, i));
    }
    w.out
}

pub fn hue_of_colour(colour: u32) -> f32 {
    if colour == 0 {
        return -1.0;
    }
    let dist = |c: u32| -> i32 {
        let mut d = 0;
        for k in 0..3 {
            let a = ((colour >> (8 * k)) & 0xFF) as i32;
            let b = ((c >> (8 * k)) & 0xFF) as i32;
            d += (a - b) * (a - b);
        }
        d
    };
    let mut best = 0.0f32;
    let mut best_dist = dist(channel_colour(0.0));
    for k in 1..=1000 {
        let h = k as f32 / 1000.0;
        let d = dist(channel_colour(h));
        if d < best_dist {
            best_dist = d;
            best = h;
        }
    }
    best
}

// The rack's own parameters (module instance 0)
pub mod rackparam {
    pub const LEVEL: usize = 0;
    pub const PAN: usize = 1;
    pub const MUTE: usize = 2;
    pub const SOLO: usize = 3;
    pub const PITCH_BEND: usize = 4;
    pub const AFTERTOUCH: usize = 5;
    pub const FIRST_MIDI_CC: usize = 7;
    pub const LAST_MIDI_CC: usize = 7 + 126;
    pub const SEND_ENABLE_BASE: i32 = 0x1000;
    pub const SEND_LEVEL_BASE: i32 = 0x2000;
}

// Module type ids the importer refers to by name
pub mod module {
    pub const MINI_SYNTH: u32 = 0;
    pub const DW_SAMPLER: u32 = 1;
    pub const GM_SYNTH: u32 = 2;
    pub const TRANSISTOR_BASS: u32 = 19;
    pub const SUPER_SAW: u32 = 23;
    pub const SLICER: u32 = 33;
    pub const THREE_OSC: u32 = 39;
    pub const SOUND_FONT: u32 = 52;
    pub const TUNER: u32 = 24;
    pub const ANALYZER: u32 = 26;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Project {
        let mut p = Project::default();
        p.title = "Song".into();
        p.tempo = 140.0;
        p.numerator = 3;
        p.denominator = 4;
        p.root = 9;
        p.scale = 2;
        p.key_sharps = false;
        p.created = "2026-01-02".into();
        p.app_version = "5.0.3".into();
        p.chord_set_json = "{\"x\":1}".into();

        let mut rack = Rack::default();
        rack.kind = KIND_MASTER;
        rack.params = vec![0.25, 0.75];
        rack.pads = (0..22).collect();
        let mut sr = SampleRef::default();
        sr.name = "Kick".into();
        sr.root = "@R@".into();
        sr.path = "Samples/Kick.wav".into();
        sr.saved_path = "/x/y".into();
        sr.rel_name = "kit/kick".into();
        sr.stretch = 2.0;
        sr.pitch = -3.0;
        sr.params = vec![0.1, 0.2, 0.3];
        sr.reverse = true;
        sr.time_shift = 0.5;
        sr.cut_group = 2;
        sr.polyphonic = false;
        rack.kit.push(sr);
        let mut m = Module { module_type: module::SUPER_SAW, instance_id: 7, key_high: 127, ..Default::default() };
        m.desc_name = "Saw".into();
        m.params = vec![1.0, 2.0];
        m.reserved = vec![0.9];
        m.custom = vec![1, 2, 3];
        rack.modules.push(m);
        rack.cc_links.push(CcLink { cc: 7, module: 1, param: 2 });
        p.racks.push(rack);

        let mut ch = Channel { name: "Lead".into(), hue: 0.5, ..Default::default() };
        ch.kind = KIND_NORMAL;
        ch.type_name = "Synth".into();
        ch.user_name = "User".into();
        ch.channel_id = 4;
        ch.sends.push(vec![1, 2, 3, 4]);
        ch.header_flags = [1, 0];
        let mut lane = Lane { raw_kind: 0x103, target_module: 2, target_param: 5, swing: 0.25, name: "Drums".into(), ..Default::default() };
        let mut clip = Clip { start_tick: 128, length: 4.0, loop_length: 2.0, offset: 0.5, content_id: 3, source_length: 8.0, flag: 1, ..Default::default() };
        clip.events.push(Event { tick: 1, length: 0.5, key: 60, velocity: 200, pan: 100, value: 1234, repeat: -2, slide: 1 });
        let mut cs = SampleRef::default();
        cs.name = "Vox".into();
        clip.sample = Some(cs);
        lane.clips.push(clip);
        ch.lanes.push(lane);
        p.channels.push(ch);
        p
    }

    #[test]
    fn write_then_parse() {
        let p = sample();
        let bytes = write(&p);
        assert!(is_flm_data(&bytes));
        let back = parse(&bytes, false).unwrap();
        assert_eq!(back.title, p.title);
        assert_eq!(back.tempo, p.tempo);
        assert_eq!(back.numerator, 3);
        assert_eq!(back.denominator, 4);
        assert_eq!(back.root, 9);
        assert_eq!(back.scale, 2);
        assert!(!back.key_sharps);
        assert_eq!(back.app_version, "5.0.3");
        assert_eq!(back.chord_set_json, "{\"x\":1}");
        assert_eq!(back.racks.len(), 1);
        let rack = &back.racks[0];
        assert_eq!(rack.kind, KIND_MASTER);
        assert_eq!(rack.params[..2], [0.25, 0.75]);
        assert_eq!(rack.kit.len(), 1);
        assert_eq!(rack.kit[0].name, "Kick");
        assert_eq!(rack.kit[0].root, "@R@");
        assert_eq!(rack.kit[0].path, "Samples/Kick.wav");
        assert_eq!(rack.kit[0].saved_path, "/x/y");
        assert_eq!(rack.kit[0].rel_name, "kit/kick");
        assert_eq!(rack.kit[0].stretch, 2.0);
        assert_eq!(rack.kit[0].pitch, -3.0);
        assert_eq!(rack.kit[0].params[..3], [0.1, 0.2, 0.3]);
        assert!(rack.kit[0].reverse);
        assert_eq!(rack.kit[0].time_shift, 0.5);
        assert_eq!(rack.kit[0].cut_group, 2);
        assert!(!rack.kit[0].polyphonic);
        assert_eq!(rack.modules.len(), 1);
        assert_eq!(rack.modules[0].module_type, module::SUPER_SAW);
        assert_eq!(rack.modules[0].desc_name, "Saw");
        assert_eq!(rack.modules[0].params, vec![1.0, 2.0]);
        assert_eq!(rack.modules[0].custom, vec![1, 2, 3]);
        assert_eq!(rack.cc_links[0].cc, 7);
        assert_eq!(back.channels.len(), 1);
        let ch = &back.channels[0];
        assert_eq!(ch.name, "Lead");
        assert_eq!(ch.hue, 0.5);
        assert_eq!(ch.channel_id, 4);
        assert_eq!(ch.sends[0], vec![1, 2, 3, 4]);
        assert_eq!(ch.header_flags, [1, 0]);
        let lane = &ch.lanes[0];
        assert_eq!(lane.raw_kind, 0x103);
        assert_eq!(lane.target_module, 2);
        assert_eq!(lane.target_param, 5);
        assert_eq!(lane.swing, 0.25);
        assert_eq!(lane.kind(), LaneKind::Drums);
        assert!(lane.holds_notes());
        let clip = &lane.clips[0];
        assert_eq!(clip.start_tick, 128);
        assert_eq!(clip.length, 4.0);
        assert_eq!(clip.events[0].key, 60);
        assert_eq!(clip.events[0].repeat, -2);
        assert!(clip.sample.is_some());
    }

    #[test]
    fn rejects_bad_data() {
        assert!(!is_flm_data(b""));
        assert!(!is_flm_data(b"10LFxxxx"));
        assert!(parse(b"nope nope nope", false).is_err());
        // FlmImport182cTests.inc flm182c_rejects_damaged_files: a FLhd stub is not a project
        assert!(parse(b"FLhd\x06\x00\x00\x00\x00\x00\x00\x00", false).is_err());
        // ... a cut file fails cleanly
        let bytes = write(&sample());
        for cut in [0usize, 63, 200, bytes.len() / 2, bytes.len() - 1] {
            let _ = parse(&bytes[..cut.min(bytes.len())], false);
        }
        assert!(parse(&bytes[..bytes.len() - 40], false).is_err());
    }

    #[test]
    fn damaged_bytes_never_panic() {
        // FlmImport182cTests.inc flm182c_rejects_damaged_files: 300 rounds of 12 random byte changes
        let base = write(&sample());
        let mut rng = 182u64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for _ in 0..300 {
            let mut noisy = base.clone();
            for _ in 0..12 {
                let at = 4 + (next() as usize) % (noisy.len() - 4);
                noisy[at] = next() as u8;
            }
            let _ = parse(&noisy, false);
        }
    }

    #[test]
    fn module_registry() {
        assert_eq!(module_name(39), Some("3x Osc"));
        assert_eq!(module_name(999), None);
        assert_eq!(module_category(39), ModuleCategory::Generator);
        assert!(is_generator(module::SLICER));
        assert_eq!(module_category(999), ModuleCategory::Unknown);
        // FlmImport182cTests.inc flm182c_reads_the_structure, exact registry checks
        assert_eq!(module_name(0), Some("MiniSynth"));
        assert_eq!(module_name(52), Some("SoundFont Player"));
        assert_eq!(module_name(17), None);
        assert!(is_generator(23));
        assert!(!is_generator(35));
        assert_eq!(module_category(51), ModuleCategory::NoteEffect);
    }

    #[test]
    fn colour_round_trip() {
        for k in 0..=10 {
            let hue = k as f32 / 10.0;
            let colour = channel_colour(hue);
            assert_eq!(colour >> 24, 0xFF);
            let back = hue_of_colour(colour);
            assert!((back - hue).abs() <= 0.002, "{hue} -> {back}");
        }
        assert_eq!(hue_of_colour(0), -1.0);
    }

    #[test]
    fn channels_only_check() {
        let mut p = Project::default();
        p.racks.push(Rack::default());
        let bytes = write(&p);
        assert!(parse(&bytes, false).is_err());
        assert!(parse(&bytes, true).is_ok());
    }
}
