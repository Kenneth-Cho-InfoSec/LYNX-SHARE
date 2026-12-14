//! Port of src/core/FlmPad.h (round 190bs; FLM_FORMAT §6.1): FL Studio Mobile's sample slot — a drum pad of a
//! rack's drum set, or the sample of an audio clip — the laws of its eleven parameters (sample PRMS).
//!
//! The envelope is three one-pole segments stepped once per output sample: level += (target − level)·rate.
//! - Attack: towards 5, clipped at 1 (so it reaches 1 after ln(1.25) / rate samples); EG A below 0.001 = at once.
//! - Decay: towards EG S at EG D's rate, from the moment the level reaches 1.
//! - Release: towards 0 at EG R's rate — at the note's end on a lane that holds its notes, and Length × the sample's
//!   frames after the start when Length is not 0. A hit of a one-shot lane has no release at all.
//! FLM's rates are per output sample whatever the device's rate. LYNX takes them at 44.1 kHz (FL's default, the rate
//! the factory content was made at) and converts them, so a render does not change with the output rate: an
//! assumption, the only part of this page that is not read from the code.
//!
//! Boundary: the sampler voice that steps the envelope (`SamplerSettings::flmPad`) lives outside this crate; this
//! module ports the slot laws and the envelope the importer keeps (FlmImport.cpp `applyPad`).

use crate::flm_format::{samplepad, SampleRef};

pub const REFERENCE_RATE: f64 = 44100.0;

// SamplerSettings::flmPad: the slot's envelope and start as the file stored them (0…1), then 1 = the lane holds notes
pub const ATTACK: usize = 0;
pub const DECAY: usize = 1;
pub const SUSTAIN: usize = 2;
pub const RELEASE: usize = 3;
pub const LENGTH: usize = 4;
pub const START: usize = 5;
pub const HOLD: usize = 6;
pub const COUNT: usize = 7;

/// Level: FLM's fader law without the fader's silent bottom — 10^(3.3·v^0.6 − 3); 0.853 = 0 dB, 1 = +6 dB, 0 = −60 dB.
pub fn level_gain(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    10.0f32.powf(v.powf(0.6) * 3.3 - 3.0)
}

/// Speed: whole semitones, (int) (48·v − 24) — truncated towards zero, ±24.
pub fn speed_semitones(v: f32) -> i32 {
    ((v * 48.0 - 24.0) as i32).clamp(-24, 24)
}

/// Sample Start: ±0.5·(2v − 1)² seconds. Positive = that far into the sample; negative = silence first (the read
/// position starts before the sample and moves at the voice's speed).
pub fn start_seconds(v: f32) -> f64 {
    let x = (v + v) - 1.0;
    (if x < 0.0 { -0.5 } else { 0.5 }) * (x * x) as f64
}

/// EG A / EG D / EG R → the segment's rate per sample at 44.1 kHz: 0.0002 / ((0.95·v + 0.05)^4 · K), K = 500 for the
/// attack and 50 for decay and release; below 0.001 the segment is immediate (rate 1).
pub fn segment_rate(v: f32, k: f32) -> f32 {
    if !(v >= 0.001) {
        return 1.0;
    }
    let mut t = v * 0.95 + 0.05;
    t = t * t * t * t * k;
    if t >= 0.001 {
        0.0002 / t
    } else {
        1.0
    }
}
pub fn attack_rate(v: f32) -> f32 {
    segment_rate(v, 500.0)
}
pub fn decay_rate(v: f32) -> f32 {
    segment_rate(v, 50.0)
}

/// A rate at 44.1 kHz as the rate that follows the same curve in time at `sample_rate`.
pub fn rate_at(rate: f32, sample_rate: f64) -> f32 {
    if rate >= 1.0 || !(sample_rate > 0.0) || sample_rate == REFERENCE_RATE {
        return rate.min(1.0);
    }
    (1.0 - (1.0 - rate as f64).powf(REFERENCE_RATE / sample_rate)) as f32
}

/// Seconds the attack takes to reach its top (0 = at once).
pub fn attack_seconds(v: f32) -> f64 {
    let r = attack_rate(v);
    if r >= 1.0 {
        0.0
    } else {
        0.8f64.ln() / (1.0 - r as f64).ln() / REFERENCE_RATE
    }
}

/// A decay / release segment's time constant.
pub fn decay_time_constant(v: f32) -> f64 {
    let r = decay_rate(v);
    if r >= 1.0 {
        0.0
    } else {
        -1.0 / (1.0 - r as f64).ln() / REFERENCE_RATE
    }
}

/// FlmImport.cpp `slotParam`: a sample slot's parameter, clamped to 0…1, with the slot's defaults for missing ones.
pub fn slot_param(s: &SampleRef, index: usize) -> f32 {
    s.param(index as i32, samplepad::DEFAULTS[index]).clamp(0.0, 1.0)
}

/// FlmImport.cpp `applyPad`: the slot's envelope as stored for the sampler voice — kept only when one of EG A /
/// EG S / Length / Sample Start does something, or the lane holds its notes (`hold`); `None` = the plain slot.
pub fn pad_envelope(s: &SampleRef, hold: bool) -> Option<[f32; COUNT]> {
    let attack = slot_param(s, samplepad::EG_ATTACK);
    let sustain = slot_param(s, samplepad::EG_SUSTAIN);
    let length = slot_param(s, samplepad::LENGTH);
    let start = slot_param(s, samplepad::START);
    if attack >= 0.001 || sustain < 1.0 || length > 0.0 || (start - 0.5).abs() > 1.0e-6 || hold {
        Some([
            attack,
            slot_param(s, samplepad::EG_DECAY),
            sustain,
            slot_param(s, samplepad::EG_RELEASE),
            length,
            start,
            if hold { 1.0 } else { 0.0 },
        ])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flm_format::samplepad;

    // FlmImport190bsTests.inc flm190bs_sample_slot_fields_and_laws: the laws (core/FlmPad.h).
    #[test]
    fn laws_match_the_cpp_vectors() {
        assert!((level_gain(samplepad::DEFAULTS[samplepad::LEVEL]) - 1.0).abs() < 1e-4); // the default is 0 dB
        assert!((level_gain(1.0) - 1.9953).abs() < 1e-3 && (level_gain(0.0) - 0.001).abs() < 1e-6);
        assert!((level_gain(0.7143) - 0.4977).abs() < 2e-3); // −6 dB: FLM's "Basic" kits
        assert_eq!(speed_semitones(0.5), 0);
        assert_eq!(speed_semitones(0.75), 12);
        assert_eq!(speed_semitones(0.0), -24);
        assert_eq!(speed_semitones(1.0), 24);
        assert_eq!(speed_semitones(0.53), 1);
        assert_eq!(speed_semitones(0.47), -1);
        assert_eq!(speed_semitones(0.51), 0); // whole semitones, towards 0
        assert_eq!(start_seconds(0.5), 0.0);
        assert!((start_seconds(1.0) - 0.5).abs() < 1e-9);
        assert!((start_seconds(0.25) + 0.125).abs() < 1e-9);
        assert_eq!(attack_rate(0.0), 1.0);
        assert!((attack_rate(1.0) - 4.0e-7).abs() < 1e-9);
        assert!((decay_rate(1.0) - 4.0e-6).abs() < 1e-8);
        assert!((rate_at(0.001, 44100.0) - 0.001).abs() < 1e-9);
        assert!((rate_at(0.001, 88200.0) - 0.00050013).abs() < 1e-7);
    }

    #[test]
    fn rate_edges() {
        assert_eq!(attack_rate(0.0005), 1.0); // below 0.001: immediate
        assert_eq!(rate_at(1.0, 48000.0), 1.0);
        assert_eq!(rate_at(0.5, 0.0), 0.5);
        assert_eq!(rate_at(0.5, f64::NAN), 0.5);
        assert_eq!(attack_seconds(0.0), 0.0);
        assert!(attack_seconds(1.0) > 0.0);
        assert_eq!(decay_time_constant(0.0), 0.0);
        assert!(decay_time_constant(1.0) > 0.0 && decay_time_constant(1.0) < attack_seconds(1.0)); // decay's rate is 10x attack's
    }

    // FlmImport190bsTests.inc flm190bs_drum_pads_take_their_settings: the "Shaped" pad's envelope, the plain pad's none.
    #[test]
    fn pad_envelope_kept_only_when_it_does_something() {
        let plain = SampleRef::default();
        assert_eq!(pad_envelope(&plain, false), None);
        // a lane that holds its notes hands every pad FLM's envelope
        let held = pad_envelope(&plain, true).expect("hold keeps the envelope");
        assert_eq!(held[HOLD], 1.0);
        assert_eq!(held[SUSTAIN], 1.0);

        let mut defaults = samplepad::DEFAULTS.to_vec();
        defaults[samplepad::EG_ATTACK] = 0.2;
        defaults[samplepad::EG_DECAY] = 0.3;
        defaults[samplepad::EG_SUSTAIN] = 0.5;
        defaults[samplepad::EG_RELEASE] = 0.4;
        defaults[samplepad::START] = 0.6;
        let shaped = SampleRef { params: defaults.clone(), ..Default::default() };
        let pad = pad_envelope(&shaped, false).expect("shaped envelope");
        assert_eq!(pad[ATTACK], 0.2);
        assert_eq!(pad[DECAY], 0.3);
        assert_eq!(pad[SUSTAIN], 0.5);
        assert_eq!(pad[RELEASE], 0.4);
        assert_eq!(pad[LENGTH], 0.0);
        assert_eq!(pad[START], 0.6);
        assert_eq!(pad[HOLD], 0.0);
        // and a slot parameter is clamped into 0…1 (slotParam)
        assert_eq!(slot_param(&SampleRef { params: vec![2.0], ..Default::default() }, samplepad::LEVEL), 1.0);
    }
}
