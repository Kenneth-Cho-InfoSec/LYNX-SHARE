//! Port of `src/core/TakeRecording.h` / `TakeRecording.cpp`, the parts that need no audio device and no song
//! editing: latency compensation, take placement / punch / loop passes, the latency ping, the crash-safe WAV
//! writer and repair, the journal and take names.
//!
//! The `Song`-facing half (`takeTrack`, `linkTakeTrack`, `playbackInsert`, `armedRecordsNothing`,
//! `placeTakeClips`, `compTrackOf`, `promoteTake`) needs `Recorder` / `Pdc` and is left to those ports; the take
//! stream (`TakeStream`) is not ported yet either.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

// --- latency compensation -----------------------------------------------------------------------------------------

/// What delays a recorded sample from the moment its sound played. `measured` is a round trip measured with the
/// ping, -1 when there is none: then the driver's reported input + output latencies stand in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Latency {
    pub driver_input: i32,
    pub driver_output: i32,
    pub measured: i32,
    pub manual: i32,
    pub pdc: i32,
}

impl Latency {
    pub fn round_trip(&self) -> i32 {
        if self.measured >= 0 { self.measured } else { self.driver_input + self.driver_output }
    }
    pub fn total(&self) -> i32 {
        self.round_trip() + self.manual + self.pdc
    }
}

/// FL's Mixer > Disk recording > "Latency compensation": with it off a take lands where its first sample arrived.
pub fn compensation(latency: &Latency, on: bool) -> i32 {
    if on { latency.total() } else { 0 }
}

/// Key of a device setup a measurement belongs to ("type|device|input|rate|block").
pub fn setup_key(kind: &str, output: &str, input: &str, sample_rate: f64, block: i32) -> String {
    format!("{kind}|{output}|{input}|{}|{block}", sample_rate.round() as i64)
}

// --- placement ----------------------------------------------------------------------------------------------------

/// A recorded take on the song timeline. The clip starts on a whole tick; the source offset keeps the rest so the
/// take's samples sit where they were played, to the sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    pub start: i64,
    pub length: i64,
    pub offset: i64,
    pub offset_fraction: f32,
    pub exact_start: f64,   // song tick of the take's first sample (may be negative)
    pub ticks: f64,        // the take's length in ticks
    pub latency_ticks: f64, // the compensation in ticks
}

impl Placement {
    pub fn valid(&self) -> bool {
        self.length > 0
    }
}

/// A part of a take: its song range and the source audio it plays.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Part {
    pub start: i64,
    pub length: i64,
    pub offset: i64,
    pub offset_fraction: f32,
}

/// `[in, out)` ticks (the C++ `Recorder.h`'s `PunchRange`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PunchRange {
    pub start: i64,
    pub end: i64,
}

// A part whose audio starts at unwrapped tick `u_from` and ends at `u_to`, placed at song tick `s_from`.
fn make_part(p: &Placement, u_from: f64, u_to: f64, s_from: f64) -> Option<Part> {
    let clip_start = 0.max((s_from - 1.0e-7).ceil() as i64);
    let skip_ticks = (u_from - p.exact_start) + (clip_start as f64 - s_from);
    let s_to = s_from + (u_to - u_from);
    let clip_end = (s_to + 1.0e-7).floor() as i64;
    if clip_end <= clip_start || skip_ticks < -1.0e-6 {
        return None;
    }
    let offset = skip_ticks.round() as i64;
    Some(Part { start: clip_start, length: clip_end - clip_start, offset, offset_fraction: (skip_ticks - offset as f64) as f32 })
}

pub fn place(first_tick: f64, take_ticks: f64, ticks_per_sample: f64, latency: i32) -> Placement {
    let mut p = Placement::default();
    if !(take_ticks > 0.0) || !(ticks_per_sample > 0.0) {
        return p;
    }
    p.exact_start = first_tick - latency as f64 * ticks_per_sample;
    p.ticks = take_ticks;
    p.latency_ticks = latency as f64 * ticks_per_sample;
    if let Some(part) = make_part(&p, p.exact_start, p.exact_start + take_ticks, p.exact_start) {
        p.start = part.start;
        p.length = part.length;
        p.offset = part.offset;
        p.offset_fraction = part.offset_fraction;
    }
    p
}

pub fn punch(p: &Placement, ranges: &[PunchRange]) -> Vec<Part> {
    if !p.valid() {
        return Vec::new();
    }
    if ranges.is_empty() {
        return vec![Part { start: p.start, length: p.length, offset: p.offset, offset_fraction: p.offset_fraction }];
    }
    let mut out = Vec::new();
    for r in ranges {
        let from = p.start.max(r.start);
        let to = (p.start + p.length).min(r.end);
        if to > from {
            out.push(Part { start: from, length: to - from, offset: p.offset + (from - p.start), offset_fraction: p.offset_fraction });
        }
    }
    out
}

/// Loop recording: a take recorded while the transport looped over `[loop_start, loop_end)` cut into one part per
/// pass (pre-roll before the loop left out). `wraps` = where the transport jumped back, in ticks of the take from
/// its first sample (empty: computed for an exact loop length).
pub fn loop_passes(
    p: &Placement,
    loop_start: i64,
    loop_end: i64,
    minimum: i64,
    mut wraps: Vec<f64>,
) -> Vec<Part> {
    if loop_end <= loop_start || !(p.ticks > 0.0) {
        return punch(p, &[]);
    }
    let first_tick = p.exact_start + p.latency_ticks;
    if wraps.is_empty() {
        // an exact loop: the first wrap where the transport reaches loopEnd, then every L
        let mut w = loop_end as f64 - first_tick;
        while w < p.ticks {
            if w > 0.0 {
                wraps.push(w);
            }
            w += (loop_end - loop_start) as f64;
        }
    }
    let mut out = Vec::new();
    let end = p.exact_start + p.ticks;
    // first pass: from the take's start (the pre-roll before the loop left out)
    {
        let mut from = p.exact_start;
        let mut song_from = p.exact_start;
        if song_from < loop_start as f64 {
            from += loop_start as f64 - song_from;
            song_from = loop_start as f64;
        }
        let to = end.min(if wraps.is_empty() { end } else { first_tick + wraps[0] });
        if to > from {
            if let Some(part) = make_part(p, from, to, song_from) {
                out.push(part);
            }
        }
    }
    for k in 0..wraps.len() {
        let from = first_tick + wraps[k];
        let to = end.min(if k + 1 < wraps.len() { first_tick + wraps[k + 1] } else { end });
        if to > from {
            if let Some(part) = make_part(p, from, to, loop_start as f64) {
                out.push(part);
            }
        }
    }
    if out.len() > 1 && minimum > 0 {
        out.retain(|x| x.length >= minimum);
    }
    out
}

// --- latency ping -------------------------------------------------------------------------------------------------

// a short raised-cosine pulse: its peak (index 2) is the click's time
const CLICK_SHAPE: [f32; 5] = [0.25, 0.75, 1.0, 0.75, 0.25];
const CLICK_PEAK: i64 = 2;

/// Writes a click every `period` samples on the outputs and finds it again on one input.
pub struct LatencyPing {
    running: std::sync::atomic::AtomicBool,
    clicks: i32,
    period: i32,
    level: f32,
    position: i64,
    sent: i32,
    last_click: i64, // output sample of the click being listened for
    best: f32,
    best_at: i64,
    delays: [i32; Self::MAX_CLICKS],
    peaks: [f32; Self::MAX_CLICKS],
    found: i32,
    noise_sum: f64,
    noise_count: i64,
}

impl Default for LatencyPing {
    fn default() -> Self {
        Self {
            running: std::sync::atomic::AtomicBool::new(false),
            clicks: 8,
            period: 12000,
            level: 0.5,
            position: 0,
            sent: 0,
            last_click: -1,
            best: 0.0,
            best_at: -1,
            delays: [0; Self::MAX_CLICKS],
            peaks: [0.0; Self::MAX_CLICKS],
            found: 0,
            noise_sum: 0.0,
            noise_count: 0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PingResult {
    pub ok: bool,
    pub samples: i32, // median round trip
    pub spread: i32,  // max - min of the clicks found
    pub found: i32,
    pub sent: i32,
    pub peak: f32,  // level the clicks came back at (0..1)
    pub noise: f32, // input level between clicks
    pub problem: String,
}

impl LatencyPing {
    pub const MAX_CLICKS: usize = 32;

    /// `clicks` clicks, one every `period` samples (the first after one period), at `level`.
    pub fn start(&mut self, clicks: i32, period: i32, level: f32) {
        use std::sync::atomic::Ordering;
        self.running.store(false, Ordering::Relaxed);
        self.clicks = clicks.clamp(1, Self::MAX_CLICKS as i32);
        self.period = period.max(256);
        self.level = level.clamp(0.01, 1.0);
        self.position = 0;
        self.sent = 0;
        self.last_click = -1;
        self.best = 0.0;
        self.best_at = -1;
        self.found = 0;
        self.noise_sum = 0.0;
        self.noise_count = 0;
        self.running.store(true, Ordering::Release);
    }

    pub fn cancel(&mut self) {
        self.running.store(false, std::sync::atomic::Ordering::Release);
    }

    pub fn is_running(&self) -> bool {
        self.running.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Audio thread: `input` = the input listened to, the click is added on `outs`.
    pub fn process(&mut self, input: Option<&[f32]>, outs: &mut [&mut [f32]], n: usize) {
        use std::sync::atomic::Ordering;
        if !self.running.load(Ordering::Acquire) {
            return;
        }
        for i in 0..n {
            let at = self.position + i as i64;
            let x = input.map_or(0.0, |d| d.get(i).copied().unwrap_or(0.0).abs());
            // the first period: the input's noise floor
            if at < self.period as i64 {
                self.noise_sum += (x * x) as f64;
                self.noise_count += 1;
            }
            // listening for the last click: its loudest sample
            if self.last_click >= 0 && x > self.best {
                self.best = x;
                self.best_at = at;
            }
            if at > 0 && at % self.period as i64 == 0 {
                // the window of the previous click closes
                if self.last_click >= 0 {
                    let noise =
                        if self.noise_count > 0 { (self.noise_sum / self.noise_count as f64).sqrt() as f32 } else { 0.0 };
                    if self.best > (0.002f32).max(8.0 * noise) && self.found < Self::MAX_CLICKS as i32 {
                        self.delays[self.found as usize] = (self.best_at - (self.last_click + CLICK_PEAK)) as i32;
                        self.peaks[self.found as usize] = self.best;
                        self.found += 1;
                    }
                    self.last_click = -1;
                    self.best = 0.0;
                    self.best_at = -1;
                }
                if self.sent < self.clicks {
                    self.last_click = at;
                    self.sent += 1;
                } else {
                    self.running.store(false, Ordering::Release);
                    self.position = at;
                    return;
                }
            }
            // the click itself (it may continue into the next block)
            if self.last_click >= 0 && at - self.last_click < CLICK_SHAPE.len() as i64 {
                let v = self.level * CLICK_SHAPE[(at - self.last_click) as usize];
                for o in outs.iter_mut() {
                    if let Some(s) = o.get_mut(i) {
                        *s += v;
                    }
                }
            }
        }
        self.position += n as i64;
    }

    /// After `is_running()` turned false.
    pub fn result(&self) -> PingResult {
        let mut r = PingResult {
            sent: self.sent,
            found: self.found,
            noise: if self.noise_count > 0 { (self.noise_sum / self.noise_count as f64).sqrt() as f32 } else { 0.0 },
            ..Default::default()
        };
        if self.found == 0 {
            r.problem = "no signal".into();
            return r;
        }
        let mut d: Vec<i32> = self.delays[..self.found as usize].to_vec();
        d.sort();
        r.samples = d[d.len() / 2];
        r.spread = d[d.len() - 1] - d[0];
        let mut pk: Vec<f32> = self.peaks[..self.found as usize].to_vec();
        pk.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        r.peak = pk[pk.len() / 2];
        if self.found < 3.max(self.sent * 3 / 4) {
            r.problem = "clicks missing".into();
        } else if r.spread > 4 {
            r.problem = "unstable".into();
        } else if r.samples < 0 {
            r.problem = "no signal".into();
        }
        r.ok = r.problem.is_empty();
        r
    }
}

// --- WAV file -----------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SampleFormat {
    #[default]
    Pcm24,
    Float32,
    Pcm16,
}

pub fn bytes_per_sample(f: SampleFormat) -> usize {
    match f {
        SampleFormat::Pcm16 => 2,
        SampleFormat::Pcm24 => 3,
        SampleFormat::Float32 => 4,
    }
}

const HEADER_SIZE: u64 = 44;

fn put16(p: &mut [u8], v: u32) {
    p[0] = v as u8;
    p[1] = (v >> 8) as u8;
}
fn put32(p: &mut [u8], v: u32) {
    for i in 0..4 {
        p[i] = (v >> (8 * i)) as u8;
    }
}
fn get32(p: &[u8]) -> u32 {
    p[0] as u32 | (p[1] as u32) << 8 | (p[2] as u32) << 16 | (p[3] as u32) << 24
}
fn get16(p: &[u8]) -> u16 {
    p[0] as u16 | (p[1] as u16) << 8
}

/// A WAV writer for takes: the header is valid from the start and rewritten with the current length every
/// `sync_seconds` (and the file made durable every `durable_seconds`), so a crash loses at most that much.
pub struct WavTakeWriter {
    file: Option<File>,
    num_channels: i32,
    format: SampleFormat,
    rate: f64,
    written: i64,
    since_sync: i64,
    sync_frames: i64,
    since_durable: i64,
    durable_frames: i64,
    buffer: Vec<u8>,
    problem: String,
}

impl Default for WavTakeWriter {
    fn default() -> Self {
        Self {
            file: None,
            num_channels: 0,
            format: SampleFormat::Pcm24,
            rate: 48000.0,
            written: 0,
            since_sync: 0,
            sync_frames: 48000,
            since_durable: 0,
            durable_frames: 5 * 48000,
            buffer: Vec::new(),
            problem: String::new(),
        }
    }
}

impl Drop for WavTakeWriter {
    fn drop(&mut self) {
        self.close();
    }
}

impl WavTakeWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open(
        &mut self,
        path: &str,
        sample_rate: f64,
        channels: i32,
        format: SampleFormat,
        sync_seconds: f64,
        durable_seconds: f64,
        durable_phase: f64,
    ) -> bool {
        self.close();
        self.num_channels = channels.clamp(1, 2);
        self.format = format;
        self.rate = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
        self.written = 0;
        self.since_sync = 0;
        self.sync_frames = 1024.max((sync_seconds * self.rate) as i64);
        self.durable_frames = self.sync_frames.max((durable_seconds * self.rate) as i64);
        self.since_durable = (durable_phase.clamp(0.0, 1.0) * (self.durable_frames - 1) as f64) as i64;
        match File::create(path) {
            Ok(f) => self.file = Some(f),
            Err(_) => {
                self.problem = "could not create the file".into();
                return false;
            }
        }
        if !self.write_header() {
            self.problem = "could not write the file".into();
            self.file = None;
            return false;
        }
        true
    }

    fn bytes(&self) -> u64 {
        bytes_per_sample(self.format) as u64
    }

    pub fn change_format(&mut self, new_format: SampleFormat) -> bool {
        if self.file.is_none() {
            return false;
        }
        if new_format == self.format {
            return true;
        }
        if self.written != 0 {
            return false;
        }
        self.format = new_format;
        self.write_header()
    }

    fn write_header(&mut self) -> bool {
        let bytes = self.bytes();
        let data = self.written as u64 * (bytes * self.num_channels as u64);
        let data32 = data.min(0xFFFF_FFFF - HEADER_SIZE) as u32;
        let mut h = [0u8; HEADER_SIZE as usize];
        h[0..4].copy_from_slice(b"RIFF");
        put32(&mut h[4..], data32 + HEADER_SIZE as u32 - 8);
        h[8..16].copy_from_slice(b"WAVEfmt ");
        put32(&mut h[16..], 16);
        put16(&mut h[20..], if self.format == SampleFormat::Float32 { 3 } else { 1 });
        put16(&mut h[22..], self.num_channels as u32);
        put32(&mut h[24..], self.rate.round() as u32);
        put32(&mut h[28..], self.rate.round() as u32 * (bytes * self.num_channels as u64) as u32);
        put16(&mut h[32..], (bytes * self.num_channels as u64) as u32);
        put16(&mut h[34..], (bytes * 8) as u32);
        h[36..40].copy_from_slice(b"data");
        put32(&mut h[40..], data32);
        let Some(f) = self.file.as_mut() else { return false };
        let ok = f.seek(SeekFrom::Start(0)).is_ok() && f.write_all(&h).is_ok();
        let _ = f.seek(SeekFrom::Start(HEADER_SIZE + data));
        ok
    }

    /// Writes `n` frames (planar).
    pub fn write(&mut self, data: &[&[f32]], n: usize) -> bool {
        if self.file.is_none() {
            return false;
        }
        if n == 0 {
            return true;
        }
        let bytes = bytes_per_sample(self.format);
        self.buffer.clear();
        self.buffer.reserve(n * bytes * self.num_channels as usize);
        for i in 0..n {
            for c in 0..self.num_channels as usize {
                let mut x = data.get(c).and_then(|d| d.get(i)).copied().unwrap_or(0.0);
                match self.format {
                    SampleFormat::Float32 => self.buffer.extend_from_slice(&x.to_le_bytes()),
                    SampleFormat::Pcm16 => {
                        if x.is_nan() {
                            x = 0.0;
                        }
                        let v = ((x.clamp(-1.0, 1.0) as f64) * 32767.0).round() as i32;
                        self.buffer.extend_from_slice(&(v as i16).to_le_bytes());
                    }
                    SampleFormat::Pcm24 => {
                        if x.is_nan() {
                            x = 0.0;
                        }
                        let v = ((x.clamp(-1.0, 1.0) as f64) * 8388607.0).round() as i32;
                        self.buffer.extend_from_slice(&v.to_le_bytes()[..3]);
                    }
                }
            }
        }
        {
            let Some(f) = self.file.as_mut() else { return false };
            if f.write_all(&self.buffer).is_err() {
                self.problem = "the disk is full or the file could not be written".into();
                return false;
            }
        }
        self.written += n as i64;
        self.since_sync += n as i64;
        self.since_durable += n as i64;
        if self.since_durable >= self.durable_frames {
            self.since_durable = 0;
            self.since_sync = 0;
            if !self.write_header() {
                return false;
            }
            if let Some(f) = self.file.as_mut() {
                let _ = f.sync_all();
            }
        } else if self.since_sync >= self.sync_frames {
            self.since_sync = 0;
            if !self.write_header() {
                return false;
            }
            if let Some(f) = self.file.as_mut() {
                let _ = f.flush();
            }
        }
        true
    }

    /// Final header; the file is complete.
    pub fn close(&mut self) -> bool {
        if self.file.is_none() {
            return true;
        }
        let ok = self.write_header();
        if let Some(f) = self.file.as_mut() {
            let _ = f.sync_all();
        }
        self.file = None;
        ok
    }

    /// Closes the file as a crash would leave it (no final header).
    pub fn abandon(&mut self) {
        self.file = None;
    }

    pub fn is_open(&self) -> bool {
        self.file.is_some()
    }
    pub fn frames(&self) -> i64 {
        self.written
    }
    pub fn error(&self) -> &str {
        &self.problem
    }
    pub fn sample_format(&self) -> SampleFormat {
        self.format
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct WavLayout {
    format: u16,
    channels: i32,
    bits: i32,
    rate: f64,
    data_at: i64,
    data_size: u32,
    riff_size: u32,
    data_size_at: i64,
}

fn parse_layout(f: &mut File) -> Option<WavLayout> {
    let mut w = WavLayout { data_at: -1, data_size_at: -1, ..Default::default() };
    let mut h = [0u8; 12];
    f.seek(SeekFrom::Start(0)).ok()?;
    f.read_exact(&mut h).ok()?;
    if &h[0..4] != b"RIFF" || &h[8..12] != b"WAVE" {
        return None;
    }
    w.riff_size = get32(&h[4..]);
    let mut at = 12i64;
    for _ in 0..64 {
        let mut c = [0u8; 8];
        f.seek(SeekFrom::Start(at as u64)).ok()?;
        f.read_exact(&mut c).ok()?;
        let size = get32(&c[4..]);
        if &c[0..4] == b"fmt " {
            if size < 16 {
                return None;
            }
            let mut fmt = [0u8; 16];
            f.read_exact(&mut fmt).ok()?;
            w.format = get16(&fmt);
            w.channels = get16(&fmt[2..]) as i32;
            w.rate = get32(&fmt[4..]) as f64;
            w.bits = get16(&fmt[14..]) as i32;
            if w.format == 0xFFFE && size >= 40 {
                // extensible: the sub-format's first two bytes
                let mut ext = [0u8; 24];
                if f.read_exact(&mut ext).is_ok() {
                    w.format = get16(&ext[8..]);
                }
            }
        } else if &c[0..4] == b"data" {
            w.data_size_at = at + 4;
            w.data_at = at + 8;
            w.data_size = size;
            return if w.channels > 0 && w.bits > 0 { Some(w) } else { None };
        }
        at += 8 + size as i64 + (size as i64 & 1);
    }
    None
}

fn file_size(f: &mut File) -> i64 {
    f.seek(SeekFrom::End(0)).unwrap_or(0) as i64
}

/// A WAV whose header lengths don't match the file (left by a crash): sets them from the file's size.
pub fn repair_wav(path: &str, frames: Option<&mut i64>, mut changed: Option<&mut bool>) -> bool {
    if let Some(c) = changed.as_deref_mut() {
        *c = false;
    }
    let Ok(mut f) = File::options().read(true).write(true).open(path) else { return false };
    let Some(w) = parse_layout(&mut f) else { return false };
    let size = file_size(&mut f);
    let align = w.channels as i64 * (w.bits / 8) as i64;
    let mut data = 0.max(size - w.data_at);
    data = data.min(0xFFFF_FFFF - w.data_at);
    if align > 0 {
        data -= data % align;
    }
    let mut ok = true;
    if w.data_size as i64 != data || w.riff_size as i64 != data + w.data_at - 8 {
        let mut b = [0u8; 4];
        put32(&mut b, data as u32);
        ok = f.seek(SeekFrom::Start(w.data_size_at as u64)).is_ok() && f.write_all(&b).is_ok();
        put32(&mut b, (data + w.data_at - 8) as u32);
        ok = f.seek(SeekFrom::Start(4)).is_ok() && f.write_all(&b).is_ok() && ok;
        if let Some(c) = changed.as_deref_mut() {
            *c = true;
        }
    }
    if let Some(fr) = frames {
        *fr = if align > 0 { data / align } else { 0 };
    }
    ok && f.sync_all().is_ok()
}

/// Reads a WAV written by WavTakeWriter (pcm16 / pcm24 / float32). Planar.
pub fn read_wav(path: &str, channels: &mut Vec<Vec<f32>>, sample_rate: Option<&mut f64>) -> bool {
    let Ok(mut f) = File::open(path) else { return false };
    let Some(w) = parse_layout(&mut f) else { return false };
    if !(w.format == 1 || w.format == 3) || !(w.bits == 16 || w.bits == 24 || w.bits == 32) {
        return false;
    }
    let bytes = (w.bits / 8) as usize;
    let frames = w.data_size as i64 / (bytes as i64 * w.channels as i64);
    let mut raw = vec![0u8; (frames * bytes as i64 * w.channels as i64) as usize];
    if f.seek(SeekFrom::Start(w.data_at as u64)).is_err() || f.read_exact(&mut raw).is_err() {
        return false;
    }
    *channels = vec![vec![0.0; frames as usize]; w.channels as usize];
    let mut p = 0usize;
    for i in 0..frames as usize {
        for c in 0..w.channels as usize {
            let x = if w.format == 3 && bytes == 4 {
                f32::from_le_bytes([raw[p], raw[p + 1], raw[p + 2], raw[p + 3]])
            } else if bytes == 3 {
                let mut v = raw[p] as i32 | (raw[p + 1] as i32) << 8 | (raw[p + 2] as i32) << 16;
                if v & 0x800000 != 0 {
                    v -= 0x1000000;
                }
                v as f32 / 8388607.0
            } else if bytes == 2 {
                i16::from_le_bytes([raw[p], raw[p + 1]]) as f32 / 32767.0
            } else {
                i32::from_le_bytes([raw[p], raw[p + 1], raw[p + 2], raw[p + 3]]) as f64 as f32 / 2147483647.0
            };
            channels[c][i] = x;
            p += bytes;
        }
    }
    if let Some(r) = sample_rate {
        *r = w.rate;
    }
    true
}

// --- journal, names -----------------------------------------------------------------------------------------------

/// What a take in progress needs to be placed again after a crash.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Journal {
    pub wav: String,
    pub first_tick: f64,
    pub ticks_per_sample: f64,
    pub sample_rate: f64,
    pub latency: i32,
    pub insert: i32, // mixer insert it plays through (Master = 0; -1 = a new one)
    pub playlist_track: i32,
    pub project: String, // project file (empty: unsaved)
}

pub fn journal_text(j: &Journal) -> String {
    format!(
        "lynxrec=1\nwav={}\nfirstTick={}\nticksPerSample={}\nsampleRate={}\nlatency={}\ninsert={}\nplaysThrough={}\nplaylistTrack={}\nproject={}\n",
        j.wav,
        j.first_tick,
        j.ticks_per_sample,
        j.sample_rate,
        j.latency,
        0.max(j.insert),
        j.insert,
        j.playlist_track,
        j.project
    )
}

pub fn parse_journal(text: &str, j: &mut Journal) -> bool {
    let mut any = false;
    let mut through = false;
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some(eq) = line.find('=') else { continue };
        let (key, v) = (&line[..eq], &line[eq + 1..]);
        let num = |v: &str| v.parse::<f64>();
        let int = |v: &str| v.parse::<i32>();
        let ok = match key {
            "lynxrec" => {
                any = true;
                true
            }
            "wav" => {
                j.wav = v.to_string();
                true
            }
            "firstTick" => num(v).map(|x| j.first_tick = x).is_ok(),
            "ticksPerSample" => num(v).map(|x| j.ticks_per_sample = x).is_ok(),
            "sampleRate" => num(v).map(|x| j.sample_rate = x).is_ok(),
            "latency" => int(v).map(|x| j.latency = x).is_ok(),
            "insert" if !through => int(v).map(|x| j.insert = if x > 0 { x } else { -1 }).is_ok(),
            "playsThrough" => int(v)
                .map(|x| {
                    j.insert = x;
                    through = true;
                })
                .is_ok(),
            "playlistTrack" => int(v).map(|x| j.playlist_track = x).is_ok(),
            "project" => {
                j.project = v.to_string();
                true
            }
            _ => true,
        };
        if !ok {
            return false;
        }
    }
    any && !j.wav.is_empty() && j.ticks_per_sample > 0.0
}

/// File names: "<Track>_Take<N>" ("Audio" when the insert has no name).
pub fn take_name(track_name: &str, take: i32) -> String {
    let mut name: String = track_name
        .chars()
        .map(|ch| if (ch as u32) < 32 || "<>:\"/\\|?*".contains(ch) { '_' } else { ch })
        .collect();
    name = name.trim_end_matches([' ', '.']).trim_start_matches(' ').to_string();
    if name.is_empty() {
        name = "Audio".into();
    }
    format!("{name}_Take{}", 1.max(take))
}

/// Minutes of recording `bytes_free` holds for `channels` channels at `sample_rate`.
pub fn minutes_left(bytes_free: i64, sample_rate: f64, channels: i32, format: SampleFormat) -> f64 {
    let per_second = sample_rate * 1.max(channels) as f64 * bytes_per_sample(format) as f64;
    if per_second > 0.0 { 0.max(bytes_free) as f64 / per_second / 60.0 } else { 0.0 }
}

// --- take stream --------------------------------------------------------------------------------------------------

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, Default)]
struct Gap {
    at: u64,
    frames: i64,
}

const MAX_GAPS: u64 = 256;

/// One take's samples between the audio thread (push) and the writer thread (pull), planar, 1 or 2 channels.
/// When the writer falls behind and the ring is full, the frames that don't fit are counted as a gap at that place:
/// `pull` hands out that many zeros there, so the file keeps its length and every later sample its time.
pub struct TakeStream {
    num_channels: i32,
    capacity: u64,
    mask: u64,
    ring: UnsafeCell<Vec<f32>>, // [channel][capacity]
    write_index: AtomicU64,
    read_index: AtomicU64,
    gaps: UnsafeCell<[Gap; MAX_GAPS as usize]>,
    gap_write: AtomicU64,
    gap_read: AtomicU64,
    pending_gap: AtomicI64,    // audio thread: frames lost not yet queued
    zeros_left: AtomicI64,    // writer thread: zeros still to hand out for the current gap
    finished_pending: AtomicI64, // lost at the end (finish())
    pushed: AtomicI64,
    lost: AtomicI64,
}

// SAFETY: single producer / single consumer, as the C++: the audio thread touches the write end and the gaps'
// write side, the writer thread the read end and the gaps' read side, and the release/acquire index pairs order
// the accesses between them.
unsafe impl Sync for TakeStream {}

impl TakeStream {
    pub fn new(channels: i32, capacity_frames: usize) -> Self {
        let num_channels = channels.clamp(1, 2);
        let mut c = 1u64;
        while c < 1024.max(capacity_frames) as u64 {
            c <<= 1;
        }
        Self {
            num_channels,
            capacity: c,
            mask: c - 1,
            ring: UnsafeCell::new(vec![0.0; (c * num_channels as u64) as usize]),
            write_index: AtomicU64::new(0),
            read_index: AtomicU64::new(0),
            gaps: UnsafeCell::new([Gap::default(); MAX_GAPS as usize]),
            gap_write: AtomicU64::new(0),
            gap_read: AtomicU64::new(0),
            pending_gap: AtomicI64::new(0),
            zeros_left: AtomicI64::new(0),
            finished_pending: AtomicI64::new(0),
            pushed: AtomicI64::new(0),
            lost: AtomicI64::new(0),
        }
    }

    pub fn channels(&self) -> i32 {
        self.num_channels
    }

    /// Audio thread: `data[c]` for c < channels() (a missing channel is silence). Never blocks or allocates.
    pub fn push(&self, data: &[&[f32]], n: usize) {
        if n == 0 {
            return;
        }
        let w = self.write_index.load(Ordering::Relaxed);
        let r = self.read_index.load(Ordering::Acquire);
        let mut space = self.capacity as i64 - (w - r) as i64;

        // frames lost earlier go in as a gap right here, before anything newer
        let pending = self.pending_gap.load(Ordering::Relaxed);
        if pending > 0 {
            let gw = self.gap_write.load(Ordering::Relaxed);
            if gw - self.gap_read.load(Ordering::Acquire) < MAX_GAPS && space > 0 {
                // SAFETY: the audio thread is the only writer of the gap slots.
                unsafe { (*self.gaps.get())[(gw % MAX_GAPS) as usize] = Gap { at: w, frames: pending } };
                self.gap_write.store(gw + 1, Ordering::Release);
                self.pending_gap.store(0, Ordering::Relaxed);
            } else {
                space = 0; // keep the order: these frames are lost too
            }
        }

        let count = (n as i64).min(space.max(0)) as usize;
        let at = (w & self.mask) as usize;
        let first = count.min(self.capacity as usize - at);
        // SAFETY: the audio thread is the only writer of the ring's [r, w) region.
        let ring = unsafe { &mut *self.ring.get() };
        for c in 0..self.num_channels as usize {
            let base = c * self.capacity as usize;
            let src = data.get(c).copied().unwrap_or(&[]);
            for i in 0..first {
                ring[base + at + i] = src.get(i).copied().unwrap_or(0.0);
            }
            for i in 0..count - first {
                ring[base + i] = src.get(first + i).copied().unwrap_or(0.0);
            }
        }
        self.write_index.store(w + count as u64, Ordering::Release);
        if count < n {
            self.pending_gap.fetch_add((n - count) as i64, Ordering::Relaxed);
            self.lost.fetch_add((n - count) as i64, Ordering::Relaxed);
        }
        self.pushed.fetch_add(n as i64, Ordering::Release);
    }

    /// Audio thread: n frames of silence (an input channel that is not there this block).
    pub fn push_silence(&self, n: usize) {
        self.push(&[], n);
    }

    /// After the audio thread let go of this take: the frames it lost at the very end are handed out too.
    pub fn finish(&self) {
        let pending = self.pending_gap.swap(0, Ordering::Relaxed);
        self.finished_pending.store(pending, Ordering::Release);
    }

    /// Writer thread: up to `max_frames` frames into `out` (planar). Returns the frames written.
    pub fn pull(&self, out: &mut [&mut [f32]], max_frames: usize) -> usize {
        let mut done = 0usize;
        while done < max_frames {
            let zeros = self.zeros_left.load(Ordering::Relaxed);
            if zeros > 0 {
                let k = (zeros.min((max_frames - done) as i64)) as usize;
                for o in out.iter_mut() {
                    for s in o.iter_mut().skip(done).take(k) {
                        *s = 0.0;
                    }
                }
                self.zeros_left.fetch_sub(k as i64, Ordering::Relaxed);
                done += k;
                continue;
            }

            let r = self.read_index.load(Ordering::Relaxed);
            let w = self.write_index.load(Ordering::Acquire);
            let mut limit = w;
            let gr = self.gap_read.load(Ordering::Relaxed);
            if gr != self.gap_write.load(Ordering::Acquire) {
                // SAFETY: the writer thread is the only reader of the gap slots.
                let g = unsafe { (*self.gaps.get())[(gr % MAX_GAPS) as usize] };
                if g.at == r {
                    self.zeros_left.store(g.frames, Ordering::Relaxed);
                    self.gap_read.store(gr + 1, Ordering::Release);
                    continue;
                }
                limit = limit.min(g.at);
            }

            let available = ((limit - r).min((max_frames - done) as u64)) as usize;
            if available == 0 {
                // the audio thread let go of this take: what it lost at the very end
                if r == w && gr == self.gap_write.load(Ordering::Acquire) {
                    let rest = self.finished_pending.swap(0, Ordering::AcqRel);
                    if rest > 0 {
                        self.zeros_left.store(rest, Ordering::Relaxed);
                        continue;
                    }
                }
                break;
            }
            let at = (r & self.mask) as usize;
            let first = available.min(self.capacity as usize - at);
            // SAFETY: the writer thread is the only reader of the ring's [r, w) region.
            let ring = unsafe { &*self.ring.get() };
            for c in 0..self.num_channels as usize {
                let base = c * self.capacity as usize;
                if let Some(o) = out.get_mut(c) {
                    for i in 0..first {
                        if let Some(s) = o.get_mut(done + i) {
                            *s = ring[base + at + i];
                        }
                    }
                    for i in 0..available - first {
                        if let Some(s) = o.get_mut(done + first + i) {
                            *s = ring[base + i];
                        }
                    }
                }
            }
            self.read_index.store(r + available as u64, Ordering::Release);
            done += available;
        }
        done
    }

    pub fn pushed_frames(&self) -> i64 {
        self.pushed.load(Ordering::Acquire)
    }
    pub fn lost_frames(&self) -> i64 {
        self.lost.load(Ordering::Acquire)
    }
    pub fn empty(&self) -> bool {
        self.write_index.load(Ordering::Acquire) == self.read_index.load(Ordering::Relaxed)
            && self.zeros_left.load(Ordering::Relaxed) == 0
            && self.gap_read.load(Ordering::Relaxed) == self.gap_write.load(Ordering::Acquire)
            && self.finished_pending.load(Ordering::Acquire) == 0
    }
}

// --- the Song-facing half -------------------------------------------------------------------------------------------

use crate::comping as comp;
use lynx_core::song::fade_defaults::{self, Defaults};
use lynx_core::song::mixer::{slot_send_target, RecordSource};
use lynx_core::song::{fruity_sends_of, links::PlaylistTrackMode, ChannelDef, Clip, ClipKind, InstrumentKind, PlaylistTrack, Song};

/// FL's AudioTrack.fst declick for recorded clips (`Song.h`).
pub const AUDIO_CLIP_DECLICK_MODE: i32 = 1;
/// Output pairs a slot may send to (`Song.h`'s `maxSlotSends`).
pub const MAX_SLOT_SENDS: i32 = 8;

/// `PdcPlan` (core/Pdc.h): a documented boundary until Pdc is in lynx-core - only the per-track input alignment
/// this module reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdcPlan {
    pub in_align: Vec<i32>,
}

/// The samples a take tapped inside insert `track` is placed back by.
pub fn tap_latency(plan: &PdcPlan, track: i32, compensation: bool) -> i32 {
    if !compensation || track < 0 || track as usize >= plan.in_align.len() {
        return 0;
    }
    0.max(plan.in_align[track as usize])
}

// autolink::pairedTakeTrack (PlaylistOps.cpp): the insert's own Playlist track when the link switch is on and the
// track is unassigned, ungrouped and empty.
fn paired_take_track(song: &Song, insert: i32) -> i32 {
    let track = insert - 1;
    if !song.link_tracks_to_mixer || insert <= 0 || insert as usize >= song.mixer.size() || track >= crate::performance::MAX_TRACKS as i32 {
        return -1;
    }
    if track < song.playlist_tracks.len() as i32 {
        let t = &song.playlist_tracks[track as usize];
        if t.mode != PlaylistTrackMode::Unassigned || t.grouped {
            return -1;
        }
    }
    let mut used = song.playlist.iter().any(|c| c.track == track);
    for a in &song.arrangements {
        used = used || a.clips.iter().any(|c| c.track == track);
    }
    if let Some(grid) = &song.clip_grid {
        used = used || grid.clips.iter().any(|c| c.track == track);
    }
    for t in &song.playlist_tracks {
        for v in &t.versions {
            used = used || v.clips.iter().any(|c| c.track == track);
        }
    }
    if used { -1 } else { track }
}

/// The mixer insert that plays the clip of a take recorded on `recorded_on` at the "Record" position `point`.
pub fn playback_insert(song: &Song, recorded_on: i32, point: RecordSource) -> i32 {
    let inserts = song.mixer.size() as i32;
    if recorded_on == 0 && inserts > 0 {
        return 0;
    }
    if recorded_on <= 0 || recorded_on >= inserts {
        return -1;
    }
    if point == RecordSource::ExternalInput {
        return recorded_on;
    }
    // a Playlist audio track linked to the insert
    if song.playlist_tracks.iter().any(|pt| pt.mode == PlaylistTrackMode::Audio && pt.mixer_track == recorded_on) {
        return recorded_on;
    }
    // LYNX's "Link Playlist tracks to mixer tracks": the insert's own track takes the take
    if paired_take_track(song, recorded_on) >= 0 {
        return recorded_on;
    }
    let mt = &song.mixer[recorded_on as usize];
    if mt.to_master {
        return 0;
    }
    let mut lowest = -1;
    for send in &mt.sends {
        let target = send.target;
        if target > 0 && target < inserts && target != recorded_on && (lowest < 0 || target < lowest) {
            lowest = target;
        }
    }
    if lowest > 0 { lowest } else { 0 }
}

/// Whether insert `track`, armed, would record nothing.
pub fn armed_records_nothing(song: &Song, track: i32) -> bool {
    let inserts = song.mixer.size() as i32;
    if track < 0 || track >= inserts {
        return false;
    }
    let mt = &song.mixer[track as usize];
    if mt.input_channel >= 0 {
        return false;
    }
    if mt.record_source == RecordSource::ExternalInput {
        return true;
    }
    if track == 0 {
        // (the Master: whatever plays reaches it)
        return false;
    }
    if song.channels.iter().any(|c| c.mixer_track == track) {
        return false;
    }
    for src in 1..inserts {
        if src == track {
            continue;
        }
        if song.routes(src, track) {
            return false;
        }
        for fx in song.mixer[src as usize].effects.iter() {
            for o in 0..MAX_SLOT_SENDS {
                if slot_send_target(fx, o) == track {
                    return false;
                }
            }
        }
        for tap in fruity_sends_of(song, src) {
            if tap.target == track {
                return false;
            }
        }
    }
    true
}

fn track_free_at(song: &Song, track: i32, start: i64, end: i64) -> bool {
    !song.playlist.iter().any(|c| c.track == track && c.start < end && c.end() > start)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TakeTrackChoice {
    track: i32,
    parent: i32,       // a sub-track of this linked audio track
    insert_new: bool,  // a new track goes in at `track`
}

fn choose_take_track(song: &Song, insert: i32, start: i64, end: i64) -> TakeTrackChoice {
    let count = song.playlist_tracks.len() as i32;
    if insert > 0 {
        for t in 0..count {
            let pt = &song.playlist_tracks[t as usize];
            if pt.mode != PlaylistTrackMode::Audio || pt.mixer_track != insert {
                continue;
            }
            if track_free_at(song, t, start, end) {
                return TakeTrackChoice { track: t, parent: -1, insert_new: false };
            }
            let mut u = t + 1;
            while u < count && song.playlist_tracks[u as usize].grouped {
                if track_free_at(song, u, start, end) && song.playlist_tracks[u as usize].mode == PlaylistTrackMode::Unassigned {
                    return TakeTrackChoice { track: u, parent: t, insert_new: false };
                }
                u += 1;
            }
            // a new sub-track under the group (past the last track: nothing below has to move)
            return TakeTrackChoice { track: u, parent: t, insert_new: u < count };
        }
    }
    // LYNX's "Link Playlist tracks to mixer tracks"
    if insert > 0 {
        let paired = paired_take_track(song, insert);
        if paired >= 0 {
            return TakeTrackChoice { track: paired, parent: -1, insert_new: false };
        }
    }
    let mut t = 0;
    loop {
        if t < count
            && (song.playlist_tracks[t as usize].mode != PlaylistTrackMode::Unassigned || song.playlist_tracks[t as usize].grouped)
        {
            t += 1;
            continue;
        }
        if track_free_at(song, t, start, end) {
            return TakeTrackChoice { track: t, parent: -1, insert_new: false };
        }
        t += 1;
    }
}

/// The Playlist track a take recorded through mixer insert `insert` goes to.
pub fn take_track(song: &Song, insert: i32, start: i64, end: i64) -> i32 {
    choose_take_track(song, insert, start, end).track
}

/// Links a fresh Playlist track to the recording insert.
pub fn link_take_track(song: &mut Song, track: i32, insert: i32) {
    if track < 0 || insert <= 0 || insert as usize >= song.mixer.size() {
        return;
    }
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
    }
    let name = {
        let pt = &song.playlist_tracks[track as usize];
        if pt.mode != PlaylistTrackMode::Unassigned {
            return;
        }
        let mixer_name = song.mixer[insert as usize].name.clone();
        if mixer_name.is_empty() { format!("Insert {insert}") } else { mixer_name }
    };
    let pt = &mut song.playlist_tracks[track as usize];
    pt.mode = PlaylistTrackMode::Audio;
    pt.mixer_track = insert;
    if pt.name.is_empty() {
        pt.name = name;
    }
}

// noteedit::insertTrack (NoteEdit.cpp), the documented boundary until NoteEdit is in lynx-core.
fn insert_track(song: &mut Song, track: i32) {
    let track = track.max(0);
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.track >= track {
                c.track += 1;
            }
        }
    });
    let at = track as usize;
    if song.playlist_tracks.len() < at {
        song.playlist_tracks.resize(at, PlaylistTrack::default());
    }
    song.playlist_tracks.insert(at, PlaylistTrack::default());
}

// A loop pass lands on the first track from `from` on with no clip in the pass's range.
fn first_free_track(song: &Song, from: i32, start: i64, end: i64) -> i32 {
    let mut t = from;
    loop {
        if (t as usize) < song.playlist_tracks.len() {
            let pt = &song.playlist_tracks[t as usize];
            let g = comp::group_of(song, t);
            if pt.mode != PlaylistTrackMode::Unassigned || comp::is_comp(song, g.comp) {
                t += 1;
                continue;
            }
        }
        if !song.playlist.iter().any(|c| c.track == t && c.start < end && c.end() > start) {
            return t;
        }
        t += 1;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TakeFile {
    pub path: String,
    pub name: String,
    pub insert: i32,      // the insert the clip plays through (Master = 0; -1 = a new free insert)
    pub recorded_on: i32, // the insert that recorded it (-1 = `insert`)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TakeOptions {
    pub loop_record: bool,   // recorded with Loop record on over a loop region
    pub blend: bool,         // "Blend recorded notes"
    pub last_pass_plays: bool, // LYNX's own: the last pass on top, playing, the earlier ones muted below
}

/// Puts recorded takes on the Playlist: one audio channel per file and a clip per part.
pub fn place_take_clips(song: &mut Song, files: &[TakeFile], parts: &[Part], options: TakeOptions) {
    if parts.is_empty() {
        return;
    }
    // loop passes: parts that overlap each other in song time
    let mut lanes = false;
    'outer: for a in 0..parts.len() {
        for b in a + 1..parts.len() {
            if parts[a].start < parts[b].start + parts[b].length && parts[b].start < parts[a].start + parts[a].length {
                lanes = true;
                break 'outer;
            }
        }
    }

    for f in files {
        let insert = if f.insert >= 0 && (f.insert as usize) < song.mixer.size() {
            f.insert
        } else {
            song.claim_free_insert()
        };
        let channel = ChannelDef {
            name: f.name.clone(),
            instrument: InstrumentKind::AudioClip,
            mixer_track: insert,
            sample_path: f.path.clone(),
            ..Default::default()
        };
        let mut channel = channel;
        channel.sampler.declick_mode = AUDIO_CLIP_DECLICK_MODE; // FL's AudioTrack.fst
        song.channels.push(channel);
        let channel = song.channels.size() as i32 - 1;
        // the recording insert's audio track holds the take; the track is linked only to an insert the clip plays through
        let recorded = if f.recorded_on >= 0 { f.recorded_on } else { song.channels[channel as usize].mixer_track };
        let link_to = if recorded == song.channels[channel as usize].mixer_track { recorded } else { -1 };

        fn add(song: &mut Song, part: &Part, track: i32, muted: bool, channel: i32) {
            let mut clip = Clip {
                kind: ClipKind::Audio,
                channel,
                track,
                start: part.start,
                length: part.length,
                offset: part.offset,
                offset_fraction: part.offset_fraction,
                muted,
                ..Default::default()
            };
            fade_defaults::on_recorded(&mut clip, song.bpm, &Defaults::default()); // round 190tr (#349, off by default)
            song.playlist.push(clip);
        }

        // FL: every loop-recorded pass has its own track, even a lone one, and is muted when Blend is off
        let fl_passes = !options.last_pass_plays && (lanes || options.loop_record);
        let pass_muted = fl_passes && !options.blend;

        if !lanes && !fl_passes {
            // punch parts: one track for all of them (they don't overlap)
            let mut from = parts[0].start;
            let mut to = 0;
            for part in parts {
                from = from.min(part.start);
                to = to.max(part.start + part.length);
            }
            let choice = choose_take_track(song, recorded, from, to);
            let track = choice.track;
            if choice.parent >= 0 {
                // a sub-track of the insert's audio track: in its group, named after it
                if choice.insert_new {
                    insert_track(song, track);
                }
                if song.playlist_tracks.len() <= track as usize {
                    song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
                }
                let parent_name = song.playlist_tracks[choice.parent as usize].name.clone();
                let pt = &mut song.playlist_tracks[track as usize];
                pt.grouped = true;
                if pt.name.is_empty() {
                    pt.name = parent_name;
                }
            }
            for part in parts {
                add(song, part, track, false, channel);
            }
            if choice.parent < 0 {
                link_take_track(song, track, link_to);
            }
            continue;
        }

        if options.last_pass_plays {
            // the last pass on top, playing; the earlier ones below it, muted, newest first
            let mut top = -1;
            let mut previous = -1;
            let mut contiguous = true;
            for k in (0..parts.len()).rev() {
                let part = &parts[k];
                let track = if k + 1 == parts.len() {
                    take_track(song, recorded, part.start, part.start + part.length)
                } else {
                    take_track(song, -1, part.start, part.start + part.length)
                };
                add(song, part, track, k + 1 != parts.len(), channel);
                if top < 0 {
                    top = track;
                    link_take_track(song, track, link_to);
                } else {
                    contiguous = contiguous && track == previous + 1;
                }
                previous = track;
            }
            // fold the lanes under the take's track
            if contiguous && previous > top {
                if song.playlist_tracks.len() <= previous as usize {
                    song.playlist_tracks.resize(previous as usize + 1, PlaylistTrack::default());
                }
                song.playlist_tracks[top as usize].grouped = false;
                song.playlist_tracks[top as usize].collapsed = true;
                let count = parts.len() as i32;
                let top_name = song.playlist_tracks[top as usize].name.clone();
                for t in top + 1..=previous {
                    let pt = &mut song.playlist_tracks[t as usize];
                    pt.grouped = true;
                    if pt.name.is_empty() {
                        pt.name = format!("{top_name} (take {})", count - (t - top));
                    }
                }
            }
            continue;
        }

        // one track per pass, in order, each on the next track free in its own range
        let mut previous = -1;
        let mut first_name = String::new();
        for (k, part) in parts.iter().enumerate() {
            let track = first_free_track(song, previous + 1, part.start, part.start + part.length);
            if song.playlist_tracks.len() <= track as usize {
                song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
            }
            add(song, part, track, pass_muted, channel);
            let pt = &mut song.playlist_tracks[track as usize];
            pt.collapsed = false;
            if k == 0 {
                first_name = pt.name.clone();
            } else {
                pt.grouped = true;
                if pt.name.is_empty() {
                    pt.name = first_name.clone();
                }
            }
            previous = track;
        }
    }
}

/// The comp track of a take lane: the header of its group, when it is a comp track or has round 163's shape.
pub fn comp_track_of(song: &Song, track: i32) -> i32 {
    if track <= 0 || track as usize >= song.playlist_tracks.len() || !song.playlist_tracks[track as usize].grouped {
        return -1;
    }
    let g = comp::group_of(song, track);
    if !g.valid() {
        return -1;
    }
    if comp::is_comp(song, g.comp) {
        return g.comp;
    }
    // round 163's group: the header plays, what is under it is muted
    let mut header_plays = false;
    let mut lanes_muted = true;
    let mut lanes_have_audio = false;
    for c in song.playlist.iter() {
        if c.kind != ClipKind::Audio || c.track < g.comp || c.track > g.last {
            continue;
        }
        if c.track == g.comp {
            header_plays = header_plays || !c.muted;
        } else {
            lanes_have_audio = true;
            lanes_muted = lanes_muted && c.muted;
        }
    }
    if header_plays && lanes_have_audio && lanes_muted { g.comp } else { -1 }
}

/// Round 163's "Promote this take to the comp track": the swipe of that clip.
pub fn promote_take(song: &mut Song, clip_index: i32, comp_track: i32, from: i64, to: i64) -> bool {
    if clip_index < 0 || clip_index as usize >= song.playlist.size() || comp_track < 0 {
        return false;
    }
    if comp_track_of(song, song.playlist[clip_index as usize].track) != comp_track {
        return false;
    }
    comp::swipe_clip(song, clip_index, from, to)
}
