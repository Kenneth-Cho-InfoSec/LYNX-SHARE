//! Port of `src/core/DynamicsSuite.{h,cpp}` (REA_rodada108): LYNX's dynamics suite — the Crest
//! Compressor, the Prism Multiband and the Sentry Gate, designed against black-box measurements of the
//! reference mixing plugins (docs/analise/MEASURE_fabfilter.md) and the published literature cited there.
//!
//! Parameters are 0..1 in the model (`EffectParams`); the laws below map them to real units. Latency
//! depends only on the look-ahead switches and the oversampling choice and is reported before the first
//! block for slots built with initial parameters, so PDC is planned correctly (issue #113).
//!
//! Meters (`Effect::control_output`): Crest / Sentry: 0 = gain reduction 0..1 over 0..30 dB, 2 = input
//! peak, 3 = output peak; Prism: 0..3 = the bands' gain change in dB / 30, 4 = input peak, 5 = output peak.

use crate::biquad::Biquad;
use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
use crate::mixsuite::{db_to_gain, gain_to_db, lin, log_map, on, PI};
use crate::oversampler::Oversampler;
use std::any::Any;

#[inline]
pub(crate) fn coef(ms: f64, sr: f64) -> f64 {
    if ms <= 0.0 {
        0.0
    } else {
        (-1.0 / (ms * 0.001 * sr)).exp()
    }
}

pub(crate) fn pick(v: f32, n: i32) -> i32 {
    ((v.clamp(0.0, 1.0) * (n - 1) as f32).round() as i32).clamp(0, n - 1)
}

/// The shared ratio law: 1 .. 100 : 1 (0.5 ≈ 2.7 : 1, 0.6 ≈ 4.5 : 1, 0.75 ≈ 11 : 1).
pub(crate) fn ratio_law(v: f32) -> f64 {
    (100.0f64.ln() * (v.clamp(0.0, 1.0) as f64).powf(2.2)).exp()
}
pub(crate) fn ratio_law_value(r: f64) -> f32 {
    (r.max(1.0).ln() / 100.0f64.ln()).powf(1.0 / 2.2).clamp(0.0, 1.0) as f32
}

/// Giannoulis et al. eq. (4): reduction (dB, >= 0) for an overshoot `o` (dB above the threshold),
/// slope s = 1 - 1/R.
pub(crate) fn knee_curve(o: f64, s: f64, knee: f64) -> f64 {
    if 2.0 * o <= -knee {
        return 0.0;
    }
    if knee > 0.0 && 2.0 * o.abs() < knee {
        return s * (o + knee * 0.5) * (o + knee * 0.5) / (2.0 * knee);
    }
    s * o
}

pub(crate) fn block_peak(l: &[f32], r: &[f32], n: usize) -> f32 {
    let mut p = 0.0f32;
    for i in 0..n {
        p = p.max(l[i].abs()).max(r[i].abs());
    }
    p.min(1.0)
}

/// Stereo delay line, fixed capacity (no allocation after construction).
#[derive(Clone, Debug)]
pub(crate) struct StereoDelay {
    l: Vec<f32>,
    r: Vec<f32>,
    pos: usize,
    len: usize,
}

pub(crate) const DELAY_CAPACITY: usize = 8192; // 20 ms look-ahead at 192 kHz + the oversampler, with room

impl Default for StereoDelay {
    fn default() -> Self {
        Self { l: vec![0.0; DELAY_CAPACITY], r: vec![0.0; DELAY_CAPACITY], pos: 0, len: 0 }
    }
}

impl StereoDelay {
    pub(crate) fn set_length(&mut self, n: i32) {
        let n = n.clamp(0, DELAY_CAPACITY as i32 - 1) as usize;
        if n != self.len {
            self.len = n;
            self.reset();
        }
    }
    pub(crate) fn len(&self) -> i32 {
        self.len as i32
    }
    pub(crate) fn reset(&mut self) {
        self.l.fill(0.0);
        self.r.fill(0.0);
        self.pos = 0;
    }
    pub(crate) fn process(&mut self, a: &mut f32, b: &mut f32) {
        if self.len == 0 {
            return;
        }
        self.l[self.pos] = *a;
        self.r[self.pos] = *b;
        let mut rd = self.pos as i32 - self.len as i32;
        if rd < 0 {
            rd += DELAY_CAPACITY as i32;
        }
        *a = self.l[rd as usize];
        *b = self.r[rd as usize];
        self.pos += 1;
        if self.pos == DELAY_CAPACITY {
            self.pos = 0;
        }
    }
}

/// Mono float delay (the side chain's gain against the look-ahead).
#[derive(Clone, Debug)]
pub(crate) struct MonoDelay {
    d: Vec<f32>,
    pos: usize,
    len: usize,
}

impl Default for MonoDelay {
    fn default() -> Self {
        Self { d: vec![0.0; DELAY_CAPACITY], pos: 0, len: 0 }
    }
}

impl MonoDelay {
    pub(crate) fn set_length(&mut self, n: i32) {
        self.len = n.clamp(0, DELAY_CAPACITY as i32 - 1) as usize;
    }
    pub(crate) fn len(&self) -> i32 {
        self.len as i32
    }
    pub(crate) fn reset(&mut self) {
        self.d.fill(0.0);
        self.pos = 0;
    }
    pub(crate) fn process(&mut self, x: f32) -> f32 {
        if self.len == 0 {
            return x;
        }
        self.d[self.pos] = x;
        let mut rd = self.pos as i32 - self.len as i32;
        if rd < 0 {
            rd += DELAY_CAPACITY as i32;
        }
        let y = self.d[rd as usize];
        self.pos += 1;
        if self.pos == DELAY_CAPACITY {
            self.pos = 0;
        }
        y
    }
}

/// First-order DC blocker (stereo).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DcBlock {
    a: f64,
    x1: [f64; 2],
    y1: [f64; 2],
}

impl Default for DcBlock {
    fn default() -> Self {
        Self { a: 0.9995, x1: [0.0; 2], y1: [0.0; 2] }
    }
}

impl DcBlock {
    pub(crate) fn set(&mut self, sr: f64) {
        self.a = (-2.0 * PI * 5.0 / sr).exp();
    }
    pub(crate) fn reset(&mut self) {
        self.x1 = [0.0; 2];
        self.y1 = [0.0; 2];
    }
    pub(crate) fn process(&mut self, x: f32, c: usize) -> f32 {
        let y = x as f64 - self.x1[c] + self.a * self.y1[c];
        self.x1[c] = x as f64;
        self.y1[c] = y;
        y as f32
    }
}

/// The live meters (atomics in the C++, read lock-free by the UI).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LiveMeters {
    pub v: [f32; 14],
}

impl LiveMeters {
    pub(crate) fn read(&self, k: usize) -> f32 {
        if k < 14 { self.v[k] } else { 0.0 }
    }
    pub(crate) fn set(&mut self, k: usize, x: f32) {
        if k < 14 {
            self.v[k] = x;
        }
    }
}

pub(crate) fn hz_text(f: f64) -> String {
    if f >= 1000.0 {
        format!("{:.2} kHz", f / 1000.0)
    } else {
        format!("{:.0} Hz", f)
    }
}

pub(crate) fn ms_text(ms: f64) -> String {
    if ms >= 1000.0 {
        format!("{:.2} s", ms / 1000.0)
    } else if ms >= 100.0 {
        format!("{:.0} ms", ms)
    } else if ms >= 10.0 {
        format!("{:.1} ms", ms)
    } else {
        format!("{:.2} ms", ms)
    }
}

pub(crate) fn ratio_text(r: f64) -> String {
    if r >= 99.5 {
        "100 : 1".to_string()
    } else if r < 10.0 {
        format!("{r:.2} : 1")
    } else {
        format!("{r:.1} : 1")
    }
}

// ====================================================================================== Sentry Gate

pub mod sentry {
    use super::*;

    pub const STYLE: usize = 0;
    pub const THRESHOLD: usize = 1;
    pub const RATIO: usize = 2;
    pub const RANGE: usize = 3;
    pub const ATTACK: usize = 4;
    pub const RELEASE: usize = 5;
    pub const HOLD: usize = 6;
    pub const KNEE: usize = 7;
    pub const LOOKAHEAD: usize = 8;
    pub const LOOKAHEAD_ON: usize = 9;
    pub const HIGH_PASS: usize = 10;
    pub const LOW_PASS: usize = 11;
    pub const SC_EXTERNAL: usize = 12;
    pub const SC_LISTEN: usize = 13;
    pub const UP_THRESHOLD: usize = 14;
    pub const UP_RATIO: usize = 15;
    pub const DRY: usize = 16;
    pub const OUTPUT: usize = 17;
    pub const CHANNEL_MODE: usize = 18;
    pub const SC_GAIN_L: usize = 19;
    pub const SC_MIX_L: usize = 20;
    pub const SC_GAIN_R: usize = 21;
    pub const SC_MIX_R: usize = 22;
    pub const WET_PAN: usize = 23;
    pub const DRY_PAN: usize = 24;
    pub const DUCKING: usize = 25;
    pub const INPUT: usize = 26;
    pub const OVERSAMPLING: usize = 27;
    /// round 190v (appended; on for new instances): the Vocal style's noise reduction.
    pub const LAW: usize = 28;
    /// round 190dm (appended; default Level): the transient trigger.
    pub const TRIGGER: usize = 29;
    pub const SENSITIVITY: usize = 30;
    pub const RELEASE_SHAPE: usize = 31;
    pub const COUNT: usize = 32;
    /// round 190lp, hidden: revision 1 runs the level gate refitted black-box on the reference's renders.
    pub const REVISION: usize = COUNT;

    pub const STYLES: i32 = 5;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Style {
        Classic = 0,
        Clean = 1,
        Vocal = 2,
        Guitar = 3,
        Upward = 4,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Shape {
        Smooth = 0,
        Mid = 1,
        Sharp = 2,
    }

    pub fn style_of(v: f32) -> Style {
        match pick(v, STYLES) {
            1 => Style::Clean,
            2 => Style::Vocal,
            3 => Style::Guitar,
            4 => Style::Upward,
            _ => Style::Classic,
        }
    }
    pub fn style_value(s: Style) -> f32 {
        (s as i32) as f32 / (STYLES - 1) as f32
    }
    pub fn threshold_db(v: f32) -> f64 {
        lin(v, -60.0, 0.0)
    }
    pub fn ratio_of(v: f32) -> f64 {
        ratio_law(v)
    }
    pub fn range_db(v: f32) -> f64 {
        lin(v, 0.0, 100.0)
    }
    pub fn attack_ms(v: f32) -> f64 {
        1000.0 * (v.clamp(0.0, 1.0) as f64).powf(4.0)
    }
    pub fn release_ms(v: f32) -> f64 {
        5000.0 * (v.clamp(0.0, 1.0) as f64).powf(3.0)
    }
    pub fn hold_ms(v: f32) -> f64 {
        250.0 * v as f64 * v as f64
    }
    pub fn knee_db(v: f32) -> f64 {
        lin(v, 0.0, 30.0)
    }
    pub fn lookahead_ms(v: f32) -> f64 {
        lin(v, 0.0, 10.0)
    }
    pub fn filter_hz(v: f32) -> f64 {
        log_map(v, 5.0, 30000.0)
    }
    pub fn filter_value(hz: f64) -> f32 {
        let hz = hz.clamp(5.0, 30000.0);
        ((hz / 5.0).ln() / (30000.0f64 / 5.0).ln()).clamp(0.0, 1.0) as f32
    }
    pub fn up_threshold_db(v: f32) -> f64 {
        lin(v, -30.0, 0.0)
    }
    pub fn up_ratio_of(v: f32) -> f64 {
        lin(v, 1.0, 3.0)
    }
    pub fn sc_gain_db(v: f32) -> f64 {
        lin(v, -36.0, 36.0)
    }
    pub fn mix_of(v: f32) -> f64 {
        lin(v, -1.0, 1.0)
    }
    pub fn pan_of(v: f32) -> f64 {
        lin(v, -1.0, 1.0)
    }

    // style families (fitted to MEASURE_fabfilter §7): where an expander starts under the threshold (divided by
    // ratio - 1, so a gate of high ratio opens right at the threshold), the fastest opening, release = base + scale
    // x knob, the share of the hold knob that delays the release
    #[derive(Clone, Copy)]
    struct StyleDef {
        offset_db: f64,
        attack_min_ms: f64,
        attack_scale: f64,
        release_base_ms: f64,
        release_scale: f64,
        hold_scale: f64,
    }
    const STYLE_DEFS: [StyleDef; 5] = [
        StyleDef { offset_db: 7.9, attack_min_ms: 0.0, attack_scale: 0.49, release_base_ms: 45.0, release_scale: 0.10, hold_scale: 0.50 }, // classic
        StyleDef { offset_db: 4.3, attack_min_ms: 0.15, attack_scale: 0.49, release_base_ms: 120.0, release_scale: 0.25, hold_scale: 0.50 }, // clean
        StyleDef { offset_db: 0.2, attack_min_ms: 17.0, attack_scale: 0.49, release_base_ms: 100.0, release_scale: 0.20, hold_scale: 0.50 }, // vocal
        StyleDef { offset_db: 0.0, attack_min_ms: 0.7, attack_scale: 0.49, release_base_ms: 20.0, release_scale: 0.05, hold_scale: 0.60 }, // guitar
        StyleDef { offset_db: 0.0, attack_min_ms: 0.0, attack_scale: 0.49, release_base_ms: 273.0, release_scale: 2.73, hold_scale: 0.50 }, // upward
    ];
    const GUITAR_WAIT_MS: f64 = 110.0;

    // round 190lp, revision 1 (hidden `revision`): the level gate refitted black-box on the reference's renders.
    #[derive(Clone, Copy)]
    struct GateLaw1 {
        attack_min_ms: f64,
        attack_scale: f64,
        release_base_ms: f64,
        release_scale: f64,
        hold_scale: f64,
        wait_ms: f64,
        pole2: f64,
        wait_release: f64,
        attack_pole2: f64,
        slew_db: f64,
        attack_linear: f64,
        rms_ms: f64,
        own: bool,
    }
    const GATE_LAWS1: [GateLaw1; 5] = [
        GateLaw1 { attack_min_ms: 0.0, attack_scale: 0.49, release_base_ms: 16.0, release_scale: 0.3, hold_scale: 0.50, wait_ms: 0.0, pole2: 0.5, wait_release: 0.08, attack_pole2: 0.0, slew_db: 20.0, attack_linear: 1.0, rms_ms: 0.0, own: true },
        GateLaw1 { attack_min_ms: 0.15, attack_scale: 0.49, release_base_ms: 60.0, release_scale: 0.5, hold_scale: 0.50, wait_ms: 0.0, pole2: 0.5, wait_release: 0.05, attack_pole2: 0.0, slew_db: 10.0, attack_linear: 1.0, rms_ms: 0.0, own: true },
        GateLaw1 { attack_min_ms: 4.0, attack_scale: 0.49, release_base_ms: 66.7, release_scale: 0.5, hold_scale: 0.50, wait_ms: 0.0, pole2: 1.0, wait_release: 0.0, attack_pole2: 0.0, slew_db: 0.0, attack_linear: 0.0, rms_ms: 0.0, own: false },
        GateLaw1 { attack_min_ms: 0.25, attack_scale: 0.2, release_base_ms: 3.75, release_scale: 0.4, hold_scale: 0.60, wait_ms: 20.0, pole2: 0.0, wait_release: 2.3, attack_pole2: 1.0, slew_db: 50.0, attack_linear: 0.0, rms_ms: 0.0, own: true },
        GateLaw1 { attack_min_ms: 0.0, attack_scale: 0.49, release_base_ms: 273.0, release_scale: 2.73, hold_scale: 0.50, wait_ms: 0.0, pole2: 0.0, wait_release: 0.0, attack_pole2: 0.0, slew_db: 0.0, attack_linear: 0.0, rms_ms: 0.0, own: false },
    ];

    // round 190v: the Vocal style's noise reduction (after a pause, content above about 4 kHz comes back turned
    // down and recovers on its own).
    mod vocal_nr {
        pub const HIGH_PASS_HZ: f64 = 4000.0;
        pub const FLOOR_DB: f64 = -62.8;
        pub const DB_PER_DB: f64 = 0.375;
        pub const QUIET_AMP: f64 = 0.001;
        pub const ARM_AFTER_MS: f64 = 60.0;
        pub const ARM_OVER_MS: f64 = 250.0;
        pub const TAU_AT_REF: f64 = 1.9;
        pub const TAU_MIN: f64 = 0.03;
        pub const TAU_MAX: f64 = 10.0;
        pub const STEP: usize = 32;
        pub const NOISE_SHARE_LOW: f64 = 0.1;
        pub const NOISE_SHARE_HIGH: f64 = 0.75;
    }
    const REF_AMP: f64 = 0.1 * 0.912;

    // round tp172b: an open gate closes this far below the point where it opened, per style.
    const CLOSE_GAP_DB: [f64; 5] = [6.9, 9.9, 6.7, 0.6, 0.0];

    fn close_gap(p: &EffectParams) -> f64 {
        let st = style_of(p[STYLE]);
        let r = ratio_of(p[RATIO]);
        if r <= 2.0 {
            0.0
        } else {
            CLOSE_GAP_DB[st as usize] * (1.0 - 1.0 / (r - 1.0))
        }
    }

    fn gate_curve(p: &EffectParams, x: f64, gap: f64) -> f64 {
        let st = style_of(p[STYLE]);
        if st == Style::Upward {
            let ut = up_threshold_db(p[UP_THRESHOLD]);
            return knee_curve(x - ut, up_ratio_of(p[UP_RATIO]) - 1.0, knee_db(p[KNEE]));
        }
        let r = ratio_of(p[RATIO]);
        if r <= 1.0001 {
            return 0.0;
        }
        let start = threshold_db(p[THRESHOLD]) - STYLE_DEFS[st as usize].offset_db / (r - 1.0).max(1.0) - gap;
        -range_db(p[RANGE]).min(knee_curve(start - x, r - 1.0, knee_db(p[KNEE])))
    }

    pub fn hysteresis_db(s: Style) -> f64 {
        STYLE_DEFS[s as usize].offset_db
    }

    // round 190dm: the transient gate's closing curve (dB, <= 0) `tau` seconds after its hold.
    #[derive(Clone, Copy)]
    struct ShapeDef {
        slope_db: f64,
        end: f64,
        power: f64,
    }
    const SHAPE_DEFS: [ShapeDef; 3] = [
        ShapeDef { slope_db: 16.1, end: 0.0, power: 1.0 },
        ShapeDef { slope_db: 15.8, end: 1.45, power: 3.5 },
        ShapeDef { slope_db: 10.0, end: 0.86, power: 2.5 },
    ];
    const DET_FAST_ATTACK_MS: f64 = 0.0;
    const DET_FAST_RELEASE_MS: f64 = 10.0;
    const DET_SLOW_ATTACK_MS: f64 = 5.0;
    const DET_SLOW_RELEASE_MS: f64 = 50.0;
    const DET_RATIO_DB: f64 = 8.0;
    const DET_HYSTERESIS_DB: f64 = 3.0;
    const DET_EMPHASIS: f64 = 0.85;

    pub fn transient_trigger(p: &EffectParams) -> bool {
        on(p[TRIGGER])
    }
    pub fn sensitivity_of(v: f32) -> f64 {
        lin(v.clamp(0.0, 1.0), 1.0, 10.0)
    }
    pub fn sensitivity_value(s: f64) -> f32 {
        ((s.clamp(1.0, 10.0) - 1.0) / 9.0) as f32
    }
    pub fn shape_of(v: f32) -> Shape {
        match pick(v, 3) {
            1 => Shape::Mid,
            2 => Shape::Sharp,
            _ => Shape::Smooth,
        }
    }

    pub fn transient_curve_db(s: Shape, tau: f64, release_sec: f64) -> f64 {
        if tau <= 0.0 {
            return 0.0;
        }
        let d = SHAPE_DEFS[s as usize];
        let u = tau / release_sec.max(1.0e-4);
        let mut g = -d.slope_db * u;
        if d.end > 0.0 {
            g += 20.0 * (1.0 - (u / d.end).min(1.0).powf(d.power)).max(1.0e-6).log10();
        }
        (g).max(-120.0)
    }

    /// Static gain (dB) for a steady sine of `input_db` (the gate open state taken as reached from above).
    pub fn static_gain_db(p: &EffectParams, input_db: f64) -> f64 {
        let g = gate_curve(p, input_db, 0.0);
        if on(p[DUCKING]) && style_of(p[STYLE]) != Style::Upward {
            return -range_db(p[RANGE]) - g;
        }
        g
    }

    const MAX_BLOCK: usize = 1024;
    const MAX_FACTOR: usize = 8;

    /// The Sentry Gate effect.
    pub struct Gate {
        sr: f64,
        la_on: i32,
        la_samples: i32,
        os_factor: i32,
        os: [Oversampler; 2],
        os_gain: Oversampler,
        gains: [f32; MAX_BLOCK],
        up_gain: [f32; MAX_BLOCK * MAX_FACTOR],
        last_params: EffectParams,
        latency: i32,
        delay: StereoDelay,
        gain_delay: MonoDelay,
        hp: Biquad,
        lp: Biquad,
        nr_hp: Biquad,
        nr_ms: f64,
        nr_all: f64,
        nr_peak: f64,
        nr_recovered: f64,
        nr_gap_ms: f64,
        nr_target: f64,
        nr_gain: f64,
        nr_count: usize,
        level: f64,
        gain: f64,
        gain_db1: f64,
        gain_db2: f64,
        mean_sq: f64,
        shown_db: f64,
        shown_gain: f64,
        is_open: bool,
        hold_left: i32,
        t_fast: f64,
        t_slow: f64,
        t_prev: [f64; 2],
        t_since: f64,
        t_armed: bool,
        sc_l: Vec<f32>,
        sc_r: Vec<f32>,
        sc_present: bool,
        sc_offset: usize,
        meters: LiveMeters,
    }

    impl Default for Gate {
        fn default() -> Self {
            Self::new(None)
        }
    }

    impl Gate {
        pub fn new(initial: Option<&EffectParams>) -> Self {
            let mut g = Self {
                sr: 48000.0,
                la_on: -1,
                la_samples: 0,
                os_factor: 0,
                os: [Oversampler::new(), Oversampler::new()],
                os_gain: Oversampler::new(),
                gains: [0.0; MAX_BLOCK],
                up_gain: [0.0; MAX_BLOCK * MAX_FACTOR],
                last_params: default_params(),
                latency: 0,
                delay: StereoDelay::default(),
                gain_delay: MonoDelay::default(),
                hp: Biquad::default(),
                lp: Biquad::default(),
                nr_hp: Biquad::default(),
                nr_ms: 0.0,
                nr_all: 0.0,
                nr_peak: 0.0,
                nr_recovered: 0.0,
                nr_gap_ms: 1e9,
                nr_target: 1.0,
                nr_gain: 1.0,
                nr_count: 0,
                level: 0.0,
                gain: 0.0,
                gain_db1: -200.0,
                gain_db2: -200.0,
                mean_sq: 0.0,
                shown_db: -200.0,
                shown_gain: 0.0,
                is_open: false,
                hold_left: 0,
                t_fast: 0.0,
                t_slow: 0.0,
                t_prev: [0.0; 2],
                t_since: -1.0,
                t_armed: true,
                sc_l: Vec::new(),
                sc_r: Vec::new(),
                sc_present: false,
                sc_offset: 0,
                meters: LiveMeters::default(),
            };
            if let Some(initial) = initial {
                g.last_params = *initial;
                g.configure(initial);
            }
            g
        }

        fn configure(&mut self, p: &EffectParams) {
            let want = if on(p[LOOKAHEAD_ON]) { 1 } else { 0 };
            let factor = crate::dynamics_suite::crest::oversampling_of(p[OVERSAMPLING]);
            if want == self.la_on && factor == self.os_factor {
                return;
            }
            if factor != self.os_factor {
                self.os_factor = factor;
                for o in &mut self.os {
                    o.set_factor((2).max(factor));
                    o.reset();
                }
                self.os_gain.set_factor((2).max(factor));
                self.os_gain.reset();
            }
            self.la_on = want;
            self.la_samples = if want != 0 { (0.010 * self.sr).round() as i32 } else { 0 };
            self.delay.set_length(self.la_samples);
            self.latency = self.la_samples + if self.os_factor > 1 { Oversampler::latency() } else { 0 };
        }

        fn flush_reset(&mut self) {
            self.delay.reset();
            self.gain_delay.reset();
            self.hp.reset();
            self.lp.reset();
            for o in &mut self.os {
                o.reset();
            }
            self.os_gain.reset();
            self.level = 0.0;
            self.gain = 0.0;
            self.gain_db1 = -200.0;
            self.gain_db2 = -200.0;
            self.shown_db = -200.0;
            self.shown_gain = 0.0;
            self.mean_sq = 0.0;
            self.is_open = false;
            self.hold_left = 0;
            self.nr_hp.reset();
            self.nr_ms = 0.0;
            self.nr_all = 0.0;
            self.nr_peak = 0.0;
            self.nr_recovered = 0.0;
            self.nr_gap_ms = 1e9;
            self.nr_target = 1.0;
            self.nr_gain = 1.0;
            self.nr_count = 0;
            self.t_fast = 0.0;
            self.t_slow = 0.0;
            self.t_prev = [0.0; 2];
            self.t_since = -1.0;
            self.t_armed = true;
        }

        fn process_block(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
            self.last_params = *p;
            self.configure(p);
            let in_peak = block_peak(l, r, n);
            let st = style_of(p[STYLE]);
            let sd = STYLE_DEFS[st as usize];
            let hp_hz = filter_hz(p[HIGH_PASS]);
            let lp_hz = filter_hz(p[LOW_PASS]);
            let hp_on = hp_hz > 6.0;
            let lp_on = lp_hz < (29000.0f64).min(self.sr * 0.45);
            if hp_on {
                self.hp.filter(self.sr, 1, hp_hz.min(self.sr * 0.45), 0.70710678);
            }
            if lp_on {
                self.lp.filter(self.sr, 0, lp_hz.min(self.sr * 0.45), 0.70710678);
            }
            let external = on(p[SC_EXTERNAL]) && self.sc_present;
            let listen = on(p[SC_LISTEN]);
            let in_g = db_to_gain(lin(p[INPUT], -24.0, 24.0)) as f32;
            let ms_mode = on(p[CHANNEL_MODE]);
            let g_l = db_to_gain(sc_gain_db(p[SC_GAIN_L])) as f32;
            let g_r = db_to_gain(sc_gain_db(p[SC_GAIN_R])) as f32;
            let m_l = mix_of(p[SC_MIX_L]) as f32;
            let m_r = mix_of(p[SC_MIX_R]) as f32;
            let expert_sc = ms_mode || g_l != 1.0 || g_r != 1.0 || m_l != 0.0 || m_r != 0.0;
            let duck = on(p[DUCKING]) && st != Style::Upward;
            let duck_floor = db_to_gain(-range_db(p[RANGE]));
            let balance = |pan: f32, a: &mut f32, b: &mut f32| {
                if pan > 0.0 {
                    *a = 1.0 - pan;
                } else if pan < 0.0 {
                    *b = 1.0 + pan;
                }
            };
            let (mut wet_a, mut wet_b, mut dry_a, mut dry_b) = (1.0f32, 1.0f32, 1.0f32, 1.0f32);
            balance(pan_of(p[WET_PAN]) as f32, &mut wet_a, &mut wet_b);
            balance(pan_of(p[DRY_PAN]) as f32, &mut dry_a, &mut dry_b);
            let panned = wet_a != 1.0 || wet_b != 1.0 || dry_a != 1.0 || dry_b != 1.0;
            if in_g != 1.0 {
                for i in 0..n {
                    l[i] *= in_g;
                    r[i] *= in_g;
                }
            }
            let att_ms = sd.attack_min_ms.max(attack_ms(p[ATTACK]) * sd.attack_scale);
            let a_a = coef(att_ms, self.sr);
            let a_r = coef(sd.release_base_ms + sd.release_scale * release_ms(p[RELEASE]), self.sr);
            let hold_samples = (hold_ms(p[HOLD]) * sd.hold_scale * 0.001 * self.sr) as i32
                + if st == Style::Guitar { (GUITAR_WAIT_MS * 0.001 * self.sr) as i32 } else { 0 };
            let level_rel = coef(5.0, self.sr);
            let g1 = GATE_LAWS1[st as usize];
            let rev1 = p[REVISION] >= 0.5 && g1.own;
            let k_a1 = if rev1 { 1.0 - coef(g1.attack_min_ms.max(attack_ms(p[ATTACK]) * g1.attack_scale), self.sr) } else { 0.0 };
            let rel_ms1 = g1.release_base_ms + g1.release_scale * release_ms(p[RELEASE]);
            let k_r1 = if rev1 { 1.0 - coef(rel_ms1, self.sr) } else { 0.0 };
            let k_r2 = if rev1 { if g1.pole2 > 0.0 { 1.0 - coef(rel_ms1 * g1.pole2, self.sr) } else { 1.0 } } else { 0.0 };
            let att_lin1 = rev1 && g1.attack_linear >= 0.5;
            let rms1 = rev1 && g1.rms_ms > 0.0;
            let k_rms1 = if rms1 { coef(g1.rms_ms, self.sr) } else { 0.0 };
            let slew1 = if rev1 && g1.slew_db > 0.0 { g1.slew_db / ((rel_ms1.max(1.0)) * 0.001 * self.sr) } else { 1.0e9 };
            let hold1 = if rev1 {
                ((hold_ms(p[HOLD]) * g1.hold_scale + g1.wait_ms + g1.wait_release * release_ms(p[RELEASE])) * 0.001 * self.sr) as i32
            } else {
                0
            };
            let att_ms1 = g1.attack_min_ms.max(attack_ms(p[ATTACK]) * g1.attack_scale);
            let k_a2 = if rev1 && g1.attack_pole2 > 0.0 { 1.0 - coef(att_ms1 * g1.attack_pole2, self.sr) } else { 1.0 };
            if !rev1 {
                self.gain_db1 = -200.0;
                self.gain_db2 = -200.0;
            } else if self.gain_db2 <= -199.0 && self.gain > 1.0e-10 {
                self.gain_db1 = gain_to_db(self.gain);
                self.gain_db2 = self.gain_db1;
            }
            let gap = if st == Style::Upward { 0.0 } else { close_gap(p) };
            if gap <= 0.0 {
                self.is_open = false;
            }
            let dry_gain = (p[DRY] as f64).clamp(0.0, 1.0) as f32;
            let out_gain = db_to_gain(lin(p[OUTPUT], -24.0, 24.0)) as f32;
            let la = if self.la_on > 0 { lookahead_ms(p[LOOKAHEAD]) } else { 0.0 };
            self.gain_delay.set_length(self.la_samples - (la * 0.001 * self.sr).round() as i32);
            let mut max_gr = 0.0f64;
            let over = self.os_factor > 1;
            let trans = transient_trigger(p);
            let (mut t_attack, mut t_fast_a, mut t_fast_r, mut t_slow_a, mut t_slow_r) = (0.0, 0.0, 0.0, 0.0, 0.0);
            let (mut t_thr, mut t_ratio, mut t_hold, mut t_release, mut t_floor, mut t_emph) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            let t_step = 1.0 / self.sr;
            let mut t_shape = Shape::Mid;
            if trans {
                t_attack = coef(attack_ms(p[ATTACK]).max(0.01), self.sr);
                t_fast_a = coef(DET_FAST_ATTACK_MS, self.sr);
                t_fast_r = coef(DET_FAST_RELEASE_MS, self.sr);
                t_slow_a = coef(DET_SLOW_ATTACK_MS, self.sr);
                t_slow_r = coef(DET_SLOW_RELEASE_MS, self.sr);
                t_thr = db_to_gain(threshold_db(p[THRESHOLD]));
                t_ratio = DET_RATIO_DB * 10.0 / (sensitivity_of(p[SENSITIVITY]) + 5.0);
                t_hold = hold_ms(p[HOLD]) * 0.001;
                t_release = release_ms(p[RELEASE]) * 0.001;
                t_floor = -range_db(p[RANGE]);
                let lp_ref = if lp_on { 1000.0f64.min(lp_hz.min(self.sr * 0.45)) } else { 1000.0 };
                t_emph = DET_EMPHASIS * self.sr / (2.0 * PI * lp_ref);
                t_shape = shape_of(p[RELEASE_SHAPE]);
            }
            let nr = st == Style::Vocal && !duck && !trans && on(p[LAW]);
            let (mut nr_depth_scale, mut nr_range, mut nr_arm_ms, mut nr_ms_coef, mut nr_peak_coef, mut nr_smooth) =
                (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            if nr {
                self.nr_hp.filter(self.sr, 1, vocal_nr::HIGH_PASS_HZ.min(self.sr * 0.45), 0.70710678);
                let rt = ratio_of(p[RATIO]);
                nr_depth_scale = if rt <= 1.0001 { 0.0 } else { vocal_nr::DB_PER_DB * (1.0 - 1.0 / rt).sqrt() };
                nr_depth_scale *= (1.0 - hold_ms(p[HOLD]) / 250.0).max(0.0);
                nr_range = range_db(p[RANGE]);
                nr_arm_ms = vocal_nr::ARM_AFTER_MS + 1.5 * hold_ms(p[HOLD]);
                nr_ms_coef = coef(5.0, self.sr);
                nr_peak_coef = coef(5.0, self.sr);
                nr_smooth = coef(2.0, self.sr);
            }

            let sc_at = |v: &Vec<f32>, i: usize, off: usize| -> f32 {
                if v.is_empty() {
                    0.0
                } else {
                    v[(off + i).min(v.len() - 1)]
                }
            };
            let sc_off = self.sc_offset;

            for i in 0..n {
                let (mut sa, mut sb) = if external {
                    (sc_at(&self.sc_l, i, sc_off), sc_at(&self.sc_r, i, sc_off))
                } else {
                    (l[i], r[i])
                };
                if nr {
                    let ha = self.nr_hp.process(sa, 0) as f64;
                    let hb = self.nr_hp.process(sb, 1) as f64;
                    self.nr_ms = nr_ms_coef * self.nr_ms + (1.0 - nr_ms_coef) * 0.5 * (ha * ha + hb * hb);
                    self.nr_all = nr_ms_coef * self.nr_all + (1.0 - nr_ms_coef) * 0.5 * ((sa as f64) * (sa as f64) + (sb as f64) * (sb as f64));
                    let pk = (sa.abs()).max(sb.abs()) as f64;
                    self.nr_peak = if pk > self.nr_peak { pk } else { nr_peak_coef * self.nr_peak + (1.0 - nr_peak_coef) * pk };
                    self.nr_count += 1;
                    if self.nr_count >= vocal_nr::STEP {
                        self.nr_count = 0;
                        let dt = vocal_nr::STEP as f64 / self.sr;
                        if self.nr_peak < vocal_nr::QUIET_AMP {
                            self.nr_gap_ms += dt * 1000.0;
                            self.nr_recovered = self.nr_recovered.min(
                                1.0 - ((self.nr_gap_ms - nr_arm_ms) / vocal_nr::ARM_OVER_MS).clamp(0.0, 1.0),
                            );
                        } else {
                            self.nr_gap_ms = 0.0;
                            let amp = self.nr_ms.sqrt();
                            let tau = (vocal_nr::TAU_AT_REF * amp / REF_AMP).clamp(vocal_nr::TAU_MIN, vocal_nr::TAU_MAX);
                            self.nr_recovered += (1.0 - self.nr_recovered) * (1.0 - (-dt / tau).exp());
                        }
                        let mut depth = nr_depth_scale * (10.0 * (self.nr_ms + 1e-30).log10() - vocal_nr::FLOOR_DB).max(0.0);
                        depth *= ((self.nr_ms / (self.nr_all + 1e-30) - vocal_nr::NOISE_SHARE_LOW)
                            / (vocal_nr::NOISE_SHARE_HIGH - vocal_nr::NOISE_SHARE_LOW))
                            .clamp(0.0, 1.0);
                        if depth > 0.0 {
                            depth = depth * nr_range / (depth + nr_range + 1e-9);
                        }
                        self.nr_target = db_to_gain(-(1.0 - self.nr_recovered) * depth);
                    }
                    self.nr_gain = nr_smooth * self.nr_gain + (1.0 - nr_smooth) * self.nr_target;
                }
                if expert_sc {
                    let (a0, b0) = if ms_mode {
                        (0.5 * (sa + sb), 0.5 * (sa - sb))
                    } else {
                        (sa, sb)
                    };
                    let pick_sc = |own: f32, first: f32, second: f32, m: f32| -> f32 {
                        if m < 0.0 {
                            own + (-m) * (first - own)
                        } else {
                            own + m * (second - own)
                        }
                    };
                    sa = g_l * pick_sc(a0, a0, b0, m_l);
                    sb = g_r * pick_sc(b0, a0, b0, m_r);
                }
                if hp_on {
                    sa = self.hp.process(sa, 0);
                    sb = self.hp.process(sb, 1);
                }
                if lp_on {
                    sa = self.lp.process(sa, 0);
                    sb = self.lp.process(sb, 1);
                }
                if listen {
                    l[i] = sa;
                    r[i] = sb;
                    continue;
                }
                let m = (sa.abs()).max(sb.abs()) as f64;
                if rms1 {
                    self.mean_sq = k_rms1 * self.mean_sq + (1.0 - k_rms1) * m * m;
                    self.level = (2.0 * self.mean_sq).sqrt();
                } else {
                    self.level = if m > self.level { m } else { level_rel * self.level + (1.0 - level_rel) * m };
                }
                if trans {
                    let dl = sa as f64 - self.t_prev[0];
                    let dr = sb as f64 - self.t_prev[1];
                    self.t_prev[0] = sa as f64;
                    self.t_prev[1] = sb as f64;
                    let e = ((1.0 - DET_EMPHASIS) * sa as f64 + t_emph * dl)
                        .abs()
                        .max(((1.0 - DET_EMPHASIS) * sb as f64 + t_emph * dr).abs());
                    self.t_fast = if e > self.t_fast {
                        t_fast_a * self.t_fast + (1.0 - t_fast_a) * e
                    } else {
                        t_fast_r * self.t_fast + (1.0 - t_fast_r) * e
                    };
                    self.t_slow = if self.t_fast > self.t_slow {
                        t_slow_a * self.t_slow + (1.0 - t_slow_a) * self.t_fast
                    } else {
                        t_slow_r * self.t_slow + (1.0 - t_slow_r) * self.t_fast
                    };
                    let rise = gain_to_db(self.t_fast / self.t_slow.max(t_thr));
                    if self.t_armed && self.t_fast > t_thr && rise > t_ratio {
                        self.t_since = 0.0;
                        self.t_armed = false;
                    } else if !self.t_armed && rise < t_ratio - DET_HYSTERESIS_DB {
                        self.t_armed = true;
                    }
                    let mut target_db = t_floor;
                    if self.t_since >= 0.0 {
                        target_db = t_floor.max(transient_curve_db(t_shape, self.t_since - t_hold, t_release));
                        self.t_since = if target_db <= t_floor { -1.0 } else { self.t_since + t_step };
                    }
                    let mut target = db_to_gain(target_db);
                    if duck {
                        target = duck_floor / target.max(1e-9);
                    }
                    self.gain = if target > self.gain {
                        t_attack * self.gain + (1.0 - t_attack) * target
                    } else {
                        target
                    };
                    let g = self.gain_delay.process(self.gain as f32);
                    max_gr = max_gr.max(-gain_to_db(self.gain));
                    let (mut a, mut b) = (l[i], r[i]);
                    self.delay.process(&mut a, &mut b);
                    if over {
                        self.gains[i] = g;
                        l[i] = a;
                        r[i] = b;
                        continue;
                    }
                    l[i] = if panned { (a * g * wet_a + a * dry_gain * dry_a) * out_gain } else { (a * g + a * dry_gain) * out_gain };
                    r[i] = if panned { (b * g * wet_b + b * dry_gain * dry_b) * out_gain } else { (b * g + b * dry_gain) * out_gain };
                    continue;
                }
                let level_db = gain_to_db(self.level);
                if gap > 0.0 {
                    if gate_curve(p, level_db, 0.0) >= -1.0 {
                        self.is_open = true;
                    } else if gate_curve(p, level_db, gap) < -1.0 {
                        self.is_open = false;
                    }
                }
                let curve_db = gate_curve(p, level_db, if self.is_open { gap } else { 0.0 });
                let mut target = db_to_gain(curve_db);
                if duck {
                    target = duck_floor / target.max(1e-9);
                }
                if rev1 {
                    let t_db = (-200.0f64).max(if duck { -range_db(p[RANGE]) - curve_db } else { curve_db });
                    if t_db >= self.gain_db2 {
                        self.gain_db1 = self.gain_db1.max(self.gain_db2);
                        if !(self.gain_db1 == t_db && self.gain_db2 == t_db) {
                            if att_lin1 {
                                let mut l1 = if self.gain_db1 <= -199.0 { 0.0 } else { db_to_gain(self.gain_db1) };
                                let mut l2 = if self.gain_db2 <= -199.0 { 0.0 } else { db_to_gain(self.gain_db2) };
                                l1 += (target - l1) * k_a1;
                                l2 += (l1 - l2) * k_a2;
                                self.gain_db1 = (-200.0f64).max(gain_to_db(l1.max(1e-10)));
                                self.gain_db2 = (-200.0f64).max(gain_to_db(l2.max(1e-10)));
                            } else {
                                self.gain_db1 += (t_db - self.gain_db1) * k_a1;
                                self.gain_db2 += (self.gain_db1 - self.gain_db2) * k_a2;
                            }
                        }
                        self.hold_left = hold1;
                    } else if self.hold_left > 0 {
                        self.hold_left -= 1;
                    } else {
                        self.gain_db1 += ((t_db - self.gain_db1) * k_r1).max(-slew1);
                        self.gain_db2 += (self.gain_db1 - self.gain_db2) * k_r2;
                    }
                    if self.gain_db2 != self.shown_db {
                        self.shown_db = self.gain_db2;
                        self.shown_gain = if self.gain_db2 <= -199.0 { 0.0 } else { db_to_gain(self.gain_db2) };
                    }
                    self.gain = self.shown_gain;
                } else if target >= self.gain {
                    self.gain = a_a * self.gain + (1.0 - a_a) * target;
                    self.hold_left = hold_samples;
                } else if self.hold_left > 0 {
                    self.hold_left -= 1;
                } else {
                    self.gain = a_r * self.gain + (1.0 - a_r) * target;
                }
                let total = if nr { self.gain.min(self.nr_gain) } else { self.gain };
                max_gr = max_gr.max(-gain_to_db(total));
                let g = self.gain_delay.process(total as f32);
                let (mut a, mut b) = (l[i], r[i]);
                self.delay.process(&mut a, &mut b);
                if over {
                    self.gains[i] = g;
                    l[i] = a;
                    r[i] = b;
                    continue;
                }
                if panned {
                    l[i] = (a * g * wet_a + a * dry_gain * dry_a) * out_gain;
                    r[i] = (b * g * wet_b + b * dry_gain * dry_b) * out_gain;
                } else {
                    l[i] = (a * g + a * dry_gain) * out_gain;
                    r[i] = (b * g + b * dry_gain) * out_gain;
                }
            }
            if over {
                let m = n * self.os_factor as usize;
                if listen {
                    let mut left = l[..n].to_vec();
                    let mut right = r[..n].to_vec();
                    self.os[0].process(&mut left, n, |x| x);
                    self.os[1].process(&mut right, n, |x| x);
                    l[..n].copy_from_slice(&left);
                    r[..n].copy_from_slice(&right);
                } else {
                    let mut gains = self.gains[..n].to_vec();
                    let mut up = self.up_gain;
                    let mut kk = 0usize;
                    self.os_gain.process(&mut gains, n, |x| {
                        up[kk.min(m - 1)] = x;
                        kk += 1;
                        0.0
                    });
                    self.up_gain = up;
                    let up_gain = self.up_gain;
                    for c in 0..2 {
                        let (wet, dry_k) = if c == 0 {
                            (wet_a * out_gain, dry_a * dry_gain * out_gain)
                        } else {
                            (wet_b * out_gain, dry_b * dry_gain * out_gain)
                        };
                        let mut x = if c == 0 { l[..n].to_vec() } else { r[..n].to_vec() };
                        let mut j = 0usize;
                        self.os[c].process(&mut x, n, |v| {
                            v * up_gain[j.min(m - 1)] * wet + v * dry_k
                        });
                        if c == 0 {
                            l[..n].copy_from_slice(&x);
                        } else {
                            r[..n].copy_from_slice(&x);
                        }
                    }
                }
            }
            self.meters.set(0, (max_gr / 30.0).clamp(0.0, 1.0) as f32);
            self.meters.set(2, in_peak);
            self.meters.set(3, block_peak(l, r, n));
            self.sc_offset += n;
            self.sc_present = false;
            self.sc_l.clear();
            self.sc_r.clear();
            self.sc_offset = 0;
        }
    }

    impl Effect for Gate {
        fn prepare(&mut self, rate: f64) {
            self.sr = rate;
            self.la_on = -1;
            self.os_factor = 0;
            let p = self.last_params;
            self.configure(&p);
            self.flush_reset();
        }

        fn reset(&mut self) {
            self.flush_reset();
        }

        fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
            if n > MAX_BLOCK {
                let mut i = 0;
                while i < n {
                    let m = MAX_BLOCK.min(n - i);
                    let end = i + m;
                    self.process_block(&mut l[i..end], &mut r[i..end], m, p);
                    i += m;
                }
                return;
            }
            self.process_block(l, r, n, p);
        }

        fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
            match (left, right) {
                (Some(l), Some(r)) => {
                    self.sc_l.clear();
                    self.sc_l.extend_from_slice(l);
                    self.sc_r.clear();
                    self.sc_r.extend_from_slice(r);
                    self.sc_present = true;
                }
                _ => self.sc_present = false,
            }
            self.sc_offset = 0;
        }

        fn latency_samples(&self) -> i32 {
            self.latency
        }

        fn control_output(&self, k: usize) -> f32 {
            self.meters.read(k)
        }

        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    pub fn default_params() -> EffectParams {
        let mut p = [0.0f32; 192];
        for (i, pi) in sentry_info().params.iter().enumerate() {
            p[i] = pi.default_value;
        }
        p
    }

    pub fn info() -> EffectInfo {
        EffectInfo {
            name: "Sentry Gate",
            params: vec![
                ("Style", 0.0), ("Threshold", 0.5), ("Ratio", 1.0), ("Range", 1.0), ("Attack", 0.1),
                ("Release", 0.31), ("Hold", 0.28), ("Knee", 0.0), ("Lookahead", 0.0),
                ("Lookahead on", 0.0), ("High pass", 0.0), ("Low pass", 1.0), ("External SC", 0.0),
                ("SC listen", 0.0), ("Up threshold", 0.8), ("Up ratio", 0.25), ("Dry", 0.0),
                ("Output", 0.5),
                ("Channel mode", 0.0), ("SC gain L", 0.5), ("SC mix L", 0.5), ("SC gain R", 0.5),
                ("SC mix R", 0.5), ("Wet pan", 0.5), ("Dry pan", 0.5), ("Ducking", 0.0),
                ("Input", 0.5),
                ("Oversampling", 0.0),
                ("Law", 1.0),
                ("Trigger", 0.0), ("Sensitivity", 4.0 / 9.0), ("Release shape", 0.5),
            ]
            .into_iter()
            .map(|(name, default_value)| EffectParamInfo { name, default_value })
            .collect(),
        }
    }

    pub fn param_text(param: usize, v: f32) -> String {
        let db = |x: f64| format!("{x:+.1} dB");
        match param {
            STYLE => ["Classic", "Clean", "Vocal", "Guitar", "Upward"][style_of(v) as usize].to_string(),
            THRESHOLD => format!("{:.1} dB", threshold_db(v)),
            RATIO => ratio_text(ratio_of(v)),
            RANGE => format!("{:.1} dB", range_db(v)),
            ATTACK => ms_text(attack_ms(v)),
            RELEASE => ms_text(release_ms(v)),
            HOLD => ms_text(hold_ms(v)),
            KNEE => format!("{:.1} dB", knee_db(v)),
            LOOKAHEAD => ms_text(lookahead_ms(v)),
            HIGH_PASS => {
                if v <= 0.0 {
                    "off".to_string()
                } else {
                    hz_text(filter_hz(v))
                }
            }
            LOW_PASS => {
                if v >= 1.0 {
                    "off".to_string()
                } else {
                    hz_text(filter_hz(v))
                }
            }
            UP_THRESHOLD => format!("{:.1} dB", up_threshold_db(v)),
            UP_RATIO => format!("{:.2} : 1", up_ratio_of(v)),
            DRY => format!("{:.0}%", v as f64 * 100.0),
            OUTPUT | INPUT => db(lin(v, -24.0, 24.0)),
            OVERSAMPLING => {
                if crate::dynamics_suite::crest::oversampling_of(v) == 1 {
                    "off".to_string()
                } else {
                    format!("{}x", crate::dynamics_suite::crest::oversampling_of(v))
                }
            }
            LAW => if on(v) { "measured" } else { "classic" }.to_string(),
            TRIGGER => if on(v) { "transient" } else { "level" }.to_string(),
            SENSITIVITY => format!("{:.1}", sensitivity_of(v)),
            RELEASE_SHAPE => ["smooth", "mid", "sharp"][shape_of(v) as usize].to_string(),
            CHANNEL_MODE => if on(v) { "Mid/Side" } else { "Left/Right" }.to_string(),
            SC_GAIN_L | SC_GAIN_R => db(sc_gain_db(v)),
            SC_MIX_L | SC_MIX_R => format!("{:+.2}", mix_of(v)),
            WET_PAN | DRY_PAN => {
                let x = pan_of(v);
                if x.abs() < 0.005 {
                    "C".to_string()
                } else if x < 0.0 {
                    format!("{:.0}% L", x.abs() * 100.0)
                } else {
                    format!("{:.0}% R", x.abs() * 100.0)
                }
            }
            _ => {
                if on(v) {
                    "on".to_string()
                } else {
                    "off".to_string()
                }
            }
        }
    }
}

pub fn sentry_info() -> EffectInfo {
    sentry::info()
}

/// Crest (DynamicsSuite.cpp `crest` namespace): the shared ratio law plus the V2 follower
/// graph elements and the sliding maximum that Prism's revision-1 detector reuses.
pub mod crest {
    pub fn oversampling_of(v: f32) -> i32 {
        1 << super::pick(v, 4)
    }
    pub fn ratio_value(r: f64) -> f32 {
        super::ratio_law_value(r)
    }
    pub fn ratio_of(v: f32) -> f64 {
        if v >= 1.0 {
            1.0e9
        } else {
            super::ratio_law(v)
        }
    }

    pub fn v1_coef(samples: f64) -> f64 {
        let t = (samples as f32) as f64;
        if t <= 1.1920928955078125e-07 { 1.0 } else { 1.0 - (-2.302585124969482 / t).exp() }
    }

    /// A V2 follower's times (round 190kw): attack / release in seconds (sample rate applied
    /// in `v2_step`), the step blends `p1` (attack) / `p5` (release) and the small-step
    /// lengthening `p2` / `p6`, and the auto-release constant.
    #[derive(Clone, Copy, Debug)]
    pub struct V2Follow {
        pub att: f64,
        pub rel: f64,
        pub p1: f64,
        pub p2: f64,
        pub p5: f64,
        pub p6: f64,
        pub auto_k: f64,
        pub auto_rel: bool,
    }
    impl Default for V2Follow {
        fn default() -> Self {
            Self { att: 0.0, rel: 0.0, p1: 1.0, p2: 0.0, p5: 1.0, p6: 0.0, auto_k: 0.0, auto_rel: false }
        }
    }

    /// The last coefficient of each direction, reused while the time does not change.
    #[derive(Clone, Copy, Debug)]
    pub struct V2Cache {
        pub t: [f32; 2],
        pub c: [f64; 2],
    }
    impl Default for V2Cache {
        fn default() -> Self {
            Self { t: [-1.0, -1.0], c: [1.0, 1.0] }
        }
    }

    pub fn v2_step(y: &mut f64, x: f64, f: &V2Follow, rate: f64, cache: &mut V2Cache) -> f64 {
        let d = x - *y;
        let mut t;
        let k;
        if d <= -1.1920928955078125e-07 {
            t = if f.auto_rel {
                ((f.auto_k / ((y.max(0.0)).sqrt() + 1.0)) as f32) as f64
            } else {
                f.rel
            };
            if f.p5 != 1.0 {
                let b = ((t * d * -0.1) as f32) as f64;
                t = (t - b) * f.p5 + b;
            }
            if f.p6 != 0.0 && d > -10.0 {
                t += (d.max(-25.0)).exp() * f.p6;
            }
            k = 1usize;
        } else {
            t = f.att;
            if f.p1 != 1.0 {
                let b = ((t * d * 0.1) as f32) as f64;
                t = (t - b) * f.p1 + b;
            }
            if f.p2 != 0.0 && d < 10.0 {
                t += ((-d).max(-25.0)).exp() * f.p2;
            }
            k = 0usize;
        }
        let samples = (((t as f32) as f64) * rate) as f32;
        if samples != cache.t[k] {
            cache.t[k] = samples;
            cache.c[k] = v1_coef(samples as f64);
        }
        *y += d * cache.c[k];
        *y
    }

    /// The running maximum of the last n samples (a monotone queue on fixed storage).
    #[derive(Clone, Debug, Default)]
    pub struct SlidingMax {
        v: Vec<f64>,
        at: Vec<i64>,
        head: i32,
        count: i32,
        now: i64,
    }
    impl SlidingMax {
        pub fn setup(&mut self, capacity: i32) {
            self.v = vec![0.0; capacity.max(0) as usize];
            self.at = vec![0; capacity.max(0) as usize];
            self.head = 0;
            self.count = 0;
            self.now = 0;
        }
        pub fn clear(&mut self) {
            self.head = 0;
            self.count = 0;
            self.now = 0;
        }
        pub fn push(&mut self, x: f64, n: i32) -> f64 {
            let cap = self.v.len() as i32;
            if cap == 0 {
                return x;
            }
            while self.count > 0 && self.v[((self.head + self.count - 1) % cap) as usize] <= x {
                self.count -= 1;
            }
            if self.count == cap {
                self.head = (self.head + 1) % cap;
                self.count -= 1;
            }
            self.v[((self.head + self.count) % cap) as usize] = x;
            self.at[((self.head + self.count) % cap) as usize] = self.now;
            self.count += 1;
            while self.at[self.head as usize] < self.now - (n as i64) {
                self.head = (self.head + 1) % cap;
                self.count -= 1;
            }
            self.now += 1;
            self.v[self.head as usize]
        }
    }
}

#[cfg(test)]
mod sentry_tests {
    use super::sentry::*;
    use super::*;
    use crate::effects::Effect as _;

    const SR: f64 = 48000.0;
    const PI: f64 = 3.141592653589793;

    fn run(p: &EffectParams, x: &[f32]) -> (Vec<f32>, i32) {
        let mut fx = Gate::new(Some(p));
        fx.prepare(SR);
        fx.reset();
        let mut l = x.to_vec();
        let mut r = x.to_vec();
        let n = l.len();
        fx.process(&mut l, &mut r, n, p, 120.0);
        let lat = fx.latency_samples();
        let mut y = vec![0.0f32; l.len()];
        for i in 0..l.len() {
            if i + lat as usize >= l.len() {
                break;
            }
            y[i] = l[i + lat as usize];
        }
        (y, lat)
    }

    fn stair(levels: &[f64], hold: f64, hz: f64) -> (Vec<f32>, usize) {
        let per = (hold * SR) as usize;
        let mut x = vec![0.0f32; per * levels.len()];
        for i in 0..x.len() {
            x[i] = (10.0f64.powf(levels[i / per] / 20.0) * (2.0 * PI * hz * i as f64 / SR).sin()) as f32;
        }
        (x, per)
    }

    fn rms_db(y: &[f32], a: usize, b: usize) -> f64 {
        let mut s = 0.0;
        for i in a..b {
            s += (y[i] as f64) * (y[i] as f64);
        }
        10.0 * (2.0 * s / (b - a) as f64 + 1e-30).log10()
    }

    fn stair_gains(x: &[f32], y: &[f32], per: usize, steps: usize) -> Vec<f64> {
        let tail = (0.2 * SR) as usize;
        (0..steps)
            .map(|k| {
                let e = (k + 1) * per;
                rms_db(y, e - tail, e) - rms_db(x, e - tail, e)
            })
            .collect()
    }

    // tests/DynamicsTests108.inc dyn108_sentry_gate_curves_and_timing
    #[test]
    fn sentry_gate_curves_and_timing() {
        let mut p = default_params();
        let levels = [-50.0, -40.0, -20.0, -10.0];
        let (x, per) = stair(&levels, 0.5, 1000.0);
        let (y, _) = run(&p, &x);
        let g = stair_gains(&x, &y, per, levels.len());
        assert!(g[0] < -80.0 && g[1] < -80.0 && g[2].abs() < 0.1 && g[3].abs() < 0.1, "{g:?}");
        p[RANGE] = 0.2;
        let (y, _) = run(&p, &x);
        let g = stair_gains(&x, &y, per, levels.len());
        assert!((g[0] + 20.0).abs() < 0.3 && g[2].abs() < 0.1, "{g:?}");

        // ratio 2 expands 1 dB per dB below a point that depends on the style
        let mut p = default_params();
        p[RATIO] = crate::dynamics_suite::crest::ratio_value(2.0);
        let exp = [-36.0, -44.0, -50.0];
        let (x, per) = stair(&exp, 0.6, 1000.0);
        let (y, _) = run(&p, &x);
        let g = stair_gains(&x, &y, per, exp.len());
        assert!(g[0].abs() < 0.6 && (g[1] + 6.1).abs() < 1.2 && (g[2] + 12.1).abs() < 1.2, "classic {g:?}");
        p[STYLE] = style_value(Style::Clean);
        let (y, _) = run(&p, &x);
        let g = stair_gains(&x, &y, per, exp.len());
        assert!((g[1] + 9.7).abs() < 1.2, "clean {g:?}");

        // upward style: +3 dB at 0 dBFS with the defaults
        let mut p = default_params();
        p[STYLE] = style_value(Style::Upward);
        let up = [-40.0, -12.0, 0.0];
        let (x, per) = stair(&up, 0.5, 1000.0);
        let (y, _) = run(&p, &x);
        let g = stair_gains(&x, &y, per, up.len());
        assert!(g[0].abs() < 0.1 && g[1].abs() < 0.1 && (g[2] - 3.0).abs() < 0.3, "upward {g:?}");

        // closing after a -10 -> -60 dBFS step (attack 0.1 ms, release 150 ms), revision 0
        let n = (3.0 * SR) as usize;
        let mut burst = vec![0.0f32; n];
        for i in 0..n {
            let db = if i >= SR as usize && i < 2 * SR as usize { -10.0 } else { -60.0 };
            burst[i] = (10.0f64.powf(db / 20.0) * (2.0 * PI * 1000.0 * i as f64 / SR).sin()) as f32;
        }
        let close_after = |q: &EffectParams, db: f64| -> f64 {
            let (y, _) = run(q, &burst);
            let mut i = 2 * SR as usize;
            while i + 48 < y.len() {
                if rms_db(&y, i, i + 48) - rms_db(&burst, i, i + 48) < db {
                    return (i - 2 * SR as usize) as f64 / SR * 1000.0;
                }
                i += 24;
            }
            1e9
        };
        let mut p = default_params();
        p[HOLD] = 0.0;
        p[REVISION] = 0.0;
        let c6 = close_after(&p, -6.0);
        let c20 = close_after(&p, -20.0);
        assert!(c6 > 25.0 && c6 < 60.0 && c20 > 95.0 && c20 < 220.0, "classic closing {c6} {c20}");
        // Vocal opens slowly (measured 37 ms to -1 dB at attack 0.1 ms)
        p[STYLE] = style_value(Style::Vocal);
        let (y, _) = run(&p, &burst);
        let mut open_ms = 1e9;
        let mut i = SR as usize;
        while i < (1.5 * SR) as usize {
            if rms_db(&y, i, i + 48) - rms_db(&burst, i, i + 48) > -1.0 {
                open_ms = (i - SR as usize) as f64 / SR * 1000.0;
                break;
            }
            i += 24;
        }
        assert!(open_ms > 20.0 && open_ms < 60.0, "vocal opens {open_ms}");

        // the look-ahead switch: 10 ms of latency
        let mut p = default_params();
        p[LOOKAHEAD_ON] = 1.0;
        let tone: Vec<f32> = (0..(0.1 * SR) as usize)
            .map(|i| (10.0f64.powf(-20.0 / 20.0) * (2.0 * PI * 1000.0 * i as f64 / SR).sin()) as f32)
            .collect();
        let (_, lat) = run(&p, &tone);
        assert_eq!(lat, 480);
    }

    #[test]
    fn sentry_static_and_transient_curve() {
        let mut p = default_params();
        // defaults: threshold -30, ratio 100, range 100: full range at -50, unity at -20
        assert!(static_gain_db(&p, -50.0) < -80.0);
        assert!(static_gain_db(&p, -20.0).abs() < 0.1);
        p[RANGE] = 0.2;
        assert!((static_gain_db(&p, -50.0) + 20.0).abs() < 0.01);
        assert!((transient_curve_db(Shape::Smooth, 0.1, 0.2) + 8.05).abs() < 0.01);
        assert_eq!(transient_curve_db(Shape::Mid, 0.0, 0.2), 0.0);
        assert_eq!(hysteresis_db(Style::Classic), 7.9);
    }
}
