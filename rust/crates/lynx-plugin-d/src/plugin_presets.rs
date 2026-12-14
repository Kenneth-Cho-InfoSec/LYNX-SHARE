//! Port of `src/core/PluginPresets.{h,cpp}`: presets of hosted (third-party) plugins (round 162d, issue #8).
//!
//! LYNX keeps its own preset file for any plugin format (the plugin's whole saved state as a small text file,
//! `[`to_text`]` / `[`from_text`]`, extension `.lynxpreset`), and reads / writes VST2's standard `.fxp` / `.fxb`
//! files (`[`parse_fx`]` / `[`write_fx`]`, the publicly documented big-endian layout). VST3's `.vstpreset` goes
//! through the VST3 host itself. Pure logic, no JUCE.

pub const EXTENSION: &str = ".lynxpreset";
pub const HEADER: &str = "LYNX plugin preset 1";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    pub name: String,       // the preset's name
    pub plugin_name: String, // "Surge XT"
    pub plugin_id: String,   // PluginRef::id of the plugin it was saved from
    pub format: String,     // "VST3", "CLAP"… (informative)
    pub state: Vec<u8>,     // what the plugin returned when it was saved
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for i in (0..data.len()).step_by(3) {
        let v = (data[i] as u32) << 16
            | if i + 1 < data.len() { (data[i + 1] as u32) << 8 } else { 0 }
            | if i + 2 < data.len() { data[i + 2] as u32 } else { 0 };
        out.push(B64[((v >> 18) & 63) as usize] as char);
        out.push(B64[((v >> 12) & 63) as usize] as char);
        out.push(if i + 1 < data.len() { B64[((v >> 6) & 63) as usize] as char } else { '=' });
        out.push(if i + 2 < data.len() { B64[(v & 63) as usize] as char } else { '=' });
    }
    out
}

fn base64_decode(text: &str, out: &mut Vec<u8>) -> bool {
    out.clear();
    let (mut acc, mut bits) = (0u32, 0i32);
    for c in text.bytes() {
        if c == b'=' || c == b' ' || c == b'\r' || c == b'\n' {
            continue;
        }
        let Some(at) = B64.iter().position(|&b| b == c) else { return false };
        acc = (acc << 6) | at as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    true
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

// one line per value: a newline in a name would end it
fn one_line(s: &str) -> String {
    trim(&s.replace(['\n', '\r'], " ")).to_string()
}

pub fn to_text(preset: &Preset) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');
    out.push_str(&format!("name = {}\n", one_line(&preset.name)));
    out.push_str(&format!("plugin = {}\n", one_line(&preset.plugin_name)));
    out.push_str(&format!("id = {}\n", one_line(&preset.plugin_id)));
    out.push_str(&format!("format = {}\n", one_line(&preset.format)));
    out.push_str(&format!("state = {}\n", base64_encode(&preset.state)));
    out
}

/// `None` when the text is not a plugin preset (e.g. a preset of one of LYNX's own engines) or has no state.
pub fn from_text(text: &str) -> Option<Preset> {
    let mut lines = text.lines();
    if trim(lines.next()?) != HEADER {
        return None;
    }
    let mut p = Preset::default();
    let mut has_state = false;
    for line in lines {
        let Some(eq) = line.find('=') else { continue };
        let key = trim(&line[..eq]);
        let value = trim(&line[eq + 1..]);
        match key {
            "name" => p.name = value.to_string(),
            "plugin" => p.plugin_name = value.to_string(),
            "id" => p.plugin_id = value.to_string(),
            "format" => p.format = value.to_string(),
            "state" => has_state = base64_decode(value, &mut p.state),
            _ => {}
        }
    }
    if !has_state { None } else { Some(p) }
}

/// The folder name for a plugin's presets (a plugin name made safe: no path separators or reserved characters,
/// trimmed, at most 64 characters; "Plugin" when nothing is left).
pub fn folder_name_for(plugin_name: &str) -> String {
    let mut out = String::new();
    for c in plugin_name.chars() {
        let u = c as u32;
        if u < 32 || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            out.push('_');
        } else {
            out.push(c);
        }
    }
    let mut out = trim(&out).to_string();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    // Windows drops trailing dots and spaces; the byte cut below must not split a UTF-8 character
    if out.len() > 64 {
        out.truncate(64);
        while out.bytes().last().map(|b| b & 0xc0 == 0x80).unwrap_or(false) {
            out.pop();
        }
        if out.bytes().last().map(|b| b & 0x80 != 0).unwrap_or(false) {
            out.pop();
        }
        out = trim(&out).to_string();
    }
    if out.is_empty() { "Plugin".to_string() } else { out }
}

// --- VST2 .fxp / .fxb -----------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxProgram {
    pub name: String,        // up to 27 characters
    pub params: Vec<f32>,    // normalised 0..1
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FxKind {
    #[default]
    ParamProgram, // FxCk: one program as parameter values
    ChunkProgram, // FPCh: one program as the plugin's opaque chunk
    ParamBank,    // FxBk: every program as parameter values
    ChunkBank,    // FBCh: the whole bank as the plugin's opaque chunk
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxFile {
    pub kind: FxKind,
    pub plugin_id: i32,       // the plugin's 4-character VST2 unique id
    pub plugin_version: i32,
    pub current_program: i32, // banks (version 2): the program that was selected
    pub bank_programs: i32,   // chunk banks: how many programs the plugin said the bank holds
    pub program_name: String, // chunk programs
    pub programs: Vec<FxProgram>, // param programs (1) and param banks (all)
    pub chunk: Vec<u8>,       // chunk programs and banks
}

impl FxFile {
    pub fn is_bank(&self) -> bool {
        matches!(self.kind, FxKind::ParamBank | FxKind::ChunkBank)
    }
    pub fn is_chunk(&self) -> bool {
        matches!(self.kind, FxKind::ChunkProgram | FxKind::ChunkBank)
    }
}

const MAX_PARAMS: i32 = 1 << 16;
const MAX_PROGRAMS: i32 = 1 << 14;

fn four_cc_bytes(t: &[u8]) -> i32 {
    let at = |i: usize| t.get(i).copied().unwrap_or(0) as u32;
    ((at(0) << 24) | (at(1) << 16) | (at(2) << 8) | at(3)) as i32
}

/// A 4-character id ('Syn1') as an int and back (VST2 unique ids are often printable).
pub fn four_cc(text: &str) -> i32 {
    four_cc_bytes(text.as_bytes())
}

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
        let v = (self.b[self.at] as u32) << 24
            | (self.b[self.at + 1] as u32) << 16
            | (self.b[self.at + 2] as u32) << 8
            | self.b[self.at + 3] as u32;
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
        let mut s = &self.b[self.at..self.at + n];
        self.at += n;
        if let Some(z) = s.iter().position(|&c| c == 0) {
            s = &s[..z];
        }
        String::from_utf8_lossy(s).into_owned()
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

struct Writer {
    b: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self { b: Vec::new() }
    }
    fn i32(&mut self, v: i32) {
        self.b.extend_from_slice(&(v as u32).to_be_bytes());
    }
    fn f32(&mut self, f: f32) {
        self.i32(f.to_bits() as i32);
    }
    fn text(&mut self, s: &str, n: usize) {
        let s = s.as_bytes();
        for i in 0..n {
            self.b.push(if i + 1 < n && i < s.len() { s[i] } else { 0 });
        }
    }
    fn bytes(&mut self, v: &[u8]) {
        self.b.extend_from_slice(v);
    }
    // the chunk's byteSize field, once everything after it is written
    fn patch_size(&mut self, size_field: usize) {
        let v = (self.b.len() - size_field - 4) as i32;
        self.patch(size_field, v);
    }
    fn patch(&mut self, at: usize, v: i32) {
        self.b[at..at + 4].copy_from_slice(&(v as u32).to_be_bytes());
    }
}

// one fxProgram after its CcnK magic
fn read_program(r: &mut Reader, file: &mut FxFile) -> Option<(FxKind, FxProgram)> {
    let ccnk = four_cc("CcnK");
    let fxck = four_cc("FxCk");
    let fpch = four_cc("FPCh");
    if r.i32() != ccnk {
        return None;
    }
    r.i32(); // byteSize
    let magic = r.i32();
    r.i32(); // format version
    file.plugin_id = r.i32();
    file.plugin_version = r.i32();
    let num_params = r.i32();
    let mut program = FxProgram { name: r.text(28), params: Vec::new() };
    if !r.ok || num_params < 0 || num_params > MAX_PARAMS {
        return None;
    }
    if magic == fxck {
        program.params.reserve(num_params as usize);
        for _ in 0..num_params {
            program.params.push(r.f32());
        }
        if !r.ok {
            return None;
        }
        return Some((FxKind::ParamProgram, program));
    }
    if magic == fpch {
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
    let ccnk = four_cc("CcnK");
    let fxck = four_cc("FxCk");
    let fpch = four_cc("FPCh");
    w.i32(ccnk);
    let size_field = w.b.len();
    w.i32(0);
    w.i32(if chunk { fpch } else { fxck });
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

pub fn parse_fx(bytes: &[u8]) -> Option<FxFile> {
    let ccnk = four_cc("CcnK");
    let fxck = four_cc("FxCk");
    let fpch = four_cc("FPCh");
    let fxbk = four_cc("FxBk");
    let fbch = four_cc("FBCh");

    let mut r = Reader::new(bytes);
    let mut file = FxFile::default();
    if bytes.len() < 12 {
        return None;
    }
    let magic = Reader::new(&bytes[8..]).i32();
    if magic == fxck || magic == fpch {
        let (kind, program) = read_program(&mut r, &mut file)?;
        file.kind = kind;
        if file.kind == FxKind::ChunkProgram {
            file.program_name = program.name;
        } else {
            file.programs.push(program);
        }
        return Some(file);
    }
    if magic != fxbk && magic != fbch {
        return None;
    }

    if r.i32() != ccnk {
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
    if magic == fbch {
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
    let (id, ver) = (file.plugin_id, file.plugin_version);
    for _ in 0..num_programs {
        let mut scratch = FxFile::default();
        let (kind, program) = read_program(&mut r, &mut scratch)?;
        if kind != FxKind::ParamProgram {
            return None;
        }
        file.programs.push(program);
    }
    file.plugin_id = id;
    file.plugin_version = ver;
    Some(file)
}

pub fn write_fx(file: &FxFile) -> Vec<u8> {
    let ccnk = four_cc("CcnK");
    let fxbk = four_cc("FxBk");
    let fbch = four_cc("FBCh");
    let mut w = Writer::new();
    match file.kind {
        FxKind::ParamProgram => {
            let empty = FxProgram::default();
            write_program(&mut w, file, file.programs.first().unwrap_or(&empty), false);
        }
        FxKind::ChunkProgram => {
            write_program(&mut w, file, &FxProgram { name: file.program_name.clone(), params: Vec::new() }, true);
        }
        FxKind::ParamBank | FxKind::ChunkBank => {
            let chunk = file.kind == FxKind::ChunkBank;
            w.i32(ccnk);
            let size_field = w.b.len();
            w.i32(0);
            w.i32(if chunk { fbch } else { fxbk });
            w.i32(2);
            w.i32(file.plugin_id);
            w.i32(file.plugin_version);
            w.i32(if chunk { file.bank_programs.max(1) } else { file.programs.len() as i32 });
            w.i32(file.current_program);
            for _ in 0..124 {
                w.b.push(0);
            }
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

// Round 190ao (pain point 13; LYNX's own, off by default): "Play a note when a preset loads". After a preset is
// loaded into a hosted instrument while the song is stopped, a short C5 plays so the sound is heard at once. Never
// while the song plays or records (the song is the audition then), never for an effect.
pub const AUDITION_KEY: i32 = 60; // C5 in FL's octave numbering
pub const AUDITION_VELOCITY: f32 = 100.0 / 127.0; // FL's default note velocity
pub const AUDITION_DELAY_MS: i32 = 120; // after the load: plugins apply a preset over a few blocks
pub const AUDITION_LENGTH_MS: i32 = 450;

pub fn audition_plays(option: bool, instrument: bool, playing: bool, recording: bool) -> bool {
    option && instrument && !playing && !recording
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/PluginPresets162Tests.inc: plugin_preset_text_round_trip_round162
    #[test]
    fn text_round_trip() {
        let mut p = Preset::default();
        p.name = "Warm pad\nsecond line".to_string();
        p.plugin_name = "Surge XT".to_string();
        p.plugin_id = "VST3-Surge XT-1a2b3c4d-5e6f7a8b".to_string();
        p.format = "VST3".to_string();
        for i in 0..300u32 {
            p.state.push((i * 7) as u8);
        }
        let text = to_text(&p);
        assert!(text.starts_with("LYNX plugin preset 1\n"));
        let back = from_text(&text).unwrap();
        assert_eq!(back.name, "Warm pad second line"); // one line per value
        assert_eq!(back.plugin_name, p.plugin_name);
        assert_eq!(back.plugin_id, p.plugin_id);
        assert_eq!(back.format, "VST3");
        assert_eq!(back.state, p.state);
        // a preset of one of LYNX's own engines is not a plugin preset (same extension, other first line)
        assert!(from_text("LYNX preset 1\nengine = Facet EQ\nname = x\n").is_none());
        assert!(from_text("LYNX plugin preset 1\nname = no state\n").is_none());
    }

    // tests/PluginPresets162Tests.inc: plugin_preset_folder_names_round162
    #[test]
    fn folder_names() {
        assert_eq!(folder_name_for("Surge XT"), "Surge XT");
        assert_eq!(folder_name_for("A/B: \"x\"?"), "A_B_ _x__");
        assert_eq!(folder_name_for("  ...  "), "Plugin");
        assert_eq!(folder_name_for("name."), "name");
        assert_eq!(folder_name_for(&"x".repeat(100)).len(), 64);
    }

    // tests/PluginPresets162Tests.inc: vst2_fxp_fxb_round_trip_round162
    #[test]
    fn vst2_fxp_fxb_round_trip() {
        // a parameter program, byte for byte as the VST 2.4 layout says
        let mut prog = FxFile::default();
        prog.kind = FxKind::ParamProgram;
        prog.plugin_id = four_cc("Abcd");
        prog.plugin_version = 3;
        prog.programs.push(FxProgram { name: "Init".to_string(), params: vec![0.0, 0.25, 1.0] });
        let bytes = write_fx(&prog);
        assert_eq!(bytes.len(), 56 + 3 * 4);
        assert_eq!(&bytes[0..4], b"CcnK");
        assert_eq!(bytes[7], (56 + 12 - 8) as u8); // byteSize: everything after it
        assert_eq!(&bytes[8..12], b"FxCk");
        assert_eq!(bytes[16], b'A');
        assert_eq!(bytes[19], b'd');
        let back = parse_fx(&bytes).unwrap();
        assert_eq!(back.kind, FxKind::ParamProgram);
        assert_eq!(back.plugin_id, prog.plugin_id);
        assert_eq!(back.plugin_version, 3);
        assert_eq!(back.programs.len(), 1);
        assert_eq!(back.programs[0].name, "Init");
        assert_eq!(back.programs[0].params, prog.programs[0].params);

        // an opaque chunk program
        let mut chunk = FxFile::default();
        chunk.kind = FxKind::ChunkProgram;
        chunk.plugin_id = 42;
        chunk.program_name = "A very long program name that is cut".to_string();
        chunk.chunk = vec![1, 2, 3, 4, 5];
        let c = parse_fx(&write_fx(&chunk)).unwrap();
        assert_eq!(c.kind, FxKind::ChunkProgram);
        assert_eq!(c.chunk, chunk.chunk);
        assert_eq!(c.program_name.len(), 27);

        // banks: parameters and chunk
        let mut bank = FxFile::default();
        bank.kind = FxKind::ParamBank;
        bank.plugin_id = 7;
        bank.current_program = 1;
        bank.programs = vec![
            FxProgram { name: "One".to_string(), params: vec![0.1] },
            FxProgram { name: "Two".to_string(), params: vec![0.9] },
        ];
        let b = parse_fx(&write_fx(&bank)).unwrap();
        assert!(b.is_bank() && !b.is_chunk());
        assert_eq!(b.programs.len(), 2);
        assert_eq!(b.programs[1].name, "Two");
        assert_eq!(b.current_program, 1);
        assert_eq!(b.plugin_id, 7);
        assert_eq!(b.programs[1].params[0], 0.9);

        let mut cb = FxFile::default();
        cb.kind = FxKind::ChunkBank;
        cb.bank_programs = 128;
        cb.chunk = vec![9; 1000];
        let cbb = parse_fx(&write_fx(&cb)).unwrap();
        assert_eq!(cbb.kind, FxKind::ChunkBank);
        assert_eq!(cbb.chunk.len(), 1000);
        assert_eq!(cbb.bank_programs, 128);

        // damaged files are refused, never read past their end
        let mut cut = write_fx(&bank);
        cut.truncate(cut.len() - 3);
        assert!(parse_fx(&cut).is_none());
        assert!(parse_fx(b"RIFF\0\0\0\0WAVE").is_none());
        assert!(parse_fx(&[]).is_none());
    }

    // tests/Audition190aoTests.inc
    #[test]
    fn audition_plays_only_for_a_stopped_instrument_with_the_option_on() {
        assert!(audition_plays(true, true, false, false));
        assert!(!audition_plays(false, true, false, false)); // the option is off (the default): nothing plays
        assert!(!audition_plays(true, false, false, false)); // an effect has no note to play
        assert!(!audition_plays(true, true, true, false)); // the song plays: the song is the audition
        assert!(!audition_plays(true, true, false, true)); // recording: no extra note in the take
        assert!(!audition_plays(true, true, true, true));
    }

    #[test]
    fn audition_note_is_a_short_c5_at_fls_default_velocity() {
        assert_eq!(AUDITION_KEY, 60); // C5 in FL's octave numbering
        assert!((AUDITION_VELOCITY - 100.0 / 127.0).abs() < 1.0e-6);
        assert!(AUDITION_DELAY_MS > 0 && AUDITION_DELAY_MS <= 250);
        assert!(AUDITION_LENGTH_MS >= 200 && AUDITION_LENGTH_MS <= 1000);
    }
}
