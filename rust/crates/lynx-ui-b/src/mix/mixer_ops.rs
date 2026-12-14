//! Port of the parts of `src/core/MixerOps.h` the Mixer component uses: the Current track, the neighbour
//! selection, the "Show only used inserts" rule and its delete bookkeeping. The rest of MixerOps (moving, deleting
//! and trimming tracks) stays with the host's engine edits.

use std::collections::BTreeSet;

use lynx_core::song::Song;

pub fn current_track(song: &Song) -> i32 {
    for t in (1..song.mixer.size() as i32).rev() {
        if song.mixer[t as usize].current {
            return t;
        }
    }
    -1
}

pub fn is_current_track(song: &Song, t: i32) -> bool {
    t > 0 && t < song.mixer.size() as i32 && song.mixer[t as usize].current
}

/// The mixer's last insert, the Current track left out (0 = only the Master).
pub fn last_insert(song: &Song) -> i32 {
    let current = current_track(song);
    (if current > 0 { current } else { song.mixer.size() as i32 } - 1).max(0)
}

/// The track `delta` steps from `from` among `count` tracks (0 = Master), skipping the ones `hidden` says are not
/// shown; it stays put at the ends.
pub fn neighbour_track(count: i32, from: i32, delta: i32, hidden: impl Fn(i32) -> bool) -> i32 {
    if count <= 0 {
        return 0;
    }
    let mut at = if from < 0 { 0 } else if from >= count { count - 1 } else { from };
    let step = if delta < 0 { -1 } else { 1 };
    for _ in 0..delta.abs() {
        let mut next = at + step;
        while next >= 0 && next < count && hidden(next) {
            next += step;
        }
        if next < 0 || next >= count {
            break;
        }
        at = next;
    }
    at
}

/// One flag per insert and one for the "+" button (which never hides); the Master never hides.
pub fn hidden_unused_inserts(song: &Song, keep: &BTreeSet<i32>) -> Vec<bool> {
    let tracks = song.mixer.size();
    let mut hidden = vec![false; tracks + 1];
    for t in 1..tracks {
        hidden[t] = !keep.contains(&(t as i32)) && !song.insert_in_use(t as i32);
    }
    hidden
}

fn is_insert(song: &Song, t: i32) -> bool {
    t >= 0 && (t as usize) < song.mixer.size()
}

fn slot_points_at(slot: &lynx_core::song::mixer::EffectSlot, t: i32) -> bool {
    if slot.sidechain == t || slot.sidechain2 == t || slot.send_tracks.contains(&t) || slot.patcher.output_tracks.contains(&t) {
        return true;
    }
    for branch in &slot.branches {
        if branch.chain.iter().any(|s| slot_points_at(s, t)) {
            return true;
        }
    }
    for node in slot.patcher.nodes.iter() {
        if !node.generator && slot_points_at(&node.effect, t) {
            return true;
        }
    }
    false
}

fn side_routed_to(song: &Song, t: i32) -> bool {
    for x in 1..song.mixer.size() {
        if x as i32 == t {
            continue;
        }
        if song.mixer[x].effects.iter().any(|s| slot_points_at(s, t)) {
            return true;
        }
    }
    false
}

/// FL: a channel's output, a Playlist track, a route in or out, or a sidechain points at it.
pub fn insert_linked(song: &Song, t: i32) -> bool {
    if !is_insert(song, t) {
        return true; // the Master, or no such insert: never trimmed
    }
    if song.channels.iter().any(|c| c.mixer_track == t) {
        return true;
    }
    if song.playlist_tracks.iter().any(|p| p.mixer_track == t) {
        return true;
    }
    let count = song.mixer.size() as i32;
    if song.mixer[t as usize].sends.iter().any(|s| s.target > 0 && s.target != t && s.target < count) {
        return true;
    }
    for x in 1..count {
        if x != t && song.mixer[x as usize].sends.iter().any(|s| s.target == t) {
            return true;
        }
    }
    side_routed_to(song, t)
}

/// A track with effects or a name of its own (not a moved fader or colour).
pub fn insert_non_empty(song: &Song, t: i32) -> bool {
    if !is_insert(song, t) {
        return false;
    }
    let m = &song.mixer[t as usize];
    !m.effects.is_empty() || (!m.name.is_empty() && m.name != format!("Insert {t}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrimUnused {
    /// Unlinked tracks only (FL's ticked choice).
    UnlinkedOnly,
    /// Unlinked and non-empty tracks too.
    UnlinkedAndNonEmpty,
}

/// FL walks inserts 1..last (not the Master, not its "Current" track) and keeps those the trim accepts.
pub fn unused_tracks(song: &Song, mode: TrimUnused) -> Vec<i32> {
    (1..song.mixer.size() as i32)
        .filter(|&t| !insert_linked(song, t) && (mode == TrimUnused::UnlinkedAndNonEmpty || !insert_non_empty(song, t)))
        .collect()
}

/// Renumbers every track reference through `map`.
pub fn remap_track_references(song: &mut Song, map: impl Fn(i32) -> i32 + Copy) {
    for c in song.channels.edit() {
        c.mixer_track = map(c.mixer_track).max(0);
    }
    for vca in &mut song.vcas {
        for m in &mut vca.members {
            *m = map(*m);
        }
        vca.members.retain(|&m| m > 0);
        vca.members.sort_unstable();
    }
    for pt in &mut song.playlist_tracks {
        if pt.mixer_track > 0 {
            pt.mixer_track = map(pt.mixer_track);
            if pt.mixer_track < 0 && pt.mode == lynx_core::song::links::PlaylistTrackMode::Audio {
                pt.mode = lynx_core::song::links::PlaylistTrackMode::Unassigned;
            }
        }
    }
    for track in song.mixer.edit() {
        for send in &mut track.sends {
            send.target = map(send.target);
        }
        track.sends.retain(|s| s.target > 0);
        for slot in track.effects.edit() {
            remap_slot(slot, map);
        }
    }
    for a in song.automations.edit() {
        use lynx_core::song::automation::AutomationTargetKind as K;
        let is_track_target = matches!(
            a.target.kind,
            K::MixerVolume | K::MixerPan | K::EffectParam | K::EffectMix | K::MixerSend | K::VcaLevel
        );
        if is_track_target {
            a.target.index = map(a.target.index);
            if a.target.kind == K::MixerSend && a.target.slot > 0 {
                a.target.slot = map(a.target.slot);
            }
            if a.target.index < 0 || a.target.slot < 0 {
                a.target = Default::default();
            }
        }
        if a.source.track > 0 {
            a.source.track = map(a.source.track);
        }
    }
}

fn remap_slot(slot: &mut lynx_core::song::mixer::EffectSlot, map: impl Fn(i32) -> i32 + Copy) {
    for source in [&mut slot.sidechain, &mut slot.sidechain2] {
        if *source > 0 {
            *source = map(*source).max(-1);
        }
    }
    for send in &mut slot.send_tracks {
        if *send > 0 {
            *send = map(*send).max(0);
        }
    }
    for t in &mut slot.patcher.output_tracks {
        if *t > 0 {
            *t = map(*t).max(0);
        }
    }
    for branch in &mut slot.branches {
        for s in &mut branch.chain {
            remap_slot(s, map);
        }
    }
    for node in slot.patcher.nodes.edit() {
        if !node.generator {
            remap_slot(&mut node.effect, map);
        }
    }
}

/// Exchanges two inserts (the Master never moves) and renumbers the references and default names.
pub fn swap_tracks(song: &mut Song, a: i32, b: i32) {
    if a == b || !is_insert(song, a) || !is_insert(song, b) {
        return;
    }
    song.mixer.edit().swap(a as usize, b as usize);
    for (now, was) in [(a, b), (b, a)] {
        let name = &mut song.mixer[now as usize].name;
        if *name == format!("Insert {was}") {
            *name = format!("Insert {now}");
        }
    }
    remap_track_references(song, move |t| if t == a { b } else if t == b { a } else { t });
}

/// Moves the selected inserts left or right as a block; the Master never moves. `selection` is updated.
pub fn move_tracks(song: &mut Song, selection: &mut Vec<i32>, delta: i32) -> bool {
    let count = song.mixer.size() as i32;
    selection.sort_unstable();
    selection.dedup();
    selection.retain(|&t| t > 0 && t < count);
    if selection.is_empty() || delta == 0 || (delta < 0 && selection[0] == 1) || (delta > 0 && *selection.last().unwrap() == count - 1) {
        return false;
    }
    if delta < 0 {
        for t in selection.iter_mut() {
            swap_tracks(song, *t, *t - 1);
            *t -= 1;
        }
    } else {
        for t in selection.iter_mut().rev() {
            swap_tracks(song, *t, *t + 1);
            *t += 1;
        }
    }
    true
}

fn renumber_default_names(song: &mut Song, from: i32, delta: i32) {
    for t in from.max(1)..song.mixer.size() as i32 {
        let name = &mut song.mixer[t as usize].name;
        let old = t - delta;
        if old >= 1 && *name == format!("Insert {old}") {
            *name = format!("Insert {t}");
        }
    }
}

/// Deletes insert `t`: the following inserts move one place left and a blank insert takes the last place, so the
/// count stays. Every reference is renumbered.
pub fn delete_track(song: &mut Song, t: i32) -> bool {
    let count = song.mixer.size() as i32;
    if t < 1 || t >= count {
        return false;
    }
    let mut targeted = Vec::new();
    for (i, a) in song.automations.iter().enumerate() {
        if a.target.kind != lynx_core::song::automation::AutomationTargetKind::None {
            targeted.push(i);
        }
    }
    remap_track_references(song, move |x| if x == t { -1 } else if x > t { x - 1 } else { x });
    for i in targeted {
        if song.automations[i].target.kind == lynx_core::song::automation::AutomationTargetKind::None {
            let name = &song.automations[i].name;
            if !name.ends_with(" (target deleted)") {
                song.automations[i].name = format!("{name} (target deleted)");
            }
        }
    }
    song.mixer.edit().remove(t as usize);
    song.mixer.push(Default::default());
    renumber_default_names(song, t, -1);
    song.mixer[count as usize - 1].name = format!("Insert {}", count - 1);
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkedPlaylistTracks {
    Unlink,
    DeleteToo,
}

/// FL's "Delete" on selected mixer tracks. Playlist tracks linked to them are unlinked (or deleted too).
pub fn delete_tracks(song: &mut Song, tracks: &[i32], linked: LinkedPlaylistTracks) -> i32 {
    let mut tracks = tracks.to_vec();
    tracks.sort_unstable();
    tracks.dedup();
    tracks.retain(|&t| t >= 1 && t < song.mixer.size() as i32);
    if tracks.is_empty() {
        return 0;
    }
    let playlist: Vec<usize> = (0..song.playlist_tracks.len())
        .filter(|&i| tracks.contains(&song.playlist_tracks[i].mixer_track))
        .collect();
    for i in playlist {
        let pt = &mut song.playlist_tracks[i];
        if linked == LinkedPlaylistTracks::DeleteToo {
            pt.name.clear();
            pt.colour = 0;
            pt.icon = 0;
        }
        pt.mode = lynx_core::song::links::PlaylistTrackMode::Unassigned;
        pt.mixer_track = -1;
        pt.channel = -1;
    }
    let mut deleted = 0;
    for &t in tracks.iter().rev() {
        if delete_track(song, t) {
            deleted += 1;
        }
    }
    deleted
}

/// Removes the tracks (from the right, so the numbers stay valid) and shrinks the mixer.
pub fn trim_tracks(song: &mut Song, mut tracks: Vec<i32>) -> i32 {
    tracks.sort_unstable();
    tracks.dedup();
    let mut removed = 0;
    for &t in tracks.iter().rev() {
        if delete_track(song, t) {
            song.mixer.pop();
            removed += 1;
        }
    }
    removed
}

pub fn trim_unused_tracks(song: &mut Song, mode: TrimUnused) -> i32 {
    trim_tracks(song, unused_tracks(song, mode))
}

/// The kept set with the deleted numbers gone and the later ones moved left as their inserts did.
pub fn revealed_after_delete(revealed: &BTreeSet<i32>, deleted: &[i32]) -> BTreeSet<i32> {
    let mut deleted = deleted.to_vec();
    deleted.sort_unstable();
    deleted.dedup();
    let mut result = BTreeSet::new();
    for &t in revealed {
        if deleted.binary_search(&t).is_ok() {
            continue;
        }
        let before = deleted.partition_point(|&d| d < t) as i32;
        result.insert(t - before);
    }
    result
}

/// The insert to select after deleting from `first_deleted` on.
pub fn selection_after_delete(song: &Song, revealed: &BTreeSet<i32>, first_deleted: i32, used_only: bool) -> i32 {
    let count = song.mixer.size() as i32;
    if count <= 0 {
        return 0;
    }
    let at = first_deleted.clamp(0, count - 1);
    if !used_only {
        return at;
    }
    let hidden = |t: i32| !revealed.contains(&t) && !song.insert_in_use(t);
    if !hidden(at) {
        return at;
    }
    for t in (0..at).rev() {
        if !hidden(t) {
            return t;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190nqTests.inc
    #[test]
    fn issues190nq_225_mixer_left_right_select_the_neighbour() {
        let none_hidden = |_: i32| false;
        assert_eq!(neighbour_track(10, 3, 1, none_hidden), 4);
        assert_eq!(neighbour_track(10, 3, -1, none_hidden), 2);
        assert_eq!(neighbour_track(10, 0, -1, none_hidden), 0);
        assert_eq!(neighbour_track(10, 9, 1, none_hidden), 9);
        assert_eq!(neighbour_track(10, 3, -2, none_hidden), 1);
        let hidden = |t: i32| t == 4 || t == 5 || t == 9;
        assert_eq!(neighbour_track(10, 3, 1, hidden), 6);
        assert_eq!(neighbour_track(10, 6, -1, hidden), 3);
        assert_eq!(neighbour_track(10, 8, 1, hidden), 8);
    }

    // tests/UsedOnly190amTests.inc
    #[test]
    fn extras190am_show_only_used_inserts_rule() {
        let mut song = Song::make_default();
        let count = song.mixer.size() as i32;
        assert!(count >= 16);
        let shown = |song: &Song, t: i32, keep: &BTreeSet<i32>| !hidden_unused_inserts(song, keep)[t as usize];
        assert_eq!(hidden_unused_inserts(&song, &BTreeSet::new()).len(), count as usize + 1);
        assert!(shown(&song, 0, &BTreeSet::new()) && shown(&song, count, &BTreeSet::new()));
        for t in 1..=5 {
            assert!(shown(&song, t, &BTreeSet::new()), "{t}");
        }
        for t in 6..count {
            assert!(!shown(&song, t, &BTreeSet::new()), "{t}");
        }
        let keep7: BTreeSet<i32> = [7].into();
        assert!(shown(&song, 7, &keep7) && !shown(&song, 8, &keep7));
        let keep78: BTreeSet<i32> = [7, 8].into();
        assert!(shown(&song, 8, &keep78));
        song.mixer[1].sends.push(lynx_core::song::mixer::MixerSend { target: 9, level: 1.0, ..Default::default() });
        assert!(shown(&song, 9, &BTreeSet::new()) && !shown(&song, 10, &BTreeSet::new()));
        song.mixer[10].input_channel = 0;
        assert!(shown(&song, 10, &BTreeSet::new()));
        assert!(!shown(&song, 11, &BTreeSet::new()));
        song.playlist_tracks.resize(1, Default::default());
        song.playlist_tracks[0].mixer_track = 11;
        assert!(shown(&song, 11, &BTreeSet::new()));
        song.channels[0].mixer_track = 13;
        assert!(shown(&song, 13, &BTreeSet::new()));
        assert!(!shown(&song, 14, &BTreeSet::new()) && !shown(&song, 15, &BTreeSet::new()));
        song.mixer[15].to_master = false;
        assert!(shown(&song, 15, &BTreeSet::new()));
        let before = song.mixer.size();
        let _ = hidden_unused_inserts(&song, &[3].into());
        assert_eq!(song.mixer.size(), before);
        let mut empty = Song::default();
        empty.mixer.clear();
        assert_eq!(hidden_unused_inserts(&empty, &[0, 4].into()), vec![false]);
    }

    #[test]
    fn delete_bookkeeping_shifts_the_kept_numbers() {
        let kept: BTreeSet<i32> = [3, 7, 9].into();
        assert_eq!(revealed_after_delete(&kept, &[2, 3, 8]), [5, 6].into());
    }

    // tests/Mixer221_190ngTests.inc
    #[test]
    fn mixer221_190ng_kept_inserts_follow_the_delete() {
        assert_eq!(revealed_after_delete(&[3, 19].into(), &[19]), [3].into());
        assert_eq!(revealed_after_delete(&[3, 19, 20].into(), &[19]), [3, 19].into());
        assert_eq!(revealed_after_delete(&[2, 5, 7, 9].into(), &[5, 3]), [2, 5, 7].into());
        assert_eq!(revealed_after_delete(&[4].into(), &[]), [4].into());
    }

    #[test]
    fn mixer221_190ng_selection_after_delete() {
        use lynx_core::song::ChannelDef;
        let mut song = Song::make_default();
        song.mixer = Song::default_mixer(20).into();
        song.channels.clear();
        for t in [8, 18] {
            song.channels.push(ChannelDef { mixer_track: t, ..Default::default() });
        }
        assert!(song.insert_in_use(18) && !song.insert_in_use(19));
        // FL (every insert shown): the same number
        assert_eq!(selection_after_delete(&song, &BTreeSet::new(), 19, false), 19);
        // only the used ones shown: the nearest shown one before it is 18
        assert_eq!(selection_after_delete(&song, &BTreeSet::new(), 19, true), 18);
        // kept (brought back with "+") under that number: it shows, so it is the one selected
        assert_eq!(selection_after_delete(&song, &[19].into(), 19, true), 19);
        // nothing shown before it: the Master
        assert_eq!(selection_after_delete(&song, &BTreeSet::new(), 5, true), 0);
        assert_eq!(selection_after_delete(&song, &BTreeSet::new(), 99, false), 20);
    }

    // tests/Tempo190tvTests.inc
    #[test]
    fn tempo190tv_history_rows_and_last_insert() {
        use lynx_core::song::mixer::MixerTrack;
        let mut s = Song::make_default();
        s.mixer = Song::default_mixer(16).into();
        assert_eq!(last_insert(&s), 16);
        let mut current = MixerTrack::default();
        current.current = true;
        s.mixer.push(current);
        let c = s.mixer.size() as i32 - 1;
        assert_eq!(current_track(&s), c);
        assert_eq!(last_insert(&s), c - 1);
        assert!(is_current_track(&s, c) && !is_current_track(&s, 0));
        s.mixer = Song::default_mixer(0).into();
        assert_eq!(last_insert(&s), 0);
    }

    // tests/Trim190jvTests.inc
    #[test]
    fn trim190jv_tracks_skips_master_duplicates_and_bad_numbers() {
        let mut s = Song::make_default();
        let count = s.mixer.size() as i32;
        assert_eq!(trim_tracks(&mut s, vec![0, count - 1, count - 1, 99, -1]), 1);
        assert_eq!(s.mixer.size() as i32, count - 1);
        assert_eq!(s.mixer[0].name, "Master");
        assert_eq!(trim_tracks(&mut s, Vec::new()), 0);
    }

    // tests/Mixer168hTests.inc
    #[test]
    fn mixer168h_default_insert_names_follow_the_position() {
        let mut song = Song::make_default();
        song.mixer.resize(17, Default::default());
        for t in 1..17 {
            song.mixer[t as usize].name = format!("Insert {t}");
        }
        song.mixer[3].name = "Drums".into();
        let mut selection = vec![16];
        for _ in 0..8 {
            assert!(move_tracks(&mut song, &mut selection, -1));
        }
        assert_eq!(selection, vec![8]);
        for t in 1..17 {
            assert_eq!(song.mixer[t as usize].name, if t == 3 { "Drums".to_string() } else { format!("Insert {t}") }, "{t}");
        }
        swap_tracks(&mut song, 3, 5);
        assert_eq!((song.mixer[5].name.as_str(), song.mixer[3].name.as_str()), ("Drums", "Insert 3"));
        assert!(delete_track(&mut song, 2));
        assert_eq!(song.mixer[2].name, "Insert 2");
        assert_eq!(song.mixer[4].name, "Drums");
        assert_eq!(song.mixer[16].name, "Insert 16");
        assert_eq!(song.mixer.size(), 17);
    }

    #[test]
    fn moving_stops_at_the_edges_and_skips_the_master() {
        let mut song = Song::make_default();
        let mut selection = vec![0, 1];
        assert!(!move_tracks(&mut song, &mut selection, -1));
        assert_eq!(selection, vec![1]);
        let count = song.mixer.size() as i32;
        let mut selection = vec![count - 1];
        assert!(!move_tracks(&mut song, &mut selection, 1));
        let mut selection = vec![0];
        assert!(!move_tracks(&mut song, &mut selection, 1)); // the Master never moves
        assert!(selection.is_empty());
    }

    #[test]
    fn links_follow_a_move_and_a_delete() {
        let mut song = Song::make_default();
        song.mixer[9].name = "Keys".into();
        song.playlist_tracks.resize(3, Default::default());
        song.playlist_tracks[2].mixer_track = 9;
        song.playlist_tracks[2].mode = lynx_core::song::links::PlaylistTrackMode::Audio;
        assert!(delete_track(&mut song, 3));
        assert_eq!(song.playlist_tracks[2].mixer_track, 8);
        assert_eq!(song.mixer[8].name, "Keys");
        let mut sel = vec![8];
        assert!(move_tracks(&mut song, &mut sel, 1));
        assert_eq!(song.playlist_tracks[2].mixer_track, 9);
        assert_eq!(song.mixer[9].name, "Keys");
        assert_eq!(delete_tracks(&mut song, &[9], LinkedPlaylistTracks::Unlink), 1);
        assert_eq!(song.playlist_tracks[2].mode, lynx_core::song::links::PlaylistTrackMode::Unassigned);
        assert_eq!(song.playlist_tracks[2].mixer_track, -1);
    }

    #[test]
    fn trimming_removes_unused_tracks_and_shrinks_the_mixer() {
        let mut song = Song::make_default();
        song.channels[0].mixer_track = 1;
        song.channels[1].mixer_track = 0;
        let count = song.mixer.size() as i32;
        let unused = unused_tracks(&song, TrimUnused::UnlinkedOnly);
        assert!(unused.contains(&(count - 1)));
        assert!(!unused.contains(&1));
        let removed = trim_unused_tracks(&mut song, TrimUnused::UnlinkedOnly);
        assert!(removed > 0);
        assert_eq!(song.mixer.size() as i32, count - removed);
        assert_eq!(song.channels[0].mixer_track, 1);
        assert!(unused_tracks(&song, TrimUnused::UnlinkedOnly).is_empty());
        assert_eq!(trim_unused_tracks(&mut song, TrimUnused::UnlinkedOnly), 0);
    }

    #[test]
    fn non_empty_counts_effects_and_own_names() {
        let mut song = Song::make_default();
        let t = song.mixer.size() as i32 - 1;
        assert!(!insert_non_empty(&song, t));
        song.mixer[t as usize].name = format!("Insert {t}");
        assert!(!insert_non_empty(&song, t));
        song.mixer[t as usize].name = "Bus".into();
        assert!(insert_non_empty(&song, t));
        song.mixer[t as usize].name.clear();
        song.mixer[t as usize].effects.push(Default::default());
        assert!(insert_non_empty(&song, t));
        assert!(insert_linked(&song, 0));
    }
}
