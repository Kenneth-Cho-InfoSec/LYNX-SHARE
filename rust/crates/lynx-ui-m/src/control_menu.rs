//! Port of `src/core/FlControlMenus.h` (the JUCE-free menu/control models): multilink menu, sample history, channel
//! envelope presets, the sampler's FL voice page and the plugin spare-state store.

use lynx_core::song::automation::{AutomationTarget, PatternEvent, PatternEvents};
use lynx_core::song::channel::SamplerSettings;
use lynx_core::song::Song;
use lynx_core_d::flvoice;

pub mod mlmenu {
    use super::*;

    /// What an entry does (FL's MLParam_* items).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Action {
        None,
        EditEvents,
        InitSong,
        InitPattern,
        CreateClips,
        LinkToControllers,
        OverrideGlobal,
        Randomize,
        Humanize,
        Cancel,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        Caption,
        Item,
        Separator,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Entry {
        pub kind: Kind,
        pub text: String,
        pub action: Action,
        pub enabled: bool,
    }

    impl Entry {
        fn caption(text: &str) -> Self { Self { kind: Kind::Caption, text: text.into(), action: Action::None, enabled: true } }
        fn item(text: &str, action: Action, enabled: bool) -> Self { Self { kind: Kind::Item, text: text.into(), action, enabled } }
        fn sep() -> Self { Self { kind: Kind::Separator, text: String::new(), action: Action::None, enabled: true } }
    }

    /// FL's first caption: multilink on = "%d parameter(s) selected"; off = last tweaked.
    pub fn caption_for(multilink_on: bool, count: i32) -> String {
        if count <= 0 {
            return "No parameter selected".into();
        }
        if !multilink_on {
            return if count == 1 { "Last tweaked parameter".into() } else { "Last 2 tweaked parameters".into() };
        }
        format!("{} parameter{}", count, if count < 2 { " selected" } else { "s selected" })
    }

    /// The menu in FL's order.
    pub fn build(multilink_on: bool, count: i32) -> Vec<Entry> {
        let any = count > 0;
        let mut e = Vec::new();
        e.push(Entry::caption(&caption_for(multilink_on, count)));
        e.push(Entry::caption("Automation"));
        e.push(Entry::item("Edit events", Action::EditEvents, any));
        e.push(Entry::item("Init song with these positions", Action::InitSong, any));
        e.push(Entry::item("Init pattern with these positions", Action::InitPattern, any));
        e.push(Entry::sep());
        e.push(Entry::item("Create automation clips", Action::CreateClips, any));
        e.push(Entry::caption("Remote control"));
        e.push(Entry::item("Link to controllers...", Action::LinkToControllers, any));
        e.push(Entry::item("Override global links...", Action::OverrideGlobal, any));
        e.push(Entry::caption("Value"));
        e.push(Entry::item("Randomize", Action::Randomize, any));
        e.push(Entry::item("Humanize", Action::Humanize, any));
        if multilink_on {
            e.push(Entry::sep());
            e.push(Entry::item("Cancel", Action::Cancel, true));
        }
        e
    }

    /// With multilink off the Multilink button's menu shows the last tweaked control's own menu on the left.
    pub fn shows_own_column(multilink_on: bool, has_last_tweaked: bool) -> bool {
        !multilink_on && has_last_tweaked
    }

    /// LYNX's one-step "Link to controller" / "Override global links" act on the queued controls: shown only while
    /// multilink is on.
    pub fn shows_lynx_one_step_items(multilink_on: bool) -> bool {
        multilink_on
    }

    /// Whether the action ends multilink.
    pub fn ends_multilink(a: Action, multilink_on: bool) -> bool {
        if a == Action::Randomize || a == Action::Humanize {
            return !multilink_on;
        }
        a != Action::None
    }

    /// FL's value scale for these laws: 0 ... 2^30.
    pub const FULL_SCALE: i64 = 0x4000_0000;

    /// FL's Random(n): a 32-bit random number scaled to 0 ... n-1.
    pub fn random_below(random32: u32, n: u32) -> i64 {
        (((random32 as u64) * (n as u64)) >> 32) as i64
    }

    /// Randomize: a new value anywhere in the range, Random(2^30 + 1).
    pub fn randomize(random32: u32) -> f32 {
        (random_below(random32, (FULL_SCALE as u32) + 1) as f64 / FULL_SCALE as f64) as f32
    }

    /// Humanize: move by Random(2^28 + 1) - 2^27, at most an eighth of the range either way, kept inside.
    pub fn humanize(value: f32, random32: u32) -> f32 {
        let now = ((value as f64).clamp(0.0, 1.0) * FULL_SCALE as f64).round() as i64;
        let mut v = now - 0x0800_0000 + random_below(random32, 0x1000_0001u32);
        if v < 1 { v = 0; }
        if v > FULL_SCALE { v = FULL_SCALE; }
        (v as f64 / FULL_SCALE as f64) as f32
    }

    /// Init pattern with these positions: the value as the pattern's event at its start.
    /// True if anything changed.
    pub fn init_pattern(song: &mut Song, pattern: i32, target: AutomationTarget, value: f32) -> bool {
        if pattern < 0 || pattern as usize >= song.patterns.len() {
            return false;
        }
        let value = value.clamp(0.0, 1.0);
        let lanes = &mut song.patterns[pattern as usize].events;
        let lane_idx = lanes.iter().position(|l| l.target == target);
        let lane_idx = match lane_idx {
            Some(i) => i,
            None => {
                lanes.push(PatternEvents { target, events: Vec::new() });
                lanes.len() - 1
            }
        };
        let ev = &mut lanes[lane_idx].events;
        if !ev.is_empty() && ev[0].tick == 0 {
            if ev[0].value == value {
                return false;
            }
            ev[0].value = value;
            return true;
        }
        ev.insert(0, PatternEvent { tick: 0, value });
        true
    }
}

/// FL's "Sample history" (the Load button of a sampler channel).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SampleHistory {
    paths: Vec<String>,
}

impl SampleHistory {
    pub const CAPACITY: usize = 30;

    pub fn list(&self) -> &[String] { &self.paths }

    /// Add a path: newest first, at most 30; a path already in it stays where it is.
    pub fn add(&mut self, path: &str) {
        if path.is_empty() { return; }
        if self.paths.iter().any(|p| p == path) { return; }
        self.paths.insert(0, path.to_string());
        while self.paths.len() > Self::CAPACITY {
            self.paths.pop();
        }
    }

    /// Mouse wheel over the Load button: delta < 0 = next (older), delta > 0 = previous.
    pub fn step(&self, current: &str, delta: i32) -> Option<String> {
        if self.paths.len() < 2 || delta == 0 { return None; }
        let i = self.paths.iter().position(|p| p == current)?;
        if delta < 0 && i + 1 < self.paths.len() {
            return Some(self.paths[i + 1].clone());
        }
        if delta > 0 && i > 0 {
            return Some(self.paths[i - 1].clone());
        }
        None
    }
}

/// A .CHENV file: the shown target's articulator record, 68 bytes (17 whole numbers) read and written as they are.
pub mod chenv {
    use super::*;

    pub const SIZE: usize = 68;

    pub fn write(a: &flvoice::Articulator) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(SIZE);
        for v in a.to_record() {
            bytes.extend_from_slice(&v.to_ne_bytes());
        }
        bytes
    }

    pub fn read(bytes: &[u8]) -> Option<flvoice::Articulator> {
        if bytes.len() < SIZE {
            return None;
        }
        let mut r = [0i32; 17];
        for (i, v) in r.iter_mut().enumerate() {
            *v = i32::from_ne_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        }
        Some(flvoice::Articulator::from_record(&r))
    }
}

/// A sampler channel that runs FL's voice (`SamplerSettings::fl_channel`, 89 or 90 values: five 17-value articulator
/// records, Mod X, Mod Y, the filter type, the project's PPQ, the pan law) seen as the Envelope / instrument page's
/// settings, and written back without touching the other values.
pub mod flsamplervoice {
    use super::*;

    pub fn has(s: &SamplerSettings) -> bool {
        s.fl_channel.len() == 89 || s.fl_channel.len() == 90
    }

    pub fn read(s: &SamplerSettings) -> flvoice::Settings {
        let mut out = flvoice::Settings::default();
        if !has(s) {
            return out;
        }
        for k in 0..flvoice::TARGET_COUNT {
            let base = 17 * k;
            let mut r = [0i32; 17];
            r.copy_from_slice(&s.fl_channel[base..base + 17]);
            out.articulators[k] = flvoice::Articulator::from_record(&r);
        }
        out.mod_x = s.fl_channel[85];
        out.mod_y = s.fl_channel[86];
        out.filter_type = s.fl_channel[87];
        out
    }

    pub fn write(s: &mut SamplerSettings, input: &flvoice::Settings) {
        if !has(s) {
            return;
        }
        for k in 0..flvoice::TARGET_COUNT {
            let base = 17 * k;
            let a = &input.articulators[k];
            // an untouched switch keeps FL's own truthy value
            if (s.fl_channel[base + 1] != 0) != a.envelope {
                s.fl_channel[base + 1] = if a.envelope { -1 } else { 0 };
            }
            let r = a.to_record();
            s.fl_channel[base] = r[0];
            for j in 2..17 {
                s.fl_channel[base + j] = r[j];
            }
        }
        s.fl_channel[85] = input.mod_x;
        s.fl_channel[86] = input.mod_y;
        s.fl_channel[87] = input.filter_type;
    }
}

/// FL's plugin menu "Store in spare state" / "Flip with spare state" (A/B compare).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpareStateStore<K: Eq + Copy> {
    kept: Vec<(K, Vec<u8>)>,
}

impl<K: Eq + Copy> SpareStateStore<K> {
    pub fn new() -> Self { Self { kept: Vec::new() } }

    pub fn find(&self, plugin: K) -> Option<&Vec<u8>> {
        self.kept.iter().find(|(p, _)| *p == plugin).map(|(_, b)| b)
    }

    pub fn has(&self, plugin: K) -> bool { self.find(plugin).is_some() }

    pub fn store(&mut self, plugin: K, state: Vec<u8>) {
        if let Some(slot) = self.kept.iter_mut().find(|(p, _)| *p == plugin) {
            slot.1 = state;
            return;
        }
        self.kept.push((plugin, state));
    }

    /// The state to load into the plugin (and `current` becomes the kept one); None = nothing stored.
    pub fn flip(&mut self, plugin: K, current: Vec<u8>) -> Option<Vec<u8>> {
        for slot in &mut self.kept {
            if slot.0 == plugin {
                let load = std::mem::replace(&mut slot.1, current);
                return Some(load);
            }
        }
        None
    }

    pub fn forget(&mut self, plugin: K) {
        self.kept.retain(|(p, _)| *p != plugin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::mlmenu::{Action, Kind};

    #[test]
    fn caption_for_states() {
        assert_eq!(mlmenu::caption_for(false, 0), "No parameter selected");
        assert_eq!(mlmenu::caption_for(false, 1), "Last tweaked parameter");
        assert_eq!(mlmenu::caption_for(false, 2), "Last 2 tweaked parameters");
        assert_eq!(mlmenu::caption_for(true, 1), "1 parameter selected");
        assert_eq!(mlmenu::caption_for(true, 3), "3 parameters selected");
    }

    #[test]
    fn build_menu_shape() {
        let off = mlmenu::build(false, 2);
        assert!(off.iter().any(|e| e.kind == Kind::Caption && e.text == "Last 2 tweaked parameters"));
        assert!(off.iter().any(|e| e.action == Action::Randomize && e.enabled));
        assert!(!off.iter().any(|e| e.action == Action::Cancel));
        let on = mlmenu::build(true, 2);
        assert!(on.iter().any(|e| e.action == Action::Cancel));
        let empty = mlmenu::build(true, 0);
        assert!(empty.iter().filter(|e| e.kind == Kind::Item && e.action != Action::Cancel).all(|e| !e.enabled));
    }

    #[test]
    fn multilink_rules() {
        assert!(mlmenu::shows_own_column(false, true));
        assert!(!mlmenu::shows_own_column(true, true));
        assert!(!mlmenu::shows_own_column(false, false));
        assert!(mlmenu::shows_lynx_one_step_items(true));
        assert!(!mlmenu::shows_lynx_one_step_items(false));
        // randomize/humanize keep multilink when on
        assert!(!mlmenu::ends_multilink(Action::Randomize, true));
        assert!(!mlmenu::ends_multilink(Action::Humanize, true));
        assert!(mlmenu::ends_multilink(Action::Randomize, false));
        assert!(mlmenu::ends_multilink(Action::InitPattern, true));
        assert!(!mlmenu::ends_multilink(Action::None, true));
    }

    #[test]
    fn randomize_and_humanize_ranges() {
        let r0 = mlmenu::randomize(0);
        let rmax = mlmenu::randomize(u32::MAX);
        assert!(r0 >= 0.0 && r0 <= 1.0);
        assert!(rmax >= 0.0 && rmax <= 1.0);
        // humanize stays in range and moves at most ~1/8
        for &v in &[0.0f32, 0.25, 0.5, 0.75, 1.0] {
            for &rnd in &[0u32, 1, u32::MAX / 2, u32::MAX] {
                let h = mlmenu::humanize(v, rnd);
                assert!(h >= 0.0 && h <= 1.0, "v={v} rnd={rnd} h={h}");
                assert!((h - v).abs() <= 0.126, "v={v} rnd={rnd} h={h}");
            }
        }
    }

    #[test]
    fn init_pattern_inserts_and_updates() {
        let mut song = Song::default();
        song.patterns.push(Default::default());
        let target = AutomationTarget { kind: lynx_core::song::automation::AutomationTargetKind::ChannelVolume, index: 0, slot: 0, param: 0 };
        assert!(mlmenu::init_pattern(&mut song, 0, target, 0.25));
        let lane = &song.patterns[0].events[0];
        assert_eq!(lane.target, target);
        assert_eq!(lane.events.len(), 1);
        assert_eq!(lane.events[0].tick, 0);
        assert!((lane.events[0].value - 0.25).abs() < 1e-6);
        // same value => no change
        assert!(!mlmenu::init_pattern(&mut song, 0, target, 0.25));
        // different value updates
        assert!(mlmenu::init_pattern(&mut song, 0, target, 0.75));
        assert!((song.patterns[0].events[0].events[0].value - 0.75).abs() < 1e-6);
        // out of range
        assert!(!mlmenu::init_pattern(&mut song, 9, target, 0.5));
    }

    #[test]
    fn sample_history_add_and_step() {
        let mut h = SampleHistory::default();
        h.add("");
        assert!(h.list().is_empty());
        h.add("a.wav");
        h.add("b.wav");
        h.add("a.wav"); // duplicate stays where it is
        assert_eq!(h.list(), &["b.wav".to_string(), "a.wav".to_string()]);
        assert_eq!(h.step("b.wav", -1).as_deref(), Some("a.wav")); // older
        assert_eq!(h.step("a.wav", 1).as_deref(), Some("b.wav")); // newer
        assert_eq!(h.step("a.wav", -1), None);
        assert_eq!(h.step("missing", 1), None);
        // capacity
        let mut h2 = SampleHistory::default();
        for i in 0..40 { h2.add(&format!("{i}.wav")); }
        assert_eq!(h2.list().len(), SampleHistory::CAPACITY);
        assert_eq!(h2.list().first().unwrap(), "39.wav");
    }

    #[test]
    fn spare_state_store_flip() {
        let mut s: SpareStateStore<u32> = SpareStateStore::new();
        assert!(!s.has(1));
        assert_eq!(s.flip(1, vec![1]), None);
        s.store(1, vec![10]);
        assert!(s.has(1));
        assert_eq!(s.find(1), Some(&vec![10]));
        // flip swaps
        let got = s.flip(1, vec![20]).unwrap();
        assert_eq!(got, vec![10]);
        assert_eq!(s.find(1), Some(&vec![20]));
        // store replaces
        s.store(1, vec![30]);
        assert_eq!(s.find(1), Some(&vec![30]));
        s.forget(1);
        assert!(!s.has(1));
    }

    /// Derived from `tests/FlCtl190dfTests.inc` (`flctl190df_multilink_menu_is_fls`).
    #[test]
    fn flctl190df_multilink_menu_is_fls() {
        fn texts(entries: &[mlmenu::Entry]) -> Vec<String> {
            entries
                .iter()
                .map(|e| match e.kind {
                    Kind::Separator => "-".into(),
                    Kind::Caption => format!("[{}]", e.text),
                    Kind::Item => e.text.clone(),
                })
                .collect()
        }

        let on = vec![
            "[2 parameters selected]",
            "[Automation]",
            "Edit events",
            "Init song with these positions",
            "Init pattern with these positions",
            "-",
            "Create automation clips",
            "[Remote control]",
            "Link to controllers...",
            "Override global links...",
            "[Value]",
            "Randomize",
            "Humanize",
            "-",
            "Cancel",
        ];
        assert_eq!(texts(&mlmenu::build(true, 2)), on);
        assert!(mlmenu::build(true, 2).iter().all(|e| e.enabled));
        assert_eq!(mlmenu::caption_for(true, 1), "1 parameter selected");
        assert_eq!(mlmenu::caption_for(true, 0), "No parameter selected");
        assert_eq!(mlmenu::caption_for(false, 1), "Last tweaked parameter");
        assert_eq!(mlmenu::caption_for(false, 2), "Last 2 tweaked parameters");
        assert_eq!(mlmenu::caption_for(false, 0), "No parameter selected");

        let off = mlmenu::build(false, 2);
        assert_eq!(off.len(), on.len() - 2);
        assert_eq!(off.last().unwrap().action, Action::Humanize);
        assert!(mlmenu::build(false, 0).iter().filter(|e| e.kind == Kind::Item).all(|e| !e.enabled));

        assert!(!mlmenu::ends_multilink(Action::Randomize, true));
        assert!(!mlmenu::ends_multilink(Action::Humanize, true));
        assert!(mlmenu::ends_multilink(Action::InitSong, true));
        assert!(mlmenu::ends_multilink(Action::Cancel, true));
        assert!(mlmenu::ends_multilink(Action::LinkToControllers, true));
        assert!(mlmenu::ends_multilink(Action::EditEvents, true));
    }

    /// Derived from `tests/FlCtl190dfTests.inc` (`flctl190df_randomize_and_humanize_laws`).
    #[test]
    fn flctl190df_randomize_and_humanize_laws() {
        let near = |a: f32, b: f64, tol: f64| ((a as f64) - b).abs() <= tol;
        assert_eq!(mlmenu::randomize(0), 0.0);
        assert_eq!(mlmenu::randomize(u32::MAX), 1.0);
        assert!(near(mlmenu::randomize(0x8000_0000), 0.5, 1.0e-6));

        assert!(near(mlmenu::humanize(0.5, 0), 0.375, 1.0e-7));
        assert!(near(mlmenu::humanize(0.5, u32::MAX), 0.625, 1.0e-6));
        assert!(near(mlmenu::humanize(0.5, 0x8000_0000), 0.5, 1.0e-6));
        assert_eq!(mlmenu::humanize(0.95, u32::MAX), 1.0);
        assert_eq!(mlmenu::humanize(0.05, 0), 0.0);
        for r in [1u32, 12345, 0x4000_0000, 0xC000_0000, 0xFFFF_FFFE] {
            assert!((mlmenu::humanize(0.4, r) - 0.4).abs() <= 0.125 + 1.0e-6);
        }
    }

    /// Derived from `tests/FlCtl190dfTests.inc` (`flctl190df_init_pattern_writes_the_value_at_the_patterns_start`).
    #[test]
    fn flctl190df_init_pattern_writes_the_value_at_the_patterns_start() {
        use lynx_core::song::automation::AutomationTargetKind;
        let mut song = Song::default();
        song.patterns.resize(2, Default::default());
        let t = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, slot: 0, param: 0 };
        assert!(mlmenu::init_pattern(&mut song, 1, t, 0.3));
        assert_eq!(song.patterns[1].events.len(), 1);
        assert_eq!(song.patterns[1].events[0].events.len(), 1);
        assert_eq!(song.patterns[1].events[0].events[0].tick, 0);
        assert_eq!(song.patterns[1].events[0].events[0].value, 0.3);
        assert!(song.patterns[0].events.is_empty());

        song.patterns[1].events[0].events.push(PatternEvent { tick: 96, value: 0.9 });
        assert!(mlmenu::init_pattern(&mut song, 1, t, 0.7));
        assert_eq!(song.patterns[1].events[0].events.len(), 2);
        assert_eq!(song.patterns[1].events[0].events[0].value, 0.7);
        assert!(!mlmenu::init_pattern(&mut song, 1, t, 0.7));

        let pan = AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: 0, slot: 0, param: 0 };
        song.patterns[0].events.push(PatternEvents { target: pan, events: vec![PatternEvent { tick: 48, value: 0.2 }] });
        assert!(mlmenu::init_pattern(&mut song, 0, pan, 0.5));
        assert_eq!(song.patterns[0].events[0].events.len(), 2);
        assert_eq!(song.patterns[0].events[0].events[0].tick, 0);
        assert_eq!(song.patterns[0].events[0].events[1].tick, 48);
        assert!(!mlmenu::init_pattern(&mut song, 5, pan, 0.5));
    }

    /// Derived from `tests/FlCtl190dfTests.inc` (`flctl190df_sample_history_is_fls`).
    #[test]
    fn flctl190df_sample_history_is_fls() {
        let mut h = SampleHistory::default();
        assert_eq!(h.step("a.wav", -1), None);
        h.add("a.wav");
        h.add("b.wav");
        h.add("c.wav");
        assert_eq!(h.list(), &["c.wav".to_string(), "b.wav".to_string(), "a.wav".to_string()]);
        h.add("a.wav");
        assert_eq!(h.list().first().map(String::as_str), Some("c.wav"));
        assert_eq!(h.list().last().map(String::as_str), Some("a.wav"));
        h.add("");
        assert_eq!(h.list().len(), 3);
        assert_eq!(h.step("c.wav", -1).as_deref(), Some("b.wav"));
        assert_eq!(h.step("b.wav", 1).as_deref(), Some("c.wav"));
        assert_eq!(h.step("a.wav", -1), None);
        assert_eq!(h.step("c.wav", 1), None);
        assert_eq!(h.step("x.wav", -1), None);
        for i in 0..40 {
            h.add(&format!("s{i}.wav"));
        }
        assert_eq!(h.list().len(), SampleHistory::CAPACITY);
        assert_eq!(h.list().first().map(String::as_str), Some("s39.wav"));
        assert_eq!(h.list().last().map(String::as_str), Some("s10.wav"));
    }

    /// Derived from `tests/FlCtl190dfTests.inc` (`flctl190df_spare_state_store_and_flip`).
    #[test]
    fn flctl190df_spare_state_store_and_flip() {
        let mut store = SpareStateStore::<u32>::new();
        let (a, b) = (1u32, 2u32);
        assert_eq!(store.flip(a, vec![1]), None);
        store.store(a, vec![1, 2, 3]);
        assert!(store.has(a) && !store.has(b));
        assert_eq!(store.flip(a, vec![9]), Some(vec![1, 2, 3]));
        assert_eq!(store.flip(a, vec![1, 2, 3]), Some(vec![9]));
        store.store(a, vec![5]);
        assert_eq!(store.find(a), Some(&vec![5]));
        store.forget(a);
        assert!(!store.has(a));
    }

    /// Derived from `tests/FlFix190eyTests.inc` (`flfix190ey_multilink_off_menu_has_the_control_column`).
    #[test]
    fn flfix190ey_multilink_off_menu_has_the_control_column() {
        assert!(mlmenu::shows_own_column(false, true));
        assert!(!mlmenu::shows_own_column(true, true));
        assert!(!mlmenu::shows_own_column(false, false));
        assert!(!mlmenu::shows_lynx_one_step_items(false));
        assert!(mlmenu::shows_lynx_one_step_items(true));
        assert_eq!(mlmenu::caption_for(false, 2), "Last 2 tweaked parameters");
    }

    /// Derived from `tests/FlCtl190dfTests.inc` (`flctl190df_channel_envelope_presets_round_trip`).
    #[test]
    fn flctl190df_channel_envelope_presets_round_trip() {
        let mut a = flvoice::Articulator::default();
        a.flags = 1;
        a.envelope = true;
        a.delay = 1234;
        a.attack = 5000;
        a.hold = 600;
        a.decay = 30000;
        a.sustain = 64;
        a.release = 12000;
        a.amount = -50;
        a.lfo_delay = 200;
        a.lfo_attack = 300;
        a.lfo_amount = 40;
        a.lfo_speed = 32000;
        a.lfo_shape = 2;
        a.attack_tension = -60;
        a.decay_tension = 20;
        a.release_tension = 128;
        let bytes = chenv::write(&a);
        assert_eq!(bytes.len(), chenv::SIZE);
        let r: Vec<i32> = bytes.chunks(4).map(|c| i32::from_ne_bytes(c.try_into().unwrap())).collect();
        // the 0xDA record's order
        assert_eq!((r[0], r[1], r[2], r[14], r[15], r[16]), (1, -1, 1234, -60, 20, 128));
        assert_eq!(chenv::read(&bytes), Some(a));
        assert_eq!(chenv::read(&[0u8; 40]), None);
    }

    /// Derived from `tests/FlCtl190dfTests.inc` (`flctl190df_sampler_fl_voice_page_reads_and_writes_fl_values`).
    #[test]
    fn flctl190df_sampler_fl_voice_page_reads_and_writes_fl_values() {
        let mut s = SamplerSettings::default();
        assert!(!flsamplervoice::has(&s));
        s.fl_channel = vec![0; 90];
        for (i, v) in s.fl_channel.iter_mut().enumerate() {
            *v = 1000 + i as i32;
        }
        // the volume envelope "on" with a truthy value of FL's own
        s.fl_channel[17 + 1] = 7;
        assert!(flsamplervoice::has(&s));
        let mut v = flsamplervoice::read(&s);
        assert!(v.articulators[flvoice::VOLUME].envelope);
        assert_eq!(v.articulators[flvoice::VOLUME].delay, 1000 + 17 + 2);
        assert_eq!(v.articulators[flvoice::PITCH].release_tension, 1000 + 68 + 16);
        assert_eq!(v.mod_x, 1085);
        assert_eq!(v.filter_type, 1087);
        let before = s.fl_channel.clone();
        // read and written back: the same values, FL's truthy 7 kept
        flsamplervoice::write(&mut s, &v);
        assert_eq!(s.fl_channel, before);
        v.articulators[flvoice::VOLUME].attack_tension = -100;
        v.articulators[flvoice::VOLUME].delay = 4321;
        v.articulators[flvoice::CUTOFF].envelope = false;
        flsamplervoice::write(&mut s, &v);
        assert_eq!(s.fl_channel[17 + 14], -100);
        assert_eq!(s.fl_channel[17 + 2], 4321);
        assert_eq!(s.fl_channel[34 + 1], 0);
        // PPQ and pan law untouched
        assert_eq!(s.fl_channel[88], 1088);
        assert_eq!(s.fl_channel[89], 1089);
    }

    /// FL's Random(n) is `(r * n) >> 32`: never n, 0 for n = 0 or 1, and the whole scale at both ends.
    #[test]
    fn random_and_humanize_boundaries() {
        assert_eq!(mlmenu::random_below(0, 0), 0);
        assert_eq!(mlmenu::random_below(u32::MAX, 0), 0);
        assert_eq!(mlmenu::random_below(u32::MAX, 1), 0);
        assert_eq!(mlmenu::random_below(u32::MAX, u32::MAX), u32::MAX as i64 - 1);
        for n in [1, 2, 3, 0x4000_0001, u32::MAX] {
            for r in [0, 1, u32::MAX / 2, u32::MAX] {
                let v = mlmenu::random_below(r, n);
                assert!(v >= 0 && v < n as i64, "{r} {n} {v}");
            }
        }
        assert_eq!(mlmenu::randomize(0), 0.0);
        assert_eq!(mlmenu::randomize(u32::MAX), 1.0);
        for r in [0, 1, u32::MAX / 2, u32::MAX] {
            let v = mlmenu::randomize(r);
            assert!((0.0..=1.0).contains(&v));
            // the input is clamped to the scale before the move
            assert_eq!(mlmenu::humanize(-1.0, r), mlmenu::humanize(0.0, r));
            assert_eq!(mlmenu::humanize(2.0, r), mlmenu::humanize(1.0, r));
            assert!((0.0..=1.0).contains(&mlmenu::humanize(0.5, r)));
        }
    }

    /// `initPattern`: the event at tick 0 is updated in place, a later first event gets one in front, other lanes
    /// and events stay, and the value is clamped.
    #[test]
    fn init_pattern_lane_edges() {
        let mut song = Song::default();
        song.patterns.push(Default::default());
        let target = AutomationTarget { kind: lynx_core::song::automation::AutomationTargetKind::ChannelVolume, index: 0, slot: 0, param: 0 };
        let other = AutomationTarget { kind: lynx_core::song::automation::AutomationTargetKind::ChannelPan, ..target };
        song.patterns[0].events.push(PatternEvents {
            target,
            events: vec![PatternEvent { tick: 100, value: 0.2 }],
        });
        assert!(mlmenu::init_pattern(&mut song, 0, target, -1.0)); // clamped to 0
        let lane = &song.patterns[0].events[0];
        assert_eq!(lane.events.len(), 2);
        assert_eq!(lane.events[0], PatternEvent { tick: 0, value: 0.0 });
        assert_eq!(lane.events[1], PatternEvent { tick: 100, value: 0.2 });
        assert!(!mlmenu::init_pattern(&mut song, 0, target, 0.0)); // the same value
        assert!(mlmenu::init_pattern(&mut song, 0, target, 2.0)); // clamped to 1
        assert_eq!(song.patterns[0].events[0].events[0], PatternEvent { tick: 0, value: 1.0 });
        assert_eq!(song.patterns[0].events[0].events[1].tick, 100);
        // another target is another lane
        assert!(mlmenu::init_pattern(&mut song, 0, other, 0.3));
        assert_eq!(song.patterns[0].events.len(), 2);
        assert_eq!(song.patterns[0].events[1].target, other);
        assert!(!mlmenu::init_pattern(&mut song, -1, target, 0.5));
    }

    /// The file / page boundaries: 68-byte records with extra bytes ignored, the 89 or 90-value voice page,
    /// truthy switches kept, spare states per plugin, and the sample history's ends.
    #[test]
    fn chenv_voice_spare_and_history_edges() {
        assert!(chenv::read(&[0u8; 67]).is_none());
        let zero = chenv::read(&[0u8; 68]).unwrap();
        assert_eq!(chenv::write(&zero), vec![0u8; 68]);
        let mut longer = vec![0u8; 68];
        longer.extend([1, 2, 3]);
        assert_eq!(chenv::read(&longer), Some(zero));

        let mut s = SamplerSettings::default();
        assert!(!flsamplervoice::has(&s));
        let before = s.fl_channel.clone();
        flsamplervoice::write(&mut s, &flvoice::Settings::default());
        assert_eq!(s.fl_channel, before); // nothing to write into
        for len in [89, 90] {
            s.fl_channel = vec![0; len];
            assert!(flsamplervoice::has(&s));
        }
        for len in [0, 88, 91] {
            s.fl_channel = vec![0; len];
            assert!(!flsamplervoice::has(&s));
        }
        s.fl_channel = vec![0; 90];
        s.fl_channel[88] = 7;
        s.fl_channel[89] = 8;
        let mut v = flsamplervoice::read(&s);
        s.fl_channel[17 + 1] = -5; // FL's own truthy switch
        v.articulators[flvoice::VOLUME].envelope = true;
        flsamplervoice::write(&mut s, &v);
        assert_eq!(s.fl_channel[17 + 1], -5); // already on: kept as it is
        v.articulators[flvoice::VOLUME].envelope = false;
        flsamplervoice::write(&mut s, &v);
        assert_eq!(s.fl_channel[17 + 1], 0);
        s.fl_channel[17 + 1] = 0;
        v.articulators[flvoice::VOLUME].envelope = true;
        flsamplervoice::write(&mut s, &v);
        assert_eq!(s.fl_channel[17 + 1], -1);
        assert_eq!((s.fl_channel[88], s.fl_channel[89]), (7, 8)); // PPQ and pan law untouched

        let mut store = SpareStateStore::<u32>::new();
        store.store(1, vec![]);
        assert!(store.has(1));
        assert_eq!(store.flip(1, vec![2]), Some(vec![]));
        store.store(2, vec![9]);
        assert_eq!(store.find(1), Some(&vec![2]));
        assert_eq!(store.find(2), Some(&vec![9]));

        let mut h = SampleHistory::default();
        h.add("a");
        h.add("b");
        h.add("c");
        assert_eq!(h.step("b", -1).as_deref(), Some("a"));
        assert_eq!(h.step("b", 1).as_deref(), Some("c"));
        assert_eq!(h.step("c", 1), None);
        assert_eq!(h.step("a", -1), None);
        assert_eq!(h.step("b", 0), None);
        assert_eq!(h.step("missing", -1), None);
        let mut one = SampleHistory::default();
        one.add("x");
        assert_eq!(one.step("x", -1), None);
    }
}
