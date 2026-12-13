//! Playlist editing: clip properties, arrangement management, track modes, audio clips, automation
//! lanes and automatic track/mixer pairing. Port of `src/core/PlaylistOps.{h,cpp}`.
//!
//! The C++ file holds several namespaces; they are kept as submodules here so a function name can
//! appear twice (`clear_range` in `arrange` and in the time commands of `autolanes`) as it does in
//! the C++.

use super::automation::{Automation, AutomationPoint, AutomationTarget, AutomationTargetKind};
use super::channel::{ChannelDef, InstrumentKind, AUDIO_CLIP_DECLICK_MODE};
use super::clip::{split_clip, Clip, ClipKind};
use super::fade_defaults;
use super::links::{AutomationLane, PlaylistTrackMode};
use super::marker::Marker;
use super::meter::Meter;
use super::mixer::{MixerTrack, FL_EFFECT_SLOTS, MAX_EFFECT_SLOTS};
use super::playlist::PlaylistTrack;
use super::project::{Arrangement, PlayMode};
use super::song::Song;
use crate::layoutstyle;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;

// A mixer insert carries at most this many inserts (Song's mixer).
pub const MAX_MIXER_TRACKS: i32 = super::meter::MAX_MIXER_TRACKS;
const MAX_TRACKS: i32 = 500;

// ---- local boundaries ----------------------------------------------------------------
// The parts of other core modules this file needs but that are not ported yet. Each is a line of
// the C++ it replaces, kept here until its own module lands.

// MixerOps' "Number of effect slots on new mixer tracks" setting.
static NEW_TRACK_SLOTS: AtomicI32 = AtomicI32::new(FL_EFFECT_SLOTS as i32);

pub fn new_track_slots() -> i32 {
    NEW_TRACK_SLOTS.load(Ordering::Relaxed)
}
pub fn set_new_track_slots(count: i32) {
    NEW_TRACK_SLOTS.store(count, Ordering::Relaxed);
}

fn give_new_track_slots(track: &mut MixerTrack) {
    let count = new_track_slots().clamp(1, MAX_EFFECT_SLOTS as i32);
    track.slot_rows = if count == FL_EFFECT_SLOTS as i32 { 0 } else { count };
}

// QuickRender's unique channel name (FUN_00fe87a0): "name", else "name #2", "#3"...
pub fn unique_channel_name(song: &Song, name: &str) -> String {
    let taken = |n: &str| song.channels.iter().any(|c| c.name == n);
    if name.is_empty() || !taken(name) {
        return name.to_string();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{name} #{n}");
        if !taken(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

// FlControlMenus' sample history: the newest 30 sample paths.
static SAMPLE_HISTORY: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn sample_history() -> Vec<String> {
    SAMPLE_HISTORY.lock().unwrap().clone()
}

fn sample_history_add(path: &str) {
    if path.is_empty() {
        return;
    }
    let mut list = SAMPLE_HISTORY.lock().unwrap();
    if list.iter().any(|p| p == path) {
        return;
    }
    list.insert(0, path.to_string());
    while list.len() > 30 {
        list.pop();
    }
}

// A read-only pass over every clip list (the current playlist, the other arrangements, the clip
// grid and the stored track versions), in Song::forEachClipList's order.
fn for_each_clip_list_ref<F: FnMut(&[Clip])>(song: &Song, mut f: F) {
    f(song.playlist.as_slice());
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            f(a.clips.as_slice());
        }
    }
    if let Some(grid) = &song.clip_grid {
        f(&grid.clips);
    }
    for t in &song.playlist_tracks {
        for (v, version) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                f(&version.clips);
            }
        }
    }
}

// ---- Clip properties ----------------------------------------------------------------

pub mod clipprops {
    use super::*;

    // What the Clip properties window shows and edits.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Props {
        pub kind: ClipKind,
        pub name: String,
        pub colour: u32,
        pub source: i32,
        pub track: i32,
        pub start: i64,
        pub length: i64,
        pub offset: i64,
        pub gain: f32,
        pub pan: f32,
        pub fade_in: i64,
        pub fade_out: i64,
        pub muted: bool,
        pub pitch: f32,
        pub stretch_beats: f32,
        pub keep_pitch: bool,
    }

    impl Default for Props {
        fn default() -> Self {
            Self {
                kind: ClipKind::Pattern,
                name: String::new(),
                colour: 0,
                source: -1,
                track: 0,
                start: 0,
                length: 0,
                offset: 0,
                gain: 1.0,
                pan: 0.0,
                fade_in: 0,
                fade_out: 0,
                muted: false,
                pitch: 0.0,
                stretch_beats: 0.0,
                keep_pitch: false,
            }
        }
    }

    fn valid_source(song: &Song, kind: ClipKind, source: i32) -> bool {
        match kind {
            ClipKind::Pattern => source >= 0 && (source as usize) < song.patterns.len(),
            ClipKind::Audio => {
                source >= 0
                    && (source as usize) < song.channels.size()
                    && song.channels[source as usize].instrument == InstrumentKind::AudioClip
            }
            ClipKind::Automation => source >= 0 && (source as usize) < song.automations.size(),
        }
    }

    pub fn read(song: &Song, clip: i32, out: &mut Props) -> bool {
        if clip < 0 || clip as usize >= song.playlist.size() {
            return false;
        }
        let c = &song.playlist[clip as usize];
        let mut p = Props {
            kind: c.kind,
            track: c.track,
            start: c.start,
            length: c.length,
            offset: c.offset,
            gain: c.gain,
            pan: c.pan,
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            muted: c.muted,
            ..Default::default()
        };
        if c.kind == ClipKind::Pattern && valid_source(song, c.kind, c.pattern) {
            let pat = &song.patterns[c.pattern as usize];
            p.source = c.pattern;
            p.name = pat.name.clone();
            p.colour = pat.colour;
        } else if c.kind == ClipKind::Audio && c.channel >= 0 && (c.channel as usize) < song.channels.size() {
            let ch = &song.channels[c.channel as usize];
            p.source = c.channel;
            p.name = ch.name.clone();
            p.colour = ch.colour;
            p.pitch = ch.sampler.pitch;
            p.stretch_beats = ch.sampler.stretch_beats;
            p.keep_pitch = ch.sampler.keep_pitch;
        } else if c.kind == ClipKind::Automation && valid_source(song, c.kind, c.automation) {
            p.source = c.automation;
            p.name = song.automations[c.automation as usize].name.clone();
        }
        *out = p;
        true
    }

    pub fn apply(song: &mut Song, clip: i32, p: &Props) -> bool {
        if clip < 0 || clip as usize >= song.playlist.size() {
            return false;
        }
        let kind = song.playlist[clip as usize].kind;
        let source_valid = p.kind == kind && valid_source(song, kind, p.source);
        let c = &mut song.playlist.edit()[clip as usize];
        if source_valid {
            match c.kind {
                ClipKind::Pattern => c.pattern = p.source,
                ClipKind::Audio => c.channel = p.source,
                ClipKind::Automation => c.automation = p.source,
            }
        }
        c.track = p.track.clamp(0, 499);
        c.start = p.start.max(0);
        c.length = p.length.max(1);
        if c.offset != p.offset {
            c.offset_fraction = 0.0;
        }
        c.offset = p.offset.max(0);
        c.muted = p.muted;
        let length = c.length;
        let kind = c.kind;
        let pattern = c.pattern;
        let channel = c.channel;
        let automation = c.automation;
        if kind == ClipKind::Audio {
            c.gain = p.gain.clamp(0.0, 4.0);
            c.pan = p.pan.clamp(-1.0, 1.0);
            c.fade_in = p.fade_in.clamp(0, length);
            c.fade_out = p.fade_out.clamp(0, length - c.fade_in);
        }
        if kind == ClipKind::Pattern && valid_source(song, kind, pattern) {
            let pat = &mut song.patterns[pattern as usize];
            if !p.name.is_empty() {
                pat.name = p.name.clone();
            }
            pat.colour = p.colour;
        } else if kind == ClipKind::Audio && channel >= 0 && (channel as usize) < song.channels.size() {
            let ch = &mut song.channels.edit()[channel as usize];
            if !p.name.is_empty() {
                ch.name = p.name.clone();
            }
            ch.colour = p.colour;
            ch.sampler.pitch = p.pitch.clamp(-24.0, 24.0);
            ch.sampler.stretch_beats = p.stretch_beats.max(0.0);
            ch.sampler.keep_pitch = p.keep_pitch;
        } else if kind == ClipKind::Automation && valid_source(song, kind, automation) && !p.name.is_empty() {
            song.automations.edit()[automation as usize].name = p.name.clone();
        }
        true
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum MuteChange {
        #[default]
        Keep,
        MuteAll,
        UnmuteAll,
        Flip,
    }

    pub fn change_mute(song: &mut Song, clips: &[i32], change: MuteChange) {
        for &i in clips {
            if i >= 0 && (i as usize) < song.playlist.size() {
                let m = &mut song.playlist.edit()[i as usize].muted;
                match change {
                    MuteChange::MuteAll => *m = true,
                    MuteChange::UnmuteAll => *m = false,
                    MuteChange::Flip => *m = !*m,
                    MuteChange::Keep => {}
                }
            }
        }
    }

    pub fn change_gain(song: &mut Song, clips: &[i32], value: f32, relative: bool) {
        for &i in clips {
            if i >= 0 && (i as usize) < song.playlist.size() {
                let c = &mut song.playlist.edit()[i as usize];
                if c.kind == ClipKind::Audio {
                    c.gain = (if relative { c.gain * value } else { value }).clamp(0.0, 4.0);
                }
            }
        }
    }

    fn bbt(ticks: i64, meter: Meter, base: i64) -> String {
        let beat = meter.beat();
        let bar = meter.bar();
        let t = ticks.max(0);
        format!("{}:{}:{:03}", t / bar + base, (t % bar) / beat + base, t % beat)
    }

    fn parse_bbt(text: &str, meter: Meter, base: i64) -> i64 {
        let mut parts = [0i64, base, 0];
        let mut count = 0usize;
        let mut token = String::new();
        let mut flush = |token: &mut String, parts: &mut [i64; 3], count: &mut usize| -> bool {
            if token.is_empty() || *count >= 3 {
                return false;
            }
            if !token.bytes().all(|c| c.is_ascii_digit()) {
                return false;
            }
            match token.parse::<i64>() {
                Ok(v) => {
                    parts[*count] = v;
                    *count += 1;
                    token.clear();
                    true
                }
                Err(_) => false,
            }
        };
        for c in text.chars() {
            if c == ' ' {
                continue;
            }
            if c == ':' || c == '.' {
                if !flush(&mut token, &mut parts, &mut count) {
                    return -1;
                }
            } else {
                token.push(c);
            }
        }
        if !flush(&mut token, &mut parts, &mut count) {
            return -1;
        }
        let beat = meter.beat();
        if parts[0] < base || parts[1] < base || parts[1] - base >= meter.beats.max(1) as i64 || parts[2] >= beat {
            return -1;
        }
        (parts[0] - base) * meter.bar() + (parts[1] - base) * beat + parts[2]
    }

    pub fn format_position(ticks: i64, meter: Meter) -> String {
        bbt(ticks, meter, 1)
    }
    pub fn format_length(ticks: i64, meter: Meter) -> String {
        bbt(ticks, meter, 0)
    }
    pub fn parse_position(text: &str, meter: Meter) -> i64 {
        parse_bbt(text, meter, 1)
    }
    pub fn parse_length(text: &str, meter: Meter) -> i64 {
        parse_bbt(text, meter, 0)
    }

    pub fn sources_for(song: &Song, kind: ClipKind) -> Vec<(i32, String)> {
        let mut out = Vec::new();
        match kind {
            ClipKind::Pattern => {
                for (i, p) in song.patterns.iter().enumerate() {
                    if p.name == "(tail)" {
                        continue;
                    }
                    out.push((i as i32, p.name.clone()));
                }
            }
            ClipKind::Audio => {
                for (i, c) in song.channels.iter().enumerate() {
                    if c.instrument == InstrumentKind::AudioClip {
                        out.push((i as i32, c.name.clone()));
                    }
                }
            }
            ClipKind::Automation => {
                for (i, a) in song.automations.iter().enumerate() {
                    out.push((i as i32, a.name.clone()));
                }
            }
        }
        out
    }
}

// ---- Arrangement management ---------------------------------------------------------

pub mod arrange {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum MergeMode {
        #[default]
        Insert,
        Merge,
        Replace,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum MergePosition {
        #[default]
        Start,
        Current,
        End,
    }

    pub fn clips_of(song: &Song, index: i32) -> &[Clip] {
        if index == song.current_arrangement {
            return song.playlist.as_slice();
        }
        if index < 0 || index as usize >= song.arrangements.len() {
            return &[];
        }
        song.arrangements[index as usize].clips.as_slice()
    }

    pub fn length_of(song: &Song, index: i32) -> i64 {
        clips_of(song, index).iter().map(|c| c.end()).max().unwrap_or(0)
    }

    pub fn position_tick(song: &Song, position: MergePosition, current_tick: i64) -> i64 {
        match position {
            MergePosition::Start => 0,
            MergePosition::Current => current_tick.max(0),
            MergePosition::End => {
                let end = length_of(song, song.current_arrangement);
                let bar = song.bar_ticks();
                (end + bar - 1) / bar * bar
            }
        }
    }

    pub fn clear_range(clips: &mut Vec<Clip>, from: i64, to: i64) {
        if to <= from {
            return;
        }
        let mut out = Vec::new();
        for mut c in clips.drain(..) {
            if c.end() <= from || c.start >= to {
                out.push(c);
                continue;
            }
            let original = c.clone();
            if c.start < from {
                let _tail = split_clip(&mut c, from, 0);
                out.push(c);
            }
            if original.end() > to {
                let mut copy = original;
                out.push(split_clip(&mut copy, to, 0));
            }
        }
        *clips = out;
    }

    pub fn merge(song: &mut Song, source: i32, mode: MergeMode, at: i64) -> bool {
        if source == song.current_arrangement || source < 0 || source as usize >= song.arrangements.len() {
            return false;
        }
        let incoming = song.arrangements[source as usize].clips.as_slice().to_vec();
        let length = length_of(song, source);
        let at = at.max(0);

        if mode == MergeMode::Insert && length > 0 {
            let mut moved = Vec::new();
            for mut c in song.playlist.as_slice().iter().cloned() {
                if c.start < at && c.end() > at {
                    let mut rest = split_clip(&mut c, at, 0);
                    rest.start += length;
                    moved.push(c);
                    moved.push(rest);
                } else {
                    if c.start >= at {
                        c.start += length;
                    }
                    moved.push(c);
                }
            }
            song.playlist = crate::cowvector::CowVector::from_vec(moved);
            for m in song.markers().iter_mut() {
                if m.tick >= at {
                    m.tick += length;
                }
            }
        } else if mode == MergeMode::Replace {
            clear_range(song.playlist.edit(), at, at + length);
        }

        for mut c in incoming {
            c.start += at;
            song.playlist.push(c);
        }
        song.playlist
            .edit()
            .sort_by(|a, b| if a.start != b.start { a.start.cmp(&b.start) } else { a.track.cmp(&b.track) });
        true
    }

    pub fn move_arrangement(song: &mut Song, from: i32, to: i32) {
        let n = song.arrangements.len() as i32;
        if from < 0 || from >= n || to < 0 || to >= n || from == to {
            return;
        }
        let item = song.arrangements.remove(from as usize);
        song.arrangements.insert(to as usize, item);

        let follow = |cur: &mut i32| {
            if *cur == from {
                *cur = to;
            } else if from < *cur && to >= *cur {
                *cur -= 1;
            } else if from > *cur && to <= *cur {
                *cur += 1;
            }
        };
        follow(&mut song.current_arrangement);
        for t in song.playlist_tracks.iter_mut() {
            if !t.versions.is_empty() {
                follow(&mut t.version_arrangement);
            }
        }
    }

    pub fn rename(song: &mut Song, index: i32, name: &str) {
        if index >= 0 && (index as usize) < song.arrangements.len() && !name.is_empty() {
            song.arrangements[index as usize].name = name.to_string();
        }
    }

    pub fn duplicate(song: &mut Song, index: i32) -> i32 {
        if index < 0 || index as usize >= song.arrangements.len() {
            return -1;
        }
        let mut copy = song.arrangements[index as usize].clone();
        if index == song.current_arrangement {
            copy.clips = song.playlist.clone();
            copy.loop_start = song.loop_start;
            copy.loop_end = song.loop_end;
        }
        copy.name += " (copy)";
        song.arrangements.insert(index as usize + 1, copy);
        if song.current_arrangement > index {
            song.current_arrangement += 1;
        }
        for t in song.playlist_tracks.iter_mut() {
            if !t.versions.is_empty() && t.version_arrangement > index {
                t.version_arrangement += 1;
            }
        }
        index + 1
    }
}

// ---- Cut clips at the song position --------------------------------------------------

pub mod splitat {
    use super::*;

    pub fn clips_at(clips: &[Clip], selection: &[i32], tick: i64) -> Vec<i32> {
        let crosses = |i: i32| {
            i >= 0
                && (i as usize) < clips.len()
                && tick > clips[i as usize].start
                && tick < clips[i as usize].end()
        };
        let mut out = Vec::new();
        for &i in selection {
            if crosses(i) && !out.contains(&i) {
                out.push(i);
            }
        }
        if !out.is_empty() {
            return out;
        }
        for i in 0..clips.len() as i32 {
            if crosses(i) {
                out.push(i);
            }
        }
        out
    }

    pub fn split(clips: &mut Vec<Clip>, targets: &[i32], tick: i64) -> Vec<i32> {
        let mut pieces = Vec::new();
        for &i in targets {
            if i < 0 || (i as usize) >= clips.len() {
                continue;
            }
            let idx = i as usize;
            if tick <= clips[idx].start || tick >= clips[idx].end() {
                continue;
            }
            let rest = split_clip(&mut clips[idx], tick, 0);
            clips.push(rest);
            pieces.push(i);
            pieces.push(clips.len() as i32 - 1);
        }
        pieces
    }
}

// ---- Track modes and header drops ----------------------------------------------------

pub mod trackmodes {
    use super::*;

    fn track_at<'a>(song: &'a mut Song, track: i32) -> Option<&'a mut PlaylistTrack> {
        if !(0..MAX_TRACKS).contains(&track) {
            return None;
        }
        if song.playlist_tracks.len() <= track as usize {
            song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
        }
        Some(&mut song.playlist_tracks[track as usize])
    }

    fn linked_elsewhere(song: &Song, mixer: i32, except_track: i32) -> bool {
        for (i, t) in song.playlist_tracks.iter().enumerate() {
            if i as i32 != except_track && t.mode != PlaylistTrackMode::Unassigned && t.mixer_track == mixer {
                return true;
            }
        }
        false
    }

    fn track_name(song: &Song, track: i32) -> String {
        if (track as usize) < song.playlist_tracks.len() && !song.playlist_tracks[track as usize].name.is_empty() {
            return song.playlist_tracks[track as usize].name.clone();
        }
        format!("Track {}", track + 1)
    }

    pub fn free_mixer_track(song: &mut Song) -> i32 {
        let is_free = |song: &Song, t: i32| -> bool {
            let m = &song.mixer[t as usize];
            if !m.effects.is_empty() || linked_elsewhere(song, t, -1) || song.session.reserved_for_other(true, t) {
                return false;
            }
            if song.channels.iter().any(|c| c.mixer_track == t) {
                return false;
            }
            for from in 1..song.mixer.size() as i32 {
                if from != t && song.mixer[from as usize].sends.iter().any(|s| s.target == t) {
                    return false;
                }
            }
            true
        };
        for t in 1..song.mixer.size() as i32 {
            if is_free(song, t) {
                return t;
            }
        }
        add_mixer_track(song)
    }

    pub fn make_audio_track(song: &mut Song, track: i32) -> bool {
        if !(0..MAX_TRACKS).contains(&track) {
            return false;
        }
        let mut mixer = if (track as usize) < song.playlist_tracks.len()
            && song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Audio
        {
            song.playlist_tracks[track as usize].mixer_track
        } else {
            -1
        };
        if mixer <= 0 {
            mixer = free_mixer_track(song);
        }
        if mixer <= 0 {
            return false;
        }
        let name = track_name(song, track);
        let colour = song.playlist_tracks.get(track as usize).map(|t| t.colour).unwrap_or(0);
        {
            let t = track_at(song, track).unwrap();
            t.mode = PlaylistTrackMode::Audio;
            t.mixer_track = mixer;
            t.channel = -1;
        }
        let m = &mut song.mixer.edit()[mixer as usize];
        m.name = name;
        if colour != 0 {
            m.colour = colour;
        }
        let on_track: Vec<i32> = (0..song.playlist.size() as i32)
            .filter(|&i| song.playlist[i as usize].track == track)
            .collect();
        follow_audio_tracks(song, &on_track, false);
        true
    }

    pub fn make_instrument_track(song: &mut Song, track: i32, channel: i32) -> bool {
        if !(0..MAX_TRACKS).contains(&track) || channel < 0 || channel as usize >= song.channels.size() {
            return false;
        }
        let kind = song.channels[channel as usize].instrument;
        if kind == InstrumentKind::AudioClip || kind == InstrumentKind::Controller {
            return false;
        }
        for i in 0..song.playlist_tracks.len() as i32 {
            if i != track
                && song.playlist_tracks[i as usize].mode == PlaylistTrackMode::Instrument
                && song.playlist_tracks[i as usize].channel == channel
            {
                unassign(song, i);
            }
        }
        let mut mixer = song.channels[channel as usize].mixer_track;
        if mixer <= 0 || mixer as usize >= song.mixer.size() || linked_elsewhere(song, mixer, track) {
            mixer = free_mixer_track(song);
        }
        if mixer <= 0 {
            return false;
        }
        let channel_name = song.channels[channel as usize].name.clone();
        {
            let t = track_at(song, track).unwrap();
            if t.mode != PlaylistTrackMode::Instrument {
                t.own_clips = crate::song::trackclips::default_on();
            }
            t.mode = PlaylistTrackMode::Instrument;
            t.channel = channel;
            t.mixer_track = mixer;
            if t.name.is_empty() {
                t.name = channel_name;
            }
        }
        song.channels.edit()[channel as usize].mixer_track = mixer;
        true
    }

    pub fn can_link_to_mixer_track(song: &Song, track: i32, mixer: i32) -> bool {
        (0..MAX_TRACKS).contains(&track)
            && mixer > 0
            && (mixer as usize) < song.mixer.size()
            && !linked_elsewhere(song, mixer, track)
            && !song.session.reserved_for_other(true, mixer)
    }

    pub fn has_own_name(song: &Song, mixer: i32) -> bool {
        if mixer <= 0 || mixer as usize >= song.mixer.size() {
            return false;
        }
        let name = &song.mixer[mixer as usize].name;
        !name.is_empty() && *name != format!("Insert {mixer}")
    }

    pub fn can_add_mixer_track(song: &Song) -> bool {
        if song.mixer.is_empty() {
            return false;
        }
        (song.mixer.size() as i32..MAX_MIXER_TRACKS).any(|t| !song.session.reserved_for_other(true, t))
    }

    pub fn add_mixer_track(song: &mut Song) -> i32 {
        if !can_add_mixer_track(song) {
            return -1;
        }
        loop {
            let mut added = MixerTrack::default();
            added.name = format!("Insert {}", song.mixer.size());
            give_new_track_slots(&mut added);
            song.mixer.push(added);
            let t = song.mixer.size() as i32 - 1;
            if !song.session.reserved_for_other(true, t) {
                return t;
            }
        }
    }

    pub fn link_to_mixer_track(song: &mut Song, track: i32, mixer: i32) -> bool {
        if !can_link_to_mixer_track(song, track, mixer) {
            return false;
        }
        if song.playlist_tracks.len() <= track as usize {
            song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
        }
        let mode = song.playlist_tracks[track as usize].mode;
        if mode == PlaylistTrackMode::Audio && song.playlist_tracks[track as usize].mixer_track == mixer {
            return true;
        }
        let insert_name = if has_own_name(song, mixer) {
            song.mixer[mixer as usize].name.clone()
        } else {
            format!("Insert {mixer}")
        };
        let colour = song.mixer[mixer as usize].colour;
        let own_name = has_own_name(song, mixer);
        if song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Unassigned {
            let t = &mut song.playlist_tracks[track as usize];
            if t.colour == 0 {
                t.colour = colour;
            }
            if own_name || t.name.is_empty() {
                t.name = insert_name.clone();
            }
        } else if song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Audio {
            let old_index = song.playlist_tracks[track as usize].mixer_track;
            if old_index > 0 && (old_index as usize) < song.mixer.size() {
                let old = &mut song.mixer.edit()[old_index as usize];
                old.name = format!("Insert {old_index}");
                old.colour = 0;
            }
        }
        let (name, track_colour) = {
            let t = &song.playlist_tracks[track as usize];
            (t.name.clone(), t.colour)
        };
        let insert_colour = song.mixer[mixer as usize].colour;
        {
            let t = &mut song.playlist_tracks[track as usize];
            t.mode = PlaylistTrackMode::Audio;
            t.mixer_track = mixer;
            t.channel = -1;
            if t.name.is_empty() {
                t.name = insert_name;
                t.colour = insert_colour;
            }
        }
        if !name.is_empty() {
            let m = &mut song.mixer.edit()[mixer as usize];
            m.name = name;
            m.colour = track_colour;
        }
        let on_track: Vec<i32> = (0..song.playlist.size() as i32)
            .filter(|&i| song.playlist[i as usize].track == track)
            .collect();
        follow_audio_tracks(song, &on_track, false);
        true
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct LinkedNames {
        pub pairs: Vec<LinkedPair>,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct LinkedPair {
        pub track: i32,
        pub mixer: i32,
        pub track_name: String,
        pub track_colour: u32,
        pub insert_name: String,
        pub insert_colour: u32,
    }

    pub fn linked_names(song: &Song) -> LinkedNames {
        let mut n = LinkedNames::default();
        for (t, pt) in song.playlist_tracks.iter().enumerate() {
            if pt.mode != PlaylistTrackMode::Audio || pt.mixer_track <= 0 || pt.mixer_track as usize >= song.mixer.size() {
                continue;
            }
            let mt = &song.mixer[pt.mixer_track as usize];
            n.pairs.push(LinkedPair {
                track: t as i32,
                mixer: pt.mixer_track,
                track_name: pt.name.clone(),
                track_colour: pt.colour,
                insert_name: mt.name.clone(),
                insert_colour: mt.colour,
            });
        }
        n
    }

    pub fn follow_linked_names(song: &mut Song, before: &LinkedNames) -> i32 {
        let mut changed = 0;
        for p in &before.pairs {
            if p.track as usize >= song.playlist_tracks.len() || p.mixer as usize >= song.mixer.size() {
                continue;
            }
            let t = &song.playlist_tracks[p.track as usize];
            if t.mode != PlaylistTrackMode::Audio || t.mixer_track != p.mixer {
                continue;
            }
            let track_changed = t.name != p.track_name || t.colour != p.track_colour;
            let seen = &song.mixer[p.mixer as usize];
            let insert_changed = seen.name != p.insert_name || seen.colour != p.insert_colour;
            if track_changed && !insert_changed {
                let t = &song.playlist_tracks[p.track as usize];
                let name = if t.name.is_empty() { format!("Insert {}", p.mixer) } else { t.name.clone() };
                let colour = t.colour;
                let m = &mut song.mixer.edit()[p.mixer as usize];
                m.colour = colour;
                m.name = name;
                changed += 1;
            } else if insert_changed && !track_changed {
                let name = if has_own_name(song, p.mixer) { seen.name.clone() } else { String::new() };
                let colour = seen.colour;
                let t = &mut song.playlist_tracks[p.track as usize];
                t.colour = colour;
                t.name = name;
                changed += 1;
            }
        }
        changed
    }

    pub const NEW_MIXER_TRACK: i32 = -1;

    pub fn assign_audio_tracks(song: &mut Song, tracks: &[i32], mixer: i32) -> i32 {
        if mixer != NEW_MIXER_TRACK && (mixer <= 0 || mixer as usize >= song.mixer.size()) {
            return 0;
        }
        let mut linked = 0;
        let mut next = mixer;
        for &track in tracks {
            if next == NEW_MIXER_TRACK || next as usize >= song.mixer.size() {
                next = add_mixer_track(song);
                if next < 0 {
                    break;
                }
            }
            if !link_to_mixer_track(song, track, next) {
                continue;
            }
            linked += 1;
            loop {
                next += 1;
                if next >= song.mixer.size() as i32 || !(linked_elsewhere(song, next, -1) || song.session.reserved_for_other(true, next)) {
                    break;
                }
            }
            if next >= MAX_MIXER_TRACKS {
                break;
            }
        }
        linked
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct AudioTrackMenuItem {
        pub mixer: i32,
        pub name: String,
        pub enabled: bool,
        pub ticked: bool,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct AudioTrackMenu {
        pub can_add_mixer_track: bool,
        pub inserts: Vec<AudioTrackMenuItem>,
    }

    pub fn audio_track_menu(song: &Song, track: i32) -> AudioTrackMenu {
        let mut menu = AudioTrackMenu { can_add_mixer_track: can_add_mixer_track(song), inserts: Vec::new() };
        let t = if track >= 0 && (track as usize) < song.playlist_tracks.len() {
            Some(&song.playlist_tracks[track as usize])
        } else {
            None
        };
        for m in 1..song.mixer.size() as i32 {
            let ticked = t.map(|t| t.mode != PlaylistTrackMode::Unassigned && t.mixer_track == m).unwrap_or(false);
            menu.inserts.push(AudioTrackMenuItem {
                mixer: m,
                name: song.mixer[m as usize].name.clone(),
                enabled: ticked || can_link_to_mixer_track(song, track, m),
                ticked,
            });
        }
        menu
    }

    pub fn unassign(song: &mut Song, track: i32) {
        if track < 0 || track as usize >= song.playlist_tracks.len() {
            return;
        }
        let t = &mut song.playlist_tracks[track as usize];
        t.mode = PlaylistTrackMode::Unassigned;
        t.mixer_track = -1;
        t.channel = -1;
    }

    pub fn first_free_track(song: &Song) -> i32 {
        let mut used = vec![false; MAX_TRACKS as usize];
        for c in song.playlist.iter() {
            if c.track >= 0 && c.track < MAX_TRACKS {
                used[c.track as usize] = true;
            }
        }
        for t in 0..MAX_TRACKS {
            if !used[t as usize]
                && (t as usize >= song.playlist_tracks.len()
                    || song.playlist_tracks[t as usize].mode == PlaylistTrackMode::Unassigned)
            {
                return t;
            }
        }
        -1
    }

    pub fn add_audio_track(song: &mut Song) -> i32 {
        let track = first_free_track(song);
        if track < 0 {
            return -1;
        }
        let mixer_before = song.mixer.size();
        let mixer = free_mixer_track(song);
        if mixer <= 0 || assign_audio_tracks(song, &[track], mixer) != 1 {
            if song.mixer.size() > mixer_before {
                song.mixer.resize(mixer_before, MixerTrack::default());
            }
            return -1;
        }
        track
    }

    pub fn can_be_instrument_track(song: &Song, channel: i32) -> bool {
        if channel < 0 || channel as usize >= song.channels.size() {
            return false;
        }
        let kind = song.channels[channel as usize].instrument;
        kind != InstrumentKind::AudioClip && kind != InstrumentKind::Controller
    }

    pub fn instrument_tracks_of(song: &Song, channel: i32) -> Vec<i32> {
        (0..song.playlist_tracks.len() as i32)
            .filter(|&i| {
                let t = &song.playlist_tracks[i as usize];
                t.mode == PlaylistTrackMode::Instrument && t.channel == channel
            })
            .collect()
    }

    pub fn assign_to_new_instrument_track(song: &mut Song, channel: i32) -> i32 {
        if !can_be_instrument_track(song, channel) {
            return -1;
        }
        let track = first_free_track(song);
        if track < 0 {
            return -1;
        }
        let before = song.clone();
        if !make_instrument_track(song, track, channel) {
            *song = before;
            return -1;
        }
        track
    }

    pub fn unassign_from_instrument_tracks(song: &mut Song, channel: i32) -> i32 {
        let tracks = instrument_tracks_of(song, channel);
        for &t in &tracks {
            unassign(song, t);
        }
        tracks.len() as i32
    }

    pub fn add_instrument_track(song: &mut Song, generator: ChannelDef, track: i32) -> i32 {
        if generator.instrument == InstrumentKind::AudioClip || generator.instrument == InstrumentKind::Controller {
            return -1;
        }
        let track = if track < 0 { first_free_track(song) } else { track };
        if track < 0
            || track >= MAX_TRACKS
            || ((track as usize) < song.playlist_tracks.len()
                && song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Instrument)
        {
            return -1;
        }
        let before = song.clone();
        let mut generator = generator;
        generator.mixer_track = 0;
        song.channels.push(generator);
        let channel = song.channels.size() as i32 - 1;
        if !make_instrument_track(song, track, channel) {
            *song = before;
            return -1;
        }
        channel
    }

    pub fn instrument_track_pattern(song: &mut Song, track: i32) -> i32 {
        if track < 0 || track as usize >= song.playlist_tracks.len() {
            return -1;
        }
        let t = &song.playlist_tracks[track as usize];
        if t.mode != PlaylistTrackMode::Instrument || t.channel < 0 || t.channel as usize >= song.channels.size() {
            return -1;
        }
        let channel = t.channel;
        let name = song.channels[channel as usize].name.clone();
        for (p, pattern) in song.patterns.iter().enumerate() {
            if pattern.name == name && pattern.notes.iter().all(|n| n.channel == channel) {
                return p as i32;
            }
        }
        let colour = song.channels[channel as usize].colour;
        song.patterns.push(super::super::pattern::Pattern { name, colour, ..Default::default() });
        song.patterns.len() as i32 - 1
    }

    pub fn describe(song: &Song, track: i32) -> String {
        if track < 0 || track as usize >= song.playlist_tracks.len() {
            return String::new();
        }
        let t = &song.playlist_tracks[track as usize];
        match t.mode {
            PlaylistTrackMode::Instrument => "(Instrument track)".to_string(),
            PlaylistTrackMode::Audio => format!("(Audio track, linked to mixer track {})", t.mixer_track),
            PlaylistTrackMode::Unassigned => String::new(),
        }
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct RouteSummary {
        pub channels: Vec<i32>,
        pub inserts: Vec<i32>,
        pub clips: bool,
    }

    pub fn route_summary(song: &Song, track: i32) -> RouteSummary {
        let mut r = RouteSummary::default();
        let channel_count = song.channels.size();
        let mut plays = vec![false; channel_count];
        let mut pattern_seen = vec![false; song.patterns.len()];
        for c in song.playlist.iter() {
            if c.track != track {
                continue;
            }
            match c.kind {
                ClipKind::Audio => {
                    r.clips = true;
                    if c.channel >= 0 && (c.channel as usize) < channel_count {
                        plays[c.channel as usize] = true;
                    }
                }
                ClipKind::Pattern => {
                    r.clips = true;
                    if c.pattern < 0 || c.pattern as usize >= song.patterns.len() || pattern_seen[c.pattern as usize] {
                        continue;
                    }
                    pattern_seen[c.pattern as usize] = true;
                    for n in song.patterns[c.pattern as usize].notes.iter() {
                        if n.channel >= 0 && (n.channel as usize) < channel_count {
                            plays[n.channel as usize] = true;
                        }
                    }
                }
                ClipKind::Automation => {}
            }
        }
        for (ch, &played) in plays.iter().enumerate() {
            if played {
                r.channels.push(ch as i32);
                r.inserts.push(song.channels[ch].mixer_track.max(0));
            }
        }
        r.inserts.sort();
        r.inserts.dedup();
        r
    }

    pub fn armable_insert(song: &Song, track: i32) -> i32 {
        if track < 0 || track as usize >= song.playlist_tracks.len() {
            return -1;
        }
        let t = &song.playlist_tracks[track as usize];
        if t.mode == PlaylistTrackMode::Audio && t.mixer_track > 0 && (t.mixer_track as usize) < song.mixer.size() {
            t.mixer_track
        } else {
            -1
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct HeaderOptions {
        pub audio_controls: bool,
        pub audio_levels: bool,
        pub instrument_levels: bool,
    }

    impl Default for HeaderOptions {
        fn default() -> Self {
            Self { audio_controls: true, audio_levels: true, instrument_levels: false }
        }
    }

    pub fn metered_insert(song: &Song, track: i32, options: &HeaderOptions) -> i32 {
        if track < 0 || track as usize >= song.playlist_tracks.len() {
            return -1;
        }
        let t = &song.playlist_tracks[track as usize];
        if t.mode == PlaylistTrackMode::Audio {
            return if options.audio_levels { armable_insert(song, track) } else { -1 };
        }
        if t.mode != PlaylistTrackMode::Instrument || !options.instrument_levels {
            return -1;
        }
        if t.channel >= 0 && (t.channel as usize) < song.channels.size() {
            let m = song.channels[t.channel as usize].mixer_track;
            return if m >= 0 && (m as usize) < song.mixer.size() { m } else { -1 };
        }
        if t.mixer_track >= 0 && (t.mixer_track as usize) < song.mixer.size() { t.mixer_track } else { -1 }
    }

    fn audio_mixer_of(song: &Song, track: i32) -> i32 {
        if track < 0 || track as usize >= song.playlist_tracks.len() {
            return -1;
        }
        let t = &song.playlist_tracks[track as usize];
        if t.mode == PlaylistTrackMode::Audio && t.mixer_track > 0 && (t.mixer_track as usize) < song.mixer.size() {
            t.mixer_track
        } else {
            -1
        }
    }

    fn wanted_mixer(song: &Song, clip: &Clip) -> i32 {
        let mixer = audio_mixer_of(song, clip.track);
        if clip.kind != ClipKind::Audio
            || mixer <= 0
            || clip.channel < 0
            || clip.channel as usize >= song.channels.size()
            || song.channels[clip.channel as usize].mixer_track == mixer
        {
            return -1;
        }
        mixer
    }

    fn shared_with_other_audio_track(song: &Song, clip: &Clip, mixer: i32) -> bool {
        let self_key = (clip.track, clip.start, clip.length, clip.offset, clip.channel);
        let mut shared = false;
        for_each_clip_list_ref(song, |clips| {
            for other in clips {
                if other.kind == ClipKind::Audio
                    && other.channel == clip.channel
                    && (other.track, other.start, other.length, other.offset, other.channel) != self_key
                {
                    let m = audio_mixer_of(song, other.track);
                    if m > 0 && m != mixer {
                        shared = true;
                    }
                }
            }
        });
        shared
    }

    pub fn audio_track_conflicts(song: &Song, touched: &[i32]) -> Vec<i32> {
        let mut channels = Vec::new();
        for &i in touched {
            if i < 0 || i as usize >= song.playlist.size() {
                continue;
            }
            let clip = &song.playlist[i as usize];
            let mixer = wanted_mixer(song, clip);
            if mixer > 0 && !channels.contains(&clip.channel) && shared_with_other_audio_track(song, clip, mixer) {
                channels.push(clip.channel);
            }
        }
        channels
    }

    pub fn follow_audio_tracks(song: &mut Song, touched: &[i32], make_unique: bool) -> i32 {
        let mut changed = 0;
        let mut done: Vec<i32> = Vec::new();
        for &i in touched {
            if i < 0 || i as usize >= song.playlist.size() || done.contains(&i) {
                continue;
            }
            let clip = song.playlist[i as usize].clone();
            let mixer = wanted_mixer(song, &clip);
            if mixer <= 0 {
                continue;
            }
            if !shared_with_other_audio_track(song, &song.playlist[i as usize], mixer) {
                song.channels.edit()[clip.channel as usize].mixer_track = mixer;
                changed += 1;
                continue;
            }
            let mut copy = -1;
            if make_unique {
                let mut def = song.channels[clip.channel as usize].clone();
                def.mixer_track = mixer;
                song.channels.push(def);
                copy = song.channels.size() as i32 - 1;
            }
            for &j in touched {
                if j >= 0
                    && (j as usize) < song.playlist.size()
                    && song.playlist[j as usize].channel == clip.channel
                    && song.playlist[j as usize].kind == ClipKind::Audio
                    && !done.contains(&j)
                {
                    done.push(j);
                    if copy >= 0 {
                        song.playlist.edit()[j as usize].channel = copy;
                        changed += 1;
                    }
                }
            }
        }
        changed
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum HeaderDrop {
        #[default]
        Ask,
        AudioClips,
        AudioTracks,
        InstrumentTracks,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct HeaderDropOptions {
        pub mode: HeaderDrop,
        pub lock_to_content: bool,
        pub select_tracks: bool,
    }

    impl Default for HeaderDropOptions {
        fn default() -> Self {
            Self { mode: HeaderDrop::Ask, lock_to_content: false, select_tracks: false }
        }
    }

    static HEADER_DROP_MODE: AtomicI32 = AtomicI32::new(0);
    static HEADER_DROP_LOCK: AtomicBool = AtomicBool::new(false);
    static HEADER_DROP_SELECT: AtomicBool = AtomicBool::new(false);

    pub fn header_drop_options() -> HeaderDropOptions {
        HeaderDropOptions {
            mode: match HEADER_DROP_MODE.load(Ordering::Relaxed) {
                256 => HeaderDrop::AudioClips,
                257 => HeaderDrop::AudioTracks,
                258 => HeaderDrop::InstrumentTracks,
                _ => HeaderDrop::Ask,
            },
            lock_to_content: HEADER_DROP_LOCK.load(Ordering::Relaxed),
            select_tracks: HEADER_DROP_SELECT.load(Ordering::Relaxed),
        }
    }

    pub fn set_header_drop_options(options: HeaderDropOptions) {
        HEADER_DROP_MODE.store(
            match options.mode {
                HeaderDrop::Ask => 0,
                HeaderDrop::AudioClips => 256,
                HeaderDrop::AudioTracks => 257,
                HeaderDrop::InstrumentTracks => 258,
            },
            Ordering::Relaxed,
        );
        HEADER_DROP_LOCK.store(options.lock_to_content, Ordering::Relaxed);
        HEADER_DROP_SELECT.store(options.select_tracks, Ordering::Relaxed);
    }

    pub fn drop_on_header(
        song: &mut Song,
        track: i32,
        path: &str,
        name: &str,
        length_ticks: i64,
        how: HeaderDrop,
        lock: bool,
    ) -> bool {
        if !(0..MAX_TRACKS).contains(&track) || how == HeaderDrop::Ask || path.is_empty() {
            return false;
        }
        if (track as usize) < song.playlist_tracks.len()
            && song.playlist_tracks[track as usize].mode != PlaylistTrackMode::Unassigned
        {
            return false;
        }
        let before = song.clone();

        let new_channel = |song: &mut Song, kind: InstrumentKind| -> i32 {
            let mut c = ChannelDef::default();
            c.name = unique_channel_name(song, name);
            c.instrument = kind;
            c.sample_path = path.to_string();
            if kind == InstrumentKind::AudioClip {
                c.sampler.declick_mode = AUDIO_CLIP_DECLICK_MODE;
            }
            song.channels.push(c);
            song.channels.size() as i32 - 1
        };
        let place_audio = |song: &mut Song, channel: i32, track: i32, length_ticks: i64| {
            let mut clip = Clip::default();
            clip.kind = ClipKind::Audio;
            clip.channel = channel;
            clip.track = track;
            clip.start = 0;
            clip.length = length_ticks.max(1);
            fade_defaults::on_imported(&mut clip, song.bpm, &fade_defaults::current());
            song.playlist.push(clip);
            let index = song.playlist.size() as i32 - 1;
            follow_audio_tracks(song, &[index], false);
        };

        match how {
            HeaderDrop::AudioClips => {
                let mut channel = -1;
                for (c, ch) in song.channels.iter().enumerate() {
                    if ch.instrument == InstrumentKind::AudioClip && ch.sample_path == path {
                        channel = c as i32;
                    }
                }
                if channel < 0 {
                    channel = new_channel(song, InstrumentKind::AudioClip);
                    let insert = song.claim_free_insert();
                    song.channels.edit()[channel as usize].mixer_track = insert;
                }
                let ch_name = song.channels[channel as usize].name.clone();
                let colour = song.channels[channel as usize].colour;
                let t = track_at(song, track).unwrap();
                t.name = ch_name;
                if colour != 0 {
                    t.colour = colour;
                }
                place_audio(song, channel, track, length_ticks);
            }
            HeaderDrop::AudioTracks => {
                let channel = new_channel(song, InstrumentKind::AudioClip);
                let ch_name = song.channels[channel as usize].name.clone();
                track_at(song, track).unwrap().name = ch_name;
                if !make_audio_track(song, track) {
                    *song = before;
                    return false;
                }
                place_audio(song, channel, track, length_ticks);
            }
            HeaderDrop::InstrumentTracks | HeaderDrop::Ask => {
                let channel = new_channel(song, InstrumentKind::Sampler);
                track_at(song, track).unwrap().name.clear();
                if !make_instrument_track(song, track, channel) {
                    *song = before;
                    return false;
                }
                let pattern = instrument_track_pattern(song, track);
                if pattern < 0 {
                    *song = before;
                    return false;
                }
                let mut clip = Clip::default();
                clip.kind = ClipKind::Pattern;
                clip.pattern = pattern;
                clip.track = track;
                clip.start = 0;
                clip.length = song.patterns[pattern as usize].effective_length(song.meter());
                song.playlist.push(clip);
            }
        }
        if lock {
            track_at(song, track).unwrap().locked_to_content = true;
        }
        song.mode = PlayMode::Song;
        true
    }
}

// ---- Audio clips --------------------------------------------------------------------

pub mod audioclips {
    use super::*;

    pub fn repair_channels(song: &mut Song) -> i32 {
        let mut changed = 0;
        let channels = song.channels.size() as i32;
        for index in 0..channels {
            if song.channels[index as usize].instrument != InstrumentKind::Sampler
                || song.channels[index as usize].sample_path.is_empty()
            {
                continue;
            }
            let mut used = false;
            for_each_clip_list_ref(song, |clips| {
                used = used || clips.iter().any(|c| c.kind == ClipKind::Audio && c.channel == index);
            });
            if !used {
                continue;
            }
            let plays_notes = song
                .patterns
                .iter()
                .any(|p| p.notes.iter().any(|n| n.channel == index));
            changed += 1;
            if !plays_notes {
                song.channels.edit()[index as usize].instrument = InstrumentKind::AudioClip;
                continue;
            }
            let mut copy = song.channels[index as usize].clone();
            copy.instrument = InstrumentKind::AudioClip;
            copy.instance.renew();
            song.channels.push(copy);
            let target = song.channels.size() as i32 - 1;
            song.for_each_clip_list(|clips| {
                for c in clips {
                    if c.kind == ClipKind::Audio && c.channel == index {
                        c.channel = target;
                    }
                }
            });
        }
        changed
    }

    pub fn load_sample_into(channel: &mut ChannelDef, path: &str, name: &str, auto_name: bool) {
        channel.sample_path = path.to_string();
        sample_history_add(path);
        if channel.instrument == InstrumentKind::Granulizer || channel.instrument == InstrumentKind::Wavetraveller {
            return;
        }
        if channel.instrument != InstrumentKind::AudioClip {
            channel.instrument = InstrumentKind::Sampler;
        }
        if auto_name || channel.name.is_empty() {
            channel.name = name.to_string();
        }
    }

    pub fn replace_clip_sample(
        song: &mut Song,
        clip: i32,
        path: &str,
        name: &str,
        old_ticks: i64,
        new_ticks: i64,
        auto_name: bool,
    ) -> bool {
        if clip < 0 || clip as usize >= song.playlist.size() || path.is_empty() {
            return false;
        }
        let index = song.playlist[clip as usize].channel;
        if song.playlist[clip as usize].kind != ClipKind::Audio
            || index < 0
            || index as usize >= song.channels.size()
        {
            return false;
        }
        {
            let channel = &mut song.channels.edit()[index as usize];
            if channel.instrument != InstrumentKind::AudioClip {
                return false;
            }
            load_sample_into(channel, path, name, auto_name);
            channel.zones.clear();
            channel.sampler.slices.clear();
            channel.sampler.loop_start = -1;
            channel.sampler.loop_end = -1;
            channel.sampler.warp.clear();
            channel.sampler.stretch_beats = 0.0;
            channel.sampler.stretch_mul = 0;
        }
        if old_ticks <= 0 || new_ticks <= 0 {
            return true;
        }
        song.for_each_clip_list(|clips| {
            for c in clips {
                if c.kind != ClipKind::Audio || c.channel != index || c.offset != 0 || c.offset_fraction.abs() > 1.0e-3 {
                    continue;
                }
                let stretch = if c.stretch > 0.0 { c.stretch } else { 1.0 };
                let whole = old_ticks as f64 * stretch;
                if ((c.length as f64) - whole).abs() > 1.0_f64.max(whole * 0.002) {
                    continue;
                }
                c.length = ((new_ticks as f64 * stretch).round() as i64).max(1);
                c.fade_in = c.fade_in.min(c.length);
                c.fade_out = c.fade_out.min(c.length - c.fade_in);
            }
        });
        true
    }
}

// ---- Where a new automation clip goes -------------------------------------------------

pub mod autoclipplace {
    use super::*;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Place {
        pub track: i32,
        pub start: i64,
        pub length: i64,
    }

    pub fn for_new_clip(song: &Song, at_playback: bool, play_tick: i64) -> Place {
        let bar = song.bar_ticks();
        let song_end = if song.playlist.is_empty() { 0 } else { song.song_length() };
        let mut place = Place::default();
        if song.has_loop() {
            place.start = song.loop_start;
            place.length = song.loop_end - song.loop_start;
        } else {
            place.start = if at_playback { play_tick.max(0) } else { 0 };
            place.length = bar.max(song_end - place.start);
        }
        let busy = |track: i32| {
            if (track as usize) < song.playlist_tracks.len()
                && song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Instrument
            {
                return true;
            }
            song.playlist.iter().any(|c| c.track == track)
        };
        while busy(place.track) {
            place.track += 1;
        }
        place
    }

    pub fn colour_for(target: &AutomationTarget) -> u32 {
        match target.kind {
            AutomationTargetKind::ChannelVolume => 0xff8c5f5f,
            AutomationTargetKind::ChannelPan => 0xff7f8c5e,
            _ => 0,
        }
    }
}

// ---- Automation lanes ----------------------------------------------------------------

pub mod autolanes {
    use super::*;

    pub fn owner_track(song: &Song, automation: i32) -> i32 {
        for (t, track) in song.playlist_tracks.iter().enumerate() {
            if track.lanes.iter().any(|l| l.automation == automation) {
                return t as i32;
            }
        }
        -1
    }

    fn song_end(song: &Song) -> i64 {
        let bar = song.bar_ticks();
        (bar * 4).max(if song.playlist.is_empty() { 0 } else { song.song_length() })
    }

    fn lane_for(song: &Song, track: i32, target: &AutomationTarget) -> i32 {
        if track < 0 || track as usize >= song.playlist_tracks.len() {
            return -1;
        }
        for l in &song.playlist_tracks[track as usize].lanes {
            if l.automation >= 0
                && (l.automation as usize) < song.automations.size()
                && song.automations[l.automation as usize].target == *target
            {
                return l.automation;
            }
        }
        -1
    }

    pub fn track_for(song: &Song, target: &AutomationTarget) -> i32 {
        let tracks = &song.playlist_tracks;
        for t in 0..tracks.len() as i32 {
            if lane_for(song, t, target) >= 0 {
                return t;
            }
        }
        let mut channel = -1;
        let mut insert = -1;
        match target.kind {
            AutomationTargetKind::ChannelVolume
            | AutomationTargetKind::ChannelPan
            | AutomationTargetKind::ChannelParam
            | AutomationTargetKind::ChannelAdjust => {
                channel = target.index;
                if channel >= 0 && (channel as usize) < song.channels.size() {
                    insert = song.channels[channel as usize].mixer_track;
                }
            }
            AutomationTargetKind::MixerVolume
            | AutomationTargetKind::MixerPan
            | AutomationTargetKind::EffectParam
            | AutomationTargetKind::EffectMix
            | AutomationTargetKind::MixerSend => insert = target.index,
            AutomationTargetKind::None
            | AutomationTargetKind::Tempo
            | AutomationTargetKind::Crossfader
            | AutomationTargetKind::VcaLevel
            | AutomationTargetKind::ModulatorMacro => {}
        }
        if channel >= 0 {
            for t in 0..tracks.len() as i32 {
                if tracks[t as usize].mode == PlaylistTrackMode::Instrument && tracks[t as usize].channel == channel {
                    return t;
                }
            }
        }
        if insert > 0 {
            for t in 0..tracks.len() as i32 {
                if tracks[t as usize].mode != PlaylistTrackMode::Unassigned && tracks[t as usize].mixer_track == insert {
                    return t;
                }
            }
        }
        for t in 0..MAX_TRACKS {
            if (t as usize) < tracks.len() && !tracks[t as usize].lanes.is_empty() {
                continue;
            }
            if !song.playlist.iter().any(|c| c.track == t) {
                return t;
            }
        }
        0
    }

    pub fn add_lane(song: &mut Song, track: i32, target: AutomationTarget, name: &str, value: f32) -> i32 {
        if !(0..MAX_TRACKS).contains(&track) {
            return -1;
        }
        if let existing = lane_for(song, track, &target) {
            if existing >= 0 {
                return existing;
            }
        }
        if song.playlist_tracks.len() <= track as usize {
            song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
        }
        let end = song_end(song);
        let mut a = Automation::default();
        a.name = name.to_string();
        a.target = target;
        a.points = crate::cowvector::CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value, tension: 0.0, mode: 0 },
            AutomationPoint { tick: end, value, tension: 0.0, mode: 0 },
        ]);
        song.automations.push(a);
        let index = song.automations.size() as i32 - 1;
        song.playlist_tracks[track as usize].lanes.push(AutomationLane { automation: index, height: 0 });
        song.playlist_tracks[track as usize].lanes_folded = false;
        index
    }

    pub fn remove_lane(song: &mut Song, track: i32, lane: i32) -> bool {
        if track < 0
            || track as usize >= song.playlist_tracks.len()
            || lane < 0
            || lane as usize >= song.playlist_tracks[track as usize].lanes.len()
        {
            return false;
        }
        let automation = song.playlist_tracks[track as usize].lanes[lane as usize].automation;
        song.remove_automation(automation);
        true
    }

    pub fn clip_to_lane(song: &mut Song, clip_index: i32, track: i32) -> i32 {
        if clip_index < 0 || clip_index as usize >= song.playlist.size() {
            return -1;
        }
        let clip = song.playlist[clip_index as usize].clone();
        if clip.kind != ClipKind::Automation
            || clip.automation < 0
            || clip.automation as usize >= song.automations.size()
            || clip.length <= 0
        {
            return -1;
        }
        let source = song.automations[clip.automation as usize].clone();
        let mut lane = lane_for(song, track, &source.target);
        if lane < 0 {
            lane = add_lane(song, track, source.target, &source.name, source.value_at(clip.offset as f64));
        }
        if lane < 0 {
            return -1;
        }

        let mut inside = Vec::new();
        inside.push(AutomationPoint { tick: clip.start, value: source.value_at(clip.offset as f64), tension: 0.0, mode: 0 });
        for p in source.points.iter() {
            if p.tick > clip.offset && p.tick < clip.offset + clip.length {
                inside.push(AutomationPoint {
                    tick: clip.start + p.tick - clip.offset,
                    value: p.value,
                    tension: p.tension,
                    mode: p.mode,
                });
            }
        }
        inside.push(AutomationPoint {
            tick: clip.end(),
            value: source.value_at((clip.offset + clip.length) as f64),
            tension: 0.0,
            mode: 0,
        });

        let before = song.automations[lane as usize].value_at(clip.start as f64 - 1.0);
        let after = song.automations[lane as usize].value_at(clip.end() as f64 + 1.0);
        {
            let points = song.automations.edit()[lane as usize].points.edit();
            points.retain(|p| !(p.tick >= clip.start && p.tick <= clip.end()));
            points.extend(inside);
            if clip.start > 0 && !points.iter().any(|p| p.tick == clip.start - 1) {
                points.push(AutomationPoint { tick: clip.start - 1, value: before, tension: 0.0, mode: 0 });
            }
            if !points.iter().any(|p| p.tick == clip.end() + 1) {
                points.push(AutomationPoint { tick: clip.end() + 1, value: after, tension: 0.0, mode: 0 });
            }
            points.sort_by_key(|p| p.tick);
        }
        song.playlist.edit().remove(clip_index as usize);
        lane
    }

    pub fn lane_to_clip(song: &mut Song, track: i32, lane: i32) -> i32 {
        if track < 0
            || track as usize >= song.playlist_tracks.len()
            || lane < 0
            || lane as usize >= song.playlist_tracks[track as usize].lanes.len()
        {
            return -1;
        }
        let automation = song.playlist_tracks[track as usize].lanes[lane as usize].automation;
        song.playlist_tracks[track as usize].lanes.remove(lane as usize);
        if automation < 0 || automation as usize >= song.automations.size() {
            return -1;
        }
        let end = {
            let points = &song.automations[automation as usize].points;
            song_end(song).max(points.back().map(|p| p.tick).unwrap_or(0))
        };
        let mut clip = Clip::default();
        clip.kind = ClipKind::Automation;
        clip.automation = automation;
        clip.start = 0;
        clip.length = end.max(1);
        clip.track = 0;
        let busy = |song: &Song, t: i32| {
            if (t as usize) < song.playlist_tracks.len()
                && song.playlist_tracks[t as usize].mode == PlaylistTrackMode::Instrument
            {
                return true;
            }
            song.playlist.iter().any(|c| c.track == t && c.start < clip.length && c.end() > 0)
        };
        while busy(song, clip.track) {
            clip.track += 1;
        }
        song.playlist.push(clip);
        song.playlist.size() as i32 - 1
    }

    pub fn lanes_to_clips(song: &mut Song) -> i32 {
        let mut n = 0;
        let mut t = 0;
        while t < song.playlist_tracks.len() as i32 {
            while !song.playlist_tracks[t as usize].lanes.is_empty() {
                if lane_to_clip(song, t, 0) >= 0 {
                    n += 1;
                }
            }
            t += 1;
        }
        n
    }
}

// ---- Linking Playlist tracks to mixer tracks ----------------------------------------

pub mod autolink {
    use super::trackmodes;
    use super::*;

    // MixerOps::swapTracks' essential half: the two inserts exchange places and every reference
    // follows, then a default name follows its position.
    // shortcut: the plugin-side references (patcher outputs, Fruity Send parameters, FL export
    // origins, soundfont / Voltage Controller state) are remapped by MixerOps when that module
    // lands; the Song-side ones are done here.
    fn swap_tracks(song: &mut Song, a: i32, b: i32) {
        if a == b || a <= 0 || b <= 0 || a as usize >= song.mixer.size() || b as usize >= song.mixer.size() {
            return;
        }
        song.mixer.edit().swap(a as usize, b as usize);
        for (now, was) in [(a, b), (b, a)] {
            let name = &mut song.mixer.edit()[now as usize].name;
            if *name == format!("Insert {was}") {
                *name = format!("Insert {now}");
            }
        }
        let map = |t: i32| if t == a { b } else if t == b { a } else { t };

        for c in song.channels.edit() {
            c.mixer_track = map(c.mixer_track).max(0);
        }
        for vca in &mut song.vcas {
            for m in &mut vca.members {
                *m = map(*m);
            }
            vca.members.retain(|&m| m > 0);
            vca.members.sort();
        }
        for pt in &mut song.playlist_tracks {
            if pt.mixer_track > 0 {
                pt.mixer_track = map(pt.mixer_track);
            }
        }
        for track in song.mixer.edit() {
            for send in &mut track.sends {
                send.target = map(send.target);
            }
            track.sends.retain(|s| s.target > 0);
            for slot in track.effects.edit() {
                for source in [&mut slot.sidechain, &mut slot.sidechain2] {
                    if *source > 0 {
                        *source = map(*source);
                    }
                }
                for send in &mut slot.send_tracks {
                    if *send > 0 {
                        *send = map(*send).max(0);
                    }
                }
                for t in &mut slot.patcher.output_tracks {
                    if *t > 0 {
                        *t = map(*t).max(0);
                    }
                }
            }
        }
        for a in song.automations.edit() {
            match a.target.kind {
                AutomationTargetKind::MixerVolume
                | AutomationTargetKind::MixerPan
                | AutomationTargetKind::EffectParam
                | AutomationTargetKind::EffectMix
                | AutomationTargetKind::MixerSend => a.target.index = map(a.target.index),
                _ => {}
            }
        }
        for v in &mut song.initial_values {
            if matches!(
                v.target.kind,
                AutomationTargetKind::MixerVolume
                    | AutomationTargetKind::MixerPan
                    | AutomationTargetKind::EffectParam
                    | AutomationTargetKind::EffectMix
                    | AutomationTargetKind::MixerSend
            ) {
                v.target.index = map(v.target.index);
            }
        }
    }

    fn linked_to_another_track(song: &Song, mixer: i32, track: i32) -> bool {
        (0..song.playlist_tracks.len() as i32).any(|i| i != track && linked_insert_of(song, i) == mixer)
    }

    fn add_once(v: &mut Vec<i32>, x: i32) {
        if !v.contains(&x) {
            v.push(x);
        }
    }

    fn contains(v: &[i32], x: i32) -> bool {
        v.contains(&x)
    }

    fn channels_by_track(song: &Song) -> Vec<Vec<i32>> {
        let mut out = vec![Vec::new(); MAX_TRACKS as usize];
        let mut pattern_channels: Vec<Vec<i32>> = vec![Vec::new(); song.patterns.len()];
        let mut gathered = vec![false; song.patterns.len()];
        let channels = song.channels.size() as i32;
        for_each_clip_list_ref(song, |clips| {
            for c in clips {
                if c.track < 0 || c.track >= MAX_TRACKS {
                    continue;
                }
                let t = &mut out[c.track as usize];
                match c.kind {
                    ClipKind::Audio => {
                        if c.channel >= 0 && c.channel < channels {
                            add_once(t, c.channel);
                        }
                    }
                    ClipKind::Pattern => {
                        if c.pattern < 0 || c.pattern as usize >= song.patterns.len() {
                            continue;
                        }
                        let p = c.pattern as usize;
                        if !gathered[p] {
                            gathered[p] = true;
                            for n in song.patterns[p].notes.iter() {
                                if n.channel >= 0 && n.channel < channels {
                                    add_once(&mut pattern_channels[p], n.channel);
                                }
                            }
                        }
                        for &ch in &pattern_channels[p] {
                            add_once(t, ch);
                        }
                    }
                    ClipKind::Automation => {}
                }
            }
        });
        out
    }

    fn homes_from(song: &Song, by_track: &[Vec<i32>]) -> Vec<i32> {
        let mut homes = vec![-1; song.channels.size()];
        for t in 0..MAX_TRACKS {
            for &c in &by_track[t as usize] {
                if homes[c as usize] < 0 {
                    homes[c as usize] = t;
                }
            }
        }
        homes
    }

    fn valid_insert(song: &Song, m: i32) -> bool {
        m > 0 && (m as usize) < song.mixer.size()
    }

    fn route_of(song: &Song, channel: i32) -> i32 {
        let m = song.channels[channel as usize].mixer_track;
        if valid_insert(song, m) { m } else { 0 }
    }

    fn receives_sends(song: &Song, mixer: i32) -> bool {
        (1..song.mixer.size() as i32).any(|from| {
            from != mixer && song.mixer[from as usize].sends.iter().any(|s| s.target == mixer)
        })
    }

    fn exclusive_to(song: &Song, mixer: i32, track: i32, homes: &[i32]) -> bool {
        if !valid_insert(song, mixer)
            || receives_sends(song, mixer)
            || linked_to_another_track(song, mixer, track)
            || song.session.reserved_for_other(true, mixer)
        {
            return false;
        }
        for c in 0..song.channels.size() {
            if song.channels[c].mixer_track == mixer && homes[c] >= 0 && homes[c] != track {
                return false;
            }
        }
        true
    }

    fn free_for(song: &Song, mixer: i32, track: i32, homes: &[i32]) -> bool {
        is_neutral(song, mixer) && exclusive_to(song, mixer, track, homes)
    }

    fn free_insert_besides(song: &mut Song, mixer: i32) -> i32 {
        for m in mixer + 1..song.mixer.size() as i32 {
            if is_neutral_free(song, m) {
                return m;
            }
        }
        for m in 1..mixer {
            if is_neutral_free(song, m) {
                return m;
            }
        }
        trackmodes::add_mixer_track(song)
    }

    fn insert_name(song: &Song, m: i32) -> String {
        if trackmodes::has_own_name(song, m) {
            song.mixer[m as usize].name.clone()
        } else {
            String::new()
        }
    }

    fn note(report: Option<&mut Report>, change: Change) {
        if let Some(report) = report {
            report.changes.push(change);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pair_track(
        song: &mut Song,
        track: i32,
        homes: &[i32],
        content: &[i32],
        only: &[i32],
        follow: bool,
        mut report: Option<&mut Report>,
    ) -> bool {
        let n = track + 1;
        if n >= MAX_MIXER_TRACKS || song.session.reserved_for_other(true, n) {
            return false;
        }
        let own: Vec<i32> = (0..homes.len() as i32)
            .filter(|&c| homes[c as usize] == track && (only.is_empty() || contains(only, c)))
            .collect();
        if own.is_empty() {
            return false;
        }

        let mixer_before = song.mixer.size();
        while song.mixer.size() as i32 <= n {
            if trackmodes::add_mixer_track(song) < 0 {
                song.mixer.resize(mixer_before, MixerTrack::default());
                return false;
            }
        }

        let routes = |song: &Song| {
            let mut s = Vec::new();
            for &c in &own {
                add_once(&mut s, route_of(song, c));
            }
            s
        };
        let mut from = routes(song);
        let linked = linked_insert_of(song, track);

        // 2. what lives at insert N and is not this track's moves to a free insert (a swap)
        if !contains(&from, n) && linked != n && !free_for(song, n, track, homes) {
            let away = free_insert_besides(song, n);
            if away <= 0 || away == n {
                return false;
            }
            note(report.as_deref_mut(), Change {
                kind: ChangeKind::MoveInsert,
                track: -1,
                channel: -1,
                from: n,
                to: away,
                name: insert_name(song, n),
                changes_sound: false,
            });
            swap_tracks(song, n, away);
            from = routes(song);
        }

        // 3. the track's content all goes through one insert with settings of its own
        if from.len() == 1
            && from[0] != n
            && from[0] > 0
            && exclusive_to(song, from[0], track, homes)
            && (!is_neutral(song, from[0]) || from[0] == linked || trackmodes::has_own_name(song, from[0]))
        {
            let f = from[0];
            note(report.as_deref_mut(), Change {
                kind: ChangeKind::MoveInsert,
                track,
                channel: -1,
                from: f,
                to: n,
                name: insert_name(song, f),
                changes_sound: false,
            });
            swap_tracks(song, f, n);
            from = routes(song);
        }

        // 4. the rest goes into insert N
        let into_n = is_neutral(song, n);
        let mut bussed = Vec::new();
        for &c in &own {
            let m = route_of(song, c);
            if m == n || contains(&bussed, m) {
                continue;
            }
            if m > 0 && !is_neutral(song, m) && exclusive_to(song, m, track, homes) && song.can_route(m, n) {
                note(report.as_deref_mut(), Change {
                    kind: ChangeKind::RouteInsert,
                    track,
                    channel: -1,
                    from: m,
                    to: n,
                    name: insert_name(song, m),
                    changes_sound: !into_n,
                });
                if follow && !into_n {
                    continue;
                }
                let level = song.mixer[m as usize].master_level;
                song.mixer.edit()[m as usize].to_master = false;
                song.set_route(m, n, true, level);
                bussed.push(m);
                continue;
            }
            let changes_sound = !into_n || (m > 0 && !is_neutral(song, m));
            if follow && changes_sound {
                continue;
            }
            note(report.as_deref_mut(), Change {
                kind: ChangeKind::RouteChannel,
                track,
                channel: c,
                from: m,
                to: n,
                name: song.channels[c as usize].name.clone(),
                changes_sound,
            });
            song.channels.edit()[c as usize].mixer_track = n;
        }

        if follow
            && linked != n
            && !own.iter().any(|&c| route_of(song, c) == n || contains(&bussed, route_of(song, c)))
        {
            return false;
        }

        // 5. the link
        if song.playlist_tracks.len() <= track as usize {
            song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
        }
        for i in 0..song.playlist_tracks.len() as i32 {
            if i != track && linked_insert_of(song, i) == n {
                trackmodes::unassign(song, i);
            }
        }
        let was_linked = song.playlist_tracks[track as usize].mode != PlaylistTrackMode::Unassigned && linked == n;
        let single = content.len() == 1
            && own.len() == 1
            && content[0] == own[0]
            && route_of(song, own[0]) == n
            && trackmodes::can_be_instrument_track(song, own[0]);
        if single {
            for other in trackmodes::instrument_tracks_of(song, own[0]) {
                if other != track {
                    trackmodes::unassign(song, other);
                }
            }
            let t = &mut song.playlist_tracks[track as usize];
            t.mode = PlaylistTrackMode::Instrument;
            t.channel = own[0];
        } else {
            let t = &mut song.playlist_tracks[track as usize];
            t.mode = PlaylistTrackMode::Audio;
            t.channel = -1;
        }
        song.playlist_tracks[track as usize].mixer_track = n;

        // 6. one name and colour
        let mut track_name = song.playlist_tracks[track as usize].name.clone();
        let mut track_colour = song.playlist_tracks[track as usize].colour;
        if track_name.is_empty() && trackmodes::has_own_name(song, n) {
            track_name = song.mixer[n as usize].name.clone();
        } else if track_name.is_empty() && own.len() == 1 && content.len() == 1 {
            track_name = song.channels[own[0] as usize].name.clone();
        }
        if !track_name.is_empty() {
            song.mixer.edit()[n as usize].name = track_name.clone();
        }
        if track_colour == 0 {
            track_colour = song.mixer[n as usize].colour;
            song.playlist_tracks[track as usize].colour = track_colour;
        } else {
            song.mixer.edit()[n as usize].colour = track_colour;
        }
        if !was_linked {
            note(report.as_deref_mut(), Change {
                kind: ChangeKind::LinkTrack,
                track,
                channel: if single { own[0] } else { -1 },
                from: -1,
                to: n,
                name: track_name,
                changes_sound: false,
            });
        }
        !was_linked
    }

    pub fn linked_insert_of(song: &Song, track: i32) -> i32 {
        if track < 0 || track as usize >= song.playlist_tracks.len() {
            return -1;
        }
        let t = &song.playlist_tracks[track as usize];
        match t.mode {
            PlaylistTrackMode::Audio => t.mixer_track,
            PlaylistTrackMode::Instrument => {
                if t.channel >= 0 && (t.channel as usize) < song.channels.size() {
                    song.channels[t.channel as usize].mixer_track
                } else {
                    t.mixer_track
                }
            }
            PlaylistTrackMode::Unassigned => -1,
        }
    }

    pub fn other_inserts_on_track(song: &Song, track: i32, insert: i32) -> Vec<i32> {
        let mut out = Vec::new();
        let mut add = |channel: i32| {
            if channel < 0 || channel as usize >= song.channels.size() {
                return;
            }
            let m = song.channels[channel as usize].mixer_track;
            if m != insert && !out.contains(&m) {
                out.push(m);
            }
        };
        let mut seen = vec![false; song.patterns.len()];
        for clip in song.playlist.iter() {
            if clip.track != track || clip.length <= 0 {
                continue;
            }
            match clip.kind {
                ClipKind::Audio => add(clip.channel),
                ClipKind::Pattern => {
                    if clip.pattern >= 0
                        && (clip.pattern as usize) < song.patterns.len()
                        && !seen[clip.pattern as usize]
                    {
                        seen[clip.pattern as usize] = true;
                        for n in song.patterns[clip.pattern as usize].notes.iter() {
                            add(n.channel);
                        }
                    }
                }
                ClipKind::Automation => {}
            }
        }
        out.sort();
        out
    }

    pub fn is_neutral(song: &Song, mixer: i32) -> bool {
        if !valid_insert(song, mixer) {
            return false;
        }
        let m = &song.mixer[mixer as usize];
        let plain = MixerTrack::default();
        m.effects.is_empty()
            && m.volume == plain.volume
            && m.pan == plain.pan
            && !m.muted
            && !m.solo
            && m.to_master
            && m.master_level == plain.master_level
            && m.stereo == plain.stereo
            && !m.invert_phase
            && !m.swap_channels
            && m.sends.is_empty()
            && m.eq == plain.eq
            && m.latency_ms == plain.latency_ms
            && m.output_channel == plain.output_channel
            && m.input_channel < 0
    }

    pub fn is_neutral_free(song: &Song, mixer: i32) -> bool {
        if !is_neutral(song, mixer)
            || song.session.reserved_for_other(true, mixer)
            || linked_to_another_track(song, mixer, -1)
            || receives_sends(song, mixer)
        {
            return false;
        }
        !song.channels.iter().any(|c| c.mixer_track == mixer)
    }

    pub fn home_tracks(song: &Song) -> Vec<i32> {
        homes_from(song, &channels_by_track(song))
    }

    pub fn repeated_tracks(song: &Song) -> Vec<i32> {
        let by_track = channels_by_track(song);
        let homes = homes_from(song, &by_track);
        let mut out = vec![-1; MAX_TRACKS as usize];
        for t in 0..MAX_TRACKS as usize {
            let played = &by_track[t];
            if played.is_empty() || played.iter().any(|&c| homes[c as usize] == t as i32) {
                continue;
            }
            out[t] = homes[played[0] as usize];
        }
        out
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum ChangeKind {
        #[default]
        LinkTrack,
        MoveInsert,
        RouteInsert,
        RouteChannel,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Change {
        pub kind: ChangeKind,
        pub track: i32,
        pub channel: i32,
        pub from: i32,
        pub to: i32,
        pub name: String,
        pub changes_sound: bool,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Report {
        pub changes: Vec<Change>,
        pub repeats: Vec<(i32, i32)>,
    }

    impl Report {
        pub fn changes_routing(&self) -> bool {
            self.changes.iter().any(|c| c.kind != ChangeKind::LinkTrack)
        }
        pub fn changes_sound(&self) -> bool {
            self.changes.iter().any(|c| c.changes_sound)
        }
    }

    pub fn set_on(song: &mut Song, on: bool, mut report: Option<&mut Report>) -> i32 {
        song.link_tracks_to_mixer = on;
        if !on {
            return 0;
        }
        let by_track = channels_by_track(song);
        let homes = homes_from(song, &by_track);
        let mut linked = 0;
        for t in 0..MAX_TRACKS {
            if pair_track(song, t, &homes, &by_track[t as usize], &[], false, report.as_deref_mut()) {
                linked += 1;
            }
        }
        if let Some(report) = report.as_deref_mut() {
            let repeats = repeated_tracks(song);
            for t in 0..MAX_TRACKS {
                if repeats[t as usize] >= 0 {
                    report.repeats.push((t, repeats[t as usize]));
                }
            }
        }
        linked
    }

    pub fn plan_on(song: &Song) -> Report {
        let mut copy = song.clone();
        let mut report = Report::default();
        set_on(&mut copy, true, Some(&mut report));
        report
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct SnapshotPair {
        pub track: i32,
        pub mixer: i32,
        pub track_name: String,
        pub track_colour: u32,
        pub insert_name: String,
        pub insert_colour: u32,
        pub track_muted: bool,
        pub insert_muted: bool,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Snapshot {
        pub on: bool,
        pub homes: Vec<i32>,
        pub pairs: Vec<SnapshotPair>,
    }

    pub fn snapshot(song: &Song) -> Snapshot {
        let mut s = Snapshot { on: song.link_tracks_to_mixer, ..Default::default() };
        if !s.on {
            return s;
        }
        s.homes = home_tracks(song);
        for t in 0..song.playlist_tracks.len() as i32 {
            let m = linked_insert_of(song, t);
            if valid_insert(song, m) {
                let pt = &song.playlist_tracks[t as usize];
                let mt = &song.mixer[m as usize];
                s.pairs.push(SnapshotPair {
                    track: t,
                    mixer: m,
                    track_name: pt.name.clone(),
                    track_colour: pt.colour,
                    insert_name: mt.name.clone(),
                    insert_colour: mt.colour,
                    track_muted: pt.muted,
                    insert_muted: mt.muted,
                });
            }
        }
        s
    }

    pub fn follow_mutes(song: &mut Song, before: &Snapshot) -> i32 {
        if !song.link_tracks_to_mixer || !before.on {
            return 0;
        }
        let mut followed = 0;
        for p in &before.pairs {
            if linked_insert_of(song, p.track) != p.mixer || !valid_insert(song, p.mixer) {
                continue;
            }
            let insert_muted = song.mixer[p.mixer as usize].muted;
            let track_muted = song.playlist_tracks[p.track as usize].muted;
            if insert_muted != p.insert_muted && track_muted == p.track_muted && track_muted != insert_muted {
                song.playlist_tracks[p.track as usize].muted = insert_muted;
                followed += 1;
            }
        }
        followed
    }

    pub fn follow_new_content(song: &mut Song, before: &Snapshot) -> i32 {
        if !song.link_tracks_to_mixer || !before.on {
            return 0;
        }
        for p in &before.pairs {
            if linked_insert_of(song, p.track) != p.mixer || !valid_insert(song, p.mixer) {
                continue;
            }
            let t = &song.playlist_tracks[p.track as usize];
            let track_changed = t.name != p.track_name || t.colour != p.track_colour;
            let m = &song.mixer[p.mixer as usize];
            let insert_changed = m.name != p.insert_name || m.colour != p.insert_colour;
            if track_changed && !insert_changed {
                let (name, colour) = {
                    let t = &song.playlist_tracks[p.track as usize];
                    (if t.name.is_empty() { format!("Insert {}", p.mixer) } else { t.name.clone() }, t.colour)
                };
                let m = &mut song.mixer.edit()[p.mixer as usize];
                m.name = name;
                m.colour = colour;
            } else if insert_changed && !track_changed {
                let (name, colour) = {
                    let m = &song.mixer[p.mixer as usize];
                    (if trackmodes::has_own_name(song, p.mixer) { m.name.clone() } else { String::new() }, m.colour)
                };
                let t = &mut song.playlist_tracks[p.track as usize];
                t.name = name;
                t.colour = colour;
            }
        }

        let by_track = channels_by_track(song);
        let homes = homes_from(song, &by_track);
        let mut fresh: Vec<Vec<i32>> = vec![Vec::new(); MAX_TRACKS as usize];
        for c in 0..homes.len() as i32 {
            let t = homes[c as usize];
            let was = if (c as usize) < before.homes.len() { before.homes[c as usize] } else { -1 };
            if t >= 0 && (was < 0 || (was != t && route_of(song, c) == was + 1 && linked_insert_of(song, was) == was + 1)) {
                fresh[t as usize].push(c);
            }
        }
        let mut linked = 0;
        for t in 0..MAX_TRACKS {
            if fresh[t as usize].is_empty() {
                continue;
            }
            let had = before.homes.contains(&t);
            let link = linked_insert_of(song, t);
            if link < 0 && had {
                continue;
            }
            if link >= 0 && link != t + 1 {
                continue;
            }
            let content = fresh[t as usize].clone();
            if pair_track(song, t, &homes, &by_track[t as usize], &content, true, None) {
                linked += 1;
            }
        }
        linked
    }

    pub fn match_linked_colours(song: &mut Song) -> i32 {
        if !song.link_tracks_to_mixer {
            return 0;
        }
        let mut changed = 0;
        for t in 0..song.playlist_tracks.len() as i32 {
            let m = linked_insert_of(song, t);
            if !valid_insert(song, m) {
                continue;
            }
            let track_colour = song.playlist_tracks[t as usize].colour;
            let insert_colour = song.mixer[m as usize].colour;
            if track_colour == insert_colour || (track_colour != 0 && insert_colour != 0) {
                continue;
            }
            if track_colour == 0 {
                song.playlist_tracks[t as usize].colour = insert_colour;
            } else {
                song.mixer.edit()[m as usize].colour = track_colour;
            }
            changed += 1;
        }
        changed
    }

    pub fn paired_take_track(song: &Song, insert: i32) -> i32 {
        let track = insert - 1;
        if !song.link_tracks_to_mixer || insert <= 0 || insert as usize >= song.mixer.size() || track >= MAX_TRACKS {
            return -1;
        }
        if (track as usize) < song.playlist_tracks.len() {
            let t = &song.playlist_tracks[track as usize];
            if t.mode != PlaylistTrackMode::Unassigned || t.grouped {
                return -1;
            }
        }
        let mut used = false;
        for_each_clip_list_ref(song, |clips| {
            used = used || clips.iter().any(|c| c.track == track);
        });
        if used { -1 } else { track }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::song::channel::ChannelDef;
        use crate::song::pattern::Pattern;
        use crate::song::note::Note;

        fn setup() -> Song {
            let mut s = Song::default();
            s.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(4));
            s
        }

        #[test]
        fn homes_follow_the_first_track() {
            let mut s = setup();
            s.channels.push(ChannelDef::default());
            s.channels.push(ChannelDef::default());
            s.patterns.push(Pattern {
                notes: crate::cowvector::CowVector::from_vec(vec![Note { channel: 0, ..Default::default() }]),
                ..Default::default()
            });
            s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 2, ..Default::default() });
            s.playlist.push(Clip { kind: ClipKind::Audio, channel: 1, track: 5, ..Default::default() });
            s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 3, ..Default::default() });
            let homes = home_tracks(&s);
            assert_eq!(homes, vec![2, 5]);
            let repeats = repeated_tracks(&s);
            assert_eq!(repeats[3], 2);
            assert_eq!(repeats[2], -1);
        }

        #[test]
        fn pairing_links_a_track_to_its_insert() {
            let mut s = setup();
            s.channels.push(ChannelDef::default());
            s.patterns.push(Pattern {
                notes: crate::cowvector::CowVector::from_vec(vec![Note { channel: 0, ..Default::default() }]),
                ..Default::default()
            });
            s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 1, ..Default::default() });
            let report = plan_on(&s);
            assert!(report.changes.iter().any(|c| c.kind == ChangeKind::RouteChannel));
            let n = set_on(&mut s, true, None);
            assert_eq!(n, 1);
            assert!(s.link_tracks_to_mixer);
            // track 1 (its insert 2) is an instrument track of the only generator
            assert_eq!(s.playlist_tracks[1].mode, PlaylistTrackMode::Instrument);
            assert_eq!(s.playlist_tracks[1].mixer_track, 2);
            assert_eq!(s.channels[0].mixer_track, 2);
        }

        #[test]
        fn switching_off_keeps_the_links() {
            let mut s = setup();
            s.channels.push(ChannelDef::default());
            s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, track: 0, ..Default::default() });
            set_on(&mut s, true, None);
            let linked = linked_insert_of(&s, 0);
            assert_eq!(linked, 1);
            set_on(&mut s, false, None);
            assert!(!s.link_tracks_to_mixer);
            assert_eq!(linked_insert_of(&s, 0), linked);
        }

        #[test]
        fn snapshot_follows_names_mutes_and_new_content() {
            let mut s = setup();
            s.channels.push(ChannelDef::default());
            s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, track: 0, ..Default::default() });
            set_on(&mut s, true, None);
            let before = snapshot(&s);
            // rename the insert: the track follows
            s.mixer.edit()[1].name = "drums".into();
            follow_new_content(&mut s, &before);
            assert_eq!(s.playlist_tracks[0].name, "drums");
            // mute the insert: the track follows
            let before = snapshot(&s);
            s.mixer.edit()[1].muted = true;
            assert_eq!(follow_mutes(&mut s, &before), 1);
            assert!(s.playlist_tracks[0].muted);
            // a colour only one side has is copied
            s.playlist_tracks[0].colour = 0xff00ff00;
            s.mixer.edit()[1].colour = 0;
            assert_eq!(match_linked_colours(&mut s), 1);
            assert_eq!(s.mixer[1].colour, 0xff00ff00);
        }

        #[test]
        fn paired_take_track_only_takes_a_free_unassigned_track() {
            let mut s = setup();
            s.link_tracks_to_mixer = true;
            assert_eq!(paired_take_track(&s, 2), 1);
            s.playlist.push(Clip { track: 1, ..Default::default() });
            assert_eq!(paired_take_track(&s, 2), -1);
            s.playlist.clear();
            s.playlist_tracks.resize(2, PlaylistTrack::default());
            s.playlist_tracks[1].grouped = true;
            assert_eq!(paired_take_track(&s, 2), -1);
        }

        #[test]
        fn other_inserts_and_neutrality() {
            let mut s = setup();
            s.channels.push(ChannelDef { mixer_track: 3, ..Default::default() });
            s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, track: 1, length: 10, ..Default::default() });
            assert_eq!(other_inserts_on_track(&s, 1, 1), vec![3]);
            assert!(is_neutral(&s, 1));
            assert!(!is_neutral(&s, 0)); // (the Master is not an insert)
            s.mixer.edit()[1].volume = 0.5;
            assert!(!is_neutral_free(&s, 1));
        }
    }
}

/// Clone selected Playlist tracks. Port of the `pltracks` parts of `core/PlaylistTrackOps.{h,cpp}`
/// (uniqueTrackName, tracksToClone, cloneTracks).
pub mod pltracks {
    use super::*;
    use super::super::noteedit;
    use super::super::rackops;
    use std::collections::BTreeMap;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CloneOptions {
        pub patterns: bool,
        pub audio_clips: bool,
        pub automations: bool,
        pub effects: bool,
        pub routing: bool,
        pub grouped_tracks: bool,
    }

    impl Default for CloneOptions {
        fn default() -> Self {
            Self { patterns: true, audio_clips: true, automations: true, effects: true, routing: false, grouped_tracks: false }
        }
    }

    /// FL's unique track name: `base`, else "base 2", "base 3"... the first no other track has.
    pub fn unique_track_name(song: &Song, base: &str, except: i32) -> String {
        let taken = |name: &str| {
            song.playlist_tracks.iter().enumerate().any(|(t, tr)| t as i32 != except && tr.name == name)
        };
        if !taken(base) {
            return base.to_string();
        }
        for n in 2.. {
            let name = format!("{base} {n}");
            if !taken(&name) {
                return name;
            }
        }
        unreachable!()
    }

    /// The tracks to clone: `selected` grown by the members of the groups whose header is selected when grouped_tracks.
    pub fn tracks_to_clone(song: &Song, mut selected: Vec<i32>, grouped_tracks: bool) -> Vec<i32> {
        if grouped_tracks {
            let chosen = selected.clone();
            for t in chosen {
                if noteedit::is_group_header(song, t) {
                    selected.extend(noteedit::group_members(song, t));
                }
            }
        }
        selected.sort();
        selected.dedup();
        selected.retain(|t| *t >= 0);
        selected
    }

    fn any_clip_on(song: &Song, track: i32) -> bool {
        song.playlist.iter().any(|c| c.track == track)
    }

    /// Clones `tracks` (sorted) right under the last one (after its group); each clone keeps the colour, the locks,
    /// the mute and the grouping, gets the name made unique and the clips of the ticked kinds. Audio tracks get a new
    /// mixer track (its effects / sends copied when ticked), instrument tracks a clone of their channel.
    /// Returns the first clone's index, or -1 when every track is empty ("Nothing to clone").
    pub fn clone_tracks(song: &mut Song, tracks: &[i32], options: CloneOptions) -> i32 {
        if tracks.is_empty() {
            return -1;
        }
        let all_empty = tracks.iter().all(|&t| {
            let info = if t >= 0 && (t as usize) < song.playlist_tracks.len() {
                Some(&song.playlist_tracks[t as usize])
            } else {
                None
            };
            !any_clip_on(song, t)
                && info.is_none_or(|i| i.name.is_empty() && i.colour == 0 && i.mode == PlaylistTrackMode::Unassigned)
        });
        if all_empty {
            return -1;
        }
        let mut at = *tracks.last().unwrap() + 1;
        while (at as usize) < song.playlist_tracks.len() && song.playlist_tracks[at as usize].grouped {
            at += 1;
        }
        let first_clone = at;
        for &from in tracks {
            noteedit::insert_track(song, at);
            let info = if from >= 0 && (from as usize) < song.playlist_tracks.len() {
                song.playlist_tracks[from as usize].clone()
            } else {
                PlaylistTrack::default()
            };
            let mut clone = PlaylistTrack::default();
            clone.colour = info.colour;
            clone.locked_to_content = info.locked_to_content;
            clone.icon = info.icon;
            clone.locked_height = info.locked_height;
            clone.height = info.height;
            clone.muted = info.muted;
            clone.performance = info.performance.clone();
            clone.grouped = info.grouped && at > 0;
            clone.nest = if clone.grouped { info.nest } else { 0 };
            if (at as usize) < song.playlist_tracks.len() {
                song.playlist_tracks[at as usize] = clone;
            }
            if !info.name.is_empty() && (at as usize) < song.playlist_tracks.len() {
                let name = unique_track_name(song, &info.name.clone(), at);
                song.playlist_tracks[at as usize].name = name;
            }
            let mut new_channel = -1;
            if info.mode == PlaylistTrackMode::Audio && trackmodes::make_audio_track(song, at) {
                let mixer = song.playlist_tracks[at as usize].mixer_track;
                if mixer > 0 && info.mixer_track > 0 && (mixer as usize) < song.mixer.size() && (info.mixer_track as usize) < song.mixer.size() {
                    // (the mixer is a CowVector; copy the chosen halves)
                    let (effects, sends, to_master) = {
                        let s = &song.mixer[info.mixer_track as usize];
                        (s.effects.clone(), s.sends.clone(), s.to_master)
                    };
                    if options.effects {
                        song.mixer.edit()[mixer as usize].effects = effects;
                    }
                    if options.routing {
                        song.mixer.edit()[mixer as usize].sends = sends;
                        song.mixer.edit()[mixer as usize].to_master = to_master;
                    }
                }
            } else if info.mode == PlaylistTrackMode::Instrument && info.channel >= 0 && (info.channel as usize) < song.channels.size() {
                new_channel = rackops::clone_channel(song, info.channel);
                if new_channel >= 0 {
                    trackmodes::make_instrument_track(song, at, new_channel);
                }
            }
            let mut copies: Vec<Clip> = Vec::new();
            let mut pattern_for: BTreeMap<i32, i32> = BTreeMap::new();
            for c in song.playlist.iter() {
                if c.track != from {
                    continue;
                }
                if (c.kind == ClipKind::Pattern && !options.patterns)
                    || (c.kind == ClipKind::Audio && !options.audio_clips)
                    || (c.kind == ClipKind::Automation && !options.automations)
                {
                    continue;
                }
                let mut copy = c.clone();
                copy.track = at;
                copies.push(copy);
            }
            if new_channel >= 0 {
                for c in copies.iter_mut() {
                    if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len() {
                        let p = c.pattern;
                        let mapped = *pattern_for.entry(p).or_insert_with(|| {
                            let mut pat = song.patterns[p as usize].clone();
                            for n in pat.notes.edit().iter_mut() {
                                if n.channel == info.channel {
                                    n.channel = new_channel;
                                }
                            }
                            if (new_channel as usize) < song.channels.size() {
                                pat.name = song.channels[new_channel as usize].name.clone();
                            }
                            song.patterns.push(pat);
                            (song.patterns.len() - 1) as i32
                        });
                        c.pattern = mapped;
                    }
                }
            }
            let first_copy = song.playlist.size() as i32;
            for copy in copies {
                song.playlist.push(copy);
            }
            if info.mode == PlaylistTrackMode::Audio {
                let touched: Vec<i32> = (first_copy..song.playlist.size() as i32)
                    .filter(|&i| song.playlist[i as usize].kind == ClipKind::Audio)
                    .collect();
                if !touched.is_empty() {
                    trackmodes::follow_audio_tracks(song, &touched, true);
                }
            }
            at += 1;
        }
        noteedit::normalize_folders(song);
        first_clone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::channel::ChannelDef;
    use crate::song::meter::PPQ;
    use crate::song::project::PlayMode;

    fn clip(track: i32, start: i64, length: i64) -> Clip {
        Clip { track, start, length, ..Default::default() }
    }

    #[test]
    fn clip_properties_read_and_apply() {
        let mut s = Song::default();
        s.patterns.push(crate::song::pattern::Pattern { name: "kick".into(), colour: 0xff112233, ..Default::default() });
        s.playlist.push(clip(2, 10, 100));
        let mut p = clipprops::Props::default();
        assert!(clipprops::read(&s, 0, &mut p));
        assert_eq!((p.name.as_str(), p.source, p.colour), ("kick", 0, 0xff112233));
        p.start = -5;
        p.length = 0;
        p.offset = -3;
        p.track = 900;
        p.name = "snare".into();
        assert!(clipprops::apply(&mut s, 0, &p));
        let c = &s.playlist[0];
        assert_eq!((c.start, c.length, c.offset, c.track), (0, 1, 0, 499));
        assert_eq!(s.patterns[0].name, "snare");
        assert!(!clipprops::apply(&mut s, 9, &p));
    }

    #[test]
    fn clip_mute_and_gain() {
        let mut s = Song::default();
        s.playlist.push(Clip { kind: ClipKind::Audio, gain: 2.0, ..Default::default() });
        s.playlist.push(Clip::default());
        clipprops::change_mute(&mut s, &[0, 1], clipprops::MuteChange::Flip);
        assert!(s.playlist[0].muted && s.playlist[1].muted);
        clipprops::change_gain(&mut s, &[0, 1], 2.0, true);
        assert_eq!(s.playlist[0].gain, 4.0); // (clamped)
        assert_eq!(s.playlist[1].gain, 1.0); // (not an audio clip)
    }

    #[test]
    fn position_text_round_trips() {
        let m = Meter::new(6, 8);
        let ppq = PPQ as i64;
        let tick = 3 * m.bar() + m.beat() + 5;
        assert_eq!(clipprops::parse_position(&clipprops::format_position(tick, m), m), tick);
        assert_eq!(clipprops::format_position(0, m), "1:1:000");
        assert_eq!(clipprops::format_length(0, m), "0:0:000");
        assert_eq!(clipprops::parse_position("1:7:000", m), -1);
        assert_eq!(clipprops::parse_length("2:0:000", m), 2 * m.bar());
    }

    #[test]
    fn cut_at_song_position() {
        let bar = PPQ as i64 * 4;
        let clips = vec![clip(0, 0, 4 * bar), clip(1, 0, 4 * bar), clip(2, 2 * bar, 4 * bar)];
        assert_eq!(splitat::clips_at(&clips, &[1], 2 * bar), vec![1]);
        assert_eq!(splitat::clips_at(&clips, &[2], 2 * bar), vec![0, 1]);
        assert_eq!(splitat::clips_at(&clips, &[], 2 * bar), vec![0, 1]);
        assert!(splitat::clips_at(&clips, &[], 0).is_empty());
        let mut cut = clips.clone();
        let pieces = splitat::split(&mut cut, &[0, 1], 2 * bar);
        assert_eq!(pieces, vec![0, 3, 1, 4]);
        assert_eq!(cut.len(), 5);
        assert_eq!(cut[0].length, 2 * bar);
        assert_eq!(cut[3].start, 2 * bar);
        assert_eq!(cut[3].length, 2 * bar);
    }

    #[test]
    fn arrangements_merge_move_and_duplicate() {
        let mut s = Song::default();
        s.bar_ticks();
        s.playlist = crate::cowvector::CowVector::from_vec(vec![clip(0, 0, 40)]);
        s.arrangements.push(Arrangement {
            name: "B".into(),
            clips: crate::cowvector::CowVector::from_vec(vec![clip(0, 0, 10)]),
            ..Default::default()
        });
        assert_eq!(arrange::length_of(&s, 0), 40);
        assert_eq!(arrange::length_of(&s, 1), 10);
        assert!(arrange::merge(&mut s, 1, arrange::MergeMode::Insert, 20));
        // the clip crossing 20 is split and the tail moves by the source's length
        assert_eq!(s.playlist.size(), 3);
        assert_eq!(s.playlist[0].length, 20);
        assert_eq!(s.playlist[2].start, 30);
        let dup = arrange::duplicate(&mut s, 0);
        assert_eq!(dup, 1);
        assert_eq!(s.arrangements[1].name, "Arrangement 1 (copy)");
        arrange::rename(&mut s, 1, "C");
        assert_eq!(s.arrangements[1].name, "C");
        arrange::move_arrangement(&mut s, 1, 0);
        assert_eq!(s.arrangements[0].name, "C");
    }

    #[test]
    fn clear_range_cuts_edges() {
        let mut clips = vec![clip(0, 0, 100), clip(0, 200, 100), clip(0, 50, 100)];
        arrange::clear_range(&mut clips, 40, 220);
        // first keeps its head, third is cut on both sides, second goes
        assert_eq!(clips.len(), 2);
        assert_eq!((clips[0].start, clips[0].length), (0, 40));
        assert_eq!((clips[1].start, clips[1].length), (220, 80));
    }

    #[test]
    fn track_modes_link_tracks_to_inserts() {
        let mut s = Song::default();
        s.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(3));
        s.channels.push(ChannelDef { name: "lead".into(), instrument: InstrumentKind::Sampler, ..Default::default() });
        assert_eq!(trackmodes::first_free_track(&s), 0);
        assert!(trackmodes::make_instrument_track(&mut s, 1, 0));
        assert_eq!(s.playlist_tracks[1].mode, PlaylistTrackMode::Instrument);
        assert_eq!(s.playlist_tracks[1].mixer_track, 1);
        assert_eq!(trackmodes::instrument_tracks_of(&s, 0), vec![1]);
        assert_eq!(trackmodes::first_free_track(&s), 0);
        assert_eq!(trackmodes::armable_insert(&s, 1), -1);
        assert!(trackmodes::make_audio_track(&mut s, 2));
        assert_eq!(trackmodes::armable_insert(&s, 2), 2);
        assert_eq!(trackmodes::describe(&s, 2), "(Audio track, linked to mixer track 2)");
        trackmodes::unassign(&mut s, 2);
        assert_eq!(trackmodes::armable_insert(&s, 2), -1);
    }

    #[test]
    fn add_audio_and_instrument_tracks() {
        let mut s = Song::default();
        s.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(2));
        let t = trackmodes::add_audio_track(&mut s);
        assert_eq!(t, 0);
        assert_eq!(s.playlist_tracks[0].mode, PlaylistTrackMode::Audio);
        let generator = ChannelDef { name: "bass".into(), instrument: InstrumentKind::Synth, ..Default::default() };
        let ch = trackmodes::add_instrument_track(&mut s, generator, 3);
        assert!(ch >= 0);
        assert_eq!(s.playlist_tracks[3].mode, PlaylistTrackMode::Instrument);
        assert_eq!(s.playlist_tracks[3].channel, ch);
    }

    #[test]
    fn route_summary_follows_clip_channels() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { mixer_track: 3, ..Default::default() });
        s.channels.push(ChannelDef { mixer_track: 1, ..Default::default() });
        s.patterns.push(crate::song::pattern::Pattern {
            notes: crate::cowvector::CowVector::from_vec(vec![crate::song::note::Note { channel: 1, ..Default::default() }]),
            ..Default::default()
        });
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, track: 4, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 4, ..Default::default() });
        let r = trackmodes::route_summary(&s, 4);
        assert!(r.clips);
        assert_eq!(r.channels, vec![0, 1]);
        assert_eq!(r.inserts, vec![1, 3]);
    }

    #[test]
    fn audio_clip_channels_are_repaired() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { instrument: InstrumentKind::Sampler, sample_path: "x.wav".into(), ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, ..Default::default() });
        assert_eq!(audioclips::repair_channels(&mut s), 1);
        assert_eq!(s.channels[0].instrument, InstrumentKind::AudioClip);
        assert_eq!(audioclips::repair_channels(&mut s), 0);
    }

    #[test]
    fn loading_a_sample_keeps_special_engines() {
        let mut c = ChannelDef { instrument: InstrumentKind::Granulizer, name: "g".into(), ..Default::default() };
        audioclips::load_sample_into(&mut c, "x.wav", "x", true);
        assert_eq!(c.instrument, InstrumentKind::Granulizer);
        assert_eq!(c.sample_path, "x.wav");
        let mut d = ChannelDef { instrument: InstrumentKind::Synth, name: "keep".into(), ..Default::default() };
        audioclips::load_sample_into(&mut d, "y.wav", "y", false);
        assert_eq!(d.instrument, InstrumentKind::Sampler);
        assert_eq!(d.name, "keep");
    }

    #[test]
    fn replacing_a_clip_sample_keeps_whole_clips_whole() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { instrument: InstrumentKind::AudioClip, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, start: 0, length: 200, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, start: 300, length: 100, ..Default::default() });
        assert!(audioclips::replace_clip_sample(&mut s, 0, "new.wav", "new", 200, 100, true));
        assert_eq!(s.playlist[0].length, 100);
        assert_eq!(s.playlist[1].length, 100); // (a trimmed clip keeps its length)
        assert_eq!(s.channels[0].name, "new");
        s.playlist.push(Clip::default());
        assert!(!audioclips::replace_clip_sample(&mut s, 2, "x.wav", "x", 1, 1, true));
    }

    #[test]
    fn automation_clip_placement_prefers_the_loop() {
        let mut s = Song::default();
        s.loop_start = 100;
        s.loop_end = 400;
        let p = autoclipplace::for_new_clip(&s, true, 900);
        assert_eq!((p.track, p.start, p.length), (0, 100, 300));
        s.loop_start = 0;
        s.loop_end = 0;
        s.playlist.push(clip(1, 0, 800));
        let p = autoclipplace::for_new_clip(&s, true, 500);
        assert_eq!((p.track, p.start), (0, 500));
        assert!(p.length >= s.bar_ticks());
    }

    #[test]
    fn automation_lanes_go_to_and_from_clips() {
        let mut s = Song::default();
        let target = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, ..Default::default() };
        let lane = autolanes::add_lane(&mut s, 2, target.clone(), "vol", 0.5);
        assert!(lane >= 0);
        assert_eq!(autolanes::add_lane(&mut s, 2, target.clone(), "vol", 0.5), lane);
        assert_eq!(autolanes::owner_track(&s, lane), 2);
        assert_eq!(autolanes::track_for(&s, &target), 2);
        assert_eq!(autolanes::lanes_to_clips(&mut s), 1);
        assert!(s.playlist_tracks[2].lanes.is_empty());
        assert_eq!(s.playlist[0].kind, ClipKind::Automation);
        // and the clip back into a lane
        let new_lane = autolanes::clip_to_lane(&mut s, 0, 3);
        assert!(new_lane >= 0);
        assert!(s.playlist.is_empty());
        assert!(autolanes::remove_lane(&mut s, 3, 0));
        assert_eq!(s.automations.size(), 1); // (the automation the clip still names stays)
    }

    #[test]
    fn header_drop_placements() {
        let mut s = Song::default();
        s.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(2));
        assert!(trackmodes::drop_on_header(&mut s, 0, "a.wav", "a", 100, trackmodes::HeaderDrop::AudioClips, true));
        assert_eq!(s.playlist.size(), 1);
        assert_eq!(s.playlist_tracks[0].name, "a");
        assert!(s.playlist_tracks[0].locked_to_content);
        assert_eq!(s.mode, PlayMode::Song);
        // a drop needs a path
        assert!(!trackmodes::drop_on_header(&mut s, 1, "", "b", 100, trackmodes::HeaderDrop::AudioClips, false));
    }
}
