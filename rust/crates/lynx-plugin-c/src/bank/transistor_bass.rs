//! Port of `src/core/TransistorBassBank.cpp`: LYNX's own Transistor Bass bank — the 42 patch parameters, the
//! engine variant (v1 / extended / TB-303) and the two sequence presets' steps. The engine's own state writer
//! (`transistorBassWriteState`, 128 programs with names) is not ported yet, so the state here is the data form:
//! "SSLF" + size + the engine variant as i32, the 42 patch floats, then per step note/slide/accent/gate as i32s.
//! The preset data (names, categories, parameters, steps) is the C++ bank's verbatim.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{own_path_if_empty, set_plugin_state, BankPreset, ParamTable};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(usize)]
#[allow(dead_code)]
enum Param {
    Tuning = 0, Waveform, Cutoff, KeyFollow, Resonance, EnvMod, Decay, Accent, Volume, HighPass, MinDecay, PulseWidth,
    LfoRate, LfoToPw, ReverbOn, RvLowCut, RvHighCut, RvPredelay, RvPreFeedback, RvSize, RvDiffusion, RvDecay,
    RvDamping, RvWidth, RvDry, RvEarly, RvWet, DistOn, DistHp, Drive, DistTone, DistVolume, DelayOn, DelaySync,
    DelayAmount, DelayTime, DelayRight, DelayFeedback, DelayTone, DelayStereo, VcaSmooth, Pulse303,
}
const COUNT: usize = 42;

/// One sequence step: a note (−1 = rest), slide and accent flags.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub note: i32,
    pub slide: bool,
    pub accent: bool,
}

fn base() -> [f32; COUNT] {
    use Param::*;
    let mut p = [0.0f32; COUNT];
    p[Tuning as usize] = 0.5;
    p[Waveform as usize] = 1.0;
    p[Cutoff as usize] = 0.4;
    p[KeyFollow as usize] = 0.5;
    p[Resonance as usize] = 0.5;
    p[EnvMod as usize] = 0.5;
    p[Decay as usize] = 0.4;
    p[Accent as usize] = 0.6;
    p[Volume as usize] = 0.8;
    p[MinDecay as usize] = 0.5;
    p[RvLowCut as usize] = 0.08;
    p[RvHighCut as usize] = 0.35;
    p[RvPredelay as usize] = 0.08;
    p[RvSize as usize] = 0.45;
    p[RvDiffusion as usize] = 0.85;
    p[RvDecay as usize] = 0.09;
    p[RvDamping as usize] = 0.3;
    p[RvWidth as usize] = 0.5;
    p[RvDry as usize] = 361.0 / 421.0;
    p[RvEarly as usize] = 0.0;
    p[RvWet as usize] = 0.5;
    p[DistTone as usize] = 0.6;
    p[DistVolume as usize] = 0.5;
    p[Drive as usize] = 0.3;
    p[DistHp as usize] = 0.05;
    p[DelaySync as usize] = 1.0;
    p[DelayAmount as usize] = 0.35;
    p[DelayTime as usize] = 0.3;
    p[DelayRight as usize] = 1.0;
    p[DelayFeedback as usize] = 0.4;
    p[DelayTone as usize] = 0.55;
    p[DelayStereo as usize] = 0.7;
    p[VcaSmooth as usize] = 0.2;
    p
}

fn state_of(engine: i32, p: &[f32; COUNT], steps: &[Step]) -> Vec<u8> {
    let mut s = b"SSLF".to_vec();
    s.extend_from_slice(&((4 + 4 + 4 * COUNT + 16 * steps.len()) as u32).to_le_bytes());
    s.extend_from_slice(&engine.to_le_bytes());
    for v in p {
        s.extend_from_slice(&v.to_le_bytes());
    }
    for st in steps {
        s.extend_from_slice(&st.note.to_le_bytes());
        s.extend_from_slice(&((st.note >= 0) as i32).to_le_bytes());
        s.extend_from_slice(&(st.slide as i32).to_le_bytes());
        s.extend_from_slice(&(st.accent as i32).to_le_bytes());
    }
    s
}

/// The parameter table (the 42 patch floats) and the sequence steps of a saved state.
pub fn table_and_steps(state: &[u8]) -> Option<(ParamTable, Vec<Step>)> {
    if state.len() < 12 + 4 * COUNT || &state[0..4] != b"SSLF" {
        return None;
    }
    let table = super::floats_at(state, 12, COUNT)?;
    let mut at = 12 + 4 * COUNT;
    let mut steps = Vec::new();
    while at + 16 <= state.len() {
        let note = i32::from_le_bytes(state[at..at + 4].try_into().ok()?);
        let gate = i32::from_le_bytes(state[at + 4..at + 8].try_into().ok()?);
        let slide = i32::from_le_bytes(state[at + 8..at + 12].try_into().ok()?);
        let accent = i32::from_le_bytes(state[at + 12..at + 16].try_into().ok()?);
        if gate == 0 && note < 0 {
            steps.push(Step { note, slide: slide != 0, accent: accent != 0 });
        } else {
            steps.push(Step { note, slide: slide != 0, accent: accent != 0 });
        }
        at += 16;
    }
    Some((table, steps))
}

fn make(
    name: &str,
    category: &str,
    engine: i32,
    values: &[(Param, f32)],
    tags: &[&str],
    steps: &[Step],
) -> BankPreset {
    let mut p = base();
    for &(i, v) in values {
        p[i as usize] = v;
    }
    let state = state_of(engine, &p, steps);
    let params = ParamTable::from_pairs((0..COUNT).map(|i| (i as i32, p[i])));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
        own_path_if_empty(c, InstrumentKind::Transistorbass);
    })
}

/// `lynx::banks::transistorBassBank`.
pub fn bank() -> Vec<BankPreset> {
    use Param::*;
    let v1 = 0;
    let extended = 1;
    let tb303 = 2;
    let step = |note: i32, slide: bool, accent: bool| Step { note, slide, accent };
    vec![
        make("Acid Line", "Acid", tb303, &[(Cutoff, 0.45), (Resonance, 0.72), (EnvMod, 0.62), (Decay, 0.35), (Accent, 0.7)], &["303", "saw"], &[]),
        make("Squelch Box", "Acid", tb303, &[(Cutoff, 0.3), (Resonance, 0.92), (EnvMod, 0.8), (Decay, 0.28), (Accent, 0.85)], &["303", "resonant"], &[]),
        make("Hollow Acid", "Acid", tb303, &[(Waveform, 0.0), (Cutoff, 0.42), (Resonance, 0.78), (EnvMod, 0.6), (Decay, 0.4)], &["square"], &[]),
        make("Rubber Bite", "Acid", extended, &[(Cutoff, 0.35), (Resonance, 0.65), (EnvMod, 0.75), (Decay, 0.2), (Accent, 0.9)], &["short"], &[]),
        make("Silver Lead", "Acid", extended, &[(Tuning, 1.0), (Cutoff, 0.5), (Resonance, 0.75), (EnvMod, 0.4), (Decay, 0.55), (DelayOn, 1.0)], &["lead"], &[]),
        make("Rust Acid", "Driven", v1, &[(Cutoff, 0.4), (Resonance, 0.7), (EnvMod, 0.6), (DistOn, 1.0), (Drive, 0.34), (DistVolume, 0.90)], &["distortion"], &[]),
        make("Wall of Rat", "Driven", extended, &[(Cutoff, 0.5), (Resonance, 0.6), (EnvMod, 0.5), (DistOn, 1.0), (Drive, 0.50), (DistTone, 0.45), (DistVolume, 1.00)], &["distortion", "hard"], &[]),
        make("Fuzz Square", "Driven", tb303, &[(Waveform, 0.0), (Cutoff, 0.5), (Resonance, 0.55), (DistOn, 1.0), (Drive, 0.40), (DistVolume, 0.75)], &["distortion", "square"], &[]),
        make("Screamer Echo", "Driven", extended, &[(Tuning, 1.0), (Cutoff, 0.45), (Resonance, 0.85), (EnvMod, 0.6), (DistOn, 1.0), (Drive, 0.40), (DistVolume, 1.00), (DelayOn, 1.0), (DelayFeedback, 0.5)], &["lead", "delay"], &[]),
        make("Round Bass", "Bass", extended, &[(Volume, 1.0), (Cutoff, 0.36), (Resonance, 0.1), (EnvMod, 0.3), (Decay, 0.5), (Accent, 0.3)], &["soft"], &[]),
        make("Deep Square", "Bass", extended, &[(Waveform, 0.0), (Cutoff, 0.25), (Resonance, 0.15), (EnvMod, 0.2), (Decay, 0.6)], &["sub"], &[]),
        make("Pluck Bass", "Bass", extended, &[(Cutoff, 0.22), (Resonance, 0.3), (EnvMod, 0.6), (Decay, 0.18), (MinDecay, 0.2)], &["short"], &[]),
        make("Half Saw", "Bass", extended, &[(Waveform, 0.5), (Cutoff, 0.42), (Resonance, 0.25), (EnvMod, 0.35)], &["mixed"], &[]),
        make("Open Saw", "Bass", extended, &[(Volume, 0.6), (Cutoff, 0.8), (Resonance, 0.1), (EnvMod, 0.2), (Decay, 0.7)], &["bright"], &[]),
        make("Wide Pulse", "Bass", extended, &[(Volume, 0.6), (Waveform, 0.0), (PulseWidth, 0.55), (LfoRate, 0.12), (LfoToPw, 0.7), (Cutoff, 0.5), (Resonance, 0.2)], &["pwm"], &[]),
        make("Thin Reed", "Lead", extended, &[(Tuning, 1.0), (Waveform, 0.0), (PulseWidth, 0.8), (Cutoff, 0.6), (Resonance, 0.35), (HighPass, 0.5)], &["pwm"], &[]),
        make("Plate Lead", "Lead", extended, &[(Tuning, 1.0), (Cutoff, 0.55), (Resonance, 0.45), (EnvMod, 0.3), (Decay, 0.6), (ReverbOn, 1.0), (RvWet, 0.58), (RvDecay, 0.15)], &["reverb"], &[]),
        make("Dub Drop", "Lead", extended, &[(Cutoff, 0.35), (Resonance, 0.5), (EnvMod, 0.5), (DelayOn, 1.0), (DelayFeedback, 0.65), (DelayAmount, 0.5), (ReverbOn, 1.0)], &["delay", "dub"], &[]),
        make("Transistor Square", "303 Pulse", tb303, &[(Waveform, 0.0), (Pulse303, 1.0), (Cutoff, 0.45), (Resonance, 0.7), (EnvMod, 0.55)], &["303", "pulse"], &[]),
        make("Square Growl", "303 Pulse", v1, &[(Waveform, 0.0), (Pulse303, 1.0), (Cutoff, 0.38), (Resonance, 0.8), (EnvMod, 0.7), (DistOn, 1.0), (Drive, 0.28), (DistVolume, 0.80)], &["303", "pulse", "distortion"], &[]),
        make("Pulse and Saw", "303 Pulse", tb303, &[(Volume, 1.0), (Waveform, 0.5), (Pulse303, 1.0), (Cutoff, 0.5), (Resonance, 0.5)], &["303", "pulse"], &[]),
        make(
            "Warehouse Run",
            "Sequence",
            tb303,
            &[(Volume, 0.6), (Cutoff, 0.4), (Resonance, 0.78), (EnvMod, 0.6), (Decay, 0.3), (Accent, 0.8)],
            &["sequence"],
            &[
                step(60, false, false), step(60, false, true), step(72, true, false), step(60, false, false),
                step(-1, false, false), step(63, false, false), step(60, true, false), step(58, false, false),
                step(60, false, true), step(-1, false, false), step(60, false, false), step(67, true, true),
                step(60, false, false), step(72, false, false), step(-1, false, false), step(58, true, false),
            ],
        ),
        make(
            "Night Drive",
            "Sequence",
            extended,
            &[(Volume, 0.6), (Waveform, 0.0), (Cutoff, 0.34), (Resonance, 0.45), (EnvMod, 0.45), (DelayOn, 1.0), (DelayAmount, 0.25)],
            &["sequence", "delay"],
            &[
                step(60, false, false), step(-1, false, false), step(60, false, false), step(60, false, true),
                step(-1, false, false), step(67, false, false), step(70, true, false), step(67, false, false),
                step(60, false, false), step(-1, false, false), step(58, false, false), step(60, false, true),
                step(-1, false, false), step(63, true, false), step(65, false, false), step(67, false, false),
            ],
        ),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Transistor Bass's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Transistorbass, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 23);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Transistorbass, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let (read, _steps) = table_and_steps(channel.plugin_state.vec()).unwrap();
            assert_eq!(read, preset.params, "{}", preset.name);
            assert_eq!(channel.sample_path, "lynxdata:transistorbass/1");
        }
        // the two sequence presets keep their steps
        let run = bank.iter().find(|p| p.name == "Warehouse Run").unwrap();
        let mut channel = ChannelDef { instrument: InstrumentKind::Transistorbass, ..ChannelDef::default() };
        run.apply(&mut channel);
        let (_t, steps) = table_and_steps(channel.plugin_state.vec()).unwrap();
        assert_eq!(steps.len(), 16);
        assert_eq!(steps[2], Step { note: 72, slide: true, accent: false });
        assert_eq!(steps[4].note, -1);
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Transistorbass));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Transistorbass, "Transistor Bass").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Transistorbass);
    }
}
