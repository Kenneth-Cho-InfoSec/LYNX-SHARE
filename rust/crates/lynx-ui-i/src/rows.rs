//! Port of `src/core/MixerRows.h` (the Playlist's Master / return rows and wide track meters) and
//! `src/core/MarkerJump.h` (jump to time marker 1…9). No drawing: the section's widgets and meter paint are the host.
//! Tests from `tests/PlaylistView190soTests.inc`.

use lynx_core::song::Song;

pub mod mixerrows {
    use super::*;

    pub const MIN_ROW_HEIGHT: i32 = 24;
    pub const MAX_ROW_HEIGHT: i32 = 120;

    pub fn clamp_row_height(h: i32) -> i32 {
        h.clamp(MIN_ROW_HEIGHT, MAX_ROW_HEIGHT)
    }

    pub fn valid_insert(song: &Song, insert: i32) -> bool {
        insert > 0 && (insert as usize) < song.mixer.size()
    }

    /// Whether insert `insert` is a return: Live's return flag, or a send target another insert sends to while that one
    /// still goes to the Master. A bus reached only through it (a group) is not a return; side-chain links (level 0)
    /// don't count, and FL's Current track is never a return.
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
        for i in 1..song.mixer.size() {
            if i as i32 == insert {
                continue;
            }
            let from = &song.mixer[i];
            if from.current || !from.to_master {
                continue;
            }
            if from.sends.iter().any(|s| s.target == insert && s.level > 0.0) {
                return true;
            }
        }
        false
    }

    /// The section's rows, top to bottom: the returns in mixer order, then the Master (insert 0).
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
}

pub mod widemeter {
    pub const WIDTH: i32 = 40;
    pub const SCALE_FROM: i32 = 44;
    pub const VALUE_FROM: i32 = 26;
    pub const FLOOR_DB: f32 = -60.0;
    pub const TOP_DB: f32 = 6.0;
    pub const MARKS: [f32; 5] = [-6.0, -18.0, -30.0, -42.0, -54.0];

    /// A level (dBFS) as a position 0..1 on the bar.
    pub fn position(db: f32) -> f32 {
        if !db.is_finite() {
            return 0.0;
        }
        ((db - FLOOR_DB) / (TOP_DB - FLOOR_DB)).clamp(0.0, 1.0)
    }

    pub fn gain_to_db(gain: f32) -> f32 {
        if gain > 1.0e-6 { 20.0 * gain.log10() } else { f32::NEG_INFINITY }
    }

    /// The peak value's text: one decimal, "+" over 0 dB, "-inf" for silence.
    pub fn peak_text(gain: f32) -> String {
        let db = gain_to_db(gain);
        if !db.is_finite() || db <= -99.95 {
            return "-inf".to_string();
        }
        let db = if db.abs() < 0.05 { 0.0 } else { db as f64 };
        if db > 0.05 { format!("+{db:.1}") } else { format!("{db:.1}") }
    }

    /// The peak hold: rises until a reset.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct PeakMax {
        pub gain: f32,
    }

    impl PeakMax {
        pub fn take(&mut self, gain: f32) -> bool {
            if gain > self.gain {
                self.gain = gain;
                true
            } else {
                false
            }
        }
        pub fn reset(&mut self) {
            self.gain = 0.0;
        }
    }
}

pub mod markerjump {
    use lynx_core::song::Marker;

    /// The index into `markers` (sorted by tick) of marker number `n` (1-based); -1 when there is none.
    pub fn index_of(markers: &[Marker], n: i32) -> i32 {
        if n >= 1 && (n as usize) <= markers.len() { n - 1 } else { -1 }
    }

    /// The marker number a key press asks for (1..9), or 0: not a plain number key, or the typing keyboard has it.
    pub fn number_of_key(key: i32, any_modifier: bool, typing_keyboard: bool) -> i32 {
        if any_modifier || typing_keyboard || !(b'1' as i32..=b'9' as i32).contains(&key) {
            return 0;
        }
        key - b'0' as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{InstrumentKind, MixerSend, MixerTrack};
    use lynx_core::song::Marker;

    fn track(sends: Vec<MixerSend>, to_master: bool) -> MixerTrack {
        MixerTrack { sends, to_master, ..Default::default() }
    }

    #[test]
    fn returns_are_live_returns_and_parallel_send_targets() {
        let mut song = Song::default();
        song.mixer.assign(vec![MixerTrack::default(); 7]);
        song.mixer.edit()[1].sends.push(MixerSend { target: 5, level: 0.7, pre: false });
        song.mixer.edit()[2].to_master = false;
        song.mixer.edit()[2].sends.push(MixerSend { target: 4, level: 1.0, pre: false });
        song.mixer.edit()[3].to_master = false;
        song.mixer.edit()[3].sends.push(MixerSend { target: 4, level: 1.0, pre: false });
        song.mixer.edit()[6].live_return = true;
        song.mixer.edit()[1].sends.push(MixerSend { target: 3, level: 0.0, pre: false });
        assert!(mixerrows::is_return(&song, 5));
        assert!(!mixerrows::is_return(&song, 4));
        assert!(mixerrows::is_return(&song, 6));
        assert!(!mixerrows::is_return(&song, 3));
        assert!(!mixerrows::is_return(&song, 0));
        assert_eq!(mixerrows::rows(&song, true, true), vec![5, 6, 0]);
        assert_eq!(mixerrows::rows(&song, false, true), vec![0]);
        assert_eq!(mixerrows::rows(&song, true, false), vec![5, 6]);
        song.mixer.edit()[6].current = true;
        assert!(!mixerrows::is_return(&song, 6));
        let _ = track(Vec::new(), true);
    }

    #[test]
    fn wide_meter_scale_and_peak_text() {
        assert!(widemeter::position(-60.0).abs() < 1.0e-6);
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
        assert!(!m.take(0.4));
        assert_eq!(m.gain, 0.5);
    }

    #[test]
    fn marker_numbers_count_in_time_order() {
        let mut list = vec![Marker::default(); 4];
        list[0].tick = 0;
        list[0].name = "Intro".into();
        list[1].tick = 384;
        list[2].tick = 768;
        list[3].tick = 1536;
        assert_eq!(markerjump::index_of(&list, 1), 0);
        assert_eq!(markerjump::index_of(&list, 3), 2);
        assert_eq!(markerjump::index_of(&list, 4), 3);
        assert_eq!(markerjump::index_of(&list, 5), -1);
        assert_eq!(markerjump::index_of(&list, 0), -1);
        assert_eq!(markerjump::number_of_key('1' as i32, false, false), 1);
        assert_eq!(markerjump::number_of_key('9' as i32, false, false), 9);
        assert_eq!(markerjump::number_of_key('0' as i32, false, false), 0);
        assert_eq!(markerjump::number_of_key('A' as i32, false, false), 0);
        assert_eq!(markerjump::number_of_key('3' as i32, true, false), 0);
        assert_eq!(markerjump::number_of_key('3' as i32, false, true), 0);
        let _ = InstrumentKind::AudioClip;
    }
}
