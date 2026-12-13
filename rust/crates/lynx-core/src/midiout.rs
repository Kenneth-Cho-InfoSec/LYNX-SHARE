//! FL's MIDI Out generator: its state (the `0xD5` blob), the messages its knobs, patch and reset send,
//! its presets and "Import MIDI data" layout.
//! Port of `src/core/MidiOut.cpp` (the instrument factory that needs the engine is not ported here).

pub const CONTROL_COUNT: usize = 72;
pub const PAGE_COUNT: usize = 8;
pub const KNOBS_PER_PAGE: usize = 9;
pub const PROGRAM_PARAM: i32 = 0; // FL's parameter 0: the patch; parameter 1 + i: control i

pub const RESET_PITCH: i32 = 1;
pub const RESET_BEND_RANGE: i32 = 2;
pub const RESET_CUT_NOTES: i32 = 4;
pub const RESET_PAN: i32 = 8;
pub const RESET_VOLUME: i32 = 16;
pub const RESET_PROGRAM: i32 = 32;
pub const RESET_ALL: i32 = 63;

pub type Message = u32;

// --- FL's byte layout ---

struct Reader<'a> {
    d: &'a [u8],
    pos: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    fn new(d: &'a [u8]) -> Self {
        Self { d, pos: 0, ok: true }
    }

    fn i32(&mut self) -> i32 {
        if self.pos + 4 > self.d.len() {
            self.ok = false;
            return 0;
        }
        let v = i32::from_le_bytes(self.d[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        v
    }

    fn u8(&mut self) -> u8 {
        if self.pos >= self.d.len() {
            self.ok = false;
            return 0;
        }
        let v = self.d[self.pos];
        self.pos += 1;
        v
    }

    // FL's string: a length byte (0xFF: a 32-bit length follows), then the UTF-8 bytes; trailing control
    // characters are dropped on reading (FL does the same)
    fn str(&mut self) -> String {
        let mut n = self.u8() as usize;
        if n == 0xff {
            n = self.i32() as u32 as usize;
        }
        if !self.ok || self.pos + n > self.d.len() || n > 1usize << 20 {
            self.ok = false;
            return String::new();
        }
        let mut s = self.d[self.pos..self.pos + n].to_vec();
        self.pos += n;
        while let Some(&last) = s.last() {
            if last < 0x20 {
                s.pop();
            } else {
                break;
            }
        }
        String::from_utf8_lossy(&s).into_owned()
    }
}

fn put_i32(d: &mut Vec<u8>, v: i32) {
    d.extend_from_slice(&v.to_le_bytes());
}

fn put_str(d: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    if b.len() < 0xff {
        d.push(b.len() as u8);
    } else {
        d.push(0xff);
        put_i32(d, b.len() as i32);
    }
    d.extend_from_slice(b);
}

fn clamp_value(c: &Control, v: i32) -> i32 {
    // FL: the value is raised to min, then lowered to max
    v.max(c.min).min(c.max)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Type {
    #[default]
    Cc = 0,
    Rpn = 1,
    Nrpn = 2,
    Aftertouch = 3,
    Note = 4,
}

impl Type {
    fn from_i32(v: i32) -> Type {
        match v.clamp(0, 4) {
            0 => Type::Cc,
            1 => Type::Rpn,
            2 => Type::Nrpn,
            3 => Type::Aftertouch,
            _ => Type::Note,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub number: i32, // −1 = unassigned
    pub active: bool,
    pub r#type: Type,
    pub min: i32,
    pub max: i32,
    pub channel: i32, // MIDI channel override 0…15; −1 = the MIDI Out's channel
    pub note_off: i32,
    pub name: String,
    pub short_name: String,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            number: -1,
            active: false,
            r#type: Type::Cc,
            min: 0,
            max: 127,
            channel: -1,
            note_off: 0,
            name: String::new(),
            short_name: String::new(),
        }
    }
}

impl Control {
    pub fn assigned(&self) -> bool {
        self.number >= 0
    }
    pub fn sends(&self) -> bool {
        self.number >= 0 && self.active
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    pub channel: i32,
    pub reserved: i32,
    pub bank_msb: i32,
    pub bank_lsb: i32,
    pub page: i32,
    pub port: i32,
    pub send_pan_vol_pitch: bool,
    pub map_note_colour: bool,
    pub program: i32,
    pub values: [i32; CONTROL_COUNT],
    pub controls: [Control; CONTROL_COUNT],
    pub page_names: [String; PAGE_COUNT],
    pub reset_flags: i32,
}

impl State {
    pub fn new() -> Self {
        Self {
            version: 7,
            channel: 0,
            reserved: -1,
            bank_msb: -1,
            bank_lsb: -1,
            page: 0,
            port: 0,
            send_pan_vol_pitch: true,
            map_note_colour: false,
            program: 0,
            values: [0; CONTROL_COUNT],
            controls: std::array::from_fn(|_| Control::default()),
            page_names: std::array::from_fn(|p| format!("Page {}", p + 1)),
            reset_flags: RESET_ALL,
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

pub fn parse(data: &[u8]) -> Option<State> {
    let mut r = Reader::new(data);
    let mut s = State::new();
    s.version = r.i32();
    if !r.ok || s.version < 0 || s.version > 64 {
        return None;
    }
    // the header block: 20 bytes before version 2, 24 before version 4, then 26 (the two option bytes)
    let v = s.version;
    let header_bytes = ((6 - if v < 2 { 1 } else { 0 }) * 4 + if v > 3 { 2 } else { 0 }) as usize;
    if r.pos + header_bytes > data.len() {
        return None;
    }
    // (a state that does not hold the option bytes keeps "Send pan, volume and pitch" on, as FL loads it)
    s.send_pan_vol_pitch = true;
    s.map_note_colour = false;
    s.channel = r.i32();
    s.reserved = r.i32();
    s.bank_msb = r.i32();
    s.bank_lsb = r.i32();
    s.page = r.i32();
    if header_bytes >= 24 {
        s.port = r.i32();
    }
    if header_bytes >= 26 {
        s.send_pan_vol_pitch = r.u8() != 0;
        s.map_note_colour = r.u8() != 0;
    }
    // (a cut-short state keeps its header: the rest stays at the defaults)
    let header_ok = r.ok;
    let program = r.i32();
    if r.ok {
        s.program = program;
    }
    for value in s.values.iter_mut() {
        let v = r.i32();
        if r.ok {
            *value = v;
        }
    }
    if !header_ok {
        return None;
    }
    let complete = r.ok;
    s.channel = s.channel.clamp(0, 15);
    s.port = s.port.clamp(0, 255);
    s.page = s.page.clamp(0, PAGE_COUNT as i32 - 1);
    s.program = s.program.clamp(0, 128);
    s.bank_msb = if s.bank_msb < 0 { -1 } else { s.bank_msb.min(127) };
    s.bank_lsb = if s.bank_lsb < 0 { -1 } else { s.bank_lsb.min(127) };
    // before version 6 the reset options follow "Send pan, volume and pitch" (cut notes always on)
    if v <= 5 {
        s.reset_flags = (if s.send_pan_vol_pitch {
            RESET_PITCH | RESET_BEND_RANGE | RESET_PAN | RESET_VOLUME | RESET_PROGRAM
        } else {
            0
        }) | RESET_CUT_NOTES;
    }
    if !complete {
        return Some(s);
    }

    // the controls that differ from the default: index, then 16 (version < 3), 20 (< 7) or 24 bytes, then
    // two strings
    let record_words = if v < 3 { 4 } else if v < 7 { 5 } else { 6 };
    for _ in 0..=CONTROL_COUNT {
        let index = r.u8();
        if !r.ok {
            return Some(s); // (an old state may end here)
        }
        if index == 0xff {
            break;
        }
        let mut w: [i32; 6] = [-1, 0, 0, 127, -1, 0];
        for k in 0..record_words {
            w[k] = r.i32();
        }
        if record_words < 6 {
            w[5] = w[2]; // (FL: before version 7 the note-off value is the minimum)
        }
        let c = Control {
            number: if w[0] == -1 { -1 } else { w[0] & 0x7fffffff },
            active: w[0] != -1 && w[0] >= 0,
            r#type: Type::from_i32(w[1]),
            min: w[2],
            max: w[3],
            channel: if w[4] < 0 { -1 } else { w[4].min(15) },
            note_off: w[5],
            name: r.str(),
            short_name: r.str(),
        };
        if !r.ok {
            return None;
        }
        if (index as usize) < CONTROL_COUNT {
            s.controls[index as usize] = c;
        }
    }
    for name in s.page_names.iter_mut() {
        let n = r.str();
        if !r.ok {
            return Some(s);
        }
        *name = n;
    }
    if v > 5 {
        let off = r.i32();
        if r.ok {
            s.reset_flags = !off & RESET_ALL; // (FL writes the options inverted: a set bit = the option is off)
        }
    }
    Some(s)
}

pub fn write(s: &State) -> Vec<u8> {
    let mut d: Vec<u8> = Vec::with_capacity(400);
    put_i32(&mut d, 7);
    put_i32(&mut d, s.channel.clamp(0, 15));
    put_i32(&mut d, s.reserved);
    put_i32(&mut d, s.bank_msb);
    put_i32(&mut d, s.bank_lsb);
    put_i32(&mut d, s.page.clamp(0, PAGE_COUNT as i32 - 1));
    put_i32(&mut d, s.port.clamp(0, 255));
    d.push(if s.send_pan_vol_pitch { 1 } else { 0 });
    d.push(if s.map_note_colour { 1 } else { 0 });
    put_i32(&mut d, s.program.clamp(0, 128));
    for value in s.values {
        put_i32(&mut d, value);
    }
    for (i, c) in s.controls.iter().enumerate() {
        if !c.assigned() && c.name.is_empty() && c.short_name.is_empty() {
            continue;
        }
        d.push(i as u8);
        put_i32(
            &mut d,
            if !c.assigned() {
                -1
            } else if c.active {
                c.number & 0x7fffffff
            } else {
                ((c.number as u32) | 0x8000_0000) as i32
            },
        );
        put_i32(&mut d, c.r#type as i32);
        put_i32(&mut d, c.min);
        put_i32(&mut d, c.max);
        put_i32(&mut d, c.channel);
        put_i32(&mut d, c.note_off);
        put_str(&mut d, &c.name);
        put_str(&mut d, &c.short_name);
    }
    d.push(0xff);
    for name in &s.page_names {
        put_str(&mut d, name);
    }
    put_i32(&mut d, !s.reset_flags & RESET_ALL);
    d
}

pub fn state_of(state: &[u8]) -> State {
    parse(state).unwrap_or_default()
}

pub fn state_from_fst(b: &[u8]) -> Vec<u8> {
    if b.len() < 22 || &b[..4] != b"FLhd" {
        return Vec::new();
    }
    let header_size = i32::from_le_bytes(b[4..8].try_into().unwrap());
    let mut pos = 8 + header_size.max(0) as usize;
    if pos + 8 > b.len() || &b[pos..pos + 4] != b"FLdt" {
        return Vec::new();
    }
    pos += 8;
    while pos < b.len() {
        let id = b[pos];
        pos += 1;
        let mut len: usize = 0;
        if id < 64 {
            len = 1;
        } else if id < 128 {
            len = 2;
        } else if id < 192 {
            len = 4;
        } else {
            let mut shift = 0;
            while pos < b.len() {
                let c = b[pos];
                pos += 1;
                len |= ((c & 0x7f) as usize) << shift;
                shift += 7;
                if (c & 0x80) == 0 || shift > 28 {
                    break;
                }
            }
        }
        if pos + len > b.len() {
            return Vec::new();
        }
        if id == 0xD5 {
            return b[pos..pos + len].to_vec();
        }
        pos += len;
    }
    Vec::new()
}

pub fn write_fst(state: &State) -> Vec<u8> {
    // FL's own preset layout: header FLhd (format 0x30, 2, 96 PPQ), then FLdt with the version text (0xC7),
    // the plugin name (0xC9) and the state (0xD5)
    let mut events: Vec<u8> = Vec::new();
    let mut text = |id: u8, data: &[u8]| {
        events.push(id);
        let mut n = data.len();
        loop {
            let mut c = (n & 0x7f) as u8;
            n >>= 7;
            if n != 0 {
                c |= 0x80;
            }
            events.push(c);
            if n == 0 {
                break;
            }
        }
        events.extend_from_slice(data);
    };
    text(0xC7, b"2.9.0\0");
    text(0xC9, b"MIDI out\0");
    text(0xD5, &write(state));
    let mut out: Vec<u8> = vec![
        b'F', b'L', b'h', b'd', 6, 0, 0, 0, 0x30, 0, 2, 0, 96, 0, b'F', b'L', b'd', b't',
    ];
    let n = events.len() as u32;
    for i in 0..4 {
        out.push((n >> (8 * i)) as u8);
    }
    out.extend_from_slice(&events);
    out
}

pub fn value_from_normal(c: &Control, normal: f32) -> i32 {
    let mut normal = normal;
    if !normal.is_finite() {
        normal = 0.0;
    }
    normal = normal.clamp(0.0, 1.0);
    c.min + (normal as f64 * (c.max - c.min) as f64).round() as i32
}

pub fn normal_from_value(c: &Control, value: i32) -> f32 {
    if c.max == c.min {
        return 0.0;
    }
    (((value - c.min) as f64 / (c.max - c.min) as f64) as f32).clamp(0.0, 1.0)
}

pub fn program_from_normal(normal: f32) -> i32 {
    ((if normal.is_finite() { normal } else { 0.0 }).clamp(0.0, 1.0) as f64 * 128.0).round() as i32
}

pub fn normal_from_program(program: i32) -> f32 {
    program.clamp(0, 128) as f32 / 128.0
}

pub fn param_value(s: &State, k: i32) -> f32 {
    if k == PROGRAM_PARAM {
        return normal_from_program(s.program);
    }
    if k < 1 || k > CONTROL_COUNT as i32 {
        return 0.0;
    }
    let i = (k - 1) as usize;
    normal_from_value(&s.controls[i], s.values[i])
}

pub fn set_param_value(s: &mut State, k: i32, normal: f32) -> bool {
    if k == PROGRAM_PARAM {
        s.program = program_from_normal(normal);
        return true;
    }
    if k < 1 || k > CONTROL_COUNT as i32 {
        return false;
    }
    let i = (k - 1) as usize;
    s.values[i] = value_from_normal(&s.controls[i], normal);
    if s.controls[i].assigned() {
        s.controls[i].active = true;
    }
    true
}

pub fn param_name(s: &State, k: i32) -> String {
    if k == PROGRAM_PARAM {
        return "Patch".to_string();
    }
    if k < 1 || k > CONTROL_COUNT as i32 {
        return String::new();
    }
    let l = label(&s.controls[(k - 1) as usize]);
    if l.is_empty() {
        format!("Control {k}")
    } else {
        l
    }
}

pub fn type_name(t: Type) -> &'static str {
    match t {
        Type::Cc => "CC",
        Type::Rpn => "RPN",
        Type::Nrpn => "NRPN",
        Type::Aftertouch => "Channel aftertouch",
        Type::Note => "Note",
    }
}

pub fn label(c: &Control) -> String {
    if !c.assigned() {
        return String::new();
    }
    if !c.short_name.is_empty() {
        return c.short_name.clone();
    }
    if !c.name.is_empty() {
        return c.name.clone();
    }
    if c.r#type == Type::Aftertouch {
        return "Aftertouch".to_string();
    }
    format!("{} {}", type_name(c.r#type), c.number)
}

pub fn description(c: &Control) -> String {
    if !c.assigned() {
        return String::new();
    }
    let mut s = c.name.clone();
    let mut add = |part: String| {
        if !s.is_empty() {
            s.push(' ');
        }
        s += &part;
    };
    if c.r#type == Type::Aftertouch {
        add(type_name(c.r#type).to_string());
    } else {
        add(format!("{} {}", type_name(c.r#type), c.number));
    }
    if c.channel >= 0 {
        add(format!("Chan #{}", c.channel + 1));
    }
    s
}

pub fn pack(status: i32, d1: i32, d2: i32) -> Message {
    (status & 0xff) as u32 | (((d1 & 127) as u32) << 8) | (((d2 & 127) as u32) << 16)
}

pub fn control_messages(s: &State, i: i32, value: i32, held: &mut i32) -> Vec<Message> {
    let mut out = Vec::new();
    if i < 0 || i >= CONTROL_COUNT as i32 {
        return out;
    }
    let c = &s.controls[i as usize];
    if !c.sends() {
        return out;
    }
    let ch = (if c.channel >= 0 { c.channel } else { s.channel }) & 15;
    let v = clamp_value(c, value);
    let wide = c.max >= 128;
    match c.r#type {
        Type::Cc => {
            if !wide {
                out.push(pack(0xB0 | ch, c.number, v));
            } else {
                out.push(pack(0xB0 | ch, c.number, v >> 7));
                out.push(pack(0xB0 | ch, c.number + 32, v & 127));
            }
        }
        Type::Rpn | Type::Nrpn => {
            let rpn = c.r#type == Type::Rpn;
            out.push(pack(0xB0 | ch, if rpn { 101 } else { 99 }, c.number >> 7));
            out.push(pack(0xB0 | ch, if rpn { 100 } else { 98 }, c.number & 127));
            if !wide {
                out.push(pack(0xB0 | ch, 6, v));
            } else {
                out.push(pack(0xB0 | ch, 6, v >> 7));
                out.push(pack(0xB0 | ch, 38, v & 127));
            }
        }
        Type::Aftertouch => out.push(pack(0xD0 | ch, v, 0)),
        Type::Note => {
            // the value picks the key, the number is the velocity; the note-off value only ends the held note
            if *held >= 0 && (*held != v || v == c.note_off) {
                out.push(pack(0x80 | ch, *held, c.number));
                *held = -1;
            }
            if *held != v && v != c.note_off && (0..128).contains(&v) {
                *held = v;
                out.push(pack(0x90 | ch, v, c.number));
            }
        }
    }
    out
}

pub fn program_messages(s: &State) -> Vec<Message> {
    if s.program <= 0 || (s.reset_flags & RESET_PROGRAM) == 0 {
        return Vec::new();
    }
    vec![pack(0xC0 | (s.channel & 15), s.program - 1, 0)]
}

pub fn reset_all_controllers(s: &State) -> Message {
    pack(0xB0 | (s.channel & 15), 121, 0)
}

pub fn reset_messages(s: &State, pan: i32, volume: i32, bend: i32, held: &mut [i32; CONTROL_COUNT]) -> Vec<Message> {
    let ch = s.channel & 15;
    let mut out = Vec::new();
    if (s.reset_flags & RESET_BEND_RANGE) != 0 {
        // RPN 0 (pitch bend range) = 12 semitones
        out.push(pack(0xB0 | ch, 101, 0));
        out.push(pack(0xB0 | ch, 100, 0));
        out.push(pack(0xB0 | ch, 6, 12));
    }
    if s.bank_msb >= 0 {
        out.push(pack(0xB0 | ch, 0, s.bank_msb));
    }
    if s.bank_lsb >= 0 {
        out.push(pack(0xB0 | ch, 32, s.bank_lsb));
    }
    if pan > 0 && (s.reset_flags & RESET_PAN) != 0 {
        out.push(pack(0xB0 | ch, 10, pan));
    }
    if volume > 0 && (s.reset_flags & RESET_VOLUME) != 0 {
        out.push(pack(0xB0 | ch, 7, volume));
    }
    if bend > 0 && (s.reset_flags & RESET_PITCH) != 0 {
        out.push(pack(0xE0 | ch, bend & 127, (bend >> 7) & 127));
    }
    out.extend(program_messages(s));
    for i in 0..CONTROL_COUNT {
        out.extend(control_messages(s, i as i32, s.values[i], &mut held[i]));
    }
    out
}

pub fn pan_value(pan: f32) -> i32 {
    ((((pan.clamp(-1.0, 1.0) as f64) + 1.0) * 64.0).round() as i32).clamp(0, 127)
}

pub fn volume_value(volume: f32) -> i32 {
    ((volume.clamp(0.0, 1.0) as f64 * 128.0).round() as i32).clamp(0, 127)
}

pub fn bend_value(cents: f32) -> i32 {
    // FL: 8192 + cents · 8192 / 1200, held to 0…16383
    (8192 + (cents as f64 * 8192.0 / 1200.0).round() as i32).clamp(0, 16383)
}

pub fn import_track_state() -> State {
    let mut s = State::new();
    s.version = 7;
    struct Def {
        index: usize,
        cc: i32,
        name: &'static str,
        short_name: &'static str,
    }
    const DEFS: [Def; 12] = [
        Def { index: 0, cc: 1, name: "Modulation wheel", short_name: "Mod" },
        Def { index: 1, cc: 2, name: "Breath control", short_name: "Breath" },
        Def { index: 2, cc: 4, name: "Foot controller", short_name: "Foot" },
        Def { index: 3, cc: 5, name: "Portamento time", short_name: "Port. Time" },
        Def { index: 4, cc: 91, name: "Reverb send level", short_name: "Reverb" },
        Def { index: 5, cc: 93, name: "Chorus send level", short_name: "Chorus" },
        Def { index: 9, cc: 64, name: "Damper pedal", short_name: "Damper" },
        Def { index: 10, cc: 65, name: "Portamento", short_name: "Porta." },
        Def { index: 11, cc: 66, name: "Sustenuto", short_name: "Sustenuto" },
        Def { index: 12, cc: 67, name: "Soft pedal", short_name: "Soft pedal" },
        Def { index: 13, cc: 68, name: "Legato Footswitch", short_name: "Legato" },
        Def { index: 14, cc: 69, name: "Hold 2", short_name: "Hold 2" },
    ];
    for d in DEFS {
        let c = &mut s.controls[d.index];
        c.number = d.cc;
        c.active = false;
        c.name = d.name.to_string();
        c.short_name = d.short_name.to_string();
    }
    s.program = 1; // (FL's file selects patch 1)
    s.page_names[0] = "Basic controllers".to_string();
    s.page_names[1] = "Boolean controllers".to_string();
    s
}

pub fn import_param_for_cc(cc: i32) -> i32 {
    match cc {
        1 => 1,
        2 => 2,
        4 => 3,
        5 => 4,
        91 => 5,
        93 => 6,
        64..=69 => 10 + (cc - 64),
        _ => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cc(number: i32, min: i32, max: i32) -> Control {
        Control { number, active: true, min, max, ..Default::default() }
    }

    #[test]
    fn midi_out_state_round_trips() {
        let mut s = State::new();
        s.channel = 3;
        s.bank_msb = 2;
        s.bank_lsb = -1;
        s.page = 1;
        s.port = 7;
        s.send_pan_vol_pitch = false;
        s.map_note_colour = true;
        s.program = 42;
        s.values[10] = 99;
        s.controls[10] = cc(74, 0, 127);
        s.controls[10].name = "Cutoff".into();
        s.controls[10].short_name = "Cut".into();
        s.controls[11] = cc(300, 0, 16383);
        s.controls[11].r#type = Type::Nrpn;
        s.controls[11].active = false; // (FL: bit 31 of the number)
        s.controls[11].channel = 9;
        s.page_names[1] = "Filter".into();
        s.reset_flags = RESET_PAN | RESET_CUT_NOTES;
        let bytes = write(&s);
        let back = parse(&bytes);
        assert_eq!(back, Some(s.clone()));
        // FL's writer: version 7, the header, 73 values, only the non-default controls, the page names, inverted options
        let version = i32::from_le_bytes(bytes[0..4].try_into().unwrap());
        assert_eq!(version, 7);
        assert!(bytes[28] == 0 && bytes[29] == 1);
        let records = 30 + 73 * 4;
        assert_eq!(bytes[records], 10);
        let number = i32::from_le_bytes(bytes[records + 1 + 24 + 7 + 4 + 1..records + 1 + 24 + 7 + 4 + 5].try_into().unwrap());
        assert_eq!(bytes[records + 1 + 24 + 7 + 4], 11);
        assert_eq!(number as u32, 300u32 | 0x8000_0000);
        // the .fst holds the same state
        assert_eq!(parse(&state_from_fst(&write_fst(&s))), Some(s));
    }

    #[test]
    fn midi_out_control_messages_are_fls() {
        let mut s = State::new();
        s.channel = 2;
        let mut held = -1;
        s.controls[0] = cc(74, 0, 127);
        assert_eq!(control_messages(&s, 0, 100, &mut held), vec![pack(0xB2, 74, 100)]);
        assert_eq!(control_messages(&s, 0, 300, &mut held), vec![pack(0xB2, 74, 127)]);
        s.controls[0].active = false;
        assert!(control_messages(&s, 0, 10, &mut held).is_empty());
        // 14-bit CC: MSB on the number, LSB on number + 32
        s.controls[1] = cc(1, 0, 16383);
        assert_eq!(control_messages(&s, 1, 8193, &mut held), vec![pack(0xB2, 1, 64), pack(0xB2, 33, 1)]);
        // RPN / NRPN with the channel override
        s.controls[2] = cc(0x0102, 0, 127);
        s.controls[2].r#type = Type::Rpn;
        s.controls[2].channel = 15;
        assert_eq!(
            control_messages(&s, 2, 5, &mut held),
            vec![pack(0xBF, 101, 2), pack(0xBF, 100, 2), pack(0xBF, 6, 5)]
        );
        s.controls[3] = cc(7, 0, 16383);
        s.controls[3].r#type = Type::Nrpn;
        assert_eq!(
            control_messages(&s, 3, 129, &mut held),
            vec![pack(0xB2, 99, 0), pack(0xB2, 98, 7), pack(0xB2, 6, 1), pack(0xB2, 38, 1)]
        );
        s.controls[4] = cc(0, 0, 127);
        s.controls[4].r#type = Type::Aftertouch;
        assert_eq!(control_messages(&s, 4, 33, &mut held), vec![pack(0xD2, 33, 0)]);
        // Note: the value is the key, the number the velocity; the note-off value only ends it
        s.controls[5] = cc(90, 0, 127);
        s.controls[5].r#type = Type::Note;
        s.controls[5].note_off = 0;
        held = -1;
        assert_eq!(control_messages(&s, 5, 60, &mut held), vec![pack(0x92, 60, 90)]);
        assert_eq!(held, 60);
        assert_eq!(control_messages(&s, 5, 62, &mut held), vec![pack(0x82, 60, 90), pack(0x92, 62, 90)]);
        assert_eq!(control_messages(&s, 5, 0, &mut held), vec![pack(0x82, 62, 90)]);
        assert_eq!(held, -1);
        assert_eq!(label(&s.controls[0]), "CC 74");
        assert_eq!(label(&s.controls[4]), "Aftertouch");
        assert!(label(&Control::default()).is_empty());
        assert_eq!(description(&s.controls[2]), "RPN 258 Chan #16");
    }

    #[test]
    fn midi_out_reset_sends_fls_order() {
        let mut s = State::new();
        s.channel = 0;
        s.bank_msb = 1;
        s.bank_lsb = 2;
        s.program = 5;
        s.controls[0] = cc(74, 0, 127);
        s.values[0] = 20;
        s.controls[1] = cc(71, 0, 127);
        s.controls[1].active = false;
        let mut held = [-1; CONTROL_COUNT];
        let out = reset_messages(&s, 64, 100, 8192, &mut held);
        assert_eq!(
            out,
            vec![
                pack(0xB0, 101, 0),
                pack(0xB0, 100, 0),
                pack(0xB0, 6, 12),
                pack(0xB0, 0, 1),
                pack(0xB0, 32, 2),
                pack(0xB0, 10, 64),
                pack(0xB0, 7, 100),
                pack(0xE0, 0, 64),
                pack(0xC0, 4, 0),
                pack(0xB0, 74, 20),
            ]
        );
        // the options off: only the bank and the active controls
        s.reset_flags = 0;
        let out = reset_messages(&s, 64, 100, 8192, &mut held);
        assert_eq!(out, vec![pack(0xB0, 0, 1), pack(0xB0, 32, 2), pack(0xB0, 74, 20)]);
        assert_eq!(reset_all_controllers(&s), pack(0xB0, 121, 0));
        assert_eq!(pan_value(0.0), 64);
        assert_eq!(volume_value(0.78125), 100);
        assert_eq!(bend_value(0.0), 8192);
        assert_eq!(bend_value(1200.0), 16383);
    }

    #[test]
    fn midi_out_import_track_state_is_fls_miditrack_fst() {
        let s = import_track_state();
        assert_eq!(import_param_for_cc(1), 1);
        assert_eq!(import_param_for_cc(93), 6);
        assert_eq!(import_param_for_cc(64), 10);
        assert_eq!(import_param_for_cc(69), 15);
        assert_eq!(import_param_for_cc(7), -1);
        assert_eq!(import_param_for_cc(10), -1);
        assert_eq!(import_param_for_cc(74), -1);
        for cc in [1, 2, 4, 5, 91, 93, 64, 65, 66, 67, 68, 69] {
            let c = &s.controls[(import_param_for_cc(cc) - 1) as usize];
            assert!(c.number == cc && !c.active && !c.name.is_empty());
        }
    }
}
