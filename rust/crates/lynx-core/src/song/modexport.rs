//! Round 190ox (modulators stage 2): LYNX's modulators in an .flp. FL Studio has no modulators; what it has that plays
//! the same is an automation clip, with FL's own clip LFO (AutomationLfo) for a tempo-synced LFO. So each route whose
//! modulator follows the song position alone becomes one automation clip over the song on a free Playlist track:
//!   - an LFO (synced): a flat clip at the base with the clip LFO on (FL's LFO is a bent triangle: a triangle is exact,
//!     saw and square are FL's skew / tension extremes, a sine the closest tension; random shapes are baked as points);
//!   - steps and random (synced): baked as points, FL's Hold mode between them (exact without glide / smoothing);
//!   - a macro: a flat clip at base + depth × its value (exact).
//! Everything else is listed as lost: followers, envelopes, keytrack / velocity, free-running rates, a target that has
//! its own automation clips or lanes, a target FL has no parameter for (the exporter reports that one).
//! Port of `core/ModulatorExport.{h,cpp}`.

use super::automation::{Automation, AutomationLfo, AutomationPoint, AutomationTarget, AutomationTargetKind};
use super::clip::{Clip, ClipKind};
use super::links::{ModKind, ModShape, Modulator, PlaylistTrackMode};
use super::meter::PPQ;
use super::song::Song;
use crate::cowvector::CowVector;
use crate::flcurve;

const FULL: f64 = 4294967296.0; // the clip LFO's phase units per cycle

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Result {
    pub clips: i32,              // automation clips written
    pub notes: Vec<String>,      // what was approximated
    pub lost: Vec<String>,       // what FL cannot play
}

// the largest gap between FL's bent triangle at `tension` and a sine, over one cycle from the LFO's start
fn sine_gap(tension: i32) -> f32 {
    let mut worst = 0.0f32;
    for k in 0..256 {
        let c = k as f64 / 256.0;
        // the LFO starts mid-way up its rising ramp: φ = 3/4 of a cycle with no skew
        let at = ((0.75 * FULL + c * FULL) % FULL) as u64 as u32;
        let y = AutomationLfo::shape(at, tension, 0, 0, false);
        worst = worst.max((y - (c * 6.283185307179586).sin() as f32).abs());
    }
    worst
}

fn automated_elsewhere(song: &Song, target: &AutomationTarget) -> bool {
    for (a, automation) in song.automations.iter().enumerate() {
        if automation.target != *target {
            continue;
        }
        if automation.is_live() {
            return true;
        }
        if song.playlist.iter().any(|c| c.kind == ClipKind::Automation && c.automation == a as i32) {
            return true;
        }
        if song.playlist_tracks.iter().any(|t| t.lanes.iter().any(|lane| lane.automation == a as i32)) {
            return true;
        }
    }
    false
}

// the first Playlist track free over [0, length) (instrument tracks take no automation clips)
fn free_track(song: &Song, length: i64) -> i32 {
    let mut t = 0;
    loop {
        if t < song.playlist_tracks.len() as i32 && song.playlist_tracks[t as usize].mode == PlaylistTrackMode::Instrument {
            t += 1;
            continue;
        }
        let busy = song.playlist.iter().any(|c| c.track == t && c.start < length && c.end() > 0);
        if !busy {
            return t;
        }
        t += 1;
    }
}

fn describe(m: &Modulator) -> String {
    format!("Modulator '{}' ({})", m.name, Modulator::kind_name(m.kind))
}

// The clip LFO's tension (−128..128) whose bent triangle is closest to a sine (the largest gap over a cycle).
pub fn sine_tension() -> i32 {
    let mut best_tension = 0;
    let mut best_gap = sine_gap(0);
    for t in -128..=128 {
        let g = sine_gap(t);
        if g < best_gap {
            best_gap = g;
            best_tension = t;
        }
    }
    best_tension
}

// Turns the song's modulators into automation clips (as above) and removes them; `song` is the exporter's copy.
pub fn bake_for_fl(song: &mut Song) -> Result {
    let mut result = Result::default();
    if song.modulators.is_empty() {
        return result;
    }
    let end = (PPQ * 4).max(song.song_length());
    let modulators = std::mem::take(&mut song.modulators);
    song.modulators.clear(); // (from here on the targets play their own values; macro targets are unlinked below)
    song.for_each_target(|t| {
        if t.kind == AutomationTargetKind::ModulatorMacro {
            *t = AutomationTarget::default();
        }
    });

    for m in &modulators {
        for r in &m.routes {
            if r.depth == 0.0 {
                continue;
            }
            let where_ = describe(m);
            if !m.deterministic() {
                let what = match m.kind {
                    ModKind::Follower => "an insert's level",
                    ModKind::Envelope => "a channel's notes",
                    ModKind::Keytrack | ModKind::Velocity => "the last note",
                    _ => "a free-running rate",
                };
                result.lost.push(format!("{where_}: FL has no modulator that follows {what}; the target keeps its own value"));
                continue;
            }
            if !Modulator::can_modulate(song, &r.target) {
                continue; // (nothing it moved)
            }
            if automated_elsewhere(song, &r.target) {
                result.lost.push(format!("{where_}: its target has its own automation in the project, which FL plays alone"));
                continue;
            }
            let hosted = Modulator::is_hosted_target(song, &r.target);
            if hosted && r.base < 0.0 {
                continue;
            }
            let base = if hosted { r.base } else { song.modulation_base(&r.target).clamp(0.0, 1.0) };
            let value_at = |y: f32| (base + r.depth * y).clamp(0.0, 1.0);

            let mut a = Automation::default();
            a.name = format!("{} - {}%", m.name, (r.depth * 100.0).round() as i64);
            a.target = r.target;
            let step_ticks = (m.beats * PPQ as f64).max(1.0);

            if m.kind == ModKind::Macro {
                let y = if m.unipolar { m.macro_value } else { m.macro_value * 2.0 - 1.0 };
                a.points = CowVector::from_vec(vec![
                    AutomationPoint { tick: 0, value: value_at(y), tension: 0.0, mode: 0 },
                    AutomationPoint { tick: end, value: value_at(y), tension: 0.0, mode: 0 },
                ]);
            } else if m.kind == ModKind::Lfo && m.shape != ModShape::Random && m.shape != ModShape::SmoothRandom {
                // a flat clip at the centre with FL's clip LFO: added, tempo-synced, the phase with the song
                let centre = if m.unipolar { base + r.depth * 0.5 } else { base };
                let amount = if m.unipolar { r.depth * 0.5 } else { r.depth }; // (the swing either way)
                a.points = CowVector::from_vec(vec![
                    AutomationPoint { tick: 0, value: centre.clamp(0.0, 1.0), tension: 0.0, mode: 0 },
                    AutomationPoint { tick: end, value: centre.clamp(0.0, 1.0), tension: 0.0, mode: 0 },
                ]);
                let lfo = &mut a.lfo;
                lfo.on = true;
                lfo.add = true;
                lfo.flags = 1 | 2;
                // apply(): value + 0.5 × output × level / 128: level = 256 × amount (FL's knob ends at ±128)
                let level = (256.0f32 * amount).round() as i32;
                lfo.level = level.clamp(-128, 128);
                if level != lfo.level {
                    result.notes.push(format!(
                        "{where_}: depth beyond FL's LFO level, played at {}%",
                        if lfo.level > 0 { 50 } else { -50 }
                    ));
                }
                lfo.speed = AutomationLfo::speed_for_beats(m.beats);
                let played = 1.0 / AutomationLfo::cycles_per_beat(lfo.speed).max(1.0e-12);
                if (played - m.beats).abs() > m.beats * 1.0e-3 {
                    result.notes.push(format!("{where_}: its rate rounded to FL's LFO speed"));
                }
                let mut phase = m.phase as f64;
                match m.shape {
                    ModShape::Triangle => {} // (exact)
                    ModShape::Sine => {
                        lfo.tension = sine_tension();
                        result.notes.push(format!(
                            "{where_}: the sine plays as FL's LFO with tension {} (a bent triangle)",
                            lfo.tension
                        ));
                    }
                    ModShape::SawUp => {
                        lfo.skew = 128;
                        phase -= 0.5;
                    }
                    ModShape::SawDown => lfo.skew = -128,
                    ModShape::Square => {
                        lfo.tension = 128; // (FL's steepest bend: a square with short ramps)
                        result.notes.push(format!("{where_}: the square plays as FL's LFO at full tension (short ramps at its edges)"));
                    }
                    ModShape::Random | ModShape::SmoothRandom => {}
                }
                phase -= phase.floor();
                lfo.phase = ((phase * FULL) % FULL) as u64 as u32;
            } else {
                // steps, random, an LFO's random shapes: the values baked as points
                let smooth_shape = if m.kind == ModKind::Lfo {
                    m.shape == ModShape::SmoothRandom
                } else if m.kind == ModKind::Steps {
                    m.glide > 0.0
                } else {
                    m.smooth > 0.0
                };
                let per_step: i64 = if smooth_shape { 8 } else { 1 };
                if smooth_shape {
                    result.notes.push(format!("{where_}: its glide is drawn with 8 points a step"));
                }
                let steps_in_song = ((end as f64) / step_ticks).ceil() as i64;
                if steps_in_song * per_step > 20000 {
                    result.lost.push(format!("{where_}: too many steps for an automation clip"));
                    continue;
                }
                let mut k: i64 = 0;
                loop {
                    let at = k as f64 / per_step as f64; // in steps (cycles for an LFO)
                    let tick = (at * step_ticks).round() as i64;
                    if tick > end {
                        break;
                    }
                    let y = if m.kind == ModKind::Lfo { m.output(at + 1.0e-9) } else { m.step_output(at + 1.0e-9) };
                    let p = AutomationPoint {
                        tick,
                        value: value_at(y),
                        tension: 0.0,
                        mode: if smooth_shape { flcurve::SINGLE_CURVE as u8 } else { flcurve::HOLD as u8 },
                    };
                    let points = a.points.edit();
                    if let Some(last) = points.last_mut() {
                        if last.tick == tick {
                            *last = p;
                        } else {
                            points.push(p);
                        }
                    } else {
                        points.push(p);
                    }
                    k += 1;
                }
            }

            song.automations.push(a);
            let mut clip = Clip::default();
            clip.kind = ClipKind::Automation;
            clip.automation = song.automations.size() as i32 - 1;
            clip.start = 0;
            clip.length = end;
            clip.track = free_track(song, end);
            song.playlist.push(clip);
            result.clips += 1;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::clip::Clip;
    use crate::song::links::{ModRoute, ModShape};
    use crate::song::pattern::Pattern;

    fn target(kind: AutomationTargetKind, index: i32) -> AutomationTarget {
        AutomationTarget { kind, index, slot: 0, param: 0 }
    }

    // mod190ox_flp_export_bakes_what_fl_can_play (the bakeForFl half; the .flp writer is another port)
    #[test]
    fn flp_export_bakes_what_fl_can_play() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(4));
        song.playlist.clear();
        let mut pc = Clip::default(); // a pattern clip so the song has a length
        pc.pattern = 0;
        pc.length = 16 * PPQ;
        song.patterns.resize(1, Pattern::default());
        song.playlist.push(pc);

        let mut tri = Modulator::default(); // a synced triangle LFO on insert 1's pan: FL's clip LFO, exact
        tri.name = "LFO 1".to_string();
        tri.shape = ModShape::Triangle;
        tri.beats = 2.0;
        tri.routes = vec![ModRoute { target: target(AutomationTargetKind::MixerPan, 1), depth: 0.25, base: -1.0 }];
        song.modulators.push(tri.clone());
        let mut steps = Modulator::make(ModKind::Steps); // steps on insert 2's volume: points, Hold
        steps.name = "Steps 1".to_string();
        steps.routes = vec![ModRoute { target: target(AutomationTargetKind::MixerVolume, 2), depth: 0.2, base: -1.0 }];
        song.modulators.push(steps.clone());
        let mut mac = Modulator::make(ModKind::Macro); // a macro: a flat clip
        mac.name = "Macro 1".to_string();
        mac.macro_value = 0.5;
        mac.routes = vec![ModRoute { target: target(AutomationTargetKind::MixerVolume, 3), depth: 0.2, base: -1.0 }];
        song.modulators.push(mac.clone());
        let mut follower = Modulator::make(ModKind::Follower); // lost
        follower.name = "Follower 1".to_string();
        follower.routes = vec![ModRoute { target: target(AutomationTargetKind::MixerPan, 2), depth: 0.5, base: -1.0 }];
        song.modulators.push(follower);

        let mut baked = song.clone();
        let result = bake_for_fl(&mut baked);
        assert_eq!(result.clips, 3);
        assert_eq!(result.lost.len(), 1);
        assert!(result.lost[0].contains("Follower 1"), "{}", result.lost[0]);
        assert!(result.lost[0].contains("an insert's level"));
        assert!(baked.modulators.is_empty() && baked.automations.size() == 3);
        // the LFO clip plays what the modulator played (LYNX plays FL's clip LFO as FL does)
        let lfo_clip = &baked.automations[0];
        assert!(lfo_clip.lfo.on && lfo_clip.lfo.add && lfo_clip.lfo.level == 64);
        assert_eq!(lfo_clip.target, tri.routes[0].target);
        assert_eq!(lfo_clip.name, "LFO 1 - 25%");
        let base = song.modulation_base(&tri.routes[0].target);
        for beat in [0.1, 0.5, 0.9, 1.3, 1.77, 3.2, 7.5] {
            let tick = beat * PPQ as f64;
            let want = (base + 0.25 * tri.output(beat / 2.0)).clamp(0.0, 1.0);
            assert!((lfo_clip.play_at(tick, tick) - want).abs() < 2.0e-3, "beat {beat}: {} vs {want}", lfo_clip.play_at(tick, tick));
        }
        // the steps clip: Hold points with the step values
        let step_clip = &baked.automations[1];
        let step_base = song.modulation_base(&steps.routes[0].target);
        for step in [0.5, 1.5, 5.5, 12.25] {
            let want = (step_base + 0.2 * steps.step_output(step)).clamp(0.0, 1.0);
            assert!((step_clip.value_at(step * 0.25 * PPQ as f64) - want).abs() < 1.0e-5, "step {step}");
        }
        assert!(step_clip.points.iter().all(|p| p.mode == flcurve::HOLD as u8));
        // the macro: base + 0.2 × 0.5 (unipolar)
        assert!((baked.automations[2].value_at(PPQ as f64) - (song.modulation_base(&mac.routes[0].target) + 0.1).clamp(0.0, 1.0)).abs() < 1.0e-6);
        // each on a free track over the song
        assert_eq!(baked.playlist.iter().filter(|c| c.kind == ClipKind::Automation).count(), 3);
        assert!(sine_tension().abs() <= 128);
    }

    #[test]
    fn sine_and_square_shapes_are_noted_and_clamped() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(2));
        song.playlist.clear();
        let mut sine = Modulator::default();
        sine.name = "Sine 1".to_string();
        sine.shape = ModShape::Sine;
        sine.beats = 1.0;
        sine.routes = vec![ModRoute { target: target(AutomationTargetKind::MixerVolume, 1), depth: 0.75, base: -1.0 }];
        song.modulators.push(sine);
        let mut square = Modulator::default();
        square.name = "Square 1".to_string();
        square.shape = ModShape::Square;
        square.beats = 1.0;
        square.routes = vec![ModRoute { target: target(AutomationTargetKind::MixerPan, 1), depth: 0.25, base: -1.0 }];
        song.modulators.push(square);
        // a depth beyond the LFO knob, and a free-running LFO (lost), and a zero-depth route (skipped silently)
        let mut deep = Modulator::default();
        deep.name = "Deep 1".to_string();
        deep.shape = ModShape::Triangle;
        deep.routes = vec![ModRoute { target: target(AutomationTargetKind::MixerVolume, 0), depth: 0.9, base: -1.0 }];
        song.modulators.push(deep);
        let mut free = Modulator::default();
        free.name = "Free 1".to_string();
        free.sync = false;
        free.routes = vec![ModRoute { target: target(AutomationTargetKind::MixerVolume, 0), depth: 0.25, base: -1.0 }];
        song.modulators.push(free);
        let mut zero = Modulator::default();
        zero.name = "Zero 1".to_string();
        zero.routes = vec![ModRoute { target: target(AutomationTargetKind::MixerPan, 0), depth: 0.0, base: -1.0 }];
        song.modulators.push(zero);

        let result = bake_for_fl(&mut song);
        assert_eq!(result.clips, 3);
        assert_eq!(result.lost.len(), 1);
        assert!(result.lost[0].contains("Free 1") && result.lost[0].contains("a free-running rate"), "{}", result.lost[0]);
        assert!(result.notes.iter().any(|n| n.contains("Sine 1") && n.contains("bent triangle")));
        assert!(result.notes.iter().any(|n| n.contains("Square 1") && n.contains("full tension")));
        assert!(result.notes.iter().any(|n| n.contains("Deep 1") && n.contains("depth beyond FL's LFO level, played at 50%")));
        assert_eq!(song.automations[0].lfo.tension, sine_tension());
        assert_eq!(song.automations[1].lfo.tension, 128);
        assert_eq!(song.automations[2].lfo.level, 128); // 256 × 0.9 clamped to the knob's end
    }

    #[test]
    fn a_target_with_its_own_automation_is_lost() {
        let mut song = Song::make_default();
        song.mixer = CowVector::from_vec(Song::default_mixer(2));
        song.playlist.clear();
        let tgt = target(AutomationTargetKind::MixerVolume, 1);
        let mut existing = Automation::default();
        existing.target = tgt;
        existing.points = CowVector::from_vec(vec![AutomationPoint { tick: 0, value: 0.4, tension: 0.0, mode: 0 }]);
        song.automations.push(existing);
        let mut clip = Clip::default();
        clip.kind = ClipKind::Automation;
        clip.automation = 0;
        clip.length = PPQ * 4;
        song.playlist.push(clip);
        let mut mac = Modulator::make(ModKind::Macro);
        mac.name = "Macro 1".to_string();
        mac.macro_value = 0.5;
        mac.routes = vec![ModRoute { target: tgt, depth: 0.2, base: -1.0 }];
        song.modulators.push(mac);
        // a macro's own automation elsewhere does not block a different target, and the macro targets get unlinked
        let result = bake_for_fl(&mut song);
        assert_eq!(result.clips, 0);
        assert_eq!(result.lost.len(), 1);
        assert!(result.lost[0].contains("its target has its own automation"));
        assert!(song.modulators.is_empty());
    }

    #[test]
    fn no_modulators_is_a_no_op() {
        let mut song = Song::make_default();
        let result = bake_for_fl(&mut song);
        assert_eq!(result, Result::default());
    }
}
