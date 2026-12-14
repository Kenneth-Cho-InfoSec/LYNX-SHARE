//! Shared VFX types (`core/Vfx.h`): voices, events, the transport and the processor interface.
//! Only the part the ported VFX units use is here (currently the Sequencer, `vfx_sequencer.rs`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    KeyMapper,
    ColorMapper,
    Envelope,
    KeyboardSplitter,
    LevelScaler,
    Sequencer,
    Script,
}

pub const KIND_COUNT: usize = 7;

// FL's order (Vfx.h allKinds)
pub const ALL_KINDS: [Kind; KIND_COUNT] = [
    Kind::ColorMapper,
    Kind::Envelope,
    Kind::KeyMapper,
    Kind::KeyboardSplitter,
    Kind::LevelScaler,
    Kind::Script,
    Kind::Sequencer,
];

impl Kind {
    pub fn from_index(index: u32) -> Option<Self> {
        match index {
            0 => Some(Kind::KeyMapper),
            1 => Some(Kind::ColorMapper),
            2 => Some(Kind::Envelope),
            3 => Some(Kind::KeyboardSplitter),
            4 => Some(Kind::LevelScaler),
            5 => Some(Kind::Sequencer),
            6 => Some(Kind::Script),
            _ => None,
        }
    }

    pub fn index(self) -> u32 {
        self as u32
    }
}

/// FL's plugin name ("VFX Key Mapper"), which LYNX shows too
pub fn fl_name(kind: Kind) -> &'static str {
    match kind {
        Kind::KeyMapper => "VFX Key Mapper",
        Kind::ColorMapper => "VFX Color Mapper",
        Kind::Envelope => "VFX Envelope",
        Kind::KeyboardSplitter => "VFX Keyboard Splitter",
        Kind::LevelScaler => "VFX Level Scaler",
        Kind::Sequencer => "VFX Sequencer",
        Kind::Script => "VFX Script",
    }
}

pub fn kind_of_fl_name(name: &str) -> Option<Kind> {
    ALL_KINDS.into_iter().find(|&k| fl_name(k).eq_ignore_ascii_case(name))
}

/// FL's voice properties (the note's own, as the Piano roll / the channel give them)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    pub key: i32,       // 0…127 (MIDI; 60 = C4, FL's C5)
    pub velocity: f32,  // 0..1
    pub pan: f32,       // −1..1
    pub cents: f32,     // fine pitch, cents
    pub mod_x: f32,
    pub mod_y: f32, // 0..1, 0.5 = none
    pub release: f32, // release velocity 0..1
    pub colour: i32,  // note colour group 0…15 (= MIDI channel)
    pub porta: bool,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            key: 60,
            velocity: 100.0 / 128.0,
            pan: 0.0,
            cents: 0.0,
            mod_x: 0.5,
            mod_y: 0.5,
            release: 0.5,
            colour: 0,
            porta: false,
        }
    }
}

/// A voice property a processor changes while the voice sounds (VFX Envelope)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prop {
    Velocity,
    Pitch,
    Pan,
    ModX,
    ModY,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventType {
    On,
    Off,
    Prop,
    Program,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub typ: EventType,
    pub offset: i32, // sample within the block
    pub output: i32, // output port 0… (inputs: 0)
    pub id: i32,     // voice id: an off / prop names the on it belongs to (inputs: the host's key + colour)
    pub voice: Voice, // on: the whole voice; off / prop: key and colour
    pub prop: Prop,
    pub value: f32,
}

impl Default for Event {
    fn default() -> Self {
        Self {
            typ: EventType::On,
            offset: 0,
            output: 0,
            id: 0,
            voice: Voice::default(),
            prop: Prop::Velocity,
            value: 0.0,
        }
    }
}

/// The id of a host voice (an input event's id): its key and colour
pub fn input_id(key: i32, colour: i32) -> i32 {
    (colour & 15) * 128 + (key & 127)
}

/// A program change event
pub fn program_event(program: i32, offset: i32) -> Event {
    Event {
        typ: EventType::Program,
        offset,
        value: program.clamp(0, 127) as f32,
        ..Event::default()
    }
}

/// Fixed-capacity event list (never allocates on the audio thread; extra events are dropped)
#[derive(Clone, Debug)]
pub struct EventList {
    events: Vec<Event>,
}

impl EventList {
    pub const CAPACITY: usize = 1024;

    pub fn new() -> Self {
        Self { events: Vec::with_capacity(Self::CAPACITY) }
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }

    pub fn add(&mut self, e: Event) {
        if self.events.len() < Self::CAPACITY {
            self.events.push(e);
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn get(&self, i: usize) -> Option<&Event> {
        self.events.get(i)
    }

    pub fn as_slice(&self) -> &[Event] {
        &self.events
    }

    /// Stable insertion sort in place; an "off" goes before an "on" on the same sample
    pub fn sort_by_offset(&mut self) {
        fn before(a: &Event, b: &Event) -> bool {
            if a.offset != b.offset {
                return a.offset < b.offset;
            }
            a.typ == EventType::Off && b.typ != EventType::Off
        }
        for i in 1..self.events.len() {
            let e = self.events[i];
            let mut j = i;
            while j > 0 && before(&e, &self.events[j - 1]) {
                self.events[j] = self.events[j - 1];
                j -= 1;
            }
            self.events[j] = e;
        }
    }

    pub fn remove_first(&mut self, n: usize) {
        let n = n.min(self.events.len());
        self.events.drain(..n);
    }
}

impl Default for EventList {
    fn default() -> Self {
        Self::new()
    }
}

impl std::ops::Index<usize> for EventList {
    type Output = Event;

    fn index(&self, index: usize) -> &Self::Output {
        &self.events[index]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transport {
    pub sample_rate: f64,
    pub bpm: f64,
    pub ticks: f64, // song position (LYNX ticks, 960 per quarter) at the block's start
    pub playing: bool,
}

impl Default for Transport {
    fn default() -> Self {
        Self { sample_rate: 44100.0, bpm: 140.0, ticks: 0.0, playing: false }
    }
}

/// What a running processor shows its editor, lock-free: the audio thread pushes, the editor's timer reads (one
/// reader). Nothing is pushed until an editor watches.
#[derive(Clone, Debug)]
pub struct Monitor {
    pub watching: bool, // an editor shows the events (Level Scaler's "event persistence")
    pub mapping: bool,  // Keyboard Splitter's "Manual mapping": the notes are taken, not played
    ring: [MonitorItem; Self::SIZE],
    head: u32,
    tail: u32,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            watching: false,
            mapping: false,
            ring: [MonitorItem::default(); Self::SIZE],
            head: 0,
            tail: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MonitorItem {
    pub kind: u8, // Level Scaler: the tab (0 velocity … 5 Mod Y); Keyboard Splitter mapping: 0
    pub input: f32,
    pub output: f32,
}

impl Monitor {
    pub const SIZE: usize = 256;

    pub fn push(&mut self, item: MonitorItem) {
        if self.head.wrapping_sub(self.tail) >= Self::SIZE as u32 {
            return; // (full: the editor has not read for a while)
        }
        self.ring[(self.head as usize) % Self::SIZE] = item;
        self.head = self.head.wrapping_add(1);
    }

    /// (editor) the items pushed since the last call, oldest first
    pub fn pop(&mut self, max: usize) -> Vec<MonitorItem> {
        let mut out = Vec::new();
        let h = self.head;
        while self.tail != h && out.len() < max {
            out.push(self.ring[(self.tail as usize) % Self::SIZE]);
            self.tail = self.tail.wrapping_add(1);
        }
        out
    }
}

/// The processor. Audio thread: `process` never allocates. UI thread: `configure` hands new settings over.
pub trait Processor {
    fn kind(&self) -> Kind;
    fn prepare(&mut self, _sample_rate: f64) {}
    /// the held voices end (each sent out as an "off")
    fn release_all(&mut self, out: &mut EventList);
    /// One block of n samples: the input events (sorted by offset) in, the output events out
    fn process(&mut self, input: &[Event], n: usize, transport: &Transport, out: &mut EventList);
    /// It holds voices or plays on its own (a sequencer): the host keeps running it while no note arrives
    fn busy(&self) -> bool {
        false
    }
    /// New FL state (UI thread); taken at the next block. False if it does not parse.
    fn configure(&mut self, fl_state: &[u8]) -> bool;
    /// FL's automatable parameter `index`, value 0..1
    fn set_parameter(&mut self, _index: i32, _value: f32) {}
    /// An incoming MIDI program change (audio thread, between blocks)
    fn program_change(&mut self, _program: i32) {}
    /// Control outputs (audio thread)
    fn control_output(&self, _output: i32) -> f32 {
        0.0
    }
    /// The state's tag (UI thread)
    fn set_tag(&mut self, _tag: u32) {}
    /// What the editor shows (round 165c)
    fn monitor(&mut self) -> &mut Monitor;
}

// ---------------------------------------------------------------------------------------------------------------
// FL's mapping curves (Vfx.cpp)

/// FL's mapping curve (TMMap): points at x 0…1 with a level 0…1; a point's tension bends the segment that ends at
/// it, curve type 2 holds the previous level up to it (a step). Kept as FL stores them, so the file writes back as
/// read.
#[derive(Clone, Debug, PartialEq)]
pub struct MapCurve {
    pub points: Vec<MapPoint>,
    pub footer: [i32; 5],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapPoint {
    pub x: f64,
    pub y: f64, // x absolute (FL stores the distance from the previous point)
    pub tension: f32,
    pub curve: u8,
    pub b13: u8,
    pub b14: u8,
    pub b15: u8,
}

impl Default for MapPoint {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, tension: 0.0, curve: 0, b13: 0, b14: 0, b15: 2 }
    }
}

impl Default for MapCurve {
    fn default() -> Self {
        Self { points: Vec::new(), footer: [0, -1, -1, -1, -1] }
    }
}

impl MapCurve {
    pub fn flat(level: f64) -> Self {
        Self {
            points: vec![
                MapPoint { x: 0.0, y: level, ..MapPoint::default() },
                MapPoint { x: 1.0, y: level, ..MapPoint::default() },
            ],
            ..Self::default()
        }
    }

    /// the level at x (the ends hold outside)
    pub fn at(&self, x: f64) -> f64 {
        if self.points.is_empty() {
            return 0.0;
        }
        if x <= self.points[0].x {
            return self.points[0].y;
        }
        for i in 1..self.points.len() {
            if x < self.points[i].x {
                let a = self.points[i - 1];
                let b = self.points[i];
                if b.curve == 2 {
                    // hold: the previous level up to this point
                    return a.y;
                }
                let mut f = if b.x > a.x { (x - a.x) / (b.x - a.x) } else { 1.0 };
                if b.tension != 0.0 {
                    // (the automation clips' bend, FL's sign)
                    f = f.powf(2.0f64.powf(-(b.tension as f64) * 3.0));
                }
                return a.y + (b.y - a.y) * f;
            }
        }
        self.points.last().unwrap().y
    }

    pub fn is_flat(&self, level: f64) -> bool {
        self.points.iter().all(|p| (p.y - level).abs() < 1e-9)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Script's INI text (Vfx.cpp)

/// VFX Script: FL's Python note scripts. The state is an INI text (UTF-8 with a BOM, CRLF): [Script] Source= (the
/// source on one line, line breaks as "<linebreak>"), [Parameters] (the script's controls by name), [Surface].
/// Kept as bytes, so every file writes back as read.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ScriptSettings {
    pub text: Vec<u8>,
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

// the INI's lines (CRLF or LF) with their section; the callback returns false to stop
fn script_lines(text: &[u8], mut f: impl FnMut(&[u8], &[u8], usize, usize) -> bool) {
    let mut section: Vec<u8> = Vec::new();
    let mut at = 0usize;
    while at <= text.len() {
        let end = text[at..].iter().position(|&b| b == b'\n').map_or(text.len(), |p| at + p);
        let mut from = at;
        let mut to = end;
        if to > from && text[to - 1] == b'\r' {
            to -= 1;
        }
        if from == 0 && text.starts_with(&[0xEF, 0xBB, 0xBF]) {
            from = 3.min(to);
        }
        let line = &text[from..to];
        if line.len() >= 2 && line[0] == b'[' && line[line.len() - 1] == b']' {
            section = line[1..line.len() - 1].to_vec();
        } else if !f(&section, line, from, to) {
            return;
        }
        if end == text.len() {
            break;
        }
        at = end + 1;
    }
}

impl ScriptSettings {
    /// line breaks restored ("\n")
    pub fn source(&self) -> String {
        let mut out = String::new();
        script_lines(&self.text, |section, line, _, _| {
            if section != b"Script" || !line.starts_with(b"Source=") {
                return true;
            }
            let s = String::from_utf8_lossy(&line[7..]).replace("<linebreak>", "\n");
            out = s;
            false
        });
        out
    }

    /// (keeps every other line)
    pub fn set_source(&mut self, source: &str) {
        let mut flat = String::new();
        for c in source.chars() {
            match c {
                '\r' => {}
                '\n' => flat.push_str("<linebreak>"),
                c => flat.push(c),
            }
        }
        let mut found = None;
        script_lines(&self.text, |section, line, from, to| {
            if section != b"Script" || !line.starts_with(b"Source=") {
                return true;
            }
            found = Some((from, to));
            false
        });
        if let Some((from, to)) = found {
            let mut replacement = b"Source=".to_vec();
            replacement.extend_from_slice(flat.as_bytes());
            self.text.splice(from..to, replacement);
        } else {
            let body = if self.text.starts_with(&[0xEF, 0xBB, 0xBF]) { &self.text[3..] } else { &self.text[..] };
            let mut text = b"\xEF\xBB\xBF[Script]\r\nSource=".to_vec();
            text.extend_from_slice(flat.as_bytes());
            text.extend_from_slice(b"\r\n");
            text.extend_from_slice(body);
            self.text = text;
        }
    }

    pub fn parameters(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        script_lines(&self.text, |section, line, _, _| {
            if section == b"Parameters" {
                if let Some(eq) = line.iter().position(|&b| b == b'=') {
                    out.push((
                        String::from_utf8_lossy(&line[..eq]).into_owned(),
                        String::from_utf8_lossy(&line[eq + 1..]).into_owned(),
                    ));
                }
            }
            true
        });
        out
    }

    /// Replaces the [Parameters] section (written after [Script], before [Surface], as FL orders them)
    pub fn set_parameters(&mut self, lines: &[(String, String)]) {
        // the text in blocks: what comes before the first section, then each "[Section]" with its lines
        let bom = self.text.starts_with(&[0xEF, 0xBB, 0xBF]);
        let body = if bom { &self.text[3..] } else { &self.text[..] };
        let mut blocks: Vec<(Vec<u8>, Vec<u8>)> = vec![(Vec::new(), Vec::new())]; // (section, its text with the header)
        let mut at = 0usize;
        while at < body.len() {
            let end = body[at..].iter().position(|&b| b == b'\n').map_or(body.len(), |p| at + p + 1);
            let raw = &body[at..end];
            let mut to = raw.len();
            while to > 0 && (raw[to - 1] == b'\n' || raw[to - 1] == b'\r') {
                to -= 1;
            }
            let line = &raw[..to];
            if line.len() >= 2 && line[0] == b'[' && line[line.len() - 1] == b']' {
                blocks.push((line[1..line.len() - 1].to_vec(), Vec::new()));
            }
            blocks.last_mut().unwrap().1.extend_from_slice(raw);
            at = end;
        }
        if let Some(last) = blocks.last_mut() {
            if !last.1.is_empty() && *last.1.last().unwrap() != b'\n' {
                last.1.extend_from_slice(b"\r\n");
            }
        }
        let mut section = b"[Parameters]\r\n".to_vec();
        for (name, value) in lines {
            section.extend_from_slice(name.as_bytes());
            section.push(b'=');
            section.extend_from_slice(value.as_bytes());
            section.extend_from_slice(b"\r\n");
        }
        let mut out = if bom { b"\xEF\xBB\xBF".to_vec() } else { Vec::new() };
        let mut placed = false;
        for (name, block) in &blocks {
            if name == b"Parameters" {
                continue;
            }
            if name == b"Surface" && !placed {
                out.extend_from_slice(&section);
                placed = true;
            }
            out.extend_from_slice(block);
        }
        if !placed {
            out.extend_from_slice(&section);
        }
        self.text = out;
    }

    pub fn has_surface(&self) -> bool {
        contains(&self.text, b"\r\n[Surface]") || contains(&self.text, b"\n[Surface]")
    }
}

pub fn default_script() -> ScriptSettings {
    ScriptSettings {
        text: b"\xEF\xBB\xBF[Script]\r\nSource=import flvfx as vfx\r\n".to_vec(),
    }
}

pub fn parse_script(fl: &[u8]) -> Option<ScriptSettings> {
    if fl.len() < 4 {
        return None;
    }
    let n = u32::from_le_bytes(fl[..4].try_into().unwrap()) as usize;
    if n != fl.len() - 4 {
        return None;
    }
    Some(ScriptSettings { text: fl[4..].to_vec() })
}

pub fn write_script(s: &ScriptSettings) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + s.text.len());
    out.extend_from_slice(&(s.text.len() as u32).to_le_bytes());
    out.extend_from_slice(&s.text);
    out
}

// ---------------------------------------------------------------------------------------------------------------
// FL's byte reader / writer (VfxDetail.h)

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    failed: bool,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, failed: false }
    }

    fn left(&self) -> usize {
        if self.failed { 0 } else { self.data.len().saturating_sub(self.pos) }
    }

    fn get<const N: usize>(&mut self) -> [u8; N] {
        let mut v = [0u8; N];
        if self.failed || N > self.left() {
            self.failed = true;
            return v;
        }
        v.copy_from_slice(&self.data[self.pos..self.pos + N]);
        self.pos += N;
        v
    }

    fn u8(&mut self) -> u8 {
        self.get::<1>()[0]
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.get())
    }
    fn i16(&mut self) -> i16 {
        i16::from_le_bytes(self.get())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.get())
    }
    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.get())
    }
    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.get())
    }
    fn i64(&mut self) -> i64 {
        i64::from_le_bytes(self.get())
    }
    fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.get())
    }
    fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.get())
    }
}

fn put_u8(out: &mut Vec<u8>, v: u8) {
    out.push(v);
}
fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_i16(out: &mut Vec<u8>, v: i16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_i64(out: &mut Vec<u8>, v: i64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_le_bytes());
}

// ---------------------------------------------------------------------------------------------------------------
// FL's mapping curves, as bytes (Vfx.cpp readMap / writeMap)

fn read_map(r: &mut Reader) -> Option<MapCurve> {
    r.i32(); // kind (3)
    let version = r.i32();
    let n = r.i32();
    if r.failed || !(0..=4096).contains(&n) || !(2..=3).contains(&version) {
        return None;
    }
    let mut m = MapCurve::default();
    let mut x = 0.0f64;
    for _ in 0..n {
        let mut p = MapPoint::default();
        let dx = r.f64();
        x += if dx.is_finite() { dx } else { 0.0 };
        p.x = x;
        let y = r.f64();
        p.y = if y.is_finite() { y } else { 0.0 };
        let tension = r.f32();
        p.tension = if tension.is_finite() { tension } else { 0.0 };
        p.curve = r.u8();
        p.b13 = r.u8();
        p.b14 = r.u8();
        p.b15 = r.u8();
        m.points.push(p);
    }
    for f in &mut m.footer {
        *f = r.i32();
    }
    if r.failed { None } else { Some(m) }
}

fn write_map(out: &mut Vec<u8>, m: &MapCurve, kind: i32) {
    put_i32(out, kind);
    put_i32(out, 3);
    put_i32(out, m.points.len() as i32);
    let mut x = 0.0f64;
    for p in &m.points {
        put_f64(out, p.x - x);
        x = p.x;
        put_f64(out, p.y);
        put_f32(out, p.tension);
        put_u8(out, p.curve);
        put_u8(out, p.b13);
        put_u8(out, p.b14);
        put_u8(out, p.b15);
    }
    for f in m.footer {
        put_i32(out, f);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Key Mapper

#[derive(Clone, Debug, PartialEq)]
pub struct KeyMapperSettings {
    pub version: i32,
    pub enabled: bool,
    pub base_key: i32, // labels only (0 = C)
    pub offset: i32,   // transposition of the input, −12…12
    pub multimode: i32, // 0 all, 1 all (gain-compensated), 2 random, 3 cycle up, 4 cycle down
    pub slide: i32,    // pitch slide steps (0 = none)
    // [input pitch class] output notes, relative to the input octave's C (row i → i = no change)
    pub rows: [Vec<i32>; 12],
    pub extra: Vec<u8>, // fields of newer versions LYNX keeps as they are
}

impl Default for KeyMapperSettings {
    fn default() -> Self {
        Self {
            version: 2,
            enabled: true,
            base_key: 0,
            offset: 0,
            multimode: 0,
            slide: 0,
            rows: std::array::from_fn(|i| vec![i as i32]),
            extra: Vec::new(),
        }
    }
}

pub fn default_key_mapper() -> KeyMapperSettings {
    KeyMapperSettings::default()
}

pub fn parse_key_mapper(fl: &[u8]) -> Option<KeyMapperSettings> {
    let mut r = Reader::new(fl);
    let mut s = KeyMapperSettings::default();
    s.version = r.i32();
    if r.failed || !(1..=16).contains(&s.version) {
        return None;
    }
    s.enabled = r.i32() != 0;
    s.base_key = r.i32();
    s.offset = r.i32();
    s.multimode = r.i32();
    s.slide = r.i32();
    for row in &mut s.rows {
        let n = r.i32();
        if r.failed || !(0..=128).contains(&n) {
            return None;
        }
        row.clear();
        for _ in 0..n {
            row.push(r.i16() as i32);
        }
    }
    if r.failed {
        return None;
    }
    s.extra = fl[r.pos..].to_vec();
    Some(s)
}

pub fn write_key_mapper(s: &KeyMapperSettings) -> Vec<u8> {
    let mut out = Vec::new();
    put_i32(&mut out, s.version);
    put_i32(&mut out, if s.enabled { 1 } else { 0 });
    put_i32(&mut out, s.base_key);
    put_i32(&mut out, s.offset);
    put_i32(&mut out, s.multimode);
    put_i32(&mut out, s.slide);
    for row in &s.rows {
        put_i32(&mut out, row.len() as i32);
        for &v in row {
            put_i16(&mut out, v as i16);
        }
    }
    out.extend_from_slice(&s.extra);
    out
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Color Mapper

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorMapperSettings {
    pub header: u32,
    pub port: [i32; 16],   // [note colour] the voice output 0…15 it goes to
    pub colour: [i32; 16], // [note colour] the colour it leaves with
}

impl Default for ColorMapperSettings {
    fn default() -> Self {
        Self { header: 0, port: [0; 16], colour: [0; 16] }
    }
}

pub fn default_color_mapper() -> ColorMapperSettings {
    let mut s = ColorMapperSettings::default();
    for i in 0..16 {
        s.port[i] = i as i32;
        s.colour[i] = i as i32;
    }
    s
}

pub fn parse_color_mapper(fl: &[u8]) -> Option<ColorMapperSettings> {
    let mut r = Reader::new(fl);
    let mut s = ColorMapperSettings::default();
    s.header = r.u32();
    for p in &mut s.port {
        *p = r.i32().clamp(0, 15);
    }
    for c in &mut s.colour {
        *c = r.i32().clamp(0, 15);
    }
    if r.failed { None } else { Some(s) }
}

pub fn write_color_mapper(s: &ColorMapperSettings) -> Vec<u8> {
    let mut out = Vec::new();
    put_u32(&mut out, s.header);
    for p in s.port {
        put_i32(&mut out, p);
    }
    for c in s.colour {
        put_i32(&mut out, c);
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Level Scaler

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelScalerSettings {
    pub version: u32,
    pub selected_tab: i32, // (the editor's)
    pub p: [i32; 36],      // p[6 · tab + field], FL's units
}

impl LevelScalerSettings {
    pub const VELOCITY: i32 = 0;
    pub const RELEASE: i32 = 1;
    pub const FINE_PITCH: i32 = 2;
    pub const PAN: i32 = 3;
    pub const MOD_X: i32 = 4;
    pub const MOD_Y: i32 = 5;
    pub const TAB_COUNT: i32 = 6;
    pub const CENTER: i32 = 0;
    pub const MULTIPLY: i32 = 1;
    pub const OFFSET: i32 = 2;
    pub const TENSION: i32 = 3;
    pub const HUMANIZE: i32 = 4;
    pub const HUMANIZE_MODE: i32 = 5;
    pub const FIELD_COUNT: i32 = 6;

    pub fn at(&self, tab: i32, field: i32) -> i32 {
        self.p[(tab * 6 + field) as usize]
    }

    pub fn set(&mut self, tab: i32, field: i32, value: i32) {
        self.p[(tab * 6 + field) as usize] = value;
    }

    /// (passes the value untouched)
    pub fn identity(&self, tab: i32) -> bool {
        self.at(tab, Self::MULTIPLY) == 8192
            && self.at(tab, Self::OFFSET) == 0
            && self.at(tab, Self::TENSION) == 0
            && self.at(tab, Self::HUMANIZE) == 0
    }
}

impl Default for LevelScalerSettings {
    fn default() -> Self {
        Self { version: 1, selected_tab: 0, p: [0; 36] }
    }
}

pub fn reset_level_scaler_tab(s: &mut LevelScalerSettings, tab: i32) {
    // the editor's Reset: bipolar properties are centred
    s.set(tab, LevelScalerSettings::CENTER, if tab >= LevelScalerSettings::FINE_PITCH { 4096 } else { 0 });
    s.set(tab, LevelScalerSettings::MULTIPLY, 8192);
    s.set(tab, LevelScalerSettings::OFFSET, 0);
    s.set(tab, LevelScalerSettings::TENSION, 0);
    s.set(tab, LevelScalerSettings::HUMANIZE, 0);
    s.set(tab, LevelScalerSettings::HUMANIZE_MODE, 1);
}

pub fn default_level_scaler() -> LevelScalerSettings {
    let mut s = LevelScalerSettings::default();
    for t in 0..LevelScalerSettings::TAB_COUNT {
        reset_level_scaler_tab(&mut s, t);
    }
    s
}

pub fn parse_level_scaler(fl: &[u8]) -> Option<LevelScalerSettings> {
    let mut r = Reader::new(fl);
    let mut s = default_level_scaler();
    s.version = r.u32();
    if r.failed {
        return None;
    }
    if s.version >= 2 {
        return Some(default_level_scaler()); // (FL ignores a state it does not know)
    }
    const RANGE: [(i32, i32); 6] =
        [(0, 8192), (-16384, 16384), (-8192, 8192), (-8192, 8192), (0, 16384), (0, 2)];
    // chunks: id, 64-bit size, data (unknown ids skipped)
    while r.left() >= 12 {
        let id = r.u32();
        let size = r.u64();
        if size > r.left() as u64 {
            return None;
        }
        let end = r.pos + size as usize;
        if id == 0x3ea && size >= 1 {
            s.selected_tab = (r.u8() as i32).clamp(0, 5);
        } else if id == 0x3e9 && size >= 144 {
            for i in 0..36 {
                let (lo, hi) = RANGE[i % 6];
                s.p[i] = r.i32().clamp(lo, hi);
            }
        }
        r.pos = end;
    }
    if r.failed { None } else { Some(s) }
}

pub fn write_level_scaler(s: &LevelScalerSettings) -> Vec<u8> {
    let mut out = Vec::new();
    put_u32(&mut out, 1);
    put_u32(&mut out, 0x3ea);
    put_u64(&mut out, 1);
    put_u8(&mut out, s.selected_tab.clamp(0, 5) as u8);
    put_u32(&mut out, 0x3e9);
    put_u64(&mut out, 144);
    for v in s.p {
        put_i32(&mut out, v);
    }
    out
}

/// The curve: x in lo…hi → out in lo…hi; `random` 0…1 places it in the humanize range (FL's T(tab, x, lo, hi, rnd))
pub fn level_scale(s: &LevelScalerSettings, tab: i32, x: f64, lo: f64, hi: f64, random: f64) -> f64 {
    if s.identity(tab) || !(hi > lo) {
        return x;
    }
    let c = s.at(tab, LevelScalerSettings::CENTER) as f64 / 8192.0;
    let scale = 1.0 / c.max(1.0 - c);
    let tension = s.at(tab, LevelScalerSettings::TENSION);
    let g = 8193.0f64.powf(tension.abs() as f64 / 8192.0) - 1.0;
    let mul = s.at(tab, LevelScalerSettings::MULTIPLY) as f64 / (8192.0 * scale);
    let off = s.at(tab, LevelScalerSettings::OFFSET) as f64 / 8192.0 + c;
    let u = (x - lo) / (hi - lo);
    let d = u - c;
    let m = 1.0f64.min(d.abs() * scale);
    let mut shape = m;
    if tension > 0 && g > 0.0 {
        shape = 1.0 - ((g + 1.0).powf(1.0 - m) - 1.0) / g;
    } else if tension < 0 && g > 0.0 {
        shape = ((g + 1.0).powf(m) - 1.0) / g;
    }
    let y = ((if d < 0.0 { -shape } else { shape }) * mul + off).clamp(0.0, 1.0);
    let mut out = (lo + y * (hi - lo)).clamp(lo, hi);
    let h = s.at(tab, LevelScalerSettings::HUMANIZE) as f64 / 16384.0;
    if h > 0.0 {
        let mode = s.at(tab, LevelScalerSettings::HUMANIZE_MODE);
        let a = if mode == 2 { out } else { out - (out - lo) * h };
        let b = if mode == 0 { out } else { out + (hi - out) * h };
        out = a + random.clamp(0.0, 1.0) * (b - a);
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Keyboard Splitter

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub keyboard: MapCurve,
    pub velocity: MapCurve,
    pub transpose: i32, // semitones −48…48
    pub absolute: bool,
    pub random: bool,
    pub name: String, // empty: "Zone N"
}

impl Default for Zone {
    fn default() -> Self {
        Self {
            keyboard: MapCurve::flat(0.0),
            velocity: MapCurve::flat(1.0),
            transpose: 0,
            absolute: false,
            random: false,
            name: String::new(),
        }
    }
}

impl Zone {
    pub fn active(&self) -> bool {
        !(self.keyboard.is_flat(0.0) && self.velocity.is_flat(1.0))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyboardSplitterSettings {
    pub header: u32,
    pub page: i32, // (the editor's: 0 keyboard, 1 velocity)
    pub zones: [Zone; 16],
}

impl Default for KeyboardSplitterSettings {
    fn default() -> Self {
        Self { header: 0x100003, page: 0, zones: std::array::from_fn(|_| Zone::default()) }
    }
}

pub fn default_keyboard_splitter() -> KeyboardSplitterSettings {
    let mut s = KeyboardSplitterSettings::default();
    s.zones[0].keyboard = MapCurve::flat(1.0); // zone 1: the whole keyboard
    s
}

fn utf16_to_utf8(units: &[u16]) -> String {
    let mut out: Vec<u8> = Vec::new();
    let mut k = 0;
    while k < units.len() {
        let mut c = units[k] as u32;
        if (0xd800..0xdc00).contains(&c) && k + 1 < units.len() {
            c = 0x10000 + ((c - 0xd800) << 10) + (units[k + 1] as u32 - 0xdc00);
            k += 1;
        }
        k += 1;
        if c < 0x80 {
            out.push(c as u8);
        } else if c < 0x800 {
            out.push(0xc0 | (c >> 6) as u8);
            out.push(0x80 | (c & 0x3f) as u8);
        } else if c < 0x10000 {
            out.push(0xe0 | (c >> 12) as u8);
            out.push(0x80 | ((c >> 6) & 0x3f) as u8);
            out.push(0x80 | (c & 0x3f) as u8);
        } else {
            out.push(0xf0 | (c >> 18) as u8);
            out.push(0x80 | ((c >> 12) & 0x3f) as u8);
            out.push(0x80 | ((c >> 6) & 0x3f) as u8);
            out.push(0x80 | (c & 0x3f) as u8);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn utf8_to_utf16(name: &str) -> Vec<u16> {
    let bytes = name.as_bytes();
    let mut out = Vec::new();
    let mut k = 0;
    while k < bytes.len() {
        let b = bytes[k];
        let mut c = b as u32;
        let more = if b >= 0xf0 {
            3
        } else if b >= 0xe0 {
            2
        } else if b >= 0xc0 {
            1
        } else {
            0
        };
        c = match more {
            3 => c & 0x07,
            2 => c & 0x0f,
            1 => c & 0x1f,
            _ => c,
        };
        k += 1;
        let mut left = more;
        while left > 0 && k < bytes.len() {
            c = (c << 6) | ((bytes[k] & 0x3f) as u32);
            left -= 1;
            k += 1;
        }
        if c >= 0x10000 {
            c -= 0x10000;
            out.push(0xd800 + (c >> 10) as u16);
            out.push(0xdc00 + (c & 0x3ff) as u16);
        } else {
            out.push(c as u16);
        }
    }
    out
}

pub fn parse_keyboard_splitter(fl: &[u8]) -> Option<KeyboardSplitterSettings> {
    let mut r = Reader::new(fl);
    let mut s = KeyboardSplitterSettings::default();
    s.header = r.u32();
    if r.failed || s.header >= 0x100004 || (s.header & 0xfffff) == 0 {
        return None;
    }
    if (s.header >> 20) != 0 {
        s.page = (r.u8() as i32).clamp(0, 1);
    }
    for z in &mut s.zones {
        z.keyboard = read_map(&mut r)?;
        z.velocity = read_map(&mut r)?;
        z.transpose = r.i32().clamp(-48, 48);
        z.absolute = r.u8() != 0;
        z.random = r.u8() != 0;
        // name: u8 length (255: a u32 follows), UTF-16 characters
        let mut length = r.u8() as u32;
        if length == 255 {
            length = r.u32();
        }
        if r.failed || length > 4096 || length as usize * 2 > r.left() {
            return None;
        }
        let mut units = Vec::with_capacity(length as usize);
        for _ in 0..length {
            units.push(r.u16());
        }
        z.name = utf16_to_utf8(&units);
    }
    if r.failed { None } else { Some(s) }
}

pub fn write_keyboard_splitter(s: &KeyboardSplitterSettings) -> Vec<u8> {
    let mut out = Vec::new();
    put_u32(&mut out, 0x100003);
    put_u8(&mut out, s.page.clamp(0, 1) as u8);
    for z in &s.zones {
        write_map(&mut out, &z.keyboard, 3);
        write_map(&mut out, &z.velocity, 3);
        put_i32(&mut out, z.transpose);
        put_u8(&mut out, if z.absolute { 1 } else { 0 });
        put_u8(&mut out, if z.random { 1 } else { 0 });
        let name = utf8_to_utf16(&z.name);
        if name.len() < 255 {
            put_u8(&mut out, name.len() as u8);
        } else {
            put_u8(&mut out, 255);
            put_u32(&mut out, name.len() as u32);
        }
        for c in name {
            put_u16(&mut out, c);
        }
    }
    out
}

/// FL's map level → volume gain: (11^m − 1) / 10; volume ↔ velocity: vol = (11^(1.28 v) − 1) / 10
pub fn splitter_gain(m: f64) -> f64 {
    if m >= 1.0 { 1.0 } else { (11.0f64.powf(m) - 1.0) / 10.0 }
}

/// FL's "Manual mapping" (round 165c): while the button is down the played notes are taken (not played) and each one
/// ends the current zone and starts the next: zone 1 = keys 0 … first − 1, zone 2 = first … second − 1, … The last
/// zone mapped runs to the top of the keyboard when the mapping ends. Keys must rise (a lower or equal one is ignored).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SplitterMapping {
    pub zone: i32,    // the zone the next key ends
    pub last: f64,    // where the current zone starts (x = key / 132; < 0: the bottom)
    pub on: bool,
}

fn map_plateau(zone: &mut Zone, last: f64, x: f64) {
    const STEP: f64 = 1.0 / 132.0;
    let footer = zone.keyboard.footer;
    zone.keyboard = MapCurve::default();
    zone.keyboard.footer = footer;
    let point = |px: f64, py: f64| MapPoint { x: px, y: py, ..MapPoint::default() };
    if last < 0.0 {
        zone.keyboard.points.push(point(0.0, 1.0));
    } else {
        zone.keyboard.points.push(point(0.0f64.max(last - STEP), 0.0));
        zone.keyboard.points.push(point(last, 1.0));
    }
    let back = zone.keyboard.points.last().unwrap().x;
    zone.keyboard.points.push(point(back.max((x - STEP).min(1.0)), 1.0));
    if x <= 1.0 {
        zone.keyboard.points.push(point(x, 0.0));
    }
}

pub fn begin_manual_mapping(m: &mut SplitterMapping) {
    m.zone = 0;
    m.last = -1.0;
    m.on = true;
}

/// a key played while mapping; false if ignored. `m.on` turns off when the 16th zone starts (it then runs to the top)
pub fn manual_map_key(s: &mut KeyboardSplitterSettings, m: &mut SplitterMapping, key: i32) -> bool {
    let x = key.clamp(0, 131) as f64 / 132.0;
    if !m.on || !(0..16).contains(&m.zone) || x <= m.last || x <= 0.0 {
        return false;
    }
    map_plateau(&mut s.zones[m.zone as usize], m.last, x);
    m.last = x;
    m.zone += 1;
    if m.zone >= 15 {
        // (the 16th zone: nothing can follow it, it runs to the top)
        end_manual_mapping(s, m);
    }
    true
}

pub fn end_manual_mapping(s: &mut KeyboardSplitterSettings, m: &mut SplitterMapping) {
    if (0..16).contains(&m.zone) {
        map_plateau(&mut s.zones[m.zone as usize], m.last, 2.0);
    }
    m.on = false;
    m.zone = -1;
}

// ---------------------------------------------------------------------------------------------------------------
// VFX Envelope

#[derive(Clone, Debug, PartialEq)]
pub struct EnvelopePart {
    pub version: i32,
    pub base: f32,
    pub env: f32,
    pub lfo: f32, // base 0…1, amounts −1…1
    pub envelope: MapCurve, // footer: flags (bit 0 tempo), enabled, decay, loop, sustain
    pub adsr: [i32; 4],
    pub lfo_amp: MapCurve, // the LFO's amplitude over time (footer as above)
    pub speed: i32,
    pub tension: i32,
    pub skew: i32,
    pub pulse_width: i32,
    pub phase: i32,
}

impl Default for EnvelopePart {
    fn default() -> Self {
        Self {
            version: 3,
            base: 0.5,
            env: 1.0,
            lfo: 1.0,
            envelope: MapCurve::default(),
            adsr: [128, 128, 0, 128],
            lfo_amp: MapCurve::default(),
            speed: 40898,
            tension: 0,
            skew: 0,
            pulse_width: 0,
            phase: 0,
        }
    }
}

impl EnvelopePart {
    pub fn env_on(&self) -> bool {
        self.envelope.footer[1] != 0
    }
    pub fn lfo_on(&self) -> bool {
        self.lfo_amp.footer[1] != 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Articulator {
    pub colour: i32,
    pub low: i32,
    pub high: i32, // key range: note + 1 (FL)
    pub parts: [EnvelopePart; 5],
}

impl Default for Articulator {
    fn default() -> Self {
        Self { colour: 0, low: 0, high: 132, parts: std::array::from_fn(|_| EnvelopePart::default()) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnvelopeSettings {
    pub header: u32,
    pub enabled: bool,
    pub shown_articulator: i32,
    pub shown_target: i32,
    pub shown_part: i32, // (the editor's)
    pub toggles: [i32; 4],
    pub articulators: [Articulator; 16],
}

impl EnvelopeSettings {
    pub const VELOCITY: i32 = 0;
    pub const PITCH: i32 = 1;
    pub const PAN: i32 = 2;
    pub const MOD_X: i32 = 3;
    pub const MOD_Y: i32 = 4;
    pub const TARGET_COUNT: i32 = 5;
}

impl Default for EnvelopeSettings {
    fn default() -> Self {
        default_envelope()
    }
}

fn curve_of(points: &[(f64, f64, f32)], footer: [i32; 5]) -> MapCurve {
    MapCurve {
        points: points
            .iter()
            .map(|&(x, y, tension)| MapPoint { x, y, tension, ..MapPoint::default() })
            .collect(),
        footer,
    }
}

pub fn default_envelope() -> EnvelopeSettings {
    let mut s = EnvelopeSettings {
        header: 0x10003,
        enabled: true,
        shown_articulator: 0,
        shown_target: 0,
        shown_part: 0,
        toggles: [0; 4],
        articulators: std::array::from_fn(|_| Articulator::default()),
    };
    for g in 0..16 {
        let a = &mut s.articulators[g];
        for t in 0..EnvelopeSettings::TARGET_COUNT {
            let p = &mut a.parts[t as usize];
            p.lfo_amp = curve_of(
                &[(0.0, 0.5, 0.0), (1.0, 0.5, 0.0), (1.25, 1.0, 0.0), (2.25, 0.5, 0.0)],
                [0, 0, -1, -1, -1],
            );
            if t == EnvelopeSettings::VELOCITY {
                p.base = 0.0;
                // a volume envelope: attack, a peak, sustain at half (= the note's own level), release
                p.envelope = curve_of(
                    &[(0.0, 0.0, 0.0), (0.75, 1.0, 0.2), (2.25, 0.5, 0.2), (2.5, 0.0, 0.2)],
                    [0, if g == 0 { -1 } else { 0 }, 1, -1, 2],
                );
            } else {
                p.base = 0.5;
                p.env = if t == EnvelopeSettings::PITCH { 0.25 } else { 1.0 };
                p.envelope = curve_of(&[(0.0, 0.5, 0.0), (0.25, 0.5, 0.0)], [1, -1, -1, -1, -1]); // (on, neutral)
            }
        }
    }
    s
}

fn read_part(r: &mut Reader) -> Option<EnvelopePart> {
    let mut p = EnvelopePart::default();
    p.version = r.i32();
    p.base = r.f32();
    p.env = r.f32();
    p.lfo = r.f32();
    p.envelope = read_map(r)?;
    for k in &mut p.adsr {
        *k = r.i32();
    }
    p.lfo_amp = read_map(r)?;
    p.speed = r.i32();
    p.tension = r.i32();
    p.skew = r.i32();
    p.pulse_width = r.i32();
    p.phase = if p.version >= 3 { r.i32() } else { 0 };
    for f in [&mut p.base, &mut p.env, &mut p.lfo] {
        if !f.is_finite() {
            *f = 0.0;
        }
    }
    if r.failed { None } else { Some(p) }
}

fn write_part(out: &mut Vec<u8>, p: &EnvelopePart) {
    put_i32(out, 3);
    put_f32(out, p.base);
    put_f32(out, p.env);
    put_f32(out, p.lfo);
    write_map(out, &p.envelope, 1);
    for k in p.adsr {
        put_i32(out, k);
    }
    write_map(out, &p.lfo_amp, 2);
    for v in [p.speed, p.tension, p.skew, p.pulse_width, p.phase] {
        put_i32(out, v);
    }
}

fn write_chunk(out: &mut Vec<u8>, id: i32, data: &[u8]) {
    put_i32(out, id);
    put_i64(out, data.len() as i64);
    out.extend_from_slice(data);
}

pub fn parse_envelope(fl: &[u8]) -> Option<EnvelopeSettings> {
    let mut r = Reader::new(fl);
    let mut s = default_envelope();
    s.header = r.u32();
    if r.failed || s.header >= 0x10004 {
        return None;
    }
    let mut params: Vec<i32> = Vec::new();
    let mut group = 0i32;
    let mut target = 0i32;
    while r.left() >= 12 {
        let id = r.i32();
        let size = r.i64();
        if size < 0 || size as u64 > r.left() as u64 {
            return None;
        }
        let end = r.pos + size as usize;
        let mut c = Reader::new(&fl[..end]);
        c.pos = r.pos;
        match id {
            1003 => {
                s.enabled = c.i32() != 0;
                s.shown_articulator = c.i32().clamp(0, 15);
                s.shown_target = c.i32().clamp(0, 4);
                s.shown_part = c.i32().clamp(0, 1);
            }
            1008 => {
                params.clear();
                while c.left() >= 4 {
                    params.push(c.i32());
                }
            }
            1007 => {
                for t in &mut s.toggles {
                    *t = if c.left() >= 4 { c.i32() } else { 0 };
                }
            }
            1004 => {
                group = c.i32().clamp(0, 15);
                let a = &mut s.articulators[group as usize];
                a.colour = c.i32().clamp(0, 15);
                a.low = c.i32().clamp(0, 132);
                a.high = c.i32().clamp(0, 132);
            }
            1005 => {
                group = c.i32().clamp(0, 15);
                target = c.i32().clamp(0, 4);
            }
            1006 => {
                s.articulators[group as usize].parts[target as usize] = read_part(&mut c)?;
            }
            _ => {}
        }
        r.pos = end;
    }
    if r.failed {
        return None;
    }
    // the parameter values set the base / envelope / LFO levels (FL pushes them after loading)
    if params.len() >= 880 {
        for g in 0..16 {
            for t in 0..5 {
                let p = &mut s.articulators[g].parts[t];
                let at = (g * 5 + t) * 11;
                p.base = params[at + 8].clamp(0, 256) as f32 / 256.0;
                p.env = params[at + 9].clamp(-256, 256) as f32 / 256.0;
                p.lfo = params[at + 10].clamp(-256, 256) as f32 / 256.0;
            }
        }
    }
    Some(s)
}

pub fn write_envelope(s: &EnvelopeSettings) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunk = Vec::new();
    put_u32(&mut out, 0x10003);
    for v in [if s.enabled { 1 } else { 0 }, s.shown_articulator, s.shown_target, s.shown_part] {
        put_i32(&mut chunk, v);
    }
    write_chunk(&mut out, 1003, &chunk);
    chunk.clear();
    for a in &s.articulators {
        for p in &a.parts {
            for v in [
                p.adsr[0],
                p.adsr[1],
                p.adsr[2],
                p.adsr[3],
                p.speed,
                p.tension,
                p.skew,
                p.pulse_width,
                (p.base * 256.0).round() as i32,
                (p.env * 256.0).round() as i32,
                (p.lfo * 256.0).round() as i32,
            ] {
                put_i32(&mut chunk, v);
            }
        }
    }
    write_chunk(&mut out, 1008, &chunk);
    chunk.clear();
    for t in s.toggles {
        put_i32(&mut chunk, t);
    }
    write_chunk(&mut out, 1007, &chunk);
    for g in 0..16 {
        let a = &s.articulators[g];
        chunk.clear();
        for v in [g as i32, a.colour, a.low, a.high] {
            put_i32(&mut chunk, v);
        }
        write_chunk(&mut out, 1004, &chunk);
        for t in 0..5 {
            chunk.clear();
            for v in [g as i32, t as i32, 0] {
                put_i32(&mut chunk, v);
            }
            write_chunk(&mut out, 1005, &chunk);
            chunk.clear();
            write_part(&mut chunk, &a.parts[t]);
            write_chunk(&mut out, 1006, &chunk);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Presets

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    pub folder: String,
    pub name: String,
    pub fl: Vec<u8>,
}

fn key_mapper_scales() -> Vec<Preset> {
    let mut out = Vec::new();
    // scales: each key plays the nearest scale note at or below it (as FL's scale presets do)
    let scales: [(&str, &[i32]); 14] = [
        ("Major", &[0, 2, 4, 5, 7, 9, 11]),
        ("Natural minor", &[0, 2, 3, 5, 7, 8, 10]),
        ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
        ("Melodic minor", &[0, 2, 3, 5, 7, 9, 11]),
        ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
        ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
        ("Lydian", &[0, 2, 4, 6, 7, 9, 11]),
        ("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
        ("Locrian", &[0, 1, 3, 5, 6, 8, 10]),
        ("Major pentatonic", &[0, 2, 4, 7, 9]),
        ("Minor pentatonic", &[0, 3, 5, 7, 10]),
        ("Blues", &[0, 3, 5, 6, 7, 10]),
        ("Whole tone", &[0, 2, 4, 6, 8, 10]),
        ("Diminished", &[0, 2, 3, 5, 6, 8, 9, 11]),
    ];
    for (name, notes) in scales {
        let mut s = default_key_mapper();
        for pc in 0..12 {
            let mut below = 0;
            for &n in notes {
                if n <= pc {
                    below = n;
                }
            }
            s.rows[pc as usize] = vec![below];
        }
        out.push(Preset { folder: "Scales".into(), name: name.into(), fl: write_key_mapper(&s) });
    }
    let shifted = |out: &mut Vec<Preset>, name: &str, intervals: &[i32]| {
        let mut s = default_key_mapper();
        for pc in 0..12 {
            s.rows[pc as usize].clear();
            for &i in intervals {
                s.rows[pc as usize].push(pc as i32 + i);
            }
        }
        out.push(Preset { folder: "Harmony".into(), name: name.into(), fl: write_key_mapper(&s) });
    };
    shifted(&mut out, "Octave up", &[0, 12]);
    shifted(&mut out, "Octave down", &[-12, 0]);
    shifted(&mut out, "Fifth up", &[0, 7]);
    shifted(&mut out, "Fifth down", &[-5, 0]);
    shifted(&mut out, "Power chord", &[0, 7, 12]);
    shifted(&mut out, "Major triad", &[0, 4, 7]);
    shifted(&mut out, "Minor triad", &[0, 3, 7]);
    let mut inverted = default_key_mapper();
    for pc in 0..12 {
        inverted.rows[pc] = vec![11 - pc as i32];
    }
    out.push(Preset { folder: "Special".into(), name: "Inverted".into(), fl: write_key_mapper(&inverted) });
    out
}

fn level_scaler_presets() -> Vec<Preset> {
    let mut out = Vec::new();
    let mut make = |folder: &str, name: &str, f: &dyn Fn(&mut LevelScalerSettings)| {
        let mut s = default_level_scaler();
        f(&mut s);
        out.push(Preset { folder: folder.into(), name: name.into(), fl: write_level_scaler(&s) });
    };
    make("Velocity", "Humanize (subtle)", &|s| s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::HUMANIZE, 2400));
    make("Velocity", "Humanize (strong)", &|s| s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::HUMANIZE, 6000));
    make("Velocity", "Softer", &|s| s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::MULTIPLY, 6144));
    make("Velocity", "Compress", &|s| {
        s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::CENTER, 6400);
        s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::MULTIPLY, 4096);
    });
    make("Velocity", "Expand", &|s| {
        s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::CENTER, 6400);
        s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::MULTIPLY, 12288);
    });
    make("Velocity", "Fixed", &|s| {
        s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::MULTIPLY, 0);
        s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::OFFSET, 6400);
    });
    make("Velocity", "Inverted", &|s| {
        s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::CENTER, 4096);
        s.set(LevelScalerSettings::VELOCITY, LevelScalerSettings::MULTIPLY, -8192);
    });
    make("Other", "Random pan", &|s| s.set(LevelScalerSettings::PAN, LevelScalerSettings::HUMANIZE, 8192));
    make("Other", "Detune (random fine pitch)", &|s| s.set(LevelScalerSettings::FINE_PITCH, LevelScalerSettings::HUMANIZE, 300));
    make("Other", "Short releases", &|s| s.set(LevelScalerSettings::RELEASE, LevelScalerSettings::OFFSET, -4096));
    out
}

/// LYNX's own presets of a kind (scales, chords… built from music theory, so they exist without FL Studio)
pub fn built_in_presets(kind: Kind) -> Vec<Preset> {
    match kind {
        Kind::KeyMapper => key_mapper_scales(),
        Kind::LevelScaler => level_scaler_presets(),
        _ => Vec::new(),
    }
}

/// The state in an FL preset file (.fst: the plugin's name and its 0xD5 record) when it is one of `kind`
pub fn state_from_fl_preset(file_bytes: &[u8], kind: Kind) -> Option<Vec<u8>> {
    let project = lynx_formats::flp::parse_project(file_bytes, true).ok()?;
    let channel = project.channels.first()?;
    if kind_of_fl_name(&channel.plugin_name) != Some(kind) {
        return None;
    }
    Some(channel.plugin_state.clone())
}

// ---------------------------------------------------------------------------------------------------------------
// A VFX node / channel

/// The default state of a new plugin of that kind (FL's "Default" preset)
pub fn default_state(kind: Kind) -> Vec<u8> {
    match kind {
        Kind::KeyMapper => write_key_mapper(&default_key_mapper()),
        Kind::ColorMapper => write_color_mapper(&default_color_mapper()),
        Kind::LevelScaler => write_level_scaler(&default_level_scaler()),
        Kind::KeyboardSplitter => write_keyboard_splitter(&default_keyboard_splitter()),
        Kind::Envelope => write_envelope(&default_envelope()),
        Kind::Sequencer => {
            crate::vfx_sequencer::write_sequencer(&crate::vfx_sequencer::default_sequencer())
        }
        Kind::Script => write_script(&default_script()),
    }
}

/// How many voice outputs it has (FL's Patcher pins 1…N) and how many FL shows by default
pub fn output_count(kind: Kind) -> i32 {
    match kind {
        Kind::ColorMapper | Kind::KeyboardSplitter | Kind::Script => 16,
        _ => 1,
    }
}

pub fn outputs_shown(kind: Kind) -> i32 {
    match kind {
        Kind::ColorMapper | Kind::KeyboardSplitter => 4,
        _ => 1,
    }
}

pub fn output_name(kind: Kind, output: i32) -> String {
    match kind {
        Kind::ColorMapper => format!("Voice {}", output + 1),
        Kind::KeyboardSplitter => format!("Zone {}", output + 1),
        Kind::Script => format!("Voice output {}", output + 1), // (FL's pin names)
        _ => "Voice output".to_string(),
    }
}

/// LYNX's channel / node state: "LVFX", the kind, the channel's output MIDI port (a VFX channel in the Channel Rack
/// sends output k on MIDI port `port + k`), then FL's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub kind: Kind,
    pub port: i32,
    pub fl: Vec<u8>,
    pub tag: u32, // an id the editor gives a VFX Script, to find its running instance (0 = none)
}

const LYNX_MAGIC: u32 = 0x5846564c; // "LVFX"

pub fn read_state(plugin_state: &[u8]) -> Option<State> {
    let mut r = Reader::new(plugin_state);
    if r.u32() != LYNX_MAGIC {
        return None;
    }
    let kind = r.u32();
    let port = r.i32();
    let tag = r.u32();
    if r.failed {
        return None;
    }
    let kind = Kind::from_index(kind)?;
    Some(State { kind, port: port.clamp(0, 255), tag, fl: plugin_state[r.pos..].to_vec() })
}

pub fn write_state(state: &State) -> Vec<u8> {
    let mut out = Vec::new();
    put_u32(&mut out, LYNX_MAGIC);
    put_u32(&mut out, state.kind.index());
    put_i32(&mut out, state.port);
    put_u32(&mut out, state.tag);
    out.extend_from_slice(&state.fl);
    out
}

pub fn make_channel(channel: &mut lynx_core::song::ChannelDef, kind: Kind) {
    channel.instrument = lynx_core::song::InstrumentKind::Vfx;
    channel.name = fl_name(kind).to_string();
    let s = State { kind, port: 0, fl: default_state(kind), tag: 0 };
    channel.plugin_state = lynx_core::cowvector::CowVector::from_vec(write_state(&s));
}

pub fn kind_of(channel: &lynx_core::song::ChannelDef) -> Option<Kind> {
    if channel.instrument != lynx_core::song::InstrumentKind::Vfx {
        return None;
    }
    read_state(channel.plugin_state.as_slice()).map(|s| s.kind)
}

// ---------------------------------------------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_curve_reads_flat_holds_and_tension() {
        let flat = MapCurve::flat(0.5);
        assert_eq!(flat.points.len(), 2);
        assert_eq!(flat.at(-1.0), 0.5);
        assert_eq!(flat.at(0.25), 0.5);
        assert_eq!(flat.at(2.0), 0.5);
        assert!(flat.is_flat(0.5));
        assert!(!flat.is_flat(0.4));

        let mut hold = MapCurve::flat(0.0);
        hold.points = vec![
            MapPoint { x: 0.0, y: 0.0, ..MapPoint::default() },
            MapPoint { x: 0.5, y: 1.0, ..MapPoint::default() },
            MapPoint { x: 1.0, y: 0.0, curve: 2, ..MapPoint::default() },
        ];
        assert_eq!(hold.at(0.25), 0.5);
        assert_eq!(hold.at(0.75), 1.0); // (curve type 2 holds the previous level)
        let mut bent = hold.clone();
        bent.points[2].curve = 0;
        bent.points[1].tension = 1.0;
        let straight = (0.5f64).powf(2.0f64.powf(-3.0));
        assert!((bent.at(0.25) - straight).abs() < 1e-12);
    }

    #[test]
    fn script_keeps_fl_scripts_as_they_are() {
        let mut s = default_script();
        assert_eq!(s.source(), "import flvfx as vfx");
        s.set_source("import flvfx as vfx\n\ndef onTriggerVoice(v):\n    v.trigger()\n");
        assert!(contains(
            &s.text,
            b"Source=import flvfx as vfx<linebreak><linebreak>def onTriggerVoice(v):<linebreak>"
        ));
        assert_eq!(s.source(), "import flvfx as vfx\n\ndef onTriggerVoice(v):\n    v.trigger()\n");
        assert_eq!(parse_script(&write_script(&s)), Some(s.clone()));
        assert!(parse_script(&[9, 0, 0, 0, b'x']).is_none());

        // the [Parameters] section, written after [Script] and before [Surface]
        s.set_parameters(&[("Speed".into(), "2".into()), ("Duration".into(), "196608".into())]);
        assert_eq!(s.parameters(), vec![("Speed".into(), "2".into()), ("Duration".into(), "196608".into())]);
        assert!(!s.has_surface());
        s.text.extend_from_slice(b"[Surface]\r\n");
        assert!(s.has_surface());
        s.set_parameters(&[("Speed".into(), "3".into())]);
        let text = String::from_utf8_lossy(&s.text);
        let params = text.find("[Parameters]").unwrap();
        let surface = text.find("[Surface]").unwrap();
        assert!(params < surface);
        assert_eq!(s.parameters(), vec![("Speed".into(), "3".into())]);
    }
}

