//! LYNX Synth's knobs as automation targets. Port of `core/SynthParams.h`.
//!
//! A synth channel's `AutomationTarget { channelParam, channel, 0, base + k }` with k one of
//! these. Values 0…1 follow the knobs' own travel (ranges and skews), so a clip at 50 % is the
//! knob at mid travel.

use super::channel::SynthSettings;

pub const BASE: i32 = 0x2800;
pub const OSC_FIELDS: i32 = 5;

// the oscillators' knobs (osc o: o * OSC_FIELDS + field)
pub const OCTAVE: i32 = 0;
pub const SEMITONES: i32 = 1;
pub const DETUNE: i32 = 2;
pub const PAN: i32 = 3;
pub const LEVEL: i32 = 4;

// then the page's other knobs
pub const ATTACK: i32 = 3 * OSC_FIELDS;
pub const DECAY: i32 = ATTACK + 1;
pub const SUSTAIN: i32 = ATTACK + 2;
pub const RELEASE: i32 = ATTACK + 3;
pub const CUTOFF: i32 = ATTACK + 4;
pub const RESONANCE: i32 = ATTACK + 5;
pub const PORTA: i32 = ATTACK + 6;
pub const FM: i32 = ATTACK + 7;
pub const FM_DECAY: i32 = ATTACK + 8;
pub const KEY_TRACK: i32 = ATTACK + 9;
pub const SWEEP: i32 = ATTACK + 10;
pub const SWEEP_TIME: i32 = ATTACK + 11;
pub const BAND_LOW: i32 = ATTACK + 12;
pub const BAND_MID: i32 = ATTACK + 13;
pub const BAND_HIGH: i32 = ATTACK + 14;
pub const COUNT: i32 = 30;

pub fn valid(param: i32) -> bool {
    param >= BASE && param < BASE + COUNT
}
pub fn target(k: i32) -> i32 {
    BASE + k
}
pub fn index_of(param: i32) -> i32 {
    param - BASE
}
pub fn osc_param(osc: i32, field: i32) -> i32 {
    osc * OSC_FIELDS + field
}

pub struct Range {
    pub name: &'static str,
    pub lo: f32,
    pub hi: f32,
    pub mid: f32, // < 0: linear (else the knob's skew from its mid point)
    pub step: f32, // > 0: the knob's interval
}

static OSC_RANGES: [Range; OSC_FIELDS as usize] = [
    Range { name: "Octave", lo: -3.0, hi: 3.0, mid: -1.0, step: 1.0 },
    Range { name: "Semitone", lo: -11.0, hi: 11.0, mid: -1.0, step: 1.0 },
    Range { name: "Fine", lo: -100.0, hi: 100.0, mid: -1.0, step: 0.0 },
    Range { name: "Pan", lo: -1.0, hi: 1.0, mid: -1.0, step: 0.0 },
    Range { name: "Level", lo: 0.0, hi: 4.0, mid: 1.0, step: 0.0 },
];

static OTHERS: [Range; (COUNT - ATTACK) as usize] = [
    Range { name: "Attack", lo: 0.0, hi: 5.0, mid: 0.5, step: 0.0 },
    Range { name: "Decay", lo: 0.0, hi: 5.0, mid: 0.5, step: 0.0 },
    Range { name: "Sustain", lo: 0.0, hi: 1.0, mid: -1.0, step: 0.0 },
    Range { name: "Release", lo: 0.0, hi: 5.0, mid: 0.5, step: 0.0 },
    Range { name: "Cutoff", lo: 20.0, hi: 20000.0, mid: 1000.0, step: 0.0 },
    Range { name: "Resonance", lo: 0.0, hi: 1.0, mid: -1.0, step: 0.0 },
    Range { name: "Porta time", lo: 0.0, hi: 2.0, mid: 0.25, step: 0.0 },
    Range { name: "FM", lo: 0.0, hi: 8.0, mid: 1.0, step: 0.0 },
    Range { name: "FM decay", lo: 0.0, hi: 5.0, mid: 0.5, step: 0.0 },
    Range { name: "Keytrack", lo: -1.0, hi: 2.0, mid: -1.0, step: 0.0 },
    Range { name: "Sweep", lo: 0.0, hi: 100.0, mid: 2.0, step: 0.0 },
    Range { name: "Sweep time", lo: 0.001, hi: 2.0, mid: 0.1, step: 0.0 },
    Range { name: "Low", lo: 0.0, hi: 2.0, mid: -1.0, step: 0.0 },
    Range { name: "Mid", lo: 0.0, hi: 2.0, mid: -1.0, step: 0.0 },
    Range { name: "High", lo: 0.0, hi: 2.0, mid: -1.0, step: 0.0 },
];

static NONE: Range = Range { name: "", lo: 0.0, hi: 1.0, mid: -1.0, step: 0.0 };

pub fn range_of(k: i32) -> &'static Range {
    if k < 0 || k >= COUNT {
        return &NONE;
    }
    if k < ATTACK {
        &OSC_RANGES[(k % OSC_FIELDS) as usize]
    } else {
        &OTHERS[(k - ATTACK) as usize]
    }
}

// 1-based oscillator of an oscillator knob, 0 for the others
pub fn osc_of(k: i32) -> i32 {
    if k >= 0 && k < ATTACK { k / OSC_FIELDS + 1 } else { 0 }
}

pub fn skew_of(r: &Range) -> f64 {
    if r.mid < 0.0 {
        1.0
    } else {
        (0.5f64).ln() / (((r.mid - r.lo) / (r.hi - r.lo)) as f64).ln()
    }
}

// natural value -> 0…1 of the knob's travel
pub fn to_value(k: i32, natural: f32) -> f32 {
    let r = range_of(k);
    let p = (((natural - r.lo) / (r.hi - r.lo)) as f64).clamp(0.0, 1.0);
    p.powf(skew_of(r)) as f32
}

// 0…1 of the knob's travel -> natural value, on the knob's interval
pub fn to_natural(k: i32, value: f32) -> f32 {
    let r = range_of(k);
    let v = (value as f64).clamp(0.0, 1.0);
    let p = if v <= 0.0 { 0.0 } else { (v.ln() / skew_of(r)).exp() };
    let mut x = r.lo as f64 + (r.hi - r.lo) as f64 * p;
    if r.step > 0.0 {
        x = r.lo as f64 + ((x - r.lo as f64) / r.step as f64).round() * r.step as f64;
    }
    (x.clamp(r.lo as f64, r.hi as f64)) as f32
}

pub fn natural(s: &SynthSettings, k: i32) -> f32 {
    if k >= 0 && k < ATTACK {
        let o = &s.osc[(k / OSC_FIELDS) as usize];
        return match k % OSC_FIELDS {
            OCTAVE => o.octave as f32,
            SEMITONES => o.semitones as f32,
            DETUNE => o.detune,
            PAN => o.pan,
            _ => o.level,
        };
    }
    match k {
        ATTACK => s.attack,
        DECAY => s.decay,
        SUSTAIN => s.sustain,
        RELEASE => s.release,
        CUTOFF => s.cutoff,
        RESONANCE => s.resonance,
        PORTA => s.porta_beats,
        FM => s.fm,
        FM_DECAY => s.fm_decay,
        KEY_TRACK => s.key_track,
        SWEEP => s.sweep,
        SWEEP_TIME => s.sweep_time,
        BAND_LOW => s.band_gain[0],
        BAND_MID => s.band_gain[1],
        BAND_HIGH => s.band_gain[2],
        _ => 0.0,
    }
}

// writes a natural value as the page's knob does
pub fn set_natural(s: &mut SynthSettings, k: i32, x: f32) {
    if k < 0 || k >= COUNT || !x.is_finite() {
        return;
    }
    let r = range_of(k);
    let x = x.clamp(r.lo, r.hi);
    if k < ATTACK {
        let o = &mut s.osc[(k / OSC_FIELDS) as usize];
        match k % OSC_FIELDS {
            OCTAVE => o.octave = x.round() as i32,
            SEMITONES => o.semitones = x.round() as i32,
            DETUNE => o.detune = x,
            PAN => o.pan = x,
            _ => o.level = x,
        }
        return;
    }
    match k {
        ATTACK => s.attack = x,
        DECAY => s.decay = x,
        SUSTAIN => s.sustain = x,
        RELEASE => s.release = x,
        CUTOFF => s.cutoff = x,
        RESONANCE => s.resonance = x,
        PORTA => s.porta_beats = x,
        FM => s.fm = x,
        FM_DECAY => {
            s.fm_decay = x;
            if x <= 0.0 {
                s.fm_sustain = 1.0;
            }
        }
        KEY_TRACK => s.key_track = x,
        SWEEP => s.sweep = x,
        SWEEP_TIME => s.sweep_time = x,
        BAND_LOW => s.band_gain[0] = x,
        BAND_MID => s.band_gain[1] = x,
        BAND_HIGH => s.band_gain[2] = x,
        _ => {}
    }
}

pub fn get(s: &SynthSettings, k: i32) -> f32 {
    to_value(k, natural(s, k))
}
pub fn set(s: &mut SynthSettings, k: i32, value: f32) {
    let x = to_natural(k, value);
    set_natural(s, k, x);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u190he_link_synth_param_table_follows_the_knobs() {
        assert_eq!(COUNT, 30);
        for k in 0..COUNT {
            let r = range_of(k);
            assert!(!r.name.is_empty());
            assert!(r.hi > r.lo);
            assert!(valid(target(k)));
            assert_eq!(index_of(target(k)), k);
            for v in [0.0, 0.25, 0.5, 0.9, 1.0] {
                let x = to_natural(k, v);
                assert!(x >= r.lo - 1e-6 && x <= r.hi + 1e-6);
                if r.step <= 0.0 {
                    assert!((to_value(k, x) - v).abs() < 1e-4, "k {k} v {v}");
                }
            }
            assert!((to_natural(k, 0.0) - r.lo).abs() < 1e-5);
            assert!((to_natural(k, 1.0) - r.hi).abs() < 1e-3);
        }
        assert!((to_natural(ATTACK, 0.5) - 0.5).abs() < 1e-4);
        assert!((to_natural(CUTOFF, 0.5) - 1000.0).abs() < 0.05);
        assert!((to_natural(osc_param(1, LEVEL), 0.5) - 1.0).abs() < 1e-4);
        assert!((to_natural(PORTA, 0.5) - 0.25).abs() < 1e-4);
        assert_eq!(to_natural(osc_param(0, OCTAVE), 0.5), 0.0);
        assert_eq!(to_natural(osc_param(0, OCTAVE), 0.6), 1.0);
        assert_eq!(to_natural(osc_param(2, SEMITONES), 1.0), 11.0);
        assert_eq!(osc_of(osc_param(2, PAN)), 3);
        assert_eq!(osc_of(CUTOFF), 0);
        assert!(!valid(5));
        assert!(!valid(BASE - 1) && !valid(BASE + COUNT));
    }

    #[test]
    fn synth_knobs_read_and_write_the_settings() {
        let mut s = SynthSettings::default();
        set(&mut s, CUTOFF, 0.5);
        assert!((s.cutoff - 1000.0).abs() < 0.05);
        assert!((get(&s, CUTOFF) - 0.5).abs() < 1e-4);
        set(&mut s, osc_param(1, OCTAVE), 1.0);
        assert_eq!(s.osc[1].octave, 3);
        set_natural(&mut s, FM_DECAY, 0.0);
        assert_eq!(s.fm_sustain, 1.0);
        set_natural(&mut s, 99, 1.0); // (ignored)
        set_natural(&mut s, FM, f32::NAN); // (ignored)
    }
}
