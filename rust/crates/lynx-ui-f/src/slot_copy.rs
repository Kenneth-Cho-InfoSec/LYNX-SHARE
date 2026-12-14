//! Port of `src/core/SlotCopy.h`: copying a mixer effect onto another insert by dragging (issue #370).
//!
//! FL 2026: the slot menu's "Save preset as..." is a drag source; dropped on a strip it goes into the insert's first
//! free slot, on an Effects panel slot an empty one takes it and a filled one is replaced. It is always a copy; the
//! target insert is selected and the copy's window opens. The LYNX extra "mixer.slotDragCopy" copies the slot's exact
//! state instead. The live state of a hosted plugin is read by the caller before the copy is made; the undo names,
//! the History and the boxes are the host's (`DropPlan` carries them as data).

use lynx_core::song::automation::AutomationTargetKind;
use lynx_core::song::mixer::{EffectSlot, MAX_EFFECT_SLOTS};
use lynx_core::song::Song;
use lynx_platform::track_inserts;

use crate::effects_panel::effect_row_count;

/// What a copy carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// FL's "Save preset as..." drag: the plugin and its name; the slot's mix and LED back to their defaults.
    #[default]
    FlPreset,
    /// The LYNX extra: the slot as it is (mix, LED, lock, A/B too).
    Exact,
}

/// The lowest empty row of insert `track` among the rows it shows, or -1 when every row holds an effect or the
/// insert already has the most effects.
pub fn first_free_row(song: &Song, track: i32) -> i32 {
    if track < 0 || track as usize >= song.mixer.size() {
        return -1;
    }
    let mt = &song.mixer[track as usize];
    if mt.effects.size() >= MAX_EFFECT_SLOTS as usize {
        return -1;
    }
    let rows = effect_row_count(mt);
    for r in 0..rows {
        if track_inserts::effect_at_row(mt.effects.as_slice(), r) < 0 {
            return r;
        }
    }
    -1
}

/// The copy of `source` as it lands on insert `to_track`: a new device (a new running instance, no automation of its
/// own), the side input dropped when it would be its own insert.
pub fn copy_of(mut source: EffectSlot, to_track: i32, mode: Mode) -> EffectSlot {
    source.instance.renew();
    if source.sidechain == to_track {
        source.sidechain = -1;
    }
    if source.sidechain2 == to_track {
        source.sidechain2 = -1;
    }
    if mode == Mode::FlPreset {
        // a new plugin's slot (FL: the copy's knob at 100 %, its LED on, the source's spare state not in the preset)
        source.mix = 1.0;
        source.enabled = true;
        source.lock_state = false;
        source.ab_other.clear();
        source.ab_showing_b = false;
    }
    source
}

/// What a copy did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Result {
    /// The copy's effect index on the target insert; -1: nothing changed.
    pub index: i32,
    /// It replaced the effect in that row (FL: "replace effect plugin").
    pub replaced: bool,
    /// The target had no free slot (FL's error box).
    pub full: bool,
}

impl Default for Result {
    fn default() -> Self {
        Self { index: -1, replaced: false, full: false }
    }
}

/// Puts a copy of `source` on insert `to_track`: in `row` (an empty row: there; a filled one: replaced), or with
/// `row` < 0 in the insert's first free row. Dropping an effect on its own slot changes nothing.
pub fn put(song: &mut Song, source: &EffectSlot, from_track: i32, from_index: i32, to_track: i32, row: i32, mode: Mode) -> Result {
    let mut result = Result::default();
    if to_track < 0 || to_track as usize >= song.mixer.size() {
        return result;
    }
    let there = if row >= 0 { track_inserts::effect_at_row(song.mixer[to_track as usize].effects.as_slice(), row) } else { -1 };
    if there >= 0 {
        if to_track == from_track && there == from_index {
            return result;
        }
        let mut copy = copy_of(source.clone(), to_track, mode);
        let fx = song.mixer[to_track as usize].effects.edit();
        copy.row = fx[there as usize].row;
        fx[there as usize] = copy;
        result.index = there;
        result.replaced = true;
        return result;
    }
    let mut row = row;
    if row < 0 || row >= MAX_EFFECT_SLOTS as i32 {
        row = first_free_row(song, to_track);
    }
    if row < 0 || song.mixer[to_track as usize].effects.size() >= MAX_EFFECT_SLOTS as usize {
        result.full = true;
        return result;
    }
    result.index = insert_effect_at_row(song, to_track, copy_of(source.clone(), to_track, mode), row);
    result.full = result.index < 0;
    result
}

/// A new effect into the empty `row` (FL: a plugin picked on an empty slot lands in that slot). Returns its index.
///
/// This is `mixerops::insertEffectAtRow`'s row bookkeeping, kept here until `lynx-core` ports `MixerOps`; the effect
/// slots' automations follow the reorder, as `Song::swapEffectSlots` makes them.
pub fn insert_effect_at_row(song: &mut Song, track: i32, fx: EffectSlot, row: i32) -> i32 {
    if track < 0 || track as usize >= song.mixer.size() || row < 0 || row >= MAX_EFFECT_SLOTS as i32 {
        return -1;
    }
    if song.mixer[track as usize].effects.size() >= MAX_EFFECT_SLOTS as usize
        || track_inserts::effect_at_row(song.mixer[track as usize].effects.as_slice(), row) >= 0
    {
        return -1;
    }
    let mut rows = track_inserts::effect_rows(song.mixer[track as usize].effects.as_slice());
    song.mixer[track as usize].effects.edit().push(fx);
    rows.push(row);
    apply_rows(song, track, &rows);
    track_inserts::effect_at_row(song.mixer[track as usize].effects.as_slice(), row)
}

/// Puts the effects in the order of `rows` (one row per effect) and stores the rows; the references to the slots
/// follow them. `tidyRows`: rows back to -1 when they are exactly 0, 1, 2...
fn apply_rows(song: &mut Song, track: i32, rows: &[i32]) {
    let n = rows.len();
    let mut new_of = vec![0usize; n];
    {
        let fx = song.mixer[track as usize].effects.edit();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&i| rows[i]); // stable
        let mut at: Vec<usize> = (0..n).collect();
        for pos in 0..n {
            let want = order[pos];
            let k = pos + at[pos..].iter().position(|&x| x == want).unwrap();
            if k != pos {
                fx.swap(pos, k);
                at.swap(pos, k);
            }
        }
        for pos in 0..n {
            fx[pos].row = rows[at[pos]];
        }
        // rows back to "packed" when they are exactly 0, 1, 2...
        if fx.iter().enumerate().all(|(i, e)| e.row == i as i32 || e.row == -1) {
            for e in fx.iter_mut() {
                e.row = -1;
            }
        }
        for (pos, &orig) in at.iter().enumerate() {
            new_of[orig] = pos;
        }
    }
    // the automations of the slots moved with them (Song::swapEffectSlots)
    for a in song.automations.edit().iter_mut() {
        if a.source.track == track && a.source.slot >= 0 && (a.source.slot as usize) < n {
            a.source.slot = new_of[a.source.slot as usize] as i32;
        }
        if matches!(a.target.kind, AutomationTargetKind::EffectParam | AutomationTargetKind::EffectMix)
            && a.target.index == track
            && a.target.slot >= 0
            && (a.target.slot as usize) < n
        {
            a.target.slot = new_of[a.target.slot as usize] as i32;
        }
    }
}

/// FL's move: effect `index` goes to `row`; an effect already there takes its old row (the two swap), an empty row
/// just takes it. The chain order follows the rows; the slots' automations follow them.
///
/// This is `mixerops::moveEffectToRow`'s rule, kept here until `lynx-core` ports `MixerOps`.
pub fn move_effect_to_row(song: &mut Song, track: i32, index: i32, row: i32) -> bool {
    if track < 0 || track as usize >= song.mixer.size() || row < 0 || row >= MAX_EFFECT_SLOTS as i32 {
        return false;
    }
    let effects = song.mixer[track as usize].effects.as_slice();
    if index < 0 || index as usize >= effects.len() {
        return false;
    }
    let mut rows = track_inserts::effect_rows(effects);
    if rows[index as usize] == row {
        return false;
    }
    let other = track_inserts::effect_at_row(effects, row);
    if other >= 0 {
        rows[other as usize] = rows[index as usize];
    }
    rows[index as usize] = row;
    apply_rows(song, track, &rows);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::{Automation, AutomationPoint};
    use lynx_core::song::mixer::EffectKind;

    fn fx(kind: EffectKind, row: i32) -> EffectSlot {
        EffectSlot { kind, row, ..Default::default() }
    }

    // tests/SlotCopy190uaTests.inc
    fn song() -> Song {
        let mut s = Song::make_default();
        s.mixer = Song::default_mixer(4).into();
        let mut delay = fx(EffectKind::Delay, 2);
        delay.params[0] = 0.31;
        delay.mix = 0.42;
        delay.enabled = false;
        delay.lock_state = true;
        delay.title = "My Delay".into();
        delay.preset_name = "Short".into();
        delay.ab_other = vec![0.5, 0.5];
        delay.state = vec![1u8, 2, 3, 4].into();
        s.mixer[1].effects.edit().push(delay);
        // insert 2: effects in rows 1 and 3 (rows 0 and 2 free), the second automated
        s.mixer[2].effects.edit().push(fx(EffectKind::Eq, 1));
        s.mixer[2].effects.edit().push(fx(EffectKind::Compressor, 3));
        let mut a = Automation::default();
        a.name = "comp".into();
        a.target.kind = AutomationTargetKind::EffectParam;
        a.target.index = 2;
        a.target.slot = 1;
        a.points = vec![AutomationPoint::default()].into();
        s.automations.push(a);
        s
    }

    #[test]
    fn first_free_row_is_the_lowest_empty_one() {
        let mut s = song();
        assert_eq!(first_free_row(&s, 2), 0);
        assert_eq!(first_free_row(&s, 1), 0);
        assert_eq!(first_free_row(&s, 99), -1);
        for r in 0..crate::effects_panel::FL_EFFECT_SLOTS {
            s.mixer[3].effects.edit().push(fx(EffectKind::Eq, r));
        }
        assert_eq!(first_free_row(&s, 3), -1); // FL's 10 rows full
        s.mixer[3].slot_rows = 12; // FL 2026.2's "+" tab gave it two more rows
        assert_eq!(first_free_row(&s, 3), 10);
    }

    #[test]
    fn fl_preset_copy_onto_a_strip() {
        let mut s = song();
        let source = s.mixer[1].effects[0].clone();
        let r = put(&mut s, &source, 1, 0, 2, -1, Mode::FlPreset);
        assert_eq!(r, Result { index: 0, replaced: false, full: false });
        assert_eq!(s.mixer[2].effects.size(), 3);
        let copy = s.mixer[2].effects[0].clone();
        assert!(copy.row == 0 || copy.row == -1); // (row 0: packed rows are written as -1)
        assert_eq!(track_inserts::effect_at_row(s.mixer[2].effects.as_slice(), 0), 0);
        // FL's preset: the plugin's state and the slot's name travel; the knob and LED start as for a new plugin
        assert_eq!(copy.kind, EffectKind::Delay);
        assert_eq!(copy.params[0], 0.31);
        assert_eq!(copy.title, "My Delay");
        assert_eq!(copy.preset_name, "Short");
        assert_eq!(copy.state.as_slice(), &[1u8, 2, 3, 4]);
        assert_eq!(copy.mix, 1.0);
        assert!(copy.enabled && !copy.lock_state && copy.ab_other.is_empty());
        assert_ne!(copy.instance.id, source.instance.id); // a new device
        // the source stays as it was (a copy, never a move)
        assert_eq!(s.mixer[1].effects.size(), 1);
        assert_eq!(s.mixer[1].effects[0].mix, 0.42);
        assert!(!s.mixer[1].effects[0].enabled);
        // the automated compressor moved one place down the chain: its automation followed it
        assert_eq!(s.mixer[2].effects[2].kind, EffectKind::Compressor);
        assert_eq!(s.automations[0].target.slot, 2);
    }

    #[test]
    fn exact_copy_keeps_the_slot() {
        let mut s = song();
        let source = s.mixer[1].effects[0].clone();
        let r = put(&mut s, &source, 1, 0, 3, -1, Mode::Exact);
        assert_eq!(r.index, 0);
        let copy = s.mixer[3].effects[0].clone();
        assert_eq!(copy.mix, 0.42);
        assert!(!copy.enabled && copy.lock_state);
        assert_eq!(copy.ab_other.len(), 2);
        assert_eq!(copy.title, "My Delay");
    }

    #[test]
    fn drop_on_a_slot_fills_or_replaces_it() {
        let mut s = song();
        let source = s.mixer[1].effects[0].clone();
        // an empty slot (row 2, between the EQ and the compressor) takes it there
        let r = put(&mut s, &source, 1, 0, 2, 2, Mode::FlPreset);
        assert_eq!(r, Result { index: 1, replaced: false, full: false });
        assert_eq!(track_inserts::effect_at_row(s.mixer[2].effects.as_slice(), 2), 1);
        assert_eq!(s.mixer[2].effects[1].kind, EffectKind::Delay);
        // a filled slot (the EQ in row 1) is replaced, its row kept, the count unchanged
        let r = put(&mut s, &source, 1, 0, 2, 1, Mode::FlPreset);
        assert!(r.replaced && r.index == 0);
        assert_eq!(s.mixer[2].effects.size(), 3);
        assert_eq!(s.mixer[2].effects[0].kind, EffectKind::Delay);
        assert_eq!(track_inserts::effect_at_row(s.mixer[2].effects.as_slice(), 1), 0);
        // onto itself: nothing changes
        let before = s.clone();
        let source = s.mixer[2].effects[0].clone();
        let r = put(&mut s, &source, 2, 0, 2, 1, Mode::FlPreset);
        assert_eq!(r, Result::default());
        assert_eq!(s.mixer.as_slice(), before.mixer.as_slice());
    }

    #[test]
    fn same_insert_master_and_a_full_insert() {
        let mut s = song();
        // its own strip: a second copy in the first free slot
        let source = s.mixer[1].effects[0].clone();
        let r = put(&mut s, &source, 1, 0, 1, -1, Mode::FlPreset);
        assert_eq!(r.index, 0);
        assert_eq!(s.mixer[1].effects.size(), 2);
        assert_eq!(s.mixer[1].effects[1].kind, EffectKind::Delay);
        // the Master is an insert like any other
        let source = s.mixer[1].effects[1].clone();
        let r = put(&mut s, &source, 1, 1, 0, -1, Mode::FlPreset);
        assert_eq!(r.index, 0);
        assert_eq!(s.mixer[0].effects.size(), 1);
        // a full insert: nothing changes (FL's "There are no available effect slots on the mixer track.")
        for row in 0..crate::effects_panel::FL_EFFECT_SLOTS {
            s.mixer[3].effects.edit().push(fx(EffectKind::Eq, row));
        }
        let before = s.clone();
        let source = s.mixer[1].effects[0].clone();
        let r = put(&mut s, &source, 1, 0, 3, -1, Mode::FlPreset);
        assert!(r.full && r.index == -1);
        assert_eq!(s.mixer.as_slice(), before.mixer.as_slice());
    }

    #[test]
    fn side_input_on_its_own_insert_is_dropped() {
        let mut s = song();
        let mut comp = fx(EffectKind::Compressor, -1);
        comp.sidechain = 2;
        comp.sidechain2 = 3;
        s.mixer[1].effects.edit().push(comp.clone());
        put(&mut s, &comp, 1, 1, 2, -1, Mode::FlPreset);
        let at = track_inserts::effect_at_row(s.mixer[2].effects.as_slice(), 0);
        let copy = s.mixer[2].effects[at as usize].clone();
        assert_eq!(copy.sidechain, -1);
        assert_eq!(copy.sidechain2, 3);
        put(&mut s, &comp, 1, 1, 0, -1, Mode::FlPreset);
        assert_eq!(s.mixer[0].effects[0].sidechain, 2); // another insert: kept
    }

    #[test]
    fn hosted_plugin_state_travels() {
        let mut s = song();
        let mut vst = fx(EffectKind::Plugin, -1);
        vst.plugin.id = "VST3-LYNX Test Param-1234".into();
        vst.plugin.name = "LYNX Test Param".into();
        vst.plugin.state = "Q0hVTks=".into();
        vst.plugin.fixed_buffers = true;
        vst.title = "Level 0.8".into();
        vst.mix = 0.5;
        s.mixer[1].effects.edit().push(vst.clone());
        let source = s.mixer[1].effects[1].clone();
        let r = put(&mut s, &source, 1, 1, 3, -1, Mode::FlPreset);
        assert_eq!(r.index, 0);
        let copy = s.mixer[3].effects[0].clone();
        assert_eq!(copy.plugin.id, vst.plugin.id);
        assert_eq!(copy.plugin.state, vst.plugin.state);
        assert!(copy.plugin.fixed_buffers);
        assert_eq!(copy.title, "Level 0.8");
        assert_eq!(copy.mix, 1.0);
    }

    #[test]
    fn copy_of_is_a_new_device() {
        let a = fx(EffectKind::Reverb, 4);
        let b = copy_of(a.clone(), 1, Mode::Exact);
        assert_ne!(a.instance.id, b.instance.id);
        let c = copy_of(a, 1, Mode::FlPreset);
        assert!(c.enabled && c.mix == 1.0);
    }

    #[test]
    fn a_move_takes_the_rows_of_the_two() {
        let mut s = song();
        // insert 2: EQ in row 1, compressor in row 3 (the compressor automated)
        assert!(move_effect_to_row(&mut s, 2, 1, 1)); // the compressor up to the EQ's row
        let rows = track_inserts::effect_rows(s.mixer[2].effects.as_slice());
        assert_eq!(rows, vec![1, 3]);
        assert_eq!(s.mixer[2].effects[0].kind, EffectKind::Compressor);
        assert_eq!(s.mixer[2].effects[1].kind, EffectKind::Eq);
        // the automation followed its effect (now slot 0)
        assert_eq!(s.automations[0].target.slot, 0);
        // into an empty row: just takes it (the chain is kept in row order)
        assert!(move_effect_to_row(&mut s, 2, 0, 9));
        assert_eq!(track_inserts::effect_rows(s.mixer[2].effects.as_slice()), vec![3, 9]);
        assert_eq!(s.mixer[2].effects[0].kind, EffectKind::Eq);
        // nowhere to go
        assert!(!move_effect_to_row(&mut s, 2, 0, 3)); // same row
        assert!(!move_effect_to_row(&mut s, 2, 9, 0)); // no such effect
        assert!(!move_effect_to_row(&mut s, 2, 0, 99)); // no such row
        assert!(!move_effect_to_row(&mut s, 99, 0, 0));
    }

}

