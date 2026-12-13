//! Port of `src/core/SawerBank.cpp`: LYNX's own Sawer bank on the documented state ("SSLF" + size + "1rwS" + the 96
//! parameters). The engine is not in the Rust workspace yet; the state layout is the plugin's, so a Sawer engine
//! reads these states as they stand.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{own_path_if_empty, set_plugin_state, trims, BankPreset, ParamTable};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(usize)]
#[allow(dead_code)] // the full parameter table of the C++ enum, as documented
enum Param {
    Level = 0, Pan, AAtk, ADec, ASus, ARel, Transpose, Fine, Mono, GlideTimeMode, GlideKeyMode, GlideTime, Octaver,
    UniRetrig, UniVoices, UniDetune, UniPan, SubPhase, SubHarmonic, SubLevel, SubDetune, SubRetrig, SubInvert, SubPulse,
    SyncFreq, SyncOn, Noise, Cutoff, Resonance, KeyTrack, VelTrack, FilterMode, FAtk, FDec, FSus, FRel, FAmount, FDest,
    LfoShape, LfoSpeed, LfoSync, LfoAtk, LfoRel, LfoRetrig, LfoInvert, LfoAmount, LfoDest, ChorusOn, ChorusDepth,
    ChorusRate, ChorusMix, PhaserOn, PhaserCentre, PhaserRate, PhaserDepth, PhaserFeedback, PhaserMix, DelayOn,
    DelayLeft, DelayRight, DelayFeedback, DelayMod, DelayLowCut, DelayHighCut, DelayMix, ReverbOn, ReverbSize,
    ReverbDecay, ReverbDamp, ReverbMix, ArpOn, ArpMode, ArpRange, Unused73, ArpDivision, Polyphony, BendRange, Unused77,
}

const COUNT: usize = 96;
const OCTAVE_DOWN: f32 = 0.25;

/// The law `T(v) = 50·v⁵` seconds, inverted.
fn time(seconds: f32) -> f32 {
    (seconds.max(0.0011) / 50.0).powf(0.2)
}
const fn harmonic(k: usize) -> f32 {
    (k as f32 + 0.2) / 8.0
}
const fn unison(k: usize) -> f32 {
    (k as f32 + 0.2) / 3.0
}

/// "SSLF" + size + tag "1rwS" + the 96 parameters.
fn state_of(p: &[f32; COUNT]) -> Vec<u8> {
    super::sslf_floats(b"1rwS", p)
}

/// The parameter table of a saved Sawer state.
pub fn table_of_state(state: &[u8]) -> Option<ParamTable> {
    if state.len() < 12 || &state[0..4] != b"SSLF" {
        return None;
    }
    super::floats_at(state, 12, COUNT)
}

fn make(name: &str, category: &str, values: &[(Param, f32)], tags: &[&str]) -> BankPreset {
    use Param::*;
    let mut p = [0.0f32; COUNT];
    p[Level as usize] = 0.6;
    p[Pan as usize] = 0.5;
    p[AAtk as usize] = time(0.003);
    p[ADec as usize] = time(0.8);
    p[ASus as usize] = 0.8;
    p[ARel as usize] = time(0.5);
    p[Transpose as usize] = 0.5;
    p[Fine as usize] = 0.5;
    p[UniDetune as usize] = 0.25;
    p[UniPan as usize] = 0.5;
    p[SubHarmonic as usize] = harmonic(2);
    p[Cutoff as usize] = 0.8;
    p[Resonance as usize] = 0.15;
    p[KeyTrack as usize] = 0.4;
    p[VelTrack as usize] = 0.15;
    p[FAtk as usize] = time(0.003);
    p[FDec as usize] = time(0.4);
    p[FSus as usize] = 0.4;
    p[FRel as usize] = time(0.4);
    p[LfoSpeed as usize] = 0.5;
    p[LfoAtk as usize] = 0.0;
    p[LfoRel as usize] = 1.0;
    p[ChorusDepth as usize] = 0.3;
    p[ChorusRate as usize] = 0.3;
    p[ChorusMix as usize] = 0.4;
    p[PhaserCentre as usize] = 0.4;
    p[PhaserRate as usize] = 0.2;
    p[PhaserDepth as usize] = 0.6;
    p[PhaserFeedback as usize] = 0.3;
    p[PhaserMix as usize] = 0.5;
    p[DelayLeft as usize] = 0.4;
    p[DelayRight as usize] = 0.5;
    p[DelayFeedback as usize] = 0.35;
    p[DelayHighCut as usize] = 0.8;
    p[DelayMix as usize] = 0.3;
    p[ReverbSize as usize] = 0.5;
    p[ReverbDecay as usize] = 0.5;
    p[ReverbDamp as usize] = 0.5;
    p[ReverbMix as usize] = 0.3;
    p[ArpDivision as usize] = 3.0;
    p[Polyphony as usize] = 5.0;
    p[BendRange as usize] = 2.0;
    for i in 78..84 {
        p[i] = 0.5;
    }
    for i in 84..90 {
        p[i] = -1.0;
    }
    for &(i, v) in values {
        p[i as usize] = v;
    }
    p[Level as usize] = (p[Level as usize] + (trims::trim_db("Sawer", name) / 48.0) as f32).clamp(0.0, 1.0);
    let state = state_of(&p);
    let params = ParamTable::from_pairs((0..COUNT).map(|i| (i as i32, p[i])));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
        own_path_if_empty(c, InstrumentKind::Sawer);
    })
}

/// `lynx::banks::sawerBank`.
pub fn bank() -> Vec<BankPreset> {
    use Param::*;
    let short_time = time(0.12);
    let slow = time(1.2);
    let longer = time(2.5);
    vec![
        make("Straight Saw", "Lead", &[], &["saw"]),
        make("Twin Saws", "Lead", &[(UniVoices, unison(1)), (UniDetune, 0.3)], &["detuned"]),
        make("Eight Wide", "Lead", &[(UniVoices, unison(3)), (UniDetune, 0.35), (UniPan, 1.0), (Level, 0.5)], &["supersaw"]),
        make("Sync Scream", "Lead", &[(SyncOn, 1.0), (SyncFreq, 0.4), (FAmount, 0.6), (FDest, 0.34), (FDec, slow)], &["sync"]),
        make("Reso Lead", "Lead", &[(Mono, 1.0), (GlideTime, 0.45), (Cutoff, 0.55), (Resonance, 0.6), (FAmount, 0.35)], &["mono"]),
        make("Vibrato Saw", "Lead", &[(LfoAmount, 0.2), (LfoDest, 0.55), (LfoSpeed, 0.8), (LfoAtk, 0.2), (DelayOn, 1.0)], &["vibrato"]),
        make("Octave Lead", "Lead", &[(Octaver, 1.0), (UniVoices, unison(1)), (ChorusOn, 1.0)], &["octave"]),
        make("Echo Saw", "Lead", &[(DelayOn, 1.0), (DelayFeedback, 0.5), (ReverbOn, 1.0)], &["delay"]),
        make("Sub Bass", "Bass", &[(Transpose, OCTAVE_DOWN), (Cutoff, 0.45), (SubLevel, 0.7), (SubPulse, 1.0)], &["sub"]),
        make("Pluck Bass", "Bass", &[(Transpose, OCTAVE_DOWN), (Cutoff, 0.35), (FAmount, 0.4), (FDec, short_time), (FSus, 0.0), (ASus, 0.5)], &["short"]),
        make("Pulse Floor", "Bass", &[(Transpose, OCTAVE_DOWN), (SubPulse, 1.0), (SubLevel, 0.9), (SubHarmonic, harmonic(4)), (Cutoff, 0.5)], &["pulse"]),
        make("Moving Bass", "Bass", &[(Transpose, OCTAVE_DOWN), (Mono, 1.0), (UniVoices, unison(1)), (Cutoff, 0.5), (PhaserOn, 1.0)], &["phaser"]),
        make("Growl", "Bass", &[(Transpose, OCTAVE_DOWN), (Mono, 1.0), (Cutoff, 0.42), (Resonance, 0.5), (LfoAmount, 0.6), (LfoSpeed, 0.75)], &["lfo"]),
        make("Slow Pad", "Pad", &[(UniVoices, unison(2)), (UniPan, 0.9), (AAtk, time(0.7)), (ARel, longer), (Cutoff, 0.6), (ChorusOn, 1.0)], &["slow"]),
        make("Hall Pad", "Pad", &[(UniVoices, unison(2)), (AAtk, time(0.5)), (ARel, longer), (Cutoff, 0.55), (ReverbOn, 1.0), (ReverbMix, 0.6)], &["reverb"]),
        make("Phase Pad", "Pad", &[(UniVoices, unison(1)), (AAtk, time(0.6)), (ARel, longer), (PhaserOn, 1.0), (PhaserMix, 0.8)], &["phaser"]),
        make("Band Pad", "Pad", &[(FilterMode, 0.4), (UniVoices, unison(2)), (Cutoff, 0.55), (AAtk, time(0.5)), (ARel, longer)], &["band-pass"]),
        make("Short Pluck", "Pluck", &[(Cutoff, 0.4), (FAmount, 0.45), (FDec, short_time), (FSus, 0.0), (ADec, time(0.3)), (ASus, 0.0)], &["short"]),
        make("Wide Pluck", "Pluck", &[(UniVoices, unison(3)), (UniPan, 1.0), (Level, 0.52), (Cutoff, 0.4), (FAmount, 0.45), (FDec, time(0.2)), (FSus, 0.0), (ADec, time(0.5)), (ASus, 0.0), (DelayOn, 1.0)], &["supersaw"]),
        make("Hollow Pluck", "Pluck", &[(SubPulse, 1.0), (SubLevel, 0.8), (SubHarmonic, harmonic(4)), (Cutoff, 0.45), (FAmount, 0.35), (FDec, short_time), (FSus, 0.0), (ADec, time(0.4)), (ASus, 0.0)], &["pulse"]),
        make("Arp Runner", "Arp", &[(ArpOn, 1.0), (ArpRange, 0.5), (Cutoff, 0.55), (FAmount, 0.3), (FDec, short_time), (FSus, 0.1), (DelayOn, 1.0)], &["arpeggio"]),
        make("Noise Sweep", "FX", &[(Noise, 0.9), (Cutoff, 0.5), (Resonance, 0.5), (LfoAmount, 0.8), (LfoSpeed, 0.35), (AAtk, time(0.5)), (ARel, longer)], &["noise"]),
        make("Dive", "FX", &[(FAmount, 1.0), (FDest, 1.0), (FDec, longer), (FSus, 0.0), (ReverbOn, 1.0)], &["pitch"]),
        make("Drift Choir", "Pad", &[(FilterMode, 0.4), (UniVoices, unison(2)), (Cutoff, 0.6), (LfoAmount, 0.3), (LfoSpeed, 0.4), (AAtk, time(0.4)), (ARel, longer), (ChorusOn, 1.0), (ReverbOn, 1.0)], &["slow"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Sawer's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Sawer, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 24);
        let mut names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), bank.len());
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Sawer, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let read = table_of_state(channel.plugin_state.vec()).unwrap();
            assert_eq!(read, preset.params, "{}", preset.name);
            assert_eq!(channel.sample_path, "lynxdata:sawer/1");
            assert!(channel.model_params.is_empty());
        }
    }

    #[test]
    fn a_bad_state_has_no_table() {
        assert!(table_of_state(&[]).is_none());
        assert!(table_of_state(b"SSLF").is_none());
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Sawer));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Sawer, "Sawer").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Sawer);
        assert!(!default.plugin_state.is_empty());
    }
}
