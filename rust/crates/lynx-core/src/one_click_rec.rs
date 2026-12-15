//! FL's Tools › One-click audio recording › "I want to record audio...": Into Edison audio editor/recorder | Into
//! playlist as an audio clip (ToolsRecordIntoEdisonAction / ToolsRecordIntoPlaylistAction → FLEngine 2026
//! FUN_0120d380 with mode 3 / 2; round 190dx, /mnt/e/lynx-work/flpl190dx/FL-FACTS.md). JUCE-free: what a pick does,
//! decided from the song and the mixer's selection; the UI then arms, asks for an input, loads Edison and starts
//! the transport.
//!
//! Port of `core/OneClickRec.h` (header-only in the C++)."""

use crate::song::song::Song;

/// FL's modes: Into Edison is mode 3 (the menu's default item), Into playlist mode 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Into {
    Edison = 3,
    Playlist = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// The mixer track FL works on: the selected one (LYNX: when the Master or nothing is selected, the first
    /// insert with an audio input, else a free insert — FL always has a selected mixer track); −1 = none found.
    pub insert: i32,
    /// Into playlist: the inserts that record. Already armed ones are kept as they are (FL records what is armed);
    /// otherwise `insert` alone, which gets armed.
    pub record: Vec<i32>,
    pub arm_insert: bool, // `insert` must be armed first
    pub ask_input: bool,  // ... and it has no audio input yet: FL asks for one (cancelled: "Recording aborted")
    pub song_mode: bool,  // Into playlist switches to Song mode
    pub load_edison: bool, // Into Edison: an Edison set to record on play goes on `insert`
    pub start_playback: bool, // both end with Play (Into playlist: with Record on)
    pub record_on: bool,
}

pub fn target_insert(song: &Song, selected: i32) -> i32 {
    let count = song.mixer.len() as i32;
    if selected > 0 && selected < count {
        return selected;
    }
    for t in 1..count {
        if song.mixer[t as usize].input_channel >= 0 {
            return t;
        }
    }
    let free = song.next_free_insert();
    if free > 0 && free < count {
        free
    } else {
        -1
    }
}

pub fn plan(song: &Song, armed: &[i32], selected: i32, into: Into) -> Plan {
    let mut p = Plan {
        start_playback: true,
        ..Plan::default()
    };
    p.insert = target_insert(song, selected);
    if into == Into::Edison {
        p.load_edison = p.insert > 0;
        p.start_playback = p.insert > 0;
        return p;
    }
    p.song_mode = true;
    p.record_on = true;
    if !armed.is_empty() {
        p.record = armed.to_vec();
        return p;
    }
    if p.insert <= 0 {
        p.start_playback = false;
        p.record_on = false;
        return p;
    }
    p.record = vec![p.insert];
    p.arm_insert = true;
    p.ask_input = song.mixer[p.insert as usize].input_channel < 0;
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::song::Song;

    // flpl190dx_one_click_recording_targets (FlPl190dxTests.inc)
    #[test]
    fn one_click_recording_targets() {
        let mut song = Song::make_default();
        assert!(song.mixer.len() > 6);
        song.mixer[4].input_channel = 0;

        // Into playlist, nothing armed, the selected insert has an input: it is armed, Song mode, Record + Play
        let p = plan(&song, &[], 4, Into::Playlist);
        assert_eq!(p.insert, 4);
        assert!(p.arm_insert && !p.ask_input && p.song_mode && p.record_on && p.start_playback);
        assert_eq!(p.record, vec![4]);
        assert!(!p.load_edison);

        // ... no input yet: FL asks for one first
        let p = plan(&song, &[], 2, Into::Playlist);
        assert_eq!(p.insert, 2);
        assert!(p.arm_insert && p.ask_input);
        assert_eq!(p.record, vec![2]);

        // ... inserts already armed: they record as they are, nothing else is armed
        let p = plan(&song, &[5, 6], 2, Into::Playlist);
        assert_eq!(p.record, vec![5, 6]);
        assert!(!p.arm_insert && p.record_on);

        // ... the Master selected (LYNX): the first insert with an input
        let p = plan(&song, &[], 0, Into::Playlist);
        assert_eq!(p.insert, 4);
        assert!(!p.ask_input);

        // Into Edison: Edison recording on play on the selected insert, then Play; no Record switch, no Song mode
        let p = plan(&song, &[], 3, Into::Edison);
        assert_eq!(p.insert, 3);
        assert!(p.load_edison && p.start_playback && !p.record_on && !p.song_mode && p.record.is_empty());

        // FL's modes
        assert_eq!(Into::Edison as i32, 3);
        assert_eq!(Into::Playlist as i32, 2);
    }

    #[test]
    fn no_usable_insert_means_no_playback() {
        // an empty mixer: no selected insert (0 is the Master), no input-bearing insert, no free insert
        let song = Song {
            mixer: Default::default(),
            ..Song::default()
        };
        let p = plan(&song, &[], 0, Into::Playlist);
        assert_eq!(p.insert, -1);
        assert!(!p.start_playback && !p.record_on && p.record.is_empty());
        let p = plan(&song, &[], 0, Into::Edison);
        assert!(!p.load_edison && !p.start_playback);
        // already-armed inserts still record even then (the C++ returns before the insert check)
        let p = plan(&song, &[5], 0, Into::Playlist);
        assert_eq!(p.record, vec![5]);
        assert!(p.record_on);
    }
}
