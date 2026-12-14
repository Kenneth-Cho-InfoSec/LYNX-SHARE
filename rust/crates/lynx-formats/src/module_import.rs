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
    AutomationLane, AutomationTarget, ChannelInfo, ClipInfo, ClipKind, InstrumentInfo, MarkerAction, MarkerInfo,
    MemoryProject, MixerValue, NoteInfo, ParamValue, PatternInfo, ProjectSink, SampleInfo, SongInfo, TrackInfo,
    ZoneInfo, EnvelopeInfo,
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

// ---- the tick player --------------------------------------------------------------------------------------------
//
// The C++ importer links libxmp-lite's player and samples its pitch and volume on every frame, then writes them as
// the note's pitch curve and the channel's volume automation. Here the effects that move a sounding note are
// applied by this small port of the same laws (effects.c) and written to the boundary as automation lanes on
// `PARAM_PITCH_CENTS` (cents from the note) and `PARAM_VOLUME` (0..1). Trimmed: the tracker-specific quirks, sample
// offset (the boundary's notes have no sample start), retrigger (it needs note splitting) and the envelope
// processing are still only counted in the summary.

/// Automation target id of the player's pitch curve: the channel's pitch in cents from its note.
pub const PARAM_PITCH_CENTS: u32 = 0x100;
/// Automation target id of the player's volume curve: the channel's volume, 0..1.
pub const PARAM_VOLUME: u32 = 0x101;
/// Automation target id of the player's pan curve: −1..1.
pub const PARAM_PAN: u32 = 0x102;
/// Automation target id of the player's retrigger marks: a point marks a tick where the note restarts.
pub const PARAM_RETRIG: u32 = 0x103;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tracker {
    Mod,
    Xm,
    S3m,
    It,
}

/// The per-tracker behaviour flags of libxmp's `QUIRK_*` set that change the player's pitch / volume.
#[derive(Clone, Copy)]
struct Quirks {
    /// ProTracker: 8xx does not set the pan, and vibrato does not run on the first frame.
    protrack: bool,
    /// E1x / E2x and S3M's DxF / DFx are fine slides.
    fine_fx: bool,
    /// Volume slides run on the first frame too.
    vol_all: bool,
    /// Arpeggio remembers its last parameter (S3M / IT).
    arp_memory: bool,
    /// FT2: porta up and down have separate memories, and offset memory only moves on a note.
    ft2_bugs: bool,
    /// Porta and tone-portamento share one memory (IT unless Gxx links).
    unified_slide: bool,
    /// A tone portamento with no note and no direction does nothing (IT).
    ignore_stray_porta: bool,
    /// Vibrato depth is halved, and its waveform is inverted (IT new effects).
    vibrato_half: bool,
    vibrato_inverse: bool,
    /// Vibrato runs on the first frame too.
    vibrato_all: bool,
    /// A portamento resets the instrument envelope (IT Gxx link).
    porta_resets_env: bool,
    /// A retrigger count of 0 means none (S3M / IT).
    s3m_retrig: bool,
    /// A note cut / sample end resets the channel's effect state (S3M / IT).
    reset_channel: bool,
}

impl Quirks {
    fn of(tracker: Tracker) -> Self {
        let mut q = Self {
            protrack: false,
            fine_fx: false,
            vol_all: false,
            arp_memory: false,
            ft2_bugs: false,
            unified_slide: false,
            ignore_stray_porta: false,
            vibrato_half: false,
            vibrato_inverse: false,
            vibrato_all: false,
            porta_resets_env: false,
            s3m_retrig: false,
            reset_channel: false,
        };
        match tracker {
            Tracker::Mod => q.protrack = true,
            Tracker::Xm => q.ft2_bugs = true,
            Tracker::S3m => {
                q.fine_fx = true;
                q.arp_memory = true;
                q.s3m_retrig = true;
                q.reset_channel = true;
            }
            Tracker::It => {
                q.fine_fx = true;
                q.arp_memory = true;
                q.s3m_retrig = true;
                q.reset_channel = true;
                q.unified_slide = true;
                q.ignore_stray_porta = true;
                q.vibrato_half = true;
                q.vibrato_inverse = true;
                q.vibrato_all = true;
            }
        }
        q
    }
}

/// libxmp's LFO (lfo.c): a 64-step table, the waveform selected by the tracker's own semantics.
fn lfo_value(tracker: Tracker, waveform: i32, phase: i32, depth: i32) -> f64 {
    const SINE: [i32; 64] = [
        0, 24, 49, 74, 97, 120, 141, 161, 180, 197, 212, 224, 235, 244, 250, 253, 255, 253, 250, 244, 235, 224, 212, 197, 180,
        161, 141, 120, 97, 74, 49, 24, 0, -24, -49, -74, -97, -120, -141, -161, -180, -197, -212, -224, -235, -244, -250, -253,
        -255, -253, -250, -244, -235, -224, -212, -197, -180, -161, -141, -120, -97, -74, -49, -24,
    ];
    let phase = (phase & 63) as usize;
    let value = match waveform & 3 {
        0 => SINE[phase],
        1 => {
            // The ramp: FT2's is upside down (OpenMPT's VibratoWaveforms.xm).
            let p = if tracker == Tracker::Xm { (phase + 32) & 63 } else { phase };
            ((p as i32) << 3) - 255
        }
        2 => {
            // S3M / IT use a unipolar square for vibrato; MOD / XM are bipolar.
            if matches!(tracker, Tracker::S3m | Tracker::It) {
                if phase < 32 { 255 } else { 0 }
            } else if phase < 32 {
                255
            } else {
                -255
            }
        }
        _ => {
            // random: a deterministic LCG (libxmp seeds its own RNG, so the exact value differs)
            let mut x = (phase as u32).wrapping_mul(1103515245).wrapping_add(12345);
            x ^= x >> 13;
            (x & 511) as i32 - 256
        }
    };
    (value * depth) as f64
}

/// One pattern cell as the player reads it: `key` is a MIDI key, -1 none, -2 note cut, -3 key off.
#[derive(Clone, Copy)]
struct PlayCell {
    key: i16,
    instrument: u8,
    /// Instrument index (0-based) whose envelopes the note plays, when the format has them.
    env_index: usize,
    volume: i32,
    vol_raw: u8,
    effect: u8,
    param: u8,
}

impl Default for PlayCell {
    fn default() -> Self {
        Self { key: -1, instrument: 0, env_index: 0, volume: -1, vol_raw: 0, effect: 0, param: 0 }
    }
}

#[derive(Clone, Copy, Default)]
struct Cmd {
    set_volume: Option<i32>,
    vol_slide: i32,
    /// `Some(0)` is a command that reuses the slide memory; `None` means the row has no slide.
    porta_up: Option<i32>,
    porta_down: Option<i32>,
    tone_porta: Option<i32>,
    fine_porta_up: Option<i32>,
    fine_porta_down: Option<i32>,
    fine_vol: Option<i32>,
    vibrato: Option<(i32, i32)>,
    tremolo: Option<(i32, i32)>,
    vibrato_waveform: Option<i32>,
    tremolo_waveform: Option<i32>,
    arpeggio: Option<(i32, i32)>,
    note_cut: Option<i32>,
    note_delay: Option<i32>,
    retrig: Option<i32>,
    key_off: bool,
}

fn slide_of(param: u8) -> i32 {
    let (hi, lo) = ((param >> 4) as i32, (param & 0x0f) as i32);
    if hi != 0 { hi } else { -lo }
}

fn mod_cmd(effect: u8, param: u8) -> Cmd {
    let mut c = Cmd::default();
    let (hi, lo) = ((param >> 4) as i32, (param & 0x0f) as i32);
    match effect {
        0x00 => {
            if param != 0 {
                c.arpeggio = Some((hi, lo));
            }
        }
        0x01 => c.porta_up = Some(param as i32),
        0x02 => c.porta_down = Some(param as i32),
        0x03 => c.tone_porta = Some(param as i32),
        0x04 => c.vibrato = Some((hi, lo)),
        0x05 => {
            c.tone_porta = Some(param as i32);
            c.vol_slide = slide_of(param);
        }
        0x06 => {
            c.vibrato = Some((hi, lo));
            c.vol_slide = slide_of(param);
        }
        0x07 => c.tremolo = Some((hi, lo)),
        0x0A => c.vol_slide = slide_of(param),
        0x0C => c.set_volume = Some(param as i32),
        0x0E => match hi {
            0x1 => c.fine_porta_up = Some(lo),
            0x2 => c.fine_porta_down = Some(lo),
            0x9 => c.retrig = Some(lo),
            0xA => c.fine_vol = Some(lo),
            0xB => c.fine_vol = Some(-lo),
            0xC => c.note_cut = Some(lo),
            0xD => c.note_delay = Some(lo),
            0x4 => c.vibrato_waveform = Some(lo),
            0x7 => c.tremolo_waveform = Some(lo),
            _ => {}
        },
        0x14 => c.key_off = true, // XM Kxx
        0x1B => c.retrig = Some(lo), // XM Rxy
        _ => {}
    }
    c
}

fn s3m_cmd(effect: u8, param: u8) -> Cmd {
    let mut c = Cmd::default();
    let (hi, lo) = ((param >> 4) as i32, (param & 0x0f) as i32);
    match effect {
        0x04 => {
            // Dxy; with the fine-slide quirk, DxF / DFx are one-shot fine slides.
            if hi == 0x0F && lo != 0 {
                c.fine_vol = Some(-lo);
            } else if lo == 0x0F && hi != 0 {
                c.fine_vol = Some(hi);
            } else {
                c.vol_slide = slide_of(param);
            }
        }
        0x05 => c.porta_down = Some(param as i32),
        0x06 => c.porta_up = Some(param as i32),
        0x07 => c.tone_porta = Some(param as i32),
        0x08 => c.vibrato = Some((hi, lo)),
        0x0A => c.arpeggio = Some((hi, lo)),
        0x0B => {
            c.vibrato = Some((hi, lo));
            c.vol_slide = slide_of(param);
        }
        0x0C => {
            c.tone_porta = Some(param as i32);
            c.vol_slide = slide_of(param);
        }
        0x11 => c.retrig = Some(lo),
        0x12 => c.tremolo = Some((hi, lo)),
        0x13 => match hi {
            0x3 => c.vibrato_waveform = Some(lo),
            0x4 => c.tremolo_waveform = Some(lo),
            0xC => c.note_cut = Some(lo),
            0xD => c.note_delay = Some(lo),
            _ => {}
        },
        0x18 => {}
        0x19 => {}
        _ => {}
    }
    c
}

fn xm_volume_column(c: &mut Cmd, raw: u8) {
    let v = raw as i32;
    match raw {
        0x60..=0x6F => c.vol_slide = -((v - 0x60).max(1)),
        0x70..=0x7F => c.vol_slide = v - 0x70,
        0x80..=0x8F => c.vol_slide = -(v - 0x80),
        0x90..=0x9F => c.vol_slide = v - 0x90,
        0xA0..=0xAF => c.porta_down = Some((v - 0xA0) << 2),
        0xB0..=0xBF => c.porta_up = Some((v - 0xB0) << 2),
        0xC0..=0xCF => {}
        0xD0..=0xDF => c.tone_porta = Some((v - 0xD0) << 2),
        0xE0..=0xEF => c.vibrato = Some((v - 0xE0, 0)),
        0xF0..=0xFF => c.tone_porta = Some(1),
        _ => {}
    }
}

fn it_volume_column(c: &mut Cmd, raw: u8) {
    let v = raw as i32;
    match raw {
        65..=74 => c.vol_slide = v - 65,
        75..=84 => c.vol_slide = -(v - 75),
        85..=94 => c.vol_slide = v - 85,
        95..=104 => c.vol_slide = -(v - 95),
        105..=114 => c.porta_down = Some((v - 105) << 2),
        115..=124 => c.porta_up = Some((v - 115) << 2),
        193..=202 => c.tone_porta = Some(v - 193),
        203..=212 => c.vibrato = Some((v - 203, 0)),
        _ => {}
    }
}

fn period_of_key(key: i32) -> f64 {
    1712.0 * 2f64.powf(-(key as f64 - 36.0) / 12.0)
}

fn mod_play(period: u16, sample: u8, effect: u8, param: u8) -> PlayCell {
    PlayCell {
        key: key_of_period(period).map(|k| k as i16).unwrap_or(-1),
        instrument: sample,
        effect,
        param,
        ..Default::default()
    }
}

fn xm_play(cell: &XmCell) -> PlayCell {
    PlayCell {
        key: match cell.note {
            0 => -1,
            97 => -3,
            n => n as i16 + 11,
        },
        instrument: cell.instrument,
        env_index: (cell.instrument as usize).saturating_sub(1),
        volume: if (0x10..=0x50).contains(&cell.volume) { (cell.volume - 0x10) as i32 } else { -1 },
        vol_raw: cell.volume,
        effect: cell.effect,
        param: cell.param,
    }
}

fn s3m_play(cell: &S3mCell) -> PlayCell {
    PlayCell {
        key: match cell.note {
            -1 => -1,
            254 => -2,
            n => (12 + 12 * ((n as i32) >> 4) + ((n as i32) & 0x0f)) as i16,
        },
        instrument: cell.instrument,
        volume: if cell.volume > 0 { cell.volume as i32 } else { -1 },
        effect: cell.effect,
        param: cell.param,
        ..Default::default()
    }
}

fn it_play(cell: &ItCell) -> PlayCell {
    PlayCell {
        key: match cell.note {
            0 => -1,
            254 => -2,
            255 => -3,
            n => n + 11,
        },
        instrument: cell.instrument,
        env_index: (cell.instrument as usize).saturating_sub(1),
        volume: if (1..=64).contains(&cell.volume) { cell.volume as i32 } else { -1 },
        vol_raw: cell.volume,
        effect: cell.effect,
        param: cell.param,
    }
}

struct Voice {
    base: f64,
    period: f64,
    target: Option<f64>,
    volume: f64,
    vibrato_pos: i32,
    vibrato_speed: i32,
    vibrato_depth: i32,
    vibrato_waveform: i32,
    tremolo_pos: i32,
    tremolo_speed: i32,
    tremolo_depth: i32,
    tremolo_waveform: i32,
    arp_memory: Option<(i32, i32)>,
    instrument: usize,
    env_index: usize,
    elapsed: i64,
    /// Seconds the note has played, for the sample-end emulation (summed per tick, so tempo changes count).
    elapsed_seconds: f64,
    key: i32,
    key_off: bool,
    /// Slide memories: the shared one, FT2's separate up/down, and tone-portamento's own.
    slide_memory: i32,
    porta_up_memory: i32,
    porta_down_memory: i32,
    tone_memory: i32,
    active: bool,
    pending: Option<i16>,
    delay: i32,
}

impl Voice {
    fn new() -> Self {
        Self {
            base: 1712.0,
            period: 1712.0,
            target: None,
            volume: 64.0,
            vibrato_pos: 0,
            vibrato_speed: 0,
            vibrato_depth: 0,
            vibrato_waveform: 0,
            tremolo_pos: 0,
            tremolo_speed: 0,
            tremolo_depth: 0,
            tremolo_waveform: 0,
            arp_memory: None,
            instrument: 0,
            env_index: 0,
            elapsed: 0,
            elapsed_seconds: 0.0,
            key: 60,
            key_off: false,
            slide_memory: 0,
            porta_up_memory: 0,
            porta_down_memory: 0,
            tone_memory: 0,
            active: false,
            pending: None,
            delay: 0,
        }
    }
}

/// Clears a channel's effect state, as a sample end does on S3M / IT.
fn reset_voice(v: &mut Voice) {
    v.vibrato_depth = 0;
    v.tremolo_depth = 0;
    v.target = None;
    v.slide_memory = 0;
    v.tone_memory = 0;
}

/// The value of a tracker envelope at `elapsed` ticks (sustain held until key-off, loop wrapped).
fn envelope_value(env: &EnvelopeInfo, elapsed: i64, key_off: bool) -> i32 {
    let points = &env.points;
    if points.is_empty() {
        return 64;
    }
    let mut e = elapsed.max(0);
    if !key_off && env.sustain >= 0 && (env.sustain as usize) < points.len() {
        let sustain = points[env.sustain as usize].0 as i64;
        if e >= sustain {
            return points[env.sustain as usize].1;
        }
    }
    let loop_start = env.loop_start.max(0) as usize;
    let loop_end = env.loop_end.max(0) as usize;
    if !key_off && loop_end > loop_start && loop_end < points.len() {
        let from = points[loop_start].0 as i64;
        let to = points[loop_end].0 as i64;
        if to > from && e > to {
            e = from + (e - from) % (to - from);
        }
    }
    if e <= points[0].0 as i64 {
        return points[0].1;
    }
    for w in points.windows(2) {
        let (t0, v0) = (w[0].0 as i64, w[0].1);
        let (t1, v1) = (w[1].0 as i64, w[1].1);
        if e < t1 {
            if t1 == t0 {
                return v1;
            }
            let f = (e - t0) as f64 / (t1 - t0) as f64;
            return (v0 as f64 + (v1 - v0) as f64 * f).round() as i32;
        }
    }
    points.last().unwrap().1
}

/// Applies the tracker effects to each sounding channel and collects its pitch / volume curve.
struct Player {
    tracker: Tracker,
    quirks: Quirks,
    voices: Vec<Voice>,
    pitch: Vec<Vec<(i64, f32)>>,
    volume: Vec<Vec<(i64, f32)>>,
    pan: Vec<Vec<(i64, f32)>>,
    retrig: Vec<Vec<(i64, f32)>>,
    volume_envelopes: Vec<Option<EnvelopeInfo>>,
    pan_envelopes: Vec<Option<EnvelopeInfo>>,
    /// Per instrument / sample (index 0 = number 1): frames, rate at key 60, and whether it loops.
    sample_frames: Vec<usize>,
    sample_rates: Vec<f64>,
    sample_loops: Vec<bool>,
}

impl Player {
    fn new(tracker: Tracker, channels: usize) -> Self {
        let channels = channels.max(1);
        Self {
            tracker,
            quirks: Quirks::of(tracker),
            voices: (0..channels).map(|_| Voice::new()).collect(),
            pitch: vec![Vec::new(); channels],
            volume: vec![Vec::new(); channels],
            pan: vec![Vec::new(); channels],
            retrig: vec![Vec::new(); channels],
            volume_envelopes: Vec::new(),
            pan_envelopes: Vec::new(),
            sample_frames: Vec::new(),
            sample_rates: Vec::new(),
            sample_loops: Vec::new(),
        }
    }

    /// The instruments' envelopes, by instrument index (XM / IT).
    fn set_envelopes(&mut self, volume: Vec<Option<EnvelopeInfo>>, pan: Vec<Option<EnvelopeInfo>>) {
        self.volume_envelopes = volume;
        self.pan_envelopes = pan;
    }

    /// The samples' lengths and rates, by instrument / sample number minus one, for the sample-end emulation.
    fn set_samples(&mut self, frames: Vec<usize>, rates: Vec<f64>, loops: Vec<bool>) {
        self.sample_frames = frames;
        self.sample_rates = rates;
        self.sample_loops = loops;
    }

    fn decode(&self, cell: &PlayCell) -> Cmd {
        let mut c = match self.tracker {
            Tracker::Mod | Tracker::Xm => mod_cmd(cell.effect, cell.param),
            Tracker::S3m | Tracker::It => s3m_cmd(cell.effect, cell.param),
        };
        if cell.volume >= 0 {
            c.set_volume = Some(cell.volume);
        }
        match self.tracker {
            Tracker::Xm => xm_volume_column(&mut c, cell.vol_raw),
            Tracker::It => it_volume_column(&mut c, cell.vol_raw),
            _ => {}
        }
        c
    }

    fn row(&mut self, tick: i64, speed: i32, tempo: i32, cell: &mut dyn FnMut(usize) -> PlayCell) {
        let speed = speed.max(1);
        let sub = 240.0 / speed as f64;
        let quirks = self.quirks;
        let tracker = self.tracker;
        for ch in 0..self.voices.len() {
            let c = cell(ch);
            let cmd = self.decode(&c);
            if c.instrument > 0 {
                self.voices[ch].instrument = c.instrument as usize;
                self.voices[ch].env_index = c.env_index;
            }
            // A note with a tone-portamento effect slides the old note instead of starting a new one.
            if c.key >= 0 && cmd.tone_porta.is_some() && self.voices[ch].active {
                let target = period_of_key(c.key as i32);
                self.voices[ch].target = Some(target);
                self.voices[ch].key = c.key as i32;
                if quirks.porta_resets_env {
                    self.voices[ch].elapsed = 0;
                }
            } else if c.key >= 0 {
                let v = &mut self.voices[ch];
                v.base = period_of_key(c.key as i32);
                v.period = v.base;
                v.target = None;
                v.active = true;
                v.elapsed = 0;
                v.elapsed_seconds = 0.0;
                v.key = c.key as i32;
                v.key_off = false;
                v.delay = cmd.note_delay.unwrap_or(0);
                v.pending = if v.delay > 0 { Some(c.key) } else { None };
            } else if c.key == -3 {
                let has_envelope = self.volume_envelopes.get(self.voices[ch].env_index).and_then(|e| e.as_ref()).map(|e| e.enabled).unwrap_or(false);
                self.voices[ch].key_off = true;
                if !has_envelope {
                    self.voices[ch].active = false;
                }
            } else if c.key == -2 {
                self.voices[ch].active = false;
            }
            {
                let v = &mut self.voices[ch];
                if let Some((sp, dep)) = cmd.vibrato {
                    if sp != 0 { v.vibrato_speed = sp; }
                    if dep != 0 { v.vibrato_depth = dep; }
                }
                if let Some((sp, dep)) = cmd.tremolo {
                    if sp != 0 { v.tremolo_speed = sp; }
                    if dep != 0 { v.tremolo_depth = dep; }
                }
                if let Some(w) = cmd.vibrato_waveform {
                    v.vibrato_waveform = w & 3;
                }
                if let Some(w) = cmd.tremolo_waveform {
                    v.tremolo_waveform = w & 3;
                }
            }
            // Slide memory: IT shares tone-portamento with up/down (unified), FT2 keeps up and down apart.
            let mut slide_up = 0;
            let mut slide_down = 0;
            let mut slide_tone = 0;
            {
                let v = &mut self.voices[ch];
                if let Some(p) = cmd.porta_up {
                    if quirks.ft2_bugs {
                        if p != 0 { v.porta_up_memory = p; }
                        slide_up = if p != 0 { p } else { v.porta_up_memory };
                    } else {
                        if p != 0 { v.slide_memory = p; }
                        slide_up = if p != 0 { p } else { v.slide_memory };
                    }
                }
                if let Some(p) = cmd.porta_down {
                    if quirks.ft2_bugs {
                        if p != 0 { v.porta_down_memory = p; }
                        slide_down = if p != 0 { p } else { v.porta_down_memory };
                    } else {
                        if p != 0 { v.slide_memory = p; }
                        slide_down = if p != 0 { p } else { v.slide_memory };
                    }
                }
                if let Some(p) = cmd.tone_porta {
                    if quirks.unified_slide {
                        if p != 0 { v.slide_memory = p; }
                        slide_tone = if p != 0 { p } else { v.slide_memory };
                    } else {
                        if p != 0 { v.tone_memory = p; }
                        slide_tone = if p != 0 { p } else { v.tone_memory };
                    }
                }
            }
            for t in 0..speed {
                let at = tick + (t as f64 * sub).round() as i64;
                if let Some(k) = self.voices[ch].pending {
                    if t == self.voices[ch].delay {
                        let v = &mut self.voices[ch];
                        v.pending = None;
                        v.base = period_of_key(k as i32);
                        v.period = v.base;
                        v.target = None;
                        v.active = true;
                        v.elapsed = 0;
                        v.elapsed_seconds = 0.0;
                        v.key = k as i32;
                        v.key_off = false;
                    }
                }
                if cmd.note_cut == Some(t) {
                    self.voices[ch].active = false;
                    if quirks.reset_channel {
                        // S3M / IT reset the channel at a sample end: the effect state goes too.
                        reset_voice(&mut self.voices[ch]);
                    }
                }
                if let Some(r) = cmd.retrig {
                    if !(quirks.s3m_retrig && r == 0) {
                        let r = r.max(1);
                        if t > 0 && t % r == 0 {
                            push_point(&mut self.retrig[ch], at, 1.0);
                            self.voices[ch].elapsed = 0;
                            self.voices[ch].elapsed_seconds = 0.0;
                        }
                    }
                }
                if let Some(vol) = cmd.set_volume {
                    self.voices[ch].volume = vol as f64;
                }
                if cmd.vol_slide != 0 && (t > 0 || quirks.vol_all) {
                    self.voices[ch].volume = (self.voices[ch].volume + cmd.vol_slide as f64).clamp(0.0, 64.0);
                }
                if t == 0 {
                    if let Some(f) = cmd.fine_vol {
                        self.voices[ch].volume = (self.voices[ch].volume + f as f64).clamp(0.0, 64.0);
                    }
                }
                let mut period = self.voices[ch].period;
                if slide_up > 0 {
                    period -= slide_up as f64;
                }
                if slide_down > 0 {
                    period += slide_down as f64;
                }
                if t == 0 {
                    if let Some(f) = cmd.fine_porta_up {
                        period -= f as f64;
                    }
                    if let Some(f) = cmd.fine_porta_down {
                        period += f as f64;
                    }
                }
                if slide_tone > 0 {
                    if let Some(target) = self.voices[ch].target {
                        let step = slide_tone as f64;
                        period = if period < target { (period + step).min(target) } else { (period - step).max(target) };
                    }
                }
                period = period.clamp(50.0, 4000.0);
                self.voices[ch].period = period;

                let mut vibrato = 0.0;
                {
                    let v = &mut self.voices[ch];
                    if v.vibrato_depth > 0 {
                        let first = t == 0;
                        if !first || !quirks.protrack {
                            let shift = if quirks.vibrato_half { 10 } else { 9 };
                            let vib = lfo_value(tracker, v.vibrato_waveform, v.vibrato_pos, v.vibrato_depth) / (1 << shift) as f64;
                            if quirks.vibrato_inverse {
                                vibrato -= vib;
                            } else {
                                vibrato += vib;
                            }
                        }
                        if !first || quirks.vibrato_all {
                            v.vibrato_pos = (v.vibrato_pos + v.vibrato_speed) & 63;
                        }
                    }
                }
                let mut tremolo = 0.0;
                {
                    let v = &mut self.voices[ch];
                    if v.tremolo_depth > 0 {
                        tremolo = lfo_value(tracker, v.tremolo_waveform, v.tremolo_pos, v.tremolo_depth) / 64.0;
                        v.tremolo_pos = (v.tremolo_pos + v.tremolo_speed) & 63;
                    }
                }
                let arp = match cmd.arpeggio {
                    Some((0, 0)) if quirks.arp_memory => self.voices[ch].arp_memory.unwrap_or((0, 0)),
                    Some(p) => {
                        self.voices[ch].arp_memory = Some(p);
                        p
                    }
                    None => (0, 0),
                };
                let arp = if cmd.arpeggio.is_some() { [0, arp.0, arp.1][(t as usize) % 3] } else { 0 };
                let effective = (period / 2f64.powf(arp as f64 / 12.0)) + vibrato;
                let pitch = 1200.0 * (self.voices[ch].base / effective).log2();
                // Sample-end emulation: a non-looping sample stops sounding when its data runs out.
                if self.voices[ch].active {
                    let index = self.voices[ch].instrument.saturating_sub(1);
                    let frames = self.sample_frames.get(index).copied().unwrap_or(0);
                    let looped = self.sample_loops.get(index).copied().unwrap_or(false);
                    if frames > 0 && !looped {
                        let rate = self.sample_rates.get(index).copied().unwrap_or(8363.0)
                            * 2f64.powf((self.voices[ch].key - 60) as f64 / 12.0);
                        if self.voices[ch].elapsed_seconds * rate >= frames as f64 {
                            self.voices[ch].active = false;
                            if quirks.reset_channel {
                                reset_voice(&mut self.voices[ch]);
                            }
                        }
                    }
                }
                let active = self.voices[ch].active;
                let elapsed = self.voices[ch].elapsed;
                let key_off = self.voices[ch].key_off;
                let env_index = self.voices[ch].env_index;
                let env_value = self
                    .volume_envelopes
                    .get(env_index)
                    .and_then(|e| e.as_ref())
                    .map(|e| if e.enabled { envelope_value(e, elapsed, key_off) } else { 64 })
                    .unwrap_or(64);
                let pan_value = self
                    .pan_envelopes
                    .get(env_index)
                    .and_then(|e| e.as_ref())
                    .filter(|e| e.enabled)
                    .map(|e| envelope_value(e, elapsed, key_off));
                let volume = if active { (self.voices[ch].volume + tremolo).clamp(0.0, 64.0) * env_value as f64 / 64.0 } else { 0.0 };
                push_point(&mut self.pitch[ch], at, pitch as f32);
                push_point(&mut self.volume[ch], at, (volume / 64.0) as f32);
                if let Some(pv) = pan_value {
                    push_point(&mut self.pan[ch], at, (pv as f32 / 64.0) * 2.0 - 1.0);
                }
                if self.voices[ch].active {
                    self.voices[ch].elapsed += 1;
                    self.voices[ch].elapsed_seconds += 2.5 / tempo.max(1) as f64;
                }
            }
        }
    }

    /// Writes the curves that actually change as automation lanes on their channels.
    fn into_lanes<S: ProjectSink>(self, mut channel_of: impl FnMut(usize) -> usize, sink: &mut S) {
        for ch in 0..self.voices.len() {
            let channel = channel_of(self.voices[ch].instrument);
            for (param, name, points) in [
                (PARAM_PITCH_CENTS, "Pitch", &self.pitch[ch]),
                (PARAM_VOLUME, "Volume", &self.volume[ch]),
                (PARAM_PAN, "Pan", &self.pan[ch]),
                (PARAM_RETRIG, "Retrigger", &self.retrig[ch]),
            ] {
                let changed = points.windows(2).any(|w| (w[1].1 - w[0].1).abs() > 1e-3);
                // A constant but non-default value (a fine slide at the note's start) is kept too.
                let non_default = match param {
                    PARAM_VOLUME => points.first().map(|p| (p.1 - 1.0).abs() > 1e-3).unwrap_or(false),
                    PARAM_RETRIG => !points.is_empty(),
                    _ => points.first().map(|p| p.1.abs() > 1e-3).unwrap_or(false),
                };
                let keep = changed || non_default;
                if keep {
                    sink.add_automation(AutomationLane {
                        channel,
                        name: name.to_string(),
                        target: AutomationTarget::ChannelParam { channel, param },
                        muted: false,
                        points: points.clone(),
                    });
                }
            }
        }
    }
}

fn push_point(points: &mut Vec<(i64, f32)>, tick: i64, value: f32) {
    match points.last_mut() {
        Some(last) if last.0 == tick => last.1 = value,
        _ => points.push((tick, value)),
    }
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

/// Which tracker's effect numbering the walk reads. MOD and XM share one; S3M and IT have their own.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WalkStyle {
    Mod,
    S3m,
    It,
}

/// The order walk shared by the MOD, XM, S3M and IT loaders: jumps, breaks, pattern loops and delays, speed and tempo.
fn walk_orders(
    orders: &[u8],
    pattern_count: usize,
    channels: usize,
    rows_per_pattern: usize,
    ticks_per_row: i64,
    initial_speed: i32,
    initial_tempo: i32,
    style: WalkStyle,
    mut on_row: impl FnMut(usize, usize, i64, i32, i32),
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
        let row_tick = tick;

        on_row(pattern, row, tick, speed.max(1), tempo);
        let row_seconds = 2.5 * speed as f64 / tempo as f64;
        seconds += row_seconds;
        tick += ticks_per_row;
        played_rows += 1;
        steps += 1;

        let mut jump: Option<usize> = None;
        let mut break_row: Option<usize> = None;
        let mut pattern_delay = 0usize;
        let mut row_delay = 0i64;
        for ch in 0..channels {
            let cell = cell_at(pattern, row, ch);
            let effect = cell.effect;
            let param = cell.param;
            match style {
                WalkStyle::Mod => match effect {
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
                            tempo_changes.push((row_tick, tempo));
                        }
                    }
                    _ => {}
                },
                WalkStyle::S3m => match effect {
                    0x01 => {
                        if param != 0 {
                            speed = param as i32;
                        }
                    }
                    0x02 => jump = Some(param as usize),
                    0x03 => break_row = Some(((param >> 4) * 10 + (param & 0x0F)) as usize),
                    0x14 => {
                        if param >= 0x20 {
                            tempo = param as i32;
                            tempo_changes.push((row_tick, tempo));
                        }
                    }
                    0x13 => {
                        let sub = param >> 4;
                        let x = (param & 0x0F) as i32;
                        match sub {
                            0xB => {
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
                    _ => {}
                },
                WalkStyle::It => match effect {
                    0x01 => {
                        if param != 0 {
                            speed = param as i32;
                        }
                    }
                    0x02 => jump = Some(param as usize),
                    0x03 => break_row = Some(param as usize),
                    0x14 => {
                        // T0x / T1x slide the tempo; only Txx (xx >= 0x20) sets it.
                        if (param >> 4) >= 2 && param >= 0x20 {
                            tempo = param as i32;
                            tempo_changes.push((row_tick, tempo));
                        }
                    }
                    0x13 => {
                        let sub = param >> 4;
                        let x = (param & 0x0F) as i32;
                        match sub {
                            0xB => {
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
                            0x6 => pattern_delay = x as usize,
                            0xE => row_delay = x as i64,
                            _ => {}
                        }
                    }
                    _ => {}
                },
            }
        }
        if pattern_delay > 0 {
            seconds += row_seconds * pattern_delay as f64;
            tick += ticks_per_row * pattern_delay as i64;
        }
        if row_delay > 0 {
            seconds += row_seconds / speed as f64 * row_delay as f64;
            tick += row_delay;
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
    let mut offset_memory: Vec<u32> = vec![0; xm.channels];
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
                if cell.effect == 0x09 && cell.param != 0 {
                    offset_memory[ch] = cell.param as u32;
                }
                if (1..=96).contains(&cell.note) {
                    if let Some(channel) = channel {
                        pattern_notes[pat].push((
                            row,
                            ch,
                            NoteInfo {
                                start: row as i64 * ticks_per_row,
                                length: ticks_per_row,
                                key: cell.note as i32 + 11,
                                velocity,
                                pan,
                                sample_offset: offset_memory[ch] as i64 * 256,
                                channel,
                                ..Default::default()
                            },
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
    let mut player = Player::new(Tracker::Xm, xm.channels);
    player.set_samples(
        xm.instruments.iter().map(|i| i.samples.iter().find(|s| s.length > 0).map(|s| s.length).unwrap_or(0)).collect(),
        vec![8363.0; xm.instruments.len()],
        xm.instruments
            .iter()
            .map(|i| i.samples.iter().find(|s| s.length > 0).map(|s| s.type_flags & 0x03 != 0 && s.loop_length > 0).unwrap_or(false))
            .collect(),
    );
    player.set_envelopes(
        xm.instruments.iter().map(|i| i.volume_envelope.clone()).collect(),
        xm.instruments.iter().map(|i| i.panning_envelope.clone()).collect(),
    );
    let walk = walk_orders(&xm.orders, xm.pattern_count, xm.channels, rows, ticks_per_row, xm.tempo.max(1), xm.bpm.max(1), WalkStyle::Mod, |pat, row, tick, speed, tempo| {
        player.row(tick, speed, tempo, &mut |ch| {
            xm.patterns.get(pat).and_then(|p| p.get(row)).and_then(|r| r.get(ch)).map(xm_play).unwrap_or_default()
        });
    }, |pat, row, ch| {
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
    player.into_lanes(|inst| channel_of_instrument.get(inst.saturating_sub(1)).copied().unwrap_or(0), &mut project);

    Ok(ImportedModule { project, summary })
}

// ---- S3M (Scream Tracker 3) -------------------------------------------------------------------------------------

fn field_text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim_end().to_string()
}

fn le16(b: &[u8], at: usize) -> Result<usize, String> {
    if at + 2 > b.len() {
        return Err("file truncated".into());
    }
    Ok(u16::from_le_bytes([b[at], b[at + 1]]) as usize)
}

fn le32(b: &[u8], at: usize) -> Result<usize, String> {
    if at + 4 > b.len() {
        return Err("file truncated".into());
    }
    Ok(u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize)
}

fn le32_at(b: &[u8], at: usize) -> u32 {
    if at + 4 > b.len() {
        return 0;
    }
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// libxmp's C4 speed to note offset and finetune (1/128 semitone), as period.c does.
fn c2spd_to_note(c2spd: i32) -> (i32, i32) {
    if c2spd <= 0 {
        return (0, 0);
    }
    let c = (1536.0 * (c2spd as f64 / 8363.0).ln() / std::f64::consts::LN_2) as i32;
    (c / 128, c % 128)
}

#[derive(Clone, Copy)]
struct S3mCell {
    /// -1 none, 0xfe key off, else the packed note byte.
    note: i16,
    instrument: u8,
    volume: u8,
    effect: u8,
    param: u8,
}

impl Default for S3mCell {
    fn default() -> Self {
        Self { note: -1, instrument: 0, volume: 0, effect: 0, param: 0 }
    }
}

struct S3mSample {
    name: String,
    length: usize,
    loop_start: usize,
    loop_end: usize,
    volume: u8,
    flags: u8,
    c2spd: u16,
    packed: bool,
    data: Option<Vec<u8>>,
}

fn empty_s3m_sample() -> S3mSample {
    S3mSample { name: String::new(), length: 0, loop_start: 0, loop_end: 0, volume: 0, flags: 0, c2spd: 8363, packed: false, data: None }
}

struct S3mFile {
    title: String,
    orders: Vec<u8>,
    channels: usize,
    pattern_count: usize,
    speed: i32,
    tempo: i32,
    channel_pan: Vec<i32>,
    patterns: Vec<Vec<Vec<S3mCell>>>,
    samples: Vec<S3mSample>,
}

fn parse_s3m(bytes: &[u8]) -> Result<S3mFile, String> {
    if bytes.len() < 96 || &bytes[44..48] != b"SCRM" {
        return Err("not a S3M module".into());
    }
    let ordnum = le16(bytes, 32)?;
    let insnum = le16(bytes, 34)?;
    let patnum = le16(bytes, 36)?;
    let ffi = le16(bytes, 42)?;
    if (ffi != 1 && ffi != 2) || ordnum > 255 || insnum > 255 || patnum > 255 {
        return Err("invalid S3M header".into());
    }
    let speed = (bytes[49] as i32).max(1);
    let tempo = (bytes[50] as i32).max(32);
    let mv = bytes[51];
    let dp = bytes[53];
    let stereo = if ffi == 1 { mv & 0x10 != 0 } else { mv & 0x80 != 0 };

    // The channel settings (0xff = unused) give the channel count and the default stereo layout.
    let mut channels = 0usize;
    let mut channel_pan = vec![128i32; 32];
    for i in 0..32 {
        let setting = bytes[64 + i];
        if setting == 0xff {
            continue;
        }
        channels = i + 1;
        let x = (setting & 0x1f) as usize;
        channel_pan[i] = if stereo && x < 0x10 {
            if x < 8 { 0x30 } else { 0xc0 }
        } else {
            0x80
        };
    }
    if channels == 0 {
        return Err("S3M module has no channels".into());
    }

    let mut pos = 96;
    if pos + ordnum > bytes.len() {
        return Err("S3M file truncated".into());
    }
    let orders = bytes[pos..pos + ordnum].to_vec();
    pos += ordnum;
    let mut ins_pp = Vec::with_capacity(insnum);
    for _ in 0..insnum {
        ins_pp.push(le16(bytes, pos)?);
        pos += 2;
    }
    let mut pat_pp = Vec::with_capacity(patnum);
    for _ in 0..patnum {
        pat_pp.push(le16(bytes, pos)?);
        pos += 2;
    }
    if dp == 0xfc {
        for i in 0..32 {
            if pos >= bytes.len() {
                break;
            }
            let x = bytes[pos];
            pos += 1;
            if x & 0x20 != 0 {
                channel_pan[i] = (((x as i32) << 4) & 0xff).min(255);
            }
        }
    }

    // Packed patterns. A row ends at a 0 byte; 0x1f masks the channel, 0x20/0x40/0x80 add fields.
    let mut patterns = vec![vec![vec![S3mCell::default(); channels]; ROWS_PER_PATTERN]; patnum];
    for (i, &pp) in pat_pp.iter().enumerate() {
        if pp == 0 {
            continue;
        }
        let start = pp * 16;
        if start + 2 > bytes.len() {
            continue;
        }
        let declared = le16(bytes, start)?;
        let end = (start + declared).min(bytes.len());
        let mut at = start + 2;
        let mut row = 0usize;
        while row < ROWS_PER_PATTERN && at < end {
            let b = bytes[at];
            at += 1;
            if b == 0 {
                row += 1;
                continue;
            }
            let c = (b & 0x1f) as usize;
            let mut cell = if c < channels { patterns[i][row][c] } else { S3mCell::default() };
            if b & 0x20 != 0 {
                if at + 1 >= end {
                    break;
                }
                let n = bytes[at];
                cell.instrument = bytes[at + 1];
                cell.note = match n {
                    255 => -1,
                    254 => 254,
                    _ => n as i16,
                };
                at += 2;
            }
            if b & 0x40 != 0 {
                if at >= end {
                    break;
                }
                cell.volume = bytes[at];
                at += 1;
            }
            if b & 0x80 != 0 {
                if at + 1 >= end {
                    break;
                }
                cell.effect = bytes[at];
                cell.param = bytes[at + 1];
                at += 2;
            }
            if c < channels {
                patterns[i][row][c] = cell;
            }
        }
    }

    // Instrument / sample headers; the sample data is at memseg * 16.
    let mut samples = Vec::with_capacity(insnum);
    for &pp in &ins_pp {
        if pp == 0 {
            samples.push(empty_s3m_sample());
            continue;
        }
        let off = pp * 16;
        if off + 80 > bytes.len() {
            samples.push(empty_s3m_sample());
            continue;
        }
        let h = &bytes[off..off + 80];
        let name = field_text(&h[48..76]);
        if h[0] >= 2 {
            // An OPL2 FM instrument: its registers are not a sample.
            samples.push(S3mSample { name, length: 0, loop_start: 0, loop_end: 0, volume: h[28], flags: 0, c2spd: 8363, packed: false, data: None });
            continue;
        }
        let length = le32_at(h, 16) as usize;
        let loop_start = le32_at(h, 20) as usize;
        let loop_end = le32_at(h, 24) as usize;
        let volume = h[28];
        let pack = h[30];
        let flags = h[31];
        let c2spd = u16::from_le_bytes([h[32], h[33]]);
        let memseg = ((h[13] as u32) << 16) | (u16::from_le_bytes([h[14], h[15]]) as u32);
        let bytes_per = length * if flags & 4 != 0 { 2 } else { 1 } * if flags & 2 != 0 { 2 } else { 1 };
        let data_at = memseg as usize * 16;
        let data = if pack == 4 || length == 0 {
            None
        } else if data_at + bytes_per <= bytes.len() {
            Some(bytes[data_at..data_at + bytes_per].to_vec())
        } else {
            None
        };
        samples.push(S3mSample { name, length, loop_start, loop_end, volume, flags, c2spd, packed: pack == 4, data });
    }

    Ok(S3mFile { title: field_text(&bytes[0..28]), orders, channels, pattern_count: patnum, speed, tempo, channel_pan, patterns, samples })
}

fn classify_s3m(summary: &mut ModuleImportSummary, effect: u8, param: u8) {
    match effect {
        0x04 => skipped(summary, "volume slide (Axy)"),
        0x05 => skipped(summary, "pitch slide down (2xx)"),
        0x06 => skipped(summary, "pitch slide up (1xx)"),
        0x07 => skipped(summary, "tone portamento (3xx): the sounding note slides on"),
        0x08 => skipped(summary, "vibrato (4xy)"),
        0x09 => skipped(summary, "tremor (Txy)"),
        0x0A => skipped(summary, "arpeggio (0xy)"),
        0x0B => skipped(summary, "vibrato of 6xy (its volume slide as volume automation)"),
        0x0C => skipped(summary, "tone portamento of 5xy (its volume slide as volume automation)"),
        0x0F => skipped(summary, "sample offset (9xx)"),
        0x11 => skipped(summary, "retrigger (Rxy)"),
        0x12 => skipped(summary, "tremolo (7xy)"),
        0x13 => match param >> 4 {
            0x1 => skipped(summary, "glissando (E3x)"),
            0x2 => skipped(summary, "set finetune (E5x)"),
            0xF => skipped(summary, "extended effect"),
            _ => {}
        },
        0x15 => skipped(summary, "vibrato (4xy)"),
        0x16 => skipped(summary, "global volume"),
        _ => {}
    }
}

fn import_s3m(bytes: &[u8]) -> Result<ImportedModule, String> {
    let m = parse_s3m(bytes)?;
    let rows_per_beat = 4i32;
    let ticks_per_row = PPQ / rows_per_beat as i64;
    let mut summary = ModuleImportSummary {
        format: "Scream Tracker 3".into(),
        channels: m.channels as i32,
        patterns: m.pattern_count as i32,
        rows_per_beat,
        ..Default::default()
    };
    let mut project = MemoryProject::new();

    // Samples and the instrument / channel each one plays through.
    let mut channel_of_sample = Vec::with_capacity(m.samples.len());
    for s in &m.samples {
        let name = if s.name.is_empty() { "Sample".to_string() } else { s.name.clone() };
        let has_loop = s.flags & 1 != 0 && s.loop_end > s.loop_start;
        let sample_id = project.add_sample(SampleInfo {
            name: name.clone(),
            path: None,
            data: s.data.clone(),
            loop_start: if has_loop { Some(s.loop_start as u32) } else { None },
            loop_end: if has_loop { Some(s.loop_end as u32) } else { None },
            sample_rate: if s.c2spd > 0 { s.c2spd as f64 } else { 8363.0 },
            bits: if s.flags & 4 != 0 { 16 } else { 8 },
            channels: if s.flags & 2 != 0 { 2 } else { 1 },
        });
        let (xpo, fin) = c2spd_to_note(s.c2spd as i32);
        let instrument = project.add_instrument(InstrumentInfo {
            name: name.clone(),
            kind: "sampler".into(),
            zones: vec![ZoneInfo { sample: sample_id, root_key: (60 + xpo).clamp(0, 127), tune: fin as f32 * (100.0 / 128.0), ..Default::default() }],
            ..Default::default()
        });
        let channel = project.add_channel(ChannelInfo { name, instrument: Some(instrument), ..Default::default() });
        channel_of_sample.push(channel);
        if s.length > 0 {
            summary.instruments += 1;
            summary.samples += 1;
            if s.packed {
                skipped(&mut summary, "S3M ADPCM sample (not decoded)");
            }
            project.set_mixer(MixerValue { channel, volume: s.volume as f32 / 64.0, pan: 0.0 });
        }
    }

    let track = project.add_track(TrackInfo { name: if m.title.is_empty() { "Module".into() } else { m.title.clone() }, ..Default::default() });

    let mut last_instrument = vec![0usize; m.channels];
    let mut channel_pan: Vec<i32> = m.channel_pan.iter().copied().take(m.channels).collect();
    channel_pan.resize(m.channels, 128);
    let mut offset_memory: Vec<u32> = vec![0; m.channels];
    let mut pattern_notes: Vec<Vec<(usize, usize, NoteInfo)>> = vec![Vec::new(); m.pattern_count];
    let mut pattern_cuts: Vec<Vec<Vec<usize>>> = vec![vec![Vec::new(); m.channels]; m.pattern_count];

    for pat in 0..m.pattern_count {
        for row in 0..ROWS_PER_PATTERN {
            for ch in 0..m.channels {
                let cell = m.patterns[pat][row][ch];
                if cell.instrument > 0 && (cell.instrument as usize) <= m.samples.len() {
                    last_instrument[ch] = cell.instrument as usize;
                }
                // Oxx: the sample start, in 256-frame units (memory when the parameter is 0).
                if cell.effect == 0x0F && cell.param != 0 {
                    offset_memory[ch] = cell.param as u32;
                }
                let key = match cell.note {
                    -1 | 254 => None,
                    n => Some(12 + 12 * ((n as i32) >> 4) + ((n as i32) & 0x0f)),
                };
                if let Some(key) = key {
                    let sample = last_instrument[ch];
                    if sample > 0 {
                        let channel = channel_of_sample[sample - 1];
                        let velocity = if cell.volume > 0 { cell.volume as f32 / 64.0 } else { 1.0 };
                        pattern_notes[pat].push((
                            row,
                            ch,
                            NoteInfo {
                                start: row as i64 * ticks_per_row,
                                length: ticks_per_row,
                                key: key.clamp(0, 127),
                                velocity: velocity.clamp(0.0, 1.0),
                                pan: ((channel_pan[ch] - 128) as f32 / 128.0).clamp(-1.0, 1.0),
                                sample_offset: offset_memory[ch] as i64 * 256,
                                channel,
                                ..Default::default()
                            },
                        ));
                        summary.notes += 1;
                    }
                }
                if cell.note == 254 {
                    pattern_cuts[pat][ch].push(row);
                }
                match cell.effect {
                    0x13 => {
                        let sub = cell.param >> 4;
                        match sub {
                            0x8 => channel_pan[ch] = (((cell.param & 0x0f) as i32) << 4).min(255),
                            0xC => pattern_cuts[pat][ch].push(row),
                            _ => classify_s3m(&mut summary, cell.effect, cell.param),
                        }
                    }
                    0x18 => channel_pan[ch] = ((cell.param as i32) << 1).min(255),
                    _ => classify_s3m(&mut summary, cell.effect, cell.param),
                }
            }
        }
    }

    assign_note_lengths(&mut pattern_notes, &pattern_cuts, ROWS_PER_PATTERN, ticks_per_row);

    let mut pattern_ids = Vec::new();
    for notes in pattern_notes {
        let mut p = PatternInfo {
            name: String::new(),
            colour: None,
            length_ticks: ROWS_PER_PATTERN as i64 * ticks_per_row,
            notes: notes.into_iter().map(|(_, _, n)| n).collect(),
        };
        p.sort_notes();
        pattern_ids.push(project.add_pattern(p));
    }

    project.info = SongInfo { title: m.title.clone(), bpm: m.tempo as f64, numerator: 4, denominator: 4, ..Default::default() };
    let mut player = Player::new(Tracker::S3m, m.channels);
    player.set_samples(
        m.samples.iter().map(|s| s.length).collect(),
        m.samples.iter().map(|s| if s.c2spd > 0 { s.c2spd as f64 } else { 8363.0 }).collect(),
        m.samples.iter().map(|s| s.flags & 1 != 0 && s.loop_end > s.loop_start).collect(),
    );
    let walk = walk_orders(&m.orders, m.pattern_count, m.channels, ROWS_PER_PATTERN, ticks_per_row, m.speed, m.tempo, WalkStyle::S3m, |pat, row, tick, speed, tempo| {
        player.row(tick, speed, tempo, &mut |ch| {
            m.patterns.get(pat).and_then(|p| p.get(row)).and_then(|r| r.get(ch)).map(s3m_play).unwrap_or_default()
        });
    }, |pat, row, ch| {
        let cell = m.patterns.get(pat).and_then(|p| p.get(row)).and_then(|r| r.get(ch)).copied().unwrap_or_default();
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
    player.into_lanes(|inst| channel_of_sample.get(inst.saturating_sub(1)).copied().unwrap_or(0), &mut project);

    Ok(ImportedModule { project, summary })
}

// ---- IT (Impulse Tracker) ---------------------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct ItCell {
    /// 0 none, 1..120 a note, 254 cut, 255 note off.
    note: i16,
    instrument: u8,
    volume: u8,
    effect: u8,
    param: u8,
}

#[derive(Clone, Default)]
struct ItSample {
    name: String,
    length: usize,
    loop_start: usize,
    loop_end: usize,
    c5speed: u32,
    volume: u8,
    flags: u8,
    convert: u8,
    data: Option<Vec<u8>>,
}

struct ItFile {
    title: String,
    orders: Vec<u8>,
    channels: usize,
    pattern_count: usize,
    speed: i32,
    tempo: i32,
    channel_pan: Vec<i32>,
    patterns: Vec<Vec<Vec<ItCell>>>,
    samples: Vec<ItSample>,
    /// instrument → (note, sample number 1-based) of its keyboard table
    keymaps: Vec<Vec<(u8, u8)>>,
    volume_envelopes: Vec<Option<EnvelopeInfo>>,
    panning_envelopes: Vec<Option<EnvelopeInfo>>,
    instrument_mode: bool,
}

/// An IT envelope (82 bytes: flags, point count, loop / sustain, then 25 (value, tick) nodes).
fn it_envelope(bytes: &[u8], at: usize) -> Option<EnvelopeInfo> {
    if at + 82 > bytes.len() {
        return None;
    }
    let h = &bytes[at..at + 82];
    let num = (h[1] as usize).min(25);
    let points = (0..num)
        .map(|k| (u16::from_le_bytes([h[7 + k * 3], h[8 + k * 3]]) as i32, h[6 + k * 3] as i8 as i32))
        .collect();
    Some(EnvelopeInfo { points, sustain: h[4] as i32, loop_start: h[2] as i32, loop_end: h[3] as i32, enabled: h[0] & 1 != 0 })
}

/// The bit reader of IT's sample decompressor (itsex.c).
struct ItStream<'a> {
    data: &'a [u8],
    pos: usize,
    block: &'a [u8],
    bpos: usize,
    left: usize,
    bits: u32,
    num_bits: i32,
    err: bool,
}

impl<'a> ItStream<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, block: &[], bpos: 0, left: 0, bits: 0, num_bits: 0, err: false }
    }

    fn init_block(&mut self) -> bool {
        if self.pos + 2 > self.data.len() {
            return false;
        }
        let len = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]) as usize;
        self.pos += 2;
        if self.pos + len > self.data.len() {
            return false;
        }
        self.block = &self.data[self.pos..self.pos + len];
        self.pos += len;
        self.bpos = 0;
        self.left = len;
        self.bits = 0;
        self.num_bits = 0;
        self.err = false;
        true
    }

    fn read_bits(&mut self, n: i32) -> u32 {
        let mask = |k: i32| -> u32 {
            if k <= 0 {
                0
            } else if k >= 32 {
                u32::MAX
            } else {
                (1u32 << k) - 1
            }
        };
        if n <= 0 || n >= 32 {
            self.err = true;
            return 0;
        }
        let mut n = n;
        let mut retval = self.bits & mask(n);
        if self.num_bits < n {
            let offset = self.num_bits;
            if self.left == 0 {
                self.err = true;
                return 0;
            }
            let get = |i: usize| -> u32 { self.block.get(self.bpos + i).copied().unwrap_or(0) as u32 };
            self.bits = get(0) | (get(1) << 8) | (get(2) << 16) | (get(3) << 24);
            let used = self.left.min(4);
            self.num_bits = used as i32 * 8;
            self.bpos += 4;
            self.left -= used;
            n -= offset;
            retval |= (self.bits & mask(n)) << offset;
        }
        self.bits >>= n;
        self.num_bits -= n;
        retval
    }
}

fn itsex8(data: &[u8], len: usize, it215: bool) -> Result<(Vec<u8>, usize), String> {
    let mut s = ItStream::new(data);
    let mut out = vec![0u8; len];
    let mut block_count = 0u32;
    let mut left = 0u8;
    let (mut temp, mut temp2) = (0u8, 0u8);
    let mut base = 0usize;
    let mut remaining = len;
    while remaining > 0 {
        if block_count == 0 {
            block_count = 0x8000;
            left = 9;
            temp = 0;
            temp2 = 0;
            if !s.init_block() {
                return Err("IT sample data truncated".into());
            }
        }
        let d = block_count.min(remaining as u32);
        let mut pos = 0u32;
        while pos < d {
            if left == 0 {
                return Err("IT sample data is invalid".into());
            }
            let mut bits = s.read_bits(left as i32) as u16;
            if s.err {
                return Err("IT sample data truncated".into());
            }
            let mut unpack = true;
            let mut next = false;
            if left < 7 {
                let i = 1u16 << (left - 1);
                if i == bits {
                    bits = ((s.read_bits(3) + 1) & 0xff) as u16;
                    if s.err {
                        return Err("IT sample data truncated".into());
                    }
                    left = if (bits as u8) < left { bits as u8 } else { ((bits + 1) & 0xff) as u8 };
                    unpack = false;
                    next = true;
                }
            } else if left < 9 {
                let i = (0xffu16 >> (9 - left)) + 4;
                let j = i - 8;
                if bits > j && bits <= i {
                    bits -= j;
                    left = if (bits as u8) < left { bits as u8 } else { ((bits + 1) & 0xff) as u8 };
                    unpack = false;
                    next = true;
                }
            } else if left >= 10 {
                unpack = false;
            } else if bits >= 256 {
                left = ((bits + 1) & 0xff) as u8;
                unpack = false;
                next = true;
            }
            if unpack {
                if left < 8 {
                    let shift = 8 - left;
                    let c = ((bits as u8).wrapping_shl(shift as u32) as i8) >> shift;
                    bits = c as u16;
                }
                bits = bits.wrapping_add(temp as u16);
                temp = bits as u8;
                temp2 = temp2.wrapping_add(temp);
                out[base + pos as usize] = if it215 { temp2 } else { temp };
            }
            if !next {
                pos += 1;
            }
        }
        block_count -= d;
        remaining -= d as usize;
        base += d as usize;
    }
    Ok((out, s.pos))
}

fn itsex16(data: &[u8], len: usize, it215: bool) -> Result<(Vec<i16>, usize), String> {
    let mut s = ItStream::new(data);
    let mut out = vec![0i16; len];
    let mut block_count = 0u32;
    let mut left = 0u8;
    let (mut temp, mut temp2) = (0i16, 0i16);
    let mut base = 0usize;
    let mut remaining = len;
    while remaining > 0 {
        if block_count == 0 {
            block_count = 0x4000;
            left = 17;
            temp = 0;
            temp2 = 0;
            if !s.init_block() {
                return Err("IT sample data truncated".into());
            }
        }
        let d = block_count.min(remaining as u32);
        let mut pos = 0u32;
        while pos < d {
            if left == 0 {
                return Err("IT sample data is invalid".into());
            }
            let mut bits = s.read_bits(left as i32);
            if s.err {
                return Err("IT sample data truncated".into());
            }
            let mut unpack = true;
            let mut next = false;
            if left < 7 {
                let i = 1u32 << (left - 1);
                if i == bits {
                    bits = s.read_bits(4) + 1;
                    if s.err {
                        return Err("IT sample data truncated".into());
                    }
                    left = if (bits as u8) < left { bits as u8 } else { ((bits + 1) & 0xff) as u8 };
                    unpack = false;
                    next = true;
                }
            } else if left < 17 {
                let i = (0xffffu32 >> (17 - left)) + 8;
                let j = (i - 16) & 0xffff;
                if bits > j && bits <= (i & 0xffff) {
                    bits -= j;
                    left = if (bits as u8) < left { bits as u8 } else { ((bits + 1) & 0xff) as u8 };
                    unpack = false;
                    next = true;
                }
            } else if left >= 18 {
                unpack = false;
            } else if bits >= 0x10000 {
                left = ((bits + 1) & 0xff) as u8;
                unpack = false;
                next = true;
            }
            if unpack {
                if left < 16 {
                    let shift = 16 - left;
                    let c = ((bits as u16).wrapping_shl(shift as u32) as i16) >> shift;
                    bits = c as u32;
                }
                bits = bits.wrapping_add(temp as i32 as u32);
                temp = bits as i16;
                temp2 = temp2.wrapping_add(temp);
                out[base + pos as usize] = if it215 { temp2 } else { temp };
            }
            if !next {
                pos += 1;
            }
        }
        block_count -= d;
        remaining -= d as usize;
        base += d as usize;
    }
    Ok((out, s.pos))
}

fn it_sample_data(bytes: &[u8], off: usize, s: &ItSample, it215: bool) -> Option<Vec<u8>> {
    if s.flags & 1 == 0 || s.length == 0 {
        return None;
    }
    // The sample pointer is an offset from the module's start, not from the sample header.
    let start = le32(bytes, off + 0x48).ok()?;
    if start >= bytes.len() {
        return None;
    }
    let sixteen = s.flags & 2 != 0;
    let channels = if s.flags & 4 != 0 { 2 } else { 1 };
    let src = &bytes[start..];

    if s.convert & 0x04 != 0 && s.convert != 0xff {
        // IT214 / IT215 compression: one bit stream per channel, then interleave the frames.
        let mut cursor = 0usize;
        let mut channel_data: Vec<Vec<u8>> = Vec::new();
        for _ in 0..channels {
            if sixteen {
                match itsex16(&src[cursor..], s.length, s.convert & 0x04 != 0) {
                    Ok((values, used)) => {
                        cursor += used;
                        let mut raw = Vec::with_capacity(values.len() * 2);
                        for v in values {
                            raw.extend_from_slice(&v.to_le_bytes());
                        }
                        channel_data.push(raw);
                    }
                    Err(_) => return None,
                }
            } else {
                match itsex8(&src[cursor..], s.length, s.convert & 0x04 != 0) {
                    Ok((values, used)) => {
                        cursor += used;
                        channel_data.push(values);
                    }
                    Err(_) => return None,
                }
            }
        }
        if channels == 1 {
            return channel_data.pop();
        }
        let bytes_per = if sixteen { 2 } else { 1 };
        let mut out = Vec::with_capacity(s.length * bytes_per * channels);
        for frame in 0..s.length {
            for ch in &channel_data {
                let at = frame * bytes_per;
                out.extend_from_slice(&ch[at..at + bytes_per]);
            }
        }
        return Some(out);
    }
    if s.convert == 0xff {
        return None; // ModPlug ADPCM4
    }

    let bits = if sixteen { 2 } else { 1 };
    let byte_len = s.length.saturating_mul(bits).saturating_mul(channels);
    let end = start.checked_add(byte_len)?;
    if end > bytes.len() {
        return None;
    }
    let mut out = bytes[start..end].to_vec();
    if sixteen {
        if s.convert & 2 != 0 {
            // big-endian saved samples
            for c in out.chunks_exact_mut(2) {
                c.swap(0, 1);
            }
        }
        if s.convert & 1 == 0 {
            for c in out.chunks_exact_mut(2) {
                let v = i16::from_le_bytes([c[0], c[1]]) ^ i16::MIN;
                c.copy_from_slice(&v.to_le_bytes());
            }
        }
    } else if s.convert & 1 == 0 {
        for b in &mut out {
            *b ^= 0x80; // unsigned → signed
        }
    }
    Some(out)
}

fn parse_it(bytes: &[u8]) -> Result<ItFile, String> {
    if bytes.len() < 0xC0 || &bytes[0..4] != b"IMPM" {
        return Err("not an IT module".into());
    }
    let title = field_text(&bytes[4..0x1E]);
    let ordnum = le16(bytes, 0x20)?;
    let insnum = le16(bytes, 0x22)?;
    let smpnum = le16(bytes, 0x24)?;
    let patnum = le16(bytes, 0x26)?;
    let cmwt = le16(bytes, 0x2A)?;
    let flags = le16(bytes, 0x2C)?;
    let speed = (*bytes.get(0x32).unwrap_or(&6)).max(1) as i32;
    let tempo = (*bytes.get(0x33).unwrap_or(&125)).max(32) as i32;
    let instrument_mode = cmwt >= 0x200 && flags & 0x04 != 0;

    let mut channel_pan = Vec::with_capacity(64);
    for k in 0..64 {
        let p = *bytes.get(0x40 + k).unwrap_or(&128) as i32;
        channel_pan.push(if p >= 128 { 128 } else if p == 100 { 0 } else { p.clamp(0, 64) });
    }
    if 0xC0 + ordnum > bytes.len() {
        return Err("IT file truncated".into());
    }
    let orders = bytes[0xC0..0xC0 + ordnum].to_vec();
    let mut at = 0xC0 + ordnum;
    let mut ins_offsets = Vec::new();
    for _ in 0..insnum {
        ins_offsets.push(le32(bytes, at)?);
        at += 4;
    }
    let mut smp_offsets = Vec::new();
    for _ in 0..smpnum {
        smp_offsets.push(le32(bytes, at)?);
        at += 4;
    }
    let mut pat_offsets = Vec::new();
    for _ in 0..patnum {
        pat_offsets.push(le32(bytes, at)?);
        at += 4;
    }

    let mut samples = Vec::with_capacity(smpnum);
    for off in smp_offsets {
        if off == 0 || off + 0x50 > bytes.len() || &bytes[off..off + 4] != b"IMPS" {
            samples.push(ItSample::default());
            continue;
        }
        let mut s = ItSample {
            name: field_text(&bytes[off + 0x14..off + 0x2E]),
            length: le32(bytes, off + 0x30)?,
            loop_start: le32(bytes, off + 0x34)?,
            loop_end: le32(bytes, off + 0x38)?,
            c5speed: le32_at(bytes, off + 0x3C),
            volume: bytes[off + 0x13],
            flags: bytes[off + 0x12],
            convert: bytes[off + 0x2E],
            data: None,
        };
        s.data = it_sample_data(bytes, off, &s, cmwt >= 0x215);
        samples.push(s);
    }

    let mut keymaps = Vec::with_capacity(insnum);
    let mut volume_envelopes = Vec::with_capacity(insnum);
    let mut panning_envelopes = Vec::with_capacity(insnum);
    for off in ins_offsets {
        let mut map = Vec::new();
        let (mut vol_env, mut pan_env) = (None, None);
        if off != 0 && off + 0x132 <= bytes.len() && &bytes[off..off + 4] == b"IMPI" {
            for k in 0..120 {
                let note = bytes[off + 0x40 + k * 2];
                let sample = bytes[off + 0x40 + k * 2 + 1];
                if sample != 0 {
                    map.push((note, sample));
                }
            }
            if cmwt >= 0x200 {
                vol_env = it_envelope(bytes, off + 0x130);
                pan_env = it_envelope(bytes, off + 0x130 + 82);
            }
        }
        keymaps.push(map);
        volume_envelopes.push(vol_env);
        panning_envelopes.push(pan_env);
    }

    let mut patterns = Vec::with_capacity(patnum);
    let mut max_channel = 0usize;
    for off in pat_offsets {
        let mut cells = vec![vec![ItCell::default(); 64]; ROWS_PER_PATTERN];
        if off != 0 && off + 8 <= bytes.len() {
            let packed = le16(bytes, off)?;
            let rows = le16(bytes, off + 2)?;
            let data_at = off + 8;
            let end = (data_at + packed).min(bytes.len());
            let mut q = data_at;
            let mut mask = [0u8; 64];
            let mut last = [ItCell::default(); 64];
            let mut row_index = 0usize;
            while row_index < rows.min(ROWS_PER_PATTERN) && q < end {
                let b = bytes[q];
                q += 1;
                if b == 0 {
                    row_index += 1;
                    continue;
                }
                let ch = ((b - 1) & 0x3f) as usize;
                max_channel = max_channel.max(ch);
                if b & 0x80 != 0 {
                    if q >= end {
                        break;
                    }
                    mask[ch] = bytes[q];
                    q += 1;
                }
                let m = mask[ch];
                let mut cell = ItCell::default();
                if m & 0x01 != 0 {
                    if q >= end {
                        break;
                    }
                    cell.note = match bytes[q] {
                        0xff => 255,
                        0xfe => 254,
                        n if n > 119 => 255,
                        n => n as i16 + 1,
                    };
                    q += 1;
                    last[ch].note = cell.note;
                }
                if m & 0x02 != 0 {
                    if q >= end {
                        break;
                    }
                    cell.instrument = bytes[q];
                    q += 1;
                    last[ch].instrument = cell.instrument;
                }
                if m & 0x04 != 0 {
                    if q >= end {
                        break;
                    }
                    cell.volume = bytes[q];
                    q += 1;
                    last[ch].volume = cell.volume;
                }
                if m & 0x08 != 0 {
                    if q + 1 >= end {
                        break;
                    }
                    cell.effect = bytes[q];
                    cell.param = bytes[q + 1];
                    q += 2;
                    last[ch].effect = cell.effect;
                    last[ch].param = cell.param;
                }
                if m & 0x10 != 0 {
                    cell.note = last[ch].note;
                }
                if m & 0x20 != 0 {
                    cell.instrument = last[ch].instrument;
                }
                if m & 0x40 != 0 {
                    cell.volume = last[ch].volume;
                }
                if m & 0x80 != 0 {
                    cell.effect = last[ch].effect;
                    cell.param = last[ch].param;
                }
                cells[row_index][ch] = cell;
            }
        }
        patterns.push(cells);
    }

    Ok(ItFile {
        title,
        orders,
        channels: (max_channel + 1).max(1),
        pattern_count: patterns.len(),
        speed,
        tempo,
        channel_pan,
        patterns,
        samples,
        keymaps,
        volume_envelopes,
        panning_envelopes,
        instrument_mode,
    })
}

fn classify_it(summary: &mut ModuleImportSummary, effect: u8, param: u8) {
    match effect {
        0 => {}
        4 => skipped(summary, "volume slide (Dxy)"),
        5 => skipped(summary, "pitch slide down (Exy)"),
        6 => skipped(summary, "pitch slide up (Fxy)"),
        7 => skipped(summary, "tone portamento (Gxx)"),
        8 => skipped(summary, "vibrato (Hxy)"),
        9 => skipped(summary, "tremor (Ixy)"),
        10 => skipped(summary, "arpeggio (Jxy)"),
        11 => skipped(summary, "vibrato + volume slide (Kxy)"),
        12 => skipped(summary, "tone portamento + volume slide (Lxy)"),
        13 => skipped(summary, "set channel volume (Mxx)"),
        14 => skipped(summary, "channel volume slide (Nxy)"),
        15 => skipped(summary, "sample offset (Oxx)"),
        16 => skipped(summary, "pan slide (Pxy)"),
        17 => skipped(summary, "retrigger (Qxy)"),
        18 => skipped(summary, "tremolo (Rxy)"),
        19 => match param >> 4 {
            0x8 => skipped(summary, "set pan (S8x)"),
            0xC => {} // note cut handled by the walk
            _ => skipped(summary, "special effect (Sxy)"),
        },
        21 => skipped(summary, "fine vibrato (Uxy)"),
        22 => skipped(summary, "global volume (Vxx)"),
        23 => skipped(summary, "global volume slide (Wxy)"),
        24 => skipped(summary, "set pan (Xxx)"),
        25 => skipped(summary, "panbrello (Yxy)"),
        26 => skipped(summary, "MIDI macro (Zxx)"),
        _ => {}
    }
}

fn classify_it_volume(summary: &mut ModuleImportSummary, volume: u8) {
    match volume {
        65..=104 => skipped(summary, "volume slide (Axy)"),
        105..=114 => skipped(summary, "pitch slide down (2xx)"),
        115..=124 => skipped(summary, "pitch slide up (1xx)"),
        193..=202 => skipped(summary, "tone portamento (3xx): the sounding note slides on"),
        203..=212 => skipped(summary, "vibrato (4xy)"),
        213..=222 => skipped(summary, "panbrello"),
        _ => {}
    }
}

fn import_it(bytes: &[u8]) -> Result<ImportedModule, String> {
    let m = parse_it(bytes)?;
    let rows_per_beat = 4i32;
    let ticks_per_row = PPQ / rows_per_beat as i64;
    let channels = 64usize;
    let mut summary = ModuleImportSummary {
        format: "Impulse Tracker".into(),
        channels: m.channels as i32,
        patterns: m.pattern_count as i32,
        rows_per_beat,
        ..Default::default()
    };
    let mut project = MemoryProject::new();

    let mut channel_of_sample = Vec::with_capacity(m.samples.len());
    for s in &m.samples {
        let name = if s.name.is_empty() { "Sample".to_string() } else { s.name.clone() };
        let has_loop = s.flags & 0x10 != 0 && s.loop_end > s.loop_start;
        let sample_id = project.add_sample(SampleInfo {
            name: name.clone(),
            path: None,
            data: s.data.clone(),
            loop_start: if has_loop { Some(s.loop_start as u32) } else { None },
            loop_end: if has_loop { Some(s.loop_end as u32) } else { None },
            sample_rate: if s.c5speed > 0 { s.c5speed as f64 } else { 8363.0 },
            bits: if s.flags & 2 != 0 { 16 } else { 8 },
            channels: if s.flags & 4 != 0 { 2 } else { 1 },
        });
        let instrument = project.add_instrument(InstrumentInfo {
            name: name.clone(),
            kind: "sampler".into(),
            zones: vec![ZoneInfo { sample: sample_id, root_key: 60, ..Default::default() }],
            ..Default::default()
        });
        let channel = project.add_channel(ChannelInfo { name, instrument: Some(instrument), ..Default::default() });
        channel_of_sample.push(channel);
        if s.length > 0 {
            summary.instruments += 1;
            summary.samples += 1;
            project.set_mixer(MixerValue { channel, volume: s.volume as f32 / 64.0, pan: 0.0 });
        }
    }

    let track = project.add_track(TrackInfo { name: if m.title.is_empty() { "Module".into() } else { m.title.clone() }, ..Default::default() });

    let mut last_instrument = vec![0usize; channels];
    let mut offset_memory = vec![0u32; channels];
    let mut channel_pan: Vec<i32> = m.channel_pan.iter().copied().take(channels).collect();
    channel_pan.resize(channels, 128);
    let mut pattern_notes: Vec<Vec<(usize, usize, NoteInfo)>> = vec![Vec::new(); m.pattern_count];
    let mut pattern_cuts: Vec<Vec<Vec<usize>>> = vec![vec![Vec::new(); channels]; m.pattern_count];

    for pat in 0..m.pattern_count {
        for row in 0..ROWS_PER_PATTERN {
            for ch in 0..channels {
                let cell = m.patterns[pat][row][ch];
                if cell.instrument > 0 {
                    last_instrument[ch] = cell.instrument as usize;
                }
                // Oxx: the sample start, in 256-frame units (memory when the parameter is 0).
                if cell.effect == 0x0F && cell.param != 0 {
                    offset_memory[ch] = cell.param as u32;
                }
                let note = cell.note;
                if note == 254 || note == 255 {
                    pattern_cuts[pat][ch].push(row);
                } else if (1..=120).contains(&note) {
                    let instrument = last_instrument[ch];
                    let sample = if m.instrument_mode {
                        m.keymaps
                            .get(instrument.saturating_sub(1))
                            .and_then(|map| {
                                map.iter()
                                    .find(|(n, _)| *n as i16 == note - 1)
                                    .or_else(|| map.first())
                                    .map(|(_, s)| *s as usize)
                            })
                            .unwrap_or(0)
                    } else {
                        instrument
                    };
                    if sample >= 1 && sample <= channel_of_sample.len() {
                        let channel = channel_of_sample[sample - 1];
                        let pan = channel_pan.get(ch).copied().unwrap_or(128);
                        let pan = if pan >= 128 { 0.0 } else { (pan as f32 - 32.0) / 32.0 };
                        // Only 1..64 in the volume column is a level; the rest are commands.
                        let velocity = if (1..=64).contains(&cell.volume) { cell.volume as f32 / 64.0 } else { 1.0 };
                        pattern_notes[pat].push((
                            row,
                            ch,
                            NoteInfo {
                                start: row as i64 * ticks_per_row,
                                length: ticks_per_row,
                                key: (note + 11).clamp(0, 127) as i32,
                                velocity: velocity.clamp(0.0, 1.0),
                                pan: pan.clamp(-1.0, 1.0),
                                sample_offset: offset_memory[ch] as i64 * 256,
                                channel,
                                ..Default::default()
                            },
                        ));
                        summary.notes += 1;
                    }
                }
                // Pan state: Xxx, S8x and the volume column's pan reach later notes.
                match cell.effect {
                    0x18 => channel_pan[ch] = (cell.param as i32).min(64),
                    0x13 if cell.param >> 4 == 0x8 => channel_pan[ch] = (((cell.param & 0x0f) as i32) * 4).min(64),
                    _ => {}
                }
                if (128..=192).contains(&cell.volume) {
                    channel_pan[ch] = (cell.volume as i32 - 128).min(64);
                }
                classify_it(&mut summary, cell.effect, cell.param);
                classify_it_volume(&mut summary, cell.volume);
            }
        }
    }

    assign_note_lengths(&mut pattern_notes, &pattern_cuts, ROWS_PER_PATTERN, ticks_per_row);

    let mut pattern_ids = Vec::new();
    for notes in pattern_notes {
        let mut p = PatternInfo {
            name: String::new(),
            colour: None,
            length_ticks: ROWS_PER_PATTERN as i64 * ticks_per_row,
            notes: notes.into_iter().map(|(_, _, n)| n).collect(),
        };
        p.sort_notes();
        pattern_ids.push(project.add_pattern(p));
    }

    project.info = SongInfo { title: m.title.clone(), bpm: m.tempo as f64, numerator: 4, denominator: 4, ..Default::default() };
    // The player's lane goes to the sample's channel: in instrument mode an instrument's key map picks the sample.
    let sample_of = |cell: &ItCell| -> u8 {
        if ! m.instrument_mode {
            return cell.instrument;
        }
        let note = (cell.note - 1).max(0) as u8;
        m.keymaps
            .get((cell.instrument as usize).saturating_sub(1))
            .and_then(|map| map.iter().find(|(n, _)| *n == note).or_else(|| map.first()))
            .map(|(_, s)| *s)
            .unwrap_or(0)
    };
    let mut player = Player::new(Tracker::It, channels);
    player.set_samples(
        m.samples.iter().map(|s| s.length).collect(),
        m.samples.iter().map(|s| if s.c5speed > 0 { s.c5speed as f64 } else { 8363.0 }).collect(),
        m.samples.iter().map(|s| s.flags & 0x10 != 0 && s.loop_end > s.loop_start).collect(),
    );
    player.set_envelopes(m.volume_envelopes.clone(), m.panning_envelopes.clone());
    let walk = walk_orders(&m.orders, m.pattern_count, channels, ROWS_PER_PATTERN, ticks_per_row, m.speed, m.tempo, WalkStyle::It, |pat, row, tick, speed, tempo| {
        player.row(tick, speed, tempo, &mut |ch| {
            let cell = m.patterns.get(pat).and_then(|p| p.get(row)).and_then(|r| r.get(ch)).copied().unwrap_or_default();
            PlayCell { instrument: sample_of(&cell), ..it_play(&cell) }
        });
    }, |pat, row, ch| {
        let cell = m.patterns.get(pat).and_then(|p| p.get(row)).and_then(|r| r.get(ch)).copied().unwrap_or_default();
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
    player.into_lanes(|inst| channel_of_sample.get(inst.saturating_sub(1)).copied().unwrap_or(0), &mut project);

    Ok(ImportedModule { project, summary })
}

/// Import a tracker module into the song model.
pub fn import_module(bytes: &[u8]) -> Result<ImportedModule, String> {
    if bytes.starts_with(b"IMPM") {
        return import_it(bytes);
    }
    if bytes.starts_with(b"Extended Module: ") {
        return import_xm(bytes);
    }
    if bytes.len() >= 48 && &bytes[44..48] == b"SCRM" {
        return import_s3m(bytes);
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
    let mut offset_memory: Vec<u32> = vec![0; m.channels];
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
                // 9xx: the sample start, in 256-frame units (memory when the parameter is 0).
                if effect == 0x9 && param != 0 {
                    offset_memory[ch] = param as u32;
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
                        pan: ((channel_pan[ch] as f32 - 64.0) / 64.0).clamp(-1.0, 1.0),
                        sample_offset: offset_memory[ch] as i64 * 256,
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
    let mut player = Player::new(Tracker::Mod, m.channels);
    player.set_samples(
        m.samples.iter().map(|s| s.length_bytes).collect(),
        vec![8363.0; m.samples.len()],
        m.samples.iter().map(|s| s.loop_length > 2 && (s.loop_start + s.loop_length) as usize <= s.length_bytes).collect(),
    );
    let walk = walk_orders(&m.orders, m.pattern_count, m.channels, ROWS_PER_PATTERN, ticks_per_row, 6, 125, WalkStyle::Mod, |pat, row, tick, speed, tempo| {
        player.row(tick, speed, tempo, &mut |ch| {
            let o = m.data_start + (pat * ROWS_PER_PATTERN * m.channels + row * m.channels + ch) * 4;
            if o + 4 > bytes.len() {
                return PlayCell::default();
            }
            let (b0, b1, b2, b3) = (bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]);
            mod_play((((b0 & 0x0F) as u16) << 8) | b1 as u16, (b0 & 0xF0) | (b2 >> 4), b2 & 0x0F, b3)
        });
    }, |pat, row, ch| {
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

    // The player's pitch / volume curves, as automation on the channels the notes play.
    player.into_lanes(|inst| channel_of_sample.get(inst.saturating_sub(1)).copied().unwrap_or(0), &mut project);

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

    // Tracker190nwTests.inc tracker190nw_import_tempo_markers_and_damaged_files
    #[test]
    fn a_tempo_effect_makes_a_tempo_marker() {
        let mut bytes = build_mod();
        // row 4, channel 0: F80 sets the tempo to 128 BPM
        let o = 1084 + (4 * 4 + 0) * 4;
        bytes[o + 2] = 0x0F;
        bytes[o + 3] = 0x80;
        let out = import_module(&bytes).unwrap();
        assert_eq!(out.summary.tempo_changes, 1);
        let tempo: Vec<_> = out.project.markers().iter().filter(|m| matches!(m.action, MarkerAction::Tempo(_))).collect();
        assert_eq!(tempo.len(), 1);
        assert_eq!(tempo[0].tick, 4 * 240);
        assert_eq!(tempo[0].action, MarkerAction::Tempo(128_000));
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
    fn truncated_headers_name_the_format() {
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
        h[225] = 2; // two volume envelope points
        h[226] = 1; // one panning envelope point
        h[227] = 1; // sustain at the second point
        h[233] = 1; // volume envelope on
        h[129..131].copy_from_slice(&0u16.to_le_bytes());
        h[131..133].copy_from_slice(&64u16.to_le_bytes());
        h[133..135].copy_from_slice(&20u16.to_le_bytes());
        h[135..137].copy_from_slice(&0u16.to_le_bytes());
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
        assert_eq!(env.points, vec![(0, 64), (20, 0)]);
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

    // A one-pattern S3M: one looped sample played by channel 0, then a speed and a tempo change.
    fn build_s3m() -> Vec<u8> {
        let mut b = vec![0u8; 0x304];
        b[0..3].copy_from_slice(b"S3M");
        b[28] = 0x1a;
        b[29] = 0x10;
        b[32..34].copy_from_slice(&1u16.to_le_bytes()); // orders
        b[34..36].copy_from_slice(&1u16.to_le_bytes()); // instruments
        b[36..38].copy_from_slice(&1u16.to_le_bytes()); // patterns
        b[42..44].copy_from_slice(&2u16.to_le_bytes()); // ffi
        b[44..48].copy_from_slice(b"SCRM");
        b[49] = 6; // speed
        b[50] = 125; // tempo
        b[51] = 0x30;
        b[64..96].fill(0xff);
        b[64] = 0x00; // channel 0 on
        b[96] = 0; // order 0
        b[97..99].copy_from_slice(&16u16.to_le_bytes()); // instrument header at 0x100
        b[99..101].copy_from_slice(&32u16.to_le_bytes()); // pattern at 0x200
        let i = 0x100;
        b[i] = 1;
        b[i + 14..i + 16].copy_from_slice(&0x30u16.to_le_bytes()); // sample data at 0x300
        b[i + 16..i + 20].copy_from_slice(&4u32.to_le_bytes());
        b[i + 24..i + 28].copy_from_slice(&4u32.to_le_bytes());
        b[i + 28] = 64;
        b[i + 31] = 1; // loop
        b[i + 32..i + 34].copy_from_slice(&8363u16.to_le_bytes());
        b[i + 48..i + 51].copy_from_slice(b"Kck");
        b[i + 76..i + 80].copy_from_slice(b"SCRS");
        let mut pat = vec![0x20u8, 0x40, 1, 0]; // row 0: C-4 on sample 1
        pat.extend_from_slice(&[0x80, 0x01, 3, 0]); // row 1: A03
        pat.extend_from_slice(&[0x80, 0x14, 0x96, 0]); // row 2: T96 = 150 BPM
        pat.extend_from_slice(&[0x80, 0x0A, 0x37, 0]); // row 3: J37 arpeggio 3 / 7
        pat.extend_from_slice(&[0x80, 0x04, 0x02, 0]); // row 4: D02 volume slide down
        pat.extend_from_slice(&[0x80, 0x0A, 0x00, 0]); // row 5: J00 reuses the arpeggio (S3M memory)
        for _ in 6..64 {
            pat.push(0);
        }
        b[0x200..0x202].copy_from_slice(&((pat.len() + 2) as u16).to_le_bytes());
        b[0x202..0x202 + pat.len()].copy_from_slice(&pat);
        b[0x300..0x304].copy_from_slice(&[1, 2, 3, 4]);
        b
    }

    #[test]
    fn parses_an_s3m() {
        let out = import_module(&build_s3m()).unwrap();
        assert_eq!(out.summary.format, "Scream Tracker 3");
        assert_eq!(out.summary.channels, 1);
        assert_eq!(out.summary.samples, 1);
        assert_eq!(out.summary.notes, 1);
        assert_eq!(out.summary.tempo_changes, 1);
        let p = &out.project;
        assert_eq!(p.info.title, "S3M");
        assert_eq!(p.info.bpm, 125.0);
        assert_eq!(p.samples[0].data.as_deref(), Some(&[1, 2, 3, 4][..]));
        assert_eq!(p.samples[0].loop_end, Some(4));
        assert_eq!(p.patterns[0].notes[0].key, 60);
        assert!(p.markers.iter().any(|m| matches!(m.action, MarkerAction::Tempo(150_000))));
        assert!(!p.clips.is_empty());
        // the S3M effects are applied by the player: arpeggio lifts the pitch, the volume slide lowers it
        let pitch = p.automations.iter().find(|a| a.name == "Pitch").expect("pitch lane");
        assert!(pitch.points.iter().any(|&(_, v)| v > 250.0));
        // J00 on row 5 keeps arpeggiating: the S3M arpeggio memory quirk.
        assert!(pitch.points.iter().any(|&(t, v)| t >= 5 * 240 && v > 250.0));
        let volume = p.automations.iter().find(|a| a.name == "Volume").expect("volume lane");
        assert!(volume.points.last().unwrap().1 < volume.points[0].1);
    }

    // A one-pattern IT: one sample (sample mode), a note on it and a speed change.
    fn build_it() -> Vec<u8> {
        let mut b = vec![0u8; 0x304];
        b[0..4].copy_from_slice(b"IMPM");
        b[4..7].copy_from_slice(b"ItT");
        b[32..34].copy_from_slice(&1u16.to_le_bytes()); // orders
        b[36..38].copy_from_slice(&1u16.to_le_bytes()); // samples
        b[38..40].copy_from_slice(&1u16.to_le_bytes()); // patterns
        b[42..44].copy_from_slice(&0x0214u16.to_le_bytes()); // cmwt: new instrument format
        b[44..46].copy_from_slice(&0u16.to_le_bytes()); // flags: sample mode
        b[50] = 6;
        b[51] = 125;
        b[192] = 0; // order
        b[193..197].copy_from_slice(&0x100u32.to_le_bytes()); // sample header
        b[197..201].copy_from_slice(&0x180u32.to_le_bytes()); // pattern
        let s = 0x100;
        b[s..s + 4].copy_from_slice(b"IMPS");
        b[s + 18] = 0x01; // sample flag
        b[s + 19] = 64; // volume
        b[s + 46] = 0x01; // convert: signed data
        b[s + 20..s + 23].copy_from_slice(b"Hit");
        b[s + 46] = 0x01; // convert: signed, uncompressed
        b[s + 48..s + 52].copy_from_slice(&4u32.to_le_bytes()); // length
        b[s + 56..s + 60].copy_from_slice(&4u32.to_le_bytes()); // loop end
        b[s + 60..s + 64].copy_from_slice(&8363u32.to_le_bytes());
        b[s + 72..s + 76].copy_from_slice(&0x300u32.to_le_bytes()); // sample data
        let mut pat = vec![0x81u8, 0x03, 60, 1]; // channel 0: note + instrument
        pat.push(0);
        pat.extend_from_slice(&[0x81, 0x08, 0x01, 3, 0]); // row 1: speed 3
        pat.extend_from_slice(&[0x81, 0x08, 0x0A, 0x37, 0]); // row 2: J37 arpeggio 3 / 7
        pat.extend_from_slice(&[0x81, 0x08, 0x18, 0x40, 0]); // row 3: X40 pan right
        pat.extend_from_slice(&[0x81, 0x03, 60, 1, 0]); // row 4: a note under that pan
        for _ in 5..64 {
            pat.push(0);
        }
        b[0x180..0x182].copy_from_slice(&(pat.len() as u16).to_le_bytes());
        b[0x182..0x184].copy_from_slice(&64u16.to_le_bytes());
        b[0x188..0x188 + pat.len()].copy_from_slice(&pat);
        b[0x300..0x304].copy_from_slice(&[9, 8, 7, 6]);
        b
    }

    #[test]
    fn parses_an_it() {
        let out = import_module(&build_it()).unwrap();
        assert_eq!(out.summary.format, "Impulse Tracker");
        assert_eq!(out.summary.channels, 1);
        assert_eq!(out.summary.samples, 1);
        assert_eq!(out.summary.notes, 2);
        let p = &out.project;
        assert_eq!(p.info.title, "ItT");
        // X40 moved the pan to the right for the second note.
        assert_eq!(p.patterns[0].notes[1].pan, 1.0);
        assert_eq!(p.samples[0].data.as_deref(), Some(&[9, 8, 7, 6][..]));
        assert_eq!(p.patterns[0].notes[0].key, 72);
        assert_eq!(p.patterns[0].notes[0].channel, 0);
        assert!(!p.clips.is_empty());
        // the IT arpeggio is applied by the player as a pitch curve
        let pitch = p.automations.iter().find(|a| a.name == "Pitch").expect("pitch lane");
        assert!(pitch.points.iter().any(|&(_, v)| v > 250.0));
    }

    /// Packs values as a LSB-first bit stream: the IT decompressor's own layout.
    fn pack_bits(values: &[u32], width: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut acc: u64 = 0;
        let mut bits = 0;
        for &v in values {
            acc |= ((v as u64) & ((1u64 << width) - 1)) << bits;
            bits += width;
            while bits >= 8 {
                out.push(acc as u8);
                acc >>= 8;
                bits -= 8;
            }
        }
        if bits > 0 {
            out.push(acc as u8);
        }
        out
    }

    #[test]
    fn decodes_a_compressed_it_sample() {
        // IT compression is delta-coded: the deltas of 10, 200, 5 are 10, 190, 61 (all 9 bits wide).
        let packed = pack_bits(&[10, 190, 61], 9);
        let mut block = (packed.len() as u16).to_le_bytes().to_vec();
        block.extend_from_slice(&packed);
        let (out, used) = itsex8(&block, 3, false).unwrap();
        assert_eq!(out, vec![10, 200, 5]);
        assert_eq!(used, block.len());
        // A truncated stream is an error, not a panic.
        assert!(itsex8(&block[..block.len() - 1], 3, false).is_err());
    }

    #[test]
    fn truncated_module_bytes_do_not_panic() {
        // Every prefix of a small module of each family: parsed, never panicked.
        for bytes in [build_mod(), build_xm(), build_s3m(), build_it()] {
            for n in 0..bytes.len() {
                let _ = import_module(&bytes[..n]);
            }
        }
        // Degenerate inputs too: empty, garbage, a header with impossible counts.
        for bytes in [&[][..], &[0u8; 3][..], &[0xffu8; 200][..], b"IMPM", b"Extended Module: ", b"PK\x03\x04"] {
            let _ = import_module(bytes);
        }
        let mut s3m = build_s3m();
        s3m[34..36].copy_from_slice(&255u16.to_le_bytes()); // more instruments than the file holds
        let _ = import_module(&s3m);
        let mut it = build_it();
        it[34..36].copy_from_slice(&255u16.to_le_bytes());
        it[36..38].copy_from_slice(&255u16.to_le_bytes());
        let _ = import_module(&it);
        // A header shorter than the format's own minimum is an error, not a panic.
        assert!(import_module(&vec![0u8; 100]).is_err());
    }

    // A MOD that plays one note and then arpeggio, a volume slide, vibrato and a porta up on it.
    fn build_mod_effects() -> Vec<u8> {
        let mut b = vec![0u8; 1084];
        b[0..2].copy_from_slice(b"Fx");
        let sh = 20;
        b[sh..sh + 4].copy_from_slice(b"Wave");
        b[sh + 22..sh + 24].copy_from_slice(&2u16.to_be_bytes());
        b[sh + 25] = 64;
        b[sh + 28..sh + 30].copy_from_slice(&2u16.to_be_bytes()); // a 4-byte loop, so the note sustains
        b[950] = 1;
        b[952] = 0;
        b[1080..1084].copy_from_slice(b"M.K.");
        let cell = |sample: u8, period: u16, effect: u8, param: u8| -> [u8; 4] {
            [((sample & 0xF0) | ((period >> 8) as u8 & 0x0F)), (period & 0xFF) as u8, ((sample & 0x0F) << 4) | (effect & 0x0F), param]
        };
        let mut pattern = vec![0u8; 64 * 4 * 4];
        let mut put = |row: usize, c: [u8; 4]| pattern[row * 16..row * 16 + 4].copy_from_slice(&c);
        put(0, cell(1, 428, 0x0, 0x37)); // C-3, arpeggio 3 / 7
        put(1, cell(0, 0, 0xA, 0x02)); // volume slide down 2
        put(2, cell(0, 0, 0x4, 0x84)); // vibrato speed 8, depth 4
        put(3, cell(0, 0, 0x1, 0x08)); // porta up 8
        put(4, cell(0, 0, 0x9, 0x02)); // sample offset 2 (512 frames, remembered)
        put(5, cell(1, 428, 0x0, 0x00)); // the note takes the remembered offset
        put(6, cell(0, 0, 0xE, 0x93)); // retrigger every 3 ticks
        b.extend_from_slice(&pattern);
        b.extend_from_slice(&[1, 2, 3, 4]);
        b
    }

    #[test]
    fn tick_effects_become_automation_curves() {
        let out = import_module(&build_mod_effects()).unwrap();
        let p = &out.project;
        let pitch = p.automations.iter().find(|a| a.name == "Pitch").expect("pitch lane");
        let volume = p.automations.iter().find(|a| a.name == "Volume").expect("volume lane");
        assert!(matches!(pitch.target, AutomationTarget::ChannelParam { param: PARAM_PITCH_CENTS, .. }));
        assert!(matches!(volume.target, AutomationTarget::ChannelParam { param: PARAM_VOLUME, .. }));
        // arpeggio lifts by 3 and 7 semitones; vibrato swings below the note
        assert!(pitch.points.iter().any(|&(_, v)| v > 250.0));
        assert!(pitch.points.iter().any(|&(_, v)| v < -0.5));
        // the volume slide falls over row 1 (ticks 240..480)
        let row1: Vec<_> = volume.points.iter().filter(|p| (240..480).contains(&p.0)).collect();
        assert!(row1.last().unwrap().1 < row1.first().unwrap().1);
        // and the porta up (row 3, ticks 720..960) lifted the pitch over its row
        let row3: Vec<_> = pitch.points.iter().filter(|p| (720..960).contains(&p.0)).collect();
        assert!(row3.last().unwrap().1 > row3.first().unwrap().1);
        // 9xx is remembered: the first note has no offset, the later one starts at 2 * 256 frames
        assert_eq!(p.patterns[0].notes[0].sample_offset, 0);
        assert!(p.patterns[0].notes.iter().any(|n| n.sample_offset == 512));
        // E93 retriggers: the marks are their own lane
        let retrig = p.automations.iter().find(|a| a.name == "Retrigger").expect("retrig lane");
        assert!(matches!(retrig.target, AutomationTarget::ChannelParam { param: PARAM_RETRIG, .. }));
        assert!(!retrig.points.is_empty());
    }

    /// Runs the player over synthetic rows: each row is one (key, effect, param) per channel.
    fn play(tracker: Tracker, rows: &[&[(i16, u8, u8)]], speed: i32) -> MemoryProject {
        let channels = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
        let mut player = Player::new(tracker, channels);
        for (i, row) in rows.iter().enumerate() {
            let cells: Vec<PlayCell> = (0..channels)
                .map(|ch| {
                    let (key, effect, param) = row.get(ch).copied().unwrap_or((-1, 0, 0));
                    PlayCell { key, instrument: (ch + 1) as u8, effect, param, ..Default::default() }
                })
                .collect();
            player.row(i as i64 * 240, speed, 125, &mut |ch| cells[ch]);
        }
        let mut project = MemoryProject::new();
        player.into_lanes(|inst| inst.saturating_sub(1), &mut project);
        project
    }

    /// A player with one sample of `frames` at `rate`, playing one note at key 60 for 20 rows.
    fn play_sample(tracker: Tracker, frames: usize, rate: f64, loops: bool) -> MemoryProject {
        let mut player = Player::new(tracker, 1);
        player.set_samples(vec![frames], vec![rate], vec![loops]);
        for i in 0..20 {
            let cell = if i == 0 { PlayCell { key: 60, instrument: 1, ..Default::default() } } else { PlayCell::default() };
            player.row(i as i64 * 240, 6, 125, &mut |_| cell);
        }
        let mut project = MemoryProject::new();
        player.into_lanes(|inst| inst.saturating_sub(1), &mut project);
        project
    }

    #[test]
    fn sample_end_stops_the_note_in_every_format() {
        // 1000 frames at 8363 Hz is 0.1196 s; at 125 BPM one player tick is 0.02 s, so the note ends at tick 6.
        for tracker in [Tracker::Mod, Tracker::Xm, Tracker::S3m, Tracker::It] {
            let p = play_sample(tracker, 1000, 8363.0, false);
            let volume = p.automations.iter().find(|a| a.name == "Volume").expect("volume lane");
            assert!(volume.points.iter().any(|&(t, v)| t < 240 && v > 0.5), "{tracker:?}: it sounds first");
            assert_eq!(volume.points.iter().find(|q| q.0 == 240).map(|q| q.1), Some(0.0), "{tracker:?}: it stops at the sample end");
            // A looping sample never reaches its end.
            let looping = play_sample(tracker, 1000, 8363.0, true);
            let stopped = looping
                .automations
                .iter()
                .find(|a| a.name == "Volume")
                .map(|a| a.points.iter().any(|q| q.1 < 0.5))
                .unwrap_or(false);
            assert!(!stopped, "{tracker:?}: a loop keeps sounding");
        }
    }

    fn lane_row(p: &MemoryProject, name: &str, row: i64) -> Vec<f32> {
        p.automations
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.points.iter().filter(|q| q.0 >= row * 240 && q.0 < (row + 1) * 240).map(|q| q.1).collect())
            .unwrap_or_default()
    }

    #[test]
    fn quirk_note_cut_resets_the_channel() {
        // S3M / IT reset the channel's effect state at a cut; MOD keeps the vibrato depth.
        let mod_rows: &[&[(i16, u8, u8)]] = &[&[(60, 0x04, 0x84)], &[(-1, 0x0E, 0xC0)], &[(-1, 0x04, 0x80)]];
        let s3m_rows: &[&[(i16, u8, u8)]] = &[&[(60, 0x08, 0x84)], &[(-1, 0x13, 0xC0)], &[(-1, 0x08, 0x80)]];
        let spread = |p: &MemoryProject| {
            let v = lane_row(p, "Pitch", 2);
            v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)
        };
        assert!(spread(&play(Tracker::Mod, mod_rows, 6)) > 0.01, "MOD keeps the vibrato depth");
        assert!(spread(&play(Tracker::S3m, s3m_rows, 6)) < 0.01, "S3M resets it at the cut");
    }

    #[test]
    fn quirk_stray_tone_portamento_does_nothing() {
        // A tone portamento with no note and no direction has no target to slide to.
        for tracker in [Tracker::Mod, Tracker::It] {
            let effect = if tracker == Tracker::It { 0x07 } else { 0x03 };
            let p = play(tracker, &[&[(-1, effect, 0x04)]], 6);
            assert!(p.automations.iter().all(|a| a.name != "Pitch"), "{tracker:?}");
        }
    }

    #[test]
    fn quirk_unified_slide_memory() {
        // IT: tone-portamento's parameter feeds the porta-up memory; XM keeps them apart.
        let it = play(Tracker::It, &[&[(60, 0x07, 0x10)], &[(72, 0x07, 0)], &[(-1, 0x06, 0)]], 6);
        let xm = play(Tracker::Xm, &[&[(60, 0x03, 0x10)], &[(72, 0x03, 0)], &[(-1, 0x01, 0)]], 6);
        let it_row = lane_row(&it, "Pitch", 2);
        assert!(it_row.last() > it_row.first(), "IT unified memory slides on: {it_row:?}");
        let xm_row = lane_row(&xm, "Pitch", 2);
        assert!((*xm_row.last().unwrap() - *xm_row.first().unwrap()).abs() < 0.01, "XM porta-up memory is empty: {xm_row:?}");
    }

    #[test]
    fn quirk_ft2_separate_porta_memory() {
        let xm = play(Tracker::Xm, &[&[(60, 0x01, 0x08)], &[(-1, 0x02, 0)]], 6);
        let md = play(Tracker::Mod, &[&[(60, 0x01, 0x08)], &[(-1, 0x02, 0)]], 6);
        let x = lane_row(&xm, "Pitch", 1);
        assert!((*x.last().unwrap() - *x.first().unwrap()).abs() < 0.01, "FT2's down memory is separate: {x:?}");
        let m = lane_row(&md, "Pitch", 1);
        assert!(m.last() < m.first(), "MOD shares the memory, so porta down slides: {m:?}");
    }

    #[test]
    fn quirk_fine_slides_are_one_shot() {
        let fine = play(Tracker::Mod, &[&[(60, 0x0E, 0x14)]], 6); // E14: fine porta up 4
        let regular = play(Tracker::Mod, &[&[(60, 0x01, 0x04)]], 6); // 104: porta up 4 each tick
        let f = lane_row(&fine, "Pitch", 0);
        assert!(f[0] > 0.0 && f.iter().all(|v| (*v - f[0]).abs() < 0.01), "fine slide applies once: {f:?}");
        let r = lane_row(&regular, "Pitch", 0);
        assert!(r.last() > r.first(), "a normal slide keeps moving: {r:?}");
    }

    #[test]
    fn quirk_fine_volume_slides() {
        // MOD EB4 and S3M DF4 are both fine volume down by 4: one step, then constant.
        for (tracker, effect) in [(Tracker::Mod, 0x0Eu8), (Tracker::S3m, 0x04u8)] {
            let param = if tracker == Tracker::Mod { 0xB4 } else { 0xF4 };
            let p = play(tracker, &[&[(60, effect, param)]], 6);
            let v = lane_row(&p, "Volume", 0);
            assert!(v[0] < 1.0 && v.iter().all(|x| (*x - v[0]).abs() < 0.01), "{tracker:?}: {v:?}");
        }
    }

    fn next_rand(state: &mut u64) -> u64 {
        *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *state >> 33
    }

    #[test]
    fn mutated_modules_do_not_panic() {
        // Deterministic truncations and byte flips of a small file of each family: never a panic.
        let mut rng = 0x1234_5678_9abc_def0u64;
        for base in [build_mod(), build_xm(), build_s3m(), build_it()] {
            for _ in 0..200 {
                let mut bytes = base.clone();
                let cut = (next_rand(&mut rng) as usize) % (bytes.len() + 1);
                bytes.truncate(cut);
                for _ in 0..4 {
                    if bytes.is_empty() {
                        break;
                    }
                    let at = (next_rand(&mut rng) as usize) % bytes.len();
                    bytes[at] ^= (next_rand(&mut rng) as u8) | 1;
                }
                let _ = import_module(&bytes);
            }
        }
    }

    #[test]
    fn tracker_quirk_tables_and_lfo_waveforms() {
        // Each tracker's own flags.
        assert!(Quirks::of(Tracker::Mod).protrack);
        assert!(!Quirks::of(Tracker::Mod).arp_memory);
        assert!(Quirks::of(Tracker::S3m).arp_memory);
        assert!(Quirks::of(Tracker::It).vibrato_half && Quirks::of(Tracker::It).vibrato_inverse);
        assert!(Quirks::of(Tracker::Xm).ft2_bugs);
        // The LFO: sine peaks, the bipolar MOD square, S3M's unipolar square, and FT2's inverted ramp.
        assert_eq!(lfo_value(Tracker::Mod, 0, 16, 1), 255.0);
        assert_eq!(lfo_value(Tracker::Mod, 2, 8, 1), 255.0);
        assert_eq!(lfo_value(Tracker::Mod, 2, 40, 1), -255.0);
        assert_eq!(lfo_value(Tracker::S3m, 2, 40, 1), 0.0);
        assert_eq!(lfo_value(Tracker::Xm, 1, 0, 1), 1.0); // FT2's ramp is upside down
        assert_eq!(lfo_value(Tracker::Mod, 1, 0, 1), -255.0);
    }

    #[test]
    fn the_volume_envelope_shapes_the_volume_curve() {
        let out = import_module(&build_xm()).unwrap();
        let p = &out.project;
        let volume = p.automations.iter().find(|a| a.name == "Volume").expect("volume lane");
        // the envelope's second point is silent: the curve reaches 0
        assert!(volume.points.iter().any(|&(_, v)| v < 1e-3));
        // and it falls from the note's start
        assert!(volume.points.last().unwrap().1 < volume.points[0].1);
    }
}
