//! Tempo detection of audio. Port of `src/core/TempoDetect.cpp`: an onset-strength curve from three band
//! energies, its autocorrelation over the tempo range, a comb over the period and its harmonics, a long-lag
//! refinement and a snap to the sample's length when it is a loop of whole beats.
//!
//! `fit_beats_of` also ports `clipops::fitBeats` (`src/core/ClipOps.h`), which no other crate had, over
//! `lynx_engine::time_stretch::SampleData`.

use std::sync::{Mutex, OnceLock};

use lynx_engine::time_stretch::SampleData;
use lynx_core::song::meter::{Meter, PPQ};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub min_bpm: f64,
    pub max_bpm: f64,
    pub whole_bpm: bool,
    pub snap_to_length: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { min_bpm: 70.0, max_bpm: 180.0, whole_bpm: false, snap_to_length: true }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Result {
    pub bpm: f64,
    pub confidence: f64,
    pub beats: f64,
}

/// The onset-strength curve (one value per hop of `hop_seconds`).
pub fn onset_curve(left: &[f32], right: Option<&[f32]>, frames: usize, sample_rate: f64, hop_seconds: f64) -> Vec<f32> {
    let mut curve: Vec<f32> = Vec::new();
    if frames == 0 || sample_rate <= 0.0 || left.len() < frames {
        return curve;
    }
    let hop = 16.max((hop_seconds * sample_rate).round() as usize);
    let hops = frames / hop;
    if hops < 2 {
        return curve;
    }

    let coefficient = |hz: f64| -> f32 { (1.0 - (-2.0 * std::f64::consts::PI * hz / sample_rate).exp()) as f32 };
    let a_low = coefficient(150.0);
    let a_mid = coefficient(2000.0);
    let (mut low, mut mid) = (0.0f32, 0.0f32);
    let mut previous = [0.0f32; 3];
    curve.reserve(hops);

    for h in 0..hops {
        let mut e = [0.0f64; 3];
        let start = h * hop;
        for i in start..start + hop {
            let x = match right {
                Some(r) if r.len() >= frames => 0.5 * (left[i] + r[i]),
                _ => left[i],
            };
            low += a_low * (x - low);
            mid += a_mid * (x - mid);
            let bands = [low, mid - low, x - mid];
            for b in 0..3 {
                e[b] += (bands[b] as f64) * (bands[b] as f64);
            }
        }
        let mut flux = 0.0f32;
        for b in 0..3 {
            let level = (1.0e-10 + e[b] / hop as f64).ln() as f32;
            if h > 0 {
                flux += (level - previous[b]).max(0.0);
            }
            previous[b] = level;
        }
        curve.push(flux);
    }

    // remove the local mean (~0.4 s) so sustained parts do not count as pulses
    let half = 1.max((0.2 / hop_seconds).round() as usize);
    let mut prefix = vec![0.0f64; curve.len() + 1];
    for i in 0..curve.len() {
        prefix[i + 1] = prefix[i] + curve[i] as f64;
    }
    let mut out = vec![0.0f32; curve.len()];
    for i in 0..curve.len() {
        let a = if i > half { i - half } else { 0 };
        let b = curve.len().min(i + half + 1);
        let mean = (prefix[b] - prefix[a]) / (b - a) as f64;
        out[i] = (curve[i] as f64 - mean).max(0.0) as f32;
    }

    // a short triangular blur (~±15 ms)
    let radius = 1.max((0.015 / hop_seconds).round() as i32);
    let mut smooth = vec![0.0f32; out.len()];
    for i in 0..out.len() {
        let mut sum = 0.0f64;
        let mut weights = 0.0f64;
        for k in -radius..=radius {
            let j = i as i64 + k as i64;
            if j < 0 || j >= out.len() as i64 {
                continue;
            }
            let w = (radius + 1 - k.abs()) as f64;
            sum += w * out[j as usize] as f64;
            weights += w;
        }
        smooth[i] = (sum / weights) as f32;
    }
    smooth
}

pub fn detect(left: &[f32], right: Option<&[f32]>, frames: usize, sample_rate: f64, options: Options) -> Result {
    let mut result = Result::default();
    if sample_rate <= 0.0 || frames < (2.0 * sample_rate) as usize {
        return result;
    }
    let hop_frames = 16.max((0.005 * sample_rate).round() as i64);
    let hop_seconds = hop_frames as f64 / sample_rate;

    let analysed = frames.min((120.0 * sample_rate) as usize);
    let curve = onset_curve(left, right, analysed, sample_rate, hop_seconds);
    let n = curve.len();
    let min_bpm = options.min_bpm.clamp(20.0, 400.0);
    let max_bpm = options.max_bpm.clamp(min_bpm + 1.0, 800.0);
    const HARMONICS: usize = 4;
    let max_lag = (HARMONICS as f64 * 60.0 / (min_bpm * hop_seconds)).ceil() as usize + 2;
    if n < max_lag + 8 {
        return result;
    }

    let energy: f64 = curve.iter().map(|&v| v as f64 * v as f64).sum();
    if energy <= 1.0e-9 {
        return result;
    }

    // autocorrelation per lag, normalised by the overlap
    let mut r = vec![0.0f64; max_lag + 1];
    for lag in 1..=max_lag {
        let mut sum = 0.0f64;
        for i in lag..n {
            sum += curve[i] as f64 * curve[i - lag] as f64;
        }
        r[lag] = sum / (n - lag) as f64;
    }
    let at = |lag: f64| -> f64 {
        let i = lag as usize;
        if i + 1 >= r.len() {
            return 0.0;
        }
        let f = lag - i as f64;
        r[i] * (1.0 - f) + r[i + 1] * f
    };

    let middle = (min_bpm * max_bpm).sqrt();
    let score = |bpm: f64| -> f64 {
        let period = 60.0 / (bpm * hop_seconds);
        let mut s = 0.0;
        for k in 1..=HARMONICS {
            s += at(period * k as f64) / k as f64;
        }
        let octaves = (bpm / middle).log2();
        s * (-0.5 * octaves * octaves / (1.2 * 1.2)).exp()
    };

    let mut best = min_bpm;
    let mut best_score = -1.0;
    let mut total = 0.0;
    let mut count = 0;
    let mut bpm = min_bpm;
    while bpm <= max_bpm + 1.0e-9 {
        let s = score(bpm);
        total += s;
        count += 1;
        if s > best_score {
            best_score = s;
            best = bpm;
        }
        bpm += 0.05;
    }

    // refine the period on many beats (fractional-lag correlation of the curve itself, up to 16 periods)
    let direct = |lag: f64| -> f64 {
        let whole = lag as usize;
        let f = (lag - whole as f64) as f32;
        if whole + 2 >= n {
            return 0.0;
        }
        let mut sum = 0.0f64;
        for i in whole + 1..n {
            sum += curve[i] as f64 * (curve[i - whole] * (1.0 - f) + curve[i - whole - 1] * f) as f64;
        }
        sum / (n - whole) as f64
    };
    {
        let period = 60.0 / (best * hop_seconds);
        let periods = ((n as f64 * 0.5 / period) as i32).clamp(1, 16);
        let fine = |bpm: f64| -> f64 {
            let p = 60.0 / (bpm * hop_seconds);
            let mut s = 0.0;
            for k in 1..=periods {
                s += direct(p * k as f64);
            }
            s
        };
        let mut best_fine = fine(best);
        let centre = best;
        for step in -40..=40 {
            let bpm = centre * (1.0 + 0.0002 * step as f64);
            let s = fine(bpm);
            if s > best_fine {
                best_fine = s;
                best = bpm;
            }
        }
    }

    let mean = total / count.max(1) as f64;
    if best_score <= 0.0 {
        return result;
    }
    result.confidence = ((best_score - mean) / best_score).clamp(0.0, 1.0);
    result.bpm = best;

    let seconds = frames as f64 / sample_rate;
    if options.snap_to_length {
        let beats = seconds * best / 60.0;
        let whole = beats.round();
        if whole >= 4.0 {
            let exact = whole * 60.0 / seconds;
            if (exact - best).abs() / best < 0.002 && exact >= min_bpm - 0.5 && exact <= max_bpm + 0.5 {
                result.bpm = exact;
            }
        }
    }
    if options.whole_bpm {
        result.bpm = result.bpm.round();
    }
    result.beats = seconds * result.bpm / 60.0;
    result
}

/// FL's TIME knob: the beats a sample spans at the project tempo. The WAV's ACID beats win; else the detected
/// source tempo taken in the octave nearest the project tempo (the least stretch); else a power-of-two loop.
pub fn fit_beats(seconds: f64, bpm: f64, embedded_beats: f32, source_bpm: f64) -> f32 {
    if embedded_beats > 0.0 {
        return embedded_beats;
    }
    let bpm = bpm.max(1.0);
    if !(seconds > 0.0) {
        return 0.0;
    }
    if source_bpm > 0.0 {
        let mut source = source_bpm;
        while source < bpm / std::f64::consts::SQRT_2 {
            source *= 2.0;
        }
        while source >= bpm * std::f64::consts::SQRT_2 {
            source *= 0.5;
        }
        return (seconds * source / 60.0).clamp(0.01, 1024.0) as f32;
    }
    let beats = seconds * bpm / 60.0;
    2.0f64.powf(beats.log2().round().clamp(0.0, 8.0)) as f32
}

/// FL's TIME knob presets in beats: 1 beat, 2 beats, 1 bar, 2 bars, 3 bars, 4 bars.
pub fn time_preset_beats(meter: Meter) -> Vec<f32> {
    let beat = meter.beat() as f32 / PPQ as f32;
    let bar = meter.bar() as f32 / PPQ as f32;
    vec![beat, 2.0 * beat, bar, 2.0 * bar, 3.0 * bar, 4.0 * bar]
}

/// Detect the tempo of a whole sample (the "range re-detection" the tempo dialog runs through the sample).
pub fn detect_of(sample: &SampleData, options: Options) -> Result {
    if sample.frames() == 0 || !(sample.sample_rate > 0.0) {
        return Result::default();
    }
    let right = if sample.is_stereo() { Some(sample.right.as_slice()) } else { None };
    detect(&sample.left, right, sample.frames() as usize, sample.sample_rate, options)
}


struct Memo {
    key: (usize, usize, u64),
    value: f64,
}

fn memo() -> &'static Mutex<Vec<Memo>> {
    static MEMO: OnceLock<Mutex<Vec<Memo>>> = OnceLock::new();
    MEMO.get_or_init(|| Mutex::new(Vec::new()))
}

/// "Fit to tempo" of a whole sample: `fit_beats` with the WAV's ACID beats, else the tempo detected in it
/// (samples up to 2 minutes), else its power-of-two length at `bpm`. 0 for no sample.
pub fn fit_beats_of(sample: &SampleData, bpm: f64) -> f32 {
    if sample.frames() == 0 || !(sample.sample_rate > 0.0) {
        return 0.0;
    }
    let frames = sample.frames() as usize;
    let seconds = frames as f64 / sample.sample_rate;
    let mut found = 0.0;
    if sample.acid_beats <= 0.0 && seconds <= 120.0 {
        // a fingerprint of 64 of its values: other data at the same address after a reload is not taken for it
        let mut print = sample.sample_rate;
        for i in 0..64 {
            print += sample.left[i * (frames - 1) / 63] as f64 * (i + 1) as f64;
        }
        let key = (sample.left.as_ptr() as usize, frames, print.to_bits());
        let known = {
            let m = memo().lock().unwrap();
            m.iter().find(|e| e.key == key).map(|e| e.value)
        };
        found = match known {
            Some(v) => v,
            None => {
                let options = Options { min_bpm: 75.0, max_bpm: 150.0, ..Options::default() };
                let v = detect(&sample.left, if sample.is_stereo() { Some(&sample.right) } else { None }, frames, sample.sample_rate, options).bpm;
                let mut m = memo().lock().unwrap();
                m.insert(0, Memo { key, value: v });
                m.truncate(8);
                v
            }
        };
    }
    fit_beats(seconds, bpm, sample.acid_beats, found)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Rea153Tests.inc: a drum loop: a pitched kick on the beats, noise hats off the beat, a noise snare on 2
    // and 4, a little noise floor
    fn drums(bpm: f64, seconds: f64, rate: f64, seed: u32) -> Vec<f32> {
        let mut x = vec![0.0f32; (seconds * rate) as usize];
        let mut state = seed.wrapping_mul(2654435761).wrapping_add(1);
        let mut noise = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f64 / 4294967296.0 * 2.0 - 1.0
        };
        let beat = 60.0 / bpm;
        for (i, v) in x.iter_mut().enumerate() {
            let t = i as f64 / rate;
            let kick = t % beat;
            let hat = (t + beat / 2.0) % beat;
            let snare = (t + beat) % (2.0 * beat);
            *v = (0.02 * noise()) as f32
                + (0.8 * (-kick * 25.0).exp() * (2.0 * std::f64::consts::PI * (50.0 + 80.0 * (-kick * 40.0).exp()) * kick).sin()) as f32
                + (0.15 * (-hat * 60.0).exp() as f32) * noise() as f32
                + (0.4 * (-snare * 20.0).exp() as f32) * noise() as f32;
        }
        x
    }

    #[test]
    fn detect_tempo_of_drum_loops() {
        let rate = 44100.0;
        for bpm in [87.0, 100.0, 128.0, 140.0] {
            let x = drums(bpm, 12.3, rate, bpm as u32);
            let r = detect(&x, None, x.len(), rate, Options::default());
            assert!((r.bpm - bpm).abs() < 0.05, "bpm {} got {}", bpm, r.bpm);
            assert!(r.confidence > 0.5);
        }
        for bpm in [93.0, 127.0, 85.5] {
            let x = drums(bpm, 8.0 * 60.0 / bpm, rate, 3);
            let r = detect(&x, Some(&x), x.len(), rate, Options::default());
            assert!((r.bpm - bpm).abs() < 0.002, "bpm {} got {}", bpm, r.bpm);
            assert!((r.beats - 8.0).abs() < 0.001);
        }
        {
            let x = drums(75.0, 12.3, rate, 9);
            let mut o = Options { min_bpm: 90.0, max_bpm: 180.0, ..Options::default() };
            assert!((detect(&x, None, x.len(), rate, o).bpm - 150.0).abs() < 0.1);
            o.min_bpm = 60.0;
            o.max_bpm = 120.0;
            o.whole_bpm = true;
            assert_eq!(detect(&x, None, x.len(), rate, o).bpm, 75.0);
        }
        let silence = vec![0.0f32; (4.0 * rate) as usize];
        assert_eq!(detect(&silence, None, silence.len(), rate, Options::default()).bpm, 0.0);
        assert_eq!(detect(&silence, None, 1000, rate, Options::default()).bpm, 0.0);
    }

    // tests/Issue32Tests.inc: issue32_fit_to_tempo_keeps_a_loop_in_time
    #[test]
    fn fit_beats_keeps_a_loop_in_time() {
        let three_bars = 12.0 * 60.0 / 100.0;
        assert!((fit_beats(three_bars, 128.0, 0.0, 100.0) - 12.0).abs() < 1e-4);
        let with_tail = 16.0 * 60.0 / 90.0 + 0.3;
        assert!((fit_beats(with_tail, 100.0, 0.0, 90.0) - 16.45).abs() < 1e-3);
        assert_eq!(fit_beats(with_tail, 100.0, 6.0, 90.0), 6.0);
        assert!((fit_beats(16.0 * 60.0 / 90.0, 140.0, 0.0, 90.0) - 32.0).abs() < 1e-3);
        assert_eq!(fit_beats(2.4, 128.0, 0.0, 0.0), 4.0);
        assert_eq!(time_preset_beats(Meter::new(4, 4)), vec![1.0, 2.0, 4.0, 8.0, 12.0, 16.0]);

        // the whole path: a click loop of 3 bars at 100 BPM with a tail, detected (no ACID chunk)
        let mut s = SampleData {
            sample_rate: 44100.0,
            left: Vec::new(),
            right: Vec::new(),
            cropped: false,
            crop_from: 0,
            crop_to: 0,
            acid_beats: 0.0,
            loop_start: 0,
            loop_end: 0,
        };
        let beat_frames = 44100.0 * 60.0 / 100.0;
        s.left = vec![0.0; (12.0 * beat_frames + 0.25 * 44100.0) as usize];
        for b in 0..12 {
            for i in 0..600 {
                s.left[(b as f64 * beat_frames) as usize + i] =
                    (if b % 4 == 0 { 0.9 } else { 0.5 }) * (-(i as f32) / 120.0).exp() * if i % 20 < 10 { 1.0 } else { -1.0 };
            }
        }
        let got = fit_beats_of(&s, 128.0);
        let want = (s.left.len() as f64 / 44100.0 * 100.0 / 60.0) as f32;
        assert!((got - want).abs() < 0.05, "got {got} want {want}");
    }

    #[test]
    fn detect_of_sample_in_a_range() {
        let rate = 44100.0;
        let x = drums(100.0, 12.0, rate, 7);
        let mut s = SampleData {
            sample_rate: rate,
            left: x.clone(),
            right: x.clone(),
            cropped: false,
            crop_from: 0,
            crop_to: 0,
            acid_beats: 0.0,
            loop_start: 0,
            loop_end: 0,
        };
        let options = Options { min_bpm: 75.0, max_bpm: 150.0, ..Options::default() };
        let r = detect_of(&s, options);
        assert!((r.bpm - 100.0).abs() < 0.05, "got {}", r.bpm);
        // mono path
        s.right.clear();
        let r2 = detect_of(&s, options);
        assert!((r2.bpm - 100.0).abs() < 0.05, "got {}", r2.bpm);
        // a range that forces the wrong octave, like the dialog's 50-100 / 100-200 buttons
        let high = detect_of(&SampleData { right: x.clone(), ..s.clone() }, Options { min_bpm: 100.0, max_bpm: 200.0, ..Options::default() });
        assert!((high.bpm - 100.0).abs() < 0.1, "got {}", high.bpm);
        // empty / no rate
        assert_eq!(detect_of(&SampleData { sample_rate: 0.0, ..s.clone() }, options).bpm, 0.0);
        let empty = SampleData { sample_rate: rate, left: Vec::new(), right: Vec::new(), cropped: false, crop_from: 0, crop_to: 0, acid_beats: 0.0, loop_start: 0, loop_end: 0 };
        assert_eq!(detect_of(&empty, options).bpm, 0.0);
    }
}
