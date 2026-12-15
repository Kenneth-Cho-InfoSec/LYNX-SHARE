//! Dialogue alignment. Port of `src/core/DialogueAlign.{h,cpp}`.
//!
//! Time-aligns a recorded take to the guide (the original line), offline: both signals become
//! frames of log band energies (25 ms Hann windows every 10 ms, 24 bands 80 Hz…8 kHz, each band
//! normalised over the utterance); dynamic time warping inside a band around the diagonal finds
//! the cheapest path; the path, smoothed and kept monotonic with its slope limited, maps each
//! guide time to a take time. The take is then rendered along that map with WSOLA (overlap-add of
//! 30 ms grains, each placed where it best continues the previous one), so the pitch and the voice
//! stay.

const BAND_COUNT: usize = 24;
const PI: f64 = std::f64::consts::PI;

pub const HOP_SECONDS: f64 = 0.010;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Seconds the take may run ahead of / behind the guide anywhere (the DTW band).
    pub max_shift: f64,
    /// The warp's local speed stays in `[1 / max_rate, max_rate]`.
    pub max_rate: f64,
    /// Seconds of path smoothing.
    pub smoothing: f64,
    /// 0 = no change, 1 = follow the guide fully.
    pub strength: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self { max_shift: 1.0, max_rate: 2.0, smoothing: 0.05, strength: 1.0 }
    }
}

/// `(guide seconds, take seconds)`, increasing in both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub points: Vec<(f64, f64)>,
}

impl Map {
    pub fn is_empty(&self) -> bool {
        self.points.len() < 2
    }

    pub fn take_at(&self, g: f64) -> f64 {
        if self.points.is_empty() {
            return g;
        }
        let front = self.points[0];
        let back = self.points[self.points.len() - 1];
        if self.points.len() == 1 || g <= front.0 {
            return front.1 + (g - front.0);
        }
        if g >= back.0 {
            return back.1 + (g - back.0);
        }
        let it = self.points.partition_point(|p| p.0 <= g);
        let b = self.points[it];
        let a = self.points[it - 1];
        let span = b.0 - a.0;
        if span > 0.0 {
            a.1 + (b.1 - a.1) * (g - a.0) / span
        } else {
            a.1
        }
    }
}

fn cmul(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

fn fft(a: &mut [(f64, f64)]) {
    let n = a.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f64;
        let wl = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let mut w = (1.0, 0.0);
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = cmul(a[i + k + len / 2], w);
                a[i + k] = (u.0 + v.0, u.1 + v.1);
                a[i + k + len / 2] = (u.0 - v.0, u.1 - v.1);
                w = cmul(w, wl);
            }
            i += len;
        }
        len <<= 1;
    }
}

/// The frame features: frames × 24 values (exposed for the tests).
pub fn features(x: &[f32], sr: f64) -> Vec<Vec<f32>> {
    let hop = ((HOP_SECONDS * sr).round() as usize).max(1);
    let win = ((0.025 * sr).round() as usize).max(16);
    let mut nfft = 1usize;
    while nfft < win {
        nfft <<= 1;
    }
    let frames = if x.len() < win { 1 } else { (x.len() - win) / hop + 1 };
    // band edges (log spaced, 80 Hz … 8 kHz, below Nyquist)
    let top = 8000.0f64.min(sr * 0.45);
    let mut edges = vec![0usize; BAND_COUNT + 1];
    for (b, edge) in edges.iter_mut().enumerate() {
        let f = 80.0 * (top / 80.0).powf(b as f64 / BAND_COUNT as f64);
        *edge = ((f * nfft as f64 / sr).round() as usize).clamp(1, nfft / 2);
    }
    let hann: Vec<f64> = (0..win)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / (win - 1) as f64).cos())
        .collect();
    let mut out = vec![vec![0.0f32; BAND_COUNT]; frames];
    let mut buf = vec![(0.0f64, 0.0f64); nfft];
    for (f, row) in out.iter_mut().enumerate() {
        buf.fill((0.0, 0.0));
        for i in 0..win {
            let k = f * hop + i;
            if k < x.len() {
                buf[i] = (x[k] as f64 * hann[i], 0.0);
            }
        }
        fft(&mut buf);
        for b in 0..BAND_COUNT {
            let lo = edges[b];
            let hi = (lo + 1).max(edges[b + 1]);
            let mut e = 0.0f64;
            for k in lo..hi.min(nfft / 2 + 1) {
                e += buf[k].0 * buf[k].0 + buf[k].1 * buf[k].1;
            }
            row[b] = ((e / (hi - lo) as f64 + 1e-10).log10()) as f32;
        }
    }
    // each band normalised over the utterance (level and microphone colour differences drop out)
    for b in 0..BAND_COUNT {
        let mean: f64 = out.iter().map(|fr| fr[b] as f64).sum::<f64>() / frames as f64;
        let var: f64 = out.iter().map(|fr| (fr[b] as f64 - mean) * (fr[b] as f64 - mean)).sum::<f64>();
        let sd = (var / frames as f64).sqrt() + 1e-3;
        for fr in out.iter_mut() {
            fr[b] = ((fr[b] as f64 - mean) / sd) as f32;
        }
    }
    out
}

pub fn align(guide: &[f32], take: &[f32], sr: f64, o: &Options) -> Map {
    let mut g = features(guide, sr);
    let mut t = features(take, sr);
    let n = g.len();
    let m = t.len();
    // pauses all look the same (their noise must not pull the path): a frame quieter than the utterance's
    // average band level by more than half a deviation becomes one "silence" vector
    let mut guide_level = vec![0.0f64; n];
    for (idx, fr) in g.iter_mut().enumerate() {
        let level = fr.iter().map(|&v| v as f64).sum::<f64>() / BAND_COUNT as f64;
        guide_level[idx] = level;
        if level < -0.5 {
            fr.fill(-1.5);
        }
    }
    for fr in t.iter_mut() {
        let level = fr.iter().map(|&v| v as f64).sum::<f64>() / BAND_COUNT as f64;
        if level < -0.5 {
            fr.fill(-1.5);
        }
    }
    let mut map = Map::default();
    if n < 2 || m < 2 {
        return map;
    }
    let band = ((o.max_shift / HOP_SECONDS).round() as usize).max(8) + (m as i64 - n as i64).unsigned_abs() as usize;
    // DTW inside |j − i·m/n| ≤ band, the symmetric step pattern: (1,1) costs 2 d, (1,0) and (0,1) cost d
    let inf = f32::INFINITY;
    let width = 2 * band + 1;
    let mut cost = vec![inf; n * width];
    let mut from = vec![0u8; n * width]; // 0 diag, 1 from (i−1, j), 2 from (i, j−1)
    let centre = |i: usize| ((i as f64 * (m - 1) as f64 / (n - 1) as f64).round()) as i64;
    let idx = |i: usize, j: i64| -> Option<usize> {
        let k = j - centre(i) + band as i64;
        if k >= 0 && k < width as i64 {
            Some(i * width + k as usize)
        } else {
            None
        }
    };
    let dist = |i: usize, j: usize| -> f32 {
        let mut d = 0.0f32;
        for b in 0..BAND_COUNT {
            let e = g[i][b] - t[j][b];
            d += e * e;
        }
        d.sqrt()
    };
    for i in 0..n {
        let c = centre(i);
        let lo = (c - band as i64).max(0);
        let hi = (c + band as i64).min(m as i64 - 1);
        for j in lo..=hi {
            let Some(here) = idx(i, j) else { continue };
            let d = dist(i, j as usize);
            if i == 0 && j == 0 {
                cost[here] = d;
                continue;
            }
            let mut best = inf;
            let mut step = 0u8;
            if i > 0 && j > 0 {
                if let Some(k) = idx(i - 1, j - 1) {
                    if cost[k] + 2.0 * d < best {
                        best = cost[k] + 2.0 * d;
                        step = 0;
                    }
                }
            }
            if i > 0 {
                if let Some(k) = idx(i - 1, j) {
                    if cost[k] + d < best {
                        best = cost[k] + d;
                        step = 1;
                    }
                }
            }
            if j > 0 {
                if let Some(k) = idx(i, j - 1) {
                    if cost[k] + d < best {
                        best = cost[k] + d;
                        step = 2;
                    }
                }
            }
            cost[here] = best;
            from[here] = step;
        }
    }
    // the path back from (n−1, m−1)
    let mut take_of = vec![0.0f64; n]; // the take frame per guide frame (the mean of the cells the path visits)
    let mut visits = vec![0i32; n];
    let mut i = n - 1;
    let mut j = m as i64 - 1;
    let Some(start) = idx(i, j) else { return map };
    if !cost[start].is_finite() {
        return map;
    }
    loop {
        take_of[i] += j as f64;
        visits[i] += 1;
        if i == 0 && j == 0 {
            break;
        }
        let step = from[idx(i, j).unwrap()];
        match step {
            0 => {
                if i == 0 || j == 0 {
                    break;
                }
                i -= 1;
                j -= 1;
            }
            1 => {
                if i == 0 {
                    break;
                }
                i -= 1;
            }
            _ => j -= 1,
        }
        if j < 0 || idx(i, j).is_none() {
            break;
        }
    }
    for k in 0..n {
        take_of[k] = if visits[k] > 0 { take_of[k] / visits[k] as f64 } else if k > 0 { take_of[k - 1] } else { 0.0 };
    }
    // smoothing, then a monotonic path with a limited slope
    let r = ((o.smoothing / HOP_SECONDS).round() as usize).max(1);
    // (weighted by loudness: in pauses the path is arbitrary — noise matches noise — and must not pull the edges of
    // the words; the offset there is the one of the words around)
    let weight: Vec<f64> = (0..n)
        .map(|k| {
            let level = (guide_level[k] + 1.0).max(0.0);
            0.02 + level * level
        })
        .collect();
    let mut smooth = vec![0.0f64; n];
    for k in 0..n {
        let mut s = 0.0;
        let mut w = 0.0;
        for q in k.saturating_sub(r)..=(k + r).min(n - 1) {
            s += (take_of[q] - q as f64) * weight[q];
            w += weight[q];
        }
        smooth[k] = k as f64 + s / w; // (the offsets are averaged, not the positions)
    }
    let lo = 1.0 / o.max_rate;
    let hi = o.max_rate;
    for k in 1..n {
        smooth[k] = smooth[k].clamp(smooth[k - 1] + lo, smooth[k - 1] + hi);
    }
    map.points = (0..n)
        .map(|k| {
            let gg = k as f64 * HOP_SECONDS;
            let tt = smooth[k] * HOP_SECONDS;
            (gg, gg + (tt - gg) * o.strength.clamp(0.0, 1.0))
        })
        .collect();
    map
}

pub fn warp(take: &[f32], sr: f64, map: &Map, out_length: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; out_length];
    let mut norm = vec![0.0f32; out_length];
    if take.is_empty() || out_length == 0 {
        return out;
    }
    let grain = ((0.030 * sr).round() as usize).max(32);
    let hop = grain / 2;
    let tolerance = (0.008 * sr).round() as i64; // where a grain may slide to fit
    let window: Vec<f32> =
        (0..grain).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / grain as f64).cos()) as f32).collect();
    let sample = |k: i64| -> f32 {
        if k >= 0 && k < take.len() as i64 {
            take[k as usize]
        } else {
            0.0
        }
    };
    let mut previous: Option<i64> = None; // where the previous grain was read from
    let mut o = 0usize;
    while o < out_length {
        let centre_seconds = (o as f64 + grain as f64 * 0.5) / sr;
        let mut target = (map.take_at(centre_seconds) * sr - grain as f64 * 0.5).round() as i64;
        if let Some(prev) = previous {
            // WSOLA: the grain that best continues the previous one's natural next half
            let natural = prev + hop as i64;
            let mut best = -1e30f64;
            let mut best_k = target;
            let mut d = -tolerance;
            while d <= tolerance {
                let k = target + d;
                let mut c = 0.0f64;
                let mut q = 0usize;
                while q < hop {
                    c += sample(k + q as i64) as f64 * sample(natural + q as i64) as f64;
                    q += 2;
                }
                if c > best {
                    best = c;
                    best_k = k;
                }
                d += 2;
            }
            target = best_k;
        }
        for q in 0..grain {
            if o + q < out_length {
                out[o + q] += sample(target + q as i64) * window[q];
                norm[o + q] += window[q];
            }
        }
        previous = Some(target);
        o += hop;
    }
    for k in 0..out_length {
        if norm[k] > 1e-3 {
            out[k] /= norm[k];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // From tests/Video174dTests.inc (video174d_dialogue_alignment).
    #[test]
    fn dialogue_alignment() {
        const SR: f64 = 16000.0;
        struct Syl {
            start: f64,
            length: f64,
            f0: f64,
        }
        let guide_syl = [
            Syl { start: 0.20, length: 0.18, f0: 140.0 },
            Syl { start: 0.45, length: 0.12, f0: 220.0 },
            Syl { start: 0.62, length: 0.25, f0: 170.0 },
            Syl { start: 1.05, length: 0.15, f0: 260.0 },
            Syl { start: 1.30, length: 0.20, f0: 120.0 },
        ];
        let take_syl = [
            Syl { start: 0.35, length: 0.18, f0: 140.0 },
            Syl { start: 0.62, length: 0.16, f0: 220.0 },
            Syl { start: 0.86, length: 0.32, f0: 170.0 },
            Syl { start: 1.30, length: 0.15, f0: 260.0 },
            Syl { start: 1.52, length: 0.20, f0: 120.0 },
        ];
        let render = |syl: &[Syl], total: f64| -> Vec<f32> {
            let mut x = vec![0.0f32; (total * SR) as usize];
            let mut noise = 1u32;
            for v in x.iter_mut() {
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                *v = 0.002 * ((noise >> 9) as f32 / 8388608.0 - 1.0); // room noise
            }
            for s in syl {
                let mut i = (s.start * SR) as usize;
                let end = (((s.start + s.length) * SR) as usize).min(x.len());
                while i < end {
                    // (speech glides: the pitch rises 40 % over the syllable, so its inside has a shape to follow)
                    let t = i as f64 / SR - s.start;
                    let env = (std::f64::consts::PI * t / s.length).sin();
                    let phase = 2.0 * std::f64::consts::PI * s.f0 * (t + 0.2 * t * t / s.length);
                    let mut v = 0.0f64;
                    for h in 1..=12 {
                        v += (phase * h as f64).sin() / h as f64
                            * if h == (s.f0 / 50.0) as i32 % 7 + 2 { 3.0 } else { 1.0 };
                    }
                    x[i] += (0.15 * env * v) as f32;
                    i += 1;
                }
            }
            x
        };
        let guide = render(&guide_syl, 1.7);
        let take = render(&take_syl, 1.9);
        let map = align(&guide, &take, SR, &Options::default());
        assert!(!map.is_empty());
        let mut worst = 0.0f64;
        for k in 0..guide_syl.len() {
            for f in [0.25, 0.5, 0.75] {
                let g = guide_syl[k].start + f * guide_syl[k].length;
                let want = take_syl[k].start + f * take_syl[k].length;
                worst = worst.max((map.take_at(g) - want).abs());
            }
        }
        println!("  dialogue alignment: worst syllable error {:.1} ms", worst * 1000.0);
        assert!(worst < 0.025);
        // the warped take: its syllables sit where the guide's are (the energy envelope follows the guide's)
        let warped = warp(&take, SR, &map, guide.len());
        assert_eq!(warped.len(), guide.len());
        let energy = |x: &[f32], from: f64, to: f64| -> f64 {
            let mut e = 0.0;
            let mut i = (from * SR) as usize;
            while i < (to * SR) as usize && i < x.len() {
                e += x[i] as f64 * x[i] as f64;
                i += 1;
            }
            e
        };
        let mut on_time = true;
        for s in &guide_syl {
            on_time = on_time
                && energy(&warped, s.start + 0.02, s.start + s.length - 0.02)
                    > 20.0 * energy(&warped, s.start - 0.06, s.start - 0.02) + 1e-9;
        }
        assert!(on_time);
    }

    #[test]
    fn dialogue_align_edges() {
        // Map::takeAt: empty, one point, clamped ends, interpolation
        let empty = Map::default();
        assert_eq!(empty.take_at(2.5), 2.5);
        assert!(empty.is_empty());
        let one = Map { points: vec![(0.5, 1.5)] };
        assert!(one.is_empty()); // one point is not a map yet
        assert_eq!(one.take_at(0.0), 1.0);
        assert_eq!(one.take_at(2.0), 3.0);
        let m = Map { points: vec![(1.0, 2.0), (3.0, 6.0)] };
        assert!(!m.is_empty());
        assert_eq!((m.take_at(0.0), m.take_at(1.0)), (1.0, 2.0));
        assert_eq!(m.take_at(2.0), 4.0);
        assert_eq!((m.take_at(3.0), m.take_at(4.0)), (6.0, 7.0));

        // features: one frame under the window length, then one per hop; every frame has 24 bands
        let f = features(&[], 16000.0);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].len(), 24);
        assert_eq!(features(&vec![0.1; 399], 16000.0).len(), 1);
        assert_eq!(features(&vec![0.1; 400], 16000.0).len(), 1);
        assert_eq!(features(&vec![0.1; 560], 16000.0).len(), 2);
        let tiny = features(&vec![0.2; 40], 100.0); // a hop of 1 sample, a 16-sample window
        assert_eq!(tiny.len(), 25);
        assert!(tiny.iter().all(|fr| fr.len() == 24 && fr.iter().all(|v| v.is_finite())));

        // warp: empty take / zero length, and a constant take stays constant inside
        assert_eq!(warp(&[], 16000.0, &m, 8), vec![0.0; 8]);
        assert!(warp(&[1.0; 10], 16000.0, &m, 0).is_empty());
        let identity = Map { points: vec![(0.0, 0.0), (2.0, 2.0)] };
        let out = warp(&vec![1.0; 16000], 16000.0, &identity, 16000);
        assert_eq!(out.len(), 16000);
        assert_eq!(out[0], 0.0); // the window is zero at the edge
        assert!(out[10..15990].iter().all(|&v| (v - 1.0).abs() < 1e-6));

        // align: too few frames gives no map
        const SR: f64 = 16000.0;
        assert!(align(&[], &[], SR, &Options::default()).is_empty());
        assert!(align(&[0.0], &[0.0], SR, &Options::default()).is_empty());

        let tone = |f: f64| -> Vec<f32> {
            (0..(SR * 0.5) as usize).map(|i| (2.0 * PI * f * i as f64 / SR).sin() as f32).collect()
        };
        let guide = tone(200.0);
        let take = tone(220.0);
        // strength 0: the identity map
        let id = align(&guide, &take, SR, &Options { strength: 0.0, ..Options::default() });
        assert!(!id.is_empty());
        for (k, p) in id.points.iter().enumerate() {
            assert!((p.0 - k as f64 * HOP_SECONDS).abs() < 1e-12 && (p.1 - p.0).abs() < 1e-12);
        }
        // maxRate 1 locks the path's slope to 1: one constant offset, increasing in both
        let locked = align(&guide, &take, SR, &Options { max_rate: 1.0, ..Options::default() });
        assert!(!locked.is_empty());
        let off = locked.points[0].1 - locked.points[0].0;
        assert!(locked.points.iter().all(|p| (p.1 - p.0 - off).abs() < 1e-9));
        assert!(locked.points.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 > w[0].1));
    }
}
