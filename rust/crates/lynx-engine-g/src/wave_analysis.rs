//! Port of `src/core/WaveAnalysis.h` / `WaveAnalysis.cpp`.
//!
//! A Summary is a multi-resolution peak cache: level 0 holds one column per `bucket` frames (min/max per channel, RMS
//! per channel and the RMS of three frequency bands of the mono mix); each further level merges `level_factor` columns
//! of the one below. Drawing asks query() for any frame range and gets the right level.

use std::sync::atomic::{AtomicBool, Ordering};

pub const MIN_BUCKET: usize = 64; // frames per level-0 column (short files)
pub const MAX_BASE_COLUMNS: usize = 1 << 18; // longer files use a bigger level-0 bucket (memory bound)
pub const LEVEL_FACTOR: usize = 4;
pub const LOW_CROSSOVER_HZ: f64 = 250.0;
pub const HIGH_CROSSOVER_HZ: f64 = 4000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Column {
    pub lo: [i16; 2],  // min sample, scaled by Summary::scale
    pub hi: [i16; 2],  // max sample
    pub rms: [u16; 2], // RMS per channel
    pub band: [u16; 3], // RMS of the low / mid / high band (mono mix)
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
    pub valid: bool, // false: past the end of the audio
}

#[derive(Clone, Debug)]
pub struct Summary {
    pub sample_rate: f64,
    pub frames: usize,
    pub channels: i32,
    pub bucket: usize, // frames per level-0 column
    pub scale: f32,    // full scale of the quantised values (>= 1 for float files over 0 dBFS)
    pub peak: f32,     // loudest sample (absolute)
    pub levels: Vec<Vec<Column>>,
}

impl Default for Summary {
    fn default() -> Self {
        Self { sample_rate: 44100.0, frames: 0, channels: 1, bucket: MIN_BUCKET, scale: 1.0, peak: 0.0, levels: Vec::new() }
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

    /// `channel`: 0 = left, 1 = right, -1 = both merged. Frames are fractional; a range shorter than one level-0
    /// column is interpolated between neighbouring columns.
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
        let right = if self.channels > 1 { 1usize } else { 0 };

        let read = |c: &Column, lo: &mut f32, hi: &mut f32, rms: &mut f32| {
            if channel < 0 {
                *lo = c.lo[0].min(c.lo[right]) as f32 * sample_scale;
                *hi = c.hi[0].max(c.hi[right]) as f32 * sample_scale;
                let r0 = c.rms[0] as f32;
                let r1 = c.rms[right] as f32;
                *rms = ((r0 * r0 + r1 * r1) * 0.5).sqrt() * level_scale;
            } else {
                let ch = if channel > 0 { right } else { 0 };
                *lo = c.lo[ch] as f32 * sample_scale;
                *hi = c.hi[ch] as f32 * sample_scale;
                *rms = c.rms[ch] as f32 * level_scale;
            }
        };

        if span < self.bucket as f64 {
            let base = &self.levels[0];
            let pos = ((from_frame + to_frame) * 0.5 / self.bucket as f64 - 0.5).max(0.0);
            let i0 = (pos as usize).min(base.len() - 1);
            let i1 = (i0 + 1).min(base.len() - 1);
            let t = (pos - i0 as f64).clamp(0.0, 1.0) as f32;
            let (mut lo0, mut hi0, mut r0) = (0.0, 0.0, 0.0);
            let (mut lo1, mut hi1, mut r1) = (0.0, 0.0, 0.0);
            read(&base[i0], &mut lo0, &mut hi0, &mut r0);
            read(&base[i1], &mut lo1, &mut hi1, &mut r1);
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
        let first = ((from_frame / b) as usize).min(columns.len() - 1);
        let last = ((to_frame / b).ceil() as usize).clamp(first + 1, columns.len());

        let (mut lo, mut hi) = (0.0f32, 0.0f32);
        let mut sum_rms = 0.0f64;
        let mut sum_band = [0.0f64; 3];
        for i in first..last {
            let (mut c_lo, mut c_hi, mut c_rms) = (0.0, 0.0, 0.0);
            read(&columns[i], &mut c_lo, &mut c_hi, &mut c_rms);
            lo = if i == first { c_lo } else { lo.min(c_lo) };
            hi = if i == first { c_hi } else { hi.max(c_hi) };
            sum_rms += c_rms as f64 * c_rms as f64;
            for k in 0..3 {
                sum_band[k] += columns[i].band[k] as f64 * columns[i].band[k] as f64;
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

// 2nd-order Butterworth section (RBJ cookbook, Q = 1/sqrt 2), transposed direct form II, mono
#[derive(Clone, Copy, Default)]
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
        let alpha = w.sin() / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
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
fn merge(c: &[Column]) -> Column {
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
    let n = c.len() as f64;
    for ch in 0..2 {
        out.rms[ch] = (rms[ch] / n).sqrt().min(65535.0).round() as u16;
    }
    for b in 0..3 {
        out.band[b] = (band[b] / n).sqrt().min(65535.0).round() as u16;
    }
    out
}

/// Analyses `left` / `right` (right: None = mono) with `frames` frames at `sample_rate`. `cancel` is polled; a
/// cancelled analysis returns an empty Summary.
pub fn analyse(left: &[f32], right: Option<&[f32]>, frames: usize, sample_rate: f64, cancel: Option<&AtomicBool>) -> Summary {
    let mut s = Summary { sample_rate: if sample_rate > 0.0 { sample_rate } else { 44100.0 }, ..Default::default() };
    let frames = frames.min(left.len());
    s.frames = frames;
    s.channels = match right {
        Some(r) if !std::ptr::eq(left.as_ptr(), r.as_ptr()) => 2,
        _ => 1,
    };
    if frames == 0 {
        s.frames = 0;
        return s;
    }
    let left = &left[..frames];
    let right: &[f32] = if s.channels == 2 { &right.unwrap()[..frames] } else { left };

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
    s.levels.push(vec![Column::default(); columns]);
    for c in 0..columns {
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
            let (l, r) = (left[i], right[i]);
            lo[0] = lo[0].min(l);
            hi[0] = hi[0].max(l);
            lo[1] = lo[1].min(r);
            hi[1] = hi[1].max(r);
            sq[0] += l as f64 * l as f64;
            sq[1] += r as f64 * r as f64;

            let mono = 0.5 * (l as f64 + r as f64);
            let x = low_lp[0].process(mono);
            let low_band = low_lp[1].process(x);
            let x = mid_hp[0].process(mono);
            let x = mid_hp[1].process(x);
            let x = mid_lp[0].process(x);
            let mid_band = mid_lp[1].process(x);
            let x = high_hp[0].process(mono);
            let high_band = high_hp[1].process(x);
            band[0] += low_band * low_band;
            band[1] += mid_band * mid_band;
            band[2] += high_band * high_band;
        }
        let n = to - from;
        let col = &mut s.levels[0][c];
        for ch in 0..2 {
            col.lo[ch] = quantise_signed(lo[ch], s.scale);
            col.hi[ch] = quantise_signed(hi[ch], s.scale);
            col.rms[ch] = quantise_unsigned(rms16(sq[ch], n) as f64, s.scale);
        }
        for k in 0..3 {
            col.band[k] = quantise_unsigned(rms16(band[k], n) as f64, s.scale);
        }
    }

    // coarser levels until one column covers everything
    while s.levels.last().unwrap().len() > 1 {
        let below = s.levels.last().unwrap();
        let mut next = Vec::with_capacity(below.len().div_ceil(LEVEL_FACTOR));
        for i in 0..below.len().div_ceil(LEVEL_FACTOR) {
            let from = i * LEVEL_FACTOR;
            let count = LEVEL_FACTOR.min(below.len() - from);
            next.push(merge(&below[from..from + count]));
        }
        s.levels.push(next);
    }
    s
}

pub const FORMAT_VERSION: u32 = 1;
const MAGIC: u32 = 0x5657_594c; // "LYWV"

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_le_bytes());
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.data.len() - self.at < n {
            return None;
        }
        let s = &self.data[self.at..self.at + n];
        self.at += n;
        Some(s)
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8).map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    }
    fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits)
    }
    fn f64(&mut self) -> Option<f64> {
        self.u64().map(f64::from_bits)
    }
}

/// Disk cache format (little-endian, versioned).
pub fn serialise(s: &Summary) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + s.memory_bytes());
    put_u32(&mut out, MAGIC);
    put_u32(&mut out, FORMAT_VERSION);
    put_u64(&mut out, s.frames as u64);
    put_f64(&mut out, s.sample_rate);
    put_u32(&mut out, s.channels as u32);
    put_u64(&mut out, s.bucket as u64);
    put_f32(&mut out, s.scale);
    put_f32(&mut out, s.peak);
    put_u32(&mut out, s.levels.len() as u32);
    for level in &s.levels {
        put_u64(&mut out, level.len() as u64);
        for c in level {
            for v in c.lo {
                put_u16(&mut out, v as u16);
            }
            for v in c.hi {
                put_u16(&mut out, v as u16);
            }
            for v in c.rms {
                put_u16(&mut out, v);
            }
            for v in c.band {
                put_u16(&mut out, v);
            }
        }
    }
    out
}

/// `deserialise` rejects anything inconsistent.
pub fn deserialise(data: &[u8]) -> Option<Summary> {
    if data.is_empty() {
        return None;
    }
    let mut r = Reader { data, at: 0 };
    let magic = r.u32()?;
    let version = r.u32()?;
    if magic != MAGIC || version != FORMAT_VERSION {
        return None;
    }
    let frames = r.u64()?;
    let sample_rate = r.f64()?;
    let channels = r.u32()?;
    let bucket = r.u64()?;
    let scale = r.f32()?;
    let peak = r.f32()?;
    let level_count = r.u32()?;
    if frames == 0
        || (channels != 1 && channels != 2)
        || bucket < MIN_BUCKET as u64
        || (bucket & (bucket - 1)) != 0
        || level_count == 0
        || level_count > 64
        || !(sample_rate > 0.0 && sample_rate < 1.0e7)
        || !(scale >= 1.0)
        || !peak.is_finite()
    {
        return None;
    }
    let mut s = Summary { sample_rate, frames: frames as usize, channels: channels as i32, bucket: bucket as usize, scale, peak, levels: Vec::new() };
    let mut expected = (s.frames + s.bucket - 1) / s.bucket;
    for _ in 0..level_count {
        let count = r.u64()?;
        if count != expected as u64 || (data.len() - r.at) / std::mem::size_of::<Column>() < count as usize {
            return None;
        }
        let mut level = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let mut c = Column::default();
            for v in &mut c.lo {
                *v = r.u16()? as i16;
            }
            for v in &mut c.hi {
                *v = r.u16()? as i16;
            }
            for v in &mut c.rms {
                *v = r.u16()?;
            }
            for v in &mut c.band {
                *v = r.u16()?;
            }
            level.push(c);
        }
        s.levels.push(level);
        expected = expected.div_ceil(LEVEL_FACTOR);
    }
    if r.at != data.len() || s.levels.last().unwrap().len() != 1 {
        return None;
    }
    Some(s)
}

// --- colour --------------------------------------------------------------------------------------

/// Share of each band in the column's colour (sums to 1). Mid x1.6, high x3.2 in amplitude.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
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

pub fn spectral_colour(mix: &BandMix) -> Rgb {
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

pub fn spectral_colour_of_point(p: &Point) -> Rgb {
    spectral_colour(&band_mix(p.low, p.mid, p.high))
}
