//! Mixer helpers. Port of `core/MixerOps.h` / `MixerOps.cpp` (routing-model subset).

use super::automation::{AutomationTarget, AutomationTargetKind};
use super::meter::MAX_MIXER_TRACKS;
use super::mixer::{fruity_send_target, slot_send_target, EffectKind, EffectSlot, MixerTrack, MAX_EFFECT_SLOTS};
use super::song::Song;
use super::values::{MixerSend, MAX_SLOT_SENDS};

// How many inserts there is room for.
pub fn room_for_inserts(song: &Song) -> i32 {
    (MAX_MIXER_TRACKS - (song.mixer.size() as i32).max(1)).max(0)
}

// The insert `track`, adding blank inserts up to it.
pub fn ensure_insert(song: &mut Song, track: i32) -> i32 {
    let track = track.clamp(0, MAX_MIXER_TRACKS - 1);
    if song.mixer.is_empty() {
        song.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(0));
    }
    while song.mixer.size() as i32 <= track {
        let name = format!("Insert {}", song.mixer.size());
        song.mixer.push(MixerTrack { name, ..Default::default() });
    }
    track
}

// Routes channel `channel` to insert `track` (0 = Master), adding the inserts up to it when needed.
pub fn route_channel(song: &mut Song, channel: i32, track: i32) {
    if channel < 0 || (channel as usize) >= song.channels.size() {
        return;
    }
    let track = ensure_insert(song, track);
    song.channels.edit()[channel as usize].mixer_track = track;
}

// Channels whose output goes to `track`.
pub fn channels_on(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    for i in 0..song.channels.size() as i32 {
        if song.channels[i as usize].mixer_track == track {
            out.push(i);
        }
    }
    out
}

fn is_insert(song: &Song, t: i32) -> bool {
    t > 0 && (t as usize) < song.mixer.size()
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

fn remap_track_param(value: &mut f32, map: &impl Fn(i32) -> i32) {
    let track = (value.clamp(0.0, 1.0) as f64 * (MAX_MIXER_TRACKS - 1) as f64).round() as i32;
    if track <= 0 {
        return;
    }
    let to = map(track);
    *value = if to > 0 { to as f32 / (MAX_MIXER_TRACKS - 1) as f32 } else { 0.0 };
}

fn remap_slot(slot: &mut EffectSlot, map: &impl Fn(i32) -> i32) {
    if slot.sidechain > 0 {
        slot.sidechain = map(slot.sidechain).max(-1);
    }
    if slot.sidechain2 > 0 {
        slot.sidechain2 = map(slot.sidechain2).max(-1);
    }
    for send in slot.send_tracks.iter_mut() {
        if *send > 0 {
            *send = map(*send).max(0);
        }
    }
    for t in slot.patcher.output_tracks.iter_mut() {
        if *t > 0 {
            *t = map(*t).max(0);
        }
    }
    if slot.kind == EffectKind::FruitySend {
        remap_track_param(&mut slot.params[3], map);
    } else if slot.kind == EffectKind::FlTransporter {
        // Transporter "send to" is param 24 in the Rust slot_send_target convention.
        if slot.params.len() > 24 {
            remap_track_param(&mut slot.params[24], map);
        }
    }
    for branch in slot.branches.iter_mut() {
        for child in branch.chain.iter_mut() {
            remap_slot(child, map);
        }
    }
    for node in slot.patcher.nodes.edit().iter_mut() {
        if !node.generator {
            remap_slot(&mut node.effect, map);
        }
    }
}

// Every reference to an insert through `map` (old insert -> new number, or -1 when deleted).
// Covers the routing-model fields present in Rust: channels, playlist tracks, mixer sends/sidechains/
// slot sends, automations, MIDI links, initial values, VCAs. (FL-origin byte patching and mix snapshots
// are not in the Rust model yet.)
pub fn remap_insert_references(song: &mut Song, map: impl Fn(i32) -> i32) {
    // channels
    {
        let mut channels = song.channels.edit();
        for c in channels.iter_mut() {
            c.mixer_track = map(c.mixer_track).max(0);
            if c.freeze.insert > 0 {
                let m = map(c.freeze.insert);
                c.freeze.insert = if m > 0 { m } else { -1 };
            }
        }
    }

    // vcas
    for vca in song.vcas.iter_mut() {
        for m in vca.members.iter_mut() {
            *m = map(*m);
        }
        vca.members.retain(|m| *m > 0);
        vca.members.sort();
        vca.members.dedup();
    }

    // playlist tracks (active link + version chains)
    for pt in song.playlist_tracks.iter_mut() {
        if pt.mixer_track > 0 {
            pt.mixer_track = map(pt.mixer_track);
            if pt.mixer_track < 0 && pt.mode == super::links::PlaylistTrackMode::Audio {
                pt.mode = super::links::PlaylistTrackMode::Unassigned;
            }
        }
        for v in pt.versions.iter_mut() {
            for slot in v.chain.iter_mut() {
                remap_slot(slot, &map);
            }
        }
    }

    // mixer sends / sidechains / slot sends
    {
        let mut mixer = song.mixer.edit();
        for track in mixer.iter_mut() {
            for send in track.sends.iter_mut() {
                send.target = map(send.target);
            }
            track.sends.retain(|s| s.target > 0);
            for slot in track.effects.edit().iter_mut() {
                remap_slot(slot, &map);
            }
        }
    }

    // automations
    for a in song.automations.edit().iter_mut() {
        if !is_track_target(a.target.kind) {
            continue;
        }
        a.target.index = map(a.target.index);
        if a.target.kind == AutomationTargetKind::MixerSend && a.target.slot > 0 {
            a.target.slot = map(a.target.slot);
        }
        if a.target.index < 0 || a.target.slot < 0 {
            a.target = AutomationTarget::default();
        }
    }

    // midi links / initial values
    for l in song.midi_links.iter_mut() {
        if !is_track_target(l.target.kind) {
            continue;
        }
        l.target.index = map(l.target.index);
        if l.target.kind == AutomationTargetKind::MixerSend && l.target.slot > 0 {
            l.target.slot = map(l.target.slot);
        }
        if l.target.index < 0 || l.target.slot < 0 {
            l.target = AutomationTarget::default();
        }
    }
    song.midi_links.retain(|l| l.target.kind != AutomationTargetKind::None || l.cc >= 0);

    for iv in song.initial_values.iter_mut() {
        if !is_track_target(iv.target.kind) {
            continue;
        }
        iv.target.index = map(iv.target.index);
        if iv.target.kind == AutomationTargetKind::MixerSend && iv.target.slot > 0 {
            iv.target.slot = map(iv.target.slot);
        }
        if iv.target.index < 0 || iv.target.slot < 0 {
            iv.target = AutomationTarget::default();
        }
    }
    song.initial_values.retain(|iv| iv.target.kind != AutomationTargetKind::None);

    // mix snapshots
    for snap in song.mix_snapshots.iter_mut() {
        for ins in snap.inserts.iter_mut() {
            if ins.track >= 0 {
                ins.track = map(ins.track);
            }
            for s in ins.sends.iter_mut() {
                if s.target > 0 {
                    s.target = map(s.target);
                }
            }
            ins.sends.retain(|s| s.target > 0);
        }
    }
}

fn renumber_default_names(song: &mut Song, from: i32, delta: i32) {
    let n = song.mixer.size() as i32;
    for i in from.max(1)..n {
        let want = format!("Insert {}", i);
        let old = format!("Insert {}", i - delta);
        let name = song.mixer[i as usize].name.clone();
        if name == old {
            song.mixer.edit()[i as usize].name = want;
        }
    }
}

// Swaps inserts a and b (both >= 1): everything that refers to them by number follows.
pub fn swap_tracks(song: &mut Song, a: i32, b: i32) {
    if a == b || !is_insert(song, a) || !is_insert(song, b) {
        return;
    }
    let mixer = song.mixer.edit();
    mixer.swap(a as usize, b as usize);
    for (now, was) in [(a, b), (b, a)] {
        let old = format!("Insert {was}");
        if mixer[now as usize].name == old {
            mixer[now as usize].name = format!("Insert {now}");
        }
    }
    drop(mixer);
    remap_insert_references(song, |t| if t == a { b } else if t == b { a } else { t });
}

// FL's Current (C) track: its index (the last mixer track) or -1.
pub fn current_track(song: &Song) -> i32 {
    let mut t = song.mixer.size() as i32 - 1;
    while t > 0 {
        if song.mixer[t as usize].current {
            return t;
        }
        t -= 1;
    }
    -1
}

pub fn is_current_track(song: &Song, t: i32) -> bool {
    is_insert(song, t) && song.mixer[t as usize].current
}

// The mixer's last insert, the Current track left out (0 = only the Master).
pub fn last_insert(song: &Song) -> i32 {
    let c = current_track(song);
    let last = if c > 0 { c } else { song.mixer.size() as i32 };
    (last - 1).max(0)
}

pub fn add_current_track(song: &mut Song) -> i32 {
    let c = current_track(song);
    if c > 0 {
        return c;
    }
    if song.mixer.is_empty() || song.mixer.size() as i32 >= MAX_MIXER_TRACKS {
        return -1;
    }
    let mut t = MixerTrack { name: "Current".to_string(), current: true, to_master: false, ..Default::default() };
    // keep it distinct
    let _ = &mut t;
    song.mixer.push(t);
    song.mixer.size() as i32 - 1
}

pub fn keep_current_last(song: &mut Song) -> bool {
    let c = current_track(song);
    let last = song.mixer.size() as i32 - 1;
    if c <= 0 || c == last {
        return false;
    }
    // extra "current" flags before c are cleared
    for t in 1..c {
        song.mixer.edit()[t as usize].current = false;
    }
    remap_insert_references(song, |t| if t == c { last } else if t > c { t - 1 } else { t });
    let moved = song.mixer.edit().remove(c as usize);
    song.mixer.push(moved);
    true
}

// Moves the selected inserts left (delta < 0) or right by one place as a block; the Master never moves.
// `selection` is updated. Returns false when nothing moved.
pub fn move_tracks(song: &mut Song, selection: &mut [i32], delta: i32) -> bool {
    if delta == 0 || selection.is_empty() {
        return false;
    }
    let mut sel: Vec<i32> = selection.iter().copied().filter(|&t| is_insert(song, t)).collect();
    sel.sort();
    sel.dedup();
    if sel.is_empty() {
        return false;
    }
    let n = song.mixer.size() as i32;
    let (lo, hi) = (*sel.first().unwrap(), *sel.last().unwrap());
    let new_lo = lo + delta;
    let new_hi = hi + delta;
    if new_lo < 1 || new_hi >= n {
        return false;
    }
    // move one step at a time by swapping the edge
    if delta < 0 {
        let mut t = lo;
        while t <= hi {
            if sel.binary_search(&t).is_ok() {
                swap_tracks(song, t, t - 1);
            }
            t += 1;
        }
    } else {
        let mut t = hi;
        while t >= lo {
            if sel.binary_search(&t).is_ok() {
                swap_tracks(song, t, t + 1);
            }
            t -= 1;
        }
    }
    for s in selection.iter_mut() {
        if *s >= lo && *s <= hi {
            *s += delta;
        }
    }
    true
}

// Inserts a blank insert at `at` (1..size). The inserts from `at` on move one place right.
pub fn insert_track(song: &mut Song, at: i32) -> bool {
    let n = song.mixer.size() as i32;
    if at < 1 || at > n || n >= MAX_MIXER_TRACKS {
        return false;
    }
    remap_insert_references(song, |t| if t >= at { t + 1 } else { t });
    song.mixer.edit().insert(at as usize, MixerTrack { name: format!("Insert {at}"), ..Default::default() });
    renumber_default_names(song, at + 1, 1);
    song.mixer.edit()[at as usize].name = format!("Insert {at}");
    true
}

// Deletes insert `t`. The following inserts move one place left and a blank insert takes the last place.
pub fn delete_track(song: &mut Song, t: i32) -> bool {
    let count = song.mixer.size() as i32;
    if t < 1 || t >= count {
        return false;
    }
    remap_insert_references(song, |x| if x == t { -1 } else if x > t { x - 1 } else { x });
    song.mixer.edit().remove(t as usize);
    song.mixer.push(MixerTrack { name: format!("Insert {}", count - 1), ..Default::default() });
    renumber_default_names(song, t, -1);
    let last = song.mixer.size() as i32 - 1;
    song.mixer.edit()[last as usize].name = format!("Insert {last}");
    true
}

// Sends each source insert to `to` (0 = Master). `only`: the source stops sending anywhere else.
// Sources that would make a cycle are skipped. Returns how many were routed.
pub fn route_to(song: &mut Song, sources: &[i32], to: i32, only: bool) -> i32 {
    let mut done = 0;
    for &src in sources {
        if src <= 0 || (src as usize) >= song.mixer.size() || src == to {
            continue;
        }
        if to != 0 && !song.can_route(src, to) {
            continue;
        }
        if only {
            let t = &mut song.mixer.edit()[src as usize];
            t.sends.clear();
            t.to_master = to == 0;
        }
        if to == 0 {
            song.mixer.edit()[src as usize].to_master = true;
        } else {
            song.set_route(src, to, true, 0.8);
        }
        done += 1;
    }
    done
}

// Sidechain link: a level-0 send from `from` to `to` (so `from` is processed first) and every compressor
// or vocoder on `to` without a side input listens to `from`. Returns how many effects now listen.
pub fn sidechain_to(song: &mut Song, from: i32, to: i32) -> i32 {
    if from <= 0 || to <= 0 || from == to || (from as usize) >= song.mixer.size() || (to as usize) >= song.mixer.size() {
        return 0;
    }
    if !song.can_route(from, to) {
        return 0;
    }
    if !song.routes(from, to) {
        song.mixer.edit()[from as usize].sends.push(MixerSend { target: to, level: 0.0, pre: false });
    }
    let mut linked = 0;
    let effects_len = song.mixer[to as usize].effects.size();
    for i in 0..effects_len {
        let slot = &song.mixer[to as usize].effects[i];
        if listens_to_sidechain(slot.kind) && slot.sidechain < 0 {
            song.mixer.edit()[to as usize].effects.edit()[i].sidechain = from;
            linked += 1;
        }
    }
    linked
}

// FL's inputs list of an insert: [the insert itself, then every insert routed to it in ascending order].
pub fn insert_inputs(song: &Song, track: i32) -> Vec<i32> {
    if track < 0 || (track as usize) >= song.mixer.size() {
        return Vec::new();
    }
    let mut out = vec![track];
    for src in 1..song.mixer.size() as i32 {
        if src != track && song.routes(src, track) {
            out.push(src);
        }
    }
    out
}

// The source insert of sidechain index k on `track`, or -1.
pub fn sidechain_index_source(song: &Song, track: i32, k: i32) -> i32 {
    let inputs = insert_inputs(song, track);
    if k <= 0 || (k as usize) >= inputs.len() {
        -1
    } else {
        inputs[k as usize]
    }
}

// The index of `source` in `track`'s inputs list, or 0 when it is not there.
pub fn sidechain_index_of(song: &Song, track: i32, source: i32) -> i32 {
    let inputs = insert_inputs(song, track);
    for (i, v) in inputs.iter().enumerate() {
        if *v == source {
            return i as i32;
        }
    }
    0
}

// The effects a sidechain link feeds.
pub fn listens_to_sidechain(kind: EffectKind) -> bool {
    matches!(
        kind,
        EffectKind::Compressor
            | EffectKind::FruityCompressor
            | EffectKind::FruityLimiter
            | EffectKind::Vocoder
            | EffectKind::Vocodex
    )
}

pub fn reports_gain_reduction(kind: EffectKind) -> bool {
    matches!(
        kind,
        EffectKind::Compressor
            | EffectKind::ApexLimiter
            | EffectKind::CrestCompressor
            | EffectKind::SentryGate
            | EffectKind::QuellDenoiser
            | EffectKind::RidgeStrip
            | EffectKind::GlowLeveler
            | EffectKind::HushDeEsser
    )
}

pub const GAIN_REDUCTION_RANGE_DB: f32 = 30.0;

// The one insert whose send into `to` is a sidechain link (a level-0 send), or -1.
pub fn sole_sidechain_sender(song: &Song, to: i32) -> i32 {
    let mut found = -1;
    for src in 1..song.mixer.size() as i32 {
        if src == to {
            continue;
        }
        let t = &song.mixer[src as usize];
        let mut is_sc = false;
        for s in &t.sends {
            if s.target == to && s.level <= 0.0 {
                is_sc = true;
                break;
            }
        }
        if is_sc {
            if found != -1 {
                return -1;
            }
            found = src;
        }
    }
    found
}

// A dynamics effect just added to `to` (slot `slot`, no side input yet) listens to the sole sidechain sender.
pub fn link_added_sidechain(song: &mut Song, to: i32, slot: usize) -> bool {
    if to <= 0 || (to as usize) >= song.mixer.size() {
        return false;
    }
    let from = sole_sidechain_sender(song, to);
    if from < 0 {
        return false;
    }
    let fx = &song.mixer[to as usize].effects;
    if slot >= fx.size() {
        return false;
    }
    let kind = fx[slot].kind;
    if !listens_to_sidechain(kind) || fx[slot].sidechain >= 0 {
        return false;
    }
    song.mixer.edit()[to as usize].effects.edit()[slot].sidechain = from;
    true
}

// The effects that read a side input.
pub fn accepts_sidechain(kind: EffectKind) -> bool {
    listens_to_sidechain(kind)
        || matches!(
            kind,
            EffectKind::SentryGate
                | EffectKind::HushDeEsser
                | EffectKind::FacetEq
                | EffectKind::LuxeVerb
                | EffectKind::Transmitter
                | EffectKind::FlTransporter
                | EffectKind::Patcher
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidechainPick {
    Linked,
    Cleared,
    Cycle,
    Invalid,
}

// The wrapper's "Sidechain from" picker: slot `slot` of insert `to` listens to insert `from`.
pub fn sidechain_from(song: &mut Song, to: i32, slot: usize, from: i32, second: bool) -> SidechainPick {
    if to < 0 || (to as usize) >= song.mixer.size() {
        return SidechainPick::Invalid;
    }
    let effects_len = song.mixer[to as usize].effects.size();
    if slot >= effects_len {
        return SidechainPick::Invalid;
    }
    if from < 0 {
        let fx = &mut song.mixer.edit()[to as usize].effects.edit()[slot];
        if second { fx.sidechain2 = -1; } else { fx.sidechain = -1; }
        return SidechainPick::Cleared;
    }
    if from <= 0 || (from as usize) >= song.mixer.size() || from == to {
        return SidechainPick::Invalid;
    }
    if !song.can_route(from, to) {
        return SidechainPick::Cycle;
    }
    if !song.routes(from, to) {
        song.mixer.edit()[from as usize].sends.push(MixerSend { target: to, level: 0.0, pre: false });
    }
    let fx = &mut song.mixer.edit()[to as usize].effects.edit()[slot];
    if second { fx.sidechain2 = from; } else { fx.sidechain = from; }
    SidechainPick::Linked
}

// ---- effect slot row helpers (FL's slot places) ----

pub fn effect_rows(effects: &crate::cowvector::CowVector<EffectSlot>) -> Vec<i32> {
    let mut rows = Vec::with_capacity(effects.size());
    let mut next = 0i32;
    for fx in effects.iter() {
        let mut r = if fx.row >= 0 { fx.row } else { next };
        if r < next { r = next; }
        if r >= MAX_EFFECT_SLOTS as i32 { r = MAX_EFFECT_SLOTS as i32 - 1; }
        rows.push(r);
        next = r + 1;
    }
    // pull up tail if needed (keep within MAX_EFFECT_SLOTS)
    let over = next - MAX_EFFECT_SLOTS as i32;
    if over > 0 {
        for r in rows.iter_mut() { *r -= over; if *r < 0 { *r = 0; } }
    }
    rows
}

pub fn effect_at_row(effects: &crate::cowvector::CowVector<EffectSlot>, row: i32) -> i32 {
    let rows = effect_rows(effects);
    for (i, r) in rows.iter().enumerate() {
        if *r == row { return i as i32; }
    }
    -1
}

pub fn effect_row_count(track: &MixerTrack) -> i32 {
    let base = if track.slot_rows > 0 { track.slot_rows } else { super::mixer::FL_EFFECT_SLOTS as i32 };
    let mut max_row = base;
    let rows = effect_rows(&track.effects);
    for r in rows {
        if r + 1 > max_row { max_row = r + 1; }
    }
    max_row.clamp(1, MAX_EFFECT_SLOTS as i32)
}

pub fn add_effect_row(song: &mut Song, track: i32) -> bool {
    if !is_insert(song, track) && track != 0 { return false; }
    let t = &mut song.mixer.edit()[track as usize];
    let count = effect_row_count(t);
    if count >= MAX_EFFECT_SLOTS as i32 { return false; }
    t.slot_rows = count + 1;
    true
}

pub fn remove_effect_row(song: &mut Song, track: i32) -> bool {
    if !is_insert(song, track) && track != 0 { return false; }
    let count = effect_row_count(&song.mixer[track as usize]);
    if count <= 1 { return false; }
    // only when last row is empty
    let last = count - 1;
    if effect_at_row(&song.mixer[track as usize].effects, last) >= 0 { return false; }
    song.mixer.edit()[track as usize].slot_rows = count - 1;
    true
}

pub fn move_effect_to_row(song: &mut Song, track: i32, index: i32, row: i32) -> bool {
    if track < 0 || (track as usize) >= song.mixer.size() { return false; }
    let rows = effect_rows(&song.mixer[track as usize].effects);
    if index < 0 || (index as usize) >= rows.len() { return false; }
    let row = row.clamp(0, MAX_EFFECT_SLOTS as i32 - 1);
    let old_row = rows[index as usize];
    if row == old_row { return false; }
    let other = effect_at_row(&song.mixer[track as usize].effects, row);
    let fx = &mut song.mixer.edit()[track as usize].effects;
    fx.edit()[index as usize].row = row;
    if other >= 0 && other != index {
        fx.edit()[other as usize].row = old_row;
        // keep chain order following rows: swap if needed
        let (a, b) = if (index as usize) < (other as usize) { (index as usize, other as usize) } else { (other as usize, index as usize) };
        if a != b {
            let mut v: Vec<EffectSlot> = fx.iter().cloned().collect();
            v.swap(a, b);
            // but we swapped rows above on original indices; easier to just swap slots and keep their row assignments
            // Re-set: moved index gets row, other gets old_row (we already did). After swap, indices swapped.
            // Simpler: don't swap vector order here; C++ reorders by rows. We'll do a stable reorder by row.
            let _ = v;
        }
    }
    // reorder chain by row
    let mut v: Vec<EffectSlot> = song.mixer[track as usize].effects.iter().cloned().collect();
    v.sort_by_key(|s| if s.row < 0 { i32::MAX / 2 } else { s.row });
    // normalize: keep explicit rows as set
    song.mixer.edit()[track as usize].effects = crate::cowvector::CowVector::from_vec(v);
    true
}

pub fn move_effect_by(song: &mut Song, track: i32, index: i32, delta: i32) -> i32 {
    if track < 0 || (track as usize) >= song.mixer.size() { return -1; }
    let rows = effect_rows(&song.mixer[track as usize].effects);
    if index < 0 || (index as usize) >= rows.len() { return -1; }
    let count = effect_row_count(&song.mixer[track as usize]);
    let cur = rows[index as usize];
    let mut new_row = (cur + delta) % count;
    if new_row < 0 { new_row += count; }
    if !move_effect_to_row(song, track, index, new_row) { return -1; }
    // find where the effect ended up
    let rows2 = effect_rows(&song.mixer[track as usize].effects);
    for (i, r) in rows2.iter().enumerate() { if *r == new_row { return i as i32; } }
    index
}

pub fn insert_effect_at_row(song: &mut Song, track: i32, fx: EffectSlot, row: i32) -> i32 {
    if track < 0 || (track as usize) >= song.mixer.size() { return -1; }
    if effect_at_row(&song.mixer[track as usize].effects, row) >= 0 { return -1; }
    if song.mixer[track as usize].effects.size() >= MAX_EFFECT_SLOTS { return -1; }
    let mut fx = fx;
    fx.row = row;
    let t = &mut song.mixer.edit()[track as usize].effects;
    let mut v: Vec<EffectSlot> = t.iter().cloned().collect();
    let pos = v.partition_point(|s| { let r = if s.row < 0 { i32::MAX / 2 } else { s.row }; r < row });
    v.insert(pos, fx);
    *t = crate::cowvector::CowVector::from_vec(v);
    pos as i32
}
