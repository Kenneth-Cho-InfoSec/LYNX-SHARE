//! Port of the detector half of src/core/FlmSlicer.{h,cpp} (round 190de; FLM_FORMAT §7.7): FL Studio
//! Mobile's "Slicer" module (type 33) onset detector. One sample is cut into slices where FLM's detector
//! finds hits (or at the file's markers with sensitivity 0); slice i plays on key firstKey + i.
//!
//! Boundary: the playback voice (`SlicerInstrument` / `makeInstrument`) and the `.flm` import state
//! (SENS/PATH custom chunks, a Sampler channel carrying `modelParams`) drive Song/Instrument types that
//! live outside this crate, so they are not ported here. This module ports everything over plain sample
//! buffers: the parameter layout (`channelParams` / `isChannel` over the raw `modelParams` floats) and
//! the detector (`slices`, its 128-point FFT and band-rise laws).

pub const MARKER: f32 = 1902.0;
pub const PARAM_COUNT: usize = 7; // 0 Enable, 1 PITCH, 2 (unused), 3 ATTACK, 4 DECAY, 5 SUST, 6 MONO
pub const HEAD: usize = 3; // marker, sensitivity, first key
pub const AUTOMATION_BASE: i32 = 0x2400; // automation of value k: channelParam automationBase + k (as the DW Sampler's)
pub const DEFAULTS: [f32; PARAM_COUNT] = [1.0, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `flmslicer::isChannel` over the raw modelParams floats: a Sampler channel (checked by the caller)
/// whose params start with the marker and hold the full head + module values.
pub fn is_channel_params(params: &[f32]) -> bool {
    params.len() >= HEAD + PARAM_COUNT && params[0] == MARKER
}

/// `flmslicer::channelParams`: {marker, sensitivity, first key} followed by the module's 7 values,
/// each clamped to 0..1 (a missing or non-finite value takes the default).
pub fn channel_params(values: &[f32], sensitivity: f32, first_key: i32) -> Vec<f32> {
    let mut out = vec![MARKER, sensitivity.max(0.0), first_key.clamp(0, 127) as f32];
    for k in 0..PARAM_COUNT {
        let v = values.get(k).copied();
        out.push(match v {
            Some(v) if v.is_finite() => v.clamp(0.0, 1.0),
            _ => DEFAULTS[k],
        });
    }
    out
}

#[derive(Clone, Copy, Debug, Default)]
struct C128 {
    re: f64,
    im: f64,
}
impl C128 {
    fn norm(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
}

fn fft128(a: &mut [C128; 128]) {
    const N: usize = 128;
    let mut j = 0usize;
    for i in 1..N {
        let mut bit = N >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= N {
        let (wr, wi) = polar(-2.0 * std::f64::consts::PI / len as f64);
        let mut i = 0;
        while i < N {
            let (mut wnr, mut wni) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let u = a[i + k];
                let v_raw = a[i + k + len / 2];
                let v = C128 { re: v_raw.re * wnr - v_raw.im * wni, im: v_raw.re * wni + v_raw.im * wnr };
                a[i + k] = C128 { re: u.re + v.re, im: u.im + v.im };
                a[i + k + len / 2] = C128 { re: u.re - v.re, im: u.im - v.im };
                let nre = wnr * wr - wni * wi;
                wni = wnr * wi + wni * wr;
                wnr = nre;
            }
            i += len;
        }
        len <<= 1;
    }
}

fn polar(angle: f64) -> (f64, f64) {
    (angle.cos(), angle.sin())
}

// one band's onset rise: hold `w` frames, release `c`, rise above the previous level x `g` x 5, floor 1e-10 / `d`
fn rise(band: &[f64], w: usize, c: f64, g: f64, d: f64) -> Vec<f64> {
    let n = band.len();
    let mut r = vec![0.0; n];
    let floor = 1.0e-10 / d;
    let mut prev = 0.0;
    for k in 0..n.saturating_sub(1) {
        let mut h: f64 = 0.0;
        for j in k.saturating_sub(w)..=k {
            h = h.max(band[j]);
        }
        let e = if h <= prev { h * (1.0 - c) + prev * c } else { h };
        let m = if k == 0 { floor } else { floor.max(prev) };
        r[k] = if e < m { 0.0 } else { (e / m - 1.0) * g * 5.0 };
        prev = e;
    }
    r
}

/// The slice starts (frames) FLM's detector finds in a sample at `sensitivity` (> 0), at most 128; the
/// file's markers (or one slice at 0) at sensitivity 0. `right` empty = mono. Frames are 128 samples
/// every 16, a periodic Hamming window, power in two bands (bins 1..5 low, 6..63 high), each band's
/// onset rise combined by max and scaled by `sensitivity`; an onset is picked where the strength passes
/// 1, started at the earliest frame of the last 28 above 0.75, at the first sample louder than 5 % of
/// the peak; picks are at least 60 ms apart.
pub fn slices(left: &[f32], right: &[f32], sample_rate: f64, marker_starts: &[i64], sensitivity: f32) -> Vec<i64> {
    let l = left.len() as i64;
    let mut out: Vec<i64> = Vec::new();
    if l <= 0 {
        return out;
    }
    let at = |v: &[f32], i: i64| -> f32 { v.get(i as usize).copied().unwrap_or(0.0) };
    if !(sensitivity > 0.0) {
        for &m in marker_starts {
            if m >= 0 && m < l && (out.is_empty() || m > out.last().copied().unwrap()) && out.len() < 128 {
                out.push(m);
            }
        }
        if out.is_empty() {
            out.push(0);
        }
        return out;
    }
    let fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
    let stereo = !right.is_empty();
    let channels: i64 = if stereo { 2 } else { 1 };
    let mut peak = 0.0f32;
    for i in 0..l {
        peak = peak.max(at(left, i).abs()).max(at(if stereo { right } else { left }, i).abs());
    }
    if peak <= 0.0 {
        return vec![0];
    }
    // the analysis copy: the left channel normalised, three passes of a gentle high-pass (float, as FLM)
    let mut x: Vec<f32> = left.to_vec();
    let inv = 1.0f32 / peak;
    for v in &mut x {
        *v *= inv;
    }
    for _ in 0..3 {
        let (mut v, mut lp) = (0.0f32, 0.0f32);
        for s in &mut x {
            v += (*s - lp) * 9.134e-5f32;
            lp += v;
            v *= 0.96f32;
            *s = *s - lp;
        }
    }
    // frames of 128 every 16, a periodic Hamming window, power in two bands
    let frames = ((l + 143) / 16) as usize;
    let mut window = [0.0f64; 128];
    let mut sum = 0.0;
    for i in 0..128 {
        window[i] = 0.53836 - 0.46164 * (2.0 * std::f64::consts::PI * i as f64 / 128.0).cos();
        sum += window[i];
    }
    let scale = 1.0 / sum;
    let mut low = vec![0.0; frames];
    let mut high = vec![0.0; frames];
    let mut buf = [C128::default(); 128];
    for k in 0..frames {
        for (i, b) in buf.iter_mut().enumerate() {
            let at = 16 * k as i64 + i as i64;
            *b = C128 { re: if at < l { x[at as usize] as f64 * window[i] } else { 0.0 }, im: 0.0 };
        }
        fft128(&mut buf);
        let (mut lo, mut hi) = (0.0, 0.0);
        for b in 1..=63usize {
            let p = buf[b].norm() * scale * scale;
            if b <= 5 {
                lo += p;
            } else {
                hi += p;
            }
        }
        low[k] = lo * 0.2;
        high[k] = hi / 58.0;
    }
    let rl = rise(&low, 55, 0.9761027, 0.9, 1.8);
    let rh = rise(&high, 41, 0.9643691, 1.0, 20.0);
    let sens = sensitivity as f64;
    let on: Vec<f64> = (0..frames).map(|k| rl[k].max(rh[k]) * sens).collect();
    // picking: an onset where the strength passes 1, started at the earliest frame of the last 28 above 0.75, at the
    // first sample louder than 5 % of the peak; at least 60 ms apart
    let ratio = fs / 44100.0;
    let min_len = (0.060 * fs).round() as i64;
    let threshold = 0.05 * peak as f64;
    let mut k = 0usize;
    while k < frames && out.len() < 128 {
        if on[k] < 1.0 {
            k += 1;
            continue;
        }
        let mut j = if k >= 28 { k - 28 } else { 0 };
        while j < k && !(on[j] > 0.75) {
            j += 1;
        }
        let p = ((16 * j) as f64 * ratio).round() as i64;
        let p = p.clamp(0, l - 1);
        let mut start: i64 = 0;
        if p >= 1 {
            start = l;
            for q in p..l {
                let a = at(left, q) as f64;
                let b = if stereo { at(right, q) as f64 } else { 0.0 };
                if ((a * a + b * b) / channels as f64).sqrt() > threshold {
                    start = q;
                    break;
                }
            }
        }
        if start <= l - min_len && (out.is_empty() || start > out.last().copied().unwrap()) {
            out.push(start);
        }
        let skip = (((start + min_len) as f64 / ratio + 64.0).round() / 16.0).round() as usize;
        k = (k + 1).max(skip);
    }
    if out.is_empty() {
        out.push(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // FlmImport190deTests.inc flm190de_slicer_detects_and_plays: four decaying noise hits in silence.
    fn hits(rate: f64, at_frames: &[usize], hit_len: usize, total: usize) -> Vec<f32> {
        let mut d = vec![0.0f32; total];
        let mut seed = 1u32;
        for &at in at_frames {
            for i in 0..hit_len {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                if at + i < total {
                    d[at + i] = (((seed >> 8) as f32) / 16777216.0 - 0.5) * (-(i as f32) / 900.0).exp();
                }
            }
        }
        let _ = rate;
        d
    }

    #[test]
    fn detects_four_hits() {
        let d = hits(44100.0, &[0, 11025, 22050, 33075], 2646 * 2, 44100);
        let starts = slices(&d, &[], 44100.0, &[], 0.25);
        assert_eq!(starts.len(), 4, "{starts:?}");
        for (s, want) in starts.iter().zip([0i64, 11025, 22050, 33075]) {
            assert!((s - want).abs() < 64, "start {s} vs {want}");
        }
        assert_eq!(starts[0], 0);
    }

    #[test]
    fn markers_at_zero_sensitivity() {
        let d = hits(44100.0, &[0], 100, 44100);
        assert_eq!(slices(&d, &[], 44100.0, &[0, 22050], 0.0), vec![0, 22050]);
        // strictly increasing, inside the sample; none kept = one slice at 0
        assert_eq!(slices(&d, &[], 44100.0, &[-5, 10, 10, 5, 44100, 20], 0.0), vec![10, 20]);
        assert_eq!(slices(&d, &[], 44100.0, &[], 0.0), vec![0]);
        assert_eq!(slices(&d, &[], 44100.0, &[], -1.0), vec![0]);
        // a negative sensitivity on a markerless sample is the <= 0 branch in C++ too
        assert_eq!(slices(&[], &[], 44100.0, &[0], 0.25), Vec::<i64>::new());
        assert_eq!(slices(&[], &[], 44100.0, &[0], 0.0), Vec::<i64>::new());
    }

    #[test]
    fn silence_is_one_slice_at_zero() {
        assert_eq!(slices(&[0.0; 4410], &[], 44100.0, &[], 0.25), vec![0]);
    }

    #[test]
    fn stereo_with_both_channels_equal_matches_mono() {
        let d = hits(44100.0, &[0, 11025, 22050, 33075], 2646 * 2, 44100);
        let mono = slices(&d, &[], 44100.0, &[], 0.25);
        let stereo = slices(&d, &d, 44100.0, &[], 0.25);
        assert_eq!(stereo, mono);
    }

    #[test]
    fn channel_params_layout_and_laws() {
        let out = channel_params(&[1.0, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0], 0.25, 48);
        assert_eq!(out, vec![MARKER, 0.25, 48.0, 1.0, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0]);
        assert!(is_channel_params(&out));
        assert!(!is_channel_params(&out[..9]));
        let clamped = channel_params(&[2.0, -1.0, f32::NAN, f32::INFINITY], -0.5, 999);
        assert_eq!(clamped, vec![MARKER, 0.0, 127.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(channel_params(&[], 0.0, -3)[2], 0.0);
    }

    #[test]
    fn fft128_impulse_and_dc() {
        let mut a = [C128::default(); 128];
        a[0] = C128 { re: 1.0, im: 0.0 };
        fft128(&mut a);
        for b in &a {
            assert!((b.re - 1.0).abs() < 1e-12 && b.im.abs() < 1e-12, "{b:?}");
        }
        let mut dc = [C128 { re: 1.0, im: 0.0 }; 128];
        fft128(&mut dc);
        assert!((dc[0].re - 128.0).abs() < 1e-9 && dc[0].im.abs() < 1e-9);
        for b in &dc[1..] {
            assert!(b.norm() < 1e-18, "{b:?}");
        }
    }

    #[test]
    fn rise_of_a_flat_band_is_zero_after_the_first_frame() {
        // k=0 rises against the floor (1e-10/d); after that a flat band never rises.
        let r = rise(&[0.5; 64], 55, 0.9761027, 0.9, 1.8);
        assert!(r[0] > 0.0 && r[1..].iter().all(|v| *v == 0.0), "{r:?}");
        let r = rise(&[0.0; 64], 41, 0.9643691, 1.0, 20.0);
        assert!(r.iter().all(|v| *v == 0.0), "{r:?}");
    }

    #[test]
    fn half_rate_follows_the_cpp_picking_law() {
        // At 22050 Hz the C++ picking skip converts (start + minLen) by /ratio before /16, which jumps
        // past the fourth hit's frames: the first three hits are found, the fourth is not (ported as-is).
        let d = hits(22050.0, &[0, 5513, 11025, 16538], 2646, 22050);
        let starts = slices(&d, &[], 22050.0, &[], 0.25);
        assert_eq!(starts, vec![0, 5513, 11025], "{starts:?}");
        // a non-positive rate falls back to 44100 (C++: sampleRate > 0 ? sampleRate : 44100)
        let d44 = hits(44100.0, &[0, 11025, 22050, 33075], 2646 * 2, 44100);
        assert_eq!(slices(&d44, &[], 0.0, &[], 0.25), slices(&d44, &[], 44100.0, &[], 0.25));
    }
}
