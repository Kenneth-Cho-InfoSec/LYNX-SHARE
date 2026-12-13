//! Port of `src/core/PluginDrop.h` (issue #152 point 6): a plugin dragged from the Browser's
//! Plugin database (or the picker) onto the tracks, in FL's Pattern workflow and in the
//! Clip-launch workflow.
//!
//! This belongs to `lynx-core`; it is here because no shared crate has it yet. It builds on
//! `lynx-core`'s track modes, arrange ops and rack ops, `lynx-platform`'s insert rows and this
//! crate's [`crate::detail_chain`].

use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::playlistops::trackmodes;
use lynx_core::song::rackops;
use lynx_core::song::{arrangeops, ChannelDef, EffectSlot, InstrumentKind, Song, MAX_EFFECT_SLOTS};
use lynx_platform::track_inserts;

use crate::detail_chain;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Error {
    #[default]
    None,
    /// FL: "Can't load more than 20 instruments at once."
    TooMany,
    /// FL: "Can't create instrument/audio track" / "No available mixer track was found."
    NoMixerTrack,
    /// FL: "This generator can't be used as an instrument track."
    NotInstrumentTrack,
    /// FL: "There are no available effect slots on the mixer track."
    NoEffectSlot,
    /// FL: an effect on an unassigned header, "Only generators can be used as instrument tracks."
    OnlyGenerators,
    /// nothing to drop on (no track there)
    NoTrack,
    /// Live: an instrument on an audio track (status bar)
    OnlyAudioEffects,
    /// Live: the track plays through several inserts (or none it owns)
    NoInsert,
}

/// FL 0x12ebbd0
pub const MAX_INSTRUMENTS_AT_ONCE: i32 = 20;
/// FL asks "Are you sure you want to load N plugins at once?" above this.
pub const ASK_ABOVE_INSTRUMENTS: i32 = 4;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DropResult {
    pub error: Error,
    /// the tracks that took the plugin
    pub tracks: Vec<i32>,
    /// their channels (new or replaced), in the same order
    pub channels: Vec<i32>,
    /// an effect: the mixer track it went to
    pub insert: i32,
    /// an effect: its index in that insert's chain
    pub effect: i32,
    /// a generator replaced an instrument track's (all of them, FL's "replace instrument track")
    pub replaced: bool,
}

impl DropResult {
    pub fn ok(&self) -> bool {
        self.error == Error::None
    }
}

/// FL: the tracks a generator dropped on header `target` goes to: the selection when `target` is
/// in it, else `target` alone (FL makes it the only selected track first).
pub fn generator_targets(target: i32, selected: &[i32]) -> Vec<i32> {
    if target < 0 {
        return Vec::new();
    }
    if !selected.contains(&target) {
        return vec![target];
    }
    let mut tracks = selected.to_vec();
    tracks.sort_unstable();
    tracks.dedup();
    tracks
}

pub fn is_instrument_track(song: &Song, track: i32) -> bool {
    track >= 0
        && track < song.playlist_tracks.len() as i32
        && song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Instrument
        && song.playlist_tracks[track as usize].channel >= 0
        && song.playlist_tracks[track as usize].channel < song.channels.size() as i32
}

/// FL's "Track mode › Instrument track" on one unassigned / audio track: a new channel of
/// `generator`, and that track its instrument track. Returns the error and the channel.
fn make_instrument_track_of(song: &mut Song, generator: &ChannelDef, track: i32) -> (Error, i32) {
    if generator.instrument == InstrumentKind::AudioClip || generator.instrument == InstrumentKind::Controller {
        return (Error::NotInstrumentTrack, -1);
    }
    let channel = trackmodes::add_instrument_track(song, generator.clone(), track);
    (if channel >= 0 { Error::None } else { Error::NoMixerTrack }, channel)
}

/// An instrument track's channel gets `generator` (FL's "replace instrument track"); a channel
/// left without a mixer track of its own gets a free one (FL's "auto assign mixer track").
fn replace_instrument(song: &mut Song, channel: i32, generator: ChannelDef) -> bool {
    if !rackops::replace_generator(song, channel, generator) {
        return false;
    }
    let mixer_track = song.channels[channel as usize].mixer_track;
    if mixer_track <= 0 || mixer_track >= song.mixer.size() as i32 {
        let free = trackmodes::free_mixer_track(song);
        if free > 0 {
            song.channels.edit()[channel as usize].mixer_track = free;
        }
    }
    true
}

/// FL 0x12a7350: the first empty slot (row 0..9) of insert `insert`, -1 when all ten are taken.
pub fn first_free_row(song: &Song, insert: i32) -> i32 {
    if insert < 0 || insert >= song.mixer.size() as i32 {
        return -1;
    }
    let rows = track_inserts::effect_rows(song.mixer[insert as usize].effects.as_slice());
    for row in 0..MAX_EFFECT_SLOTS as i32 {
        if !rows.contains(&row) {
            return row;
        }
    }
    -1
}

/// The mix-ops part of putting a new effect in `row` of an insert (the subset of
/// `mixerops::insertEffectAtRow`): the chain is kept in row order, rows stay compact.
pub fn insert_effect_at_row(song: &mut Song, track: i32, fx: EffectSlot, row: i32) -> i32 {
    if track < 0 || track >= song.mixer.size() as i32 || row < 0 || row >= MAX_EFFECT_SLOTS as i32 {
        return -1;
    }
    let effects = &mut song.mixer.edit()[track as usize].effects;
    if effects.size() >= MAX_EFFECT_SLOTS {
        return -1;
    }
    let rows = track_inserts::effect_rows(effects.as_slice());
    if rows.contains(&row) {
        return -1;
    }
    let at = rows.iter().position(|r| *r > row).unwrap_or(rows.len());
    let mut fx = fx;
    fx.row = row;
    effects.insert(at, fx);
    let rows = track_inserts::effect_rows(effects.as_slice());
    for (e, r) in effects.edit().iter_mut().zip(rows) {
        e.row = r;
    }
    at as i32
}

/// FL (0x12ebbd0): one generator onto Playlist tracks `tracks` (see [`generator_targets`]).
/// More than 20: too many and nothing changes. Each instrument track gets the plugin in place of
/// its channel's generator; each other track becomes the instrument track of a new channel.
/// Stops at the first track that fails (the ones before keep theirs, as in FL).
pub fn generator_on_tracks(song: &mut Song, generator: &ChannelDef, tracks: &[i32]) -> DropResult {
    let mut r = DropResult::default();
    if tracks.is_empty() {
        r.error = Error::NoTrack;
        return r;
    }
    if tracks.len() as i32 > MAX_INSTRUMENTS_AT_ONCE {
        r.error = Error::TooMany;
        return r;
    }
    r.replaced = true;
    for &track in tracks {
        let channel;
        if is_instrument_track(song, track) {
            channel = song.playlist_tracks[track as usize].channel;
            if !replace_instrument(song, channel, generator.clone()) {
                r.error = Error::NoTrack;
                break;
            }
        } else {
            r.replaced = false;
            let (error, ch) = make_instrument_track_of(song, generator, track);
            channel = ch;
            if error != Error::None {
                r.error = error;
                break;
            }
        }
        r.tracks.push(track);
        r.channels.push(channel);
    }
    if r.tracks.is_empty() {
        r.replaced = false;
    }
    r
}

/// FL (0xe79d60 / 0x12e69a0): one effect onto Playlist track `track`'s header: into the first
/// free slot of the mixer track it plays through (an audio track's own, an instrument track's
/// channel's; never the Master).
pub fn effect_on_track(song: &mut Song, fx: EffectSlot, track: i32) -> DropResult {
    let mut r = DropResult::default();
    if track < 0
        || track >= song.playlist_tracks.len() as i32
        || song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Unassigned
    {
        r.error = Error::OnlyGenerators; // (FL sends it down the generator path, which refuses it)
        return r;
    }
    let insert = arrangeops::insert_of(song, track);
    if insert <= 0 {
        r.error = Error::NoTrack;
        return r;
    }
    let row = first_free_row(song, insert);
    let index = if row >= 0 { insert_effect_at_row(song, insert, fx, row) } else { -1 };
    if index < 0 {
        r.error = Error::NoEffectSlot;
        return r;
    }
    r.insert = insert;
    r.effect = index;
    r.tracks.push(track);
    r
}

/// Live: does the track hold audio (an audio track, or audio clips and no instrument)?
pub fn is_audio_track(song: &Song, track: i32) -> bool {
    if track >= 0
        && track < song.playlist_tracks.len() as i32
        && song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Audio
    {
        return true;
    }
    let chain = detail_chain::for_track(song, track);
    chain.channel < 0 && !chain.channels.is_empty()
}

/// Live: an instrument dropped on a Session track (a grid column). Its instrument replaced (the
/// track's chain keeps its effects), an empty track made a MIDI track of a new channel, an audio
/// track refused (onlyAudioEffects).
pub fn instrument_on_session_track(song: &mut Song, generator: &ChannelDef, track: i32) -> DropResult {
    let mut r = DropResult::default();
    if !(0..500).contains(&track) {
        r.error = Error::NoTrack;
        return r;
    }
    let chain = detail_chain::for_track(song, track);
    if chain.channel >= 0
        && song.channels[chain.channel as usize].instrument != InstrumentKind::AudioClip
    {
        if generator.instrument == InstrumentKind::AudioClip || generator.instrument == InstrumentKind::Controller {
            r.error = Error::NotInstrumentTrack;
            return r;
        }
        if !replace_instrument(song, chain.channel, generator.clone()) {
            r.error = Error::NoTrack;
            return r;
        }
        r.replaced = true;
        r.channels.push(chain.channel);
        r.tracks.push(track);
        return r;
    }
    if is_audio_track(song, track) {
        r.error = Error::OnlyAudioEffects;
        return r;
    }
    let (error, channel) = make_instrument_track_of(song, generator, track);
    if error != Error::None {
        r.error = error;
        return r;
    }
    r.channels.push(channel);
    r.tracks.push(track);
    r
}

/// Live: an audio effect dropped on a Session track: at the end of its chain (the insert it
/// plays through). An empty track becomes an audio track on a free mixer track holding it.
pub fn effect_on_session_track(song: &mut Song, fx: EffectSlot, track: i32) -> DropResult {
    let mut r = DropResult::default();
    if !(0..500).contains(&track) {
        r.error = Error::NoTrack;
        return r;
    }
    let mut chain = detail_chain::for_track(song, track);
    if chain.empty() && chain.channels.is_empty() {
        let mixer = trackmodes::free_mixer_track(song);
        if mixer <= 0 || trackmodes::assign_audio_tracks(song, &[track], mixer) != 1 {
            r.error = Error::NoMixerTrack;
            return r;
        }
        chain = detail_chain::for_track(song, track);
    }
    let insert = chain.insert;
    if insert <= 0 || insert >= song.mixer.size() as i32 {
        r.error = Error::NoInsert;
        return r;
    }
    let row = {
        let rows = track_inserts::effect_rows(song.mixer[insert as usize].effects.as_slice());
        let from = rows.last().map(|r| r + 1).unwrap_or(0);
        (from..MAX_EFFECT_SLOTS as i32)
            .chain(0..from)
            .find(|r| !rows.contains(r))
            .unwrap_or(-1)
    };
    let index = if row >= 0 { insert_effect_at_row(song, insert, fx, row) } else { -1 };
    if index < 0 {
        r.error = Error::NoEffectSlot;
        return r;
    }
    r.insert = insert;
    r.effect = index;
    r.tracks.push(track);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::EffectKind;

    fn generator(name: &str) -> ChannelDef {
        ChannelDef { name: name.to_owned(), instrument: InstrumentKind::Synth, ..Default::default() }
    }

    fn effect() -> EffectSlot {
        EffectSlot { kind: EffectKind::Eq, ..Default::default() }
    }

    #[test]
    fn targets_follow_the_selection() {
        assert_eq!(generator_targets(5, &[1, 2]), vec![5]);
        assert_eq!(generator_targets(2, &[4, 2, 1]), vec![1, 2, 4]);
        assert!(generator_targets(-1, &[1]).is_empty());
    }

    #[test]
    fn generators_on_headers() {
        let mut song = Song::make_default();
        let channels = song.channels.size();
        // an unassigned track becomes, in place, the instrument track of a new channel on a free mixer track
        let r = generator_on_tracks(&mut song, &generator("Lead"), &[3]);
        assert!(r.ok() && !r.replaced && r.tracks == vec![3] && song.channels.size() == channels + 1);
        let ch = r.channels[0];
        assert_eq!(ch, channels as i32);
        assert_eq!(song.channels[ch as usize].name, "Lead");
        assert_eq!(song.playlist_tracks[3].mode, PlaylistTrackMode::Instrument);
        assert_eq!(song.playlist_tracks[3].channel, ch);
        assert!(song.channels[ch as usize].mixer_track > 0);
        let insert = song.channels[ch as usize].mixer_track;
        // the same track again: its channel's generator is replaced (channel, insert and track stay)
        let mut pad = generator("Pad");
        pad.instrument = InstrumentKind::Sampler;
        let again = generator_on_tracks(&mut song, &pad, &[3]);
        assert!(again.ok() && again.replaced && again.channels == vec![ch]);
        assert_eq!(song.channels.size(), channels + 1);
        assert_eq!(song.channels[ch as usize].instrument, InstrumentKind::Sampler);
        assert_eq!(song.channels[ch as usize].mixer_track, insert);
        assert_eq!(song.playlist_tracks[3].channel, ch);
        // several selected tracks: each one
        let r = generator_on_tracks(&mut song, &generator("Keys"), &[5, 6]);
        assert!(r.ok() && r.tracks == vec![5, 6] && r.channels.len() == 2);
        assert_eq!(song.channels.size(), channels + 3);
        // more than 20: refused, nothing changes
        let many: Vec<i32> = (10..31).collect();
        let before = song.channels.size();
        assert_eq!(generator_on_tracks(&mut song, &generator("X"), &many).error, Error::TooMany);
        assert_eq!(song.channels.size(), before);
        // a channel kind that can't be an instrument track
        let clip = ChannelDef { instrument: InstrumentKind::AudioClip, ..Default::default() };
        assert_eq!(generator_on_tracks(&mut song, &clip, &[8]).error, Error::NotInstrumentTrack);
        assert_eq!(song.channels.size(), before);
        assert_eq!(generator_on_tracks(&mut song, &generator("X"), &[]).error, Error::NoTrack);
    }

    #[test]
    fn effects_on_headers() {
        let mut song = Song::make_default();
        // an unassigned track: FL refuses
        assert_eq!(effect_on_track(&mut song, effect(), 2).error, Error::OnlyGenerators);
        // an instrument track: its channel's mixer track, first free slot
        let r = generator_on_tracks(&mut song, &generator("Lead"), &[2]);
        assert!(r.ok());
        let insert = song.channels[r.channels[0] as usize].mixer_track;
        let e = effect_on_track(&mut song, effect(), 2);
        assert!(e.ok() && e.insert == insert && e.effect == 0);
        assert_eq!(song.mixer[insert as usize].effects.size(), 1);
        // an audio track: its own mixer track
        assert!(trackmodes::make_audio_track(&mut song, 4));
        let audio_insert = song.playlist_tracks[4].mixer_track;
        let e = effect_on_track(&mut song, effect(), 4);
        assert!(e.ok() && e.insert == audio_insert);
        assert_eq!(song.mixer[audio_insert as usize].effects.size(), 1);
        // ten slots taken: refused (the insert capacity is 25)
        for _ in 1..MAX_EFFECT_SLOTS {
            assert!(effect_on_track(&mut song, effect(), 4).ok());
        }
        assert_eq!(effect_on_track(&mut song, effect(), 4).error, Error::NoEffectSlot);
        assert_eq!(song.mixer[audio_insert as usize].effects.size(), MAX_EFFECT_SLOTS);
    }

    #[test]
    fn devices_on_session_tracks() {
        let mut song = Song::make_default();
        let channels = song.channels.size();
        // an empty track: an instrument makes it a MIDI track of a new channel
        let r = instrument_on_session_track(&mut song, &generator("Lead"), 6);
        assert!(r.ok() && !r.replaced && song.channels.size() == channels + 1);
        let ch = r.channels[0];
        assert_eq!(song.playlist_tracks[6].mode, PlaylistTrackMode::Instrument);
        // an audio effect on it: at the end of its chain
        let insert = song.channels[ch as usize].mixer_track;
        let e = effect_on_session_track(&mut song, effect(), 6);
        assert!(e.ok() && e.insert == insert && e.effect == 0);
        let e = effect_on_session_track(&mut song, effect(), 6);
        assert!(e.ok() && e.effect == 1);
        assert_eq!(song.mixer[insert as usize].effects.size(), 2);
        // another instrument: replaced, the effects stay
        let mut pad = generator("Pad");
        pad.instrument = InstrumentKind::Sampler;
        let r = instrument_on_session_track(&mut song, &pad, 6);
        assert!(r.ok() && r.replaced && r.channels == vec![ch]);
        assert_eq!(song.channels[ch as usize].instrument, InstrumentKind::Sampler);
        assert_eq!(song.mixer[insert as usize].effects.size(), 2);
        assert_eq!(song.channels.size(), channels + 1);
        // an audio track refuses an instrument
        assert!(trackmodes::make_audio_track(&mut song, 8));
        assert_eq!(instrument_on_session_track(&mut song, &generator("X"), 8).error, Error::OnlyAudioEffects);
        // out of range
        assert_eq!(instrument_on_session_track(&mut song, &generator("X"), 500).error, Error::NoTrack);
        assert_eq!(effect_on_session_track(&mut song, effect(), -1).error, Error::NoTrack);
    }

    #[test]
    fn rows_stay_ordered_and_compact() {
        let mut song = Song::make_default();
        let insert = 1;
        let mut a = effect();
        a.row = 4;
        song.mixer.edit()[insert as usize].effects.push(a);
        let mut b = effect();
        b.row = 5;
        song.mixer.edit()[insert as usize].effects.push(b);
        assert_eq!(first_free_row(&song, insert), 0);
        let at = insert_effect_at_row(&mut song, insert, effect(), 2);
        assert_eq!(at, 0);
        let rows = track_inserts::effect_rows(song.mixer[insert as usize].effects.as_slice());
        assert_eq!(rows, vec![2, 4, 5]);
        // a taken row is refused
        assert_eq!(insert_effect_at_row(&mut song, insert, effect(), 4), -1);
    }
}
