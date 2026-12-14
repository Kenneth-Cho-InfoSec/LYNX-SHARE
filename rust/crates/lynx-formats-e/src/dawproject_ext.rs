//! The deeper `DawProject` helpers of `src/core/DawProject.cpp` that `lynx-formats` does not carry:
//! the plug-in state formats (VST3 class ids, `.vstpreset`, FL's VST3 record), the unit conversions and
//! the loop-pass splitter. The project import and export themselves live in `lynx-formats::dawproject`.

use lynx_formats::als::{vst3_class_id, vst3_fields};

fn put32le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put64le(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn get32le(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

fn get64le(p: &[u8]) -> u64 {
    get32le(p) as u64 | ((get32le(&p[4..]) as u64) << 32)
}

/// Lower-case hex of a byte string.
pub fn hex_bytes(v: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(v.len() * 2);
    for &b in v {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

/// The inverse of [`hex_bytes`]; `None` for an odd length or a non-hex digit.
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let bytes = s.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        out.push(val(pair[0])? * 16 + val(pair[1])?);
    }
    Some(out)
}

/// A float as its exact bits, eight hex digits (the effect state text keeps every parameter exactly).
pub fn float_bits(f: f32) -> String {
    format!("{:08x}", f.to_bits())
}

/// The inverse of [`float_bits`]: exactly eight hex digits or `None`.
pub fn bits_float(s: &str) -> Option<f32> {
    if s.len() != 8 {
        return None;
    }
    u32::from_str_radix(s, 16).ok().map(f32::from_bits)
}

/// A line value: `\` and line breaks escaped.
pub fn line_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

/// The inverse of [`line_escape`].
pub fn line_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A VST3 class id as the 32 upper-case hex digits of its four fields (FL / DAWproject text).
pub fn vst3_class_id_text(class_id: [u8; 16]) -> String {
    let f = vst3_fields(class_id);
    format!("{:08X}{:08X}{:08X}{:08X}", f[0] as u32, f[1] as u32, f[2] as u32, f[3] as u32)
}

/// Reads a class id from any text holding 32 hex digits (`{12345678-9ABC-...}` included).
pub fn vst3_class_id_from_text(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        return None;
    }
    let mut fields = [0i32; 4];
    for (k, field) in fields.iter_mut().enumerate() {
        *field = u32::from_str_radix(&hex[k * 8..k * 8 + 8], 16).ok()? as i32;
    }
    Some(vst3_class_id(fields))
}

/// Writes a Steinberg `.vstpreset`: `'VST3'`, version 1, the class id text (32 bytes), the offset of the
/// chunk list, the component and controller chunks, then the list (`List`, count 2, `Comp` and `Cont`
/// records with offset and size).
pub fn write_vst_preset(class_id: [u8; 16], component: &[u8], controller: &[u8]) -> Vec<u8> {
    let mut out = b"VST3".to_vec();
    put32le(&mut out, 1);
    out.extend_from_slice(vst3_class_id_text(class_id).as_bytes());
    let list_at = (48 + component.len() + controller.len()) as u64;
    put64le(&mut out, list_at);
    out.extend_from_slice(component);
    out.extend_from_slice(controller);
    out.extend_from_slice(b"List");
    put32le(&mut out, 2);
    out.extend_from_slice(b"Comp");
    put64le(&mut out, 48);
    put64le(&mut out, component.len() as u64);
    out.extend_from_slice(b"Cont");
    put64le(&mut out, 48 + component.len() as u64);
    put64le(&mut out, controller.len() as u64);
    out
}

/// Reads a `.vstpreset` written by [`write_vst_preset`] (or another program). An unreadable class id
/// text leaves the id zeroed, as the C++ reader does, but does not fail the read.
pub fn read_vst_preset(f: &[u8]) -> Option<([u8; 16], Vec<u8>, Vec<u8>)> {
    let mut class_id = [0u8; 16];
    let mut component = Vec::new();
    let mut controller = Vec::new();
    if f.len() < 48 || &f[..4] != b"VST3" {
        return None;
    }
    if let Ok(text) = std::str::from_utf8(&f[8..40]) {
        if let Some(id) = vst3_class_id_from_text(text) {
            class_id = id;
        }
    }
    let list_at = get64le(&f[40..]) as usize;
    if list_at > f.len() || f.len() - list_at < 8 || &f[list_at..list_at + 4] != b"List" {
        return None;
    }
    let count = get32le(&f[list_at + 4..]);
    let mut at = list_at + 8;
    for _ in 0..count {
        if at + 20 > f.len() {
            break;
        }
        let offset = get64le(&f[at + 4..]) as usize;
        let size = get64le(&f[at + 12..]) as usize;
        if offset > f.len() || size > f.len() - offset {
            return None;
        }
        let chunk = &f[offset..offset + size];
        match &f[at..at + 4] {
            b"Comp" => component = chunk.to_vec(),
            b"Cont" => controller = chunk.to_vec(),
            _ => {}
        }
        at += 20;
    }
    Some((class_id, component, controller))
}

/// FL's VST3 record (the layout `splitFlVst3State` reads): u32 version 1, then `{u32 id, u64 size, data}`
/// records: 1 a 64-byte head (first byte 1), 3 the component state, 2 the controller's.
pub fn fl_vst3_state(component: &[u8], controller: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 12 + 64 + (12 + component.len()) + (12 + controller.len()));
    put32le(&mut out, 1);
    let mut record = |id: u32, bytes: &[u8]| {
        put32le(&mut out, id);
        put64le(&mut out, bytes.len() as u64);
        out.extend_from_slice(bytes);
    };
    let mut head = [0u8; 64];
    head[0] = 1;
    record(1, &head);
    record(3, component);
    record(2, controller);
    out
}

/// Splits FL's VST3 record into the component and controller states; `None` unless one is non-empty.
pub fn split_fl_vst3_state(state: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    if state.len() < 4 || get32le(state) > 1 {
        return None;
    }
    let mut component = Vec::new();
    let mut controller = Vec::new();
    let mut at = 4usize;
    while at + 12 <= state.len() {
        let id = get32le(&state[at..]);
        let size = get64le(&state[at + 4..]);
        let start = at + 12;
        let size = usize::try_from(size).ok()?;
        if size > state.len() - start {
            break;
        }
        match id {
            3 => component = state[start..start + size].to_vec(),
            2 => controller = state[start..start + size].to_vec(),
            _ => {}
        }
        at = start + size;
    }
    if component.is_empty() && controller.is_empty() {
        return None;
    }
    Some((component, controller))
}

/// A DAWproject volume value as a linear gain. `decibel` uses 10^(v/20) (silence at <= -200 dB);
/// `percent` is /100; linear/normalized is the value clamped to >= 0 (`max` is kept for signature
/// parity with C++ but not used, matching the source).
pub fn gain_of_volume(value: f64, unit: &str, _max: f64) -> f64 {
    match unit {
        "decibel" => {
            if value <= -200.0 {
                0.0
            } else {
                10.0_f64.powf(value / 20.0)
            }
        }
        "percent" => value / 100.0,
        _ => value.max(0.0), // linear (Bitwig: 0 … 2); normalized read as a linear gain [ASSUMED]
    }
}

/// A DAWproject pan value in −1 … 1: percent, normalized (0.5 = centre) or linear.
pub fn pan_of_value(value: f64, unit: &str, min: f64, max: f64) -> f64 {
    let p = if unit == "percent" {
        if min < 0.0 { value / 100.0 } else { value / 50.0 - 1.0 }
    } else if unit == "normalized" || (unit.is_empty() && min >= 0.0) {
        if max > min && !(min == 0.0 && max == 1.0) {
            2.0 * (value - min) / (max - min) - 1.0
        } else {
            value * 2.0 - 1.0
        }
    } else {
        value
    };
    p.clamp(-1.0, 1.0)
}

/// A colour as DAWproject text (`#rrggbb`, alpha dropped).
pub fn colour_text(argb: u32) -> String {
    format!("#{:06x}", argb & 0x00FF_FFFF)
}

/// FL's VST2 record as a VST2 `.fxp` / `.fxb`: a chunk FL applies as one program becomes `FPCh`, otherwise
/// the bank's chunk `FBCh`; parameter states become `FxCk` / `FxBk`. Empty when the state is not FL's.
pub fn fx_from_fl_vst2_state(state: &[u8], plugin_id: u32) -> Vec<u8> {
    use crate::plugin_presets::{FxFile, FxKind, FxProgram, write_fx};
    use lynx_core_d::flwrapper::{FlVst2State, parse_fl_vst2_state};
    let mut st = FlVst2State::default();
    if state.is_empty() || !parse_fl_vst2_state(state, &mut st) {
        return Vec::new();
    }
    let mut fx = FxFile { plugin_id: plugin_id as i32, current_program: st.current_program, ..Default::default() };
    if !st.chunk.is_empty() {
        fx.kind = if st.chunk_is_program() { FxKind::ChunkProgram } else { FxKind::ChunkBank };
        fx.chunk = st.chunk.clone();
        fx.bank_programs = (st.program_names.len() as i32).max(1);
        fx.program_name = st.program_names.first().cloned().unwrap_or_default();
    } else if !st.params.is_empty() {
        let programs = if st.all_programs() && !st.program_names.is_empty() && st.params.len() % st.program_names.len() == 0 {
            st.program_names.len()
        } else {
            1
        };
        let per = st.params.len() / programs;
        fx.kind = if programs > 1 { FxKind::ParamBank } else { FxKind::ParamProgram };
        for p in 0..programs {
            fx.programs.push(FxProgram {
                name: st.program_names.get(p).cloned().unwrap_or_default(),
                params: st.params[p * per..(p + 1) * per].to_vec(),
            });
        }
    } else {
        return Vec::new();
    }
    write_fx(&fx)
}

/// A VST2 `.fxp` / `.fxb` as FL's VST2 record, with the plug-in id it names. `None` for a file that is not one.
pub fn fl_vst2_state_from_fx(bytes: &[u8]) -> Option<(Vec<u8>, u32)> {
    use crate::plugin_presets::{FxKind, parse_fx};
    use lynx_core_d::flwrapper::{FlVst2State, write_fl_vst2_state};
    let fx = parse_fx(bytes)?;
    let mut st = FlVst2State::default();
    let plugin_id = fx.plugin_id as u32;
    st.current_program = fx.current_program;
    match fx.kind {
        FxKind::ChunkProgram => {
            st.version = -6; // FL applies a −6 chunk without "all programs" as one program
            st.flags = 8;
            st.chunk = fx.chunk.clone();
            if !fx.program_name.is_empty() {
                st.program_names.push(fx.program_name.clone());
            }
        }
        FxKind::ChunkBank => {
            st.flags = 8;
            st.chunk = fx.chunk.clone();
        }
        FxKind::ParamProgram | FxKind::ParamBank => {
            if fx.kind == FxKind::ParamBank {
                st.flags = 1;
            }
            for p in &fx.programs {
                st.params.extend_from_slice(&p.params);
                st.program_names.push(p.name.clone());
            }
        }
    }
    Some((write_fl_vst2_state(&st), plugin_id))
}

/// The fields of a LYNX effect slot that its state text keeps. The engine's `EffectSlot` type lives in
/// another crate, so this is the boundary the text codec works on.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectState {
    pub kind: i32,
    /// Informative only (written as `name=`, ignored when reading).
    pub name: String,
    pub enabled: bool,
    pub mix: f32,
    pub smart_disable: bool,
    pub params: Vec<f32>,
    pub state: Vec<u8>,
    pub sample_path: String,
    pub preset_name: String,
}

/// LYNX's own effect state text: every parameter's exact bits, the raw state, the names.
pub fn effect_state_text(s: &EffectState) -> String {
    use std::fmt::Write;
    let mut out = String::from("LYNX effect state 1\n");
    let _ = writeln!(out, "kind={}", s.kind);
    let _ = writeln!(out, "name={}", line_escape(&s.name));
    let _ = writeln!(out, "enabled={}", if s.enabled { 1 } else { 0 });
    let _ = writeln!(out, "mix={}", float_bits(s.mix));
    let _ = writeln!(out, "smartDisable={}", if s.smart_disable { 1 } else { 0 });
    // trailing +0.0 parameters are left out (a -0.0 is kept: its bit matters)
    let mut n = s.params.len();
    while n > 0 && s.params[n - 1] == 0.0 && !s.params[n - 1].is_sign_negative() {
        n -= 1;
    }
    out.push_str("params=");
    for (k, p) in s.params[..n].iter().enumerate() {
        if k > 0 {
            out.push(' ');
        }
        out.push_str(&float_bits(*p));
    }
    out.push('\n');
    if !s.state.is_empty() {
        let _ = writeln!(out, "state={}", hex_bytes(&s.state));
    }
    if !s.sample_path.is_empty() {
        let _ = writeln!(out, "sample={}", line_escape(&s.sample_path));
    }
    if !s.preset_name.is_empty() {
        let _ = writeln!(out, "preset={}", line_escape(&s.preset_name));
    }
    out
}

/// Reads [`effect_state_text`]'s text. `param_count` is the slot's parameter count (the engine knows it),
/// `valid_kind` rejects the kinds this build does not have (a hosted plug-in is never a LYNX device).
/// The `name` is kept as written; the caller decides whether it matches the kind.
pub fn effect_from_state_text(
    text: &str,
    param_count: usize,
    valid_kind: impl Fn(i32) -> bool,
) -> Option<EffectState> {
    if !text.starts_with("LYNX effect state 1\n") {
        return None;
    }
    let mut values = std::collections::BTreeMap::new();
    for line in text.split('\n').skip(1) {
        if let Some((key, value)) = line.split_once('=') {
            values.insert(key.to_string(), value.to_string());
        }
    }
    let kind: i32 = values.get("kind")?.parse().ok()?;
    if kind < 0 || !valid_kind(kind) {
        return None;
    }
    let mut params = vec![0.0f32; param_count];
    let param_text = values.get("params").map(String::as_str).unwrap_or("");
    for (k, token) in param_text.split(' ').filter(|t| !t.is_empty()).enumerate() {
        if k >= params.len() {
            break; // (the C++ reader ignores tokens past the array)
        }
        params[k] = bits_float(token)?;
    }
    Some(EffectState {
        kind,
        name: line_unescape(values.get("name").map(String::as_str).unwrap_or("")),
        enabled: values.get("enabled").map(String::as_str) != Some("0"),
        mix: values.get("mix").and_then(|v| bits_float(v)).unwrap_or(0.0),
        smart_disable: values.get("smartDisable").map(String::as_str) != Some("0"),
        params,
        state: match values.get("state") {
            Some(v) => unhex(v)?,
            None => Vec::new(),
        },
        sample_path: line_unescape(values.get("sample").map(String::as_str).unwrap_or("")),
        preset_name: line_unescape(values.get("preset").map(String::as_str).unwrap_or("")),
    })
}

/// A foreign plug-in's format, as the DAWproject XML names its element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForeignFormat {
    Vst2,
    Vst3,
    Clap,
}

/// A foreign plug-in found in a DAWproject, at the boundary (the engine's `ForeignPlugin` lives elsewhere).
#[derive(Clone, Debug, PartialEq)]
pub struct ForeignPlugin {
    pub name: String,
    pub format: ForeignFormat,
    pub vst2_id: u32,
    pub clap_id: String,
    pub class_id: Option<[u8; 16]>,
}

/// A plug-in and whether the project uses it as an instrument (its `deviceRole`).
#[derive(Clone, Debug, PartialEq)]
pub struct PluginUse {
    pub plugin: ForeignPlugin,
    pub instrument: bool,
}

/// A VST2 `deviceID` as the plug-in's unique id (`Imp::pluginOf`, C++ lines 846-854): a whole
/// `strtoll` number (decimal, or hex when the text starts exactly `0x`), else a 4-character code
/// as its four-CC, else 0. `strtoll` skips leading whitespace and a sign, and saturates on overflow.
pub fn vst2_id_of(text: &str) -> u32 {
    if !text.is_empty() {
        let b = text.as_bytes();
        let radix: u32 = if text.starts_with("0x") { 16 } else { 10 };
        let mut i = 0;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let neg = i < b.len() && b[i] == b'-';
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        if radix == 16 && i + 1 < b.len() && b[i] == b'0' && b[i + 1] == b'x' {
            i += 2;
        }
        let start = i;
        let mut magnitude: u128 = 0;
        while i < b.len() {
            match (b[i] as char).to_digit(radix) {
                Some(d) => {
                    magnitude = magnitude.saturating_mul(radix as u128).saturating_add(d as u128);
                    i += 1;
                }
                None => break,
            }
        }
        if i > start && i == b.len() {
            let limit: u128 = if neg { (i64::MAX as u128) + 1 } else { i64::MAX as u128 };
            let mag = magnitude.min(limit);
            let v: i64 = if neg {
                if mag == (i64::MAX as u128) + 1 { i64::MIN } else { -(mag as i64) }
            } else {
                mag as i64
            };
            return v as u32;
        }
    }
    if text.len() == 4 {
        crate::plugin_presets::four_cc(text) as u32
    } else {
        0
    }
}

fn collect_plugins(e: &lynx_formats::xml::Element<'_>, out: &mut Vec<PluginUse>) {
    for c in e.children("") {
        let name = c.name();
        if matches!(name, "Vst2Plugin" | "Vst3Plugin" | "ClapPlugin") {
            let id = c.attr("deviceID");
            let mut plugin = ForeignPlugin {
                name: c.attr("deviceName"),
                format: ForeignFormat::Vst2,
                vst2_id: 0,
                clap_id: String::new(),
                class_id: None,
            };
            match name {
                "Vst3Plugin" => {
                    plugin.format = ForeignFormat::Vst3;
                    plugin.class_id = vst3_class_id_from_text(&id);
                }
                "Vst2Plugin" => {
                    plugin.vst2_id = vst2_id_of(&id);
                }
                _ => {
                    plugin.format = ForeignFormat::Clap;
                    plugin.clap_id = id;
                }
            }
            out.push(PluginUse { plugin, instrument: c.attr("deviceRole") == "instrument" });
            continue;
        }
        collect_plugins(&c, out);
    }
}

/// Every VST2 / VST3 / CLAP plug-in a DAWproject's `project.xml` uses, in document order.
pub fn daw_project_foreign_plugins(bytes: &[u8]) -> Vec<PluginUse> {
    let mut out = Vec::new();
    let Ok(reader) = lynx_formats::zip::Reader::open(bytes) else { return out };
    let Ok(project) = reader.extract_name("project.xml", 512 << 20) else { return out };
    let Ok(text) = String::from_utf8(project) else { return out };
    let mut doc = lynx_formats::xml::Document::default();
    if doc.parse(text).is_err() {
        return out;
    }
    if let Some(root) = doc.root() {
        collect_plugins(&root, &mut out);
    }
    out
}

/// A clip's pass over its content (clip-relative start `at`, content `[from, to)`), loops unrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub at: f64,
    pub from: f64,
    pub to: f64,
}

/// The passes a clip of `duration` beats makes over its content, looping between `loop_start` and
/// `loop_end` (at most 4096 passes, as the C++).
pub fn passes_of(duration: f64, play_start: f64, looping: bool, loop_start: f64, loop_end: f64) -> Vec<Pass> {
    let mut out = Vec::new();
    if !(duration > 1e-12) {
        return out;
    }
    if !looping || loop_end <= loop_start + 1e-9 || play_start >= loop_end - 1e-12 {
        out.push(Pass { at: 0.0, from: play_start, to: play_start + duration });
        return out;
    }
    let mut at = 0.0;
    let mut from = play_start;
    while at < duration - 1e-9 && out.len() < 4096 {
        let to = loop_end.min(from + (duration - at));
        out.push(Pass { at, from, to });
        at += to - from;
        from = loop_start;
    }
    out
}

/// A point in a DAWproject `TempoMap` (beat position, BPM, and whether the segment starting here
/// ramps linearly to the next point).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoMapPoint {
    pub beat: f64,
    pub bpm: f64,
    pub linear: bool,
}

/// Song seconds <-> beats under DAWproject tempo automation (hold or linear segments).
/// Matches `TempoMap` in `src/core/DawProject.cpp`.
#[derive(Debug, Clone, PartialEq)]
pub struct TempoMap {
    pub pts: Vec<TempoMapPoint>,
    pub base: f64,
}

impl Default for TempoMap {
    fn default() -> Self {
        Self { pts: Vec::new(), base: 120.0 }
    }
}

impl TempoMap {
    pub fn new(base: f64, pts: Vec<TempoMapPoint>) -> Self {
        Self { pts, base }
    }

    /// Build a `TempoMap` from raw `(time, bpm, linear)` points, where `time` is in seconds if
    /// `time_unit_seconds` is true, or beats otherwise. Matches `DawProject.cpp` `TempoAutomation` import.
    pub fn from_points(base_bpm: f64, points: &[(f64, f64, bool)], time_unit_seconds: bool) -> Self {
        let mut raw = points.to_vec();
        raw.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut map = Self { pts: Vec::with_capacity(raw.len()), base: base_bpm };
        for (t, bpm, linear) in raw {
            let clamped_bpm = bpm.max(1.0);
            let mut beat = t;
            if time_unit_seconds {
                beat = map.beat_at(t);
                if let Some(a) = map.pts.last() {
                    if a.linear {
                        let s0 = map.seconds_at(a.beat);
                        beat = if (bpm - a.bpm).abs() < 1e-9 {
                            a.beat + (t - s0) * a.bpm / 60.0
                        } else {
                            a.beat + (t - s0) * (bpm - a.bpm) / (60.0 * (bpm / a.bpm).ln())
                        };
                    }
                }
            }
            map.pts.push(TempoMapPoint { beat, bpm: clamped_bpm, linear });
        }
        map
    }

    pub fn seconds_of_segment(a: &TempoMapPoint, bpm_end: f64, beats: f64) -> f64 {
        if beats <= 0.0 {
            return 0.0;
        }
        if !a.linear || (bpm_end - a.bpm).abs() < 1e-9 {
            return beats * 60.0 / a.bpm;
        }
        60.0 * beats / (bpm_end - a.bpm) * (bpm_end / a.bpm).ln()
    }

    fn seconds_before(&self) -> f64 {
        self.pts.first().map_or(0.0, |p| p.beat * 60.0 / p.bpm)
    }

    /// Convert a beat position to song seconds.
    pub fn seconds_at(&self, beat: f64) -> f64 {
        let Some(first) = self.pts.first() else {
            return beat * 60.0 / self.base;
        };
        let mut s = self.seconds_before();
        if beat <= first.beat {
            return (beat - first.beat) * 60.0 / first.bpm + s;
        }
        for (i, a) in self.pts.iter().enumerate() {
            let next = self.pts.get(i + 1);
            let end = next.map_or(1.0e18, |n| n.beat);
            let bpm_end = next.map_or(a.bpm, |n| n.bpm);
            if beat <= end {
                let x = beat - a.beat;
                let t = if a.linear && next.is_some() {
                    a.bpm + (bpm_end - a.bpm) * x / (end - a.beat)
                } else {
                    a.bpm
                };
                return s + Self::seconds_of_segment(a, t, x);
            }
            s += Self::seconds_of_segment(a, bpm_end, end - a.beat);
        }
        s
    }

    /// Convert song seconds to a beat position.
    pub fn beat_at(&self, seconds: f64) -> f64 {
        let Some(first) = self.pts.first() else {
            return seconds * self.base / 60.0;
        };
        let mut s = self.seconds_before();
        if seconds <= s {
            return seconds * first.bpm / 60.0;
        }
        for (i, a) in self.pts.iter().enumerate() {
            let next = self.pts.get(i + 1);
            let end = next.map_or(1.0e18, |n| n.beat);
            let bpm_end = next.map_or(a.bpm, |n| n.bpm);
            let segment = if next.is_none() {
                1.0e300
            } else {
                Self::seconds_of_segment(a, bpm_end, end - a.beat)
            };
            if seconds <= s + segment {
                let ds = seconds - s;
                if !a.linear || next.is_none() || (bpm_end - a.bpm).abs() < 1e-9 {
                    return a.beat + ds * a.bpm / 60.0;
                }
                let k = (bpm_end - a.bpm) / (end - a.beat);
                let t = a.bpm * (ds * k / 60.0).exp();
                return a.beat + (t - a.bpm) / k;
            }
            s += segment;
        }
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    // Ported from DawProject190jfTests.inc (plugin_state_files, units).
    #[test]
    fn vst3_class_id_text_round_trip() {
        let cls = vst3_class_id([0x12345678, 0x9ABCDEF0u32 as i32, 0x0F1E2D3C, 0x4B5A6978]);
        assert_eq!(vst3_class_id_text(cls), "123456789ABCDEF00F1E2D3C4B5A6978");
        assert_eq!(vst3_class_id_from_text("{12345678-9ABC-DEF0-0F1E-2D3C4B5A6978}"), Some(cls));
        assert_eq!(vst3_class_id_from_text("1234"), None);
    }

    #[test]
    fn vst_preset_round_trip() {
        let cls = vst3_class_id([0x12345678, 0x9ABCDEF0u32 as i32, 0x0F1E2D3C, 0x4B5A6978]);
        let component = [1u8, 2, 3, 4, 5];
        let controller = [6u8, 7];
        let preset = write_vst_preset(cls, &component, &controller);
        assert_eq!(preset.len(), 48 + 5 + 2 + 8 + 2 * 20);
        assert_eq!(&preset[..4], b"VST3");
        let (read_cls, c2, k2) = read_vst_preset(&preset).unwrap();
        assert_eq!(read_cls, cls);
        assert_eq!(c2, component);
        assert_eq!(k2, controller);
        assert_eq!(read_vst_preset(b"VST"), None);
    }

    #[test]
    fn fl_vst3_state_round_trip() {
        let component = [1u8, 2, 3, 4, 5];
        let controller = [6u8, 7];
        let (c, k) = split_fl_vst3_state(&fl_vst3_state(&component, &controller)).unwrap();
        assert_eq!(c, component);
        assert_eq!(k, controller);
        assert_eq!(split_fl_vst3_state(&[1, 0, 0, 0]), None); // no records
        assert_eq!(split_fl_vst3_state(&[2, 0, 0, 0]), None); // a version the reader does not know
    }

    #[test]
    fn units() {
        assert!(near(pan_of_value(0.5, "normalized", 0.0, 1.0), 0.0));
        assert!(near(pan_of_value(0.0, "normalized", 0.0, 1.0), -1.0));
        assert!(near(pan_of_value(-0.5, "linear", -1.0, 1.0), -0.5));
        assert!(near(pan_of_value(50.0, "percent", -100.0, 100.0), 0.5));
        assert_eq!(colour_text(0xFFA2EABF), "#a2eabf");
        assert!(near(pan_of_value(25.0, "percent", 0.0, 100.0), -0.5));
        assert!(near(pan_of_value(0.75, "", 0.0, 1.0), 0.5));
        assert_eq!(pan_of_value(5.0, "linear", -1.0, 1.0), 1.0);
        assert_eq!(pan_of_value(-5.0, "linear", -1.0, 1.0), -1.0);
    }

    #[test]
    fn value_codecs_round_trip() {
        assert_eq!(hex_bytes(&[0, 15, 255]), "000fff");
        assert_eq!(unhex("000fFf"), Some(vec![0, 15, 255]));
        assert_eq!(unhex("0"), None);
        assert_eq!(unhex("zz"), None);
        for f in [0.0f32, -0.0, 0.123456789, f32::MIN, f32::MAX] {
            let back = bits_float(&float_bits(f)).unwrap();
            assert_eq!(back.to_bits(), f.to_bits());
        }
        assert_eq!(bits_float("123"), None);
        assert_eq!(line_unescape(&line_escape("C:\\x\\a\nb\r")), "C:\\x\\a\nb\r");
        assert_eq!(line_unescape("abc\\"), "abc\\");
    }

    // Ported from DawProject190jfTests.inc (plugin_state_files): every parameter's exact bits come back,
    // -0.0 keeps its sign, and a hosted plug-in's kind is rejected.
    #[test]
    fn effect_state_text_round_trip() {
        let mut params = vec![0.0f32; 512];
        params[5] = 0.123456789;
        params[100] = -0.0;
        let fx = EffectState {
            kind: 4,
            name: "Reverb".into(),
            enabled: false,
            mix: 0.3,
            smart_disable: false,
            params,
            state: vec![0, 255, 16],
            sample_path: "C:\\x\\a\nb.wav".into(),
            preset_name: "P=1".into(),
        };
        let text = effect_state_text(&fx);
        let back = effect_from_state_text(&text, 512, |kind| kind != 7).unwrap();
        assert_eq!(back.params, fx.params);
        assert_eq!(back.mix, 0.3);
        assert!(!back.enabled && !back.smart_disable);
        assert_eq!(back.state, fx.state);
        assert_eq!(back.sample_path, fx.sample_path);
        assert_eq!(back.preset_name, "P=1");
        assert!(back.params[100].is_sign_negative());
        // kind 7 is a hosted plug-in: never a LYNX device
        assert_eq!(effect_from_state_text("LYNX effect state 1\nkind=7\n", 512, |k| k != 7), None);
        assert_eq!(effect_from_state_text("garbage", 512, |_| true), None);
    }

    #[test]
    fn foreign_plugins_from_a_project() {
        use lynx_formats::zip::{self, NewEntry};
        let cls = vst3_class_id([0x12345678, 0x9ABCDEF0u32 as i32, 0x0F1E2D3C, 0x4B5A6978]);
        let xml = format!(
            r#"<Project version="1.0"><Structure><Track id="a" name="T"><Channel id="c" role="regular">
              <Devices>
                <Vst2Plugin deviceID="1415534897" deviceName="FakeVerb" deviceRole="audioFX"/>
                <Vst3Plugin deviceID="{}" deviceName="Serum" deviceRole="instrument"/>
                <ClapPlugin deviceID="org.surge-synth-team.surge-xt" deviceName="Surge XT" deviceRole="instrument"/>
              </Devices></Channel></Track></Structure></Project>"#,
            vst3_class_id_text(cls)
        );
        let file = zip::write(&[NewEntry { name: "project.xml".into(), data: xml.into_bytes() }]).unwrap();
        let uses = daw_project_foreign_plugins(&file);
        assert_eq!(uses.len(), 3);
        assert_eq!(uses[0].plugin.format, ForeignFormat::Vst2);
        assert_eq!(uses[0].plugin.vst2_id, 1415534897);
        assert!(!uses[0].instrument);
        assert_eq!(uses[1].plugin.format, ForeignFormat::Vst3);
        assert_eq!(uses[1].plugin.class_id, Some(cls));
        assert!(uses[1].instrument);
        assert_eq!(uses[2].plugin.format, ForeignFormat::Clap);
        assert_eq!(uses[2].plugin.clap_id, "org.surge-synth-team.surge-xt");
        assert!(daw_project_foreign_plugins(b"not a zip").is_empty());
    }

    // Ported from DawProject190jfTests.inc (plugin_state_files): FL's VST2 record <-> .fxp/.fxb.
    #[test]
    fn vst2_fx_round_trip() {
        use crate::plugin_presets::{FxFile, FxKind, write_fx};
        use lynx_core_d::flwrapper::{FlVst2State, parse_fl_vst2_state, write_fl_vst2_state};

        // a bank chunk keeps FL's record byte for byte
        let bank = FlVst2State { flags: 8, current_program: 3, chunk: vec![9, 9, 8], ..Default::default() };
        let bank_state = write_fl_vst2_state(&bank);
        let fxb = fx_from_fl_vst2_state(&bank_state, 0x41424344);
        assert!(fxb.len() > 12);
        assert_eq!(&fxb[..4], b"CcnK");
        assert_eq!(&fxb[8..12], b"FBCh");
        let (state, id) = fl_vst2_state_from_fx(&fxb).unwrap();
        assert_eq!(id, 0x41424344);
        assert_eq!(state, bank_state);

        // a program chunk is carried as the plug-in's chunk
        let program = FxFile { kind: FxKind::ChunkProgram, plugin_id: 7, program_name: "Init".into(), chunk: vec![1, 2], ..Default::default() };
        let fxp = write_fx(&program);
        assert_eq!(&fxp[8..12], b"FPCh");
        let (state, id) = fl_vst2_state_from_fx(&fxp).unwrap();
        assert_eq!(id, 7);
        let mut parsed = FlVst2State::default();
        assert!(parse_fl_vst2_state(&state, &mut parsed));
        assert_eq!(parsed.chunk, program.chunk);

        // parameter programs come back as parameters
        let params = FlVst2State { params: vec![0.25, 0.5, 1.0], ..Default::default() };
        let fxck = fx_from_fl_vst2_state(&write_fl_vst2_state(&params), 7);
        assert_eq!(&fxck[8..12], b"FxCk");
        let (state, id) = fl_vst2_state_from_fx(&fxck).unwrap();
        assert_eq!(id, 7);
        assert!(parse_fl_vst2_state(&state, &mut parsed));
        assert_eq!(parsed.params, params.params);
        assert!(parsed.chunk.is_empty());

        assert!(fx_from_fl_vst2_state(&[], 1).is_empty());
        assert_eq!(fl_vst2_state_from_fx(&[1, 2, 3]), None);
    }

    // Ported from DawProject190jfTests.inc (plugin_state_files): volume unit conversion.
    #[test]
    fn gain_of_volume_units() {
        let near = |a: f64, b: f64| (a - b).abs() < 1.0e-4;
        assert!(near(gain_of_volume(-6.0, "decibel", 0.0), 0.501187));
        assert!(near(gain_of_volume(0.66, "linear", 2.0), 0.66));
        assert!(near(gain_of_volume(150.0, "percent", 0.0), 1.5));
        assert_eq!(gain_of_volume(-201.0, "decibel", 0.0), 0.0); // silence floor
        assert_eq!(gain_of_volume(-1.0, "linear", 0.0), 0.0); // clamped
        // normalized is read as a linear gain (max unused), matching C++
        assert!(near(gain_of_volume(0.5, "normalized", 2.0), 0.5));
    }

    // Ported from the looped notes clip of DawProject190jfTests.inc (handmade_features): a 10-beat clip
    // playing from beat 1 over a [0, 2) loop: the tail first, then full loops.
    #[test]
    fn loop_passes() {
        let p = passes_of(10.0, 1.0, true, 0.0, 2.0);
        assert_eq!(p[0], Pass { at: 0.0, from: 1.0, to: 2.0 });
        assert_eq!(p[1], Pass { at: 1.0, from: 0.0, to: 2.0 });
        assert_eq!(p.last().unwrap().at + (p.last().unwrap().to - p.last().unwrap().from), 10.0);
        // no loop (or a loop that cannot run): one pass over the whole content
        assert_eq!(passes_of(4.0, 1.0, false, 0.0, 2.0), vec![Pass { at: 0.0, from: 1.0, to: 5.0 }]);
        assert!(passes_of(0.0, 0.0, true, 0.0, 2.0).is_empty());
        assert_eq!(passes_of(10000.0, 0.0, true, 0.0, 1.0).len(), 4096);
    }

    // Ported from Imp::pluginOf's VST2 deviceID read (DawProject.cpp lines 846-854).
    #[test]
    fn vst2_id_parsing_matches_strtoll() {
        assert_eq!(vst2_id_of("1415534897"), 1415534897); // the handmade test's decimal id
        assert_eq!(vst2_id_of("0x41424344"), 0x41424344);
        assert_eq!(vst2_id_of("ABCD"), 0x41424344); // a 4-character code as its four-CC
        assert_eq!(vst2_id_of(" 42"), 42); // strtoll skips leading whitespace
        assert_eq!(vst2_id_of("-1"), u32::MAX);
        assert_eq!(vst2_id_of("99999999999999999999"), u32::MAX); // saturates at i64::MAX, truncated
        assert_eq!(vst2_id_of("-99999999999999999999"), 0); // i64::MIN truncates to 0
        assert_eq!(vst2_id_of("1234x"), 0); // not wholly consumed, not 4 characters
        assert_eq!(vst2_id_of("0x"), 0);
        assert_eq!(vst2_id_of(""), 0);
        assert_eq!(vst2_id_of("-0x1"), crate::plugin_presets::four_cc("-0x1") as u32); // not "0x" first: four-CC

        // and through the project scan: hex and four-CC ids, not just decimal
        use lynx_formats::zip::{self, NewEntry};
        let xml = r#"<Project version="1.0"><Structure><Track id="a" name="T"><Channel id="c" role="regular"><Devices>
          <Vst2Plugin deviceID="0x41424344" deviceName="Hex" deviceRole="audioFX"/>
          <Vst2Plugin deviceID="ABCD" deviceName="Code" deviceRole="instrument"/>
          <Vst2Plugin deviceID="junk!" deviceName="Junk" deviceRole="audioFX"/>
        </Devices></Channel></Track></Structure></Project>"#;
        let file = zip::write(&[NewEntry { name: "project.xml".into(), data: xml.as_bytes().to_vec() }]).unwrap();
        let uses = daw_project_foreign_plugins(&file);
        assert_eq!(uses.iter().map(|u| u.plugin.vst2_id).collect::<Vec<_>>(), vec![0x41424344, 0x41424344, 0]);
    }

    #[test]
    fn tempo_map_round_trip_and_ramps() {
        let empty = TempoMap::new(150.0, Vec::new());
        assert!(near(empty.seconds_at(10.0), 4.0));
        assert!(near(empty.beat_at(4.0), 10.0));

        // Hold + linear ramp up + hold after: round-trip seconds_at <-> beat_at across every region.
        let map = TempoMap::new(
            120.0,
            vec![
                TempoMapPoint { beat: 4.0, bpm: 120.0, linear: true },
                TempoMapPoint { beat: 8.0, bpm: 240.0, linear: false },
                TempoMapPoint { beat: 12.0, bpm: 60.0, linear: false },
            ],
        );
        // Segment [4, 8] linear 120 -> 240: duration = 60 * 4 / 120 * ln(2) = 2 * ln(2)
        let ramp_secs = 2.0 * 2.0_f64.ln();
        assert!(near(map.seconds_at(2.0), 1.0));
        assert!(near(map.seconds_at(4.0), 2.0));
        assert!(near(map.seconds_at(8.0), 2.0 + ramp_secs));
        assert!(near(map.seconds_at(12.0), 2.0 + ramp_secs + 1.0));
        assert!(near(map.seconds_at(14.0), 2.0 + ramp_secs + 1.0 + 2.0));

        for &b in &[0.0, 2.0, 4.0, 5.5, 8.0, 10.0, 12.0, 14.0] {
            let s = map.seconds_at(b);
            assert!(near(map.beat_at(s), b), "beat {b} -> {s} -> {}", map.beat_at(s));
        }

        // Building from timeUnit="seconds" with a linear ramp recovers the exact beat positions.
        let pts_in_seconds = [
            (2.0, 120.0, true),
            (2.0 + ramp_secs, 240.0, false),
            (2.0 + ramp_secs + 1.0, 60.0, false),
        ];
        let rebuilt = TempoMap::from_points(120.0, &pts_in_seconds, true);
        assert!(near(rebuilt.pts[0].beat, 4.0));
        assert!(near(rebuilt.pts[1].beat, 8.0));
        assert!(near(rebuilt.pts[2].beat, 12.0));
    }
}
