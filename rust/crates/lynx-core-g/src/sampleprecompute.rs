//! FL Studio's Sampler "Precomputed effects": the played region is cut out of the file and processed once, in FL's
//! order. Port of `core/SamplePrecompute.h`.
//!
//! docs/analise/REA_rodada167h.md §2, from FLEngine's FUN_00ff0db0: region crop with a declick at each cut edge, ping
//! pong loop, reverse, fade in / fade out, fade stereo, remove DC, reverse polarity, normalize, loop crossfade, swap
//! stereo, trim. The result is a new `SampleData` holding only that region. The legacy effects (REA_rodada167l §1):
//! stereo delay before the reverse; pogo, ring modulation, low-pass, boost and clip with the fades; the EQ after them;
//! the reverb after swap stereo.
//!
//! `SampleData` comes from `lynx-engine`; it stores `crop_from` / `crop_to` as frame indices (`i64`), so this port
//! keeps frame indices there where the C++ kept fractions of the file.

use std::sync::{Arc, Mutex, OnceLock, Weak};

use lynx_core::song::{SamplePrecompute, SamplerSettings};
use lynx_engine::time_stretch::SampleData;

// FL's region declick (FUN_006a0760): from the edge's first non-zero frame inward over `len` frames, a one-pole
// follower whose coefficient sweeps from 2/rate·1 Hz up to 1 (22050^(k/len)) is subtracted from the signal, and the
// last round(rate·0.001) frames before the edge get a raised-cosine window. `x` walks from the edge inward with `step`.
pub fn declick_edge(x: &mut [f32], start: usize, step: isize, frames: i64, mut len: i64, rate: f64) {
    let mut skip: i64 = 0;
    while skip < frames {
        let at = start as i64 + skip * step as i64;
        if at < 0 || at as usize >= x.len() || x[at as usize] != 0.0 {
            break;
        }
        skip += 1;
    }
    let avail = frames - skip;
    if avail < len {
        len = avail;
    }
    if len <= 0 {
        return;
    }
    let base = start as i64 + skip * step as i64;
    let mut p = base + step as i64 * (len - 1);
    let k0 = (22050.0f64).ln() / len as f64; // (FL: ln 22050 / (ln 2 · len) · ln 2)
    let m = ((rate * 0.001).round_ties_even() as i64).min(len);
    let window_from = len - m;
    let mut follow = 0.0f64;
    let mut window = 1.0f64;
    let mut k = 1i64;
    while k <= len {
        let c = (1.0f64).min(2.0 / rate * ((k as f64) * k0).exp());
        follow += c * (x[p as usize] as f64 - follow);
        if k > window_from {
            window = (((k - window_from) as f64 * (1.0 / (m + 1) as f64) * std::f64::consts::PI).cos() + 1.0) * 0.5;
        }
        x[p as usize] = ((x[p as usize] as f64 - follow) * window) as f32;
        p -= step as i64;
        k += 1;
    }
}

// FL's 16384-entry sine table (FUN_009cdfc0): sin(2π·k/16384) as floats.
pub fn sine_table() -> &'static [f32] {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..16384).map(|k| ((k * 2) as f64 * std::f64::consts::PI / 16384.0).sin() as f32).collect()
    })
}

// Step 6 of FL's precompute on one channel (`channel` 0 / 1: the ring modulator's phase starts a quarter turn later on
// the second one). REA_rodada167l §1: FUN_00ff0db0 with the constants 1/128, 1/256, 1/1024, 1/600 and ln 601.
fn legacy_chain(x: &mut [f32], channel: i32, p: &SamplePrecompute, d0: f64) {
    let n = x.len() as i64;
    let last = (n - 1) as i32;
    let pogo = p.pogo != 256;
    let ring = p.ring_mix as f32 * (1.0 / 256.0);
    let ring = ring as f64;
    let lowpass = p.cutoff < 1024 || p.resonance > 0;
    let any = pogo || ring != 0.0 || lowpass || p.fade_in > 0 || p.fade_out > 0 || p.boost > 0 || p.clip;
    if any {
        let src: Vec<f32> = if pogo { x.to_vec() } else { Vec::new() };
        let k = (p.pogo - 256).abs() as f32 / 256.0;
        let ring_step = ((p.ring_freq + 8) * 0x4000) as f64 * d0 / 5760.0;
        let mut phase = ((channel & 0x3ffff) << 12) as f64;
        let sine = sine_table();
        let ln601 = (601.0f64).ln() as f32;
        let cut = p.cutoff as f32 * (1.0 / 1024.0);
        let f = ((((cut * ln601) as f64).exp() - 1.0) * (1.0f32 / 600.0) as f64) as f32;
        let f = (f as f64 * d0) as f32;
        let r = (1024 - p.resonance) as f32 * (1.0 / 1024.0);
        let q = 1.0f32 - ((((r * ln601) as f64).exp() - 1.0) * (1.0 / 600.0)) as f32;
        let mut v = 0.0f64;
        let mut y = 0.0f64;
        let fade_step = (1.0 / last.max(1) as f64) / 256.0;
        let boost = p.boost as f32 / 16.0 + 1.0;
        let at = |i: i64| -> f32 {
            if i >= 0 && i < n { src[i as usize] } else { 0.0 }
        };
        for i in 0..n {
            let mut e = x[i as usize];
            if pogo {
                let b: f64 = if p.pogo < 256 {
                    last as f64 + ((i as f64 / last as f64) - 1.0).asin() * last as f64 * 0.6366197723675814
                } else {
                    ((i as f64 / last as f64) * 1.5707963267948966).sin() * last as f64
                };
                let b = (i as f32 * (1.0 - k)) as f64 + b * k as f64;
                let fi = b as i64;
                let t = (b - fi as f64) as f32;
                let ym1 = if fi < 1 { 0.0 } else { at(fi - 1) };
                let y0 = at(fi);
                let y1 = at(fi + 1);
                let y2 = at(fi + 2);
                let c3 = (((y0 - y1) * 3.0 - ym1) + y2) * 0.5;
                let c2 = (y1 * 2.0 + ym1) - (y0 * 5.0 + y2) * 0.5;
                let c1 = (y1 - ym1) * 0.5;
                e = y0 + ((c3 * t + c2) * t + c1) * t;
            }
            if ring > 0.0 {
                let m = ((sine[phase as usize] * e) as f64 * ring) as f32;
                phase += ring_step;
                while phase >= 16384.0 {
                    phase -= 16384.0;
                }
                e = (m as f64 + e as f64 * (1.0 - ring)) as f32;
            }
            if lowpass {
                v += (e as f64 - y) * f as f64;
                y += v;
                v *= q as f64;
                e = y as f32;
            }
            if p.fade_in > 0 {
                let g = 1.0 - fade_step * (last as i64 - i) as f64 * p.fade_in as f64;
                e = if g <= 0.0 { 0.0 } else { e * g as f32 };
            }
            if p.fade_out > 0 {
                let g = 1.0 - i as f64 * fade_step * p.fade_out as f64;
                e = if g <= 0.0 { 0.0 } else { e * g as f32 };
            }
            if p.boost > 0 {
                e *= boost;
            }
            if p.clip {
                e = e.clamp(-1.0, 1.0);
            }
            x[i as usize] = e;
        }
    }
    // the EQ (FL's FX, after the loop): y = x + y₋₁ · k, k = (v·192/256 − 96) / 128
    if p.eq != 128 {
        let k = ((p.eq * 192) as u32 >> 8).wrapping_sub(96) as i32 as f32 * (1.0 / 128.0);
        let mut prev = 0.0f32;
        for e in x.iter_mut() {
            prev = *e + prev * k;
            *e = prev;
        }
    }
}

// FL's delay line of the legacy reverb (FUN_00a990f0 / FUN_00a99230): `size − 1` stereo frames (at least 1); a push
// returns what went in that many pushes before.
struct ReverbDelay {
    buf: Vec<f32>,
    pos: usize,
    out: [f32; 2],
}

impl ReverbDelay {
    fn new(size: i32) -> Self {
        Self { buf: vec![0.0; size.max(1) as usize * 2], pos: 0, out: [0.0; 2] }
    }

    fn push(&mut self, input: [f32; 2]) {
        self.out = [self.buf[self.pos * 2], self.buf[self.pos * 2 + 1]];
        self.buf[self.pos * 2] = input[0];
        self.buf[self.pos * 2 + 1] = input[1];
        self.pos += 1;
        if self.pos * 2 >= self.buf.len() {
            self.pos = 0;
        }
    }
}

// FL's comb feedback for a delay of `size` frames and a decay of `seconds` (to −60 dB): 10^(−3·size / (seconds·44100))
fn comb_gain(size: i32, seconds: f64) -> f64 {
    let e = (size * -3) as f64 / (seconds * 44100.0);
    let e = e as f32;
    if e == 0.0 {
        return 1.0;
    }
    ((e as f64 * 10.0f64.ln()).exp() as f32) as f64
}

// Step 8: FL's two legacy reverbs (FUN_00a99270 type 0, FUN_00a99730 type 1), on a stereo sample that gets 22050 frames
// of silence appended first. Wet × 0.3 and dry × 0.7 (type 1: the wet path is mixed twice).
fn reverb(l: &mut Vec<f32>, r: &mut Vec<f32>, seconds: f64, kind: i32) {
    l.resize(l.len() + 22050, 0.0);
    r.resize(r.len() + 22050, 0.0);
    let n = l.len();
    if kind == 0 {
        let sizes = [1777, 1847, 1993, 2137, 389, 127, 43];
        let mut d: Vec<ReverbDelay> = sizes.iter().map(|&z| ReverbDelay::new(z)).collect();
        let mut g = [0.0f64; 4];
        for c in 0..4 {
            g[c] = comb_gain(sizes[c], seconds);
        }
        let (mut h0, mut h1) = ([0.0f32; 2], [0.0f32; 2]); // the last two comb sums (newest first)
        for i in 0..n {
            let input = [l[i], r[i]];
            let mut a = [input[0], input[1]];
            for k in 4..7 {
                // three allpasses
                let o = [d[k].out[0], d[k].out[1]];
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
                // four combs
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
                if ch == 0 {
                    l[i] = w * 0.3 + input[0] * 0.7;
                } else {
                    r[i] = w * 0.3 + input[1] * 0.7;
                }
            }
        }
        return;
    }
    let sizes = [2467, 2767, 3217, 3533, 3877, 4127, 599, 197, 67, 101, 97, 79];
    let mut d: Vec<ReverbDelay> = sizes.iter().map(|&z| ReverbDelay::new(z)).collect();
    let mut g = [0.0f64; 6];
    for c in 0..6 {
        g[c] = comb_gain(sizes[c], seconds);
    }
    let mut lp = [0.0f32; 2]; // a one-pole low-pass on the diffused sum
    let mut stale10 = [0.0f32; 2]; // the unused halves of the last two allpasses' inputs (FL leaves them as they were)
    let mut stale11 = [0.0f32; 2];
    for i in 0..n {
        let input = [l[i], r[i]];
        let mut sum = [0.0f32; 2];
        for c in 0..6 {
            // six combs
            let mut y = [0.0f32; 2];
            for ch in (0..2).rev() {
                y[ch] = (input[ch] as f64 + g[c] * d[c].out[ch] as f64) as f32;
                sum[ch] += y[ch];
            }
            d[c].push(y);
        }
        for k in 6..9 {
            // three allpasses on the sum
            let o = [d[k].out[0], d[k].out[1]];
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
            let o = [d[9].out[0], d[9].out[1]];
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

/// The loop a channel plays, in file frames `[start, end)` (−1 = none): the loop points of its Playback START / END
/// knobs (FL's LoopStartWheel / LoopEndWheel, kept inclusive like FL's, REA round 190dh) or else the file's own loop.
pub fn loop_of(input: &SampleData, s: &SamplerSettings) -> (i64, i64) {
    if s.has_loop_override() {
        let last = input.frames() - 1;
        let a = s.loop_start.clamp(0, last.max(0));
        let b = s.loop_end.clamp(a, last.max(0));
        (a, b + 1)
    } else {
        (input.loop_start, input.loop_end)
    }
}

/// Whether a channel's sample goes through the precompute: any effect on, or (an FL sampler channel, which FL crops
/// with declicked edges) a region narrower than the file.
pub fn needed(s: &SamplerSettings) -> bool {
    let region = s.region_start.min(s.region_end) > 0.0 || s.region_end < 1.0;
    // (round 190dh: loop points set with the Playback START / END knobs replace the file's loop here)
    s.precompute.any() || (region && !s.fl_channel.is_empty()) || (s.has_loop_override() && s.use_loop_points)
}

/// The processed region of `input` (see the module comment). None when nothing is to be done.
pub fn apply(input: &SampleData, s: &SamplerSettings) -> Option<SampleData> {
    let frames = input.frames();
    if frames < 2 || !needed(s) {
        return None;
    }
    let p = &s.precompute;
    let rate = if input.sample_rate > 0.0 { input.sample_rate } else { 44100.0 };

    // 1. the region (FL: s0 = round(start·(N−1)), s1 = s0 + round(end'·(1−start)·(N−1)) with FL's relative end' —
    // LYNX's End knob is absolute, end − start is the same span); regions shorter than 41 frames grow by 41
    // (FUN_00ff0db0)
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
    let mut stereo = input.is_stereo(); // fade stereo, the stereo delay and the reverb make a mono sample stereo
    let mut l: Vec<f32> = input.left[s0 as usize..(s0 + n0) as usize].to_vec();
    let mut r: Vec<f32> =
        if stereo { input.right[s0 as usize..(s0 + n0) as usize].to_vec() } else { Vec::new() };
    // FL's rate factor for the legacy effects: 44100 / the sample's rate
    let d0 = 44100.0 / rate;

    let mut ls: i64 = -1; // the loop, inclusive frames (SampleData's end is exclusive)
    let mut le: i64 = -1;
    let (file_loop_start, file_loop_end) = loop_of(input, s);
    if s.use_loop_points && file_loop_start >= 0 && file_loop_end > file_loop_start + 1 && file_loop_start >= s0 && file_loop_end - 1 <= s1 {
        ls = file_loop_start - s0;
        le = file_loop_end - 1 - s0;
    }

    // the region's cut edges: declick in 0.5 ms, out 4 ms (FUN_00699ca0 / FUN_006a09b0: rate · 0.005 / 0.04 · 0.1)
    let in_len = (rate * 0.005 * 0.1).round_ties_even() as i64;
    let out_len = (rate * 0.04 * 0.1).round_ties_even() as i64;
    if start > 0.0 {
        let n = l.len();
        declick_edge(&mut l, 0, 1, n as i64, in_len, rate);
        if stereo {
            let n = r.len();
            declick_edge(&mut r, 0, 1, n as i64, in_len, rate);
        }
    }
    if end < 1.0 {
        let n = l.len();
        declick_edge(&mut l, n - 1, -1, n as i64, out_len, rate);
        if stereo {
            let n = r.len();
            declick_edge(&mut r, n - 1, -1, n as i64, out_len, rate);
        }
    }

    // 3. ping pong: the loop's frames le−1 … ls+1 go after its end, reversed; the loop end follows
    if p.ping_pong && ls >= 0 && ls + 1 < le {
        let extra = le - ls - 1;
        let bounce = |x: &mut Vec<f32>| {
            let mut y = Vec::with_capacity(x.len() + extra as usize);
            y.extend_from_slice(&x[..=(le as usize)]);
            for k in ((ls + 1)..le).rev() {
                y.push(x[k as usize]);
            }
            y.extend_from_slice(&x[le as usize + 1..]);
            *x = y;
        };
        bounce(&mut l);
        if stereo {
            bounce(&mut r);
        }
        le += extra;
    }

    // 4. legacy stereo delay (FL: a stereo copy N + d frames long, d = round(|v − 2048| / d0); below 2048 the right
    // channel starts d frames later, above it the left one)
    if p.stereo_delay != 2048 && l.len() > 3 {
        if !stereo {
            r = l.clone();
            stereo = true;
        }
        let d = ((p.stereo_delay - 2048).abs() as f64 / d0).round_ties_even() as usize;
        let (late, early) = if p.stereo_delay < 2048 { (&mut r, &mut l) } else { (&mut l, &mut r) };
        late.splice(0..0, std::iter::repeat(0.0f32).take(d));
        early.resize(early.len() + d, 0.0);
    }

    // the effects run in playback order: a reversed sample is reversed here, and back at the end (the voice reads it
    // backwards as before)
    let n = l.len() as i64;
    if s.reverse {
        l.reverse();
        if stereo {
            r.reverse();
        }
        if ls >= 0 {
            let a = n - 1 - le;
            let b = n - 1 - ls;
            ls = a;
            le = b;
        }
    }

    // 6. per channel and frame, in FL's order: pogo (FL's FX3: a warp of the read position, 4-point interpolation),
    // ring modulation, the resonant low-pass, fade in / fade out (gains 1 − (N−1−i)·a/(256·(N−1)) and
    // 1 − i·b/(256·(N−1)), floored at 0), boost × (1 + v/16), clip to ±1; then the EQ (FL's FX: a one-pole feedback)
    if n > 3 {
        legacy_chain(&mut l, 0, p, d0);
        if stereo {
            legacy_chain(&mut r, 1, p, d0);
        }
    }
    if p.fade_stereo && !stereo {
        r = l.clone();
        stereo = true;
    }
    // fade stereo: left × cos(i·π/2/(N−1)), right × cos((N−1−i)·π/2/(N−1))
    if p.fade_stereo && n > 1 {
        let a = 1.5707963267948966 / (n - 1) as f64;
        for i in 0..n {
            l[i as usize] = (l[i as usize] as f64 * (i as f64 * a).cos()) as f32;
            r[i as usize] = (r[i as usize] as f64 * ((n - 1 - i) as f64 * a).cos()) as f32;
        }
    }
    // remove DC: each channel minus its mean
    if p.remove_dc {
        let remove = |x: &mut Vec<f32>| {
            let sum: f64 = x.iter().map(|&v| v as f64).sum();
            let mean = sum / x.len() as f64;
            for v in x.iter_mut() {
                *v = (*v as f64 - mean) as f32;
            }
        };
        remove(&mut l);
        if stereo {
            remove(&mut r);
        }
    }
    if p.reverse_polarity {
        let flip = |x: &mut Vec<f32>| x.iter_mut().for_each(|v| *v = -*v);
        flip(&mut l);
        if stereo {
            flip(&mut r);
        }
    }
    // normalize: × 1 / the peak of both channels
    if p.normalize {
        let mut peak = 0.0f32;
        for v in l.iter().chain(r.iter()) {
            peak = peak.max(v.abs());
        }
        if peak > 0.0 {
            let g = 1.0 / peak;
            l.iter_mut().for_each(|v| *v *= g);
            if stereo {
                r.iter_mut().for_each(|v| *v *= g);
            }
        }
    }
    // loop crossfade: the loop's last c frames blend into its first ones (c = loop length · x / 2048), the loop start
    // moves past them; without a loop the whole sample becomes the loop first
    if p.crossfade > 0 {
        if ls < 0 {
            ls = 0;
            le = n - 1;
        }
        let c = (le - ls + 1) * p.crossfade as i64 / 2048;
        if c > 0 {
            let from = le - c + 1;
            let step = 1.0 / c as f64;
            let blend = |x: &mut Vec<f32>| {
                for k in 0..c {
                    let a = k as f64 * step;
                    x[(from + k) as usize] =
                        (x[(from + k) as usize] as f64 * (1.0 - a) + x[(ls + k) as usize] as f64 * a) as f32;
                }
            };
            blend(&mut l);
            if stereo {
                blend(&mut r);
            }
            ls += c;
        }
    }
    // 7. swap stereo
    if p.swap_stereo && stereo {
        std::mem::swap(&mut l, &mut r);
    }

    // 8. legacy reverb: stereo, 22050 frames of tail, then the tail's end below 1/512 is cut (down to the loop end)
    if p.reverb != 0 && n > 3 {
        if !stereo {
            r = l.clone();
            stereo = true;
        }
        reverb(&mut l, &mut r, (p.reverb as f32 * (1.0f32 / 256.0f32)) as f64, p.reverb_type);
        let mut keep = l.len();
        let floor = 1.max(if ls >= 0 { le } else { 1 });
        while keep as i64 > floor && l[keep - 1].abs() < 0.001953125 && r[keep - 1].abs() < 0.001953125 {
            keep -= 1;
        }
        l.truncate(keep);
        r.truncate(keep);
    }
    let n_out = l.len() as i64;

    // 9. trim: the first frame at or above t/32768 (looking up to the loop start) and the last one (down to the loop
    // end) become the sample's ends
    let mut t0: i64 = 0;
    let mut t1: i64 = n_out - 1;
    if p.trim > 0 {
        let threshold = p.trim as f32 * 3.0517578e-05;
        let level = |i: i64| -> f32 {
            let mut a = l[i as usize].abs();
            if stereo {
                a = a.max(r[i as usize].abs());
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
        l.reverse();
        if stereo {
            r.reverse();
        }
        let a = n_out - 1 - t1;
        let b = n_out - 1 - t0;
        t0 = a;
        t1 = b;
        if ls >= 0 {
            let a = n_out - 1 - le;
            let b = n_out - 1 - ls;
            ls = a;
            le = b;
        }
    }

    let mut out = SampleData { sample_rate: input.sample_rate, ..SampleData::default() };
    out.loop_start = -1;
    out.loop_end = -1;
    out.left = l[t0 as usize..=(t1 as usize)].to_vec();
    if stereo {
        out.right = r[t0 as usize..=(t1 as usize)].to_vec();
    }
    if ls >= 0 && ls >= t0 && le <= t1 && le > ls {
        out.loop_start = ls - t0;
        out.loop_end = le - t0 + 1;
    }
    out.acid_beats = input.acid_beats;
    out.cropped = true;
    // The C++ keeps cropFrom / cropTo as fractions of the file; SampleData here stores frame indices (i64), so the
    // fractions are worked out exactly as in the C++ and only converted at that boundary (crop_frame).
    let span = (n0 - 1).max(1);
    let from_fraction = ((s0 as f64 + t0.min(n0 - 1) as f64) / total).clamp(0.0, 1.0);
    let to_fraction = ((s0 as f64 + t1.min(span) as f64) / total).clamp(from_fraction, 1.0);
    out.crop_from = crop_frame(from_fraction, frames);
    out.crop_to = crop_frame(to_fraction, frames);
    Some(out)
}

/// The C++'s cropFrom / cropTo are fractions of the file; `SampleData` keeps frame indices.
fn crop_frame(fraction: f64, frames: i64) -> i64 {
    ((fraction * (frames - 1) as f64).round_ties_even() as i64).clamp(0, (frames - 1).max(0))
}

fn crop_fraction(frame: i64, frames: i64) -> f64 {
    if frames > 1 { frame as f64 / (frames - 1) as f64 } else { 0.0 }
}

/// What of the file a channel plays, in file frames: its Start / Length region (a Playlist audio clip plays the whole
/// file), processed by its precomputed effects and cut by its Trim, as FL measures it after them (REA round 180d,
/// FUN_00ff0db0: the trim scans the processed sample; Thief's Importer Ride, faded out by its Precomputed fade out
/// 807, trims to 0.38 s of its 1.30 s). FL stretches exactly that to TIME, and a clip's offsets count from its first
/// frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayedSpan {
    pub first: i64,
    pub frames: i64,
}

// Round 190rd: the span of a file of `frames` frames when no precomputed effect is needed (None: one is, and the
// samples themselves decide it): what `played_span` gives, from the length alone (the Playlist draws a clip of a
// file nothing holds decoded from its waveform summary, without decoding the file on the message thread).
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
    Some(PlayedSpan { first: t0, frames: (t1 - t0 + 1).max(1) })
}

pub fn played_span(input: &SampleData, s: &SamplerSettings, whole_region: bool) -> PlayedSpan {
    let frames = input.frames();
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
            // SampleData's crop is a frame index; the C++ read it as a fraction of the file
            let fraction = crop_fraction(processed.crop_from, frames);
            let first = (fraction * (frames - 1) as f64).round_ties_even() as i64;
            return PlayedSpan { first, frames: processed.frames().max(1) };
        }
        return PlayedSpan { first: 0, frames };
    }
    let start = settings.region_start.min(settings.region_end).clamp(0.0, 1.0) as f64;
    let end = settings.region_end.clamp(0.0, 1.0) as f64;
    let total = (frames - 1) as f64;
    let t0 = (start * total).round_ties_even() as i64;
    let t1 = (frames - 1).min(t0 + ((end - start).max(0.0) * total).round_ties_even() as i64);
    PlayedSpan { first: t0, frames: (t1 - t0 + 1).max(1) }
}

#[derive(Clone)]
struct SpanEntry {
    data: Weak<SampleData>,
    region_start: f32,
    region_end: f32,
    reverse: bool,
    loops: bool,
    whole: bool,
    loop_start: i64,
    loop_end: i64,
    fl_channel: Vec<i32>,
    precompute: SamplePrecompute,
    span: PlayedSpan,
}

/// The same, cached for a shared sample (the Playlist asks on every paint): an entry lives as long as its sample.
pub fn played_span_shared(input: &Arc<SampleData>, s: &SamplerSettings, whole_region: bool) -> PlayedSpan {
    if !needed(s) && !whole_region {
        return played_span(input, s, whole_region);
    }
    static CACHE: OnceLock<Mutex<Vec<SpanEntry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let same = |e: &SpanEntry| {
        e.data.upgrade().is_some_and(|a| Arc::ptr_eq(&a, input))
            && e.region_start == s.region_start
            && e.region_end == s.region_end
            && e.reverse == s.reverse
            && e.loops == s.use_loop_points
            && e.whole == whole_region
            && e.loop_start == s.loop_start
            && e.loop_end == s.loop_end
            && e.fl_channel == s.fl_channel
            && e.precompute == s.precompute
    };
    {
        let guard = cache.lock().unwrap();
        for e in guard.iter() {
            if same(e) {
                return e.span;
            }
        }
    }
    let span = played_span(input, s, whole_region);
    let mut guard = cache.lock().unwrap();
    guard.retain(|e| e.data.strong_count() > 0);
    if guard.len() >= 64 {
        guard.remove(0);
    }
    guard.push(SpanEntry {
        data: Arc::downgrade(input),
        region_start: s.region_start,
        region_end: s.region_end,
        reverse: s.reverse,
        loops: s.use_loop_points,
        whole: whole_region,
        loop_start: s.loop_start,
        loop_end: s.loop_end,
        fl_channel: s.fl_channel.clone(),
        precompute: s.precompute.clone(),
        span,
    });
    span
}

/// What makes two precomputed spans of one file the same (the stretch cache's key for a stretched span).
pub fn variant_key(s: &SamplerSettings, whole_region: bool) -> String {
    let p = &s.precompute;
    let mut k = String::new();
    fn add(k: &mut String, v: f64) {
        k.push_str(&format!("{v:.6},"));
    }
    add(&mut k, if whole_region { 0.0 } else { s.region_start as f64 });
    add(&mut k, if whole_region { 1.0 } else { s.region_end as f64 });
    for v in [
        s.reverse as i32,
        s.use_loop_points as i32,
        p.remove_dc as i32,
        p.normalize as i32,
        p.reverse_polarity as i32,
        p.fade_stereo as i32,
        p.swap_stereo as i32,
        p.fade_in,
        p.fade_out,
        p.crossfade,
        p.trim,
        p.ping_pong as i32,
        p.boost,
        p.eq,
        p.ring_mix,
        p.ring_freq,
        p.stereo_delay,
        p.cutoff,
        p.resonance,
        p.reverb,
        p.reverb_type,
        p.pogo,
        p.clip as i32,
    ] {
        add(&mut k, v as f64);
    }
    for &v in &s.fl_channel {
        add(&mut k, v as f64);
    }
    if s.has_loop_override() {
        // (round 190dh; absent otherwise, so the keys of older spans stay as they were)
        k.push('L');
        add(&mut k, s.loop_start as f64);
        add(&mut k, s.loop_end as f64);
    }
    k
}

/// The frames TIME stretches to the channel's length (see `played_span`).
pub fn stretched_frames(input: &SampleData, s: &SamplerSettings, whole_region: bool) -> i64 {
    played_span(input, s, whole_region).frames
}

pub fn stretched_frames_shared(input: &Arc<SampleData>, s: &SamplerSettings, whole_region: bool) -> i64 {
    played_span_shared(input, s, whole_region).frames
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize) -> SampleData {
        let mut d = SampleData::default();
        d.sample_rate = 44100.0;
        for i in 0..frames {
            d.left.push(0.2 + 0.6 * (0.021 * i as f32).sin() * (1.0 - i as f32 / frames as f32));
        }
        d
    }

    #[test]
    fn ping_pong_loop() {
        let input = tone(1200);
        let mut s = SamplerSettings::default();
        // no loop in the file: the knobs' loop 300…500 (inclusive)
        s.loop_start = 300;
        s.loop_end = 500;
        assert!(needed(&s));
        let mut out = apply(&input, &s).unwrap();
        assert!(out.loop_start == 300 && out.loop_end == 501 && out.frames() == 1200);
        s.precompute.ping_pong = true;
        out = apply(&input, &s).unwrap();
        assert_eq!(out.frames(), 1200 + 199); // frames 499…301 appended after 500
        assert!(out.left[501] == input.left[499] && out.left[699] == input.left[301] && out.left[700] == input.left[501]);
        assert_eq!(out.loop_start, 300);
        assert_eq!(out.loop_end, 500 + 199 + 1);
        // "Use loop points" off: no loop, so nothing to bounce
        s.use_loop_points = false;
        out = apply(&input, &s).unwrap();
        assert!(out.frames() == 1200 && out.loop_start < 0);
        // the knobs' loop replaces the file's
        let mut looped = tone(1200);
        looped.loop_start = 100;
        looped.loop_end = 201;
        s = SamplerSettings::default();
        s.precompute.ping_pong = true;
        out = apply(&looped, &s).unwrap();
        assert!(out.loop_start == 100 && out.loop_end == 200 + 99 + 1);
        s.loop_start = 600;
        s.loop_end = 700;
        out = apply(&looped, &s).unwrap();
        assert!(out.loop_start == 600 && out.loop_end == 700 + 99 + 1 && out.left[701] == looped.left[699]);
        // a sampler with no loop override and no effect is not precomputed (old projects play as before)
        assert!(!needed(&SamplerSettings::default()));
    }

    #[test]
    fn precomputed_effects_order() {
        let n = 2000;
        let mut input = SampleData::default();
        input.sample_rate = 44100.0;
        for i in 0..n {
            input.left.push(0.3 + 0.4 * (0.05 * i as f32).sin());
            input.right.push(0.1 * (0.03 * i as f32).cos());
        }
        let mut s = SamplerSettings::default();
        // normalize comes after the fade out: the faded peak (not the file's) is brought to 1
        s.precompute.fade_out = 512;
        s.precompute.normalize = true;
        let mut out = apply(&input, &s).unwrap();
        let mut peak = 0.0f32;
        for i in 0..n {
            peak = peak.max(out.left[i].abs()).max(out.right[i].abs());
        }
        assert!((peak - 1.0).abs() < 1e-6);
        // remove DC comes after the fade in: the faded signal's mean is 0 (not the file's then faded)
        s = SamplerSettings::default();
        s.precompute.fade_in = 256;
        s.precompute.remove_dc = true;
        out = apply(&input, &s).unwrap();
        let mut mean = 0.0f64;
        for i in 0..n {
            mean += out.left[i] as f64;
        }
        assert!((mean / n as f64).abs() < 1e-5);
        // swap stereo comes after fade stereo: the left output carries the right channel's fade
        s = SamplerSettings::default();
        s.precompute.fade_stereo = true;
        s.precompute.swap_stereo = true;
        out = apply(&input, &s).unwrap();
        let a = 1.5707963267948966 / (n - 1) as f64;
        assert!((out.left[300] - (input.right[300] as f64 * ((n - 1 - 300) as f64 * a).cos()) as f32).abs() < 1e-6);
        // the fades run in playback order on a reversed sample (reverse before the fades, back at the end)
        s = SamplerSettings::default();
        s.reverse = true;
        s.precompute.fade_out = 1024;
        out = apply(&input, &s).unwrap();
        assert!(out.left[100] == 0.0 && out.left[n - 1] != 0.0);
        // trim comes last: it cuts the silence the fade out made
        s = SamplerSettings::default();
        s.precompute.fade_out = 1024;
        s.precompute.trim = 64;
        out = apply(&input, &s).unwrap();
        assert!(out.frames() < n as i64 / 4 + 2);
        // ping pong comes before the crossfade: the crossfade blends the bounced loop's end into its start
        let mut looped = input.clone();
        looped.loop_start = 400;
        looped.loop_end = 801;
        s = SamplerSettings::default();
        s.precompute.ping_pong = true;
        s.precompute.crossfade = 1024;
        out = apply(&looped, &s).unwrap();
        let bounced = 800 + 399; // the loop's end after the bounce
        let c = (bounced - 400 + 1) * 1024 / 2048;
        assert!(out.loop_start == 400 + c && out.loop_end == bounced + 1);
    }

    #[test]
    fn span_of_a_whole_file_and_variant_key() {
        let input = tone(1000);
        let s = SamplerSettings::default();
        let span = played_span(&input, &s, false);
        assert_eq!(span, PlayedSpan { first: 0, frames: 1000 });
        assert!(played_span_of_length(1000, &s, false).is_some());
        let mut with_fade = s.clone();
        with_fade.precompute.fade_in = 10;
        assert!(played_span_of_length(1000, &with_fade, false).is_none());
        assert_ne!(variant_key(&s, false), variant_key(&with_fade, false));
        let shared = Arc::new(input);
        assert_eq!(played_span_shared(&shared, &s, false), span);
        assert_eq!(stretched_frames_shared(&shared, &s, false), 1000);
    }

    #[test]
    fn sine_table_and_declick_edges() {
        let t = sine_table();
        assert_eq!(t.len(), 16384);
        assert_eq!(t[0], 0.0);
        assert!((t[4096] - 1.0).abs() < 1e-6);
        assert!(t[8192].abs() < 1e-6);
        assert!((t[12288] + 1.0).abs() < 1e-6);
        assert!((t[2048] + t[14336]).abs() < 1e-6); // sin(pi/4) and sin(7pi/4)
        // all zeros: nothing to walk, nothing changes
        let mut x = [0.0f32; 4];
        declick_edge(&mut x, 0, 1, 4, 2, 44100.0);
        assert_eq!(x, [0.0; 4]);
        // leading zeros are skipped; the window is applied from the edge inward
        let mut x = [0.0f32, 0.0, 1.0, 1.0, 1.0];
        declick_edge(&mut x, 0, 1, 5, 3, 44100.0);
        assert_eq!((x[0], x[1]), (0.0, 0.0));
        assert!(x[2].abs() < 0.01, "{}", x[2]);
        assert!(x[3] > 0.4 && x[3] < 0.55, "{}", x[3]);
        assert!(x[4] > 0.8 && x[4] < 0.86, "{}", x[4]);
        // a length longer than the frames left is clamped; rate 44100 makes the window one frame
        let mut x = [0.0f32, 1.0];
        declick_edge(&mut x, 0, 1, 2, 5, 44100.0);
        assert!(x[1].abs() < 1e-6, "{}", x[1]);
        // backwards from the end
        let mut x = [1.0f32, 1.0, 0.0, 0.0];
        declick_edge(&mut x, 3, -1, 4, 2, 44100.0);
        assert_eq!((x[2], x[3]), (0.0, 0.0));
    }

    #[test]
    fn needed_loop_and_span_helpers() {
        let input = tone(100);
        let mut s = SamplerSettings::default();
        assert!(!needed(&s));
        assert_eq!(loop_of(&input, &s), (input.loop_start, input.loop_end));
        s.precompute.fade_in = 1;
        assert!(needed(&s));
        s.precompute.fade_in = 0;
        // a narrower region needs the precompute only for an FL sampler channel
        s.region_start = 0.2; s.region_end = 0.8;
        assert!(!needed(&s));
        s.fl_channel = vec![0];
        assert!(needed(&s));
        s.fl_channel.clear();
        // loop knobs: overridden points need "use loop points"
        s.region_start = 0.0; s.region_end = 1.0;
        s.loop_start = 10; s.loop_end = 20;
        assert!(needed(&s));
        s.use_loop_points = false;
        assert!(!needed(&s));
        assert_eq!(loop_of(&input, &s), (10, 21));
        s.loop_end = 200;
        assert_eq!(loop_of(&input, &s), (10, 100)); // end clamps to the last frame + 1
        s.loop_start = 150;
        assert_eq!(loop_of(&input, &s), (99, 100));
        s.loop_start = 10; s.loop_end = 10;
        assert_eq!(loop_of(&input, &s), (10, 11));
        s.use_loop_points = true;
        let mut looped = input.clone();
        looped.loop_start = 5; looped.loop_end = 50;
        s = SamplerSettings::default();
        assert_eq!(loop_of(&looped, &s), (5, 50)); // the file's own loop

        // span of a length alone
        let s = SamplerSettings::default();
        assert_eq!(played_span_of_length(1, &s, false), Some(PlayedSpan { first: 0, frames: 1 }));
        let mut r = s.clone();
        r.region_start = 0.25; r.region_end = 0.75;
        assert_eq!(played_span_of_length(1000, &r, false), Some(PlayedSpan { first: 250, frames: 501 }));
        assert_eq!(played_span_of_length(1000, &r, true), Some(PlayedSpan { first: 0, frames: 1000 }));
        let mut inv = s.clone();
        inv.region_start = 0.5; inv.region_end = 0.2;
        assert_eq!(played_span_of_length(1000, &inv, false), Some(PlayedSpan { first: 200, frames: 1 }));
        let mut fade = r.clone();
        fade.precompute.fade_in = 1;
        assert_eq!(played_span_of_length(1000, &fade, false), None);
        assert_eq!(played_span_of_length(1000, &fade, true), None);
        // played_span agrees without effects, and wholeRegion widens it
        assert_eq!(played_span(&tone(1000), &r, false), PlayedSpan { first: 250, frames: 501 });
        assert_eq!(played_span(&tone(1000), &r, true), PlayedSpan { first: 0, frames: 1000 });
        assert_eq!(played_span(&tone(1), &fade, false), PlayedSpan { first: 0, frames: 1 });

        // variant keys: region, channel, loop override
        let base = variant_key(&s, false);
        assert_eq!(base, variant_key(&s, false));
        assert_ne!(base, variant_key(&r, false));
        assert_ne!(variant_key(&r, false), variant_key(&r, true));
        let mut ch = s.clone();
        ch.fl_channel = vec![1, 2];
        assert_ne!(base, variant_key(&ch, false));
        let mut lp = s.clone();
        assert!(!variant_key(&lp, false).contains('L'));
        lp.loop_start = 9; lp.loop_end = 30;
        assert!(variant_key(&lp, false).contains('L'));
        // crop fractions -> frame indices and back
        assert_eq!(crop_frame(0.0, 100), 0);
        assert_eq!(crop_frame(1.0, 100), 99);
        assert_eq!(crop_frame(0.5, 100), 50); // 49.5, ties to even
        assert_eq!(crop_frame(0.5, 1), 0);
        assert_eq!(crop_fraction(50, 100), 50.0 / 99.0);
        assert_eq!(crop_fraction(0, 1), 0.0);
    }

    #[test]
    fn region_growth_and_simple_effects() {
        // a region shorter than 41 frames grows by 41 from the far side when it can
        let input = tone(1000);
        let mut s = SamplerSettings::default();
        s.region_start = 0.999; s.region_end = 1.0;
        s.precompute.normalize = true;
        assert_eq!(apply(&input, &s).unwrap().frames(), 43);
        s.region_start = 0.0; s.region_end = 0.001;
        assert_eq!(apply(&input, &s).unwrap().frames(), 43);
        s.region_start = 0.5; s.region_end = 0.501;
        assert_eq!(apply(&input, &s).unwrap().frames(), 43);

        // remove DC, reverse polarity, normalize, swap stereo
        let mut d = SampleData::default();
        d.sample_rate = 44100.0;
        d.left = vec![1.0, 2.0, 3.0];
        d.right = vec![3.0, 2.0, 1.0];
        let mut s = SamplerSettings::default();
        s.precompute.remove_dc = true;
        let out = apply(&d, &s).unwrap();
        assert_eq!((out.left.clone(), out.right.clone()), (vec![-1.0, 0.0, 1.0], vec![1.0, 0.0, -1.0]));
        s.precompute.remove_dc = false; s.precompute.reverse_polarity = true;
        let out = apply(&d, &s).unwrap();
        assert_eq!((out.left[0], out.right[2]), (-1.0, -1.0));
        s.precompute.reverse_polarity = false; s.precompute.normalize = true;
        let out = apply(&d, &s).unwrap();
        assert_eq!((out.left[2], out.right[0]), (1.0, 1.0));
        s.precompute.normalize = false; s.precompute.swap_stereo = true;
        let out = apply(&d, &s).unwrap();
        assert_eq!((out.left[0], out.right[0]), (3.0, 1.0));

        // fade stereo on a mono sample makes it stereo and crosses the fades
        let mut m = SampleData::default();
        m.sample_rate = 44100.0;
        m.left = vec![1.0, 1.0, 1.0];
        let mut s = SamplerSettings::default();
        s.precompute.fade_stereo = true;
        let out = apply(&m, &s).unwrap();
        assert_eq!(out.left.len(), 3);
        assert_eq!(out.right.len(), 3);
        let a = 1.5707963267948966 / 2.0;
        for i in 0..3 {
            assert!((out.left[i] - (i as f64 * a).cos() as f32).abs() < 1e-6);
            assert!((out.right[i] - ((2 - i) as f64 * a).cos() as f32).abs() < 1e-6);
        }

        // trim scans from both ends with the threshold, staying inside the loop
        let mut t = SampleData::default();
        t.sample_rate = 44100.0;
        t.left = vec![0.0, 0.0, 1.0, 1.0, 0.0, 0.0];
        let mut s = SamplerSettings::default();
        s.precompute.trim = 1;
        let out = apply(&t, &s).unwrap();
        assert_eq!(out.left, vec![1.0, 1.0]);
    }

    #[test]
    fn crop_follows_the_cpp_fractions() {
        // the region starts at 25 % of a 1000-frame file: s0 = round(0.25 · 999) = 250
        let input = tone(1000);
        let mut s = SamplerSettings::default();
        s.region_start = 0.25;
        s.region_end = 0.5;
        s.precompute.normalize = true; // makes the region need the precompute
        let out = apply(&input, &s).unwrap();
        // the fraction is kept exactly and only converted to SampleData's frame index at the boundary
        assert_eq!(out.crop_from, 250);
        assert_eq!(played_span(&input, &s, false).first, 250);
        let fraction = out.crop_from as f64 / (input.frames() - 1) as f64;
        assert!((fraction - 0.25).abs() < 0.01);
    }
}

