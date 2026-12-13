//! Round 190df: the FL facts behind three small FL pieces, kept free of UI. Port of
//! `src/core/FlControlMenus.h`: the multilink menu, the sample history, channel envelope presets,
//! the sampler's FL voice page and the plugin spare state.

use std::sync::{Mutex, MutexGuard, OnceLock};

use lynx_core::song::automation::{AutomationTarget, PatternEvent, PatternEvents};
use lynx_core::song::channel::SamplerSettings;
use lynx_core::song::song::Song;

use crate::flvoice;

pub mod mlmenu {
    use super::*;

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

    fn entry(kind: Kind, text: &str, action: Action, enabled: bool) -> Entry {
        Entry { kind, text: text.to_string(), action, enabled }
    }

    pub fn caption_for(multilink_on: bool, count: i32) -> String {
        if count <= 0 {
            return "No parameter selected".to_string();
        }
        if !multilink_on {
            return if count == 1 { "Last tweaked parameter".to_string() } else { "Last 2 tweaked parameters".to_string() };
        }
        format!("{count} parameter{} selected", if count < 2 { "" } else { "s" })
    }

    pub fn build(multilink_on: bool, count: i32) -> Vec<Entry> {
        let any = count > 0;
        let mut e = Vec::new();
        e.push(entry(Kind::Caption, &caption_for(multilink_on, count), Action::None, true));
        e.push(entry(Kind::Caption, "Automation", Action::None, true));
        e.push(entry(Kind::Item, "Edit events", Action::EditEvents, any));
        e.push(entry(Kind::Item, "Init song with these positions", Action::InitSong, any));
        e.push(entry(Kind::Item, "Init pattern with these positions", Action::InitPattern, any));
        e.push(entry(Kind::Separator, "", Action::None, true));
        e.push(entry(Kind::Item, "Create automation clips", Action::CreateClips, any));
        e.push(entry(Kind::Caption, "Remote control", Action::None, true));
        e.push(entry(Kind::Item, "Link to controllers...", Action::LinkToControllers, any));
        e.push(entry(Kind::Item, "Override global links...", Action::OverrideGlobal, any));
        e.push(entry(Kind::Caption, "Value", Action::None, true));
        e.push(entry(Kind::Item, "Randomize", Action::Randomize, any));
        e.push(entry(Kind::Item, "Humanize", Action::Humanize, any));
        if multilink_on {
            e.push(entry(Kind::Separator, "", Action::None, true));
            e.push(entry(Kind::Item, "Cancel", Action::Cancel, true));
        }
        e
    }

    pub fn shows_own_column(multilink_on: bool, has_last_tweaked: bool) -> bool {
        !multilink_on && has_last_tweaked
    }

    pub fn shows_lynx_one_step_items(multilink_on: bool) -> bool {
        multilink_on
    }

    pub fn ends_multilink(a: Action, multilink_on: bool) -> bool {
        if a == Action::Randomize || a == Action::Humanize {
            return !multilink_on;
        }
        a != Action::None
    }

    pub const FULL_SCALE: i64 = 0x4000_0000;

    pub fn random_below(random32: u32, n: u32) -> i64 {
        (((random32 as u64) * (n as u64)) >> 32) as i64
    }

    pub fn randomize(random32: u32) -> f32 {
        (random_below(random32, (FULL_SCALE as u32) + 1) as f64 / FULL_SCALE as f64) as f32
    }

    pub fn humanize(value: f32, random32: u32) -> f32 {
        let now = ((value.clamp(0.0, 1.0) as f64) * FULL_SCALE as f64).round() as i64;
        let mut v = now - 0x800_0000 + random_below(random32, 0x1000_0001);
        if v < 1 {
            v = 0;
        }
        if v > FULL_SCALE {
            v = FULL_SCALE;
        }
        (v as f64 / FULL_SCALE as f64) as f32
    }

    pub fn init_pattern(song: &mut Song, pattern: i32, target: AutomationTarget, value: f32) -> bool {
        if pattern < 0 || pattern as usize >= song.patterns.len() {
            return false;
        }
        let lanes = &mut song.patterns[pattern as usize].events;
        let idx = match lanes.iter().position(|l| l.target == target) {
            Some(i) => i,
            None => {
                lanes.push(PatternEvents { target, events: Vec::new() });
                lanes.len() - 1
            }
        };
        let ev = &mut lanes[idx].events;
        let value = value.clamp(0.0, 1.0);
        if let Some(first) = ev.first_mut() {
            if first.tick == 0 {
                if first.value == value {
                    return false;
                }
                first.value = value;
                return true;
            }
        }
        ev.insert(0, PatternEvent { tick: 0, value });
        true
    }
}

pub mod samplehistory {
    use super::*;

    pub const CAPACITY: usize = 30;

    fn list_cell() -> &'static Mutex<Vec<String>> {
        static LIST: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
        LIST.get_or_init(|| Mutex::new(Vec::new()))
    }

    pub fn list() -> MutexGuard<'static, Vec<String>> {
        list_cell().lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add(path: &str) {
        if path.is_empty() {
            return;
        }
        let mut l = list();
        if l.iter().any(|p| p == path) {
            return;
        }
        l.insert(0, path.to_string());
        while l.len() > CAPACITY {
            l.pop();
        }
    }

    pub fn step(current: &str, delta: i32) -> Option<String> {
        let l = list();
        if l.len() < 2 || delta == 0 {
            return None;
        }
        let i = l.iter().position(|p| p == current)? as i32;
        if delta < 0 && (i + 1) < l.len() as i32 {
            return Some(l[(i + 1) as usize].clone());
        }
        if delta > 0 && i > 0 {
            return Some(l[(i - 1) as usize].clone());
        }
        None
    }
}

pub mod chenv {
    use super::*;

    pub const SIZE: usize = 68;

    pub fn write(a: &flvoice::Articulator) -> Vec<u8> {
        let r = a.to_record();
        let mut bytes = Vec::with_capacity(SIZE);
        for v in r {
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

pub mod sparestate {
    #[derive(Default)]
    pub struct Store {
        kept: Vec<(usize, Vec<u8>)>,
    }

    impl Store {
        pub fn find(&self, plugin: usize) -> Option<&Vec<u8>> {
            self.kept.iter().find(|(p, _)| *p == plugin).map(|(_, b)| b)
        }
        pub fn has(&self, plugin: usize) -> bool {
            self.find(plugin).is_some()
        }
        pub fn store(&mut self, plugin: usize, state: Vec<u8>) {
            if let Some((_, bytes)) = self.kept.iter_mut().find(|(p, _)| *p == plugin) {
                *bytes = state;
                return;
            }
            self.kept.push((plugin, state));
        }
        pub fn flip(&mut self, plugin: usize, current: Vec<u8>) -> Option<Vec<u8>> {
            let (_, bytes) = self.kept.iter_mut().find(|(p, _)| *p == plugin)?;
            let load = std::mem::replace(bytes, current);
            Some(load)
        }
        pub fn forget(&mut self, plugin: usize) {
            self.kept.retain(|(p, _)| *p != plugin);
        }
    }

    pub fn shared() -> std::sync::MutexGuard<'static, Store> {
        static SHARED: std::sync::OnceLock<std::sync::Mutex<Store>> = std::sync::OnceLock::new();
        SHARED
            .get_or_init(|| std::sync::Mutex::new(Store::default()))
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::AutomationTargetKind;
    use mlmenu::{Action, Kind};

    fn texts(entries: &[mlmenu::Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e.kind {
                Kind::Separator => "-".to_string(),
                Kind::Caption => format!("[{}]", e.text),
                Kind::Item => e.text.clone(),
            })
            .collect()
    }

    #[test]
    fn multilink_menu_is_fls() {
        let on = vec![
            "[2 parameters selected]", "[Automation]", "Edit events", "Init song with these positions",
            "Init pattern with these positions", "-", "Create automation clips", "[Remote control]",
            "Link to controllers...", "Override global links...", "[Value]", "Randomize", "Humanize", "-", "Cancel",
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

    #[test]
    fn randomize_and_humanize_laws() {
        let near = |a: f32, b: f32, t: f32| (a - b).abs() <= t;
        assert_eq!(mlmenu::randomize(0), 0.0);
        assert_eq!(mlmenu::randomize(0xFFFF_FFFF), 1.0);
        assert!(near(mlmenu::randomize(0x8000_0000), 0.5, 1.0e-6));
        assert!(near(mlmenu::humanize(0.5, 0), 0.375, 1.0e-7));
        assert!(near(mlmenu::humanize(0.5, 0xFFFF_FFFF), 0.625, 1.0e-6));
        assert!(near(mlmenu::humanize(0.5, 0x8000_0000), 0.5, 1.0e-6));
        assert_eq!(mlmenu::humanize(0.95, 0xFFFF_FFFF), 1.0);
        assert_eq!(mlmenu::humanize(0.05, 0), 0.0);
        for r in [1u32, 12345, 0x4000_0000, 0xC000_0000, 0xFFFF_FFFE] {
            assert!((mlmenu::humanize(0.4, r) - 0.4).abs() <= 0.125 + 1.0e-6);
        }
    }

    #[test]
    fn init_pattern_writes_the_value_at_the_patterns_start() {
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

    #[test]
    fn sample_history_is_fls() {
        {
            let mut l = samplehistory::list();
            l.clear();
        }
        assert_eq!(samplehistory::step("a.wav", -1), None);
        samplehistory::add("a.wav");
        samplehistory::add("b.wav");
        samplehistory::add("c.wav");
        assert_eq!(*samplehistory::list(), vec!["c.wav", "b.wav", "a.wav"]);
        samplehistory::add("a.wav");
        {
            let l = samplehistory::list();
            assert_eq!(l.first().unwrap(), "c.wav");
            assert_eq!(l.last().unwrap(), "a.wav");
        }
        samplehistory::add("");
        assert_eq!(samplehistory::list().len(), 3);
        assert_eq!(samplehistory::step("c.wav", -1).as_deref(), Some("b.wav"));
        assert_eq!(samplehistory::step("b.wav", 1).as_deref(), Some("c.wav"));
        assert_eq!(samplehistory::step("a.wav", -1), None);
        assert_eq!(samplehistory::step("c.wav", 1), None);
        assert_eq!(samplehistory::step("x.wav", -1), None);
        for i in 0..40 {
            samplehistory::add(&format!("s{i}.wav"));
        }
        {
            let mut l = samplehistory::list();
            assert_eq!(l.len(), samplehistory::CAPACITY);
            assert_eq!(l.first().unwrap(), "s39.wav");
            assert_eq!(l.last().unwrap(), "s10.wav");
            l.clear();
        }
    }

    #[test]
    fn channel_envelope_presets_round_trip() {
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
        assert_eq!(bytes.len(), 68);
        let r: Vec<i32> = bytes.chunks(4).map(|c| i32::from_ne_bytes(c.try_into().unwrap())).collect();
        assert_eq!((r[0], r[1], r[2], r[14], r[15], r[16]), (1, -1, 1234, -60, 20, 128));
        assert_eq!(chenv::read(&bytes), Some(a));
        assert_eq!(chenv::read(&vec![0u8; 40]), None);
    }

    #[test]
    fn sampler_fl_voice_page_reads_and_writes_fl_values() {
        let mut s = SamplerSettings::default();
        assert!(!flsamplervoice::has(&s));
        s.fl_channel = vec![0; 90];
        for i in 0..90 {
            s.fl_channel[i] = 1000 + i as i32;
        }
        s.fl_channel[17 + 1] = 7;
        assert!(flsamplervoice::has(&s));
        let mut v = flsamplervoice::read(&s);
        assert!(v.articulators[flvoice::VOLUME].envelope);
        assert_eq!(v.articulators[flvoice::VOLUME].delay, 1000 + 17 + 2);
        assert_eq!(v.articulators[flvoice::PITCH].release_tension, 1000 + 68 + 16);
        assert_eq!(v.mod_x, 1085);
        assert_eq!(v.filter_type, 1087);
        let before = s.fl_channel.clone();
        flsamplervoice::write(&mut s, &v);
        assert_eq!(s.fl_channel, before);
        v.articulators[flvoice::VOLUME].attack_tension = -100;
        v.articulators[flvoice::VOLUME].delay = 4321;
        v.articulators[flvoice::CUTOFF].envelope = false;
        flsamplervoice::write(&mut s, &v);
        assert_eq!(s.fl_channel[17 + 14], -100);
        assert_eq!(s.fl_channel[17 + 2], 4321);
        assert_eq!(s.fl_channel[34 + 1], 0);
        assert_eq!(s.fl_channel[88], 1088);
        assert_eq!(s.fl_channel[89], 1089);
    }

    #[test]
    fn spare_state_store_and_flip() {
        let mut store = sparestate::Store::default();
        let (plugin_a, plugin_b) = (1usize, 2usize);
        assert_eq!(store.flip(plugin_a, vec![1]), None);
        store.store(plugin_a, vec![1, 2, 3]);
        assert!(store.has(plugin_a));
        assert!(!store.has(plugin_b));
        assert_eq!(store.flip(plugin_a, vec![9]), Some(vec![1, 2, 3]));
        assert_eq!(store.flip(plugin_a, vec![1, 2, 3]), Some(vec![9]));
        store.store(plugin_a, vec![5]);
        assert_eq!(store.find(plugin_a), Some(&vec![5]));
        store.forget(plugin_a);
        assert!(!store.has(plugin_a));
    }
}
