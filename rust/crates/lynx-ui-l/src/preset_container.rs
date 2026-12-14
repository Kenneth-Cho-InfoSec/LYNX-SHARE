//! Port of `src/core/PluginPresets.{h,cpp}`: LYNX's own plugin-preset text container
//! (header line, `name`/`plugin`/`id`/`format` metadata sections, base64 payload) and the
//! VST2 .fxp/.fxb big-endian format, plus the preset-audition constants.

pub const EXTENSION: &str = ".lynxpreset";
pub const HEADER: &str = "LYNX plugin preset 1";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preset {
    pub name: String,
    pub plugin_name: String,
    pub plugin_id: String,
    pub format: String,
    pub state: Vec<u8>,
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let v = ((chunk[0] as u32) << 16)
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(B64[(v >> 18) as usize & 63] as char);
        out.push(B64[(v >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(v >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[v as usize & 63] as char } else { '=' });
    }
    out
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes() {
        if matches!(c, b'=' | b' ' | b'\r' | b'\n') {
            continue;
        }
        let v = B64.iter().position(|&b| b == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
}

fn one_line(s: &str) -> String {
    trim(&s.replace(['\n', '\r'], " ")).to_owned()
}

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

/// `None` when not a plugin preset, or when it carries no (valid) state section.
pub fn from_text(text: &str) -> Option<Preset> {
    let mut lines = text.lines();
    if trim(lines.next()?) != HEADER {
        return None;
    }
    let mut p = Preset::default();
    let mut has_state = false;
    for line in lines {
        let Some(eq) = line.find('=') else { continue };
        let (key, value) = (trim(&line[..eq]), trim(&line[eq + 1..]));
        match key {
            "name" => p.name = value.to_owned(),
            "plugin" => p.plugin_name = value.to_owned(),
            "id" => p.plugin_id = value.to_owned(),
            "format" => p.format = value.to_owned(),
            "state" => {
                p.state = base64_decode(value)?;
                has_state = true;
            }
            _ => {}
        }
    }
    has_state.then_some(p)
}

/// A plugin name made safe as a folder name: reserved/control chars become '_', trimmed,
/// trailing dots/spaces dropped, at most 64 bytes (never splitting a UTF-8 char), "Plugin" if empty.
pub fn folder_name_for(plugin_name: &str) -> String {
    let mut out: Vec<u8> = plugin_name
        .bytes()
        .map(|c| if c < 32 || b"<>:\"/\\|?*".contains(&c) { b'_' } else { c })
        .collect();
    let trim_bytes = |b: &mut Vec<u8>| {
        while matches!(b.first(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            b.remove(0);
        }
        while matches!(b.last(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            b.pop();
        }
    };
    trim_bytes(&mut out);
    while matches!(out.last(), Some(b'.' | b' ')) {
        out.pop();
    }
    if out.len() > 64 {
        out.truncate(64);
        while std::str::from_utf8(&out).is_err() {
            out.pop();
        }
        trim_bytes(&mut out);
    }
    if out.is_empty() {
        "Plugin".to_owned()
    } else {
        String::from_utf8_lossy(&out).into_owned()
    }
}

// --- VST2 .fxp/.fxb -----------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxProgram {
    pub name: String,
    pub params: Vec<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FxKind {
    #[default]
    ParamProgram,
    ChunkProgram,
    ParamBank,
    ChunkBank,
}

impl FxKind {
    pub fn is_bank(self) -> bool {
        matches!(self, Self::ParamBank | Self::ChunkBank)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxFile {
    pub kind: FxKind,
    pub plugin_id: i32,
    pub plugin_version: i32,
    pub current_program: i32,
    pub bank_programs: i32,
    pub program_name: String,
    pub programs: Vec<FxProgram>,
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

pub fn four_cc(text: &[u8; 4]) -> i32 {
    i32::from_be_bytes(*text)
}

const MAX_PARAMS: i32 = 1 << 16;
const MAX_PROGRAMS: i32 = 1 << 14;

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    ok: bool,
}
impl Reader<'_> {
    fn i32(&mut self) -> i32 {
        if self.at + 4 > self.b.len() {
            self.ok = false;
            return 0;
        }
        let v = i32::from_be_bytes(self.b[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        v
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
        let end = raw.iter().position(|&c| c == 0).unwrap_or(n);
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
    fn peek_i32(&self, at: usize) -> i32 {
        if at + 4 > self.b.len() {
            return 0;
        }
        i32::from_be_bytes(self.b[at..at + 4].try_into().unwrap())
    }
}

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
        let bytes = s.as_bytes();
        for i in 0..n {
            self.b.push(if i + 1 < n && i < bytes.len() { bytes[i] } else { 0 });
        }
    }
    fn patch_size(&mut self, size_field: usize) {
        let v = (self.b.len() - size_field - 4) as i32;
        self.b[size_field..size_field + 4].copy_from_slice(&v.to_be_bytes());
    }
}

fn read_program(r: &mut Reader, file: &mut FxFile) -> Option<(FxKind, FxProgram)> {
    if r.i32() != four_cc(b"CcnK") {
        return None;
    }
    r.i32();
    let magic = r.i32();
    r.i32();
    file.plugin_id = r.i32();
    file.plugin_version = r.i32();
    let num_params = r.i32();
    let name = r.text(28);
    if !r.ok || !(0..=MAX_PARAMS).contains(&num_params) {
        return None;
    }
    if magic == four_cc(b"FxCk") {
        let mut params = Vec::with_capacity(num_params as usize);
        for _ in 0..num_params {
            params.push(r.f32());
        }
        r.ok.then_some((FxKind::ParamProgram, FxProgram { name, params }))
    } else if magic == four_cc(b"FPCh") {
        let size = r.i32();
        if !r.ok || size < 0 {
            return None;
        }
        file.chunk = r.bytes(size as usize);
        r.ok.then_some((FxKind::ChunkProgram, FxProgram { name, params: Vec::new() }))
    } else {
        None
    }
}

fn write_program(w: &mut Writer, file: &FxFile, program: &FxProgram, chunk: bool) {
    w.i32(four_cc(b"CcnK"));
    let size_field = w.b.len();
    w.i32(0);
    w.i32(four_cc(if chunk { b"FPCh" } else { b"FxCk" }));
    w.i32(1);
    w.i32(file.plugin_id);
    w.i32(file.plugin_version);
    w.i32(program.params.len() as i32);
    w.text(&program.name, 28);
    if chunk {
        w.i32(file.chunk.len() as i32);
        w.b.extend_from_slice(&file.chunk);
    } else {
        for p in &program.params {
            w.f32(*p);
        }
    }
    w.patch_size(size_field);
}

pub fn parse_fx(bytes: &[u8]) -> Option<FxFile> {
    if bytes.len() < 12 {
        return None;
    }
    let mut r = Reader { b: bytes, at: 0, ok: true };
    let magic = r.peek_i32(8);
    let mut file = FxFile::default();
    if magic == four_cc(b"FxCk") || magic == four_cc(b"FPCh") {
        let (kind, program) = read_program(&mut r, &mut file)?;
        file.kind = kind;
        if kind == FxKind::ChunkProgram {
            file.program_name = program.name;
        } else {
            file.programs.push(program);
        }
        return Some(file);
    }
    if magic != four_cc(b"FxBk") && magic != four_cc(b"FBCh") {
        return None;
    }
    if r.i32() != four_cc(b"CcnK") {
        return None;
    }
    r.i32();
    r.i32();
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
    if !r.ok || !(0..=MAX_PROGRAMS).contains(&num_programs) {
        return None;
    }
    if magic == four_cc(b"FBCh") {
        file.kind = FxKind::ChunkBank;
        file.bank_programs = num_programs;
        let size = r.i32();
        if !r.ok || size < 0 {
            return None;
        }
        file.chunk = r.bytes(size as usize);
        return r.ok.then_some(file);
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
    let mut w = Writer { b: Vec::new() };
    match file.kind {
        FxKind::ParamProgram => {
            let p = file.programs.first().cloned().unwrap_or_default();
            write_program(&mut w, file, &p, false);
        }
        FxKind::ChunkProgram => {
            let p = FxProgram { name: file.program_name.clone(), params: Vec::new() };
            write_program(&mut w, file, &p, true);
        }
        FxKind::ParamBank | FxKind::ChunkBank => {
            let chunk = file.kind == FxKind::ChunkBank;
            w.i32(four_cc(b"CcnK"));
            let size_field = w.b.len();
            w.i32(0);
            w.i32(four_cc(if chunk { b"FBCh" } else { b"FxBk" }));
            w.i32(2);
            w.i32(file.plugin_id);
            w.i32(file.plugin_version);
            w.i32(if chunk { file.bank_programs.max(1) } else { file.programs.len() as i32 });
            w.i32(file.current_program);
            w.b.extend(std::iter::repeat_n(0, 124));
            if chunk {
                w.i32(file.chunk.len() as i32);
                w.b.extend_from_slice(&file.chunk);
            } else {
                for p in &file.programs {
                    write_program(&mut w, file, p, false);
                }
            }
            w.patch_size(size_field);
        }
    }
    w.b
}

// --- audition a preset on load (round 190ao) ----------------------------------------------------

pub const AUDITION_KEY: i32 = 60;
pub const AUDITION_VELOCITY: f32 = 100.0 / 127.0;
pub const AUDITION_DELAY_MS: i32 = 120;
pub const AUDITION_LENGTH_MS: i32 = 450;

pub fn audition_plays(option: bool, instrument: bool, playing: bool, recording: bool) -> bool {
    option && instrument && !playing && !recording
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_container_round_trips_and_rejects() {
        let p = Preset {
            name: "Warm\npad".into(),
            plugin_name: "Surge XT".into(),
            plugin_id: "VST3-1".into(),
            format: "VST3".into(),
            state: vec![0, 1, 2, 250, 255],
        };
        let text = to_text(&p);
        assert!(text.starts_with("LYNX plugin preset 1\nname = Warm pad\n"));
        assert!(text.contains("\nstate = AAEC+v8=\n"));
        let back = from_text(&text).unwrap();
        assert_eq!(back.name, "Warm pad"); // a newline in a name would end the line
        assert_eq!(back.state, p.state);
        assert_eq!(back.plugin_id, "VST3-1");
        // an engine preset, a header without a state section, and bad base64 are refused
        assert!(from_text("LYNX preset 1\nengine = Facet EQ\n").is_none());
        assert!(from_text("LYNX plugin preset 1\nname = x\n").is_none());
        assert!(from_text("LYNX plugin preset 1\nstate = a*b\n").is_none());
        // CRLF and unknown keys / lines without '=' are tolerated
        let t = "LYNX plugin preset 1\r\njunk\r\nfoo = bar\r\nstate = aGk=\r\n";
        assert_eq!(from_text(t).unwrap().state, b"hi");
        assert_eq!(base64_decode("aGk=").unwrap(), b"hi");
        assert_eq!(base64_decode(" aGk=\n").unwrap(), b"hi");
        // tests/PluginPresets162Tests.inc: plugin_preset_text_round_trip_round162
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
        assert_eq!(back.name, "Warm pad second line"); // one line per value
        assert_eq!(back.plugin_name, p.plugin_name);
        assert_eq!(back.plugin_id, p.plugin_id);
        assert_eq!(back.format, "VST3");
        assert_eq!(back.state, p.state);
        assert!(from_text("LYNX preset 1\nengine = Facet EQ\nname = x\n").is_none());
        assert!(from_text("LYNX plugin preset 1\nname = no state\n").is_none());
    }

    #[test]
    fn folder_names_are_made_safe() {
        assert_eq!(folder_name_for("Surge XT"), "Surge XT");
        assert_eq!(folder_name_for("A/B:C*D"), "A_B_C_D");
        assert_eq!(folder_name_for("  x..  "), "x");
        assert_eq!(folder_name_for(""), "Plugin");
        assert_eq!(folder_name_for("///"), "___");
        // tests/PluginPresets162Tests.inc: plugin_preset_folder_names_round162
        assert_eq!(folder_name_for("A/B: \"x\"?"), "A_B_ _x__");
        assert_eq!(folder_name_for("  ...  "), "Plugin");
        assert_eq!(folder_name_for("name."), "name");
        assert_eq!(folder_name_for(&"x".repeat(100)).len(), 64);
        let long = folder_name_for(&"é".repeat(40)); // 80 bytes -> 64 bytes, never split
        assert_eq!(long.len(), 64);
        assert!(long.chars().all(|c| c == 'é'));
    }

    fn fx(kind: FxKind) -> FxFile {
        FxFile {
            kind,
            plugin_id: four_cc(b"Syn1"),
            plugin_version: 3,
            current_program: 1,
            bank_programs: 2,
            program_name: "BankProg".into(),
            programs: vec![
                FxProgram { name: "Init".into(), params: vec![0.0, 0.5, 1.0] },
                FxProgram { name: "Second".into(), params: vec![0.25] },
            ],
            chunk: vec![9, 8, 7],
        }
    }

    #[test]
    fn fx_programs_and_banks_round_trip() {
        assert_eq!(four_cc(b"CcnK"), 0x4363_6e4b);
        for kind in [FxKind::ParamProgram, FxKind::ChunkProgram, FxKind::ParamBank, FxKind::ChunkBank] {
            let f = fx(kind);
            let bytes = write_fx(&f);
            let back = parse_fx(&bytes).unwrap();
            assert_eq!(back.kind, kind, "{kind:?}");
            assert_eq!(back.plugin_id, f.plugin_id);
            assert_eq!(back.plugin_version, 3);
            assert!(back.is_bank() == kind.is_bank());
            match kind {
                FxKind::ParamProgram => assert_eq!(back.programs, f.programs[..1]),
                FxKind::ChunkProgram => {
                    assert_eq!(back.program_name, "BankProg");
                    assert_eq!(back.chunk, f.chunk);
                    assert!(back.programs.is_empty());
                }
                FxKind::ParamBank => {
                    assert_eq!(back.programs, f.programs);
                    assert_eq!(back.current_program, 1);
                }
                FxKind::ChunkBank => {
                    assert_eq!(back.chunk, f.chunk);
                    assert_eq!(back.bank_programs, 2);
                    assert_eq!(back.current_program, 1);
                }
            }
            // truncated / wrong magic refused
            assert!(parse_fx(&bytes[..bytes.len() - 1]).is_none(), "{kind:?}");
        }
        assert!(parse_fx(b"tiny").is_none());
        assert!(parse_fx(b"XXXXXXXXXXXX").is_none());
        let mut bad = write_fx(&fx(FxKind::ParamProgram));
        bad[8..12].copy_from_slice(b"XXXX");
        assert!(parse_fx(&bad).is_none());
        assert!(!fx(FxKind::ParamProgram).is_chunk());
        assert!(fx(FxKind::ChunkBank).is_chunk());
    }

    // tests/PluginPresets162Tests.inc: vst2_fxp_fxb_round_trip_round162
    #[test]
    fn vst2_bytes_match_the_layout() {
        // a parameter program, byte for byte as the VST 2.4 layout says
        let mut prog = FxFile { kind: FxKind::ParamProgram, plugin_id: four_cc(b"Abcd"), plugin_version: 3, ..Default::default() };
        prog.programs.push(FxProgram { name: "Init".into(), params: vec![0.0, 0.25, 1.0] });
        let bytes = write_fx(&prog);
        assert_eq!(bytes.len(), 56 + 3 * 4);
        assert_eq!(&bytes[0..4], b"CcnK");
        assert_eq!(bytes[7], (56 + 12 - 8) as u8); // byteSize: everything after it
        assert_eq!(&bytes[8..12], b"FxCk");
        assert_eq!((bytes[16], bytes[19]), (b'A', b'd'));
        let back = parse_fx(&bytes).unwrap();
        assert_eq!((back.kind, back.plugin_id, back.plugin_version), (FxKind::ParamProgram, prog.plugin_id, 3));
        assert_eq!(back.programs.len(), 1);
        assert_eq!(back.programs[0].name, "Init");
        assert_eq!(back.programs[0].params, prog.programs[0].params);

        // an opaque chunk program: the name is cut to the 28-byte field (27 characters)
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
        assert_eq!((b.current_program, b.plugin_id), (1, 7));
        assert_eq!(b.programs[1].params[0], 0.9);
        let cb = FxFile { kind: FxKind::ChunkBank, bank_programs: 128, chunk: vec![9; 1000], ..Default::default() };
        let cbb = parse_fx(&write_fx(&cb)).unwrap();
        assert_eq!(cbb.kind, FxKind::ChunkBank);
        assert_eq!(cbb.chunk.len(), 1000);
        assert_eq!(cbb.bank_programs, 128);

        // damaged files are refused, never read past their end
        let mut cut = write_fx(&bank);
        cut.resize(cut.len() - 3, 0);
        assert!(parse_fx(&cut).is_none());
        assert!(parse_fx(b"RIFF\0\0\0\0WAVE").is_none());
        assert!(parse_fx(&[]).is_none());
    }

    #[test]
    fn audition_rules() {
        assert!(audition_plays(true, true, false, false));
        assert!(!audition_plays(true, true, true, false));
        assert!(!audition_plays(true, false, false, false));
        assert!(!audition_plays(false, true, false, false));
        assert_eq!((AUDITION_KEY, AUDITION_DELAY_MS, AUDITION_LENGTH_MS), (60, 120, 450));
    }
}
