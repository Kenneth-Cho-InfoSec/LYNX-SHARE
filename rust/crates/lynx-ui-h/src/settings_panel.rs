//! The Sampler page's controls (Channel settings › Sampler): their ranges and texts, and what one changed
//! control does to the channel. Port of the logic of `SettingsPanel` in `src/ui/ChannelSettings.cpp`.
//!
//! The widget tree, the waveform and the file dialogs stay with the host. The laws the controls apply are in
//! [`crate::sampler_page`]; this module maps a control to them.

use lynx_core::song::channel::SamplerSettings;
use lynx_core::song::samplerparam;

use crate::sampler_page;

/// The page in FL's form units (FL's 561 x 399 sheet, then LYNX's extras below it).
pub const DESIGN_WIDTH: i32 = 558;
pub const DESIGN_HEIGHT: i32 = 524;
/// An audio clip's page: FL's sheet without LYNX's extras under it.
pub const CLIP_DESIGN_HEIGHT: i32 = 390;
pub const DEFAULT_SCALE: f32 = 1.25;

/// A control of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplerControl {
    KeepOnDisk,
    Resample,
    LoadRegions,
    LoadMarkers,
    Declick,
    StartOffset,
    LoopStart,
    LoopEnd,
    UseLoops,
    PingPong,
    StretchPitch,
    StretchPitchRelease,
    Mul,
    Time,
    Mode,
    RemoveDc,
    Normalize,
    Reverse,
    Polarity,
    FadeStereo,
    SwapStereo,
    RegionStart,
    Length,
    FadeIn,
    FadeOut,
    Crossfade,
    Trim,
    Boost,
    Eq,
    RingMix,
    RingFreq,
    LegacyCut,
    LegacyRes,
    ReverbAmount,
    ReverbType,
    StereoDelay,
    Pogo,
    Clip,
    Gain,
    Attack,
    Decay,
    Sustain,
    Release,
    Cutoff,
    Resonance,
    FilterType,
    Cut,
    Porta,
}

/// What the page needs from around it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Context {
    /// The shown sample's frames (0 when there is none).
    pub shown_frames: i64,
    /// The file's loop, end exclusive (−1 = none).
    pub file_loop: (i64, i64),
    /// Shift held (FL moves the whole loop).
    pub shift: bool,
    /// The sample's own length in beats (for MUL without a TIME).
    pub sample_beats: f64,
    /// The channel cuts itself before this change.
    pub cut_before: bool,
    /// FL Studio Mobile's DW Sampler channel (an ADSR edit drops its pad envelope).
    pub is_flm_channel: bool,
}

/// What a change did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub changed: bool,
    pub cut_changed: bool,
    pub cut_on: bool,
    pub drop_fl_voice: bool,
    /// The sampler parameters an automation clip follows that moved.
    pub tweaked: Vec<i32>,
}

/// One control changed: `value` is the slider's value (or the combo's selected id − 1), `on` a toggle's state.
pub fn apply(s: &mut SamplerSettings, control: SamplerControl, value: f64, on: bool, ctx: &Context) -> Outcome {
    let old = s.clone();
    let mut out = Outcome { cut_on: ctx.cut_before, ..Outcome::default() };
    let mut cut_changed = false;
    let mut p = s.precompute.clone();

    match control {
        SamplerControl::KeepOnDisk => s.keep_on_disk = on,
        SamplerControl::Resample => s.resample_on_load = on,
        SamplerControl::LoadRegions => s.load_regions = on,
        SamplerControl::LoadMarkers => s.load_slice_markers = on,
        SamplerControl::Declick => s.declick_mode = (value as i32).clamp(0, 5),
        SamplerControl::StartOffset => s.start_offset = value as f32,
        SamplerControl::LoopStart | SamplerControl::LoopEnd => {
            let keep = ctx.shift;
            if control == SamplerControl::LoopStart {
                sampler_page::set_loop_start(s, value.round() as i64, ctx.shown_frames, ctx.file_loop.0, ctx.file_loop.1, keep);
            } else {
                sampler_page::set_loop_end(s, value.round() as i64, ctx.shown_frames, ctx.file_loop.0, ctx.file_loop.1, keep);
            }
        }
        SamplerControl::UseLoops => {
            s.use_loop_points = on;
            // FL's LoopBoxClick: switching loop points on makes the channel cut itself
            if s.use_loop_points && !out.cut_on {
                out.cut_on = true;
                cut_changed = true;
            }
        }
        SamplerControl::PingPong => p.ping_pong = on,
        SamplerControl::StretchPitch => sampler_page::turn_stretch_pitch(s, value.round() as i32, true),
        SamplerControl::StretchPitchRelease => sampler_page::release_stretch_pitch(s),
        SamplerControl::Mul => sampler_page::set_stretch_mul(s, value.round() as i32, ctx.sample_beats),
        SamplerControl::Time => sampler_page::set_stretch_time(s, value as f32),
        SamplerControl::Mode => sampler_page::select_mode(s, value as i32),
        SamplerControl::RemoveDc => p.remove_dc = on,
        SamplerControl::Normalize => p.normalize = on,
        SamplerControl::Reverse => s.reverse = on,
        SamplerControl::Polarity => p.reverse_polarity = on,
        SamplerControl::FadeStereo => p.fade_stereo = on,
        SamplerControl::SwapStereo => p.swap_stereo = on,
        SamplerControl::RegionStart => sampler_page::set_smp_start(s, value as f32),
        SamplerControl::Length => sampler_page::set_length(s, value as f32),
        SamplerControl::FadeIn => p.fade_in = value.round() as i32,
        SamplerControl::FadeOut => p.fade_out = value.round() as i32,
        SamplerControl::Crossfade => {
            let loops_before = s.use_loop_points;
            sampler_page::turn_crossfade(s, value.round() as i32, ctx.shown_frames, ctx.file_loop.0, ctx.file_loop.1);
            // FL ticks "Use loop points" the way a click does, so the channel cuts itself
            if s.use_loop_points && !loops_before && !out.cut_on {
                out.cut_on = true;
                cut_changed = true;
            }
        }
        SamplerControl::Trim => p.trim = value.round() as i32,
        SamplerControl::Boost => p.boost = value.round() as i32,
        SamplerControl::Eq => p.eq = value.round() as i32,
        SamplerControl::RingMix => p.ring_mix = value.round() as i32,
        SamplerControl::RingFreq => p.ring_freq = value.round() as i32,
        SamplerControl::LegacyCut => p.cutoff = value.round() as i32,
        SamplerControl::LegacyRes => p.resonance = value.round() as i32,
        SamplerControl::ReverbAmount => p.reverb = value.round() as i32,
        SamplerControl::ReverbType => p.reverb_type = if value as i32 == 0 { 0 } else { 1 },
        SamplerControl::StereoDelay => p.stereo_delay = value.round() as i32,
        SamplerControl::Pogo => p.pogo = value.round() as i32,
        SamplerControl::Clip => p.clip = on,
        SamplerControl::Gain => s.gain_db = if value.abs() < 0.05 { 0.0 } else { value as f32 },
        SamplerControl::Attack => s.attack = value as f32,
        SamplerControl::Decay => s.decay = value as f32,
        SamplerControl::Sustain => s.sustain = value as f32,
        SamplerControl::Release => s.release = value as f32,
        SamplerControl::Cutoff => s.cutoff = value as f32,
        SamplerControl::Resonance => s.resonance = value as f32,
        SamplerControl::FilterType => s.filter_type = (value as i32).clamp(0, 3),
        SamplerControl::Cut => {
            out.cut_on = on;
            cut_changed = on != ctx.cut_before;
        }
        SamplerControl::Porta => s.porta = on,
    }
    // `turn_crossfade` writes the precompute of the channel itself: keep its value over the local copy
    p.crossfade = s.precompute.crossfade;
    s.precompute = p;

    // Leaving Beats (or Resample): an imported clip's offline transposition moves to the Pitch knob.
    s.move_baked_pitch_to_knob();
    {
        let moved = |a: f32, b: f32| (a - b).abs() > 1.0e-4;
        let adsr = moved(s.attack, old.attack) || moved(s.decay, old.decay) || moved(s.sustain, old.sustain) || moved(s.release, old.release);
        if adsr {
            // an ADSR edited by hand replaces FL's imported volume envelope
            s.fl_volume_envelope.clear();
            s.flm_pad.clear();
            out.drop_fl_voice = ctx.is_flm_channel;
        }
        if adsr || moved(s.cutoff, old.cutoff) || moved(s.resonance, old.resonance) || s.filter_type != old.filter_type {
            s.fl_channel.clear();
        }
    }
    if cut_changed {
        s.cut = out.cut_on;
    }
    out.cut_changed = cut_changed;
    out.changed = *s != old || cut_changed;
    if out.changed {
        for param in samplerparam::ATTACK..samplerparam::COUNT {
            if (samplerparam::get(&old, param) - samplerparam::get(s, param)).abs() > 1.0e-6 {
                out.tweaked.push(param);
            }
        }
    }
    out
}

// ---- The page's texts -----------------------------------------------------------------------------------------

/// START OFFSET: its share ("25.0 %").
pub fn percent_text(v: f64) -> String {
    format!("{:.1} %", v * 100.0)
}

/// A loop knob: the frame number.
pub fn loop_frame_text(v: f64) -> String {
    format!("{}", v.round() as i64)
}

/// PITCH: cents, with a sign.
pub fn stretch_pitch_text(v: f64) -> String {
    format!("{}{} cents", if v > 0.5 { "+" } else { "" }, v.round() as i32)
}

/// TIME: "(none)" or the beats.
pub fn stretch_time_text(v: f64) -> String {
    if v <= 0.0 { "(none)".into() } else { format!("{v:.2} beats") }
}

/// GAIN: dB, "+" above 0.
pub fn gain_text(v: f64) -> String {
    format!("{}{:.1} dB", if v > 0.04 { "+" } else { "" }, if v.abs() < 0.05 { 0.0 } else { v })
}

/// Reads a typed GAIN: its number, a comma as the decimal mark.
pub fn parse_gain(text: &str) -> f64 {
    let cleaned: String = text.chars().filter(|c| "+-0123456789.,".contains(*c)).collect();
    cleaned.replace(',', ".").parse().unwrap_or(0.0)
}

/// A seconds knob's text.
pub fn seconds_text(v: f64) -> String {
    format!("{v:.3} s")
}

/// CUTOFF's text.
pub fn hz_text(v: f64) -> String {
    format!("{} Hz", v.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context { shown_frames: 100, file_loop: (-1, -1), shift: false, sample_beats: 0.0, cut_before: false, is_flm_channel: false }
    }

    #[test]
    fn gain_zeroes_near_zero() {
        let mut s = SamplerSettings::default();
        apply(&mut s, SamplerControl::Gain, 0.04, false, &ctx());
        assert_eq!(s.gain_db, 0.0);
        apply(&mut s, SamplerControl::Gain, -6.5, false, &ctx());
        assert_eq!(s.gain_db, -6.5);
        assert_eq!(parse_gain("abc-6,5dB"), -6.5);
        assert_eq!(gain_text(0.0), "0.0 dB");
        assert_eq!(gain_text(3.0), "+3.0 dB");
        assert_eq!(stretch_pitch_text(25.0), "+25 cents");
        assert_eq!(stretch_pitch_text(-25.0), "-25 cents");
        assert_eq!(stretch_time_text(0.0), "(none)");
        assert_eq!(stretch_time_text(2.5), "2.50 beats");
        assert_eq!(percent_text(0.25), "25.0 %");
        assert_eq!(loop_frame_text(3.6), "4");
        assert_eq!(hz_text(1000.4), "1000 Hz");
        assert_eq!(seconds_text(0.5), "0.500 s");
    }

    #[test]
    fn declick_and_filter_type_are_clamped() {
        let mut s = SamplerSettings::default();
        apply(&mut s, SamplerControl::Declick, 9.0, false, &ctx());
        assert_eq!(s.declick_mode, 5);
        apply(&mut s, SamplerControl::FilterType, -3.0, false, &ctx());
        assert_eq!(s.filter_type, 0);
        apply(&mut s, SamplerControl::FilterType, 9.0, false, &ctx());
        assert_eq!(s.filter_type, 3);
    }

    #[test]
    fn loop_knobs_clamp_and_shift_moves_the_loop() {
        let mut s = SamplerSettings::default();
        let c = ctx();
        apply(&mut s, SamplerControl::LoopStart, 10.0, false, &c);
        assert_eq!((s.loop_start, s.loop_end), (10, 11));
        apply(&mut s, SamplerControl::LoopEnd, 50.0, false, &c);
        assert_eq!((s.loop_start, s.loop_end), (10, 50));
        let shifted = Context { shift: true, ..c };
        apply(&mut s, SamplerControl::LoopStart, 20.0, false, &shifted);
        assert_eq!((s.loop_start, s.loop_end), (20, 60));
    }

    #[test]
    fn switching_loop_points_on_makes_the_channel_cut_itself() {
        let mut s = SamplerSettings::default();
        let out = apply(&mut s, SamplerControl::UseLoops, 0.0, true, &ctx());
        assert!(s.use_loop_points);
        assert!(out.cut_changed && out.cut_on);
        assert!(s.cut);
        let mut t = SamplerSettings::default();
        let out = apply(&mut t, SamplerControl::UseLoops, 0.0, true, &Context { cut_before: true, ..ctx() });
        assert!(!out.cut_changed);
    }

    #[test]
    fn crossfade_also_switches_loop_points_on() {
        let mut s = SamplerSettings::default();
        s.use_loop_points = false;
        let out = apply(&mut s, SamplerControl::Crossfade, 500.0, false, &ctx());
        assert_eq!(s.precompute.crossfade, 500);
        assert!(s.use_loop_points);
        assert!(out.cut_changed);
        assert_eq!((s.loop_start, s.loop_end), (0, 99));
    }

    #[test]
    fn a_hand_edited_adsr_replaces_fl_s_voice() {
        let mut s = SamplerSettings::default();
        s.fl_volume_envelope = vec![1, 2, 3];
        s.fl_channel = vec![4, 5];
        s.flm_pad = vec![0.5];
        let out = apply(&mut s, SamplerControl::Attack, 0.5, false, &Context { is_flm_channel: true, ..ctx() });
        assert!(out.changed && out.drop_fl_voice);
        assert!(s.fl_volume_envelope.is_empty() && s.fl_channel.is_empty() && s.flm_pad.is_empty());
        assert!(out.tweaked.contains(&samplerparam::ATTACK));
        // a cutoff edit clears the FL channel voice only
        let mut t = SamplerSettings::default();
        t.fl_volume_envelope = vec![1];
        t.fl_channel = vec![2];
        let out = apply(&mut t, SamplerControl::Cutoff, 1000.0, false, &ctx());
        assert!(!out.drop_fl_voice);
        assert_eq!(t.fl_volume_envelope, vec![1]);
        assert!(t.fl_channel.is_empty());
        assert!(out.tweaked.contains(&samplerparam::CUTOFF));
    }

    #[test]
    fn mode_and_stretch_controls() {
        let mut s = SamplerSettings::default();
        apply(&mut s, SamplerControl::Mode, 7.0, false, &ctx()); // Beats
        assert!(s.keep_pitch);
        assert_eq!(s.stretch_method, lynx_core::song::values::StretchMethod::Beats);
        apply(&mut s, SamplerControl::Time, 4.0, false, &ctx());
        assert!(s.stretch_beats > 0.0);
        apply(&mut s, SamplerControl::Mul, 10000.0, false, &Context { sample_beats: 3.0, ..ctx() });
        assert!((s.stretch_beats - 8.0).abs() < 1e-4); // TIME kept
    }

    #[test]
    fn cut_toggle_and_no_change() {
        let mut s = SamplerSettings::default();
        let out = apply(&mut s, SamplerControl::Cut, 0.0, true, &ctx());
        assert!(out.cut_changed && out.cut_on && s.cut);
        let out = apply(&mut s, SamplerControl::Cut, 0.0, true, &Context { cut_before: true, ..ctx() });
        assert!(!out.changed && !out.cut_changed);
        // an unchanged value changes nothing
        let sustain = s.sustain as f64;
        let out = apply(&mut s, SamplerControl::Sustain, sustain, false, &ctx());
        assert!(!out.changed);
    }

    #[test]
    fn design_sizes_are_fl_s() {
        assert_eq!((DESIGN_WIDTH, DESIGN_HEIGHT), (558, 524));
        assert_eq!(CLIP_DESIGN_HEIGHT, 390);
        assert_eq!(DEFAULT_SCALE, 1.25);
    }
}
