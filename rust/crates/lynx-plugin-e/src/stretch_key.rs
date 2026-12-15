//! Port of `stretchRequestKey` / `stretchDeferrable` from `src/core/RackRenderer.cpp` (round 190un, issue #381),
//! with the pure helpers the key is built from: `stretchOptionsOf` / `stretchOptionsKey` /
//! `stretchdetail::preserveDivisionBeats` / `granularTexture` / `stretchBakesPitch` (`src/core/TimeStretch.cpp`),
//! `precompute::variantKey` (`src/core/SamplePrecompute.h`) and `polyedit::stateKey` (`src/core/PolyEdit.cpp`).
//!
//! The key of a deferred stretch render follows everything the stretch depends on, and nothing else: the file,
//! the kind and tempo, the stretch settings, the warp points, the warp-mode settings that render (each in full,
//! see below), the precomputed span the stretch reads and — for an audio clip — the PolyEdit blob. It is a cache /
//! queue key, so its exact text is the behaviour: the numbers are formatted as the C++ does (`|%.17g` pieces,
//! `std::to_string` in the variant key, `%.6g` in the options key).
//!
//! `stretchDeferrable` is the build's other half of the decision: a channel may keep playing its old instrument
//! while the new stretch renders when both sides are the same sample-like channel (a sampler or audio clip with
//! one file, no zones, and not FLM's Slicer / DW Sampler) and the new side asks for a stretch that is not already
//! the one playing. The deferred-render queue itself (`core/StretchDefer.h`) stays the engine's.

use lynx_core::song::channel::{ChannelDef, InstrumentKind, SamplerSettings};
use lynx_core::song::values::{StretchMethod, WarpModeSettings};

/// A warp mode's settings for one stretch, and how many beats the whole source spans (`StretchOptions`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StretchOptions {
    pub modes: WarpModeSettings,
    pub source_beats: f64,
}

/// `stretchOptionsOf`: a sampler's stretch options are its warp modes and its stretch beats.
pub fn stretch_options_of(sampler: &SamplerSettings) -> StretchOptions {
    StretchOptions { modes: sampler.warp_modes.clone(), source_beats: sampler.stretch_beats as f64 }
}

/// `stretchdetail::preserveDivisionBeats`: the note value of Preserve index 0..5 in beats (1 bar = 4 beats …
/// 1/32 = 0.125); 0 for Transients (and anything out of range).
pub fn preserve_division_beats(preserve: i32) -> f64 {
    const BEATS: [f64; 6] = [4.0, 2.0, 1.0, 0.5, 0.25, 0.125];
    if (0..6).contains(&preserve) {
        BEATS[preserve as usize]
    } else {
        0.0
    }
}

/// Round 190ik: whether Texture renders with the granular engine (warpLaw Measured).
fn granular_texture(method: StretchMethod, modes: &WarpModeSettings) -> bool {
    method == StretchMethod::Texture && modes.warp_law >= WarpModeSettings::WARP_LAW_MEASURED
}

/// `stretchBakesPitch`: whether `method` with `modes` renders a transposition offline — Beats always, and under
/// warpLaw Measured the granular Texture and Complex Pro (with its formants kept). Every other mode ignores
/// `semitones` (the voice shifts in real time). (The same law as `SamplerSettings::bakes_pitch`, on the method
/// and modes alone.)
pub fn stretch_bakes_pitch(method: StretchMethod, modes: &WarpModeSettings) -> bool {
    method == StretchMethod::Beats
        || granular_texture(method, modes)
        || (method == StretchMethod::Complex && modes.complex_pro && modes.warp_law >= WarpModeSettings::WARP_LAW_MEASURED)
}

/// `num` in `stretchOptionsKey`: `%.6g`.
fn num6(v: f64) -> String {
    format_g(v, 6)
}

/// The part of `options` that changes what `method` renders, as text for cache keys: empty when it renders as the
/// defaults do (so every key made before 190fm stays the same).
pub fn stretch_options_key(options: &StretchOptions, method: StretchMethod) -> String {
    let d = WarpModeSettings::default();
    let o = &options.modes;
    let mut key = String::new();
    if method == StretchMethod::Beats {
        if o.beats_law == WarpModeSettings::BEATS_LAW_CLASSIC {
            // (round 190gx: the law before 190gx)
            key += "|classic";
        } else if o.beats_law >= WarpModeSettings::BEATS_LAW_PITCH_AWARE {
            // (round 190ik; Measured keeps its keys)
            key += "|pa";
        }
        if o.beats_preserve != d.beats_preserve && preserve_division_beats(o.beats_preserve as i32) > 0.0 {
            key += &format!("|bp{}@{}", o.beats_preserve as i32, num6(options.source_beats));
        }
        let beats_loop = (o.beats_loop as i32).min(2);
        if beats_loop != d.beats_loop as i32 {
            key += &format!("|bl{beats_loop}");
        }
        if o.beats_envelope.clamp(0.0, 100.0) < 100.0 {
            key += &format!("|be{}", num6(o.beats_envelope as f64));
        }
    } else if method == StretchMethod::Tones && o.tones_grain != d.tones_grain {
        key += &format!("|tg{}", num6(o.tones_grain as f64));
    } else if granular_texture(method, o) {
        // (round 190ik: the granular engine, its grain and flux always count)
        key += &format!("|gx{}f{}", num6(o.texture_grain as f64), num6(o.texture_flux as f64));
    } else if method == StretchMethod::Texture && o.texture_grain != d.texture_grain {
        key += &format!("|xg{}", num6(o.texture_grain as f64));
    } else if method == StretchMethod::Complex && stretch_bakes_pitch(method, o) {
        // Complex Pro (round 190ik; its transposition is keyed by the caller)
        key += &format!("|pro{},{}", num6(o.pro_formants as f64), num6(o.pro_envelope as f64));
    }
    key
}

/// `precompute::variantKey`: what makes two precomputed spans of one file the same (the stretch cache's key for a
/// stretched span). Each number is `std::to_string(v)` — `%f`, six places — followed by a comma.
pub fn variant_key(s: &SamplerSettings, whole_region: bool) -> String {
    let p = &s.precompute;
    let mut k = String::new();
    let add = |k: &mut String, v: f64| {
        *k += &to_string_f(v);
        *k += ",";
    };
    add(&mut k, if whole_region { 0.0 } else { s.region_start as f64 });
    add(&mut k, if whole_region { 1.0 } else { s.region_end as f64 });
    let values: [f64; 23] = [
        s.reverse as i32 as f64,
        s.use_loop_points as i32 as f64,
        p.remove_dc as i32 as f64,
        p.normalize as i32 as f64,
        p.reverse_polarity as i32 as f64,
        p.fade_stereo as i32 as f64,
        p.swap_stereo as i32 as f64,
        p.fade_in as f64,
        p.fade_out as f64,
        p.crossfade as f64,
        p.trim as f64,
        p.ping_pong as i32 as f64,
        p.boost as f64,
        p.eq as f64,
        p.ring_mix as f64,
        p.ring_freq as f64,
        p.stereo_delay as f64,
        p.cutoff as f64,
        p.resonance as f64,
        p.reverb as f64,
        p.reverb_type as f64,
        p.pogo as f64,
        p.clip as i32 as f64,
    ];
    for v in values {
        add(&mut k, v);
    }
    for &v in &s.fl_channel {
        add(&mut k, v as f64);
    }
    if s.has_loop_override() {
        // (round 190dh; absent otherwise, so the keys of older spans stay as they were)
        k += "L";
        add(&mut k, s.loop_start as f64);
        add(&mut k, s.loop_end as f64);
    }
    k
}

/// The FNV hash of `PolyEdit.cpp`'s anonymous-namespace `fnv` (the constants as written there).
fn fnv(blob: &[u8]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for &c in blob {
        h = (h ^ c as u64).wrapping_mul(1099511628211);
    }
    h
}

/// `polyedit::stateKey`: the cache key of a PolyEdit blob, `pe%016llx` of its FNV hash; empty for an empty blob.
pub fn polyedit_state_key(blob: &[u8]) -> String {
    if blob.is_empty() {
        return String::new();
    }
    format!("pe{:016x}", fnv(blob))
}

/// `flmslicer::isChannel` (`core/FlmSlicer.h/.cpp`): a sampler channel carrying the Slicer marker in its model
/// params (marker, sensitivity, first key, then the 7 params).
fn flm_slicer_is_channel(c: &ChannelDef) -> bool {
    c.instrument == InstrumentKind::Sampler && c.model_params.len() >= 3 + 7 && c.model_params[0] == 1902.0
}

/// `flmdw::isChannel` (`core/FlmDwSampler.h/.cpp`): a sampler channel carrying the DW Sampler marker in its model
/// params (marker, PB range, smooth attack, then the 34 module values).
fn flm_dw_is_channel(c: &ChannelDef) -> bool {
    c.instrument == InstrumentKind::Sampler && c.model_params.len() >= 3 + 34 && c.model_params[0] == 1901.0
}

/// `stretchRequestKey`: the key under which a channel's stretch render is asked for (and recognised when ready).
/// An audio clip's span is the whole file (`regionStart` / `regionEnd` forced to 0 / 1) and its PolyEdit blob
/// counts; every warp-mode setting counts too, not only those `stretch_options_key` keeps — a key a little too
/// fine only costs a render.
pub fn stretch_request_key(channel: &ChannelDef, bpm: f64) -> String {
    let s = &channel.sampler;
    let mut key = channel.sample_path.clone();
    let add = |key: &mut String, v: f64| {
        *key += &format!("|{}", format_g(v, 17));
    };
    add(&mut key, channel.instrument as i32 as f64);
    add(&mut key, bpm);
    add(&mut key, s.stretch_beats as f64);
    add(&mut key, s.stretch_method as i32 as f64);
    add(&mut key, s.stretch_pitch as f64);
    add(&mut key, s.warp.len() as f64);
    for w in &s.warp {
        add(&mut key, w.seconds);
        add(&mut key, w.beats);
    }
    key += &stretch_options_key(&stretch_options_of(s), s.stretch_method);
    // (the warp modes' every setting, not only those stretch_options_key keeps: a key a little too fine only
    // costs a render)
    let m = &s.warp_modes;
    for v in [
        m.warp_law as f64,
        m.beats_law as f64,
        m.beats_preserve as f64,
        m.beats_loop as f64,
        m.beats_envelope as f64,
        m.tones_grain as f64,
        m.texture_grain as f64,
        m.texture_flux as f64,
        m.complex_pro as i32 as f64,
        m.pro_formants as f64,
        m.pro_envelope as f64,
    ] {
        add(&mut key, v);
    }
    let audio_clip = channel.instrument == InstrumentKind::AudioClip;
    let mut span = s.clone();
    if audio_clip {
        span.region_start = 0.0;
        span.region_end = 1.0;
    }
    key += "|";
    key += &variant_key(&span, audio_clip);
    if audio_clip {
        key += "|";
        key += &polyedit_state_key(&channel.poly_edit);
    }
    key
}

/// `stretchDeferrable`: whether the channel may keep its previous instrument while the new stretch renders.
/// (Before: its own stretch, or none — keep pitch turned on by Auto-warp or a stretch mode; now: a stretch to
/// render.)
pub fn stretch_deferrable(before: &ChannelDef, now: &ChannelDef) -> bool {
    fn sample_like(c: &ChannelDef) -> bool {
        (c.instrument == InstrumentKind::Sampler || c.instrument == InstrumentKind::AudioClip)
            && c.zones.is_empty()
            && !c.sample_path.is_empty()
            && !flm_slicer_is_channel(c)
            && !flm_dw_is_channel(c)
    }
    sample_like(before)
        && sample_like(now)
        && now.sampler.keep_pitch
        && now.sampler.stretch_beats > 0.0
        && (!before.sampler.keep_pitch || before.sampler.stretch_beats > 0.0)
        && before.instrument == now.instrument
        && before.sample_path == now.sample_path
}

/// C `printf` `%.*g` with the default (no `#`) flag: `precision` significant digits, trailing zeros removed;
/// fixed notation when the decimal exponent `X` satisfies `-4 <= X < precision`, exponential (at least two
/// exponent digits) otherwise. Rust's fixed-precision formatting supplies the correctly rounded digits.
fn format_g(v: f64, precision: usize) -> String {
    if v.is_nan() {
        return if v.is_sign_negative() { "-nan" } else { "nan" }.to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let p = precision.max(1);
    // `p` significant digits in scientific form: `d.dddde<exp>` (Rust writes no `+` and no leading zero).
    let sci = format!("{:.*e}", p - 1, v);
    let (mantissa, exp) = sci.split_once('e').expect("scientific form has an exponent");
    let exp: i32 = exp.parse().expect("exponent is an integer");
    let (negative, mantissa) = match mantissa.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, mantissa),
    };
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let sign = if negative { "-" } else { "" };
    let prec = p as i32;
    if prec > exp && exp >= -4 {
        // Fixed notation: the point sits after `exp + 1` digits.
        let int_digits = exp + 1;
        let body = if int_digits <= 0 {
            let zeros = "0".repeat((-int_digits) as usize);
            format!("0.{zeros}{digits}")
        } else if (int_digits as usize) >= digits.len() {
            let zeros = "0".repeat(int_digits as usize - digits.len());
            format!("{digits}{zeros}")
        } else {
            let (int_part, frac) = digits.split_at(int_digits as usize);
            format!("{int_part}.{frac}")
        };
        format!("{sign}{body}")
    } else {
        let rest = &digits[1..];
        let mantissa = if rest.is_empty() {
            digits.clone()
        } else {
            format!("{}.{}", &digits[..1], rest)
        };
        format!("{sign}{mantissa}e{}{:02}", if exp < 0 { "-" } else { "+" }, exp.abs())
    }
}

/// C++ `std::to_string(double)`: `printf` `%f` — six places after the point, `inf` / `nan` words.
fn to_string_f(v: f64) -> String {
    if v.is_nan() {
        return if v.is_sign_negative() { "-nan" } else { "nan" }.to_string();
    }
    format!("{v:.6}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::SampleZone;
    use lynx_core::song::values::{SamplePrecompute, WarpPoint};

    /// The channel of `stretch190un_request_key` (tests/StretchDefer190unTests.inc).
    fn request_channel() -> ChannelDef {
        let mut c = ChannelDef {
            instrument: InstrumentKind::AudioClip,
            sample_path: "/a.wav".to_string(),
            ..ChannelDef::default()
        };
        c.sampler.keep_pitch = true;
        c.sampler.stretch_beats = 8.0;
        c.sampler.warp = vec![
            WarpPoint { seconds: 0.0, beats: 0.0 },
            WarpPoint { seconds: 4.0, beats: 8.0 },
        ];
        c
    }

    #[test]
    fn the_request_key_is_the_cpp_text_for_the_test_channel() {
        // Pinning the whole string pins each format: |%.17g pieces, the (empty) options key for General, the
        // warp modes in full, the %f variant key of the whole-file span and the empty PolyEdit state key.
        let c = request_channel();
        let expected = concat!(
            "/a.wav|6|120|8|0|0|2|0|0|4|8",
            "|1|2|6|2|100|30|65|25|0|100|128",
            "|0.000000,1.000000,",
            "0.000000,1.000000,0.000000,0.000000,0.000000,0.000000,0.000000,", // reverse, loop, removeDc..swapStereo
            "0.000000,0.000000,0.000000,0.000000,0.000000,0.000000,",         // fadeIn, fadeOut, crossfade, trim, pingPong, boost
            "128.000000,0.000000,128.000000,2048.000000,1024.000000,",       // eq, ringMix, ringFreq, stereoDelay, cutoff
            "0.000000,0.000000,1.000000,256.000000,0.000000,",                // resonance, reverb, reverbType, pogo, clip
            "|",
        );
        assert_eq!(stretch_request_key(&c, 120.0), expected);
    }

    #[test]
    fn the_request_key_follows_the_cpp_test() {
        // tests/StretchDefer190unTests.inc `stretch190un_request_key`
        let c = request_channel();
        let base = stretch_request_key(&c, 120.0);
        assert_eq!(stretch_request_key(&c, 120.0), base);
        assert_ne!(stretch_request_key(&c, 120.5), base);

        // the channel's name and volume are not part of a render
        let mut d = c.clone();
        d.name = "other name".to_string();
        d.volume = 0.3;
        assert_eq!(stretch_request_key(&d, 120.0), base);

        let mut d = c.clone();
        d.sampler.warp[1].beats = 8.5;
        assert_ne!(stretch_request_key(&d, 120.0), base);

        let mut d = c.clone();
        d.sampler.stretch_method = StretchMethod::Beats;
        assert_ne!(stretch_request_key(&d, 120.0), base);

        // a warp-mode setting counts even where stretch_options_key keeps nothing for the method
        let mut d = c.clone();
        d.sampler.warp_modes.tones_grain = 50.0;
        assert_ne!(stretch_request_key(&d, 120.0), base);

        let mut d = c.clone();
        d.sampler.precompute.normalize = true;
        assert_ne!(stretch_request_key(&d, 120.0), base);
    }

    #[test]
    fn a_sampler_keys_its_region_and_loop_and_no_polyedit() {
        let mut c = request_channel();
        c.instrument = InstrumentKind::Sampler; // 5, and not the whole-file span
        c.sampler.region_start = 0.25;
        c.sampler.region_end = 0.75;
        let key = stretch_request_key(&c, 120.0);
        assert!(key.starts_with("/a.wav|5|"));
        // the region as set (not forced to 0..1), followed by reverse / useLoopPoints (defaults 0 / 1)
        assert!(key.contains("|0.250000,0.750000,0.000000,1.000000,"), "{key}");
        // no PolyEdit state key for a sampler, even with a blob
        c.poly_edit = vec![1, 2, 3];
        assert!(!stretch_request_key(&c, 120.0).contains("pe"));
        // a loop override is keyed after the span (round 190dh)
        assert!(!key.contains('L'));
        c.sampler.loop_start = 10;
        c.sampler.loop_end = 20;
        let key = stretch_request_key(&c, 120.0);
        assert!(key.contains(",L10.000000,20.000000,"), "{key}");
        // an audio clip's key carries the PolyEdit blob's state key
        c.instrument = InstrumentKind::AudioClip;
        c.poly_edit = b"pe".to_vec();
        assert!(stretch_request_key(&c, 120.0).ends_with("|pe9be55600c68b7ce4"));
    }

    #[test]
    fn stretch_deferrable_follows_the_cpp_test() {
        // tests/StretchDefer190unTests.inc `stretch190un_request_key`, second half
        let c = request_channel();
        assert!(stretch_deferrable(&c, &c));

        let mut d = c.clone();
        d.sampler.keep_pitch = false;
        assert!(!stretch_deferrable(&c, &d)); // keep pitch turned off: nothing to render, built at once
        assert!(stretch_deferrable(&d, &c)); // turned on — Auto-warp: its first stretch renders meanwhile

        d.sampler.keep_pitch = true;
        d.sampler.stretch_beats = 0.0;
        assert!(!stretch_deferrable(&d, &c)); // kept its pitch with no Time: not this path

        let mut d = c.clone();
        d.sample_path = "/b.wav".to_string();
        assert!(!stretch_deferrable(&c, &d));
    }

    #[test]
    fn stretch_deferrable_needs_a_sample_like_pair() {
        let c = request_channel();
        // a different instrument kind on one side is not deferrable (before/now must be the same kind)
        let mut sampler = c.clone();
        sampler.instrument = InstrumentKind::Sampler;
        assert!(stretch_deferrable(&sampler, &sampler));
        assert!(!stretch_deferrable(&c, &sampler));
        assert!(!stretch_deferrable(&sampler, &c));

        // zones, no file, a non-sample kind, or nothing to stretch on the new side: never
        let mut zoned = c.clone();
        zoned.zones.push(SampleZone::default());
        assert!(!stretch_deferrable(&zoned, &zoned));
        let mut no_file = c.clone();
        no_file.sample_path.clear();
        assert!(!stretch_deferrable(&no_file, &no_file));
        let mut synth = c.clone();
        synth.instrument = InstrumentKind::Synth;
        assert!(!stretch_deferrable(&synth, &synth));
        let mut no_stretch = c.clone();
        no_stretch.sampler.stretch_beats = 0.0;
        assert!(!stretch_deferrable(&c, &no_stretch));
        assert!(!stretch_deferrable(&no_stretch, &no_stretch));
        // FLM's Slicer and DW Sampler channels have engines of their own: never deferrable
        for (marker, len) in [(1902.0f32, 10usize), (1901.0f32, 37usize)] {
            let mut flm = sampler.clone();
            flm.model_params = vec![0.0; len];
            flm.model_params[0] = marker;
            assert!(!stretch_deferrable(&flm, &flm), "marker {marker}");
            // one param short of the marker's block: a plain sampler again
            flm.model_params.pop();
            assert!(stretch_deferrable(&flm, &flm), "marker {marker} short");
        }
    }

    #[test]
    fn the_options_key_beats_law_and_grid() {
        let opts = |modes: WarpModeSettings| StretchOptions { modes, source_beats: 8.0 };
        // the PitchAware default keys "|pa"; Classic "|classic"; Measured nothing (round 190gx/190ik)
        assert_eq!(stretch_options_key(&opts(WarpModeSettings::default()), StretchMethod::Beats), "|pa");
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { beats_law: WarpModeSettings::BEATS_LAW_CLASSIC, ..Default::default() }),
                StretchMethod::Beats
            ),
            "|classic"
        );
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { beats_law: WarpModeSettings::BEATS_LAW_MEASURED, ..Default::default() }),
                StretchMethod::Beats
            ),
            ""
        );
        // Preserve: a grid division keys with the source beats; Transients (the default) does not
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { beats_preserve: 0, ..Default::default() }),
                StretchMethod::Beats
            ),
            "|pa|bp0@8"
        );
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { beats_preserve: 5, ..Default::default() }),
                StretchMethod::Beats
            ),
            "|pa|bp5@8"
        );
        // an out-of-range preserve has no division: no key either
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { beats_preserve: 99, ..Default::default() }),
                StretchMethod::Beats
            ),
            "|pa"
        );
        // Loop keys only below the default (values are clamped at the default of 2)
        assert_eq!(
            stretch_options_key(&opts(WarpModeSettings { beats_loop: 0, ..Default::default() }), StretchMethod::Beats),
            "|pa|bl0"
        );
        assert_eq!(
            stretch_options_key(&opts(WarpModeSettings { beats_loop: 5, ..Default::default() }), StretchMethod::Beats),
            "|pa"
        );
        // Envelope keys below 100 (the clamped value decides; the raw one is printed)
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { beats_envelope: 50.0, ..Default::default() }),
                StretchMethod::Beats
            ),
            "|pa|be50"
        );
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { beats_envelope: 150.0, ..Default::default() }),
                StretchMethod::Beats
            ),
            "|pa"
        );
    }

    #[test]
    fn the_options_key_tones_texture_and_complex_pro() {
        let opts = |modes: WarpModeSettings| StretchOptions { modes, source_beats: 8.0 };
        // Tones: only a non-default grain
        assert_eq!(stretch_options_key(&opts(WarpModeSettings::default()), StretchMethod::Tones), "");
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { tones_grain: 50.0, ..Default::default() }),
                StretchMethod::Tones
            ),
            "|tg50"
        );
        // Texture under Measured: the granular grain and flux always count, defaults included (round 190ik)
        assert_eq!(
            stretch_options_key(&opts(WarpModeSettings::default()), StretchMethod::Texture),
            "|gx65f25"
        );
        // Texture Classic: only a non-default grain
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { warp_law: WarpModeSettings::WARP_LAW_CLASSIC, ..Default::default() }),
                StretchMethod::Texture
            ),
            ""
        );
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings {
                    warp_law: WarpModeSettings::WARP_LAW_CLASSIC,
                    texture_grain: 100.0,
                    ..Default::default()
                }),
                StretchMethod::Texture
            ),
            "|xg100"
        );
        // Complex Pro keys its formants and envelope only when it renders a transposition (round 190ik)
        assert_eq!(stretch_options_key(&opts(WarpModeSettings::default()), StretchMethod::Complex), "");
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings { complex_pro: true, ..Default::default() }),
                StretchMethod::Complex
            ),
            "|pro100,128"
        );
        assert_eq!(
            stretch_options_key(
                &opts(WarpModeSettings {
                    complex_pro: true,
                    warp_law: WarpModeSettings::WARP_LAW_CLASSIC,
                    ..Default::default()
                }),
                StretchMethod::Complex
            ),
            ""
        );
        // General and Mono key nothing of the modes
        for method in [StretchMethod::General, StretchMethod::Mono] {
            assert_eq!(
                stretch_options_key(
                    &opts(WarpModeSettings { tones_grain: 50.0, texture_grain: 50.0, ..Default::default() }),
                    method
                ),
                ""
            );
        }
        // stretch_bakes_pitch is the same law (Beats always; Texture granular; Complex Pro under Measured)
        let measured = WarpModeSettings::default();
        assert!(stretch_bakes_pitch(StretchMethod::Beats, &measured));
        assert!(stretch_bakes_pitch(StretchMethod::Texture, &measured));
        assert!(stretch_bakes_pitch(
            StretchMethod::Complex,
            &WarpModeSettings { complex_pro: true, ..Default::default() }
        ));
        assert!(!stretch_bakes_pitch(StretchMethod::Complex, &measured));
        assert!(!stretch_bakes_pitch(StretchMethod::Tones, &measured));
        assert!(!stretch_bakes_pitch(
            StretchMethod::Texture,
            &WarpModeSettings { warp_law: WarpModeSettings::WARP_LAW_CLASSIC, ..Default::default() }
        ));
    }

    #[test]
    fn preserve_divisions_and_the_options_of_a_sampler() {
        assert_eq!(preserve_division_beats(0), 4.0);
        assert_eq!(preserve_division_beats(1), 2.0);
        assert_eq!(preserve_division_beats(2), 1.0);
        assert_eq!(preserve_division_beats(3), 0.5);
        assert_eq!(preserve_division_beats(4), 0.25);
        assert_eq!(preserve_division_beats(5), 0.125);
        assert_eq!(preserve_division_beats(6), 0.0); // Transients
        assert_eq!(preserve_division_beats(-1), 0.0);
        assert_eq!(preserve_division_beats(99), 0.0);

        let c = request_channel();
        let options = stretch_options_of(&c.sampler);
        assert_eq!(options.modes, c.sampler.warp_modes);
        assert_eq!(options.source_beats, 8.0);
    }

    #[test]
    fn the_variant_key_lists_the_precompute_in_order() {
        let mut s = SamplerSettings::default();
        s.region_start = 0.5;
        s.region_end = 0.25;
        s.reverse = true;
        s.use_loop_points = false;
        s.fl_channel = vec![3, -1];
        s.precompute = SamplePrecompute {
            remove_dc: true,
            fade_in: 256,
            boost: 12,
            clip: true,
            ..SamplePrecompute::default()
        };
        let key = variant_key(&s, false);
        // region, then the effects in the C++ list's order (bools as 0/1, raw FL ints as-is)
        assert!(key.starts_with("0.500000,0.250000,1.000000,0.000000,1.000000,"), "{key}");
        assert!(key.contains(",256.000000,"), "fadeIn: {key}");
        assert!(key.contains(",12.000000,"), "boost: {key}");
        assert!(key.ends_with("1.000000,3.000000,-1.000000,"), "clip then flChannel: {key}");
        // whole region forces 0..1 regardless of the region
        assert!(variant_key(&s, true).starts_with("0.000000,1.000000,"));
        // a loop override appends "L" and the two loop points, after the flChannel entries
        s.loop_start = 0;
        s.loop_end = 0;
        assert!(variant_key(&s, false).ends_with("3.000000,-1.000000,L0.000000,0.000000,"));
        // an inverted loop is no override
        s.loop_end = -1;
        assert!(!variant_key(&s, false).contains('L'));
    }

    #[test]
    fn the_polyedit_state_key_is_the_fnv_hex() {
        assert_eq!(polyedit_state_key(&[]), "");
        assert_eq!(polyedit_state_key(b"a"), "pe44bd8ad473cd9906");
        assert_eq!(polyedit_state_key(b"\x00"), "pe44bd2bd473ccf799");
        assert_eq!(polyedit_state_key(b"hello"), "pe005a0d15131ec7a1");
        assert_eq!(polyedit_state_key(b"hello"), polyedit_state_key(b"hello"));
        assert_ne!(polyedit_state_key(b"hello"), polyedit_state_key(b"hellp"));
    }

    #[test]
    fn the_g_format_is_the_printf_g() {
        // %.6g
        assert_eq!(num6(0.0), "0");
        assert_eq!(num6(-0.0), "-0");
        assert_eq!(num6(1.5), "1.5");
        assert_eq!(num6(100.0), "100");
        assert_eq!(num6(100000.0), "100000");
        assert_eq!(num6(1000000.0), "1e+06");
        assert_eq!(num6(1234567.0), "1.23457e+06");
        assert_eq!(num6(0.0001), "0.0001");
        assert_eq!(num6(0.00001), "1e-05");
        assert_eq!(num6(-2.5e-7), "-2.5e-07");
        assert_eq!(num6(f64::INFINITY), "inf");
        assert_eq!(num6(f64::NAN), "nan");
        // %.17g (the request key's pieces)
        assert_eq!(format_g(120.0, 17), "120");
        assert_eq!(format_g(0.1, 17), "0.10000000000000001");
        assert_eq!(format_g(1.0 / 3.0, 17), "0.33333333333333331");
        assert_eq!(format_g(8.5, 17), "8.5");
        // std::to_string (%f)
        assert_eq!(to_string_f(128.0), "128.000000");
        assert_eq!(to_string_f(-1.5), "-1.500000");
        assert_eq!(to_string_f(f64::NAN), "nan");
    }
}
