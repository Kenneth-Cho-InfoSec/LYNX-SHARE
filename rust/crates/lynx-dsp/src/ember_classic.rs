//! Port of `src/core/EmberClassic.{h,cpp}` - Ember Saturator's "Classic" voicing.
//!
//! A pre-emphasised, oversampled asymmetric soft clipper with a signal-dependent bias, a
//! de-emphasis and a DC blocker, between the original's measured control laws. The measured
//! tables (High cut FIR grid, dry-path levels) live in `ember_classic_tables.rs`, generated
//! from `EmberClassicTables.inc`.

use crate::biquad::Biquad;
use crate::half_band_block::Stage;

include!("ember_classic_tables.rs");

const PI: f64 = 3.141592653589793;
const OS_FACTOR: usize = 4;
const CUT_HALF: usize = 15;
const OS_TAPS: [usize; 2] = [59, 19]; // N = 4k + 3: the centre index (N - 1) / 2 is odd
const OS_BETA: [f64; 2] = [9.0, 8.5];
pub const STYLE_FIR_TAPS: usize = 16;
pub const STYLE_COUNT: usize = 5;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 1..50 {
        let r = x / (2.0 * k as f64);
        term *= r * r;
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

fn db_to_gain(db: f64) -> f64 {
    10.0f64.powf(db / 20.0)
}

/// one style's fitted constants
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyleModel {
    pub gain0_db: f64,
    pub gain_per_unit_db: f64,
    pub punish_db: f64,
    pub out_db: f64,
    /// pre-emphasis (undone after the curve): a low shelf and a high shelf (first order)
    pub pre_low_hz: f64,
    pub pre_low_db: f64,
    pub pre_high_hz: f64,
    pub pre_high_db: f64,
    /// curve: s(v) = v / (1 + |v/c|^p)^(1/p) with its own c, p on each side; y = s(v + b) - s(b)
    pub c_pos: f64,
    pub p_pos: f64,
    pub c_neg: f64,
    pub p_neg: f64,
    pub bias: f64,
    pub bias_dyn: f64,
    pub env_attack_ms: f64,
    pub env_release_ms: f64,
    pub dc_hz: f64,
    pub fir: [f64; STYLE_FIR_TAPS],
    pub punish_law_db: f64,
    pub punish_law_per_unit_db: f64,
    pub servo: f64,
    pub servo_leak_ms: f64,
}

impl StyleModel {
    const fn base() -> Self {
        Self {
            gain0_db: -2.0,
            gain_per_unit_db: 3.3,
            punish_db: 9.7,
            out_db: 0.0,
            pre_low_hz: 200.0,
            pre_low_db: 0.0,
            pre_high_hz: 3000.0,
            pre_high_db: 0.0,
            c_pos: 1.0,
            p_pos: 2.0,
            c_neg: 1.0,
            p_neg: 2.0,
            bias: 0.0,
            bias_dyn: 0.0,
            env_attack_ms: 5.0,
            env_release_ms: 50.0,
            dc_hz: 13.0,
            fir: {
                let mut f = [0.0; STYLE_FIR_TAPS];
                f[0] = 1.0;
                f
            },
            punish_law_db: 14.0,
            punish_law_per_unit_db: 0.4,
            servo: 0.0,
            servo_leak_ms: 3000.0,
        }
    }
}

const STYLE_TABLE: [StyleModel; STYLE_COUNT] = [
    StyleModel {
        gain0_db: -0.255358, gain_per_unit_db: 3.28943, punish_db: 9.75, out_db: -1.14311,
        pre_low_hz: 424.977, pre_low_db: -0.326658, pre_high_hz: 1090.62, pre_high_db: -0.367324,
        c_pos: 0.539481, p_pos: 1.51943, c_neg: 1.53834, p_neg: 2.58446, bias: -0.356477, bias_dyn: -1.10167,
        env_attack_ms: 69.6495, env_release_ms: 124.432, dc_hz: 16.5416,
        fir: [-0.050348522, 0.45404479, 0.79960583, -0.25489203, 0.00071080674, 0.13172658, -0.18265066, 0.1758486,
              -0.13859833, 0.089003814, -0.046502489, 0.012880354, 0.0057738622, -0.013574345, 0.012208355, -0.0082160702],
        punish_law_db: 13.830, punish_law_per_unit_db: 0.4057, ..StyleModel::base()
    },
    StyleModel {
        gain0_db: -1.75235, gain_per_unit_db: 3.28943, punish_db: 9.75, out_db: 1.11786,
        pre_low_hz: 1115.83, pre_low_db: 0.0747911, pre_high_hz: 9922.27, pre_high_db: 2.51661,
        c_pos: 0.451642, p_pos: 7.54995, c_neg: 0.882348, p_neg: 7.96975, bias: -0.172261, bias_dyn: -1.54865,
        env_attack_ms: 64.4605, env_release_ms: 53.2492, dc_hz: 8.13625,
        fir: [-0.10601218, 0.88559837, 0.52104064, -0.59799496, 0.51338433, -0.44356996, 0.3946877, -0.32920235,
              0.27590921, -0.21574306, 0.16618424, -0.11710939, 0.082003896, -0.04956957, 0.029232918, -0.011986428],
        punish_law_db: 14.012, punish_law_per_unit_db: 0.4787, ..StyleModel::base()
    },
    StyleModel {
        gain0_db: -0.350645, gain_per_unit_db: 3.28943, punish_db: 9.75, out_db: -1.63499,
        pre_low_hz: 632.752, pre_low_db: 1.62653, pre_high_hz: 1283.86, pre_high_db: 0.729425,
        c_pos: 0.742618, p_pos: 5.08067, c_neg: 1.10494, p_neg: 5.74673, bias: -0.154669, bias_dyn: -1.96319,
        env_attack_ms: 28.2141, env_release_ms: 36.5461, dc_hz: 13.2041,
        fir: [-0.057462716, 0.51475856, 0.59565603, -0.1951887, 0.20100539, -0.16211082, 0.1583298, -0.12293189,
              0.11337933, -0.08247574, 0.070085289, -0.045254, 0.03620832, -0.01890969, 0.013629928, -0.0037943876],
        punish_law_db: 14.139, punish_law_per_unit_db: 0.1029, ..StyleModel::base()
    },
    StyleModel {
        gain0_db: -0.0156997, gain_per_unit_db: 3.28943, punish_db: 9.75, out_db: -0.875387,
        pre_low_hz: 42.6041, pre_low_db: -2.6432, pre_high_hz: 5406.14, pre_high_db: 2.39267,
        c_pos: 0.237349, p_pos: 2.3023, c_neg: 1.07218, p_neg: 4.50339, bias: -0.380718, bias_dyn: -2.98134,
        env_attack_ms: 127.063, env_release_ms: 102.321, dc_hz: 25.3318,
        fir: [-0.095832879, 0.81800219, 0.58278911, -0.55857331, 0.43114637, -0.35812354, 0.31761663, -0.26122303,
              0.22193496, -0.17084589, 0.13440571, -0.092138368, 0.067173398, -0.038256847, 0.024569006, -0.0080880511],
        punish_law_db: 14.017, punish_law_per_unit_db: 0.5118, ..StyleModel::base()
    },
    StyleModel {
        gain0_db: 0.703021, gain_per_unit_db: 3.28943, punish_db: 9.75, out_db: -0.757538,
        pre_low_hz: 174.47, pre_low_db: 4.1792, pre_high_hz: 1155.66, pre_high_db: 1.21455,
        c_pos: 0.203818, p_pos: 3.41136, c_neg: 1.40577, p_neg: 2.1345, bias: -0.476152, bias_dyn: -2.62538,
        env_attack_ms: 94.3472, env_release_ms: 69.8909, dc_hz: 39.9236,
        fir: [-0.07587156, 0.67775215, 0.59516886, -0.39260415, 0.32049256, -0.26406084, 0.24365413, -0.19383356,
              0.17184911, -0.12649202, 0.10493743, -0.067138583, 0.053183781, -0.026498863, 0.020158807, -0.0039552972],
        punish_law_db: 13.924, punish_law_per_unit_db: 0.7414, ..StyleModel::base()
    },
];

fn punish_model_a() -> StyleModel {
    let mut m = STYLE_TABLE[0];
    m.punish_law_db = 13.7233;
    m.punish_law_per_unit_db = 0.346217;
    m.out_db = -0.888831;
    m.c_pos = 0.471376;
    m.p_pos = 2.69529;
    m.c_neg = 1.11787;
    m.p_neg = 6.67158;
    m.bias = -0.166177;
    m.bias_dyn = -0.249233;
    m.env_attack_ms = 130.526;
    m.env_release_ms = 40.9654;
    m
}

#[derive(Clone, Copy)]
struct HotModel {
    out_db: f64,
    c_pos: f64,
    p_pos: f64,
    c_neg: f64,
    p_neg: f64,
    bias: f64,
    bias_dyn: f64,
    env_attack_ms: f64,
    env_release_ms: f64,
    pre_low_db: f64,
    pre_high_db: f64,
    servo: f64,
}

const SERVO_MAX: f64 = 256.0;
const HOT_FROM_DRIVE: f64 = 5.0;

const HOT_TABLE: [HotModel; STYLE_COUNT] = [
    HotModel { out_db: -1.1431, c_pos: 0.3616, p_pos: 3.6867, c_neg: 1.5383, p_neg: 2.2379, bias: -0.3772, bias_dyn: -1.0326, env_attack_ms: 69.650, env_release_ms: 124.432, pre_low_db: 0.257, pre_high_db: 0.721, servo: 0.0 },
    HotModel { out_db: 1.1179, c_pos: 0.0686, p_pos: 1.5908, c_neg: 0.3965, p_neg: 1.9849, bias: -0.1363, bias_dyn: -2.1967, env_attack_ms: 55.816, env_release_ms: 53.249, pre_low_db: -1.180, pre_high_db: 7.560, servo: 0.0 },
    HotModel { out_db: -1.6350, c_pos: 0.7426, p_pos: 1.2038, c_neg: 1.1049, p_neg: 1.7309, bias: -0.0687, bias_dyn: -1.1247, env_attack_ms: 21.276, env_release_ms: 36.546, pre_low_db: 0.827, pre_high_db: 0.557, servo: 0.0 },
    HotModel { out_db: -0.8754, c_pos: 0.1859, p_pos: 0.8000, c_neg: 0.8300, p_neg: 3.0187, bias: -0.2836, bias_dyn: -7.3109, env_attack_ms: 76.981, env_release_ms: 6.906, pre_low_db: -2.220, pre_high_db: 0.793, servo: 0.0 },
    HotModel { out_db: -0.7575, c_pos: 0.0500, p_pos: 0.9239, c_neg: 0.9423, p_neg: 3.1843, bias: -0.4272, bias_dyn: -1.6654, env_attack_ms: 77.567, env_release_ms: 69.891, pre_low_db: 0.223, pre_high_db: 2.667, servo: 0.0 },
];

const HOT_PUNISH_TABLE: [HotModel; STYLE_COUNT] = [
    HotModel { out_db: -0.8888, c_pos: 0.4714, p_pos: 1.9697, c_neg: 1.1179, p_neg: 2.0146, bias: -0.1238, bias_dyn: -0.1292, env_attack_ms: 130.526, env_release_ms: 40.965, pre_low_db: -0.327, pre_high_db: -0.079, servo: 0.0 },
    HotModel { out_db: 1.1179, c_pos: 0.0500, p_pos: 7.5499, c_neg: 0.2492, p_neg: 11.8895, bias: -0.0689, bias_dyn: -2.9887, env_attack_ms: 64.460, env_release_ms: 53.249, pre_low_db: 1.163, pre_high_db: 0.444, servo: 0.0 },
    HotModel { out_db: -1.6350, c_pos: 0.4480, p_pos: 3.9332, c_neg: 0.9944, p_neg: 1.7588, bias: -0.1014, bias_dyn: -1.4262, env_attack_ms: 22.194, env_release_ms: 36.546, pre_low_db: 1.730, pre_high_db: 1.382, servo: 0.0 },
    HotModel { out_db: -0.8754, c_pos: 0.2302, p_pos: 0.9660, c_neg: 0.6969, p_neg: 1.9523, bias: -0.2115, bias_dyn: -6.8423, env_attack_ms: 127.063, env_release_ms: 102.321, pre_low_db: -1.284, pre_high_db: 2.496, servo: 0.0 },
    HotModel { out_db: -0.7575, c_pos: 0.0636, p_pos: 3.4114, c_neg: 1.2090, p_neg: 2.9207, bias: -0.2295, bias_dyn: -5.1214, env_attack_ms: 94.347, env_release_ms: 69.891, pre_low_db: 0.179, pre_high_db: 2.199, servo: 0.0 },
];

const HOT_TABLE_190: [HotModel; STYLE_COUNT] = [
    HotModel { out_db: -1.1431, c_pos: 0.3616, p_pos: 3.6867, c_neg: 1.5383, p_neg: 2.2379, bias: -0.3772, bias_dyn: -1.0326, env_attack_ms: 69.650, env_release_ms: 124.432, pre_low_db: 0.257, pre_high_db: 0.721, servo: 0.00000 },
    HotModel { out_db: 1.1179, c_pos: 0.0686, p_pos: 1.5908, c_neg: 0.3965, p_neg: 1.9849, bias: -0.1363, bias_dyn: -2.1967, env_attack_ms: 55.816, env_release_ms: 53.249, pre_low_db: -1.180, pre_high_db: 7.560, servo: 0.00000 },
    HotModel { out_db: -1.6350, c_pos: 0.7426, p_pos: 1.2038, c_neg: 1.1049, p_neg: 1.7309, bias: -0.0687, bias_dyn: -1.1247, env_attack_ms: 21.276, env_release_ms: 36.546, pre_low_db: 0.827, pre_high_db: 0.557, servo: 0.00000 },
    HotModel { out_db: -0.8754, c_pos: 0.3321, p_pos: 1.0334, c_neg: 0.5689, p_neg: 1.0842, bias: 0.0600, bias_dyn: -20.6108, env_attack_ms: 381.289, env_release_ms: 1.394, pre_low_db: -2.156, pre_high_db: 2.393, servo: 0.23599 },
    HotModel { out_db: -0.7575, c_pos: 0.3574, p_pos: 1.4231, c_neg: 0.9564, p_neg: 1.3208, bias: 0.0600, bias_dyn: -12.7504, env_attack_ms: 233.958, env_release_ms: 1.763, pre_low_db: 0.223, pre_high_db: 0.779, servo: 0.66766 },
];

const HOT_PUNISH_TABLE_190: [HotModel; STYLE_COUNT] = [
    HotModel { out_db: -0.8888, c_pos: 0.4714, p_pos: 1.9697, c_neg: 1.1179, p_neg: 2.0146, bias: -0.1238, bias_dyn: -0.1292, env_attack_ms: 130.526, env_release_ms: 40.965, pre_low_db: -0.327, pre_high_db: -0.079, servo: 0.00000 },
    HotModel { out_db: 1.1179, c_pos: 0.0500, p_pos: 7.5499, c_neg: 0.2492, p_neg: 11.8895, bias: -0.0689, bias_dyn: -2.9887, env_attack_ms: 64.460, env_release_ms: 53.249, pre_low_db: 1.163, pre_high_db: 0.444, servo: 0.00000 },
    HotModel { out_db: -1.6350, c_pos: 0.4480, p_pos: 3.9332, c_neg: 0.9944, p_neg: 1.7588, bias: -0.1014, bias_dyn: -1.4262, env_attack_ms: 22.194, env_release_ms: 36.546, pre_low_db: 1.730, pre_high_db: 1.382, servo: 0.00000 },
    HotModel { out_db: -0.8754, c_pos: 0.2302, p_pos: 0.9660, c_neg: 0.6969, p_neg: 1.9523, bias: -0.2115, bias_dyn: -6.8423, env_attack_ms: 127.063, env_release_ms: 102.321, pre_low_db: -1.284, pre_high_db: 2.496, servo: 0.00000 },
    HotModel { out_db: -0.7575, c_pos: 0.5520, p_pos: 6.8267, c_neg: 0.6636, p_neg: 4.7504, bias: 0.0816, bias_dyn: -6.6904, env_attack_ms: 73.932, env_release_ms: 1.763, pre_low_db: -0.577, pre_high_db: 1.579, servo: 0.29524 },
];

fn hot_blend(b: &StyleModel, h: &HotModel, drive: f64) -> StyleModel {
    let w = ((drive - HOT_FROM_DRIVE) / (10.0 - HOT_FROM_DRIVE)).clamp(0.0, 1.0);
    if w <= 0.0 {
        return *b;
    }
    let mix = |x: f64, y: f64| x + w * (y - x);
    let mut m = *b;
    m.out_db = mix(b.out_db, h.out_db);
    m.c_pos = mix(b.c_pos, h.c_pos);
    m.p_pos = mix(b.p_pos, h.p_pos);
    m.c_neg = mix(b.c_neg, h.c_neg);
    m.p_neg = mix(b.p_neg, h.p_neg);
    m.bias = mix(b.bias, h.bias);
    m.bias_dyn = mix(b.bias_dyn, h.bias_dyn);
    m.env_attack_ms = mix(b.env_attack_ms, h.env_attack_ms);
    m.env_release_ms = mix(b.env_release_ms, h.env_release_ms);
    m.pre_low_db = mix(b.pre_low_db, h.pre_low_db);
    m.pre_high_db = mix(b.pre_high_db, h.pre_high_db);
    m.servo = mix(b.servo, h.servo);
    // the small-signal gain stays the table's: trim the curve's slope at its bias
    let slope_db = |q: &StyleModel| {
        let c = if q.bias >= 0.0 { q.c_pos } else { q.c_neg };
        let p = if q.bias >= 0.0 { q.p_pos } else { q.p_neg };
        20.0 * (1.0 + (q.bias / c).abs().powf(p)).powf(-(1.0 + p) / p).log10()
    };
    m.out_db += (b.out_db + slope_db(b)) - (m.out_db + slope_db(&m));
    m
}

pub fn style_model(style: i32) -> StyleModel {
    STYLE_TABLE[style.clamp(0, STYLE_COUNT as i32 - 1) as usize]
}

/// round 165: the constants with Punish on (its measured law; style A also its own fitted curve)
pub fn punish_model(style: i32) -> StyleModel {
    let knees = [1.0, 0.40, 0.90, 0.65, 0.86];
    let i = style.clamp(0, STYLE_COUNT as i32 - 1) as usize;
    let mut x = if i == 0 { punish_model_a() } else { STYLE_TABLE[i] };
    x.c_pos *= knees[i];
    x.c_neg *= knees[i];
    x.bias *= knees[i];
    x
}

// ---- control laws of the original ----

pub fn drive_units(v: f32) -> f64 {
    10.0 * (v as f64).clamp(0.0, 1.0)
}
pub fn tone_db(v: f32) -> f64 {
    -12.0 + 24.0 * (v as f64).clamp(0.0, 1.0)
}
pub fn low_cut_hz(v: f32) -> f64 {
    20.0 * 50.0f64.powf((v as f64).clamp(0.0, 1.0))
}
pub fn high_cut_hz(v: f32) -> f64 {
    1000.0 * 20.0f64.powf((v as f64).clamp(0.0, 1.0))
}
pub fn output_db(v: f32) -> f64 {
    -24.0 + 24.0 * (v as f64).clamp(0.0, 1.0)
}
pub fn style_of(v: f32) -> i32 {
    ((v.clamp(0.0, 1.0) as f64 * 4.0).round() as i32).clamp(0, STYLE_COUNT as i32 - 1)
}

pub const AUTO_DB_PER_UNIT: f64 = -1.6;

pub fn auto_output(output: f32, drive_from: f32, drive_to: f32) -> f32 {
    let db = output_db(output) + AUTO_DB_PER_UNIT * (drive_units(drive_to) - drive_units(drive_from));
    ((db + 24.0) / 24.0).clamp(0.0, 1.0) as f32
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub style: i32,
    pub drive: f64,
    pub punish: bool,
    pub thump: bool,
    pub steep: bool,
    pub low_cut_hz: f64,
    pub tone_db: f64,
    pub high_cut_hz: f64,
    pub mix: f64,
    pub output_db: f64,
    pub measured_punish: bool,
    pub hot_coupling: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: 0,
            drive: 0.0,
            punish: false,
            thump: false,
            steep: false,
            low_cut_hz: 20.0,
            tone_db: 0.0,
            high_cut_hz: 20000.0,
            mix: 1.0,
            output_db: 0.0,
            measured_punish: true,
            hot_coupling: true,
        }
    }
}

fn bilinear(f: &mut Biquad, sr: f64, hz: f64, b2: f64, b1: f64, b0: f64, a2: f64, a1: f64, a0: f64) {
    let k = hz / (PI * hz / sr).tan();
    let k2 = k * k;
    f.set(
        b2 * k2 + b1 * k + b0,
        2.0 * (b0 - b2 * k2),
        b2 * k2 - b1 * k + b0,
        a2 * k2 + a1 * k + a0,
        2.0 * (a0 - a2 * k2),
        a2 * k2 - a1 * k + a0,
    );
}

#[derive(Clone, Copy, Debug, Default)]
struct OnePole {
    b0: f64,
    b1: f64,
    a1: f64,
    z: [f64; 2],
}

impl OnePole {
    fn shelf1(&mut self, sr: f64, hz: f64, db: f64, high: bool) {
        let g = db_to_gain(db);
        let k = (PI * hz.min(sr * 0.45) / sr).tan();
        let (b0, b1) = if high { (g + k, k - g) } else { (1.0 + g * k, g * k - 1.0) };
        let a0 = 1.0 + k;
        let a1 = k - 1.0;
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.a1 = a1 / a0;
    }
    fn process(&mut self, x: f32, c: usize) -> f32 {
        let x = x as f64;
        let y = self.b0 * x + self.z[c];
        self.z[c] = self.b1 * x - self.a1 * y;
        y as f32
    }
    fn reset(&mut self) {
        self.z = [0.0; 2];
    }
}

/// ×4 half-band oversampler (two stages, 59 and 19 taps)
#[derive(Clone, Debug)]
struct Os4 {
    st: [Stage; 2],
    pad: [f32; 8],
    pad_pos: usize,
}

impl Os4 {
    fn new() -> Self {
        let mut st = [
            Stage::new(0, 0, vec![]),
            Stage::new(0, 0, vec![]),
        ];
        for k in 0..2 {
            let n = OS_TAPS[k];
            let c = (n - 1) / 2;
            let i0b = bessel_i0(OS_BETA[k]);
            let mut sum = 0.0;
            let mut h = [0.0f64; 32];
            for j in 0..32 {
                if 2 * j >= n {
                    break;
                }
                let t = 2 * j as i32 - c as i32;
                let r = t as f64 / c as f64;
                let w = bessel_i0(OS_BETA[k] * (1.0 - r * r).max(0.0).sqrt()) / i0b;
                let x = 0.5 * PI * t as f64;
                h[j] = if x == 0.0 { 1.0 } else { x.sin() / x * w };
                sum += h[j];
            }
            let taps = (n + 1) / 2;
            let coef: Vec<f32> = (0..taps).map(|j| (h[j] * 0.5 / sum) as f32).collect();
            st[k] = Stage::new(taps, (c - 1) / 2, coef);
        }
        Self { st, pad: [0.0; 8], pad_pos: 0 }
    }

    fn reset(&mut self) {
        for s in &mut self.st {
            s.up_hist.fill(0.0);
            s.even_hist.fill(0.0);
            s.odd_hist.fill(0.0);
            s.up_pos = 0;
            s.down_pos = 0;
        }
        self.pad = [0.0; 8];
        self.pad_pos = 0;
    }

    fn latency() -> i32 {
        34
    }

    fn process<F: FnMut(f32) -> f32>(&mut self, x: &mut [f32], n: usize, mut f: F) {
        const BLOCK: usize = 64;
        let mut twice = [0.0f32; 2 * BLOCK];
        let mut four = [0.0f32; 4 * BLOCK];
        let mut start = 0;
        while start < n {
            let m = BLOCK.min(n - start);
            self.st[0].up_block(&x[start..start + m], m, &mut twice[..2 * m]);
            self.st[1].up_block(&twice[..2 * m], 2 * m, &mut four[..4 * m]);
            for i in (0..4 * m).step_by(2) {
                four[i] = f(four[i]);
                four[i + 1] = f(four[i + 1]);
            }
            self.st[1].down_block(&four[..4 * m], 2 * m, &mut twice[..2 * m]);
            self.st[0].down_block(&twice[..2 * m], m, &mut x[start..start + m]);
            start += m;
        }
    }
}

fn curve_impl(
    m: &StyleModel,
    env_a: f64,
    env_r: f64,
    servo_k: f64,
    servo_leak: f64,
    servo_rest: f64,
    v: f32,
    env: &mut f64,
    servo: &mut f64,
) -> f32 {
    let b = m.bias + m.bias_dyn * *env - *servo;
    let side = |x: f64| {
        let c = if x >= 0.0 { m.c_pos } else { m.c_neg };
        let p = if x >= 0.0 { m.p_pos } else { m.p_neg };
        x / (1.0 + (x / c).abs().powf(p)).powf(1.0 / p)
    };
    let z = side(v as f64 + b);
    let y = z - side(b);
    *env = y + (if y > *env { env_a } else { env_r }) * (*env - y);
    if servo_k > 0.0 {
        *servo = (*servo + servo_k * (z - servo_rest) - servo_leak * *servo).clamp(-SERVO_MAX, SERVO_MAX);
    }
    y as f32
}

#[derive(Clone, Debug)]
struct Channel {
    dc_x: f64,
    dc_y: f64,
    env: f64,
    servo: f64,
    os: Os4,
    dry: Vec<f32>,
    wet_pad: Vec<f32>,
    style_hist: [f32; 64],
    cut_hist: [f32; 64],
    dry_pos: usize,
    style_pos: usize,
    cut_pos: usize,
    pad_pos: usize,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            dc_x: 0.0, dc_y: 0.0, env: 0.0, servo: 0.0,
            os: Os4::default(), dry: Vec::new(), wet_pad: Vec::new(),
            style_hist: [0.0; 64], cut_hist: [0.0; 64],
            dry_pos: 0, style_pos: 0, cut_pos: 0, pad_pos: 0,
        }
    }
}

impl Default for Os4 {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Engine {
    sr: f64,
    s: Settings,
    m: StyleModel,
    low_cut: Biquad,
    tone: Biquad,
    pre_low: OnePole,
    pre_high: OnePole,
    post_low: OnePole,
    post_high: OnePole,
    cut: [f32; 31],
    gain: f64,
    out: f64,
    dc_a: f64,
    env_a: f64,
    env_r: f64,
    dry_gain: f64,
    servo_k: f64,
    servo_leak: f64,
    servo_rest: f64,
    ch: [Channel; 2],
    wet: Vec<f32>,
}

const MAX_BLOCK: usize = 2048;

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            sr: 48000.0,
            s: Settings::default(),
            m: STYLE_TABLE[0],
            low_cut: Biquad::new(),
            tone: Biquad::new(),
            pre_low: OnePole::default(),
            pre_high: OnePole::default(),
            post_low: OnePole::default(),
            post_high: OnePole::default(),
            cut: [0.0; 31],
            gain: 1.0,
            out: 1.0,
            dc_a: 0.0,
            env_a: 0.0,
            env_r: 0.0,
            dry_gain: 1.0,
            servo_k: 0.0,
            servo_leak: 0.0,
            servo_rest: 0.0,
            ch: [Channel::default(), Channel::default()],
            wet: Vec::new(),
        }
    }

    pub fn latency() -> i32 {
        crate::oversampler::Oversampler::latency()
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.sr = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
        self.wet = vec![0.0; MAX_BLOCK];
        for c in &mut self.ch {
            c.dry = vec![0.0; Self::latency() as usize];
            c.wet_pad = vec![0.0; (Self::latency() - Os4::latency() - CUT_HALF as i32).max(1) as usize];
        }
        self.design();
        self.reset();
    }

    pub fn reset(&mut self) {
        self.low_cut.reset();
        self.tone.reset();
        for p in [&mut self.pre_low, &mut self.pre_high, &mut self.post_low, &mut self.post_high] {
            p.reset();
        }
        for c in &mut self.ch {
            c.dc_x = 0.0;
            c.dc_y = 0.0;
            c.env = 0.0;
            c.servo = 0.0;
            c.os.reset();
            c.dry.fill(0.0);
            c.wet_pad.fill(0.0);
            c.pad_pos = 0;
            c.style_hist.fill(0.0);
            c.cut_hist.fill(0.0);
            c.dry_pos = 0;
            c.style_pos = 0;
            c.cut_pos = 0;
        }
    }

    /// `model` overrides the style's table (the fitting lab); `None` = the table
    pub fn set(&mut self, settings: &Settings, model: Option<&StyleModel>) {
        self.s = *settings;
        if let Some(model) = model {
            self.m = *model;
        } else {
            let p = self.s.punish && self.s.measured_punish;
            let st = self.s.style.clamp(0, STYLE_COUNT as i32 - 1) as usize;
            let hot = if self.s.hot_coupling {
                if p { HOT_PUNISH_TABLE_190[st] } else { HOT_TABLE_190[st] }
            } else if p {
                HOT_PUNISH_TABLE[st]
            } else {
                HOT_TABLE[st]
            };
            let base = if p { punish_model(self.s.style) } else { style_model(self.s.style) };
            self.m = hot_blend(&base, &hot, self.s.drive);
        }
        self.design();
    }

    fn design(&mut self) {
        let sr = self.sr;
        let fc = self.s.low_cut_hz.clamp(10.0, sr * 0.4);
        let q = if self.s.thump { 1.5133 } else { 0.8466 };
        bilinear(&mut self.low_cut, sr, fc, 1.0 / (fc * fc), 0.0, 0.0, 1.0 / (fc * fc), 1.0 / (q * fc), 1.0);
        {
            let t = self.s.tone_db.clamp(-12.0, 12.0);
            let fp = 494.569;
            let qq = 0.3520;
            let fz = fp * 10.0f64.powf(-t * 0.9946 / 20.0);
            let g = db_to_gain(if t > 0.0 { 0.3935 } else { 1.5885 } * t);
            bilinear(&mut self.tone, sr, 1000.0, g, g * fz / qq, g * fz * fz, 1.0, fp / qq, fp * fp);
        }
        self.pre_low.shelf1(sr, self.m.pre_low_hz, self.m.pre_low_db, false);
        self.pre_high.shelf1(sr, self.m.pre_high_hz, self.m.pre_high_db, true);
        self.post_low.shelf1(sr, self.m.pre_low_hz, -self.m.pre_low_db, false);
        self.post_high.shelf1(sr, self.m.pre_high_hz, -self.m.pre_high_db, true);

        {
            let v = ((self.s.high_cut_hz.clamp(1000.0, 20000.0) / 1000.0).ln() / 20.0f64.ln()).clamp(0.0, 1.0)
                * (HIGH_CUT_GRID - 1) as f64;
            let k0 = (v as usize).min(HIGH_CUT_GRID - 2);
            let a = v - k0 as f64;
            let g = if self.s.steep { 1 } else { 0 };
            let t0 = &HIGH_CUT_TAPS[g][k0];
            let t1 = &HIGH_CUT_TAPS[g][k0 + 1];
            for i in 0..=CUT_HALF {
                let c = ((1.0 - a) * t0[i] as f64 + a * t1[i] as f64) as f32;
                self.cut[CUT_HALF + i] = c;
                self.cut[CUT_HALF - i] = c;
            }
        }

        {
            let mi = self.s.mix.clamp(0.0, 1.0) * (DRY_MIX_STEPS - 1) as f64;
            let oi = (-self.s.output_db).clamp(0.0, 24.0) / 2.0;
            let m0 = (mi as usize).min(DRY_MIX_STEPS - 2);
            let o0 = (oi as usize).min(DRY_OUT_STEPS - 2);
            let fm = mi - m0 as f64;
            let fo = oi - o0 as f64;
            let db = (1.0 - fm) * ((1.0 - fo) * DRY_GAIN_DB[m0][o0] as f64 + fo * DRY_GAIN_DB[m0][o0 + 1] as f64)
                + fm * ((1.0 - fo) * DRY_GAIN_DB[m0 + 1][o0] as f64 + fo * DRY_GAIN_DB[m0 + 1][o0 + 1] as f64);
            self.dry_gain = db_to_gain(db);
        }
        let osr = sr * OS_FACTOR as f64;
        let drive = self.s.drive.clamp(0.0, 10.0);
        let punish = if !self.s.punish {
            0.0
        } else if self.s.measured_punish {
            self.m.punish_law_db + self.m.punish_law_per_unit_db * drive
        } else {
            self.m.punish_db
        };
        self.gain = db_to_gain(self.m.gain0_db + self.m.gain_per_unit_db * drive + punish);
        self.out = db_to_gain(self.m.out_db);
        self.dc_a = (-2.0 * PI * self.m.dc_hz / sr).exp();
        self.env_a = (-1.0 / (self.m.env_attack_ms.max(0.01) * 0.001 * osr)).exp();
        self.env_r = (-1.0 / (self.m.env_release_ms.max(0.01) * 0.001 * osr)).exp();
        self.servo_k = self.m.servo.max(0.0) * 1000.0 / osr;
        self.servo_leak = 1000.0 / (self.m.servo_leak_ms.max(1.0) * osr);
        {
            let c = if self.m.bias >= 0.0 { self.m.c_pos } else { self.m.c_neg };
            let p = if self.m.bias >= 0.0 { self.m.p_pos } else { self.m.p_neg };
            self.servo_rest = self.m.bias / (1.0 + (self.m.bias / c).abs().powf(p)).powf(1.0 / p);
        }
    }

    fn curve(&self, v: f32, env: &mut f64, servo: &mut f64) -> f32 {
        curve_impl(
            &self.m, self.env_a, self.env_r, self.servo_k, self.servo_leak, self.servo_rest, v, env, servo,
        )
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let mut off = 0;
        while off < n {
            let m = MAX_BLOCK.min(n - off);
            self.block(left, right, off, m);
            off += m;
        }
    }

    fn block(&mut self, left: &mut [f32], right: &mut [f32], offset: usize, n: usize) {
        let lat = Self::latency() as usize;
        let trim = db_to_gain(self.s.output_db);
        let wet_mix = self.s.mix * trim;
        let dry_mix = (1.0 - self.s.mix) * self.dry_gain;
        for c in 0..2 {
            let x: &mut [f32] = if c == 0 { &mut left[offset..offset + n] } else { &mut right[offset..offset + n] };
            let k = &mut self.ch[c];
            for i in 0..n {
                let mut v = self.low_cut.process(x[i], c);
                v = self.tone.process(v, c);
                v = self.pre_low.process(v, c);
                v = self.pre_high.process(v, c);
                self.wet[i] = (v as f64 * self.gain) as f32;
            }
            let m = self.m;
            let (env_a, env_r, servo_k, servo_leak, servo_rest) =
                (self.env_a, self.env_r, self.servo_k, self.servo_leak, self.servo_rest);
            let mut env = k.env;
            let mut servo = k.servo;
            {
                let mut f = |v: f32| curve_impl(&m, env_a, env_r, servo_k, servo_leak, servo_rest, v, &mut env, &mut servo);
                k.os.process(&mut self.wet[..n], n, &mut f);
            }
            k.env = env;
            k.servo = servo;
            for i in 0..n {
                let mut v = self.post_low.process(self.wet[i], c);
                v = self.post_high.process(v, c);
                let y0 = v as f64 - k.dc_x + self.dc_a * k.dc_y;
                k.dc_x = v as f64;
                k.dc_y = y0;
                let y = k.wet_pad[k.pad_pos];
                k.wet_pad[k.pad_pos] = y0 as f32;
                k.pad_pos = (k.pad_pos + 1) % k.wet_pad.len();
                k.style_hist[k.style_pos] = y;
                let mut acc = 0.0f64;
                for j in 0..STYLE_FIR_TAPS {
                    acc += m.fir[j] * k.style_hist[(k.style_pos + 64 - j) & 63] as f64;
                }
                k.style_pos = (k.style_pos + 1) & 63;
                k.cut_hist[k.cut_pos] = acc as f32;
                let mut w = 0.0f64;
                for j in 0..2 * CUT_HALF + 1 {
                    w += self.cut[j] as f64 * k.cut_hist[(k.cut_pos + 64 - j) & 63] as f64;
                }
                k.cut_pos = (k.cut_pos + 1) & 63;
                let d = k.dry[k.dry_pos];
                k.dry[k.dry_pos] = x[i];
                k.dry_pos = (k.dry_pos + 1) % lat;
                x[i] = (wet_mix * w * self.out + dry_mix * d as f64) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_laws_match_the_original() {
        assert_eq!(drive_units(0.0), 0.0);
        assert_eq!(drive_units(1.0), 10.0);
        assert_eq!(tone_db(0.0), -12.0);
        assert_eq!(tone_db(0.5), 0.0);
        assert!((low_cut_hz(0.0) - 20.0).abs() < 1e-12);
        assert!((low_cut_hz(1.0) - 1000.0).abs() < 1e-9);
        assert!((high_cut_hz(0.0) - 1000.0).abs() < 1e-9);
        assert!((high_cut_hz(1.0) - 20000.0).abs() < 1e-6);
        assert_eq!(output_db(1.0), 0.0);
        assert_eq!(style_of(0.0), 0);
        assert_eq!(style_of(0.5), 2);
        assert_eq!(style_of(1.0), 4);
    }

    #[test]
    fn auto_output_moves_against_drive() {
        let a = auto_output(0.5, 0.0, 0.5);
        let b = auto_output(0.5, 0.5, 0.0);
        assert!(a < b);
        // 5 drive units at -1.6 dB each = -8 dB
        let expect = ((output_db(0.5) - 8.0 + 24.0) / 24.0).clamp(0.0, 1.0) as f32;
        assert!((a - expect).abs() < 1e-6);
    }

    #[test]
    fn punish_model_scales_the_knees() {
        let base = style_model(1);
        let p = punish_model(1);
        assert!((p.c_pos - base.c_pos * 0.40).abs() < 1e-12);
        assert!((p.c_neg - base.c_neg * 0.40).abs() < 1e-12);
        assert!((p.bias - base.bias * 0.40).abs() < 1e-12);
        // style A has its own fitted curve
        assert_ne!(punish_model(0).c_pos, style_model(0).c_pos);
    }

    #[test]
    fn engine_processes_a_sine_without_blowing_up() {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let mut s = Settings::default();
        s.drive = 5.0;
        s.mix = 1.0;
        e.set(&s, None);
        let n = 4096;
        let mut l: Vec<f32> = (0..n).map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48000.0).sin() * 0.5).collect();
        let mut r = l.clone();
        e.process(&mut l, &mut r, n);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        // the tail settles to a bounded, non-silent signal
        let energy: f32 = l[2048..].iter().map(|v| v * v).sum();
        assert!(energy > 1.0 && energy < 1e6, "energy = {energy}");
    }

    #[test]
    fn every_style_and_punish_is_finite() {
        for style in 0..STYLE_COUNT as i32 {
            for punish in [false, true] {
                let mut e = Engine::new();
                e.prepare(44100.0);
                let s = Settings { style, drive: 7.0, punish, ..Settings::default() };
                e.set(&s, None);
                let mut l = vec![0.25f32; 512];
                let mut r = vec![-0.25f32; 512];
                e.process(&mut l, &mut r, 512);
                assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "style {style} punish {punish}");
            }
        }
    }
}
