//! What the Browser's "Current project" section lists (FL's Browser > Project, interpreted;
//! REA_rodada115): the patterns, the audio files the project uses, the generators (channels) and
//! the automation clips, each with the colour of what it belongs to and a short detail. Port of
//! the in-crate parts of `core/ProjectContents.{h,cpp}`; `effects` needs the effect-slot naming of
//! `core/Effects.h` / `core/PluginSubstitutes.h` / `core/FlEffects.h` (another crate).

use crate::song::channel::{ChannelDef, InstrumentKind};
use crate::song::clip::ClipKind;
use crate::song::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Pattern,
    Sample,
    Generator,
    Effect,
    Automation,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub index: i32, // pattern / channel / insert / automation index; samples: the first channel that uses the file
    pub slot: i32,  // effects: the slot in the insert
    pub name: String,
    pub detail: String, // shown dimmed after the name: "(Kick)", the insert's name, "3 channels"...
    pub path: String,   // samples: the audio file
    pub colour: u32,    // 0xFFRRGGBB of what the item belongs to; 0 = none (the UI picks one)
    pub uses: i32,      // samples: channels and effects that play the file; patterns: clips in the Playlist
    pub plugin: bool,   // generators / effects: a third-party plugin
}

// Does this instrument play `ChannelDef::sample_path` as audio (and not as the path of an engine file)?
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

// Built-in plugins whose own window takes a dropped sample (Browser or system) and plays it, as
// FL's do: the Granulizer. The Sampler's waveform has its own drop target.
pub fn plugin_window_takes_sample(kind: InstrumentKind) -> bool {
    matches!(kind, InstrumentKind::Granulizer | InstrumentKind::Wavetraveller | InstrumentKind::Fruityslicer)
}

// The insert's name ("Master", or "Insert N" when unnamed).
pub fn insert_name(song: &Song, track: i32) -> String {
    if track >= 0 && (track as usize) < song.mixer.size() && !song.mixer[track as usize].name.is_empty() {
        return song.mixer[track as usize].name.clone();
    }
    if track == 0 { "Master".to_string() } else { format!("Insert {track}") }
}

pub fn patterns(song: &Song) -> Vec<Item> {
    let mut list = Vec::new();
    for p in 0..song.patterns.len() {
        let pattern = &song.patterns[p];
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

// Every audio file used by a channel (sample, audio clip, sampler zones) or an effect (source
// sample), once, in the order first used; `colour` and `index` come from the first channel using it.
pub fn samples(song: &Song) -> Vec<Item> {
    let mut list: Vec<Item> = Vec::new();

    fn add(list: &mut Vec<Item>, path: &str, channel: i32, colour: u32) {
        if path.is_empty() {
            return;
        }
        let at = list.iter().position(|i| i.path == path);
        let k = match at {
            None => {
                let mut item = Item { kind: Kind::Sample, index: channel, path: path.to_string(), colour, ..Default::default() };
                let slash = path.rfind(['/', '\\']);
                item.name = match slash { Some(s) => path[s + 1..].to_string(), None => path.to_string() };
                if let Some(dot) = item.name.rfind('.') {
                    if dot > 0 {
                        item.name.truncate(dot);
                    }
                }
                list.push(item);
                list.len() - 1
            }
            Some(k) => {
                if list[k].colour == 0 {
                    list[k].colour = colour;
                }
                k
            }
        };
        list[k].uses += 1;
    }

    for c in 0..song.channels.size() {
        let ch: &ChannelDef = &song.channels[c];
        if !plays_sample_file(ch.instrument) {
            continue;
        }
        if ch.zones.is_empty() {
            add(&mut list, &ch.sample_path, c as i32, ch.colour);
        } else {
            for z in &ch.zones {
                add(&mut list, &z.path, c as i32, ch.colour);
            }
        }
    }

    for t in 0..song.mixer.size() {
        for slot in song.mixer[t].effects.iter() {
            add(&mut list, &slot.sample_path, -1, song.mixer[t].colour);
        }
    }

    // the detail: how many places play it
    for item in &mut list {
        if item.uses > 1 {
            item.detail = format!("{}x", item.uses);
        }
    }
    list
}

// Channels: the instrument's name with the insert it plays into as the detail.
pub fn generators(song: &Song) -> Vec<Item> {
    let mut list = Vec::new();
    for c in 0..song.channels.size() {
        let ch = &song.channels[c];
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

pub fn automations(song: &Song) -> Vec<Item> {
    use crate::song::automation::AutomationTargetKind::*;
    let mut list = Vec::new();
    for a in 0..song.automations.size() {
        let automation = &song.automations[a];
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
        // the colour of what it moves: a channel's or an insert's
        let t = &automation.target;
        if matches!(t.kind, ChannelVolume | ChannelPan | ChannelParam | ChannelAdjust)
            && t.index >= 0
            && (t.index as usize) < song.channels.size()
        {
            item.colour = song.channels[t.index as usize].colour;
        } else if matches!(t.kind, MixerVolume | MixerPan | EffectParam | EffectMix | MixerSend)
            && t.index >= 0
            && (t.index as usize) < song.mixer.size()
        {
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
    use crate::song::automation::{Automation, AutomationTargetKind};
    use crate::song::channel::{ChannelDef, SampleZone};
    use crate::song::clip::{Clip, ClipKind};
    use crate::song::mixer::{EffectSlot, MixerTrack};

    // flui115_project_samples_once_with_colour_and_uses
    #[test]
    fn project_samples_once_with_colour_and_uses() {
        let mut song = Song::default();
        let kick = ChannelDef {
            name: "Kick".to_string(),
            instrument: InstrumentKind::Sampler,
            sample_path: "C:\\Samples\\Kick 01.wav".to_string(),
            colour: 0xFFAA2233,
            ..Default::default()
        };
        song.channels.push(kick.clone());

        let clip = ChannelDef {
            name: "Vox".to_string(),
            instrument: InstrumentKind::AudioClip,
            sample_path: "/home/u/vox.take2.wav".to_string(),
            ..Default::default()
        };
        song.channels.push(clip);

        let mut again = kick; // the same file on another channel
        again.colour = 0xFF00FF00;
        song.channels.push(again);

        let engine_file = ChannelDef {
            instrument: InstrumentKind::Slayer, // a path that is an engine file, not audio
            sample_path: "C:\\FL\\Slayer_Engine.dll".to_string(),
            ..Default::default()
        };
        song.channels.push(engine_file);

        let mut zones = ChannelDef {
            instrument: InstrumentKind::Sampler,
            sample_path: "/ignored-when-zones.wav".to_string(),
            ..Default::default()
        };
        zones.zones.push(SampleZone { path: "/z/a.wav".to_string(), ..Default::default() });
        zones.zones.push(SampleZone { path: "/z/b.wav".to_string(), ..Default::default() });
        song.channels.push(zones);

        song.mixer.resize(2, MixerTrack::default());
        song.mixer.edit()[1].colour = 0xFF0000FF;
        let newtone = EffectSlot { sample_path: "/fx/source.wav".to_string(), ..Default::default() };
        song.mixer.edit()[1].effects.push(newtone);

        let list = samples(&song);
        assert_eq!(list.len(), 5);
        assert!(list[0].name == "Kick 01" && list[0].uses == 2 && list[0].colour == 0xFFAA2233 && list[0].index == 0);
        assert_eq!(list[0].detail, "2x");
        assert!(list[1].name == "vox.take2" && list[1].uses == 1 && list[1].detail.is_empty() && list[1].index == 1);
        assert!(list[2].path == "/z/a.wav" && list[3].path == "/z/b.wav");
        assert!(list[4].path == "/fx/source.wav" && list[4].colour == 0xFF0000FF && list[4].index == -1);
    }

    // flui115_project_generators_effects_patterns_automation (the generators / patterns / automation lines;
    // the effects need the effect-slot naming of another crate)
    #[test]
    fn project_generators_patterns_automation() {
        let mut song = Song::default();
        song.mixer.resize(3, MixerTrack::default());
        song.mixer.edit()[2].name = "VOCALS".to_string();
        song.mixer.edit()[2].colour = 0xFF112233;

        let a = ChannelDef { name: "Lead".to_string(), mixer_track: 2, colour: 0xFF445566, ..Default::default() };
        song.channels.push(a);
        let b = ChannelDef { mixer_track: 1, ..Default::default() }; // unnamed insert
        song.channels.push(b);

        let gens = generators(&song);
        assert_eq!(gens.len(), 2);
        assert!(gens[0].name == "Lead" && gens[0].detail == "VOCALS" && gens[0].colour == 0xFF445566);
        assert!(gens[1].name == "Channel 2" && gens[1].detail == "Insert 1");

        song.patterns.push(Default::default());
        song.patterns.push(Default::default());
        song.patterns[0].name = "Drums".to_string();
        song.patterns[1].colour = 0xFF778899;
        let c = Clip { pattern: 0, ..Default::default() };
        song.playlist.push(c.clone());
        song.playlist.push(c);
        let pats = patterns(&song);
        assert!(pats.len() == 2 && pats[0].name == "Drums" && pats[0].uses == 2);
        assert!(pats[1].name == "Pattern 2" && pats[1].uses == 0 && pats[1].colour == 0xFF778899);

        let mut au = Automation::default();
        au.name = "Cutoff".to_string();
        au.target.kind = AutomationTargetKind::MixerVolume;
        au.target.index = 2;
        song.automations.push(au);
        let ac = Clip { kind: ClipKind::Automation, automation: 0, ..Default::default() };
        song.playlist.push(ac);
        let autos = automations(&song);
        assert!(autos.len() == 1 && autos[0].uses == 1 && autos[0].colour == 0xFF112233);
    }
}
