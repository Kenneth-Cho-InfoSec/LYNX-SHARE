//! The LYNX Model part of `src/core/GeneratorPresets.cpp`: the user's own
//! presets of the generator, as the small text file `.lynxpreset`.
//!
//! Float values are written as their exact bits (eight hex digits), so a save
//! and a load give back the identical state, as the C++ does.

use lynx_core::song::{ChannelDef, InstrumentKind};

use crate::banks;
use crate::catalog;

pub const EXTENSION: &str = ".lynxpreset";
pub const HEADER: &str = "LYNX generator preset 1";

/// `lynx::genpresets::Preset`.
#[derive(Clone, Debug)]
pub struct Preset {
    pub name: String,
    pub kind: InstrumentKind,
    pub sound: ChannelDef,
}

/// `lynx::genpresets::kindId`: the generator's id in the file.
pub fn kind_id(kind: InstrumentKind) -> String {
    if kind == InstrumentKind::LynxModel { "lynxmodel".to_owned() } else { String::new() }
}

/// `lynx::genpresets::kindFromId`.
pub fn kind_from_id(id: &str) -> Option<InstrumentKind> {
    if id == "lynxmodel" { Some(InstrumentKind::LynxModel) } else { None }
}

/// `lynx::genpresets::engineName`.
pub fn engine_name(kind: InstrumentKind) -> String {
    match catalog::instrument_engine(kind) {
        Some(e) => e.name.to_owned(),
        None => kind_id(kind),
    }
}

/// `lynx::genpresets::canSave`: whether the channel window has a preset box.
pub fn can_save(kind: InstrumentKind) -> bool {
    banks::has_bank(kind)
}

fn escape(s: &str) -> String {
    let mut out = String::new();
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

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != '\\' || i + 1 >= bytes.len() {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        i += 1;
        out.push(match bytes[i] {
            'n' => '\n',
            'r' => '\r',
            c => c,
        });
        i += 1;
    }
    out
}

fn float_token(v: f32) -> String {
    format!("{:08x}", v.to_bits())
}

fn parse_float_token(t: &str) -> Option<f32> {
    if t.len() != 8 {
        return None;
    }
    u32::from_str_radix(t, 16).ok().map(f32::from_bits)
}

fn float_list(v: &[f32]) -> String {
    v.iter().map(|&x| float_token(x)).collect::<Vec<_>>().join(" ")
}

fn read_floats(value: &str) -> Option<Vec<f32>> {
    value.split_whitespace().map(parse_float_token).collect()
}

fn looks_like_preset(text: &str) -> bool {
    text.strip_prefix(HEADER)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\n') || rest.starts_with('\r'))
}

/// `lynx::genpresets::toText`: the file text of a preset of `channel`'s generator.
pub fn to_text(name: &str, channel: &ChannelDef) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');
    let mut line = |key: &str, value: &str| {
        out.push_str(key);
        out.push_str(": ");
        out.push_str(value);
        out.push('\n');
    };
    line("name", &escape(name));
    line("generator", &kind_id(channel.instrument));
    line("engine", &escape(&engine_name(channel.instrument)));
    if !channel.model_params.is_empty() {
        line("modelParams", &float_list(&channel.model_params));
    }
    out
}

/// `lynx::genpresets::fromText`.
pub fn from_text(text: &str) -> Option<Preset> {
    if !looks_like_preset(text) {
        return None;
    }
    let mut p = Preset { name: String::new(), kind: InstrumentKind::Synth, sound: ChannelDef::default() };
    let mut have_kind = false;
    for row in text.lines().skip(1) {
        let Some((key, value)) = row.split_once(": ") else { continue };
        match key {
            "name" => p.name = unescape(value),
            "generator" => {
                let kind = kind_from_id(value.trim())?;
                p.kind = kind;
                have_kind = true;
            }
            "modelParams" => p.sound.model_params = read_floats(value)?,
            _ => {}
        }
    }
    if !have_kind {
        return None;
    }
    p.sound.instrument = p.kind;
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lynx_model as lm;

    #[test]
    fn round_trip_escapes_special_chars_and_rejects_malformed() {
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::LynxModel;
        c.model_params = lm::preset(lm::model::MARIMBA);

        let name = "Soft\\Mallet\nLine2\rEnd";
        let text = to_text(name, &c);
        let parsed = from_text(&text).expect("valid preset");
        assert_eq!(parsed.name, name);
        assert_eq!(parsed.kind, InstrumentKind::LynxModel);
        assert_eq!(parsed.sound.model_params, c.model_params);

        assert!(from_text("not a preset").is_none());
        assert!(from_text(&format!("{HEADER}\nname: x\n")).is_none());
        assert!(from_text(&format!("{HEADER}\ngenerator: unknown\n")).is_none());
        assert!(from_text(&format!("{HEADER}\ngenerator: lynxmodel\nmodelParams: bad\n")).is_none());
    }
}
