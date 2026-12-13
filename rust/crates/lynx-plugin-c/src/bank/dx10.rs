//! Port of `src/core/Dx10Bank.cpp`: LYNX's own Fruity DX10 presets.
//!
//! Each preset gives the 22 knobs as positions 0..1 (raw = position x 65536; Coarse -3..3 is given as octaves). The
//! parameter table is the 21 positions followed by the octave.

use lynx_core::song::ChannelDef;

use super::{set_plugin_state, BankPreset, ParamTable};
use lynx_core::song::InstrumentKind;
use lynx_platform::lynx_banks;

/// The DX10 knobs in the plugin's order.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Dx {
    att: f32,
    dec: f32,
    rel: f32,
    m1coarse: f32,
    m1fine: f32,
    m1init: f32,
    m1time: f32,
    m1sus: f32,
    m1rel: f32,
    m1vel: f32,
    vib: f32,
    wave: f32,
    thru: f32,
    lfo: f32,
    m2coarse: f32,
    m2fine: f32,
    m2init: f32,
    m2time: f32,
    m2sus: f32,
    m2rel: f32,
    m2vel: f32,
    octave: i32,
}

impl Default for Dx {
    fn default() -> Self {
        Self {
            att: 0.0,
            dec: 0.65,
            rel: 0.45,
            m1coarse: 0.19,
            m1fine: 0.0,
            m1init: 0.4,
            m1time: 0.55,
            m1sus: 0.2,
            m1rel: 0.5,
            m1vel: 0.5,
            vib: 0.0,
            wave: 0.0,
            thru: 0.0,
            lfo: 0.4,
            m2coarse: 0.19,
            m2fine: 0.0,
            m2init: 0.0,
            m2time: 0.5,
            m2sus: 0.0,
            m2rel: 0.5,
            m2vel: 0.5,
            octave: 0,
        }
    }
}

impl Dx {
    fn knobs(&self) -> [f32; 21] {
        [
            self.att, self.dec, self.rel, self.m1coarse, self.m1fine, self.m1init, self.m1time, self.m1sus, self.m1rel,
            self.m1vel, self.vib, self.wave, self.thru, self.lfo, self.m2coarse, self.m2fine, self.m2init, self.m2time,
            self.m2sus, self.m2rel, self.m2vel,
        ]
    }

    fn table(&self) -> ParamTable {
        let mut t = ParamTable::new();
        for (i, v) in self.knobs().into_iter().enumerate() {
            t.set(i as i32, v);
        }
        t.set(21, self.octave as f32);
        t
    }

    fn state(&self) -> Vec<u8> {
        let v = self.knobs();
        let mut s = vec![0u8; 4 + 4 * 22];
        s[0..4].copy_from_slice(&1i32.to_le_bytes()); // version
        for (i, &value) in v.iter().enumerate() {
            let raw = (value.clamp(0.0, 1.0) * 65536.0).round() as i32;
            s[4 + 4 * i..4 + 4 * i + 4].copy_from_slice(&raw.to_le_bytes());
        }
        s[4 + 4 * 21..4 + 4 * 21 + 4].copy_from_slice(&self.octave.clamp(-3, 3).to_le_bytes());
        s
    }
}

/// The parameter table of a saved DX10 state (the inverse of `Dx::state`), for round-trip checks.
pub fn table_of_state(state: &[u8]) -> Option<ParamTable> {
    if state.len() < 4 + 4 * 22 {
        return None;
    }
    let mut t = ParamTable::new();
    for i in 0..21 {
        let raw = i32::from_le_bytes(state[4 + 4 * i..4 + 4 * i + 4].try_into().ok()?);
        t.set(i as i32, raw as f32 / 65536.0);
    }
    t.set(21, i32::from_le_bytes(state[4 + 4 * 21..4 + 4 * 21 + 4].try_into().ok()?) as f32);
    Some(t)
}

/// The coarse knob position that gives modulator ratio `n` (`floor(40.1*c^2) = n`, centred in its step).
fn coarse_for(n: i32) -> f32 {
    if n <= 0 {
        0.05
    } else {
        (((n as f64) + 0.5) / 40.1).sqrt() as f32
    }
}

// fine positions for the fixed fractions 1/3, 1/2, 2/3, 3/4
const THIRD: f32 = 0.57;
const HALF: f32 = 0.68;
const TWO_THIRDS: f32 = 0.79;
const THREE_QUARTERS: f32 = 0.9;

fn make(name: &str, category: &str, tags: &[&str], d: Dx) -> BankPreset {
    let state = d.state();
    // the table is what the engine plays: the knobs after the state's 16-bit quantization
    let params = table_of_state(&state).unwrap_or_else(|| d.table());
    BankPreset::new(
        name,
        category,
        tags.iter().map(|s| (*s).to_owned()).collect(),
        params,
        move |c: &mut ChannelDef| set_plugin_state(c, state.clone()),
    )
}

/// `lynx::banks::dx10Bank`.
pub fn bank() -> Vec<BankPreset> {
    let mut b = Vec::new();
    {
        let mut d = Dx::default();
        d.m1init = 0.3;
        d.m1sus = 0.15;
        b.push(make("Init FM", "Init", &["init", "fm"], d));
    }
    {
        let mut d = Dx::default(); // a bright tine on ratio 1 with a high, fast second modulator
        d.dec = 0.72;
        d.rel = 0.5;
        d.m1coarse = coarse_for(1);
        d.m1init = 0.5;
        d.m1time = 0.62;
        d.m1sus = 0.12;
        d.m1vel = 0.7;
        d.m2coarse = coarse_for(14);
        d.m2init = 0.22;
        d.m2time = 0.42;
        d.m2sus = 0.0;
        d.m2vel = 0.6;
        d.vib = 0.15;
        b.push(make("Tine E-Piano", "Keys", &["epiano", "fm", "classic"], d));
    }
    {
        let mut d = Dx::default();
        d.dec = 0.6;
        d.rel = 0.42;
        d.m1coarse = coarse_for(2);
        d.m1init = 0.45;
        d.m1time = 0.5;
        d.m1sus = 0.3;
        d.m1vel = 0.6;
        d.m2coarse = coarse_for(1);
        d.m2fine = 0.03;
        d.m2init = 0.2;
        d.m2time = 0.55;
        d.m2sus = 0.15;
        b.push(make("Soft Clav", "Keys", &["clav", "pluck"], d));
    }
    {
        let mut d = Dx::default(); // drawbar-ish: sustained, ratio 2 and 3 modulators
        d.att = 0.05;
        d.dec = 1.0;
        d.rel = 0.3;
        d.m1coarse = coarse_for(2);
        d.m1init = 0.18;
        d.m1time = 0.4;
        d.m1sus = 0.18;
        d.m1vel = 0.1;
        d.m2coarse = coarse_for(3);
        d.m2init = 0.12;
        d.m2time = 0.4;
        d.m2sus = 0.12;
        d.vib = 0.22;
        d.lfo = 0.55;
        b.push(make("FM Organ", "Keys", &["organ", "sustained"], d));
    }
    {
        let mut d = Dx::default();
        d.dec = 0.55;
        d.rel = 0.25;
        d.m1coarse = coarse_for(1);
        d.m1init = 0.62;
        d.m1time = 0.45;
        d.m1sus = 0.28;
        d.m1vel = 0.5;
        d.octave = -1;
        b.push(make("Punch FM Bass", "Bass", &["bass", "punchy"], d));
    }
    {
        let mut d = Dx::default();
        d.dec = 1.0;
        d.rel = 0.25;
        d.m1coarse = coarse_for(1);
        d.m1init = 0.42;
        d.m1time = 0.35;
        d.m1sus = 0.4;
        d.m1vel = 0.3;
        d.wave = 0.25;
        d.octave = -1;
        b.push(make("Solid Sub FM", "Bass", &["bass", "sustained"], d));
    }
    {
        let mut d = Dx::default();
        d.dec = 0.5;
        d.rel = 0.22;
        d.m1coarse = coarse_for(3);
        d.m1fine = 0.04;
        d.m1init = 0.55;
        d.m1time = 0.38;
        d.m1sus = 0.08;
        d.m1vel = 0.7;
        d.octave = -1;
        b.push(make("Slap Bass", "Bass", &["bass", "slap"], d));
    }
    {
        let mut d = Dx::default(); // inharmonic bell: ratio 3 1/2 and 7
        d.dec = 0.88;
        d.rel = 0.72;
        d.m1coarse = coarse_for(3);
        d.m1fine = HALF;
        d.m1init = 0.55;
        d.m1time = 0.78;
        d.m1sus = 0.08;
        d.m1vel = 0.5;
        d.m2coarse = coarse_for(7);
        d.m2init = 0.18;
        d.m2time = 0.6;
        d.m2sus = 0.0;
        b.push(make("Crystal Bell", "Pluck", &["bell", "metallic"], d));
    }
    {
        let mut d = Dx::default();
        d.dec = 0.45;
        d.rel = 0.35;
        d.m1coarse = coarse_for(4);
        d.m1init = 0.38;
        d.m1time = 0.35;
        d.m1sus = 0.0;
        d.m1vel = 0.6;
        d.m2coarse = coarse_for(1);
        d.m2init = 0.15;
        d.m2time = 0.3;
        b.push(make("Marimba", "Pluck", &["mallet", "wood"], d));
    }
    {
        let mut d = Dx::default();
        d.dec = 0.5;
        d.rel = 0.4;
        d.m1coarse = coarse_for(2);
        d.m1fine = THIRD;
        d.m1init = 0.35;
        d.m1time = 0.5;
        d.m1sus = 0.05;
        d.m1vel = 0.6;
        d.thru = 0.3;
        b.push(make("Glass Pluck", "Pluck", &["glass", "bright"], d));
    }
    {
        let mut d = Dx::default(); // brass: slow attack on the modulator index
        d.att = 0.32;
        d.dec = 1.0;
        d.rel = 0.38;
        d.m1coarse = coarse_for(1);
        d.m1init = 0.12;
        d.m1time = 0.42;
        d.m1sus = 0.45;
        d.m1vel = 0.45;
        d.vib = 0.2;
        d.lfo = 0.5;
        b.push(make("FM Brass", "Lead", &["brass", "sustained"], d));
    }
    {
        let mut d = Dx::default();
        d.dec = 1.0;
        d.rel = 0.4;
        d.m1coarse = coarse_for(1);
        d.m1fine = 0.05;
        d.m1init = 0.3;
        d.m1time = 0.4;
        d.m1sus = 0.35;
        d.m1vel = 0.4;
        d.wave = 0.35;
        d.vib = 0.3;
        d.lfo = 0.5;
        b.push(make("Reedy Lead", "Lead", &["lead", "vibrato"], d));
    }
    {
        let mut d = Dx::default();
        d.att = 0.55;
        d.dec = 1.0;
        d.rel = 0.7;
        d.m1coarse = coarse_for(1);
        d.m1fine = 0.06;
        d.m1init = 0.08;
        d.m1time = 0.75;
        d.m1sus = 0.25;
        d.m1vel = 0.2;
        d.m2coarse = coarse_for(2);
        d.m2fine = 0.05;
        d.m2init = 0.0;
        d.m2time = 0.8;
        d.m2sus = 0.12;
        d.vib = 0.12;
        d.lfo = 0.3;
        b.push(make("Warm FM Pad", "Pad", &["pad", "slow"], d));
    }
    {
        let mut d = Dx::default();
        d.att = 0.45;
        d.dec = 1.0;
        d.rel = 0.75;
        d.m1coarse = coarse_for(5);
        d.m1fine = TWO_THIRDS;
        d.m1init = 0.0;
        d.m1time = 0.85;
        d.m1sus = 0.3;
        d.m1vel = 0.1;
        d.thru = 0.25;
        b.push(make("Metal Haze", "Pad", &["pad", "metallic"], d));
    }
    {
        let mut d = Dx::default(); // FX: high, slowly falling index, vibrato
        d.dec = 0.8;
        d.rel = 0.6;
        d.m1coarse = coarse_for(11);
        d.m1fine = THREE_QUARTERS;
        d.m1init = 0.8;
        d.m1time = 0.85;
        d.m1sus = 0.0;
        d.m1vel = 0.3;
        d.vib = 0.6;
        d.lfo = 0.75;
        b.push(make("Laser Drop", "FX", &["fx", "metallic"], d));
    }
    b
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers DX10's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Dx10, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 15);
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Dx10, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let read = table_of_state(channel.plugin_state.vec()).unwrap();
            for (index, value) in preset.params.iter() {
                assert_eq!(read.get(index), Some(value), "{} param {index}", preset.name);
            }
        }
    }

    #[test]
    fn the_first_preset_is_init_and_names_are_unique() {
        let bank = bank();
        assert_eq!(bank[0].name, "Init FM");
        assert_eq!(bank[0].category, "Init");
        let mut names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), bank.len());
        assert!(bank.iter().all(|p| !p.tags.is_empty()));
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Dx10));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Dx10, "DX10").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Dx10);
        assert_eq!(default.name, "DX10");
        assert!(!default.plugin_state.is_empty());
    }
}
