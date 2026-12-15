//! "Find similar samples" for the Browser. Port of the model half of `core/SampleSimilarity.{h,cpp}`.
//!
//! Round 190as, docs/analise/REA_rodada190as.md §1. FL Studio sends a query to the FL Cloud service; LYNX analyses
//! the user's own files on this machine:
//!
//!  - `analyse`: one fixed vector of 49 numbers per file from its first 20 s (after leading silence): tone (12 MFCC
//!    means and deviations, spectral centre, its movement, flatness), shape (length, attack, where the energy sits,
//!    decay, sustain), rhythm (number and rate of onsets, how regular they are, the period) and pitch classes (chroma).
//!  - `Index`: the vectors of the analysed files, by path, kept in one bounded binary file between sessions.
//!  - `rank`: every dimension is scaled by its spread over the index, groups are weighted (tone and shape most), the
//!    nearest files come first.
//!
//! The `Service` (the background worker and the answering thread) is not ported: it is threading and file decoding,
//! not model logic (see `PORTING.md`).

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Mutex;

use lynx_dsp::complex::C32;

pub const FEATURE_COUNT: usize = 49;
/// of each file, after its leading silence
pub const ANALYSED_SECONDS: f64 = 20.0;
/// the index stops growing here (about 45 MB on disk)
pub const MAX_INDEXED_FILES: usize = 150000;
/// larger files are not analysed
pub const MAX_FILE_BYTES: i64 = 200 * 1024 * 1024;

pub type Features = [f32; FEATURE_COUNT];

// The layout of the vector (featureCount = 49)
const F_MFCC_MEAN: usize = 0;
const F_MFCC_DEV: usize = 12;
const F_CENTRE: usize = 24;
const F_CENTRE_DEV: usize = 25;
const F_FLATNESS: usize = 26;
const F_LENGTH: usize = 27;
const F_ATTACK: usize = 28;
const F_ENERGY_CENTRE: usize = 29;
const F_DECAY: usize = 30;
const F_SUSTAIN: usize = 31;
const F_ONSETS: usize = 32;
const F_ONSET_RATE: usize = 33;
const F_REGULAR: usize = 34;
const F_PERIOD: usize = 35;
const F_CHROMA: usize = 36;
const F_TONAL: usize = 48;

const MEL_BANDS: usize = 26;
const MFCC_COUNT: usize = 12;

/// The weight of each dimension: a group's weight shared by its dimensions (tuned on FL's packs: the share of the
/// 10 nearest files that sit in the query's own folder).
struct Group {
    first: usize,
    count: usize,
    weight: f32,
}

const GROUPS: [Group; 7] = [
    Group { first: F_MFCC_MEAN, count: 12, weight: 1.0 }, // tone
    Group { first: F_MFCC_DEV, count: 12, weight: 0.2 },  // how the tone moves
    Group { first: F_CENTRE, count: 3, weight: 0.5 },     // brightness, noisiness
    Group { first: F_LENGTH, count: 5, weight: 3.0 },     // shape in time
    Group { first: F_ONSETS, count: 4, weight: 0.4 },     // rhythm (kept above what the drum-heavy tuning set asks for: loops)
    Group { first: F_CHROMA, count: 12, weight: 0.15 },   // pitch classes (the same)
    Group { first: F_TONAL, count: 1, weight: 0.05 },
];

fn make_weights() -> Features {
    let mut w = [0.0f32; FEATURE_COUNT];
    for g in &GROUPS {
        for i in 0..g.count {
            w[g.first + i] = g.weight / g.count as f32;
        }
    }
    w
}

fn hz_to_mel(hz: f64) -> f64 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

/// In-place radix-2 FFT (the C++ has its own; the complex values are `lynx-dsp`'s).
fn fft(a: &mut [C32]) {
    let n = a.len();
    let mut j = 0;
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
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        let step = C32::new(angle.cos() as f32, angle.sin() as f32);
        for i in (0..n).step_by(len) {
            let mut w = C32::new(1.0, 0.0);
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = a[i + k + len / 2] * w;
                a[i + k] = u + v;
                a[i + k + len / 2] = u - v;
                w = w * step;
            }
        }
        len <<= 1;
    }
}

/// The feature vector of mono audio (any sample rate from 8 kHz); false when it is silent or too short to analyse.
pub fn analyse(mono: Option<&[f32]>, frames: usize, sample_rate: f64, out: &mut Features) -> bool {
    out.fill(0.0);
    let Some(mono) = mono else { return false };
    if frames < 16 || !(sample_rate >= 8000.0) || sample_rate > 768000.0 {
        return false;
    }

    let mut peak = 0.0f32;
    for &v in mono.iter().take(frames) {
        let a = v.abs();
        if a.is_finite() {
            peak = peak.max(a);
        }
    }
    if peak < 1.0e-4 {
        return false;
    }

    // the sound itself: from the first sample above −60 dB of the peak, at most analysedSeconds, to the last one
    let floor_level = peak * 0.001;
    let mut start = 0;
    while start < frames && !(mono[start].abs() > floor_level) {
        start += 1;
    }
    let mut n = (frames - start).min((sample_rate * ANALYSED_SECONDS) as usize);
    while n > 1 && !(mono[start + n - 1].abs() > floor_level) {
        n -= 1;
    }
    if n < 16 {
        return false;
    }
    let gain = 1.0 / peak;
    let sample = |i: usize| -> f32 {
        let v = if i < n { mono[start + i] * gain } else { 0.0 };
        if v.is_finite() { v } else { 0.0 }
    };

    let mut size = 256;
    while (size as f64) < sample_rate * 0.04 {
        size *= 2;
    }
    let hop = size / 4;
    let frame_count = if n > size { 1 + (n - size + hop - 1) / hop } else { 1 };
    let bins = size / 2 + 1;
    let bin_hz = sample_rate / size as f64;

    // triangular mel filters, 30 Hz .. 16 kHz (the bands above half the sample rate stay empty)
    let mut band_of = vec![-2i32; bins]; // -2: outside the filters; -1: only on the rise of band 0
    let mut band_up = vec![0.0f32; bins]; // the bin's share of band bandOf+1 (the rest goes to bandOf)
    {
        let lo = hz_to_mel(30.0);
        let hi = hz_to_mel(16000.0);
        let step = (hi - lo) / (MEL_BANDS + 1) as f64;
        for k in 0..bins {
            let mel = hz_to_mel(k as f64 * bin_hz);
            let pos = (mel - lo) / step - 1.0; // 0 = the centre of band 0
            if pos <= -1.0 || pos >= MEL_BANDS as f64 {
                continue;
            }
            let below = pos.floor() as i32;
            band_of[k] = below;
            band_up[k] = (pos - below as f64) as f32;
        }
    }
    let mut pitch_class = vec![-1i32; bins];
    for k in 1..bins {
        let hz = k as f64 * bin_hz;
        if (65.0..=2100.0).contains(&hz) {
            pitch_class[k] = ((12.0 * (hz / 440.0).log2()).round() as i32 + 69 + 1200) % 12;
        }
    }
    let window: Vec<f32> = (0..size)
        .map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / size as f64).cos()) as f32)
        .collect();
    let mut cos_table = [[0.0f32; MEL_BANDS]; MFCC_COUNT];
    for (c, row) in cos_table.iter_mut().enumerate() {
        for (b, v) in row.iter_mut().enumerate() {
            *v = (std::f64::consts::PI * (c + 1) as f64 * (b as f64 + 0.5) / MEL_BANDS as f64).cos() as f32;
        }
    }

    let mut buffer = vec![C32::default(); size];
    let mut flux = vec![0.0f32; frame_count];
    let mut previous = [-8.0f32; MEL_BANDS];
    let mut weight_sum = 0.0f64;
    let mut mfcc_sum = [0.0f64; MFCC_COUNT];
    let mut mfcc_squares = [0.0f64; MFCC_COUNT];
    let mut centre_sum = 0.0f64;
    let mut centre_squares = 0.0f64;
    let mut flat_sum = 0.0f64;
    let mut chroma = [0.0f64; 12];

    for f in 0..frame_count {
        for i in 0..size {
            buffer[i] = C32::new(sample(f * hop + i) * window[i], 0.0);
        }
        fft(&mut buffer);

        let mut mel = [0.0f32; MEL_BANDS];
        let mut energy = 0.0f64;
        let mut moment = 0.0f64;
        for k in 1..bins {
            let c = buffer[k];
            let p = c.re * c.re + c.im * c.im;
            energy += p as f64;
            moment += p as f64 * k as f64;
            let b = band_of[k];
            if b >= -1 {
                if b >= 0 {
                    mel[b as usize] += p * (1.0 - band_up[k]);
                }
                if (b + 1) < MEL_BANDS as i32 {
                    mel[(b + 1) as usize] += p * band_up[k];
                }
            }
            if pitch_class[k] >= 0 {
                chroma[pitch_class[k] as usize] += p as f64;
            }
        }
        let mut log_mel = [0.0f32; MEL_BANDS];
        let mut log_sum = 0.0f64;
        let mut linear = 0.0f64;
        let scale = 1.0f32 / (size * size) as f32;
        for b in 0..MEL_BANDS {
            let m = mel[b] * scale;
            log_mel[b] = (m + 1.0e-8).log10();
            log_sum += ((m as f64) + 1.0e-10).ln();
            linear += m as f64;
            flux[f] += (log_mel[b] - previous[b]).max(0.0);
            previous[b] = log_mel[b];
        }
        let weight = energy.sqrt() / size as f64; // the frame's level: quiet tails count little
        if !(weight > 1.0e-6) {
            continue;
        }
        weight_sum += weight;
        for c in 0..MFCC_COUNT {
            let mut v = 0.0f32;
            for b in 0..MEL_BANDS {
                v += log_mel[b] * cos_table[c][b];
            }
            mfcc_sum[c] += weight * v as f64;
            mfcc_squares[c] += weight * v as f64 * v as f64;
        }
        let centre = ((moment / energy * bin_hz).max(20.0) / 1000.0).log2();
        centre_sum += weight * centre;
        centre_squares += weight * centre * centre;
        flat_sum += weight * ((log_sum / MEL_BANDS as f64).exp() / (linear / MEL_BANDS as f64 + 1.0e-10));
    }
    if !(weight_sum > 0.0) {
        return false;
    }

    for c in 0..MFCC_COUNT {
        let mean = mfcc_sum[c] / weight_sum;
        out[F_MFCC_MEAN + c] = mean as f32;
        out[F_MFCC_DEV + c] = (0.0f64.max(mfcc_squares[c] / weight_sum - mean * mean)).sqrt() as f32;
    }
    let centre = centre_sum / weight_sum;
    out[F_CENTRE] = centre as f32;
    out[F_CENTRE_DEV] = (0.0f64.max(centre_squares / weight_sum - centre * centre)).sqrt() as f32;
    out[F_FLATNESS] = (flat_sum / weight_sum) as f32;

    // shape: the level every 2 ms
    let seconds = n as f64 / sample_rate;
    {
        let step = 1.max((sample_rate * 0.002) as usize);
        let count = n.div_ceil(step);
        let mut level = vec![0.0f32; count];
        for i in 0..n {
            level[i / step] = level[i / step].max(sample(i).abs());
        }
        let (mut top, mut first10, mut first90, mut last10) = (0usize, count, count, 0usize);
        let (mut sum, mut moment) = (0.0f64, 0.0f64);
        for (i, &v) in level.iter().enumerate() {
            if v > level[top] {
                top = i;
            }
            sum += v as f64;
            moment += v as f64 * i as f64;
        }
        for (i, &v) in level.iter().enumerate() {
            if v >= 0.1 && first10 == count {
                first10 = i;
            }
            if v >= 0.9 && first90 == count {
                first90 = i;
            }
            if v >= 0.1 {
                last10 = i;
            }
        }
        let step_seconds = step as f64 / sample_rate;
        out[F_LENGTH] = (seconds + 0.001).log10() as f32;
        let attack = if first90 > first10 && first90 < count { (first90 - first10) as f64 } else { 0.0 };
        out[F_ATTACK] = (attack * step_seconds + 0.001).log10() as f32;
        out[F_ENERGY_CENTRE] = if sum > 0.0 { (moment / sum / count as f64) as f32 } else { 0.5 };
        let decay = if last10 > top { (last10 - top) as f64 } else { 0.0 };
        out[F_DECAY] = (decay * step_seconds + 0.001).log10() as f32;
        out[F_SUSTAIN] = (sum / count as f64) as f32;
    }

    // rhythm: onsets = peaks of the spectral rise; regularity = how well the rise repeats (60..300 per minute)
    {
        let frame_seconds = hop as f64 / sample_rate;
        let mut mean = 0.0f64;
        let mut squares = 0.0f64;
        for &v in &flux {
            mean += v as f64;
            squares += v as f64 * v as f64;
        }
        mean /= frame_count as f64;
        let deviation = 0.0f64.max(squares / frame_count as f64 - mean * mean).sqrt();
        let threshold = mean + deviation;
        let gap = 1.max((0.06 / frame_seconds) as usize);
        let mut onsets = 0i32;
        let mut last_onset = 0usize;
        for i in 0..frame_count {
            if flux[i] < threshold as f32 || flux[i] <= 0.0 {
                continue;
            }
            let mut is_peak = true;
            let from = if i > 3 { i - 3 } else { 0 };
            for j in from..(frame_count.min(i + 4)) {
                if is_peak && flux[j] > flux[i] {
                    is_peak = false;
                }
            }
            if is_peak && (onsets == 0 || i - last_onset >= gap) {
                onsets += 1;
                last_onset = i;
            }
        }
        onsets = onsets.max(1);
        out[F_ONSETS] = ((onsets as f64).log2()) as f32;
        out[F_ONSET_RATE] = (1.0 + onsets as f64 / seconds.max(0.05)).log2() as f32;

        let mut regular = 0.0f64;
        let mut period = 0.0f64;
        if seconds >= 1.0 && deviation > 0.0 {
            let min_lag = 1.max((0.2 / frame_seconds) as usize);
            let max_lag = ((1.0 / frame_seconds) as usize).min(frame_count / 2);
            let zero = deviation * deviation * frame_count as f64;
            for lag in min_lag..=max_lag {
                let mut r = 0.0f64;
                for i in 0..frame_count.saturating_sub(lag) {
                    r += (flux[i] as f64 - mean) * (flux[i + lag] as f64 - mean);
                }
                r /= zero;
                if r > regular {
                    regular = r;
                    period = (lag as f64 * frame_seconds).log2();
                }
            }
        }
        out[F_REGULAR] = regular.min(1.0) as f32;
        out[F_PERIOD] = if regular > 0.15 { period as f32 } else { -3.0 };
    }

    // pitch classes: their share of the energy, and how much one stands out
    {
        let total: f64 = chroma.iter().sum();
        let mut top = 0.0f64;
        for i in 0..12 {
            let share = if total > 0.0 { chroma[i] / total } else { 1.0 / 12.0 };
            out[F_CHROMA + i] = share as f32;
            top = top.max(share);
        }
        out[F_TONAL] = top as f32;
    }

    out.iter().all(|v| v.is_finite())
}

/// How alike a distance reads, 0..100 (100 = the same).
pub fn percent(distance: f32) -> i32 {
    if !(distance >= 0.0) {
        return 0;
    }
    (100.0 * (-(distance as f64) / 3.0).exp()).round() as i32
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: String,
    /// of the file when it was analysed
    pub size: i64,
    pub time: i64,
    /// false: the file could not be decoded or is silent (kept so it is not retried)
    pub valid: bool,
    pub features: Features,
}

impl Default for Entry {
    fn default() -> Self {
        Self { path: String::new(), size: 0, time: 0, valid: false, features: [0.0; FEATURE_COUNT] }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub path: String,
    /// 0 = the same sound; grows with the difference
    pub distance: f32,
}

const MAGIC: &[u8; 8] = b"LYNXSIM1";

/// The analysed files' vectors, by path.
pub struct Index {
    entries: Vec<Entry>,
    by_path: HashMap<String, usize>,
    valid: usize,
    scale_dirty: Cell<bool>,
    mean: Cell<Features>,
    deviation: Cell<Features>,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            by_path: HashMap::new(),
            valid: 0,
            scale_dirty: Cell::new(true),
            mean: Cell::new([0.0; FEATURE_COUNT]),
            deviation: Cell::new([0.0; FEATURE_COUNT]),
        }
    }
}

impl Index {
    /// Adds or replaces the entry of `entry.path`; false when the index is full and the path is new.
    pub fn put(&mut self, entry: Entry) -> bool {
        if let Some(&at) = self.by_path.get(&entry.path) {
            let old = &mut self.entries[at];
            self.valid += entry.valid as usize;
            self.valid -= old.valid as usize;
            *old = entry;
            self.scale_dirty.set(true);
            return true;
        }
        if self.entries.len() >= MAX_INDEXED_FILES {
            return false;
        }
        self.valid += entry.valid as usize;
        self.by_path.insert(entry.path.clone(), self.entries.len());
        self.entries.push(entry);
        self.scale_dirty.set(true);
        true
    }

    pub fn find(&self, path: &str) -> Option<&Entry> {
        self.by_path.get(path).map(|&at| &self.entries[at])
    }

    pub fn remove(&mut self, path: &str) -> bool {
        let Some(at) = self.by_path.remove(path) else { return false };
        self.valid -= self.entries[at].valid as usize;
        self.entries.swap_remove(at);
        if at < self.entries.len() {
            self.by_path.insert(self.entries[at].path.clone(), at);
        }
        self.scale_dirty.set(true);
        true
    }

    /// Drops the entries directly in `folder` whose file name is not in `names` (the folder was listed again).
    pub fn prune(&mut self, folder: &str, names: &[String], separator: char) -> i32 {
        let mut prefix = folder.to_string();
        if prefix.is_empty() || !prefix.ends_with(separator) {
            prefix.push(separator);
        }
        let mut gone = Vec::new();
        for e in &self.entries {
            if e.path.len() <= prefix.len() || !e.path.starts_with(&prefix) {
                continue;
            }
            let name = &e.path[prefix.len()..];
            if name.contains(separator) {
                continue; // in a subfolder
            }
            if !names.iter().any(|n| n == name) {
                gone.push(e.path.clone());
            }
        }
        for path in &gone {
            self.remove(path);
        }
        gone.len() as i32
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.by_path.clear();
        self.valid = 0;
        self.scale_dirty.set(true);
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    pub fn valid_count(&self) -> usize {
        self.valid
    }

    pub fn all(&self) -> &[Entry] {
        &self.entries
    }

    fn update_scale(&self) {
        if !self.scale_dirty.replace(false) {
            return;
        }
        let mut sum = [0.0f64; FEATURE_COUNT];
        let mut squares = [0.0f64; FEATURE_COUNT];
        for e in &self.entries {
            if !e.valid {
                continue;
            }
            for d in 0..FEATURE_COUNT {
                sum[d] += e.features[d] as f64;
                squares[d] += e.features[d] as f64 * e.features[d] as f64;
            }
        }
        let mut mean = [0.0f32; FEATURE_COUNT];
        let mut deviation = [0.0f32; FEATURE_COUNT];
        for d in 0..FEATURE_COUNT {
            let m = if self.valid > 0 { sum[d] / self.valid as f64 } else { 0.0 };
            mean[d] = m as f32;
            let dev = if self.valid > 1 { 0.0f64.max(squares[d] / self.valid as f64 - m * m).sqrt() } else { 0.0 };
            deviation[d] = (dev as f32).max(1.0e-3);
        }
        self.mean.set(mean);
        self.deviation.set(deviation);
    }

    /// The files most like `query` (never `exclude`), nearest first, at most `max`; only those under `roots` when given.
    pub fn rank(&self, query: &Features, exclude: &str, roots: &[String], max: usize) -> Vec<Match> {
        let weights = make_weights();
        self.update_scale();
        let deviation = self.deviation.get();
        let mut scale = [0.0f32; FEATURE_COUNT];
        for d in 0..FEATURE_COUNT {
            scale[d] = weights[d] / (deviation[d] * deviation[d]);
        }

        let mut scored: Vec<(f32, usize)> = Vec::with_capacity(self.valid);
        for (i, e) in self.entries.iter().enumerate() {
            if !e.valid || e.path == exclude {
                continue;
            }
            if !roots.is_empty() && !roots.iter().any(|r| crate::searchindex::is_under(&e.path, r)) {
                continue;
            }
            let mut distance = 0.0f32;
            for d in 0..FEATURE_COUNT {
                let delta = query[d] - e.features[d];
                distance += scale[d] * delta * delta;
            }
            scored.push((distance, i));
        }
        scored.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| self.entries[a.1].path.cmp(&self.entries[b.1].path)));
        scored.truncate(max.min(scored.len()));
        scored.iter().map(|&(distance, i)| Match { path: self.entries[i].path.clone(), distance }).collect()
    }

    /// The index file: "LYNXSIM1", then the entries (little-endian).
    pub fn to_bytes(&self) -> Vec<u8> {
        fn put32(s: &mut Vec<u8>, v: u32) {
            s.extend_from_slice(&v.to_le_bytes());
        }
        fn put64(s: &mut Vec<u8>, v: u64) {
            s.extend_from_slice(&v.to_le_bytes());
        }
        let mut s = MAGIC.to_vec();
        put32(&mut s, FEATURE_COUNT as u32);
        put32(&mut s, self.entries.len() as u32);
        for e in &self.entries {
            put32(&mut s, e.path.len() as u32);
            s.extend_from_slice(e.path.as_bytes());
            put64(&mut s, e.size as u64);
            put64(&mut s, e.time as u64);
            s.push(e.valid as u8);
            if e.valid {
                for v in e.features {
                    put32(&mut s, v.to_bits());
                }
            }
        }
        s
    }

    pub fn from_bytes(&mut self, bytes: &[u8]) -> bool {
        fn get32(b: &[u8], at: &mut usize) -> Option<u32> {
            let a: [u8; 4] = b.get(*at..*at + 4)?.try_into().ok()?;
            *at += 4;
            Some(u32::from_le_bytes(a))
        }
        fn get64(b: &[u8], at: &mut usize) -> Option<u64> {
            let a: [u8; 8] = b.get(*at..*at + 8)?.try_into().ok()?;
            *at += 8;
            Some(u64::from_le_bytes(a))
        }
        self.clear();
        if bytes.len() < 16 || &bytes[0..8] != MAGIC {
            return false;
        }
        let mut at = 8;
        let (Some(features), Some(count)) = (get32(bytes, &mut at), get32(bytes, &mut at)) else { return false };
        if features != FEATURE_COUNT as u32 {
            return false;
        }
        for _ in 0..count {
            if self.entries.len() >= MAX_INDEXED_FILES {
                break;
            }
            let mut e = Entry::default();
            let Some(length) = get32(bytes, &mut at) else { break };
            if length > 32768 || at + length as usize > bytes.len() {
                break; // a cut file: what was read stays
            }
            e.path = String::from_utf8_lossy(&bytes[at..at + length as usize]).into_owned();
            at += length as usize;
            let (Some(size), Some(time)) = (get64(bytes, &mut at), get64(bytes, &mut at)) else { break };
            if at >= bytes.len() {
                break;
            }
            e.size = size as i64;
            e.time = time as i64;
            e.valid = bytes[at] != 0;
            at += 1;
            if e.valid {
                let mut ok = true;
                for v in &mut e.features {
                    let Some(bits) = get32(bytes, &mut at) else {
                        ok = false;
                        break;
                    };
                    *v = f32::from_bits(bits);
                    ok = ok && v.is_finite();
                }
                if !ok {
                    break;
                }
            }
            self.put(e);
        }
        true
    }
}

// --- the worker --------------------------------------------------------------------------------------------------------

/// What the service shows the UI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// analysed files in the index (usable ones)
    pub files: usize,
    /// the index file was read (or there was none)
    pub loaded: bool,
    /// a pass is analysing
    pub busy: bool,
    /// ... but waits while LYNX plays / renders
    pub paused: bool,
    /// the index reached maxIndexedFiles
    pub full: bool,
    /// files analysed by the running pass
    pub analysed: usize,
    /// the folder the pass is in
    pub current: String,
}

#[derive(Clone, Debug, Default)]
pub struct QueryResult {
    pub id: u64,
    /// the file asked about
    pub query: String,
    /// nearest first
    pub matches: Vec<Match>,
    /// the file could not be analysed (not audio, silent, unreadable)
    pub failed: bool,
    /// the pass is still analysing: more files can turn up
    pub partial: bool,
    /// files compared
    pub searched: usize,
}

/// The callbacks the service runs on. Unlike `search::FileSystem` they cross two threads, so they are
/// `Send + Sync` (the C++ uses `std::function` in both threads the same way).
#[derive(Default)]
pub struct Callbacks {
    /// folder listings (the Browser's)
    pub list: Option<Box<dyn Fn(&str) -> crate::searchindex::FolderListing + Send + Sync>>,
    pub folder_time: Option<Box<dyn Fn(&str) -> i64 + Send + Sync>>,
    pub separator: Option<char>,
    /// the file's size and time; None: no such file
    pub stat: Option<Box<dyn Fn(&str) -> Option<(i64, i64)> + Send + Sync>>,
    /// the file's first `seconds` as mono; None when it can't be read. Called on the worker and the answering
    /// thread, at the same time when a query comes in while the pass analyses a file.
    pub decode: Option<Box<dyn Fn(&str, f64) -> Option<(Vec<f32>, f64)> + Send + Sync>>,
    /// an audio file LYNX can analyse (by name)
    pub accepts: Option<Box<dyn Fn(&str) -> bool + Send + Sync>>,
    /// the index file's bytes (empty when there is none)
    pub load: Option<Box<dyn Fn() -> Vec<u8> + Send + Sync>>,
    pub save: Option<Box<dyn Fn(&[u8]) + Send + Sync>>,
    /// (worker threads)
    pub status_changed: Option<Box<dyn Fn() + Send + Sync>>,
    /// LYNX is playing, recording or rendering
    pub should_pause: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    /// rest as long as each file took (tests: off)
    pub throttle: bool,
}

struct Query {
    id: u64,
    path: String,
    roots: Vec<String>,
    max: usize,
    done: Option<Box<dyn Fn(&QueryResult) + Send>>,
}

struct State {
    stopping: bool,
    /// the index file is being read (before any query or pass)
    loading: bool,
    /// a query is being answered
    answering: bool,
    /// the worker is in a pass (until its status is updated)
    pass_running: bool,
    pending: Option<Query>,
    latest: u64,
    /// each: the folders still to walk (a stack)
    passes: std::collections::VecDeque<Vec<String>>,
    status: Status,
}

struct Shared {
    callbacks: Callbacks,
    index: Mutex<Index>,
    dirty: std::sync::atomic::AtomicBool,
    lock: Mutex<State>,
    wake: std::sync::Condvar,
    idle_wake: std::sync::Condvar,
}

impl Shared {
    fn set_status(&self, change: impl FnOnce(&mut Status), notify: bool) {
        {
            let mut st = self.lock.lock().unwrap();
            change(&mut st.status);
        }
        if notify {
            if let Some(cb) = &self.callbacks.status_changed {
                cb();
            }
        }
    }

    fn interrupted(&self) -> bool {
        self.lock.lock().unwrap().stopping
    }

    fn rest(&self, worked_seconds: f64) {
        if !self.callbacks.throttle {
            return;
        }
        let st = self.lock.lock().unwrap();
        drop(self.wake.wait_timeout_while(st, std::time::Duration::from_secs_f64(worked_seconds.clamp(0.002, 0.5)), |s| !s.stopping));
    }

    fn load_index(&self) {
        let bytes = self.callbacks.load.as_ref().map(|f| f()).unwrap_or_default();
        let files;
        {
            let mut index = self.index.lock().unwrap();
            if !bytes.is_empty() {
                index.from_bytes(&bytes);
            }
            files = index.valid_count();
        }
        self.set_status(|s| {
            s.loaded = true;
            s.files = files;
        }, true);
    }

    fn save_index(&self) {
        if !self.dirty.swap(false, std::sync::atomic::Ordering::SeqCst) || self.callbacks.save.is_none() {
            return;
        }
        let bytes = self.index.lock().unwrap().to_bytes();
        if let Some(save) = &self.callbacks.save {
            save(&bytes);
        }
    }

    fn analyse_file(&self, path: &str, entry: &mut Entry) -> bool {
        *entry = Entry { path: path.to_string(), ..Entry::default() };
        let Some(stat) = &self.callbacks.stat else { return false };
        let Some((size, time)) = stat(path) else { return false }; // no such file: nothing to remember
        entry.size = size;
        entry.time = time;
        if entry.size <= MAX_FILE_BYTES {
            if let Some(decode) = &self.callbacks.decode {
                // (a little more than is analysed: the leading silence is skipped)
                if let Some((mono, rate)) = decode(path, ANALYSED_SECONDS + 2.0) {
                    entry.valid = analyse(Some(&mono), mono.len(), rate, &mut entry.features);
                }
            }
        }
        true
    }

    fn run_query(&self, query: &Query) {
        let mut result = QueryResult { id: query.id, query: query.path.clone(), ..QueryResult::default() };

        let exists = self.callbacks.stat.as_ref().and_then(|stat| stat(&query.path));
        let mut known = self.index.lock().unwrap().find(&query.path).cloned();
        if let Some((size, time)) = exists {
            if known.as_ref().is_none_or(|k| k.size != size || k.time != time) {
                let mut fresh = Entry::default();
                if self.analyse_file(&query.path, &mut fresh) {
                    self.index.lock().unwrap().put(fresh.clone()); // (a full index keeps answering for the files it has)
                    self.dirty.store(true, std::sync::atomic::Ordering::SeqCst);
                    known = Some(fresh);
                }
            }
        }
        match &known {
            Some(k) if k.valid => {
                let index = self.index.lock().unwrap();
                result.matches = index.rank(&k.features, &query.path, &query.roots, query.max);
                result.searched = index.valid_count();
            }
            _ => result.failed = true,
        }
        {
            let st = self.lock.lock().unwrap();
            if st.stopping || st.latest != query.id {
                return; // a newer query (or cancel): this answer is not wanted
            }
            result.partial = !st.passes.is_empty();
        }
        if let Some(done) = &query.done {
            done(&result);
        }
    }

    fn run_pass(&self, folders: &mut Vec<String>) -> bool {
        use std::time::{Duration, Instant};
        let mut last_save = Instant::now();
        let separator = self.callbacks.separator.unwrap_or('/');
        while let Some(folder) = folders.last().cloned() {
            if self.interrupted() {
                return false;
            }
            self.set_status(|s| s.current = folder.clone(), true);
            let listing = self.callbacks.list.as_ref().map(|f| f(&folder)).unwrap_or_default();
            {
                let mut index = self.index.lock().unwrap();
                let names: &[String] = if listing.exists { &listing.files } else { &[] };
                if index.prune(&folder, names, separator) > 0 {
                    self.dirty.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
            for name in &listing.files {
                if let Some(accepts) = &self.callbacks.accepts {
                    if !accepts(name) {
                        continue;
                    }
                }
                let mut path = folder.clone();
                if path.is_empty() || !path.ends_with(separator) {
                    path.push(separator);
                }
                path.push_str(name);
                {
                    let index = self.index.lock().unwrap();
                    if index.find(&path).is_some() {
                        continue;
                    }
                    if index.size() >= MAX_INDEXED_FILES {
                        self.set_status(|s| s.full = true, false);
                        break;
                    }
                }
                // LYNX is playing, recording or rendering: the pass waits
                while self.callbacks.should_pause.as_ref().is_some_and(|f| f()) {
                    self.set_status(|s| s.paused = true, false);
                    let st = self.lock.lock().unwrap();
                    let (st, _) = self.wake.wait_timeout_while(st, Duration::from_millis(250), |s| !s.stopping).unwrap();
                    if st.stopping {
                        break;
                    }
                }
                // a query is served first: the pass goes on once it is answered (the answer has its own thread)
                {
                    let st = self.lock.lock().unwrap();
                    drop(self.wake.wait_while(st, |s| !(s.stopping || (s.pending.is_none() && !s.answering))));
                }
                if self.interrupted() {
                    return false;
                }
                {
                    let index = self.index.lock().unwrap();
                    if index.find(&path).is_some() {
                        continue; // (that query analysed it)
                    }
                }

                let began = Instant::now();
                let mut entry = Entry::default();
                if self.analyse_file(&path, &mut entry) {
                    let files;
                    {
                        let mut index = self.index.lock().unwrap();
                        index.put(entry);
                        files = index.valid_count();
                    }
                    self.dirty.store(true, std::sync::atomic::Ordering::SeqCst);
                    let mut notify = false;
                    self.set_status(|s| {
                        s.files = files;
                        s.paused = false;
                        s.analysed += 1;
                        notify = s.analysed % 50 == 0;
                    }, false);
                    if notify {
                        if let Some(cb) = &self.callbacks.status_changed {
                            cb();
                        }
                    }
                }
                if last_save.elapsed() > Duration::from_secs(60) {
                    self.save_index();
                    last_save = Instant::now();
                }
                self.rest(began.elapsed().as_secs_f64());
            }
            if self.interrupted() {
                return false; // (the folder stays on the stack: its files already analysed are skipped next time)
            }
            folders.pop();
            for sub in listing.subfolders.iter().rev() {
                let mut s = folder.clone();
                if s.is_empty() || !s.ends_with(separator) {
                    s.push(separator);
                }
                folders.push(format!("{s}{sub}"));
            }
        }
        true
    }
}

fn answer(shared: std::sync::Arc<Shared>) {
    shared.load_index();
    {
        shared.lock.lock().unwrap().loading = false;
    }
    shared.wake.notify_all();
    shared.idle_wake.notify_all();
    loop {
        let query;
        {
            let mut st = shared.lock.lock().unwrap();
            st = shared.wake.wait_while(st, |s| !(s.stopping || s.pending.is_some())).unwrap();
            if st.stopping {
                break;
            }
            query = st.pending.take().unwrap();
            st.answering = true;
        }
        shared.run_query(&query);
        {
            shared.lock.lock().unwrap().answering = false;
        }
        shared.wake.notify_all(); // (the pass goes on)
        shared.idle_wake.notify_all();
    }
}

fn run(shared: std::sync::Arc<Shared>) {
    // The C++ lowers this thread's priority here; that is an OS scheduling hint, left to the host.
    loop {
        let mut folders;
        {
            let mut st = shared.lock.lock().unwrap();
            st = shared.wake.wait_while(st, |s| !(s.stopping || (!s.loading && !s.passes.is_empty()))).unwrap();
            if st.stopping {
                break;
            }
            folders = st.passes.front().cloned().unwrap();
            st.pass_running = true;
        }
        shared.set_status(|s| s.busy = true, true);
        let finished = shared.run_pass(&mut folders);
        let idle;
        {
            let mut st = shared.lock.lock().unwrap();
            if finished {
                st.passes.pop_front();
            } else if !st.passes.is_empty() {
                st.passes.front_mut().map(|f| *f = folders); // (closing: the pass goes on from here next time)
            }
            idle = st.passes.is_empty();
        }
        if finished || idle {
            shared.save_index();
        }
        shared.set_status(|s| {
            s.busy = !idle;
            s.paused = false;
            if idle {
                s.current.clear();
                s.analysed = 0;
            }
        }, true);
        {
            shared.lock.lock().unwrap().pass_running = false;
        }
        shared.idle_wake.notify_all();
    }
}

/// The background pass and the answering thread, with the index kept between sessions.
pub struct Service {
    shared: std::sync::Arc<Shared>,
    asker: Option<std::thread::JoinHandle<()>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Service {
    pub fn new(callbacks: Callbacks) -> Self {
        let shared = std::sync::Arc::new(Shared {
            callbacks,
            index: Mutex::new(Index::default()),
            dirty: std::sync::atomic::AtomicBool::new(false),
            lock: Mutex::new(State {
                stopping: false,
                loading: true,
                answering: false,
                pass_running: false,
                pending: None,
                latest: 0,
                passes: std::collections::VecDeque::new(),
                status: Status::default(),
            }),
            wake: std::sync::Condvar::new(),
            idle_wake: std::sync::Condvar::new(),
        });
        let asker = {
            let shared = shared.clone();
            std::thread::spawn(move || answer(shared))
        };
        let worker = {
            let shared = shared.clone();
            std::thread::spawn(move || run(shared))
        };
        Self { shared, asker: Some(asker), worker: Some(worker) }
    }

    /// A background pass over these folders: new files are analysed, files gone from a listed folder are dropped.
    pub fn refresh(&self, roots: Vec<String>) {
        if roots.is_empty() {
            return;
        }
        {
            let mut st = self.shared.lock.lock().unwrap();
            let mut roots = roots;
            roots.reverse(); // (a stack: the first root is walked first)
            st.passes.push_back(roots);
            st.status.busy = true; // (at once: an answer given before the worker starts is already "partial")
        }
        self.shared.wake.notify_all();
    }

    /// The files most like `path` under `roots` (all when empty). Replaces a query still waiting. `done` is called on
    /// the answering thread, never after a newer `find_similar` or `cancel`. Returns the query's id (`Result::id`).
    pub fn find_similar(
        &self,
        path: String,
        roots: Vec<String>,
        max: usize,
        done: Option<Box<dyn Fn(&QueryResult) + Send>>,
    ) -> u64 {
        let id;
        {
            let mut st = self.shared.lock.lock().unwrap();
            st.latest += 1;
            id = st.latest;
            st.pending = Some(Query { id, path, roots, max, done });
        }
        self.shared.wake.notify_all();
        id
    }

    pub fn cancel(&self) {
        {
            let mut st = self.shared.lock.lock().unwrap();
            st.latest += 1;
            st.pending = None;
        }
        self.shared.wake.notify_all(); // (a pass waiting for that query goes on)
        self.shared.idle_wake.notify_all();
    }

    pub fn status(&self) -> Status {
        self.shared.lock.lock().unwrap().status.clone()
    }

    fn idle_locked(st: &State) -> bool {
        !st.loading && st.pending.is_none() && !st.answering && !st.pass_running && st.passes.is_empty()
    }

    /// Waits until the pass and every query are done (or the timeout); true when it was idle.
    pub fn wait_idle(&self, timeout_ms: i32) -> bool {
        let st = self.shared.lock.lock().unwrap();
        let (st, timed_out) = self
            .shared
            .idle_wake
            .wait_timeout_while(st, std::time::Duration::from_millis(timeout_ms.max(0) as u64), |s| !Self::idle_locked(s))
            .unwrap();
        drop(st);
        !timed_out.timed_out() || Self::idle_locked(&self.shared.lock.lock().unwrap())
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        {
            let mut st = self.shared.lock.lock().unwrap();
            st.stopping = true;
            st.pending = None;
        }
        self.shared.wake.notify_all();
        if let Some(t) = self.asker.take() {
            let _ = t.join();
        }
        if let Some(t) = self.worker.take() {
            let _ = t.join();
        }
        self.shared.save_index(); // (both threads are gone: what either of them analysed is kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng {
        s: u32,
    }

    impl Rng {
        fn next(&mut self) -> f32 {
            // −1..1
            self.s = self.s.wrapping_mul(1664525).wrapping_add(1013904223);
            (self.s >> 8 & 0xffff) as f32 / 32768.0 - 1.0
        }
    }

    /// kind: 'k' kick, 'h' hat, 'p' pad, 'l' loop; `v` varies it a little
    fn sound(kind: char, v: i32, rate: f64, gain: f32, lead_silence: f64) -> Vec<f32> {
        let mut rng = Rng { s: (1234 + v * 77 + kind as i32) as u32 };
        let lead = (lead_silence * rate) as usize;
        let mut out = vec![0.0f32; lead];
        let mut last_hat = 0.0f32;
        let add = |out: &mut Vec<f32>, rng: &mut Rng, last_hat: &mut f32, at: f64, what: char, length: f64| {
            let first = lead + (at * rate) as usize;
            let count = (length * rate) as usize;
            if out.len() < first + count {
                out.resize(first + count, 0.0);
            }
            let mut phase = 0.0f64;
            for i in 0..count {
                let t = i as f64 / rate;
                let x = if what == 'k' {
                    phase += 2.0 * std::f64::consts::PI * ((48 + v) as f64 + 140.0 * (-t * 35.0).exp()) / rate;
                    (phase.sin() * (-t * (9.0 + 0.3 * v as f64)).exp()) as f32
                } else if what == 'h' {
                    let n = rng.next();
                    let x = (n - *last_hat) * 0.5 * (-t * (60.0 + 4.0 * v as f64)).exp() as f32; // (differenced noise: bright)
                    *last_hat = n;
                    x
                } else {
                    // pad: a slow chord
                    let base = 220.0 * 2.0f64.powf(v as f64 / 12.0);
                    let env = (t / 0.4).min(1.0) * ((length - t) / 0.5).min(1.0);
                    (env
                        * 0.3
                        * ((2.0 * std::f64::consts::PI * base * t).sin()
                            + (2.0 * std::f64::consts::PI * base * 1.25 * t).sin()
                            + (2.0 * std::f64::consts::PI * base * 1.5 * t).sin())) as f32
                };
                out[first + i] += gain * x;
            }
        };
        if kind == 'k' {
            add(&mut out, &mut rng, &mut last_hat, 0.0, 'k', 0.35 + 0.01 * v as f64);
        } else if kind == 'h' {
            add(&mut out, &mut rng, &mut last_hat, 0.0, 'h', 0.08 + 0.004 * v as f64);
        } else if kind == 'p' {
            add(&mut out, &mut rng, &mut last_hat, 0.0, 'p', 3.0 + 0.1 * v as f64);
        } else {
            // a 2-bar loop at 120..130 BPM: kick on the beats, hats on the off-beats
            let beat = 60.0 / (120.0 + v as f64);
            for b in 0..8 {
                add(&mut out, &mut rng, &mut last_hat, b as f64 * beat, 'k', 0.25);
                add(&mut out, &mut rng, &mut last_hat, (b as f64 + 0.5) * beat, 'h', 0.06);
            }
        }
        out
    }

    fn features_of(kind: char, v: i32, rate: f64, gain: f32, lead: f64) -> Features {
        let audio = sound(kind, v, rate, gain, lead);
        let mut f = [0.0f32; FEATURE_COUNT];
        assert!(analyse(Some(&audio), audio.len(), rate, &mut f));
        f
    }

    fn kind_of(path: &str) -> char {
        path[path.rfind('/').unwrap() + 1..].chars().next().unwrap()
    }

    fn variant_of(path: &str) -> i32 {
        path[path.rfind('/').unwrap() + 2..].trim_end_matches(".wav").parse().unwrap()
    }

    #[test]
    fn analysis_puts_like_with_like() {
        let mut index = Index::default();
        for kind in ['k', 'h', 'p', 'l'] {
            for v in 0..8 {
                let mut e = Entry::default();
                e.path = format!("/lib/{kind}{v}.wav");
                e.valid = true;
                e.features = features_of(kind, v, 44100.0, 0.8, 0.0);
                assert!(index.put(e));
            }
        }
        assert!(index.size() == 32 && index.valid_count() == 32);
        // every file's 7 nearest are the 7 other files of its kind, the file itself is never listed
        for e in index.all().to_vec() {
            let matches = index.rank(&e.features, &e.path, &[], 7);
            assert_eq!(matches.len(), 7);
            for (i, m) in matches.iter().enumerate() {
                assert_eq!(kind_of(&m.path), kind_of(&e.path));
                assert_ne!(m.path, e.path);
                assert!(i == 0 || m.distance >= matches[i - 1].distance); // nearest first
            }
        }
        // the nearest variant of a kick is a neighbouring variant (its tuning and decay move with v)
        let k3 = index.find("/lib/k3.wav").unwrap();
        let nearest = index.rank(&k3.features, &k3.path, &[], 1);
        assert_eq!(nearest.len(), 1);
        assert_eq!((variant_of(&nearest[0].path) - 3).abs(), 1);
        // only under the given folders
        assert!(index.rank(&k3.features, &k3.path, &["/elsewhere".to_string()], 7).is_empty());
        assert_eq!(index.rank(&k3.features, &k3.path, &["/lib".to_string()], 100).len(), 31);
        // the percentage: 100 for the same sound, falling with the distance
        assert_eq!(percent(0.0), 100);
        assert!(percent(1.0) < 100 && percent(1.0) > percent(4.0));
        assert_eq!(percent(1000.0), 0);
    }

    #[test]
    fn level_silence_and_sample_rate_do_not_matter() {
        let mut index = Index::default();
        for kind in ['k', 'h', 'p', 'l'] {
            for v in 0..6 {
                let mut e = Entry::default();
                e.path = format!("/lib/{kind}{v}.wav");
                e.valid = true;
                e.features = features_of(kind, v, 44100.0, 0.8, 0.0);
                index.put(e);
            }
        }
        // the same kick 20 dB quieter, after 300 ms of silence, and at 48 kHz: each is nearest to the original
        let quiet = features_of('k', 2, 44100.0, 0.08, 0.0);
        let late = features_of('k', 2, 44100.0, 0.8, 0.3);
        let rate48 = features_of('k', 2, 48000.0, 0.8, 0.0);
        for f in [&quiet, &late, &rate48] {
            let m = index.rank(f, "", &[], 1);
            assert_eq!(m.len(), 1);
            assert_eq!(m[0].path, "/lib/k2.wav");
        }
        let same = index.rank(&quiet, "", &[], 1);
        assert!(!same.is_empty() && same[0].distance < 0.01); // level changes nothing

        // nothing to analyse: silence, almost nothing, nonsense rates, NaN-only audio
        let mut f = [0.0f32; FEATURE_COUNT];
        let silence = vec![0.0f32; 44100];
        assert!(!analyse(Some(&silence), silence.len(), 44100.0, &mut f));
        assert!(!analyse(Some(&silence), 4, 44100.0, &mut f));
        assert!(!analyse(None, 0, 44100.0, &mut f));
        let kick = sound('k', 0, 44100.0, 0.8, 0.0);
        assert!(!analyse(Some(&kick), kick.len(), 0.0, &mut f));
        assert!(!analyse(Some(&kick), kick.len(), f64::NAN, &mut f));
        let bad = vec![f32::NAN; 4096];
        assert!(!analyse(Some(&bad), bad.len(), 44100.0, &mut f));
        // a click of a few samples and a file with NaNs in it still give finite numbers
        let mut click = vec![0.0f32; 64];
        click[3] = 1.0;
        click[30] = -0.5;
        assert!(analyse(Some(&click), click.len(), 44100.0, &mut f));
        let mut holes = kick;
        holes[100] = f32::NAN;
        holes[200] = f32::INFINITY;
        assert!(analyse(Some(&holes), holes.len(), 44100.0, &mut f));
        assert!(f.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn index_file_and_limits() {
        let mut index = Index::default();
        let mut a = Entry::default();
        a.path = "/lib/a/k0.wav".into();
        a.size = 10;
        a.time = 20;
        a.valid = true;
        a.features = features_of('k', 0, 44100.0, 0.8, 0.0);
        let mut b = Entry::default();
        b.path = "/lib/a/h0.wav".into();
        b.valid = true;
        b.features = features_of('h', 0, 44100.0, 0.8, 0.0);
        let mut c = Entry::default();
        c.path = "/lib/a/sub/x.wav".into(); // unusable: kept, never ranked
        assert!(index.put(a.clone()) && index.put(b.clone()) && index.put(c));
        assert!(index.size() == 3 && index.valid_count() == 2);

        let bytes = index.to_bytes();
        let mut read = Index::default();
        assert!(read.from_bytes(&bytes));
        assert!(read.size() == 3 && read.valid_count() == 2);
        let ra = read.find("/lib/a/k0.wav").unwrap();
        assert!(ra.valid && ra.size == 10 && ra.time == 20 && ra.features == a.features);
        assert!(read.find("/lib/a/sub/x.wav").is_some() && !read.find("/lib/a/sub/x.wav").unwrap().valid);
        assert_eq!(read.rank(&a.features, &a.path, &[], 10).len(), 1);

        // a cut or foreign file never crashes: what was whole is kept, the rest dropped
        let mut cut = 0;
        while cut < bytes.len() {
            let mut partial = Index::default();
            partial.from_bytes(&bytes[..cut]);
            assert!(partial.size() <= 3);
            cut += 7;
        }
        let mut other = Index::default();
        assert!(!other.from_bytes(b"not an index file at all"));
        assert!(!other.from_bytes(b""));
        let mut wrong = bytes.clone();
        wrong[8] = 7; // another feature count (an older or newer LYNX): not read
        assert!(!other.from_bytes(&wrong) && other.size() == 0);

        // replace, remove, prune (the folder was listed again: files gone from it are dropped, subfolders stay)
        a.valid = false;
        assert!(index.put(a.clone()) && index.size() == 3 && index.valid_count() == 1);
        assert_eq!(index.prune("/lib/a", &["h0.wav".to_string()], '/'), 1);
        assert!(index.find("/lib/a/k0.wav").is_none());
        assert!(index.find("/lib/a/h0.wav").is_some());
        assert!(index.find("/lib/a/sub/x.wav").is_some());
        assert!(index.remove("/lib/a/h0.wav") && !index.remove("/lib/a/h0.wav"));
        assert!(index.size() == 1 && index.valid_count() == 0);
        assert!(index.rank(&b.features, "", &[], 10).is_empty());
        // bounded: about 300 bytes per file, so the largest index is about 45 MB
        assert!(bytes.len() < 3 * 330);
        assert!(MAX_INDEXED_FILES * 330 < 64 * 1024 * 1024);
    }

    #[test]
    fn percent_index_mutations_and_prune() {
        assert_eq!(percent(0.0), 100);
        assert_eq!(percent(-1.0), 0);
        assert_eq!(percent(f32::NAN), 0);
        assert_eq!(percent(1000.0), 0);
        assert!(percent(1.0) > percent(2.0) && percent(2.0) > percent(3.0));
        assert_eq!(percent(3.0), 37); // 100 e^-1, rounded
        assert_eq!(percent(0.01), 100);

        let entry = |path: &str, valid: bool| Entry { path: path.into(), valid, ..Default::default() };
        let mut index = Index::default();
        assert!(index.put(entry("/a", true)));
        assert!(index.put(entry("/b", false)));
        assert!(index.put(entry("/c", true)));
        assert_eq!((index.size(), index.valid_count()), (3, 2));
        // replacing keeps the count right in both directions
        assert!(index.put(entry("/a", false)));
        assert_eq!((index.size(), index.valid_count()), (3, 1));
        assert!(index.put(entry("/a", true)));
        assert_eq!(index.valid_count(), 2);
        // remove swaps the last entry into the hole and re-points it
        assert!(index.remove("/a"));
        assert!(index.find("/a").is_none());
        assert!(index.find("/c").is_some());
        assert_eq!(index.valid_count(), 1);
        assert!(index.remove("/b"));
        assert_eq!((index.size(), index.valid_count()), (1, 1));
        assert!(index.remove("/c"));
        assert_eq!((index.size(), index.valid_count()), (0, 0));
        assert!(!index.remove("/c"));

        // prune only the folder's own files, never subfolders or the folder itself
        for p in ["/lib", "/lib/x.wav", "/lib/z.wav", "/lib/sub/y.wav", "/other/x.wav"] {
            index.put(entry(p, true));
        }
        assert_eq!(index.prune("/lib/", &["x.wav".to_string()], '/'), 1);
        assert!(index.find("/lib/z.wav").is_none());
        for p in ["/lib", "/lib/x.wav", "/lib/sub/y.wav", "/other/x.wav"] {
            assert!(index.find(p).is_some(), "{p}");
        }
        assert_eq!(index.prune("/lib", &[], '\\'), 0); // another separator: no match
        index.clear();
        assert_eq!((index.size(), index.valid_count()), (0, 0));
    }

    #[test]
    fn index_file_edges() {
        fn put32(v: &mut Vec<u8>, n: u32) { v.extend_from_slice(&n.to_le_bytes()); }
        fn put64(v: &mut Vec<u8>, n: u64) { v.extend_from_slice(&n.to_le_bytes()); }
        // a failed read clears whatever the index held
        let mut index = Index::default();
        index.put(Entry { path: "/x".into(), valid: true, ..Default::default() });
        assert!(!index.from_bytes(b"junk"));
        assert_eq!(index.size(), 0);
        assert!(!index.from_bytes(b""));
        // an unusable entry stores no features
        let mut bad = Entry::default();
        bad.path = "/bad".into();
        bad.size = -1;
        bad.time = 2;
        index.put(bad);
        let bytes = index.to_bytes();
        assert_eq!(bytes.len(), 16 + 4 + 4 + 8 + 8 + 1);
        let mut read = Index::default();
        assert!(read.from_bytes(&bytes));
        let e = read.find("/bad").unwrap();
        assert!(!e.valid && e.size == -1 && e.time == 2);
        // magic + feature count, then a count larger than the data: the whole entries stay
        let mut b = b"LYNXSIM1".to_vec();
        put32(&mut b, FEATURE_COUNT as u32);
        put32(&mut b, 2);
        put32(&mut b, 2);
        b.extend_from_slice(b"/a");
        put64(&mut b, 0);
        put64(&mut b, 0);
        b.push(0);
        let mut read = Index::default();
        assert!(read.from_bytes(&b));
        assert_eq!(read.size(), 1);
        // a path longer than 32768 stops the read
        let mut b = b"LYNXSIM1".to_vec();
        put32(&mut b, FEATURE_COUNT as u32);
        put32(&mut b, 1);
        put32(&mut b, 32769);
        let mut read = Index::default();
        assert!(read.from_bytes(&b));
        assert_eq!(read.size(), 0);
        // a non-finite feature stops the read before the entry is added
        let mut b = b"LYNXSIM1".to_vec();
        put32(&mut b, FEATURE_COUNT as u32);
        put32(&mut b, 1);
        put32(&mut b, 2);
        b.extend_from_slice(b"/a");
        put64(&mut b, 0);
        put64(&mut b, 0);
        b.push(1);
        put32(&mut b, f32::NAN.to_bits());
        let mut read = Index::default();
        assert!(read.from_bytes(&b));
        assert_eq!(read.size(), 0);
    }

    #[test]
    fn rank_excludes_invalids_and_uses_roots() {
        let mut index = Index::default();
        let f = features_of('k', 2, 44100.0, 0.8, 0.0);
        let g = features_of('h', 2, 44100.0, 0.8, 0.0);
        let mut add = |path: &str, features: Features, valid: bool| {
            index.put(Entry { path: path.into(), valid, features, ..Default::default() });
        };
        add("/lib/x/b.wav", f, true);
        add("/lib/x/a.wav", f, true);
        add("/lib/xy/c.wav", f, true);
        add("/other/d.wav", g, true);
        add("/lib/x/bad.wav", g, false);
        let m = index.rank(&f, "/lib/x/a.wav", &[], 10);
        assert_eq!(m.len(), 3); // a excluded, bad invalid
        assert_eq!(m[0].path, "/lib/x/b.wav"); // equal distance: path order
        assert_eq!(m[1].path, "/lib/xy/c.wav");
        assert_eq!(m[2].path, "/other/d.wav");
        assert!(index.rank(&f, "", &[], 0).is_empty());
        let under = index.rank(&f, "", &["/lib/x".to_string()], 10);
        assert_eq!(under.len(), 2);
        assert_eq!((under[0].path.as_str(), under[1].path.as_str()), ("/lib/x/a.wav", "/lib/x/b.wav"));
        // a trailing separator matches the same, a sibling's prefix does not
        assert_eq!(index.rank(&f, "", &["/lib/x/".to_string()], 10).len(), 2);
        assert_eq!(index.rank(&f, "", &["/lib".to_string()], 10).len(), 3);
    }

    #[test]
    fn analysis_drops_silence_and_honours_frames() {
        let sig = sound('k', 2, 44100.0, 0.8, 0.0);
        let (mut a, mut b) = ([0.0f32; FEATURE_COUNT], [0.0f32; FEATURE_COUNT]);
        assert!(analyse(Some(&sig), sig.len(), 44100.0, &mut a));
        // the leading silence only moves the start: the features are the same
        let mut late = vec![0.0f32; 13230];
        late.extend_from_slice(&sig);
        assert!(analyse(Some(&late), late.len(), 44100.0, &mut b));
        assert_eq!(a, b);
        // only `frames` of the buffer are read
        let (mut c, mut d) = ([0.0f32; FEATURE_COUNT], [0.0f32; FEATURE_COUNT]);
        assert!(analyse(Some(&sig), 4096, 44100.0, &mut c));
        assert!(analyse(Some(&sig[..4096]), 4096, 44100.0, &mut d));
        assert_eq!(c, d);
        // the chroma shares sum to 1 and the tonal feature is the strongest one
        let sum: f32 = (F_CHROMA..F_CHROMA + 12).map(|i| a[i]).sum();
        assert!((sum - 1.0).abs() < 1e-5, "{sum}");
        let top = (F_CHROMA..F_CHROMA + 12).map(|i| a[i]).fold(0.0f32, f32::max);
        assert!((a[F_TONAL] - top).abs() < 1e-6);
    }

    #[test]
    fn index_scale_floor_and_empty_file() {
        // an empty index: no matches, a header-only file
        let mut index = Index::default();
        assert!(index.rank(&[0.0; FEATURE_COUNT], "", &[], 10).is_empty());
        let bytes = index.to_bytes();
        assert_eq!(&bytes[..8], b"LYNXSIM1");
        assert_eq!(bytes.len(), 16);
        let mut read = Index::default();
        assert!(read.from_bytes(&bytes));
        assert_eq!(read.size(), 0);
        // one entry: its own vector is at distance 0 (100 %)
        assert!(index.put(Entry { path: "/a".into(), valid: true, ..Default::default() }));
        let m = index.rank(&[0.0; FEATURE_COUNT], "", &[], 10);
        assert_eq!((m.len(), m[0].distance, percent(m[0].distance)), (1, 0.0, 100));
        // a spread of 0 is floored at 1e-3: a 0.001 move on one dimension costs its weight
        let mut q = [0.0; FEATURE_COUNT];
        q[0] = 0.001;
        let d = index.rank(&q, "", &[], 10)[0].distance;
        assert!((d - 1.0 / 12.0).abs() < 1e-7, "{d}");
        // a second entry with the same vector: excluded by path, still found
        assert!(index.put(Entry { path: "/b".into(), valid: true, ..Default::default() }));
        let m = index.rank(&[0.0; FEATURE_COUNT], "/a", &[], 1);
        assert_eq!((m.len(), m[0].path.as_str(), m[0].distance), (1, "/b", 0.0));
    }

    #[test]
    fn analysis_edges() {
        let mut out = [7.0f32; FEATURE_COUNT];
        assert!(!analyse(None, 0, 44100.0, &mut out));
        assert_eq!(out, [0.0; FEATURE_COUNT]); // a failure clears it
        let mut click = vec![0.0f32; 32];
        click[3] = 1.0;
        click[20] = -0.5;
        assert!(analyse(Some(&click), click.len(), 8000.0, &mut out));
        assert!(!analyse(Some(&click), click.len(), 768001.0, &mut out));
        let (mut a, mut b) = ([0.0f32; FEATURE_COUNT], [0.0f32; FEATURE_COUNT]);
        assert!(analyse(Some(&click), click.len(), 44100.0, &mut a));
        assert!(analyse(Some(&click), click.len(), 44100.0, &mut b));
        assert_eq!(a, b);
        // the peak threshold is 1e-4
        assert!(!analyse(Some(&vec![0.9e-4f32; 16]), 16, 44100.0, &mut out));
        assert!(analyse(Some(&vec![1.0e-4f32; 16]), 16, 44100.0, &mut out));
        // only `frames` of a longer buffer are read
        assert!(analyse(Some(&click), 24, 8000.0, &mut out));
        assert!(!analyse(Some(&click), 8, 8000.0, &mut out)); // too short after the last sound
    }

    // --- the worker -------------------------------------------------------------------------------------------------

    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    struct Disk {
        folders: Mutex<HashMap<String, Vec<String>>>, // folder -> files
        subs: Vec<String>,                            // of /lib
        decodes: AtomicUsize,
        playing: AtomicBool,
        saved: Mutex<Vec<u8>>,
        saves: AtomicUsize,
    }

    fn new_disk() -> Arc<Disk> {
        let mut folders = HashMap::new();
        folders.insert("/lib".to_string(), Vec::new());
        let mut subs = Vec::new();
        for folder in ["kicks", "hats", "pads", "loops"] {
            subs.push(folder.to_string());
            let mut files: Vec<String> = (0..6).map(|v| format!("{}{v}.wav", &folder[..1])).collect();
            files.push("notes.txt".into()); // not audio: never decoded
            files.push("x-broken.wav".into()); // can't be decoded: remembered as unusable
            folders.insert(format!("/lib/{folder}"), files);
        }
        Arc::new(Disk {
            folders: Mutex::new(folders),
            subs,
            decodes: AtomicUsize::new(0),
            playing: AtomicBool::new(false),
            saved: Mutex::new(Vec::new()),
            saves: AtomicUsize::new(0),
        })
    }

    fn disk_callbacks(disk: &Arc<Disk>) -> Callbacks {
        let d = disk.clone();
        let mut cb = Callbacks { throttle: false, ..Callbacks::default() };
        cb.separator = Some('/');
        cb.folder_time = Some(Box::new(|_| 1));
        cb.list = Some(Box::new(move |folder: &str| {
            let folders = d.folders.lock().unwrap();
            let Some(files) = folders.get(folder) else { return crate::searchindex::FolderListing::default() };
            crate::searchindex::FolderListing {
                exists: true,
                time: 1,
                files: files.clone(),
                subfolders: if folder == "/lib" { d.subs.clone() } else { Vec::new() },
            }
        }));
        let d = disk.clone();
        cb.stat = Some(Box::new(move |path: &str| {
            let slash = path.rfind('/')?;
            let (folder, name) = (&path[..slash], &path[slash + 1..]);
            let folders = d.folders.lock().unwrap();
            folders.get(folder).filter(|f| f.iter().any(|n| n == name)).map(|_| (1000, 5))
        }));
        let d = disk.clone();
        cb.decode = Some(Box::new(move |path: &str, _seconds: f64| {
            d.decodes.fetch_add(1, AtomicOrdering::SeqCst);
            let name = &path[path.rfind('/').unwrap() + 1..];
            let kind = name.chars().next().unwrap();
            if kind == 'x' {
                return None;
            }
            let v: i32 = name[1..name.len() - 4].parse().unwrap();
            Some((sound(kind, v, 44100.0, 0.8, 0.0), 44100.0))
        }));
        cb.accepts = Some(Box::new(|name: &str| name.len() > 4 && name.ends_with(".wav")));
        let d = disk.clone();
        cb.load = Some(Box::new(move || d.saved.lock().unwrap().clone()));
        let d = disk.clone();
        cb.save = Some(Box::new(move |bytes: &[u8]| {
            *d.saved.lock().unwrap() = bytes.to_vec();
            d.saves.fetch_add(1, AtomicOrdering::SeqCst);
        }));
        let d = disk.clone();
        cb.should_pause = Some(Box::new(move || d.playing.load(AtomicOrdering::SeqCst)));
        cb
    }

    type Inbox = Arc<Mutex<Vec<QueryResult>>>;

    fn sink(inbox: &Inbox) -> Option<Box<dyn Fn(&QueryResult) + Send>> {
        let inbox = inbox.clone();
        Some(Box::new(move |r: &QueryResult| inbox.lock().unwrap().push(r.clone())))
    }

    fn take(inbox: &Inbox) -> Vec<QueryResult> {
        std::mem::take(&mut *inbox.lock().unwrap())
    }

    fn wait_for(inbox: &Inbox, timeout: Duration) -> Vec<QueryResult> {
        let began = Instant::now();
        loop {
            let got = take(inbox);
            if !got.is_empty() || began.elapsed() > timeout {
                return got;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn worker_indexes_and_answers() {
        let disk = new_disk();
        let inbox: Inbox = Arc::new(Mutex::new(Vec::new()));
        {
            let service = Service::new(disk_callbacks(&disk));
            service.refresh(vec!["/lib".into()]);
            assert!(service.wait_idle(60000));
            let st = service.status();
            assert!(st.loaded && !st.busy && st.files == 24); // 4 folders x 6 sounds; the broken ones are not usable
            assert_eq!(disk.decodes.load(AtomicOrdering::SeqCst), 28); // ... but were tried once; notes.txt never
            assert!(disk.saves.load(AtomicOrdering::SeqCst) >= 1);

            let id = service.find_similar("/lib/hats/h2.wav".into(), Vec::new(), 5, sink(&inbox));
            assert!(service.wait_idle(20000));
            let got = take(&inbox);
            assert_eq!(got.len(), 1);
            assert!(got[0].id == id && !got[0].failed && !got[0].partial && got[0].searched == 24);
            assert_eq!(got[0].matches.len(), 5);
            for m in &got[0].matches {
                assert_eq!(kind_of(&m.path), 'h');
                assert_ne!(m.path, "/lib/hats/h2.wav");
            }
            assert_eq!(disk.decodes.load(AtomicOrdering::SeqCst), 28); // answered from the index: nothing decoded again

            // only one folder; a file that can't be analysed; a file that does not exist
            service.find_similar("/lib/hats/h2.wav".into(), vec!["/lib/kicks".into()], 50, sink(&inbox));
            assert!(service.wait_idle(20000));
            let got = take(&inbox);
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].matches.len(), 6);
            service.find_similar("/lib/hats/x-broken.wav".into(), Vec::new(), 5, sink(&inbox));
            assert!(service.wait_idle(20000));
            let got = take(&inbox);
            assert!(got.len() == 1 && got[0].failed && got[0].matches.is_empty());
            assert_eq!(disk.decodes.load(AtomicOrdering::SeqCst), 28); // (known unusable and unchanged: not tried again)
            service.find_similar("/lib/hats/gone.wav".into(), Vec::new(), 5, sink(&inbox));
            assert!(service.wait_idle(20000));
            assert!(take(&inbox)[0].failed);

            // a second pass decodes nothing; a deleted file leaves the index, a new one comes in
            service.refresh(vec!["/lib".into()]);
            assert!(service.wait_idle(60000));
            assert_eq!(disk.decodes.load(AtomicOrdering::SeqCst), 28);
            {
                let mut folders = disk.folders.lock().unwrap();
                let kicks = folders.get_mut("/lib/kicks").unwrap();
                kicks.retain(|n| n != "k0.wav");
                kicks.push("k9.wav".into());
            }
            service.refresh(vec!["/lib".into()]);
            assert!(service.wait_idle(60000));
            assert!(service.status().files == 24 && disk.decodes.load(AtomicOrdering::SeqCst) == 29);
            service.find_similar("/lib/kicks/k1.wav".into(), Vec::new(), 50, sink(&inbox));
            assert!(service.wait_idle(20000));
            let got = take(&inbox);
            let matches = if got.is_empty() { &[][..] } else { &got[0].matches[..] };
            assert!(!matches.iter().any(|m| m.path == "/lib/kicks/k0.wav"));
            assert!(matches.iter().any(|m| m.path == "/lib/kicks/k9.wav"));
        }
        // the index was saved when the service closed: the next session starts with it and decodes nothing
        assert!(!disk.saved.lock().unwrap().is_empty());
        let before = disk.decodes.load(AtomicOrdering::SeqCst);
        let again = Service::new(disk_callbacks(&disk));
        again.refresh(vec!["/lib".into()]);
        assert!(again.wait_idle(60000));
        assert!(again.status().files == 24 && disk.decodes.load(AtomicOrdering::SeqCst) == before);
    }

    #[test]
    fn pass_waits_while_playing_and_queries_still_answer() {
        let disk = new_disk();
        disk.playing.store(true, AtomicOrdering::SeqCst);
        let inbox: Inbox = Arc::new(Mutex::new(Vec::new()));
        let service = Service::new(disk_callbacks(&disk));
        service.refresh(vec!["/lib".into()]);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(disk.decodes.load(AtomicOrdering::SeqCst), 0);
        assert!(service.status().busy);
        service.find_similar("/lib/kicks/k1.wav".into(), Vec::new(), 3, sink(&inbox));
        let got = wait_for(&inbox, Duration::from_secs(10));
        assert_eq!(got.len(), 1);
        assert!(!got[0].failed && got[0].matches.is_empty()); // (only the clicked file is known yet)
        assert_eq!(disk.decodes.load(AtomicOrdering::SeqCst), 1);
        disk.playing.store(false, AtomicOrdering::SeqCst);
        assert!(service.wait_idle(60000));
        assert_eq!(service.status().files, 24);
    }
}
