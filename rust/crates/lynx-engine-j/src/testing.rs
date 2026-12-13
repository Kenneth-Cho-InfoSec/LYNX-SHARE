//! Test doubles shared by the control-wrapper tests.

use lynx_core::song::channel::{ChannelDef, InstrumentKind, PluginRef};
use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core::song::song::Song;

use std::cell::RefCell;
use std::rc::Rc;

use crate::json::Json;
use crate::remote_control::ControlHost;
use crate::remote_error::RemoteError;
use crate::remote_instrument_control::{CatalogEntry, InstrumentHost};
use crate::remote_plugin_control::{
    EffectDescription, HostedPlugin, MixerHost, NativeEffects, ParameterInfo, PluginHost,
};

#[derive(Clone)]
pub struct TestHost {
    pub song: Song,
    pub stamp: u64,
    pub epoch: String,
    pub playing: bool,
    pub catalog: Vec<CatalogEntry>,
    pub plugins: Vec<EffectDescription>,
    pub running_parameters: Vec<ParameterInfo>,
    pub staged_state: Rc<RefCell<Vec<ParameterInfo>>>,
    pub preload_ok: bool,
    pub preloaded: Vec<String>,
}

impl TestHost {
    pub fn new() -> Self {
        let mut song = Song::default();
        song.project_id = "project".into();
        song.patterns = vec![lynx_core::song::pattern::Pattern { name: "Lead".into(), ..Default::default() }];
        song.channels.edit().push({
            let mut channel = ChannelDef::default();
            channel.instrument = InstrumentKind::Plugin;
            channel.plugin.id = "inst1".into();
            channel.plugin.name = "Host synth".into();
            channel
        });
        song.mixer.edit().push(Default::default());
        song.mixer.edit()[0].effects.push(EffectSlot { kind: EffectKind::Eq, ..Default::default() });
        song.mixer.edit()[0].effects.push(EffectSlot { kind: EffectKind::Plugin, ..Default::default() });
        Self {
            song,
            stamp: 9,
            epoch: "epoch".into(),
            playing: false,
            catalog: vec![
                CatalogEntry {
                    key: "snare".into(),
                    label: "Snare".into(),
                    manufacturer: String::new(),
                    format: String::new(),
                    kind: InstrumentKind::Snare,
                    available: true,
                    unavailable_reason: String::new(),
                    generator: ChannelDef { instrument: InstrumentKind::Snare, ..Default::default() },
                },
                CatalogEntry {
                    key: "gone".into(),
                    label: "Gone".into(),
                    manufacturer: String::new(),
                    format: String::new(),
                    kind: InstrumentKind::Synth,
                    available: false,
                    unavailable_reason: "missing".into(),
                    generator: ChannelDef::default(),
                },
            ],
            plugins: vec![
                EffectDescription { id: "fx1".into(), name: "Reverb".into(), manufacturer: "Maker".into(), format: "VST3".into(), instrument: false },
                EffectDescription { id: "inst1".into(), name: "Synth".into(), manufacturer: "Maker".into(), format: "VST3".into(), instrument: true },
            ],
            running_parameters: vec![
                ParameterInfo { index: 0, parameter_id: "0".into(), name: "Gain".into(), value: 0.5, minimum: 0.0, maximum: 1.0, num_steps: 0, ..Default::default() },
                ParameterInfo { index: 1, parameter_id: "1".into(), name: "Meter".into(), value: 0.25, read_only: true, ..Default::default() },
            ],
            staged_state: Rc::new(RefCell::new(vec![
                ParameterInfo { index: 0, parameter_id: "0".into(), name: "Gain".into(), value: 0.5, minimum: 0.0, maximum: 1.0, num_steps: 0, ..Default::default() },
                ParameterInfo { index: 1, parameter_id: "1".into(), name: "Meter".into(), value: 0.25, read_only: true, ..Default::default() },
            ])),
            preload_ok: true,
            preloaded: Vec::new(),
        }
    }

    pub fn guarded(&self, _op: &str, args: &str) -> Json {
        let value = Json::from_text(args).unwrap();
        let mut args = value.get("args").cloned().unwrap_or(value);
        args.set("expectedProjectId", Json::String("project".into()));
        args.set("expectedEpoch", Json::String("epoch".into()));
        args.set("expectedRevision", Json::Number(self.stamp as f64));
        args
    }
}

impl ControlHost for TestHost {
    fn song(&self) -> &Song { &self.song }
    fn song_stamp(&self) -> u64 { self.stamp }
    fn control_epoch(&self) -> &str { &self.epoch }
    fn project_name(&self) -> String { "Test".into() }
    fn is_modified(&self) -> bool { false }
    fn is_recording(&self) -> bool { false }
    fn playing(&self) -> bool { self.playing }
    fn position_ticks(&self) -> i64 { 0 }
    fn can_undo(&self) -> bool { true }
    fn can_redo(&self) -> bool { false }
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
        self.song = next;
        self.stamp += 1;
        Ok(true)
    }
    fn start_playback(&mut self) { self.playing = true; }
    fn stop(&mut self) { self.playing = false; }
    fn undo(&mut self, _: &dyn Fn() -> bool) -> Result<(), RemoteError> { Ok(()) }
    fn redo(&mut self, _: &dyn Fn() -> bool) -> Result<(), RemoteError> { Ok(()) }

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
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Result<Json, RemoteError>> {
        crate::remote_playlist_control::is_remote_playlist_operation(operation)
            .then(|| crate::remote_playlist_control::dispatch_remote_playlist(self, operation, args, cancelled))
    }
}

impl InstrumentHost for TestHost {
    fn catalog(&self) -> Vec<CatalogEntry> { self.catalog.clone() }
    fn sample_rate(&self) -> f64 { 48000.0 }
    fn preload_checked(&mut self, generator: &ChannelDef, _: f64) -> Result<(), String> {
        self.preloaded.push(generator.plugin.id.clone());
        Ok(())
    }
    fn discard_preloaded(&mut self, _: &ChannelDef, _: f64) {}
}

struct FakeHosted {
    parameters: Rc<RefCell<Vec<ParameterInfo>>>,
    crashed: bool,
}

impl HostedPlugin for FakeHosted {
    fn parameter_count(&self) -> usize { self.parameters.borrow().len() }
    fn parameter(&self, index: usize) -> Option<ParameterInfo> { self.parameters.borrow().get(index).cloned() }
    fn set_parameter(&mut self, index: usize, value: f32) {
        if let Some(parameter) = self.parameters.borrow_mut().get_mut(index) {
            parameter.value = value as f64;
        }
    }
    fn crashed(&self) -> bool { self.crashed }
    fn capture_state(&self) -> Option<String> { Some("AA".into()) }
    fn flush_staged(&mut self, _: f64) {}
}

impl PluginHost for TestHost {
    fn known_plugins(&self) -> Vec<EffectDescription> { self.plugins.clone() }
    fn running_instrument(&mut self, _: i32) -> Option<Box<dyn HostedPlugin>> {
        Some(Box::new(FakeHosted { parameters: Rc::new(RefCell::new(self.running_parameters.clone())), crashed: false }))
    }
    fn running_effect(&mut self, _: i32, _: i32) -> Option<Box<dyn HostedPlugin>> {
        Some(Box::new(FakeHosted { parameters: Rc::new(RefCell::new(self.running_parameters.clone())), crashed: false }))
    }
    fn stage_instrument(&mut self, _: &PluginRef, _: f64) -> Result<Box<dyn HostedPlugin>, String> {
        Ok(Box::new(FakeHosted { parameters: self.staged_state.clone(), crashed: false }))
    }
    fn stage_effect(&mut self, _: &PluginRef, _: f64) -> Result<Box<dyn HostedPlugin>, String> {
        Ok(Box::new(FakeHosted { parameters: self.staged_state.clone(), crashed: false }))
    }
    fn preload_checked(
        &mut self,
        _: &PluginRef,
        _: f64,
        verify: &mut dyn FnMut(&mut dyn HostedPlugin) -> Result<(), String>,
    ) -> Result<(), String> {
        if !self.preload_ok {
            return Err("preload failed".into());
        }
        let mut prepared = FakeHosted { parameters: self.staged_state.clone(), crashed: false };
        verify(&mut prepared)
    }
    fn discard_preloaded(&mut self, _: &PluginRef, _: f64) {}
    fn sample_rate(&self) -> f64 { 48000.0 }
}

impl NativeEffects for TestHost {
    fn kinds(&self) -> Vec<i32> { vec![0, 1, 4] }
    fn name(&self, kind: i32) -> String { format!("Native {kind}") }
    fn param_count(&self, _: i32) -> usize { 2 }
    fn param_name(&self, _: i32, index: usize) -> String { format!("Param {index}") }
    fn state_index(&self, _: i32, _: usize) -> Option<usize> { None }
    fn state_value(&self, _: i32, _: usize, _: &[u8]) -> Option<f32> { None }
    fn state_raw(&self, _: i32, _: usize, value: f32) -> f32 { value }
    fn state_with(&self, _: i32, _: &[u8], _: usize, _: f32) -> Option<Vec<u8>> { None }
    fn format_param(&self, _: i32, index: usize, value: f32, _: f64, _: &[f32]) -> String {
        format!("{index}: {value}")
    }
    fn default_value(&self, _: i32, _: usize) -> f32 { 0.0 }
    fn make_slot(&self, kind: i32) -> EffectSlot {
        EffectSlot { kind: if kind == 4 { EffectKind::Plugin } else { EffectKind::Eq }, ..Default::default() }
    }
}

impl MixerHost for TestHost {
    fn effect_rows(&self, song: &Song, mixer: i32) -> Vec<i32> {
        (0..song.mixer[mixer as usize].effects.size() as i32).collect()
    }
    fn insert_effect_at_row(&self, song: &mut Song, mixer: i32, fx: EffectSlot, row: i32) -> i32 {
        let effects = &mut song.mixer.edit()[mixer as usize].effects;
        let at = (row as usize).min(effects.size());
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
    fn link_added_sidechain(&self, _: &mut Song, _: i32, _: i32) {}
    fn remove_effect_keep_rows(&self, song: &mut Song, mixer: i32, effect: i32) {
        let effects = &mut song.mixer.edit()[mixer as usize].effects;
        if effect >= 0 && effect < effects.size() as i32 {
            effects.erase(effect as usize);
        }
    }
}
