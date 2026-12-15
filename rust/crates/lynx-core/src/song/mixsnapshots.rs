//! Mix snapshots (LYNX's own, round 190hp): Take snapshot captures the whole mix — every
//! insert's fader, pan, separation, mute, its route to the Master and its sends — named
//! "Snapshot n", at most `MAX_MIX_SNAPSHOTS` per project; Recall, Update, Rename, Delete and
//! Compare A/B act on them. A recall is one undo step. The rest of the mix (effects, EQ, colours,
//! names, solo) stays as it is. Insert numbers follow the mixer's reordering and deletion
//! (`remap`); an insert added after the snapshot keeps its settings, and a send that would now
//! make a loop is left out (`Song::can_route`). Port of `src/core/MixSnapshots.h`.

use super::meter::MAX_FADER_GAIN;
use super::mixer::{MixSnapshot, MixSnapshotInsert, MAX_MIX_SNAPSHOTS};
use super::song::Song;

// The mix as it is now.
pub fn capture(song: &Song, name: &str) -> MixSnapshot {
    let inserts = song
        .mixer
        .as_slice()
        .iter()
        .enumerate()
        .map(|(t, m)| MixSnapshotInsert {
            track: t as i32,
            volume: m.volume,
            pan: m.pan,
            stereo: m.stereo,
            muted: m.muted,
            to_master: m.to_master,
            master_level: m.master_level,
            sends: m.sends.clone(),
        })
        .collect();
    MixSnapshot { name: name.to_string(), inserts }
}

// The mix now is the snapshot's (what it holds of it).
pub fn matches(song: &Song, snap: &MixSnapshot) -> bool {
    for e in &snap.inserts {
        if e.track < 0 || (e.track as usize) >= song.mixer.size() {
            continue;
        }
        let m = &song.mixer.as_slice()[e.track as usize];
        if m.volume != e.volume
            || m.pan != e.pan
            || m.stereo != e.stereo
            || m.muted != e.muted
            || m.master_level != e.master_level
            || (e.track > 0 && (m.to_master != e.to_master || m.sends != e.sends))
        {
            return false;
        }
    }
    true
}

// A name no snapshot of the project has: "Snapshot 1", "Snapshot 2"...
pub fn free_name(song: &Song, stem: &str) -> String {
    for n in 1.. {
        let name = format!("{stem} {n}");
        if !song.mix_snapshots.iter().any(|s| s.name == name) {
            return name;
        }
    }
    String::new()
}

// Take snapshot: the index of the new snapshot, -1 when the project already has the maximum. It
// becomes the current one (the mix is that snapshot now).
pub fn take(song: &mut Song, stem: &str) -> i32 {
    if song.mix_snapshots.len() >= MAX_MIX_SNAPSHOTS {
        return -1;
    }
    let name = free_name(song, stem);
    song.mix_snapshots.push(capture(song, &name));
    let index = song.mix_snapshots.len() as i32 - 1;
    if song.mix_snapshot_current != index {
        song.mix_snapshot_previous = song.mix_snapshot_current;
        song.mix_snapshot_current = index;
    }
    index
}

// Update: the snapshot becomes the mix as it is now (its name stays).
pub fn update(song: &mut Song, index: i32) -> bool {
    if index < 0 || index as usize >= song.mix_snapshots.len() {
        return false;
    }
    let inserts = capture(song, "").inserts;
    song.mix_snapshots[index as usize].inserts = inserts;
    true
}

// Recall: the mix takes the snapshot's settings.
pub fn recall(song: &mut Song, index: i32) -> bool {
    if index < 0 || index as usize >= song.mix_snapshots.len() {
        return false;
    }
    let snap = song.mix_snapshots[index as usize].clone();
    let n = song.mixer.size() as i32;
    for e in &snap.inserts {
        // the levels first, and the sends of the snapshot's inserts cleared
        if e.track < 0 || e.track >= n {
            continue;
        }
        let m = &mut song.mixer.edit()[e.track as usize];
        m.volume = e.volume.clamp(0.0, 1.0);
        m.pan = e.pan.clamp(-1.0, 1.0);
        m.stereo = e.stereo.clamp(-1.0, 1.0);
        m.muted = e.muted;
        m.master_level = e.master_level.clamp(0.0, MAX_FADER_GAIN);
        if e.track > 0 {
            m.to_master = e.to_master;
            m.sends.clear();
        }
    }
    for e in &snap.inserts {
        // then the routes, each only where it makes no loop
        if e.track <= 0 || e.track >= n {
            continue;
        }
        for send in &e.sends {
            if send.target > 0 && send.target < n && send.target != e.track && song.can_route(e.track, send.target) {
                let mut kept = send.clone();
                kept.level = send.level.clamp(0.0, MAX_FADER_GAIN);
                song.mixer.edit()[e.track as usize].sends.push(kept);
            }
        }
    }
    if song.mix_snapshot_current != index {
        song.mix_snapshot_previous = song.mix_snapshot_current;
        song.mix_snapshot_current = index;
    }
    true
}

// Compare A/B: recalls the snapshot recalled before the current one (they swap).
pub fn can_compare(song: &Song) -> bool {
    let n = song.mix_snapshots.len() as i32;
    song.mix_snapshot_previous >= 0
        && song.mix_snapshot_previous < n
        && song.mix_snapshot_current >= 0
        && song.mix_snapshot_current < n
        && song.mix_snapshot_previous != song.mix_snapshot_current
}

pub fn compare_ab(song: &mut Song) -> bool {
    can_compare(song) && recall(song, song.mix_snapshot_previous)
}

pub fn rename(song: &mut Song, index: i32, name: &str) -> bool {
    if index < 0 || index as usize >= song.mix_snapshots.len() || name.is_empty() {
        return false;
    }
    song.mix_snapshots[index as usize].name = name.to_string();
    true
}

pub fn remove(song: &mut Song, index: i32) -> bool {
    if index < 0 || index as usize >= song.mix_snapshots.len() {
        return false;
    }
    song.mix_snapshots.remove(index as usize);
    for i in [&mut song.mix_snapshot_current, &mut song.mix_snapshot_previous] {
        *i = if *i == index { -1 } else if *i > index { *i - 1 } else { *i };
    }
    true
}

// The inserts were renumbered (`map`: old number -> new, < 0 = deleted; the Master stays 0).
pub fn remap(song: &mut Song, map: &impl Fn(i32) -> i32) {
    for s in &mut song.mix_snapshots {
        for e in &mut s.inserts {
            if e.track > 0 {
                e.track = map(e.track);
            }
            for send in &mut e.sends {
                send.target = map(send.target);
            }
            e.sends.retain(|x| x.target > 0);
        }
        s.inserts.retain(|e| e.track >= 0);
        s.inserts.sort_by_key(|e| e.track);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cowvector::CowVector;
    use crate::song::mixer::EffectSlot;
    use crate::song::mixerops;

    fn five_insert_song() -> Song {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(4));
        s
    }

    // c190hp_mix_snapshots_take_recall_and_compare
    #[test]
    fn take_recall_and_compare() {
        let mut song = five_insert_song();
        song.mixer.edit()[1].volume = 0.5;
        song.mixer.edit()[2].pan = -0.25;
        song.set_route(1, 3, true, 0.7);
        song.mixer.edit()[2].effects.push(EffectSlot::default());
        assert_eq!(take(&mut song, "Snapshot"), 0);
        assert_eq!(song.mix_snapshots[0].name, "Snapshot 1");
        assert_eq!(song.mix_snapshot_current, 0);
        // B: another mix.
        song.mixer.edit()[1].volume = 0.9;
        song.mixer.edit()[2].pan = 0.5;
        song.mixer.edit()[3].muted = true;
        song.set_route(1, 3, false, 0.0);
        song.set_route(3, 1, true, 0.4); // (the other way round: possible now that 1 no longer sends to 3)
        song.mixer.edit()[2].colour = 0xff11_2233; // (not part of a snapshot)
        assert_eq!(take(&mut song, "Snapshot"), 1);
        assert_eq!((song.mix_snapshot_previous, song.mix_snapshots[1].name.as_str()), (0, "Snapshot 2"));
        assert!(matches(&song, &song.mix_snapshots[1].clone()));
        assert!(!matches(&song, &song.mix_snapshots[0].clone()));
        // Recall A: levels, mute and the routes come back; the loop 3 -> 1 -> 3 cannot happen.
        assert!(recall(&mut song, 0));
        assert_eq!(song.mixer.as_slice()[1].volume, 0.5);
        assert_eq!(song.mixer.as_slice()[2].pan, -0.25);
        assert!(!song.mixer.as_slice()[3].muted && song.routes(1, 3) && !song.routes(3, 1));
        assert_eq!(song.mixer.as_slice()[2].colour, 0xff11_2233);
        assert_eq!(song.mixer.as_slice()[2].effects.size(), 1);
        assert_eq!((song.mix_snapshot_current, song.mix_snapshot_previous), (0, 1));
        assert!(matches(&song, &song.mix_snapshots[0].clone()));
        // Compare A/B: B, then A again.
        assert!(can_compare(&song) && compare_ab(&mut song));
        assert!(song.mixer.as_slice()[3].muted && song.routes(3, 1));
        assert_eq!(song.mixer.as_slice()[1].volume, 0.9);
        assert!(compare_ab(&mut song));
        assert_eq!(song.mixer.as_slice()[1].volume, 0.5);
        // Update, rename, remove, the cap.
        song.mixer.edit()[4].volume = 0.1;
        assert!(update(&mut song, 0) && matches(&song, &song.mix_snapshots[0].clone()) && rename(&mut song, 0, "Verse"));
        assert!(remove(&mut song, 1));
        assert_eq!((song.mix_snapshot_previous, song.mix_snapshot_current), (-1, 0));
        assert!(!can_compare(&song));
        while song.mix_snapshots.len() < MAX_MIX_SNAPSHOTS {
            assert!(take(&mut song, "Snapshot") >= 0);
        }
        assert_eq!(take(&mut song, "Snapshot"), -1);
        assert_eq!(song.mix_snapshots.len(), MAX_MIX_SNAPSHOTS);
        assert_eq!(song.mix_snapshots[1].name, "Snapshot 1"); // (free names: "Verse" took the first one's place)
        assert!(!rename(&mut song, 0, ""));
        assert!(!update(&mut song, 99) && !recall(&mut song, 99) && !remove(&mut song, 99));
    }

    // c190hp_mix_snapshots_follow_the_mixer_reordering
    #[test]
    fn snapshots_follow_the_mixer_reordering() {
        let mut song = five_insert_song();
        song.mixer.edit()[1].volume = 0.3;
        song.mixer.edit()[2].volume = 0.6;
        song.set_route(2, 4, true, 0.5);
        take(&mut song, "Snapshot");
        mixerops::swap_tracks(&mut song, 1, 2); // the inserts change places: the snapshot follows them
        let at = |song: &Song, t: i32| {
            song.mix_snapshots[0]
                .inserts
                .iter()
                .find(|e| e.track == t)
                .unwrap_or_else(|| panic!("snapshot insert {t}"))
                .clone()
        };
        assert_eq!(at(&song, 1).volume, 0.6);
        assert_eq!(at(&song, 2).volume, 0.3);
        assert_eq!((at(&song, 1).sends.len(), at(&song, 1).sends[0].target), (1, 4));
        assert!(matches(&song, &song.mix_snapshots[0].clone()));
        assert!(mixerops::delete_track(&mut song, 4)); // a deleted insert's entry and the sends to it go
        assert!(at(&song, 1).sends.is_empty());
        assert!(!song.mix_snapshots[0].inserts.iter().any(|e| e.track == 4));
        song.mixer.edit()[1].volume = 1.0;
        assert!(recall(&mut song, 0));
        assert_eq!(song.mixer.as_slice()[1].volume, 0.6);
        // A direct remap: entries follow, sends to deleted inserts go, inserts stay sorted.
        let mut s2 = five_insert_song();
        take(&mut s2, "Snapshot");
        remap(&mut s2, &|t| if t == 1 { -1 } else if t == 2 { 1 } else if t == 3 { 2 } else { t });
        assert_eq!(s2.mix_snapshots[0].inserts.iter().map(|e| e.track).collect::<Vec<_>>(), vec![0, 1, 2, 4]);
    }
}
