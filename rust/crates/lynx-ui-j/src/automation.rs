//! Port of the JUCE-free logic of `src/ui/AutomationUi.cpp`: the targets of an automation clip, the point value and
//! menu texts, the point editor's remembered mode / tension, the square-cornered curve polyline, the conversion of a
//! clip into pattern events and the target descriptions. Menus, windows, knobs and painting stay host glue.

use std::sync::Mutex;

use lynx_core::flcurve;
use lynx_core::midicontrols as midictl;
use lynx_core::cowvector::CowVector;
use lynx_core::song::automation::{
    tempo_from_value, Automation, AutomationPoint, AutomationTarget, AutomationTargetKind, PatternEvent, PatternEvents,
};
use lynx_core::song::channel::{InstrumentKind, CHANNEL_PITCH_PARAM};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::controlsurface;
use lynx_core::song::playlistops::{autoclipplace, autolanes};
use lynx_core::song::song::channel_pitch_semitones;
use lynx_core::song::{samplerparam, synthparams, voltage};

use crate::host::PluginParams;
use lynx_core::song::Song;

/// The targets an automation clip drives, as its Target links list shows them: its links, else its one target; none
/// for a live controller link.
pub fn automation_targets(a: &Automation) -> Vec<AutomationTarget> {
    if a.is_live() {
        return Vec::new();
    }
    if a.links.is_empty() {
        return if a.target.kind != AutomationTargetKind::None { vec![a.target] } else { Vec::new() };
    }
    a.links.iter().map(|l| l.target).collect()
}

/// A point's value as text: percent, or BPM for the tempo.
pub fn point_value_text(target: &AutomationTarget, value: f32) -> String {
    if target.kind == AutomationTargetKind::Tempo {
        format!("{:.2} BPM", tempo_from_value(value))
    } else {
        format!("{:.1}%", value * 100.0)
    }
}

/// FL's envelope editor remembers the mode and tension last used and gives them to the next new point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointMemory {
    pub mode: i32,
    pub tension: f32,
}

static POINT_MEMORY: Mutex<PointMemory> = Mutex::new(PointMemory { mode: 0, tension: 0.0 });

pub fn point_memory() -> std::sync::MutexGuard<'static, PointMemory> {
    POINT_MEMORY.lock().unwrap_or_else(|e| e.into_inner())
}

/// The header of FL's automation point menu: the point's number and the clip's point count, "Point 2/14" (0-based).
pub fn point_menu_header(point: i32, count: i32) -> String {
    format!("Point {}/{}", point + 1, count)
}

/// FL's mode order in the point menu [RES FLEngine TFruityLoopsMainForm.EEACPointMenu].
pub const MODE_ORDER: [i32; 13] = [
    flcurve::SMOOTH,
    flcurve::HOLD,
    flcurve::SINGLE_CURVE,
    flcurve::SINGLE_CURVE2,
    flcurve::SINGLE_CURVE3,
    flcurve::DOUBLE_CURVE,
    flcurve::DOUBLE_CURVE2,
    flcurve::DOUBLE_CURVE3,
    flcurve::HALF_SINE,
    flcurve::STAIRS,
    flcurve::SMOOTH_STAIRS,
    flcurve::PULSE,
    flcurve::WAVE,
];

/// One row of the point menu's Mode block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeItem {
    pub mode: i32,
    pub ticked: bool,
    pub enabled: bool,
}

/// The Mode block's rows: FL's order, the segment ending at the point ticked (`current` = -1: none), disabled on the
/// first point (it ends no segment). The names are `flcurve::mode_name`.
pub fn mode_items(current: i32, enabled: bool) -> Vec<ModeItem> {
    MODE_ORDER.iter().map(|&mode| ModeItem { mode, ticked: mode == current, enabled }).collect()
}

/// What `automationLineTo` draws on: JUCE's `Path` in the app, a point list here.
pub trait PathSink {
    fn line_to(&mut self, x: f32, y: f32);
}

impl PathSink for Vec<(f32, f32)> {
    fn line_to(&mut self, x: f32, y: f32) {
        self.push((x, y));
    }
}

/// The next sample (x1, y1) of an automation curve drawn from (x0, y0), keeping the jumps of Hold, Stairs and Pulse
/// segments square: when the curve's level halfway between the two samples equals one of them, the line turns a corner
/// instead of slanting.
pub fn automation_line_to<S: PathSink, F: FnOnce() -> f32>(
    path: &mut S, x0: f32, y0: f32, x1: f32, y1: f32, mid_y: F,
) {
    if (y1 - y0).abs() > 1.5 {
        let m = mid_y();
        if (m - y0).abs() < 0.01 {
            path.line_to(x1, y0);
        } else if (m - y1).abs() < 0.01 {
            path.line_to(x0, y1);
        }
    }
    path.line_to(x1, y1);
}

/// FL's "Convert target to events in the current pattern": the clip's curve from its own start, read at every tick to
/// its last point, one event wherever the value changes.
pub fn convert_to_events(clip: &Automation, target: AutomationTarget) -> PatternEvents {
    let end = clip.points.iter().map(|p| p.tick).max().unwrap_or(0);
    let mut lane = PatternEvents { target, events: Vec::new() };
    for tick in 0..=end {
        let v = clip.value_at(tick as f64).clamp(0.0, 1.0);
        if lane.events.last().is_none_or(|e| (e.value - v).abs() > 0.5 / 12800.0) {
            lane.events.push(PatternEvent { tick, value: v });
        }
    }
    lane
}

fn channel_name(song: &Song, index: i32) -> String {
    song.channels.get(index.max(0) as usize).filter(|_| index >= 0).map(|c| c.name.clone()).unwrap_or_else(|| "?".into())
}

fn track_name(song: &Song, index: i32) -> String {
    song.mixer.get(index.max(0) as usize).filter(|_| index >= 0).map(|t| t.name.clone()).unwrap_or_else(|| "?".into())
}

fn param_name(song: &Song, t: &AutomationTarget) -> String {
    if midictl::is_midi_param(t.param) {
        return midictl::param_name(t.param);
    }
    if t.kind == AutomationTargetKind::ChannelParam && t.param == CHANNEL_PITCH_PARAM {
        return "Pitch".into();
    }
    if t.kind == AutomationTargetKind::ChannelParam && t.index >= 0 {
        if let Some(ch) = song.channels.get(t.index as usize) {
            return channel_param_name(ch, t.param);
        }
    }
    format!("Param {}", t.param + 1)
}

fn channel_param_name(ch: &lynx_core::song::channel::ChannelDef, param: i32) -> String {
    match ch.instrument {
        InstrumentKind::Dashboard => controlsurface::output_name(&ch.patcher.surface, param),
        InstrumentKind::Voltage => {
            let name = voltage::param_name(param);
            if !name.is_empty() {
                return name.into();
            }
            format!("Param {}", param + 1)
        }
        InstrumentKind::Sampler => {
            let name = samplerparam::name(param);
            if !name.is_empty() {
                return name.into();
            }
            format!("Param {}", param + 1)
        }
        InstrumentKind::Synth if synthparams::valid(param) => {
            let k = synthparams::index_of(param);
            let knob = synthparams::range_of(k).name;
            let osc = synthparams::osc_of(k);
            if osc > 0 { format!("Osc {osc} {knob}") } else { knob.into() }
        }
        _ => format!("Param {}", param + 1),
    }
}

/// `valueToAutomate` of `src/ui/AutomationUi.cpp`: the value a new automation starts at. A MIDI control uses the
/// plugin's last sent value (else the controller's rest value); a hosted plugin parameter its value now; every other
/// target the song's own value. -1 when the target has none.
pub fn value_to_automate(song: &Song, host: &dyn PluginParams, target: &AutomationTarget) -> f32 {
    let mut value = song.target_value(target);
    if midictl::is_midi_param(target.param)
        && matches!(target.kind, AutomationTargetKind::ChannelParam | AutomationTargetKind::EffectParam)
    {
        value = host.current_value(target).unwrap_or_else(|| midictl::default_value(target.param));
    } else if let Some(v) = host.current_value(target) {
        value = v;
    }
    value
}

/// FL's "Create automation clip": the target's current value, its readable name, and the clip and Playlist entry.
/// `None` when the target has no value to start from.
pub fn create_automation_clip(
    song: &mut Song, host: &dyn PluginParams, target: AutomationTarget, at_playback: bool, play_tick: i64,
) -> Option<i32> {
    let value = value_to_automate(song, host, &target);
    if value < 0.0 {
        return None;
    }
    let name = describe_target(song, &target);
    Some(add_automation_clip(song, target, &name, value, at_playback, play_tick))
}

/// Adds an automation clip for `target` at the current value plus a clip of it in the Playlist (from the start of the
/// song to its end, on a free track), like FL's "Create automation clip". Returns the automation's index.
pub fn add_automation_clip(
    song: &mut Song, target: AutomationTarget, name: &str, value: f32, at_playback: bool, play_tick: i64,
) -> i32 {
    let place = autoclipplace::for_new_clip(song, at_playback, play_tick);
    let a = Automation {
        name: name.into(),
        target,
        points: CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value, ..Default::default() },
            AutomationPoint { tick: place.length, value, ..Default::default() },
        ]),
        colour: autoclipplace::colour_for(&target),
        ..Default::default()
    };
    song.automations.push(a);
    let index = song.automations.size() as i32 - 1;
    song.playlist.push(Clip {
        kind: ClipKind::Automation,
        automation: index,
        track: place.track,
        start: place.start,
        length: place.length,
        ..Default::default()
    });
    index
}

/// FL's "Automation Clip" generator: an automation linked to nothing, its clip on a free Playlist track.
pub fn add_unlinked_automation_clip(song: &mut Song, at_playback: bool, play_tick: i64) -> i32 {
    add_automation_clip(song, AutomationTarget::default(), "Automation Clip", 0.5, at_playback, play_tick)
}

/// A lane for `target` under a Playlist track (`track` < 0: the track of the target's channel / insert), a flat line
/// at `value`; the existing lane when the track has one for it. Returns the automation's index or -1.
pub fn add_automation_lane(song: &mut Song, target: AutomationTarget, track: i32, name: &str, value: f32) -> i32 {
    let placed = if track >= 0 { track } else { autolanes::track_for(song, &target) };
    let added = autolanes::add_lane(song, placed, target, name, value);
    if added < 0 { -1 } else { added }
}

/// A target's value (0..1) in the unit its control shows: cents for the channel pitch, a MIDI value, a hosted
/// plugin's own text, else the app's control text. "" when there is none.
pub fn target_value_text_at(song: &Song, host: &dyn PluginParams, target: &AutomationTarget, value: f32) -> String {
    let value = value.clamp(0.0, 1.0);
    if target.kind == AutomationTargetKind::ChannelParam && target.param == CHANNEL_PITCH_PARAM {
        if song.channels.get(target.index.max(0) as usize).filter(|_| target.index >= 0).is_none() {
            return String::new();
        }
        let cents = (channel_pitch_semitones(value) * 100.0).round() as i32;
        return format!("{}{} cents", if cents > 0 { "+" } else { "" }, cents);
    }
    if matches!(target.kind, AutomationTargetKind::ChannelParam | AutomationTargetKind::EffectParam) {
        if midictl::is_midi_param(target.param) {
            return format!("{}", (value * 127.0).round() as i32);
        }
        if let Some(text) = host.text(target, value) {
            let mut text = text.trim().to_string();
            let label = host.label(target).trim().to_string();
            if !label.is_empty() && !text.ends_with(&label) {
                text.push(' ');
                text.push_str(&label);
            }
            return text;
        }
    }
    host.control_text(song, target, value).unwrap_or_default()
}

/// The target's current value as its control shows it, "" when the target is gone.
pub fn describe_target_value(song: &Song, host: &dyn PluginParams, target: &AutomationTarget, current: Option<f32>) -> String {
    let Some(value) = current.filter(|v| *v >= 0.0) else {
        return String::new();
    };
    if matches!(target.kind, AutomationTargetKind::ChannelParam | AutomationTargetKind::EffectParam) {
        if midictl::is_midi_param(target.param) {
            return format!("{}", (value * 127.0).round() as i32);
        }
        if let Some(text) = host.current_text(target) {
            let mut text = text.trim().to_string();
            if text.is_empty() {
                text = format!("{:.1}%", value * 100.0);
            } else {
                let label = host.label(target).trim().to_string();
                if !label.is_empty() && !text.ends_with(&label) {
                    text.push(' ');
                    text.push_str(&label);
                }
            }
            return text;
        }
    }
    host.control_text(song, target, value).unwrap_or_else(|| format!("{}%", (value * 100.0).round() as i32))
}

/// The readable name of what an automation controls ("Kick - Volume", "Insert 3 - Pan"...).
pub fn describe_target(song: &Song, t: &AutomationTarget) -> String {
    match t.kind {
        AutomationTargetKind::ChannelVolume => format!("{} - Volume", channel_name(song, t.index)),
        AutomationTargetKind::ChannelPan => format!("{} - Pan", channel_name(song, t.index)),
        AutomationTargetKind::ChannelAdjust => {
            use lynx_core::song::automation::leveladjust;
            let what = match t.param {
                leveladjust::PAN => "Panning offset",
                leveladjust::VOLUME => "Volume multiplier",
                leveladjust::MOD_X => "Modulation X offset",
                _ => "Modulation Y offset",
            };
            format!("{} - {what}", channel_name(song, t.index))
        }
        AutomationTargetKind::MixerVolume => format!("{} - Volume", track_name(song, t.index)),
        AutomationTargetKind::MixerPan => format!("{} - Pan", track_name(song, t.index)),
        AutomationTargetKind::ChannelParam | AutomationTargetKind::EffectParam => {
            let owner = if t.kind == AutomationTargetKind::ChannelParam {
                channel_name(song, t.index)
            } else {
                track_name(song, t.index)
            };
            format!("{owner} - {}", param_name(song, t))
        }
        AutomationTargetKind::Tempo => "Tempo".into(),
        AutomationTargetKind::Crossfader => "Main - Crossfade".into(),
        AutomationTargetKind::ModulatorMacro => {
            let name = song.modulators.get(t.index.max(0) as usize).filter(|_| t.index >= 0).map(|m| m.name.clone());
            format!("Modulator - {}", name.unwrap_or_else(|| "Macro".into()))
        }
        AutomationTargetKind::VcaLevel => song
            .vcas
            .get(t.index.max(0) as usize)
            .filter(|_| t.index >= 0)
            .map(|v| format!("{} - VCA level", v.name))
            .unwrap_or_else(|| "VCA level".into()),
        AutomationTargetKind::MixerSend => {
            let destination = if t.slot == 0 { "Master".to_string() } else { track_name(song, t.slot) };
            let what = if t.slot == 0 { "Level to Master" } else { "Send level" };
            format!("{} \u{2192} {destination} - {what}", track_name(song, t.index))
        }
        AutomationTargetKind::EffectMix => {
            let effect = format!("FX {}", t.slot + 1);
            format!("{} - {effect} - Mix", track_name(song, t.index))
        }
        AutomationTargetKind::None => "(no target)".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::{AutomationLink, AutomationPoint};

    fn target(kind: AutomationTargetKind, index: i32) -> AutomationTarget {
        AutomationTarget { kind, index, ..Default::default() }
    }

    #[test]
    fn targets_are_the_links_else_the_one_target() {
        let a = Automation { target: target(AutomationTargetKind::MixerVolume, 2), ..Default::default() };
        assert_eq!(automation_targets(&a), vec![target(AutomationTargetKind::MixerVolume, 2)]);
        let a = Automation::default();
        assert!(automation_targets(&a).is_empty());
        let a = Automation {
            links: vec![
                AutomationLink { target: target(AutomationTargetKind::ChannelPan, 1), ..Default::default() },
                AutomationLink { target: target(AutomationTargetKind::Tempo, 0), ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(automation_targets(&a), vec![target(AutomationTargetKind::ChannelPan, 1), target(AutomationTargetKind::Tempo, 0)]);
        let live = Automation { source: lynx_core::song::automation::AutomationLiveSource { track: 1, ..Default::default() }, ..Default::default() };
        assert!(automation_targets(&live).is_empty());
    }

    #[test]
    fn point_texts() {
        assert_eq!(point_value_text(&target(AutomationTargetKind::MixerVolume, 0), 0.5), "50.0%");
        assert_eq!(point_value_text(&target(AutomationTargetKind::Tempo, 0), 0.0), "10.00 BPM");
        assert_eq!(point_menu_header(1, 14), "Point 2/14");
    }

    #[test]
    fn mode_block_is_fls_order() {
        let items = mode_items(flcurve::HOLD, true);
        assert_eq!(items.len(), 13);
        assert_eq!(items[0].mode, flcurve::SMOOTH);
        assert_eq!(items[1].mode, flcurve::HOLD);
        assert!(items[1].ticked);
        assert!(items.iter().all(|i| i.enabled));
        assert!(mode_items(-1, false).iter().all(|i| !i.enabled && !i.ticked));
    }

    #[test]
    fn line_to_turns_the_corner_on_a_flat_mid_level() {
        let mut p = Vec::new();
        // a big change whose mid level is the start: the line goes flat first, then drops
        automation_line_to(&mut p, 0.0, 10.0, 10.0, 90.0, || 10.0);
        assert_eq!(p, vec![(10.0, 10.0), (10.0, 90.0)]);
        let mut p = Vec::new();
        automation_line_to(&mut p, 0.0, 10.0, 10.0, 90.0, || 90.0);
        assert_eq!(p, vec![(0.0, 90.0), (10.0, 90.0)]);
        // a small change is a plain line, and the mid level is not even evaluated
        let mut calls = 0;
        let mut p = Vec::new();
        automation_line_to(&mut p, 0.0, 10.0, 10.0, 11.0, || {
            calls += 1;
            50.0
        });
        assert_eq!(p, vec![(10.0, 11.0)]);
        assert_eq!(calls, 0);
        // exactly 1.5 is still a plain line (the test is > 1.5)
        let mut calls = 0;
        let mut p = Vec::new();
        automation_line_to(&mut p, 0.0, 10.0, 10.0, 11.5, || {
            calls += 1;
            50.0
        });
        assert_eq!(p, vec![(10.0, 11.5)]);
        assert_eq!(calls, 0);
        // just over it, the mid level is read once
        let mut calls = 0;
        let mut p = Vec::new();
        automation_line_to(&mut p, 0.0, 10.0, 10.0, 11.6, || {
            calls += 1;
            50.0
        });
        assert_eq!(p, vec![(10.0, 11.6)]);
        assert_eq!(calls, 1);
    }

    #[test]
    fn events_follow_the_curve_and_keep_only_changes() {
        let clip = Automation {
            points: lynx_core::cowvector::CowVector::from_vec(vec![
                AutomationPoint { tick: 0, value: 0.0, ..Default::default() },
                AutomationPoint { tick: 4, value: 1.0, ..Default::default() },
            ]),
            ..Default::default()
        };
        let lane = convert_to_events(&clip, target(AutomationTargetKind::Tempo, 0));
        assert_eq!(lane.target, target(AutomationTargetKind::Tempo, 0));
        assert_eq!(lane.events.first().unwrap().tick, 0);
        assert_eq!(lane.events.last().unwrap().tick, 4);
        assert!((lane.events.last().unwrap().value - 1.0).abs() < 1e-6);
        assert!(lane.events.windows(2).all(|w| (w[0].value - w[1].value).abs() > 0.5 / 12800.0 - 1e-9));
        // every tick changes on a ramp, so the events are the ticks
        assert_eq!(lane.events.len(), 5);
    }

    #[test]
    fn a_new_clip_goes_on_a_free_track_and_opens_at_the_start() {
        let mut s = Song::default();
        let t = target(AutomationTargetKind::ChannelVolume, 0);
        let i = add_automation_clip(&mut s, t, "Kick - Volume", 0.6, false, 0);
        assert_eq!(i, 0);
        assert_eq!(s.automations[0].name, "Kick - Volume");
        assert_eq!(s.automations[0].points[0].value, 0.6);
        assert_eq!(s.automations[0].points[1].tick, s.playlist[0].length);
        assert_eq!(s.playlist[0].kind, ClipKind::Automation);
        assert_eq!(s.playlist[0].automation, 0);
        assert!(s.playlist[0].length > 0);
        // the next one takes the next free track
        let j = add_unlinked_automation_clip(&mut s, false, 0);
        assert_eq!(j, 1);
        assert_eq!(s.automations[1].name, "Automation Clip");
        assert_ne!(s.playlist[0].track, s.playlist[1].track);
    }

    #[test]
    fn a_lane_lands_under_the_tracks_and_is_reused() {
        let mut s = Song::default();
        let t = target(AutomationTargetKind::MixerVolume, 1);
        let lane = add_automation_lane(&mut s, t, 2, "Insert 1 - Volume", 0.5);
        assert!(lane >= 0);
        assert_eq!(s.playlist_tracks[2].lanes[0].automation, lane);
        assert_eq!(add_automation_lane(&mut s, t, 2, "again", 0.25), lane);
        assert_eq!(s.automations.size(), 1);
    }

    struct Params;

    impl PluginParams for Params {
        fn text(&self, target: &AutomationTarget, _value: f32) -> Option<String> {
            (target.param == 3).then(|| "Bright".to_string())
        }
        fn label(&self, target: &AutomationTarget) -> String {
            if target.param == 3 { "dB".to_string() } else { String::new() }
        }
        fn current_text(&self, target: &AutomationTarget) -> Option<String> {
            (target.param == 3).then(|| "Bright".to_string())
        }
        fn control_text(&self, _song: &Song, target: &AutomationTarget, value: f32) -> Option<String> {
            (target.kind == AutomationTargetKind::MixerVolume).then(|| format!("{} dB", (value * 12.0 - 6.0)))
        }
        fn current_value(&self, target: &AutomationTarget) -> Option<f32> {
            (target.param == 3).then_some(0.75)
        }
    }

    #[test]
    fn a_new_clip_starts_at_the_targets_value() {
        let p = Params;
        let mut s = Song::default();
        s.mixer.push(Default::default());
        s.mixer[0].name = "Master".into();
        s.mixer[0].volume = 0.3;
        let vol = target(AutomationTargetKind::MixerVolume, 0);
        assert!((value_to_automate(&s, &p, &vol) - 0.3).abs() < 1e-6);
        // a hosted plugin parameter overrides the song's value
        let plug = AutomationTarget { kind: AutomationTargetKind::ChannelParam, param: 3, ..Default::default() };
        assert_eq!(value_to_automate(&s, &p, &plug), 0.75);
        // a MIDI control without a plugin value is the controller's rest value
        let cc = AutomationTarget { kind: AutomationTargetKind::ChannelParam, param: midictl::CC_BASE + 7, ..Default::default() };
        assert_eq!(value_to_automate(&s, &p, &cc), midictl::default_value(cc.param));
        // no value at all
        assert_eq!(value_to_automate(&s, &p, &AutomationTarget::default()), -1.0);
        assert_eq!(create_automation_clip(&mut s, &p, AutomationTarget::default(), false, 0), None);

        let i = create_automation_clip(&mut s, &p, vol, false, 0).unwrap();
        assert_eq!(i, 0);
        assert_eq!(s.automations[0].name, "Master - Volume");
        assert!((s.automations[0].points[0].value - 0.3).abs() < 1e-6);
        assert_eq!(s.playlist[0].automation, 0);
    }

    #[test]
    fn value_texts_from_the_host() {
        let mut s = Song::default();
        s.channels.resize(1, Default::default());
        let p = Params;
        // the pitch is in cents, whatever the unit
        let pitch = AutomationTarget { kind: AutomationTargetKind::ChannelParam, param: CHANNEL_PITCH_PARAM, ..Default::default() };
        assert_eq!(target_value_text_at(&s, &p, &pitch, 1.0), "+4800 cents");
        assert_eq!(target_value_text_at(&s, &p, &pitch, 0.0), "-4800 cents");
        assert_eq!(target_value_text_at(&s, &p, &pitch, 0.5), "0 cents");
        let mut gone = pitch;
        gone.index = 9;
        assert_eq!(target_value_text_at(&s, &p, &gone, 0.5), "");
        // a MIDI control is 0..127
        let cc = AutomationTarget { kind: AutomationTargetKind::ChannelParam, param: midictl::CC_BASE + 74, ..Default::default() };
        assert_eq!(target_value_text_at(&s, &p, &cc, 0.5), "64");
        // a plugin parameter's text with its unit
        let plug = AutomationTarget { kind: AutomationTargetKind::ChannelParam, param: 3, ..Default::default() };
        assert_eq!(target_value_text_at(&s, &p, &plug, 0.4), "Bright dB");
        // a LYNX control's own text
        let vol = AutomationTarget { kind: AutomationTargetKind::MixerVolume, ..Default::default() };
        assert_eq!(target_value_text_at(&s, &p, &vol, 0.5), "0 dB");
        // nothing at all
        assert_eq!(target_value_text_at(&s, &p, &AutomationTarget { kind: AutomationTargetKind::EffectParam, ..Default::default() }, 0.5), "");
        // the current value
        assert_eq!(describe_target_value(&s, &p, &plug, None), "");
        assert_eq!(describe_target_value(&s, &p, &plug, Some(-1.0)), "");
        assert_eq!(describe_target_value(&s, &p, &plug, Some(0.4)), "Bright dB");
        assert_eq!(describe_target_value(&s, &p, &vol, Some(0.5)), "0 dB");
        assert_eq!(describe_target_value(&s, &p, &AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() }, Some(0.4)), "40%");
        assert_eq!(describe_target_value(&s, &p, &cc, Some(1.0)), "127");
    }

    #[test]
    fn mode_order_is_fls_and_unique() {
        let mut modes = MODE_ORDER.to_vec();
        modes.sort_unstable();
        modes.dedup();
        assert_eq!(modes.len(), 13);
        for m in MODE_ORDER {
            let items = mode_items(m, true);
            assert_eq!(items.len(), 13);
            assert_eq!(items.iter().filter(|i| i.ticked).count(), 1);
            assert_eq!(items.iter().find(|i| i.ticked).unwrap().mode, m);
        }
        assert!(mode_items(i32::MAX, true).iter().all(|i| !i.ticked));
        assert!(mode_items(flcurve::HOLD, false).iter().all(|i| !i.enabled));
    }

    #[test]
    fn lane_placement_edges_and_bad_tracks() {
        let mut s = Song::default();
        let t = target(AutomationTargetKind::MixerVolume, 1);
        // a negative track asks the target's channel / insert (here the first free track)
        let lane = add_automation_lane(&mut s, t, -1, "Insert 1 - Volume", 0.5);
        assert!(lane >= 0);
        assert_eq!(s.playlist_tracks[0].lanes[0].automation, lane);
        // a track outside the playlist's limit adds nothing
        assert_eq!(add_automation_lane(&mut s, t, 9999, "x", 0.5), -1);
        assert_eq!(s.automations.size(), 1);

        // at the playback position the clip sits where the core places it
        let mut s = Song::default();
        let place = lynx_core::song::playlistops::autoclipplace::for_new_clip(&s, true, 480);
        let i = add_automation_clip(&mut s, target(AutomationTargetKind::ChannelVolume, 0), "n", 0.6, true, 480);
        assert_eq!(s.playlist[0].start, place.start);
        assert_eq!(s.playlist[0].length, place.length);
        assert_eq!(s.playlist[0].track, place.track);
        assert_eq!(s.automations[i as usize].points[1].tick, place.length);
    }

    #[test]
    fn value_texts_clamp_at_both_ends() {
        let mut s = Song::default();
        s.channels.resize(1, Default::default());
        let p = Params;
        let pitch = AutomationTarget { kind: AutomationTargetKind::ChannelParam, param: CHANNEL_PITCH_PARAM, ..Default::default() };
        assert_eq!(target_value_text_at(&s, &p, &pitch, 2.0), target_value_text_at(&s, &p, &pitch, 1.0));
        assert_eq!(target_value_text_at(&s, &p, &pitch, -1.0), target_value_text_at(&s, &p, &pitch, 0.0));
    }

    #[test]
    fn target_descriptions_cover_the_adjust_offsets() {
        use lynx_core::song::automation::leveladjust;
        let mut s = Song::default();
        s.channels.resize(1, Default::default());
        s.channels[0].name = "Kick".into();
        for (param, label) in [
            (leveladjust::PAN, "Panning offset"),
            (leveladjust::VOLUME, "Volume multiplier"),
            (leveladjust::MOD_X, "Modulation X offset"),
            (leveladjust::MOD_Y, "Modulation Y offset"),
            (9999, "Modulation Y offset"), // the C++'s else branch
        ] {
            let t = AutomationTarget { kind: AutomationTargetKind::ChannelAdjust, index: 0, param, ..Default::default() };
            assert_eq!(describe_target(&s, &t), format!("Kick - {label}"));
        }
    }

    #[test]
    fn target_descriptions() {
        let mut s = Song::default();
        s.channels.resize(2, Default::default());
        s.channels[0].name = "Kick".into();
        s.mixer.resize(3, Default::default());
        s.mixer[1].name = "Insert 1".into();
        s.mixer[2].name = "Insert 2".into();
        s.modulators.push(Default::default());
        s.modulators[0].name = "LFO 1".into();
        s.vcas.push(Default::default());
        s.vcas[0].name = "Drums".into();
        assert_eq!(describe_target(&s, &target(AutomationTargetKind::ChannelVolume, 0)), "Kick - Volume");
        assert_eq!(describe_target(&s, &target(AutomationTargetKind::MixerPan, 1)), "Insert 1 - Pan");
        assert_eq!(describe_target(&s, &target(AutomationTargetKind::Tempo, 0)), "Tempo");
        assert_eq!(describe_target(&s, &target(AutomationTargetKind::Crossfader, 0)), "Main - Crossfade");
        assert_eq!(describe_target(&s, &target(AutomationTargetKind::ModulatorMacro, 0)), "Modulator - LFO 1");
        assert_eq!(describe_target(&s, &target(AutomationTargetKind::VcaLevel, 0)), "Drums - VCA level");
        assert_eq!(describe_target(&s, &target(AutomationTargetKind::MixerSend, 1)), "Insert 1 \u{2192} Master - Level to Master");
        let send = AutomationTarget { kind: AutomationTargetKind::MixerSend, index: 1, slot: 2, param: 0 };
        assert_eq!(describe_target(&s, &send), "Insert 1 \u{2192} Insert 2 - Send level");
        assert_eq!(describe_target(&s, &target(AutomationTargetKind::None, 0)), "(no target)");
        assert_eq!(describe_target(&s, &target(AutomationTargetKind::ChannelPan, 99)), "? - Pan");
    }
}
