//! Port of `src/core/ProjectContents.h` / `.cpp`: what the Browser's "Current project" section lists
//! (patterns, audio files, generators, effects and automation clips).

use lynx_core::song::automation::AutomationTargetKind;
use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::clip::ClipKind;
use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core::song::song::Song;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pattern,
    Sample,
    Generator,
    Effect,
    Automation,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub index: i32,
    pub slot: i32,
    pub name: String,
    pub detail: String,
    pub path: String,
    pub colour: u32,
    pub uses: i32,
    pub plugin: bool,
}

impl Default for Kind {
    fn default() -> Self {
        Kind::Pattern
    }
}

// ProjectContents.h: index and slot start at -1 (derive(Default) would give 0, which reads as
// "the first pattern/channel/insert" instead of "none").
impl Default for Item {
    fn default() -> Self {
        Self {
            kind: Kind::Pattern,
            index: -1,
            slot: -1,
            name: String::new(),
            detail: String::new(),
            path: String::new(),
            colour: 0,
            uses: 0,
            plugin: false,
        }
    }
}

/// Does this instrument play `ChannelDef::sample_path` as audio?
pub fn plays_sample_file(kind: InstrumentKind) -> bool {
    matches!(
        kind,
        InstrumentKind::Sampler
            | InstrumentKind::AudioClip
            | InstrumentKind::Granulizer
            | InstrumentKind::Wavetraveller
            | InstrumentKind::Fruityslicer
            | InstrumentKind::Slicex
    )
}

/// Built-in plugins whose own window takes a dropped sample and plays it.
pub fn plugin_window_takes_sample(kind: InstrumentKind) -> bool {
    matches!(kind, InstrumentKind::Granulizer | InstrumentKind::Wavetraveller | InstrumentKind::Fruityslicer)
}

/// The insert's name ("Master", or "Insert N" when unnamed).
pub fn insert_name(song: &Song, track: i32) -> String {
    if track >= 0 && (track as usize) < song.mixer.size() && !song.mixer[track as usize].name.is_empty() {
        return song.mixer[track as usize].name.clone();
    }
    if track == 0 { "Master".to_string() } else { format!("Insert {track}") }
}

/// The name an effect slot shows (ProjectContents.cpp `effectSlotName`): the plugin name, the
/// original plugin's for a substitute (`substituteOriginalName`: name, else foreign name, else
/// the id — never the slot's own plugin/title), "Soundgoodizer" for the approximation, else the
/// built-in kind name. The slot's `title` is not used here.
pub fn effect_slot_name(slot: &EffectSlot) -> String {
    if slot.kind == EffectKind::Plugin {
        return slot.plugin.name.clone();
    }
    if slot.is_substitute() {
        if !slot.substitute_for.name.is_empty() {
            return slot.substitute_for.name.clone();
        }
        if !slot.substitute_for.foreign.name.is_empty() {
            return slot.substitute_for.foreign.name.clone();
        }
        return slot.substitute_for.id.clone();
    }
    if lynx_core_d::fl_effects::is_soundgoodizer_approx(slot) {
        return "Soundgoodizer".to_string();
    }
    if slot.kind == EffectKind::Patcher && slot.patcher.is_rack() {
        return "Audio Effect Rack".to_string();
    }
    crate::effect_names::effect_kind_name(slot.kind).to_string()
}

pub fn patterns(song: &Song) -> Vec<Item> {
    let mut list = Vec::new();
    for (p, pattern) in song.patterns.iter().enumerate() {
        let mut item = Item { kind: Kind::Pattern, index: p as i32, colour: pattern.colour, ..Default::default() };
        item.name = if pattern.name.is_empty() { format!("Pattern {}", p + 1) } else { pattern.name.clone() };
        for c in song.playlist.iter() {
            if c.kind == ClipKind::Pattern && c.pattern == p as i32 {
                item.uses += 1;
            }
        }
        list.push(item);
    }
    list
}

pub fn samples(song: &Song) -> Vec<Item> {
    let mut list: Vec<Item> = Vec::new();
    let mut add = |path: &str, channel: i32, colour: u32| {
        if path.is_empty() {
            return;
        }
        if let Some(item) = list.iter_mut().find(|i| i.path == path) {
            if item.colour == 0 {
                item.colour = colour;
            }
            item.uses += 1;
            return;
        }
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let name = match file.rfind('.') {
            Some(dot) if dot > 0 => &file[..dot],
            _ => file,
        };
        list.push(Item {
            kind: Kind::Sample,
            index: channel,
            name: name.to_string(),
            path: path.to_string(),
            colour,
            uses: 1,
            ..Default::default()
        });
    };

    for (c, ch) in song.channels.iter().enumerate() {
        if !plays_sample_file(ch.instrument) {
            continue;
        }
        if ch.zones.is_empty() {
            add(&ch.sample_path, c as i32, ch.colour);
        } else {
            for z in &ch.zones {
                add(&z.path, c as i32, ch.colour);
            }
        }
    }
    for track in song.mixer.iter() {
        for slot in track.effects.iter() {
            add(&slot.sample_path, -1, track.colour);
        }
    }
    for item in &mut list {
        if item.uses > 1 {
            item.detail = format!("{}x", item.uses);
        }
    }
    list
}

pub fn generators(song: &Song) -> Vec<Item> {
    let mut list = Vec::new();
    for (c, ch) in song.channels.iter().enumerate() {
        let mut item = Item {
            kind: Kind::Generator,
            index: c as i32,
            name: if ch.name.is_empty() { format!("Channel {}", c + 1) } else { ch.name.clone() },
            plugin: ch.instrument == InstrumentKind::Plugin,
            colour: ch.colour,
            ..Default::default()
        };
        if ch.mixer_track > 0 && (ch.mixer_track as usize) < song.mixer.size() {
            item.detail = insert_name(song, ch.mixer_track);
        }
        if plays_sample_file(ch.instrument) {
            item.path = ch.sample_path.clone();
        }
        list.push(item);
    }
    list
}

pub fn effects(song: &Song) -> Vec<Item> {
    let mut list = Vec::new();
    for (t, track) in song.mixer.iter().enumerate() {
        for (s, slot) in track.effects.iter().enumerate() {
            list.push(Item {
                kind: Kind::Effect,
                index: t as i32,
                slot: s as i32,
                name: effect_slot_name(slot),
                detail: insert_name(song, t as i32),
                colour: track.colour,
                plugin: slot.kind == EffectKind::Plugin,
                ..Default::default()
            });
        }
    }
    list
}

pub fn automations(song: &Song) -> Vec<Item> {
    let mut list = Vec::new();
    for (a, automation) in song.automations.iter().enumerate() {
        let mut item = Item {
            kind: Kind::Automation,
            index: a as i32,
            name: if automation.name.is_empty() { format!("Automation {}", a + 1) } else { automation.name.clone() },
            ..Default::default()
        };
        for c in song.playlist.iter() {
            if c.kind == ClipKind::Automation && c.automation == a as i32 {
                item.uses += 1;
            }
        }
        let t = automation.target;
        let channel_target = matches!(
            t.kind,
            AutomationTargetKind::ChannelVolume
                | AutomationTargetKind::ChannelPan
                | AutomationTargetKind::ChannelParam
                | AutomationTargetKind::ChannelAdjust
        );
        let mixer_target = matches!(
            t.kind,
            AutomationTargetKind::MixerVolume
                | AutomationTargetKind::MixerPan
                | AutomationTargetKind::EffectParam
                | AutomationTargetKind::EffectMix
                | AutomationTargetKind::MixerSend
        );
        if channel_target && t.index >= 0 && (t.index as usize) < song.channels.size() {
            item.colour = song.channels[t.index as usize].colour;
        } else if mixer_target && t.index >= 0 && (t.index as usize) < song.mixer.size() {
            item.colour = song.mixer[t.index as usize].colour;
        }
        if automation.is_live() {
            item.detail = "live".to_string();
        }
        list.push(item);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::Automation;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::mixer::{EffectKind, EffectSlot, MixerTrack};
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::song::Song;
    use lynx_core::cowvector::CowVector;

    // Port of tests/UiFl115Tests.inc (the project-contents part) and the GranDrop check.
    #[test]
    fn flui115_project_samples_once_with_colour_and_uses() {
        let mut song = Song::default();
        song.channels.push(ChannelDef {
            name: "Kick".into(),
            instrument: InstrumentKind::Sampler,
            sample_path: "C:\\Samples\\Kick 01.wav".into(),
            colour: 0xFFAA2233,
            ..Default::default()
        });
        song.channels.push(ChannelDef {
            name: "Vox".into(),
            instrument: InstrumentKind::AudioClip,
            sample_path: "/home/u/vox.take2.wav".into(),
            ..Default::default()
        });
        song.channels.push(ChannelDef {
            name: "Kick".into(),
            instrument: InstrumentKind::Sampler,
            sample_path: "C:\\Samples\\Kick 01.wav".into(),
            colour: 0xFF00FF00,
            ..Default::default()
        });
        song.channels.push(ChannelDef {
            instrument: InstrumentKind::Slayer,
            sample_path: "C:\\FL\\Slayer_Engine.dll".into(),
            ..Default::default()
        });
        song.channels.push(ChannelDef {
            instrument: InstrumentKind::Sampler,
            zones: vec![
                lynx_core::song::channel::SampleZone { path: "/z/a.wav".into(), ..Default::default() },
                lynx_core::song::channel::SampleZone { path: "/z/b.wav".into(), ..Default::default() },
            ],
            sample_path: "/ignored-when-zones.wav".into(),
            ..Default::default()
        });
        let mut mixer = vec![MixerTrack::default(); 2];
        mixer[1].colour = 0xFF0000FF;
        mixer[1].effects.push(EffectSlot { sample_path: "/fx/source.wav".into(), ..Default::default() });
        song.mixer = CowVector::from_vec(mixer);

        let list = samples(&song);
        assert_eq!(list.len(), 5);
        assert_eq!((list[0].name.as_str(), list[0].uses, list[0].colour, list[0].index), ("Kick 01", 2, 0xFFAA2233, 0));
        assert_eq!(list[0].detail, "2x");
        assert_eq!((list[1].name.as_str(), list[1].uses, list[1].detail.as_str(), list[1].index), ("vox.take2", 1, "", 1));
        assert_eq!(list[2].path, "/z/a.wav");
        assert_eq!(list[3].path, "/z/b.wav");
        assert_eq!((list[4].path.as_str(), list[4].colour, list[4].index), ("/fx/source.wav", 0xFF0000FF, -1));
    }

    #[test]
    fn flui115_project_generators_effects_patterns_automation() {
        let mut song = Song::default();
        let mut mixer = vec![MixerTrack::default(); 3];
        mixer[2].name = "VOCALS".into();
        mixer[2].colour = 0xFF112233;
        mixer[2].effects.push(EffectSlot { kind: EffectKind::Reverb, ..Default::default() });
        mixer[0].effects.push(EffectSlot { kind: EffectKind::Plugin, plugin: lynx_core::song::channel::PluginRef { name: "Some EQ".into(), ..Default::default() }, ..Default::default() });
        song.mixer = CowVector::from_vec(mixer);

        song.channels.push(ChannelDef { name: "Lead".into(), mixer_track: 2, colour: 0xFF445566, ..Default::default() });
        song.channels.push(ChannelDef { mixer_track: 1, ..Default::default() });

        let gens = generators(&song);
        assert_eq!(gens.len(), 2);
        assert_eq!((gens[0].name.as_str(), gens[0].detail.as_str(), gens[0].colour), ("Lead", "VOCALS", 0xFF445566));
        assert_eq!((gens[1].name.as_str(), gens[1].detail.as_str()), ("Channel 2", "Insert 1"));

        let fx = effects(&song);
        assert_eq!(fx.len(), 2);
        assert_eq!((fx[0].index, fx[0].detail.as_str(), fx[0].name.as_str(), fx[0].plugin), (0, "Master", "Some EQ", true));
        assert_eq!((fx[1].index, fx[1].slot, fx[1].detail.as_str(), fx[1].colour, fx[1].plugin), (2, 0, "VOCALS", 0xFF112233, false));
        assert!(!fx[1].name.is_empty());

        song.patterns = vec![Pattern::default(), Pattern::default()];
        song.patterns[0].name = "Drums".into();
        song.patterns[1].colour = 0xFF778899;
        let c = Clip::default();
        song.playlist.push(c.clone());
        song.playlist.push(c);
        let pats = patterns(&song);
        assert_eq!(pats.len(), 2);
        assert_eq!((pats[0].name.as_str(), pats[0].uses), ("Drums", 2));
        assert_eq!((pats[1].name.as_str(), pats[1].uses, pats[1].colour), ("Pattern 2", 0, 0xFF778899));

        let mut au = Automation::default();
        au.name = "Cutoff".into();
        au.target.kind = AutomationTargetKind::MixerVolume;
        au.target.index = 2;
        song.automations.push(au);
        let mut ac = Clip::default();
        ac.kind = ClipKind::Automation;
        ac.automation = 0;
        song.playlist.push(ac);
        let autos = automations(&song);
        assert_eq!((autos.len(), autos[0].uses, autos[0].colour), (1, 1, 0xFF112233));
    }

    #[test]
    fn effect_slot_name_matches_cpp_precedence() {
        // Substitute with only an id: C++ returns the id, not the kind name or the title.
        let mut slot = EffectSlot { kind: EffectKind::Eq, title: "My Title".into(), ..Default::default() };
        slot.substitute_for.id = "VST3:SomeEQ".into();
        assert_eq!(effect_slot_name(&slot), "VST3:SomeEQ");
        // A plain slot's title is ignored by the C++ (effectInfo().name wins).
        let plain = EffectSlot { kind: EffectKind::Reverb, title: "My Title".into(), ..Default::default() };
        assert_eq!(effect_slot_name(&plain), "Reverb");
        // Soundgoodizer approximation (parallel + 12-byte state + 1 branch) shows its own name.
        let sg = lynx_core_d::fl_effects::soundgoodizer_approx_slot(2, 600);
        assert_eq!(sg.kind, EffectKind::Parallel);
        assert_eq!(effect_slot_name(&sg), "Soundgoodizer");
        // Item defaults: index/slot are -1 in the C++.
        let item = Item::default();
        assert_eq!((item.index, item.slot), (-1, -1));
        let mut song = Song::default();
        song.patterns.push(Pattern { name: "P".into(), ..Default::default() });
        assert_eq!(patterns(&song)[0].slot, -1);
    }

    // ProjectContents.cpp `insertName` / `playsSampleFile` / `pluginWindowTakesSample`: every branch and bound.
    #[test]
    fn insert_name_and_sample_kinds_match_cpp() {
        let mut song = Song::default();
        song.mixer = CowVector::from_vec(vec![MixerTrack::default(); 3]);
        song.mixer.edit()[0].name = "MASTER FX".into();
        song.mixer.edit()[2].name = "VOCALS".into();
        assert_eq!(insert_name(&song, 0), "MASTER FX");
        assert_eq!(insert_name(&song, 2), "VOCALS");
        song.mixer.edit()[0].name.clear();
        assert_eq!(insert_name(&song, 0), "Master"); // track 0 unnamed
        assert_eq!(insert_name(&song, 1), "Insert 1");
        assert_eq!(insert_name(&song, 3), "Insert 3"); // past the mixer
        assert_eq!(insert_name(&song, -1), "Insert -1"); // negative

        // playsSampleFile: the six instruments that play ChannelDef::samplePath as audio
        for kind in [
            InstrumentKind::Sampler,
            InstrumentKind::AudioClip,
            InstrumentKind::Granulizer,
            InstrumentKind::Wavetraveller,
            InstrumentKind::Fruityslicer,
            InstrumentKind::Slicex,
        ] {
            assert!(plays_sample_file(kind), "{kind:?}");
        }
        for kind in [InstrumentKind::Slayer, InstrumentKind::Harmor, InstrumentKind::Synth, InstrumentKind::Plugin] {
            assert!(!plays_sample_file(kind), "{kind:?}");
        }
        // pluginWindowTakesSample: the Granulizer, Wavetraveller and Fruity Slicer only
        for kind in [InstrumentKind::Granulizer, InstrumentKind::Wavetraveller, InstrumentKind::Fruityslicer] {
            assert!(plugin_window_takes_sample(kind), "{kind:?}");
        }
        for kind in [InstrumentKind::Sampler, InstrumentKind::Slicex, InstrumentKind::AudioClip, InstrumentKind::Harmor] {
            assert!(!plugin_window_takes_sample(kind), "{kind:?}");
        }
    }

    #[test]
    fn grandrop165_granulizer_window_takes_a_dropped_sample() {
        assert!(plugin_window_takes_sample(InstrumentKind::Granulizer));
        assert!(!plugin_window_takes_sample(InstrumentKind::Sampler));
        assert!(!plugin_window_takes_sample(InstrumentKind::Harmor));
    }
}
