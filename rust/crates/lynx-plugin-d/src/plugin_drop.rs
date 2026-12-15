//! A plugin dragged from the Browser's Plugin database (or the Plugin picker) onto the tracks.
//! Port of `src/core/PluginDrop.h` (Issue #152 point 6, round 190hf): the FL Playlist
//! track-header workflow (`generatorOnTracks` / `effectOnTrack`) and the Live Clip-launch
//! Session-track workflow (`instrumentOnSessionTrack` / `effectOnSessionTrack`).

use lynx_core::song::arrangeops;
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::mixer::{EffectSlot, MAX_EFFECT_SLOTS};
use lynx_core::song::mixerops;
use lynx_core::song::playlistops::trackmodes;
use lynx_core::song::rackops;
use lynx_core::song::song::Song;
use lynx_core::song::trackstates;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Error {
    #[default]
    None,
    TooMany,            // FL: "Can't load more than 20 instruments at once."
    NoMixerTrack,       // FL: "Can't create instrument/audio track" / "No available mixer track was found."
    NotInstrumentTrack, // FL: "This generator can't be used as an instrument track."
    NoEffectSlot,       // FL: "There are no available effect slots on the mixer track."
    OnlyGenerators,     // FL: an effect on an unassigned header, "Only generators can be used as instrument tracks."
    NoTrack,            // nothing to drop on (no track there)
    OnlyAudioEffects,   // Live: an instrument on an audio track (status bar)
    NoInsert,           // Live: the track plays through several inserts (or none it owns)
}

/// FL 0x12ebbd0.
pub const MAX_INSTRUMENTS_AT_ONCE: i32 = 20;
/// FL asks "Are you sure you want to load N plugins at once?" above this.
pub const ASK_ABOVE_INSTRUMENTS: i32 = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Result {
    pub error: Error,
    pub tracks: Vec<i32>,   // the tracks that took the plugin
    pub channels: Vec<i32>, // their channels (new or replaced), in the same order
    pub insert: i32,        // an effect: the mixer track it went to
    pub effect: i32,        // an effect: its index in that insert's chain
    pub replaced: bool,     // a generator replaced an instrument track's (all of them, FL's "replace instrument track")
}

impl Result {
    fn new() -> Self {
        Self { error: Error::None, tracks: Vec::new(), channels: Vec::new(), insert: -1, effect: -1, replaced: false }
    }
    pub fn ok(&self) -> bool {
        self.error == Error::None
    }
}

/// FL: the tracks a generator dropped on header `target` goes to: the selection when `target`
/// is in it, else `target` alone (FL makes it the only selected track first).
pub fn generator_targets(target: i32, selected: &[i32]) -> Vec<i32> {
    if target < 0 {
        return Vec::new();
    }
    if !selected.contains(&target) {
        return vec![target];
    }
    let mut tracks = selected.to_vec();
    tracks.sort();
    tracks.dedup();
    tracks
}

pub fn is_instrument_track(song: &Song, track: i32) -> bool {
    track >= 0
        && (track as usize) < song.playlist_tracks.len()
        && song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Instrument
        && song.playlist_tracks[track as usize].channel >= 0
        && (song.playlist_tracks[track as usize].channel as usize) < song.channels.size()
}

/// Live: does the track hold audio (an audio track, or audio clips and no instrument)?
pub fn is_audio_track(song: &Song, track: i32) -> bool {
    if track >= 0
        && (track as usize) < song.playlist_tracks.len()
        && song.playlist_tracks[track as usize].mode == PlaylistTrackMode::Audio
    {
        return true;
    }
    let chain = trackstates::for_track(song, track);
    chain.channel < 0 && !chain.channels.is_empty()
}

mod detail {
    use super::*;

    // FL 0xe71980 on one unassigned / audio track: a new channel of `generator` and that track
    // its instrument track.
    pub fn make_instrument_track_of(song: &mut Song, generator: &ChannelDef, track: i32) -> (Error, i32) {
        if generator.instrument == InstrumentKind::AudioClip || generator.instrument == InstrumentKind::Controller {
            return (Error::NotInstrumentTrack, -1);
        }
        let channel = trackmodes::add_instrument_track(song, generator.clone(), track);
        if channel >= 0 {
            (Error::None, channel)
        } else {
            (Error::NoMixerTrack, -1)
        }
    }

    // An instrument track's channel gets `generator` (FL's "replace instrument track"); a channel
    // left without a mixer track of its own gets a free one (FL's "auto assign mixer track").
    pub fn replace_instrument(song: &mut Song, channel: i32, generator: ChannelDef) -> bool {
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

    // FL 0x12a7350: the first empty slot (row 0..maxEffectSlots) of insert `insert`, -1 when
    // all the rows are taken.
    pub fn first_free_row(song: &Song, insert: i32) -> i32 {
        let rows = mixerops::effect_rows(&song.mixer[insert as usize].effects);
        for row in 0..MAX_EFFECT_SLOTS as i32 {
            if !rows.contains(&row) {
                return row;
            }
        }
        -1
    }

    // `detailchain::insertEffectAt` (core/DetailChain.h): puts `fx` into insert `track`'s chain
    // at `position`; with no free row between its neighbours the effects after it move one row
    // down where there is room, else the ones before it move up, else the chain is packed from
    // the top. Returns the new effect's index, or -1.
    pub fn insert_effect_at(song: &mut Song, track: i32, fx: EffectSlot, position: i32) -> i32 {
        if track < 0 || track as usize >= song.mixer.size() {
            return -1;
        }
        let n = song.mixer[track as usize].effects.size() as i32;
        if n as usize >= MAX_EFFECT_SLOTS {
            return -1;
        }
        let position = position.clamp(0, n);
        let max = MAX_EFFECT_SLOTS as i32;
        let rows = mixerops::effect_rows(&song.mixer[track as usize].effects);
        let row_at = |i: i32, rows: &[i32], n: i32| -> i32 {
            if i < 0 {
                -1
            } else if i >= n {
                max
            } else {
                rows[i as usize]
            }
        };

        if row_at(position, &rows, n) - row_at(position - 1, &rows, n) < 2 {
            let mut want = rows.clone();
            let mut done = false;
            // The effects from `position` on, one row further down each where needed.
            {
                let mut next = row_at(position - 1, &rows, n) + 2;
                for i in position..n {
                    want[i as usize] = rows[i as usize].max(next);
                    next = want[i as usize] + 1;
                }
            }
            if position < n && want[(n - 1) as usize] < max {
                for i in (position..n).rev() {
                    // (from the last: each target row is free)
                    mixerops::move_effect_to_row(song, track, i, want[i as usize]);
                }
                done = true;
            }
            if !done {
                want = rows.clone();
                let mut next = row_at(position, &rows, n) - 2;
                for i in (0..position).rev() {
                    want[i as usize] = rows[i as usize].min(next);
                    next = want[i as usize] - 1;
                }
                if position > 0 && want[0] >= 0 {
                    for i in 0..position {
                        // (from the first: each target row is free)
                        mixerops::move_effect_to_row(song, track, i, want[i as usize]);
                    }
                    done = true;
                }
            }
            if !done {
                // Packed: rows 0.. with a hole at `position`.
                for i in 0..n {
                    mixerops::move_effect_to_row(song, track, i, i);
                }
                for i in (position..n).rev() {
                    mixerops::move_effect_to_row(song, track, i, i + 1);
                }
            }
        }
        let after = mixerops::effect_rows(&song.mixer[track as usize].effects);
        let row = if position == 0 {
            if n == 0 {
                0
            } else {
                (after[0] - 1).max(0)
            }
        } else {
            after[(position - 1) as usize] + 1
        };
        mixerops::insert_effect_at_row(song, track, fx, row)
    }
}

/// FL (0x12ebbd0): one generator onto Playlist tracks `tracks` (`generator_targets`). More than
/// 20: `TooMany` and nothing changes. Each instrument track gets the plugin in place of its
/// channel's generator; each other track becomes the instrument track of a new channel. Stops
/// at the first track that fails (the ones before keep theirs, as in FL).
pub fn generator_on_tracks(song: &mut Song, generator: &ChannelDef, tracks: &[i32]) -> Result {
    let mut r = Result::new();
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
            if !detail::replace_instrument(song, channel, generator.clone()) {
                r.error = Error::NoTrack;
                break;
            }
        } else {
            r.replaced = false;
            let (e, ch) = detail::make_instrument_track_of(song, generator, track);
            if e != Error::None {
                r.error = e;
                break;
            }
            channel = ch;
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
pub fn effect_on_track(song: &mut Song, fx: EffectSlot, track: i32) -> Result {
    let mut r = Result::new();
    if track < 0
        || track as usize >= song.playlist_tracks.len()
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
    let row = detail::first_free_row(song, insert);
    let index = if row >= 0 {
        mixerops::insert_effect_at_row(song, insert, fx, row)
    } else {
        -1
    };
    if index < 0 {
        r.error = Error::NoEffectSlot;
        return r;
    }
    r.insert = insert;
    r.effect = index;
    r.tracks.push(track);
    r
}

/// Live: an instrument dropped on a Session track (a grid column). Its instrument replaced (the
/// track's chain keeps its effects), an empty track made a MIDI track of a new channel (Live's
/// drop area: a new MIDI track), an audio track refused (`OnlyAudioEffects`).
pub fn instrument_on_session_track(song: &mut Song, generator: &ChannelDef, track: i32) -> Result {
    let mut r = Result::new();
    if track < 0 || track >= 500 {
        r.error = Error::NoTrack;
        return r;
    }
    let chain = trackstates::for_track(song, track);
    if chain.channel >= 0 && song.channels[chain.channel as usize].instrument != InstrumentKind::AudioClip {
        if generator.instrument == InstrumentKind::AudioClip || generator.instrument == InstrumentKind::Controller {
            r.error = Error::NotInstrumentTrack;
            return r;
        }
        if !detail::replace_instrument(song, chain.channel, generator.clone()) {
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
    let (e, channel) = detail::make_instrument_track_of(song, generator, track);
    if e != Error::None {
        r.error = e;
        return r;
    }
    r.channels.push(channel);
    r.tracks.push(track);
    r
}

/// Live: an audio effect dropped on a Session track: at the end of its chain (the insert it
/// plays through). An empty track becomes an audio track on a free mixer track holding it
/// (Live's drop area: a new audio track).
pub fn effect_on_session_track(song: &mut Song, fx: EffectSlot, track: i32) -> Result {
    let mut r = Result::new();
    if track < 0 || track >= 500 {
        r.error = Error::NoTrack;
        return r;
    }
    let mut chain = trackstates::for_track(song, track);
    if chain.empty() && chain.channels.is_empty() {
        let mixer = trackmodes::free_mixer_track(song);
        if mixer <= 0 || trackmodes::assign_audio_tracks(song, &[track], mixer) != 1 {
            r.error = Error::NoMixerTrack;
            return r;
        }
        chain = trackstates::for_track(song, track);
    }
    let insert = chain.insert;
    if insert <= 0 || insert as usize >= song.mixer.size() {
        r.error = Error::NoInsert;
        return r;
    }
    let at = song.mixer[insert as usize].effects.size() as i32;
    let index = detail::insert_effect_at(song, insert, fx, at);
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
    use lynx_core::song::links::PlaylistTrackMode;
    use lynx_core::song::mixer::EffectKind;

    fn generator(name: &str) -> ChannelDef {
        ChannelDef { name: name.to_string(), instrument: InstrumentKind::Synth, ..Default::default() }
    }

    fn effect() -> EffectSlot {
        EffectSlot { kind: EffectKind::Eq, ..Default::default() }
    }

    // tests/PluginDrop190hfTests.inc
    #[test]
    fn fl_targets_follow_the_selection() {
        // A header outside the selection: that track alone (FL selects it first).
        assert_eq!(generator_targets(5, &[1, 2]), vec![5]);
        // Inside it: every selected track, in order.
        assert_eq!(generator_targets(2, &[4, 2, 1]), vec![1, 2, 4]);
        assert!(generator_targets(-1, &[1]).is_empty());
    }

    #[test]
    fn fl_generator_on_headers() {
        let mut song = Song::make_default();
        let channels = song.channels.size();
        // An unassigned track becomes, in place, the instrument track of a new channel on a
        // free mixer track.
        let r = generator_on_tracks(&mut song, &generator("Lead"), &[3]);
        assert!(r.ok() && !r.replaced && r.tracks == vec![3] && song.channels.size() == channels + 1);
        if r.ok() && r.channels.len() == 1 {
            let ch = r.channels[0];
            assert_eq!(ch as usize, channels);
            assert_eq!(song.channels[ch as usize].name, "Lead");
            assert_eq!(song.playlist_tracks[3].mode, PlaylistTrackMode::Instrument);
            assert_eq!(song.playlist_tracks[3].channel, ch);
            assert!(song.channels[ch as usize].mixer_track > 0);
            // The same track again: its channel's generator is replaced (channel, insert and
            // track stay).
            let insert = song.channels[ch as usize].mixer_track;
            let mut pad = generator("Pad");
            pad.instrument = InstrumentKind::Sampler;
            let again = generator_on_tracks(&mut song, &pad, &[3]);
            assert!(again.ok() && again.replaced && again.channels == vec![ch] && song.channels.size() == channels + 1);
            assert_eq!(song.channels[ch as usize].instrument, InstrumentKind::Sampler);
            assert_eq!(song.channels[ch as usize].mixer_track, insert);
            assert_eq!(song.playlist_tracks[3].channel, ch);
        }
        // Several selected tracks: each one (here two new instrument tracks).
        let r = generator_on_tracks(&mut song, &generator("Keys"), &[5, 6]);
        assert!(r.ok() && r.tracks == vec![5, 6] && r.channels.len() == 2 && song.channels.size() == channels + 3);
        // More than 20: refused, nothing changes.
        let many: Vec<i32> = (10..31).collect();
        let before = song.channels.size();
        assert_eq!(generator_on_tracks(&mut song, &generator("X"), &many).error, Error::TooMany);
        assert_eq!(song.channels.size(), before);
        // A channel kind that can't be an instrument track (FL's error).
        let clip = ChannelDef { instrument: InstrumentKind::AudioClip, ..Default::default() };
        assert_eq!(generator_on_tracks(&mut song, &clip, &[8]).error, Error::NotInstrumentTrack);
        assert_eq!(song.channels.size(), before);
    }

    #[test]
    fn fl_effect_on_headers() {
        let mut song = Song::make_default();
        // An unassigned track: FL refuses ("Only generators can be used as instrument tracks.").
        assert_eq!(effect_on_track(&mut song, effect(), 2).error, Error::OnlyGenerators);
        // An instrument track: its channel's mixer track, first free slot.
        let r = generator_on_tracks(&mut song, &generator("Lead"), &[2]);
        assert!(r.ok());
        if !r.ok() {
            return;
        }
        let insert = song.channels[r.channels[0] as usize].mixer_track;
        let e = effect_on_track(&mut song, effect(), 2);
        assert!(e.ok() && e.insert == insert && e.effect == 0 && song.mixer[insert as usize].effects.size() == 1);
        // An audio track: its own mixer track.
        assert!(trackmodes::make_audio_track(&mut song, 4));
        let audio_insert = song.playlist_tracks[4].mixer_track;
        let e = effect_on_track(&mut song, effect(), 4);
        assert!(e.ok() && e.insert == audio_insert && song.mixer[audio_insert as usize].effects.size() == 1);
        // All the slots taken: refused. (The C++ test fills `maxEffectSlots` rows on this track.)
        for _ in 1..MAX_EFFECT_SLOTS as i32 {
            assert!(effect_on_track(&mut song, effect(), 4).ok());
        }
        assert_eq!(effect_on_track(&mut song, effect(), 4).error, Error::NoEffectSlot);
        assert_eq!(song.mixer[audio_insert as usize].effects.size(), MAX_EFFECT_SLOTS);
    }

    #[test]
    fn live_devices_on_session_tracks() {
        let mut song = Song::make_default();
        let channels = song.channels.size();
        // An empty track: an instrument makes it a MIDI track of a new channel.
        let r = instrument_on_session_track(&mut song, &generator("Lead"), 6);
        assert!(r.ok() && !r.replaced && song.channels.size() == channels + 1);
        assert_eq!(song.playlist_tracks[6].mode, PlaylistTrackMode::Instrument);
        if !r.ok() {
            return;
        }
        let ch = r.channels[0];
        // An audio effect on it: at the end of its chain.
        let insert = song.channels[ch as usize].mixer_track;
        let e = effect_on_session_track(&mut song, effect(), 6);
        assert!(e.ok() && e.insert == insert && e.effect == 0);
        let e = effect_on_session_track(&mut song, effect(), 6);
        assert!(e.ok() && e.effect == 1 && song.mixer[insert as usize].effects.size() == 2);
        // Another instrument on it: the instrument is replaced, the effects stay.
        let mut pad = generator("Pad");
        pad.instrument = InstrumentKind::Sampler;
        let r = instrument_on_session_track(&mut song, &pad, 6);
        assert!(r.ok() && r.replaced && r.channels == vec![ch]);
        assert_eq!(song.channels[ch as usize].instrument, InstrumentKind::Sampler);
        assert_eq!(song.mixer[insert as usize].effects.size(), 2);
        assert_eq!(song.channels.size(), channels + 1);
        // An empty track and an audio effect: an audio track on a free mixer track holding it.
        let e = effect_on_session_track(&mut song, effect(), 8);
        assert!(e.ok() && song.playlist_tracks[8].mode == PlaylistTrackMode::Audio);
        assert_eq!(e.insert, song.playlist_tracks[8].mixer_track);
        // An instrument on that audio track: refused.
        assert_eq!(instrument_on_session_track(&mut song, &generator("X"), 8).error, Error::OnlyAudioEffects);
        assert_eq!(song.channels.size(), channels + 1);
    }

    #[test]
    fn drop_edge_cases() {
        let mut song = Song::make_default();
        // No track / out-of-range session tracks / duplicates in the selection.
        assert_eq!(generator_on_tracks(&mut song, &generator("X"), &[]).error, Error::NoTrack);
        assert_eq!(instrument_on_session_track(&mut song, &generator("X"), -1).error, Error::NoTrack);
        assert_eq!(instrument_on_session_track(&mut song, &generator("X"), 500).error, Error::NoTrack);
        assert_eq!(effect_on_session_track(&mut song, effect(), 500).error, Error::NoTrack);
        assert_eq!(effect_on_track(&mut song, effect(), -1).error, Error::OnlyGenerators);
        assert_eq!(effect_on_track(&mut song, effect(), 9999).error, Error::OnlyGenerators);
        assert_eq!(generator_targets(2, &[2, 2, 2]), vec![2]);
        assert!(!is_instrument_track(&song, -1));
        assert!(!is_instrument_track(&song, 9999));
        // A controller can't be dropped as an instrument either.
        let ctrl = ChannelDef { instrument: InstrumentKind::Controller, ..Default::default() };
        assert_eq!(instrument_on_session_track(&mut song, &ctrl, 6).error, Error::NotInstrumentTrack);
        assert_eq!(generator_on_tracks(&mut song, &ctrl, &[6]).error, Error::NotInstrumentTrack);
    }
}
