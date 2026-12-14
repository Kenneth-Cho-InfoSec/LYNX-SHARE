//! Port of `src/core/AudioEdit.h` / `AudioEdit.cpp` (plus the four `Envelope` methods that live in
//! `AudioEditTools.cpp`).
//!
//! Audio editor core: a `Document` is audio + markers/regions + a loop; every edit works on a frame range and keeps
//! the markers and the loop in place relative to the audio. History keeps whole states for undo/redo. Also: a
//! spectrogram, zero-crossing snap, onset detection (auto-slice), and WAV encoding/decoding with markers and the loop.
//!
//! Boundary: `timeStretch` / `pitchShift` in the C++ call `core/TimeStretch` (the signalsmith stretch engine).
//! That engine is not part of this crate; the port ships a real WSOLA overlap-add stretch instead, documented at
//! [`wsola`]. Everything else is a direct port.

use std::f64::consts::PI;
use std::sync::Arc;

use crate::fft::Fft;

pub const DECLICK_SECONDS: f64 = 0.004;

#[derive(Clone, PartialEq)]
pub struct Audio {
    /// 1 (mono) or 2 (stereo), all the same length.
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: f64,
}

impl Default for Audio {
    fn default() -> Self {
        Self::new()
    }
}

impl Audio {
    pub fn new() -> Self {
        Self {
            channels: Vec::new(),
            sample_rate: 44100.0,
        }
    }
    pub fn frames(&self) -> i64 {
        self.channels.first().map_or(0, |c| c.len() as i64)
    }
    pub fn num_channels(&self) -> usize {
        self.channels.len()
    }
    pub fn empty(&self) -> bool {
        self.frames() == 0
    }
    pub fn seconds(&self) -> f64 {
        if self.sample_rate > 0.0 {
            self.frames() as f64 / self.sample_rate
        } else {
            0.0
        }
    }
}

/// A marker (`end == start`) or a region (`end > start`), in frames.
#[derive(Clone, PartialEq)]
pub struct Marker {
    pub start: i64,
    pub end: i64,
    pub name: String,
    /// What Edison keeps with a region besides its name.
    pub info: String,
    pub time: f64,
    pub key_num: i32,
}

impl Default for Marker {
    fn default() -> Self {
        Self {
            start: 0,
            end: 0,
            name: String::new(),
            info: String::new(),
            time: 0.0,
            key_num: -1,
        }
    }
}

impl Marker {
    pub fn is_region(&self) -> bool {
        self.end > self.start
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct EnvPoint {
    pub x: f64,
    pub y: f64,
    pub tension: f32,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Envelope {
    pub points: Vec<EnvPoint>,
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

fn tension_curve(t: f64, tension: f32) -> f64 {
    let t = clamp01(t);
    let k = (tension as f64).clamp(-1.0, 1.0);
    if k.abs() < 1.0e-6 {
        return t;
    }
    let e = 1.0 + k.abs() * 4.0;
    if k > 0.0 {
        t.powf(e)
    } else {
        1.0 - (1.0 - t).powf(e)
    }
}

impl Envelope {
    pub fn empty(&self) -> bool {
        self.points.is_empty()
    }
    /// The value at x (the first / last point's value outside them; 0 when there are no points).
    pub fn at(&self, x: f64) -> f64 {
        if self.points.is_empty() {
            return 0.0;
        }
        if x <= self.points[0].x {
            return self.points[0].y;
        }
        if x >= self.points[self.points.len() - 1].x {
            return self.points[self.points.len() - 1].y;
        }
        let it = self.points.partition_point(|p| p.x <= x);
        let b = self.points[it];
        let a = self.points[it - 1];
        let span = b.x - a.x;
        let t = if span > 0.0 { (x - a.x) / span } else { 1.0 };
        a.y + (b.y - a.y) * tension_curve(t, b.tension)
    }
    pub fn sort(&mut self) {
        self.points.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
    }
    /// Index of the point inserted at (x, y).
    pub fn insert(&mut self, x: f64, y: f64, tension: f32) -> usize {
        let p = EnvPoint {
            x: clamp01(x),
            y: clamp01(y),
            tension,
        };
        let it = self.points.partition_point(|q| q.x <= p.x);
        self.points.insert(it, p);
        it
    }
    pub fn flat(y: f64) -> Self {
        Self {
            points: vec![
                EnvPoint { x: 0.0, y, tension: 0.0 },
                EnvPoint { x: 1.0, y, tension: 0.0 },
            ],
        }
    }
}

/// FL Edison's sample properties.
#[derive(Clone, PartialEq)]
pub struct SampleProps {
    pub name: String,
    pub comments: String,
    pub tempo: f64,
    pub tempo_sync: bool,
    pub middle_note: i32,
    pub low_note: i32,
    pub high_note: i32,
    pub fine_tune: f64,
    pub low_velocity: i32,
    pub high_velocity: i32,
    pub int16: bool,
}

impl Default for SampleProps {
    fn default() -> Self {
        Self {
            name: String::new(),
            comments: String::new(),
            tempo: 0.0,
            tempo_sync: false,
            middle_note: 60,
            low_note: 0,
            high_note: 127,
            fine_tune: 0.0,
            low_velocity: 0,
            high_velocity: 127,
            int16: false,
        }
    }
}

impl SampleProps {
    pub fn has_pitch_info(&self) -> bool {
        self.middle_note != 60
            || self.fine_tune != 0.0
            || self.low_note != 0
            || self.high_note != 127
            || self.low_velocity != 0
            || self.high_velocity != 127
    }
    pub fn has_tempo_info(&self) -> bool {
        self.tempo != 0.0 || self.tempo_sync
    }
}

#[derive(Clone)]
pub struct Document {
    pub audio: Audio,
    pub props: SampleProps,
    pub markers: Vec<Marker>,
    pub loop_start: i64,
    pub loop_end: i64,
    pub title: String,
    pub volume_envelope: Envelope,
    pub pan_envelope: Envelope,
    pub separation_envelope: Envelope,
    pub mix_envelope: Envelope,
    pub scratch_envelope: Envelope,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        Self {
            audio: Audio::new(),
            props: SampleProps::default(),
            markers: Vec::new(),
            loop_start: -1,
            loop_end: -1,
            title: String::new(),
            volume_envelope: Envelope::default(),
            pan_envelope: Envelope::default(),
            separation_envelope: Envelope::default(),
            mix_envelope: Envelope::default(),
            scratch_envelope: Envelope::default(),
        }
    }
    pub fn has_loop(&self) -> bool {
        self.loop_start >= 0 && self.loop_end > self.loop_start
    }
}

/// Frames [start, end).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Range {
    pub start: i64,
    pub end: i64,
}

impl Range {
    pub fn new(start: i64, end: i64) -> Self {
        Self { start, end }
    }
    pub fn length(&self) -> i64 {
        if self.end > self.start { self.end - self.start } else { 0 }
    }
    pub fn empty(&self) -> bool {
        self.end <= self.start
    }
}

fn clamp_frame(f: i64, frames: i64) -> i64 {
    f.clamp(0, frames)
}

/// How a position moves when [a, b) is replaced by `new_length` frames: inside it scales, after it shifts.
fn map_position(x: i64, a: i64, b: i64, new_length: i64) -> i64 {
    if x <= a {
        return x;
    }
    if x >= b {
        return x + new_length - (b - a);
    }
    if b == a {
        return x;
    }
    a + ((x - a) as f64 * new_length as f64 / (b - a) as f64).round() as i64
}

fn remap_markers(doc: &mut Document, a: i64, b: i64, new_length: i64, drop_inside: bool) {
    let mut kept: Vec<Marker> = Vec::with_capacity(doc.markers.len());
    for mut m in std::mem::take(&mut doc.markers) {
        if !m.is_region() {
            if drop_inside && m.start > a && m.start < b {
                continue;
            }
            m.start = map_position(m.start, a, b, new_length);
            m.end = m.start;
        } else {
            m.start = map_position(m.start, a, b, new_length);
            m.end = map_position(m.end, a, b, new_length);
            if m.end <= m.start {
                continue;
            }
        }
        kept.push(m);
    }
    doc.markers = kept;
    if doc.has_loop() {
        doc.loop_start = map_position(doc.loop_start, a, b, new_length);
        doc.loop_end = map_position(doc.loop_end, a, b, new_length);
        if doc.loop_end <= doc.loop_start {
            doc.loop_start = -1;
            doc.loop_end = -1;
        }
    }
}

/// Replaces [r.start, r.end) of every channel with `with` (already in the document's format).
fn replace_frames(doc: &mut Document, r: Range, with: &Audio, drop_markers_inside: bool) {
    for (c, ch) in doc.audio.channels.iter_mut().enumerate() {
        let src: &[f32] = if with.channels.is_empty() {
            &[]
        } else {
            &with.channels[c.min(with.channels.len() - 1)]
        };
        ch.splice(r.start as usize..r.end as usize, src.iter().copied());
    }
    remap_markers(doc, r.start, r.end, with.frames(), drop_markers_inside);
}

fn for_each_sample(doc: &mut Document, r: Range, mut f: impl FnMut(usize, i64, &mut f32)) {
    let r = or_all(doc, r);
    for (c, ch) in doc.audio.channels.iter_mut().enumerate() {
        for i in r.start..r.end {
            f(c, i - r.start, &mut ch[i as usize]);
        }
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1.0e-9 {
        return 1.0;
    }
    (PI * x).sin() / (PI * x)
}

/// Blackman window over [-1, 1].
fn blackman(t: f64) -> f64 {
    if t <= -1.0 || t >= 1.0 {
        return 0.0;
    }
    let u = (t + 1.0) * 0.5;
    0.42 - 0.5 * (2.0 * PI * u).cos() + 0.08 * (4.0 * PI * u).cos()
}

pub fn clamp(doc: &Document, mut r: Range) -> Range {
    let n = doc.audio.frames();
    r.start = clamp_frame(r.start, n);
    r.end = clamp_frame(r.end, n);
    if r.end < r.start {
        std::mem::swap(&mut r.start, &mut r.end);
    }
    r
}

pub fn or_all(doc: &Document, r: Range) -> Range {
    let r = clamp(doc, r);
    if r.empty() {
        Range::new(0, doc.audio.frames())
    } else {
        r
    }
}

pub fn silence(channels: i32, sample_rate: f64, frames: i64) -> Audio {
    Audio {
        channels: vec![vec![0.0; frames.max(0) as usize]; channels.max(1) as usize],
        sample_rate,
    }
}

/// `clip` in `channels` channels at `sample_rate` (mono<->stereo, resampling).
pub fn conform(clip: &Audio, channels: i32, sample_rate: f64) -> Audio {
    let mut out = Audio {
        channels: Vec::new(),
        sample_rate,
    };
    let channels = channels.max(1) as usize;
    if clip.channels.is_empty() {
        out.channels = vec![Vec::new(); channels];
        return out;
    }
    if clip.num_channels() == channels {
        out.channels = clip.channels.clone();
    } else if channels == 1 {
        let n = clip.channels[0].len();
        let mut mono = vec![0.0f32; n];
        for (i, m) in mono.iter_mut().enumerate() {
            let mut sum = 0.0f32;
            for ch in &clip.channels {
                sum += ch[i];
            }
            *m = sum / clip.num_channels() as f32;
        }
        out.channels = vec![mono];
    } else {
        for c in 0..channels {
            out.channels.push(clip.channels[c.min(clip.num_channels() - 1)].clone());
        }
    }
    if sample_rate > 0.0 && clip.sample_rate > 0.0 && (clip.sample_rate - sample_rate).abs() > 1.0e-6 {
        let frames = (clip.frames() as f64 * sample_rate / clip.sample_rate).round() as i64;
        for ch in &mut out.channels {
            *ch = resample_channel_stop(ch, frames, &|| false);
        }
    }
    out
}

pub fn copy(audio: &Audio, r: Range) -> Audio {
    let mut out = Audio {
        channels: Vec::new(),
        sample_rate: audio.sample_rate,
    };
    let n = audio.frames();
    let start = clamp_frame(r.start, n);
    let end = clamp_frame(r.end, n).max(start);
    for ch in &audio.channels {
        out.channels.push(ch[start as usize..end as usize].to_vec());
    }
    out
}

pub fn erase(doc: &mut Document, r: Range) {
    let r = clamp(doc, r);
    if r.empty() {
        return;
    }
    replace_frames(doc, r, &silence(doc.audio.num_channels() as i32, doc.audio.sample_rate, 0), true);
}

pub fn cut(doc: &mut Document, r: Range) -> Audio {
    let clip = copy(&doc.audio, clamp(doc, r));
    erase(doc, r);
    clip
}

pub fn insert(doc: &mut Document, at: i64, clip: &Audio) {
    if clip.empty() {
        return;
    }
    if doc.audio.channels.is_empty() {
        doc.audio = clip.clone();
        return;
    }
    let conformed = conform(clip, doc.audio.num_channels() as i32, doc.audio.sample_rate);
    let at = clamp_frame(at, doc.audio.frames());
    replace_frames(doc, Range::new(at, at), &conformed, false);
}

pub fn paste_replace(doc: &mut Document, r: Range, clip: &Audio) {
    let r = clamp(doc, r);
    if doc.audio.channels.is_empty() {
        doc.audio = clip.clone();
        return;
    }
    let conformed = conform(clip, doc.audio.num_channels() as i32, doc.audio.sample_rate);
    let drop = !r.empty();
    replace_frames(doc, r, &conformed, drop);
}

pub fn paste_mix(doc: &mut Document, at: i64, clip: &Audio) {
    if clip.empty() {
        return;
    }
    if doc.audio.channels.is_empty() {
        doc.audio = clip.clone();
        return;
    }
    let conformed = conform(clip, doc.audio.num_channels() as i32, doc.audio.sample_rate);
    let at = clamp_frame(at, doc.audio.frames());
    let end = at + conformed.frames();
    for (c, ch) in doc.audio.channels.iter_mut().enumerate() {
        if (ch.len() as i64) < end {
            ch.resize(end as usize, 0.0);
        }
        let src = &conformed.channels[c];
        for (i, &v) in src.iter().enumerate() {
            ch[at as usize + i] += v;
        }
    }
}

pub fn trim(doc: &mut Document, r: Range) {
    let r = clamp(doc, r);
    if r.empty() {
        return;
    }
    erase(doc, Range::new(r.end, doc.audio.frames()));
    erase(doc, Range::new(0, r.start));
}

pub fn clear(doc: &mut Document, r: Range) {
    for_each_sample(doc, r, |_, _, s| *s = 0.0);
}

pub fn insert_silence(doc: &mut Document, at: i64, frames: i64) {
    if frames <= 0 {
        return;
    }
    insert(
        doc,
        at,
        &silence(doc.audio.num_channels().max(1) as i32, doc.audio.sample_rate, frames),
    );
}

pub fn delete_after_loop(doc: &mut Document) {
    if doc.has_loop() {
        erase(doc, Range::new(doc.loop_end, doc.audio.frames()));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Curve {
    Linear,
    Smooth,
    Exponential,
    Logarithmic,
}

/// Gain of a fade in at position x (0..1). A fade out uses `curve_gain(c, 1 - x)`.
pub fn curve_gain(c: Curve, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    match c {
        Curve::Linear => x,
        Curve::Smooth => 0.5 - 0.5 * (PI as f32 * x).cos(),
        Curve::Exponential => x * x,
        Curve::Logarithmic => 1.0 - (1.0 - x) * (1.0 - x),
    }
}

pub fn fade_in(doc: &mut Document, r: Range, c: Curve) {
    let r = or_all(doc, r);
    let n = r.length();
    if n <= 1 {
        return;
    }
    for_each_sample(doc, r, |_, i, s| *s *= curve_gain(c, (i as f64 / (n - 1) as f64) as f32));
}

pub fn fade_out(doc: &mut Document, r: Range, c: Curve) {
    let r = or_all(doc, r);
    let n = r.length();
    if n <= 1 {
        return;
    }
    for_each_sample(doc, r, |_, i, s| *s *= curve_gain(c, 1.0 - (i as f64 / (n - 1) as f64) as f32));
}

pub fn declick_in(doc: &mut Document, r: Range) {
    let r = or_all(doc, r);
    let n = r.length().min((DECLICK_SECONDS * doc.audio.sample_rate).round() as i64);
    fade_in(doc, Range::new(r.start, r.start + n), Curve::Smooth);
}

pub fn declick_out(doc: &mut Document, r: Range) {
    let r = or_all(doc, r);
    let n = r.length().min((DECLICK_SECONDS * doc.audio.sample_rate).round() as i64);
    fade_out(doc, Range::new(r.end - n, r.end), Curve::Smooth);
}

pub fn peak(audio: &Audio, r: Range) -> f32 {
    let n = audio.frames();
    let start = clamp_frame(r.start, n);
    let end = clamp_frame(r.end, n);
    let mut p = 0.0f32;
    for ch in &audio.channels {
        for i in start..end {
            p = p.max(ch[i as usize].abs());
        }
    }
    p
}

pub fn rms(audio: &Audio, r: Range) -> f32 {
    let n = audio.frames();
    let start = clamp_frame(r.start, n);
    let end = clamp_frame(r.end, n);
    if end <= start || audio.channels.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for ch in &audio.channels {
        for i in start..end {
            sum += ch[i as usize] as f64 * ch[i as usize] as f64;
        }
    }
    (sum / ((end - start) * audio.num_channels() as i64) as f64).sqrt() as f32
}

/// Volume (linear) and pan (-1..1: the far side keeps unity, the near side is turned down linearly).
pub fn amp(doc: &mut Document, r: Range, gain: f32, pan: f32) {
    let pan = pan.clamp(-1.0, 1.0);
    let stereo = doc.audio.num_channels() == 2;
    let g = [
        gain * if stereo { (1.0 - pan).min(1.0) } else { 1.0 },
        gain * if stereo { (1.0 + pan).min(1.0) } else { 1.0 },
    ];
    for_each_sample(doc, r, |c, _, s| *s *= g[c.min(1)]);
}

/// Scales the range so its peak is targetDb (dBFS). Returns the gain applied (1 when silent).
pub fn normalize(doc: &mut Document, r: Range, target_db: f32) -> f32 {
    let r = or_all(doc, r);
    let p = peak(&doc.audio, r);
    if p <= 1.0e-9 {
        return 1.0;
    }
    let g = 10.0f32.powf(target_db / 20.0) / p;
    amp(doc, r, g, 0.0);
    g
}

pub fn reverse(doc: &mut Document, r: Range) {
    let r = or_all(doc, r);
    for ch in &mut doc.audio.channels {
        ch[r.start as usize..r.end as usize].reverse();
    }
    for m in &mut doc.markers {
        let mirror = |x: i64| if x >= r.start && x <= r.end { r.start + r.end - x } else { x };
        if m.start >= r.start && m.end <= r.end {
            let s = mirror(m.end);
            let e = mirror(m.start);
            m.start = s;
            m.end = e;
        }
    }
    sort_markers(doc);
}

pub fn invert(doc: &mut Document, r: Range) {
    for_each_sample(doc, r, |_, _, s| *s = -*s);
}

pub fn remove_dc(doc: &mut Document, r: Range) {
    let r = or_all(doc, r);
    if r.empty() {
        return;
    }
    for ch in &mut doc.audio.channels {
        let mut sum = 0.0f64;
        for i in r.start..r.end {
            sum += ch[i as usize] as f64;
        }
        let mean = (sum / r.length() as f64) as f32;
        for i in r.start..r.end {
            ch[i as usize] -= mean;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MonoSource {
    Merged,
    Left,
    Right,
}

pub fn to_mono(doc: &mut Document, source: MonoSource) {
    if doc.audio.num_channels() < 2 {
        return;
    }
    let right = doc.audio.channels[1].clone();
    match source {
        MonoSource::Right => doc.audio.channels[0] = right,
        MonoSource::Merged => {
            let l = &mut doc.audio.channels[0];
            for (i, v) in l.iter_mut().enumerate() {
                *v = 0.5 * (*v + right[i]);
            }
        }
        MonoSource::Left => {}
    }
    doc.audio.channels.truncate(1);
}

pub fn to_stereo(doc: &mut Document) {
    if doc.audio.num_channels() == 1 {
        doc.audio.channels.push(doc.audio.channels[0].clone());
    }
}

pub fn swap_channels(doc: &mut Document) {
    if doc.audio.num_channels() == 2 {
        doc.audio.channels.swap(0, 1);
    }
}

/// Windowed-sinc resampling of one channel to `out_frames` frames (band-limited when shortening).
pub fn resample_channel(in_: &[f32], out_frames: i64) -> Vec<f32> {
    resample_channel_stop(in_, out_frames, &|| false)
}

/// The same, asking `stop` every 65536 output frames: empty when it returned true.
pub fn resample_channel_stop(in_: &[f32], out_frames: i64, stop: &dyn Fn() -> bool) -> Vec<f32> {
    let mut out = vec![0.0f32; out_frames.max(0) as usize];
    let n = in_.len() as i64;
    if n == 0 || out_frames <= 0 {
        return out;
    }
    if out_frames == n {
        return in_.to_vec();
    }
    let step = n as f64 / out_frames as f64;
    let cutoff = (1.0f64).min(1.0 / step);
    let half_width = 16.0 / cutoff;
    for o in 0..out_frames {
        if o & 0xffff == 0 && stop() {
            return Vec::new();
        }
        let t = (o as f64 + 0.5) * step - 0.5;
        let first = (t - half_width).ceil() as i64;
        let last = (t + half_width).floor() as i64;
        let mut sum = 0.0f64;
        let mut weights = 0.0f64;
        for k in first..=last {
            let x = t - k as f64;
            let w = cutoff * sinc(cutoff * x) * blackman(x / half_width);
            weights += w;
            if k >= 0 && k < n {
                sum += w * in_[k as usize] as f64;
            } else {
                sum += w * in_[k.clamp(0, n - 1) as usize] as f64;
            }
        }
        out[o as usize] = if weights != 0.0 { (sum / weights) as f32 } else { 0.0 };
    }
    out
}

pub fn resample(doc: &mut Document, new_rate: f64) {
    if !(new_rate > 0.0) || doc.audio.sample_rate <= 0.0 || (new_rate - doc.audio.sample_rate).abs() < 1.0e-6 {
        return;
    }
    let k = new_rate / doc.audio.sample_rate;
    let frames = (doc.audio.frames() as f64 * k).round() as i64;
    for ch in &mut doc.audio.channels {
        *ch = resample_channel(ch, frames);
    }
    doc.audio.sample_rate = new_rate;
    let scale = |x: i64| (x as f64 * k).round() as i64;
    for m in &mut doc.markers {
        m.start = scale(m.start);
        m.end = scale(m.end);
    }
    if doc.has_loop() {
        doc.loop_start = scale(doc.loop_start);
        doc.loop_end = scale(doc.loop_end);
    }
}

pub fn time_stretch(doc: &mut Document, r: Range, ratio: f64) {
    let r = or_all(doc, r);
    if r.length() < 4 || !(ratio > 0.0) || (ratio - 1.0).abs() < 1.0e-9 {
        return;
    }
    let part = copy(&doc.audio, r);
    let frames = (r.length() as f64 * ratio).round() as i64;
    let stretched = crate::time_stretch::stretch_audio_channels(&part.channels, doc.audio.sample_rate, frames);
    let mut with = Audio {
        channels: Vec::new(),
        sample_rate: doc.audio.sample_rate,
    };
    with.channels.push(stretched[0].clone());
    if doc.audio.num_channels() > 1 {
        with.channels.push(if stretched.len() > 1 {
            stretched[1].clone()
        } else {
            stretched[0].clone()
        });
    }
    for ch in &mut with.channels {
        ch.resize(frames.max(0) as usize, 0.0);
    }
    replace_frames(doc, r, &with, false);
}

pub fn change_speed(doc: &mut Document, r: Range, ratio: f64) {
    let r = or_all(doc, r);
    if r.empty() || !(ratio > 0.0) || (ratio - 1.0).abs() < 1.0e-9 {
        return;
    }
    let mut part = copy(&doc.audio, r);
    let frames = ((r.length() as f64 * ratio).round() as i64).max(1);
    for ch in &mut part.channels {
        *ch = resample_channel(ch, frames);
    }
    replace_frames(doc, r, &part, false);
}

pub fn pitch_shift(doc: &mut Document, r: Range, semitones: f64) {
    let r = or_all(doc, r);
    if r.length() < 4 || semitones.abs() < 1.0e-9 {
        return;
    }
    let factor = 2.0f64.powf(semitones / 12.0);
    let length = r.length();
    let mut part = Document::new();
    part.audio = copy(&doc.audio, r);
    time_stretch(&mut part, Range::new(0, 0), factor);
    for ch in &mut part.audio.channels {
        *ch = resample_channel(ch, length);
    }
    replace_frames(doc, r, &part.audio, false);
}

pub fn sort_markers(doc: &mut Document) {
    doc.markers.sort_by(|a, b| a.start.cmp(&b.start));
}

pub fn add_marker(doc: &mut Document, at: i64, name: &str) {
    let at = clamp_frame(at, doc.audio.frames());
    doc.markers.push(Marker {
        start: at,
        end: at,
        name: name.to_string(),
        ..Marker::default()
    });
    sort_markers(doc);
}

pub fn add_region(doc: &mut Document, r: Range, name: &str) {
    let r = clamp(doc, r);
    if r.empty() {
        return;
    }
    doc.markers.push(Marker {
        start: r.start,
        end: r.end,
        name: name.to_string(),
        ..Marker::default()
    });
    sort_markers(doc);
}

pub fn remove_markers(doc: &mut Document, r: Range) -> i32 {
    let before = doc.markers.len();
    doc.markers.retain(|m| {
        if r.empty() {
            return m.start != r.start;
        }
        if m.is_region() {
            return !(m.start < r.end && m.end > r.start);
        }
        !(m.start >= r.start && m.start < r.end)
    });
    (before - doc.markers.len()) as i32
}

pub fn set_loop(doc: &mut Document, r: Range) {
    let r = clamp(doc, r);
    if r.empty() {
        doc.loop_start = -1;
        doc.loop_end = -1;
    } else {
        doc.loop_start = r.start;
        doc.loop_end = r.end;
    }
}

/// The zero crossing (sign change of the channels' sum) nearest to `frame` within `radius` frames (or `frame`).
pub fn nearest_zero_crossing(audio: &Audio, frame: i64, radius: i64) -> i64 {
    let n = audio.frames();
    if n < 2 || audio.channels.is_empty() {
        return frame;
    }
    let frame = clamp_frame(frame, n);
    let value = |i: i64| -> f32 {
        let mut s = 0.0f32;
        for ch in &audio.channels {
            s += ch[i as usize];
        }
        s
    };
    let crosses_at = |i: i64| -> bool {
        if i <= 0 || i >= n {
            return i == 0 || i == n;
        }
        let a = value(i - 1);
        let b = value(i);
        b == 0.0 || (a < 0.0) != (b < 0.0)
    };
    let mut d = 0;
    while d <= radius {
        if frame - d >= 0 && crosses_at(frame - d) {
            return frame - d;
        }
        if frame + d <= n && crosses_at(frame + d) {
            return frame + d;
        }
        d += 1;
    }
    frame
}

/// Onsets (attacks) for auto-slicing: sensitivity 0 (dull) .. 1 (sharp). Frames, sorted.
pub fn detect_onsets(audio: &Audio, sensitivity: f32) -> Vec<i64> {
    let mut onsets = Vec::new();
    let n = audio.frames();
    if n == 0 || audio.sample_rate <= 0.0 {
        return onsets;
    }
    let hop = 16.max((audio.sample_rate * 0.0058).round() as i64);
    let hops = ((n + hop - 1) / hop) as usize;
    let mut energy = vec![0.0f64; hops];
    for (h, e) in energy.iter_mut().enumerate() {
        let from = h as i64 * hop;
        let to = n.min(from + hop);
        let mut acc = 0.0;
        for ch in &audio.channels {
            for i in from..to {
                acc += ch[i as usize] as f64 * ch[i as usize] as f64;
            }
        }
        *e = acc / ((to - from) * audio.num_channels() as i64) as f64;
    }
    let sensitivity = sensitivity.clamp(0.0, 1.0);
    let ratio = 8.0 - 6.0 * sensitivity as f64;
    let floor_db = -30.0 - 20.0 * sensitivity as f64;
    let floor = 10.0f64.powf(floor_db / 10.0);
    let gap = (audio.sample_rate * 0.05 / hop as f64).round() as i64;
    let mut last: i64 = -gap - 1;
    for h in 0..hops {
        let back = h.min(8);
        let mut recent = 0.0;
        for k in 1..=back {
            recent += energy[h - k];
        }
        recent = if back > 0 { recent / back as f64 } else { 0.0 };
        if energy[h] > floor && energy[h] > ratio * recent + 1.0e-12 && h as i64 - last > gap {
            let from = h as i64 * hop;
            let to = n.min(from + hop);
            let mut p = 0.0f32;
            for ch in &audio.channels {
                for i in from..to {
                    p = p.max(ch[i as usize].abs());
                }
            }
            let mut at = from;
            for i in from..to {
                let mut v = 0.0f32;
                for ch in &audio.channels {
                    v = v.max(ch[i as usize].abs());
                }
                if v >= 0.1 * p {
                    at = i;
                    break;
                }
            }
            onsets.push(at);
            last = h as i64;
        }
    }
    onsets
}

fn document_bytes(d: &Document) -> usize {
    d.audio.frames() as usize * d.audio.num_channels().max(1) * std::mem::size_of::<f32>()
        + d.markers.len() * std::mem::size_of::<Marker>()
}

/// A list of states, the first being the opened audio. Each edit commits the new state with a label; undo/redo move
/// through the list. Oldest states are dropped beyond `max_bytes` (at least the current one and one before it are kept).
pub struct History {
    states: Vec<State>,
    position: i32,
    max_bytes: usize,
}

struct State {
    doc: Arc<Document>,
    label: String,
}

impl History {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            states: Vec::new(),
            position: -1,
            max_bytes,
        }
    }
    pub fn reset(&mut self, doc: &Document, label: &str) {
        self.states.clear();
        self.states.push(State {
            doc: Arc::new(doc.clone()),
            label: label.to_string(),
        });
        self.position = 0;
    }
    pub fn commit(&mut self, doc: &Document, label: &str) {
        if self.states.is_empty() {
            self.reset(doc, label);
            return;
        }
        self.states.truncate(self.position as usize + 1);
        self.states.push(State {
            doc: Arc::new(doc.clone()),
            label: label.to_string(),
        });
        self.position = self.states.len() as i32 - 1;
        while self.states.len() > 2 && self.bytes() > self.max_bytes {
            self.states.remove(0);
            self.position -= 1;
        }
    }
    pub fn can_undo(&self) -> bool {
        self.position > 0
    }
    pub fn can_redo(&self) -> bool {
        self.position + 1 < self.states.len() as i32
    }
    pub fn undo(&mut self) -> &Document {
        if self.can_undo() {
            self.position -= 1;
        }
        self.current()
    }
    pub fn redo(&mut self) -> &Document {
        if self.can_redo() {
            self.position += 1;
        }
        self.current()
    }
    pub fn jump_to(&mut self, index: i32) -> &Document {
        self.position = index.clamp(0, self.states.len() as i32 - 1);
        self.current()
    }
    pub fn current(&self) -> &Document {
        &self.states[self.position as usize].doc
    }
    pub fn size(&self) -> i32 {
        self.states.len() as i32
    }
    pub fn get_position(&self) -> i32 {
        self.position
    }
    pub fn label(&self, index: usize) -> &str {
        &self.states[index].label
    }
    pub fn bytes(&self) -> usize {
        self.states.iter().map(|s| document_bytes(&s.doc)).sum()
    }
}

// --- spectrogram ------------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct Spectrogram {
    pub columns: i32,
    pub bins: i32,
    pub sample_rate: f64,
    /// [column * bins + bin], dBFS (floor -120).
    pub db: Vec<f32>,
}

impl Spectrogram {
    pub fn at(&self, column: i32, bin: i32) -> f32 {
        self.db[(column * self.bins + bin) as usize]
    }
}

/// `columns` analysis windows evenly over frames [r.start, r.end) (channels mixed), Hann window of fftSize (power of 2).
pub fn spectrogram(audio: &Audio, r: Range, columns: i32, fft_size: i32) -> Spectrogram {
    let mut s = Spectrogram {
        sample_rate: audio.sample_rate,
        ..Spectrogram::default()
    };
    if columns <= 0 || fft_size < 16 || (fft_size & (fft_size - 1)) != 0 || audio.channels.is_empty() {
        return s;
    }
    let n = audio.frames();
    let r = Range::new(clamp_frame(r.start, n), clamp_frame(r.end, n));
    s.columns = columns;
    s.bins = fft_size / 2;
    s.db = vec![-120.0f32; (columns * s.bins) as usize];
    if r.empty() {
        return s;
    }
    let size = fft_size as usize;
    let mut window = vec![0.0f64; size];
    let mut window_sum = 0.0;
    for (i, w) in window.iter_mut().enumerate() {
        *w = 0.5 - 0.5 * (2.0 * PI * i as f64 / size as f64).cos();
        window_sum += *w;
    }
    let fft = Fft::new(size);
    let mut re = vec![0.0f32; size];
    let mut im = vec![0.0f32; size];
    let scale = 2.0 / window_sum;
    let channels = audio.num_channels() as f64;
    for c in 0..columns {
        let centre = r.start as f64 + (c as f64 + 0.5) * r.length() as f64 / columns as f64;
        let first = centre.round() as i64 - fft_size as i64 / 2;
        for i in 0..size {
            let k = first + i as i64;
            let mut v = 0.0f64;
            if k >= 0 && k < n {
                for ch in &audio.channels {
                    v += ch[k as usize] as f64;
                }
            }
            re[i] = (v / channels * window[i]) as f32;
            im[i] = 0.0;
        }
        fft.forward(&mut re, &mut im);
        for b in 0..s.bins {
            let magnitude = ((re[b as usize] as f64).powi(2) + (im[b as usize] as f64).powi(2)).sqrt() * scale;
            s.db[(c * s.bins + b) as usize] = (-120.0f64).max(20.0 * (magnitude + 1.0e-12).log10()) as f32;
        }
    }
    s
}

// --- WAV -------------------------------------------------------------------------------------------------------

fn put16(o: &mut Vec<u8>, v: u32) {
    o.push((v & 0xff) as u8);
    o.push(((v >> 8) & 0xff) as u8);
}
fn put32(o: &mut Vec<u8>, v: u32) {
    put16(o, v & 0xffff);
    put16(o, v >> 16);
}
fn put_tag(o: &mut Vec<u8>, tag: &[u8; 4]) {
    o.extend_from_slice(tag);
}
fn set32(o: &mut [u8], at: usize, v: u32) {
    for i in 0..4 {
        o[at + i] = ((v >> (8 * i)) & 0xff) as u8;
    }
}
fn get16(p: &[u8]) -> u32 {
    p[0] as u32 | (p[1] as u32) << 8
}
fn get32(p: &[u8]) -> u32 {
    get16(p) | (get16(&p[2..]) << 16)
}
fn get16a(p: &[u8], at: usize) -> u32 {
    get16(&p[at..])
}
fn get32a(p: &[u8], at: usize) -> u32 {
    get32(&p[at..])
}
/// Begins a chunk; returns where its size goes.
fn begin_chunk(o: &mut Vec<u8>, tag: &[u8; 4]) -> usize {
    put_tag(o, tag);
    put32(o, 0);
    o.len() - 4
}
fn end_chunk(o: &mut Vec<u8>, size_at: usize) {
    let size = (o.len() - size_at - 4) as u32;
    set32(o, size_at, size);
    if o.len() % 2 != 0 {
        o.push(0);
    }
}
fn tag_at(data: &[u8], at: usize) -> &[u8] {
    &data[at..at + 4]
}
fn strnlen(s: &[u8], max: usize) -> usize {
    s[..max.min(s.len())].iter().position(|&b| b == 0).unwrap_or(max.min(s.len()))
}

fn parse_markers(data: &[u8], size: usize, out: &mut Document, frames: usize, got_any: &mut bool) -> bool {
    #[derive(Clone, Default)]
    struct Cue {
        id: u32,
        position: u32,
        length: u32,
        name: String,
        key: i32,
    }
    let mut cues: Vec<Cue> = Vec::new();
    *got_any = false;
    for pass in 0..2 {
        let mut p = 12usize;
        while p + 8 <= size {
            let tag = tag_at(data, p).to_vec();
            let len = get32a(data, p + 4) as usize;
            let body = p + 8;
            if body + len > size {
                break;
            }
            if pass == 0 && tag.as_slice() == b"cue " && len >= 4 {
                let count = get32a(data, body);
                let mut i = 0u32;
                while i < count && body + 4 + (i as usize + 1) * 24 <= body + len {
                    let c = body + 4 + i as usize * 24;
                    cues.push(Cue {
                        id: get32a(data, c),
                        position: get32a(data, c + 20),
                        ..Cue::default()
                    });
                    i += 1;
                }
            } else if pass == 0 && tag.as_slice() == b"smpl" && len >= 36 {
                let loops = get32a(data, body + 28);
                if loops > 0 && len >= 36 + 24 {
                    let l = body + 36;
                    let start = get32a(data, l + 8) as i64;
                    let end = get32a(data, l + 12) as i64 + 1; // smpl end is inclusive
                    if end > start && end as usize <= frames {
                        out.loop_start = start;
                        out.loop_end = end;
                        *got_any = true;
                    }
                }
            } else if pass == 1 && tag.as_slice() == b"LIST" && len >= 4 && tag_at(data, body) == b"adtl".as_slice() {
                let mut q = body + 4;
                while q + 8 <= body + len {
                    let sub = tag_at(data, q).to_vec();
                    let sub_len = get32a(data, q + 4) as usize;
                    let sb = q + 8;
                    if sb + sub_len > body + len {
                        break;
                    }
                    if (sub.as_slice() == b"labl" || sub.as_slice() == b"note") && sub_len >= 4 {
                        let id = get32a(data, sb);
                        if sub.as_slice() == b"labl" {
                            if let Some(c) = cues.iter_mut().find(|c| c.id == id) {
                                let s = &data[sb + 4..];
                                let n = strnlen(s, sub_len - 4);
                                c.name = String::from_utf8_lossy(&s[..n]).into_owned();
                            }
                        }
                    } else if sub.as_slice() == b"ltxt" && sub_len >= 8 {
                        let id = get32a(data, sb);
                        if let Some(c) = cues.iter_mut().find(|c| c.id == id) {
                            c.length = get32a(data, sb + 4);
                        }
                    }
                    q = sb + sub_len + (sub_len & 1);
                }
            } else if pass == 1 && tag.as_slice() == b"tlst" && len >= 4 {
                let count = get32a(data, body) as usize;
                let mut i = 0usize;
                while i < count && 4 + (i + 1) * 24 <= len {
                    let t = body + 4 + i * 24;
                    i += 1;
                    if tag_at(data, t) != b"cue ".as_slice() {
                        continue;
                    }
                    let second = get32a(data, t + 8);
                    let id = if second == 1 { get32a(data, t + 4) + 1 } else { second };
                    if let Some(c) = cues.iter_mut().find(|c| c.id == id) {
                        let note = data[t + 13];
                        c.key = if note < 128 { note as i32 } else { -1 };
                    }
                }
            } else if pass == 1 && tag.as_slice() == b"lxkn" {
                let mut q = body;
                while q + 8 <= body + len {
                    let id = get32a(data, q);
                    if let Some(c) = cues.iter_mut().find(|c| c.id == id) {
                        let key = get32a(data, q + 4) as i32;
                        c.key = if (0..128).contains(&key) { key } else { -1 };
                    }
                    q += 8;
                }
            }
            p = body + len + (len & 1);
        }
    }
    for c in &cues {
        let start = c.position.min(frames as u32);
        let end = (start as i64 + c.length as i64).min(frames as i64) as u32;
        out.markers.push(Marker {
            start: start as i64,
            end: end as i64,
            name: c.name.clone(),
            key_num: c.key,
            ..Marker::default()
        });
        *got_any = true;
    }
    sort_markers(out);
    *got_any
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoteLayout {
    WholeKeyboard,
    WhiteNotes,
    BlackNotes,
    None,
    C5,
}

pub fn assign_trigger_notes(doc: &mut Document, layout: NoteLayout) {
    let count = doc.markers.len() as i32;
    let mut key = if count - 0x41 < 1 {
        60
    } else {
        0.max(60 - ((count - 54) / 12) * 12)
    };
    match layout {
        NoteLayout::None => key = -1,
        NoteLayout::C5 => key = 60,
        _ => {}
    }
    // black keys of an octave (C = bit 0): C#, D#, F#, G#, A#
    let black = |k: i32| ((0x54a >> (k.rem_euclid(12))) & 1) != 0;
    for m in &mut doc.markers {
        if layout == NoteLayout::WhiteNotes {
            while black(key) {
                key += 1;
            }
        }
        if layout == NoteLayout::BlackNotes {
            while !black(key) {
                key += 1;
            }
        }
        m.key_num = key.min(124);
        if matches!(
            layout,
            NoteLayout::WholeKeyboard | NoteLayout::WhiteNotes | NoteLayout::BlackNotes
        ) {
            key += 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WavFormat {
    Int16,
    Int24,
    Float32,
}

pub fn encode_wav(doc: &Document, format: WavFormat) -> Vec<u8> {
    let channels = doc.audio.num_channels().max(1) as u32;
    let frames = doc.audio.frames() as usize;
    let bytes_per_sample: u32 = match format {
        WavFormat::Int16 => 2,
        WavFormat::Int24 => 3,
        WavFormat::Float32 => 4,
    };
    let rate = doc.audio.sample_rate.round() as u32;
    let mut o: Vec<u8> = Vec::with_capacity(frames * channels as usize * bytes_per_sample as usize + 1024);
    put_tag(&mut o, b"RIFF");
    put32(&mut o, 0);
    put_tag(&mut o, b"WAVE");

    let mut at = begin_chunk(&mut o, b"fmt ");
    put16(&mut o, if format == WavFormat::Float32 { 3 } else { 1 });
    put16(&mut o, channels);
    put32(&mut o, rate);
    put32(&mut o, rate * channels * bytes_per_sample);
    put16(&mut o, channels * bytes_per_sample);
    put16(&mut o, bytes_per_sample * 8);
    end_chunk(&mut o, at);

    at = begin_chunk(&mut o, b"data");
    for i in 0..frames {
        for c in 0..channels {
            let v = if doc.audio.channels.is_empty() {
                0.0f32
            } else {
                doc.audio.channels[(c as usize).min(doc.audio.channels.len() - 1)][i]
            };
            match format {
                WavFormat::Float32 => put32(&mut o, v.to_bits()),
                _ => {
                    let max_value = if format == WavFormat::Int16 { 32767.0 } else { 8388607.0 };
                    let s = ((v as f64).clamp(-1.0, 1.0) * max_value).round() as i32;
                    let u = s as u32;
                    o.push((u & 0xff) as u8);
                    o.push(((u >> 8) & 0xff) as u8);
                    if format == WavFormat::Int24 {
                        o.push(((u >> 16) & 0xff) as u8);
                    }
                }
            }
        }
    }
    end_chunk(&mut o, at);

    let props = &doc.props;
    if doc.has_loop() || props.has_pitch_info() {
        let pitch = smpl_pitch_of(props.middle_note, props.fine_tune);
        at = begin_chunk(&mut o, b"smpl");
        put32(&mut o, 0);
        put32(&mut o, 0);
        put32(&mut o, if rate > 0 { (1000000000.0 / rate as f64) as u32 } else { 0 });
        put32(&mut o, pitch.unity_note as u32);
        put32(&mut o, pitch.fraction);
        put32(&mut o, 0);
        put32(&mut o, 0);
        put32(&mut o, if doc.has_loop() { 1 } else { 0 });
        put32(&mut o, 0);
        if doc.has_loop() {
            put32(&mut o, 0);
            put32(&mut o, 0);
            put32(&mut o, doc.loop_start as u32);
            put32(&mut o, (doc.loop_end - 1) as u32);
            put32(&mut o, 0);
            put32(&mut o, 0);
        }
        end_chunk(&mut o, at);
    }
    if props.has_pitch_info() {
        let inst = inst_of(props);
        at = begin_chunk(&mut o, b"inst");
        o.extend_from_slice(&inst);
        end_chunk(&mut o, at);
    }
    if props.has_tempo_info() {
        let acid = acid_of(props, frames as i64, doc.audio.sample_rate);
        at = begin_chunk(&mut o, b"acid");
        o.extend_from_slice(&acid);
        end_chunk(&mut o, at);
    }

    if !doc.markers.is_empty() {
        at = begin_chunk(&mut o, b"cue ");
        put32(&mut o, doc.markers.len() as u32);
        for (i, m) in doc.markers.iter().enumerate() {
            put32(&mut o, i as u32 + 1);
            put32(&mut o, m.start as u32);
            put_tag(&mut o, b"data");
            put32(&mut o, 0);
            put32(&mut o, 0);
            put32(&mut o, m.start as u32);
        }
        end_chunk(&mut o, at);

        at = begin_chunk(&mut o, b"LIST");
        put_tag(&mut o, b"adtl");
        for (i, m) in doc.markers.iter().enumerate() {
            if !m.name.is_empty() {
                let sub = begin_chunk(&mut o, b"labl");
                put32(&mut o, i as u32 + 1);
                o.extend_from_slice(m.name.as_bytes());
                o.push(0);
                end_chunk(&mut o, sub);
            }
            if m.is_region() {
                let sub = begin_chunk(&mut o, b"ltxt");
                put32(&mut o, i as u32 + 1);
                put32(&mut o, (m.end - m.start) as u32);
                put_tag(&mut o, b"rgn ");
                put16(&mut o, 0);
                put16(&mut o, 0);
                put16(&mut o, 0);
                put16(&mut o, 0);
                end_chunk(&mut o, sub);
            }
        }
        end_chunk(&mut o, at);

        if doc.markers.iter().any(|m| m.key_num >= 0) {
            at = begin_chunk(&mut o, b"tlst");
            put32(&mut o, doc.markers.iter().filter(|m| m.key_num >= 0).count() as u32);
            for (i, m) in doc.markers.iter().enumerate() {
                if m.key_num >= 0 {
                    put_tag(&mut o, b"cue ");
                    put32(&mut o, i as u32);
                    put32(&mut o, 1);
                    o.push(0xff);
                    o.push(m.key_num.min(127) as u8);
                    o.push(0x90);
                    o.push(0);
                    put32(&mut o, 0);
                    put32(&mut o, 0);
                }
            }
            end_chunk(&mut o, at);
        }
    }

    if !props.name.is_empty() || !props.comments.is_empty() {
        at = begin_chunk(&mut o, b"LIST");
        put_tag(&mut o, b"INFO");
        for (tag, text) in [(b"INAM", &props.name), (b"ICMT", &props.comments)] {
            if !text.is_empty() {
                let sub = begin_chunk(&mut o, tag);
                o.extend_from_slice(text.as_bytes());
                o.push(0);
                end_chunk(&mut o, sub);
            }
        }
        end_chunk(&mut o, at);
    }

    let riff = (o.len() - 8) as u32;
    set32(&mut o, 4, riff);
    o
}

pub fn decode_wav(data: &[u8], out: &mut Document) -> bool {
    let size = data.len();
    if size < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return false;
    }
    let mut format = 0u32;
    let mut channels = 0u32;
    let mut rate = 0u32;
    let mut bits = 0u32;
    let mut samples: Option<usize> = None;
    let mut sample_bytes = 0usize;
    let mut p = 12usize;
    while p + 8 <= size {
        let len = get32a(data, p + 4) as usize;
        let body = p + 8;
        let avail = len.min(size.saturating_sub(body));
        if data[p..p + 4] == b"fmt "[..] && avail >= 16 {
            format = get16a(data, body);
            channels = get16a(data, body + 2);
            rate = get32a(data, body + 4);
            bits = get16a(data, body + 14);
            if format == 0xfffe && avail >= 26 {
                format = get16a(data, body + 24);
            }
        } else if data[p..p + 4] == b"data"[..] {
            samples = Some(body);
            sample_bytes = avail;
        }
        p = body + len + (len & 1);
    }
    let Some(samples) = samples else { return false };
    if channels == 0 || channels > 8 || rate == 0 {
        return false;
    }
    if !((format == 1 && matches!(bits, 8 | 16 | 24 | 32)) || (format == 3 && matches!(bits, 32 | 64))) {
        return false;
    }
    let bytes = (bits / 8) as usize;
    let frames = sample_bytes / (bytes * channels as usize);
    *out = Document::new();
    out.audio.sample_rate = rate as f64;
    let out_channels = channels.min(2) as usize;
    out.audio.channels = vec![vec![0.0f32; frames]; out_channels];
    for i in 0..frames {
        for c in 0..out_channels {
            let s = samples + (i * channels as usize + c) * bytes;
            let v: f32 = if format == 3 && bits == 32 {
                f32::from_le_bytes([data[s], data[s + 1], data[s + 2], data[s + 3]])
            } else if format == 3 {
                f64::from_le_bytes([
                    data[s],
                    data[s + 1],
                    data[s + 2],
                    data[s + 3],
                    data[s + 4],
                    data[s + 5],
                    data[s + 6],
                    data[s + 7],
                ]) as f32
            } else if bits == 8 {
                (data[s] as f32 - 128.0) / 128.0
            } else if bits == 16 {
                get16(&data[s..]) as i16 as f32 / 32768.0
            } else if bits == 24 {
                let u = (data[s] as u32) << 8 | (data[s + 1] as u32) << 16 | (data[s + 2] as u32) << 24;
                (u as i32 >> 8) as f32 / 8388608.0
            } else {
                (get32(&data[s..]) as i32 as f64 / 2147483648.0) as f32
            };
            out.audio.channels[c][i] = v;
        }
    }
    let mut any = false;
    parse_markers(data, size, out, frames, &mut any);
    decode_wav_props(data, out);
    out.props.int16 = format == 1 && bits <= 16;
    true
}

// --- click-free (smooth) editing -----------------------------------------------------------------------------------

pub mod clickfree {
    use super::*;

    pub const CHECK_ENDS: u32 = 0x40;
    pub const FADE_FILE_ENDS: u32 = 0x80;
    pub const FADE_OWN: u32 = 0x100;
    pub const LEFT: u32 = 0x200;
    pub const RIGHT: u32 = 0x400;
    pub const WITHIN_RANGE: u32 = 0x800;
    pub const MILLISECONDS: f64 = 24.0;

    pub struct Take {
        /// 2 x the overlap: the range's first frames, then its last ones.
        pub audio: Vec<Vec<f32>>,
    }

    impl Take {
        pub fn half(&self) -> i64 {
            self.audio.first().map_or(0, |c| c.len() as i64 / 2)
        }
    }

    fn checked_flags(doc: &Document, first: i64, last: i64, mut flags: u32) -> u32 {
        if flags & CHECK_ENDS != 0 {
            if first < 1 {
                flags &= !LEFT;
            }
            if last >= doc.audio.frames() - 1 {
                flags &= !RIGHT;
            }
        }
        flags
    }

    /// Frames [from, from + n) of `src` (zeros outside it) into dst at `at`.
    fn copy_frames(src: &[Vec<f32>], from: i64, dst: &mut [Vec<f32>], at: i64, n: i64) {
        for (c, d) in dst.iter_mut().enumerate() {
            let s = &src[c.min(src.len() - 1)];
            for k in 0..n {
                let i = from + k;
                d[(at + k) as usize] = if i >= 0 && i < s.len() as i64 { s[i as usize] } else { 0.0 };
            }
        }
    }

    /// FL's fade type 4 on [first, last] of every channel.
    pub fn raised_cosine_fade(channels: &mut [Vec<f32>], first: i64, last: i64, from: f32, to: f32) {
        if channels.is_empty() {
            return;
        }
        let frames = channels[0].len() as i64;
        let step = 1.0 / ((last - first) + 2) as f64;
        for i in first.max(0)..=last.min(frames - 1) {
            let x = ((i - first) + 1) as f64 * step;
            let g = ((1.0 - x) * PI).cos() + 1.0;
            let g = g * 0.5;
            let gain = g * (to - from) as f64 + from as f64;
            for c in channels.iter_mut() {
                c[i as usize] = (c[i as usize] as f64 * gain) as f32;
            }
        }
    }

    pub fn capture(doc: &mut Document, first: i64, last: i64, flags: u32) -> Take {
        let mut t = Take { audio: Vec::new() };
        if doc.audio.empty() {
            return t;
        }
        let flags = checked_flags(doc, first, last, flags);
        let mut n = (MILLISECONDS * doc.audio.sample_rate * 0.001).round() as i64;
        if flags & WITHIN_RANGE != 0 {
            n = 1.max(n.min((last - first) + 1));
        }
        t.audio = vec![vec![0.0f32; (2 * n) as usize]; doc.audio.num_channels()];
        copy_frames(&doc.audio.channels, first, &mut t.audio, 0, n);
        copy_frames(&doc.audio.channels, (last - n) + 1, &mut t.audio, n, n);
        if flags & FADE_OWN != 0 {
            if flags & LEFT != 0 {
                raised_cosine_fade(&mut doc.audio.channels, first, ((first + n) - 1).min(last), 0.0, 1.0);
            }
            if flags & RIGHT != 0 {
                raised_cosine_fade(&mut doc.audio.channels, ((last - n) + 1).max(first), last, 1.0, 0.0);
            }
        }
        t
    }

    pub fn blend(doc: &mut Document, take: &Take, first: i64, last: i64, flags: u32) {
        let half = take.half();
        if doc.audio.empty() || half <= 0 {
            return;
        }
        let flags = checked_flags(doc, first, last, flags);
        let frames = doc.audio.frames();
        let mut temp = take.audio.clone();
        let mix_in = |a: &mut Document, temp: &[Vec<f32>], from: i64, at: i64, n: i64| {
            for c in 0..a.audio.channels.len() {
                let s = &temp[c.min(temp.len() - 1)];
                for k in 0..n {
                    if at + k >= 0 && at + k < frames {
                        a.audio.channels[c][(at + k) as usize] += s[(from + k) as usize];
                    }
                }
            }
        };
        let n = half.min(frames - first);
        if n > 0 {
            if flags & LEFT != 0 {
                raised_cosine_fade(&mut temp, 0, n - 1, 1.0, 0.0);
                if flags & FADE_OWN != 0 {
                    raised_cosine_fade(&mut doc.audio.channels, first, (first + n) - 1, 0.0, 1.0);
                }
                mix_in(doc, &temp, 0, first, n);
            } else if first < 1 && flags & FADE_FILE_ENDS != 0 {
                raised_cosine_fade(&mut doc.audio.channels, first, (first + n) - 1, 0.0, 1.0);
            }
        }
        let n = half.min(last + 1);
        if n > 0 {
            let from = (last - n) + 1;
            if flags & RIGHT != 0 {
                raised_cosine_fade(&mut temp, 2 * half - n, 2 * half - 1, 0.0, 1.0);
                if flags & FADE_OWN != 0 {
                    raised_cosine_fade(&mut doc.audio.channels, from, last, 1.0, 0.0);
                }
                mix_in(doc, &temp, 2 * half - n, from, n);
            } else if last >= frames - 1 && flags & FADE_FILE_ENDS != 0 {
                raised_cosine_fade(&mut doc.audio.channels, from, last, 1.0, 0.0);
            }
        }
    }

    /// Delete / Cut.
    pub fn erase_click_free(doc: &mut Document, r: Range) {
        let r = clamp(doc, r);
        if r.empty() {
            return;
        }
        let take = capture(doc, r.start, r.end - 1, 0xF41);
        erase(doc, r);
        blend(doc, &take, r.start, r.start - 1, 0x3C0);
    }

    /// Clear (silence).
    pub fn clear_click_free(doc: &mut Document, r: Range) {
        let r = clamp(doc, r);
        if r.empty() {
            return;
        }
        let take = capture(doc, r.start, r.end - 1, 0xE41);
        clear(doc, r);
        blend(doc, &take, r.start, r.end - 1, 0x640);
    }

    /// Paste (insert).
    pub fn insert_click_free(doc: &mut Document, at: i64, clip: &Audio) {
        let before = doc.audio.frames();
        let take = capture(doc, at, at - 1, 0x641);
        insert(doc, at, clip);
        let added = doc.audio.frames() - before;
        if before > 0 && added > 0 {
            blend(doc, &take, at, at + added - 1, 0x640);
        }
    }

    /// Paste replacing the selection.
    pub fn paste_replace_click_free(doc: &mut Document, r: Range, clip: &Audio) {
        let r = clamp(doc, r);
        if r.empty() || doc.audio.empty() {
            paste_replace(doc, r, clip);
            return;
        }
        let before = doc.audio.frames();
        let take = capture(doc, r.start, r.end - 1, 0xE41);
        paste_replace(doc, r, clip);
        let length = r.length() + (doc.audio.frames() - before);
        if length > 0 {
            blend(doc, &take, r.start, r.start + length - 1, 0x640);
        }
    }

    pub fn insert_silence_click_free(doc: &mut Document, at: i64, frames: i64) {
        let take = capture(doc, at, at - 1, 0x641);
        insert_silence(doc, at, frames);
        if frames > 0 {
            blend(doc, &take, at, at + frames - 1, 0x640);
        }
    }

    /// Trim: the kept part's ends fade.
    pub fn trim_click_free(doc: &mut Document, r: Range) {
        let r = clamp(doc, r);
        if r.empty() {
            return;
        }
        let take = capture(doc, r.start, r.end - 1, 0xE41);
        trim(doc, r);
        blend(doc, &take, 0, doc.audio.frames() - 1, 0x6C0);
    }
}

// --- sample properties -------------------------------------------------------------------------------------------

/// FL's Round (banker's, cvtsd2si): `nearbyint`.
fn fl_round(v: f64) -> i64 {
    let r = v.round();
    // banker's rounding on exact halves
    if (v - v.trunc()).abs() == 0.5 {
        let even = (v.trunc() as i64) & 1 == 0;
        if even { v.trunc() as i64 } else { r as i64 }
    } else {
        r as i64
    }
}
fn fl_trunc(v: f64) -> i64 {
    v as i64
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SmplPitch {
    pub unity_note: i32,
    pub fraction: u32,
}

impl Default for SmplPitch {
    fn default() -> Self {
        Self { unity_note: 60, fraction: 0 }
    }
}

pub fn smpl_pitch_of(middle_note: i32, fine_tune: f64) -> SmplPitch {
    let semis = fl_trunc(fine_tune / 100.0 + 12000.0) - 12000;
    SmplPitch {
        unity_note: (middle_note as i64 - semis).clamp(0, 127) as i32,
        fraction: fl_round((fine_tune - (semis * 100) as f64) * 42949672.96) as u32,
    }
}

/// inst's 7 bytes.
pub fn inst_of(props: &SampleProps) -> [u8; 7] {
    let semis = fl_round(props.fine_tune / 100.0 + 12000.0) - 12000;
    let fine = (fl_round(props.fine_tune - (semis * 100) as f64)).clamp(-50, 50);
    [
        (props.middle_note as i64 - semis).clamp(0, 127) as u8,
        fine as i8 as u8,
        0,
        props.low_note as u8,
        props.high_note as u8,
        props.low_velocity as u8,
        props.high_velocity as u8,
    ]
}

/// acid's 24 bytes for `frames` frames at `sample_rate`.
pub fn acid_of(props: &SampleProps, frames: i64, sample_rate: f64) -> [u8; 24] {
    let no_tempo = props.tempo == 0.0;
    let tempo = if props.tempo <= 0.0 { 120.0 } else { props.tempo };
    let beats_per_frame = tempo / (sample_rate.max(1.0) * 60.0);
    let beats = fl_round(frames as f64 * beats_per_frame);
    let back = fl_round(beats as f64 / beats_per_frame);
    let mut flags: u32 = if (back - frames).abs() < 3 {
        0
    } else if no_tempo {
        0
    } else {
        4
    };
    if !props.tempo_sync {
        flags |= 1; // one-shot
    }
    let bpm = if no_tempo { 0.0f32 } else { props.tempo as f32 };
    let bpm_bits = bpm.to_bits();
    let mut a = [0u8; 24];
    let at32 = |a: &mut [u8; 24], i: usize, v: u32| {
        for k in 0..4 {
            a[i + k] = (v >> (8 * k)) as u8;
        }
    };
    at32(&mut a, 0, flags);
    at32(&mut a, 4, 0x80003c); // root note 60, then 0x80
    at32(&mut a, 8, 0);
    at32(&mut a, 12, beats as u32);
    at32(&mut a, 16, 4 | (4 << 16)); // meter denominator 4, numerator 4
    at32(&mut a, 20, bpm_bits);
    a
}

pub fn decode_wav_props(data: &[u8], out: &mut Document) -> bool {
    let size = data.len();
    if size < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return false;
    }
    let mut any = false;
    let text = |s: &[u8], n: usize| -> String {
        let len = strnlen(s, n);
        String::from_utf8_lossy(&s[..len]).into_owned()
    };
    let mut q = 12usize;
    while q + 8 <= size {
        let tag = tag_at(data, q).to_vec();
        let len = get32a(data, q + 4) as usize;
        let body = q + 8;
        if body + len > size {
            break;
        }
        if tag.as_slice() == b"smpl" && len >= 20 {
            let unity = get32a(data, body + 12) as i32;
            out.props.middle_note = if (0..=127).contains(&unity) { unity } else { 60 };
            out.props.fine_tune = get32a(data, body + 16) as f64 / 4294967296.0 * 100.0;
            any = true;
        } else if tag.as_slice() == b"inst" && len >= 7 {
            let b = &data[body..];
            if out.props.fine_tune == 0.0 {
                out.props.middle_note = if b[0] <= 127 { b[0] as i32 } else { 60 };
                out.props.fine_tune = b[1] as i8 as f64;
            }
            out.props.low_note = b[3] as i32;
            out.props.high_note = b[4] as i32;
            out.props.low_velocity = b[5] as i32;
            out.props.high_velocity = b[6] as i32;
            any = true;
        } else if tag.as_slice() == b"acid" && len >= 24 {
            let flags = get32a(data, body);
            let bpm = f32::from_le_bytes([data[body + 20], data[body + 21], data[body + 22], data[body + 23]]);
            if flags & 4 != 0 || flags & 0x11 != 0 {
                out.props.tempo = bpm as f64;
            } else {
                let frames = out.audio.frames();
                if frames > 0 {
                    out.props.tempo = get32a(data, body + 12) as f64 * out.audio.sample_rate * 60.0 / frames as f64;
                }
            }
            out.props.tempo_sync = flags & 1 == 0;
            any = true;
        } else if tag.as_slice() == b"LIST" && len >= 4 && tag_at(data, body) == b"INFO".as_slice() {
            let mut r = body + 4;
            while r + 8 <= body + len {
                let sub_len = get32a(data, r + 4) as usize;
                if r + 8 + sub_len > body + len {
                    break;
                }
                if &data[r..r + 4] == b"INAM" {
                    out.props.name = text(&data[r + 8..], sub_len);
                    any = true;
                } else if &data[r..r + 4] == b"ICMT" {
                    out.props.comments = text(&data[r + 8..], sub_len);
                    any = true;
                }
                r += 8 + sub_len + (sub_len & 1);
            }
        }
        q = body + len + (len & 1);
    }
    any
}

pub fn decode_wav_markers(data: &[u8], out: &mut Document) -> bool {
    let size = data.len();
    if size < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return false;
    }
    out.markers.clear();
    out.loop_start = -1;
    out.loop_end = -1;
    let mut any = false;
    parse_markers(data, size, out, out.audio.frames().max(0) as usize, &mut any);
    any
}

/// What FL hands a plugin about a WAV besides its audio.
#[derive(Clone, Default)]
pub struct WavExtras {
    pub marker_starts: Vec<i64>,
    /// Every cue point with its label and region end, sorted by start, clamped to the frames.
    pub cues: Vec<Cue>,
    pub acid_beats: f32,
    /// The entries of FL's "strc" slice list after its first (0 = no list).
    pub slice_markers: i32,
}

#[derive(Clone, Default)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub name: String,
}

pub fn decode_wav_extras(data: &[u8], size: usize, frames: i64) -> WavExtras {
    let mut x = WavExtras::default();
    if size < 12 || frames <= 0 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return x;
    }
    let mut d = Document::new();
    let mut any = false;
    parse_markers(data, size, &mut d, frames as usize, &mut any);
    for m in &d.markers {
        x.marker_starts.push(m.start.min(frames - 1));
        let start = m.start.clamp(0, frames - 1);
        x.cues.push(Cue {
            start,
            end: m.end.clamp(start, frames),
            name: m.name.clone(),
        });
    }
    x.marker_starts.sort_unstable();
    x.cues.sort_by(|a, b| a.start.cmp(&b.start));
    let mut p = 12usize;
    while p + 8 <= size {
        let len = get32a(data, p + 4) as usize;
        let body = p + 8;
        if body + len > size {
            break;
        }
        if &data[p..p + 4] == b"acid" && len >= 16 {
            let beats = get32a(data, body + 12);
            x.acid_beats = if beats > 0 && beats < 65536 { beats as f32 } else { 0.0 };
        }
        if &data[p..p + 4] == b"strc" && len >= 28 {
            let count = get32a(data, body + 4);
            x.slice_markers = if count > 1 && count < 65536 { count as i32 - 1 } else { 0 };
        }
        p = body + len + (len & 1);
    }
    x
}
