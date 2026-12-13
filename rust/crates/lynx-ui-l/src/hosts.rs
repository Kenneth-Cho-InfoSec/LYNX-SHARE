//! The host side of the engine-bound panels and the preset bar, behind traits.
//!
//! The panels in `PluginsOffPanel.cpp`, `PluginMonitorWindow.cpp` and `PluginPresetMenu.cpp` are
//! JUCE components on an `AudioEngine` and a hosted plugin. Their state machines are here, with
//! the engine / plugin / file access as traits so they run and test without the host.

use crate::off_panel::{self, Use};
use crate::preset_mix;
use crate::presets::{self, Entry};

// --- "Third-party plugins are off" -------------------------------------------------------------------

/// What `PluginsOffPanel` asks the engine.
pub trait PluginsOffHost {
    fn uses(&self) -> Vec<Use>;
    /// the host's load failures ("name: reason")
    fn failures(&self) -> Vec<String>;
    fn plugins_off(&self) -> bool;
    /// Switch a plugin on by id (`None`: every one still off), creating its slots from the
    /// settings kept in the project.
    fn switch_plugin_on(&mut self, id: Option<&str>);
}

/// The panel's rows, selection and buttons.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginsOffState {
    pub uses: Vec<Use>,
    pub failed: Vec<String>,
    pub plugins_off: bool,
    /// the row chosen, -1 none
    pub selected: i32,
}

impl PluginsOffState {
    /// Read the engine again, keeping the selection by plugin id. Returns whether anything changed.
    pub fn refresh(&mut self, host: &dyn PluginsOffHost) -> bool {
        let fresh = host.uses();
        let failures = host.failures();
        let off = host.plugins_off();
        if fresh == self.uses && failures == self.failed && off == self.plugins_off {
            return false;
        }
        let selected_id = if self.selected >= 0 && (self.selected as usize) < self.uses.len() {
            Some(self.uses[self.selected as usize].id.clone())
        } else {
            None
        };
        self.uses = fresh;
        self.failed = failures;
        self.plugins_off = off;
        self.selected = selected_id
            .and_then(|id| self.uses.iter().position(|u| u.id == id))
            .map(|i| i as i32)
            .unwrap_or(-1);
        true
    }

    pub fn select(&mut self, row: i32) {
        self.selected = if row >= 0 && (row as usize) < self.uses.len() { row } else { -1 };
    }

    pub fn can_switch_on(&self) -> bool {
        off_panel::can_switch_on(&self.uses, self.selected)
    }

    pub fn can_switch_all(&self) -> bool {
        off_panel::can_switch_all(&self.uses)
    }

    /// Switch the chosen plugin on; false when it cannot.
    pub fn switch_on(&mut self, host: &mut dyn PluginsOffHost) -> bool {
        if !self.can_switch_on() {
            return false;
        }
        let id = self.uses[self.selected as usize].id.clone();
        host.switch_plugin_on(Some(&id));
        self.refresh(host);
        true
    }

    /// Switch every plugin that is still off.
    pub fn switch_all(&mut self, host: &mut dyn PluginsOffHost) -> bool {
        if !self.can_switch_all() {
            return false;
        }
        host.switch_plugin_on(None);
        self.refresh(host);
        true
    }
}

// --- the plugin performance monitor ------------------------------------------------------------------

/// One measured row (`perfmon::Row`), as the table shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorRow {
    /// an instrument or effect slot (not the engine's own work)
    pub plugin: bool,
    pub name: String,
    pub place: String,
    pub current: f64,
    pub average: f64,
    pub peak: f64,
    pub longest_ms: f64,
    pub spikes: u64,
}

/// What the monitor window asks the engine.
pub trait MonitorHost {
    fn rows(&self, search: &str, sort: MonitorSort) -> Vec<MonitorRow>;
    fn dropout_info(&self) -> crate::dropouts::DropoutInfo;
}

/// The real monitor behind [`MonitorHost`]: the `core/PluginMonitor.h` model
/// ([`crate::perfmon::Monitor`]) fed with the rack's counters, plus the dropout info.
#[derive(Clone, Debug, Default)]
pub struct PerfmonMonitorHost {
    pub monitor: crate::perfmon::Monitor,
    pub dropout: crate::dropouts::DropoutInfo,
}

impl PerfmonMonitorHost {
    pub fn update(
        &mut self,
        list: &[crate::perfmon::Source],
        busy: &[u64],
        audio_ns: u64,
        wall_ns: u64,
        calls: Option<&crate::perfmon::CallStats>,
    ) {
        self.monitor.update(list, busy, audio_ns, wall_ns, calls);
    }

    pub fn reset(&mut self) {
        self.monitor.reset();
    }

    /// One panel tick (`PluginMonitorPanel::timerCallback`): reset on the play edge when
    /// asked, frozen keeps the numbers; returns whether the counters were consumed.
    pub fn tick(
        &mut self,
        state: &mut MonitorState,
        playing: bool,
        list: &[crate::perfmon::Source],
        busy: &[u64],
        audio_ns: u64,
        wall_ns: u64,
        calls: Option<&crate::perfmon::CallStats>,
    ) -> bool {
        if playing && !state.was_playing && state.reset_on_play {
            self.monitor.reset();
        }
        state.was_playing = playing;
        if state.frozen {
            return false;
        }
        self.update(list, busy, audio_ns, wall_ns, calls);
        state.rows = MonitorState::filter_plugin_rows(self.rows(&state.search, state.sort), state.plugins_only);
        true
    }

    pub fn total_text(&self) -> String {
        format!(
            "Whole rack: {} (peak {})",
            crate::monitor::percent(self.monitor.rack_current()),
            crate::monitor::percent(self.monitor.rack_peak())
        )
    }
}

impl MonitorHost for PerfmonMonitorHost {
    fn rows(&self, search: &str, sort: MonitorSort) -> Vec<MonitorRow> {
        self.monitor
            .rows(search, sort.into())
            .into_iter()
            .map(|r| MonitorRow {
                plugin: r.source.plugin,
                name: r.source.name,
                place: r.source.where_,
                current: r.current,
                average: r.average,
                peak: r.peak,
                longest_ms: r.longest_ms,
                spikes: r.spikes,
            })
            .collect()
    }
    fn dropout_info(&self) -> crate::dropouts::DropoutInfo {
        self.dropout.clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MonitorSort {
    #[default]
    Current,
    Name,
    Average,
    Peak,
    Longest,
    Spikes,
}

impl From<MonitorSort> for crate::perfmon::SortBy {
    fn from(sort: MonitorSort) -> Self {
        match sort {
            MonitorSort::Current => Self::Current,
            MonitorSort::Name => Self::Name,
            MonitorSort::Average => Self::Average,
            MonitorSort::Peak => Self::Peak,
            MonitorSort::Longest => Self::Longest,
            MonitorSort::Spikes => Self::Spikes,
        }
    }
}

/// The monitor window's list state.
#[derive(Clone, Debug, PartialEq)]
pub struct MonitorState {
    pub search: String,
    pub sort: MonitorSort,
    /// "Plugins only": the engine's own rows left out
    pub plugins_only: bool,
    /// "Freeze": stops updating the numbers
    pub frozen: bool,
    /// "Reset on play" (on by default in the C++ panel)
    pub reset_on_play: bool,
    pub was_playing: bool,
    pub rows: Vec<MonitorRow>,
}

impl Default for MonitorState {
    fn default() -> Self {
        Self {
            search: String::new(),
            sort: MonitorSort::default(),
            plugins_only: false,
            frozen: false,
            reset_on_play: true,
            was_playing: false,
            rows: Vec::new(),
        }
    }
}

impl MonitorState {
    /// FL's filter: with "Plugins only", rows that are not a plugin slot are removed.
    pub fn filter_plugin_rows(rows: Vec<MonitorRow>, plugins_only: bool) -> Vec<MonitorRow> {
        if plugins_only { rows.into_iter().filter(|r| r.plugin).collect() } else { rows }
    }

    pub fn refresh(&mut self, host: &dyn MonitorHost) {
        if self.frozen {
            return;
        }
        self.rows = Self::filter_plugin_rows(host.rows(&self.search, self.sort), self.plugins_only);
    }

    pub fn dropout_text(&self, host: &dyn MonitorHost) -> String {
        crate::monitor::describe_dropout_info(&host.dropout_info())
    }
}

// --- the preset bar ----------------------------------------------------------------------------------

/// What the preset bar needs from a hosted plugin.
pub trait HostedPlugin {
    fn name(&self) -> String;
    fn num_programs(&self) -> i32;
    fn program_name(&self, program: i32) -> String;
    fn set_program(&mut self, program: i32);
    fn parameter_count(&self) -> usize;
    fn parameter(&self, index: usize) -> f32;
    fn parameter_automatable(&self, index: usize) -> bool;
    fn set_parameter(&mut self, index: usize, value: f32);
    /// The plugin's stable id (PluginRef id), empty when unknown.
    fn id(&self) -> String {
        String::new()
    }
    /// The plugin format name ("VST3", "CLAP"...), empty when unknown.
    fn format_name(&self) -> String {
        String::new()
    }
    fn current_program(&self) -> i32 {
        0
    }
    /// The VST2 unique id, 0 when this host is not a VST2 plugin.
    fn fx_plugin_id(&self) -> i32 {
        0
    }
    fn fx_version(&self) -> i32 {
        0
    }
    /// The plugin's opaque VST2 chunk, when it has one and can vend it.
    fn fx_chunk(&self) -> Option<Vec<u8>> {
        None
    }
    /// The plugin's current settings, as a preset file keeps them.
    fn state(&self) -> Vec<u8>;
    /// Restores settings from a preset file.
    fn set_state(&mut self, state: &[u8]) -> Result<(), String>;
}

/// What applying one entry did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    Loaded,
    Failed(String),
}

/// The preset bar's state: the list, what is shown now.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetApplier {
    pub entries: Vec<Entry>,
    pub current_program: i32,
    pub current_file: Option<String>,
    pub current_name: String,
}

impl Default for PresetApplier {
    fn default() -> Self {
        Self { entries: Vec::new(), current_program: -1, current_file: None, current_name: String::new() }
    }
}

impl PresetApplier {
    pub fn reload(&mut self, plugin: &dyn HostedPlugin, files: &[String]) {
        let programs: Vec<String> = if plugin.num_programs() > 1 {
            (0..plugin.num_programs()).map(|i| plugin.program_name(i)).collect()
        } else {
            Vec::new()
        };
        self.entries = presets::entries(&programs, files);
    }

    pub fn index(&self) -> i32 {
        presets::current_index(&self.entries, self.current_program, self.current_file.as_deref())
    }

    /// ◀ ▶: steps from what is shown (or from the first / last), wrapping; returns FL's "n / N"
    /// hint after applying.
    pub fn step(
        &mut self,
        store: &dyn crate::presets::PresetStore,
        plugin: &mut dyn HostedPlugin,
        delta: i32,
        hybridize: bool,
        seed: u32,
    ) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        let at = presets::step_index(self.index(), delta, self.entries.len() as i32);
        if at < 0 {
            return None;
        }
        if self.apply(store, plugin, at as usize, hybridize, seed) != ApplyOutcome::Loaded {
            return None;
        }
        Some(presets::position_text(at, self.entries.len() as i32))
    }

    /// Applies one entry: a factory program, or a user preset file.
    pub fn apply(
        &mut self,
        store: &dyn crate::presets::PresetStore,
        plugin: &mut dyn HostedPlugin,
        index: usize,
        hybridize: bool,
        seed: u32,
    ) -> ApplyOutcome {
        let Some(entry) = self.entries.get(index).cloned() else {
            return ApplyOutcome::Failed("No preset there.".to_owned());
        };
        // FL's Hybridize: the parameters as they were, half of them put back after the preset loads
        let before: Vec<f32> = if hybridize {
            (0..plugin.parameter_count()).map(|i| plugin.parameter(i)).collect()
        } else {
            Vec::new()
        };
        if entry.program >= 0 {
            plugin.set_program(entry.program);
            self.current_program = entry.program;
            self.current_file = None;
        } else {
            let Some(file) = entry.file.clone() else {
                return ApplyOutcome::Failed("No preset file.".to_owned());
            };
            if let Err(error) = crate::preset_io::load(store, &file, plugin) {
                return ApplyOutcome::Failed(error);
            }
            self.current_program = -1;
            self.current_file = Some(file);
        }
        self.current_name = entry.name;
        if hybridize && !before.is_empty() {
            let mut seed = seed;
            for (i, value) in before.iter().enumerate().take(plugin.parameter_count()) {
                if plugin.parameter_automatable(i) && preset_mix::next(&mut seed) < 0.5 {
                    plugin.set_parameter(i, *value);
                }
            }
        }
        ApplyOutcome::Loaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::PresetStore;

    #[derive(Default)]
    struct OffHost {
        uses: Vec<Use>,
        failed: Vec<String>,
        off: bool,
        switched: Vec<Option<String>>,
    }

    impl PluginsOffHost for OffHost {
        fn uses(&self) -> Vec<Use> {
            self.uses.clone()
        }
        fn failures(&self) -> Vec<String> {
            self.failed.clone()
        }
        fn plugins_off(&self) -> bool {
            self.off
        }
        fn switch_plugin_on(&mut self, id: Option<&str>) {
            self.switched.push(id.map(str::to_owned));
            for u in &mut self.uses {
                if id.is_none() || id == Some(u.id.as_str()) {
                    u.off = false;
                }
            }
        }
    }

    fn use_(id: &str) -> Use {
        Use { id: id.to_owned(), name: id.to_owned(), off: true, ..Default::default() }
    }

    #[test]
    fn the_off_panel_keeps_its_selection_and_switches_one_or_all() {
        let mut host = OffHost { uses: vec![use_("a"), use_("b")], off: true, ..Default::default() };
        let mut state = PluginsOffState::default();
        assert!(state.refresh(&host));
        assert!(!state.refresh(&host)); // nothing changed
        state.select(1);
        assert!(state.can_switch_on());
        assert!(state.switch_on(&mut host));
        assert_eq!(host.switched, vec![Some("b".to_owned())]);
        assert_eq!(state.selected, 1); // the same plugin, its row kept
        assert_eq!(state.uses[1].off, false);
        assert!(state.can_switch_all());
        assert!(state.switch_all(&mut host));
        assert_eq!(host.switched, vec![Some("b".to_owned()), None]);
        assert!(!state.can_switch_all());
        state.select(9);
        assert!(!state.can_switch_on());
        assert!(!state.switch_on(&mut host));
    }

    #[test]
    fn plugins_only_filters_the_monitor() {
        let rows = vec![
            MonitorRow { plugin: true, name: "Serum".to_owned(), ..Default::default() },
            MonitorRow { plugin: false, name: "engine".to_owned(), ..Default::default() },
        ];
        assert_eq!(MonitorState::filter_plugin_rows(rows.clone(), true).len(), 1);
        assert_eq!(MonitorState::filter_plugin_rows(rows, false).len(), 2);
    }

    #[derive(Default)]
    struct FakePlugin {
        parameters: Vec<f32>,
        program: i32,
        loaded: Vec<String>,
        state: Vec<u8>,
        fail: bool,
    }

    impl HostedPlugin for FakePlugin {
        fn name(&self) -> String {
            "Surge XT".to_owned()
        }
        fn num_programs(&self) -> i32 {
            3
        }
        fn program_name(&self, program: i32) -> String {
            format!("Program {}", program + 1)
        }
        fn set_program(&mut self, program: i32) {
            self.program = program;
            // a program change rewrites the parameters
            for (i, p) in self.parameters.iter_mut().enumerate() {
                *p = 1000.0 + i as f32;
            }
        }
        fn parameter_count(&self) -> usize {
            self.parameters.len()
        }
        fn parameter(&self, index: usize) -> f32 {
            self.parameters[index]
        }
        fn parameter_automatable(&self, _index: usize) -> bool {
            true
        }
        fn set_parameter(&mut self, index: usize, value: f32) {
            self.parameters[index] = value;
        }
        fn state(&self) -> Vec<u8> {
            self.state.clone()
        }
        fn set_state(&mut self, state: &[u8]) -> Result<(), String> {
            if self.fail {
                return Err("This file is not a plugin preset.".to_owned());
            }
            self.loaded.push(String::from_utf8_lossy(state).into_owned());
            self.state = state.to_vec();
            Ok(())
        }
    }

    struct Memory(std::collections::BTreeMap<String, Vec<u8>>);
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

    #[test]
    fn the_preset_bar_steps_and_hybridizes() {
        let mut store = Memory(Default::default());
        store.0.insert(
            "/p/Pad.lynxpreset".to_owned(),
            crate::preset_container::to_text(&crate::preset_container::Preset {
                name: "Pad".into(),
                plugin_name: "Surge XT".into(),
                plugin_id: String::new(),
                format: String::new(),
                state: b"pad".to_vec(),
            })
            .into_bytes(),
        );
        let mut plugin = FakePlugin::default();
        let mut applier = PresetApplier::default();
        applier.reload(&plugin, &["/p/Pad.lynxpreset".to_owned()]);
        assert_eq!(applier.entries.len(), 4); // 3 programs + 1 file
        assert_eq!(applier.step(&store, &mut plugin, 1, false, 0), Some("1 / 4".to_owned()));
        assert_eq!(plugin.program, 0);
        assert_eq!(applier.current_name, "Program 1");
        assert_eq!(applier.step(&store, &mut plugin, 1, false, 0), Some("2 / 4".to_owned()));
        assert_eq!(applier.step(&store, &mut plugin, -2, false, 0), Some("4 / 4".to_owned())); // wraps to the file
        assert_eq!(plugin.loaded, vec!["pad".to_owned()]);
        assert_eq!(applier.current_file.as_deref(), Some("/p/Pad.lynxpreset"));
        assert_eq!(applier.current_name, "Pad");

        // a failing load reports its reason and does not move
        plugin.fail = true;
        assert_eq!(
            applier.apply(&store, &mut plugin, 3, false, 0),
            ApplyOutcome::Failed("This file is not a plugin preset.".to_owned())
        );

        // Hybridize keeps about half the parameters from before
        plugin.parameters = (0..100).map(|i| i as f32).collect();
        let before = plugin.parameters.clone();
        assert_eq!(applier.apply(&store, &mut plugin, 0, true, 99), ApplyOutcome::Loaded);
        let kept = (0..100).filter(|&i| plugin.parameters[i] == before[i]).count();
        assert!(kept > 20 && kept < 80, "kept {kept}");
    }
}
