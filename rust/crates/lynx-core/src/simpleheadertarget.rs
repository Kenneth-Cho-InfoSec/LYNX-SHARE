//! The Simple headers on an FL project's tracks (round 190oo, design review 2 CS-24). Port of
//! `src/core/SimpleHeaderTarget.h` (`lynx::simplehdr`), header-only, no JUCE.
//!
//! A Simple track made in the Simple layout owns its mixer insert
//! (`simpletracks::insertOf`): its header's M, S, volume, pan and "+FX" are that insert's. A track
//! of an FL project has no insert of its own; its clips' channels play through inserts that other
//! tracks may use too. Its header follows the Clip-launch Session mixer's rule
//! (`detailchain::insertOfChannel` / `detailchain::forTrack`): the one insert all the track's clips
//! play through (one channel: that channel's insert; several channels on one insert: that insert).
//! With several inserts, or only the Master, or none, there is nothing to choose: S, volume, pan and
//! "+FX" stay hidden and M is kept. The controls never act on the Master (insert 0).
//!
//! Mute and solo, so that what the header shows is what is heard (a lit M always means this track is
//! silent):
//! - own insert (Simple's own tracks): M = the insert's mute, S = the insert's solo.
//! - borrowed insert (an FL track): M = the Playlist track's own mute (only this track's clips go
//!   silent); S = the insert's solo; volume / pan = the insert's fader and pan; "+FX" = the insert's
//!   effects.
//! - no insert (several, the Master, none): M = the Playlist track's mute; nothing else.
//!
//! Boundaries kept local, as in `song::trackstates`: `detailchain::insertOfChannel`
//! (`core/DetailChain.h`) is `insert_of_channel` below, and `simpletracks::insertOf`
//! (`core/SimpleTracks.cpp`) is `simple_insert_of` below — `SimpleTracks` itself has no port yet.
//! The Session-mixer cross-check in the C++ tests (`sessionmixer::stripOf`) is not available here;
//! its rule is exactly the borrowed-insert rule ported below.

use crate::song::clip::ClipKind;
use crate::song::links::PlaylistTrackMode;
use crate::song::song::Song;

/// One Simple header's target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderTarget {
    /// The insert S, volume, pan and "+FX" act on (> 0), -1: none (the header shows M only).
    pub insert: i32,
    /// The track's own insert (`simpletracks::insertOf`): M is the insert's mute.
    pub own: bool,
    /// How many inserts the track's clips play through.
    pub insert_count: i32,
    /// How many other tracks play through `insert` too.
    pub shared_with: i32,
    /// The first of them, -1: none.
    pub first_other: i32,
    /// All of them, ascending (the mark's hint names them).
    pub others: Vec<i32>,
}

impl Default for HeaderTarget {
    fn default() -> Self {
        Self { insert: -1, own: false, insert_count: 0, shared_with: 0, first_other: -1, others: Vec::new() }
    }
}

impl HeaderTarget {
    pub fn has_controls(&self) -> bool {
        self.insert > 0
    }
    pub fn mute_acts_on_insert(&self) -> bool {
        self.own && self.insert > 0
    }
}

fn valid_insert(song: &Song, i: i32) -> bool {
    i > 0 && (i as usize) < song.mixer.size()
}

fn valid_channel(song: &Song, channel: i32) -> bool {
    channel >= 0 && (channel as usize) < song.channels.size()
}

/// `detailchain::insertOfChannel` (`core/DetailChain.h`), kept local until that module lands
/// (the same copy `song::trackstates` uses).
fn insert_of_channel(song: &Song, channel: i32) -> i32 {
    if !valid_channel(song, channel) {
        return -1;
    }
    let t = song.channels.as_slice()[channel as usize].mixer_track;
    if t >= 0 && (t as usize) < song.mixer.size() {
        t
    } else {
        -1
    }
}

/// `simpletracks::insertOf` (`core/SimpleTracks.cpp`), kept local until `SimpleTracks` lands.
fn simple_insert_of(song: &Song, track: i32) -> i32 {
    if track < 0 || (track as usize) >= song.playlist_tracks.len() {
        return -1;
    }
    let t = &song.playlist_tracks[track as usize];
    if t.mode == PlaylistTrackMode::Instrument && valid_channel(song, t.channel) {
        let insert = song.channels.as_slice()[t.channel as usize].mixer_track;
        if valid_insert(song, insert) {
            return insert;
        }
        return if valid_insert(song, t.mixer_track) { t.mixer_track } else { -1 };
    }
    if t.mode == PlaylistTrackMode::Audio && valid_insert(song, t.mixer_track) {
        return t.mixer_track;
    }
    -1
}

/// Every track's target, tracks 0 .. max (playlistTracks, the highest clip track + 1) - 1, in one
/// pass over the clips (the Playlist and the clip grid).
pub fn header_targets(song: &Song) -> Vec<HeaderTarget> {
    let mut tracks = song.playlist_tracks.len() as i32;
    for clip in song.playlist.as_slice() {
        tracks = tracks.max(clip.track + 1);
    }
    if let Some(grid) = &song.clip_grid {
        for clip in &grid.clips {
            tracks = tracks.max(clip.track + 1);
        }
    }
    tracks = tracks.clamp(0, 4096);

    let mut out: Vec<HeaderTarget> = (0..tracks).map(|_| HeaderTarget::default()).collect();
    let mut channels: Vec<Vec<i32>> = vec![Vec::new(); tracks.max(0) as usize];
    let mut pattern_channels: Vec<Vec<i32>> = vec![Vec::new(); song.patterns.len()];
    let mut pattern_read = vec![false; song.patterns.len()];

    let scan = |clips: &[crate::song::clip::Clip],
                channels: &mut Vec<Vec<i32>>,
                pattern_channels: &mut Vec<Vec<i32>>,
                pattern_read: &mut Vec<bool>| {
        for clip in clips {
            if clip.track < 0 || clip.track >= tracks || clip.length <= 0 {
                continue;
            }
            let list = &mut channels[clip.track as usize];
            if clip.kind == ClipKind::Audio {
                if valid_channel(song, clip.channel) {
                    list.push(clip.channel);
                }
            } else if clip.kind == ClipKind::Pattern
                && clip.pattern >= 0
                && (clip.pattern as usize) < song.patterns.len()
            {
                let p = clip.pattern as usize;
                if !pattern_read[p] {
                    pattern_read[p] = true;
                    for n in song.patterns[p].notes.as_slice() {
                        if valid_channel(song, n.channel) {
                            pattern_channels[p].push(n.channel);
                        }
                    }
                    pattern_channels[p].sort();
                    pattern_channels[p].dedup();
                }
                let add: Vec<i32> = pattern_channels[p].clone();
                list.extend(add);
            }
        }
    };
    scan(song.playlist.as_slice(), &mut channels, &mut pattern_channels, &mut pattern_read);
    if let Some(grid) = &song.clip_grid {
        scan(&grid.clips, &mut channels, &mut pattern_channels, &mut pattern_read);
    }

    let mixer_size = song.mixer.size() as i32;
    // The inserts each track plays through (its own insert too), for the "shared" mark.
    let mut tracks_of_insert: Vec<Vec<i32>> = vec![Vec::new(); mixer_size.max(0) as usize];
    for t in 0..tracks {
        let list = &mut channels[t as usize];
        list.sort();
        list.dedup();
        let mut inserts: Vec<i32> = Vec::new();
        for &ch in list.iter() {
            let i = insert_of_channel(song, ch);
            if i >= 0 {
                inserts.push(i);
            }
        }
        inserts.sort();
        inserts.dedup();

        let h = &mut out[t as usize];
        h.insert_count = inserts.len() as i32;

        let own_insert = simple_insert_of(song, t);
        if valid_insert(song, own_insert) {
            h.insert = own_insert;
            h.own = true;
        } else {
            // The Session mixer's rule: a track in FL's track mode decides by its mode;
            // `simple_insert_of` found no insert of its own there, so it is the Master or none (-1).
            let by_mode = match song.playlist_tracks.get(t as usize) {
                Some(pt) => {
                    (pt.mode == PlaylistTrackMode::Instrument && valid_channel(song, pt.channel))
                        || (pt.mode == PlaylistTrackMode::Audio
                            && pt.mixer_track >= 0
                            && pt.mixer_track < mixer_size)
                }
                None => false,
            };
            let mut insert = -1;
            if !by_mode {
                if list.len() == 1 {
                    insert = insert_of_channel(song, list[0]);
                } else if inserts.len() == 1 {
                    insert = inserts[0];
                }
            }
            h.insert = if valid_insert(song, insert) { insert } else { -1 };
        }
        if h.insert > 0 && !inserts.contains(&h.insert) {
            inserts.push(h.insert);
        }
        for i in inserts {
            if i >= 0 && i < mixer_size {
                tracks_of_insert[i as usize].push(t);
            }
        }
    }
    for t in 0..tracks {
        let insert = out[t as usize].insert;
        if insert <= 0 {
            continue;
        }
        for &other in &tracks_of_insert[insert as usize] {
            if other != t {
                let h = &mut out[t as usize];
                if h.first_other < 0 {
                    h.first_other = other;
                }
                h.others.push(other);
                h.shared_with += 1;
            }
        }
    }
    out
}

/// One track's target (the tests; the headers keep `header_targets`' list per published song).
pub fn header_target(song: &Song, track: i32) -> HeaderTarget {
    let all = header_targets(song);
    if track >= 0 && (track as usize) < all.len() {
        all[track as usize].clone()
    } else {
        HeaderTarget::default()
    }
}

// --- what the header's M and S show and do --------------------------------------------------------------------------

/// M lit: the track is silent through what M switches.
pub fn mute_lit(song: &Song, track: i32, h: &HeaderTarget) -> bool {
    if h.mute_acts_on_insert() && (h.insert as usize) < song.mixer.size() {
        return song.mixer[h.insert as usize].muted;
    }
    song.is_track_muted(track)
}

pub fn toggle_mute(song: &mut Song, track: i32, h: &HeaderTarget) {
    if h.mute_acts_on_insert() && (h.insert as usize) < song.mixer.size() {
        let insert = h.insert as usize;
        song.mixer[insert].muted = !song.mixer[insert].muted;
        return;
    }
    if track < 0 {
        return;
    }
    if (track as usize) >= song.playlist_tracks.len() {
        song.playlist_tracks.resize(track as usize + 1, Default::default());
    }
    let t = track as usize;
    song.playlist_tracks[t].muted = !song.playlist_tracks[t].muted;
}

/// S: the insert's solo (own or borrowed); nothing without an insert (never the Master's).
pub fn solo_lit(song: &Song, h: &HeaderTarget) -> bool {
    h.insert > 0 && (h.insert as usize) < song.mixer.size() && song.mixer[h.insert as usize].solo
}

pub fn toggle_solo(song: &mut Song, h: &HeaderTarget) {
    if h.insert > 0 && (h.insert as usize) < song.mixer.size() {
        let insert = h.insert as usize;
        song.mixer[insert].solo = !song.mixer[insert].solo;
    }
}

/// Volume (fader position 0..1) and pan (-1..1) of the insert; nothing without one.
pub fn set_level(song: &mut Song, h: &HeaderTarget, volume: f32, pan: f32) -> bool {
    if h.insert <= 0 || (h.insert as usize) >= song.mixer.size() {
        return false;
    }
    let m = &mut song.mixer[h.insert as usize];
    m.volume = volume.clamp(0.0, 1.0);
    m.pan = pan.clamp(-1.0, 1.0);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cowvector::CowVector;
    use crate::song::channel::{ChannelDef, InstrumentKind};
    use crate::song::clip::Clip;
    use crate::song::meter::PPQ;
    use crate::song::note::Note;
    use crate::song::pattern::Pattern;
    use crate::song::playlist::PlaylistTrack;

    /// The C++ fixture (SimpleFl190ooTests.inc): channels 0 KICK and 1 CLAP on insert 2 (shared),
    /// 2 SNARE on insert 3, 3 RIDE on the Master (0), 4 TOM on insert 4. Track 0 plays KICK,
    /// 1 CLAP, 2 SNARE, 3 a pattern with SNARE and TOM (two inserts), 4 RIDE (the Master), 5 empty;
    /// no track mode anywhere (FL's default tracks).
    fn fl_song() -> Song {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(4));
        let routes = [2, 2, 3, 0, 4];
        for route in routes.iter() {
            let mut d = ChannelDef::default();
            d.instrument = InstrumentKind::Synth;
            d.mixer_track = *route;
            s.channels.push(d);
        }
        s.playlist_tracks.resize(6, PlaylistTrack::default());
        let place = |s: &mut Song, track: i32, channels: &[i32]| {
            let mut p = Pattern::default();
            for (i, ch) in channels.iter().enumerate() {
                let n = Note {
                    channel: *ch,
                    start: i as i64 * PPQ,
                    length: PPQ / 2,
                    ..Default::default()
                };
                p.notes.push(n);
            }
            s.patterns.push(p);
            let pattern = s.patterns.len() as i32 - 1;
            s.playlist.push(Clip {
                kind: ClipKind::Pattern,
                pattern,
                track,
                start: 0,
                length: 4 * PPQ,
                ..Default::default()
            });
        };
        place(&mut s, 0, &[0]);
        place(&mut s, 1, &[1]);
        place(&mut s, 2, &[2]);
        place(&mut s, 3, &[2, 4]);
        place(&mut s, 4, &[3]);
        s
    }

    #[test]
    fn fl_track_gets_the_session_mixer_insert() {
        let s = fl_song();
        let all = header_targets(&s);
        assert!(all.len() >= 6);
        // One track whose clips all play through one insert: that insert, borrowed, not its own.
        assert_eq!((all[0].insert, all[0].own, all[0].insert_count, all[0].has_controls()), (2, false, 1, true));
        assert_eq!((all[2].insert, all[2].own), (3, false));
        // A track past the end of the list: nothing.
        let none = header_target(&s, 40);
        assert_eq!((none.insert, none.has_controls()), (-1, false));
        assert_eq!(header_target(&s, -1).insert, -1);
    }

    #[test]
    fn shared_insert_mute_solo_volume() {
        let mut s = fl_song();
        let kick = header_target(&s, 0);
        let clap = header_target(&s, 1);
        // KICK and CLAP play through insert 2: both headers act on it and each names the other.
        assert_eq!((kick.insert, clap.insert), (2, 2));
        assert_eq!((kick.shared_with, kick.first_other, kick.others.as_slice()), (1, 1, &[1][..]));
        assert_eq!((clap.shared_with, clap.first_other), (1, 0));
        // SNARE's insert 3 is also played by track 3 (whose clips use inserts 3 and 4).
        let snare = header_target(&s, 2);
        assert_eq!((snare.shared_with, snare.first_other), (1, 3));

        // M on KICK: the Playlist track's mute. KICK is silent (lit), CLAP keeps playing (unlit),
        // the insert is not muted.
        assert!(!kick.mute_acts_on_insert());
        toggle_mute(&mut s, 0, &kick);
        assert!(s.is_track_muted(0) && mute_lit(&s, 0, &kick));
        assert!(!s.is_track_muted(1) && !mute_lit(&s, 1, &clap));
        assert!(!s.mixer[2].muted);
        toggle_mute(&mut s, 0, &kick);
        assert!(!s.is_track_muted(0) && !mute_lit(&s, 0, &kick));
        // A mute of the insert from the Mixer does not light the borrowed M.
        s.mixer[2].muted = true;
        assert!(!mute_lit(&s, 0, &kick));
        s.mixer[2].muted = false;

        // S on KICK: the insert's solo, lit on both headers that share it.
        toggle_solo(&mut s, &kick);
        assert!(s.mixer[2].solo && solo_lit(&s, &kick) && solo_lit(&s, &clap));
        assert!(!solo_lit(&s, &snare));
        toggle_solo(&mut s, &clap);
        assert!(!s.mixer[2].solo);

        // Volume / pan: the insert's, so both headers read the new level. The Master untouched.
        let master_volume = s.mixer[0].volume;
        assert!(set_level(&mut s, &clap, 0.5, -0.25));
        assert_eq!((s.mixer[2].volume, s.mixer[2].pan), (0.5, -0.25));
        assert_eq!(s.mixer[0].volume, master_volume);
        // Level clamps, as the C++ `std::clamp` does.
        assert!(set_level(&mut s, &clap, 7.0, -9.0));
        assert_eq!((s.mixer[2].volume, s.mixer[2].pan), (1.0, -1.0));
    }

    #[test]
    fn two_inserts_and_the_master_keep_only_m() {
        let mut s = fl_song();
        // Track 3: SNARE (insert 3) and TOM (insert 4) — several inserts: nothing chosen.
        let both = header_target(&s, 3);
        assert_eq!((both.insert, both.insert_count, both.has_controls(), both.shared_with), (-1, 2, false, 0));
        // Track 4: RIDE on the Master — no controls; nothing ever edits insert 0.
        let master = header_target(&s, 4);
        assert_eq!((master.insert, master.insert_count, master.has_controls()), (-1, 1, false));
        let (mv, mp, mm, ms) = (s.mixer[0].volume, s.mixer[0].pan, s.mixer[0].muted, s.mixer[0].solo);
        toggle_solo(&mut s, &master);
        assert!(!set_level(&mut s, &master, 0.1, 1.0));
        toggle_mute(&mut s, 4, &master); // M: the Playlist track
        assert_eq!((s.mixer[0].volume, s.mixer[0].pan, s.mixer[0].muted, s.mixer[0].solo), (mv, mp, mm, ms));
        assert!(s.is_track_muted(4) && mute_lit(&s, 4, &master));
        // The empty track.
        assert_eq!((header_target(&s, 5).insert, header_target(&s, 5).insert_count), (-1, 0));
        // An FL audio track linked to the Master (track mode): the Master again, no controls.
        s.playlist_tracks[5].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[5].mixer_track = 0;
        let t5 = header_target(&s, 5);
        assert_eq!(t5.insert, -1);
        assert!(!t5.has_controls());
    }

    #[test]
    fn simple_tracks_keep_their_own_insert() {
        // The C++ test builds this with `simpletracks::addTrack` (unported); the same song state
        // `insertOf` reads back is an instrument track whose channel plays through insert 2.
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(4));
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Synth;
        c.mixer_track = 2;
        s.channels.push(c);
        s.playlist_tracks.resize(1, PlaylistTrack::default());
        s.playlist_tracks[0].mode = PlaylistTrackMode::Instrument;
        s.playlist_tracks[0].channel = 0;

        let own = header_target(&s, 0);
        assert!(own.own && own.insert == 2 && own.mute_acts_on_insert() && own.shared_with == 0);
        // M on a Simple track is its insert's mute, as before this round.
        toggle_mute(&mut s, 0, &own);
        assert!(s.mixer[2].muted && mute_lit(&s, 0, &own) && !s.is_track_muted(0));
        toggle_solo(&mut s, &own);
        assert!(s.mixer[2].solo && solo_lit(&s, &own));
        assert!(set_level(&mut s, &own, 0.25, 0.5));
        assert_eq!((s.mixer[2].volume, s.mixer[2].pan), (0.25, 0.5));
    }

    #[test]
    fn boundaries_audio_clips_grid_and_growth() {
        // Audio clips contribute their channel; zero-length clips do not; a clip past the track
        // list grows the targets (and the C++ clamp of 4096 tracks applies).
        let mut s = fl_song();
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 4, track: 5, length: PPQ, ..Default::default() });
        let t5 = header_target(&s, 5); // TOM's channel -> insert 4, borrowed
        assert_eq!((t5.insert, t5.own, t5.insert_count), (4, false, 1));
        assert_eq!(t5.shared_with, 1); // track 3 also plays through insert 4

        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 2, track: 5, length: 0, ..Default::default() });
        assert_eq!(header_target(&s, 5).insert_count, 1);

        // A grid clip on a track beyond the list: targets grow to it.
        s.clip_grid = Some(crate::song::project::ClipGrid::default());
        s.clip_grid.as_mut().unwrap().clips.push(Clip {
            kind: ClipKind::Audio,
            channel: 0,
            track: 9,
            length: PPQ,
            ..Default::default()
        });
        let all = header_targets(&s);
        assert_eq!(all.len(), 10);
        assert_eq!(all[9].insert, 2);

        // toggle_mute on a track past the list grows the Playlist tracks (C++ resize).
        let before = s.playlist_tracks.len();
        toggle_mute(&mut s, before as i32 + 2, &HeaderTarget::default());
        assert_eq!(s.playlist_tracks.len(), before + 3);
        assert!(s.playlist_tracks[before + 2].muted);
        toggle_mute(&mut s, -1, &HeaderTarget::default()); // negative: no-op, no panic
    }
}
