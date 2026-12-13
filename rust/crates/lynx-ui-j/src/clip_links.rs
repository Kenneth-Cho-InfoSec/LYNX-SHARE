//! An automation clip linked to a control, from `src/core/ClipLinks.h`: FL's "Link to controller" lists every clip
//! under "Automation clips"; Accept with "Remove conflicts" makes the clip drive that control alone, without it the
//! control joins the clip's target links.
//!
//! Boundary: `cliplinks` is not in `lynx-core` yet, so this model lives here; it moves to
//! `lynx-core::song::links` when that crate ports it. It only needs the Song and Automation types.

use lynx_core::song::automation::{Automation, AutomationTarget, AutomationTargetKind, AutomationLink};
use lynx_core::song::Song;

/// A clip LYNX can link a control to: a positional clip (not a live controller link), not the tempo and not the
/// ruler's tempo markers.
pub fn linkable(a: &Automation) -> bool {
    !a.is_live() && !a.tempo_markers && a.target.kind != AutomationTargetKind::Tempo
}

/// Whether the clip drives the target (its links, else its one target).
pub fn drives(a: &Automation, t: &AutomationTarget) -> bool {
    if a.is_live() {
        return false;
    }
    if a.links.is_empty() {
        return a.target == *t && t.kind != AutomationTargetKind::None;
    }
    a.links.iter().any(|l| l.target == *t)
}

/// The first clip that drives `t`, or -1.
pub fn clip_driving(song: &Song, t: &AutomationTarget) -> i32 {
    for i in 0..song.automations.size() {
        if drives(&song.automations[i], t) {
            return i as i32;
        }
    }
    -1
}

/// `t` onto clip `index`: alone with `replace`, else beside its other targets. False when nothing changed.
pub fn link(song: &mut Song, index: i32, t: AutomationTarget, replace: bool) -> bool {
    if index < 0 || index as usize >= song.automations.size() || t.kind == AutomationTargetKind::None || t.kind == AutomationTargetKind::Tempo {
        return false;
    }
    let a = &mut song.automations.edit()[index as usize];
    if !linkable(a) {
        return false;
    }
    if replace || a.target.kind == AutomationTargetKind::None {
        if a.links.is_empty() && a.target == t {
            return false;
        }
        a.links.clear();
        a.target = t;
        return true;
    }
    if drives(a, &t) {
        return false;
    }
    if a.links.is_empty() {
        a.links.push(AutomationLink { target: a.target, ..Default::default() });
    }
    a.links.push(AutomationLink { target: t, ..Default::default() });
    a.target = a.links[0].target; // (Automation::links: `target` is the first link's)
    true
}

/// `t` out of clip `index`'s targets (the clip keeps its points). One 1:1 link left becomes the plain clip again.
/// False when the clip did not drive `t`.
pub fn unlink(song: &mut Song, index: i32, t: &AutomationTarget) -> bool {
    if index < 0 || index as usize >= song.automations.size() {
        return false;
    }
    let a = &mut song.automations.edit()[index as usize];
    if !drives(a, t) {
        return false;
    }
    if a.links.is_empty() {
        a.target = AutomationTarget::default();
        return true;
    }
    a.links.retain(|l| l.target != *t);
    if a.links.is_empty() {
        a.target = AutomationTarget::default();
    } else {
        a.target = a.links[0].target;
        if a.links.len() == 1 && a.links[0].formula.is_empty() && a.links[0].scale.is_empty() {
            a.links.clear();
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(kind: AutomationTargetKind, index: i32) -> AutomationTarget {
        AutomationTarget { kind, index, ..Default::default() }
    }

    fn song_with_clip() -> Song {
        let mut s = Song::default();
        s.automations.push(Automation { target: target(AutomationTargetKind::MixerVolume, 1), ..Default::default() });
        s
    }

    #[test]
    fn linkable_needs_a_positional_non_tempo_clip() {
        assert!(linkable(&Automation::default()));
        assert!(!linkable(&Automation { tempo_markers: true, ..Default::default() }));
        assert!(!linkable(&Automation { target: target(AutomationTargetKind::Tempo, 0), ..Default::default() }));
        assert!(!linkable(&Automation {
            source: lynx_core::song::automation::AutomationLiveSource { track: 0, ..Default::default() },
            ..Default::default()
        }));
    }

    #[test]
    fn conflict_on_replaces_and_off_adds_a_link() {
        let mut s = song_with_clip();
        let pan = target(AutomationTargetKind::MixerPan, 1);
        assert!(link(&mut s, 0, pan, false));
        assert_eq!(s.automations[0].target, target(AutomationTargetKind::MixerVolume, 1));
        assert_eq!(s.automations[0].links.len(), 2);
        assert!(drives(&s.automations[0], &pan));
        assert_eq!(clip_driving(&s, &pan), 0);
        // linking again changes nothing
        assert!(!link(&mut s, 0, pan, false));
        // with conflicts removed it drives the new target alone
        let vol = target(AutomationTargetKind::MixerVolume, 1);
        assert!(link(&mut s, 0, vol, true));
        assert!(s.automations[0].links.is_empty());
        assert_eq!(s.automations[0].target, vol);
    }

    #[test]
    fn unlinking_a_one_link_clip_makes_it_plain_again() {
        let mut s = song_with_clip();
        let pan = target(AutomationTargetKind::MixerPan, 1);
        link(&mut s, 0, pan, false);
        assert!(unlink(&mut s, 0, &pan));
        assert!(s.automations[0].links.is_empty()); // the remaining link has no settings: folded away
        assert_eq!(s.automations[0].target, target(AutomationTargetKind::MixerVolume, 1));
        assert!(unlink(&mut s, 0, &target(AutomationTargetKind::MixerVolume, 1)));
        assert_eq!(s.automations[0].target, AutomationTarget::default());
        assert!(!unlink(&mut s, 0, &pan));
    }

    #[test]
    fn nothing_for_tempo_or_a_missing_clip() {
        let mut s = song_with_clip();
        assert!(!link(&mut s, 0, target(AutomationTargetKind::Tempo, 0), true));
        assert!(!link(&mut s, 9, target(AutomationTargetKind::MixerPan, 1), true));
        assert!(!unlink(&mut s, 9, &target(AutomationTargetKind::MixerPan, 1)));
    }
}
