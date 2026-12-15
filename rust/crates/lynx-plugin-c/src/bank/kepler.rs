//! Port of `src/core/KeplerBank.cpp`: LYNX's own Kepler and Kepler Exo banks on the documented state streams
//! ("Kepler-1" / "Kepler-2", wrapped as FL wraps them). The engines are not in the Rust workspace yet; the streams
//! are the plugins'.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_platform::lynx_banks;

use super::{own_path_if_empty, set_plugin_state, trims, BankPreset, ParamTable};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(usize)]
#[allow(dead_code)]
enum Panel {
    ArpOn = 0, ArpMode, ArpRange, ArpRate, ArpSync, LfoRate, LfoSync, LfoDelay, LfoTrigMode, LfoTrigger, DcoLfo,
    PwAmount, PwSource, PulseOn, SawOn, SubOn, SubLevel, Noise, HighPass, Cutoff, Resonance, EnvPolarity, EnvAmount,
    VcfLfo, KeyFollow, VcaSource, Attack, Decay, Sustain, Release, Chorus, Hold, Octave, Volume, RetrigOn,
    RetrigPhase,
}
const PANEL_COUNT: usize = 36;
/// Parameters in the wrapped Kepler-1 stream: 12 wrapper bytes, the 9-byte name with its length, two integers.
const PANEL_AT: usize = 12 + 4 + 9 + 8;

const EXO_COUNT: usize = 0x9b;
/// Parameters in the doubly wrapped Kepler-2 stream: 16 outer bytes, 12 wrapper bytes, name, two integers.
const EXO_AT: usize = 16 + 12 + 4 + 9 + 8;

struct Bytes(Vec<u8>);
impl Bytes {
    fn i(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f(&mut self, v: f32) {
        self.i(v.to_bits());
    }
    fn name(&mut self, n: &str) {
        // The C++ reads nine bytes from the literal, so the terminator is part of the stream.
        self.i(9);
        let b = n.as_bytes();
        for k in 0..9 {
            self.0.push(b.get(k).copied().unwrap_or(0));
        }
    }
}

fn wrapped(stream: &[u8]) -> Vec<u8> {
    let mut s = Bytes(Vec::new());
    s.i(0);
    s.i(stream.len() as u32);
    s.i(0);
    s.0.extend_from_slice(stream);
    s.0
}

fn exo_wrapped(engine: &[u8]) -> Vec<u8> {
    let mut s = Bytes(Vec::new());
    s.i(1);
    s.i(1);
    s.i(engine.len() as u32);
    s.i(0);
    s.0.extend_from_slice(engine);
    s.0.resize(s.0.len() + 68, 0);
    s.0
}

fn make(name: &str, category: &str, values: &[(Panel, f32)], tags: &[&str]) -> BankPreset {
    use Panel::*;
    let mut p = [0.0f32; PANEL_COUNT];
    p[ArpRate as usize] = 0.5;
    p[LfoRate as usize] = 0.5;
    p[PwAmount as usize] = 0.4;
    p[SawOn as usize] = 1.0;
    p[SubLevel as usize] = 0.5;
    p[Cutoff as usize] = 0.6;
    p[Resonance as usize] = 0.15;
    p[EnvAmount as usize] = 0.3;
    p[KeyFollow as usize] = 0.5;
    p[Attack as usize] = 0.05;
    p[Decay as usize] = 0.45;
    p[Sustain as usize] = 0.6;
    p[Release as usize] = 0.3;
    p[Octave as usize] = 0.5;
    p[Volume as usize] = 0.55;
    for &(i, v) in values {
        p[i as usize] = v;
    }
    p[Volume as usize] = (p[Volume as usize] * 10f32.powf((trims::trim_db("Kepler", name) / 20.0) as f32)).clamp(0.0, 1.0);
    let mut s = Bytes(Vec::new());
    s.name("Kepler-1");
    s.i(4);
    s.i(PANEL_COUNT as u32);
    for v in &p {
        s.f(*v);
    }
    s.0.push(0);
    s.f(0.6);
    s.f(0.5);
    for _ in 0..3 {
        s.0.push(0);
    }
    let state = wrapped(&s.0);
    let params = ParamTable::from_pairs((0..PANEL_COUNT).map(|i| (i as i32, p[i])));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
        own_path_if_empty(c, InstrumentKind::Kepler);
    })
}

/// The parameter table of a saved Kepler state.
pub fn table_of_state(state: &[u8]) -> Option<ParamTable> {
    super::floats_at(state, PANEL_AT, PANEL_COUNT)
}

fn make_exo(name: &str, category: &str, values: &[(i32, f32)], tags: &[&str]) -> BankPreset {
    // shortcut: the other parameters start at 0.0 — keplerExoDefault(i) in the C++ is the engine's own table,
    // which is not in the bank file; the named ones below take the C++ makeExo defaults.
    let mut p = [0.0f32; EXO_COUNT];
    p[0x6e] = 0.0; // delay off unless a preset asks
    p[0x25] = 0.6; // cutoff
    p[0x26] = 0.15; // resonance
    p[0x2c] = 0.3; // env amount
    p[0x27] = 0.5; // key follow
    p[0x3d] = 0.05;
    p[0x3e] = 0.45;
    p[0x3f] = 0.6;
    p[0x40] = 0.3;
    p[0x48] = 0.5;
    for &(i, v) in values {
        p[i as usize] = v;
    }
    let mut s = Bytes(Vec::new());
    s.name("Kepler-2");
    s.i(4);
    s.i(EXO_COUNT as u32);
    for v in &p {
        s.f(*v);
    }
    s.i(1);
    s.i(8);
    for _ in 0..16 {
        s.i(0xffff_ffff);
    }
    for _ in 0..3 {
        s.0.push(0);
    }
    let state = exo_wrapped(&wrapped(&s.0));
    let params = ParamTable::from_pairs((0..EXO_COUNT).map(|i| (i as i32, p[i])));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
        own_path_if_empty(c, InstrumentKind::KeplerExo);
    })
}

/// The parameter table of a saved Kepler Exo state.
pub fn exo_table_of_state(state: &[u8]) -> Option<ParamTable> {
    super::floats_at(state, EXO_AT, EXO_COUNT)
}

/// `lynx::banks::keplerBank`.
pub fn bank() -> Vec<BankPreset> {
    use Panel::*;
    vec![
        make("Plain Saw", "Keys", &[], &[]),
        make("Soft Brass", "Keys", &[(Attack, 0.25), (Cutoff, 0.45), (EnvAmount, 0.5), (Sustain, 0.7), (Chorus, 0.4)], &["brass"]),
        make("Clavi Pulse", "Keys", &[(SawOn, 0.0), (PulseOn, 1.0), (PwAmount, 0.7), (Cutoff, 0.45), (EnvAmount, 0.6), (Decay, 0.3), (Sustain, 0.0)], &["pulse"]),
        make("Organ Sub", "Keys", &[(PulseOn, 1.0), (SawOn, 0.0), (SubOn, 1.0), (VcaSource, 1.0), (Cutoff, 0.7), (Chorus, 1.0)], &["organ"]),
        make("Strings", "Pad", &[(Attack, 0.55), (Release, 0.6), (Sustain, 1.0), (Cutoff, 0.62), (Chorus, 0.4)], &["slow"]),
        make("PWM Pad", "Pad", &[(PulseOn, 1.0), (PwAmount, 0.8), (LfoRate, 0.35), (Attack, 0.5), (Release, 0.6), (Sustain, 1.0), (Chorus, 1.0)], &["pwm"]),
        make("Dark Pad", "Pad", &[(SubOn, 1.0), (Attack, 0.6), (Release, 0.65), (Sustain, 1.0), (Cutoff, 0.42), (Chorus, 0.4)], &["slow"]),
        make("Wind Pad", "Pad", &[(Noise, 0.35), (Attack, 0.6), (Release, 0.65), (Sustain, 1.0), (Cutoff, 0.5), (Resonance, 0.4), (VcfLfo, 0.3), (Chorus, 1.0)], &["noise"]),
        make("Sweep Pad", "Pad", &[(Attack, 0.7), (Decay, 0.8), (Release, 0.65), (Cutoff, 0.3), (EnvAmount, 0.8), (Resonance, 0.45), (Chorus, 1.0)], &["filter"]),
        make("Sub Bass", "Bass", &[(SawOn, 0.0), (SubOn, 1.0), (SubLevel, 1.0), (Octave, 0.0), (Cutoff, 0.4), (Release, 0.1)], &["sub"]),
        make("Saw Bass", "Bass", &[(SubOn, 1.0), (Octave, 0.0), (Cutoff, 0.35), (EnvAmount, 0.5), (Decay, 0.35), (Sustain, 0.2), (Release, 0.1)], &["saw"]),
        make("Pulse Bass", "Bass", &[(SawOn, 0.0), (PulseOn, 1.0), (PwAmount, 0.5), (Octave, 0.0), (Cutoff, 0.4), (EnvAmount, 0.45), (Decay, 0.35), (Sustain, 0.2), (Release, 0.1)], &["pulse"]),
        make("Reso Bass", "Bass", &[(Octave, 0.0), (Cutoff, 0.3), (Resonance, 0.6), (EnvAmount, 0.55), (Decay, 0.4), (Sustain, 0.0), (Release, 0.1)], &["resonant"]),
        make("Bright Lead", "Lead", &[(Cutoff, 0.8), (Sustain, 0.9), (DcoLfo, 0.1), (LfoDelay, 0.3)], &["vibrato"]),
        make("Hollow Lead", "Lead", &[(SawOn, 0.0), (PulseOn, 1.0), (PwAmount, 0.1), (Cutoff, 0.6), (Sustain, 0.9), (Chorus, 0.4)], &["square"]),
        make("Stack Lead", "Lead", &[(PulseOn, 1.0), (SubOn, 1.0), (SubLevel, 0.8), (Cutoff, 0.65), (EnvAmount, 0.4), (Chorus, 1.0)], &["thick"]),
        make("Short Pluck", "Pluck", &[(Cutoff, 0.35), (EnvAmount, 0.65), (Decay, 0.28), (Sustain, 0.0), (Release, 0.25)], &[]),
        make("Chorus Pluck", "Pluck", &[(SubOn, 1.0), (Cutoff, 0.4), (EnvAmount, 0.6), (Decay, 0.35), (Sustain, 0.0), (Release, 0.35), (Chorus, 1.0)], &[]),
        make("Noise Pluck", "Pluck", &[(Noise, 0.4), (Cutoff, 0.4), (Resonance, 0.35), (EnvAmount, 0.55), (Decay, 0.25), (Sustain, 0.0)], &["noise"]),
        make("Arp Run", "Arp", &[(ArpOn, 1.0), (ArpRange, 0.5), (ArpRate, 0.55), (Cutoff, 0.5), (EnvAmount, 0.45), (Decay, 0.3), (Sustain, 0.1)], &["arpeggio"]),
        make("Self Tone", "FX", &[(SawOn, 0.0), (Resonance, 1.0), (Cutoff, 0.5), (KeyFollow, 1.0), (Noise, 0.05), (Sustain, 1.0), (Chorus, 0.4)], &["whistle"]),
        make("Surf", "FX", &[(SawOn, 0.0), (Noise, 1.0), (Cutoff, 0.45), (VcfLfo, 0.6), (LfoRate, 0.2), (Attack, 0.6), (Release, 0.7), (Sustain, 1.0)], &["noise"]),
    ]
}

/// `lynx::banks::keplerExoBank`.
pub fn exo_bank() -> Vec<BankPreset> {
    const X_PW: i32 = 0x05;
    const X_PULSE: i32 = 0x07;
    const X_SAW: i32 = 0x08;
    const X_SUB: i32 = 0x09;
    const X_SUB_LEVEL: i32 = 0x0a;
    const X_DCO2: i32 = 0x0c;
    const X_SEMI: i32 = 0x0d;
    const X_DETUNE: i32 = 0x0e;
    const X_SAW2: i32 = 0x0f;
    const X_PULSE2: i32 = 0x1a;
    const X_SYNC: i32 = 0x1b;
    const X_CROSS12: i32 = 0x1c;
    const X_NOISE: i32 = 0x22;
    const X_AM: i32 = 0x23;
    const X_CUTOFF: i32 = 0x25;
    const X_RES: i32 = 0x26;
    const X_ENV_AMOUNT: i32 = 0x2c;
    const X_ATK: i32 = 0x3d;
    const X_DEC: i32 = 0x3e;
    const X_SUS: i32 = 0x3f;
    const X_REL: i32 = 0x40;
    const X_CHORUS: i32 = 0x45;
    const X_VOLUME: i32 = 0x48;
    const X_MONO: i32 = 0x4b;
    const X_LEGATO: i32 = 0x4c;
    const X_OCTAVE: i32 = 0x53;
    const X_ARP: i32 = 0x55;
    const X_ARP_RATE: i32 = 0x56;
    const X_ARP_RANGE: i32 = 0x58;
    const X_DELAY: i32 = 0x6e;
    const X_REVERB: i32 = 0x79;
    const X_SAT: i32 = 0x86;
    const X_SAT_AMOUNT: i32 = 0x87;
    const X_HYPER: i32 = 0x89;
    const X_HYPER_MIX: i32 = 0x93;
    vec![
        make_exo("Two Saws", "Lead", &[(X_DCO2, 1.0), (X_DETUNE, 0.45)], &["detuned"]),
        make_exo("Fifth Stack", "Lead", &[(X_DCO2, 1.0), (X_SEMI, 0.65), (X_CUTOFF, 0.7), (X_CHORUS, 0.4)], &["fifth"]),
        make_exo("Sync Edge", "Lead", &[(X_DCO2, 1.0), (X_SYNC, 1.0), (X_SEMI, 0.75), (X_CUTOFF, 0.75)], &["sync"]),
        make_exo("Solo Glide", "Lead", &[(X_MONO, 1.0), (X_LEGATO, 1.0), (0x50, 0.4), (X_CUTOFF, 0.7), (X_DELAY, 1.0)], &["mono"]),
        make_exo("Driven Saw", "Lead", &[(X_DCO2, 1.0), (X_SAT, 1.0), (X_SAT_AMOUNT, 0.5), (X_VOLUME, 0.4)], &["saturation"]),
        make_exo("Pulse Lead", "Lead", &[(X_SAW, 0.0), (X_PULSE, 1.0), (X_PW, 0.3), (X_DELAY, 1.0)], &["pulse"]),
        make_exo("Wide Strings", "Pad", &[(X_DCO2, 1.0), (X_ATK, 0.55), (X_REL, 0.6), (X_SUS, 1.0), (X_HYPER, 1.0), (X_HYPER_MIX, 0.6), (X_REVERB, 1.0)], &["slow"]),
        make_exo("Night Pad", "Pad", &[(X_SUB, 1.0), (X_ATK, 0.6), (X_REL, 0.65), (X_SUS, 1.0), (X_CUTOFF, 0.42), (X_CHORUS, 1.0), (X_REVERB, 1.0)], &["slow"]),
        make_exo("PWM Cloud", "Pad", &[(X_SAW, 0.0), (X_PULSE, 1.0), (X_PW, 0.8), (X_DCO2, 1.0), (X_PULSE2, 1.0), (X_SAW2, 0.0), (X_ATK, 0.5), (X_REL, 0.6), (X_SUS, 1.0), (X_REVERB, 1.0)], &["pwm"]),
        make_exo("FM Mist", "Pad", &[(X_DCO2, 1.0), (X_CROSS12, 0.3), (X_ATK, 0.6), (X_REL, 0.65), (X_SUS, 1.0), (X_CUTOFF, 0.5), (X_REVERB, 1.0)], &["cross modulation"]),
        make_exo("Breath Pad", "Pad", &[(X_NOISE, 0.35), (X_ATK, 0.55), (X_REL, 0.65), (X_SUS, 1.0), (X_CUTOFF, 0.5), (X_RES, 0.4), (X_REVERB, 1.0)], &["noise"]),
        make_exo("Deep Bass", "Bass", &[(X_SUB, 1.0), (X_SUB_LEVEL, 1.0), (X_OCTAVE, 0.0), (X_CUTOFF, 0.38), (X_REL, 0.1)], &["sub"]),
        make_exo("Growl Bass", "Bass", &[(X_DCO2, 1.0), (X_CROSS12, 0.5), (X_OCTAVE, 0.0), (X_CUTOFF, 0.45), (X_SAT, 1.0), (X_SAT_AMOUNT, 0.4), (X_VOLUME, 0.4), (X_REL, 0.1)], &["cross modulation"]),
        make_exo("Reese", "Bass", &[(X_DCO2, 1.0), (X_DETUNE, 0.6), (X_OCTAVE, 0.0), (X_CUTOFF, 0.45), (X_SUS, 1.0), (X_REL, 0.1)], &["detuned"]),
        make_exo("Reso Bass", "Bass", &[(X_OCTAVE, 0.0), (X_CUTOFF, 0.3), (X_RES, 0.6), (X_ENV_AMOUNT, 0.55), (X_DEC, 0.4), (X_SUS, 0.0), (X_REL, 0.1)], &["resonant"]),
        make_exo("Hall Pluck", "Pluck", &[(X_DCO2, 1.0), (X_CUTOFF, 0.38), (X_ENV_AMOUNT, 0.6), (X_DEC, 0.3), (X_SUS, 0.0), (X_REVERB, 1.0)], &[]),
        make_exo("Echo Pluck", "Pluck", &[(X_CUTOFF, 0.4), (X_ENV_AMOUNT, 0.6), (X_DEC, 0.28), (X_SUS, 0.0), (X_DELAY, 1.0)], &[]),
        make_exo("Ring Keys", "Keys", &[(X_DCO2, 1.0), (X_AM, 0.6), (X_SEMI, 0.7), (X_DEC, 0.5), (X_SUS, 0.2), (X_REVERB, 1.0)], &["ring"]),
        make_exo("Soft Brass", "Keys", &[(X_DCO2, 1.0), (X_ATK, 0.22), (X_CUTOFF, 0.42), (X_ENV_AMOUNT, 0.5), (X_SUS, 0.7), (X_CHORUS, 0.4)], &["brass"]),
        make_exo("Arp Night", "Arp", &[(X_ARP, 1.0), (X_ARP_RANGE, 0.5), (X_ARP_RATE, 0.55), (X_CUTOFF, 0.5), (X_ENV_AMOUNT, 0.45), (X_DEC, 0.3), (X_SUS, 0.1), (X_DELAY, 1.0)], &["arpeggio"]),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}
fn exo_factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&exo_bank())
}

/// Registers Kepler's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Kepler, factory);
}

/// Registers Kepler Exo's bank with the platform registry.
pub fn register_exo() {
    super::register(InstrumentKind::KeplerExo, exo_factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 22);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Kepler, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert_eq!(table_of_state(channel.plugin_state.vec()).unwrap(), preset.params, "{}", preset.name);
            assert_eq!(channel.sample_path, "lynxdata:kepler/1");
        }
        let bank = exo_bank();
        assert_eq!(bank.len(), 20);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::KeplerExo, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert_eq!(exo_table_of_state(channel.plugin_state.vec()).unwrap(), preset.params, "{}", preset.name);
            assert_eq!(channel.sample_path, "lynxdata:keplerexo/1");
        }
    }

    #[test]
    fn the_wrappers_frame_their_stream() {
        let mut s = Bytes(Vec::new());
        s.i(0x1122_3344);
        s.i(0x5566_7788);
        let w = wrapped(&s.0);
        assert_eq!(&w[0..12], &[0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&w[12..], &s.0);

        let e = exo_wrapped(&s.0);
        assert_eq!(&e[0..16], &[1, 0, 0, 0, 1, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&e[16..24], &s.0);
        assert_eq!(e.len(), 16 + 8 + 68);
        assert!(e[24..].iter().all(|&x| x == 0));
    }

    #[test]
    fn the_name_field_is_nine_bytes_including_the_terminator() {
        let mut b = Bytes(Vec::new());
        b.name("Kepler-1");
        assert_eq!(&b.0[0..4], &9u32.to_le_bytes());
        assert_eq!(&b.0[4..], b"Kepler-1\0");

        // the C++ reads exactly nine bytes from the literal, so a longer name is cut
        let mut b = Bytes(Vec::new());
        b.name("Kepler-2 is long");
        assert_eq!(&b.0[4..], b"Kepler-2 ");
    }

    #[test]
    fn the_state_readers_need_the_whole_parameter_block() {
        for (at, count, read) in [
            (PANEL_AT, PANEL_COUNT, table_of_state as fn(&[u8]) -> Option<ParamTable>),
            (EXO_AT, EXO_COUNT, exo_table_of_state as fn(&[u8]) -> Option<ParamTable>),
        ] {
            assert!(read(&vec![0; at + 4 * count - 1]).is_none());
            let mut state = vec![0; at + 4 * count];
            state[at..at + 4].copy_from_slice(&1.5f32.to_le_bytes());
            let table = read(&state).unwrap();
            assert_eq!(table.len(), count);
            assert_eq!(table.get(0), Some(1.5));
            assert_eq!(table.get(count as i32 - 1), Some(0.0));
        }
    }

    #[test]
    fn plain_saw_is_the_default_panel_and_the_volume_trim_clamps() {
        let bank = bank();
        let plain = bank.iter().find(|p| p.name == "Plain Saw").unwrap();
        use Panel::*;
        assert_eq!(plain.params.get(ArpRate as i32), Some(0.5));
        assert_eq!(plain.params.get(PwAmount as i32), Some(0.4));
        assert_eq!(plain.params.get(SawOn as i32), Some(1.0));
        assert_eq!(plain.params.get(Cutoff as i32), Some(0.6));
        assert_eq!(plain.params.get(Attack as i32), Some(0.05));
        assert_eq!(plain.params.get(Octave as i32), Some(0.5));
        // trimDb("Kepler", "Plain Saw") = -1.5 dB
        let expected = 0.55 * 10f32.powf(-1.5 / 20.0);
        assert!((plain.params.get(Volume as i32).unwrap() - expected).abs() < 1e-5);

        // +7.2 dB would pass 1.0, so the clamp holds it there
        let chorus = bank.iter().find(|p| p.name == "Chorus Pluck").unwrap();
        assert_eq!(chorus.params.get(Volume as i32), Some(1.0));
    }

    #[test]
    fn exo_presets_start_from_the_make_exo_defaults() {
        let bank = exo_bank();
        let two = bank.iter().find(|p| p.name == "Two Saws").unwrap();
        assert_eq!(two.params.len(), EXO_COUNT);
        assert_eq!(two.params.get(0x6e), Some(0.0)); // delay off
        assert_eq!(two.params.get(0x25), Some(0.6)); // cutoff
        assert_eq!(two.params.get(0x26), Some(0.15)); // resonance
        assert_eq!(two.params.get(0x2c), Some(0.3)); // env amount
        assert_eq!(two.params.get(0x3d), Some(0.05)); // attack
        assert_eq!(two.params.get(0x48), Some(0.5)); // volume
        assert_eq!(two.params.get(0x0c), Some(1.0)); // its own values
        assert_eq!(two.params.get(0x0e), Some(0.45));
        let echo = bank.iter().find(|p| p.name == "Echo Pluck").unwrap();
        assert_eq!(echo.params.get(0x6e), Some(1.0)); // this one asks for the delay
    }

    #[test]
    fn an_existing_sample_path_is_kept() {
        for (preset, kind, path) in [
            (bank().remove(0), InstrumentKind::Kepler, "lynxdata:kepler/1"),
            (exo_bank().remove(0), InstrumentKind::KeplerExo, "lynxdata:keplerexo/1"),
        ] {
            let mut channel = ChannelDef { instrument: kind, sample_path: "custom.wav".to_owned(), ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert_eq!(channel.sample_path, "custom.wav");
            let mut channel = ChannelDef { instrument: kind, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert_eq!(channel.sample_path, path);
        }
    }

    #[test]
    fn the_registry_takes_the_banks() {
        register();
        register_exo();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Kepler));
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::KeplerExo));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Kepler, "Kepler").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Kepler);
    }
}
