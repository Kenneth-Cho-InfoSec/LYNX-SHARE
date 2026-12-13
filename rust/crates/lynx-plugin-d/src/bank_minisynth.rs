//! Port of `src/core/MiniSynthBank.cpp`: LYNX's own MiniSynth bank (round 190rh), designed for LYNX on the documented
//! parameters and state layout ("SSLF" + the `.flms` stream). A preset writes the plugin state from the parameter
//! table; no FL preset was read for it.

use crate::native_data;
use lynx_core::cowvector::CowVector;
use lynx_core::song::InstrumentKind;
use lynx_platform::lynx_banks::Preset;

#[derive(Clone, Copy)]
#[allow(dead_code)] // the full parameter table of the C++ enum, as documented
enum Param {
    Voices = 0,
    Transpose,
    Slide,
    MwDest,
    MwAmount,
    OscKind,
    OscMod,
    Noise,
    Cutoff,
    Peak,
    Kbd,
    FltVel,
    FAtk,
    FDec,
    FSus,
    FRel,
    FAmount,
    LfoShape,
    LfoDest,
    LfoRate,
    LfoAmount,
    AAtk,
    ADec,
    ASus,
    ARel,
    DistOn,
    Overdrive,
    Decimator,
    DelayOn,
    DelayTime,
    DelayFeedback,
    DelayFilter,
    DelayMix,
    ChorusOn,
    ChorusRate,
    ChorusDepth,
    ChorusMix,
    PhaserOn,
    PhaserSpeed,
    PhaserWidth,
    PhaserFeedback,
    PhaserMix,
    PhaserFreq,
    Count,
}

const COUNT: usize = Param::Count as usize;

// the oscillator kinds (int (9p))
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

fn put_u16(body: &mut Vec<u8>, v: u16) {
    body.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(body: &mut Vec<u8>, v: u32) {
    body.extend_from_slice(&v.to_le_bytes());
}
fn put_f32(body: &mut Vec<u8>, v: f32) {
    body.extend_from_slice(&v.to_le_bytes());
}

fn state_of(name: &str, p: &[f32; COUNT]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&[0x99, 0x46, 0x4C, 0x53, 0x0D, 0x0A, 0x1A, 0x0A]);
    body.extend_from_slice(b"HEAD");
    put_u32(&mut body, (6 + 2 * name.len()) as u32);
    put_u16(&mut body, 1);
    put_u16(&mut body, 1);
    put_u16(&mut body, name.len() as u16);
    for c in name.bytes() {
        put_u16(&mut body, c as u16);
    }
    body.extend_from_slice(b"DATA");
    put_u32(&mut body, (4 + 4 * p.len()) as u32);
    body.extend_from_slice(b"0rev");
    for v in p {
        put_f32(&mut body, *v);
    }
    let mut out = b"SSLF".to_vec();
    put_u32(&mut out, body.len() as u32);
    out.extend_from_slice(&body);
    out
}

fn make(name: &str, category: &str, values: &[(Param, f32)], tags: &[&str]) -> Preset {
    let mut p = [0.0f32; COUNT];
    p[Param::Voices as usize] = POLY;
    p[Param::Transpose as usize] = 0.5;
    p[Param::OscKind as usize] = SAW;
    p[Param::Cutoff as usize] = 0.75;
    p[Param::Peak as usize] = 0.1;
    p[Param::Kbd as usize] = 0.3;
    p[Param::FltVel as usize] = 0.2;
    p[Param::FDec as usize] = 0.5;
    p[Param::FSus as usize] = 0.5;
    p[Param::FRel as usize] = 0.2;
    p[Param::FAmount as usize] = 0.5;
    p[Param::LfoRate as usize] = 0.4;
    p[Param::LfoAmount as usize] = 0.5;
    p[Param::ADec as usize] = 0.6;
    p[Param::ASus as usize] = 0.8;
    p[Param::ARel as usize] = 0.12;
    p[Param::DelayTime as usize] = 0.7;
    p[Param::DelayFeedback as usize] = 0.4;
    p[Param::DelayFilter as usize] = 0.7;
    p[Param::DelayMix as usize] = 0.3;
    p[Param::ChorusRate as usize] = 0.3;
    p[Param::ChorusDepth as usize] = 0.4;
    p[Param::ChorusMix as usize] = 0.5;
    p[Param::PhaserSpeed as usize] = 0.4;
    p[Param::PhaserWidth as usize] = 0.5;
    p[Param::PhaserFeedback as usize] = 0.3;
    p[Param::PhaserMix as usize] = 0.5;
    p[Param::PhaserFreq as usize] = 0.5;
    for (i, v) in values {
        p[*i as usize] = *v;
    }
    let state = state_of(name, &p);
    Preset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), move |c| {
        c.plugin_state = CowVector::from_vec(state.clone());
        c.model_params.clear(); // (the desktop plugin)
        if c.sample_path.is_empty() {
            c.sample_path = native_data::own_path(InstrumentKind::Minisynth);
        }
    })
}

/// `miniSynthBank()`.
pub fn mini_synth_bank() -> Vec<Preset> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    #[test]
    fn the_bank_writes_a_flms_state_and_keeps_the_sample_path() {
        let bank = mini_synth_bank();
        assert_eq!(bank.len(), 24);
        assert_eq!(bank[0].name, "Plain Saw");
        assert_eq!(bank[0].category, "Keys");
        let mut c = ChannelDef::default();
        (bank[0].apply)(&mut c);
        let state = c.plugin_state.as_slice();
        assert_eq!(&state[..4], b"SSLF");
        assert_eq!(&state[8..16], &[0x99, 0x46, 0x4C, 0x53, 0x0D, 0x0A, 0x1A, 0x0A]);
        assert!(c.model_params.is_empty());
        assert_eq!(c.sample_path, "lynxdata:minisynth/1");
        let mut c = ChannelDef::default();
        c.sample_path = "mine.flms".into();
        (bank[1].apply)(&mut c);
        assert_eq!(c.sample_path, "mine.flms");
        // a different preset writes a different state
        let mut a = ChannelDef::default();
        let mut b = ChannelDef::default();
        (bank[0].apply)(&mut a);
        (bank[1].apply)(&mut b);
        assert_ne!(a.plugin_state.as_slice(), b.plugin_state.as_slice());
    }
}
