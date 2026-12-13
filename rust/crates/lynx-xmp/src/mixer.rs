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

pub fn filter_coeffs(rate: i32, cutoff: i32, res: i32) -> (i64, i64, i64) {
    let cutoff = cutoff.clamp(0, 255);
    let res = res.clamp(0, 255);
    let fs = rate as f32;
    let mut fc = 110.0f32 * 2f32.powf(cutoff as f32 * (128.0 / (24.0 * 256.0)) + 0.25);
    if fc > fs / 2.0 { fc = fs / 2.0; }
    let r = fs / (2.0 * std::f32::consts::PI * fc);
    let damp = 10f32.powf(-3.0 * (res >> 1) as f32 / 320.0);
    let d = damp * (r + 1.0) - 1.0;
    let e = r * r;
    let den = 1.0 + d + e;
    ((1.0 / den * (1 << 22) as f32) as i64, ((d + e + e) / den * (1 << 22) as f32) as i64, (-e / den * (1 << 22) as f32) as i64)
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
