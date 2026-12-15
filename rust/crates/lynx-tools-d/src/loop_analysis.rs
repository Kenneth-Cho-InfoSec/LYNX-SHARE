//! Loop analysis (`src/core/LoopAnalysis.cpp`): the key and tempo detectors for the user's own loops, their
//! options, `analyse` and the result text. The cache / text form and the worker `Service` already live in
//! `lynx-platform::loop_info`; this port keeps the detector half the `loop_accuracy` tool drives.
//!
//! The legacy detectors are the ports in `lynx-ui-e` (`key_follow`) and `lynx-engine-g` (`tempo_detect`).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lynx_engine::time_stretch::SampleData;
use lynx_engine_g::tempo_detect;
use lynx_ui_e::key_follow::{self, LoopKey};
use lynx_ui_e::preview_tempo;

const PI: f64 = 3.141592653589793;

/// Longest file analysed; the audio detectors read at most this much.
pub const MAX_SECONDS: f64 = 70.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TempoSource {
    #[default]
    None,
    Acid,
    Name,
    Detected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum KeySource {
    #[default]
    None,
    Name,
    Detected,
}

#[derive(Clone, Debug, Default)]
pub struct Result {
    pub seconds: f64,
    pub bpm: f64,
    pub tempo_confidence: f64,
    pub beats: f64,
    pub whole_beats: bool,
    pub tempo_source: TempoSource,
    pub key: Option<LoopKey>,
    pub key_confidence: f32,
    pub key_source: KeySource,
}

impl Result {
    pub fn is_loop(&self) -> bool {
        self.whole_beats && self.bpm > 0.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct KeyOptions {
    pub profile: i32,
    pub compress: bool,
    pub harmonics: i32,
    pub harmonic_weight: f64,
    pub bass_weight: f64,
    pub bass_hz: f64,
    pub low_hz: f64,
    pub high_hz: f64,
    pub min_correlation: f64,
    pub min_margin: f64,
    pub min_pitch_classes: i32,
    pub min_chords: i32,
    pub tonic_decision: bool,
    pub tonic_bass: f64,
    pub tonic_start: f64,
    pub start_seconds: f64,
    pub hpss: bool,
    pub hpss_frames: i32,
}

impl Default for KeyOptions {
    fn default() -> Self {
        Self {
            profile: 2,
            compress: false,
            harmonics: 1,
            harmonic_weight: 0.6,
            bass_weight: 0.0,
            bass_hz: 200.0,
            low_hz: 55.0,
            high_hz: 2100.0,
            min_correlation: 0.6,
            min_margin: 0.05,
            min_pitch_classes: 4,
            min_chords: 2,
            tonic_decision: true,
            tonic_bass: 1.0,
            tonic_start: 2.0,
            start_seconds: 0.5,
            hpss: true,
            hpss_frames: 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TempoOptions {
    pub min_confidence: f64,
    pub min_bpm: f64,
    pub max_bpm: f64,
    pub circular: bool,
    pub loop_candidates: bool,
    pub loop_share: f64,
    pub octave_walk: bool,
    pub backbeat_level: f64,
    pub backbeat_ratio: f64,
    pub kick_level: f64,
    pub kick_ratio: f64,
    pub loop_confidence: f64,
    pub detector_octave: bool,
    pub prior_centre: f64,
    pub prior_sigma: f64,
    pub whole_tolerance: f64,
}

impl Default for TempoOptions {
    fn default() -> Self {
        Self {
            min_confidence: 0.35,
            min_bpm: 70.0,
            max_bpm: 180.0,
            circular: true,
            loop_candidates: true,
            loop_share: 0.6,
            octave_walk: true,
            backbeat_level: 2.0,
            backbeat_ratio: 1.5,
            kick_level: 2.0,
            kick_ratio: 2.0,
            loop_confidence: 0.5,
            detector_octave: true,
            prior_centre: 112.0,
            prior_sigma: 0.8,
            whole_tolerance: 0.02,
        }
    }
}

fn key_options_cell() -> &'static Mutex<KeyOptions> {
    static O: OnceLock<Mutex<KeyOptions>> = OnceLock::new();
    O.get_or_init(|| Mutex::new(KeyOptions::default()))
}

fn tempo_options_cell() -> &'static Mutex<TempoOptions> {
    static O: OnceLock<Mutex<TempoOptions>> = OnceLock::new();
    O.get_or_init(|| Mutex::new(TempoOptions::default()))
}

pub fn key_options() -> MutexGuard<'static, KeyOptions> {
    key_options_cell().lock().unwrap()
}

pub fn tempo_options() -> MutexGuard<'static, TempoOptions> {
    tempo_options_cell().lock().unwrap()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Tempo {
    pub bpm: f64,
    pub confidence: f64,
    pub beats: f64,
}

fn fft_in_place(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let angle = 2.0 * PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        let (wr, wi) = (angle.cos(), angle.sin());
        let mut i = 0;
        while i < n {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (a, b) = (i + k, i + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
            i += len;
        }
        len <<= 1;
    }
}

struct Bands {
    flux: [Vec<f32>; 4],
    kick: Vec<f32>,
    snare: Vec<f32>,
    hop_seconds: f64,
}

fn band_flux(audio: &SampleData, frames: usize) -> Bands {
    let rate = audio.sample_rate;
    let hop = (0.005 * rate).round().max(16.0) as usize;
    let hop_seconds = hop as f64 / rate;
    let hops = frames / hop;
    let mut out = Bands { flux: std::array::from_fn(|_| Vec::new()), kick: Vec::new(), snare: Vec::new(), hop_seconds };
    if hops < 8 {
        return out;
    }
    let l = &audio.left;
    let r = if audio.right.is_empty() { None } else { Some(&audio.right) };
    let coefficient = |hz: f64| (1.0 - (-2.0 * PI * hz / rate).exp()) as f32;
    let (a_low, a_mid, a_beat, a_snare) = (coefficient(150.0), coefficient(2000.0), coefficient(300.0), coefficient(1000.0));
    let (mut low, mut mid, mut beat, mut snare_low) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut previous = [0.0f32; 4];
    let (mut last_low, mut last_rest) = (0.0f64, 0.0f64);
    for f in &mut out.flux {
        f.reserve(hops);
    }
    out.kick.reserve(hops);
    out.snare.reserve(hops);
    for h in 0..hops {
        let mut e = [0.0f64; 4];
        let mut e_snare = 0.0f64;
        for i in h * hop..h * hop + hop {
            let x = match r {
                Some(r) => 0.5f32 * (l[i] + r[i]),
                None => l[i],
            };
            low += a_low * (x - low);
            mid += a_mid * (x - mid);
            beat += a_beat * (x - beat);
            snare_low += a_snare * (x - snare_low);
            let b = [low, mid - low, x - mid, beat];
            for k in 0..4 {
                e[k] += b[k] as f64 * b[k] as f64;
            }
            let d = x - snare_low;
            e_snare += d as f64 * d as f64;
        }
        for k in 0..4 {
            let level = (1.0e-10 + e[k] / hop as f64).ln() as f32;
            out.flux[k].push(if h > 0 { (level - previous[k]).max(0.0) } else { 0.0 });
            previous[k] = level;
        }
        let low_now = e[0] / hop as f64;
        let rest_now = e_snare / hop as f64;
        out.kick.push((low_now - last_low).max(0.0) as f32);
        out.snare.push((rest_now - last_rest).max(0.0) as f32);
        last_low = low_now;
        last_rest = rest_now;
    }
    let half = (0.2 / hop_seconds).round().max(1.0) as usize;
    for curve in &mut out.flux {
        let mut prefix = vec![0.0f64; curve.len() + 1];
        for i in 0..curve.len() {
            prefix[i + 1] = prefix[i] + curve[i] as f64;
        }
        let mut o = vec![0.0f32; curve.len()];
        for i in 0..curve.len() {
            let a = if i > half { i - half } else { 0 };
            let b = curve.len().min(i + half + 1);
            o[i] = (curve[i] - ((prefix[b] - prefix[a]) / (b - a) as f64) as f32).max(0.0);
        }
        *curve = o;
    }
    out
}

fn blur(input: &[f32], hop_seconds: f64) -> Vec<f32> {
    let radius = (0.015 / hop_seconds).round().max(1.0) as i64;
    let mut out = vec![0.0f32; input.len()];
    for i in 0..input.len() {
        let mut sum = 0.0f64;
        let mut weights = 0.0f64;
        for k in -radius..=radius {
            let j = i as i64 + k;
            if j < 0 || j >= input.len() as i64 {
                continue;
            }
            let w = (radius + 1 - k.abs()) as f64;
            sum += w * input[j as usize] as f64;
            weights += w;
        }
        out[i] = (sum / weights) as f32;
    }
    out
}

fn sample_at(c: &[f32], x: f64, circular: bool) -> f64 {
    let n = c.len() as f64;
    let mut x = x;
    if circular {
        x = (x % n + n) % n;
    }
    if x < 0.0 || x > n - 1.0 {
        return 0.0;
    }
    let i = x as usize;
    let f = x - i as f64;
    let j = (i + 1).min(c.len() - 1);
    c[i] as f64 * (1.0 - f) + c[j] as f64 * f
}

#[derive(Clone, Copy, Default)]
struct Pulse {
    strength: f64,
    phase: f64,
}

fn pulse_strength(curve: &[f32], period: f64, circular: bool) -> Pulse {
    let mut best = Pulse::default();
    if curve.is_empty() || period < 2.0 {
        return best;
    }
    let mean = curve.iter().map(|&v| v as f64).sum::<f64>() / curve.len() as f64;
    let steps = (period.ceil() as i32).max(8);
    for s in 0..steps {
        let phase = period * s as f64 / steps as f64;
        let mut sum = 0.0;
        let mut count = 0;
        let mut x = phase;
        while x <= curve.len() as f64 - 1.0 {
            sum += sample_at(curve, x, circular);
            count += 1;
            x += period;
        }
        if count == 0 {
            continue;
        }
        let v = sum / count as f64 - mean;
        if v > best.strength {
            best = Pulse { strength: v, phase };
        }
    }
    best
}

struct Comb {
    r: Vec<f64>,
    hop_seconds: f64,
}

impl Comb {
    fn new(curve: &[f32], hop: f64, min_bpm: f64, circular: bool) -> Self {
        let n = curve.len();
        const HARMONICS: f64 = 4.0;
        let max_lag = (HARMONICS * 60.0 / (min_bpm * hop)).ceil() as usize + 2;
        let size = (max_lag + 1).min(if circular { n } else if n > max_lag + 8 { max_lag + 1 } else { 0 });
        let mut r = vec![0.0f64; size];
        for lag in 1..r.len() {
            let mut sum = 0.0f64;
            if circular {
                for i in 0..n {
                    sum += curve[i] as f64 * curve[(i + n - lag) % n] as f64;
                }
            } else {
                for i in lag..n {
                    sum += curve[i] as f64 * curve[i - lag] as f64;
                }
            }
            r[lag] = sum / if circular { n } else { n - lag } as f64;
        }
        Self { r, hop_seconds: hop }
    }

    fn at(&self, lag: f64) -> f64 {
        let i = lag as usize;
        if i + 1 >= self.r.len() {
            return 0.0;
        }
        let f = lag - i as f64;
        self.r[i] * (1.0 - f) + self.r[i + 1] * f
    }

    fn score(&self, bpm: f64) -> f64 {
        let period = 60.0 / (bpm * self.hop_seconds);
        let mut s = 0.0;
        for k in 1..=4 {
            s += self.at(period * k as f64) / k as f64;
        }
        s
    }
}

fn refine(curve: &[f32], hop_seconds: f64, bpm: f64, circular: bool) -> f64 {
    let n = curve.len();
    let direct = |lag: f64| -> f64 {
        let whole = lag as usize;
        let f = (lag - whole as f64) as f32;
        if whole + 2 >= n {
            return 0.0;
        }
        let mut sum = 0.0f64;
        if circular {
            for i in 0..n {
                sum += curve[i] as f64
                    * (curve[(i + n - whole) % n] * (1.0 - f) + curve[(i + 2 * n - whole - 1) % n] * f) as f64;
            }
        } else {
            for i in whole + 1..n {
                sum += curve[i] as f64
                    * (curve[i - whole] * (1.0 - f) + curve[i - whole - 1] * f) as f64;
            }
        }
        sum / if circular { n } else { n - whole } as f64
    };
    let period = 60.0 / (bpm * hop_seconds);
    let periods = ((n as f64 * if circular { 1.0 } else { 0.5 } / period) as i32).clamp(1, 16);
    let fine = |b: f64| -> f64 {
        let p = 60.0 / (b * hop_seconds);
        let mut s = 0.0;
        for k in 1..=periods {
            s += direct(p * k as f64);
        }
        s
    };
    let mut best = bpm;
    let mut best_score = fine(bpm);
    for step in -50..=50 {
        if step != 0 {
            let b = bpm * (1.0 + 0.0002 * step as f64);
            let v = fine(b);
            if v > best_score {
                best_score = v;
                best = b;
            }
        }
    }
    best
}

pub fn detect_tempo(audio: &SampleData) -> Tempo {
    let mut out = Tempo::default();
    let o = *tempo_options();
    let rate = audio.sample_rate;
    if !(rate > 0.0) || audio.frames() < (2.0 * rate) as i64 {
        return out;
    }
    let frames = (audio.frames() as usize).min((MAX_SECONDS * rate) as usize);
    let seconds = audio.frames() as f64 / rate;
    let bands = band_flux(audio, frames);
    if bands.flux[0].len() < 16 {
        return out;
    }
    let hop_seconds = bands.hop_seconds;
    let n = bands.flux[0].len();
    let mut all = vec![0.0f32; n];
    for i in 0..n {
        all[i] = bands.flux[0][i] + bands.flux[1][i] + bands.flux[2][i];
    }
    all = blur(&all, hop_seconds);
    let mut energy = 0.0f64;
    for &v in &all {
        energy += (v * v) as f64;
    }
    if energy <= 1.0e-9 {
        return out;
    }
    let circular = seconds <= MAX_SECONDS && o.circular;
    let (min_bpm, max_bpm) = (o.min_bpm, o.max_bpm);
    let comb = Comb::new(&all, hop_seconds, 50.0, circular);
    if comb.r.is_empty() {
        return out;
    }
    let mut best = 0.0;
    let mut best_score = 0.0;
    let mut mean = 0.0;
    let mut count = 0;
    let mut b = 50.0;
    while b <= 220.0 {
        let v = comb.score(b);
        mean += v;
        count += 1;
        if v > best_score {
            best_score = v;
            best = b;
        }
        b *= 1.0005;
    }
    mean /= count.max(1) as f64;
    if best_score <= 0.0 {
        return out;
    }
    out.confidence = ((best_score - mean) / best_score).clamp(0.0, 1.0);
    let mut bpm = best;
    if o.loop_candidates && seconds <= MAX_SECONDS {
        const COUNTS: [(i32, f64); 10] = [
            (4, 1.0),
            (8, 1.0),
            (16, 1.0),
            (32, 1.0),
            (64, 1.0),
            (12, 0.9),
            (24, 0.9),
            (48, 0.9),
            (2, 0.85),
            (6, 0.8),
        ];
        let mut loop_best = 0.0;
        let mut loop_score = 0.0;
        for &(beats, prior) in &COUNTS {
            let b = 60.0 * beats as f64 / seconds;
            if b < 50.0 || b > 220.0 {
                continue;
            }
            let v = comb.score(b) * prior;
            if v > loop_score {
                loop_score = v;
                loop_best = b;
            }
        }
        if loop_best > 0.0 && loop_score >= o.loop_share * best_score {
            bpm = loop_best;
            if loop_score >= 0.9 * best_score {
                out.confidence = out.confidence.max(o.loop_confidence);
            }
        }
    }
    let period = |b: f64| 60.0 / (b * hop_seconds);
    let kick = blur(&bands.kick, hop_seconds);
    let snare = blur(&bands.snare, hop_seconds);
    let mean_of = |c: &[f32]| if c.is_empty() { 0.0 } else { c.iter().map(|&v| v as f64).sum::<f64>() / c.len() as f64 };
    let snare_mean = mean_of(&snare);
    let kick_mean = mean_of(&kick);
    let backbeat = |b: f64| -> f64 {
        let p = period(b);
        let bar = pulse_strength(&kick, 2.0 * p, circular);
        let (mut on, mut off, mut kick_on, mut kick_off) = (0.0, 0.0, 0.0, 0.0);
        let (mut n_on, mut n_off) = (0, 0);
        let mut x = bar.phase;
        while x <= n as f64 - 1.0 {
            on += sample_at(&snare, x, circular);
            kick_on += sample_at(&kick, x, circular);
            n_on += 1;
            off += sample_at(&snare, x + p, circular);
            kick_off += sample_at(&kick, x + p, circular);
            n_off += 1;
            x += 2.0 * p;
        }
        if n_on == 0 || n_off == 0 || snare_mean <= 0.0 || kick_mean <= 0.0 {
            return 0.0;
        }
        on /= n_on as f64;
        off /= n_off as f64;
        kick_on /= n_on as f64;
        kick_off /= n_off as f64;
        if !(off > o.backbeat_level * snare_mean && off > o.backbeat_ratio * on) {
            return 0.0;
        }
        if o.kick_ratio > 0.0 && !(kick_on > o.kick_level * kick_mean && kick_on > o.kick_ratio * kick_off) {
            return 0.0;
        }
        off / snare_mean
    };
    let prior = |b: f64| {
        let octaves = (b / o.prior_centre).log2();
        (-0.5 * octaves * octaves / (o.prior_sigma * o.prior_sigma)).exp()
    };
    if o.octave_walk {
        let mut family = Vec::new();
        let mut b = bpm;
        while b >= min_bpm * 0.99 {
            family.push(b);
            b /= 2.0;
        }
        let mut b = bpm * 2.0;
        while b <= max_bpm * 1.01 {
            family.push(b);
            b *= 2.0;
        }
        let mut chosen = 0.0;
        let mut strongest = 0.0;
        for &b in &family {
            if b >= min_bpm * 0.99 && b <= max_bpm * 1.01 {
                let v = backbeat(b);
                if v > strongest {
                    strongest = v;
                    chosen = b;
                }
            }
        }
        if chosen <= 0.0 && o.detector_octave {
            let legacy = tempo_detect::detect(
                &audio.left,
                if audio.right.is_empty() { None } else { Some(&audio.right) },
                frames,
                rate,
                Default::default(),
            )
            .bpm;
            for &b in &family {
                if legacy > 0.0 && b >= min_bpm * 0.99 && b <= max_bpm * 1.01 && (legacy / b - 1.0).abs() < 0.02 {
                    chosen = b;
                }
            }
        }
        if chosen <= 0.0 {
            let mut best_prior = -1.0;
            for &b in &family {
                if b >= min_bpm * 0.99 && b <= max_bpm * 1.01 {
                    let v = comb.score(b) * prior(b);
                    if v > best_prior {
                        best_prior = v;
                        chosen = b;
                    }
                }
            }
        }
        if chosen > 0.0 {
            bpm = chosen;
        }
    }
    while bpm < min_bpm {
        bpm *= 2.0;
    }
    while bpm > max_bpm {
        bpm /= 2.0;
    }
    let fine = refine(&all, hop_seconds, bpm, circular);
    out.bpm = fine;
    let beats = seconds * fine / 60.0;
    let whole = beats.round();
    if whole >= 2.0 && (beats - whole).abs() <= o.whole_tolerance * (whole / 8.0).max(1.0) {
        out.bpm = whole * 60.0 / seconds;
    }
    out.beats = seconds * out.bpm / 60.0;
    out
}

#[derive(Clone, Copy)]
struct Profile {
    major: [f64; 12],
    minor: [f64; 12],
}

fn profile(which: i32) -> Profile {
    const KK: Profile = Profile {
        major: [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88],
        minor: [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17],
    };
    const TEMPERLEY: Profile = Profile {
        major: [0.748, 0.060, 0.488, 0.082, 0.670, 0.460, 0.096, 0.715, 0.104, 0.366, 0.057, 0.400],
        minor: [0.712, 0.084, 0.474, 0.618, 0.049, 0.460, 0.105, 0.747, 0.404, 0.067, 0.133, 0.330],
    };
    const SIMPLE: Profile =
        Profile { major: [2.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 2.0, 0.0, 1.0, 0.0, 1.0], minor: [2.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 2.0, 1.0, 0.0, 0.5, 0.5] };
    if which == 1 {
        TEMPERLEY
    } else if which == 2 {
        SIMPLE
    } else {
        KK
    }
}

fn correlate(x: &[f64; 12], p: &[f64; 12], root: i32) -> f64 {
    let (mut mx, mut my) = (0.0, 0.0);
    for i in 0..12 {
        mx += x[i];
        my += p[i];
    }
    mx /= 12.0;
    my /= 12.0;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        let a = x[(i + root as usize) % 12] - mx;
        let b = p[i] - my;
        sxy += a * b;
        sxx += a * a;
        syy += b * b;
    }
    if sxx > 0.0 && syy > 0.0 { sxy / (sxx * syy).sqrt() } else { 0.0 }
}

fn relative_major_root(k: &LoopKey) -> i32 {
    (k.root + if k.minor { 3 } else { 0 }) % 12
}

fn median(values: &mut [f32]) -> f32 {
    let mid = values.len() / 2;
    let (_, m, _) = values.select_nth_unstable_by(mid, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    *m
}

pub fn detect_key(audio: &SampleData) -> key_follow::Detection {
    let o = *key_options();
    let mut out = key_follow::Detection { key: None, correlation: 0.0, margin: 0.0, chroma: vec![0.0; 12] };
    let rate = if audio.sample_rate > 0.0 { audio.sample_rate } else { 44100.0 };
    let total = (audio.frames() as usize).min((rate * 30.0) as usize);
    const N: usize = 8192;
    const HOP: usize = 4096;
    if total < N {
        return out;
    }
    let l = &audio.left;
    let r = if audio.right.is_empty() { None } else { Some(&audio.right) };
    let window: Vec<f64> = (0..N).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / (N - 1) as f64).cos()).collect();
    let lo = 2.max((o.low_hz * N as f64 / rate).floor() as i32);
    let hi = ((N / 2 - 2) as i32).min((o.high_hz * N as f64 / rate).ceil() as i32);
    let first = 1.max(lo - 26);
    let last = ((N / 2 - 1) as i32).min(hi + 26);
    let width = (last - first + 1) as usize;
    let mut frames: Vec<Vec<f32>> = Vec::new();
    let mut re = vec![0.0f64; N];
    let mut im = vec![0.0f64; N];
    let mut start = 0;
    while start + N <= total {
        for i in 0..N {
            let x = match r {
                Some(r) => 0.5 * (l[start + i] as f64 + r[start + i] as f64),
                None => l[start + i] as f64,
            };
            re[i] = x * window[i];
            im[i] = 0.0;
        }
        fft_in_place(&mut re, &mut im, false);
        let mut m = vec![0.0f32; width];
        for k in 0..width {
            m[k] = re[first as usize + k].hypot(im[first as usize + k]) as f32;
        }
        frames.push(m);
        start += HOP;
    }
    if o.hpss && frames.len() >= 3 {
        let t = frames.len();
        let mut harmonic = vec![vec![0.0f32; width]; t];
        let mut buf: Vec<f32> = Vec::new();
        for f in 0..t {
            for k in 0..width {
                buf.clear();
                let g0 = 0.max(f as i32 - o.hpss_frames) as usize;
                let g1 = (t as i32 - 1).min(f as i32 + o.hpss_frames) as usize;
                for g in g0..=g1 {
                    buf.push(frames[g][k]);
                }
                harmonic[f][k] = median(&mut buf);
            }
        }
        for f in 0..t {
            let row = &frames[f];
            let mut masked = vec![0.0f32; width];
            for k in 0..width {
                buf.clear();
                let j0 = if k >= 8 { k - 8 } else { 0 };
                let j1 = (width - 1).min(k + 8);
                for j in j0..=j1 {
                    buf.push(row[j]);
                }
                let h = harmonic[f][k];
                let pmed = median(&mut buf);
                masked[k] = if h >= pmed { row[k] } else { 0.0 };
            }
            frames[f] = masked;
        }
    }
    let mut chroma = [0.0f64; 12];
    let mut bass = [0.0f64; 12];
    let mut start_profile = [0.0f64; 12];
    let start_frames = (o.start_seconds * rate / HOP as f64).round().max(1.0) as usize;
    let mut chords: Vec<i32> = Vec::new();
    for frame_index in 0..frames.len() {
        let row = &frames[frame_index];
        let mag = |k: i32| row[(k - first) as usize] as f64;
        let before = chroma;
        for k in lo..=hi {
            let m = mag(k);
            if m <= 0.0 || m <= mag(k - 1) || m < mag(k + 1) {
                continue;
            }
            let mut local = 0.0;
            let mut count = 0;
            for j in first.max(k - 24)..=last.min(k + 24) {
                if (j - k).abs() > 2 {
                    local += mag(j);
                    count += 1;
                }
            }
            local /= count.max(1) as f64;
            if m < 4.0 * local {
                continue;
            }
            let (a, c) = (mag(k - 1), mag(k + 1));
            let denom = a - 2.0 * m + c;
            let delta = if denom != 0.0 { 0.5 * (a - c) / denom } else { 0.0 };
            let freq = (k as f64 + delta) * rate / N as f64;
            let midi = 69.0 + 12.0 * (freq / 440.0).log2();
            let mut w = m - local;
            if o.compress {
                w = w.sqrt();
            }
            let pc = ((midi.round() as i32 % 12) + 12) % 12;
            chroma[pc as usize] += w;
            if o.harmonics > 1 {
                const SHIFT: [i32; 5] = [0, 0, 12, 19, 24];
                for h in 2..=o.harmonics.min(4) {
                    let below = (midi.round() as i32 - SHIFT[h as usize]) % 12;
                    chroma[((below + 12) % 12) as usize] += w * o.harmonic_weight.powi(h - 1);
                }
            }
            if freq < o.bass_hz {
                bass[pc as usize] += w;
            }
            if frame_index < start_frames {
                start_profile[pc as usize] += w;
            }
        }
        let mut added = [0.0f64; 12];
        let mut added_sum = 0.0;
        for i in 0..12 {
            added[i] = chroma[i] - before[i];
            added_sum += added[i];
        }
        if added_sum > 0.0 {
            let mut mask = 0;
            for _ in 0..3 {
                let mut top = 0;
                for i in 1..12 {
                    if added[i] > added[top] {
                        top = i;
                    }
                }
                if added[top] <= 0.0 {
                    break;
                }
                mask |= 1 << top;
                added[top] = -1.0;
            }
            if !chords.contains(&mask) {
                chords.push(mask);
            }
        }
    }
    let mut sum = 0.0;
    let mut bass_sum = 0.0;
    for i in 0..12 {
        sum += chroma[i];
        bass_sum += bass[i];
    }
    if sum <= 0.0 {
        return out;
    }
    let mut x = [0.0f64; 12];
    for i in 0..12 {
        x[i] = chroma[i] / sum + if bass_sum > 0.0 { o.bass_weight * bass[i] / bass_sum } else { 0.0 };
        out.chroma[i] = (chroma[i] / sum) as f32;
    }
    let p = profile(o.profile);
    let mut scores: Vec<(LoopKey, f64)> = Vec::new();
    for root in 0..12 {
        scores.push((LoopKey { root, minor: false }, correlate(&x, &p.major, root)));
        scores.push((LoopKey { root, minor: true }, correlate(&x, &p.minor, root)));
    }
    scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let best = scores[0];
    let mut other = -1.0;
    for &(k, v) in &scores {
        if relative_major_root(&k) != relative_major_root(&best.0) {
            other = v;
            break;
        }
    }
    out.correlation = best.1 as f32;
    out.margin = (best.1 - other) as f32;
    let mut strong = 0;
    for v in &out.chroma {
        if *v >= 0.05 {
            strong += 1;
        }
    }
    if best.1 >= o.min_correlation && best.1 - other >= o.min_margin && strong >= o.min_pitch_classes && chords.len() as i32 >= o.min_chords {
        out.key = Some(best.0);
    }
    if out.key.is_some() && o.tonic_decision {
        let start_sum: f64 = start_profile.iter().sum();
        let mut t = [0.0f64; 12];
        for i in 0..12 {
            t[i] = chroma[i] / sum
                + if bass_sum > 0.0 { o.tonic_bass * bass[i] / bass_sum } else { 0.0 }
                + if start_sum > 0.0 { o.tonic_start * start_profile[i] / start_sum } else { 0.0 };
        }
        let major_root = relative_major_root(&out.key.unwrap());
        let minor_root = (major_root + 9) % 12;
        let tonic = |root: i32| t[root as usize] + 0.5 * t[((root + 7) % 12) as usize];
        out.key = Some(if tonic(minor_root) > tonic(major_root) { LoopKey { root: minor_root, minor: true } } else { LoopKey { root: major_root, minor: false } });
    }
    out
}

pub fn analyse(audio: &SampleData, file_name: &str, use_name_and_acid: bool) -> Result {
    let mut out = Result::default();
    if audio.frames() == 0 || !(audio.sample_rate > 0.0) {
        return out;
    }
    out.seconds = audio.frames() as f64 / audio.sample_rate;
    if out.seconds > MAX_SECONDS {
        return out;
    }
    if use_name_and_acid {
        let quick = preview_tempo::quick(audio.frames() as usize, audio.sample_rate, audio.acid_beats, file_name);
        if quick.bpm > 0.0 {
            out.bpm = quick.bpm;
            out.tempo_confidence = 1.0;
            out.tempo_source = if quick.source == preview_tempo::Source::Acid { TempoSource::Acid } else { TempoSource::Name };
        }
    }
    if out.bpm <= 0.0 && out.seconds >= preview_tempo::MIN_DETECT_SECONDS {
        let t = detect_tempo(audio);
        if t.bpm > 0.0 && t.confidence >= tempo_options().min_confidence {
            out.bpm = t.bpm;
            out.tempo_confidence = t.confidence;
            out.tempo_source = TempoSource::Detected;
        }
    }
    if out.bpm > 0.0 {
        out.beats = out.seconds * out.bpm / 60.0;
        out.whole_beats = out.beats >= 3.9 && (out.beats - out.beats.round()).abs() <= 0.04;
    }
    if use_name_and_acid {
        if let Some(k) = key_follow::key_in_name(file_name) {
            out.key = Some(k);
            out.key_confidence = 1.0;
            out.key_source = KeySource::Name;
        }
    }
    if out.key.is_none() {
        let d = detect_key(audio);
        if let Some(k) = d.key {
            out.key = Some(k);
            out.key_confidence = (d.margin * 5.0).clamp(0.0, 1.0);
            out.key_source = KeySource::Detected;
        }
    }
    out
}

pub fn tempo_text(r: &Result) -> String {
    if !(r.bpm > 0.0) {
        return String::new();
    }
    let whole = (r.bpm - r.bpm.round()).abs() < 0.05;
    if whole { format!("{:.0} BPM", r.bpm) } else { format!("{:.1} BPM", r.bpm) }
}

pub fn key_text(r: &Result, short_form: bool) -> String {
    let Some(k) = r.key else { return String::new() };
    format!(
        "{}{}",
        root_name(k.root),
        match (short_form, k.minor) {
            (true, true) => " min",
            (true, false) => " maj",
            (false, true) => " minor",
            (false, false) => " major",
        }
    )
}

pub fn root_name(root: i32) -> &'static str {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    NAMES[root.rem_euclid(12) as usize]
}


// --- the cache --------------------------------------------------------------------------------------------------------

/// A file's identity in the cache: path, size and modification time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub path: String,
    pub size: i64,
    pub modified: i64,
}

struct CacheInner {
    entries: HashMap<String, (Stamp, Result)>,
    order: Vec<String>,
}

/// Results kept per file (path + size + modification time). `shared` is the one the Service fills.
pub struct Cache {
    lock: Mutex<CacheInner>,
}

impl Cache {
    /// Entries; the oldest half goes beyond it.
    pub const CAPACITY: usize = 8192;

    pub fn new() -> Self {
        Self { lock: Mutex::new(CacheInner { entries: HashMap::new(), order: Vec::new() }) }
    }

    pub fn shared() -> &'static Cache {
        static C: OnceLock<Cache> = OnceLock::new();
        C.get_or_init(Cache::new)
    }

    pub fn find(&self, stamp: &Stamp) -> Option<Result> {
        let inner = self.lock.lock().unwrap();
        inner.entries.get(&stamp.path).and_then(|(s, r)| if s == stamp { Some(r.clone()) } else { None })
    }

    /// The result kept for `path`, whatever its stamp (the worker's newest answer for it).
    pub fn find_path(&self, path: &str) -> Option<Result> {
        let inner = self.lock.lock().unwrap();
        inner.entries.get(path).map(|(_, r)| r.clone())
    }

    /// Insertion order (saving).
    pub fn all(&self) -> Vec<(Stamp, Result)> {
        let inner = self.lock.lock().unwrap();
        let mut out = Vec::with_capacity(inner.entries.len());
        for path in &inner.order {
            if let Some(e) = inner.entries.get(path) {
                out.push(e.clone());
            }
        }
        out
    }

    pub fn put(&self, stamp: Stamp, result: Result) {
        let mut inner = self.lock.lock().unwrap();
        if !inner.entries.contains_key(&stamp.path) {
            inner.order.push(stamp.path.clone());
        }
        inner.entries.insert(stamp.path.clone(), (stamp, result));
        if inner.entries.len() > Self::CAPACITY {
            let drop = inner.order.len() / 2;
            for i in 0..drop {
                let path = inner.order[i].clone();
                inner.entries.remove(&path);
            }
            inner.order.drain(..drop);
        }
    }

    pub fn size(&self) -> usize {
        self.lock.lock().unwrap().entries.len()
    }

    pub fn clear(&self) {
        let mut inner = self.lock.lock().unwrap();
        inner.entries.clear();
        inner.order.clear();
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

/// One line per file: "path\tsize\tmodified\tseconds\tbpm\tconfidence\tbeats\twhole\ttempoSource\tkey\tminor\tkeyConfidence\tkeySource"
/// (key -1 = none). Paths with a tab or a line break are not kept.
pub fn to_text(stamp: &Stamp, r: &Result) -> String {
    if stamp.path.chars().any(|c| matches!(c, '\t' | '\r' | '\n')) {
        return String::new();
    }
    let key = r.key.map(|k| k.root).unwrap_or(-1);
    let minor = r.key.map(|k| k.minor).unwrap_or(false) as i32;
    format!(
        "{}\t{}\t{}\t{:.4}\t{:.4}\t{:.3}\t{:.4}\t{}\t{}\t{}\t{}\t{:.3}\t{}",
        stamp.path,
        stamp.size,
        stamp.modified,
        r.seconds,
        r.bpm,
        r.tempo_confidence,
        r.beats,
        r.whole_beats as i32,
        r.tempo_source as i32,
        key,
        minor,
        r.key_confidence,
        r.key_source as i32
    )
}

/// A C++ stream reader (`operator>>`): whitespace, then the longest valid prefix.
struct Scanner<'a> {
    s: &'a [u8],
    p: usize,
}

impl<'a> Scanner<'a> {
    fn new(s: &'a str) -> Self {
        Self { s: s.as_bytes(), p: 0 }
    }
    fn skip_ws(&mut self) {
        while self.p < self.s.len() && self.s[self.p].is_ascii_whitespace() {
            self.p += 1;
        }
    }
    fn int(&mut self) -> Option<i64> {
        self.skip_ws();
        let start = self.p;
        if self.p < self.s.len() && (self.s[self.p] == b'-' || self.s[self.p] == b'+') {
            self.p += 1;
        }
        let digits = self.p;
        while self.p < self.s.len() && self.s[self.p].is_ascii_digit() {
            self.p += 1;
        }
        if self.p == digits {
            self.p = start;
            return None;
        }
        std::str::from_utf8(&self.s[start..self.p]).ok()?.parse::<i64>().ok()
    }
    fn float(&mut self) -> Option<f64> {
        self.skip_ws();
        let rest = std::str::from_utf8(&self.s[self.p..]).ok()?;
        for end in (1..=rest.len()).rev() {
            if let Ok(v) = rest[..end].parse::<f64>() {
                self.p += end;
                return Some(v);
            }
        }
        None
    }
}

pub fn from_text(line: &str) -> Option<(Stamp, Result)> {
    let tab = line.find('\t')?;
    if tab == 0 {
        return None;
    }
    let mut stamp = Stamp { path: line[..tab].to_string(), ..Default::default() };
    let mut r = Result::default();
    let mut x = Scanner::new(&line[tab + 1..]);
    let size = x.int()?;
    let modified = x.int()?;
    r.seconds = x.float()?;
    r.bpm = x.float()?;
    r.tempo_confidence = x.float()?;
    r.beats = x.float()?;
    let whole = x.int()?;
    let tempo_source = x.int()?;
    let key = x.int()?;
    let minor = x.int()?;
    let key_confidence = x.float()?;
    let key_source = x.int()?;
    if !(0..=3).contains(&tempo_source) || !(0..=2).contains(&key_source) || key > 11 {
        return None;
    }
    stamp.size = size;
    stamp.modified = modified;
    r.whole_beats = whole != 0;
    r.tempo_source = match tempo_source {
        1 => TempoSource::Acid,
        2 => TempoSource::Name,
        3 => TempoSource::Detected,
        _ => TempoSource::None,
    };
    r.key = if key >= 0 { Some(LoopKey { root: key as i32, minor: minor != 0 }) } else { None };
    r.key_confidence = key_confidence as f32;
    r.key_source = if r.key.is_some() {
        match key_source {
            1 => KeySource::Name,
            2 => KeySource::Detected,
            _ => KeySource::None,
        }
    } else {
        KeySource::None
    };
    Some((stamp, r))
}

// --- the worker -------------------------------------------------------------------------------------------------------

/// The file / audio / notification hooks the worker calls. The C++ tool passes `std::function`s; here they are one
/// trait, so a test can supply its own.
pub trait ServiceCallbacks: Send + Sync {
    /// The file's size and modification time (None: no such file).
    fn stat(&self, path: &str) -> Option<(i64, i64)>;
    /// The first `seconds` of the file with the whole file's length (None: cannot decode).
    fn decode(&self, path: &str, seconds: f64) -> Option<(SampleData, f64)>;
    /// A result is in the cache (called on the worker thread).
    fn analysed(&self, _path: &str) {}
    /// LYNX records or renders: wait.
    fn should_pause(&self) -> bool {
        false
    }
}

struct ServiceInner {
    queue: VecDeque<String>,
    stopping: bool,
    working: bool,
    analysed_count: usize,
}

struct WorkerShared {
    callbacks: Arc<dyn ServiceCallbacks>,
    lock: Mutex<ServiceInner>,
    wake: Condvar,
    idle_wake: Condvar,
    throttle: bool,
}

/// Analyses the files asked for, one at a time, on its own thread; results go into `Cache::shared()`.
pub struct Service {
    shared: Arc<WorkerShared>,
    worker: Option<JoinHandle<()>>,
}

impl Service {
    pub const MAX_QUEUE: usize = 4096;

    pub fn new(callbacks: Arc<dyn ServiceCallbacks>, throttle: bool) -> Self {
        let shared = Arc::new(WorkerShared {
            callbacks,
            lock: Mutex::new(ServiceInner { queue: VecDeque::new(), stopping: false, working: false, analysed_count: 0 }),
            wake: Condvar::new(),
            idle_wake: Condvar::new(),
            throttle,
        });
        let worker_shared = shared.clone();
        let worker = std::thread::spawn(move || run_worker(worker_shared));
        Self { shared, worker: Some(worker) }
    }

    /// The stamp of `path` (None: no such file).
    pub fn stamp_of(&self, path: &str) -> Option<Stamp> {
        let (size, modified) = self.shared.callbacks.stat(path)?;
        Some(Stamp { path: path.to_string(), size, modified })
    }

    /// The cached result of `path` when its stamp still matches.
    pub fn find(&self, path: &str) -> Option<Result> {
        let stamp = self.stamp_of(path)?;
        Cache::shared().find(&stamp)
    }

    /// Files to analyse; returns how many were queued. The newest request goes first, in its own order.
    pub fn request(&self, paths: &[String]) -> usize {
        let mut added = 0;
        {
            let mut inner = self.shared.lock.lock().unwrap();
            if inner.stopping {
                return 0;
            }
            for path in paths.iter().rev() {
                if let Some(q) = inner.queue.iter().position(|x| x == path) {
                    inner.queue.remove(q);
                }
                inner.queue.push_front(path.clone());
                added += 1;
            }
            while inner.queue.len() > Self::MAX_QUEUE {
                inner.queue.pop_back();
            }
        }
        self.shared.wake.notify_all();
        added
    }

    pub fn queued(&self) -> usize {
        self.shared.lock.lock().unwrap().queue.len()
    }

    /// Analysed in this session.
    pub fn done(&self) -> usize {
        self.shared.lock.lock().unwrap().analysed_count
    }

    /// Tests / `--snapshot`: wait until the queue is empty and nothing is working.
    pub fn wait_idle(&self, timeout_ms: i64) -> bool {
        let inner = self.shared.lock.lock().unwrap();
        let dur = Duration::from_millis(timeout_ms.max(0) as u64);
        let (inner, _) = self
            .shared
            .idle_wake
            .wait_timeout_while(inner, dur, |i| !(i.queue.is_empty() && !i.working))
            .unwrap();
        inner.queue.is_empty() && !inner.working
    }
    /// Stops the worker and clears the queue. `request` queues nothing afterwards.
    fn stop(&self) {
        {
            let mut inner = self.shared.lock.lock().unwrap();
            inner.stopping = true;
            inner.queue.clear();
        }
        self.shared.wake.notify_all();
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

fn run_worker(shared: Arc<WorkerShared>) {
    loop {
        let path;
        {
            let mut inner = shared.lock.lock().unwrap();
            inner.working = false;
            shared.idle_wake.notify_all();
            inner = shared.wake.wait_while(inner, |i| !(i.stopping || !i.queue.is_empty())).unwrap();
            if inner.stopping {
                return;
            }
            path = inner.queue.pop_front().unwrap();
            inner.working = true;
        }
        while shared.callbacks.should_pause() {
            let inner = shared.lock.lock().unwrap();
            // sleep up to 250 ms between checks, but wake at once when the service stops
            let (inner, _) = shared.wake.wait_timeout_while(inner, Duration::from_millis(250), |i| !i.stopping).unwrap();
            if inner.stopping {
                return;
            }
        }
        let Some(stamp) = (|| {
            let (size, modified) = shared.callbacks.stat(&path)?;
            Some(Stamp { path: path.clone(), size, modified })
        })() else {
            continue; // gone
        };
        if Cache::shared().find(&stamp).is_some() {
            shared.callbacks.analysed(&path);
            continue;
        }
        let started = Instant::now();
        let mut result = Result::default();
        if let Some((audio, total)) = shared.callbacks.decode(&path, MAX_SECONDS + 1.0) {
            let name = match path.rfind(['/', '\\']) {
                Some(i) => &path[i + 1..],
                None => &path[..],
            };
            if total > MAX_SECONDS {
                result.seconds = total;
            } else {
                result = analyse(&audio, name, true);
            }
        }
        Cache::shared().put(stamp, result);
        {
            let mut inner = shared.lock.lock().unwrap();
            inner.analysed_count += 1;
        }
        shared.callbacks.analysed(&path);
        if shared.throttle {
            let worked = started.elapsed().as_secs_f64().clamp(0.002, 0.25);
            let inner = shared.lock.lock().unwrap();
            // wait out the worked time, but stop waiting as soon as the service stops
            let _ = shared.wake.wait_timeout_while(inner, Duration::from_secs_f64(worked), |i| !i.stopping);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn result() -> Result {
        let mut r = Result {
            seconds: 7.74,
            bpm: 124.0,
            tempo_confidence: 0.8,
            beats: 16.0,
            whole_beats: true,
            tempo_source: TempoSource::Detected,
            key: Some(LoopKey { root: 2, minor: true }),
            key_confidence: 0.5,
            key_source: KeySource::Detected,
        };
        r.seconds = 7.74;
        r
    }

    #[test]
    fn cache_is_per_file_stamp_and_trims_the_oldest_half() {
        let cache = Cache::new();
        let r = result();
        let stamp = Stamp { path: "/loops/Groove 1.wav".into(), size: 1234, modified: 99 };
        cache.put(stamp.clone(), r.clone());
        assert!(cache.find(&stamp).is_some());
        assert!(cache.find(&Stamp { size: 1235, ..stamp.clone() }).is_none());
        assert!(cache.find(&Stamp { modified: 100, ..stamp.clone() }).is_none());
        assert!(cache.find_path(&stamp.path).is_some());
        for i in 0..=Cache::CAPACITY {
            cache.put(Stamp { path: format!("/f{i}"), size: 1, modified: 1 }, r.clone());
        }
        assert!(cache.size() <= Cache::CAPACITY && cache.size() > Cache::CAPACITY / 3);
        assert!(cache.find_path("/f0").is_none());
    }

    #[test]
    fn text_form_round_trips() {
        let r = result();
        let stamp = Stamp { path: "/loops/Groove 1.wav".into(), size: 1234, modified: 99 };
        let line = to_text(&stamp, &r);
        let (s2, r2) = from_text(&line).unwrap();
        assert_eq!(s2, stamp);
        assert!((r2.bpm - 124.0).abs() < 1.0e-6 && r2.whole_beats && r2.key == r.key && r2.key_source == r.key_source);
        assert_eq!(r2.tempo_source, r.tempo_source);
        assert!((r2.beats - 16.0).abs() < 1.0e-6);
        assert!(from_text("garbage").is_none());
        assert!(to_text(&Stamp { path: "/a\tb.wav".into(), size: 1, modified: 1 }, &r).is_empty());
    }

    struct Mock {
        files: Mutex<HashMap<String, (i64, i64)>>,
        analysed: Mutex<Vec<String>>,
        pause: AtomicBool,
    }

    impl ServiceCallbacks for Mock {
        fn stat(&self, path: &str) -> Option<(i64, i64)> {
            self.files.lock().unwrap().get(path).copied()
        }
        fn decode(&self, path: &str, _seconds: f64) -> Option<(SampleData, f64)> {
            if path.ends_with("c.wav") {
                return None;
            }
            Some((SampleData { sample_rate: 44100.0, left: vec![0.0; 4410], ..Default::default() }, 3.0))
        }
        fn analysed(&self, path: &str) {
            self.analysed.lock().unwrap().push(path.to_string());
        }
        fn should_pause(&self) -> bool {
            self.pause.load(Ordering::Relaxed)
        }
    }

    #[test]
    fn service_queue_cache_and_callbacks() {
        let dir = format!("/tmp/opencode/la-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos());
        let (a, b, c, missing) = (format!("{dir}/a.wav"), format!("{dir}/b.wav"), format!("{dir}/c.wav"), format!("{dir}/gone.wav"));
        let mock = Arc::new(Mock { files: Mutex::new(HashMap::new()), analysed: Mutex::new(Vec::new()), pause: AtomicBool::new(false) });
        for (i, p) in [&a, &b, &c].iter().enumerate() {
            mock.files.lock().unwrap().insert((*p).clone(), (i as i64 + 10, 20));
        }
        Cache::shared().clear();
        let svc = Service::new(mock.clone(), false);
        assert_eq!(svc.request(&[b.clone(), a.clone(), b.clone()]), 3);
        assert_eq!(svc.queued(), 2);
        assert!(svc.wait_idle(5000));
        assert_eq!(svc.done(), 2);
        assert_eq!(mock.analysed.lock().unwrap().as_slice(), &[b.clone(), a.clone()]);
        assert!(svc.find(&a).is_some());
        // a cached file: the callback runs, nothing is analysed again
        assert_eq!(svc.request(&[a.clone()]), 1);
        assert!(svc.wait_idle(5000));
        assert_eq!(svc.done(), 2);
        assert_eq!(mock.analysed.lock().unwrap().iter().filter(|p| *p == &a).count(), 2);
        // gone: skipped; decode failure: a default result, still counted
        assert_eq!(svc.request(&[missing, c.clone()]), 2);
        assert!(svc.wait_idle(5000));
        assert_eq!(svc.done(), 3);
        assert_eq!(svc.find(&c).unwrap().bpm, 0.0);
        // pausing holds the worker until it is let go
        mock.pause.store(true, Ordering::Relaxed);
        assert_eq!(svc.request(&[b.clone()]), 1);
        assert!(!svc.wait_idle(100));
        mock.pause.store(false, Ordering::Relaxed);
        assert!(svc.wait_idle(5000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn mock(pause: bool) -> Arc<Mock> {
        Arc::new(Mock { files: Mutex::new(HashMap::new()), analysed: Mutex::new(Vec::new()), pause: AtomicBool::new(pause) })
    }

    #[test]
    fn request_after_stop_queues_nothing() {
        let svc = Service::new(mock(false), false);
        svc.stop();
        assert_eq!(svc.request(&["/x.wav".into()]), 0);
        assert_eq!(svc.queued(), 0);
        assert!(svc.wait_idle(1000));
    }

    #[test]
    fn queue_is_capped_at_max_queue() {
        let svc = Service::new(mock(true), false);
        let paths: Vec<String> = (0..Service::MAX_QUEUE + 8).map(|i| format!("/q/{i}.wav")).collect();
        assert_eq!(svc.request(&paths), paths.len());
        assert!(svc.queued() <= Service::MAX_QUEUE, "queued {}", svc.queued());
        assert!(!svc.wait_idle(50));
        svc.stop();
        assert_eq!(svc.queued(), 0);
    }

    #[test]
    fn changed_stamp_is_analysed_again() {
        let mock = mock(false);
        let path = format!("/stamp/{}-{}.wav", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos());
        mock.files.lock().unwrap().insert(path.clone(), (10, 20));
        let svc = Service::new(mock.clone(), false);
        assert_eq!(svc.request(std::slice::from_ref(&path)), 1);
        assert!(svc.wait_idle(5000));
        assert_eq!(svc.done(), 1);
        // same path, new stamp: not a cache hit
        mock.files.lock().unwrap().insert(path.clone(), (11, 21));
        assert_eq!(svc.request(std::slice::from_ref(&path)), 1);
        assert!(svc.wait_idle(5000));
        assert_eq!(svc.done(), 2);
        assert_eq!(mock.analysed.lock().unwrap().iter().filter(|p| *p == &path).count(), 2);
    }

    #[test]
    fn throttle_still_finishes_every_file() {
        let mock = mock(false);
        mock.files.lock().unwrap().insert("/t/a.wav".into(), (10, 20));
        let svc = Service::new(mock.clone(), true);
        let started = Instant::now();
        assert_eq!(svc.request(&["/t/a.wav".into()]), 1);
        assert!(svc.wait_idle(5000));
        assert_eq!(svc.done(), 1);
        assert!(started.elapsed() >= Duration::from_millis(2));
        assert_eq!(mock.analysed.lock().unwrap().as_slice(), &["/t/a.wav".to_string()]);
    }
}
