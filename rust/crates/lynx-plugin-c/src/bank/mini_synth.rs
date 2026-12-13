//! Port of `src/core/MiniSynthBank.cpp`: LYNX's own MiniSynth bank on the documented 43 parameters and state
//! layout ("SSLF" + the `.flms` stream). The engine is not in the Rust workspace yet; the state layout is the
//! plugin's.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{own_path_if_empty, set_plugin_state, BankPreset, ParamTable};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(usize)]
#[allow(dead_code)]
enum Param {
    Voices = 0, Transpose, Slide, MwDest, MwAmount, OscKind, OscMod, Noise, Cutoff, Peak, Kbd, FltVel, FAtk, FDec,
    FSus, FRel, FAmount, LfoShape, LfoDest, LfoRate, LfoAmount, AAtk, ADec, ASus, ARel, DistOn, Overdrive, Decimator,
    DelayOn, DelayTime, DelayFeedback, DelayFilter, DelayMix, ChorusOn, ChorusRate, ChorusDepth, ChorusMix, PhaserOn,
    PhaserSpeed, PhaserWidth, PhaserFeedback, PhaserMix, PhaserFreq,
}

const COUNT: usize = 43;

const fn kind(k: usize) -> f32 {
    (k as f32 + 0.2) / 9.0
}

const SAW: f32 = kind(0);
const SAW_SAW: f32 = kind(1);
const PULSE: f32 = kind(2);
const SQR_SAW: f32 = kind(3);
const SQR_SQR: f32 = kind(4);
const SUPER_SAW: f32 = kind(5);
const BELL: f32 = kind(6);
const DEAF: f32 = kind(7);
const SPREAD: f32 = kind(8);
const POLY: f32 = 0.2;
const MONO: f32 = 0.5;
const LEAD: f32 = 1.0;

fn state_of(name: &str, p: &[f32; COUNT]) -> Vec<u8> {
    let mut body = vec![0x99, 0x46, 0x4C, 0x53, 0x0D, 0x0A, 0x1A, 0x0A];
    body.extend_from_slice(b"HEAD");
    body.extend_from_slice(&((6 + 2 * name.len()) as u32).to_le_bytes());
    body.extend_from_slice(&1u16.to_le_bytes());
    body.extend_from_slice(&1u16.to_le_bytes());
    body.extend_from_slice(&(name.len() as u16).to_le_bytes());
    for &b in name.as_bytes() {
        body.extend_from_slice(&(b as u16).to_le_bytes());
    }
    body.extend_from_slice(b"DATA");
    body.extend_from_slice(&((4 + 4 * COUNT) as u32).to_le_bytes());
    body.extend_from_slice(b"0rev");
    for v in p {
        body.extend_from_slice(&v.to_le_bytes());
    }
    let mut out = b"SSLF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// The parameter table of a saved MiniSynth state.
pub fn table_of_state(state: &[u8]) -> Option<ParamTable> {
    if state.len() < 24 || &state[0..4] != b"SSLF" || &state[16..20] != b"HEAD" {
        return None;
    }
    let head_len = u32::from_le_bytes(state[20..24].try_into().ok()?) as usize;
    let data_at = 24usize.checked_add(head_len)?;
    if state.len() < data_at + 12 || &state[data_at..data_at + 4] != b"DATA" {
        return None;
    }
    if &state[data_at + 8..data_at + 12] != b"0rev" {
        return None;
    }
    super::floats_at(state, data_at + 12, COUNT)
}

fn make(name: &str, category: &str, values: &[(Param, f32)], tags: &[&str]) -> BankPreset {
    use Param::*;
    let mut p = [0.0f32; COUNT];
    p[Voices as usize] = POLY;
    p[Transpose as usize] = 0.5;
    p[OscKind as usize] = SAW;
    p[Cutoff as usize] = 0.75;
    p[Peak as usize] = 0.1;
    p[Kbd as usize] = 0.3;
    p[FltVel as usize] = 0.2;
    p[FDec as usize] = 0.5;
    p[FSus as usize] = 0.5;
    p[FRel as usize] = 0.2;
    p[FAmount as usize] = 0.5;
    p[LfoRate as usize] = 0.4;
    p[LfoAmount as usize] = 0.5;
    p[ADec as usize] = 0.6;
    p[ASus as usize] = 0.8;
    p[ARel as usize] = 0.12;
    p[DelayTime as usize] = 0.7;
    p[DelayFeedback as usize] = 0.4;
    p[DelayFilter as usize] = 0.7;
    p[DelayMix as usize] = 0.3;
    p[ChorusRate as usize] = 0.3;
    p[ChorusDepth as usize] = 0.4;
    p[ChorusMix as usize] = 0.5;
    p[PhaserSpeed as usize] = 0.4;
    p[PhaserWidth as usize] = 0.5;
    p[PhaserFeedback as usize] = 0.3;
    p[PhaserMix as usize] = 0.5;
    p[PhaserFreq as usize] = 0.5;
    for &(i, v) in values {
        p[i as usize] = v;
    }
    let state = state_of(name, &p);
    let params = ParamTable::from_pairs((0..COUNT).map(|i| (i as i32, p[i])));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
        own_path_if_empty(c, InstrumentKind::Minisynth);
    })
}

/// `lynx::banks::miniSynthBank`.
pub fn bank() -> Vec<BankPreset> {
    use Param::*;
    vec![
        make("Plain Saw", "Keys", &[], &["saw"]),
        make("Glass Keys", "Keys", &[(OscKind, BELL), (OscMod, 0.35), (Cutoff, 0.8), (ASus, 0.3), (ADec, 0.5), (ARel, 0.3), (ChorusOn, 1.0)], &["bell"]),
        make("Clav Stab", "Keys", &[(OscKind, PULSE), (OscMod, 0.7), (Cutoff, 0.45), (FAmount, 0.8), (FDec, 0.25), (FSus, 0.0), (ADec, 0.4), (ASus, 0.0)], &["pluck"]),
        make("Organ Drift", "Keys", &[(OscKind, SQR_SQR), (OscMod, 0.5), (Cutoff, 0.6), (ASus, 0.45), (ADec, 0.15), (PhaserOn, 1.0)], &["organ"]),
        make("Big Super", "Lead", &[(OscKind, SUPER_SAW), (OscMod, 0.45), (Cutoff, 0.9), (ARel, 0.25), (DelayOn, 1.0)], &["supersaw"]),
        make("Mono Cutter", "Lead", &[(Voices, LEAD), (Slide, 0.35), (OscKind, SAW_SAW), (OscMod, 0.25), (Cutoff, 0.7), (Peak, 0.35)], &["mono"]),
        make("Square Whistle", "Lead", &[(Voices, LEAD), (Slide, 0.45), (OscKind, PULSE), (OscMod, 0.4), (Cutoff, 0.75), (LfoDest, 0.5), (LfoAmount, 0.56), (DelayOn, 1.0)], &["vibrato"]),
        make("Dirty Lead", "Lead", &[(Voices, MONO), (OscKind, SQR_SAW), (OscMod, 0.3), (DistOn, 1.0), (Overdrive, 0.5), (Cutoff, 0.6)], &["distortion"]),
        make("Sync Bite", "Lead", &[(OscKind, SPREAD), (OscMod, 0.4), (Peak, 0.5), (Cutoff, 0.55), (FAmount, 0.75), (FDec, 0.4), (FSus, 0.2)], &["resonant"]),
        make("Sub Saw", "Bass", &[(Voices, MONO), (Transpose, 0.0), (Cutoff, 0.4), (FAmount, 0.65), (FDec, 0.35), (FSus, 0.2)], &["bass"]),
        make("Pulse Bass", "Bass", &[(Voices, MONO), (Transpose, 0.0), (OscKind, PULSE), (OscMod, 0.4), (Cutoff, 0.42), (FAmount, 0.7), (FDec, 0.3), (FSus, 0.1)], &["bass"]),
        make("Reese", "Bass", &[(Voices, MONO), (Transpose, 0.0), (OscKind, SAW_SAW), (OscMod, 0.5), (Cutoff, 0.5), (ASus, 1.0), (PhaserOn, 1.0), (PhaserMix, 0.3)], &["detuned"]),
        make("Wobble", "Bass", &[(Voices, MONO), (Transpose, 0.0), (OscKind, SQR_SAW), (Cutoff, 0.35), (Peak, 0.4), (LfoRate, 0.2), (LfoAmount, 0.8), (ASus, 1.0)], &["lfo"]),
        make("Deaf Growl", "Bass", &[(Voices, MONO), (Transpose, 0.0), (OscKind, DEAF), (OscMod, 0.6), (Cutoff, 0.5), (DistOn, 1.0), (Overdrive, 0.35)], &["distortion"]),
        make("Soft Pad", "Pad", &[(OscKind, SUPER_SAW), (OscMod, 0.3), (Cutoff, 0.55), (AAtk, 0.6), (ASus, 1.0), (ARel, 0.5), (ChorusOn, 1.0)], &["slow"]),
        make("Phase Pad", "Pad", &[(OscKind, SAW_SAW), (OscMod, 0.3), (Cutoff, 0.6), (AAtk, 0.55), (ASus, 1.0), (ARel, 0.5), (PhaserOn, 1.0), (PhaserMix, 0.7)], &["phaser"]),
        make("Breathing", "Pad", &[(OscKind, SQR_SAW), (Noise, 0.35), (Cutoff, 0.45), (LfoRate, 0.6), (LfoAmount, 0.65), (AAtk, 0.5), (ASus, 1.0), (ARel, 0.5)], &["noise"]),
        make("Bell Cloud", "Pad", &[(OscKind, BELL), (OscMod, 0.6), (AAtk, 0.4), (ARel, 0.6), (DelayOn, 1.0), (ChorusOn, 1.0)], &["bell"]),
        make("Trance Pluck", "Pluck", &[(OscKind, SUPER_SAW), (OscMod, 0.4), (Cutoff, 0.5), (FAmount, 0.85), (FDec, 0.3), (FSus, 0.05), (ADec, 0.45), (ASus, 0.0), (ARel, 0.25), (DelayOn, 1.0)], &["supersaw"]),
        make("Dry Pluck", "Pluck", &[(Cutoff, 0.35), (FAmount, 0.8), (FDec, 0.25), (FSus, 0.0), (ADec, 0.4), (ASus, 0.0)], &["short"]),
        make("Hollow Pluck", "Pluck", &[(OscKind, SQR_SQR), (OscMod, 0.2), (Cutoff, 0.4), (FAmount, 0.75), (FDec, 0.3), (FSus, 0.0), (ADec, 0.45), (ASus, 0.0), (ChorusOn, 1.0)], &["square"]),
        make("Bit Toy", "FX", &[(OscKind, PULSE), (OscMod, 0.3), (DistOn, 1.0), (Decimator, 0.6), (ASus, 0.5)], &["lofi"]),
        make("Wind", "FX", &[(Noise, 1.0), (Cutoff, 0.72), (Peak, 0.5), (LfoRate, 0.7), (LfoAmount, 0.7), (AAtk, 0.6), (ASus, 1.0), (ARel, 0.6)], &["noise"]),
        make("Siren", "FX", &[(Voices, MONO), (LfoDest, 0.5), (LfoAmount, 0.85), (LfoRate, 0.45), (ASus, 1.0), (DelayOn, 1.0)], &["lfo"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers MiniSynth's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Minisynth, factory);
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
            let mut channel = ChannelDef { instrument: InstrumentKind::Minisynth, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let read = table_of_state(channel.plugin_state.vec()).unwrap();
            assert_eq!(read, preset.params, "{}", preset.name);
            assert_eq!(channel.sample_path, "lynxdata:minisynth/1");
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
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Minisynth));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Minisynth, "MiniSynth").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Minisynth);
        assert!(!default.plugin_state.is_empty());
    }
}
