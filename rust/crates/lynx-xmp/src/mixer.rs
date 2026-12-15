//! Sample mixing: nearest / linear / cubic-spline interpolation, forward and
//! bidirectional loops, 16-bit stereo output.

use std::sync::OnceLock;

use crate::module::{SMP_BIDIR, SMP_LOOP, SMP_SLOOP, SMP_SLOOP_BIDIR, Sample};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interp {
    Nearest,
    #[default]
    Linear,
    Spline,
}

fn at_raw(s: &Sample, i: isize) -> i16 {
    if s.data.is_empty() {
        return 0;
    }
    let n = s.data.len() as isize;
    s.data[i.clamp(0, n - 1) as usize]
}

fn at(s: &Sample, i: isize) -> f32 {
    at_raw(s, i) as f32 / 32768.0
}

/// libxmp's `cubic_spline_lut0..3` (SPLINE_QUANTBITS = 14), computed from the
/// Catmull-Rom weights at `t = f / 1024` and rounded like the precomputed table.
fn spline_lut() -> &'static [[i32; 4]; 1024] {
    static LUT: OnceLock<[[i32; 4]; 1024]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [[0i32; 4]; 1024];
        for (f, row) in t.iter_mut().enumerate() {
            let x = f as f64 / 1024.0;
            let w0 = -0.5 * x * x * x + x * x - 0.5 * x;
            let w1 = 1.5 * x * x * x - 2.5 * x * x + 1.0;
            let w2 = -1.5 * x * x * x + 2.0 * x * x + 0.5 * x;
            let w3 = 0.5 * x * x * x - 0.5 * x * x;
            row[0] = (w0 * 16384.0).round() as i32;
            row[1] = (w1 * 16384.0).round() as i32;
            row[2] = (w2 * 16384.0).round() as i32;
            row[3] = (w3 * 16384.0).round() as i32;
        }
        t
    })
}

fn interpolate(s: &Sample, pos: f64, interp: Interp) -> f32 {
    let i = pos.floor() as isize;
    let frac = pos - pos.floor();
    match interp {
        Interp::Nearest => at(s, (pos + 0.5).floor() as isize),
        Interp::Linear => {
            let a = at(s, i);
            let b = at(s, i + 1);
            a + (b - a) * frac as f32
        }
        Interp::Spline => {
            let f = ((frac * 1024.0) as usize).min(1023);
            let c = &spline_lut()[f];
            let s0 = at_raw(s, i - 1) as i64;
            let s1 = at_raw(s, i) as i64;
            let s2 = at_raw(s, i + 1) as i64;
            let s3 = at_raw(s, i + 2) as i64;
            let v = (c[0] as i64 * s0 + c[1] as i64 * s1 + c[3] as i64 * s3 + c[2] as i64 * s2) >> 14;
            v as f32 / 32768.0
        }
    }
}

/// Advances `pos` by `step`, wrapping the active loop.
pub fn advance(s: &Sample, pos: &mut f64, step: f64, dir: &mut f64, bidir: bool) {
    *pos += step * *dir;
    if s.flg & (SMP_LOOP | SMP_SLOOP) == 0 || s.lpe <= s.lps {
        return;
    }
    let (lo, hi) = (s.lps as f64, s.lpe as f64);
    let is_bidir = (bidir && s.flg & (SMP_BIDIR | SMP_SLOOP_BIDIR) != 0) || s.flg & SMP_BIDIR != 0;
    if !is_bidir {
        if *pos >= hi {
            *pos = lo + (*pos - hi) % (hi - lo).max(1.0);
        } else if *pos < lo && *dir < 0.0 {
            *pos = hi - (lo - *pos) % (hi - lo).max(1.0);
        }
    } else if *dir > 0.0 {
        if *pos >= hi {
            *pos = hi - (*pos - hi);
            *dir = -*dir;
        }
    } else if *pos <= lo {
        *pos = lo + (lo - *pos);
        *dir = -*dir;
    }
}

/// libxmp resonant lowpass state (`filter.c`, coefficients at FILTER_SHIFT=22).
#[derive(Clone, Copy, Debug, Default)]
pub struct VoiceFilter {
    pub a0: i64,
    pub b0: i64,
    pub b1: i64,
    pub l1: i64,
    pub l2: i64,
}

/// `FILTER_SHIFT` (mixer.h): coefficients are scaled by `1 << FILTER_SHIFT`.
pub const FILTER_SHIFT: i32 = 22;

/// `resonance_table` (filter.c): LUT for 2 * damping factor,
/// `pow(10.0, -3.0 * i / 320.0)`, transcribed verbatim as f32 literals.
pub const RESONANCE_TABLE: [f32; 128] = [
    1.0000000000000000, 0.9786446094512940, 0.9577452540397644, 0.9372922182083130,
    0.9172759056091309, 0.8976871371269226, 0.8785166740417481, 0.8597555756568909,
    0.8413951396942139, 0.8234267830848694, 0.8058421611785889, 0.7886331081390381,
    0.7717915177345276, 0.7553095817565918, 0.7391796708106995, 0.7233941555023193,
    0.7079457640647888, 0.6928272843360901, 0.6780316829681397, 0.6635520458221436,
    0.6493816375732422, 0.6355138421058655, 0.6219421625137329, 0.6086603403091431,
    0.5956621170043945, 0.5829415321350098, 0.5704925656318665f32, 0.5583094954490662,
    0.5463865399360657, 0.5347182154655457, 0.5232990980148315, 0.5121238231658936,
    0.5011872053146362, 0.4904841780662537, 0.4800096750259399, 0.4697588682174683,
    0.4597269892692566, 0.4499093294143677, 0.4403013288974762, 0.4308985173702240,
    0.4216965138912201, 0.4126909971237183, 0.4038778245449066, 0.3952528536319733,
    0.3868120610713959, 0.3785515129566193, 0.3704673945903778, 0.3625559210777283,
    0.3548133969306946, 0.3472362160682678, 0.3398208320140839, 0.3325638175010681,
    0.3254617750644684, 0.3185114264488220, 0.3117094635963440, 0.3050527870655060,
    0.2985382676124573, 0.2921628654003143, 0.2859236001968384, 0.2798175811767578,
    0.2738419771194458, 0.2679939568042755, 0.2622708380222321, 0.2566699385643005,
    0.2511886358261108, 0.2458244115114212, 0.2405747324228287, 0.2354371547698975,
    0.2304092943668366, 0.2254888117313385, 0.2206734120845795, 0.2159608304500580,
    0.2113489061594009, 0.2068354636430740, 0.2024184018373489, 0.1980956792831421,
    0.1938652694225311, 0.1897251904010773, 0.1856735348701477, 0.1817083954811096,
    0.1778279393911362, 0.1740303486585617, 0.1703138649463654, 0.1666767448186874,
    0.1631172895431519, 0.1596338599920273, 0.1562248021364212, 0.1528885662555695,
    0.1496235728263855, 0.1464282870292664, 0.1433012634515762, 0.1402409970760346,
    0.1372461020946503, 0.1343151479959488, 0.1314467936754227, 0.1286396980285645,
    0.1258925348520279, 0.1232040524482727, 0.1205729842185974, 0.1179980933666229,
    0.1154781952500343, 0.1130121126770973, 0.1105986908078194, 0.1082368120551109,
    0.1059253737330437, 0.1036632955074310, 0.1014495193958283, 0.0992830246686935,
    0.0971627980470657, 0.0950878411531448, 0.0930572077631950, 0.0910699293017387,
    0.0891250967979431, 0.0872217938303947, 0.0853591337800026, 0.0835362523794174,
    0.0817523002624512, 0.0800064504146576, 0.0782978758215904, 0.0766257941722870,
    0.0749894231557846, 0.0733879879117012, 0.0718207582831383, 0.0702869966626167,
    0.0687859877943993, 0.0673170387744904, 0.0658794566988945, 0.0644725710153580,
];

/// `libxmp_filter_setup` (filter.c): 2-pole resonant lowpass coefficients at
/// `FILTER_SHIFT`. Cutoff/resonance are clamped to 0..255 in C; the cutoff
/// frequency is capped at half the sample rate.
pub fn filter_coeffs(rate: i32, cutoff: i32, res: i32) -> (i64, i64, i64) {
    let cutoff = cutoff.clamp(0, 255);
    let res = res.clamp(0, 255);
    let fs = rate as f32;
    let mut fc = 110.0f32 * 2f32.powf(cutoff as f32 * (128.0f32 / (24.0f32 * 256.0f32)) + 0.25f32);
    if fc > fs / 2.0 { fc = fs / 2.0; }
    let r = fs / (2.0 * 3.14159265358979f32 * fc);
    let d = RESONANCE_TABLE[(res >> 1) as usize] * (r + 1.0) - 1.0;
    let e = r * r;
    let fg = 1.0 / (1.0 + d + e);
    let fb0 = (d + e + e) / (1.0 + d + e);
    let fb1 = -e / (1.0 + d + e);
    let scale = (1 << FILTER_SHIFT) as f32;
    ((fg * scale) as i64, (fb0 * scale) as i64, (fb1 * scale) as i64)
}

/// Mixer bypass (mixer.c): a virtual voice whose stored cutoff is at least
/// 0xfe with zero resonance mixes unfiltered (`mixer_id &= ~FLAG_FILTER`).
pub fn filter_active(virt_cutoff: i32, virt_res: i32) -> bool {
    !(virt_cutoff >= 0xfe && virt_res == 0)
}

fn apply_filter(f: &mut VoiceFilter, v: f32) -> f32 {
    let smp = (v * 32768.0).round() as i64;
    let sl = (f.a0 * (smp << 15) + f.b0 * f.l1 + f.b1 * f.l2) >> 22;
    let sl = sl.clamp(-65536 << 15, 65535 << 15);
    f.l2 = f.l1;
    f.l1 = sl;
    (sl >> 15) as f32 / 32768.0
}

/// Squared discharge factor for anticlick tails (`do_anticlick` in mixer.c):
/// `((stepmul >> 8)^2 * smp) >> 32` with stepmul counting down from 2^24.
pub fn discharge_factor(count: usize, j: usize) -> f32 {
    if count == 0 || j >= count { return 0.0; }
    let stepval = (1i64 << 24) / count as i64;
    let mut stepmul = stepval * count as i64;
    for _ in 0..=j { stepmul -= stepval; }
    if stepmul <= 0 { return 0.0; }
    let sq = (stepmul >> 8) as f64;
    (sq * sq / ((1i64 << 32) as f64)) as f32
}

/// Mixes one channel into stereo f32 buffers. Volume uses libxmp's integer
/// anticlick ramp: a truncated per-sample delta over `tick/8` samples, plus
/// a squared discharge tail of the previous voice's last sample (and, when
/// the sample ends mid-buffer, of this voice's last sample).
#[allow(clippy::too_many_arguments)]
pub fn mix_channel(
    s: &Sample,
    pos: &mut f64,
    step: f64,
    dir: &mut f64,
    left: f32,
    right: f32,
    old_left: f32,
    old_right: f32,
    out_l: &mut [f32],
    out_r: &mut [f32],
    interp: Interp,
    filt: Option<&mut VoiceFilter>,
    ac_in: (f32, f32),
    ac_out: &mut (f32, f32),
) {
    let n = out_l.len();
    let ramp = (n / 8).max(1) as i64;
    let scale = 32768.0f32;
    let mut cur_l = (old_left * scale).round() as i64;
    let mut cur_r = (old_right * scale).round() as i64;
    let dl = ((left * scale).round() as i64 - cur_l) / ramp;
    let dr = ((right * scale).round() as i64 - cur_r) / ramp;
    let discharge = (n / 8).max(1);
    let mut filt = filt;
    let mut last: Option<(f32, f32, f32)> = None; // sample value, gain l, gain r
    let mut i = 0usize;
    while i < n {
        if s.data.is_empty() || (*pos >= s.len as f64 && s.flg & SMP_LOOP == 0) {
            break;
        }
        let mut v = interpolate(s, *pos, interp);
        if let Some(f) = filt.as_deref_mut() {
            v = apply_filter(f, v);
        }
        let gl = cur_l as f32 / scale;
        let gr = cur_r as f32 / scale;
        let f_ac = discharge_factor(discharge, i);
        out_l[i] += v * gl + ac_in.0 * f_ac;
        out_r[i] += v * gr + ac_in.1 * f_ac;
        last = Some((v, gl, gr));
        if (i as i64) < ramp {
            cur_l += dl;
            cur_r += dr;
        }
        advance(s, pos, step, dir, true);
        i += 1;
    }
    if i < n {
        // Sample ended mid-buffer: squared discharge of its last contribution.
        if let Some((v, gl, gr)) = last {
            let (cl, cr) = (v * gl, v * gr);
            for j in 0..discharge.min(n - i) {
                let f = discharge_factor(discharge, j);
                out_l[i + j] += cl * f;
                out_r[i + j] += cr * f;
            }
            *ac_out = (0.0, 0.0);
        } else {
            *ac_out = ac_in;
        }
    } else if let Some((v, gl, gr)) = last {
        // Voice may be retriggered next tick: remember last contribution.
        *ac_out = (v * gl, v * gr);
    } else {
        *ac_out = (0.0, 0.0);
    }
}

/// Downmixes f32 stereo to 16-bit interleaved, with clipping.
pub fn to_i16(l: &[f32], r: &[f32], out: &mut Vec<i16>) {
    out.clear();
    out.reserve(l.len() * 2);
    for i in 0..l.len() {
        let a = (l[i] * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        let b = (r[i] * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        out.push(a);
        out.push(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spline_lut_matches_the_c_table_at_the_start() {
        let t = spline_lut();
        assert_eq!(&t[0], &[0, 16384, 0, 0]);
        assert_eq!(&t[1], &[-8, 16384, 8, 0]);
    }

    #[test]
    fn spline_lut_matches_precomp_lut_h() {
        // Values transcribed from third_party/libxmp-lite/src/precomp_lut.h
        let t = spline_lut();
        let want = [
            (2usize, [-16, 16384, 16, 0]),
            (255, [-1150, 14223, 3693, -382]),
            (256, [-1152, 14208, 3712, -384]),
            (511, [-1026, 9238, 9194, -1022]),
            (512, [-1024, 9216, 9216, -1024]),
            (767, [-387, 3732, 14192, -1153]),
            (1023, [0, 8, 16384, -8]),
        ];
        for (i, w) in want {
            assert_eq!(&t[i], &w, "lut[{i}] {} vs {w:?}", t[i].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","));
        }
    }

    #[test]
    fn discharge_is_squared_and_decreasing() {
        let c = 88usize;
        let f0 = discharge_factor(c, 0);
        let f1 = discharge_factor(c, c / 2);
        assert!(f0 > 0.9 && f0 <= 1.0, "{f0}");
        assert!((f1 - 0.25).abs() < 0.03, "{f1}");
        assert!(discharge_factor(c, c - 1) < 0.01);
        assert_eq!(discharge_factor(c, c), 0.0);
    }
}
