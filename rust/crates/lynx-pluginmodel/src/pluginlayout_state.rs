//! Minimal model-level state views for the state-backed editor controls of
//! `PluginLayout`.
//!
//! Only the parts of each effect's saved state that the controls read are
//! parsed; the DSP itself stays in its own crate. The formats follow the C++
//! effect headers and `core/StateParams.cpp`.

use lynx_core::song::mixer::EffectKind;

fn i32_at(data: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

fn u32_at(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

fn f32_at(data: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

pub(super) fn state_get(kind: EffectKind, state: &[u8], index: usize) -> Option<i32> {
    match kind {
        EffectKind::Maximus => maximus_get(state, index),
        EffectKind::MultibandDelay => multiband_get(state, index),
        EffectKind::Equo => equo_get(state, index),
        EffectKind::Convolver => convolver_get(state, index),
        EffectKind::Vocodex => vocodex_get(state, index),
        EffectKind::LovePhilter => love_philter_get(state, index),
        _ => None,
    }
}

/// StateParams.cpp `Table::with`: the state with control `index` set to `raw`
/// (clamped to the control's range). `None` when the kind's write side is not
/// ported here (Fruity Delay Bank is handled in `pluginlayout.rs`).
pub(super) fn state_with(kind: EffectKind, state: &[u8], index: usize, raw: i32) -> Option<Vec<u8>> {
    let raw = match crate::pluginlayout::state_table(kind).get(index) {
        Some(param) => raw.clamp(param.minimum, param.maximum),
        None => raw,
    };
    Some(match kind {
        EffectKind::Maximus => maximus_with(state, index, raw),
        EffectKind::MultibandDelay => multiband_with(state, index, raw),
        EffectKind::Equo => equo_with(state, index, raw),
        EffectKind::Convolver => convolver_with(state, index, raw),
        EffectKind::Vocodex => vocodex_with(state, index, raw),
        EffectKind::LovePhilter => love_philter_with(state, index, raw),
        _ => return None,
    })
}

// --- Maximus (MaximusFx.cpp) ----------------------------------------------------------------------------------------

// The LYNX container ("LXMX", version, build, band mix) is parsed by
// lynx-core-d's maximusfx::unpack, the Rust port of C++ maximusfx::pack/unpack.
// No Maximus/Harmless parser exists in lynx-dsp / lynx-fx / lynx-dsp-c /
// lynx-dsp-e (checked); lynx-ui-j's copy cannot be used here, as that crate
// depends on this one. Only the field extraction below is model-level.
fn maximus_get(slot: &[u8], index: usize) -> Option<i32> {
    let blob = lynx_core_d::fl_exact::maximusfx::unpack(slot)?;
    if index >= 59 || blob.state.len() < 4 + 4 * (index + 1) {
        return None;
    }
    if index == 5 && blob.mix >= 0 {
        return Some(blob.mix);
    }
    Some(i32_at(&blob.state, 4 + 4 * index))
}

fn maximus_with(slot: &[u8], index: usize, raw: i32) -> Vec<u8> {
    if index >= 59 {
        return slot.to_vec();
    }
    lynx_core_d::fl_exact::maximusfx::with_state_param(slot, index as i32, raw)
}

// --- Multiband Delay (MultibandDelayFx.cpp) -------------------------------------------------------------------------

const MB_CELLS: usize = lynx_fx::multiband_delay_fx::NUM_BANKS * 48;

fn multiband_get(state: &[u8], index: usize) -> Option<i32> {
    // An empty state is `mbdelay::State {}` in C++: its default constructor.
    let parsed = if state.is_empty() {
        lynx_fx::multiband_delay_fx::State::default()
    } else {
        lynx_fx::multiband_delay_fx::parse(state)?
    };
    let (raw, target, bank) = (parsed.raw.to_vec(), parsed.target_sel, parsed.bank);
    if index > MB_CELLS + 1 {
        return None;
    }
    Some(if index < MB_CELLS {
        raw[index]
    } else if index == MB_CELLS {
        target
    } else {
        bank
    })
}

fn multiband_with(state: &[u8], index: usize, raw: i32) -> Vec<u8> {
    let Some(mut parsed) = (if state.is_empty() {
        Some(lynx_fx::multiband_delay_fx::State::default())
    } else {
        lynx_fx::multiband_delay_fx::parse(state)
    }) else {
        return state.to_vec();
    };
    if index > MB_CELLS + 1 {
        return state.to_vec();
    }
    if index < MB_CELLS {
        parsed.raw[index] = raw.clamp(0, 1 << 30);
    } else if index == MB_CELLS {
        parsed.target_sel = raw.clamp(0, 2);
    } else {
        parsed.bank = raw.clamp(0, lynx_fx::multiband_delay_fx::NUM_BANKS as i32 - 1);
    }
    lynx_fx::multiband_delay_fx::serialize(&parsed)
}

// --- EQUO (EquoFx.cpp) -----------------------------------------------------------------------------------------------

const EQ_BANKS: usize = lynx_fx::equo_fx::NUM_BANKS;
const EQ_BANDS: usize = lynx_fx::equo_fx::NUM_BANDS;
const EQ_TARGETS: usize = lynx_fx::equo_fx::NUM_TARGETS;
const EQ_TABLE_AT: usize = 4 + EQ_BANDS * EQ_TARGETS * 8;

fn equo_get(state: &[u8], index: usize) -> Option<i32> {
    // The reference parser owns the version and size acceptance.
    lynx_fx::equo_fx::parse(state)?;
    if index >= EQ_BANKS * EQ_BANDS * EQ_TARGETS {
        return None;
    }
    let value = f32_at(state, EQ_TABLE_AT + 4 * index).clamp(0.0, 2.0);
    Some((value * 1000.0).round() as i32)
}

fn equo_with(state: &[u8], index: usize, raw: i32) -> Vec<u8> {
    if lynx_fx::equo_fx::parse(state).is_none() || index >= EQ_BANKS * EQ_BANDS * EQ_TARGETS {
        return state.to_vec();
    }
    let mut out = state.to_vec();
    let value = raw.clamp(0, 2000) as f32 / 1000.0;
    out[EQ_TABLE_AT + 4 * index..EQ_TABLE_AT + 4 * index + 4].copy_from_slice(&value.to_le_bytes());
    out
}

// --- Fruity Convolver (ConvolverFx.cpp) -----------------------------------------------------------------------------

// convolver::unpackBlob/parseState (the LXCV slot container and FL's state:
// version, the 4 raw params, source path or embedded WAV, 5 envelope maps,
// flags, the version>14 option int and the knobs) are ported in
// lynx_fx::convolver_fx, whose State mirrors the C++ struct field for field;
// this reader only extracts the controls StateParams.cpp's convolverTable
// `get` reads: knobs[1..5] for indices 0..3 and flags[3] (normalise) for 4.
fn convolver_get(blob: &[u8], index: usize) -> Option<i32> {
    let (fl_state, _ir_file) = lynx_fx::convolver_fx::unpack_blob(blob)?;
    let state = lynx_fx::convolver_fx::parse_state(&fl_state)?;
    if index > 4 {
        return None;
    }
    Some(if index == 4 {
        i32::from(state.flags[3] != 0)
    } else {
        state.knobs[index + 1]
    })
}

fn convolver_with(blob: &[u8], index: usize, raw: i32) -> Vec<u8> {
    if index > 4 {
        return blob.to_vec();
    }
    let Some((mut fl_state, ir_file)) = lynx_fx::convolver_fx::unpack_blob(blob) else {
        return blob.to_vec();
    };
    let Some(state) = lynx_fx::convolver_fx::parse_state(&fl_state) else {
        return blob.to_vec();
    };
    if index == 4 {
        if state.flags_at == 0 {
            return blob.to_vec();
        }
        fl_state[state.flags_at + 3] = raw as u8;
    } else {
        if state.knobs_at == 0 || index + 1 >= state.knob_count as usize {
            return blob.to_vec();
        }
        let at = state.knobs_at + 4 * (index + 1);
        fl_state[at..at + 4].copy_from_slice(&raw.to_le_bytes());
    }
    lynx_fx::convolver_fx::pack_blob(&fl_state, &ir_file)
}

// --- Vocodex (Vocodex.cpp) -------------------------------------------------------------------------------------------

const VOCODEX_DATA_TAG: &[u8; 8] = b"LXVXDATA";

// LYNX's install-data trailer after FL's state (C++ vocodex::splitInstallData).
fn vocodex_fl_state(slot: &[u8]) -> &[u8] {
    let length = slot.len();
    if length < 12 || &slot[length - 8..] != VOCODEX_DATA_TAG {
        return slot;
    }
    let trailer = u32_at(slot, length - 12) as usize;
    if trailer > length - 12 {
        return slot;
    }
    &slot[..length - 12 - trailer]
}

// FL's Vocodex state (13 maps, then the controls/options block) is parsed by
// lynx-core-d's vocodex::parse_state, the Rust port of C++ vocodex::parseState.
// No Vocodex parser exists in lynx-dsp / lynx-fx / lynx-dsp-c / lynx-dsp-e
// (checked; lynx-dsp-e's fruity_vocoder is the different Fruity Vocoder).
// parse_state clamps hold mode / order / unison / bands to exactly the ranges
// StateParams.cpp's vcxFields declares, and state_value01 clamps again.
fn vocodex_get(slot: &[u8], index: usize) -> Option<i32> {
    let state = vocodex_fl_state(slot);
    let parsed = lynx_core_d::fl_exact::vocodex::parse_state(state)?;
    if parsed.params_at == 0 || parsed.params_at + 116 > state.len() {
        return None;
    }
    Some(match index {
        0..=19 => parsed.params[index],
        20 => parsed.hold_mode,
        21 => parsed.order,
        22 => parsed.unison,
        23 => parsed.bands,
        24 => i32::from(parsed.draft()),
        25 => parsed.mod_in,
        26 => parsed.car_in,
        27 => i32::from(parsed.lr_encoding),
        28 => i32::from(parsed.min_times),
        29 => i32::from(parsed.to_mod),
        30 => i32::from(parsed.threaded),
        31 => i32::from(parsed.subtractive_gate),
        32 => i32::from(parsed.to_noise),
        33 => i32::from(parsed.from_car),
        34 => i32::from(parsed.from_consonants),
        _ => return None,
    })
}

fn vocodex_with(slot: &[u8], index: usize, raw: i32) -> Vec<u8> {
    let mut out = slot.to_vec();
    let state_len = vocodex_fl_state(slot).len();
    let Some(parsed) = lynx_core_d::fl_exact::vocodex::parse_state(&out[..state_len]) else {
        return out;
    };
    if parsed.params_at == 0 || parsed.params_at + 116 > state_len {
        return out;
    }
    let base = parsed.params_at;
    let put_i32 = |out: &mut [u8], at: usize, v: i32| {
        out[at..at + 4].copy_from_slice(&v.to_le_bytes());
    };
    match index {
        0..=19 => {
            let (lo, hi) = lynx_core_d::fl_exact::vocodex::control_range(index as i32);
            put_i32(&mut out, base + index * 4, raw.clamp(lo, hi));
        }
        20 => put_i32(&mut out, base + 80, raw.clamp(0, 1)),
        21 => put_i32(&mut out, base + 84, raw.clamp(1, 4)),
        22 => put_i32(&mut out, base + 88, raw.clamp(0, 4)),
        23 => put_i32(&mut out, base + 92, raw.clamp(5, 100)),
        // the draft flag reads back as `draft_field == 0`
        24 => put_i32(&mut out, base + 96, if raw != 0 { 0 } else { 1 }),
        25 => put_i32(&mut out, base + 100, raw),
        26 => put_i32(&mut out, base + 104, raw),
        27..=34 => out[base + 108 + (index - 27)] = u8::from(raw != 0),
        _ => {}
    }
    out
}

// --- Love Philter (LovePhilter.cpp) ---------------------------------------------------------------------------------

const PHILTER_GLOBALS: usize = 7;
const PHILTER_PER_UNIT: usize = 6;
const PHILTER_PER_ART: usize = 8;

fn options_size(version: i32) -> usize {
    if version >= 11 {
        0x21
    } else if version == 10 {
        0x20
    } else {
        0x1f
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        if count > self.data.len().saturating_sub(self.pos) {
            return None;
        }
        let slice = &self.data[self.pos..self.pos + count];
        self.pos += count;
        Some(slice)
    }

    fn skip(&mut self, count: usize) -> Option<()> {
        self.take(count).map(|_| ())
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn i32(&mut self) -> Option<i32> {
        let bytes = self.take(4)?;
        Some(i32::from_le_bytes(bytes.try_into().unwrap()))
    }

    fn f32(&mut self) -> Option<f32> {
        let bytes = self.take(4)?;
        Some(f32::from_le_bytes(bytes.try_into().unwrap()))
    }

    fn f64(&mut self) -> Option<f64> {
        let bytes = self.take(8)?;
        Some(f64::from_le_bytes(bytes.try_into().unwrap()))
    }
}

// philter::DocEnv / DocPoint (LovePhilter.h): one FL envelope record.
struct DocPoint {
    dt: f64,
    y: f64,
    tension: f32,
    mode: u8,
    pad: [u8; 3],
}

struct DocEnv {
    kind: i32,
    ver: i32,
    pts: Vec<DocPoint>,
    flags: i32,
    on: i32,
    decay: i32,
    loop_: i32,
    sus: i32,
}

impl Default for DocEnv {
    fn default() -> Self {
        Self { kind: 1, ver: 3, pts: Vec::new(), flags: 0, on: 0, decay: -1, loop_: -1, sus: -1 }
    }
}

fn read_doc_env(reader: &mut Reader) -> Option<DocEnv> {
    let mut env = DocEnv::default();
    env.kind = reader.i32()?;
    env.ver = reader.i32()?;
    let points = reader.i32()?;
    if !(0..=100000).contains(&points) {
        return None;
    }
    for _ in 0..points {
        let mut point = DocPoint { dt: 0.0, y: 0.0, tension: 0.0, mode: 0, pad: [0; 3] };
        if env.ver < 2 {
            point.dt = if env.kind == 6 { reader.f64()? } else { f64::from(reader.f32()?) };
            point.y = f64::from(reader.f32()?);
        } else {
            point.dt = reader.f64()?;
            point.y = reader.f64()?;
        }
        point.tension = reader.f32()?;
        if env.ver >= 1 {
            point.mode = reader.u8()?;
            point.pad.copy_from_slice(reader.take(3)?);
        }
        env.pts.push(point);
    }
    env.flags = reader.i32()?;
    env.on = reader.i32()?;
    env.decay = reader.i32()?;
    env.loop_ = reader.i32()?;
    env.sus = reader.i32()?;
    Some(env)
}

// philter::DocArt: lead, the three depth floats, 10 pattern envelopes with
// their 16 colour bytes each, the LFO envelope and its knobs, 3 maps.
struct DocArt {
    lead: i32,
    base: f32,
    env_depth: f32,
    lfo_depth: f32,
    pat: [DocEnv; 10],
    pat_knobs: [[u8; 16]; 10],
    lfo: DocEnv,
    lfo_knobs: Vec<i32>,
    maps: [DocEnv; 3],
}

impl Default for DocArt {
    fn default() -> Self {
        Self {
            lead: 0,
            base: 0.0,
            env_depth: 1.0,
            lfo_depth: 0.5,
            pat: std::array::from_fn(|_| DocEnv::default()),
            pat_knobs: [[0; 16]; 10],
            lfo: DocEnv::default(),
            lfo_knobs: Vec::new(),
            maps: std::array::from_fn(|_| DocEnv::default()),
        }
    }
}

// philter::DocUnit: the 12 raw params, mode/type, flat/enabled/wsOn bytes,
// the waveshaper curve, the shaper-bipolar byte, then 8 articulators.
struct DocUnit {
    p: [i32; 12],
    mode: i32,
    type_: i32,
    flat: u8,
    enabled: u8,
    ws_on: u8,
    ws: DocEnv,
    ws_bip: u8,
    art: [DocArt; 8],
}

impl Default for DocUnit {
    fn default() -> Self {
        Self {
            p: [0; 12],
            mode: 1,
            type_: 0,
            flat: 0,
            enabled: 0,
            ws_on: 0,
            ws: DocEnv::default(),
            ws_bip: 0,
            art: std::array::from_fn(|_| DocArt::default()),
        }
    }
}

// philter::Doc: the whole editable document (head globals/options raw, the
// 8 units, and the tail bytes past the last unit).
struct Doc {
    version_word: u32,
    version: i32,
    head: Vec<u8>,
    units: [DocUnit; 8],
    tail: Vec<u8>,
}

impl Doc {
    fn global(&self, index: usize) -> i32 {
        if index < 6 && self.head.len() >= 24 {
            i32_at(&self.head, 4 * index)
        } else {
            0
        }
    }

    fn option(&self, index: usize) -> i32 {
        if 24 + 4 * index + 4 <= self.head.len().min(24 + 28) {
            i32_at(&self.head, 24 + 4 * index)
        } else {
            0
        }
    }

    fn option_byte(&self, offset: usize) -> i32 {
        let at = 24 + offset;
        if offset >= 28 && offset < options_size(self.version) && at < self.head.len() {
            self.head[at] as i32
        } else {
            0
        }
    }

    fn use1(&self) -> i32 {
        let at = 24 + options_size(self.version);
        if self.version >= 2 && at < self.head.len() {
            self.head[at] as i32
        } else {
            0
        }
    }

    fn set_option(&mut self, index: usize, raw: i32) {
        if 24 + 4 * index + 4 <= self.head.len().min(24 + 28) {
            self.head[24 + 4 * index..24 + 4 * index + 4].copy_from_slice(&raw.to_le_bytes());
        }
    }

    fn set_option_byte(&mut self, offset: usize, raw: i32) {
        let at = 24 + offset;
        if offset >= 28 && offset < options_size(self.version) && at < self.head.len() {
            self.head[at] = raw as u8;
        }
    }

    fn set_use1(&mut self, raw: i32) {
        let at = 24 + options_size(self.version);
        if self.version >= 2 && at < self.head.len() {
            self.head[at] = u8::from(raw != 0);
        }
    }
}

// philter::readDoc, including parse()'s acceptance gate StateParams relies
// on (same version-word/zlib checks, and for version > 11 the trailing
// wsInterp byte parse() reads must be present or the document is rejected).
fn love_philter_doc(blob: &[u8]) -> Option<Doc> {
    if blob.len() < 8 {
        return None;
    }
    let word = u32_at(blob, 0);
    if word == 0x7fff_ffff || (word as i32) >= 0xc0004 {
        return None;
    }
    let version = if word > 0xffff { (word >> 16) as i32 } else { word as i32 };
    if !(1..=12).contains(&version) {
        return None;
    }
    let body = lynx_formats::inflate::inflate_zlib(&blob[4..], false, 16 << 20)?;
    let mut reader = Reader { data: &body, pos: 0 };
    reader.pos = 24 + options_size(version);
    if version >= 2 {
        reader.skip(5)?;
    }
    if version < 6 {
        let count = reader.i32()?;
        if count < 0 {
            return None;
        }
        reader.skip(count as usize)?;
    } else {
        let mut count = reader.u8()? as usize;
        if count == 255 {
            let big = reader.i32()?;
            if big < 0 {
                return None;
            }
            count = big as usize;
        }
        reader.skip(2 * count)?;
    }
    if reader.pos > body.len() {
        return None;
    }
    let head = body[..reader.pos].to_vec();
    let mut units: [DocUnit; 8] = std::array::from_fn(|_| DocUnit::default());
    for unit in &mut units {
        for param in &mut unit.p {
            *param = reader.i32()?;
        }
        unit.mode = reader.i32()?;
        unit.type_ = reader.i32()?;
        unit.flat = reader.u8()?;
        unit.enabled = reader.u8()?;
        unit.ws_on = reader.u8()?;
        unit.ws = read_doc_env(&mut reader)?;
        unit.ws_bip = reader.u8()?;
        for art in &mut unit.art {
            art.lead = reader.i32()?;
            art.base = reader.f32()?;
            art.env_depth = reader.f32()?;
            art.lfo_depth = reader.f32()?;
            for pattern in 0..10 {
                art.pat[pattern] = read_doc_env(&mut reader)?;
                art.pat_knobs[pattern].copy_from_slice(reader.take(16)?);
            }
            art.lfo = read_doc_env(&mut reader)?;
            let knobs = if art.lfo.ver >= 3 { 5 } else { 4 };
            art.lfo_knobs.reserve(knobs);
            for _ in 0..knobs {
                art.lfo_knobs.push(reader.i32()?);
            }
            for map in &mut art.maps {
                *map = read_doc_env(&mut reader)?;
            }
        }
    }
    if version > 11 && reader.pos >= body.len() {
        return None;
    }
    let tail = body[reader.pos..].to_vec();
    Some(Doc { version_word: word, version, head, units, tail })
}

// philter::readDoc (above) is the full document parser - head option
// globals, every unit's shaper-bipolar byte, all 10 patterns per articulator
// (not just the selected one) and the LFO knobs whether the LFO is on or
// off. lynx-core-d's parse_love_philter drops exactly those fields, so it
// cannot serve these controls. The extraction below is StateParams.cpp's
// lovePhilterTable `get`.
fn love_philter_get(state: &[u8], index: usize) -> Option<i32> {
    let doc = love_philter_doc(state)?;
    if index >= PHILTER_GLOBALS + 8 * PHILTER_PER_UNIT + 64 * PHILTER_PER_ART {
        return None;
    }
    if index < PHILTER_GLOBALS {
        return Some(match index {
            0 => i32::from(doc.option_byte(28) != 0),
            1 => i32::from(doc.option_byte(29) != 0),
            2 => i32::from(doc.option_byte(30) != 0),
            3 => i32::from(doc.option(5) > 0),
            4 => doc.option(6),
            5 => i32::from(doc.use1() != 0),
            _ => doc.option(4),
        });
    }
    let unit_index = index - PHILTER_GLOBALS;
    if unit_index < 8 * PHILTER_PER_UNIT {
        let unit = &doc.units[unit_index / PHILTER_PER_UNIT];
        return Some(match unit_index % PHILTER_PER_UNIT {
            0 => i32::from(unit.enabled != 0),
            1 => unit.type_,
            2 => unit.mode,
            3 => i32::from(unit.flat != 0),
            4 => i32::from(unit.ws_on != 0),
            _ => i32::from(unit.ws_bip != 0),
        });
    }
    let art_index = unit_index - 8 * PHILTER_PER_UNIT;
    let art = &doc.units[art_index / (8 * PHILTER_PER_ART)].art[(art_index / PHILTER_PER_ART) % 8];
    let envelope = &art.pat[(doc.global(5) - 1).clamp(0, 9) as usize];
    Some(match art_index % PHILTER_PER_ART {
        0 => i32::from(art.lfo.on != 0),
        1..=4 => *art.lfo_knobs.get(art_index % PHILTER_PER_ART - 1).unwrap_or(&0),
        5 => art.lfo.flags & 1,
        6 => i32::from(envelope.on != 0),
        _ => envelope.flags & 1,
    })
}

fn love_philter_set(doc: &mut Doc, index: usize, raw: i32) {
    if index < PHILTER_GLOBALS {
        match index {
            0 => doc.set_option_byte(28, raw),
            1 => doc.set_option_byte(29, raw),
            2 => doc.set_option_byte(30, raw),
            3 => doc.set_option(5, raw),
            4 => doc.set_option(6, raw),
            5 => doc.set_use1(raw),
            _ => doc.set_option(4, raw),
        }
        return;
    }
    let unit_index = index - PHILTER_GLOBALS;
    if unit_index < 8 * PHILTER_PER_UNIT {
        let unit = &mut doc.units[unit_index / PHILTER_PER_UNIT];
        match unit_index % PHILTER_PER_UNIT {
            0 => unit.enabled = raw as u8,
            1 => unit.type_ = raw,
            2 => unit.mode = raw,
            3 => unit.flat = raw as u8,
            4 => unit.ws_on = raw as u8,
            _ => unit.ws_bip = raw as u8,
        }
        return;
    }
    let k = unit_index - 8 * PHILTER_PER_UNIT;
    let envelope = (doc.global(5) - 1).clamp(0, 9) as usize;
    let art = &mut doc.units[k / (8 * PHILTER_PER_ART)].art[(k / PHILTER_PER_ART) % 8];
    match k % PHILTER_PER_ART {
        0 => art.lfo.on = raw,
        1..=4 => {
            let knob = k % PHILTER_PER_ART - 1;
            if let Some(value) = art.lfo_knobs.get_mut(knob) {
                *value = raw;
            }
        }
        5 => art.lfo.flags = if raw != 0 { art.lfo.flags | 1 } else { art.lfo.flags & !1 },
        6 => art.pat[envelope].on = raw,
        _ => art.pat[envelope].flags = if raw != 0 { art.pat[envelope].flags | 1 } else { art.pat[envelope].flags & !1 },
    }
}

fn write_doc_env(out: &mut Vec<u8>, env: &DocEnv) {
    out.extend_from_slice(&env.kind.to_le_bytes());
    out.extend_from_slice(&env.ver.to_le_bytes());
    out.extend_from_slice(&(env.pts.len() as i32).to_le_bytes());
    for point in &env.pts {
        if env.ver < 2 {
            if env.kind == 6 {
                out.extend_from_slice(&point.dt.to_le_bytes());
            } else {
                out.extend_from_slice(&(point.dt as f32).to_le_bytes());
            }
            out.extend_from_slice(&(point.y as f32).to_le_bytes());
        } else {
            out.extend_from_slice(&point.dt.to_le_bytes());
            out.extend_from_slice(&point.y.to_le_bytes());
        }
        out.extend_from_slice(&point.tension.to_le_bytes());
        if env.ver >= 1 {
            out.push(point.mode);
            out.extend_from_slice(&point.pad);
        }
    }
    for value in [env.flags, env.on, env.decay, env.loop_, env.sus] {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

fn write_doc(doc: &Doc) -> Vec<u8> {
    let mut body = doc.head.clone();
    for unit in &doc.units {
        for param in unit.p {
            body.extend_from_slice(&param.to_le_bytes());
        }
        body.extend_from_slice(&unit.mode.to_le_bytes());
        body.extend_from_slice(&unit.type_.to_le_bytes());
        body.extend_from_slice(&[unit.flat, unit.enabled, unit.ws_on]);
        write_doc_env(&mut body, &unit.ws);
        body.push(unit.ws_bip);
        for art in &unit.art {
            body.extend_from_slice(&art.lead.to_le_bytes());
            body.extend_from_slice(&art.base.to_le_bytes());
            body.extend_from_slice(&art.env_depth.to_le_bytes());
            body.extend_from_slice(&art.lfo_depth.to_le_bytes());
            for pattern in 0..10 {
                write_doc_env(&mut body, &art.pat[pattern]);
                body.extend_from_slice(&art.pat_knobs[pattern]);
            }
            write_doc_env(&mut body, &art.lfo);
            for knob in &art.lfo_knobs {
                body.extend_from_slice(&knob.to_le_bytes());
            }
            for map in &art.maps {
                write_doc_env(&mut body, map);
            }
        }
    }
    body.extend_from_slice(&doc.tail);
    let mut out = doc.version_word.to_le_bytes().to_vec();
    out.extend_from_slice(&lynx_formats::inflate::zlib_stored(&body));
    out
}

fn love_philter_with(state: &[u8], index: usize, raw: i32) -> Vec<u8> {
    let Some(mut doc) = love_philter_doc(state) else {
        return state.to_vec();
    };
    if index >= PHILTER_GLOBALS + 8 * PHILTER_PER_UNIT + 64 * PHILTER_PER_ART {
        return state.to_vec();
    }
    love_philter_set(&mut doc, index, raw);
    write_doc(&doc)
}

// --- StateParams.cpp Table::text (the value as the editor shows it) ------------------------------------------------

fn pan_text(value: f64) -> String {
    if value.abs() < 0.005 {
        return "Centered".to_string();
    }
    format!("{:.0}%", value.abs() * 100.0) + if value < 0.0 { " left" } else { " right" }
}

// MaximusFx.cpp's helpers: the time law T(v) = 2·(501^(v/10000) − 1) ms, the
// L7 gain law (7^x − 1)/6 and its dB text.
fn maximus_time_ms(value: i32) -> f64 {
    2.0 * (501.0f64.powf(value as f64 / 10000.0) - 1.0)
}

fn maximus_gain_text(value: i32) -> String {
    let gain = (7.0f64.powf(value as f64 / 1000.0) - 1.0) / 6.0;
    if gain <= 0.0 { "-inf dB".to_string() } else { format!("{:+.1} dB", 20.0 * gain.log10()) }
}

fn maximus_ms_text(ms: f64) -> String {
    if ms < 10.0 {
        format!("{ms:.2} ms")
    } else if ms < 100.0 {
        format!("{ms:.1} ms")
    } else {
        format!("{ms:.0} ms")
    }
}

fn maximus_text(index: i32, raw: i32) -> String {
    match index {
        0 | 2 => return format!("{} Hz", (30.0 * 533.33f64.powf(raw as f64 / 65536.0)).round() as i64),
        1 | 3 => return if raw != 0 { "24 dB/oct" } else { "12 dB/oct" }.to_string(),
        4 => return maximus_ms_text(maximus_time_ms(raw)),
        5 => return format!("{:.1}%", raw as f64 / 10.0),
        6 => {
            return if raw < 0 {
                "Off".to_string()
            } else {
                format!("{:.1} Hz", 5.0 * 16.0f64.powf(raw as f64 / 65536.0))
            };
        }
        _ => {}
    }
    if index < 7 || index >= 59 {
        return String::new();
    }
    let band = (index - 7) / 13;
    match (index - 7) % 13 {
        0 => ["On", "Compression off", "Muted", "Off"][raw.clamp(0, 3) as usize].to_string(),
        1 | 2 | 5 => maximus_gain_text(raw),
        3 => format!("{:+.0}%", raw as f64 / 10.0),
        4 => {
            if raw == 0 {
                "No saturation".to_string()
            } else {
                format!("{} {:.0}%", if raw < 0 { "Mode A" } else { "Mode B" }, (raw as f64).abs() / 10.0)
            }
        }
        6 => {
            if raw == 0 && band < 3 {
                "Default".to_string()
            } else {
                maximus_ms_text(maximus_time_ms(raw))
            }
        }
        7 => {
            if raw == 0 {
                "Default".to_string()
            } else {
                maximus_ms_text(2.0 * maximus_time_ms(raw))
            }
        }
        9 => maximus_ms_text(2.0 * maximus_time_ms(raw)),
        8 | 10 => format!("{raw}"),
        11 => maximus_ms_text(maximus_time_ms(raw)),
        12 => if raw != 0 { "RMS" } else { "Peak" }.to_string(),
        _ => String::new(),
    }
}

fn multiband_text(index: usize, raw: i32) -> String {
    if index == MB_CELLS {
        return ["Delay", "Volume", "Pan"][raw.clamp(0, 2) as usize].to_string();
    }
    if index == MB_CELLS + 1 {
        return format!("Bank {:.0}", raw as f64 + 1.0);
    }
    let value = raw as f64 / f64::from(1u32 << 30);
    if (index % 48) / 16 == 2 {
        pan_text(value * 2.0 - 1.0)
    } else {
        format!("{:.0}%", value * 100.0)
    }
}

fn equo_text(index: usize, raw: i32) -> String {
    let value = raw as f64 / 1000.0;
    match index % 3 {
        0 => {
            if value <= 0.0 {
                "-inf dB".to_string()
            } else {
                format!("{:+.1} dB", 20.0 * value.log10())
            }
        }
        1 => pan_text(value - 1.0),
        _ => format!("{:.0}%", value * 50.0),
    }
}

fn convolver_text(index: usize, raw: i32) -> String {
    let x = raw as f64 * 0.001;
    match index {
        0 => format!("{:.1} ms", (7.0f64.powf(x) - 1.0) * 83.333),
        1 => format!("{:.0}%", x * 100.0),
        2 => format!("{:.2}x", 2.0f64.powf(x)),
        3 => format!("{:.0}%", x * 100.0),
        _ => if raw != 0 { "On" } else { "Off" }.to_string(),
    }
}

const PHILTER_TYPE_NAMES: [&str; 12] = [
    "Chocolate state variable",
    "Lime low pass",
    "Lime high pass",
    "Vanilla low pass",
    "Vanilla band pass",
    "Vanilla band stop",
    "Vanilla high pass",
    "Vanilla all pass",
    "Vanilla low shelf",
    "Vanilla peaking",
    "Vanilla high shelf",
    "Mango low pass",
];
const PHILTER_MODE_NAMES: [&str; 6] = ["Off", "Single", "Dual", "Triple", "Alt dual", "Alt triple"];

fn love_philter_text(index: i32, raw: i32) -> String {
    if index == 4 {
        return if raw == 0 { "Off".to_string() } else { format!("{:.0}x", 2.0f64.powf(raw as f64)) };
    }
    if index == 6 {
        return if raw < 0 { "None".to_string() } else { format!("Unit {:.0}", raw as f64 + 1.0) };
    }
    if index < PHILTER_GLOBALS as i32 {
        return if raw != 0 { "On" } else { "Off" }.to_string();
    }
    let j = index - PHILTER_GLOBALS as i32;
    if j < (8 * PHILTER_PER_UNIT) as i32 {
        return match j % PHILTER_PER_UNIT as i32 {
            1 => PHILTER_TYPE_NAMES[raw.clamp(0, 11) as usize].to_string(),
            2 => PHILTER_MODE_NAMES[raw.clamp(0, 5) as usize].to_string(),
            _ => if raw != 0 { "On" } else { "Off" }.to_string(),
        };
    }
    match (j - (8 * PHILTER_PER_UNIT) as i32) % PHILTER_PER_ART as i32 {
        1 => format!("{:.2} Hz", (10001.0f64.powf(raw as f64 / 65536.0) - 1.0) / 625.0),
        2..=4 => format!("{:.0}%", raw as f64 / 1.28),
        _ => if raw != 0 { "On" } else { "Off" }.to_string(),
    }
}

fn vocodex_text(index: i32, raw: i32) -> String {
    let db = |gain: f64| {
        if gain <= 1e-9 { "-inf dB".to_string() } else { format!("{:+.1} dB", 20.0 * gain.log10()) }
    };
    let hz = |value: i32| format!("{:.0} Hz", 40.0 * 375.0f64.powf(value as f64 / 65536.0));
    let ms = |value: i32, k: f64| format!("{:.1} ms", (501.0f64.powf(value as f64 / 10000.0) - 1.0) * k);
    match index {
        0 => db((7.0f64.powf(raw as f64 / 1000.0) - 1.0) / 6.0),
        1 => format!("{:.0}%", raw as f64 / 10.0),
        2 | 4 => db((11.0f64.powf(raw as f64 / 12800.0) - 1.0) / 10.0),
        3 | 7 => if raw == 0 { "Off".to_string() } else { hz(raw) },
        5 => if raw >= 65536 { "Off".to_string() } else { hz(raw) },
        6 => db(0.5 * (7.0f64.powf(raw as f64 / 12800.0) - 1.0) / 6.0),
        8 => ms(raw, 0.5),
        9 => ms(raw, 2.0),
        11 => ms(raw, 4.0),
        10 | 12 => format!("x{:.2}", 2.0f64.powf(raw as f64 / 1000.0)),
        14 => format!("{:.2}", 0.5 * (5.0f64.powf(raw as f64 / 1000.0) - 1.0)),
        15 => format!("{:.0}%", raw as f64),
        16 => format!("x{:.2}", 2.0f64.powf(raw as f64 / 1000.0) / 4.0),
        17 => format!("{raw:+} ct"),
        18 => format!("{:.3} oct", raw as f64 / 1000.0),
        19 => format!("{:.0}%", raw as f64 * 100.0 / 128.0),
        20 => if raw != 0 { "RMS" } else { "Peak" }.to_string(),
        21 | 23 => format!("{raw}"),
        22 => format!("{}", raw + 1),
        25 => format!("{raw}"),
        26 => if raw < 0 { "Synth".to_string() } else { format!("{raw}") },
        _ => if raw != 0 { "On" } else { "Off" }.to_string(),
    }
}

/// StateParams.cpp `Table::text` for one state control. `None` when the kind
/// has no state controls or its text is not ported here.
pub(super) fn state_text(kind: EffectKind, index: usize, raw: i32) -> Option<String> {
    Some(match kind {
        EffectKind::Maximus => maximus_text(index as i32, raw),
        EffectKind::MultibandDelay => multiband_text(index, raw),
        EffectKind::Equo => equo_text(index, raw),
        EffectKind::Convolver => convolver_text(index, raw),
        EffectKind::Vocodex => vocodex_text(index as i32, raw),
        EffectKind::LovePhilter => love_philter_text(index as i32, raw),
        // Fruity Delay Bank's text (fldbank::controlText) lives in
        // pluginlayout.rs, which handles that kind before delegating here.
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- Convolver builders (ConvolverFx.cpp parseState layout) ----

    fn cx_env(points: &[(f64, f64, f32, u8)]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&1i32.to_le_bytes());
        v.extend_from_slice(&3i32.to_le_bytes());
        v.extend_from_slice(&(points.len() as i32).to_le_bytes());
        for &(dt, y, tension, mode) in points {
            v.extend_from_slice(&dt.to_le_bytes());
            v.extend_from_slice(&y.to_le_bytes());
            v.extend_from_slice(&tension.to_le_bytes());
            v.push(mode);
            v.extend_from_slice(&[9u8, 8, 7]);
        }
        v.extend_from_slice(&[0u8; 20]);
        v
    }

    fn cx_fl_state(version_word: u32, from_file: bool, path: &[u8], escape_len: bool, wav: &[u8], knobs: &[i32], flags: [u8; 4]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&version_word.to_le_bytes());
        for p in [100i32, 200, 300, 400] {
            v.extend_from_slice(&p.to_le_bytes());
        }
        v.push(u8::from(from_file));
        if escape_len {
            v.push(0xff);
            v.extend_from_slice(&(path.len() as u32).to_le_bytes());
        } else {
            v.push(path.len() as u8);
        }
        v.extend_from_slice(path);
        if !from_file {
            v.extend_from_slice(&(wav.len() as i32).to_le_bytes());
            v.extend_from_slice(wav);
        }
        v.extend_from_slice(&[0u8; 0x24]);
        v.extend_from_slice(&cx_env(&[(0.5, 0.25, 0.75, 3)]));
        v.extend_from_slice(&cx_env(&[]));
        v.extend_from_slice(&cx_env(&[(0.1, 0.2, 0.3, 1), (0.4, 0.5, 0.6, 2)]));
        v.extend_from_slice(&cx_env(&[]));
        v.extend_from_slice(&cx_env(&[(0.0, 0.0, 0.0, 0), (0.25, 0.75, -0.5, 7)]));
        v.extend_from_slice(&flags);
        let version = if version_word > 0xffff { version_word >> 16 } else { version_word };
        if version > 14 {
            v.extend_from_slice(&77i32.to_le_bytes());
        }
        for k in knobs {
            v.extend_from_slice(&k.to_le_bytes());
        }
        v
    }

    fn cx_blob(fl: &[u8], ir: &[u8]) -> Vec<u8> {
        let mut v = b"LXCV".to_vec();
        v.extend_from_slice(&1u32.to_le_bytes());
        v.extend_from_slice(&(fl.len() as u32).to_le_bytes());
        v.extend_from_slice(fl);
        v.extend_from_slice(&(ir.len() as u32).to_le_bytes());
        v.extend_from_slice(ir);
        v
    }

    #[test]
    fn convolver_parses_every_state_field() {
        let fl = cx_fl_state((15 << 16) | 3, true, b"imp.wav", false, &[], &[9, 100, 200, 300, 400], [0, 0, 0, 1]);
        let s = lynx_fx::convolver_fx::parse_state(&fl).unwrap();
        assert_eq!(s.version, 15);
        assert_eq!(s.params, [100, 200, 300, 400]);
        assert!(s.from_file);
        assert_eq!(s.path, "imp.wav");
        assert!(s.wav.is_empty());
        assert_eq!(s.envelopes[0].len(), 1);
        assert_eq!(s.envelopes[2].len(), 2);
        let pt = s.envelopes[4][1];
        assert_eq!((pt.dt, pt.y, pt.tension, pt.mode), (0.25, 0.75, -0.5, 7));
        assert_eq!(s.flags, [0, 0, 0, 1]);
        assert_eq!(s.option, 77);
        assert_eq!(s.knobs, [9, 100, 200, 300, 400]);
        assert_eq!(s.knob_count, 5);
        assert_eq!(s.eq_end, s.flags_at);
        assert!(s.eq_at < s.eq_end && s.flags_at < s.knobs_at);
        assert_eq!(s.knobs_at + 20, fl.len());
        let blob = cx_blob(&fl, &[9, 9, 9]);
        assert_eq!(convolver_get(&blob, 0), Some(100));
        assert_eq!(convolver_get(&blob, 1), Some(200));
        assert_eq!(convolver_get(&blob, 2), Some(300));
        assert_eq!(convolver_get(&blob, 3), Some(400));
        assert_eq!(convolver_get(&blob, 4), Some(1));
        assert_eq!(convolver_get(&blob, 5), None);
    }

    #[test]
    fn convolver_version10_has_four_knobs_and_embedded_wav_reads() {
        let fl = cx_fl_state(10, false, b"", false, &[1, 2, 3, 4], &[9, 100, 200, 300], [0, 0, 0, 0]);
        let s = lynx_fx::convolver_fx::parse_state(&fl).unwrap();
        assert_eq!(s.version, 10);
        assert!(!s.from_file);
        assert_eq!(s.wav, vec![1, 2, 3, 4]);
        assert_eq!(s.option, 0);
        assert_eq!(s.knob_count, 4);
        assert_eq!(s.knobs, [9, 100, 200, 300, 1000]);
        let blob = cx_blob(&fl, &[]);
        assert_eq!(convolver_get(&blob, 3), Some(1000)); // EQ amount at its default
        assert_eq!(convolver_get(&blob, 4), Some(0));
        // The 0xff length escape for a long path.
        let path = vec![b'a'; 300];
        let fl = cx_fl_state(15, true, &path, true, &[], &[0, 0, 0, 0, 0], [0; 4]);
        let s = lynx_fx::convolver_fx::parse_state(&fl).unwrap();
        assert_eq!(s.path.len(), 300);
    }

    #[test]
    fn convolver_rejects_bad_and_truncated_states() {
        let fl = cx_fl_state(15, true, b"imp.wav", false, &[], &[9, 100, 200, 300, 400], [0, 0, 0, 1]);
        let blob = cx_blob(&fl, &[9, 9, 9]);
        // Every container prefix shorter than the whole blob rejects.
        for cut in 0..blob.len() {
            assert_eq!(convolver_get(&blob[..cut], 0), None, "container cut {cut}");
        }
        // Every FL-state prefix repacked into a sound container rejects.
        for cut in 0..fl.len() {
            assert_eq!(lynx_fx::convolver_fx::parse_state(&fl[..cut]), None, "fl cut {cut}");
        }
        let mut bad = blob.clone();
        bad[3] = b'X';
        assert_eq!(convolver_get(&bad, 0), None);
        let mut bad = blob.clone();
        bad[4] = 2;
        assert_eq!(convolver_get(&bad, 0), None);
        for word in [9u32, 0xf0004] {
            let fl = cx_fl_state(word, true, b"imp.wav", false, &[], &[9, 100, 200, 300, 400], [0; 4]);
            assert_eq!(convolver_get(&cx_blob(&fl, &[]), 0), None, "word {word:#x}");
        }
        // An envelope claiming more than 100000 points rejects.
        let mut fl = cx_fl_state(15, true, b"imp.wav", false, &[], &[9, 100, 200, 300, 400], [0; 4]);
        let env_at = 4 + 16 + 1 + 1 + 7 + 0x24;
        fl[env_at + 8..env_at + 12].copy_from_slice(&100001i32.to_le_bytes());
        assert_eq!(convolver_get(&cx_blob(&fl, &[]), 0), None);
    }

    // ---- Love Philter builders (LovePhilter.cpp readDoc layout) ----

    fn lp_env(kind: i32, ver: i32, pts: &[(f64, f64, f32, u8)], flags: i32, on: i32, decay: i32, loop_: i32, sus: i32) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&kind.to_le_bytes());
        v.extend_from_slice(&ver.to_le_bytes());
        v.extend_from_slice(&(pts.len() as i32).to_le_bytes());
        for &(dt, y, tension, mode) in pts {
            if ver < 2 {
                if kind == 6 {
                    v.extend_from_slice(&dt.to_le_bytes());
                } else {
                    v.extend_from_slice(&(dt as f32).to_le_bytes());
                }
                v.extend_from_slice(&(y as f32).to_le_bytes());
            } else {
                v.extend_from_slice(&dt.to_le_bytes());
                v.extend_from_slice(&y.to_le_bytes());
            }
            v.extend_from_slice(&tension.to_le_bytes());
            if ver >= 1 {
                v.push(mode);
                v.extend_from_slice(&[5u8, 6, 7]);
            }
        }
        for x in [flags, on, decay, loop_, sus] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v
    }

    fn lp_empty_env() -> Vec<u8> {
        lp_env(1, 3, &[], 0, 0, -1, -1, -1)
    }

    fn lp_adler(body: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in body {
            a = (a + u32::from(byte)) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }

    fn lp_zlib_stored(body: &[u8]) -> Vec<u8> {
        assert!(body.len() < 65536);
        let mut v = vec![0x78, 0x01, 1];
        v.extend_from_slice(&(body.len() as u16).to_le_bytes());
        v.extend_from_slice(&(!(body.len() as u16)).to_le_bytes());
        v.extend_from_slice(body);
        v.extend_from_slice(&lp_adler(body).to_be_bytes());
        v
    }

    fn lp_body(version: i32, tail_byte: bool) -> Vec<u8> {
        let mut v = Vec::new();
        for g in [11i32, 22, 33, 44, 55, 3] {
            v.extend_from_slice(&g.to_le_bytes());
        }
        for o in [101i32, 202, 303, 404, 5, 1, 2] {
            v.extend_from_slice(&o.to_le_bytes());
        }
        let opt_size = options_size(version);
        v.extend_from_slice(&[1, 0, 1, 0, 0]);
        v.resize(24 + opt_size, 0);
        v.push(1); // USE1
        v.extend_from_slice(&999i32.to_le_bytes());
        v.push(0); // name length (UTF-16 count)
        for unit in 0..8 {
            if unit == 0 {
                for p in 100i32..112 {
                    v.extend_from_slice(&p.to_le_bytes());
                }
                v.extend_from_slice(&2i32.to_le_bytes());
                v.extend_from_slice(&3i32.to_le_bytes());
                v.extend_from_slice(&[1, 0, 1]);
                v.extend_from_slice(&lp_env(6, 2, &[(0.5, 0.25, 0.75, 7)], 5, 1, 9, 8, 7));
                v.push(1); // wsBip
            } else {
                v.extend_from_slice(&[0u8; 48]);
                v.extend_from_slice(&1i32.to_le_bytes());
                v.extend_from_slice(&0i32.to_le_bytes());
                v.extend_from_slice(&[0, 1, 0]);
                v.extend_from_slice(&lp_empty_env());
                v.push(0);
            }
            for art in 0..8 {
                if unit == 0 && art == 0 {
                    v.extend_from_slice(&42i32.to_le_bytes());
                    v.extend_from_slice(&1.5f32.to_le_bytes());
                    v.extend_from_slice(&0.25f32.to_le_bytes());
                    v.extend_from_slice(&0.75f32.to_le_bytes());
                    for pat in 0..10 {
                        let env = if pat == 1 {
                            lp_env(1, 3, &[], 1, 1, -1, -1, -1) // non-selected: on, tempo
                        } else if pat == 2 {
                            lp_env(1, 3, &[], 1, 0, -1, -1, -1) // selected: tempo while off
                        } else {
                            lp_empty_env()
                        };
                        v.extend_from_slice(&env);
                        if pat == 2 {
                            v.extend_from_slice(&(1u8..=16).collect::<Vec<u8>>());
                        } else {
                            v.extend_from_slice(&[0u8; 16]);
                        }
                    }
                    v.extend_from_slice(&lp_env(1, 3, &[(0.1, 0.2, 0.3, 4)], 1, 0, -1, -1, -1));
                    for k in [111i32, 222, 333, 444, 555] {
                        v.extend_from_slice(&k.to_le_bytes());
                    }
                    v.extend_from_slice(&lp_env(1, 1, &[(0.5, 0.6, 0.7, 9)], 2, 1, 3, 4, 5));
                    v.extend_from_slice(&lp_empty_env());
                    v.extend_from_slice(&lp_empty_env());
                } else if unit == 0 && art == 1 {
                    v.extend_from_slice(&[0u8; 16]);
                    for _ in 0..10 {
                        v.extend_from_slice(&lp_empty_env());
                        v.extend_from_slice(&[0u8; 16]);
                    }
                    v.extend_from_slice(&lp_env(1, 2, &[], 0, 1, -1, -1, -1));
                    for k in [10i32, 20, 30, 40] {
                        v.extend_from_slice(&k.to_le_bytes());
                    }
                    for _ in 0..3 {
                        v.extend_from_slice(&lp_empty_env());
                    }
                } else {
                    v.extend_from_slice(&[0u8; 16]);
                    for _ in 0..10 {
                        v.extend_from_slice(&lp_empty_env());
                        v.extend_from_slice(&[0u8; 16]);
                    }
                    v.extend_from_slice(&lp_empty_env());
                    for _ in 0..5 {
                        v.extend_from_slice(&0i32.to_le_bytes());
                    }
                    for _ in 0..3 {
                        v.extend_from_slice(&lp_empty_env());
                    }
                }
            }
        }
        if tail_byte {
            v.push(0xab);
        }
        v
    }

    fn lp_blob(version: i32, tail_byte: bool) -> Vec<u8> {
        let mut v = version.to_le_bytes().to_vec();
        v.extend_from_slice(&lp_zlib_stored(&lp_body(version, tail_byte)));
        v
    }

    #[test]
    fn love_philter_doc_keeps_every_field() {
        let blob = lp_blob(12, true);
        let doc = love_philter_doc(&blob).unwrap();
        assert_eq!(doc.version, 12);
        assert_eq!(doc.version_word, 12);
        assert_eq!(doc.head.len(), 63);
        assert_eq!(doc.tail, vec![0xab]);
        assert_eq!(doc.global(5), 3);
        assert_eq!(doc.option(4), 5);
        assert_eq!(doc.option(5), 1);
        assert_eq!(doc.option(6), 2);
        assert_eq!(doc.option_byte(28), 1);
        assert_eq!(doc.option_byte(29), 0);
        assert_eq!(doc.option_byte(30), 1);
        assert_eq!(doc.use1(), 1);
        let unit = &doc.units[0];
        assert_eq!(unit.p, [100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111]);
        assert_eq!((unit.mode, unit.type_, unit.flat, unit.enabled, unit.ws_on, unit.ws_bip), (2, 3, 1, 0, 1, 1));
        assert_eq!(unit.ws.pts.len(), 1);
        assert_eq!((unit.ws.pts[0].dt, unit.ws.pts[0].y, unit.ws.pts[0].tension, unit.ws.pts[0].mode), (0.5, 0.25, 0.75, 7));
        assert_eq!((unit.ws.flags, unit.ws.on, unit.ws.decay, unit.ws.loop_, unit.ws.sus), (5, 1, 9, 8, 7));
        let art = &unit.art[0];
        assert_eq!(art.lead, 42);
        assert_eq!((art.base, art.env_depth, art.lfo_depth), (1.5, 0.25, 0.75));
        assert_eq!((art.pat[1].on, art.pat[1].flags), (1, 1)); // non-selected pattern kept
        assert_eq!((art.pat[2].on, art.pat[2].flags), (0, 1)); // selected, tempo while off
        assert_eq!(art.pat_knobs[2], [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
        assert_eq!(art.lfo.on, 0);
        assert_eq!(art.lfo_knobs, vec![111, 222, 333, 444, 555]); // kept while off
        assert_eq!(art.maps[0].pts[0].mode, 9);
        assert_eq!(unit.art[1].lfo_knobs, vec![10, 20, 30, 40]);
        // StateParams `get` over the same document.
        let get = |i: usize| love_philter_get(&blob, i).unwrap();
        assert_eq!([get(0), get(1), get(2), get(3), get(4), get(5), get(6)], [1, 0, 1, 1, 2, 1, 5]);
        assert_eq!([get(7), get(8), get(9), get(10), get(11), get(12)], [0, 3, 2, 1, 1, 1]);
        assert_eq!([get(55), get(56), get(57), get(58), get(59), get(60), get(61), get(62)], [0, 111, 222, 333, 444, 1, 0, 1]);
        assert_eq!(love_philter_get(&blob, 567), None);
    }

    #[test]
    fn love_philter_rejects_to_none() {
        // Version 12 without parse()'s trailing byte: readDoc rejects.
        assert!(love_philter_doc(&lp_blob(12, false)).is_none());
        // Version 11 needs no trailing byte.
        let doc = love_philter_doc(&lp_blob(11, false)).unwrap();
        assert_eq!(doc.version, 11);
        assert!(doc.tail.is_empty());
        // Bad version word, the 0x7fffffff sentinel, truncated zlib payload.
        let mut blob = lp_blob(12, true);
        blob[0] = 13;
        assert!(love_philter_doc(&blob).is_none());
        let blob = lp_blob(12, true);
        assert!(love_philter_doc(&blob[..blob.len() / 2]).is_none());
        let mut sentinel = lp_blob(12, true);
        sentinel[0..4].copy_from_slice(&0x7fff_ffffu32.to_le_bytes());
        assert!(love_philter_doc(&sentinel).is_none());
    }

    // ---- StateParams.cpp Table::text ----

    fn text(kind: EffectKind, index: usize, raw: i32) -> String {
        state_text(kind, index, raw).unwrap()
    }

    #[test]
    fn pan_text_matches_the_reference() {
        assert_eq!(pan_text(0.0), "Centered");
        assert_eq!(pan_text(0.004), "Centered");
        assert_eq!(pan_text(0.5), "50% right");
        assert_eq!(pan_text(-0.25), "25% left");
        assert_eq!(pan_text(1.0), "100% right");
    }

    #[test]
    fn maximus_text_matches_the_reference() {
        let kind = EffectKind::Maximus;
        assert_eq!(text(kind, 0, 0), "30 Hz");
        assert_eq!(text(kind, 0, 65536), "16000 Hz");
        assert_eq!(text(kind, 1, 0), "12 dB/oct");
        assert_eq!(text(kind, 1, 1), "24 dB/oct");
        assert_eq!(text(kind, 4, 0), "0.00 ms");
        assert_eq!(text(kind, 5, 10), "1.0%");
        assert_eq!(text(kind, 6, -1), "Off");
        assert_eq!(text(kind, 6, 0), "5.0 Hz");
        assert_eq!(text(kind, 7, 2), "Muted");
        assert_eq!(text(kind, 8, 0), "-inf dB");
        assert_eq!(text(kind, 13, 0), "Default");
        assert_eq!(text(kind, 14, 0), "Default");
        assert_eq!(text(kind, 15, -3), "-3");
        assert_eq!(text(kind, 19, 1), "RMS");
        assert_eq!(text(kind, 52, 0), "0.00 ms");
        assert_eq!(text(kind, 59, 0), "");
    }

    #[test]
    fn state_text_matches_the_reference() {
        // Multiband Delay: bank·48 + target·16 + band, then Target and Bank.
        let kind = EffectKind::MultibandDelay;
        assert_eq!(text(kind, MB_CELLS, 0), "Delay");
        assert_eq!(text(kind, MB_CELLS, 2), "Pan");
        assert_eq!(text(kind, MB_CELLS + 1, 0), "Bank 1");
        assert_eq!(text(kind, 0, 1 << 30), "100%");
        assert_eq!(text(kind, 32, 1 << 29), "Centered");

        // EQUO: volume, pan, send.
        let kind = EffectKind::Equo;
        assert_eq!(text(kind, 0, 0), "-inf dB");
        assert_eq!(text(kind, 0, 1000), "+0.0 dB");
        assert_eq!(text(kind, 1, 1000), "Centered");
        assert_eq!(text(kind, 2, 1000), "50%");

        // Convolver: predelay, self-conv, stretch, EQ, normalise.
        let kind = EffectKind::Convolver;
        assert_eq!(text(kind, 0, 0), "0.0 ms");
        assert_eq!(text(kind, 0, 1000), "500.0 ms");
        assert_eq!(text(kind, 1, 500), "50%");
        assert_eq!(text(kind, 2, 1000), "2.00x");
        assert_eq!(text(kind, 3, 1000), "100%");
        assert_eq!(text(kind, 4, 1), "On");
        assert_eq!(text(kind, 4, 0), "Off");

        // Vocodex.
        let kind = EffectKind::Vocodex;
        assert_eq!(text(kind, 0, 0), "-inf dB");
        assert_eq!(text(kind, 1, 1000), "100%");
        assert_eq!(text(kind, 3, 0), "Off");
        assert_eq!(text(kind, 3, 65536), "15000 Hz");
        assert_eq!(text(kind, 17, 100), "+100 ct");
        assert_eq!(text(kind, 19, 128), "100%");
        assert_eq!(text(kind, 20, 0), "Peak");
        assert_eq!(text(kind, 20, 1), "RMS");
        assert_eq!(text(kind, 22, 0), "1");
        assert_eq!(text(kind, 26, -1), "Synth");
        assert_eq!(text(kind, 35, 0), "Off");

        // Love Philter: globals, unit selectors, articulator fields.
        let kind = EffectKind::LovePhilter;
        assert_eq!(text(kind, 0, 1), "On");
        assert_eq!(text(kind, 4, 3), "8x");
        assert_eq!(text(kind, 6, -1), "None");
        assert_eq!(text(kind, 6, 0), "Unit 1");
        assert_eq!(text(kind, 8, 12), "Mango low pass");
        assert_eq!(text(kind, 9, 6), "Alt triple");
        assert_eq!(text(kind, 55, 1), "On");
        assert_eq!(text(kind, 56, 65536), "16.00 Hz");
        assert_eq!(text(kind, 57, 128), "100%");
    }
}
