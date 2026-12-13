//! The preset bar's file I/O through [`PresetStore`] and [`HostedPlugin`], using the real
//! container of [`crate::preset_container`] (`core/PluginPresets.h`): a .lynxpreset is the
//! header line, the name/plugin/id/format metadata sections and the base64 state payload;
//! .fxp/.fxb go through the VST2 program/bank format; .vstpreset is the plugin's own bytes
//! (read/written by the VST3 host itself in the C++, handed through here).

use crate::hosts::HostedPlugin;
use crate::preset_container::{self, FxFile, FxKind, FxProgram, Preset};
use crate::presets::{
    check_preset_file, format_of, LoadError, PresetFormat, PresetStore,
};

/// What a read or write error says to the user.
pub fn text_for(error: LoadError) -> &'static str {
    match error {
        LoadError::NotAPluginPreset => "This file is not a plugin preset.",
        LoadError::TooLarge => "This preset is too large.",
        LoadError::Unreadable => "The file could not be read.",
    }
}

/// The identity a saved .lynxpreset carries, and a loaded one is checked against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresetMeta {
    pub name: String,
    pub plugin_id: String,
    pub format: String,
}

fn stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_owned(),
        _ => name.to_owned(),
    }
}

/// Reads `path` and restores the plugin's settings from it.
pub fn load(store: &dyn PresetStore, path: &str, plugin: &mut dyn HostedPlugin) -> Result<PresetFormat, String> {
    let id = plugin.id();
    load_with_identity(store, path, plugin, &id)
}

/// As [`load`], but the saved plugin id is checked against `plugin_id` (the C++ rule: a preset
/// whose id is set, differs, and whose plugin name also differs belongs to another plugin).
pub fn load_with_identity(
    store: &dyn PresetStore,
    path: &str,
    plugin: &mut dyn HostedPlugin,
    plugin_id: &str,
) -> Result<PresetFormat, String> {
    let bytes = store.read(path).ok_or_else(|| text_for(LoadError::Unreadable).to_owned())?;
    let format = check_preset_file(path, &bytes).map_err(|e| text_for(e).to_owned())?;
    match format {
        PresetFormat::LynxPreset => {
            let text = String::from_utf8_lossy(&bytes);
            let preset = preset_container::from_text(&text)
                .ok_or_else(|| text_for(LoadError::NotAPluginPreset).to_owned())?;
            if !preset.plugin_id.is_empty()
                && preset.plugin_id != plugin_id
                && preset.plugin_name != plugin.name()
            {
                return Err(format!("This preset belongs to {}.", preset.plugin_name));
            }
            plugin.set_state(&preset.state)?;
        }
        PresetFormat::Fxp | PresetFormat::Fxb => load_fx(plugin, &bytes)?,
        _ => plugin.set_state(&bytes)?,
    }
    Ok(format)
}

fn set_params(plugin: &mut dyn HostedPlugin, params: &[f32]) {
    for (i, v) in params.iter().enumerate().take(plugin.parameter_count()) {
        plugin.set_parameter(i, *v);
    }
}

fn load_fx(plugin: &mut dyn HostedPlugin, bytes: &[u8]) -> Result<(), String> {
    let fx = preset_container::parse_fx(bytes)
        .ok_or_else(|| "This file is not a VST2 preset (.fxp / .fxb) LYNX SHARE can read.".to_owned())?;
    if fx.plugin_id != 0 && plugin.fx_plugin_id() != 0 && fx.plugin_id != plugin.fx_plugin_id() {
        return Err("This preset was saved by another plugin.".to_owned());
    }
    if fx.is_chunk() {
        if plugin.fx_chunk().is_none() && plugin.fx_plugin_id() == 0 {
            return Err(
                "Only a VST2 plugin running inside LYNX SHARE can read this preset (it holds the plugin's own data)."
                    .to_owned(),
            );
        }
        plugin.set_state(&fx.chunk)?;
        if fx.kind == FxKind::ChunkBank
            && fx.current_program > 0
            && fx.current_program < plugin.num_programs()
        {
            plugin.set_program(fx.current_program);
        }
        return Ok(());
    }
    let expected = plugin.parameter_count();
    if fx.programs.is_empty() || fx.programs[0].params.len() != expected {
        return Err(format!(
            "This preset has {} parameters, the plugin {}.",
            fx.programs.first().map_or(0, |p| p.params.len()),
            expected
        ));
    }
    if fx.kind == FxKind::ParamBank && plugin.num_programs() > 1 {
        let n = plugin.num_programs().min(fx.programs.len() as i32);
        for p in 0..n {
            plugin.set_program(p);
            set_params(plugin, &fx.programs[p as usize].params.clone());
        }
        let at = fx.current_program.clamp(0, plugin.num_programs() - 1);
        plugin.set_program(at);
    } else {
        set_params(plugin, &fx.programs[0].params.clone());
    }
    Ok(())
}

fn param_values(plugin: &dyn HostedPlugin) -> Vec<f32> {
    (0..plugin.parameter_count()).map(|i| plugin.parameter(i)).collect()
}

/// Writes the plugin's settings to `path` in the format its extension names. The preset name is
/// the file's stem, the plugin id/format come from the plugin (empty when it has none).
pub fn save(store: &mut dyn PresetStore, path: &str, plugin: &dyn HostedPlugin) -> Result<(), String> {
    let mut meta = PresetMeta { name: stem(path), ..Default::default() };
    meta.plugin_id = plugin.id();
    meta.format = plugin.format_name();
    save_with_meta(store, path, plugin, &meta)
}

pub fn save_with_meta(
    store: &mut dyn PresetStore,
    path: &str,
    plugin: &dyn HostedPlugin,
    meta: &PresetMeta,
) -> Result<(), String> {
    let format = format_of(path).ok_or_else(|| text_for(LoadError::NotAPluginPreset).to_owned())?;
    let bytes = match format {
        PresetFormat::LynxPreset => {
            let state = plugin.state();
            if state.is_empty() {
                return Err("The file could not be written.".to_owned());
            }
            preset_container::to_text(&Preset {
                name: meta.name.clone(),
                plugin_name: plugin.name(),
                plugin_id: meta.plugin_id.clone(),
                format: meta.format.clone(),
                state,
            })
            .into_bytes()
        }
        PresetFormat::Fxp | PresetFormat::Fxb => save_fx(plugin, format == PresetFormat::Fxb, &meta.name)?,
        PresetFormat::VstPreset => {
            let state = plugin.state();
            if state.is_empty() {
                return Err("The file could not be written.".to_owned());
            }
            state
        }
    };
    if bytes.is_empty() || !store.write(path, &bytes) {
        return Err("The file could not be written.".to_owned());
    }
    Ok(())
}

fn save_fx(plugin: &dyn HostedPlugin, bank: bool, name: &str) -> Result<Vec<u8>, String> {
    if plugin.fx_plugin_id() == 0 {
        return Err("Only VST2 plugins running inside LYNX SHARE save .fxp / .fxb files.".to_owned());
    }
    // The trait reads one plugin snapshot; a param bank of a multi-program plugin needs the
    // host to step programs, which the default `fx_bank_programs` hook does through set_program
    // on a cloneable snapshot value — here the caller passes the plugin mutably via save_fx_mut
    // when it wants a bank. save() keeps the single-program snapshot (the C++ bank of one).
    let _ = bank;
    let mut fx = FxFile {
        plugin_id: plugin.fx_plugin_id(),
        plugin_version: plugin.fx_version(),
        current_program: plugin.current_program().max(0),
        ..Default::default()
    };
    if let Some(chunk) = plugin.fx_chunk() {
        fx.kind = if bank { FxKind::ChunkBank } else { FxKind::ChunkProgram };
        fx.program_name = name.to_owned();
        fx.bank_programs = plugin.num_programs();
        fx.chunk = chunk;
    } else if !bank {
        fx.kind = FxKind::ParamProgram;
        fx.programs.push(FxProgram { name: name.to_owned(), params: param_values(plugin) });
    } else {
        fx.kind = FxKind::ParamBank;
        fx.programs.push(FxProgram { name: name.to_owned(), params: param_values(plugin) });
    }
    Ok(preset_container::write_fx(&fx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hosts::HostedPlugin;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Memory(BTreeMap<String, Vec<u8>>);

    impl PresetStore for Memory {
        fn list_files(&self, _folder: &str) -> Vec<String> {
            self.0.keys().cloned().collect()
        }
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            self.0.get(path).cloned()
        }
        fn write(&mut self, path: &str, bytes: &[u8]) -> bool {
            self.0.insert(path.to_owned(), bytes.to_vec());
            true
        }
    }

    #[derive(Default)]
    struct Plugin {
        state: Vec<u8>,
        loaded: Vec<u8>,
        params: Vec<f32>,
        program: i32,
    }

    impl HostedPlugin for Plugin {
        fn name(&self) -> String {
            "Test".to_owned()
        }
        fn id(&self) -> String {
            "VST3-Test-1".to_owned()
        }
        fn format_name(&self) -> String {
            "VST3".to_owned()
        }
        fn num_programs(&self) -> i32 {
            1
        }
        fn program_name(&self, _program: i32) -> String {
            String::new()
        }
        fn set_program(&mut self, program: i32) {
            self.program = program;
        }
        fn current_program(&self) -> i32 {
            self.program
        }
        fn parameter_count(&self) -> usize {
            self.params.len()
        }
        fn parameter(&self, index: usize) -> f32 {
            self.params[index]
        }
        fn parameter_automatable(&self, _index: usize) -> bool {
            false
        }
        fn set_parameter(&mut self, index: usize, value: f32) {
            self.params[index] = value;
        }
        fn state(&self) -> Vec<u8> {
            self.state.clone()
        }
        fn set_state(&mut self, state: &[u8]) -> Result<(), String> {
            self.loaded = state.to_vec();
            self.state = state.to_vec();
            Ok(())
        }
        fn fx_plugin_id(&self) -> i32 {
            preset_container::four_cc(b"Test")
        }
    }

    fn container(name: &str, plugin: &str, id: &str, state: &[u8]) -> Vec<u8> {
        preset_container::to_text(&Preset {
            name: name.into(),
            plugin_name: plugin.into(),
            plugin_id: id.into(),
            format: "VST3".into(),
            state: state.to_vec(),
        })
        .into_bytes()
    }

    #[test]
    fn save_then_load_round_trips_the_container() {
        let mut store = Memory::default();
        let mut plugin = Plugin { state: vec![1, 2, 3, 4], ..Default::default() };
        assert_eq!(save(&mut store, "/p/a.lynxpreset", &plugin), Ok(()));
        let saved = preset_container::from_text(std::str::from_utf8(&store.0["/p/a.lynxpreset"]).unwrap()).unwrap();
        assert_eq!(saved.name, "a");
        assert_eq!(saved.plugin_name, "Test");
        assert_eq!(saved.plugin_id, "VST3-Test-1");
        assert_eq!(saved.format, "VST3");
        assert_eq!(saved.state, vec![1, 2, 3, 4]);
        plugin.state.clear();
        assert_eq!(load(&store, "/p/a.lynxpreset", &mut plugin), Ok(PresetFormat::LynxPreset));
        assert_eq!(plugin.loaded, vec![1, 2, 3, 4]);
        // another plugin's preset (id and name differ) is refused with its owner's name
        store.0.insert("/p/b.lynxpreset".to_owned(), container("b", "Other", "VST3-Other-9", b"x"));
        assert_eq!(
            load(&store, "/p/b.lynxpreset", &mut Plugin::default()),
            Err("This preset belongs to Other.".to_owned())
        );
        // the same plugin name rescues a moved id, as in the C++
        store.0.insert("/p/c.lynxpreset".to_owned(), container("c", "Test", "VST3-Other-9", b"y"));
        assert_eq!(load(&store, "/p/c.lynxpreset", &mut plugin), Ok(PresetFormat::LynxPreset));
        assert_eq!(plugin.loaded, b"y");
        // other formats are the plugin's own bytes
        plugin.state = vec![9, 8];
        assert_eq!(save(&mut store, "/p/a.vstpreset", &plugin), Ok(()));
        assert_eq!(store.0["/p/a.vstpreset"], vec![9, 8]);
        assert_eq!(load(&store, "/p/a.vstpreset", &mut plugin), Ok(PresetFormat::VstPreset));
        assert_eq!(plugin.loaded, vec![9, 8]);
    }

    #[test]
    fn fxp_round_trips_parameters_and_banks() {
        let mut store = Memory::default();
        let mut plugin = Plugin { params: vec![0.1, 0.5, 1.0], ..Default::default() };
        assert_eq!(save(&mut store, "/p/a.fxp", &plugin), Ok(()));
        let fx = preset_container::parse_fx(&store.0["/p/a.fxp"]).unwrap();
        assert_eq!(fx.kind, FxKind::ParamProgram);
        assert_eq!(fx.programs[0].params, vec![0.1, 0.5, 1.0]);
        plugin.params = vec![0.0; 3];
        assert_eq!(load(&store, "/p/a.fxp", &mut plugin), Ok(PresetFormat::Fxp));
        assert_eq!(plugin.params, vec![0.1, 0.5, 1.0]);
        // a corrupt .fxp and a parameter-count mismatch are refused
        store.0.insert("/p/bad.fxp".to_owned(), b"not a preset".to_vec());
        assert!(load(&store, "/p/bad.fxp", &mut plugin).unwrap_err().contains("not a VST2 preset"));
        let mut other = Plugin { params: vec![0.0, 0.0], ..Default::default() };
        assert_eq!(
            load(&store, "/p/a.fxp", &mut other),
            Err("This preset has 3 parameters, the plugin 2.".to_owned())
        );
        // a non-VST2 plugin cannot save .fxp
        struct NoFx(Plugin);
        impl HostedPlugin for NoFx {
            fn name(&self) -> String { self.0.name() }
            fn num_programs(&self) -> i32 { 1 }
            fn program_name(&self, _p: i32) -> String { String::new() }
            fn set_program(&mut self, _p: i32) {}
            fn parameter_count(&self) -> usize { 0 }
            fn parameter(&self, _i: usize) -> f32 { 0.0 }
            fn parameter_automatable(&self, _i: usize) -> bool { false }
            fn set_parameter(&mut self, _i: usize, _v: f32) {}
            fn state(&self) -> Vec<u8> { vec![1] }
            fn set_state(&mut self, _s: &[u8]) -> Result<(), String> { Ok(()) }
        }
        assert_eq!(
            save(&mut store, "/p/x.fxp", &NoFx(Plugin::default())),
            Err("Only VST2 plugins running inside LYNX SHARE save .fxp / .fxb files.".to_owned())
        );
    }

    #[test]
    fn bad_files_are_refused() {
        let mut store = Memory::default();
        let plugin = Plugin { state: vec![1], ..Default::default() };
        assert_eq!(
            save(&mut store, "/p/a.txt", &plugin),
            Err("This file is not a plugin preset.".to_owned())
        );
        assert_eq!(
            load(&store, "/p/a.lynxpreset", &mut Plugin::default()),
            Err("The file could not be read.".to_owned())
        );
        // a bare header + raw bytes is no longer a preset: the payload is base64 in a state section
        store.0.insert("/p/b.lynxpreset".to_owned(), b"LYNX plugin preset 1\npad".to_vec());
        assert_eq!(
            load(&store, "/p/b.lynxpreset", &mut Plugin::default()),
            Err("This file is not a plugin preset.".to_owned())
        );
        // a plugin that refuses its state says why
        struct Refusing(Plugin);
        impl HostedPlugin for Refusing {
            fn name(&self) -> String { String::new() }
            fn num_programs(&self) -> i32 { 1 }
            fn program_name(&self, _p: i32) -> String { String::new() }
            fn set_program(&mut self, _p: i32) {}
            fn parameter_count(&self) -> usize { 0 }
            fn parameter(&self, _i: usize) -> f32 { 0.0 }
            fn parameter_automatable(&self, _i: usize) -> bool { false }
            fn set_parameter(&mut self, _i: usize, _v: f32) {}
            fn state(&self) -> Vec<u8> { Vec::new() }
            fn set_state(&mut self, _s: &[u8]) -> Result<(), String> { Err("This preset belongs to Other.".to_owned()) }
        }
        store.0.insert("/p/c.lynxpreset".to_owned(), container("c", "", "", b"x"));
        assert_eq!(load(&store, "/p/c.lynxpreset", &mut Refusing(Plugin::default())), Err("This preset belongs to Other.".to_owned()));
        assert_eq!(save(&mut store, "/p/e.lynxpreset", &Refusing(Plugin::default())), Err("The file could not be written.".to_owned()));
    }
}
