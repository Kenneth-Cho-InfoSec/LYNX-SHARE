//! Track-only mode: the Pattern layout without the Channel rack (1 Playlist track = 1
//! instrument). Port of `src/core/TrackOnly.h`. The UI that hides the rack is host glue.

use lynx_core::cowvector::CowVector;
use lynx_core::layoutstyle;
use lynx_core::song::playlistops::trackmodes;
use lynx_core::song::rackops::split_pattern_by_channel;
use lynx_core::song::trackclips::trackonly as app_trackonly;
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::{Clip, ClipKind, InstrumentKind, Song};

pub fn enabled() -> bool {
    app_trackonly::enabled()
}

pub fn set_enabled(on: bool) {
    app_trackonly::set_enabled(on);
}

/// On, and the layout shown is the Pattern one.
pub fn active() -> bool {
    enabled() && layoutstyle::current() == layoutstyle::Style::Pattern
}

/// Whether channel `c` is an instrument the mode gives a track (generators; not audio clips,
/// automation or controllers).
pub fn wants_track(song: &Song, c: i32) -> bool {
    trackmodes::can_be_instrument_track(song, c) && song.channels[c as usize].instrument != InstrumentKind::Controller
}

/// After an edit: the channels from `channels_before` on (an edit appends the channels it adds)
/// that are instruments with no instrument track get one each, on the first free track.
/// Returns how many tracks were assigned.
pub fn follow(song: &mut Song, channels_before: usize) -> i32 {
    let mut made = 0;
    for c in channels_before as i32..song.channels.size() as i32 {
        if wants_track(song, c)
            && trackmodes::instrument_tracks_of(song, c).is_empty()
            && trackmodes::assign_to_new_instrument_track(song, c) >= 0
        {
            made += 1;
        }
    }
    made
}

/// The channel whose Piano roll a double-click on Playlist clip `clip` opens in Track-only
/// mode and in the Simple layout. `-1` when the clip is not a pattern clip on an instrument
/// track, or when its pattern holds notes of another channel.
pub fn piano_roll_channel_of(song: &Song, clip: i32) -> i32 {
    if clip < 0 || clip as usize >= song.playlist.size() {
        return -1;
    }
    let c = &song.playlist[clip as usize];
    if c.kind != ClipKind::Pattern
        || c.track < 0
        || c.track as usize >= song.playlist_tracks.len()
        || c.pattern < 0
        || c.pattern as usize >= song.patterns.len()
    {
        return -1;
    }
    let track = &song.playlist_tracks[c.track as usize];
    let channel = track.channel;
    if track.mode != PlaylistTrackMode::Instrument || channel < 0 || channel as usize >= song.channels.size() {
        return -1;
    }
    let notes = &song.patterns[c.pattern as usize].notes;
    if notes.iter().all(|n| n.channel == channel) {
        channel
    } else {
        -1
    }
}

/// The channel whose notes an editor opened on a clip of pattern `pattern` shows, for a clip
/// on a track that plays `track_channel` (-1: none). The track's instrument when the clip
/// holds notes of it or none at all; else the channel that holds most of them (the lowest on
/// a tie). -1 when the pattern does not exist, or has no notes and `track_channel` is -1.
pub fn notes_channel_of(song: &Song, pattern: i32, track_channel: i32) -> i32 {
    if pattern < 0 || pattern as usize >= song.patterns.len() {
        return -1;
    }
    let notes = &song.patterns[pattern as usize].notes;
    let channels = song.channels.size() as i32;
    let own_valid = track_channel >= 0 && track_channel < channels;
    if own_valid && (notes.is_empty() || notes.iter().any(|n| n.channel == track_channel)) {
        return track_channel;
    }
    let mut counts = vec![0i32; channels.max(0) as usize];
    for n in notes.iter() {
        if n.channel >= 0 && n.channel < channels {
            counts[n.channel as usize] += 1;
        }
    }
    let mut best = -1;
    for c in 0..channels {
        if counts[c as usize] > 0 && (best < 0 || counts[c as usize] > counts[best as usize]) {
            best = c;
        }
    }
    if best >= 0 {
        best
    } else if own_valid {
        track_channel
    } else {
        -1
    }
}

/// A clip moved to another track in Track-only mode and in the Simple layout plays that
/// track's instrument. The Pattern layout keeps FL's way.
pub fn clips_follow_tracks() -> bool {
    active() || layoutstyle::current() == layoutstyle::Style::Simple
}

/// The moved clips that follow their track (port of `followTracks`, which lives in the core).
pub fn follow_tracks(song: &mut Song, moved: &[i32]) -> i32 {
    app_trackonly::follow_tracks(song, moved)
}

/// "Give every instrument its own track": each instrument channel without an instrument
/// track gets one. Returns how many.
pub fn assign_all(song: &mut Song) -> i32 {
    follow(song, 0)
}

/// The instruments that have no instrument track yet (what [`assign_all`] would give one).
pub fn without_track(song: &Song) -> i32 {
    let mut n = 0;
    for c in 0..song.channels.size() as i32 {
        if wants_track(song, c) && trackmodes::instrument_tracks_of(song, c).is_empty() {
            n += 1;
        }
    }
    n
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConvertReport {
    pub clips_moved: i32,    // pattern clips that went onto instrument tracks (each part counted)
    pub patterns_split: i32,  // patterns split by channel
    pub tracks_made: i32,     // instrument tracks made
}

fn channels_of(song: &Song, pattern: i32) -> Vec<i32> {
    let mut out = Vec::new();
    if pattern >= 0 && (pattern as usize) < song.patterns.len() {
        for n in song.patterns[pattern as usize].notes.iter() {
            if !out.contains(&n.channel) {
                out.push(n.channel);
            }
        }
    }
    out.sort();
    out
}

fn home_of(song: &mut Song, report: &mut ConvertReport, channel: i32) -> i32 {
    if channel < 0 || channel as usize >= song.channels.size() || !wants_track(song, channel) {
        return -1;
    }
    let tracks = trackmodes::instrument_tracks_of(song, channel);
    if let Some(&first) = tracks.first() {
        return first;
    }
    let made = trackmodes::assign_to_new_instrument_track(song, channel);
    if made >= 0 {
        report.tracks_made += 1;
    }
    made
}

/// "Convert project to Track-only": every pattern clip of the current arrangement whose
/// pattern holds notes is split by channel and each part goes onto its channel's instrument
/// track, made when the channel has none.
pub fn convert_project(song: &mut Song) -> ConvertReport {
    let mut report = ConvertReport::default();

    // the patterns the arrangement's clips play, split once each (from the last: the indices
    // before stay valid)
    let mut used: Vec<i32> = song
        .playlist
        .iter()
        .filter(|c| {
            c.kind == ClipKind::Pattern && c.grid_slot < 0 && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len()
        })
        .map(|c| c.pattern)
        .collect();
    used.sort();
    used.dedup();
    // a pattern another clip list plays too (another arrangement, the clip grid, a track
    // version) is left whole: splitting it would take its other channels out of those clips
    {
        let mut elsewhere = vec![false; song.patterns.len()];
        song.for_each_stored_clip_list(|list| {
            for c in list.iter() {
                if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < elsewhere.len() {
                    elsewhere[c.pattern as usize] = true;
                }
            }
        });
        used.retain(|&p| !elsewhere[p as usize]);
    }
    let mut parts: Vec<Vec<(i32, i32)>> = vec![Vec::new(); song.patterns.len()]; // per original pattern: (channel, pattern)
    for &p in used.iter().rev() {
        let channels = channels_of(song, p);
        if channels.is_empty() {
            continue;
        }
        if channels.len() > 1 && split_pattern_by_channel(song, p, true) > 0 {
            report.patterns_split += 1;
        }
        let list = &mut parts[p as usize];
        for (k, &channel) in channels.iter().enumerate() {
            list.push((channel, p + k as i32));
        }
    }
    // (the patterns after a split one moved down: map the old indices to the new ones)
    let mut shift = vec![0i32; parts.len()];
    let mut added = 0;
    for (p, list) in parts.iter().enumerate() {
        shift[p] = added;
        if !list.is_empty() {
            added += list.len() as i32 - 1;
        }
    }
    for (p, list) in parts.iter_mut().enumerate() {
        for part in list.iter_mut() {
            part.1 += shift[p];
        }
    }

    // the clips onto their channels' tracks
    let clips = song.playlist.as_slice().to_vec();
    let mut kept: Vec<Clip> = Vec::new();
    let mut placed: Vec<Clip> = Vec::new();
    for c in clips {
        // (a pattern clip's pattern index is already the moved one; find its original by the split's parts)
        let mut list: Option<Vec<(i32, i32)>> = None;
        if c.kind == ClipKind::Pattern && c.grid_slot < 0 {
            for part in &parts {
                if let Some(first) = part.first() {
                    if first.1 == c.pattern {
                        list = Some(part.clone());
                        break;
                    }
                }
            }
        }
        let Some(list) = list else {
            kept.push(c);
            continue;
        };
        let silent = c.muted || song.is_track_muted(c.track);
        // already home: one channel, on that channel's instrument track
        if list.len() == 1
            && c.track >= 0
            && (c.track as usize) < song.playlist_tracks.len()
            && song.playlist_tracks[c.track as usize].mode == PlaylistTrackMode::Instrument
            && song.playlist_tracks[c.track as usize].channel == list[0].0
        {
            kept.push(c);
            continue;
        }
        let mut mine = Vec::new();
        let mut all = true;
        for &(channel, pattern) in &list {
            let home = home_of(song, &mut report, channel);
            if home < 0 {
                all = false;
                break;
            }
            let mut moved = c.clone();
            moved.pattern = pattern;
            moved.track = home;
            moved.muted = silent;
            mine.push(moved);
        }
        if !all {
            // (a channel that cannot have a track: the clip stays where it was, every part in it)
            for &(_, pattern) in &list {
                let mut stay = c.clone();
                stay.pattern = pattern;
                kept.push(stay);
            }
            continue;
        }
        report.clips_moved += mine.len() as i32;
        placed.extend(mine);
    }
    kept.extend(placed);
    kept.sort_by_key(|c| c.start); // stable: the C++ uses std::stable_sort
    song.playlist = CowVector::from_vec(kept);
    // every instrument a track of its own (the mode's rule), and its tracks draw new clips
    report.tracks_made += assign_all(song);
    for t in &mut song.playlist_tracks {
        if t.mode == PlaylistTrackMode::Instrument {
            t.own_clips = true;
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ;
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::{ChannelDef, Note, PlaylistTrack};

    fn note(channel: i32, key: i32) -> Note {
        Note { channel, key, ..Default::default() }
    }

    fn channel(name: &str, instrument: InstrumentKind) -> ChannelDef {
        ChannelDef { name: name.to_string(), instrument, ..Default::default() }
    }

    #[test]
    fn track_only_mode_gives_each_new_instrument_a_track() {
        let layout = layoutstyle::current();
        assert!(!enabled()); // off by default
        let mut s = Song::make_default();
        s.playlist.clear();
        s.channels.clear();
        s.channels.push(channel("Lead", InstrumentKind::Synth));
        s.channels.push(channel("Pad", InstrumentKind::Synth));
        s.channels.push(channel("Take", InstrumentKind::AudioClip));
        assert!(trackmodes::make_instrument_track(&mut s, 0, 0));
        assert_eq!(without_track(&s), 1); // (Pad; the audio clip channel never gets one)
        // the edit that adds channels: only those from `channels_before` on get a track
        let before = s.channels.size();
        s.channels.push(channel("Bass", InstrumentKind::Synth));
        assert_eq!(follow(&mut s, before), 1);
        let bass_tracks = trackmodes::instrument_tracks_of(&s, before as i32);
        assert_eq!(bass_tracks.len(), 1);
        assert_eq!(s.playlist_tracks[bass_tracks[0] as usize].mode, PlaylistTrackMode::Instrument);
        assert!(trackmodes::instrument_tracks_of(&s, 1).is_empty()); // (Pad stays as it was)
        // "give every instrument its own track"
        assert_eq!(assign_all(&mut s), 1);
        assert_eq!(without_track(&s), 0);
        assert!(trackmodes::instrument_tracks_of(&s, 2).is_empty());
        // active only in the Pattern layout with the switch on
        set_enabled(true);
        assert_eq!(active(), layoutstyle::current() == layoutstyle::Style::Pattern);
        set_enabled(false);
        assert!(!active());
        layoutstyle::set_current(layout);
    }

    #[test]
    fn track_clip_opens_its_instruments_piano_roll() {
        let mut s = Song::make_default();
        s.playlist.clear();
        for p in &mut s.patterns {
            p.notes.clear();
        }
        let channel = trackmodes::add_instrument_track(&mut s, channel("Lead", InstrumentKind::Synth), -1);
        let track = trackmodes::instrument_tracks_of(&s, channel)[0];
        let p = trackmodes::instrument_track_pattern(&mut s, track); // (the pencil's pattern: empty)
        s.playlist.push(Clip { pattern: p, track, start: 0, length: s.bar_ticks(), kind: ClipKind::Pattern, ..Default::default() });
        let empty_clip = s.playlist.size() as i32 - 1;
        let shared = Pattern { name: "Shared".into(), notes: CowVector::from_vec(vec![note(0, 60), note(channel, 64)]), ..Default::default() };
        s.patterns.push(shared);
        let shared_pattern = s.patterns.len() as i32 - 1;
        s.playlist.push(Clip {
            pattern: shared_pattern,
            track,
            start: s.bar_ticks(),
            length: s.bar_ticks(),
            kind: ClipKind::Pattern,
            ..Default::default()
        });
        let shared_clip = s.playlist.size() as i32 - 1;

        assert!(channel >= 0);
        assert_eq!(piano_roll_channel_of(&s, empty_clip), channel);
        s.patterns[s.playlist[empty_clip as usize].pattern as usize].notes.push(note(channel, 60));
        assert_eq!(piano_roll_channel_of(&s, empty_clip), channel);
        assert_eq!(piano_roll_channel_of(&s, shared_clip), -1);
        let mut unassigned = s.clone();
        unassigned.playlist.edit()[empty_clip as usize].track = 30;
        assert_eq!(piano_roll_channel_of(&unassigned, empty_clip), -1);
        let mut automation = s.clone();
        automation.playlist.edit()[empty_clip as usize].kind = ClipKind::Automation;
        assert_eq!(piano_roll_channel_of(&automation, empty_clip), -1);
        assert_eq!(piano_roll_channel_of(&s, -1), -1);
        assert_eq!(piano_roll_channel_of(&s, 99), -1);
    }

    #[test]
    fn a_clip_opens_on_the_channel_that_plays_its_notes() {
        let mut s = Song::default();
        s.channels.resize(3, ChannelDef::default());
        let mut add = |notes: Vec<Note>| {
            s.patterns.push(Pattern { notes: CowVector::from_vec(notes), ..Default::default() });
            s.patterns.len() as i32 - 1
        };
        let empty = add(Vec::new());
        let mixed = add(vec![note(1, 60), note(0, 60)]);
        let other = add(vec![note(2, 60), note(1, 60), note(2, 64)]);
        assert_eq!(notes_channel_of(&s, empty, 0), 0); // an empty clip: the track's instrument
        assert_eq!(notes_channel_of(&s, mixed, 0), 0); // notes of the track's instrument: it
        assert_eq!(notes_channel_of(&s, other, 0), 2); // only other channels' notes: the one with most
        assert_eq!(notes_channel_of(&s, other, -1), 2); // no track channel
        assert_eq!(notes_channel_of(&s, empty, -1), -1);
        assert_eq!(notes_channel_of(&s, 99, 0), -1);
    }

    #[test]
    fn clips_follow_tracks_only_in_track_only_and_simple() {
        let layout = layoutstyle::current();
        let on = enabled();
        set_enabled(false);
        layoutstyle::set_current(layoutstyle::Style::Pattern);
        assert!(!clips_follow_tracks()); // (FL)
        set_enabled(true);
        assert!(clips_follow_tracks());
        layoutstyle::set_current(layoutstyle::Style::Simple);
        assert!(clips_follow_tracks());
        layoutstyle::set_current(layoutstyle::Style::ClipLaunch);
        assert!(!clips_follow_tracks());
        layoutstyle::set_current(layout);
        set_enabled(on);
    }

    #[test]
    fn convert_project_to_track_only() {
        let mut s = Song::make_default();
        s.channels.clear();
        s.playlist.clear();
        s.patterns.clear();
        s.automations.clear();
        s.mixer = CowVector::from_vec(Song::default_mixer(4));
        s.mode = PlayMode::Song;
        for k in 0..3 {
            let name = match k {
                0 => "Bass",
                1 => "Keys",
                _ => "Pad",
            };
            let mut c = channel(name, InstrumentKind::Synth);
            c.mixer_track = 0;
            s.channels.push(c);
        }
        let both = Pattern {
            name: "Verse".into(),
            notes: CowVector::from_vec(vec![
                Note { start: 0, length: 2 * PPQ as i64, channel: 0, key: 40, ..Default::default() },
                Note { start: PPQ as i64, length: 2 * PPQ as i64, channel: 1, key: 64, ..Default::default() },
            ]),
            ..Default::default()
        };
        let pad = Pattern {
            name: "Pad".into(),
            notes: CowVector::from_vec(vec![Note { start: 0, length: 4 * PPQ as i64, channel: 2, key: 72, ..Default::default() }]),
            ..Default::default()
        };
        s.patterns = vec![both, pad];
        let clip_of = |pattern: i32, track: i32, start: i64| Clip {
            kind: ClipKind::Pattern,
            pattern,
            track,
            start,
            length: 4 * PPQ as i64,
            ..Default::default()
        };
        s.playlist = CowVector::from_vec(vec![clip_of(0, 0, 0), clip_of(0, 0, 8 * PPQ as i64), clip_of(1, 1, 0), clip_of(1, 3, 8 * PPQ as i64)]);
        s.playlist_tracks.resize(4, PlaylistTrack::default());
        s.playlist_tracks[3].muted = true;
        let before = s.clone();
        let report = convert_project(&mut s);
        assert_eq!(report.patterns_split, 1);
        assert_eq!(report.tracks_made, 3);
        assert_eq!(report.clips_moved, 6);
        // every channel on its own instrument track, its clips there and nowhere else
        for c in 0..3 {
            let tracks = trackmodes::instrument_tracks_of(&s, c);
            assert_eq!(tracks.len(), 1);
            assert!(s.playlist_tracks[tracks[0] as usize].own_clips);
            let mut mine = 0;
            for clip in s.playlist.iter() {
                if clip.track == tracks[0] {
                    mine += 1;
                    for n in s.patterns[clip.pattern as usize].notes.iter() {
                        assert_eq!(n.channel, c);
                    }
                }
            }
            assert_eq!(mine, 2);
        }
        assert_eq!(s.patterns.len(), 3);
        assert_eq!(s.patterns[0].name, "Verse - Bass");
        assert_eq!(s.patterns[1].name, "Verse - Keys");
        // the clip of the muted track stays silent
        assert_eq!(s.playlist.iter().filter(|c| c.muted).count(), 1);
        // the same notes play at the same times (the scheduler's view: every clip's notes in song time)
        let notes_of = |song: &Song| {
            let mut out = Vec::new();
            for clip in song.playlist.iter() {
                if clip.kind == ClipKind::Pattern && !clip.muted && !song.is_track_muted(clip.track) {
                    for n in song.patterns[clip.pattern as usize].notes.iter() {
                        out.push((clip.start + n.start, n.channel, n.key));
                    }
                }
            }
            out.sort();
            out
        };
        assert_eq!(notes_of(&before), notes_of(&s));
        // nothing left to do a second time
        let again = convert_project(&mut s);
        assert_eq!(again.clips_moved, 0);
        assert_eq!(again.patterns_split, 0);
    }
}
