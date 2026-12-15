//! Port of the Tap/Capture, analysis and Wave Candy parts of
//! `src/core/VisualFx.{h,cpp}`: the lock-free tap ring, the video-export capture,
//! the FFT/spectrum/log-bands/trigger analysis, the level meters (peak/PPM/RMS/VU/LUFS),
//! Wave Candy's parameter laws and FL state reading, and the Visualizer's parameter
//! texts. Neither visual plugin changes the sound. The scene (`scene` namespace: layer
//! types and shader effects, the text state format, the built-in presets and the
//! ZGameEditor state import), `Frame`, `FrameAnalyzer` and `ParticleField` are ported too.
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

// ================================================================================================ Scenes

pub mod scene {
    use std::collections::BTreeMap;

    const HEADER: &str = "LYNX visualizer 1";
    const BAND_IDS: [&str; 5] = ["level", "bass", "mid", "high", "beat"];
    const TYPE_IDS: [&str; 14] = [
        "background", "bars", "circle", "waveform", "particles", "rings", "image", "text", "flash", "canvas",
        "terrain", "object3d", "feedback", "postprocess",
    ];
    const BLEND_IDS: [&str; 8] = ["normal", "add", "screen", "multiply", "overlay", "difference", "lighten", "darken"];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum LayerType {
        Background = 0,
        Bars = 1,
        Circle = 2,
        Waveform = 3,
        Particles = 4,
        Rings = 5,
        Image = 6,
        Text = 7,
        Flash = 8,
        Canvas = 9,
        Terrain = 10,
        Object3d = 11,
        Feedback = 12,
        Postprocess = 13,
    }
    pub const LAYER_TYPE_COUNT: i32 = 14;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Blend {
        Normal = 0,
        Add = 1,
        Screen = 2,
        Multiply = 3,
        Overlay = 4,
        Difference = 5,
        Lighten = 6,
        Darken = 7,
    }
    pub const BLEND_COUNT: i32 = 8;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Band {
        Level = 0,
        Bass = 1,
        Mid = 2,
        High = 3,
        Beat = 4,
    }
    pub const BAND_COUNT: i32 = 5;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Layer {
        pub typ: LayerType,
        pub enabled: bool,
        pub colour_a: u32,
        pub colour_b: u32,
        pub opacity: f32,
        pub x: f32,
        pub y: f32,
        pub size: f32,
        pub react: f32,
        pub band: Band,
        pub speed: f32,
        pub amount: f32,
        pub count: i32,
        pub mirror: bool,
        pub additive: bool,
        pub text: String,
        pub path: String,
        pub effect: i32,
        pub blend: Blend,
    }
    impl Default for Layer {
        fn default() -> Self {
            Self {
                typ: LayerType::Bars,
                enabled: true,
                colour_a: 0xffff3048,
                colour_b: 0xff6a2cff,
                opacity: 1.0,
                x: 0.5,
                y: 0.5,
                size: 0.5,
                react: 0.5,
                band: Band::Bass,
                speed: 0.3,
                amount: 0.5,
                count: 48,
                mirror: false,
                additive: false,
                text: String::new(),
                path: String::new(),
                effect: 0,
                blend: Blend::Normal,
            }
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Scene {
        pub name: String,
        pub layers: Vec<Layer>,
        pub width: i32,
        pub height: i32,
        pub fps: i32,
    }
    impl Default for Scene {
        fn default() -> Self {
            Self { name: String::new(), layers: Vec::new(), width: 1920, height: 1080, fps: 30 }
        }
    }

    struct EffectDef {
        id: &'static str,
        name: &'static str,
        hint: &'static str,
    }
    const CANVAS_FX: &[EffectDef] = &[
        EffectDef { id: "plasma", name: "Plasma", hint: "Size: scale, Amount: colour bands, Count: layers of waves" },
        EffectDef { id: "tunnel", name: "Tunnel", hint: "Size: ring spacing, Amount: twist, Speed: flight speed" },
        EffectDef { id: "cells", name: "Cells", hint: "Size: cell size, Amount: border glow, Count: detail" },
        EffectDef { id: "kaleido", name: "Kaleidoscope", hint: "Size: zoom, Amount: folds, Count: iterations" },
        EffectDef { id: "clouds", name: "Clouds", hint: "Size: scale, Amount: density, Speed: drift" },
        EffectDef { id: "warp", name: "Warp stars", hint: "Size: star size, Amount: streaks, Count: density" },
        EffectDef { id: "electric", name: "Electric", hint: "Size: thickness, Amount: jitter, Count: bolts" },
        EffectDef { id: "rays", name: "Sun rays", hint: "Size: sun size, Amount: ray strength, Count: rays" },
    ];
    const TERRAIN_FX: &[EffectDef] = &[
        EffectDef { id: "mountains", name: "Spectrum mountains", hint: "The spectrum's history as a wire landscape. Size: height, Amount: line glow, Count: rows" },
        EffectDef { id: "hills", name: "Shaded hills", hint: "A lit landscape shaped by the spectrum. Size: height, Amount: fog, Speed: flight speed" },
        EffectDef { id: "road", name: "Retro road", hint: "A neon grid and a sun. Size: sun size, Amount: grid glow, Speed: flight speed" },
    ];
    const OBJECT_FX: &[EffectDef] = &[
        EffectDef { id: "blob", name: "Reactive sphere", hint: "A sphere the bass deforms. Size: radius, Amount: deformation, Speed: spin" },
        EffectDef { id: "torus", name: "Torus", hint: "Size: radius, Amount: thickness, Speed: spin" },
        EffectDef { id: "cubes", name: "Cube grid", hint: "Columns that follow the spectrum. Size: height, Amount: spacing, Count: columns" },
        EffectDef { id: "rings", name: "Ring tunnel", hint: "Rings flying past. Size: radius, Amount: thickness, Speed: flight speed" },
    ];
    const FEEDBACK_FX: &[EffectDef] = &[
        EffectDef { id: "zoom", name: "Zoom trails", hint: "Size: zoom per frame, Amount: how long trails last" },
        EffectDef { id: "spin", name: "Spin tunnel", hint: "Size: zoom per frame, Speed: rotation, Amount: trail length" },
        EffectDef { id: "kaleido", name: "Kaleido feedback", hint: "Size: zoom, Amount: trail length, Count: mirror folds" },
        EffectDef { id: "warp", name: "Warp", hint: "Size: warp scale, Amount: trail length, Speed: flow" },
        EffectDef { id: "echo", name: "Echo", hint: "Amount: how long the picture stays" },
        EffectDef { id: "drift", name: "Smoke drift", hint: "Speed: rise, Amount: trail length, Size: spread" },
    ];
    const POST_FX: &[EffectDef] = &[
        EffectDef { id: "bloom", name: "Bloom", hint: "Glow around bright parts. Amount: strength, Size: radius, Count: threshold" },
        EffectDef { id: "blur", name: "Blur", hint: "Size: radius, React: the band blurs it more" },
        EffectDef { id: "rgbshift", name: "RGB shift", hint: "Amount: colour split, React: the band pushes it" },
        EffectDef { id: "pixelate", name: "Pixelate", hint: "Size: pixel size" },
        EffectDef { id: "dots", name: "Dot matrix", hint: "Size: dot size, Amount: dot sharpness" },
        EffectDef { id: "scanlines", name: "Scan lines", hint: "Size: line spacing, Amount: darkness, Speed: roll" },
        EffectDef { id: "vignette", name: "Vignette", hint: "Size: radius, Amount: darkness" },
        EffectDef { id: "color", name: "Colour correction", hint: "Size: saturation, Amount: contrast, Speed: hue drift, colour A: tint" },
        EffectDef { id: "kaleido", name: "Kaleidoscope", hint: "Count: folds, Speed: rotation" },
        EffectDef { id: "mirror", name: "Mirror", hint: "Count: 1 left-right, 2 top-bottom, 3 both" },
        EffectDef { id: "edges", name: "Edge detect", hint: "Amount: edge strength, colour A: edge colour" },
        EffectDef { id: "shake", name: "Shake", hint: "Amount: how far the beat shakes the picture" },
        EffectDef { id: "glitch", name: "Glitch", hint: "Amount: how often slices jump, React: the band triggers it" },
        EffectDef { id: "grain", name: "Film grain", hint: "Amount: grain strength" },
        EffectDef { id: "invert", name: "Invert on beat", hint: "React: how much the band inverts the colours" },
    ];

    fn effects_of(t: LayerType) -> &'static [EffectDef] {
        match t {
            LayerType::Canvas => CANVAS_FX,
            LayerType::Terrain => TERRAIN_FX,
            LayerType::Object3d => OBJECT_FX,
            LayerType::Feedback => FEEDBACK_FX,
            LayerType::Postprocess => POST_FX,
            _ => &[],
        }
    }

    pub fn type_id(t: LayerType) -> &'static str {
        TYPE_IDS[t as usize]
    }
    pub fn is_shader_type(t: LayerType) -> bool {
        (t as i32) >= LayerType::Canvas as i32
    }
    pub fn reads_below(t: LayerType) -> bool {
        t == LayerType::Feedback || t == LayerType::Postprocess
    }
    pub fn effect_count(t: LayerType) -> i32 {
        effects_of(t).len() as i32
    }
    pub fn effect_id(t: LayerType, effect: i32) -> &'static str {
        let e = effects_of(t);
        if e.is_empty() { "" } else { e[effect.clamp(0, e.len() as i32 - 1) as usize].id }
    }
    pub fn effect_name(t: LayerType, effect: i32) -> &'static str {
        let e = effects_of(t);
        if e.is_empty() { "" } else { e[effect.clamp(0, e.len() as i32 - 1) as usize].name }
    }
    pub fn effect_hint(t: LayerType, effect: i32) -> &'static str {
        let e = effects_of(t);
        if e.is_empty() { "" } else { e[effect.clamp(0, e.len() as i32 - 1) as usize].hint }
    }
    pub fn effect_index(t: LayerType, id: &str) -> i32 {
        for (i, e) in effects_of(t).iter().enumerate() {
            if id == e.id {
                return i as i32;
            }
        }
        -1
    }
    pub fn blend_id(b: Blend) -> &'static str {
        BLEND_IDS[b as usize]
    }
    pub fn blend_name(b: Blend) -> &'static str {
        match b {
            Blend::Normal => "Normal",
            Blend::Add => "Add",
            Blend::Screen => "Screen",
            Blend::Multiply => "Multiply",
            Blend::Overlay => "Overlay",
            Blend::Difference => "Difference",
            Blend::Lighten => "Lighten",
            Blend::Darken => "Darken",
        }
    }
    pub fn type_name(t: LayerType) -> &'static str {
        match t {
            LayerType::Background => "Background",
            LayerType::Bars => "Spectrum bars",
            LayerType::Circle => "Circle spectrum",
            LayerType::Waveform => "Waveform",
            LayerType::Particles => "Particles",
            LayerType::Rings => "Beat rings",
            LayerType::Image => "Image",
            LayerType::Text => "Text",
            LayerType::Flash => "Beat flash",
            LayerType::Canvas => "Canvas (GPU)",
            LayerType::Terrain => "Terrain 3D (GPU)",
            LayerType::Object3d => "3D object (GPU)",
            LayerType::Feedback => "Feedback (GPU)",
            LayerType::Postprocess => "Post-process (GPU)",
        }
    }
    pub fn band_name(b: Band) -> &'static str {
        match b {
            Band::Level => "Level",
            Band::Bass => "Bass",
            Band::Mid => "Mids",
            Band::High => "Highs",
            Band::Beat => "Beat",
        }
    }

    fn escape(t: &str) -> String {
        let mut o = String::new();
        for c in t.chars() {
            match c {
                '\n' => o.push_str("\\n"),
                '\\' => o.push_str("\\\\"),
                '\r' => {}
                _ => o.push(c),
            }
        }
        o
    }
    fn unescape(t: &str) -> String {
        let mut o = String::new();
        let mut chars = t.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some(n) => o.push(if n == 'n' { '\n' } else { n }),
                    None => o.push('\\'),
                }
            } else {
                o.push(c);
            }
        }
        o
    }

    /// C++ `std::ostream` default float formatting (6 significant digits, `%g`-style).
    fn fmt_g(v: f32) -> String {
        if v == 0.0 {
            return if v.is_sign_negative() { "-0".to_string() } else { "0".to_string() };
        }
        if !v.is_finite() {
            return if v.is_nan() { "nan".to_string() } else if v > 0.0 { "inf".to_string() } else { "-inf".to_string() };
        }
        let sci = format!("{:.5e}", v); // d.ddddde±XX, 6 significant digits
        let exp: i32 = sci[sci.find('e').unwrap() + 1..].parse().unwrap_or(0);
        if exp < -4 || exp >= 6 {
            let mant = sci[..sci.find('e').unwrap()].trim_end_matches('0').trim_end_matches('.').to_string();
            let sign = if exp < 0 { "-" } else { "+" };
            format!("{}e{}{:02}", mant, sign, exp.abs())
        } else {
            let fixed = format!("{:.*}", (5 - exp) as usize, v);
            fixed.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    }

    /// Longest-prefix `strtof`/`strtod` value (0 when nothing parses).
    fn c_float_prefix(s: &str) -> f32 {
        let s = s.trim_start();
        let lower = s.to_ascii_lowercase();
        let body = lower.strip_prefix(['+', '-']).unwrap_or(&lower);
        let neg = lower.starts_with('-');
        if body.starts_with("infinity") || body.starts_with("inf") {
            return if neg { f32::NEG_INFINITY } else { f32::INFINITY };
        }
        if body.starts_with("nan") {
            return f32::NAN;
        }
        let b = s.as_bytes();
        let mut i = 0;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let mut digits = false;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits = true;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
                digits = true;
            }
        }
        if !digits {
            return 0.0;
        }
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let mut j = i + 1;
            if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                j += 1;
            }
            let start = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > start {
                i = j;
            }
        }
        s[..i].parse::<f32>().unwrap_or(0.0)
    }
    fn c_int_prefix(s: &str) -> i32 {
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let neg = i < b.len() && b[i] == b'-';
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let mut v: i64 = 0;
        let mut any = false;
        while i < b.len() && b[i].is_ascii_digit() {
            any = true;
            v = v.saturating_mul(10).saturating_add((b[i] - b'0') as i64);
            i += 1;
        }
        if !any {
            return 0;
        }
        let v = if neg { -v } else { v };
        v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
    }
    fn scan_int_at(s: &str, mut i: usize) -> Option<(i32, usize)> {
        let b = s.as_bytes();
        let start = i;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let digits_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == digits_start {
            return None;
        }
        Some((c_int_prefix(&s[start..i]), i))
    }
    fn hex_prefix(s: &str) -> u32 {
        let s = s.trim_start();
        let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
        let mut v: u64 = 0;
        let mut any = false;
        for c in s.chars() {
            match c.to_digit(16) {
                Some(d) => {
                    any = true;
                    v = v.saturating_mul(16).saturating_add(d as u64);
                }
                None => break,
            }
        }
        if any { v as u32 } else { 0 }
    }

    pub fn write_scene(s: &Scene) -> String {
        let mut o = String::new();
        o.push_str(HEADER);
        o.push('\n');
        o.push_str(&format!("name={}\n", escape(&s.name)));
        o.push_str(&format!("size={}x{}\n", s.width, s.height));
        o.push_str(&format!("fps={}\n", s.fps));
        for l in &s.layers {
            o.push_str(&format!("layer={}\n", type_id(l.typ)));
            o.push_str(&format!("enabled={}\n", if l.enabled { 1 } else { 0 }));
            o.push_str(&format!("colourA={:08x}\n", l.colour_a));
            o.push_str(&format!("colourB={:08x}\n", l.colour_b));
            o.push_str(&format!(
                "opacity={}\nx={}\ny={}\nsize={}\nreact={}\n",
                fmt_g(l.opacity),
                fmt_g(l.x),
                fmt_g(l.y),
                fmt_g(l.size),
                fmt_g(l.react)
            ));
            o.push_str(&format!(
                "band={}\nspeed={}\namount={}\ncount={}\n",
                BAND_IDS[l.band as usize],
                fmt_g(l.speed),
                fmt_g(l.amount),
                l.count
            ));
            o.push_str(&format!("mirror={}\nadditive={}\n", if l.mirror { 1 } else { 0 }, if l.additive { 1 } else { 0 }));
            if !l.text.is_empty() {
                o.push_str(&format!("text={}\n", escape(&l.text)));
            }
            if !l.path.is_empty() {
                o.push_str(&format!("path={}\n", escape(&l.path)));
            }
            if is_shader_type(l.typ) {
                o.push_str(&format!("effect={}\n", effect_id(l.typ, l.effect)));
            }
            if l.blend != Blend::Normal {
                o.push_str(&format!("blend={}\n", blend_id(l.blend)));
            }
        }
        o
    }

    pub fn parse(text: &str) -> Option<Scene> {
        let mut lines = text.lines();
        let mut line = lines.next()?.to_string();
        if line.ends_with('\r') {
            line.pop();
        }
        if !line.starts_with("LYNX visualizer") {
            return None;
        }
        let mut s = Scene::default();
        let mut cur: Option<usize> = None;
        let num = |v: &str, lo: f32, hi: f32| {
            let f = c_float_prefix(v);
            (if f.is_finite() { f } else { 0.0 }).clamp(lo, hi)
        };
        for raw in lines {
            let mut line = raw.to_string();
            if line.ends_with('\r') {
                line.pop();
            }
            let eq = match line.find('=') {
                Some(v) => v,
                None => continue,
            };
            let (key, value) = (&line[..eq], &line[eq + 1..]);
            if key == "layer" {
                let mut layer = Layer::default();
                for t in 0..LAYER_TYPE_COUNT {
                    if value == TYPE_IDS[t as usize] {
                        layer.typ = match t {
                            0 => LayerType::Background,
                            1 => LayerType::Bars,
                            2 => LayerType::Circle,
                            3 => LayerType::Waveform,
                            4 => LayerType::Particles,
                            5 => LayerType::Rings,
                            6 => LayerType::Image,
                            7 => LayerType::Text,
                            8 => LayerType::Flash,
                            9 => LayerType::Canvas,
                            10 => LayerType::Terrain,
                            11 => LayerType::Object3d,
                            12 => LayerType::Feedback,
                            _ => LayerType::Postprocess,
                        };
                    }
                }
                s.layers.push(layer);
                cur = Some(s.layers.len() - 1);
                continue;
            }
            let idx = match cur {
                None => {
                    if key == "name" {
                        s.name = unescape(value);
                    } else if key == "size" {
                        if let Some((w, p)) = scan_int_at(value, 0) {
                            if value[p..].starts_with('x') {
                                if let Some((h, _)) = scan_int_at(value, p + 1) {
                                    if (16..=7680).contains(&w) && (16..=4320).contains(&h) {
                                        s.width = w & !1;
                                        s.height = h & !1;
                                    }
                                }
                            }
                        }
                    } else if key == "fps" {
                        s.fps = c_int_prefix(value).clamp(1, 120);
                    }
                    continue;
                }
                Some(v) => v,
            };
            let l = &mut s.layers[idx];
            match key {
                "enabled" => l.enabled = value != "0",
                "colourA" => l.colour_a = hex_prefix(value),
                "colourB" => l.colour_b = hex_prefix(value),
                "opacity" => l.opacity = num(value, 0.0, 1.0),
                "x" => l.x = num(value, -1.0, 2.0),
                "y" => l.y = num(value, -1.0, 2.0),
                "size" => l.size = num(value, 0.0, 1.0),
                "react" => l.react = num(value, 0.0, 1.0),
                "speed" => l.speed = num(value, 0.0, 1.0),
                "amount" => l.amount = num(value, 0.0, 1.0),
                "count" => l.count = c_int_prefix(value).clamp(1, 512),
                "mirror" => l.mirror = value != "0",
                "additive" => l.additive = value != "0",
                "band" => {
                    for b in 0..BAND_COUNT {
                        if value == BAND_IDS[b as usize] {
                            l.band = match b {
                                0 => Band::Level,
                                1 => Band::Bass,
                                2 => Band::Mid,
                                3 => Band::High,
                                _ => Band::Beat,
                            };
                        }
                    }
                }
                "text" => l.text = unescape(value),
                "path" => l.path = unescape(value),
                "effect" => l.effect = effect_index(l.typ, value).max(0),
                "blend" => {
                    for b in 0..BLEND_COUNT {
                        if value == BLEND_IDS[b as usize] {
                            l.blend = match b {
                                0 => Blend::Normal,
                                1 => Blend::Add,
                                2 => Blend::Screen,
                                3 => Blend::Multiply,
                                4 => Blend::Overlay,
                                5 => Blend::Difference,
                                6 => Blend::Lighten,
                                _ => Blend::Darken,
                            };
                        }
                    }
                }
                _ => {}
            }
        }
        Some(s)
    }

    pub fn to_state(s: &Scene) -> Vec<u8> {
        write_scene(s).into_bytes()
    }
    pub fn from_state(state: &[u8]) -> Option<Scene> {
        parse(&String::from_utf8_lossy(state))
    }

    fn hsv_argb(h: f32, sat: f32, v: f32, alpha: f32) -> u32 {
        let h = h - h.floor();
        let sat = sat.clamp(0.0, 1.0);
        let v = v.clamp(0.0, 1.0);
        let i = ((h * 6.0) as i32) % 6;
        let f = h * 6.0 - (h * 6.0).floor();
        let pp = v * (1.0 - sat);
        let q = v * (1.0 - f * sat);
        let t = v * (1.0 - (1.0 - f) * sat);
        let (r, g, b) = match i {
            0 => (v, t, pp),
            1 => (q, v, pp),
            2 => (pp, v, t),
            3 => (pp, q, v),
            4 => (t, pp, v),
            _ => (v, pp, q),
        };
        let byte = |x: f32| -> u32 { (x.clamp(0.0, 1.0) * 255.0).round() as u32 };
        (byte(alpha) << 24) | (byte(r) << 16) | (byte(g) << 8) | byte(b)
    }

    fn make_layer(typ: LayerType, a: u32, b: u32, x: f32, y: f32, size: f32, band: Band, react: f32) -> Layer {
        let mut l = Layer::default();
        l.typ = typ;
        l.colour_a = a;
        l.colour_b = b;
        l.x = x;
        l.y = y;
        l.size = size;
        l.band = band;
        l.react = react;
        l
    }

    pub fn shader_layer(typ: LayerType, effect: i32) -> Layer {
        let mut l = Layer::default();
        l.typ = typ;
        l.effect = effect.clamp(0, (effect_count(typ) - 1).max(0));
        l.band = Band::Bass;
        l.react = 0.5;
        l.size = 0.5;
        l.amount = 0.5;
        l.speed = 0.3;
        l.count = 48;
        let id = effect_id(typ, l.effect).to_string();
        macro_rules! colours {
            ($a:expr, $b:expr) => {{
                l.colour_a = $a;
                l.colour_b = $b;
            }};
        }
        match typ {
            LayerType::Canvas => {
                match id.as_str() {
                    "plasma" => colours!(0xff2a0a6a, 0xffff3070),
                    "tunnel" => { colours!(0xff101030, 0xffff3048); l.speed = 0.4; l.amount = 0.3; }
                    "cells" => colours!(0xff0a1830, 0xff40c0ff),
                    "kaleido" => { colours!(0xffff3048, 0xff3060ff); l.amount = 0.4; }
                    "clouds" => { colours!(0xff20307a, 0xffc060ff); l.speed = 0.2; }
                    "warp" => { colours!(0xffffffff, 0xff6aa8ff); l.blend = Blend::Add; l.size = 0.3; l.speed = 0.5; }
                    "electric" => { colours!(0xffffffff, 0xff40a0ff); l.blend = Blend::Add; l.size = 0.3; l.count = 36; l.band = Band::Beat; }
                    "rays" => { colours!(0xffffb030, 0xffff3048); l.blend = Blend::Add; l.size = 0.3; }
                    _ => {}
                }
            }
            LayerType::Terrain => {
                match id.as_str() {
                    "mountains" => { colours!(0xffff3048, 0xff6a2cff); l.count = 40; l.amount = 0.4; l.react = 0.6; }
                    "hills" => { colours!(0xff406080, 0xffd08060); l.size = 0.4; l.amount = 0.3; }
                    _ => { colours!(0xffff2d95, 0xff6a2cff); l.size = 0.35; l.amount = 0.4; l.speed = 0.4; }
                }
            }
            LayerType::Object3d => {
                match id.as_str() {
                    "blob" => { colours!(0xff3060ff, 0xffff3048); l.size = 0.4; }
                    "torus" => { colours!(0xffff3048, 0xffffb000); l.size = 0.35; l.amount = 0.3; }
                    "cubes" => { colours!(0xff20c0ff, 0xffff3048); l.amount = 0.3; l.react = 0.6; l.speed = 0.2; }
                    _ => { colours!(0xffff3048, 0xff40c0ff); l.size = 0.3; l.amount = 0.2; l.band = Band::Level; }
                }
            }
            LayerType::Feedback => {
                colours!(0xffffffff, 0xffffffff);
                l.size = 0.3;
                l.amount = 0.6;
                if id == "spin" { l.speed = 0.6; }
                if id == "kaleido" { l.count = 24; }
            }
            LayerType::Postprocess => {
                colours!(0xffffffff, 0xffffffff);
                match id.as_str() {
                    "bloom" => { l.amount = 0.35; l.count = 128; }
                    "blur" => { l.size = 0.3; l.react = 0.0; }
                    "rgbshift" => { l.amount = 0.2; l.react = 0.6; l.band = Band::Beat; }
                    "pixelate" => l.size = 0.2,
                    "dots" => { l.size = 0.3; l.amount = 0.6; }
                    "scanlines" => { l.size = 0.3; l.amount = 0.4; }
                    "vignette" => l.amount = 0.7,
                    "color" => { l.amount = 0.33; l.speed = 0.0; }
                    "mirror" => l.count = 1,
                    "shake" | "glitch" | "invert" => { l.band = Band::Beat; l.react = 0.7; l.amount = if id == "glitch" { 0.3 } else { 0.5 }; }
                    "grain" => l.amount = 0.3,
                    _ => {}
                }
            }
            _ => {}
        }
        l
    }

    /// Alias matching the C++ `scene::write` name.
    pub fn write(s: &Scene) -> String {
        write_scene(s)
    }

    pub fn presets() -> Vec<Scene> {
        let mut out: Vec<Scene> = Vec::new();
        {
            let mut s = Scene::default();
            s.name = "Neon bars".to_string();
            s.layers.push(make_layer(LayerType::Background, 0xff0d0716, 0xff2a0a26, 0.5, 0.5, 0.5, Band::Bass, 0.25));
            let mut bars = make_layer(LayerType::Bars, 0xffff2d55, 0xff7a3cff, 0.5, 0.82, 0.55, Band::Level, 0.8);
            bars.count = 64;
            bars.mirror = true;
            bars.amount = 0.3;
            s.layers.push(bars);
            let mut wave = make_layer(LayerType::Waveform, 0xccffffff, 0x00ffffff, 0.5, 0.4, 0.22, Band::Level, 0.5);
            wave.amount = 0.25;
            wave.additive = true;
            s.layers.push(wave);
            let mut flash = make_layer(LayerType::Flash, 0xffff2d55, 0xffff2d55, 0.5, 0.5, 0.5, Band::Beat, 0.35);
            flash.opacity = 0.35;
            s.layers.push(flash);
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Pulse circle".to_string();
            s.layers.push(make_layer(LayerType::Background, 0xff07070c, 0xff141428, 0.5, 0.5, 0.5, Band::Bass, 0.2));
            let mut rings = make_layer(LayerType::Rings, 0xffff3048, 0x00ff3048, 0.5, 0.5, 0.6, Band::Beat, 0.8);
            rings.count = 6;
            rings.additive = true;
            s.layers.push(rings);
            let mut circle = make_layer(LayerType::Circle, 0xffff3048, 0xffffb000, 0.5, 0.5, 0.32, Band::Level, 0.8);
            circle.count = 96;
            circle.speed = 0.15;
            circle.additive = true;
            s.layers.push(circle);
            let mut parts = make_layer(LayerType::Particles, 0xffffd0d8, 0x00ff3048, 0.5, 0.5, 0.25, Band::Bass, 0.7);
            parts.count = 160;
            parts.additive = true;
            s.layers.push(parts);
            let mut text = make_layer(LayerType::Text, 0xffffffff, 0xffff3048, 0.5, 0.5, 0.35, Band::Beat, 0.4);
            text.text = "LYNX SHARE".to_string();
            text.amount = 0.6;
            s.layers.push(text);
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Starfield".to_string();
            s.layers.push(make_layer(LayerType::Background, 0xff000000, 0xff05081a, 0.5, 0.5, 0.5, Band::Bass, 0.0));
            let mut stars = make_layer(LayerType::Particles, 0xffffffff, 0xff6aa8ff, 0.5, 0.5, 0.12, Band::Level, 0.9);
            stars.count = 320;
            stars.speed = 0.6;
            stars.amount = 0.8;
            stars.additive = true;
            s.layers.push(stars);
            let mut wave = make_layer(LayerType::Waveform, 0xff6aa8ff, 0xffffffff, 0.5, 0.5, 0.3, Band::Level, 0.6);
            wave.amount = 0.4;
            wave.mirror = true;
            wave.additive = true;
            s.layers.push(wave);
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Title card".to_string();
            s.layers.push(make_layer(LayerType::Background, 0xff1a0810, 0xff05050a, 0.5, 0.5, 0.5, Band::Bass, 0.3));
            let image = make_layer(LayerType::Image, 0xffffffff, 0xffffffff, 0.5, 0.42, 0.4, Band::Beat, 0.25);
            s.layers.push(image);
            let mut title = make_layer(LayerType::Text, 0xffffffff, 0xffff3048, 0.5, 0.72, 0.16, Band::Beat, 0.25);
            title.text = "Artist - Song title".to_string();
            title.amount = 0.5;
            s.layers.push(title);
            let mut bars = make_layer(LayerType::Bars, 0xffffffff, 0xffff3048, 0.5, 0.97, 0.18, Band::Level, 0.7);
            bars.count = 96;
            bars.amount = 0.45;
            s.layers.push(bars);
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Scope".to_string();
            s.layers.push(make_layer(LayerType::Background, 0xff020a06, 0xff06140c, 0.5, 0.5, 0.5, Band::Bass, 0.0));
            let mut wave = make_layer(LayerType::Waveform, 0xff40ff90, 0xff40ff90, 0.5, 0.5, 0.7, Band::Level, 0.0);
            wave.amount = 0.35;
            wave.additive = true;
            s.layers.push(wave);
            out.push(s);
        }
        let fx = |t: LayerType, id: &str| shader_layer(t, effect_index(t, id).max(0));
        let black = || make_layer(LayerType::Background, 0xff000000, 0xff000000, 0.5, 0.5, 0.5, Band::Bass, 0.0);
        {
            let mut s = Scene::default();
            s.name = "Retro road".to_string();
            s.layers.push(black());
            s.layers.push(fx(LayerType::Terrain, "road"));
            let mut title = make_layer(LayerType::Text, 0xffffffff, 0xffff2d95, 0.5, 0.87, 0.11, Band::Beat, 0.3);
            title.text = "LYNX SHARE".to_string();
            title.amount = 0.7;
            s.layers.push(title);
            s.layers.push(fx(LayerType::Postprocess, "bloom"));
            let mut lines = fx(LayerType::Postprocess, "scanlines");
            lines.amount = 0.25;
            s.layers.push(lines);
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Spectrum mountains".to_string();
            s.layers.push(black());
            s.layers.push(fx(LayerType::Terrain, "mountains"));
            s.layers.push(fx(LayerType::Postprocess, "bloom"));
            s.layers.push(fx(LayerType::Postprocess, "vignette"));
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Reactive sphere".to_string();
            s.layers.push(black());
            let mut clouds = fx(LayerType::Canvas, "clouds");
            clouds.colour_a = 0xff0a0c30;
            clouds.colour_b = 0xff3a1060;
            clouds.opacity = 0.8;
            s.layers.push(clouds);
            let mut rings = make_layer(LayerType::Rings, 0xffff3048, 0x00ff3048, 0.5, 0.5, 0.7, Band::Beat, 0.8);
            rings.count = 6;
            rings.additive = true;
            s.layers.push(rings);
            s.layers.push(fx(LayerType::Object3d, "blob"));
            s.layers.push(fx(LayerType::Postprocess, "bloom"));
            s.layers.push(fx(LayerType::Postprocess, "vignette"));
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Kaleido feedback".to_string();
            s.layers.push(black());
            let mut bars = make_layer(LayerType::Bars, 0xffff2d55, 0xff7a3cff, 0.5, 0.75, 0.45, Band::Level, 0.8);
            bars.count = 48;
            bars.mirror = true;
            s.layers.push(bars);
            s.layers.push(fx(LayerType::Feedback, "kaleido"));
            s.layers.push(fx(LayerType::Postprocess, "rgbshift"));
            s.layers.push(fx(LayerType::Postprocess, "bloom"));
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Plasma tunnel".to_string();
            s.layers.push(black());
            s.layers.push(fx(LayerType::Canvas, "tunnel"));
            let mut circle = make_layer(LayerType::Circle, 0xffffffff, 0xffff3048, 0.5, 0.5, 0.22, Band::Level, 0.8);
            circle.count = 120;
            circle.additive = true;
            s.layers.push(circle);
            s.layers.push(fx(LayerType::Feedback, "zoom"));
            s.layers.push(fx(LayerType::Postprocess, "bloom"));
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Cube city".to_string();
            let mut sky = fx(LayerType::Canvas, "clouds");
            sky.colour_a = 0xff050818;
            sky.colour_b = 0xff1a2a50;
            s.layers.push(black());
            s.layers.push(sky);
            s.layers.push(fx(LayerType::Object3d, "cubes"));
            s.layers.push(fx(LayerType::Postprocess, "bloom"));
            s.layers.push(fx(LayerType::Postprocess, "vignette"));
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Electric storm".to_string();
            s.layers.push(make_layer(LayerType::Background, 0xff02030a, 0xff0a0820, 0.5, 0.5, 0.5, Band::Bass, 0.2));
            s.layers.push(fx(LayerType::Canvas, "electric"));
            s.layers.push(fx(LayerType::Feedback, "drift"));
            let mut flash = make_layer(LayerType::Flash, 0xff80c0ff, 0xff80c0ff, 0.5, 0.5, 0.5, Band::Beat, 0.3);
            flash.opacity = 0.3;
            s.layers.push(flash);
            s.layers.push(fx(LayerType::Postprocess, "bloom"));
            out.push(s);
        }
        {
            let mut s = Scene::default();
            s.name = "Neon CRT".to_string();
            s.layers.push(make_layer(LayerType::Background, 0xff0d0716, 0xff2a0a26, 0.5, 0.5, 0.5, Band::Bass, 0.25));
            let mut bars = make_layer(LayerType::Bars, 0xffff2d55, 0xff7a3cff, 0.5, 0.85, 0.5, Band::Level, 0.8);
            bars.count = 64;
            s.layers.push(bars);
            let mut wave = make_layer(LayerType::Waveform, 0xccffffff, 0x00ffffff, 0.5, 0.4, 0.22, Band::Level, 0.5);
            wave.amount = 0.25;
            s.layers.push(wave);
            s.layers.push(fx(LayerType::Postprocess, "rgbshift"));
            s.layers.push(fx(LayerType::Postprocess, "scanlines"));
            s.layers.push(fx(LayerType::Postprocess, "vignette"));
            s.layers.push(fx(LayerType::Postprocess, "grain"));
            out.push(s);
        }
        out
    }

    pub fn default_scene() -> Scene {
        presets().into_iter().next().unwrap_or_default()
    }

    fn ini_list(v: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut quoted = false;
        let chars: Vec<char> = v.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '"' {
                if quoted && i + 1 < chars.len() && chars[i + 1] == '"' {
                    cur.push('"');
                    i += 1;
                } else {
                    quoted = !quoted;
                }
            } else if c == ',' && !quoted {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.push(c);
            }
            i += 1;
        }
        if !cur.is_empty() || !out.is_empty() {
            out.push(cur);
        }
        out
    }

    pub fn from_zge(state: &[u8], unmapped: Option<&mut Vec<String>>) -> Option<Scene> {
        let start = state.windows(9).position(|w| w == b"[General]")?;
        let all = &state[start..];
        let mut ini: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut section = String::new();
        for raw_line in all.split(|&b| b == b'\n') {
            let mut end = raw_line.len();
            while end > 0 && (raw_line[end - 1] == b'\r' || raw_line[end - 1] == 0) {
                end -= 1;
            }
            let line = String::from_utf8_lossy(&raw_line[..end]).into_owned();
            if line.len() > 2 && line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].to_string();
                continue;
            }
            if let Some(eq) = line.find('=') {
                if !section.is_empty() {
                    ini.entry(section.clone())
                        .or_default()
                        .insert(line[..eq].to_string(), line[eq + 1..].to_string());
                }
            }
        }
        let get = |sec: &str, key: &str| -> String {
            ini.get(sec).and_then(|m| m.get(key)).cloned().unwrap_or_default()
        };
        let has_key = |sec: &str, key: &str| -> bool {
            ini.get(sec).map(|m| m.contains_key(key)).unwrap_or(false)
        };

        let mut s = Scene::default();
        s.name = "ZGameEditor Visualizer".to_string();
        if ini.contains_key("Video export") {
            let w = c_int_prefix(&get("Video export", "VideoW"));
            let h = c_int_prefix(&get("Video export", "VideoH"));
            if (160..=7680).contains(&w) && (120..=4320).contains(&h) {
                s.width = w & !1;
                s.height = h & !1;
            }
            let fps = c_int_prefix(&get("Video export", "VideoRenderFps"));
            if (1..=120).contains(&fps) {
                s.fps = fps;
            }
        }
        let mut text = String::new();
        if has_key("UserContent", "Text") {
            for line in ini_list(&get("UserContent", "Text")) {
                if line != "This is the default text." {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&line);
                }
            }
        }
        let mut images: Vec<String> = Vec::new();
        if has_key("UserContent", "Images") {
            for path in ini_list(&get("UserContent", "Images")) {
                if !path.contains(']') && !path.is_empty() {
                    images.push(path);
                }
            }
        }
        let mut order: Vec<i32> = Vec::new();
        {
            let count = if has_key("General", "LayerCount") {
                c_int_prefix(&get("General", "LayerCount"))
            } else {
                0
            };
            if has_key("General", "LayerOrder") {
                for v in ini_list(&get("General", "LayerOrder")) {
                    order.push(c_int_prefix(&v));
                }
            }
            if order.is_empty() {
                for i in 0..count {
                    order.push(i);
                }
            }
        }
        let mut unmapped = unmapped;
        for index in order {
            let sec_name = format!("AppSet{}", index);
            if !ini.contains_key(&sec_name) {
                continue;
            }
            let app = get(&sec_name, "App");
            if app.is_empty() || app == "(none)" || get(&sec_name, "Enabled") == "0" {
                continue;
            }
            let raw_params = get(&sec_name, "FParamValues");
            let mut p: Vec<f32> = Vec::new();
            if !raw_params.is_empty() {
                let mut toks: Vec<&str> = raw_params.split(',').collect();
                if raw_params.ends_with(',') {
                    toks.pop();
                }
                for v in toks {
                    p.push(c_float_prefix(v));
                }
            }
            let param = |i: usize, fallback: f32| -> f32 {
                match p.get(i) {
                    Some(&v) if v.is_finite() => v,
                    _ => fallback,
                }
            };
            let zge_colour = |at: usize| -> u32 {
                let alpha = 1.0f32 - param(at, 0.0).clamp(0.0, 1.0);
                hsv_argb(
                    param(at + 1, 0.0),
                    param(at + 2, 0.0),
                    1.0 - param(at + 3, 0.0).clamp(0.0, 1.0),
                    alpha,
                )
            };
            let shader = |t: LayerType, id: &str| shader_layer(t, effect_index(t, id).max(0));
            let name: String = match app.rfind(|c| c == '\\' || c == '.') {
                Some(pos) => app[pos + 1..].to_string(),
                None => app.clone(),
            };
            let named = |words: &[&str]| words.iter().any(|w| name.contains(*w));
            let has = |word: &str| app.contains(word);

            let mut l = Layer::default();
            let mut ok = true;
            let mut skip = false;
            if has("SolidColor") {
                let c = zge_colour(0);
                if (c >> 24) < 8 {
                    skip = true;
                } else {
                    l = make_layer(LayerType::Background, c | 0xff000000, c | 0xff000000, 0.5, 0.5, 0.5, Band::Bass, 0.0);
                    l.opacity = ((c >> 24) as f32) / 255.0;
                }
            } else if has("FourCornerGradient") {
                l = make_layer(
                    LayerType::Background,
                    hsv_argb(param(2, 0.0), param(3, 0.0), param(4, 0.2), 1.0),
                    hsv_argb(param(11, 0.0), param(12, 0.0), param(13, 0.1), 1.0),
                    0.5, 0.5, 0.5, Band::Bass, 0.1,
                );
                l.opacity = param(1, 1.0).clamp(0.0, 1.0);
            } else if has("ItsFullOfStars") {
                l = shader(LayerType::Canvas, "warp");
            } else if has("FogMachine") {
                l = shader(LayerType::Canvas, "clouds");
            } else if has("Retro Road") || has("Background\\Grid") {
                l = shader(LayerType::Terrain, "road");
            } else if has("Background\\") {
                l = make_layer(LayerType::Background, 0xff0d0716, 0xff2a0a26, 0.5, 0.5, 0.5, Band::Bass, 0.25);
            } else if has("Peak Effects\\Polar") || has("FreqRing") || has("HUD Graph Polar") || has("HUD Meter Radial") {
                l = make_layer(LayerType::Circle, 0xffff3048, 0xffffb000, 0.5, 0.5, 0.3, Band::Level, 0.8);
                l.count = 96;
                if has("Peak Effects\\Polar") && p.len() >= 7 {
                    l.colour_a = zge_colour(0);
                    l.size = param(4, 0.3).clamp(0.05, 1.0);
                    l.x = param(5, 0.5);
                    l.y = 1.0 - param(6, 0.5);
                }
            } else if has("Reactive Sphere") {
                l = shader(LayerType::Object3d, "blob");
            } else if has("Audio Plane") || has("Peakmap") {
                l = shader(LayerType::Terrain, "mountains");
            } else if has("WaveSimple") || has("StereoWaveForm") || has("JoyDividers") || has("Oscilloscope") || has("Youlean Waveform") || has("VectorScope") {
                l = make_layer(LayerType::Waveform, 0xffffffff, 0xffffffff, 0.5, 0.5, 0.3, Band::Level, 0.5);
            } else if has("Peak Effects\\") || has("HUD Graph Linear") {
                l = make_layer(LayerType::Bars, 0xffff2d55, 0xff7a3cff, 0.5, 0.85, 0.5, Band::Level, 0.8);
                l.count = 64;
                if has("Peak Effects\\Linear") && p.len() >= 8 {
                    l.colour_a = zge_colour(0) | 0xff000000;
                    l.opacity = ((zge_colour(0) >> 24) as f32) / 255.0;
                    l.size = param(4, 0.5).clamp(0.05, 1.0);
                    l.y = 1.0 - param(6, 0.15);
                    l.count = (8.0 + param(7, 0.25) * 120.0).round().clamp(8.0, 256.0) as i32;
                }
            } else if has("Particles\\") || has("ReactiveMob") || has("fLuids") || has("ReactiveFlow") {
                l = make_layer(LayerType::Particles, 0xffffffff, 0xff6aa8ff, 0.5, 0.5, 0.15, Band::Bass, 0.7);
                l.count = 200;
                l.additive = true;
            } else if has("Text\\") || has("HUD Text") {
                l = make_layer(LayerType::Text, 0xffffffff, 0xffff3048, 0.5, 0.5, 0.2, Band::Beat, 0.3);
                l.text = if text.is_empty() { "LYNX SHARE".to_string() } else { text.clone() };
                if has("TextTrueType") && p.len() >= 7 {
                    let c = zge_colour(0);
                    l.colour_a = c | 0xff000000;
                    l.opacity = (((c >> 24) as f32) / 255.0).max(0.05);
                    l.x = param(5, 0.5);
                    l.y = 1.0 - param(6, 0.5);
                }
            } else if has("Image effects\\") || has("HUD Image") {
                l = make_layer(LayerType::Image, 0xffffffff, 0xffffffff, 0.5, 0.5, 0.6, Band::Beat, 0.2);
                let image_index = c_int_prefix(&get(&sec_name, "ImageIndex"));
                if image_index >= 0 && (image_index as usize) < images.len() {
                    l.path = images[image_index as usize].clone();
                } else {
                    ok = false;
                }
                if ok && has("Image effects\\Image") && p.len() >= 7 {
                    l.size = param(4, 0.6).clamp(0.05, 1.0);
                    l.x = param(5, 0.5);
                    l.y = 1.0 - param(6, 0.5);
                    l.opacity = 1.0 - param(0, 0.0).clamp(0.0, 1.0);
                }
            } else if has("Feedback\\") {
                l = shader(
                    LayerType::Feedback,
                    if named(&["Kaleido"]) { "kaleido" } else if named(&["WormHole"]) { "spin" } else if named(&["WarpBack"]) { "warp" } else if named(&["BoxedIn"]) { "echo" } else { "zoom" },
                );
            } else if has("FrameBlur") {
                l = shader(LayerType::Feedback, "echo");
            } else if has("Bloom") || has("Blooming") || has("Starburst") || has("Whitehole") {
                l = shader(LayerType::Postprocess, "bloom");
                if has("Youlean Bloom") && p.len() >= 5 {
                    l.amount = param(0, 0.35).clamp(0.0, 1.0);
                    l.count = (((0.85f32 - param(1, 0.3).clamp(0.0, 0.95)) / 0.8 * 512.0).round()).clamp(1.0, 512.0) as i32;
                    l.size = param(2, 0.5).clamp(0.0, 1.0);
                    l.opacity = param(4, 1.0).clamp(0.0, 1.0);
                } else if has("Blooming") && p.len() >= 8 {
                    l.amount = param(7, 0.35).clamp(0.0, 1.0);
                }
            } else if has("AudioShake") || has("Audio Shake") || has("Handheld") {
                l = shader(LayerType::Postprocess, "shake");
            } else if has("Youlean Blur") || has("Motion Blur") || has("Postprocess\\Blur") || has("Linear Blur") || has("Smudge") || has("Watercolor") || has("Raindrops") {
                l = shader(LayerType::Postprocess, "blur");
                if !p.is_empty() {
                    l.size = param(0, 0.3).clamp(0.0, 1.0);
                }
            } else if has("Color Correction") || has("Color Shaper") || has("Fast HSV") || has("Luminosity") || has("ColorCyclePalette") {
                l = shader(LayerType::Postprocess, "color");
                if has("Youlean Color Correction") && p.len() >= 5 {
                    l.amount = ((param(2, 0.5) * 2.0 - 0.5) / 1.5).clamp(0.0, 1.0);
                    l.size = param(4, 0.5).clamp(0.0, 1.0);
                }
                if has("ColorCyclePalette") {
                    l.speed = 0.5;
                }
            } else if has("Dot Matrix") || has("Point Cloud") || has("Postprocess\\Ascii") {
                l = shader(LayerType::Postprocess, "dots");
            } else if has("Dither") || has("Fast Static") {
                l = shader(LayerType::Postprocess, "grain");
            } else if has("Inverter") {
                l = shader(LayerType::Postprocess, "invert");
            } else if has("Glitch") {
                l = shader(LayerType::Postprocess, "glitch");
            } else if has("Edge Detect") || has("Notebook Drawings") {
                l = shader(LayerType::Postprocess, "edges");
            } else if has("RGB Shift") {
                l = shader(LayerType::Postprocess, "rgbshift");
            } else if has("ScanLines") {
                l = shader(LayerType::Postprocess, "scanlines");
            } else if has("Vignette") {
                l = shader(LayerType::Postprocess, "vignette");
                if p.len() >= 5 {
                    l.amount = 1.0 - param(0, 0.3).clamp(0.0, 1.0);
                    l.size = param(4, 0.5).clamp(0.0, 1.0);
                }
            } else if has("Kaleidoscope") {
                l = shader(LayerType::Postprocess, "kaleido");
            } else if has("Pixelate") {
                l = shader(LayerType::Postprocess, "pixelate");
            } else if has("Terrain\\") || has("Physics\\Heightfield") {
                l = if named(&["CubesAndSpheres"]) {
                    shader(LayerType::Object3d, "cubes")
                } else if named(&["Perturbed Grid", "Terrain Lattice", "Heightfield"]) {
                    shader(LayerType::Terrain, "mountains")
                } else {
                    shader(LayerType::Terrain, "hills")
                };
            } else if has("Object Arrays\\") || has("Physics\\") || has("MatCap") {
                l = if named(&["Rings", "Mobius Weave", "Filaments"]) {
                    shader(LayerType::Object3d, "rings")
                } else if named(&["Cube", "Block", "Cubic", "Columns", "Cage", "8x8x8"]) {
                    shader(LayerType::Object3d, "cubes")
                } else {
                    shader(LayerType::Object3d, "blob")
                };
            } else if has("Scenes\\") {
                l = if named(&["Mandelbulb", "Polyhedra", "Musicball", "Jewels", "Rhodium", "Mobius", "Gears", "Lantern"]) {
                    shader(LayerType::Object3d, "blob")
                } else if named(&["Alps", "Wasteland", "Postcard", "Terrain", "Debris"]) {
                    shader(LayerType::Terrain, "hills")
                } else if named(&["Cloud", "Balloon"]) {
                    shader(LayerType::Canvas, "clouds")
                } else if named(&["Hex", "Industrial"]) {
                    shader(LayerType::Object3d, "cubes")
                } else {
                    shader(LayerType::Canvas, "tunnel")
                };
            } else if has("Clouds\\") {
                l = shader(LayerType::Canvas, "clouds");
            } else if has("Tunnel\\") {
                l = if named(&["Torus", "Tube"]) { shader(LayerType::Object3d, "rings") } else { shader(LayerType::Canvas, "tunnel") };
            } else if has("Canvas effects\\") {
                l = if named(&["Voronoi", "Cellular", "Hexagonal", "Rounded", "Contours"]) {
                    shader(LayerType::Canvas, "cells")
                } else if named(&["Electric", "DarkSpark", "Flaring", "StarTaser"]) {
                    shader(LayerType::Canvas, "electric")
                } else if named(&["Rain"]) {
                    shader(LayerType::Canvas, "warp")
                } else if named(&["Digital Brain", "Stack Trace", "ShimeringCage", "Lattice", "N-gon", "BitPad", "Blocks"]) {
                    shader(LayerType::Canvas, "kaleido")
                } else {
                    shader(LayerType::Canvas, "plasma")
                };
            } else if has("Patterns\\") {
                l = if named(&["Truchet", "Weave", "Maze", "Pipe"]) {
                    shader(LayerType::Canvas, "kaleido")
                } else {
                    shader(LayerType::Canvas, "cells")
                };
            } else {
                ok = false;
            }
            if skip {
                continue;
            }
            if !ok {
                if let Some(u) = unmapped.as_deref_mut() {
                    u.push(app.clone());
                }
                continue;
            }
            s.layers.push(l);
        }
        let draws = s.layers.iter().any(|l| l.typ != LayerType::Background && !reads_below(l.typ));
        if !draws {
            let mut fallback = default_scene();
            fallback.width = s.width;
            fallback.height = s.height;
            fallback.fps = s.fps;
            fallback.name = s.name.clone();
            for l in &s.layers {
                if reads_below(l.typ) {
                    fallback.layers.push(l.clone());
                }
            }
            return Some(fallback);
        }
        if s.layers.first().map(|l| l.typ) != Some(LayerType::Background) {
            s.layers.insert(0, make_layer(LayerType::Background, 0xff000000, 0xff000000, 0.5, 0.5, 0.5, Band::Bass, 0.0));
        }
        Some(s)
    }
}

// ================================================================================================ Frames

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub time: f64,
    pub dt: f64,
    pub level: f32,
    pub bass: f32,
    pub mid: f32,
    pub high: f32,
    pub beat: f32,
    pub onset: bool,
    pub beats: u32,
    pub spectrum: [f32; 64],
    pub wave_l: [f32; 256],
    pub wave_r: [f32; 256],
    pub params: [f32; SHOWN_PARAMS],
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            time: 0.0,
            dt: 1.0 / 30.0,
            level: 0.0,
            bass: 0.0,
            mid: 0.0,
            high: 0.0,
            beat: 0.0,
            onset: false,
            beats: 0,
            spectrum: [0.0; 64],
            wave_l: [0.0; 256],
            wave_r: [0.0; 256],
            params: [0.0; SHOWN_PARAMS],
        }
    }
}
impl Frame {
    pub fn band_value(&self, b: scene::Band) -> f32 {
        match b {
            scene::Band::Level => self.level,
            scene::Band::Bass => self.bass,
            scene::Band::Mid => self.mid,
            scene::Band::High => self.high,
            scene::Band::Beat => self.beat,
        }
    }
}

pub struct FrameAnalyzer {
    frame: Frame,
    mono: Vec<f32>,
    db: Vec<f32>,
    work: Vec<analysis::ComplexF32>,
    slow_bass: f32,
    bass_average: f32,
    wave_gain: f32,
    last_beat: f64,
}
impl Default for FrameAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}
impl FrameAnalyzer {
    pub fn new() -> Self {
        Self {
            frame: Frame::default(),
            mono: Vec::new(),
            db: Vec::new(),
            work: Vec::new(),
            slow_bass: 0.0,
            bass_average: 0.0,
            wave_gain: 1.0,
            last_beat: -10.0,
        }
    }
    pub fn reset(&mut self) {
        self.frame = Frame::default();
        self.slow_bass = 0.0;
        self.bass_average = 0.0;
        self.wave_gain = 1.0;
        self.last_beat = -10.0;
    }
    pub fn last(&self) -> &Frame {
        &self.frame
    }
    pub fn analyze(
        &mut self,
        left: &[f32],
        right: &[f32],
        n: usize,
        sample_rate: f64,
        time: f64,
        dt: f64,
        params: &[f32; SHOWN_PARAMS],
    ) -> &Frame {
        const SIZE: usize = 2048;
        self.frame.time = time;
        let dt = dt.clamp(1.0e-4, 0.5);
        self.frame.dt = dt;
        self.frame.params = *params;
        let offset_db = (params[visualizer::SENSITIVITY] - 0.5) * 36.0;
        self.mono.assign(SIZE, 0.0);
        let have = n.min(SIZE);
        for i in 0..have {
            self.mono[SIZE - have + i] = 0.5 * (left[n - have + i] + right[n - have + i]);
        }
        // spectrum: 64 log bands, pink-weighted so the treble shows, mapped from a 60 dB window to 0..1
        analysis::spectrum_db(&self.mono, &mut self.db, &mut self.work);
        let mut bands = [0.0f32; 64];
        analysis::log_bands(&self.db, sample_rate, SIZE as i32, 30.0, 16000.0, &mut bands, 3.0);
        let fall = (dt * 2.2) as f32;
        let (mut bass, mut mid, mut high) = (0.0f32, 0.0f32, 0.0f32);
        let (mut nb, mut nm, mut nh) = (0i32, 0i32, 0i32);
        for b in 0..bands.len() {
            let v = ((bands[b] + offset_db + 62.0) / 60.0).clamp(0.0, 1.0);
            self.frame.spectrum[b] = v.max(self.frame.spectrum[b] - fall);
            let hz = 30.0 * ((16000.0f64 / 30.0).ln() * ((b as f64 + 0.5) / bands.len() as f64)).exp();
            if hz < 160.0 {
                bass += v;
                nb += 1;
            } else if hz < 2500.0 {
                mid += v;
                nm += 1;
            } else {
                high += v;
                nh += 1;
            }
        }
        bass /= nb.max(1) as f32;
        mid /= nm.max(1) as f32;
        high /= nh.max(1) as f32;

        let mut sum = 0.0f64;
        for i in SIZE - 1024..SIZE {
            sum += self.mono[i] as f64 * self.mono[i] as f64;
        }
        let level_now = ((to_db((sum / 1024.0).sqrt()) + offset_db + 54.0) / 54.0).clamp(0.0, 1.0);
        fn follow(v: &mut f32, target: f32, fall: f32) {
            *v = if target > *v { *v + (target - *v) * 0.7 } else { target.max(*v - fall) };
        }
        follow(&mut self.frame.level, level_now, fall);
        follow(&mut self.frame.bass, bass, fall);
        follow(&mut self.frame.mid, mid, fall);
        follow(&mut self.frame.high, high, fall);

        // beats: the bass jumps above its recent average (the knob sets how far) at most ~5 times a second
        let threshold = 1.12 + params[visualizer::BEAT_THRESHOLD] * 0.9;
        let avg_coeff = (1.0 - (-dt / 1.2).exp()) as f32;
        self.frame.onset = bass > 0.08 && bass > self.bass_average * threshold && bass > self.slow_bass + 0.02 && time - self.last_beat > 0.19;
        self.bass_average += (bass - self.bass_average) * avg_coeff;
        self.slow_bass = bass;
        if self.frame.onset {
            self.last_beat = time;
            self.frame.beat = 1.0;
            self.frame.beats += 1;
        } else {
            self.frame.beat *= (-dt / 0.22).exp() as f32;
        }

        // the waveform: the newest 1024 samples from a rising zero crossing, 256 points
        {
            const SPAN: usize = 1024;
            let mut l = vec![0.0f32; SIZE];
            let mut r = vec![0.0f32; SIZE];
            for i in 0..have {
                l[SIZE - have + i] = left[n - have + i];
                r[SIZE - have + i] = right[n - have + i];
            }
            let start = analysis::trigger_point(&self.mono, SPAN as i32).max(0) as usize;
            let mut peak = 0.0f32;
            for i in start..(SIZE).min(start + SPAN) {
                peak = peak.max(l[i].abs()).max(r[i].abs());
            }
            // a slow automatic gain, so a quiet mix still draws a wave (up to +24 dB; a louder peak pulls it down at once)
            let wanted = (0.7f32 / peak.max(1.0e-4)).clamp(1.0, 16.0);
            self.wave_gain = if wanted < self.wave_gain {
                wanted
            } else {
                self.wave_gain + (wanted - self.wave_gain) * (1.0 - (-dt / 1.5).exp()) as f32
            };
            for p in 0..256 {
                let k = (start + p * SPAN / 256).min(SIZE - 1);
                self.frame.wave_l[p] = l[k] * self.wave_gain;
                self.frame.wave_r[p] = r[k] * self.wave_gain;
            }
        }
        &self.frame
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32,
    pub size: f32,
    pub hue: f32,
}

pub struct ParticleField {
    list: Vec<Particle>,
    seed: u32,
}
impl Default for ParticleField {
    fn default() -> Self {
        Self::new()
    }
}
impl ParticleField {
    pub fn new() -> Self {
        Self { list: Vec::new(), seed: 0x1234567 }
    }
    fn next(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.seed >> 8) as f32) / 16777216.0
    }
    pub fn particles(&self) -> &[Particle] {
        &self.list
    }
    pub fn step(&mut self, f: &Frame, layer: &scene::Layer, aspect: f32) {
        let dt = f.dt as f32;
        let band = f.band_value(layer.band);
        let speed_knob = 4f64.powf(f.params[visualizer::SPEED] as f64 * 2.0 - 1.0) as f32;
        let speed = (0.05 + layer.speed * 0.6) * (0.35 + band * layer.react * 1.6) * speed_knob;
        let cap = layer.count.clamp(1, 512) * 2;
        for p in &mut self.list {
            p.x += p.vx * speed * dt;
            p.y += p.vy * speed * dt * aspect;
            p.life -= dt / (1.2 + layer.speed * 1.8);
        }
        self.list.retain(|p| !(p.life <= 0.0 || p.x < -0.2 || p.x > 1.2 || p.y < -0.2 || p.y > 1.2));
        // a steady stream as loud as the band, a burst on each beat
        let mut spawn = layer.count as f32 * (0.2 + layer.amount) * dt * (0.15 + band * layer.react * 2.0);
        if f.onset {
            spawn += layer.count as f32 * 0.25 * (0.3 + layer.react);
        }
        let mut whole = spawn as i32;
        if self.next() < spawn - whole as f32 {
            whole += 1;
        }
        for _ in 0..whole {
            if (self.list.len() as i32) >= cap {
                break;
            }
            let angle = self.next() * 6.2831853f32;
            let v = 0.3 + self.next() * 0.9;
            let mut p = Particle::default();
            p.x = layer.x + (self.next() - 0.5) * 0.02;
            p.y = layer.y + (self.next() - 0.5) * 0.02;
            p.vx = angle.cos() * v;
            p.vy = angle.sin() * v;
            p.life = 0.6 + self.next() * 0.4;
            p.size = 0.3 + self.next() * 0.7;
            p.hue = self.next();
            self.list.push(p);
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

    // visual164_scene_text_round_trip (the makeEffectSlot part needs Song, outside this crate)
    #[test]
    fn scene_text_round_trip() {
        use scene::*;
        for preset in presets() {
            let back = parse(&write(&preset)).expect("preset parses");
            assert_eq!(back, preset);
            assert!(!preset.layers.is_empty() && preset.layers[0].typ == LayerType::Background);
        }
        let mut s = Scene::default();
        s.name = "Mine\nline 2".to_string();
        s.width = 1080;
        s.height = 1920;
        s.fps = 60;
        let mut t = Layer::default();
        t.typ = LayerType::Text;
        t.text = "Hello\nWorld \\ back".to_string();
        t.path = "C:\\pics\\logo.png".to_string();
        t.colour_a = 0x80112233;
        t.band = Band::High;
        t.count = 7;
        t.mirror = true;
        s.layers.push(t);
        assert_eq!(from_state(&to_state(&s)), Some(s));
        assert!(parse("not a scene").is_none());
        let odd = parse("LYNX visualizer 1\nsize=99999x3\nfps=500\nlayer=bars\nsize=7\ncount=100000\nopacity=-2\n").expect("odd scene");
        assert_eq!(odd.width, 1920);
        assert_eq!(odd.fps, 120);
        assert_eq!(odd.layers.len(), 1);
        assert_eq!(odd.layers[0].size, 1.0);
        assert_eq!(odd.layers[0].count, 512);
        assert_eq!(odd.layers[0].opacity, 0.0);
        assert_eq!(default_scene(), presets()[0]);
    }

    // visual165_shader_layers_round_trip
    #[test]
    fn shader_layers_round_trip() {
        use scene::*;
        let all_types = [
            LayerType::Background, LayerType::Bars, LayerType::Circle, LayerType::Waveform, LayerType::Particles,
            LayerType::Rings, LayerType::Image, LayerType::Text, LayerType::Flash, LayerType::Canvas, LayerType::Terrain,
            LayerType::Object3d, LayerType::Feedback, LayerType::Postprocess,
        ];
        for typ in all_types {
            assert_eq!(is_shader_type(typ), effect_count(typ) > 0, "{:?}", typ);
            let mut ids = std::collections::HashSet::new();
            for e in 0..effect_count(typ) {
                assert!(ids.insert(effect_id(typ, e)));
                assert_eq!(effect_index(typ, effect_id(typ, e)), e);
                assert!(effect_name(typ, e).len() > 2 && effect_hint(typ, e).len() > 2);
                let mut s = Scene::default();
                s.layers.push(shader_layer(typ, e));
                assert_eq!(s.layers[0].typ, typ);
                assert_eq!(s.layers[0].effect, e);
                assert_eq!(parse(&write(&s)), Some(s));
            }
            assert_eq!(effect_index(typ, "no such effect"), -1);
        }
        assert!(reads_below(LayerType::Feedback) && reads_below(LayerType::Postprocess) && !reads_below(LayerType::Canvas));
        let blends = [Blend::Normal, Blend::Add, Blend::Screen, Blend::Multiply, Blend::Overlay, Blend::Difference, Blend::Lighten, Blend::Darken];
        let mut s = Scene::default();
        for b in blends {
            let mut l = Layer::default();
            l.typ = LayerType::Bars;
            l.blend = b;
            s.layers.push(l);
        }
        assert_eq!(parse(&write(&s)), Some(s));
        let odd = parse("LYNX visualizer 1\nlayer=postprocess\neffect=nonsense\nblend=weird\n").expect("odd");
        assert_eq!(odd.layers.len(), 1);
        assert_eq!(odd.layers[0].effect, 0);
        assert_eq!(odd.layers[0].blend, Blend::Normal);
        let old = parse("LYNX visualizer 1\nlayer=bars\ncount=32\n").expect("old");
        assert_eq!(old.layers[0].blend, Blend::Normal);
        assert_eq!(old.layers[0].effect, 0);
        let gpu_scenes = presets().iter().filter(|p| p.layers.iter().any(|l| is_shader_type(l.typ))).count();
        assert!(gpu_scenes >= 6);
        assert_eq!(LAYER_TYPE_COUNT, 14);
        assert_eq!(BLEND_COUNT, 8);
        assert_eq!(BAND_COUNT, 5);
        assert_eq!(blend_name(Blend::Darken), "Darken");
        assert_eq!(band_name(Band::Mid), "Mids");
        assert_eq!(type_name(LayerType::Bars), "Spectrum bars");
    }

    // visual164_zgameeditor_state (without the FL-preset/effectFromFl parts)
    #[test]
    fn zgameeditor_state() {
        use scene::*;
        let ini = "FLhd\x01\x02[General]\r\nGlWindowMode=1\r\nLayerCount=4\r\nLayerOrder=0,2,1,3\r\n\
                   [AppSet0]\r\nApp=Background\\FourCornerGradient\r\nEnabled=1\r\n\
                   [AppSet1]\r\nApp=Text\\TextTrueType\r\nEnabled=1\r\n\
                   [AppSet2]\r\nApp=Peak Effects\\Linear\r\nEnabled=1\r\n\
                   [AppSet3]\r\nApp=Terrain\\GoopFlow\r\nEnabled=1\r\n\
                   [Video export]\r\nVideoW=1280\r\nVideoH=720\r\nVideoRenderFps=60\r\n\
                   [UserContent]\r\nText=\"My song\",\"by me\"\r\nImages=\r\n";
        let mut unmapped = Vec::new();
        let s = from_zge(ini.as_bytes(), Some(&mut unmapped)).expect("zge scene");
        assert_eq!(s.layers.len(), 4);
        assert_eq!(s.layers[0].typ, LayerType::Background);
        assert_eq!(s.layers[1].typ, LayerType::Bars);
        assert_eq!(s.layers[2].typ, LayerType::Text);
        assert_eq!(s.layers[3].typ, LayerType::Terrain);
        assert_eq!(s.layers[2].text, "My song\nby me");
        assert_eq!((s.width, s.height, s.fps), (1280, 720, 60));
        assert!(unmapped.is_empty());
        let only = "[General]\nLayerCount=1\n[AppSet0]\nApp=Feedback\\70sKaleido\n[Video export]\nVideoW=640\nVideoH=480\n";
        let fallback = from_zge(only.as_bytes(), None).expect("fallback");
        assert_eq!(fallback.layers.len(), default_scene().layers.len() + 1);
        assert_eq!(fallback.width, 640);
        assert_eq!(fallback.layers.last().unwrap().typ, LayerType::Feedback);
        assert!(from_zge(&[1, 2, 3], None).is_none());
    }

    // visual165_zgameeditor_gpu_mapping
    #[test]
    fn zgameeditor_gpu_mapping() {
        use scene::*;
        let ini = "[General]\r\nLayerCount=8\r\n\
                   [AppSet0]\r\nApp=Background\\SolidColor\r\nFParamValues=0,0.5,1,0.5\r\nEnabled=1\r\n\
                   [AppSet1]\r\nApp=Canvas effects\\Electric\r\nEnabled=1\r\n\
                   [AppSet2]\r\nApp=Object Arrays\\CubesGrid\r\nEnabled=1\r\n\
                   [AppSet3]\r\nApp=Feedback\\WormHoleEclipse\r\nEnabled=1\r\n\
                   [AppSet4]\r\nApp=Postprocess\\Youlean Bloom\r\nFParamValues=0.4,0.3,0.6,0,0.9\r\nEnabled=1\r\n\
                   [AppSet5]\r\nApp=Postprocess\\Vignette\r\nFParamValues=0.2,0,0,0,0.7\r\nEnabled=1\r\n\
                   [AppSet6]\r\nApp=Misc\\Unknown Thing\r\nEnabled=1\r\n\
                   [AppSet7]\r\nApp=Terrain\\Perturbed Grid\r\nEnabled=0\r\n";
        let mut unmapped = Vec::new();
        let s = from_zge(ini.as_bytes(), Some(&mut unmapped)).expect("gpu zge");
        assert_eq!(s.layers.len(), 6);
        let bg = &s.layers[0];
        assert_eq!(bg.typ, LayerType::Background);
        assert_eq!(bg.colour_a & 0xffffff, 0x008080);
        assert_eq!(s.layers[1].typ, LayerType::Canvas);
        assert_eq!(s.layers[1].effect, effect_index(LayerType::Canvas, "electric"));
        assert_eq!(s.layers[2].typ, LayerType::Object3d);
        assert_eq!(s.layers[2].effect, effect_index(LayerType::Object3d, "cubes"));
        assert_eq!(s.layers[3].typ, LayerType::Feedback);
        assert_eq!(s.layers[3].effect, effect_index(LayerType::Feedback, "spin"));
        let bloom = &s.layers[4];
        assert_eq!(bloom.typ, LayerType::Postprocess);
        assert_eq!(bloom.effect, effect_index(LayerType::Postprocess, "bloom"));
        assert!((bloom.amount - 0.4).abs() < 1.0e-4);
        assert!((bloom.size - 0.6).abs() < 1.0e-4);
        assert!((bloom.opacity - 0.9).abs() < 1.0e-4);
        let vignette = &s.layers[5];
        assert_eq!(vignette.effect, effect_index(LayerType::Postprocess, "vignette"));
        assert!((vignette.amount - 0.8).abs() < 1.0e-4);
        assert_eq!(unmapped, vec!["Misc\\Unknown Thing".to_string()]);
    }

    // visual164_frames_and_beats
    #[test]
    fn frames_and_beats() {
        let mut params = [0.0f32; SHOWN_PARAMS];
        params[visualizer::SENSITIVITY] = 0.5;
        params[visualizer::BEAT_THRESHOLD] = 0.4;
        params[visualizer::SPEED] = 0.5;
        let (rate, fps) = (48000.0f64, 30.0f64);
        let n = (rate * 4.0) as usize;
        let mut x = vec![0.0f32; n];
        let mut noise: u32 = 1;
        for i in 0..n {
            let in_beat = (i as f64 / rate) % 0.5;
            let kick = if in_beat < 0.12 {
                (2.0 * std::f64::consts::PI * 60.0 * in_beat).sin() * (-in_beat * 20.0).exp()
            } else {
                0.0
            };
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            x[i] = (0.8 * kick + 0.02 * (((noise >> 8) as f64) / 16777216.0 - 0.5)) as f32;
        }
        let mut analyzer = FrameAnalyzer::new();
        let mut beats = 0;
        let (mut bass_max, mut high_max) = (0.0f32, 0.0f32);
        for frame_i in 0..(4.0 * fps) as i32 {
            let end = ((frame_i as f64 / fps * rate) as usize).max(1);
            let f = analyzer.analyze(&x, &x, end, rate, frame_i as f64 / fps, 1.0 / fps, &params);
            if f.onset {
                beats += 1;
            }
            bass_max = bass_max.max(f.bass);
            high_max = high_max.max(f.high);
            assert!((0.0..=1.0).contains(&f.beat) && (0.0..=1.0).contains(&f.level));
        }
        assert!((6..=9).contains(&beats), "beats={}", beats);
        assert!(bass_max > high_max + 0.2);
        // silence: nothing moves
        let mut quiet = FrameAnalyzer::new();
        let zero = vec![0.0f32; 4096];
        for frame_i in 0..20 {
            let f = quiet.analyze(&zero, &zero, 4096, rate, frame_i as f64 / fps, 1.0 / fps, &params);
            assert!(!f.onset && f.level == 0.0 && f.bass == 0.0);
        }
        // a quiet mix (-26 dB, 80 Hz) still draws a wave: automatic gain brings it up within ~3 s
        {
            let mut agc = FrameAnalyzer::new();
            let mut sine = vec![0.0f32; 8192];
            let mut peak = 0.0f32;
            for frame_i in 0..120 {
                for i in 0..8192 {
                    sine[i] = (0.05 * (2.0 * std::f64::consts::PI * 80.0 * (frame_i as f64 * 1600.0 + i as f64) / rate).sin()) as f32;
                }
                let f = agc.analyze(&sine, &sine, 8192, rate, frame_i as f64 / fps, 1.0 / fps, &params);
                if frame_i == 119 {
                    for v in f.wave_l {
                        peak = peak.max(v.abs());
                    }
                }
            }
            assert!(peak > 0.25 && peak < 0.75, "wave peak {}", peak);
        }
        // particles: deterministic, a burst on a beat
        let mut layer = scene::Layer::default();
        layer.typ = scene::LayerType::Particles;
        layer.count = 100;
        let (mut a, mut b) = (ParticleField::new(), ParticleField::new());
        let mut fr = Frame::default();
        fr.params = params;
        fr.dt = 1.0 / 30.0;
        for i in 0..30 {
            fr.onset = i == 10;
            fr.bass = if i >= 10 { 0.8 } else { 0.1 };
            let before = a.particles().len();
            a.step(&fr, &layer, 16.0 / 9.0);
            b.step(&fr, &layer, 16.0 / 9.0);
            if i == 10 {
                assert!(a.particles().len() > before + 10, "{} vs {}", a.particles().len(), before);
            }
            assert!(a.particles().len() <= 200);
        }
        assert_eq!(a.particles().len(), b.particles().len());
        assert_eq!(a.particles().last().unwrap().x, b.particles().last().unwrap().x);
        assert_eq!(a.particles(), b.particles());
    }
}
