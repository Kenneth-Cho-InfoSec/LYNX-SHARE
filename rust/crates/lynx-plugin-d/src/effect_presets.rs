//! The pure part of LYNX's effect preset table. Port of `src/core/EffectPresets.cpp`:
//! the text table parser, the editor text → normalised value matching, and applying a
//! preset to a caller-provided parameter block.
//!
//! The table's data and the engines' state application stay outside: a caller supplies
//! the table text, the current parameters and the kept parameters.

use lynx_core::song::mixer::{EffectKind, MAX_EFFECT_PARAMS};
use lynx_effect_registry as fx;

fn trim(text: &str) -> &str {
    text.trim()
}

/// Lower case without spaces: "Concert  Hall" == "concerthall".
pub fn folded(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// The number a value text shows ("−12.0 dB" → −12, "6.00 kHz" → 6000, "1/4" → none).
pub fn number_in(text: &str) -> Option<f64> {
    let text: String = text.chars().map(|c| if c == '\u{2212}' { '-' } else { c }).collect();
    let start = text.find(['+', '-', '.', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9'])?;
    let bytes = text.as_bytes();
    let mut i = start;
    if matches!(bytes.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let mut digits = 0;
    while matches!(bytes.get(i), Some(c) if c.is_ascii_digit()) {
        i += 1;
        digits += 1;
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while matches!(bytes.get(i), Some(c) if c.is_ascii_digit()) {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let mut exponent = 0;
        while matches!(bytes.get(j), Some(c) if c.is_ascii_digit()) {
            j += 1;
            exponent += 1;
        }
        if exponent > 0 {
            i = j;
        }
    }
    let value: f64 = text[start..i].parse().ok()?;
    if text[i..].starts_with('/') {
        return None; // a note value ("1/4"): compared as text
    }
    let rest = folded(&text[i..]);
    if rest.starts_with('k') {
        return Some(value * 1000.0); // kHz
    }
    if rest.starts_with('s') && !rest.starts_with("st") {
        return Some(value * 1000.0); // seconds ("ms" stays ms)
    }
    Some(value)
}

/// The engine named by a table section: the exact name first, then ignoring case and spaces.
pub fn kind_named(name: &str) -> EffectKind {
    let name = trim(name);
    for kind in fx::all_kinds() {
        if fx::effect_name(kind) == name {
            return kind;
        }
    }
    let wanted = folded(name);
    for kind in fx::all_kinds() {
        if folded(fx::effect_name(kind)) == wanted {
            return kind;
        }
    }
    EffectKind::Plugin
}

/// A parameter of a built-in effect by name (case and spaces ignored), or -1.
pub fn param_index_of(kind: EffectKind, name: &str) -> i32 {
    if kind == EffectKind::Plugin {
        return -1;
    }
    let wanted = folded(name);
    for i in 0..fx::param_count(kind) {
        if fx::param_name(kind, i).is_some_and(|n| folded(n) == wanted) {
            return i as i32;
        }
    }
    -1
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preset {
    pub name: String,
    pub folder: String,
    pub values: Vec<(String, String)>,
    pub state_edits: Vec<(String, i32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    pub presets: Vec<(EffectKind, Vec<Preset>)>,
    pub keep: Vec<(EffectKind, Vec<i32>)>,
}

impl Table {
    pub fn factory(&self, kind: EffectKind) -> &[Preset] {
        self.presets.iter().find(|(k, _)| *k == kind).map(|(_, list)| list.as_slice()).unwrap_or(&[])
    }

    pub fn kept_params(&self, kind: EffectKind) -> &[i32] {
        self.keep.iter().find(|(k, _)| *k == kind).map(|(_, list)| list.as_slice()).unwrap_or(&[])
    }
}

/// Parses a preset table: `[engine]`, `folder <name>`, `keep = a; b`, comments after a
/// space or at the line start, `<preset> | <param> = <value>; …` and `{control} = raw`.
pub fn parse_table(text: &str) -> Table {
    let mut table = Table::default();
    let mut kind = EffectKind::Plugin;
    let mut folder = String::new();
    for raw in text.lines() {
        let mut line = raw;
        if let Some(hash) = line.find('#') {
            if hash == 0 || line.as_bytes().get(hash - 1) == Some(&b' ') {
                line = &line[..hash];
            }
        }
        let line = trim(line);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            kind = kind_named(&line[1..line.len() - 1]);
            folder.clear();
            continue;
        }
        if line.starts_with("keep") && line.contains('=') && !line.contains('|') {
            let names = line.split_once('=').map(|(_, right)| right).unwrap_or("");
            let list = table.keep.iter_mut().find(|(k, _)| *k == kind).map(|(_, list)| list);
            let list = match list {
                Some(list) => list,
                None => {
                    table.keep.push((kind, Vec::new()));
                    &mut table.keep.last_mut().unwrap().1
                }
            };
            for name in names.split(';') {
                let p = param_index_of(kind, trim(name));
                if p >= 0 {
                    list.push(p);
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("folder ") {
            folder = trim(rest).to_owned();
            continue;
        }
        let Some((name, values)) = line.split_once('|') else { continue };
        if kind == EffectKind::Plugin {
            continue;
        }
        let mut preset = Preset { name: trim(name).to_owned(), folder: folder.clone(), ..Default::default() };
        for entry in values.split(';') {
            let Some((key, value)) = entry.split_once('=') else { continue };
            let key = trim(key);
            let value = trim(value);
            if key.len() > 2 && key.starts_with('{') && key.ends_with('}') {
                preset.state_edits.push((key[1..key.len() - 1].to_owned(), value.parse().unwrap_or(0)));
            } else {
                preset.values.push((key.to_owned(), value.to_owned()));
            }
        }
        match table.presets.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, list)) => list.push(preset),
            None => table.presets.push((kind, vec![preset])),
        }
    }
    table
}

/// The normalised value whose displayed text is `text`: an option's exact text (case and
/// spaces ignored), else the value whose displayed number is nearest. `#0.25` is a
/// normalised value as is.
pub fn value_from_text(kind: EffectKind, param: i32, text: &str, bpm: f64) -> Option<f32> {
    const GRID: i32 = 2000;
    let text = trim(text);
    if text.is_empty() || param < 0 || param as usize >= fx::param_count(kind) {
        return None;
    }
    if let Some(number) = text.strip_prefix('#') {
        let value: f64 = number.trim().parse().ok()?;
        return Some(value.clamp(0.0, 1.0) as f32);
    }
    let want = folded(text);
    let texts: Vec<String> = (0..=GRID)
        .map(|i| fx::format_effect_param(kind, param as usize, i as f32 / GRID as f32, bpm))
        .collect();
    let mut first = -1;
    let mut last = -1;
    for (i, shown) in texts.iter().enumerate() {
        if folded(shown) == want {
            if first < 0 {
                first = i as i32;
            }
            last = i as i32;
        } else if first >= 0 {
            break;
        }
    }
    if first >= 0 {
        return Some((first + last) as f32 * 0.5 / GRID as f32);
    }
    let target = number_in(text)?;
    let mut best = -1;
    let mut best_error = 0.0;
    for (i, shown) in texts.iter().enumerate() {
        if let Some(number) = number_in(shown) {
            let error = (number - target).abs();
            if best < 0 || error < best_error {
                best = i as i32;
                best_error = error;
            }
        }
    }
    if best < 0 || best_error > 0.05f64.max(0.03 * target.abs()) {
        return None;
    }
    let shown = &texts[best as usize];
    let mut lo = best;
    let mut hi = best;
    while lo > 0 && &texts[(lo - 1) as usize] == shown {
        lo -= 1;
    }
    while hi < GRID && &texts[(hi + 1) as usize] == shown {
        hi += 1;
    }
    Some((lo + hi) as f32 * 0.5 / GRID as f32)
}

/// The parameters of a preset: the engine's defaults, then the preset's values. The
/// engine's kept parameters come from `current` when it is given. `unresolved` receives
/// the `name=value` entries that matched no parameter or no value.
pub fn apply(
    table: &Table,
    kind: EffectKind,
    preset: &Preset,
    bpm: f64,
    mut unresolved: Option<&mut Vec<String>>,
    current: Option<&[f32]>,
) -> [f32; MAX_EFFECT_PARAMS] {
    let mut params = fx::make_effect_slot(kind).params;
    if let Some(current) = current {
        for p in table.kept_params(kind) {
            if *p >= 0 && (*p as usize) < params.len() && (*p as usize) < current.len() {
                params[*p as usize] = current[*p as usize];
            }
        }
    }
    for (name, text) in &preset.values {
        let p = param_index_of(kind, name);
        let value = if p >= 0 { value_from_text(kind, p, text, bpm) } else { None };
        match value {
            Some(value) => params[p as usize] = value,
            None => {
                if let Some(list) = unresolved.as_deref_mut() {
                    list.push(format!("{name}={text}"));
                }
            }
        }
    }
    params
}

/// Engines whose presets also save `EffectSlot::state` (Gross Beat's slots).
pub fn saves_state(kind: EffectKind) -> bool {
    kind == EffectKind::GrossBeat
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub name: String,
    pub params: [f32; MAX_EFFECT_PARAMS],
    pub has_state: bool,
    pub state: Vec<u8>,
}

impl Default for Loaded {
    fn default() -> Self {
        Self { name: String::new(), params: [0.0; MAX_EFFECT_PARAMS], has_state: false, state: Vec::new() }
    }
}

fn g(value: f32, significant: usize) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let exponent = value.abs().log10().floor() as i32;
    let decimals = (significant as i32 - 1 - exponent).max(0) as usize;
    let mut text = format!("{value:.decimals$}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text.parse::<f32>() != Ok(value) {
        text = format!("{value:.9}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    let nibble = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        out.push(nibble(pair[0])? * 16 + nibble(pair[1])?);
    }
    Some(out)
}

const STATE_KEY: &str = "state (hex)";
const SEND_SPAN_KEY: &str = "Send to span";

/// A user preset as text: engine name, preset name, every named parameter as its normalised
/// value (hidden ones as `#index`), and the state for engines that save it.
pub fn to_text(kind: EffectKind, name: &str, params: &[f32; MAX_EFFECT_PARAMS], state: Option<&[u8]>) -> String {
    let mut out = String::new();
    out.push_str("LYNX preset 1\n");
    out.push_str(&format!("engine = {}\n", fx::effect_name(kind)));
    out.push_str(&format!("name = {name}\n"));
    let info = fx::param_count(kind);
    let send_span = if kind == EffectKind::FruitySend && params.len() > 3 {
        fx::flbasic::save_send_span(&[params[3]])
    } else {
        0
    };
    if send_span > 0 {
        out.push_str(&format!("{SEND_SPAN_KEY} = {send_span}\n"));
    }
    let slot = lynx_core::song::mixer::EffectSlot { kind, params: *params, ..Default::default() };
    let used = info.max(fx::saved_effect_param_count(&slot));
    for i in 0..used.min(params.len()) {
        let value = if send_span > 0 && i == 3 { fx::flbasic::send_track_value_in_span(params[i], send_span) } else { params[i] };
        let text = g(value, 6);
        if i < info {
            out.push_str(&format!("{} = {text}\n", fx::param_name(kind, i).unwrap_or("")));
        } else {
            out.push_str(&format!("#{i} = {text}\n"));
        }
    }
    if let Some(state) = state {
        if saves_state(kind) {
            out.push_str(&format!("{STATE_KEY} = {}\n", hex(state)));
        }
    }
    out
}

/// A user preset from text. `None` for another engine's file or no preset at all;
/// parameters missing from the file keep the engine's defaults, unknown names are ignored.
pub fn from_text(kind: EffectKind, text: &str) -> Option<Loaded> {
    let mut lines = text.lines();
    let first = lines.next()?;
    if !trim(first).starts_with("LYNX preset") {
        return None;
    }
    let mut loaded = Loaded { params: fx::make_effect_slot(kind).params, ..Default::default() };
    let mut same_engine = false;
    let mut saved = 0usize;
    let mut send_span = fx::flbasic::LEGACY_SEND_SPAN;
    for line in lines {
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = trim(key);
        let value = trim(value);
        if key == "engine" {
            same_engine = folded(value) == folded(fx::effect_name(kind));
        } else if key == "name" {
            loaded.name = value.to_owned();
        } else if key == SEND_SPAN_KEY {
            send_span = value.parse().unwrap_or(0);
        } else if key == STATE_KEY && saves_state(kind) {
            if let Some(bytes) = from_hex(value) {
                loaded.state = bytes;
                loaded.has_state = true;
            }
        } else if key.len() > 1 && key.starts_with('#') && key.as_bytes()[1].is_ascii_digit() {
            if let Ok(p) = key[1..].parse::<usize>() {
                if p >= fx::param_count(kind) && p < MAX_EFFECT_PARAMS {
                    loaded.params[p] = value.parse::<f32>().unwrap_or(0.0).clamp(0.0, 1.0);
                    saved = saved.max(p + 1);
                }
            }
        } else if let Some(p) = fx::param_from_name(kind, key).or_else(|| {
            let wanted = folded(key);
            (0..fx::param_count(kind)).find(|&i| fx::param_name(kind, i).is_some_and(|n| folded(n) == wanted))
        }) {
            loaded.params[p] = value.parse::<f32>().unwrap_or(0.0).clamp(0.0, 1.0);
            saved = saved.max(p + 1);
        }
    }
    if !same_engine {
        return None;
    }
    if kind == EffectKind::FruitySend {
        loaded.params[3] = fx::flbasic::rescale_send_track_value(loaded.params[3], send_span);
    }
    let mut slot = fx::make_effect_slot(kind);
    slot.params = loaded.params;
    fx::upgrade_loaded_effect_params(&mut slot, saved);
    loaded.params = slot.params;
    Some(loaded)
}

/// A preset name made safe as a file name (no path separators or reserved characters,
/// trimmed, at most 64 characters).
pub fn file_name_for(preset_name: &str) -> String {
    let mut out: String = trim(preset_name)
        .chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) || (c as u32) < 32 { '_' } else { c })
        .collect();
    out = trim(&out).to_owned();
    while out.ends_with('.') {
        out.pop();
    }
    if out.len() > 64 {
        out.truncate(64);
    }
    if out.is_empty() {
        "Preset".to_owned()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_engine_names_follow_the_editor_text() {
        assert_eq!(number_in("−12.0 dB"), Some(-12.0));
        assert_eq!(number_in("6.00 kHz"), Some(6000.0));
        assert_eq!(number_in("1.5 s"), Some(1500.0));
        assert_eq!(number_in("500 ms"), Some(500.0));
        assert_eq!(number_in("1/4"), None);
        assert_eq!(number_in("Concert Hall"), None);
        assert_eq!(kind_named(fx::effect_name(EffectKind::Eq)), EffectKind::Eq);
        assert_eq!(kind_named(&fx::effect_name(EffectKind::Eq).to_uppercase()), EffectKind::Eq);
        assert_eq!(kind_named("not an effect"), EffectKind::Plugin);
    }

    #[test]
    fn table_parses_sections_folders_keeps_and_state_edits() {
        let engine = fx::effect_name(EffectKind::Eq);
        let p0 = fx::param_name(EffectKind::Eq, 0).unwrap();
        let p1 = fx::param_name(EffectKind::Eq, 1).unwrap();
        let text = format!(
            "# top comment\n[{engine}]\nfolder Bass\nLow | {p0}=#0.25; {p1}=0.5; {{control}}=7\nkeep = {p0}; no such\n[Unknown engine]\nIgnored | a = 1\n"
        );
        let table = parse_table(&text);
        let list = table.factory(EffectKind::Eq);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Low");
        assert_eq!(list[0].folder, "Bass");
        assert_eq!(list[0].values, vec![(p0.to_owned(), "#0.25".to_owned()), (p1.to_owned(), "0.5".to_owned())]);
        assert_eq!(list[0].state_edits, vec![("control".to_owned(), 7)]);
        assert_eq!(table.kept_params(EffectKind::Eq), &[0]);
        assert!(table.factory(EffectKind::Reverb).is_empty());
    }

    // EffectPresets.cpp: a user preset written and read back keeps its name, values,
    // hidden parameters and state; another engine's file is refused.
    #[test]
    fn user_preset_text_round_trip() {
        let kind = EffectKind::Eq;
        let mut params = fx::make_effect_slot(kind).params;
        params[0] = 0.25;
        params[1] = 0.75;
        params[MAX_EFFECT_PARAMS - 1] = 0.5;
        let text = to_text(kind, "Bright", &params, None);
        assert!(text.starts_with("LYNX preset 1\n"));
        assert!(text.contains(&format!("engine = {}", fx::effect_name(kind))));
        assert!(text.contains("name = Bright\n"));
        assert!(text.contains(&format!("#{} = 0.5", MAX_EFFECT_PARAMS - 1)));
        let loaded = from_text(kind, &text).unwrap();
        assert_eq!(loaded.name, "Bright");
        assert_eq!(loaded.params[0], 0.25);
        assert_eq!(loaded.params[1], 0.75);
        assert_eq!(loaded.params[MAX_EFFECT_PARAMS - 1], 0.5);
        assert!(!loaded.has_state);

        let wrong = text.replace(fx::effect_name(kind), "Not an effect");
        assert!(from_text(kind, &wrong).is_none());
        assert!(from_text(kind, "not a preset").is_none());

        let state = [1u8, 2, 3];
        let params = fx::make_effect_slot(EffectKind::GrossBeat).params;
        let text = to_text(EffectKind::GrossBeat, "GB", &params, Some(&state));
        assert!(text.contains("state (hex) = 010203"));
        let loaded = from_text(EffectKind::GrossBeat, &text).unwrap();
        assert!(loaded.has_state);
        assert_eq!(loaded.state, state);
    }

    // EffectPresets.cpp `fileNameFor`.
    #[test]
    fn preset_file_names_are_safe() {
        assert_eq!(file_name_for("  My:Preset?  "), "My_Preset_");
        assert_eq!(file_name_for("Name..."), "Name");
        assert_eq!(file_name_for(""), "Preset");
        assert_eq!(file_name_for("a\u{1}b"), "a_b");
        assert_eq!(file_name_for(&"x".repeat(100)).len(), 64);
    }

    #[test]
    fn a_preset_applies_known_values_and_reports_the_rest() {
        let p0 = fx::param_name(EffectKind::Eq, 0).unwrap();
        let p1 = fx::param_name(EffectKind::Eq, 1).unwrap();
        let table = parse_table(&format!(
            "[{}]\nkeep = {p0}\nTest | {p1}=0.5; No such = 1\n",
            fx::effect_name(EffectKind::Eq)
        ));
        let preset = &table.factory(EffectKind::Eq)[0];
        let mut current = [0.0f32; MAX_EFFECT_PARAMS];
        current[0] = 0.9;
        let mut unresolved = Vec::new();
        let params = apply(&table, EffectKind::Eq, preset, 120.0, Some(&mut unresolved), Some(&current));
        assert_eq!(params[0], 0.9); // kept
        assert_eq!(params[1], value_from_text(EffectKind::Eq, 1, "0.5", 120.0).unwrap());
        assert_eq!(unresolved, vec!["No such=1".to_owned()]);

        let text = fx::format_effect_param(EffectKind::Eq, 1, 0.25, 120.0);
        let value = value_from_text(EffectKind::Eq, 1, &text, 120.0).unwrap();
        assert!((value - 0.25).abs() < 0.01);
        assert_eq!(value_from_text(EffectKind::Eq, 1, "#0.25", 120.0), Some(0.25));
        assert_eq!(value_from_text(EffectKind::Eq, -1, "0", 120.0), None);
        assert_eq!(value_from_text(EffectKind::Eq, 1, "", 120.0), None);
    }
}
