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

/// `lynx::modelparams::setRawValue`.
pub fn set_raw_value(channel: &mut ChannelDef, index: i32, raw: f32) -> bool {
    let Some(t) = table_of(channel.instrument) else { return false };
    let Some(p) = find_engine_param(t.params, index) else { return false };
    if !raw.is_finite() {
        return false;
    }
    (t.set)(channel, p, raw)
}

/// `lynx::modelparams::value01`: 0…1 over the parameter's range.
pub fn value01(channel: &ChannelDef, index: i32) -> Option<f32> {
    let t = table_of(channel.instrument)?;
    let p = find_engine_param(t.params, index)?;
    Some(p.normalised((t.get)(channel, p)?))
}

/// `lynx::modelparams::setValue01`.
pub fn set_value01(channel: &mut ChannelDef, index: i32, value: f32) -> bool {
    let Some(t) = table_of(channel.instrument) else { return false };
    let Some(p) = find_engine_param(t.params, index) else { return false };
    let raw = p.raw(value);
    (t.set)(channel, p, raw)
}
