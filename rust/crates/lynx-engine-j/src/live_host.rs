//! Concrete hosts behind the remote-control traits.
//!
//! `LiveHost` is the in-memory AudioEngine boundary: it owns a `Song`, commits edits on a
//! copy (one undo step each), and serves `project.read`/`project.edit` through
//! `RemoteProjectControl` with the native `NativeProjectDocument` codec over a loopback
//! guarded transport. `NativeEffects` is backed by `lynx-effect-registry`; `PluginHost`
//! stages hosted instances from a supplied plugin registry and parameter model, encoding
//! staged values into the plugin state string so a staged instance can be restored and
//! verified. `InstrumentHost` serves a native generator catalog plus hosted entries.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use lynx_core::song::channel::{ChannelDef, InstrumentKind, PluginRef};
use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core::song::song::Song;

use crate::json::Json;
use crate::project_codec::NativeProjectDocument;
use crate::remote_control::ControlHost;
use crate::remote_error::RemoteError;
use crate::remote_instrument_control::{CatalogEntry, InstrumentHost};
use crate::remote_plugin_control::{
    EffectDescription, HostedPlugin, MixerHost, NativeEffects, ParameterInfo, PluginHost,
};
use crate::remote_project_control::{ProjectEngine, RemoteProjectControl};

const STATE_PREFIX: &str = "lynx-params-v1:";

fn encode_state(values: &[f64]) -> String {
    let mut out = String::from(STATE_PREFIX);
    for (i, v) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&v.to_string());
    }
    out
}

fn decode_state(state: &str) -> Option<Vec<f64>> {
    let rest = state.strip_prefix(STATE_PREFIX)?;
    if rest.is_empty() {
        return Some(Vec::new());
    }
    rest.split(',').map(|part| part.parse::<f64>().ok()).collect()
}

struct StagedPlugin {
    parameters: Rc<RefCell<Vec<ParameterInfo>>>,
}

impl HostedPlugin for StagedPlugin {
    fn parameter_count(&self) -> usize {
        self.parameters.borrow().len()
    }
    fn parameter(&self, index: usize) -> Option<ParameterInfo> {
        self.parameters.borrow().get(index).cloned()
    }
    fn set_parameter(&mut self, index: usize, value: f32) {
        if let Some(parameter) = self.parameters.borrow_mut().get_mut(index) {
            if !parameter.read_only {
                parameter.value = value as f64;
            }
        }
    }
    fn crashed(&self) -> bool {
        false
    }
    fn capture_state(&self) -> Option<String> {
        let values: Vec<f64> = self.parameters.borrow().iter().map(|p| p.value).collect();
        Some(encode_state(&values))
    }
    fn flush_staged(&mut self, _bpm: f64) {}
}

/// Every native generator kind as a catalog entry (hosted plugins are added from the
/// supplied registry by `LiveHost`).
pub fn native_instrument_catalog() -> Vec<CatalogEntry> {
    use lynx_core::song::channel::InstrumentKind::*;
    let kinds = [
        Kick, Snare, Hat, Clap, Synth, Sampler, AudioClip, Controller, Sakura, Drumpad, Boobass,
        Drumsynth, Harmless, Sytrus, Harmor, Gms, Morphine, Ogun, Minisynth, Dx10, Kepler,
        Poizone, Fruitkick, Bassdrum, Toxic, Threeosc, Autogun, Transistorbass, Simsynth,
        Wasp, Plucked, Beepmap, Sawer, Flkeys, Granulizer, Drumaxx, Slayer, Fruitydance,
        Directwave, MidiOut, Patcher, Soundfont, Layer, Dashboard, Voltage, Vfx, Videoplayer,
        KeplerExo, Wavetraveller, Fruityslicer, Fpc, PocketSuperSaw, Tetra, Helix,
        Braid, LynxModel,
    ];
    kinds
        .iter()
        .map(|kind| CatalogEntry {
            key: crate::project_codec::instrument_id(*kind).to_owned(),
            label: format!("{kind:?}"),
            manufacturer: String::new(),
            format: String::new(),
            kind: *kind,
            available: true,
            unavailable_reason: String::new(),
            generator: ChannelDef { instrument: *kind, ..Default::default() },
        })
        .collect()
}

/// The concrete in-memory engine host.
pub struct LiveHost {
    pub song: Song,
    pub stamp: u64,
    pub epoch: String,
    pub playing: bool,
    pub recording: bool,
    pub position_ticks: i64,
    pub sample_rate: f64,
    pub plugins: Vec<EffectDescription>,
    pub plugin_parameters: BTreeMap<String, Vec<ParameterInfo>>,
    pub catalog: Vec<CatalogEntry>,
    preloaded: HashSet<String>,
    undo_stack: Vec<Song>,
    redo_stack: Vec<Song>,
    project_control: Option<RemoteProjectControl<NativeProjectDocument>>,
}

impl LiveHost {
    pub fn new(song: Song, epoch: impl Into<String>) -> Self {
        Self {
            song,
            stamp: 1,
            epoch: epoch.into(),
            playing: false,
            recording: false,
            position_ticks: 0,
            sample_rate: 48000.0,
            plugins: Vec::new(),
            plugin_parameters: BTreeMap::new(),
            catalog: native_instrument_catalog(),
            preloaded: HashSet::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            project_control: Some(RemoteProjectControl::new(NativeProjectDocument)),
        }
    }

    fn commit(&mut self, next: Song) {
        self.undo_stack.push(std::mem::replace(&mut self.song, next));
        if self.undo_stack.len() > 128 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.stamp += 1;
    }

    fn staged_instance(&self, reference: &PluginRef) -> Result<Box<dyn HostedPlugin>, String> {
        let Some(template) = self.plugin_parameters.get(&reference.id) else {
            return Err(format!("unknown plugin '{}'", reference.id));
        };
        let mut parameters = template.clone();
        if let Some(values) = decode_state(reference.state.str()) {
            if values.len() == parameters.len() {
                for (parameter, value) in parameters.iter_mut().zip(values) {
                    if value.is_finite() {
                        parameter.value = value;
                    }
                }
            }
        }
        Ok(Box::new(StagedPlugin { parameters: Rc::new(RefCell::new(parameters)) }))
    }
}

impl ControlHost for LiveHost {
    fn song(&self) -> &Song {
        &self.song
    }
    fn song_stamp(&self) -> u64 {
        self.stamp
    }
    fn control_epoch(&self) -> &str {
        &self.epoch
    }
    fn project_name(&self) -> String {
        self.song.info.title.clone()
    }
    fn is_modified(&self) -> bool {
        false
    }
    fn is_recording(&self) -> bool {
        self.recording
    }
    fn playing(&self) -> bool {
        self.playing
    }
    fn position_ticks(&self) -> i64 {
        self.position_ticks
    }
    fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }
    fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
    fn edit_song(
        &mut self,
        change: &mut dyn FnMut(&mut Song) -> Result<(), RemoteError>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, RemoteError> {
        if cancelled() {
            return Err(RemoteError::invalid("cancelled"));
        }
        let mut next = self.song.clone();
        change(&mut next)?;
        self.commit(next);
        Ok(true)
    }
    fn start_playback(&mut self) {
        self.playing = true;
    }
    fn stop(&mut self) {
        self.playing = false;
    }
    fn undo(&mut self, cancelled: &dyn Fn() -> bool) -> Result<(), RemoteError> {
        if cancelled() {
            return Err(RemoteError::invalid("cancelled"));
        }
        if let Some(previous) = self.undo_stack.pop() {
            self.redo_stack.push(std::mem::replace(&mut self.song, previous));
            self.stamp += 1;
        }
        Ok(())
    }
    fn redo(&mut self, cancelled: &dyn Fn() -> bool) -> Result<(), RemoteError> {
        if cancelled() {
            return Err(RemoteError::invalid("cancelled"));
        }
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(std::mem::replace(&mut self.song, next));
            self.stamp += 1;
        }
        Ok(())
    }
    fn dispatch_project(
        &mut self,
        operation: &str,
        args: &Json,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        if !crate::remote_project_control::is_remote_project_operation(operation) {
            return None;
        }
        let mut control = self.project_control.take()?;
        let result = control.dispatch(self, operation, args, cancelled);
        self.project_control = Some(control);
        Some(result)
    }
    fn dispatch_plugin(
        &mut self,
        operation: &str,
        args: &Json,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        crate::remote_plugin_control::is_remote_plugin_operation(operation)
            .then(|| crate::remote_plugin_control::dispatch_remote_plugin(self, operation, args, cancelled))
    }
    fn dispatch_instrument(
        &mut self,
        operation: &str,
        args: &Json,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        crate::remote_instrument_control::is_remote_instrument_operation(operation)
            .then(|| crate::remote_instrument_control::dispatch_remote_instrument(self, operation, args, cancelled))
    }
    fn dispatch_pattern(
        &mut self,
        operation: &str,
        args: &Json,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        crate::remote_pattern_control::is_remote_pattern_operation(operation)
            .then(|| crate::remote_pattern_control::dispatch_remote_pattern(self, operation, args, cancelled))
    }
    fn dispatch_playlist(
        &mut self,
        operation: &str,
        args: &Json,
    _cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        crate::remote_playlist_control::is_remote_playlist_operation(operation)
            .then(|| crate::remote_playlist_control::dispatch_remote_playlist(self, operation, args, &|| false))
    }
}

impl ProjectEngine for LiveHost {
    fn song(&self) -> &Song {
        &self.song
    }
    fn song_stamp(&self) -> u64 {
        self.stamp
    }
    fn playing(&self) -> bool {
        self.playing
    }
    fn is_recording(&self) -> bool {
        self.recording
    }
    fn snapshot_for_remote_control(&self) -> Song {
        self.song.clone()
    }
    fn edit_remote_transaction(
        &mut self,
        change: &mut dyn FnMut(&mut Song) -> Result<(), RemoteError>,
        cancelled: &dyn Fn() -> bool,
        _capture_hosted_state: bool,
    ) -> Result<bool, RemoteError> {
        self.edit_song(change, cancelled)
    }
}

impl InstrumentHost for LiveHost {
    fn catalog(&self) -> Vec<CatalogEntry> {
        let mut entries = self.catalog.clone();
        for plugin in &self.plugins {
            if plugin.instrument {
                let mut generator = ChannelDef {
                    instrument: InstrumentKind::Plugin,
                    ..Default::default()
                };
                generator.plugin.id = plugin.id.clone();
                generator.plugin.name = plugin.name.clone();
                entries.push(CatalogEntry {
                    key: plugin.id.clone(),
                    label: plugin.name.clone(),
                    manufacturer: plugin.manufacturer.clone(),
                    format: plugin.format.clone(),
                    kind: InstrumentKind::Plugin,
                    available: self.plugin_parameters.contains_key(&plugin.id),
                    unavailable_reason: if self.plugin_parameters.contains_key(&plugin.id) {
                        String::new()
                    } else {
                        "no staged parameter model for this plugin".into()
                    },
                    generator,
                });
            }
        }
        entries
    }
    fn sample_rate(&self) -> f64 {
        self.sample_rate
    }
    fn preload_checked(&mut self, generator: &ChannelDef, _rate: f64) -> Result<(), String> {
        if generator.instrument == InstrumentKind::Plugin {
            let id = generator.plugin.id.clone();
            if !self.plugins.iter().any(|p| p.instrument && p.id == id) {
                return Err(format!("unknown instrument plugin '{id}'"));
            }
            self.staged_instance(&generator.plugin)?;
            self.preloaded.insert(id);
        }
        Ok(())
    }
    fn discard_preloaded(&mut self, generator: &ChannelDef, _rate: f64) {
        self.preloaded.remove(&generator.plugin.id);
    }
}

impl PluginHost for LiveHost {
    fn known_plugins(&self) -> Vec<EffectDescription> {
        self.plugins.clone()
    }
    fn running_instrument(&mut self, channel: i32) -> Option<Box<dyn HostedPlugin>> {
        let reference = self.song.channels.get(channel.max(0) as usize)?.plugin.clone();
        if reference.id.is_empty() {
            return None;
        }
        self.staged_instance(&reference).ok()
    }
    fn running_effect(&mut self, mixer: i32, effect: i32) -> Option<Box<dyn HostedPlugin>> {
        let slot = self.song.mixer.get(mixer.max(0) as usize)?.effects.get(effect.max(0) as usize)?;
        if slot.kind != EffectKind::Plugin {
            return None;
        }
        self.staged_instance(&slot.plugin.clone()).ok()
    }
    fn stage_instrument(&mut self, reference: &PluginRef, _rate: f64) -> Result<Box<dyn HostedPlugin>, String> {
        self.staged_instance(reference)
    }
    fn stage_effect(&mut self, reference: &PluginRef, _rate: f64) -> Result<Box<dyn HostedPlugin>, String> {
        self.staged_instance(reference)
    }
    fn preload_checked(
        &mut self,
        reference: &PluginRef,
        _rate: f64,
        verify: &mut dyn FnMut(&mut dyn HostedPlugin) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut prepared = self.staged_instance(reference)?;
        verify(&mut *prepared)?;
        self.preloaded.insert(reference.id.clone());
        Ok(())
    }
    fn discard_preloaded(&mut self, reference: &PluginRef, _rate: f64) {
        self.preloaded.remove(&reference.id);
    }
    fn sample_rate(&self) -> f64 {
        self.sample_rate
    }
}

fn effect_kind(kind: i32) -> Option<EffectKind> {
    lynx_effect_registry::all_kinds().find(|candidate| *candidate as i32 == kind)
}

impl NativeEffects for LiveHost {
    fn kinds(&self) -> Vec<i32> {
        lynx_effect_registry::all_kinds()
            .filter(|kind| *kind != EffectKind::Plugin)
            .map(|kind| kind as i32)
            .collect()
    }
    fn name(&self, kind: i32) -> String {
        effect_kind(kind).map(|k| lynx_effect_registry::effect_name(k).to_owned()).unwrap_or_default()
    }
    fn param_count(&self, kind: i32) -> usize {
        effect_kind(kind).map(lynx_effect_registry::param_count).unwrap_or(0)
    }
    fn param_name(&self, kind: i32, index: usize) -> String {
        effect_kind(kind)
            .and_then(|k| lynx_effect_registry::param_name(k, index))
            .unwrap_or("")
            .to_owned()
    }
    fn state_index(&self, kind: i32, index: usize) -> Option<usize> {
        // Only hidden state-backed controls are stored outside `params`.
        effect_kind(kind).filter(|k| lynx_effect_registry::hidden_param_name(*k, index).is_some()).map(|_| index)
    }
    fn state_value(&self, _kind: i32, _index: usize, _state: &[u8]) -> Option<f32> {
        None
    }
    fn state_raw(&self, _kind: i32, _index: usize, value: f32) -> f32 {
        value
    }
    fn state_with(&self, _kind: i32, _state: &[u8], _index: usize, _raw: f32) -> Option<Vec<u8>> {
        None
    }
    fn format_param(&self, _kind: i32, _index: usize, value: f32, _bpm: f64, _params: &[f32]) -> String {
        let text = format!("{value:.4}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
    fn default_value(&self, kind: i32, index: usize) -> f32 {
        effect_kind(kind).and_then(|k| lynx_effect_registry::param_default(k, index)).unwrap_or(0.0)
    }
    fn make_slot(&self, kind: i32) -> EffectSlot {
        let mut slot = EffectSlot {
            kind: effect_kind(kind).unwrap_or(EffectKind::Eq),
            ..Default::default()
        };
        if let Some(k) = effect_kind(kind) {
            for i in 0..lynx_effect_registry::param_count(k).min(slot.params.len()) {
                slot.params[i] = lynx_effect_registry::param_default(k, i).unwrap_or(0.0);
            }
        }
        slot
    }
}

impl MixerHost for LiveHost {
    fn effect_rows(&self, song: &Song, mixer: i32) -> Vec<i32> {
        let Some(track) = song.mixer.get(mixer.max(0) as usize) else { return Vec::new() };
        track.effects.iter().enumerate().map(|(i, slot)| {
            if slot.row >= 0 { slot.row } else { i as i32 }
        }).collect()
    }
    fn insert_effect_at_row(&self, song: &mut Song, mixer: i32, fx: EffectSlot, row: i32) -> i32 {
        let effects = &mut song.mixer.edit()[mixer as usize].effects;
        let at = if row < 0 { effects.size() } else { (row as usize).min(effects.size()) };
        effects.insert(at, fx);
        at as i32
    }
    fn move_effect_slot(&self, song: &mut Song, mixer: i32, from: i32, to: i32) {
        let effects = &mut song.mixer.edit()[mixer as usize].effects;
        if from >= 0 && to >= 0 && from < effects.size() as i32 && to < effects.size() as i32 {
            let item = effects.remove(from as usize);
            effects.insert(to as usize, item);
        }
    }
    fn link_added_sidechain(&self, song: &mut Song, mixer: i32, at: i32) {
        // A newly inserted slot keeps `row` aligned with its position; sidechain
        // routing fields are left as authored in the slot.
        let track = &mut song.mixer.edit()[mixer as usize];
        if at >= 0 && (at as usize) < track.effects.size() {
            track.effects.edit()[at as usize].row = at;
        }
    }
    fn remove_effect_keep_rows(&self, song: &mut Song, mixer: i32, effect: i32) {
        let effects = &mut song.mixer.edit()[mixer as usize].effects;
        if effect >= 0 && effect < effects.size() as i32 {
            effects.erase(effect as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote_control::ServerState;

    // RemoteHistory.h: undo and redo move one bounded stack; a new edit drops the redo
    // side and a cancelled step changes nothing.
    #[test]
    fn history_undo_redo_is_bounded() {
        fn set(host: &mut LiveHost, bpm: f64) {
            host.edit_song(&mut |song| { song.bpm = bpm; Ok(()) }, &|| false).unwrap();
        }

        let mut host = LiveHost::new(Song::default(), "epoch");
        set(&mut host, 140.0);
        assert!(host.can_undo());
        assert!(!host.can_redo());
        host.undo(&|| false).unwrap();
        assert_eq!(host.song.bpm, 130.0);
        assert!(host.can_redo());
        host.redo(&|| false).unwrap();
        assert_eq!(host.song.bpm, 140.0);
        set(&mut host, 150.0);
        assert!(!host.can_redo());
        assert!(host.undo(&|| true).is_err());
        assert_eq!(host.song.bpm, 150.0);

        let mut deep = LiveHost::new(Song::default(), "epoch");
        for i in 0..130 {
            set(&mut deep, 1000.0 + i as f64);
        }
        for _ in 0..128 {
            deep.undo(&|| false).unwrap();
        }
        assert!(!deep.can_undo());
        assert_eq!(deep.song.bpm, 1001.0);
    }

    #[test]
    fn live_host_guarded_project_edit_over_loopback() {
        let mut song = Song::default();
        song.project_id = "project".into();
        song.bpm = 120.0;
        song.patterns = vec![lynx_core::song::pattern::Pattern { name: "Lead".into(), ..Default::default() }];
        let mut host = LiveHost::new(song, "epoch");
        host.plugins = vec![EffectDescription {
            id: "fx1".into(), name: "Reverb".into(), manufacturer: "Maker".into(), format: "VST3".into(), instrument: false,
        }];
        host.plugin_parameters.insert(
            "fx1".into(),
            vec![ParameterInfo { index: 0, parameter_id: "0".into(), name: "Gain".into(), value: 0.5, minimum: 0.0, maximum: 1.0, num_steps: 0, ..Default::default() }],
        );
        let mut state = ServerState::new("epoch");
        let read = crate::remote_control::request(
            &mut state, &mut host,
            br#"{"op":"project.read","args":{"offset":0,"limit":64}}"#,
        );
        assert_eq!(read.get("ok").and_then(Json::as_bool), Some(true), "{read:?}");
        let result = read.get("result").unwrap();
        let snapshot_id = result.get("snapshotId").and_then(Json::as_str).unwrap().to_owned();
        let hash = result.get("documentHash").and_then(Json::as_str).unwrap().to_owned();
        let edit = format!(
            r#"{{"op":"project.edit","args":{{"snapshotId":"{snapshot_id}","expectedDocumentHash":"{hash}",
                "patch":[{{"op":"replace","path":"/bpm","value":142}}],
                "expectedProjectId":"project","expectedEpoch":"epoch","expectedRevision":{}}}}}"#,
            host.stamp
        );
        let edited = crate::remote_control::request(&mut state, &mut host, edit.as_bytes());
        assert_eq!(edited.get("ok").and_then(Json::as_bool), Some(true), "{edited:?}");
        assert_eq!(host.song.bpm, 142.0);
        assert!(host.can_undo());
        // native effect catalog is real registry data
        assert_eq!(NativeEffects::param_count(&host, EffectKind::Eq as i32), lynx_effect_registry::param_count(EffectKind::Eq));
        assert!(!NativeEffects::name(&host, EffectKind::Eq as i32).is_empty());
    }
}
