//! The Sampler's automatable knobs. Port of `namespace samplerparam` in `Song.cpp`.

use super::channel::SamplerSettings;

pub const ATTACK: i32 = 0;
pub const DECAY: i32 = 1;
pub const SUSTAIN: i32 = 2;
pub const RELEASE: i32 = 3;
pub const CUTOFF: i32 = 4;
pub const RESONANCE: i32 = 5;
pub const START: i32 = 6;
pub const END: i32 = 7;
pub const COUNT: i32 = 8;

struct Range {
    name: &'static str,
    lo: f32,
    hi: f32,
    mid: f32, // < 0: linear (else the knob's skew from its mid point)
}

const RANGES: [Range; COUNT as usize] = [
    Range { name: "Attack", lo: 0.0, hi: 2.0, mid: 0.2 },
    Range { name: "Decay", lo: 0.0, hi: 10.0, mid: 0.5 },
    Range { name: "Sustain", lo: 0.0, hi: 1.0, mid: -1.0 },
    Range { name: "Release", lo: 0.0, hi: 4.0, mid: 0.4 },
    Range { name: "Cutoff", lo: 20.0, hi: 20000.0, mid: 1000.0 },
    Range { name: "Resonance", lo: 0.0, hi: 1.0, mid: -1.0 },
    Range { name: "Start", lo: 0.0, hi: 1.0, mid: -1.0 },
    Range { name: "End", lo: 0.0, hi: 1.0, mid: -1.0 },
];

fn skew_of(r: &Range) -> f64 {
    if r.mid < 0.0 {
        1.0
    } else {
        (0.5f64).ln() / (((r.mid - r.lo) / (r.hi - r.lo)) as f64).ln()
    }
}

pub fn name(param: i32) -> &'static str {
    if param >= 0 && param < COUNT {
        RANGES[param as usize].name
    } else {
        ""
    }
}

pub fn to_value(param: i32, natural: f32) -> f32 {
    if param < 0 || param >= COUNT {
        return 0.0;
    }
    let r = &RANGES[param as usize];
    let p = (((natural - r.lo) / (r.hi - r.lo)) as f64).clamp(0.0, 1.0);
    p.powf(skew_of(r)) as f32
}

pub fn to_natural(param: i32, value: f32) -> f32 {
    if param < 0 || param >= COUNT {
        return 0.0;
    }
    let r = &RANGES[param as usize];
    let v = (value as f64).clamp(0.0, 1.0);
    let p = if v <= 0.0 { 0.0 } else { (v.ln() / skew_of(r)).exp() };
    (r.lo as f64 + (r.hi - r.lo) as f64 * p) as f32
}

pub fn get(s: &SamplerSettings, param: i32) -> f32 {
    match param {
        ATTACK => to_value(param, s.attack),
        DECAY => to_value(param, s.decay),
        SUSTAIN => to_value(param, s.sustain),
        RELEASE => to_value(param, s.release),
        CUTOFF => to_value(param, s.cutoff),
        RESONANCE => to_value(param, s.resonance),
        START => to_value(param, s.region_start),
        END => to_value(param, s.region_end),
        _ => 0.0,
    }
}

pub fn set(s: &mut SamplerSettings, param: i32, value: f32) {
    let x = to_natural(param, value);
    match param {
        ATTACK => s.attack = x,
        DECAY => s.decay = x,
        SUSTAIN => s.sustain = x,
        RELEASE => s.release = x,
        CUTOFF => s.cutoff = x,
        RESONANCE => s.resonance = x,
        START => s.region_start = x,
        END => s.region_end = x,
        _ => return,
    }
    // like editing the knob by hand: the envelope / filter replace FL's imported voice
    if param <= RELEASE {
        s.fl_volume_envelope.clear();
        s.flm_pad.clear();
    }
    if param <= RESONANCE {
        s.fl_channel.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knobs_round_trip_and_clear_the_fl_voice() {
        let mut s = SamplerSettings::default();
        for param in 0..COUNT {
            assert!(!name(param).is_empty());
            let natural = to_natural(param, 0.7);
            let v = to_value(param, natural);
            assert!((v - 0.7).abs() < 1e-5, "param {param}: {v}");
            set(&mut s, param, 0.7);
            assert!((get(&s, param) - 0.7).abs() < 1e-5);
        }
        let mut s = SamplerSettings { fl_volume_envelope: vec![1], flm_pad: vec![1.0], fl_channel: vec![1], ..Default::default() };
        set(&mut s, CUTOFF, 0.5);
        assert!(!s.fl_volume_envelope.is_empty() && !s.flm_pad.is_empty());
        assert!(s.fl_channel.is_empty());
        set(&mut s, ATTACK, 0.5);
        assert!(s.fl_volume_envelope.is_empty() && s.flm_pad.is_empty());
        assert_eq!(get(&s, 99), 0.0);
        assert_eq!(to_value(99, 1.0), 0.0);
        assert_eq!(to_natural(99, 1.0), 0.0);
    }
}
