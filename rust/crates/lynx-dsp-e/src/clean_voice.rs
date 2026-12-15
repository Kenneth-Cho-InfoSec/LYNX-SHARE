//! Port of `src/core/CleanVoice.h`: LYNX's "Clean voice" chain preset.
//!
//! One button puts a classic vocal clean-up chain at the start of a track's insert:
//! (optional) Quell Denoiser, Facet EQ high-pass, Sentry Gate expander, Hush
//! De-esser and Crest Compressor. Every slot is an ordinary slot named
//! "Clean voice" (`preset_name`), so it can be opened, changed, switched off or
//! removed in the Mixer.
//!
//! The slot defaults are `makeEffectSlot`'s (the effect info defaults, plus the
//! hidden revision parameters a new slot carries in `Effects.cpp`); the Crest
//! parameter indices and laws are the small `dyn::crest` subset the chain reads
//! back (`DynamicsSuite.{h,cpp}`), kept here because `lynx-dsp`'s `crest` module
//! only ports its ratio law and follower steps. The Sentry enable (`sentry::*`),
//! Facet (`facet_eq::*`) and Hush (`hush::*`) laws are `lynx-dsp`'s.
//!
//! The C++ audio test (`bl190ch_clean_voice_cleans_a_noisy_take`) runs the chain
//! through the hosted effect registry, which is not a dependency of this crate;
//! the settings and insert-placement tests are ported here.

use lynx_core::song::mixerops::{effect_rows, remove_effect_keep_rows};
use lynx_core::song::{EffectKind, EffectSlot, Song, MAX_EFFECT_SLOTS};
use lynx_dsp::dynamics_suite::sentry;
use lynx_dsp::effects::EffectInfo;
use lynx_dsp::{facet_eq, hush};

pub const SLOT_NAME: &str = "Clean voice";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub noise_reduction: bool,
}

pub const HIGH_PASS_HZ: f64 = 80.0;
pub const HIGH_PASS_SLOPE: i32 = 12;
pub const EXPANDER_THRESHOLD_DB: f64 = -36.0;
pub const EXPANDER_RATIO: f64 = 2.0;
pub const EXPANDER_RANGE_DB: f64 = 12.0;
pub const EXPANDER_ATTACK_MS: f64 = 2.0;
pub const EXPANDER_HOLD_MS: f64 = 80.0;
pub const EXPANDER_RELEASE_MS: f64 = 220.0;
pub const DE_ESS_HZ: f64 = 6000.0;
pub const DE_ESS_THRESHOLD_DB: f64 = -30.0;
pub const DE_ESS_RANGE_DB: f64 = 6.0;
pub const COMP_THRESHOLD_DB: f64 = -18.0;
pub const COMP_RATIO: f64 = 2.5;
pub const COMP_KNEE_DB: f64 = 12.0;
pub const COMP_ATTACK_MS: f64 = 10.0;
pub const COMP_RELEASE_MS: f64 = 140.0;
pub const COMP_MAKE_UP_DB: f64 = 2.0;
pub const NOISE_AMOUNT: f32 = 0.3;

// --- Crest (`dyn::crest`) subset: indices and the laws the chain sets/reads ---

// the read-back laws are exercised by the tests (and by callers checking settings)
#[allow(dead_code)]
mod crest {
    pub const STYLE: usize = 0;
    pub const THRESHOLD: usize = 1;
    pub const RATIO: usize = 2;
    pub const KNEE: usize = 3;
    pub const ATTACK: usize = 5;
    pub const RELEASE: usize = 6;
    pub const OUTPUT: usize = 37;
    pub const REVISION: usize = 54; // count (52) + busLaw + fetLaw
    pub const STYLES: usize = 11;

    fn lin(v: f32, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (v as f64).clamp(0.0, 1.0)
    }
    fn log_value(ms: f64, lo: f64, hi: f64) -> f32 {
        ((ms.clamp(lo, hi) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32
    }
    pub fn threshold_db(v: f32) -> f64 {
        lin(v, -60.0, 0.0)
    }
    pub fn knee_db(v: f32) -> f64 {
        lin(v, 0.0, 72.0)
    }
    pub fn trim_db(v: f32) -> f64 {
        lin(v, -36.0, 36.0)
    }
    pub fn attack_value(ms: f64) -> f32 {
        log_value(ms, 0.005, 250.0)
    }
    pub fn release_value(ms: f64) -> f32 {
        log_value(ms, 10.0, 2500.0)
    }
    pub fn attack_ms(v: f32) -> f64 {
        0.005 * (250.0f64 / 0.005).powf((v as f64).clamp(0.0, 1.0))
    }
    pub fn release_ms(v: f32) -> f64 {
        10.0 * (2500.0f64 / 10.0).powf((v as f64).clamp(0.0, 1.0))
    }
    /// `styleValue(Style::clean)`: style index 0 of 11.
    pub fn clean_style_value() -> f32 {
        0.0f32 / (STYLES - 1) as f32
    }
    pub fn style_of(v: f32) -> usize {
        ((v.clamp(0.0, 1.0) * (STYLES - 1) as f32).round() as usize).min(STYLES - 1)
    }
}

// --- slot defaults (`makeEffectSlot`: info defaults + hidden revisions) ----

fn slot_from_info(kind: EffectKind, info: &EffectInfo) -> EffectSlot {
    let mut s = EffectSlot::default();
    s.kind = kind;
    for (i, p) in info.params.iter().enumerate() {
        s.params[i] = p.default_value;
    }
    s
}

fn facet_defaults() -> Vec<f32> {
    // `facet::info()` (`FacetEq.cpp`): eight bands, then the global controls.
    let mut d = Vec::with_capacity(117);
    const BAND_HZ: [f64; facet_eq::BANDS] = [50.0, 120.0, 300.0, 700.0, 1500.0, 3500.0, 8000.0, 15000.0];
    for b in 0..facet_eq::BANDS {
        d.push(0.0); // shape off
        d.push(facet_eq::hz_value(BAND_HZ[b]));
        d.push(0.5); // gain
        d.push(0.5); // Q
        d.push(facet_eq::slope_value(12));
    }
    d.push(0.5); // Output
    d.push(0.5); // Gain Scale (index 41 = `scaleParam`)
    d.extend([0.5f32; facet_eq::BANDS]); // ranges
    d.extend([0.75f32; facet_eq::BANDS]); // thresholds: thresholdValue(-20 dB)
    d.extend([0.5f32, 0.5f32, 0.0, 0.0, 0.0, 1.0]); // Attack, Release, Phase, Solo, Detector, Analyzer
    d.extend([0.0f32; facet_eq::BANDS * 2]); // band Bypass / Placement
    d.extend([0.0f32, 0.0, 0.5, 0.0, 0.5, 0.5, 0.75]); // Auto Gain, Invert, Pan, Pan Mode, analyzer range/speed/tilt
    d.push(2.0 / 3.0); // Display Range: displayRangeValue(12 dB)
    d.extend([0.0f32, 0.25]); // Character, Resolution
    d.extend([0.0f32; facet_eq::BANDS]); // Spectral
    d.extend([0.5f32; facet_eq::BANDS]); // Density
    d.extend([0.0f32; facet_eq::BANDS]); // Spectral Tilt
    d.extend([0.0f32, 1.0, 0.0]); // Listen, Target Level, Cut Q Law
    debug_assert_eq!(d.len(), 117);
    d
}

fn crest_defaults() -> [f32; 52] {
    // `dyn::crestInfo()` (`DynamicsSuite.cpp`), indices 0..52.
    [
        0.0, 0.7, 0.6, 0.0, 1.0, 0.68, 0.55, 0.0, 0.0, 0.0, 0.0, // style..max lookahead
        0.0, 0.0, 0.5, 0.5, 0.0, 1.0, 0.0, // character..SC listen
        0.0, 0.30, 0.5, 0.5, 0.125, // SC1
        0.0, 0.575, 0.5, 0.5, 0.125, // SC2
        0.0, 0.80, 0.5, 0.5, 0.125, // SC3
        0.0, 1.0, 1.0, 0.5, 0.5, // oversampling, auto gain, mix, input, output
        0.0, 0.0, 0.0, 0.75, 1.0, // dry, auto threshold, link mode, meter scale, input meter
        0.5, 0.5, // wet/dry pan
        0.0, 0.5, 0.5, 0.1, 0.0, // trigger, sync, rate, length, channel
        0.0, 1.0, // voicing, law
    ]
}

fn make_slot(kind: EffectKind) -> EffectSlot {
    let s = match kind {
        EffectKind::QuellDenoiser => slot_from_info(kind, &crate::voice_tools::quell_info()),
        EffectKind::FacetEq => {
            let mut slot = EffectSlot::default();
            slot.kind = kind;
            for (i, v) in facet_defaults().iter().enumerate() {
                slot.params[i] = *v;
            }
            slot
        }
        EffectKind::SentryGate => {
            let mut slot = EffectSlot::default();
            slot.kind = kind;
            slot.params = sentry::default_params();
            slot.params[sentry::REVISION] = 1.0; // a new Sentry carries the refit (Effects.cpp)
            slot
        }
        EffectKind::HushDeEsser => {
            let mut slot = slot_from_info(kind, &hush::info());
            slot.params[hush::param::TIMING] = 1.0;
            slot.params[hush::param::VOCAL_REVISION] = 1.0;
            slot
        }
        EffectKind::CrestCompressor => {
            let mut slot = EffectSlot::default();
            slot.kind = kind;
            slot.params[..52].copy_from_slice(&crest_defaults());
            slot.params[crest::REVISION] = 1.0;
            slot
        }
        _ => EffectSlot { kind, ..Default::default() },
    };
    debug_assert_eq!(s.kind, kind);
    s
}

/// A value 0..1 whose law gives `wanted` (the law rises or falls steadily over 0..1).
fn value_for(law: impl Fn(f32) -> f64, wanted: f64) -> f32 {
    let mut lo = 0.0f64;
    let mut hi = 1.0f64;
    let rising = law(1.0) >= law(0.0);
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if (law(mid as f32) < wanted) == rising {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (0.5 * (lo + hi)) as f32
}

pub fn chain(options: Options) -> Vec<EffectSlot> {
    let mut out = Vec::new();
    if options.noise_reduction {
        let mut quell = make_slot(EffectKind::QuellDenoiser);
        quell.params[crate::voice_tools::quell::Param::Amount as usize] = NOISE_AMOUNT;
        out.push(quell);
    }
    {
        let mut eq = make_slot(EffectKind::FacetEq);
        eq.params[facet_eq::param(0, 0)] = facet_eq::shape_value(facet_eq::Shape::LowCut);
        eq.params[facet_eq::param(0, 1)] = facet_eq::hz_value(HIGH_PASS_HZ);
        eq.params[facet_eq::param(0, 3)] = facet_eq::q_value(0.71);
        eq.params[facet_eq::param(0, 4)] = facet_eq::slope_value(HIGH_PASS_SLOPE);
        out.push(eq);
    }
    {
        let mut gate = make_slot(EffectKind::SentryGate);
        gate.params[sentry::REVISION] = 0.0; // the chain was tuned before the refit
        gate.params[sentry::STYLE] = sentry::style_value(sentry::Style::Clean);
        gate.params[sentry::THRESHOLD] = value_for(sentry::threshold_db, EXPANDER_THRESHOLD_DB);
        gate.params[sentry::RATIO] = value_for(sentry::ratio_of, EXPANDER_RATIO);
        gate.params[sentry::RANGE] = value_for(sentry::range_db, EXPANDER_RANGE_DB);
        gate.params[sentry::ATTACK] = value_for(sentry::attack_ms, EXPANDER_ATTACK_MS);
        gate.params[sentry::HOLD] = value_for(sentry::hold_ms, EXPANDER_HOLD_MS);
        gate.params[sentry::RELEASE] = value_for(sentry::release_ms, EXPANDER_RELEASE_MS);
        gate.params[sentry::KNEE] = value_for(sentry::knee_db, 12.0);
        out.push(gate);
    }
    {
        let mut de = make_slot(EffectKind::HushDeEsser);
        let extended = hush::extended(&de.params);
        de.params[hush::param::FREQUENCY] = hush::hp_value(DE_ESS_HZ, extended);
        de.params[hush::param::THRESHOLD] = value_for(hush::threshold_db, DE_ESS_THRESHOLD_DB);
        de.params[hush::param::RANGE] = value_for(hush::range_db, DE_ESS_RANGE_DB);
        out.push(de);
    }
    {
        let mut comp = make_slot(EffectKind::CrestCompressor);
        comp.params[crest::REVISION] = 0.0; // tuned on the fitted laws
        comp.params[crest::STYLE] = crest::clean_style_value();
        comp.params[crest::THRESHOLD] = value_for(crest::threshold_db, COMP_THRESHOLD_DB);
        comp.params[crest::RATIO] = lynx_dsp::dynamics_suite::crest::ratio_value(COMP_RATIO);
        comp.params[crest::KNEE] = value_for(crest::knee_db, COMP_KNEE_DB);
        comp.params[crest::ATTACK] = crest::attack_value(COMP_ATTACK_MS);
        comp.params[crest::RELEASE] = crest::release_value(COMP_RELEASE_MS);
        comp.params[crest::OUTPUT] = value_for(crest::trim_db, COMP_MAKE_UP_DB);
        out.push(comp);
    }
    for slot in &mut out {
        slot.preset_name = SLOT_NAME.to_string();
    }
    out
}

pub fn is_clean_slot(slot: &EffectSlot) -> bool {
    slot.preset_name == SLOT_NAME && slot.kind != EffectKind::Plugin
}

pub fn slots_of(song: &Song, insert: i32) -> Vec<i32> {
    let mut idx = Vec::new();
    if insert >= 0 && (insert as usize) < song.mixer.size() {
        let fx = &song.mixer[insert as usize].effects;
        for i in 0..fx.size() {
            if is_clean_slot(&fx[i]) {
                idx.push(i as i32);
            }
        }
    }
    idx
}

pub fn present(song: &Song, insert: i32) -> bool {
    !slots_of(song, insert).is_empty()
}

pub fn has_noise_reduction(song: &Song, insert: i32) -> bool {
    for i in slots_of(song, insert) {
        if song.mixer[insert as usize].effects[i as usize].kind == EffectKind::QuellDenoiser {
            return true;
        }
    }
    false
}

/// Takes the chain's slots off the insert (the other effects keep their places).
pub fn remove(song: &mut Song, insert: i32) {
    let idx = slots_of(song, insert);
    for i in idx.iter().rev() {
        remove_effect_keep_rows(song, insert, *i);
    }
}

/// How many slots the insert still has room for, counting the clean-voice slots it already holds as free.
pub fn free_slots(song: &Song, insert: i32) -> i32 {
    if insert < 0 || (insert as usize) >= song.mixer.size() {
        return 0;
    }
    MAX_EFFECT_SLOTS as i32 - song.mixer[insert as usize].effects.size() as i32 + slots_of(song, insert).len() as i32
}

fn tidy_rows(fx: &mut [EffectSlot]) {
    if fx.iter().enumerate().all(|(i, s)| s.row == i as i32 || s.row == -1) {
        for s in fx {
            s.row = -1;
        }
    }
}

/// `mixerops::moveEffectSlot` (`MixerOps.cpp`): reorder by adjacent swaps, rows stay put.
fn move_effect_slot(song: &mut Song, track: i32, from: i32, to: i32) -> bool {
    if track < 0 || (track as usize) >= song.mixer.size() {
        return false;
    }
    let count = song.mixer[track as usize].effects.size() as i32;
    if from < 0 || from >= count || to < 0 || to >= count || from == to {
        return false;
    }
    let rows = effect_rows(&song.mixer[track as usize].effects);
    let step = if to > from { 1 } else { -1 };
    let mut s = from;
    while s != to {
        song.swap_effect_slots(track, s, s + step);
        s += step;
    }
    let fx = song.mixer.edit()[track as usize].effects.edit();
    for (i, slot) in fx.iter_mut().enumerate() {
        slot.row = rows[i];
    }
    tidy_rows(fx);
    true
}

/// Puts the chain at the START of the insert's effects; a chain already there is replaced.
/// False (nothing changed) on the Master, on a missing insert, or without room for it.
pub fn apply(song: &mut Song, insert: i32, options: Options) -> bool {
    if insert < 1 || (insert as usize) >= song.mixer.size() {
        return false;
    }
    let slots = chain(options);
    if (slots.len() as i32) > free_slots(song, insert) {
        return false;
    }
    remove(song, insert);
    let mut at = 0i32;
    for slot in slots {
        song.mixer.edit()[insert as usize].effects.edit().push(slot);
        let last = song.mixer[insert as usize].effects.size() as i32 - 1;
        if last != at {
            move_effect_slot(song, insert, last, at);
        }
        at += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song_with_two_rows() -> Song {
        let mut song = Song::default();
        song.mixer = Song::default_mixer(3).into();
        let mut reverb = EffectSlot { kind: EffectKind::Reverb, row: 2, ..Default::default() };
        reverb.preset_name.clear();
        let delay = EffectSlot { kind: EffectKind::Delay, row: 5, ..Default::default() };
        song.mixer.edit()[2].effects = vec![reverb, delay].into();
        song
    }

    #[test]
    fn chain_settings_read_back_through_the_laws() {
        // `bl190ch_clean_voice_chain_settings` (tests/BandlabExtras190chTests.inc),
        // minus the Facet response and Crest static-gain checks (not in the
        // `lynx-dsp` slices this crate depends on).
        let plain = chain(Options::default());
        assert_eq!(plain.len(), 4);
        assert_eq!(plain[0].kind, EffectKind::FacetEq);
        assert_eq!(plain[1].kind, EffectKind::SentryGate);
        assert_eq!(plain[2].kind, EffectKind::HushDeEsser);
        assert_eq!(plain[3].kind, EffectKind::CrestCompressor);

        let noisy = chain(Options { noise_reduction: true });
        assert_eq!(noisy.len(), 5);
        assert_eq!(noisy[0].kind, EffectKind::QuellDenoiser);
        assert!((noisy[0].params[crate::voice_tools::quell::Param::Amount as usize] - NOISE_AMOUNT).abs() < 1.0e-6);
        for i in 0..plain.len() {
            assert_eq!(noisy[i + 1], plain[i]);
        }
        for slot in &noisy {
            assert_eq!(slot.preset_name, SLOT_NAME);
            assert!(slot.enabled && slot.mix == 1.0 && is_clean_slot(slot));
        }

        let eq = &plain[0].params;
        assert_eq!(facet_eq::shape(eq[facet_eq::param(0, 0)]), facet_eq::Shape::LowCut);
        assert!((facet_eq::hz(eq[facet_eq::param(0, 1)]) - HIGH_PASS_HZ).abs() < 0.5);
        assert_eq!(facet_eq::slope_db(eq[facet_eq::param(0, 4)]), HIGH_PASS_SLOPE);
        for b in 1..facet_eq::BANDS {
            assert_eq!(facet_eq::shape(eq[facet_eq::param(b, 0)]), facet_eq::Shape::Off);
        }

        let gate = &plain[1].params;
        assert_eq!(sentry::style_of(gate[sentry::STYLE]), sentry::Style::Clean);
        assert!((sentry::threshold_db(gate[sentry::THRESHOLD]) - EXPANDER_THRESHOLD_DB).abs() < 0.01);
        assert!((sentry::ratio_of(gate[sentry::RATIO]) - EXPANDER_RATIO).abs() < 0.01);
        assert!((sentry::range_db(gate[sentry::RANGE]) - EXPANDER_RANGE_DB).abs() < 0.01);
        assert!((sentry::attack_ms(gate[sentry::ATTACK]) - EXPANDER_ATTACK_MS).abs() < 0.01);
        assert!((sentry::hold_ms(gate[sentry::HOLD]) - EXPANDER_HOLD_MS).abs() < 0.05);
        assert!((sentry::release_ms(gate[sentry::RELEASE]) - EXPANDER_RELEASE_MS).abs() < 0.05);

        let de = &plain[2].params;
        assert!((hush::hp_hz(de[hush::param::FREQUENCY], hush::extended(de)) - DE_ESS_HZ).abs() < 5.0);
        assert!((hush::threshold_db(de[hush::param::THRESHOLD]) - DE_ESS_THRESHOLD_DB).abs() < 0.01);
        assert!((hush::range_db(de[hush::param::RANGE]) - DE_ESS_RANGE_DB).abs() < 0.01);

        let comp = &plain[3].params;
        assert_eq!(crest::style_of(comp[crest::STYLE]), 0); // Style::clean
        assert!((crest::threshold_db(comp[crest::THRESHOLD]) - COMP_THRESHOLD_DB).abs() < 0.01);
        assert!((lynx_dsp::dynamics_suite::crest::ratio_of(comp[crest::RATIO]) - COMP_RATIO).abs() < 0.01);
        assert!((crest::knee_db(comp[crest::KNEE]) - COMP_KNEE_DB).abs() < 0.01);
        assert!((crest::attack_ms(comp[crest::ATTACK]) - COMP_ATTACK_MS).abs() < 0.05);
        assert!((crest::release_ms(comp[crest::RELEASE]) - COMP_RELEASE_MS).abs() < 0.5);
        assert!((crest::trim_db(comp[crest::OUTPUT]) - COMP_MAKE_UP_DB).abs() < 0.01);
        assert_eq!(comp[crest::REVISION], 0.0);
        assert_eq!(gate[sentry::REVISION], 0.0);
    }

    #[test]
    fn goes_first_on_the_insert_and_comes_off_cleanly() {
        // `bl190ch_clean_voice_goes_first_on_the_insert_and_comes_off_cleanly`.
        let mut song = song_with_two_rows();
        assert!(!present(&song, 2) && free_slots(&song, 2) == MAX_EFFECT_SLOTS as i32 - 2);
        assert!(apply(&mut song, 2, Options::default()));
        {
            let fx = &song.mixer[2].effects;
            assert_eq!(fx.size(), 6);
            assert_eq!(slots_of(&song, 2), vec![0, 1, 2, 3]);
            let want = chain(Options::default());
            for i in 0..4 {
                assert_eq!(fx[i].kind, want[i].kind);
                assert_eq!(fx[i].params, want[i].params);
            }
            assert_eq!(fx[4].kind, EffectKind::Reverb);
            assert_eq!(fx[5].kind, EffectKind::Delay);
            let rows = effect_rows(fx);
            for i in 1..rows.len() {
                assert!(rows[i] > rows[i - 1] && rows[i] < MAX_EFFECT_SLOTS as i32);
            }
            assert!(present(&song, 2) && !has_noise_reduction(&song, 2));
        }
        // pressing it again with noise reduction replaces the chain
        assert!(apply(&mut song, 2, Options { noise_reduction: true }));
        assert_eq!(song.mixer[2].effects.size(), 7);
        assert_eq!(song.mixer[2].effects[0].kind, EffectKind::QuellDenoiser);
        assert!(has_noise_reduction(&song, 2));
        assert_eq!(song.mixer[2].effects[5].kind, EffectKind::Reverb);
        assert_eq!(song.mixer[2].effects[6].kind, EffectKind::Delay);
        // a slot edited by hand is still part of it (found by name, not values)
        song.mixer.edit()[2].effects.edit()[1].params[facet_eq::param(0, 1)] = facet_eq::hz_value(120.0);
        assert_eq!(slots_of(&song, 2).len(), 5);
        remove(&mut song, 2);
        assert_eq!(song.mixer[2].effects.size(), 2);
        assert_eq!(song.mixer[2].effects[0].kind, EffectKind::Reverb);
        assert_eq!(song.mixer[2].effects[1].kind, EffectKind::Delay);
        assert!(!present(&song, 2));
        assert!(song.mixer[1].effects.is_empty());
        // the Master and a missing insert refuse
        assert!(!apply(&mut song, 0, Options::default()));
        assert!(!apply(&mut song, 99, Options::default()));
        assert!(!apply(&mut song, -1, Options::default()));
        assert!(song.mixer[0].effects.is_empty());
        // no room: nothing changes; one slot short of the chain refuses, exactly enough applies
        let filler = EffectSlot { kind: EffectKind::Reverb, ..Default::default() };
        while (song.mixer[1].effects.size() as i32) < MAX_EFFECT_SLOTS as i32 - 3 {
            song.mixer.edit()[1].effects.edit().push(filler.clone());
        }
        let full_params: Vec<[f32; 192]> = song.mixer[1].effects.iter().map(|s| s.params).collect();
        assert!(!apply(&mut song, 1, Options::default()));
        assert_eq!(song.mixer[1].effects.iter().map(|s| s.params).collect::<Vec<_>>(), full_params);
        song.mixer.edit()[1].effects.edit().pop();
        assert!(apply(&mut song, 1, Options::default()));
        assert_eq!(song.mixer[1].effects.size(), MAX_EFFECT_SLOTS);
        assert!(!apply(&mut song, 1, Options { noise_reduction: true }));
        assert_eq!(song.mixer[1].effects.size(), MAX_EFFECT_SLOTS);
        assert_eq!(slots_of(&song, 1).len(), 4);
    }
}
