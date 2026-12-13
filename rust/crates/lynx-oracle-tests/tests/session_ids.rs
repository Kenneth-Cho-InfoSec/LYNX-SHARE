//! Translation of `session168a_uids_normalize` from `tests/Session168aTests.inc`, against the public
//! SessionIds API.
//! Skipped: the later cases (parts, stand-ins, SHA-256 streaming) and the guest-copy check inside this
//! one: `SessionParts` / `StandIns` are not ported.

use lynx_core::song::project::session;
use lynx_core::song::session_ids::{from_hex, normalize, tag_of, to_hex};
use lynx_core::song::{ChannelDef, Clip, Note, Song};

fn channel(name: &str, insert: i32) -> ChannelDef {
    ChannelDef { name: name.into(), mixer_track: insert, ..Default::default() }
}

fn note(channel: i32, start: i64, length: i64, key: i32) -> Note {
    Note { channel, start, length, key, ..Default::default() }
}

// the host's song: two channels, two patterns, three clips, insert 1 used
fn host_song() -> Song {
    let mut s = Song::make_default();
    s.channels.clear();
    s.patterns.clear();
    s.playlist.clear();
    s.channels.push(channel("Kick", 1));
    s.channels.push(channel("Bass", 2));
    s.patterns.push(Default::default());
    s.patterns[0].name = "Beat".into();
    s.patterns[0].notes.push(note(0, 0, 240, 36));
    s.patterns[0].notes.push(note(1, 960, 480, 40));
    s.patterns.push(Default::default());
    s.patterns[1].name = "Fill".into();
    s.patterns[1].notes.push(note(0, 0, 240, 38));
    for i in 0..2 {
        let c = Clip { pattern: i, track: 0, start: i as i64 * 3840, length: 3840, ..Default::default() };
        s.playlist.push(c);
    }
    s.mixer.edit()[1].name = "Kick bus".into();
    normalize(&mut s);
    s
}

#[test]
fn session168a_uids_normalize() {
    let mut s = host_song();
    assert_eq!(s.project_id.len(), 32);
    for c in s.channels.iter() {
        assert!(c.uid != 0 && tag_of(c.uid) == session::HOST_TAG);
    }
    for c in s.playlist.iter() {
        assert!(c.uid != 0);
    }
    assert!(s.patterns[0].uid != s.patterns[1].uid && s.arrangements[0].uid != 0);

    // idempotent
    let before = s.clone();
    assert!(!normalize(&mut s));
    assert_eq!(s.channels, before.channels);
    assert_eq!(s.project_id, before.project_id);
    assert_eq!(s.next_uid, before.next_uid);

    // a duplicated channel (a copy keeps the uid): the LATER one is renamed, the original keeps its own
    let kick = s.channels[0].uid;
    s.channels.push(s.channels[0].clone());
    assert!(normalize(&mut s));
    assert_eq!(s.channels[0].uid, kick);
    assert!(s.channels[2].uid != kick && s.channels[2].uid != 0);

    // the same for clips across arrangements (a copied arrangement)
    s.add_arrangement("Copy", true);
    assert!(normalize(&mut s));
    let mut clip_uids = Vec::new();
    s.for_each_clip_list(|list| {
        for c in list {
            clip_uids.push(c.uid);
        }
    });
    clip_uids.sort();
    assert!(clip_uids.windows(2).all(|w| w[0] != w[1]));
    assert!(!clip_uids.contains(&0));

    // the counter never hands out a uid that exists (a lost nextUid)
    let mut h = s.clone();
    h.next_uid = 0;
    h.channels.push(channel("Pad", 0));
    normalize(&mut h);
    let mut ids: Vec<u64> = h.channels.iter().map(|c| c.uid).collect();
    ids.sort();
    assert!(ids.windows(2).all(|w| w[0] != w[1]));

    // hex form round trip
    assert_eq!(from_hex(&to_hex(0x0000_0200_0000_0abc)), 0x0000_0200_0000_0abc);
    assert_eq!(from_hex("xyz"), 0);
    assert_eq!(from_hex(""), 0);
}
