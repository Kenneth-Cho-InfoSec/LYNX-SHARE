//! The automation clip window's "Target links" panel model, from `TargetLinksPanel` in
//! `src/ui/AutomationUi.cpp`: the listed targets, the selected row, the seven FL buttons, Add mode (the controls
//! tweaked meanwhile join the clip), Animate's wiggle and the conversion to pattern events. The panel, its painting and
//! the real engine come from the app through the host traits.

use lynx_core::song::automation::AutomationTarget;
use lynx_core::song::Song;

use crate::automation::{automation_targets, convert_to_events, describe_target};
use crate::clip_links;
use crate::host::{AutomationWindows, TargetValueHost};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Add,
    Remove,
    Edit,
    Locate,
    Animate,
    Convert,
    Select,
}

pub const BUTTONS: [Button; 7] = [Button::Add, Button::Remove, Button::Edit, Button::Locate, Button::Animate, Button::Convert, Button::Select];

/// FL's Animate: the control moves up and back (within ~0.4 s), outside the undo history.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wiggle {
    pub running: bool,
    pub target: AutomationTarget,
    pub from: f32,
    pub started: f64,
}

pub const WIGGLE_MS: f64 = 400.0;
pub const WIGGLE_UP_MS: f64 = 120.0;
pub const WIGGLE_DEPTH: f32 = 0.2;

/// The panel's state for one automation.
#[derive(Clone, Debug, Default)]
pub struct TargetLinks {
    pub automation: i32,
    pub shown: Vec<AutomationTarget>,
    pub names: Vec<String>,
    pub selected: i32,
    pub add_mode: bool,
    /// The control whose tweak started Add mode (it does not link straight away).
    pub ignored: Option<AutomationTarget>,
    pub wiggle: Wiggle,
}

impl TargetLinks {
    pub fn new(automation: i32) -> Self {
        Self { automation, selected: -1, ..Default::default() }
    }

    /// Re-reads the clip's targets and their names.
    pub fn refresh(&mut self, song: &Song) {
        self.shown.clear();
        self.names.clear();
        if self.automation >= 0 && (self.automation as usize) < song.automations.size() {
            self.shown = automation_targets(&song.automations[self.automation as usize]);
        }
        for t in &self.shown {
            self.names.push(describe_target(song, t));
        }
        self.selected = if self.shown.is_empty() {
            -1
        } else {
            self.selected.clamp(0, self.shown.len() as i32 - 1).max(0)
        };
    }

    pub fn select_row(&mut self, row: i32) {
        self.selected = row.clamp(-1, self.shown.len() as i32 - 1);
    }

    pub fn target(&self) -> Option<AutomationTarget> {
        if self.selected >= 0 && (self.selected as usize) < self.shown.len() {
            Some(self.shown[self.selected as usize])
        } else {
            None
        }
    }

    pub fn button_enabled(&self, b: Button) -> bool {
        let has = self.target().is_some();
        match b {
            Button::Add | Button::Select => true,
            Button::Animate => has && !self.add_mode, // (FL greys it while adding)
            _ => has,
        }
    }

    pub fn set_add_mode(&mut self, on: bool, last_tweaked: Option<AutomationTarget>) {
        if on == self.add_mode {
            return;
        }
        self.add_mode = on;
        if on {
            self.ignored = last_tweaked;
        }
        // (turning Add mode off leaves a running Animate wiggle running, as the C++ does)
    }

    /// The control last moved while + is down joins the clip's targets; one link per tweak.
    pub fn take_tweaked(&mut self, song: &mut Song, last: Option<AutomationTarget>) -> bool {
        if !self.add_mode {
            return false;
        }
        let Some(t) = last else { return false };
        if self.ignored == Some(t) || t.kind == lynx_core::song::automation::AutomationTargetKind::None || t.kind == lynx_core::song::automation::AutomationTargetKind::Tempo {
            return false;
        }
        self.ignored = Some(t);
        clip_links::link(song, self.automation, t, false)
    }

    /// A button press; true when it did something.
    pub fn press(
        &mut self, b: Button, song: &mut Song, windows: &mut dyn AutomationWindows, values: &dyn TargetValueHost, now: f64,
    ) -> bool {
        if !self.button_enabled(b) && b != Button::Add {
            return false;
        }
        let target = self.target();
        match b {
            Button::Add => {
                self.set_add_mode(!self.add_mode, None);
                true
            }
            Button::Remove => target.is_some_and(|t| clip_links::unlink(song, self.automation, &t)),
            Button::Edit => target.map(|t| windows.open_remote_control_settings(t, false)).is_some(),
            Button::Locate => target.map(|t| windows.locate_target(&t)).is_some(),
            Button::Animate => {
                let Some(t) = target else { return false };
                windows.locate_target(&t);
                let Some(from) = values.current_target_value(&t) else { return false };
                self.wiggle = Wiggle { running: true, target: t, from, started: now };
                true
            }
            Button::Convert => {
                let Some(t) = target else { return false };
                if self.automation < 0 || (self.automation as usize) >= song.automations.size() {
                    return false;
                }
                if song.current_pattern < 0 || (song.current_pattern as usize) >= song.patterns.len() {
                    return false;
                }
                let lane = convert_to_events(&song.automations[self.automation as usize], t);
                let pattern = &mut song.patterns[song.current_pattern as usize];
                if let Some(existing) = pattern.events.iter_mut().find(|e| e.target == t) {
                    *existing = lane;
                } else {
                    pattern.events.push(lane);
                }
                windows.open_event_editor(&t);
                true
            }
            Button::Select => {
                windows.select_automation_clips(self.automation);
                true
            }
        }
    }

    /// The timer rate the panel needs, or `None` when it can sleep.
    /// Add mode polls for tweaks at 15 Hz; an Animate wiggle runs at 60 Hz.
    pub fn desired_timer_hz(&self) -> Option<i32> {
        if self.wiggle.running {
            Some(60)
        } else if self.add_mode {
            Some(15)
        } else {
            None
        }
    }

    /// One timer step of Animate: the value the host moves the target to, and whether the wiggle goes on.
    pub fn wiggle_step(&mut self, now: f64) -> Option<(AutomationTarget, f32)> {
        if !self.wiggle.running {
            return None;
        }
        let ms = now - self.wiggle.started;
        let up = if self.wiggle.from > 0.8 { -WIGGLE_DEPTH } else { WIGGLE_DEPTH };
        let k = if ms < WIGGLE_UP_MS {
            ms / WIGGLE_UP_MS
        } else if ms < WIGGLE_MS {
            1.0 - (ms - WIGGLE_UP_MS) / (WIGGLE_MS - WIGGLE_UP_MS)
        } else {
            0.0
        };
        let value = (self.wiggle.from + up * k as f32).clamp(0.0, 1.0);
        let target = self.wiggle.target;
        if ms >= WIGGLE_MS {
            self.wiggle.running = false;
        }
        Some((target, value))
    }

    /// One timer tick of the Target links panel: polls Add mode for a tweaked control and advances
    /// any running Animate wiggle, sending the wiggled value to `values.apply_target_values`.
    /// Returns `true` when Add mode linked a new target.
    pub fn timer_step(
        &mut self, song: &mut Song, last_tweaked: Option<AutomationTarget>, values: &mut dyn TargetValueHost, now: f64,
    ) -> bool {
        let linked = if self.add_mode { self.take_tweaked(song, last_tweaked) } else { false };
        if let Some((target, value)) = self.wiggle_step(now) {
            values.apply_target_values(&[(target, value)]);
        }
        linked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::{Automation, AutomationTargetKind};

    #[derive(Default)]
    struct Host {
        located: Vec<AutomationTarget>,
        selected: Vec<i32>,
        editors: Vec<AutomationTarget>,
        settings: Vec<AutomationTarget>,
        value: Option<f32>,
        applied: Vec<(AutomationTarget, f32)>,
    }

    impl AutomationWindows for Host {
        fn open_automation_editor(&mut self, _automation: i32) {}
        fn open_remote_control_settings(&mut self, target: AutomationTarget, _global: bool) {
            self.settings.push(target);
        }
        fn locate_target(&mut self, target: &AutomationTarget) {
            self.located.push(*target);
        }
        fn select_automation_clips(&mut self, automation: i32) {
            self.selected.push(automation);
        }
        fn open_event_editor(&mut self, target: &AutomationTarget) {
            self.editors.push(*target);
        }
    }

    impl TargetValueHost for Host {
        fn current_target_value(&self, _target: &AutomationTarget) -> Option<f32> {
            self.value
        }
        fn apply_target_values(&mut self, values: &[(AutomationTarget, f32)]) {
            self.applied.extend_from_slice(values);
        }
    }

    fn target(kind: AutomationTargetKind, index: i32) -> AutomationTarget {
        AutomationTarget { kind, index, ..Default::default() }
    }

    fn song() -> Song {
        let mut s = Song::default();
        s.channels.resize(1, Default::default());
        s.channels[0].name = "Kick".into();
        s.automations.push(Automation { target: target(AutomationTargetKind::ChannelVolume, 0), ..Default::default() });
        s
    }

    #[test]
    fn the_panel_lists_the_clips_targets() {
        let s = song();
        let mut p = TargetLinks::new(0);
        p.refresh(&s);
        assert_eq!(p.shown, vec![target(AutomationTargetKind::ChannelVolume, 0)]);
        assert_eq!(p.names, vec!["Kick - Volume"]);
        assert_eq!(p.selected, 0);
        assert!(p.button_enabled(Button::Remove));
        assert!(p.button_enabled(Button::Add));
        assert!(p.button_enabled(Button::Select));
        p.select_row(5);
        assert_eq!(p.selected, 0);
        p.select_row(-1);
        assert!(!p.button_enabled(Button::Remove));
        assert!(p.button_enabled(Button::Add));
    }

    #[test]
    fn add_mode_links_the_next_tweaked_control_once() {
        let mut s = song();
        let mut p = TargetLinks::new(0);
        p.refresh(&s);
        let pan = target(AutomationTargetKind::ChannelPan, 0);
        p.set_add_mode(true, Some(pan));
        assert!(!p.take_tweaked(&mut s, Some(pan))); // the control that started it
        let vol = target(AutomationTargetKind::MixerVolume, 1);
        assert!(p.take_tweaked(&mut s, Some(vol)));
        assert!(!p.take_tweaked(&mut s, Some(vol)));
        assert!(s.automations[0].links.iter().any(|l| l.target == vol));
        assert!(!p.take_tweaked(&mut s, Some(target(AutomationTargetKind::Tempo, 0))));
        p.set_add_mode(false, None);
        assert!(!p.take_tweaked(&mut s, Some(target(AutomationTargetKind::MixerPan, 2))));
    }

    #[test]
    fn buttons_reach_the_windows_and_the_song() {
        let mut s = song();
        let mut p = TargetLinks::new(0);
        p.refresh(&s);
        let mut h = Host::default();
        let values = Host { value: Some(0.5), ..Default::default() };
        assert!(p.press(Button::Edit, &mut s, &mut h, &values, 0.0));
        assert_eq!(h.settings.len(), 1);
        assert!(p.press(Button::Locate, &mut s, &mut h, &values, 0.0));
        assert_eq!(h.located.len(), 1);
        assert!(p.press(Button::Select, &mut s, &mut h, &values, 0.0));
        assert_eq!(h.selected, vec![0]);
        assert!(p.press(Button::Animate, &mut s, &mut h, &values, 100.0));
        assert!(p.wiggle.running);
        assert_eq!(h.located.len(), 2);
        // no current value: no wiggle
        let mut p = TargetLinks::new(0);
        p.refresh(&s);
        let mut h = Host::default();
        assert!(!p.press(Button::Animate, &mut s, &mut h, &Host::default(), 0.0));
        assert!(!p.wiggle.running);
        // remove drops the target
        assert!(p.press(Button::Remove, &mut s, &mut h, &Host::default(), 0.0));
        assert_eq!(s.automations[0].target, AutomationTarget::default());
    }

    #[test]
    fn convert_writes_the_pattern_events() {
        let mut s = song();
        s.patterns.resize(1, Default::default());
        s.current_pattern = 0;
        let t = target(AutomationTargetKind::ChannelVolume, 0);
        s.automations[0].points = lynx_core::cowvector::CowVector::from_vec(vec![
            lynx_core::song::automation::AutomationPoint { tick: 0, value: 0.0, ..Default::default() },
            lynx_core::song::automation::AutomationPoint { tick: 3, value: 1.0, ..Default::default() },
        ]);
        let mut p = TargetLinks::new(0);
        p.refresh(&s);
        let mut h = Host::default();
        assert!(p.press(Button::Convert, &mut s, &mut h, &Host::default(), 0.0));
        assert_eq!(s.patterns[0].events.len(), 1);
        assert_eq!(s.patterns[0].events[0].target, t);
        assert_eq!(s.patterns[0].events[0].events.len(), 4);
        assert_eq!(h.editors, vec![t]);
        // a second conversion replaces the lane, not a copy
        assert!(p.press(Button::Convert, &mut s, &mut h, &Host::default(), 0.0));
        assert_eq!(s.patterns[0].events.len(), 1);
        // no pattern open: nothing
        s.current_pattern = 9;
        assert!(!p.press(Button::Convert, &mut s, &mut h, &Host::default(), 0.0));
    }

    #[test]
    fn the_wiggle_moves_up_and_back() {
        let mut p = TargetLinks::new(0);
        p.wiggle = Wiggle { running: true, target: target(AutomationTargetKind::MixerVolume, 1), from: 0.5, started: 100.0 };
        let (_, v) = p.wiggle_step(100.0 + WIGGLE_UP_MS).unwrap();
        assert!((v - 0.7).abs() < 1e-6);
        let (_, v) = p.wiggle_step(100.0 + WIGGLE_MS).unwrap();
        assert!((v - 0.5).abs() < 1e-6);
        assert!(!p.wiggle.running);
        assert!(p.wiggle_step(1000.0).is_none());
        // near the top the wiggle goes down
        p.wiggle = Wiggle { running: true, target: target(AutomationTargetKind::MixerVolume, 1), from: 0.9, started: 0.0 };
        let (_, v) = p.wiggle_step(WIGGLE_UP_MS).unwrap();
        assert!((v - 0.7).abs() < 1e-6);
    }

    #[test]
    fn timer_rate_follows_add_mode_and_wiggle() {
        let mut s = song();
        let mut p = TargetLinks::new(0);
        p.refresh(&s);
        assert_eq!(p.desired_timer_hz(), None);

        p.set_add_mode(true, None);
        assert_eq!(p.desired_timer_hz(), Some(15)); // polling for tweaks

        // a wiggle takes over at 60 Hz, then falls back to add-mode polling (Animate is greyed while adding)
        let mut h = Host::default();
        let values = Host { value: Some(0.5), ..Default::default() };
        p.set_add_mode(false, None);
        assert!(p.press(Button::Animate, &mut s, &mut h, &values, 0.0));
        p.set_add_mode(true, None);
        assert_eq!(p.desired_timer_hz(), Some(60));
        let _ = p.wiggle_step(WIGGLE_MS); // finishes the wiggle
        assert!(!p.wiggle.running);
        assert_eq!(p.desired_timer_hz(), Some(15));

        p.set_add_mode(false, None);
        assert_eq!(p.desired_timer_hz(), None);
    }

    #[test]
    fn empty_and_clamped_panel_states() {
        // no such automation: no rows, nothing selected, only the always-on buttons
        let mut p = TargetLinks::new(9);
        p.refresh(&song());
        assert!(p.shown.is_empty() && p.names.is_empty());
        assert_eq!(p.selected, -1);
        assert!(!p.button_enabled(Button::Remove));
        assert!(p.button_enabled(Button::Add) && p.button_enabled(Button::Select));
        p.select_row(3);
        assert_eq!(p.selected, -1);
        // a shrinking list clamps the selection, an empty one clears it
        let mut s = song();
        let mut p = TargetLinks::new(0);
        p.refresh(&s);
        p.select_row(0);
        assert!(p.button_enabled(Button::Animate));
        p.set_add_mode(true, None);
        assert!(!p.button_enabled(Button::Animate)); // FL greys Animate while adding
        s.automations[0].target = AutomationTarget::default();
        p.refresh(&s);
        assert!(p.shown.is_empty());
        assert_eq!(p.selected, -1);
    }

    #[test]
    fn add_mode_leaves_a_running_wiggle_alone() {
        let mut p = TargetLinks::new(0);
        p.set_add_mode(true, None);
        p.wiggle = Wiggle { running: true, target: target(AutomationTargetKind::MixerVolume, 1), from: 0.5, started: 0.0 };
        p.set_add_mode(false, None);
        assert!(p.wiggle.running); // the C++ only stops the timer when no wiggle runs
        assert_eq!(p.desired_timer_hz(), Some(60));
        // re-enabling Add mode does not restart the wiggle or replace the ignored target
        let pan = target(AutomationTargetKind::ChannelPan, 0);
        p.set_add_mode(true, Some(pan));
        p.set_add_mode(true, Some(target(AutomationTargetKind::Tempo, 0)));
        assert_eq!(p.ignored, Some(pan)); // the same mode: nothing changes
    }

    #[test]
    fn buttons_without_a_target_do_nothing() {
        let mut s = song();
        let mut p = TargetLinks::new(0); // never refreshed: no target
        let mut h = Host::default();
        let values = Host { value: Some(0.5), ..Default::default() };
        for b in [Button::Remove, Button::Edit, Button::Locate, Button::Animate, Button::Convert] {
            assert!(!p.press(b, &mut s, &mut h, &values, 0.0), "{b:?}");
        }
        assert!(h.settings.is_empty() && h.located.is_empty() && h.selected.is_empty() && h.editors.is_empty());
        assert!(p.press(Button::Add, &mut s, &mut h, &values, 0.0));
        assert!(p.add_mode);
        assert!(p.press(Button::Select, &mut s, &mut h, &values, 0.0));
        assert_eq!(h.selected, vec![0]);
    }

    #[test]
    fn timer_step_applies_wiggle_values_and_takes_tweaks() {
        let mut s = song();
        let mut p = TargetLinks::new(0);
        p.refresh(&s);
        let mut h = Host { value: Some(0.5), ..Default::default() };
        let pan = target(AutomationTargetKind::ChannelPan, 0);
        p.set_add_mode(true, None);
        assert!(p.timer_step(&mut s, Some(pan), &mut h, 0.0));
        assert!(s.automations[0].links.iter().any(|l| l.target == pan));
        assert!(h.applied.is_empty());

        p.set_add_mode(false, None);
        assert!(p.press(Button::Animate, &mut s, &mut h, &Host { value: Some(0.5), ..Default::default() }, 100.0));
        assert!(!p.timer_step(&mut s, None, &mut h, 100.0 + WIGGLE_UP_MS));
        assert_eq!(h.applied.len(), 1);
        assert!((h.applied[0].1 - 0.7).abs() < 1e-6);
        assert!(!p.timer_step(&mut s, None, &mut h, 100.0 + WIGGLE_MS));
        assert_eq!(h.applied.len(), 2);
        assert!((h.applied[1].1 - 0.5).abs() < 1e-6);
        assert!(!p.wiggle.running);
    }
}
