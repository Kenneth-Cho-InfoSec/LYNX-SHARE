//! An effect slot as its editor draws it (issue #11 comment 4, after issue #12): while the
//! song plays, the parameters an automation clip or event lane drives show the automation's
//! value (`core/AutomationDisplay`, UI side), so Parametric EQ 2's band handles and curve,
//! Fruity Filter's / Delay's / Reeverb's knobs... move with the sound, as in FL. While the
//! hand holds a control (a mouse button down) the Song's own values are shown: the hand move
//! wins, as on the knobs.
//!
//! Cost: nothing for a slot without automation; otherwise one copy of the slot per change of
//! the shown values (the copy is reused while neither the automation's values nor the slot
//! change), checked in O(automated targets).
//!
//! Port of `core/ShownEffectSlot.h`.

use crate::automationdisplay::AutomationDisplay;
use crate::song::mixer::{EffectSlot, MAX_EFFECT_PARAMS};
use crate::song::AutomationTargetKind;

pub struct ShownEffectSlot {
    copy: EffectSlot,
    base: [f32; MAX_EFFECT_PARAMS],
    cached_from: usize, // the slot's address (0 = none), as the C++ pointer compare
    generation: u32,
    seen_generation: u32,
}

impl Default for ShownEffectSlot {
    fn default() -> Self {
        Self {
            copy: EffectSlot::default(),
            base: [0.0; MAX_EFFECT_PARAMS],
            cached_from: 0,
            generation: 0,
            seen_generation: 0,
        }
    }
}

impl ShownEffectSlot {
    /// `fx`: the slot in the Song, mixer track `track`, slot `slot`. Returns `fx` itself or a
    /// copy with the automated parameters at their shown value (valid until the next call).
    pub fn get<'a>(
        &'a mut self,
        shown: &AutomationDisplay,
        fx: Option<&'a EffectSlot>,
        track: i32,
        slot: i32,
        hand_held: bool,
    ) -> Option<&'a EffectSlot> {
        let fx = fx?;
        if hand_held || !shown.any() || !Self::automates(shown, track, slot) {
            return Some(fx);
        }
        let from = fx as *const EffectSlot as usize;
        let up_to_date = self.cached_from == from
            && self.generation == shown.generation()
            && self.base == fx.params
            && self.copy.kind == fx.kind
            && self.copy.enabled == fx.enabled
            && self.copy.mix == fx.mix
            && self.copy.state == fx.state;
        if !up_to_date {
            self.copy = fx.clone();
            self.base = fx.params;
            self.cached_from = from;
            self.generation = shown.generation();
            for p in 0..MAX_EFFECT_PARAMS {
                let t = crate::song::AutomationTarget {
                    kind: AutomationTargetKind::EffectParam,
                    index: track,
                    slot,
                    param: p as i32,
                };
                if let Some(v) = shown.value_of(&t) {
                    self.copy.params[p] = v;
                }
            }
        }
        Some(&self.copy)
    }

    /// For an editor's timer: true when a value shown for this slot changed since the last
    /// call (then repaint). (Stopping changes the generation too: the controls go back to
    /// the Song's values.)
    pub fn changed(&mut self, shown: &AutomationDisplay, track: i32, slot: i32) -> bool {
        if shown.generation() == self.seen_generation {
            return false;
        }
        self.seen_generation = shown.generation();
        Self::automates(shown, track, slot)
    }

    pub fn automates(shown: &AutomationDisplay, track: i32, slot: i32) -> bool {
        shown
            .automated_targets()
            .iter()
            .any(|t| t.kind == AutomationTargetKind::EffectParam && t.index == track && t.slot == slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::{Automation, AutomationPoint};
    use crate::song::clip::Clip;
    use crate::song::mixer::EffectKind;
    use crate::song::project::PlayMode;
    use crate::song::{AutomationTargetKind, Song};
    use crate::song::meter::PPQ;

    // issue11b_effect_editor_shows_its_automation
    #[test]
    fn effect_editor_shows_its_automation() {
        let gain = crate::song::AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 0, param: 2 };
        let mut song = Song::default();
        song.mode = PlayMode::Song;
        let mut a = Automation::default();
        a.target = gain;
        a.points.push(AutomationPoint { tick: 0, value: 0.0, tension: 0.0, ..Default::default() });
        a.points.push(AutomationPoint { tick: 16 * PPQ, value: 1.0, tension: 0.0, ..Default::default() });
        song.automations.push(a);
        let mut c = Clip::default();
        c.kind = crate::song::clip::ClipKind::Automation;
        c.automation = 0;
        c.track = 3;
        c.length = 16 * PPQ;
        song.playlist.push(c);
        while song.mixer.len() < 2 {
            song.mixer.push(Default::default());
        }
        let mut fx = EffectSlot::default();
        fx.kind = EffectKind::ParametricEq;
        fx.params[2] = 0.5;
        fx.params[3] = 0.3;
        song.mixer.edit()[1].effects.push(fx);
        let stored_ptr = &song.mixer[1].effects[0] as *const EffectSlot;

        let mut shown = AutomationDisplay::default();
        let mut view = ShownEffectSlot::default();

        // stopped: the Song's slot itself
        shown.update(&song, 1, 4.0 * PPQ as f64, false, None);
        {
            let stored = &song.mixer[1].effects[0];
            let got = view.get(&shown, Some(stored), 1, 0, false).unwrap();
            assert_eq!(got as *const EffectSlot, stored_ptr);
        }

        // playing: a copy with the automated parameter at the playhead's value, the others as stored
        shown.update(&song, 1, 4.0 * PPQ as f64, true, None);
        assert!(view.changed(&shown, 1, 0));
        assert!(!view.changed(&shown, 1, 0)); // nothing new: no repaint
        {
            let stored = &song.mixer[1].effects[0];
            let got = view.get(&shown, Some(stored), 1, 0, false).unwrap();
            assert_ne!(got as *const EffectSlot, stored_ptr);
            assert!((got.params[2] - 0.25).abs() < 0.01 && got.params[3] == 0.3 && got.kind == EffectKind::ParametricEq);
            assert_eq!(stored.params[2], 0.5); // the Song is untouched
            let got_ptr = got as *const EffectSlot as usize;
            drop(got);
            let got2 = view.get(&shown, Some(stored), 1, 0, false).unwrap();
            assert_eq!(got2 as *const EffectSlot as usize, got_ptr);
        }
        // another slot / track: not automated
        assert!(!ShownEffectSlot::automates(&shown, 1, 1) && !ShownEffectSlot::automates(&shown, 0, 0));
        {
            let stored = &song.mixer[1].effects[0];
            let got = view.get(&shown, Some(stored), 2, 0, false).unwrap();
            assert_eq!(got as *const EffectSlot, stored_ptr);
        }

        // moving on: the shown value follows; a hand on the control shows the Song's value
        shown.update(&song, 1, 12.0 * PPQ as f64, true, None);
        assert!(view.changed(&shown, 1, 0));
        {
            let stored = &song.mixer[1].effects[0];
            let got = view.get(&shown, Some(stored), 1, 0, false).unwrap();
            assert!((got.params[2] - 0.75).abs() < 0.01);
            let held = view.get(&shown, Some(stored), 1, 0, true).unwrap();
            assert_eq!(held as *const EffectSlot, stored_ptr);
        }

        // an edit of another parameter shows at once, still with the automated one overlaid
        {
            let fx = &mut song.mixer.edit()[1].effects.edit()[0];
            fx.params[3] = 0.9;
        }
        {
            let stored = &song.mixer[1].effects[0];
            let got = view.get(&shown, Some(stored), 1, 0, false).unwrap();
            assert!(got.params[3] == 0.9 && (got.params[2] - 0.75).abs() < 0.01);
        }

        // stopping: back to the Song's values (and a repaint)
        shown.update(&song, 1, 12.0 * PPQ as f64, false, None);
        assert!(view.changed(&shown, 1, 0));
        let stored = &song.mixer[1].effects[0];
        let got = view.get(&shown, Some(stored), 1, 0, false).unwrap();
        assert_eq!(got as *const EffectSlot, stored_ptr);
    }
}
