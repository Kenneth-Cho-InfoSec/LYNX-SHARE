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

/// Parameters with a panel control but no entry in the effect's parameter list
/// (`Effects.cpp` `kHiddenWithControl`): the C++ stored them in the fixed
/// `EffectParams` array past the named parameters.
const HIDDEN_PARAMS: &[(EffectKind, i32, &str)] = &[(EffectKind::RidgeStrip, HIDDEN_RIDGE_PARAM, HIDDEN_RIDGE_NAME)];

/// The index of a hidden parameter (`Effects.h` `hiddenEffectParamIndex`),
/// −1 = none. It can be at or past [`param_count`]: the C++ array is fixed.
pub fn hidden_param_index(kind: EffectKind, name: &str) -> i32 {
    HIDDEN_PARAMS
        .iter()
        .find(|&&(hidden_kind, _, hidden_name)| hidden_kind == kind && hidden_name == name)
        .map_or(-1, |&(_, index, _)| index)
}

/// The name of a hidden parameter at `index`, `None` = none.
pub fn hidden_param_name(kind: EffectKind, index: i32) -> Option<&'static str> {
    HIDDEN_PARAMS
        .iter()
        .find(|&&(hidden_kind, hidden_index, _)| hidden_kind == kind && hidden_index == index)
        .map(|&(_, _, name)| name)
}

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
    if let Some(name) = hidden_param_name(kind, index) {
        return name;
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
    hidden_param_index(kind, name)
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

/// A state control's value as the editor shows it (`StateParams.cpp`
/// `Table::text`). `None` when `param` is not a state control, or the kind's
/// text is not ported here.
pub fn state_text(kind: EffectKind, param: i32, raw: i32) -> Option<String> {
    state_text_in_state(kind, param, &[], raw)
}

/// [`state_text`] with the slot state the C++ `Table::text` uses as context
/// (a tempo-synced time, a filter type). Only Fruity Delay Bank needs it.
pub fn state_text_in_state(kind: EffectKind, param: i32, state: &[u8], raw: i32) -> Option<String> {
    let index = state_index(kind, param);
    if index < 0 {
        return None;
    }
    if kind == EffectKind::FruityDelayBank {
        return delay_bank_text(state, index as usize, raw);
    }
    state::state_text(kind, index as usize, raw)
}

/// A state control written back into a slot state (`StateParams.cpp`
/// `Table::with`), clamped to the control's range. `None` when `param` is not a
/// state control. Fruity Delay Bank's write side is `delay_bank_with` below.
pub fn state_with(kind: EffectKind, param: i32, state: &[u8], raw: i32) -> Option<Vec<u8>> {
    let index = state_index(kind, param);
    if index < 0 {
        return None;
    }
    if kind == EffectKind::FruityDelayBank {
        return delay_bank_with(state, index as usize, raw);
    }
    state::state_with(kind, state, index as usize, raw)
}

/// A state control's raw value read from a slot state (`StateParams.cpp`
/// `Table::get`). `None` when `param` is not a state control, or the state does
/// not parse as this effect's state.
pub fn state_read(kind: EffectKind, param: i32, state: &[u8]) -> Option<i32> {
    let index = state_index(kind, param);
    if index < 0 {
        return None;
    }
    state_get(kind, state, index as usize)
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

/// `StateParams.cpp` `bankControl`: bank `bank`'s (0…7) control name, e.g.
/// `bank_control(0, "Time")` = `"B1 Time"`.
pub fn bank_control(bank: i32, control: &str) -> String {
    format!("B{} {control}", bank + 1)
}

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

/// One bank's options (`fldbank::BankOptions`), as FL's state stores them.
#[derive(Clone, Copy)]
struct DbankOptions {
    filter_type: [i32; 2],
    filter_order: [i32; 2],
    filter_after: bool,
    mode: i32,
    steps: i32,
    amount: i32,
    enabled: bool,
    tap_before_feedback: bool,
    sync: bool,
}

impl Default for DbankOptions {
    fn default() -> Self {
        Self {
            filter_type: [0; 2],
            filter_order: [0; 2],
            filter_after: false,
            mode: 1,
            steps: 0,
            amount: 0,
            enabled: false,
            tap_before_feedback: false,
            sync: true,
        }
    }
}

impl DbankOptions {
    fn option(self, index: usize) -> i32 {
        match index {
            0 => self.filter_type[0],
            1 => self.filter_order[0],
            2 => self.filter_type[1],
            3 => self.filter_order[1],
            4 => i32::from(self.filter_after),
            5 => self.mode,
            6 => self.steps,
            7 => self.amount,
            8 => i32::from(self.enabled),
            9 => i32::from(self.tap_before_feedback),
            _ => i32::from(self.sync),
        }
    }

    fn set_option(&mut self, index: usize, value: i32) {
        match index {
            0 => self.filter_type[0] = value,
            1 => self.filter_order[0] = value,
            2 => self.filter_type[1] = value,
            3 => self.filter_order[1] = value,
            4 => self.filter_after = value != 0,
            5 => self.mode = value,
            6 => self.steps = value,
            7 => self.amount = value,
            8 => self.enabled = value != 0,
            9 => self.tap_before_feedback = value != 0,
            _ => self.sync = value != 0,
        }
    }
}

type DbankState = ([i32; DBANK_STATE_CONTROLS], [DbankOptions; DBANK_BANKS]);

/// `fldbank::defaultState`: a new FL instance.
fn delay_bank_default() -> DbankState {
    let mut controls = [0i32; DBANK_STATE_CONTROLS];
    controls[0..4].fill(128);
    for bank in 0..DBANK_BANKS {
        let base = 16 * bank;
        let values = [0, 128, 33145, 17500, 0, 0, 64, 0, 1440, 0, 33145, 17500, 0, 0, 128, 0];
        for (k, value) in values.into_iter().enumerate() {
            if base + 4 + k < DBANK_STATE_CONTROLS {
                controls[base + 4 + k] = value;
            }
        }
    }
    controls[131] = -1;
    controls[132] = 0;
    let mut options = [DbankOptions::default(); DBANK_BANKS];
    options[0].enabled = true;
    (controls, options)
}

/// `fldbank::parse`: FL's saved state (version 15 or 16). An empty state is a
/// new instance's default state.
fn delay_bank_parse(state: &[u8]) -> Option<DbankState> {
    if state.is_empty() {
        return Some(delay_bank_default());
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
    let mut options = [DbankOptions::default(); DBANK_BANKS];
    for (bank, option) in options.iter_mut().enumerate() {
        let base = 4 + 4 * DBANK_STATE_CONTROLS + 32 * bank;
        option.filter_type[0] = i32_at(state, base).clamp(0, 7);
        option.filter_order[0] = i32_at(state, base + 4).clamp(0, 2);
        option.filter_type[1] = i32_at(state, base + 8).clamp(0, 7);
        option.filter_order[1] = i32_at(state, base + 12).clamp(0, 2);
        option.filter_after = state[base + 16] != 0;
        option.mode = i32_at(state, base + 17).clamp(0, 3);
        option.steps = i32_at(state, base + 21);
        option.amount = i32_at(state, base + 25);
        option.enabled = state[base + 29] != 0;
        option.tap_before_feedback = state[base + 30] != 0;
        option.sync = state[base + 31] != 0;
    }
    if version < 16 {
        // Version 15 stored the bank times in units ten times longer.
        for bank in 0..DBANK_BANKS {
            controls[16 * bank + 12] *= 10;
        }
    }
    controls[132] = controls[132].clamp(0, 2);
    Some((controls, options))
}

/// `fldbank::serialise`: the version 16 layout.
fn delay_bank_serialise((controls, options): &DbankState) -> Vec<u8> {
    let mut out = vec![0u8; 4 + 4 * DBANK_STATE_CONTROLS + 32 * DBANK_BANKS];
    macro_rules! put {
        ($offset:expr, $value:expr) => {
            out[$offset..$offset + 4].copy_from_slice(&($value as i32).to_le_bytes());
        };
    }
    put!(0, 16i32);
    for (index, control) in controls.iter().enumerate() {
        put!(4 + 4 * index, *control);
    }
    for (bank, option) in options.iter().enumerate() {
        let base = 4 + 4 * DBANK_STATE_CONTROLS + 32 * bank;
        put!(base, option.filter_type[0]);
        put!(base + 4, option.filter_order[0]);
        put!(base + 8, option.filter_type[1]);
        put!(base + 12, option.filter_order[1]);
        out[base + 16] = u8::from(option.filter_after);
        put!(base + 17, option.mode);
        put!(base + 21, option.steps);
        put!(base + 25, option.amount);
        out[base + 29] = u8::from(option.enabled);
        out[base + 30] = u8::from(option.tap_before_feedback);
        out[base + 31] = u8::from(option.sync);
    }
    out
}

fn delay_bank_get(state: &[u8], index: usize) -> Option<i32> {
    let table = state_param_table(EffectKind::FruityDelayBank)?;
    let (controls, options) = delay_bank_parse(state)?;
    if let Some(control) = dbank_control_of(index) {
        return Some(if control < DBANK_AUTOMATABLE { controls[control] } else { 0 });
    }
    let n = table.len();
    if index == n - 2 {
        return Some(controls[131]);
    }
    if index == n - 1 {
        return Some(controls[132]);
    }
    Some(options[index / DBANK_PER_BANK].option(index % DBANK_PER_BANK - DBANK_CONTROLS))
}

fn delay_bank_with(state: &[u8], index: usize, raw: i32) -> Option<Vec<u8>> {
    let table = state_param_table(EffectKind::FruityDelayBank)?;
    let param = table.get(index)?;
    let Some((mut controls, mut options)) = delay_bank_parse(state) else {
        return Some(state.to_vec());
    };
    let raw = raw.clamp(param.minimum, param.maximum);
    if let Some(control) = dbank_control_of(index) {
        if control >= DBANK_AUTOMATABLE {
            return Some(state.to_vec());
        }
        controls[control] = raw;
    } else if index == table.len() - 2 {
        controls[131] = raw;
    } else if index == table.len() - 1 {
        controls[132] = raw;
    } else {
        options[index / DBANK_PER_BANK].set_option(index % DBANK_PER_BANK - DBANK_CONTROLS, raw);
    }
    Some(delay_bank_serialise(&(controls, options)))
}

fn delay_bank_pan_text(raw: i32) -> String {
    if raw == 0 {
        return "Centered".to_string();
    }
    format!("{}% {}", (raw.abs() as f64 * 100.0 / 128.0).round() as i32, if raw < 0 { "left" } else { "right" })
}

/// FL's volume law: 1 at the unit position, else (11^x − 1)/10.
fn delay_bank_volume_law(x: f32) -> f32 {
    if x == 1.0 {
        1.0
    } else {
        ((((x * 2.39789534f32) as f64).exp() - 1.0) * 0.1f32 as f64) as f32
    }
}

fn delay_bank_volume(raw: i32) -> f32 {
    delay_bank_volume_law(raw as f32 * 0.0078125)
}

fn delay_bank_signed_volume(raw: i32) -> f32 {
    let x = raw as f32 * 0.0078125;
    let magnitude = delay_bank_volume_law(x.abs());
    let sign = if x == 0.0 { 0.0 } else { x.signum() };
    magnitude * sign
}

fn delay_bank_db_text(gain: f32) -> String {
    if gain == 0.0 {
        "-inf dB".to_string()
    } else {
        let mut text = format!("{:.1} dB", 20.0 * (gain.abs() as f64).log10());
        if gain < 0.0 {
            text.push_str(" (inv.)");
        }
        text
    }
}

fn delay_bank_control_text(options: &DbankOptions, control: usize, raw: i32) -> String {
    match control {
        0 | 5 | 13 => delay_bank_pan_text(raw),
        1 | 14 | 15 => delay_bank_db_text(delay_bank_signed_volume(raw)),
        2 | 10 => {
            let type_ = options.filter_type[usize::from(control == 10)];
            let c = raw as f64 / 65536.0;
            let f = ((c * 1501.0f64.ln()).exp() - 1.0)
                * if type_ == 1 { 0.00066466664 } else { 0.00039993334 };
            let value = (f.min(if type_ == 4 { 0.6001 } else { 1.0001 }) + if type_ == 1 { 0.003 } else { 0.0001 }) * 44100.0;
            format!("{value:.0} Hz")
        }
        3 | 11 => format!("{}%", (raw as f64 * 100.0 / 65536.0).round() as i32),
        4 | 12 => {
            let a = ((raw as f64 / 128.0) * (10.0f64 / 9.0).ln()).exp() - 1.0; let a = a * 8.1 + 0.1;
            format!("{:+.1} dB", 40.0 * a.log10())
        }
        6 | 7 => format!("{}%", (raw as f64 * 100.0 / 128.0).round() as i32),
        8 => {
            if options.sync {
                format!("{:.2} steps", raw as f64 / 480.0)
            } else {
                format!("{:.1} ms", raw as f64 * 1000.0 / 3840.0)
            }
        }
        9 => {
            if raw == 0 {
                "0 ms".to_string()
            } else {
                let ms = ((raw.abs() as f64 / 512.0 * 1001.0f64.ln()).exp() - 1.0) * 50.0 / 100.0;
                format!("{ms:.2} ms {}", if raw < 0 { "left" } else { "right" })
            }
        }
        _ => format!("{raw}"),
    }
}

fn delay_bank_text(state: &[u8], index: usize, raw: i32) -> Option<String> {
    let table = state_param_table(EffectKind::FruityDelayBank)?;
    if index >= table.len() {
        return None;
    }
    let (_controls, options) = delay_bank_parse(state).unwrap_or_else(delay_bank_default);
    if let Some(control) = dbank_control_of(index) {
        if control >= DBANK_AUTOMATABLE {
            return Some(String::new());
        }
        if control < 4 {
            // `globalText`: the four master controls.
            let raw = raw.clamp(0, 128);
            if control == 3 {
                return Some(format!("{}%", (raw as f64 * 100.0 / 128.0).round() as i32));
            }
            let gain = delay_bank_volume(raw);
            return Some(if gain <= 0.0 {
                "-inf dB".to_string()
            } else {
                format!("{:.1} dB", 20.0 * (gain as f64).log10())
            });
        }
        let bank = (control - 4) >> 4;
        let k = control - 4 - 16 * bank;
        return Some(delay_bank_control_text(&options[bank], k, raw));
    }
    let n = table.len();
    if index == n - 2 {
        return Some(if raw < 0 { "None".to_string() } else { format!("Bank {:.0}", raw as f64 + 1.0) });
    }
    if index == n - 1 {
        return Some(if raw == 0 { "Off".to_string() } else { format!("{:.0}x", (1 << raw) as f64) });
    }
    let option = index % DBANK_PER_BANK - DBANK_CONTROLS;
    Some(match option {
        0 | 2 => ["Off", "Low pass", "Band pass", "Notch", "High pass", "Low shelf", "Peaking", "High shelf"]
            [raw.clamp(0, 7) as usize]
            .to_string(),
        1 | 3 => format!("{:.0}", raw as f64 + 1.0) + if raw == 0 { " section" } else { " sections" },
        5 => ["Off", "Normal", "Inverted", "Ping-pong"][raw.clamp(0, 3) as usize].to_string(),
        6 => if raw == 0 { "Off".to_string() } else { format!("{raw:.0}") },
        7 => format!("{:+.0}%", raw as f64 * 100.0 / 128.0),
        _ => if raw != 0 { "On" } else { "Off" }.to_string(),
    })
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
    // PluginLayoutSynths.cpp's switch serves Harmor too ("listed with the first
    // designed pages in instrumentLayoutKinds"), even though
    // synthGroupLayoutKinds() does not list it; the kinds list alone is not
    // the switch.
    if kind == InstrumentKind::Harmor || synth_group_layout_kinds_data().contains(&kind) {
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
