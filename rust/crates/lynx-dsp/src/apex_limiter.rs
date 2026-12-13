//! Port of `src/core/ApexLimiter.{h,cpp}`: LYNX's mastering brickwall limiter.
//!
//! Gain -> look-ahead peak limiter with a guaranteed ceiling: the required gain of every sample
//! (ceiling / peak, the peak optionally including inter-sample peaks estimated by 4×
//! interpolation) is held for the look-ahead window and smoothed by a moving average of the same
//! length, so the gain has fully reached its target when the peak leaves the delay line; a
//! program-dependent two-stage release (fast + slow, mixed by style) brings it back. A final
//! safety clip at the ceiling catches what is left. With True peak on, a true-peak guard ends the
//! chain: it measures the true peak of what the stages before it deliver, at the base rate, and
//! takes the rest off with a short smooth gain dip, so the output's true peak stays at the
//! ceiling. The latency is constant (maximum look-ahead + interpolator, + the guard with True
//! peak on).
//!
//! Parameters (0..1): [0] gain 0..30 dB, [1] ceiling -30..0 dB, [2] look-ahead 0..5 ms,
//! [3] release 1..1000 ms (log), [4] style (8), [5] true peak, [6] channel link, [7] attack,
//! [8] release link, [9] dither, [10] noise shaping, [11] unity gain, [12] audition,
//! [13] DC filter, [14] meter scale, [15] oversampling, [16] peak meter, [17] display mode,
//! [18] loudness reset, [19] side chain, [20] loudness shown, [21] loudness target,
//! [22] level threshold, [23] level attack, and the hidden [24] revision.
//!
//! Ported here: the parameter laws, `Core` (the limiter), `Guard` (the true-peak guard) and their
//! helpers. Not yet ported: `ApexLimiterEffect` (the `Effect` wrapper) and its oversampled paths,
//! which need `mixsuite::Oversampler` from `MixSuite.cpp` and the `Effect` interface of
//! `Effects.h`.

use crate::effects::{Effect, EffectParams};
use crate::loudness;
use crate::oversampler::Oversampler;

pub const PARAM_COUNT: usize = 24;
pub const MAX_LOOKAHEAD_MS: f64 = 5.0;
/// round 190lp, hidden: revision 1 runs the styles' laws refitted black-box on the reference
/// limiter's renders. A new Apex and a translated Pro-L 2 state get 1; a project or preset saved
/// before keeps 0, bit for bit.
pub const P_REVISION: usize = PARAM_COUNT;

pub mod param {
    pub const GAIN: usize = 0;
    pub const CEILING: usize = 1;
    pub const LOOKAHEAD: usize = 2;
    pub const RELEASE: usize = 3;
    pub const STYLE: usize = 4;
    pub const TRUE_PEAK: usize = 5;
    pub const LINK: usize = 6;
    pub const ATTACK: usize = 7;
    pub const LINK_RELEASE: usize = 8;
    pub const DITHER: usize = 9;
    pub const SHAPING: usize = 10;
    pub const UNITY: usize = 11;
    pub const AUDITION: usize = 12;
    pub const DC_FILTER: usize = 13;
    pub const METER_SCALE: usize = 14;
    pub const OVERSAMPLING: usize = 15;
    pub const PEAK_METER: usize = 16;
    pub const DISPLAY_MODE: usize = 17;
    pub const LOUDNESS_RESET: usize = 18;
    pub const SIDECHAIN: usize = 19;
    pub const LOUDNESS_SHOWN: usize = 20;
    pub const LOUDNESS_TARGET: usize = 21;
    pub const LEVEL_THRESHOLD: usize = 22;
    pub const LEVEL_ATTACK: usize = 23;
}

// std::clamp (which keeps NaN and needs no panic)
fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

fn clampf(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

const PI: f64 = 3.14159265358979323846;
const INTERP_TAPS: usize = 8; // per phase of the 4× inter-sample peak estimator
const INTERP_DELAY: usize = INTERP_TAPS / 2;

// ---- parameter laws ----

pub fn gain_db(v: f32) -> f64 {
    clampf(v, 0.0, 1.0) as f64 * 30.0
}
pub fn ceiling_db(v: f32) -> f64 {
    (clampf(v, 0.0, 1.0) as f64 - 1.0) * 30.0
}
pub fn lookahead_ms(v: f32) -> f64 {
    clampf(v, 0.0, 1.0) as f64 * MAX_LOOKAHEAD_MS
}
pub fn release_ms(v: f32) -> f64 {
    1000.0f64.powf(clampf(v, 0.0, 1.0) as f64)
}
pub fn release_value(ms: f64) -> f32 {
    clamp(ms.ln() / 1000.0f64.ln(), 0.0, 1.0) as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Clean,
    Glue,
    Punch,
    Dynamic,
    Dense,
    Loud,
    Bus,
    Safe,
}

pub const STYLE_COUNT: usize = 8;

pub fn style(v: f32) -> Style {
    const ALL: [Style; STYLE_COUNT] = [Style::Clean, Style::Glue, Style::Punch, Style::Dynamic, Style::Dense, Style::Loud, Style::Bus, Style::Safe];
    let i = ((v * (STYLE_COUNT - 1) as f32).round() as i32).clamp(0, STYLE_COUNT as i32 - 1);
    ALL[i as usize]
}

pub fn style_name(s: Style) -> &'static str {
    match s {
        Style::Clean => "Clean",
        Style::Glue => "Glue",
        Style::Punch => "Punch",
        Style::Dynamic => "Dynamic",
        Style::Dense => "Dense",
        Style::Loud => "Loud",
        Style::Bus => "Bus",
        Style::Safe => "Safe",
    }
}

pub fn attack_ms(v: f32) -> f64 {
    let x = clamp(v as f64, 0.0, 1.0);
    10000.0 * x * x * x * x
}
pub fn level_threshold_db(v: f32) -> f64 {
    -36.0 * clampf(v, 0.0, 1.0) as f64
}
pub fn level_attack_ms(v: f32) -> f64 {
    0.1 * 1000.0f64.powf(clampf(v, 0.0, 1.0) as f64)
}
pub fn dither_bits(v: f32) -> i32 {
    const B: [i32; 6] = [0, 16, 18, 20, 22, 24];
    B[((v * 5.0).round() as i32).clamp(0, 5) as usize]
}
pub fn noise_shaping(v: f32) -> usize {
    ((v * 3.0).round() as i32).clamp(0, 3) as usize
}
pub fn meter_scale(v: f32) -> i32 {
    ((v * 5.0).round() as i32).clamp(0, 5)
}
pub fn oversampling_factor(v: f32) -> i32 {
    1 << ((v * 3.0).round() as i32).clamp(0, 3)
}
pub fn display_mode(v: f32) -> i32 {
    ((v * 4.0).round() as i32).clamp(0, 4)
}
pub fn loudness_target(v: f32) -> f64 {
    const T: [f64; 6] = [-23.0, -18.0, -16.0, -14.0, -11.0, -9.0];
    T[((v * 5.0).round() as i32).clamp(0, 5) as usize]
}

// ---- the 4× inter-sample peak estimator ----

struct Interp {
    h: [[f64; INTERP_TAPS]; 3],
}

fn interp() -> &'static Interp {
    use std::sync::OnceLock;
    static INTERP: OnceLock<Interp> = OnceLock::new();
    INTERP.get_or_init(|| {
        let mut h = [[0.0f64; INTERP_TAPS]; 3];
        for ph in 1..=3usize {
            let mut sum = 0.0;
            for k in 0..INTERP_TAPS {
                // tap position relative to the interpolated point
                let t = (k as f64 - (INTERP_TAPS as f64 / 2.0 - 1.0)) - ph as f64 / 4.0;
                let x = PI * t;
                let sinc = if t.abs() < 1e-12 { 1.0 } else { x.sin() / x };
                let w = 0.5 + 0.5 * (PI * t / (INTERP_TAPS as f64 / 2.0 + 0.5)).cos();
                h[ph - 1][k] = sinc * w;
                sum += sinc * w;
            }
            for c in h[ph - 1].iter_mut() {
                *c /= sum;
            }
        }
        Interp { h }
    })
}

// ---- per style, the two release stages ----
// attack × , release × , fast ms, hold release, ramp dB
#[derive(Clone, Copy, Debug)]
struct StyleLaw {
    attack_factor: f64,
    release_factor: f64,
    fast_ms: f64,
    hold_release: f64,
    ramp_db: f64,
}

const LAWS: [StyleLaw; STYLE_COUNT] = [
    StyleLaw { attack_factor: 0.214, release_factor: 0.436, fast_ms: 0.080, hold_release: 1.0, ramp_db: 0.0 }, // Clean
    StyleLaw { attack_factor: 0.325, release_factor: 0.958, fast_ms: 0.146, hold_release: 0.365, ramp_db: 0.0 }, // Glue
    StyleLaw { attack_factor: 0.178, release_factor: 0.876, fast_ms: 0.512, hold_release: 0.522, ramp_db: 0.0 }, // Punch
    StyleLaw { attack_factor: 0.086, release_factor: 0.191, fast_ms: 0.183, hold_release: 1.0, ramp_db: 0.0 }, // Dynamic
    StyleLaw { attack_factor: 0.251, release_factor: 0.684, fast_ms: 0.327, hold_release: 0.008, ramp_db: 5.74 }, // Dense
    StyleLaw { attack_factor: 0.320, release_factor: 0.281, fast_ms: 0.048, hold_release: 0.128, ramp_db: 0.0 }, // Loud
    StyleLaw { attack_factor: 0.014, release_factor: 0.448, fast_ms: 0.027, hold_release: 0.885, ramp_db: 0.0 }, // Bus
    StyleLaw { attack_factor: 0.0115, release_factor: 0.642, fast_ms: 73.9, hold_release: 0.165, ramp_db: 0.52 }, // Safe
];

// round 190lp, revision 1: min look-ahead ms, depth slow / fast, hold after ms, zero-crossing hold
#[derive(Clone, Copy, Debug)]
struct StyleLaw1 {
    attack_factor: f64,
    release_factor: f64,
    fast_ms: f64,
    hold_release: f64,
    ramp_db: f64,
    min_look_ms: f64,
    depth_slow: f64,
    depth_fast: f64,
    post_hold_ms: f64,
    zc_hold: f64,
}

const LAWS1: [StyleLaw1; STYLE_COUNT] = [
    StyleLaw1 { attack_factor: 0.214, release_factor: 0.436, fast_ms: 0.080, hold_release: 1.0, ramp_db: 0.0, min_look_ms: 0.0, depth_slow: 1.5, depth_fast: 0.0, post_hold_ms: 0.0, zc_hold: 0.0 }, // Clean
    StyleLaw1 { attack_factor: 0.325, release_factor: 0.958, fast_ms: 0.0365, hold_release: 0.365, ramp_db: 0.0, min_look_ms: 0.0, depth_slow: 0.5, depth_fast: 0.0, post_hold_ms: 0.0, zc_hold: 0.0 }, // Glue
    StyleLaw1 { attack_factor: 0.178, release_factor: 0.876, fast_ms: 0.512, hold_release: 0.522, ramp_db: 0.0, min_look_ms: 0.0, depth_slow: 0.0, depth_fast: 0.0, post_hold_ms: 0.0, zc_hold: 0.0 }, // Punch
    StyleLaw1 { attack_factor: 0.086, release_factor: 0.191, fast_ms: 0.183, hold_release: 1.0, ramp_db: 0.0, min_look_ms: 0.0, depth_slow: 0.0, depth_fast: 0.0, post_hold_ms: 0.0, zc_hold: 0.0 }, // Dynamic
    StyleLaw1 { attack_factor: 0.251, release_factor: 0.684, fast_ms: 0.327, hold_release: 0.008, ramp_db: 5.74, min_look_ms: 0.0, depth_slow: 0.0, depth_fast: 0.0, post_hold_ms: 0.0, zc_hold: 0.5 }, // Dense
    StyleLaw1 { attack_factor: 1.81, release_factor: 0.795, fast_ms: 0.024, hold_release: 0.378, ramp_db: 0.0, min_look_ms: 0.0, depth_slow: 0.0, depth_fast: 0.0, post_hold_ms: 0.0, zc_hold: 0.875 }, // Loud
    StyleLaw1 { attack_factor: 0.056, release_factor: 0.224, fast_ms: 0.108, hold_release: 1.0, ramp_db: 0.0, min_look_ms: 0.0, depth_slow: 0.0, depth_fast: 0.0, post_hold_ms: 0.0, zc_hold: 0.75 }, // Bus
    StyleLaw1 { attack_factor: 0.023, release_factor: 0.642, fast_ms: 73.9, hold_release: 0.365, ramp_db: 0.52, min_look_ms: 0.0, depth_slow: 0.0, depth_fast: 0.0, post_hold_ms: 0.0, zc_hold: 1.0 }, // Safe
];
const MAX_POST_HOLD_MS: f64 = 20.0;

/// the slow stage's release speed (0 … 1) at the detected peak level `peak` (round tp172b3)
fn hold_speed(peak: f64, ceiling: f64, law: &StyleLaw) -> f64 {
    if law.hold_release >= 1.0 {
        return 1.0;
    }
    if peak >= ceiling {
        return law.hold_release;
    }
    if law.ramp_db <= 0.0 {
        return 1.0;
    }
    let h = 20.0 * (ceiling / peak.max(1e-9)).log10();
    law.hold_release + (1.0 - law.hold_release) * (h / law.ramp_db).min(1.0)
}

// error-feedback noise shaping filters (on the quantisation error of the last samples)
const SHAPERS: [[f64; 3]; 4] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, -1.0, 0.0], [1.623, -0.982, 0.109]];

// ---- running minimum over the last `len` values (monotonic queue in a ring) ----
#[derive(Clone, Debug, Default)]
pub struct SlidingMin {
    idx: Vec<i64>,
    val: Vec<f64>,
    head: usize,
    tail: usize,
    len: usize,
    index: i64,
}

impl SlidingMin {
    pub fn set_capacity(&mut self, n: usize) {
        self.idx = vec![0; n + 2];
        self.val = vec![0.0; n + 2];
        self.set_length(1);
    }

    pub fn set_length(&mut self, n: usize) {
        self.len = n.clamp(1, self.idx.len() - 1);
        self.head = 0;
        self.tail = 0;
        self.index = 0;
    }

    pub fn push(&mut self, v: f64) -> f64 {
        let cap = self.idx.len();
        while self.tail != self.head && self.val[(self.tail + cap - 1) % cap] >= v {
            self.tail = (self.tail + cap - 1) % cap;
        }
        self.idx[self.tail] = self.index;
        self.val[self.tail] = v;
        self.tail = (self.tail + 1) % cap;
        while self.idx[self.head] <= self.index - self.len as i64 {
            self.head = (self.head + 1) % cap;
        }
        self.index += 1;
        self.val[self.head]
    }
}

// ---- one limiter at one sample rate (the base rate, or an oversampled rate) ----
#[derive(Clone, Debug)]
pub struct Core {
    sample_rate: f64,
    max_look: i32,
    look: i32,
    extra_delay: i32,
    post_hold: i32,
    bits: i32,
    shaping: usize,
    err: [[f64; 3]; 2],
    rng: u64,
    dc_xl: f64,
    dc_xr: f64,
    dc_yl: f64,
    dc_yr: f64,
    dc_r: f64,
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    out_l: Vec<f32>,
    out_r: Vec<f32>,
    lim_l: Vec<f32>,
    lim_r: Vec<f32>,
    hist_l: [f64; INTERP_TAPS],
    hist_r: [f64; INTERP_TAPS],
    sc_hist_l: [f64; INTERP_TAPS],
    sc_hist_r: [f64; INTERP_TAPS],
    box_l: Vec<f64>,
    box_r: Vec<f64>,
    box_sum_l: f64,
    box_sum_r: f64,
    box_pos: usize,
    pos: usize,
    min_all: SlidingMin,
    min_l: SlidingMin,
    min_r: SlidingMin,
    fast_l: f64,
    fast_r: f64,
    slow_l: f64,
    slow_r: f64,
    peak_l: f64,
    peak_r: f64,
    level_db: f64,
    zc_positive: bool,
    zc_count: i32,
    hold_left_l: i32,
    hold_left_r: i32,
    zc_mean: f64,
    held_l: f64,
    held_r: f64,
}

impl Default for Core {
    fn default() -> Self {
        Self {
            sample_rate: 48000.0,
            max_look: 240,
            look: -1,
            extra_delay: 0,
            post_hold: 0,
            bits: 0,
            shaping: 0,
            err: [[0.0; 3]; 2],
            rng: 0x9e37_79b9_7f4a_7c15,
            dc_xl: 0.0,
            dc_xr: 0.0,
            dc_yl: 0.0,
            dc_yr: 0.0,
            dc_r: 0.9993,
            in_l: Vec::new(),
            in_r: Vec::new(),
            out_l: Vec::new(),
            out_r: Vec::new(),
            lim_l: Vec::new(),
            lim_r: Vec::new(),
            hist_l: [0.0; INTERP_TAPS],
            hist_r: [0.0; INTERP_TAPS],
            sc_hist_l: [0.0; INTERP_TAPS],
            sc_hist_r: [0.0; INTERP_TAPS],
            box_l: Vec::new(),
            box_r: Vec::new(),
            box_sum_l: 1.0,
            box_sum_r: 1.0,
            box_pos: 0,
            pos: 0,
            min_all: SlidingMin::default(),
            min_l: SlidingMin::default(),
            min_r: SlidingMin::default(),
            fast_l: 0.0,
            fast_r: 0.0,
            slow_l: 0.0,
            slow_r: 0.0,
            peak_l: 0.0,
            peak_r: 0.0,
            level_db: 0.0,
            zc_positive: true,
            zc_count: 0,
            hold_left_l: 0,
            hold_left_r: 0,
            zc_mean: 0.0,
            held_l: 1.0,
            held_r: 1.0,
        }
    }
}

impl Core {
    pub fn new() -> Self {
        Self::default()
    }

    /// `extra`: a plain delay added to the output (an oversampled core pads its latency to whole
    /// base-rate samples)
    pub fn prepare(&mut self, sr: f64, extra: i32) {
        self.sample_rate = sr;
        self.max_look = (MAX_LOOKAHEAD_MS * 0.001 * sr).ceil() as i32;
        self.extra_delay = extra.max(0);
        let ring = (self.max_look + self.extra_delay + 2) as usize;
        self.in_l = vec![0.0; ring];
        self.in_r = vec![0.0; ring];
        self.out_l = vec![0.0; ring];
        self.out_r = vec![0.0; ring];
        self.lim_l = vec![0.0; ring];
        self.lim_r = vec![0.0; ring];
        self.box_l = vec![1.0; self.max_look as usize + 1];
        self.box_r = vec![1.0; self.max_look as usize + 1];
        // room for revision 1's hold after the peak; the queue's result does not depend on its capacity
        let hold_cap = (self.max_look + 1) as usize + (MAX_POST_HOLD_MS * 0.001 * sr).ceil() as usize;
        self.min_all.set_capacity(hold_cap);
        self.min_l.set_capacity(hold_cap);
        self.min_r.set_capacity(hold_cap);
        self.reset();
    }

    pub fn latency(&self) -> i32 {
        self.max_look + INTERP_DELAY as i32 + self.extra_delay
    }

    pub fn reset(&mut self) {
        self.in_l.fill(0.0);
        self.in_r.fill(0.0);
        self.out_l.fill(0.0);
        self.out_r.fill(0.0);
        self.lim_l.fill(0.0);
        self.lim_r.fill(0.0);
        self.hist_l = [0.0; INTERP_TAPS];
        self.hist_r = [0.0; INTERP_TAPS];
        self.sc_hist_l = [0.0; INTERP_TAPS];
        self.sc_hist_r = [0.0; INTERP_TAPS];
        self.pos = 0;
        self.fast_l = 0.0;
        self.fast_r = 0.0;
        self.slow_l = 0.0;
        self.slow_r = 0.0;
        self.level_db = 0.0;
        self.peak_l = 0.0;
        self.peak_r = 0.0;
        self.zc_positive = true;
        self.zc_count = 0;
        self.hold_left_l = 0;
        self.hold_left_r = 0;
        self.zc_mean = 0.0;
        self.held_l = 1.0;
        self.held_r = 1.0;
        self.dc_xl = 0.0;
        self.dc_xr = 0.0;
        self.dc_yl = 0.0;
        self.dc_yr = 0.0;
        self.err = [[0.0; 3]; 2];
        self.rng = 0x9e37_79b9_7f4a_7c15;
        self.look = -1; // rebuilt by the next run()
    }

    /// `scl` / `scr`: the external side chain: when given, the required gain is computed from it
    /// (after the same gain) instead of the programme; the safety clip still holds the programme
    /// at the ceiling. Returns the lowest gain of the block.
    /// `post` (true-peak limiting): a true-peak guard follows this core, so Unity gain is left to
    /// the caller (the guard works against the ceiling), and with Audition on `keep_l` / `keep_r`
    /// receive the limited signal beside the removed one in `left` / `right`.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        n: usize,
        p: &[f32],
        scl: Option<&[f32]>,
        scr: Option<&[f32]>,
        dither_here: bool,
        post: bool,
        mut keep_l: Option<&mut [f32]>,
        mut keep_r: Option<&mut [f32]>,
    ) -> f64 {
        let gain = 10.0f64.powf(gain_db(p[0]) / 20.0);
        let ceiling = 10.0f64.powf(ceiling_db(p[1]) / 20.0);
        let rev1 = p[P_REVISION] >= 0.5;
        let style_index = match style(p[param::STYLE]) {
            Style::Clean => 0,
            Style::Glue => 1,
            Style::Punch => 2,
            Style::Dynamic => 3,
            Style::Dense => 4,
            Style::Loud => 5,
            Style::Bus => 6,
            Style::Safe => 7,
        };
        let law1 = &LAWS1[style_index];
        let look_ms = if rev1 { lookahead_ms(p[param::LOOKAHEAD]).max(law1.min_look_ms) } else { lookahead_ms(p[param::LOOKAHEAD]) };
        let new_look = ((look_ms * 0.001 * self.sample_rate).round() as i32).clamp(1, self.max_look);
        let new_post = if rev1 { (law1.post_hold_ms.min(MAX_POST_HOLD_MS) * 0.001 * self.sample_rate).round() as i32 } else { 0 };
        if new_look != self.look || new_post != self.post_hold {
            self.look = new_look;
            self.post_hold = new_post;
            let l = (self.look + 1 + self.post_hold) as usize;
            self.min_all.set_length(l);
            self.min_l.set_length(l);
            self.min_r.set_length(l);
            self.box_l.fill(1.0);
            self.box_r.fill(1.0);
            self.box_sum_l = self.look as f64;
            self.box_sum_r = self.look as f64;
            self.box_pos = 0;
        }
        let law = if rev1 {
            StyleLaw { attack_factor: law1.attack_factor, release_factor: law1.release_factor, fast_ms: law1.fast_ms, hold_release: law1.hold_release, ramp_db: law1.ramp_db }
        } else {
            LAWS[style_index]
        };
        let d_slow = if rev1 { law1.depth_slow * 0.1 } else { 0.0 };
        let d_fast = if rev1 { law1.depth_fast * 0.1 } else { 0.0 };
        let zc_on = rev1 && law1.zc_hold > 0.0;
        let zc_max = 0.02 * self.sample_rate; // (the half period of 25 Hz)
        let rel = release_ms(p[param::RELEASE]) * 0.001 * self.sample_rate;
        let k_fast = 1.0 - (-1.0 / (law.fast_ms * 0.001 * self.sample_rate).max(1.0)).exp();
        let k_slow = 1.0 - (-1.0 / (rel * law.release_factor + 0.012 * self.sample_rate).max(1.0)).exp();
        let k_peak = (-1.0 / (0.01 * self.sample_rate)).exp();
        let true_peak = p[param::TRUE_PEAK] >= 0.5;
        let link = clamp(p[param::LINK] as f64, 0.0, 1.0);
        let attack_samples = attack_ms(p[param::ATTACK]) * 0.001 * self.sample_rate;
        let k_attack = if attack_samples * law.attack_factor >= 1.0 {
            1.0 - (-1.0 / (attack_samples * law.attack_factor)).exp()
        } else {
            1.0
        };
        let link_release = clamp(p[param::LINK_RELEASE] as f64, 0.0, 1.0);
        let unity = p[param::UNITY] >= 0.5 && !post;
        let audition = p[param::AUDITION] >= 0.5;
        let dc_filter = p[param::DC_FILTER] >= 0.5;
        let keep = post && audition && keep_l.is_some() && keep_r.is_some();
        if !dc_filter {
            self.dc_xl = 0.0;
            self.dc_xr = 0.0;
            self.dc_yl = 0.0;
            self.dc_yr = 0.0;
        }
        self.dc_r = (-2.0 * PI * 5.0 / self.sample_rate).exp();
        self.bits = if dither_here { dither_bits(p[param::DITHER]) } else { 0 };
        self.shaping = noise_shaping(p[param::SHAPING]);
        // the levelling stage: after the gain, the linked peak over Level threshold is taken down
        // (inf : 1, 6 dB knee) with Level attack and Release; the limiter then works on the result.
        let level_thr = level_threshold_db(p[param::LEVEL_THRESHOLD]);
        let levelling = level_thr < -0.05;
        let level_knee = 10.0f64.powf((level_thr - 3.0) / 20.0);
        let k_level_up = 1.0 - (-1.0 / (level_attack_ms(p[param::LEVEL_ATTACK]) * 0.001 * self.sample_rate).max(1.0)).exp();
        let k_level_down = 1.0 - (-1.0 / rel.max(1.0)).exp();
        if !levelling {
            self.level_db = 0.0;
        }
        let ip = interp();
        let len = self.in_l.len();
        let pad = (self.max_look - self.look + self.extra_delay) as i32;
        let external = scl.is_some() && scr.is_some();
        let mut min_gain = 1.0f64;

        for i in 0..n {
            // history for the inter-sample estimate; the detection point is `interpDelay` samples back
            let mut xl = left[i] as f64;
            let mut xr = right[i] as f64;
            if dc_filter {
                // one-pole high pass at ~5 Hz
                let yl = xl - self.dc_xl + self.dc_r * self.dc_yl;
                let yr = xr - self.dc_xr + self.dc_r * self.dc_yr;
                self.dc_xl = xl;
                self.dc_xr = xr;
                self.dc_yl = yl;
                self.dc_yr = yr;
                xl = yl;
                xr = yr;
            }
            if levelling {
                let pk = xl.abs().max(xr.abs()) * gain;
                let mut need = 0.0;
                if pk > level_knee {
                    let o = 20.0 * pk.log10() - level_thr;
                    need = if o >= 3.0 { o } else { (o + 3.0) * (o + 3.0) / 12.0 };
                }
                self.level_db += (need - self.level_db) * if need > self.level_db { k_level_up } else { k_level_down };
                if self.level_db > 1.0e-4 {
                    let g = 10.0f64.powf(-self.level_db / 20.0);
                    xl *= g;
                    xr *= g;
                    min_gain = min_gain.min(g);
                } else {
                    self.level_db = 0.0;
                }
            }
            self.hist_l.rotate_left(1);
            self.hist_l[INTERP_TAPS - 1] = xl * gain;
            self.hist_r.rotate_left(1);
            self.hist_r[INTERP_TAPS - 1] = xr * gain;
            let cl = self.hist_l[INTERP_TAPS / 2 - 1];
            let cr = self.hist_r[INTERP_TAPS / 2 - 1];
            let mut pl;
            let mut pr;
            let dl: [f64; INTERP_TAPS];
            let dr: [f64; INTERP_TAPS];
            if external {
                self.sc_hist_l.rotate_left(1);
                self.sc_hist_l[INTERP_TAPS - 1] = scl.unwrap()[i] as f64 * gain;
                self.sc_hist_r.rotate_left(1);
                self.sc_hist_r[INTERP_TAPS - 1] = scr.unwrap()[i] as f64 * gain;
                dl = self.sc_hist_l;
                dr = self.sc_hist_r;
            } else {
                dl = self.hist_l;
                dr = self.hist_r;
            }
            pl = dl[INTERP_TAPS / 2 - 1].abs();
            pr = dr[INTERP_TAPS / 2 - 1].abs();
            if true_peak {
                for ph in 0..3 {
                    let mut sl = 0.0;
                    let mut sr = 0.0;
                    for k in 0..INTERP_TAPS {
                        sl += ip.h[ph][k] * dl[k];
                        sr += ip.h[ph][k] * dr[k];
                    }
                    pl = pl.max(sl.abs());
                    pr = pr.max(sr.abs());
                }
            }

            // required gain, held over look + 1 samples, then a box average of `look` samples
            let req_all = 1.0f64.min(ceiling / pl.max(pr).max(1e-12));
            let req_l = 1.0f64.min(ceiling / pl.max(1e-12));
            let req_r = 1.0f64.min(ceiling / pr.max(1e-12));
            let h_all = self.min_all.push(req_all);
            let h_l = self.min_l.push(req_l);
            let h_r = self.min_r.push(req_r);
            let t_l = link * h_all + (1.0 - link) * h_l;
            let t_r = link * h_all + (1.0 - link) * h_r;
            self.box_sum_l += t_l - self.box_l[self.box_pos];
            self.box_l[self.box_pos] = t_l;
            self.box_sum_r += t_r - self.box_r[self.box_pos];
            self.box_r[self.box_pos] = t_r;
            self.box_pos = (self.box_pos + 1) % self.look as usize;
            let mut a_l = 1.0f64.min(self.box_sum_l / self.look as f64);
            let mut a_r = 1.0f64.min(self.box_sum_r / self.look as f64);
            if zc_on {
                // revision 1: the hold of about one half period (zero crossings of the detected mid)
                let mid = cl + cr;
                let positive = mid >= 0.0;
                if positive != self.zc_positive && mid.abs() > 1.0e-6 {
                    self.zc_positive = positive;
                    self.zc_mean += ((self.zc_count as f64).min(zc_max) - self.zc_mean) * 0.3;
                    self.zc_count = 0;
                } else if self.zc_count < 1 << 30 {
                    self.zc_count += 1;
                }
                let hold_n = zc_max.min(law1.zc_hold * self.zc_mean) as i32;
                if a_l <= self.held_l {
                    self.held_l = a_l;
                    self.hold_left_l = hold_n;
                } else if self.hold_left_l > 0 {
                    self.hold_left_l -= 1;
                } else {
                    self.held_l = a_l;
                }
                if a_r <= self.held_r {
                    self.held_r = a_r;
                    self.hold_left_r = hold_n;
                } else if self.hold_left_r > 0 {
                    self.hold_left_r -= 1;
                } else {
                    self.held_r = a_r;
                }
                a_l = self.held_l;
                a_r = self.held_r;
            }

            // release: both stages in dB; the gain is the deeper of the requirement and the two stages
            let d_l = 20.0 * a_l.max(1e-9).log10();
            let d_r = 20.0 * a_r.max(1e-9).log10();
            self.peak_l = pl.max(self.peak_l * k_peak);
            self.peak_r = pr.max(self.peak_r * k_peak);
            let t_link = link * self.peak_l.max(self.peak_r);
            if !rev1 {
                self.fast_l = if d_l < self.fast_l { d_l } else { self.fast_l + (d_l - self.fast_l) * k_fast };
                self.fast_r = if d_r < self.fast_r { d_r } else { self.fast_r + (d_r - self.fast_r) * k_fast };
                let speed_l = hold_speed(t_link + (1.0 - link) * self.peak_l, ceiling, &law);
                let speed_r = hold_speed(t_link + (1.0 - link) * self.peak_r, ceiling, &law);
                self.slow_l += (d_l - self.slow_l) * if d_l < self.slow_l { k_attack } else { k_slow * speed_l };
                self.slow_r += (d_r - self.slow_r) * if d_r < self.slow_r { k_attack } else { k_slow * speed_r };
            } else {
                // revision 1: a stage holding a deep reduction recovers faster (dSlow / dFast per dB)
                self.fast_l = if d_l < self.fast_l {
                    d_l
                } else {
                    self.fast_l + (d_l - self.fast_l) * (k_fast * (1.0 - d_fast * self.fast_l)).min(1.0)
                };
                self.fast_r = if d_r < self.fast_r {
                    d_r
                } else {
                    self.fast_r + (d_r - self.fast_r) * (k_fast * (1.0 - d_fast * self.fast_r)).min(1.0)
                };
                let speed_l = hold_speed(t_link + (1.0 - link) * self.peak_l, ceiling, &law);
                let speed_r = hold_speed(t_link + (1.0 - link) * self.peak_r, ceiling, &law);
                self.slow_l += (d_l - self.slow_l)
                    * if d_l < self.slow_l {
                        k_attack
                    } else {
                        (k_slow * (1.0 - d_slow * self.slow_l)).min(1.0) * speed_l
                    };
                self.slow_r += (d_r - self.slow_r)
                    * if d_r < self.slow_r {
                        k_attack
                    } else {
                        (k_slow * (1.0 - d_slow * self.slow_r)).min(1.0) * speed_r
                    };
            }
            let mut g_l = a_l.min(10.0f64.powf(self.fast_l.min(self.slow_l) / 20.0));
            let mut g_r = a_r.min(10.0f64.powf(self.fast_r.min(self.slow_r) / 20.0));
            if link_release > link {
                // the release stage linked further than the transients
                let shared = g_l.min(g_r);
                let f = (link_release - link) / (1.0 - link);
                g_l += f * (shared - g_l);
                g_r += f * (shared - g_r);
            }

            min_gain = min_gain.min(g_l.min(g_r));
            self.in_l[self.pos] = cl as f32;
            self.in_r[self.pos] = cr as f32;
            let back = (self.pos as i32 - self.look + len as i32).rem_euclid(len as i32) as usize;
            let mut yl = clamp(self.in_l[back] as f64 * g_l, -ceiling, ceiling); // safety clip
            let mut yr = clamp(self.in_r[back] as f64 * g_r, -ceiling, ceiling);
            if keep {
                self.lim_l[self.pos] = yl as f32;
                self.lim_r[self.pos] = yr as f32;
            }
            if audition {
                // what is removed
                yl = self.in_l[back] as f64 - yl;
                yr = self.in_r[back] as f64 - yr;
            }
            if unity {
                yl /= gain;
                yr /= gain;
            }
            if self.bits > 0 {
                yl = self.dither(yl, 0);
                yr = self.dither(yr, 1);
            }
            // the rest of the maximum look-ahead as plain delay, so the latency never changes
            self.out_l[self.pos] = yl as f32;
            self.out_r[self.pos] = yr as f32;
            let rd = (self.pos as i32 - pad + len as i32).rem_euclid(len as i32) as usize;
            left[i] = self.out_l[rd];
            right[i] = self.out_r[rd];
            if keep {
                keep_l.as_mut().unwrap()[i] = self.lim_l[rd];
                keep_r.as_mut().unwrap()[i] = self.lim_r[rd];
            }
            self.pos = (self.pos + 1) % len;
        }
        min_gain
    }

    // TPDF dither at the chosen word length with error-feedback noise shaping
    pub fn dither(&mut self, x: f64, ch: usize) -> f64 {
        let scale = 2.0f64.powi(self.bits - 1);
        let h = &SHAPERS[self.shaping];
        let (e0, e1, e2) = (self.err[ch][0], self.err[ch][1], self.err[ch][2]);
        let v = x - (h[0] * e0 + h[1] * e1 + h[2] * e2);
        let tpdf = self.rand01() - self.rand01(); // ±1 LSB, triangular
        let q = (v * scale + tpdf).round() / scale;
        let e = &mut self.err[ch];
        e[2] = e[1];
        e[1] = e[0];
        e[0] = q - v;
        q
    }

    pub fn rand01(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 * (1.0 / 9007199254740992.0)
    }

    /// whether prepare() has run (the C++ checks `inL.empty()`)
    pub fn is_prepared(&self) -> bool {
        !self.in_l.is_empty()
    }

    /// the dither settings the caller owns (the oversampled paths set them per block)
    pub fn set_dither(&mut self, bits: i32, shaping: usize) {
        self.bits = bits;
        self.shaping = shaping;
    }
}

// ---- the true-peak guard ----
// With True peak on, the core asks for the gain from a 4× estimate of its INPUT and applies a
// gain that moves: the product has inter-sample peaks the estimate never saw. This stage ends
// the chain at the base rate and holds the ceiling on what really leaves the plugin:
//  - the true peak of every sample period of its input, by the meter's own estimator and, as
//    true-peak meters differ, also by a short 4× interpolator (24 taps per phase, Kaiser β = 8):
//    the higher of the two counts;
//  - required gain = ceiling / peak, held over the gain's ramp plus `reach` samples each side of
//    the peak and smoothed by two running means of 0.125 ms: the gain is a small smooth dip
//    around each overshoot, exactly 1 everywhere else;
//  - the dip is taken 6 % deeper than ceiling / peak asks (`deepen`);
//  - the clip of the samples stays behind it as the last word.
// Latency: the estimator's 67 samples + the ramp + `reach` (85 samples at 44.1 and 48 kHz).
pub struct Guard {
    box_len: usize, // (the C++ `box`)
    lat: usize,
    pos: usize,
    box_pos: usize,
    ones: usize,
    tp: [loudness::TruePeak; 2],
    fit: [loudness::PeakFit; 2],
    hold: SlidingMin,
    b1: Vec<f64>,
    b2: Vec<f64>,
    sum1: f64,
    sum2: f64,
    y_l: Vec<f32>,
    y_r: Vec<f32>,
    d_l: Vec<f32>,
    d_r: Vec<f32>,
}

impl Guard {
    pub const SOFT_TAPS: usize = 24;
    pub const REACH: usize = 8;
    pub const DEEPEN: f64 = 0.06;

    pub fn box_length(sr: f64) -> usize {
        (2i64).max((0.000125 * sr).round() as i64) as usize
    }

    pub fn latency_at(sr: f64) -> usize {
        loudness::TruePeak::DELAY - 1 + 2 * Self::box_length(sr) - 2 + Self::REACH
    }

    pub fn new() -> Self {
        Self {
            box_len: 6,
            lat: 85,
            pos: 0,
            box_pos: 0,
            ones: 0,
            tp: [loudness::TruePeak::new(), loudness::TruePeak::new()],
            fit: [loudness::PeakFit::default(); 2],
            hold: SlidingMin::default(),
            b1: Vec::new(),
            b2: Vec::new(),
            sum1: 6.0,
            sum2: 6.0,
            y_l: Vec::new(),
            y_r: Vec::new(),
            d_l: Vec::new(),
            d_r: Vec::new(),
        }
    }

    pub fn prepare(&mut self, sr: f64) {
        let _ = soft();
        self.box_len = Self::box_length(sr);
        self.lat = Self::latency_at(sr);
        for v in [&mut self.y_l, &mut self.y_r, &mut self.d_l, &mut self.d_r] {
            *v = vec![0.0; self.lat + 1];
        }
        self.b1 = vec![1.0; self.box_len];
        self.b2 = vec![1.0; self.box_len];
        self.hold.set_capacity(2 * self.box_len - 2 + 2 * Self::REACH + 1);
        self.reset();
    }

    pub fn latency(&self) -> usize {
        self.lat
    }

    pub fn reset(&mut self) {
        for v in [&mut self.y_l, &mut self.y_r, &mut self.d_l, &mut self.d_r] {
            v.fill(0.0);
        }
        self.b1.fill(1.0);
        self.b2.fill(1.0);
        self.sum1 = self.box_len as f64;
        self.sum2 = self.box_len as f64;
        self.hold.set_length(2 * self.box_len - 2 + 2 * Self::REACH + 1);
        for t in self.tp.iter_mut() {
            t.clear();
        }
        for f in self.fit.iter_mut() {
            f.clear();
        }
        self.pos = 0;
        self.box_pos = 0;
        self.ones = 0;
    }

    /// `left` / `right`: the limited signal in, the guarded signal out (delayed by latency()).
    /// `rem_l` / `rem_r` (Audition, or None): what the stages before removed in, what the whole
    /// limiter removes out. Returns the lowest gain of the block.
    pub fn run(&mut self, left: &mut [f32], right: &mut [f32], n: usize, ceiling: f64, mut rem_l: Option<&mut [f32]>, mut rem_r: Option<&mut [f32]>) -> f64 {
        let ring = self.lat + 1;
        let sf = soft();
        // under this level nothing the estimators could return reaches the ceiling
        let gate = ceiling / loudness::TruePeak::gate_bound() * 0.999;
        self.tp[0].set_gate(gate);
        self.tp[1].set_gate(gate);
        let skip = (ceiling / loudness::TruePeak::FIT_REACH) as f32; // (a peak under it cannot reach the ceiling)
        let mut min_gain = 1.0f64;
        for i in 0..n {
            let xl = left[i];
            let xr = right[i];
            let mut peak = self.tp[0].push(xl as f64, ceiling).max(self.tp[1].push(xr as f64, ceiling));
            if !(self.tp[0].quiet() && self.tp[1].quiet()) {
                let nf = loudness::TruePeak::DELAY - Self::SOFT_TAPS / 2;
                let mut ms = [0.0f32; 2];
                let mut x = [0.0f32; Self::SOFT_TAPS];
                for c in 0..2 {
                    // the short interpolator over the same sample period (the sample itself, then the three points)
                    x.copy_from_slice(&self.tp[c].newest_first()[nf..nf + Self::SOFT_TAPS]);
                    let mut m = 0.0f32;
                    self.fit[c].feed(x[Self::SOFT_TAPS / 2], &mut m, skip);
                    for ph in 0..3 {
                        let d = loudness::dot4(&sf.h[ph], &x, Self::SOFT_TAPS);
                        self.fit[c].feed(d, &mut m, skip);
                    }
                    ms[c] = m;
                }
                peak = peak.max((ms[0] as f64).max(ms[1] as f64));
            }
            let mut need = 1.0;
            if peak > ceiling {
                need = ceiling / peak;
                need *= 1.0 - Self::DEEPEN * (1.0 - need);
            }
            let h = self.hold.push(need);
            self.ones = if h >= 1.0 { (self.ones + 1).min(2 * self.box_len) } else { 0 };
            // two running means; pinned to exactly 1 once everything they hold is 1
            self.sum1 += h - self.b1[self.box_pos];
            self.b1[self.box_pos] = h;
            if self.ones >= self.box_len {
                self.sum1 = self.box_len as f64;
            }
            let m1 = 1.0f64.min(self.sum1 / self.box_len as f64);
            self.sum2 += m1 - self.b2[self.box_pos];
            self.b2[self.box_pos] = m1;
            self.box_pos = (self.box_pos + 1) % self.box_len;
            let mut g = 1.0f64.min(self.sum2 / self.box_len as f64);
            if self.ones >= 2 * self.box_len {
                self.sum2 = self.box_len as f64;
                g = 1.0;
            }
            min_gain = min_gain.min(g);

            self.y_l[self.pos] = xl;
            self.y_r[self.pos] = xr;
            let back = (self.pos + 1) % ring; // `lat` samples ago
            let il = self.y_l[back] as f64;
            let ir = self.y_r[back] as f64;
            let ol = if g < 1.0 { clamp(il * g, -ceiling, ceiling) } else { clamp(il, -ceiling, ceiling) };
            let orr = if g < 1.0 { clamp(ir * g, -ceiling, ceiling) } else { clamp(ir, -ceiling, ceiling) };
            left[i] = ol as f32;
            right[i] = orr as f32;
            if let (Some(rl), Some(rr)) = (rem_l.as_deref_mut(), rem_r.as_deref_mut()) {
                self.d_l[self.pos] = rl[i];
                self.d_r[self.pos] = rr[i];
                rl[i] = (self.d_l[back] as f64 + (il - ol)) as f32;
                rr[i] = (self.d_r[back] as f64 + (ir - orr)) as f32;
            }
            self.pos = (self.pos + 1) % ring;
        }
        min_gain
    }
}

impl Default for Guard {
    fn default() -> Self {
        Self::new()
    }
}

struct Soft {
    h: [[f32; Guard::SOFT_TAPS]; 3],
}

fn soft() -> &'static Soft {
    use std::sync::OnceLock;
    static SOFT: OnceLock<Soft> = OnceLock::new();
    SOFT.get_or_init(|| {
        let mut h = [[0.0f32; Guard::SOFT_TAPS]; 3];
        for ph in 1..=3usize {
            let mut c = [0.0f64; Guard::SOFT_TAPS];
            let mut sum = 0.0;
            for j in 0..Guard::SOFT_TAPS {
                let u = (Guard::SOFT_TAPS as f64 / 2.0 - j as f64) - ph as f64 / 4.0; // sample position - the point's
                c[j] = (PI * u).sin() / (PI * u) * loudness::kaiser(u / (Guard::SOFT_TAPS as f64 / 2.0), 8.0);
                sum += c[j];
            }
            for j in 0..Guard::SOFT_TAPS {
                h[ph - 1][j] = (c[j] / sum) as f32;
            }
        }
        Soft { h }
    })
}

// ---- latency ----
pub fn guard_latency(sr: f64) -> usize {
    Guard::latency_at(sr)
}

/// `factor` > 1 needs `mixsuite::Oversampler::latency()` (MixSuite.cpp, not ported yet): with
/// factor 1 this is the whole latency.
pub fn latency_for(sr: f64, factor: i32, true_peak: bool, oversampler_latency: i32) -> i32 {
    (MAX_LOOKAHEAD_MS * 0.001 * sr).ceil() as i32
        + INTERP_DELAY as i32
        + if factor > 1 { oversampler_latency } else { 0 }
        + if true_peak { Guard::latency_at(sr) as i32 } else { 0 }
}

pub fn latency_at(sr: f64, true_peak: bool) -> i32 {
    latency_for(sr, 1, true_peak, 0)
}

const CHUNK: usize = 1024;
const MAX_FACTOR: usize = 8;

/// The Apex Limiter's `Effect`: the limiter cores at the base or the oversampled rate, the
/// true-peak guard, the loudness meter and the dither.
///
/// Difference from the C++: `Effect::setSidechain` keeps raw pointers there; here the side
/// chain is copied into reusable buffers (the DSP reads the same values), and the `EffectSlot` /
/// `EffectKind` factories of `Effects.h` stay with `Song.h`.
pub struct ApexLimiterEffect {
    sample_rate: f64,
    base: Core,
    over: [Core; 3], // 2x, 4x, 8x
    os: [Oversampler; 2],
    os_side: [Oversampler; 2],
    os_sc: [Oversampler; 2],
    os_keep: [Oversampler; 2],
    os_factor: i32,
    known_factor: i32,
    guarded: bool,
    known_true_peak: bool, // (True peak is on by default)
    guard: Guard,
    copy: [f32; CHUNK],
    keep_l: [f32; CHUNK],
    keep_r: [f32; CHUNK],
    up_l: Vec<f32>,
    up_r: Vec<f32>,
    up_sc_l: Vec<f32>,
    up_sc_r: Vec<f32>,
    up_keep_l: Vec<f32>,
    up_keep_r: Vec<f32>,
    sc_l: Vec<f32>,
    sc_r: Vec<f32>,
    has_sc: bool,
    loud: loudness::Meter,
    meters_shown: bool,
    last_reset: f32,
    latency: i32,
    meters: [f32; 8],
    shifted: EffectParams, // (revision 1: the parameters with the ceiling at 0 dB)
}

impl Default for ApexLimiterEffect {
    fn default() -> Self {
        Self::new()
    }
}

impl ApexLimiterEffect {
    pub fn new() -> Self {
        let mut e = Self {
            sample_rate: 48000.0,
            base: Core::new(),
            over: [Core::new(), Core::new(), Core::new()],
            os: [Oversampler::new(), Oversampler::new()],
            os_side: [Oversampler::new(), Oversampler::new()],
            os_sc: [Oversampler::new(), Oversampler::new()],
            os_keep: [Oversampler::new(), Oversampler::new()],
            os_factor: 1,
            known_factor: 1,
            guarded: true,
            known_true_peak: true,
            guard: Guard::new(),
            copy: [0.0; CHUNK],
            keep_l: [0.0; CHUNK],
            keep_r: [0.0; CHUNK],
            up_l: vec![0.0; CHUNK * MAX_FACTOR],
            up_r: vec![0.0; CHUNK * MAX_FACTOR],
            up_sc_l: vec![0.0; CHUNK * MAX_FACTOR],
            up_sc_r: vec![0.0; CHUNK * MAX_FACTOR],
            up_keep_l: vec![0.0; CHUNK * MAX_FACTOR],
            up_keep_r: vec![0.0; CHUNK * MAX_FACTOR],
            sc_l: Vec::new(),
            sc_r: Vec::new(),
            has_sc: false,
            loud: loudness::Meter::new(),
            meters_shown: true,
            last_reset: 0.0,
            latency: latency_at(48000.0, true),
            meters: [0.0; 8],
            shifted: [0.0; 192],
        };
        e.prepare(48000.0);
        e
    }

    fn prepare_impl(&mut self, sr: f64) {
        self.sample_rate = sr;
        self.base.prepare(sr, 0);
        for k in 0..3 {
            // the high-rate core's latency padded to the base core's latency × factor (whole base-rate samples)
            let f = 2 << k;
            let over_latency = (MAX_LOOKAHEAD_MS * 0.001 * sr * f as f64).ceil() as i32 + INTERP_DELAY as i32;
            self.over[k].prepare(sr * f as f64, f * self.base.latency() - over_latency);
        }
        self.loud.prepare(sr);
        self.guard.prepare(sr);
        self.latency = latency_for(sr, self.known_factor, self.known_true_peak, Oversampler::latency());
        self.reset_impl();
    }

    fn reset_impl(&mut self) {
        self.base.reset();
        for c in self.over.iter_mut() {
            c.reset();
        }
        for o in self.os.iter_mut().chain(self.os_side.iter_mut()).chain(self.os_sc.iter_mut()).chain(self.os_keep.iter_mut()) {
            o.reset();
        }
        self.guard.reset();
        self.loud.reset();
    }

    pub fn latency_samples(&self) -> i32 {
        self.latency
    }

    pub fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        if let (Some(l), Some(r)) = (left, right) {
            self.sc_l.clear();
            self.sc_l.extend_from_slice(l);
            self.sc_r.clear();
            self.sc_r.extend_from_slice(r);
            self.has_sc = true;
        } else {
            self.has_sc = false;
        }
    }

    pub fn preset_latency(&mut self, p: &EffectParams) {
        self.known_factor = oversampling_factor(p[param::OVERSAMPLING]);
        self.known_true_peak = p[param::TRUE_PEAK] >= 0.5;
        self.latency = latency_for(self.sample_rate, self.known_factor, self.known_true_peak, Oversampler::latency());
    }

    /// live meters for the editor: 0 = gain reduction over 0 … 30 dB (0..1), 2 = input peak,
    /// 3 = output peak; 1 = momentary, 4 = short term, 5 = integrated, 6 = loudness range,
    /// 7 = the highest output peak so far
    pub fn control_output(&self, k: usize) -> f32 {
        if k < self.meters.len() { self.meters[k] } else { 0.0 }
    }

    pub fn set_meters_shown(&mut self, shown: bool) {
        if shown && !self.meters_shown {
            self.loud.reset();
        }
        self.meters_shown = shown;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p_in: &EffectParams, _bpm: f64) {
        // round 190lp, revision 1: the reference's output level is a gain after a limiter that holds
        // 0 dB. The chain runs at a 0 dB ceiling without dither, then the level, then the dither
        let level_after = p_in[P_REVISION] >= 0.5 && p_in[param::CEILING] < 1.0;
        if level_after {
            self.shifted = *p_in;
            self.shifted[param::CEILING] = 1.0;
            self.shifted[param::DITHER] = 0.0;
        }
        let p_owned: EffectParams = if level_after { self.shifted } else { *p_in };
        let p: &EffectParams = &p_owned;
        let level_from: Option<&EffectParams> = if level_after { Some(p_in) } else { None };
        self.process_chain(left, right, n, p, level_from);
    }

    fn process_chain(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, level_from: Option<&EffectParams>) {
        if !self.base.is_prepared() {
            self.prepare_impl(self.sample_rate);
        }
        let factor = oversampling_factor(p[param::OVERSAMPLING]);
        if factor != self.os_factor {
            self.os_factor = factor;
            for c in self.over.iter_mut() {
                c.reset();
            }
            let f = factor.max(2);
            for o in self.os.iter_mut().chain(self.os_side.iter_mut()).chain(self.os_sc.iter_mut()).chain(self.os_keep.iter_mut()) {
                o.set_factor(f);
                o.reset();
            }
            self.guard.reset();
        }
        self.known_factor = factor;
        // with True peak on, the true-peak guard ends the chain (its latency is part of the report)
        let true_peak = p[param::TRUE_PEAK] >= 0.5;
        if true_peak != self.guarded {
            self.guarded = true_peak;
            self.guard.reset();
            for o in self.os_keep.iter_mut() {
                o.reset();
            }
        }
        self.known_true_peak = true_peak;
        self.latency = latency_for(self.sample_rate, factor, true_peak, Oversampler::latency());
        // the loudness meter's reset button flips its value (a "momentary" switch)
        if p[param::LOUDNESS_RESET] != self.last_reset {
            self.last_reset = p[param::LOUDNESS_RESET];
            self.loud.reset();
        }
        let external = p[param::SIDECHAIN] >= 0.5 && self.has_sc;

        let mut in_peak = 0.0f32;
        for i in 0..n {
            in_peak = in_peak.max(left[i].abs()).max(right[i].abs());
        }
        let mut min_gain = 1.0f64;
        if true_peak {
            min_gain = self.run_guarded(left, right, n, p, factor, external);
        } else if factor == 1 {
            let (scl, scr): (Option<&[f32]>, Option<&[f32]>) =
                if external { (Some(&self.sc_l), Some(&self.sc_r)) } else { (None, None) };
            min_gain = self.base.run(left, right, n, p, scl, scr, true, false, None, None);
        } else {
            let core_index = if factor == 2 { 0 } else if factor == 4 { 1 } else { 2 };
            let mut start = 0;
            while start < n {
                let m = CHUNK.min(n - start);
                let up = m * factor as usize;
                // upsample (the audio, and the side chain on the same path so both stay aligned)
                for c in 0..2 {
                    let src: &[f32] = if c == 0 { &left[start..start + m] } else { &right[start..start + m] };
                    self.copy[..m].copy_from_slice(src);
                    let (side, dst) = if c == 0 { (&mut self.os_side[0], &mut self.up_l) } else { (&mut self.os_side[1], &mut self.up_r) };
                    let mut k = 0usize;
                    side.process(&mut self.copy[..m], m, |v| {
                        dst[k.min(up - 1)] = v;
                        k += 1;
                        0.0
                    });
                    if external {
                        let src: &[f32] = if c == 0 { &self.sc_l[start..start + m] } else { &self.sc_r[start..start + m] };
                        self.copy[..m].copy_from_slice(src);
                        let (sc, sdst) = if c == 0 { (&mut self.os_sc[0], &mut self.up_sc_l) } else { (&mut self.os_sc[1], &mut self.up_sc_r) };
                        let mut j = 0usize;
                        sc.process(&mut self.copy[..m], m, |v| {
                            sdst[j.min(up - 1)] = v;
                            j += 1;
                            0.0
                        });
                    }
                }
                let (uscl, uscr): (Option<&[f32]>, Option<&[f32]>) =
                    if external { (Some(&self.up_sc_l), Some(&self.up_sc_r)) } else { (None, None) };
                let g = self.over[core_index].run(&mut self.up_l, &mut self.up_r, up, p, uscl, uscr, false, false, None, None);
                min_gain = min_gain.min(g);
                for c in 0..2 {
                    let src: &[f32] = if c == 0 { &self.up_l } else { &self.up_r };
                    let (os, target) = if c == 0 { (&mut self.os[0], &mut left[start..start + m]) } else { (&mut self.os[1], &mut right[start..start + m]) };
                    let mut k = 0usize;
                    os.process(target, m, |_| {
                        let v = src[k.min(up - 1)];
                        k += 1;
                        v
                    });
                }
                start += CHUNK;
            }
            // the down path's ripple may pass the ceiling by a hair: the final clip (and the dither at the base rate)
            let ceiling = 10.0f64.powf(ceiling_db(p[param::CEILING]) / 20.0);
            let bits = dither_bits(p[param::DITHER]);
            self.base.set_dither(bits, noise_shaping(p[param::SHAPING]));
            let audition = p[param::AUDITION] >= 0.5;
            for i in 0..n {
                let mut yl = left[i] as f64;
                let mut yr = right[i] as f64;
                if !audition && p[param::UNITY] < 0.5 {
                    yl = clamp(yl, -ceiling, ceiling);
                    yr = clamp(yr, -ceiling, ceiling);
                }
                if bits > 0 {
                    yl = self.base.dither(yl, 0);
                    yr = self.base.dither(yr, 1);
                }
                left[i] = yl as f32;
                right[i] = yr as f32;
            }
        }
        if let Some(lf) = level_from {
            // the output level after the limiter, then the dither
            let level = if lf[param::UNITY] >= 0.5 { 1.0 } else { 10.0f64.powf(ceiling_db(lf[param::CEILING]) / 20.0) };
            let bits = dither_bits(lf[param::DITHER]);
            self.base.set_dither(bits, noise_shaping(lf[param::SHAPING]));
            for i in 0..n {
                let mut yl = left[i] as f64 * level;
                let mut yr = right[i] as f64 * level;
                if bits > 0 {
                    yl = self.base.dither(yl, 0);
                    yr = self.base.dither(yr, 1);
                }
                left[i] = yl as f32;
                right[i] = yr as f32;
            }
        }
        self.has_sc = false; // a side chain is given again before every block that has one

        if !self.meters_shown {
            let gr = (-20.0 * min_gain.max(1e-9).log10() / 30.0).clamp(0.0, 1.0) as f32;
            self.meters[0] = gr;
            self.meters[2] = in_peak.min(1.0);
            return;
        }
        self.loud.process(left, right, n);
        let tp_meter = p[param::PEAK_METER] >= 0.5;
        let block_tp = self.loud.take_block_true_peak();
        let block_sp = self.loud.take_block_sample_peak();
        let out_peak = if tp_meter { block_tp } else { block_sp } as f32;
        let gr = (-20.0 * min_gain.max(1e-9).log10() / 30.0).clamp(0.0, 1.0) as f32;
        self.meters[0] = gr;
        self.meters[2] = in_peak.min(1.0);
        self.meters[3] = out_peak.min(2.0);
        self.meters[1] = self.loud.momentary() as f32;
        self.meters[4] = self.loud.short_term_loudness() as f32;
        self.meters[5] = self.loud.integrated_loudness() as f32;
        self.meters[6] = self.loud.loudness_range() as f32;
        self.meters[7] = if tp_meter { self.loud.true_peak_db() } else { self.loud.sample_peak_db() } as f32;
    }

    /// True peak on: the core (at the base or the oversampled rate, without Unity gain and dither),
    /// the true-peak guard at the base rate, then Unity gain and the dither. Audition plays what the
    /// core and the guard remove together.
    fn run_guarded(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, factor: i32, external: bool) -> f64 {
        let gain = 10.0f64.powf(gain_db(p[0]) / 20.0);
        let ceiling = 10.0f64.powf(ceiling_db(p[1]) / 20.0);
        let audition = p[param::AUDITION] >= 0.5;
        let unity = p[param::UNITY] >= 0.5;
        let bits = dither_bits(p[param::DITHER]);
        let mut core_gain = 1.0f64;
        let mut guard_gain = 1.0f64;
        let mut start = 0;
        while start < n {
            let m = CHUNK.min(n - start);
            let (l, r) = (&mut left[start..start + m], &mut right[start..start + m]);
            if factor == 1 {
                let (scl, scr): (Option<&[f32]>, Option<&[f32]>) =
                    if external { (Some(&self.sc_l[start..]), Some(&self.sc_r[start..])) } else { (None, None) };
                let g = self.base.run(l, r, m, p, scl, scr, false, true, Some(&mut self.keep_l[..m]), Some(&mut self.keep_r[..m]));
                core_gain = core_gain.min(g);
            } else {
                let core_index = if factor == 2 { 0 } else if factor == 4 { 1 } else { 2 };
                let up = m * factor as usize;
                for c in 0..2 {
                    let src: &[f32] = if c == 0 { l } else { r };
                    self.copy[..m].copy_from_slice(src);
                    let (side, dst) = if c == 0 { (&mut self.os_side[0], &mut self.up_l) } else { (&mut self.os_side[1], &mut self.up_r) };
                    let mut k = 0usize;
                    side.process(&mut self.copy[..m], m, |v| {
                        dst[k.min(up - 1)] = v;
                        k += 1;
                        0.0
                    });
                    if external {
                        let src: &[f32] = if c == 0 { &self.sc_l[start..start + m] } else { &self.sc_r[start..start + m] };
                        self.copy[..m].copy_from_slice(src);
                        let (sc, sdst) = if c == 0 { (&mut self.os_sc[0], &mut self.up_sc_l) } else { (&mut self.os_sc[1], &mut self.up_sc_r) };
                        let mut j = 0usize;
                        sc.process(&mut self.copy[..m], m, |v| {
                            sdst[j.min(up - 1)] = v;
                            j += 1;
                            0.0
                        });
                    }
                }
                let (uscl, uscr): (Option<&[f32]>, Option<&[f32]>) =
                    if external { (Some(&self.up_sc_l), Some(&self.up_sc_r)) } else { (None, None) };
                let g = self.over[core_index].run(
                    &mut self.up_l,
                    &mut self.up_r,
                    up,
                    p,
                    uscl,
                    uscr,
                    false,
                    true,
                    Some(&mut self.up_keep_l),
                    Some(&mut self.up_keep_r),
                );
                core_gain = core_gain.min(g);
                for c in 0..2 {
                    let src: &[f32] = if c == 0 { &self.up_l } else { &self.up_r };
                    let target: &mut [f32] = if c == 0 { l } else { r };
                    let (os, mut target) = if c == 0 { (&mut self.os[0], target) } else { (&mut self.os[1], target) };
                    let mut k = 0usize;
                    os.process(&mut target[..m], m, |_| {
                        let v = src[k.min(up - 1)];
                        k += 1;
                        v
                    });
                    if audition {
                        let ksrc: &[f32] = if c == 0 { &self.up_keep_l } else { &self.up_keep_r };
                        let ktarget: &mut [f32] = if c == 0 { &mut self.keep_l[..m] } else { &mut self.keep_r[..m] };
                        let (osk, mut ktarget) = if c == 0 { (&mut self.os_keep[0], ktarget) } else { (&mut self.os_keep[1], ktarget) };
                        let mut j = 0usize;
                        osk.process(&mut ktarget[..m], m, |_| {
                            let v = ksrc[j.min(up - 1)];
                            j += 1;
                            v
                        });
                    }
                }
            }
            // (with Audition on, l / r hold what the core removed and keepL / keepR the limited signal)
            let gg = if audition {
                self.guard.run(&mut self.keep_l[..m], &mut self.keep_r[..m], m, ceiling, Some(l), Some(r))
            } else {
                self.guard.run(l, r, m, ceiling, None, None)
            };
            guard_gain = guard_gain.min(gg);
            if unity || bits > 0 {
                self.base.set_dither(bits, noise_shaping(p[param::SHAPING]));
                for i in 0..m {
                    let mut yl = l[i] as f64;
                    let mut yr = r[i] as f64;
                    if unity {
                        yl /= gain;
                        yr /= gain;
                    }
                    if bits > 0 {
                        yl = self.base.dither(yl, 0);
                        yr = self.base.dither(yr, 1);
                    }
                    l[i] = yl as f32;
                    r[i] = yr as f32;
                }
            }
            start += CHUNK;
        }
        core_gain * guard_gain
    }
}

impl Effect for ApexLimiterEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.prepare_impl(sample_rate);
    }
    fn reset(&mut self) {
        self.reset_impl();
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
        ApexLimiterEffect::process(self, left, right, n, params, bpm);
    }
    fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        ApexLimiterEffect::set_sidechain(self, left, right);
    }
    fn control_output(&self, output: usize) -> f32 {
        self.control_output(output)
    }
    fn set_meters_shown(&mut self, shown: bool) {
        self.set_meters_shown(shown);
    }
    fn latency_samples(&self) -> i32 {
        self.latency_samples()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// The effect's parameter list for the UI.
pub fn info() -> crate::effects::EffectInfo {
    use crate::effects::{EffectInfo, EffectParamInfo};
    let p = |name: &'static str, default_value: f32| EffectParamInfo { name, default_value };
    EffectInfo {
        name: "Apex Limiter",
        params: vec![
            p("Gain", 0.0),
            p("Ceiling", 1.0 - 0.1 / 30.0),
            p("Lookahead", 0.2),
            p("Release", release_value(150.0)),
            p("Style", 0.0),
            p("True Peak", 1.0),
            p("Link", 1.0),
            // round 128
            p("Attack", 0.0),
            p("Link release", 0.0),
            p("Dither", 0.0),
            p("Noise shaping", 2.0 / 3.0),
            p("Unity gain", 0.0),
            p("Audition", 0.0),
            p("DC filter", 0.0),
            p("Meter scale", 0.4),
            // round 135
            p("Oversampling", 0.0),
            p("Peak meter", 1.0),
            p("Display", 0.0),
            p("Loudness reset", 0.0),
            p("Side chain", 0.0),
            p("Loudness meter", 0.0),
            p("Loudness target", 0.6),
            // round 190ar: off (0 dB) and 9 ms
            p("Level threshold", 0.0),
            p("Level attack", 0.6514),
        ],
    }
}

pub fn param_text(p: usize, v: f32) -> String {
    use param::*;
    match p {
        GAIN => format!("+{:.1} dB", gain_db(v)),
        CEILING => format!("{:.1} dB", ceiling_db(v)),
        LOOKAHEAD => format!("{:.2} ms", lookahead_ms(v)),
        RELEASE => {
            // (1 s at the top, never "1000 ms")
            if release_ms(v) >= 999.5 {
                format!("{:.2} s", release_ms(v) / 1000.0)
            } else if release_ms(v) < 100.0 {
                format!("{:.1} ms", release_ms(v))
            } else {
                format!("{:.0} ms", release_ms(v))
            }
        }
        STYLE => style_name(style(v)).to_string(),
        TRUE_PEAK | UNITY | AUDITION | DC_FILTER | SIDECHAIN | LOUDNESS_SHOWN => if v >= 0.5 { "On" } else { "Off" }.to_string(),
        OVERSAMPLING => {
            if oversampling_factor(v) == 1 { "Off".to_string() } else { format!("{}x", oversampling_factor(v)) }
        }
        PEAK_METER => if v >= 0.5 { "True peak" } else { "Sample peak" }.to_string(),
        DISPLAY_MODE => ["Fast", "Slow", "Slow down", "Infinite", "Off"][display_mode(v) as usize].to_string(),
        LOUDNESS_RESET => "Reset".to_string(),
        LOUDNESS_TARGET => format!("{:.0} LUFS", loudness_target(v)),
        LEVEL_THRESHOLD => {
            if level_threshold_db(v) > -0.05 {
                "Off".to_string()
            } else {
                format!("{:.1} dB", level_threshold_db(v))
            }
        }
        LEVEL_ATTACK => {
            if level_attack_ms(v) < 10.0 {
                format!("{:.2} ms", level_attack_ms(v))
            } else {
                format!("{:.1} ms", level_attack_ms(v))
            }
        }
        ATTACK => {
            let ms = attack_ms(v);
            if ms < 0.05 {
                return "0 ms".to_string();
            }
            if ms < 10.0 {
                format!("{:.2} ms", ms)
            } else if ms < 1000.0 {
                format!("{:.0} ms", ms)
            } else {
                format!("{:.2} s", ms / 1000.0)
            }
        }
        DITHER => {
            if dither_bits(v) == 0 {
                "Off".to_string()
            } else {
                format!("{} bits", dither_bits(v))
            }
        }
        SHAPING => ["None", "Basic", "Optimized", "Weighted"][noise_shaping(v)].to_string(),
        METER_SCALE => ["-16 dB", "-32 dB", "-48 dB", "K-12", "K-14", "K-20"][meter_scale(v) as usize].to_string(),
        _ => format!("{:.0}%", v * 100.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> Vec<f32> {
        let mut p = vec![0.0f32; 192];
        p[param::CEILING] = 1.0 - 0.1 / 30.0; // -0.1 dB
        p[param::LOOKAHEAD] = 0.2;
        p[param::RELEASE] = release_value(150.0);
        p[param::TRUE_PEAK] = 1.0;
        p[param::LINK] = 1.0;
        p[param::LEVEL_ATTACK] = 0.6514;
        p
    }

    #[test]
    fn parameter_laws() {
        assert_eq!(gain_db(1.0), 30.0);
        assert_eq!(ceiling_db(0.0), -30.0);
        assert_eq!(ceiling_db(1.0), 0.0);
        assert_eq!(lookahead_ms(1.0), 5.0);
        assert_eq!(release_ms(0.0), 1.0);
        assert_eq!(release_ms(1.0), 1000.0);
        assert!((release_value(150.0) * 0.0).is_finite());
        assert!((release_ms(release_value(150.0)) - 150.0).abs() < 0.01);
        assert_eq!(style(0.0), Style::Clean);
        assert_eq!(style(1.0), Style::Safe);
        assert_eq!(style(2.0 / 3.0), Style::Loud); // round 128's 4-step positions -> 0, 2, 5, 7 of 8
        assert_eq!(style(1.0 / 3.0), Style::Punch);
        assert_eq!(style_name(style(0.0)), "Clean");
        assert_eq!(attack_ms(0.0), 0.0);
        assert_eq!(attack_ms(1.0), 10000.0);
        assert_eq!(level_threshold_db(1.0), -36.0);
        assert_eq!(level_threshold_db(0.0), 0.0);
        assert!((level_attack_ms(0.6514) - 9.0).abs() < 0.1);
        assert_eq!(dither_bits(0.0), 0);
        assert_eq!(dither_bits(2.0 / 5.0), 18);
        assert_eq!(noise_shaping(1.0), 3);
        assert_eq!(meter_scale(0.4), 2);
        assert_eq!(oversampling_factor(0.0), 1);
        assert_eq!(oversampling_factor(1.0 / 3.0), 2);
        assert_eq!(oversampling_factor(1.0), 8);
        assert_eq!(display_mode(1.0), 4);
        assert_eq!(loudness_target(0.6), -14.0);
    }

    #[test]
    fn sliding_min_is_a_running_minimum() {
        let mut m = SlidingMin::default();
        m.set_capacity(8);
        m.set_length(3);
        let xs = [5.0, 3.0, 4.0, 1.0, 2.0, 6.0, 0.5, 0.7];
        let mut got = Vec::new();
        for &x in &xs {
            got.push(m.push(x));
        }
        // window of 3 ending at i
        let want = [5.0, 3.0, 3.0, 1.0, 1.0, 1.0, 0.5, 0.5];
        assert_eq!(got, want);
    }

    #[test]
    fn sliding_min_ignores_old_entries() {
        let mut m = SlidingMin::default();
        m.set_capacity(4);
        m.set_length(2);
        assert_eq!(m.push(1.0), 1.0);
        assert_eq!(m.push(2.0), 1.0);
        assert_eq!(m.push(3.0), 2.0); // 1.0 has left the window
        assert_eq!(m.push(0.0), 0.0);
    }

    #[test]
    fn latency_constants() {
        // 48 kHz: max look-ahead 240 + interp delay 4 = 244; the guard adds 85
        assert_eq!(latency_at(48000.0, false), 244);
        assert_eq!(guard_latency(48000.0), 85);
        assert_eq!(latency_at(48000.0, true), 244 + 85);
        assert_eq!(latency_at(44100.0, false), 225);
        assert_eq!(guard_latency(96000.0), 97);
    }

    #[test]
    fn core_passes_a_quiet_signal_without_changing_it() {
        let mut core = Core::new();
        core.prepare(48000.0, 0);
        let p = params();
        let n = 1000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.01 * ((i as f32) * 0.1).sin()).collect();
        let (mut il, mut ir) = (l.clone(), l.clone());
        let min_gain = core.run(&mut il, &mut ir, n, &p, None, None, true, false, None, None);
        assert_eq!(min_gain, 1.0);
        let lat = core.latency() as usize;
        for i in 0..n - lat {
            assert_eq!(il[i + lat], l[i], "sample {i}");
            assert_eq!(ir[i + lat], l[i]);
        }
    }

    #[test]
    fn core_limits_a_loud_signal_to_the_ceiling() {
        let mut core = Core::new();
        core.prepare(48000.0, 0);
        let p = params();
        let ceiling = 10.0f64.powf(ceiling_db(p[param::CEILING]) / 20.0);
        let n = 20000;
        let mut l: Vec<f32> = (0..n).map(|i| 2.0 * ((i as f32) * 0.09).sin()).collect();
        let mut r = l.clone();
        let min_gain = core.run(&mut l, &mut r, n, &p, None, None, true, false, None, None);
        assert!(min_gain < 0.6, "it limits: {min_gain}");
        for i in 1000..n {
            assert!(l[i].abs() as f64 <= ceiling + 1e-6, "sample {i} = {}", l[i]);
            assert!(r[i].abs() as f64 <= ceiling + 1e-6);
        }
    }

    #[test]
    fn guard_holds_the_ceiling_on_true_peaks() {
        let mut g = Guard::new();
        g.prepare(48000.0);
        assert_eq!(g.latency(), 85);
        let ceiling = 0.9;
        let n = 8000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.95 * ((i as f32) * 0.35).sin()).collect();
        let mut r = l.clone();
        let min_gain = g.run(&mut l, &mut r, n, ceiling, None, None);
        assert!(min_gain < 1.0, "the guard acts: {min_gain}");
        // the output samples stay at or under the ceiling
        for i in 0..n {
            assert!(l[i].abs() as f64 <= ceiling + 1e-6, "sample {i} = {}", l[i]);
        }
    }

    #[test]
    fn guard_removed_signal_is_reported() {
        let mut g = Guard::new();
        g.prepare(48000.0);
        let ceiling = 0.8;
        let n = 4000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.9 * ((i as f32) * 0.3).sin()).collect();
        let mut r = l.clone();
        let mut out = l.clone();
        let mut rem_l = vec![0.0f32; n];
        let mut rem_r = vec![0.0f32; n];
        g.run(&mut out, &mut r, n, ceiling, Some(&mut rem_l), Some(&mut rem_r));
        assert!(out.iter().all(|v| v.abs() as f64 <= ceiling + 1e-6));
        assert!(rem_l.iter().all(|v| v.is_finite()) && rem_r.iter().all(|v| v.is_finite()));
        // where the guard takes something off, the removed signal carries it
        let removed: f32 = rem_l[100..].iter().map(|v| v.abs()).sum();
        assert!(removed > 0.1, "removed = {removed}");
    }

    #[test]
    fn dither_stays_on_the_grid() {
        let mut core = Core::new();
        core.prepare(48000.0, 0);
        core.bits = 16;
        core.shaping = 2;
        let scale = 2.0f64.powi(15);
        for i in 0..500 {
            let x = 0.3 * ((i as f64) * 0.05).sin();
            let q = core.dither(x, 0);
            assert!((q * scale - (q * scale).round()).abs() < 1e-9, "not on the grid: {q}");
            assert!(q.abs() < 1.5);
        }
        // the noise generator is deterministic
        let mut a = Core::new();
        a.prepare(48000.0, 0);
        a.bits = 16;
        let mut b = Core::new();
        b.prepare(48000.0, 0);
        b.bits = 16;
        for i in 0..50 {
            let x = i as f64 * 0.01;
            assert_eq!(a.dither(x, 0), b.dither(x, 0));
        }
    }
}

#[cfg(test)]
mod effect_tests {
    use super::*;

    fn params() -> EffectParams {
        let mut p = [0.0f32; 192];
        p[param::CEILING] = 1.0 - 0.1 / 30.0;
        p[param::TRUE_PEAK] = 1.0;
        p[param::LINK] = 1.0;
        p[param::PEAK_METER] = 1.0;
        p
    }

    #[test]
    fn latency_matches_the_base_path() {
        let e = ApexLimiterEffect::new();
        assert_eq!(e.latency_samples(), latency_at(48000.0, true));
        assert_eq!(e.latency_samples(), latency_for(48000.0, 1, true, Oversampler::latency()));
    }

    #[test]
    fn process_limits_and_meters_move() {
        let mut e = ApexLimiterEffect::new();
        let p = params();
        let n = 4000;
        let mut l: Vec<f32> = (0..n).map(|i| 1.2 * ((i as f32) * 0.08).sin()).collect();
        let mut r = l.clone();
        e.process(&mut l, &mut r, n, &p, 120.0);
        assert!(l.iter().all(|v| v.is_finite()));
        let ceiling = 10.0f64.powf(ceiling_db(p[param::CEILING]) / 20.0) as f32;
        assert!(l.iter().all(|v| v.abs() <= ceiling + 1e-5), "peak {}", l.iter().cloned().fold(0.0f32, |a, b| a.max(b.abs())));
        let gr = e.control_output(0);
        assert!(gr > 0.0 && gr <= 1.0, "gr = {gr}");
        assert!(e.control_output(2) > 0.0);
    }

    #[test]
    fn quiet_signal_is_not_limited_and_passes_delayed() {
        let mut e = ApexLimiterEffect::new();
        let p = params();
        let n = 2000;
        let input: Vec<f32> = (0..n).map(|i| 0.01 * ((i as f32) * 0.05).sin()).collect();
        let mut l = input.clone();
        let mut r = input.clone();
        e.process(&mut l, &mut r, n, &p, 120.0);
        let lat = e.latency_samples() as usize;
        for i in 0..n - lat {
            assert!((l[i + lat] - input[i]).abs() < 1e-6, "i={i} {} {}", l[i + lat], input[i]);
        }
    }

    #[test]
    fn oversampled_paths_run() {
        let mut e = ApexLimiterEffect::new();
        let mut p = params();
        let n = 3000;
        for os in [1.0f32 / 3.0, 2.0 / 3.0, 1.0] {
            p[param::OVERSAMPLING] = os;
            let mut l: Vec<f32> = (0..n).map(|i| 1.5 * ((i as f32) * 0.05).sin()).collect();
            let mut r = l.clone();
            e.process(&mut l, &mut r, n, &p, 120.0);
            assert!(l.iter().all(|v| v.is_finite()), "os = {os}");
        }
    }

    #[test]
    fn oversampled_latency_includes_the_oversampler() {
        let mut e = ApexLimiterEffect::new();
        let mut p = params();
        p[param::OVERSAMPLING] = 1.0;
        e.process(&mut [0.0f32; 8], &mut [0.0f32; 8], 8, &p, 120.0);
        assert_eq!(e.latency_samples(), latency_for(48000.0, 8, true, Oversampler::latency()));
    }

    #[test]
    fn unity_gain_and_audition_run() {
        let mut e = ApexLimiterEffect::new();
        for (unity, audition) in [(1.0f32, 0.0f32), (0.0, 1.0), (1.0, 1.0)] {
            let mut p = params();
            p[param::UNITY] = unity;
            p[param::AUDITION] = audition;
            let n = 2000;
            let mut l: Vec<f32> = (0..n).map(|i| 1.1 * ((i as f32) * 0.06).sin()).collect();
            let mut r = l.clone();
            e.process(&mut l, &mut r, n, &p, 120.0);
            assert!(l.iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn sidechain_path_runs() {
        let mut e = ApexLimiterEffect::new();
        let mut p = params();
        p[param::SIDECHAIN] = 1.0;
        let n = 1000;
        let sc: Vec<f32> = (0..n).map(|i| 0.5 * ((i as f32) * 0.02).sin()).collect();
        e.set_sidechain(Some(&sc), Some(&sc));
        let mut l: Vec<f32> = (0..n).map(|i| 0.3 * ((i as f32) * 0.03).sin()).collect();
        let mut r = l.clone();
        e.process(&mut l, &mut r, n, &p, 120.0);
        assert!(l.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn dithering_runs_on_the_base_path() {
        let mut e = ApexLimiterEffect::new();
        let mut p = params();
        p[param::DITHER] = 1.0; // 24 bits
        p[param::SHAPING] = 1.0;
        let n = 1000;
        let mut l: Vec<f32> = (0..n).map(|i| 0.2 * ((i as f32) * 0.09).sin()).collect();
        let mut r = l.clone();
        e.process(&mut l, &mut r, n, &p, 120.0);
        assert!(l.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn parameter_text_and_info() {
        let i = info();
        assert_eq!(i.name, "Apex Limiter");
        assert_eq!(i.params.len(), PARAM_COUNT);
        assert_eq!(param_text(param::STYLE, 0.0), "Clean");
        assert_eq!(param_text(param::TRUE_PEAK, 1.0), "On");
        assert_eq!(param_text(param::TRUE_PEAK, 0.0), "Off");
        assert_eq!(param_text(param::OVERSAMPLING, 0.0), "Off");
        assert_eq!(param_text(param::OVERSAMPLING, 1.0), "8x");
        assert_eq!(param_text(param::PEAK_METER, 0.0), "Sample peak");
        assert_eq!(param_text(param::DISPLAY_MODE, 1.0), "Off");
        assert_eq!(param_text(param::LOUDNESS_RESET, 0.0), "Reset");
        assert_eq!(param_text(param::LOUDNESS_TARGET, 0.6), "-14 LUFS");
        assert_eq!(param_text(param::LEVEL_THRESHOLD, 0.0), "Off");
        assert_eq!(param_text(param::DITHER, 0.0), "Off");
        assert_eq!(param_text(param::SHAPING, 1.0), "Weighted");
        assert_eq!(param_text(param::METER_SCALE, 0.4), "-48 dB");
        assert_eq!(param_text(param::ATTACK, 0.0), "0 ms");
        assert_eq!(param_text(param::LINK, 0.5), "50%");
    }
}
