//! Slice of `src/ui/SettingsPages.cpp` + `SettingsPages.h`: the Settings › General options model and
//! the clamps the page applies when it loads them (each combo box only holds its own range). The
//! pages themselves stay host glue; the autosave choices are `lynx-core`'s preferences.

use lynx_core::preferences::{clamp_autosave_keep, clamp_autosave_minutes, DEFAULT_AUTOSAVE_KEEP, DEFAULT_AUTOSAVE_MINUTES, DEFAULT_UNDO_LEVELS};
use lynx_core::song::mixer::MAX_EFFECT_SLOTS;

/// Settings › General's app-wide options, with the C++ defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct GeneralOptions {
    /// i18n id ("en", "pt-BR"); empty = the platform default.
    pub language: String,
    pub bold_text: i32, // 0 off, 1 labels, 2 all
    pub text_size: i32, // percent of each text role
    pub condensed_labels: bool,
    pub ui_scale: i32, // percent
    pub compact_menus: bool,
    pub note_names: i32, // 0 English, 1 Germanic, 2 Solfège
    pub note_flats: bool,
    pub startup_project: i32, // 0 empty, 1 default template, 2 last
    pub new_track_slots: i32, // 1..=25 effect slots on new mixer tracks
    pub typing_piano: bool,
    pub layout_style: i32, // 0 Pattern workflow, 1 Clip-launch
    pub knob_wheel: i32,   // 0 always, 1 only with Ctrl, 2 never
    pub mac_menu_bar: i32, // 0 macOS menu bar, 1 both, 2 in the window
    pub undo_levels: i32,
    pub alternate_undo: bool,
    pub autosave_minutes: i32, // 0 = never
    pub autosave_keep: i32,
    pub crossfades_in_new_projects: bool,
    pub link_tracks_in_new_projects: bool,
    pub plugin_sandbox: i32, // 0 in-process, 1 per instance, 2 per vendor, 3 all together, 4 per plugin
    pub plugin_substitutes: bool,
    pub limit_editors: bool,
    pub crash_reports: i32, // 0 ask, 1 always, 2 never
    pub check_updates: bool,
    pub ui_animations: bool,
    /// −1 automatic, else a forced plugin style index.
    pub plugin_style: i32,
}

impl Default for GeneralOptions {
    fn default() -> Self {
        Self {
            language: String::new(), bold_text: 0, text_size: 100, condensed_labels: false, ui_scale: 100,
            compact_menus: true, note_names: 0, note_flats: false, startup_project: 1,
            new_track_slots: 10, typing_piano: true, layout_style: 0, knob_wheel: 0, mac_menu_bar: 0,
            undo_levels: DEFAULT_UNDO_LEVELS, alternate_undo: true,
            autosave_minutes: DEFAULT_AUTOSAVE_MINUTES, autosave_keep: DEFAULT_AUTOSAVE_KEEP,
            crossfades_in_new_projects: true, link_tracks_in_new_projects: false,
            plugin_sandbox: 0, plugin_substitutes: true, limit_editors: true,
            crash_reports: 0, check_updates: true, ui_animations: true, plugin_style: -1,
        }
    }
}

/// The page count / ids the Settings window's own pages occupy (General, Audio, MIDI, LYNX extras,
/// Link) — the page list in the window's order.
pub const SETTINGS_PAGES: [&str; 5] = ["General", "Audio", "MIDI", "LYNX extras", "Link"];

impl GeneralOptions {
    /// Clamps every ranged field to what its combo box holds (as the page does on load).
    pub fn normalized(&mut self) {
        self.bold_text = self.bold_text.clamp(0, 2);
        self.text_size = self.text_size.max(1);
        self.ui_scale = self.ui_scale.max(1);
        self.note_names = self.note_names.clamp(0, 2);
        self.startup_project = self.startup_project.clamp(0, 2);
        self.new_track_slots = self.new_track_slots.clamp(1, MAX_EFFECT_SLOTS as i32);
        self.layout_style = self.layout_style.max(0);
        self.knob_wheel = self.knob_wheel.clamp(0, 2);
        self.mac_menu_bar = self.mac_menu_bar.clamp(0, 2);
        self.undo_levels = self.undo_levels.max(0);
        self.autosave_minutes = clamp_autosave_minutes(self.autosave_minutes);
        self.autosave_keep = clamp_autosave_keep(self.autosave_keep);
        self.plugin_sandbox = self.plugin_sandbox.clamp(0, 4);
        self.crash_reports = self.crash_reports.clamp(0, 2);
        self.plugin_style = self.plugin_style.max(-1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_defaults_match_the_header() {
        let o = GeneralOptions::default();
        assert_eq!((o.text_size, o.ui_scale, o.new_track_slots, o.startup_project), (100, 100, 10, 1));
        assert!(o.compact_menus && o.typing_piano && o.alternate_undo && o.crossfades_in_new_projects);
        assert_eq!(o.undo_levels, DEFAULT_UNDO_LEVELS);
        assert_eq!((o.autosave_minutes, o.autosave_keep), (DEFAULT_AUTOSAVE_MINUTES, DEFAULT_AUTOSAVE_KEEP));
        assert_eq!(o.plugin_style, -1, "automatic");
        assert_eq!(SETTINGS_PAGES.len(), 5);
    }

    #[test]
    fn normalization_clamps_to_the_combo_ranges() {
        let mut o = GeneralOptions { bold_text: 9, note_names: -2, startup_project: 7, new_track_slots: 99,
            knob_wheel: 3, mac_menu_bar: -1, plugin_sandbox: 12, crash_reports: 5, plugin_style: -9,
            autosave_minutes: 4, autosave_keep: 500, text_size: 0, ..Default::default() };
        o.normalized();
        assert_eq!(o.bold_text, 2);
        assert_eq!(o.note_names, 0);
        assert_eq!(o.startup_project, 2);
        assert_eq!(o.new_track_slots, MAX_EFFECT_SLOTS as i32);
        assert_eq!(o.knob_wheel, 2);
        assert_eq!(o.mac_menu_bar, 0);
        assert_eq!(o.plugin_sandbox, 4);
        assert_eq!(o.crash_reports, 2);
        assert_eq!(o.plugin_style, -1);
        assert_eq!(o.autosave_minutes, 5, "clampAutosaveMinutes snaps to the interval choices");
        assert_eq!(o.autosave_keep, 100);
        assert_eq!(o.text_size, 1);
        // defaults are already normalized
        let mut d = GeneralOptions::default();
        let before = d.clone();
        d.normalized();
        assert_eq!(d, before);
    }
}
