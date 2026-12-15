//! Tempo detection of audio (FL's audio clip "Detect tempo"): an onset-strength curve from band
//! energies, its autocorrelation over the tempo range, and a final snap to the sample's length
//! when the sample is a loop of whole beats. Port of `core/TempoDetect.{h,cpp}`; `fitBeatsOf`
//! needs the sampler's `SampleData` (another crate).

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub min_bpm: f64,       // the range the result is folded into
    pub max_bpm: f64,
    pub whole_bpm: bool,    // FL 2024's "ignore decimals": round the result to a whole BPM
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

// The onset-strength curve (one value per hop of `hop_seconds`).
pub fn onset_curve(left: &[f32], right: Option<&[f32]>, frames: usize, sample_rate: f64, hop_seconds: f64) -> Vec<f32> {
    let mut curve: Vec<f32> = Vec::new();
    if frames == 0 || sample_rate <= 0.0 {
        return curve;
    }
    let hop = 16.max((hop_seconds * sample_rate).round() as usize);
    let hops = frames / hop;
    if hops < 2 {
        return curve;
    }
    // three bands from two one-pole low-passes (~150 Hz and ~2 kHz): kick, body, hats
    let coefficient = |hz: f64| (1.0 - (-2.0 * std::f64::consts::PI * hz / sample_rate).exp()) as f32;
    let (a_low, a_mid) = (coefficient(150.0), coefficient(2000.0));
    let (mut low, mut mid) = (0.0f32, 0.0f32);
    let mut previous = [0.0f32; 3];
    curve.reserve(hops);
    for h in 0..hops {
        let mut e = [0.0f64; 3];
        for i in h * hop..(h + 1) * hop {
            let x = match right { Some(r) => 0.5 * (left[i] + r[i]), None => left[i] };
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
    // a short triangular blur (~±15 ms): pulses a fraction of a hop apart still correlate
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

pub fn detect(left: &[f32], right: Option<&[f32]>, frames: usize, sample_rate: f64, options: &Options) -> Result {
    let mut result = Result::default();
    if sample_rate <= 0.0 || frames < (2.0 * sample_rate) as usize {
        return result;
    }
    // the hop in whole frames (as onset_curve rounds it): its exact length in seconds keeps the tempo unbiased
    let hop_frames = 16.max((0.005 * sample_rate).round() as i64);
    let hop_seconds = hop_frames as f64 / sample_rate;
    // at most two minutes are read (enough for a steady tempo; a long file stays quick)
    let analysed = frames.min((120.0 * sample_rate) as usize);
    let curve = onset_curve(left, right, analysed, sample_rate, hop_seconds);
    let n = curve.len();
    let min_bpm = options.min_bpm.clamp(20.0, 400.0);
    let max_bpm = options.max_bpm.clamp(min_bpm + 1.0, 800.0);
    const HARMONICS: i32 = 4;
    let max_lag = (HARMONICS as f64 * 60.0 / (min_bpm * hop_seconds)).ceil() as usize + 2;
    if n < max_lag + 8 {
        return result;
    }
    let energy: f64 = curve.iter().map(|&x| x as f64 * x as f64).sum();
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
    let at = |lag: f64| {
        let i = lag as usize;
        if i + 1 >= r.len() {
            return 0.0;
        }
        let f = lag - i as f64;
        r[i] * (1.0 - f) + r[i + 1] * f
    };
    // a comb over the period and its multiples, with a mild preference for the middle of the range (geometric)
    let middle = (min_bpm * max_bpm).sqrt();
    let score = |bpm: f64| {
        let period = 60.0 / (bpm * hop_seconds);
        let mut s = 0.0;
        for k in 1..=HARMONICS {
            s += at(period * k as f64) / k as f64;
        }
        let octaves = (bpm / middle).log2();
        s * (-0.5 * octaves * octaves / (1.2 * 1.2)).exp()
    };
    let (mut best, mut best_score, mut total) = (min_bpm, -1.0f64, 0.0f64);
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
    let direct = |lag: f64| {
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
        let fine = |bpm: f64| {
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
        // a loop of whole beats: the length gives the exact tempo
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

#[cfg(test)]
mod tests {
    use super::*;

    // a drum loop: a pitched kick on the beats, noise hats off the beat, a noise snare on 2 and 4, a little noise floor
    fn drums(bpm: f64, seconds: f64, rate: f64, seed: u32) -> Vec<f32> {
        let mut x = vec![0.0f32; (seconds * rate) as usize];
        let mut state = seed.wrapping_mul(2654435761).wrapping_add(1);
        let mut noise = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state as f64 / 4294967296.0 * 2.0 - 1.0) as f32
        };
        let beat = 60.0 / bpm;
        for (i, slot) in x.iter_mut().enumerate() {
            let t = i as f64 / rate;
            let kick = t % beat;
            let hat = (t + beat / 2.0) % beat;
            let snare = (t + beat) % (2.0 * beat);
            *slot = 0.02 * noise()
                + (0.8 * (-kick * 25.0).exp() * (2.0 * std::f64::consts::PI * (50.0 + 80.0 * (-kick * 40.0).exp()) * kick).sin()) as f32
                + (0.15 * (-hat * 60.0).exp()) as f32 * noise()
                + (0.4 * (-snare * 20.0).exp()) as f32 * noise();
        }
        x
    }

    // rea153_detect_tempo_of_drum_loops
    #[test]
    fn detect_tempo_of_drum_loops() {
        let rate = 44100.0;
        // free lengths (not whole beats): the tempo itself within 0.05 BPM
        for bpm in [87.0, 100.0, 128.0, 140.0] {
            let x = drums(bpm, 12.3, rate, bpm as u32);
            let r = detect(&x, None, x.len(), rate, &Options::default());
            assert!((r.bpm - bpm).abs() < 0.05, "bpm {} -> {}", bpm, r.bpm);
            assert!(r.confidence > 0.5, "confidence {}", r.confidence);
        }
        // a loop of exactly 8 beats: its length gives the tempo exactly, and the clip spans 8 beats
        for bpm in [93.0, 127.0, 85.5] {
            let x = drums(bpm, 8.0 * 60.0 / bpm, rate, 3);
            let r = detect(&x, Some(&x), x.len(), rate, &Options::default());
            assert!((r.bpm - bpm).abs() < 0.002);
            assert!((r.beats - 8.0).abs() < 0.001);
        }
        // the range decides the octave: 75 BPM with off-beat hats reads as 150 in 90-180
        {
            let x = drums(75.0, 12.3, rate, 9);
            let mut o = Options { min_bpm: 90.0, max_bpm: 180.0, ..Options::default() };
            assert!((detect(&x, None, x.len(), rate, &o).bpm - 150.0).abs() < 0.1);
            o.min_bpm = 60.0;
            o.max_bpm = 120.0;
            o.whole_bpm = true;
            assert_eq!(detect(&x, None, x.len(), rate, &o).bpm, 75.0);
        }
        // silence and too-short audio: no tempo
        let silence = vec![0.0f32; (4.0 * rate) as usize];
        assert_eq!(detect(&silence, None, silence.len(), rate, &Options::default()).bpm, 0.0);
        assert_eq!(detect(&silence, None, 1000, rate, &Options::default()).bpm, 0.0);
    }
}
