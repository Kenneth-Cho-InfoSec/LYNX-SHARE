//! FL visual plugins (pure part): Wave Candy parameter laws and FL mode import,
//! the Visualizer's scene text format and shader-layer tables, and the
//! ZGameEditor Visualizer INI -> scene mapping.
//! Port of the pure logic of `src/core/VisualFx.h/.cpp` (the tap, analysis FFT/meters,
//! frame analysis and drawing stay in the DSP/UI crates).

/// Whether an effect kind draws through the VisualFx capture: Wave Candy or the Visualizer.
pub fn is_visual_kind(kind: lynx_core::song::mixer::EffectKind) -> bool {
    matches!(kind, lynx_core::song::mixer::EffectKind::WaveCandy | lynx_core::song::mixer::EffectKind::Visualizer)
}

// --- shared numeric helpers (atoi / strtod prefix parses, as in the C++) ----------------------------------------------

fn atoi_prefix(v: &str) -> i32 {
    let b = v.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let mut acc: i64 = 0;
    let mut any = false;
    while i < b.len() && b[i].is_ascii_digit() {
        acc = acc * 10 + (b[i] - b'0') as i64;
        any = true;
        i += 1;
    }
    if !any {
        return 0;
    }
    let v = if neg { -acc } else { acc };
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn atof_prefix(v: &str) -> f64 {
    let b = v.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return 0.0;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    v[start..i].parse::<f64>().unwrap_or(0.0)
}

// ---------------------------------------------------------------------------------------------------------------
// Analysis (used by the editors and by the export; deterministic)
// ---------------------------------------------------------------------------------------------------------------

pub mod analysis {
    use super::wavecandy::MeterMode;

    pub const PI: f64 = 3.14159265358979323846;

    pub fn to_db(linear: f64) -> f32 {
        if linear > 1.0e-7 {
            (20.0 * linear.log10()) as f32
        } else {
            -140.0
        }
    }

    type Cpx = (f32, f32);

    fn cmul(a: Cpx, b: Cpx) -> Cpx {
        (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
    }

    /// In-place radix-2 FFT (size a power of two), as the C++.
    pub fn fft(a: &mut [Cpx]) {
        let n = a.len();
        if n < 2 {
            return;
        }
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
            let step: Cpx = (angle.cos() as f32, angle.sin() as f32);
            let mut i = 0;
            while i < n {
                let mut w: Cpx = (1.0, 0.0);
                for k in 0..len / 2 {
                    let u = a[i + k];
                    let v = cmul(a[i + k + len / 2], w);
                    a[i + k] = (u.0 + v.0, u.1 + v.1);
                    a[i + k + len / 2] = (u.0 - v.0, u.1 - v.1);
                    w = cmul(w, step);
                }
                i += len;
            }
            len <<= 1;
        }
    }

    /// Magnitudes in dB of `x` (a power of two) with a Hann window, scaled so a full-scale sine reads 0 dB: n/2 + 1 values.
    pub fn spectrum_db(x: &[f32]) -> Vec<f32> {
        let n = x.len();
        if n == 0 {
            return Vec::new();
        }
        let mut work: Vec<Cpx> = (0..n)
            .map(|i| {
                let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos();
                ((x[i] as f64 * w) as f32, 0.0)
            })
            .collect();
        fft(&mut work);
        // a full-scale sine: |X| = n/2 · 0.5 (the Hann window's coherent gain)
        let scale = 4.0 / n as f64;
        (0..=n / 2)
            .map(|k| {
                let mag = work[k].0.hypot(work[k].1);
                to_db(mag as f64 * scale)
            })
            .collect()
    }

    /// `bands` values (dB) at log-spaced frequencies from loHz to hiHz (the loudest bin within each band,
    /// interpolated between bins where the bands are narrower than a bin); `tilt` adds dB per octave around 1 kHz.
    pub fn log_bands(db: &[f32], sample_rate: f64, fft_size: i32, lo_hz: f64, hi_hz: f64, bands: usize, tilt: f64) -> Vec<f32> {
        let mut out = vec![0.0f32; bands];
        if bands == 0 || db.len() < 2 {
            return out;
        }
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
                v = if i + 1 < db.len() { db[i] + (db[i + 1] - db[i]) * frac } else { db[i] };
            }
            if tilt != 0.0 {
                v += (tilt * ((f0 * f1).sqrt() / 1000.0).log2()) as f32;
            }
            out[b] = v;
        }
        out
    }

    /// The oscilloscope's start: the newest rising zero crossing that leaves `span` samples after it (else n − span).
    pub fn trigger_point(x: &[f32], span: i32) -> i32 {
        let latest = x.len() as i32 - span;
        if latest <= 1 {
            return latest.max(0);
        }
        // search back at most one span for a rising crossing
        let mut i = latest;
        while i > (latest - span).max(1) {
            if x[(i - 1) as usize] < 0.0 && x[i as usize] >= 0.0 {
                return i;
            }
            i -= 1;
        }
        latest
    }

    #[derive(Clone, Copy, Debug)]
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

    /// Level meter ballistics (FL Wave Candy's meter modes): peak (instant), PPM (≈5 ms integration), RMS (300 ms),
    /// VU (300 ms, the classic needle), LUFS (BS.1770 K-weighted, 400 ms momentary).
    #[derive(Clone, Debug)]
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
                level: [-144.0, -144.0],
                peak: [-144.0, -144.0],
                hold_left: [0.0; 2],
                maximum: -144.0,
                lufs: -144.0,
                shelf: [Biquad::default(), Biquad::default()],
                high_pass: [Biquad::default(), Biquad::default()],
                k_mean: 0.0,
            }
        }
    }

    impl Meter {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn prepare(&mut self, sample_rate: f64) {
            self.rate = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
            // BS.1770 K-weighting (the standard's analog prototypes through the bilinear transform)
            for ch in 0..2 {
                {
                    let (f0, g, q) = (1681.974450955533f64, 3.999843853973347f64, 0.7071752369554196f64);
                    let k = (PI * f0 / self.rate).tan();
                    let vh = 10.0f64.powf(g / 20.0);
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
                    let (f0, q) = (38.13547087602444f64, 0.5003270373238773f64);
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
            self.level = [-144.0, -144.0];
            self.peak = [-144.0, -144.0];
            self.hold_left = [0.0; 2];
            self.maximum = -144.0;
            self.lufs = -144.0;
            for b in self.shelf.iter_mut().chain(self.high_pass.iter_mut()) {
                b.z1 = 0.0;
                b.z2 = 0.0;
            }
            self.k_mean = 0.0;
        }

        /// n new frames; holdSeconds / decayDbPerSecond: the peak marker and the bars' fall.
        pub fn process(&mut self, left: &[f32], right: &[f32], mode: MeterMode, hold_seconds: f64, decay_db_per_second: f64) {
            let n = left.len().min(right.len());
            if n <= 0 {
                return;
            }
            let dt = n as f64 / self.rate;
            let c300 = 1.0 - (-1.0 / (0.3 * self.rate)).exp();
            let c5 = 1.0 - (-1.0 / (0.005 * self.rate)).exp();
            let c400 = 1.0 - (-1.0 / (0.4 * self.rate)).exp();
            let mut block_peak = [0.0f64; 2];
            for ch in 0..2 {
                let x = if ch == 0 { left } else { right };
                for i in 0..n {
                    let s = x[i] as f64;
                    let a = s.abs();
                    block_peak[ch] = block_peak[ch].max(a);
                    self.ms[ch] += (s * s - self.ms[ch]) * c300;
                    if a > self.ppm_state[ch] {
                        self.ppm_state[ch] += (a - self.ppm_state[ch]) * c5;
                    } // PPM: integrates the attack, the fall is the bar's decay
                    self.vu_state[ch] += (a - self.vu_state[ch]) * c300;
                }
            }
            // the K-weighted mean square of both channels (summed, BS.1770)
            for i in 0..n {
                let mut sum = 0.0;
                for ch in 0..2 {
                    let shelf_out;
                    let hp_out;
                    {
                        let s = &mut self.shelf[ch];
                        let inp = (if ch == 0 { left } else { right })[i] as f64;
                        shelf_out = s.run(inp);
                    }
                    {
                        let h = &mut self.high_pass[ch];
                        hp_out = h.run(shelf_out);
                    }
                    sum += hp_out * hp_out;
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
                let value = match mode {
                    MeterMode::Peak => to_db(block_peak[ch]),
                    MeterMode::Ppm => to_db(self.ppm_state[ch]),
                    MeterMode::Rms => to_db(self.ms[ch].sqrt()),
                    // a sine reads its RMS
                    MeterMode::Vu => to_db(self.vu_state[ch] * (PI / 2.0) / (2.0f64).sqrt()),
                    MeterMode::Lufs => self.lufs,
                };
                // peak and PPM bars fall at the decay speed; the integrating meters already move slowly
                self.level[ch] = if mode == MeterMode::Peak || mode == MeterMode::Ppm {
                    value.max(self.level[ch] - fall)
                } else {
                    value
                };
                if mode == MeterMode::Ppm {
                    self.ppm_state[ch] = 10.0f64.powf(self.level[ch] as f64 / 20.0);
                }
                let bar = self.level[ch];
                if bar >= self.peak[ch] {
                    self.peak[ch] = bar;
                    self.hold_left[ch] = hold_seconds;
                } else {
                    self.hold_left[ch] -= dt;
                    if self.hold_left[ch] < 0.0 {
                        self.peak[ch] = bar.max(self.peak[ch] - fall);
                    }
                }
                self.maximum = self.maximum.max(bar);
            }
        }

        pub fn level_db(&self, ch: usize) -> f32 {
            self.level.get(ch).copied().unwrap_or(-144.0)
        }

        pub fn peak_db(&self, ch: usize) -> f32 {
            self.peak.get(ch).copied().unwrap_or(-144.0)
        }

        pub fn max_db(&self) -> f32 {
            self.maximum
        }

        /// LUFS mode: the momentary loudness.
        pub fn loudness(&self) -> f32 {
            self.lufs
        }

        /// The held markers and the highest value drop to the bars (right-click reset of the peak holds).
        pub fn reset_peaks(&mut self) {
            self.peak = self.level;
            self.hold_left = [0.0; 2];
            self.maximum = self.level[0].max(self.level[1]);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Wave Candy
// ---------------------------------------------------------------------------------------------------------------

pub mod wavecandy {
    pub const PARAM_MODE: usize = 0;
    pub const PARAM_GAIN: usize = 1;
    pub const PARAM_HOLD: usize = 2;
    pub const PARAM_OSC_WINDOW: usize = 3;
    pub const PARAM_OSC_SEPARATION: usize = 4;
    pub const PARAM_OSC_SYNC: usize = 5;
    pub const PARAM_SPEC_SPEED: usize = 6;
    pub const PARAM_SPEC_RANGE: usize = 7;
    pub const PARAM_SPEC_SCALE: usize = 8;
    pub const PARAM_SPEC_WEIGHTING: usize = 9;
    pub const PARAM_SPEC_RESOLUTION: usize = 10;
    pub const PARAM_METER_MODE: usize = 11;
    pub const PARAM_METER_HOLD: usize = 12;
    pub const PARAM_METER_DECAY: usize = 13;
    pub const PARAM_METER_SCALE: usize = 14;
    pub const PARAM_VEC_PERSISTENCE: usize = 15;
    pub const PARAM_VEC_THICKNESS: usize = 16;
    pub const PARAM_COLOUR: usize = 17;
    pub const PARAM_COUNT: usize = 18;

    pub const MODE_COUNT: usize = 6;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mode {
        Automatic = 0,
        Oscilloscope = 1,
        Spectrum = 2,
        Spectrogram = 3,
        PeakMeter = 4,
        Vectorscope = 5,
    }

    impl Mode {
        pub fn from_raw(v: i32) -> Self {
            match v.clamp(0, 5) {
                0 => Mode::Automatic,
                1 => Mode::Oscilloscope,
                2 => Mode::Spectrum,
                3 => Mode::Spectrogram,
                4 => Mode::PeakMeter,
                _ => Mode::Vectorscope,
            }
        }
        pub fn name(self) -> &'static str {
            match self {
                Mode::Automatic => "Auto",
                Mode::Oscilloscope => "Oscilloscope",
                Mode::Spectrum => "Spectrum",
                Mode::Spectrogram => "Spectrogram",
                Mode::PeakMeter => "Peak meter",
                Mode::Vectorscope => "Vectorscope",
            }
        }
    }

    pub fn mode_of(v: f32) -> Mode {
        Mode::from_raw((v * 5.0).round() as i32)
    }

    pub fn mode_value(m: Mode) -> f32 {
        m as i32 as f32 / 5.0
    }

    pub fn mode_name(m: Mode) -> &'static str {
        m.name()
    }

    /// Auto (FL): a tall narrow display shows the meter, a wide short one the oscilloscope, anything else the spectrum.
    pub fn resolve(m: Mode, width: i32, height: i32) -> Mode {
        if m != Mode::Automatic {
            return m;
        }
        if height > width * 3 / 2 {
            Mode::PeakMeter
        } else if width > height * 3 {
            Mode::Oscilloscope
        } else {
            Mode::Spectrum
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum MeterMode {
        Peak = 0,
        Ppm = 1,
        Rms = 2,
        Vu = 3,
        Lufs = 4,
    }

    impl MeterMode {
        pub fn from_raw(v: i32) -> Self {
            match v.clamp(0, 4) {
                0 => MeterMode::Peak,
                1 => MeterMode::Ppm,
                2 => MeterMode::Rms,
                3 => MeterMode::Vu,
                _ => MeterMode::Lufs,
            }
        }
        pub fn name(self) -> &'static str {
            match self {
                MeterMode::Peak => "Peak",
                MeterMode::Ppm => "PPM",
                MeterMode::Rms => "RMS",
                MeterMode::Vu => "VU",
                MeterMode::Lufs => "LUFS",
            }
        }
    }

    pub fn meter_mode_of(v: f32) -> MeterMode {
        MeterMode::from_raw((v * 4.0).round() as i32)
    }

    pub fn meter_mode_value(m: MeterMode) -> f32 {
        m as i32 as f32 / 4.0
    }

    pub fn meter_mode_name(m: MeterMode) -> &'static str {
        m.name()
    }

    pub fn gain_db(v: f32) -> f64 {
        (v as f64 * 2.0 - 1.0) * 24.0
    }
    pub fn window_ms(v: f32) -> f64 {
        2.0 * 250.0f64.powf(v as f64)
    }
    pub fn range_db(v: f32) -> f64 {
        30.0 + 90.0 * v as f64
    }
    pub fn fft_size(v: f32) -> i32 {
        1024 << ((v * 4.0).round() as i32).clamp(0, 4)
    }
    pub fn hold_seconds(v: f32) -> f64 {
        5.0 * v as f64
    }
    pub fn decay_db_per_second(v: f32) -> f64 {
        3.0 * 20.0f64.powf(v as f64)
    }
    pub fn meter_floor_db(v: f32) -> f64 {
        -24.0 - 72.0 * v as f64
    }
    pub fn spec_fall_db_per_frame(v: f32) -> f64 {
        0.5 + 11.5 * (v as f64) * (v as f64)
    }
    pub fn spectrogram_pixels_per_frame(v: f32) -> i32 {
        1 + ((v * 4.0) as i32).clamp(0, 3)
    }

    pub fn param_text(param: usize, v: f32) -> String {
        match param {
            PARAM_MODE => mode_of(v).name().to_string(),
            PARAM_GAIN => format!("{:+.1} dB", gain_db(v)),
            PARAM_HOLD | PARAM_OSC_SYNC => {
                if v >= 0.5 {
                    "on".to_string()
                } else {
                    "off".to_string()
                }
            }
            PARAM_OSC_WINDOW => format!("{:.0} ms", window_ms(v)),
            PARAM_SPEC_RANGE => format!("{:.0} dB", range_db(v)),
            PARAM_SPEC_RESOLUTION => format!("{} points", fft_size(v)),
            PARAM_METER_MODE => meter_mode_of(v).name().to_string(),
            PARAM_METER_HOLD => format!("{:.1} s", hold_seconds(v)),
            PARAM_METER_DECAY => format!("{:.0} dB/s", decay_db_per_second(v)),
            PARAM_METER_SCALE => format!("{:.0} dB", meter_floor_db(v)),
            PARAM_COLOUR => format!("{:.0}°", v * 360.0),
            _ => format!("{:.0}%", v * 100.0),
        }
    }

    /// FL's Wave Candy state: [title] [font] [font height: negative i32] [4 bytes] [mode: i32 0..=3].
    /// Sets params[mode]; false = not read.
    pub fn from_fl(s: &[u8], params: &mut [f32]) -> bool {
        fn printable(s: &[u8], at: usize, n: usize) -> bool {
            if n == 0 || at + n > s.len() {
                return false;
            }
            (0..n).all(|i| (0x20..=0x7e).contains(&s[at + i]))
        }
        let mut found = -1i32;
        let mut p = 0usize;
        while p + 2 < s.len() {
            let font = s[p] as usize;
            if font >= 3
                && font <= 40
                && printable(s, p + 1, font)
                && s.get(p + 1).map(|c| c.is_ascii_uppercase()).unwrap_or(false)
            {
                let at = p + 1 + font;
                if at + 12 <= s.len() {
                    let height = i32::from_le_bytes(s[at..at + 4].try_into().unwrap());
                    let mode = i32::from_le_bytes(s[at + 8..at + 12].try_into().unwrap());
                    if height >= -60 && height <= -6 && (0..=3).contains(&mode) {
                        found = mode; // (the last match: the display settings follow the controls)
                    }
                }
            }
            p += 1;
        }
        if found < 0 {
            return false;
        }
        // FL's "Spectrum" scrolls
        const MODES: [Mode; 4] = [Mode::Oscilloscope, Mode::Spectrogram, Mode::PeakMeter, Mode::Vectorscope];
        if !params.is_empty() {
            params[PARAM_MODE] = mode_value(MODES[found as usize]);
        }
        true
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The Visualizer's knobs
// ---------------------------------------------------------------------------------------------------------------

pub mod visualizer {
    pub const PARAM_SENSITIVITY: usize = 0;
    pub const PARAM_BEAT_THRESHOLD: usize = 1;
    pub const PARAM_HUE_SHIFT: usize = 2;
    pub const PARAM_BRIGHTNESS: usize = 3;
    pub const PARAM_ZOOM: usize = 4;
    pub const PARAM_SPEED: usize = 5;
    pub const PARAM_COUNT: usize = 6;

    pub fn param_text(param: usize, v: f32) -> String {
        match param {
            PARAM_SENSITIVITY => format!("{:+.0} dB", (v - 0.5) * 36.0),
            PARAM_HUE_SHIFT => format!("{:.0}°", v * 360.0),
            PARAM_ZOOM => format!("{:.2}x", 0.5 + v as f64),
            PARAM_SPEED => format!("{:.2}x", 4.0f64.powf(v as f64 * 2.0 - 1.0)),
            _ => format!("{:.0}%", v * 100.0),
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Scene
// ---------------------------------------------------------------------------------------------------------------

pub mod scene {
    use super::{atoi_prefix, atof_prefix};
    use std::collections::BTreeMap;

    pub const HEADER: &str = "LYNX visualizer 1";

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
    pub const LAYER_TYPE_COUNT: usize = 14;

    impl LayerType {
        pub fn from_raw(v: i32) -> Self {
            match v.clamp(0, 13) {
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
            }
        }
        pub fn name(self) -> &'static str {
            match self {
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
        pub fn id(self) -> &'static str {
            TYPE_IDS[self as usize]
        }
        pub fn is_shader_type(self) -> bool {
            (self as i32) >= LayerType::Canvas as i32
        }
        pub fn reads_below(self) -> bool {
            self == LayerType::Feedback || self == LayerType::Postprocess
        }
    }

    pub fn type_id(t: LayerType) -> &'static str {
        t.id()
    }
    pub fn type_name(t: LayerType) -> &'static str {
        t.name()
    }
    pub fn is_shader_type(t: LayerType) -> bool {
        t.is_shader_type()
    }
    pub fn reads_below(t: LayerType) -> bool {
        t.reads_below()
    }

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
    pub const BLEND_COUNT: usize = 8;

    impl Blend {
        pub fn from_raw(v: i32) -> Self {
            match v.clamp(0, 7) {
                0 => Blend::Normal,
                1 => Blend::Add,
                2 => Blend::Screen,
                3 => Blend::Multiply,
                4 => Blend::Overlay,
                5 => Blend::Difference,
                6 => Blend::Lighten,
                _ => Blend::Darken,
            }
        }
        pub fn id(self) -> &'static str {
            BLEND_IDS[self as usize]
        }
        pub fn name(self) -> &'static str {
            match self {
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
    }

    pub fn blend_id(b: Blend) -> &'static str {
        b.id()
    }
    pub fn blend_name(b: Blend) -> &'static str {
        b.name()
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Band {
        Level = 0,
        Bass = 1,
        Mid = 2,
        High = 3,
        Beat = 4,
    }
    pub const BAND_COUNT: usize = 5;

    impl Band {
        pub fn from_raw(v: i32) -> Self {
            match v.clamp(0, 4) {
                0 => Band::Level,
                1 => Band::Bass,
                2 => Band::Mid,
                3 => Band::High,
                _ => Band::Beat,
            }
        }
        pub fn name(self) -> &'static str {
            match self {
                Band::Level => "Level",
                Band::Bass => "Bass",
                Band::Mid => "Mids",
                Band::High => "Highs",
                Band::Beat => "Beat",
            }
        }
    }

    pub fn band_name(b: Band) -> &'static str {
        b.name()
    }

    const BAND_IDS: [&str; BAND_COUNT] = ["level", "bass", "mid", "high", "beat"];
    const TYPE_IDS: [&str; LAYER_TYPE_COUNT] = [
        "background", "bars", "circle", "waveform", "particles", "rings", "image", "text", "flash", "canvas", "terrain",
        "object3d", "feedback", "postprocess",
    ];
    const BLEND_IDS: [&str; BLEND_COUNT] = ["normal", "add", "screen", "multiply", "overlay", "difference", "lighten", "darken"];

    #[derive(Clone, Debug, PartialEq)]
    pub struct Layer {
        pub ty: LayerType,
        pub enabled: bool,
        pub colour_a: u32, // ARGB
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
                ty: LayerType::Bars,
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

    // shader-layer effect tables (id, shown name, knob hint)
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

    pub fn effect_count(t: LayerType) -> i32 {
        effects_of(t).len() as i32
    }
    pub fn effect_id(t: LayerType, effect: i32) -> &'static str {
        let e = effects_of(t);
        if e.is_empty() {
            ""
        } else {
            e[effect.clamp(0, e.len() as i32 - 1) as usize].id
        }
    }
    pub fn effect_name(t: LayerType, effect: i32) -> &'static str {
        let e = effects_of(t);
        if e.is_empty() {
            ""
        } else {
            e[effect.clamp(0, e.len() as i32 - 1) as usize].name
        }
    }
    pub fn effect_hint(t: LayerType, effect: i32) -> &'static str {
        let e = effects_of(t);
        if e.is_empty() {
            ""
        } else {
            e[effect.clamp(0, e.len() as i32 - 1) as usize].hint
        }
    }
    pub fn effect_index(t: LayerType, id: &str) -> i32 {
        effects_of(t).iter().position(|e| e.id == id).map(|i| i as i32).unwrap_or(-1)
    }

    fn escape(t: &str) -> String {
        let mut o = String::with_capacity(t.len());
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
        let mut o = String::with_capacity(t.len());
        let mut chars = t.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => o.push('\n'),
                    Some(other) => o.push(other),
                    None => o.push('\\'),
                }
            } else {
                o.push(c);
            }
        }
        o
    }

    pub fn write(s: &Scene) -> String {
        let mut o = String::new();
        o.push_str(HEADER);
        o.push('\n');
        o.push_str("name=");
        o.push_str(&escape(&s.name));
        o.push_str(&format!("\nsize={}x{}\nfps={}\n", s.width, s.height, s.fps));
        for l in &s.layers {
            o.push_str(&format!("layer={}\n", type_id(l.ty)));
            o.push_str(&format!("enabled={}\n", if l.enabled { 1 } else { 0 }));
            o.push_str(&format!("colourA={:08x}\ncolourB={:08x}\n", l.colour_a, l.colour_b));
            o.push_str(&format!(
                "opacity={}\nx={}\ny={}\nsize={}\nreact={}\n",
                l.opacity, l.x, l.y, l.size, l.react
            ));
            o.push_str(&format!(
                "band={}\nspeed={}\namount={}\ncount={}\n",
                BAND_IDS[l.band as usize], l.speed, l.amount, l.count
            ));
            o.push_str(&format!("mirror={}\nadditive={}\n", if l.mirror { 1 } else { 0 }, if l.additive { 1 } else { 0 }));
            if !l.text.is_empty() {
                o.push_str(&format!("text={}\n", escape(&l.text)));
            }
            if !l.path.is_empty() {
                o.push_str(&format!("path={}\n", escape(&l.path)));
            }
            if is_shader_type(l.ty) {
                o.push_str(&format!("effect={}\n", effect_id(l.ty, l.effect)));
            }
            if l.blend != Blend::Normal {
                o.push_str(&format!("blend={}\n", blend_id(l.blend)));
            }
        }
        o
    }

    fn parse_num(v: &str, lo: f32, hi: f32) -> f32 {
        let f = atof_prefix(v) as f32;
        (if f.is_finite() { f } else { 0.0 }).clamp(lo, hi)
    }

    fn strtoul_hex(v: &str) -> u32 {
        let mut acc: u64 = 0;
        let mut any = false;
        // C strtoul with base 16 takes an optional 0x / 0X prefix
        let t = v.trim_start();
        let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
        for c in t.chars() {
            match c.to_digit(16) {
                Some(d) => {
                    acc = acc.wrapping_mul(16).wrapping_add(d as u64);
                    any = true;
                }
                None => break,
            }
        }
        if any {
            acc as u32
        } else {
            0
        }
    }

    pub fn parse(text: &str) -> Option<Scene> {
        let mut lines = text.lines();
        let first = lines.next()?;
        if !first.starts_with("LYNX visualizer") {
            return None;
        }
        let mut s = Scene::default();
        let mut current: Option<usize> = None;
        for line in lines {
            let Some(eq) = line.find('=') else {
                continue;
            };
            let (key, value) = (&line[..eq], &line[eq + 1..]);
            if key == "layer" {
                let mut layer = Layer::default();
                for t in 0..LAYER_TYPE_COUNT {
                    if value == TYPE_IDS[t] {
                        layer.ty = LayerType::from_raw(t as i32);
                    }
                }
                s.layers.push(layer);
                current = Some(s.layers.len() - 1);
                continue;
            }
            let Some(idx) = current else {
                match key {
                    "name" => s.name = unescape(value),
                    "size" => {
                        // sscanf "%dx%d"
                        let parts: Vec<&str> = value.splitn(2, 'x').collect();
                        if parts.len() == 2 {
                            let w = atoi_prefix(parts[0]);
                            let h = atoi_prefix(parts[1]);
                            // sscanf needs both conversions to succeed
                            let digit = |p: &str| p.trim_start().chars().next().map(|c| c.is_ascii_digit() || c == '+' || c == '-').unwrap_or(false);
                            if digit(parts[0]) && digit(parts[1]) && w >= 16 && h >= 16 && w <= 7680 && h <= 4320 {
                                s.width = w & !1;
                                s.height = h & !1;
                            }
                        }
                    }
                    "fps" => s.fps = atoi_prefix(value).clamp(1, 120),
                    _ => {}
                }
                continue;
            };
            let l = &mut s.layers[idx];
            match key {
                "enabled" => l.enabled = value != "0",
                "colourA" => l.colour_a = strtoul_hex(value),
                "colourB" => l.colour_b = strtoul_hex(value),
                "opacity" => l.opacity = parse_num(value, 0.0, 1.0),
                "x" => l.x = parse_num(value, -1.0, 2.0),
                "y" => l.y = parse_num(value, -1.0, 2.0),
                "size" => l.size = parse_num(value, 0.0, 1.0),
                "react" => l.react = parse_num(value, 0.0, 1.0),
                "speed" => l.speed = parse_num(value, 0.0, 1.0),
                "amount" => l.amount = parse_num(value, 0.0, 1.0),
                "count" => l.count = atoi_prefix(value).clamp(1, 512),
                "mirror" => l.mirror = value != "0",
                "additive" => l.additive = value != "0",
                "band" => {
                    for b in 0..BAND_COUNT {
                        if value == BAND_IDS[b] {
                            l.band = Band::from_raw(b as i32);
                        }
                    }
                }
                "text" => l.text = unescape(value),
                "path" => l.path = unescape(value),
                "effect" => l.effect = effect_index(l.ty, value).max(0),
                "blend" => {
                    for b in 0..BLEND_COUNT {
                        if value == BLEND_IDS[b] {
                            l.blend = Blend::from_raw(b as i32);
                        }
                    }
                }
                _ => {}
            }
        }
        Some(s)
    }

    pub fn to_state(s: &Scene) -> Vec<u8> {
        write(s).into_bytes()
    }

    pub fn from_state(state: &[u8]) -> Option<Scene> {
        parse(std::str::from_utf8(state).ok()?)
    }

    // HSV (0..1 each) to ARGB
    fn hsv_argb(h: f32, s: f32, v: f32, alpha: f32) -> u32 {
        let h = h - h.floor();
        let s = s.clamp(0.0, 1.0);
        let v = v.clamp(0.0, 1.0);
        let i = ((h * 6.0) as i32) % 6;
        let f = h * 6.0 - (h * 6.0).floor();
        let pp = v * (1.0 - s);
        let q = v * (1.0 - f * s);
        let t = v * (1.0 - (1.0 - f) * s);
        let (r, g, b) = match i {
            0 => (v, t, pp),
            1 => (q, v, pp),
            2 => (pp, v, t),
            3 => (pp, q, v),
            4 => (t, pp, v),
            _ => (v, pp, q),
        };
        let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
        (byte(alpha) << 24) | (byte(r) << 16) | (byte(g) << 8) | byte(b)
    }

    fn make_layer(ty: LayerType, a: u32, b: u32, x: f32, y: f32, size: f32, band: Band, react: f32) -> Layer {
        let mut l = Layer::default();
        l.ty = ty;
        l.colour_a = a;
        l.colour_b = b;
        l.x = x;
        l.y = y;
        l.size = size;
        l.band = band;
        l.react = react;
        l
    }

    /// A shader layer with the settings that suit its effect.
    pub fn shader_layer(ty: LayerType, effect: i32) -> Layer {
        let mut l = Layer::default();
        l.ty = ty;
        l.effect = effect.clamp(0, (effect_count(ty) - 1).max(0));
        l.band = Band::Bass;
        l.react = 0.5;
        l.size = 0.5;
        l.amount = 0.5;
        l.speed = 0.3;
        l.count = 48;
        let id = effect_id(ty, l.effect);
        let colours = |l: &mut Layer, a: u32, b: u32| {
            l.colour_a = a;
            l.colour_b = b;
        };
        match ty {
            LayerType::Canvas => {
                if id == "plasma" {
                    colours(&mut l, 0xff2a0a6a, 0xffff3070);
                } else if id == "tunnel" {
                    colours(&mut l, 0xff101030, 0xffff3048);
                    l.speed = 0.4;
                    l.amount = 0.3;
                } else if id == "cells" {
                    colours(&mut l, 0xff0a1830, 0xff40c0ff);
                } else if id == "kaleido" {
                    colours(&mut l, 0xffff3048, 0xff3060ff);
                    l.amount = 0.4;
                } else if id == "clouds" {
                    colours(&mut l, 0xff20307a, 0xffc060ff);
                    l.speed = 0.2;
                } else if id == "warp" {
                    colours(&mut l, 0xffffffff, 0xff6aa8ff);
                    l.blend = Blend::Add;
                    l.size = 0.3;
                    l.speed = 0.5;
                } else if id == "electric" {
                    colours(&mut l, 0xffffffff, 0xff40a0ff);
                    l.blend = Blend::Add;
                    l.size = 0.3;
                    l.count = 36;
                    l.band = Band::Beat;
                } else if id == "rays" {
                    colours(&mut l, 0xffffb030, 0xffff3048);
                    l.blend = Blend::Add;
                    l.size = 0.3;
                }
            }
            LayerType::Terrain => {
                if id == "mountains" {
                    colours(&mut l, 0xffff3048, 0xff6a2cff);
                    l.count = 40;
                    l.amount = 0.4;
                    l.react = 0.6;
                } else if id == "hills" {
                    colours(&mut l, 0xff406080, 0xffd08060);
                    l.size = 0.4;
                    l.amount = 0.3;
                } else {
                    colours(&mut l, 0xffff2d95, 0xff6a2cff);
                    l.size = 0.35;
                    l.amount = 0.4;
                    l.speed = 0.4;
                }
            }
            LayerType::Object3d => {
                if id == "blob" {
                    colours(&mut l, 0xff3060ff, 0xffff3048);
                    l.size = 0.4;
                } else if id == "torus" {
                    colours(&mut l, 0xffff3048, 0xffffb000);
                    l.size = 0.35;
                    l.amount = 0.3;
                } else if id == "cubes" {
                    colours(&mut l, 0xff20c0ff, 0xffff3048);
                    l.amount = 0.3;
                    l.react = 0.6;
                    l.speed = 0.2;
                } else {
                    colours(&mut l, 0xffff3048, 0xff40c0ff);
                    l.size = 0.3;
                    l.amount = 0.2;
                    l.band = Band::Level;
                }
            }
            LayerType::Feedback => {
                colours(&mut l, 0xffffffff, 0xffffffff);
                l.size = 0.3;
                l.amount = 0.6;
                if id == "spin" {
                    l.speed = 0.6;
                }
                if id == "kaleido" {
                    l.count = 24;
                }
            }
            LayerType::Postprocess => {
                colours(&mut l, 0xffffffff, 0xffffffff);
                match id {
                    "bloom" => {
                        l.amount = 0.35;
                        l.count = 128;
                    }
                    "blur" => {
                        l.size = 0.3;
                        l.react = 0.0;
                    }
                    "rgbshift" => {
                        l.amount = 0.2;
                        l.react = 0.6;
                        l.band = Band::Beat;
                    }
                    "pixelate" => l.size = 0.2,
                    "dots" => {
                        l.size = 0.3;
                        l.amount = 0.6;
                    }
                    "scanlines" => {
                        l.size = 0.3;
                        l.amount = 0.4;
                    }
                    "vignette" => l.amount = 0.7,
                    "color" => {
                        l.amount = 0.33;
                        l.speed = 0.0;
                    }
                    "mirror" => l.count = 1,
                    "shake" | "glitch" | "invert" => {
                        l.band = Band::Beat;
                        l.react = 0.7;
                        l.amount = if id == "glitch" { 0.3 } else { 0.5 };
                    }
                    "grain" => l.amount = 0.3,
                    _ => {}
                }
            }
            _ => {}
        }
        l
    }

    /// LYNX's built-in scenes, in menu order.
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
        // GPU scenes (round 165e): shader layers; without OpenGL they are drawn simplified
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

    /// LYNX's default scene (the first built-in preset).
    pub fn default_scene() -> Scene {
        presets().into_iter().next().unwrap_or_default()
    }

    // FL's ZGameEditor Visualizer state (an INI text): its layers' effects mapped to the closest LYNX layers.
    pub fn from_zge(state: &[u8], unmapped: Option<&mut Vec<String>>) -> Option<Scene> {
        let all = String::from_utf8_lossy(state);
        let start = all.find("[General]")?;
        type Ini = BTreeMap<String, BTreeMap<String, String>>;
        let mut ini: Ini = BTreeMap::new();
        {
            let mut section = String::new();
            for raw_line in all[start..].lines() {
                let line = raw_line.trim_end_matches(['\r', '\0']);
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
        }
        let kv = |ini: &Ini, sec: &str, key: &str| -> String {
            ini.get(sec).and_then(|m| m.get(key)).cloned().unwrap_or_default()
        };

        let mut s = Scene::default();
        s.name = "ZGameEditor Visualizer".to_string();
        if ini.contains_key("Video export") {
            let w = atoi_prefix(&kv(&ini, "Video export", "VideoW"));
            let h = atoi_prefix(&kv(&ini, "Video export", "VideoH"));
            if (160..=7680).contains(&w) && (120..=4320).contains(&h) {
                s.width = w & !1;
                s.height = h & !1;
            }
            let fps = atoi_prefix(&kv(&ini, "Video export", "VideoRenderFps"));
            if fps > 0 && fps <= 120 {
                s.fps = fps;
            }
        }

        // the user's text lines ("a","b" or a bare value) and image files
        let list = |v: &str| -> Vec<String> {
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
        };
        let mut text = String::new();
        let user_text = ini.get("UserContent").and_then(|m| m.get("Text").cloned());
        if let Some(v) = user_text {
            for line in list(&v) {
                if line != "This is the default text." {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&line);
                }
            }
        }
        let mut images: Vec<String> = Vec::new();
        let user_images = ini.get("UserContent").and_then(|m| m.get("Images").cloned());
        if let Some(v) = user_images {
            for path in list(&v) {
                if !path.contains(']') && !path.is_empty() {
                    images.push(path);
                }
            }
        }

        // the layers in FL's drawing order
        let mut order: Vec<i32> = Vec::new();
        {
            let count = if ini.get("General").map(|g| g.contains_key("LayerCount")).unwrap_or(false) {
                atoi_prefix(&kv(&ini, "General", "LayerCount"))
            } else {
                0
            };
            let lo = ini.get("General").and_then(|g| g.get("LayerOrder").cloned());
            if let Some(v) = lo {
                for x in list(&v) {
                    order.push(atoi_prefix(&x));
                }
            }
            if order.is_empty() {
                for i in 0..count {
                    order.push(i);
                }
            }
        }

        let mut unmapped_list: Vec<String> = Vec::new();
        for index in order {
            let Some(sec) = ini.get(&format!("AppSet{index}")) else {
                continue;
            };
            let app = sec.get("App").cloned().unwrap_or_default();
            if app.is_empty() || app == "(none)" || sec.get("Enabled").map(|v| v.as_str()) == Some("0") {
                continue;
            }
            // the effect's parameters (0..1)
            let fv = sec.get("FParamValues").cloned().unwrap_or_default();
            let p: Vec<f32> = if fv.is_empty() {
                Vec::new()
            } else {
                let mut parts: Vec<f32> = fv.split(',').map(|x| atof_prefix(x) as f32).collect();
                if fv.ends_with(',') {
                    parts.pop();
                }
                parts
            };
            let param = |i: usize, fallback: f32| -> f32 {
                match p.get(i) {
                    Some(&v) if v.is_finite() => v,
                    _ => fallback,
                }
            };
            // most ZGE effects start with Alpha, Hue, Saturation, Lightness
            let zge_colour = |at: usize| -> u32 {
                let alpha = 1.0 - param(at, 0.0).clamp(0.0, 1.0);
                hsv_argb(param(at + 1, 0.0), param(at + 2, 0.0), 1.0 - param(at + 3, 0.0).clamp(0.0, 1.0), alpha)
            };
            let shader = |t: LayerType, id: &str| shader_layer(t, effect_index(t, id).max(0));
            let name_at = app.rfind(['\\', '.']).map(|i| &app[i + 1..]).unwrap_or(&app);
            let name = name_at.to_string();
            let named = |words: &[&str]| words.iter().any(|w| name.contains(w));
            let has = |word: &str| app.contains(word);

            let mut l = Layer::default();
            let mut ok = true;
            if has("SolidColor") {
                let c = zge_colour(0);
                if (c >> 24) < 8 {
                    continue; // a transparent colour draws nothing
                }
                l = make_layer(LayerType::Background, c | 0xff000000, c | 0xff000000, 0.5, 0.5, 0.5, Band::Bass, 0.0);
                l.opacity = (c >> 24) as f32 / 255.0;
            } else if has("FourCornerGradient") {
                l = make_layer(
                    LayerType::Background,
                    hsv_argb(param(2, 0.0), param(3, 0.0), param(4, 0.2), 1.0),
                    hsv_argb(param(11, 0.0), param(12, 0.0), param(13, 0.1), 1.0),
                    0.5,
                    0.5,
                    0.5,
                    Band::Bass,
                    0.1,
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
            } else if has("WaveSimple")
                || has("StereoWaveForm")
                || has("JoyDividers")
                || has("Oscilloscope")
                || has("Youlean Waveform")
                || has("VectorScope")
            {
                l = make_layer(LayerType::Waveform, 0xffffffff, 0xffffffff, 0.5, 0.5, 0.3, Band::Level, 0.5);
            } else if has("Peak Effects\\") || has("HUD Graph Linear") {
                l = make_layer(LayerType::Bars, 0xffff2d55, 0xff7a3cff, 0.5, 0.85, 0.5, Band::Level, 0.8);
                l.count = 64;
                if has("Peak Effects\\Linear") && p.len() >= 8 {
                    let c = zge_colour(0);
                    l.colour_a = c | 0xff000000;
                    l.opacity = (c >> 24) as f32 / 255.0;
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
                    l.opacity = ((c >> 24) as f32 / 255.0).max(0.05);
                    l.x = param(5, 0.5);
                    l.y = 1.0 - param(6, 0.5);
                }
            } else if has("Image effects\\") || has("HUD Image") {
                l = make_layer(LayerType::Image, 0xffffffff, 0xffffffff, 0.5, 0.5, 0.6, Band::Beat, 0.2);
                let image_index = sec.get("ImageIndex").map(|v| atoi_prefix(v)).unwrap_or(0);
                if image_index >= 0 && (image_index as usize) < images.len() {
                    l.path = images[image_index as usize].clone();
                } else {
                    ok = false; // one of FL's own pictures: not ours to copy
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
                    if named(&["Kaleido"]) {
                        "kaleido"
                    } else if named(&["WormHole"]) {
                        "spin"
                    } else if named(&["WarpBack"]) {
                        "warp"
                    } else if named(&["BoxedIn"]) {
                        "echo"
                    } else {
                        "zoom"
                    },
                );
            } else if has("FrameBlur") {
                l = shader(LayerType::Feedback, "echo");
            } else if has("Bloom") || has("Blooming") || has("Starburst") || has("Whitehole") {
                l = shader(LayerType::Postprocess, "bloom");
                if has("Youlean Bloom") && p.len() >= 5 {
                    l.amount = param(0, 0.35).clamp(0.0, 1.0);
                    l.count = (((0.85 - param(1, 0.3).clamp(0.0, 0.95)) / 0.8) * 512.0).round().clamp(1.0, 512.0) as i32;
                    l.size = param(2, 0.5).clamp(0.0, 1.0);
                    l.opacity = param(4, 1.0).clamp(0.0, 1.0);
                } else if has("Blooming") && p.len() >= 8 {
                    l.amount = param(7, 0.35).clamp(0.0, 1.0);
                }
            } else if has("AudioShake") || has("Audio Shake") || has("Handheld") {
                l = shader(LayerType::Postprocess, "shake");
            } else if has("Youlean Blur")
                || has("Motion Blur")
                || has("Postprocess\\Blur")
                || has("Linear Blur")
                || has("Smudge")
                || has("Watercolor")
                || has("Raindrops")
            {
                l = shader(LayerType::Postprocess, "blur");
                if !p.is_empty() {
                    l.size = param(0, 0.3).clamp(0.0, 1.0);
                }
            } else if has("Color Correction")
                || has("Color Shaper")
                || has("Fast HSV")
                || has("Luminosity")
                || has("ColorCyclePalette")
            {
                l = shader(LayerType::Postprocess, "color");
                if has("Youlean Color Correction") && p.len() >= 5 {
                    l.amount = ((param(2, 0.5) * 2.0 - 0.5) / 1.5).clamp(0.0, 1.0); // contrast (0.5 = as is)
                    l.size = param(4, 0.5).clamp(0.0, 1.0); // saturation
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
            if !ok {
                unmapped_list.push(app.clone());
                continue;
            }
            s.layers.push(l);
        }
        if let Some(u) = unmapped {
            u.extend(unmapped_list);
        }
        // nothing that draws (only effects without a counterpart): LYNX's default scene, so the slot still shows the music
        let draws = s.layers.iter().any(|l| l.ty != LayerType::Background && !l.ty.reads_below());
        if !draws {
            let mut fallback = default_scene();
            fallback.width = s.width;
            fallback.height = s.height;
            fallback.fps = s.fps;
            fallback.name = s.name;
            // (the project's feedback / post-process layers stay, over LYNX's scene)
            for l in &s.layers {
                if l.ty.reads_below() {
                    fallback.layers.push(l.clone());
                }
            }
            return Some(fallback);
        }
        if s.layers.first().map(|l| l.ty) != Some(LayerType::Background) {
            s.layers.insert(
                0,
                make_layer(LayerType::Background, 0xff000000, 0xff000000, 0.5, 0.5, 0.5, Band::Bass, 0.0),
            );
        }
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::scene::*;
    use super::visualizer;
    use super::wavecandy::*;
    use lynx_core::song::mixer::EffectKind;

    // Derived from tests/Visual164Tests.inc (visual164_wave_candy_params_and_fl_state), pure parts
    #[test]
    fn wave_candy_params_and_fl_state() {
        for m in 0..MODE_COUNT {
            assert_eq!(mode_of(mode_value(Mode::from_raw(m as i32))), Mode::from_raw(m as i32));
        }
        assert_eq!(resolve(Mode::Automatic, 80, 400), Mode::PeakMeter);
        assert_eq!(resolve(Mode::Automatic, 900, 120), Mode::Oscilloscope);
        assert_eq!(resolve(Mode::Automatic, 600, 400), Mode::Spectrum);
        assert_eq!(resolve(Mode::Vectorscope, 80, 400), Mode::Vectorscope);
        assert_eq!(param_text(PARAM_MODE, mode_value(Mode::Spectrogram)), "Spectrogram");
        assert_eq!(param_text(PARAM_GAIN, 0.5), "+0.0 dB");
        assert_eq!(param_text(PARAM_SPEC_RESOLUTION, 0.5), "4096 points");
        assert_eq!(param_text(PARAM_METER_MODE, meter_mode_value(MeterMode::Lufs)), "LUFS");
        assert!((window_ms(0.0) - 2.0).abs() < 1e-6 && (window_ms(1.0) - 500.0).abs() < 1e-6);
        assert_eq!(fft_size(0.0), 1024);
        assert_eq!(fft_size(1.0), 16384);
        assert_eq!(visualizer::param_text(visualizer::PARAM_SENSITIVITY, 0.5), "+0 dB");
        assert_eq!(visualizer::param_text(visualizer::PARAM_ZOOM, 0.5), "1.00x");
        assert_eq!(visualizer::param_text(visualizer::PARAM_SPEED, 0.5), "1.00x");

        // FL's state: [title] [font] [height < 0] [4 bytes] [mode]
        let fl_state = |title: &str, mode: i32| -> Vec<u8> {
            let mut s = vec![0u8; 40];
            s.push(title.len() as u8);
            s.extend_from_slice(title.as_bytes());
            let font = "Trebuchet MS";
            s.push(font.len() as u8);
            s.extend_from_slice(font.as_bytes());
            s.extend([0xf1, 0xff, 0xff, 0xff, 0x01, 0x02, 0x6e, 0x02]);
            s.extend(mode.to_le_bytes());
            s.resize(s.len() + 60, 0);
            s
        };
        let modes = [
            (0, Mode::Oscilloscope),
            (1, Mode::Spectrogram),
            (2, Mode::PeakMeter),
            (3, Mode::Vectorscope),
        ];
        for (fl_mode, mode) in modes {
            let mut params = [0.0f32; PARAM_COUNT];
            assert!(from_fl(&fl_state("Wave Candy", fl_mode), &mut params));
            assert_eq!(mode_of(params[0]), mode);
            let made = crate::fl_effects::effect_from_fl("Wave Candy", &fl_state("Meter", fl_mode), 120.0).expect("slot");
            assert_eq!(made.kind, EffectKind::WaveCandy);
            assert_eq!(mode_of(made.params[0]), mode);
        }
        let mut params = [0.0f32; PARAM_COUNT];
        assert!(!from_fl(&vec![0u8; 200], &mut params));
        assert_eq!(crate::fl_effects::effect_for_fl_plugin("Wave Candy"), Some(EffectKind::WaveCandy));
        assert_eq!(crate::fl_effects::effect_for_fl_plugin("ZGameEditor Visualizer"), Some(EffectKind::Visualizer));
        assert_eq!(crate::fl_effects::fl_plugins_for_effect(EffectKind::WaveCandy), vec!["Wave Candy".to_string()]);

        // round 167f: the legacy meters keep their view as Wave Candy slots
        let db = crate::fl_effects::effect_from_fl("Fruity dB Meter", &[], 120.0).expect("db meter slot");
        assert_eq!(db.kind, EffectKind::WaveCandy);
        assert_eq!(mode_of(db.params[0]), Mode::PeakMeter);
        let spec = crate::fl_effects::effect_from_fl("Fruity Spectroman", &[], 120.0).expect("spectroman slot");
        assert_eq!(spec.kind, EffectKind::WaveCandy);
        assert_eq!(mode_of(spec.params[0]), Mode::Spectrum);
    }

    // Derived from tests/Visual164Tests.inc (visual164_scene_text_round_trip) and
    // tests/Visual165Tests.inc (visual165_shader_layers_round_trip), pure parts
    #[test]
    fn scene_round_trips() {
        // the default scene (presets().front() in the C++) round-trips and starts with a background
        let preset = default_scene();
        assert_eq!(parse(&write(&preset)), Some(preset.clone()));
        assert!(!preset.layers.is_empty() && preset.layers[0].ty == LayerType::Background);

        let mut s = Scene::default();
        s.name = "Mine\nline 2".to_string();
        s.width = 1080;
        s.height = 1920;
        s.fps = 60;
        let mut t = Layer::default();
        t.ty = LayerType::Text;
        t.text = "Hello\nWorld \\ back".to_string();
        t.path = "C:\\pics\\logo.png".to_string();
        t.colour_a = 0x80112233;
        t.band = Band::High;
        t.count = 7;
        t.mirror = true;
        s.layers.push(t);
        assert_eq!(from_state(&to_state(&s)), Some(s.clone()));
        assert!(parse("not a scene").is_none());

        // out-of-range values are clamped
        let odd = parse("LYNX visualizer 1\nsize=99999x3\nfps=500\nlayer=bars\nsize=7\ncount=100000\nopacity=-2\n").expect("odd");
        assert_eq!(odd.width, 1920);
        assert_eq!(odd.fps, 120);
        assert_eq!(odd.layers.len(), 1);
        assert_eq!(odd.layers[0].size, 1.0);
        assert_eq!(odd.layers[0].count, 512);
        assert_eq!(odd.layers[0].opacity, 0.0);

        // every shader type has effects with unique ids; the 2D types none
        for t in 0..LAYER_TYPE_COUNT {
            let ty = LayerType::from_raw(t as i32);
            assert_eq!(is_shader_type(ty), effect_count(ty) > 0);
            let mut ids = std::collections::BTreeSet::new();
            for e in 0..effect_count(ty) {
                assert!(ids.insert(effect_id(ty, e)));
                assert_eq!(effect_index(ty, effect_id(ty, e)), e);
                assert!(effect_name(ty, e).len() > 2 && effect_hint(ty, e).len() > 2);
                // the Add menu's layer: that effect, saved and read back unchanged
                let mut sc = Scene::default();
                let layer = shader_layer(ty, e);
                assert_eq!(layer.ty, ty);
                assert_eq!(layer.effect, e);
                sc.layers.push(layer);
                assert_eq!(parse(&write(&sc)), Some(sc));
            }
            assert_eq!(effect_index(ty, "no such effect"), -1);
        }
        assert!(reads_below(LayerType::Feedback) && reads_below(LayerType::Postprocess) && !reads_below(LayerType::Canvas));

        // blend modes are saved by id; unknown values keep Normal
        let mut s = Scene::default();
        for b in 0..BLEND_COUNT {
            let mut l = Layer::default();
            l.ty = LayerType::Bars;
            l.blend = Blend::from_raw(b as i32);
            s.layers.push(l);
        }
        assert_eq!(parse(&write(&s)), Some(s));
        let odd = parse("LYNX visualizer 1\nlayer=postprocess\neffect=nonsense\nblend=weird\n").expect("odd blend");
        assert_eq!(odd.layers.len(), 1);
        assert_eq!(odd.layers[0].effect, 0);
        assert_eq!(odd.layers[0].blend, Blend::Normal);
        // a 0.1.19 scene (no effect / blend keys) reads as before
        let old = parse("LYNX visualizer 1\nlayer=bars\ncount=32\n").expect("old scene");
        assert_eq!(old.layers[0].blend, Blend::Normal);
        assert_eq!(old.layers[0].effect, 0);
    }

    // Derived from VisualFx.cpp scene::parse: each numeric layer field clamps to its own
    // range, and colours read as hex (0 when not hex).
    #[test]
    fn scene_number_and_colour_clamps() {
        let s = parse("LYNX visualizer 1\nlayer=bars\nx=-9\ny=9\nsize=-1\nreact=2\nspeed=-1\namount=2\ncolourA=0x11223344\ncolourB=nope\n")
            .expect("numbers");
        let l = &s.layers[0];
        assert_eq!((l.x, l.y), (-1.0, 2.0));
        assert_eq!((l.size, l.react, l.speed, l.amount), (0.0, 1.0, 0.0, 1.0));
        assert_eq!((l.colour_a, l.colour_b), (0x11223344, 0));
    }

    // Derived from VisualFx.cpp fromZge: a LayerOrder entry with no AppSet is skipped,
    // a non-numeric entry reads as 0, and 121 fps is out of range.
    #[test]
    fn zge_order_with_missing_appset() {
        let ini = "[General]\r\nLayerOrder=9,x\r\n\
                   [AppSet0]\r\nApp=Peak Effects\\Linear\r\nEnabled=1\r\n\
                   [Video export]\r\nVideoW=160\r\nVideoH=120\r\nVideoRenderFps=121\r\n";
        let s = from_zge(ini.as_bytes(), None).expect("zge order");
        assert_eq!((s.width, s.height), (160, 120));
        assert_eq!(s.fps, default_scene().fps); // 121 is not taken
        assert_eq!(s.layers.len(), 2); // added background + bars
        assert_eq!(s.layers[1].ty, LayerType::Bars);
    }

    // Derived from VisualFx.cpp fromZge: a fully transparent colour draws nothing, an
    // image index without a user image is unmapped, odd video sizes are evened, and text
    // without UserContent is LYNX SHARE.
    #[test]
    fn zge_skips_and_defaults() {
        let ini = "[General]\nLayerCount=3\nLayerOrder=1,2,0\n\
                   [AppSet0]\nApp=Background\\SolidColor\nFParamValues=1,0,0,0\nEnabled=1\n\
                   [AppSet1]\nApp=Image effects\\Image\nImageIndex=99\nEnabled=1\n\
                   [AppSet2]\nApp=Text\\TextTrueType\nEnabled=1\n\
                   [Video export]\nVideoW=641\nVideoH=481\nVideoRenderFps=60\n";
        let mut unmapped: Vec<String> = Vec::new();
        let s = from_zge(ini.as_bytes(), Some(&mut unmapped)).expect("zge skips");
        assert_eq!((s.width, s.height, s.fps), (640, 480, 60));
        assert_eq!(s.layers.len(), 2); // added background + text
        assert_eq!(s.layers[1].text, "LYNX SHARE");
        assert_eq!(unmapped, vec!["Image effects\\Image".to_string()]);
    }

    // Derived from VisualFx.cpp fromZge's list(): doubled quotes inside a quoted
    // field, commas outside quotes, empty entries and a trailing comma.
    #[test]
    fn zge_user_content_list_quirks() {
        let ini = "[General]\nLayerCount=2\n\
                   [AppSet0]\nApp=Text\\TextTrueType\nEnabled=1\n\
                   [AppSet1]\nApp=Image effects\\Image\nImageIndex=1\nEnabled=1\n\
                   [UserContent]\nText=\"a\"\"b\",\"c,d\",,\"e\"\nImages=\"p q.png\", a.png,\n";
        let s = from_zge(ini.as_bytes(), None).expect("zge lists");
        assert_eq!(s.layers.len(), 3); // added background, text, image
        assert_eq!(s.layers[1].text, "a\"b\nc,d\n\ne");
        assert_eq!(s.layers[2].path, " a.png"); // the second image keeps its leading space
    }

    // Derived from VisualFx.cpp's paramText switches: every remaining Wave Candy and
    // Visualizer branch.
    #[test]
    fn param_text_branches() {
        assert_eq!(param_text(PARAM_HOLD, 1.0), "on");
        assert_eq!(param_text(PARAM_OSC_SYNC, 0.0), "off");
        assert_eq!(param_text(PARAM_OSC_WINDOW, 0.0), "2 ms");
        assert_eq!(param_text(PARAM_SPEC_RANGE, 0.0), "30 dB");
        assert_eq!(param_text(PARAM_METER_HOLD, 0.0), "0.0 s");
        assert_eq!(param_text(PARAM_METER_DECAY, 0.0), "3 dB/s");
        assert_eq!(param_text(PARAM_METER_SCALE, 0.0), "-24 dB");
        assert_eq!(param_text(PARAM_COLOUR, 0.5), "180°");
        assert_eq!(param_text(PARAM_SPEC_SPEED, 0.25), "25%"); // the fallback
        assert_eq!(visualizer::param_text(visualizer::PARAM_HUE_SHIFT, 0.5), "180°");
        assert_eq!(visualizer::param_text(visualizer::PARAM_BRIGHTNESS, 0.25), "25%");
        assert_eq!(visualizer::param_text(visualizer::PARAM_BEAT_THRESHOLD, 0.5), "50%");
    }

    // Derived from VisualFx.cpp wavecandy::fromFl: it scans every record and the last valid
    // display setting wins; a height outside -60…-6 is ignored.
    #[test]
    fn wave_candy_from_fl_takes_the_last_valid_record() {
        let record = |title: &str, mode: i32, height: i32| {
            let mut s = vec![0u8; 40];
            s.push(title.len() as u8);
            s.extend_from_slice(title.as_bytes());
            let font = "Trebuchet MS";
            s.push(font.len() as u8);
            s.extend_from_slice(font.as_bytes());
            s.extend_from_slice(&height.to_le_bytes());
            s.extend_from_slice(&[1, 2, 0x6e, 2]);
            s.extend_from_slice(&mode.to_le_bytes());
            s.resize(s.len() + 60, 0);
            s
        };
        let mut params = [0.0f32; PARAM_COUNT];
        let mut two = record("Wave Candy", 0, -20);
        two.extend_from_slice(&record("Meter", 2, -10));
        assert!(from_fl(&two, &mut params));
        assert_eq!(mode_of(params[0]), Mode::PeakMeter);

        let mut bad_then_good = record("Wave Candy", 0, -100); // height too large
        bad_then_good.extend_from_slice(&record("Ok", 3, -6));
        assert!(from_fl(&bad_then_good, &mut params));
        assert_eq!(mode_of(params[0]), Mode::Vectorscope);
    }

    // Derived from tests/Visual164Tests.inc (visual164_scene_text_round_trip) and
    // tests/Visual165Tests.inc (visual165_shader_layers_round_trip): the built-in preset list.
    #[test]
    fn built_in_presets() {
        let list = presets();
        let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Neon bars",
                "Pulse circle",
                "Starfield",
                "Title card",
                "Scope",
                "Retro road",
                "Spectrum mountains",
                "Reactive sphere",
                "Kaleido feedback",
                "Plasma tunnel",
                "Cube city",
                "Electric storm",
                "Neon CRT",
            ]
        );
        for preset in &list {
            assert_eq!(parse(&write(preset)), Some(preset.clone()));
            assert!(!preset.layers.is_empty() && preset.layers[0].ty == LayerType::Background);
        }
        // the built-in GPU scenes: each has a shader layer
        let gpu_scenes = list
            .iter()
            .filter(|p| p.layers.iter().any(|l| is_shader_type(l.ty)))
            .count();
        assert!(gpu_scenes >= 6);
        assert_eq!(gpu_scenes, 8);
        // a new Visualizer slot's default scene is the first preset
        assert_eq!(default_scene(), list[0]);
        assert_eq!(default_scene().name, "Neon bars");
        // spot checks against the C++ list construction
        let retro = list.iter().find(|s| s.name == "Retro road").expect("retro road");
        assert!(retro.layers.iter().any(|l| l.ty == LayerType::Terrain && l.effect == effect_index(LayerType::Terrain, "road")));
        let city = list.iter().find(|s| s.name == "Cube city").expect("cube city");
        assert_eq!(city.layers[1].colour_a, 0xff050818);
        let crt = list.iter().find(|s| s.name == "Neon CRT").expect("neon crt");
        let last = crt.layers.last().unwrap();
        assert_eq!(last.ty, LayerType::Postprocess);
        assert_eq!(last.effect, effect_index(LayerType::Postprocess, "grain"));
    }

    // Derived from tests/Visual164Tests.inc (visual164_zgameeditor_state)
    #[test]
    fn zgameeditor_state() {
        let ini = "FLhd\x01\x02[General]\r\nGlWindowMode=1\r\nLayerCount=4\r\nLayerOrder=0,2,1,3\r\n\
                   [AppSet0]\r\nApp=Background\\FourCornerGradient\r\nEnabled=1\r\n\
                   [AppSet1]\r\nApp=Text\\TextTrueType\r\nEnabled=1\r\n\
                   [AppSet2]\r\nApp=Peak Effects\\Linear\r\nEnabled=1\r\n\
                   [AppSet3]\r\nApp=Terrain\\GoopFlow\r\nEnabled=1\r\n\
                   [Video export]\r\nVideoW=1280\r\nVideoH=720\r\nVideoRenderFps=60\r\n\
                   [UserContent]\r\nText=\"My song\",\"by me\"\r\nImages=\r\n";
        let mut unmapped: Vec<String> = Vec::new();
        let s = from_zge(ini.as_bytes(), Some(&mut unmapped)).expect("zge scene");
        // (round 165e: Terrain maps to a GPU terrain layer)
        assert_eq!(s.layers.len(), 4);
        assert_eq!(s.layers[0].ty, LayerType::Background);
        assert_eq!(s.layers[1].ty, LayerType::Bars);
        assert_eq!(s.layers[2].ty, LayerType::Text);
        assert_eq!(s.layers[3].ty, LayerType::Terrain);
        assert_eq!(s.layers[2].text, "My song\nby me");
        assert_eq!((s.width, s.height, s.fps), (1280, 720, 60));
        assert!(unmapped.is_empty());

        // only effects without a counterpart that draws: LYNX's default scene (in the project's video size),
        // with the feedback layer kept over it
        let only = "[General]\nLayerCount=1\n[AppSet0]\nApp=Feedback\\70sKaleido\n[Video export]\nVideoW=640\nVideoH=480\n";
        let fallback = from_zge(only.as_bytes(), None).expect("fallback scene");
        assert_eq!(fallback.layers.len(), default_scene().layers.len() + 1);
        assert_eq!(fallback.width, 640);
        assert_eq!(fallback.layers.last().unwrap().ty, LayerType::Feedback);
        assert!(from_zge(&[1, 2, 3], None).is_none());

        let fx = crate::fl_effects::effect_from_fl("ZGameEditor Visualizer", ini.as_bytes(), 120.0).expect("slot");
        assert_eq!(fx.kind, EffectKind::Visualizer);
        assert_eq!(from_state(fx.state.as_slice()).expect("slot scene").layers.len(), 4);
    }

    // Derived from tests/Visual165Tests.inc (visual165_zgameeditor_gpu_mapping)
    #[test]
    fn zge_gpu_mapping() {
        let ini = "[General]\r\nLayerCount=8\r\n\
                   [AppSet0]\r\nApp=Background\\SolidColor\r\nFParamValues=0,0.5,1,0.5\r\nEnabled=1\r\n\
                   [AppSet1]\r\nApp=Canvas effects\\Electric\r\nEnabled=1\r\n\
                   [AppSet2]\r\nApp=Object Arrays\\CubesGrid\r\nEnabled=1\r\n\
                   [AppSet3]\r\nApp=Feedback\\WormHoleEclipse\r\nEnabled=1\r\n\
                   [AppSet4]\r\nApp=Postprocess\\Youlean Bloom\r\nFParamValues=0.4,0.3,0.6,0,0.9\r\nEnabled=1\r\n\
                   [AppSet5]\r\nApp=Postprocess\\Vignette\r\nFParamValues=0.2,0,0,0,0.7\r\nEnabled=1\r\n\
                   [AppSet6]\r\nApp=Misc\\Unknown Thing\r\nEnabled=1\r\n\
                   [AppSet7]\r\nApp=Terrain\\Perturbed Grid\r\nEnabled=0\r\n";
        let mut unmapped: Vec<String> = Vec::new();
        let s = from_zge(ini.as_bytes(), Some(&mut unmapped)).expect("zge gpu scene");
        assert_eq!(s.layers.len(), 6);
        // the solid colour from its parameters (Alpha, Hue, Saturation, Lightness: hue 0.5 = cyan, value 1 - 0.5)
        let bg = &s.layers[0];
        assert_eq!(bg.ty, LayerType::Background);
        assert_eq!(bg.colour_a & 0xffffff, 0x008080);
        assert_eq!(s.layers[1].ty, LayerType::Canvas);
        assert_eq!(s.layers[1].effect, effect_index(LayerType::Canvas, "electric"));
        assert_eq!(s.layers[2].ty, LayerType::Object3d);
        assert_eq!(s.layers[2].effect, effect_index(LayerType::Object3d, "cubes"));
        assert_eq!(s.layers[3].ty, LayerType::Feedback);
        assert_eq!(s.layers[3].effect, effect_index(LayerType::Feedback, "spin"));
        let bloom = &s.layers[4];
        assert_eq!(bloom.ty, LayerType::Postprocess);
        assert_eq!(bloom.effect, effect_index(LayerType::Postprocess, "bloom"));
        assert!((bloom.amount - 0.4).abs() < 1.0e-4 && (bloom.size - 0.6).abs() < 1.0e-4 && (bloom.opacity - 0.9).abs() < 1.0e-4);
        let vignette = &s.layers[5];
        assert_eq!(vignette.effect, effect_index(LayerType::Postprocess, "vignette"));
        assert!((vignette.amount - 0.8).abs() < 1.0e-4);
        assert_eq!(unmapped, vec!["Misc\\Unknown Thing".to_string()]);
    }

    fn sine(hz: f64, rate: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32).collect()
    }

    // Derived from tests/Visual164Tests.inc (visual164_spectrum_and_trigger)
    #[test]
    fn spectrum_and_trigger() {
        use super::analysis::*;
        let x = sine(1000.0, 48000.0, 4096);
        let db = spectrum_db(&x);
        assert_eq!(db.len(), 2049);
        let peak = db.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap().0;
        assert!((peak as i32 - (1000.0f64 * 4096.0 / 48000.0).round() as i32).abs() <= 1);
        assert!(db[peak] > -1.6 && db[peak] < 0.3); // a full-scale sine ≈ 0 dB (Hann scalloping < 1.5 dB)
        assert!(db[20] < -60.0);
        // log bands: the loudest band holds 1 kHz
        let bands = log_bands(&db, 48000.0, 4096, 20.0, 20000.0, 32, 0.0);
        let top = bands.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap().0;
        let lo = 20.0 * 1000.0f64.powf(top as f64 / 32.0);
        let hi = 20.0 * 1000.0f64.powf((top + 1) as f64 / 32.0);
        assert!(lo <= 1050.0 && hi >= 950.0);
        // tilt: +3 dB/oct around 1 kHz lifts the treble bands
        let tilted = log_bands(&db, 48000.0, 4096, 20.0, 20000.0, 32, 3.0);
        assert!(tilted[31] > bands[31] + 9.0 && tilted[0] < bands[0] - 9.0);
        // the scope's trigger: a rising zero crossing
        let y = sine(100.0, 48000.0, 4800);
        let t = trigger_point(&y, 960);
        assert!(t <= 4800 - 960 && t > 4800 - 2 * 960 && y[(t - 1) as usize] < 0.0 && y[t as usize] >= 0.0);
    }

    // Derived from tests/Visual164Tests.inc (visual164_meter_modes)
    #[test]
    fn meter_modes() {
        use super::analysis::*;
        use super::wavecandy::MeterMode;
        let x = sine(997.0, 48000.0, 48000 * 3);
        let run = |mode: MeterMode| {
            let mut m = Meter::new();
            m.prepare(48000.0);
            for at in (0..x.len()).step_by(512) {
                if at + 512 <= x.len() {
                    m.process(&x[at..at + 512], &x[at..at + 512], mode, 1.0, 20.0);
                }
            }
            m
        };
        assert!(run(MeterMode::Peak).level_db(0).abs() < 0.05);
        assert!((run(MeterMode::Rms).level_db(0) + 3.01).abs() < 0.2);
        assert!((run(MeterMode::Vu).level_db(1) + 3.01).abs() < 0.3);
        assert!(run(MeterMode::Ppm).level_db(0) > -0.5);
        // BS.1770: a full-scale 997 Hz sine in both channels = 0 LUFS (−3.01 per channel, summed)
        assert!(run(MeterMode::Lufs).loudness().abs() < 0.4);
        // silence afterwards: the peak bar falls at the decay speed, the marker holds first
        let mut m = Meter::new();
        m.prepare(48000.0);
        m.process(&x[..4800], &x[..4800], MeterMode::Peak, 1.0, 20.0);
        let quiet = vec![0.0f32; 24000];
        m.process(&quiet, &quiet, MeterMode::Peak, 1.0, 20.0); // 0.5 s
        assert!((m.level_db(0) + 10.0).abs() < 0.5 && m.peak_db(0) > -0.1);
        m.process(&quiet, &quiet, MeterMode::Peak, 1.0, 20.0);
        m.process(&quiet, &quiet, MeterMode::Peak, 1.0, 20.0); // hold (1 s) over: it falls too
        assert!(m.peak_db(0) < -5.0 && m.max_db() > -0.1);
    }

    // Derived from VisualFx.cpp scene::fromState / parse: the header alone is the default scene,
    // CRLF lines read, invalid UTF-8 is no scene.
    #[test]
    fn scene_state_boundaries() {
        assert!(parse("").is_none());
        assert!(parse("LYNXvisualizer 1\n").is_none());
        assert_eq!(parse("LYNX visualizer 1").unwrap(), Scene::default());
        let crlf = parse("LYNX visualizer 1\r\nsize=640x480\r\n").unwrap();
        assert_eq!((crlf.width, crlf.height), (640, 480));
        let s = Scene::default();
        assert_eq!(to_state(&s), write(&s).into_bytes());
        assert_eq!(from_state(&to_state(&s)), Some(s));
        assert!(from_state(&[0xff, 0xfe]).is_none()); // not UTF-8
    }

    // Derived from VisualFx.cpp scene::parse: odd sizes become even, fps clamps, bad size
    // conversions keep the defaults, and keys before the first layer are scene keys.
    #[test]
    fn scene_parse_quirks() {
        let def = Scene::default();
        let s = parse("LYNX visualizer\nsize=100x101\nfps=0\nlayer=bars\nenabled=0\nmirror=0\nadditive=0\ncount=0\nno equals\n")
            .expect("quirky scene");
        assert_eq!((s.width, s.height), (100, 100));
        assert_eq!(s.fps, 1);
        let l = &s.layers[0];
        assert!(!l.enabled && !l.mirror && !l.additive);
        assert_eq!(l.count, 1);

        let s = parse("LYNX visualizer 1\nsize=100x\n").unwrap();
        assert_eq!((s.width, s.height), (def.width, def.height)); // sscanf needs both numbers
        let s = parse("LYNX visualizer 1\nsize=10x10\n").unwrap();
        assert_eq!(s.width, def.width); // below FL's 16
        let s = parse("LYNX visualizer 1\nfps=999\n").unwrap();
        assert_eq!(s.fps, 120);
        let s = parse("LYNX visualizer 1\nname=Mine\\n2\n").unwrap();
        assert_eq!(s.name, "Mine\n2");
    }

    // Derived from VisualFx.cpp fromZge: without LayerOrder the AppSet indices are used in
    // order; "(none)" and Enabled=0 are skipped; user text and images are filtered.
    #[test]
    fn zge_mapping_fallbacks() {
        let ini = "[General]\nLayerCount=5\n\
                   [AppSet0]\nApp=(none)\nEnabled=1\n\
                   [AppSet1]\nApp=Text\\TextTrueType\nEnabled=0\n\
                   [AppSet2]\nApp=Peak Effects\\Linear\nEnabled=1\n\
                   [AppSet3]\nApp=Text\\TextTrueType\nEnabled=1\n\
                   [AppSet4]\nApp=Image effects\\Image\nImageIndex=0\nEnabled=1\n\
                   [Video export]\nVideoW=100\nVideoH=100\nVideoRenderFps=0\n\
                   [UserContent]\nText=\"This is the default text.\",\"Hi, there\"\nImages=a.png,b]c.png\n";
        let s = from_zge(ini.as_bytes(), None).expect("fallback zge");
        assert_eq!((s.width, s.height, s.fps), (default_scene().width, default_scene().height, default_scene().fps));
        assert_eq!(s.layers[0].ty, LayerType::Background); // added in front of the drawing layers
        assert_eq!(s.layers.len(), 4); // bars, text, image
        assert_eq!(s.layers[1].ty, LayerType::Bars);
        assert_eq!(s.layers[2].text, "Hi, there"); // the default line is left out, the quoted comma kept
        assert_eq!(s.layers[3].path, "a.png"); // the image with ']' is not a path
    }

    // Derived from VisualFx.h/.cpp parameter laws and the enum readers: endpoints and clamping.
    #[test]
    fn param_laws_and_enum_clamps_match_fl() {
        assert_eq!((gain_db(0.0), gain_db(1.0)), (-24.0, 24.0));
        assert!((window_ms(0.5) - 2.0 * 250.0f64.sqrt()).abs() < 1e-12);
        assert_eq!((range_db(0.0), range_db(1.0)), (30.0, 120.0));
        for (i, size) in [1024, 2048, 4096, 8192, 16384].iter().enumerate() {
            assert_eq!(fft_size(i as f32 / 4.0), *size);
        }
        assert_eq!((fft_size(-1.0), fft_size(2.0)), (1024, 16384));
        assert_eq!((hold_seconds(0.0), hold_seconds(1.0)), (0.0, 5.0));
        assert_eq!((decay_db_per_second(0.0), decay_db_per_second(1.0)), (3.0, 60.0));
        assert_eq!((meter_floor_db(0.0), meter_floor_db(1.0)), (-24.0, -96.0));
        assert_eq!((spec_fall_db_per_frame(0.0), spec_fall_db_per_frame(1.0)), (0.5, 12.0));
        assert_eq!((spectrogram_pixels_per_frame(0.0), spectrogram_pixels_per_frame(1.0)), (1, 4));

        assert_eq!((Mode::from_raw(-1), Mode::from_raw(99)), (Mode::Automatic, Mode::Vectorscope));
        assert_eq!((MeterMode::from_raw(-1), MeterMode::from_raw(99)), (MeterMode::Peak, MeterMode::Lufs));
        assert_eq!((Blend::from_raw(-1), Blend::from_raw(99)), (Blend::Normal, Blend::Darken));
        assert_eq!((Band::from_raw(-1), Band::from_raw(99)), (Band::Level, Band::Beat));
        assert_eq!((LayerType::from_raw(-1), LayerType::from_raw(99)), (LayerType::Background, LayerType::Postprocess));
    }

    // Derived from VisualFx.cpp isVisualKind: only Wave Candy and the Visualizer use the capture.
    #[test]
    fn only_the_visual_effects_are_visual() {
        assert!(crate::visualfx::is_visual_kind(EffectKind::WaveCandy));
        assert!(crate::visualfx::is_visual_kind(EffectKind::Visualizer));
        assert!(!crate::visualfx::is_visual_kind(EffectKind::Eq));
        assert!(!crate::visualfx::is_visual_kind(EffectKind::FruityLimiter));
    }
}
