//! Playlist mixer rows and wide track meters (LYNX extras; round 190so).
//! Port of `core/MixerRows.h`.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use super::mixer::MixerTrack;
use super::song::Song;

pub const MIN_ROW_HEIGHT: i32 = 24;
pub const MAX_ROW_HEIGHT: i32 = 120;
pub const DEFAULT_ROW_HEIGHT: i32 = 48;

// Settings › LYNX extras (ui-options.txt), the section's switches: shown (off by default: it
// takes room from the clip tracks), which rows it shows, and where it sits and how it scrolls.
static SHOWN: AtomicBool = AtomicBool::new(false);
static RETURNS_SHOWN: AtomicBool = AtomicBool::new(true);
static MASTER_SHOWN: AtomicBool = AtomicBool::new(true);
static AT_TOP: AtomicBool = AtomicBool::new(false);
static PINNED: AtomicBool = AtomicBool::new(true);
static ROW_HEIGHT: AtomicI32 = AtomicI32::new(DEFAULT_ROW_HEIGHT);

pub fn shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}
pub fn set_shown(on: bool) {
    SHOWN.store(on, Ordering::Relaxed);
}
pub fn returns_shown() -> bool {
    RETURNS_SHOWN.load(Ordering::Relaxed)
}
pub fn set_returns_shown(on: bool) {
    RETURNS_SHOWN.store(on, Ordering::Relaxed);
}
pub fn master_shown() -> bool {
    MASTER_SHOWN.load(Ordering::Relaxed)
}
pub fn set_master_shown(on: bool) {
    MASTER_SHOWN.store(on, Ordering::Relaxed);
}
pub fn at_top() -> bool {
    AT_TOP.load(Ordering::Relaxed)
}
pub fn set_at_top(on: bool) {
    AT_TOP.store(on, Ordering::Relaxed);
}
pub fn pinned() -> bool {
    PINNED.load(Ordering::Relaxed)
}
pub fn set_pinned(on: bool) {
    PINNED.store(on, Ordering::Relaxed);
}
pub fn row_height() -> i32 {
    ROW_HEIGHT.load(Ordering::Relaxed)
}
pub fn set_row_height(px: i32) {
    ROW_HEIGHT.store(px, Ordering::Relaxed);
}

pub fn clamp_row_height(h: i32) -> i32 {
    h.clamp(MIN_ROW_HEIGHT, MAX_ROW_HEIGHT)
}

pub fn valid_insert(song: &Song, insert: i32) -> bool {
    insert > 0 && (insert as usize) < song.mixer.size()
}

// Whether insert `insert` is a return (Session mixer / FL-style send target).
// An insert is a return when it is marked liveReturn, or when another insert that still goes to the Master
// sends to it at > 0 level (a parallel send). A bus reached only through it (sources' Master route off) is not a return.
// Side-chain links (level 0) don't count.
pub fn is_return(song: &Song, insert: i32) -> bool {
    if !valid_insert(song, insert) {
        return false;
    }
    let target = &song.mixer[insert as usize];
    if target.current {
        return false;
    }
    if target.live_return {
        return true;
    }
    for i in 1..song.mixer.size() as i32 {
        if i == insert {
            continue;
        }
        let from = &song.mixer[i as usize];
        if from.current || !from.to_master {
            continue;
        }
        for s in &from.sends {
            if s.target == insert && s.level > 0.0 {
                return true;
            }
        }
    }
    false
}

// The section's rows, top to bottom: the returns in mixer order, then the Master (insert 0).
pub fn rows(song: &Song, returns: bool, master: bool) -> Vec<i32> {
    let mut out = Vec::new();
    if returns {
        for i in 1..song.mixer.size() as i32 {
            if is_return(song, i) {
                out.push(i);
            }
        }
    }
    if master && !song.mixer.is_empty() {
        out.push(0);
    }
    out
}

pub mod widemeter {
    use std::sync::atomic::{AtomicBool, Ordering};

    // Settings › LYNX extras "Wide track meters with the dB scale", off by default.
    static ON: AtomicBool = AtomicBool::new(false);

    pub fn on() -> bool {
        ON.load(Ordering::Relaxed)
    }
    pub fn set_on(on: bool) {
        ON.store(on, Ordering::Relaxed);
    }

    pub const WIDTH: i32 = 40;
    pub const SCALE_FROM: i32 = 44;
    pub const VALUE_FROM: i32 = 26;
    pub const FLOOR_DB: f32 = -60.0;
    pub const TOP_DB: f32 = 6.0;
    // REAPER's track meter marks (every 12 dB from -6).
    pub const MARKS: [f32; 5] = [-6.0, -18.0, -30.0, -42.0, -54.0];

    pub fn position(db: f32) -> f32 {
        if !db.is_finite() {
            return 0.0;
        }
        ((db - FLOOR_DB) / (TOP_DB - FLOOR_DB)).clamp(0.0, 1.0)
    }

    pub fn gain_to_db(gain: f32) -> f32 {
        if gain > 1.0e-6 {
            20.0 * gain.log10()
        } else {
            f32::NEG_INFINITY
        }
    }

    // The peak value's text: one decimal ("-6.4"), "+0.3" over 0 dB, "-inf" for silence.
    pub fn peak_text(gain: f32) -> String {
        let db = gain_to_db(gain);
        if !db.is_finite() || db <= -99.95 {
            return "-inf".to_string();
        }
        let shown = if db.abs() < 0.05 { 0.0 } else { db as f64 };
        if db > 0.05 {
            format!("+{:.1}", shown)
        } else {
            format!("{:.1}", shown)
        }
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct PeakMax {
        pub gain: f32,
    }

    impl PeakMax {
        pub fn take(&mut self, g: f32) -> bool {
            if g <= self.gain {
                return false;
            }
            self.gain = g;
            true
        }
    }
}

#[allow(dead_code)]
fn _silence_unused(_t: &MixerTrack) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::mixer::MixerTrack;
    use crate::song::song::Song;
    use crate::song::values::MixerSend;

    fn song_with_inserts(n: usize) -> Song {
        let mut s = Song::default();
        s.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(0));
        for i in 1..n {
            s.mixer.push(MixerTrack { name: format!("Insert {i}"), ..Default::default() });
        }
        s
    }

    #[test]
    fn return_detection() {
        let mut s = song_with_inserts(4);
        // no sends: no returns
        assert!(!is_return(&s, 1));
        assert_eq!(rows(&s, true, true), vec![0]);
        // 1 sends to 2 in parallel (1 still to master) => 2 is a return
        s.mixer.edit()[1].sends.push(MixerSend { target: 2, level: 0.7, pre: false });
        s.mixer.edit()[1].to_master = true;
        assert!(is_return(&s, 2));
        assert!(!is_return(&s, 1));
        assert_eq!(rows(&s, true, true), vec![2, 0]);
        // sidechain (level 0) does not count
        s.mixer.edit()[1].sends[0].level = 0.0;
        assert!(!is_return(&s, 2));
        // explicit live_return flag counts
        s.mixer.edit()[3].live_return = true;
        assert!(is_return(&s, 3));
        // current track is never a return
        s.mixer.edit()[3].current = true;
        assert!(!is_return(&s, 3));
    }

    #[test]
    fn widemeter_basics() {
        assert!((widemeter::position(-60.0) - 0.0).abs() < 1e-6);
        assert!((widemeter::position(6.0) - 1.0).abs() < 1e-6);
        assert!(widemeter::position(0.0) > 0.8 && widemeter::position(0.0) < 1.0);
        assert_eq!(widemeter::peak_text(0.0), "-inf");
        assert_eq!(widemeter::peak_text(1.0), "0.0");
        assert_eq!(widemeter::peak_text(2.0), "+6.0");
        assert_eq!(widemeter::peak_text(0.5), "-6.0");
        let mut p = widemeter::PeakMax::default();
        assert!(p.take(0.2));
        assert!(!p.take(0.1));
        assert!(p.take(0.5));
        assert_eq!(p.gain, 0.5);
    }

    // playlistview190so_returns_are_live_returns_and_parallel_send_targets_not_group_buses
    #[test]
    fn returns_are_live_returns_and_parallel_targets() {
        let mut song = Song::default();
        song.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(6));
        // 1 -> 5 (a send, 1 still goes to the Master): 5 is a return.
        song.mixer.edit()[1].sends.push(MixerSend { target: 5, level: 0.7, pre: false });
        // 2 and 3 reach the Master only through 4 (a group bus): 4 is not a return.
        song.mixer.edit()[2].to_master = false;
        song.mixer.edit()[2].sends.push(MixerSend { target: 4, level: 1.0, pre: false });
        song.mixer.edit()[3].to_master = false;
        song.mixer.edit()[3].sends.push(MixerSend { target: 4, level: 1.0, pre: false });
        // 6: Live's return flag.
        song.mixer.edit()[6].live_return = true;
        // A side-chain link (level 0) into 3 does not make it a return.
        song.mixer.edit()[1].sends.push(MixerSend { target: 3, level: 0.0, pre: false });
        assert!(is_return(&song, 5));
        assert!(!is_return(&song, 4));
        assert!(is_return(&song, 6));
        assert!(!is_return(&song, 3));
        assert!(!is_return(&song, 0)); // the Master is a row of its own
        assert_eq!(rows(&song, true, true), vec![5, 6, 0]); // returns, then the Master last
        assert_eq!(rows(&song, false, true), vec![0]);
        assert_eq!(rows(&song, true, false), vec![5, 6]);
        // FL's Current track is never a return.
        song.mixer.edit()[6].current = true;
        assert!(!is_return(&song, 6));
        // Off by default (it takes room from the clip tracks).
        assert!(!shown());
    }

    // playlistview190so_wide_meter_scale_and_peak_text
    #[test]
    fn wide_meter_scale_and_peak_text() {
        assert!((widemeter::position(-60.0) - 0.0).abs() < 1.0e-6);
        assert!((widemeter::position(6.0) - 1.0).abs() < 1.0e-6);
        assert!((widemeter::position(-27.0) - 0.5).abs() < 1.0e-6);
        assert_eq!(widemeter::position(f32::NEG_INFINITY), 0.0);
        assert_eq!(widemeter::position(12.0), 1.0);
        assert_eq!(widemeter::peak_text(0.0), "-inf");
        assert_eq!(widemeter::peak_text(1.0), "0.0");
        assert_eq!(widemeter::peak_text(0.5), "-6.0");
        assert_eq!(widemeter::peak_text(1.04), "+0.3");
        let mut m = widemeter::PeakMax::default();
        assert!(m.take(0.5));
        assert!(!m.take(0.4)); // only rises until a reset
        assert_eq!(m.gain, 0.5);
        assert!(!widemeter::on());
    }

    #[test]
    fn section_switch_defaults_and_round_trips() {
        assert!(!shown() && returns_shown() && master_shown() && !at_top() && pinned());
        assert_eq!(row_height(), DEFAULT_ROW_HEIGHT);
        set_shown(true);
        set_returns_shown(false);
        set_master_shown(false);
        set_at_top(true);
        set_pinned(false);
        set_row_height(72);
        assert!(shown() && !returns_shown() && !master_shown() && at_top() && !pinned());
        assert_eq!(row_height(), 72);
        set_shown(false);
        set_returns_shown(true);
        set_master_shown(true);
        set_at_top(false);
        set_pinned(true);
        set_row_height(DEFAULT_ROW_HEIGHT);
        assert!(!shown() && returns_shown() && master_shown() && !at_top() && pinned());
        assert_eq!(row_height(), 48);
    }

    #[test]
    fn row_height_clamp() {
        assert_eq!(clamp_row_height(10), MIN_ROW_HEIGHT);
        assert_eq!(clamp_row_height(200), MAX_ROW_HEIGHT);
        assert_eq!(clamp_row_height(48), 48);
    }
}
