//! Port of the LynxModel part of `src/core/ModelParams.{h,cpp}`.
//!
//! A model's parameter table is `lynx_core`'s `EngineParam` list; a `Table` reads
//! and writes a raw value in a channel's state. LYNX Model keeps its values in
//! `ChannelDef::model_params`, as the C++ does.

use std::sync::OnceLock;

use lynx_core::song::engineparams::{find_engine_param, EngineParam};
use lynx_core::song::{ChannelDef, InstrumentKind};

use crate::lynx_model;

/// `lynx::modelparams::Table`.
#[derive(Clone, Copy)]
pub struct Table {
    pub params: &'static [EngineParam],
    /// the raw value of a parameter in a channel's state (None: the state can't be read)
    pub get: fn(&ChannelDef, &EngineParam) -> Option<f32>,
    /// writes a raw value; false when the state can't be written
    pub set: fn(&mut ChannelDef, &EngineParam, f32) -> bool,
}

fn get_lynx_model(c: &ChannelDef, p: &EngineParam) -> Option<f32> {
    if c.instrument != InstrumentKind::LynxModel || p.index < 0 || p.index as usize >= lynx_model::PARAM_COUNT {
        return None;
    }
    let i = p.index as usize;
    Some(if i < c.model_params.len() {
        c.model_params[i]
    } else {
        lynx_model::defaults()[i] as f32
    })
}

fn set_lynx_model(c: &mut ChannelDef, p: &EngineParam, raw: f32) -> bool {
    if c.instrument != InstrumentKind::LynxModel || p.index < 0 || p.index as usize >= lynx_model::PARAM_COUNT {
        return false;
    }
    if c.model_params.len() < lynx_model::STATE_SIZE {
        let d = lynx_model::preset_defaults();
        let have = c.model_params.len();
        c.model_params.resize(lynx_model::STATE_SIZE, 0.0);
        c.model_params[have..].copy_from_slice(&d[have..]);
    }
    c.model_params[p.index as usize] = raw;
    true
}

/// `lynx::modelparams::lynxModelModelTable`.
pub fn lynx_model_model_table() -> Table {
    Table { params: lynx_model::engine_params(), get: get_lynx_model, set: set_lynx_model }
}

fn tables() -> &'static [Option<Table>; 1] {
    static TABLES: OnceLock<[Option<Table>; 1]> = OnceLock::new();
    TABLES.get_or_init(|| [Some(lynx_model_model_table())])
}

fn table_index(kind: InstrumentKind) -> Option<usize> {
    if kind == InstrumentKind::LynxModel { Some(0) } else { None }
}

/// `lynx::modelparams::tableOf`.
pub fn table_of(kind: InstrumentKind) -> Option<&'static Table> {
    let i = table_index(kind)?;
    tables()[i].as_ref()
}

/// `lynx::modelparams::find`.
pub fn find(kind: InstrumentKind, index: i32) -> Option<&'static EngineParam> {
    let t = table_of(kind)?;
    find_engine_param(t.params, index)
}

/// `lynx::modelparams::findByName`.
pub fn find_by_name(kind: InstrumentKind, name: &str) -> Option<&'static EngineParam> {
    table_of(kind)?.params.iter().find(|p| p.name == name)
}

/// `lynx::modelparams::rawValue`.
pub fn raw_value(channel: &ChannelDef, index: i32) -> Option<f32> {
    let t = table_of(channel.instrument)?;
    let p = find_engine_param(t.params, index)?;
    (t.get)(channel, p)
}

/// `lynx::modelparams::setRawValue`: the value is stored through the
/// parameter's normalised round trip (`p->raw (p->normalised (raw))` in the
/// C++), so it is clamped to the parameter's range and stepped parameters
/// (the Model selector) snap to their step.
pub fn set_raw_value(channel: &mut ChannelDef, index: i32, raw: f32) -> bool {
    let Some(t) = table_of(channel.instrument) else { return false };
    let Some(p) = find_engine_param(t.params, index) else { return false };
    if !raw.is_finite() {
        return false;
    }
    (t.set)(channel, p, p.raw(p.normalised(raw)))
}

/// `lynx::modelparams::value01`: 0…1 over the parameter's range.
pub fn value01(channel: &ChannelDef, index: i32) -> Option<f32> {
    let t = table_of(channel.instrument)?;
    let p = find_engine_param(t.params, index)?;
    Some(p.normalised((t.get)(channel, p)?))
}

/// `lynx::modelparams::setValue01`: a non-finite value is refused (the C++
/// checks `std::isfinite (value)`), and the raw value goes through
/// [`set_raw_value`]'s round trip, as the C++ does.
pub fn set_value01(channel: &mut ChannelDef, index: i32, value: f32) -> bool {
    let Some(p) = find(channel.instrument, index) else { return false };
    if !value.is_finite() {
        return false;
    }
    set_raw_value(channel, index, p.raw(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lynx_model as lm;

    fn channel() -> ChannelDef {
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::LynxModel;
        c.model_params = lm::preset(lm::model::MARIMBA);
        c
    }

    #[test]
    fn set_raw_value_clamps_and_snaps_like_cpp() {
        let mut c = channel();
        // Volume is -40..+6 dB: an out-of-range raw value is clamped to the range.
        assert!(set_raw_value(&mut c, lm::p::VOLUME as i32, 100.0));
        assert_eq!(raw_value(&c, lm::p::VOLUME as i32), Some(6.0));
        assert!(set_raw_value(&mut c, lm::p::VOLUME as i32, -100.0));
        assert_eq!(raw_value(&c, lm::p::VOLUME as i32), Some(-40.0));
        // Model is stepped: the stored value snaps to the nearest model.
        assert!(set_raw_value(&mut c, lm::p::MODEL as i32, 2.6));
        assert_eq!(raw_value(&c, lm::p::MODEL as i32), Some(3.0));
        assert!(set_raw_value(&mut c, lm::p::MODEL as i32, 2.4));
        assert_eq!(raw_value(&c, lm::p::MODEL as i32), Some(2.0));
        assert!(set_raw_value(&mut c, lm::p::MODEL as i32, -3.0));
        assert_eq!(raw_value(&c, lm::p::MODEL as i32), Some(0.0));
        // a non-finite raw value is refused and leaves the state alone
        let before = c.model_params.clone();
        assert!(!set_raw_value(&mut c, lm::p::VOLUME as i32, f32::NAN));
        assert!(!set_raw_value(&mut c, lm::p::VOLUME as i32, f32::INFINITY));
        assert_eq!(c.model_params, before);
    }

    #[test]
    fn set_value01_rejects_non_finite_and_round_trips() {
        let mut c = channel();
        let before = c.model_params.clone();
        assert!(!set_value01(&mut c, lm::p::HARDNESS as i32, f32::NAN));
        assert!(!set_value01(&mut c, lm::p::HARDNESS as i32, f32::INFINITY));
        assert!(!set_value01(&mut c, lm::p::HARDNESS as i32, f32::NEG_INFINITY));
        assert_eq!(c.model_params, before);
        // 0.5 of the Model range is raw 2.5, which the stepped round trip snaps to 3
        assert!(set_value01(&mut c, lm::p::MODEL as i32, 0.5));
        assert_eq!(raw_value(&c, lm::p::MODEL as i32), Some(3.0));
        // out-of-range normalised values clamp through EngineParam::raw
        assert!(set_value01(&mut c, lm::p::HARDNESS as i32, 2.0));
        assert_eq!(raw_value(&c, lm::p::HARDNESS as i32), Some(1.0));
        assert!(set_value01(&mut c, lm::p::HARDNESS as i32, -1.0));
        assert_eq!(raw_value(&c, lm::p::HARDNESS as i32), Some(0.0));
        // an unknown index is refused by both entry points
        assert!(!set_raw_value(&mut c, lm::PARAM_COUNT as i32, 0.0));
        assert!(!set_value01(&mut c, -1, 0.0));
        assert_eq!(raw_value(&c, lm::PARAM_COUNT as i32), None);
        assert_eq!(value01(&c, -1), None);
    }
}
