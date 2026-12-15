//! Port of the Ember Saturator's Classic voicing path from `src/core/MixSuite.{h,cpp}`
//! (`ember::Saturator::chunkClassic`): the eleven Classic controls drive the already ported
//! `ember_classic` engine. Ember's own engine, its bands, characters, Saturn styles, modulation
//! and the measured tape core are not in this slice.

use std::any::Any;

use crate::effects::{Effect, EffectParams};
use crate::ember_classic::{self, Engine, Settings};

pub const VOICING: usize = 72;
pub const CLASSIC_STYLE: usize = 73;
pub const CLASSIC_DRIVE: usize = 74;
pub const CLASSIC_PUNISH: usize = 75;
pub const CLASSIC_LOW_CUT: usize = 76;
pub const CLASSIC_THUMP: usize = 77;
pub const CLASSIC_TONE: usize = 78;
pub const CLASSIC_HIGH_CUT: usize = 79;
pub const CLASSIC_STEEP: usize = 80;
pub const CLASSIC_MIX: usize = 81;
pub const CLASSIC_OUTPUT: usize = 82;
pub const CLASSIC_LAW: usize = 160;
pub const CLASSIC_HOT: usize = 161;

fn on(v: f32) -> bool {
    v >= 0.5
}

/// Ember's Classic controls in the engine's units.
pub fn classic_settings(p: &EffectParams) -> Settings {
    Settings {
        style: ember_classic::style_of(p[CLASSIC_STYLE]),
        drive: ember_classic::drive_units(p[CLASSIC_DRIVE]),
        punish: on(p[CLASSIC_PUNISH]),
        low_cut_hz: ember_classic::low_cut_hz(p[CLASSIC_LOW_CUT]),
        thump: on(p[CLASSIC_THUMP]),
        tone_db: ember_classic::tone_db(p[CLASSIC_TONE]),
        high_cut_hz: ember_classic::high_cut_hz(p[CLASSIC_HIGH_CUT]),
        steep: on(p[CLASSIC_STEEP]),
        mix: (p[CLASSIC_MIX] as f64).clamp(0.0, 1.0),
        output_db: ember_classic::output_db(p[CLASSIC_OUTPUT]),
        measured_punish: on(p[CLASSIC_LAW]),
        hot_coupling: on(p[CLASSIC_HOT]),
    }
}

/// The Classic voicing as a LYNX effect (Ember's `voicing` switch on).
pub struct EmberClassic {
    engine: Engine,
    on: bool,
    set: Settings,
}

impl Default for EmberClassic {
    fn default() -> Self {
        Self::new()
    }
}

impl EmberClassic {
    pub fn new() -> Self {
        Self { engine: Engine::new(), on: false, set: Settings::default() }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.engine.prepare(sample_rate);
        self.on = false;
    }

    pub fn reset(&mut self) {
        self.engine.reset();
        self.on = false;
    }

    pub fn latency_samples(&self) -> i32 {
        Engine::latency()
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        let c = classic_settings(p);
        if !self.on || c != self.set {
            if !self.on {
                self.engine.reset();
            }
            self.engine.set(&c, None);
            self.set = c;
            self.on = true;
        }
        self.engine.process(l, r, n);
    }
}

impl Effect for EmberClassic {
    fn prepare(&mut self, sample_rate: f64) {
        EmberClassic::prepare(self, sample_rate);
    }
    fn reset(&mut self) {
        EmberClassic::reset(self);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let n = n.min(left.len()).min(right.len());
        EmberClassic::process(self, left, right, n, params);
    }
    fn latency_samples(&self) -> i32 {
        self.latency_samples()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_ember_classic() -> EmberClassic {
    EmberClassic::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> EffectParams {
        let mut p = [0.0f32; 192];
        p[VOICING] = 1.0;
        p[CLASSIC_STYLE] = 0.5;
        p[CLASSIC_DRIVE] = 0.4;
        p[CLASSIC_PUNISH] = 0.0;
        p[CLASSIC_LOW_CUT] = 0.3;
        p[CLASSIC_TONE] = 0.6;
        p[CLASSIC_HIGH_CUT] = 0.7;
        p[CLASSIC_MIX] = 1.0;
        p[CLASSIC_OUTPUT] = 0.8;
        p[CLASSIC_LAW] = 1.0;
        p[CLASSIC_HOT] = 1.0;
        p
    }

    fn run(p: &EffectParams) -> (Vec<f32>, Vec<f32>) {
        let mut fx = EmberClassic::new();
        fx.prepare(48000.0);
        let n = 2048;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            l[i] = (0.5 * (i as f64 * 0.05).sin()) as f32;
            r[i] = (0.4 * (i as f64 * 0.07).cos()) as f32;
        }
        for s in (0..n).step_by(512) {
            fx.process(&mut l[s..s + 512], &mut r[s..s + 512], 512, p);
        }
        (l, r)
    }

    // Reference: the C++ Ember Saturator's Classic path, same parameters and input.
    #[test]
    fn engine_goldens() {
        let (l, r) = run(&params());
        for &(i, gl, gr) in &[
            (100, 0.295331031, -0.393108696),
            (500, -0.383695364, 0.403849721),
            (1000, -0.351163059, -0.358646601),
            (1500, -0.298691779, 0.390960276),
            (2047, -0.30672282, 0.0420955494),
        ] {
            assert!((l[i] - gl).abs() <= 2e-5, "frame {i} L: {} vs {gl}", l[i]);
            assert!((r[i] - gr).abs() <= 2e-5, "frame {i} R: {} vs {gr}", r[i]);
        }
    }

    #[test]
    fn settings_from_params() {
        let p = params();
        let s = classic_settings(&p);
        assert_eq!(s.style, 2);
        assert!((s.drive - 4.0).abs() < 1e-6);
        assert!(!s.punish);
        assert!((s.low_cut_hz - 20.0 * 50.0f64.powf(0.3f32 as f64)).abs() < 1e-6);
        assert!((s.tone_db - (-12.0 + 24.0 * 0.6f32 as f64)).abs() < 1e-6);
        assert!((s.high_cut_hz - 1000.0 * 20.0f64.powf(0.7f32 as f64)).abs() < 1e-6);
        assert!((s.mix - 1.0).abs() < 1e-12);
        assert!((s.output_db - (-4.8)).abs() < 1e-6);
    }
}

// ---- pure Ember laws: the measured characters and the Saturn styles ------------------------------

use crate::ember_tables::{CharacterData, SaturnStyle, CHARACTERS, CHARACTER_TABLE, SATURN_STYLES};
use crate::mixsuite::{db_to_gain, lin, log_map, PI};

pub const CHARACTER_COUNT: usize = CHARACTERS;

pub fn character_name(k: i32) -> &'static str {
    if k <= 0 || k > CHARACTERS as i32 {
        return "Off";
    }
    CHARACTER_TABLE[k as usize - 1].name
}

fn soft_knee(u: f32, p: f32) -> f32 {
    let a = u.abs();
    if p == 2.0 {
        return u / (1.0 + a * a).sqrt();
    }
    if p == 1.0 {
        return u / (1.0 + a);
    }
    u / (1.0 + a.powf(p)).powf(1.0 / p)
}

fn interp_drive(table: &[f32; 6], drive: f64) -> f64 {
    let x = drive.clamp(0.0, 1.0) * 5.0;
    let i = (x as usize).min(4);
    table[i] as f64 + (table[i + 1] - table[i]) as f64 * (x - i as f64)
}

/// A character's static curve at a drive (0 … 1 on the reference's scale), no EQ.
pub fn character_shape(k: i32, drive: f64, x: f32) -> f32 {
    if k <= 0 || k > CHARACTERS as i32 {
        return x;
    }
    let c = &CHARACTER_TABLE[k as usize - 1];
    let d = db_to_gain(interp_drive(&c.drive_db, drive)) as f32;
    let a = db_to_gain(interp_drive(&c.gain_db, drive)) as f32 / d;
    let u = d * x;
    if c.family == 1 {
        return a * u.sin();
    }
    if c.family == 2 {
        return a * u.abs();
    }
    let f0 = soft_knee(c.bias, c.p);
    let slope = (1.0 + c.bias.abs().powf(c.p)).powf(-1.0 / c.p - 1.0);
    a * (soft_knee(u + c.bias, c.p) - f0) / slope
}

fn saturn_base(curve: i32, t: f32) -> f32 {
    const HALF_PI: f32 = 1.57079632679489662;
    match curve {
        0 => (HALF_PI * t).atan() / HALF_PI,
        2 => t / (1.0 + t),
        4 => t.tanh(),
        6 => if t < 1.0 { (HALF_PI * t).sin() } else { 1.0 },
        7 => if t < 1.0 { t * (2.0 - t) } else { 1.0 },
        8 => if t < 1.0 { t * (1.5 - 0.5 * t * t) } else { 1.0 },
        11 => {
            if t >= 0.32002 {
                return 0.62993;
            }
            if t >= -0.08905 {
                return t * (3.9375 - 6.153 * t);
            }
            if t >= -1.75482 {
                let v = -t - 0.032847;
                let w = 1.0 - v;
                let w2 = w * w;
                let w4 = w2 * w2;
                return -(0.75 * (1.0 - w4 * w4 * w4) + 0.25 * v + 0.01);
            }
            -1.17545
        }
        _ => t,
    }
}

pub fn saturn_style(s: usize) -> &'static SaturnStyle {
    &SATURN_STYLES[s.min(CHARACTERS - 1)]
}

pub fn saturn_curve(s: i32, x: f32) -> f32 {
    let st = &SATURN_STYLES[s.clamp(0, CHARACTERS as i32 - 1) as usize];
    if st.curve == 13 {
        return x.abs();
    }
    let neg = x < 0.0;
    let beta = if neg { st.neg_scale } else { 1.0 };
    if st.curve == 11 && st.power == 1.0 && beta == 1.0 {
        return saturn_base(11, x);
    }
    let mut t = beta * x.abs();
    if st.power != 1.0 {
        t = t.powf(st.power);
    }
    let mut y = if st.curve == 11 { saturn_base(11, if neg { -t } else { t }).abs() } else { saturn_base(st.curve, t) };
    if st.power != 1.0 {
        y = y.powf(1.0 / st.power);
    }
    y /= beta;
    if neg { -y } else { y }
}

pub fn saturn_pre_db(s: i32, d: f64) -> f64 {
    let st = &SATURN_STYLES[s.clamp(0, CHARACTERS as i32 - 1) as usize];
    st.drive_lo_db as f64 + (st.drive_hi_db - st.drive_lo_db) as f64 * d.clamp(0.0, 1.0)
}

pub fn saturn_post_gain(s: i32, d: f64) -> f64 {
    let st = &SATURN_STYLES[s.clamp(0, CHARACTERS as i32 - 1) as usize];
    let c = db_to_gain(st.ref_db as f64);
    let gc = db_to_gain(saturn_pre_db(s, d)) * c;
    let span = saturn_curve(s, gc as f32) as f64 - (saturn_curve(s, -gc as f32) as f64).min(0.0);
    if span > 1e-30 {
        db_to_gain(st.trim_db as f64) * 2.0 * c / span
    } else {
        1.0
    }
}

pub fn law_character(k: i32) -> bool {
    const ON: [bool; CHARACTERS] = [
        true, true, true, true, true, true, true, true, true, true, false, true, false, false, true, true, false, true, true,
        true, false, false, false, false, false, false, false, false,
    ];
    k >= 1 && k <= CHARACTERS as i32 && ON[k as usize - 1]
}

pub fn saturn_clip_style(s: i32) -> bool {
    !(s == 0 || s == 4 || s == 17 || s == 20 || s == 21 || s == 22)
}

pub fn saturn_clip(x: f32) -> f32 {
    let u = (0.75 * x).clamp(-1.0, 1.0);
    u * (1.5 - 0.5 * u * u)
}

pub fn character_data(k: i32) -> Option<&'static CharacterData> {
    if k <= 0 || k > CHARACTERS as i32 {
        None
    } else {
        Some(&CHARACTER_TABLE[k as usize - 1])
    }
}

#[cfg(test)]
mod law_tests {
    use super::*;

    // Reference: MixSuite.cpp's characterShape / saturnCurve / saturnPreDb / saturnPostGain.
    const CHARACTER_AT_HALF: [f32; 28] = [
        0.310446531, 0.318477273, 0.279764444, 0.0467346348, 0.303686619, 0.243082613, 0.261482805, 0.125485227,
        0.0331890881, 0.0296844169, 0.0410716124, 0.0136372466, 0.0753298625, 0.0113673173, 0.00244049518, 0.0266115349,
        0.123019867, 0.300326139, 0.253689229, 0.0701505169, 0.303423971, 0.306871682, 0.194511175, 0.0924225897,
        0.253689229, 0.0719812587, 0.463017881, 0.0117812306,
    ];
    const SATURN_AT_POS: [f32; 28] = [
        0.230769247, 0.200268552, 0.62748003, 0.62748003, 0.453990549, 0.453990549, 0.436500043, 0.51000005,
        0.62748003, 0.62748003, 0.488782287, 0.561197042, 0.280351549, 0.263282895, 0.263282895, 0.62748003,
        0.280351549, 0.51000005, 0.436500043, 0.230769247, 0.291312635, 0.291312635, 0.291312635, 0.436500043,
        0.291312635, 0.436500043, 0.300000012, 0.453990549,
    ];
    const SATURN_AT_NEG: [f32; 28] = [
        -0.413793087, -0.400537103, -0.90175581, -0.90175581, -0.809017062, -0.809017062, -0.791999996, -0.840000033,
        -0.90175581, -0.90175581, -0.908062398, -0.898473263, -0.593041718, -0.478827685, -0.52656579, -0.90175581,
        -0.560703099, -0.840000033, -0.791999996, -0.375, -0.537049592, -0.537049592, -0.537049592, -0.791999996,
        -0.537049592, -0.791999996, 0.600000024, -0.809017062,
    ];
    const SATURN_PRE: [f64; 28] = [
        -22.5, -6.0, -7.0, 15.0, -22.5, 9.0, 9.0, 15.0, 17.0, 20.0, 38.0, 27.5, 6.0, 42.0, 51.0, 15.0, 40.0, -24.0,
        9.0, 35.0, -6.0, 4.0, 14.0, 10.269999504089355, 15.0, 10.269999504089355, 37.5, 12.0,
    ];
    const SATURN_POST: [f64; 28] = [
        13.964137560569496, 2.3657130547154606, 0.54760268245299293, 0.047472422485510694, 8.5897500371969961,
        0.23801347672441484, 0.2469033550610838, 0.10808982317473266, 0.086235179793874697, 0.060442806260932028,
        0.024157567570865821, 0.028013686965144165, 0.76992386272899038, 0.10328491522277333, 0.12289402241206258,
        0.022103516485150958, 0.043225356676231119, 7.9955577599215557, 0.2469033550610838, 0.060600202003328996,
        2.0119406244662121, 0.64146324629534002, 0.20517821475887585, 0.21188182407733078, 0.18101213409680061,
        0.21188182407733078, 0.022440368832236362, 0.1641375154843448,
    ];

    #[test]
    fn character_and_saturn_goldens() {
        for k in 0..28 {
            let got = character_shape(k as i32 + 1, 0.5, 0.3);
            assert!((got - CHARACTER_AT_HALF[k]).abs() <= 1e-6, "character {}: {got}", k + 1);
            let got = saturn_curve(k as i32, 0.3);
            assert!((got - SATURN_AT_POS[k]).abs() <= 1e-6, "saturn + {k}: {got}");
            let got = saturn_curve(k as i32, -0.6);
            assert!((got - SATURN_AT_NEG[k]).abs() <= 1e-6, "saturn - {k}: {got}");
            let got = saturn_pre_db(k as i32, 0.5);
            assert!((got - SATURN_PRE[k]).abs() <= 1e-9, "pre {k}: {got}");
            let got = saturn_post_gain(k as i32, 0.5);
            assert!((got - SATURN_POST[k]).abs() <= 1e-9 * SATURN_POST[k].abs().max(1.0), "post {k}: {got}");
        }
        assert!((saturn_clip(2.0) - 1.0).abs() < 1e-7);
        let mut bits = 0u32;
        for s in 0..28 {
            if saturn_clip_style(s) {
                bits |= 1 << s;
            }
        }
        assert_eq!(bits, 0x0f8dffee);
        bits = 0;
        for k in 1..=28 {
            if law_character(k) {
                bits |= 1 << (k - 1);
            }
        }
        assert_eq!(bits, 0x000ecbff);
    }

    #[test]
    fn character_names_and_defaults() {
        assert_eq!(character_name(0), "Off");
        assert_eq!(character_name(1), "Glass valve");
        assert_eq!(character_name(28), "Wreck");
        assert!(character_data(0).is_none());
        assert_eq!(character_data(24).unwrap().name, "Blur");
        assert_eq!(character_data(25).unwrap().name, "Collapse");
        assert_eq!(saturn_style(0).curve, 2);
    }
}

// ---- the Ember front-end laws (MixSuite.h / MixSuite.cpp ember) ---------------------------------

pub const DRIVE: usize = 0;
pub const STYLE: usize = 1;
pub const MIX: usize = 5;
pub const BANDS: usize = 9;
pub const XOVER1: usize = 10;
pub const XOVER_SLOPE: usize = 13;
pub const BAND1_MIX: usize = 14;
pub const BAND1_LEVEL: usize = 15;
pub const BAND2_STYLE: usize = 16;
pub const BAND1_ON: usize = 29;
pub const VOICE: usize = 68;
pub const CHANNEL_MODE: usize = 83;
pub const BAND1_DRIVE_PAN: usize = 84;
pub const BAND1_PAN: usize = 88;
pub const BANDS_MORE: usize = 92;
pub const BAND5_STYLE: usize = 95;
pub const BAND5_ON: usize = 103;
pub const INPUT_PAN: usize = 125;
pub const OUTPUT_PAN: usize = 126;
pub const BAND1_CHARACTER: usize = 127;
pub const CROSS_SLOPE1: usize = 133;
pub const PROCESSING: usize = 138;
pub const LFO1_RATE: usize = 139;
pub const LFO1_SHAPE: usize = 140;
pub const LFO2_RATE: usize = 141;
pub const LFO2_SHAPE: usize = 142;
pub const ENV_ATTACK: usize = 143;
pub const ENV_RELEASE: usize = 144;
pub const MOD1_SOURCE: usize = 145;
pub const MOD1_TARGET: usize = 146;
pub const MOD1_AMOUNT: usize = 147;
pub const EFFECT_LAW: usize = 158;
pub const LAW: usize = 162;
pub const TAPE_SPEED: usize = 163;

pub const MAX_BANDS: usize = 6;
pub const FIRST_BANDS: usize = 4;
pub const EXTRA_FIELDS: usize = 9;
pub const MOD_SLOTS: usize = 4;
pub const MOD_TARGETS: usize = 27;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Tube,
    Tape,
    Transistor,
    Fuzz,
    Console,
    TubeBiased,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BandState {
    Normal,
    Solo,
    Mute,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModSource {
    Off,
    Lfo1,
    Lfo2,
    Envelope,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LfoShape {
    Sine,
    Triangle,
    Square,
    EaseIn,
    EaseOut,
}

pub const STYLES: i32 = 4;
pub const VOICES: i32 = 5;
pub const TAPE_SPEEDS: i32 = 5;
pub const LFO_SHAPES: i32 = 5;

pub fn style_of(v: f32) -> Style {
    match ((v.clamp(0.0, 1.0) as f64 * (STYLES - 1) as f64).round() as i32).clamp(0, STYLES - 1) {
        0 => Style::Tube,
        1 => Style::Tape,
        2 => Style::Transistor,
        _ => Style::Fuzz,
    }
}
pub fn drive_db(v: f32) -> f64 {
    lin(v, 0.0, 36.0)
}
pub fn tone_tilt(v: f32) -> f64 {
    lin(v, -1.0, 1.0)
}
pub fn low_cut_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_map(v, 20.0, 500.0) }
}
pub fn high_cut_hz(v: f32) -> f64 {
    if v >= 1.0 { 0.0 } else { log_map(v, 2000.0, 20000.0) }
}
pub fn oversampling(v: f32) -> i32 {
    if v < 0.25 { 2 } else if v < 0.75 { 4 } else { 8 }
}
pub fn voice_index(v: f32) -> i32 {
    ((v.clamp(0.0, 1.0) as f64 * VOICES as f64).round() as i32).clamp(0, VOICES)
}
pub fn tape_speed_index(v: f32) -> i32 {
    ((v.clamp(0.0, 1.0) as f64 * (TAPE_SPEEDS - 1) as f64).round() as i32).clamp(0, TAPE_SPEEDS - 1)
}
pub fn tape_speed_name(k: i32) -> &'static str {
    const NAMES: [&str; 5] = ["30 ips", "15 ips", "7.5 ips", "3.75 ips", "1.875 ips"];
    NAMES[k.clamp(0, TAPE_SPEEDS - 1) as usize]
}
pub fn voice_name(k: i32) -> &'static str {
    const NAMES: [&str; 6] = ["Off", "Tape pre", "Console", "Grit", "Triode", "Pentode"];
    NAMES[k.clamp(0, VOICES) as usize]
}
pub fn voice_style(k: i32) -> Style {
    const ST: [Style; 6] = [Style::Tube, Style::TubeBiased, Style::Console, Style::Transistor, Style::TubeBiased, Style::Tape];
    ST[k.clamp(0, VOICES) as usize]
}
pub fn low_cut_wide_hz(v: f32) -> f64 {
    if v <= 0.0 { 0.0 } else { log_map(v, 20.0, 1000.0) }
}
pub fn high_cut_wide_hz(v: f32) -> f64 {
    if v >= 1.0 { 0.0 } else { log_map(v, 1000.0, 20000.0) }
}
pub fn drive_steps(v: f32) -> f64 {
    drive_db(v) / 3.6
}
pub fn band_count(v: f32) -> usize {
    ((v.clamp(0.0, 1.0) as f64 * 3.0).round() as i32).clamp(0, 3) as usize + 1
}
pub fn crossover_hz(v: f32) -> f64 {
    log_map(v, 30.0, 18000.0)
}
pub fn crossover_value(hz: f64) -> f32 {
    ((hz / 30.0).ln() / 600.0f64.ln()).clamp(0.0, 1.0) as f32
}
pub fn slope_db_oct(v: f32) -> i32 {
    if v < 0.25 { 12 } else if v < 0.75 { 24 } else { 48 }
}
pub fn band_level_db(v: f32) -> f64 {
    lin(v, -18.0, 18.0)
}
pub fn band_state(v: f32) -> BandState {
    match ((v.clamp(0.0, 1.0) as f64 * 2.0).round() as i32).clamp(0, 2) {
        0 => BandState::Normal,
        1 => BandState::Solo,
        _ => BandState::Mute,
    }
}
pub fn input_db(v: f32) -> f64 {
    lin(v, -24.0, 24.0)
}
pub fn tone_db(v: f32) -> f64 {
    lin(v, -18.0, 18.0)
}
pub fn feedback_amount(v: f32) -> f64 {
    lin(v, 0.0, 1.0)
}
pub fn feedback_hz(v: f32) -> f64 {
    log_map(v, 10.0, 1000.0)
}
pub fn dynamics_amount(v: f32) -> f64 {
    lin(v, -1.0, 1.0)
}
pub fn pan_of(v: f32) -> f64 {
    (v as f64 * 2.0 - 1.0).clamp(-1.0, 1.0)
}
pub fn pan_scales(pan: f64) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0);
    ((if pan > 0.0 { 1.0 - pan } else { 1.0 }) as f32, (if pan < 0.0 { 1.0 + pan } else { 1.0 }) as f32)
}
pub fn mid_side(p: &EffectParams) -> bool {
    on(p[CHANNEL_MODE])
}
pub fn band_param(band: i32, field: i32) -> i32 {
    if band <= 0 {
        const FIRST: [i32; 4] = [STYLE as i32, DRIVE as i32, BAND1_MIX as i32, BAND1_LEVEL as i32];
        return FIRST[field.clamp(0, 3) as usize];
    }
    if band < FIRST_BANDS as i32 {
        return BAND2_STYLE as i32 + (band - 1) * 4 + field.clamp(0, 3);
    }
    BAND5_STYLE as i32 + (band.min(MAX_BANDS as i32 - 1) - FIRST_BANDS as i32) * 4 + field.clamp(0, 3)
}
pub fn active_bands(p: &EffectParams) -> usize {
    let more = ((p[BANDS_MORE].clamp(0.0, 1.0) as f64 * 2.0).round() as i32).clamp(0, 2);
    if more > 0 { FIRST_BANDS + more as usize } else { band_count(p[BANDS]) }
}
pub fn band_count_values(n: i32) -> (f32, f32) {
    let n = n.clamp(1, MAX_BANDS as i32);
    ((n.min(FIRST_BANDS as i32) - 1) as f32 / 3.0, if n <= FIRST_BANDS as i32 { 0.0 } else { (n - FIRST_BANDS as i32) as f32 / 2.0 })
}
pub fn character_index(v: f32) -> i32 {
    ((v.clamp(0.0, 1.0) as f64 * CHARACTERS as f64).round() as i32).clamp(0, CHARACTERS as i32)
}
pub fn measured_tape(p: &EffectParams) -> bool {
    on(p[LAW])
        && !on(p[VOICING])
        && active_bands(p) <= 1
        && style_of(p[STYLE]) == Style::Tape
        && voice_index(p[VOICE]) == 0
        && character_index(p[BAND1_CHARACTER]) == 0
        && feedback_amount(p[BAND1_ON + 6]) <= 0.0
}

pub fn band_drive_pan_param(band: i32) -> i32 {
    let band = band.clamp(0, MAX_BANDS as i32 - 1);
    if band < FIRST_BANDS as i32 { BAND1_DRIVE_PAN as i32 + band } else { 121 + band - FIRST_BANDS as i32 }
}
pub fn band_pan_param(band: i32) -> i32 {
    let band = band.clamp(0, MAX_BANDS as i32 - 1);
    if band < FIRST_BANDS as i32 { BAND1_PAN as i32 + band } else { 123 + band - FIRST_BANDS as i32 }
}
pub fn crossover_param(i: i32) -> i32 {
    let i = i.clamp(0, MAX_BANDS as i32 - 2);
    if i < 3 { XOVER1 as i32 + i } else { 93 + i - 3 }
}
pub fn character_param(band: i32) -> i32 {
    BAND1_CHARACTER as i32 + band.clamp(0, MAX_BANDS as i32 - 1)
}
pub fn band_extra(band: i32, field: i32) -> i32 {
    let band = band.clamp(0, MAX_BANDS as i32 - 1);
    let field = field.clamp(0, EXTRA_FIELDS as i32 - 1);
    if band < FIRST_BANDS as i32 {
        BAND1_ON as i32 + band * EXTRA_FIELDS as i32 + field
    } else {
        BAND5_ON as i32 + (band - FIRST_BANDS as i32) * EXTRA_FIELDS as i32 + field
    }
}

pub fn own_slope_db_oct(v: f32) -> i32 {
    const S: [i32; 6] = [0, 6, 12, 24, 36, 48];
    S[((v.clamp(0.0, 1.0) as f64 * 5.0).round() as i32).clamp(0, 5) as usize]
}
pub fn own_slope_value(db_oct: i32) -> f32 {
    const S: [i32; 5] = [6, 12, 24, 36, 48];
    for (k, &s) in S.iter().enumerate() {
        if db_oct <= s {
            return (k + 1) as f32 / 5.0;
        }
    }
    1.0
}
pub fn crossover_slope_db_oct(p: &EffectParams, k: i32) -> i32 {
    let own = own_slope_db_oct(p[CROSS_SLOPE1 + k.clamp(0, MAX_BANDS as i32 - 2) as usize]);
    if own > 0 { own } else { slope_db_oct(p[XOVER_SLOPE]) }
}
pub fn linear_phase(p: &EffectParams) -> bool {
    on(p[PROCESSING])
}
pub fn linear_low(hz: f64, crossover_hz: f64, slope_db_oct: i32) -> f64 {
    let x = hz.max(0.0) / crossover_hz.max(1.0);
    1.0 / (1.0 + x.powf(slope_db_oct.max(6) as f64 / 6.0))
}

// ---- modulation laws ---------------------------------------------------------------------------
pub fn mod_source_of(v: f32) -> ModSource {
    match ((v.clamp(0.0, 1.0) as f64 * 3.0).round() as i32).clamp(0, 3) {
        0 => ModSource::Off,
        1 => ModSource::Lfo1,
        2 => ModSource::Lfo2,
        _ => ModSource::Envelope,
    }
}
pub fn mod_target_of(v: f32) -> i32 {
    ((v.clamp(0.0, 1.0) as f64 * (MOD_TARGETS - 1) as f64).round() as i32).clamp(0, MOD_TARGETS as i32 - 1)
}
pub fn mod_target_name(t: i32) -> &'static str {
    const NAMES: [&str; MOD_TARGETS] = [
        "None", "Input gain", "Output gain", "Mix", "B1 drive", "B2 drive", "B3 drive", "B4 drive", "B5 drive", "B6 drive",
        "B1 level", "B2 level", "B3 level", "B4 level", "B5 level", "B6 level", "B1 mix", "B2 mix", "B3 mix", "B4 mix",
        "B5 mix", "B6 mix", "Crossover 1", "Crossover 2", "Crossover 3", "Crossover 4", "Crossover 5",
    ];
    NAMES[t.clamp(0, MOD_TARGETS as i32 - 1) as usize]
}
pub fn mod_target_param(t: i32) -> i32 {
    if t <= 0 || t >= MOD_TARGETS as i32 {
        return -1;
    }
    match t {
        1 => 28, // inputGain
        2 => 6,  // output
        3 => 5,  // mix
        4..=9 => band_param(t - 4, 1),
        10..=15 => band_param(t - 10, 3),
        16..=21 => band_param(t - 16, 2),
        _ => crossover_param(t - 22),
    }
}
pub fn mod_delta(t: i32, units: f64) -> f64 {
    if t <= 0 || t >= MOD_TARGETS as i32 {
        return 0.0;
    }
    match t {
        1 => units * 72.0 / 48.0,
        2 => units * 72.0 / 36.0,
        3 => units,
        16..=21 => units,
        4..=9 => units * 30.0 / 36.0,
        10..=15 => units * 72.0 / 36.0,
        _ => units * 450.0f64.ln() / 600.0f64.ln(),
    }
}
fn table_law(t: &[f64], v: f32) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64 * (t.len() - 1) as f64;
    let i = (x as usize).min(t.len() - 2);
    t[i] + (t[i + 1] - t[i]) * (x - i as f64)
}
fn table_inverse(t: &[f64], y: f64) -> f32 {
    if y <= t[0] {
        return 0.0;
    }
    for i in 0..t.len() - 1 {
        if y <= t[i + 1] {
            return ((i as f64 + (y - t[i]) / (t[i + 1] - t[i]).max(1e-12)) / (t.len() - 1) as f64) as f32;
        }
    }
    1.0
}
const RATE_TABLE: [f64; 21] = [
    0.02, 0.145, 0.27, 0.395, 0.52, 1.02, 1.52, 2.02, 2.52, 3.02, 3.52, 6.395, 9.27, 12.145, 15.019, 32.519, 50.018,
    100.02, 150.01, 250.01, 500.0,
];
const LEVEL_TABLE: [f64; 21] = [
    0.0, 0.001, 0.002, 0.018, 0.034, 0.05, 0.072, 0.094, 0.116, 0.138, 0.16, 0.21, 0.26, 0.31, 0.36, 0.498, 0.635, 0.773,
    0.91, 0.955, 1.0,
];
const ATTACK_TABLE: [f64; 41] = [
    1.0, 4.33, 7.66, 10.99, 14.32, 17.65, 20.98, 25.97, 30.97, 34.81, 38.65, 42.5, 46.34, 50.18, 56.66, 63.79, 70.93,
    78.42, 85.92, 93.41, 100.9, 108.4, 115.9, 123.4, 130.9, 143.4, 155.8, 168.3, 185.1, 202.9, 220.8, 253.2, 285.7,
    318.2, 350.6, 405.6, 460.5, 560.4, 660.3, 793.5, 1000.0,
];
const RELEASE_TABLE: [f64; 41] = [
    50.0, 66.5, 83.0, 99.5, 116.0, 132.5, 149.0, 173.7, 198.5, 217.5, 236.6, 255.6, 274.7, 293.7, 325.8, 361.1, 396.5,
    433.6, 470.7, 507.9, 545.0, 582.1, 619.2, 656.4, 693.5, 755.4, 817.2, 879.1, 962.2, 1051.0, 1139.0, 1300.0, 1461.0,
    1622.0, 1782.0, 2055.0, 2327.0, 2822.0, 3317.0, 3977.0, 5000.0,
];
pub fn mod_amount(v: f32) -> f64 {
    let d = 2.0 * v.clamp(0.0, 1.0) as f64 - 1.0;
    let m = table_law(&LEVEL_TABLE, d.abs() as f32);
    if d < 0.0 { -m } else { m }
}
pub fn mod_amount_value(level: f64) -> f32 {
    let m = table_inverse(&LEVEL_TABLE, level.abs().min(1.0));
    (0.5 + if level < 0.0 { -0.5 } else { 0.5 } * m as f64) as f32
}
pub fn lfo_rate_hz(v: f32) -> f64 {
    table_law(&RATE_TABLE, v)
}
pub fn lfo_rate_value(hz: f64) -> f32 {
    table_inverse(&RATE_TABLE, hz)
}
pub fn lfo_shape_of(v: f32) -> LfoShape {
    match ((v.clamp(0.0, 1.0) as f64 * 4.0).round() as i32).clamp(0, 4) {
        0 => LfoShape::Sine,
        1 => LfoShape::Triangle,
        2 => LfoShape::Square,
        3 => LfoShape::EaseIn,
        _ => LfoShape::EaseOut,
    }
}
pub fn lfo_value(s: LfoShape, phase: f64) -> f64 {
    let phase = phase - phase.floor();
    let first = phase < 0.5;
    let u = (if first { phase } else { phase - 0.5 }) * 2.0;
    if s == LfoShape::Square {
        return if first { 1.0 } else { -1.0 };
    }
    let f = match s {
        LfoShape::Sine => 0.5 - 0.5 * (PI * u).cos(),
        LfoShape::EaseIn => u * u,
        LfoShape::EaseOut => u.sqrt(),
        _ => u,
    };
    let from = if first { -1.0 } else { 1.0 };
    from + (-2.0 * from) * f
}
pub fn env_attack_ms(v: f32) -> f64 {
    table_law(&ATTACK_TABLE, v)
}
pub fn env_release_ms(v: f32) -> f64 {
    table_law(&RELEASE_TABLE, v)
}
pub fn env_source(follower_db: f64) -> f64 {
    ((follower_db + 60.7) / 30.0).max(0.0)
}
pub fn modulated(p: &EffectParams) -> bool {
    for k in 0..MOD_SLOTS {
        if mod_source_of(p[MOD1_SOURCE + 3 * k]) != ModSource::Off
            && mod_target_of(p[MOD1_TARGET + 3 * k]) != 0
            && mod_amount(p[MOD1_AMOUNT + 3 * k]).abs() > 1e-9
        {
            return true;
        }
    }
    false
}
pub fn measured_effects(p: &EffectParams) -> bool {
    on(p[EFFECT_LAW])
}
pub fn collapse_ratio(reference_drive: f64) -> f64 {
    (-2.0 * reference_drive.clamp(0.0, 1.0)).exp2()
}
pub fn reference_drive(drive_db: f64) -> f64 {
    (drive_db / 30.0).clamp(0.0, 1.0)
}

pub fn shape(s: Style, x: f32) -> f32 {
    match s {
        Style::Tube => {
            const BIAS: f32 = 0.15;
            const KNEE: f32 = 2.0;
            let tb = BIAS.tanh();
            KNEE * ((x / KNEE + BIAS).tanh() - tb) / (1.0 - tb * tb)
        }
        Style::TubeBiased => {
            const BIAS: f32 = 0.35;
            let tb = BIAS.tanh();
            ((x + BIAS).tanh() - tb) / (1.0 - tb * tb)
        }
        Style::Tape => x / (1.0 + x * x).sqrt(),
        Style::Transistor => {
            let a = x.abs();
            let a2 = a * a;
            x / (1.0 + a2 * a2).sqrt().sqrt()
        }
        Style::Console => {
            const BIAS: f32 = 0.12;
            let f = |u: f32| {
                let a = u.abs();
                u / (1.0 + a.powf(2.5)).powf(0.4)
            };
            f(x + BIAS) - f(BIAS)
        }
        Style::Fuzz => {
            if x >= 0.0 {
                let y = x / 0.6;
                let y2 = y * y;
                let y4 = y2 * y2;
                0.6 * y / (1.0 + y4 * y4).sqrt().sqrt().sqrt()
            } else {
                (1.5 * x).tanh() / 1.5
            }
        }
    }
}

// ---- character EQ stages (MixSuite.cpp saturnSections / CharacterStage) -------------------------

use crate::biquad::Biquad;
use crate::ember_tables::SaturnFilter;

/// Designs one Saturn filter into `out` (at most its length), returning the number of sections.
pub fn saturn_sections(out: &mut [Biquad], f: SaturnFilter, sr: f64) -> usize {
    let hz = (f.hz as f64).min(0.48 * sr);
    let w = 2.0 * PI * hz / sr;
    let cw = w.cos();
    let sw = w.sin();
    let mut n = 0usize;
    if f.type_ == 7 || f.type_ == 2 || f.type_ == 5 {
        if n >= out.len() {
            return n;
        }
        let b = &mut out[n];
        n += 1;
        let a = 10.0f64.powf(f.db as f64 / 40.0);
        let alpha = sw / (2.0 * (f.q as f64).max(0.01));
        if f.type_ == 7 {
            b.set(1.0 + alpha * a, -2.0 * cw, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cw, 1.0 - alpha / a);
        } else {
            let sq = 2.0 * a.sqrt() * alpha;
            if f.type_ == 5 {
                b.set(
                    a * ((a + 1.0) + (a - 1.0) * cw + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                    a * ((a + 1.0) + (a - 1.0) * cw - sq),
                    (a + 1.0) - (a - 1.0) * cw + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * cw),
                    (a + 1.0) - (a - 1.0) * cw - sq,
                );
            } else {
                b.set(
                    a * ((a + 1.0) - (a - 1.0) * cw + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                    a * ((a + 1.0) - (a - 1.0) * cw - sq),
                    (a + 1.0) + (a - 1.0) * cw + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                    (a + 1.0) + (a - 1.0) * cw - sq,
                );
            }
        }
        return n;
    }
    let high = f.type_ == 3;
    const ORDERS: [i32; 7] = [1, 2, 3, 4, 5, 6, 8];
    let order = ORDERS[f.slope.clamp(0, 6) as usize];
    if order % 2 == 1 {
        if n >= out.len() {
            return n;
        }
        let b = &mut out[n];
        n += 1;
        let k = (w / 2.0).tan();
        if high {
            b.set(1.0, -1.0, 0.0, 1.0 + k, k - 1.0, 0.0);
        } else {
            b.set(k, k, 0.0, 1.0 + k, k - 1.0, 0.0);
        }
    }
    let pairs = order / 2;
    for j in 0..pairs {
        if n >= out.len() {
            return n;
        }
        let b = &mut out[n];
        n += 1;
        let mut q = 1.0
            / (2.0 * (PI * (2.0 * (pairs - 1 - j) as f64 + 1.0 + (order % 2) as f64) / (2.0 * order as f64)).cos());
        if j == pairs - 1 {
            q *= f.q as f64;
        }
        let alpha = sw / (2.0 * q);
        if high {
            b.set((1.0 + cw) / 2.0, -(1.0 + cw), (1.0 + cw) / 2.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha);
        } else {
            b.set((1.0 - cw) / 2.0, 1.0 - cw, (1.0 - cw) / 2.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha);
        }
    }
    n
}

/// The EQ half of a band's character stage: its cookbook sections and gain.
#[derive(Clone)]
pub struct CharacterEq {
    sections: usize,
    eq: [Biquad; 9],
    eq_gain: f32,
}

impl Default for CharacterEq {
    fn default() -> Self {
        Self { sections: 0, eq: [Biquad::new(); 9], eq_gain: 1.0 }
    }
}

impl CharacterEq {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn reset(&mut self) {
        for b in &mut self.eq {
            b.reset();
        }
    }
    pub fn saturating(&self) -> bool {
        false
    }
    /// Designs character `k` (1 … 28) at sample rate `sr`.
    pub fn configure(&mut self, k: i32, sr: f64) {
        if k <= 0 || k > CHARACTERS as i32 {
            self.sections = 0;
            self.eq_gain = 1.0;
            return;
        }
        let c = &CHARACTER_TABLE[k as usize - 1];
        self.sections = 0;
        for _ in 0..c.high_passes {
            if self.sections >= 9 {
                break;
            }
            self.eq[self.sections].filter(sr, 1, c.hp_hz as f64, c.hp_q as f64);
            self.sections += 1;
        }
        for _ in 0..c.low_passes {
            if self.sections >= 9 {
                break;
            }
            self.eq[self.sections].filter(sr, 0, c.lp_hz as f64, c.lp_q as f64);
            self.sections += 1;
        }
        for i in 0..3 {
            if self.sections >= 9 || c.bell_db[i].abs() <= 0.01 {
                continue;
            }
            self.eq[self.sections].peaking(sr, (c.bell_hz[i] as f64).min(sr * 0.45), c.bell_q[i] as f64, c.bell_db[i] as f64);
            self.sections += 1;
        }
        self.eq_gain = db_to_gain(c.eq_db as f64) as f32;
    }
    pub fn sections(&self) -> usize {
        self.sections
    }
    pub fn gain(&self) -> f32 {
        self.eq_gain
    }
    /// Both channels through the EQ, then its gain.
    pub fn process(&mut self, a: f32, b: f32) -> (f32, f32) {
        let (mut a, mut b) = (a, b);
        for i in 0..self.sections {
            a = self.eq[i].process(a, 0);
            b = self.eq[i].process(b, 1);
        }
        (a * self.eq_gain, b * self.eq_gain)
    }
}

#[cfg(test)]
mod multiband_tests {
    use super::*;

    fn close(a: f64, b: f64, t: f64) -> bool {
        (a - b).abs() <= t * b.abs().max(1.0)
    }

    // Reference: the C++ Ember front-end laws (MixSuite.cpp), same inputs.
    #[test]
    fn multiband_and_modulation_goldens() {
        assert_eq!(style_of(0.0), Style::Tube);
        assert_eq!(style_of(0.34), Style::Tape);
        assert_eq!(style_of(0.5), Style::Transistor);
        assert_eq!(style_of(1.0), Style::Fuzz);
        assert!(close(drive_db(0.5), 18.0, 1e-6));
        assert!(close(tone_tilt(0.3), -0.399999976, 1e-6));
        assert!(close(low_cut_hz(0.4), 72.4779678, 1e-6));
        assert!(close(high_cut_hz(0.4), 5023.77293, 1e-6));
        assert_eq!([oversampling(0.1), oversampling(0.5), oversampling(0.9)], [2, 4, 8]);
        assert_eq!(voice_index(0.5), 3);
        assert_eq!(tape_speed_index(0.5), 2);
        assert_eq!(voice_style(4), Style::TubeBiased);
        assert!(close(low_cut_wide_hz(0.4), 95.6352522, 1e-6));
        assert!(close(high_cut_wide_hz(0.4), 3314.45408, 1e-6));
        assert!(close(drive_steps(0.5), 5.0, 1e-6));
        assert_eq!(band_count(0.5), 3);
        assert!(close(crossover_hz(0.5), 734.846923, 1e-6));
        assert!(close(crossover_value(1234.0) as f64, 0.58103168, 1e-6));
        assert_eq!([slope_db_oct(0.1), slope_db_oct(0.5), slope_db_oct(0.9)], [12, 24, 48]);
        assert!(close(band_level_db(0.3), -7.19999957, 1e-6));
        assert_eq!(band_state(0.6), BandState::Solo);
        assert!(close(input_db(0.3), -9.59999943, 1e-6));
        assert!(close(tone_db(0.3), -7.19999957, 1e-6));
        assert!(close(feedback_amount(0.4), 0.400000006, 1e-6));
        assert!(close(feedback_hz(0.4), 63.0957362, 1e-6));
        assert!(close(dynamics_amount(0.4), -0.199999988, 1e-6));
        assert!(close(pan_of(0.2), -0.599999994, 1e-6));
        let (pa, pb) = pan_scales(-0.4);
        assert_eq!((pa, pb), (1.0, 0.600000024));
        assert_eq!([band_param(0, 0), band_param(0, 3), band_param(2, 1), band_param(5, 2)], [1, 15, 21, 101]);
        assert_eq!(character_param(3), 130);
        assert_eq!([band_extra(1, 6), band_extra(5, 8)], [44, 120]);
        assert_eq!([crossover_param(2), crossover_param(4)], [12, 94]);
        let mut p = [0.0f32; 192];
        p[BANDS] = 0.5;
        assert_eq!(active_bands(&p), 3);
        p[BANDS_MORE] = 0.5;
        assert_eq!(active_bands(&p), 5);
        assert_eq!(band_count_values(1), (0.0, 0.0));
        assert_eq!(band_count_values(4), (1.0, 0.0));
        assert_eq!(band_count_values(5), (1.0, 0.5));
        assert_eq!(band_count_values(6), (1.0, 1.0));
        assert!(close((band_count_values(2).0) as f64, 0.333333343, 1e-6));
        assert_eq!(character_index(0.5), 14);
        assert_eq!([own_slope_db_oct(0.0), own_slope_db_oct(0.5), own_slope_db_oct(1.0)], [0, 24, 48]);
        assert!(close(own_slope_value(24) as f64, 0.600000024, 1e-6));
        assert_eq!(own_slope_value(48), 1.0);
        p[XOVER_SLOPE] = 0.5;
        assert_eq!(crossover_slope_db_oct(&p, 1), 24);
        assert!(close(linear_low(1000.0, 500.0, 24), 0.0588235294, 1e-9));
        assert_eq!(mod_source_of(0.5), ModSource::Lfo2);
        assert_eq!(mod_target_of(0.5), 13);
        assert_eq!(mod_target_param(10), 15);
        assert!(close(mod_delta(10, 0.5), 1.0, 1e-9));
        assert!(close(mod_delta(1, 0.5), 0.75, 1e-9));
        assert!(close(mod_delta(22, 0.5), 0.477514051, 1e-6));
        assert!(close(mod_amount(0.3), -0.11599999, 1e-6));
        assert!(close(mod_amount_value(0.2) as f64, 0.769999981, 1e-6));
        assert!(close(lfo_rate_hz(0.3), 1.52000012, 1e-6));
        assert!(close(lfo_rate_value(2.0) as f64, 0.34799999, 1e-6));
        assert_eq!(lfo_shape_of(0.7), LfoShape::EaseIn);
        let lfo_expected = [0.309016994, 0.2, 1.0, -0.28, 0.549193338];
        for (s, want) in [LfoShape::Sine, LfoShape::Triangle, LfoShape::Square, LfoShape::EaseIn, LfoShape::EaseOut]
            .iter()
            .zip(lfo_expected)
        {
            assert!(close(lfo_value(*s, 0.3), want, 1e-6));
        }
        assert!(close(env_attack_ms(0.5), 100.9, 1e-6));
        assert!(close(env_release_ms(0.5), 545.0, 1e-6));
        assert!(close(env_source(-30.0), 1.02333333, 1e-6));
        assert!(close(collapse_ratio(0.4), 0.574349177, 1e-6));
        assert!(close(shape(Style::Tube, 0.3) as f64, 0.291312635, 1e-6));
        assert!(close(shape(Style::Tape, 0.3) as f64, 0.287347883, 1e-6));
        assert!(close(shape(Style::Fuzz, 0.3) as f64, 0.299853861, 1e-6));
        assert!(close(shape(Style::Fuzz, -0.3) as f64, -0.281266004, 1e-6));
    }

    #[test]
    fn character_eq_designs_stable_sections() {
        let mut eq = CharacterEq::new();
        for k in 1..=28 {
            eq.configure(k, 48000.0);
            let (mut a, mut b) = (1.0f32, -1.0f32);
            for _ in 0..1000 {
                let (x, y) = eq.process(a, b);
                a = if x.is_finite() { x * 0.5 } else { 0.0 };
                b = if y.is_finite() { y * 0.5 } else { 0.0 };
            }
            assert!(a.is_finite() && b.is_finite(), "character {k}");
            assert!(eq.gain().is_finite());
        }
    }
}
