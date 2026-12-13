//! Port of `src/core/BassDrumBank.cpp`: LYNX's own BassDrum bank (round 190rh), designed for LYNX on the documented
//! parameters and state layout ("SSLF" + size + "1kiK" + name + noise path + 23 floats). The noises it names are
//! LYNX's own data sets.

use crate::native_data;
use lynx_core::cowvector::CowVector;
use lynx_core::song::InstrumentKind;
use lynx_platform::lynx_banks::Preset;

#[derive(Clone, Copy)]
#[allow(dead_code)] // the full parameter table of the C++ enum, as documented
enum Param {
    Output = 0,
    Sampling,
    Duration,
    Butt,
    Drive,
    Attack,
    BaseHz,
    Peak,
    Slide,
    VarBase,
    VarPeak,
    VarSlide,
    VarPhase,
    ClickCut,
    ClickFreq,
    ClickAmount,
    NoiseA,
    NoiseD,
    NoiseS,
    NoiseStart,
    NoisePitch,
    NoiseMix,
    NoiseFilter,
    Count,
}

const COUNT: usize = Param::Count as usize;

/// 2^(4x + 4).
fn hz(f: f32) -> f32 {
    (f.log2() - 4.0) / 4.0
}

fn put_u32(s: &mut Vec<u8>, v: u32) {
    s.extend_from_slice(&v.to_le_bytes());
}

fn state_of(name: &str, noise: &str, p: &[f32; COUNT]) -> Vec<u8> {
    let mut s = b"SSLF".to_vec();
    put_u32(&mut s, (4 + 256 + 1024 + 4 * COUNT) as u32);
    put_u32(&mut s, 0x4b69_6b31);
    let text = |s: &mut Vec<u8>, t: &str, size: usize| {
        for i in 0..size {
            s.push(if i < t.len() && i + 1 < size { t.as_bytes()[i] } else { 0 });
        }
    };
    text(&mut s, name, 256);
    text(&mut s, noise, 1024);
    for v in p {
        s.extend_from_slice(&v.to_le_bytes());
    }
    s
}

fn make(name: &str, category: &str, values: &[(Param, f32)], noise: &str, tags: &[&str]) -> Preset {
    let mut p = [0.0f32; COUNT];
    p[Param::Output as usize] = 0.5;
    p[Param::Sampling as usize] = 0.5;
    p[Param::Duration as usize] = 0.75;
    p[Param::Butt as usize] = 0.3;
    p[Param::Drive as usize] = 0.1;
    p[Param::Attack as usize] = 0.05;
    p[Param::BaseHz as usize] = hz(48.0);
    p[Param::Peak as usize] = 0.45;
    p[Param::Slide as usize] = 0.3;
    p[Param::VarBase as usize] = 0.5;
    p[Param::VarPeak as usize] = 0.5;
    p[Param::VarSlide as usize] = 0.5;
    p[Param::ClickCut as usize] = 0.5;
    p[Param::ClickFreq as usize] = 0.5;
    p[Param::NoiseA as usize] = 0.0;
    p[Param::NoiseD as usize] = 0.75;
    p[Param::NoiseStart as usize] = 0.5;
    p[Param::NoisePitch as usize] = 0.5;
    p[Param::NoiseFilter as usize] = 0.9;
    for (i, v) in values {
        p[*i as usize] = *v;
    }
    let state = state_of(name, noise, &p);
    Preset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), move |c| {
        c.plugin_state = CowVector::from_vec(state.clone());
        c.model_params.clear();
        if c.sample_path.is_empty() {
            c.sample_path = native_data::own_path(InstrumentKind::Bassdrum);
        }
    })
}

/// `bassDrumBank()`.
pub fn bass_drum_bank() -> Vec<Preset> {
    use Param::*;
    const HISS: &str = "LYNX Hiss";
    const CRUSH: &str = "LYNX Crush";
    const METAL: &str = "LYNX Metal";
    const CLAP: &str = "LYNX Clap";
    vec![
        make("Plain Kick", "Kick", &[], "", &[]),
        make("Club Kick", "Kick", &[(Peak, 0.55), (Slide, 0.25), (ClickAmount, 0.5), (Drive, 0.2)], "", &[]),
        make("Deep Sub", "Kick", &[(BaseHz, hz(38.0)), (Duration, 0.9), (Peak, 0.3), (Butt, 0.6)], "", &["sub"]),
        make("Long Boom", "Kick", &[(BaseHz, hz(42.0)), (Duration, 1.0), (Peak, 0.4), (Slide, 0.2), (Drive, 0.15)], "", &["808"]),
        make("Tight Kick", "Kick", &[(Duration, 0.5), (BaseHz, hz(58.0)), (Slide, 0.22)], "", &["short"]),
        make("Punch", "Kick", &[(Duration, 0.6), (Peak, 0.65), (Slide, 0.2), (Butt, 0.5), (ClickAmount, 0.6)], "", &[]),
        make("Soft Thud", "Kick", &[(Attack, 0.35), (Peak, 0.25), (Slide, 0.35)], "", &["soft"]),
        make("Wood Kick", "Kick", &[(Duration, 0.5), (BaseHz, hz(72.0)), (ClickAmount, 0.7), (ClickFreq, 0.7)], "", &[]),
        make("Hard Kick", "Hard", &[(Drive, 0.55), (Peak, 0.6), (Slide, 0.35), (ClickAmount, 0.6)], "", &["drive"]),
        make("Gabber", "Hard", &[(Drive, 0.85), (BaseHz, hz(52.0)), (Peak, 0.7), (Slide, 0.45), (Duration, 0.9), (Output, 0.42)], "", &["distorted"]),
        make("Rave Stomp", "Hard", &[(Drive, 0.7), (Peak, 0.55), (Slide, 0.4), (NoiseMix, 0.35), (Output, 0.45)], CRUSH, &["distorted"]),
        make("Dirt Kick", "Hard", &[(Drive, 0.4), (NoiseMix, 0.45), (NoiseD, 0.68)], CRUSH, &[]),
        make("Beater", "Noise", &[(NoiseMix, 0.4), (NoiseD, 0.68), (NoiseFilter, 0.8)], HISS, &[]),
        make("Air Kick", "Noise", &[(NoiseMix, 0.5), (NoiseD, 0.85), (NoiseFilter, 1.0), (Duration, 0.65)], HISS, &[]),
        make("Tin Kick", "Noise", &[(NoiseMix, 0.5), (NoiseD, 0.85), (NoiseFilter, 1.0)], METAL, &["metal"]),
        make("Clap Kick", "Noise", &[(NoiseMix, 0.6), (NoiseD, 0.85), (NoiseFilter, 1.0)], CLAP, &["clap"]),
        make("Late Clap", "Noise", &[(NoiseMix, 0.6), (NoiseD, 0.85), (NoiseStart, 0.75), (NoiseFilter, 1.0)], CLAP, &["clap"]),
        make("Low Tom", "Tom", &[(BaseHz, hz(82.0)), (Peak, 0.25), (Slide, 0.3), (Duration, 0.75)], "", &["tom"]),
        make("High Tom", "Tom", &[(BaseHz, hz(140.0)), (Peak, 0.22), (Slide, 0.3), (Duration, 0.65)], "", &["tom"]),
        make("Twin Drop", "Tom", &[(BaseHz, hz(64.0)), (VarBase, 0.65), (VarPeak, 0.6), (VarPhase, 0.4), (Duration, 0.8)], "", &["two oscillators"]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    #[test]
    fn the_bank_writes_the_1kik_state() {
        let bank = bass_drum_bank();
        assert_eq!(bank.len(), 20);
        assert_eq!(bank[0].name, "Plain Kick");
        let mut c = ChannelDef::default();
        (bank[0].apply)(&mut c);
        let state = c.plugin_state.as_slice();
        assert_eq!(&state[..4], b"SSLF");
        assert_eq!(state.len(), 4 + 4 + 4 + 256 + 1024 + 4 * 23);
        assert_eq!(&state[8..12], &0x4b69_6b31u32.to_le_bytes());
        assert_eq!(&state[12..22], b"Plain Kick");
        assert!(c.model_params.is_empty());
        assert_eq!(c.sample_path, "lynxdata:bassdrum/1");
        // the named noise goes in the state
        let mut c = ChannelDef::default();
        (bank[14].apply)(&mut c); // Tin Kick
        assert_eq!(&c.plugin_state.as_slice()[268..278], b"LYNX Metal");
    }
}
