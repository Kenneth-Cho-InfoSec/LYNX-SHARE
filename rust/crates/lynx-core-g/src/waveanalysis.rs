//! Waveform analysis for drawing audio (Playlist audio clips, the Sampler editor, the Browser preview).
//! Port of `core/WaveAnalysis.{h,cpp}`.
//!
//! A [`Summary`] is a multi-resolution peak cache: level 0 holds one column per `bucket` frames (min/max per
//! channel, RMS per channel and the RMS of three frequency bands of the mono mix); each further level merges
//! `levelFactor` columns of the one below. Drawing asks [`Summary::query`] for any frame range and gets the right
//! level, so zooming in or out stays detailed and costs a handful of columns per pixel.
//!
//! The bands (low < 250 Hz, mid 250 Hz - 4 kHz, high > 4 kHz) come from 4th-order Linkwitz-Riley-style
//! crossovers (two cascaded 2nd-order Butterworth sections); [`spectral_colour`] turns a band mix into a colour of
//! LYNX's palette (low = warm red-orange, mid = soft lime, high = cool cyan-white).

use std::sync::atomic::{AtomicBool, Ordering};

/// Frames per level-0 column (short files).
pub const MIN_BUCKET: usize = 64;
/// Longer files use a bigger level-0 bucket (memory bound).
pub const MAX_BASE_COLUMNS: usize = 1 << 18;
pub const LEVEL_FACTOR: usize = 4;
pub const LOW_CROSSOVER_HZ: f64 = 250.0;
pub const HIGH_CROSSOVER_HZ: f64 = 4000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Column {
    /// min/max sample, scaled by `Summary::scale`
    pub lo: [i16; 2],
    pub hi: [i16; 2],
    /// RMS per channel
    pub rms: [u16; 2],
    /// RMS of the low / mid / high band (mono mix)
    pub band: [u16; 3],
}

impl Column {
    /// 18 bytes, little-endian: the disk-cache layout.
    fn write_le(&self, out: &mut Vec<u8>) {
        for v in self.lo.iter().chain(self.hi.iter()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in self.rms.iter().chain(self.band.iter()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }

    fn read_le(p: &mut &[u8]) -> Option<Self> {
        const N: usize = 18;
        if p.len() < N {
            return None;
        }
        let (head, tail) = p.split_at(N);
        *p = tail;
        let i16_at = |i: usize| i16::from_le_bytes([head[i], head[i + 1]]);
        let u16_at = |i: usize| u16::from_le_bytes([head[i], head[i + 1]]);
        Some(Self {
            lo: [i16_at(0), i16_at(2)],
            hi: [i16_at(4), i16_at(6)],
            rms: [u16_at(8), u16_at(10)],
            band: [u16_at(12), u16_at(14), u16_at(16)],
        })
    }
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
    /// false: past the end of the audio
    pub valid: bool,
}

#[derive(Clone, Debug)]
pub struct Summary {
    pub sample_rate: f64,
    pub frames: usize,
    pub channels: i32,
    /// frames per level-0 column
    pub bucket: usize,
    /// full scale of the quantised values (>= 1 for float files over 0 dBFS)
    pub scale: f32,
    /// loudest sample (absolute)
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
        let mut total = std::mem::size_of::<Summary>();
        for l in &self.levels {
            total += l.len() * std::mem::size_of::<Column>();
        }
        total
    }

    /// `channel`: 0 = left, 1 = right, -1 = both merged. Frames are fractional; a range shorter than one level-0
    /// column is interpolated between neighbouring columns (smooth when zoomed far in).
    pub fn query(&self, from_frame: f64, to_frame: f64, channel: i32) -> Point {
        let mut p = Point::default();
        if self.levels.is_empty() || self.levels[0].is_empty() || from_frame >= self.frames as f64 || to_frame <= 0.0 {
            return p;
        }

        let from = from_frame.max(0.0);
        let to = to_frame.min(self.frames as f64).max(from);
        let span = to - from;
        let sample_scale = self.scale / 32767.0;
        let level_scale = self.scale / 65535.0;
        let right = if self.channels > 1 { 1 } else { 0 };

        let read = |c: &Column| -> (f32, f32, f32) {
            if channel < 0 {
                let lo = c.lo[0].min(c.lo[right]) as f32 * sample_scale;
                let hi = c.hi[0].max(c.hi[right]) as f32 * sample_scale;
                let r0 = c.rms[0] as f32;
                let r1 = c.rms[right] as f32;
                let rms = ((r0 * r0 + r1 * r1) * 0.5).sqrt() * level_scale;
                (lo, hi, rms)
            } else {
                let ch = if channel > 0 { right } else { 0 };
                (c.lo[ch] as f32 * sample_scale, c.hi[ch] as f32 * sample_scale, c.rms[ch] as f32 * level_scale)
            }
        };

        if span < self.bucket as f64 {
            // closer than one column per pixel: interpolate between neighbouring column centres
            let base = &self.levels[0];
            let pos = ((from + to) * 0.5 / self.bucket as f64 - 0.5).max(0.0);
            let i0 = (pos as usize).min(base.len() - 1);
            let i1 = (i0 + 1).min(base.len() - 1);
            let t = (pos - i0 as f64).clamp(0.0, 1.0) as f32;
            let (lo0, hi0, r0) = read(&base[i0]);
            let (lo1, hi1, r1) = read(&base[i1]);
            p.lo = lo0 + (lo1 - lo0) * t;
            p.hi = hi0 + (hi1 - hi0) * t;
            p.rms = r0 + (r1 - r0) * t;
            p.low = (base[i0].band[0] as f32 + (base[i1].band[0] as f32 - base[i0].band[0] as f32) * t) * level_scale;
            p.mid = (base[i0].band[1] as f32 + (base[i1].band[1] as f32 - base[i0].band[1] as f32) * t) * level_scale;
            p.high = (base[i0].band[2] as f32 + (base[i1].band[2] as f32 - base[i0].band[2] as f32) * t) * level_scale;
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
        let first = ((from / b) as usize).min(columns.len() - 1);
        let last = ((to / b).ceil() as usize).clamp(first + 1, columns.len());

        let mut lo = 0.0f32;
        let mut hi = 0.0f32;
        let mut sum_rms = 0.0f64;
        let mut sum_band = [0.0f64; 3];
        for (i, col) in columns.iter().enumerate().take(last).skip(first) {
            let (c_lo, c_hi, c_rms) = read(col);
            lo = if i == first { c_lo } else { lo.min(c_lo) };
            hi = if i == first { c_hi } else { hi.max(c_hi) };
            sum_rms += c_rms as f64 * c_rms as f64;
            for k in 0..3 {
                sum_band[k] += col.band[k] as f64 * col.band[k] as f64;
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

/// 2nd-order Butterworth section (RBJ cookbook, Q = 1/sqrt 2), transposed direct form II, mono.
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
        let (b0, b1) = if high_pass {
            ((1.0 + cw) / 2.0 / a0, -(1.0 + cw) / a0)
        } else {
            ((1.0 - cw) / 2.0 / a0, (1.0 - cw) / a0)
        };
        Self { b0, b1, b2: b0, a1: -2.0 * cw / a0, a2: (1.0 - alpha) / a0, z1: 0.0, z2: 0.0 }
    }

    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

fn quantise_signed(v: f32, scale: f32) -> i16 {
    (f32::clamp(v / scale, -1.0, 1.0) * 32767.0).round() as i16
}

fn quantise_unsigned(v: f64, scale: f32) -> u16 {
    (f64::clamp(v / scale as f64, 0.0, 1.0) * 65535.0).round() as u16
}

fn rms16(sum_of_squares: f64, n: usize) -> f32 {
    if n == 0 { 0.0 } else { (sum_of_squares / n as f64).sqrt() as f32 }
}

/// Merges `count` columns into one (min of mins, max of maxes, RMS of RMS values).
fn merge(c: &[Column]) -> Column {
    let count = c.len();
    let mut out = Column::default();
    for ch in 0..2 {
        out.lo[ch] = c[0].lo[ch];
        out.hi[ch] = c[0].hi[ch];
    }
    let mut rms = [0.0f64; 2];
    let mut band = [0.0f64; 3];
    for col in c {
        for ch in 0..2 {
            out.lo[ch] = out.lo[ch].min(col.lo[ch]);
            out.hi[ch] = out.hi[ch].max(col.hi[ch]);
            rms[ch] += col.rms[ch] as f64 * col.rms[ch] as f64;
        }
        for b in 0..3 {
            band[b] += col.band[b] as f64 * col.band[b] as f64;
        }
    }
    for ch in 0..2 {
        out.rms[ch] = f64::min(65535.0, (rms[ch] / count as f64).sqrt()).round() as u16;
    }
    for b in 0..3 {
        out.band[b] = f64::min(65535.0, (band[b] / count as f64).sqrt()).round() as u16;
    }
    out
}

/// `right` == `left` (or `None`): mono. `cancel` (optional) is polled; a cancelled analysis returns an empty Summary.
pub fn analyse(
    left: Option<&[f32]>,
    right: Option<&[f32]>,
    frames: usize,
    sample_rate: f64,
    cancel: Option<&AtomicBool>,
) -> Summary {
    let mut s = Summary {
        sample_rate: if sample_rate > 0.0 { sample_rate } else { 44100.0 },
        frames,
        channels: match (left, right) {
            (Some(l), Some(r)) if !std::ptr::eq(l.as_ptr(), r.as_ptr()) => 2,
            _ => 1,
        },
        ..Default::default()
    };

    let left = match left {
        Some(l) if frames != 0 => l,
        _ => {
            s.frames = 0;
            return s;
        }
    };
    let right = if s.channels == 2 { right.unwrap() } else { left };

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
    let mut low_lp = [Section::make(LOW_CROSSOVER_HZ, s.sample_rate, false), Section::make(LOW_CROSSOVER_HZ, s.sample_rate, false)];
    let mut mid_hp = [Section::make(LOW_CROSSOVER_HZ, s.sample_rate, true), Section::make(LOW_CROSSOVER_HZ, s.sample_rate, true)];
    let mut mid_lp = [Section::make(HIGH_CROSSOVER_HZ, s.sample_rate, false), Section::make(HIGH_CROSSOVER_HZ, s.sample_rate, false)];
    let mut high_hp = [Section::make(HIGH_CROSSOVER_HZ, s.sample_rate, true), Section::make(HIGH_CROSSOVER_HZ, s.sample_rate, true)];

    let columns = frames.div_ceil(s.bucket);
    let mut base = vec![Column::default(); columns];

    for (c, col) in base.iter_mut().enumerate() {
        if let Some(cancel) = cancel {
            if (c & 255) == 0 && cancel.load(Ordering::Relaxed) {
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
            sq[0] += l as f64 * l as f64;
            sq[1] += r as f64 * r as f64;

            let mono = 0.5 * (l as f64 + r as f64);
            let low1 = low_lp[0].process(mono);
            let low_band = low_lp[1].process(low1);
            let mid1 = mid_hp[0].process(mono);
            let mid2 = mid_hp[1].process(mid1);
            let mid3 = mid_lp[0].process(mid2);
            let mid_band = mid_lp[1].process(mid3);
            let high1 = high_hp[0].process(mono);
            let high_band = high_hp[1].process(high1);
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
    while s.levels.last().unwrap().len() > 1 {
        let below = s.levels.last().unwrap();
        let mut next = Vec::with_capacity(below.len().div_ceil(LEVEL_FACTOR));
        let mut i = 0;
        while i < below.len() {
            let end = (i + LEVEL_FACTOR).min(below.len());
            next.push(merge(&below[i..end]));
            i += LEVEL_FACTOR;
        }
        s.levels.push(next);
    }

    s
}

/// Disk cache format (little-endian, versioned).
pub const FORMAT_VERSION: u32 = 1;
const MAGIC: u32 = 0x5657_594c; // "LYWV"

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

struct Reader<'a> {
    p: &'a [u8],
}

impl<'a> Reader<'a> {
    fn u32(&mut self) -> Option<u32> {
        let a: [u8; 4] = self.p.get(..4)?.try_into().ok()?;
        self.p = &self.p[4..];
        Some(u32::from_le_bytes(a))
    }

    fn u64(&mut self) -> Option<u64> {
        let a: [u8; 8] = self.p.get(..8)?.try_into().ok()?;
        self.p = &self.p[8..];
        Some(u64::from_le_bytes(a))
    }

    fn f64(&mut self) -> Option<f64> {
        let a: [u8; 8] = self.p.get(..8)?.try_into().ok()?;
        self.p = &self.p[8..];
        Some(f64::from_le_bytes(a))
    }

    fn f32(&mut self) -> Option<f32> {
        let a: [u8; 4] = self.p.get(..4)?.try_into().ok()?;
        self.p = &self.p[4..];
        Some(f32::from_le_bytes(a))
    }
}

pub fn serialise(s: &Summary) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + s.memory_bytes());
    put_u32(&mut out, MAGIC);
    put_u32(&mut out, FORMAT_VERSION);
    put_u64(&mut out, s.frames as u64);
    put_u64(&mut out, s.sample_rate.to_bits());
    put_u32(&mut out, s.channels as u32);
    put_u64(&mut out, s.bucket as u64);
    put_u32(&mut out, s.scale.to_bits());
    put_u32(&mut out, s.peak.to_bits());
    put_u32(&mut out, s.levels.len() as u32);
    for level in &s.levels {
        put_u64(&mut out, level.len() as u64);
        for col in level {
            col.write_le(&mut out);
        }
    }
    out
}

pub fn deserialise(data: &[u8], out: &mut Summary) -> bool {
    let mut r = Reader { p: data };
    let Some(m) = r.u32() else { return false };
    let Some(version) = r.u32() else { return false };
    if m != MAGIC || version != FORMAT_VERSION {
        return false;
    }
    let mut s = Summary::default();
    let Some(frames) = r.u64() else { return false };
    let Some(sample_rate) = r.f64() else { return false };
    let Some(channels) = r.u32() else { return false };
    let Some(bucket) = r.u64() else { return false };
    let Some(scale) = r.f32() else { return false };
    let Some(peak) = r.f32() else { return false };
    let Some(level_count) = r.u32() else { return false };
    let bucket = bucket as usize;
    if frames == 0
        || (channels != 1 && channels != 2)
        || bucket < MIN_BUCKET
        || (bucket & (bucket - 1)) != 0
        || level_count == 0
        || level_count > 64
        || !(sample_rate > 0.0 && sample_rate < 1.0e7)
        || !(scale >= 1.0)
        || !peak.is_finite()
    {
        return false;
    }

    s.frames = frames as usize;
    s.sample_rate = sample_rate;
    s.channels = channels as i32;
    s.bucket = bucket;
    s.scale = scale;
    s.peak = peak;
    let mut expected = s.frames.div_ceil(s.bucket);

    for _ in 0..level_count {
        let Some(count) = r.u64() else { return false };
        if count != expected as u64 {
            return false;
        }
        let mut level = Vec::with_capacity(count as usize);
        for _ in 0..count {
            match Column::read_le(&mut r.p) {
                Some(c) => level.push(c),
                None => return false,
            }
        }
        s.levels.push(level);
        expected = expected.div_ceil(LEVEL_FACTOR);
    }

    if !r.p.is_empty() || s.levels.last().map(Vec::len) != Some(1) {
        return false;
    }

    *out = s;
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
/// Share of each band in the column's colour (sums to 1).
pub struct BandMix {
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

pub const LOW_COLOUR: Rgb = Rgb { r: 1.00, g: 0.38, b: 0.20 }; // warm red-orange
pub const MID_COLOUR: Rgb = Rgb { r: 0.70, g: 0.88, b: 0.42 }; // soft lime
pub const HIGH_COLOUR: Rgb = Rgb { r: 0.52, g: 0.90, b: 1.00 }; // cool cyan-white

pub fn band_mix(low: f32, mid: f32, high: f32) -> BandMix {
    // weighted amplitudes, then a gentle contrast (power 1.5) so a dominant band reads clearly
    let l = low.max(0.0).powf(1.5);
    let m = (mid.max(0.0) * 1.6).powf(1.5);
    let h = (high.max(0.0) * 3.2).powf(1.5);
    let sum = l + m + h;

    if !(sum > 1.0e-12) {
        return BandMix { low: 0.0, mid: 1.0, high: 0.0 }; // silence: neutral
    }
    BandMix { low: l / sum, mid: m / sum, high: h / sum }
}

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

pub fn spectral_colour_of(p: Point) -> Rgb {
    spectral_colour(band_mix(p.low, p.mid, p.high))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, amplitude: f32, frames: usize, rate: f64) -> Vec<f32> {
        (0..frames).map(|i| amplitude * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32).collect()
    }

    fn noise(amplitude: f32, frames: usize) -> Vec<f32> {
        let mut x = 0x1234_5678u32;
        (0..frames)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                amplitude * ((x & 0xffffff) as f32 / 0x800000 as f32 - 1.0)
            })
            .collect()
    }

    fn mix_of(v: &[f32]) -> BandMix {
        let s = analyse(Some(v), None, v.len(), 48000.0, None);
        // skip the first 0.1 s (filter settling)
        let p = s.query(4800.0, v.len() as f64, -1);
        band_mix(p.low, p.mid, p.high)
    }

    #[test]
    fn band_mix_follows_the_spectrum() {
        let frames = 48000;
        let low = mix_of(&sine(60.0, 0.8, frames, 48000.0));
        let mid = mix_of(&sine(1000.0, 0.8, frames, 48000.0));
        let high = mix_of(&sine(9000.0, 0.8, frames, 48000.0));
        let n = mix_of(&noise(0.8, frames));

        assert!(low.low > 0.95 && low.mid < 0.05 && low.high < 0.01, "{low:?}");
        assert!(mid.mid > 0.95 && mid.low < 0.05 && mid.high < 0.05, "{mid:?}");
        assert!(high.high > 0.9 && high.low < 0.01, "{high:?}");
        // white noise: energy grows with bandwidth, so mostly "high", some "mid", little "low"
        assert!(n.high > n.mid && n.mid > n.low && n.mid > 0.05 && n.low < 0.1, "{n:?}");
        assert!((n.low + n.mid + n.high - 1.0).abs() < 1.0e-4);

        // bass + hats mixed at musical levels: both colours present
        let mut mix = sine(55.0, 0.6, frames, 48000.0);
        let hats = noise(0.08, frames);
        for i in 0..frames {
            mix[i] += hats[i];
        }
        let both = mix_of(&mix);
        assert!(both.low > 0.6 && both.high > 0.1 && both.high < 0.3, "{both:?}");

        // silence is neutral, never NaN
        let silent = band_mix(0.0, 0.0, 0.0);
        assert!(silent.mid == 1.0 && silent.low == 0.0 && silent.high == 0.0);
    }

    #[test]
    fn band_mix_weights_and_defaults() {
        // silence (or negative levels) is the neutral mid mix
        assert_eq!(band_mix(0.0, 0.0, 0.0), BandMix { low: 0.0, mid: 1.0, high: 0.0 });
        assert_eq!(band_mix(-1.0, -1.0, -1.0), band_mix(0.0, 0.0, 0.0));
        // the weights are low^1.5, (mid*1.6)^1.5, (high*3.2)^1.5, normalised
        let l = band_mix(1.0, 0.0, 0.0);
        assert_eq!((l.low, l.mid, l.high), (1.0, 0.0, 0.0));
        let h = band_mix(0.0, 0.0, 1.0);
        assert!((h.high - 1.0).abs() < 1e-6);
        let m = band_mix(0.0, 1.0, 0.0);
        assert!((m.mid - 1.0).abs() < 1e-6);
        for (a, b, c) in [(0.1, 0.2, 0.3), (1.0, 1.0, 1.0)] {
            let x = band_mix(a, b, c);
            assert!((x.low + x.mid + x.high - 1.0).abs() < 1e-6);
        }
        // an all-zero mix is black; the point helper is the mix of its bands
        assert_eq!(spectral_colour(BandMix::default()), Rgb::default());
        assert_eq!(spectral_colour_of(Point::default()), spectral_colour(band_mix(0.0, 0.0, 0.0)));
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
        let frames = 200_000;
        let v = sine(440.0, 0.5, frames, 48000.0);
        let s = analyse(Some(&v), None, frames, 48000.0, None);

        assert!(s.channels == 1 && s.frames == frames && s.bucket == MIN_BUCKET && s.scale == 1.0);
        assert!((s.peak - 0.5).abs() < 1e-3);
        assert!(s.levels.len() > 5 && s.levels.last().unwrap().len() == 1);
        assert_eq!(s.levels[0].len(), frames.div_ceil(MIN_BUCKET));
        for l in 1..s.levels.len() {
            assert_eq!(s.levels[l].len(), s.levels[l - 1].len().div_ceil(LEVEL_FACTOR));
        }

        // any zoom: min/max/RMS of a sine (RMS = A / sqrt 2)
        for span in [1000.0, 5000.0, 60000.0, 190000.0] {
            let p = s.query(1000.0, 1000.0 + span, 0);
            assert!(p.valid);
            assert!((p.hi - 0.5).abs() < 0.01 && (p.lo + 0.5).abs() < 0.01);
            assert!((p.rms - 0.5 / 2.0f32.sqrt()).abs() < 0.01);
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
        assert!(!analyse(None, None, 0, 48000.0, None).query(0.0, 10.0, -1).valid);
        assert!(s.memory_bytes() < frames / MIN_BUCKET * std::mem::size_of::<Column>() * 3 / 2 + 4096);
    }

    #[test]
    fn stereo_and_loud_float_files() {
        let frames = 20_000;
        let silent = vec![0.0f32; frames];
        let loud = sine(100.0, 2.0, frames, 44100.0); // float file over 0 dBFS
        let s = analyse(Some(&silent), Some(&loud), frames, 44100.0, None);

        assert!(s.channels == 2 && (s.scale - 2.0).abs() < 0.01);
        let l = s.query(0.0, frames as f64, 0);
        let r = s.query(0.0, frames as f64, 1);
        let both = s.query(0.0, frames as f64, -1);
        assert!(l.rms < 1e-3 && l.hi < 1e-3);
        assert!((r.hi - 2.0).abs() < 0.02 && (r.lo + 2.0).abs() < 0.02);
        assert!((both.hi - 2.0).abs() < 0.02 && both.rms > l.rms && both.rms < r.rms);

        // the same pointer twice is mono
        assert!(analyse(Some(&loud), Some(&loud), frames, 44100.0, None).channels == 1);

        // cancelled: empty
        let cancel = AtomicBool::new(true);
        assert!(analyse(Some(&loud), None, frames, 44100.0, Some(&cancel)).levels.is_empty());
    }

    #[test]
    fn deserialise_rejects_bad_headers() {
        let col = Column { lo: [1, -2], hi: [3, -4], rms: [5, 6], band: [7, 8, 9] };
        let valid = || Summary {
            frames: 64, bucket: MIN_BUCKET, channels: 1, sample_rate: 44100.0,
            scale: 1.0, peak: 0.5, levels: vec![vec![col], vec![col]],
        };
        let mut back = Summary::default();
        assert!(deserialise(&serialise(&valid()), &mut back));
        assert_eq!(back.levels, vec![vec![col], vec![col]]);
        assert_eq!(back.bucket_of(2), MIN_BUCKET * 16);
        assert!(back.memory_bytes() > 2 * std::mem::size_of::<Column>());

        let mut bad = Vec::new();
        let mut push = |f: &dyn Fn(&mut Summary)| {
            let mut s = valid();
            f(&mut s);
            bad.push(serialise(&s));
        };
        push(&|s| s.frames = 0);
        push(&|s| s.channels = 0);
        push(&|s| s.channels = 3);
        push(&|s| s.bucket = MIN_BUCKET / 2);
        push(&|s| s.bucket = MIN_BUCKET + 1); // not a power of two
        push(&|s| s.sample_rate = 0.0);
        push(&|s| s.sample_rate = 1.0e7);
        push(&|s| s.scale = 0.5);
        push(&|s| s.scale = f32::NAN);
        push(&|s| s.peak = f32::INFINITY);
        push(&|s| s.levels.clear());
        push(&|s| s.levels = vec![vec![col]; 65]);
        push(&|s| s.frames = 128); // level 0 should hold 2 columns
        push(&|s| { s.frames = 256; s.levels = vec![vec![col; 4]]; }); // the last level must be one column
        let kept = valid();
        for b in &bad {
            let mut out = kept.clone();
            assert!(!deserialise(b, &mut out));
            assert_eq!(serialise(&out), serialise(&kept)); // untouched on failure
        }
    }

    #[test]
    fn disk_cache_round_trip() {
        let v = noise(0.7, 77777);
        let s = analyse(Some(&v), None, v.len(), 44100.0, None);
        let bytes = serialise(&s);

        let mut back = Summary::default();
        assert!(deserialise(&bytes, &mut back));
        assert!(back.frames == s.frames && back.channels == s.channels && back.bucket == s.bucket && back.sample_rate == s.sample_rate);
        assert_eq!(back.levels.len(), s.levels.len());
        for l in 0..s.levels.len() {
            assert_eq!(back.levels[l], s.levels[l]);
        }
        let a = s.query(100.0, 30000.0, 0);
        let b = back.query(100.0, 30000.0, 0);
        assert!(a.hi == b.hi && a.rms == b.rms && a.high == b.high);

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
