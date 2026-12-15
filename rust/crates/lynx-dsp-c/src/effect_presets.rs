//! Port of `src/core/EffectPresets.{h,cpp}` (minus the built-on-top banks noted below):
//! LYNX's factory preset text tables, parsed exactly as C++ `parseTable` does (comments,
//! `[engine]` sections, `folder` sub-menus, `keep = …` lines, `name | param = value; …`
//! entries and `{control} = raw` state edits), `apply` (defaults + kept current values +
//! preset values resolved through `valueFromText`), the 2000-step grid search behind
//! `valueFromText` (option text runs and nearest shown number, kHz/seconds handling),
//! the user-preset text container (`toText`/`fromText`, with the Fruity Send span and the
//! hidden `#index` parameters), and `fileNameFor`.
//!
//! Parameter names, defaults, formatted texts, saved-parameter counts and load upgrades come
//! from `lynx-effect-registry` (the Rust port of `effectInfo`/`formatEffectParam`/
//! `makeEffectSlot`); the Fruity Send span laws come from this crate's `fruity_basic_fx`.
//!
//! Documented boundaries (their C++ inputs are not in this crate's dependency tree):
//! Gross Beat's factory bank (`grossbeat::factoryContainer`), Convolver's built rooms
//! (`convolverRooms190tn`), and the own-state banks for Maximus and the other state-carrying
//! engines (`EffectBanks190sn.inc`, `EffectBanks190tnState.inc`, which need
//! `NativeSlots`/`StateParams`). Distructor's bank is built here from the in-crate state layer
//! (`distructor_fx`). Those shapes are kept: `factory` returns the text-table presets (none for
//! Gross Beat/Convolver), `Preset.state` stays empty for the table's `{control}` edits, and
//! `stateEdits` are captured but not resolved into a state.

use std::sync::OnceLock;

use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_dsp::effects::EffectParams;
use lynx_effect_registry as reg;

use crate::effect_presets_tables::{BUILT_IN_TABLE, EFFECT_BANKS_168R, EFFECT_BANKS_190TN};
use crate::distructor_fx::{self, ModuleType};
use crate::fruity_basic_fx;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    pub name: String,
    /// The sub-menu it is listed in ("" = top level).
    pub folder: String,
    /// Parameter name -> value text ("#0.25" = normalised).
    pub values: Vec<(String, String)>,
    /// Engines whose settings live in `EffectSlot::state`: the whole state. Always empty
    /// here (see the module boundary).
    pub state: Vec<u8>,
    /// `"{control} = raw"` entries, kept for the tests; resolution into `state` is the
    /// boundary above.
    pub state_edits: Vec<(String, i32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub name: String,
    pub params: EffectParams,
    pub has_state: bool,
    pub state: Vec<u8>,
}

impl Default for Loaded {
    fn default() -> Self {
        Self { name: String::new(), params: [0.0; 192], has_state: false, state: Vec::new() }
    }
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'))
}

/// Lower case without spaces: "Concert  Hall" == "concerthall" (byte-wise, like the C++).
fn folded(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r') {
            continue;
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// `strtod` prefix parse: the value and how many bytes were consumed (0 = no conversion).
fn c_float_prefix(s: &str) -> (f64, usize) {
    let b = s.as_bytes();
    let lower: Vec<u8> = b.iter().map(|c| c.to_ascii_lowercase()).collect();
    let (neg, body_start) = if !lower.is_empty() && (lower[0] == b'+' || lower[0] == b'-') {
        (lower[0] == b'-', 1)
    } else {
        (false, 0)
    };
    let body = &lower[body_start..];
    if body.starts_with(b"infinity") || body.starts_with(b"inf") {
        let n = if body.starts_with(b"infinity") { 8 } else { 3 };
        return (if neg { f64::NEG_INFINITY } else { f64::INFINITY }, body_start + n);
    }
    if body.starts_with(b"nan") {
        return (f64::NAN, body_start + 3);
    }
    let mut i = body_start;
    let mut digits = false;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits = true;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits = true;
        }
    }
    if !digits {
        return (0.0, 0);
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > start {
            i = j;
        }
    }
    (s[..i].parse::<f64>().unwrap_or(0.0), i)
}

fn c_atof(s: &str) -> f64 {
    c_float_prefix(s).0
}

fn c_atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let neg = i < b.len() && b[i] == b'-';
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut v: i64 = 0;
    let mut any = false;
    while i < b.len() && b[i].is_ascii_digit() {
        any = true;
        v = v.saturating_mul(10).saturating_add((b[i] - b'0') as i64);
        i += 1;
    }
    if !any {
        return 0;
    }
    let v = if neg { -v } else { v };
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// The number a value text shows ("−12.0 dB" -> -12, "6.00 kHz" -> 6000, "1/4" -> none).
fn number_in(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut s: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // U+2212 minus -> '-'
        if bytes[i] == 0xE2 && i + 2 < bytes.len() && bytes[i + 1] == 0x88 && bytes[i + 2] == 0x92 {
            s.push(b'-');
            i += 3;
            continue;
        }
        s.push(bytes[i]);
        i += 1;
    }
    let start = s.iter().position(|&c| matches!(c, b'+' | b'-' | b'.' | b'0'..=b'9'))?;
    let rest_str = std::str::from_utf8(&s[start..]).unwrap_or("");
    let (v, n) = c_float_prefix(rest_str);
    if n == 0 || (n < rest_str.len() && rest_str.as_bytes()[n] == b'/') {
        return None; // none, or a note value ("1/4"): compared as text
    }
    let rest = folded(&rest_str[n..]);
    if rest.starts_with('k') {
        return Some(v * 1000.0); // kHz
    }
    if rest.starts_with('s') && !rest.starts_with("st") {
        return Some(v * 1000.0); // seconds (and "ms" stays ms): 1.5 s = 1500 ms
    }
    Some(v)
}

fn kind_named(name: &str) -> EffectKind {
    // the exact name first: LYNX's "Frequency shifter" and FL's "Frequency Shifter" differ only in case
    for k in reg::all_kinds() {
        if name == reg::effect_name(k) {
            return k;
        }
    }
    let want = folded(name);
    for k in reg::all_kinds() {
        if folded(reg::effect_name(k)) == want {
            return k;
        }
    }
    EffectKind::Plugin
}

struct Table {
    presets: Vec<(EffectKind, Vec<Preset>)>,
    keep: Vec<(EffectKind, Vec<i32>)>,
}

fn param_index_of(kind: EffectKind, name: &str) -> i32 {
    if kind == EffectKind::Plugin {
        return -1;
    }
    let want = folded(name);
    for i in 0..reg::param_count(kind) {
        if let Some(p) = reg::param_name(kind, i) {
            if folded(p) == want {
                return i as i32;
            }
        }
    }
    -1
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(parse_table)
}

fn parse_table() -> Table {
    let mut table = Table { presets: Vec::new(), keep: Vec::new() };
    let all = format!("{}{}{}", BUILT_IN_TABLE, EFFECT_BANKS_168R, EFFECT_BANKS_190TN);
    let mut kind = EffectKind::Plugin;
    let mut folder = String::new();
    for raw_line in all.split('\n') {
        let mut line = raw_line.to_string();
        if let Some(hash) = line.find('#') {
            if hash == 0 || line.as_bytes()[hash - 1] == b' ' {
                line.truncate(hash);
            }
        }
        let line = trim(&line).to_string();
        if line.is_empty() {
            continue;
        }
        let lb = line.as_bytes();
        if lb[0] == b'[' && lb[line.len() - 1] == b']' {
            kind = kind_named(&line[1..line.len() - 1]);
            folder.clear();
            continue;
        }
        if line.starts_with("keep") && line.contains('=') && !line.contains('|') {
            let names = &line[line.find('=').unwrap() + 1..];
            let mut resolved: Vec<i32> = Vec::new();
            for name in names.split(';') {
                let p = param_index_of(kind, trim(name));
                if p >= 0 {
                    resolved.push(p);
                }
            }
            if let Some(slot) = table.keep.iter_mut().find(|(k, _)| *k == kind) {
                slot.1.extend(resolved);
            } else {
                table.keep.push((kind, resolved));
            }
            continue;
        }
        if line.starts_with("folder ") {
            folder = trim(&line[7..]).to_string();
            continue;
        }
        let bar = match line.find('|') {
            Some(v) => v,
            None => continue,
        };
        if kind == EffectKind::Plugin {
            continue;
        }
        let mut p = Preset::default();
        p.name = trim(&line[..bar]).to_string();
        p.folder = folder.clone();
        for entry in line[bar + 1..].split(';') {
            if let Some(eq) = entry.find('=') {
                let name = trim(&entry[..eq]);
                let value = trim(&entry[eq + 1..]);
                // "{control} = raw", a control of the effect's own state
                if name.len() > 2 && name.starts_with('{') && name.ends_with('}') {
                    p.state_edits.push((name[1..name.len() - 1].to_string(), c_atoi(value)));
                } else {
                    p.values.push((name.to_string(), value.to_string()));
                }
            }
        }
        if let Some(slot) = table.presets.iter_mut().find(|(k, _)| *k == kind) {
            slot.1.push(p);
        } else {
            table.presets.push((kind, vec![p]));
        }
    }
    add_distructor_bank(&mut table);
    add_equo_bank(&mut table);
    table
}

/// EQUO's own bank (`EffectBanks190tnState.inc`, `addOwnStateBanks190tn`): bank 1's 31 band
/// volumes (20 Hz · 2^(b/3)) drawn from a curve in dB. A band's volume is linear, 1000 = 0 dB,
/// 2000 = +6 dB (`EquoFx.h`).
///
/// Boundary: the C++ writes the bands into the slot state through `StateParams` and fills the
/// values from `nativeslots::make`. This port keeps the computed `{Bank 1 volume n} = raw`
/// edits (`state_edits`) and leaves the preset's `state` empty, as the module documents.
/// Distructor's own bank (`EffectBanks190sn.inc`, `addOwnStateBanks`): the six LYNX presets as
/// whole plugin states. The state is written by the in-crate Distructor layer, packed into the
/// slot blob and its parameters resolved back, exactly like the C++.
fn add_distructor_bank(table: &mut Table) {
    fn module(t: ModuleType, algorithm: i32, filter: i32, impulse: i32, output: i32) -> distructor_fx::ModuleState {
        let mut m = distructor_fx::default_module(t);
        m.algorithm = algorithm;
        m.filter_type = filter;
        m.impulse = impulse;
        m.p[38] = output; // (the module's output volume, 5000 = unity)
        m
    }
    let bank: [(&str, &str, Vec<distructor_fx::ModuleState>); 6] = [
        ("Crunch combo", "Guitar", vec![module(ModuleType::Distortion, 1, 0, 1, 5000), module(ModuleType::AmpCab, 0, 0, 6, 5000)]),
        ("Heavy stack", "Guitar", vec![module(ModuleType::Distortion, 4, 0, 1, 5000), module(ModuleType::Distortion, 2, 0, 1, 5000), module(ModuleType::AmpCab, 0, 0, 43, 5000)]),
        ("Clean chorus", "Guitar", vec![module(ModuleType::Chorus, 0, 0, 1, 5000), module(ModuleType::AmpCab, 0, 0, 11, 5000)]),
        ("Far room amp", "Guitar", vec![module(ModuleType::Distortion, 1, 0, 1, 5000), module(ModuleType::AmpCab, 0, 0, 25, 5000)]),
        ("Small box", "Lo-fi", vec![module(ModuleType::Distortion, 7, 0, 1, 2400), module(ModuleType::AmpCab, 0, 0, 4, 5000)]),
        ("Fuzz chorus", "Synth", vec![module(ModuleType::Distortion, 9, 0, 1, 1400), module(ModuleType::Chorus, 0, 0, 1, 5000)]),
    ];
    let mut list = Vec::new();
    for (name, folder, modules) in bank {
        let st = distructor_fx::State { modules, ..distructor_fx::State::default() };
        let state = distructor_fx::serialize(&st);
        let mut params = [0.0f32; distructor_fx::EFFECT_PARAMS];
        if let Some(parsed) = distructor_fx::parse(&state) {
            distructor_fx::to_params(&parsed, &mut params);
        }
        let values = (0..reg::param_count(EffectKind::Distructor))
            .filter_map(|i| {
                reg::param_name(EffectKind::Distructor, i)
                    .map(|n| (n.to_string(), format!("#{}", fmt_g(params[i] as f64, 6))))
            })
            .collect();
        list.push(Preset {
            name: name.to_string(),
            folder: folder.to_string(),
            values,
            state: distructor_fx::pack_blob(&state, &std::collections::BTreeMap::new()),
            state_edits: Vec::new(),
        });
    }
    table.presets.push((EffectKind::Distructor, list));
}

fn add_equo_bank(table: &mut Table) {
    fn bell(f: f64, centre: f64, octaves: f64) -> f64 {
        let x = (f / centre).log2() / octaves;
        (-0.5 * x * x).exp()
    }
    fn low_shelf(f: f64, corner: f64) -> f64 {
        1.0 / (1.0 + (f / corner).powf(2.0))
    }
    fn high_shelf(f: f64, corner: f64) -> f64 {
        1.0 / (1.0 + (corner / f).powf(2.0))
    }
    let curves: [(&str, fn(f64) -> f64); 7] = [
        ("Smile", |f| 4.0 * low_shelf(f, 120.0) + 4.0 * high_shelf(f, 6000.0) - 1.5 * bell(f, 1000.0, 1.2)),
        ("Vocal presence", |f| {
            -24.0 * low_shelf(f, 60.0) - 2.5 * bell(f, 300.0, 0.8)
                + 3.0 * bell(f, 3000.0, 1.0)
                + 2.0 * high_shelf(f, 10000.0)
        }),
        ("Warm", |f| 2.5 * low_shelf(f, 200.0) - 3.0 * high_shelf(f, 5000.0)),
        ("Air", |f| 5.0 * high_shelf(f, 10000.0)),
        ("Mid scoop", |f| -4.0 * bell(f, 800.0, 1.3)),
        ("Bass cut", |f| -30.0 * low_shelf(f, 70.0)),
        ("Telephone", |f| {
            if f < 400.0 {
                -30.0 * (1.0 - low_shelf(400.0 / f, 1.5))
            } else if f > 3200.0 {
                -30.0 * (1.0 - low_shelf(f / 3200.0, 1.5))
            } else {
                0.0
            }
        }),
    ];
    let mut list: Vec<Preset> = Vec::new();
    for (name, db) in curves {
        let mut p = Preset { name: name.to_string(), ..Preset::default() };
        for b in 0..31 {
            let f = 20.0 * 2.0f64.powf(b as f64 / 3.0);
            let gain = db(f).min(6.0);
            let raw = (1000.0 * 10.0f64.powf(gain / 20.0)).clamp(0.0, 2000.0).round() as i32;
            p.state_edits.push((format!("Bank 1 volume {}", b + 1), raw));
        }
        list.push(p);
    }
    if let Some(slot) = table.presets.iter_mut().find(|(k, _)| *k == EffectKind::Equo) {
        slot.1.extend(list);
    } else {
        table.presets.push((EffectKind::Equo, list));
    }
}

/// Engines whose presets carry `EffectSlot::state` as well as the parameters (Gross Beat's 72 slots).
pub fn saves_state(kind: EffectKind) -> bool {
    kind == EffectKind::GrossBeat
}

/// The factory presets of an engine, in menu order (empty for engines without any).
/// Boundary: Gross Beat's bank and Convolver's rooms are built by C++ helpers outside this
/// crate's trees, so both come back empty here (see the module doc).
pub fn factory(kind: EffectKind) -> &'static [Preset] {
    if kind == EffectKind::Convolver {
        return &[];
    }
    static NONE: &[Preset] = &[];
    match table().presets.iter().find(|(k, _)| *k == kind) {
        Some((_, list)) => list,
        None => NONE,
    }
}

/// Every engine with factory presets.
pub fn kinds_with_factory_presets() -> Vec<EffectKind> {
    let mut kinds: Vec<EffectKind> = Vec::new();
    for k in reg::all_kinds() {
        if let Some((_, list)) = table().presets.iter().find(|(kk, _)| *kk == k) {
            if !list.is_empty() {
                kinds.push(k);
            }
        }
    }
    if !kinds.contains(&EffectKind::Convolver) {
        kinds.push(EffectKind::Convolver); // (its rooms, built apart in the C++)
    }
    kinds
}

/// FL Studio's native effects that have a bank of LYNX's own (round 190tn).
pub fn fl_natives_with_own_bank() -> &'static [EffectKind] {
    use EffectKind::*;
    &[
        FruityFilter, FruityFreeFilter, FruityFastLP, ParametricEq, Fl7BandEq, Equo, FlBassBoost, FruityLimiter,
        FruityCompressor, FruityMultiband, Maximus, FruitySoftClipper, FruityWaveShaper, FruityFastDist,
        FruityBloodOverdrive, Hardcore, Distructor, Emphasizer, FlEmphasis, TransientProcessor, Transmitter,
        FruityChorus, HyperChorus, VintageChorus, FruityFlanger, FruityFlangus, FruityPhaser, VintagePhaser, FlDelay1,
        FruityDelay2, FruityDelay3, FruityDelayBank, MultibandDelay, Reeverb1, Reeverb2, LuxeVerb, Convolver,
        FruityPanOMatic, FruityBalance, StereoShaper, StereoEnhancer, Spreader, FlPitchShifter, FlFrequencyShifter,
        FlLowLifter, Squeeze, Vocoder, Vocodex, Effector, FrequencySplitter, LovePhilter, FlTransporter, GrossBeat,
        FlCenter, FlPhaseInverter,
    ]
}

/// The parameters an engine's presets leave as they are (the table's "keep" line).
pub fn kept_params(kind: EffectKind) -> &'static [i32] {
    static NONE: &[i32] = &[];
    match table().keep.iter().find(|(k, _)| *k == kind) {
        Some((_, list)) => list,
        None => NONE,
    }
}

/// The index of a parameter of a built-in effect by name (case-insensitive), -1 when it has none.
pub fn param_by_name(kind: EffectKind, name: &str) -> i32 {
    param_index_of(kind, name)
}

const GRID: i32 = 2000;

/// The normalised value whose displayed text is `text`: an option's exact text (case and
/// spaces ignored), else the value whose displayed number is nearest ("2.5 s" -> the value
/// shown as "2.50 s"; "6 kHz" = 6000). "#0.25" is a normalised value as is.
pub fn value_from_text(kind: EffectKind, param: i32, text: &str, bpm: f64) -> Option<f32> {
    let t = trim(text);
    if t.is_empty() || param < 0 || param as usize >= reg::param_count(kind) {
        return None;
    }
    if let Some(rest) = t.strip_prefix('#') {
        let (v, n) = c_float_prefix(rest);
        if n == 0 {
            return None;
        }
        return Some(v.clamp(0.0, 1.0) as f32);
    }

    let want = folded(t);
    let texts: Vec<String> = (0..=GRID)
        .map(|i| reg::format_effect_param(kind, param as usize, i as f32 / GRID as f32, bpm))
        .collect();

    // an option's text: the middle of the run of values that show it
    let (mut first, mut last) = (-1i32, -1i32);
    for i in 0..=GRID {
        if folded(&texts[i as usize]) == want {
            if first < 0 {
                first = i;
            }
            last = i;
        } else if first >= 0 {
            break;
        }
    }
    if first >= 0 {
        return Some((first + last) as f32 * 0.5 / GRID as f32);
    }

    // a number: the value whose shown number is nearest
    let target = number_in(t)?;
    let (mut best, mut best_error) = (-1i32, 0.0f64);
    for i in 0..=GRID {
        if let Some(n) = number_in(&texts[i as usize]) {
            let error = (n - target).abs();
            if best < 0 || error < best_error {
                best = i;
                best_error = error;
            }
        }
    }
    if best < 0 {
        return None;
    }
    // the shown number must be close: within 3 % of the target (or 0.05 absolute near zero)
    if best_error > (0.03 * target.abs()).max(0.05) {
        return None;
    }
    // the middle of the run of grid points showing that same text (a stepped value's centre)
    let (mut lo, mut hi) = (best, best);
    while lo > 0 && texts[(lo - 1) as usize] == texts[best as usize] {
        lo -= 1;
    }
    while hi < GRID && texts[(hi + 1) as usize] == texts[best as usize] {
        hi += 1;
    }
    Some((lo + hi) as f32 * 0.5 / GRID as f32)
}

/// The parameters of a preset: the engine's defaults, then the preset's values.
/// `unresolved` receives the "name=value" entries that matched no parameter or no value.
/// `current`: the slot's parameters, whose values the engine's "keep" list carries over.
pub fn apply(
    kind: EffectKind,
    preset: &Preset,
    bpm: f64,
    unresolved: Option<&mut Vec<String>>,
    current: Option<&EffectParams>,
) -> EffectParams {
    let mut params = reg::make_effect_slot(kind).params;
    if let Some(current) = current {
        for &p in kept_params(kind) {
            params[p as usize] = current[p as usize];
        }
    }
    let mut unresolved = unresolved;
    for (name, text) in &preset.values {
        let p = param_by_name(kind, name);
        let v = if p >= 0 { value_from_text(kind, p, text, bpm) } else { None };
        match v {
            Some(v) => params[p as usize] = v,
            None => {
                if let Some(u) = unresolved.as_deref_mut() {
                    u.push(format!("{}={}", name, text));
                }
            }
        }
    }
    params
}

const SEND_SPAN_KEY: &str = "Send to span";
const STATE_KEY: &str = "state (hex)";

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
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
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len() / 2);
    for i in (0..b.len()).step_by(2) {
        out.push(nibble(b[i])? * 16 + nibble(b[i + 1])?);
    }
    Some(out)
}

/// `%.6g`/`%.9g` formatting of a double (the C++ `snprintf` the preset writer uses).
fn fmt_g(v: f64, prec: usize) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".to_string() } else { "-inf".to_string() };
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0".to_string() } else { "0".to_string() };
    }
    let sci = format!("{:.*e}", prec - 1, v);
    let epos = sci.find('e').unwrap();
    let exp: i32 = sci[epos + 1..].parse().unwrap_or(0);
    let trim_g = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if exp < -4 || exp >= prec as i32 {
        let mant = trim_g(&sci[..epos]);
        let sign = if exp < 0 { "-" } else { "+" };
        format!("{}e{}{:02}", mant, sign, exp.abs())
    } else {
        let fixed = format!("{:.*}", (prec as i32 - 1 - exp) as usize, v);
        trim_g(&fixed)
    }
}

/// A user preset as text. `state` is written for engines that save it (`savesState`).
pub fn to_text(kind: EffectKind, name: &str, params: &EffectParams, state: Option<&[u8]>) -> String {
    let mut out = String::new();
    out.push_str("LYNX preset 1\n");
    out.push_str(&format!("engine = {}\n", reg::effect_name(kind)));
    out.push_str(&format!("name = {}\n", name));
    // Fruity Send's "Send to" over 0..127 when it fits (older LYNX versions read the same insert)
    let send_span = if kind == EffectKind::FruitySend && params.len() > 3 {
        fruity_basic_fx::save_send_span(&[params[3]])
    } else {
        0
    };
    if send_span > 0 {
        out.push_str(&format!("{} = {}\n", SEND_SPAN_KEY, send_span));
    }
    // values that read back as the same float, and the hidden parameters after the named ones
    // that hold a value as "#index" lines (older versions skip them)
    let slot = EffectSlot { kind, params: *params, ..Default::default() };
    let used = reg::param_count(kind).max(reg::saved_effect_param_count(&slot));
    for i in 0..used.min(params.len()) {
        let v = if send_span > 0 && i == 3 {
            fruity_basic_fx::send_track_value_in_span(params[i], send_span)
        } else {
            params[i]
        };
        let mut value = fmt_g(v as f64, 6);
        if value.parse::<f64>().map(|d| d as f32) != Ok(v) {
            value = fmt_g(v as f64, 9);
        }
        if i < reg::param_count(kind) {
            out.push_str(&format!("{} = {}\n", reg::param_name(kind, i).unwrap_or(""), value));
        } else {
            out.push_str(&format!("#{} = {}\n", i, value));
        }
    }
    if let Some(state) = state {
        if saves_state(kind) {
            out.push_str(&format!("{} = {}\n", STATE_KEY, to_hex(state)));
        }
    }
    out
}

/// A user preset back. Returns None for a file of another engine or no preset at all;
/// parameters missing from the file keep the engine's defaults, unknown names are ignored.
pub fn from_text(kind: EffectKind, text: &str) -> Option<Loaded> {
    let mut lines = text.lines();
    let first = lines.next()?;
    if !trim(first).starts_with("LYNX preset") {
        return None;
    }
    let mut loaded = Loaded { params: reg::make_effect_slot(kind).params, ..Default::default() };
    let mut same_engine = false;
    let mut saved = 0usize;
    let mut send_span = fruity_basic_fx::LEGACY_SEND_SPAN; // before round 166d: "Send to" over 0..127
    for line in lines {
        let eq = match line.find('=') {
            Some(v) => v,
            None => continue,
        };
        let key = trim(&line[..eq]);
        let value = trim(&line[eq + 1..]);
        if key == "engine" {
            same_engine = folded(value) == folded(reg::effect_name(kind));
        } else if key == "name" {
            loaded.name = value.to_string();
        } else if key == SEND_SPAN_KEY {
            send_span = c_atoi(value);
        } else if key == STATE_KEY && saves_state(kind) {
            if let Some(bytes) = from_hex(value) {
                loaded.state = bytes;
                loaded.has_state = true;
            }
        } else if key.len() > 1 && key.as_bytes()[0] == b'#' && key.as_bytes()[1].is_ascii_digit() {
            let p = c_atoi(&key[1..]); // a hidden parameter
            if p >= reg::param_count(kind) as i32 && p < reg::MAX_EFFECT_PARAMS as i32 {
                loaded.params[p as usize] = c_atof(value).clamp(0.0, 1.0) as f32;
                saved = saved.max(p as usize + 1);
            }
        } else if let Some(p) = {
            let p = param_by_name(kind, key);
            if p >= 0 { Some(p as usize) } else { None }
        } {
            loaded.params[p] = c_atof(value).clamp(0.0, 1.0) as f32;
            saved = saved.max(p + 1);
        }
    }
    if !same_engine {
        return None;
    }
    if kind == EffectKind::FruitySend {
        loaded.params[3] = fruity_basic_fx::rescale_send_track_value(loaded.params[3], send_span);
    }
    // a preset written before an engine's appended law loads like a project of that time (the old law)
    let mut slot = reg::make_effect_slot(kind);
    slot.params = loaded.params;
    reg::upgrade_loaded_effect_params(&mut slot, saved);
    loaded.params = slot.params;
    Some(loaded)
}

/// A preset name made safe as a file name (no path separators or reserved characters, trimmed,
/// at most 64 characters).
pub fn file_name_for(preset_name: &str) -> String {
    let mut out: String = trim(preset_name)
        .chars()
        .map(|c| {
            if "\\/:*?\"<>|".contains(c) || (c as u32) < 32 {
                '_'
            } else {
                c
            }
        })
        .collect();
    out = trim(&out).to_string();
    while out.ends_with('.') {
        out.pop();
    }
    if out.len() > 64 {
        out = String::from_utf8_lossy(&out.as_bytes()[..64]).into_owned();
    }
    if out.is_empty() {
        "Preset".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::distructor_fx::parse_blob;
    use lynx_core::song::mixer::EffectKind as K;

    // presets190tn_every_native_effect_has_a_bank_that_renders, pure part: bank sizes, unique
    // names and unresolved-free applies. The render half needs the engines; Gross Beat,
    // Convolver, Maximus and Distructor banks are built by the out-of-crate helpers (module doc).
    #[test]
    fn every_native_effect_has_a_resolvable_bank() {
        let mut total = 0usize;
        for kind in fl_natives_with_own_bank().iter().copied() {
            if matches!(kind, K::GrossBeat | K::Convolver | K::Maximus | K::Distructor) {
                continue;
            }
            let bank = factory(kind);
            let wanted = match kind {
                K::FlCenter => 2,
                K::FlPhaseInverter => 3,
                _ => 4,
            };
            assert!(bank.len() >= wanted, "{} has only {} presets", reg::effect_name(kind), bank.len());
            let mut names = std::collections::HashSet::new();
            for preset in bank {
                total += 1;
                assert!(names.insert(preset.name.clone()), "duplicate {} in {}", preset.name, reg::effect_name(kind));
                let mut unresolved = Vec::new();
                let _ = apply(kind, preset, 120.0, Some(&mut unresolved), None);
                assert!(unresolved.is_empty(), "{} / {}: {:?}", reg::effect_name(kind), preset.name, unresolved);
            }
        }
        assert!(total >= 250, "total {}", total);
        assert!(fl_natives_with_own_bank().len() >= 50);
    }

    #[test]
    fn equo_bank_matches_cpp_curves() {
        // EffectBanks190tnState.inc's seven curves, printed by the C++ (g++ -O2 -std=c++20).
        const CURVES: [(&str, [i32; 31]); 7] = [
            ("Smile", [1565, 1554, 1538, 1513, 1479, 1432, 1373, 1305, 1233, 1163, 1099, 1041, 991, 946, 908, 879, 862, 858, 868, 893, 931, 981, 1041, 1109, 1184, 1262, 1338, 1404, 1458, 1499, 1528]),
            ("Vocal presence", [83, 95, 115, 148, 198, 270, 364, 466, 554, 611, 639, 657, 686, 738, 812, 898, 985, 1072, 1163, 1259, 1351, 1418, 1439, 1413, 1355, 1291, 1239, 1209, 1199, 1203, 1213]),
            ("Warm", [1330, 1328, 1324, 1319, 1311, 1299, 1282, 1258, 1227, 1191, 1153, 1115, 1083, 1056, 1036, 1020, 1008, 997, 986, 972, 955, 932, 904, 872, 838, 806, 779, 757, 741, 729, 722]),
            ("Air", [1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1001, 1001, 1001, 1002, 1004, 1006, 1009, 1015, 1023, 1036, 1056, 1085, 1127, 1184, 1257, 1343, 1433, 1518, 1592]),
            ("Mid scoop", [1000, 1000, 999, 998, 996, 991, 983, 968, 944, 911, 867, 815, 760, 708, 667, 640, 631, 641, 669, 712, 764, 819, 870, 913, 946, 969, 983, 992, 996, 998, 999]),
            ("Bass cut", [41, 47, 57, 74, 103, 150, 224, 325, 447, 574, 690, 784, 854, 904, 938, 960, 974, 984, 990, 994, 996, 997, 998, 999, 999, 1000, 1000, 1000, 1000, 1000, 1000]),
            ("Telephone", [32, 33, 33, 34, 36, 38, 42, 49, 60, 79, 111, 163, 243, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 342, 236, 159, 108, 77, 59, 48, 42, 38]),
        ];
        let bank = factory(K::Equo);
        assert_eq!(bank.len(), CURVES.len());
        for (p, (name, bands)) in bank.iter().zip(CURVES) {
            assert_eq!(p.name, name);
            assert!(p.state.is_empty());
            assert!(p.values.is_empty());
            assert_eq!(p.state_edits.len(), 31);
            for (b, (control, raw)) in p.state_edits.iter().enumerate() {
                assert_eq!(control, &format!("Bank 1 volume {}", b + 1));
                assert_eq!(*raw, bands[b], "{name} band {}", b + 1);
            }
        }
    }

    #[test]
    fn distructor_bank_keeps_its_state() {
        let bank = factory(K::Distructor);
        let names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Crunch combo", "Heavy stack", "Clean chorus", "Far room amp", "Small box", "Fuzz chorus"]);
        let folders: Vec<&str> = bank.iter().map(|p| p.folder.as_str()).collect();
        assert_eq!(folders, ["Guitar", "Guitar", "Guitar", "Guitar", "Lo-fi", "Synth"]);
        // the module types each preset is built from, and the cabinet impulses
        let types: [&[i32]; 6] = [
            &[0, 3], &[0, 0, 3], &[2, 3], &[0, 3], &[0, 3], &[0, 2],
        ];
        let impulses: [&[i32]; 6] = [&[1, 6], &[1, 1, 43], &[1, 11], &[1, 25], &[1, 4], &[1, 1]];
        for ((p, want_types), want_impulses) in bank.iter().zip(types).zip(impulses) {
            let st = parse_blob(&p.state).expect("the packed state parses");
            let got_types: Vec<i32> = st.modules.iter().map(|m| m.module_type).collect();
            assert_eq!(got_types, want_types, "{}", p.name);
            let got_impulses: Vec<i32> = st.modules.iter().map(|m| m.impulse).collect();
            assert_eq!(got_impulses, want_impulses, "{}", p.name);
            assert_eq!(p.values.len(), reg::param_count(K::Distructor));
            let mut unresolved = Vec::new();
            let params = apply(K::Distructor, p, 120.0, Some(&mut unresolved), None);
            assert!(unresolved.is_empty(), "{}: {unresolved:?}", p.name);
            // the slot parameters come from the modules' output volumes (the last one is 1400)
            let last = st.modules.len() - 1;
            assert!((params[3 * last + 2] - st.modules[last].p[38] as f32 / 10000.0).abs() < 1e-6);
        }
        // "Small box" and "Fuzz chorus" carry a non-unity output volume
        let small = parse_blob(&bank[4].state).unwrap();
        assert_eq!(small.modules[0].p[38], 2400);
        let fuzz = parse_blob(&bank[5].state).unwrap();
        assert_eq!(fuzz.modules[0].p[38], 1400);
    }

    // presets190tn_state_entries_and_own_rooms, the captured-edits part (state resolution via
    // StateParams and the own starts are the documented boundary).
    #[test]
    fn state_edits_are_captured() {
        let bank = factory(K::FruityDelayBank);
        assert!(!bank.is_empty());
        let first = &bank[0];
        assert!(!first.state_edits.is_empty());
        assert!(first.state_edits.iter().any(|(n, raw)| n == "B1 Time" && *raw == 960), "{:?}", first.state_edits);
        assert!(first.state.is_empty());
    }

    #[test]
    fn kept_params_and_factory_kinds() {
        // LYNX Tune keeps its key/scale (the "keep" line of its table section)
        assert!(!kept_params(K::LynxTune).is_empty(), "{}", reg::effect_name(K::LynxTune));
        let kinds = kinds_with_factory_presets();
        assert!(kinds.contains(&K::Convolver));
        assert!(kinds.contains(&K::GlowLeveler));
        assert!(factory(K::GlowLeveler).len() >= 4);
        assert!(factory(K::Plugin).is_empty());
        assert_eq!(param_by_name(K::Plugin, "anything"), -1);
    }

    #[test]
    fn value_from_text_laws() {
        // "#0.25" is a normalised value as is
        let p = param_by_name(K::FruityBalance, "Balance").max(0);
        assert_eq!(value_from_text(K::FruityBalance, p, "#0.25", 120.0), Some(0.25));
        assert_eq!(value_from_text(K::FruityBalance, p, "#1.7", 120.0), Some(1.0));
        assert_eq!(value_from_text(K::FruityBalance, p, "#x", 120.0), None);
        assert_eq!(value_from_text(K::FruityBalance, -1, "50 %", 120.0), None);
        assert_eq!(value_from_text(K::Plugin, 0, "50 %", 120.0), None);
        // the text shown at 0.5 resolves back to about 0.5 (its grid run's centre)
        let shown = reg::format_effect_param(K::FruityBalance, p as usize, 0.5, 120.0);
        let back = value_from_text(K::FruityBalance, p, &shown, 120.0).expect("shown text resolves");
        assert!((back - 0.5).abs() < 0.01, "{} -> {}", shown, back);
        // option text: case and spaces ignored (the value that shows that text, mid-run)
        let shown_r = reg::format_effect_param(K::FruityBalance, p as usize, 1.0, 120.0);
        assert_eq!(
            value_from_text(K::FruityBalance, p, &format!("  {} ", shown_r.to_lowercase()), 120.0),
            value_from_text(K::FruityBalance, p, &shown_r, 120.0)
        );
        // a number far from anything shown does not resolve
        assert_eq!(number_in("1/4"), None);
        assert_eq!(number_in("6.00 kHz"), Some(6000.0));
        assert_eq!(number_in("1.5 s"), Some(1500.0));
        assert_eq!(number_in("500 ms"), Some(500.0));
        assert_eq!(number_in("\u{2212}12.0 dB"), Some(-12.0));
    }

    // PluginPresets162's file-name laws, on EffectPresets::fileNameFor (same rules).
    #[test]
    fn file_name_laws() {
        assert_eq!(file_name_for("Surge XT"), "Surge XT");
        assert_eq!(file_name_for("A/B: \"x\"?"), "A_B_ _x__");
        assert_eq!(file_name_for("  ...  "), "Preset");
        assert_eq!(file_name_for("name."), "name");
        assert_eq!(file_name_for(&"x".repeat(100)).len(), 64);
        assert_eq!(file_name_for(""), "Preset");
        assert_eq!(file_name_for("a\tb"), "a_b");
    }

    #[test]
    fn user_preset_text_round_trip() {
        let kind = K::FruityBalance;
        let mut params = reg::make_effect_slot(kind).params;
        params[0] = 0.123456789;
        if reg::param_count(kind) > 1 {
            params[1] = 0.75;
        }
        let text = to_text(kind, "Mine", &params, None);
        assert!(text.starts_with("LYNX preset 1\n"));
        let back = from_text(kind, &text).expect("round trip");
        assert_eq!(back.name, "Mine");
        assert_eq!(back.params, params);
        // another engine, no header, an engine-less file: refused
        assert!(from_text(K::FruityPanOMatic, &text).is_none());
        assert!(from_text(kind, "engine = Fruity Balance\n").is_none());
        assert!(from_text(kind, "LYNX preset 1\nname = x\n").is_none());
        // unknown names are ignored, missing parameters keep defaults
        let partial = format!("LYNX preset 1\nengine = {}\nname = P\nNo such param = 0.5\n", reg::effect_name(kind));
        let p2 = from_text(kind, &partial).expect("partial");
        assert_eq!(p2.params[0], reg::make_effect_slot(kind).params[0]);
        // a hidden "#index" parameter after the named ones (issue #67)
        let hidden = format!(
            "LYNX preset 1\nengine = {}\nname = P\n#{} = 0.5\n",
            reg::effect_name(kind),
            reg::param_count(kind) + 3
        );
        let p3 = from_text(kind, &hidden).expect("hidden");
        assert_eq!(p3.params[reg::param_count(kind) + 3], 0.5);
    }

    #[test]
    fn state_hex_only_for_gross_beat() {
        assert!(saves_state(K::GrossBeat));
        assert!(!saves_state(K::FruityBalance));
        let params = reg::make_effect_slot(K::GrossBeat).params;
        let text = to_text(K::GrossBeat, "G", &params, Some(&[0xde, 0xad, 0xbe, 0xef]));
        assert!(text.contains("state (hex) = deadbeef"));
        let back = from_text(K::GrossBeat, &text).expect("gross beat round trip");
        assert!(back.has_state);
        assert_eq!(back.state, vec![0xde, 0xad, 0xbe, 0xef]);
        // other engines never write it, and reading ignores a stray line
        let text2 = to_text(K::FruityBalance, "B", &reg::make_effect_slot(K::FruityBalance).params, Some(&[1, 2]));
        assert!(!text2.contains("state (hex)"));
        assert_eq!(from_hex("DEADbeef"), Some(vec![0xde, 0xad, 0xbe, 0xef]));
        assert_eq!(from_hex("abc"), None);
        assert_eq!(from_hex("zz"), None);
    }

    #[test]
    fn send_span_round_trip() {
        let kind = K::FruitySend;
        let mut params = reg::make_effect_slot(kind).params;
        params[3] = fruity_basic_fx::send_track_value(40);
        let text = to_text(kind, "S", &params, None);
        assert!(text.contains("Send to span = 127"), "{}", text);
        let back = from_text(kind, &text).expect("send round trip");
        assert_eq!(fruity_basic_fx::send_track(back.params[3]), 40);
    }

    #[test]
    fn fmt_g_matches_c_printf() {
        assert_eq!(fmt_g(0.25, 6), "0.25");
        assert_eq!(fmt_g(1.0, 6), "1");
        assert_eq!(fmt_g(0.0, 6), "0");
        assert_eq!(fmt_g(1234567.0, 6), "1.23457e+06");
        assert_eq!(fmt_g(0.00001, 6), "1e-05");
        assert_eq!(fmt_g(0.0001, 6), "0.0001");
        assert_eq!(fmt_g(100000.0, 6), "100000");
    }
}
