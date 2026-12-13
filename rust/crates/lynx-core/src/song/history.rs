//! Names for undo steps: compares two Song snapshots and says what changed. Port of
//! `core/History.{h,cpp}`.

use super::automation::{Automation, PatternEvent, PatternEvents};
use super::channel::ChannelDef;
use super::clip::{Clip, ClipKind};
use super::mixer::{EffectSlot, MixerTrack};
use super::note::Note;
use super::pattern::Pattern;
use super::project::ProjectInfo;
use super::song::Song;
use crate::undonames::{self, Action};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeLabel {
    pub text: &'static str, // English, may contain {0}; translated by the UI
    pub arg: String,        // what {0} stands for
    pub action: Action,     // for FL's and Live's names
    pub action_arg: String, // what {0} stands for in FL's / Live's name
}

impl Default for ChangeLabel {
    fn default() -> Self {
        Self { text: "Edit", arg: String::new(), action: Action::Edit, action_arg: String::new() }
    }
}

fn label(text: &'static str, arg: impl Into<String>, action: Action, action_arg: impl Into<String>) -> ChangeLabel {
    ChangeLabel { text, arg: arg.into(), action, action_arg: action_arg.into() }
}

fn is_permutation_by<T>(a: &[T], b: &[T], same: impl Fn(&T, &T) -> bool) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut used = vec![false; b.len()];
    for x in a {
        let mut found = false;
        for (i, y) in b.iter().enumerate() {
            if !used[i] && same(x, y) {
                used[i] = true;
                found = true;
                break;
            }
        }
        if !found {
            return false;
        }
    }
    true
}

fn same_note(a: &Note, b: &Note) -> bool {
    a == b
}

fn same_notes(a: &[Note], b: &[Note]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_note(x, y))
}

fn same_channel_levels(a: &ChannelDef, b: &ChannelDef) -> bool {
    a.volume == b.volume && a.pan == b.pan
}

fn same_channel(a: &ChannelDef, b: &ChannelDef) -> bool {
    a.name == b.name
        && a.instrument == b.instrument
        && same_channel_levels(a, b)
        && a.muted == b.muted
        && a.sample_path == b.sample_path
        && a.zones == b.zones
        && a.mixer_track == b.mixer_track
        && a.plugin == b.plugin
        && a.controller_state == b.controller_state
        && a.model_params == b.model_params
        && a.plugin_state == b.plugin_state
        && a.sampler == b.sampler
        && a.synth == b.synth
        && a.swing_mix == b.swing_mix
        && a.arp == b.arp
        && a.cut_group == b.cut_group
        && a.cut_by == b.cut_by
        && a.cut_others_only == b.cut_others_only
        && a.cut_at_note_end == b.cut_at_note_end
        && a.colour == b.colour
        && a.solo_lock == b.solo_lock
}

fn same_slot(a: &EffectSlot, b: &EffectSlot) -> bool {
    a.kind == b.kind
        && a.enabled == b.enabled
        && a.params == b.params
        && a.mix == b.mix
        && a.plugin == b.plugin
        && a.sidechain == b.sidechain
        && a.sidechain2 == b.sidechain2
        && a.send_tracks == b.send_tracks
        && a.branches.len() == b.branches.len()
        && a.state == b.state
        && a.preset_name == b.preset_name
        && a.ab_other == b.ab_other
        && a.ab_showing_b == b.ab_showing_b
        && a.lock_state == b.lock_state
}

fn same_effects(a: &MixerTrack, b: &MixerTrack) -> bool {
    a.effects_on == b.effects_on
        && a.effects.size() == b.effects.size()
        && a.effects.iter().zip(b.effects.iter()).all(|(x, y)| same_slot(x, y))
}

fn same_routing(a: &MixerTrack, b: &MixerTrack) -> bool {
    a.sends == b.sends && a.to_master == b.to_master && a.master_level == b.master_level
}

fn same_latency(a: &MixerTrack, b: &MixerTrack) -> bool {
    a.latency_ms == b.latency_ms && a.latency_bypass == b.latency_bypass && a.compensate_master_latency == b.compensate_master_latency
}

fn same_track(a: &MixerTrack, b: &MixerTrack) -> bool {
    a.name == b.name
        && a.volume == b.volume
        && a.pan == b.pan
        && a.muted == b.muted
        && a.solo == b.solo
        && a.solo_sources == b.solo_sources
        && a.lock_state == b.lock_state
        && same_effects(a, b)
        && same_routing(a, b)
        && a.stereo == b.stereo
        && a.colour == b.colour
        && a.invert_phase == b.invert_phase
        && a.swap_channels == b.swap_channels
        && a.eq == b.eq
        && a.input_channel == b.input_channel
        && a.input_stereo == b.input_stereo
        && a.monitor == b.monitor
        && a.record_safe == b.record_safe
        && a.record_to == b.record_to
        && a.record_source == b.record_source
        && a.record_dry_too == b.record_dry_too
        && a.output_channel == b.output_channel
        && a.output_mode == b.output_mode
        && same_latency(a, b)
}

fn same_clip(a: &Clip, b: &Clip) -> bool {
    a.pattern == b.pattern
        && a.track == b.track
        && a.start == b.start
        && a.length == b.length
        && a.offset == b.offset
        && a.kind == b.kind
        && a.channel == b.channel
        && a.automation == b.automation
        && a.fade_in == b.fade_in
        && a.fade_out == b.fade_out
        && a.gain == b.gain
        && a.pan == b.pan
        && a.muted == b.muted
        && a.offset_fraction == b.offset_fraction
        && a.pitch == b.pitch
        && a.reversed == b.reversed
        && a.stretch == b.stretch
}

fn same_clips(a: &[Clip], b: &[Clip]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_clip(x, y))
}

fn same_points(a: &Automation, b: &Automation) -> bool {
    if a.points.size() != b.points.size() || a.name != b.name || a.target != b.target {
        return false;
    }
    for i in 0..a.points.size() {
        let (x, y) = (&a.points[i], &b.points[i]);
        if x.tick != y.tick || x.value != y.value || x.tension != y.tension || x.mode != y.mode {
            return false;
        }
    }
    true
}

fn note_action(a: &[Note], b: &[Note]) -> Action {
    if b.len() > a.len() {
        return Action::NoteAdd;
    }
    if b.len() < a.len() {
        return Action::NoteDelete;
    }
    let (mut place, mut key, mut length, mut velocity, mut mute, mut other) = (false, false, false, false, false, false);
    let sorted = |mut v: Vec<Note>| {
        v.sort_by(|x, y| if x.start != y.start { x.start.cmp(&y.start) } else { x.key.cmp(&y.key) });
        v
    };
    let compare = |x: &[Note], y: &[Note], flags: &mut [bool; 6]| {
        *flags = [false; 6];
        for (mut n, m) in x.iter().zip(y) {
            let mut n = n.clone();
            if same_note(&n, m) {
                continue;
            }
            let same_end = n.start + n.length == m.start + m.length;
            if n.start != m.start && n.length != m.length && same_end {
                flags[2] = true;
                n.start = m.start;
                n.length = m.length;
            }
            if n.start != m.start {
                flags[0] = true;
                n.start = m.start;
            }
            if n.key != m.key {
                flags[1] = true;
                n.key = m.key;
            }
            if n.length != m.length {
                flags[2] = true;
                n.length = m.length;
            }
            if n.velocity != m.velocity {
                flags[3] = true;
                n.velocity = m.velocity;
            }
            if n.muted != m.muted {
                flags[4] = true;
                n.muted = m.muted;
            }
            if !same_note(&n, m) {
                flags[5] = true;
            }
        }
    };
    let mut flags = [false; 6];
    compare(a, b, &mut flags);
    [place, key, length, velocity, mute, other] = flags;
    if place || key {
        // (an editor may keep its notes sorted: a move can reorder them)
        let x = sorted(a.to_vec());
        let y = sorted(b.to_vec());
        let before = [place, key, length, velocity, mute, other];
        compare(&x, &y, &mut flags);
        [place, key, length, velocity, mute, other] = flags;
        let count = |f: [bool; 6]| f.iter().filter(|&&v| v).count();
        if count(flags) == 0 || count(flags) > count(before) {
            [place, key, length, velocity, mute, other] = before;
        }
    }
    if place || key {
        return Action::NoteMove;
    }
    if length && !velocity && !mute && !other {
        return Action::NoteResize;
    }
    if velocity && !length && !mute && !other {
        return Action::NoteVelocity;
    }
    if mute && !length && !velocity && !other {
        return Action::NoteMute;
    }
    if other || velocity {
        return Action::NoteProperties;
    }
    if length { Action::NoteResize } else { Action::NoteEdit }
}

fn clip_action(a: &[Clip], b: &[Clip]) -> Action {
    if b.len() > a.len() {
        // a slice cuts one clip in two
        if b.len() == a.len() + 1 {
            for i in 0..a.len() {
                if a[i].start == b[i].start && a[i].track == b[i].track && b[i].length < a[i].length && a[i].pattern == b[i].pattern {
                    return Action::ClipSlice;
                }
            }
        }
        return Action::ClipAdd;
    }
    if b.len() < a.len() {
        return Action::ClipDelete;
    }
    let (mut place, mut size, mut mute, mut fade, mut other) = (false, false, false, false, false);
    for i in 0..a.len() {
        let mut c = a[i].clone();
        let d = &b[i];
        if same_clip(&c, d) {
            continue;
        }
        if c.start != d.start && c.length != d.length && c.start + c.length == d.start + d.length {
            size = true;
            c.start = d.start;
            c.length = d.length;
            c.offset = d.offset;
            c.offset_fraction = d.offset_fraction;
        }
        if c.start != d.start || c.track != d.track {
            place = true;
            c.start = d.start;
            c.track = d.track;
        }
        if c.length != d.length {
            size = true;
            c.length = d.length;
            c.offset = d.offset;
            c.offset_fraction = d.offset_fraction;
        }
        if c.muted != d.muted {
            mute = true;
            c.muted = d.muted;
        }
        if c.fade_in != d.fade_in || c.fade_out != d.fade_out {
            fade = true;
            c.fade_in = d.fade_in;
            c.fade_out = d.fade_out;
        }
        if !same_clip(&c, d) {
            other = true;
        }
    }
    if place {
        return Action::ClipMove;
    }
    if size && !mute && !fade && !other {
        return Action::ClipResize;
    }
    if mute && !size && !fade && !other {
        return Action::ClipMute;
    }
    if fade && !size && !mute && !other {
        return Action::ClipFade;
    }
    if size { Action::ClipResize } else { Action::ClipEdit }
}

fn deleted_channel(before: &Song, after: &Song) -> ChangeLabel {
    if before.channels.size() == after.channels.size() + 1 {
        for i in 0..before.channels.size() {
            if i == after.channels.size() || !same_channel(&before.channels[i], &after.channels[i]) {
                return label("Delete channel", "", Action::ChannelDeleteOne, before.channels[i].name.clone());
            }
        }
    }
    label("Delete channel", "", Action::ChannelDelete, "")
}

fn point_action(a: &Automation, b: &Automation) -> Action {
    if b.points.size() > a.points.size() {
        return Action::PointAdd;
    }
    if b.points.size() < a.points.size() {
        return Action::PointDelete;
    }
    let (mut moved, mut tension, mut mode) = (false, false, false);
    for i in 0..a.points.size() {
        moved = moved || a.points[i].tick != b.points[i].tick || a.points[i].value != b.points[i].value;
        tension = tension || a.points[i].tension != b.points[i].tension;
        mode = mode || a.points[i].mode != b.points[i].mode;
    }
    if moved {
        return Action::PointMove;
    }
    if mode {
        return Action::PointCurve;
    }
    if tension {
        return Action::PointTension;
    }
    Action::AutomationEdit
}

// What turned `before` into `after` (the first difference found, from the most specific).
pub fn describe_change(before: &Song, after: &Song) -> ChangeLabel {
    // patterns and notes
    if after.patterns.len() == before.patterns.len() + 1 && after.blocks.len() > before.blocks.len() {
        return label("Slice pattern", "", Action::PatternSlice, "");
    }
    if before.patterns.len() != after.patterns.len() {
        if after.patterns.len() < before.patterns.len() {
            return label("Delete pattern", "", Action::PatternDelete, "");
        }
        // a clone: the new pattern has another one's notes
        let added = after.patterns.last().unwrap();
        let clone = after.patterns.len() == before.patterns.len() + 1
            && !added.notes.is_empty()
            && before.patterns.iter().any(|p| same_notes(p.notes.vec(), added.notes.vec()));
        return label("Add pattern", "", if clone { Action::PatternClone } else { Action::PatternAdd }, "");
    }

    // channels added, deleted or moved are named before the notes they renumber
    if before.channels.size() != after.channels.size() {
        return if after.channels.size() > before.channels.size() {
            label("Add channel", "", Action::ChannelAdd, "")
        } else {
            deleted_channel(before, after)
        };
    }
    {
        let mut reordered = false;
        let mut all_ids = true;
        for c in 0..after.channels.size() {
            all_ids = all_ids && before.channels[c].uid != 0 && after.channels[c].uid != 0;
            reordered = reordered || before.channels[c].uid != after.channels[c].uid;
        }
        if all_ids && reordered && is_permutation_by(before.channels.vec(), after.channels.vec(), |a, b| a.uid == b.uid) {
            return label("Move channels", "", Action::ChannelMove, "");
        }
    }

    for p in 0..after.patterns.len() {
        let a = &before.patterns[p];
        let b = &after.patterns[p];
        if !same_notes(a.notes.vec(), b.notes.vec()) {
            let action = note_action(a.notes.vec(), b.notes.vec());
            if b.notes.size() > a.notes.size() {
                return label("Add notes: {0}", b.name.clone(), action, "");
            }
            if b.notes.size() < a.notes.size() {
                return label("Delete notes: {0}", b.name.clone(), action, "");
            }
            return label("Edit notes: {0}", b.name.clone(), action, "");
        }
        if a.name != b.name || a.colour != b.colour {
            return label("Rename pattern: {0}", b.name.clone(), Action::PatternName, "");
        }
        if a.length_ticks != b.length_ticks || a.draft_length != b.draft_length {
            return label("Pattern length: {0}", b.name.clone(), Action::PatternLength, "");
        }
        if a.loop_on != b.loop_on || a.loop_mode != b.loop_mode || a.channel_loops != b.channel_loops {
            return label("Channel looping: {0}", b.name.clone(), Action::PatternLoop, "");
        }
        if a.markers != b.markers {
            return label("Pattern markers: {0}", b.name.clone(), Action::PatternMarkers, "");
        }
        let same_events = a.events.len() == b.events.len()
            && a.events.iter().zip(&b.events).all(|(x, y)| {
                x.target == y.target
                    && x.events.len() == y.events.len()
                    && x.events.iter().zip(&y.events).all(|(e, f)| e.tick == f.tick && e.value == f.value)
            });
        if !same_events {
            return label("Edit events: {0}", b.name.clone(), Action::EventEdit, "");
        }
    }

    // channels
    if before.channels.size() != after.channels.size() {
        return if after.channels.size() > before.channels.size() {
            label("Add channel", "", Action::ChannelAdd, "")
        } else {
            deleted_channel(before, after)
        };
    }
    // inserts put in or taken out before the last one renumber the inserts the channels play into
    if before.mixer.size() != after.mixer.size() {
        return if after.mixer.size() > before.mixer.size() {
            label("Add insert", "", Action::InsertAdd, "")
        } else {
            label("Remove insert", "", Action::InsertRemove, "")
        };
    }

    for c in 0..after.channels.size() {
        let a = &before.channels[c];
        let b = &after.channels[c];
        if same_channel(a, b) {
            continue;
        }
        if a.name != b.name && before.channels.iter().any(|o| o.name == b.name) {
            return label("Move channels", "", Action::ChannelMove, "");
        }
        let mut only_mute = a.clone();
        only_mute.muted = b.muted;
        if same_channel(&only_mute, b) {
            return label("Mute: {0}", b.name.clone(), Action::ChannelMute, "");
        }
        let mut only_levels = a.clone();
        only_levels.volume = b.volume;
        only_levels.pan = b.pan;
        if same_channel(&only_levels, b) {
            return label(
                "Channel level: {0}",
                b.name.clone(),
                if a.volume == b.volume { Action::ChannelPan } else { Action::ChannelVolume },
                "",
            );
        }
        let mut only_name = a.clone();
        only_name.name = b.name.clone();
        only_name.colour = b.colour;
        if same_channel(&only_name, b) {
            return label("Channel: {0}", b.name.clone(), Action::ChannelName, "");
        }
        let mut only_sample = a.clone();
        only_sample.sample_path = b.sample_path.clone();
        only_sample.zones = b.zones.clone();
        only_sample.name = b.name.clone();
        only_sample.sampler = b.sampler.clone();
        if same_channel(&only_sample, b) && a.sample_path != b.sample_path {
            return label("Channel: {0}", b.name.clone(), Action::ChannelSample, "");
        }
        if a.instrument != b.instrument || a.plugin != b.plugin {
            return label("Channel: {0}", b.name.clone(), Action::ChannelReplace, "");
        }
        let mut only_route = a.clone();
        only_route.mixer_track = b.mixer_track;
        if same_channel(&only_route, b) {
            return label("Channel: {0}", b.name.clone(), Action::ChannelRoute, "");
        }
        return label("Channel: {0}", b.name.clone(), Action::ChannelEdit, "");
    }

    // mixer
    if before.mixer.size() != after.mixer.size() {
        return if after.mixer.size() > before.mixer.size() {
            label("Add insert", "", Action::InsertAdd, "")
        } else {
            label("Remove insert", "", Action::InsertRemove, "")
        };
    }

    for t in 0..after.mixer.size() {
        let a = &before.mixer[t];
        let b = &after.mixer[t];
        if same_track(a, b) {
            continue;
        }
        if a.name != b.name && before.mixer.iter().any(|o| o.name == b.name) {
            return label("Move inserts", "", Action::InsertMove, "");
        }
        if a.effects_on != b.effects_on {
            return label("Effects: {0}", b.name.clone(), Action::EffectsSwitch, "");
        }
        if !same_effects(a, b) {
            let mut action = Action::EffectTweak;
            if b.effects.size() > a.effects.size() {
                action = Action::EffectAdd;
            } else if b.effects.size() < a.effects.size() {
                action = Action::EffectRemove;
            } else {
                let mut changed = 0;
                let mut plugins = false;
                for e in 0..a.effects.size() {
                    if !same_slot(&a.effects[e], &b.effects[e]) {
                        changed += 1;
                        plugins = plugins || a.effects[e].kind != b.effects[e].kind || a.effects[e].plugin != b.effects[e].plugin;
                    }
                }
                let moved = changed >= 2 && plugins && is_permutation_by(a.effects.vec(), b.effects.vec(), same_slot);
                if moved {
                    action = Action::EffectMove;
                } else if plugins {
                    action = Action::EffectReplace;
                }
            }
            return label("Effects: {0}", b.name.clone(), action, b.name.clone());
        }
        if !same_routing(a, b) {
            return label("Routing: {0}", b.name.clone(), Action::InsertRouting, "");
        }
        if a.volume != b.volume || a.pan != b.pan {
            return label(
                "Mixer level: {0}",
                b.name.clone(),
                if a.volume != b.volume { Action::InsertVolume } else { Action::InsertPan },
                b.name.clone(),
            );
        }
        if !same_latency(a, b) {
            return label("Track latency: {0}", b.name.clone(), Action::InsertLatency, "");
        }
        if a.name != b.name || a.colour != b.colour {
            return label("Mixer: {0}", b.name.clone(), Action::InsertName, "");
        }
        if a.muted != b.muted || a.solo != b.solo {
            return label("Mixer: {0}", b.name.clone(), Action::InsertMute, b.name.clone());
        }
        return label("Mixer: {0}", b.name.clone(), Action::InsertEdit, b.name.clone());
    }

    // FL's legacy Pattern Blocks
    if before.pattern_blocks_on != after.pattern_blocks_on {
        return label("Pattern blocks", "", Action::BlocksEdit, "");
    }
    if before.blocks != after.blocks {
        if after.blocks.is_empty() && after.playlist.size() > before.playlist.size() {
            return label("Turn pattern blocks into clips", "", Action::BlocksEdit, "");
        }
        if before.blocks.len() == after.blocks.len()
            && before.blocks.iter().zip(&after.blocks).all(|(a, b)| a.pattern == b.pattern && a.start == b.start)
        {
            return label("Mute pattern blocks", "", Action::BlocksEdit, "");
        }
        if after.blocks.len() > before.blocks.len() {
            return label("Paint pattern blocks", "", Action::BlocksEdit, "");
        }
        if after.blocks.len() < before.blocks.len() {
            return label("Erase pattern blocks", "", Action::BlocksEdit, "");
        }
        return label("Edit pattern blocks", "", Action::BlocksEdit, "");
    }

    // playlist
    if !same_clips(before.playlist.vec(), after.playlist.vec()) {
        // tracks moved take their clips along
        if before.playlist_tracks.len() == after.playlist_tracks.len() && before.playlist.size() == after.playlist.size() {
            let same_track = |x: &super::playlist::PlaylistTrack, y: &super::playlist::PlaylistTrack| x.name == y.name && x.colour == y.colour;
            let mut moved = 0;
            for i in 0..after.playlist_tracks.len() {
                if !same_track(&before.playlist_tracks[i], &after.playlist_tracks[i]) {
                    moved += 1;
                }
            }
            if moved >= 2 && is_permutation_by(&before.playlist_tracks, &after.playlist_tracks, same_track) {
                return label("Edit clips", "", Action::TrackMove, "");
            }
        }
        // "Comp these takes" adds clips and a track in one step
        let comps = |song: &Song| song.playlist_tracks.iter().filter(|t| t.comp_track).count();
        if comps(after) > comps(before) {
            return label("Comp takes", "", Action::CompEdit, "");
        }
        if comps(after) < comps(before) && after.playlist_tracks.len() < before.playlist_tracks.len() {
            return label("Flatten comp", "", Action::CompEdit, "");
        }
        // a swipe changes only the comp tracks' clips
        if comps(after) > 0 && comps(after) == comps(before) && after.playlist_tracks.len() == before.playlist_tracks.len() {
            let on_comp = |song: &Song, comp: bool| -> Vec<Clip> {
                song.playlist
                    .iter()
                    .filter(|c| {
                        c.track >= 0
                            && (c.track as usize) < song.playlist_tracks.len()
                            && song.playlist_tracks[c.track as usize].comp_track == comp
                    })
                    .cloned()
                    .collect()
            };
            if same_clips(&on_comp(before, false), &on_comp(after, false))
                && !same_clips(&on_comp(before, true), &on_comp(after, true))
            {
                return label("Swipe to comp", "", Action::CompEdit, "");
            }
        }
        let action = clip_action(before.playlist.vec(), after.playlist.vec());
        if after.playlist.size() > before.playlist.size() {
            return label("Add clips", "", action, "");
        }
        if after.playlist.size() < before.playlist.size() {
            return label("Delete clips", "", action, "");
        }
        return label("Edit clips", "", action, "");
    }

    if before.automations.size() != after.automations.size()
        || !before.automations.iter().zip(after.automations.iter()).all(|(a, b)| same_points(a, b))
    {
        let mut action = Action::AutomationEdit;
        if before.automations.size() == after.automations.size() {
            for i in 0..after.automations.size() {
                if !same_points(&before.automations[i], &after.automations[i]) {
                    action = point_action(&before.automations[i], &after.automations[i]);
                    break;
                }
            }
        }
        return label("Automation", "", action, "");
    }

    if before.bpm != after.bpm {
        return label("Tempo", "", Action::Tempo, "");
    }
    if before.swing != after.swing {
        return label("Swing", "", Action::Swing, "");
    }
    if before.beats_per_bar != after.beats_per_bar || before.beat_unit != after.beat_unit {
        return label("Time signature", "", Action::TimeSignature, "");
    }
    if before.info != after.info {
        return label("Project info", "", Action::ProjectInfo, "");
    }
    if before.master_pitch != after.master_pitch {
        return label("Master pitch", "", Action::MasterPitch, "");
    }
    if before.loop_start != after.loop_start || before.loop_end != after.loop_end {
        return label("Time selection", "", Action::TimeSelection, "");
    }
    if before.markers_ref() != after.markers_ref() {
        let m0 = before.markers_ref();
        let m1 = after.markers_ref();
        let mut action = Action::MarkerEdit;
        if m1.len() > m0.len() {
            action = Action::MarkerAdd;
        } else if m1.len() < m0.len() {
            action = Action::MarkerDelete;
        } else {
            for i in 0..m0.len() {
                if m0[i].tick != m1[i].tick {
                    action = Action::MarkerMove;
                }
            }
        }
        return label("Markers", "", action, "");
    }
    if before.arrangements.len() != after.arrangements.len() || before.current_arrangement != after.current_arrangement {
        return label(
            "Arrangements",
            "",
            if after.arrangements.len() > before.arrangements.len() {
                Action::ArrangementAdd
            } else if after.arrangements.len() < before.arrangements.len() {
                Action::ArrangementDelete
            } else {
                Action::ArrangementEdit
            },
            "",
        );
    }
    if before.playlist_tracks.len() != after.playlist_tracks.len() {
        return label(
            "Playlist tracks",
            "",
            if after.playlist_tracks.len() > before.playlist_tracks.len() { Action::TrackInsert } else { Action::TrackDelete },
            "",
        );
    }

    for i in 0..after.playlist_tracks.len() {
        let x = &before.playlist_tracks[i];
        let y = &after.playlist_tracks[i];
        if x.name != y.name
            || x.muted != y.muted
            || x.colour != y.colour
            || x.grouped != y.grouped
            || x.collapsed != y.collapsed
            || x.nest != y.nest
            || x.comp_track != y.comp_track
            || x.take_lane != y.take_lane
            || x.locked_to_content != y.locked_to_content
            || x.solo_lock != y.solo_lock
        {
            let mut action = Action::TrackEdit;
            if x.name != y.name || x.colour != y.colour {
                action = Action::TrackName;
            } else if x.muted != y.muted || x.solo_lock != y.solo_lock {
                action = Action::TrackMuteSolo;
            }
            return label("Playlist tracks", "", action, "");
        }
    }

    for i in 0..after.playlist_tracks.len() {
        if before.playlist_tracks[i].height != after.playlist_tracks[i].height
            || before.playlist_tracks[i].locked_height != after.playlist_tracks[i].locked_height
        {
            return label("Track height", "", Action::TrackHeight, "");
        }
    }

    if before.mode != after.mode {
        return label("Pattern / song mode", "", Action::SongMode, "");
    }
    if before.current_pattern != after.current_pattern {
        return label("Select pattern", "", Action::PatternSelect, "");
    }

    label("Edit", "", Action::Edit, "")
}

pub fn describe_change_text(before: &Song, after: &Song) -> String {
    let l = describe_change(before, after);
    l.text.replace("{0}", &l.arg)
}

// The project's clock is not part of the history: a restored step keeps the clock of the song it leaves.
pub fn keep_project_clock(restored: &mut ProjectInfo, current: &ProjectInfo) {
    restored.created = current.created;
    restored.work_seconds = current.work_seconds;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::{AutomationPoint, AutomationTarget};
    use crate::song::links::AutomationLane;
    use crate::song::marker::Marker;
    use crate::song::meter::PPQ;
    use crate::cowvector::CowVector;

    #[test]
    fn label_names_the_first_change() {
        let a = Song::default();
        let mut b = a.clone();
        b.bpm = 140.0;
        let l = describe_change(&a, &b);
        assert_eq!(l.text, "Tempo");
        assert_eq!(l.action, Action::Tempo);
        assert_eq!(describe_change_text(&a, &b), "Tempo");
        // no change
        assert_eq!(describe_change(&a, &a).text, "Edit");
    }

    #[test]
    fn notes_and_patterns() {
        let mut a = Song::default();
        a.patterns.push(Pattern { name: "P".into(), ..Default::default() });
        let mut b = a.clone();
        b.patterns[0].notes.push(Note::default());
        let l = describe_change(&a, &b);
        assert_eq!(l.text, "Add notes: {0}");
        assert_eq!(l.arg, "P");
        assert_eq!(l.action, Action::NoteAdd);
        assert_eq!(describe_change_text(&a, &b), "Add notes: P");
        // a move
        let mut c = b.clone();
        c.patterns[0].notes.edit()[0].start = 960;
        assert_eq!(describe_change(&b, &c).action, Action::NoteMove);
        // a velocity edit
        let mut d = b.clone();
        d.patterns[0].notes.edit()[0].velocity = 0.5;
        assert_eq!(describe_change(&b, &d).action, Action::NoteVelocity);
        // a rename
        let mut e = a.clone();
        e.patterns[0].name = "Q".into();
        assert_eq!(describe_change(&a, &e).action, Action::PatternName);
        // a clone
        let mut base = a.clone();
        base.patterns[0].notes.push(Note::default());
        let mut f = base.clone();
        f.patterns.push(Pattern { name: "copy".into(), notes: CowVector::from_vec(base.patterns[0].notes.vec().to_vec()), ..Default::default() });
        assert_eq!(describe_change(&base, &f).action, Action::PatternClone);
    }

    #[test]
    fn clips_channels_and_inserts() {
        let mut a = Song::default();
        a.playlist.push(Default::default());
        let mut b = a.clone();
        b.playlist.edit()[0].start = 100;
        assert_eq!(describe_change(&a, &b).action, Action::ClipMove);
        let mut c = a.clone();
        c.playlist.push(Default::default());
        assert_eq!(describe_change(&a, &c).action, Action::ClipAdd);

        let mut d = Song::default();
        d.mixer = CowVector::from_vec(Song::default_mixer(1));
        let mut e = d.clone();
        e.mixer.edit()[1].volume = 0.5;
        let l = describe_change(&d, &e);
        assert_eq!(l.text, "Mixer level: {0}");
        assert_eq!(l.action, Action::InsertVolume);

        // a channel added, and one deleted by name
        let mut f = Song::default();
        f.channels.push(ChannelDef { name: "Kick".into(), ..Default::default() });
        let l = describe_change(&Song::default(), &f);
        assert_eq!(l.action, Action::ChannelAdd);
        let l = describe_change(&f, &Song::default());
        assert_eq!(l.action, Action::ChannelDeleteOne);
        assert_eq!(l.action_arg, "Kick");
    }

    #[test]
    fn playlist_tracks_and_markers() {
        let mut a = Song::default();
        a.playlist_tracks.resize(1, Default::default());
        let mut b = a.clone();
        b.playlist_tracks[0].name = "Guitar".into();
        assert_eq!(describe_change(&a, &b).action, Action::TrackName);
        let mut c = a.clone();
        c.add_marker(Marker { tick: 100, ..Default::default() });
        assert_eq!(describe_change(&a, &c).action, Action::MarkerAdd);
        let mut d = c.clone();
        d.markers()[0].tick = 200;
        assert_eq!(describe_change(&c, &d).action, Action::MarkerMove);
        let mut e = a.clone();
        e.loop_end = 100;
        assert_eq!(describe_change(&a, &e).action, Action::TimeSelection);
        let mut f = a.clone();
        f.current_pattern = 0;
        f.patterns.push(Default::default());
        f.current_pattern = 1;
        let mut g = f.clone();
        g.current_pattern = 0;
        assert_eq!(describe_change(&f, &g).action, Action::PatternSelect);
        // the clock is not part of the history
        let mut restored = ProjectInfo::default();
        let current = ProjectInfo { created: 5.0, work_seconds: 7.0, ..Default::default() };
        keep_project_clock(&mut restored, &current);
        assert_eq!((restored.created, restored.work_seconds), (5.0, 7.0));
        let _ = (AutomationPoint::default(), AutomationTarget::default(), AutomationLane::default(), PPQ);
    }
}
