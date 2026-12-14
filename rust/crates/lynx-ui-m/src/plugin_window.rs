//! Port of the rules of `src/ui/PluginWindow.cpp` (and `src/core/PinOnTop.h`): one window per plugin, the detached /
//! docked choice, pinning and z-order, the editor limit, the crash prompt and the parameter targets.
//!
//! The plugin instance, the JUCE editor and the window creation are the host's.

use crate::window_host::Rect;
use std::collections::BTreeMap;

/// `pinontop::toRaise`: `pinned` lists the secondary windows from back to front. Returns the windows to bring forward,
/// in order, so every pinned window ends above every window that is not. Empty when none is covered.
pub fn to_raise(pinned: &[bool]) -> Vec<usize> {
    let front_plain = pinned.iter().rposition(|&p| !p).map(|i| i as i32).unwrap_or(-1);
    (0..front_plain.max(0) as usize).filter(|&i| pinned[i]).collect()
}

/// Whether a plugin's editor can dock: docking is on, there is a dock workspace, and it is not sandboxed.
pub fn can_dock(docking_enabled: bool, has_workspace: bool, sandboxed: bool) -> bool {
    docking_enabled && has_workspace && !sandboxed
}

/// "DPI aware" off (Windows, in-process): such a window is always a window of its own.
pub fn dpi_unaware_editor(windows: bool, has_ref: bool, dpi_aware: bool, sandboxed: bool) -> bool {
    windows && has_ref && !dpi_aware && !sandboxed
}

/// Whether the editor opens detached: it can't dock, or is DPI-unaware, or the project's reference says detached.
pub fn opens_detached(can_dock: bool, dpi_unaware: bool, ref_detached: bool) -> bool {
    if !can_dock || dpi_unaware {
        return true;
    }
    ref_detached
}

/// "Pin on top" is for a detached window of an in-process plugin (not a docked one, not a separate process).
pub fn can_pin(docked: bool, sandboxed: bool) -> bool {
    !docked && !sandboxed
}

/// `canAlwaysRunSeparately`: a named plugin, not "?", not already sandboxed everywhere, not already on the list.
pub fn can_always_run_separately(plugin: &str, sandbox_enabled: bool, always_separate: bool) -> bool {
    !plugin.is_empty() && plugin != "?" && !sandbox_enabled && !always_separate
}

/// The "Plugin crashed" prompt (`CrashPrompt`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashPrompt {
    pub title: String,
    pub message: String,
    pub buttons: Vec<String>,
    pub reload: bool,
    pub separate: bool,
}

/// The crash prompt for `plugin`: Reload unless it crashed on load (its saved settings would crash it again), and
/// "Always run in a separate process" when that is offered. The host translates the texts.
pub fn crash_prompt(plugin: &str, on_load: bool, separate_offered: bool) -> CrashPrompt {
    let mut p = CrashPrompt {
        title: "Plugin crashed".into(),
        reload: !on_load,
        separate: separate_offered,
        ..Default::default()
    };
    p.message = format!(
        "{plugin} crashed and was switched off.\n\nLYNX SHARE and your project kept running (an effect is bypassed, an instrument stays silent). Save your project."
    );
    if p.reload {
        p.message.push_str(" Reload starts it again with the settings from the last save or backup.");
        p.buttons.push("Reload".into());
    }
    if p.separate {
        p.message.push_str(
            "\n\nIn a separate process a crash of the plugin cannot take LYNX SHARE down. Its window then opens on its own (it cannot be docked).",
        );
        p.buttons.push(format!("Always run {plugin} in a separate process"));
    }
    p.buttons.push("Close".into());
    p
}

/// An automation target (a channel's or an effect's parameter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    None,
    ChannelParam,
    EffectParam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutomationTarget {
    pub kind: TargetKind,
    pub index: i32,
    pub param: i32,
}

/// `allPluginParameterTargets`: every parameter of the plugin for a channel / effect target, up to the MIDI CC base.
pub fn all_parameter_targets(base: AutomationTarget, parameter_count: usize, cc_base: usize) -> Vec<AutomationTarget> {
    if !matches!(base.kind, TargetKind::ChannelParam | TargetKind::EffectParam) {
        return Vec::new();
    }
    (0..parameter_count.min(cc_base))
        .map(|param| AutomationTarget { param: param as i32, ..base })
        .collect()
}

/// What opening a plugin window did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenResult<H> {
    /// It was already open: the window came to the front.
    BroughtToFront(H),
    /// A new window was made.
    Opened(H),
}

/// The open plugin windows: one per plugin, the last used first in `open_plugins`.
#[derive(Debug)]
pub struct PluginWindows<H> {
    windows: BTreeMap<u64, H>,
    last_used: Vec<u64>,
    pinned: BTreeMap<u64, bool>,
    limit: usize,
}

impl<H: Copy> Default for PluginWindows<H> {
    fn default() -> Self {
        Self { windows: BTreeMap::new(), last_used: Vec::new(), pinned: BTreeMap::new(), limit: 25 }
    }
}

impl<H: Copy> PluginWindows<H> {
    pub fn new(limit: usize) -> Self {
        Self { limit, ..Default::default() }
    }

    pub fn is_open(&self, plugin: u64) -> bool {
        self.windows.contains_key(&plugin)
    }

    pub fn handle(&self, plugin: u64) -> Option<H> {
        self.windows.get(&plugin).copied()
    }

    /// `open`: an already open plugin only comes to the front; a new window is recorded and the oldest closes past
    /// the limit (FL's "Limit the number of open plugin editors", 25).
    pub fn open(&mut self, plugin: u64, make: impl FnOnce() -> H) -> OpenResult<H> {
        if let Some(&h) = self.windows.get(&plugin) {
            self.touch(plugin);
            return OpenResult::BroughtToFront(h);
        }
        let h = make();
        self.windows.insert(plugin, h);
        self.touch(plugin);
        OpenResult::Opened(h)
    }

    fn touch(&mut self, plugin: u64) {
        self.last_used.retain(|&p| p != plugin);
        self.last_used.push(plugin);
    }

    /// The plugins with an open window, the one used last first.
    pub fn open_plugins(&self) -> Vec<u64> {
        self.last_used.iter().rev().copied().collect()
    }

    /// The plugin whose window closes when `limit` is exceeded (the least recently used), or none.
    pub fn over_limit(&self) -> Option<u64> {
        if self.last_used.len() > self.limit { self.last_used.first().copied() } else { None }
    }

    pub fn close(&mut self, plugin: u64) -> Option<H> {
        self.last_used.retain(|&p| p != plugin);
        self.pinned.remove(&plugin);
        self.windows.remove(&plugin)
    }

    /// Closes the windows of plugins no longer in the song (`closeOrphans`).
    pub fn close_orphans(&mut self, in_song: impl Fn(u64) -> bool) -> Vec<H> {
        let orphans: Vec<u64> = self.windows.keys().copied().filter(|&p| !in_song(p)).collect();
        orphans.into_iter().filter_map(|p| self.close(p)).collect()
    }

    pub fn set_pinned(&mut self, plugin: u64, pinned: bool) {
        if self.windows.contains_key(&plugin) {
            self.pinned.insert(plugin, pinned);
        }
    }
    pub fn is_pinned(&self, plugin: u64) -> bool {
        self.pinned.get(&plugin).copied().unwrap_or(false)
    }

    /// The z-order of the open windows from back to front: the pinned ones are raised above the others.
    pub fn raise_order(&self) -> Vec<u64> {
        let order = self.open_plugins(); // front first
        let mut back_to_front = order;
        back_to_front.reverse();
        let pinned: Vec<bool> = back_to_front.iter().map(|p| self.is_pinned(*p)).collect();
        to_raise(&pinned).into_iter().map(|i| back_to_front[i]).collect()
    }
}

/// The two pages of a plugin window's content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Editor,
    Settings,
}

/// The wrapper settings page's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Settings,
    Processing,
    Troubleshooting,
}

/// What a plugin window shows and how it is attached.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowState {
    pub page: Page,
    pub settings_tab: SettingsTab,
    pub pinned: bool,
    pub detached: bool,
    /// The plugin takes the keys before the host ("Allow LYNX to process keyboard presses").
    pub host_processes_keys: bool,
}

impl WindowState {
    /// Pinning is saved only when it really applied (a sandboxed plugin cannot be pinned).
    pub fn set_pinned(&mut self, on: bool, pinnable: bool) {
        self.pinned = on && pinnable;
    }

    pub fn toggle_page(&mut self) {
        self.page = if self.page == Page::Editor { Page::Settings } else { Page::Editor };
    }

    pub fn show_crash(&mut self) {
        self.page = Page::Editor;
    }
}

/// The "Plugin crashed" notice's buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CrashNoticeLayout {
    pub reload: Rect,
    pub separate: Option<Rect>,
}

fn with_size_keeping_centre(r: Rect, w: i32, h: i32) -> Rect {
    Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)
}

/// `CrashNotice::resized`: Reload centred alone, or Reload and the separate-process button side by side below.
pub fn crash_notice_layout(bounds: Rect, separate_visible: bool, separate_best_width: i32) -> CrashNoticeLayout {
    let mut row = Rect::new(bounds.x + 16, bounds.y + 12, (bounds.w - 32).max(0), (bounds.h - 24).max(0));
    if row.h >= 28 {
        row.y += row.h - 28;
        row.h = 28;
    }
    if !separate_visible {
        return CrashNoticeLayout { reload: with_size_keeping_centre(row, 140, 28), separate: None };
    }
    let wide = (row.w - 148).min(separate_best_width + 24).max(0);
    row = with_size_keeping_centre(row, 140 + 8 + wide, 28);
    CrashNoticeLayout {
        reload: Rect::new(row.x, row.y, 140, 28),
        separate: Some(Rect::new(row.x + 140 + 8, row.y, wide, 28)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Derived from `tests/Pin190aoTests.inc` (`pin190ao_nothing_moves_without_a_pinned_window_or_when_it_is_in_front`
    /// and `pin190ao_a_covered_pinned_window_comes_back_in_front`).
    #[test]
    fn pinned_windows_are_raised_above_plain_ones() {
        assert_eq!(to_raise(&[]), Vec::<usize>::new());
        assert_eq!(to_raise(&[false, false, false]), Vec::<usize>::new());
        assert_eq!(to_raise(&[true]), Vec::<usize>::new());
        assert_eq!(to_raise(&[false, false, true]), Vec::<usize>::new()); // the pinned window is already in front
        assert_eq!(to_raise(&[false, true, true]), Vec::<usize>::new()); // two pinned ones in front, in their own order
        // back to front: pinned, plain, pinned, plain
        assert_eq!(to_raise(&[true, false, true, false]), vec![0, 2]);
        assert_eq!(to_raise(&[false, false]), Vec::<usize>::new());
        assert_eq!(to_raise(&[true, true]), Vec::<usize>::new()); // nothing plain in front
        // a covered pinned window comes back; the pinned ones keep their own order
        assert_eq!(to_raise(&[true, false]), vec![0]);
        assert_eq!(to_raise(&[false, true, false]), vec![1]);
        assert_eq!(to_raise(&[true, false, true]), vec![0]); // already above every plain one
        // after those raises (each goes to the front, in that order) nothing is left to do: no raise loop
        assert_eq!(to_raise(&[false, false, false, true, true]), Vec::<usize>::new());
        let mut w = PluginWindows::new(25);
        w.open(1, || "a");
        w.open(2, || "b");
        w.set_pinned(1, true);
        assert_eq!(w.raise_order(), vec![1]);
    }

    #[test]
    fn docking_and_detaching() {
        assert!(can_dock(true, true, false));
        assert!(!can_dock(true, true, true)); // sandboxed
        assert!(!can_dock(true, false, false)); // no workspace
        assert!(dpi_unaware_editor(true, true, false, false));
        assert!(!dpi_unaware_editor(false, true, false, false)); // not Windows
        assert!(opens_detached(false, false, false));
        assert!(opens_detached(true, true, false));
        assert!(opens_detached(true, false, true));
        assert!(!opens_detached(true, false, false));
        assert!(can_pin(false, false) && !can_pin(true, false) && !can_pin(false, true));
    }

    #[test]
    fn one_window_per_plugin_and_the_editor_limit() {
        let mut w = PluginWindows::new(3);
        assert_eq!(w.open(1, || "a"), OpenResult::Opened("a"));
        assert_eq!(w.open(1, || "b"), OpenResult::BroughtToFront("a"));
        w.open(2, || "b");
        w.open(3, || "c");
        assert_eq!(w.open_plugins(), vec![3, 2, 1]);
        w.open(4, || "d");
        assert_eq!(w.over_limit(), Some(1));
        w.close(1);
        assert_eq!(w.over_limit(), None);
        assert_eq!(w.open_plugins(), vec![4, 3, 2]);
    }

    #[test]
    fn orphans_close() {
        let mut w = PluginWindows::new(25);
        w.open(1, || "a");
        w.open(2, || "b");
        assert_eq!(w.close_orphans(|p| p == 2), vec!["a"]);
        assert_eq!(w.open_plugins(), vec![2]);
    }

    #[test]
    fn crash_prompt_buttons() {
        let p = crash_prompt("Serum", false, true);
        assert!(p.reload && p.separate);
        assert_eq!(p.buttons, ["Reload", "Always run Serum in a separate process", "Close"]);
        let on_load = crash_prompt("Serum", true, false);
        assert!(!on_load.reload && !on_load.separate);
        assert_eq!(on_load.buttons, ["Close"]);
        assert!(can_always_run_separately("Serum", false, false));
        assert!(!can_always_run_separately("Serum", true, false));
        assert!(!can_always_run_separately("Serum", false, true));
        assert!(!can_always_run_separately("?", false, false));
    }

    #[test]
    fn parameter_targets_stop_at_the_cc_base() {
        let base = AutomationTarget { kind: TargetKind::ChannelParam, index: 2, param: -1 };
        let t = all_parameter_targets(base, 10, 4);
        assert_eq!(t.len(), 4);
        assert_eq!(t[2], AutomationTarget { param: 2, ..base });
        assert!(all_parameter_targets(AutomationTarget { kind: TargetKind::None, ..base }, 10, 4).is_empty());
    }
}
