//! Port of the Tap/Capture, analysis and Wave Candy parts of
//! `src/core/VisualFx.{h,cpp}`: the lock-free tap ring, the video-export capture,
//! the FFT/spectrum/log-bands/trigger analysis, the level meters (peak/PPM/RMS/VU/LUFS),
//! Wave Candy's parameter laws and FL state reading, and the Visualizer's parameter
//! texts. Neither visual plugin changes the sound. The scene (`scene`), `FrameAnalyzer`
//! and `ParticleField` parts of VisualFx.cpp are not ported yet.
//!
//! `Capture` arming uses a raw pointer exactly as the C++ `std::atomic<Capture*>`:
//! the caller must keep the `Capture` alive while armed and disarm before dropping it.

use std::any::Any;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use lynx_core::song::mixer::EffectKind;
use lynx_dsp::effects::{Effect, EffectParams};

pub const TAP_SIZE: usize = 1 << 15;
pub const SHOWN_PARAMS: usize = 16;

fn to_db(linear: f64) -> f32 {
    if linear > 1.0e-7 {
        (20.0 * linear.log10()) as f32
    } else {
        -140.0
    }
}

// ================================================================================================ Tap and capture

/// The video export's recording of what a slot heard while the song rendered.
#[derive(Default)]
pub struct Capture {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub used: usize,
    pub params: Vec<ParamPoint>,
    pub params_used: usize,
    pub overflow: bool,
    /// Frames processed while armed, playing or not (diagnostics).
    pub seen: usize,
}

#[derive(Clone, Copy, Default)]
pub struct ParamPoint {
    /// Sample index where these values start.
    pub at: usize,
    pub values: [f32; SHOWN_PARAMS],
}

impl Capture {
    pub fn reserve(&mut self, frames: usize) {
        self.left.assign(frames, 0.0);
        self.right.assign(frames, 0.0);
        self.used = 0;
        self.params.assign(frames / 64 + 16, ParamPoint::default());
        self.params_used = 0;
        self.overflow = false;
    }
}
trait AssignExt<T: Clone> {
    fn assign(&mut self, n: usize, x: T);
}
impl<T: Clone> AssignExt<T> for Vec<T> {
    fn assign(&mut self, n: usize, x: T) {
        self.clear();
        self.resize(n, x);
    }
}

/// The tap: the slot's stereo signal for the editor, in a lock-free ring.
pub struct Tap {
    l: Box<[AtomicU32]>,
    r: Box<[AtomicU32]>,
    params: [AtomicU32; SHOWN_PARAMS],
    count: AtomicU64,
    pub sample_rate: AtomicU64,
}

impl Default for Tap {
    fn default() -> Self {
        Self::new()
    }
}

impl Tap {
    pub fn new() -> Self {
        let ring = || {
            (0..TAP_SIZE)
                .map(|_| AtomicU32::new(0))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        };
        Self {
            l: ring(),
            r: ring(),
            params: std::array::from_fn(|_| AtomicU32::new(0)),
            count: AtomicU64::new(0),
            sample_rate: AtomicU64::new(48000.0f64.to_bits()),
        }
    }

    pub fn write(&self, left: &[f32], right: &[f32], n: usize) {
        let at = self.count.load(Ordering::Relaxed);
        for i in 0..n {
            let k = ((at + i as u64) & (TAP_SIZE as u64 - 1)) as usize;
            self.l[k].store(left[i].to_bits(), Ordering::Relaxed);
            self.r[k].store(right[i].to_bits(), Ordering::Relaxed);
        }
        self.count
            .store(at + n as u64, Ordering::Release);
    }

    pub fn publish_params(&self, p: &EffectParams) {
        for i in 0..SHOWN_PARAMS {
            self.params[i].store(p[i].to_bits(), Ordering::Relaxed);
        }
    }

    /// The newest `count` (at most `tapSize`) frames, oldest first (zeros before
    /// anything was written); returns how many frames were ever written.
    pub fn read(&self, left: &mut [f32], right: &mut [f32], count: usize) -> u64 {
        let n = count.min(TAP_SIZE).min(left.len()).min(right.len());
        let end = self.count.load(Ordering::Acquire);
        for i in 0..n {
            let back = (n - i) as u64;
            if back > end {
                left[i] = 0.0;
                right[i] = 0.0;
                continue;
            }
            let k = ((end - back) & (TAP_SIZE as u64 - 1)) as usize;
            left[i] = f32::from_bits(self.l[k].load(Ordering::Relaxed));
            right[i] = f32::from_bits(self.r[k].load(Ordering::Relaxed));
        }
        end
    }

    pub fn written(&self) -> u64 {
        self.count.load(Ordering::Acquire)
    }

    pub fn param(&self, i: i32) -> f32 {
        if (0..SHOWN_PARAMS as i32).contains(&i) {
            f32::from_bits(self.params[i as usize].load(Ordering::Relaxed))
        } else {
            0.0
        }
    }
}

/// The effect of a Wave Candy or Visualizer slot: passes the audio unchanged and feeds
/// its tap (and, during a video export, the armed capture).
pub struct VisualEffect {
    pub tap: Tap,
    capture: *mut Capture,
    playing: bool,
}

// The capture pointer follows the C++ contract above (armed only while the owner lives).
unsafe impl Send for VisualEffect {}

impl Default for VisualEffect {
    fn default() -> Self {
        Self::new()
    }
}

impl VisualEffect {
    pub fn new() -> Self {
        Self {
            tap: Tap::new(),
            capture: std::ptr::null_mut(),
            playing: false,
        }
    }

    /// Arm (or with `None`, disarm) the capture. The `Capture` must outlive the arming.
    pub fn set_capture(&mut self, capture: Option<*mut Capture>) {
        self.capture = capture.unwrap_or(std::ptr::null_mut());
    }
}

impl Effect for VisualEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.tap
            .sample_rate
            .store(sample_rate.to_bits(), Ordering::Relaxed);
    }
    fn reset(&mut self) {}
    fn set_playing(&mut self, on: bool) {
        self.playing = on;
    }
    // The Visualizer's scene lives in the slot's state but changes nothing in the audio.
    fn accept_state(&mut self, _state: &[u8]) -> bool {
        true
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        self.tap.write(left, right, n);
        self.tap.publish_params(params);

        // SAFETY: armed through `set_capture` under the contract documented above.
        if self.capture.is_null() {
            return;
        }
        let c = unsafe { &mut *self.capture };
        c.seen += n;
        if !self.playing || c.overflow {
            return;
        }
        if c.used + n > c.left.len() || c.params_used >= c.params.len() {
            c.overflow = true;
            return;
        }
        let point = &mut c.params[c.params_used];
        c.params_used += 1;
        point.at = c.used;
        point.values.copy_from_slice(&params[..SHOWN_PARAMS]);
        c.left[c.used..c.used + n].copy_from_slice(&left[..n]);
        c.right[c.used..c.used + n].copy_from_slice(&right[..n]);
        c.used += n;
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make() -> Box<dyn Effect> {
    Box::new(VisualEffect::new())
}

/// The tap of a running Wave Candy / Visualizer effect (`None` for any other effect).
pub fn tap_of(effect: &dyn Effect) -> Option<&Tap> {
    effect.as_any().downcast_ref::<VisualEffect>().map(|v| &v.tap)
}

/// Arms (or with `None`, disarms) the capture of a running visual effect.
pub fn set_capture(effect: &mut dyn Effect, capture: Option<*mut Capture>) -> bool {
    match effect.as_any_mut().downcast_mut::<VisualEffect>() {
        Some(v) => {
            v.set_capture(capture);
            true
        }
        None => false,
    }
}

pub fn is_visual_kind(kind: EffectKind) -> bool {
    kind == EffectKind::WaveCandy || kind == EffectKind::Visualizer
}

// ================================================================================================ Analysis

pub mod analysis {
    use super::{to_db, PI};

    #[derive(Clone, Copy, Default, Debug, PartialEq)]
    pub struct ComplexF32 {
        pub re: f32,
        pub im: f32,
    }
    impl ComplexF32 {
        pub fn new(re: f32, im: f32) -> Self {
            Self { re, im }
        }
        fn mul(self, o: Self) -> Self {
            Self {
                re: self.re * o.re - self.im * o.im,
                im: self.re * o.im + self.im * o.re,
            }
        }
        fn abs(self) -> f32 {
            (self.re * self.re + self.im * self.im).sqrt()
        }
    }

    /// In-place radix-2 FFT (size a power of two).
    pub fn fft(a: &mut [ComplexF32]) {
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
        let mut len = 2usize;
        while len <= n {
            let angle = -2.0 * PI / len as f64;
            let step = ComplexF32::new(angle.cos() as f32, angle.sin() as f32);
            for i in (0..n).step_by(len) {
                let mut w = ComplexF32::new(1.0, 0.0);
                for k in 0..len / 2 {
                    let u = a[i + k];
                    let v = a[i + k + len / 2].mul(w);
                    a[i + k] = ComplexF32::new(u.re + v.re, u.im + v.im);
                    a[i + k + len / 2] = ComplexF32::new(u.re - v.re, u.im - v.im);
                    w = w.mul(step);
                }
            }
            len <<= 1;
        }
    }

    /// Magnitudes in dB of `n` (power of two) samples with a Hann window, scaled so a
    /// full-scale sine reads 0 dB: n/2 + 1 values into `db`. `work` is scratch.
    pub fn spectrum_db(x: &[f32], db: &mut Vec<f32>, work: &mut Vec<ComplexF32>) {
        let n = x.len();
        work.clear();
        work.reserve(n);
        for (i, &s) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos();
            work.push(ComplexF32::new((s as f64 * w) as f32, 0.0));
        }
        fft(work);
        db.clear();
        // a full-scale sine: |X| = n/2 * 0.5 (the Hann window's coherent gain)
        let scale = 4.0 / n as f64;
        for k in 0..=n / 2 {
            db.push(to_db(work[k].abs() as f64 * scale));
        }
    }

    /// `bands` values (dB) at log-spaced frequencies from `lo_hz` to `hi_hz`: the loudest
    /// bin within each band, interpolated between bins where the bands are narrower than
    /// a bin; `tilt` adds dB per octave around 1 kHz.
    pub fn log_bands(db: &[f32], sample_rate: f64, fft_size: i32, lo_hz: f64, hi_hz: f64, out: &mut [f32], tilt_db_per_octave: f64) {
        if out.is_empty() || db.len() < 2 {
            return;
        }
        let bands = out.len() as i32;
        let bin_hz = sample_rate / fft_size as f64;
        let last = db.len() as f64 - 1.0;
        let ratio = (hi_hz / lo_hz).ln();
        for b in 0..bands {
            let f0 = lo_hz * (ratio * b as f64 / bands as f64).exp();
            let f1 = lo_hz * (ratio * (b + 1) as f64 / bands as f64).exp();
            let k0 = (f0 / bin_hz).clamp(0.0, last);
            let k1 = (f1 / bin_hz).clamp(0.0, last);
            let mut v = -140.0f32;
            if k1.floor() - k0.ceil() >= 0.0 {
                for k in k0.ceil() as usize..=k1.floor() as usize {
                    v = v.max(db[k]);
                }
            } else {
                // narrower than a bin: interpolated at the band's centre
                let kc = ((f0 * f1).sqrt() / bin_hz).clamp(0.0, last);
                let i = kc as usize;
                let frac = (kc - i as f64) as f32;
                v = if i + 1 < db.len() {
                    db[i] + (db[i + 1] - db[i]) * frac
                } else {
                    db[i]
                };
            }
            if tilt_db_per_octave != 0.0 {
                v += (tilt_db_per_octave * ((f0 * f1).sqrt() / 1000.0).log2()) as f32;
            }
            out[b as usize] = v;
        }
    }

    /// The oscilloscope's start: the newest rising zero crossing that leaves `span`
    /// samples after it (else n - span).
    pub fn trigger_point(x: &[f32], span: i32) -> i32 {
        let n = x.len() as i32;
        let latest = n - span;
        if latest <= 1 {
            return latest.max(0);
        }
        // search back at most one span for a rising crossing
        let mut i = latest;
        while i > (1).max(latest - span) {
            if x[(i - 1) as usize] < 0.0 && x[i as usize] >= 0.0 {
                return i;
            }
            i -= 1;
        }
        latest
    }

    // Level meter ballistics (FL Wave Candy's meter modes).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum MeterMode {
        Peak = 0,
        Ppm = 1,
        Rms = 2,
        Vu = 3,
        Lufs = 4,
    }

    #[derive(Clone, Copy)]
    struct Biquad {
        b0: f64,
        b1: f64,
        b2: f64,
        a1: f64,
        a2: f64,
        z1: f64,
        z2: f64,
    }
    impl Default for Biquad {
        fn default() -> Self {
            Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
        }
    }
    impl Biquad {
        fn run(&mut self, x: f64) -> f64 {
            let y = self.b0 * x + self.z1;
            self.z1 = self.b1 * x - self.a1 * y + self.z2;
            self.z2 = self.b2 * x - self.a2 * y;
            y
        }
    }

    pub struct Meter {
        rate: f64,
        ms: [f64; 2],
        ppm_state: [f64; 2],
        vu_state: [f64; 2],
        level: [f32; 2],
        peak: [f32; 2],
        hold_left: [f64; 2],
        maximum: f32,
        lufs: f32,
        // K-weighting (two biquads per channel) and the 400 ms mean square
        shelf: [Biquad; 2],
        high_pass: [Biquad; 2],
        k_mean: f64,
    }

    impl Default for Meter {
        fn default() -> Self {
            Self {
                rate: 48000.0,
                ms: [0.0; 2],
                ppm_state: [0.0; 2],
                vu_state: [0.0; 2],
                level: [-144.0; 2],
                peak: [-144.0; 2],
                hold_left: [0.0; 2],
                maximum: -144.0,
                lufs: -144.0,
                shelf: [Biquad::default(); 2],
                high_pass: [Biquad::default(); 2],
                k_mean: 0.0,
            }
        }
    }

    impl Meter {
        pub fn prepare(&mut self, sample_rate: f64) {
            self.rate = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
            // BS.1770 K-weighting (the standard's analog prototypes through the bilinear transform)
            for ch in 0..2 {
                {
                    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
                    let k = (PI * f0 / self.rate).tan();
                    let vh = 10f64.powf(g / 20.0);
                    let vb = vh.powf(0.4996667741545416);
                    let a0 = 1.0 + k / q + k * k;
                    let s = &mut self.shelf[ch];
                    s.b0 = (vh + vb * k / q + k * k) / a0;
                    s.b1 = 2.0 * (k * k - vh) / a0;
                    s.b2 = (vh - vb * k / q + k * k) / a0;
                    s.a1 = 2.0 * (k * k - 1.0) / a0;
                    s.a2 = (1.0 - k / q + k * k) / a0;
                }
                {
                    let (f0, q) = (38.13547087602444, 0.5003270373238773);
                    let k = (PI * f0 / self.rate).tan();
                    let a0 = 1.0 + k / q + k * k;
                    let h = &mut self.high_pass[ch];
                    h.b0 = 1.0;
                    h.b1 = -2.0;
                    h.b2 = 1.0;
                    h.a1 = 2.0 * (k * k - 1.0) / a0;
                    h.a2 = (1.0 - k / q + k * k) / a0;
                }
            }
            self.reset();
        }

        pub fn reset(&mut self) {
            self.ms = [0.0; 2];
            self.ppm_state = [0.0; 2];
            self.vu_state = [0.0; 2];
            self.level = [-144.0; 2];
            self.peak = [-144.0; 2];
            self.hold_left = [0.0; 2];
            self.maximum = -144.0;
            self.lufs = -144.0;
            for b in self.shelf.iter_mut().chain(self.high_pass.iter_mut()) {
                b.z1 = 0.0;
                b.z2 = 0.0;
            }
            self.k_mean = 0.0;
        }

        pub fn process(&mut self, left: &[f32], right: &[f32], n: usize, mode: MeterMode, hold_seconds: f64, decay_db_per_second: f64) {
            if n == 0 {
                return;
            }
            let dt = n as f64 / self.rate;
            let c300 = 1.0 - (-1.0 / (0.3 * self.rate)).exp();
            let c5 = 1.0 - (-1.0 / (0.005 * self.rate)).exp();
            let c400 = 1.0 - (-1.0 / (0.4 * self.rate)).exp();
            let mut block_peak = [0.0f64; 2];
            for ch in 0..2 {
                let x: &[f32] = if ch == 0 { left } else { right };
                for i in 0..n {
                    let s = x[i] as f64;
                    let a = s.abs();
                    block_peak[ch] = block_peak[ch].max(a);
                    self.ms[ch] += (s * s - self.ms[ch]) * c300;
                    // PPM: integrates the attack, the fall is the bar's decay
                    if a > self.ppm_state[ch] {
                        self.ppm_state[ch] += (a - self.ppm_state[ch]) * c5;
                    }
                    self.vu_state[ch] += (a - self.vu_state[ch]) * c300;
                }
            }
            // the K-weighted mean square of both channels (summed, BS.1770)
            for i in 0..n {
                let mut sum = 0.0;
                for ch in 0..2 {
                    let s = if ch == 0 { left[i] } else { right[i] } as f64;
                    let y = self.high_pass[ch].run(self.shelf[ch].run(s));
                    sum += y * y;
                }
                self.k_mean += (sum - self.k_mean) * c400;
            }
            self.lufs = if self.k_mean > 1.0e-12 {
                (-0.691 + 10.0 * self.k_mean.log10()) as f32
            } else {
                -144.0
            };

            let fall = (decay_db_per_second * dt) as f32;
            for ch in 0..2 {
                let mut value = -144.0f32;
                match mode {
                    MeterMode::Peak => value = to_db(block_peak[ch]),
                    MeterMode::Ppm => value = to_db(self.ppm_state[ch]),
                    MeterMode::Rms => value = to_db(self.ms[ch].sqrt()),
                    // a sine reads its RMS
                    MeterMode::Vu => value = to_db(self.vu_state[ch] * (PI / 2.0) / 2.0f64.sqrt()),
                    MeterMode::Lufs => value = self.lufs,
                }
                // peak and PPM bars fall at the decay speed; the integrating meters already move slowly
                self.level[ch] = if mode == MeterMode::Peak || mode == MeterMode::Ppm {
                    value.max(self.level[ch] - fall)
                } else {
                    value
                };
                if mode == MeterMode::Ppm {
                    self.ppm_state[ch] = 10f64.powf(self.level[ch] as f64 / 20.0);
                }
                if self.level[ch] >= self.peak[ch] {
                    self.peak[ch] = self.level[ch];
                    self.hold_left[ch] = hold_seconds;
                } else {
                    self.hold_left[ch] -= dt;
                    if self.hold_left[ch] < 0.0 {
                        self.peak[ch] = self.level[ch].max(self.peak[ch] - fall);
                    }
                }
                self.maximum = self.maximum.max(self.level[ch]);
            }
        }

        pub fn level_db(&self, ch: usize) -> f32 {
            self.level[ch]
        }
        pub fn peak_db(&self, ch: usize) -> f32 {
            self.peak[ch]
        }
        pub fn max_db(&self) -> f32 {
            self.maximum
        }
        /// Round 190oa: the held markers and the highest value drop to the bars.
        pub fn reset_peaks(&mut self) {
            self.peak = self.level;
            self.hold_left = [0.0; 2];
            self.maximum = self.level[0].max(self.level[1]);
        }
        pub fn loudness(&self) -> f32 {
            self.lufs
        }
    }
}

const PI: f64 = 3.14159265358979323846;

// ================================================================================================ Wave Candy

pub mod wavecandy {
    use super::analysis::MeterMode;
    use lynx_core::song::mixer::EffectSlot;

    pub const MODE: usize = 0;
    pub const GAIN: usize = 1;
    pub const HOLD: usize = 2;
    pub const OSC_WINDOW: usize = 3;
    pub const OSC_SEPARATION: usize = 4;
    pub const OSC_SYNC: usize = 5;
    pub const SPEC_SPEED: usize = 6;
    pub const SPEC_RANGE: usize = 7;
    pub const SPEC_SCALE: usize = 8;
    pub const SPEC_WEIGHTING: usize = 9;
    pub const SPEC_RESOLUTION: usize = 10;
    pub const METER_MODE: usize = 11;
    pub const METER_HOLD: usize = 12;
    pub const METER_DECAY: usize = 13;
    pub const METER_SCALE: usize = 14;
    pub const VEC_PERSISTENCE: usize = 15;
    pub const VEC_THICKNESS: usize = 16;
    pub const COLOUR: usize = 17;
    pub const COUNT: usize = 18;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mode {
        Automatic = 0,
        Oscilloscope = 1,
        Spectrum = 2,
        Spectrogram = 3,
        PeakMeter = 4,
        Vectorscope = 5,
    }
    pub const MODE_COUNT: i32 = 6;

    pub fn mode_of(v: f32) -> Mode {
        match (v * (MODE_COUNT - 1) as f32).round().clamp(0.0, (MODE_COUNT - 1) as f32) as i32 {
            1 => Mode::Oscilloscope,
            2 => Mode::Spectrum,
            3 => Mode::Spectrogram,
            4 => Mode::PeakMeter,
            5 => Mode::Vectorscope,
            _ => Mode::Automatic,
        }
    }
    pub fn mode_value(m: Mode) -> f32 {
        m as i32 as f32 / (MODE_COUNT - 1) as f32
    }
    pub fn mode_name(m: Mode) -> &'static str {
        match m {
            Mode::Automatic => "Auto",
            Mode::Oscilloscope => "Oscilloscope",
            Mode::Spectrum => "Spectrum",
            Mode::Spectrogram => "Spectrogram",
            Mode::PeakMeter => "Peak meter",
            Mode::Vectorscope => "Vectorscope",
        }
    }
    /// Auto (FL): a tall narrow display shows the meter, a wide short one the
    /// oscilloscope, anything else the spectrum.
    pub fn resolve(m: Mode, width: i32, height: i32) -> Mode {
        if m != Mode::Automatic {
            return m;
        }
        if height > width * 3 / 2 {
            return Mode::PeakMeter;
        }
        if width > height * 3 {
            return Mode::Oscilloscope;
        }
        Mode::Spectrum
    }

    pub fn meter_mode_of(v: f32) -> MeterMode {
        match (v * 4.0).round().clamp(0.0, 4.0) as i32 {
            1 => MeterMode::Ppm,
            2 => MeterMode::Rms,
            3 => MeterMode::Vu,
            4 => MeterMode::Lufs,
            _ => MeterMode::Peak,
        }
    }
    pub fn meter_mode_value(m: MeterMode) -> f32 {
        m as i32 as f32 / 4.0
    }
    pub fn meter_mode_name(m: MeterMode) -> &'static str {
        match m {
            MeterMode::Peak => "Peak",
            MeterMode::Ppm => "PPM",
            MeterMode::Rms => "RMS",
            MeterMode::Vu => "VU",
            MeterMode::Lufs => "LUFS",
        }
    }

    pub fn gain_db(v: f32) -> f64 {
        (v as f64 * 2.0 - 1.0) * 24.0
    }
    pub fn window_ms(v: f32) -> f64 {
        2.0 * 250f64.powf(v as f64)
    }
    pub fn range_db(v: f32) -> f64 {
        30.0 + 90.0 * v as f64
    }
    pub fn fft_size(v: f32) -> i32 {
        1024 << (v * 4.0).round().clamp(0.0, 4.0) as i32
    }
    pub fn hold_seconds(v: f32) -> f64 {
        5.0 * v as f64
    }
    pub fn decay_db_per_second(v: f32) -> f64 {
        3.0 * 20f64.powf(v as f64)
    }
    pub fn meter_floor_db(v: f32) -> f64 {
        -24.0 - 72.0 * v as f64
    }
    pub fn spec_fall_db_per_frame(v: f32) -> f64 {
        0.5 + 11.5 * v as f64 * v as f64
    }
    pub fn spectrogram_pixels_per_frame(v: f32) -> i32 {
        1 + ((v * 4.0) as i32).clamp(0, 3)
    }

    pub fn param_text(param: usize, v: f32) -> String {
        match param {
            MODE => mode_name(mode_of(v)).to_string(),
            GAIN => format!("{:+.1} dB", gain_db(v)),
            HOLD | OSC_SYNC => {
                if v >= 0.5 {
                    "on".to_string()
                } else {
                    "off".to_string()
                }
            }
            OSC_WINDOW => format!("{:.0} ms", window_ms(v)),
            SPEC_RANGE => format!("{:.0} dB", range_db(v)),
            SPEC_RESOLUTION => format!("{} points", fft_size(v)),
            METER_MODE => meter_mode_name(meter_mode_of(v)).to_string(),
            METER_HOLD => format!("{:.1} s", hold_seconds(v)),
            METER_DECAY => format!("{:.0} dB/s", decay_db_per_second(v)),
            METER_SCALE => format!("{:.0} dB", meter_floor_db(v)),
            COLOUR => format!("{:.0}°", (v * 360.0) as f64),
            _ => format!("{:.0}%", (v * 100.0) as f64),
        }
    }

    /// FL's Wave Candy state: [title] [font] [font height: i32] [4 bytes] [mode: i32 0..3].
    /// Sets the slot's mode parameter; false = not read.
    pub fn from_fl(s: &[u8], slot: &mut EffectSlot) -> bool {
        fn printable(s: &[u8], at: usize, n: usize) -> bool {
            if n == 0 || at + n > s.len() {
                return false;
            }
            (0..n).all(|i| (0x20..=0x7e).contains(&s[at + i]))
        }
        let mut found = -1i32;
        for p in 0..s.len() {
            if p + 2 >= s.len() {
                break;
            }
            let font = s[p] as usize;
            if !(3..=40).contains(&font) || !printable(s, p + 1, font) || !s[p + 1].is_ascii_uppercase() {
                continue;
            }
            let at = p + 1 + font;
            if at + 12 > s.len() {
                continue;
            }
            let height = i32::from_le_bytes([s[at], s[at + 1], s[at + 2], s[at + 3]]);
            let mode = i32::from_le_bytes([s[at + 8], s[at + 9], s[at + 10], s[at + 11]]);
            if !(-60..=-6).contains(&height) || !(0..=3).contains(&mode) {
                continue;
            }
            found = mode; // (the last match: the display settings follow the controls)
        }
        if found < 0 {
            return false;
        }
        // FL's "Spectrum" scrolls
        let modes = [Mode::Oscilloscope, Mode::Spectrogram, Mode::PeakMeter, Mode::Vectorscope];
        slot.params[MODE] = mode_value(modes[found as usize]);
        true
    }
}

// ================================================================================================ Visualizer knobs

pub mod visualizer {
    pub const SENSITIVITY: usize = 0;
    pub const BEAT_THRESHOLD: usize = 1;
    pub const HUE_SHIFT: usize = 2;
    pub const BRIGHTNESS: usize = 3;
    pub const ZOOM: usize = 4;
    pub const SPEED: usize = 5;
    pub const COUNT: usize = 6;

    pub fn param_text(param: usize, v: f32) -> String {
        match param {
            SENSITIVITY => format!("{:+.0} dB", ((v - 0.5) * 36.0) as f64),
            HUE_SHIFT => format!("{:.0}°", (v * 360.0) as f64),
            ZOOM => format!("{:.2}x", 0.5 + v as f64),
            SPEED => format!("{:.2}x", 4f64.powf(v as f64 * 2.0 - 1.0)),
            _ => format!("{:.0}%", (v * 100.0) as f64),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::analysis::{log_bands, spectrum_db, trigger_point, ComplexF32, Meter, MeterMode};
    use crate::fl_extra_fx::mute2::Mute2Effect;
    use super::*;
    use lynx_core::song::mixer::EffectSlot;

    fn sine(hz: f64, rate: f64, n: usize, amplitude: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amplitude * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32)
            .collect()
    }

    fn default_params() -> EffectParams {
        EffectSlot::default().params
    }

    // visual164_tap_ring_and_pass_through
    #[test]
    fn tap_ring_and_pass_through() {
        let mut fx = make();
        fx.prepare(48000.0);
        assert!(tap_of(&*fx).is_some());
        assert!(tap_of(&Mute2Effect).is_none());
        let mut l: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let mut r: Vec<f32> = (0..100).map(|i| -(i as f32)).collect();
        let before = l.clone();
        let params = default_params();
        fx.process(&mut l, &mut r, 100, &params, 120.0);
        assert_eq!(l, before); // the sound is not touched
        let (mut ol, mut orr) = (vec![0.0f32; 150], vec![0.0f32; 150]);
        let tap = tap_of(&*fx).expect("visual effect has a tap");
        assert_eq!(tap.read(&mut ol, &mut orr, 50), 100);
        assert_eq!(ol[0], 50.0);
        assert_eq!(ol[49], 99.0);
        assert_eq!(orr[49], -99.0);
        // more than was written: zeros first
        tap.read(&mut ol, &mut orr, 150);
        assert_eq!(ol[0], 0.0);
        assert_eq!(ol[49], 0.0);
        assert_eq!(ol[50], 0.0);
        assert_eq!(ol[51], 1.0);
        assert_eq!(ol[149], 99.0);
        // the parameters the audio thread used
        assert_eq!(tap.param(wavecandy::MODE as i32), params[0]);
        drop(tap);
        // the scene lives in the state: an edit keeps the running effect (no rebuild, no click)
        assert!(fx.accept_state(&[1, 2, 3]));
        // wraps around the ring
        let mut big = vec![0.25f32; TAP_SIZE + 10];
        let mut bigr = big.clone();
        let n = big.len();
        fx.process(&mut big, &mut bigr, n, &params, 120.0);
        let tap = tap_of(&*fx).expect("visual effect has a tap");
        tap.read(&mut ol, &mut orr, 10);
        assert_eq!(ol[9], 0.25);
        assert_eq!(tap.written(), 100 + (TAP_SIZE + 10) as u64);
    }

    // visual164_capture_records_only_while_playing
    #[test]
    fn capture_records_only_while_playing() {
        let mut fx = make();
        fx.prepare(44100.0);
        let mut cap = Capture::default();
        cap.reserve(256);
        assert!(set_capture(&mut *fx, Some(&mut cap as *mut Capture)));
        let mut params = default_params();
        params[0] = 0.75;
        let mut l = vec![0.5f32; 64];
        let mut r = vec![-0.5f32; 64];
        fx.process(&mut l, &mut r, 64, &params, 120.0); // not playing (an export's warm-up)
        assert_eq!(cap.used, 0);
        fx.set_playing(true);
        fx.process(&mut l, &mut r, 64, &params, 120.0);
        fx.process(&mut l, &mut r, 64, &params, 120.0);
        assert_eq!(cap.used, 128);
        assert_eq!(cap.left[127], 0.5);
        assert_eq!(cap.right[0], -0.5);
        assert_eq!(cap.params_used, 2);
        assert_eq!(cap.params[1].at, 64);
        assert_eq!(cap.params[1].values[0], 0.75);
        // full: stops (never grows the vectors on the audio thread)
        for _ in 0..4 {
            fx.process(&mut l, &mut r, 64, &params, 120.0);
        }
        assert!(cap.overflow && cap.used == 256 && cap.left.len() == 256);
        assert!(set_capture(&mut *fx, None));
        let mut other = Mute2Effect;
        assert!(!set_capture(&mut other, Some(&mut cap as *mut Capture)));
    }

    // visual164_spectrum_and_trigger
    #[test]
    fn spectrum_and_trigger() {
        let x = sine(1000.0, 48000.0, 4096, 1.0);
        let (mut db, mut work) = (Vec::new(), Vec::<ComplexF32>::new());
        spectrum_db(&x, &mut db, &mut work);
        assert_eq!(db.len(), 2049);
        let peak = db.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap().0;
        assert!((peak as i32 - (1000.0f64 * 4096.0 / 48000.0).round() as i32).abs() <= 1);
        assert!(db[peak] > -1.6 && db[peak] < 0.3); // a full-scale sine ~ 0 dB
        assert!(db[20] < -60.0);
        // log bands: the loudest band holds 1 kHz
        let mut bands = [0.0f32; 32];
        log_bands(&db, 48000.0, 4096, 20.0, 20000.0, &mut bands, 0.0);
        let top = bands.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap().0;
        let lo = 20.0 * (1000f64).powf(top as f64 / 32.0);
        let hi = 20.0 * (1000f64).powf((top + 1) as f64 / 32.0);
        assert!(lo <= 1050.0 && hi >= 950.0);
        // tilt: +3 dB/oct around 1 kHz lifts the treble bands
        let mut tilted = [0.0f32; 32];
        log_bands(&db, 48000.0, 4096, 20.0, 20000.0, &mut tilted, 3.0);
        assert!(tilted[31] > bands[31] + 9.0 && tilted[0] < bands[0] - 9.0);
        // the scope's trigger: a rising zero crossing
        let y = sine(100.0, 48000.0, 4800, 1.0);
        let t = trigger_point(&y, 960);
        assert!(t <= 4800 - 960 && t > 4800 - 2 * 960);
        assert!(y[(t - 1) as usize] < 0.0 && y[t as usize] >= 0.0);
    }

    // visual164_meter_modes
    #[test]
    fn meter_modes() {
        let x = sine(997.0, 48000.0, 48000 * 3, 1.0);
        let run = |mode: MeterMode| {
            let mut m = Meter::default();
            m.prepare(48000.0);
            for at in (0..x.len()).step_by(512) {
                if at + 512 <= x.len() {
                    m.process(&x[at..at + 512], &x[at..at + 512], 512, mode, 1.0, 20.0);
                }
            }
            m
        };
        assert!(run(MeterMode::Peak).level_db(0).abs() < 0.05);
        assert!((run(MeterMode::Rms).level_db(0) + 3.01).abs() < 0.2);
        assert!((run(MeterMode::Vu).level_db(1) + 3.01).abs() < 0.3);
        assert!(run(MeterMode::Ppm).level_db(0) > -0.5);
        // BS.1770: a full-scale 997 Hz sine in both channels = 0 LUFS
        assert!(run(MeterMode::Lufs).loudness().abs() < 0.4);
        // silence afterwards: the peak bar falls at the decay speed, the marker holds first
        let mut m = Meter::default();
        m.prepare(48000.0);
        m.process(&x[..4800], &x[..4800], 4800, MeterMode::Peak, 1.0, 20.0);
        let quiet = vec![0.0f32; 24000];
        m.process(&quiet, &quiet, 24000, MeterMode::Peak, 1.0, 20.0); // 0.5 s
        assert!((m.level_db(0) + 10.0).abs() < 0.5 && m.peak_db(0) > -0.1);
        m.process(&quiet, &quiet, 24000, MeterMode::Peak, 1.0, 20.0);
        m.process(&quiet, &quiet, 24000, MeterMode::Peak, 1.0, 20.0); // hold (1 s) over: it falls too
        assert!(m.peak_db(0) < -5.0 && m.max_db() > -0.1);
    }

    // visual164_wave_candy_params_and_fl_state (without the Song-side factories)
    #[test]
    fn wave_candy_params_and_fl_state() {
        use wavecandy::*;
        assert_eq!(COUNT, 18);
        assert_eq!(visualizer::COUNT, 6);
        for mm in [
            Mode::Automatic,
            Mode::Oscilloscope,
            Mode::Spectrum,
            Mode::Spectrogram,
            Mode::PeakMeter,
            Mode::Vectorscope,
        ] {
            assert_eq!(mode_of(mode_value(mm)), mm);
        }
        assert_eq!(resolve(Mode::Automatic, 80, 400), Mode::PeakMeter);
        assert_eq!(resolve(Mode::Automatic, 900, 120), Mode::Oscilloscope);
        assert_eq!(resolve(Mode::Automatic, 600, 400), Mode::Spectrum);
        assert_eq!(resolve(Mode::Vectorscope, 80, 400), Mode::Vectorscope);
        assert_eq!(param_text(MODE, mode_value(Mode::Spectrogram)), "Spectrogram");
        assert_eq!(param_text(GAIN, 0.5), "+0.0 dB");
        assert_eq!(param_text(SPEC_RESOLUTION, 0.5), "4096 points");
        assert_eq!(param_text(METER_MODE, meter_mode_value(MeterMode::Lufs)), "LUFS");
        assert!((window_ms(0.0) - 2.0).abs() < 1e-6 && (window_ms(1.0) - 500.0).abs() < 1e-6);
        assert_eq!(fft_size(0.0), 1024);
        assert_eq!(fft_size(1.0), 16384);
        assert!(is_visual_kind(EffectKind::WaveCandy) && is_visual_kind(EffectKind::Visualizer));
        assert!(!is_visual_kind(EffectKind::Eq));

        // FL's state: [title] [font] [height < 0] [4 bytes] [mode]
        let fl_state = |title: &str, mode: i32| {
            let mut s = vec![0u8; 40];
            s.push(title.len() as u8);
            s.extend_from_slice(title.as_bytes());
            let font = "Trebuchet MS";
            s.push(font.len() as u8);
            s.extend_from_slice(font.as_bytes());
            s.extend_from_slice(&[0xf1, 0xff, 0xff, 0xff, 0x01, 0x02, 0x6e, 0x02]);
            s.extend_from_slice(&mode.to_le_bytes());
            s.resize(s.len() + 60, 0);
            s
        };
        for (fl_mode, mode) in [
            (0, Mode::Oscilloscope),
            (1, Mode::Spectrogram),
            (2, Mode::PeakMeter),
            (3, Mode::Vectorscope),
        ] {
            let mut slot = EffectSlot::default();
            assert!(from_fl(&fl_state("Wave Candy", fl_mode), &mut slot));
            assert_eq!(mode_of(slot.params[0]), mode);
        }
        let mut slot = EffectSlot::default();
        assert!(!from_fl(&vec![0u8; 200], &mut slot));
    }
}
