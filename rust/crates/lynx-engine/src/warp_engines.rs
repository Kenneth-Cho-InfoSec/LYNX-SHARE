//! Port of `src/core/WarpEngines.h` / `WarpEngines.cpp`: the warp engines LYNX lacked (Complex Pro formant
//! correction, Texture grains, the pitch-aware Beats detector). Everything runs offline.

use crate::fft::{C, RealFft};

pub type Channels = Vec<Vec<f32>>;

const PI: f64 = 3.141592653589793;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 1..40 {
        let q = x / (2.0 * k as f64);
        term *= q * q;
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

/// xorshift32: the flux scatter's numbers (a fixed sequence per seed).
struct Random {
    s: u32,
}
impl Random {
    fn new(seed: u32) -> Self {
        Self {
            s: if seed != 0 { seed } else { 0x9e37_79b9 },
        }
    }
    fn bipolar(&mut self) -> f64 {
        self.s ^= self.s << 13;
        self.s ^= self.s >> 17;
        self.s ^= self.s << 5;
        self.s as f64 / 2147483647.5 - 1.0
    }
}

fn median(mut v: Vec<f32>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mid = v.len() / 2;
    let (_, m, _) = v.select_nth_unstable_by(mid, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid_value = *m as f64;
    if v.len() % 2 == 1 {
        mid_value
    } else {
        let low = v[..mid].iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        0.5 * (low as f64 + mid_value)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Band-limited resampling

pub fn resample_to(input: &Channels, out_frames: i64) -> Channels {
    let mut out = Channels::new();
    if input.is_empty() || out_frames <= 0 {
        return out;
    }
    let n = input[0].len() as i64;
    if n == 0 {
        return vec![vec![0.0f32; out_frames as usize]; input.len()];
    }
    // the prototype kernel in units of the cut-off: 32 zero crossings each side, Kaiser beta = 9
    const ZEROS: i32 = 32;
    const PHASES: i32 = 512;
    const BETA: f64 = 9.0;
    let step = n as f64 / out_frames as f64;
    let cutoff = (1.0f64).min(1.0 / step) * if step > 1.0 { 0.97 } else { 1.0 };
    let norm = 1.0 / bessel_i0(BETA);
    let table_len = (2 * ZEROS * PHASES + 2) as usize;
    let mut table = vec![0.0f32; table_len];
    for i in 0..table_len {
        let u = i as f64 / PHASES as f64 - ZEROS as f64;
        let r = u.abs() / ZEROS as f64;
        let w = if r >= 1.0 {
            0.0
        } else {
            bessel_i0(BETA * (1.0 - r * r).sqrt()) * norm
        };
        let sinc = if u == 0.0 { 1.0 } else { (PI * u).sin() / (PI * u) };
        table[i] = (sinc * w * cutoff) as f32;
    }
    let half = ZEROS as f64 / cutoff;
    for x in input {
        let mut y = vec![0.0f32; out_frames as usize];
        for j in 0..out_frames {
            let pos = j as f64 * step;
            let first = 0i64.max((pos - half).ceil() as i64);
            let last = (n - 1).min((pos + half).floor() as i64);
            let mut acc = 0.0f64;
            for i in first..=last {
                let t = (i as f64 - pos) * cutoff + ZEROS as f64;
                let ti = t * PHASES as f64;
                let k = ti as usize;
                if k + 1 >= table.len() {
                    continue;
                }
                let f = (ti - k as f64) as f32;
                acc += x[i as usize] as f64 * (table[k] + (table[k + 1] - table[k]) * f) as f64;
            }
            y[j as usize] = acc as f32;
        }
        out.push(y);
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Complex Pro: formants

pub fn formant_lifter(envelope: f64, sample_rate: f64) -> i32 {
    let e = envelope.clamp(8.0, 256.0);
    2.max((e * 0.25 * sample_rate / 44100.0).round() as i32)
}

#[allow(clippy::too_many_arguments)]
fn smooth_with(
    fft: &RealFft,
    cs: &mut [C],
    ceps: &mut [f32],
    input: &[f64],
    out_env: &mut [f64],
    lifter: i32,
    size: usize,
    bins: usize,
) {
    cs[0] = C::new(input[0] as f32, input[bins] as f32);
    for k in 1..bins {
        cs[k] = C::new(input[k] as f32, 0.0);
    }
    fft.ifft(cs, ceps);
    for i in lifter as usize + 1..size - lifter as usize {
        ceps[i] = 0.0;
    }
    for c in ceps.iter_mut() {
        *c /= size as f32;
    }
    fft.fft(ceps, cs);
    out_env[0] = cs[0].re as f64;
    out_env[bins] = cs[0].im as f64;
    for k in 1..bins {
        out_env[k] = cs[k].re as f64;
    }
}

pub fn keep_formants(y: &mut Channels, sample_rate: f64, factor: f64, amount: f64, envelope: f64) {
    if y.is_empty() || y[0].is_empty() || !(factor > 0.0) || (factor - 1.0).abs() < 1e-6 || !(amount > 0.0) {
        return;
    }
    let size: usize = if sample_rate <= 50000.0 {
        2048
    } else if sample_rate <= 100000.0 {
        4096
    } else {
        8192
    };
    let hop = size / 4;
    let bins = size / 2;
    let frames = y[0].len() as i64;
    let channels = y.len();
    let shift = factor.powf(amount.clamp(0.0, 1.0));
    let lifter = formant_lifter(envelope, sample_rate).min(bins as i32 - 2);
    let max_boost = if factor > 1.0 { 6.0 } else { 60.0 } / 8.685889638;

    let fft = RealFft::new(size);
    let mut window = vec![0.0f32; size];
    let mut frame = vec![0.0f32; size];
    let mut ceps = vec![0.0f32; size];
    for i in 0..size {
        window[i] = (0.5 - 0.5 * (2.0 * PI * i as f64 / size as f64).cos()) as f32;
    }
    let lag_min = 1.max((sample_rate / 1000.0) as i32);
    let lag_max = (size as i32 / 2).min((sample_rate / 60.0) as i32);
    let mut window_ac = vec![1.0f64; lag_max as usize + 1];
    {
        let mut zero = 0.0;
        for i in 0..size {
            zero += window[i] as f64 * window[i] as f64;
        }
        for lag in lag_min..=lag_max {
            let mut acc = 0.0;
            let mut i = 0;
            while (i + lag as usize) < size {
                acc += window[i] as f64 * window[i + lag as usize] as f64;
                i += 1;
            }
            window_ac[lag as usize] = (acc / zero).max(1e-6);
        }
    }
    let mut spectra = vec![vec![C::default(); bins]; channels];
    let mut cs = vec![C::default(); bins];
    let mut log_mag = vec![0.0f64; bins + 1];
    let mut target = vec![0.0f64; bins + 1];
    let mut env = vec![0.0f64; bins + 1];
    let mut out = vec![vec![0.0f32; frames as usize]; channels];
    let scale = 1.0f32 / (size as f32 * 1.5);

    let mut power = vec![0.0f64; bins + 1];
    let shift_st = 12.0 * factor.log2() * amount.clamp(0.0, 1.0);
    let env_octaves = envelope.clamp(8.0, 256.0).log2();
    let env_factor = if env_octaves <= 5.0 {
        0.0
    } else if env_octaves <= 6.0 {
        0.6 * (env_octaves - 5.0)
    } else if env_octaves <= 7.0 {
        0.6 + 0.4 * (env_octaves - 6.0)
    } else {
        1.0 + 0.2 * (env_octaves - 7.0)
    };
    let effective = shift_st * env_factor;
    let law_db = if effective >= 0.0 {
        -0.69 * effective.powf(0.75)
    } else {
        0.016 * effective * effective
    };
    const LAW_SHARE: f64 = 0.65;

    let mut start = -(size as i64) + hop as i64;
    while start < frames {
        // every channel's spectrum, and the mono magnitude the envelope comes from
        let mut peak = 0.0f64;
        for c in 0..channels {
            for i in 0..size {
                let at = start + i as i64;
                frame[i] = if at >= 0 && at < frames {
                    y[c][at as usize] * window[i]
                } else {
                    0.0
                };
            }
            let (f, s) = (&frame, &mut spectra[c]);
            fft.fft(f, s);
        }
        for k in 0..=bins {
            let mut p = 0.0;
            for c in 0..channels {
                let v = if k == 0 {
                    spectra[c][0].re as f64
                } else if k == bins {
                    spectra[c][0].im as f64
                } else {
                    spectra[c][k].abs() as f64
                };
                p += v * v;
            }
            log_mag[k] = (p / channels as f64).sqrt();
            peak = peak.max(log_mag[k]);
        }
        let silent = peak < 1e-7;
        let mut weight = 0.0f64;
        let mut best_lag = lag_max;
        if !silent {
            cs[0] = C::new((log_mag[0] * log_mag[0]) as f32, (log_mag[bins] * log_mag[bins]) as f32);
            for k in 1..bins {
                cs[k] = C::new((log_mag[k] * log_mag[k]) as f32, 0.0);
            }
            fft.ifft(&cs, &mut ceps);
            let mut best = 0.0f64;
            if ceps[0] > 0.0 {
                for lag in lag_min..=lag_max {
                    let r = ceps[lag as usize] as f64 / ceps[0] as f64 / window_ac[lag as usize];
                    if r > best {
                        best = r;
                        best_lag = lag;
                    }
                }
            }
            let k0 = 1.max((300.0 * size as f64 / sample_rate) as i32);
            let k1 = (bins as i32).min((8000.0 * size as f64 / sample_rate) as i32);
            let mut log_sum = 0.0;
            let mut sum = 0.0;
            for k in k0..k1 {
                let p = log_mag[k as usize] * log_mag[k as usize] + 1e-20;
                log_sum += p.ln();
                sum += p;
            }
            let flat = (log_sum / (k1 - k0) as f64).exp() / (sum / (k1 - k0) as f64);
            weight = ((flat.max(1e-9).log10() - 0.03f64.log10())
                / (0.003f64.log10() - 0.03f64.log10()))
            .clamp(0.0, 1.0);
        }
        if !silent && weight > 0.0 {
            let floor_mag = peak * 1e-5;
            for k in 0..=bins {
                power[k] = log_mag[k] * log_mag[k];
            }
            for v in log_mag.iter_mut() {
                *v = v.max(floor_mag).ln();
            }
            // the "true envelope": the cepstral envelope raised until it passes through the spectral peaks
            target.copy_from_slice(&log_mag);
            for _ in 0..16 {
                smooth_with(&fft, &mut cs, &mut ceps, &target, &mut env, lifter, size, bins);
                let mut above = 0.0f64;
                for k in 0..=bins {
                    above = above.max(log_mag[k] - env[k]);
                    target[k] = log_mag[k].max(env[k]);
                }
                if above < 0.23 {
                    break;
                }
            }
            let lowest = (bins as f64).min(size as f64 / best_lag.max(1) as f64);
            for k in 0..=bins {
                let from = (k as f64 * shift).clamp(lowest.min(k as f64), bins as f64);
                let k0 = from as usize;
                let f = from - k0 as f64;
                let wanted = if k0 >= bins {
                    env[bins]
                } else {
                    env[k0] + (env[k0 + 1] - env[k0]) * f
                };
                target[k] = (weight * (wanted - env[k]).clamp(-4.6, max_boost)).exp();
            }
            {
                let mut total = 0.0;
                let mut now = 0.0;
                for k in 0..=bins {
                    total += power[k];
                    now += power[k] * target[k] * target[k];
                }
                if total > 0.0 && now > 0.0 {
                    let natural_db = 10.0 * (now / total).log10();
                    let want_db = (1.0 - LAW_SHARE) * natural_db + LAW_SHARE * law_db * weight;
                    let sc = 10.0f64.powf((want_db - natural_db) / 20.0).clamp(0.125, 8.0);
                    for g in target.iter_mut() {
                        *g *= sc;
                    }
                }
            }
            for c in 0..channels {
                let s = &mut spectra[c];
                s[0] = C::new(s[0].re * target[0] as f32, s[0].im * target[bins] as f32);
                for k in 1..bins {
                    s[k].re *= target[k] as f32;
                    s[k].im *= target[k] as f32;
                }
            }
        }
        for c in 0..channels {
            fft.ifft(&spectra[c], &mut frame);
            for i in 0..size {
                let at = start + i as i64;
                if at >= 0 && at < frames {
                    out[c][at as usize] += frame[i] * window[i] * scale;
                }
            }
        }
        start += hop as i64;
    }
    *y = out;
}

// ---------------------------------------------------------------------------------------------------------------
// Texture: granular

pub fn texture_grain_period_ms(grain_ms: f64) -> f64 {
    if grain_ms < 10.0 {
        return 10.0 * (grain_ms.max(1.0) / 10.0).powf(0.2);
    }
    grain_ms.clamp(1.0, 263.0)
}

pub fn texture_flux_spread_ms(grain_ms: f64, flux: f64) -> f64 {
    let period = texture_grain_period_ms(grain_ms);
    0.125 * period * (period / 65.0).min(1.0) * (flux / 25.0).clamp(0.0, 1.0)
}

fn hermite(x: &[f32], n: i64, t: f64) -> f32 {
    let i = t.floor() as i64;
    let f = (t - i as f64) as f32;
    let get = |j: i64| if j >= 0 && j < n { x[j as usize] } else { 0.0 };
    let y0 = get(i - 1);
    let y1 = get(i);
    let y2 = get(i + 1);
    let y3 = get(i + 2);
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + y1
}

#[allow(clippy::too_many_arguments)]
pub fn texture(
    input: &Channels,
    out_frames: i64,
    sample_rate: f64,
    to_source: &dyn Fn(f64) -> f64,
    grain_ms: f64,
    flux: f64,
    seed: u32,
    factor: f64,
) -> Channels {
    let factor = factor.clamp(0.0625, 16.0);
    let mut out = vec![vec![0.0f32; out_frames.max(0) as usize]; input.len()];
    if input.is_empty() || out_frames <= 0 {
        return out;
    }
    let n = input[0].len() as i64;
    let period = texture_grain_period_ms(grain_ms) * sample_rate / 1000.0;
    let length = 2.0 * period;
    let spread = texture_flux_spread_ms(grain_ms, flux) * sample_rate / 1000.0;
    let mut random = Random::new(seed);
    let mut k = -2i64;
    loop {
        let anchor = (k as f64 + 0.5) * period;
        let begin = anchor - 0.5 * period;
        if begin >= out_frames as f64 {
            break;
        }
        let jitter = if spread > 0.0 { spread * random.bipolar() } else { 0.0 };
        let from = to_source(anchor) + jitter;
        let first = 0i64.max(begin.ceil() as i64);
        let last = (out_frames - 1).min((begin + length).floor() as i64);
        for t in first..=last {
            let u = (t as f64 - begin) / length;
            let w = (PI * u).sin() as f32;
            if w <= 0.0 {
                continue;
            }
            let src = from + (t as f64 - anchor) * factor;
            if src < -2.0 || src > n as f64 + 2.0 {
                continue;
            }
            for c in 0..input.len() {
                out[c][t as usize] += w * hermite(&input[c], n, src);
            }
        }
        k += 1;
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Beats: the pitch-aware detector

pub struct PitchTrack {
    pub hop: i64,
    pub semitones: Vec<f32>,
}

pub fn pitch_track(mono: &[f32], frames: i64, sample_rate: f64) -> PitchTrack {
    let mut track = PitchTrack {
        hop: 1.max((sample_rate * 0.005).round() as i64),
        semitones: Vec::new(),
    };
    if frames <= 0 || !(sample_rate > 0.0) {
        return track;
    }
    // decimate to about 11 kHz (a 63-tap windowed-sinc low pass first)
    let down = 1.max((sample_rate / 11025.0).round() as i32);
    let rate = sample_rate / down as f64;
    let mut x: Vec<f32>;
    if down == 1 {
        x = mono[..frames as usize].to_vec();
    } else {
        const TAPS: i32 = 63;
        const HALF: i32 = TAPS / 2;
        let mut h = vec![0.0f32; TAPS as usize];
        let fc = 0.45 / down as f64;
        let mut sum = 0.0f64;
        for i in 0..TAPS {
            let t = (i - HALF) as f64;
            let s = if t == 0.0 {
                2.0 * fc
            } else {
                (2.0 * PI * fc * t).sin() / (PI * t)
            };
            h[i as usize] =
                (s * (0.54 - 0.46 * (2.0 * PI * i as f64 / (TAPS - 1) as f64).cos())) as f32;
            sum += h[i as usize] as f64;
        }
        for v in h.iter_mut() {
            *v = (*v as f64 / sum) as f32;
        }
        x = vec![0.0f32; frames as usize / down as usize + 1];
        for j in 0..x.len() {
            let c = j as i64 * down as i64;
            let mut acc = 0.0f64;
            for i in 0..TAPS {
                let at = c + i as i64 - HALF as i64;
                if at >= 0 && at < frames {
                    acc += mono[at as usize] as f64 * h[i as usize] as f64;
                }
            }
            x[j] = acc as f32;
        }
    }
    let m = x.len() as i64;
    let window = (rate * 0.035).round() as i64;
    let tau_min = 2i64.max((rate / 1000.0).floor() as i64);
    let tau_max = (rate / 60.0).ceil() as i64;
    let count = frames / track.hop + 1;
    track.semitones = vec![f32::NAN; count as usize];
    // the loudest frame's energy (frames 40 dB below it are not pitched)
    let mut loudest = 0.0f64;
    let mut energy = vec![0.0f64; count as usize];
    for i in 0..count {
        let c = (i * track.hop) as f64 / down as f64 - window as f64 / 2.0;
        let c = c as i64;
        let mut e = 0.0;
        for j in 0.max(c)..m.min(c + window) {
            e += x[j as usize] as f64 * x[j as usize] as f64;
        }
        energy[i as usize] = e;
        loudest = loudest.max(e);
    }
    let mut d = vec![0.0f64; tau_max as usize + 2];
    for i in 0..count {
        if !(energy[i as usize] > loudest * 1e-4) {
            continue;
        }
        let c = (i * track.hop) as f64 / down as f64 - window as f64 / 2.0;
        let c = c as i64;
        if c < 0 || c + window + tau_max >= m {
            continue;
        }
        let s = &x[c as usize..];
        // YIN: difference function and its cumulative mean normalisation
        let mut running = 0.0;
        d[0] = 1.0;
        for tau in 1..=tau_max {
            let mut acc = 0.0;
            for j in 0..window {
                let v = s[j as usize] as f64 - s[(j + tau) as usize] as f64;
                acc += v * v;
            }
            running += acc;
            d[tau as usize] = if running > 0.0 {
                acc * tau as f64 / running
            } else {
                1.0
            };
        }
        let mut best = -1i64;
        let mut tau = tau_min;
        while tau < tau_max {
            if d[tau as usize] < 0.15 {
                while tau + 1 < tau_max && d[(tau + 1) as usize] < d[tau as usize] {
                    tau += 1;
                }
                best = tau;
                break;
            }
            tau += 1;
        }
        if best < 0 {
            continue;
        }
        // parabolic refinement
        let a = d[(best - 1) as usize];
        let b = d[best as usize];
        let e = d[(best + 1) as usize];
        let den = a - 2.0 * b + e;
        let t = best as f64 + if den.abs() > 1e-12 { 0.5 * (a - e) / den } else { 0.0 };
        let f0 = rate / t;
        track.semitones[i as usize] = (69.0 + 12.0 * (f0 / 440.0).log2()) as f32;
    }
    track
}

fn voiced(p: &[f32], from: i64, to: i64, v: &mut Vec<f32>) -> i64 {
    v.clear();
    let count = p.len() as i64;
    for i in from..=to {
        if i >= 0 && i < count {
            let s = p[i as usize];
            if !s.is_nan() {
                v.push(s);
            }
        }
    }
    v.len() as i64
}

pub fn pitch_aware_cuts(mono: &[f32], frames: i64, sample_rate: f64, level_cuts: &[i64]) -> Vec<i64> {
    let mut cuts: Vec<i64> = Vec::new();
    if frames < 256 || !(sample_rate > 0.0) {
        return level_cuts.to_vec();
    }
    let track = pitch_track(mono, frames, sample_rate);
    let p = &track.semitones;
    let count = p.len() as i64;
    let hop = track.hop;
    let at = |i: i64| -> f32 {
        if i >= 0 && i < count {
            p[i as usize]
        } else {
            f32::NAN
        }
    };

    // 1. the level detector's cuts, without the ones a pitch glide or vibrato explains
    let mut sum = vec![0.0f64; frames as usize + 1];
    for i in 0..frames {
        sum[i as usize + 1] = sum[i as usize] + mono[i as usize] as f64 * mono[i as usize] as f64;
    }
    let w = 8i64.max((sample_rate * 0.010).round() as i64);
    let rms = |from: i64| -> f64 {
        let from = from.clamp(0, 0.max(frames - w));
        ((sum[(from + w) as usize] - sum[from as usize]) / w as f64).sqrt()
    };
    let max_rms = |from: i64, to: i64| -> f64 {
        let mut m = 0.0f64;
        let mut i = from;
        while i <= to {
            m = m.max(rms(i));
            i += 1.max(w / 4);
        }
        m
    };
    let mut v1: Vec<f32> = Vec::new();
    let mut v2: Vec<f32> = Vec::new();
    for &c in level_cuts {
        let before = max_rms(
            c - (sample_rate * 0.040) as i64,
            c - (sample_rate * 0.005) as i64 - w,
        );
        let after = max_rms(c, c + (sample_rate * 0.025) as i64);
        let rise_db = 20.0 * ((after + 1e-12) / (before + 1e-12)).log10();
        let i = c / hop;
        let span = (0.030 * sample_rate / hop as f64).round() as i64;
        let nb = voiced(p, i - 2 * span, i - 1, &mut v1);
        let na = voiced(p, i + 1, i + 2 * span, &mut v2);
        let pitched = nb >= span && na >= span;
        let moves = pitched && (median(v2.clone()) - median(v1.clone())).abs() > 0.25;
        if rise_db < 6.0 && moves {
            continue;
        }
        cuts.push(c);
    }

    // 2. legato pitch steps
    let f = |ms: f64| -> i64 { (ms * 0.001 * sample_rate / hop as f64).round() as i64 };
    let drift = |from: i64, to: i64| -> f64 {
        let mut n = 0.0;
        let mut sx = 0.0;
        let mut sy = 0.0;
        let mut sxx = 0.0;
        let mut sxy = 0.0;
        for k in from..=to {
            let y = at(k);
            if !y.is_nan() {
                n += 1.0;
                sx += k as f64;
                sy += y as f64;
                sxx += (k * k) as f64;
                sxy += k as f64 * y as f64;
            }
        }
        let den = n * sxx - sx * sx;
        if n >= 3.0 && den > 0.0 {
            (n * sxy - sx * sy) / den * (to - from) as f64
        } else {
            0.0
        }
    };
    let n3 = f(15.0);
    let n12 = f(60.0);
    let n30 = f(150.0);
    let mut jump = vec![0.0f64; count as usize];
    let mut base = vec![0.0f64; count as usize];
    for i in n12..count - n12 {
        if voiced(p, i - n12, i - n3, &mut v1) < (n12 - n3) * 2 / 3
            || voiced(p, i + n3, i + n12, &mut v2) < (n12 - n3) * 2 / 3
        {
            continue;
        }
        let mb = median(v1.clone());
        let ma = median(v2.clone());
        let j = ma - mb;
        if j.abs() < 0.8 {
            continue;
        }
        if drift(i - n12, i - n3).abs() > 0.35 * j.abs()
            || drift(i + n3, i + n12).abs() > 0.35 * j.abs()
        {
            continue;
        }
        if voiced(p, i - n30, i - n12, &mut v1) < (n30 - n12) / 2
            || voiced(p, i + n12, i + n30, &mut v2) < (n30 - n12) / 2
        {
            continue;
        }
        {
            let far = median(v2.clone()) - median(v1.clone());
            if far * j <= 0.0 || far.abs() < 0.5 * j.abs() {
                continue;
            }
        }
        if rms((frames - w).min((i + n3) * hop)) < 0.5 * rms(0.max((i - n12) * hop))
            || rms((frames - w).min((i + n12) * hop)) < 0.5 * rms(0.max((i - n12) * hop))
        {
            continue;
        }
        let mut between = 0;
        for k in i - n12..=i + n12 {
            let s = at(k);
            if !s.is_nan() {
                let u = (s as f64 - mb) / j;
                between += if u > 0.15 && u < 0.85 { 1 } else { 0 };
            }
        }
        if between > f(60.0) {
            continue;
        }
        jump[i as usize] = j;
        base[i as usize] = mb;
    }
    let mut steps: Vec<i64> = Vec::new();
    let lag = (0.012 * sample_rate).round() as i64;
    for i in 0..count {
        let j = jump[i as usize];
        if j == 0.0 {
            continue;
        }
        let mut peak = true;
        let mut k = 0.max(i - n12);
        while k <= (count - 1).min(i + n12) && peak {
            if k != i && (jump[k as usize].abs() > j.abs() || (jump[k as usize].abs() == j.abs() && k < i)) {
                peak = false;
            }
            k += 1;
        }
        if !peak {
            continue;
        }
        let mut cross = i;
        for k in i - n12..=i + n12 {
            let s = at(k);
            if !s.is_nan() && (s as f64 - base[i as usize]) / j >= 0.5 {
                cross = k;
                break;
            }
        }
        steps.push(0.max(cross * hop - lag));
    }
    // 3. re-articulations of a held sound
    {
        let step = 1.max(w / 4);
        let ms = |v: f64| -> i64 { (v * 0.001 * sample_rate).round() as i64 };
        let mut t = ms(60.0);
        while t + ms(80.0) < frames {
            let here = rms(t);
            if here <= 0.0 || rms(t - step) < here || rms(t + step) < here {
                t += step;
                continue;
            }
            let mut before = 1e30f64;
            let mut before_max = 0.0f64;
            let mut u = t - ms(50.0);
            while u <= t - ms(25.0) {
                before = before.min(rms(u));
                before_max = before_max.max(rms(u));
                u += step;
            }
            if !(before > 0.0) || before_max > 1.4 * before || here > before * 0.25 {
                t += step;
                continue;
            }
            if at((t - ms(40.0)) / hop).is_nan() || at((t + ms(60.0)) / hop).is_nan() {
                t += step;
                continue;
            }
            let mut back = -1i64;
            let mut u = t;
            while u <= t + ms(60.0) {
                if rms(u) >= before * 0.7 {
                    back = u;
                    break;
                }
                u += step;
            }
            if back < 0 {
                t += step;
                continue;
            }
            let mut steepest = t;
            let mut rise = -1.0;
            let mut u = t;
            while u < back {
                let d = rms(u + step) - rms(u);
                if d > rise {
                    rise = d;
                    steepest = u + w;
                }
                u += step;
            }
            steps.push(steepest);
            t = back;
        }
    }
    let near = (sample_rate * 0.050) as i64;
    for &s in &steps {
        if !cuts.iter().any(|&c| (c - s).abs() < near) {
            cuts.push(s);
        }
    }
    cuts.sort_unstable();
    cuts.retain(|&c| c > 0 && c < frames);
    cuts
}
