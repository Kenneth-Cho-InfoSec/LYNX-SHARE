//! FL's Tools > One-click audio recording. Port of `src/core/OneClickRec.h`
//! (round 190dx): what a pick does, decided from the song and the mixer's
//! selection; the UI then arms, asks for an input, loads Edison and starts.

use lynx_core::song::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Into {
    #[default]
    Edison = 3, // FL's mode 3 (the menu's default item)
    Playlist = 2, // FL's mode 2
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The mixer track FL works on: the selected one (the Master or nothing
    /// selected: the first insert with an audio input, else a free insert);
    /// -1 = none could be found.
    pub insert: i32,
    /// Into playlist: the inserts that record. Already armed ones are kept;
    /// otherwise `insert` alone, which gets armed.
    pub record: Vec<i32>,
    pub arm_insert: bool,
    pub ask_input: bool,
    pub song_mode: bool,
    pub load_edison: bool,
    pub start_playback: bool,
    pub record_on: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            insert: -1,
            record: Vec::new(),
            arm_insert: false,
            ask_input: false,
            song_mode: false,
            load_edison: false,
            start_playback: true,
            record_on: false,
        }
    }
}

pub fn target_insert(song: &Song, selected: i32) -> i32 {
    let count = song.mixer.size() as i32;
    if selected > 0 && selected < count {
        return selected;
    }
    for t in 1..count {
        if song.mixer[t as usize].input_channel >= 0 {
            return t;
        }
    }
    let free = song.next_free_insert();
    if free > 0 && free < count { free } else { -1 }
}

pub fn plan(song: &Song, armed: &[i32], selected: i32, into: Into) -> Plan {
    let mut p = Plan { insert: target_insert(song, selected), ..Default::default() };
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

    // tests/FlPl190dxTests.inc: flpl190dx_one_click_recording_targets
    #[test]
    fn one_click_recording_targets() {
        let mut song = Song::make_default();
        assert!(song.mixer.size() > 6);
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
        // ... the Master selected: the first insert with an input
        let p = plan(&song, &[], 0, Into::Playlist);
        assert_eq!(p.insert, 4);
        assert!(!p.ask_input);
        // Into Edison: Edison recording on play on the selected insert, then Play; no Record switch, no Song mode
        let p = plan(&song, &[], 3, Into::Edison);
        assert_eq!(p.insert, 3);
        assert!(p.load_edison && p.start_playback);
        assert!(!p.record_on && !p.song_mode && p.record.is_empty());
        // FL's modes
        assert_eq!(Into::Edison as i32, 3);
        assert_eq!(Into::Playlist as i32, 2);
    }
}
