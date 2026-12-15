//! Port of `src/core/VocalPitch.{h,cpp}`: the vocal pitch toolkit shared by LYNX Tune and the
//! Newtone engine.
//!
//! Pitch detection is YIN (difference function, cumulative mean normalised difference, absolute
//! threshold, parabolic interpolation) on a low-passed, decimated copy, refined on the full-rate
//! signal. Pitch shifting is TD-PSOLA: two-period Hann grains at analysis marks one period apart,
//! overlap-added at synthesis marks one target period apart, so the spectral envelope stays put;
//! resampling each grain moves the formants.
//!
//! Nothing allocates after construction / prepare.

use std::array;

const PI: f64 = 3.14159265358979323846;

pub const MAX_DECIMATED: usize = 4096;
pub const MAX_FULL: usize = 16384;
pub const RING_SIZE: usize = 32768;
pub const MAX_MARKS: usize = 256;

// ---------------------------------------------------------------------------------------------
// Scales

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Scale {
    Chromatic = 0,
    Major,
    Minor,
    HarmonicMinor,
    MelodicMinor,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
    Dorian,
    Mixolydian,
    Phrygian,
    Lydian,
    Locrian,
    Custom,
    WholeTone,
    Diminished,
}

pub const SCALE_COUNT: usize = 14;
pub const SCALE_COUNT_ALL: usize = 16;

pub fn scale_name(s: Scale) -> &'static str {
    match s {
        Scale::Chromatic => "Chromatic",
        Scale::Major => "Major",
        Scale::Minor => "Minor",
        Scale::HarmonicMinor => "Harmonic minor",
        Scale::MelodicMinor => "Melodic minor",
        Scale::MajorPentatonic => "Major pentatonic",
        Scale::MinorPentatonic => "Minor pentatonic",
        Scale::Blues => "Blues",
        Scale::Dorian => "Dorian",
        Scale::Mixolydian => "Mixolydian",
        Scale::Phrygian => "Phrygian",
        Scale::Lydian => "Lydian",
        Scale::Locrian => "Locrian",
        Scale::Custom => "Custom",
        Scale::WholeTone => "Whole tone",
        Scale::Diminished => "Diminished",
    }
}

/// Allowed pitch classes (bit k = pitch class (key + k) mod 12 relative to C) of a scale on a key.
pub fn scale_mask(s: Scale, key: i32, custom_mask: u16) -> u16 {
    let bits = |steps: &[i32]| {
        let mut m = 0u16;
        for &k in steps {
            m |= 1u16 << k;
        }
        m
    };
    let rel = match s {
        Scale::Chromatic => return 0xfff,
        Scale::Custom => return custom_mask & 0xfff,
        Scale::Major => bits(&[0, 2, 4, 5, 7, 9, 11]),
        Scale::Minor => bits(&[0, 2, 3, 5, 7, 8, 10]),
        Scale::HarmonicMinor => bits(&[0, 2, 3, 5, 7, 8, 11]),
        Scale::MelodicMinor => bits(&[0, 2, 3, 5, 7, 9, 11]),
        Scale::MajorPentatonic => bits(&[0, 2, 4, 7, 9]),
        Scale::MinorPentatonic => bits(&[0, 3, 5, 7, 10]),
        Scale::Blues => bits(&[0, 3, 5, 6, 7, 10]),
        Scale::Dorian => bits(&[0, 2, 3, 5, 7, 9, 10]),
        Scale::Mixolydian => bits(&[0, 2, 4, 5, 7, 9, 10]),
        Scale::Phrygian => bits(&[0, 1, 3, 5, 7, 8, 10]),
        Scale::Lydian => bits(&[0, 2, 4, 6, 7, 9, 11]),
        Scale::Locrian => bits(&[0, 1, 3, 5, 6, 8, 10]),
        Scale::WholeTone => bits(&[0, 2, 4, 6, 8, 10]),
        Scale::Diminished => bits(&[0, 2, 3, 5, 6, 8, 9, 11]),
    };
    let key = key.rem_euclid(12);
    let mut m = 0u16;
    for k in 0..12 {
        if rel & (1u16 << k) != 0 {
            m |= 1u16 << ((k + key) % 12);
        }
    }
    m
}

/// The key and mode whose Krumhansl–Kessler profile correlates best with a pitch-class
/// histogram. Returns `(-1, Major)` when the histogram is empty.
pub fn detect_key(h: &[f64; 12]) -> (i32, Scale) {
    const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let total: f64 = h.iter().map(|x| x.max(0.0)).sum();
    if !(total > 0.0) {
        return (-1, Scale::Major);
    }
    let corr = |prof: &[f64; 12], key: usize| {
        let mut mx = 0.0;
        let mut mp = 0.0;
        for k in 0..12 {
            mx += h[k].max(0.0);
            mp += prof[k];
        }
        mx /= 12.0;
        mp /= 12.0;
        let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
        for k in 0..12 {
            let x = h[(k + key) % 12].max(0.0) - mx;
            let y = prof[k] - mp;
            sxy += x * y;
            sxx += x * x;
            syy += y * y;
        }
        if sxx > 0.0 && syy > 0.0 {
            sxy / (sxx * syy).sqrt()
        } else {
            -2.0
        }
    };
    let mut best_key = 0;
    let mut best_scale = Scale::Major;
    let mut best = -3.0;
    for key in 0..12 {
        for mode in [Scale::Major, Scale::Minor] {
            let c = corr(if mode == Scale::Major { &MAJOR } else { &MINOR }, key);
            if c > best + 1e-12 {
                best = c;
                best_key = key;
                best_scale = mode;
            }
        }
    }
    (best_key as i32, best_scale)
}

/// The allowed note (MIDI number) closest to `note` (fractional MIDI number).
pub fn nearest_note(note: f64, mask: u16, current: i32, hysteresis: f64) -> i32 {
    let mask = mask & 0xfff;
    let allowed = |n: i32| mask == 0 || (mask & (1u16 << n.rem_euclid(12))) != 0;
    if current >= 0 && allowed(current) && (note - current as f64).abs() < 0.5 + hysteresis {
        return current;
    }
    let base = note.round() as i32;
    let mut best = base;
    let mut best_d = f64::MAX;
    for d in -6..=6 {
        let n = base + d;
        if !allowed(n) {
            continue;
        }
        let dist = (note - n as f64).abs();
        if dist < best_d - 1e-12 {
            best_d = dist;
            best = n;
        }
    }
    best
}

pub fn hz_to_note(hz: f64, a4: f64) -> f64 {
    69.0 + 12.0 * (hz / a4).log2()
}
pub fn note_to_hz(note: f64, a4: f64) -> f64 {
    a4 * ((note - 69.0) / 12.0).exp2()
}

// ---------------------------------------------------------------------------------------------
// Pitch detector

#[derive(Clone, Copy, Default, Debug)]
pub struct PitchEstimate {
    pub period: f64,
    pub hz: f64,
    pub clarity: f32,
    pub level: f32,
    pub voiced: bool,
}

#[derive(Clone, Copy, Default)]
struct Bq {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Bq {
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Streaming YIN pitch detector.
pub struct PitchDetector {
    sr: f64,
    fmin: f64,
    fmax: f64,
    dec: i32,
    hop_dec: i32,
    tau_min: i32,
    tau_max: i32,
    window: i32,
    centre: i32,
    phase: i32,
    hop_count: i32,
    written: i64,
    written_dec: i64,
    threshold: f32,
    gate: f32,
    harmonic_guard: bool,
    last_tau: f64,
    since_voiced: i32,
    guard_memory: i32,
    lp: [Bq; 2],
    full: Vec<f32>,
    deci: Vec<f32>,
    diff: Vec<f32>,
    lin: Vec<f32>,
    sums: Vec<f64>,
    est: PitchEstimate,
}

impl Default for PitchDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl PitchDetector {
    pub fn new() -> Self {
        Self {
            sr: 44100.0,
            fmin: 70.0,
            fmax: 1000.0,
            dec: 4,
            hop_dec: 32,
            tau_min: 10,
            tau_max: 160,
            window: 160,
            centre: 0,
            phase: 0,
            hop_count: 0,
            written: 0,
            written_dec: 0,
            threshold: 0.15,
            gate: 0.0005,
            harmonic_guard: false,
            last_tau: 0.0,
            since_voiced: 1 << 20,
            guard_memory: 16,
            lp: [Bq::default(); 2],
            full: vec![0.0; MAX_FULL],
            deci: vec![0.0; MAX_DECIMATED],
            diff: vec![0.0; MAX_DECIMATED],
            lin: vec![0.0; MAX_FULL],
            sums: vec![0.0; MAX_DECIMATED],
            est: PitchEstimate::default(),
        }
    }

    pub fn prepare(&mut self, sample_rate: f64, fmin_hz: f64, fmax_hz: f64, hop: i32) {
        self.sr = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.fmin = fmin_hz.clamp(30.0, 1000.0);
        self.fmax = fmax_hz.clamp(self.fmin * 2.0, 2000.0);
        self.dec = ((self.sr / 11025.0).round() as i32).max(1);
        let fsd = self.sr / self.dec as f64;
        self.tau_max = (((fsd / self.fmin).ceil() as i32) + 2).min(MAX_DECIMATED as i32 / 2 - 8);
        self.tau_min = ((fsd / self.fmax).floor() as i32).max(2);
        self.window = self.tau_max;
        self.hop_dec = ((hop as f64 / self.dec as f64).round() as i32).max(1);
        self.guard_memory = ((0.06 * self.sr / (self.hop_dec * self.dec) as f64).round() as i32).max(1);
        self.centre = (self.window + self.tau_max) / 2 * self.dec;

        let fc = (0.35 * fsd).min(2000.0);
        let qs = [0.54119610f64, 1.30656296];
        for s in 0..2 {
            let w = 2.0 * PI * fc / self.sr;
            let cw = w.cos();
            let alpha = w.sin() / (2.0 * qs[s]);
            let a0 = 1.0 + alpha;
            let b = &mut self.lp[s];
            b.b0 = ((1.0 - cw) * 0.5 / a0) as f32;
            b.b1 = ((1.0 - cw) / a0) as f32;
            b.b2 = b.b0;
            b.a1 = (-2.0 * cw / a0) as f32;
            b.a2 = ((1.0 - alpha) / a0) as f32;
        }
        self.reset();
    }

    pub fn reset(&mut self) {
        for b in &mut self.lp {
            b.z1 = 0.0;
            b.z2 = 0.0;
        }
        self.full.fill(0.0);
        self.deci.fill(0.0);
        self.written = 0;
        self.written_dec = 0;
        self.phase = 0;
        self.hop_count = 0;
        self.est = PitchEstimate::default();
        self.last_tau = 0.0;
        self.since_voiced = 1 << 20;
    }

    pub fn set_threshold(&mut self, t: f32) {
        self.threshold = t;
    }
    pub fn set_gate(&mut self, rms: f32) {
        self.gate = rms;
    }
    pub fn set_harmonic_guard(&mut self, on: bool) {
        self.harmonic_guard = on;
    }

    /// Feeds one sample; returns true when a new estimate is ready.
    pub fn push(&mut self, x: f32) -> bool {
        let a = self.lp[0].run(x);
        let mut y = self.lp[1].run(a);
        if !y.is_finite() {
            self.reset();
            y = 0.0;
        }
        self.full[(self.written & (MAX_FULL as i64 - 1)) as usize] = y;
        self.written += 1;

        self.phase += 1;
        if self.phase < self.dec {
            return false;
        }
        self.phase = 0;
        self.deci[(self.written_dec & (MAX_DECIMATED as i64 - 1)) as usize] = y;
        self.written_dec += 1;

        self.hop_count += 1;
        if self.hop_count < self.hop_dec || self.written_dec < self.window as i64 + self.tau_max as i64 + 1 {
            return false;
        }
        self.hop_count = 0;
        self.analyse();
        true
    }

    pub fn estimate(&self) -> &PitchEstimate {
        &self.est
    }
    pub fn window_centre(&self) -> i32 {
        self.centre
    }
    pub fn decimation(&self) -> i32 {
        self.dec
    }
    pub fn max_period(&self) -> f64 {
        self.sr / self.fmin
    }

    fn analyse(&mut self) {
        let dm = MAX_DECIMATED as i64 - 1;
        let base = self.written_dec - (self.window as i64 + self.tau_max as i64);
        let deci = &self.deci;
        let mut at = |j: i32| deci[((base + j as i64) & dm) as usize];

        let mut energy = 0.0;
        for j in 0..self.window {
            let v = at(j) as f64;
            energy += v * v;
        }
        self.est.level = (energy / self.window as f64).sqrt() as f32;

        let span = (self.window + self.tau_max + 1) as usize;
        for j in 0..span {
            self.lin[j] = at(j as i32);
        }
        self.sums[..=self.tau_max as usize].fill(0.0);
        {
            let x = &self.lin;
            let sd = &mut self.sums;
            for j in 0..self.window as usize {
                let xj = x[j] as f64;
                for tau in 1..=self.tau_max as usize {
                    let e = xj - x[j + tau] as f64;
                    sd[tau] += e * e;
                }
            }
        }
        self.diff[0] = 1.0;
        let mut running = 0.0;
        for tau in 1..=self.tau_max as usize {
            let d = self.sums[tau];
            running += d;
            self.diff[tau] = if running > 0.0 { (d * tau as f64 / running) as f32 } else { 1.0 };
        }

        let mut tau = -1;
        for t in self.tau_min..self.tau_max {
            if self.diff[t as usize] < self.threshold {
                let mut t = t;
                while t + 1 < self.tau_max && self.diff[(t + 1) as usize] < self.diff[t as usize] {
                    t += 1;
                }
                tau = t;
                break;
            }
        }
        let mut found = tau > 0;
        if found && self.harmonic_guard {
            let prev = if self.since_voiced <= self.guard_memory { self.last_tau } else { 0.0 };
            let first = self.diff[tau as usize];
            let mut best_tau = tau;
            let mut best_v = first;
            for m in [1.5f64, 2.0, 3.0, 4.0] {
                let c = (m * tau as f64).round() as i32;
                if c + 3 >= self.tau_max {
                    break;
                }
                let mut t2 = c - 2;
                for t in c - 2..=c + 2 {
                    if self.diff[t as usize] < self.diff[t2 as usize] {
                        t2 = t;
                    }
                }
                let v = self.diff[t2 as usize];
                let continues = prev > 0.0
                    && (t2 as f64 - prev).abs() < 0.12 * prev
                    && (t2 as f64 - prev).abs() < (tau as f64 - prev).abs();
                let deeper = v < 0.6 * first && first - v >= 0.03 && v < best_v;
                if deeper && (continues || (prev <= 0.0 && m >= 2.0 && v < 0.35 * first)) {
                    best_tau = t2;
                    best_v = v;
                }
            }
            tau = best_tau;
        }
        if !found {
            tau = self.tau_min;
            for t in self.tau_min + 1..self.tau_max {
                if self.diff[t as usize] < self.diff[tau as usize] {
                    tau = t;
                }
            }
        }
        self.est.clarity = (1.0 - self.diff[tau as usize]).clamp(0.0, 1.0);
        self.est.voiced = found && self.est.level > self.gate && tau > self.tau_min && tau < self.tau_max - 1;
        if self.est.voiced {
            self.last_tau = tau as f64;
            self.since_voiced = 0;
        } else if self.since_voiced < 1 << 20 {
            self.since_voiced += 1;
        }
        if !self.est.voiced {
            return;
        }

        let refine = |a: f64, b: f64, c: f64| {
            let den = a - 2.0 * b + c;
            if den.abs() > 1e-12 {
                (0.5 * (a - c) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            }
        };
        let tau_i = tau as usize;
        let mut period = (tau as f64
            + refine(
                self.diff[tau_i - 1] as f64,
                self.diff[tau_i] as f64,
                self.diff[tau_i + 1] as f64,
            ))
            * self.dec as f64;

        if self.dec > 1 {
            let fm = MAX_FULL as i64 - 1;
            let lo = ((period.floor() as i32) - self.dec - 1).max(2);
            let hi = period.ceil() as i32 + self.dec + 1;
            let wf = (self.window * self.dec).min(2048);
            if wf + hi + 4 < MAX_FULL as i32
                && self.written > wf as i64 + hi as i64 + self.centre as i64 + 1
            {
                let start = (self.written
                    - self.centre as i64
                    - (wf as i64 + period as i64) / 2)
                    .min(self.written - wf as i64 - hi as i64 - 1);
                let full = &self.full;
                let y = |j: i64| full[((start + j) & fm) as usize];
                let mut d = [0.0f64; 64];
                let count = (hi - lo + 1).min(64) as usize;
                let need = (wf + lo + count as i32) as usize;
                for j in 0..need {
                    self.lin[j] = y(j as i64);
                }
                {
                    let x = &self.lin;
                    for j in 0..wf as usize {
                        let xj = x[j] as f64;
                        for k in 0..count {
                            let e = xj - x[j + lo as usize + k] as f64;
                            d[k] += e * e;
                        }
                    }
                }
                let mut best_k = 0;
                for k in 0..count {
                    if d[k] < d[best_k] {
                        best_k = k;
                    }
                }
                if best_k > 0 && best_k < count - 1 {
                    period = lo as f64
                        + best_k as f64
                        + refine(d[best_k - 1], d[best_k], d[best_k + 1]);
                }
            }
        }

        self.est.period = period;
        self.est.hz = self.sr / period;
    }
}

// Offline analysis of a whole signal.

#[derive(Clone, Copy, Default, Debug)]
pub struct PitchFrame {
    pub hz: f64,
    pub clarity: f32,
    pub level: f32,
}

pub fn analyse_pitch(
    x: &[f32],
    n: usize,
    sample_rate: f64,
    hop: i32,
    fmin_hz: f64,
    fmax_hz: f64,
    threshold: f32,
) -> Vec<PitchFrame> {
    let hop = hop.max(1);
    let mut frames = vec![PitchFrame::default(); n / hop as usize + 1];
    if n == 0 {
        return frames;
    }
    let mut det = PitchDetector::new();
    det.prepare(sample_rate, fmin_hz, fmax_hz, (hop / 2).max(1));
    det.set_threshold(threshold);
    let c = det.window_centre();

    let mut all: Vec<(i64, PitchEstimate)> = Vec::new();
    for i in 0..n as i64 + c as i64 {
        let s = if i < n as i64 { x[i as usize] } else { 0.0 };
        if det.push(s) {
            all.push((i - c as i64, *det.estimate()));
        }
    }
    let mut k = 0usize;
    for (f, frame) in frames.iter_mut().enumerate() {
        let t = f as i64 * hop as i64;
        if all.is_empty() {
            break;
        }
        while k + 1 < all.len() && (all[k + 1].0 - t).abs() <= (all[k].0 - t).abs() {
            k += 1;
        }
        let e = all[k].1;
        frame.hz = if e.voiced { e.hz } else { 0.0 };
        frame.clarity = e.clarity;
        frame.level = e.level;
    }
    frames
}

// ---------------------------------------------------------------------------------------------
// TD-PSOLA

#[derive(Clone, Copy, Default)]
struct Mark {
    pos: f64,
    period: f32,
    voiced: bool,
    ratio: f32,
    formant: f32,
}

/// Streaming TD-PSOLA shifter, up to two channels sharing the pitch marks.
pub struct Psola {
    sr: f64,
    max_p: f64,
    delay: i32,
    unvoiced_hop: i32,
    lag: i32,
    shift_hop: i32,
    now: i64,
    next_mark: f64,
    next_synth: f64,
    last_mark: f64,
    period: f64,
    ratio: f64,
    formant: f64,
    voiced: bool,
    peak_align: bool,
    last_voiced: bool,
    unvoiced_shift: bool,
    unvoiced_plain: bool,
    normalise: f32,
    marks: [Mark; MAX_MARKS],
    mark_head: usize,
    mark_count: usize,
    input: [Vec<f32>; 2],
    acc: [Vec<f32>; 2],
    env: Vec<f32>,
    wsum: Vec<f32>,
    mark_lin: Vec<f32>,
    mark_score: Vec<f64>,
    env_z: f32,
    env_coef: f32,
}

const UNVOICED_TAPER: f64 = 0.6;
const UNVOICED_SHIFT_HOP_MS: f64 = 9.5;

impl Default for Psola {
    fn default() -> Self {
        Self::new()
    }
}

impl Psola {
    pub fn new() -> Self {
        let mut p = Self {
            sr: 44100.0,
            max_p: 600.0,
            delay: 1200,
            unvoiced_hop: 256,
            lag: 0,
            shift_hop: 512,
            now: 0,
            next_mark: 0.0,
            next_synth: 0.0,
            last_mark: 0.0,
            period: 0.0,
            ratio: 1.0,
            formant: 1.0,
            voiced: false,
            peak_align: true,
            last_voiced: false,
            unvoiced_shift: false,
            unvoiced_plain: false,
            normalise: 0.0,
            marks: [Mark::default(); MAX_MARKS],
            mark_head: 0,
            mark_count: 0,
            input: [vec![0.0; RING_SIZE], vec![0.0; RING_SIZE]],
            acc: [vec![0.0; RING_SIZE], vec![0.0; RING_SIZE]],
            env: vec![0.0; RING_SIZE],
            wsum: vec![0.0; RING_SIZE],
            mark_lin: vec![0.0; RING_SIZE / 2],
            mark_score: vec![0.0; RING_SIZE / 8],
            env_z: 0.0,
            env_coef: 0.0,
        };
        p.env_coef = (1.0 - (-2.0 * PI * 900.0 / p.sr).exp()) as f32;
        p
    }

    pub fn prepare(&mut self, sample_rate: f64, max_period: f64, latency: i32) {
        self.sr = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.env_coef = (1.0 - (-2.0 * PI * 900.0 / self.sr).exp()) as f32;
        self.max_p = max_period.clamp(16.0, RING_SIZE as f64 / 8.0);
        self.delay = latency.clamp(8, RING_SIZE as i32 / 2);
        self.lag = 0;
        self.unvoiced_hop =
            ((128.0 * self.sr / 44100.0).round() as i32).clamp(4, 4.max((self.delay - 4) / 2));
        self.shift_hop = ((UNVOICED_SHIFT_HOP_MS * 0.001 * self.sr).round() as i32)
            .clamp(4, 4.max((self.delay - 4) / 3));
        self.reset();
    }

    pub fn reset(&mut self) {
        for c in 0..2 {
            self.input[c].fill(0.0);
            self.acc[c].fill(0.0);
        }
        self.env.fill(0.0);
        self.wsum.fill(0.0);
        self.env_z = 0.0;
        self.now = 0;
        self.next_mark = 0.0;
        self.next_synth = 0.0;
        self.mark_head = 0;
        self.mark_count = 0;
        self.period = 0.0;
        self.voiced = false;
        self.last_voiced = false;
        self.last_mark = 0.0;
        self.ratio = 1.0;
        self.formant = 1.0;
    }

    pub fn latency(&self) -> i32 {
        self.delay
    }

    pub fn set_peak_align(&mut self, on: bool) {
        self.peak_align = on;
    }
    pub fn set_normalise(&mut self, amount: f32) {
        self.normalise = amount.clamp(0.0, 1.0);
    }
    pub fn set_unvoiced_shift(&mut self, on: bool) {
        self.unvoiced_shift = on;
    }
    pub fn set_unvoiced_plain(&mut self, on: bool) {
        self.unvoiced_plain = on;
    }

    pub fn set_mark_lag(&mut self, samples: i32) {
        self.lag = samples.clamp(0, 0.max(self.delay - (1.5 * self.max_p).ceil() as i32));
    }

    pub fn set_pitch(&mut self, p: f64, v: bool) {
        self.voiced = v && p >= 2.0 && p <= self.max_p * 1.5;
        if self.voiced {
            self.period = p;
        }
    }

    pub fn set_shift(&mut self, r: f64, f: f64) {
        self.ratio = if r.is_finite() { r } else { 1.0 }.clamp(0.25, 4.0);
        self.formant = if f.is_finite() { f } else { 1.0 }.clamp(0.5, 2.0);
    }

    fn read_in(&self, ch: usize, pos: f64) -> f32 {
        let i = pos.floor() as i64;
        if i - 1 < self.now - RING_SIZE as i64 + 2 || i + 2 > self.now - 1 || i - 1 < 0 {
            return 0.0;
        }
        let t = (pos - i as f64) as f32;
        let m = RING_SIZE - 1;
        let b = &self.input[ch];
        let y0 = b[((i - 1) as usize) & m];
        let y1 = b[(i as usize) & m];
        let y2 = b[((i + 1) as usize) & m];
        let y3 = b[((i + 2) as usize) & m];
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + y1
    }

    fn place_marks(&mut self) {
        let last = (self.now - 1 - self.lag as i64) as f64;
        if self.next_mark < last - 2.0 * self.max_p {
            self.next_mark = last;
        }

        let formant = self.formant as f32;
        let ratio = self.ratio as f32;
        let unvoiced_plain = self.unvoiced_plain;
        {
            let mark_head = &mut self.mark_head;
            let mark_count = &mut self.mark_count;
            let marks = &mut self.marks;
            let mut push = |pos: f64, p: f32, v: bool| {
                if *mark_count == MAX_MARKS {
                    *mark_head = (*mark_head + 1) % MAX_MARKS;
                    *mark_count -= 1;
                }
                marks[(*mark_head + *mark_count) % MAX_MARKS] = Mark {
                    pos,
                    period: p,
                    voiced: v,
                    ratio,
                    formant: if !v && unvoiced_plain { 1.0 } else { formant },
                };
                *mark_count += 1;
            };

            if !self.voiced || self.period <= 0.0 {
                if self.next_mark <= last {
                    push(self.next_mark, self.unvoiced_hop as f32, false);
                    self.next_mark += self.unvoiced_hop as f64;
                }
            } else if self.peak_align {
                let period = self.period;
                let reach = period * 0.25;
                if self.next_mark + reach <= last {
                    let m = RING_SIZE - 1;
                    let from = ((self.next_mark - reach).ceil() as i64).max(self.now - RING_SIZE as i64 + 1);
                    let to = (self.next_mark + reach).floor() as i64;
                    let prev = self.last_mark;
                    let gap = from as f64 - prev;
                    let corr = prev > 0.0
                        && gap > 0.5 * period
                        && gap < 1.5 * period
                        && prev - 2.0 * period > (self.now - RING_SIZE as i64 + 2) as f64;
                    let span = period as i32;
                    let pm = prev.round() as i64;
                    let stride = (span / 256).max(1);
                    let cands = (to - from + 1) as usize;
                    if corr && cands > 0 {
                        let len = cands + span as usize;
                        for k in 0..=len {
                            self.mark_lin[k] = self.env[((from - span as i64 + k as i64) & m as i64) as usize];
                        }
                        self.mark_score[..cands].fill(0.0);
                        for j in (-span..=0).step_by(stride as usize) {
                            let rf = self.env[((pm + j as i64) & m as i64) as usize] as f64;
                            let off = (j + span) as usize;
                            for c in 0..cands {
                                self.mark_score[c] += self.mark_lin[off + c] as f64 * rf;
                            }
                        }
                    }
                    let score = |i: i64, env: &[f32], mark_score: &[f64]| -> f64 {
                        if !corr {
                            env[(i & m as i64) as usize] as f64
                        } else {
                            mark_score[(i - from) as usize]
                        }
                    };
                    let pen = if corr { 0.0 } else { 1e-4 };
                    let mut best = (self.next_mark.round() as i64).clamp(from, from.max(to));
                    let mut top = f64::MIN;
                    for i in from..=to {
                        let v = score(i, &self.env, &self.mark_score)
                            - pen * (i as f64 - self.next_mark).abs() / period;
                        if v > top {
                            top = v;
                            best = i;
                        }
                    }
                    let mut pos = best as f64;
                    if best > from && best < to {
                        let y0 = score(best - 1, &self.env, &self.mark_score);
                        let y1 = score(best, &self.env, &self.mark_score);
                        let y2 = score(best + 1, &self.env, &self.mark_score);
                        let den = y0 - 2.0 * y1 + y2;
                        if den < 0.0 {
                            pos += (0.5 * (y0 - y2) / den).clamp(-0.5, 0.5);
                        }
                    }
                    if corr {
                        pos += prev - pm as f64;
                    }
                    push(pos, period as f32, true);
                    self.last_mark = pos;
                    self.next_mark = pos + period;
                }
            } else if self.next_mark <= last {
                push(self.next_mark, self.period as f32, true);
                self.next_mark += self.period;
            }
        }

        let oldest = (self.now - 1 - self.delay as i64) as f64 - 2.0 * self.max_p - 8.0;
        while self.mark_count > 1 && self.marks[self.mark_head].pos < oldest {
            self.mark_head = (self.mark_head + 1) % MAX_MARKS;
            self.mark_count -= 1;
        }
    }

    /// One frame: `input` / `output` hold `channels` samples (1 or 2). The output is the input
    /// delayed by latency(), shifted.
    pub fn process(&mut self, x: &[f32], y: &mut [f32], channels: usize) {
        let m = RING_SIZE - 1;
        let channels = channels.clamp(1, 2);
        for c in 0..channels {
            self.input[c][(self.now & m as i64) as usize] = if x[c].is_finite() { x[c] } else { 0.0 };
        }
        let mono = if channels == 2 {
            0.5 * (self.input[0][(self.now & m as i64) as usize] + self.input[1][(self.now & m as i64) as usize])
        } else {
            self.input[0][(self.now & m as i64) as usize]
        };
        self.env_z += self.env_coef * (mono - self.env_z);
        if !self.env_z.is_finite() {
            self.env_z = 0.0;
        }
        self.env[(self.now & m as i64) as usize] = self.env_z;
        self.now += 1;

        self.place_marks();

        let e = self.now - 1 - self.delay as i64;
        let last = (self.now - 1) as f64;

        for _guard in 0..64 {
            if self.next_synth < e as f64 - self.max_p {
                self.next_synth = e as f64;
            }
            if self.next_synth - 2.5 * self.max_p > e as f64 {
                break;
            }

            let mut best: i32 = -1;
            let mut best_d = f64::MAX;
            for k in 0..self.mark_count {
                let mk = self.marks[(self.mark_head + k) % MAX_MARKS];
                let need = if mk.voiced { mk.pos + mk.period as f64 + 2.0 } else { mk.pos };
                if need > last {
                    continue;
                }
                let d = (mk.pos - self.next_synth).abs();
                if d < best_d {
                    best_d = d;
                    best = k as i32;
                }
            }

            let mk = if best >= 0 { Some(self.marks[(self.mark_head + best as usize) % MAX_MARKS]) } else { None };
            let is_voiced = mk.is_some_and(|m| m.voiced);
            let fu = if !is_voiced && self.unvoiced_shift && mk.is_some() {
                mk.unwrap().formant as f64
            } else {
                1.0
            };
            let f = if is_voiced { mk.unwrap().formant as f64 } else { fu };
            let r = if is_voiced { mk.unwrap().ratio as f64 } else { 1.0 };
            let ha = if is_voiced {
                mk.unwrap().period as f64
            } else if fu != 1.0 {
                self.shift_hop as f64 * fu
            } else {
                self.unvoiced_hop as f64
            };
            let hs = ha / f;
            if is_voiced && !self.last_voiced && mk.unwrap().pos - hs > e as f64 - 1.0 {
                self.next_synth = mk.unwrap().pos;
            }
            let ts = self.next_synth;
            if ts - hs > e as f64 {
                break;
            }
            let ta = if is_voiced { mk.unwrap().pos } else { ts };
            if !is_voiced && ts + ha.max(hs) + 2.0 > last {
                break;
            }

            let gain = (if is_voiced { f / r } else { 1.0 }).clamp(0.25, 4.0) as f32;
            let o0 = (ts - hs).ceil() as i64;
            let o0 = o0.max(e);
            let o1 = ((ts + hs).floor() as i64).min(e + RING_SIZE as i64 - 1);
            let inv_hs = 1.0 / hs;
            if fu != 1.0 {
                let flat = 0.5 * hs * (1.0 - UNVOICED_TAPER);
                let ramp = UNVOICED_TAPER * hs;
                let q0 = (ts - flat - ramp).ceil() as i64;
                let q0 = q0.max(e);
                let q1 = ((ts + flat + ramp).floor() as i64).min(e + RING_SIZE as i64 - 1);
                for o in q0..=q1 {
                    let d = (o as f64 - ts).abs() - flat;
                    if d >= ramp {
                        continue;
                    }
                    let w = if d <= 0.0 { 1.0f32 } else { (0.5 + 0.5 * (PI * d / ramp).cos()) as f32 };
                    let src = ta + (o as f64 - ts) * f;
                    for c in 0..channels {
                        let s = self.read_in(c, src);
                        self.acc[c][(o & m as i64) as usize] += w * s;
                    }
                    self.wsum[(o & m as i64) as usize] += w;
                }
            } else {
                for o in o0..=o1 {
                    let u = (o as f64 - ts) * inv_hs;
                    if u <= -1.0 || u >= 1.0 {
                        continue;
                    }
                    let w = gain * (0.5 + 0.5 * (PI * u).cos()) as f32;
                    let src = ta + (o as f64 - ts) * f;
                    for c in 0..channels {
                        let s = self.read_in(c, src);
                        self.acc[c][(o & m as i64) as usize] += w * s;
                    }
                    self.wsum[(o & m as i64) as usize] += w;
                }
            }
            let mut hop = if is_voiced { ha / r } else { hs };
            if is_voiced && (f - 1.0).abs() < 1e-3 {
                let w = (1.0 - (r - 1.0).abs() / 2e-3).max(0.0);
                if w > 0.0 {
                    hop += w * (0.5 * (ta - ts)).clamp(-0.0005 * ha, 0.0005 * ha);
                }
            }
            self.next_synth = ts + hop;
            self.last_voiced = is_voiced;
        }

        for c in 0..channels {
            if e < 0 {
                y[c] = 0.0;
                continue;
            }
            let slot = self.acc[c][(e & m as i64) as usize];
            y[c] = slot;
            self.acc[c][(e & m as i64) as usize] = 0.0;
        }
        if e >= 0 {
            let idx = (e & m as i64) as usize;
            let ws = self.wsum[idx];
            if self.normalise > 0.0 && ws > 1e-3 {
                let g = 1.0 + self.normalise * (1.0 / ws.clamp(0.5, 2.0) - 1.0);
                for c in 0..channels {
                    y[c] *= g;
                }
            }
            self.wsum[idx] = 0.0;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Breath noise (round 190bb)

pub const BREATH_MAX_BANDS: usize = 19;
pub const BREATH_SECTIONS: usize = 4;
const BREATH_LANES: usize = 20; // maxBands rounded up to a multiple of 4

/// Aspiration noise for a voice: a channel vocoder whose bands follow the voice's power.
pub struct BreathNoise {
    b0: [f32; BREATH_LANES],
    a1: [f32; BREATH_LANES],
    a2: [f32; BREATH_LANES],
    v1: [[f32; BREATH_LANES]; BREATH_SECTIONS],
    v2: [[f32; BREATH_LANES]; BREATH_SECTIONS],
    n1: [[f32; BREATH_LANES]; BREATH_SECTIONS],
    n2: [[f32; BREATH_LANES]; BREATH_SECTIONS],
    power: [f32; BREATH_LANES],
    scale: [f32; BREATH_LANES],
    weight2: [f32; BREATH_LANES],
    centre: [f64; BREATH_MAX_BANDS],
    weight: [f64; BREATH_MAX_BANDS],
    count: usize,
    follow: f32,
    rng: u32,
}

impl Default for BreathNoise {
    fn default() -> Self {
        Self::new()
    }
}

impl BreathNoise {
    pub fn new() -> Self {
        Self {
            b0: [0.0; BREATH_LANES],
            a1: [0.0; BREATH_LANES],
            a2: [0.0; BREATH_LANES],
            v1: [[0.0; BREATH_LANES]; BREATH_SECTIONS],
            v2: [[0.0; BREATH_LANES]; BREATH_SECTIONS],
            n1: [[0.0; BREATH_LANES]; BREATH_SECTIONS],
            n2: [[0.0; BREATH_LANES]; BREATH_SECTIONS],
            power: [0.0; BREATH_LANES],
            scale: [0.0; BREATH_LANES],
            weight2: [0.0; BREATH_LANES],
            centre: [0.0; BREATH_MAX_BANDS],
            weight: [0.0; BREATH_MAX_BANDS],
            count: 0,
            follow: 0.0,
            rng: 0x9E3779B9,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        let fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 }.clamp(8000.0, 192000.0);
        self.count = 0;
        for b in 0..BREATH_LANES {
            self.b0[b] = 0.0;
            self.a1[b] = 0.0;
            self.a2[b] = 0.0;
            self.scale[b] = 0.0;
            self.weight2[b] = 0.0;
        }
        const Q: f64 = 1.875;
        for b in 0..BREATH_MAX_BANDS {
            let fc = 250.0 * 2f64.powf(b as f64 / 3.0);
            if fc > 0.42 * fs {
                break;
            }
            let w0 = 2.0 * PI * fc / fs;
            let alpha = w0.sin() / (2.0 * Q);
            let a0 = 1.0 + alpha;
            self.b0[b] = (alpha / a0) as f32;
            self.a1[b] = (-2.0 * w0.cos() / a0) as f32;
            self.a2[b] = ((1.0 - alpha) / a0) as f32;
            self.centre[b] = fc;
            self.weight[b] = 10f64.powf((6.0 * (fc / 2000.0).log2()).clamp(-18.0, 12.0) / 20.0);
            let (bb0, aa1, aa2) = (self.b0[b] as f64, self.a1[b] as f64, self.a2[b] as f64);
            let mut sum = 0.0;
            const POINTS: usize = 4096;
            for k in 0..POINTS {
                let w = PI * (k as f64 + 0.5) / POINTS as f64;
                let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
                let (nr, ni) = (bb0 * (1.0 - c2), bb0 * s2);
                let (dr, di) = (1.0 + aa1 * c1 + aa2 * c2, -aa1 * s1 - aa2 * s2);
                let h2 = (nr * nr + ni * ni) / (dr * dr + di * di);
                sum += h2 * h2 * h2 * h2;
            }
            self.scale[b] = (self.weight[b] / (sum / POINTS as f64 / 3.0).max(1e-30).sqrt()) as f32;
            self.weight2[b] = (self.weight[b] * self.weight[b]) as f32;
            self.count = b + 1;
        }
        self.follow = (1.0 - (-1.0 / (0.0015 * fs)).exp()) as f32;
        self.reset();
    }

    pub fn reset(&mut self) {
        for k in 0..BREATH_SECTIONS {
            for b in 0..BREATH_LANES {
                self.v1[k][b] = 0.0;
                self.v2[k][b] = 0.0;
                self.n1[k][b] = 0.0;
                self.n2[k][b] = 0.0;
            }
        }
        self.power = [0.0; BREATH_LANES];
        self.rng = 0x9E3779B9;
    }

    pub fn bands(&self) -> usize {
        self.count
    }
    pub fn band_hz(&self, b: i32) -> f64 {
        self.centre[b.clamp(0, BREATH_MAX_BANDS as i32 - 1) as usize]
    }
    pub fn band_weight(&self, b: i32) -> f64 {
        self.weight[b.clamp(0, BREATH_MAX_BANDS as i32 - 1) as usize]
    }

    /// One sample: `voice` is the (mono) voice the noise is shaped by, `gain` its level.
    pub fn process(&mut self, voice: f32, gain: f32) -> f32 {
        let mut voice = voice;
        let mut gain = gain;
        if !(voice.abs() < 1.0e6) {
            voice = 0.0;
        }
        if !(gain > 0.0 && gain < 1.0e6) {
            gain = 0.0;
        }
        let mut v = [0.0f32; BREATH_LANES];
        let mut nz = [0.0f32; BREATH_LANES];
        for b in 0..BREATH_LANES {
            v[b] = voice;
            nz[b] = 0.0;
        }
        for b in 0..self.count {
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 17;
            self.rng ^= self.rng << 5;
            nz[b] = (self.rng as f64 / 2147483647.5 - 1.0) as f32;
        }
        for k in 0..BREATH_SECTIONS {
            for b in 0..BREATH_LANES {
                let bx = self.b0[b] * v[b];
                let y = bx + self.v1[k][b];
                self.v1[k][b] = -self.a1[b] * y + self.v2[k][b];
                self.v2[k][b] = -bx - self.a2[b] * y;
                v[b] = y;
            }
            for b in 0..BREATH_LANES {
                let bx = self.b0[b] * nz[b];
                let y = bx + self.n1[k][b];
                self.n1[k][b] = -self.a1[b] * y + self.n2[k][b];
                self.n2[k][b] = -bx - self.a2[b] * y;
                nz[b] = y;
            }
        }
        let mut sp = [0.0f32; 4];
        let mut sw = [0.0f32; 4];
        for b in 0..BREATH_LANES {
            self.power[b] += self.follow * (v[b] * v[b] - self.power[b]);
            nz[b] *= self.scale[b] * self.power[b].max(0.0).sqrt();
            sp[b & 3] += self.power[b];
            sw[b & 3] += self.weight2[b] * self.power[b];
        }
        let mut out = 0.0f32;
        for b in 0..self.count {
            out += nz[b];
        }
        let voice_power = (sp[0] + sp[1]) + (sp[2] + sp[3]);
        let noise_power = gain * gain * ((sw[0] + sw[1]) + (sw[2] + sw[3]));
        if noise_power > voice_power {
            gain *= (voice_power.max(0.0) / noise_power).sqrt();
        }
        let y = gain * out;
        if y.is_finite() {
            y
        } else {
            0.0
        }
    }

    /// flushes states that fell under the denormal range (call once per block)
    pub fn tidy(&mut self) {
        let mut flush = |x: &mut f32| {
            if !(x.abs() > 1e-25) {
                *x = 0.0;
            }
        };
        for b in 0..BREATH_LANES {
            for k in 0..BREATH_SECTIONS {
                flush(&mut self.v1[k][b]);
                flush(&mut self.v2[k][b]);
            }
            flush(&mut self.power[b]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breath_bands_follow_the_rate() {
        let mut b = BreathNoise::new();
        b.prepare(48000.0);
        assert_eq!(b.bands(), 19);
        assert!((b.band_hz(0) - 250.0).abs() < 1e-9);
        b.prepare(8000.0);
        assert!(b.bands() < 19);
        assert!((b.band_hz(0) - 250.0).abs() < 1e-9);
    }

    #[test]
    fn breath_is_deterministic_and_bounded() {
        let mut a = BreathNoise::new();
        a.prepare(48000.0);
        let mut b = BreathNoise::new();
        b.prepare(48000.0);
        let mut ya = Vec::new();
        let mut yb = Vec::new();
        for i in 0..2048 {
            let x = 0.3 * (i as f32 * 0.05).sin();
            ya.push(a.process(x, 0.5));
            yb.push(b.process(x, 0.5));
        }
        assert_eq!(ya, yb);
        assert!(ya.iter().all(|v| v.is_finite()));
        assert!(ya.iter().any(|v| *v != 0.0));
    }


    #[test]
    fn scales_and_notes() {
        assert_eq!(scale_mask(Scale::Major, 0, 0xfff), 0xab5);
        assert_eq!(scale_mask(Scale::Major, 2, 0xfff), 0xad6);
        assert_eq!(nearest_note(60.4, 0xfff, -1, 0.0), 60);
        assert_eq!(nearest_note(60.6, 0xfff, -1, 0.0), 61);
        let (key, mode) = detect_key(&[8.0, 0.0, 5.0, 0.0, 4.0, 0.0, 3.0, 7.0, 0.0, 2.0, 0.0, 1.0]);
        assert_eq!((key, mode), (0, Scale::Major));
        assert_eq!(hz_to_note(440.0, 440.0), 69.0);
        assert!((note_to_hz(69.0, 440.0) - 440.0).abs() < 1e-9);
    }

    /// The scale / note-choice checks of `tests/LynxTuneTests95.inc`
    /// (`vocal_scales_and_note_choice_round95`).
    #[test]
    fn scales_and_note_choice_match_the_cpp() {
        assert_eq!(scale_mask(Scale::Major, 0, 0xfff), 0b101010110101); // C D E F G A B
        assert_eq!(scale_mask(Scale::Minor, 9, 0xfff), 0b101010110101); // A minor = C major's notes
        assert_eq!(scale_mask(Scale::Chromatic, 5, 0xfff), 0xfff);
        assert_eq!(scale_mask(Scale::Custom, 3, 0x81), 0x81);
        assert_eq!(
            scale_mask(Scale::MajorPentatonic, 7, 0xfff),
            (1 << 7) | (1 << 9) | (1 << 11) | (1 << 2) | (1 << 4)
        );
        // a negative key wraps like the C++ (key = ((key % 12) + 12) % 12)
        assert_eq!(scale_mask(Scale::Major, -12, 0xfff), scale_mask(Scale::Major, 0, 0xfff));

        let c_major = scale_mask(Scale::Major, 0, 0xfff);
        assert_eq!(nearest_note(61.4, c_major, -1, 0.0), 62); // C#+40 → D
        assert_eq!(nearest_note(61.4, 0xfff, -1, 0.0), 61); // chromatic → C#
        assert_eq!(nearest_note(60.45, 0xfff, -1, 0.0), 60);
        // hysteresis: a note wobbling just past the midpoint stays on its current target
        assert_eq!(nearest_note(60.55, 0xfff, 60, 0.1), 60);
        assert_eq!(nearest_note(60.65, 0xfff, 60, 0.1), 61);
        // an empty mask behaves like the chromatic one; `current` is only kept while it is allowed
        assert_eq!(nearest_note(61.4, 0, -1, 0.0), 61);
        assert_eq!(nearest_note(61.4, c_major, 61, 0.0), 62);
        assert!((hz_to_note(440.0, 440.0) - 69.0).abs() < 1e-12);
        assert!((note_to_hz(60.0, 432.0) - 432.0 * (-9.0f64 / 12.0).exp2()).abs() < 1e-9);

        assert_eq!(detect_key(&[0.0; 12]), (-1, Scale::Major)); // an empty histogram
        let all = [
            Scale::Chromatic, Scale::Major, Scale::Minor, Scale::HarmonicMinor, Scale::MelodicMinor,
            Scale::MajorPentatonic, Scale::MinorPentatonic, Scale::Blues, Scale::Dorian, Scale::Mixolydian,
            Scale::Phrygian, Scale::Lydian, Scale::Locrian, Scale::Custom, Scale::WholeTone, Scale::Diminished,
        ];
        assert_eq!(all.len(), SCALE_COUNT_ALL);
        for s in all {
            assert!(!scale_name(s).is_empty());
        }
    }

    /// A synthetic vowel: harmonics of `f0` through one resonance, at `fs`.
    fn vowel(fs: f64, n: usize, f0: impl Fn(f64) -> f64) -> Vec<f32> {
        let mut ph = 0.0;
        (0..n)
            .map(|i| {
                let f = f0(i as f64 / fs);
                ph += 2.0 * PI * f / fs;
                let mut v = 0.0;
                let mut k = 1;
                while (k as f64) * f < 8000.0 {
                    let fk = k as f64 * f;
                    let res = 1.0 / (1.0 + ((fk - 700.0) / 120.0).powi(2)).sqrt() + 0.1;
                    v += 0.2 * res / (1.0 + fk / 400.0) * (k as f64 * ph).sin();
                    k += 1;
                }
                v as f32
            })
            .collect()
    }

    fn cents(hz: f64, reference: f64) -> f64 {
        1200.0 * (hz / reference).log2()
    }

    /// `tests/LynxTuneTests95.inc` (`vocal_pitch_detector_accuracy_round95`): within 1 cent on
    /// steady synthetic vowels at three rates, 82 Hz … 700 Hz; silence and noise are not voiced.
    #[test]
    fn detector_accuracy_across_rates() {
        let mut worst = 0.0f64;
        let mut voiced_share = 0;
        let mut frames = 0;
        for &fs in &[44100.0, 48000.0, 96000.0] {
            for &hz in &[82.0, 110.0, 196.0, 261.63, 440.0, 700.0] {
                let x = vowel(fs, (fs * 0.6) as usize, |_| hz);
                let mut det = PitchDetector::new();
                det.prepare(fs, 60.0, 1000.0, (fs * 0.003) as i32);
                let mut last = 0.0;
                for &v in &x {
                    if det.push(v) {
                        frames += 1;
                        if det.estimate().voiced {
                            voiced_share += 1;
                            last = det.estimate().hz;
                        }
                    }
                }
                worst = worst.max(cents(last, hz).abs());
            }
        }
        assert!(worst < 1.0, "worst {} cents", worst);
        assert_eq!(voiced_share, frames);

        let mut det = PitchDetector::new();
        det.prepare(44100.0, 60.0, 1000.0, 128);
        let mut seed = 7u32;
        let mut voiced_noise = 0;
        for i in 0..44100 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let v = if i < 22050 { 0.0 } else { 0.3 * ((seed >> 8) as f32 / 16777216.0 - 0.5) };
            if det.push(v) && det.estimate().voiced {
                voiced_noise += 1;
            }
        }
        assert_eq!(voiced_noise, 0);
    }

    fn track(det: &mut PitchDetector, x: &[f32]) -> Vec<(f64, f64, f32, f32, bool)> {
        let mut v = Vec::new();
        for &s in x {
            if det.push(s) {
                let e = *det.estimate();
                v.push((e.period, e.hz, e.clarity, e.level, e.voiced));
            }
        }
        v
    }

    /// `tests/Tune190liTests.inc` (`vocal_pitch_scratch_buffers_keep_no_state_round190li`):
    /// a fresh detector, one that ran other material and was reset, and one prepared at another
    /// rate first all give the same estimates.
    #[test]
    fn detector_scratch_buffers_keep_no_state() {
        let fs = 48000.0;
        let x = vowel(fs, (0.9 * fs) as usize, |t| {
            190.0 * (2.0f64).powf((t * 500.0 + 30.0 * (2.0 * PI * 5.5 * t).sin()) / 1200.0)
        });
        let other = vowel(fs, (0.5 * fs) as usize, |_| 523.0);
        let mut a = PitchDetector::new();
        a.prepare(fs, 80.0, 1000.0, 139);
        let mut b = PitchDetector::new();
        b.prepare(fs, 80.0, 1000.0, 139);
        let mut c = PitchDetector::new();
        c.prepare(96000.0, 55.0, 700.0, 278);
        track(&mut b, &other);
        track(&mut c, &other);
        b.reset();
        c.prepare(fs, 80.0, 1000.0, 139);
        let ea = track(&mut a, &x);
        let eb = track(&mut b, &x);
        let ec = track(&mut c, &x);
        assert!(!ea.is_empty());
        assert_eq!(ea, eb);
        assert_eq!(ea, ec);
    }

    /// `tests/TuneBreath190bbTests.inc`: the band tilt law, the band clamp, the 8 kHz bank, and
    /// the input guards (gain 0, silence, non-finite) of the breath noise.
    #[test]
    fn breath_weights_and_guards() {
        let mut b = BreathNoise::new();
        b.prepare(44100.0);
        assert_eq!(b.bands(), BREATH_MAX_BANDS);
        assert!((b.band_hz(0) - 250.0).abs() < 1e-9);
        assert!((b.band_hz(9) - 2000.0).abs() < 1e-6);
        assert!((b.band_weight(9) - 1.0).abs() < 1e-9);
        assert!((20.0 * b.band_weight(12).log10() - 6.0).abs() < 1e-6);
        assert!((20.0 * b.band_weight(0).log10() + 18.0).abs() < 1e-6);
        assert!((20.0 * b.band_weight(18).log10() - 12.0).abs() < 1e-6);
        // out-of-range band indices clamp like the C++
        assert_eq!(b.band_hz(-3), b.band_hz(0));
        assert_eq!(b.band_weight(99), b.band_weight(18));
        b.prepare(8000.0);
        assert_eq!(b.bands(), 12);

        b.prepare(44100.0);
        assert_eq!(b.process(0.5, 0.0), 0.0); // gain 0: exactly nothing
        b.reset();
        assert_eq!(b.process(0.0, 1.0), 0.0); // a silent voice: exactly nothing
        b.reset();
        assert_eq!(b.process(f32::NAN, 1.0), 0.0);
        assert_eq!(b.process(f32::INFINITY, 1.0), 0.0);
        assert_eq!(b.process(0.3, f32::NAN), 0.0);
        assert!(b.process(0.3, 1.0).is_finite());

        // a voice far into the denormal range: finite and as quiet
        b.reset();
        let mut finite = true;
        let mut peak = 0.0f32;
        for i in 0..20000 {
            let y = b.process((1.0e-20 * (2.0 * PI * 1000.0 * i as f64 / 44100.0).sin()) as f32, 2.0);
            finite = finite && y.is_finite();
            peak = peak.max(y.abs());
        }
        assert!(finite);
        assert!(peak < 1.0e-15, "peak {}", peak);
    }

    #[test]
    fn detector_finds_a_sine() {
        let n = 48000;
        let mut det = PitchDetector::new();
        det.prepare(48000.0, 70.0, 1000.0, 128);
        let mut last = PitchEstimate::default();
        for i in 0..n {
            let x = 0.5 * (2.0 * PI * 220.0 * i as f64 / 48000.0).sin() as f32;
            if det.push(x) {
                last = *det.estimate();
            }
        }
        assert!(last.voiced);
        assert!((last.hz - 220.0).abs() < 4.0, "hz {}", last.hz);
    }

    #[test]
    fn psola_delays_and_is_deterministic() {
        let mut p = Psola::new();
        p.prepare(48000.0, 48000.0 / 70.0, 1264);
        let mut p2 = Psola::new();
        p2.prepare(48000.0, 48000.0 / 70.0, 1264);
        let mut a = Vec::new();
        let mut b = Vec::new();
        for i in 0..4096 {
            let x = 0.3 * (2.0 * PI * 200.0 * i as f64 / 48000.0).sin() as f32;
            for (ps, out) in [(&mut p, &mut a), (&mut p2, &mut b)] {
                ps.set_pitch(240.0, true);
                ps.set_shift(1.1, 1.0);
                let mut y = [0.0f32; 1];
                ps.process(&[x], &mut y, 1);
                out.push(y[0]);
            }
        }
        assert_eq!(a, b);
        assert!(a.iter().all(|v| v.is_finite()));
        assert!(a[..1000].iter().all(|v| *v == 0.0)); // the delay
        assert!(a[2000..].iter().any(|v| *v != 0.0));
    }

    // ---- tests/Vocal190liTests.inc: the sung-pitch slice that lives in this crate (the detector
    // over a low voice with a strong first formant). The note segmentation / octave guard around
    // it is NewtoneFx's (lynx-core-d); here the loose (0.3, NewtoneFx's voicing) and strict
    // (0.15, the tuner's) detector thresholds must both read the sung notes' centres.
    #[test]
    fn sung_line_detector_reads_low_voices_round190li() {
        // the C++ test's `line()`: harmonics of f0 through a resonance at `formant`, 20 ms fades
        fn sung(spec: &[(f64, f64)], formant: f64) -> Vec<f32> {
            let fs = 48000.0;
            let mut ph = 0.0f64;
            let mut out = Vec::new();
            for &(midi, secs) in spec {
                let n = (secs * fs) as usize;
                let f0 = if midi > 0.0 { 440.0 * 2f64.powf((midi - 69.0) / 12.0) } else { 0.0 };
                let ramp = (0.02 * fs) as usize;
                for i in 0..n {
                    let mut v = 0.0f32;
                    if f0 > 0.0 {
                        ph += 2.0 * PI * f0 / fs;
                        let mut k = 1usize;
                        while (k as f64) * f0 < 8000.0 {
                            let fk = k as f64 * f0;
                            let res = 1.0 / (1.0 + ((fk - formant) / 120.0).powi(2)).sqrt() + 0.1;
                            v += (0.2 * res / (1.0 + fk / 400.0) * (k as f64 * ph).sin()) as f32;
                            k += 1;
                        }
                        let fade = (i as f64 / ramp as f64).min((n - i) as f64 / ramp as f64).min(1.0);
                        v *= fade as f32;
                    }
                    out.push(v);
                }
            }
            out
        }
        fn median_midi(frames: &[PitchFrame], hop: i32, a: f64, b: f64, fs: f64) -> f64 {
            let mut v: Vec<f64> = frames
                .iter()
                .enumerate()
                .filter(|(k, f)| {
                    let t = *k as f64 * hop as f64 / fs;
                    t >= a && t < b && f.hz > 0.0
                })
                .map(|(_, f)| hz_to_note(f.hz, 440.0))
                .collect();
            assert!(!v.is_empty(), "no voiced frames in [{}, {})", a, b);
            v.sort_by(|x, y| x.partial_cmp(y).unwrap());
            v[v.len() / 2]
        }
        let x = sung(&[(0.0, 0.2), (45.0, 0.6), (0.0, 0.15), (50.0, 0.6), (0.0, 0.2)], 730.0);
        let n = x.len();
        for threshold in [0.15f32, 0.3] {
            let frames = analyse_pitch(&x, n, 48000.0, 128, 60.0, 1000.0, threshold);
            let lo = median_midi(&frames, 128, 0.45, 0.70, 48000.0);
            let hi = median_midi(&frames, 128, 1.15, 1.40, 48000.0);
            assert!((lo - 45.0).abs() < 0.2, "threshold {}: note 45 reads {}", threshold, lo);
            assert!((hi - 50.0).abs() < 0.2, "threshold {}: note 50 reads {}", threshold, hi);
        }
    }

    #[test]
    fn offline_analysis_reports_frames() {
        let n = 16384;
        let x: Vec<f32> = (0..n).map(|i| 0.4 * (2.0 * PI * 300.0 * i as f64 / 48000.0).sin() as f32).collect();
        let frames = analyse_pitch(&x, n, 48000.0, 128, 60.0, 1000.0, 0.15);
        assert!(!frames.is_empty());
        let voiced: Vec<f64> = frames.iter().filter(|f| f.hz > 0.0).map(|f| f.hz).collect();
        assert!(!voiced.is_empty());
        let mean: f64 = voiced.iter().sum::<f64>() / voiced.len() as f64;
        assert!((mean - 300.0).abs() < 8.0, "mean {}", mean);
    }
}
