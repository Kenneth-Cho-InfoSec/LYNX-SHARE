//! Mixer workflow operations: the fader law and the VCA faders. Port of the VCA section of
//! `core/MixerOps.{h,cpp}` (round 177a slice 3; LYNX's addition, FL Studio has none).
//!
//! `faderGain` / `faderPosition` are `Song.h`'s FL mixer fader curve (docs/analise/REA_rodada2.md
//! §2.2); lynx-core does not carry them yet, so they live here.

use lynx_core::cowvector::CowVector;
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::{
    voltage, AutomationTargetKind, ChannelDef, EffectKind, EffectSlot, InstrumentKind, MixerTrack, PatchWireKind,
    Song, Vca, MAX_MIXER_TRACKS, PATCH_TO_HOST, UNITY_FADER,
};

// Gain at the top of the fader: +5.6 dB.
pub const MAX_FADER_GAIN: f32 = 1.9031;

// FL mixer fader curve: g = (11^v - 1) / 10 with v = position * 1.25 (0 dB at 0.8; +5.6 dB at max).
pub fn fader_gain(position: f32) -> f32 {
    let v = position.clamp(0.0, 1.0) * 1.25;
    (11.0f32.powf(v) - 1.0) / 10.0
}

// Its inverse: the fader position (0..1) that gives `gain` (0 for gain <= 0, 1 for max and above).
pub fn fader_position(gain: f32) -> f32 {
    if !(gain > 0.0) {
        return 0.0;
    }
    ((10.0 * gain as f64 + 1.0).ln() / 11.0f64.ln() / 1.25) as f32
}

// The VCAs that act on `track`: those it is a member of and their parents, each once.
pub fn vcas_of(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let n = song.vcas.len() as i32;
    for v in 0..n {
        if song.vcas[v as usize].members.binary_search(&track).is_ok() {
            let mut p = v;
            let mut guard = 0;
            while p >= 0 && p < n && guard <= n {
                // (a cycle stops)
                if !out.contains(&p) {
                    out.push(p);
                }
                p = song.vcas[p as usize].parent;
                guard += 1;
            }
        }
    }
    out
}

// The VCAs' linear gain on `track` (1 when it is in none), from their fader positions.
pub fn vca_gain(song: &Song, track: i32) -> f32 {
    if song.vcas.is_empty() {
        return 1.0;
    }
    let mut g = 1.0;
    for v in vcas_of(song, track) {
        g *= fader_gain(song.vcas[v as usize].level);
    }
    g
}

// True when a VCA acting on `track` is muted.
pub fn vca_muted(song: &Song, track: i32) -> bool {
    if song.vcas.is_empty() {
        return false;
    }
    vcas_of(song, track).iter().any(|&v| song.vcas[v as usize].muted)
}

// Adds / removes inserts to / from VCA `vca`. Returns how many changed.
pub fn assign_to_vca(song: &mut Song, tracks: &[i32], vca: i32) -> i32 {
    if vca < 0 || vca as usize >= song.vcas.len() {
        return 0;
    }
    let mixer_len = song.mixer.size() as i32;
    let members = &mut song.vcas[vca as usize].members;
    let mut changed = 0;
    for &t in tracks {
        if t > 0 && t < mixer_len && members.binary_search(&t).is_err() {
            let at = members.partition_point(|&m| m < t);
            members.insert(at, t);
            changed += 1;
        }
    }
    changed
}

pub fn remove_from_vca(song: &mut Song, tracks: &[i32], vca: i32) -> i32 {
    if vca < 0 || vca as usize >= song.vcas.len() {
        return 0;
    }
    let members = &mut song.vcas[vca as usize].members;
    let before = members.len();
    members.retain(|m| !tracks.contains(m));
    (before - members.len()) as i32
}

// "New VCA from selected": a VCA (at unity) whose members are the selected inserts. Returns its
// index (-1: none).
pub fn create_vca(song: &mut Song, tracks: &[i32], name: &str) -> i32 {
    let mut vca = Vca::default();
    vca.name = if name.is_empty() { format!("VCA {}", song.vcas.len() + 1) } else { name.to_string() };
    song.vcas.push(vca);
    let index = song.vcas.len() as i32 - 1;
    assign_to_vca(song, tracks, index);
    index
}

// Deletes VCA `vca`: its members keep their faders; its children lose their parent; its automation
// loses its target.
pub fn delete_vca(song: &mut Song, vca: i32) -> bool {
    if vca < 0 || vca as usize >= song.vcas.len() {
        return false;
    }
    song.vcas.remove(vca as usize);
    for v in &mut song.vcas {
        v.parent = if v.parent == vca {
            -1
        } else if v.parent > vca {
            v.parent - 1
        } else {
            v.parent
        };
    }
    song.for_each_target(|t| {
        if t.kind != AutomationTargetKind::VcaLevel {
            return;
        }
        if t.index == vca {
            *t = Default::default();
        } else if t.index > vca {
            t.index -= 1;
        }
    });
    song.remove_dead_midi_links();
    true
}

// The inserts VCA `vca` reaches (directly or through a child VCA).
pub fn vca_reach(song: &Song, vca: i32) -> Vec<i32> {
    let mut out = Vec::new();
    for t in 1..song.mixer.size() as i32 {
        if vcas_of(song, t).contains(&vca) {
            out.push(t);
        }
    }
    out
}

// "Merge VCA into members": each member's fader (and its volume automation) takes the VCA's gain,
// then the VCA goes back to unity. Returns false when there was nothing to merge.
pub fn merge_vca_into_members(song: &mut Song, vca: i32) -> bool {
    if vca < 0 || vca as usize >= song.vcas.len() {
        return false;
    }
    let gain = fader_gain(song.vcas[vca as usize].level);
    if gain == 1.0 {
        return false;
    }
    let scaled = |position: f32| fader_position(fader_gain(position) * gain).clamp(0.0, 1.0);
    for t in vca_reach(song, vca) {
        let volume = song.mixer[t as usize].volume;
        song.mixer.edit()[t as usize].volume = scaled(volume);
        for a in song.automations.edit() {
            if a.target.kind == AutomationTargetKind::MixerVolume && a.target.index == t {
                for p in a.points.edit() {
                    p.value = scaled(p.value);
                }
            }
        }
    }
    song.vcas[vca as usize].level = UNITY_FADER;
    true
}

// --- Insert renumbering ------------------------------------------------------------------

// Every reference to an insert in `song` through `map` (old insert -> new number; -1 = gone), so a
// move, an insert or a delete never re-wires anything: channels, Playlist tracks, sends,
// side-chains, slot sends, Patcher outputs, Voltage Controller outputs, automation, links and mix
// snapshots.
//
// Boundaries: the FL-origin state rewrite (`flpexport::fingerprint`, `patchOriginTracks`) is not
// ported (the origin model lives with the formats crate), nor the Transporter's send parameter
// (its index is in the dsp crate).
pub fn remap_track_references<F: Fn(i32) -> i32>(song: &mut Song, map: F) {
    let map = &map;
    for i in 0..song.channels.size() {
        let c = &mut song.channels.edit()[i];
        if c.instrument == InstrumentKind::Patcher {
            let base = c.mixer_track;
            remap_patcher_outputs(c, base, map);
        }
        c.mixer_track = map(c.mixer_track).max(0);
        if c.freeze.insert > 0 {
            // a track freeze follows its insert; deleted, it plays live (-1)
            let m = map(c.freeze.insert);
            c.freeze.insert = if m > 0 { m } else { -1 };
        }
        if c.instrument == InstrumentKind::Voltage {
            if let Some(mut vs) = voltage::parse(c.plugin_state.vec()) {
                let mut changed = false;
                for t in &mut vs.tracks {
                    if *t > 0 {
                        let to = map(*t).max(0);
                        changed = changed || to != *t;
                        *t = to;
                    }
                }
                if changed {
                    c.plugin_state = CowVector::from_vec(voltage::write(&vs));
                }
            }
        }
    }
    for vca in &mut song.vcas {
        // VCA members
        for m in &mut vca.members {
            *m = map(*m);
        }
        vca.members.retain(|&m| m > 0);
        vca.members.sort_unstable();
    }
    for pt in &mut song.playlist_tracks {
        if pt.mixer_track > 0 {
            pt.mixer_track = map(pt.mixer_track);
            if pt.mixer_track < 0 && pt.mode == PlaylistTrackMode::Audio {
                pt.mode = PlaylistTrackMode::Unassigned; // its insert deleted: the link goes
            }
        }
    }

    let mut fix = |slot: &mut EffectSlot| {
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
        if slot.kind == EffectKind::FruitySend {
            remap_track_param(&mut slot.params[3], map);
        }
    };
    for track in song.mixer.edit() {
        for send in &mut track.sends {
            send.target = map(send.target);
        }
        track.sends.retain(|s| s.target > 0);
        for slot in track.effects.edit() {
            for_each_slot(slot, &mut fix);
        }
    }
    for pt in &mut song.playlist_tracks {
        // the device chains kept by track versions that are not active
        for v in &mut pt.versions {
            for slot in &mut v.chain {
                for_each_slot(slot, &mut fix);
            }
        }
    }

    song.for_each_target(|t| {
        if !is_track_target(t.kind) {
            return;
        }
        t.index = map(t.index);
        if t.kind == AutomationTargetKind::MixerSend && t.slot > 0 {
            // the route's destination
            t.slot = map(t.slot);
        }
        if t.index < 0 || t.slot < 0 {
            *t = Default::default(); // its insert deleted: no target
        }
    });
    song.remove_dead_midi_links();

    for automation in song.automations.edit() {
        if automation.source.track > 0 {
            automation.source.track = map(automation.source.track); // -1 = no longer live
        }
    }

    remap_mix_snapshots(song, map);
}

fn remap_mix_snapshots<F: Fn(i32) -> i32>(song: &mut Song, map: &F) {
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

fn is_track_target(k: AutomationTargetKind) -> bool {
    matches!(
        k,
        AutomationTargetKind::MixerVolume
            | AutomationTargetKind::MixerPan
            | AutomationTargetKind::EffectParam
            | AutomationTargetKind::EffectMix
            | AutomationTargetKind::MixerSend
    )
}

// A "send to insert" parameter stored as insert / (MAX_MIXER_TRACKS - 1) (0 = none).
fn remap_track_param<F: Fn(i32) -> i32>(value: &mut f32, map: &F) {
    let track = ((*value).clamp(0.0, 1.0) as f64 * (MAX_MIXER_TRACKS - 1) as f64).round() as i32;
    if track <= 0 {
        return;
    }
    let to = map(track);
    *value = if to > 0 { to as f32 / (MAX_MIXER_TRACKS - 1) as f32 } else { 0.0 };
}

// The extra outputs of a generator Patcher (an insert, or -1 = "the k-th insert after the channel's
// own"). A chosen insert follows its track; a relative output that would land on another insert
// after the move is pinned to the one it fed.
fn remap_patcher_outputs<F: Fn(i32) -> i32>(channel: &mut ChannelDef, base: i32, map: &F) {
    let doc = &mut channel.patcher;
    let mut outputs = doc.output_tracks.len() as i32;
    for w in &doc.wires {
        if w.kind == PatchWireKind::Audio && w.to == PATCH_TO_HOST {
            outputs = outputs.max(w.to_port);
        }
    }
    let new_base = map(base).max(0);
    for k in 1..=outputs {
        if (k as usize) <= doc.output_tracks.len() && doc.output_tracks[k as usize - 1] >= 0 {
            let t = &mut doc.output_tracks[k as usize - 1];
            if *t > 0 {
                *t = map(*t).max(0); // (its insert deleted: the Master, as a channel's)
            }
            continue;
        }
        let now = map((base + k).min(MAX_MIXER_TRACKS - 1)).max(0);
        if now == (new_base + k).min(MAX_MIXER_TRACKS - 1) {
            continue;
        }
        if doc.output_tracks.len() < k as usize {
            doc.output_tracks.resize(k as usize, -1);
        }
        doc.output_tracks[k as usize - 1] = now;
    }
}

// Every effect slot, also inside containers and Patchers.
fn for_each_slot<F: FnMut(&mut EffectSlot)>(slot: &mut EffectSlot, f: &mut F) {
    f(slot);
    for branch in &mut slot.branches {
        for child in &mut branch.chain {
            for_each_slot(child, f);
        }
    }
    for node in slot.patcher.nodes.edit() {
        if !node.generator {
            for_each_slot(&mut node.effect, f);
        }
    }
}

fn is_insert(song: &Song, t: i32) -> bool {
    t > 0 && (t as usize) < song.mixer.size()
}

// Default names follow their insert's number (after an insert or a delete moved them).
fn renumber_default_names(song: &mut Song, from: i32, delta: i32) {
    for t in from.max(1)..song.mixer.size() as i32 {
        let old = t - delta;
        if old >= 1 && song.mixer[t as usize].name == format!("Insert {old}") {
            song.mixer.edit()[t as usize].name = format!("Insert {t}");
        }
    }
}

// Swaps inserts a and b (both >= 1): everything that refers to them by number follows.
pub fn swap_tracks(song: &mut Song, a: i32, b: i32) {
    if a == b || !is_insert(song, a) || !is_insert(song, b) {
        return;
    }
    song.mixer.edit().swap(a as usize, b as usize);
    // a default name follows the position, as in FL
    for (now, was) in [(a, b), (b, a)] {
        if song.mixer[now as usize].name == format!("Insert {was}") {
            song.mixer.edit()[now as usize].name = format!("Insert {now}");
        }
    }
    remap_track_references(song, |t| if t == a { b } else if t == b { a } else { t });
}

// Moves the selected inserts left (delta < 0) or right by one place as a block; the Master never
// moves. `selection` is updated. Returns false when nothing moved.
pub fn move_tracks(song: &mut Song, selection: &mut Vec<i32>, delta: i32) -> bool {
    let count = song.mixer.size() as i32;
    selection.sort_unstable();
    selection.dedup();
    selection.retain(|&t| t > 0 && t < count);
    if selection.is_empty()
        || delta == 0
        || (delta < 0 && selection[0] == 1)
        || (delta > 0 && selection[selection.len() - 1] == count - 1)
    {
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

// Inserts `count` blank inserts at `at` (1..size): the inserts from `at` on move right, everything
// that refers to them follows, and default names follow their new number.
pub fn insert_tracks(song: &mut Song, at: i32, count: i32) -> i32 {
    let tracks = song.mixer.size() as i32;
    let count = count.min(MAX_MIXER_TRACKS - tracks);
    if at < 1 || at > tracks || count <= 0 {
        return 0;
    }
    remap_track_references(song, |t| if t >= at { t + count } else { t });
    let added: Vec<MixerTrack> = (0..count)
        .map(|i| MixerTrack { name: format!("Insert {}", at + i), ..Default::default() })
        .collect();
    song.mixer.edit().splice(at as usize..at as usize, added);
    renumber_default_names(song, at + count, count);
    count
}

pub fn insert_track(song: &mut Song, at: i32) -> bool {
    insert_tracks(song, at, 1) == 1
}

// The name an automation clip gets when the mixer track it controlled is deleted (once).
pub fn target_deleted_name(name: &str) -> String {
    const MARK: &str = " (target deleted)";
    if name.ends_with(MARK) { name.to_string() } else { format!("{name}{MARK}") }
}

// Deletes insert `t` (FL's "Delete"): the following inserts move one place left and a blank insert
// takes the last place, so the count stays. False for the Master or out of range.
pub fn delete_track(song: &mut Song, t: i32) -> bool {
    let count = song.mixer.size() as i32;
    if t < 1 || t >= count {
        return false;
    }
    // an automation clip whose target goes with the insert keeps its points but controls nothing:
    // its name says so, instead of still naming the deleted track
    let targeted: Vec<usize> =
        (0..song.automations.size()).filter(|&a| song.automations[a].target.kind != AutomationTargetKind::None).collect();

    // one shift of every reference: the deleted insert's links go, the following inserts move one
    // place left and a blank insert takes the last place (the count stays)
    remap_track_references(song, |x| if x == t { -1 } else if x > t { x - 1 } else { x });
    for a in targeted {
        if song.automations[a].target.kind == AutomationTargetKind::None {
            let name = target_deleted_name(&song.automations[a].name);
            song.automations.edit()[a].name = name;
        }
    }
    song.mixer.erase(t as usize);
    song.mixer.push(MixerTrack::default());
    renumber_default_names(song, t, -1);
    song.mixer.edit()[(count - 1) as usize].name = format!("Insert {}", count - 1);
    true
}

/// Routes `channels` to insert `track` (all of them), or, with `starting_here`, to consecutive
/// inserts from `track` on (adding inserts as needed, up to `MAX_MIXER_TRACKS`), each insert taking
/// its channel's name and colour. Returns each channel's insert (0 for a bad channel).
/// (C++ `linkChannels`)
pub fn link_channels(song: &mut Song, channels: &[i32], track: i32, starting_here: bool) -> Vec<i32> {
    let mut result = Vec::new();
    if song.mixer.is_empty() {
        song.mixer = CowVector::from_vec(Song::default_mixer(0));
    }
    let track = track.clamp(0, song.mixer.size() as i32 - 1);
    let mut next = track;
    for &channel in channels {
        if channel < 0 || channel >= song.channels.size() as i32 {
            result.push(0);
            continue;
        }
        while next >= song.mixer.size() as i32 && song.mixer.size() < MAX_MIXER_TRACKS as usize {
            let mut added = MixerTrack::default();
            added.name = format!("Insert {}", song.mixer.size() - 1);
            song.mixer.push(added);
        }
        let target = next.min(song.mixer.size() as i32 - 1);
        song.channels.edit()[channel as usize].mixer_track = target;
        result.push(target);
        if starting_here && track > 0 {
            // FL (issue #357, live check 190te): each insert of the row takes its channel's name and colour
            let (name, colour) = {
                let c = &song.channels[channel as usize];
                (c.name.clone(), c.colour)
            };
            let insert = &mut song.mixer.edit()[target as usize];
            insert.name = name;
            insert.colour = colour;
            next += 1;
        }
    }
    result
}

/// Removes the unused inserts at the end of the mixer, keeping at least `keep` inserts (round 163).
/// (`Song::insertInUse` decides; `delete_track` moves every reference.) (C++ `removeUnusedTrailingInserts`)
pub fn remove_unused_trailing_inserts(song: &mut Song, keep: i32) -> i32 {
    let mut removed = 0;
    while song.mixer.size() as i32 - 1 > keep.max(0) && !song.insert_in_use(song.mixer.size() as i32 - 1) {
        if !delete_track(song, song.mixer.size() as i32 - 1) {
            break;
        }
        song.mixer.pop();
        removed += 1;
    }
    removed
}

// FL's colour blend for a gradient selection: step k of n between two 0xAARRGGBB colours (FL
// blends each component with an arithmetic shift of (b - a) * 16 * amount).
pub fn gradient_colour_step(from: u32, to: u32, k: i32, n: i32) -> u32 {
    if n < 2 {
        return from;
    }
    let amount = (k << 8) / (n - 1); // FL: shl 8, idiv
    let mut out = 0xff000000u32;
    for shift in (0..=16).step_by(8) {
        let a = ((from >> shift) & 0xff) as i32;
        let b = ((to >> shift) & 0xff) as i32;
        let c = a + (((b - a) * 16 * (amount * 16)) >> 16);
        out |= (c.clamp(0, 255) as u32) << shift;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{Automation, AutomationPoint, AutomationTarget, AutomationTargetKind};

    // tests/Mixer177a3Tests.inc: mixer177a3_vca_gains_add_in_db_nest_and_follow_moves
    // (the swapTracks / deleteTrack lines are left out: those MixerOps operations are not ported).
    #[test]
    fn mixer177a3_vca_gains_add_in_db_nest_and_follow_moves() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(8));
        let db = |gain: f32| 20.0 * (gain as f64).log10();
        let position = |db_value: f64| fader_position((10.0f64).powf(db_value / 20.0) as f32);

        assert_eq!(vca_gain(&song, 2), 1.0);
        assert!(!vca_muted(&song, 2)); // no VCA: nothing

        let drums = create_vca(&mut song, &[3, 2, 2, 0], "Drums"); // (the Master and duplicates are left out)
        assert_eq!(drums, 0);
        assert_eq!(song.vcas[0].name, "Drums");
        assert_eq!(song.vcas[0].members, vec![2, 3]);
        assert!((vca_gain(&song, 2) - 1.0).abs() < 1e-6); // a new VCA is at unity

        song.vcas[0].level = position(-6.0);
        assert!((db(vca_gain(&song, 2)) + 6.0).abs() < 0.01);
        assert_eq!(vca_gain(&song, 4), 1.0);

        // a second VCA on insert 3 and a parent VCA over the drums: the dB add up
        let all = create_vca(&mut song, &[3, 4], "All");
        song.vcas[all as usize].level = position(3.0);
        let master = create_vca(&mut song, &[], "Master VCA");
        song.vcas[0].parent = master;
        song.vcas[master as usize].level = position(-2.0);
        assert!((db(vca_gain(&song, 2)) - (-6.0 - 2.0)).abs() < 0.02);
        assert!((db(vca_gain(&song, 3)) - (-6.0 + 3.0 - 2.0)).abs() < 0.02);
        assert!((db(vca_gain(&song, 4)) - 3.0).abs() < 0.02);
        assert_eq!(vca_reach(&song, master), vec![2, 3]);

        // mute: through the parent too
        song.vcas[master as usize].muted = true;
        assert!(vca_muted(&song, 2) && vca_muted(&song, 3) && !vca_muted(&song, 4));
        song.vcas[master as usize].muted = false;

        // a parent cycle does not hang
        song.vcas[master as usize].parent = 0;
        assert_eq!(vcas_of(&song, 2).len(), 2);
        song.vcas[master as usize].parent = -1;

        // members follow moves; a deleted insert leaves the VCA
        swap_tracks(&mut song, 2, 6);
        assert_eq!(song.vcas[0].members, vec![3, 6]);
        assert!(delete_track(&mut song, 3));
        assert_eq!(song.vcas[0].members, vec![5]);
        assert_eq!(song.vcas[all as usize].members, vec![3]);

        // assign / remove
        assert_eq!(assign_to_vca(&mut song, &[1, 5], 0), 1);
        assert_eq!(song.vcas[0].members, vec![1, 5]);
        assert_eq!(remove_from_vca(&mut song, &[5, 7], 0), 1);
        assert_eq!(song.vcas[0].members, vec![1]);
    }

    // tests/Mixer168hTests.inc: a default name follows its insert, a user's name stays with it
    #[test]
    fn mixer168h_names_follow_inserts() {
        let mut song = Song::make_default();
        song.mixer.resize(17, MixerTrack::default());
        for t in 1..17 {
            song.mixer.edit()[t].name = format!("Insert {t}");
        }
        song.mixer.edit()[3].name = "Drums".into();

        let mut selection = vec![16];
        for _ in 0..8 {
            assert!(move_tracks(&mut song, &mut selection, -1));
        }
        assert_eq!(selection, vec![8]);
        for t in 1..17 {
            let want = if t == 3 { "Drums".to_string() } else { format!("Insert {t}") };
            assert_eq!(song.mixer[t].name, want);
        }

        swap_tracks(&mut song, 3, 5); // a named track keeps its name, the default one takes its new number
        assert_eq!(song.mixer[5].name, "Drums");
        assert_eq!(song.mixer[3].name, "Insert 3");

        assert!(delete_track(&mut song, 2)); // the tracks after it move left: still "Insert <number>"
        assert_eq!(song.mixer[2].name, "Insert 2");
        assert_eq!(song.mixer[4].name, "Drums");
        assert_eq!(song.mixer[16].name, "Insert 16");
    }

    // tests/UiFl115Tests.inc: inserting / deleting one insert moves every reference
    #[test]
    fn uifl115_insert_and_delete_move_references() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(4)); // Master + Insert 1..4
        song.mixer.edit()[2].name = "bass".into();
        song.channels.resize(2, ChannelDef::default());
        song.channels.edit()[0].mixer_track = 2;
        song.channels.edit()[1].mixer_track = 3;
        song.set_route(2, 4, true, 0.5);
        let comp = EffectSlot { kind: EffectKind::Compressor, sidechain: 2, ..Default::default() };
        song.mixer.edit()[4].effects = CowVector::from_vec(vec![comp]);

        assert!(insert_track(&mut song, 2));
        assert_eq!(song.mixer.size(), 6);
        assert_eq!(song.mixer[2].name, "Insert 2");
        assert_eq!(song.mixer[3].name, "bass");
        assert_eq!(song.mixer[4].name, "Insert 4"); // old Insert 3 renumbered
        assert_eq!(song.mixer[1].name, "Insert 1");
        assert_eq!(song.mixer[5].name, "Insert 5");
        assert_eq!(song.channels[0].mixer_track, 3);
        assert_eq!(song.channels[1].mixer_track, 4);
        assert!(song.routes(3, 5));
        assert_eq!(song.mixer[5].effects[0].sidechain, 3);
        assert!(!insert_track(&mut song, 0));
        assert!(!insert_track(&mut song, 7));

        assert!(delete_track(&mut song, 3)); // "bass" goes, a blank takes the end
        assert_eq!(song.mixer.size(), 6);
        assert_eq!(song.channels[0].mixer_track, 0);
        assert_eq!(song.channels[1].mixer_track, 3);
        assert_eq!(song.mixer[3].name, "Insert 3");
        assert_eq!(song.mixer[5].name, "Insert 5");
        assert!(song.mixer[5].effects.is_empty());
        assert_eq!(song.mixer[4].effects.size(), 1);
        assert_eq!(song.mixer[4].effects[0].sidechain, -1); // (round 177a: none, not the Master)
        assert!(!delete_track(&mut song, 0));
        assert!(!delete_track(&mut song, 6));
    }

    // tests/Mixer177a3Tests.inc: mixer177a3_merge_and_delete_vca
    #[test]
    fn mixer177a3_merge_and_delete_vca() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(6));
        let v = create_vca(&mut song, &[2, 3], "Bus");
        song.vcas[0].level = fader_position(0.5); // -6 dB
        song.mixer.edit()[3].volume = fader_position(0.5);
        let mut a = Automation::default();
        a.target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, ..Default::default() };
        a.points = CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value: UNITY_FADER, ..Default::default() },
            AutomationPoint { tick: 96, value: fader_position(0.25), ..Default::default() },
        ]);
        let mut level = Automation::default();
        level.target = AutomationTarget { kind: AutomationTargetKind::VcaLevel, index: 0, ..Default::default() };
        song.automations = CowVector::from_vec(vec![a, level]);

        let before2 = fader_gain(song.mixer[2].volume) * vca_gain(&song, 2);
        let before3 = fader_gain(song.mixer[3].volume) * vca_gain(&song, 3);
        assert!(merge_vca_into_members(&mut song, v));
        assert_eq!(song.vcas[0].level, UNITY_FADER);
        assert_eq!(vca_gain(&song, 2), 1.0);
        assert!((fader_gain(song.mixer[2].volume) - before2).abs() < 1e-4);
        assert!((fader_gain(song.mixer[3].volume) - before3).abs() < 1e-4);
        assert!((fader_gain(song.automations[0].points[0].value) - 0.5).abs() < 1e-4);
        assert!((fader_gain(song.automations[0].points[1].value) - 0.125).abs() < 1e-4);
        assert!(!merge_vca_into_members(&mut song, v)); // at unity: nothing to merge

        // the VCA level is an automation target with a value
        song.vcas[0].level = 0.3;
        let target = song.automations[1].target;
        assert_eq!(song.target_value(&target), 0.3);
        assert!(song.set_target_value(&target, 0.6));
        assert_eq!(song.vcas[0].level, 0.6);

        // deleting: children lose their parent, automation its target
        create_vca(&mut song, &[4], "");
        assert_eq!(song.vcas[1].name, "VCA 2");
        song.vcas[1].parent = 0;
        assert!(delete_vca(&mut song, 0));
        assert_eq!(song.vcas.len(), 1);
        assert_eq!(song.vcas[0].parent, -1);
        assert_eq!(song.automations[1].target.kind, AutomationTargetKind::None);
    }

    // tests/WorkflowP2Tests.inc: p2_mixer_link_route_sidechain (the link half) and
    // tests/Latency356teTests.inc: linkChannels names / colours / the Master
    #[test]
    fn link_channels_routes_and_names_the_inserts() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(3));
        song.channels.resize(3, ChannelDef::default());
        let inserts = link_channels(&mut song, &[0, 1, 2], 2, true);
        assert_eq!(inserts, vec![2, 3, 4]);
        assert_eq!(song.mixer.size(), 5); // one insert added
        let inserts = link_channels(&mut song, &[0, 2], 1, false);
        assert_eq!(inserts, vec![1, 1]);
        assert_eq!(song.channels[0].mixer_track, 1);
        assert_eq!(song.channels[2].mixer_track, 1);

        // starting here: each insert takes its channel's name and colour
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(4));
        song.channels.resize(3, ChannelDef::default());
        song.channels.edit()[0].name = "Kick".into();
        song.channels.edit()[1].name = "Clap".into();
        song.channels.edit()[2].name = "Hat".into();
        song.channels.edit()[1].colour = 0xff336699;
        song.channels.edit()[2].colour = 0xff996633;
        let inserts = link_channels(&mut song, &[1, 2], 3, true);
        assert_eq!(inserts, vec![3, 4]);
        assert_eq!(song.mixer.size(), 5);
        assert_eq!(song.mixer[3].name, "Clap");
        assert_eq!(song.mixer[4].name, "Hat");
        assert_eq!(song.mixer[3].colour, 0xff336699);
        assert_eq!(song.mixer[4].colour, 0xff996633);
        let (before_name, before_colour) = (song.mixer[1].name.clone(), song.mixer[1].colour);
        link_channels(&mut song, &[0, 2], 1, false);
        assert_eq!(song.channels[0].mixer_track, 1);
        assert_eq!(song.channels[2].mixer_track, 1);
        assert_eq!(song.mixer[1].name, before_name);
        assert_eq!(song.mixer[1].colour, before_colour);
        // from the Master: everything to the Master, nothing renamed
        link_channels(&mut song, &[1], 0, true);
        assert_eq!(song.channels[1].mixer_track, 0);
        assert_eq!(song.mixer[0].name, Song::default_mixer(1)[0].name);
    }

    // tests/Workflow163Tests.inc: workflow163_unused_inserts
    #[test]
    fn workflow163_unused_inserts() {
        let mut song = Song::make_default(); // channels on inserts 1..5
        assert!(song.insert_in_use(0) && song.insert_in_use(1) && song.insert_in_use(5) && !song.insert_in_use(6));
        song.mixer.edit()[8].volume = 0.5; // a fader moved by hand
        song.mixer.edit()[9].colour = 0xFF112233;
        let first = song.mixer[0].effects[0].clone();
        song.mixer.edit()[10].effects.push(first.clone());
        song.mixer.edit()[12].effects.push(first);
        song.mixer.edit()[12].effects.edit()[0].sidechain = 13; // a side-chain source is in use
        assert!(song.insert_in_use(8) && song.insert_in_use(9) && song.insert_in_use(10) && song.insert_in_use(13) && !song.insert_in_use(11));
        let mut a = Automation::default();
        a.target = AutomationTarget { kind: AutomationTargetKind::MixerPan, index: 14, ..Default::default() };
        song.automations.push(a);
        assert!(song.insert_in_use(14) && !song.insert_in_use(15));
        assert_eq!(song.next_free_insert(), 6);

        // removing the unused ones at the end: 15, 16 go; 14 (automated) stays
        assert_eq!(remove_unused_trailing_inserts(&mut song, 0), 2);
        assert_eq!(song.mixer.size(), 15);
        assert_eq!(remove_unused_trailing_inserts(&mut song, 0), 0);
        let mut empty = Song::make_default();
        empty.channels.clear();
        assert_eq!(remove_unused_trailing_inserts(&mut empty, 3), 13);
        assert_eq!(empty.mixer.size(), 4);
    }
}
