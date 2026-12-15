//! Mixer workflow operations: the fader law and the VCA faders. Port of the VCA section of
//! `core/MixerOps.{h,cpp}` (round 177a slice 3; LYNX's addition, FL Studio has none).
//!
//! `faderGain` / `faderPosition` are `Song.h`'s FL mixer fader curve (docs/analise/REA_rodada2.md
//! §2.2); lynx-core does not carry them yet, so they live here.

use std::collections::BTreeSet;

use lynx_core::cowvector::CowVector;
use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::{
    fruity_sends_of, slot_send_target, voltage, AutomationTargetKind, ChannelDef, EffectKind, EffectSlot,
    InstrumentKind, LostSend, MixerDock, MixerSend, MixerTrack, PatchWireKind, Song, Vca, AUDIO_CLIP_DECLICK_MODE,
    MAX_MIXER_TRACKS, MAX_SLOT_SENDS, PATCH_TO_HOST, UNITY_FADER,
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

// --- "Trim unused tracks" / "Show only used inserts" (rounds 190jv / 190am / 190ng / 190nq) ----------

// FL's Mixer menu \u{203a} "Trim unused tracks" asks which types to remove: unlinked tracks only, or unlinked and
// non-empty ones too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrimUnused {
    UnlinkedOnly,
    UnlinkedAndNonEmpty,
}

// "Show only used inserts": one flag per insert plus one for the '+' button (index `count`, never hidden).
// An insert is hidden only when it is not the Master, not in `keep`, and nothing uses it
// (`Song::insert_in_use`).
pub fn hidden_unused_inserts(song: &Song, keep: &BTreeSet<i32>) -> Vec<bool> {
    let tracks = song.mixer.size() as i32;
    let mut hidden = vec![false; (tracks + 1).max(0) as usize];
    for t in 1..tracks {
        hidden[t as usize] = !keep.contains(&t) && !song.insert_in_use(t);
    }
    hidden
}

// Issue #221: the kept (revealed) inserts after a delete — the deleted numbers go, the later ones move
// left as their inserts did (FL keeps the count).
pub fn revealed_after_delete(revealed: &BTreeSet<i32>, deleted: &[i32]) -> BTreeSet<i32> {
    let mut deleted: Vec<i32> = deleted.to_vec();
    deleted.sort_unstable();
    deleted.dedup();
    revealed
        .iter()
        .filter(|&t| !deleted.binary_search(&t).is_ok())
        .map(|&t| t - deleted.partition_point(|&d| d < t) as i32)
        .collect()
}

// The insert to select after deleting from `first_deleted` on: FL keeps the number (`used_only` off);
// with only the used inserts shown, that number when its insert shows (in use or kept), else the nearest
// shown one before it (the Master at worst).
pub fn selection_after_delete(song: &Song, revealed: &BTreeSet<i32>, first_deleted: i32, used_only: bool) -> i32 {
    let count = song.mixer.size() as i32;
    if count <= 0 {
        return 0;
    }
    let mut t = first_deleted.clamp(0, count - 1);
    if !used_only {
        return t;
    }
    while t > 0 {
        if revealed.contains(&t) || song.insert_in_use(t) {
            return t;
        }
        t -= 1;
    }
    0
}

// Issue #225: the track `delta` steps from `from` among `count` tracks (0 = Master), skipping the ones
// `hidden` says are not shown; it stays put at the ends.
pub fn neighbour_track<F: Fn(i32) -> bool>(count: i32, from: i32, delta: i32, hidden: F) -> i32 {
    if count <= 0 {
        return 0;
    }
    let mut at = if from < 0 { 0 } else if from >= count { count - 1 } else { from };
    let step = if delta < 0 { -1 } else { 1 };
    let mut left = delta.abs();
    while left > 0 {
        let mut next = at + step;
        while next >= 0 && next < count && hidden(next) {
            next += step;
        }
        if !(0..count).contains(&next) {
            break;
        }
        at = next;
        left -= 1;
    }
    at
}

// Every slot of a chain, also inside containers and Patchers (the read-only twin of `for_each_slot`).
fn any_slot<F: Fn(&EffectSlot) -> bool>(slot: &EffectSlot, f: &F) -> bool {
    if f(slot) {
        return true;
    }
    for branch in &slot.branches {
        for child in &branch.chain {
            if any_slot(child, f) {
                return true;
            }
        }
    }
    for node in slot.patcher.nodes.iter() {
        if !node.generator && any_slot(&node.effect, f) {
            return true;
        }
    }
    false
}

// SoundFont's send-track parameters (SoundFont.h `sf::pReverbTrack` / `pChorusTrack`, in `model_params`).
const SF_REVERB_TRACK: usize = 5;
const SF_CHORUS_TRACK: usize = 9;

// LYNX's stand-in for FL's plugin "side routing": a plugin of another insert or a channel points at
// insert `t` (a sidechain source, a slot send, a Patcher output track, a hosted plugin's routed output,
// a SoundFont reverb / chorus track, a Voltage Controller output, a Patcher channel's "To LYNX" output).
fn side_routed_to(song: &Song, t: i32) -> bool {
    let points_at = |slot: &EffectSlot| {
        slot.sidechain == t
            || slot.sidechain2 == t
            || (0..MAX_SLOT_SENDS).any(|o| slot_send_target(slot, o) == t)
            || slot.patcher.output_tracks.contains(&t)
    };
    for x in 1..song.mixer.size() as i32 {
        if x == t {
            continue;
        }
        for i in 0..song.mixer[x as usize].effects.size() {
            if any_slot(&song.mixer[x as usize].effects[i], &points_at) {
                return true;
            }
        }
        if fruity_sends_of(song, x).iter().any(|tap| tap.target == t) {
            return true;
        }
    }
    for ci in 0..song.channels.size() {
        let c = &song.channels[ci];
        if c.instrument == InstrumentKind::Soundfont {
            for p in [SF_REVERB_TRACK, SF_CHORUS_TRACK] {
                if p < c.model_params.len() && c.model_params[p] > 0.5 && c.model_params[p].round() as i32 == t {
                    return true;
                }
            }
        }
        if c.instrument == InstrumentKind::Voltage {
            let state = c.plugin_state.vec();
            if let Some(vs) = voltage::parse(&state) {
                if vs.tracks.contains(&t) {
                    return true;
                }
            }
        }
        if c.instrument == InstrumentKind::Patcher {
            // its "To LYNX" outputs: an insert, or -1 = the k-th after its own
            let doc = &c.patcher;
            let mut outputs = doc.output_tracks.len() as i32;
            for w in &doc.wires {
                if w.kind == PatchWireKind::Audio && w.to == PATCH_TO_HOST {
                    outputs = outputs.max(w.to_port);
                }
            }
            for k in 1..=outputs {
                let set = if (k as usize) <= doc.output_tracks.len() { doc.output_tracks[k as usize - 1] } else { -1 };
                let resolved = if set >= 0 { set } else { (c.mixer_track.max(0) + k).min(MAX_MIXER_TRACKS - 1) };
                if resolved == t {
                    return true;
                }
            }
        }
    }
    false
}

// FL's "linked" test: a channel plays into it, a Playlist track is linked to it, a route goes from
// another insert into it or from it to another insert (a level-0 sidechain route too; the route to the
// Master does not count), or a plugin side-routes to it. The Master (or no such insert) is always linked.
pub fn insert_linked(song: &Song, t: i32) -> bool {
    if !is_insert(song, t) {
        return true;
    }
    for ci in 0..song.channels.size() {
        if song.channels[ci].mixer_track == t {
            return true;
        }
    }
    if song.playlist_tracks.iter().any(|p| p.mixer_track == t) {
        return true;
    }
    let count = song.mixer.size() as i32;
    if song.mixer[t as usize]
        .sends
        .iter()
        .any(|s| s.target > 0 && s.target != t && s.target < count)
    {
        return true;
    }
    for x in 1..count {
        if x != t && song.mixer[x as usize].sends.iter().any(|s| s.target == t) {
            return true;
        }
    }
    side_routed_to(song, t)
}

// An insert with an effect in a slot, or a name of its own (not the default "Insert n").
pub fn insert_non_empty(song: &Song, t: i32) -> bool {
    if !is_insert(song, t) {
        return false;
    }
    let m = &song.mixer[t as usize];
    !m.effects.is_empty() || (!m.name.is_empty() && m.name != format!("Insert {t}"))
}

// The inserts "Trim unused tracks" removes in `mode`, ascending (never the Master).
pub fn unused_tracks(song: &Song, mode: TrimUnused) -> Vec<i32> {
    let mut out = Vec::new();
    for t in 1..song.mixer.size() as i32 {
        if !insert_linked(song, t) && (mode == TrimUnused::UnlinkedAndNonEmpty || !insert_non_empty(song, t)) {
            out.push(t);
        }
    }
    out
}

// Removes `tracks` (from the right, so the numbers still to remove stay valid): the inserts above move
// down, every reference follows, and the mixer gets shorter by that many. Returns how many were removed.
pub fn trim_tracks(song: &mut Song, tracks: &[i32]) -> i32 {
    let mut tracks: Vec<i32> = tracks.to_vec();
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

// `unused_tracks` + `trim_tracks` in one call (what the menu item does after "Yes").
pub fn trim_unused_tracks(song: &mut Song, mode: TrimUnused) -> i32 {
    let tracks = unused_tracks(song, mode);
    trim_tracks(song, &tracks)
}

// --- FL's "Delete" on the selected mixer tracks (round 186c) ---------------------------------------

// What happens to the Playlist audio / instrument tracks linked to a deleted insert: FL asks "Delete
// tracks and channels" or "Unlink tracks and channels".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkedPlaylistTracks {
    Unlink,
    DeleteToo,
}

// Turns lost send `index` of `track` into a send to insert `to` at its level (an existing send to `to`
// takes the lost level). False when that route isn't possible (out of range, itself, or a cycle).
pub fn reconnect_lost_send(song: &mut Song, track: i32, index: i32, to: i32) -> bool {
    let count = song.mixer.size() as i32;
    if !is_insert(song, track)
        || index < 0
        || index >= song.mixer[track as usize].lost_sends.len() as i32
        || to < 1
        || to >= count
        || to == track
        || (!song.routes(track, to) && !song.can_route(track, to))
    {
        return false;
    }
    let lost = song.mixer.edit()[track as usize].lost_sends.remove(index as usize);
    let sends = &mut song.mixer.edit()[track as usize].sends;
    if let Some(s) = sends.iter_mut().find(|s| s.target == to) {
        s.level = lost.level;
    } else {
        sends.push(MixerSend { target: to, level: lost.level, ..Default::default() });
    }
    true
}

// Removes lost send `index` of `track` (all of them for -1).
pub fn remove_lost_sends(song: &mut Song, track: i32, index: i32) {
    if !is_insert(song, track) {
        return;
    }
    let lost = &mut song.mixer.edit()[track as usize].lost_sends;
    if index < 0 {
        lost.clear();
    } else if (index as usize) < lost.len() {
        lost.remove(index as usize);
    }
}

// The Playlist tracks linked to one of `tracks` (an audio track by its mixer track, an instrument
// track by its channel's mixer track).
pub fn playlist_tracks_linked_to(song: &Song, tracks: &[i32]) -> Vec<i32> {
    let mut result = Vec::new();
    for (i, pt) in song.playlist_tracks.iter().enumerate() {
        let insert = match pt.mode {
            PlaylistTrackMode::Audio => pt.mixer_track,
            PlaylistTrackMode::Instrument => {
                if pt.channel >= 0 && pt.channel < song.channels.size() as i32 {
                    song.channels[pt.channel as usize].mixer_track
                } else {
                    pt.mixer_track
                }
            }
            PlaylistTrackMode::Unassigned => -1,
        };
        if insert > 0 && tracks.contains(&insert) {
            result.push(i as i32);
        }
    }
    result
}

// FL 21 (fix 19603): the tracks that sent into `t` send to `t`'s destinations instead (at their
// send's level; a level-0 sidechain link carries no signal and is not rerouted).
fn reroute_feeders(song: &mut Song, t: i32) {
    let (destinations, to_master) = {
        let gone = &song.mixer[t as usize];
        (gone.sends.clone(), gone.to_master)
    };
    for x in 1..song.mixer.size() as i32 {
        if x == t {
            continue;
        }
        let level = match song.mixer[x as usize].sends.iter().find(|s| s.target == t) {
            Some(s) if s.level > 0.0 => s.level,
            _ => continue,
        };
        let track = &mut song.mixer.edit()[x as usize];
        if to_master {
            track.to_master = true;
        }
        for d in &destinations {
            if d.target != x && d.target != t && !track.sends.iter().any(|s| s.target == d.target) {
                track.sends.push(MixerSend { target: d.target, level, ..Default::default() });
            }
        }
    }
}

// FL's "Delete" on the selected mixer tracks: every insert of `tracks` (the Master is skipped) goes,
// the following inserts move up one place each (the count stays, as `delete_track`). A track that sent
// into a deleted insert now sends to that insert's own destinations. Playlist tracks linked to a
// deleted insert follow `linked`; with `keep_lost_links`, every send into a deleted insert also stays
// as a greyed lost send under the deleted insert's name. Returns how many inserts were deleted.
pub fn delete_tracks(song: &mut Song, tracks: &[i32], linked: LinkedPlaylistTracks, keep_lost_links: bool) -> i32 {
    let count = song.mixer.size() as i32;
    let mut tracks: Vec<i32> = tracks.iter().copied().filter(|&t| t >= 1 && t < count).collect();
    tracks.sort_unstable();
    tracks.dedup();
    if tracks.is_empty() {
        return 0;
    }
    let playlist = playlist_tracks_linked_to(song, &tracks);
    let mut channels: Vec<i32> = Vec::new(); // instrument tracks' channels, for "Delete tracks and channels"
    for &i in &playlist {
        let pt = &mut song.playlist_tracks[i as usize];
        if linked == LinkedPlaylistTracks::DeleteToo && pt.mode == PlaylistTrackMode::Instrument && pt.channel >= 0 && pt.channel < song.channels.size() as i32 {
            channels.push(pt.channel);
        }
        if linked == LinkedPlaylistTracks::DeleteToo {
            pt.name.clear();
            pt.colour = 0;
            pt.icon = 0;
        }
        pt.mode = PlaylistTrackMode::Unassigned; // ("Unlink": the track keeps its name)
        pt.mixer_track = -1;
        pt.channel = -1;
    }
    let mut deleted = 0;
    for &t in tracks.iter().rev() {
        // from the right: the numbers still to delete stay valid
        if keep_lost_links {
            let name = {
                let n = &song.mixer[t as usize].name;
                if n.is_empty() { format!("Insert {t}") } else { n.clone() }
            };
            let lost: Vec<(i32, f32)> = (1..song.mixer.size() as i32)
                .filter(|&x| x != t)
                .flat_map(|x| {
                    song.mixer[x as usize].sends.iter().filter(|s| s.target == t).map(move |s| (x, s.level))
                })
                .collect();
            for (x, level) in lost {
                song.mixer.edit()[x as usize].lost_sends.push(LostSend { to: name.clone(), level });
            }
        }
        reroute_feeders(song, t);
        if delete_track(song, t) {
            deleted += 1;
        }
    }
    if !channels.is_empty() && channels.len() < song.channels.size() {
        lynx_core::song::rackops::remove_channels(song, channels);
    }
    deleted
}

// --- Mixer groups, folds, and groups that follow the Playlist (rounds 146a / 177a / 186c) ----------

// The order the strips are shown in: docked left, then middle, then right (each block by number).
pub fn display_order(song: &Song) -> Vec<i32> {
    let mut order = Vec::new();
    for dock in [MixerDock::Left, MixerDock::Middle, MixerDock::Right] {
        for t in 0..song.mixer.size() as i32 {
            if song.mixer[t as usize].dock == dock {
                order.push(t);
            }
        }
    }
    order
}

// The group of `track`: the run around it, in display order and in its dock block, from the nearest
// separator (at or before it) up to the next separator. Inserts only (the Master is never in a group).
pub fn group_of(song: &Song, track: i32) -> Vec<i32> {
    if track <= 0 || track >= song.mixer.size() as i32 {
        return Vec::new();
    }
    let order = display_order(song);
    let at = order.iter().position(|&t| t == track).unwrap_or(order.len()) as i32;
    let dock = song.mixer[track as usize].dock;
    let in_block = |i: i32| {
        i >= 0 && (i as usize) < order.len() && order[i as usize] > 0 && song.mixer[order[i as usize] as usize].dock == dock
    };
    let mut first = at;
    while !song.mixer[order[first as usize] as usize].separator && in_block(first - 1) {
        first -= 1;
    }
    let mut last = at;
    while in_block(last + 1) && !song.mixer[order[(last + 1) as usize] as usize].separator {
        last += 1;
    }
    (first..=last).map(|i| order[i as usize]).collect()
}

// A group can fold when it is set off by a separator (on its first strip or after its last) and holds 2+ inserts.
pub fn can_fold(song: &Song, track: i32) -> bool {
    let group = group_of(song, track);
    if group.len() < 2 {
        return false;
    }
    if song.mixer[group[0] as usize].separator {
        return true;
    }
    let order = display_order(song);
    match order.iter().position(|&t| t == *group.last().unwrap()) {
        Some(pos) if pos + 1 < order.len() => {
            let after = order[pos + 1];
            after > 0
                && song.mixer[after as usize].separator
                && song.mixer[after as usize].dock == song.mixer[*group.last().unwrap() as usize].dock
        }
        _ => false,
    }
}

// The insert a group sums into: a member every other member sends only to. -1 = not a summing group.
pub fn group_bus(song: &Song, group: &[i32]) -> i32 {
    for &bus in group {
        let all = group.iter().all(|&t| {
            t == bus || {
                let m = &song.mixer[t as usize];
                !m.to_master && m.sends.len() == 1 && m.sends[0].target == bus
            }
        });
        if all {
            return bus;
        }
    }
    -1
}

// Whether `track`'s group is folded (the flag sits on its first strip).
pub fn is_folded(song: &Song, track: i32) -> bool {
    let group = group_of(song, track);
    !group.is_empty() && song.mixer[group[0] as usize].folded && can_fold(song, track)
}

// How a strip is shown: normally, hidden (a member of a folded group) or as the slim tab of a folded
// group that has no bus (its first strip). A folded summing group shows only its bus strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoldShow {
    Strip,
    Hidden,
    Tab,
}

pub fn fold_view(song: &Song) -> Vec<FoldShow> {
    let mut out = vec![FoldShow::Strip; song.mixer.size()];
    for t in 1..song.mixer.size() as i32 {
        if !song.mixer[t as usize].folded || out[t as usize] != FoldShow::Strip {
            continue;
        }
        let group = group_of(song, t);
        if group.is_empty() || group[0] != t || !can_fold(song, t) {
            continue;
        }
        let bus = group_bus(song, &group);
        for &m in &group {
            out[m as usize] = if m == bus { FoldShow::Strip } else { FoldShow::Hidden };
        }
        if bus < 0 {
            out[group[0] as usize] = FoldShow::Tab;
        }
    }
    out
}

// Folds / unfolds `track`'s group. Returns the new state (false when the group cannot fold).
pub fn toggle_fold(song: &mut Song, track: i32) -> bool {
    if !can_fold(song, track) {
        return false;
    }
    let head = group_of(song, track)[0];
    let flag = &mut song.mixer.edit()[head as usize].folded;
    *flag = !*flag;
    *flag
}

// Folds (or unfolds) every group that can fold. Returns how many changed.
pub fn fold_all(song: &mut Song, fold: bool) -> i32 {
    let mut changed = 0;
    for t in 1..song.mixer.size() as i32 {
        let group = group_of(song, t);
        if group.is_empty() || group[0] != t || !can_fold(song, t) || song.mixer[t as usize].folded == fold {
            continue;
        }
        song.mixer.edit()[t as usize].folded = fold;
        changed += 1;
    }
    changed
}

// "Group \u{203a} Create group": a separator on the first track of each run of `tracks` and on the track
// after it; tracks without a colour take `current`'s, unnamed ones (`current` excluded) its name.
pub fn create_group(song: &mut Song, tracks: &[i32], current: i32) {
    let order = display_order(song);
    for i in 0..order.len() {
        let t = order[i];
        if t <= 0 || !tracks.contains(&t) {
            continue;
        }
        if i == 0 || !tracks.contains(&order[i - 1]) {
            song.mixer.edit()[t as usize].separator = true;
        }
        if i + 1 < order.len() && order[i + 1] > 0 && !tracks.contains(&order[i + 1]) {
            song.mixer.edit()[order[i + 1] as usize].separator = true;
        }
    }
    let count = song.mixer.size() as i32;
    if current >= 0 && current < count && song.mixer[current as usize].colour != 0 {
        let colour = song.mixer[current as usize].colour;
        for &t in tracks {
            if t > 0 && t < count && song.mixer[t as usize].colour == 0 {
                song.mixer.edit()[t as usize].colour = colour;
            }
        }
    }
    if current >= 0 && current < count && !song.mixer[current as usize].name.is_empty() {
        let name = song.mixer[current as usize].name.clone();
        for &t in tracks {
            if t > 0 && t != current && t < count && song.mixer[t as usize].name.is_empty() {
                song.mixer.edit()[t as usize].name = name.clone();
            }
        }
    }
}

// "Group \u{203a} Auto color group": the tracks of `track`'s group take its colour. Returns how many changed.
pub fn auto_color_group(song: &mut Song, track: i32) -> i32 {
    if track <= 0 || track >= song.mixer.size() as i32 {
        return 0;
    }
    let colour = song.mixer[track as usize].colour;
    let mut changed = 0;
    for t in group_of(song, track) {
        if song.mixer[t as usize].colour != colour {
            song.mixer.edit()[t as usize].colour = colour;
            changed += 1;
        }
    }
    changed
}

// "Gradient color...": the selected tracks (in mixer order) take the gradient `from`..`to`.
// Returns how many tracks changed.
pub fn gradient_colour(song: &mut Song, tracks: &[i32], from: u32, to: u32) -> i32 {
    let count = song.mixer.size() as i32;
    let mut tracks: Vec<i32> = tracks.iter().copied().filter(|&t| t >= 0 && t < count).collect();
    tracks.sort_unstable();
    tracks.dedup();
    let n = tracks.len() as i32;
    if n < 2 {
        return 0;
    }
    let mut changed = 0;
    for (k, &t) in tracks.iter().enumerate() {
        let next = gradient_colour_step(from, to, k as i32, n);
        let colour = &mut song.mixer.edit()[t as usize].colour;
        if *colour != next {
            *colour = next;
            changed += 1;
        }
    }
    changed
}

// "Group \u{203a} Separator" for the selected tracks (never on the Master).
pub fn set_separator(song: &mut Song, tracks: &[i32], on: bool) {
    for &t in tracks {
        if t > 0 && t < song.mixer.size() as i32 {
            song.mixer.edit()[t as usize].separator = on;
        }
    }
}

// "Layout \u{203a} Dock to" for the selected tracks (the Master can be docked).
pub fn dock_tracks(song: &mut Song, tracks: &[i32], dock: MixerDock) {
    for &t in tracks {
        if t >= 0 && t < song.mixer.size() as i32 {
            song.mixer.edit()[t as usize].dock = dock;
        }
    }
}

// The insert a Playlist track is linked to: an audio track's own, an instrument track's channel's.
fn linked_insert(song: &Song, pt: &lynx_core::song::PlaylistTrack) -> i32 {
    match pt.mode {
        PlaylistTrackMode::Audio => pt.mixer_track,
        PlaylistTrackMode::Instrument => {
            if pt.channel >= 0 && pt.channel < song.channels.size() as i32 {
                song.channels[pt.channel as usize].mixer_track
            } else {
                pt.mixer_track
            }
        }
        PlaylistTrackMode::Unassigned => -1,
    }
}

// The inserts linked to Playlist tracks, in Playlist order (each once).
pub fn playlist_order_inserts(song: &Song) -> Vec<i32> {
    let mut out: Vec<i32> = Vec::new();
    for pt in &song.playlist_tracks {
        let t = linked_insert(song, pt);
        if t > 0 && t < song.mixer.size() as i32 && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

// The inserts of each Playlist track group (a header and its grouped tracks), in Playlist order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaylistGroupInserts {
    pub inserts: Vec<i32>,
    pub collapsed: bool,
}

pub fn playlist_group_inserts(song: &Song) -> Vec<PlaylistGroupInserts> {
    let tracks = &song.playlist_tracks;
    let mut groups = Vec::new();
    let mut seen: Vec<i32> = Vec::new();
    let mut i = 0;
    while i < tracks.len() {
        if tracks[i].grouped {
            i += 1;
            continue; // a member: handled with its header
        }
        let mut end = i + 1;
        while end < tracks.len() && tracks[end].grouped {
            end += 1;
        }
        if end > i + 1 {
            let mut g = PlaylistGroupInserts { collapsed: tracks[i].collapsed, ..Default::default() };
            for pt in &tracks[i..end] {
                let t = linked_insert(song, pt);
                if t > 0 && t < song.mixer.size() as i32 && !seen.contains(&t) {
                    seen.push(t);
                    g.inserts.push(t);
                }
            }
            if !g.inserts.is_empty() {
                groups.push(g);
            }
        }
        i = end;
    }
    groups
}

// The separator / fold flags `follow_playlist_groups` wants, per mixer track: the inserts linked to
// Playlist tracks are owned by the follow; a Playlist group whose inserts sit side by side in one dock
// becomes a mixer group (folded when its header is collapsed), with a closing separator after it.
fn followed_flags(song: &Song) -> (Vec<bool>, Vec<bool>) {
    let count = song.mixer.size();
    let mut separator: Vec<bool> = (0..count).map(|t| song.mixer[t].separator).collect();
    let mut folded: Vec<bool> = (0..count).map(|t| song.mixer[t].folded).collect();
    for t in playlist_order_inserts(song) {
        separator[t as usize] = false;
        folded[t as usize] = false;
    }
    let order = display_order(song);
    let at = |t: i32| order.iter().position(|&x| x == t).unwrap_or(order.len()) as i32;
    for g in playlist_group_inserts(song) {
        if g.inserts.len() < 2 {
            continue;
        }
        let mut positions: Vec<i32> = g.inserts.iter().map(|&t| at(t)).collect();
        positions.sort_unstable();
        let dock = song.mixer[order[positions[0] as usize] as usize].dock;
        let runs = positions.last().unwrap() - positions.first().unwrap() + 1 == positions.len() as i32
            && positions.iter().all(|&p| song.mixer[order[p as usize] as usize].dock == dock);
        if !runs {
            continue; // not side by side: "Arrange inserts like the Playlist" puts them together
        }
        let first = order[positions[0] as usize];
        separator[first as usize] = true;
        folded[first as usize] = g.collapsed;
        let next = positions.last().unwrap() + 1;
        if (next as usize) < order.len() && order[next as usize] > 0 && song.mixer[order[next as usize] as usize].dock == dock {
            separator[order[next as usize] as usize] = true;
        }
    }
    (separator, folded)
}

// "Mixer groups follow the Playlist": nothing for `follow_playlist_groups` to change.
pub fn follows_playlist_groups(song: &Song) -> bool {
    let (separator, folded) = followed_flags(song);
    for t in 1..song.mixer.size() {
        if song.mixer[t].separator != separator[t] || song.mixer[t].folded != folded[t] {
            return false;
        }
    }
    true
}

// Applies `followed_flags`. Returns true when something changed.
pub fn follow_playlist_groups(song: &mut Song) -> bool {
    let (separator, folded) = followed_flags(song);
    let mut changed = false;
    for t in 1..song.mixer.size() {
        let m = &mut song.mixer.edit()[t];
        changed = changed || m.separator != separator[t] || m.folded != folded[t];
        m.separator = separator[t];
        m.folded = folded[t];
    }
    changed
}

// "Arrange inserts like the Playlist": the inserts linked to Playlist tracks move to the front
// (insert 1 on) in Playlist order, the others keep their order after them (every reference follows
// through `swap_tracks`), then `follow_playlist_groups`. Returns how many inserts changed place.
pub fn arrange_like_playlist(song: &mut Song) -> i32 {
    let linked = playlist_order_inserts(song);
    let mut wanted = linked.clone();
    for t in 1..song.mixer.size() as i32 {
        if !linked.contains(&t) {
            wanted.push(t);
        }
    }
    let mut now: Vec<i32> = (0..song.mixer.size() as i32).collect(); // now[t] = which original insert sits at t
    for place in 1..=wanted.len() as i32 {
        let from = now.iter().skip(1).position(|&t| t == wanted[(place - 1) as usize]).map(|p| p as i32 + 1).unwrap_or(place);
        if from == place {
            continue;
        }
        swap_tracks(song, place, from);
        now.swap(place as usize, from as usize);
    }
    let moved = (1..now.len()).filter(|&t| now[t] != t as i32).count() as i32;
    follow_playlist_groups(song);
    moved
}

// --- FL's mixer track menu \u{203a} Routing (round 165f-mixer) -----------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteKind {
    Route,         // a send at unity level (Master: the route to the Master)
    RouteOnly,     // ... and the source stops sending anywhere else (Master included)
    Sidechain,     // a level-0 send whose compressors / vocoders listen to the source
    SidechainOnly, // ... and the source stops sending anywhere else
}

fn clear_routes(song: &mut Song, from: i32) {
    let track = &mut song.mixer.edit()[from as usize];
    track.sends.clear();
    track.to_master = false;
}

fn route_one(song: &mut Song, from: i32, to: i32, kind: RouteKind) -> bool {
    if !is_insert(song, from) || from == to || to < 0 || to >= song.mixer.size() as i32 {
        return false;
    }
    let sidechain = matches!(kind, RouteKind::Sidechain | RouteKind::SidechainOnly);
    if sidechain && to == 0 {
        return false; // the Master has no side input
    }
    if to != 0 && !song.routes(from, to) && !song.can_route(from, to) {
        return false;
    }
    if matches!(kind, RouteKind::RouteOnly | RouteKind::SidechainOnly) {
        clear_routes(song, from);
    }
    if sidechain {
        lynx_core::song::mixerops::sidechain_to(song, from, to);
    } else {
        song.set_route(from, to, true, 1.0);
    }
    true
}

// "Selected tracks to this track": every selected insert but `to` is routed into `to`.
// Returns how many were routed (sources that would make a cycle are skipped).
pub fn route_selected_to(song: &mut Song, selected: &[i32], to: i32, kind: RouteKind) -> i32 {
    let mut routed = 0;
    for &from in selected {
        if from != to && route_one(song, from, to, kind) {
            routed += 1;
        }
    }
    routed
}

// The routes from each of `from` into each of `to` that can't be made because the sound of the target
// already reaches the source (a loop), as (from, to) pairs. Routes that exist, the source itself and
// the Master as a target are never in it. (Round 190rx.)
pub fn looping_routes(song: &Song, from: &[i32], to: &[i32]) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for &f in from {
        for &t in to {
            if is_insert(song, f) && t > 0 && t < song.mixer.size() as i32 && f != t && !song.routes(f, t) && !song.can_route(f, t) {
                out.push((f, t));
            }
        }
    }
    out
}

// The route arrow under `to`: a plain click switches the route of EVERY selected insert to `to` to
// `on` (a new route starts at unity); Ctrl / Shift / Ctrl+Shift are routeOnly / sidechain /
// sidechainOnly for all of them (`route_selected_to`). Returns how many routes changed.
pub fn switch_selected_route(song: &mut Song, selected: &[i32], to: i32, on: bool) -> i32 {
    let count = song.mixer.size() as i32;
    let mut changed = 0;
    for &from in selected {
        if !is_insert(song, from) || from == to || to < 0 || to >= count || song.routes(from, to) == on {
            continue;
        }
        if on && to != 0 && !song.can_route(from, to) {
            continue; // a cycle
        }
        song.set_route(from, to, on, 1.0);
        if on {
            song.set_route_level(from, to, 1.0);
        }
        changed += 1;
    }
    changed
}

// "This track to selected tracks": `from` is routed into every selected track but itself.
pub fn route_to_selected(song: &mut Song, from: i32, selected: &[i32], kind: RouteKind) -> i32 {
    if !is_insert(song, from) {
        return 0;
    }
    let mut kind = kind;
    if matches!(kind, RouteKind::RouteOnly | RouteKind::SidechainOnly) {
        // only once, before the first route
        clear_routes(song, from);
        kind = if kind == RouteKind::RouteOnly { RouteKind::Route } else { RouteKind::Sidechain };
    }
    let mut routed = 0;
    for &to in selected {
        if to != from && route_one(song, from, to, kind) {
            routed += 1;
        }
    }
    if routed == 0 && song.mixer[from as usize].sends.is_empty() {
        song.mixer.edit()[from as usize].to_master = true; // nothing could be routed: never leave it without an output
    }
    routed
}

// True when `track`'s name is empty or the default "Insert <track>".
pub fn has_default_name(song: &Song, track: i32) -> bool {
    if track < 0 || track >= song.mixer.size() as i32 {
        return false;
    }
    let name = &song.mixer[track as usize].name;
    name.is_empty() || *name == format!("Insert {track}")
}

// "Create submix...": the selected inserts are routed only into `to`; `to` is renamed "<name> master"
// (when `name` is not empty), the routed inserts take its colour and the unnamed ones the name; when
// they are contiguous in one dock they become a group (`to` joins when it is next to them).
// Returns how many were routed.
pub fn create_submix(song: &mut Song, selected: &[i32], to: i32, name: &str) -> i32 {
    if !is_insert(song, to) {
        return 0;
    }
    let mut routed: Vec<i32> = Vec::new();
    for &from in selected {
        if from != to && route_one(song, from, to, RouteKind::RouteOnly) {
            routed.push(from);
        }
    }
    if routed.is_empty() {
        return 0;
    }
    let colour = song.mixer[to as usize].colour;
    for &t in &routed {
        song.mixer.edit()[t as usize].colour = colour;
        if !name.is_empty() && has_default_name(song, t) {
            song.mixer.edit()[t as usize].name = name.to_string();
        }
    }
    if !name.is_empty() {
        song.mixer.edit()[to as usize].name = format!("{name} master");
    }
    let order = display_order(song);
    let position = |t: i32| order.iter().position(|&x| x == t).unwrap_or(order.len()) as i32;
    let mut places: Vec<i32> = routed.iter().map(|&t| position(t)).collect();
    places.sort_unstable();
    let dock = song.mixer[routed[0] as usize].dock;
    let same_dock = routed.iter().all(|&t| song.mixer[t as usize].dock == dock);
    if same_dock && places.last().unwrap() - places.first().unwrap() + 1 == places.len() as i32 {
        let (mut first, mut last) = (*places.first().unwrap(), *places.last().unwrap());
        let at = position(to);
        if song.mixer[to as usize].dock == dock {
            if at == first - 1 {
                first = at;
            } else if at == last + 1 {
                last = at;
            }
        }
        if order[first as usize] > 0 {
            song.mixer.edit()[order[first as usize] as usize].separator = true;
        }
        if (last as usize) + 1 < order.len() && order[(last + 1) as usize] > 0 {
            song.mixer.edit()[order[(last + 1) as usize] as usize].separator = true;
        }
    }
    routed.len() as i32
}

// "Plugin delay compensation \u{203a} Reset manual latency on all tracks" / "Set for all tracks":
// clears every track's manual latency. Returns how many tracks had one.
pub fn reset_manual_latency(song: &mut Song) -> i32 {
    let mut count = 0;
    for t in song.mixer.edit().iter_mut() {
        if t.latency_ms != 0.0 {
            t.latency_ms = 0.0;
            count += 1;
        }
    }
    count
}

pub fn set_pdc_for_all_tracks(song: &mut Song) -> i32 {
    reset_manual_latency(song)
}

// How many more inserts the mixer can take (up to 500 inserts).
pub fn room_for_inserts(song: &Song) -> i32 {
    (MAX_MIXER_TRACKS as i32 - (song.mixer.size() as i32).max(1)).max(0)
}

// FL's checks of the two "how many" boxes (round 190gw): "Insert multiple..." wants 1 to the room left
// (`OutOfRange`), "Add multiple..." only refuses more than the room (`TooMany`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertCheck {
    Ok,
    OutOfRange,
    TooMany,
}

pub fn check_insert_multiple(song: &Song, count: i32, adding: bool) -> InsertCheck {
    let room = room_for_inserts(song);
    if adding {
        if count > room { InsertCheck::TooMany } else { InsertCheck::Ok }
    } else if count < 1 || count > room {
        InsertCheck::OutOfRange
    } else {
        InsertCheck::Ok
    }
}

// The number of inserts (without the Master) and whether `wanted` is a legal "Increase number of
// tracks to..." value (round 190fl): between the current count and 500.
pub fn insert_count(song: &Song) -> i32 {
    (song.mixer.size() as i32 - 1).max(0)
}

pub fn valid_insert_count(song: &Song, wanted: i32) -> bool {
    wanted >= insert_count(song) && wanted <= MAX_MIXER_TRACKS as i32 - 1
}

// Adds inserts at the end until the mixer has `wanted` inserts; returns how many were added.
pub fn increase_inserts_to(song: &mut Song, wanted: i32) -> i32 {
    if !valid_insert_count(song, wanted) || wanted <= insert_count(song) {
        return 0;
    }
    insert_tracks(song, (song.mixer.size() as i32).max(1), wanted - insert_count(song))
}

// The Playlist tracks linked to one of `inserts` (FL's "Select \u{203a} Channels and playlist tracks
// routed to this track", round 190fl): audio tracks by their insert, instrument tracks by their
// channel's insert.
pub fn playlist_tracks_on(song: &Song, inserts: &[i32]) -> Vec<i32> {
    let mut out = Vec::new();
    for (i, track) in song.playlist_tracks.iter().enumerate() {
        let insert = match track.mode {
            PlaylistTrackMode::Audio => track.mixer_track,
            PlaylistTrackMode::Instrument if track.channel >= 0 && track.channel < song.channels.size() as i32 => {
                song.channels[track.channel as usize].mixer_track
            }
            _ => -1,
        };
        if insert > 0 && inserts.contains(&insert) {
            out.push(i as i32);
        }
    }
    out
}

// The channels whose output is one of `inserts`.
pub fn channels_on_inserts(song: &Song, inserts: &[i32]) -> Vec<i32> {
    let mut out = Vec::new();
    for c in 0..song.channels.size() as i32 {
        let t = song.channels[c as usize].mixer_track;
        if t > 0 && inserts.contains(&t) {
            out.push(c);
        }
    }
    out
}

// --- "Assign to new Audio track(s)" / rendered files (rounds 177a / 167a) ---------------------------

fn sorted_inserts(song: &Song, inserts: &[i32]) -> Vec<i32> {
    let mut inserts: Vec<i32> = inserts.iter().copied().filter(|&t| t > 0 && t < song.mixer.size() as i32).collect();
    inserts.sort_unstable();
    inserts.dedup();
    inserts
}

// FL skips an insert that any Playlist track already points at (any mode), or whose one and only
// channel already has an instrument track (audio clip channels don't count).
fn has_playlist_track(song: &Song, insert: i32) -> bool {
    for pt in &song.playlist_tracks {
        if pt.mode != PlaylistTrackMode::Unassigned && pt.mixer_track == insert {
            return true;
        }
    }
    let mut sole = -1;
    let mut count = 0;
    for c in 0..song.channels.size() as i32 {
        if song.channels[c as usize].mixer_track == insert {
            sole = c;
            count += 1;
        }
    }
    if count != 1 || song.channels[sole as usize].instrument == InstrumentKind::AudioClip {
        return false;
    }
    song.playlist_tracks.iter().any(|pt| pt.mode == PlaylistTrackMode::Instrument && pt.channel == sole)
}

fn audio_track_of(song: &Song, insert: i32) -> i32 {
    for (i, pt) in song.playlist_tracks.iter().enumerate() {
        if pt.mode == PlaylistTrackMode::Audio && pt.mixer_track == insert {
            return i as i32;
        }
    }
    -1
}

// "Assign to new Audio track(s)": each selected insert takes the first untouched Playlist track (no
// name, colour, mode or clip; FL scans tracks 1..500) as its audio track, named and coloured as the
// insert. Returns how many tracks were assigned.
pub fn assign_new_audio_tracks(song: &mut Song, inserts: &[i32]) -> i32 {
    const AUDIO_TRACK_SCAN: i32 = 500;
    let mut assigned = 0;
    for t in sorted_inserts(song, inserts) {
        if has_playlist_track(song, t) {
            continue;
        }
        for i in 0..AUDIO_TRACK_SCAN {
            let untouched = i >= song.playlist_tracks.len() as i32
                || (song.playlist_tracks[i as usize].name.is_empty()
                    && song.playlist_tracks[i as usize].colour == 0
                    && song.playlist_tracks[i as usize].mode == PlaylistTrackMode::Unassigned);
            if !untouched || (0..song.playlist.size()).any(|c| song.playlist[c].track == i) {
                continue;
            }
            if song.playlist_tracks.len() as i32 <= i {
                song.playlist_tracks.resize((i + 1) as usize, Default::default());
            }
            let (name, colour) = {
                let insert = &song.mixer[t as usize];
                (if insert.name.is_empty() { format!("Insert {t}") } else { insert.name.clone() }, insert.colour)
            };
            let pt = &mut song.playlist_tracks[i as usize];
            pt.mode = PlaylistTrackMode::Audio;
            pt.mixer_track = t;
            pt.name = name;
            pt.colour = colour;
            assigned += 1;
            break;
        }
    }
    assigned
}

// "Unassign from Audio track(s)": the first audio track linked to each selected insert goes back to
// unassigned. Its name, colour and clips stay. Returns how many tracks changed.
pub fn unassign_audio_tracks(song: &mut Song, inserts: &[i32]) -> i32 {
    let mut changed = 0;
    for t in sorted_inserts(song, inserts) {
        let i = audio_track_of(song, t);
        if i >= 0 {
            let pt = &mut song.playlist_tracks[i as usize];
            pt.mode = PlaylistTrackMode::Unassigned;
            pt.mixer_track = -1;
            changed += 1;
        }
    }
    changed
}

// The first Playlist track with no clip from `start` to `end` that is not linked to an insert or a channel.
pub fn first_track_free_in(song: &Song, start: i64, end: i64) -> i32 {
    let mut t = 0;
    loop {
        if t < song.playlist_tracks.len() as i32 && song.playlist_tracks[t as usize].mode != PlaylistTrackMode::Unassigned {
            t += 1;
            continue;
        }
        let busy = (0..song.playlist.size()).any(|c| {
            let clip = &song.playlist[c];
            clip.track == t && clip.start < end && clip.end() > start
        });
        if !busy {
            return t;
        }
        t += 1;
    }
}

// The insert's own name, or "Insert N" for an unnamed one, "Master" out of range (the record-to name).
pub fn insert_display_name(song: &Song, track: i32) -> String {
    if track <= 0 || track >= song.mixer.size() as i32 {
        return "Master".to_string();
    }
    let name = &song.mixer[track as usize].name;
    if name.is_empty() { format!("Insert {track}") } else { name.clone() }
}

// A rendered file to place into the project afterwards ("Render armed / selected tracks").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderedFile {
    pub path: String,
    pub frames: f64,
    pub sample_rate: f64,
}

// Puts rendered files into the project as FL does: a new audio-clip channel named after the file
// (target "---", the Master), and, when `on_playlist`, a clip of the whole file from `start` on the
// first Playlist track free there. Files with no frames are skipped. Returns how many were added.
pub fn place_rendered_files(song: &mut Song, files: &[RenderedFile], on_playlist: bool, start: i64) -> i32 {
    use lynx_core::song::{Clip, ClipKind};
    let mut placed = 0;
    for f in files {
        if f.path.is_empty() || !(f.frames > 0.0) || !(f.sample_rate > 0.0) {
            continue;
        }
        let mut c = ChannelDef::default();
        let mut stem = match f.path.rfind(['/', '\\']) {
            Some(at) => f.path[at + 1..].to_string(),
            None => f.path.clone(),
        };
        if let Some(dot) = stem.rfind('.') {
            if dot > 0 {
                stem.truncate(dot);
            }
        }
        c.name = stem;
        c.instrument = InstrumentKind::AudioClip;
        c.sampler.declick_mode = AUDIO_CLIP_DECLICK_MODE; // FL's AudioTrack.fst
        c.sample_path = f.path.clone();
        c.mixer_track = 0; // FL: "---"
        let ticks = lynx_core::song::clipops::file_ticks_channel(&c, f.frames, f.sample_rate, song.bpm);
        song.channels.push(c);
        let mut clip = Clip::default();
        clip.kind = ClipKind::Audio;
        clip.channel = song.channels.size() as i32 - 1;
        clip.start = start.max(0);
        clip.length = ticks.max(1);
        placed += 1;
        if !on_playlist {
            continue;
        }
        clip.track = first_track_free_in(song, clip.start, clip.end());
        song.playlist.push(clip);
    }
    if placed > 0 && song.auto_crossfades {
        lynx_core::song::clipops::update_crossfades_song(song);
    }
    placed
}

// --- Effect-slot moves (round 170b) and the Master editor slots (round 190gw) ----------------------

// Rows back to "packed" (-1) when they are exactly 0, 1, 2... (old projects compare and save unchanged).
fn tidy_rows(fx: &mut [EffectSlot]) {
    for (i, e) in fx.iter().enumerate() {
        if e.row != i as i32 && e.row != -1 {
            return;
        }
    }
    for e in fx.iter_mut() {
        e.row = -1;
    }
}

// Moves effect slot `from` to position `to` of the same insert (the others shift); automations follow.
// The rows the effects showed in stay in use (the moved effect takes the row of the one it lands on).
pub fn move_effect_slot(song: &mut Song, track: i32, from: i32, to: i32) -> bool {
    if track < 0 || track >= song.mixer.size() as i32 {
        return false;
    }
    let count = song.mixer[track as usize].effects.size() as i32;
    if from < 0 || from >= count || to < 0 || to >= count || from == to {
        return false;
    }
    let rows = lynx_core::song::mixerops::effect_rows(&song.mixer[track as usize].effects);
    let step = if to > from { 1 } else { -1 };
    let mut s = from;
    while s != to {
        song.swap_effect_slots(track, s, s + step);
        s += step;
    }
    let fx = &mut song.mixer.edit()[track as usize].effects.edit();
    for i in 0..count as usize {
        fx[i].row = rows[i];
    }
    tidy_rows(fx);
    true
}

// Loads `path` into LYNX's Newtone / Newtime (`kind`) on the Master: the first one there or a new one
// in the first empty slot, with its earlier edits cleared (as with any new sample). Returns the slot's
// index on the Master, -1 when the Master has no empty slot left or `kind` is neither.
pub fn open_sample_in_master_editor(song: &mut Song, kind: EffectKind, path: &str) -> i32 {
    use lynx_core::song::MAX_EFFECT_SLOTS;
    if kind != EffectKind::Newtone && kind != EffectKind::Newtime || path.is_empty() {
        return -1;
    }
    if song.mixer.is_empty() {
        song.mixer.resize(1, MixerTrack::default());
    }
    let mut slot = -1;
    for i in 0..song.mixer[0].effects.size() as i32 {
        if song.mixer[0].effects[i as usize].kind == kind {
            slot = i;
            break;
        }
    }
    for row in 0..MAX_EFFECT_SLOTS as i32 {
        if slot >= 0 {
            break;
        }
        if lynx_core::song::mixerops::effect_at_row(&song.mixer[0].effects, row) < 0 {
            slot = lynx_core::song::mixerops::insert_effect_at_row(song, 0, lynx_effect_registry::make_effect_slot(kind), row);
        }
    }
    if slot < 0 {
        return -1;
    }
    let fx = &mut song.mixer.edit()[0].effects.edit()[slot as usize];
    fx.sample_path = path.to_string();
    fx.state.clear();
    slot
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

    // tests/Trim190jvTests.inc: trim190jv_* (the MixerOps trim: linked / non-empty / unused, and the
    // renumbering trimTracks does through deleteTrack).
    fn trim190jv_song() -> Song {
        use lynx_core::song::{MixerSend, PlaylistTrack};
        let mut s = Song::make_default();
        s.mixer = CowVector::from_vec(Song::default_mixer(10)); // Master + 10 inserts
        s.channels.resize(2, ChannelDef::default());
        s.channels.edit()[0].mixer_track = 1;
        s.channels.edit()[1].mixer_track = 0;
        {
            let two = &mut s.mixer.edit()[2];
            two.volume = 0.3;
            two.pan = 0.5;
            two.muted = true;
            two.colour = 0xff336699;
            two.input_channel = 0;
        }
        s.mixer.edit()[3].name = "Drums bus".into();
        let mut send = EffectSlot { kind: EffectKind::FruitySend, ..Default::default() };
        send.params[3] = 6.0 / (MAX_MIXER_TRACKS - 1) as f32;
        s.mixer.edit()[4].effects.push(send);
        s.mixer.edit()[5].sends = vec![MixerSend { target: 6, level: 0.8, ..Default::default() }];
        let comp = EffectSlot { kind: EffectKind::Compressor, sidechain: 7, ..Default::default() };
        s.mixer.edit()[8].effects.push(comp);
        s.playlist_tracks = vec![
            PlaylistTrack { mode: PlaylistTrackMode::Audio, mixer_track: 9, ..Default::default() },
            PlaylistTrack::default(),
        ];
        s.automations.clear();
        for index in [9, 10] {
            let mut a = Automation::default();
            a.target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index, ..Default::default() };
            s.automations.push(a);
        }
        s
    }

    #[test]
    fn trim190jv_which_tracks_count_as_unused() {
        let s = trim190jv_song();
        assert!(insert_linked(&s, 0)); // the Master never goes
        for t in [1, 5, 6, 7, 9] {
            assert!(insert_linked(&s, t), "insert {t} linked");
        }
        for t in [2, 3, 4, 8, 10] {
            assert!(!insert_linked(&s, t), "insert {t} unlinked");
        }
        assert!(insert_non_empty(&s, 3) && insert_non_empty(&s, 4) && insert_non_empty(&s, 8));
        assert!(!insert_non_empty(&s, 2) && !insert_non_empty(&s, 10)); // a moved fader / colour is not "non-empty"
        assert_eq!(unused_tracks(&s, TrimUnused::UnlinkedOnly), vec![2, 10]);
        assert_eq!(unused_tracks(&s, TrimUnused::UnlinkedAndNonEmpty), vec![2, 3, 4, 8, 10]);

        // a level-0 (sidechain) route links both ends; the route to the Master does not count
        let mut r = s;
        r.mixer.edit()[10].sends = vec![lynx_core::song::MixerSend { target: 2, level: 0.0, ..Default::default() }];
        assert!(insert_linked(&r, 10) && insert_linked(&r, 2));
        r.mixer.edit()[10].sends.clear();
        r.mixer.edit()[10].to_master = false;
        assert!(!insert_linked(&r, 10));

        // side routing through a channel: a SoundFont chorus track / a Patcher's output track link their insert
        let mut chan = Song::make_default();
        chan.mixer = CowVector::from_vec(Song::default_mixer(4));
        chan.channels.clear();
        let mut sf = ChannelDef { instrument: InstrumentKind::Soundfont, ..Default::default() };
        sf.model_params = vec![0.0; 10];
        sf.model_params[SF_CHORUS_TRACK] = 3.0;
        chan.channels.push(sf);
        let mut pa = ChannelDef { instrument: InstrumentKind::Patcher, ..Default::default() };
        pa.patcher.output_tracks = vec![2];
        chan.channels.push(pa);
        assert!(insert_linked(&chan, 3) && insert_linked(&chan, 2) && !insert_linked(&chan, 1) && !insert_linked(&chan, 4));
    }

    #[test]
    fn trim190jv_unlinked_only_removes_and_renumbers_every_reference() {
        use lynx_core::song::fruity_send_target;
        let mut s = trim190jv_song();
        assert_eq!(trim_unused_tracks(&mut s, TrimUnused::UnlinkedOnly), 2);
        assert_eq!(s.mixer.size(), 9); // 2 and 10 went: shorter, unlike Delete
        assert_eq!(s.mixer[0].name, "Master");
        assert_eq!(s.mixer[2].name, "Drums bus");
        assert_eq!(s.mixer[4].name, "Insert 4");
        assert_eq!(s.mixer[8].name, "Insert 8"); // (default names follow the number)
        assert_eq!(s.channels[0].mixer_track, 1);
        assert_eq!(s.channels[1].mixer_track, 0);
        assert_eq!(fruity_send_target(&s.mixer[3].effects[0]), 5); // insert 6 -> 5
        assert_eq!(s.mixer[4].sends.len(), 1);
        assert_eq!(s.mixer[4].sends[0].target, 5);
        assert_eq!(s.mixer[7].effects[0].sidechain, 6);
        assert_eq!(s.playlist_tracks[0].mixer_track, 8);
        assert_eq!(s.playlist_tracks[0].mode, PlaylistTrackMode::Audio);
        assert_eq!(s.automations[0].target.kind, AutomationTargetKind::MixerVolume);
        assert_eq!(s.automations[0].target.index, 8);
        assert_eq!(s.automations[1].target.kind, AutomationTargetKind::None); // its insert went
        assert!(unused_tracks(&s, TrimUnused::UnlinkedOnly).is_empty());
        assert_eq!(trim_unused_tracks(&mut s, TrimUnused::UnlinkedOnly), 0);
        assert_eq!(s.mixer.size(), 9);
    }

    #[test]
    fn trim190jv_unlinked_and_non_empty_and_one_edit() {
        let mut s = trim190jv_song();
        assert_eq!(trim_unused_tracks(&mut s, TrimUnused::UnlinkedAndNonEmpty), 5);
        assert_eq!(s.mixer.size(), 6); // Master, 1, 5, 6, 7, 9 -> 0..5
        assert_eq!(s.mixer[2].sends.len(), 1);
        assert_eq!(s.mixer[2].sends[0].target, 3);
        assert_eq!(s.playlist_tracks[0].mixer_track, 5);
        assert_eq!(s.automations[0].target.index, 5);
        for t in 1..s.mixer.size() {
            assert!(s.mixer[t].effects.is_empty() && s.mixer[t].name == format!("Insert {t}"));
        }

        // the listed tracks removed at once give the same result; the Master, duplicates and
        // out-of-range numbers are never removed; the listing itself changes nothing
        let before = trim190jv_song();
        let mut a = before.clone();
        let mut b = before.clone();
        let list = unused_tracks(&before, TrimUnused::UnlinkedAndNonEmpty);
        assert_eq!(trim_tracks(&mut a, &list), list.len() as i32);
        assert_eq!(trim_unused_tracks(&mut b, TrimUnused::UnlinkedAndNonEmpty), list.len() as i32);
        assert_eq!(a.mixer.size(), b.mixer.size());
        for t in 0..a.mixer.size() {
            assert_eq!(a.mixer[t].name, b.mixer[t].name);
            assert_eq!(a.mixer[t].sends.len(), b.mixer[t].sends.len());
        }
        assert_eq!(before.mixer.size(), 11);
        let mut c = before;
        assert_eq!(trim_tracks(&mut c, &[0, 10, 10, 99, -1]), 1);
        assert_eq!(c.mixer.size(), 10);
        assert_eq!(c.mixer[0].name, "Master");

        // nothing linked at all: everything but the Master goes
        let mut empty = Song::make_default();
        empty.mixer = CowVector::from_vec(Song::default_mixer(5));
        empty.channels.clear();
        empty.playlist_tracks.clear();
        assert_eq!(trim_unused_tracks(&mut empty, TrimUnused::UnlinkedOnly), 5);
        assert_eq!(empty.mixer.size(), 1);
        assert_eq!(trim_unused_tracks(&mut empty, TrimUnused::UnlinkedAndNonEmpty), 0);
    }

    // tests/UsedOnly190amTests.inc: extras190am_show_only_used_inserts_rule
    #[test]
    fn extras190am_show_only_used_inserts_rule() {
        use lynx_core::song::MixerSend;
        let mut song = Song::make_default(); // channels play into inserts 1..5
        let count = song.mixer.size() as i32;
        assert!(count >= 16);
        let shown = |song: &Song, t: i32, keep: &BTreeSet<i32>| !hidden_unused_inserts(song, keep)[t as usize];
        let none = BTreeSet::new();
        assert_eq!(hidden_unused_inserts(&song, &none).len(), count as usize + 1);
        assert!(shown(&song, 0, &none) && shown(&song, count, &none)); // Master and '+' never hide
        for t in 1..=5 {
            assert!(shown(&song, t, &none), "insert {t} in use");
        }
        for t in 6..count {
            assert!(!shown(&song, t, &none), "insert {t} hidden");
        }
        let keep7 = BTreeSet::from([7]);
        assert!(shown(&song, 7, &keep7) && !shown(&song, 8, &keep7) && shown(&song, 8, &BTreeSet::from([7, 8])));

        song.mixer.edit()[1].sends.push(MixerSend { target: 9, level: 1.0, ..Default::default() });
        assert!(shown(&song, 9, &none) && !shown(&song, 10, &none));
        song.mixer.edit()[10].input_channel = 0;
        assert!(shown(&song, 10, &none));
        assert!(!shown(&song, 11, &none));
        song.playlist_tracks.resize(1, Default::default());
        song.playlist_tracks[0].mixer_track = 11;
        assert!(shown(&song, 11, &none));
        let master_fx = song.mixer[0].effects[0].clone();
        song.mixer.edit()[2].effects.push(master_fx);
        song.mixer.edit()[2].effects.edit()[0].sidechain = 12;
        assert!(shown(&song, 12, &none));
        assert!(!shown(&song, 13, &none));
        song.channels.edit()[0].mixer_track = 13;
        assert!(shown(&song, 13, &none));
        let master_fx2 = song.mixer[0].effects[0].clone();
        song.mixer.edit()[14].effects.push(master_fx2);
        song.mixer.edit()[15].to_master = false;
        assert!(shown(&song, 14, &none) && shown(&song, 15, &none));

        let before = song.mixer.size();
        let _ = hidden_unused_inserts(&song, &BTreeSet::from([3]));
        assert_eq!(song.mixer.size(), before); // the option only looks

        let mut empty = Song::default();
        empty.mixer.clear();
        assert_eq!(hidden_unused_inserts(&empty, &BTreeSet::from([0, 4])), vec![false]);
    }

    // tests/Mixer221_190ngTests.inc: mixer221_190ng_kept_inserts_follow_the_delete +
    // mixer221_190ng_selection_after_delete; tests/Issues190nqTests.inc: the neighbourTrack half.
    #[test]
    fn mixer221_190ng_revealed_and_selection_after_delete() {
        let set = |v: &[i32]| -> BTreeSet<i32> { v.iter().copied().collect() };
        assert_eq!(revealed_after_delete(&set(&[3, 19]), &[19]), set(&[3]));
        assert_eq!(revealed_after_delete(&set(&[3, 19, 20]), &[19]), set(&[3, 19]));
        assert_eq!(revealed_after_delete(&set(&[2, 5, 7, 9]), &[5, 3]), set(&[2, 5, 7]));
        assert_eq!(revealed_after_delete(&set(&[4]), &[]), set(&[4]));

        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(20));
        song.channels = CowVector::from_vec(
            [8, 18].iter().map(|&t| ChannelDef { mixer_track: t, ..Default::default() }).collect(),
        );
        assert!(song.insert_in_use(18) && !song.insert_in_use(19));
        let none = BTreeSet::new();
        assert_eq!(selection_after_delete(&song, &none, 19, false), 19);
        assert_eq!(selection_after_delete(&song, &none, 19, true), 18);
        assert_eq!(selection_after_delete(&song, &set(&[19]), 19, true), 19);
        assert_eq!(selection_after_delete(&song, &none, 5, true), 0);
        assert_eq!(selection_after_delete(&song, &none, 99, false), 20);
    }

    // tests/Mixer186cTests.inc: mixer186c_delete_tracks_reroutes_feeders_and_skips_master,
    // mixer186c_delete_tracks_linked_playlist_tracks, mixer186c_keep_lost_links_option
    #[test]
    fn mixer186c_delete_tracks_reroutes_feeders_and_skips_master() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(8));
        // 1 -> 2 (only), 2 -> 5 and the Master; 3 -> 2 as a level-0 sidechain link (no signal)
        song.mixer.edit()[1].to_master = false;
        song.mixer.edit()[1].sends = vec![MixerSend { target: 2, level: 0.5, ..Default::default() }];
        song.mixer.edit()[2].sends = vec![MixerSend { target: 5, level: 1.0, ..Default::default() }];
        song.mixer.edit()[3].sends = vec![MixerSend { target: 2, level: 0.0, ..Default::default() }];
        song.mixer.edit()[4].name = "keep".into();

        assert_eq!(delete_tracks(&mut song, &[2, 0, 2, 99], LinkedPlaylistTracks::Unlink, false), 1);
        assert_eq!(song.mixer.size(), 9);
        // insert 1 now sends where insert 2 sent: insert 5 (now 4) and the Master, at its own send level
        assert!(song.mixer[1].to_master);
        assert_eq!(song.mixer[1].sends.len(), 1);
        assert_eq!(song.mixer[1].sends[0].target, 4);
        assert_eq!(song.mixer[1].sends[0].level, 0.5);
        assert!(song.mixer[2].sends.is_empty()); // the sidechain link to the deleted insert is gone
        assert_eq!(song.mixer[3].name, "keep");

        // several at once: one shift each, from the right
        song.mixer.edit()[5].name = "five".into();
        assert_eq!(delete_tracks(&mut song, &[1, 3], LinkedPlaylistTracks::Unlink, false), 2);
        assert_eq!(song.mixer[3].name, "five");
        assert_eq!(song.mixer.size(), 9);
    }

    #[test]
    fn mixer186c_delete_tracks_linked_playlist_tracks_and_lost_links() {
        use lynx_core::song::PlaylistTrack;
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(6));
        song.channels = CowVector::from_vec(
            [0, 3, 4].iter().map(|&t| ChannelDef { mixer_track: t, ..Default::default() }).collect(),
        );
        song.playlist_tracks = vec![
            PlaylistTrack { name: "Vox".into(), mode: PlaylistTrackMode::Audio, mixer_track: 2, ..Default::default() },
            PlaylistTrack { name: "Bass".into(), mode: PlaylistTrackMode::Instrument, channel: 1, mixer_track: 3, ..Default::default() },
            PlaylistTrack::default(),
            PlaylistTrack::default(),
        ];
        assert_eq!(playlist_tracks_linked_to(&song, &[2]), vec![0]);
        assert_eq!(playlist_tracks_linked_to(&song, &[3, 5]), vec![1]); // by the channel's insert
        assert!(playlist_tracks_linked_to(&song, &[4, 5]).is_empty());

        // "Unlink tracks and channels": the Playlist track stays, named, unassigned; the channel stays
        let mut unlink = song.clone();
        assert_eq!(delete_tracks(&mut unlink, &[2, 3], LinkedPlaylistTracks::Unlink, false), 2);
        assert_eq!(unlink.playlist_tracks[0].name, "Vox");
        assert_eq!(unlink.playlist_tracks[0].mode, PlaylistTrackMode::Unassigned);
        assert_eq!(unlink.playlist_tracks[1].name, "Bass");
        assert_eq!(unlink.playlist_tracks[1].mode, PlaylistTrackMode::Unassigned);
        assert_eq!(unlink.playlist_tracks[1].channel, -1);
        assert_eq!(unlink.playlist_tracks[1].mixer_track, -1);
        assert_eq!(unlink.channels.size(), 3);
        assert_eq!(unlink.channels[1].mixer_track, 0);
        assert_eq!(unlink.channels[2].mixer_track, 2);

        // "Delete tracks and channels": the Playlist tracks reset, the instrument track's channel goes
        let mut del = song.clone();
        assert_eq!(delete_tracks(&mut del, &[2, 3], LinkedPlaylistTracks::DeleteToo, false), 2);
        assert!(del.playlist_tracks[0].name.is_empty());
        assert_eq!(del.playlist_tracks[0].mode, PlaylistTrackMode::Unassigned);
        assert!(del.playlist_tracks[1].name.is_empty());
        assert_eq!(del.playlist_tracks[1].mode, PlaylistTrackMode::Unassigned);
        assert_eq!(del.channels.size(), 2);
        assert_eq!(del.channels[1].mixer_track, 2);

        // keepLostLinks: the sends into the deleted insert stay greyed, under its name
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(6));
        song.mixer.edit()[3].name = "Bus".into();
        song.mixer.edit()[1].sends = vec![MixerSend { target: 3, level: 0.7, ..Default::default() }];
        song.mixer.edit()[2].sends = vec![MixerSend { target: 3, level: 0.0, ..Default::default() }]; // a side-chain link
        let mut fl = song.clone(); // the option off (FL): the links go
        assert_eq!(delete_tracks(&mut fl, &[3], LinkedPlaylistTracks::Unlink, false), 1);
        assert!(fl.mixer[1].lost_sends.is_empty() && fl.mixer[2].lost_sends.is_empty());

        assert_eq!(delete_tracks(&mut song, &[3], LinkedPlaylistTracks::Unlink, true), 1);
        assert_eq!(song.mixer[1].lost_sends, vec![LostSend { to: "Bus".into(), level: 0.7 }]);
        assert_eq!(song.mixer[2].lost_sends, vec![LostSend { to: "Bus".into(), level: 0.0 }]);
        assert!(song.mixer[2].sends.is_empty());
        // reconnect to insert 4 at its level; not to itself; remove the rest
        assert!(!reconnect_lost_send(&mut song, 2, 0, 2));
        assert!(reconnect_lost_send(&mut song, 2, 0, 4));
        assert!(song.mixer[2].lost_sends.is_empty());
        assert_eq!(song.mixer[2].sends.len(), 1);
        assert_eq!(song.mixer[2].sends[0].target, 4);
        assert_eq!(song.mixer[2].sends[0].level, 0.0);
        remove_lost_sends(&mut song, 1, -1);
        assert!(song.mixer[1].lost_sends.is_empty());
        // an unnamed insert is kept by its default name
        song.mixer.edit()[4].name.clear();
        song.mixer.edit()[5].sends = vec![MixerSend { target: 4, level: 1.0, ..Default::default() }];
        assert_eq!(delete_tracks(&mut song, &[4], LinkedPlaylistTracks::Unlink, true), 1);
        assert_eq!(song.mixer[4].lost_sends.len(), 1);
        assert_eq!(song.mixer[4].lost_sends[0].to, "Insert 4");
    }

    // tests/Mixer186cTests.inc: mixer186c_groups_follow_the_playlist_and_arrange
    #[test]
    fn mixer186c_groups_follow_the_playlist_and_arrange() {
        use lynx_core::song::PlaylistTrack;
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(8));
        for t in 1..=8usize {
            song.mixer.edit()[t].name = format!("T{t}");
        }
        song.mixer.edit()[8].separator = true; // a mixer group of the user's own, on an unnamed insert
        let audio = |insert: i32, grouped: bool| PlaylistTrack {
            mode: PlaylistTrackMode::Audio,
            mixer_track: insert,
            grouped,
            ..Default::default()
        };
        // Playlist: [Drums header -> 5] [kick -> 3] [snare -> 6]   [Vox -> 2]   [Bass group: 7, 7 again]
        song.playlist_tracks = vec![audio(5, false), audio(3, true), audio(6, true), audio(2, false), audio(7, false), audio(7, true)];
        song.playlist_tracks[0].collapsed = true;

        assert_eq!(playlist_order_inserts(&song), vec![5, 3, 6, 2, 7]);
        let groups = playlist_group_inserts(&song);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].inserts, vec![5, 3, 6]);
        assert!(groups[0].collapsed);
        assert_eq!(groups[1].inserts, vec![7]);

        // 3, 5, 6 aren't side by side: no mixer group yet; nothing else is touched
        assert!(!follow_playlist_groups(&mut song) && song.mixer[8].separator && follows_playlist_groups(&song));

        // Arrange: 5, 3, 6, 2, 7 become inserts 1-5 (by name), the others keep their order after them
        let moved = arrange_like_playlist(&mut song);
        assert!(moved > 0);
        let names: Vec<&str> = (1..=8).map(|t| song.mixer[t].name.as_str()).collect();
        assert_eq!(names, vec!["T5", "T3", "T6", "T2", "T7", "T1", "T4", "T8"]);
        assert_eq!(song.playlist_tracks[0].mixer_track, 1);
        assert_eq!(song.playlist_tracks[2].mixer_track, 3);
        assert_eq!(song.playlist_tracks[5].mixer_track, 5);
        // the drums are a folded mixer group (separator on 1, closing separator on 4); T8 keeps its own
        assert!(song.mixer[1].separator && !song.mixer[2].separator && !song.mixer[3].separator && song.mixer[4].separator);
        assert!(song.mixer[1].folded && group_of(&song, 2) == vec![1, 2, 3]);
        assert!(song.mixer[8].separator && follows_playlist_groups(&song));

        // the Playlist header opens and the group breaks up: the mixer follows
        song.playlist_tracks[0].collapsed = false;
        assert!(!follows_playlist_groups(&song) && follow_playlist_groups(&mut song) && !song.mixer[1].folded);
        song.playlist_tracks[1].grouped = false;
        song.playlist_tracks[2].grouped = false;
        assert!(follow_playlist_groups(&mut song) && !song.mixer[1].separator && !song.mixer[4].separator && song.mixer[8].separator);
    }

    // tests/Rea146aTests.inc: rea146a_mixer_separators_groups_and_docks (the MixerOps half) and
    // tests/Rea149Tests.inc: rea149_create_group_names_unnamed_tracks.
    #[test]
    fn rea146a_separators_groups_and_docks() {
        let mut song = Song::make_default();
        song.mixer.resize(9, MixerTrack::default());
        song.mixer.edit()[4].colour = 0xFF112233;
        create_group(&mut song, &[3, 4, 5], 4);
        assert!(song.mixer[3].separator && song.mixer[6].separator && !song.mixer[4].separator && !song.mixer[5].separator);
        assert_eq!(song.mixer[3].colour, 0xFF112233);
        assert_eq!(song.mixer[5].colour, 0xFF112233);
        assert_eq!(song.mixer[2].colour, 0);
        assert_eq!(group_of(&song, 4), vec![3, 4, 5]);
        assert_eq!(group_of(&song, 7), vec![6, 7, 8]);
        assert_eq!(group_of(&song, 1), vec![1, 2]);
        assert!(group_of(&song, 0).is_empty());

        song.mixer.edit()[5].colour = 0xFF445566;
        assert_eq!(auto_color_group(&mut song, 5), 2);
        assert_eq!(song.mixer[3].colour, 0xFF445566);
        assert_eq!(song.mixer[6].colour, 0);

        set_separator(&mut song, &[0, 2], true);
        assert!(song.mixer[2].separator && !song.mixer[0].separator);
        assert_eq!(group_of(&song, 1), vec![1]);

        dock_tracks(&mut song, &[8], MixerDock::Left);
        dock_tracks(&mut song, &[1], MixerDock::Right);
        let order = display_order(&song);
        assert_eq!(order[0], 8);
        assert_eq!(order[1], 0);
        assert_eq!(*order.last().unwrap(), 1);
        assert_eq!(order.len(), song.mixer.size());
        assert_eq!(group_of(&song, 7), vec![6, 7]);

        // createGroup also names the unnamed selected tracks after the current one
        let mut song = Song::make_default();
        song.mixer.resize(8, MixerTrack::default());
        for t in song.mixer.edit().iter_mut() {
            t.name.clear();
        }
        song.mixer.edit()[4].name = "Drums".into();
        song.mixer.edit()[5].name = "Snare".into();
        create_group(&mut song, &[3, 4, 5], 4);
        assert_eq!(song.mixer[3].name, "Drums");
        assert_eq!(song.mixer[5].name, "Snare");
        assert!(song.mixer[6].name.is_empty());
    }

    // tests/Mixer177a4Tests.inc: mixer177a_b_gradient_colour_runs_from_the_first_to_the_last_selected_track
    #[test]
    fn mixer177a_gradient_colour() {
        assert_eq!(gradient_colour_step(0xffff0000, 0xff0000ff, 1, 4), 0xffaa0054);
        let mut song = Song::default();
        song.mixer.resize(8, MixerTrack::default());
        assert_eq!(gradient_colour(&mut song, &[5, 2, 3, 99], 0xff102030, 0xff405060), 3);
        assert_eq!(song.mixer[2].colour, 0xff102030);
        assert_eq!(song.mixer[5].colour, 0xff405060);
        assert_eq!(song.mixer[3].colour, gradient_colour_step(0xff102030, 0xff405060, 1, 3));
        assert_eq!(song.mixer[4].colour, 0);
        assert_eq!(gradient_colour(&mut song, &[4], 0xff102030, 0xff405060), 0);
    }

    // tests/Mixer177a2Tests.inc: mixer177a2_groups_fold_to_their_bus_or_a_tab
    #[test]
    fn mixer177a2_groups_fold_to_their_bus_or_a_tab() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(10));
        // no separator anywhere: nothing can fold (the whole block is not a group to fold)
        assert!(!can_fold(&song, 2) && !toggle_fold(&mut song, 2));
        assert!(fold_view(&song).iter().all(|&f| f == FoldShow::Strip));

        // drums 2-4 summed into 5 by "Create submix" (a group with its bus); 7-8 a plain group
        assert_eq!(create_submix(&mut song, &[2, 3, 4], 5, "Drums"), 3);
        create_group(&mut song, &[7, 8], 7);
        assert_eq!(group_of(&song, 3), vec![2, 3, 4, 5]);
        assert!(can_fold(&song, 3) && can_fold(&song, 8));
        assert_eq!(group_bus(&song, &group_of(&song, 3)), 5);
        assert_eq!(group_bus(&song, &group_of(&song, 7)), -1);
        assert_eq!(song.mixer[5].name, "Drums master");

        // folding from any member sets the flag on the group's first strip
        assert!(toggle_fold(&mut song, 4) && song.mixer[2].folded && is_folded(&song, 5));
        let view = fold_view(&song);
        assert_eq!(view[2], FoldShow::Hidden);
        assert_eq!(view[3], FoldShow::Hidden);
        assert_eq!(view[4], FoldShow::Hidden);
        assert_eq!(view[5], FoldShow::Strip);
        assert_eq!(view[1], FoldShow::Strip);
        assert_eq!(view[6], FoldShow::Strip);
        assert_eq!(view[7], FoldShow::Strip);

        assert!(toggle_fold(&mut song, 8)); // a group without a bus: a tab on its first strip
        let view = fold_view(&song);
        assert_eq!(view[7], FoldShow::Tab);
        assert_eq!(view[8], FoldShow::Hidden);
        assert_eq!(view[9], FoldShow::Strip);

        // a member with a second output: no longer a summing group, the drums fold to a tab
        song.set_route(3, 9, true, 1.0);
        assert_eq!(group_bus(&song, &group_of(&song, 3)), -1);
        let view = fold_view(&song);
        assert_eq!(view[2], FoldShow::Tab);
        assert_eq!(view[3], FoldShow::Hidden);
        assert_eq!(view[5], FoldShow::Hidden);

        // unfold all / fold all
        assert_eq!(fold_all(&mut song, false), 2);
        assert!(!song.mixer[2].folded && !song.mixer[7].folded);
        assert_eq!(fold_all(&mut song, true), 3); // (9-10: after the 7-8 group's closing separator)
        assert_eq!(fold_all(&mut song, true), 0);
        // the fold follows its group when inserts move (the flag is the first strip's)
        let mut selection = vec![2, 3, 4, 5];
        assert!(move_tracks(&mut song, &mut selection, -1));
        assert!(song.mixer[1].folded && is_folded(&song, 4));
    }

    // tests/MixerLatency165Tests.inc (the routing-menu half) + Mixfx170bTests.inc (switchSelectedRoute)
    // + tests/Q1b190rxTests.inc: q1b190rx_looping_routes.
    #[test]
    fn routing_menu_route_selected_switch_and_loops() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(6));
        assert_eq!(route_selected_to(&mut s, &[1, 2, 4], 4, RouteKind::Route), 2);
        assert!(s.routes(1, 4) && s.routes(2, 4) && s.mixer[1].to_master);
        assert!((s.route_level(1, 4) - 1.0).abs() < 1e-6);
        assert_eq!(route_selected_to(&mut s, &[1], 5, RouteKind::RouteOnly), 1);
        assert!(s.routes(1, 5) && !s.routes(1, 4) && !s.mixer[1].to_master);
        // sidechain: a level-0 send and the compressors of the destination listen
        let comp = EffectSlot { kind: EffectKind::Compressor, ..Default::default() };
        s.mixer.edit()[3].effects.push(comp);
        assert_eq!(route_selected_to(&mut s, &[2], 3, RouteKind::Sidechain), 1);
        assert!(s.routes(2, 3) && s.route_level(2, 3) == 0.0 && s.mixer[3].effects[0].sidechain == 2);
        assert!(s.routes(2, 4) && s.mixer[2].to_master);
        assert_eq!(route_selected_to(&mut s, &[2], 3, RouteKind::SidechainOnly), 1);
        assert!(s.routes(2, 3) && !s.routes(2, 4) && !s.mixer[2].to_master);
        assert_eq!(route_selected_to(&mut s, &[2], 0, RouteKind::Sidechain), 0); // the Master has no side input
        assert_eq!(route_selected_to(&mut s, &[5], 1, RouteKind::Route), 0); // a cycle is skipped (1 -> 5)
        assert!(!s.routes(5, 1));

        // this 6 -> selected 3, 4, 6
        let mut t = Song::default();
        t.mixer = CowVector::from_vec(Song::default_mixer(6));
        assert_eq!(route_to_selected(&mut t, 6, &[3, 4, 6], RouteKind::Route), 2);
        assert!(t.routes(6, 3) && t.routes(6, 4) && t.mixer[6].to_master);
        assert_eq!(route_to_selected(&mut t, 6, &[3], RouteKind::RouteOnly), 1);
        assert!(t.routes(6, 3) && !t.routes(6, 4) && !t.mixer[6].to_master);
        let comp = EffectSlot { kind: EffectKind::Compressor, ..Default::default() };
        t.mixer.edit()[2].effects.push(comp);
        assert_eq!(route_to_selected(&mut t, 6, &[2], RouteKind::SidechainOnly), 1);
        assert!(t.routes(6, 2) && t.route_level(6, 2) == 0.0 && !t.routes(6, 3) && t.mixer[2].effects[0].sidechain == 6);
        // nothing routable: the track keeps an output
        let mut u = Song::default();
        u.mixer = CowVector::from_vec(Song::default_mixer(3));
        u.set_route(1, 2, true, 1.0);
        assert_eq!(route_to_selected(&mut u, 2, &[1], RouteKind::RouteOnly), 0);
        assert!(u.mixer[2].to_master);

        // the route arrow: switch every selected route on, then off; cycles and the target itself skipped
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(5));
        assert_eq!(switch_selected_route(&mut song, &[1, 2, 3], 4, true), 3);
        for t in [1, 2, 3] {
            assert!(song.routes(t, 4));
        }
        assert!(song.routes(1, 0)); // a plain route keeps the Master
        assert_eq!(switch_selected_route(&mut song, &[1, 2, 3], 4, false), 3);
        for t in [1, 2, 3] {
            assert!(!song.routes(t, 4));
        }
        song.set_route(1, 2, true, 1.0);
        song.set_route(2, 4, true, 1.0);
        song.set_route(4, 5, true, 1.0);
        assert_eq!(looping_routes(&song, &[4], &[2]), vec![(4, 2)]);
        assert_eq!(looping_routes(&song, &[5], &[2]).len(), 1); // 5 is fed by 2 through 4
        assert!(looping_routes(&song, &[2], &[4]).is_empty()); // the route is there
        assert!(looping_routes(&song, &[3], &[2]).is_empty()); // a fine route
        assert!(looping_routes(&song, &[4], &[0]).is_empty()); // the Master is never a loop
        assert_eq!(looping_routes(&song, &[4, 3, 5], &[2]).len(), 2);
        assert_eq!(route_selected_to(&mut song, &[4], 2, RouteKind::Route), 0);
        // the target itself in the selection is skipped, a cycle is skipped (Mixfx170b)
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(5));
        song.set_route(4, 2, true, 1.0);
        assert_eq!(switch_selected_route(&mut song, &[1, 2, 4], 4, true), 1); // 2 -> 4 would close 4 -> 2 -> 4
        assert!(song.routes(1, 4) && !song.routes(2, 4));
    }

    // tests/MixerLatency165Tests.inc (the latency half) and the insert-count checks (round 190gw/190fl).
    #[test]
    fn manual_latency_reset_and_insert_counts() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(6));
        s.mixer.edit()[0].latency_ms = 3.0;
        s.mixer.edit()[1].latency_ms = 5.0;
        assert_eq!(reset_manual_latency(&mut s), 2);
        assert_eq!(s.mixer[0].latency_ms, 0.0);
        assert_eq!(reset_manual_latency(&mut s), 0);
        s.mixer.edit()[2].latency_ms = 1.0;
        assert_eq!(set_pdc_for_all_tracks(&mut s), 1);

        assert_eq!(insert_count(&s), 6);
        assert!(valid_insert_count(&s, 6) && valid_insert_count(&s, 500) && !valid_insert_count(&s, 5) && !valid_insert_count(&s, 501));
        assert_eq!(check_insert_multiple(&s, 0, false), InsertCheck::OutOfRange);
        assert_eq!(check_insert_multiple(&s, 1, false), InsertCheck::Ok);
        assert_eq!(check_insert_multiple(&s, room_for_inserts(&s), false), InsertCheck::Ok);
        assert_eq!(check_insert_multiple(&s, room_for_inserts(&s) + 1, false), InsertCheck::OutOfRange);
        assert_eq!(check_insert_multiple(&s, 0, true), InsertCheck::Ok); // adding 0 adds nothing
        assert_eq!(check_insert_multiple(&s, room_for_inserts(&s) + 1, true), InsertCheck::TooMany);
        assert_eq!(increase_inserts_to(&mut s, 6), 0);
        assert_eq!(increase_inserts_to(&mut s, 9), 3);
        assert_eq!(insert_count(&s), 9);
        assert_eq!(increase_inserts_to(&mut s, 3), 0); // below the current count: refused
        assert!(has_default_name(&s, 9) && !has_default_name(&s, 0) || s.mixer[0].name == "Master");
    }

    // tests/Mixer177a4Tests.inc: mixer177a_c_assign_and_unassign_audio_tracks +
    // mixer177a_d_assign_skips_inserts_with_a_track_as_fl
    #[test]
    fn mixer177a_assign_and_unassign_audio_tracks() {
        use lynx_core::song::{Clip, PlaylistTrack};
        let mut song = Song::default();
        song.mixer.resize(6, MixerTrack::default());
        song.mixer.edit()[2].name = "Bass".into();
        song.mixer.edit()[2].colour = 0xff3060a0;
        song.playlist_tracks = vec![PlaylistTrack { name: "Drums".into(), ..Default::default() }, PlaylistTrack::default()];
        song.playlist.push(Clip { track: 1, ..Default::default() }); // a clip on track 1: skipped

        assert_eq!(assign_new_audio_tracks(&mut song, &[3, 2, 0]), 2); // the Master is never assigned
        assert!(song.playlist_tracks.len() >= 4);
        assert_eq!(song.playlist_tracks[2].mode, PlaylistTrackMode::Audio);
        assert_eq!(song.playlist_tracks[2].mixer_track, 2);
        assert_eq!(song.playlist_tracks[2].name, "Bass");
        assert_eq!(song.playlist_tracks[2].colour, 0xff3060a0);
        assert_eq!(song.playlist_tracks[3].mixer_track, 3);
        assert_eq!(song.playlist_tracks[3].name, "Insert 3");
        assert_eq!(assign_new_audio_tracks(&mut song, &[2]), 0); // already linked

        assert_eq!(unassign_audio_tracks(&mut song, &[2, 4]), 1);
        assert_eq!(song.playlist_tracks[2].mode, PlaylistTrackMode::Unassigned);
        assert_eq!(song.playlist_tracks[2].mixer_track, -1);
        assert_eq!(song.playlist_tracks[2].name, "Bass"); // name and colour stay

        // an insert with a Playlist track (any mode), or whose only channel has an instrument track, is skipped
        let mut song = Song::default();
        song.mixer.resize(6, MixerTrack::default());
        song.channels = CowVector::from_vec(
            [1, 2, 2].iter().map(|&t| ChannelDef { mixer_track: t, ..Default::default() }).collect(),
        );
        song.playlist_tracks = vec![
            PlaylistTrack { mode: PlaylistTrackMode::Instrument, channel: 0, mixer_track: 5, ..Default::default() },
            PlaylistTrack { mode: PlaylistTrackMode::Instrument, channel: 1, mixer_track: 4, ..Default::default() },
            PlaylistTrack::default(),
        ];
        assert_eq!(assign_new_audio_tracks(&mut song, &[1, 2, 3, 4, 5]), 2);
        assert_eq!(song.playlist_tracks[2].mixer_track, 2);
        assert_eq!(song.playlist_tracks[2].mode, PlaylistTrackMode::Audio);
        assert_eq!(song.playlist_tracks.len(), 4);
        assert_eq!(song.playlist_tracks[3].mixer_track, 3);
    }

    // tests/Left167Tests.inc: left167_rendered_tracks_go_on_the_first_free_playlist_track
    // (the mixerops half: firstTrackFreeIn / placeRenderedFiles / insertDisplayName).
    #[test]
    fn left167_rendered_tracks_go_on_the_first_free_playlist_track() {
        use lynx_core::song::{Clip, ClipKind, PlaylistTrack, PPQ};
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(4));
        s.bpm = 120.0;
        s.patterns.push(Default::default());
        let clip = |track: i32, start: i64, length: i64| Clip { pattern: 0, track, start, length, ..Default::default() };
        s.playlist.push(clip(26, 0, PPQ * 4));
        s.playlist.push(clip(3, 0, PPQ * 4));
        assert_eq!(first_track_free_in(&s, 0, PPQ * 4), 0);
        assert_eq!(first_track_free_in(&s, PPQ * 4, PPQ * 8), 0);
        s.playlist.push(clip(0, PPQ * 2, PPQ * 4));
        assert_eq!(first_track_free_in(&s, 0, PPQ * 4), 1);
        let channels = s.channels.size() as i32;
        let file = |path: &str, frames: f64, rate: f64| RenderedFile { path: path.into(), frames, sample_rate: rate };
        let placed = place_rendered_files(
            &mut s,
            &[
                file("C:\\Users\\me\\Recorded\\recto.wav", 48000.0 * 4.0, 48000.0),
                file("/tmp/none.wav", 0.0, 48000.0),
                file("/tmp/two.flac", 44100.0 * 2.0, 44100.0),
            ],
            true,
            0,
        );
        assert_eq!(placed, 2); // the 0-frame file is skipped
        assert_eq!(s.channels.size() as i32, channels + 2);
        let ch = &s.channels[channels as usize];
        assert_eq!(ch.name, "recto");
        assert_eq!(ch.instrument, InstrumentKind::AudioClip);
        assert_eq!(ch.mixer_track, 0);
        assert_eq!(ch.sample_path, "C:\\Users\\me\\Recorded\\recto.wav");
        assert_eq!(s.channels[(channels + 1) as usize].name, "two");
        let clip = &s.playlist[3];
        assert_eq!(clip.kind, ClipKind::Audio);
        assert_eq!(clip.channel, channels);
        assert_eq!(clip.track, 1);
        assert_eq!(clip.start, 0);
        assert_eq!(clip.length, PPQ * 8); // 4 s at 120 BPM = 8 beats
        assert_eq!(s.playlist[4].track, 2);
        assert_eq!(s.playlist[4].length, PPQ * 4);
        assert!(s.playlist_tracks.len() <= 1 || s.playlist_tracks[1].name.is_empty());
        // a pattern render only adds the channel (nothing on the Playlist)
        assert_eq!(place_rendered_files(&mut s, &[file("/tmp/three.wav", 44100.0, 44100.0)], false, 0), 1);
        assert_eq!(s.channels[s.channels.size() - 1].name, "three");
        assert_eq!(s.playlist.size(), 5);
        // an instrument / audio track is never taken
        s.playlist_tracks.resize(6, PlaylistTrack::default());
        s.playlist_tracks[4].mode = PlaylistTrackMode::Audio;
        assert_eq!(first_track_free_in(&s, 0, PPQ * 4), 5);
        let empty = Song::default();
        assert_eq!(first_track_free_in(&empty, 0, 100), 0);
        assert_eq!(insert_display_name(&s, 0), "Master");
        assert_eq!(insert_display_name(&s, 2), "Insert 2");
        s.mixer.edit()[2].name = "Vocals".into();
        assert_eq!(insert_display_name(&s, 2), "Vocals");
    }

    // tests/WorkflowP2Tests.inc (the move half) + tests/Mixfx170bTests.inc: the index-based move
    // keeps the rows in use and automations follow the effect.
    #[test]
    fn move_effect_slot_keeps_rows_and_automations_follow() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(2));
        for kind in [EffectKind::Eq, EffectKind::Delay, EffectKind::Reverb] {
            song.mixer.edit()[1].effects.push(EffectSlot { kind, ..Default::default() });
        }
        let mut a = Automation::default();
        a.target = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 0, param: 3, ..Default::default() };
        song.automations = CowVector::from_vec(vec![a]);
        assert!(move_effect_slot(&mut song, 1, 0, 2));
        assert_eq!(song.mixer[1].effects[0].kind, EffectKind::Delay);
        assert_eq!(song.mixer[1].effects[2].kind, EffectKind::Eq);
        assert_eq!(song.automations[0].target.slot, 2);
        assert!(!move_effect_slot(&mut song, 1, 0, 5));
        assert!(!move_effect_slot(&mut song, 1, 1, 1));
        assert!(!move_effect_slot(&mut song, 9, 0, 1));

        // with rows in use (the Mixfx170b case): the moved effect takes the row it lands on
        let fx = &mut song.mixer.edit()[1].effects.edit();
        fx[0].row = 0;
        fx[1].row = 5;
        fx[2].row = 5; // (rows are made unique by effectRows: 0, 5, 6)
        assert!(move_effect_slot(&mut song, 1, 2, 0));
        assert_eq!(song.mixer[1].effects[0].kind, EffectKind::Eq);
        assert_eq!(lynx_core::song::mixerops::effect_rows(&song.mixer[1].effects), vec![0, 5, 6]);
        // automations source slots follow too (swapEffectSlots)
        assert!(song.automations[0].source.track == -1 || song.automations[0].target.slot == 0);
    }

    // tests/FlFacts190gwTests.inc (the openSampleInMasterEditor half).
    #[test]
    fn flfacts190gw_open_sample_in_master_editor() {
        let mut song = Song::make_default();
        song.mixer.edit()[0].effects.clear();
        let tone = open_sample_in_master_editor(&mut song, EffectKind::Newtone, "/x/Amount Too - Bass.wav");
        assert_eq!(tone, 0);
        assert_eq!(song.mixer[0].effects.size(), 1);
        assert_eq!(song.mixer[0].effects[0].kind, EffectKind::Newtone);
        assert_eq!(song.mixer[0].effects[0].sample_path, "/x/Amount Too - Bass.wav");
        song.mixer.edit()[0].effects.edit()[0].state = CowVector::from_vec(vec![1u8, 2, 3]);
        assert_eq!(open_sample_in_master_editor(&mut song, EffectKind::Newtone, "/x/other.wav"), 0);
        assert_eq!(song.mixer[0].effects.size(), 1); // the same slot is reused
        assert_eq!(song.mixer[0].effects[0].sample_path, "/x/other.wav");
        assert!(song.mixer[0].effects[0].state.is_empty()); // its earlier edits go
        let time = open_sample_in_master_editor(&mut song, EffectKind::Newtime, "/x/a.wav");
        assert_eq!(time, 1);
        assert_eq!(song.mixer[0].effects[1].kind, EffectKind::Newtime);
        assert_eq!(open_sample_in_master_editor(&mut song, EffectKind::Reverb, "/x/a.wav"), -1);
        assert_eq!(open_sample_in_master_editor(&mut song, EffectKind::Newtone, ""), -1);
        song.mixer.edit()[0].effects.clear();
        for _ in 0..lynx_core::song::MAX_EFFECT_SLOTS {
            song.mixer.edit()[0].effects.push(lynx_effect_registry::make_effect_slot(EffectKind::Reverb));
        }
        assert_eq!(open_sample_in_master_editor(&mut song, EffectKind::Newtone, "/x/a.wav"), -1); // the Master is full
    }

    #[test]
    fn issues190nq_neighbour_track_skips_hidden() {
        let none_hidden = |_| false;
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
}
