//! The filter that turns a third-party plugin's own parameter changes into "the user moved this
//! control" (`core/LastTweaked.h`'s `ChangeFilter`), and the value text of the toolbar's
//! last-tweaked read-out (`valueText`). No JUCE.
//!
//! `valueText` covers the targets whose units this crate has: channel / mixer volume and sends,
//! pans, tempo, the crossfader and the Levels adjustment. Effect parameters are formatted by
//! [`effect_param_text`] (`formatEffectParam`, from `lynx-effect-registry`); instrument parameters
//! use the synth / sampler parameter tables in `lynx-core` ([`synth_param_text`] /
//! [`sampler_param_text`]). The context-free [`value_text`] still gives "" for effect / instrument
//! parameters, exactly as the C++ does for a hosted plugin parameter (the plugin formats it);
//! [`value_text_song`] is the full C++ `valueText(song, …)`.

use lynx_core::song::mixer::{EffectKind, MAX_EFFECT_PARAMS};
use lynx_core::song::{
    fader_gain, leveladjust, samplerparam, synthparams, tempo_from_value, AutomationTarget,
    AutomationTargetKind, InstrumentKind, Song,
};

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// The effect-parameter branch of `valueText`: the parameter's text (`formatEffectParam`), or `""`
/// for a hosted plugin / Patcher (it formats itself) and for an out-of-range parameter. The C++
/// also checks the mixer index and slot; the caller that has the `Song` does those.
pub fn effect_param_text(kind: EffectKind, param: i32, value01: f32, bpm: f64) -> String {
    if matches!(kind, EffectKind::Plugin | EffectKind::Patcher)
        || param < 0
        || param as usize >= MAX_EFFECT_PARAMS
    {
        return String::new();
    }
    lynx_effect_registry::format_effect_param(kind, param as usize, clamp01(value01), bpm)
}

/// `%c%d` for a pan: `"C"` at the centre, else `"L50"` / `"R100"`.
fn pan_text(v: f32) -> String {
    let percent = (v.mul_add(2.0, -1.0).abs() * 100.0).round() as i32;
    if percent == 0 {
        return "C".to_string();
    }
    format!("{}{}", if v < 0.5 { 'L' } else { 'R' }, percent)
}

fn db_text(gain: f32) -> String {
    if gain <= 1.0e-5 {
        return "-inf dB".to_string();
    }
    format!("{:.1} dB", 20.0 * (gain as f64).log10())
}

/// `Song::levelVolumeText`: the Levels adjustment's volume as FL writes it
/// (`"147%  10.3dB  3.28"`, or `"%  -INF dB  0.00"`).
pub fn level_volume_text(multiplier: f32) -> String {
    let x = multiplier.clamp(0.0, 2.0);
    let gain = if x == 1.0 { 1.0 } else { (11.0f32.powf(x) - 1.0) / 10.0 };
    if gain <= 1.0e-6 {
        format!("{}%  -INF dB  0.00", (x * 100.0).round() as i32)
    } else {
        format!("{}%  {:.1}dB  {:.2}", (x * 100.0).round() as i32, 20.0 * (gain as f64).log10(), gain)
    }
}

fn cutoff_text(x: f32) -> String {
    if x >= 1000.0 {
        format!("{:.1} kHz", x as f64 / 1000.0)
    } else {
        format!("{} Hz", x.round() as i32)
    }
}

/// LYNX Synth's knobs in the page's units (`core/LastTweaked.h`'s `channelParam` synth branch).
/// `""` when `param` is not a synth target (`synthparam::valid`).
pub fn synth_param_text(param: i32, value01: f32) -> String {
    if !synthparams::valid(param) {
        return String::new();
    }
    let k = synthparams::index_of(param);
    let x = synthparams::to_natural(k, clamp01(value01));
    if k < synthparams::ATTACK {
        match k % synthparams::OSC_FIELDS {
            synthparams::OCTAVE => format!("{:+} oct", x.round() as i32),
            synthparams::SEMITONES => format!("{:+} st", x.round() as i32),
            synthparams::DETUNE => format!("{:+} ct", x.round() as i32),
            _ => format!("{:.2}", x),
        }
    } else if matches!(
        k,
        synthparams::ATTACK
            | synthparams::DECAY
            | synthparams::RELEASE
            | synthparams::FM_DECAY
            | synthparams::SWEEP_TIME
    ) {
        format!("{:.3} s", x)
    } else if k == synthparams::CUTOFF {
        cutoff_text(x)
    } else if k == synthparams::PORTA {
        format!("{:.3} t", x)
    } else {
        format!("{:.2}", x)
    }
}

/// The Sampler's knobs (`core/LastTweaked.h`'s `channelParam` sampler branch). `""` when
/// `param` is outside `0..samplerparam::count`.
pub fn sampler_param_text(param: i32, value01: f32) -> String {
    if param < 0 || param >= samplerparam::COUNT {
        return String::new();
    }
    let x = samplerparam::to_natural(param, clamp01(value01));
    match param {
        samplerparam::ATTACK | samplerparam::DECAY | samplerparam::RELEASE => {
            format!("{:.3} s", x)
        }
        samplerparam::CUTOFF => cutoff_text(x),
        _ => format!("{}%", (x * 100.0).round() as i32),
    }
}

/// An instrument channel's parameter text, by instrument kind. Other instruments (hosted
/// plugins etc.) format themselves, so they give `""`.
pub fn channel_param_text(instrument: InstrumentKind, param: i32, value01: f32) -> String {
    match instrument {
        InstrumentKind::Synth => synth_param_text(param, value01),
        InstrumentKind::Sampler => sampler_param_text(param, value01),
        _ => String::new(),
    }
}

/// The value of `target` at `value01` in the unit its control shows
/// (`core/LastTweaked.h`'s `valueText`). `""` for no target, and for the effect / instrument
/// parameters that are formatted elsewhere.
pub fn value_text(t: AutomationTarget, value01: f32) -> String {
    let v = clamp01(value01);
    match t.kind {
        AutomationTargetKind::ChannelVolume | AutomationTargetKind::EffectMix => {
            format!("{}%", (v * 100.0).round() as i32)
        }
        AutomationTargetKind::MixerVolume
        | AutomationTargetKind::MixerSend
        | AutomationTargetKind::VcaLevel => db_text(fader_gain(v)),
        AutomationTargetKind::ChannelPan | AutomationTargetKind::MixerPan => pan_text(v),
        AutomationTargetKind::Tempo => format!("{:.2} BPM", tempo_from_value(v)),
        AutomationTargetKind::Crossfader => format!("{:.2}", v * 2.0 - 1.0),
        AutomationTargetKind::ChannelAdjust => {
            if t.param == leveladjust::PAN {
                pan_text(v)
            } else if t.param == leveladjust::VOLUME {
                level_volume_text(v * 2.0)
            } else {
                format!("{}%", ((v * 2.0 - 1.0) * 100.0).round() as i32)
            }
        }
        // Formatted by the effect / instrument itself, or outside this crate.
        AutomationTargetKind::EffectParam | AutomationTargetKind::ChannelParam => String::new(),
        _ => String::new(),
    }
}

/// The full C++ `valueText(song, target, value01)`: like [`value_text`], plus the effect- and
/// instrument-parameter branches, with the C++'s index / slot bounds checks.
pub fn value_text_song(song: &Song, t: AutomationTarget, value01: f32) -> String {
    let v = clamp01(value01);
    match t.kind {
        AutomationTargetKind::EffectParam => {
            if t.index < 0 || t.index as usize >= song.mixer.len() {
                return String::new();
            }
            let effects = &song.mixer[t.index as usize].effects;
            if t.slot < 0 || t.slot as usize >= effects.len() {
                return String::new();
            }
            let slot = &effects[t.slot as usize];
            effect_param_text(slot.kind, t.param, v, song.bpm)
        }
        AutomationTargetKind::ChannelParam => {
            if t.index < 0 || t.index as usize >= song.channels.len() {
                return String::new();
            }
            let channel = &song.channels[t.index as usize];
            channel_param_text(channel.instrument, t.param, v)
        }
        _ => value_text(t, v),
    }
}

/// Collects a plugin's parameter changes made on the UI thread between two ticks of the plugin
/// window's timer and decides which one (if any) the user moved.
///
/// Exactly one parameter changed (a knob drag also changes only one), and it is not inside a
/// begin/end gesture (those already report themselves). Two or more parameters changing within the
/// same tick are a preset load / randomise / the plugin's own macro: ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeFilter {
    pending: Vec<i32>,
    held: Vec<i32>,
    pending_overflow: bool,
}

impl ChangeFilter {
    pub fn new() -> Self {
        Self::default()
    }

    /// A parameter changed (message thread).
    pub fn changed(&mut self, param: i32) {
        if !self.pending.contains(&param) {
            self.pending.push(param);
        }
        if self.pending.len() > 64 {
            // a burst this big between two ticks is never one knob
            self.pending.clear();
            self.pending_overflow = true;
        }
    }

    pub fn gesture(&mut self, param: i32, starting: bool) {
        if starting {
            if !self.held.contains(&param) {
                self.held.push(param);
            }
        } else {
            self.held.retain(|&p| p != param);
        }
    }

    /// The timer tick: the parameter to report as tweaked, or `None`. `user_active` = the plugin's
    /// window is the active window or under the mouse (otherwise the change came from automation, a
    /// link or the plugin itself).
    pub fn tick(&mut self, user_active: bool) -> Option<i32> {
        let mut moved = std::mem::take(&mut self.pending);
        moved.retain(|p| !self.held.contains(p));
        let overflow = std::mem::take(&mut self.pending_overflow);
        if !user_active || moved.len() != 1 || overflow {
            return None;
        }
        Some(moved[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `tests/Look162Tests.inc`: look162_lasttweak_value_text (the targets this crate can format)
    fn target(kind: AutomationTargetKind, index: i32, slot: i32, param: i32) -> AutomationTarget {
        AutomationTarget { kind, index, slot, param }
    }

    #[test]
    fn lasttweak_value_text() {
        use AutomationTargetKind::*;
        assert_eq!(value_text(target(ChannelVolume, 0, 0, 0), 0.78), "78%");
        assert_eq!(value_text(target(ChannelPan, 0, 0, 0), 0.5), "C");
        assert_eq!(value_text(target(MixerPan, 1, 0, 0), 0.25), "L50");
        assert_eq!(value_text(target(MixerPan, 1, 0, 0), 1.0), "R100");
        assert_eq!(value_text(target(MixerVolume, 1, 0, 0), 0.0), "-inf dB");
        assert_eq!(value_text(target(MixerVolume, 1, 0, 0), 0.8), "0.0 dB"); // the fader's 0 dB point
        assert_eq!(value_text(target(Tempo, 0, 0, 0), lynx_core::song::value_from_tempo(128.0)), "128.00 BPM");
        assert_eq!(value_text(target(EffectMix, 1, 0, 0), 0.5), "50%");
        assert_eq!(value_text(target(Crossfader, 0, 0, 0), 0.75), "0.50");
        // effect / instrument parameters are formatted elsewhere
        assert!(value_text(target(EffectParam, 1, 5, 0), 0.3).is_empty());
        assert!(value_text(target(ChannelParam, 0, 0, 3), 0.3).is_empty());
        // out of range values clamp
        assert_eq!(value_text(target(ChannelVolume, 0, 0, 0), 2.0), "100%");
        assert_eq!(value_text(target(MixerPan, 0, 0, 0), -1.0), "L100");
    }

    // `tests/Look162Tests.inc`: the effectParam branch (`formatEffectParam`)
    #[test]
    fn effect_param_text_units() {
        use lynx_core::song::mixer::EffectKind;
        // 0.75 is one of the oracle's sample points: Low Lifter's "Crossover" at 76 Hz
        assert_eq!(effect_param_text(EffectKind::FlLowLifter, 10, 0.75, 140.0), "76 Hz");
        assert_eq!(effect_param_text(EffectKind::FlLowLifter, 10, 1.0, 140.0), "120 Hz");
        // a hosted plugin formats its own parameters; a Patcher has none
        assert!(effect_param_text(EffectKind::Plugin, 0, 0.3, 140.0).is_empty());
        assert!(effect_param_text(EffectKind::Patcher, 0, 0.3, 140.0).is_empty());
        // out of range
        assert!(effect_param_text(EffectKind::FlLowLifter, -1, 0.3, 140.0).is_empty());
        assert!(effect_param_text(EffectKind::FlLowLifter, 192, 0.3, 140.0).is_empty());
        // clamped like valueText
        assert_eq!(effect_param_text(EffectKind::FlLowLifter, 10, 2.0, 140.0), "120 Hz");
    }

    #[test]
    fn levels_adjustment_text() {
        use AutomationTargetKind::*;
        assert_eq!(value_text(target(ChannelAdjust, 0, 0, leveladjust::PAN), 0.5), "C");
        assert_eq!(value_text(target(ChannelAdjust, 0, 0, leveladjust::PAN), 0.25), "L50");
        assert_eq!(value_text(target(ChannelAdjust, 0, 0, leveladjust::VOLUME), 0.5), "100%  0.0dB  1.00");
        // `tests/FlFix190eyTests.inc`: flfix190ey_level_volume_text_is_fls
        assert_eq!(level_volume_text(1.468), "147%  10.3dB  3.28");
        assert_eq!(level_volume_text(1.0), "100%  0.0dB  1.00");
        assert_eq!(level_volume_text(1.063), "106%  1.4dB  1.18");
        assert_eq!(level_volume_text(0.0), "0%  -INF dB  0.00");
        assert!(level_volume_text(2.0).starts_with("200%  "));
        assert_eq!(value_text(target(ChannelAdjust, 0, 0, leveladjust::MOD_X), 0.75), "50%");
        // `tests/Issue12Tests.inc`: a send's fader position reads in dB
        assert_eq!(value_text(target(MixerSend, 1, 2, 0), lynx_core::song::fader_position(1.0)), "0.0 dB");
    }

    // `tests/Look162Tests.inc`: look162_plugin_change_filter
    #[test]
    fn plugin_change_filter() {
        let mut f = ChangeFilter::new();
        assert_eq!(f.tick(true), None); // nothing moved
        f.changed(7);
        f.changed(7);
        assert_eq!(f.tick(true), Some(7)); // one knob dragged
        assert_eq!(f.tick(true), None); // reported once
        f.changed(7);
        assert_eq!(f.tick(false), None); // window not active / not under the mouse: automation or a link moved it
        f.changed(1);
        f.changed(2);
        f.changed(3);
        assert_eq!(f.tick(true), None); // a preset load
        f.gesture(4, true);
        f.changed(4);
        assert_eq!(f.tick(true), None); // inside a gesture: the gesture already reported it
        f.gesture(4, false);
        f.changed(4);
        assert_eq!(f.tick(true), Some(4));
        for p in 0..100 {
            f.changed(p);
        }
        f.changed(9);
        assert_eq!(f.tick(true), None); // a burst
        f.changed(9);
        assert_eq!(f.tick(true), Some(9));
    }

    // `tests/U190heLinkTests.inc`: the synth knobs read in the page's units
    #[test]
    fn synth_param_text_units() {
        let t = synthparams::target;
        let osc = synthparams::osc_param;
        assert_eq!(synth_param_text(t(osc(1, synthparams::OCTAVE)), 1.0), "+3 oct");
        assert_eq!(synth_param_text(t(osc(0, synthparams::OCTAVE)), 0.5), "+0 oct");
        assert_eq!(synth_param_text(t(osc(0, synthparams::OCTAVE)), 0.0), "-3 oct");
        assert_eq!(synth_param_text(t(osc(2, synthparams::SEMITONES)), 1.0), "+11 st");
        assert_eq!(synth_param_text(t(osc(2, synthparams::SEMITONES)), 0.0), "-11 st");
        assert_eq!(synth_param_text(t(osc(0, synthparams::DETUNE)), 1.0), "+100 ct");
        assert_eq!(synth_param_text(t(osc(0, synthparams::DETUNE)), 0.5), "+0 ct");
        assert_eq!(synth_param_text(t(osc(0, synthparams::PAN)), 0.5), "0.00");
        assert_eq!(synth_param_text(t(osc(0, synthparams::PAN)), 1.0), "1.00");
        assert_eq!(synth_param_text(t(osc(0, synthparams::LEVEL)), 0.5), "1.00");
        assert_eq!(synth_param_text(t(synthparams::ATTACK), 0.5), "0.500 s");
        assert_eq!(synth_param_text(t(synthparams::DECAY), 0.5), "0.500 s");
        assert_eq!(synth_param_text(t(synthparams::RELEASE), 0.5), "0.500 s");
        assert_eq!(synth_param_text(t(synthparams::FM_DECAY), 0.5), "0.500 s");
        assert_eq!(synth_param_text(t(synthparams::SWEEP_TIME), 0.5), "0.100 s");
        assert_eq!(synth_param_text(t(synthparams::CUTOFF), 0.5), "1.0 kHz");
        assert_eq!(synth_param_text(t(synthparams::CUTOFF), 0.0), "20 Hz");
        assert_eq!(synth_param_text(t(synthparams::CUTOFF), 1.0), "20.0 kHz");
        assert_eq!(synth_param_text(t(synthparams::PORTA), 0.5), "0.250 t");
        assert_eq!(synth_param_text(t(synthparams::SUSTAIN), 0.5), "0.50");
        assert_eq!(synth_param_text(t(synthparams::SWEEP), 0.5), "2.00");
        // not synth targets: the old small (FL plugin) numbers and out of range
        assert_eq!(synth_param_text(5, 0.5), "");
        assert_eq!(synth_param_text(synthparams::BASE - 1, 0.5), "");
        assert_eq!(synth_param_text(synthparams::BASE + synthparams::COUNT, 0.5), "");
        // clamped like valueText
        assert_eq!(synth_param_text(t(osc(1, synthparams::OCTAVE)), 2.0), "+3 oct");
        assert_eq!(synth_param_text(t(osc(1, synthparams::OCTAVE)), -1.0), "-3 oct");
    }

    // `tests/Issue12Tests.inc`: the Sampler knobs read in the page's units
    #[test]
    fn sampler_param_text_units() {
        assert_eq!(sampler_param_text(samplerparam::ATTACK, 0.5), "0.200 s");
        assert_eq!(sampler_param_text(samplerparam::DECAY, 0.5), "0.500 s");
        assert_eq!(sampler_param_text(samplerparam::RELEASE, 0.5), "0.400 s");
        assert_eq!(sampler_param_text(samplerparam::CUTOFF, 0.5), "1.0 kHz");
        assert_eq!(sampler_param_text(samplerparam::CUTOFF, 0.0), "20 Hz");
        assert_eq!(sampler_param_text(samplerparam::CUTOFF, 1.0), "20.0 kHz");
        assert_eq!(sampler_param_text(samplerparam::SUSTAIN, 0.5), "50%");
        assert_eq!(sampler_param_text(samplerparam::RESONANCE, 1.0), "100%");
        assert_eq!(sampler_param_text(samplerparam::START, 0.25), "25%");
        assert_eq!(sampler_param_text(samplerparam::END, 0.0), "0%");
        // out of range, and a synth target number is not a sampler knob
        assert_eq!(sampler_param_text(-1, 0.5), "");
        assert_eq!(sampler_param_text(samplerparam::COUNT, 0.5), "");
        assert_eq!(sampler_param_text(synthparams::target(synthparams::ATTACK), 0.5), "");
    }

    #[test]
    fn channel_param_text_dispatch() {
        let synth_cutoff = synthparams::target(synthparams::CUTOFF);
        assert_eq!(channel_param_text(InstrumentKind::Synth, synth_cutoff, 0.5), "1.0 kHz");
        assert_eq!(channel_param_text(InstrumentKind::Sampler, samplerparam::CUTOFF, 0.5), "1.0 kHz");
        // the other instrument's numbering is not this instrument's knob
        assert_eq!(channel_param_text(InstrumentKind::Synth, samplerparam::ATTACK, 0.5), "");
        assert_eq!(channel_param_text(InstrumentKind::Sampler, synth_cutoff, 0.5), "");
        // hosted / other instruments format themselves
        assert_eq!(channel_param_text(InstrumentKind::Plugin, samplerparam::ATTACK, 0.5), "");
        assert_eq!(channel_param_text(InstrumentKind::AudioClip, samplerparam::ATTACK, 0.5), "");
    }

    // `tests/Look162Tests.inc` + `tests/U190heLinkTests.inc` + `tests/Issue12Tests.inc`:
    // the full valueText(song, …), instrument and effect branches included
    #[test]
    fn value_text_song_instrument_and_effect() {
        use lynx_core::song::channel::ChannelDef;
        use lynx_core::song::mixer::{EffectSlot, MixerTrack};
        use AutomationTargetKind::*;
        let mut song = Song::default();
        song.bpm = 140.0;
        song.mixer.resize(2, MixerTrack::default());
        song.channels.push(ChannelDef::default()); // synth (the default instrument)
        let mut sampler = ChannelDef::default();
        sampler.instrument = InstrumentKind::Sampler;
        song.channels.push(sampler);

        let cp = |index, param| target(ChannelParam, index, 0, param);
        // synth channel 0 (`U190heLinkTests.inc`)
        assert_eq!(
            value_text_song(&song, cp(0, synthparams::target(synthparams::CUTOFF)), 0.5),
            "1.0 kHz"
        );
        assert_eq!(
            value_text_song(&song, cp(0, synthparams::target(synthparams::ATTACK)), 0.5),
            "0.500 s"
        );
        assert_eq!(
            value_text_song(
                &song,
                cp(0, synthparams::target(synthparams::osc_param(1, synthparams::OCTAVE))),
                1.0
            ),
            "+3 oct"
        );
        // sampler channel 1 (`Issue12Tests.inc`)
        assert_eq!(value_text_song(&song, cp(1, samplerparam::CUTOFF), 0.5), "1.0 kHz");
        assert_eq!(value_text_song(&song, cp(1, samplerparam::ATTACK), 0.5), "0.200 s");
        // `Look162Tests.inc`: a non-target number and a missing channel give ""
        assert_eq!(value_text_song(&song, cp(0, 3), 0.3), "");
        assert_eq!(value_text_song(&song, cp(9, samplerparam::ATTACK), 0.5), "");
        assert_eq!(value_text_song(&song, cp(-1, samplerparam::ATTACK), 0.5), "");

        // effect channel (`Look162Tests.inc`): no such slot, then a real one
        let ep = |index, slot, param| target(EffectParam, index, slot, param);
        assert_eq!(value_text_song(&song, ep(1, 5, 0), 0.3), "");
        assert_eq!(value_text_song(&song, ep(9, 0, 0), 0.3), "");
        assert_eq!(value_text_song(&song, ep(-1, 0, 0), 0.3), "");
        let mut slot = EffectSlot::default();
        slot.kind = EffectKind::FlLowLifter;
        song.mixer[1].effects.push(slot);
        assert_eq!(value_text_song(&song, ep(1, 0, 10), 0.75), "76 Hz");
        assert_eq!(
            value_text_song(&song, ep(1, 0, 10), 0.75),
            effect_param_text(EffectKind::FlLowLifter, 10, 0.75, 140.0)
        );
        assert_eq!(value_text_song(&song, ep(1, 0, 192), 0.3), "");
        assert_eq!(value_text_song(&song, ep(1, -1, 10), 0.3), "");
        song.mixer[1].effects[0].kind = EffectKind::Plugin; // hosted: formats itself
        assert_eq!(value_text_song(&song, ep(1, 0, 10), 0.3), "");

        // the context-free branches still go through the Song version
        assert_eq!(value_text_song(&song, target(ChannelVolume, 0, 0, 0), 0.78), "78%");
        assert_eq!(value_text_song(&song, target(EffectMix, 1, 0, 0), 0.5), "50%");
    }
}
