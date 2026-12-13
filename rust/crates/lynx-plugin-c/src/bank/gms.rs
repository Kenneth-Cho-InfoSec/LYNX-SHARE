//! Port of `src/core/GmsBank.cpp`: LYNX's own GMS bank on the documented state ("SSLF" + size + "Syn4": seven
//! 512-byte path slots, three editor integers, 212 parameters, a 512-byte name). The engine is not in the Rust
//! workspace yet; the state layout is the plugin's.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{own_path_if_empty, set_plugin_state, trims, BankPreset, ParamTable};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(usize)]
#[allow(dead_code)] // the full parameter table of the C++ enum, as documented
enum Param {
    Level = 0, Pan = 1, Pitch = 2, Attack = 4, Decay = 5, Sustain = 6, Release = 7, AmpLevel = 8, SlideTime = 10,
    Slide = 11, Cutoff = 12, Resonance = 13, KeyTrack = 14, FilterType = 15, Env1 = 16, Env2 = 17, Env1Inv = 18,
    Env2Inv = 19, Env1Atk = 20, Env2Atk = 21, Env1Dec = 22, Env2Dec = 23, Env1Dest = 24, Env2Dest = 25,
    Lfo1Retrig = 26, Lfo2Retrig = 27, Lfo1 = 28, Lfo2 = 29, Lfo1Shape = 32, Lfo2Shape = 33, Lfo1Rate = 34,
    Lfo2Rate = 35, Lfo1Sync = 36, Lfo2Sync = 37, Lfo1Dest = 38, Lfo2Dest = 39, Mono = 40, Unison = 41, UniDetune = 42,
    UniStereo = 43, Octave = 44, Noise = 45, UniPhase = 46, UniRetrig = 47, Osc2Mix = 48, Osc3Mix = 49,
    Modulation = 50, ModKind = 51, Osc2Phase = 52, Osc2Retrig = 53, Osc1Pitch = 55, Osc1Cents = 56, Osc2Pitch = 57,
    Osc2Cents = 58, Osc3Pitch = 59, Osc3Cents = 60, VelAmount = 198, VelDest = 199, VelLevel = 200, Bend = 205,
}

const COUNT: usize = 212;
/// Offset of the parameters in the state: header, tag, seven 512-byte slots, three integers.
const PARAMS_AT: usize = 8 + 4 + 7 * 512 + 12;

const TO_CUTOFF: f32 = 0.0;
const TO_MOD: f32 = 0.4;
const TO_PITCH: f32 = 0.75;
const TO_VOLUME: f32 = 1.0;
const SYNC: f32 = 0.0;
const FM: f32 = 0.6;
const AM: f32 = 1.0;

fn semis(n: i32) -> f32 {
    (n as f32 + 36.5) / 72.0
}
fn cents(n: i32) -> f32 {
    (n as f32 + 50.0 + if n < 0 { -0.5 } else { 0.5 }) / 100.0
}
const fn voices(n: i32) -> f32 {
    (n - 1) as f32 / 15.0 + 0.2 / 15.0
}

// effect indices of the C++ `Fx` enum
const FX_DISTORTION: usize = 0;
const FX_CRUSHER: usize = 1;
const FX_FLANGER: usize = 2;
const FX_PHASER: usize = 3;
const FX_LOWPASS: usize = 4;
const FX_HIGHPASS: usize = 5;
const FX_DELAY: usize = 6;
const FX_REVERB: usize = 7;
const FX_PANNER: usize = 8;
const FX_TRANCER: usize = 9;

fn state_of(name: &str, waves: &[&str; 3], p: &[f32; COUNT]) -> Vec<u8> {
    let mut s = b"SSLF".to_vec();
    let put = |s: &mut Vec<u8>, v: u32| s.extend_from_slice(&v.to_le_bytes());
    let text = |s: &mut Vec<u8>, t: &str, size: usize| {
        let b = t.as_bytes();
        for i in 0..size {
            s.push(if i < b.len() && i + 1 < size { b[i] } else { 0 });
        }
    };
    put(&mut s, (4 + 7 * 512 + 12 + 4 * COUNT + 512) as u32);
    put(&mut s, 0x5379_6e34);
    for w in waves {
        text(&mut s, &format!("{w}.wav"), 512);
    }
    for _ in 0..4 {
        text(&mut s, "", 512);
    }
    for _ in 0..3 {
        put(&mut s, 0);
    }
    for v in p {
        put(&mut s, v.to_bits());
    }
    text(&mut s, name, 512);
    s
}

/// The parameter table of a saved GMS state.
pub fn table_of_state(state: &[u8]) -> Option<ParamTable> {
    if state.len() < PARAMS_AT + 4 * COUNT || &state[0..4] != b"SSLF" {
        return None;
    }
    super::floats_at(state, PARAMS_AT, COUNT)
}

fn make(
    name: &str,
    category: &str,
    waves: &[&str; 3],
    values: &[(Param, f32)],
    effects: &[(usize, f32, f32)],
    tags: &[&str],
) -> BankPreset {
    use Param::*;
    let mut p = [0.0f32; COUNT];
    p[Level as usize] = 0.8;
    p[Pan as usize] = 0.5;
    p[Pitch as usize] = 0.5;
    p[Attack as usize] = 0.03;
    p[Decay as usize] = 0.4;
    p[Sustain as usize] = 0.8;
    p[Release as usize] = 0.25;
    p[AmpLevel as usize] = 0.58;
    p[SlideTime as usize] = 0.3;
    p[Cutoff as usize] = 0.75;
    p[Resonance as usize] = 0.15;
    p[KeyTrack as usize] = 0.3;
    p[Env1Dec as usize] = 0.35;
    p[Env2Dec as usize] = 0.35;
    p[Lfo1Rate as usize] = 0.5;
    p[Lfo2Rate as usize] = 0.5;
    p[UniDetune as usize] = 0.4;
    p[UniStereo as usize] = 0.7;
    p[Octave as usize] = 0.5;
    p[Osc2Mix as usize] = 0.6;
    for i in [Osc1Pitch, Osc2Pitch, Osc3Pitch] {
        p[i as usize] = semis(0);
    }
    for i in [Osc1Cents, Osc2Cents, Osc3Cents] {
        p[i as usize] = cents(0);
    }
    for i in [198, 201, 203] {
        p[i] = 0.5;
    }
    for i in [199, 202, 204] {
        p[i] = -1.0;
    }
    p[VelLevel as usize] = 1.0;
    p[Bend as usize] = 0.2;
    for i in 207..212 {
        p[i] = 0.5;
    }
    for k in 0..10 {
        p[177 + k] = 0.5;
    }
    for &(i, v) in values {
        p[i as usize] = v;
    }
    for &(fx, x, y) in effects {
        p[147 + fx] = 1.0;
        p[117 + fx] = x;
        p[127 + fx] = y;
    }
    p[Level as usize] = (p[Level as usize] + (trims::trim_db("GMS", name) / 80.0) as f32).clamp(0.0, 1.0);
    let state = state_of(name, waves, &p);
    let params = ParamTable::from_pairs((0..COUNT).map(|i| (i as i32, p[i])));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
        own_path_if_empty(c, InstrumentKind::Gms);
    })
}

/// `lynx::banks::gmsBank`.
pub fn bank() -> Vec<BankPreset> {
    use Param::*;
    let w_def = ["Saw", "Saw", "Sine"];
    let two = cents(9);
    let down = cents(-9);
    let v4 = voices(4);
    let v7 = voices(7);
    let v16 = voices(16);
    vec![
        make("Two Saws", "Lead", &w_def, &[(Osc2Cents, two)], &[], &["saw"]),
        make("Stack Lead", "Lead", &w_def, &[(Unison, v7), (UniDetune, 0.45), (Osc2Cents, two)], &[(FX_DELAY, 0.4, 0.35)], &["supersaw"]),
        make("Sync Lead", "Lead", &w_def, &[(ModKind, SYNC), (Modulation, 0.3), (Osc2Mix, 0.0), (Env1, 0.7), (Env1Dest, TO_MOD), (Env1Dec, 0.45)], &[], &["sync"]),
        make("Retro Lead", "Lead", &["Saw Retro", "Square Retro", "Sine"], &[(Osc2Cents, down), (Lfo1, 0.2), (Lfo1Dest, TO_PITCH), (Lfo1Rate, 0.55)], &[], &["vibrato"]),
        make("Mean Lead", "Lead", &["Saw Mean", "Saw", "Sine"], &[(Osc2Cents, two), (Resonance, 0.4), (Cutoff, 0.6)], &[(FX_DISTORTION, 0.4, 0.5)], &["distortion"]),
        make("Round Bass", "Bass", &["Saw", "Square", "Sine"], &[(Octave, 0.25), (Cutoff, 0.45), (Env1, 0.5), (Env1Dec, 0.3), (Sustain, 0.6)], &[], &[]),
        make("Sub Layer", "Bass", &["Square Smooth", "Sine", "Smooth Sub"], &[(Octave, 0.25), (Osc3Mix, 0.6), (Cutoff, 0.5)], &[], &["sub"]),
        make("Wide Reese", "Bass", &w_def, &[(Octave, 0.25), (Unison, v4), (UniDetune, 0.55), (Cutoff, 0.5)], &[], &["detuned"]),
        make("Wobble", "Bass", &["Saw", "Saw", "Sine"], &[(Octave, 0.25), (Cutoff, 0.35), (Resonance, 0.45), (Lfo1, 0.65), (Lfo1Sync, 0.6), (Lfo1Rate, 0.6)], &[], &["lfo"]),
        make("Wide Pad", "Pad", &w_def, &[(Unison, v7), (Attack, 0.7), (Release, 0.6), (Cutoff, 0.6), (Sustain, 1.0)], &[(FX_REVERB, 0.6, 0.4)], &["slow"]),
        make("Silk Pad", "Pad", &["Silk", "String", "Sine"], &[(Unison, v4), (Attack, 0.65), (Release, 0.6), (Sustain, 1.0)], &[(FX_REVERB, 0.6, 0.45), (FX_PHASER, 0.4, 0.4)], &["soft"]),
        make("Choir Air", "Pad", &["Vocal", "Vocal", "Sine"], &[(Unison, v4), (Osc2Pitch, semis(12)), (Attack, 0.65), (Release, 0.6), (Noise, 0.2)], &[(FX_REVERB, 0.7, 0.5)], &["voice"]),
        make("Sweep Pad", "Pad", &w_def, &[(Unison, v4), (Attack, 0.6), (Release, 0.6), (Cutoff, 0.35), (Env1, 0.7), (Env1Atk, 0.5), (Env1Dec, 0.8)], &[(FX_REVERB, 0.5, 0.4)], &["filter"]),
        make("Pluck Saw", "Pluck", &w_def, &[(Unison, v4), (Cutoff, 0.4), (Env1, 0.65), (Env1Dec, 0.25), (Decay, 0.45), (Sustain, 0.0)], &[(FX_DELAY, 0.4, 0.35)], &[]),
        make("Keys Pluck", "Pluck", &["Keys", "Rhodes", "Sine"], &[(Decay, 0.5), (Sustain, 0.0), (Release, 0.4)], &[(FX_REVERB, 0.4, 0.25)], &[]),
        make("Strat Pluck", "Pluck", &["Strat", "String", "Sine"], &[(Cutoff, 0.55), (Env1, 0.5), (Env1Dec, 0.3), (Decay, 0.55), (Sustain, 0.0)], &[], &[]),
        make("Soft Keys", "Keys", &["Rhodes", "Sine", "Sine"], &[(Decay, 0.6), (Sustain, 0.3), (Release, 0.4)], &[(FX_PANNER, 0.3, 0.4)], &[]),
        make("Glass Keys", "Keys", &["Sine", "Sine", "Sine"], &[(ModKind, FM), (Modulation, 0.25), (Osc2Pitch, semis(19)), (Osc2Mix, 0.0), (Decay, 0.6), (Sustain, 0.2), (Release, 0.5)], &[(FX_REVERB, 0.5, 0.3)], &["fm"]),
        make("Organ", "Keys", &["Funky", "Sine", "Sine"], &[(Osc2Pitch, semis(12)), (Osc3Pitch, semis(-12)), (Osc3Mix, 0.4), (Sustain, 1.0)], &[], &["organ"]),
        make("Huge Stack", "Stab", &w_def, &[(Unison, v16), (UniDetune, 0.55), (UniStereo, 1.0), (Osc2Pitch, semis(12)), (Osc2Mix, 0.5)], &[(FX_REVERB, 0.4, 0.3)], &["supersaw"]),
        make("Noise Riser", "FX", &w_def, &[(Noise, 1.0), (Cutoff, 0.3), (Resonance, 0.5), (Env1, 0.8), (Env1Atk, 0.75), (Env1Dec, 0.9), (Release, 0.5)], &[], &["noise"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers GMS's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Gms, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 21);
        let mut names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), bank.len());
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Gms, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let read = table_of_state(channel.plugin_state.vec()).unwrap();
            assert_eq!(read, preset.params, "{}", preset.name);
        }
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Gms));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Gms, "GMS").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Gms);
        assert!(!default.plugin_state.is_empty());
    }
}
