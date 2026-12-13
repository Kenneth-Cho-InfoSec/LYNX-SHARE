//! The designed plugin page's geometry and conditions: FL's arrangement of a generator's page from
//! `lynx-pluginmodel`'s `pluginlayout`, and the state-backed controls' values.
//!
//! Port of the layout part of `ModelPanel` in `src/ui/ChannelSettings.cpp` (`layoutTop`, `layoutFactor`,
//! `layoutRect`, `itemFor`, `conditionHolds`, `optionCell`, `tabCell`, `pageCount`) on top of
//! `core/PluginLayout.{h,cpp}` and `core/StateParams.cpp` as ported in `lynx-pluginmodel`.

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::mixer::EffectKind;
use lynx_pluginmodel::pluginlayout::{self as plug, Item, Layout, LayoutItem};

use crate::geom::RectF;

/// FL's size × 1.25.
pub const LAYOUT_SCALE: f32 = 1.25;

/// The page's layout for a generator, when FL has an arrangement for it.
pub fn instrument_layout(kind: InstrumentKind) -> Option<Layout> {
    plug::instrument_layout(kind)
}

/// The page's top: the art starts at 8, under the sample button / missing-files band at 34.
pub fn layout_top(sample_button_visible: bool, engine_files_missing: bool) -> i32 {
    if sample_button_visible || engine_files_missing { 34 } else { 8 }
}

/// The factor the layout's coordinates are drawn at (never below 0.4).
pub fn layout_factor(layout: &Layout, width: i32, height: i32, top: i32) -> f32 {
    let fx = (width - 16) as f32 / layout.width as f32;
    let fy = (height - top - 8) as f32 / layout.height as f32;
    fx.min(fy).max(0.4)
}

/// An item's place on the page.
pub fn layout_rect(item: &LayoutItem, factor: f32, top: i32) -> RectF {
    RectF::new(8.0 + item.x * factor, top as f32 + item.y * factor, item.w * factor, item.h * factor)
}

/// The item a named parameter is drawn by: its knob / fader first, else another control (a pad may share
/// the parameter), never a display.
pub fn item_for<'a>(layout: &'a Layout, name: &str) -> Option<&'a LayoutItem> {
    let mut any = None;
    for item in &layout.items {
        if item.param != Some(name) {
            continue;
        }
        if matches!(item.type_, Item::Knob | Item::VSlider) {
            return Some(item);
        }
        if any.is_none() && item.type_ != Item::Display {
            any = Some(item);
        }
    }
    any
}

/// The items shown only while another control is within a range: whether `item` shows on `page`, given
/// the normalised (0…1) value of a parameter.
pub fn condition_holds(item: &LayoutItem, page: i32, value_of: impl Fn(&str) -> Option<f32>) -> bool {
    let holds = |param: Option<&str>, lo: f32, hi: f32| {
        let Some(param) = param else { return true };
        let Some(v) = value_of(param) else { return true };
        v >= lo && (v < hi || (hi >= 1.0 && v <= hi))
    };
    (item.page < 0 || item.page == page)
        && holds(item.when_param, item.when_min, item.when_max)
        && holds(item.when2_param, item.when2_min, item.when2_max)
        && holds(item.when3_param, item.when3_min, item.when3_max)
}

/// The layout's page count.
pub fn page_count(layout: &Layout) -> i32 {
    layout.pages.len() as i32
}

/// A radio's option cell (grids fill row by row).
pub fn option_cell(item: &LayoutItem, o: i32, count: i32, factor: f32, top: i32) -> RectF {
    let r = layout_rect(item, factor, top);
    let columns = item.columns.max(1);
    let rows = (count + columns - 1) / columns;
    let w = r.w / columns as f32;
    let h = r.h / rows.max(1) as f32;
    RectF::new(r.x + w * (o % columns) as f32, r.y + h * (o / columns) as f32, w, h)
}

/// A tabs item's segment `o` of `count` (left to right).
pub fn tab_cell(item: &LayoutItem, o: i32, count: i32, factor: f32, top: i32) -> RectF {
    let r = layout_rect(item, factor, top);
    let w = r.w / count.max(1) as f32;
    RectF::new(r.x + w * o as f32, r.y, w, r.h)
}

/// A knob's value over its range, as the layout's conditions read it.
pub fn normalised(value: f64, minimum: f64, maximum: f64) -> f32 {
    let range = maximum - minimum;
    if range > 0.0 { ((value - minimum) / range) as f32 } else { 0.0 }
}

/// The page-tab items of a layout (the tabs that switch the layout's pages).
pub fn page_tab_items(layout: &Layout) -> Vec<usize> {
    layout
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.type_ == Item::Tabs && item.style & plug::PAGE_TABS != 0)
        .map(|(i, _)| i)
        .collect()
}

/// Every parameter a layout names, once, in layout order.
pub fn layout_params(layout: &Layout) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for item in &layout.items {
        if let Some(p) = item.param {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// The knobs a layout draws (`Item::Knob` / `VSlider` / `HSlider`), with their parameter names.
pub fn layout_knobs(layout: &Layout) -> Vec<(&'static str, Item)> {
    layout
        .items
        .iter()
        .filter(|item| item.param.is_some() && matches!(item.type_, Item::Knob | Item::VSlider | Item::HSlider))
        .map(|item| (item.param.unwrap(), item.type_))
        .collect()
}

// ---- State-backed parameters (core/StateParams.cpp through lynx-pluginmodel) ---------------------------------

/// A state control's range and default, read through the public layout queries: the parameter's index
/// in the kind's table, its name, and its value on an empty (default) state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateControl {
    pub index: i32,
    pub name: &'static str,
    pub value01: f32,
    pub raw: i32,
}

/// The state controls of an effect, with their default values.
pub fn state_controls(kind: EffectKind) -> Vec<StateControl> {
    if !plug::uses_state_params(kind) {
        return Vec::new();
    }
    let count = plug::param_count(kind);
    (0..count)
        .filter(|&i| plug::state_index(kind, i) >= 0)
        .map(|i| {
            let name = plug::param_name(kind, i);
            let value01 = plug::state_value01(kind, i, &[]);
            let raw = plug::state_raw(kind, i, value01);
            StateControl { index: i, name, value01, raw }
        })
        .collect()
}

/// A state control's 0…1 value in a slot state.
pub fn state_value01(kind: EffectKind, param: i32, state: &[u8]) -> f32 {
    plug::state_value01(kind, param, state)
}

/// The raw value of a 0…1 position.
pub fn state_raw(kind: EffectKind, param: i32, value01: f32) -> i32 {
    plug::state_raw(kind, param, value01)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(over: impl FnOnce(&mut LayoutItem)) -> LayoutItem {
        let mut i = LayoutItem { x: 10.0, y: 20.0, w: 80.0, h: 40.0, ..Default::default() };
        over(&mut i);
        i
    }

    fn layout(items: Vec<LayoutItem>) -> Layout {
        Layout { fl: "", width: 200, height: 100, items, pages: vec![], menu_switches: vec![], edited_elsewhere: vec![] }
    }

    #[test]
    fn top_and_factor() {
        assert_eq!(layout_top(false, false), 8);
        assert_eq!(layout_top(true, false), 34);
        assert_eq!(layout_top(false, true), 34);
        let l = Layout { width: 200, height: 100, ..layout(vec![]) };
        assert_eq!(layout_factor(&l, 216, 116, 8), 1.0); // (216 - 16) / 200
        assert_eq!(layout_factor(&l, 240, 200, 8), 1.12);
        assert_eq!(layout_factor(&l, 40, 40, 8), 0.4); // never below 0.4
    }

    #[test]
    fn rects_and_cells() {
        let i = item(|i| {
            i.columns = 2;
        });
        let r = layout_rect(&i, 2.0, 8);
        assert_eq!(r, RectF::new(28.0, 48.0, 160.0, 80.0));
        assert_eq!(option_cell(&i, 0, 4, 2.0, 8), RectF::new(28.0, 48.0, 80.0, 40.0));
        assert_eq!(option_cell(&i, 3, 4, 2.0, 8), RectF::new(108.0, 88.0, 80.0, 40.0));
        assert_eq!(tab_cell(&i, 1, 2, 2.0, 8), RectF::new(108.0, 48.0, 80.0, 80.0));
        assert!(r.contains(30.0, 50.0));
        assert!(!r.contains(200.0, 50.0));
        assert_eq!(r.centre(), (108.0, 88.0));
    }

    #[test]
    fn item_lookup_prefers_the_knob() {
        let l = layout(vec![
            item(|i| {
                i.param = Some("Cutoff");
                i.type_ = Item::Display;
            }),
            item(|i| {
                i.param = Some("Cutoff");
                i.type_ = Item::Toggle;
            }),
            item(|i| {
                i.param = Some("Cutoff");
                i.type_ = Item::Knob;
            }),
        ]);
        assert_eq!(item_for(&l, "Cutoff").unwrap().type_, Item::Knob);
        let l = layout(vec![item(|i| {
            i.param = Some("Cutoff");
            i.type_ = Item::Display;
        })]);
        assert!(item_for(&l, "Cutoff").is_none());
        assert!(item_for(&l, "Other").is_none());
    }

    #[test]
    fn conditions_read_normalised_values() {
        let values = |name: &str| match name {
            "A" => Some(0.5),
            "B" => Some(1.0),
            _ => None,
        };
        let mut i = item(|i| {
            i.when_param = Some("A");
            i.when_min = 0.2;
            i.when_max = 0.8;
        });
        assert!(condition_holds(&i, -1, values));
        i.when_min = 0.6;
        assert!(!condition_holds(&i, -1, values));
        i.when_min = 0.0;
        i.when_max = 1.0;
        i.when2_param = Some("B");
        i.when2_min = 0.0;
        i.when2_max = 1.0;
        assert!(condition_holds(&i, -1, values)); // hi >= 1 includes the end
        i.when2_max = 0.9;
        assert!(!condition_holds(&i, -1, values));
        i.when2_param = Some("Missing"); // an unknown parameter never hides
        assert!(condition_holds(&i, -1, values));
        i.page = 2;
        assert!(!condition_holds(&i, 1, values));
        assert!(condition_holds(&i, 2, values));
    }

    #[test]
    fn pages_and_params() {
        let mut a = item(|i| {
            i.type_ = Item::Tabs;
            i.style = plug::PAGE_TABS;
        });
        a.param = None;
        let l = Layout { pages: vec!["Main", "FX"], ..layout(vec![a, item(|i| {
            i.param = Some("Cutoff");
        })]) };
        assert_eq!(page_count(&l), 2);
        assert_eq!(page_tab_items(&l), vec![0]);
        assert_eq!(layout_params(&l), vec!["Cutoff"]);
        assert_eq!(layout_knobs(&l).len(), 0);
    }

    #[test]
    fn normalised_clamps_and_divides() {
        assert_eq!(normalised(5.0, 0.0, 10.0), 0.5);
        assert_eq!(normalised(20.0, 0.0, 10.0), 2.0); // no clamp, as the knob's own range holds it
        assert_eq!(normalised(3.0, 3.0, 3.0), 0.0);
    }

    #[test]
    fn instrument_layouts_come_from_pluginlayout() {
        let l = instrument_layout(InstrumentKind::Harmor).expect("Harmor has FL's arrangement");
        assert_eq!(l.fl, "Harmor");
        assert!(l.width > 0 && l.height > 0);
        assert!(!l.items.is_empty());
        assert!(instrument_layout(InstrumentKind::Plugin).is_none());
    }

    #[test]
    fn state_controls_decode_a_real_effect() {
        let controls = state_controls(EffectKind::Vocodex);
        assert!(!controls.is_empty());
        assert_eq!(controls[0].name, "Wet");
        assert_eq!(controls[0].value01, 0.5); // 1000 of 0…2000
        assert_eq!(controls[0].raw, 1000);
        assert!(state_controls(EffectKind::Eq).is_empty());
        // a value round trips through the raw range
        let wet = controls[0].index;
        assert!((state_value01(EffectKind::Vocodex, wet, &[]) - 0.5).abs() < 1e-6);
        assert_eq!(state_raw(EffectKind::Vocodex, wet, 0.25), 500);
        assert_eq!(state_raw(EffectKind::Vocodex, wet, 1.0), 2000);
    }
}
