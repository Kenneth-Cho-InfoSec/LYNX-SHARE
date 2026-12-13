//! Port of src/core/ModuleImport.cpp's format layer for the MOD family (ProTracker / Soundtracker),
//! mapping into the song model through `ProjectSink`.
//!
//! Boundary with the C++ importer: the original wraps libxmp-lite and lets its *player* walk the song, so every
//! tick effect (arpeggio, vibrato, pitch/volume slides, retrigger, envelopes, ...) is exact. No Rust tracker
//! library is installed here, so this module implements the module-format parsing itself: the header, sample
//! headers, packed pattern cells, the order walk (position jumps, pattern breaks, pattern loops and delays, speed
//! and tempo) and note life (a note lasts until the channel's next note or a note cut). Effects that change a
//! sounding note are counted in the summary, not applied, exactly like the C++ importer's "not imported yet"
//! list. XM / S3M / IT are recognised and refused with an error that names the missing libxmp player.

use crate::model::{
    ChannelInfo, ClipInfo, ClipKind, InstrumentInfo, MarkerAction, MarkerInfo, MemoryProject,
    MixerValue, NoteInfo, PatternInfo, ProjectSink, SampleInfo, SongInfo, TrackInfo, ZoneInfo, EnvelopeInfo,
};
use std::collections::{BTreeMap, BTreeSet};

pub const PPQ: i64 = 960; // the engine's ticks per quarter note
const ROWS_PER_PATTERN: usize = 64;

/// The summary the C++ `ModuleImportSummary` reports.
#[derive(Clone, Debug, Default)]
pub struct ModuleImportSummary {
    pub format: String,
    pub channels: i32,
    pub instruments: i32,
    pub samples: i32,
    pub patterns: i32,
    pub rows_per_beat: i32,
    pub played_rows: i64,
    pub clips: i32,
    pub tempo_changes: i32,
    pub notes: i32,
    pub held_over_clip_end: i32,
    pub seconds: f64,
    pub loop_tick: i64,
    /// Effects parsed but not applied to a sounding note, by the C++ importer's names.
    pub skipped_effects: BTreeMap<String, i32>,
}

#[derive(Clone, Debug)]
pub struct ImportedModule {
    pub project: MemoryProject,
    pub summary: ModuleImportSummary,
}

/// Whether `name` ends with one of the formats LYNX imports (.mod .xm .s3m .it, any case).
pub fn is_module_file_name(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "mod" | "xm" | "s3m" | "it")
}

/// The extensions as a JUCE-style wildcard list.
pub fn module_wildcards() -> &'static str {
    "*.mod;*.xm;*.s3m;*.it"
}

/// The extensions as "mod;xm;s3m;it".
pub fn module_extensions() -> &'static str {
    "mod;xm;s3m;it"
}

// ProTracker periods, C-1..B-4 (four octaves), finetune 0.
const PERIODS: [u16; 48] = [
    1712, 1616, 1524, 1440, 1356, 1280, 1208, 1140, 1076, 1016, 960, 907, // octave 1
    856, 808, 762, 720, 678, 640, 604, 570, 538, 508, 480, 453, // octave 2
    428, 404, 381, 360, 339, 320, 302, 285, 269, 254, 240, 226, // octave 3
    214, 202, 190, 180, 170, 160, 151, 143, 135, 127, 120, 113, // octave 4
];

fn key_of_period(period: u16) -> Option<i32> {
    if period == 0 {
        return None;
    }
    let mut best = 0usize;
    let mut best_dist = u16::MAX as i32;
    for (i, &p) in PERIODS.iter().enumerate() {
        let d = (p as i32 - period as i32).abs();
        if d < best_dist {
            best_dist = d;
            best = i;
        }
    }
    Some(36 + best as i32) // C-1 = MIDI 36
}

struct ModSample {
    name: String,
    length_bytes: usize,
    finetune: i8,
    volume: u8,
    loop_start: u32,
    loop_length: u32,
}

struct ModFile {
    title: String,
    samples: Vec<ModSample>,
    orders: Vec<u8>,
    channels: usize,
    pattern_count: usize,
    data_start: usize,
    soundtracker: bool,
}

fn be16(b: &[u8], at: usize) -> usize {
    ((b[at] as usize) << 8) | b[at + 1] as usize
}

fn parse_sample_header(h: &[u8], out: &mut Vec<ModSample>) {
    let name = String::from_utf8_lossy(&h[0..22]);
    let name = name.trim_end_matches('\0').trim_end().to_string();
    let len_words = be16(h, 22);
    let finetune = (h[24] & 0x0F) as i8;
    let finetune = if finetune < 8 { finetune } else { finetune - 16 };
    out.push(ModSample {
        name,
        length_bytes: len_words * 2,
        finetune,
        volume: h[25],
        loop_start: (be16(h, 26) * 2) as u32,
        loop_length: (be16(h, 28) * 2) as u32,
    });
}

fn channels_from_magic(magic: &[u8]) -> Option<usize> {
    let s = std::str::from_utf8(magic).ok()?;
    match s {
        "M.K." | "M!K!" | "M&K!" | "FLT4" | "4CHN" => Some(4),
        "FLT8" | "8CHN" | "OCTA" | "CD81" | "OKTA" => Some(8),
        "6CHN" => Some(6),
        _ => {
            let b = s.as_bytes();
            if b.len() == 4 && b[0].is_ascii_digit() && &s[1..] == "CHN" {
                return Some((b[0] - b'0') as usize);
            }
            if b.len() == 4 && b[0].is_ascii_digit() && b[1].is_ascii_digit() && &s[2..] == "CH" {
                return Some(((b[0] - b'0') as usize) * 10 + (b[1] - b'0') as usize);
            }
            None
        }
    }
}

fn parse_header(bytes: &[u8]) -> Result<ModFile, String> {
    if bytes.len() >= 1084 {
        if let Some(channels) = channels_from_magic(&bytes[1080..1084]) {
            let mut samples = Vec::new();
            for i in 0..31 {
                parse_sample_header(&bytes[20 + i * 30..20 + i * 30 + 30], &mut samples);
            }
            let song_length = bytes[950] as usize;
            let mut orders = bytes[952..1080].to_vec();
            orders.truncate(song_length.min(128));
            let pattern_count = orders.iter().copied().max().unwrap_or(0) as usize + 1;
            return Ok(ModFile {
                title: String::from_utf8_lossy(&bytes[0..20]).trim_end_matches('\0').trim_end().to_string(),
                samples,
                orders,
                channels,
                pattern_count,
                data_start: 1084,
                soundtracker: false,
            });
        }
    }
    // Soundtracker / old 15-sample modules: no magic, orders at 470, patterns at 600
    if bytes.len() >= 600 {
        let song_length = bytes[470] as usize;
        if (1..=128).contains(&song_length) {
            let mut samples = Vec::new();
            for i in 0..15 {
                parse_sample_header(&bytes[20 + i * 30..20 + i * 30 + 30], &mut samples);
            }
            let mut orders = bytes[472..600].to_vec();
            orders.truncate(song_length);
            let pattern_count = orders.iter().copied().max().unwrap_or(0) as usize + 1;
            if pattern_count > 0 {
                return Ok(ModFile {
                    title: String::from_utf8_lossy(&bytes[0..20]).trim_end_matches('\0').trim_end().to_string(),
                    samples,
                    orders,
                    channels: 4,
                    pattern_count,
                    data_start: 600,
                    soundtracker: true,
                });
            }
        }
    }
    Err("not a ProTracker / Soundtracker module".into())
}

fn skipped(summary: &mut ModuleImportSummary, name: &str) {
    *summary.skipped_effects.entry(name.to_string()).or_insert(0) += 1;
}

fn assign_note_lengths(
    pattern_notes: &mut [Vec<(usize, usize, NoteInfo)>],
    pattern_cuts: &[Vec<Vec<usize>>],
    rows: usize,
    ticks_per_row: i64,
) {
    for pat in 0..pattern_notes.len() {
        let mut by_channel: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, (_, ch, _)) in pattern_notes[pat].iter().enumerate() {
            by_channel.entry(*ch).or_default().push(i);
        }
        for (&ch, indices) in &by_channel {
            let cuts = &pattern_cuts[pat][ch];
            for (k, &i) in indices.iter().enumerate() {
                let row = pattern_notes[pat][i].0;
                let next_note = indices.get(k + 1).map(|&j| pattern_notes[pat][j].0).unwrap_or(rows);
                let next_cut = cuts.iter().find(|&&r| r > row).copied().unwrap_or(rows);
                let end_row = next_note.min(next_cut);
                pattern_notes[pat][i].2.length = ((end_row - row) as i64 * ticks_per_row).max(1);
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct WalkCell {
    effect: u8,
    param: u8,
}

struct WalkResult {
    /// (pattern, first row, rows, start tick)
    segments: Vec<(usize, usize, usize, i64)>,
    /// (tick, BPM) of every tempo change.
    tempo_changes: Vec<(i64, i32)>,
    seconds: f64,
    loop_tick: i64,
    played_rows: i64,
}

/// The order walk shared by the MOD and XM loaders: jumps, breaks, pattern loops and delays, speed and tempo.
fn walk_orders(
    orders: &[u8],
    pattern_count: usize,
    channels: usize,
    rows_per_pattern: usize,
    ticks_per_row: i64,
    initial_speed: i32,
    initial_tempo: i32,
    cell_at: impl Fn(usize, usize, usize) -> WalkCell,
) -> WalkResult {
    let mut speed = initial_speed;
    let mut tempo = initial_tempo;
    let mut order = 0usize;
    let mut row = 0usize;
    let mut tick: i64 = 0;
    let mut seconds = 0.0f64;
    let mut visited: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut loop_tick = -1i64;
    let mut loop_start_row = vec![0usize; channels];
    let mut loop_count = vec![0i32; channels];
    let mut segment: Option<(usize, usize, usize, i64)> = None;
    let mut segments: Vec<(usize, usize, usize, i64)> = Vec::new();
    let mut tempo_changes: Vec<(i64, i32)> = Vec::new();
    let mut played_rows = 0i64;
    let mut steps = 0;
    let mut from_loop = false;
    let mut new_segment = true;

    'walk: while order < orders.len() && steps < 300_000 {
        let pattern = orders[order] as usize;
        if pattern >= pattern_count {
            break;
        }
        if !from_loop && !visited.insert((order, row)) {
            loop_tick = tick;
            break;
        }
        from_loop = false;
        if new_segment {
            if let Some(s) = segment {
                segments.push(s);
            }
            segment = Some((pattern, row, 1, tick));
        } else {
            segment = match segment {
                Some((p, first, rows, start)) if p == pattern && first + rows == row => Some((p, first, rows + 1, start)),
                Some(s) => {
                    segments.push(s);
                    Some((pattern, row, 1, tick))
                }
                None => Some((pattern, row, 1, tick)),
            };
        }
        new_segment = false;

        let row_seconds = 2.5 * speed as f64 / tempo as f64;
        seconds += row_seconds;
        tick += ticks_per_row;
        played_rows += 1;
        steps += 1;

        let mut jump: Option<usize> = None;
        let mut break_row: Option<usize> = None;
        let mut pattern_delay = 0usize;
        for ch in 0..channels {
            let cell = cell_at(pattern, row, ch);
            let effect = cell.effect;
            let param = cell.param;
            match effect {
                0xB => jump = Some(param as usize),
                0xD => break_row = Some(((param >> 4) * 10 + (param & 0x0F)) as usize),
                0xE => {
                    let sub = param >> 4;
                    let x = (param & 0x0F) as i32;
                    match sub {
                        0x6 => {
                            if x == 0 {
                                loop_start_row[ch] = row;
                            } else {
                                if loop_count[ch] == 0 {
                                    loop_count[ch] = x;
                                } else {
                                    loop_count[ch] -= 1;
                                }
                                if loop_count[ch] > 0 {
                                    row = loop_start_row[ch];
                                    from_loop = true;
                                    new_segment = true;
                                    continue 'walk;
                                }
                                loop_count[ch] = 0;
                            }
                        }
                        0xE => pattern_delay = x as usize,
                        _ => {}
                    }
                }
                0xF => {
                    if param < 0x20 {
                        speed = param.max(1) as i32;
                    } else {
                        tempo = param as i32;
                        tempo_changes.push((tick, tempo));
                    }
                }
                _ => {}
            }
        }
        if pattern_delay > 0 {
            seconds += row_seconds * pattern_delay as f64;
            tick += ticks_per_row * pattern_delay as i64;
        }

        let mut next_order = order;
        let mut next_row = row + 1;
        let wrapped = next_row >= rows_per_pattern || break_row.is_some();
        if wrapped {
            next_row = break_row.unwrap_or(0);
            next_order = order + 1;
        }
        if let Some(j) = jump {
            next_order = j;
            if break_row.is_none() {
                next_row = 0;
            }
        }
        new_segment = wrapped || jump.is_some();
        order = next_order;
        row = next_row;
    }
    if let Some(s) = segment {
        segments.push(s);
    }
    WalkResult { segments, tempo_changes, seconds, loop_tick, played_rows }
}

// ---- XM (FastTracker 2) -----------------------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct XmCell {
    note: u8,
    instrument: u8,
    volume: u8,
    effect: u8,
    param: u8,
}

#[derive(Clone)]
struct XmSample {
    name: String,
    length: usize,
    loop_start: usize,
    loop_length: usize,
    volume: u8,
    finetune: i8,
    type_flags: u8,
    panning: u8,
    relative_note: i8,
    data: Vec<u8>,
}

struct XmInstrument {
    name: String,
    keymap: [u8; 96],
    samples: Vec<XmSample>,
    volume_envelope: Option<EnvelopeInfo>,
    panning_envelope: Option<EnvelopeInfo>,
}

struct XmFile {
    title: String,
    channels: usize,
    pattern_count: usize,
    orders: Vec<u8>,
    tempo: i32,
    bpm: i32,
    patterns: Vec<Vec<Vec<XmCell>>>, // [pattern][row][channel]
    instruments: Vec<XmInstrument>,
}

fn xm_text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim_end().to_string()
}

fn xm_u16(b: &[u8], at: usize) -> Result<usize, String> {
    if at + 2 > b.len() {
        return Err("XM file truncated".into());
    }
    Ok(u16::from_le_bytes([b[at], b[at + 1]]) as usize)
}

fn xm_u32(b: &[u8], at: usize) -> Result<usize, String> {
    if at + 4 > b.len() {
        return Err("XM file truncated".into());
    }
    Ok(u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize)
}

fn xm_envelope(h: &[u8], points_at: usize, num_at: usize, type_at: usize, sustain_at: usize, loop_start_at: usize, loop_end_at: usize) -> Option<EnvelopeInfo> {
    let count = *h.get(num_at)? as usize;
    let mut points = Vec::new();
    for k in 0..count.min(12) {
        let at = points_at + k * 4;
        if at + 4 > h.len() {
            break;
        }
        let tick = u16::from_le_bytes([h[at], h[at + 1]]) as i32;
        let value = u16::from_le_bytes([h[at + 2], h[at + 3]]) as i32;
        points.push((tick, value));
    }
    if points.is_empty() {
        return None;
    }
    Some(EnvelopeInfo {
        points,
        sustain: *h.get(sustain_at)? as i32,
        loop_start: *h.get(loop_start_at)? as i32,
        loop_end: *h.get(loop_end_at)? as i32,
        enabled: *h.get(type_at)? & 1 != 0,
    })
}

// XM samples are delta-encoded: 8-bit signed bytes or 16-bit signed words, each the running sum of the deltas.
fn decode_xm_sample(raw: &[u8], type_flags: u8) -> Vec<u8> {
    if type_flags & 0x10 != 0 {
        let mut out = Vec::with_capacity(raw.len());
        let mut acc: i16 = 0;
        for c in raw.chunks_exact(2) {
            acc = acc.wrapping_add(i16::from_le_bytes([c[0], c[1]]));
            out.extend_from_slice(&acc.to_le_bytes());
        }
        out
    } else {
        let mut out = Vec::with_capacity(raw.len());
        let mut acc: i8 = 0;
        for &b in raw {
            acc = acc.wrapping_add(b as i8);
            out.push(acc as u8);
        }
        out
    }
}

fn parse_xm(bytes: &[u8]) -> Result<XmFile, String> {
    if bytes.len() < 338 {
        return Err("XM file truncated".into());
    }
    let title = xm_text(&bytes[17..37]);
    let header_size = xm_u32(bytes, 60)?;
    let song_length = xm_u16(bytes, 64)?;
    let channels = xm_u16(bytes, 68)?;
    let pattern_count = xm_u16(bytes, 70)?;
    let instrument_count = xm_u16(bytes, 72)?;
    let tempo = xm_u16(bytes, 76)? as i32;
    let bpm = xm_u16(bytes, 78)? as i32;
    if channels == 0 || channels > 64 {
        return Err("XM file has an invalid channel count".into());
    }
    let mut orders = bytes[80..336].to_vec();
    orders.truncate(song_length.min(256));

    let mut pos = 60 + header_size;
    let mut patterns = Vec::new();
    for _ in 0..pattern_count {
        if pos + 9 > bytes.len() {
            return Err("XM pattern header truncated".into());
        }
        let header_len = xm_u32(bytes, pos)?;
        let rows = xm_u16(bytes, pos + 5)?;
        let packed = xm_u16(bytes, pos + 7)?;
        let data_at = pos + header_len.max(9);
        let end = data_at + packed;
        if end > bytes.len() {
            return Err("XM pattern data truncated".into());
        }
        let mut cells = vec![vec![XmCell::default(); channels]; rows];
        let mut q = data_at;
        let mut truncated = false;
        'rows: for row in cells.iter_mut() {
            for cell in row.iter_mut() {
                if q >= end {
                    truncated = true;
                    break 'rows;
                }
                let b = bytes[q];
                q += 1;
                if b & 0x80 != 0 {
                    if b & 0x01 != 0 {
                        if q >= end { truncated = true; break 'rows; }
                        cell.note = bytes[q];
                        q += 1;
                    }
                    if b & 0x02 != 0 {
                        if q >= end { truncated = true; break 'rows; }
                        cell.instrument = bytes[q];
                        q += 1;
                    }
                    if b & 0x04 != 0 {
                        if q >= end { truncated = true; break 'rows; }
                        cell.volume = bytes[q];
                        q += 1;
                    }
                    if b & 0x08 != 0 {
                        if q >= end { truncated = true; break 'rows; }
                        cell.effect = bytes[q];
                        q += 1;
                    }
                    if b & 0x10 != 0 {
                        if q >= end { truncated = true; break 'rows; }
                        cell.param = bytes[q];
                        q += 1;
                    }
                } else {
                    if q + 4 > end {
                        truncated = true;
                        break 'rows;
                    }
                    cell.note = b;
                    cell.instrument = bytes[q];
                    cell.volume = bytes[q + 1];
                    cell.effect = bytes[q + 2];
                    cell.param = bytes[q + 3];
                    q += 4;
                }
            }
        }
        if truncated {
            // the app's reader keeps what it read; the C++ importer's loader does the same
            patterns.push(cells);
        } else {
            patterns.push(cells);
        }
        pos = end;
    }

    let mut instruments = Vec::new();
    for _ in 0..instrument_count {
        let size = xm_u32(bytes, pos)?;
        if size < 29 || pos + size > bytes.len() {
            return Err("XM instrument header truncated".into());
        }
        let h = &bytes[pos..pos + size];
        let name = xm_text(&h[4..26]);
        let num_samples = u16::from_le_bytes([h[27], h[28]]) as usize;
        let sample_header_size = u32::from_le_bytes([h[29], h[30], h[31], h[32]]) as usize;
        let mut keymap = [0u8; 96];
        keymap.copy_from_slice(&h[33..129]);
        let volume_envelope = xm_envelope(h, 129, 225, 233, 227, 228, 229);
        let panning_envelope = xm_envelope(h, 177, 226, 234, 230, 231, 232);
        let mut sp = pos + size;
        let mut samples = Vec::new();
        for _ in 0..num_samples {
            if sample_header_size < 40 || sp + sample_header_size > bytes.len() {
                return Err("XM sample header truncated".into());
            }
            let sh = &bytes[sp..sp + sample_header_size];
            let length = u32::from_le_bytes([sh[0], sh[1], sh[2], sh[3]]) as usize;
            let loop_start = u32::from_le_bytes([sh[4], sh[5], sh[6], sh[7]]) as usize;
            let loop_length = u32::from_le_bytes([sh[8], sh[9], sh[10], sh[11]]) as usize;
            samples.push(XmSample {
                name: xm_text(&sh[18..40]),
                length,
                loop_start,
                loop_length,
                volume: sh[12],
                finetune: sh[13] as i8,
                type_flags: sh[14],
                panning: sh[15],
                relative_note: sh[16] as i8,
                data: Vec::new(),
            });
            sp += sample_header_size;
        }
        for smp in &mut samples {
            if sp + smp.length > bytes.len() {
                return Err("XM sample data truncated".into());
            }
            smp.data = decode_xm_sample(&bytes[sp..sp + smp.length], smp.type_flags);
            sp += smp.length;
        }
        instruments.push(XmInstrument { name, keymap, samples, volume_envelope, panning_envelope });
        pos = sp;
    }

    Ok(XmFile { title, channels, pattern_count, orders, tempo, bpm, patterns, instruments })
}

fn import_xm(bytes: &[u8]) -> Result<ImportedModule, String> {
    let xm = parse_xm(bytes)?;
    let rows_per_beat = 4i32;
    let ticks_per_row = PPQ / rows_per_beat as i64;
    let rows = xm.patterns.first().map(|p| p.len()).unwrap_or(64);
    let mut summary = ModuleImportSummary {
        format: "Fast Tracker II".into(),
        channels: xm.channels as i32,
        patterns: xm.pattern_count as i32,
        rows_per_beat,
        ..Default::default()
    };
    let mut project = MemoryProject::new();

    let mut channel_of_instrument: Vec<usize> = Vec::new();
    for inst in &xm.instruments {
        let mut zones = Vec::new();
        for (si, smp) in inst.samples.iter().enumerate() {
            if smp.length == 0 {
                continue;
            }
            let loop_end = smp.loop_start + smp.loop_length;
            let has_loop = smp.type_flags & 0x03 != 0 && smp.loop_length > 0;
            let sample_id = project.add_sample(SampleInfo {
                name: if smp.name.is_empty() { inst.name.clone() } else { smp.name.clone() },
                path: None,
                data: Some(smp.data.clone()),
                loop_start: if has_loop { Some(smp.loop_start as u32) } else { None },
                loop_end: if has_loop { Some(loop_end as u32) } else { None },
                sample_rate: 8363.0,
                bits: if smp.type_flags & 0x10 != 0 { 16 } else { 8 },
                channels: 1,
            });
            // the keymap's ranges of this sample (0-based sample numbers); no keymap entry = the whole range
            let mut low = i32::MAX;
            let mut high = i32::MIN;
            for (key, &v) in inst.keymap.iter().enumerate() {
                if v as usize == si {
                    low = low.min(key as i32);
                    high = high.max(key as i32);
                }
            }
            if low > high {
                low = 0;
                high = 127;
            }
            zones.push(ZoneInfo {
                sample: sample_id,
                root_key: 60 + smp.relative_note as i32,
                low_key: low,
                high_key: high,
                tune: smp.finetune as f32 * (100.0 / 128.0),
                pan: (smp.panning as f32 / 255.0) * 2.0 - 1.0,
                ..Default::default()
            });
            summary.samples += 1;
        }
        if zones.is_empty() {
            continue;
        }
        let instrument = project.add_instrument(InstrumentInfo {
            kind: "sampler".into(),
            name: inst.name.clone(),
            zones,
            preset: None,
            volume_envelope: inst.volume_envelope.clone(),
            panning_envelope: inst.panning_envelope.clone(),
            parameters: Default::default(),
        });
        let channel = project.add_channel(ChannelInfo { name: inst.name.clone(), instrument: Some(instrument), ..Default::default() });
        let volume = inst.samples.iter().map(|s| s.volume).max().unwrap_or(64) as f32 / 64.0;
        project.set_mixer(MixerValue { channel, volume, pan: 0.0 });
        channel_of_instrument.push(channel);
        summary.instruments += 1;
    }

    let track = project.add_track(TrackInfo { name: if xm.title.is_empty() { "Module".into() } else { xm.title.clone() }, ..Default::default() });

    let mut last_instrument: Vec<usize> = vec![0; xm.channels];
    let mut pattern_notes: Vec<Vec<(usize, usize, NoteInfo)>> = vec![Vec::new(); xm.patterns.len()];
    let mut pattern_cuts: Vec<Vec<Vec<usize>>> = vec![vec![Vec::new(); xm.channels]; xm.patterns.len()];

    for (pat, pattern) in xm.patterns.iter().enumerate() {
        for (row, cells) in pattern.iter().enumerate() {
            for (ch, cell) in cells.iter().enumerate() {
                if cell.instrument > 0 {
                    last_instrument[ch] = cell.instrument as usize;
                }
                let instrument = last_instrument[ch];
                let channel = if instrument >= 1 && instrument <= channel_of_instrument.len() {
                    Some(channel_of_instrument[instrument - 1])
                } else {
                    None
                };
                let (velocity, pan) = {
                    let mut v = 0.8f32;
                    let mut p = 0.0f32;
                    if (0x10..=0x50).contains(&cell.volume) {
                        v = (cell.volume - 0x10) as f32 / 64.0;
                    } else if (0xC0..=0xCF).contains(&cell.volume) {
                        p = (cell.volume - 0xC0) as f32 / 7.5 - 1.0;
                    }
                    (v.clamp(0.0, 1.0), p.clamp(-1.0, 1.0))
                };
                if cell.note == 97 || (cell.effect == 0x14) || (cell.effect == 0xE && cell.param >> 4 == 0xC) {
                    pattern_cuts[pat][ch].push(row);
                }
                if (1..=96).contains(&cell.note) {
                    if let Some(channel) = channel {
                        pattern_notes[pat].push((
                            row,
                            ch,
                            NoteInfo { start: row as i64 * ticks_per_row, length: ticks_per_row, key: cell.note as i32 + 11, velocity, pan, channel, ..Default::default() },
                        ));
                        summary.notes += 1;
                    }
                }
                match cell.effect {
                    0x00 => skipped(&mut summary, "arpeggio (0xy)"),
                    0x01 => skipped(&mut summary, "pitch slide up (1xx)"),
                    0x02 => skipped(&mut summary, "pitch slide down (2xx)"),
                    0x03 => skipped(&mut summary, "tone portamento (3xx)"),
                    0x04 => skipped(&mut summary, "vibrato (4xy)"),
                    0x05 => skipped(&mut summary, "tone portamento of 5xy"),
                    0x06 => skipped(&mut summary, "vibrato of 6xy"),
                    0x07 => skipped(&mut summary, "tremolo (7xy)"),
                    0x08 => skipped(&mut summary, "set pan (8xx)"),
                    0x09 => skipped(&mut summary, "sample offset (9xx)"),
                    0x0A => skipped(&mut summary, "volume slide (Axy)"),
                    0x0E => match cell.param >> 4 {
                        0x9 => skipped(&mut summary, "retrigger (E9x)"),
                        0xA | 0xB => skipped(&mut summary, "fine volume slide (EAx / EBx)"),
                        _ => {}
                    },
                    0x10 => skipped(&mut summary, "global volume"),
                    0x11 => skipped(&mut summary, "global volume slide"),
                    0x19 => skipped(&mut summary, "panning slide"),
                    0x1B => skipped(&mut summary, "retrigger (Rxy)"),
                    0x1D => skipped(&mut summary, "tremor (Txy)"),
                    _ => {}
                }
            }
        }
    }

    assign_note_lengths(&mut pattern_notes, &pattern_cuts, rows, ticks_per_row);

    let mut pattern_ids = Vec::new();
    for notes in pattern_notes {
        let mut p = PatternInfo {
            colour: None,
            name: String::new(),
            length_ticks: rows as i64 * ticks_per_row,
            notes: notes.into_iter().map(|(_, _, n)| n).collect(),
        };
        p.sort_notes();
        pattern_ids.push(project.add_pattern(p));
    }

    project.info = SongInfo { title: xm.title.clone(), bpm: xm.bpm as f64, numerator: 4, denominator: 4, ..Default::default() };
    let walk = walk_orders(&xm.orders, xm.pattern_count, xm.channels, rows, ticks_per_row, xm.tempo.max(1), xm.bpm.max(1), |pat, row, ch| {
        let cell = xm.patterns.get(pat).and_then(|p| p.get(row)).and_then(|r| r.get(ch)).copied().unwrap_or_default();
        WalkCell { effect: cell.effect, param: cell.param }
    });
    for (tick, tempo) in &walk.tempo_changes {
        project.add_marker(MarkerInfo {
            tick: *tick,
            name: format!("Tempo {tempo}"),
            action: MarkerAction::Tempo(*tempo as u32 * 1000),
            ..Default::default()
        });
    }
    summary.tempo_changes = walk.tempo_changes.len() as i32;
    summary.seconds = walk.seconds;
    summary.loop_tick = walk.loop_tick;
    summary.played_rows = walk.played_rows;
    if walk.loop_tick >= 0 {
        project.add_marker(MarkerInfo { tick: walk.loop_tick, name: "Loop".into(), action: MarkerAction::Loop, ..Default::default() });
    }
    for (pattern, first_row, rows_played, start) in &walk.segments {
        project.add_clip(ClipInfo {
            kind: ClipKind::Pattern,
            track,
            pattern: Some(pattern_ids[*pattern]),
            channel: None,
            start: *start,
            length: (*rows_played as i64 * ticks_per_row).max(1),
            offset: *first_row as i64 * ticks_per_row,
            offset_fraction: 0.0,
            ..Default::default()
        });
        summary.clips += 1;
    }

    Ok(ImportedModule { project, summary })
}

/// Import a tracker module into the song model.
pub fn import_module(bytes: &[u8]) -> Result<ImportedModule, String> {
    if bytes.starts_with(b"IMPM") {
        return Err("IT modules need libxmp-lite's player, which is not ported (see ModuleImport.cpp)".into());
    }
    if bytes.starts_with(b"Extended Module: ") {
        return import_xm(bytes);
    }
    if bytes.len() > 44 && &bytes[44..48] == b"SCRM" {
        return Err("S3M modules need libxmp-lite's player, which is not ported (see ModuleImport.cpp)".into());
    }

    let m = parse_header(bytes)?;
    let rows_per_beat = 4i32;
    let ticks_per_row = PPQ / rows_per_beat as i64; // 240
    let mut summary = ModuleImportSummary {
        format: if m.soundtracker { "Soundtracker".into() } else { "ProTracker".into() },
        channels: m.channels as i32,
        patterns: m.pattern_count as i32,
        rows_per_beat,
        ..Default::default()
    };
    let mut project = MemoryProject::new();

    // --- samples and their instruments / channels ---
    let mut sample_data_at = m.data_start + m.pattern_count * ROWS_PER_PATTERN * m.channels * 4;
    let mut channel_of_sample: Vec<usize> = vec![0; m.samples.len()];
    for (i, s) in m.samples.iter().enumerate() {
        let end = sample_data_at + s.length_bytes;
        let data = if s.length_bytes > 0 && end <= bytes.len() { Some(bytes[sample_data_at..end].to_vec()) } else { None };
        sample_data_at = end;
        let loop_end = s.loop_start + s.loop_length;
        let has_loop = s.loop_length > 2 && (loop_end as usize) <= s.length_bytes;
        let sample_id = project.add_sample(SampleInfo {
            name: if s.name.is_empty() { format!("Sample {}", i + 1) } else { s.name.clone() },
            path: None,
            data,
            loop_start: if has_loop { Some(s.loop_start) } else { None },
            loop_end: if has_loop { Some(loop_end) } else { None },
            sample_rate: 8363.0,
            bits: 8,
            channels: 1,
        });
        let inst = project.add_instrument(InstrumentInfo {
            name: if s.name.is_empty() { format!("Sample {}", i + 1) } else { s.name.clone() },
            zones: vec![ZoneInfo { sample: sample_id, root_key: 60, tune: s.finetune as f32 * 12.5, ..Default::default() }],
            ..Default::default()
        });
        let ch = project.add_channel(ChannelInfo {
            name: if s.name.is_empty() { format!("Sample {}", i + 1) } else { s.name.clone() },
            instrument: Some(inst),
            ..Default::default()
        });
        channel_of_sample[i] = ch;
        if s.length_bytes > 0 {
            summary.instruments += 1;
            summary.samples += 1;
            project.set_mixer(MixerValue { channel: ch, volume: s.volume as f32 / 64.0, pan: 0.0 });
        }
    }

    let track = project.add_track(TrackInfo { name: if m.title.is_empty() { "Module".into() } else { m.title.clone() }, ..Default::default() });

    // --- pattern cells, notes and per-channel channel-volume / pan state ---
    let mut last_sample: Vec<usize> = vec![0; m.channels];
    let mut channel_pan: Vec<i32> = vec![64; m.channels]; // 0..128
    let mut channel_volume: Vec<i32> = vec![64; m.channels];
    let mut pattern_notes: Vec<Vec<(usize, usize, NoteInfo)>> = vec![Vec::new(); m.pattern_count]; // (row, channel, note)
    let mut pattern_cuts: Vec<Vec<Vec<usize>>> = vec![vec![Vec::new(); m.channels]; m.pattern_count]; // [pattern][channel] rows

    for pat in 0..m.pattern_count {
        for row in 0..ROWS_PER_PATTERN {
            for ch in 0..m.channels {
                let o = m.data_start + (pat * ROWS_PER_PATTERN * m.channels + row * m.channels + ch) * 4;
                if o + 4 > bytes.len() {
                    break;
                }
                let b0 = bytes[o];
                let b1 = bytes[o + 1];
                let b2 = bytes[o + 2];
                let b3 = bytes[o + 3];
                let period = (((b0 & 0x0F) as u16) << 8) | b1 as u16;
                let sample = (b0 & 0xF0) | (b2 >> 4);
                let effect = b2 & 0x0F;
                let param = b3;
                if sample > 0 && (sample as usize) <= m.samples.len() {
                    last_sample[ch] = sample as usize;
                }
                if let Some(key) = key_of_period(period) {
                    let sample_index = last_sample[ch];
                    if sample_index == 0 {
                        continue;
                    }
                    let channel = channel_of_sample[sample_index - 1];
                    let note = NoteInfo {
                        start: (row as i64) * ticks_per_row,
                        length: ticks_per_row,
                        key,
                        velocity: (channel_volume[ch] as f32 / 64.0).clamp(0.0, 1.0),
                        pan: (channel_pan[ch] as f32 - 64.0) / 64.0,
                        channel,
                        ..Default::default()
                    };
                    pattern_notes[pat].push((row, ch, note));
                    summary.notes += 1;
                }
                match effect {
                    0x8 => channel_pan[ch] = param as i32, // later notes take it; the change itself is not automated
                    0xC => channel_volume[ch] = param as i32,
                    0x0 => skipped(&mut summary, "arpeggio (0xy)"),
                    0x1 => skipped(&mut summary, "pitch slide up (1xx)"),
                    0x2 => skipped(&mut summary, "pitch slide down (2xx)"),
                    0x3 => skipped(&mut summary, "tone portamento (3xx)"),
                    0x4 => skipped(&mut summary, "vibrato (4xy)"),
                    0x5 => skipped(&mut summary, "tone portamento of 5xy"),
                    0x6 => skipped(&mut summary, "vibrato of 6xy"),
                    0x7 => skipped(&mut summary, "tremolo (7xy)"),
                    0x9 => skipped(&mut summary, "sample offset (9xx)"),
                    0xA => skipped(&mut summary, "volume slide (Axy)"),
                    0xE => {
                        let sub = param >> 4;
                        if sub == 0xC {
                            pattern_cuts[pat][ch].push(row); // note cut at this row
                        }
                        match sub {
                            0x4 => skipped(&mut summary, "vibrato / tremolo waveform (E4x / E7x)"),
                            0x9 => skipped(&mut summary, "retrigger (E9x)"),
                            0xA | 0xB => skipped(&mut summary, "fine volume slide (EAx / EBx)"),
                            0xF => skipped(&mut summary, "invert loop (EFx)"),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // note lengths: to the channel's next note or note cut inside the pattern, else the pattern's end
    assign_note_lengths(&mut pattern_notes, &pattern_cuts, ROWS_PER_PATTERN, ticks_per_row);

    let mut pattern_ids = Vec::new();
    for notes in pattern_notes {
        let mut p = PatternInfo { name: String::new(), colour: None, length_ticks: ROWS_PER_PATTERN as i64 * ticks_per_row, notes: notes.into_iter().map(|(_, _, n)| n).collect() };
        p.sort_notes();
        pattern_ids.push(project.add_pattern(p));
    }

    // --- the order walk: jumps, breaks, pattern loops and delays, speed and tempo ---
    project.info = SongInfo { title: m.title.clone(), bpm: 125.0, numerator: 4, denominator: 4, ..Default::default() };
    let walk = walk_orders(&m.orders, m.pattern_count, m.channels, ROWS_PER_PATTERN, ticks_per_row, 6, 125, |pat, row, ch| {
        let o = m.data_start + (pat * ROWS_PER_PATTERN * m.channels + row * m.channels + ch) * 4;
        if o + 4 > bytes.len() {
            return WalkCell::default();
        }
        WalkCell { effect: bytes[o + 2] & 0x0F, param: bytes[o + 3] }
    });
    for (tick, tempo) in &walk.tempo_changes {
        project.add_marker(MarkerInfo {
            tick: *tick,
            name: format!("Tempo {tempo}"),
            action: MarkerAction::Tempo(*tempo as u32 * 1000),
            ..Default::default()
        });
    }
    summary.tempo_changes = walk.tempo_changes.len() as i32;
    summary.seconds = walk.seconds;
    summary.loop_tick = walk.loop_tick;
    summary.played_rows = walk.played_rows;
    if walk.loop_tick >= 0 {
        project.add_marker(MarkerInfo { tick: walk.loop_tick, name: "Loop".into(), action: MarkerAction::Loop, ..Default::default() });
    }

    // each played run of rows becomes a pattern clip
    for (pattern, first_row, rows, start) in &walk.segments {
        project.add_clip(ClipInfo {
            kind: ClipKind::Pattern,
            track,
            pattern: Some(pattern_ids[*pattern]),
            channel: None,
            start: *start,
            length: (*rows as i64 * ticks_per_row).max(1),
            offset: *first_row as i64 * ticks_per_row,
            offset_fraction: 0.0,
            ..Default::default()
        });
        summary.clips += 1;
    }

    // the volume automation is what the C++ importer derives from libxmp's per-frame volumes; without the
    // player there is nothing to sample, so no lane is invented.

    Ok(ImportedModule { project, summary })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProjectSource;

    // Builds a one-pattern, 31-sample ProTracker module.
    fn build_mod() -> Vec<u8> {
        let mut b = vec![0u8; 1084];
        b[0..3].copy_from_slice(b"Tst");
        // sample 1: 4 bytes, volume 64, no loop
        let sh = 20;
        b[sh..sh + 4].copy_from_slice(b"Kick");
        b[sh + 22..sh + 24].copy_from_slice(&2u16.to_be_bytes()); // 2 words = 4 bytes
        b[sh + 25] = 64;
        // song length 1, order 0
        b[950] = 1;
        b[952] = 0;
        b[1080..1084].copy_from_slice(b"M.K.");
        // one pattern: row 0 channel 0: sample 1, period 428 (C-3), no effect
        let cell = |sample: u8, period: u16, effect: u8, param: u8| -> [u8; 4] {
            [
                ((sample & 0xF0) | ((period >> 8) as u8 & 0x0F)),
                (period & 0xFF) as u8,
                ((sample & 0x0F) << 4) | (effect & 0x0F),
                param,
            ]
        };
        let mut pattern = vec![0u8; 64 * 4 * 4];
        pattern[0..4].copy_from_slice(&cell(1, 428, 0, 0));
        // row 2: a note cut (EC0) for the same channel
        pattern[2 * 4 * 4..2 * 4 * 4 + 4].copy_from_slice(&cell(0, 0, 0xE, 0xC0));
        b.extend_from_slice(&pattern);
        // sample data
        b.extend_from_slice(&[1, 2, 3, 4]);
        b
    }

    #[test]
    fn parses_a_mod() {
        let bytes = build_mod();
        let out = import_module(&bytes).unwrap();
        let p = &out.project;
        assert_eq!(out.summary.format, "ProTracker");
        assert_eq!(out.summary.channels, 4);
        assert_eq!(out.summary.samples, 1);
        assert_eq!(out.summary.patterns, 1);
        assert_eq!(p.info.title, "Tst");
        assert_eq!(p.info.bpm, 125.0);
        assert_eq!(p.samples.len(), 31); // one per header slot, as FLM/FLP importers keep them
        assert_eq!(p.samples[0].data.as_deref(), Some(&[1, 2, 3, 4][..]));
        assert_eq!(p.instruments[0].zones[0].sample, 0);
        assert_eq!(p.channels[0].instrument, Some(0));
        assert_eq!(p.patterns.len(), 1);
        let notes = &p.patterns[0].notes;
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].key, 60); // C-3: the 25th table entry, 36 + 24
        assert_eq!(notes[0].channel, 0);
        assert_eq!(notes[0].length, 2 * 240); // the cut on row 2
        assert_eq!(p.clips.len(), 1);
        assert_eq!(p.clips[0].start, 0);
        assert_eq!(p.clips[0].length, 64 * 240);
        assert!(out.summary.seconds > 0.0);
    }

    #[test]
    fn order_jump_and_break_make_two_clips() {
        let mut bytes = build_mod();
        // row 0 effect D01 (break to row 1 of the next order) on channel 1
        let o = 1084 + 4;
        bytes[o + 2] = 0x0D;
        bytes[o + 3] = 0x01;
        // a second order entry (the same pattern) and a B00 jump on its row 1 back to the start: the walk loops
        bytes[950] = 2;
        let o2 = 1084 + (1 * 4 + 0) * 4; // pattern 0, row 1, channel 0
        bytes[o2 + 2] = 0x0B;
        bytes[o2 + 3] = 0x00;
        let out = import_module(&bytes).unwrap();
        assert_eq!(out.project.clips.len(), 2);
        assert_eq!(out.project.clips[1].offset, 240); // it starts at row 1
        assert_eq!(out.summary.played_rows, 2); // row 0 then order 1 row 1
        assert_eq!(out.summary.loop_tick, 2 * 240);
    }

    #[test]
    fn extensions() {
        assert!(is_module_file_name("a.MOD"));
        assert!(is_module_file_name("song.xm"));
        assert!(!is_module_file_name("song.wav"));
        assert_eq!(module_extensions(), "mod;xm;s3m;it");
    }

    #[test]
    fn refuses_other_formats_with_a_named_error() {
        let mut xm = b"Extended Module: ".to_vec();
        xm.resize(80, 0);
        assert!(import_module(&xm).unwrap_err().contains("truncated"));
        assert!(import_module(b"IMPM....").unwrap_err().contains("IT"));
        let mut s3m = vec![0u8; 60];
        s3m[44..48].copy_from_slice(b"SCRM");
        assert!(import_module(&s3m).unwrap_err().contains("S3M"));
    }

    fn build_xm() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"Extended Module: ");
        let mut name = [0u8; 20];
        name[..3].copy_from_slice(b"XmT");
        b.extend_from_slice(&name);
        b.push(0x1A);
        let mut tracker = [0u8; 20];
        tracker[..8].copy_from_slice(b"LynxTest");
        b.extend_from_slice(&tracker);
        b.extend_from_slice(&0x0104u16.to_le_bytes());
        b.extend_from_slice(&276u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes()); // song length
        b.extend_from_slice(&0u16.to_le_bytes()); // restart
        b.extend_from_slice(&1u16.to_le_bytes()); // channels
        b.extend_from_slice(&1u16.to_le_bytes()); // patterns
        b.extend_from_slice(&1u16.to_le_bytes()); // instruments
        b.extend_from_slice(&1u16.to_le_bytes()); // flags
        b.extend_from_slice(&6u16.to_le_bytes()); // tempo
        b.extend_from_slice(&125u16.to_le_bytes()); // bpm
        let mut orders = [0u8; 256];
        orders[0] = 0;
        b.extend_from_slice(&orders);

        let rows = 64usize;
        let channels = 1usize;
        let mut packed = Vec::new();
        packed.extend_from_slice(&[49, 1, 0x40, 0, 0]); // C-4, instrument 1, volume column 0x40
        for _ in 1..rows * channels {
            packed.push(0x80);
        }
        b.extend_from_slice(&9u32.to_le_bytes());
        b.push(0);
        b.extend_from_slice(&(rows as u16).to_le_bytes());
        b.extend_from_slice(&(packed.len() as u16).to_le_bytes());
        b.extend_from_slice(&packed);

        let size = 263u32;
        let mut h = vec![0u8; size as usize];
        h[0..4].copy_from_slice(&size.to_le_bytes());
        h[4..8].copy_from_slice(b"Inst");
        h[27..29].copy_from_slice(&1u16.to_le_bytes()); // one sample
        h[29..33].copy_from_slice(&40u32.to_le_bytes()); // sample header size
        h[225] = 1; // one volume envelope point
        h[226] = 1; // one panning envelope point
        h[233] = 1; // volume envelope on
        h[129..131].copy_from_slice(&0u16.to_le_bytes());
        h[131..133].copy_from_slice(&64u16.to_le_bytes());
        h[177..179].copy_from_slice(&0u16.to_le_bytes());
        h[179..181].copy_from_slice(&32u16.to_le_bytes());
        b.extend_from_slice(&h);

        let mut sh = [0u8; 40];
        sh[0..4].copy_from_slice(&4u32.to_le_bytes()); // length
        sh[12] = 64; // volume
        sh[15] = 128; // panning
        sh[18..22].copy_from_slice(b"Snar");
        b.extend_from_slice(&sh);
        b.extend_from_slice(&[1, 2, 0xFF, 0]); // delta-encoded
        b
    }

    #[test]
    fn parses_an_xm() {
        let out = import_module(&build_xm()).unwrap();
        let p = &out.project;
        assert_eq!(out.summary.format, "Fast Tracker II");
        assert_eq!(out.summary.channels, 1);
        assert_eq!(out.summary.instruments, 1);
        assert_eq!(out.summary.samples, 1);
        assert_eq!(out.summary.patterns, 1);
        assert_eq!(p.info.title, "XmT");
        assert_eq!(p.info.bpm, 125.0);
        assert_eq!(p.samples.len(), 1);
        assert_eq!(p.samples[0].data.as_deref(), Some(&[1, 3, 2, 2][..])); // the delta sum
        assert_eq!(p.instruments.len(), 1);
        assert_eq!(p.instruments[0].zones[0].root_key, 60);
        assert_eq!(p.instruments[0].zones[0].low_key, 0);
        assert_eq!(p.instruments[0].zones[0].high_key, 95);
        let env = p.instruments[0].volume_envelope.as_ref().unwrap();
        assert!(env.enabled);
        assert_eq!(env.points, vec![(0, 64)]);
        let pan = p.instruments[0].panning_envelope.as_ref().unwrap();
        assert!(!pan.enabled);
        assert_eq!(pan.points, vec![(0, 32)]);
        assert_eq!(p.patterns.len(), 1);
        let notes = &p.patterns[0].notes;
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].key, 60);
        assert!((notes[0].velocity - 0.75).abs() < 1e-6);
        assert_eq!(notes[0].length, 64 * 240);
        assert_eq!(p.clips.len(), 1);
        assert_eq!(p.clips[0].length, 64 * 240);
    }
}
