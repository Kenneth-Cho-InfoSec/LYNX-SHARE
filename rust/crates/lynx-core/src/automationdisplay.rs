//! Knobs that move with their automation (issue #12, as in FL). The audio thread applies
//! automation clips and pattern event lanes to the instruments, effects and mixer without
//! writing them into the Song, so the controls on screen kept showing the Song's own value
//! while the automation played. This evaluates, on the UI thread, the value each automated
//! target has at the playhead — the same rules `RackRenderer::updateAutomation` uses — so an
//! editor can show it. The audio thread does no extra work for it.
//!
//! Cost: the tables are rebuilt only when the Song changes (`songStamp`); an update evaluates
//! each automated target once (a few binary-search-free clip walks), and controls look their
//! target up in a small sorted vector.
//!
//! Port of `core/AutomationDisplay.h`.

use crate::linkformula::Formula;
use crate::rackautomation::{has_triggers, triggered_value};
use crate::song::clip::ClipKind;
use crate::song::project::PlayMode;
use crate::song::{AutomationTarget, AutomationTargetKind, Song};

#[derive(Clone, Debug)]
struct Entry {
    target: AutomationTarget,
    value: f32,
}

/// Round 190qp: an automation clip linked to several controls (FL's target links,
/// `Automation::links`, round 190ov) shows on each of them, its value through that link's
/// formula and scale, as the renderer plays it (`linkGroupValueAt`).
#[derive(Clone)]
struct Through {
    automation: i32,
    link: i32,
    formula: Formula,
}

#[derive(Clone)]
struct Source {
    target: AutomationTarget,
    automation: i32, // song.automations index, or -1 for a pattern event lane
    clips: Vec<i32>, // automation: its clips, sorted by start
    pattern: i32,
    lane: i32,
    links: Vec<Through>, // (round 190qp) the linked automations among `clips`' and their link on `target`
}

impl Default for Source {
    fn default() -> Self {
        Self { target: AutomationTarget::default(), automation: -1, clips: Vec::new(), pattern: -1, lane: -1, links: Vec::new() }
    }
}

fn less(a: &AutomationTarget, b: &AutomationTarget) -> bool {
    let (ka, kb) = (a.kind as i32, b.kind as i32);
    if ka != kb {
        return ka < kb;
    }
    if a.index != b.index {
        return a.index < b.index;
    }
    if a.slot != b.slot {
        return a.slot < b.slot;
    }
    a.param < b.param
}

#[derive(Default)]
pub struct AutomationDisplay {
    sources: Vec<Source>,
    any_triggered: bool, // (round 190ow: some automation has steps / notes on its rack row)
    targets: Vec<AutomationTarget>,
    pattern_clips: Vec<Vec<i32>>,
    values: Vec<Entry>,
    built_stamp: u64,
    built: bool,
    generation: u32,
}

impl AutomationDisplay {
    /// UI thread, from a timer. `tick` = the transport position; `playing` = the transport
    /// runs. While stopped no automated value is shown (the controls show the Song's value,
    /// which a hand move edits, as in FL). Returns true when a shown value changed (the editors
    /// then repaint their automated controls).
    /// Round 190qp: `released` = the controls moved by hand that leave their automation for
    /// now (AudioEngine's released targets: FL until the next Play, Live's override until
    /// Re-Enable Automation); they show their own value, as the renderer plays it.
    pub fn update(
        &mut self,
        song: &Song,
        song_stamp: u64,
        tick: f64,
        playing: bool,
        released: Option<&[AutomationTarget]>,
    ) -> bool {
        if song_stamp != self.built_stamp || !self.built {
            self.build(song);
            self.built_stamp = song_stamp;
            self.built = true;
        }

        let mut next: Vec<Entry> = Vec::new();
        if playing && !self.sources.is_empty() {
            next.reserve(self.targets.len());
            for si in 0..self.sources.len() {
                let v = self.evaluate(song, si, tick);
                if v.is_nan() {
                    continue;
                }
                let target = self.sources[si].target;
                // the last source of a target wins (automations, then event lanes: the renderer's order)
                match next.iter_mut().find(|e| e.target == target) {
                    Some(e) => e.value = v,
                    None => next.push(Entry { target, value: v }),
                }
            }
            if let Some(released) = released {
                if !released.is_empty() {
                    next.retain(|e| !released.contains(&e.target));
                }
            }
            next.sort_by(|a, b| {
                if less(&a.target, &b.target) {
                    std::cmp::Ordering::Less
                } else if less(&b.target, &a.target) {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            });
        }

        let changed = next.len() != self.values.len()
            || next.iter().zip(self.values.iter()).any(|(a, b)| a.target != b.target || (a.value - b.value).abs() >= 1.0e-5);
        self.values = next;
        if changed {
            self.generation = self.generation.wrapping_add(1);
        }
        changed
    }

    /// The value `target` is automated to now (0..1, the Song's target scale), if it is.
    pub fn value_of(&self, target: &AutomationTarget) -> Option<f32> {
        if self.values.is_empty() {
            return None;
        }
        let i = self.values.partition_point(|e| less(&e.target, target));
        match self.values.get(i) {
            Some(e) if e.target == *target => Some(e.value),
            _ => None,
        }
    }

    /// `base` (the Song's value), or the automated one while it plays.
    pub fn shown(&self, target: &AutomationTarget, base: f32) -> f32 {
        self.value_of(target).unwrap_or(base)
    }

    pub fn any(&self) -> bool {
        !self.values.is_empty()
    }

    /// Changes whenever a shown value does (an editor compares it with the one it last drew).
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// The targets automated in the Song (shown or not), for tests and editors.
    pub fn automated_targets(&self) -> &[AutomationTarget] {
        &self.targets
    }

    fn build(&mut self, song: &Song) {
        self.any_triggered = false;
        self.sources.clear();
        self.targets.clear();
        self.pattern_clips = vec![Vec::new(); song.patterns.len()];

        let mut clips: Vec<Vec<i32>> = vec![Vec::new(); song.automations.len()];
        for i in 0..song.playlist.len() as i32 {
            let c = &song.playlist[i as usize];
            if c.length <= 0 || c.muted || song.is_track_muted(c.track) {
                continue;
            }
            if c.kind == ClipKind::Automation && c.automation >= 0 && (c.automation as usize) < clips.len() {
                clips[c.automation as usize].push(i);
            } else if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len() {
                self.pattern_clips[c.pattern as usize].push(i);
            }
        }
        let by_start = |a: &i32, b: &i32| song.playlist[*a as usize].start.cmp(&song.playlist[*b as usize].start);

        for a in 0..song.automations.len() as i32 {
            let automation = &song.automations[a as usize];
            let list = &clips[a as usize];
            // (round 190ow: a muted clip drives nothing; the steps / notes on its rack row start it, DE-123)
            let triggered = has_triggers(song, a);
            if (list.is_empty() && !triggered)
                || automation.is_live()
                || automation.target.kind == AutomationTargetKind::None
                || automation.target.kind == AutomationTargetKind::Tempo
                || automation.muted
            {
                continue;
            }
            if triggered {
                self.any_triggered = true;
            }
            // one source per target: its clips play as one (issue #97, the renderer's rule);
            // round 190qp: a clip linked to several controls (FL's target links) is a clip of
            // each of them, through its link
            let mut add = |sources: &mut Vec<Source>, target: AutomationTarget, link: i32, list: &[i32]| {
                if target.kind == AutomationTargetKind::None || target.kind == AutomationTargetKind::Tempo {
                    return;
                }
                let pos = match sources.iter().position(|s| s.target == target) {
                    Some(p) => p,
                    None => {
                        sources.push(Source { target, automation: a, ..Default::default() });
                        sources.len() - 1
                    }
                };
                sources[pos].clips.extend_from_slice(list);
                if link >= 0 {
                    let formula = Formula::compile(&song.automations[a as usize].links[link as usize].formula).0;
                    sources[pos].links.push(Through { automation: a, link, formula });
                }
            };
            if automation.links.is_empty() {
                add(&mut self.sources, automation.target, -1, list);
            } else {
                for l in 0..automation.links.len() {
                    if automation.links[..l].iter().any(|x| x.target == automation.links[l].target) {
                        continue;
                    }
                    let t = automation.links[l].target;
                    add(&mut self.sources, t, l as i32, list);
                }
            }
        }
        for list in self.pattern_clips.iter_mut() {
            list.sort_by(by_start);
        }
        for (p, pattern) in song.patterns.iter().enumerate() {
            for (l, lane) in pattern.events.iter().enumerate() {
                if lane.events.is_empty()
                    || lane.target.kind == AutomationTargetKind::None
                    || lane.target.kind == AutomationTargetKind::Tempo
                {
                    continue;
                }
                self.sources.push(Source {
                    target: lane.target,
                    pattern: p as i32,
                    lane: l as i32,
                    ..Default::default()
                });
            }
        }

        for s in &self.sources {
            if !self.targets.contains(&s.target) {
                self.targets.push(s.target);
            }
        }
    }

    fn evaluate(&self, song: &Song, si: usize, tick: f64) -> f32 {
        const NONE: f32 = f32::NAN;
        let s = &self.sources[si];
        if s.automation >= 0 {
            // round 190ow (DE-123): the clips the steps / notes start, in Pattern mode too; in
            // Song mode the clip or trigger that started last wins
            let mut trigger = (NONE, -1.0f64);
            if self.any_triggered {
                for a in 0..song.automations.len() as i32 {
                    if song.automations[a as usize].target == s.target && has_triggers(song, a) {
                        let t = triggered_value(song, a, tick);
                        if t.1 > trigger.1 {
                            trigger = t;
                        }
                    }
                }
            }
            if song.mode != PlayMode::Song {
                return trigger.0; // in pattern mode the Playlist does not play (the renderer keeps the last value)
            }
            let mut playing: Option<usize> = None; // playlist index
            let mut ended: Option<usize> = None;
            for &i in &s.clips {
                if i < 0 || i as usize >= song.playlist.len() {
                    return NONE; // (the Song changed without a new stamp)
                }
                let c = &song.playlist[i as usize];
                if c.automation < 0 || c.automation as usize >= song.automations.len() {
                    return NONE;
                }
                if tick < c.start as f64 {
                    continue;
                }
                if tick < c.end() as f64 {
                    let take = match playing {
                        None => true,
                        Some(p) => {
                            let pc = &song.playlist[p];
                            c.start > pc.start || (c.start == pc.start && c.automation < pc.automation)
                        }
                    };
                    if take {
                        playing = Some(i as usize);
                    }
                } else {
                    let take = match ended {
                        None => true,
                        Some(p) => {
                            let pc = &song.playlist[p];
                            c.end() > pc.end() || (c.end() == pc.end() && c.start > pc.start)
                        }
                    };
                    if take {
                        ended = Some(i as usize);
                    }
                }
            }
            if trigger.1 >= 0.0
                && (playing.is_none() || trigger.1 > song.playlist[playing.unwrap()].start as f64)
                && (playing.is_some()
                    || ended.is_none()
                    || trigger.1 > song.playlist[ended.unwrap()].start as f64)
            {
                return trigger.0;
            }
            // (round 190qp: a linked clip's value through its link to this target)
            let through = |automation: i32, v: f32| -> f32 {
                for l in &s.links {
                    if l.automation == automation {
                        let link = &song.automations[automation as usize].links[l.link as usize];
                        return link.scaled(l.formula.map(v));
                    }
                }
                v
            };
            if let Some(p) = playing {
                let c = &song.playlist[p];
                let a = c.automation;
                return through(a, song.automations[a as usize].play_at(tick - c.start as f64 + c.offset as f64, tick));
            }
            if let Some(p) = ended {
                let c = &song.playlist[p];
                let a = c.automation;
                return through(a, song.automations[a as usize].play_at((c.length + c.offset) as f64, c.end() as f64));
            }
            return NONE; // before the first clip: the control's own value
        }

        if s.pattern < 0 || s.pattern as usize >= song.patterns.len() {
            return NONE;
        }
        let pattern = &song.patterns[s.pattern as usize];
        if s.lane < 0 || s.lane as usize >= pattern.events.len() {
            return NONE;
        }
        let events = &pattern.events[s.lane as usize];

        if song.mode != PlayMode::Song {
            if s.pattern != song.current_pattern {
                return NONE;
            }
            let length = pattern.effective_length(song.meter()).max(1) as f64;
            return events.value_at(tick.max(0.0) % length);
        }

        let mut value = NONE;
        if s.pattern as usize >= self.pattern_clips.len() {
            return NONE;
        }
        for &i in &self.pattern_clips[s.pattern as usize] {
            if i < 0 || i as usize >= song.playlist.len() {
                return NONE;
            }
            let c = &song.playlist[i as usize];
            if tick < c.start as f64 {
                break;
            }
            value = if tick < c.end() as f64 {
                events.value_at(tick - c.start as f64 + c.offset as f64)
            } else {
                events.value_at((c.offset + c.length) as f64 - 1.0)
            };
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::{Automation, AutomationPoint, PatternEvent, PatternEvents};
    use crate::song::clip::Clip;
    use crate::song::meter::PPQ;

    fn target(kind: AutomationTargetKind, index: i32) -> AutomationTarget {
        AutomationTarget { kind, index, slot: 0, param: 0 }
    }

    // issue12c::songWithClip: an automation clip (0 -> 1 over 16 beats) on `target`, at bar 1
    fn song_with_clip(t: AutomationTarget) -> Song {
        let mut song = Song::default();
        song.mode = PlayMode::Song;
        song.patterns.push(Default::default());
        let mut a = Automation::default();
        a.target = t;
        a.points.push(AutomationPoint { tick: 0, value: 0.0, tension: 0.0, ..Default::default() });
        a.points.push(AutomationPoint { tick: 16 * PPQ, value: 1.0, tension: 0.0, ..Default::default() });
        song.automations.push(a);
        let mut c = Clip::default();
        c.kind = ClipKind::Automation;
        c.automation = song.automations.len() as i32 - 1;
        c.track = 3;
        c.start = 0;
        c.length = 16 * PPQ;
        song.playlist.push(c);
        song
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    // issue12c_automated_value_at_the_playhead
    #[test]
    fn automated_value_at_the_playhead() {
        let send = target(AutomationTargetKind::MixerSend, 1);
        let volume = target(AutomationTargetKind::MixerVolume, 2);
        let mut song = song_with_clip(send);
        let mut shown = AutomationDisplay::default();

        // stopped: nothing is shown (the controls show the Song's value, which a hand move edits)
        assert!(!shown.update(&song, 1, 4.0 * PPQ as f64, false, None));
        assert!(shown.value_of(&send).is_none() && !shown.any());
        assert_eq!(shown.automated_targets(), &[send]);

        // playing: the clip's value at the playhead, the same one playback uses
        let g0 = shown.generation();
        assert!(shown.update(&song, 1, 4.0 * PPQ as f64, true, None));
        assert_ne!(shown.generation(), g0);
        assert!(near(shown.value_of(&send).unwrap(), song.target_value_at(&song.automations[0].target, 4.0 * PPQ as f64)));
        assert!(near(shown.value_of(&send).unwrap(), 0.25));
        assert!(shown.value_of(&volume).is_none());
        assert_eq!(shown.shown(&volume, 0.7), 0.7);

        // the same position again: no change, no repaint
        let g1 = shown.generation();
        assert!(!shown.update(&song, 1, 4.0 * PPQ as f64, true, None));
        assert_eq!(shown.generation(), g1);
        assert!(shown.update(&song, 1, 12.0 * PPQ as f64, true, None));
        assert!(near(shown.value_of(&send).unwrap(), 0.75));

        // after the clip: its last value; a muted clip: nothing
        let _ = shown.update(&song, 1, 40.0 * PPQ as f64, true, None);
        assert!(near(shown.value_of(&send).unwrap(), 1.0));
        song.playlist.edit().last_mut().unwrap().muted = true;
        shown.update(&song, 2, 4.0 * PPQ as f64, true, None);
        assert!(shown.value_of(&send).is_none());

        // pattern mode: the Playlist does not play; the current pattern's event lane does
        song.playlist.edit().last_mut().unwrap().muted = false;
        song.mode = PlayMode::Pattern;
        let mut lane = PatternEvents::default();
        lane.target = volume;
        lane.events = vec![
            PatternEvent { tick: 0, value: 0.2 },
            PatternEvent { tick: 2 * PPQ, value: 0.9 },
        ];
        let cp = song.current_pattern as usize;
        song.patterns[cp].events.push(lane);
        shown.update(&song, 3, 3.0 * PPQ as f64, true, None);
        assert!(shown.value_of(&send).is_none());
        assert!((shown.value_of(&volume).unwrap() - 0.9).abs() < 1.0e-5);
        shown.update(&song, 3, 1.0 * PPQ as f64, true, None);
        assert!((shown.value_of(&volume).unwrap() - 0.2).abs() < 1.0e-5);

        // stopping clears it (generation moves, so the editors repaint back to the Song's values)
        let g2 = shown.generation();
        assert!(shown.update(&song, 3, 1.0 * PPQ as f64, false, None));
        assert_ne!(shown.generation(), g2);
        assert!(!shown.any());
    }

    // hotfix190qp_controls_show_a_clip_linked_to_several_controls
    #[test]
    fn controls_show_a_clip_linked_to_several_controls() {
        let half = 4 * PPQ;
        let volume = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, slot: 0, param: 0 };
        let send = AutomationTarget { kind: AutomationTargetKind::MixerSend, index: 1, slot: 2, param: 0 };
        let mut song = Song::default();
        song.mode = PlayMode::Song;
        let mut a = Automation::default();
        a.name = "Sidechain".to_string();
        a.target = volume;
        a.points.push(AutomationPoint { tick: 0, value: 0.5, tension: 0.0, ..Default::default() });
        a.points.push(AutomationPoint { tick: half, value: 0.5, tension: 0.0, ..Default::default() });
        a.links = vec![
            crate::song::automation::AutomationLink { target: volume, formula: String::new(), scale: Vec::new() },
            crate::song::automation::AutomationLink { target: send, formula: "1-Input".to_string(), scale: vec![0.0, 0.5] },
        ];
        song.automations.push(a);
        let mut c = Clip::default();
        c.kind = ClipKind::Automation;
        c.automation = 0;
        c.track = 3;
        c.start = 0;
        c.length = half;
        song.playlist.push(c);

        let mut d = AutomationDisplay::default();
        d.update(&song, 1, PPQ as f64, true, None);
        assert!((d.value_of(&volume).unwrap() - 0.5).abs() < 1e-4);
        assert!((d.value_of(&send).unwrap() - 0.25).abs() < 1e-4); // (1 - 0.5 = 0.5, through the scale 0..0.5: 0.25)

        // a plain clip of the send after it: the one that plays decides, as the renderer
        let mut plain = Automation::default();
        plain.name = "PLUCK 2 - To MUSIC BUS".to_string();
        plain.target = send;
        plain.points.push(AutomationPoint { tick: 0, value: 0.9, tension: 0.0, ..Default::default() });
        plain.points.push(AutomationPoint { tick: half, value: 0.9, tension: 0.0, ..Default::default() });
        song.automations.push(plain);
        let mut c2 = Clip::default();
        c2.kind = ClipKind::Automation;
        c2.automation = 1;
        c2.track = 4;
        c2.start = half;
        c2.length = half;
        song.playlist.push(c2);

        let mut d2 = AutomationDisplay::default();
        d2.update(&song, 1, (half + PPQ) as f64, true, None);
        assert!((d2.value_of(&send).unwrap() - 0.9).abs() < 1e-4);
        let mut d3 = AutomationDisplay::default();
        d3.update(&song, 1, PPQ as f64, true, None);
        assert!((d3.value_of(&send).unwrap() - 0.25).abs() < 1e-4);
    }

    // hotfix190qp_a_control_moved_by_hand_shows_its_own_value (the two-clips part reduced to constants here)
    #[test]
    fn a_control_moved_by_hand_shows_its_own_value() {
        let volume = target(AutomationTargetKind::MixerVolume, 1);
        let send = target(AutomationTargetKind::MixerSend, 1);
        let mut song = song_with_clip(volume);
        let mut a2 = Automation::default();
        a2.target = send;
        a2.points.push(AutomationPoint { tick: 0, value: 0.1, tension: 0.0, ..Default::default() });
        a2.points.push(AutomationPoint { tick: 16 * PPQ, value: 0.9, tension: 0.0, ..Default::default() });
        song.automations.push(a2);
        let mut c = Clip::default();
        c.kind = ClipKind::Automation;
        c.automation = 1;
        c.track = 4;
        c.start = 0;
        c.length = 16 * PPQ;
        song.playlist.push(c);

        let mut d = AutomationDisplay::default();
        let released = [volume];
        assert!(d.update(&song, 1, 5.0 * PPQ as f64, true, Some(&released)));
        assert!(d.value_of(&volume).is_none());
        assert!((d.shown(&volume, 0.66) - 0.66).abs() < 1e-6);
        assert!(d.value_of(&send).is_some());
        // released no more (Play again): the automation shows again
        assert!(d.update(&song, 1, 5.0 * PPQ as f64, true, None));
        assert!(d.value_of(&volume).is_some());
    }
}
