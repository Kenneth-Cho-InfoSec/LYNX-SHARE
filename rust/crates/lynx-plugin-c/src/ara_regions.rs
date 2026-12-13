//! Port of `src/core/AraRegions.h`: the ARA model of an audio clip channel edited in an ARA plugin, worked out
//! from the song. Header only in the C++, no JUCE (the app's `engine/AraHost.cpp` turns it into ARA objects).
//!
//! LYNX's model -> ARA's model (ARA 2 "model graph"):
//! - the song's tempo and meter -> one MusicalContext (tempo entries + bar signatures)
//! - an ARA channel's sample -> one AudioSource (persistent id `lynx-ch-<channel uid>`)
//! - that channel -> one AudioModification (`lynx-mod-<channel uid>`) and one RegionSequence
//! - each audio clip of the Playlist -> one PlaybackRegion (timeline and source seconds)
//!
//! Clips the song does not play are left out: muted clips, clips on muted Playlist tracks, clips of the clip grid,
//! empty clips. Timeline seconds follow the song's tempo map when there is one, the project tempo otherwise.
//! An ARA plugin in a mixer slot (`EffectSlot::ara`) plays the audio clip channels routed to its track, as REAPER,
//! Logic and Studio One place it on a track.

use lynx_core::song::project::PlayMode;
use lynx_core::song::{
    meter_unit, tempomap, AraLink, ChannelDef, ClipKind, EffectKind, InstrumentKind, Marker, Song, MAX_EFFECT_SLOTS,
    PPQ, TICKS_PER_STEP,
};

/// One playback region: where a clip plays on the timeline and which part of the sample it plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Region {
    pub clip_uid: u64,
    /// in `Song::playlist`
    pub clip_index: i32,
    /// timeline seconds
    pub play_start: f64,
    pub play_duration: f64,
    /// seconds of the source (the sample)
    pub source_start: f64,
    pub source_duration: f64,
}

impl Region {
    pub fn stretched(&self) -> bool {
        (self.play_duration - self.source_duration).abs() > 1.0e-9
    }
}

pub fn seconds_per_tick(song: &Song) -> f64 {
    let bpm = if song.bpm > 0.0 { song.bpm } else { 120.0 };
    60.0 / (bpm * PPQ as f64)
}

pub fn source_id(channel: &ChannelDef) -> String {
    format!("lynx-ch-{}", channel.uid)
}

pub fn modification_id(channel: &ChannelDef) -> String {
    format!("lynx-mod-{}", channel.uid)
}

// --- ARA on a mixer insert ---------------------------------------------------------------------------------------

/// The slot of mixer track `track` that is an ARA insert (a plugin slot with `ara` on, switched on), or -1. The first
/// one counts (a second ARA slot on the same track does nothing).
pub fn ara_insert_slot(song: &Song, track: i32) -> i32 {
    if track < 0 || track as usize >= song.mixer.size() {
        return -1;
    }
    let effects = &song.mixer.vec()[track as usize].effects;
    for (i, slot) in effects.iter().enumerate().take(MAX_EFFECT_SLOTS) {
        if slot.kind == EffectKind::Plugin && slot.ara && !slot.plugin.id.is_empty() {
            return if slot.enabled { i as i32 } else { -1 };
        }
    }
    -1
}

pub fn any_ara_insert(song: &Song) -> bool {
    (0..song.mixer.size() as i32).any(|track| ara_insert_slot(song, track) >= 0)
}

/// The link channel `channel` gets from an ARA insert on its mixer track (inactive: none, or the channel has its own).
pub fn insert_link(song: &Song, channel: i32) -> AraLink {
    if channel < 0 || channel as usize >= song.channels.size() {
        return AraLink::default();
    }
    let c = &song.channels.vec()[channel as usize];
    if c.instrument != InstrumentKind::AudioClip || c.ara.active() {
        return AraLink::default();
    }
    let slot = ara_insert_slot(song, c.mixer_track);
    if slot < 0 {
        return AraLink::default();
    }
    let plugin = &song.mixer.vec()[c.mixer_track as usize].effects[slot as usize].plugin;
    AraLink {
        plugin_id: plugin.id.clone(),
        plugin_name: if plugin.name.is_empty() { plugin.id.clone() } else { plugin.name.clone() },
    }
}

/// The link channel `channel` plays with: its own (clip menu), else its ARA insert's.
pub fn effective_link(song: &Song, channel: i32) -> AraLink {
    if channel >= 0 && (channel as usize) < song.channels.size() {
        let own = &song.channels.vec()[channel as usize].ara;
        if own.active() {
            return own.clone();
        }
    }
    insert_link(song, channel)
}

/// The audio clip channels an ARA insert of mixer track `track` plays (routed there, without a link of their own).
pub fn insert_channels(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    if ara_insert_slot(song, track) < 0 {
        return out;
    }
    for i in 0..song.channels.size() as i32 {
        if song.channels.vec()[i as usize].mixer_track == track && insert_link(song, i).active() {
            out.push(i);
        }
    }
    out
}

/// The audio clip channels routed to `track` (what an ARA slot there would play), whether or not a slot is in ARA mode.
pub fn routed_audio_clip_channels(song: &Song, track: i32) -> i32 {
    song.channels
        .iter()
        .filter(|c| c.instrument == InstrumentKind::AudioClip && c.mixer_track == track && !c.ara.active())
        .count() as i32
}

/// The song the rack plays: the channels routed to an ARA insert take its plugin as their link, and the ARA slots are
/// left empty (their plugin plays inside the channels, not as a plain insert effect). Returns how many channels.
pub fn project_inserts(song: &mut Song) -> usize {
    let links: Vec<AraLink> = (0..song.channels.size() as i32).map(|i| insert_link(song, i)).collect();
    let n = links.iter().filter(|link| link.active()).count();
    let slots: Vec<(usize, usize)> = (0..song.mixer.size())
        .filter_map(|t| {
            let slot = ara_insert_slot(song, t as i32);
            (slot >= 0).then_some((t, slot as usize))
        })
        .collect();
    let mixer = song.mixer.edit();
    for (track, slot) in slots {
        let fx = &mut mixer[track].effects[slot];
        fx.plugin.id.clear(); // (an empty plugin slot: the rack passes the sound through)
        fx.ara = false;
    }
    let channels = song.channels.edit();
    for (i, link) in links.into_iter().enumerate() {
        if link.active() {
            channels[i].ara = link;
        }
    }
    n
}

/// Whether channel `channel` is an audio clip channel edited in an ARA plugin.
pub fn is_ara_channel(song: &Song, channel: i32) -> bool {
    channel >= 0
        && (channel as usize) < song.channels.size()
        && song.channels.vec()[channel as usize].instrument == InstrumentKind::AudioClip
        && song.channels.vec()[channel as usize].ara.active()
}

pub fn any_ara_channel(song: &Song) -> bool {
    song.channels.iter().any(|c| c.instrument == InstrumentKind::AudioClip && c.ara.active())
}

// --- the timeline ------------------------------------------------------------------------------------------------

/// Seconds on the song's timeline at each tick: breakpoints where the tempo changes, linear between them (ARA's own
/// model of a tempo map: "tempo entries", constant tempo between two entries).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimeMap {
    /// same size, >= 2 entries, ticks rising
    pub ticks: Vec<f64>,
    pub seconds: Vec<f64>,
}

impl TimeMap {
    pub fn constant(&self) -> bool {
        self.ticks.len() <= 2
    }

    fn interpolate(values: &[f64], targets: &[f64], x: f64) -> f64 {
        if values.len() < 2 {
            return 0.0;
        }
        let found = targets.partition_point(|&t| t <= x);
        let i = found.clamp(1, values.len() - 1);
        let (t0, t1, v0, v1) = (targets[i - 1], targets[i], values[i - 1], values[i]);
        v0 + (x - t0) * (v1 - v0) / (t1 - t0)
    }

    pub fn seconds_at(&self, tick: f64) -> f64 {
        Self::interpolate(&self.seconds, &self.ticks, tick)
    }

    pub fn ticks_at(&self, seconds: f64) -> f64 {
        Self::interpolate(&self.ticks, &self.seconds, seconds)
    }
}

/// The song's time map up to `until_tick` (past it the last tempo goes on). Tempo automation and pattern Tempo events
/// count in song mode, read per step as playback and `Song::seconds_for_ticks` do.
pub fn time_map(song: &Song, until_tick: f64) -> TimeMap {
    let mut m = TimeMap::default();
    let bpm = if song.bpm > 0.0 { song.bpm } else { 120.0 };
    if song.mode != PlayMode::Song || !tempomap::active(song) {
        m.ticks = vec![0.0, 4.0 * PPQ as f64];
        m.seconds = vec![0.0, 4.0 * 60.0 / bpm];
        return m;
    }
    let step = TICKS_PER_STEP;
    let until = until_tick.max(song.song_length() as f64).max(4.0 * PPQ as f64) + 4.0 * PPQ as f64;
    let mut at = 0.0;
    let mut last = -1.0;
    m.ticks.push(0.0);
    m.seconds.push(0.0);
    const MAX_POINTS: usize = 200_000;
    let mut t = 0i64;
    while (t as f64) < until && m.ticks.len() < MAX_POINTS {
        let tempo = song.tempo_at(t as f64).max(1.0);
        if last > 0.0 && tempo != last && (t as f64) > *m.ticks.last().unwrap() {
            m.ticks.push(t as f64);
            m.seconds.push(at);
        }
        last = tempo;
        at += step as f64 * 60.0 / (tempo * PPQ as f64);
        t += step;
    }
    // the last stretch (its tempo goes on past the end)
    let end = ((until as i64) / step * step) as f64;
    if end > *m.ticks.last().unwrap() {
        m.ticks.push(end);
        m.seconds.push(at);
    }
    if m.ticks.len() < 2 {
        m.ticks = vec![0.0, 4.0 * PPQ as f64];
        m.seconds = vec![0.0, 4.0 * 60.0 / bpm];
    }
    m
}

/// The playback regions of channel `channel`, in Playlist order. `source_seconds` = the sample's length (a region
/// never reads past it; 0 = unknown, not clipped).
pub fn regions_of(song: &Song, channel: i32, source_seconds: f64, map: Option<&TimeMap>) -> Vec<Region> {
    let mut out = Vec::new();
    if channel < 0 || channel as usize >= song.channels.size() {
        return out;
    }
    let spt = seconds_per_tick(song);
    for (i, c) in song.playlist.iter().enumerate() {
        if c.kind != ClipKind::Audio
            || c.channel != channel
            || c.length <= 0
            || c.muted
            || c.grid_slot >= 0
            || song.is_track_muted(c.track)
        {
            continue;
        }
        let stretch = if c.stretch > 0.0 && c.stretch.is_finite() { c.stretch } else { 1.0 };
        let mut r = Region { clip_uid: c.uid, clip_index: i as i32, ..Default::default() };
        if let Some(map) = map.filter(|m| !m.constant()) {
            r.play_start = map.seconds_at(c.start as f64);
            r.play_duration = map.seconds_at(c.end() as f64) - r.play_start;
        } else {
            r.play_start = c.start as f64 * spt;
            r.play_duration = c.length as f64 * spt;
        }
        r.source_start = ((c.offset as f64 + c.offset_fraction as f64) * spt / stretch).max(0.0);
        r.source_duration = r.play_duration / stretch;
        if source_seconds > 0.0 {
            if r.source_start >= source_seconds {
                continue; // (the clip starts past the end of its sample: nothing to play)
            }
            if r.source_start + r.source_duration > source_seconds {
                // the sample ends inside the clip: the region ends with it (the rest of the clip is silent, as when
                // the channel's sampler plays it)
                r.source_duration = source_seconds - r.source_start;
                r.play_duration = r.source_duration * stretch;
            }
        }
        out.push(r);
    }
    out
}

// --- what the plugin is told ---------------------------------------------------------------------------------------

/// One ARA tempo entry (seconds, quarters).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TempoEntry {
    pub seconds: f64,
    pub quarters: f64,
}

/// What the plugin is told about the tempo: one entry per breakpoint of the time map (a constant tempo has two, at 0
/// and a bar later, as ARA wants).
pub fn tempo_entries_of(map: &TimeMap) -> Vec<TempoEntry> {
    map.ticks
        .iter()
        .zip(&map.seconds)
        .map(|(&tick, &seconds)| TempoEntry { seconds, quarters: tick / PPQ as f64 })
        .collect()
}

pub fn tempo_entries(song: &Song) -> Vec<TempoEntry> {
    tempo_entries_of(&time_map(song, 0.0))
}

/// ARA's bar signature: numerator, denominator and position in quarters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarSignature {
    pub numerator: i32,
    pub denominator: i32,
    pub quarters: f64,
}

impl Default for BarSignature {
    fn default() -> Self {
        Self { numerator: 4, denominator: 4, quarters: 0.0 }
    }
}

/// ARA's bar signatures: the project's meter at 0, then each time signature marker of the song. A marker at 0
/// replaces the project's meter there.
pub fn bar_signatures(song: &Song) -> Vec<BarSignature> {
    let m = song.meter();
    let mut out = vec![BarSignature { numerator: m.beats.max(1), denominator: meter_unit(m.unit), quarters: 0.0 }];
    let mut signs: Vec<&Marker> =
        song.markers_ref().iter().filter(|mk| mk.is_signature() && mk.tick >= 0).collect();
    signs.sort_by_key(|mk| mk.tick);
    for mk in signs {
        let b = BarSignature {
            numerator: mk.numerator.max(1),
            denominator: meter_unit(mk.denominator),
            quarters: mk.tick as f64 / PPQ as f64,
        };
        let last = out.last_mut().unwrap();
        if b.quarters <= last.quarters {
            *last = b; // (two at one place: the later one)
        } else if b.numerator != last.numerator || b.denominator != last.denominator {
            out.push(b);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{Clip, PlaylistTrack};

    // tests/Ara190kxTests.inc
    fn song_with_clips() -> Song {
        let mut s = Song::default();
        s.bpm = 120.0; // (0.5 s a beat: 960 ticks = 0.5 s)
        let audio = ChannelDef {
            instrument: InstrumentKind::AudioClip,
            sample_path: "vocal.wav".to_owned(),
            uid: 77,
            ara: AraLink { plugin_id: "VST3-Melodyne-1234".to_owned(), plugin_name: "Melodyne".to_owned() },
            ..ChannelDef::default()
        };
        s.channels.push(audio.clone());
        let mut plain = audio;
        plain.uid = 78;
        plain.ara = AraLink::default();
        s.channels.push(plain);
        let clip = |channel: i32, start: i64, length: i64, offset: i64, uid: u64| Clip {
            kind: ClipKind::Audio,
            channel,
            start,
            length,
            offset,
            uid,
            ..Clip::default()
        };
        s.playlist.push(clip(0, 0, 1920, 0, 1)); // 0 s, 1 s long
        s.playlist.push(clip(0, 3840, 960, 960, 2)); // 2 s, 0.5 s long, from 0.5 s of the sample
        s.playlist.push(clip(1, 0, 1920, 0, 3)); // the other channel
        let mut muted = clip(0, 7680, 960, 0, 4);
        muted.muted = true;
        s.playlist.push(muted);
        let mut stretched = clip(0, 9600, 1920, 0, 5);
        stretched.stretch = 2.0; // plays 1 s of audio over 2 s... (1920 ticks = 1 s of timeline = 0.5 s of audio)
        s.playlist.push(stretched);
        let mut grid = clip(0, 0, 960, 0, 6);
        grid.grid_slot = 0; // a clip of the clip grid: not on the timeline
        s.playlist.push(grid);
        s
    }

    #[test]
    fn regions_follow_the_clips() {
        let mut s = song_with_clips();
        assert!(is_ara_channel(&s, 0) && !is_ara_channel(&s, 1) && !is_ara_channel(&s, 7));
        assert!(any_ara_channel(&s));
        let r = regions_of(&s, 0, 0.0, None);
        // the muted clip and the clip grid's clip are left out; the other channel's clip too
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].clip_uid, 1);
        assert!(r[0].play_start.abs() < 1e-12);
        assert!((r[0].play_duration - 1.0).abs() < 1e-12);
        assert!(r[0].source_start.abs() < 1e-12);
        assert!((r[0].source_duration - 1.0).abs() < 1e-12);
        assert!(!r[0].stretched());
        assert_eq!(r[1].clip_uid, 2);
        assert!((r[1].play_start - 2.0).abs() < 1e-12);
        assert!((r[1].source_start - 0.5).abs() < 1e-12);
        assert!((r[1].play_duration - 0.5).abs() < 1e-12);
        // a stretched clip: twice as long on the timeline as the audio it plays (ARA time-stretching)
        assert_eq!(r[2].clip_uid, 5);
        assert!(r[2].stretched());
        assert!((r[2].play_duration - 1.0).abs() < 1e-12);
        assert!((r[2].source_duration - 0.5).abs() < 1e-12);
        // a muted Playlist track mutes its clips' regions too
        s.playlist_tracks.push(PlaylistTrack::default());
        s.playlist_tracks[0].muted = true;
        assert!(regions_of(&s, 0, 0.0, None).is_empty());
    }

    #[test]
    fn regions_end_with_the_sample() {
        let mut s = song_with_clips();
        // a 1.25 s sample: the second clip (0.5 s from 0.5 s) fits; a clip from 1.5 s plays nothing
        let mut r = regions_of(&s, 0, 1.25, None);
        assert_eq!(r.len(), 3);
        assert!((r[0].source_duration - 1.0).abs() < 1e-12);
        s.playlist.edit()[0].length = 3840; // 2 s of a 1.25 s sample: the region stops with the sample
        r = regions_of(&s, 0, 1.25, None);
        assert!((r[0].source_duration - 1.25).abs() < 1e-12);
        assert!((r[0].play_duration - 1.25).abs() < 1e-12);
        s.playlist.edit()[1].offset = 3840; // starts 2 s into a 1.25 s sample
        r = regions_of(&s, 0, 1.25, None);
        assert!(r.iter().all(|x| x.clip_uid != 2));
    }

    #[test]
    fn ids_tempo_and_equality() {
        let s = song_with_clips();
        assert_eq!(source_id(&s.channels.vec()[0]), "lynx-ch-77");
        assert_eq!(modification_id(&s.channels.vec()[0]), "lynx-mod-77");
        let t = tempo_entries(&s);
        assert_eq!(t.len(), 2);
        assert!((t[1].quarters - 4.0).abs() < 1e-12);
        assert!((t[1].seconds - 2.0).abs() < 1e-12);
        assert!((seconds_per_tick(&s) - 0.5 / 960.0).abs() < 1e-15);
        // a channel's ARA link takes part in its equality (an edit into / out of ARA rebuilds its instrument)
        let mut a = s.channels.vec()[0].clone();
        let b = s.channels.vec()[0].clone();
        a.ara = AraLink::default();
        assert_ne!(a, b);
    }

    #[test]
    fn a_tempo_map_is_linear_between_breakpoints() {
        let mut s = Song::default();
        s.bpm = 120.0;
        let map = time_map(&s, 0.0);
        assert!(map.constant());
        assert_eq!(map.ticks, vec![0.0, 3840.0]);
        assert!((map.seconds_at(1920.0) - 1.0).abs() < 1e-12);
        assert!((map.ticks_at(1.0) - 1920.0).abs() < 1e-12);

        let m = TimeMap { ticks: vec![0.0, 960.0, 1920.0], seconds: vec![0.0, 0.5, 2.0] };
        assert!(!m.constant());
        assert!((m.seconds_at(480.0) - 0.25).abs() < 1e-12);
        assert!((m.seconds_at(1440.0) - 1.25).abs() < 1e-12);
        assert!((m.ticks_at(1.25) - 1440.0).abs() < 1e-12);
        // past the last breakpoint the last tempo goes on
        assert!((m.seconds_at(2880.0) - 3.5).abs() < 1e-12);
    }

    #[test]
    fn bar_signatures_follow_the_meter_and_the_markers() {
        let mut s = Song::default();
        s.beats_per_bar = 3;
        s.beat_unit = 4;
        assert_eq!(bar_signatures(&s), vec![BarSignature { numerator: 3, denominator: 4, quarters: 0.0 }]);
        s.markers().push(Marker { tick: 2 * PPQ, numerator: 6, denominator: 8, ..Marker::default() });
        s.markers().push(Marker { tick: 6 * PPQ, numerator: 5, denominator: 4, ..Marker::default() });
        let b = bar_signatures(&s);
        assert_eq!(b.len(), 3);
        assert_eq!(b[1], BarSignature { numerator: 6, denominator: 8, quarters: 2.0 });
        assert_eq!(b[2], BarSignature { numerator: 5, denominator: 4, quarters: 6.0 });
        // a signature at 0 replaces the project's meter
        let mut s2 = Song::default();
        s2.markers().push(Marker { tick: 0, numerator: 7, denominator: 8, ..Marker::default() });
        assert_eq!(bar_signatures(&s2), vec![BarSignature { numerator: 7, denominator: 8, quarters: 0.0 }]);
    }

    #[test]
    fn an_ara_insert_feeds_the_channels_routed_to_it() {
        let mut s = Song::default();
        s.mixer.resize(2, Default::default());
        let mut audio = ChannelDef { instrument: InstrumentKind::AudioClip, uid: 1, mixer_track: 1, ..ChannelDef::default() };
        s.channels.push(audio.clone());
        audio.uid = 2;
        audio.mixer_track = 0;
        s.channels.push(audio);
        assert!(!any_ara_insert(&s));
        assert_eq!(routed_audio_clip_channels(&s, 1), 1);
        // an ARA plugin in a mixer slot of track 1
        let mut slot = lynx_core::song::EffectSlot { kind: EffectKind::Plugin, ara: true, enabled: true, ..Default::default() };
        slot.plugin.id = "VST3-Melodyne-1234".to_owned();
        slot.plugin.name = "Melodyne".to_owned();
        s.mixer.edit()[1].effects.push(slot);
        assert_eq!(ara_insert_slot(&s, 1), 0);
        assert!(any_ara_insert(&s));
        assert_eq!(insert_channels(&s, 1), vec![0]);
        assert_eq!(effective_link(&s, 0).plugin_id, "VST3-Melodyne-1234");
        assert!(!effective_link(&s, 1).active());
        // the rack plays the channel through the plugin and the slot is left empty
        assert_eq!(project_inserts(&mut s), 1);
        assert!(s.channels.vec()[0].ara.active());
        assert!(s.mixer.vec()[1].effects[0].plugin.id.is_empty());
        assert!(!s.mixer.vec()[1].effects[0].ara);
        assert_eq!(insert_channels(&s, 1), Vec::<i32>::new());
        // a bypassed slot plays the clips unedited
        let mut bypassed = lynx_core::song::EffectSlot { kind: EffectKind::Plugin, ara: true, enabled: false, ..Default::default() };
        bypassed.plugin.id = "x".to_owned();
        let mut s2 = Song::default();
        s2.mixer.resize(1, Default::default());
        s2.mixer.edit()[0].effects.push(bypassed);
        assert_eq!(ara_insert_slot(&s2, 0), -1);
    }
}
