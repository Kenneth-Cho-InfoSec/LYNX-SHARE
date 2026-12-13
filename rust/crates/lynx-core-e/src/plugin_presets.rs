//! Presets of hosted (third-party) plugins. Port of `core/PluginPresets.{h,cpp}` (round 162d,
//! issue #8): LYNX's own preset text file and VST2's .fxp / .fxb layouts. Pure data, no UI.

pub const EXTENSION: &str = ".lynxpreset";
pub const HEADER: &str = "LYNX plugin preset 1";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    pub name: String,       // the preset's name
    pub plugin_name: String, // "Surge XT"
    pub plugin_id: String,   // PluginRef::id of the plugin it was saved from
    pub format: String,     // "VST3", "CLAP"... (informative)
    pub state: Vec<u8>,     // what the plugin returned when it was saved
}

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for i in (0..data.len()).step_by(3) {
        let v = ((data[i] as u32) << 16)
            | (if i + 1 < data.len() { (data[i + 1] as u32) << 8 } else { 0 })
            | (if i + 2 < data.len() { data[i + 2] as u32 } else { 0 });
        out.push(B64[((v >> 18) & 63) as usize] as char);
        out.push(B64[((v >> 12) & 63) as usize] as char);
        out.push(if i + 1 < data.len() { B64[((v >> 6) & 63) as usize] as char } else { '=' });
        out.push(if i + 2 < data.len() { B64[(v & 63) as usize] as char } else { '=' });
    }
    out
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in text.bytes() {
        if c == b'=' || c == b' ' || c == b'\r' || c == b'\n' {
            continue;
        }
        let at = B64.iter().position(|&x| x == c)?;
        acc = (acc << 6) | at as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n')
}

// one line per value: a newline in a name would end it
fn one_line(s: &str) -> String {
    trim(&s.replace(['\n', '\r'], " ")).to_string()
}

pub fn to_text(p: &Preset) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');
    out.push_str(&format!("name = {}\n", one_line(&p.name)));
    out.push_str(&format!("plugin = {}\n", one_line(&p.plugin_name)));
    out.push_str(&format!("id = {}\n", one_line(&p.plugin_id)));
    out.push_str(&format!("format = {}\n", one_line(&p.format)));
    out.push_str(&format!("state = {}\n", base64_encode(&p.state)));
    out
}

// None when the text is not a plugin preset (e.g. a preset of one of LYNX's own engines) or has no
// state.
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
            "state" => {
                p.state = base64_decode(value)?;
                has_state = true;
            }
            _ => {}
        }
    }
    if !has_state { None } else { Some(p) }
}

// The folder name for a plugin's presets (a plugin name made safe; "Plugin" when nothing is left).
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
    if out.len() > 64 {
        out.truncate(64);
        while out.as_bytes().last().is_some_and(|b| b & 0xc0 == 0x80) {
            out.pop();
        }
        if out.as_bytes().last().is_some_and(|b| b & 0x80 != 0) {
            out.pop();
        }
        out = trim(&out).to_string();
    }
    if out.is_empty() { "Plugin".to_string() } else { out }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FxKind {
    #[default]
    ParamProgram, // FxCk: one program as parameter values
    ChunkProgram, // FPCh: one program as the plugin's opaque chunk
    ParamBank,    // FxBk: every program as parameter values
    ChunkBank,    // FBCh: the whole bank as the plugin's opaque chunk
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxProgram {
    pub name: String,      // up to 27 characters
    pub params: Vec<f32>,  // normalised 0..1
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxFile {
    pub kind: FxKind,
    pub plugin_id: i32,      // the plugin's 4-character VST2 unique id
    pub plugin_version: i32,
    pub current_program: i32, // banks (version 2): the program that was selected
    pub bank_programs: i32,   // chunk banks: how many programs the plugin said the bank holds
    pub program_name: String, // chunk programs
    pub programs: Vec<FxProgram>, // param programs (1) and param banks (all)
    pub chunk: Vec<u8>,      // chunk programs and banks
}

impl FxFile {
    pub fn is_bank(&self) -> bool {
        self.kind == FxKind::ParamBank || self.kind == FxKind::ChunkBank
    }
    pub fn is_chunk(&self) -> bool {
        self.kind == FxKind::ChunkProgram || self.kind == FxKind::ChunkBank
    }
}

// A 4-character id ('Syn1') as an int (VST2 unique ids are often printable).
pub fn four_cc(t: &[u8; 4]) -> i32 {
    ((t[0] as u32) << 24 | (t[1] as u32) << 16 | (t[2] as u32) << 8 | t[3] as u32) as i32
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
    fn at(b: &'a [u8], at: usize) -> Self {
        Self { b, at, ok: true }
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
        let s = &self.b[self.at..self.at + n];
        self.at += n;
        let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
        String::from_utf8_lossy(&s[..end]).into_owned()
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
        let u = v as u32;
        self.b.push((u >> 24) as u8);
        self.b.push((u >> 16) as u8);
        self.b.push((u >> 8) as u8);
        self.b.push(u as u8);
    }
    fn f32(&mut self, f: f32) {
        self.i32(f.to_bits() as i32);
    }
    // zero-padded, always terminated
    fn text(&mut self, s: &str, n: usize) {
        for i in 0..n {
            self.b.push(if i + 1 < n && i < s.len() { s.as_bytes()[i] } else { 0 });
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
        let u = v as u32;
        self.b[at] = (u >> 24) as u8;
        self.b[at + 1] = (u >> 16) as u8;
        self.b[at + 2] = (u >> 8) as u8;
        self.b[at + 3] = u as u8;
    }
}

const CCNK: i32 = i32::from_be_bytes(*b"CcnK");
const FXCK: i32 = i32::from_be_bytes(*b"FxCk");
const FPCH: i32 = i32::from_be_bytes(*b"FPCh");
const FXBK: i32 = i32::from_be_bytes(*b"FxBk");
const FBCH: i32 = i32::from_be_bytes(*b"FBCh");
const MAX_PARAMS: i32 = 1 << 16;
const MAX_PROGRAMS: i32 = 1 << 14;

// one fxProgram after its CcnK magic
fn read_program(r: &mut Reader, file: &mut FxFile) -> Option<(FxKind, FxProgram)> {
    if r.i32() != CCNK {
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
    if magic == FXCK {
        program.params.reserve(num_params as usize);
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

pub fn parse_fx(bytes: &[u8]) -> Option<FxFile> {
    if bytes.len() < 12 {
        return None;
    }
    let mut r = Reader::new(bytes);
    let mut file = FxFile::default();
    let magic = Reader::at(bytes, 8).i32();
    if magic == FXCK || magic == FPCH {
        let (kind, program) = read_program(&mut r, &mut file)?;
        file.kind = kind;
        if file.kind == FxKind::ChunkProgram {
            file.program_name = program.name;
        } else {
            file.programs.push(program);
        }
        return Some(file);
    }
    if magic != FXBK && magic != FBCH {
        return None;
    }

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
    if magic == FBCH {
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
    let mut w = Writer::default();
    match file.kind {
        FxKind::ParamProgram => write_program(&mut w, file, file.programs.first().unwrap_or(&FxProgram::default()), false),
        FxKind::ChunkProgram => write_program(&mut w, file, &FxProgram { name: file.program_name.clone(), params: Vec::new() }, true),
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

// --- "Play a note when a preset loads" (round 190ao) ---------------------------------------
pub const AUDITION_KEY: i32 = 60; // C5 in FL's octave numbering
pub const AUDITION_VELOCITY: f32 = 100.0 / 127.0;
pub const AUDITION_DELAY_MS: i32 = 120;
pub const AUDITION_LENGTH_MS: i32 = 450;

pub fn audition_plays(option: bool, instrument: bool, playing: bool, recording: bool) -> bool {
    option && instrument && !playing && !recording
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/PluginPresets162Tests.inc: plugin_preset_text_round_trip_round162
    #[test]
    fn plugin_preset_text_round_trip_round162() {
        let mut p = Preset::default();
        p.name = "Warm pad\nsecond line".into();
        p.plugin_name = "Surge XT".into();
        p.plugin_id = "VST3-Surge XT-1a2b3c4d-5e6f7a8b".into();
        p.format = "VST3".into();
        for i in 0..300u32 {
            p.state.push((i * 7) as u8);
        }
        let text = to_text(&p);
        assert!(text.starts_with("LYNX plugin preset 1\n"));
        let back = from_text(&text).unwrap();
        assert_eq!(back.name, "Warm pad second line"); // one line per value
        assert!(back.plugin_name == p.plugin_name && back.plugin_id == p.plugin_id && back.format == "VST3");
        assert_eq!(back.state, p.state);
        // a preset of one of LYNX's own engines is not a plugin preset (same extension, other first line)
        assert!(from_text("LYNX preset 1\nengine = Facet EQ\nname = x\n").is_none());
        assert!(from_text("LYNX plugin preset 1\nname = no state\n").is_none());
    }

    // tests/PluginPresets162Tests.inc: plugin_preset_folder_names_round162
    #[test]
    fn plugin_preset_folder_names_round162() {
        assert_eq!(folder_name_for("Surge XT"), "Surge XT");
        assert_eq!(folder_name_for("A/B: \"x\"?"), "A_B_ _x__");
        assert_eq!(folder_name_for("  ...  "), "Plugin");
        assert_eq!(folder_name_for("name."), "name");
        assert_eq!(folder_name_for(&"x".repeat(100)).len(), 64);
    }

    // tests/PluginPresets162Tests.inc: vst2_fxp_fxb_round_trip_round162
    #[test]
    fn vst2_fxp_fxb_round_trip_round162() {
        // a parameter program, byte for byte as the VST 2.4 layout says
        let mut prog = FxFile::default();
        prog.kind = FxKind::ParamProgram;
        prog.plugin_id = four_cc(b"Abcd");
        prog.plugin_version = 3;
        prog.programs.push(FxProgram { name: "Init".into(), params: vec![0.0, 0.25, 1.0] });
        let bytes = write_fx(&prog);
        assert_eq!(bytes.len(), 56 + 3 * 4);
        assert!(bytes[0] == b'C' && bytes[1] == b'c' && bytes[2] == b'n' && bytes[3] == b'K');
        assert_eq!(bytes[7] as i32, 56 + 12 - 8); // byteSize: everything after it
        assert!(bytes[8] == b'F' && bytes[9] == b'x' && bytes[10] == b'C' && bytes[11] == b'k');
        assert!(bytes[16] == b'A' && bytes[19] == b'd');
        let back = parse_fx(&bytes).unwrap();
        assert!(back.kind == FxKind::ParamProgram && back.plugin_id == prog.plugin_id && back.plugin_version == 3);
        assert!(back.programs.len() == 1 && back.programs[0].name == "Init" && back.programs[0].params == prog.programs[0].params);

        // an opaque chunk program
        let mut chunk = FxFile::default();
        chunk.kind = FxKind::ChunkProgram;
        chunk.plugin_id = 42;
        chunk.program_name = "A very long program name that is cut".into();
        chunk.chunk = vec![1, 2, 3, 4, 5];
        let c = parse_fx(&write_fx(&chunk)).unwrap();
        assert!(c.kind == FxKind::ChunkProgram && c.chunk == chunk.chunk && c.program_name.len() == 27);

        // banks: parameters and chunk
        let mut bank = FxFile::default();
        bank.kind = FxKind::ParamBank;
        bank.plugin_id = 7;
        bank.current_program = 1;
        bank.programs = vec![
            FxProgram { name: "One".into(), params: vec![0.1] },
            FxProgram { name: "Two".into(), params: vec![0.9] },
        ];
        let b = parse_fx(&write_fx(&bank)).unwrap();
        assert!(b.is_bank() && !b.is_chunk() && b.programs.len() == 2 && b.programs[1].name == "Two");
        assert!(b.current_program == 1 && b.plugin_id == 7 && b.programs[1].params[0] == 0.9);
        let mut cb = FxFile::default();
        cb.kind = FxKind::ChunkBank;
        cb.bank_programs = 128;
        cb.chunk = vec![9; 1000];
        let cbb = parse_fx(&write_fx(&cb)).unwrap();
        assert!(cbb.kind == FxKind::ChunkBank && cbb.chunk.len() == 1000 && cbb.bank_programs == 128);

        // damaged files are refused, never read past their end
        let mut cut = write_fx(&bank);
        cut.truncate(cut.len() - 3);
        assert!(parse_fx(&cut).is_none());
        assert!(parse_fx(b"RIFF\0\0\0\0WAVE").is_none());
        assert!(parse_fx(&[]).is_none());
    }
}
