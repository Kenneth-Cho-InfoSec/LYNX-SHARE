//! The plugin-instance access the window code needs, behind a documented trait, with the parameter rules on top.
//!
//! The real host wraps a JUCE `AudioPluginInstance`; [`FakePlugin`] drives the tests.

/// What the preset bar and the wrapper ask of a running plugin.
pub trait PluginAccess {
    /// How many parameters it has.
    fn param_count(&self, plugin: u64) -> usize;
    /// A parameter's value, 0..1.
    fn param_value(&self, plugin: u64, index: usize) -> f32;
    /// Sets a parameter's value (the caller clamps to 0..1).
    fn set_param(&mut self, plugin: u64, index: usize, value: f32);
    /// Whether a parameter can be automated (Randomize and Hybridize only touch those).
    fn is_automatable(&self, plugin: u64, index: usize) -> bool;
    /// The plugin's own programs.
    fn num_programs(&self, plugin: u64) -> i32;
    fn program_name(&self, plugin: u64, program: i32) -> String;
    fn set_program(&mut self, plugin: u64, program: i32);
    fn is_instrument(&self, plugin: u64) -> bool;
    /// The VST2 unique id, when it is an in-process VST2.
    fn vst2_unique_id(&self, plugin: u64) -> Option<i32>;
}

/// Sets parameter values, at most as many as both the plugin and `values` have, each clamped to 0..1.
pub fn set_params(access: &mut dyn PluginAccess, plugin: u64, values: &[f32]) {
    for i in 0..access.param_count(plugin).min(values.len()) {
        access.set_param(plugin, i, values[i].clamp(0.0, 1.0));
    }
}

/// Every parameter value, in order.
pub fn param_values(access: &dyn PluginAccess, plugin: u64) -> Vec<f32> {
    (0..access.param_count(plugin)).map(|i| access.param_value(plugin, i)).collect()
}

/// FL's Presets › Randomize: a random value to every automatable parameter. `random` returns 0..1.
pub fn randomize(access: &mut dyn PluginAccess, plugin: u64, mut random: impl FnMut() -> f32) {
    for i in 0..access.param_count(plugin) {
        if access.is_automatable(plugin, i) {
            access.set_param(plugin, i, random().clamp(0.0, 1.0));
        }
    }
}

/// FL's Presets › Hybridize: after a preset loads, half of the automatable parameters get their previous value back.
/// `pick` chooses which (`true` = keep the old one).
pub fn hybridize(access: &mut dyn PluginAccess, plugin: u64, before: &[f32], mut pick: impl FnMut() -> bool) {
    for i in 0..access.param_count(plugin).min(before.len()) {
        if access.is_automatable(plugin, i) && pick() {
            access.set_param(plugin, i, before[i].clamp(0.0, 1.0));
        }
    }
}

/// One row of the preset bar (as `plugin_preset_menu::Entry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    Program(i32),
    File(String),
}

/// What applying a preset row did: a program was chosen or a file must be loaded by the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    Program,
    File(String),
    Nothing,
}

/// Applies a row: a program is set here; a file is handed back to the host's loader.
pub fn apply(access: &mut dyn PluginAccess, plugin: u64, program: Option<i32>, file: Option<&str>) -> Applied {
    if let Some(program) = program {
        if program >= 0 && program < access.num_programs(plugin) {
            access.set_program(plugin, program);
            return Applied::Program;
        }
    }
    if let Some(file) = file {
        return Applied::File(file.to_string());
    }
    Applied::Nothing
}

/// A plugin in memory, for the tests.
#[derive(Clone, Debug, Default)]
pub struct FakePlugin {
    pub params: Vec<(f32, bool)>, // value, automatable
    pub programs: Vec<String>,
    pub instrument: bool,
    pub vst2_unique_id: Option<i32>,
    pub current_program: i32,
}

impl FakePlugin {
    pub fn new(params: &[(f32, bool)], programs: &[&str]) -> Self {
        Self {
            params: params.to_vec(),
            programs: programs.iter().map(|s| s.to_string()).collect(),
            current_program: 0,
            ..Default::default()
        }
    }
}

impl PluginAccess for FakePlugin {
    fn param_count(&self, _plugin: u64) -> usize {
        self.params.len()
    }
    fn param_value(&self, _plugin: u64, index: usize) -> f32 {
        self.params[index].0
    }
    fn set_param(&mut self, _plugin: u64, index: usize, value: f32) {
        self.params[index].0 = value;
    }
    fn is_automatable(&self, _plugin: u64, index: usize) -> bool {
        self.params[index].1
    }
    fn num_programs(&self, _plugin: u64) -> i32 {
        self.programs.len() as i32
    }
    fn program_name(&self, _plugin: u64, program: i32) -> String {
        self.programs.get(program as usize).cloned().unwrap_or_default()
    }
    fn set_program(&mut self, _plugin: u64, program: i32) {
        self.current_program = program;
    }
    fn is_instrument(&self, _plugin: u64) -> bool {
        self.instrument
    }
    fn vst2_unique_id(&self, _plugin: u64) -> Option<i32> {
        self.vst2_unique_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameter_values_are_clamped_and_paired() {
        let mut p = FakePlugin::new(&[(0.2, true), (0.4, false), (0.6, true)], &[]);
        set_params(&mut p, 0, &[1.5, -1.0, 0.3, 0.9]); // the fourth has no parameter
        assert_eq!(param_values(&p, 0), vec![1.0, 0.0, 0.3]);
        set_params(&mut p, 0, &[0.5]);
        assert_eq!(param_values(&p, 0), vec![0.5, 0.0, 0.3]);
    }

    #[test]
    fn randomize_and_hybridize_only_touch_automatable_parameters() {
        let mut p = FakePlugin::new(&[(0.1, true), (0.2, false), (0.3, true)], &[]);
        randomize(&mut p, 0, || 0.9);
        assert_eq!(param_values(&p, 0), vec![0.9, 0.2, 0.9]);

        let before = vec![0.1, 0.2, 0.3];
        set_params(&mut p, 0, &[0.7, 0.8, 0.9]);
        let mut answers = [true, true, true].into_iter();
        hybridize(&mut p, 0, &before, || answers.next().unwrap_or(false));
        // the automatable ones go back, the middle one stays
        assert_eq!(param_values(&p, 0), vec![0.1, 0.8, 0.3]);
    }

    #[test]
    fn applying_a_program_or_a_file() {
        let mut p = FakePlugin::new(&[], &["Init", "Bass"]);
        assert_eq!(apply(&mut p, 0, Some(1), None), Applied::Program);
        assert_eq!(p.current_program, 1);
        assert_eq!(apply(&mut p, 0, Some(5), None), Applied::Nothing);
        assert_eq!(apply(&mut p, 0, None, Some("/x/A.fxp")), Applied::File("/x/A.fxp".into()));
        assert_eq!(apply(&mut p, 0, Some(-1), Some("/x/A.fxp")), Applied::File("/x/A.fxp".into()));
        assert_eq!(apply(&mut p, 0, None, None), Applied::Nothing);
    }
}
