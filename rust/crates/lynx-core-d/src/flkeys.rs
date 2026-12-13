//! FL Studio's FL Keys, model side: saved state, knob table, wavetable description (.wti), WAV info
//! and channel import. Port of the non-DSP part of `src/core/FlKeys.cpp` (the wavetable build and
//! the instrument stay in the DSP crates).

use std::collections::BTreeMap;

use lynx_core::cowvector::CowVector;
use lynx_core::song::channel::{ChannelDef, InstrumentKind, SampleZone};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub wavetable: String, // e.g. "Grand Piano"
    pub knobs: [i32; 15],   // raw knob values (ranges in knob_range)
}

pub fn parse_state(d: &[u8]) -> Option<State> {
    // u32 version (1 is the only one written; FL reads states below 2), the wavetable name (u8 length +
    // bytes), then the 15 knobs as int32
    if d.len() < 5 {
        return None;
    }
    let version = u32::from_le_bytes(d[0..4].try_into().unwrap());
    if version >= 2 {
        return None;
    }
    let n = d[4] as usize;
    if d.len() < 5 + n + 60 {
        return None;
    }
    let mut s = State::default();
    s.wavetable = String::from_utf8_lossy(&d[5..5 + n]).into_owned();
    if let Some(zero) = s.wavetable.find('\0') {
        s.wavetable.truncate(zero);
    }
    for i in 0..15 {
        let at = 5 + n + 4 * i;
        s.knobs[i] = i32::from_le_bytes(d[at..at + 4].try_into().unwrap());
    }
    Some(s)
}

pub fn write_state(s: &State) -> Vec<u8> {
    let mut d = vec![1, 0, 0, 0];
    let n = s.wavetable.len().min(255);
    d.push(n as u8);
    d.extend_from_slice(&s.wavetable.as_bytes()[..n]);
    for k in s.knobs {
        d.extend_from_slice(&k.to_le_bytes());
    }
    d
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnobRange {
    pub min: i32,
    pub max: i32,
    pub name: &'static str,
}

pub const KNOB_RANGE: [KnobRange; 15] = [
    KnobRange { min: -1000, max: 1000, name: "Decay" },
    KnobRange { min: -1000, max: 1000, name: "Release" },
    KnobRange { min: -1000, max: 1000, name: "Hardness" },
    KnobRange { min: -1000, max: 1000, name: "Vel > Hard" },
    KnobRange { min: 0, max: 1000, name: "Muffle" },
    KnobRange { min: 0, max: 2000, name: "Vel > Muffle" },
    KnobRange { min: -1000, max: 1000, name: "Vel sens" },
    KnobRange { min: 0, max: 2000, name: "Stereo" },
    KnobRange { min: -1000, max: 1000, name: "Tune" },
    KnobRange { min: 0, max: 500, name: "Detune" },
    KnobRange { min: -500, max: 500, name: "Stretch" },
    KnobRange { min: -1000, max: 1000, name: "Treble" },
    KnobRange { min: -1000, max: 1000, name: "Pan/Trem" },
    KnobRange { min: 0, max: 65536, name: "LFO rate" },
    KnobRange { min: 0, max: 1000, name: "Overdrive" },
];

#[derive(Clone, Debug, PartialEq)]
pub struct WtKeygroup {
    pub root: i32,
    pub high: i32,
    pub pos: i32,
    pub end: i32,
    pub loop_: i32,
    pub pos_set: bool,
    pub end_set: bool,
    pub loop_set: bool,
    pub can_loop: bool,
    pub file: i32,
    pub duplicate_of: i32,
}

impl Default for WtKeygroup {
    fn default() -> Self {
        Self {
            root: 60,
            high: 999,
            pos: 0,
            end: 0,
            loop_: 0,
            pos_set: false,
            end_set: false,
            loop_set: false,
            can_loop: true,
            file: -1,
            duplicate_of: -1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WtFile {
    pub loop_start: i32,
    pub loop_end: i32,
    pub scale: f32,
}

impl Default for WtFile {
    fn default() -> Self {
        Self { loop_start: -1, loop_end: -1, scale: 32768.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlKeysTable {
    pub raw: bool,
    pub resample: bool,
    pub sample_rate: f32,
    pub velocity_factor: f32,
    pub release_high_notes: bool,
    pub thresholds: Vec<i32>,
    pub keygroups: Vec<WtKeygroup>,
    pub files: Vec<WtFile>,
}

impl Default for FlKeysTable {
    fn default() -> Self {
        Self {
            raw: false,
            resample: true,
            sample_rate: 44100.0,
            velocity_factor: 1.0,
            release_high_notes: false,
            thresholds: Vec::new(),
            keygroups: Vec::new(),
            files: Vec::new(),
        }
    }
}

const TABLE_TAG: f32 = 69.0;

fn take(p: &[f32], i: &mut usize) -> Option<f32> {
    let v = *p.get(*i)?;
    *i += 1;
    Some(v)
}

fn take_int(p: &[f32], i: &mut usize) -> Option<i32> {
    let f = take(p, i)?;
    if !f.is_finite() {
        return None;
    }
    Some(f as i32)
}

impl FlKeysTable {
    pub fn encode(&self) -> Vec<f32> {
        let mut p = vec![
            TABLE_TAG,
            if self.raw { 1.0 } else { 0.0 },
            if self.resample { 1.0 } else { 0.0 },
            self.sample_rate,
            self.velocity_factor,
            if self.release_high_notes { 1.0 } else { 0.0 },
            self.thresholds.len() as f32,
        ];
        for &t in &self.thresholds {
            p.push(t as f32);
        }
        p.push(self.keygroups.len() as f32);
        for k in &self.keygroups {
            p.extend_from_slice(&[
                k.root as f32,
                k.high as f32,
                k.pos as f32,
                k.end as f32,
                k.loop_ as f32,
                ((k.pos_set as i32) | ((k.end_set as i32) << 1) | ((k.loop_set as i32) << 2) | ((k.can_loop as i32) << 3)) as f32,
                k.file as f32,
                k.duplicate_of as f32,
            ]);
        }
        p.push(self.files.len() as f32);
        for f in &self.files {
            p.extend_from_slice(&[f.loop_start as f32, f.loop_end as f32, f.scale]);
        }
        p
    }

    pub fn decode(p: &[f32]) -> Option<FlKeysTable> {
        let mut i = 0usize;
        let tag = take(p, &mut i)?;
        let raw = take(p, &mut i)?;
        let resample = take(p, &mut i)?;
        let mut t = FlKeysTable::default();
        t.sample_rate = take(p, &mut i)?;
        t.velocity_factor = take(p, &mut i)?;
        let release = take(p, &mut i)?;
        let mut n = take_int(p, &mut i)?;
        if tag != TABLE_TAG || !(1..=255).contains(&n) {
            return None;
        }
        t.raw = raw != 0.0;
        t.resample = resample != 0.0;
        t.release_high_notes = release != 0.0;
        t.thresholds = vec![0; n as usize];
        for v in &mut t.thresholds {
            *v = take_int(p, &mut i)?;
        }
        n = take_int(p, &mut i)?;
        if !(1..=4096).contains(&n) {
            return None;
        }
        t.keygroups = vec![WtKeygroup::default(); n as usize];
        for k in &mut t.keygroups {
            k.root = take_int(p, &mut i)?;
            k.high = take_int(p, &mut i)?;
            k.pos = take_int(p, &mut i)?;
            k.end = take_int(p, &mut i)?;
            k.loop_ = take_int(p, &mut i)?;
            let flags = take_int(p, &mut i)?;
            k.file = take_int(p, &mut i)?;
            k.duplicate_of = take_int(p, &mut i)?;
            k.pos_set = flags & 1 != 0;
            k.end_set = flags & 2 != 0;
            k.loop_set = flags & 4 != 0;
            k.can_loop = flags & 8 != 0;
        }
        n = take_int(p, &mut i)?;
        if !(0..=4096).contains(&n) {
            return None;
        }
        t.files = vec![WtFile::default(); n as usize];
        for f in &mut t.files {
            f.loop_start = take_int(p, &mut i)?;
            f.loop_end = take_int(p, &mut i)?;
            f.scale = take(p, &mut i)?;
        }
        Some(t)
    }
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

struct Ini {
    sections: BTreeMap<String, BTreeMap<String, String>>,
}

impl Ini {
    fn new(text: &str) -> Self {
        let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut section = String::new();
        for raw in text.split('\n') {
            let line = trim(raw);
            if line.len() >= 2 && line.starts_with('[') && line.ends_with(']') {
                section = lower(trim(&line[1..line.len() - 1]));
            } else if let Some(eq) = line.find('=') {
                if eq > 0 {
                    let keys = sections.entry(section.clone()).or_default();
                    let key = lower(trim(&line[..eq]));
                    // the first occurrence wins, as in a TStringList lookup
                    keys.entry(key).or_insert_with(|| trim(&line[eq + 1..]).to_string());
                }
            }
        }
        Self { sections }
    }

    fn find(&self, sec: &str, key: &str) -> Option<&String> {
        self.sections.get(sec)?.get(key)
    }

    fn text(&self, sec: &str, key: &str) -> String {
        self.find(sec, key).cloned().unwrap_or_default()
    }

    // ReadInteger: the value if it is an integer, else the default
    fn integer(&self, sec: &str, key: &str, fallback: i32) -> i32 {
        self.integer_present(sec, key, fallback).0
    }

    fn integer_present(&self, sec: &str, key: &str, fallback: i32) -> (i32, bool) {
        let Some(v) = self.find(sec, key) else { return (fallback, false) };
        if v.is_empty() {
            return (fallback, false);
        }
        match v.parse::<i64>() {
            Ok(x) => (x as i32, true),
            Err(_) => (fallback, false),
        }
    }

    fn real(&self, sec: &str, key: &str, fallback: f64) -> f32 {
        let Some(v) = self.find(sec, key) else { return fallback as f32 };
        if v.is_empty() {
            return fallback as f32;
        }
        match v.parse::<f64>() {
            Ok(x) => x as f32,
            Err(_) => fallback as f32,
        }
    }

    // an empty value gives the default, otherwise "true" (any case) is true and anything else false
    fn boolean(&self, sec: &str, key: &str, fallback: bool) -> bool {
        let Some(v) = self.find(sec, key) else { return fallback };
        if v.is_empty() {
            return fallback;
        }
        v.to_uppercase() == "TRUE"
    }
}

fn file_name_of(path: &str) -> &str {
    match path.rfind(['\\', '/', ':']) {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

pub fn parse_wti(text: &str, file_names: &mut Vec<String>) -> Option<FlKeysTable> {
    let ini = Ini::new(text);
    file_names.clear();
    let mut t = FlKeysTable { resample: true, sample_rate: 44100.0, velocity_factor: 1.0, ..Default::default() };
    let count = ini.integer("info", "samples", 0);
    let sample_file = ini.text("info", "samplefile");
    let kind = lower(&ini.text("info", "filetype"));
    let mut sub = ini.text("info", "path");
    if !sub.is_empty() && !sub.ends_with('\\') {
        sub.push('\\');
    }
    t.velocity_factor = ini.real("info", "velocityfactor", 1.0);
    t.release_high_notes = ini.boolean("info", "releasehighnotes", false);
    t.resample = ini.boolean("info", "resample", true);
    let can_loop = ini.boolean("info", "canloop", true);
    t.sample_rate = ini.real("info", "samplerate", 44100.0);
    if !(1..=4096).contains(&count) {
        return None;
    }

    // the two layouts FL's own wavetables use: one raw file for every keygroup, or one WAV per keygroup
    if kind == "raw" && !sample_file.is_empty() {
        t.raw = true;
        file_names.push(format!("{sub}{sample_file}"));
        t.files.push(WtFile::default());
    } else if kind != "riff" || !sample_file.is_empty() {
        return None;
    }

    let mut root = 60;
    let mut high = 999;
    let mut names: Vec<String> = Vec::new();
    for i in 0..count {
        let sec = format!("sample{i}");
        let mut k = WtKeygroup { can_loop: true, file: -1, duplicate_of: -1, ..Default::default() };
        let name = ini.text(&sec, "name");
        if !t.raw && !name.is_empty() {
            let key = lower(file_name_of(&name));
            for j in 0..i as usize {
                if names[j] == key {
                    k.duplicate_of = j as i32;
                    break;
                }
            }
            if k.duplicate_of < 0 {
                k.file = file_names.len() as i32;
                file_names.push(format!("{sub}{name}"));
                t.files.push(WtFile::default());
            }
        }
        names.push(lower(file_name_of(&name)));
        k.root = ini.integer(&sec, "root", -1);
        if k.root == -1 {
            k.root = root;
        }
        k.high = ini.integer(&sec, "high", 0);
        if k.high == -1 {
            k.high = high;
        }
        root = k.root;
        high = k.high;
        let (pos, pos_set) = ini.integer_present(&sec, "pos", 0);
        k.pos = pos;
        k.pos_set = pos_set;
        let (end, end_set) = ini.integer_present(&sec, "end", 0);
        k.end = end;
        k.end_set = end_set;
        let (loop_, loop_set) = ini.integer_present(&sec, "loop", 0);
        k.loop_ = loop_;
        k.loop_set = loop_set;
        k.can_loop = can_loop && ini.boolean(&sec, "canloop", true);
        t.keygroups.push(k);
    }
    if !t.raw && t.files.is_empty() {
        return None;
    }

    let mut layers = ini.integer("velocitylayers", "count", 1) & 0xFF;
    if layers == 0 {
        layers = 1;
    }
    for l in 0..layers {
        t.thresholds.push(ini.integer("velocitylayers", &l.to_string(), 0x80));
    }
    t.thresholds[0] = 0;
    Some(t)
}

pub fn wav_file_info(w: &[u8]) -> WtFile {
    let mut f = WtFile::default();
    if w.len() < 12 || &w[0..4] != b"RIFF" || &w[8..12] != b"WAVE" {
        return f;
    }
    let mut pos = 12;
    while pos + 8 <= w.len() {
        let size = u32::from_le_bytes(w[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &w[pos + 8..];
        let available = size.min(w.len() - pos - 8);
        let tag = &w[pos..pos + 4];
        if tag == b"fmt " && available >= 2 {
            let format = u16::from_le_bytes([body[0], body[1]]);
            if matches!(format, 0x674F | 0x6750 | 0x6751) {
                f.scale = 32767.0;
            }
        } else if tag == b"smpl" && available >= 36 + 24 {
            let loops = u32::from_le_bytes(body[28..32].try_into().unwrap());
            let start = u32::from_le_bytes(body[36 + 8..36 + 12].try_into().unwrap());
            let end = u32::from_le_bytes(body[36 + 12..36 + 16].try_into().unwrap());
            if loops > 0 && start < 0x7fff_ffff && end < 0x7fff_ffff {
                f.loop_start = start as i32;
                f.loop_end = end as i32;
            }
        }
        pos += 8 + size + (size & 1);
    }
    f
}

fn wav16_mono(raw: &[u8], sample_rate: i32) -> Vec<u8> {
    // FL reads whole 16-bit samples
    let bytes = (raw.len() & !1) as u32;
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
    wav.extend_from_slice(&raw[..bytes as usize]);
    wav
}

// Fills an imported channel: `state` is the 0xD5 record, `wavetables` the FL Keys\Wavtables folder.
// False: leave the channel as it is.
pub fn import_channel(
    def: &mut ChannelDef,
    state: &[u8],
    wavetables: &str,
    read_file: impl Fn(&str) -> Vec<u8>,
    existing: impl Fn(&str) -> String,
    save_embedded: Option<impl Fn(&[u8], &str) -> String>,
) -> bool {
    let Some(s) = parse_state(state) else { return false };
    if s.wavetable.is_empty() || s.wavetable.contains(['\\', '/', ':']) {
        return false;
    }
    let mut wti_bytes = read_file(&format!("{wavetables}\\{}.wti", s.wavetable));
    if wti_bytes.is_empty() {
        // a wavetable this installation doesn't ship: the folder's default.wti names the one FL Keys loads
        let def = read_file(&format!("{wavetables}\\default.wti"));
        let text = String::from_utf8_lossy(&def);
        if let Some(at) = text.find("file=") {
            let rest = &text[at + 5..];
            let end = rest.find(['\r', '\n']).unwrap_or(rest.len());
            let name = &rest[..end];
            if !name.is_empty() && !name.contains(['\\', '/', ':']) {
                wti_bytes = read_file(&format!("{wavetables}\\{name}"));
            }
        }
    }
    let mut names = Vec::new();
    let mut table = match parse_wti(&String::from_utf8_lossy(&wti_bytes), &mut names) {
        Some(t) => t,
        None => return false,
    };
    let mut zones = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let full = format!("{wavetables}\\{name}");
        let mut z = SampleZone::default();
        if table.raw {
            let raw = read_file(&full);
            let Some(save) = &save_embedded else { return false };
            if raw.len() < 2 {
                return false;
            }
            let rate = table.sample_rate.clamp(8000.0, 192000.0) as i32;
            z.path = save(&wav16_mono(&raw, rate), &format!("FL Keys {}", s.wavetable));
        } else {
            z.path = existing(&full);
            if !z.path.is_empty() {
                let info = wav_file_info(&read_file(&z.path));
                if let Some(f) = table.files.get_mut(i) {
                    *f = info;
                }
            }
        }
        if z.path.is_empty() {
            return false;
        }
        zones.push(z);
    }
    def.instrument = InstrumentKind::Flkeys;
    def.zones = zones;
    def.model_params = table.encode();
    def.plugin_state = CowVector::from_vec(state.to_vec());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_roundtrip() {
        let mut s = State { wavetable: "Grand Piano".into(), ..Default::default() };
        s.knobs[0] = -123;
        s.knobs[14] = 456;
        let bytes = write_state(&s);
        assert_eq!(bytes.len(), 4 + 1 + 11 + 60);
        assert_eq!(parse_state(&bytes), Some(s));
    }

    #[test]
    fn state_rejects_bad_versions_and_short_data() {
        assert_eq!(parse_state(&[]), None);
        let mut s = State::default();
        s.wavetable = "x".into();
        let mut bytes = write_state(&s);
        bytes[0] = 2;
        assert_eq!(parse_state(&bytes), None);
        assert_eq!(parse_state(&[1, 0, 0, 0, 3, b'a']), None);
    }

    #[test]
    fn table_encode_decode_roundtrip() {
        let t = FlKeysTable {
            raw: false,
            resample: true,
            sample_rate: 44100.0,
            velocity_factor: 0.9,
            release_high_notes: true,
            thresholds: vec![0, 64],
            keygroups: vec![
                WtKeygroup { root: 60, high: 70, pos: 1, end: 2, loop_: 3, pos_set: true, can_loop: true, file: 0, duplicate_of: -1, ..Default::default() },
                WtKeygroup { root: 71, high: 127, file: 1, duplicate_of: 0, ..Default::default() },
            ],
            files: vec![WtFile { loop_start: 5, loop_end: 6, scale: 32768.0 }],
        };
        let p = t.encode();
        assert_eq!(FlKeysTable::decode(&p), Some(t));
    }

    #[test]
    fn table_decode_rejects_bad_tag_and_counts() {
        assert_eq!(FlKeysTable::decode(&[]), None);
        let t = FlKeysTable { thresholds: vec![0], keygroups: vec![WtKeygroup::default()], ..Default::default() };
        let mut p = t.encode();
        p[0] = 1.0;
        assert_eq!(FlKeysTable::decode(&p), None);
        let mut p = t.encode();
        p[6] = 0.0; // no thresholds
        assert_eq!(FlKeysTable::decode(&p), None);
    }

    #[test]
    fn wti_riff_layout() {
        let text = "[info]\nsamples=2\nfiletype=riff\nsamplerate=48000\nvelocityfactor=0.5\n\n[velocitylayers]\ncount=2\n0=0\n1=100\n\n[sample0]\nname=a.wav\nroot=60\nhigh=63\npos=10\n\n[sample1]\nname=b.wav\nroot=64\nhigh=127\n";
        let mut names = Vec::new();
        let t = parse_wti(text, &mut names).unwrap();
        assert!(!t.raw);
        assert_eq!(t.sample_rate, 48000.0);
        assert_eq!(t.velocity_factor, 0.5);
        assert_eq!(names, vec!["a.wav", "b.wav"]);
        assert_eq!(t.files.len(), 2);
        assert_eq!(t.keygroups[0].root, 60);
        assert!(t.keygroups[0].pos_set);
        assert_eq!(t.keygroups[1].root, 64);
        assert_eq!(t.thresholds, vec![0, 100]);
    }

    #[test]
    fn wti_raw_layout_and_defaults() {
        let text = "[info]\nsamples=1\nfiletype=raw\nsamplefile=raw.dat\npath=sub\n[sample0]\nroot=61\n";
        let mut names = Vec::new();
        let t = parse_wti(text, &mut names).unwrap();
        assert!(t.raw);
        assert_eq!(names, vec!["sub\\raw.dat"]);
        assert_eq!(t.files.len(), 1);
        assert_eq!(t.thresholds, vec![0]);
        assert_eq!(t.keygroups[0].high, 0); // a missing high defaults to 0, as in FL
    }

    #[test]
    fn wti_rejects_unsupported_layouts() {
        let mut names = Vec::new();
        assert_eq!(parse_wti("[info]\nsamples=1\nfiletype=mda", &mut names), None);
        assert_eq!(parse_wti("[info]\nsamples=0\nfiletype=riff", &mut names), None);
        assert_eq!(parse_wti("[info]\nsamples=1\nfiletype=riff", &mut names), None); // no sample file
        let text = "[info]\nsamples=1\nfiletype=riff\n[sample0]\nname=a.wav\n";
        assert!(parse_wti(text, &mut names).is_some());
    }

    #[test]
    fn ini_first_occurrence_wins() {
        let ini = Ini::new("[A]\nx=1\nx=2\ny=hello\n[ a ]\nz=true\n");
        assert_eq!(ini.integer("a", "x", 0), 1);
        assert_eq!(ini.text("a", "y"), "hello");
        assert!(ini.boolean("a", "z", false));
        assert_eq!(ini.integer("a", "missing", 7), 7);
    }

    #[test]
    fn wav_info_reads_loop_and_ogg_scale() {
        let mut w = b"RIFF".to_vec();
        w.extend_from_slice(&0u32.to_le_bytes());
        w.extend_from_slice(b"WAVE");
        // fmt with an Ogg-ish format tag
        w.extend_from_slice(b"fmt ");
        w.extend_from_slice(&18u32.to_le_bytes());
        w.extend_from_slice(&0x674Fu16.to_le_bytes());
        w.extend_from_slice(&[0u8; 16]);
        // smpl with one loop
        w.extend_from_slice(b"smpl");
        w.extend_from_slice(&60u32.to_le_bytes());
        let mut smpl = vec![0u8; 60];
        smpl[28..32].copy_from_slice(&1u32.to_le_bytes());
        smpl[36 + 8..36 + 12].copy_from_slice(&100u32.to_le_bytes());
        smpl[36 + 12..36 + 16].copy_from_slice(&200u32.to_le_bytes());
        w.extend_from_slice(&smpl);
        let f = wav_file_info(&w);
        assert_eq!(f.scale, 32767.0);
        assert_eq!(f.loop_start, 100);
        assert_eq!(f.loop_end, 200);
    }

    #[test]
    fn import_channel_uses_default_wti() {
        use std::collections::HashMap;
        let mut files: HashMap<String, String> = HashMap::new();
        files.insert("W\\default.wti".into(), "[default]\r\nfile=mda piano.wti\r\n".into());
        files.insert(
            "W\\mda piano.wti".into(),
            "[info]\r\nname=mda\r\nsamples=1\r\nfiletype=riff\r\nsamplerate=44100\r\n\r\n[velocitylayers]\r\ncount=1\r\n0=0\r\n\r\n[sample0]\r\nname=a.wav\r\nroot=60\r\nhigh=127\r\n".into(),
        );
        let files = std::cell::RefCell::new(files);
        let read = |p: &str| files.borrow().get(p).map(|s| s.as_bytes().to_vec()).unwrap_or_default();
        let existing = |p: &str| p.to_string();
        let st = State { wavetable: "Piano".into(), ..Default::default() };
        let state = write_state(&st);
        let mut def = ChannelDef::default();
        assert!(import_channel(&mut def, &state, "W", &read, existing, None::<fn(&[u8], &str) -> String>));
        assert_eq!(def.instrument, InstrumentKind::Flkeys);
        assert_eq!(def.zones.len(), 1);
        assert_eq!(def.zones[0].path, "W\\a.wav");
        assert!(!def.model_params.is_empty());
        assert_eq!(def.plugin_state.as_slice(), state.as_slice());
        files.borrow_mut().remove("W\\default.wti");
        let mut none = ChannelDef::default();
        assert!(!import_channel(&mut none, &state, "W", &read, existing, None::<fn(&[u8], &str) -> String>));
    }

    #[test]
    fn import_channel_raw_saves_embedded() {
        let read = |p: &str| -> Vec<u8> {
            if p == "W\\raw.wti" {
                b"[info]\nsamples=1\nfiletype=raw\nsamplefile=raw.dat\n[sample0]\nroot=60\n".to_vec()
            } else if p == "W\\raw.dat" {
                vec![1, 2, 3, 4, 5]
            } else {
                Vec::new()
            }
        };
        let existing = |_: &str| String::new();
        let save = |data: &[u8], _: &str| {
            assert_eq!(data.len(), 44 + 4);
            "saved.wav".to_string()
        };
        let st = State { wavetable: "raw".into(), ..Default::default() };
        let mut def = ChannelDef::default();
        assert!(import_channel(&mut def, &write_state(&st), "W", read, existing, Some(save)));
        assert_eq!(def.zones[0].path, "saved.wav");
    }

    #[test]
    fn import_channel_rejects_bad_wavetable_name() {
        let mut def = ChannelDef::default();
        let st = State { wavetable: "a/b".into(), ..Default::default() };
        assert!(!import_channel(&mut def, &write_state(&st), "W", |_| Vec::new(), |_| String::new(), None::<fn(&[u8], &str) -> String>));
    }
}
