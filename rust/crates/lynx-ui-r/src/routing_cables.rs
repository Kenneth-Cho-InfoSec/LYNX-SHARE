//! Routing cables beside the Playlist's tracks. Port of `src/core/RoutingCables.h`
//! (issue #292, round 190sw; the JUCE view is `src/ui/RoutingCablesView.h`).
//!
//! The track stands for its mixer insert, and the insert's routes, sends, sidechains and
//! receives become cables. The view lays them out; everything here is pure logic.

use std::sync::atomic::AtomicBool;

use lynx_core::song::playlistops::{autolink, trackmodes};
use lynx_core::song::Song;

// Settings › LYNX extras "Routing cables beside the Playlist tracks (LYNX)"
// (ui-options.txt routingCables), also in the Playlist menu › View
pub static ON: AtomicBool = AtomicBool::new(false); // off by default (the owner's brief for #292)
pub const GUTTER_WIDTH: i32 = 40; // px at 100 %

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The insert's route to the Master (or the track's clips heard on the Master directly).
    Master,
    /// A send to another insert (level > 0).
    Send,
    /// A sidechain link to another insert (a level-0 send: that insert's compressors listen).
    Sidechain,
    /// Another insert sends into this one.
    Receive,
    /// Another insert's sidechain link into this one.
    SidechainIn,
    /// The track's clips play through that insert (a track heard through several inserts).
    Plays,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cable {
    pub kind: Kind,
    /// The other end (0 = the Master).
    pub insert: i32,
    /// Linear gain of the route (sends, receives, the Master route); 0 for sidechain links.
    pub level: f32,
    /// A pre-fader send (`MixerSend::pre`).
    pub pre: bool,
}

impl Default for Cable {
    fn default() -> Self {
        // the C++ member initialisers: a send, to the Master, at unity
        Self { kind: Kind::Send, insert: 0, level: 1.0, pre: false }
    }
}

impl Cable {
    pub fn outgoing(&self) -> bool {
        matches!(self.kind, Kind::Master | Kind::Send | Kind::Sidechain | Kind::Plays)
    }
}

/// What a Playlist track stands for: its linked insert, else the inserts its clips play through
/// (0 = the Master).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub inserts: Vec<i32>,
    pub linked: bool,
}

pub fn valid_insert(song: &Song, insert: i32) -> bool {
    insert > 0 && insert < song.mixer.size() as i32
}

pub fn source_of(song: &Song, track: i32) -> Source {
    let mut s = Source::default();
    if track < 0 || track as usize >= song.playlist_tracks.len() {
        return s;
    }
    let linked = autolink::linked_insert_of(song, track);
    if linked >= 0 && linked < song.mixer.size() as i32 {
        s.inserts = vec![linked];
        s.linked = true;
        return s;
    }
    let r = trackmodes::route_summary(song, track);
    for i in r.inserts {
        if i == 0 || valid_insert(song, i) {
            s.inserts.push(i);
        }
    }
    s
}

/// The cables of insert `insert` (> 0): out first (the Master, then the sends in the insert's
/// order), then in (ascending).
pub fn cables_of_insert(song: &Song, insert: i32) -> Vec<Cable> {
    let mut out = Vec::new();
    if !valid_insert(song, insert) {
        return out;
    }
    let m = &song.mixer[insert as usize];
    if m.to_master {
        out.push(Cable { kind: Kind::Master, insert: 0, level: m.master_level, pre: false });
    }
    for s in &m.sends {
        if valid_insert(song, s.target) && s.target != insert {
            out.push(Cable {
                kind: if s.level > 0.0 { Kind::Send } else { Kind::Sidechain },
                insert: s.target,
                level: s.level,
                pre: s.pre,
            });
        }
    }
    for x in 1..song.mixer.size() as i32 {
        if x == insert {
            continue;
        }
        for s in &song.mixer[x as usize].sends {
            if s.target == insert {
                out.push(Cable {
                    kind: if s.level > 0.0 { Kind::Receive } else { Kind::SidechainIn },
                    insert: x,
                    level: s.level,
                    pre: s.pre,
                });
            }
        }
    }
    out
}

/// The cables of Playlist track `track` (see the module comment).
pub fn cables_of(song: &Song, track: i32) -> Vec<Cable> {
    let s = source_of(song, track);
    if s.inserts.len() == 1 {
        if s.inserts[0] == 0 {
            return vec![Cable { kind: Kind::Master, insert: 0, level: 1.0, pre: false }];
        }
        return cables_of_insert(song, s.inserts[0]);
    }
    let mut out = Vec::new();
    for i in s.inserts {
        out.push(Cable {
            kind: if i == 0 { Kind::Master } else { Kind::Plays },
            insert: i,
            level: 1.0,
            pre: false,
        });
    }
    out
}

/// The first Playlist track linked to insert `insert` (-1: none). `usable` says which tracks may
/// stand for it (the ones the Playlist shows).
pub fn track_of_insert<F: Fn(i32) -> bool>(song: &Song, insert: i32, usable: F) -> i32 {
    if !valid_insert(song, insert) {
        return -1;
    }
    for t in 0..song.playlist_tracks.len() as i32 {
        if autolink::linked_insert_of(song, t) == insert && usable(t) {
            return t;
        }
    }
    -1
}

/// Lanes (the vertical runs in the gutter): cable k of `spans` (its vertical length in px) gets
/// lane result[k], 0 nearest the headers. Shorter cables run nearer the headers, so the longer
/// ones go around them, as REAPER's script nests them.
pub fn lanes(spans: &[i32]) -> Vec<i32> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|&i| spans[i].unsigned_abs());
    let mut lane = vec![0; spans.len()];
    for (k, &i) in order.iter().enumerate() {
        lane[i] = k as i32;
    }
    lane
}

/// A hash of everything the cables are drawn from (the routes, the links, the channels' inserts):
/// the view repaints when it changes.
pub fn signature(song: &Song) -> u64 {
    let mut h: u64 = 1469598103934665603;
    let mut mix = |v: u64| {
        h = (h ^ v).wrapping_mul(1099511628211);
    };
    mix(song.mixer.size() as u64);
    for m in song.mixer.iter() {
        mix(if m.to_master { 1 } else { 2 });
        mix((m.master_level * 10000.0) as u64);
        mix(m.sends.len() as u64);
        for s in &m.sends {
            mix(s.target as u64);
            mix((s.level * 10000.0) as u64);
            mix(if s.pre { 3 } else { 4 });
        }
        mix(m.colour as u64);
        mix(hash_string(&m.name));
    }
    mix(song.playlist_tracks.len() as u64);
    for t in &song.playlist_tracks {
        mix(t.mode as u64);
        mix((t.mixer_track as i64 + 1) as u64);
        mix((t.channel as i64 + 1) as u64);
    }
    for c in song.channels.iter() {
        mix((c.mixer_track as i64 + 1) as u64);
    }
    mix(song.playlist.size() as u64); // (an unassigned track's clips decide its inserts)
    for c in song.playlist.iter() {
        mix((c.track as i64 * 131071 + c.pattern as i64 * 31 + c.channel as i64 + 7) as u64);
    }
    h
}

// std::hash<std::string> is implementation-defined; a stable FNV-1a keeps the signature the same
// across runs while still changing with the name.
fn hash_string(s: &str) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for b in s.as_bytes() {
        h = (h ^ *b as u64).wrapping_mul(1099511628211);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    use lynx_core::cowvector::CowVector;
    use lynx_core::song::links::PlaylistTrackMode;
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::{
        ChannelDef, Clip, ClipKind, MixerSend, Note, PlaylistTrack, PPQ,
    };

    // The C++ check's song: 8 inserts: 1 Kick, 2 Snare -> 3 Drum bus (off the Master),
    // 4 Lead vocal (sends 5 Reverb -6 dB, 6 Delay pre-fader, a sidechain link to 7 Bass),
    // 8 sends into 4. Playlist: track 0 linked to 4 (audio), track 1 linked to 3,
    // track 2 unassigned with a clip of a channel on 1, track 3 with clips of channels on 1 and 2.
    fn song() -> Song {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(8));
        s.mixer.edit()[1].sends = vec![MixerSend { target: 3, level: 1.0, pre: false }];
        s.mixer.edit()[2].sends = vec![MixerSend { target: 3, level: 1.0, pre: false }];
        s.mixer.edit()[1].to_master = false;
        s.mixer.edit()[2].to_master = false;
        s.mixer.edit()[4].sends = vec![
            MixerSend { target: 5, level: 0.5, pre: false },
            MixerSend { target: 6, level: 0.25, pre: true },
            MixerSend { target: 7, level: 0.0, pre: false },
        ];
        s.mixer.edit()[4].master_level = 0.8;
        s.mixer.edit()[8].sends = vec![MixerSend { target: 4, level: 1.0, pre: false }];
        s.playlist_tracks.resize(6, PlaylistTrack::default());
        s.playlist_tracks[0].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[0].mixer_track = 4;
        s.playlist_tracks[1].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[1].mixer_track = 3;
        let mut kick = ChannelDef::default();
        kick.mixer_track = 1;
        let mut snare = ChannelDef::default();
        snare.mixer_track = 2;
        s.channels = CowVector::from_vec(vec![kick, snare]);
        s.patterns.resize(2, Pattern::default());
        s.patterns[0].notes.push(Note { channel: 0, length: PPQ, ..Default::default() });
        s.patterns[1].notes = s.patterns[0].notes.clone();
        let first = s.patterns[0].notes[0].clone();
        s.patterns[1].notes.push(Note { channel: 1, ..first });
        let a = Clip { kind: ClipKind::Pattern, pattern: 0, track: 2, length: 4 * PPQ, ..Default::default() };
        let b = Clip { pattern: 1, track: 3, ..a.clone() };
        s.playlist = CowVector::from_vec(vec![a, b]);
        s
    }

    #[test]
    fn issue292_190sw_a_linked_track_shows_its_inserts_routes() {
        let s = song();
        let source = source_of(&s, 0);
        assert!(source.linked);
        assert_eq!(source.inserts, vec![4]);
        let c = cables_of(&s, 0);
        // out: the Master, the sends in order (the level-0 one a sidechain, the pre-fader one marked),
        // then in: insert 8
        assert_eq!(c.len(), 5);
        assert_eq!(c[0], Cable { kind: Kind::Master, insert: 0, level: 0.8, pre: false });
        assert_eq!(c[1], Cable { kind: Kind::Send, insert: 5, level: 0.5, pre: false });
        assert_eq!(c[2], Cable { kind: Kind::Send, insert: 6, level: 0.25, pre: true });
        assert_eq!(c[3], Cable { kind: Kind::Sidechain, insert: 7, level: 0.0, pre: false });
        assert!(c[4].kind == Kind::Receive && c[4].insert == 8 && !c[4].outgoing());
        assert!(c[3].outgoing() && c[0].outgoing());
    }

    #[test]
    fn issue292_190sw_a_bus_track_shows_what_comes_in() {
        let s = song();
        let c = cables_of(&s, 1); // insert 3: the Master, and 1 and 2 coming in
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].kind, Kind::Master);
        assert!(c[1].kind == Kind::Receive && c[1].insert == 1);
        assert!(c[2].kind == Kind::Receive && c[2].insert == 2);
    }

    #[test]
    fn issue292_190sw_an_unassigned_track_stands_for_its_clips_insert() {
        let s = song();
        // track 2 plays only the Kick (insert 1): insert 1's routes (to the bus, no Master)
        let one = source_of(&s, 2);
        assert!(!one.linked);
        assert_eq!(one.inserts, vec![1]);
        let c = cables_of(&s, 2);
        assert_eq!(c.len(), 1);
        assert!(c[0].kind == Kind::Send && c[0].insert == 3);
        // track 3 plays inserts 1 and 2: a "plays" cable to each, nothing further
        let two = cables_of(&s, 3);
        assert_eq!(two.len(), 2);
        assert_eq!(two[0], Cable { kind: Kind::Plays, insert: 1, level: 1.0, pre: false });
        assert_eq!(two[1].insert, 2);
        // an empty track: no cable
        assert!(cables_of(&s, 4).is_empty());
        assert!(cables_of(&s, 99).is_empty());
        assert!(cables_of(&s, -1).is_empty());
    }

    #[test]
    fn issue292_190sw_rows_lanes_and_the_signature() {
        let mut s = song();
        let any = |_: i32| true;
        assert_eq!(track_of_insert(&s, 4, any), 0);
        assert_eq!(track_of_insert(&s, 3, any), 1);
        assert_eq!(track_of_insert(&s, 5, any), -1);
        assert_eq!(track_of_insert(&s, 0, any), -1);
        assert_eq!(track_of_insert(&s, 4, |t| t != 0), -1);
        // the shortest cable nearest the headers
        assert_eq!(lanes(&[300, -20, 120]), vec![2, 0, 1]);
        assert!(lanes(&[]).is_empty());
        let before = signature(&s);
        assert_eq!(signature(&s), before);
        s.mixer.edit()[4].sends[0].level = 0.6;
        assert_ne!(signature(&s), before);
        let moved = signature(&s);
        s.playlist.edit()[0].track = 4;
        assert_ne!(signature(&s), moved);
        assert!(!ON.load(Ordering::Relaxed)); // (off by default)
    }

    #[test]
    fn issue292_190sw_edges_of_the_cables() {
        // the C++ Cable's member initialisers
        assert_eq!(Cable::default(), Cable { kind: Kind::Send, insert: 0, level: 1.0, pre: false });
        assert!(Cable::default().outgoing());

        // self-sends and sends to the Master or past the last insert are not cables
        let mut s = song();
        s.mixer.edit()[4].sends = vec![
            MixerSend { target: 4, level: 1.0, pre: false },
            MixerSend { target: 0, level: 1.0, pre: false },
            MixerSend { target: 9, level: 1.0, pre: false },
        ];
        // (only the Master route and insert 8's send into 4 remain)
        let c = cables_of_insert(&s, 4);
        assert_eq!(c.len(), 2);
        assert!(c[0].kind == Kind::Master && c[1].kind == Kind::Receive && c[1].insert == 8);
        // an insert that isn't one: no cable
        assert!(cables_of_insert(&s, 0).is_empty());
        assert!(cables_of_insert(&s, 8 + 1).is_empty());

        // a level-0 send into 4 is a sidechain input, and keeps its pre flag
        s.mixer.edit()[8].sends = vec![MixerSend { target: 4, level: 0.0, pre: true }];
        let c = cables_of_insert(&s, 4);
        assert!(c.iter().any(|x| x.kind == Kind::SidechainIn && x.insert == 8 && x.pre && x.level == 0.0));

        // a track linked to the Master itself: one Master cable at unity
        s.playlist_tracks[4].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[4].mixer_track = 0;
        let master = source_of(&s, 4);
        assert!(master.linked && master.inserts == vec![0]);
        assert_eq!(cables_of(&s, 4), vec![Cable { kind: Kind::Master, insert: 0, level: 1.0, pre: false }]);

        // a link past the last insert falls back to the clips' inserts
        s.playlist_tracks[5].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[5].mixer_track = 99;
        s.playlist.edit().push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 5, length: 4 * PPQ, ..Default::default() });
        let fallback = source_of(&s, 5);
        assert!(!fallback.linked && fallback.inserts == vec![1]);

        // equal spans keep their order (C++ std::stable_sort)
        assert_eq!(lanes(&[10, 10, 5]), vec![1, 2, 0]);
        assert_eq!(lanes(&[-10, 5]), vec![1, 0]);
    }
}
