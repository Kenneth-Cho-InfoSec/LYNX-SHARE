//! The main window's layout style. Port of `core/LayoutStyle.h`.
//!
//! FL's Pattern workflow (the default), the Clip-launch workflow and the Simple workflow. A style
//! is a preference of the user, not part of a project.

use std::sync::atomic::{AtomicI32, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Pattern,
    ClipLaunch,
    Simple,
}

pub const COUNT: i32 = 3;

static SHOWN: AtomicI32 = AtomicI32::new(Style::Pattern as i32);

pub fn current() -> Style {
    match SHOWN.load(Ordering::Relaxed) {
        1 => Style::ClipLaunch,
        2 => Style::Simple,
        _ => Style::Pattern,
    }
}

pub fn set_current(s: Style) {
    SHOWN.store(s as i32, Ordering::Relaxed);
}

// The id saved in the UI settings ("layoutStyle=..."); stable, never translated.
pub fn id(s: Style) -> &'static str {
    match s {
        Style::ClipLaunch => "clipLaunch",
        Style::Simple => "simple",
        Style::Pattern => "pattern",
    }
}

// The style of a saved id; anything unknown (or empty) is the default.
pub fn from_id(text: &str) -> Style {
    match text {
        "clipLaunch" => Style::ClipLaunch,
        "simple" => Style::Simple,
        _ => Style::Pattern,
    }
}

// The workspace layout file kept for each style.
pub fn workspace_file(s: Style) -> &'static str {
    match s {
        Style::ClipLaunch => "workspace-cliplaunch.txt",
        Style::Simple => "workspace-simple.txt",
        Style::Pattern => "workspace-pattern.txt",
    }
}

// The value written for round 181a's older key "clipLaunchWorkflow".
pub fn legacy_clip_launch_flag(s: Style) -> bool {
    s == Style::ClipLaunch
}

// Settings › General's combo box: ids 1… in this order.
pub fn combo_id(s: Style) -> i32 {
    s as i32 + 1
}
pub fn from_combo_id(combo_id: i32) -> Style {
    match combo_id {
        2 => Style::ClipLaunch,
        3 => Style::Simple,
        _ => Style::Pattern,
    }
}

// Reads the two settings keys whatever their order: "layoutStyle" wins over "clipLaunchWorkflow".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsReader {
    pub style: Style,
    pub saw_style: bool,
}

impl SettingsReader {
    pub fn legacy_flag(&mut self, clip_launch: bool) {
        if !self.saw_style {
            self.style = if clip_launch { Style::ClipLaunch } else { Style::Pattern };
        }
    }
    pub fn style_id(&mut self, text: &str) {
        self.style = from_id(text);
        self.saw_style = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_combo_round_trip() {
        for s in [Style::Pattern, Style::ClipLaunch, Style::Simple] {
            assert_eq!(from_id(id(s)), s);
            assert_eq!(from_combo_id(combo_id(s)), s);
            assert!(!workspace_file(s).is_empty());
        }
        assert_eq!(from_id("unknown"), Style::Pattern);
        assert!(legacy_clip_launch_flag(Style::ClipLaunch));
        // the settings reader: layoutStyle wins whatever the order
        let mut r = SettingsReader::default();
        r.legacy_flag(true);
        r.style_id("simple");
        r.legacy_flag(false);
        assert_eq!(r.style, Style::Simple);
        let mut r = SettingsReader::default();
        r.legacy_flag(true);
        assert_eq!(r.style, Style::ClipLaunch);
        set_current(Style::Simple);
        assert_eq!(current(), Style::Simple);
        set_current(Style::Pattern);
    }
}
