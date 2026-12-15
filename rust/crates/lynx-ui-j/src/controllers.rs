//! The controller outputs the "Link to internal controller" menu lists, and linking one to a target, from
//! `controllerOutputs` / `linkToController` in `src/ui/AutomationUi.cpp`.
//!
//! Boundary: `parseKeyboardController` (`FlSynths.h`) and `xy::isXyController` (`XyController.h`) are not in
//! `lynx-core` yet, so their small models live here; they move to `lynx-core` when it ports them.
//! `effectInfo(kind).name` comes from the app through [`EffectNamer`].

use lynx_core::song::automation::{Automation, AutomationTarget};
use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::controlsurface;
use lynx_core::song::mixer::EffectKind;
use lynx_core::song::Song;

use crate::automation::describe_target;
use crate::clip_links;
use crate::host::EffectNamer;

/// Fruity Keyboard Controller's edited data.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyboardControllerData {
    pub keys: [f32; 132],
    pub note_off_value: f32,
    pub auto_release: bool,
}

/// FL's Keyboard Controller state (version 2 / 3; 0 / 1 had another layout).
pub fn parse_keyboard_controller(d: &[u8]) -> Option<KeyboardControllerData> {
    if d.len() < 553 {
        return None;
    }
    let version = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
    if !(2..=3).contains(&version) {
        return None;
    }
    let mut out = KeyboardControllerData { keys: [0.0; 132], note_off_value: 0.0, auto_release: d[552] != 0 };
    for (k, v) in out.keys.iter_mut().enumerate() {
        let raw = f32::from_le_bytes([d[12 + k * 4], d[13 + k * 4], d[14 + k * 4], d[15 + k * 4]]);
        *v = if raw.is_finite() { raw.clamp(0.0, 1.0) } else { 0.0 };
    }
    let raw = f32::from_le_bytes([d[548], d[549], d[550], d[551]]);
    out.note_off_value = if raw.is_finite() { raw.clamp(0.0, 1.0) } else { 0.0 };
    Some(out)
}

/// LYNX's default Keyboard Controller state: each key rising from 0 to 1, note-off 0, auto release.
pub fn default_keyboard_controller() -> Vec<u8> {
    let mut s = vec![0u8; 553];
    s[0..4].copy_from_slice(&3u32.to_le_bytes());
    for k in 0..132 {
        let v = (k as f32 / 127.0).min(1.0);
        s[12 + k * 4..16 + k * 4].copy_from_slice(&v.to_le_bytes());
    }
    s[552] = 1;
    s
}

/// X-Y has 2 axes, X-Y-Z 3, anything else none.
pub fn xy_axes(kind: EffectKind) -> i32 {
    match kind {
        EffectKind::XyController => 2,
        EffectKind::XyzController => 3,
        _ => 0,
    }
}

pub fn is_xy_controller(kind: EffectKind) -> bool {
    xy_axes(kind) > 0
}

/// One output of a built-in controller that knobs can be linked to, as "Link to controller" lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct ControllerOutput {
    /// A mixer slot's controller effect, or
    pub track: i32,
    pub slot: i32,
    pub output: i32,
    /// A controller channel, or -1.
    pub channel: i32,
    pub label: String,
    /// An automation clip (index into `Song::automations`), or -1.
    pub automation: i32,
}

impl Default for ControllerOutput {
    fn default() -> Self {
        Self { track: -1, slot: 0, output: 0, channel: -1, label: String::new(), automation: -1 }
    }
}

/// Envelope / Keyboard Controller channels, Formula / Peak / X-Y / Control Surface mixer slots and the automation
/// clips, in FL's order.
pub fn controller_outputs(song: &Song, names: &dyn EffectNamer) -> Vec<ControllerOutput> {
    let mut out = Vec::new();
    for (c, ch) in song.channels.iter().enumerate() {
        if ch.instrument == InstrumentKind::Dashboard {
            let outputs = controlsurface::first_output(&ch.patcher.surface, ch.patcher.surface.len() as i32);
            for k in 0..outputs {
                out.push(ControllerOutput {
                    channel: c as i32,
                    output: k,
                    label: format!("{} - {}", ch.name, controlsurface::output_name(&ch.patcher.surface, k)),
                    ..Default::default()
                });
            }
            continue;
        }
        if ch.instrument != InstrumentKind::Controller {
            continue;
        }
        if parse_keyboard_controller(&ch.controller_state).is_some() {
            out.push(ControllerOutput { channel: c as i32, label: format!("{} - Key value", ch.name), ..Default::default() });
            continue;
        }
        for k in 0..8 {
            out.push(ControllerOutput { channel: c as i32, output: k, label: format!("{} - Output {}", ch.name, k + 1), ..Default::default() });
        }
    }
    for t in 0..song.mixer.size() {
        for s in 0..song.mixer[t].effects.size() {
            let kind = song.mixer[t].effects[s].kind;
            let track = if t == 0 { "Master".to_string() } else { song.mixer[t].name.clone() };
            let where_ = format!("{} ({})", if track.is_empty() { format!("Insert {t}") } else { track }, s + 1);
            match kind {
                EffectKind::FormulaController => {
                    out.push(ControllerOutput { track: t as i32, slot: s as i32, label: format!("Formula Controller {where_}"), ..Default::default() });
                }
                k if is_xy_controller(k) => {
                    let axes = ["X", "Y", "Z"];
                    for a in 0..xy_axes(k) {
                        out.push(ControllerOutput {
                            track: t as i32,
                            slot: s as i32,
                            output: a,
                            label: format!("{} {where_} - {}", names.effect_name(k), axes[a as usize]),
                            ..Default::default()
                        });
                    }
                }
                EffectKind::ControlSurface => {
                    let surface = &song.mixer[t].effects[s].patcher.surface;
                    let outputs = controlsurface::first_output(surface, surface.len() as i32);
                    for k in 0..outputs {
                        out.push(ControllerOutput {
                            track: t as i32,
                            slot: s as i32,
                            output: k,
                            label: format!("Control Surface {where_} - {}", controlsurface::output_name(surface, k)),
                            ..Default::default()
                        });
                    }
                }
                EffectKind::PeakController => {
                    for (k, what) in [(1, "Peak"), (2, "LFO"), (0, "Peak + LFO")] {
                        out.push(ControllerOutput {
                            track: t as i32,
                            slot: s as i32,
                            output: k,
                            label: format!("Peak Controller {where_} - {what}"),
                            ..Default::default()
                        });
                    }
                }
                _ => {}
            }
        }
    }
    for (a, clip) in song.automations.iter().enumerate() {
        if clip_links::linkable(clip) {
            out.push(ControllerOutput { automation: a as i32, label: clip.name.clone(), ..Default::default() });
        }
    }
    out
}

/// Drives `target` live from `source` (replacing its previous controller link). An automation clip links the clip to
/// the target: with `remove_conflicts` the clip drives it alone, without it the target joins the clip's links.
pub fn link_to_controller(song: &mut Song, target: AutomationTarget, source: &ControllerOutput, remove_conflicts: bool) {
    if source.automation >= 0 {
        let mut clip = source.automation;
        for i in (0..song.automations.size() as i32).rev() {
            if i != clip && song.automations[i as usize].is_live() && song.automations[i as usize].target == target {
                song.remove_automation(i);
                if i < clip {
                    clip -= 1; // the clip's index moves down with each live link removed before it
                }
            }
        }
        clip_links::link(song, clip, target, remove_conflicts);
        return;
    }
    let name = format!("{} <- {}", describe_target(song, &target), source.label);
    for i in (0..song.automations.size() as i32).rev() {
        if song.automations[i as usize].is_live() && song.automations[i as usize].target == target {
            song.remove_automation(i);
        }
    }
    let mut a = Automation::default();
    a.name = name;
    a.target = target;
    a.source.track = source.track;
    a.source.slot = source.slot;
    a.source.output = source.output;
    a.source.channel = source.channel;
    song.automations.push(a);
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::AutomationTargetKind;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::mixer::MixerTrack;

    struct Names;
    impl EffectNamer for Names {
        fn effect_name(&self, kind: EffectKind) -> String {
            format!("{kind:?}")
        }
    }

    fn target(kind: AutomationTargetKind, index: i32) -> AutomationTarget {
        AutomationTarget { kind, index, ..Default::default() }
    }

    #[test]
    fn the_keyboard_state_parses_versions_2_and_3() {
        let d = default_keyboard_controller();
        let k = parse_keyboard_controller(&d).unwrap();
        assert_eq!(k.keys[0], 0.0);
        assert!((k.keys[127] - 1.0).abs() < 1e-6);
        assert!(k.auto_release);
        assert_eq!(k.note_off_value, 0.0);
        // too short / old versions
        assert!(parse_keyboard_controller(&d[..100]).is_none());
        let mut old = d.clone();
        old[0..4].copy_from_slice(&1u32.to_le_bytes());
        assert!(parse_keyboard_controller(&old).is_none());
        // not finite / out of range values are clamped
        let mut odd = d.clone();
        odd[12..16].copy_from_slice(&f32::NAN.to_le_bytes());
        odd[16..20].copy_from_slice(&5.0f32.to_le_bytes());
        let k = parse_keyboard_controller(&odd).unwrap();
        assert_eq!(k.keys[0], 0.0);
        assert_eq!(k.keys[1], 1.0);
    }

    #[test]
    fn xy_axes_of_the_controller_effects() {
        assert_eq!(xy_axes(EffectKind::XyController), 2);
        assert_eq!(xy_axes(EffectKind::XyzController), 3);
        assert!(!is_xy_controller(EffectKind::PeakController));
        assert!(is_xy_controller(EffectKind::XyzController));
    }

    #[test]
    fn the_output_list_follows_channels_slots_and_clips() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { instrument: InstrumentKind::Controller, name: "Env".into(), ..Default::default() });
        s.channels.push(ChannelDef {
            instrument: InstrumentKind::Controller,
            name: "Keys".into(),
            controller_state: default_keyboard_controller(),
            ..Default::default()
        });
        s.mixer.resize(2, MixerTrack::default());
        s.mixer[1].name = "Insert 1".into();
        s.mixer[1].effects.push(lynx_core::song::mixer::EffectSlot { kind: EffectKind::XyController, ..Default::default() });
        s.mixer[1].effects.push(lynx_core::song::mixer::EffectSlot { kind: EffectKind::PeakController, ..Default::default() });
        s.automations.push(Automation { name: "Clip A".into(), ..Default::default() });
        s.automations.push(Automation { name: "Tempo".into(), target: target(AutomationTargetKind::Tempo, 0), ..Default::default() });

        let out = controller_outputs(&s, &Names);
        let labels: Vec<&str> = out.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels.iter().filter(|l| **l == "Env - Output 1").count(), 1);
        assert!(labels.contains(&"Keys - Key value"));
        assert!(labels.contains(&"XyController Insert 1 (1) - X"));
        assert!(labels.contains(&"XyController Insert 1 (1) - Y"));
        assert!(labels.contains(&"Peak Controller Insert 1 (2) - Peak"));
        assert!(labels.contains(&"Peak Controller Insert 1 (2) - LFO"));
        assert!(labels.contains(&"Peak Controller Insert 1 (2) - Peak + LFO"));
        assert!(labels.contains(&"Clip A"));
        assert!(!labels.contains(&"Tempo"));
        // the clips come last
        assert_eq!(out.last().unwrap().automation, 0);
    }

    #[test]
    fn linking_a_clip_removes_conflicts_or_joins_the_links() {
        let mut s = Song::default();
        // a live link before the clip moves the clip's index down when it goes
        s.automations.push(Automation {
            target: target(AutomationTargetKind::MixerVolume, 1),
            source: lynx_core::song::automation::AutomationLiveSource { track: 5, ..Default::default() },
            ..Default::default()
        });
        s.automations.push(Automation { target: target(AutomationTargetKind::MixerVolume, 2), ..Default::default() });
        let source = ControllerOutput { automation: 1, ..Default::default() };
        link_to_controller(&mut s, target(AutomationTargetKind::MixerVolume, 1), &source, true);
        assert_eq!(s.automations.size(), 1);
        assert!(s.automations[0].links.is_empty());
        assert_eq!(s.automations[0].target, target(AutomationTargetKind::MixerVolume, 1));

        let mut s = Song::default();
        s.automations.push(Automation { target: target(AutomationTargetKind::MixerVolume, 1), ..Default::default() });
        link_to_controller(&mut s, target(AutomationTargetKind::MixerPan, 1), &ControllerOutput { automation: 0, ..Default::default() }, false);
        assert_eq!(s.automations[0].links.len(), 2);
    }

    #[test]
    fn keyboard_state_boundaries() {
        let mut d = default_keyboard_controller();
        d[0..4].copy_from_slice(&2u32.to_le_bytes()); // version 2 is the same layout
        d[552] = 0;
        let k = parse_keyboard_controller(&d).unwrap();
        assert!(!k.auto_release);
        assert_eq!(d.len(), 553);
        assert!(parse_keyboard_controller(&d[..552]).is_none());
        // the note-off value is clamped like the keys
        d[548..552].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(parse_keyboard_controller(&d).unwrap().note_off_value, 0.0);
        d[548..552].copy_from_slice(&(-1.0f32).to_le_bytes());
        assert_eq!(parse_keyboard_controller(&d).unwrap().note_off_value, 0.0);
        d[548..552].copy_from_slice(&2.0f32.to_le_bytes());
        assert_eq!(parse_keyboard_controller(&d).unwrap().note_off_value, 1.0);
    }

    #[test]
    fn dashboard_surface_and_insert_outputs() {
        use lynx_core::song::values::{SurfaceControl, SurfaceControlKind};
        let mut s = Song::default();
        let mut dash = ChannelDef { instrument: InstrumentKind::Dashboard, name: "Dash".into(), ..Default::default() };
        dash.patcher.surface = controlsurface::starter_controls();
        s.channels.push(dash);
        s.mixer.resize(2, MixerTrack::default());
        s.mixer[0].effects.push(lynx_core::song::mixer::EffectSlot { kind: EffectKind::ControlSurface, ..Default::default() });
        s.mixer[0].effects[0].patcher.surface = vec![SurfaceControl { name: "XY".into(), kind: SurfaceControlKind::Xy, ..Default::default() }];
        s.mixer[1].effects.push(lynx_core::song::mixer::EffectSlot { kind: EffectKind::FormulaController, ..Default::default() });
        // a live controller clip is not an "Automation clips" entry
        s.automations.push(Automation {
            name: "Live".into(),
            source: lynx_core::song::automation::AutomationLiveSource { track: 1, ..Default::default() },
            ..Default::default()
        });
        let labels: Vec<String> = controller_outputs(&s, &Names).into_iter().map(|o| o.label).collect();
        // the Dashboard's first output is its knob 1, the second knob 2
        assert!(labels.contains(&"Dash - Knob 1".to_string()));
        assert!(labels.contains(&"Dash - Knob 2".to_string()));
        // insert 0 is the Master; an unnamed insert falls back to "Insert n"
        assert!(labels.contains(&"Control Surface Master (1) - XY X".to_string()));
        assert!(labels.contains(&"Control Surface Master (1) - XY Y".to_string()));
        assert!(labels.contains(&"Formula Controller Insert 1 (1)".to_string()));
        assert!(!labels.contains(&"Live".to_string()));
    }

    #[test]
    fn a_clip_that_cannot_link_is_left_alone() {
        let mut s = Song::default();
        s.automations.push(Automation { target: target(AutomationTargetKind::MixerVolume, 1), ..Default::default() });
        // no such clip: nothing changes
        link_to_controller(&mut s, target(AutomationTargetKind::MixerPan, 1), &ControllerOutput { automation: 9, ..Default::default() }, true);
        assert_eq!(s.automations[0].target, target(AutomationTargetKind::MixerVolume, 1));
        assert!(s.automations[0].links.is_empty());
        // a live controller link is replaced, however many point at the target
        for _ in 0..2 {
            s.automations.push(Automation {
                target: target(AutomationTargetKind::MixerVolume, 1),
                source: lynx_core::song::automation::AutomationLiveSource { track: 2, ..Default::default() },
                ..Default::default()
            });
        }
        let source = ControllerOutput { track: 3, slot: 0, output: 1, label: "Formula Controller - X".into(), ..Default::default() };
        link_to_controller(&mut s, target(AutomationTargetKind::MixerVolume, 1), &source, true);
        assert_eq!(s.automations.size(), 2); // the plain clip, then the one new live link
        assert_eq!(s.automations[1].source.track, 3);
        assert_eq!(s.automations[1].source.output, 1);
    }

    #[test]
    fn linking_a_live_controller_replaces_the_old_link() {
        let mut s = Song::default();
        s.automations.push(Automation {
            target: target(AutomationTargetKind::MixerVolume, 1),
            source: lynx_core::song::automation::AutomationLiveSource { track: 2, ..Default::default() },
            ..Default::default()
        });
        let source = ControllerOutput { track: 3, slot: 1, output: 2, label: "Peak Controller - Peak".into(), ..Default::default() };
        link_to_controller(&mut s, target(AutomationTargetKind::MixerVolume, 1), &source, true);
        assert_eq!(s.automations.size(), 1);
        assert_eq!(s.automations[0].source.track, 3);
        assert_eq!(s.automations[0].source.slot, 1);
        assert_eq!(s.automations[0].source.output, 2);
        assert_eq!(s.automations[0].target, target(AutomationTargetKind::MixerVolume, 1));
        assert!(s.automations[0].name.ends_with("<- Peak Controller - Peak"));
    }
}
