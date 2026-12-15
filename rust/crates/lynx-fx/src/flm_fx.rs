//! The pure control laws of `src/core/FlmEffects.cpp` (FL Studio Mobile's effects).
//!
//! This is the slice that needs no FLM module or effect slot: the frequency, Q and
//! integer-control laws, the cookbook EQ band laws behind Tuned EQ, the Tuned EQ
//! band construction, Pitcher / Pitcher 2's numeric mapping laws (allowed-note
//! masks, note directions, retune/transpose/reference/tolerance values), the
//! pocket-copy and legacy-Autoduck parameter laws, and the module wrapper's
//! Mix / Post Gain scalars. Building the actual `EffectSlot`s (the module
//! mapping `map`) is not ported here: it needs the engine-side slot types.

/// The EQ preset frequency law: 2^(9.25v + 5).
pub fn equalizer_hz(v: f32) -> f64 {
    (2.0f64).powf(9.25 * v as f64 + 5.0)
}

/// The Filter frequency law: 2^(10.3v + 4).
pub fn filter_hz(v: f32) -> f64 {
    (2.0f64).powf(10.3 * v as f64 + 4.0)
}

/// The Filter resonance law: 2v² + 0.8.
pub fn filter_q(v: f32) -> f64 {
    2.0 * (v as f64) * (v as f64) + 0.8
}

/// FLM's integer control: floor((hi − lo)·c + lo + 0.5) with c clamped to 0…1.
pub fn raw_control(v: f32, lo: f32, hi: f32) -> i32 {
    let c = v.clamp(0.0, 1.0);
    ((hi - lo) * c + lo + 0.5).floor() as i32
}

/// Tuned EQ's tuning note, 0 = C … 11 = B.
pub fn tuned_eq_note(v: f32) -> i32 {
    ((11.0 * v + 0.001) as i32).clamp(0, 11)
}

/// Tuned EQ's band centre: 110 Hz × 2^((note − 9)/12 + band).
pub fn tuned_eq_hz(note: i32, band: i32) -> f64 {
    110.0 * (2.0f64).powf((note - 9) as f64 / 12.0 + band as f64)
}

/// Tuned EQ's bandwidth in octaves: max(10v³ + 0.1, 0.0001).
pub fn tuned_eq_octaves(v: f32) -> f64 {
    (10.0 * v as f64 * v as f64 * v as f64 + 0.1).max(0.0001)
}

/// Lynx Tune's retune time parameter for a time in ms (clamped to 0…400).
pub fn retune_value(ms: f64) -> f32 {
    (ms.clamp(0.0, 400.0) / 400.0).sqrt() as f32
}

/// A module parameter by index, or `fallback` when the file does not hold it
/// (C++ `param`).
pub fn module_param(params: &[f32], i: i32, fallback: f32) -> f32 {
    if i >= 0 && (i as usize) < params.len() { params[i as usize] } else { fallback }
}
/// A reserved (SMPR) value by index: [0] Post Gain (0.5), [1] Mix (1.0), [2] Wet Pan (0.5).
pub fn module_reserved(reserved: &[f32], i: i32, fallback: f32) -> f32 {
    if i >= 0 && (i as usize) < reserved.len() { reserved[i as usize] } else { fallback }
}

/// The sample rate the rate-dependent conversions assume (C++ `designRate`).
pub const DESIGN_RATE: f64 = 48000.0;
const PI: f64 = 3.141592653589793;
const HALF_LN2: f64 = 0.34657359027997264;

/// A cookbook band's bandwidth term at normalised frequency `w` (C++ `bandwidthTerm`).
pub fn bandwidth_term(octaves: f64, w: f64) -> f64 {
    let s = w.sin();
    if s > 1e-12 { (HALF_LN2 * octaves * w / s).sinh() } else { (HALF_LN2 * octaves).sinh() }
}
/// Peak Q for a bandwidth in octaves at `w` (C++ `peakQ`).
pub fn peak_q(octaves: f64, w: f64) -> f64 {
    1.0 / (2.0 * bandwidth_term(octaves, w).max(1e-9))
}
/// The shelf slope S giving the same alpha for a shelf of linear amplitude `a`
/// (C++ `shelfSlope`); 1e9 when the inverse would not be positive.
pub fn shelf_slope(octaves: f64, w: f64, a: f64) -> f64 {
    let t = 2.0 * bandwidth_term(octaves, w);
    let inverse = 1.0 + (t * t - 2.0) / (a + 1.0 / a);
    if inverse > 1e-9 { 1.0 / inverse } else { 1e9 }
}

/// A parametric-EQ band type (C++ `peq::BandType`, the kinds used here).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BandKind { Off, Peak, LowShelf, HighShelf }
/// One LYNX parametric EQ band before slot packing (C++ `Band`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band { pub kind: BandKind, pub hz: f64, pub db: f64, pub q: f64 }
impl Default for Band {
    fn default() -> Self { Band { kind: BandKind::Off, hz: 1000.0, db: 0.0, q: 0.70710678 } }
}
/// The outcome of `cookbook_band`: the band, and whether its ±18 dB cap fired
/// (the C++ pushes the "EQ band beyond ±18 dB (capped)" partial line).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cookbook { pub band: Band, pub capped: bool }

/// A shelf/peak band from FLM's amplitude law (C++ `cookbookBand`): FLM puts
/// 10^(dB/20) where the cookbook puts 10^(dB/40), so the band moves twice the
/// dB its knob shows; kinds are 0 low shelf, 1 peak, 2 high shelf.
pub fn cookbook_band(kind: i32, hz: f64, shown_db: f64, octaves: f64, w: f64) -> Cookbook {
    let mut band = Band { kind: BandKind::Off, hz, db: 2.0 * shown_db, q: 0.70710678 };
    let mut capped = false;
    if band.db.abs() > 18.0 {
        capped = true;
        band.db = band.db.clamp(-18.0, 18.0);
    }
    if band.db.abs() < 1e-9 { return Cookbook { band: Band::default(), capped }; }
    if kind == 1 {
        band.kind = BandKind::Peak;
        band.q = peak_q(octaves, w).clamp(0.1, 18.0);
    } else {
        band.kind = if kind == 0 { BandKind::LowShelf } else { BandKind::HighShelf };
        band.q = shelf_slope(octaves, w, (10.0f64).powf(band.db / 40.0)).clamp(0.1, 4.0);
    }
    Cookbook { band, capped }
}

/// Tuned EQ's band list (C++ `tunedEq`, without the slot packing): the eight
/// bands that are on, whether any band was capped at ±18 dB, and whether any
/// band's raw shape fell outside LYNX's EQ range (reported once in the C++).
#[derive(Clone, Debug, PartialEq)]
pub struct TunedEq { pub bands: Vec<Band>, pub capped_any: bool, pub bandwidth_out_of_range: bool }

pub fn tuned_eq_bands(params: &[f32], live: bool) -> TunedEq {
    let note = tuned_eq_note(module_param(params, 9, 0.0));
    let octaves = tuned_eq_octaves(module_param(params, 10, 0.6));
    let mut bands = Vec::new();
    let mut capped_any = false;
    let mut out_of_range = false;
    for b in 0..8i32 {
        let hz = tuned_eq_hz(note, b);
        let shown = module_param(params, 1 + b, 0.5) as f64 * 24.0 - 12.0;
        let kind = if b == 0 { 0 } else if b == 7 { 2 } else { 1 };
        let w = 2.0 * PI * hz / DESIGN_RATE;
        let c = cookbook_band(kind, hz, shown, octaves, w);
        capped_any |= c.capped;
        let mut band = c.band;
        if band.kind != BandKind::Off {
            let raw = if kind == 1 { peak_q(octaves, w) }
                      else { shelf_slope(octaves, w, (10.0f64).powf(band.db / 40.0)) };
            let hi = if kind == 1 { 18.0 } else { 4.0 };
            if !out_of_range && (raw < 0.1 || raw > hi || !raw.is_finite()) { out_of_range = true; }
        }
        if band.kind == BandKind::Off && live {
            band = Band {
                kind: if kind == 1 { BandKind::Peak } else if kind == 0 { BandKind::LowShelf } else { BandKind::HighShelf },
                hz, db: 0.0,
                q: if kind == 1 { peak_q(octaves, w).clamp(0.1, 18.0) } else { 1.0 },
            };
        }
        if band.kind != BandKind::Off { bands.push(band); }
    }
    TunedEq { bands, capped_any, bandwidth_out_of_range: out_of_range }
}

/// The pocket-copy mapping (C++ `pocket`): module parameter k + 1 copied to
/// slot parameter k, clamped to 0…1, with the slot's own value kept where the
/// file holds none. `defaults` are the slot's default parameter values.
pub fn pocket_copy(params: &[f32], defaults: &[f32]) -> Vec<f32> {
    (0..defaults.len()).map(|k| module_param(params, k as i32 + 1, defaults[k]).clamp(0.0, 1.0)).collect()
}

/// The FLM module type → (label, LYNX effect kind) table of `map`'s pocket
/// cases, plus the special modules 10/25/30/45. `None` = no equivalent slot.
pub fn pocket_module(type_: i32) -> Option<(&'static str, &'static str)> {
    Some(match type_ {
        3 => ("FL Studio Mobile: Equalizer", "pocketEq"),
        7 => ("FL Studio Mobile: Graphic EQ", "pocketGraphicEq"),
        9 => ("FL Studio Mobile: Filter", "pocketFilter"),
        10 => ("FL Studio Mobile: Autoduck (legacy)", "pocketAutoduck"),
        12 => ("FL Studio Mobile: Reverb (legacy)", "pocketReverbClassic"),
        35 => ("FL Studio Mobile: Reverb 2", "pocketReverb2"),
        32 => ("FL Studio Mobile: Reverb", "pocketReverb"),
        5 => ("FL Studio Mobile: Limiter (legacy)", "pocketLimiterClassic"),
        6 => ("FL Studio Mobile: Distortion", "pocketDistortion"),
        28 => ("FL Studio Mobile: Limiter", "pocketLimiter"),
        20 => ("FL Studio Mobile: Leveller", "pocketLeveller"),
        27 => ("FL Studio Mobile: Gate", "pocketGate"),
        16 => ("FL Studio Mobile: Trance Delay", "pocketTranceDelay"),
        18 => ("FL Studio Mobile: Tape Delay", "pocketTapeDelay"),
        4 => ("FL Studio Mobile: MultiFX", "pocketMultiFx"),
        29 => ("FL Studio Mobile: Autoduck", "pocketAutoduck"),
        11 => ("FL Studio Mobile: Chorus", "pocketChorus"),
        34 => ("FL Studio Mobile: Spacer", "pocketSpacer"),
        15 => ("FL Studio Mobile: Stereoizer", "pocketStereoizer"),
        43 => ("FL Studio Mobile: Wow & Flutter", "pocketWowFlutter"),
        14 => ("FL Studio Mobile: Phaser", "pocketPhaser"),
        13 => ("FL Studio Mobile: Flanger", "pocketFlanger"),
        46 => ("FL Studio Mobile: Tremolo", "pocketTremolo"),
        41 => ("FL Studio Mobile: Waveshaper", "pocketWaveshaper"),
        8 => ("FL Studio Mobile: Compressor", "pocketCompressor"),
        44 => ("FL Studio Mobile: Spreader", "pocketSpreader"),
        40 => ("FL Studio Mobile: Comb Filter", "pocketComb"),
        36 => ("FL Studio Mobile: Multiband Compressor", "pocketMultiband"),
        42 => ("FL Studio Mobile: Tape Stop", "pocketTapeStop"),
        30 => ("FL Studio Mobile: Tuned EQ", "parametricEq"),
        25 => ("FL Studio Mobile: Pitcher (LYNX Tune)", "lynxTune"),
        45 => ("FL Studio Mobile: Pitcher 2 (LYNX Tune)", "lynxTune"),
        _ => return None,
    })
}

/// Trance Delay's saved "Input pan pans the dry too" flag (module 16 param 6):
/// a module without custom state loads as on.
pub fn trance_delay_input_pan(custom: &[u8]) -> f32 {
    if custom.is_empty() || custom[0] != 0 { 1.0 } else { 0.0 }
}

/// Autoduck (legacy) module parameters → Pocket Autoduck's (C++ `autoduckLegacy`):
/// depth Ducking⁴, Time 1, Shift ½, Hold 0, Shape 0.
pub fn autoduck_legacy_params(params: &[f32]) -> [f32; 7] {
    let d = module_param(params, 1, 0.501).clamp(0.0, 1.0) as f64;
    [(d * d * d * d) as f32,
     module_param(params, 2, 0.1).clamp(0.0, 1.0),
     module_param(params, 3, 0.501).clamp(0.0, 1.0),
     1.0, 0.5, 0.0, 0.0]
}

/// Pitcher's allowed pitch classes from its CSTM mask (12 bytes, C…B),
/// defaulting to C major (0x0AB5) when no mask is saved (C++ `pitcher`).
pub fn pitcher_allowed(custom: &[u8]) -> u16 {
    if custom.len() >= 12 {
        let mut allowed = 0u16;
        for k in 0..12 { if custom[k] != 0 { allowed |= 1u16 << k; } }
        allowed
    } else { 0x0AB5 }
}
/// Pitcher 2's allowed pitch classes from params 1…12, each defaulting to its
/// C-minor bit (0x05AD) (C++ `pitcher2`).
pub fn pitcher2_allowed(params: &[f32]) -> u16 {
    const CMINOR: u16 = 0x05AD;
    let mut allowed = 0u16;
    for k in 0..12 {
        let d = if (CMINOR >> k) & 1 != 0 { 1.0 } else { 0.0 };
        if module_param(params, 1 + k as i32, d) > 0.5 { allowed |= 1u16 << k; }
    }
    allowed
}
/// Pitcher 2's per-note directions for the disallowed pitch classes (C++
/// `pitcher2`): 1.0 = down only (allowed notes only below in the octave),
/// 0.5 = up only, 0.0 = both sides or allowed. Allowed notes stay 0 here (the
/// C++ leaves their slot default untouched).
pub fn pitcher2_note_dirs(allowed: u16) -> [f32; 12] {
    let mut dirs = [0.0f32; 12];
    for k in 0..12u32 {
        if (allowed >> k) & 1 == 0 {
            let below = (allowed & ((1u16 << k) - 1)) != 0;
            let above = (allowed >> (k + 1)) != 0;
            dirs[k as usize] = if below && !above { 1.0 } else if above && !below { 0.5 } else { 0.0 };
        }
    }
    dirs
}
/// Pitcher Speed (param 1): a one-pole at tau = (3(1−v)³ + 0.001) / 8.82 s,
/// instant from 0.99 (C++ `pitcher`).
pub fn pitcher_retune(speed: f32) -> f32 {
    let u = 1.0 - speed as f64;
    if u < 0.01 { 0.0 } else { retune_value(1000.0 * (3.0 * u * u * u + 0.001) / 8.82) }
}
/// Pitcher Pitch (param 2): semitones ((v − ½)·24, truncated) → slot (st + 12)/24.
pub fn pitcher_transpose(v: f32) -> f32 {
    let st = ((v - 0.5) * 24.0) as i32;
    (st + 12) as f32 / 24.0
}
/// Pitcher fine tune (param 3): cents ((v − ½)·100, truncated).
pub fn pitcher_cents(v: f32) -> i32 { ((v - 0.5) * 100.0) as i32 }
/// Pitcher Base Freq (param 7) with the fine tune folded in: 440·2^((2v−1)/12)·2^(cents/1200).
pub fn pitcher_a4(v: f32, cents: i32) -> f64 {
    440.0 * (2.0f64).powf((2.0 * v as f64 - 1.0) / 12.0) * (2.0f64).powf(cents as f64 / 1200.0)
}
/// LYNX Tune's reference parameter for an A4 frequency: clamp((a4 − 430)/20) (430…450 Hz).
pub fn pitcher_reference(a4: f64) -> f32 { (((a4 - 430.0) / 20.0).clamp(0.0, 1.0)) as f32 }
/// Pitcher 2 Speed (param 13): fc = (200^v − 0.9)·2.29896 Hz, retune at the
/// 90 %-time law 2.31/(2π·fc), at least 9 ms (round 190jv).
pub fn pitcher2_retune(v: f32) -> f32 {
    let fc = ((200.0f64).powf(v as f64) - 0.9) * 2.29896;
    retune_value((1000.0 * 2.31 / (2.0 * 3.14159265358979 * fc.max(1e-3))).max(9.0))
}
/// Pitcher 2 Stability (param 19) → tolerance cents: clamp((50·v − 3)/40).
pub fn pitcher2_tolerance(v: f32) -> f32 { (((50.0 * v as f64 - 3.0) / 40.0).clamp(0.0, 1.0)) as f32 }
/// Pitcher 2's structural −3.01 dB as LYNX Tune's output-trim parameter:
/// (24 − 20·log10(√2))/48.
pub fn pitcher2_output_trim() -> f32 { ((24.0 - 20.0 * (2.0f64).sqrt().log10()) / 48.0) as f32 }

/// Pitcher (25) mapping values (C++ `pitcher`, slot packing aside).
#[derive(Clone, Debug, PartialEq)]
pub struct Pitcher {
    pub allowed: u16, pub retune: f32, pub transpose: f32, pub formant_preserve: f32,
    pub wide_formant: bool, pub formant_shift: f32, pub reference: f32, pub a4: f64,
    pub cents: i32, pub mix: f32, pub bypass: [bool; 12], pub correction_zero: bool,
    /// Partial-report lines the C++ pushes, in order.
    pub partial: Vec<&'static str>,
}
pub fn pitcher(params: &[f32], custom: &[u8]) -> Pitcher {
    let v = |i: i32, d: f32| module_param(params, i, d);
    let allowed = pitcher_allowed(custom);
    let cents = pitcher_cents(v(3, 0.5));
    let a4 = pitcher_a4(v(7, 0.5), cents);
    let preserve = v(4, 0.0) != 0.0;
    let wide = preserve && (v(5, 0.5) - 0.5).abs() > 1e-4;
    let mut bypass = [false; 12];
    for k in 0..12 { bypass[k] = v(10 + k as i32, 0.0) >= 1.0; }
    let mut partial = Vec::new();
    if wide { partial.push("FL Studio Mobile: Pitcher formant shift (LYNX Tune's formant shift)"); }
    if a4 < 430.0 || a4 > 450.0 { partial.push("FL Studio Mobile: Pitcher base frequency outside 430…450 Hz (capped)"); }
    if cents != 0 { partial.push("FL Studio Mobile: Pitcher fine tune (on the reference pitch)"); }
    if v(8, 0.0) > 1e-4 { partial.push("FL Studio Mobile: Pitcher Stability (not reproduced)"); }
    partial.push("FL Studio Mobile: Pitcher (LYNX Tune's detector and shifter)");
    Pitcher {
        allowed, retune: pitcher_retune(v(1, 0.0)), transpose: pitcher_transpose(v(2, 0.5)),
        formant_preserve: if preserve { 1.0 } else { 0.0 }, wide_formant: wide,
        formant_shift: v(5, 0.5), reference: pitcher_reference(a4), a4, cents,
        mix: v(9, 1.0).clamp(0.0, 1.0), bypass,
        correction_zero: allowed == 0 || v(22, 0.0) != 0.0, partial,
    }
}

/// Pitcher 2 (45) mapping values (C++ `pitcher2`, slot packing aside).
#[derive(Clone, Debug, PartialEq)]
pub struct Pitcher2 {
    pub allowed: u16, pub note_dirs: [f32; 12], pub retune: f32, pub formant_preserve: f32,
    pub wide_formant: bool, pub formant_shift: f32, pub tolerance_cents: f32, pub mix: f32,
    pub low_latency: bool, pub output_trim: f32, pub partial: Vec<&'static str>,
}
pub fn pitcher2(params: &[f32]) -> Pitcher2 {
    let v = |i: i32, d: f32| module_param(params, i, d);
    let allowed = pitcher2_allowed(params);
    let wide = (v(17, 0.5) - 0.5).abs() > 1e-4;
    let mut partial = vec!["FL Studio Mobile: Pitcher 2 (LYNX Tune's detector, shifter and retune curve)"];
    if v(20, 0.0) > 1e-4 { partial.push("FL Studio Mobile: Pitcher 2 Humanization (not reproduced)"); }
    if v(24, 0.0) > 1e-4 { partial.push("FL Studio Mobile: Pitcher 2 Vibrato (not reproduced)"); }
    Pitcher2 {
        allowed, note_dirs: pitcher2_note_dirs(allowed), retune: pitcher2_retune(v(13, 0.5)),
        formant_preserve: if v(16, 0.0) == 0.0 { 1.0 } else { 0.0 }, wide_formant: wide,
        formant_shift: v(17, 0.5), tolerance_cents: pitcher2_tolerance(v(19, 0.5)),
        mix: v(22, 1.0).clamp(0.0, 1.0), low_latency: v(25, 0.0) != 0.0,
        output_trim: pitcher2_output_trim(), partial,
    }
}

/// The module wrapper's Enable ([0] ≥ ½) (C++ `map`).
pub fn wrapper_enabled(params: &[f32]) -> bool { module_param(params, 0, 1.0) >= 0.5 }
/// The wrapper's Mix: reserved[1] clamped to 0…1.
pub fn wrapper_mix(reserved: &[f32]) -> f32 { module_reserved(reserved, 1, 1.0).clamp(0.0, 1.0) }
/// The wrapper's Post Gain in dB: 40·reserved[0] − 20.
pub fn wrapper_post_db(reserved: &[f32]) -> f64 { 40.0 * module_reserved(reserved, 0, 0.5) as f64 - 20.0 }
/// Whether Wet Pan (reserved[2]) departs from centre — the C++ lists it as not reproduced.
pub fn wet_pan_unsupported(reserved: &[f32]) -> bool { (module_reserved(reserved, 2, 0.5) - 0.5).abs() > 1e-4 }
/// Fold a Post Gain into a utility slot's gain parameter (C++ `map`): returns
/// (new parameter, capped) where capped reports the ±24 dB partial line.
pub fn post_gain_utility(g: f32, post_db: f64) -> (f32, bool) {
    let db = (g as f64 - 0.5) * 48.0 + post_db;
    ((db / 48.0 + 0.5).clamp(0.0, 1.0) as f32, db.abs() > 24.0)
}
/// Whether `map` takes the parallel-container branch (round 190fe), and the
/// branch gains (dry = 1 − Mix, wet = Mix·10^(postDb/20)).
pub fn parallel_branch(mix: f32, post_db: f64, live: bool, side_input: bool, slot_count: usize) -> Option<(f32, f32)> {
    if mix < 0.9999 && !live && !side_input && slot_count > 0 && (slot_count > 1 || post_db.abs() > 1e-3) {
        Some((1.0 - mix, (mix as f64 * (10.0f64).powf(post_db / 20.0)) as f32))
    } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/FlmImport188fTests.inc flm188f_effect_laws, and PocketFx190byTests.inc for the Tuned EQ
    #[test]
    fn control_laws_match_cpp() {
        assert!((equalizer_hz(0.07) - 50.1).abs() < 0.1);
        assert!((equalizer_hz(0.2863) - 200.6).abs() < 0.2);
        assert!((filter_hz(0.0) - 16.0).abs() < 1e-9);
        assert!((filter_hz(1.0) - (2.0f64).powf(14.3)).abs() < 1e-6);
        assert!((filter_q(0.5) - 1.3).abs() < 1e-9);
        assert_eq!(raw_control(0.0187, 19.0, 3000.0), 75);
        assert_eq!(raw_control(0.16, 5.0, 221.0), 40);
        assert_eq!(raw_control(0.068, 1.0, 200.0), 15);
        assert_eq!(raw_control(0.2405, 25.0, 2000.0), 500);
        assert_eq!(raw_control(0.0, -361.0, 60.0), -361);
        assert_eq!(raw_control(2.0, 0.0, 10.0), 10);
    }

    #[test]
    fn tuned_eq_laws_match_cpp() {
        assert_eq!(tuned_eq_note(0.0), 0);
        assert_eq!(tuned_eq_note(9.0 / 11.0), 9);
        assert_eq!(tuned_eq_note(1.0), 11);
        assert_eq!(tuned_eq_note(0.5), 5);
        assert!((tuned_eq_hz(9, 0) - 110.0).abs() < 1e-9);
        assert!((tuned_eq_hz(9, 7) - 14080.0).abs() < 1e-6);
        assert!((tuned_eq_hz(0, 2) - 261.6256).abs() < 1e-3);
        assert!((tuned_eq_hz(11, 0) - 123.4708).abs() < 1e-3);
        assert!((tuned_eq_octaves(0.6) - 2.26).abs() < 1e-6);
        assert!((tuned_eq_octaves(0.0) - 0.1).abs() < 1e-9);
        assert!((tuned_eq_octaves(1.0) - 10.1).abs() < 1e-6);
        assert!((tuned_eq_octaves(-1.0) - 0.0001).abs() < 1e-9);
    }

    // Cookbook laws (FlmEffects.cpp bandwidthTerm/peakQ/shelfSlope/cookbookBand),
    // checked against the flmBand design of FlmImport188fTests.inc.
    #[test]
    fn cookbook_laws_match_cpp() {
        // at w = pi/2, s = 1: term = sinh(halfLn2 * octaves * pi/2)
        let w = PI / 2.0;
        let term = (HALF_LN2 * 1.0 * w).sinh();
        assert!((bandwidth_term(1.0, w) - term).abs() < 1e-12);
        assert!((peak_q(1.0, w) - 1.0 / (2.0 * term)).abs() < 1e-12);
        // w = 0 falls back to sinh(halfLn2 * octaves)
        assert!((bandwidth_term(2.0, 0.0) - (HALF_LN2 * 2.0).sinh()).abs() < 1e-12);
        // shelf slope from the same term
        let a = (10.0f64).powf(12.0 / 40.0);
        let t = 2.0 * term;
        let expect = 1.0 / (1.0 + (t * t - 2.0) / (a + 1.0 / a));
        assert!((shelf_slope(1.0, w, a) - expect).abs() < 1e-12);
        assert_eq!(shelf_slope(0.0, w, 1.0), 1e9); // t = 0, a = 1: inverse = 0
        // flat band: shown 0 -> the default Off band (hz discarded, as in the C++)
        let flat = cookbook_band(1, 440.0, 0.0, 1.0, w);
        assert_eq!(flat.band, Band::default());
        assert!(!flat.capped);
        // band moves twice the knob dB (PocketFx190byTests.inc: +6 shown -> +12 dB at centre)
        let peak = cookbook_band(1, 440.0, 6.0, tuned_eq_octaves(0.3), w);
        assert_eq!(peak.band.kind, BandKind::Peak);
        assert!((peak.band.db - 12.0).abs() < 1e-12);
        assert!((peak.band.q - peak_q(tuned_eq_octaves(0.3), w)).abs() < 1e-12);
        // beyond +/-18 dB shown*2 caps and reports
        let hot = cookbook_band(0, 110.0, 12.0, 1.1, w);
        assert!(hot.capped && hot.band.db == 18.0 && hot.band.kind == BandKind::LowShelf);
        let hotn = cookbook_band(2, 14080.0, -12.0, 1.1, w);
        assert!(hotn.capped && hotn.band.db == -18.0 && hotn.band.kind == BandKind::HighShelf);
    }

    #[test]
    fn tuned_eq_bands_match_cpp() {
        // PocketFx190byTests.inc: flat -> no bands (non-live); live -> 8 zero-dB bands
        let flat_p = [1.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.0, 0.6];
        let flat = tuned_eq_bands(&flat_p, false);
        assert!(flat.bands.is_empty() && !flat.capped_any);
        let live = tuned_eq_bands(&flat_p, true);
        assert_eq!(live.bands.len(), 8);
        assert_eq!(live.bands[0].kind, BandKind::LowShelf);
        assert_eq!(live.bands[1].kind, BandKind::Peak);
        assert_eq!(live.bands[7].kind, BandKind::HighShelf);
        assert!(live.bands.iter().all(|b| b.db == 0.0));
        // band 3 (index 2) at +6 shown, Tuning A: centre 440 Hz, +12 dB
        let p = [1.0, 0.5, 0.5, 0.75, 0.5, 0.5, 0.5, 0.5, 0.5, 9.0 / 11.0, 0.3];
        let m = tuned_eq_bands(&p, false);
        assert_eq!(m.bands.len(), 1);
        assert!((m.bands[0].hz - 440.0).abs() < 1e-9 && (m.bands[0].db - 12.0).abs() < 1e-9);
        // Tuning C moves it to 261.6256 Hz
        let mut c = p; c[9] = 0.0;
        let mc = tuned_eq_bands(&c, false);
        assert!((mc.bands[0].hz - 261.6256).abs() < 1e-3);
        // shelves: band1 0.75 (+6 shown), band8 0.25 (-6 shown), Bandwidth 0.464 (1.1 octaves): no partials
        let shelves = [1.0, 0.75, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.25, 9.0 / 11.0, 0.464];
        let s = tuned_eq_bands(&shelves, false);
        assert_eq!(s.bands.len(), 2);
        assert!(!s.capped_any && !s.bandwidth_out_of_range);
        assert!((s.bands[0].hz - 110.0).abs() < 1e-9 && (s.bands[0].db - 12.0).abs() < 1e-9);
        assert!((s.bands[1].hz - 14080.0).abs() < 1e-6 && (s.bands[1].db + 12.0).abs() < 1e-9);
        // too narrow / too wide Bandwidth is reported once (190by: 0.2 and 0.9 -> one partial each)
        let mut narrow = shelves; narrow[10] = 0.2;
        assert!(tuned_eq_bands(&narrow, false).bandwidth_out_of_range);
        let mut wide = shelves; wide[10] = 0.9;
        assert!(tuned_eq_bands(&wide, false).bandwidth_out_of_range);
    }

    #[test]
    fn pocket_copy_and_autoduck_legacy_match_cpp() {
        // FlmImport188fTests.inc: Graphic EQ values copied param k+1 -> k; missing values keep defaults
        let p = [1.0, 0.62, 0.5, 0.3, 0.5, 0.71, 0.5, 0.5, 0.66];
        let copied = pocket_copy(&p, &[0.0; 8]);
        assert_eq!(copied, &[0.62, 0.5, 0.3, 0.5, 0.71, 0.5, 0.5, 0.66][..]);
        let def = pocket_copy(&[1.0], &[0.25, -1.0, 2.0]);
        assert_eq!(def, vec![0.25, 0.0, 1.0]); // defaults kept, then clamped 0..1
        assert_eq!(pocket_module(7), Some(("FL Studio Mobile: Graphic EQ", "pocketGraphicEq")));
        assert_eq!(pocket_module(30).map(|x| x.1), Some("parametricEq"));
        assert_eq!(pocket_module(99), None);
        assert_eq!(trance_delay_input_pan(&[]), 1.0);
        assert_eq!(trance_delay_input_pan(&[0]), 0.0);
        assert_eq!(trance_delay_input_pan(&[7]), 1.0);
        // "Pump": Ducking 0.8977 -> depth Ducking^4 (sqrt = 0.8977^2), Time 1, Shift .5, Hold/Shape 0
        let a = autoduck_legacy_params(&[1.0, 0.8977, 0.1, 0.49]);
        assert!(((a[0] as f64).sqrt() - 0.8977f64 * 0.8977).abs() < 1e-6);
        assert_eq!(&a[1..], &[0.1, 0.49, 1.0, 0.5, 0.0, 0.0][..]);
        let d = autoduck_legacy_params(&[1.0]);
        assert!((d[1] - 0.1).abs() < 1e-7 && (d[2] - 0.501).abs() < 1e-7);
    }

    #[test]
    fn pitcher_laws_match_cpp() {
        // FlmImport190deTests.inc: mask C D E G A, Speed .5, Pitch .71 (+5), Mix .8, BYP on E (index 14)
        let mut p = vec![0.0; 23];
        p[0] = 1.0; p[1] = 0.5; p[2] = 0.71; p[3] = 0.5; p[7] = 0.5; p[9] = 0.8; p[14] = 1.0;
        let mask = [1u8, 0, 1, 0, 1, 0, 0, 1, 0, 1, 0, 0];
        let a = pitcher(&p, &mask);
        assert_eq!(a.allowed, 661); // C,D,E,G,A bits 0,2,4,7,9
        assert!((a.retune - 0.32646).abs() < 1e-4); // tau 42.63 ms
        assert!((a.transpose - 17.0 / 24.0).abs() < 1e-6 && (a.mix - 0.8).abs() < 1e-6);
        assert!(a.bypass[4] && !a.bypass[0] && !a.correction_zero);
        assert!((a.reference - 0.5).abs() < 1e-6 && a.cents == 0);
        // no mask saved: C major default 0x0AB5
        assert_eq!(pitcher_allowed(&[]), 0x0AB5);
        assert_eq!(pitcher_allowed(&[1, 1]), 0x0AB5);
        // instant speed from 0.99; transpose truncation toward zero
        assert_eq!(pitcher_retune(0.995), 0.0);
        assert_eq!(pitcher_transpose(0.5), 0.5);
        assert_eq!(pitcher_cents(0.0), -50);
        // fine tune folds into A4: +50 cents at centre -> 440*2^(50/1200), reference past centre
        let a4 = pitcher_a4(0.5, 50);
        assert_eq!(pitcher_reference(a4), 1.0); // 452.8 Hz clamps to the top of 430…450
        assert_eq!(pitcher_reference(440.0), 0.5);
        assert_eq!(pitcher_reference(400.0), 0.0);
        assert_eq!(pitcher_reference(500.0), 1.0);
        // Bypass snapping (param 22) zeroes correction; empty mask zeroes it too
        let mut q = p.clone(); q[22] = 1.0;
        assert!(pitcher(&q, &mask).correction_zero);
        assert!(pitcher(&p, &[0u8; 12]).correction_zero);
        // formant: preserve on + shift off centre -> wide + partial, in C++ push order
        let mut r = p.clone(); r[4] = 1.0; r[5] = 0.9; r[8] = 0.5; r[3] = 0.6;
        let fr = pitcher(&r, &mask);
        assert!(fr.wide_formant && fr.formant_preserve == 1.0);
        assert_eq!(fr.partial, vec![
            "FL Studio Mobile: Pitcher formant shift (LYNX Tune's formant shift)",
            "FL Studio Mobile: Pitcher fine tune (on the reference pitch)",
            "FL Studio Mobile: Pitcher Stability (not reproduced)",
            "FL Studio Mobile: Pitcher (LYNX Tune's detector and shifter)"]);
    }

    #[test]
    fn pitcher2_laws_match_cpp() {
        // FlmImport190deTests.inc defaults: C minor, Speed .25, Formant Mode 0 (= preserve on)
        let mut p2 = vec![0.0; 27]; p2[0] = 1.0;
        for k in [1, 3, 4, 6, 8, 9, 11] { p2[k] = 1.0; }
        p2[13] = 0.25; p2[17] = 0.5; p2[18] = 1.0; p2[19] = 0.5; p2[22] = 1.0; p2[23] = 0.5;
        let b = pitcher2(&p2);
        assert_eq!(b.allowed & 0b111, 0b101); // note C on, C# off, D on
        assert_eq!(b.allowed >> 11, 0); // B off (index 11 is param 12? bits: params 1..12 -> bits 0..11; p2[11]=1 sets bit 10)
        assert!(b.formant_preserve == 1.0 && !b.wide_formant);
        assert!((b.tolerance_cents - 0.55).abs() < 1e-6 && b.mix == 1.0);
        assert!((b.retune - 0.3738).abs() < 2e-3);
        assert!(((-24.0 + 48.0 * b.output_trim as f64) - (-3.0103)).abs() < 1e-3);
        // defaults when params are absent: C minor 0x05AD
        assert_eq!(pitcher2_allowed(&[]), 0x05AD);
        // Flm190jvTests.inc: only D allowed -> C,C# up (0.5); D 0; E..B down (1.0);
        // Speed retune times: 1->9ms, .5->12.08, .25->55.9, .1->200.2, 0->400
        let mut m = vec![0.0; 27]; m[0] = 1.0; m[3] = 1.0;
        for (speed, ms) in [(1.0f32, 9.0f64), (0.5, 12.08), (0.25, 55.9), (0.1, 200.2), (0.0, 400.0)] {
            m[13] = speed;
            let mm = pitcher2(&m);
            let retune_ms = 400.0 * mm.retune as f64 * mm.retune as f64;
            assert!((retune_ms - ms).abs() < 0.01 * ms + 0.05, "speed {speed}: {retune_ms} vs {ms}");
            assert_eq!(mm.note_dirs[0], 0.5); assert_eq!(mm.note_dirs[1], 0.5); assert_eq!(mm.note_dirs[2], 0.0);
            assert!(mm.note_dirs[3..].iter().all(|d| *d == 1.0));
        }
        // C,E,A allowed: D and F#..G# both sides (0), A#/B below only (1)
        let mut m2 = vec![0.0; 27]; m2[0] = 1.0; m2[1] = 1.0; m2[5] = 1.0; m2[10] = 1.0;
        let dirs = pitcher2_note_dirs(pitcher2_allowed(&m2));
        assert_eq!(dirs[2], 0.0); assert_eq!(dirs[7], 0.0); assert_eq!(dirs[10], 1.0); assert_eq!(dirs[11], 1.0);
        // inverted formant flag + humanize/vibrato partials
        let mut m3 = m2.clone(); m3[16] = 1.0; m3[20] = 0.5; m3[24] = 0.5;
        let b3 = pitcher2(&m3);
        assert_eq!(b3.formant_preserve, 0.0);
        assert_eq!(b3.partial.len(), 3);
    }

    #[test]
    fn wrapper_laws_match_cpp() {
        assert!(wrapper_enabled(&[1.0]));
        assert!(!wrapper_enabled(&[0.0]));
        assert!(wrapper_enabled(&[])); // default 1.0
        assert_eq!(wrapper_mix(&[0.5, 0.25]), 0.25);
        assert_eq!(wrapper_mix(&[]), 1.0);
        assert_eq!(wrapper_mix(&[0.5, 2.0]), 1.0);
        assert_eq!(wrapper_post_db(&[0.5]), 0.0);
        assert_eq!(wrapper_post_db(&[1.0]), 20.0);
        assert_eq!(wrapper_post_db(&[]), 0.0);
        assert!(!wet_pan_unsupported(&[0.5, 1.0, 0.5]));
        assert!(wet_pan_unsupported(&[0.5, 1.0, 0.9]));
        // utility folds post gain: 0.5 param + 0 dB stays; +24 dB is the cap edge (not beyond)
        assert_eq!(post_gain_utility(0.5, 0.0), (0.5, false));
        assert_eq!(post_gain_utility(0.5, 24.0), (1.0, false));
        assert_eq!(post_gain_utility(0.5, 30.0), (1.0, true));
        assert_eq!(post_gain_utility(0.5, -30.0), (0.0, true));
        // parallel container: mix<1, not live, no side input, >1 slots or post gain
        assert_eq!(parallel_branch(0.5, 0.0, false, false, 1), None);
        assert_eq!(parallel_branch(0.5, 6.0, false, false, 1).map(|g| g.0), Some(0.5));
        let wet = parallel_branch(0.5, 6.0, false, false, 2).unwrap().1;
        assert!((wet as f64 - 0.5 * (10.0f64).powf(6.0 / 20.0)).abs() < 1e-6);
        assert_eq!(parallel_branch(0.5, 6.0, true, false, 2), None);
        assert_eq!(parallel_branch(0.5, 6.0, false, true, 2), None);
        assert_eq!(parallel_branch(1.0, 6.0, false, false, 2), None);
        assert_eq!(parallel_branch(0.5, 0.0, false, false, 0), None);
    }

    #[test]
    fn retune_law() {
        assert_eq!(retune_value(0.0), 0.0);
        assert_eq!(retune_value(400.0), 1.0);
        assert_eq!(retune_value(1000.0), 1.0);
        assert!((retune_value(100.0) - 0.5).abs() < 1e-6);
    }
}
