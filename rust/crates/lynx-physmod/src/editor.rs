//! The pure-logic parts of the LYNX Model editor (`src/ui/LynxModelEditor.cpp`):
//! the channel state a page reads and writes (`Page::value` / `model` / `set` /
//! `setModel`), the struck-bar geometry (`BarView::uOf` / `xOfPosition` /
//! `positionAtX`, and the `lynxmodelui::strikeX` / `positionAtX` wrappers), the
//! model row's segment hit test, a knob's normalised position and default, and
//! the models' captions, material tints and bar heights. The JUCE drawing and
//! the engine's undo/automation plumbing stay with the UI port; what is here
//! is everything that decides values and positions.

use lynx_core::song::{ChannelDef, InstrumentKind};

use crate::lynx_model::{self as lm, Table};

/// `modelCaption`: the model's name (the editor's TR_NOOP strings are these names).
pub fn model_caption(model: i32) -> &'static str {
    lm::model_name(model)
}

/// `material`: the model's own tint (the bar's material in the view). The C++
/// falls back to the theme's `textSecondary` for an unknown model; that is
/// theme-dependent, so an unknown model is `None` here and the caller applies
/// its theme colour.
pub fn material_tint(model: i32) -> Option<u32> {
    Some(match model {
        lm::model::MARIMBA => 0xffb0_703f,      // rosewood
        lm::model::XYLOPHONE => 0xffc5_8d52,    // padauk
        lm::model::VIBRAPHONE => 0xffb8_bec8,   // aluminium
        lm::model::GLOCKENSPIEL => 0xffd6_dbe3, // steel
        lm::model::TUBULAR_BELLS => 0xffd9_b25f, // brass
        lm::model::KALIMBA => 0xffc9_ccd2,      // spring steel
        _ => return None,
    })
}

/// `BarView::barArea`'s height per model (the C++ takes the clamped page model).
pub fn bar_height(model: i32) -> f32 {
    match model.clamp(0, lm::MODEL_COUNT as i32 - 1) {
        lm::model::TUBULAR_BELLS => 22.0,
        lm::model::KALIMBA => 12.0,
        lm::model::GLOCKENSPIEL => 18.0,
        _ => 26.0,
    }
}

/// `ModelRow::segment` hit test: the row is `modelCount` equal segments; the
/// segment containing `x` (its left edge included, its right edge excluded,
/// as in a JUCE rectangle `contains`), or `None` outside the row.
pub fn segment_for_x(x: f32, width: f32) -> Option<usize> {
    let w = width / lm::MODEL_COUNT as f32;
    if w <= 0.0 {
        return None;
    }
    for m in 0..lm::MODEL_COUNT {
        let left = w * m as f32;
        if x >= left && x < left + w {
            return Some(m);
        }
    }
    None
}

// --- the page's channel state (Page::value / model / set / setModel) --------
// (without the automation display and undo plumbing, which are the engine's)

fn ensure_state(c: &mut ChannelDef) {
    if c.model_params.len() < lm::STATE_SIZE {
        let d = lm::preset_defaults();
        let have = c.model_params.len();
        c.model_params.resize(lm::STATE_SIZE, 0.0);
        c.model_params[have..].copy_from_slice(&d[have..]);
    }
}

/// `Page::value` without an automation override: the channel's stored value,
/// or the marimba default when the channel is absent, is not a LYNX Model
/// channel, or holds no value at `index`.
pub fn page_value(channel: Option<&ChannelDef>, index: usize) -> f64 {
    if let Some(c) = channel {
        if c.instrument == InstrumentKind::LynxModel && index < c.model_params.len() {
            return c.model_params[index] as f64;
        }
    }
    if index < lm::STATE_SIZE {
        lm::defaults()[index]
    } else {
        0.0
    }
}

/// `Page::model`: the channel's model parameter, rounded and clamped.
pub fn page_model(channel: Option<&ChannelDef>) -> i32 {
    let v = page_value(channel, lm::p::MODEL);
    (v.round() as i32).clamp(0, lm::MODEL_COUNT as i32 - 1)
}

/// `Page::set`'s edit: writes one value into a LYNX Model channel, first
/// filling a short state with the defaults (the tail the channel lacks).
/// Returns false (and changes nothing) for another instrument or index.
pub fn set_value(channel: &mut ChannelDef, index: usize, v: f64) -> bool {
    if channel.instrument != InstrumentKind::LynxModel || index >= lm::STATE_SIZE {
        return false;
    }
    ensure_state(channel);
    channel.model_params[index] = v as f32;
    true
}

/// `Page::setModel`'s edit: a new model takes its own starting values for the
/// strike point and release (the knobs the tables define); the rest stays as
/// the user set it. As in the C++, `m` itself is stored verbatim (the model
/// row only ever passes 0…5); the preset's position/release are the clamped
/// model's.
pub fn set_model(channel: &mut ChannelDef, m: i32) -> bool {
    if channel.instrument != InstrumentKind::LynxModel {
        return false;
    }
    let preset = lm::preset_values(m);
    ensure_state(channel);
    channel.model_params[lm::p::MODEL] = m as f32;
    channel.model_params[lm::p::POSITION] = preset[lm::p::POSITION] as f32;
    channel.model_params[lm::p::RELEASE] = preset[lm::p::RELEASE] as f32;
    true
}

// --- the struck bar (BarView) ------------------------------------------------

/// `BarView::uOf`: u (0…1 along the bar / tube / tine) of a position.
pub fn u_of(t: &Table, position: f64) -> f64 {
    t.pos_u0 as f64 + (t.pos_u1 as f64 - t.pos_u0 as f64) * position.clamp(0.0, 1.0)
}

/// `BarView::xOfPosition`: the x of `position` in a bar spanning
/// `bar_x..bar_x + bar_width`.
pub fn x_of_position(t: &Table, position: f64, bar_x: f32, bar_width: f32) -> i32 {
    (bar_x as f64 + bar_width as f64 * u_of(t, position)).round() as i32
}

/// `BarView::positionAtX`: the position at bar-local x. A free-free bar is
/// symmetric: either half moves the strike point (the C++ mirrors the left
/// half when the table's strike range starts at or after the middle).
pub fn position_at_x(t: &Table, x: i32, bar_x: f32, bar_width: f32) -> f64 {
    let mut u = (x as f32 - bar_x) / bar_width.max(1.0);
    if t.beam == 0 && t.pos_u0 >= 0.45 && u < 0.5 {
        u = 1.0 - u;
    }
    ((u as f64 - t.pos_u0 as f64) / (t.pos_u1 as f64 - t.pos_u0 as f64)).clamp(0.0, 1.0)
}

/// `lynxmodelui::strikeX`: `xOfPosition` offset by the bar component's x.
pub fn strike_x(component_x: i32, t: &Table, position: f64, bar_x: f32, bar_width: f32) -> i32 {
    component_x + x_of_position(t, position, bar_x, bar_width)
}

/// `lynxmodelui::positionAtX` for a bar component at `component_x`.
pub fn position_at_global_x(
    component_x: i32,
    t: &Table,
    x: i32,
    bar_x: f32,
    bar_width: f32,
) -> f64 {
    position_at_x(t, x - component_x, bar_x, bar_width)
}

// --- knobs --------------------------------------------------------------------

/// `Knob::position` for a raw value.
pub fn knob_position(index: usize, raw_value: f32) -> Option<f32> {
    lm::engine_params().get(index).map(|p| p.normalised(raw_value))
}

/// `Knob::setPosition`: the raw value for a normalised position (clamped to
/// 0…1 first, as the C++ clamps before `param().raw`).
pub fn knob_raw(index: usize, position: f64) -> Option<f32> {
    lm::engine_params()
        .get(index)
        .map(|p| p.raw(position.clamp(0.0, 1.0) as f32))
}

/// `Knob::spec`'s default value: the current model's own starting value for
/// the knob, normalised (a reset click / double click goes here).
pub fn knob_default(index: usize, model: i32) -> Option<f32> {
    let p = lm::engine_params().get(index)?;
    Some(p.normalised(lm::preset_values(model)[index] as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel() -> ChannelDef {
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::LynxModel;
        c.model_params = lm::preset(lm::model::MARIMBA);
        c
    }

    fn table(beam: i32, pos_u0: f32, pos_u1: f32) -> Table {
        Table { beam, pos_u0, pos_u1, ..Table::default() }
    }

    #[test]
    fn captions_tints_and_bar_heights() {
        assert_eq!(model_caption(lm::model::TUBULAR_BELLS), "Tubular Bells");
        assert_eq!(model_caption(-2), "Marimba");
        assert_eq!(model_caption(99), "Kalimba");
        assert_eq!(material_tint(lm::model::MARIMBA), Some(0xffb0703f));
        assert_eq!(material_tint(lm::model::KALIMBA), Some(0xffc9ccd2));
        assert_eq!(material_tint(-1), None);
        assert_eq!(material_tint(6), None);
        assert_eq!(bar_height(lm::model::TUBULAR_BELLS), 22.0);
        assert_eq!(bar_height(lm::model::KALIMBA), 12.0);
        assert_eq!(bar_height(lm::model::GLOCKENSPIEL), 18.0);
        assert_eq!(bar_height(lm::model::MARIMBA), 26.0);
        assert_eq!(bar_height(99), 12.0); // clamped to the kalimba, like page.model()
    }

    #[test]
    fn model_row_segments() {
        let width = 468.0; // the editor's model row width: six segments of 78
        assert_eq!(segment_for_x(0.0, width), Some(0));
        assert_eq!(segment_for_x(77.9, width), Some(0));
        assert_eq!(segment_for_x(78.0, width), Some(1));
        assert_eq!(segment_for_x(467.9, width), Some(5));
        assert_eq!(segment_for_x(468.0, width), None);
        assert_eq!(segment_for_x(-1.0, width), None);
        assert_eq!(segment_for_x(10.0, 0.0), None);
    }

    #[test]
    fn page_state_reads_and_writes() {
        let mut c = channel();
        c.model_params[lm::p::HARDNESS] = 0.73;
        assert_eq!(page_value(Some(&c), lm::p::HARDNESS), 0.73f32 as f64);
        // an index past the stored state falls back to the marimba default
        c.model_params.truncate(1);
        assert_eq!(page_value(Some(&c), lm::p::HARDNESS), lm::defaults()[lm::p::HARDNESS]);
        // a channel of another instrument reads the defaults
        let mut other = ChannelDef::default();
        other.model_params = vec![9.0];
        assert_eq!(page_value(Some(&other), 0), lm::defaults()[0]);
        assert_eq!(page_value(None, 0), lm::defaults()[0]);
        // the model, rounded and clamped
        assert_eq!(page_model(Some(&c)), 0);
        c.model_params = lm::preset(lm::model::VIBRAPHONE);
        c.model_params[lm::p::MODEL] = 4.6;
        assert_eq!(page_model(Some(&c)), 5);
        c.model_params[lm::p::MODEL] = 9.0;
        assert_eq!(page_model(Some(&c)), 5);
        c.model_params[lm::p::MODEL] = -2.0;
        assert_eq!(page_model(Some(&c)), 0);
        // writes refuse another instrument and leave it alone
        assert!(!set_value(&mut other, 0, 1.0));
        assert_eq!(other.model_params, vec![9.0]);
        assert!(!set_model(&mut other, 1));
        // a short state is filled with the defaults before a write lands
        let mut short = ChannelDef::default();
        short.instrument = InstrumentKind::LynxModel;
        short.model_params = vec![2.0, 0.11];
        assert!(set_value(&mut short, lm::p::HARDNESS, 0.9));
        assert_eq!(short.model_params.len(), lm::STATE_SIZE);
        assert_eq!(short.model_params[lm::p::MODEL], 2.0);
        assert_eq!(short.model_params[lm::p::HARDNESS], 0.9);
        assert_eq!(short.model_params[lm::p::POSITION], lm::defaults()[lm::p::POSITION] as f32);
    }

    #[test]
    fn set_model_keeps_the_users_other_knobs() {
        let mut c = channel();
        c.model_params[lm::p::HARDNESS] = 0.25;
        c.model_params[lm::p::VOLUME] = -3.0;
        assert!(set_model(&mut c, lm::model::VIBRAPHONE));
        let vib = lm::preset_values(lm::model::VIBRAPHONE);
        assert_eq!(c.model_params[lm::p::MODEL], 1.0);
        assert_eq!(c.model_params[lm::p::POSITION], vib[lm::p::POSITION] as f32);
        assert_eq!(c.model_params[lm::p::RELEASE], vib[lm::p::RELEASE] as f32);
        assert_eq!(c.model_params[lm::p::HARDNESS], 0.25);
        assert_eq!(c.model_params[lm::p::VOLUME], -3.0);
        // switching back restores the marimba's release (ring on) and position
        assert!(set_model(&mut c, lm::model::MARIMBA));
        let mar = lm::preset_values(lm::model::MARIMBA);
        assert_eq!(c.model_params[lm::p::POSITION], mar[lm::p::POSITION] as f32);
        assert_eq!(c.model_params[lm::p::RELEASE], 1.0);
    }

    #[test]
    fn bar_geometry_and_the_symmetric_half() {
        // a free-free bar whose strike range starts at the middle
        let t = table(0, 0.5, 0.95);
        assert!((u_of(&t, 0.0) - t.pos_u0 as f64).abs() < 1e-12);
        assert!((u_of(&t, 1.0) - t.pos_u1 as f64).abs() < 1e-12);
        assert!((u_of(&t, 4.0) - t.pos_u1 as f64).abs() < 1e-12); // clamped
        assert_eq!(x_of_position(&t, 0.0, 24.0, 712.0), 24 + 356);
        // clicking the left half mirrors to the right half (u = 0.25 -> 0.75)
        let p = position_at_x(&t, 24 + 178, 24.0, 712.0);
        assert!((p - 0.25f64 / 0.45).abs() < 1e-6, "position {p}");
        // the right half is read directly: u = 0.75 -> the same position
        let p2 = position_at_x(&t, 24 + 534, 24.0, 712.0);
        assert!((p2 - p).abs() < 1e-6);
        // outside the bar clamps to the ends of the strike range
        assert_eq!(position_at_x(&t, 24 + 712, 24.0, 712.0), 1.0);
        // a tine (beam 1) does not mirror: its left edge is position 0 (clamped)
        let tine = table(1, 0.02, 0.35);
        assert_eq!(position_at_x(&tine, 24, 24.0, 712.0), 0.0);
        assert!((position_at_x(&tine, 24 + 356, 24.0, 712.0) - 1.0).abs() < 1e-9);
        // the component wrappers offset by the component's x
        assert_eq!(strike_x(12, &t, 0.0, 24.0, 712.0), 12 + 24 + 356);
        assert!((position_at_global_x(12, &t, 12 + 24 + 534, 24.0, 712.0) - p).abs() < 1e-6);
        // round trip on the right half comes back (to the pixel's rounding)
        let x = x_of_position(&t, 0.4, 24.0, 712.0);
        assert!((position_at_x(&t, x, 24.0, 712.0) - 0.4).abs() < 0.01);
    }

    #[test]
    fn knob_positions_and_defaults() {
        // the vibraphone's release default is 0.35 raw over 0..1
        assert_eq!(knob_default(lm::p::RELEASE, lm::model::VIBRAPHONE), Some(0.35));
        assert_eq!(knob_default(lm::p::RELEASE, lm::model::MARIMBA), Some(1.0));
        // the position default is the table's own reference strike point
        let pos_ref = lm::built_in_table(lm::model::MARIMBA).pos_ref;
        assert!((knob_default(lm::p::POSITION, lm::model::MARIMBA).unwrap() - pos_ref).abs() < 1e-6);
        assert_eq!(knob_position(lm::p::VOLUME, -40.0), Some(0.0));
        assert_eq!(knob_position(lm::p::VOLUME, 6.0), Some(1.0));
        assert_eq!(knob_position(lm::p::VOLUME, 100.0), Some(1.0)); // clamped by normalised
        assert_eq!(knob_raw(lm::p::TONE, -2.0), Some(-1.0)); // clamped before raw
        assert_eq!(knob_raw(lm::p::TONE, 2.0), Some(1.0));
        assert_eq!(knob_position(99, 0.0), None);
        assert_eq!(knob_raw(99, 0.0), None);
        assert_eq!(knob_default(99, 0), None);
    }
}
