//! Remote plugin and effect operations: target addressing, hosted/native parameter
//! description, guarded parameter staging and effect loading/removal.
//! Port of `RemotePluginControl.cpp`.
//!
//! Boundaries: `PluginHost` is JUCE's plugin host (known plugins, running/staged
//! instances, preload/discard), `NativeEffects` is the native effect parameter model and
//! `MixerHost` is the Mixer's slot operations. The request parsing, validation, commit
//! fences and parameter verification are here.

use std::collections::BTreeSet;

use lynx_core::song::channel::{InstrumentKind, PluginRef};
use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core::song::song::Song;

use crate::json::Json;
use crate::remote_control::{object, ControlHost};
use crate::remote_error::RemoteError;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParameterInfo {
    pub index: usize,
    pub parameter_id: String,
    pub name: String,
    pub value: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub default_value: Option<f64>,
    pub display_value: String,
    pub label: String,
    pub read_only: bool,
    pub automatable: bool,
    pub num_steps: i32,
    pub native_minimum: Option<f64>,
    pub native_maximum: Option<f64>,
    pub native_value: Option<f64>,
}

/// A live or staged plugin instance.
pub trait HostedPlugin {
    fn parameter_count(&self) -> usize;
    fn parameter(&self, index: usize) -> Option<ParameterInfo>;
    fn set_parameter(&mut self, index: usize, value: f32);
    fn crashed(&self) -> bool;
    fn capture_state(&self) -> Option<String>;
    /// Process one bounded silent buffer so a controller's staged edits reach the component.
    fn flush_staged(&mut self, bpm: f64);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectDescription {
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    pub format: String,
    pub instrument: bool,
}

/// The plugin host boundary (JUCE's `PluginHost` / `KnownPluginList`).
pub trait PluginHost {
    fn known_plugins(&self) -> Vec<EffectDescription>;
    fn running_instrument(&mut self, channel: i32) -> Option<Box<dyn HostedPlugin>>;
    fn running_effect(&mut self, mixer: i32, effect: i32) -> Option<Box<dyn HostedPlugin>>;
    fn stage_instrument(&mut self, reference: &PluginRef, rate: f64) -> Result<Box<dyn HostedPlugin>, String>;
    fn stage_effect(&mut self, reference: &PluginRef, rate: f64) -> Result<Box<dyn HostedPlugin>, String>;
    fn preload_checked(
        &mut self,
        reference: &PluginRef,
        rate: f64,
        verify: &mut dyn FnMut(&mut dyn HostedPlugin) -> Result<(), String>,
    ) -> Result<(), String>;
    fn discard_preloaded(&mut self, reference: &PluginRef, rate: f64);
    fn sample_rate(&self) -> f64;
}

/// The native effect parameter model (`plugui` + `stateparams`).
pub trait NativeEffects {
    fn kinds(&self) -> Vec<i32>;
    fn name(&self, kind: i32) -> String;
    fn param_count(&self, kind: i32) -> usize;
    fn param_name(&self, kind: i32, index: usize) -> String;
    fn state_index(&self, kind: i32, index: usize) -> Option<usize>;
    fn state_value(&self, kind: i32, index: usize, state: &[u8]) -> Option<f32>;
    fn state_raw(&self, kind: i32, index: usize, value: f32) -> f32;
    fn state_with(&self, kind: i32, state: &[u8], index: usize, raw: f32) -> Option<Vec<u8>>;
    fn format_param(&self, kind: i32, index: usize, value: f32, bpm: f64, params: &[f32]) -> String;
    fn default_value(&self, kind: i32, index: usize) -> f32;
    fn make_slot(&self, kind: i32) -> EffectSlot;
}

/// The Mixer's effect-slot operations, applied to a staged Song.
pub trait MixerHost {
    fn effect_rows(&self, song: &Song, mixer: i32) -> Vec<i32>;
    fn insert_effect_at_row(&self, song: &mut Song, mixer: i32, fx: EffectSlot, row: i32) -> i32;
    fn move_effect_slot(&self, song: &mut Song, mixer: i32, from: i32, to: i32);
    fn link_added_sidechain(&self, song: &mut Song, mixer: i32, at: i32);
    fn remove_effect_keep_rows(&self, song: &mut Song, mixer: i32, effect: i32);
}

pub trait PluginEngine: ControlHost + PluginHost + NativeEffects + MixerHost {}

impl<T: ControlHost + PluginHost + NativeEffects + MixerHost> PluginEngine for T {}

pub fn is_remote_plugin_operation(operation: &str) -> bool {
    matches!(
        operation,
        "plugin.inspect" | "plugin.parameters_set" | "effect.catalog" | "effect.load" | "effect.remove"
    )
}

fn invalid<T>(message: impl Into<String>) -> Result<T, RemoteError> {
    Err(RemoteError::invalid(message))
}

fn fields(args: &Json, allowed: &[&str]) -> Result<(), RemoteError> {
    let Some(values) = args.as_object() else {
        return invalid("Expected an object");
    };
    for (name, _) in values {
        if !allowed.contains(&name.as_str()) {
            return invalid(format!("Unknown field: {name}"));
        }
    }
    Ok(())
}

fn number(args: &Json, key: &str, low: f64, high: f64) -> Result<f64, RemoteError> {
    let Some(value) = args.get(key).and_then(Json::as_f64) else {
        return invalid(format!("{key} must be numeric"));
    };
    if !value.is_finite() || value < low || value > high {
        return invalid(format!("{key} is out of range"));
    }
    Ok(value)
}

fn index(args: &Json, key: &str, count: usize) -> Result<usize, RemoteError> {
    if count == 0 {
        return invalid(format!("{key} refers to an empty collection"));
    }
    let n = number(args, key, 0.0, count as f64 - 1.0)?;
    if n.floor() != n {
        return invalid(format!("{key} must be an integer"));
    }
    Ok(n as usize)
}

fn paging(args: &Json, key: &str, fallback: i64, low: i64, high: i64) -> Result<i64, RemoteError> {
    if args.get(key).is_none() {
        return Ok(fallback);
    }
    let n = number(args, key, low as f64, high as f64)?;
    if n.floor() != n {
        return invalid(format!("{key} must be an integer"));
    }
    Ok(n as i64)
}

fn check_cancelled(cancelled: &dyn Fn() -> bool) -> Result<(), RemoteError> {
    if cancelled() {
        return invalid("Plugin operation cancelled before committing changes");
    }
    Ok(())
}

fn check_commit<H: PluginEngine>(host: &H, args: &Json, cancelled: &dyn Fn() -> bool) -> Result<(), RemoteError> {
    check_cancelled(cancelled)?;
    let revision = args.get("expectedRevision").and_then(Json::as_f64);
    if args.get("expectedProjectId").and_then(Json::as_str) != Some(host.song().project_id.as_str())
        || !revision.is_some_and(|r| r >= 0.0 && r.fract() == 0.0 && r as u64 == host.song_stamp())
    {
        return invalid("The project changed while preparing the plugin; inspect it again");
    }
    if host.playing() || host.is_recording() {
        return invalid("Stop playback and recording before editing plugins");
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub instrument: bool,
    pub channel: i32,
    pub mixer: i32,
    pub effect: i32,
}

impl Target {
    fn value(&self) -> Json {
        if self.instrument {
            object([("kind", Json::String("instrument".into())), ("channelIndex", Json::Number(self.channel as f64))])
        } else {
            object([
                ("kind", Json::String("effect".into())),
                ("mixerIndex", Json::Number(self.mixer as f64)),
                ("effectIndex", Json::Number(self.effect as f64)),
            ])
        }
    }
}

fn target(song: &Song, value: &Json) -> Result<Target, RemoteError> {
    let Some(kind) = value.get("kind").and_then(Json::as_str) else {
        return invalid("target.kind must be instrument or effect");
    };
    let mut result = Target::default();
    if kind == "instrument" {
        fields(value, &["kind", "channelIndex"])?;
        result.instrument = true;
        result.channel = index(value, "channelIndex", song.channels.size())? as i32;
        if song.channels[result.channel as usize].instrument != InstrumentKind::Plugin {
            return invalid("This instrument is native; this endpoint controls hosted instruments and mixer effects");
        }
    } else if kind == "effect" {
        fields(value, &["kind", "mixerIndex", "effectIndex"])?;
        result.mixer = index(value, "mixerIndex", song.mixer.size())? as i32;
        result.effect = index(value, "effectIndex", song.mixer[result.mixer as usize].effects.size())? as i32;
    } else {
        return invalid("target.kind must be instrument or effect");
    }
    Ok(result)
}

fn plugin_ref(song: &Song, target: Target) -> &PluginRef {
    if target.instrument {
        &song.channels[target.channel as usize].plugin
    } else {
        &song.mixer[target.mixer as usize].effects[target.effect as usize].plugin
    }
}

fn plugin_ref_mut(song: &mut Song, target: Target) -> &mut PluginRef {
    if target.instrument {
        &mut song.channels.edit()[target.channel as usize].plugin
    } else {
        &mut song.mixer.edit()[target.mixer as usize].effects.edit()[target.effect as usize].plugin
    }
}

fn hosted(song: &Song, target: Target) -> bool {
    target.instrument || song.mixer[target.mixer as usize].effects[target.effect as usize].kind == EffectKind::Plugin
}

fn running<H: PluginHost>(host: &mut H, target: Target) -> Result<Box<dyn HostedPlugin>, RemoteError> {
    let plugin = if target.instrument {
        host.running_instrument(target.channel)
    } else {
        host.running_effect(target.mixer, target.effect)
    };
    match plugin {
        Some(plugin) if !plugin.crashed() => Ok(plugin),
        _ => invalid("The hosted plugin is unavailable or has crashed"),
    }
}

fn staging<H: PluginHost>(host: &mut H, target: Target, reference: &PluginRef) -> Result<Box<dyn HostedPlugin>, RemoteError> {
    let rate = host.sample_rate();
    let result = if target.instrument {
        host.stage_instrument(reference, rate)
    } else {
        host.stage_effect(reference, rate)
    };
    match result {
        Ok(plugin) if !plugin.crashed() => Ok(plugin),
        Ok(_) => invalid("Cannot stage plugin changes: the plugin crashed"),
        Err(error) => invalid(format!("Cannot stage plugin changes: {}", error.chars().take(512).collect::<String>())),
    }
}

fn hosted_parameter(parameter: ParameterInfo) -> Json {
    let mut result = object([
        ("index", Json::Number(parameter.index as f64)),
        ("parameterId", Json::String(parameter.parameter_id)),
        ("name", Json::String(parameter.name)),
        ("value", Json::Number(parameter.value)),
        ("minimum", Json::Number(parameter.minimum)),
        ("maximum", Json::Number(parameter.maximum)),
        ("defaultValue", parameter.default_value.map(Json::Number).unwrap_or(Json::Null)),
        ("displayValue", Json::String(parameter.display_value)),
        ("label", Json::String(parameter.label)),
        ("readOnly", Json::Bool(parameter.read_only)),
        ("automatable", Json::Bool(parameter.automatable)),
        ("numSteps", Json::Number(parameter.num_steps as f64)),
    ]);
    if let Some(value) = parameter.native_minimum {
        result.set("nativeMinimum", Json::Number(value));
    }
    if let Some(value) = parameter.native_maximum {
        result.set("nativeMaximum", Json::Number(value));
    }
    if let Some(value) = parameter.native_value {
        result.set("nativeValue", Json::Number(value));
    }
    result
}

fn native_value<H: NativeEffects>(host: &H, slot: &EffectSlot, parameter: usize) -> f32 {
    let kind = slot.kind as i32;
    if host.state_index(kind, parameter).is_some() {
        host.state_value(kind, parameter, slot.state.vec()).unwrap_or(0.0)
    } else {
        *slot.params.get(parameter).unwrap_or(&0.0)
    }
}

fn native_parameter<H: NativeEffects>(host: &H, slot: &EffectSlot, i: usize, bpm: f64) -> Json {
    let kind = slot.kind as i32;
    let state_index = host.state_index(kind, i);
    let value = native_value(host, slot, i);
    let mut result = object([
        ("index", Json::Number(i as f64)),
        ("parameterId", Json::String(format!("native:{i}"))),
        ("name", Json::String(host.param_name(kind, i))),
        ("value", Json::Number(value as f64)),
        ("minimum", Json::Number(0.0)),
        ("maximum", Json::Number(1.0)),
        ("readOnly", Json::Bool(false)),
        ("label", Json::String(String::new())),
    ]);
    let display = if let Some(state_index) = state_index {
        let raw = host.state_value(kind, state_index, slot.state.vec()).unwrap_or(0.0);
        result.set("nativeMinimum", Json::Number(0.0));
        result.set("nativeMaximum", Json::Number(1.0));
        result.set("nativeValue", Json::Number(raw as f64));
        format!("{raw}")
    } else {
        result.set("defaultValue", Json::Number(host.default_value(kind, i) as f64));
        host.format_param(kind, i, value, bpm, &slot.params)
    };
    result.set("displayValue", Json::String(display));
    result
}

fn describe<H: PluginEngine>(
    host: &mut H,
    target: Target,
    with_parameters: bool,
    offset: usize,
    limit: usize,
) -> Result<Json, RemoteError> {
    let mut result = object([
        ("target", target.value()),
        ("valueScale", Json::String("normalized 0..1; displayValue and label give native units".into())),
    ]);
    let mut parameters = Vec::new();
    let count;
    if hosted(host.song(), target) {
        let reference = plugin_ref(host.song(), target).clone();
        result.set("name", Json::String(reference.name.clone()));
        result.set("pluginId", Json::String(reference.id.clone()));
        result.set("type", Json::String("hosted".into()));
        match running(host, target) {
            Ok(plugin) => {
                count = plugin.parameter_count();
                if with_parameters {
                    for i in offset..count.min(offset.saturating_add(limit)) {
                        if let Some(parameter) = plugin.parameter(i) {
                            parameters.push(hosted_parameter(parameter));
                        }
                    }
                }
                result.set("available", Json::Bool(true));
            }
            Err(error) => {
                if with_parameters {
                    return Err(error);
                }
                result.set("available", Json::Bool(false));
                count = 0;
            }
        }
    } else {
        let slot = host.song().mixer[target.mixer as usize].effects[target.effect as usize].clone();
        let kind = slot.kind as i32;
        result.set("name", Json::String(host.name(kind)));
        result.set("pluginId", Json::String(format!("native:{kind}")));
        result.set("type", Json::String("native".into()));
        result.set("available", Json::Bool(true));
        count = host.param_count(kind);
        if with_parameters {
            let bpm = host.song().bpm;
            for i in offset..count.min(offset.saturating_add(limit)) {
                parameters.push(native_parameter(host, &slot, i, bpm));
            }
        }
    }
    result.set("parameterCount", Json::Number(count as f64));
    if with_parameters {
        result.set("parameters", Json::Array(parameters));
        result.set("offset", Json::Number(offset as f64));
        if offset + limit < count {
            result.set("nextOffset", Json::Number((offset + limit) as f64));
        }
    }
    Ok(result)
}

fn inspect<H: PluginEngine>(host: &mut H, args: &Json) -> Result<Json, RemoteError> {
    fields(args, &["target", "offset", "limit"])?;
    let offset = paging(args, "offset", 0, 0, 1_000_000)? as usize;
    let limit = paging(args, "limit", 128, 1, 256)? as usize;
    if let Some(value) = args.get("target") {
        let target = target(host.song(), value)?;
        return describe(host, target, true, offset, limit);
    }
    let mut devices = Vec::new();
    let channel_count = host.song().channels.size() as i32;
    for channel in 0..channel_count {
        if host.song().channels[channel as usize].instrument == InstrumentKind::Plugin {
            devices.push(describe(host, Target { instrument: true, channel, mixer: -1, effect: -1 }, false, 0, 0)?);
        }
    }
    let mixer_count = host.song().mixer.size();
    for mixer in 0..mixer_count {
        let effects = host.song().mixer[mixer].effects.size();
        for effect in 0..effects {
            devices.push(describe(
                host,
                Target { instrument: false, channel: -1, mixer: mixer as i32, effect: effect as i32 },
                false,
                0,
                0,
            )?);
        }
    }
    Ok(object([
        ("devices", Json::Array(devices)),
        ("scope", Json::String("top-level hosted instruments and hosted/native mixer effects".into())),
    ]))
}

fn catalog<H: PluginEngine>(host: &H, args: &Json) -> Result<Json, RemoteError> {
    fields(args, &["query", "offset", "limit"])?;
    let query = if args.get("query").is_some() { args.get("query").and_then(Json::as_str).unwrap_or("").to_owned() } else { String::new() };
    if args.get("query").is_some() && (query.len() > 256 || args.get("query").and_then(Json::as_str).is_none()) {
        return invalid("query must be at most 256 characters");
    }
    let offset = paging(args, "offset", 0, 0, 1_000_000)? as usize;
    let limit = paging(args, "limit", 256, 1, 512)? as usize;
    let mut all = Vec::new();
    for kind in host.kinds() {
        if kind == EffectKind::Plugin as i32 {
            continue;
        }
        let name = host.name(kind);
        if !name.is_empty() && (query.is_empty() || name.to_ascii_lowercase().contains(&query.to_ascii_lowercase())) {
            all.push(object([
                ("effectId", Json::String(format!("native:{kind}"))),
                ("name", Json::String(name)),
                ("type", Json::String("native".into())),
            ]));
        }
    }
    for description in host.known_plugins() {
        if !description.instrument
            && (query.is_empty()
                || description.name.to_ascii_lowercase().contains(&query.to_ascii_lowercase())
                || description.manufacturer.to_ascii_lowercase().contains(&query.to_ascii_lowercase()))
        {
            all.push(object([
                ("effectId", Json::String(format!("plugin:{}", description.id))),
                ("name", Json::String(description.name)),
                ("type", Json::String("hosted".into())),
                ("format", Json::String(description.format)),
                ("manufacturer", Json::String(description.manufacturer)),
            ]));
        }
    }
    let selected: Vec<Json> = all.iter().skip(offset).take(limit).cloned().collect();
    let mut result = object([
        ("effects", Json::Array(selected)),
        ("count", Json::Number(all.len() as f64)),
        ("offset", Json::Number(offset as f64)),
    ]);
    if offset + limit < all.len() {
        result.set("nextOffset", Json::Number((offset + limit) as f64));
    }
    Ok(result)
}

#[derive(Clone, Copy, Debug)]
struct Change {
    index: usize,
    value: f32,
    expected: f32,
}

fn set_parameters<H: PluginEngine>(
    host: &mut H,
    args: &Json,
    cancelled: &dyn Fn() -> bool,
) -> Result<Json, RemoteError> {
    fields(args, &["target", "parameters", "expectedProjectId", "expectedRevision", "expectedEpoch"])?;
    let target = target(host.song(), args.get("target").ok_or_else(|| RemoteError::invalid("target is required"))?)?;
    let Some(list) = args.get("parameters").and_then(Json::as_array) else {
        return invalid("parameters must contain 1..64 changes");
    };
    if list.is_empty() || list.len() > 64 {
        return invalid("parameters must contain 1..64 changes");
    }
    let is_hosted = hosted(host.song(), target);
    let mut live = if is_hosted { Some(running(host, target)?) } else { None };
    let count = if let Some(plugin) = &live {
        plugin.parameter_count()
    } else {
        let kind = host.song().mixer[target.mixer as usize].effects[target.effect as usize].kind as i32;
        host.param_count(kind)
    };
    let mut seen = BTreeSet::new();
    let mut changes = Vec::new();
    for entry in list {
        fields(entry, &["index", "value", "expectedValue"])?;
        let change = Change {
            index: index(entry, "index", count)?,
            value: number(entry, "value", 0.0, 1.0)? as f32,
            expected: number(entry, "expectedValue", 0.0, 1.0)? as f32,
        };
        if !seen.insert(change.index) {
            return invalid("A parameter index may occur only once");
        }
        let value = if let Some(plugin) = &live {
            let parameter = plugin
                .parameter(change.index)
                .ok_or_else(|| RemoteError::invalid("The plugin parameter is unavailable"))?;
            if parameter.read_only {
                return invalid("A read-only meter parameter cannot be changed");
            }
            parameter.value as f32
        } else {
            let slot = &host.song().mixer[target.mixer as usize].effects[target.effect as usize];
            native_value(host, slot, change.index)
        };
        if !value.is_finite() || (value - change.expected).abs() > 0.000001 {
            return invalid("A parameter changed since it was read; inspect the plugin again");
        }
        changes.push(change);
    }
    check_cancelled(cancelled)?;
    if let Some(plugin) = &mut live {
        let song = host.song().clone();
        let reference = plugin_ref(&song, target).clone();
        let before = plugin
            .capture_state()
            .ok_or_else(|| RemoteError::invalid("Cannot capture the plugin's current state; no changes made"))?;
        let mut reference = reference;
        reference.state.assign(&before);
        let mut staged = staging(host, target, &reference)?;
        check_cancelled(cancelled)?;
        if staged.parameter_count() != count {
            return invalid("Staged plugin exposes different parameters; no changes made");
        }
        for change in &changes {
            if staged
                .parameter(change.index)
                .map(|p| (p.value as f32 - change.expected).abs() > 0.000001)
                .unwrap_or(true)
            {
                return invalid("Plugin state did not reproduce the observed parameters; no changes made");
            }
        }
        for change in &changes {
            staged.set_parameter(change.index, change.value);
            if staged.crashed() {
                return invalid("The plugin rejected staged parameter changes; no project changes made");
            }
        }
        staged.flush_staged(song.bpm);
        if staged.crashed() {
            return invalid("The plugin could not process staged parameter changes; no project changes made");
        }
        check_cancelled(cancelled)?;
        let mut desired = Vec::with_capacity(changes.len());
        for change in &changes {
            let Some(parameter) = staged.parameter(change.index) else {
                return invalid("The plugin parameter is unavailable");
            };
            let value = parameter.value as f32;
            if !value.is_finite() {
                return invalid("The staged plugin returned an invalid parameter value");
            }
            let steps = parameter.num_steps;
            let tolerance = if steps > 1 && steps < 1_000_000 {
                0.5 / (steps - 1) as f32 + 0.000001
            } else {
                0.000001
            };
            if (value - change.value).abs() > tolerance {
                return invalid("The plugin did not apply the staged parameter value; no project changes made");
            }
            desired.push(value);
        }
        let after = staged
            .capture_state()
            .ok_or_else(|| RemoteError::invalid("Cannot capture staged plugin state; no project changes made"))?;
        reference.state.assign(&after);
        let rate = host.sample_rate();
        let mut verify = |prepared: &mut dyn HostedPlugin| -> Result<(), String> {
            if prepared.parameter_count() != count {
                return Err("Restored plugin exposes different parameters".into());
            }
            for (i, change) in changes.iter().enumerate() {
                let Some(parameter) = prepared.parameter(change.index) else {
                    return Err("Restored plugin exposes different parameters".into());
                };
                if !(parameter.value as f32).is_finite() || ((parameter.value as f32) - desired[i]).abs() > 0.000001 {
                    return Err("Plugin state did not retain staged parameter changes".into());
                }
            }
            Ok(())
        };
        let preload = host.preload_checked(&reference, rate, &mut verify);
        if let Err(error) = preload {
            return invalid(format!("Cannot prepare changed plugin state: {}", error.chars().take(512).collect::<String>()));
        }
        if let Err(error) = check_commit(host, args, cancelled) {
            host.discard_preloaded(&reference, rate);
            return Err(error);
        }
        let still_before = plugin.capture_state();
        if still_before.as_deref() != Some(before.as_str()) {
            host.discard_preloaded(&reference, rate);
            return invalid("The plugin changed while preparing the edit; inspect it again");
        }
        let state = reference.state.str().to_owned();
        let result = host.edit_song(
            &mut |edited| {
                plugin_ref_mut(edited, target).state.assign(&state);
                Ok(())
            },
            cancelled,
        );
        host.discard_preloaded(&reference, rate);
        result?;
    } else {
        let slot = host.song().mixer[target.mixer as usize].effects[target.effect as usize].clone();
        let mut replacement = slot;
        for change in &changes {
            if let Some(state_index) = host.state_index(replacement.kind as i32, change.index) {
                let raw = host.state_raw(replacement.kind as i32, change.index, change.value);
                let Some(state) = host.state_with(replacement.kind as i32, replacement.state.vec(), state_index, raw) else {
                    return invalid("This state-backed parameter cannot be edited in this slot");
                };
                replacement.state = lynx_core::cowvector::CowVector::from_vec(state.clone());
                if host.state_value(replacement.kind as i32, state_index, &state).is_none() {
                    return invalid("This state-backed parameter cannot be edited in this slot");
                }
            } else {
                replacement.params[change.index] = change.value;
            }
        }
        check_commit(host, args, cancelled)?;
        let params = replacement.params;
        let state = replacement.state.clone();
        host.edit_song(
            &mut |edited| {
                let effect = &mut edited.mixer.edit()[target.mixer as usize].effects.edit()[target.effect as usize];
                effect.params = params;
                effect.state = state.clone();
                Ok(())
            },
            cancelled,
        )?;
    }
    Ok(object([
        ("target", target.value()),
        ("changed", Json::Number(changes.len() as f64)),
    ]))
}

fn effect_for<H: PluginEngine>(host: &H, id: &str) -> Result<EffectSlot, RemoteError> {
    if let Some(kind_text) = id.strip_prefix("native:") {
        if let Ok(kind) = kind_text.parse::<i32>() {
            if host.kinds().contains(&kind) && kind != EffectKind::Plugin as i32 {
                return Ok(host.make_slot(kind));
            }
        }
    }
    if let Some(key) = id.strip_prefix("plugin:") {
        for description in host.known_plugins() {
            if !description.instrument && description.id == key {
                let mut effect = EffectSlot { kind: EffectKind::Plugin, ..Default::default() };
                effect.plugin.id = key.to_owned();
                effect.plugin.name = description.name;
                return Ok(effect);
            }
        }
    }
    invalid("Unknown effectId; choose an effect returned by effect.catalog")
}

fn load<H: PluginEngine>(host: &mut H, args: &Json, cancelled: &dyn Fn() -> bool) -> Result<Json, RemoteError> {
    fields(args, &["mixerIndex", "effectId", "effectIndex", "expectedProjectId", "expectedRevision", "expectedEpoch"])?;
    let mixer = index(args, "mixerIndex", host.song().mixer.size())? as i32;
    let size = host.song().mixer[mixer as usize].effects.size();
    if size >= lynx_core::song::mixer::MAX_EFFECT_SLOTS {
        return invalid("The mixer effect chain is full");
    }
    let at = paging(args, "effectIndex", size as i64, 0, size as i64)? as i32;
    let id = args.get("effectId").and_then(Json::as_str).unwrap_or("");
    if id.is_empty() || id.len() > 4096 {
        return invalid("effectId must be a catalog ID");
    }
    let fx = effect_for(host, id)?;
    if fx.kind == EffectKind::Plugin {
        let rate = host.sample_rate();
        let mut verify = |_: &mut dyn HostedPlugin| Ok(());
        if let Err(error) = host.preload_checked(&fx.plugin, rate, &mut verify) {
            return invalid(format!("Cannot load the selected effect: {}", error.chars().take(512).collect::<String>()));
        }
    }
    let reference = fx.plugin.clone();
    let rate = host.sample_rate();
    check_commit(host, args, cancelled)?;
    let mut staged = host.song().clone();
    {
        let rows = host.effect_rows(&staged, mixer);
        let mut row = 0;
        while rows.contains(&row) {
            row += 1;
        }
        let inserted = host.insert_effect_at_row(&mut staged, mixer, fx.clone(), row);
        if inserted < 0 {
            return invalid("No free effect slot");
        }
        if inserted != at {
            host.move_effect_slot(&mut staged, mixer, inserted, at);
        }
        host.link_added_sidechain(&mut staged, mixer, at);
    }
    host.edit_song(
        &mut |song| {
            *song = staged.clone();
            Ok(())
        },
        cancelled,
    )?;
    if fx.kind == EffectKind::Plugin {
        host.discard_preloaded(&reference, rate);
    }
    Ok(object([
        ("target", Target { instrument: false, channel: -1, mixer, effect: at }.value()),
        ("loaded", Json::Bool(true)),
    ]))
}

fn remove<H: PluginEngine>(host: &mut H, args: &Json, cancelled: &dyn Fn() -> bool) -> Result<Json, RemoteError> {
    fields(args, &["mixerIndex", "effectIndex", "expectedProjectId", "expectedRevision", "expectedEpoch"])?;
    let mixer = index(args, "mixerIndex", host.song().mixer.size())? as i32;
    let effect = index(args, "effectIndex", host.song().mixer[mixer as usize].effects.size())? as i32;
    check_commit(host, args, cancelled)?;
    let mut staged = host.song().clone();
    host.remove_effect_keep_rows(&mut staged, mixer, effect);
    host.edit_song(
        &mut |song| {
            *song = staged.clone();
            Ok(())
        },
        cancelled,
    )?;
    Ok(object([
        ("removed", Json::Bool(true)),
        ("mixerIndex", Json::Number(mixer as f64)),
        ("effectIndex", Json::Number(effect as f64)),
    ]))
}

pub fn dispatch_remote_plugin<H: PluginEngine>(
    host: &mut H,
    operation: &str,
    args: &Json,
    cancelled: &dyn Fn() -> bool,
) -> Result<Json, RemoteError> {
    if operation == "plugin.inspect" {
        return inspect(host, args);
    }
    if operation == "effect.catalog" {
        return catalog(host, args);
    }
    if host.playing() || host.is_recording() {
        return invalid("Stop playback and recording before editing plugins");
    }
    match operation {
        "plugin.parameters_set" => set_parameters(host, args, cancelled),
        "effect.load" => load(host, args, cancelled),
        "effect.remove" => remove(host, args, cancelled),
        _ => invalid("Unsupported plugin operation"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestHost;

    #[test]
    fn inspect_catalog_and_native_parameters() {
        let mut host = TestHost::new();
        let inspect_args = Json::from_text(r#"{"target":{"kind":"effect","mixerIndex":0,"effectIndex":0}}"#).unwrap();
        let inspected = dispatch_remote_plugin(&mut host, "plugin.inspect", &inspect_args, &|| false).unwrap();
        assert_eq!(inspected.get("type").and_then(Json::as_str), Some("native"));
        assert_eq!(inspected.get("parameterCount").and_then(Json::as_f64), Some(2.0));

        let catalog = dispatch_remote_plugin(&mut host, "effect.catalog", &Json::Object(Vec::new()), &|| false).unwrap();
        let effects = catalog.get("effects").and_then(Json::as_array).unwrap();
        assert!(effects.iter().any(|e| e.get("effectId").and_then(Json::as_str) == Some("plugin:fx1")));
        assert!(!effects.iter().any(|e| e.get("effectId").and_then(Json::as_str) == Some("plugin:inst1")));

        let args = host.guarded(
            "plugin.parameters_set",
            r#"{"args":{"target":{"kind":"effect","mixerIndex":0,"effectIndex":0},
                        "parameters":[{"index":0,"value":0.8,"expectedValue":0.0}]}}"#,
        );
        let result = dispatch_remote_plugin(&mut host, "plugin.parameters_set", &args, &|| false).unwrap();
        assert_eq!(result.get("changed").and_then(Json::as_f64), Some(1.0));
        assert_eq!(host.song.mixer[0].effects[0].params[0], 0.8);

        let read_only = host.guarded(
            "plugin.parameters_set",
            r#"{"args":{"target":{"kind":"instrument","channelIndex":0},
                        "parameters":[{"index":1,"value":0.8,"expectedValue":0.25}]}}"#,
        );
        assert!(dispatch_remote_plugin(&mut host, "plugin.parameters_set", &read_only, &|| false).is_err());
    }

    // RemotePluginControl.cpp `load`: a chain already holding
    // maxEffectSlots effects refuses a new one.
    #[test]
    fn effect_load_refuses_full_chain() {
        let mut host = TestHost::new();
        while host.song.mixer[0].effects.size() < lynx_core::song::mixer::MAX_EFFECT_SLOTS {
            host.song.mixer.edit()[0].effects.push(EffectSlot { kind: EffectKind::Eq, ..Default::default() });
        }
        let guarded = host.guarded(
            "effect.load",
            r#"{"args":{"mixerIndex":0,"effectId":"native:0","effectIndex":0}}"#,
        );
        let err = dispatch_remote_plugin(&mut host, "effect.load", &guarded, &|| false).unwrap_err();
        assert!(err.message.contains("full"), "{err}");
    }

    // RemotePluginControl.cpp: effect removal keeps the other rows, and parameter
    // changes are fenced by the observed value, playback and cancellation.
    #[test]
    fn effect_remove_and_parameter_fences() {
        let mut host = TestHost::new();
        let remove = host.guarded("effect.remove", r#"{"args":{"mixerIndex":0,"effectIndex":1}}"#);
        let result = dispatch_remote_plugin(&mut host, "effect.remove", &remove, &|| false).unwrap();
        assert_eq!(result.get("removed").and_then(Json::as_bool), Some(true));
        assert_eq!(host.song.mixer[0].effects.size(), 1);
        assert_eq!(host.song.mixer[0].effects[0].kind, EffectKind::Eq);
        let missing = host.guarded("effect.remove", r#"{"args":{"mixerIndex":0,"effectIndex":5}}"#);
        assert!(dispatch_remote_plugin(&mut host, "effect.remove", &missing, &|| false).is_err());

        let current = host.song.mixer[0].effects[0].params[0];
        let wrong = if current > 0.5 { 0.0 } else { 1.0 };
        let mismatched = host.guarded(
            "plugin.parameters_set",
            &format!(
                r#"{{"args":{{"target":{{"kind":"effect","mixerIndex":0,"effectIndex":0}},
                    "parameters":[{{"index":0,"value":0.5,"expectedValue":{wrong}}}]}}}}"#
            ),
        );
        assert!(dispatch_remote_plugin(&mut host, "plugin.parameters_set", &mismatched, &|| false).is_err());
        let repeated = host.guarded(
            "plugin.parameters_set",
            r#"{"args":{"target":{"kind":"effect","mixerIndex":0,"effectIndex":0},
                "parameters":[{"index":0,"value":0.5,"expectedValue":0.0},
                              {"index":0,"value":0.5,"expectedValue":0.0}]}}"#,
        );
        assert!(dispatch_remote_plugin(&mut host, "plugin.parameters_set", &repeated, &|| false).is_err());
        let bad_target = host.guarded(
            "plugin.parameters_set",
            r#"{"args":{"target":{"kind":"instrument","channelIndex":9},
                "parameters":[{"index":0,"value":0.5,"expectedValue":0.0}]}}"#,
        );
        assert!(dispatch_remote_plugin(&mut host, "plugin.parameters_set", &bad_target, &|| false).is_err());

        // C++ checkCommit requires an integer expectedRevision: a fractional
        // revision that truncates to the stamp still refuses.
        let mut fractional = host.guarded("effect.remove", r#"{"args":{"mixerIndex":0,"effectIndex":0}}"#);
        fractional.set("expectedRevision", Json::Number(host.stamp as f64 + 0.5));
        let err = dispatch_remote_plugin(&mut host, "effect.remove", &fractional, &|| false).unwrap_err();
        assert!(err.message.contains("project changed while preparing"), "{err}");

        let cancelled = host.guarded("effect.remove", r#"{"args":{"mixerIndex":0,"effectIndex":0}}"#);
        assert!(dispatch_remote_plugin(&mut host, "effect.remove", &cancelled, &|| true).is_err());
        host.playing = true;
        assert!(dispatch_remote_plugin(&mut host, "effect.remove", &cancelled, &|| false).is_err());
    }

    #[test]
    fn hosted_parameter_staging() {
        let mut host = TestHost::new();
        let args = host.guarded(
            "plugin.parameters_set",
            r#"{"args":{"target":{"kind":"instrument","channelIndex":0},
                        "parameters":[{"index":0,"value":0.75,"expectedValue":0.5}]}}"#,
        );
        let result = dispatch_remote_plugin(&mut host, "plugin.parameters_set", &args, &|| false).unwrap();
        assert_eq!(result.get("changed").and_then(Json::as_f64), Some(1.0));
        assert_eq!(host.song.channels[0].plugin.state.str(), "AA");
    }
}
