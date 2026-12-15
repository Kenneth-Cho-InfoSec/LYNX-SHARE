//! FL's FPC (pad drum sampler): its plugin state read and written. Port of `src/core/Fpc.cpp`.
//! Format in docs/analise/REA_rodada9.md §1. A state read and written back without an edit is the
//! same bytes: every chunk is kept, the ones not interpreted as raw bytes in their place.

pub type U16String = Vec<u16>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawChunk {
    pub position: i32,
    pub id: u32,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvelopePoint {
    pub time: f64,
    pub value: f64,
    pub tension: f32,
    pub kind: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    pub index: i32,
    pub index_reserved: i32,
    pub head_a: u32,
    pub head_b: u32,
    pub points: Vec<EnvelopePoint>,
    pub tail: [i32; 9],
    pub unparsed: Vec<u8>,
}

impl Default for Envelope {
    fn default() -> Self {
        Self {
            index: 0,
            index_reserved: 0,
            head_a: 1,
            head_b: 3,
            points: Vec::new(),
            tail: [0, 0, -1, -1, -1, 128, 128, 0, 128],
            unparsed: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub path: U16String,
    pub volume: i32,
    pub pan: i32,
    pub velocity_low: i32,
    pub velocity_high: i32,
    pub flags: i32,
    pub tune: i32,
    pub region: i32,
    pub more_params: Vec<i32>,
    pub extra: Vec<RawChunk>,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            path: Vec::new(),
            volume: 127,
            pan: 0,
            velocity_low: 0,
            velocity_high: 127,
            flags: 1,
            tune: 0,
            region: -1,
            more_params: Vec::new(),
            extra: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerMode {
    Random = 0,
    RandomAvoidPrevious = 1,
    CycleBackward = 2,
    Cycle = 3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pad {
    pub volume: i32,
    pub pan: i32,
    pub flags: i32,
    pub note: i32,
    pub output: i32,
    pub cut: i32,
    pub cut_by: i32,
    pub tune: i32,
    pub colour: i32,
    pub icon: i32,
    pub reserved: [i32; 6],
    pub more_params: Vec<i32>,
    pub name: U16String,
    pub trigger: [i32; 8],
    pub layers: Vec<Layer>,
    pub envelopes: Vec<Envelope>,
    pub extra: Vec<RawChunk>,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            volume: 99,
            pan: 0,
            flags: 0,
            note: 60,
            output: 0,
            cut: -1,
            cut_by: -1,
            tune: 0,
            colour: 0,
            icon: 0,
            reserved: [0; 6],
            more_params: Vec::new(),
            name: Vec::new(),
            trigger: [1, 0, 0, 0, 0, 0, 0, 0],
            layers: Vec::new(),
            envelopes: Vec::new(),
            extra: Vec::new(),
        }
    }
}

impl Pad {
    pub fn muted(&self) -> bool {
        (self.flags & 1) != 0
    }
    pub fn soloed(&self) -> bool {
        (self.flags & 2) != 0
    }
    pub fn one_layer_at_a_time(&self) -> bool {
        (self.flags & 8) != 0
    }
    pub fn mode(&self) -> LayerMode {
        match self.trigger[0] {
            1 => LayerMode::RandomAvoidPrevious,
            2 => LayerMode::CycleBackward,
            3 => LayerMode::Cycle,
            _ => LayerMode::Random,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Kit {
    pub version: u32,
    pub pads: Vec<Pad>,
    pub midi_loop: Option<U16String>,
    pub option_3: Option<Vec<u8>>,
    pub option_5: Option<Vec<u8>>,
    pub ui_state: Option<Vec<u8>>,
    pub extra: Vec<RawChunk>,
}

impl Default for Kit {
    fn default() -> Self {
        Self {
            version: NEWEST_VERSION,
            pads: Vec::new(),
            midi_loop: None,
            option_3: None,
            option_5: None,
            ui_state: None,
            extra: Vec::new(),
        }
    }
}

pub const OLDEST_VERSION: u32 = 0xF424B; // 1,000,011
pub const NEWEST_VERSION: u32 = 0x1E84E403; // what FL 2026 writes

const ID_LOOP: u32 = 1;
const ID_PAD: u32 = 2;
const ID_OPTION3: u32 = 3;
const ID_UI_STATE: u32 = 4;
const ID_OPTION5: u32 = 5;
const ID_PAD_PARAMS: u32 = 0x64;
const ID_PAD_NAME: u32 = 0x65;
const ID_PAD_TRIGGER: u32 = 0x66;
const ID_ENV_INDEX: u32 = 0x67;
const ID_ENV_BODY: u32 = 0x68;
const ID_LAYER: u32 = 0x69;
const ID_PAD_END: u32 = 0x6A;
const ID_LAYER_PATH: u32 = 0x12C;
const ID_LAYER_PARAMS: u32 = 0x12D;
const ID_LAYER_END: u32 = 0x12E;

const ENVELOPE_HEAD: usize = 12;
const ENVELOPE_POINT: usize = 24;
const ENVELOPE_TAIL: usize = 36;

// Text is UTF-16 from version 2,000,014 on, one byte per character before it.
fn wide_text(version: u32) -> bool {
    (if version >= 0x200000 { version >> 8 } else { version }) >= 2_000_014
}

#[derive(Clone, Copy)]
struct View<'a> {
    id: u32,
    data: &'a [u8],
}

// The chunks of a container, in order. Stops at a chunk that runs past the end.
fn chunks_of(p: &[u8]) -> Vec<View<'_>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + 12 <= p.len() {
        let id = u32::from_le_bytes(p[pos..pos + 4].try_into().unwrap());
        let size = u64::from_le_bytes(p[pos + 4..pos + 12].try_into().unwrap());
        pos += 12;
        if size > (p.len() - pos) as u64 {
            break;
        }
        let n = size as usize;
        out.push(View { id, data: &p[pos..pos + n] });
        pos += n;
    }
    out
}

fn bytes_of(c: &View) -> Vec<u8> {
    c.data.to_vec()
}

fn text_of(c: &View, wide: bool) -> U16String {
    if !wide {
        return c.data.iter().map(|&b| b as u16).collect();
    }
    let mut s = vec![0u16; c.data.len() / 2];
    for (i, ch) in s.iter_mut().enumerate() {
        *ch = c.data[i * 2] as u16 | ((c.data[i * 2 + 1] as u16) << 8);
    }
    s
}

fn ints_of(c: &View) -> Vec<i32> {
    c.data.chunks_exact(4).map(|b| i32::from_le_bytes(b.try_into().unwrap())).collect()
}

fn raw_of(c: &View, position: i32) -> RawChunk {
    RawChunk { position, id: c.id, body: bytes_of(c) }
}

fn read_envelope_body(c: &View, e: &mut Envelope) {
    let count = if c.data.len() >= ENVELOPE_HEAD + ENVELOPE_TAIL {
        u32::from_le_bytes(c.data[8..12].try_into().unwrap())
    } else {
        0
    };
    let body = c.data.len().saturating_sub(ENVELOPE_HEAD + ENVELOPE_TAIL);
    if c.data.len() < ENVELOPE_HEAD + ENVELOPE_TAIL || body / ENVELOPE_POINT != count as usize || body % ENVELOPE_POINT != 0 {
        e.unparsed = bytes_of(c);
        return;
    }
    e.head_a = u32::from_le_bytes(c.data[0..4].try_into().unwrap());
    e.head_b = u32::from_le_bytes(c.data[4..8].try_into().unwrap());
    e.points = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let p = &c.data[ENVELOPE_HEAD + i * ENVELOPE_POINT..];
        e.points.push(EnvelopePoint {
            time: f64::from_le_bytes(p[0..8].try_into().unwrap()),
            value: f64::from_le_bytes(p[8..16].try_into().unwrap()),
            tension: f32::from_le_bytes(p[16..20].try_into().unwrap()),
            kind: u32::from_le_bytes(p[20..24].try_into().unwrap()),
        });
    }
    let at = ENVELOPE_HEAD + count as usize * ENVELOPE_POINT;
    for (k, v) in e.tail.iter_mut().enumerate() {
        *v = i32::from_le_bytes(c.data[at + k * 4..at + k * 4 + 4].try_into().unwrap());
    }
}

fn read_layer(chunk: &View, wide: bool) -> Layer {
    let list = chunks_of(chunk.data);
    let mut layer = Layer::default();
    let (mut has_path, mut has_params) = (false, false);
    for (i, c) in list.iter().enumerate() {
        if c.id == ID_LAYER_PATH && !has_path && (!wide || c.data.len() % 2 == 0) {
            layer.path = text_of(c, wide);
            has_path = true;
        } else if c.id == ID_LAYER_PARAMS && !has_params && c.data.len() >= 28 && c.data.len() % 4 == 0 {
            let v = ints_of(c);
            layer.volume = v[0];
            layer.pan = v[1];
            layer.velocity_low = v[2];
            layer.velocity_high = v[3];
            layer.flags = v[4];
            layer.tune = v[5];
            layer.region = v[6];
            layer.more_params = v[7..].to_vec();
            has_params = true;
        } else if c.id == ID_LAYER_END && c.data.is_empty() && i + 1 == list.len() {
        } else {
            layer.extra.push(raw_of(c, i as i32));
        }
    }
    layer
}

fn read_pad(chunk: &View, wide: bool) -> Pad {
    let list = chunks_of(chunk.data);
    let mut pad = Pad::default();
    let (mut has_params, mut has_name, mut has_trigger, mut envelope_open) = (false, false, false, false);
    for (i, c) in list.iter().enumerate() {
        if c.id == ID_PAD_PARAMS && !has_params && c.data.len() >= 64 && c.data.len() % 4 == 0 {
            let v = ints_of(c);
            pad.volume = v[0];
            pad.pan = v[1];
            pad.flags = v[2];
            pad.note = v[3];
            pad.output = v[4];
            pad.cut = v[5];
            pad.cut_by = v[6];
            pad.tune = v[7];
            pad.colour = v[8];
            pad.icon = v[9];
            pad.reserved.copy_from_slice(&v[10..16]);
            pad.more_params = v[16..].to_vec();
            has_params = true;
        } else if c.id == ID_PAD_NAME && !has_name && (!wide || c.data.len() % 2 == 0) {
            pad.name = text_of(c, wide);
            has_name = true;
        } else if c.id == ID_PAD_TRIGGER && !has_trigger && c.data.len() == 32 {
            for (k, v) in pad.trigger.iter_mut().enumerate() {
                *v = i32::from_le_bytes(c.data[k * 4..k * 4 + 4].try_into().unwrap());
            }
            has_trigger = true;
        } else if c.id == ID_LAYER && pad.envelopes.is_empty() {
            pad.layers.push(read_layer(c, wide));
        } else if c.id == ID_ENV_INDEX && c.data.len() == 8 && !envelope_open {
            let mut e = Envelope::default();
            e.index = i32::from_le_bytes(c.data[0..4].try_into().unwrap());
            e.index_reserved = i32::from_le_bytes(c.data[4..8].try_into().unwrap());
            pad.envelopes.push(e);
            envelope_open = true;
        } else if c.id == ID_ENV_BODY && envelope_open {
            read_envelope_body(c, pad.envelopes.last_mut().unwrap());
            envelope_open = false;
        } else if c.id == ID_PAD_END && c.data.is_empty() && i + 1 == list.len() {
        } else {
            pad.extra.push(raw_of(c, i as i32));
        }
    }
    pad
}

#[derive(Clone)]
struct Item {
    id: u32,
    body: Vec<u8>,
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
fn put_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn text_bytes(s: &[u16], wide: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for &ch in s {
        if wide {
            out.push(ch as u8);
            out.push((ch >> 8) as u8);
        } else {
            out.push(if ch < 0x100 { ch as u8 } else { b'?' });
        }
    }
    out
}

// The known chunks in FL's order, with the unknown ones put back at the index they were read at.
fn container(mut items: Vec<Item>, extra: &[RawChunk]) -> Vec<u8> {
    for x in extra {
        let at = (x.position.max(0) as usize).min(items.len());
        items.insert(at, Item { id: x.id, body: x.body.clone() });
    }
    let mut out = Vec::new();
    for item in items {
        put_u32(&mut out, item.id);
        put_u64(&mut out, item.body.len() as u64);
        out.extend_from_slice(&item.body);
    }
    out
}

fn layer_bytes(layer: &Layer, wide: bool) -> Vec<u8> {
    let mut params = Vec::new();
    for v in [layer.volume, layer.pan, layer.velocity_low, layer.velocity_high, layer.flags, layer.tune, layer.region] {
        put_i32(&mut params, v);
    }
    for &v in &layer.more_params {
        put_i32(&mut params, v);
    }
    container(
        vec![
            Item { id: ID_LAYER_PATH, body: text_bytes(&layer.path, wide) },
            Item { id: ID_LAYER_PARAMS, body: params },
            Item { id: ID_LAYER_END, body: Vec::new() },
        ],
        &layer.extra,
    )
}

fn envelope_bytes(e: &Envelope) -> Vec<u8> {
    if !e.unparsed.is_empty() {
        return e.unparsed.clone();
    }
    let mut out = Vec::new();
    put_u32(&mut out, e.head_a);
    put_u32(&mut out, e.head_b);
    put_u32(&mut out, e.points.len() as u32);
    for p in &e.points {
        put_f64(&mut out, p.time);
        put_f64(&mut out, p.value);
        put_f32(&mut out, p.tension);
        put_u32(&mut out, p.kind);
    }
    for v in e.tail {
        put_i32(&mut out, v);
    }
    out
}

fn pad_bytes(pad: &Pad, wide: bool) -> Vec<u8> {
    let mut params = Vec::new();
    for v in [pad.volume, pad.pan, pad.flags, pad.note, pad.output, pad.cut, pad.cut_by, pad.tune, pad.colour, pad.icon] {
        put_i32(&mut params, v);
    }
    for v in pad.reserved {
        put_i32(&mut params, v);
    }
    for &v in &pad.more_params {
        put_i32(&mut params, v);
    }
    let mut trigger = Vec::new();
    for v in pad.trigger {
        put_i32(&mut trigger, v);
    }
    let mut items = vec![
        Item { id: ID_PAD_PARAMS, body: params },
        Item { id: ID_PAD_NAME, body: text_bytes(&pad.name, wide) },
        Item { id: ID_PAD_TRIGGER, body: trigger },
    ];
    for layer in &pad.layers {
        items.push(Item { id: ID_LAYER, body: layer_bytes(layer, wide) });
    }
    for e in &pad.envelopes {
        let mut index = Vec::new();
        put_i32(&mut index, e.index);
        put_i32(&mut index, e.index_reserved);
        items.push(Item { id: ID_ENV_INDEX, body: index });
        items.push(Item { id: ID_ENV_BODY, body: envelope_bytes(e) });
    }
    items.push(Item { id: ID_PAD_END, body: Vec::new() });
    container(items, &pad.extra)
}

pub fn read(state: &[u8]) -> Option<Kit> {
    if state.len() < 16 {
        return None;
    }
    let mut kit = Kit { version: u32::from_le_bytes(state[0..4].try_into().unwrap()), ..Default::default() };
    if kit.version < OLDEST_VERSION || kit.version > NEWEST_VERSION {
        return None;
    }
    let wide = wide_text(kit.version);
    let list = chunks_of(&state[4..]);
    let mut after_pads = false;
    for (i, c) in list.iter().enumerate() {
        if c.id == ID_PAD && !after_pads {
            kit.pads.push(read_pad(c, wide));
            continue;
        }
        if c.id == ID_LOOP && kit.midi_loop.is_none() && (!wide || c.data.len() % 2 == 0) && kit.option_3.is_none() && kit.option_5.is_none() && kit.ui_state.is_none() {
            kit.midi_loop = Some(text_of(c, wide));
        } else if c.id == ID_OPTION3 && kit.option_3.is_none() && kit.option_5.is_none() && kit.ui_state.is_none() {
            kit.option_3 = Some(bytes_of(c));
        } else if c.id == ID_OPTION5 && kit.option_5.is_none() && kit.ui_state.is_none() {
            kit.option_5 = Some(bytes_of(c));
        } else if c.id == ID_UI_STATE && kit.ui_state.is_none() {
            kit.ui_state = Some(bytes_of(c));
        } else {
            kit.extra.push(raw_of(c, i as i32));
        }
        after_pads = true;
    }
    Some(kit)
}

pub fn write(kit: &Kit) -> Vec<u8> {
    let wide = wide_text(kit.version);
    let mut items = Vec::new();
    for pad in &kit.pads {
        items.push(Item { id: ID_PAD, body: pad_bytes(pad, wide) });
    }
    if let Some(loop_) = &kit.midi_loop {
        items.push(Item { id: ID_LOOP, body: text_bytes(loop_, wide) });
    }
    if let Some(v) = &kit.option_3 {
        items.push(Item { id: ID_OPTION3, body: v.clone() });
    }
    if let Some(v) = &kit.option_5 {
        items.push(Item { id: ID_OPTION5, body: v.clone() });
    }
    if let Some(v) = &kit.ui_state {
        items.push(Item { id: ID_UI_STATE, body: v.clone() });
    }
    let mut out = Vec::new();
    put_u32(&mut out, kit.version);
    out.extend_from_slice(&container(items, &kit.extra));
    out
}

pub fn empty_kit() -> Kit {
    // FL's Empty.fst (FL Studio 2026)
    const NOTES: [i32; 32] = [
        37, 36, 42, 54, 40, 38, 46, 44, 48, 47, 45, 43, 49, 55, 51, 53, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75,
    ];
    let mut volume = Envelope::default();
    volume.index = 0;
    volume.points = vec![
        EnvelopePoint { time: 0.0, value: 0.0, tension: 0.0, kind: 0 },
        EnvelopePoint { time: 0.75, value: 1.0, tension: 0.2, kind: 0x1000000 },
        EnvelopePoint { time: 1.5, value: 0.5, tension: 0.2, kind: 0x1000000 },
        EnvelopePoint { time: 0.25, value: 0.0, tension: 0.2, kind: 0x1000000 },
    ];
    volume.tail = [0, 0, 1, -1, 2, 128, 128, 0, 128];

    let mut pan = Envelope::default();
    pan.index = 1;
    pan.points = vec![EnvelopePoint { time: 0.0, value: 0.5, tension: 0.2, kind: 0 }];

    let mut kit = Kit::default();
    for &note in &NOTES {
        let mut pad = Pad::default();
        pad.note = note;
        pad.layers.push(Layer::default());
        pad.envelopes = vec![volume.clone(), pan.clone()];
        kit.pads.push(pad);
    }
    kit.midi_loop = Some(from_utf8("World Loops\\Polka\\fpc_polka_10.mid"));
    kit.option_3 = Some(vec![1]);
    kit.ui_state = Some(vec![0; 32]);
    kit
}

pub fn to_utf8(text: &[u16]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < text.len() {
        let mut ch = text[i] as u32;
        if (0xD800..0xDC00).contains(&ch) && i + 1 < text.len() && (0xDC00..0xE000).contains(&(text[i + 1] as u32)) {
            ch = 0x10000 + ((ch - 0xD800) << 10) + (text[i + 1] as u32 - 0xDC00);
            i += 1;
        }
        out.push(char::from_u32(ch).unwrap_or('\u{FFFD}'));
        i += 1;
    }
    out
}

pub fn from_utf8(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_kit_roundtrips() {
        let kit = empty_kit();
        let bytes = write(&kit);
        let back = read(&bytes).unwrap();
        assert_eq!(back.pads.len(), 32);
        assert_eq!(back.pads[0].note, 37);
        assert_eq!(back.pads[0].envelopes.len(), 2);
        assert_eq!(back.midi_loop, kit.midi_loop);
        assert_eq!(back.option_3, kit.option_3);
        assert_eq!(back.ui_state, kit.ui_state);
        assert_eq!(write(&back), bytes);
    }

    #[test]
    fn version_gate_and_truncation() {
        assert_eq!(read(&[]), None);
        let mut bytes = write(&empty_kit());
        bytes[0] = 0;
        bytes[1] = 0;
        bytes[2] = 0;
        bytes[3] = 0;
        assert_eq!(read(&bytes), None);
        // a chunk running past the end ends its list there
        let kit = Kit { version: NEWEST_VERSION, pads: vec![Pad::default(), Pad::default()], ..Default::default() };
        let mut bytes = write(&kit);
        bytes.truncate(bytes.len() - 3);
        assert_eq!(read(&bytes).unwrap().pads.len(), 1);
    }

    #[test]
    fn unknown_chunks_keep_their_place() {
        let mut kit = Kit::default();
        kit.pads.push(Pad::default());
        kit.extra.push(RawChunk { position: 1, id: 0x999, body: vec![7, 8] });
        let bytes = write(&kit);
        let back = read(&bytes).unwrap();
        assert_eq!(back.extra, kit.extra);
        assert_eq!(write(&back), bytes);
    }

    #[test]
    fn text_utf16_roundtrip() {
        let s = from_utf8("héllo ✓");
        assert_eq!(to_utf8(&s), "héllo ✓");
        assert_eq!(to_utf8(&from_utf8("")), "");
        // a surrogate pair (Fpc.cpp toUtf8)
        assert_eq!(from_utf8("😀"), vec![0xD83D, 0xDE00]);
        assert_eq!(to_utf8(&[0xD83D, 0xDE00]), "😀");
    }

    // Derived from Fpc.h pad flags and the envelope record: bits and points survive.
    #[test]
    fn pad_flags_and_envelope_points() {
        let mut p = Pad::default();
        assert!(!p.muted() && !p.soloed() && !p.one_layer_at_a_time());
        p.flags = 1 | 2 | 8;
        assert!(p.muted() && p.soloed() && p.one_layer_at_a_time());
        p.flags = 4;
        assert!(!p.muted() && !p.soloed() && !p.one_layer_at_a_time());

        let mut kit = empty_kit();
        kit.pads[3].envelopes[0].points.push(EnvelopePoint { time: 2.0, value: 0.25, tension: -0.5, kind: 0x8000_0001 });
        let back = read(&write(&kit)).unwrap();
        assert_eq!(back.pads[3].envelopes[0], kit.pads[3].envelopes[0]);
    }

    // Derived from Fpc.cpp read: only the first of a known chunk is read; later ones stay raw in place.
    #[test]
    fn duplicate_known_chunks_become_extra() {
        let wide = wide_text(NEWEST_VERSION);
        let items = vec![
            Item { id: ID_LOOP, body: text_bytes(&from_utf8("first"), wide) },
            Item { id: ID_LOOP, body: text_bytes(&from_utf8("second"), wide) },
            Item { id: ID_OPTION3, body: vec![1] },
            Item { id: ID_OPTION3, body: vec![2] },
        ];
        let mut bytes = NEWEST_VERSION.to_le_bytes().to_vec();
        bytes.extend(container(items, &[]));
        let kit = read(&bytes).unwrap();
        assert_eq!(kit.midi_loop, Some(from_utf8("first")));
        assert_eq!(kit.option_3, Some(vec![1]));
        assert_eq!(kit.extra.iter().map(|c| c.id).collect::<Vec<_>>(), vec![ID_LOOP, ID_OPTION3]);
        let once = write(&kit);
        let twice = write(&read(&once).unwrap());
        assert_eq!(once, twice); // the raw chunks reach a fixed place
    }

    // Pad and layer fields keep their values through the file.
    #[test]
    fn pad_and_layer_fields_roundtrip() {
        let mut kit = empty_kit();
        let pad = &mut kit.pads[5];
        pad.name = from_utf8("Snare ✓");
        pad.volume = -3;
        pad.flags = 1 | 8;
        pad.trigger[7] = 9;
        pad.more_params = vec![11, 22];
        pad.layers[0].path = from_utf8("C:\\x.wav");
        pad.layers[0].velocity_low = 10;
        pad.layers[0].velocity_high = 100;
        pad.layers[0].more_params = vec![1, 2];
        let back = read(&write(&kit)).unwrap();
        assert_eq!(back.pads[5], kit.pads[5]);
        assert!(back.pads[5].muted() && back.pads[5].one_layer_at_a_time());
    }
}
