//! Tip when an imported project has "Smart disable" off on most effect slots.
//! Port of `src/core/SmartDisableTip.h`.

use crate::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub off: i32,   // effect slots in use with Smart disable off
    pub total: i32, // effect slots in use
}

/// The effect slots (every insert, Master included) that hold an effect, and
/// how many of them have Smart disable off.
pub fn count(song: &Song) -> Count {
    let mut c = Count::default();
    for track in song.mixer.iter() {
        for slot in track.effects.iter() {
            if !slot.enabled {
                continue;
            }
            c.total += 1;
            if !slot.smart_disable {
                c.off += 1;
            }
        }
    }
    c
}

// the thresholds: at least this many slots with it off, at least half of the
// slots, and the stopped project costing at least this share of the audio deadline
pub const MIN_SLOTS: i32 = 8;
pub const MIN_STOPPED_LOAD: f64 = 0.05;

pub fn due(c: Count, stopped_load: f64) -> bool {
    c.off >= MIN_SLOTS && c.off * 2 >= c.total && stopped_load >= MIN_STOPPED_LOAD
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::mixer::{EffectKind, EffectSlot, MixerTrack};

    fn make_slot(kind: EffectKind) -> EffectSlot {
        EffectSlot { kind, ..EffectSlot::default() }
    }

    #[test]
    fn perf190ok_smart_disable_tip_only_for_heavy_projects_with_most_slots_off() {
        let mut song = Song::make_default();
        for t in song.mixer.edit().iter_mut() {
            // clear default project's own effects
            t.effects.edit().clear();
        }
        let mut add = |track: usize, smart: bool, enabled: bool| {
            let mut slot = make_slot(EffectKind::Reverb);
            slot.smart_disable = smart;
            slot.enabled = enabled;
            song.mixer[track].effects.push(slot);
        };
        for t in 1..=9 {
            add(t, false, true);
        }
        add(10, true, true);
        add(11, false, false); // a switched-off slot is not counted
        let c = count(&song);
        assert_eq!(c.off, 9);
        assert_eq!(c.total, 10);
        assert!(due(c, 0.16)); // Exoplanet-like
        assert!(!due(c, 0.01)); // a light stopped project: no tip
        assert!(!due(Count { off: 4, total: 77 }, 0.5)); // Thief: 4 of 77 off
        assert!(!due(Count { off: 7, total: 7 }, 0.5)); // too few slots
        assert!(!due(Count { off: 8, total: 17 }, 0.5)); // under half
        assert!(due(Count { off: 116, total: 118 }, 0.161));
    }
}
