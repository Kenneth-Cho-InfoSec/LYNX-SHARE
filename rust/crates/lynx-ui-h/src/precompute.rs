//! The "Precomputed effects" page's controls (Channel settings › Sampler › Precomputed effects, and the
//! stand-alone panel). Port of the logic of `PrecomputePanel` in `src/ui/ChannelSettings.cpp`.
//!
//! [`PrecomputeControls`] is the widget state; [`PrecomputeControls::load`] fills it from the channel and
//! [`PrecomputeControls::apply`] writes it back, as the panel does on every change.

use lynx_core::song::channel::SamplerSettings;

pub const FADE_IN_MAX: f64 = 1024.0;
pub const FADE_OUT_MAX: f64 = 1024.0;
pub const CROSSFADE_MAX: f64 = 2048.0;
pub const TRIM_MAX: f64 = 32768.0;

/// A knob of the page: what it edits, its range and its default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnobSpec {
    pub id: KnobId,
    pub label: &'static str,
    pub min: i32,
    pub max: i32,
    pub default: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnobId {
    FadeIn,
    FadeOut,
    Crossfade,
    Trim,
    Boost,
    Eq,
    RingMix,
    RingFreq,
    Pogo,
    Cutoff,
    Resonance,
    StereoDelay,
    Reverb,
}

/// The four quick-fade knobs (0…their maximum, default 0).
pub const FADE_KNOBS: [KnobSpec; 4] = [
    KnobSpec { id: KnobId::FadeIn, label: "Fade in", min: 0, max: FADE_IN_MAX as i32, default: 0 },
    KnobSpec { id: KnobId::FadeOut, label: "Fade out", min: 0, max: FADE_OUT_MAX as i32, default: 0 },
    KnobSpec { id: KnobId::Crossfade, label: "Crossfade", min: 0, max: CROSSFADE_MAX as i32, default: 0 },
    KnobSpec { id: KnobId::Trim, label: "Trim", min: 0, max: TRIM_MAX as i32, default: 0 },
];

/// FL's legacy effects: ranges and defaults (REA round 167l §1).
pub const LEGACY_KNOBS: [KnobSpec; 9] = [
    KnobSpec { id: KnobId::Boost, label: "Boost", min: 0, max: 256, default: 0 },
    KnobSpec { id: KnobId::Eq, label: "EQ", min: 0, max: 256, default: 128 },
    KnobSpec { id: KnobId::RingMix, label: "RM mix", min: 0, max: 256, default: 0 },
    KnobSpec { id: KnobId::RingFreq, label: "RM freq", min: 0, max: 256, default: 128 },
    KnobSpec { id: KnobId::Pogo, label: "Pogo", min: 0, max: 512, default: 256 },
    KnobSpec { id: KnobId::Cutoff, label: "Cut", min: 16, max: 1024, default: 1024 },
    KnobSpec { id: KnobId::Resonance, label: "Res", min: 0, max: 640, default: 0 },
    KnobSpec { id: KnobId::StereoDelay, label: "Stereo delay", min: 0, max: 4096, default: 2048 },
    KnobSpec { id: KnobId::Reverb, label: "Reverb", min: 0, max: 256, default: 0 },
];

/// The page's toggle buttons, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    RemoveDc,
    Normalize,
    Polarity,
    FadeStereo,
    SwapStereo,
    UseLoops,
    PingPong,
}

pub const TOGGLES: [Toggle; 7] = [
    Toggle::RemoveDc,
    Toggle::Normalize,
    Toggle::Polarity,
    Toggle::FadeStereo,
    Toggle::SwapStereo,
    Toggle::UseLoops,
    Toggle::PingPong,
];

impl Toggle {
    pub fn label(self) -> &'static str {
        match self {
            Toggle::RemoveDc => "Remove DC offset",
            Toggle::Normalize => "Normalize",
            Toggle::Polarity => "Reverse polarity",
            Toggle::FadeStereo => "Fade stereo",
            Toggle::SwapStereo => "Swap stereo",
            Toggle::UseLoops => "Use loop points",
            Toggle::PingPong => "Ping pong loop",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Toggle::RemoveDc => "Center vertically",
            Toggle::Normalize => "Raises the sample so its loudest point reaches 0 dB",
            Toggle::Polarity => "Flip vertically",
            Toggle::FadeStereo => "The left channel fades out over the sample while the right one fades in",
            Toggle::SwapStereo => "Swap left & right channels",
            Toggle::UseLoops => "Plays the loop stored in the sample file (WAV loop points)",
            Toggle::PingPong => "The loop plays forward, then backward",
        }
    }
}

/// The page's widget state.
#[derive(Clone, Debug, PartialEq)]
pub struct PrecomputeControls {
    pub toggles: [bool; 7],
    pub knobs: [i32; 4],
    pub declick: i32,
    pub legacy: [i32; 9],
    pub reverb_type: i32,
    pub clip: bool,
}

impl Default for PrecomputeControls {
    fn default() -> Self {
        Self {
            toggles: [false; 7],
            knobs: [0; 4],
            declick: 0,
            legacy: [0, 128, 0, 128, 256, 1024, 0, 2048, 0],
            reverb_type: 0,
            clip: false,
        }
    }
}

impl PrecomputeControls {
    pub fn toggle(&self, t: Toggle) -> bool {
        self.toggles[TOGGLES.iter().position(|&x| x == t).unwrap()]
    }

    pub fn set_toggle(&mut self, t: Toggle, on: bool) {
        self.toggles[TOGGLES.iter().position(|&x| x == t).unwrap()] = on;
    }

    pub fn knob(&self, id: KnobId) -> i32 {
        if let Some(i) = FADE_KNOBS.iter().position(|k| k.id == id) {
            return self.knobs[i];
        }
        let i = LEGACY_KNOBS.iter().position(|k| k.id == id).unwrap();
        self.legacy[i]
    }

    /// Reads the channel's settings into the widgets (the C++ `load()`).
    pub fn load(s: &SamplerSettings) -> Self {
        let p = &s.precompute;
        let mut c = Self {
            declick: s.declick_mode.clamp(0, 5),
            reverb_type: if p.reverb_type == 0 { 0 } else { 1 },
            clip: p.clip,
            ..Self::default()
        };
        c.set_toggle(Toggle::RemoveDc, p.remove_dc);
        c.set_toggle(Toggle::Normalize, p.normalize);
        c.set_toggle(Toggle::Polarity, p.reverse_polarity);
        c.set_toggle(Toggle::FadeStereo, p.fade_stereo);
        c.set_toggle(Toggle::SwapStereo, p.swap_stereo);
        c.set_toggle(Toggle::UseLoops, s.use_loop_points);
        c.set_toggle(Toggle::PingPong, p.ping_pong);
        c.knobs = [p.fade_in, p.fade_out, p.crossfade, p.trim];
        c.legacy = [p.boost, p.eq, p.ring_mix, p.ring_freq, p.pogo, p.cutoff, p.resonance, p.stereo_delay, p.reverb];
        c
    }

    /// Writes the widgets back (the C++ `apply()`): false when nothing changed.
    pub fn apply(&self, s: &mut SamplerSettings) -> bool {
        let mut p = s.precompute.clone();
        p.remove_dc = self.toggle(Toggle::RemoveDc);
        p.normalize = self.toggle(Toggle::Normalize);
        p.reverse_polarity = self.toggle(Toggle::Polarity);
        p.fade_stereo = self.toggle(Toggle::FadeStereo);
        p.swap_stereo = self.toggle(Toggle::SwapStereo);
        p.ping_pong = self.toggle(Toggle::PingPong);
        p.fade_in = self.knobs[0];
        p.fade_out = self.knobs[1];
        p.crossfade = self.knobs[2];
        p.trim = self.knobs[3];
        p.boost = self.legacy[0];
        p.eq = self.legacy[1];
        p.ring_mix = self.legacy[2];
        p.ring_freq = self.legacy[3];
        p.pogo = self.legacy[4];
        p.cutoff = self.legacy[5];
        p.resonance = self.legacy[6];
        p.stereo_delay = self.legacy[7];
        p.reverb = self.legacy[8];
        p.reverb_type = if self.reverb_type == 0 { 0 } else { 1 };
        p.clip = self.clip;
        let loops = self.toggle(Toggle::UseLoops);
        let mode = self.declick.clamp(0, 5);
        if p == s.precompute && loops == s.use_loop_points && mode == s.declick_mode {
            return false;
        }
        s.precompute = p;
        s.use_loop_points = loops;
        s.declick_mode = mode;
        true
    }
}

/// A fade knob's text: its share of `hi` ("25.0%").
pub fn fade_percent(v: i32, hi: f64) -> String {
    format!("{:.1}%", v as f64 / hi * 100.0)
}

/// TRIM's text: "Off" at 0, else the level in dB ("-6.0 dB").
pub fn trim_text(v: i32) -> String {
    if v <= 0 { "Off".into() } else { format!("{:.1} dB", 20.0 * (v as f64 / 32768.0).log10()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_and_apply_round_trip() {
        let mut s = SamplerSettings::default();
        s.precompute.normalize = true;
        s.precompute.crossfade = 300;
        s.use_loop_points = true;
        s.declick_mode = 3;
        let c = PrecomputeControls::load(&s);
        assert!(c.toggle(Toggle::Normalize));
        assert!(c.toggle(Toggle::UseLoops));
        assert_eq!(c.knob(KnobId::Crossfade), 300);
        assert_eq!(c.declick, 3);
        let mut t = s.clone();
        assert!(!c.apply(&mut t)); // nothing moved
        let mut c2 = c.clone();
        c2.set_toggle(Toggle::PingPong, true);
        c2.knobs[0] = 256;
        assert!(c2.apply(&mut t));
        assert!(t.precompute.ping_pong);
        assert_eq!(t.precompute.fade_in, 256);
        assert_eq!(t.use_loop_points, true);
    }

    #[test]
    fn declick_and_reverb_type_are_clamped() {
        let mut c = PrecomputeControls::default();
        c.declick = 99;
        c.reverb_type = 7;
        let mut s = SamplerSettings::default();
        assert!(c.apply(&mut s));
        assert_eq!(s.declick_mode, 5);
        assert_eq!(s.precompute.reverb_type, 1);
        let c = PrecomputeControls::load(&s);
        assert_eq!(c.reverb_type, 1);
    }

    #[test]
    fn legacy_defaults_match_fl() {
        let s = SamplerSettings::default();
        let c = PrecomputeControls::load(&s);
        assert_eq!(c.knob(KnobId::Eq), 128);
        assert_eq!(c.knob(KnobId::Cutoff), 1024);
        assert_eq!(c.knob(KnobId::StereoDelay), 2048);
        assert_eq!(LEGACY_KNOBS.len(), 9);
    }

    #[test]
    fn knob_texts() {
        assert_eq!(fade_percent(256, FADE_IN_MAX), "25.0%");
        assert_eq!(fade_percent(2048, CROSSFADE_MAX), "100.0%");
        assert_eq!(trim_text(0), "Off");
        assert_eq!(trim_text(32768), "0.0 dB");
        assert_eq!(trim_text(16384), "-6.0 dB");
    }

    #[test]
    fn every_toggle_has_its_own_texts_and_every_knob_default_fits() {
        let mut labels = Vec::new();
        let mut hints = Vec::new();
        for t in TOGGLES {
            assert!(!t.label().is_empty());
            assert!(!t.hint().is_empty());
            labels.push(t.label());
            hints.push(t.hint());
        }
        labels.sort();
        labels.dedup();
        hints.sort();
        hints.dedup();
        assert_eq!(labels.len(), TOGGLES.len());
        assert_eq!(hints.len(), TOGGLES.len());
        for k in FADE_KNOBS.iter().chain(LEGACY_KNOBS.iter()) {
            assert!(k.min <= k.default && k.default <= k.max, "{:?}", k);
        }
    }
}
