//! Waveform analysis for drawing audio (Playlist audio clips, the Sampler editor, the Browser preview).
//!
//! Port of `src/core/WaveAnalysis.h` / `.cpp`. A [`Summary`] is a multi-resolution peak cache: level 0 holds one
//! column per `bucket` frames (min/max per channel, RMS per channel and the RMS of three frequency bands of the mono
//! mix); each further level merges `LEVEL_FACTOR` columns of the one below. Drawing asks [`Summary::query`] for any
//! frame range and gets the right level, so zooming stays detailed. The bands (low < 250 Hz, mid 250 Hz - 4 kHz,
//! high > 4 kHz) come from 4th-order Linkwitz-Riley-style crossovers; [`spectral_colour`] turns a band mix into a
//! colour of LYNX's palette. Pure and JUCE-free.

use std::sync::atomic::{AtomicBool, Ordering};

/// Frames per level-0 column (short files).
pub const MIN_BUCKET: usize = 64;
/// Longer files use a bigger level-0 bucket (memory bound).
pub const MAX_BASE_COLUMNS: usize = 1 << 18;
pub const LEVEL_FACTOR: usize = 4;
pub const LOW_CROSSOVER_HZ: f64 = 250.0;
pub const HIGH_CROSSOVER_HZ: f64 = 4000.0;
/// The disk-cache format's version.
pub const FORMAT_VERSION: u32 = 1;

const MAGIC: u32 = 0x5657594c; // "LYWV"

/// One stored column: min/max sample (scaled by [`Summary::scale`]), RMS per channel and the three bands' RMS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Column {
    pub lo: [i16; 2],
    pub hi: [i16; 2],
    pub rms: [u16; 2],
    pub band: [u16; 3],
}

/// One drawing column (any frame range), values relative to full scale (1 = 0 dBFS).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub lo: f32,
    pub hi: f32,
    pub rms: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    /// False: past the end of the audio.
    pub valid: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub sample_rate: f64,
    pub frames: usize,
    pub channels: i32,
    /// Frames per level-0 column.
    pub bucket: usize,
    /// Full scale of the quantised values (>= 1 for float files over 0 dBFS).
    pub scale: f32,
    /// Loudest sample (absolute).
    pub peak: f32,
    pub levels: Vec<Vec<Column>>,
}

impl Default for Summary {
    fn default() -> Self {
        Self {
            sample_rate: 44100.0,
            frames: 0,
            channels: 1,
            bucket: MIN_BUCKET,
            scale: 1.0,
            peak: 0.0,
            levels: Vec::new(),
        }
    }
}

impl Summary {
    pub fn bucket_of(&self, level: usize) -> usize {
        let mut b = self.bucket;
        for _ in 0..level {
            b *= LEVEL_FACTOR;
        }
        b
    }

    pub fn memory_bytes(&self) -> usize {
        std::mem::size_of::<Summary>() + self.levels.iter().map(|l| l.len() * std::mem::size_of::<Column>()).sum::<usize>()
    }

    /// The peak/RMS of frames `[from_frame, to_frame)`; `channel`: 0 = left, 1 = right, -1 = both merged. Frames are
    /// fractional; a range shorter than one level-0 column is interpolated between neighbouring columns.
    pub fn query(&self, from_frame: f64, to_frame: f64, channel: i32) -> Point {
        let mut p = Point::default();
        if self.levels.is_empty() || self.levels[0].is_empty() || from_frame >= self.frames as f64 || to_frame <= 0.0 {
            return p;
        }
        let from_frame = from_frame.max(0.0);
        let to_frame = to_frame.min(self.frames as f64).max(from_frame);
        let span = to_frame - from_frame;
        let sample_scale = self.scale / 32767.0;
        let level_scale = self.scale / 65535.0;
        let right = if self.channels > 1 { 1 } else { 0 };

        let read = |c: &Column| -> (f32, f32, f32) {
            if channel < 0 {
                let lo = c.lo[0].min(c.lo[right]) as f32 * sample_scale;
                let hi = c.hi[0].max(c.hi[right]) as f32 * sample_scale;
                let r0 = c.rms[0] as f32;
                let r1 = c.rms[right] as f32;
                (lo, hi, (r0 * r0 + r1 * r1).sqrt() * 0.70710677 * level_scale)
            } else {
                let ch = if channel > 0 { right } else { 0 };
                (c.lo[ch] as f32 * sample_scale, c.hi[ch] as f32 * sample_scale, c.rms[ch] as f32 * level_scale)
            }
        };

        if span < self.bucket as f64 {
            // closer than one column per pixel: interpolate between neighbouring column centres
            let base = &self.levels[0];
            let pos = ((from_frame + to_frame) * 0.5 / self.bucket as f64 - 0.5).max(0.0);
            let i0 = (pos as usize).min(base.len() - 1);
            let i1 = (i0 + 1).min(base.len() - 1);
            let t = (pos - i0 as f64).clamp(0.0, 1.0) as f32;
            let (lo0, hi0, r0) = read(&base[i0]);
            let (lo1, hi1, r1) = read(&base[i1]);
            p.lo = lo0 + (lo1 - lo0) * t;
            p.hi = hi0 + (hi1 - hi0) * t;
            p.rms = r0 + (r1 - r0) * t;
            let band = |k: usize| (base[i0].band[k] as f32 + (base[i1].band[k] as f32 - base[i0].band[k] as f32) * t) * level_scale;
            p.low = band(0);
            p.mid = band(1);
            p.high = band(2);
            p.valid = true;
            return p;
        }

        // the coarsest level whose columns are still no wider than the range: a few columns per pixel
        let mut level = 0;
        while level + 1 < self.levels.len() && self.bucket_of(level + 1) as f64 <= span {
            level += 1;
        }
        let columns = &self.levels[level];
        let b = self.bucket_of(level) as f64;
        let first = ((from_frame / b) as usize).min(columns.len() - 1);
        let last = (((to_frame / b).ceil() as usize).max(first + 1)).min(columns.len());

        let mut lo = 0.0f32;
        let mut hi = 0.0f32;
        let mut sum_rms = 0.0f64;
        let mut sum_band = [0.0f64; 3];
        for i in first..last {
            let (c_lo, c_hi, c_rms) = read(&columns[i]);
            lo = if i == first { c_lo } else { lo.min(c_lo) };
            hi = if i == first { c_hi } else { hi.max(c_hi) };
            sum_rms += (c_rms as f64) * (c_rms as f64);
            for k in 0..3 {
                sum_band[k] += (columns[i].band[k] as f64) * (columns[i].band[k] as f64);
            }
        }
        let n = (last - first) as f64;
        p.lo = lo;
        p.hi = hi;
        p.rms = (sum_rms / n).sqrt() as f32;
        p.low = (sum_band[0] / n).sqrt() as f32 * level_scale;
        p.mid = (sum_band[1] / n).sqrt() as f32 * level_scale;
        p.high = (sum_band[2] / n).sqrt() as f32 * level_scale;
        p.valid = true;
        p
    }
}

// 2nd-order Butterworth section (RBJ cookbook, Q = 1/√2), transposed direct form II, mono
#[derive(Clone, Copy, Debug, Default)]
struct Section {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Section {
    fn make(hz: f64, rate: f64, high_pass: bool) -> Self {
        let w = 2.0 * std::f64::consts::PI * hz.min(rate * 0.45) / rate;
        let cw = w.cos();
        let alpha = w.sin() / (2.0 * 0.70710678118654752);
        let a0 = 1.0 + alpha;
        let mut s = Section::default();
        if high_pass {
            s.b0 = (1.0 + cw) / 2.0 / a0;
            s.b1 = -(1.0 + cw) / a0;
        } else {
            s.b0 = (1.0 - cw) / 2.0 / a0;
            s.b1 = (1.0 - cw) / a0;
        }
        s.b2 = s.b0;
        s.a1 = -2.0 * cw / a0;
        s.a2 = (1.0 - alpha) / a0;
        s
    }

    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

fn quantise_signed(v: f32, scale: f32) -> i16 {
    ((v / scale).clamp(-1.0, 1.0) * 32767.0).round() as i16
}

fn quantise_unsigned(v: f64, scale: f32) -> u16 {
    ((v / scale as f64).clamp(0.0, 1.0) * 65535.0).round() as u16
}

fn rms16(sum_of_squares: f64, n: usize) -> f32 {
    if n == 0 { 0.0 } else { (sum_of_squares / n as f64).sqrt() as f32 }
}

// merges `count` columns into one (min of mins, max of maxes, RMS of RMS values)
fn merge(c: &[Column], count: usize) -> Column {
    let mut out = Column::default();
    for ch in 0..2 {
        out.lo[ch] = c[0].lo[ch];
        out.hi[ch] = c[0].hi[ch];
    }
    let mut rms = [0.0f64; 2];
    let mut band = [0.0f64; 3];
    for col in c.iter().take(count) {
        for ch in 0..2 {
            out.lo[ch] = out.lo[ch].min(col.lo[ch]);
            out.hi[ch] = out.hi[ch].max(col.hi[ch]);
            rms[ch] += (col.rms[ch] as f64) * (col.rms[ch] as f64);
        }
        for b in 0..3 {
            band[b] += (col.band[b] as f64) * (col.band[b] as f64);
        }
    }
    for ch in 0..2 {
        out.rms[ch] = ((rms[ch] / count as f64).sqrt()).min(65535.0).round() as u16;
    }
    for b in 0..3 {
        out.band[b] = ((band[b] / count as f64).sqrt()).min(65535.0).round() as u16;
    }
    out
}

/// Analyses `frames` of `left` and `right` (mono when `right` is empty or the same slice). `cancel` is polled; a
/// cancelled analysis returns an empty Summary.
pub fn analyse(left: &[f32], right: &[f32], frames: usize, sample_rate: f64, cancel: Option<&AtomicBool>) -> Summary {
    let mut s = Summary { sample_rate: if sample_rate > 0.0 { sample_rate } else { 44100.0 }, frames, ..Summary::default() };
    let same = right.is_empty() || std::ptr::eq(right.as_ptr(), left.as_ptr());
    s.channels = if same { 1 } else { 2 };
    if left.is_empty() || frames == 0 {
        s.frames = 0;
        return s;
    }
    let right: &[f32] = if same { left } else { right };
    let frames = frames.min(left.len());

    while frames / s.bucket > MAX_BASE_COLUMNS {
        s.bucket *= 2;
    }

    let mut peak = 0.0f32;
    for i in 0..frames {
        peak = peak.max(left[i].abs()).max(right[i].abs());
    }
    s.peak = peak;
    s.scale = peak.max(1.0);

    // crossovers: low = LP 250 x2, mid = HP 250 x2 + LP 4k x2, high = HP 4k x2
    let mut low_lp = [Section::make(LOW_CROSSOVER_HZ, s.sample_rate, false); 2];
    let mut mid_hp = [Section::make(LOW_CROSSOVER_HZ, s.sample_rate, true); 2];
    let mut mid_lp = [Section::make(HIGH_CROSSOVER_HZ, s.sample_rate, false); 2];
    let mut high_hp = [Section::make(HIGH_CROSSOVER_HZ, s.sample_rate, true); 2];

    let base_len = frames.div_ceil(s.bucket);
    let mut base = vec![Column::default(); base_len];
    for (c, col) in base.iter_mut().enumerate() {
        if let Some(cancel) = cancel {
            if c & 255 == 0 && cancel.load(Ordering::Relaxed) {
                return Summary::default();
            }
        }
        let from = c * s.bucket;
        let to = frames.min(from + s.bucket);
        let mut lo = [left[from], right[from]];
        let mut hi = [left[from], right[from]];
        let mut sq = [0.0f64; 2];
        let mut band = [0.0f64; 3];
        for i in from..to {
            let l = left[i];
            let r = right[i];
            lo[0] = lo[0].min(l);
            hi[0] = hi[0].max(l);
            lo[1] = lo[1].min(r);
            hi[1] = hi[1].max(r);
            sq[0] += (l as f64) * (l as f64);
            sq[1] += (r as f64) * (r as f64);
            let mono = 0.5 * (l as f64 + r as f64);
            let low_a = low_lp[0].process(mono);
            let low_band = low_lp[1].process(low_a);
            let mid_a = mid_hp[0].process(mono);
            let mid_b = mid_hp[1].process(mid_a);
            let mid_c = mid_lp[0].process(mid_b);
            let mid_band = mid_lp[1].process(mid_c);
            let high_a = high_hp[0].process(mono);
            let high_band = high_hp[1].process(high_a);
            band[0] += low_band * low_band;
            band[1] += mid_band * mid_band;
            band[2] += high_band * high_band;
        }
        let n = to - from;
        for ch in 0..2 {
            col.lo[ch] = quantise_signed(lo[ch], s.scale);
            col.hi[ch] = quantise_signed(hi[ch], s.scale);
            col.rms[ch] = quantise_unsigned(rms16(sq[ch], n) as f64, s.scale);
        }
        for k in 0..3 {
            col.band[k] = quantise_unsigned(rms16(band[k], n) as f64, s.scale);
        }
    }
    s.levels.push(base);

    // coarser levels until one column covers everything
    while s.levels.last().map_or(0, |l| l.len()) > 1 {
        let below = s.levels.last().unwrap();
        let mut next = vec![Column::default(); below.len().div_ceil(LEVEL_FACTOR)];
        for (i, col) in next.iter_mut().enumerate() {
            let from = i * LEVEL_FACTOR;
            *col = merge(&below[from..], LEVEL_FACTOR.min(below.len() - from));
        }
        s.levels.push(next);
    }
    s
}

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_i16(out: &mut Vec<u8>, v: i16) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// The disk-cache format (little-endian, versioned).
pub fn serialise(s: &Summary) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + s.memory_bytes());
    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&(s.frames as u64).to_le_bytes());
    out.extend_from_slice(&s.sample_rate.to_le_bytes());
    out.extend_from_slice(&(s.channels as u32).to_le_bytes());
    out.extend_from_slice(&(s.bucket as u64).to_le_bytes());
    out.extend_from_slice(&s.scale.to_le_bytes());
    out.extend_from_slice(&s.peak.to_le_bytes());
    out.extend_from_slice(&(s.levels.len() as u32).to_le_bytes());
    for level in &s.levels {
        out.extend_from_slice(&(level.len() as u64).to_le_bytes());
        for c in level {
            put_i16(&mut out, c.lo[0]);
            put_i16(&mut out, c.lo[1]);
            put_i16(&mut out, c.hi[0]);
            put_i16(&mut out, c.hi[1]);
            put_u16(&mut out, c.rms[0]);
            put_u16(&mut out, c.rms[1]);
            put_u16(&mut out, c.band[0]);
            put_u16(&mut out, c.band[1]);
            put_u16(&mut out, c.band[2]);
        }
    }
    out
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        if self.data.len() - self.at < N {
            return None;
        }
        let mut b = [0u8; N];
        b.copy_from_slice(&self.data[self.at..self.at + N]);
        self.at += N;
        Some(b)
    }
    fn u16(&mut self) -> Option<u16> {
        self.take::<2>().map(u16::from_le_bytes)
    }
    fn i16(&mut self) -> Option<i16> {
        self.take::<2>().map(i16::from_le_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take::<4>().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take::<8>().map(u64::from_le_bytes)
    }
    fn f32(&mut self) -> Option<f32> {
        self.take::<4>().map(f32::from_le_bytes)
    }
    fn f64(&mut self) -> Option<f64> {
        self.take::<8>().map(f64::from_le_bytes)
    }
    fn done(&self) -> bool {
        self.at == self.data.len()
    }
}

/// Reads the disk cache; rejects anything inconsistent.
pub fn deserialise(data: &[u8], out: &mut Summary) -> bool {
    let mut r = Reader { data, at: 0 };
    let Some(magic) = r.u32() else { return false };
    let Some(version) = r.u32() else { return false };
    if magic != MAGIC || version != FORMAT_VERSION {
        return false;
    }
    let (Some(frames), Some(sample_rate), Some(channels), Some(bucket), Some(scale), Some(peak), Some(level_count)) =
        (r.u64(), r.f64(), r.u32(), r.u64(), r.f32(), r.f32(), r.u32())
    else {
        return false;
    };
    if frames == 0
        || (channels != 1 && channels != 2)
        || (bucket as usize) < MIN_BUCKET
        || bucket & (bucket - 1) != 0
        || level_count == 0
        || level_count > 64
        || !(sample_rate > 0.0 && sample_rate < 1.0e7)
        || !(scale >= 1.0)
        || !peak.is_finite()
    {
        return false;
    }
    let mut s = Summary {
        sample_rate,
        frames: frames as usize,
        channels: channels as i32,
        bucket: bucket as usize,
        scale,
        peak,
        levels: Vec::new(),
    };
    let mut expected = s.frames.div_ceil(s.bucket);
    for _ in 0..level_count {
        let Some(count) = r.u64() else { return false };
        if count != expected as u64 || (r.data.len() - r.at) / 18 < count as usize {
            return false;
        }
        let mut level = vec![Column::default(); count as usize];
        for c in &mut level {
            let (Some(lo0), Some(lo1), Some(hi0), Some(hi1)) = (r.i16(), r.i16(), r.i16(), r.i16()) else { return false };
            let (Some(rms0), Some(rms1), Some(b0), Some(b1), Some(b2)) = (r.u16(), r.u16(), r.u16(), r.u16(), r.u16()) else {
                return false;
            };
            *c = Column { lo: [lo0, lo1], hi: [hi0, hi1], rms: [rms0, rms1], band: [b0, b1, b2] };
        }
        s.levels.push(level);
        expected = expected.div_ceil(LEVEL_FACTOR);
    }
    if !r.done() || s.levels.last().map_or(1, |l| l.len()) != 1 {
        return false;
    }
    *out = s;
    true
}

// --- colour ---

/// Share of each band in the column's colour (sums to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandMix {
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

/// The bands are weighted so typical music (energy falling with frequency) does not read as "all bass": mid ×1.6,
/// high ×3.2 in amplitude, then a gentle contrast (power 1.5) so a dominant band reads clearly.
pub fn band_mix(low: f32, mid: f32, high: f32) -> BandMix {
    let l = low.max(0.0).powf(1.5);
    let m = (mid.max(0.0) * 1.6).powf(1.5);
    let h = (high.max(0.0) * 3.2).powf(1.5);
    let sum = l + m + h;
    if !(sum > 1.0e-12) {
        return BandMix { low: 0.0, mid: 1.0, high: 0.0 }; // silence: neutral
    }
    BandMix { low: l / sum, mid: m / sum, high: h / sum }
}

/// The palette anchors.
pub const LOW_COLOUR: Rgb = Rgb { r: 1.00, g: 0.38, b: 0.20 }; // warm red-orange
pub const MID_COLOUR: Rgb = Rgb { r: 0.70, g: 0.88, b: 0.42 }; // soft lime
pub const HIGH_COLOUR: Rgb = Rgb { r: 0.52, g: 0.90, b: 1.00 }; // cool cyan-white

pub fn spectral_colour(mix: BandMix) -> Rgb {
    let mut c = Rgb {
        r: LOW_COLOUR.r * mix.low + MID_COLOUR.r * mix.mid + HIGH_COLOUR.r * mix.high,
        g: LOW_COLOUR.g * mix.low + MID_COLOUR.g * mix.mid + HIGH_COLOUR.g * mix.high,
        b: LOW_COLOUR.b * mix.low + MID_COLOUR.b * mix.mid + HIGH_COLOUR.b * mix.high,
    };
    // blends of opposite anchors drift to grey: push saturation back up and keep the colour bright
    let grey = (c.r + c.g + c.b) / 3.0;
    c.r = grey + (c.r - grey) * 1.3;
    c.g = grey + (c.g - grey) * 1.3;
    c.b = grey + (c.b - grey) * 1.3;
    let top = c.r.max(c.g).max(c.b);
    if top > 0.0 && top < 0.9 {
        let k = 0.9 / top;
        c.r *= k;
        c.g *= k;
        c.b *= k;
    }
    c.r = c.r.clamp(0.0, 1.0);
    c.g = c.g.clamp(0.0, 1.0);
    c.b = c.b.clamp(0.0, 1.0);
    c
}

/// [`spectral_colour`] of a drawn point's bands.
pub fn spectral_colour_of(p: &Point) -> Rgb {
    spectral_colour(band_mix(p.low, p.mid, p.high))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave_sine(hz: f64, amplitude: f32, frames: usize, rate: f64) -> Vec<f32> {
        (0..frames).map(|i| amplitude * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32).collect()
    }

    fn wave_noise(amplitude: f32, frames: usize) -> Vec<f32> {
        let mut x: u32 = 0x12345678;
        (0..frames)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                amplitude * ((x & 0xffffff) as f32 / 0x800000 as f32 - 1.0)
            })
            .collect()
    }

    fn wave_mix_of(v: &[f32]) -> BandMix {
        let s = analyse(v, &[], v.len(), 48000.0, None);
        // skip the first 0.1 s (filter settling)
        let p = s.query(4800.0, v.len() as f64, -1);
        band_mix(p.low, p.mid, p.high)
    }

    #[test]
    fn band_mix_follows_the_spectrum() {
        let frames = 48000;
        let low = wave_mix_of(&wave_sine(60.0, 0.8, frames, 48000.0));
        let mid = wave_mix_of(&wave_sine(1000.0, 0.8, frames, 48000.0));
        let high = wave_mix_of(&wave_sine(9000.0, 0.8, frames, 48000.0));
        let noise = wave_mix_of(&wave_noise(0.8, frames));
        assert!(low.low > 0.95 && low.mid < 0.05 && low.high < 0.01, "{low:?}");
        assert!(mid.mid > 0.95 && mid.low < 0.05 && mid.high < 0.05, "{mid:?}");
        assert!(high.high > 0.9 && high.low < 0.01, "{high:?}");
        // white noise: energy grows with bandwidth, so mostly "high", some "mid", little "low"
        assert!(noise.high > noise.mid && noise.mid > noise.low && noise.mid > 0.05 && noise.low < 0.1, "{noise:?}");
        assert!((noise.low + noise.mid + noise.high - 1.0).abs() < 1e-4);
        // bass + hats mixed at musical levels: both colours present
        let mut mix = wave_sine(55.0, 0.6, frames, 48000.0);
        let hats = wave_noise(0.08, frames);
        for (m, h) in mix.iter_mut().zip(&hats) {
            *m += h;
        }
        let both = wave_mix_of(&mix);
        assert!(both.low > 0.6 && both.high > 0.1 && both.high < 0.3, "{both:?}");
        // silence is neutral, never NaN
        let silent = band_mix(0.0, 0.0, 0.0);
        assert_eq!((silent.mid, silent.low, silent.high), (1.0, 0.0, 0.0));
    }

    #[test]
    fn spectral_colours_are_warm_to_cool() {
        let warm = spectral_colour(BandMix { low: 1.0, mid: 0.0, high: 0.0 });
        let neutral = spectral_colour(BandMix { low: 0.0, mid: 1.0, high: 0.0 });
        let cool = spectral_colour(BandMix { low: 0.0, mid: 0.0, high: 1.0 });
        assert!(warm.r > 0.9 && warm.r > warm.g && warm.g > warm.b);
        assert!(neutral.g > neutral.r && neutral.g > neutral.b);
        assert!(cool.b > 0.9 && cool.b > cool.r);
        // a blend stays bright and between its anchors
        let half = spectral_colour(BandMix { low: 0.5, mid: 0.0, high: 0.5 });
        assert!(half.r.max(half.g).max(half.b) >= 0.89);
        assert!(half.r < warm.r + 1e-6 && half.b > warm.b && half.b < cool.b + 1e-6);
        let mut l = 0.0f32;
        while l <= 1.0 {
            let mut h = 0.0f32;
            while l + h <= 1.0 {
                let c = spectral_colour(BandMix { low: l, mid: 1.0 - l - h, high: h });
                assert!((0.0..=1.0).contains(&c.r) && (0.0..=1.0).contains(&c.g) && (0.0..=1.0).contains(&c.b));
                h += 0.1;
            }
            l += 0.1;
        }
    }

    #[test]
    fn peaks_rms_and_levels() {
        let frames = 200000;
        let v = wave_sine(440.0, 0.5, frames, 48000.0);
        let s = analyse(&v, &[], frames, 48000.0, None);
        assert_eq!((s.channels, s.frames, s.bucket), (1, frames, MIN_BUCKET));
        assert_eq!(s.scale, 1.0);
        assert!((s.peak - 0.5).abs() < 1e-3);
        assert!(s.levels.len() > 5 && s.levels.last().unwrap().len() == 1);
        assert_eq!(s.levels[0].len(), (frames + MIN_BUCKET - 1) / MIN_BUCKET);
        for l in 1..s.levels.len() {
            assert_eq!(s.levels[l].len(), (s.levels[l - 1].len() + LEVEL_FACTOR - 1) / LEVEL_FACTOR);
        }
        // any zoom: min/max/RMS of a sine (RMS = A / √2)
        for span in [1000.0, 5000.0, 60000.0, 190000.0] {
            let p = s.query(1000.0, 1000.0 + span, 0);
            assert!(p.valid);
            assert!((p.hi - 0.5).abs() < 0.01 && (p.lo + 0.5).abs() < 0.01);
            assert!((p.rms - 0.5 / std::f32::consts::SQRT_2).abs() < 0.01);
        }
        // closer than one column: interpolated, still within the sine's range and continuous
        let mut previous = -1.0f32;
        let mut f = 50000.0;
        while f < 50000.0 + 4.0 * MIN_BUCKET as f64 {
            let p = s.query(f, f + 4.0, 0);
            assert!(p.valid && p.hi <= 0.51 && p.lo >= -0.51 && p.rms > 0.3);
            if previous >= 0.0 {
                assert!((p.rms - previous).abs() < 0.02);
            }
            previous = p.rms;
            f += 4.0;
        }
        // past the end: invalid; a range overlapping the end is clamped
        assert!(!s.query(frames as f64, frames as f64 + 100.0, 0).valid);
        assert!(s.query(frames as f64 - 10.0, frames as f64 + 1000.0, 0).valid);
        assert!(!analyse(&[], &[], 0, 48000.0, None).query(0.0, 10.0, -1).valid);
        assert!(s.memory_bytes() < frames / MIN_BUCKET * 18 * 3 / 2 + 4096);
    }

    #[test]
    fn stereo_and_loud_float_files() {
        let frames = 20000;
        let silent = vec![0.0f32; frames];
        let loud = wave_sine(100.0, 2.0, frames, 44100.0); // float file over 0 dBFS
        let s = analyse(&silent, &loud, frames, 44100.0, None);
        assert_eq!(s.channels, 2);
        assert!((s.scale - 2.0).abs() < 0.01);
        let l = s.query(0.0, frames as f64, 0);
        let r = s.query(0.0, frames as f64, 1);
        let both = s.query(0.0, frames as f64, -1);
        assert!(l.rms < 1e-3 && l.hi < 1e-3);
        assert!((r.hi - 2.0).abs() < 0.02 && (r.lo + 2.0).abs() < 0.02);
        assert!((both.hi - 2.0).abs() < 0.02 && both.rms > l.rms && both.rms < r.rms);
        // the same pointer twice is mono
        assert_eq!(analyse(&loud, &loud, frames, 44100.0, None).channels, 1);
        // cancelled: empty
        let cancel = AtomicBool::new(true);
        assert!(analyse(&loud, &[], frames, 44100.0, Some(&cancel)).levels.is_empty());
    }

    #[test]
    fn disk_cache_round_trip() {
        let v = wave_noise(0.7, 77777);
        let s = analyse(&v, &[], v.len(), 44100.0, None);
        let bytes = serialise(&s);
        let mut back = Summary::default();
        assert!(deserialise(&bytes, &mut back));
        assert_eq!((back.frames, back.channels, back.bucket, back.sample_rate), (s.frames, s.channels, s.bucket, s.sample_rate));
        assert_eq!(back.levels.len(), s.levels.len());
        for l in 0..s.levels.len() {
            assert_eq!(back.levels[l], s.levels[l]);
        }
        let a = s.query(100.0, 30000.0, 0);
        let b = back.query(100.0, 30000.0, 0);
        assert_eq!((a.hi, a.rms, a.high), (b.hi, b.rms, b.high));
        // damaged files are rejected (truncated, extra bytes, other version, wrong magic)
        let mut junk = Summary::default();
        assert!(!deserialise(&bytes[..bytes.len() - 1], &mut junk));
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(!deserialise(&longer, &mut junk));
        let mut other = bytes.clone();
        other[4] ^= 0xff;
        assert!(!deserialise(&other, &mut junk));
        other = bytes.clone();
        other[0] ^= 0xff;
        assert!(!deserialise(&other, &mut junk));
        assert!(!deserialise(&[], &mut junk));
    }
}
