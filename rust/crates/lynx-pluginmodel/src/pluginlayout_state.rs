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
                    for _ in 0..4 {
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
}
