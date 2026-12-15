//! Port of `src/core/PoiZoneBank.cpp`: LYNX's own PoiZone bank. PoiZone's state is `lynx-dsp-b`'s, so each preset is
//! built on its default state and written at the plugin's parameter offsets; the preset's table is the resulting
//! 156 parameter values and `apply` rebuilds the state from that table.

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_b::poi_zone;
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

struct Poi {
    s: Vec<u8>,
}

impl Poi {
    fn new() -> Self {
        Self { s: poi_zone::default_state() }
    }

    fn p(&mut self, index: i32, x: f32) {
        let at = poi_zone::param_offset(&self.s, index);
        if at >= 0 {
            let at = at as usize;
            self.s[at..at + 4].copy_from_slice(&x.to_le_bytes());
        }
    }

    /// -24 - trunc(x * -48) = n
    fn semis(n: i32) -> f32 {
        (n as f32 + 24.0 + 0.25) / 48.0
    }

    /// clamp(x^4 * (hi - lo) + lo) milliseconds
    fn ms(milliseconds: f32, lo: f32, hi: f32) -> f32 {
        ((milliseconds - lo) / (hi - lo)).clamp(0.0, 1.0).powf(0.25)
    }

    fn sel(i: i32, count: i32) -> f32 {
        i as f32 / (count - 1) as f32
    }

    fn osc_a(&mut self, pulse: bool, width: f32) {
        self.p(0, if pulse { 1.0 } else { 0.0 });
        self.p(1, width);
    }

    fn osc_b(&mut self, pulse: bool, semitones: i32, detune: f32, width: f32) {
        self.p(4, if pulse { 1.0 } else { 0.0 });
        self.p(5, width);
        self.p(6, Self::semis(semitones));
        self.p(7, detune);
    }

    /// 0 = osc A ... 1 = osc B
    fn balance(&mut self, x: f32) {
        self.p(8, x);
    }
    fn noise(&mut self, x: f32) {
        self.p(9, x);
    }
    fn sync(&mut self, on: bool) {
        self.p(2, if on { 1.0 } else { 0.0 });
    }
    fn ring(&mut self, on: bool) {
        self.p(3, if on { 1.0 } else { 0.0 });
    }

    /// Filter: 0 LP, 1 BP, 2 HP.
    fn filter(&mut self, mode: i32, cutoff: f32, resonance: f32, key_track: f32, vel_track: f32) {
        self.p(66, Self::sel(mode, 3));
        self.p(18, cutoff);
        self.p(19, resonance);
        self.p(20, key_track);
        self.p(21, vel_track);
    }

    /// Modulation envelope: destination 0 cutoff, 1 Frq A, 2 Frq AB, 3 PW A, 4 PW AB; amount -1..1; times in ms.
    fn mod_env(&mut self, destination: i32, amount: f32, attack: f32, decay: f32, sustain: f32, release: f32) {
        self.p(65, Self::sel(destination, 5));
        self.p(10, (amount + 1.0) * 0.5);
        self.p(11, Self::ms(attack, 5.0, 50000.0));
        self.p(12, Self::ms(decay, 5.0, 50000.0));
        self.p(13, sustain);
        self.p(14, Self::ms(release, 5.0, 50000.0));
    }

    fn amp(&mut self, attack: f32, decay: f32, sustain: f32, release: f32) {
        self.p(22, Self::ms(attack, 1.0, 5000.0));
        self.p(23, Self::ms(decay, 5.0, 20000.0));
        self.p(24, sustain.sqrt());
        self.p(25, Self::ms(release, 15.0, 10000.0));
    }

    /// LFO: destination 0 cutoff, 1 Frq A, 2 Frq AB, 3 PW A, 4 PW AB, 5 pan; shape 0 saw, 1 pulse, 2 tri, 3 sine,
    /// 4 random.
    fn lfo(&mut self, destination: i32, shape: i32, amount: f32, hz: f32, sync: i32, retrigger: bool) {
        self.p(67, Self::sel(destination, 6));
        self.p(68, Self::sel(shape, 5));
        self.p(26, (amount + 1.0) * 0.5);
        self.p(28, (hz / 30.0).clamp(0.0, 1.0).powf(0.2));
        self.p(80, sync as f32);
        self.p(27, if retrigger { 1.0 } else { 0.0 });
    }

    /// Index 0..6 -> 1, 2, 3, 4, 8, 12, 16 voices.
    fn unison(&mut self, index: i32, detune: f32, pan: f32) {
        self.p(75, index as f32);
        self.p(29, detune);
        self.p(30, pan);
    }

    fn mono(&mut self, glide_seconds: f32, held: bool) {
        self.p(44, 1.0);
        self.p(46, (glide_seconds / 2.0).clamp(0.0, 1.0).cbrt());
        self.p(72, if held { 1.0 } else { 0.0 });
    }

    fn octaver(&mut self) {
        self.p(45, 1.0);
    }
    fn gain(&mut self, x: f32) {
        self.p(15, x);
    }
    #[allow(dead_code)] // no preset uses it yet; the C++ helper has it
    fn transpose(&mut self, semitones: i32) {
        self.p(17, Self::semis(semitones));
    }

    fn delay(&mut self, time_l: f32, time_r: f32, feedback: f32, wet: f32, hi_cut: f32) {
        self.p(31, 1.0);
        self.p(32, time_l);
        self.p(33, time_r);
        self.p(34, feedback);
        self.p(38, wet);
        self.p(37, hi_cut);
    }

    fn chorus(&mut self, rate: f32, depth: f32, wet: f32) {
        self.p(39, 1.0);
        self.p(40, rate);
        self.p(41, depth);
        self.p(42, wet);
    }

    /// Arpeggiator: mode 1 up, 2 down, 3 up-down, 4 random; range 1..4 octaves; speed index 0..6 -> 0.5, 1, 2, 3, 4,
    /// 8, 16.
    fn arp(&mut self, mode: i32, range: i32, speed: i32) {
        self.p(69, Self::sel(mode, 5));
        self.p(70, Self::sel(range - 1, 4));
        self.p(77, speed as f32);
    }

    /// Gate: 16 steps (1 = open), speed index, mix, smooth.
    fn gate(&mut self, steps: &str, speed: i32, mix: f32, smooth: f32) {
        let steps = steps.as_bytes();
        for i in 0..16 {
            self.p(49 + i, if steps[i as usize] == b'x' { 1.0 } else { 0.0 });
        }
        self.p(79, speed as f32);
        self.p(47, mix);
        self.p(48, smooth);
    }
}

fn make(name: &str, category: &str, tags: &[&str], recipe: fn(&mut Poi)) -> BankPreset {
    let mut t = Poi::new();
    recipe(&mut t);
    let params: ParamTable = (0..poi_zone::PARAM_COUNT as i32)
        .filter_map(|i| {
            let at = poi_zone::param_offset(&t.s, i);
            (at >= 0).then(|| {
                let at = at as usize;
                (i, f32::from_le_bytes(t.s[at..at + 4].try_into().unwrap()))
            })
        })
        .collect();
    let table = params.clone();
    BankPreset::new(
        name,
        category,
        tags.iter().map(|s| (*s).to_owned()).collect(),
        params,
        move |c: &mut ChannelDef| {
            let mut state = poi_zone::default_state();
            for (index, value) in table.iter() {
                let at = poi_zone::param_offset(&state, index);
                if at >= 0 {
                    let at = at as usize;
                    state[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
            set_plugin_state(c, state);
        },
    )
}

/// `lynx::banks::poizoneBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![
        make("Init", "Init", &["init", "saw"], |_| {}),
        // --- bass
        make("Acid Line", "Bass", &["acid", "303", "resonant"], |t| {
            t.mono(0.06, false);
            t.osc_a(false, 1.0);
            t.filter(0, 0.25, 0.75, 0.3, 0.0);
            t.mod_env(0, 0.55, 5.0, 220.0, 0.0, 120.0);
            t.amp(1.0, 400.0, 0.7, 40.0);
            t.gain(0.62);
        }),
        make("Fat Saw Bass", "Bass", &["unison", "saw"], |t| {
            t.mono(0.03, false);
            t.osc_a(false, 1.0);
            t.osc_b(false, -12, 0.08, 1.0);
            t.balance(0.45);
            t.unison(1, 0.12, 0.3);
            t.filter(0, 0.45, 0.2, 0.5, 0.0);
            t.mod_env(0, 0.3, 5.0, 300.0, 0.2, 100.0);
            t.amp(1.0, 500.0, 1.0, 50.0);
            t.gain(0.58);
        }),
        make("Square Sub", "Bass", &["sub", "square"], |t| {
            t.mono(0.02, false);
            t.osc_a(true, 0.5);
            t.osc_b(false, -12, 0.0, 1.0);
            t.balance(0.3);
            t.filter(0, 0.3, 0.05, 0.4, 0.0);
            t.amp(2.0, 400.0, 1.0, 60.0);
            t.gain(0.6);
        }),
        make("Sync Bass", "Bass", &["sync", "aggressive"], |t| {
            t.mono(0.04, false);
            t.osc_a(false, 1.0);
            t.osc_b(false, 7, 0.0, 1.0);
            t.sync(true);
            t.balance(0.6);
            t.mod_env(2, 0.45, 5.0, 250.0, 0.1, 80.0);
            t.filter(0, 0.6, 0.25, 0.5, 0.0);
            t.amp(1.0, 600.0, 0.9, 50.0);
            t.gain(0.55);
        }),
        make("Pluck Bass", "Bass", &["pluck", "short"], |t| {
            t.osc_a(true, 0.7);
            t.osc_b(false, 0, 0.1, 1.0);
            t.balance(0.5);
            t.filter(0, 0.2, 0.4, 0.4, 0.0);
            t.mod_env(0, 0.5, 5.0, 160.0, 0.0, 80.0);
            t.amp(1.0, 300.0, 0.0, 80.0);
            t.gain(0.887);
        }),
        // --- lead
        make("Poison Lead", "Lead", &["saw", "classic"], |t| {
            t.mono(0.08, false);
            t.osc_a(false, 1.0);
            t.osc_b(false, 0, 0.12, 1.0);
            t.balance(0.5);
            t.filter(0, 0.65, 0.3, 0.5, 0.0);
            t.mod_env(0, 0.25, 10.0, 400.0, 0.4, 200.0);
            t.lfo(1, 3, 0.04, 5.5, 0, false);
            t.amp(3.0, 800.0, 1.0, 150.0);
            t.delay(0.43, 0.43, 0.35, 0.22, 0.6);
            t.gain(0.55);
        }),
        make("Square Lead", "Lead", &["square", "pwm"], |t| {
            t.mono(0.05, false);
            t.osc_a(true, 0.5);
            t.osc_b(true, 12, 0.05, 0.35);
            t.balance(0.35);
            t.lfo(4, 2, 0.35, 2.0, 0, false);
            t.filter(0, 0.7, 0.15, 0.5, 0.0);
            t.amp(3.0, 600.0, 1.0, 120.0);
            t.chorus(0.3, 0.4, 0.25);
            t.gain(0.55);
        }),
        make("Supersaw", "Lead", &["unison", "trance"], |t| {
            t.osc_a(false, 1.0);
            t.osc_b(false, 0, 0.1, 1.0);
            t.balance(0.5);
            t.unison(4, 0.35, 0.9);
            t.filter(0, 0.8, 0.1, 0.5, 0.0);
            t.amp(5.0, 800.0, 1.0, 300.0);
            t.delay(0.43, 0.43, 0.3, 0.2, 0.6);
            t.chorus(0.25, 0.4, 0.3);
            t.gain(0.307);
        }),
        make("Sync Scream", "Lead", &["sync", "sweep"], |t| {
            t.mono(0.06, false);
            t.osc_a(false, 1.0);
            t.osc_b(false, 12, 0.0, 1.0);
            t.sync(true);
            t.balance(0.7);
            t.lfo(2, 2, 0.3, 0.8, 0, false);
            t.filter(0, 0.75, 0.2, 0.5, 0.0);
            t.amp(3.0, 600.0, 1.0, 150.0);
            t.gain(0.5);
        }),
        make("Octave Lead", "Lead", &["octaver", "unison"], |t| {
            t.mono(0.07, false);
            t.osc_a(true, 0.6);
            t.balance(0.0);
            t.unison(1, 0.06, 0.5);
            t.octaver();
            t.filter(0, 0.6, 0.2, 0.5, 0.0);
            t.amp(3.0, 600.0, 1.0, 150.0);
            t.delay(0.29, 0.43, 0.3, 0.2, 0.6);
            t.gain(0.55);
        }),
        // --- pad
        make("Soft Pad", "Pad", &["warm", "slow"], |t| {
            t.osc_a(false, 1.0);
            t.osc_b(false, 0, 0.15, 1.0);
            t.balance(0.5);
            t.unison(2, 0.2, 0.8);
            t.filter(0, 0.4, 0.1, 0.5, 0.0);
            t.mod_env(0, 0.2, 1200.0, 2000.0, 0.5, 1500.0);
            t.amp(900.0, 2000.0, 1.0, 1800.0);
            t.chorus(0.2, 0.5, 0.4);
            t.gain(0.327);
        }),
        make("PWM Strings", "Pad", &["pwm", "strings"], |t| {
            t.osc_a(true, 0.55);
            t.osc_b(true, 0, 0.1, 0.45);
            t.balance(0.5);
            t.lfo(4, 2, 0.3, 0.7, 0, false);
            t.filter(0, 0.55, 0.05, 0.5, 0.0);
            t.amp(500.0, 1000.0, 1.0, 900.0);
            t.chorus(0.25, 0.5, 0.4);
            t.gain(0.387);
        }),
        make("Sweep Pad", "Pad", &["sweep", "lfo"], |t| {
            t.osc_a(false, 1.0);
            t.osc_b(false, 7, 0.1, 1.0);
            t.balance(0.45);
            t.unison(1, 0.15, 0.7);
            t.filter(0, 0.35, 0.45, 0.5, 0.0);
            t.lfo(0, 2, 0.4, 0.15, 0, false);
            t.amp(1200.0, 2000.0, 1.0, 2000.0);
            t.delay(0.57, 0.71, 0.4, 0.25, 0.6);
            t.gain(0.5);
        }),
        make("Noise Wind", "Pad", &["noise", "atmosphere"], |t| {
            t.noise(0.9);
            t.balance(0.5);
            t.filter(1, 0.45, 0.6, 0.0, 0.0);
            t.lfo(0, 4, 0.35, 0.4, 0, false);
            t.amp(1500.0, 2000.0, 1.0, 2500.0);
            t.chorus(0.2, 0.6, 0.4);
            t.gain(0.55);
        }),
        // --- pluck
        make("Poly Pluck", "Pluck", &["short", "bright"], |t| {
            t.osc_a(false, 1.0);
            t.osc_b(false, 12, 0.08, 1.0);
            t.balance(0.4);
            t.filter(0, 0.3, 0.3, 0.5, 0.0);
            t.mod_env(0, 0.5, 5.0, 200.0, 0.0, 150.0);
            t.amp(1.0, 450.0, 0.0, 200.0);
            t.delay(0.43, 0.57, 0.35, 0.22, 0.6);
            t.gain(0.58);
        }),
        make("Arp Pluck", "Pluck", &["arpeggio", "trance"], |t| {
            t.osc_a(false, 1.0);
            t.osc_b(true, 0, 0.08, 0.5);
            t.balance(0.5);
            t.filter(0, 0.35, 0.35, 0.5, 0.0);
            t.mod_env(0, 0.4, 5.0, 150.0, 0.0, 100.0);
            t.amp(1.0, 250.0, 0.0, 120.0);
            t.arp(3, 2, 3);
            t.delay(0.43, 0.43, 0.4, 0.25, 0.6);
            t.gain(0.58);
        }),
        make("Gated Chords", "Pluck", &["gate", "trance"], |t| {
            t.osc_a(false, 1.0);
            t.osc_b(false, 0, 0.12, 1.0);
            t.balance(0.5);
            t.unison(2, 0.2, 0.8);
            t.filter(0, 0.55, 0.15, 0.5, 0.0);
            t.amp(5.0, 800.0, 1.0, 200.0);
            t.gate("x.xx.x.xx.xx.x.x", 3, 1.0, 0.15);
            t.gain(0.52);
        }),
        // --- keys
        make("Funk Key", "Keys", &["clav", "funk"], |t| {
            t.osc_a(true, 0.3);
            t.osc_b(true, 12, 0.03, 0.6);
            t.balance(0.4);
            t.filter(0, 0.35, 0.25, 0.5, 0.5);
            t.mod_env(0, 0.45, 5.0, 180.0, 0.1, 60.0);
            t.amp(1.0, 400.0, 0.3, 60.0);
            t.gain(0.6);
        }),
        make("Ring Bell", "Keys", &["ring", "bell"], |t| {
            t.osc_a(false, 1.0);
            t.osc_b(false, 19, 0.0, 1.0);
            t.ring(true);
            t.balance(0.5);
            t.filter(0, 0.75, 0.1, 0.5, 0.0);
            t.amp(1.0, 1500.0, 0.0, 900.0);
            t.delay(0.43, 0.57, 0.3, 0.2, 0.6);
            t.gain(0.6);
        }),
        make("Soft Keys", "Keys", &["mellow"], |t| {
            t.osc_a(true, 0.5);
            t.balance(0.0);
            t.filter(0, 0.3, 0.05, 0.6, 0.6);
            t.mod_env(0, 0.25, 5.0, 600.0, 0.2, 300.0);
            t.amp(2.0, 1200.0, 0.4, 400.0);
            t.chorus(0.25, 0.4, 0.3);
            t.gain(0.457);
        }),
        // --- fx
        make("Sci-Fi Siren", "FX", &["siren", "lfo"], |t| {
            t.mono(0.0, false);
            t.osc_a(true, 0.5);
            t.lfo(2, 2, 0.6, 1.5, 0, false);
            t.filter(0, 0.7, 0.2, 0.5, 0.0);
            t.amp(50.0, 1000.0, 1.0, 600.0);
            t.delay(0.43, 0.57, 0.5, 0.3, 0.6);
            t.gain(0.5);
        }),
        make("Noise Riser", "FX", &["riser", "noise", "sweep"], |t| {
            t.noise(1.0);
            t.filter(0, 0.1, 0.5, 0.0, 0.0);
            t.mod_env(0, 0.85, 4000.0, 1000.0, 1.0, 500.0);
            t.amp(3000.0, 1000.0, 1.0, 600.0);
            t.gain(0.55);
        }),
        make("Zap", "FX", &["zap", "laser"], |t| {
            t.osc_a(true, 0.5);
            t.mod_env(1, -0.9, 5.0, 120.0, 0.0, 60.0);
            t.amp(1.0, 200.0, 0.0, 80.0);
            t.delay(0.29, 0.43, 0.45, 0.3, 0.6);
            t.gain(0.55);
        }),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers PoiZone's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Poizone, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_back(channel: &ChannelDef) -> ParamTable {
        (0..poi_zone::PARAM_COUNT as i32)
            .filter_map(|i| {
                let at = poi_zone::param_offset(channel.plugin_state.vec(), i);
                (at >= 0).then(|| {
                    let at = at as usize;
                    let s = channel.plugin_state.vec();
                    (i, f32::from_le_bytes(s[at..at + 4].try_into().unwrap()))
                })
            })
            .collect()
    }

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 24);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Poizone, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert!(poi_zone::state_usable(channel.plugin_state.vec()), "{}", preset.name);
            assert_eq!(read_back(&channel), preset.params, "{}", preset.name);
            assert_eq!(preset.params.len(), poi_zone::PARAM_COUNT);
        }
    }

    #[test]
    fn a_known_preset_has_its_values() {
        let bank = bank();
        let acid = bank.iter().find(|p| p.name == "Acid Line").unwrap();
        let mut channel = ChannelDef { instrument: InstrumentKind::Poizone, ..ChannelDef::default() };
        acid.apply(&mut channel);
        let table = read_back(&channel);
        assert_eq!(table.get(44), Some(1.0)); // mono
        assert_eq!(table.get(15), Some(0.62)); // gain
        assert!((table.get(18).unwrap() - 0.25).abs() < 1e-6); // cutoff
    }

    fn value(t: &Poi, index: i32) -> f32 {
        let at = poi_zone::param_offset(&t.s, index) as usize;
        f32::from_le_bytes(t.s[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn p_ignores_parameter_indices_outside_the_state() {
        let mut t = Poi::new();
        let before = t.s.clone();
        t.p(-1, 1.0);
        t.p(poi_zone::PARAM_COUNT as i32, 2.0);
        assert_eq!(t.s, before);
        t.p(0, 0.5);
        assert_eq!(value(&t, 0), 0.5);
    }

    #[test]
    fn the_value_laws_clamp_and_normalise() {
        // ms: clamp(x, lo, hi) then the fourth root
        assert_eq!(Poi::ms(5.0, 5.0, 50000.0), 0.0);
        assert_eq!(Poi::ms(50000.0, 5.0, 50000.0), 1.0);
        assert_eq!(Poi::ms(0.0, 5.0, 50000.0), 0.0);
        assert_eq!(Poi::ms(60000.0, 5.0, 50000.0), 1.0);
        let mid = ((1000.0f32 - 5.0) / (50000.0 - 5.0)).powf(0.25);
        assert!((Poi::ms(1000.0, 5.0, 50000.0) - mid).abs() < 1e-6);
        // sel: the ends of the range are 0 and 1
        assert_eq!(Poi::sel(0, 3), 0.0);
        assert_eq!(Poi::sel(2, 3), 1.0);
        assert_eq!(Poi::sel(1, 6), 0.2);
        // semis: -24 - trunc(x * -48) = n
        for n in [-24, -12, 0, 7, 24] {
            let x = Poi::semis(n);
            assert_eq!(-24 - (x * -48.0).trunc() as i32, n, "semis({n})");
        }
    }

    #[test]
    fn init_is_the_default_state() {
        let default = poi_zone::default_state();
        let expected: ParamTable = (0..poi_zone::PARAM_COUNT as i32)
            .filter_map(|i| {
                let at = poi_zone::param_offset(&default, i);
                (at >= 0).then(|| {
                    let at = at as usize;
                    (i, f32::from_le_bytes(default[at..at + 4].try_into().unwrap()))
                })
            })
            .collect();
        let init = bank().into_iter().find(|p| p.name == "Init").unwrap();
        assert_eq!(init.params, expected);
        let mut channel = ChannelDef { instrument: InstrumentKind::Poizone, ..ChannelDef::default() };
        init.apply(&mut channel);
        assert_eq!(channel.plugin_state.vec(), default.as_slice());
    }

    #[test]
    fn the_gate_helper_writes_sixteen_steps() {
        let steps = "x.xx.x.xx.xx.x.x";
        let mut t = Poi::new();
        t.gate(steps, 3, 0.8, 0.2);
        for (i, step) in steps.as_bytes().iter().enumerate() {
            assert_eq!(value(&t, 49 + i as i32), if *step == b'x' { 1.0 } else { 0.0 }, "step {i}");
        }
        assert_eq!(value(&t, 79), 3.0);
        assert_eq!(value(&t, 47), 0.8);
        assert_eq!(value(&t, 48), 0.2);
    }

    #[test]
    fn mono_clamps_glide_and_keeps_the_held_flag() {
        let mut t = Poi::new();
        t.mono(10.0, true);
        assert_eq!(value(&t, 44), 1.0);
        assert_eq!(value(&t, 46), 1.0); // glide / 2 clamped to 1, cube root
        assert_eq!(value(&t, 72), 1.0);
        let mut t = Poi::new();
        t.mono(0.0, false);
        assert_eq!(value(&t, 46), 0.0);
        assert_eq!(value(&t, 72), 0.0);
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Poizone));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Poizone, "PoiZone").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Poizone);
        assert!(poi_zone::state_usable(default.plugin_state.vec()));
    }
}
