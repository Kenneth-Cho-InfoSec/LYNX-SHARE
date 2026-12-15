//! Port of `src/engine/JsfxFormat.cpp` (the JSFX plugin format) and the pure logic it relies on from
//! `src/core/Jsfx.cpp`. The ysfx interpreter and JUCE's plugin-format base are the SDK; everything they are
//! driven by (identity, the file policy, scanning, sliders, saved state) is here.
//!
//! The host boundary is [`JsfxRuntime`]: one running ysfx instance. The C++ `Instance` is a JUCE
//! `AudioPluginInstance` around it; [`Instance`] here is the same object with the JUCE adapter replaced by
//! that trait.


// ---------------------------------------------------------------------------------------------------------------
// Paths and identity (core/Jsfx.cpp)
// ---------------------------------------------------------------------------------------------------------------

fn fold(c: u8) -> u8 {
    if c.is_ascii_uppercase() { c + 32 } else { c }
}

fn same_text(a: &[u8], b: &[u8], case_insensitive: bool) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(&x, &y)| if case_insensitive { fold(x) == fold(y) } else { x == y })
}

fn lower_word(s: &str) -> String {
    s.bytes().map(|c| fold(c) as char).collect()
}

/// A path with '/' separators, no "." / ".." parts and no trailing '/' (lexically; `C:\a\..\b` -> `C:/b`).
pub fn normalise(path: &str) -> String {
    let s = path.replace('\\', "/");
    // The prefix kept as it is: "//server" (UNC), "C:" (a drive), "/" (the root).
    let mut prefix = String::new();
    let mut at = 0;
    if s.len() >= 2 && s.as_bytes()[0] == b'/' && s.as_bytes()[1] == b'/' {
        prefix.push_str("//");
        at = 2;
    } else if s.len() >= 2 && s.as_bytes()[1] == b':' {
        prefix.push_str(&s[..2]);
        at = 2;
        if at < s.len() && s.as_bytes()[at] == b'/' {
            prefix.push('/');
            at += 1;
        }
    } else if !s.is_empty() && s.as_bytes()[0] == b'/' {
        prefix.push('/');
        at = 1;
    }
    let mut parts: Vec<&str> = Vec::new();
    while at <= s.len() {
        let next = s[at..].find('/').map_or(s.len(), |i| at + i);
        let part = &s[at..next];
        if part == ".." {
            if let Some(last) = parts.last() {
                if *last != ".." {
                    parts.pop();
                } else if prefix.is_empty() {
                    parts.push(part);
                }
            } else if prefix.is_empty() {
                // A relative path that leaves its start: kept, it never lies inside a root.
                parts.push(part);
            }
        } else if !part.is_empty() && part != "." {
            parts.push(part);
        }
        at = next + 1;
    }
    let mut out = prefix;
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push('/');
        }
        out.push_str(p);
    }
    out
}

/// `path` lies inside `root` (or is it). Both are normalised first; case-insensitive for Windows' file systems.
pub fn is_inside(path: &str, root: &str, case_insensitive: bool) -> bool {
    let p = normalise(path);
    let r = normalise(root);
    if r.is_empty() || p.len() < r.len() {
        return false;
    }
    if !same_text(p.as_bytes().get(..r.len()).unwrap_or_default(), r.as_bytes(), case_insensitive) {
        return false;
    }
    p.len() == r.len() || r.ends_with('/') || p.as_bytes()[r.len()] == b'/'
}

/// The root that holds `path` (the deepest one when roots nest) and the path relative to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Located {
    /// The root index, or -1 when none holds the path.
    pub root: i32,
    pub relative: String,
}

impl Located {
    fn none() -> Self {
        Self { root: -1, relative: String::new() }
    }
}

pub fn locate(path: &str, roots: &[String], case_insensitive: bool) -> Located {
    let mut best = Located::none();
    let mut best_length = 0;
    let p = normalise(path);
    for (i, root) in roots.iter().enumerate() {
        let r = normalise(root);
        if r.is_empty() || !is_inside(&p, &r, case_insensitive) || p.len() == r.len() {
            continue;
        }
        if best.root < 0 || r.len() > best_length {
            best.root = i as i32;
            best_length = r.len();
            best.relative = p[if r.ends_with('/') { r.len() } else { r.len() + 1 }..].to_string();
        }
    }
    best
}

/// The plugin list's unique id of a script: a hash of its relative path (case-folded, '/' separators) and its role.
pub fn unique_id_of(relative: &str, instrument: bool) -> i32 {
    let mut h: u32 = 2166136261;
    let mut add = |c: u8| {
        h ^= c as u32;
        h = h.wrapping_mul(16777619);
    };
    for c in if instrument { "generator:" } else { "effect:" }.bytes() {
        add(c);
    }
    for c in normalise(relative).bytes() {
        add(fold(c));
    }
    h as i32
}

/// A hash of a script's source bytes (FNV-1a 64), saved with its state.
pub fn source_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 14695981039346656037;
    for &c in bytes {
        h ^= c as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

/// The first bytes of an extensionless file read as a JSFX header: a "desc:" line among its first lines.
pub fn looks_like_jsfx(head: &[u8]) -> bool {
    let mut at = 0;
    for _line in 0..64 {
        if at >= head.len() {
            break;
        }
        let end = head[at..].iter().position(|&c| c == b'\n').map_or(head.len(), |i| at + i);
        let mut text = &head[at..end];
        while let Some(&c) = text.first() {
            if c == b' ' || c == b'\t' || c == 0xef || c == 0xbb || c == 0xbf {
                text = &text[1..];
            } else {
                break;
            }
        }
        if text.len() >= 5 && same_text(&text[..5], b"desc:", true) {
            return true;
        }
        // Only blank lines, comments and other header lines (key:value) may come before desc:.
        if !text.is_empty() && text[0] != b'/' && text[0] != b'\r' && !text.contains(&b':') {
            return false;
        }
        if !text.is_empty() && text[0] == b'@' {
            return false;
        }
        at = end + 1;
    }
    false
}

/// A script is also listed as a generator (a Channel rack instrument) when it has no audio input, or one of its
/// tags or its folder says it is an instrument, a synth or a MIDI tool.
pub fn list_as_generator(audio_inputs: i32, tags: &[String], relative: &str) -> bool {
    if audio_inputs == 0 {
        return true;
    }
    for t in tags {
        let tag = lower_word(t);
        if matches!(tag.as_str(), "instrument" | "synth" | "synthesizer" | "generator" | "midi") {
            return true;
        }
    }
    let rel = lower_word(&normalise(relative));
    let Some(slash) = rel.find('/') else { return false };
    matches!(&rel[..slash], "midi" | "synthesis" | "synth" | "instruments" | "generator")
}

/// ... and as an effect unless it has no audio output at all and no input either (a pure generator).
pub fn list_as_effect(audio_inputs: i32, audio_outputs: i32) -> bool {
    audio_inputs > 0 || audio_outputs == 0
}

// ---------------------------------------------------------------------------------------------------------------
// Saved state (core/Jsfx.h SavedState)
// ---------------------------------------------------------------------------------------------------------------

/// What a JSFX slot saves (base64 of these bytes in the project).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedState {
    /// The script's id (its path relative to its root).
    pub relative: String,
    /// `source_hash` of the script when it was saved (0: unknown).
    pub source: u64,
    /// Slider index (0-based) and value.
    pub sliders: Vec<(u32, f64)>,
    /// The `@serialize` data.
    pub serialized: Vec<u8>,
}

const MAGIC: [u8; 4] = *b"LJSX";
const STATE_VERSION: u32 = 1;

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn encode_state(state: &SavedState) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    put_u32(&mut out, STATE_VERSION);
    put_u32(&mut out, state.relative.len() as u32);
    out.extend_from_slice(state.relative.as_bytes());
    put_u64(&mut out, state.source);
    put_u32(&mut out, state.sliders.len() as u32);
    for &(index, value) in &state.sliders {
        put_u32(&mut out, index);
        put_u64(&mut out, value.to_bits());
    }
    put_u32(&mut out, state.serialized.len() as u32);
    out.extend_from_slice(&state.serialized);
    out
}

struct Reader<'a> {
    p: &'a [u8],
}
impl<'a> Reader<'a> {
    fn u32(&mut self) -> Option<u32> {
        let b = self.p.get(..4)?;
        self.p = &self.p[4..];
        Some(u32::from_le_bytes(b.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        let b = self.p.get(..8)?;
        self.p = &self.p[8..];
        Some(u64::from_le_bytes(b.try_into().ok()?))
    }
    fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        let b = self.p.get(..n)?;
        self.p = &self.p[n..];
        Some(b.to_vec())
    }
    fn left(&self) -> usize {
        self.p.len()
    }
}

/// false: not a LYNX JSFX state (or a damaged one); `state` is then left as it was.
pub fn decode_state(data: &[u8], state: &mut SavedState) -> bool {
    if data.len() < 8 || data[..4] != MAGIC {
        return false;
    }
    let mut r = Reader { p: &data[4..] };
    let mut s = SavedState::default();
    let Some(version) = r.u32() else { return false };
    if version < 1 {
        return false;
    }
    let Some(length) = r.u32() else { return false };
    let Some(relative) = r.bytes(length as usize) else { return false };
    s.relative = String::from_utf8_lossy(&relative).into_owned();
    let Some(source) = r.u64() else { return false };
    s.source = source;
    let Some(count) = r.u32() else { return false };
    // A slider count that cannot fit is refused before anything is reserved.
    if count as usize > r.left() / 12 {
        return false;
    }
    s.sliders.reserve(count as usize);
    for _ in 0..count {
        let Some(index) = r.u32() else { return false };
        let Some(bits) = r.u64() else { return false };
        s.sliders.push((index, f64::from_bits(bits)));
    }
    let Some(length) = r.u32() else { return false };
    let Some(serialized) = r.bytes(length as usize) else { return false };
    s.serialized = serialized;
    // (a later version may add fields after these: they are skipped)
    *state = s;
    true
}

// ---------------------------------------------------------------------------------------------------------------
// The JSFX roots and the file policy (JsfxFormat.cpp)
// ---------------------------------------------------------------------------------------------------------------

/// The default folder of the bundled pack inside LYNX's settings folder, relative to it.
pub const PACK_FOLDER_NAME: &str = "JSFX pack";
/// The user's own folder, relative to Documents/LYNX.
pub const USER_FOLDER_NAME: &str = "JSFX";

/// The JSFX roots in priority order: the user's folder, the bundled pack, REAPER's Effects folder when it is
/// there, then the user's own folders. Folders that do not exist are left out by the caller (`is_directory`).
pub fn roots(user_folder: &str, pack_folder: &str, reaper_effects: Option<&str>, user_folders: &[String]) -> Vec<String> {
    let mut out = vec![user_folder.to_string(), pack_folder.to_string()];
    if let Some(reaper) = reaper_effects {
        if !out.iter().any(|p| p == reaper) {
            out.push(reaper.to_string());
        }
    }
    for f in user_folders {
        if !out.contains(f) {
            out.push(f.clone());
        }
    }
    out
}

/// The folders scripts may read below: every root, the Data folders REAPER's layout puts beside / inside them,
/// and the open project's folder.
pub fn policy_folders(roots: &[String], project_folder: Option<&str>) -> Vec<String> {
    let mut folders = Vec::new();
    for root in roots {
        let r = normalise(root);
        folders.push(r.clone());
        folders.push(normalise(&format!("{r}/Data")));
        // The sibling Data folder: <root>/../Data
        let sibling = r.rsplit_once('/').map(|(parent, _)| format!("{parent}/Data"));
        if let Some(sibling) = sibling {
            folders.push(normalise(&sibling));
        }
    }
    if let Some(project) = project_folder {
        folders.push(normalise(project));
    }
    folders
}

/// What the policy allows now: `path` is inside one of the allowed folders.
pub fn may_read(path: &str, folders: &[String], case_insensitive: bool) -> bool {
    folders.iter().any(|f| is_inside(path, f, case_insensitive))
}

/// The lines of `jsfx-folders.txt`: absolute paths only, trimmed, no duplicates.
pub fn parse_user_folders(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if is_absolute_path(line) && !out.iter().any(|f| f == line) {
            out.push(line.to_string());
        }
    }
    out
}

pub fn join_user_folders(folders: &[String]) -> String {
    if folders.is_empty() {
        String::new()
    } else {
        let mut s = folders.join("\n");
        s.push('\n');
        s
    }
}

fn is_absolute_path(p: &str) -> bool {
    p.starts_with('/') || p.starts_with("\\\\") || (p.len() >= 2 && p.as_bytes()[1] == b':')
}

/// `hasFileExtension ("jsfx")`
pub fn has_jsfx_extension(path: &str) -> bool {
    path.rsplit('/').next().and_then(|n| n.rsplit_once('.')).is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("jsfx"))
}

/// A file name with no dot in it (REAPER's own effects have no extension).
pub fn extensionless(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    !name.contains('.') && !name.starts_with('.')
}

/// Whether a file may contain a JSFX: a `.jsfx` file, or an extensionless file under 8 MiB whose head is a JSFX
/// header.
pub fn file_might_contain_jsfx(path: &str, exists: bool, size: u64, head: &[u8]) -> bool {
    if !exists {
        return false;
    }
    if has_jsfx_extension(path) {
        return true;
    }
    extensionless(path) && size < 8 * 1024 * 1024 && looks_like_jsfx(head)
}

/// `relativeIdOf`: the id of a scanned JSFX, "" for another format.
pub fn relative_id_of(format_name: &str, file: &str, roots: &[String], case_insensitive: bool) -> String {
    if format_name != "JSFX" {
        return String::new();
    }
    let mut located = locate(file, roots, case_insensitive);
    if located.root < 0 {
        located.relative = file.rsplit('/').next().unwrap_or(file).to_string();
    }
    located.relative
}

/// `findPortable`: the scanned script with the same unique id when another computer's identifier (a hash of
/// the absolute path) is not in `known`. `known` is (format name, unique id, file).
pub fn find_portable(known: &[(String, i32, String)], identifier: &str, roots: &[String], case_insensitive: bool) -> Option<usize> {
    if !identifier.starts_with("JSFX-") {
        return None;
    }
    // "<format>-<name>-<hash of the path>-<unique id>": the last part is the id.
    let uid = i32::from_str_radix(identifier.rsplit('-').next()?, 16).unwrap_or(0);
    let mut best: Option<usize> = None;
    let mut best_root = 0i32;
    for (i, (format, id, file)) in known.iter().enumerate() {
        if format != "JSFX" || *id != uid {
            continue;
        }
        let root = locate(file, roots, case_insensitive).root;
        let rank = if root < 0 { 1 << 20 } else { root };
        if best.is_none() || rank < best_root {
            best = Some(i);
            best_root = rank;
        }
    }
    best
}

/// The files a scan of `directory` finds: `*.jsfx`, and extensionless files whose head is a JSFX header.
/// `entries` are (path, is_file, is_hidden, head bytes, size).
pub fn scan_files(entries: &[(String, bool, bool, Vec<u8>, u64)]) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for (path, is_file, hidden, head, size) in entries {
        if !*is_file || *hidden || path.rsplit('/').next().unwrap_or(path).starts_with('.') {
            continue;
        }
        if has_jsfx_extension(path) || (extensionless(path) && *size < 8 * 1024 * 1024 && looks_like_jsfx(head)) {
            if !files.contains(path) {
                files.push(path.clone());
            }
        }
    }
    files
}

// ---------------------------------------------------------------------------------------------------------------
// The format: describing a scanned script (JsfxFormat.cpp readHeader / findAllTypesForFile)
// ---------------------------------------------------------------------------------------------------------------

/// `JsfxPluginFormat::formatName`.
pub const FORMAT_NAME: &str = "JSFX";

/// `JsfxPluginFormat::canScanForPlugins`.
pub fn can_scan_for_plugins() -> bool {
    true
}

/// `JsfxPluginFormat::isTrivialToScan`: true, because PluginHost scans these in its own process.
pub fn is_trivial_to_scan() -> bool {
    true
}

/// `JsfxPluginFormat::requiresUnblockedMessageThreadDuringCreation`.
pub fn requires_unblocked_message_thread_during_creation() -> bool {
    false
}

fn path_file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed)
}

/// `File::getFileNameWithoutExtension`: the file name up to its last `.` that is not its first character.
fn path_file_stem(path: &str) -> String {
    let name = path_file_name(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

/// `File::getParentDirectory().getFileName()`.
fn path_parent_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(sep) => path_file_name(&trimmed[..sep]).to_string(),
        None => String::new(),
    }
}

/// A script's header as ysfx reports it (`readHeader`): the SDK boundary is the reported name / author /
/// tags / pin counts; LYNX trims the name and author, and a nameless script takes its file name's stem.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub ok: bool,
    pub name: String,
    pub author: String,
    pub tags: Vec<String>,
    pub inputs: i32,
    pub outputs: i32,
}

impl Header {
    /// A script ysfx could not load (`readHeader` returns the default header).
    pub fn failed() -> Self {
        Self::default()
    }

    /// `readHeader` on a loaded script: name/author trimmed, an empty name replaced by the file stem.
    pub fn from_reported(file: &str, name: &str, author: &str, tags: Vec<String>, inputs: i32, outputs: i32) -> Self {
        let name = name.trim();
        Self {
            ok: true,
            name: if name.is_empty() { path_file_stem(file) } else { name.to_string() },
            author: author.trim().to_string(),
            tags,
            inputs,
            outputs,
        }
    }
}

/// `locateScript`: the root a script lies in and its id there; outside every root the id is its file name.
pub fn locate_script(file: &str, roots: &[String], case_insensitive: bool) -> Located {
    let mut located = locate(file, roots, case_insensitive);
    if located.root < 0 {
        located.relative = path_file_name(file).to_string();
    }
    located
}

/// `getNameOfPluginFromIdentifier`: the header's name, or the file stem when the header could not be read.
pub fn name_of_plugin_from_identifier(path: &str, header: &Header) -> String {
    if header.ok {
        header.name.clone()
    } else {
        path_file_stem(path)
    }
}

/// LYNX's plugin description for a scanned JSFX (`findAllTypesForFile`'s `make`), with the two times
/// JUCE stamps supplied by the caller (the file's modification time, and now).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DescribedJsfx {
    pub name: String,
    pub descriptive_name: String,
    pub plugin_format_name: String,
    pub category: String,
    pub manufacturer_name: String,
    pub file_or_identifier: String,
    pub last_file_mod_time_ms: i64,
    pub last_info_update_time_ms: i64,
    pub unique_id: i32,
    pub deprecated_uid: i32,
    pub is_instrument: bool,
    pub num_input_channels: i32,
    pub num_output_channels: i32,
}

/// `pluginNeedsRescanning`: the file's modification time differs from the description's.
pub fn plugin_needs_rescanning(file_stamp_ms: i64, described_stamp_ms: i64) -> bool {
    file_stamp_ms != described_stamp_ms
}

/// `findAllTypesForFile`: no descriptions for a path `fileMightContainThisPluginType` rejects (not
/// absolute, not an existing file, neither `.jsfx` nor a small extensionless header) or whose header
/// failed to read; else the effect listing (`listAsEffect`) and/or the generator listing
/// (`listAsGenerator`), in that order. `exists` / `size` / `head` are the file facts the gate reads.
pub fn find_all_types_for_file(
    path: &str,
    exists: bool,
    size: u64,
    head: &[u8],
    header: &Header,
    roots: &[String],
    case_insensitive: bool,
    file_stamp_ms: i64,
    now_stamp_ms: i64,
) -> Vec<DescribedJsfx> {
    if !is_absolute_path(path) || !file_might_contain_jsfx(path, exists, size, head) || !header.ok {
        return Vec::new();
    }
    let located = locate_script(path, roots, case_insensitive);
    let category = if header.tags.is_empty() {
        path_parent_name(path)
    } else {
        header.tags[0].clone()
    };
    let manufacturer = if header.author.is_empty() { "JSFX".to_string() } else { header.author.clone() };
    let make = |instrument: bool| {
        let unique_id = unique_id_of(&located.relative, instrument);
        DescribedJsfx {
            name: header.name.clone(),
            descriptive_name: header.name.clone(),
            plugin_format_name: FORMAT_NAME.to_string(),
            category: category.clone(),
            manufacturer_name: manufacturer.clone(),
            file_or_identifier: path.to_string(),
            last_file_mod_time_ms: file_stamp_ms,
            last_info_update_time_ms: now_stamp_ms,
            unique_id,
            deprecated_uid: unique_id,
            is_instrument: instrument,
            num_input_channels: if instrument { 0 } else { 2 },
            num_output_channels: 2,
        }
    };
    let mut out = Vec::new();
    if list_as_effect(header.inputs, header.outputs) {
        out.push(make(false));
    }
    if list_as_generator(header.inputs, &header.tags, &located.relative) {
        out.push(make(true));
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Sliders (JsfxFormat.cpp Slider / SliderParameter)
// ---------------------------------------------------------------------------------------------------------------

/// `ysfx_slider_curve_t`: the range and the curve shape (0 linear, 1 log, 2 sqr).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SliderCurve {
    pub def: f64,
    pub min: f64,
    pub max: f64,
    pub inc: f64,
    pub shape: u8,
    pub modifier: f64,
}

/// One slider of a running script, as the panel and the parameters see it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slider {
    /// The slider (0-based: slider1 = 0).
    pub index: i32,
    /// Its index in the parameters, -1 when it has none.
    pub parameter: i32,
    pub name: String,
    pub is_enum: bool,
    pub is_file: bool,
    /// Enum names / the file slider's files.
    pub choices: Vec<String>,
    pub minimum: f64,
    pub maximum: f64,
    pub step: f64,
    pub default_value: f64,
}

fn sgn(v: f64) -> f64 {
    if v >= 0.0 { 1.0 } else { -1.0 }
}

fn from_normalized_linear(value: f64, c: &SliderCurve) -> f64 {
    value * (c.max - c.min) + c.min
}

fn to_normalized_linear(value: f64, c: &SliderCurve) -> f64 {
    let diff = c.max - c.min;
    if diff.abs() < 1e-12 {
        return c.min;
    }
    (value - c.min) / diff
}

fn from_normalized_log(value: f64, c: &SliderCurve) -> f64 {
    if c.modifier == 0.0 {
        if c.min <= 0.0001 || c.max <= 0.0001 {
            return from_normalized_linear(value, c);
        }
        ((c.max.ln() - c.min.ln()) * value + c.min.ln()).exp()
    } else {
        if (c.max - c.min).abs() < 0.0000001 {
            return from_normalized_linear(value, c);
        }
        if (c.modifier - c.min).abs() < 0.0000001 {
            return from_normalized_linear(value, c);
        }
        let m = (c.modifier - c.min) / (c.max - c.min);
        let mut mm1 = (m - 1.0) / m;
        mm1 *= mm1;
        let prefactor = (c.max - c.min) / (mm1 - 1.0);
        prefactor * (mm1.abs().powf(value) - 1.0) + c.min
    }
}

fn to_normalized_log(value: f64, c: &SliderCurve) -> f64 {
    if c.modifier == 0.0 {
        if c.min <= 0.0001 || c.max <= 0.0001 {
            return to_normalized_linear(value, c);
        }
        (value.ln() - c.min.ln()) / (c.max.ln() - c.min.ln())
    } else {
        if (c.max - c.min).abs() < 0.0000001 {
            return to_normalized_linear(value, c);
        }
        if (c.modifier - c.min).abs() < 0.0000001 {
            return to_normalized_linear(value, c);
        }
        let m = (c.modifier - c.min) / (c.max - c.min);
        let mut mm1 = (m - 1.0) / m;
        mm1 *= mm1;
        let inv_prefactor = (mm1 - 1.0) / (c.max - c.min);
        ((value - c.min) * inv_prefactor + 1.0).abs().ln() / mm1.abs().ln()
    }
}

fn from_normalized_sqr(value: f64, c: &SliderCurve) -> f64 {
    let imaxi = sgn(c.max) * c.max.abs().powf(1.0 / c.modifier);
    let imini = sgn(c.min) * c.min.abs().powf(1.0 / c.modifier);
    let interp = value * (imaxi - imini) + imini;
    sgn(interp) * interp.abs().powf(c.modifier)
}

fn to_normalized_sqr(value: f64, c: &SliderCurve) -> f64 {
    let inv_mod = 1.0 / c.modifier;
    let imaxi = sgn(c.max) * c.max.abs().powf(inv_mod);
    let imini = sgn(c.min) * c.min.abs().powf(inv_mod);
    let interp = sgn(value) * value.abs().powf(inv_mod);
    (interp - imini) / (imaxi - imini)
}

/// `ysfx_normalized_to_ysfx_value`
pub fn normalized_to_value(value: f64, c: &SliderCurve) -> f64 {
    match c.shape {
        2 => from_normalized_sqr(value, c),
        1 => from_normalized_log(value, c),
        _ => from_normalized_linear(value, c),
    }
}

/// `ysfx_ysfx_value_to_normalized`
pub fn value_to_normalized(value: f64, c: &SliderCurve) -> f64 {
    match c.shape {
        2 => to_normalized_sqr(value, c),
        1 => to_normalized_log(value, c),
        _ => to_normalized_linear(value, c),
    }
}

/// `SliderParameter::toPlain`: a normalized value as the script's own value (integers stay exact).
pub fn to_plain(v: f64, c: &SliderCurve) -> f64 {
    let mut value = normalized_to_value(v.clamp(0.0, 1.0), c);
    let rounded = value.round();
    if (rounded - value).abs() < 1.0e-5 {
        value = if rounded > -0.1 { rounded.abs() } else { rounded };
    }
    value
}

/// `SliderParameter::toNormalised`
pub fn to_normalised(plain: f64, c: &SliderCurve) -> f32 {
    if (c.max - c.min).abs() < 1.0e-12 {
        return 0.0;
    }
    value_to_normalized(plain, c).clamp(0.0, 1.0) as f32
}

/// `SliderParameter::getNumSteps`
pub fn num_steps(slider: &Slider, default_steps: i32) -> i32 {
    if slider.is_enum || slider.is_file {
        return slider.choices.len().max(2) as i32;
    }
    if slider.step > 0.0 && slider.maximum > slider.minimum {
        let steps = (slider.maximum - slider.minimum) / slider.step + 1.0;
        if (2.0..=4096.0).contains(&steps) {
            return steps.round() as i32;
        }
    }
    default_steps
}

/// `SliderParameter::textOf`
pub fn text_of(slider: &Slider, value: f64) -> String {
    if slider.is_enum || slider.is_file {
        let i = (value - slider.minimum).round() as i64;
        if i >= 0 && (i as usize) < slider.choices.len() {
            return slider.choices[i as usize].clone();
        }
        return format!("{value}");
    }
    let decimals = if slider.step >= 1.0 {
        0usize
    } else if slider.step > 0.0 {
        ((-slider.step.log10() - 1.0e-9).ceil() as i32).clamp(1, 4) as usize
    } else {
        2
    };
    format!("{value:.decimals$}")
}

/// `SliderParameter::getValueForText`
pub fn value_for_text(slider: &Slider, text: &str, c: &SliderCurve) -> f32 {
    if slider.is_enum || slider.is_file {
        if let Some(i) = slider.choices.iter().position(|choice| choice.eq_ignore_ascii_case(text.trim())) {
            return to_normalised(slider.minimum + i as f64, c);
        }
    }
    let numeric: String = text.chars().filter(|c| "0123456789.-+eE".contains(*c)).collect();
    to_normalised(numeric.parse::<f64>().unwrap_or(0.0), c)
}

// ---------------------------------------------------------------------------------------------------------------
// The instance (JsfxFormat.cpp Instance)
// ---------------------------------------------------------------------------------------------------------------

/// One slider value kept by a runtime's state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuntimeState {
    pub sliders: Vec<(u32, f64)>,
    pub data: Vec<u8>,
}

/// One MIDI event in or out.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiEvent {
    pub offset: u32,
    pub data: Vec<u8>,
}

/// One running ysfx instance: the SDK boundary. The C++ calls these functions directly; a host implements them
/// with ysfx (or, in tests, with a stand-in).
pub trait JsfxRuntime {
    fn set_sample_rate(&mut self, rate: f64);
    fn set_block_size(&mut self, size: u32);
    /// `@init`
    fn init(&mut self);
    fn delayed_init(&mut self);
    fn has_gfx(&self) -> bool;
    fn set_midi_capacity(&mut self, capacity: u32);
    fn process_float(&mut self, buffer: &mut [Vec<f32>], inputs: u32, outputs: u32, frames: u32);
    fn send_midi(&mut self, event: &MidiEvent);
    fn receive_midi(&mut self) -> Option<MidiEvent>;
    fn slider_exists(&self, index: u32) -> bool;
    fn slider_name(&self, index: u32) -> String;
    fn slider_curve(&self, index: u32) -> SliderCurve;
    fn slider_is_enum(&self, index: u32) -> bool;
    fn slider_is_path(&self, index: u32) -> bool;
    fn slider_enum_names(&self, index: u32) -> Vec<String>;
    fn slider_get_value(&self, index: u32) -> f64;
    fn slider_set_value(&mut self, index: u32, value: f64, notify: bool);
    fn slider_visibility(&self, group: u8) -> u64;
    fn fetch_slider_automations(&mut self, group: u8) -> u64;
    fn save_state(&mut self) -> Option<RuntimeState>;
    fn load_state(&mut self, state: &RuntimeState);
    fn pdc_delay(&self) -> f64;
    fn author(&self) -> String;
}

/// The largest slider count ysfx has (`ysfx_max_sliders`).
pub const MAX_SLIDERS: usize = 1024;
/// 64 sliders per pending / automated bit group (`ysfx_max_slider_groups`).
pub const MAX_SLIDER_GROUPS: usize = MAX_SLIDERS / 64;

fn lowest_bit(mut bits: u64) -> usize {
    let mut n = 0;
    while bits & 1 == 0 && n < 64 {
        bits >>= 1;
        n += 1;
    }
    n
}

/// One `.rpl` bank preset beside the script (`bank->presets[i]`): its name and saved state.
#[derive(Clone, Debug, PartialEq)]
pub struct BankPreset {
    pub name: String,
    pub state: RuntimeState,
}

/// A `.rpl` bank loaded beside the script: the script's programs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bank {
    pub presets: Vec<BankPreset>,
}

/// The C++ `jsfx::Instance` without the JUCE `AudioPluginInstance` adapter.
pub struct Instance<R: JsfxRuntime> {
    pub runtime: R,
    pub bank: Option<Bank>,
    pub program: i32,
    pub slider_list: Vec<Slider>,
    pub values: Vec<f64>,
    pub changed: bool,
    pub latency_now: i32,
    pub gfx: bool,
    queued: Vec<f64>,
    pending: Vec<u64>,
    automated: Vec<u64>,
    prepared: bool,
}

impl<R: JsfxRuntime> Instance<R> {
    pub fn new(runtime: R) -> Self {
        let gfx = runtime.has_gfx();
        let mut this = Self {
            runtime,
            bank: None,
            program: 0,
            slider_list: Vec::new(),
            values: vec![0.0; MAX_SLIDERS],
            changed: false,
            latency_now: 0,
            gfx,
            queued: vec![0.0; MAX_SLIDERS],
            pending: vec![0; MAX_SLIDER_GROUPS],
            automated: vec![0; MAX_SLIDER_GROUPS],
            prepared: false,
        };
        this.runtime.set_midi_capacity(4096);
        this.make_parameters();
        this
    }

    fn make_parameters(&mut self) {
        for i in 0..MAX_SLIDERS as u32 {
            if !self.runtime.slider_exists(i) {
                continue;
            }
            let mut s = Slider {
                index: i as i32,
                parameter: self.slider_list.len() as i32,
                name: self.runtime.slider_name(i),
                ..Slider::default()
            };
            if s.name.is_empty() {
                s.name = format!("Slider {}", i + 1);
            }
            let curve = self.runtime.slider_curve(i);
            s.minimum = curve.min;
            s.maximum = curve.max;
            s.step = curve.inc;
            s.default_value = curve.def;
            s.is_enum = self.runtime.slider_is_enum(i);
            s.is_file = self.runtime.slider_is_path(i);
            if s.is_enum || s.is_file {
                s.choices = self.runtime.slider_enum_names(i);
                if s.is_file && s.maximum <= s.minimum {
                    s.maximum = s.minimum + (s.choices.len() as f64 - 1.0).max(0.0);
                }
            }
            self.values[i as usize] = self.runtime.slider_get_value(i);
            self.slider_list.push(s);
        }
    }

    /// `prepareToPlay`: the sample rate and block size, the queued sliders, `@init`, then the latency.
    pub fn prepare_to_play(&mut self, sample_rate: f64, block_size: i32) {
        self.runtime.set_sample_rate(sample_rate);
        self.runtime.set_block_size(block_size.max(1) as u32);
        self.apply_pending_sliders();
        self.runtime.init();
        self.read_back_sliders(false);
        let pdc = self.runtime.pdc_delay().round() as i32;
        self.latency_now = pdc;
        self.prepared = true;
    }

    pub fn is_prepared(&self) -> bool {
        self.prepared
    }

    pub fn reset(&mut self) {
        self.runtime.delayed_init();
    }

    /// `processBlock`: MIDI in, the audio, MIDI out, then the slider read-back and the latency check.
    /// Returns true when the latency changed (the host then tells its listeners, on the message thread).
    pub fn process(&mut self, buffer: &mut [Vec<f32>], midi_in: &[MidiEvent], total_inputs: usize, total_outputs: usize) -> (Vec<MidiEvent>, bool) {
        let frames = buffer.first().map_or(0, |b| b.len());
        self.apply_pending_sliders();
        for event in midi_in {
            let mut e = event.clone();
            e.offset = e.offset.min(frames.saturating_sub(1) as u32);
            self.runtime.send_midi(&e);
        }
        let ins = total_inputs.min(buffer.len());
        let outs = total_outputs.min(buffer.len());
        // In place: ysfx reads a frame's inputs before it writes that frame's outputs.
        self.runtime.process_float(buffer, ins as u32, outs as u32, frames as u32);
        for ch in outs..buffer.len() {
            buffer[ch].fill(0.0);
        }
        let mut midi_out = Vec::new();
        while let Some(event) = self.runtime.receive_midi() {
            if event.offset as usize >= frames {
                let mut e = event;
                e.offset = frames.saturating_sub(1) as u32;
                midi_out.push(e);
            } else {
                midi_out.push(event);
            }
        }
        self.read_back_sliders(true);
        let pdc = self.runtime.pdc_delay().round() as i32;
        let mut latency_changed = false;
        if pdc != self.latency_now {
            self.latency_now = pdc;
            latency_changed = true;
        }
        (midi_out, latency_changed)
    }

    /// A slider edit from the host or the UI: applied by the next block (or a state / prepare call).
    pub fn queue_slider(&mut self, index: i32, value: f64) {
        if index < 0 || index as usize >= MAX_SLIDERS {
            return;
        }
        let i = index as usize;
        self.queued[i] = value;
        self.values[i] = value;
        self.pending[i / 64] |= 1u64 << (i % 64);
    }

    pub fn slider_visible(&self, index: i32) -> bool {
        if index < 0 || index as usize >= MAX_SLIDERS {
            return false;
        }
        let mask = self.runtime.slider_visibility((index / 64) as u8);
        (mask >> (index % 64)) & 1 != 0
    }

    pub fn slider_value(&self, index: i32) -> f64 {
        if index < 0 || index as usize >= MAX_SLIDERS {
            0.0
        } else {
            self.values[index as usize]
        }
    }

    fn apply_pending_sliders(&mut self) {
        for g in 0..MAX_SLIDER_GROUPS {
            let mut bits = std::mem::take(&mut self.pending[g]);
            while bits != 0 {
                let bit = lowest_bit(bits);
                bits &= bits - 1;
                let index = g * 64 + bit;
                self.runtime.slider_set_value(index as u32, self.queued[index], true);
            }
        }
    }

    fn read_back_sliders(&mut self, from_audio: bool) {
        for s in &self.slider_list {
            self.values[s.index as usize] = self.runtime.slider_get_value(s.index as u32);
        }
        if !from_audio {
            return;
        }
        for g in 0..MAX_SLIDER_GROUPS {
            let bits = self.runtime.fetch_slider_automations(g as u8);
            if bits != 0 {
                self.automated[g] |= bits;
            }
        }
    }

    /// The sliders whose `slider_automate` asked for a host move since the last call (message thread).
    pub fn take_automations(&mut self) -> Vec<i32> {
        let mut out = Vec::new();
        for g in 0..MAX_SLIDER_GROUPS {
            let mut bits = std::mem::take(&mut self.automated[g]);
            while bits != 0 {
                let bit = lowest_bit(bits);
                bits &= bits - 1;
                out.push((g * 64 + bit) as i32);
            }
        }
        out
    }

    /// `getStateInformation`
    pub fn capture_state(&mut self, relative: &str, source: u64) -> SavedState {
        let mut s = SavedState { relative: relative.to_string(), source, ..SavedState::default() };
        self.apply_pending_sliders();
        if let Some(state) = self.runtime.save_state() {
            s.sliders = state.sliders;
            s.serialized = state.data;
        }
        s
    }

    /// `setStateInformation`
    pub fn restore_state(&mut self, s: &SavedState, source: u64) {
        self.changed = s.source != 0 && source != 0 && s.source != source;
        let sliders: Vec<(u32, f64)> = s.sliders.iter().copied().filter(|(i, _)| (*i as usize) < MAX_SLIDERS).collect();
        let state = RuntimeState { sliders, data: s.serialized.clone() };
        for p in &mut self.pending {
            *p = 0;
        }
        self.runtime.load_state(&state);
        self.read_back_sliders(false);
    }

    pub fn script_author(&self) -> String {
        self.runtime.author()
    }

    /// `scriptChanged`: the script's source changed since the state it was loaded with.
    pub fn script_changed(&self) -> bool {
        self.changed
    }

    /// `hasGfx`: the script has a `@gfx` section.
    pub fn instance_has_gfx(&self) -> bool {
        self.gfx
    }

    /// `latency`: the delay the script currently reports, in samples.
    pub fn latency(&self) -> i32 {
        self.latency_now
    }

    /// `getNumPrograms`: the bank's preset count (at least 1), and 1 without a bank.
    pub fn num_programs(&self) -> i32 {
        self.bank.as_ref().map_or(1, |bank| (bank.presets.len() as i32).max(1))
    }

    /// `getCurrentProgram`: the loaded bank preset's index (0 until one is set).
    pub fn current_program(&self) -> i32 {
        self.program
    }

    /// `getProgramName`: the bank preset's name, empty without a bank or out of range.
    pub fn program_name(&self, index: i32) -> String {
        match &self.bank {
            Some(bank) if index >= 0 && (index as usize) < bank.presets.len() => bank.presets[index as usize].name.clone(),
            _ => String::new(),
        }
    }

    /// `setCurrentProgram`: load the bank preset's state and read the sliders back, remembering
    /// the index; nothing happens without a bank or out of range. (The C++ then notifies its
    /// JUCE parameters; that notification is the JUCE adapter's.) `changeProgramName` is a no-op.
    pub fn set_current_program(&mut self, index: i32) -> bool {
        let state = match &self.bank {
            Some(bank) if index >= 0 && (index as usize) < bank.presets.len() => bank.presets[index as usize].state.clone(),
            _ => return false,
        };
        self.runtime.load_state(&state);
        self.read_back_sliders(false);
        self.program = index;
        true
    }

    /// `getTailLengthSeconds`: a JSFX has no tail.
    pub fn tail_length_seconds(&self) -> f64 {
        0.0
    }

    /// `acceptsMidi` / `producesMidi`: a JSFX instance takes and sends MIDI.
    pub fn accepts_midi(&self) -> bool {
        true
    }

    /// `producesMidi` (see `accepts_midi`).
    pub fn produces_midi(&self) -> bool {
        true
    }

    /// `setSliderValue`: through the slider's parameter (`toNormalised`, then the parameter's
    /// `setValue` queues the plain value), so out-of-range values clamp to the slider's range.
    /// An index the script does not have (no parameter) is ignored.
    pub fn set_slider_value(&mut self, index: i32, value: f64) {
        if index < 0 || index as usize >= MAX_SLIDERS {
            return;
        }
        if !self.slider_list.iter().any(|s| s.index == index) {
            return;
        }
        let curve = self.runtime.slider_curve(index as u32);
        let plain = to_plain(to_normalised(value, &curve) as f64, &curve);
        self.queue_slider(index, plain);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// --selftest / --jsfxbench (JsfxFormat.cpp)
// ---------------------------------------------------------------------------------------------------------------

/// The reference render's input (`tools/jsfx_ref.cpp` makes the same): two sines left, a sine and noise right.
pub fn test_input(left: &mut [f32], right: &mut [f32], lcg: &mut u32, start: i64) {
    for i in 0..left.len().min(right.len()) {
        let n = (start + i as i64) as f64;
        *lcg = lcg.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (*lcg >> 8) as f64 / 16777216.0 * 0.2 - 0.1;
        left[i] = (0.6 * (2.0 * std::f64::consts::PI * 220.0 * n / 48000.0).sin()
            + 0.3 * (2.0 * std::f64::consts::PI * 3317.0 * n / 48000.0).sin()) as f32;
        right[i] = (0.5 * (2.0 * std::f64::consts::PI * 440.0 * n / 48000.0 + 0.3).sin() + noise) as f32;
    }
}

/// FNV-1a over a float's four bytes, as the reference hash does.
pub fn hash_floats(h: u64, v: f32) -> u64 {
    let mut h = h;
    for b in v.to_bits().to_le_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

/// `hashFloats`'s seed.
pub const HASH_SEED: u64 = 14695981039346656037;

/// A slider change in the reference render: the normalized value the host sets and the plain value the script sees.
#[derive(Clone, Copy, Debug)]
pub struct SliderChange {
    pub index: u32,
    /// The host's parameter value.
    pub normalized: f64,
    /// ysfx's own slider value.
    pub plain: f64,
}

/// What a reference render compared.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderCheck {
    /// Reference points compared.
    pub points: usize,
    /// The largest difference between the slot and ysfx run directly.
    pub max_direct: f32,
    /// The largest difference against upstream ysfx's reference.
    pub max_upstream: f32,
    /// FNV-1a of the slot's output, every frame.
    pub hash: u64,
}

impl RenderCheck {
    pub fn matches_upstream(&self, reference_hash: u64) -> bool {
        self.max_upstream <= 1.0e-5 && (reference_hash == 0 || self.hash == reference_hash)
    }
}

/// The reference render of `--selftest`: `blocks` blocks of `block` frames through the slot ([`Instance`]) and
/// through ysfx run directly, with the same input, compared frame by frame and every 61st frame against the
/// upstream reference. `change_at` is the block where the slider changes (as in the C++: block 32).
#[allow(clippy::too_many_arguments)]
pub fn compare_render<A: JsfxRuntime, B: JsfxRuntime>(
    slot: &mut Instance<A>,
    direct: &mut B,
    reference: &[(f32, f32)],
    block: usize,
    blocks: usize,
    change_at: usize,
    change: SliderChange,
) -> RenderCheck {
    let mut check = RenderCheck { hash: HASH_SEED, ..RenderCheck::default() };
    let mut slot_left = vec![0.0f32; block];
    let mut slot_right = vec![0.0f32; block];
    let mut direct_left = vec![0.0f32; block];
    let mut direct_right = vec![0.0f32; block];
    let mut lcg = 12345u32;
    let mut lcg2 = 12345u32;
    let mut frame = 0i64;
    let mut point = 0usize;
    for b in 0..blocks {
        if b == change_at {
            slot.queue_slider(change.index as i32, change.normalized);
            direct.slider_set_value(change.index, change.plain, true);
        }
        test_input(&mut slot_left, &mut slot_right, &mut lcg, frame);
        test_input(&mut direct_left, &mut direct_right, &mut lcg2, frame);
        let mut slot_buffer = vec![slot_left.clone(), slot_right.clone()];
        let (_, _) = slot.process(&mut slot_buffer, &[], 2, 2);
        let mut direct_buffer = vec![direct_left.clone(), direct_right.clone()];
        direct.process_float(&mut direct_buffer, 2, 2, block as u32);
        for i in 0..block {
            let (l, r) = (slot_buffer[0][i], slot_buffer[1][i]);
            check.max_direct = check.max_direct.max((l - direct_buffer[0][i]).abs()).max((r - direct_buffer[1][i]).abs());
            check.hash = hash_floats(hash_floats(check.hash, l), r);
            if frame % 61 == 0 && point < reference.len() {
                check.max_upstream = check.max_upstream.max((l - reference[point].0).abs()).max((r - reference[point].1).abs());
                point += 1;
            }
            frame += 1;
        }
    }
    check.points = point;
    check
}

/// One `--jsfxbench` line: nanoseconds per stereo frame and the share of one core in real time.
pub fn bench_line(ns_per_frame: f64, sample_rate: f64) -> (f64, f64) {
    (ns_per_frame, ns_per_frame * sample_rate / 1.0e7)
}

/// `--selftest`'s reference render shape (JsfxFormat.cpp): 512-frame blocks, 64 of them, the slider
/// moving at block 32, at 48 kHz.
pub const SELFTEST_BLOCK: usize = 512;
pub const SELFTEST_BLOCKS: usize = 64;
pub const SELFTEST_CHANGE_AT: usize = 32;
pub const SELFTEST_RATE: f64 = 48000.0;

/// The outcome of `--selftest`'s reference-render part: `OK (notes)` or `ERROR <what failed>`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelfTestReport {
    pub notes: Vec<String>,
    pub error: Option<String>,
}

impl SelfTestReport {
    pub fn ok(&self) -> bool {
        self.error.is_none()
    }

    /// The C++ return string.
    pub fn to_string(&self) -> String {
        match &self.error {
            Some(e) => format!("ERROR {e}"),
            None => format!("OK ({})", self.notes.join("; ")),
        }
    }
}

impl std::fmt::Display for SelfTestReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.to_string())
    }
}

/// `--selftest`'s reference render through the ysfx trait: the slot ([`Instance`]) and ysfx run
/// directly, prepared alike, compared frame by frame and against the upstream reference; then the
/// slider reads back and the saved state round-trips into a fresh slot (`make_slot`). The C++ throws
/// on the first failed check; here the first failure is the report's error.
#[allow(clippy::too_many_arguments)]
pub fn run_selftest<A: JsfxRuntime, B: JsfxRuntime>(
    slot: &mut Instance<A>,
    direct: &mut B,
    make_slot: impl FnOnce() -> Instance<A>,
    reference: &[(f32, f32)],
    reference_hash: u64,
    expected_parameters: usize,
    relative: &str,
    source: u64,
    change: SliderChange,
) -> SelfTestReport {
    fn require(ok: bool, what: impl Into<String>) -> Result<(), String> {
        if ok { Ok(()) } else { Err(what.into()) }
    }
    let run = |slot: &mut Instance<A>, direct: &mut B| -> Result<Vec<String>, String> {
        require(slot.slider_list.len() == expected_parameters, format!("the script has {} sliders, expected {expected_parameters}", slot.slider_list.len()))?;
        slot.prepare_to_play(SELFTEST_RATE, SELFTEST_BLOCK as i32);
        direct.set_sample_rate(SELFTEST_RATE);
        direct.set_block_size(SELFTEST_BLOCK as u32);
        direct.init();
        let check = compare_render(slot, direct, reference, SELFTEST_BLOCK, SELFTEST_BLOCKS, SELFTEST_CHANGE_AT, change);
        require(check.max_direct == 0.0, format!("the slot differs from ysfx run directly (max {})", check.max_direct))?;
        require(check.points == reference.len(), "reference points")?;
        require(check.max_upstream <= 1.0e-5, format!("the slot differs from upstream ysfx's reference (max {})", check.max_upstream))?;
        let curve = slot.runtime.slider_curve(change.index);
        let read_back = to_normalised(slot.slider_value(change.index as i32), &curve) as f64;
        require((read_back - change.normalized).abs() < 1.0e-6, "the changed slider reads back")?;

        let mut notes = vec![format!("reference: {} points, max |slot - upstream| {:.9}", check.points, check.max_upstream)];
        if reference_hash != 0 && check.hash == reference_hash {
            notes.push(format!("all {} frames bit-identical", SELFTEST_BLOCK * SELFTEST_BLOCKS));
        } else {
            notes.push("hash differs (another libm)".to_string());
        }

        let saved = slot.capture_state(relative, source);
        require(!saved.relative.is_empty() && saved.source == source, "the saved state's id / hash")?;
        let mut decoded = SavedState::default();
        require(decode_state(&encode_state(&saved), &mut decoded) && decoded == saved, "the saved state round-trips")?;
        let mut fresh = make_slot();
        fresh.restore_state(&saved, source);
        require(!fresh.changed, "the restored script counts as changed")?;
        require((fresh.slider_value(change.index as i32) - change.plain).abs() < 1.0e-9, "a restored slider")?;
        Ok(notes)
    };
    match run(slot, direct) {
        Ok(notes) => SelfTestReport { notes, error: None },
        Err(e) => SelfTestReport { notes: Vec::new(), error: Some(e) },
    }
}

/// `--jsfxbench`'s report: the header is the C++'s, the floor is a copy of the test signal, then one
/// line per script (warm-up blocks untimed, the timed blocks measured with `clock`, nanoseconds).
pub struct BenchOutcome {
    pub text: String,
    pub scripts: usize,
}

/// The bench header (round 190pj, as the C++ prints it).
pub fn bench_header(blocks: usize) -> String {
    format!("# JSFX CPU per instance (round 190pj): ns per stereo frame at 48 kHz, 512-frame blocks, {blocks} blocks of the test signal; share = % of one core in real time\nscript\tns_per_frame\tshare_pct\n")
}

/// Runs the bench over `entries` ((relative name, the ysfx runtime or its load error)): each script is
/// prepared at 48 kHz / 512 frames, warmed up for 20 blocks, then timed over `blocks` blocks of the
/// test signal. `clock` returns nanoseconds (a monotonic clock in the app, a scripted one in tests).
pub fn run_bench<R: JsfxRuntime>(
    entries: Vec<(String, Result<R, String>)>,
    mut clock: impl FnMut() -> u64,
    blocks: usize,
    block: usize,
) -> BenchOutcome {
    let mut lines = vec![bench_header(blocks).trim_end_matches('\n').to_string()];
    // the floor: generating the test signal and copying it
    {
        let mut l = vec![0.0f32; block];
        let mut r = vec![0.0f32; block];
        let mut lcg = 1u32;
        let t0 = clock();
        let mut sink = 0.0f32;
        for b in 0..blocks {
            test_input(&mut l, &mut r, &mut lcg, (b * block) as i64);
            for i in 0..block {
                sink += l[i] * 0.5 + r[i] * 0.5;
            }
        }
        std::hint::black_box(sink);
        let ns = (clock().saturating_sub(t0)) as f64;
        let per_frame = ns / (blocks * block) as f64;
        let (_, share) = bench_line(per_frame, SELFTEST_RATE);
        lines.push(format!("(test signal + copy)\t{per_frame:.2}\t{share:.3}"));
    }
    let count = entries.len();
    for (name, runtime) in entries {
        let runtime = match runtime {
            Ok(runtime) => runtime,
            Err(error) => {
                lines.push(format!("{name}\tERROR {error}"));
                continue;
            }
        };
        let mut instance = Instance::new(runtime);
        instance.prepare_to_play(SELFTEST_RATE, block as i32);
        let mut buffer = vec![vec![0.0f32; block], vec![0.0f32; block]];
        let mut lcg = 1u32;
        for b in 0..20 {
            let (left, right) = buffer.split_at_mut(1);
            test_input(&mut left[0], &mut right[0], &mut lcg, (b * block) as i64);
            instance.process(&mut buffer, &[], 2, 2);
        }
        let mut ns = 0.0f64;
        for b in 0..blocks {
            let (left, right) = buffer.split_at_mut(1);
            test_input(&mut left[0], &mut right[0], &mut lcg, (b * block) as i64);
            let t0 = clock();
            instance.process(&mut buffer, &[], 2, 2);
            ns += (clock().saturating_sub(t0)) as f64;
        }
        let per_frame = ns / (blocks * block) as f64;
        let (_, share) = bench_line(per_frame, SELFTEST_RATE);
        lines.push(format!("{name}\t{per_frame:.1}\t{share:.3}"));
    }
    BenchOutcome { text: format!("{}\n", lines.join("\n")), scripts: count }
}

/// A monotonic nanosecond clock for the bench (`std::time::Instant`).
pub struct SteadyClock(std::time::Instant);

impl SteadyClock {
    pub fn new() -> Self {
        Self(std::time::Instant::now())
    }

    pub fn now_ns(&self) -> u64 {
        self.0.elapsed().as_nanos() as u64
    }
}

impl Default for SteadyClock {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tests (tests/Jsfx190pjTests.inc, plus the slider helpers)
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn the_jsfx_format_flags_match_the_cxx() {
        // JsfxFormat.h: can scan, trivial to scan (PluginHost scans in its own process), no
        // unblocked message thread needed.
        assert!(can_scan_for_plugins());
        assert!(is_trivial_to_scan());
        assert!(!requires_unblocked_message_thread_during_creation());
    }

    // jsfx190pj_paths_and_ids
    #[test]
    fn paths_and_ids() {
        assert_eq!(normalise("C:\\Users\\me\\JSFX\\..\\JSFX\\a.jsfx"), "C:/Users/me/JSFX/a.jsfx");
        assert_eq!(normalise("/home/me//JSFX/./Utility/"), "/home/me/JSFX/Utility");
        assert_eq!(normalise("//server/share/x"), "//server/share/x");
        assert!(is_inside("/home/me/JSFX/Utility/v.jsfx", "/home/me/JSFX", false));
        assert!(!is_inside("/home/me/JSFXother/v.jsfx", "/home/me/JSFX", false));
        assert!(!is_inside("/home/me/JSFX/../secret.txt", "/home/me/JSFX", false));
        assert!(is_inside("c:/users/ME/jsfx/a.jsfx", "C:\\Users\\me\\JSFX", true));
        assert!(!is_inside("c:/users/ME/jsfx/a.jsfx", "C:\\Users\\me\\JSFX", false));

        let roots: Vec<String> = ["/home/me/Documents/LYNX/JSFX", "/home/me/.config/LYNX/JSFX pack", "/home/me/.config/REAPER/Effects", "/home/me/.config/REAPER/Effects/Saike"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let at = locate("/home/me/.config/LYNX/JSFX pack/chokehold/Clipper/soft_clipper.jsfx", &roots, false);
        assert_eq!((at.root, at.relative.as_str()), (1, "chokehold/Clipper/soft_clipper.jsfx"));
        let at = locate("/home/me/.config/REAPER/Effects/Saike/Tight_Compressor.jsfx", &roots, false);
        assert_eq!((at.root, at.relative.as_str()), (3, "Tight_Compressor.jsfx"));
        assert_eq!(locate("/tmp/x.jsfx", &roots, false).root, -1);

        assert_eq!(unique_id_of("Utility/volume.jsfx", false), unique_id_of("utility\\VOLUME.jsfx", false));
        assert_ne!(unique_id_of("Utility/volume.jsfx", false), unique_id_of("Utility/volume.jsfx", true));
        assert_ne!(unique_id_of("Utility/volume.jsfx", false), unique_id_of("Utility/volume2.jsfx", false));
        assert_ne!(source_hash(b"abc"), source_hash(b"abd"));
        assert_eq!(source_hash(b""), 14695981039346656037);
    }

    // jsfx190pj_headers_and_roles
    #[test]
    fn headers_and_roles() {
        assert!(looks_like_jsfx(b"desc:Volume\nslider1:v=0<-12,12>Gain\n"));
        assert!(looks_like_jsfx(b"// This effect Copyright (C) 2004 and later Cockos Incorporated\n// License: LGPL\n\ndesc: 3-Band EQ\n"));
        assert!(looks_like_jsfx(b"\xef\xbb\xbfdesc:BOM first\n"));
        assert!(looks_like_jsfx(b"version: 1.0\nauthor: me\ndesc:Late desc\n"));
        assert!(!looks_like_jsfx(b"hello world\ndesc:not a header\n"));
        assert!(!looks_like_jsfx(b"@init\ndesc:\n"));
        assert!(!looks_like_jsfx(b""));

        assert!(list_as_generator(0, &[], "x.jsfx"));
        assert!(list_as_generator(2, &["utility".into(), "synth".into()], "x.jsfx"));
        assert!(list_as_generator(2, &["MIDI".into()], "x.jsfx"));
        assert!(list_as_generator(2, &[], "midi/midi_transpose"));
        assert!(!list_as_generator(2, &["processing".into(), "gain".into()], "Utility/volume.jsfx"));
        assert!(list_as_effect(2, 2) && list_as_effect(0, 0) && !list_as_effect(0, 2));
    }

    // jsfx190pj_saved_state
    #[test]
    fn saved_state() {
        let s = SavedState {
            relative: "chokehold/Clipper/soft_clipper.jsfx".into(),
            source: 0x0123_4567_89ab_cdef,
            sliders: vec![(0, -3.5), (1, 12.0), (255, 1.0e-300)],
            serialized: vec![0, 1, 2, 255],
        };
        let bytes = encode_state(&s);
        let mut back = SavedState::default();
        assert!(decode_state(&bytes, &mut back));
        assert_eq!(back, s);

        let mut untouched = SavedState { relative: "keep".into(), ..SavedState::default() };
        assert!(!decode_state(b"VC2!xxxxxxxx", &mut untouched) && untouched.relative == "keep");
        for cut in 0..bytes.len() {
            assert!(!decode_state(&bytes[..cut], &mut untouched));
        }
        assert_eq!(untouched.relative, "keep");

        let mut big = bytes.clone();
        let count_at = 4 + 4 + 4 + s.relative.len() + 8;
        big[count_at + 3] = 0x7f;
        assert!(!decode_state(&big, &mut untouched));
    }

    #[test]
    fn the_file_policy_lists_the_roots_their_data_folders_and_the_project() {
        let roots = vec!["/home/me/JSFX".to_string(), "/home/me/pack".to_string()];
        let folders = policy_folders(&roots, Some("/home/me/project"));
        assert!(may_read("/home/me/JSFX/Utility/v.jsfx", &folders, false));
        assert!(may_read("/home/me/JSFX/Data/sample.wav", &folders, false));
        assert!(may_read("/home/me/Data/sample.wav", &folders, false));
        assert!(may_read("/home/me/project/take.wav", &folders, false));
        assert!(!may_read("/home/me/elsewhere/secret.txt", &folders, false));
    }

    #[test]
    fn user_folders_are_absolute_trimmed_and_unique() {
        let text = " /a/b \n\n/c/d\n/a/b\nrelative/path\n";
        assert_eq!(parse_user_folders(text), vec!["/a/b".to_string(), "/c/d".to_string()]);
        assert_eq!(join_user_folders(&["/a/b".into(), "/c/d".into()]), "/a/b\n/c/d\n");
        assert_eq!(join_user_folders(&[]), "");
    }

    #[test]
    fn a_scan_finds_jsfx_and_reaper_style_headers() {
        let entries = vec![
            ("/r/a.jsfx".to_string(), true, false, vec![], 10),
            ("/r/plain".to_string(), true, false, b"desc:Plain\n@sample\nspl0=spl0;\n".to_vec(), 30),
            ("/r/README".to_string(), true, false, b"not a script\n".to_vec(), 13),
            ("/r/.hidden.jsfx".to_string(), true, true, vec![], 10),
            ("/r/dir.jsfx".to_string(), false, false, vec![], 0),
        ];
        assert_eq!(scan_files(&entries), vec!["/r/a.jsfx".to_string(), "/r/plain".to_string()]);
        assert!(file_might_contain_jsfx("/r/a.jsfx", true, 1, b""));
        assert!(file_might_contain_jsfx("/r/plain", true, 30, b"desc:X\n"));
        assert!(!file_might_contain_jsfx("/r/README", true, 13, b"not a script\n"));
        assert!(!file_might_contain_jsfx("/r/plain", false, 30, b"desc:X\n"));
    }

    // JsfxFormat.cpp selfTest (findAllTypesForFile on the bundled pack and its hand-written scripts)
    #[test]
    fn find_all_types_builds_descriptions_from_headers() {
        let pack_roots = vec!["/home/me/.config/LYNX/JSFX pack".to_string()];
        let clipper = "/home/me/.config/LYNX/JSFX pack/chokehold/Clipper/soft_clipper.jsfx";
        let tags = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        // soft_clipper.jsfx: desc/author/tags as written, 2 in / 2 out: an effect only, and its id is
        // the relative path's (selfTest: "the soft clipper's id").
        let header = Header::from_reported(
            clipper,
            " Soft Clipper ",
            " chokehold ",
            tags(&["processing", "gain", "amplitude", "clipper", "distortion", "saturation"]),
            2,
            2,
        );
        let found = find_all_types_for_file(clipper, true, 100, b"", &header, &pack_roots, false, 111, 222);
        assert_eq!(found.len(), 1);
        let fx = &found[0];
        assert!(!fx.is_instrument);
        assert_eq!(fx.name, "Soft Clipper");
        assert_eq!(fx.descriptive_name, "Soft Clipper");
        assert_eq!(fx.plugin_format_name, "JSFX");
        assert_eq!(fx.category, "processing");
        assert_eq!(fx.manufacturer_name, "chokehold");
        assert_eq!(fx.file_or_identifier, clipper);
        assert_eq!(fx.unique_id, unique_id_of("chokehold/Clipper/soft_clipper.jsfx", false));
        assert_eq!(fx.deprecated_uid, fx.unique_id);
        assert_eq!((fx.num_input_channels, fx.num_output_channels), (2, 2));
        assert_eq!((fx.last_file_mod_time_ms, fx.last_info_update_time_ms), (111, 222));

        // midi_chord_trigger.jsfx: in_pin/out_pin none (0/0), tags midi…: effect and generator both
        // (selfTest: "listed as an effect and a generator"), effect first, one id per role.
        let chord = "/home/me/.config/LYNX/JSFX pack/chokehold/MIDI/midi_chord_trigger.jsfx";
        let header = Header::from_reported(chord, "MIDI Chord Trigger", "chokehold", tags(&["midi", "utility", "chords"]), 0, 0);
        let found = find_all_types_for_file(chord, true, 100, b"", &header, &pack_roots, false, 0, 0);
        assert_eq!(found.len(), 2);
        assert!(!found[0].is_instrument && found[1].is_instrument);
        assert_eq!(found[0].unique_id, unique_id_of("chokehold/MIDI/midi_chord_trigger.jsfx", false));
        assert_eq!(found[1].unique_id, unique_id_of("chokehold/MIDI/midi_chord_trigger.jsfx", true));
        assert_eq!(found[0].category, "midi");
        assert_eq!((found[0].num_input_channels, found[1].num_input_channels), (2, 0));

        // test_signals.jsfx: no input pins, 2 out, a "synth" tag: a generator only (selfTest).
        let signals = "/home/me/.config/LYNX/JSFX pack/chokehold/Generator/test_signals.jsfx";
        let header = Header::from_reported(signals, "Test Signals", "chokehold", tags(&["utility", "synth", "noise", "tone"]), 0, 2);
        let found = find_all_types_for_file(signals, true, 100, b"", &header, &pack_roots, false, 0, 0);
        assert_eq!(found.len(), 1);
        assert!(found[0].is_instrument);
        assert_eq!(found[0].category, "utility");

        // The selfTest's hand-written scripts: no author line -> manufacturer "JSFX"; first tag is the
        // category; the synth (in_pin none) is a generator only.
        let gain = "/tmp/scripts/gain.jsfx";
        let header = Header::from_reported(gain, "LYNX test - gain + one-pole lowpass", "", tags(&["utility", "test"]), 2, 2);
        let found = find_all_types_for_file(gain, true, 10, b"", &header, &[], false, 0, 0);
        assert_eq!(found.len(), 1);
        assert!(!found[0].is_instrument);
        assert_eq!(found[0].manufacturer_name, "JSFX");
        assert_eq!(found[0].unique_id, unique_id_of("gain.jsfx", false));

        let synth = "/tmp/scripts/synth.jsfx";
        let header = Header::from_reported(synth, "LYNX test - MIDI sine synth", "", tags(&["instrument", "test"]), 0, 2);
        let found = find_all_types_for_file(synth, true, 10, b"", &header, &[], false, 0, 0);
        assert_eq!(found.len(), 1);
        assert!(found[0].is_instrument && found[0].manufacturer_name == "JSFX" && found[0].category == "instrument");

        // No tags: the category is the parent folder's name; outside every root the id is the file name.
        let volume = "/r/Utility/volume.jsfx";
        let header = Header::from_reported(volume, "Volume", "me", vec![], 2, 2);
        let found = find_all_types_for_file(volume, true, 10, b"", &header, &pack_roots, false, 0, 0);
        assert_eq!(found[0].category, "Utility");
        assert_eq!(found[0].unique_id, unique_id_of("volume.jsfx", false));

        // Gates: an unreadable header, a relative or missing path, and a non-JSFX extensionless file
        // describe nothing; an extensionless REAPER-style script (desc: head) still does (selfTest).
        assert!(find_all_types_for_file(volume, true, 10, b"", &Header::failed(), &pack_roots, false, 0, 0).is_empty());
        assert!(find_all_types_for_file("volume.jsfx", true, 10, b"", &header, &pack_roots, false, 0, 0).is_empty());
        assert!(find_all_types_for_file(volume, false, 10, b"", &header, &pack_roots, false, 0, 0).is_empty());
        assert!(find_all_types_for_file("/r/README", true, 13, b"not a script\n", &header, &pack_roots, false, 0, 0).is_empty());
        let plain = "/tmp/volume";
        let header = Header::from_reported(plain, "Plain volume", "", vec![], 1, 1);
        let found = find_all_types_for_file(plain, true, 30, b"desc:Plain volume\n", &header, &pack_roots, false, 0, 0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].unique_id, unique_id_of("volume", false));

        assert!(!plugin_needs_rescanning(100, 100));
        assert!(plugin_needs_rescanning(101, 100));
    }

    #[test]
    fn header_names_fall_back_to_the_file_stem() {
        // readHeader: a blank reported name takes the file's stem; getNameOfPluginFromIdentifier does
        // the same when the header could not be read at all.
        let header = Header::from_reported("/p/My Verb.jsfx", "  ", "  me  ", vec![], 2, 2);
        assert!(header.ok);
        assert_eq!(header.name, "My Verb");
        assert_eq!(header.author, "me");
        assert_eq!(name_of_plugin_from_identifier("/p/My Verb.jsfx", &header), "My Verb");
        assert_eq!(name_of_plugin_from_identifier("/p/My Verb.jsfx", &Header::failed()), "My Verb");
        assert_eq!(name_of_plugin_from_identifier("/p/volume", &Header::failed()), "volume");
    }

    #[test]
    fn the_roots_keep_their_priority_order() {
        let roots = roots("/u", "/p", Some("/r"), &["/u".to_string(), "/x".to_string()]);
        assert_eq!(roots, vec!["/u", "/p", "/r", "/x"]);
    }

    #[test]
    fn sliders_use_the_script_curves() {
        let linear = SliderCurve { min: -60.0, max: 24.0, inc: 0.1, shape: 0, ..SliderCurve::default() };
        assert!((normalized_to_value(0.5, &linear) - -18.0).abs() < 1e-12);
        assert!((value_to_normalized(-18.0, &linear) - 0.5).abs() < 1e-12);
        let log = SliderCurve { min: 20.0, max: 20000.0, shape: 1, ..SliderCurve::default() };
        let mid = normalized_to_value(0.5, &log);
        assert!(mid > 600.0 && mid < 660.0, "log middle {mid}");
        assert!((value_to_normalized(mid, &log) - 0.5).abs() < 1e-9);
        let sqr = SliderCurve { min: 0.0, max: 1.0, shape: 2, modifier: 2.0, ..SliderCurve::default() };
        assert!((normalized_to_value(0.5, &sqr) - 0.25).abs() < 1e-12);
        assert!((value_to_normalized(0.25, &sqr) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn slider_text_and_steps() {
        let s = Slider { index: 2, is_enum: true, choices: vec!["Off".into(), "Low".into(), "High".into()], minimum: 0.0, maximum: 2.0, ..Slider::default() };
        assert_eq!(num_steps(&s, 1000), 3);
        assert_eq!(text_of(&s, 1.0), "Low");
        assert_eq!(text_of(&s, 7.0), "7");
        let stepped = Slider { step: 0.5, minimum: 0.0, maximum: 10.0, ..Slider::default() };
        assert_eq!(num_steps(&stepped, 1000), 21);
        assert_eq!(text_of(&stepped, 1.25), "1.2");
        let plain = Slider { step: 0.0, ..Slider::default() };
        assert_eq!(num_steps(&plain, 1000), 1000);
    }

    // A stand-in runtime: sliders are plain values, the state is what was set.
    struct Fake {
        sliders: BTreeMap<u32, f64>,
        state: RuntimeState,
        pdc: f64,
        inited: bool,
    }
    impl Fake {
        fn new(sliders: &[(u32, f64)]) -> Self {
            Self { sliders: sliders.iter().copied().collect(), state: RuntimeState::default(), pdc: 0.0, inited: false }
        }
    }
    impl JsfxRuntime for Fake {
        fn set_sample_rate(&mut self, _rate: f64) {}
        fn set_block_size(&mut self, _size: u32) {}
        fn init(&mut self) { self.inited = true; }
        fn delayed_init(&mut self) {}
        fn has_gfx(&self) -> bool { false }
        fn set_midi_capacity(&mut self, _capacity: u32) {}
        fn process_float(&mut self, buffer: &mut [Vec<f32>], inputs: u32, outputs: u32, frames: u32) {
            let pairs = (inputs as usize).min(outputs as usize).min(buffer.len());
            for ch in 0..pairs {
                for k in 0..frames as usize {
                    let v = buffer[ch][k];
                    buffer[ch][k] = v;
                }
            }
        }
        fn send_midi(&mut self, _event: &MidiEvent) {}
        fn receive_midi(&mut self) -> Option<MidiEvent> { None }
        fn slider_exists(&self, index: u32) -> bool { self.sliders.contains_key(&index) }
        fn slider_name(&self, index: u32) -> String { format!("Slider {index}") }
        fn slider_curve(&self, _index: u32) -> SliderCurve { SliderCurve { min: 0.0, max: 1.0, ..SliderCurve::default() } }
        fn slider_is_enum(&self, _index: u32) -> bool { false }
        fn slider_is_path(&self, _index: u32) -> bool { false }
        fn slider_enum_names(&self, _index: u32) -> Vec<String> { Vec::new() }
        fn slider_get_value(&self, index: u32) -> f64 { self.sliders[&index] }
        fn slider_set_value(&mut self, index: u32, value: f64, _notify: bool) { self.sliders.insert(index, value); }
        fn slider_visibility(&self, _group: u8) -> u64 { u64::MAX }
        fn fetch_slider_automations(&mut self, _group: u8) -> u64 { 0 }
        fn save_state(&mut self) -> Option<RuntimeState> {
            self.state.sliders = self.sliders.iter().map(|(&i, &v)| (i, v)).collect();
            Some(self.state.clone())
        }
        fn load_state(&mut self, state: &RuntimeState) {
            for &(i, v) in &state.sliders { self.sliders.insert(i, v); }
        }
        fn pdc_delay(&self) -> f64 { self.pdc }
        fn author(&self) -> String { "test".into() }
    }

    #[test]
    fn the_panel_reads_and_slider_value_follow_the_cxx() {
        // JsfxFormat.cpp: scriptChanged / hasGfx / latency reads, and setSliderValue through the
        // slider's parameter (the fake's curve is the identity range 0..1).
        let mut instance = Instance::new(Fake::new(&[(0, 0.0), (1, 0.5)]));
        assert!(!instance.script_changed());
        assert!(!instance.instance_has_gfx());
        assert_eq!(instance.latency(), 0);
        instance.latency_now = 23;
        assert_eq!(instance.latency(), 23);

        instance.set_slider_value(1, 0.75);
        assert_eq!(instance.slider_value(1), 0.75);
        instance.set_slider_value(1, 2.0); // clamps through toNormalised
        assert_eq!(instance.slider_value(1), 1.0);
        instance.set_slider_value(1, -1.0);
        assert_eq!(instance.slider_value(1), 0.0);
        // No such slider (no parameter) and out-of-range indexes are ignored.
        instance.set_slider_value(7, 0.5);
        assert_eq!(instance.slider_value(7), 0.0);
        instance.set_slider_value(-1, 0.5);
        instance.set_slider_value(MAX_SLIDERS as i32, 0.5);
        instance.prepare_to_play(48000.0, 512);
        assert_eq!(instance.runtime.slider_get_value(1), 0.0);
        assert!(!instance.runtime.sliders.contains_key(&7));
    }

    #[test]
    fn bank_programs_load_their_state_as_the_cxx() {
        // No bank: one unnamed program, setting one does nothing.
        let mut instance = Instance::new(Fake::new(&[(0, 0.0), (1, 0.5)]));
        assert_eq!(instance.num_programs(), 1);
        assert_eq!(instance.current_program(), 0);
        assert_eq!(instance.program_name(0), "");
        assert!(!instance.set_current_program(0));
        assert_eq!(instance.tail_length_seconds(), 0.0);
        assert!(instance.accepts_midi() && instance.produces_midi());
        // A bank beside the script: its presets are the programs.
        instance.bank = Some(Bank {
            presets: vec![
                BankPreset { name: "Quiet".into(), state: RuntimeState { sliders: vec![(1, 0.25)], data: Vec::new() } },
                BankPreset { name: "Loud".into(), state: RuntimeState { sliders: vec![(1, 1.0)], data: b"loud".to_vec() } },
            ],
        });
        assert_eq!(instance.num_programs(), 2);
        assert_eq!(instance.program_name(0), "Quiet");
        assert_eq!(instance.program_name(1), "Loud");
        assert_eq!(instance.program_name(2), "");
        assert_eq!(instance.program_name(-1), "");
        assert!(instance.set_current_program(1));
        assert_eq!(instance.current_program(), 1);
        assert_eq!(instance.runtime.slider_get_value(1), 1.0);
        assert_eq!(instance.slider_value(1), 1.0);
        assert!(instance.set_current_program(0));
        assert_eq!(instance.slider_value(1), 0.25);
        assert!(!instance.set_current_program(2));
        assert!(!instance.set_current_program(-1));
        assert_eq!(instance.current_program(), 0);
        // An empty bank still reports one program.
        instance.bank = Some(Bank::default());
        assert_eq!(instance.num_programs(), 1);
        assert!(!instance.set_current_program(0));
    }

    #[test]
    fn the_instance_queues_sliders_and_round_trips_its_state() {
        let mut instance = Instance::new(Fake::new(&[(0, 0.0), (1, 0.5)]));
        assert_eq!(instance.slider_list.len(), 2);
        assert!(instance.slider_visible(1));
        instance.queue_slider(1, 0.75);
        assert_eq!(instance.slider_value(1), 0.75);
        instance.prepare_to_play(48000.0, 512);
        assert!(instance.runtime.inited);
        assert_eq!(instance.runtime.slider_get_value(1), 0.75);

        let saved = instance.capture_state("x/y.jsfx", 42);
        assert_eq!(saved.relative, "x/y.jsfx");
        assert_eq!(saved.source, 42);
        assert_eq!(saved.sliders, vec![(0, 0.0), (1, 0.75)]);

        let mut other = Instance::new(Fake::new(&[(0, 0.0), (1, 0.0)]));
        other.restore_state(&saved, 42);
        assert!(!other.changed);
        assert_eq!(other.slider_value(1), 0.75);
        other.restore_state(&saved, 43);
        assert!(other.changed);
    }

    fn reference_output(blocks: usize, block: usize) -> (Vec<(f32, f32)>, u64) {
        let mut points = Vec::new();
        let mut hash = HASH_SEED;
        let mut lcg = 12345u32;
        let mut frame = 0i64;
        for _ in 0..blocks {
            let mut l = vec![0.0f32; block];
            let mut r = vec![0.0f32; block];
            test_input(&mut l, &mut r, &mut lcg, frame);
            for i in 0..block {
                hash = hash_floats(hash_floats(hash, l[i]), r[i]);
                if frame % 61 == 0 {
                    points.push((l[i], r[i]));
                }
                frame += 1;
            }
        }
        (points, hash)
    }

    #[test]
    fn the_selftest_flow_prepares_compares_and_restores() {
        let (reference, hash) = reference_output(SELFTEST_BLOCKS, SELFTEST_BLOCK);
        let change = SliderChange { index: 0, normalized: 0.25, plain: 0.25 };
        let mut slot = Instance::new(Fake::new(&[(0, 0.0), (1, 0.5)]));
        let mut direct = Fake::new(&[(0, 0.0), (1, 0.5)]);
        let report = run_selftest(&mut slot, &mut direct, || Instance::new(Fake::new(&[(0, 0.0), (1, 0.0)])), &reference, hash, 2, "x/y.jsfx", 42, change);
        assert!(report.ok(), "{}", report.error.as_deref().unwrap_or_default());
        assert!(report.to_string().contains("bit-identical"), "{}", report.to_string());
        assert!(report.to_string().contains("all 32768 frames"));

        // a wrong upstream reference fails at the upstream check
        let mut wrong = reference.clone();
        wrong[0].0 += 1.0;
        let mut slot = Instance::new(Fake::new(&[(0, 0.0), (1, 0.5)]));
        let mut direct = Fake::new(&[(0, 0.0), (1, 0.5)]);
        let report = run_selftest(&mut slot, &mut direct, || Instance::new(Fake::new(&[(0, 0.0), (1, 0.0)])), &wrong, 0, 2, "x/y.jsfx", 42, change);
        assert!(!report.ok());
        assert!(report.to_string().contains("upstream"), "{}", report.to_string());
    }

    #[test]
    fn the_bench_flow_warms_up_times_and_reports() {
        use std::cell::Cell;
        use std::rc::Rc;
        let now = Rc::new(Cell::new(0u64));
        let clock = {
            let now = now.clone();
            move || {
                let t = now.get() + 204_800;
                now.set(t);
                t
            }
        };
        let outcome = run_bench(
            vec![
                ("gain.jsfx".to_string(), Ok(Fake::new(&[(0, 0.0)]))),
                ("broken.jsfx".to_string(), Err("JSFX compile failed".to_string())),
            ],
            clock,
            400,
            512,
        );
        assert_eq!(outcome.scripts, 2);
        assert!(outcome.text.starts_with("# JSFX CPU per instance (round 190pj)"));
        assert!(outcome.text.contains("(test signal + copy)\t1.00\t0.005"), "{}", outcome.text);
        assert!(outcome.text.contains("gain.jsfx\t400.0\t1.920"), "{}", outcome.text);
        assert!(outcome.text.contains("broken.jsfx\tERROR JSFX compile failed"), "{}", outcome.text);
        assert!(outcome.text.ends_with('\n'));
        let clock = SteadyClock::new();
        assert!(clock.now_ns() < 1_000_000_000);
    }

    #[test]
    fn process_moves_audio_in_place_and_clamps_midi() {
        let mut instance = Instance::new(Fake::new(&[(0, 0.0)]));
        instance.prepare_to_play(48000.0, 512);
        let mut buffer = vec![vec![0.5f32, -0.5, 0.25], vec![1.0, 2.0, 3.0]];
        let midi = vec![MidiEvent { offset: 99, data: vec![0x90, 60, 100] }];
        let out = instance.process(&mut buffer, &midi, 2, 2);
        assert_eq!(buffer[0], vec![0.5, -0.5, 0.25]);
        assert_eq!(buffer[1], vec![1.0, 2.0, 3.0]);
        assert!(out.0.is_empty());
        assert!(!out.1);
    }

    fn state_bits_equal(a: &SavedState, b: &SavedState) -> bool {
        a.relative == b.relative
            && a.source == b.source
            && a.serialized == b.serialized
            && a.sliders.len() == b.sliders.len()
            && a.sliders.iter().zip(&b.sliders).all(|(x, y)| x.0 == y.0 && x.1.to_bits() == y.1.to_bits())
    }

    fn random_state(rng: &mut crate::test_support::Rng) -> SavedState {
        let alphabet = ['a', 'Z', '0', '/', '\\', 'é', ' ', '\n', '\0'];
        let mut relative = String::new();
        for _ in 0..rng.below(40) {
            relative.push(alphabet[rng.below(alphabet.len() as u32) as usize]);
        }
        SavedState {
            relative,
            source: rng.next_u64(),
            sliders: (0..rng.below(10)).map(|_| (rng.next_u64() as u32, f64::from_bits(rng.next_u64()))).collect(),
            serialized: (0..rng.below(30)).map(|_| rng.next_u64() as u8).collect(),
        }
    }

    #[test]
    fn saved_state_round_trips_and_rejects_every_short_read() {
        use crate::test_support::Rng;
        for seed in 0..64u64 {
            let mut rng = Rng::new(seed ^ 0x5a);
            let state = random_state(&mut rng);
            let bytes = encode_state(&state);
            assert_eq!(bytes, encode_state(&state), "seed {seed}: encoding is deterministic");
            let mut back = SavedState::default();
            assert!(decode_state(&bytes, &mut back), "seed {seed}");
            assert!(state_bits_equal(&state, &back), "seed {seed}");

            let keep = SavedState { relative: "keep".into(), source: 7, sliders: vec![(3, 9.0)], serialized: vec![1, 2] };
            for cut in 0..bytes.len() {
                let mut target = keep.clone();
                assert!(!decode_state(&bytes[..cut], &mut target), "seed {seed} cut {cut}");
                assert!(state_bits_equal(&target, &keep), "seed {seed} cut {cut}: target changed");
            }

            // Fields after the known ones are skipped: a newer writer can append data.
            let mut extended = bytes.clone();
            for _ in 0..rng.below(20) {
                extended.push(rng.next_u64() as u8);
            }
            let mut back = SavedState::default();
            assert!(decode_state(&extended, &mut back));
            assert!(state_bits_equal(&state, &back));

            let mut bad = bytes.clone();
            bad[0] = b'X';
            assert!(!decode_state(&bad, &mut SavedState::default()));
            let mut old = bytes.clone();
            old[4..8].copy_from_slice(&0u32.to_le_bytes());
            assert!(!decode_state(&old, &mut SavedState::default()));
        }
    }

    #[test]
    fn random_state_bytes_never_panic_and_accepted_ones_decode_again() {
        use crate::test_support::Rng;
        for seed in 0..128u64 {
            let mut rng = Rng::new(seed ^ 0x99);
            let data: Vec<u8> = (0..rng.below(200)).map(|_| rng.next_u64() as u8).collect();
            let mut state = SavedState::default();
            if decode_state(&data, &mut state) {
                let bytes = encode_state(&state);
                let mut again = SavedState::default();
                assert!(decode_state(&bytes, &mut again), "seed {seed}");
                assert!(state_bits_equal(&state, &again), "seed {seed}");
            }
        }
    }
}
