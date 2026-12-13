//! Stable ids for the song's entities and one place that knows every index reference between
//! them. Port of `core/SessionIds.{h,cpp}`.
//!
//! Channels, patterns, automations, arrangements and clips get a 64-bit uid = participant tag
//! << 40 | counter, so two people can create things at the same time without collisions.
//! `normalize()` runs after every edit: it gives a fresh uid to whatever has none or repeats an
//! earlier one, so none of the editing code has to know about uids.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::automation::{AutomationTarget, AutomationTargetKind};
use super::clip::ClipKind;
use super::mixer::EffectSlot;
use super::song::Song;

pub const TAG_SHIFT: u32 = 40;
pub const COUNTER_MASK: u64 = (1u64 << TAG_SHIFT) - 1;

pub fn tag_of(uid: u64) -> u32 {
    (uid >> TAG_SHIFT) as u32
}
pub fn make(tag: u32, counter: u64) -> u64 {
    (tag as u64) << TAG_SHIFT | (counter & COUNTER_MASK)
}

// A new uid for the participant editing this copy (song.session.me).
pub fn next(song: &mut Song) -> u64 {
    song.next_uid += 1;
    make(song.session.me, song.next_uid)
}

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E3779B97F4A7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

// A random 128-bit id as 32 hex digits.
pub fn new_project_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
    let seed = nanos
        ^ ((std::process::id() as u64) << 32)
        ^ SEQ.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9E3779B97F4A7C15);
    format!("{}{}", to_hex(mix(seed)), to_hex(mix(seed ^ 0xD1B54A32D192ED03)))
}

// uid as 16 hex digits and back (0 when invalid).
pub fn to_hex(uid: u64) -> String {
    format!("{uid:016x}")
}
pub fn from_hex(hex: &str) -> u64 {
    if hex.is_empty() || hex.len() > 16 {
        return 0;
    }
    let mut v = 0u64;
    for c in hex.chars() {
        let d = c.to_digit(16);
        match d {
            Some(d) => v = v << 4 | d as u64,
            None => return 0,
        }
    }
    v
}

// Fresh uids where they are 0 or repeated, a project id when there is none, and next_uid past
// every counter of this participant's uids. Whether anything changed.
pub fn normalize(song: &mut Song) -> bool {
    let mut changed = false;
    if song.project_id.is_empty() {
        song.project_id = new_project_id();
        changed = true;
    }

    let me = song.session.me;
    let mut highest = song.next_uid;
    let mut see = |uid: u64| {
        if uid != 0 && tag_of(uid) == me {
            highest = highest.max(uid & COUNTER_MASK);
        }
    };
    for c in song.channels.iter() {
        see(c.uid);
    }
    for p in &song.patterns {
        see(p.uid);
    }
    for a in song.automations.iter() {
        see(a.uid);
    }
    for a in &song.arrangements {
        see(a.uid);
        for c in a.clips.iter() {
            see(c.uid);
        }
    }
    for c in song.playlist.iter() {
        see(c.uid);
    }
    song.next_uid = highest;

    fn fix(seen: &mut HashSet<u64>, uid: &mut u64, tag: u32, next_uid: &mut u64) -> bool {
        if *uid == 0 || !seen.insert(*uid) {
            *next_uid += 1;
            *uid = make(tag, *next_uid);
            seen.insert(*uid);
            true
        } else {
            false
        }
    }

    // channels (written only when one needs a uid)
    {
        let mut seen = HashSet::new();
        let clean = song.channels.iter().all(|c| c.uid != 0 && seen.insert(c.uid));
        if !clean {
            seen.clear();
            let mut next_uid = song.next_uid;
            for c in song.channels.edit() {
                changed |= fix(&mut seen, &mut c.uid, me, &mut next_uid);
            }
            song.next_uid = next_uid;
        }
    }
    // patterns
    {
        let mut seen = HashSet::new();
        let mut next_uid = song.next_uid;
        for p in &mut song.patterns {
            changed |= fix(&mut seen, &mut p.uid, me, &mut next_uid);
        }
        song.next_uid = next_uid;
    }
    // automations (written only when one needs a uid)
    {
        let mut seen = HashSet::new();
        let clean = song.automations.iter().all(|a| a.uid != 0 && seen.insert(a.uid));
        if !clean {
            seen.clear();
            let mut next_uid = song.next_uid;
            for a in song.automations.edit() {
                changed |= fix(&mut seen, &mut a.uid, me, &mut next_uid);
            }
            song.next_uid = next_uid;
        }
    }
    // arrangements
    {
        let mut seen = HashSet::new();
        let mut next_uid = song.next_uid;
        for a in &mut song.arrangements {
            changed |= fix(&mut seen, &mut a.uid, me, &mut next_uid);
        }
        song.next_uid = next_uid;
    }
    // the Playlist's clips, then the other arrangements' (read first, written only when needed)
    {
        let mut seen = HashSet::new();
        let clean = song.playlist.iter().all(|c| c.uid != 0 && seen.insert(c.uid));
        if !clean {
            seen.clear();
            let mut next_uid = song.next_uid;
            for c in song.playlist.edit() {
                changed |= fix(&mut seen, &mut c.uid, me, &mut next_uid);
            }
            song.next_uid = next_uid;
        }
        let mut stored_clean = true;
        song.for_each_stored_clip_list(|list| {
            for c in list.iter() {
                if stored_clean && (c.uid == 0 || !seen.insert(c.uid)) {
                    stored_clean = false;
                }
            }
        });
        if !stored_clean {
            seen.clear();
            for c in song.playlist.iter() {
                seen.insert(c.uid);
            }
            let mut next_uid = song.next_uid;
            song.for_each_stored_clip_list(|list| {
                for c in list.iter_mut() {
                    changed |= fix(&mut seen, &mut c.uid, me, &mut next_uid);
                }
            });
            song.next_uid = next_uid;
        }
    }
    changed
}

pub mod refs {
    use super::*;

    // The target's index refers to a channel.
    pub fn targets_channel(t: &AutomationTarget) -> bool {
        matches!(
            t.kind,
            AutomationTargetKind::ChannelVolume
                | AutomationTargetKind::ChannelPan
                | AutomationTargetKind::ChannelParam
                | AutomationTargetKind::ChannelAdjust
        )
    }

    // The target's index refers to an insert (and, for mixerSend, its slot to an insert too).
    pub fn targets_insert(t: &AutomationTarget) -> bool {
        matches!(
            t.kind,
            AutomationTargetKind::MixerVolume
                | AutomationTargetKind::MixerPan
                | AutomationTargetKind::EffectParam
                | AutomationTargetKind::EffectMix
                | AutomationTargetKind::MixerSend
        )
    }

    pub fn for_each_channel_ref<F: FnMut(&mut i32)>(song: &mut Song, mut f: F) {
        for p in &mut song.patterns {
            for n in p.notes.edit() {
                f(&mut n.channel);
            }
            for l in &mut p.channel_loops {
                f(&mut l.channel);
            }
        }
        song.for_each_clip_list(|list| {
            for c in list.iter_mut() {
                if c.kind == ClipKind::Audio {
                    f(&mut c.channel);
                }
            }
        });
        for t in &mut song.playlist_tracks {
            f(&mut t.channel);
        }
        for c in song.channels.edit() {
            for child in &mut c.layer.children {
                f(child);
            }
        }
        song.for_each_target(|t| {
            if targets_channel(t) {
                f(&mut t.index);
            }
        });
        for a in song.automations.edit() {
            f(&mut a.source.channel);
        }
    }

    pub fn for_each_pattern_ref<F: FnMut(&mut i32)>(song: &mut Song, mut f: F) {
        song.for_each_clip_list(|list| {
            for c in list.iter_mut() {
                if c.kind == ClipKind::Pattern {
                    f(&mut c.pattern);
                }
            }
        });
        song.for_each_block_list(|list| {
            for b in list.iter_mut() {
                f(&mut b.pattern);
            }
        });
        for c in song.channels.edit() {
            // a Loop Starter channel's pattern
            if c.loop_starter_pattern >= 0 {
                f(&mut c.loop_starter_pattern);
            }
        }
        f(&mut song.current_pattern);
    }

    pub fn for_each_automation_ref<F: FnMut(&mut i32)>(song: &mut Song, mut f: F) {
        song.for_each_clip_list(|list| {
            for c in list.iter_mut() {
                if c.kind == ClipKind::Automation {
                    f(&mut c.automation);
                }
            }
        });
    }

    fn slot_insert_refs<F: FnMut(&mut i32)>(slot: &mut EffectSlot, f: &mut F) {
        f(&mut slot.sidechain);
        f(&mut slot.sidechain2);
        f(&mut slot.send_tracks[0]);
        f(&mut slot.send_tracks[1]);
        for t in &mut slot.patcher.output_tracks {
            f(t);
        }
        for b in &mut slot.branches {
            for child in &mut b.chain {
                slot_insert_refs(child, f);
            }
        }
    }

    pub fn for_each_insert_ref<F: FnMut(&mut i32)>(song: &mut Song, mut f: F) {
        for c in song.channels.edit() {
            f(&mut c.mixer_track);
            for t in &mut c.patcher.output_tracks {
                f(t);
            }
        }
        for m in song.mixer.edit() {
            for s in &mut m.sends {
                f(&mut s.target);
            }
            for e in m.effects.edit() {
                slot_insert_refs(e, &mut f);
            }
        }
        for t in &mut song.playlist_tracks {
            f(&mut t.mixer_track);
        }
        song.for_each_target(|t| {
            if targets_insert(t) {
                f(&mut t.index);
                if t.kind == AutomationTargetKind::MixerSend {
                    f(&mut t.slot);
                }
            }
        });
        for a in song.automations.edit() {
            f(&mut a.source.track);
        }
    }

    pub fn for_each_row_ref<F: FnMut(&mut i32)>(song: &mut Song, mut f: F) {
        song.for_each_clip_list(|list| {
            for c in list.iter_mut() {
                f(&mut c.track);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::Automation;
    use crate::song::clip::Clip;
    use crate::song::pattern::Pattern;

    #[test]
    fn uids_carry_the_participant_tag() {
        assert_eq!(TAG_SHIFT, 40);
        let uid = make(7, 42);
        assert_eq!(tag_of(uid), 7);
        assert_eq!(uid & COUNTER_MASK, 42);
        assert_eq!(tag_of(make(7, COUNTER_MASK + 3)), 7);
        assert_eq!(make(7, COUNTER_MASK + 3) & COUNTER_MASK, 2);
        let hex = to_hex(uid);
        assert_eq!(hex.len(), 16);
        assert_eq!(from_hex(&hex), uid);
        assert_eq!(from_hex(""), 0);
        assert_eq!(from_hex("xyz"), 0);
        assert_eq!(from_hex("00000000000000007"), 0); // (17 digits)
        let id = new_project_id();
        assert_eq!(id.len(), 32);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(id, new_project_id());
    }

    #[test]
    fn normalize_fills_and_deduplicates() {
        let mut s = Song::default();
        s.session.me = 3;
        s.channels.push(Default::default());
        s.channels.push(Default::default());
        s.channels.edit()[0].uid = 5;
        s.channels.edit()[1].uid = 5;
        s.patterns.push(Pattern::default());
        s.patterns.push(Pattern::default());
        s.patterns[0].uid = make(3, 9);
        s.patterns[1].uid = make(3, 9);
        s.automations.push(Automation::default());
        s.playlist.push(Clip::default());
        assert!(normalize(&mut s));
        assert!(!s.project_id.is_empty());
        assert_ne!(s.channels[0].uid, s.channels[1].uid);
        assert_ne!(s.patterns[0].uid, s.patterns[1].uid);
        assert_ne!(s.automations[0].uid, 0);
        assert_ne!(s.playlist[0].uid, 0);
        assert_ne!(s.arrangements[0].uid, 0);
        assert!(s.next_uid >= 9); // (past the counters it saw)
        assert!(!normalize(&mut s));
    }

    #[test]
    fn references_visit_every_field() {
        let mut s = Song::default();
        s.patterns.push(Pattern::default());
        s.patterns[0].notes.push(Default::default());
        s.channels.push(Default::default());
        s.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(2));
        s.mixer.edit()[1].sends.push(Default::default());
        s.mixer.edit()[1].effects.push(EffectSlot { sidechain: 2, ..Default::default() });
        s.mixer.edit()[1].effects.edit()[0].patcher.output_tracks = vec![1];
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, track: 0, ..Default::default() });
        s.automations.push(Automation {
            target: AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, ..Default::default() },
            ..Default::default()
        });
        let mut seen = Vec::new();
        refs::for_each_channel_ref(&mut s, |i| seen.push(("channel", *i)));
        refs::for_each_pattern_ref(&mut s, |i| seen.push(("pattern", *i)));
        refs::for_each_automation_ref(&mut s, |i| seen.push(("automation", *i)));
        refs::for_each_insert_ref(&mut s, |i| seen.push(("insert", *i)));
        refs::for_each_row_ref(&mut s, |i| seen.push(("row", *i)));
        assert!(seen.contains(&("channel", 0)));
        assert!(seen.contains(&("pattern", 0)));
        assert!(seen.contains(&("insert", 2))); // (the sidechain)
        assert!(seen.contains(&("insert", 1))); // (the send and the target)
        assert!(seen.contains(&("row", 0)));
    }
}
