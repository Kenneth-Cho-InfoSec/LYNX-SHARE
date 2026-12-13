//! Port of `src/core/BassDrumBank.cpp`: LYNX's own BassDrum bank on the documented parameters and state layout
//! ("SSLF" + size + "1kiK" + name + noise path + 23 floats). The engine is `lynx-dsp-f`'s `bass_drum`.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    #[allow(dead_code)] // part of the plugin layout; no preset sets it
    NoiseS,
    NoiseStart,
    NoisePitch,
    NoiseMix,
    NoiseFilter,
    Count,
}

const COUNT: usize = Param::Count as usize;

fn hz(f: f32) -> f32 {
    (f.log2() - 4.0) / 4.0 // 2^(4x + 4)
}

fn state_of(name: &str, noise: &str, p: &[f32; COUNT]) -> Vec<u8> {
    let mut s = b"SSLF".to_vec();
    let put = |s: &mut Vec<u8>, v: u32| s.extend_from_slice(&v.to_le_bytes());
    put(&mut s, (4 + 256 + 1024 + 4 * COUNT) as u32);
    put(&mut s, 0x4b69_6b31);
    let text = |s: &mut Vec<u8>, t: &str, size: usize| {
        let b = t.as_bytes();
        for i in 0..size {
            s.push(if i < b.len() && i + 1 < size { b[i] } else { 0 });
        }
    };
    text(&mut s, name, 256);
    text(&mut s, noise, 1024);
    for &v in p {
        put(&mut s, v.to_bits());
    }
    s
}

fn make(name: &str, category: &str, values: &[(Param, f32)], noise: &str, tags: &[&str]) -> BankPreset {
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
    for &(i, v) in values {
        p[i as usize] = v;
    }
    let params = ParamTable::from_pairs((0..COUNT).map(|i| (i as i32, p[i])));
    let state = state_of(name, noise, &p);
    BankPreset::new(
        name,
        category,
        tags.iter().map(|s| (*s).to_owned()).collect(),
        params,
        move |c: &mut ChannelDef| {
            set_plugin_state(c, state.clone());
            c.model_params.clear();
            if c.sample_path.is_empty() {
                c.sample_path = super::own_data_path(InstrumentKind::Bassdrum);
            }
        },
    )
}

/// `lynx::banks::bassDrumBank`.
pub fn bank() -> Vec<BankPreset> {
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

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers BassDrum's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Bassdrum, factory);
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_dsp_f::bass_drum;

    fn read_back(state: &[u8]) -> ParamTable {
        (0..COUNT as i64)
            .filter_map(|i| {
                let at = bass_drum::param_offset(state, i);
                (at >= 0).then(|| {
                    let at = at as usize;
                    (i as i32, f32::from_le_bytes(state[at..at + 4].try_into().unwrap()))
                })
            })
            .collect()
    }

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 20);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Bassdrum, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert!(bass_drum::state_usable(channel.plugin_state.vec()), "{}", preset.name);
            assert_eq!(read_back(channel.plugin_state.vec()), preset.params, "{}", preset.name);
            assert_eq!(channel.sample_path, "lynxdata:bassdrum/1");
            assert!(channel.model_params.is_empty());
        }
    }

    #[test]
    fn a_noise_preset_names_its_noise() {
        let bank = bank();
        let clap = bank.iter().find(|p| p.name == "Clap Kick").unwrap();
        let mut channel = ChannelDef { instrument: InstrumentKind::Bassdrum, ..ChannelDef::default() };
        clap.apply(&mut channel);
        assert_eq!(bass_drum::noise_name(channel.plugin_state.vec()), "LYNX Clap");
        assert!(bass_drum::is_own_noise("LYNX Clap"));
        let mut taken = channel.plugin_state.vec().to_vec();
        assert!(bass_drum::take_out_own_noise(&mut taken));
        assert_eq!(bass_drum::noise_name(&taken), "");
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Bassdrum));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Bassdrum, "BassDrum").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Bassdrum);
        assert!(bass_drum::state_usable(default.plugin_state.vec()));
    }
}
