//! Port of the pure parts of `src/core/PluginPresets.cpp`: VST2 `.fxp` / `.fxb` files, LYNX's own
//! plug-in preset text and the preset folder name. The plugin-facing bits (loading state through a
//! host, the audition) stay with the engine.

use std::collections::BTreeMap;

pub const EXTENSION: &str = ".lynxpreset";
pub const HEADER: &str = "LYNX plugin preset 1";

// "Play a note when a preset loads" (LYNX's own, off by default): after a preset is loaded into a
// hosted instrument while the song is stopped, a short C5 plays so the sound is heard at once.
pub const AUDITION_KEY: i32 = 60; // C5 in FL's octave numbering
pub const AUDITION_VELOCITY: f32 = 100.0 / 127.0; // FL's default note velocity
pub const AUDITION_DELAY_MS: i32 = 120; // after the load: plugins apply a preset over a few blocks
pub const AUDITION_LENGTH_MS: i32 = 450;

/// Never while the song plays or records (the song is the audition then), never for an effect.
pub fn audition_plays(option: bool, instrument: bool, playing: bool, recording: bool) -> bool {
    option && instrument && !playing && !recording
}

/// A hosted plug-in's saved state with its name and id (LYNX's own `.lynxpreset`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    pub name: String,
    pub plugin_name: String,
    pub plugin_id: String,
    pub format: String,
    pub state: Vec<u8>,
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n')
}

/// One line per value: a line break in a name would end it.
fn one_line(s: &str) -> String {
    trim(&s.replace(['\n', '\r'], " ")).to_string()
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let v = (chunk[0] as u32) << 16
            | (chunk.get(1).copied().unwrap_or(0) as u32) << 8
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(B64[(v >> 18) as usize & 63] as char);
        out.push(B64[(v >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(v >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[v as usize & 63] as char } else { '=' });
    }
    out
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0i32;
    for c in text.bytes() {
        if c == b'=' || c == b' ' || c == b'\r' || c == b'\n' {
            continue;
        }
        let at = B64.iter().position(|&b| b == c)? as u32;
        acc = (acc << 6) | at;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// The text form of a plug-in preset (see [`Preset`]).
pub fn to_text(p: &Preset) -> String {
    format!(
        "{HEADER}\nname = {}\nplugin = {}\nid = {}\nformat = {}\nstate = {}\n",
        one_line(&p.name),
        one_line(&p.plugin_name),
        one_line(&p.plugin_id),
        one_line(&p.format),
        base64_encode(&p.state)
    )
}

/// Reads [`to_text`]'s text; `None` when it is not a plug-in preset or has no state.
pub fn from_text(text: &str) -> Option<Preset> {
    let mut lines = text.split('\n');
    if trim(lines.next()?) != HEADER {
        return None;
    }
    let mut p = Preset::default();
    let mut has_state = false;
    for line in lines {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = trim(value);
        match trim(key) {
            "name" => p.name = value.to_string(),
            "plugin" => p.plugin_name = value.to_string(),
            "id" => p.plugin_id = value.to_string(),
            "format" => p.format = value.to_string(),
            "state" => {
                p.state = base64_decode(value)?;
                has_state = true;
            }
            _ => {}
        }
    }
    has_state.then_some(p)
}

/// The folder name for a plug-in's presets: path separators and reserved characters replaced, trimmed,
/// at most 64 characters (never cutting a UTF-8 character), `Plugin` when nothing is left.
pub fn folder_name_for(plugin_name: &str) -> String {
    let mut out = String::new();
    for c in plugin_name.chars() {
        if (c as u32) < 32 || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            out.push('_');
        } else {
            out.push(c);
        }
    }
    let mut out = trim(&out).to_string();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    if out.len() > 64 {
        out.truncate(64);
        while out.as_bytes().last().is_some_and(|b| b & 0xC0 == 0x80) {
            out.pop();
        }
        if out.as_bytes().last().is_some_and(|b| b & 0x80 != 0) {
            out.pop();
        }
        out = trim(&out).to_string();
    }
    if out.is_empty() { "Plugin".to_string() } else { out }
}

/// A VST2 program: its name (up to 27 characters) and normalised parameters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxProgram {
    pub name: String,
    pub params: Vec<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FxKind {
    /// `FxCk`: one program as parameter values.
    #[default]
    ParamProgram,
    /// `FPCh`: one program as the plug-in's opaque chunk.
    ChunkProgram,
    /// `FxBk`: every program as parameter values.
    ParamBank,
    /// `FBCh`: the whole bank as the plug-in's opaque chunk.
    ChunkBank,
}

/// A VST2 `.fxp` / `.fxb` file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxFile {
    pub kind: FxKind,
    /// The plug-in's 4-character VST2 unique id.
    pub plugin_id: i32,
    pub plugin_version: i32,
    /// Banks (version 2): the program that was selected.
    pub current_program: i32,
    /// Chunk banks: how many programs the plug-in said the bank holds.
    pub bank_programs: i32,
    /// Chunk programs.
    pub program_name: String,
    /// Parameter programs (1) and parameter banks (all).
    pub programs: Vec<FxProgram>,
    /// Chunk programs and banks.
    pub chunk: Vec<u8>,
}

impl FxFile {
    pub fn is_bank(&self) -> bool {
        matches!(self.kind, FxKind::ParamBank | FxKind::ChunkBank)
    }

    pub fn is_chunk(&self) -> bool {
        matches!(self.kind, FxKind::ChunkProgram | FxKind::ChunkBank)
    }
}

/// A 4-character id (`Syn1`) as the VST2 integer and back.
pub fn four_cc(text: &str) -> i32 {
    let b = text.as_bytes();
    let at = |k: usize| b.get(k).copied().unwrap_or(0) as u32;
    ((at(0) << 24) | (at(1) << 16) | (at(2) << 8) | at(3)) as i32
}

const CCNK: i32 = i32::from_be_bytes(*b"CcnK");
const FXCK: i32 = i32::from_be_bytes(*b"FxCk");
const FPCH: i32 = i32::from_be_bytes(*b"FPCh");
const FXBK: i32 = i32::from_be_bytes(*b"FxBk");
const FBCH: i32 = i32::from_be_bytes(*b"FBCh");
const MAX_PARAMS: i32 = 1 << 16;
const MAX_PROGRAMS: i32 = 1 << 14;

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, at: 0, ok: true }
    }

    fn i32(&mut self) -> i32 {
        if self.at + 4 > self.b.len() {
            self.ok = false;
            return 0;
        }
        let v = u32::from_be_bytes(self.b[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        v as i32
    }

    fn f32(&mut self) -> f32 {
        f32::from_bits(self.i32() as u32)
    }

    fn text(&mut self, n: usize) -> String {
        if self.at + n > self.b.len() {
            self.ok = false;
            return String::new();
        }
        let raw = &self.b[self.at..self.at + n];
        self.at += n;
        let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
        String::from_utf8_lossy(&raw[..end]).into_owned()
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        if self.at + n > self.b.len() {
            self.ok = false;
            return Vec::new();
        }
        let out = self.b[self.at..self.at + n].to_vec();
        self.at += n;
        out
    }
}

#[derive(Default)]
struct Writer {
    b: Vec<u8>,
}

impl Writer {
    fn i32(&mut self, v: i32) {
        self.b.extend_from_slice(&v.to_be_bytes());
    }

    fn f32(&mut self, f: f32) {
        self.i32(f.to_bits() as i32);
    }

    fn text(&mut self, s: &str, n: usize) {
        for i in 0..n {
            self.b.push(if i + 1 < n && i < s.len() { s.as_bytes()[i] } else { 0 });
        }
    }

    fn bytes(&mut self, v: &[u8]) {
        self.b.extend_from_slice(v);
    }

    fn patch_size(&mut self, size_field: usize) {
        let v = (self.b.len() - size_field - 4) as i32;
        self.b[size_field..size_field + 4].copy_from_slice(&v.to_be_bytes());
    }
}

/// One `FxProgram` after its `CcnK` magic.
fn read_program(r: &mut Reader<'_>, file: &mut FxFile) -> Option<(FxKind, FxProgram)> {
    if r.i32() != CCNK {
        return None;
    }
    r.i32(); // byteSize
    let magic = r.i32();
    r.i32(); // format version
    file.plugin_id = r.i32();
    file.plugin_version = r.i32();
    let num_params = r.i32();
    let mut program = FxProgram { name: r.text(28), ..Default::default() };
    if !r.ok || num_params < 0 || num_params > MAX_PARAMS {
        return None;
    }
    if magic == FXCK {
        for _ in 0..num_params {
            program.params.push(r.f32());
        }
        if !r.ok {
            return None;
        }
        return Some((FxKind::ParamProgram, program));
    }
    if magic == FPCH {
        let size = r.i32();
        if !r.ok || size < 0 {
            return None;
        }
        file.chunk = r.bytes(size as usize);
        if !r.ok {
            return None;
        }
        return Some((FxKind::ChunkProgram, program));
    }
    None
}

fn write_program(w: &mut Writer, file: &FxFile, program: &FxProgram, chunk: bool) {
    w.i32(CCNK);
    let size_field = w.b.len();
    w.i32(0);
    w.i32(if chunk { FPCH } else { FXCK });
    w.i32(1);
    w.i32(file.plugin_id);
    w.i32(file.plugin_version);
    w.i32(program.params.len() as i32);
    w.text(&program.name, 28);
    if chunk {
        w.i32(file.chunk.len() as i32);
        w.bytes(&file.chunk);
    } else {
        for &p in &program.params {
            w.f32(p);
        }
    }
    w.patch_size(size_field);
}

/// Parses a VST2 `.fxp` / `.fxb`; `None` for anything else or a truncated file.
pub fn parse_fx(bytes: &[u8]) -> Option<FxFile> {
    if bytes.len() < 12 {
        return None;
    }
    let mut r = Reader::new(bytes);
    let mut file = FxFile::default();
    r.i32(); // CcnK
    r.i32(); // byteSize
    let kind_magic = r.i32();
    if kind_magic == FXCK || kind_magic == FPCH {
        let mut r = Reader { b: bytes, at: 0, ok: true };
        let (kind, program) = read_program(&mut r, &mut file)?;
        file.kind = kind;
        if kind == FxKind::ChunkProgram {
            file.program_name = program.name;
        } else {
            file.programs.push(program);
        }
        return Some(file);
    }
    if kind_magic != FXBK && kind_magic != FBCH {
        return None;
    }
    let mut r = Reader::new(bytes);
    if r.i32() != CCNK {
        return None;
    }
    r.i32(); // byteSize
    r.i32(); // magic
    let version = r.i32();
    file.plugin_id = r.i32();
    file.plugin_version = r.i32();
    let num_programs = r.i32();
    if version >= 2 {
        file.current_program = r.i32();
        r.bytes(124);
    } else {
        r.bytes(128);
    }
    if !r.ok || num_programs < 0 || num_programs > MAX_PROGRAMS {
        return None;
    }
    if kind_magic == FBCH {
        file.kind = FxKind::ChunkBank;
        file.bank_programs = num_programs;
        let size = r.i32();
        if !r.ok || size < 0 {
            return None;
        }
        file.chunk = r.bytes(size as usize);
        if !r.ok {
            return None;
        }
        return Some(file);
    }
    file.kind = FxKind::ParamBank;
    let (id, version) = (file.plugin_id, file.plugin_version);
    for _ in 0..num_programs {
        let mut scratch = FxFile::default();
        let (kind, program) = read_program(&mut r, &mut scratch)?;
        if kind != FxKind::ParamProgram {
            return None;
        }
        file.programs.push(program);
    }
    file.plugin_id = id;
    file.plugin_version = version;
    Some(file)
}

/// Writes a VST2 `.fxp` / `.fxb`.
pub fn write_fx(file: &FxFile) -> Vec<u8> {
    let mut w = Writer::default();
    match file.kind {
        FxKind::ParamProgram => {
            let program = file.programs.first().cloned().unwrap_or_default();
            write_program(&mut w, file, &program, false);
        }
        FxKind::ChunkProgram => {
            let program = FxProgram { name: file.program_name.clone(), params: Vec::new() };
            write_program(&mut w, file, &program, true);
        }
        FxKind::ParamBank | FxKind::ChunkBank => {
            let chunk = file.kind == FxKind::ChunkBank;
            w.i32(CCNK);
            let size_field = w.b.len();
            w.i32(0);
            w.i32(if chunk { FBCH } else { FXBK });
            w.i32(2);
            w.i32(file.plugin_id);
            w.i32(file.plugin_version);
            w.i32(if chunk { file.bank_programs.max(1) } else { file.programs.len() as i32 });
            w.i32(file.current_program);
            w.bytes(&[0u8; 124]);
            if chunk {
                w.i32(file.chunk.len() as i32);
                w.bytes(&file.chunk);
            } else {
                for program in &file.programs {
                    write_program(&mut w, file, program, false);
                }
            }
            w.patch_size(size_field);
        }
    }
    w.b
}

/// The names of a bank's programs, as `parse_fx` read them.
pub fn program_names(file: &FxFile) -> Vec<String> {
    file.programs.iter().map(|p| p.name.clone()).collect()
}

/// A quick lookup of the values of a text preset, for callers that only need one field.
pub fn text_fields(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.split('\n') {
        if let Some((k, v)) = line.split_once('=') {
            out.insert(trim(k).to_string(), trim(v).to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from tests/PluginPresets162Tests.inc.
    #[test]
    fn preset_text_round_trip() {
        let p = Preset {
            name: "Warm pad\nsecond line".into(),
            plugin_name: "Surge XT".into(),
            plugin_id: "VST3-Surge XT-1a2b3c4d-5e6f7a8b".into(),
            format: "VST3".into(),
            state: (0..300).map(|i| (i * 7) as u8).collect(),
        };
        let text = to_text(&p);
        assert!(text.starts_with("LYNX plugin preset 1\n"));
        let back = from_text(&text).unwrap();
        assert_eq!(back.name, "Warm pad second line");
        assert_eq!(back.plugin_name, p.plugin_name);
        assert_eq!(back.plugin_id, p.plugin_id);
        assert_eq!(back.format, "VST3");
        assert_eq!(back.state, p.state);
        assert_eq!(from_text("LYNX preset 1\nengine = Facet EQ\nname = x\n"), None);
        assert_eq!(from_text("LYNX plugin preset 1\nname = no state\n"), None);
        assert_eq!(from_text("LYNX plugin preset 1\nstate = !!!\n"), None);
    }

    #[test]
    fn preset_folder_names() {
        assert_eq!(folder_name_for("Surge XT"), "Surge XT");
        assert_eq!(folder_name_for("A/B: \"x\"?"), "A_B_ _x__");
        assert_eq!(folder_name_for("  ...  "), "Plugin");
        assert_eq!(folder_name_for("name."), "name");
        assert_eq!(folder_name_for(&"x".repeat(100)).len(), 64);
    }

    #[test]
    fn audition_plays_only_when_safe() {
        // option on, instrument, stopped: plays
        assert!(audition_plays(true, true, false, false));
        // option off
        assert!(!audition_plays(false, true, false, false));
        // not an instrument
        assert!(!audition_plays(true, false, false, false));
        // playing or recording
        assert!(!audition_plays(true, true, true, false));
        assert!(!audition_plays(true, true, false, true));
        assert!(!audition_plays(true, true, true, true));
        // constants match the C++ header
        assert_eq!(AUDITION_KEY, 60);
        assert_eq!(AUDITION_DELAY_MS, 120);
        assert_eq!(AUDITION_LENGTH_MS, 450);
        assert!((AUDITION_VELOCITY - 100.0 / 127.0).abs() < 1.0e-6);
    }

    #[test]
    fn vst2_fxp_fxb_round_trip() {
        // a parameter program, byte for byte as the VST 2.4 layout says
        let prog = FxFile {
            kind: FxKind::ParamProgram,
            plugin_id: four_cc("Abcd"),
            plugin_version: 3,
            programs: vec![FxProgram { name: "Init".into(), params: vec![0.0, 0.25, 1.0] }],
            ..Default::default()
        };
        let bytes = write_fx(&prog);
        assert_eq!(bytes.len(), 56 + 3 * 4);
        assert_eq!(&bytes[..4], b"CcnK");
        assert_eq!(bytes[7] as usize, 56 + 12 - 8); // byteSize: everything after it
        assert_eq!(&bytes[8..12], b"FxCk");
        assert_eq!(&bytes[16..20], b"Abcd");
        let back = parse_fx(&bytes).unwrap();
        assert_eq!(back.kind, FxKind::ParamProgram);
        assert_eq!(back.plugin_id, prog.plugin_id);
        assert_eq!(back.plugin_version, 3);
        assert_eq!(back.programs.len(), 1);
        assert_eq!(back.programs[0].name, "Init");
        assert_eq!(back.programs[0].params, prog.programs[0].params);

        // an opaque chunk program
        let chunk = FxFile {
            kind: FxKind::ChunkProgram,
            plugin_id: 42,
            program_name: "A very long program name that is cut".into(),
            chunk: vec![1, 2, 3, 4, 5],
            ..Default::default()
        };
        let c = parse_fx(&write_fx(&chunk)).unwrap();
        assert_eq!(c.kind, FxKind::ChunkProgram);
        assert_eq!(c.chunk, chunk.chunk);
        assert_eq!(c.program_name.len(), 27);

        // banks: parameters and chunk
        let bank = FxFile {
            kind: FxKind::ParamBank,
            plugin_id: 7,
            current_program: 1,
            programs: vec![
                FxProgram { name: "One".into(), params: vec![0.1] },
                FxProgram { name: "Two".into(), params: vec![0.9] },
            ],
            ..Default::default()
        };
        let b = parse_fx(&write_fx(&bank)).unwrap();
        assert!(b.is_bank() && !b.is_chunk());
        assert_eq!(b.programs.len(), 2);
        assert_eq!(b.programs[1].name, "Two");
        assert_eq!(b.current_program, 1);
        assert_eq!(b.plugin_id, 7);
        assert_eq!(b.programs[1].params[0], 0.9);
        let cb = FxFile { kind: FxKind::ChunkBank, bank_programs: 128, chunk: vec![9; 1000], ..Default::default() };
        let cbb = parse_fx(&write_fx(&cb)).unwrap();
        assert_eq!(cbb.kind, FxKind::ChunkBank);
        assert_eq!(cbb.chunk.len(), 1000);
        assert_eq!(cbb.bank_programs, 128);

        // damaged files are refused, never read past their end
        let mut cut = write_fx(&bank);
        cut.truncate(cut.len() - 3);
        assert_eq!(parse_fx(&cut), None);
        assert_eq!(parse_fx(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(parse_fx(&[]), None);
    }
}
