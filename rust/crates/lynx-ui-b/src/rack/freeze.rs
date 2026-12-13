//! Port of the Channel Rack's Freeze decisions in `src/ui/ChannelRackComponent.cpp` (and the freeze menu entries of
//! `buildChannelMenu`): the hint, the refusal of an edit, the batched targets and the unfreeze.

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::values::{FreezeState, StandIn};
use lynx_core::song::Song;

/// Whether the channel's instrument is unloaded and its rendered audio plays.
pub fn is_frozen(song: &Song, channel: i32) -> bool {
    channel >= 0 && (channel as usize) < song.channels.size() && song.channels[channel as usize].freeze.on()
}

/// The hint bar's text for a frozen channel.
pub fn frozen_hint(audio_missing: bool, out_of_date: bool) -> &'static str {
    if audio_missing {
        "Frozen, but its audio files are missing: the instrument plays instead.  [RMB] Re-freeze or Unfreeze"
    } else if out_of_date {
        "Frozen, out of date (changed since the freeze): the old audio plays.  [RMB] Re-freeze"
    } else {
        "Frozen: its rendered audio plays and its instrument is unloaded (no CPU, no RAM).  [RMB] Unfreeze to edit"
    }
}

/// The notice an edit of a frozen channel posts; None when the edit may go on.
pub fn refuse_frozen_edit(song: &Song, channel: i32) -> Option<String> {
    if !is_frozen(song, channel) {
        return None;
    }
    Some(format!(
        "{} is frozen: Unfreeze to edit ([RMB] on the channel, Unfreeze)",
        song.channels[channel as usize].name
    ))
}

/// The channels a Freeze / Unfreeze / Re-freeze menu entry acts on: the clicked channel, or every selected channel
/// whose freeze state is the clicked one when several are selected and the clicked one is among them.
pub fn menu_targets(song: &Song, selected_rows: &[i32], channel: i32) -> Vec<u64> {
    let count = song.channels.size() as i32;
    let mut rows = selected_rows.to_vec();
    rows.sort_unstable();
    let mut targets = Vec::new();
    if rows.len() > 1 && rows.binary_search(&channel).is_ok() {
        let clicked = song.channels[channel as usize].freeze.on();
        for r in rows {
            if r >= 0 && r < count && song.channels[r as usize].freeze.on() == clicked {
                targets.push(song.channels[r as usize].uid);
            }
        }
    } else {
        targets.push(song.channels[channel as usize].uid);
    }
    targets
}

/// (Freeze, Unfreeze, Re-freeze) labels: "selected channels" with several targets.
pub fn menu_labels(frozen: bool, several: bool) -> (&'static str, &'static str, &'static str) {
    if !frozen {
        (if several { "Freeze selected channels" } else { "Freeze" }, "Unfreeze", "Re-freeze")
    } else {
        (
            "Freeze",
            if several { "Unfreeze selected channels" } else { "Unfreeze" },
            if several { "Re-freeze selected channels" } else { "Re-freeze" },
        )
    }
}

/// The channels a batched Freeze goes on with, and those refused with their reason (each named, as the C++ round
/// 190bj fix).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FreezePlan {
    pub go: Vec<u64>,
    pub refused: Vec<(String, String)>,
}

/// With several channels, the ones that can't be frozen are named with their reason and the others are frozen.
pub fn freeze_plan(song: &Song, uids: &[u64], refusal: impl Fn(&Song, i32) -> Option<String>) -> FreezePlan {
    let mut plan = FreezePlan::default();
    let several = uids.len() > 1;
    for &uid in uids {
        let Some(channel) = song.channels.iter().position(|c| c.uid == uid && uid != 0) else {
            continue;
        };
        let channel = channel as i32;
        if several {
            if let Some(why) = refusal(song, channel) {
                plan.refused.push((song.channels[channel as usize].name.clone(), why));
                continue;
            }
        }
        plan.go.push(uid);
    }
    plan
}

/// Why `channel` cannot be frozen, as a sentence for the user; None = go. Port of `freeze::whyNot`
/// (`src/core/StandIns.cpp`); the installed-plugin check stays with the host's engine.
pub fn why_not_freeze(song: &Song, channel: i32) -> Option<&'static str> {
    if channel < 0 || channel as usize >= song.channels.size() {
        return Some("There is no such channel.");
    }
    let c = &song.channels[channel as usize];
    use InstrumentKind as K;
    match c.instrument {
        K::AudioClip => return Some("An audio clip is audio already: there is nothing to freeze."),
        K::Controller | K::MidiOut | K::Layer | K::Dashboard | K::Voltage | K::Vfx | K::Fruitydance | K::Wasp | K::Videoplayer => {
            return Some("This channel makes no sound of its own: there is nothing to freeze.")
        }
        _ => {}
    }
    if c.instrument == K::Plugin && c.plugin.id.is_empty() {
        return Some("This channel's plugin is not loaded: there is nothing to render.");
    }
    if c.instrument == K::Plugin && c.plugin.outputs.iter().any(|o| o.offset != 0) {
        return Some("This plugin sends outputs to other mixer inserts (Processing > Connections): one frozen audio file could not keep them apart.");
    }
    if c.instrument == K::Patcher && !c.patcher.output_tracks.is_empty() {
        return Some("This Patcher sends outputs to other mixer inserts: one frozen audio file could not keep them apart.");
    }
    if song.channels.iter().any(|o| o.instrument == K::Layer && o.layer.children.contains(&channel)) {
        return Some("A Layer channel plays this channel: remove it from the Layer to freeze it.");
    }
    if song.automations.iter().any(|a| a.is_live() && a.target.kind == lynx_core::song::automation::AutomationTargetKind::ChannelParam && a.target.index == channel) {
        return Some("A controller is linked to this instrument's knobs and moves them live: frozen audio could not follow it.");
    }
    if song.performance_mode {
        return Some("Performance mode launches clips live: a frozen channel could not follow them.");
    }
    if let Some(grid) = &song.clip_grid {
        for clip in &grid.clips {
            if clip.kind == lynx_core::song::ClipKind::Pattern && clip.pattern >= 0 && (clip.pattern as usize) < song.patterns.len()
                && song.patterns[clip.pattern as usize].notes.iter().any(|n| n.channel == channel) {
                return Some("This channel plays in clips of the clip grid, launched live: a frozen channel could not follow them.");
            }
        }
    }
    None
}

/// A channel freeze of one of these holds volume / pan in the stems (C++ `levelsShapeSound`).
pub fn levels_shape_sound(song: &Song, channel: i32) -> bool {
    channel >= 0
        && (channel as usize) < song.channels.size()
        && matches!(song.channels[channel as usize].instrument, InstrumentKind::Harmless | InstrumentKind::Harmor)
}

/// The rendered stems onto the channel found by its uid (C++ `freeze::apply`); false when it is gone.
pub fn apply_freeze(song: &mut Song, uid: u64, stems: Vec<StandIn>, source: &str) -> bool {
    if uid == 0 {
        return false;
    }
    for c in song.channels.edit().iter_mut() {
        if c.uid == uid {
            c.freeze.stems = stems;
            c.freeze.source = source.into();
            c.freeze.insert = 0;
            c.freeze.levels = matches!(c.instrument, InstrumentKind::Harmless | InstrumentKind::Harmor);
            return true;
        }
    }
    false
}

/// The stem renderer the host runs (C++ `sessionpack::renderFreeze`): rendering a channel to audio files.
pub trait FreezeRenderer {
    fn render_freeze(&mut self, song: &Song, channel: i32) -> Result<Vec<StandIn>, String>;
}

/// Freezes one channel now: refuses with the reason, renders through the host, applies by uid.
/// On any failure the song is unchanged and the reason is the error ("" from the renderer reads "cancelled").
pub fn freeze_channel_now(song: &mut Song, channel: i32, renderer: &mut dyn FreezeRenderer) -> Result<FreezeState, String> {
    if let Some(why) = why_not_freeze(song, channel) {
        return Err(why.into());
    }
    let uid = song.channels[channel as usize].uid;
    let source = format!("freeze:{}", song.channels[channel as usize].name);
    let stems = renderer.render_freeze(song, channel).map_err(|e| if e.is_empty() { "cancelled".into() } else { e })?;
    if stems.is_empty() {
        return Err("cancelled".into());
    }
    if !apply_freeze(song, uid, stems, &source) {
        return Err("cancelled".into());
    }
    Ok(song.channels[channel as usize].freeze.clone())
}

/// What a batched freeze did: the uids frozen, and each failure named with its reason.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FreezeOutcome {
    pub frozen: Vec<u64>,
    pub failed: Vec<(String, String)>,
}

/// Runs a [`freeze_plan`] through the renderer: refused channels were named by the plan, render
/// failures are named here, the rest are frozen.
pub fn execute_freeze_plan(song: &mut Song, plan: &FreezePlan, renderer: &mut dyn FreezeRenderer) -> FreezeOutcome {
    let mut out = FreezeOutcome { failed: plan.refused.clone(), ..Default::default() };
    for &uid in &plan.go {
        let Some(channel) = song.channels.iter().position(|c| c.uid == uid) else { continue };
        match freeze_channel_now(song, channel as i32, renderer) {
            Ok(_) => out.frozen.push(uid),
            Err(why) => out.failed.push((song.channels[channel].name.clone(), why)),
        }
    }
    out
}

/// Unfreezes a channel, returning the stems the caller deletes (None when it was not frozen).
pub fn unfreeze(song: &mut Song, channel: i32) -> Option<FreezeState> {
    if !is_frozen(song, channel) {
        return None;
    }
    let stems = song.channels[channel as usize].freeze.clone();
    let c = &mut song.channels[channel as usize];
    c.freeze = FreezeState::default();
    Some(stems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    fn song() -> Song {
        let mut s = Song::default();
        for i in 0..4 {
            s.channels.push(ChannelDef { name: format!("Ch{i}"), uid: i as u64 + 1, ..Default::default() });
        }
        s
    }

    #[test]
    fn hints_and_refusals() {
        assert!(frozen_hint(true, true).contains("missing"));
        assert!(frozen_hint(false, true).contains("out of date"));
        assert!(frozen_hint(false, false).contains("Unfreeze to edit"));
        let mut s = song();
        assert_eq!(refuse_frozen_edit(&s, 0), None);
        s.channels[0].freeze.stems.push(Default::default());
        assert_eq!(refuse_frozen_edit(&s, 0).unwrap(), "Ch0 is frozen: Unfreeze to edit ([RMB] on the channel, Unfreeze)");
        assert_eq!(refuse_frozen_edit(&s, 1), None);
        assert_eq!(refuse_frozen_edit(&s, 9), None);
    }

    #[test]
    fn targets_follow_the_selection_and_the_freeze_state() {
        let mut s = song();
        s.channels[1].freeze.stems.push(Default::default());
        s.channels[3].freeze.stems.push(Default::default());
        assert_eq!(menu_targets(&s, &[1], 1), vec![2]);
        // several selected, the clicked frozen one: the other frozen one joins
        assert_eq!(menu_targets(&s, &[0, 1, 3], 1), vec![2, 4]);
        // the clicked one not in the selection: itself
        assert_eq!(menu_targets(&s, &[0, 3], 1), vec![2]);
        // several selected, clicked unfrozen: only the unfrozen ones
        assert_eq!(menu_targets(&s, &[0, 1, 2], 2), vec![1, 3]);
        assert_eq!(menu_labels(false, false).0, "Freeze");
        assert_eq!(menu_labels(false, true).0, "Freeze selected channels");
        assert_eq!(menu_labels(true, true), ("Freeze", "Unfreeze selected channels", "Re-freeze selected channels"));
    }

    #[test]
    fn a_batch_names_the_refused_and_freezes_the_rest() {
        let s = song();
        let plan = freeze_plan(&s, &[1, 2, 3], |_, c| if c == 2 { Some("it is a controller".into()) } else { None });
        assert_eq!(plan.go, vec![1, 2]);
        assert_eq!(plan.refused, vec![("Ch2".to_string(), "it is a controller".to_string())]);
        // one channel: no refusal check (the dialog comes from freezeChannel itself)
        let plan = freeze_plan(&s, &[2], |_, _| Some("no".into()));
        assert_eq!(plan.go, vec![2]);
        assert!(plan.refused.is_empty());
    }

    #[test]
    fn why_not_freeze_names_each_refusal() {
        use lynx_core::song::channel::InstrumentKind;
        let mut s = song();
        assert_eq!(why_not_freeze(&s, 9), Some("There is no such channel."));
        assert_eq!(why_not_freeze(&s, 0), None);
        s.channels[0].instrument = InstrumentKind::AudioClip;
        assert!(why_not_freeze(&s, 0).unwrap().contains("audio already"));
        s.channels[0].instrument = InstrumentKind::Controller;
        assert!(why_not_freeze(&s, 0).unwrap().contains("makes no sound"));
        s.channels[0].instrument = InstrumentKind::Plugin;
        assert!(why_not_freeze(&s, 0).unwrap().contains("not loaded"));
        s.channels[0].plugin.id = "vst3:x".into();
        s.channels[0].plugin.outputs.push(lynx_core::song::values::PluginOutputRoute { offset: 2, active: -1 });
        assert!(why_not_freeze(&s, 0).unwrap().contains("other mixer inserts"));
        s.channels[0].instrument = InstrumentKind::Synth;
        s.channels[1].instrument = InstrumentKind::Layer;
        s.channels[1].layer.children = vec![0];
        assert!(why_not_freeze(&s, 0).unwrap().contains("Layer channel"));
        s.channels[1].layer.children.clear();
        s.performance_mode = true;
        assert!(why_not_freeze(&s, 0).unwrap().contains("Performance mode"));
    }

    struct FakeRenderer {
        fail: bool,
        rendered: Vec<i32>,
    }
    impl FreezeRenderer for FakeRenderer {
        fn render_freeze(&mut self, _song: &Song, channel: i32) -> Result<Vec<StandIn>, String> {
            self.rendered.push(channel);
            if self.fail {
                return Err("disk full".into());
            }
            Ok(vec![StandIn { path: format!("/renders/ch{channel}.wav"), length_ticks: 3840, ..Default::default() }])
        }
    }

    #[test]
    fn freeze_renders_applies_and_names_failures() {
        use lynx_core::song::channel::InstrumentKind;
        let mut s = song();
        s.channels[0].instrument = InstrumentKind::Harmless;
        let mut fake = FakeRenderer { fail: false, rendered: Vec::new() };
        let st = freeze_channel_now(&mut s, 0, &mut fake).unwrap();
        assert!(st.on() && st.levels && st.stems[0].path.ends_with("ch0.wav"));
        assert!(s.channels[0].freeze.on());
        assert!(levels_shape_sound(&s, 0));

        let mut s2 = song();
        let mut bad = FakeRenderer { fail: true, rendered: Vec::new() };
        assert_eq!(freeze_channel_now(&mut s2, 0, &mut bad), Err("disk full".into()));
        assert!(!s2.channels[0].freeze.on());

        // a batch: the refused channel is named, the rest freeze
        let mut s3 = song();
        let plan = freeze_plan(&s3, &[1, 2, 3], |_, c| if c == 2 { Some("it is a controller".into()) } else { None });
        let mut fake = FakeRenderer { fail: false, rendered: Vec::new() };
        let out = execute_freeze_plan(&mut s3, &plan, &mut fake);
        assert_eq!(out.frozen, vec![1, 2]);
        assert_eq!(out.failed, vec![("Ch2".into(), "it is a controller".into())]);
        assert!(s3.channels[0].freeze.on() && s3.channels[1].freeze.on() && !s3.channels[2].freeze.on());
        // a refused freeze renders nothing
        let mut fake = FakeRenderer { fail: false, rendered: Vec::new() };
        s3.channels[2].instrument = InstrumentKind::AudioClip;
        assert!(freeze_channel_now(&mut s3, 2, &mut fake).is_err());
        assert!(fake.rendered.is_empty());
    }

    #[test]
    fn unfreezing_hands_back_the_stems() {
        let mut s = song();
        assert_eq!(unfreeze(&mut s, 0), None);
        s.channels[0].freeze.stems.push(Default::default());
        s.channels[0].freeze.insert = 3;
        let stems = unfreeze(&mut s, 0).unwrap();
        assert_eq!(stems.insert, 3);
        assert!(!s.channels[0].freeze.on());
    }
}
