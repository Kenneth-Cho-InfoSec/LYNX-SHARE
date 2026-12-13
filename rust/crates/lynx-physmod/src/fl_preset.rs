//! FL's `.fst` preset import for LYNX Model.
//!
//! The model-independent half lives elsewhere and is reused: `lynx-formats`
//! reads and writes FL's chunked project files (`flp::parse_project`,
//! `flp_write::write_project`), and `lynx-core-d` parses a Fruity Wrapper record
//! (`flwrapper::parse_fl_wrapper`). This module is the LYNX Model half: the
//! payload codec (exact f32 bits), reading it out of a channel preset's plugin
//! state, and mapping it to `ChannelDef::model_params` and the model's bank
//! preset.
//!
//! The C++ has no writer for a LYNX Model `.fst` (LYNX Model is not an FL
//! engine), so the payload is LYNX's own: `"LYNXMODEL1"`, a `u16` count and that
//! many little-endian f32 bit patterns. It is accepted directly, inside a
//! Fruity Wrapper record's state, or after the `"SSLF" + u32 size` prefix FL
//! presets use for non-`.fst` files.

use lynx_core::song::channel::ForeignPlugin;
use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_formats::flp::{parse_project, Channel, ChannelType, Project};
use lynx_formats::flp_write::{write_project, WriteOptions};

use crate::banks::{self, Preset};
use crate::lynx_model::{self as lm, STATE_SIZE};

/// The payload's first bytes.
pub const STATE_MAGIC: &[u8; 10] = b"LYNXMODEL1";

/// Encodes model parameters as their exact f32 bits.
pub fn encode_model_state(params: &[f32]) -> Vec<u8> {
    let n = params.len().min(u16::MAX as usize);
    let mut out = Vec::with_capacity(STATE_MAGIC.len() + 2 + 4 * n);
    out.extend_from_slice(STATE_MAGIC);
    out.extend_from_slice(&(n as u16).to_le_bytes());
    for &v in &params[..n] {
        out.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    out
}

/// Decodes a payload; None for a damaged one (bad magic, count, or length).
pub fn decode_model_state(state: &[u8]) -> Option<Vec<f32>> {
    if state.len() < STATE_MAGIC.len() + 2 || &state[..STATE_MAGIC.len()] != STATE_MAGIC {
        return None;
    }
    let count = u16::from_le_bytes([state[STATE_MAGIC.len()], state[STATE_MAGIC.len() + 1]]) as usize;
    if count == 0 || count > STATE_SIZE {
        return None;
    }
    let start = STATE_MAGIC.len() + 2;
    if state.len() != start + 4 * count {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = start + 4 * i;
        out.push(f32::from_bits(u32::from_le_bytes([state[o], state[o + 1], state[o + 2], state[o + 3]])));
    }
    Some(out)
}

/// The model parameters in a channel's plugin state: the payload itself, inside
/// a Fruity Wrapper record, or after FL's `"SSLF" + size` prefix.
pub fn model_params_from_plugin_state(state: &[u8]) -> Option<Vec<f32>> {
    if let Some(v) = decode_model_state(state) {
        return Some(v);
    }
    let mut plugin = ForeignPlugin::default();
    if lynx_core_d::flwrapper::parse_fl_wrapper(state, &mut plugin) {
        if let Some(v) = decode_model_state(&plugin.state) {
            return Some(v);
        }
    }
    if state.len() >= 8 && &state[..4] == b"SSLF" {
        let n = u32::from_le_bytes([state[4], state[5], state[6], state[7]]) as usize;
        if n <= state.len() - 8 {
            return decode_model_state(&state[8..8 + n]);
        }
    }
    None
}

/// The full parameter state: what the preset has, the defaults after it.
fn full_state(params: &[f32]) -> Vec<f32> {
    let d = lm::preset_defaults();
    let mut out = d.clone();
    for (i, v) in params.iter().take(STATE_SIZE).enumerate() {
        out[i] = *v;
    }
    out
}

/// The bank preset whose sound this state is exactly (None: not one of them).
pub fn bank_preset_for_state(params: &[f32]) -> Option<&'static Preset> {
    banks::bank_of(InstrumentKind::LynxModel)?
        .iter()
        .find(|pr| {
            let mut c = ChannelDef::default();
            c.instrument = InstrumentKind::LynxModel;
            pr.apply(&mut c);
            c.model_params == params
        })
}

/// The LYNX Model channel a `.fst` preset holds.
pub fn channel_from_fst(bytes: &[u8]) -> Option<ChannelDef> {
    let project = parse_project(bytes, true).ok()?;
    channel_from_project(&project)
}

fn channel_from_project(project: &Project) -> Option<ChannelDef> {
    let c = project.channels.first()?;
    let params = model_params_from_plugin_state(&c.plugin_state)?;
    let full = full_state(&params);
    let mut out = ChannelDef::default();
    out.instrument = InstrumentKind::LynxModel;
    out.model_params = full;
    out.name = if project.title.is_empty() {
        "LYNX Model".to_owned()
    } else {
        project.title.clone()
    };
    Some(out)
}

/// Writes a channel-preset `.fst` holding `params` (FL's project writer, the
/// same chunk layout the reader above takes).
pub fn fst_bytes(params: &[f32], name: &str) -> Vec<u8> {
    fst_bytes_with_state(&encode_model_state(params), name)
}

/// The same with an arbitrary plugin state (a Fruity Wrapper record, ...).
pub fn fst_bytes_with_state(plugin_state: &[u8], name: &str) -> Vec<u8> {
    let mut project = Project::default();
    project.title = name.to_owned();
    let mut c = Channel::default();
    c.index = 0;
    c.channel_type = ChannelType::Native;
    c.name = name.to_owned();
    c.plugin_name = "LYNX Model".to_owned();
    c.plugin_state = plugin_state.to_vec();
    c.enabled = true;
    project.channels.push(c);
    write_project(&project, &WriteOptions::default())
}
