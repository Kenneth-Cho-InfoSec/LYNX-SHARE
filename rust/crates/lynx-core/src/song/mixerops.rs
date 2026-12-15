//! Mixer helpers. Port of `core/MixerOps.h` / `MixerOps.cpp` (routing-model subset, the track-menu
//! solo/mute/monitor laws and the effects-switch laws).

use super::automation::{AutomationTarget, AutomationTargetKind};
use super::meter::{MAX_MIXER_TRACKS, UNITY_FADER};
use super::mixer::{fruity_send_target, slot_send_target, EffectKind, EffectSlot, InputMonitor, MixerTrack, MAX_EFFECT_SLOTS};
use super::song::Song;
use super::values::{MixerSend, TrackEq, MAX_SLOT_SENDS};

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

    // mix snapshots (MixSnapshots.h remap: deleted inserts and their sends go, order by track)
    super::mixsnapshots::remap(song, &map);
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

// ---- FL's mixer track menu: solo / mute / monitoring (REA round 143, 190kn, 190qh) ----

/// "Solo selected track(s)" (S) and "Alt solo selected track(s)" (Alt+S): the targets play with their
/// path to Master; the alt solo also keeps the tracks that feed them. Again on the same solo clears it;
/// one kind on the other kind switches to it.
pub fn solo_selected(song: &mut Song, targets: &[i32], alt: bool) {
    let n = song.mixer.size() as i32;
    let t: Vec<i32> = targets.iter().copied().filter(|&x| x > 0 && x < n).collect();
    if t.is_empty() {
        return;
    }
    let fed = |song: &Song, to: i32| (1..n).any(|src| src != to && song.routes(src, to));
    // FL: "soloed" = every target soloed; "alt state" = every target soloed with its sources heard
    // (no source: both kinds are the same there)
    let (mut soloed, mut alt_state, mut any_sources) = (true, true, false);
    for &x in &t {
        let m = &song.mixer[x as usize];
        let sources = fed(song, x);
        any_sources = any_sources || sources;
        soloed = soloed && m.solo;
        alt_state = alt_state && m.solo && (m.solo_sources || !sources);
    }
    let solo = if alt { !(soloed && alt_state) } else { (alt_state && any_sources) || !soloed };
    let tracks = song.mixer.edit();
    for i in 1..tracks.len() {
        let on = solo && t.contains(&(i as i32));
        tracks[i].solo = on;
        if on {
            tracks[i].solo_sources = alt;
        }
    }
}

/// "Unmute All": every insert unmuted and every solo cleared; a track with its state locked keeps its mute.
pub fn unmute_all(song: &mut Song) {
    let tracks = song.mixer.edit();
    for m in tracks.iter_mut().skip(1) {
        if !m.lock_state {
            m.muted = false;
        }
        m.solo = false;
    }
    if !tracks.is_empty() && !tracks[0].lock_state {
        tracks[0].muted = false;
    }
}

pub fn any_solo(song: &Song) -> bool {
    song.mixer.iter().skip(1).any(|m| m.solo)
}

/// A locked mute doesn't count: the action leaves it.
pub fn any_mute(song: &Song) -> bool {
    song.mixer.iter().any(|m| m.muted && !m.lock_state)
}

/// What "Un-solo all / restore" and "Un-mute all / restore" remember (round 190qh).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwitchMemory {
    pub entries: Vec<SwitchEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SwitchEntry {
    pub track: i32,
    pub name: String,
    pub solo_sources: bool, // (solos: FL's alt solo)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchRestore {
    Nothing,
    Cleared,
    Restored,
}

fn still_there(song: &Song, e: &SwitchEntry) -> bool {
    e.track >= 0 && (e.track as usize) < song.mixer.size() && song.mixer[e.track as usize].name == e.name
}

/// The remembered entries that would come back now (an insert counts only while it keeps its place and name).
pub fn can_restore(song: &Song, memory: &SwitchMemory) -> bool {
    memory.entries.iter().any(|e| still_there(song, e))
}

/// With a solo on, clears every one and remembers them; with none on, brings the remembered ones back.
pub fn unsolo_all_or_restore(song: &mut Song, memory: &mut SwitchMemory) -> SwitchRestore {
    if any_solo(song) {
        memory.entries.clear();
        let tracks = song.mixer.edit();
        for (i, m) in tracks.iter_mut().enumerate().skip(1) {
            if m.solo {
                memory.entries.push(SwitchEntry { track: i as i32, name: m.name.clone(), solo_sources: m.solo_sources });
                m.solo = false;
            }
        }
        return SwitchRestore::Cleared;
    }
    let mut any = false;
    for e in &memory.entries {
        if e.track > 0 && still_there(song, e) {
            let m = &mut song.mixer.edit()[e.track as usize];
            m.solo = true;
            m.solo_sources = e.solo_sources;
            any = true;
        }
    }
    memory.entries.clear();
    if any { SwitchRestore::Restored } else { SwitchRestore::Nothing }
}

/// Mutes: the inserts and the Master; a track whose state is locked keeps its mute, as FL's Unmute All.
pub fn unmute_all_or_restore(song: &mut Song, memory: &mut SwitchMemory) -> SwitchRestore {
    if any_mute(song) {
        memory.entries.clear();
        let tracks = song.mixer.edit();
        for (i, m) in tracks.iter_mut().enumerate() {
            if m.muted && !m.lock_state {
                memory.entries.push(SwitchEntry { track: i as i32, name: m.name.clone(), solo_sources: true });
                m.muted = false;
            }
        }
        return SwitchRestore::Cleared;
    }
    let mut any = false;
    for e in &memory.entries {
        if still_there(song, e) && !song.mixer[e.track as usize].lock_state {
            song.mixer.edit()[e.track as usize].muted = true;
            any = true;
        }
    }
    memory.entries.clear();
    if any { SwitchRestore::Restored } else { SwitchRestore::Nothing }
}

/// "Input monitoring on/off" for one track: Off -> On; On -> the mode it had before (`before`, kept by the
/// caller; When armed for an insert without one, Off for the Master).
pub fn toggled_monitor(song: &Song, track: i32, before: InputMonitor) -> InputMonitor {
    if track < 0 || (track as usize) >= song.mixer.size() {
        return InputMonitor::Off;
    }
    let now = song.mixer[track as usize].monitor;
    if track == 0 {
        // the Master has no arm: its input plays unless monitoring is off
        return if now == InputMonitor::Off { InputMonitor::On } else { InputMonitor::Off };
    }
    if now != InputMonitor::On {
        return InputMonitor::On;
    }
    if before == InputMonitor::On { InputMonitor::WhenArmed } else { before }
}

/// The same effect slot's LED on several selected inserts: `on` is the state the clicked slot takes; every
/// target insert with an effect in the mixer slot `row` takes it too (a locked slot keeps its state).
pub fn set_slot_enabled_on(song: &mut Song, tracks: &[i32], row: i32, on: bool) {
    for &t in tracks {
        if t < 0 || (t as usize) >= song.mixer.size() {
            continue;
        }
        let rows = effect_rows(&song.mixer[t as usize].effects);
        let fx = song.mixer.edit()[t as usize].effects.edit();
        for i in 0..fx.len().min(rows.len()) {
            if rows[i] == row && !fx[i].lock_state {
                fx[i].enabled = on;
            }
        }
    }
}

/// Shift+click "Lock/Unlock State" on the track's mute/solo LED.
pub fn toggle_lock_state(song: &mut Song, track: i32) {
    if track >= 0 && (track as usize) < song.mixer.size() {
        let m = &mut song.mixer.edit()[track as usize];
        m.lock_state = !m.lock_state;
    }
}

/// Ctrl/Alt+click the slot LED = "Solo/Unsolo" the slot: only this effect of the insert stays on; again on a
/// soloed slot turns every effect of it on. A slot with its state locked keeps its state and doesn't count.
pub fn solo_slot(song: &mut Song, track: i32, index: i32) {
    if track < 0 || (track as usize) >= song.mixer.size() {
        return;
    }
    let fx = &song.mixer[track as usize].effects;
    if index < 0 || (index as usize) >= fx.size() {
        return;
    }
    let mut soloed = fx[index as usize].enabled;
    for (i, s) in fx.iter().enumerate() {
        if i as i32 != index && s.enabled && !s.lock_state {
            soloed = false;
        }
    }
    let fx = song.mixer.edit()[track as usize].effects.edit();
    for (i, s) in fx.iter_mut().enumerate() {
        if !s.lock_state || i as i32 == index {
            s.enabled = soloed || i as i32 == index;
        }
    }
}

/// Shift+click on the slot LED = "Lock/Unlock State" (round 190ld).
pub fn toggle_slot_lock(song: &mut Song, track: i32, index: i32) {
    if track < 0 || (track as usize) >= song.mixer.size() {
        return;
    }
    let fx = song.mixer.edit()[track as usize].effects.edit();
    if index >= 0 && (index as usize) < fx.len() {
        let s = &mut fx[index as usize];
        s.lock_state = !s.lock_state;
    }
}

// ---- effect slot removal, keeping the FL slot places ----

fn tidy_rows(fx: &mut [EffectSlot]) {
    if fx.iter().enumerate().all(|(i, s)| s.row == i as i32 || s.row == -1) {
        for s in fx {
            s.row = -1;
        }
    }
}

/// Removes effect `index`; the others keep their rows (FL leaves the slot empty).
pub fn remove_effect_keep_rows(song: &mut Song, track: i32, index: i32) {
    if track < 0
        || (track as usize) >= song.mixer.size()
        || index < 0
        || (index as usize) >= song.mixer[track as usize].effects.size()
    {
        return;
    }
    let mut rows = effect_rows(&song.mixer[track as usize].effects);
    song.remove_effect_slot(track, index);
    rows.remove(index as usize);
    let fx = song.mixer.edit()[track as usize].effects.edit();
    for (i, s) in fx.iter_mut().enumerate() {
        s.row = rows[i];
    }
    tidy_rows(fx);
}

/// Removes every effect of `kind` from every mixer track, each slot left empty. Returns how many were removed.
pub fn remove_effects_of_kind(song: &mut Song, kind: EffectKind) -> i32 {
    let mut removed = 0;
    for t in 0..song.mixer.size() as i32 {
        for i in (0..song.mixer[t as usize].effects.size() as i32).rev() {
            if song.mixer[t as usize].effects[i as usize].kind == kind {
                remove_effect_keep_rows(song, t, i);
                removed += 1;
            }
        }
    }
    removed
}

// ---- the insert's effects switch (the plug icon) ----

pub fn set_all_effects_enabled(song: &mut Song, track: i32, enabled: bool) {
    if track >= 0 && (track as usize) < song.mixer.size() {
        for fx in song.mixer.edit()[track as usize].effects.edit() {
            fx.enabled = enabled;
        }
    }
}

pub fn any_effect_enabled(song: &Song, track: i32) -> bool {
    track >= 0
        && (track as usize) < song.mixer.size()
        && song.mixer[track as usize].effects.iter().any(|s| s.enabled)
}

/// An out-of-range track reads as on, as in the C++.
pub fn effects_on(song: &Song, track: i32) -> bool {
    track < 0 || (track as usize) >= song.mixer.size() || song.mixer[track as usize].effects_on
}

pub fn set_effects_on(song: &mut Song, track: i32, on: bool) {
    if track >= 0 && (track as usize) < song.mixer.size() {
        song.mixer.edit()[track as usize].effects_on = on;
    }
}

/// Whether the insert's effects play: the switch on and at least one slot on.
pub fn effects_playing(song: &Song, track: i32) -> bool {
    effects_on(song, track) && any_effect_enabled(song, track)
}

/// For a format without the switch: every slot of an insert whose switch is off is switched off and the
/// switch on again, so the file sounds as LYNX plays it. Returns the inserts it changed.
pub fn fold_effects_switch(song: &mut Song) -> Vec<i32> {
    let mut changed = Vec::new();
    for t in 0..song.mixer.size() {
        if !song.mixer[t].effects_on {
            let track = &mut song.mixer.edit()[t];
            if !track.effects.is_empty() {
                for fx in track.effects.edit() {
                    fx.enabled = false;
                }
            }
            track.effects_on = true;
            changed.push(t as i32);
        }
    }
    changed
}

pub fn any_effects_switched_off(song: &Song) -> bool {
    song.mixer.iter().any(|t| !t.effects_on)
}

// ---- reset / routing ----

/// "Reset selected track(s) to default": level, pan, stereo separation, phase, swap and EQ back to the
/// defaults, mute and solo off, every effect removed, the name and colour back to the defaults; routing stays.
pub fn reset_to_default(song: &mut Song, tracks: &[i32]) {
    for &t in tracks {
        if t < 0 || (t as usize) >= song.mixer.size() {
            continue;
        }
        {
            let m = &mut song.mixer.edit()[t as usize];
            m.volume = UNITY_FADER;
            m.pan = 0.0;
            m.stereo = 0.0;
            m.invert_phase = false;
            m.swap_channels = false;
            m.eq = TrackEq::default();
            m.muted = false;
            m.solo = false;
        }
        for i in (0..song.mixer[t as usize].effects.size() as i32).rev() {
            remove_effect_keep_rows(song, t, i);
        }
        let m = &mut song.mixer.edit()[t as usize];
        m.chain_blend = 1.0;
        m.name.clear();
        m.colour = 0;
        m.slot_rows = 0;
    }
}

/// "Reset selected track(s) routing": each insert sends only to the Master again, at full level.
pub fn reset_routing(song: &mut Song, tracks: &[i32]) {
    for &t in tracks {
        if t > 0 && (t as usize) < song.mixer.size() {
            let m = &mut song.mixer.edit()[t as usize];
            m.sends.clear();
            m.lost_sends.clear();
            m.to_master = true;
            m.master_level = 1.0;
        }
    }
}

/// "Unroute tracks routed to the selected track(s)": the sends into them are removed (an insert left with no
/// output goes to the Master). Returns how many sends were removed.
pub fn unroute_into(song: &mut Song, tracks: &[i32]) -> i32 {
    let mut removed = 0;
    for from in 1..song.mixer.size() {
        let m = &mut song.mixer.edit()[from];
        for &t in tracks {
            if t == from as i32 {
                continue;
            }
            if t == 0 && m.to_master && !m.sends.is_empty() {
                m.to_master = false; // (it still goes somewhere else)
                removed += 1;
            }
            let before = m.sends.len();
            m.sends.retain(|s| s.target != t);
            removed += (before - m.sends.len()) as i32;
        }
        if m.sends.is_empty() && !m.to_master {
            m.to_master = true;
        }
    }
    removed
}

/// "Select › Tracks this one is routed to" (0 = Master counts as a destination).
pub fn destinations_of(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    if track <= 0 || (track as usize) >= song.mixer.size() {
        return out;
    }
    let m = &song.mixer[track as usize];
    if m.to_master {
        out.push(0);
    }
    for s in &m.sends {
        if !out.contains(&s.target) {
            out.push(s.target);
        }
    }
    out.sort_unstable();
    out
}

/// "Select › Tracks routed to this one".
pub fn sources_of(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    for from in 1..song.mixer.size() as i32 {
        if from != track && song.routes(from, track) {
            out.push(from);
        }
    }
    out
}

/// One step `k` of `n` of a colour gradient from `from` to `to` (FL's integer blend).
pub fn gradient_colour_step(from: u32, to: u32, k: i32, n: i32) -> u32 {
    if n < 2 {
        return from;
    }
    let amount = (k << 8) / (n - 1); // FL: shl 8, idiv
    let mut out: u32 = 0xff00_0000;
    for shift in [0u32, 8, 16] {
        let a = ((from >> shift) & 0xff) as i32;
        let b = ((to >> shift) & 0xff) as i32;
        // FL blends with pmulhw on (b - a) * 16 and amount * 16: the high word, an arithmetic shift (floor)
        let c = a + (((b - a) * 16 * (amount * 16)) >> 16);
        out |= (c.clamp(0, 255) as u32) << shift;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cowvector::CowVector;

    fn mixer_song(inserts: i32) -> Song {
        let mut s = Song::make_default();
        s.mixer = CowVector::from_vec(Song::default_mixer(inserts));
        s
    }

    fn slot(track: usize, song: &mut Song) -> &mut EffectSlot {
        &mut song.mixer.edit()[track].effects.edit()[0]
    }

    #[test]
    fn unmute_all_clears_mutes_and_solos_but_keeps_locked_tracks() {
        // Details190knTests.inc: FL's mute-switch modifiers
        let mut song = mixer_song(4);
        song.mixer.edit()[1].muted = true;
        song.mixer.edit()[2].muted = true;
        song.mixer.edit()[2].lock_state = true; // FL: a locked track keeps its state
        song.mixer.edit()[3].solo = true;
        unmute_all(&mut song);
        assert!(!song.mixer[1].muted);
        assert!(song.mixer[2].muted);
        assert!(!song.mixer[3].solo);
        toggle_lock_state(&mut song, 2);
        assert!(!song.mixer[2].lock_state);
        unmute_all(&mut song);
        assert!(!song.mixer[2].muted);
        toggle_lock_state(&mut song, 99); // (out of range: nothing)
    }

    #[test]
    fn unsolo_unmute_restore() {
        // MixerQol190qhTests.inc: "Un-solo all / restore" remembers, a renamed insert is not brought back
        let mut s = mixer_song(5);
        s.mixer.edit()[2].solo = true;
        s.mixer.edit()[4].solo = true;
        s.mixer.edit()[4].solo_sources = false; // (FL's plain solo, kept by the restore)
        let mut solos = SwitchMemory::default();
        assert!(any_solo(&s) && !can_restore(&s, &solos));
        assert_eq!(unsolo_all_or_restore(&mut s, &mut solos), SwitchRestore::Cleared);
        assert!(!any_solo(&s) && can_restore(&s, &solos));
        assert_eq!(unsolo_all_or_restore(&mut s, &mut solos), SwitchRestore::Restored);
        assert!(s.mixer[2].solo && s.mixer[4].solo && s.mixer[2].solo_sources && !s.mixer[4].solo_sources && !s.mixer[3].solo);
        assert!(!can_restore(&s, &solos)); // (used up: the next press clears again)
        unsolo_all_or_restore(&mut s, &mut solos);
        s.mixer.edit()[4].name = "Other".to_string();
        assert_eq!(unsolo_all_or_restore(&mut s, &mut solos), SwitchRestore::Restored);
        assert!(s.mixer[2].solo && !s.mixer[4].solo);
        assert_eq!(unsolo_all_or_restore(&mut s, &mut solos), SwitchRestore::Cleared);
        assert_eq!(unsolo_all_or_restore(&mut s, &mut solos), SwitchRestore::Restored);
        s.mixer.edit()[2].solo = false;
        assert_eq!(unsolo_all_or_restore(&mut s, &mut solos), SwitchRestore::Nothing);

        // mutes: the Master too; a locked mute stays and doesn't count
        s.mixer.edit()[0].muted = true;
        s.mixer.edit()[3].muted = true;
        s.mixer.edit()[5].muted = true;
        s.mixer.edit()[5].lock_state = true;
        assert!(any_mute(&s));
        let mut mutes = SwitchMemory::default();
        assert_eq!(unmute_all_or_restore(&mut s, &mut mutes), SwitchRestore::Cleared);
        assert!(!s.mixer[0].muted && !s.mixer[3].muted && s.mixer[5].muted && !any_mute(&s));
        assert_eq!(unmute_all_or_restore(&mut s, &mut mutes), SwitchRestore::Restored);
        assert!(s.mixer[0].muted && s.mixer[3].muted && s.mixer[5].muted && !s.mixer[1].muted);
    }

    #[test]
    fn input_monitoring_and_slot_led_on_a_selection() {
        // MixerQol190qhTests.inc
        let mut s = mixer_song(3);
        s.mixer.edit()[2].monitor = InputMonitor::Automatic;
        assert_eq!(toggled_monitor(&s, 2, InputMonitor::WhenArmed), InputMonitor::On);
        s.mixer.edit()[2].monitor = InputMonitor::On;
        assert_eq!(toggled_monitor(&s, 2, InputMonitor::Automatic), InputMonitor::Automatic);
        assert_eq!(toggled_monitor(&s, 2, InputMonitor::On), InputMonitor::WhenArmed);
        s.mixer.edit()[2].monitor = InputMonitor::Off;
        assert_eq!(toggled_monitor(&s, 2, InputMonitor::WhenArmed), InputMonitor::On);
        s.mixer.edit()[0].monitor = InputMonitor::On;
        assert_eq!(toggled_monitor(&s, 0, InputMonitor::WhenArmed), InputMonitor::Off);
        s.mixer.edit()[0].monitor = InputMonitor::Off;
        assert_eq!(toggled_monitor(&s, 0, InputMonitor::WhenArmed), InputMonitor::On);
        assert_eq!(toggled_monitor(&s, 9, InputMonitor::On), InputMonitor::Off);

        // slot 1 on inserts 1-3 (insert 2 without a slot 1, insert 3's locked)
        for t in [1usize, 2, 3] {
            s.mixer.edit()[t].effects.push(EffectSlot::default());
            if t != 2 {
                s.mixer.edit()[t].effects.push(EffectSlot::default());
            }
        }
        s.mixer.edit()[3].effects.edit()[1].lock_state = true;
        set_slot_enabled_on(&mut s, &[1, 2, 3, 99], 1, false);
        assert!(!s.mixer[1].effects[1].enabled && s.mixer[3].effects[1].enabled);
        assert!(s.mixer[1].effects[0].enabled && s.mixer[2].effects[0].enabled);
    }

    #[test]
    fn slot_solo_keeps_one_effect_then_turns_all_back_on() {
        // Details190knTests.inc
        let mut song = mixer_song(1);
        for _ in 0..3 {
            song.mixer.edit()[1].effects.push(EffectSlot::default());
        }
        song.mixer.edit()[1].effects.edit()[2].enabled = false;
        solo_slot(&mut song, 1, 1);
        let e = |song: &Song, i: usize| song.mixer[1].effects[i].enabled;
        assert!(!e(&song, 0) && e(&song, 1) && !e(&song, 2));
        solo_slot(&mut song, 1, 1); // again on the soloed slot: all on (FL's unsolo)
        assert!(e(&song, 0) && e(&song, 1) && e(&song, 2));
        solo_slot(&mut song, 1, 0);
        assert!(e(&song, 0) && !e(&song, 1));
        solo_slot(&mut song, 1, 7); // (no such slot)
        solo_slot(&mut song, 9, 0); // (no such track)
        assert!(e(&song, 0));
        // a locked slot keeps its state and doesn't count for "only this one on"
        toggle_slot_lock(&mut song, 1, 2);
        assert!(song.mixer[1].effects[2].lock_state);
        toggle_slot_lock(&mut song, 1, 2);
        assert!(!song.mixer[1].effects[2].lock_state);
    }

    #[test]
    fn mixer_alt_solo() {
        // Rea167lTests.inc §4: 1 -> 2 -> Master; 3 -> Master
        let mut song = mixer_song(4);
        song.mixer.edit()[1].to_master = false;
        song.mixer.edit()[1].sends = vec![MixerSend { target: 2, level: 1.0, pre: false }];
        solo_selected(&mut song, &[2], false);
        assert!(song.mixer[2].solo && !song.mixer[2].solo_sources && !song.mixer[1].solo);
        let heard = song.solo_audible();
        assert!(heard[2] && !heard[1] && !heard[3]);
        solo_selected(&mut song, &[2], true); // Alt+S: the feeding track is heard too
        let heard = song.solo_audible();
        assert!(song.mixer[2].solo && song.mixer[2].solo_sources && heard[1] && heard[2] && !heard[3]);
        solo_selected(&mut song, &[2], false); // S on an alt solo: back to the plain one
        assert!(song.mixer[2].solo && !song.mixer[2].solo_sources);
        solo_selected(&mut song, &[2], false); // S again: no solo
        assert!(!song.mixer[2].solo);
        solo_selected(&mut song, &[2], true); // Alt+S twice: alt solo, then none
        assert!(song.mixer[2].solo && song.mixer[2].solo_sources);
        solo_selected(&mut song, &[2], true);
        assert!(!song.mixer[2].solo);
        // a track nothing feeds: S again clears it (both kinds are the same there)
        solo_selected(&mut song, &[3], true);
        solo_selected(&mut song, &[3], false);
        assert!(!song.mixer[3].solo);
        // soloing others clears the old solo
        solo_selected(&mut song, &[2], false);
        solo_selected(&mut song, &[3, 2], false);
        assert!(song.mixer[3].solo && song.mixer[2].solo && !song.mixer[2].solo_sources);
    }

    #[test]
    fn effects_switch_bypasses_the_chain_and_keeps_the_slots() {
        // MixFx190toTests.inc (model part): the switch off keeps every slot's own switch
        let mut s = mixer_song(1);
        s.mixer.edit()[1].effects.push(EffectSlot::default());
        let mut off = EffectSlot::default();
        off.enabled = false;
        s.mixer.edit()[1].effects.push(off);
        assert!(s.mixer[1].effects_on && effects_on(&s, 1) && effects_playing(&s, 1));
        set_effects_on(&mut s, 1, false);
        assert!(s.mixer[1].effects[0].enabled && !s.mixer[1].effects[1].enabled && !effects_playing(&s, 1));
        assert!(any_effect_enabled(&s, 1));
        // out-of-range reads as on / nothing enabled
        assert!(effects_on(&s, 99) && !any_effect_enabled(&s, 99));

        // folded: the same sound as every slot switched off (0.1.32's way to say it)
        let mut folded = s.clone();
        let changed = fold_effects_switch(&mut folded);
        assert_eq!(changed, vec![1]);
        assert!(folded.mixer[1].effects_on && !any_effect_enabled(&folded, 1));
        assert!(!any_effects_switched_off(&folded) && any_effects_switched_off(&s));

        set_all_effects_enabled(&mut s, 1, true);
        assert!(s.mixer[1].effects[1].enabled);
        set_effects_on(&mut s, 1, true);
        assert!(effects_playing(&s, 1));
        let _ = slot(1, &mut s); // (helper kept for readers)
    }

    #[test]
    fn reset_routing_unroute_and_reset_to_default() {
        let mut s = mixer_song(4);
        s.mixer.edit()[1].sends = vec![MixerSend { target: 2, level: 0.5, pre: false }, MixerSend { target: 3, level: 1.0, pre: false }];
        s.mixer.edit()[1].to_master = false;
        s.mixer.edit()[2].to_master = false;
        s.mixer.edit()[2].sends = vec![MixerSend { target: 1, level: 1.0, pre: false }];
        assert_eq!(destinations_of(&s, 1), vec![2, 3]);
        assert_eq!(destinations_of(&s, 3), vec![0]);
        assert_eq!(sources_of(&s, 2), vec![1]);
        assert_eq!(unroute_into(&mut s, &[2]), 1);
        assert!(s.mixer[1].sends.iter().all(|x| x.target != 2));
        // unrouting the Master: track 3 goes to the Master only, so nothing is removed there;
        // track 1 (toMaster off, a send to 3 left) is untouched by it
        assert_eq!(unroute_into(&mut s, &[0]), 0);
        assert!(!s.mixer[1].to_master);
        // with a send to Master on and another send left, unrouting the Master only counts the Master
        s.mixer.edit()[1].to_master = true;
        assert_eq!(unroute_into(&mut s, &[0]), 1);
        assert!(!s.mixer[1].to_master); // (it still goes to 3)
        // removing that last send leaves it with no output: back to the Master
        assert_eq!(unroute_into(&mut s, &[3]), 1);
        assert!(s.mixer[1].to_master);
        reset_routing(&mut s, &[1]);
        assert!(s.mixer[1].sends.is_empty() && s.mixer[1].to_master && s.mixer[1].master_level == 1.0);

        // reset to default: fader/EQ/mute/solo/effects/name/colour back, routing stays
        s.mixer.edit()[1].name = "HI TOM".to_string();
        s.mixer.edit()[1].colour = 7;
        s.mixer.edit()[1].muted = true;
        s.mixer.edit()[1].volume = 0.1;
        s.mixer.edit()[1].effects.push(EffectSlot::default());
        assert_eq!(remove_effects_of_kind(&mut s, EffectKind::Eq), 1);
        s.mixer.edit()[1].effects.push(EffectSlot::default());
        reset_to_default(&mut s, &[1]);
        let m = &s.mixer[1];
        assert_eq!(m.volume, UNITY_FADER);
        assert_eq!(m.pan, 0.0);
        assert!(!m.muted && !m.solo && m.effects.is_empty());
        assert!(m.name.is_empty() && m.colour == 0 && m.slot_rows == 0);
        assert!(m.chain_blend == 1.0 && m.to_master);
    }
}
