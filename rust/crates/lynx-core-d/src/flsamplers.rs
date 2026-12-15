//! State of FL's sample-based generators: FPC and DirectWave, Fruity Slicer / Slicex, FL Keys zones
//! and the WAV helpers. Port of `src/core/FlSamplers.cpp`.

use lynx_core::cowvector::CowVector;
use lynx_core::song::channel::{ChannelDef, SampleZone};

use crate::fpc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumPad {
    pub name: String,
    pub key: i32,
    pub layers: Vec<SampleZone>,
    pub gain: f32,
    pub pan: f32,
    pub tune: f32,
    pub cut_group: i32,
    pub cut_by: i32,
    pub mixer_offset: i32,
    pub source_pad: i32,
    pub source_layers: Vec<i32>,
}

struct Chunk<'a> {
    id: u32,
    data: &'a [u8],
}

fn for_each_chunk<'a>(p: &'a [u8], mut f: impl FnMut(Chunk<'a>)) {
    let mut pos = 0;
    while pos + 12 <= p.len() {
        let id = u32::from_le_bytes(p[pos..pos + 4].try_into().unwrap());
        let size = u64::from_le_bytes(p[pos + 4..pos + 12].try_into().unwrap());
        pos += 12;
        if size > (p.len() - pos) as u64 {
            return; // truncated: stop here
        }
        let n = size as usize;
        f(Chunk { id, data: &p[pos..pos + n] });
        pos += n;
    }
}

fn chunk_i32(c: &Chunk, index: usize) -> i32 {
    if (index + 1) * 4 <= c.data.len() {
        i32::from_le_bytes(c.data[index * 4..index * 4 + 4].try_into().unwrap())
    } else {
        0
    }
}

fn f32_at(p: &[u8]) -> f32 {
    let v = f32::from_le_bytes(p[0..4].try_into().unwrap());
    if v.is_finite() { v } else { 0.0 }
}

fn ascii(c: &Chunk) -> String {
    let mut s = String::from_utf8_lossy(c.data).into_owned();
    if let Some(z) = s.find('\0') {
        s.truncate(z);
    }
    s
}

// FPC's pad and layer volume law
fn fpc_volume(v: i32) -> f32 {
    let x = v as f32 / 127.0;
    let e = (x as f64 * (20.526958f32 as f64 + 1.0).ln()).exp();
    (((e - 1.0) as f32) as f64 / 10.0) as f32
}

fn fpc_text(s: &[u16]) -> String {
    let mut s = s.to_vec();
    if let Some(z) = s.iter().position(|&c| c == 0) {
        s.truncate(z);
    }
    fpc::to_utf8(&s)
}

fn fpc_kit_pads(kit: &fpc::Kit, files: Option<&[SampleZone]>, solo: bool) -> Vec<DrumPad> {
    let mut pads = Vec::new();
    let mut soloed = Vec::new();
    let mut file = 0usize;

    for (source_index, source) in kit.pads.iter().enumerate() {
        let mut pad = DrumPad {
            source_pad: source_index as i32,
            gain: fpc_volume(source.volume.clamp(0, 128)) * 0.35355339059327373,
            pan: source.pan.clamp(-128, 128) as f32 / 128.0,
            key: source.note.clamp(0, 127),
            mixer_offset: source.output.clamp(-99, 103),
            cut_group: if source.cut >= 0 { source.cut + 1 } else { 0 },
            cut_by: if source.cut_by >= 0 { source.cut_by + 1 } else { 0 },
            tune: source.tune.clamp(-128, 128) as f32 * 9.375 / 100.0,
            name: fpc_text(&source.name),
            ..Default::default()
        };

        for (layer_index, from) in source.layers.iter().enumerate() {
            let mut layer = SampleZone { path: fpc_text(&from.path), ..Default::default() };
            if layer.path.is_empty() {
                continue;
            }
            if let Some(files) = files {
                layer.path = files.get(file).map(|z| z.path.clone()).unwrap_or_default();
                file += 1;
                if layer.path.is_empty() {
                    continue; // the file was not found
                }
            }
            layer.gain = fpc_volume(from.volume.clamp(0, 127));
            layer.low_velocity = from.velocity_low.clamp(0, 127);
            let high = from.velocity_high.clamp(0, 127); // exclusive, except 127
            layer.high_velocity = if high >= 127 { 127 } else { layer.low_velocity.max(high - 1) };
            layer.tune = from.tune.clamp(-128, 128) as f32 * 9.375 / 100.0;
            pad.layers.push(layer);
            pad.source_layers.push(layer_index as i32);
        }

        if !pad.layers.is_empty() && !source.muted() {
            if pad.name.is_empty() {
                pad.name = format!("Pad {}", pads.len() + 1);
            }
            pads.push(pad);
            soloed.push(source.soloed());
        }
    }

    // "if any pad is soloed, only the soloed ones play"
    if solo && soloed.iter().any(|&s| s) {
        pads = pads.into_iter().zip(soloed).filter(|(_, s)| *s).map(|(p, _)| p).collect();
    }
    pads
}

pub fn fpc_pads(d: &[u8]) -> Option<Vec<DrumPad>> {
    let kit = fpc::read(d)?;
    let pads = fpc_kit_pads(&kit, None, false);
    if pads.is_empty() {
        return None;
    }
    Some(pads)
}

pub fn fpc_layer_paths(kit: &fpc::Kit) -> Vec<String> {
    let mut paths = Vec::new();
    for pad in &kit.pads {
        for layer in &pad.layers {
            let path = fpc_text(&layer.path);
            if !path.is_empty() {
                paths.push(path);
            }
        }
    }
    paths
}

pub fn set_fpc_kit(channel: &mut ChannelDef, kit: &fpc::Kit, locate: impl Fn(&str) -> String) {
    channel.plugin_state = CowVector::from_vec(fpc::write(kit));
    channel.zones.clear();
    for path in fpc_layer_paths(kit) {
        channel.zones.push(SampleZone { path: locate(&path), ..Default::default() });
    }
}

pub fn fpc_channel_pads(channel: &ChannelDef) -> Vec<DrumPad> {
    match fpc::read(channel.plugin_state.as_slice()) {
        Some(kit) => fpc_kit_pads(&kit, Some(&channel.zones), true),
        None => Vec::new(),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DirectWaveProgram {
    pub zones: Vec<SampleZone>,
    pub embedded_wav: Vec<Vec<u8>>, // per zone: WAV of the audio embedded in the project (empty = none)
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

pub fn direct_wave_program(d: &[u8]) -> Option<DirectWaveProgram> {
    if d.len() < 16 {
        return None;
    }
    let version = u32::from_le_bytes(d[0..4].try_into().unwrap());
    if !(36..=38).contains(&version) {
        return None;
    }
    let mut result: Option<DirectWaveProgram> = None;

    for_each_chunk(&d[4..], |top| {
        if top.id != 1 || result.is_some() {
            return;
        }
        let mut program = DirectWaveProgram { sustain: 1.0, ..Default::default() };
        let mut envelope_set = false;

        for_each_chunk(top.data, |z| {
            if z.id != 3 {
                return;
            }
            let mut zone = SampleZone::default();
            let (mut a, mut dcy, mut sus, mut rel) = (0.0f32, 0.0f32, 1.0f32, 0.0f32);
            let mut has_envelope = false;
            let mut frames = 0i64;
            let mut channels = 0i32;
            let mut bits = 0i32;
            let mut rate = 44100.0f32;
            let mut embedded: Vec<u8> = Vec::new();

            for_each_chunk(z.data, |c| {
                if c.id == 0x1F4 && c.data.len() >= 13 {
                    zone.root_key = (c.data[0] as i32).clamp(0, 127);
                    zone.low_key = (c.data[1] as i32).clamp(0, 127);
                    zone.high_key = (c.data[2] as i32).clamp(zone.low_key, 127);
                    zone.low_velocity = (c.data[3] as i32).clamp(0, 127);
                    zone.high_velocity = (c.data[4] as i32).clamp(zone.low_velocity, 127);
                    let g = f32_at(&c.data[9..]).clamp(0.0, 2.0);
                    zone.gain = g * g;
                } else if c.id == 0x1F6 {
                    zone.path = ascii(&c);
                } else if c.id == 0x1F7 && c.data.len() >= 32 {
                    frames = i64::from_le_bytes(c.data[0..8].try_into().unwrap());
                    channels = chunk_i32(&c, 2);
                    rate = f32_at(&c.data[16..]);
                    if c.data.len() >= 40 {
                        bits = chunk_i32(&c, 9);
                    }
                    let mode = chunk_i32(&c, 5);
                    let aa = chunk_i32(&c, 6) as i64;
                    let bb = chunk_i32(&c, 7) as i64;
                    // 2 continuous, 3 while held, 4 ping-pong (here: continuous); 0/1 no loop
                    if matches!(mode, 2 | 3 | 4) && bb > aa && aa >= 0 && (frames <= 0 || bb <= frames) {
                        zone.loop_start = aa;
                        zone.loop_end = bb;
                        zone.loop_mode = if mode == 3 { 2 } else { 1 };
                    }
                } else if c.id == 0x205 && frames > 0 && (1..=2).contains(&channels) && (bits == 16 || bits == 32) {
                    // embedded audio: channels in blocks of (frames + 512) samples
                    let bytes = bits as usize / 8;
                    let block = (frames as usize + 512) * bytes;
                    if block * channels as usize == c.data.len() && rate.is_finite() && (1000.0..=384000.0).contains(&rate) {
                        let mut planar: Vec<Vec<f32>> = vec![vec![0.0; frames as usize]; channels as usize];
                        for ch in 0..channels as usize {
                            for i in 0..frames as usize {
                                let p = ch * block + (i + 256) * bytes;
                                let v = if bits == 32 {
                                    f32::from_le_bytes(c.data[p..p + 4].try_into().unwrap())
                                } else {
                                    i16::from_le_bytes(c.data[p..p + 2].try_into().unwrap()) as f32 / 32768.0
                                };
                                planar[ch][i] = if v.is_finite() { v } else { 0.0 };
                            }
                        }
                        embedded = make_wav_float(&planar, rate.round() as i32);
                    }
                } else if c.id == 0x1F8 && c.data.len() >= 4 {
                    zone.tune = (f32_at(&c.data).clamp(0.0, 1.0) - 0.5) * 24.0;
                } else if c.id == 0x1FD && c.data.len() >= 16 {
                    let time = |v: f32| 10.0 * v.clamp(0.0, 1.0).powi(4);
                    a = time(f32_at(&c.data));
                    dcy = time(f32_at(&c.data[4..]));
                    sus = f32_at(&c.data[8..]).clamp(0.0, 1.0);
                    rel = time(f32_at(&c.data[12..]));
                    has_envelope = true;
                }
            });

            if zone.path.is_empty() {
                return;
            }
            if has_envelope && !envelope_set {
                program.attack = a;
                program.decay = dcy;
                program.sustain = sus;
                program.release = rel;
                envelope_set = true;
            }
            program.zones.push(zone);
            program.embedded_wav.push(embedded);
        });

        if !program.zones.is_empty() {
            result = Some(program);
        }
    });

    result
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlicedSample {
    pub path: String,
    pub embedded_wav: Vec<u8>,
    pub positions: Vec<i64>,
    pub pitch_cents: f32,
    pub gain: f32,
}

struct Stream<'a> {
    d: &'a [u8],
    pos: usize,
    ok: bool,
}

impl<'a> Stream<'a> {
    fn new(d: &'a [u8]) -> Self {
        Self { d, pos: 0, ok: true }
    }
    fn read_u32(&mut self) -> u32 {
        if self.pos + 4 > self.d.len() {
            self.ok = false;
            return 0;
        }
        let v = u32::from_le_bytes(self.d[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        v
    }
    fn read_i32(&mut self) -> i32 {
        self.read_u32() as i32
    }
    fn read_u8(&mut self) -> u8 {
        if self.pos + 1 > self.d.len() {
            self.ok = false;
            return 0;
        }
        let v = self.d[self.pos];
        self.pos += 1;
        v
    }
    fn str8(&mut self) -> String {
        let n = self.read_u8() as usize;
        if !self.ok || self.pos + n > self.d.len() {
            self.ok = false;
            return String::new();
        }
        let s = String::from_utf8_lossy(&self.d[self.pos..self.pos + n]).into_owned();
        self.pos += n;
        s
    }
    fn skip(&mut self, n: usize) {
        if self.pos + n > self.d.len() {
            self.ok = false;
        } else {
            self.pos += n;
        }
    }
}

pub fn fruity_slicer(d: &[u8]) -> Option<SlicedSample> {
    let mut input = Stream::new(d);
    let version = input.read_u32();
    if !(13..=16).contains(&version) {
        return None;
    }
    let mut result = SlicedSample::default();
    input.skip(8); // length in beats, original BPM
    result.pitch_cents = input.read_i32().clamp(-1200, 1200) as f32;
    input.skip(16); // stretching, method, fades
    result.path = input.str8();
    let count = input.read_u32();
    if !input.ok || count > 4096 {
        return None;
    }
    for _ in 0..count {
        if !input.ok {
            break;
        }
        input.str8(); // name
        let position = input.read_i32();
        input.skip(4 + 4 + 1);
        if input.ok && position >= 0 {
            result.positions.push(position as i64);
        }
    }
    if !input.ok || result.path.is_empty() || result.positions.is_empty() {
        return None;
    }
    result.positions.sort();
    Some(result)
}

pub fn slicex_sample(d: &[u8]) -> Option<SlicedSample> {
    let mut input = Stream::new(d);
    let version = input.read_u32();
    if version != 0x00060003 && version != 6 {
        return None;
    }
    let mut result = SlicedSample { gain: 1.0, ..Default::default() };
    let mut master = [0i32; 8];
    for m in &mut master {
        *m = input.read_i32();
    }
    result.pitch_cents = master[5].clamp(-1200, 1200) as f32;
    // master volume (DFM range 0…16000, 12800 = 100 %): FL's L11 law in single precision
    {
        let x = master[2].clamp(0, 16000) as f32 * 7.8125e-05;
        result.gain = if x == 1.0 {
            1.0
        } else {
            ((((x * (11.0f32).ln()) as f64).exp() - 1.0) * 0.1f32 as f64) as f32
        };
    }
    input.skip(47 + 12); // options and UI state: deck A starts at 0x5F
    let reference_only = input.read_u8(); // 0 = embedded WAV follows
    result.path = input.str8();
    if input.ok && reference_only == 0 {
        let size = input.read_u32() as usize;
        if input.ok && size > 0 && input.pos + size <= d.len() {
            result.embedded_wav = d[input.pos..input.pos + size].to_vec();
        }
    }
    if !input.ok || (result.path.is_empty() && result.embedded_wav.is_empty()) {
        return None;
    }
    Some(result)
}

pub fn wav_cue_points(w: &[u8], frames: &mut i64) -> Vec<i64> {
    let mut cues = Vec::new();
    *frames = 0;
    if w.len() < 12 || &w[0..4] != b"RIFF" || &w[8..12] != b"WAVE" {
        return cues;
    }
    let (mut format, mut block_align) = (0u16, 0u16);
    let mut pos = 12;
    while pos + 8 <= w.len() {
        let size = u32::from_le_bytes(w[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &w[pos + 8..];
        let available = size.min(w.len() - pos - 8);
        let tag = &w[pos..pos + 4];
        if tag == b"fmt " && available >= 16 {
            format = u16::from_le_bytes(body[0..2].try_into().unwrap());
            block_align = u16::from_le_bytes(body[12..14].try_into().unwrap());
        } else if tag == b"data" && block_align > 0 && matches!(format, 1 | 3 | 0xFFFE) {
            *frames = size as i64 / block_align as i64;
        } else if tag == b"cue " && available >= 4 {
            let count = u32::from_le_bytes(body[0..4].try_into().unwrap());
            for i in 0..count as usize {
                if 4 + (i + 1) * 24 <= available {
                    let sample_offset = u32::from_le_bytes(body[4 + i * 24 + 20..4 + i * 24 + 24].try_into().unwrap());
                    cues.push(sample_offset as i64);
                }
            }
        }
        pos += 8 + size + (size & 1);
    }
    cues.sort();
    cues.dedup();
    cues
}

pub fn fl_keys_set(d: &[u8]) -> Option<String> {
    let mut input = Stream::new(d);
    if input.read_u32() != 1 {
        return None;
    }
    let mut name = input.str8();
    if let Some(z) = name.find('\0') {
        name.truncate(z);
    }
    if !input.ok || name.is_empty() || name.contains(['\\', '/', ':']) {
        return None;
    }
    Some(name)
}

pub fn make_wav16_mono(samples: &[i16], sample_rate: i32) -> Vec<u8> {
    let bytes = (samples.len() * 2) as u32;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&(sample_rate as u32).to_le_bytes());
    wav.extend_from_slice(&(sample_rate as u32 * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

pub fn make_wav_float(channels: &[Vec<f32>], sample_rate: i32) -> Vec<u8> {
    if channels.is_empty() {
        return Vec::new();
    }
    let count = channels[0].len();
    let n = channels.len() as u16;
    let bytes = (count * n as usize * 4) as u32;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&3u16.to_le_bytes());
    wav.extend_from_slice(&n.to_le_bytes());
    wav.extend_from_slice(&(sample_rate as u32).to_le_bytes());
    wav.extend_from_slice(&(sample_rate as u32 * n as u32 * 4).to_le_bytes());
    wav.extend_from_slice(&(n * 4).to_le_bytes());
    wav.extend_from_slice(&32u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    for i in 0..count {
        for ch in channels {
            let v = ch.get(i).copied().unwrap_or(0.0);
            wav.extend_from_slice(&v.to_le_bytes());
        }
    }
    wav
}

// C++ std::stoi on an INI value: leading spaces, an optional sign and the digits that follow.
fn stoi_prefix(s: &str) -> Option<i32> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let mut sign = 1i64;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let start = i;
    let mut v: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v * 10 + (b[i] - b'0') as i64;
        i += 1;
    }
    if i == start {
        return None;
    }
    Some((sign * v).clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

pub fn fl_keys_zones(
    wti: &str,
    folder: &str,
    raw_data: &[u8],
    save_wav: Option<impl Fn(&[u8], &str) -> String>,
) -> Vec<SampleZone> {
    // simple INI: [section] and key=value
    let mut ini: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>> = Default::default();
    let mut section = String::new();
    for line in wti.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.len() >= 2 && line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_lowercase();
        } else if let Some(eq) = line.find('=') {
            ini.entry(section.clone()).or_default().insert(line[..eq].to_string(), line[eq + 1..].to_string());
        }
    }
    let value = |sec: &str, key: &str, fallback: i32| -> i32 {
        match ini.get(sec).and_then(|m| m.get(key)) {
            Some(v) if !v.is_empty() => stoi_prefix(v).unwrap_or(fallback),
            _ => fallback,
        }
    };
    let text = |sec: &str, key: &str| -> String { ini.get(sec).and_then(|m| m.get(key)).cloned().unwrap_or_default() };

    let count = value("info", "samples", 0).clamp(0, 512);
    let raw = text("info", "filetype") == "raw";
    let rate = value("info", "samplerate", 44100).clamp(8000, 192000);
    let subfolder = text("info", "path");
    let layers = value("velocitylayers", "count", 1).clamp(1, 16);
    let mut thresholds = Vec::new();
    for l in 0..layers {
        thresholds.push(value("velocitylayers", &l.to_string(), 0).clamp(0, 127));
    }

    let mut zones = Vec::new();
    let mut last_name = String::new();
    for i in 0..count {
        let sec = format!("sample{i}");
        let mut zone = SampleZone::default();
        zone.root_key = value(&sec, "root", 60).clamp(0, 127);
        zone.low_key = zone.root_key; // the root is also the start of the range
        zone.high_key = value(&sec, "high", 127).clamp(zone.low_key, 127);
        let layer = (i % layers) as usize;
        zone.low_velocity = thresholds[layer];
        zone.high_velocity = if layer + 1 < layers as usize {
            zone.low_velocity.max(thresholds[layer + 1] - 1)
        } else {
            127
        };

        if raw {
            let from = value(&sec, "pos", 0).max(0) as usize;
            let to = value(&sec, "end", 0).max(0) as usize;
            let Some(save) = &save_wav else { continue };
            if to <= from || to * 2 > raw_data.len() {
                continue;
            }
            let samples: Vec<i16> = raw_data[from * 2..to * 2]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes(b.try_into().unwrap()))
                .collect();
            let wav = make_wav16_mono(&samples, rate);
            zone.path = save(&wav, &format!("FL Keys {i}"));
        } else {
            let name = text(&sec, "name");
            if !name.is_empty() {
                last_name = name;
            }
            if last_name.is_empty() {
                continue;
            }
            zone.path = format!("{folder}\\{}{}", if subfolder.is_empty() { String::new() } else { format!("{subfolder}\\") }, last_name);
        }
        if !zone.path.is_empty() {
            zones.push(zone);
        }
    }
    zones
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fpc::Kit;

    #[test]
    fn fpc_pads_from_an_empty_kit_has_none() {
        // FL's Empty kit has layers without a path: no pad plays
        let bytes = fpc::write(&fpc::empty_kit());
        assert_eq!(fpc_pads(&bytes), None);
    }

    #[test]
    fn fpc_pad_fields_and_solo() {
        let mut kit = Kit::default();
        let mut a = fpc::Pad::default();
        a.name = fpc::from_utf8("Kick");
        a.layers.push(fpc::Layer { path: fpc::from_utf8("%FLStudioFactoryData%\\kick.wav"), ..Default::default() });
        let mut b = fpc::Pad::default();
        b.flags = 2; // solo
        b.layers.push(fpc::Layer { path: fpc::from_utf8("snare.wav"), ..Default::default() });
        kit.pads = vec![a, b];
        let all = fpc_kit_pads(&kit, None, false);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "Kick");
        assert_eq!(all[0].source_pad, 0);
        assert_eq!(all[1].layers[0].high_velocity, 127);
        let pads = fpc_kit_pads(&kit, None, true);
        assert_eq!(pads.len(), 1);
        assert_eq!(pads[0].source_pad, 1);
    }

    #[test]
    fn fpc_channel_replaces_layer_paths() {
        let mut kit = Kit::default();
        kit.pads.push(fpc::Pad {
            layers: vec![
                fpc::Layer { path: fpc::from_utf8("a.wav"), ..Default::default() },
                fpc::Layer { path: fpc::from_utf8("b.wav"), ..Default::default() },
            ],
            ..Default::default()
        });
        let mut channel = ChannelDef::default();
        set_fpc_kit(&mut channel, &kit, |p| format!("found/{p}"));
        assert_eq!(channel.zones.len(), 2);
        assert_eq!(channel.zones[1].path, "found/b.wav");
        assert_eq!(channel.plugin_state.as_slice(), fpc::write(&kit));
        assert_eq!(fpc_layer_paths(&kit), vec!["a.wav", "b.wav"]);
    }

    #[test]
    fn direct_wave_reads_zones_and_envelope() {
        fn chunk(id: u32, body: &[u8]) -> Vec<u8> {
            let mut v = id.to_le_bytes().to_vec();
            v.extend_from_slice(&(body.len() as u64).to_le_bytes());
            v.extend_from_slice(body);
            v
        }
        let mut header = vec![60u8, 0, 127, 0, 127];
        header.extend_from_slice(&[0u8; 4]);
        header.extend_from_slice(&1.0f32.to_le_bytes());
        let mut zone = chunk(0x1F4, &header);
        zone.extend_from_slice(&chunk(0x1F6, b"a.wav\0"));
        let mut env = Vec::new();
        for v in [0.5f32, 0.5, 0.5, 0.5] {
            env.extend_from_slice(&v.to_le_bytes());
        }
        zone.extend_from_slice(&chunk(0x1FD, &env));
        let mut d = 36u32.to_le_bytes().to_vec();
        d.extend_from_slice(&chunk(1, &chunk(3, &zone)));
        let p = direct_wave_program(&d).unwrap();
        assert_eq!(p.zones.len(), 1);
        assert_eq!(p.zones[0].path, "a.wav");
        assert!(p.attack > 0.0 && p.sustain == 0.5);
    }

    #[test]
    fn fruity_slicer_reads_positions() {
        let mut d = 13u32.to_le_bytes().to_vec();
        d.extend_from_slice(&[0; 8]);
        d.extend_from_slice(&100i32.to_le_bytes());
        d.extend_from_slice(&[0; 16]);
        d.push(5);
        d.extend_from_slice(b"a.wav");
        d.extend_from_slice(&2u32.to_le_bytes());
        for pos in [200i32, 100] {
            d.push(1);
            d.push(b'n');
            d.extend_from_slice(&pos.to_le_bytes());
            d.extend_from_slice(&[0; 9]);
        }
        let s = fruity_slicer(&d).unwrap();
        assert_eq!(s.path, "a.wav");
        assert_eq!(s.positions, vec![100, 200]);
        assert_eq!(s.pitch_cents, 100.0);
    }

    #[test]
    fn slicex_reads_embedded_wav() {
        let mut d = 6u32.to_le_bytes().to_vec();
        let mut master = [0i32; 8];
        master[2] = 12800;
        master[5] = 50;
        for m in master {
            d.extend_from_slice(&m.to_le_bytes());
        }
        d.extend_from_slice(&[0; 47 + 12]);
        d.push(0);
        d.push(0); // empty path
        d.extend_from_slice(&3u32.to_le_bytes());
        d.extend_from_slice(&[1, 2, 3]);
        let s = slicex_sample(&d).unwrap();
        assert_eq!(s.gain, 1.0);
        assert_eq!(s.pitch_cents, 50.0);
        assert_eq!(s.embedded_wav, vec![1, 2, 3]);
    }

    #[test]
    fn wav_cue_points_and_frames() {
        let mut w = b"RIFF".to_vec();
        w.extend_from_slice(&0u32.to_le_bytes());
        w.extend_from_slice(b"WAVE");
        w.extend_from_slice(b"fmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&[0u8; 10]);
        w.extend_from_slice(&4u16.to_le_bytes()); // block align
        w.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        w.extend_from_slice(b"data");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&[0u8; 16]);
        w.extend_from_slice(b"cue ");
        w.extend_from_slice(&28u32.to_le_bytes());
        w.extend_from_slice(&1u32.to_le_bytes());
        w.extend_from_slice(&[0u8; 20]);
        w.extend_from_slice(&7u32.to_le_bytes());
        let mut frames = 0;
        let cues = wav_cue_points(&w, &mut frames);
        assert_eq!(frames, 4);
        assert_eq!(cues, vec![7]);
    }

    #[test]
    fn fl_keys_set_reads_the_name() {
        let mut d = 1u32.to_le_bytes().to_vec();
        d.push(3);
        d.extend_from_slice(b"abc");
        assert_eq!(fl_keys_set(&d), Some("abc".to_string()));
        d.push(0);
        assert_eq!(fl_keys_set(&d), Some("abc".to_string()));
        let mut bad = 1u32.to_le_bytes().to_vec();
        bad.push(1);
        bad.push(b'/');
        assert_eq!(fl_keys_set(&bad), None);
    }

    #[test]
    fn wav_helpers_write_headers() {
        let w = make_wav16_mono(&[1, -1], 44100);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(w.len(), 44 + 4);
        let f = make_wav_float(&[vec![0.5, 0.25], vec![-0.5, 0.0]], 48000);
        assert_eq!(&f[0..4], b"RIFF");
        assert_eq!(f.len(), 44 + 16);
        assert!(make_wav_float(&[], 48000).is_empty());
    }

    #[test]
    fn fl_keys_zones_riff_and_raw() {
        let wti = "[info]\nsamples=2\nfiletype=riff\npath=Sub\n[velocitylayers]\ncount=1\n0=0\n[sample0]\nname=a.wav\nroot=60\n[sample1]\nname=b.wav\nhigh=100\n";
        let zones = fl_keys_zones(wti, "W", &[], None::<fn(&[u8], &str) -> String>);
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[0].path, "W\\Sub\\a.wav");
        assert_eq!(zones[1].high_key, 100);
        assert_eq!(zones[1].low_key, 60); // the previous root

        let raw_wti = "[info]\nsamples=1\nfiletype=raw\nsamplerate=44100\n[sample0]\npos=1\nend=3\n";
        let raw: Vec<u8> = (-6i16..6).flat_map(|v| v.to_le_bytes()).collect();
        let save = |data: &[u8], name: &str| {
            assert_eq!(name, "FL Keys 0");
            assert_eq!(data.len(), 44 + 4);
            "saved".to_string()
        };
        let zones = fl_keys_zones(raw_wti, "W", &raw, Some(save));
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].path, "saved");
        // outside the raw data: skipped
        let zones = fl_keys_zones(raw_wti, "W", &raw[..4], Some(|_: &[u8], _: &str| "saved".to_string()));
        assert!(zones.is_empty());
    }

    // Derived from FlSamplers.cpp wavCuePoints / directWaveProgram: short chunks and bad versions.
    #[test]
    fn sampler_state_edges() {
        let mut w = b"RIFF".to_vec();
        w.extend_from_slice(&0u32.to_le_bytes());
        w.extend_from_slice(b"WAVE");
        w.extend_from_slice(b"fmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&[0u8; 10]);
        w.extend_from_slice(&4u16.to_le_bytes()); // block align
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&[0u8; 16]);
        w.extend_from_slice(b"cue ");
        w.extend_from_slice(&(4u32 + 2 * 24).to_le_bytes());
        w.extend_from_slice(&2u32.to_le_bytes());
        for off in [7u32, 3] {
            w.extend_from_slice(&[0u8; 20]);
            w.extend_from_slice(&off.to_le_bytes());
        }
        let mut frames = 0;
        assert_eq!(wav_cue_points(&w, &mut frames), vec![3, 7]);
        assert_eq!(frames, 4);
        assert_eq!(wav_cue_points(&w[..w.len() - 24], &mut frames), vec![7]); // the cut cue is skipped
        assert_eq!(wav_cue_points(b"nope", &mut frames), Vec::<i64>::new());
        assert_eq!(frames, 0);

        assert!(direct_wave_program(&[]).is_none());
        let mut d = 35u32.to_le_bytes().to_vec();
        d.extend_from_slice(&[0u8; 12]);
        assert!(direct_wave_program(&d).is_none()); // version 35 is not read
        d[0..4].copy_from_slice(&36u32.to_le_bytes());
        assert!(direct_wave_program(&d).is_none()); // no program chunk
    }
}
