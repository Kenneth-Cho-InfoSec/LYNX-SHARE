//! Issue #232, stage 2 (round 190nz, docs/design/PROJECT_TABS.md; a LYNX extra: FL Studio's clipboard stays inside
//! one copy of the program): copy in one LYNX SHARE window, paste in another. What is copied travels as a
//! "fragment", a Song that holds only what the copied things need (src/engine/CrossClipboard.h writes it as LYNX's
//! JSON on the system clipboard); the other window merges it into its own project here. JUCE-free. Port of
//! `core/CrossPaste.{h,cpp}`.
//!
//! Boundary: `itemnotes::carry` (clip-note text into the other song) is ported locally below — its home module,
//! `core/ItemNotes.h`, is not in this crate; the logic is the same ten lines.

use std::collections::{BTreeMap, BTreeSet};

use crate::cowvector::CowVector;

use super::automation::{Automation, AutomationTarget, AutomationTargetKind, PatternEvents};
use super::channel::{ChannelDef, InstrumentKind};
use super::clip::{Clip, ClipKind};
use super::groove;
use super::note::Note;
use super::pattern::{ChannelLoop, Pattern};
use super::project::Groove;
use super::rackops;
use super::session_ids::refs;
use super::song::Song;
use super::trackclips::Carried;

type IndexMap = BTreeMap<i32, i32>;

fn mapped(map: &IndexMap, index: i32) -> i32 {
    map.get(&index).copied().unwrap_or(-1)
}

// itemnotes::carry (core/ItemNotes.h, ported locally): a clip copied into another song: its note's text goes along
// as an entry of `to`; `map` (from's 1-based entry → to's) is shared by one paste so copies keep sharing their text.
fn carry_note(from: &Song, to: &mut Song, note: u16, map: &mut BTreeMap<u16, u16>) -> u16 {
    if note == 0 || note as usize > from.clip_notes.len() || from.clip_notes[(note - 1) as usize].is_empty() {
        return 0;
    }
    if let Some(&m) = map.get(&note) {
        return m;
    }
    if to.clip_notes.len() >= 0xffff {
        return 0;
    }
    to.clip_notes.push(from.clip_notes[(note - 1) as usize].clone());
    let mapped = to.clip_notes.len() as u16;
    map.insert(note, mapped);
    mapped
}

// a target on a channel follows the channel; one whose channel did not come along goes silent
fn remap_target(t: &mut AutomationTarget, channels: &IndexMap) {
    if !refs::targets_channel(t) {
        return;
    }
    t.index = mapped(channels, t.index);
    if t.index < 0 {
        *t = AutomationTarget::default();
    }
}

fn remap_automation(a: &mut Automation, channels: &IndexMap) {
    remap_target(&mut a.target, channels);
    for link in &mut a.links {
        remap_target(&mut link.target, channels);
    }
    if a.source.channel >= 0 {
        a.source.channel = mapped(channels, a.source.channel);
    }
    a.uid = 0;
}

fn remap_pattern(p: &mut Pattern, channels: &IndexMap) {
    for n in p.notes.edit() {
        n.channel = mapped(channels, n.channel);
    }
    p.notes.edit().retain(|n: &Note| n.channel >= 0);
    for l in &mut p.channel_loops {
        l.channel = mapped(channels, l.channel);
    }
    p.channel_loops.retain(|l: &ChannelLoop| l.channel >= 0);
    for lane in &mut p.events {
        remap_target(&mut lane.target, channels);
    }
    p.events.retain(|e: &PatternEvents| e.target.kind != AutomationTargetKind::None);
    p.uid = 0;
    p.sort_notes();
}

fn channels_of_pattern(p: &Pattern, out: &mut BTreeSet<i32>) {
    for n in p.notes.iter() {
        out.insert(n.channel);
    }
    for l in &p.channel_loops {
        out.insert(l.channel);
    }
    for lane in &p.events {
        if refs::targets_channel(&lane.target) {
            out.insert(lane.target.index);
        }
    }
}

fn channels_of_automation(a: &Automation, out: &mut BTreeSet<i32>) {
    if refs::targets_channel(&a.target) {
        out.insert(a.target.index);
    }
    for link in &a.links {
        if refs::targets_channel(&link.target) {
            out.insert(link.target.index);
        }
    }
    if a.source.channel >= 0 {
        out.insert(a.source.channel);
    }
}

// a channel that arrives in another project (or again in this one) is a new channel: its own instance, no uid, no
// frozen audio of the original, not a pad of a Simple Sampler track, not a Loop Starter channel
fn arriving(mut c: ChannelDef) -> ChannelDef {
    c.uid = 0;
    c.instance.renew();
    c.freeze = Default::default();
    c.simple_pad = Default::default();
    c.loop_starter_pattern = -1;
    c.loop_starter_slot.clear();
    c.loop_starter_category.clear();
    c
}

// the rack group named as the fragment's group `group` in `song` (added when missing); -1 for none
fn group_in(song: &mut Song, fragment: &Song, group: i32) -> i32 {
    if group < 0 || group as usize >= fragment.channel_groups.len() {
        return -1;
    }
    let name = fragment.channel_groups[group as usize].clone();
    if let Some(at) = song.channel_groups.iter().position(|g| *g == name) {
        return at as i32;
    }
    song.channel_groups.push(name);
    song.channel_groups.len() as i32 - 1
}

// a channel of the fragment as it goes into `song`: rack group by name, its insert number when the song has it
fn placed(song: &mut Song, fragment: &Song, source: &ChannelDef) -> ChannelDef {
    let mut c = arriving(source.clone());
    c.group = group_in(song, fragment, source.group);
    if song.mixer.is_empty() || c.mixer_track < 0 || c.mixer_track as usize >= song.mixer.size() {
        c.mixer_track = 0;
    }
    c
}

fn equal_pattern_without_uid(a: &Pattern, b: &Pattern) -> bool {
    let mut a = a.clone();
    let mut b = b.clone();
    a.uid = 0;
    b.uid = 0;
    a == b
}

fn equal_automation_without_uid(a: &Automation, b: &Automation) -> bool {
    let mut a = a.clone();
    let mut b = b.clone();
    a.uid = 0;
    b.uid = 0;
    a == b
}

fn same_groove(a: &Groove, b: &Groove) -> bool {
    let mut a = a.clone();
    let mut b = b.clone();
    a.id = 0;
    b.id = 0;
    a == b
}

/// A channel the other project already has: the same name and the same sound source (instrument kind; the plugin for
/// a plugin channel, the sample for a Sampler / audio clip channel). Its settings and plugin state may differ: an
/// album's songs share their channels, each tuned for its song.
pub fn same_channel(a: &ChannelDef, b: &ChannelDef) -> bool {
    if a.name != b.name || a.instrument != b.instrument {
        return false;
    }
    match a.instrument {
        InstrumentKind::Plugin => a.plugin.id == b.plugin.id,
        InstrumentKind::Sampler | InstrumentKind::AudioClip => a.sample_path == b.sample_path,
        _ => true,
    }
}

/// The fragment for `clips` (clips of `song`): the patterns they play (the copied track clips of `carried` first),
/// the audio clip channels and automation clips they play, the channels the patterns' notes, loop points and event
/// lanes use and the channels the automation clips drive, the audio clips' envelopes and the clips' grooves. The
/// clips go into the fragment's playlist with every index into the fragment (and no uid). `source_channels`, when
/// given, gets the song's channel index of each fragment channel (for their plugins' live states).
pub fn clips_fragment(
    song: &Song,
    clips: &[Clip],
    carried: &Carried,
    mut source_channels: Option<&mut Vec<i32>>,
) -> Song {
    let mut f = Song::default();
    f.bpm = song.bpm;
    f.fl_trial_saved = song.fl_trial_saved; // (round 190qt: the copy carries its project's FL trial mark)
    f.beats_per_bar = song.beats_per_bar;
    f.beat_unit = song.beat_unit;
    f.patterns.clear();
    f.channels = CowVector::new();
    f.playlist = CowVector::new();

    // what the clips play, from the source song (or the carried copy of a track clip a cut may have deleted)
    let pattern_of = |index: i32| -> Option<&Pattern> {
        for (at, p) in &carried.patterns {
            if *at == index {
                return Some(p);
            }
        }
        if index >= 0 && (index as usize) < song.patterns.len() {
            Some(&song.patterns[index as usize])
        } else {
            None
        }
    };

    let mut channels: BTreeSet<i32> = BTreeSet::new();
    for c in clips {
        if c.kind == ClipKind::Pattern {
            if let Some(p) = pattern_of(c.pattern) {
                channels_of_pattern(p, &mut channels);
            }
        } else if c.kind == ClipKind::Audio {
            if c.channel >= 0 && (c.channel as usize) < song.channels.size() {
                channels.insert(c.channel);
            }
        } else if c.automation >= 0 && (c.automation as usize) < song.automations.size() {
            channels_of_automation(&song.automations[c.automation as usize], &mut channels);
        }
    }

    let mut channel_map: IndexMap = BTreeMap::new();
    for &ch in &channels {
        if ch >= 0 && (ch as usize) < song.channels.size() {
            channel_map.insert(ch, f.channels.size() as i32);
            f.channels.push(song.channels[ch as usize].clone()); // (its layer children: the fragment's indices below)
            if let Some(src) = &mut source_channels {
                src.push(ch);
            }
        }
    }
    for c in f.channels.edit() {
        for k in &mut c.layer.children {
            *k = mapped(&channel_map, *k);
        }
        c.layer.children.retain(|k| *k >= 0);
        c.uid = 0;
    }
    f.channel_groups = song.channel_groups.clone();

    let mut pattern_map: IndexMap = BTreeMap::new();
    let mut automation_map: IndexMap = BTreeMap::new();
    let mut envelope_map: IndexMap = BTreeMap::new();
    let mut note_map: BTreeMap<u16, u16> = BTreeMap::new(); // (round 190tj: the clips' notes go along)
    let mut grooves: BTreeSet<u32> = BTreeSet::new();
    for clip in clips {
        let mut c = clip.clone();
        c.note = carry_note(song, &mut f, c.note, &mut note_map);
        if c.kind == ClipKind::Pattern {
            let Some(p) = pattern_of(c.pattern) else {
                continue;
            };
            if !pattern_map.contains_key(&c.pattern) {
                let mut copy = p.clone();
                remap_pattern(&mut copy, &channel_map);
                pattern_map.insert(c.pattern, f.patterns.len() as i32);
                f.patterns.push(copy);
            }
            c.pattern = pattern_map[&c.pattern];
            if c.groove != 0 && groove::find(&song.grooves, c.groove).is_some() {
                grooves.insert(c.groove);
            } else {
                c.groove = 0;
            }
        } else if c.kind == ClipKind::Audio {
            c.channel = mapped(&channel_map, c.channel);
            if c.channel < 0 {
                continue;
            }
            if c.envelope >= 0 && (c.envelope as usize) < song.clip_envelopes.len() {
                if !envelope_map.contains_key(&c.envelope) {
                    envelope_map.insert(c.envelope, f.clip_envelopes.len() as i32);
                    f.clip_envelopes.push(song.clip_envelopes[c.envelope as usize].clone());
                }
                c.envelope = envelope_map[&c.envelope];
            } else {
                c.envelope = -1;
            }
        } else {
            if c.automation < 0 || (c.automation as usize) >= song.automations.size() {
                continue;
            }
            if !automation_map.contains_key(&c.automation) {
                let mut copy = song.automations[c.automation as usize].clone();
                remap_automation(&mut copy, &channel_map);
                automation_map.insert(c.automation, f.automations.size() as i32);
                f.automations.push(copy);
            }
            c.automation = automation_map[&c.automation];
        }
        c.uid = 0;
        c.grid_slot = -1;
        f.playlist.push(c);
    }
    for &id in &grooves {
        if let Some(g) = groove::find(&song.grooves, id) {
            let g = g.clone();
            f.grooves.grooves.push(g);
        }
    }
    f.grooves.amount = song.grooves.amount;
    f
}

/// Merges a fragment into `song` (one edit, e.g. inside AudioEngine::editSong) and returns its clips with indices
/// into `song`, ready to be placed. Channels the song already has (sameChannel) are used as they are; the others
/// are added at the end of the Channel Rack. A pattern or automation clip equal to one of the song's is that one
/// (pasting the same thing twice adds nothing new); the rest is added: patterns, automation clips, clip envelopes,
/// grooves (one with the same name and settings is reused). Mixer, VCA and tempo targets keep their numbers.
/// A fragment of a project from an FL trial save (Song::flTrialSaved, round 190qt) gives `song` the mark (both kinds).
pub fn import_clips(song: &mut Song, fragment: &Song) -> Vec<Clip> {
    // only what the fragment's clips play (a fragment read back from JSON may carry a default pattern of its own)
    let mut patterns: BTreeSet<i32> = BTreeSet::new();
    let mut automations: BTreeSet<i32> = BTreeSet::new();
    let mut channels: BTreeSet<i32> = BTreeSet::new();
    for c in fragment.playlist.iter() {
        if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < fragment.patterns.len() {
            patterns.insert(c.pattern);
            channels_of_pattern(&fragment.patterns[c.pattern as usize], &mut channels);
        } else if c.kind == ClipKind::Audio {
            channels.insert(c.channel);
        } else if c.kind == ClipKind::Automation
            && c.automation >= 0
            && (c.automation as usize) < fragment.automations.size()
        {
            automations.insert(c.automation);
            channels_of_automation(&fragment.automations[c.automation as usize], &mut channels);
        }
    }

    // channels: the song's own where it has the same one, else a copy at the end of the rack
    let mut channel_map: IndexMap = BTreeMap::new();
    let mut added: Vec<i32> = Vec::new(); // fragment channels that came in as new channels
    for &i in &channels {
        if i < 0 || (i as usize) >= fragment.channels.size() {
            continue;
        }
        let c = fragment.channels[i as usize].clone();
        if let Some(at) = song.channels.iter().position(|own| same_channel(own, &c)) {
            channel_map.insert(i, at as i32);
        } else {
            let mut copy = placed(song, fragment, &c);
            copy.layer.children.clear();
            let at = rackops::insert_channel(song, song.channels.size() as i32, copy); // (at the end: no index moves)
            channel_map.insert(i, at);
            added.push(i);
        }
    }
    // the layer children of an added channel: the channels its children became (a channel the song had keeps its own)
    for &i in &added {
        let children = fragment.channels[i as usize].layer.children.clone();
        for k in children {
            if let Some(&m) = channel_map.get(&k).filter(|&&m| m >= 0 && m != channel_map[&i]) {
                song.channels.edit()[channel_map[&i] as usize].layer.children.push(m);
            }
        }
    }

    let mut pattern_map: IndexMap = BTreeMap::new();
    for &i in &patterns {
        let mut p = fragment.patterns[i as usize].clone();
        remap_pattern(&mut p, &channel_map);
        if !p.track_clip {
            // (a track clip is always a clip of its own, as every copy of one)
            if let Some(at) = song.patterns.iter().position(|own| equal_pattern_without_uid(own, &p)) {
                pattern_map.insert(i, at as i32);
                continue;
            }
        }
        pattern_map.insert(i, song.patterns.len() as i32);
        song.patterns.push(p);
    }

    let mut automation_map: IndexMap = BTreeMap::new();
    for &i in &automations {
        let mut a = fragment.automations[i as usize].clone();
        remap_automation(&mut a, &channel_map);
        if a.target.kind == AutomationTargetKind::VcaLevel && a.target.index >= song.vcas.len() as i32 {
            a.target = AutomationTarget::default();
        }
        if let Some(at) = song.automations.iter().position(|own| equal_automation_without_uid(own, &a)) {
            automation_map.insert(i, at as i32);
            continue;
        }
        automation_map.insert(i, song.automations.size() as i32);
        song.automations.push(a);
    }

    let mut envelope_map: IndexMap = BTreeMap::new();
    for i in 0..fragment.clip_envelopes.len() {
        envelope_map.insert(i as i32, song.clip_envelopes.len() as i32);
        song.clip_envelopes.push(fragment.clip_envelopes[i].clone());
    }

    let mut groove_map: BTreeMap<u32, u32> = BTreeMap::new();
    for g in &fragment.grooves.grooves {
        let same = song.grooves.grooves.iter().find(|own| same_groove(own, g));
        let id = match same {
            Some(own) => own.id,
            None => groove::add(&mut song.grooves, g.clone()),
        };
        groove_map.insert(g.id, id);
    }

    let mut out: Vec<Clip> = Vec::new();
    let mut note_map: BTreeMap<u16, u16> = BTreeMap::new(); // (round 190tj: the clips' notes go along)
    for clip in fragment.playlist.iter() {
        let mut c = clip.clone();
        c.note = carry_note(fragment, song, c.note, &mut note_map);
        if c.kind == ClipKind::Pattern {
            c.pattern = mapped(&pattern_map, c.pattern);
            if c.pattern < 0 {
                continue;
            }
            c.groove = groove_map.get(&c.groove).copied().unwrap_or(0);
        } else if c.kind == ClipKind::Audio {
            c.channel = mapped(&channel_map, c.channel);
            if c.channel < 0 {
                continue;
            }
            c.envelope = if c.envelope >= 0 { mapped(&envelope_map, c.envelope) } else { -1 };
        } else {
            c.automation = mapped(&automation_map, c.automation);
            if c.automation < 0 {
                continue;
            }
        }
        c.uid = 0;
        c.grid_slot = -1;
        out.push(c);
    }
    if !out.is_empty() && fragment.fl_trial_saved {
        // (round 190qt: content from an FL trial save keeps the mark, never the reverse)
        song.fl_trial_saved = true;
    }
    out
}

/// The fragment for the channels `channels` of `song` (in rack order): the channels with their instruments, plugin
/// states and samples (paths), and the rack groups they are in.
pub fn channels_fragment(song: &Song, mut channels: Vec<i32>) -> Song {
    channels.sort();
    channels.dedup();
    let mut f = Song::default();
    f.bpm = song.bpm;
    f.fl_trial_saved = song.fl_trial_saved; // (round 190qt)
    f.channels = CowVector::new();
    f.patterns.clear();
    let mut map: IndexMap = BTreeMap::new();
    for ch in channels {
        if ch >= 0 && (ch as usize) < song.channels.size() {
            map.insert(ch, f.channels.size() as i32);
            f.channels.push(song.channels[ch as usize].clone());
        }
    }
    for c in f.channels.edit() {
        for k in &mut c.layer.children {
            *k = mapped(&map, *k);
        }
        c.layer.children.retain(|k| *k >= 0);
        c.uid = 0;
    }
    f.channel_groups = song.channel_groups.clone();
    f
}

/// Adds the fragment's channels to `song` from index `at` on (clamped), as copies: a frozen channel plays its
/// instrument, a pad of a Simple Sampler track becomes a plain channel, a Loop Starter channel an ordinary one,
/// layer children stay among the pasted channels, rack groups are found by name (added when missing). Each keeps
/// its mixer insert number when the song has it (else Master). Returns the new channels' indices.
pub fn import_channels(song: &mut Song, fragment: &Song, at: i32) -> Vec<i32> {
    let at = at.clamp(0, song.channels.size() as i32);
    let mut added: Vec<i32> = Vec::new();
    for i in 0..fragment.channels.size() as i32 {
        let mut c = placed(song, fragment, &fragment.channels[i as usize].clone());
        c.layer.children.clear(); // (set below, once every pasted channel has its place)
        added.push(rackops::insert_channel(song, at + i, c));
    }
    for i in 0..fragment.channels.size() as i32 {
        let children = fragment.channels[i as usize].layer.children.clone();
        for k in children {
            if k >= 0 && (k as usize) < added.len() && k != i {
                song.channels.edit()[added[i as usize] as usize].layer.children.push(added[k as usize]);
            }
        }
    }
    if !added.is_empty() && fragment.fl_trial_saved {
        // (round 190qt)
        song.fl_trial_saved = true;
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cowvector::CowVector;
    use crate::song::automation::{AutomationPoint, PatternEvent};
    use crate::song::channel::PluginRef;
    use crate::song::links::ClipEnvelope;
    use crate::song::project::Groove;
    use crate::song::values::FreezeState;

    // a song with: Kick (0), Clap (1), "Lead" plugin channel (2), "Vox" audio clip channel (3); pattern 0 with Kick
    // and Lead notes, pattern 1 with Clap notes; an automation clip on Lead's volume, one on mixer insert 4's pan
    fn source() -> Song {
        let mut song = Song::make_default();
        let first_two: Vec<ChannelDef> = song.channels.iter().take(2).cloned().collect();
        let mut lead = ChannelDef {
            name: "Lead".to_string(),
            instrument: InstrumentKind::Plugin,
            mixer_track: 7,
            ..Default::default()
        };
        lead.plugin = PluginRef { id: "VST3-Lead-1234".to_string(), name: "Lead".to_string(), ..Default::default() };
        *lead.plugin.state.edit() = "c3RhdGU=".to_string();
        let vox = ChannelDef {
            name: "Vox".to_string(),
            instrument: InstrumentKind::AudioClip,
            sample_path: "/music/vox take 3.wav".to_string(),
            ..Default::default()
        };
        let mut channels = first_two;
        channels.push(lead);
        channels.push(vox);
        song.channels = CowVector::from_vec(channels);
        song.channel_groups = vec!["Drums".to_string(), "Synths".to_string()];
        song.channels.edit()[0].group = 0;
        song.channels.edit()[2].group = 1;

        song.patterns.clear();
        let mut a = Pattern { name: "Beat".to_string(), ..Default::default() };
        a.notes = CowVector::from_vec(vec![
            Note { start: 0, length: 24, channel: 0, key: 60, velocity: 0.8, ..Default::default() },
            Note { start: 96, length: 48, channel: 2, key: 64, velocity: 0.6, ..Default::default() },
        ]);
        a.channel_loops.push(ChannelLoop { channel: 2, setting: ChannelLoop::NEXT_BAR });
        a.events.push(PatternEvents {
            target: AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: 2, ..Default::default() },
            events: vec![PatternEvent { tick: 0, value: 0.25 }, PatternEvent { tick: 96, value: 0.75 }],
        });
        song.patterns.push(a);
        let mut b = Pattern { name: "Claps".to_string(), ..Default::default() };
        b.notes = CowVector::from_vec(vec![Note { start: 24, length: 24, channel: 1, key: 60, velocity: 0.7, ..Default::default() }]);
        song.patterns.push(b);

        let mut lead_volume = Automation { name: "Lead volume".to_string(), ..Default::default() };
        lead_volume.target = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 2, ..Default::default() };
        lead_volume.points = CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value: 0.2, tension: 0.0, mode: 0 },
            AutomationPoint { tick: 384, value: 0.9, tension: 0.0, mode: 0 },
        ]);
        song.automations.push(lead_volume);
        let mut pan = Automation { name: "Insert 4 pan".to_string(), ..Default::default() };
        pan.target = AutomationTarget { kind: AutomationTargetKind::MixerPan, index: 4, ..Default::default() };
        pan.points = CowVector::from_vec(vec![AutomationPoint { tick: 0, value: 0.5, tension: 0.0, mode: 0 }]);
        song.automations.push(pan);

        let swing = Groove { name: "Swing 16".to_string(), timing: 0.6, ..Default::default() };
        let groove_id = groove::add(&mut song.grooves, swing);

        let mut env = ClipEnvelope::default();
        env.volume = vec![
            AutomationPoint { tick: 0, value: 1.0, tension: 0.0, mode: 0 },
            AutomationPoint { tick: 192, value: 0.5, tension: 0.0, mode: 0 },
        ];
        song.clip_envelopes.push(env);

        song.playlist = CowVector::new();
        song.playlist.push(Clip {
            kind: ClipKind::Pattern,
            pattern: 0,
            track: 1,
            start: 384,
            length: 384,
            groove: groove_id,
            ..Default::default()
        });
        song.playlist.push(Clip {
            kind: ClipKind::Audio,
            channel: 3,
            track: 2,
            start: 768,
            length: 768,
            envelope: 0,
            ..Default::default()
        });
        song.playlist.push(Clip {
            kind: ClipKind::Automation,
            automation: 0,
            track: 3,
            length: 384,
            ..Default::default()
        });
        song.playlist.push(Clip {
            kind: ClipKind::Automation,
            automation: 1,
            track: 4,
            length: 384,
            ..Default::default()
        });
        song
    }

    // crosspaste190nz_clips_fragment_holds_what_the_clips_play (tests/CrossPaste190nzTests.inc)
    #[test]
    fn clips_fragment_holds_what_the_clips_play() {
        let song = source();
        let all: Vec<Clip> = song.playlist.iter().cloned().collect();
        let f = clips_fragment(&song, &all, &Carried::default(), None);
        // channels: Kick and Lead (pattern 0's notes, Lead's loop point and pan lane, the volume automation) and Vox
        assert_eq!(f.channels.size(), 3);
        assert_eq!(f.channels[0].name, "Kick");
        assert_eq!(f.channels[1].name, "Lead");
        assert_eq!(f.channels[2].name, "Vox");
        assert_eq!(f.channels[1].plugin.state.str(), "c3RhdGU=");
        assert_eq!(f.patterns.len(), 1); // (pattern 1 is not played by a copied clip)
        assert_eq!(f.patterns[0].name, "Beat");
        assert_eq!(f.patterns[0].notes.size(), 2);
        assert_eq!(f.patterns[0].notes[1].channel, 1);
        assert_eq!(f.patterns[0].channel_loops.len(), 1);
        assert_eq!(f.patterns[0].channel_loops[0].channel, 1);
        assert_eq!(f.patterns[0].events.len(), 1);
        assert_eq!(f.patterns[0].events[0].target.index, 1);
        assert_eq!(f.automations.size(), 2);
        assert_eq!(f.automations[0].target.index, 1);
        assert_eq!(f.automations[1].target.kind, AutomationTargetKind::MixerPan);
        assert_eq!(f.automations[1].target.index, 4);
        assert_eq!(f.clip_envelopes.len(), 1);
        assert_eq!(f.grooves.grooves.len(), 1);
        assert_eq!(f.playlist.size(), 4);
        assert_eq!(f.playlist[0].pattern, 0);
        assert_eq!(f.playlist[0].groove, f.grooves.grooves[0].id);
        assert_eq!(f.playlist[1].channel, 2);
        assert_eq!(f.playlist[1].envelope, 0);
        assert_eq!(f.playlist[2].automation, 0);
        assert_eq!(f.playlist[3].automation, 1);
        assert_eq!(f.channel_groups.len(), 2);
        assert_eq!(f.channels[1].group, 1);
        // only the second clip: its audio channel, nothing else
        let one = clips_fragment(&song, &[song.playlist[1].clone()], &Carried::default(), None);
        assert_eq!(one.channels.size(), 1);
        assert!(one.patterns.is_empty() && one.automations.size() == 0 && one.playlist.size() == 1);
        assert_eq!(one.playlist[0].channel, 0);
    }

    // crosspaste190nz_import_clips_matches_channels_and_reuses_what_it_added
    #[test]
    fn import_clips_matches_channels_and_reuses_what_it_added() {
        let song = source();
        let all: Vec<Clip> = song.playlist.iter().cloned().collect();
        let f = clips_fragment(&song, &all, &Carried::default(), None);

        let mut other = Song::make_default(); // Kick, Clap, Hat, Snare, Synth (Kick: same name and kind)
        let channels_before = other.channels.size() as i32;
        let patterns_before = other.patterns.len();
        other.vcas.clear();
        let clips = import_clips(&mut other, &f);
        assert_eq!(clips.len(), 4);
        // Kick is the song's own; Lead and Vox were added at the end
        assert_eq!(other.channels.size() as i32, channels_before + 2);
        let lead = channels_before;
        let vox = channels_before + 1;
        assert_eq!(other.channels[lead as usize].name, "Lead");
        assert_eq!(other.channels[vox as usize].name, "Vox");
        assert_eq!(other.channels[lead as usize].plugin.state.str(), "c3RhdGU=");
        assert_eq!(other.channels[lead as usize].mixer_track, 7); // (the song has insert 7)
        assert_eq!(other.channels[lead as usize].uid, 0); // (uids::normalize gives it one)
        // the rack group came along by name
        let g = other.channels[lead as usize].group;
        assert!(g >= 0 && other.channel_groups[g as usize] == "Synths");
        // the pattern: Kick's notes on the song's Kick (0), Lead's on the added Lead
        assert_eq!(other.patterns.len(), patterns_before + 1);
        let beat = &other.patterns[clips[0].pattern as usize];
        assert_eq!(beat.name, "Beat");
        assert_eq!(beat.notes.size(), 2);
        assert_eq!(beat.notes[0].channel, 0);
        assert_eq!(beat.notes[1].channel, lead);
        assert_eq!(beat.channel_loops.len(), 1);
        assert_eq!(beat.channel_loops[0].channel, lead);
        assert_eq!(beat.events.len(), 1);
        assert_eq!(beat.events[0].target.index, lead);
        assert_eq!(clips[1].channel, vox);
        assert!(clips[1].envelope >= 0 && other.clip_envelopes[clips[1].envelope as usize].volume.len() == 2);
        assert_eq!(other.automations[clips[2].automation as usize].target.index, lead);
        let pan = &other.automations[clips[3].automation as usize];
        assert_eq!(pan.target.kind, AutomationTargetKind::MixerPan);
        assert_eq!(pan.target.index, 4);
        assert!(clips[0].groove != 0 && groove::find(&other.grooves, clips[0].groove).is_some());
        assert_eq!((clips[0].start, clips[0].track, clips[0].uid), (384, 1, 0));

        // pasted again: the same channels, pattern, automation clips and groove
        let (channels, patterns, automations, grooves) = (
            other.channels.size(),
            other.patterns.len(),
            other.automations.size(),
            other.grooves.grooves.len(),
        );
        let again = import_clips(&mut other, &f);
        assert_eq!(again.len(), 4);
        assert_eq!(other.channels.size(), channels);
        assert_eq!(other.patterns.len(), patterns);
        assert_eq!(other.automations.size(), automations);
        assert_eq!(other.grooves.grooves.len(), grooves);
        assert_eq!(again[0].pattern, clips[0].pattern);
        assert_eq!(again[2].automation, clips[2].automation);
        assert_eq!(again[1].channel, clips[1].channel);
    }

    // crosspaste190nz_track_clips_and_channel_identity
    #[test]
    fn track_clips_and_channel_identity() {
        let mut song = source();
        song.patterns[1].track_clip = true;
        let c = Clip { kind: ClipKind::Pattern, pattern: 1, track: 5, length: 192, ..Default::default() };
        let carried = Carried { patterns: vec![(1, song.patterns[1].clone())] };
        let f = clips_fragment(&song, &[c], &carried, None);
        assert_eq!(f.patterns.len(), 1);
        assert!(f.patterns[0].track_clip);
        let mut other = Song::make_default();
        let before = other.patterns.len();
        import_clips(&mut other, &f);
        import_clips(&mut other, &f);
        assert_eq!(other.patterns.len(), before + 2); // (two pastes, two track clips)
        // Clap is the song's own Clap (same name, same kind): no channel added
        assert_eq!(other.channels.size(), 5);

        let mut a = ChannelDef { name: "Vox".to_string(), instrument: InstrumentKind::AudioClip, sample_path: "/a.wav".to_string(), ..Default::default() };
        let mut b = a.clone();
        b.sample_path = "/b.wav".to_string();
        assert!(!same_channel(&a, &b));
        b.sample_path = a.sample_path.clone();
        b.volume = 0.1; // (its settings may differ)
        assert!(same_channel(&a, &b));
        a.instrument = InstrumentKind::Plugin;
        b.instrument = InstrumentKind::Plugin;
        a.plugin.id = "x".to_string();
        b.plugin.id = "y".to_string();
        assert!(!same_channel(&a, &b));
    }

    // crosspaste190nz_channels_paste_as_copies_and_keep_the_song_consistent
    #[test]
    fn channels_paste_as_copies_and_keep_the_song_consistent() {
        let mut song = source();
        song.channels.edit()[2].instrument = InstrumentKind::Layer;
        song.channels.edit()[2].layer.children = vec![0, 3];
        song.channels.edit()[2].simple_pad.index = 4;
        song.channels.edit()[2].freeze = FreezeState { source: "frozen".to_string(), ..Default::default() };
        let f = channels_fragment(&song, vec![3, 2, 2]);
        assert_eq!(f.channels.size(), 2);
        assert_eq!(f.channels[0].name, "Lead");
        assert_eq!(f.channels[1].name, "Vox");
        assert_eq!(f.channels[0].layer.children, vec![1]); // (Kick did not come along)

        let mut other = Song::make_default();
        let first_five: Vec<_> = other.mixer.iter().take(5).cloned().collect();
        other.mixer = CowVector::from_vec(first_five); // (no insert 7 here)
        let kick_notes = other.patterns[0].notes.size();
        let added = import_channels(&mut other, &f, 1);
        assert_eq!(added, vec![1, 2]);
        assert_eq!(other.channels.size(), 7);
        assert_eq!(other.channels[0].name, "Kick");
        assert_eq!(other.channels[3].name, "Clap");
        assert_eq!(other.channels[1].name, "Lead");
        assert_eq!(other.channels[1].layer.children, vec![2]);
        assert_eq!(other.channels[1].mixer_track, 0);
        assert_eq!(other.channels[1].simple_pad.index, -1);
        assert!(other.channels[1].freeze.source.is_empty());
        assert_eq!(other.channels[1].plugin.state.str(), "c3RhdGU=");
        assert_eq!(other.channel_groups.len(), 1);
        assert_eq!(other.channel_groups[0], "Synths");
        assert_eq!(other.channels[1].group, 0);
        // the pattern's notes moved with their channels (Clap was 1, is 3 now)
        assert_eq!(other.patterns[0].notes.size(), kick_notes);
        let clap_moved = other.patterns[0].notes.iter().any(|n| n.channel == 3);
        assert!(clap_moved);
        // pasting again in the same project: more copies (Paste channels always adds)
        let again = import_channels(&mut other, &f, 99);
        assert_eq!(again, vec![7, 8]);
        assert_eq!(other.channels[7].layer.children, vec![8]);
    }
}
