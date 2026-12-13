//! Port of `src/core/SynthPresets.{h,cpp}`: built-in synth presets (name, settings). The first one is the default,
//! and a preset matching a channel name ("Bass", "Pad", "808"…) gives a reasonable sound to FL synths that become
//! the built-in synth on import.

use lynx_core::song::{SynthOscillator, SynthSettings, Waveform};

fn osc(wave: Waveform, octave: i32, detune: f32, level: f32) -> SynthOscillator {
    SynthOscillator { wave, octave, detune, level, semitones: 0, pan: 0.0 }
}

fn make(osc: [SynthOscillator; 3], attack: f32, decay: f32, sustain: f32, release: f32, cutoff: f32, resonance: f32) -> SynthSettings {
    let mut p = SynthSettings::default();
    p.osc = osc;
    p.attack = attack;
    p.decay = decay;
    p.sustain = sustain;
    p.release = release;
    p.cutoff = cutoff;
    p.resonance = resonance;
    p
}

/// Every built-in synth preset, in menu order.
pub fn synth_presets() -> Vec<(&'static str, SynthSettings)> {
    use Waveform as W;
    vec![
        ("Default", SynthSettings::default()),
        ("808 Bass", make([osc(W::Sine, -1, 0.0, 1.0), osc(W::Triangle, 0, 0.0, 0.15), SynthOscillator::default()], 0.002, 1.2, 0.0, 0.3, 4000.0, 0.0)),
        ("Reese Bass", make([osc(W::Saw, -1, -12.0, 0.7), osc(W::Saw, -1, 12.0, 0.7), osc(W::Square, -2, 0.0, 0.3)], 0.005, 0.3, 1.0, 0.15, 900.0, 0.3)),
        ("Lead", make([osc(W::Saw, 0, -7.0, 0.6), osc(W::Saw, 0, 7.0, 0.6), osc(W::Square, 1, 0.0, 0.2)], 0.01, 0.2, 0.8, 0.2, 6000.0, 0.2)),
        ("Supersaw", make([osc(W::Saw, 0, -18.0, 0.6), osc(W::Saw, 0, 0.0, 0.6), osc(W::Saw, 0, 18.0, 0.6)], 0.02, 0.4, 0.8, 0.4, 9000.0, 0.1)),
        ("Pad", make([osc(W::Saw, 0, -9.0, 0.5), osc(W::Triangle, 1, 9.0, 0.5), osc(W::Sine, -1, 0.0, 0.4)], 0.8, 1.0, 0.7, 1.5, 2200.0, 0.15)),
        ("Pluck", make([osc(W::Square, 0, 0.0, 0.7), osc(W::Saw, 1, 5.0, 0.3), SynthOscillator::default()], 0.001, 0.25, 0.0, 0.2, 3500.0, 0.35)),
        ("Bell", make([osc(W::Sine, 0, 0.0, 0.8), osc(W::Sine, 2, 0.0, 0.35), osc(W::Sine, 3, 3.0, 0.15)], 0.001, 1.5, 0.0, 1.2, 20000.0, 0.0)),
        ("Noise (risers)", make([osc(W::Noise, 0, 0.0, 0.8), SynthOscillator::default(), SynthOscillator::default()], 0.5, 0.5, 0.8, 0.6, 3000.0, 0.5)),
    ]
}

/// The preset matching a channel name ("Bass", "Pad", "808"…), or the default settings.
pub fn preset_for_channel_name(channel_name: &str) -> SynthSettings {
    let name = channel_name.to_lowercase();
    let has = |word: &str| name.contains(word);
    let preset = |wanted: &str| {
        synth_presets().into_iter().find(|(n, _)| *n == wanted).map(|(_, s)| s).unwrap_or_default()
    };

    if has("808") || has("sub") {
        return preset("808 Bass");
    }
    if has("reese") || has("bass") || has("baixo") {
        return preset("Reese Bass");
    }
    if has("pad") || has("string") || has("choir") || has("atmos") || has("ambient") {
        return preset("Pad");
    }
    if has("pluck") || has("arp") || has("stab") {
        return preset("Pluck");
    }
    if has("bell") || has("key") || has("piano") || has("chord") || has("rhodes") {
        return preset("Bell");
    }
    if has("supersaw") || has("saw") || has("trance") {
        return preset("Supersaw");
    }
    if (has("lead") || has("synth")) && !(has("supersaw") || has("saw")) {
        return preset("Lead");
    }
    if has("riser") || has("sweep") || has("noise") || has("fx") || has("uplifter") || has("downlifter") {
        return preset("Noise (risers)");
    }

    SynthSettings::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/GenPreset190fsTests.inc: genpreset190fs_lynx_synth_presets_round_trip_and_null_test (the preset list)
    #[test]
    fn preset_list_and_name_matching() {
        let presets = synth_presets();
        assert_eq!(presets.len(), 9);
        assert_eq!(presets[0].0, "Default");
        assert_eq!(presets[0].1, SynthSettings::default());
        // every preset but the default differs from it
        for (name, settings) in &presets[1..] {
            assert_ne!(settings, &SynthSettings::default(), "{name}");
        }
        let named = |n: &str| synth_presets().into_iter().find(|(name, _)| *name == n).unwrap().1;
        assert_eq!(preset_for_channel_name("808 Kick"), named("808 Bass"));
        assert_eq!(preset_for_channel_name("Sub Bass"), named("808 Bass"));
        assert_eq!(preset_for_channel_name("Reese thing"), named("Reese Bass"));
        assert_eq!(preset_for_channel_name("Baixo"), named("Reese Bass"));
        assert_eq!(preset_for_channel_name("Warm Pad"), named("Pad"));
        assert_eq!(preset_for_channel_name("Strings"), named("Pad"));
        assert_eq!(preset_for_channel_name("Arp 1"), named("Pluck"));
        assert_eq!(preset_for_channel_name("Bell"), named("Bell"));
        assert_eq!(preset_for_channel_name("Piano chord"), named("Bell"));
        assert_eq!(preset_for_channel_name("Supersaw"), named("Supersaw"));
        assert_eq!(preset_for_channel_name("Lead synth"), named("Lead"));
        assert_eq!(preset_for_channel_name("Noise sweep"), named("Noise (risers)"));
        assert_eq!(preset_for_channel_name("fx"), named("Noise (risers)"));
        assert_eq!(preset_for_channel_name("Quite unremarkable"), SynthSettings::default());
    }
}
