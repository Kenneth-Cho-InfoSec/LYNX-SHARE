//! Port of `src/core/LowLatency.h`: "Low latency while recording" (round 190aq).
//!
//! Pure decisions over the song: which inserts carry a live input, which inserts a signal reaches on its way out,
//! which tracks' latency-adding slots are bypassed now, and the slot-mask test. The rack build / PDC and the audio
//! engine stay the engine's.

use lynx_core::song::mixer::{slot_send_target, InputMonitor, RecordSource, MAX_EFFECT_SLOTS};
use lynx_core::song::song::Song;
use lynx_core::song::values::MAX_SLOT_SENDS;

/// The inserts audio leaving `from` passes through (`from` itself not included unless a cycle leads back; 0 = Master).
pub fn reach_of(song: &Song, from: i32) -> Vec<bool> {
    let n = song.mixer.len() as i32;
    let mut seen = vec![false; n.max(0) as usize];
    if from < 0 || from >= n {
        return seen;
    }
    let mut stack = vec![from];
    let mut visit = |t: i32, seen: &mut [bool], stack: &mut Vec<i32>| {
        if t >= 0 && t < n && !seen[t as usize] {
            seen[t as usize] = true;
            stack.push(t);
        }
    };
    while let Some(t) = stack.pop() {
        if t == 0 {
            continue; // the Master goes to the device
        }
        let track = &song.mixer[t as usize];
        if track.to_master {
            visit(0, &mut seen, &mut stack);
        }
        for s in &track.sends {
            if s.level > 0.0 {
                // a level-0 send is a side-chain link: it carries no sound
                visit(s.target, &mut seen, &mut stack);
            }
        }
        for fx in track.effects.iter() {
            if song.slot_active_on(track, fx) {
                for o in 0..MAX_SLOT_SENDS {
                    visit(slot_send_target(fx, o), &mut seen, &mut stack);
                }
            }
        }
    }
    seen
}

/// An insert that carries a live input: an audio input source, and armed or monitored "On".
pub fn is_live(song: &Song, track: i32, armed: &[i32]) -> bool {
    if track <= 0 || track >= song.mixer.len() as i32 {
        return false;
    }
    let t = &song.mixer[track as usize];
    if t.input_channel < 0 {
        return false;
    }
    t.monitor == InputMonitor::On || armed.contains(&track)
}

/// `[track] = true`: the latency-adding slots of this insert are bypassed now (empty: none, nothing is live).
pub fn bypass_tracks(song: &Song, armed: &[i32]) -> Vec<bool> {
    let n = song.mixer.len() as i32;
    let mut path = vec![false; n.max(0) as usize];
    let mut any = false;
    for t in 1..n {
        if is_live(song, t, armed) {
            any = true;
            path[t as usize] = true;
            let reach = reach_of(song, t);
            for x in 0..n as usize {
                path[x] = path[x] || reach[x];
            }
        }
    }
    if !any {
        return Vec::new();
    }

    // what a take holds stays as it is: the inserts an armed insert records keep their slots
    for &d in armed {
        if d <= 0 || d >= n {
            continue;
        }
        let source = song.mixer[d as usize].record_source;
        if source != RecordSource::ExternalInput && source != RecordSource::ExternalAndMixer {
            // tapped after its own slots
            path[d as usize] = false;
        }
        if source == RecordSource::ExternalInput {
            // the device input alone: nothing routed into it is in the take
            continue;
        }
        for x in 1..n as usize {
            if x as i32 != d && path[x] && reach_of(song, x as i32)[d as usize] {
                path[x] = false;
            }
        }
    }
    if path.iter().any(|&c| c) { path } else { Vec::new() }
}

/// The slots of a track as a bit mask (bit s = slot s; `MAX_EFFECT_SLOTS <= 32`).
pub type SlotMask = u32;
const _: () = assert!(MAX_EFFECT_SLOTS <= 32);

pub fn bypassed(masks: &[SlotMask], track: i32, slot: i32) -> bool {
    track >= 0
        && (track as usize) < masks.len()
        && slot >= 0
        && (slot as usize) < MAX_EFFECT_SLOTS
        && ((masks[track as usize] >> slot) & 1) != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::UNITY_FADER;
    use lynx_core::song::mixer::{EffectKind, EffectSlot, MixerSend, MixerTrack};

    fn song_with_tracks(n: usize) -> Song {
        // `default_mixer` takes the number of inserts: Master plus inserts 1..n-1 for n tracks.
        let mut s = Song::default();
        s.mixer = Song::default_mixer(n as i32 - 1).into();
        s
    }

    fn latent_slot(id: &str) -> EffectSlot {
        EffectSlot { kind: EffectKind::Plugin, plugin: lynx_core::song::channel::PluginRef { id: id.to_string(), ..Default::default() }, ..EffectSlot::default() }
    }

    fn eq_slot() -> EffectSlot {
        EffectSlot { kind: EffectKind::Eq, ..EffectSlot::default() }
    }

    // insert 1 (the singer: input 0, a 100-sample plugin and an EQ) -> insert 2 (a bus with a 40-sample plugin) -> Master
    // (a 60-sample plugin); insert 3 (a 25-sample plugin, not on that path) -> Master.
    fn low_latency_song() -> Song {
        let mut s = song_with_tracks(5); // Master and inserts 1..4
        s.mixer[1].input_channel = 0;
        s.mixer[1].record_source = RecordSource::ExternalInput;
        s.mixer[1].effects = lynx_core::cowvector::CowVector::from_vec(vec![latent_slot("lat100"), eq_slot()]);
        s.mixer[1].to_master = false;
        s.mixer[1].sends.push(MixerSend { target: 2, level: 1.0, ..MixerSend::default() });
        s.mixer[2].effects = lynx_core::cowvector::CowVector::from_vec(vec![latent_slot("lat40")]);
        s.mixer[0].effects = lynx_core::cowvector::CowVector::from_vec(vec![latent_slot("lat60")]);
        s.mixer[3].effects = lynx_core::cowvector::CowVector::from_vec(vec![latent_slot("lat25")]);
        s
    }

    fn tracks(flags: &[u8]) -> Vec<bool> {
        flags.iter().map(|&v| v != 0).collect()
    }

    #[test]
    fn the_low_latency_mask_holds_every_slot() {
        // tests/Mixfx170bTests.inc
        assert!(bypassed(&[(1u32) << (MAX_EFFECT_SLOTS - 1)], 0, (MAX_EFFECT_SLOTS - 1) as i32));
        assert!(!bypassed(&[!0u32], 0, MAX_EFFECT_SLOTS as i32));
    }

    #[test]
    fn low_latency_chooses_the_live_path() {
        // tests/AudioX190aqTests.inc: audiox190aq_low_latency_chooses_the_live_path
        let s = low_latency_song();

        // nothing armed or monitored: nothing bypassed
        assert!(bypass_tracks(&s, &[]).is_empty());
        assert!(bypass_tracks(&s, &[3]).is_empty()); // armed without an audio input: not a live input
        assert!(!is_live(&s, 0, &[0]) && !is_live(&s, 9, &[9]));

        // insert 1 armed (it records "External input only"): itself, its bus and the Master; insert 3 and 4 are not on its path
        assert_eq!(bypass_tracks(&s, &[1]), tracks(&[1, 1, 1, 0, 0]));

        // monitoring "On" does the same without the arm switch; the other modes need the insert armed
        {
            let mut m = s.clone();
            m.mixer[1].monitor = InputMonitor::On;
            assert_eq!(bypass_tracks(&m, &[]), tracks(&[1, 1, 1, 0, 0]));
            m.mixer[1].monitor = InputMonitor::Off;
            assert!(bypass_tracks(&m, &[]).is_empty());
            m.mixer[1].monitor = InputMonitor::WhenArmed;
            assert!(bypass_tracks(&m, &[]).is_empty());
            assert_eq!(bypass_tracks(&m, &[1]), tracks(&[1, 1, 1, 0, 0]));
        }

        // what is recorded never changes: a take tapped after the slots keeps the insert's own slots (FL's default "Post EQ")
        for source in [RecordSource::PostEffects, RecordSource::PostEq, RecordSource::PostLevel, RecordSource::PostTrack] {
            let mut m = s.clone();
            m.mixer[1].record_source = source;
            assert_eq!(bypass_tracks(&m, &[1]), tracks(&[1, 0, 1, 0, 0]));
        }
        {
            let mut m = s.clone();
            m.mixer[1].record_source = RecordSource::ExternalAndMixer; // tapped before its slots
            assert_eq!(bypass_tracks(&m, &[1]), tracks(&[1, 1, 1, 0, 0]));
        }
        // ... and an armed bus that records what insert 1 sends it keeps insert 1's slots (and its own when tapped after them)
        {
            let mut m = s.clone();
            m.mixer[2].input_channel = 1;
            m.mixer[2].record_source = RecordSource::ExternalAndMixer;
            assert_eq!(bypass_tracks(&m, &[1, 2]), tracks(&[1, 0, 1, 0, 0]));
            m.mixer[2].record_source = RecordSource::PostEq;
            assert_eq!(bypass_tracks(&m, &[1, 2]), tracks(&[1, 0, 0, 0, 0]));
            m.mixer[2].record_source = RecordSource::ExternalInput; // the bus's take is its device input alone
            assert_eq!(bypass_tracks(&m, &[1, 2]), tracks(&[1, 1, 1, 0, 0]));
        }
        // a level-0 send (a side-chain link) is not a path
        {
            let mut m = s.clone();
            m.mixer[1].sends.push(MixerSend { target: 4, level: 0.0, ..MixerSend::default() });
            assert_eq!(bypass_tracks(&m, &[1]), tracks(&[1, 1, 1, 0, 0]));
            m.mixer[1].sends.last_mut().unwrap().level = 0.5;
            assert_eq!(bypass_tracks(&m, &[1]), tracks(&[1, 1, 1, 0, 1]));
        }
    }

    #[test]
    fn reach_of_follows_master_sends_and_active_slot_sends() {
        let mut s = song_with_tracks(4);
        s.mixer[1].to_master = false;
        s.mixer[1].sends.push(MixerSend { target: 2, level: 1.0, ..MixerSend::default() });
        // a side-chain (level 0) does not count
        s.mixer[1].sends.push(MixerSend { target: 3, level: 0.0, ..MixerSend::default() });
        // insert 1 -> insert 2 -> Master (2 keeps its default route to the Master)
        assert_eq!(reach_of(&s, 1), vec![true, false, true, false]);
        // master goes nowhere
        assert_eq!(reach_of(&s, 0), vec![false, false, false, false]);
        // out of range
        assert_eq!(reach_of(&s, 9), vec![false, false, false, false]);
    }

    #[test]
    fn a_send_cycle_leads_back_to_its_start_and_stops() {
        // LowLatency.h: "`from` itself not included unless a cycle leads back"
        let mut s = song_with_tracks(3);
        s.mixer[1].to_master = false;
        s.mixer[2].to_master = false;
        s.mixer[1].sends.push(MixerSend { target: 2, level: 1.0, ..MixerSend::default() });
        s.mixer[2].sends.push(MixerSend { target: 1, level: 1.0, ..MixerSend::default() });
        assert_eq!(reach_of(&s, 1), vec![false, true, true]);
        assert_eq!(reach_of(&s, 2), vec![false, true, true]);

        // a live insert in the cycle: the bypass walk terminates and covers both inserts
        s.mixer[1].input_channel = 0;
        s.mixer[1].monitor = InputMonitor::On;
        assert_eq!(bypass_tracks(&s, &[]), tracks(&[0, 1, 1]));
        // an armed take through the cycle holds both inserts, so nothing is bypassed
        assert!(bypass_tracks(&s, &[1]).is_empty());
    }

    #[test]
    fn a_live_input_needs_an_input_and_arm_or_monitor_on() {
        let mut s = song_with_tracks(3);
        assert!(!is_live(&s, 1, &[1])); // no audio input
        s.mixer[1].input_channel = 0;
        assert!(!is_live(&s, 1, &[])); // "when armed", not armed
        assert!(is_live(&s, 1, &[1]));
        s.mixer[1].monitor = InputMonitor::On;
        assert!(is_live(&s, 1, &[]));
        // the Master and out-of-range inserts are never live
        s.mixer[0].input_channel = 0;
        assert!(!is_live(&s, 0, &[0]) && !is_live(&s, 9, &[9]));
        // an armed insert without an input is not a live path
        let mut s = song_with_tracks(3);
        assert!(bypass_tracks(&s, &[2]).is_empty());
    }

    #[test]
    fn a_slot_mask_is_read_only_inside_its_bounds() {
        assert!(!bypassed(&[], 0, 0));
        assert!(!bypassed(&[!0u32], -1, 0) && !bypassed(&[!0u32], 0, -1));
        assert!(!bypassed(&[!0u32], 1, 0)); // no mask for that track
        assert!(bypassed(&[1], 0, 0) && !bypassed(&[1], 0, 1));
    }
}
