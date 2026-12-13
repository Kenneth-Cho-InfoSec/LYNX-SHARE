//! Port of `src/core/PluginLayout.{h,cpp}`: the data model behind LYNX's native
//! plugin editors. Each native plugin compatible with an FL Studio plugin gets
//! the same controls, sections, labels and arrangement, so FL users find
//! everything where they expect it; the drawing is LYNX's own.
//!
//! Value controls name the effect parameter they edit, so a layout never
//! depends on parameter indices.
//!
//! The layout tables in `pluginlayout_data.rs` were transcribed from the C++
//! reference (including its `.inc` companions and the channel-page sources) with
//! a one-off dumper, then checked against the C++ test assertions.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::mixer::EffectKind;

#[path = "pluginlayout_state.rs"]
mod state;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Item {
    /// a titled panel; `label` = title ("" = no header)
    Section,
    /// static caption text
    #[default]
    Label,
    /// rotary control; caption under it
    Knob,
    /// horizontal slider
    HSlider,
    /// vertical fader
    VSlider,
    /// a column of options with LEDs
    Radio,
    /// a row of segmented buttons
    Tabs,
    /// an on/off switch
    Toggle,
    /// a number box
    Stepper,
    /// a custom graph drawn by the editor
    Display,
    /// the parameter's value as text
    Value,
    /// a button opening a list of choices
    Menu,
}

// Style flags.
pub const BIPOLAR: u32 = 1 << 0;
pub const SHOW_VALUE: u32 = 1 << 1;
pub const VALUE_ABOVE: u32 = 1 << 2;
pub const BIG: u32 = 1 << 3;
pub const NO_CAPTION: u32 = 1 << 4;
pub const CAPTION_LEFT: u32 = 1 << 5;
pub const DIM: u32 = 1 << 6;
pub const PAGE_TABS: u32 = 1 << 7;
pub const BOXED: u32 = 1 << 8;
pub const ALIGN_LEFT: u32 = 1 << 9;
pub const RAISED: u32 = 1 << 10;
pub const INVERTED: u32 = 1 << 11;
pub const CAPTION_ABOVE: u32 = 1 << 12;
pub const MOMENTARY: u32 = 1 << 13;
pub const PLAIN_MENU: u32 = 1 << 14;
pub const WORDMARK: u32 = 1 << 15;
pub const SPRING_BACK: u32 = 1 << 16;
pub const HOVER_VALUE: u32 = 1 << 17;
pub const BAT_TOGGLE: u32 = 1 << 18;
pub const ROTARY_SELECTOR: u32 = 1 << 19;
pub const BIG_CAPTION: u32 = 1 << 20;
pub const COMPACT_KEYS: u32 = 1 << 21;
pub const ENGINE_PLATE: u32 = 1 << 22;

/// The editors run as a plugin inside another host (round 180b): set once,
/// before any editor opens. The C++ inline `bool` is a process global; this is
/// the safe Rust equivalent, guarded by a mutex.
static HOSTED_ELSEWHERE: Mutex<bool> = Mutex::new(false);

pub fn hosted_elsewhere() -> bool {
    *HOSTED_ELSEWHERE.lock().unwrap_or_else(|error| error.into_inner())
}

pub fn set_hosted_elsewhere(value: bool) {
    *HOSTED_ELSEWHERE.lock().unwrap_or_else(|error| error.into_inner()) = value;
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutItem {
    pub type_: Item,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// value controls: the parameter's EffectInfo name ("" = none)
    pub param: Option<&'static str>,
    /// caption / title
    pub label: Option<&'static str>,
    /// radio / tabs: "|"-separated captions
    pub options: Option<&'static str>,
    /// radio / tabs: the value of each option (empty = i / (n − 1))
    pub values: Vec<f32>,
    pub style: u32,
    /// only shown on this page (−1 = always)
    pub page: i32,
    /// > 0 = `page` is one digit: (page / stride) % modulo
    pub page_modulo: i32,
    pub page_stride: i32,
    /// display: which graph
    pub display: Option<&'static str>,
    /// discrete values: number of steps over 0..1
    pub steps: i32,
    pub when_param: Option<&'static str>,
    pub when_min: f32,
    pub when_max: f32,
    pub when2_param: Option<&'static str>,
    pub when2_min: f32,
    pub when2_max: f32,
    pub when3_param: Option<&'static str>,
    pub when3_min: f32,
    pub when3_max: f32,
    /// shown dimmed while this parameter is within [idleMin, idleMax) (1 included)
    pub idle_param: Option<&'static str>,
    pub idle_min: f32,
    pub idle_max: f32,
    pub idle2_param: Option<&'static str>,
    pub idle2_min: f32,
    pub idle2_max: f32,
    /// ≥ 0: one of the editor's band colours
    pub colour: i32,
    /// radio: options in a grid of this many columns (0 = one column)
    pub columns: i32,
    /// display "xy": the parameter on the vertical axis
    pub param2: Option<&'static str>,
}

impl Default for LayoutItem {
    fn default() -> Self {
        Self {
            type_: Item::Label,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            param: None,
            label: None,
            options: None,
            values: Vec::new(),
            style: 0,
            page: -1,
            page_modulo: 0,
            page_stride: 1,
            display: None,
            steps: 0,
            when_param: None,
            when_min: 0.0,
            when_max: 1.0,
            when2_param: None,
            when2_min: 0.0,
            when2_max: 1.0,
            when3_param: None,
            when3_min: 0.0,
            when3_max: 1.0,
            idle_param: None,
            idle_min: 0.0,
            idle_max: 1.0,
            idle2_param: None,
            idle2_min: 0.0,
            idle2_max: 1.0,
            colour: -1,
            columns: 0,
            param2: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Layout {
    /// the FL Studio plugin it follows ("" = a generated layout)
    pub fl: &'static str,
    pub width: i32,
    pub height: i32,
    pub items: Vec<LayoutItem>,
    /// page names when the plugin has pages (tabs with PAGE_TABS)
    pub pages: Vec<&'static str>,
    /// on / off parameters FL keeps in a menu
    pub menu_switches: Vec<&'static str>,
    /// parameters edited from another control's menu
    pub edited_elsewhere: Vec<&'static str>,
}

/// A state-backed control's raw range and default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateParam {
    pub name: &'static str,
    pub minimum: i32,
    pub maximum: i32,
    pub default: i32,
}

/// Minimal view of `Effects.h` `EffectParams`: a slot's 192 values, all 0..1.
/// The full type lives with the DSP crate.
pub type EffectParams = [f32; 192];

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

pub fn option_labels(item: &LayoutItem) -> Vec<String> {
    let Some(options) = item.options else {
        return Vec::new();
    };
    options.split('|').map(str::to_string).collect()
}

pub fn option_value(item: &LayoutItem, option: i32) -> f32 {
    if option >= 0 && (option as usize) < item.values.len() {
        return item.values[option as usize];
    }
    let count = option_labels(item).len() as i32;
    if count > 1 { option as f32 / (count - 1) as f32 } else { 0.0 }
}

pub fn option_at(item: &LayoutItem, value: f32) -> i32 {
    let count = option_labels(item).len() as i32;
    let mut best = 0;
    let mut distance = 2.0f32;
    for option in 0..count {
        let d = (option_value(item, option) - value).abs();
        if d < distance {
            distance = d;
            best = option;
        }
    }
    best
}

pub fn is_value_control(type_: Item) -> bool {
    !matches!(type_, Item::Section | Item::Label | Item::Display)
}

fn displayed_value(
    kind: EffectKind,
    param: Option<&str>,
    params: &EffectParams,
    state: Option<&[u8]>,
) -> f32 {
    let Some(param) = param else {
        return 0.0;
    };
    let index = param_index(kind, param);
    if state_index(kind, index) >= 0 {
        match state {
            Some(bytes) => state_value01(kind, index, bytes),
            None => 0.0,
        }
    } else if index >= 0 && (index as usize) < params.len() {
        params[index as usize]
    } else {
        0.0
    }
}

fn in_range(value: f32, lo: f32, hi: f32) -> bool {
    // [lo, hi), the top end included at 1
    value >= lo && (value < hi || hi >= 1.0)
}

/// Is the item shown on `page` with these parameter values?
pub fn is_shown(
    kind: EffectKind,
    item: &LayoutItem,
    page: i32,
    params: &EffectParams,
    state: Option<&[u8]>,
) -> bool {
    if item.page >= 0 {
        let shown = if item.page_modulo > 0 {
            (page / item.page_stride.max(1)) % item.page_modulo
        } else {
            page
        };
        if shown != item.page {
            return false;
        }
    }
    let check = |param: Option<&str>, lo: f32, hi: f32| {
        param.is_none() || in_range(displayed_value(kind, param, params, state), lo, hi)
    };
    check(item.when_param, item.when_min, item.when_max)
        && check(item.when2_param, item.when2_min, item.when2_max)
        && check(item.when3_param, item.when3_min, item.when3_max)
}

/// The control has no effect with the current settings: drawn dimmed.
pub fn is_idle(kind: EffectKind, item: &LayoutItem, params: &EffectParams) -> bool {
    let check = |param: Option<&str>, lo: f32, hi: f32| {
        let Some(param) = param else {
            return false;
        };
        let index = param_index(kind, param);
        let value = if index >= 0 && (index as usize) < params.len() {
            params[index as usize]
        } else {
            0.0
        };
        in_range(value, lo, hi)
    };
    check(item.idle_param, item.idle_min, item.idle_max)
        || check(item.idle2_param, item.idle2_min, item.idle2_max)
}

/// The display graphs that take the mouse in the plugin window.
pub fn display_takes_mouse(display: &str) -> bool {
    const IDS: [&str; 23] = [
        "eq", "xy", "sgamount", "sgpresets", "prismbands", "emberbands", "tunekeys",
        "tuneautokey", "pitchring", "waveshaper", "tssenvelope", "tsssend0", "tsssend1",
        "maxcurve", "equosend", "lpcurve", "cvcurve", "vxcurve", "vxmapsel", "pitchport",
        "maxbands", "maxspeed", "vocbands",
    ];
    IDS.contains(&display)
}

// ---------------------------------------------------------------------------
// Parameter names
// ---------------------------------------------------------------------------

const HIDDEN_RIDGE_PARAM: i32 = 92; // mixsuite::ridge::h32
const HIDDEN_RIDGE_NAME: &str = "32C voicing";

pub fn uses_state_params(kind: EffectKind) -> bool {
    state_param_table(kind).is_some()
}

/// The state-control table of a kind, empty when the C++ has no state parameters.
pub(crate) fn state_table(kind: EffectKind) -> &'static [StateParam] {
    state_param_table(kind).unwrap_or(&[])
}

pub fn param_count(kind: EffectKind) -> i32 {
    effect_param_names(kind).len() as i32
        + state_param_table(kind).map_or(0, |table| table.len()) as i32
}

/// The state control of parameter `param`, −1 = a plain parameter.
pub fn state_index(kind: EffectKind, param: i32) -> i32 {
    let plain = effect_param_names(kind).len() as i32;
    match state_param_table(kind) {
        Some(table) if param >= plain && param < plain + table.len() as i32 => param - plain,
        _ => -1,
    }
}

pub fn param_name(kind: EffectKind, index: i32) -> &'static str {
    if kind == EffectKind::RidgeStrip && index == HIDDEN_RIDGE_PARAM {
        return HIDDEN_RIDGE_NAME;
    }
    if index < 0 || index >= param_count(kind) {
        return "";
    }
    let state = state_index(kind, index);
    if state >= 0 {
        return state_param_table(kind).unwrap()[state as usize].name;
    }
    effect_param_names(kind)[index as usize]
}

pub fn param_index(kind: EffectKind, name: &str) -> i32 {
    if name.is_empty() {
        return -1;
    }
    let params = effect_param_names(kind);
    for (index, param) in params.iter().enumerate() {
        if *param == name {
            return index as i32;
        }
    }
    if let Some(table) = state_param_table(kind) {
        if let Some(index) = table.iter().position(|param| param.name == name) {
            return params.len() as i32 + index as i32;
        }
    }
    if kind == EffectKind::RidgeStrip && name == HIDDEN_RIDGE_NAME {
        return HIDDEN_RIDGE_PARAM;
    }
    -1
}

/// A state control's value over its raw range (0…1) in a slot state.
pub fn state_value01(kind: EffectKind, param: i32, state: &[u8]) -> f32 {
    let index = state_index(kind, param);
    if index < 0 {
        return 0.0;
    }
    let info = state_param_table(kind).unwrap()[index as usize];
    let raw = state_get(kind, state, index as usize).unwrap_or(info.default);
    let raw = raw.clamp(info.minimum, info.maximum);
    if info.maximum > info.minimum {
        (raw - info.minimum) as f32 / (info.maximum - info.minimum) as f32
    } else {
        0.0
    }
}

/// The raw value of a 0…1 position.
pub fn state_raw(kind: EffectKind, param: i32, value01: f32) -> i32 {
    let index = state_index(kind, param);
    if index < 0 {
        return 0;
    }
    let info = state_param_table(kind).unwrap()[index as usize];
    info.minimum
        + (value01.clamp(0.0, 1.0) * (info.maximum - info.minimum) as f32).round() as i32
}

// ---------------------------------------------------------------------------
// State bytes
// ---------------------------------------------------------------------------

fn i32_at(data: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

const DBANK_BANKS: usize = 8;
const DBANK_PER_BANK: usize = 27;
const DBANK_CONTROLS: usize = 16;
const DBANK_STATE_CONTROLS: usize = 133;
const DBANK_AUTOMATABLE: usize = 131;

fn dbank_control_of(index: usize) -> Option<usize> {
    if index >= DBANK_PER_BANK * DBANK_BANKS {
        return None;
    }
    let bank = index / DBANK_PER_BANK;
    let k = index % DBANK_PER_BANK;
    (k < DBANK_CONTROLS).then_some(4 + 16 * bank + k)
}

/// Reads a state control from a slot state.
fn state_get(kind: EffectKind, state: &[u8], index: usize) -> Option<i32> {
    if kind == EffectKind::FruityDelayBank {
        return delay_bank_get(state, index);
    }
    state::state_get(kind, state, index)
}

fn delay_bank_get(state: &[u8], index: usize) -> Option<i32> {
    let table = state_param_table(EffectKind::FruityDelayBank)?;
    if state.is_empty() {
        return Some(table[index].default);
    }
    if state.len() < 4 + 4 * DBANK_STATE_CONTROLS + 32 * DBANK_BANKS {
        return None;
    }
    let version = i32_at(state, 0);
    if !(15..=16).contains(&version) {
        return None;
    }
    let mut controls = [0i32; DBANK_STATE_CONTROLS];
    for (index, control) in controls.iter_mut().enumerate() {
        *control = i32_at(state, 4 + 4 * index);
    }
    if version < 16 {
        // Version 15 stored the bank times in units ten times longer.
        for bank in 0..DBANK_BANKS {
            controls[16 * bank + 12] *= 10;
        }
    }
    if let Some(control) = dbank_control_of(index) {
        return Some(if control < DBANK_AUTOMATABLE {
            controls[control]
        } else {
            0
        });
    }
    let n = table.len();
    if index == n - 2 {
        return Some(controls[131]);
    }
    if index == n - 1 {
        return Some(controls[132].clamp(0, 2));
    }
    let bank = index / DBANK_PER_BANK;
    let option = index % DBANK_PER_BANK - DBANK_CONTROLS;
    let base = 4 + 4 * DBANK_STATE_CONTROLS + 32 * bank;
    let value = match option {
        0 => i32_at(state, base).clamp(0, 7),
        1 => i32_at(state, base + 4).clamp(0, 2),
        2 => i32_at(state, base + 8).clamp(0, 7),
        3 => i32_at(state, base + 12).clamp(0, 2),
        4 => i32::from(state[base + 16] != 0),
        5 => i32_at(state, base + 17).clamp(0, 3),
        6 => i32_at(state, base + 21),
        7 => i32_at(state, base + 25),
        8 => i32::from(state[base + 29] != 0),
        9 => i32::from(state[base + 30] != 0),
        _ => i32::from(state[base + 31] != 0),
    };
    Some(value)
}

// ---------------------------------------------------------------------------
// Layouts
// ---------------------------------------------------------------------------

static GENERATED_ONLY: AtomicBool = AtomicBool::new(false);

/// Screenshots of the "before" state only: every editor shows its generated page.
pub fn show_generated_layouts_only(on: bool) {
    GENERATED_ONLY.store(on, Ordering::Relaxed);
}

fn generated(kind: EffectKind) -> Layout {
    let names = effect_param_names(kind);
    let count = names.len();
    let columns = if count <= 4 {
        count.max(1)
    } else if count <= 12 {
        6
    } else {
        8
    };
    let rows = count.div_ceil(columns);
    const CELL_W: f32 = 74.0;
    const CELL_H: f32 = 84.0;
    let mut layout = Layout {
        fl: "",
        width: (columns as f32 * CELL_W + 12.0) as i32,
        height: 60.0f32.max(rows as f32 * CELL_H + 12.0) as i32,
        ..Default::default()
    };
    if count > 0 {
        layout.items.push(LayoutItem {
            type_: Item::Section,
            x: 4.0,
            y: 4.0,
            w: layout.width as f32 - 8.0,
            h: layout.height as f32 - 8.0,
            style: BOXED,
            ..Default::default()
        });
    }
    for (index, name) in names.iter().copied().enumerate() {
        let cx = 6.0 + CELL_W * ((index % columns) as f32 + 0.5);
        let cy = 6.0 + CELL_H * (index / columns) as f32 + 26.0;
        layout.items.push(LayoutItem {
            type_: Item::Knob,
            x: cx - 18.0,
            y: cy - 18.0,
            w: 36.0,
            h: (cy + 30.0 + 6.0) - (cy - 18.0),
            param: Some(name),
            label: Some(name),
            style: SHOW_VALUE,
            ..Default::default()
        });
    }
    if count == 0 {
        layout.items.push(LayoutItem {
            type_: Item::Display,
            x: 6.0,
            y: 6.0,
            w: layout.width as f32 - 12.0,
            h: layout.height as f32 - 12.0,
            display: Some("name"),
            ..Default::default()
        });
    }
    layout
}

/// The editor layout of an effect: FL's arrangement where studied, otherwise a
/// generated grid of knobs so every native effect gets a window.
pub fn layout_for(kind: EffectKind) -> Layout {
    if GENERATED_ONLY.load(Ordering::Relaxed) {
        return generated(kind);
    }
    effect_layout(kind).unwrap_or_else(|| generated(kind))
}

pub fn has_fl_layout(kind: EffectKind) -> bool {
    !layout_for(kind).fl.is_empty()
}

/// The kinds that have an FL arrangement.
pub fn fl_layout_kinds() -> &'static [EffectKind] {
    fl_layout_kinds_data()
}

/// LYNX's own effects with a designed panel.
pub fn own_layout_kinds() -> &'static [EffectKind] {
    own_layout_kinds_data()
}

/// Generators: FL's arrangement of the channel's plugin page.
pub fn instrument_layout(kind: InstrumentKind) -> Option<Layout> {
    instrument_layout_data(kind)
}

pub fn instrument_layout_kinds() -> &'static [InstrumentKind] {
    instrument_layout_kinds_data()
}

pub fn synth_group_layout(kind: InstrumentKind) -> Option<Layout> {
    if synth_group_layout_kinds_data().contains(&kind) {
        instrument_layout_data(kind)
    } else {
        None
    }
}

pub fn synth_group_layout_kinds() -> &'static [InstrumentKind] {
    synth_group_layout_kinds_data()
}

/// Transistor Bass on a channel imported from a .flm.
pub fn transistor_bass_flm_layout() -> Layout {
    transistor_bass_flm_layout_data()
}

/// Soundgoodizer slots: its own page.
pub fn soundgoodizer_layout() -> Layout {
    soundgoodizer_layout_data()
}

include!("pluginlayout_data.rs");
