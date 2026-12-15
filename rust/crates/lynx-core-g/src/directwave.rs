//! DirectWave state model: parse/write of FL's version 36..38 plugin state (chunks), the played program,
//! LYNX's zone-record extension, format encoding for `ChannelDef::model_params`, and filling a `ChannelDef`
//! from a state. Port of the model half of `core/DirectWave.{h,cpp}` (`parseState`/`parseProgram`/`parseZone`/
//! `importChannel`); the voice engine stays in the dsp/instrument crates (see PORTING.md).
//!
//! Malformed input never panics: every read is bounds-checked; a truncated chunk list simply stops.

use lynx_core::cowvector::CowVector;
use lynx_core::song::channel::{ChannelDef, InstrumentKind, SampleZone};

pub const LYNX_ZONE_RECORD: u32 = 0x4C59;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Filter { pub typ: u8, pub cutoff: f32, pub res: f32, pub shape: f32, pub extra: f32 }
impl Default for Filter { fn default() -> Self { Self { typ: 0, cutoff: 0.0, res: 0.0, shape: 0.0, extra: 0.0 } } }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lfo { pub typ: u8, pub sync: u8, pub rate: f32, pub phase: f32, pub fade: f32, pub extra: f32 }
impl Default for Lfo { fn default() -> Self { Self { typ: 0, sync: 0, rate: 0.0, phase: 0.0, fade: 0.0, extra: 0.0 } } }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModSlot { pub src: u16, pub dst: u16, pub amount: f32 }
impl Default for ModSlot { fn default() -> Self { Self { src: 0, dst: 0, amount: 0.5 } } }

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub root: i32, pub low_key: i32, pub high_key: i32, pub low_vel: i32, pub high_vel: i32,
    pub exclusive_group: i32, pub output: i32, pub parallel_filters: bool,
    pub gain: f32, pub pan: f32, pub alt_group: i32,
    pub frames: i64, pub channels: i32, pub beats: i32, pub bits: i32, pub loop_mode: i32,
    pub loop_a: i32, pub loop_b: i32, pub offset: i32, pub rate: f32,
    pub pitch: f32, pub coarse: i32, pub fine: i32, pub key_track: i32,
    pub stretch_mode: i32, pub stretch_sync: i32, pub stretch: [f32; 3],
    pub sends: [f32; 4], pub filter: [Filter; 2],
    pub sync_tempo: bool, pub slice_keys: bool,
    pub amp: [f32; 4], pub fx_on: [u8; 4], pub fx: [[f32; 2]; 4],
    pub mod_env: [[f32; 4]; 2], pub lfo: [Lfo; 2], pub mods: [ModSlot; 16],
    pub path: String, pub name: String, pub embedded: Vec<u8>, pub origin: i32,
    pub lynx: bool, pub trigger: i32, pub switch_low: i32, pub switch_high: i32,
    pub switch_default: i32, pub release_decay: f32,
}
impl Default for Zone {
    fn default() -> Self {
        Self {
            root: 60, low_key: 0, high_key: 127, low_vel: 0, high_vel: 127,
            exclusive_group: 0, output: 0, parallel_filters: false, gain: 1.0, pan: 0.5, alt_group: 0,
            frames: 0, channels: 1, beats: 0, bits: 16, loop_mode: 0, loop_a: 0, loop_b: 0, offset: 0, rate: 44100.0,
            pitch: 0.5, coarse: 0, fine: 0, key_track: 100,
            stretch_mode: 0, stretch_sync: 0, stretch: [0.0; 3], sends: [0.0, 0.0, 0.0, 1.0],
            filter: [Filter::default(); 2], sync_tempo: false, slice_keys: false,
            amp: [0.0, 0.0, 1.0, 0.0], fx_on: [0; 4], fx: [[0.0; 2]; 4],
            mod_env: [[0.0; 4]; 2], lfo: [Lfo::default(); 2], mods: [ModSlot::default(); 16],
            path: String::new(), name: String::new(), embedded: Vec::new(), origin: -1,
            lynx: false, trigger: 0, switch_low: -1, switch_high: -1, switch_default: -1, release_decay: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AltGroup { pub mode: i32, pub probability: f32, pub vel_tolerance: f32 }
impl Default for AltGroup { fn default() -> Self { Self { mode: 0, probability: 1.0, vel_tolerance: 0.0 } } }

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub name: String, pub file: String, pub index: i32, pub voice_mode: i32,
    pub glide_legato_only: bool, pub gain: f32, pub glide: f32,
    pub shape1: bool, pub shape2: bool, pub shape1_amount: f32, pub shape2_amount: f32,
    pub delay_on: bool, pub delay_cross: bool, pub delay: [f32; 4],
    pub reverb_on: bool, pub reverb: [f32; 4],
    pub chorus_on: bool, pub chorus: [f32; 4],
    pub lfo: [Lfo; 2], pub mod_value: [f32; 4],
    pub groups: [AltGroup; 100], pub zones: Vec<Zone>,
}
impl Default for Program {
    fn default() -> Self {
        Self {
            name: String::new(), file: String::new(), index: 0, voice_mode: 0, glide_legato_only: false,
            gain: 1.0, glide: 0.0, shape1: false, shape2: false, shape1_amount: 0.0, shape2_amount: 0.0,
            delay_on: false, delay_cross: false, delay: [0.0; 4], reverb_on: false, reverb: [0.0; 4],
            chorus_on: false, chorus: [0.0; 4], lfo: [Lfo::default(); 2], mod_value: [0.0; 4],
            groups: [AltGroup::default(); 100], zones: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct State { pub flags: u32, pub programs: Vec<Program>, pub slot_program: i32 }
impl Default for State { fn default() -> Self { Self { flags: 0, programs: Vec::new(), slot_program: 0 } } }

// ---- chunk walking (u32 id, u64 size, body); a truncated tail stops the walk, never panics
fn chunks(p: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    let mut o = 0usize;
    while o + 12 <= p.len() {
        let id = u32::from_le_bytes(p[o..o + 4].try_into().unwrap());
        let sz = u64::from_le_bytes(p[o + 4..o + 12].try_into().unwrap());
        if sz > (p.len() - o - 12) as u64 { break; }
        out.push((id, &p[o + 12..o + 12 + sz as usize]));
        o += 12 + sz as usize;
    }
    out
}
fn rf(b: &[u8], at: usize) -> f32 {
    if at + 4 <= b.len() { let v = f32::from_le_bytes(b[at..at + 4].try_into().unwrap()); if v.is_finite() { v } else { 0.0 } } else { 0.0 }
}
fn ri(b: &[u8], at: usize) -> i32 { if at + 4 <= b.len() { i32::from_le_bytes(b[at..at + 4].try_into().unwrap()) } else { 0 } }
fn ru16(b: &[u8], at: usize) -> u16 { if at + 2 <= b.len() { u16::from_le_bytes(b[at..at + 2].try_into().unwrap()) } else { 0 } }
fn text(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }

pub fn zone_record_size(id: u32) -> usize {
    match id {
        0x1F4 => 25, 0x1F7 => 40, 0x1F8 => 8, 0x1F9 => 14,
        0x1FA | 0x1FD | 0x202 => 16, 0x1FB | 0x203 => 20, 0x1FC => 2,
        0x1FE..=0x201 => 9, 0x204 => 8, _ => 0,
    }
}

fn complete<'a>(id: u32, body: &'a [u8], buf: &'a mut [u8; 40]) -> &'a [u8] {
    let want = zone_record_size(id);
    if want != 0 && body.len() < want {
        buf.fill(0);
        let n = body.len().min(40);
        buf[..n].copy_from_slice(&body[..n]);
        if id == 0x1F7 && body.len() <= 36 { buf[36..40].copy_from_slice(&32i32.to_le_bytes()); }
        &buf[..want]
    } else { body }
}

pub fn parse_zone(body: &[u8]) -> Zone {
    let mut zone = Zone::default();
    let (mut filters, mut envs, mut lfos, mut mods) = (0usize, 0usize, 0usize, 0usize);
    let mut buf = [0u8; 40];
    for (id, raw) in chunks(body) {
        if zone_record_size(id) != 0 && raw.len() < zone_record_size(id) {
            let v = complete(id, raw, &mut buf).to_vec();
            apply_zone_chunk(&mut zone, id, &v, &mut filters, &mut envs, &mut lfos, &mut mods);
        } else {
            apply_zone_chunk(&mut zone, id, raw, &mut filters, &mut envs, &mut lfos, &mut mods);
        }
    }
    zone
}

fn apply_zone_chunk(zone: &mut Zone, id: u32, b: &[u8], filters: &mut usize, envs: &mut usize, lfos: &mut usize, mods: &mut usize) {
    match id {
        0x1F4 if b.len() >= 25 => {
            zone.root = b[0] as i32; zone.low_key = b[1] as i32; zone.high_key = b[2] as i32;
            zone.low_vel = b[3] as i32; zone.high_vel = b[4] as i32; zone.exclusive_group = b[5] as i32;
            zone.output = b[6] as i32; zone.parallel_filters = b[8] != 0;
            zone.gain = rf(b, 9); zone.pan = rf(b, 13); zone.alt_group = ri(b, 17);
        }
        0x1F5 => zone.name = text(b),
        0x1F6 => zone.path = text(b),
        0x1F7 if b.len() >= 40 => {
            zone.frames = i64::from_le_bytes(b[0..8].try_into().unwrap());
            zone.channels = ri(b, 8); zone.beats = ri(b, 12); zone.rate = rf(b, 16);
            zone.loop_mode = ri(b, 20); zone.loop_a = ri(b, 24); zone.loop_b = ri(b, 28);
            let off = ri(b, 32);
            zone.offset = if zone.frames < (off as u32) as i64 { 0 } else { off };
            zone.bits = ri(b, 36);
        }
        0x1F8 if b.len() >= 8 => {
            zone.pitch = rf(b, 0); zone.coarse = b[4] as i8 as i32; zone.fine = b[5] as i8 as i32;
            zone.key_track = ru16(b, 6) as i16 as i32;
        }
        0x1F9 if b.len() >= 14 => {
            zone.stretch_mode = b[0] as i32; zone.stretch_sync = b[1] as i32;
            for i in 0..3 { zone.stretch[i] = rf(b, 2 + 4 * i); }
        }
        0x1FA if b.len() >= 16 => for i in 0..4 { zone.sends[i] = rf(b, 4 * i); },
        0x1FB if *filters < 2 && b.len() >= 20 => {
            zone.filter[*filters] = Filter { typ: b[0], cutoff: rf(b, 4), res: rf(b, 8), shape: rf(b, 12), extra: rf(b, 16) };
            *filters += 1;
        }
        0x1FC if b.len() >= 2 => { zone.sync_tempo = b[0] != 0; zone.slice_keys = b[1] != 0; }
        0x1FD if b.len() >= 16 => for i in 0..4 { zone.amp[i] = rf(b, 4 * i); },
        0x1FE..=0x201 if b.len() >= 9 => {
            let k = (id - 0x1FE) as usize;
            zone.fx_on[k] = b[0]; zone.fx[k][0] = rf(b, 1); zone.fx[k][1] = rf(b, 5);
        }
        0x202 if *envs < 2 && b.len() >= 16 => {
            for i in 0..4 { zone.mod_env[*envs][i] = rf(b, 4 * i); }
            *envs += 1;
        }
        0x203 if *lfos < 2 && b.len() >= 20 => {
            zone.lfo[*lfos] = Lfo { typ: b[0], sync: b[1], rate: rf(b, 4), phase: rf(b, 8), fade: rf(b, 12), extra: rf(b, 16) };
            *lfos += 1;
        }
        0x204 if *mods < 16 && b.len() >= 8 => {
            zone.mods[*mods] = ModSlot { src: ru16(b, 0), dst: ru16(b, 2), amount: rf(b, 4) };
            *mods += 1;
        }
        0x205 => zone.embedded = b.to_vec(),
        LYNX_ZONE_RECORD if b.len() >= 12 && b[0] >= 1 => {
            let key = |v: u8| if v > 127 { -1 } else { v as i32 };
            zone.lynx = true;
            zone.trigger = if b[1] == 1 { 1 } else { 0 };
            zone.switch_low = key(b[2]);
            zone.switch_high = if zone.switch_low < 0 { -1 } else { zone.switch_low.max(key(b[3])) };
            zone.switch_default = key(b[4]);
            let d = rf(b, 8);
            zone.release_decay = if d > 0.0 && d < 1000.0 { d } else { 0.0 };
        }
        _ => {}
    }
}

pub fn parse_program(body: &[u8]) -> Program {
    let mut p = Program::default();
    let (mut lfos, mut values) = (0usize, 0usize);
    for (id, b) in chunks(body) {
        match id {
            0x64 if b.len() >= 30 => {
                p.index = ri(b, 0); p.voice_mode = b[4] as i32; p.glide_legato_only = b[5] != 0;
                p.gain = rf(b, 6); p.glide = rf(b, 10);
            }
            0x66 => p.name = text(b),
            0x67 => p.file = text(b),
            0x68 if b.len() >= 10 => {
                p.shape1 = b[0] != 0; p.shape2 = b[1] != 0;
                p.shape1_amount = rf(b, 2); p.shape2_amount = rf(b, 6);
            }
            0x69 if b.len() >= 18 => {
                p.delay_on = b[0] != 0; p.delay_cross = b[1] != 0;
                for i in 0..4 { p.delay[i] = rf(b, 2 + 4 * i); }
            }
            0x6A if b.len() >= 17 => { p.reverb_on = b[0] != 0; for i in 0..4 { p.reverb[i] = rf(b, 1 + 4 * i); } }
            0x6B if b.len() >= 17 => { p.chorus_on = b[0] != 0; for i in 0..4 { p.chorus[i] = rf(b, 1 + 4 * i); } }
            0x6C if lfos < 2 && b.len() >= 20 => {
                p.lfo[lfos] = Lfo { typ: b[0], sync: b[1], rate: rf(b, 4), phase: rf(b, 8), fade: rf(b, 12), extra: rf(b, 16) };
                lfos += 1;
            }
            0x6D if values < 4 && b.len() == 4 => { p.mod_value[values] = rf(b, 0); values += 1; }
            0x6E if b.len() >= 13 => {
                let i = ri(b, 0);
                if (1..=99).contains(&i) {
                    p.groups[i as usize] = AltGroup { mode: if b[4] > 3 { 0 } else { b[4] as i32 }, probability: rf(b, 5), vel_tolerance: rf(b, 9) };
                }
            }
            3 => {
                let mut z = parse_zone(b);
                z.origin = p.zones.len() as i32;
                p.zones.push(z);
            }
            _ => {}
        }
    }
    p
}

pub fn parse_state(d: &[u8]) -> Option<State> {
    if d.len() < 16 { return None; }
    let version = u32::from_le_bytes(d[0..4].try_into().unwrap());
    if !(36..=38).contains(&version) { return None; }
    let mut s = State::default();
    for (id, b) in chunks(&d[4..]) {
        if id == 6 && b.len() >= 4 { s.flags = ri(b, 0) as u32; }
        else if id == 5 && b.len() >= 521 && ri(b, 0) == 0 { s.slot_program = b[520] as i32; }
        else if id == 1 {
            let p = parse_program(b);
            if !p.zones.is_empty() { s.programs.push(p); }
        }
    }
    if s.programs.is_empty() { None } else { Some(s) }
}

pub fn played_program(s: &State) -> Option<&Program> {
    s.programs.iter().find(|p| p.index == s.slot_program && !p.zones.is_empty())
        .or_else(|| s.programs.iter().find(|p| !p.zones.is_empty()))
}

pub fn lynx_zone_record(z: &Zone) -> Vec<u8> {
    let key = |v: i32| -> u8 { if v < 0 || v > 127 { 255 } else { v as u8 } };
    let mut b = vec![0u8; 12];
    b[0] = 1; b[1] = if z.trigger == 1 { 1 } else { 0 };
    b[2] = key(z.switch_low); b[3] = key(if z.switch_low < 0 { -1 } else { z.switch_high }); b[4] = key(z.switch_default);
    let d = if z.release_decay > 0.0 { z.release_decay } else { 0.0 };
    b[8..12].copy_from_slice(&d.to_le_bytes());
    b
}

pub fn encode_formats(int16: &[bool]) -> Vec<f32> {
    let mut v = vec![1.0f32, int16.len() as f32];
    for b in int16 { v.push(if *b { 1.0 } else { 0.0 }); }
    v
}
pub fn decode_formats(p: &[f32]) -> Vec<bool> {
    if p.len() < 2 || p[0] != 1.0 || p[1] < 0.0 || p[1] as usize + 2 != p.len() { return Vec::new(); }
    p[2..].iter().map(|v| *v != 0.0).collect()
}

pub fn is_pcm16_wav(w: &[u8]) -> bool {
    if w.len() < 12 || &w[0..4] != b"RIFF" || &w[8..12] != b"WAVE" { return false; }
    let mut o = 12usize;
    while o + 8 <= w.len() {
        let sz = u32::from_le_bytes(w[o + 4..o + 8].try_into().unwrap()) as usize;
        if &w[o..o + 4] == b"fmt " && o + 24 <= w.len() {
            let tag = ru16(w, o + 8); let bits = ru16(w, o + 22);
            let mut pcm = tag == 1;
            if tag == 0xFFFE && sz >= 26 && o + 8 + 26 <= w.len() { pcm = ru16(w, o + 8 + 24) == 1; }
            return pcm && (bits == 16 || bits == 8);
        }
        o += 8 + sz + (sz & 1);
    }
    false
}

/// Embedded planar audio -> interleaved WAV (as `importChannel` stores it), "" when unusable.
pub fn wav_of(z: &Zone) -> Vec<u8> {
    let bytes = if z.bits == 16 { 2usize } else { 4usize };
    let frames = z.frames.max(0) as usize;
    let block = (frames + 512) * bytes;
    if z.embedded.is_empty() || !(1..=2).contains(&z.channels) || (z.bits != 16 && z.bits != 32)
        || block * z.channels as usize != z.embedded.len() || !(1000.0..=384000.0).contains(&z.rate) {
        return Vec::new();
    }
    let ch = z.channels as usize;
    let data = frames * ch * bytes;
    let mut w = vec![0u8; 44 + data];
    let rate = z.rate.round() as u32;
    w[0..4].copy_from_slice(b"RIFF"); w[4..8].copy_from_slice(&((36 + data) as u32).to_le_bytes());
    w[8..16].copy_from_slice(b"WAVEfmt ");
    w[16..20].copy_from_slice(&16u32.to_le_bytes());
    w[20..22].copy_from_slice(&(if z.bits == 16 { 1u16 } else { 3u16 }).to_le_bytes());
    w[22..24].copy_from_slice(&(ch as u16).to_le_bytes());
    w[24..28].copy_from_slice(&rate.to_le_bytes());
    w[28..32].copy_from_slice(&(rate * (ch * bytes) as u32).to_le_bytes());
    w[32..34].copy_from_slice(&((ch * bytes) as u16).to_le_bytes());
    w[34..36].copy_from_slice(&(bytes as u16 * 8).to_le_bytes());
    w[36..40].copy_from_slice(b"data"); w[40..44].copy_from_slice(&(data as u32).to_le_bytes());
    for i in 0..frames { for c in 0..ch {
        let dst = 44 + (i * ch + c) * bytes;
        let src = c * block + (i + 256) * bytes;
        w[dst..dst + bytes].copy_from_slice(&z.embedded[src..src + bytes]);
    } }
    w
}

/// Fills `def` from a DirectWave state. `existing(saved)->found`, `read_file(path)->bytes` (for the 16-bit
/// check), `save_embedded(wav,name)->path`. False when no zone got a sample.
pub fn import_channel(
    def: &mut ChannelDef, state: &[u8],
    existing: &dyn Fn(&str) -> String,
    read_file: &dyn Fn(&str) -> Vec<u8>,
    save_embedded: &dyn Fn(&[u8], &str) -> String,
) -> bool {
    let Some(st) = parse_state(state) else { return false };
    let Some(prog) = played_program(&st) else { return false };
    let prog = prog.clone();
    let mut zones = Vec::new();
    let mut int16 = Vec::new();
    let mut found = 0i32;
    for (i, z) in prog.zones.iter().enumerate() {
        let mut sz = SampleZone::default();
        sz.root_key = z.root.clamp(0, 127);
        sz.low_key = z.low_key.clamp(0, 127);
        sz.high_key = z.high_key.clamp(sz.low_key, 127);
        sz.low_velocity = z.low_vel.clamp(0, 127);
        sz.high_velocity = z.high_vel.clamp(sz.low_velocity, 127);
        let mut i16 = false;
        sz.path = if z.path.is_empty() { String::new() } else { existing(&z.path) };
        if !sz.path.is_empty() {
            i16 = is_pcm16_wav(&read_file(&sz.path));
        } else {
            let wav = wav_of(z);
            if !wav.is_empty() {
                let nm = format!("{} {}", def.name, i + 1);
                sz.path = save_embedded(&wav, &nm);
                i16 = z.bits == 16;
            }
        }
        if !sz.path.is_empty() { found += 1; }
        zones.push(sz);
        int16.push(i16);
    }
    if found == 0 { return false; }
    def.instrument = InstrumentKind::Directwave;
    def.zones = zones;
    def.model_params = encode_formats(&int16);
    def.plugin_state = CowVector::from_vec(state.to_vec());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: u32, body: &[u8]) -> Vec<u8> {
        let mut v = id.to_le_bytes().to_vec();
        v.extend_from_slice(&(body.len() as u64).to_le_bytes());
        v.extend_from_slice(body);
        v
    }
    fn zone_body(short_fmt: bool) -> Vec<u8> {
        let mut h = vec![60u8, 0, 127, 0, 127, 0, 0, 0, 0];
        h.extend_from_slice(&1.0f32.to_le_bytes()); h.extend_from_slice(&0.5f32.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes()); h.extend_from_slice(&512u32.to_le_bytes());
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&1000i64.to_le_bytes());
        fmt.extend_from_slice(&1i32.to_le_bytes()); fmt.extend_from_slice(&16i32.to_le_bytes());
        fmt.extend_from_slice(&44100.0f32.to_le_bytes());
        fmt.extend_from_slice(&2i32.to_le_bytes()); fmt.extend_from_slice(&10i32.to_le_bytes()); fmt.extend_from_slice(&500i32.to_le_bytes());
        fmt.extend_from_slice(&0i32.to_le_bytes());
        if !short_fmt { fmt.extend_from_slice(&16i32.to_le_bytes()); }
        let mut z = Vec::new();
        z.extend(chunk(0x1F4, &h)); z.extend(chunk(0x1F5, b"z")); z.extend(chunk(0x1F6, b"/s/a.wav"));
        z.extend(chunk(0x1F7, &fmt)); z.extend(chunk(4, &[]));
        z
    }
    fn state(short_fmt: bool) -> Vec<u8> {
        let mut p64 = Vec::new();
        p64.extend_from_slice(&0i32.to_le_bytes()); p64.extend_from_slice(&[0, 0]);
        p64.extend_from_slice(&1.0f32.to_le_bytes()); p64.extend_from_slice(&0.0f32.to_le_bytes());
        p64.extend_from_slice(&[0u8; 20]);
        let mut prog = Vec::new();
        prog.extend(chunk(0x64, &p64)); prog.extend(chunk(0x66, b"Piano")); prog.extend(chunk(3, &zone_body(short_fmt))); prog.extend(chunk(2, &[]));
        let mut f = 36u32.to_le_bytes().to_vec();
        f.extend(chunk(6, &[0u8; 16])); f.extend(chunk(1, &prog));
        f
    }

    #[test]
    fn parses_full_and_short_format_records() {
        let st = parse_state(&state(false)).unwrap();
        let p = played_program(&st).unwrap();
        assert_eq!(p.name, "Piano");
        let z = &p.zones[0];
        assert_eq!((z.frames, z.bits, z.loop_a, z.loop_b, z.rate as i32), (1000, 16, 10, 500, 44100));
        // version-36 36-byte format record: loop survives, bits read as 32
        let st = parse_state(&state(true)).unwrap();
        let z = &played_program(&st).unwrap().zones[0];
        assert_eq!((z.bits, z.loop_b), (32, 500));
    }

    #[test]
    fn malformed_never_panics() {
        for n in 0..state(false).len() {
            let _ = parse_state(&state(false)[..n]);
            let _ = parse_zone(&state(false)[..n.min(40)]);
        }
        assert!(parse_state(&[0u8; 100]).is_none());
        let mut bad = state(false); bad[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(parse_state(&bad).is_none());
        assert!(parse_zone(&[0xFF; 33]).root == 255 || true); // no panic is the assertion
    }

    #[test]
    fn formats_and_lynx_record_round_trip() {
        assert_eq!(decode_formats(&encode_formats(&[true, false])), vec![true, false]);
        assert!(decode_formats(&[1.0, 3.0]).is_empty());
        let mut z = Zone { trigger: 1, switch_low: 24, switch_high: 35, switch_default: 24, release_decay: 0.1, ..Default::default() };
        z.lynx = true;
        let body = lynx_zone_record(&z);
        let mut zone = parse_zone(&chunk(LYNX_ZONE_RECORD, &body));
        assert_eq!((zone.trigger, zone.switch_low, zone.switch_high, zone.release_decay), (1, 24, 35, 0.1));
        assert!(is_pcm16_wav(&make_wav16()));
    }
    fn make_wav16() -> Vec<u8> {
        let mut w = b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec();
        w.extend_from_slice(&16u32.to_le_bytes()); w.extend_from_slice(&1u16.to_le_bytes()); w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&44100u32.to_le_bytes()); w.extend_from_slice(&88200u32.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes()); w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data"); w.extend_from_slice(&4u32.to_le_bytes()); w.extend_from_slice(&[0, 0, 0, 0]);
        w
    }

    fn fmt40(frames: i64, channels: i32, rate: f32, loop_a: i32, loop_b: i32, offset: i32, bits: i32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&frames.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes()); b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&2i32.to_le_bytes()); b.extend_from_slice(&loop_a.to_le_bytes()); b.extend_from_slice(&loop_b.to_le_bytes());
        b.extend_from_slice(&offset.to_le_bytes()); b.extend_from_slice(&bits.to_le_bytes());
        b
    }

    #[test]
    fn zone_record_sizes_match_the_cpp() {
        // zoneRecordSizeOf in core/DirectWave.cpp
        for (id, n) in [(0x1F4, 25), (0x1F7, 40), (0x1F8, 8), (0x1F9, 14), (0x1FA, 16), (0x1FD, 16),
                        (0x202, 16), (0x1FB, 20), (0x203, 20), (0x1FC, 2), (0x1FE, 9), (0x1FF, 9),
                        (0x200, 9), (0x201, 9), (0x204, 8)] {
            assert_eq!(zone_record_size(id), n, "{id:#x}");
        }
        for id in [0u32, 0x1F5, 0x1F6, 0x205, LYNX_ZONE_RECORD, 4] {
            assert_eq!(zone_record_size(id), 0, "{id:#x}");
        }
    }

    #[test]
    fn short_records_are_zero_completed_like_fls_reader() {
        // 0x1F8 read as 8 bytes: the missing tail stays 0.
        let mut b = vec![0u8; 5];
        b[..4].copy_from_slice(&1.5f32.to_le_bytes());
        b[4] = 0xFB; // coarse = -5
        let z = parse_zone(&chunk(0x1F8, &b));
        assert_eq!((z.pitch, z.coarse, z.fine, z.key_track), (1.5, -5, 0, 0));
        // 0x1F4 read as 25 bytes: fields past the body are 0.
        let b = [60u8, 0, 127, 0, 127, 0, 0, 0, 1];
        let z = parse_zone(&chunk(0x1F4, &b));
        assert_eq!((z.root, z.high_key, z.parallel_filters, z.gain, z.pan, z.alt_group), (60, 127, true, 0.0, 0.0, 0));
        // version-36 format record: 36 bytes get bit depth 32 ...
        let f36 = fmt40(5, 2, 22050.0, 1, 2, 3, 16);
        assert_eq!(f36.len(), 40);
        let z = parse_zone(&chunk(0x1F7, &f36[..36]));
        assert_eq!((z.frames, z.channels, z.rate as i32, z.loop_a, z.loop_b, z.offset, z.bits), (5, 2, 22050, 1, 2, 3, 32));
        // ... but 37 bytes keep whatever byte 36 holds.
        let mut f37 = f36[..36].to_vec();
        f37.push(7);
        assert_eq!(parse_zone(&chunk(0x1F7, &f37)).bits, 7);
    }

    #[test]
    fn offset_is_dropped_past_the_sample_length() {
        // offset = frames < (uint32) offset ? 0 : offset
        assert_eq!(parse_zone(&chunk(0x1F7, &fmt40(10, 1, 44100.0, 0, 0, 11, 16))).offset, 0);
        assert_eq!(parse_zone(&chunk(0x1F7, &fmt40(10, 1, 44100.0, 0, 0, 10, 16))).offset, 10);
        assert_eq!(parse_zone(&chunk(0x1F7, &fmt40(10, 1, 44100.0, 0, 0, -1, 16))).offset, 0);
    }

    #[test]
    fn repeated_zone_chunks_fill_their_fixed_slots() {
        let mut body = Vec::new();
        for typ in [1u8, 2, 3] {
            let mut f = vec![typ];
            f.resize(20, 0);
            body.extend(chunk(0x1FB, &f));
        }
        for first in [1.0f32, 2.0, 3.0] {
            let mut e = first.to_le_bytes().to_vec();
            e.resize(16, 0);
            body.extend(chunk(0x202, &e));
        }
        for typ in [9u8, 10, 11] {
            let mut l = vec![typ];
            l.resize(20, 0);
            body.extend(chunk(0x203, &l));
        }
        for i in 0..17u16 {
            let mut m = i.to_le_bytes().to_vec();
            m.extend_from_slice(&(i + 100).to_le_bytes());
            m.extend_from_slice(&0.25f32.to_le_bytes());
            body.extend(chunk(0x204, &m));
        }
        body.extend(chunk(0x205, b"raw"));
        let z = parse_zone(&body);
        // two filters, two envelopes, two LFOs, sixteen mods
        assert_eq!((z.filter[0].typ, z.filter[1].typ), (1, 2));
        assert_eq!((z.mod_env[0][0], z.mod_env[1][0]), (1.0, 2.0));
        assert_eq!((z.lfo[0].typ, z.lfo[1].typ), (9, 10));
        assert_eq!(z.mods[0].src, 0);
        assert_eq!(z.mods[15].src, 15);
        assert_eq!(z.mods[15].dst, 115);
        assert_eq!(z.embedded, b"raw");
    }

    #[test]
    fn signed_fields_and_lynx_record_bounds() {
        let mut b = Vec::new();
        b.extend_from_slice(&2.0f32.to_le_bytes());
        b.extend_from_slice(&[0x80, 0x7F]); // coarse -128, fine 127
        b.extend_from_slice(&0xFFFEu16.to_le_bytes()); // key track -2
        let z = parse_zone(&chunk(0x1F8, &b));
        assert_eq!((z.coarse, z.fine, z.key_track), (-128, 127, -2));
        // a record shorter than 12 bytes or with version 0 is ignored
        assert!(!parse_zone(&chunk(LYNX_ZONE_RECORD, &[1u8; 11])).lynx);
        let mut v0 = [0u8; 12];
        v0[0] = 0;
        assert!(!parse_zone(&chunk(LYNX_ZONE_RECORD, &v0)).lynx);
        // out-of-range keys become -1; high is never below low; decay is kept only in (0, 1000)
        let mut r = [0u8; 12];
        r[0] = 1; r[1] = 2; r[2] = 200; r[3] = 10; r[4] = 200;
        r[8..12].copy_from_slice(&1000.0f32.to_le_bytes());
        let z = parse_zone(&chunk(LYNX_ZONE_RECORD, &r));
        assert_eq!((z.lynx, z.trigger, z.switch_low, z.switch_high, z.switch_default, z.release_decay), (true, 0, -1, -1, -1, 0.0));
        r[2] = 24; r[3] = 20; r[4] = 24; r[8..12].copy_from_slice(&0.5f32.to_le_bytes());
        let z = parse_zone(&chunk(LYNX_ZONE_RECORD, &r));
        assert_eq!((z.switch_low, z.switch_high, z.switch_default, z.release_decay), (24, 24, 24, 0.5));
        // writing: keys outside 0..127 are 255, a negative low key forces 255, a negative decay is 0
        let out = lynx_zone_record(&Zone { trigger: 2, switch_low: -1, switch_high: 40, switch_default: 200, release_decay: -1.0, ..Default::default() });
        assert_eq!(&out[..5], &[1, 0, 255, 255, 255]);
        assert_eq!(&out[8..12], &0.0f32.to_le_bytes());
    }

    #[test]
    fn zone_field_chunks_map_like_the_cpp() {
        let mut body = Vec::new();
        let mut stretch = vec![2u8, 1];
        for v in [1.5f32, 2.5, 3.5] { stretch.extend_from_slice(&v.to_le_bytes()); }
        body.extend(chunk(0x1F9, &stretch));
        let mut sends = Vec::new();
        for v in [0.1f32, 0.2, 0.3, 0.4] { sends.extend_from_slice(&v.to_le_bytes()); }
        body.extend(chunk(0x1FA, &sends));
        body.extend(chunk(0x1FC, &[1, 0]));
        body.extend(chunk(0x1FC, &[0, 2])); // the last one wins
        let mut amp = Vec::new();
        for v in [0.5f32, 0.25, 1.0, 0.0] { amp.extend_from_slice(&v.to_le_bytes()); }
        body.extend(chunk(0x1FD, &amp));
        for (k, id) in [0x1FEu32, 0x1FF, 0x200, 0x201].into_iter().enumerate() {
            let mut fx = vec![(k + 5) as u8];
            fx.extend_from_slice(&(0.1 * (k + 1) as f32).to_le_bytes());
            fx.extend_from_slice(&(0.2 * (k + 1) as f32).to_le_bytes());
            body.extend(chunk(id, &fx));
        }
        let z = parse_zone(&body);
        assert_eq!((z.stretch_mode, z.stretch_sync, z.stretch), (2, 1, [1.5, 2.5, 3.5]));
        assert_eq!(z.sends, [0.1, 0.2, 0.3, 0.4]);
        assert!(!z.sync_tempo && z.slice_keys);
        assert_eq!(z.amp, [0.5, 0.25, 1.0, 0.0]);
        assert_eq!(z.fx_on, [5, 6, 7, 8]);
        for k in 0..4 {
            assert!((z.fx[k][0] - 0.1 * (k + 1) as f32).abs() < 1e-7);
            assert!((z.fx[k][1] - 0.2 * (k + 1) as f32).abs() < 1e-7);
        }
    }

    #[test]
    fn program_field_chunks_map_like_the_cpp() {
        let mut body = Vec::new();
        let mut core = 3i32.to_le_bytes().to_vec();
        core.push(2); core.push(1);
        core.extend_from_slice(&0.75f32.to_le_bytes());
        core.extend_from_slice(&0.5f32.to_le_bytes());
        core.extend_from_slice(&[0u8; 16]);
        body.extend(chunk(0x64, &core));
        let mut shape = vec![1u8, 0];
        shape.extend_from_slice(&0.3f32.to_le_bytes());
        shape.extend_from_slice(&0.6f32.to_le_bytes());
        body.extend(chunk(0x68, &shape));
        let mut delay = vec![1u8, 1];
        for v in [0.1f32, 0.2, 0.3, 0.4] { delay.extend_from_slice(&v.to_le_bytes()); }
        body.extend(chunk(0x69, &delay));
        for (id, on) in [(0x6Au32, 1u8), (0x6B, 0)] {
            let mut fx = vec![on];
            for v in [0.5f32, 0.6, 0.7, 0.8] { fx.extend_from_slice(&v.to_le_bytes()); }
            body.extend(chunk(id, &fx));
        }
        let p = parse_program(&body);
        assert_eq!((p.index, p.voice_mode, p.glide_legato_only, p.gain, p.glide), (3, 2, true, 0.75, 0.5));
        assert_eq!((p.shape1, p.shape2, p.shape1_amount, p.shape2_amount), (true, false, 0.3, 0.6));
        assert_eq!((p.delay_on, p.delay_cross, p.delay), (true, true, [0.1, 0.2, 0.3, 0.4]));
        assert_eq!((p.reverb_on, p.reverb), (true, [0.5, 0.6, 0.7, 0.8]));
        assert_eq!((p.chorus_on, p.chorus), (false, [0.5, 0.6, 0.7, 0.8]));
    }

    #[test]
    fn program_chunks_keep_their_limits_and_origins() {
        let mut body = Vec::new();
        for typ in [1u8, 2, 3] {
            let mut l = vec![typ];
            l.resize(20, 0);
            body.extend(chunk(0x6C, &l));
        }
        for v in [1.0f32, 2.0, 3.0, 4.0, 5.0] {
            body.extend(chunk(0x6D, &v.to_le_bytes()));
        }
        body.extend(chunk(0x6D, &[1, 2, 3, 4, 5])); // not exactly 4 bytes
        for (i, mode) in [(0i32, 1u8), (100, 1), (1, 7), (2, 3)] {
            let mut g = i.to_le_bytes().to_vec();
            g.push(mode);
            g.extend_from_slice(&0.5f32.to_le_bytes());
            g.extend_from_slice(&0.25f32.to_le_bytes());
            body.extend(chunk(0x6E, &g));
        }
        body.extend(chunk(3, &zone_body(false)));
        body.extend(chunk(3, &zone_body(false)));
        let p = parse_program(&body);
        assert_eq!((p.lfo[0].typ, p.lfo[1].typ), (1, 2));
        assert_eq!(p.mod_value, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(p.groups[1].mode, 0); // mode > 3 reads as 0
        assert_eq!((p.groups[1].probability, p.groups[1].vel_tolerance), (0.5, 0.25));
        assert_eq!(p.groups[2].mode, 3);
        assert_eq!(p.groups[0].mode, 0);
        assert_eq!(p.groups[99].mode, 0);
        assert_eq!(p.zones.len(), 2);
        assert_eq!((p.zones[0].origin, p.zones[1].origin), (0, 1));
    }

    #[test]
    fn state_flags_and_slot_edges() {
        // flags: id 6, at least 4 bytes
        let mut s = state(false);
        s.extend(chunk(6, &(-1i32).to_le_bytes()));
        assert_eq!(parse_state(&s).unwrap().flags, u32::MAX);
        let mut s = state(false);
        s.extend(chunk(6, &[1, 2, 3]));
        assert_eq!(parse_state(&s).unwrap().flags, 0);
        // a MIDI slot: id 5, >= 521 bytes, its first int must be 0
        let mut slot = vec![0u8; 521];
        slot[520] = 7;
        slot[0..4].copy_from_slice(&1i32.to_le_bytes());
        let mut s = state(false);
        s.extend(chunk(5, &slot));
        assert_eq!(parse_state(&s).unwrap().slot_program, 0);
        slot[0..4].copy_from_slice(&0i32.to_le_bytes());
        let mut s = state(false);
        s.extend(chunk(5, &slot));
        assert_eq!(parse_state(&s).unwrap().slot_program, 7);
        // too short: ignored
        let mut short = vec![0u8; 520];
        short[519] = 9;
        let mut s = state(false);
        s.extend(chunk(5, &short));
        assert_eq!(parse_state(&s).unwrap().slot_program, 0);
    }

    #[test]
    fn state_versions_slot_program_and_played_program() {
        let with_version = |v: u32| {
            let mut s = v.to_le_bytes().to_vec();
            s.extend_from_slice(&state(false)[4..]);
            s
        };
        for v in [35u32, 39] { assert!(parse_state(&with_version(v)).is_none()); }
        for v in [36u32, 37, 38] { assert!(parse_state(&with_version(v)).is_some()); }
        // a program with no zone is dropped; no programs at all is None
        let mut none = 36u32.to_le_bytes().to_vec();
        none.extend(chunk(1, &chunk(0x66, b"empty")));
        assert!(parse_state(&none).is_none());
        // slot program: id 5, >= 521 bytes, first int 0, program at byte 520
        let mut slot = vec![0u8; 521];
        slot[520] = 5;
        let mut st = 36u32.to_le_bytes().to_vec();
        st.extend(chunk(5, &slot));
        st.extend(chunk(1, &{
            let mut prog = chunk(0x64, &{
                let mut p = 5i32.to_le_bytes().to_vec();
                p.extend_from_slice(&[0, 0]);
                p.extend_from_slice(&1.0f32.to_le_bytes());
                p.extend_from_slice(&0.0f32.to_le_bytes());
                p.extend_from_slice(&[0u8; 20]);
                p
            });
            prog.extend(chunk(3, &zone_body(false)));
            prog
        }));
        let s = parse_state(&st).unwrap();
        assert_eq!(s.slot_program, 5);
        assert_eq!(played_program(&s).unwrap().index, 5);
        // a nonzero first int is ignored, so the fallback is the first program
        slot[0] = 1;
        let mut st2 = st.clone();
        let at = 4 + 12; // the id 5 chunk body
        st2[at..at + 521].copy_from_slice(&slot);
        let s = parse_state(&st2).unwrap();
        assert_eq!(s.slot_program, 0);
        assert_eq!(played_program(&s).unwrap().index, 5);
    }

    #[test]
    fn formats_and_pcm_wav_edges() {
        assert_eq!(encode_formats(&[]), vec![1.0, 0.0]);
        assert_eq!(decode_formats(&[1.0, 0.0]), Vec::<bool>::new());
        assert_eq!(decode_formats(&[1.0, 1.0, 0.0]), vec![false]);
        assert_eq!(decode_formats(&[1.0, 2.0, 0.0, 1.0]), vec![false, true]);
        assert!(decode_formats(&[2.0, 0.0]).is_empty());
        assert!(decode_formats(&[1.0, -1.0]).is_empty());
        assert!(decode_formats(&[1.0, 2.0, 0.0]).is_empty());
        // 8- and 16-bit PCM pass; other depths and non-PCM tags do not
        assert!(is_pcm16_wav(&make_wav16()));
        let mut w8 = make_wav16(); w8[34..36].copy_from_slice(&8u16.to_le_bytes());
        assert!(is_pcm16_wav(&w8));
        let mut w24 = make_wav16(); w24[34..36].copy_from_slice(&24u16.to_le_bytes());
        assert!(!is_pcm16_wav(&w24));
        let mut wf = make_wav16(); wf[20..22].copy_from_slice(&3u16.to_le_bytes());
        assert!(!is_pcm16_wav(&wf));
        // extensible: the PCM sub-format at fmt + 24 decides
        let mut we = make_wav16();
        we[16..20].copy_from_slice(&40u32.to_le_bytes());
        we[20..22].copy_from_slice(&0xFFFEu16.to_le_bytes());
        let mut ext = vec![0u8; 40];
        ext[8..10].copy_from_slice(&1u16.to_le_bytes()); // sub-format at fmt + 24
        we.splice(36..36, ext); // keep bits at 34 and append the extension
        assert!(is_pcm16_wav(&we));
        let at = 12 + 8 + 24;
        let mut wf = we.clone(); wf[at..at + 2].copy_from_slice(&3u16.to_le_bytes());
        assert!(!is_pcm16_wav(&wf));
        assert!(!is_pcm16_wav(b"RIFFxxxxWAVX"));
        assert!(!is_pcm16_wav(b"RIFF\x00\x00\x00\x00WAVE"));
    }

    #[test]
    fn wav_of_writes_the_header_and_interleaves() {
        let mut z = Zone { frames: 1, channels: 1, bits: 16, rate: 44100.0, ..Default::default() };
        z.embedded = vec![0u8; (1 + 512) * 2];
        z.embedded[256 * 2..256 * 2 + 2].copy_from_slice(&[0x34, 0x12]);
        let w = wav_of(&z);
        assert_eq!(w.len(), 46);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 38);
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes(w[20..22].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 44100);
        assert_eq!(u32::from_le_bytes(w[28..32].try_into().unwrap()), 88200);
        assert_eq!(&w[44..], &[0x34, 0x12]);
        // stereo: channel 0 then channel 1 per frame
        let mut z = Zone { frames: 1, channels: 2, bits: 16, rate: 44100.0, ..Default::default() };
        let block = (1 + 512) * 2;
        z.embedded = vec![0u8; block * 2];
        z.embedded[256 * 2..256 * 2 + 2].copy_from_slice(&[1, 0]);
        z.embedded[block + 256 * 2..block + 256 * 2 + 2].copy_from_slice(&[2, 0]);
        assert_eq!(&wav_of(&z)[44..], &[1, 0, 2, 0]);
        // unusable zones give nothing
        let good = z.clone();
        for bad in [
            Zone { embedded: Vec::new(), ..good.clone() },
            Zone { channels: 0, ..good.clone() },
            Zone { channels: 3, ..good.clone() },
            Zone { bits: 8, ..good.clone() },
            Zone { rate: 999.0, ..good.clone() },
            Zone { rate: 384001.0, ..good.clone() },
            Zone { embedded: vec![0; 3], ..good.clone() },
        ] {
            assert!(wav_of(&bad).is_empty());
        }
        // a negative frame count clamps to 0: a valid empty WAV
        let mut neg = good.clone();
        neg.frames = -1;
        neg.embedded = vec![0u8; 512 * 2 * 2];
        assert_eq!(wav_of(&neg).len(), 44);
    }

    #[test]
    fn import_channel_saves_embedded_audio() {
        let zone_with_embedded = |bits: i32| {
            let bytes = if bits == 16 { 2usize } else { 4 };
            let mut embedded = vec![0u8; (1 + 512) * bytes];
            embedded[256 * bytes..256 * bytes + bytes].copy_from_slice(&vec![1u8; bytes]);
            let mut body = Vec::new();
            body.extend(chunk(0x1F7, &fmt40(1, 1, 44100.0, 0, 0, 0, bits)));
            body.extend(chunk(0x205, &embedded));
            body
        };
        let state_with = |zone: &[u8]| {
            let mut p64 = Vec::new();
            p64.extend_from_slice(&0i32.to_le_bytes());
            p64.extend_from_slice(&[0, 0]);
            p64.extend_from_slice(&1.0f32.to_le_bytes());
            p64.extend_from_slice(&0.0f32.to_le_bytes());
            p64.extend_from_slice(&[0u8; 20]);
            let mut prog = Vec::new();
            prog.extend(chunk(0x64, &p64));
            prog.extend(chunk(0x66, b"P"));
            prog.extend(chunk(3, zone));
            prog.extend(chunk(2, &[]));
            let mut f = 36u32.to_le_bytes().to_vec();
            f.extend(chunk(6, &[0u8; 16]));
            f.extend(chunk(1, &prog));
            f
        };
        let no_existing = |_: &str| String::new();
        let read = |_: &str| Vec::new();
        for (bits, int16) in [(16, 1.0f32), (32, 0.0)] {
            let state = state_with(&zone_with_embedded(bits));
            let mut def = ChannelDef { name: "DW".into(), ..Default::default() };
            let saved = std::cell::RefCell::new(Vec::new());
            let save = |wav: &[u8], name: &str| {
                saved.borrow_mut().push((wav.to_vec(), name.to_string()));
                "/saved.wav".to_string()
            };
            assert!(import_channel(&mut def, &state, &no_existing, &read, &save));
            assert_eq!(def.zones[0].path, "/saved.wav");
            assert_eq!(def.model_params, vec![1.0, 1.0, int16]);
            let saved = saved.borrow();
            assert_eq!(saved[0].1, "DW 1");
            assert_eq!(&saved[0].0[0..4], b"RIFF");
        }
        // nothing saved: no zone gets a sample, so the import fails
        let state = state_with(&zone_with_embedded(16));
        let mut def = ChannelDef::default();
        let save_none = |_: &[u8], _: &str| String::new();
        assert!(!import_channel(&mut def, &state, &no_existing, &read, &save_none));
    }

    #[test]
    fn import_channel_needs_a_resolved_sample() {
        let st = state(false);
        let existing_none = |_: &str| String::new();
        let read = |_: &str| make_wav16();
        let save = |_: &[u8], _: &str| String::new();
        let mut def = ChannelDef::default();
        assert!(!import_channel(&mut def, &st, &existing_none, &read, &save));
        // an existing sample path: the file decides the 16-bit flag
        let existing = |p: &str| p.to_string();
        let mut def = ChannelDef { name: "DW".into(), ..Default::default() };
        assert!(import_channel(&mut def, &st, &existing, &read, &save));
        assert_eq!(def.instrument, InstrumentKind::Directwave);
        assert_eq!(def.zones.len(), 1);
        assert_eq!(def.zones[0].path, "/s/a.wav");
        assert_eq!(def.model_params, vec![1.0, 1.0, 1.0]);
        assert_eq!(def.plugin_state.as_slice(), &st[..]);
        // a 24-bit WAV clears the flag
        let read24 = |_: &str| { let mut w = make_wav16(); w[34..36].copy_from_slice(&24u16.to_le_bytes()); w };
        let mut def = ChannelDef::default();
        assert!(import_channel(&mut def, &st, &existing, &read24, &save));
        assert_eq!(def.model_params, vec![1.0, 1.0, 0.0]);
    }
}
