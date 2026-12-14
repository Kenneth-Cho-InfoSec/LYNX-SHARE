//! Master looks (`core/MasterLooks.{h,cpp}`): the Finish dock's one-click mastering. A look is a
//! short chain of FL's own effects at the end of the Master insert. This module builds the chain,
//! applies it to the Master, removes it, and reads its state.
//!
//! The C++ values are LYNX's own, tuned at Light and Heavy and interpolated. The parameter
//! encoders of the five effects live in their own ported engines (`lynx-dsp`, `lynx-core-d`), so
//! the chain produces the same slot parameters as the C++.

use lynx_core::song::project::MasterLookSettings;
use lynx_core::song::{
    mixerops, EffectKind, EffectSlot, Song, MAX_EFFECT_PARAMS, MAX_EFFECT_SLOTS,
};
use lynx_core_d::fl_exact::{fldyn, flshape, stereofx};
use lynx_dsp::{apex_limiter as apex, fruity_multiband as flmb, parametric_eq_fl as peq};

/// Look ids (the C++ `looks::Id`). `0` = none.
pub const NONE: i32 = 0;
pub const BALANCED: i32 = 1;
pub const LOUD: i32 = 2;
pub const CLARITY: i32 = 3;
pub const WARM_TAPE: i32 = 4;
pub const GENTLE: i32 = 5;
pub const PUNCHY: i32 = 6;
pub const WIDE: i32 = 7;
pub const CINEMATIC: i32 = 8;

/// Number of real looks (ids 1..=COUNT).
pub const COUNT: i32 = 8;
/// Slots a current look occupies (EQ, multiband, finisher, limiter, true-peak stage).
pub const CHAIN_SLOTS: usize = 5;
/// Slots a look applied before round 190ea occupied (no true-peak stage).
pub const LEGACY_SLOTS: usize = 4;
/// Every look's true-peak ceiling (dBTP).
pub const TRUE_CEILING_DB: f32 = -1.0;
/// The Apex slot's ceiling sits this much lower (its guard's 16x tolerance).
pub const TRUE_PEAK_MARGIN_DB: f32 = 0.05;
/// The level the looks are tuned for (LUFS).
pub const REFERENCE_LUFS: f64 = -18.0;

struct LookInfo {
    name: &'static str,
    description: &'static str,
}

// clang-format off
const TABLE: [LookInfo; COUNT as usize] = [
    LookInfo { name: "Balanced",  description: "Even and polished, a little louder" },
    LookInfo { name: "Loud",      description: "As loud as it gets, still clean" },
    LookInfo { name: "Clarity",   description: "Brighter and cleaner, less mud" },
    LookInfo { name: "Warm tape", description: "Round lows, soft highs, gentle saturation" },
    LookInfo { name: "Gentle",    description: "Light touch, keeps the dynamics" },
    LookInfo { name: "Punchy",    description: "Tight lows and strong hits" },
    LookInfo { name: "Wide",      description: "A wider stereo image" },
    LookInfo { name: "Cinematic", description: "Big, deep and open" },
];
// clang-format on

/// English name (the UI translates it). Empty for id 0 / out of range.
pub fn name(id: i32) -> &'static str {
    if (1..=COUNT).contains(&id) {
        TABLE[(id - 1) as usize].name
    } else {
        ""
    }
}

/// One short line for the tile's tooltip. Empty for id 0 / out of range.
pub fn description(id: i32) -> &'static str {
    if (1..=COUNT).contains(&id) {
        TABLE[(id - 1) as usize].description
    } else {
        ""
    }
}

/// One end of a look (Light or Heavy). EQ gains in dB, the multiband's thresholds (dB) and amount
/// (FL's ratio control, 0..1), its make-up gains, the drive into the finisher (dB), the Stereo
/// Enhancer's separation (FL's raw -96..96, negative = wider) and the Limiter's gain (dB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub low: f32,
    pub mud: f32,
    pub mid: f32,
    pub presence: f32,
    pub air: f32,
    pub threshold: [f32; 3],
    pub amount: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup: [f32; 3],
    pub drive: f32,
    pub separation: f32,
    pub limiter: f32,
}

impl Point {
    const fn new(
        low: f32,
        mud: f32,
        mid: f32,
        presence: f32,
        air: f32,
        threshold: [f32; 3],
        amount: f32,
        attack_ms: f32,
        release_ms: f32,
        makeup: [f32; 3],
        drive: f32,
        separation: f32,
        limiter: f32,
    ) -> Self {
        Self { low, mud, mid, presence, air, threshold, amount, attack_ms, release_ms, makeup, drive, separation, limiter }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finisher {
    SoftClipper,
    Enhancer,
}

struct Look {
    finisher: Finisher,
    light: Point,
    heavy: Point,
    /// The Limiter's ceiling (dB, sample peak).
    ceiling_db: f32,
}

// clang-format off
const LOOKS: [Look; COUNT as usize] = [
    Look { finisher: Finisher::SoftClipper,
      light: Point::new (0.5, -0.5, 0.0, 0.5, 1.0, [-14.0, -16.0, -18.0], 0.25, 20.0, 200.0, [1.0, 1.0, 1.0], 1.0, 0.0, 3.0),
      heavy: Point::new (0.5, -1.5, 0.0, 1.0, 2.5, [-18.0, -20.0, -22.0], 0.45, 20.0, 200.0, [2.0, 2.0, 2.0], 2.0, 0.0, 6.0), ceiling_db: -2.9 },
    Look { finisher: Finisher::SoftClipper,
      light: Point::new (1.0, -1.0, 0.0, 1.0, 1.5, [-16.0, -18.0, -20.0], 0.35, 15.0, 150.0, [1.5, 1.5, 1.5], 2.0, 0.0, 5.0),
      heavy: Point::new (1.0, -2.0, 0.0, 1.5, 3.0, [-22.0, -24.0, -26.0], 0.60, 10.0, 120.0, [3.0, 3.0, 3.0], 4.0, 0.0, 9.0), ceiling_db: -3.2 },
    Look { finisher: Finisher::Enhancer,
      light: Point::new (-0.5, -1.5, 0.0, 1.5, 2.0, [-14.0, -16.0, -18.0], 0.20, 20.0, 200.0, [1.0, 1.0, 1.0], 0.0, -10.0, 3.0),
      heavy: Point::new (-1.0, -3.0, 0.0, 3.0, 4.0, [-18.0, -20.0, -22.0], 0.35, 20.0, 200.0, [1.5, 1.5, 1.5], 0.0, -24.0, 6.5), ceiling_db: -3.0 },
    Look { finisher: Finisher::SoftClipper,
      light: Point::new (1.5, 0.5, 0.0, -1.0, -1.5, [-14.0, -16.0, -18.0], 0.30, 30.0, 300.0, [1.0, 1.0, 1.0], 1.5, 0.0, 3.0),
      heavy: Point::new (3.0, 1.0, 0.0, -2.0, -3.0, [-18.0, -20.0, -22.0], 0.50, 30.0, 300.0, [1.5, 1.5, 1.5], 4.0, 0.0, 5.0), ceiling_db: -1.9 },
    Look { finisher: Finisher::Enhancer,
      light: Point::new (0.5, -0.5, 0.0, 0.0, 0.5, [-12.0, -14.0, -16.0], 0.15, 25.0, 250.0, [0.5, 0.5, 0.5], 0.0, 0.0, 2.5),
      heavy: Point::new (1.0, -1.0, 0.0, 0.5, 1.0, [-16.0, -18.0, -20.0], 0.30, 25.0, 250.0, [1.0, 1.0, 1.0], 0.0, -6.0, 4.0), ceiling_db: -1.8 },
    Look { finisher: Finisher::SoftClipper,
      light: Point::new (2.0, -1.0, 0.0, 1.0, 1.0, [-14.0, -16.0, -18.0], 0.30, 30.0, 120.0, [1.5, 1.5, 1.5], 1.5, 0.0, 4.0),
      heavy: Point::new (3.5, -2.0, 0.0, 2.0, 1.5, [-20.0, -22.0, -24.0], 0.55, 30.0, 100.0, [3.0, 3.0, 3.0], 3.5, 0.0, 7.0), ceiling_db: -2.8 },
    Look { finisher: Finisher::Enhancer,
      light: Point::new (0.0, -1.0, 0.0, 0.5, 1.5, [-14.0, -16.0, -18.0], 0.20, 20.0, 200.0, [1.0, 1.0, 1.0], 0.0, -18.0, 3.5),
      heavy: Point::new (0.0, -2.0, 0.0, 1.0, 3.0, [-18.0, -20.0, -22.0], 0.35, 20.0, 200.0, [1.5, 1.5, 1.5], 0.0, -36.0, 7.0), ceiling_db: -2.9 },
    Look { finisher: Finisher::Enhancer,
      light: Point::new (1.5, -1.0, -0.5, 0.0, 1.5, [-14.0, -16.0, -18.0], 0.25, 25.0, 400.0, [1.0, 1.0, 1.0], 0.0, -14.0, 2.5),
      heavy: Point::new (3.0, -2.0, -1.0, 0.5, 3.0, [-18.0, -20.0, -22.0], 0.45, 25.0, 400.0, [2.0, 2.0, 2.0], 0.0, -28.0, 6.0), ceiling_db: -2.4 },
];
// clang-format on

const LIGHT_AT: f32 = 0.25;
const HEAVY_AT: f32 = 0.85;

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The look at an intensity: neutral -> Light over 0..0.25, Light -> Heavy over 0.25..0.85,
/// Heavy's trend beyond.
pub fn point(id: i32, intensity: f32) -> Option<Point> {
    if !(1..=COUNT).contains(&id) {
        return None;
    }
    let l = &LOOKS[(id - 1) as usize];
    let neutral = Point {
        low: 0.0,
        mud: 0.0,
        mid: 0.0,
        presence: 0.0,
        air: 0.0,
        threshold: [0.0; 3],
        amount: 0.0,
        attack_ms: l.light.attack_ms,
        release_ms: l.light.release_ms,
        makeup: [0.0; 3],
        drive: 0.0,
        separation: 0.0,
        limiter: 0.0,
    };
    let i = intensity.clamp(0.0, 1.0);
    let (a, b, t) = if i <= LIGHT_AT {
        (&neutral, &l.light, i / LIGHT_AT)
    } else {
        (&l.light, &l.heavy, (i - LIGHT_AT) / (HEAVY_AT - LIGHT_AT))
    };
    let mut p = Point {
        low: lerp(a.low, b.low, t),
        mud: lerp(a.mud, b.mud, t),
        mid: lerp(a.mid, b.mid, t),
        presence: lerp(a.presence, b.presence, t),
        air: lerp(a.air, b.air, t),
        threshold: [0.0; 3],
        amount: lerp(a.amount, b.amount, t).clamp(0.0, 1.0),
        attack_ms: lerp(a.attack_ms, b.attack_ms, t),
        release_ms: lerp(a.release_ms, b.release_ms, t),
        makeup: [0.0; 3],
        drive: lerp(a.drive, b.drive, t).max(0.0),
        separation: lerp(a.separation, b.separation, t).clamp(-96.0, 96.0),
        limiter: lerp(a.limiter, b.limiter, t).max(0.0),
    };
    for k in 0..3 {
        p.threshold[k] = lerp(a.threshold[k], b.threshold[k], t).min(0.0);
        p.makeup[k] = lerp(a.makeup[k], b.makeup[k], t);
    }
    Some(p)
}

fn clampi(v: f64, lo: i32, hi: i32) -> i32 {
    (v.round() as i32).clamp(lo, hi)
}

fn from_db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

fn normalised(raw: i32, min: i32, max: i32) -> f32 {
    if max > min {
        ((raw.clamp(min, max) - min) as f32) / ((max - min) as f32)
    } else {
        0.0
    }
}

// ---- Fruity Parametric EQ 2 (FL's raw controls) ----
fn peq_hz(hz: f64) -> i32 {
    clampi((hz / 20.0).ln() / 1000f64.ln() * 65536.0, 0, 65536)
}
fn peq_db(db: f64) -> i32 {
    clampi(db * 100.0, -1800, 1800)
}

fn eq_slot(p: &Point, s: &MasterLookSettings) -> EffectSlot {
    let mut slot = EffectSlot { kind: EffectKind::ParametricEq, ..Default::default() };
    let mut e = peq::Settings::default();
    e.law = peq::Law::Peq2;
    // FL types: 3 low cut, 5 low shelf, 6 peaking, 7 high shelf
    let types = [3, 5, 6, 6, 6, 7, 7];
    let hz = [25.0, 110.0, 300.0, 1200.0, 4000.0, 10000.0, 6324.6];
    let db = [0.0, (p.low + s.tone[0]) as f64, p.mud as f64, (p.mid + s.tone[1]) as f64, p.presence as f64, (p.air + s.tone[2]) as f64, 0.0];
    for b in 0..7 {
        e.type_[b] = types[b];
        e.freq[b] = peq_hz(hz[b]);
        e.gain[b] = peq_db(db[b]);
        e.width[b] = if types[b] == 6 { 25412 } else { 40124 };
        e.order[b] = 0;
    }
    e.main = peq_db(s.input_db as f64);
    e.processing = peq::Processing::HqAlternative;
    e.mask = 0x7F;
    peq::to_params(&e, &mut slot.params);
    slot
}

// ---- Fruity Multiband Compressor ----
fn gain_u(db: f64, base: f64) -> f64 {
    (from_db(db) + 1.0).ln() / base.ln() // base^u - 1 = gain
}
fn xover(hz: f64) -> f64 {
    let s = (hz - 19.0).ln() / 19981f64.ln();
    20.0 + s * s * 19980.0
}

fn multiband_slot(p: &Point, finisher: Finisher) -> EffectSlot {
    let mut slot = EffectSlot { kind: EffectKind::FruityMultiband, ..Default::default() };
    let mut c = flmb::CONTROL_DEFAULT;
    c[0] = clampi(gain_u(if finisher == Finisher::SoftClipper { p.drive as f64 } else { 0.0 }, 4.0) * 65536.0, 0, 65536);
    c[1] = 0; // FMC's own limiter off: the Limiter ends the chain
    c[2] = 0; // IIR crossovers (no latency)
    c[4] = clampi(xover(4000.0), 20, 20000);
    c[12] = c[4];
    c[13] = clampi(xover(200.0), 20, 20000);
    c[21] = c[13];
    let band: [[usize; 7]; 3] = [[20, 22, 23, 24, 25, 26, 27], [11, 14, 15, 16, 17, 18, 19], [3, 5, 6, 7, 8, 9, 10]];
    for (k, i) in band.iter().enumerate() {
        c[i[0]] = 0; // compress
        c[i[1]] = clampi(gain_u(p.makeup[k] as f64, 8.0) * 65536.0, 0, 65536);
        c[i[2]] = clampi((p.threshold[k] as f64 + 60.0) / 60.0 * 65536.0, 0, 65536);
        c[i[3]] = clampi(p.amount as f64 * 65536.0, 0, 65536);
        c[i[4]] = clampi(1.0 + (p.attack_ms as f64 / 1000.0 - 1.0 / 17000.0) / 0.1 * 999.0, 1, 1000);
        c[i[5]] = clampi(100.0 + (p.release_ms as f64 / 1000.0 - 0.01) / 0.99 * 9900.0, 100, 10000);
        c[i[6]] = 52429; // FL's knee
    }
    let st = flmb::State { version: 0, c };
    flmb::to_params(&st, &mut slot.params);
    slot
}

fn finisher_slot(p: &Point, finisher: Finisher) -> EffectSlot {
    if finisher == Finisher::Enhancer {
        let mut slot = EffectSlot { kind: EffectKind::StereoEnhancer, ..Default::default() };
        let st = stereofx::StereoEnhancerState { separation: clampi(p.separation as f64, -96, 96), ..Default::default() };
        stereofx::stereo_enhancer_to_params(&st, &mut slot.params);
        return slot;
    }
    let mut slot = EffectSlot { kind: EffectKind::FruitySoftClipper, ..Default::default() };
    let st = flshape::SoftClipperState { threshold: clampi(128.0 * from_db(-1.0), 1, 127), post: 128 };
    flshape::soft_clipper_to_params(&st, &mut slot.params);
    slot
}

fn limiter_slot(p: &Point, ceiling_db: f64) -> EffectSlot {
    let mut slot = EffectSlot { kind: EffectKind::FruityLimiter, ..Default::default() };
    // gain law (7^x - 1) / 6, ceiling law (3^x - 1) / 2, x = raw / 1000
    let gain = clampi(1000.0 * (6.0 * from_db(p.limiter as f64) + 1.0).ln() / 7f64.ln(), 0, 2000);
    let ceiling = clampi(1000.0 * (2.0 * from_db(ceiling_db) + 1.0).ln() / 3f64.ln(), 0, 2000);
    slot.params[0] = normalised(gain, fldyn::LIMITER_MIN[0], fldyn::LIMITER_MAX[0]);
    slot.params[2] = normalised(ceiling, fldyn::LIMITER_MIN[2], fldyn::LIMITER_MAX[2]);
    slot.params[16] = 0.0; // gate threshold as a new FL instance has it (gate off)
    slot.params[fldyn::LIMITER_CONTROLS] = 1.0; // ceiling exactly
    slot
}

/// The true-peak stage that ends every look: Apex Limiter, 0 dB gain, True peak on, its ceiling
/// 0.05 dB under [`TRUE_CEILING_DB`].
pub fn true_peak_stage() -> EffectSlot {
    let mut slot = EffectSlot { kind: EffectKind::ApexLimiter, ..Default::default() };
    slot.params[apex::P_REVISION] = 0.0;
    slot.params[apex::param::GAIN] = 0.0;
    slot.params[apex::param::CEILING] = ((30.0 + TRUE_CEILING_DB - TRUE_PEAK_MARGIN_DB) / 30.0) as f32;
    slot.params[apex::param::TRUE_PEAK] = 1.0;
    slot
}

fn look_slots(song: &Song) -> Vec<usize> {
    let mut out = Vec::new();
    if song.mixer.is_empty() {
        return out;
    }
    for (i, fx) in song.mixer[0].effects.iter().enumerate() {
        if fx.look != 0 {
            out.push(i);
        }
    }
    out
}

/// The parameters a slot must hold to still be the look's (enabled, mix and the row may change).
fn same_settings(a: &EffectSlot, b: &EffectSlot) -> bool {
    a.kind == b.kind && (0..MAX_EFFECT_PARAMS).all(|i| (a.params[i] - b.params[i]).abs() <= 1.0e-4)
}

/// The look's five slots for these settings (each slot's `look` = `settings.id`). Empty for id 0.
pub fn chain(settings: &MasterLookSettings) -> Vec<EffectSlot> {
    if !(1..=COUNT).contains(&settings.id) {
        return Vec::new();
    }
    let l = &LOOKS[(settings.id - 1) as usize];
    let p = point(settings.id, settings.intensity).unwrap();
    let mut out = vec![
        eq_slot(&p, settings),
        multiband_slot(&p, l.finisher),
        finisher_slot(&p, l.finisher),
        limiter_slot(&p, l.ceiling_db as f64),
        true_peak_stage(),
    ];
    for slot in &mut out {
        slot.look = settings.id as u8;
    }
    out
}

/// Puts the look's chain on the Master insert. An existing look is replaced in place (a four-slot
/// look of an older project too). Otherwise the slots go after the Master's last effect. False
/// (and nothing changed) when the Master has no room.
pub fn apply(song: &mut Song, settings: &MasterLookSettings) -> bool {
    if song.mixer.is_empty() {
        return false;
    }
    let mut slots = chain(settings);
    if slots.is_empty() {
        remove(song);
        return true;
    }
    let existing = look_slots(song);
    if existing.len() == slots.len() {
        // replace in place: same rows, same on/off (A/B state) and mix
        let fx = &mut song.mixer[0].effects;
        for k in 0..slots.len() {
            let old = &mut fx[existing[k]];
            slots[k].row = old.row;
            slots[k].enabled = old.enabled;
            *old = slots[k].clone();
        }
        song.master_look = settings.clone();
        return true;
    }
    if existing.len() + 1 == slots.len() && existing.len() == LEGACY_SLOTS {
        // a look applied before round 190ea (four slots, no true-peak stage): replaced in place,
        // and the true-peak slot goes in the row right after its limiter
        let last = existing[LEGACY_SLOTS - 1];
        let rows = mixerops::effect_rows(&song.mixer[0].effects);
        let row = rows[last] + 1;
        let mut after = Vec::new(); // the new rows of the effects after the look
        let mut prev = row;
        for i in last + 1..song.mixer[0].effects.len() {
            prev = rows[i].max(prev + 1);
            after.push(prev);
        }
        let last_row = after.last().copied().unwrap_or(row);
        if existing[LEGACY_SLOTS - 1] - existing[0] == LEGACY_SLOTS - 1
            && song.mixer[0].effects.len() < MAX_EFFECT_SLOTS
            && last_row < MAX_EFFECT_SLOTS as i32
        {
            let fx = &mut song.mixer[0].effects;
            for (k, &want) in after.iter().enumerate() {
                if fx[last + 1 + k].row != want {
                    fx[last + 1 + k].row = want;
                }
            }
            let on = fx[last].enabled;
            for k in 0..LEGACY_SLOTS {
                let old = &mut fx[existing[k]];
                slots[k].row = old.row;
                slots[k].enabled = old.enabled;
                *old = slots[k].clone();
            }
            let mut tp = slots.pop().unwrap();
            tp.row = row;
            tp.enabled = on;
            song.mixer[0].effects.insert(last + 1, tp);
            song.master_look = settings.clone();
            return true;
        }
    }
    // a fresh chain after the Master's last effect (an incomplete old one is taken off first;
    // "Hear without" stays)
    let was_bypassed = bypassed(song);
    let mut kept: Vec<EffectSlot> = song.mixer[0].effects.iter().filter(|e| e.look == 0).cloned().collect();
    let mut next_row = 0;
    for e in &kept {
        next_row = next_row.max(if e.row >= 0 { e.row } else { next_row } + 1);
    }
    if kept.len() + CHAIN_SLOTS > MAX_EFFECT_SLOTS || next_row as usize + CHAIN_SLOTS > MAX_EFFECT_SLOTS {
        return false;
    }
    for mut slot in slots {
        slot.row = next_row;
        next_row += 1;
        slot.enabled = !was_bypassed;
        kept.push(slot);
    }
    song.mixer[0].effects.assign(kept);
    song.master_look = settings.clone();
    true
}

/// Takes every look slot off the Master and clears `song.master_look`.
pub fn remove(song: &mut Song) {
    if !song.mixer.is_empty() {
        song.mixer[0].effects.edit().retain(|e| e.look == 0);
    }
    song.master_look = MasterLookSettings::default();
}

/// The Master has look slots.
pub fn present(song: &Song) -> bool {
    !look_slots(song).is_empty()
}

/// Look slots edited by hand (they differ from [`chain`] of `song.master_look`; a four-slot look of
/// an older project is compared with the chain's first four).
pub fn custom(song: &Song) -> bool {
    let idx = look_slots(song);
    if idx.is_empty() {
        return false;
    }
    let mut want = chain(&song.master_look);
    if idx.len() == LEGACY_SLOTS && want.len() == CHAIN_SLOTS {
        want.truncate(LEGACY_SLOTS);
    }
    if want.len() != idx.len() {
        return true;
    }
    for (k, &i) in idx.iter().enumerate() {
        if !same_settings(&song.mixer[0].effects[i], &want[k]) {
            return true;
        }
    }
    false
}

/// "Hear without": every look slot is off.
pub fn bypassed(song: &Song) -> bool {
    let idx = look_slots(song);
    if idx.is_empty() {
        return false;
    }
    idx.iter().all(|&i| !song.mixer[0].effects[i].enabled)
}

/// The A/B switch: all look slots off / on as one.
pub fn set_bypassed(song: &mut Song, off: bool) {
    for i in look_slots(song) {
        song.mixer[0].effects[i].enabled = !off;
    }
}

/// Auto level: the input gain (dB, -18..+18) that brings a mix measured at `input_lufs`
/// (integrated, before the look) to the level the looks are tuned for. Silence (or no
/// measurement, lufs < -70) gives 0.
pub fn auto_input_gain_db(input_lufs: f64) -> f32 {
    if !input_lufs.is_finite() || input_lufs < -70.0 {
        return 0.0;
    }
    (REFERENCE_LUFS - input_lufs).clamp(-18.0, 18.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::MixerTrack;

    fn song_with_mixer() -> Song {
        let mut song = Song::default();
        song.mixer.resize(3, MixerTrack::default());
        song
    }

    // `tests/MasterLooks189kTests.inc`: the auto level and the name checks
    #[test]
    fn auto_input_gain() {
        assert_eq!(auto_input_gain_db(-24.0), 6.0);
        assert_eq!(auto_input_gain_db(-10.0), -8.0);
        assert_eq!(auto_input_gain_db(-90.0), 0.0);
        assert_eq!(auto_input_gain_db(-60.0), 18.0);
        // silence / no measurement
        assert_eq!(auto_input_gain_db(-71.0), 0.0);
        assert_eq!(auto_input_gain_db(f64::NEG_INFINITY), 0.0);
        assert_eq!(auto_input_gain_db(f64::NAN), 0.0);
        // clamped to the range
        assert_eq!(auto_input_gain_db(20.0), -18.0);
        assert_eq!(auto_input_gain_db(-50.0), 18.0);
    }

    #[test]
    fn names_and_descriptions() {
        assert_eq!(name(NONE), "");
        assert_eq!(description(NONE), "");
        assert_eq!(name(COUNT + 1), "");
        for id in 1..=COUNT {
            let n = name(id);
            let d = description(id);
            assert!(!n.is_empty(), "look {id} has no name");
            assert!(!d.is_empty(), "look {id} has no description");
        }
        assert_eq!(name(BALANCED), "Balanced");
        assert_eq!(name(CINEMATIC), "Cinematic");
        assert_eq!(name(LOUD), "Loud");
    }

    #[test]
    fn constants_match_header() {
        assert_eq!(COUNT, 8);
        assert_eq!(CHAIN_SLOTS, 5);
        assert_eq!(LEGACY_SLOTS, 4);
        assert_eq!(TRUE_CEILING_DB, -1.0);
        assert_eq!(TRUE_PEAK_MARGIN_DB, 0.05);
        assert_eq!(REFERENCE_LUFS, -18.0);
    }

    #[test]
    fn intensity_interpolation() {
        // intensity 0 is neutral
        let p = point(BALANCED, 0.0).unwrap();
        assert_eq!((p.low, p.amount, p.limiter), (0.0, 0.0, 0.0));
        // at Light exactly the Light point
        assert_eq!(point(BALANCED, LIGHT_AT).unwrap().low, LOOKS[0].light.low);
        // at Heavy exactly the Heavy point
        assert_eq!(point(BALANCED, HEAVY_AT).unwrap().low, LOOKS[0].heavy.low);
        // halfway between Light and Heavy
        let mid = point(BALANCED, (LIGHT_AT + HEAVY_AT) / 2.0).unwrap();
        assert!((mid.low - (LOOKS[0].light.low + LOOKS[0].heavy.low) / 2.0).abs() < 1e-6);
        // thresholds never above 0, amount in 0..1, drive / limiter non-negative
        for id in 1..=COUNT {
            for i in [0.0f32, 0.1, 0.25, 0.5, 0.85, 1.0] {
                let p = point(id, i).unwrap();
                assert!(p.threshold.iter().all(|&t| t <= 0.0));
                assert!((0.0..=1.0).contains(&p.amount));
                assert!(p.drive >= 0.0 && p.limiter >= 0.0);
                assert!((-96.0..=96.0).contains(&p.separation));
            }
        }
        assert!(point(NONE, 0.5).is_none());
    }

    // `tests/MasterLooks189kTests.inc`: simple189k_looks_apply_remove_bypass (without the FL export)
    #[test]
    fn looks_apply_remove_bypass() {
        let mut song = song_with_mixer();
        song.mixer[0].effects.push(EffectSlot { kind: EffectKind::Eq, ..Default::default() });
        assert!(!present(&song));
        for id in 1..=COUNT {
            assert!(!name(id).is_empty());
            for intensity in [0.0f32, 0.25, 0.5, 0.85, 1.0] {
                let s = MasterLookSettings { id, intensity, tone: [0.0; 3], input_db: 0.0 };
                let c = chain(&s);
                assert_eq!(c.len(), CHAIN_SLOTS);
                assert_eq!(c[0].kind, EffectKind::ParametricEq);
                assert_eq!(c[1].kind, EffectKind::FruityMultiband);
                assert_eq!(c[3].kind, EffectKind::FruityLimiter);
                assert_eq!(c[4].kind, EffectKind::ApexLimiter);
                assert!(c[2].kind == EffectKind::StereoEnhancer || c[2].kind == EffectKind::FruitySoftClipper);
                for slot in &c {
                    assert_eq!(slot.look, id as u8);
                    for &v in &slot.params {
                        assert!(v.is_finite() && (0.0..=1.0).contains(&v));
                    }
                }
            }
        }
        let s = MasterLookSettings { id: LOUD, intensity: 0.5, tone: [2.0, 0.0, -1.0], input_db: 3.0 };
        assert!(apply(&mut song, &s));
        assert_eq!(song.mixer[0].effects.len(), 6);
        assert_eq!(song.mixer[0].effects[0].look, 0);
        assert_eq!(song.mixer[0].effects[1].row, 1);
        assert_eq!(song.mixer[0].effects[5].row, 5);
        assert!(present(&song) && !custom(&song) && song.master_look == s);
        set_bypassed(&mut song, true);
        assert!(bypassed(&song));
        // another look replaces the chain in place and keeps the A/B state
        let w = MasterLookSettings { id: WIDE, intensity: 0.85, tone: [0.0; 3], input_db: 0.0 };
        assert!(apply(&mut song, &w));
        assert_eq!(song.mixer[0].effects.len(), 6);
        assert!(bypassed(&song));
        assert_eq!(song.mixer[0].effects[3].kind, EffectKind::StereoEnhancer);
        set_bypassed(&mut song, false);
        assert!(!bypassed(&song));
        // a hand edit makes it "Custom"
        song.mixer[0].effects[2].params[6] = 0.1;
        assert!(custom(&song));
        remove(&mut song);
        assert_eq!(song.mixer[0].effects.len(), 1);
        assert!(!present(&song) && song.master_look.id == 0);
        // no room: nothing changes
        for _ in 0..MAX_EFFECT_SLOTS - 2 {
            song.mixer[0].effects.push(EffectSlot { kind: EffectKind::Eq, ..Default::default() });
        }
        assert!(!apply(&mut song, &s));
        assert_eq!(song.mixer[0].effects.len(), MAX_EFFECT_SLOTS - 1);
        assert!(!present(&song));
    }

    // `tests/Fix190eaTests.inc`: fix190ea_looks_end_in_a_true_peak_stage (the stage's own values)
    #[test]
    fn true_peak_stage_matches_header() {
        use lynx_dsp::apex_limiter as apex;
        let tp = true_peak_stage();
        assert_eq!(tp.kind, EffectKind::ApexLimiter);
        assert_eq!(apex::gain_db(tp.params[apex::param::GAIN]), 0.0);
        assert!(
            (apex::ceiling_db(tp.params[apex::param::CEILING]) - (TRUE_CEILING_DB - TRUE_PEAK_MARGIN_DB) as f64).abs()
                < 1e-4
        );
        assert!(tp.params[apex::param::TRUE_PEAK] >= 0.5);
        assert_eq!(apex::oversampling_factor(tp.params[apex::param::OVERSAMPLING]), 1);
        assert_eq!(apex::dither_bits(tp.params[apex::param::DITHER]), 0);
        for id in 1..=COUNT {
            let c = chain(&MasterLookSettings { id, intensity: 0.5, tone: [0.0; 3], input_db: 0.0 });
            assert_eq!(c.last().unwrap().kind, EffectKind::ApexLimiter);
        }
    }

    #[test]
    fn legacy_four_slot_look_gains_its_true_peak_stage() {
        let mut song = song_with_mixer();
        song.mixer[0].effects.push(EffectSlot { kind: EffectKind::Eq, row: 0, ..Default::default() });
        let s = MasterLookSettings { id: GENTLE, intensity: 0.4, tone: [0.0; 3], input_db: 0.0 };
        let mut c = chain(&s);
        c.truncate(LEGACY_SLOTS);
        for (i, mut slot) in c.into_iter().enumerate() {
            slot.row = i as i32 + 1;
            song.mixer[0].effects.push(slot);
        }
        song.master_look = s.clone();
        assert!(custom(&song) == false); // the four slots are the chain's first four
        assert!(apply(&mut song, &s));
        assert_eq!(song.mixer[0].effects.len(), CHAIN_SLOTS + 1);
        assert_eq!(song.mixer[0].effects[5].kind, EffectKind::ApexLimiter);
        assert_eq!(song.mixer[0].effects[5].row, 5);
        assert!(!custom(&song));

        // a user effect two rows after the look: the true-peak slot takes row 5, the user effect stays at row 7
        let mut with_after = song_with_mixer();
        with_after.mixer[0].effects.push(EffectSlot { kind: EffectKind::Eq, row: 0, ..Default::default() });
        for (i, mut slot) in chain(&s).into_iter().take(LEGACY_SLOTS).enumerate() {
            slot.row = i as i32 + 1;
            with_after.mixer[0].effects.push(slot);
        }
        with_after.mixer[0].effects.push(EffectSlot { kind: EffectKind::Delay, row: 7, ..Default::default() });
        with_after.master_look = s.clone();
        set_bypassed(&mut with_after, true);
        let heavy = MasterLookSettings { id: WARM_TAPE, intensity: 0.85, tone: [1.0, 0.0, -1.0], input_db: -2.0 };
        assert!(apply(&mut with_after, &heavy));
        let fx = &with_after.mixer[0].effects;
        assert_eq!(fx.len(), 7);
        assert_eq!((fx[5].kind, fx[5].look, fx[5].row), (EffectKind::ApexLimiter, WARM_TAPE as u8, 5));
        assert_eq!((fx[6].kind, fx[6].row), (EffectKind::Delay, 7));
        assert_eq!((fx[1].row, fx[4].row), (1, 4));
        assert!(bypassed(&with_after) && !custom(&with_after) && with_after.master_look == heavy);
        let rows = mixerops::effect_rows(fx);
        assert!(rows.windows(2).all(|w| w[0] < w[1]));
    }
}
