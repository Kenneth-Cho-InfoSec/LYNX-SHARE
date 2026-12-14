//! Port of `src/core/TempoDetect.h` / `TempoDetect.cpp`, including `fit_beats_of` (the whole sample).
//!
//! An onset-strength curve from band energies, its autocorrelation over the tempo range, and a final snap to the
//! sample's length when the sample is a loop of whole beats.

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub min_bpm: f64,
    pub max_bpm: f64,
    pub whole_bpm: bool,      // round the result to a whole BPM
    pub snap_to_length: bool, // a loop of whole beats: the tempo that fits its length exactly
}

impl Default for Options {
    fn default() -> Self {
        Self { min_bpm: 70.0, max_bpm: 180.0, whole_bpm: false, snap_to_length: true }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Result {
    pub bpm: f64,        // 0 = no tempo found (silence, too short, no pulse)
    pub confidence: f64, // 0..1: how much the winning period stands out
    pub beats: f64,      // the sample's length in beats at `bpm`
}

/// The onset-strength curve (one value per hop of `hop_seconds`).
pub fn onset_curve(left: &[f32], right: Option<&[f32]>, frames: usize, sample_rate: f64, hop_seconds: f64) -> Vec<f32> {
    let mut curve = Vec::new();
    if frames == 0 || !(sample_rate > 0.0) || left.is_empty() {
        return curve;
    }
    let frames = frames.min(left.len());
    let hop = ((hop_seconds * sample_rate).round() as usize).max(16);
    let hops = frames / hop;
    if hops < 2 {
        return curve;
    }

    // three bands from two one-pole low-passes (~150 Hz and ~2 kHz): kick, body, hats
    let coefficient = |hz: f64| (1.0 - (-2.0 * std::f64::consts::PI * hz / sample_rate).exp()) as f32;
    let a_low = coefficient(150.0);
    let a_mid = coefficient(2000.0);
    let (mut low, mut mid) = (0.0f32, 0.0f32);
    let mut previous = [0.0f32; 3];
    curve.reserve(hops);

    for h in 0..hops {
        let mut e = [0.0f64; 3];
        for i in h * hop..(h + 1) * hop {
            let x = match right {
                Some(r) if i < r.len() => 0.5 * (left[i] + r[i]),
                _ => left[i],
            };
            low += a_low * (x - low);
            mid += a_mid * (x - mid);
            let bands = [low, mid - low, x - mid];
            for b in 0..3 {
                e[b] += bands[b] as f64 * bands[b] as f64;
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
    let half = ((0.2 / hop_seconds).round() as usize).max(1);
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
    let radius = ((0.015 / hop_seconds).round() as i32).max(1);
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
    if !(sample_rate > 0.0) || (frames as f64) < 2.0 * sample_rate {
        return result;
    }
    // the hop in whole frames: its exact length in seconds keeps the tempo unbiased
    let hop_frames = ((0.005 * sample_rate).round() as i64).max(16);
    let hop_seconds = hop_frames as f64 / sample_rate;

    // at most two minutes are read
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

    // a comb over the period and its multiples, with a mild preference for the middle of the range (geometric)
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

    let (mut best, mut best_score, mut total) = (min_bpm, -1.0f64, 0.0f64);
    let mut count = 0i32;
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

// -------------------------------------------------------------------------------------------------------------------
// "Fit to tempo" (TempoDetect.cpp `fitBeatsOf`, issue #32 #7, round 190kx). The `fitBeats` law itself is
// `clipops::fitBeats` (core/ClipOps.h); it lives here beside its only caller until ClipOps carries it.

use std::sync::{Mutex, OnceLock};

use lynx_core::song::meter::{Meter, PPQ};
use lynx_engine::time_stretch::SampleData;

/// The number of beats a sample of `seconds` spans, so that at the project's `bpm` it keeps in time: the WAV's
/// ACID beat count when it has one (`embedded_beats`); else the sample's own tempo (`source_bpm`) in the octave
/// nearest the project tempo (the least stretch), the exact count (a tail stays a fraction of a beat); else the
/// power-of-two count nearest its length at the project tempo.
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
    let beats = seconds * bpm / 60.0; // no tempo known (no pulse found): a power-of-two loop, as before
    2.0f64.powf(beats.log2().round().clamp(0.0, 8.0)) as f32
}

/// FL's TIME knob presets (its right-click menu): "1 beat, 2 beats, 1 bar, 2 bars, 3 bars, 4 bars" in beats
/// (in quarter notes, a beat and a bar of the song's meter).
pub fn time_preset_beats(meter: Meter) -> Vec<f32> {
    let beat = meter.beat() as f32 / PPQ as f32;
    let bar = meter.bar() as f32 / PPQ as f32;
    vec![beat, 2.0 * beat, bar, 2.0 * bar, 3.0 * bar, 4.0 * bar]
}

fn fit_memo() -> &'static Mutex<Vec<((usize, usize, u64), f64)>> {
    static MEMO: OnceLock<Mutex<Vec<((usize, usize, u64), f64)>>> = OnceLock::new();
    MEMO.get_or_init(|| Mutex::new(Vec::new()))
}

/// "Fit to tempo" of a whole sample: `fit_beats` with the WAV's ACID beats, else the tempo detected in it
/// (samples up to 2 minutes, in FL's middle range 75…150 BPM), else its power-of-two length at `bpm`. 0 for no
/// sample. The last few samples' detected tempos are kept (the clip menu asks twice), keyed by the sample's
/// data, its length and a fingerprint of 64 of its values (other data at the same address after a reload is
/// not taken for it); at most 8 entries.
pub fn fit_beats_of(sample: &SampleData, bpm: f64) -> f32 {
    if sample.frames() == 0 || !(sample.sample_rate > 0.0) {
        return 0.0;
    }
    let frames = sample.frames() as usize;
    let seconds = frames as f64 / sample.sample_rate;
    let mut found = 0.0;
    if sample.acid_beats <= 0.0 && seconds <= 120.0 {
        let mut print = sample.sample_rate;
        for i in 0..64usize {
            print += sample.left_data()[i * (frames - 1) / 63] as f64 * (i + 1) as f64;
        }
        let key = (sample.left_data().as_ptr() as usize, frames, print.to_bits());
        let known = fit_memo().lock().unwrap().iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        found = match known {
            Some(v) => v,
            None => {
                // FL's middle range; fit_beats takes the octave nearest the project tempo
                let options = Options { min_bpm: 75.0, max_bpm: 150.0, ..Options::default() };
                let right = if sample.is_stereo() { Some(sample.right_data()) } else { None };
                let v = detect(sample.left_data(), right, frames, sample.sample_rate, options).bpm;
                let mut memo = fit_memo().lock().unwrap();
                memo.insert(0, (key, v));
                memo.truncate(8);
                v
            }
        };
    }
    fit_beats(seconds, bpm, sample.acid_beats, found)
}

#[cfg(test)]
mod tests {
    use super::*;

    // issue32_fit_to_tempo_keeps_a_loop_in_time (tests/Issue32Tests.inc)
    #[test]
    fn fit_to_tempo_keeps_a_loop_in_time() {
        let three_bars = 12.0 * 60.0 / 100.0; // 3 bars at 100 BPM in a 128 BPM project
        assert!((fit_beats(three_bars, 128.0, 0.0, 100.0) - 12.0).abs() < 1e-4); // main: 16
        let with_tail = 16.0 * 60.0 / 90.0 + 0.3; // 4 bars at 90 BPM + a 0.3 s tail, at 100 BPM
        assert!((fit_beats(with_tail, 100.0, 0.0, 90.0) - 16.45).abs() < 1e-3); // main: 16 (the loop 2.7 % short)
        assert_eq!(fit_beats(with_tail, 100.0, 6.0, 90.0), 6.0); // a WAV's ACID beats win ("embedded")
        assert!((fit_beats(16.0 * 60.0 / 90.0, 140.0, 0.0, 90.0) - 32.0).abs() < 1e-3); // the octave nearest 140: 180 BPM
        assert_eq!(fit_beats(2.4, 128.0, 0.0, 0.0), 4.0); // nothing known: a power of two, as before
        assert_eq!(time_preset_beats(Meter::new(4, 4)), vec![1.0, 2.0, 4.0, 8.0, 12.0, 16.0]);

        // the whole path: a click loop of 3 bars at 100 BPM with a tail, detected (no ACID chunk)
        let beat_frames = 44100.0 * 60.0 / 100.0;
        let mut s = SampleData { sample_rate: 44100.0, ..Default::default() };
        s.left = vec![0.0f32; (12.0 * beat_frames + 0.25 * 44100.0) as usize];
        for b in 0..12 {
            for i in 0..600usize {
                s.left[(b as f64 * beat_frames) as usize + i] =
                    (if b % 4 == 0 { 0.9 } else { 0.5 }) * (-(i as f32) / 120.0).exp() * (if i % 20 < 10 { 1.0 } else { -1.0 });
            }
        }
        let got = fit_beats_of(&s, 128.0);
        let want = (s.left.len() as f64 / 44100.0 * 100.0 / 60.0) as f32; // 12.42 beats: the loop stays 12 beats long
        assert!((got - want).abs() < 0.05, "got {got}, want {want}");
        // asked twice (the memo): the same answer
        assert_eq!(fit_beats_of(&s, 128.0), got);
    }

    #[test]
    fn fit_beats_of_edges() {
        // no sample / no rate: 0
        assert_eq!(fit_beats_of(&SampleData::default(), 128.0), 0.0);
        assert_eq!(fit_beats_of(&SampleData { sample_rate: 0.0, left: vec![0.5; 100], ..Default::default() }, 128.0), 0.0);
        // ACID beats win without any detection
        let acid = SampleData { sample_rate: 44100.0, left: vec![0.0; 44100], acid_beats: 6.0, ..Default::default() };
        assert_eq!(fit_beats_of(&acid, 128.0), 6.0);
        // silence detects nothing: the power-of-two length at the project tempo (2.4 s at 128 BPM -> 4 beats)
        let silent = SampleData { sample_rate: 44100.0, left: vec![0.0; (2.4 * 44100.0) as usize], ..Default::default() };
        assert_eq!(fit_beats_of(&silent, 128.0), 4.0);
        // fit_beats law edges
        assert_eq!(fit_beats(0.0, 128.0, 0.0, 100.0), 0.0);
        assert_eq!(fit_beats(-1.0, 128.0, 0.0, 100.0), 0.0);
        assert_eq!(fit_beats(1.0, 0.0, 0.0, 0.0), 1.0); // bpm floored to 1: 1/60 beats -> 2^0
        assert!((fit_beats(60.0, 120.0, 0.0, 30.0) - 120.0).abs() < 1e-3); // 30 doubled twice to 120: 60 s = 120 beats
        assert!((fit_beats(60.0, 120.0, 0.0, 480.0) - 120.0).abs() < 1e-3); // 480 halved to 120
        assert_eq!(time_preset_beats(Meter::new(3, 4)), vec![1.0, 2.0, 3.0, 6.0, 9.0, 12.0]);
        assert_eq!(time_preset_beats(Meter::new(6, 8)), vec![0.5, 1.0, 3.0, 6.0, 9.0, 12.0]);
    }
}
