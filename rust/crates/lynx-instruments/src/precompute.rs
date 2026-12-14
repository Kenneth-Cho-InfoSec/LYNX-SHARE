//! Port of `src/core/SamplePrecompute.h`: FL's Sampler "Precomputed effects".
//!
//! The played region is cut out of the sample and processed once, in FL's order:
//! region crop with a declick at each cut edge, ping-pong loop, reverse, the
//! legacy effects (stereo delay, pogo, ring modulation, low-pass, fades, boost,
//! clip, EQ), fade stereo, remove DC, reverse polarity, normalize, loop
//! crossfade, swap stereo, the legacy reverbs and trim.
//!
//! `lynx-core` already has the settings (`SamplerSettings`, `SamplePrecompute`).
//! This module is the processing itself; it works on the decoded [`SampleData`]
//! on the message thread, as the C++ does.

use std::f64::consts::PI;

use lynx_core::song::{SamplePrecompute, SamplerSettings};

use crate::sample::SampleData;

/// FL's region declick (`FUN_006a0760`): from the edge's first non-zero frame
/// inward over `len` frames, a one-pole follower whose coefficient sweeps from
/// `2/rate` to 1 is subtracted, and the last `round(rate·0.001)` frames before
/// the edge get a raised-cosine window. `x` walks from the edge inward with `step`.
pub fn declick_edge(x: &mut [f32], frames: i64, step: i64, mut len: i32, rate: f64) {
    if frames <= 0 || step == 0 || len <= 0 || x.is_empty() {
        return;
    }
    let origin = if step < 0 { x.len() as i64 - 1 } else { 0 };
    let index = |i: i64| (origin + i * step) as usize;
    let mut skip = 0i64;
    while skip < frames && x[index(skip)] == 0.0 {
        skip += 1;
    }
    let avail = frames - skip;
    if avail < len as i64 {
        len = avail.max(0) as i32;
    }
    if len <= 0 {
        return;
    }
    let mut p = skip + len as i64 - 1;
    let k0 = 22050.0f64.ln() / len as f64;
    let m = (rate * 0.001).round_ties_even().min(len as f64) as i64;
    let window_from = len as i64 - m;
    let mut follow = 0.0f64;
    let mut window = 1.0f64;
    for k in 1..=len as i64 {
        let c = (2.0 / rate * (k as f64 * k0).exp()).min(1.0);
        let at = index(p);
        follow += c * (x[at] as f64 - follow);
        if k > window_from {
            window = (((k - window_from) as f64 / (m + 1) as f64 * PI).cos() + 1.0) * 0.5;
        }
        x[at] = ((x[at] as f64 - follow) * window) as f32;
        p -= 1;
    }
}

/// FL's 16384-entry sine table (`FUN_009cdfc0`): `sin(2π·k/16384)` as floats.
pub fn sine_table() -> Vec<f32> {
    (0..16384)
        .map(|k| (k as f64 * 2.0 * PI / 16384.0).sin() as f32)
        .collect()
}

/// Step 6 of FL's precompute on one channel: pogo, ring modulation, the
/// resonant low-pass, fade in / out, boost and clip; then the EQ.
pub fn legacy_chain(x: &mut [f32], channel: i32, p: &SamplePrecompute, d0: f64) {
    let n = x.len() as i64;
    if n == 0 {
        return;
    }
    let last = (n - 1) as i32;
    let pogo = p.pogo != 256;
    let ring = (p.ring_mix as f32 * (1.0 / 256.0)) as f64;
    let lowpass = p.cutoff < 1024 || p.resonance > 0;
    let any = pogo || ring != 0.0 || lowpass || p.fade_in > 0 || p.fade_out > 0 || p.boost > 0 || p.clip;
    if any {
        let src = if pogo { x.to_vec() } else { Vec::new() };
        let k = (p.pogo - 256).abs() as f32 / 256.0;
        let ring_step = ((p.ring_freq + 8) as f64 * 0x4000 as f64 * d0) / 5760.0;
        let mut phase = ((channel & 0x3ffff) << 12) as f64;
        let sine = sine_table();
        let ln601 = 601.0f64.ln() as f32;
        let cut = p.cutoff as f32 / 1024.0;
        let f = ((((cut * ln601) as f64).exp() - 1.0) * (1.0 / 600.0) as f64) as f32 as f64 * d0;
        let r = (1024 - p.resonance) as f32 / 1024.0;
        let q = 1.0 - ((((r * ln601) as f64).exp() - 1.0) * (1.0 / 600.0) as f64) as f32;
        let mut v = 0.0f64;
        let mut y = 0.0f64;
        let fade_step = 1.0 / last.max(1) as f64 / 256.0;
        let boost = p.boost as f32 / 16.0 + 1.0;
        let at = |i: i64| -> f32 {
            if i >= 0 && i < n {
                src[i as usize]
            } else {
                0.0
            }
        };
        for i in 0..x.len() {
            let mut e = x[i];
            if pogo {
                let fi = i as f64 / last.max(1) as f64;
                let mut b = if p.pogo < 256 {
                    last as f64 + (fi - 1.0).asin() * last as f64 * 0.6366197723675814
                } else {
                    (fi * std::f64::consts::FRAC_PI_2).sin() * last as f64
                };
                b = i as f32 as f64 * (1.0 - k) as f64 + b * k as f64;
                let bi = b as i64;
                let t = (b - bi as f64) as f32;
                let ym1 = if bi < 1 { 0.0 } else { at(bi - 1) };
                let y0 = at(bi);
                let y1 = at(bi + 1);
                let y2 = at(bi + 2);
                let c3 = (((y0 - y1) * 3.0 - ym1) + y2) * 0.5;
                let c2 = (y1 * 2.0 + ym1) - (y0 * 5.0 + y2) * 0.5;
                let c1 = (y1 - ym1) * 0.5;
                e = y0 + ((c3 * t + c2) * t + c1) * t;
            }
            if ring > 0.0 {
                let m = (sine[phase as i64 as usize] as f64 * e as f64) * ring;
                phase += ring_step;
                while phase >= 16384.0 {
                    phase -= 16384.0;
                }
                e = (m + e as f64 * (1.0 - ring)) as f32;
            }
            if lowpass {
                v += (e as f64 - y) * f;
                y += v;
                v *= q as f64;
                e = y as f32;
            }
            if p.fade_in > 0 {
                let g = (1.0 - fade_step * (last - i as i32) as f64 * p.fade_in as f64) as f32;
                e = if g <= 0.0 { 0.0 } else { e * g };
            }
            if p.fade_out > 0 {
                let g = (1.0 - i as f64 * fade_step * p.fade_out as f64) as f32;
                e = if g <= 0.0 { 0.0 } else { e * g };
            }
            if p.boost > 0 {
                e *= boost;
            }
            if p.clip {
                e = e.clamp(-1.0, 1.0);
            }
            x[i] = e;
        }
    }
    // the EQ (FL's FX, after the loop): y = x + y₋₁ · k, k = (v·192/256 − 96) / 128
    if p.eq != 128 {
        let k = (((p.eq as u32 * 192) >> 8) as i32 - 96) as f32 / 128.0;
        let mut prev = 0.0f32;
        for e in x.iter_mut() {
            prev = *e + prev * k;
            *e = prev;
        }
    }
}

/// FL's delay line of the legacy reverb: `size − 1` stereo frames (at least
/// one); a push returns what went in that many pushes before.
pub struct ReverbDelay {
    pub buf: Vec<f32>,
    pub pos: usize,
    pub out: [f32; 2],
}

impl ReverbDelay {
    pub fn new(size: i32) -> Self {
        Self { buf: vec![0.0; (size.max(1) as usize - 1) * 2], pos: 0, out: [0.0; 2] }
    }

    pub fn push(&mut self, input: [f32; 2]) {
        self.out[0] = self.buf[self.pos * 2];
        self.out[1] = self.buf[self.pos * 2 + 1];
        self.buf[self.pos * 2] = input[0];
        self.buf[self.pos * 2 + 1] = input[1];
        self.pos += 1;
        if self.pos * 2 >= self.buf.len() {
            self.pos = 0;
        }
    }
}

/// FL's comb feedback for a delay of `size` frames and a decay of `seconds`
/// (to −60 dB): `10^(−3·size / (seconds·44100))`.
pub fn comb_gain(size: i32, seconds: f64) -> f64 {
    let e = (size as f64 * -3.0 / (seconds * 44100.0)) as f32;
    if e == 0.0 {
        return 1.0;
    }
    (e as f64 * 10.0f64.ln()).exp() as f32 as f64
}

/// FL's two legacy reverbs (`FUN_00a99270` type 0, `FUN_00a99730` type 1), on a
/// stereo sample that gets 22050 frames of silence appended first. Wet × 0.3
/// and dry × 0.7 (type 1: the wet path is mixed twice).
pub fn reverb(l: &mut Vec<f32>, r: &mut Vec<f32>, seconds: f64, kind: i32) {
    l.resize(l.len() + 22050, 0.0);
    r.resize(r.len() + 22050, 0.0);
    let n = l.len();
    if kind == 0 {
        const SIZES: [i32; 7] = [1777, 1847, 1993, 2137, 389, 127, 43];
        let mut d: Vec<ReverbDelay> = SIZES.iter().map(|z| ReverbDelay::new(*z)).collect();
        let g: [f64; 4] = std::array::from_fn(|c| comb_gain(SIZES[c], seconds));
        let mut h0 = [0.0f32; 2];
        let mut h1 = [0.0f32; 2];
        for i in 0..n {
            let input = [l[i], r[i]];
            let mut a = input;
            for k in 4..7 {
                let o = d[k].out;
                for ch in (0..2).rev() {
                    a[ch] += o[ch] * 0.7;
                }
                d[k].push(a);
                for ch in (0..2).rev() {
                    a[ch] = o[ch] - a[ch] * 0.7;
                }
            }
            let mut sum = [0.0f32; 2];
            for c in 0..4 {
                let mut y = [0.0f32; 2];
                for ch in (0..2).rev() {
                    y[ch] = (a[ch] as f64 + g[c] * d[c].out[ch] as f64) as f32;
                    sum[ch] += y[ch];
                }
                d[c].push(y);
            }
            let h2 = h1;
            h1 = h0;
            h0 = sum;
            for ch in 0..2 {
                let w = h1[ch] * 0.5 + (h0[ch] + h2[ch]) * 0.25;
                let out = w * 0.3 + input[ch] * 0.7;
                if ch == 0 {
                    l[i] = out;
                } else {
                    r[i] = out;
                }
            }
        }
        return;
    }
    const SIZES: [i32; 12] = [2467, 2767, 3217, 3533, 3877, 4127, 599, 197, 67, 101, 97, 79];
    let mut d: Vec<ReverbDelay> = SIZES.iter().map(|z| ReverbDelay::new(*z)).collect();
    let g: [f64; 6] = std::array::from_fn(|c| comb_gain(SIZES[c], seconds));
    let mut lp = [0.0f32; 2];
    let mut stale10 = [0.0f32; 2];
    let mut stale11 = [0.0f32; 2];
    for i in 0..n {
        let input = [l[i], r[i]];
        let mut sum = [0.0f32; 2];
        for c in 0..6 {
            let mut y = [0.0f32; 2];
            for ch in (0..2).rev() {
                y[ch] = (input[ch] as f64 + g[c] * d[c].out[ch] as f64) as f32;
                sum[ch] += y[ch];
            }
            d[c].push(y);
        }
        for k in 6..9 {
            let o = d[k].out;
            for ch in (0..2).rev() {
                sum[ch] += o[ch] * 0.7;
            }
            d[k].push(sum);
            for ch in (0..2).rev() {
                sum[ch] = o[ch] - sum[ch] * 0.7;
            }
        }
        for ch in (0..2).rev() {
            lp[ch] = lp[ch] * 0.7 + sum[ch] * 0.3;
        }
        let mut a = [0.0f32; 2];
        {
            let o = d[9].out;
            a[1] = o[1] * 0.7 + lp[1];
            a[0] = o[0] * 0.7 + lp[0];
            d[9].push(a);
            a[1] = o[1] - a[1] * 0.7;
            a[0] = o[0] - a[0] * 0.7;
        }
        let mut wet = [0.0f32; 2];
        {
            let o = d[10].out[0];
            stale10[0] = o * 0.7 + a[0];
            d[10].push(stale10);
            wet[0] = (o - stale10[0] * 0.7) * 0.3;
        }
        {
            let o = d[11].out[1];
            stale11[1] = o * 0.7 + a[1];
            d[11].push(stale11);
            wet[1] = (o - stale11[1] * 0.7) * 0.3;
        }
        l[i] = wet[0] * 0.3 + input[0] * 0.7;
        r[i] = wet[1] * 0.3 + input[1] * 0.7;
    }
}

/// The loop a channel plays, in file frames `[start, end)` (−1 = none).
pub fn loop_of(input: &SampleData, s: &SamplerSettings) -> (i64, i64) {
    if s.has_loop_override() {
        let last = input.frames() as i64 - 1;
        let a = s.loop_start.clamp(0, last.max(0));
        let b = s.loop_end.clamp(a, last.max(0));
        (a, b + 1)
    } else {
        (input.loop_start, input.loop_end)
    }
}

/// Whether a channel's sample goes through the precompute: any effect on, or
/// (an FL sampler channel, which FL crops with declicked edges) a region
/// narrower than the file.
pub fn needed(s: &SamplerSettings) -> bool {
    let region = s.region_start.min(s.region_end) > 0.0 || s.region_end < 1.0;
    s.precompute.any() || (region && !s.fl_channel.is_empty()) || (s.has_loop_override() && s.use_loop_points)
}

/// The processed region of `input`. `None` when nothing is to be done.
pub fn apply(input: &SampleData, s: &SamplerSettings) -> Option<SampleData> {
    let frames = input.frames() as i64;
    if frames < 2 || !needed(s) {
        return None;
    }
    let p = &s.precompute;
    let rate = if input.sample_rate > 0.0 { input.sample_rate } else { 44100.0 };

    // 1. the region: s0 = round(start·(N−1)), s1 = s0 + round(end'·(1−start)·(N−1));
    // regions shorter than 41 frames grow by 41
    let start = s.region_start.min(s.region_end).clamp(0.0, 1.0) as f64;
    let end = s.region_end.clamp(0.0, 1.0) as f64;
    let total = (frames - 1) as f64;
    let mut s0 = (start * total).round_ties_even() as i64;
    let mut s1 = (frames - 1).min(s0 + ((end - start).max(0.0) * total).round_ties_even() as i64);
    if s1 - s0 < 41 {
        if s0 < frames - 42 {
            s1 = (frames - 1).min(s1 + 41);
        } else {
            s0 = 0.max(s0 - 41);
        }
    }
    let n0 = s1 - s0 + 1;
    let mut stereo = input.is_stereo();
    let mut ch = [Vec::<f32>::new(), Vec::<f32>::new()];
    ch[0].extend_from_slice(&input.left_data()[s0 as usize..(s0 + n0) as usize]);
    if stereo {
        ch[1].extend_from_slice(&input.right_data()[s0 as usize..(s0 + n0) as usize]);
    }
    let make_stereo = |ch: &mut [Vec<f32>; 2], stereo: &mut bool| {
        if !*stereo {
            ch[1] = ch[0].clone();
            *stereo = true;
        }
    };
    let d0 = 44100.0 / rate;

    let mut ls = -1i64;
    let mut le = -1i64;
    let (file_loop_start, file_loop_end) = loop_of(input, s);
    if s.use_loop_points && file_loop_start >= 0 && file_loop_end > file_loop_start + 1 && file_loop_start >= s0 && file_loop_end - 1 <= s1 {
        ls = file_loop_start - s0;
        le = file_loop_end - 1 - s0;
    }

    // the region's cut edges: declick in 0.5 ms, out 4 ms
    if start > 0.0 {
        for c in 0..if stereo { 2 } else { 1 } {
            let n = ch[c].len() as i64;
            declick_edge(&mut ch[c], n, 1, (rate * 0.005 * 0.1).round_ties_even() as i32, rate);
        }
    }
    if end < 1.0 {
        for c in 0..if stereo { 2 } else { 1 } {
            let n = ch[c].len() as i64;
            declick_edge(&mut ch[c], n, -1, (rate * 0.04 * 0.1).round_ties_even() as i32, rate);
        }
    }

    // 3. ping pong: the loop's frames le−1 … ls+1 go after its end, reversed
    if p.ping_pong && ls >= 0 && ls + 1 < le {
        let extra = le - ls - 1;
        for c in 0..if stereo { 2 } else { 1 } {
            let x = &ch[c];
            let mut y = Vec::with_capacity(x.len() + extra as usize);
            y.extend_from_slice(&x[..=(le as usize)]);
            let mut k = le - 1;
            while k > ls {
                y.push(x[k as usize]);
                k -= 1;
            }
            y.extend_from_slice(&x[(le as usize + 1)..]);
            ch[c] = y;
        }
        le += extra;
    }

    // 4. legacy stereo delay
    if p.stereo_delay != 2048 && ch[0].len() > 3 {
        make_stereo(&mut ch, &mut stereo);
        let d = ((p.stereo_delay - 2048).abs() as f64 / d0).round_ties_even() as usize;
        let (late, early) = if p.stereo_delay < 2048 { (1, 0) } else { (0, 1) };
        ch[late].splice(0..0, std::iter::repeat(0.0).take(d));
        ch[early].resize(ch[early].len() + d, 0.0);
    }

    // the effects run in playback order: reverse here and back at the end
    let n = ch[0].len() as i64;
    if s.reverse {
        for c in 0..if stereo { 2 } else { 1 } {
            ch[c].reverse();
        }
        if ls >= 0 {
            let (a, b) = (ls, le);
            ls = n - 1 - b;
            le = n - 1 - a;
        }
    }

    // 6. legacy chain per channel, then the EQ
    if n > 3 {
        legacy_chain(&mut ch[0], 0, p, d0);
        if stereo {
            legacy_chain(&mut ch[1], 1, p, d0);
        }
    }
    if p.fade_stereo {
        make_stereo(&mut ch, &mut stereo);
    }
    // fade stereo: left × cos(i·π/2/(N−1)), right × cos((N−1−i)·π/2/(N−1))
    if p.fade_stereo && n > 1 {
        let a = std::f64::consts::FRAC_PI_2 / (n - 1) as f64;
        for i in 0..n {
            ch[0][i as usize] = (ch[0][i as usize] as f64 * (i as f64 * a).cos()) as f32;
            ch[1][i as usize] = (ch[1][i as usize] as f64 * ((n - 1 - i) as f64 * a).cos()) as f32;
        }
    }
    // remove DC
    if p.remove_dc {
        for c in 0..if stereo { 2 } else { 1 } {
            let mean = ch[c].iter().map(|v| *v as f64).sum::<f64>() / ch[c].len() as f64;
            for v in &mut ch[c] {
                *v = (*v as f64 - mean) as f32;
            }
        }
    }
    if p.reverse_polarity {
        for c in 0..if stereo { 2 } else { 1 } {
            for v in &mut ch[c] {
                *v = -*v;
            }
        }
    }
    // normalize: × 1 / the peak of both channels
    if p.normalize {
        let mut peak = 0.0f32;
        for c in 0..if stereo { 2 } else { 1 } {
            for v in &ch[c] {
                peak = peak.max(v.abs());
            }
        }
        if peak > 0.0 {
            let g = 1.0 / peak;
            for c in 0..if stereo { 2 } else { 1 } {
                for v in &mut ch[c] {
                    *v *= g;
                }
            }
        }
    }
    // loop crossfade
    if p.crossfade > 0 {
        if ls < 0 {
            ls = 0;
            le = n - 1;
        }
        let c = ((le - ls + 1) * p.crossfade as i64) / 2048;
        if c > 0 {
            let from = le - c + 1;
            let step = 1.0 / c as f64;
            for chn in 0..if stereo { 2 } else { 1 } {
                for k in 0..c {
                    let a = k as f64 * step;
                    let i = (from + k) as usize;
                    ch[chn][i] = (ch[chn][i] as f64 * (1.0 - a) + ch[chn][(ls + k) as usize] as f64 * a) as f32;
                }
            }
            ls += c;
        }
    }
    // 7. swap stereo
    if p.swap_stereo && stereo {
        ch.swap(0, 1);
    }

    // 8. legacy reverb: stereo, 22050 frames of tail, then the tail's end below 1/512 is cut
    if p.reverb != 0 && n > 3 {
        make_stereo(&mut ch, &mut stereo);
        let (l, r) = ch.split_at_mut(1);
        reverb(&mut l[0], &mut r[0], (p.reverb as f32 / 256.0) as f64, p.reverb_type);
        let mut keep = ch[0].len() as i64;
        let floor = 1.max(if ls >= 0 { le } else { 1 });
        while keep > floor && ch[0][keep as usize - 1].abs() < 0.001953125 && ch[1][keep as usize - 1].abs() < 0.001953125 {
            keep -= 1;
        }
        ch[0].truncate(keep as usize);
        ch[1].truncate(keep as usize);
    }
    let n_out = ch[0].len() as i64;

    // 9. trim
    let mut t0 = 0i64;
    let mut t1 = n_out - 1;
    if p.trim > 0 {
        let threshold = p.trim as f32 * 3.0517578e-05;
        let level = |i: i64| {
            let mut a = ch[0][i as usize].abs();
            if stereo {
                a = a.max(ch[1][i as usize].abs());
            }
            a
        };
        let first_limit = if ls >= 0 { ls } else { n_out - 1 };
        while t0 < first_limit && level(t0) < threshold {
            t0 += 1;
        }
        let last_limit = if ls >= 0 { le } else { t0 };
        while t1 > last_limit && level(t1) < threshold {
            t1 -= 1;
        }
    }

    if s.reverse {
        for c in 0..if stereo { 2 } else { 1 } {
            ch[c].reverse();
        }
        let (a, b) = (t0, t1);
        t0 = n_out - 1 - b;
        t1 = n_out - 1 - a;
        if ls >= 0 {
            let (a, b) = (ls, le);
            ls = n_out - 1 - b;
            le = n_out - 1 - a;
        }
    }

    let mut out = SampleData::new();
    out.sample_rate = input.sample_rate;
    out.left = ch[0][t0 as usize..=(t1 as usize)].to_vec();
    if stereo {
        out.right = ch[1][t0 as usize..=(t1 as usize)].to_vec();
    }
    if ls >= 0 && ls >= t0 && le <= t1 && le > ls {
        out.loop_start = ls - t0;
        out.loop_end = le - t0 + 1;
    }
    out.acid_beats = input.acid_beats;
    out.cropped = true;
    let span = 1.max(n0 - 1);
    out.crop_from = (((s0 + t0.min(n0 - 1)) as f64) / total).clamp(0.0, 1.0);
    out.crop_to = (((s0 + t1.min(span)) as f64) / total).clamp(out.crop_from, 1.0);
    let _ = n;
    Some(out)
}

/// What of the file a channel plays, in file frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayedSpan {
    pub first: i64,
    pub frames: i64,
}

/// The span from the length alone, when no precomputed effect is needed.
pub fn played_span_of_length(frames: i64, s: &SamplerSettings, whole_region: bool) -> Option<PlayedSpan> {
    if frames < 2 {
        return Some(PlayedSpan { first: 0, frames });
    }
    let mut settings = s.clone();
    if whole_region {
        settings.region_start = 0.0;
        settings.region_end = 1.0;
    }
    if needed(&settings) {
        return None;
    }
    let start = settings.region_start.min(settings.region_end).clamp(0.0, 1.0) as f64;
    let end = settings.region_end.clamp(0.0, 1.0) as f64;
    let total = (frames - 1) as f64;
    let t0 = (start * total).round_ties_even() as i64;
    let t1 = (frames - 1).min(t0 + ((end - start).max(0.0) * total).round_ties_even() as i64);
    Some(PlayedSpan { first: t0, frames: 1.max(t1 - t0 + 1) })
}

/// The span of the file the channel plays, after its precomputed effects.
pub fn played_span(input: &SampleData, s: &SamplerSettings, whole_region: bool) -> PlayedSpan {
    let frames = input.frames() as i64;
    if frames < 2 {
        return PlayedSpan { first: 0, frames };
    }
    let mut settings = s.clone();
    if whole_region {
        settings.region_start = 0.0;
        settings.region_end = 1.0;
    }
    if needed(&settings) {
        if let Some(processed) = apply(input, &settings) {
            return PlayedSpan {
                first: (processed.crop_from * (frames - 1) as f64).round_ties_even() as i64,
                frames: 1.max(processed.frames() as i64),
            };
        }
        return PlayedSpan { first: 0, frames };
    }
    played_span_of_length(frames, &settings, false).unwrap()
}

/// The frames TIME stretches to the channel's length.
pub fn stretched_frames(input: &SampleData, s: &SamplerSettings, whole_region: bool) -> i64 {
    played_span(input, s, whole_region).frames
}
