//! Port of `src/core/AudioEditTools.h` / `AudioEditTools.cpp`: LYNX's versions of FL Edison's tool forms.
//!
//! The `Envelope` methods themselves are already in [`crate::audio_edit`] (the C++ defines them in this translation
//! unit); this module uses them and ports everything else. All algorithms run off the audio thread and take an
//! optional [`Progress`].
//!
//! Two C++ overloads get distinct Rust names: `mixdownEnvelopes (Document&)` is
//! [`mixdown_document_envelopes`].

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::audio_edit::{
    add_region, change_speed, clamp, copy, declick_in, declick_out, detect_onsets, erase, insert,
    insert_silence, nearest_zero_crossing, normalize, or_all, pitch_shift, silence, sort_markers, time_stretch,
    Audio, Document, EnvPoint, Envelope, Range,
};

const PI: f64 = 3.141592653589793;

/// Progress and cancellation of a long tool.
#[derive(Default)]
pub struct Progress {
    done: AtomicU32,
    cancel: AtomicBool,
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn set(&self, f: f32) {
        self.done.store(f.to_bits(), Ordering::Relaxed);
    }
    pub fn done(&self) -> f32 {
        f32::from_bits(self.done.load(Ordering::Relaxed))
    }
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}
fn db_to_gain(db: f64) -> f64 {
    10.0f64.powf(db / 20.0)
}

/// A small deterministic generator (xorshift32) for the noise tools.
struct Rng {
    s: u32,
}
impl Rng {
    fn new(seed: u32) -> Self {
        Self {
            s: if seed == 0 { 0x9e37_79b9 } else { seed },
        }
    }
    fn next(&mut self) -> u32 {
        self.s ^= self.s << 13;
        self.s ^= self.s >> 17;
        self.s ^= self.s << 5;
        self.s
    }
    fn uniform(&mut self) -> f64 {
        self.next() as f64 / 4294967296.0
    }
    fn bipolar(&mut self) -> f64 {
        self.uniform() * 2.0 - 1.0
    }
}

fn report(p: Option<&Progress>, f: f64) {
    if let Some(p) = p {
        p.set(clamp01(f) as f32);
    }
}
fn stop(p: Option<&Progress>) -> bool {
    p.is_some_and(|p| p.cancelled())
}

// --- shared FFT -------------------------------------------------------------------------------------------------

/// In-place complex FFT of a power-of-two length (inverse without the 1/n scale).
pub fn fft_in_place(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = 2.0 * PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        let wr = angle.cos();
        let wi = angle.sin();
        let mut i = 0;
        while i < n {
            let mut cr = 1.0;
            let mut ci = 0.0;
            for k in 0..len / 2 {
                let a = i + k;
                let b = a + len / 2;
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
            i += len;
        }
        len <<= 1;
    }
}

// --- STFT -------------------------------------------------------------------------------------------------------

fn sqrt_hann(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()).sqrt())
        .collect()
}

/// Overlap-add STFT with a periodic sqrt-Hann window (hop = size / 4). `f` gets each frame's spectrum and may change
/// it; the conjugate mirror is rebuilt.
fn stft_process(
    input: &[f32],
    size: usize,
    mut f: impl FnMut(&mut [f64], &mut [f64], i64),
    progress: Option<&Progress>,
    progress_from: f64,
    progress_span: f64,
) -> Vec<f32> {
    let n = input.len() as i64;
    let hop = size / 4;
    let window = sqrt_hann(size);
    let mut acc = vec![0.0f64; input.len() + 2 * size];
    let mut re = vec![0.0f64; size];
    let mut im = vec![0.0f64; size];
    let frames = (input.len() + size) / hop + 1;
    let half = size / 2;
    for frame in 0..frames as i64 {
        if frame & 63 == 0 {
            if stop(progress) {
                return input.to_vec();
            }
            report(progress, progress_from + progress_span * frame as f64 / frames as f64);
        }
        let first = frame * hop as i64 - size as i64;
        for i in 0..size {
            let k = first + i as i64;
            re[i] = if k >= 0 && k < n { input[k as usize] as f64 } else { 0.0 } * window[i];
            im[i] = 0.0;
        }
        fft_in_place(&mut re, &mut im, false);
        f(&mut re, &mut im, frame);
        for b in 1..half {
            re[size - b] = re[b];
            im[size - b] = -im[b];
        }
        im[0] = 0.0;
        im[half] = 0.0;
        fft_in_place(&mut re, &mut im, true);
        for i in 0..size {
            let k = first + i as i64 + size as i64;
            if k >= 0 && k < acc.len() as i64 {
                acc[k as usize] += re[i] / size as f64 * window[i];
            }
        }
    }
    (0..input.len())
        .map(|i| (acc[i + size] / 2.0) as f32)
        .collect()
}

/// The audio of [from, to) (zeros past the ends), one vector per channel.
fn excerpt(a: &Audio, from: i64, to: i64) -> Vec<Vec<f32>> {
    a.channels
        .iter()
        .map(|ch| {
            let mut v = vec![0.0f32; (to - from).max(0) as usize];
            for i in from.max(0)..to.min(ch.len() as i64) {
                v[(i - from) as usize] = ch[i as usize];
            }
            v
        })
        .collect()
}

fn peak_of(v: &[f32], a: i64, b: i64) -> f32 {
    let mut p = 0.0f32;
    for i in a..b {
        p = p.max(v[i as usize].abs());
    }
    p
}

/// A short raised-cosine fade over [a, b) of every channel (in: 0 -> 1).
fn fade_frames(audio: &mut Audio, a: i64, b: i64, fade_in: bool) {
    let len = b - a;
    if len <= 0 {
        return;
    }
    for ch in &mut audio.channels {
        for i in a..b {
            if i >= ch.len() as i64 {
                break;
            }
            let t = ((i - a) as f64 + 0.5) / len as f64;
            let g = 0.5 - 0.5 * (PI * if fade_in { t } else { 1.0 - t }).cos();
            ch[i as usize] *= g as f32;
        }
    }
}

/// Ramer-Douglas-Peucker on sorted points; keeps first and last.
fn rdp(p: &[EnvPoint], a: usize, b: usize, eps: f64, keep: &mut [bool]) {
    if b <= a + 1 {
        return;
    }
    let mut worst = -1.0;
    let mut at = a;
    for i in a + 1..b {
        let span = p[b].x - p[a].x;
        let t = if span > 0.0 { (p[i].x - p[a].x) / span } else { 0.0 };
        let d = (p[i].y - (p[a].y + (p[b].y - p[a].y) * t)).abs();
        if d > worst {
            worst = d;
            at = i;
        }
    }
    if worst > eps {
        keep[at] = true;
        rdp(p, a, at, eps, keep);
        rdp(p, at, b, eps, keep);
    }
}

/// Samples of an envelope on a uniform grid of n values over x 0..1.
fn sample_envelope(e: &Envelope, n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| e.at(if n > 1 { i as f64 / (n - 1) as f64 } else { 0.0 }))
        .collect()
}

fn from_samples(v: &[f64]) -> Envelope {
    let n = v.len();
    Envelope {
        points: (0..n)
            .map(|i| EnvPoint {
                x: if n > 1 { i as f64 / (n - 1) as f64 } else { 0.0 },
                y: clamp01(v[i]),
                tension: 0.0,
            })
            .collect(),
    }
}

fn decimation_epsilon(threshold: f64) -> f64 {
    let t = clamp01(threshold);
    if t <= 0.0 { -1.0 } else { 0.002 + 0.2 * t * t }
}

// --- envelopes ---------------------------------------------------------------------------------------------------

/// Bends a straight 0..1 segment position by a tension (-1..1).
pub fn tension_curve(t: f64, tension: f32) -> f64 {
    let t = clamp01(t);
    let k = (tension as f64).clamp(-1.0, 1.0);
    if k.abs() < 1.0e-6 {
        return t;
    }
    let e = 1.0 + k.abs() * 4.0;
    if k > 0.0 { t.powf(e) } else { 1.0 - (1.0 - t).powf(e) }
}

/// FL's "Level scaling": y -> centre + (y - centre) * multiply + offset, then the tension bends the result.
pub fn scale_levels(env: &mut Envelope, centre: f64, multiply: f64, offset: f64, tension: f64) {
    for p in &mut env.points {
        let mut y = centre + (p.y - centre) * multiply + offset;
        y = clamp01(y);
        if tension.abs() > 1.0e-6 {
            y = tension_curve(y, -tension as f32); // positive tension lifts the levels (fast start)
        }
        p.y = clamp01(y);
    }
}

pub fn flip_levels(env: &mut Envelope) {
    for p in &mut env.points {
        p.y = 1.0 - p.y;
    }
}

pub fn normalize_levels(env: &mut Envelope) {
    if env.points.is_empty() {
        return;
    }
    let (mut mn, mut mx) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in &env.points {
        mn = mn.min(p.y);
        mx = mx.max(p.y);
    }
    let span = mx - mn;
    for p in &mut env.points {
        p.y = if span > 1.0e-9 { (p.y - mn) / span } else { 1.0 };
    }
}

/// Every segment an S-curve (a mid point with opposite tensions on both halves).
pub fn make_points_smooth(env: &mut Envelope) {
    if env.points.len() < 2 {
        return;
    }
    let mut out = vec![env.points[0]];
    for i in 1..env.points.len() {
        let a = env.points[i - 1];
        let b = env.points[i];
        let rising = b.y >= a.y;
        out.push(EnvPoint {
            x: (a.x + b.x) * 0.5,
            y: (a.y + b.y) * 0.5,
            tension: if rising { 0.5 } else { -0.5 },
        });
        out.push(EnvPoint {
            x: b.x,
            y: b.y,
            tension: if rising { -0.5 } else { 0.5 },
        });
    }
    env.points = out;
}

/// Removes points that a straight line through their neighbours explains within `threshold`.
pub fn decimate_points(env: &mut Envelope, threshold: f64) {
    let eps = decimation_epsilon(threshold);
    if eps < 0.0 || env.points.len() < 3 {
        return;
    }
    let mut keep = vec![false; env.points.len()];
    keep[0] = true;
    *keep.last_mut().unwrap() = true;
    let last = env.points.len() - 1;
    rdp(&env.points, 0, last, eps, &mut keep);
    env.points = env
        .points
        .iter()
        .enumerate()
        .filter(|(i, _)| keep[*i])
        .map(|(_, p)| *p)
        .collect();
}

/// Smooth up: limits how fast the envelope may rise (attack) and fall (release), then decimates.
pub fn smooth_up(env: &mut Envelope, attack: f64, release: f64, attack_slope: f64, release_slope: f64, offset: f64, decimation: f64) {
    if env.points.is_empty() {
        return;
    }
    const N: usize = 2048;
    let v = sample_envelope(env, N);
    // the largest rise / fall per grid step: a time of 1 = a quarter of the envelope's length for a full swing
    let rate = |t: f64| 1.0 / (clamp01(t) * N as f64 * 0.25).max(1.0);
    let (up, down) = (rate(attack), rate(release));
    let mut out = vec![0.0f64; N];
    out[0] = v[0];
    for i in 1..N {
        let prev = out[i - 1];
        let target = v[i];
        out[i] = if target > prev { target.min(prev + up) } else { target.max(prev - down) };
    }
    // offset: move in time
    let shift = (offset.clamp(-1.0, 1.0) * N as f64 * 0.25).round() as i64;
    if shift != 0 {
        let mut moved = vec![0.0f64; N];
        for i in 0..N {
            moved[i] = out[(i as i64 - shift).clamp(0, N as i64 - 1) as usize];
        }
        out = moved;
    }
    let mut e = from_samples(&out);
    decimate_points(&mut e, decimation.max(0.05));
    // the slopes bend the rising and the falling segments (0.5 = straight)
    for i in 1..e.points.len() {
        let rising = e.points[i].y > e.points[i - 1].y;
        e.points[i].tension = (((if rising { attack_slope } else { release_slope }) - 0.5) * 2.0) as f32;
    }
    *env = e;
}

/// Filter: convolves the envelope with `impulse` (its shape over -width..+width), then decimates.
pub fn filter_envelope(env: &mut Envelope, impulse: &Envelope, width: f64, offset: f64, decimation: f64) {
    if env.points.is_empty() {
        return;
    }
    const N: usize = 1024;
    let v = sample_envelope(env, N);
    let half = 1.max((clamp01(width) * N as f64 * 0.25).round() as i64);
    let mut kernel = vec![0.0f64; (2 * half + 1) as usize];
    let mut sum = 0.0;
    for k in -half..=half {
        let x = (k + half) as f64 / (2 * half) as f64;
        let w = if impulse.points.is_empty() {
            0.5 + 0.5 * (PI * k as f64 / (half + 1) as f64).cos()
        } else {
            impulse.at(x).max(0.0)
        };
        kernel[(k + half) as usize] = w;
        sum += w;
    }
    if sum <= 1.0e-12 {
        return;
    }
    let shift = (offset.clamp(-1.0, 1.0) * N as f64 * 0.25).round() as i64;
    let mut out = vec![0.0f64; N];
    for i in 0..N {
        let mut acc = 0.0;
        for k in -half..=half {
            acc += v[(i as i64 - shift - k).clamp(0, N as i64 - 1) as usize] * kernel[(k + half) as usize];
        }
        out[i] = acc / sum;
    }
    let mut e = from_samples(&out);
    decimate_points(&mut e, decimation.max(0.02));
    *env = e;
}

#[derive(Clone, Default)]
pub struct SequenceSettings {
    pub levels: Vec<f32>,
    pub breaks: Vec<bool>,
    pub steps_per_unit: i32,
    pub ping_pong: bool,
    pub swing: f64,
    pub attack: f64,
    pub decay: f64,
    pub sustain: f64,
    pub gate: f64,
}

impl SequenceSettings {
    pub fn new() -> Self {
        Self {
            levels: Vec::new(),
            breaks: Vec::new(),
            steps_per_unit: 2,
            ping_pong: false,
            swing: 0.0,
            attack: 0.0,
            decay: 0.5,
            sustain: 0.8,
            gate: 0.55,
        }
    }
}

/// `beats` = the envelope's length in beats.
pub fn create_sequence(s: &SequenceSettings, beats: f64) -> Envelope {
    let mut e = Envelope::default();
    let steps = 1.max((beats * s.steps_per_unit.max(1) as f64).round() as i32);
    let pattern = s.levels.len().max(1);
    let step_length = 1.0 / steps as f64;
    let level = |i: i32| -> f64 {
        let mut k = i as usize % if s.ping_pong && pattern > 1 { 2 * pattern - 2 } else { pattern };
        if k >= pattern {
            k = 2 * pattern - 2 - k;
        }
        let silent = k < s.breaks.len() && s.breaks[k];
        if silent {
            0.0
        } else {
            clamp01(if k < s.levels.len() { s.levels[k] as f64 } else { 1.0 })
        }
    };
    e.points.push(EnvPoint { x: 0.0, y: 0.0, tension: 0.0 });
    for i in 0..steps {
        let l = level(i);
        let mut start = i as f64 * step_length;
        if i % 2 == 1 {
            start += clamp01(s.swing) * 0.5 * step_length;
        }
        let gate = s.gate.clamp(0.1, 1.0) * step_length * if i % 2 == 1 { 1.0 - clamp01(s.swing) * 0.5 } else { 1.0 };
        let att = s.attack.clamp(0.0, 0.9) * gate;
        let dec = s.decay.clamp(0.0, 0.9) * (gate - att);
        let end = 1.0f64.min(start + gate);
        if l <= 0.0 {
            continue;
        }
        e.points.push(EnvPoint { x: start, y: 0.0, tension: 0.0 });
        e.points.push(EnvPoint { x: start + att, y: l, tension: 0.0 });
        e.points.push(EnvPoint { x: start + att + dec, y: l * clamp01(s.sustain), tension: -0.4 });
        e.points.push(EnvPoint { x: end, y: l * clamp01(s.sustain), tension: 0.0 });
        e.points.push(EnvPoint { x: 1.0f64.min(end + 1.0e-4), y: 0.0, tension: 0.0 });
    }
    e.points.push(EnvPoint { x: 1.0, y: 0.0, tension: 0.0 });
    e.sort();
    e
}

// --- amp envelopes -----------------------------------------------------------------------------------------------

/// Volume y -> gain: 0 .. 1 (0.5) .. 2 (1.0) in amplitude.
pub fn envelope_gain(y: f64) -> f32 {
    let y = clamp01(y);
    (4.0 * y * y) as f32
}

/// Applies the envelopes (the empty ones are skipped) to the whole audio.
pub fn mixdown_envelopes(doc: &mut Document, volume: &Envelope, panning: &Envelope, separation: &Envelope) {
    let n = doc.audio.frames();
    if n == 0 {
        return;
    }
    let stereo = doc.audio.num_channels() > 1;
    for i in 0..n {
        let x = if n > 1 { i as f64 / (n - 1) as f64 } else { 0.0 };
        let g = if volume.points.is_empty() { 1.0f32 } else { envelope_gain(volume.at(x)) };
        if !stereo {
            doc.audio.channels[0][i as usize] *= g;
            continue;
        }
        let mut l = doc.audio.channels[0][i as usize];
        let mut r = doc.audio.channels[1][i as usize];
        if !separation.points.is_empty() {
            let sep = (separation.at(x) * 2.0 - 1.0) as f32; // -1 merged .. 1 wide
            let mid = (l + r) * 0.5;
            let side = (l - r) * 0.5 * (1.0 + sep);
            l = mid + side;
            r = mid - side;
        }
        if !panning.points.is_empty() {
            let p = (panning.at(x) * 2.0 - 1.0) as f32;
            l *= (1.0f32 - p).min(1.0);
            r *= (1.0f32 + p).min(1.0);
        }
        doc.audio.channels[0][i as usize] = l * g;
        doc.audio.channels[1][i as usize] = r * g;
    }
}

/// The document's own envelopes applied (then removed) - Edison's "Mixdown amp envelopes".
pub fn mixdown_document_envelopes(doc: &mut Document) {
    if !has_envelopes(doc) {
        return;
    }
    let (v, p, s) = (doc.volume_envelope.clone(), doc.pan_envelope.clone(), doc.separation_envelope.clone());
    mixdown_envelopes(doc, &v, &p, &s);
    doc.volume_envelope = Envelope::default();
    doc.pan_envelope = Envelope::default();
    doc.separation_envelope = Envelope::default();
}

pub fn has_envelopes(doc: &Document) -> bool {
    !doc.volume_envelope.points.is_empty()
        || !doc.pan_envelope.points.is_empty()
        || !doc.separation_envelope.points.is_empty()
}

/// Keeps the envelopes on the same audio when [edited.start, edited.end) of `old_frames` became `new_length` frames.
pub fn remap_envelopes(doc: &mut Document, old_frames: i64, edited: Range, new_length: i64) {
    let new_frames = doc.audio.frames();
    if old_frames <= 1 || new_frames <= 1 || (old_frames == new_frames && edited.length() == new_length) {
        return;
    }
    for env in [
        &mut doc.volume_envelope,
        &mut doc.pan_envelope,
        &mut doc.separation_envelope,
        &mut doc.mix_envelope,
        &mut doc.scratch_envelope,
    ] {
        if env.points.is_empty() {
            continue;
        }
        let mut kept = Vec::new();
        for mut p in std::mem::take(&mut env.points) {
            let f = p.x * (old_frames - 1) as f64;
            let g = if f <= edited.start as f64 {
                f
            } else if f >= edited.end as f64 {
                f + (new_length - edited.length()) as f64
            } else if new_length <= 0 {
                continue; // the audio under the point was deleted
            } else {
                edited.start as f64
                    + (f - edited.start as f64) * new_length as f64 / edited.length().max(1) as f64
            };
            p.x = clamp01(g / (new_frames - 1) as f64);
            kept.push(p);
        }
        env.points = kept;
        env.sort();
    }
}

/// Points at the selection's edges (keeping the current values there) - "Add points at selection".
pub fn add_points_at(env: &mut Envelope, xs: &[f64]) {
    let add: Vec<(f64, f64)> = xs
        .iter()
        .map(|&x| (clamp01(x), if env.points.is_empty() { 0.5 } else { env.at(x) }))
        .collect();
    for (x, y) in add {
        let exists = env.points.iter().any(|p| (p.x - x).abs() < 1.0e-9);
        if !exists {
            env.insert(x, y, 0.0);
        }
    }
}

// --- amp ---------------------------------------------------------------------------------------------------------

#[derive(Clone)]
pub struct AmpSettings {
    pub volume: f64,
    pub left: f64,
    pub right: f64,
    pub pan: f64,
    pub circular_law: bool,
    pub stereo_separation: f64,
}

impl Default for AmpSettings {
    fn default() -> Self {
        Self {
            volume: 1.0,
            left: 1.0,
            right: 1.0,
            pan: 0.0,
            circular_law: true,
            stereo_separation: 0.0,
        }
    }
}

pub fn amp_tool(doc: &mut Document, r: Range, s: &AmpSettings) {
    let r = or_all(doc, r);
    if r.empty() {
        return;
    }
    if doc.audio.num_channels() < 2 {
        let g = (s.volume * (s.left + s.right) * 0.5) as f32;
        for i in r.start..r.end {
            doc.audio.channels[0][i as usize] *= g;
        }
        return;
    }
    let p = s.pan.clamp(-1.0, 1.0);
    let (pl, pr) = if s.circular_law {
        // constant power, normalised so the centre is unity and the far side keeps full level
        let theta = (p + 1.0) * PI / 4.0;
        ((2.0f64.sqrt() * theta.cos()).min(1.0), (2.0f64.sqrt() * theta.sin()).min(1.0))
    } else {
        ((1.0 - p).min(1.0), (1.0 + p).min(1.0))
    };
    let gl = (s.volume * s.left * pl) as f32;
    let gr = (s.volume * s.right * pr) as f32;
    let widen = (1.0 + s.stereo_separation.clamp(-1.0, 1.0)) as f32;
    for i in r.start..r.end {
        let mut l = doc.audio.channels[0][i as usize];
        let mut rr = doc.audio.channels[1][i as usize];
        if widen != 1.0 {
            let mid = (l + rr) * 0.5;
            let side = (l - rr) * 0.5 * widen;
            l = mid + side;
            rr = mid - side;
        }
        doc.audio.channels[0][i as usize] = l * gl;
        doc.audio.channels[1][i as usize] = rr * gr;
    }
}

/// Lossy normalize: turns the phase of the selection and normalizes. Returns how much lower the peak got.
pub fn lossy_normalize(doc: &mut Document, r: Range, max_seconds: f64) -> f32 {
    let r = or_all(doc, r);
    if r.empty() || doc.audio.channels.is_empty() {
        return 1.0;
    }
    let mut before = 0.0f32;
    for ch in &doc.audio.channels {
        before = before.max(peak_of(ch, r.start, r.end));
    }
    if before <= 1.0e-9 {
        return 1.0;
    }
    let len = (r.end - r.start) as usize;
    if len as f64 <= max_seconds * doc.audio.sample_rate {
        let mut n = 1usize;
        while n < len * 2 {
            n <<= 1;
        }
        let mut hil: Vec<Vec<f64>> = Vec::new();
        for ch in &doc.audio.channels {
            let mut re = vec![0.0f64; n];
            let mut im = vec![0.0f64; n];
            for i in 0..len {
                re[i] = ch[r.start as usize + i] as f64;
            }
            fft_in_place(&mut re, &mut im, false);
            // the Hilbert transform: -j on positive frequencies, +j on negative ones, 0 at DC and Nyquist
            for k in 1..n / 2 {
                std::mem::swap(&mut re[k], &mut im[k]);
                im[k] = -im[k];
                let (rk, ik) = (re[n - k], im[n - k]);
                re[n - k] = -ik;
                im[n - k] = rk;
            }
            re[0] = 0.0;
            im[0] = 0.0;
            re[n / 2] = 0.0;
            im[n / 2] = 0.0;
            fft_in_place(&mut re, &mut im, true);
            for v in &mut re {
                *v /= n as f64;
            }
            re.truncate(len);
            hil.push(re);
        }
        let mut best_peak = before as f64;
        let mut best_angle = 0.0;
        for k in 1..250 {
            let t = k as f64 * 2.0 * PI / 250.0;
            let (c, s) = (t.cos(), t.sin());
            let mut pk = 0.0;
            for chn in 0..doc.audio.channels.len() {
                if pk >= best_peak {
                    break;
                }
                for i in 0..len {
                    pk = pk.max((doc.audio.channels[chn][r.start as usize + i] as f64 * c + hil[chn][i] * s).abs());
                }
            }
            if pk < best_peak {
                best_peak = pk;
                best_angle = t;
            }
        }
        if best_angle != 0.0 {
            let (c, s) = (best_angle.cos(), best_angle.sin());
            for chn in 0..doc.audio.channels.len() {
                for i in 0..len {
                    let v = doc.audio.channels[chn][r.start as usize + i] as f64;
                    doc.audio.channels[chn][r.start as usize + i] = (v * c + hil[chn][i] * s) as f32;
                }
            }
        }
    }
    let mut after = 0.0f32;
    for ch in &doc.audio.channels {
        after = after.max(peak_of(ch, r.start, r.end));
    }
    if after <= 1.0e-9 {
        return 1.0;
    }
    let gain = 1.0 / after;
    for ch in &mut doc.audio.channels {
        for i in r.start..r.end {
            ch[i as usize] = (ch[i as usize] * gain).clamp(-1.0, 1.0);
        }
    }
    before / after
}

/// Stereo audio whose channels are the same becomes mono.
pub fn mono_if_mono(doc: &mut Document, tolerance: f32) -> bool {
    if doc.audio.num_channels() < 2 {
        return false;
    }
    for i in 0..doc.audio.frames() {
        if (doc.audio.channels[0][i as usize] - doc.audio.channels[1][i as usize]).abs() > tolerance {
            return false;
        }
    }
    doc.audio.channels.truncate(1);
    true
}

/// White noise at `level` (peak, linear) over the range (an empty range: inserted at r.start, `frames_if_empty` long).
pub fn generate_noise(doc: &mut Document, r: Range, level: f32, seed: u32, frames_if_empty: i64) {
    let mut rng = Rng::new(seed);
    if doc.audio.channels.is_empty() {
        doc.audio = silence(2, if doc.audio.sample_rate > 0.0 { doc.audio.sample_rate } else { 44100.0 }, 0);
    }
    let mut r = clamp(doc, r);
    if r.empty() && frames_if_empty <= 0 {
        r = Range::new(0, doc.audio.frames()); // no selection: all of it
    } else if r.empty() {
        insert_silence(doc, r.start, frames_if_empty);
        r = Range::new(r.start, r.start + frames_if_empty);
    }
    for ch in &mut doc.audio.channels {
        for i in r.start..r.end {
            ch[i as usize] = rng.bipolar() as f32 * level;
        }
    }
}

// --- noise gating ------------------------------------------------------------------------------------------------

/// The threshold heard in the range (its peak level, linear).
pub fn acquire_noise_threshold(audio: &Audio, r: Range) -> f32 {
    let mut start = r.start.clamp(0, audio.frames());
    let end = r.end.clamp(start, audio.frames());
    let mut p = 0.0f32;
    if end <= start {
        start = 0;
        let end = audio.frames();
        for ch in &audio.channels {
            p = p.max(peak_of(ch, start, end));
        }
        return p;
    }
    for ch in &audio.channels {
        p = p.max(peak_of(ch, start, end));
    }
    p
}

/// Parts (of at least `min_silence` seconds) below the threshold. Frames [start, end) per part.
pub fn quiet_parts(audio: &Audio, r: Range, threshold: f32, min_silence: f64) -> Vec<Range> {
    let mut parts = Vec::new();
    if audio.empty() {
        return parts;
    }
    let mut r = if r.empty() { Range::new(0, audio.frames()) } else { r };
    r.start = r.start.clamp(0, audio.frames());
    r.end = r.end.clamp(r.start, audio.frames());
    let window = 16.max((audio.sample_rate * 0.005) as i64);
    let min_frames = (min_silence * audio.sample_rate) as i64;
    let mut run_start: i64 = -1;
    let mut w = r.start;
    while w < r.end {
        let e = r.end.min(w + window);
        let mut p = 0.0f32;
        for ch in &audio.channels {
            p = p.max(peak_of(ch, w, e));
        }
        if p <= threshold {
            if run_start < 0 {
                run_start = w;
            }
        } else if run_start >= 0 {
            if w - run_start >= min_frames {
                parts.push(Range::new(run_start, w));
            }
            run_start = -1;
        }
        w += window;
    }
    if run_start >= 0 && r.end - run_start >= min_frames {
        parts.push(Range::new(run_start, r.end));
    }
    parts
}

/// Gate noise: silences the quiet parts (short fades at their edges).
pub fn gate_noise(doc: &mut Document, r: Range, threshold: f32) -> i32 {
    let r = or_all(doc, r);
    let parts = quiet_parts(&doc.audio, r, threshold, 0.05);
    let fade = (doc.audio.sample_rate * 0.003) as i64;
    for p in &parts {
        // fade out into the quiet part, silence, fade back in
        let (a, b) = (p.start, p.end);
        let fa = fade.min((b - a) / 3);
        let fb = fa;
        fade_frames(&mut doc.audio, a, a + fa, false);
        for ch in &mut doc.audio.channels {
            for v in &mut ch[(a + fa) as usize..(b - fb) as usize] {
                *v = 0.0;
            }
        }
        fade_frames(&mut doc.audio, b - fb, b, true);
    }
    parts.len() as i32
}

/// Trim side noise: removes the quiet start and end of the range.
pub fn trim_side_noise(doc: &mut Document, r: Range, threshold: f32) {
    let r = or_all(doc, r);
    if r.empty() {
        return;
    }
    let parts = quiet_parts(&doc.audio, r, threshold, 0.0);
    if let Some(back) = parts.last() {
        if back.end == r.end {
            erase(doc, *back);
        }
    }
    if let Some(front) = parts.first() {
        if front.start == r.start && !(parts.len() == 1 && front.end == r.end) {
            erase(doc, *front);
        }
    }
}

/// Trim all noise & slice up: removes every quiet part and marks each remaining piece as a region.
pub fn trim_noise_and_slice(doc: &mut Document, r: Range, threshold: f32) -> i32 {
    let r = or_all(doc, r);
    if r.empty() {
        return 0;
    }
    let pad = (doc.audio.sample_rate * 0.005) as i64;
    let parts = quiet_parts(&doc.audio, r, threshold, 0.05);
    // keep a little of each quiet part next to the sound (the attack's lead-in and the release)
    let mut cuts = Vec::new();
    for mut p in parts {
        if p.start > r.start {
            p.start += pad;
        }
        if p.end < r.end {
            p.end -= pad;
        }
        if p.end > p.start {
            cuts.push(p);
        }
    }
    // the remaining pieces, at their positions after the cuts
    let mut moved = Vec::new();
    let mut pos = r.start;
    let mut shift = 0;
    for c in &cuts {
        if c.start > pos {
            moved.push(Range::new(pos - shift, c.start - shift));
        }
        shift += c.end - c.start;
        pos = c.end;
    }
    if pos < r.end {
        moved.push(Range::new(pos - shift, r.end - shift));
    }
    for c in cuts.iter().rev() {
        erase(doc, *c);
    }
    let mut n = 0;
    for m in &moved {
        fade_frames(&mut doc.audio, m.start, m.end.min(m.start + pad / 2), true);
        fade_frames(&mut doc.audio, m.start.max(m.end - pad), m.end, false);
        n += 1;
        add_region(doc, *m, &format!("Slice {n}"));
    }
    n
}

// --- regions ----------------------------------------------------------------------------------------------------

pub fn normalize_regions(doc: &mut Document) -> i32 {
    let markers = doc.markers.clone();
    let mut n = 0;
    for m in markers {
        if m.is_region() {
            normalize(doc, Range::new(m.start, m.end), 0.0);
            n += 1;
        }
    }
    n
}

pub fn declick_regions(doc: &mut Document, fade_in: bool, fade_out: bool) -> i32 {
    let markers = doc.markers.clone();
    let mut n = 0;
    for m in markers {
        if m.is_region() {
            if fade_in {
                declick_in(doc, Range::new(m.start, m.end));
            }
            if fade_out {
                declick_out(doc, Range::new(m.start, m.end));
            }
            n += 1;
        }
    }
    n
}

/// "Perfect all regions": each region's edges snap to zero crossings, then declick in and out.
pub fn perfect_regions(doc: &mut Document) -> i32 {
    let radius = (doc.audio.sample_rate * 0.01) as i64;
    for m in &mut doc.markers {
        if m.is_region() {
            let s = nearest_zero_crossing(&doc.audio, m.start, radius);
            let e = nearest_zero_crossing(&doc.audio, m.end, radius);
            if e > s {
                m.start = s;
                m.end = e;
            }
        }
    }
    sort_markers(doc);
    declick_regions(doc, true, true)
}

// --- spectral ---------------------------------------------------------------------------------------------------

/// Frequency axis of the curve editors: x 0..1 -> Hz. `freq_scale` 0..1 blends linear (0) and logarithmic (1).
pub fn curve_frequency(x: f64, freq_scale: f64, sample_rate: f64) -> f64 {
    let nyquist = sample_rate * 0.5;
    let x = clamp01(x);
    let lin = x * nyquist;
    let lo = 20.0;
    let log = lo * (nyquist / lo).powf(x) - lo * (1.0 - x); // reaches 0 at x = 0
    let s = clamp01(freq_scale);
    (lin * (1.0 - s) + log * s).max(0.0)
}

pub fn curve_position(hz: f64, freq_scale: f64, sample_rate: f64) -> f64 {
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..48 {
        let mid = 0.5 * (lo + hi);
        if curve_frequency(mid, freq_scale, sample_rate) < hz {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// gain y -> linear gain of the EQ curve.
pub fn eq_gain(y: f64) -> f64 {
    let y = clamp01(y);
    if y >= 0.5 {
        db_to_gain((y - 0.5) * 2.0 * 18.0)
    } else {
        4.0 * y * y
    }
}

#[derive(Clone, Default)]
pub struct EqSettings {
    pub gain: Envelope,
    pub freq_scale: f64,
    pub smooth: bool,
    pub mix: f64,
    pub phase: Envelope,
}

impl EqSettings {
    pub fn new() -> Self {
        Self {
            gain: Envelope::default(),
            freq_scale: 1.0,
            smooth: true,
            mix: 1.0,
            phase: Envelope::default(),
        }
    }
}

// per-bin gains of an EQ curve for an FFT of `size`
fn curve_gains(curve: &Envelope, freq_scale: f64, sample_rate: f64, size: usize, smooth: bool) -> Vec<f64> {
    let bins = size / 2 + 1;
    let mut g: Vec<f64> = (0..bins)
        .map(|b| {
            let hz = b as f64 * sample_rate / size as f64;
            eq_gain(if curve.points.is_empty() {
                0.5
            } else {
                curve.at(curve_position(hz, freq_scale, sample_rate))
            })
        })
        .collect();
    if smooth {
        // a 1/6-octave running average in dB (fewer sharp steps -> less ringing)
        let db: Vec<f64> = g.iter().map(|&v| 20.0 * v.max(1.0e-6).log10()).collect();
        let mut out = vec![0.0f64; bins];
        for b in 0..bins {
            let w = 1.max((b as f64 * (2.0f64.powf(1.0 / 12.0) - 1.0)).round() as i64);
            let mut acc = 0.0;
            let mut n = 0;
            for k in (b as i64 - w).max(0)..=(b as i64 + w).min(bins as i64 - 1) {
                acc += db[k as usize];
                n += 1;
            }
            out[b] = if g[b] <= 1.0e-6 { 0.0 } else { db_to_gain(acc / n as f64) };
        }
        g = out;
    }
    g
}

fn apply_gains(
    doc: &mut Document,
    r: Range,
    gains: &[f64],
    size: usize,
    mix: f64,
    progress: Option<&Progress>,
    phases: Option<&[f64]>,
) {
    // a little context on both sides so the edges are processed like the middle
    let from = r.start - size as i64;
    let to = r.end + size as i64;
    let parts = excerpt(&doc.audio, from, to);
    let channels = parts.len();
    for c in 0..channels {
        let out = stft_process(
            &parts[c],
            size,
            |re, im, _| {
                for b in 0..=size / 2 {
                    re[b] *= gains[b];
                    im[b] *= gains[b];
                    if let Some(phases) = phases {
                        if b > 0 && b < size / 2 {
                            let ph = phases[b];
                            let (cr, ci) = (ph.cos(), ph.sin());
                            let (x, y) = (re[b], im[b]);
                            re[b] = x * cr - y * ci;
                            im[b] = x * ci + y * cr;
                        }
                    }
                }
            },
            progress,
            c as f64 / channels as f64,
            1.0 / channels as f64,
        );
        if stop(progress) {
            return;
        }
        let ch = &mut doc.audio.channels[c];
        for i in r.start..r.end {
            let dry = ch[i as usize] as f64;
            ch[i as usize] = (dry * (1.0 - mix) + out[(i - from) as usize] as f64 * mix) as f32;
        }
    }
}

pub fn equalize(doc: &mut Document, r: Range, s: &EqSettings, progress: Option<&Progress>) {
    let r = or_all(doc, r);
    if r.empty() {
        return;
    }
    const SIZE: usize = 8192;
    let gains = curve_gains(&s.gain, s.freq_scale, doc.audio.sample_rate, SIZE, s.smooth);
    let phases: Option<Vec<f64>> = if s.phase.points.is_empty() {
        None
    } else {
        Some(
            (0..=SIZE / 2)
                .map(|b| {
                    (clamp01(s.phase.at(curve_position(
                        b as f64 * doc.audio.sample_rate / SIZE as f64,
                        s.freq_scale,
                        doc.audio.sample_rate,
                    ))) - 0.5)
                        * 2.0
                        * PI
                })
                .collect(),
        )
    };
    apply_gains(doc, r, &gains, SIZE, clamp01(s.mix), progress, phases.as_deref());
    report(progress, 1.0);
}

// --- paste mix (envelope / spectral), scratch ----------------------------------------------------------------------

// the clipboard in the document's format at `at`, the document lengthened when the clipboard goes past its end
fn clip_at(doc: &mut Document, at: i64, clip: &Audio) -> Document {
    let mut c = Document::new();
    c.audio = silence(doc.audio.num_channels().max(1) as i32, doc.audio.sample_rate, 0);
    insert(&mut c, 0, clip);
    let at = at.clamp(0, doc.audio.frames());
    if at + c.audio.frames() > doc.audio.frames() {
        insert_silence(doc, doc.audio.frames(), at + c.audio.frames() - doc.audio.frames());
    }
    c
}

/// Paste mix (envelope): returns the range the clipboard covers.
pub fn paste_mix_envelope(doc: &mut Document, at: i64, clip: &Audio, mix: &Envelope) -> Range {
    if clip.empty() || doc.audio.channels.is_empty() {
        return Range::default();
    }
    let original_frames = doc.audio.frames().max(1);
    let at = at.clamp(0, doc.audio.frames());
    let c = clip_at(doc, at, clip);
    let n = doc.audio.frames();
    // every frame: clip * e + original * (1 - e), e = the mix envelope over the original length
    for i in 0..n {
        let e = clamp01(if mix.points.is_empty() {
            0.5
        } else {
            mix.at(1.0f64.min(i as f64 / (original_frames - 1).max(1) as f64))
        }) as f32;
        for ch in 0..doc.audio.channels.len() {
            let j = i - at;
            let src = if j >= 0 && j < c.audio.frames() {
                c.audio.channels[ch][j as usize]
            } else {
                0.0
            };
            let v = &mut doc.audio.channels[ch][i as usize];
            *v = src * e + *v * (1.0 - e);
        }
    }
    Range::new(at, at + c.audio.frames())
}

/// Scratch (envelope): the envelope is the play position for each moment, like a record moved by hand.
pub fn scratch(doc: &mut Document, position: &Envelope, progress: Option<&Progress>) {
    let n = doc.audio.frames();
    if n < 2 || position.points.is_empty() {
        return;
    }
    let last = (n - 1) as f64;
    let pos: Vec<f64> = (0..n)
        .map(|i| position.at(i as f64 / last).clamp(0.0, 1.0) * last)
        .collect();
    for c in 0..doc.audio.channels.len() {
        if stop(progress) {
            return;
        }
        let src = doc.audio.channels[c].clone();
        let mut integral = vec![0.0f64; n as usize]; // integral[k] = the trapezoid area from 0 to k
        for i in 1..n {
            integral[i as usize] = integral[i as usize - 1] + 0.5 * (src[i as usize - 1] as f64 + src[i as usize] as f64);
        }
        let at = |x: f64| -> f64 {
            let k = (x as i64).min(n - 2);
            let f = x - k as f64;
            src[k as usize] as f64 * (1.0 - f) + src[k as usize + 1] as f64 * f
        };
        let area = |x: f64| -> f64 {
            let x = x.clamp(0.0, last);
            let k = (x as i64).min(n - 2);
            let f = x - k as f64;
            let a0 = src[k as usize] as f64;
            let a1 = src[k as usize + 1] as f64;
            integral[k as usize] + f * (a0 + 0.5 * f * (a1 - a0))
        };
        let out = &mut doc.audio.channels[c];
        for i in 0..n {
            let x = pos[i as usize];
            let prev = if i > 0 { pos[i as usize - 1] } else { x };
            let span = (x - prev).abs();
            out[i as usize] = if span > 1.0 {
                ((area(x + span / 2.0) - area(x - span / 2.0)) / span) as f32
            } else {
                at(x) as f32
            };
        }
        report(progress, (c + 1) as f64 / doc.audio.channels.len() as f64);
    }
}

/// Paste mix (spectral): per frequency, the curve's y says how much of the clipboard and of the original is heard.
pub fn paste_mix_spectral(
    doc: &mut Document,
    at: i64,
    clip: &Audio,
    mix: &Envelope,
    freq_scale: f64,
    progress: Option<&Progress>,
) -> Range {
    if clip.empty() || doc.audio.channels.is_empty() {
        return Range::default();
    }
    let at = at.clamp(0, doc.audio.frames());
    let mut c = clip_at(doc, at, clip);
    let r = Range::new(at, at + c.audio.frames());
    const SIZE: usize = 4096;
    let bins = SIZE / 2 + 1;
    let mut w = vec![0.0f64; bins];
    let mut rest = vec![0.0f64; bins];
    for b in 0..bins {
        let hz = b as f64 * doc.audio.sample_rate / SIZE as f64;
        w[b] = clamp01(if mix.points.is_empty() {
            0.5
        } else {
            mix.at(curve_position(hz, freq_scale, doc.audio.sample_rate))
        });
        rest[b] = 1.0 - w[b];
    }
    let clip_frames = c.audio.frames();
    apply_gains(&mut c, Range::new(0, clip_frames), &w, SIZE, 1.0, None, None);
    report(progress, 0.5);
    if stop(progress) {
        return Range::default();
    }
    apply_gains(doc, r, &rest, SIZE, 1.0, None, None);
    for ch in 0..doc.audio.channels.len() {
        for i in 0..c.audio.frames() {
            doc.audio.channels[ch][(at + i) as usize] += c.audio.channels[ch][i as usize];
        }
    }
    report(progress, 1.0);
    r
}

/// "Filter unharmonics": an EQ curve that keeps only the harmonics of `fundamental_hz`.
pub fn unharmonics_curve(fundamental_hz: f64, width: i32, freq_scale: f64, sample_rate: f64) -> Envelope {
    let mut e = Envelope::default();
    if fundamental_hz <= 0.0 {
        return Envelope::flat(0.5);
    }
    let widths = [0.06, 0.12, 0.25]; // of the harmonic spacing
    let w = widths[width.clamp(0, 2) as usize];
    let nyquist = sample_rate * 0.5;
    e.points.push(EnvPoint { x: 0.0, y: 0.0, tension: 0.0 });
    let mut h = fundamental_hz;
    while h < nyquist {
        let a = curve_position(h - fundamental_hz * w, freq_scale, sample_rate);
        let m = curve_position(h, freq_scale, sample_rate);
        let b = curve_position(h + fundamental_hz * w, freq_scale, sample_rate);
        e.points.push(EnvPoint { x: a, y: 0.0, tension: 0.0 });
        e.points.push(EnvPoint { x: m, y: 0.5, tension: 0.0 });
        e.points.push(EnvPoint { x: b, y: 0.0, tension: 0.0 });
        h += fundamental_hz;
    }
    e.points.push(EnvPoint { x: 1.0, y: 0.0, tension: 0.0 });
    e.sort();
    e
}

// --- blur ---------------------------------------------------------------------------------------------------------

#[derive(Clone)]
pub struct BlurSettings {
    pub amount: f64,
    pub offset: f64,
    pub use_outside: bool,
    pub mix: f64,
    pub impulse: Envelope,
}

impl Default for BlurSettings {
    fn default() -> Self {
        Self {
            amount: 0.5,
            offset: 0.0,
            use_outside: true,
            mix: 1.0,
            impulse: Envelope::default(),
        }
    }
}

/// Each bin's magnitude smeared over time with the impulse shape; phases keep advancing with a little randomness.
pub fn blur(doc: &mut Document, r: Range, s: &BlurSettings, progress: Option<&Progress>) {
    let r = or_all(doc, r);
    if r.empty() {
        return;
    }
    const SIZE: usize = 2048;
    let hop = SIZE / 4;
    let sr = doc.audio.sample_rate;
    let length_sec = 0.02 + 1.98 * clamp01(s.amount);
    let taps = 1.max((length_sec * sr / hop as f64).round() as i32);
    let shift = (s.offset.clamp(-1.0, 1.0) * taps as f64).round() as i32;
    let mut kernel = vec![0.0f64; taps as usize];
    let mut sum = 0.0;
    for k in 0..taps {
        let x = if taps > 1 { k as f64 / (taps - 1) as f64 } else { 0.5 };
        let w = if s.impulse.points.is_empty() {
            0.5 - 0.5 * (2.0 * PI * x).cos()
        } else {
            s.impulse.at(x).max(0.0)
        };
        kernel[k as usize] = w;
        sum += w;
    }
    if sum <= 1.0e-12 {
        return;
    }
    for k in &mut kernel {
        *k /= sum;
    }
    let context = taps as i64 * hop as i64 + SIZE as i64;
    let from = if s.use_outside { r.start - context } else { r.start };
    let to = if s.use_outside { r.end + context } else { r.end };
    let parts = excerpt(&doc.audio, from, to);
    let channels = parts.len();
    let bins = SIZE / 2 + 1;
    let mut rng = Rng::new(12345);
    for c in 0..channels {
        // pass 1: magnitudes per frame
        let mut mags: Vec<Vec<f32>> = Vec::new();
        stft_process(
            &parts[c],
            SIZE,
            |re, im, _| {
                let mut m = vec![0.0f32; bins];
                for b in 0..bins {
                    m[b] = re[b].hypot(im[b]) as f32;
                }
                mags.push(m);
            },
            progress,
            c as f64 / channels as f64,
            0.3 / channels as f64,
        );
        if stop(progress) {
            return;
        }
        let frames = mags.len() as i64;
        let mut phase = vec![0.0f64; bins];
        // pass 2: the smeared magnitudes with running phases
        let out = stft_process(
            &parts[c],
            SIZE,
            |re, im, f| {
                for b in 0..bins {
                    let mut m = 0.0;
                    for k in 0..taps {
                        let src = f - (k - taps / 2) as i64 - shift as i64;
                        if src >= 0 && src < frames {
                            m += mags[src as usize][b] as f64 * kernel[k as usize];
                        }
                    }
                    phase[b] += 2.0 * PI * b as f64 * hop as f64 / SIZE as f64 + rng.bipolar() * 0.6;
                    re[b] = m * phase[b].cos();
                    im[b] = m * phase[b].sin();
                }
            },
            progress,
            c as f64 / channels as f64 + 0.3 / channels as f64,
            0.7 / channels as f64,
        );
        if stop(progress) {
            return;
        }
        let ch = &mut doc.audio.channels[c];
        let mix = clamp01(s.mix);
        for i in r.start..r.end {
            ch[i as usize] = (ch[i as usize] as f64 * (1.0 - mix) + out[(i - from) as usize] as f64 * mix) as f32;
        }
    }
    report(progress, 1.0);
}

// --- convolution reverb -------------------------------------------------------------------------------------------

#[derive(Clone)]
pub struct ReverbSettings {
    pub impulse: Audio,
    pub shape: Envelope,
    pub length: f64,
    pub offset: f64,
    pub add_tail: bool,
    pub use_outside: bool,
    pub dry: f64,
    pub wet: f64,
}

impl Default for ReverbSettings {
    fn default() -> Self {
        Self {
            impulse: Audio::new(),
            shape: Envelope::default(),
            length: 2.0,
            offset: 0.0,
            add_tail: true,
            use_outside: true,
            dry: 1.0,
            wet: 0.25,
        }
    }
}

/// The impulse made from the drawn shape (stereo noise, normalised).
pub fn make_reverb_impulse(shape: &Envelope, seconds: f64, sample_rate: f64, seed: u32) -> Audio {
    let mut ir = Audio {
        channels: Vec::new(),
        sample_rate,
    };
    let n = 16.max((seconds.clamp(0.01, 30.0) * sample_rate) as i64);
    ir.channels = vec![vec![0.0f32; n as usize]; 2];
    for c in 0..2 {
        let mut rng = Rng::new(seed + c as u32 * 7919);
        let mut lp = 0.0;
        for i in 0..n {
            let x = i as f64 / (n - 1) as f64;
            let level = if shape.points.is_empty() { (-6.9 * x).exp() } else { shape.at(x).max(0.0) };
            // the tail darkens: a one-pole low-pass whose cut-off falls from ~16 kHz to ~2 kHz
            let cutoff = 16000.0 * 0.125f64.powf(x);
            let a = (-2.0 * PI * cutoff / sample_rate).exp();
            lp = lp * a + rng.bipolar() * (1.0 - a);
            ir.channels[c][i as usize] = (lp * level) as f32;
        }
    }
    // unit energy per channel
    for ch in &mut ir.channels {
        let e: f64 = ch.iter().map(|&v| v as f64 * v as f64).sum();
        let g = if e > 0.0 { 1.0 / e.sqrt() } else { 0.0 };
        for v in ch.iter_mut() {
            *v = (*v as f64 * g) as f32;
        }
    }
    ir
}

// linear convolution of x with h by FFT blocks (overlap-add); x.len() + h.len() - 1 samples
fn convolve(x: &[f32], h: &[f32], progress: Option<&Progress>, from: f64, span: f64) -> Vec<f64> {
    let (nx, nh) = (x.len(), h.len());
    let mut y = vec![0.0f64; nx + nh - 1];
    if nx == 0 || nh == 0 {
        return y;
    }
    let mut size = 1usize;
    while size < 2 * nh {
        size <<= 1;
    }
    size = size.max(4096);
    let block = size - nh + 1;
    let mut hr = vec![0.0f64; size];
    let mut hi = vec![0.0f64; size];
    for i in 0..nh {
        hr[i] = h[i] as f64;
    }
    fft_in_place(&mut hr, &mut hi, false);
    let mut re = vec![0.0f64; size];
    let mut im = vec![0.0f64; size];
    let blocks = (nx + block - 1) / block;
    for b in 0..blocks {
        if stop(progress) {
            return y;
        }
        report(progress, from + span * b as f64 / blocks as f64);
        re.iter_mut().for_each(|v| *v = 0.0);
        im.iter_mut().for_each(|v| *v = 0.0);
        let start = b * block;
        for i in 0..block {
            if start + i < nx {
                re[i] = x[start + i] as f64;
            }
        }
        fft_in_place(&mut re, &mut im, false);
        for k in 0..size {
            let r = re[k] * hr[k] - im[k] * hi[k];
            im[k] = re[k] * hi[k] + im[k] * hr[k];
            re[k] = r;
        }
        fft_in_place(&mut re, &mut im, true);
        for i in 0..size {
            if start + i < y.len() {
                y[start + i] += re[i] / size as f64;
            }
        }
    }
    y
}

pub fn convolution_reverb(doc: &mut Document, r: Range, s: &ReverbSettings, progress: Option<&Progress>) {
    let r = or_all(doc, r);
    if r.empty() {
        return;
    }
    let sr = doc.audio.sample_rate;
    let ir = if s.impulse.empty() {
        make_reverb_impulse(&s.shape, s.length, sr, 1)
    } else {
        crate::audio_edit::conform(&s.impulse, 2, sr)
    };
    if ir.empty() {
        return;
    }
    let ir_len = ir.frames();
    let delay = (s.offset.clamp(-1.0, 1.0) * sr).round() as i64; // pre-delay (negative: earlier)
    // the input: the range, plus (use outside) the audio before it whose tail rings into the range
    let from = if s.use_outside { 0.max(r.start - ir_len) } else { r.start };
    let inputs = excerpt(&doc.audio, from, r.end);
    let tail = if s.add_tail { ir_len + 0.max(delay) } else { 0 };
    if tail > 0 {
        insert_silence(doc, r.end, tail);
    }
    let channels = doc.audio.num_channels();
    let dry = clamp01(s.dry);
    let wet = clamp01(s.wet);
    for c in 0..channels {
        let h = &ir.channels[c.min(ir.num_channels() - 1)];
        // a mono document hears the average of both impulse channels
        let hm: Vec<f32> = if channels == 1 && ir.num_channels() > 1 {
            (0..h.len()).map(|i| 0.5 * (ir.channels[0][i] + ir.channels[1][i])).collect()
        } else {
            Vec::new()
        };
        let y = convolve(
            &inputs[c],
            if hm.is_empty() { h } else { &hm },
            progress,
            c as f64 / channels as f64,
            1.0 / channels as f64,
        );
        if stop(progress) {
            return;
        }
        let ch = &mut doc.audio.channels[c];
        let end = r.end + tail;
        for i in r.start..end {
            let k = i - from - delay;
            let w = if k >= 0 && k < y.len() as i64 { y[k as usize] } else { 0.0 };
            let d = if i < r.end { ch[i as usize] as f64 } else { 0.0 };
            ch[i as usize] = (d * dry + w * wet) as f32;
        }
    }
    report(progress, 1.0);
}

// --- denoise ------------------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct NoiseProfile {
    /// per bin (fftSize / 2 + 1)
    pub magnitude: Vec<f32>,
    pub fft_size: i32,
    pub sample_rate: f64,
}

impl NoiseProfile {
    pub fn valid(&self) -> bool {
        self.fft_size > 0 && !self.magnitude.is_empty()
    }
}

pub fn acquire_noise_profile(audio: &Audio, r: Range, fft_size: i32) -> NoiseProfile {
    let mut p = NoiseProfile::default();
    let mut r = r;
    r.start = r.start.clamp(0, audio.frames());
    r.end = r.end.clamp(r.start, audio.frames());
    if r.empty() {
        r = Range::new(0, audio.frames());
    }
    if r.length() < 64 || audio.channels.is_empty() {
        return p;
    }
    let fft_size = fft_size as usize;
    let bins = fft_size / 2 + 1;
    p.fft_size = fft_size as i32;
    p.sample_rate = audio.sample_rate;
    p.magnitude = vec![0.0f32; bins];
    let window = sqrt_hann(fft_size);
    let mut re = vec![0.0f64; fft_size];
    let mut im = vec![0.0f64; fft_size];
    let mut sum = vec![0.0f64; bins];
    let mut frames = 0;
    let hop = fft_size / 4;
    let mut start = r.start;
    loop {
        for ch in &audio.channels {
            for i in 0..fft_size {
                let k = start + i as i64;
                re[i] = if k < r.end { ch[k as usize] as f64 } else { 0.0 } * window[i];
                im[i] = 0.0;
            }
            fft_in_place(&mut re, &mut im, false);
            for b in 0..bins {
                sum[b] += re[b].hypot(im[b]);
            }
            frames += 1;
        }
        start += hop as i64;
        if start + fft_size as i64 > r.end {
            break;
        }
    }
    for b in 0..bins {
        p.magnitude[b] = (sum[b] / frames.max(1) as f64) as f32;
    }
    p
}

// a noise floor from the quietest frames when no profile was taken: per bin, the 10th percentile over time
fn estimate_noise_floor(audio: &Audio, r: Range, fft_size: usize) -> NoiseProfile {
    let mut p = NoiseProfile::default();
    let bins = fft_size / 2 + 1;
    let window = sqrt_hann(fft_size);
    let mut per_bin: Vec<Vec<f32>> = vec![Vec::new(); bins];
    let mut re = vec![0.0f64; fft_size];
    let mut im = vec![0.0f64; fft_size];
    let hop = fft_size / 2;
    let mut start = r.start;
    loop {
        for ch in &audio.channels {
            for i in 0..fft_size {
                let k = start + i as i64;
                re[i] = if k < r.end { ch[k as usize] as f64 } else { 0.0 } * window[i];
                im[i] = 0.0;
            }
            fft_in_place(&mut re, &mut im, false);
            for b in 0..bins {
                per_bin[b].push(re[b].hypot(im[b]) as f32);
            }
        }
        start += hop as i64;
        if start + fft_size as i64 > r.end {
            break;
        }
    }
    p.fft_size = fft_size as i32;
    p.sample_rate = audio.sample_rate;
    p.magnitude = vec![0.0f32; bins];
    for b in 0..bins {
        let v = &mut per_bin[b];
        if v.is_empty() {
            continue;
        }
        let k = v.len() / 10;
        let (_, at, _) = v.select_nth_unstable_by(k, |a, c| a.partial_cmp(c).unwrap_or(std::cmp::Ordering::Equal));
        p.magnitude[b] = *at;
    }
    p
}

// interpolating repair of [a, b) from the samples around it (a cubic through two points on each side)
fn repair_span(x: &mut [f32], a: i64, b: i64) {
    let n = x.len() as i64;
    let len = b - a;
    if len <= 0 || a < 2 || b + 1 >= n {
        return;
    }
    let p0 = x[(a - 1) as usize] as f64;
    let p1 = x[b as usize] as f64;
    let m0 = (x[(a - 1) as usize] - x[(a - 2) as usize]) as f64 * (len + 1) as f64;
    let m1 = (x[(b + 1) as usize] - x[b as usize]) as f64 * (len + 1) as f64;
    for i in a..b {
        let t = (i - a + 1) as f64 / (len + 1) as f64;
        let t2 = t * t;
        let t3 = t2 * t;
        x[i as usize] = ((2.0 * t3 - 3.0 * t2 + 1.0) * p0
            + (t3 - 2.0 * t2 + t) * m0
            + (-2.0 * t3 + 3.0 * t2) * p1
            + (t3 - t2) * m1) as f32;
    }
}

/// Rebuilds clipped runs. Returns how many were rebuilt.
pub fn declip(audio: &mut Audio, r: Range, threshold: f64, vocal_model: bool, safe_mode: bool) -> i32 {
    let mut repaired = 0;
    let mut r = r;
    if r.empty() {
        r = Range::new(0, audio.frames());
    }
    r.start = r.start.clamp(0, audio.frames());
    r.end = r.end.clamp(r.start, audio.frames());
    for ch in &mut audio.channels {
        let peak = peak_of(ch, r.start, r.end);
        if peak <= 0.0 {
            continue;
        }
        let limit = (threshold.clamp(0.05, 1.0) as f32) * peak;
        let mut i = r.start;
        while i < r.end {
            if ch[i as usize].abs() < limit {
                i += 1;
                continue;
            }
            let mut j = i;
            let sign = ch[i as usize] > 0.0;
            while j < r.end && ch[j as usize].abs() >= limit && (ch[j as usize] > 0.0) == sign {
                j += 1;
            }
            if j - i >= 2 && j - i < 2000 {
                let before: Vec<f32> = ch[i as usize..j as usize].to_vec();
                repair_span(ch, i, j);
                // the rebuilt peak must keep going past the clip level, and stays under the model's ceiling
                let ceiling = (if safe_mode { 1.0f32 } else { 1.0e9 }).min(limit * if vocal_model { 1.4125 } else { 3.981 });
                for k in i..j {
                    let v = &mut ch[k as usize];
                    let old = before[(k - i) as usize];
                    if vocal_model {
                        let bump = (PI * ((k - i) as f64 + 0.5) / (j - i) as f64).sin() as f32;
                        *v = v.abs().min(old.abs() + (ceiling - limit) * bump).copysign(old);
                    }
                    if v.abs() < old.abs() || (*v > 0.0) != sign {
                        *v = old;
                    }
                    if v.abs() > ceiling {
                        *v = ceiling.max(old.abs()).copysign(old);
                    }
                }
                repaired += 1;
            }
            i = j;
        }
    }
    repaired
}

/// Removes clicks. Returns how many were repaired.
pub fn declick(audio: &mut Audio, r: Range, sensitivity: f64) -> i32 {
    let mut fixed = 0;
    let mut r = r;
    if r.empty() {
        r = Range::new(0, audio.frames());
    }
    r.start = r.start.clamp(0, audio.frames());
    r.end = r.end.clamp(r.start, audio.frames());
    let factor = 24.0 - 18.0 * clamp01(sensitivity);
    let window: i64 = 256;
    let max_click = 4.max((audio.sample_rate * 0.0015) as i64);
    for ch in &mut audio.channels {
        let n = r.end - r.start;
        if n < 8 {
            continue;
        }
        // second difference = what a smooth signal does not explain
        let mut e = vec![0.0f64; n as usize];
        for i in r.start + 1..r.end - 1 {
            e[(i - r.start) as usize] =
                (ch[(i - 1) as usize] as f64 - 2.0 * ch[i as usize] as f64 + ch[(i + 1) as usize] as f64).abs();
        }
        // running mean of |e| over the window
        let mut prefix = vec![0.0f64; n as usize + 1];
        for i in 0..n {
            prefix[i as usize + 1] = prefix[i as usize] + e[i as usize];
        }
        let mut i = 2i64;
        while i + 2 < n {
            let lo = 0.max(i - window);
            let hi = n.min(i + window);
            let mean = (prefix[hi as usize] - prefix[lo as usize]) / (hi - lo) as f64;
            if mean > 1.0e-7 && e[i as usize] > factor * mean {
                let mut j = i;
                while j < n && j - i < max_click && e[j as usize] > factor * 0.3 * mean {
                    j += 1;
                }
                if j - i < max_click {
                    repair_span(ch, r.start + i - 1, r.start + j + 1);
                    fixed += 1;
                }
                i = j + 2;
                continue;
            }
            i += 1;
        }
    }
    fixed
}

#[derive(Clone)]
pub struct DenoiseSettings {
    pub denoise: bool,
    pub freq_scale: f64,
    pub threshold: f64,
    pub amount: f64,
    pub noise_only: bool,
    pub threshold_curve: Envelope,
    pub declip: bool,
    pub clip_threshold: f64,
    pub vocal_model: bool,
    pub safe_mode: bool,
    pub declick: bool,
    pub click_sensitivity: f64,
}

impl Default for DenoiseSettings {
    fn default() -> Self {
        Self {
            denoise: true,
            freq_scale: 0.0,
            threshold: 0.5,
            amount: 0.5,
            noise_only: false,
            threshold_curve: Envelope::default(),
            declip: false,
            clip_threshold: 0.9,
            vocal_model: false,
            safe_mode: false,
            declick: false,
            click_sensitivity: 0.25,
        }
    }
}

pub fn denoise(doc: &mut Document, r: Range, profile: &NoiseProfile, s: &DenoiseSettings, progress: Option<&Progress>) {
    let r = or_all(doc, r);
    if r.empty() {
        return;
    }
    if s.declip {
        declip(&mut doc.audio, r, s.clip_threshold, s.vocal_model, s.safe_mode);
    }
    if s.declick {
        declick(&mut doc.audio, r, s.click_sensitivity);
    }
    if !s.denoise && !s.noise_only {
        return;
    }
    const SIZE: usize = 4096;
    let hop = SIZE / 4;
    let sr = doc.audio.sample_rate;
    let noise = if profile.valid() && profile.fft_size as usize == SIZE {
        profile.clone()
    } else {
        estimate_noise_floor(&doc.audio, r, SIZE)
    };
    if !noise.valid() {
        return;
    }
    let bins = SIZE / 2 + 1;
    // the floor per bin: the profile, scaled by the threshold (+-18 dB) and the threshold curve
    let mut floor = vec![0.0f64; bins];
    for b in 0..bins {
        let hz = b as f64 * sr / SIZE as f64;
        let curve = if s.threshold_curve.points.is_empty() {
            0.5
        } else {
            s.threshold_curve.at(curve_position(hz, s.freq_scale, sr))
        };
        floor[b] = 2.0 * noise.magnitude[b] as f64 * db_to_gain((clamp01(s.threshold) - 0.5) * 36.0 + (curve - 0.5) * 36.0);
    }
    let min_gain = if clamp01(s.amount) >= 0.999 { 0.0 } else { db_to_gain(-clamp01(s.amount) * 36.0) };
    // gain smoothing over time (fast open, slower close) and across neighbouring bins
    let open_coef = 0.2;
    let close_coef = (-(hop as f64) / (0.08 * sr)).exp();
    let from = r.start - SIZE as i64;
    let to = r.end + SIZE as i64;
    let parts = excerpt(&doc.audio, from, to);
    let channels = parts.len();
    for c in 0..channels {
        let mut held = vec![1.0f64; bins];
        let mut g = vec![0.0f64; bins];
        let out = stft_process(
            &parts[c],
            SIZE,
            |re, im, _| {
                for b in 0..bins {
                    let mag = re[b].hypot(im[b]);
                    let ratio = floor[b] / mag.max(1.0e-12);
                    g[b] = min_gain.max((1.0 - ratio * ratio).max(0.0).sqrt());
                }
                for b in 0..bins {
                    let spread = g[b]
                        .max(if b > 0 { g[b - 1] * 0.85 } else { 0.0 })
                        .max(if b + 1 < bins { g[b + 1] * 0.85 } else { 0.0 });
                    let h = &mut held[b];
                    *h = if spread > *h {
                        *h + (spread - *h) * (1.0 - open_coef)
                    } else {
                        spread + (*h - spread) * close_coef
                    };
                    let gain = if s.noise_only { 1.0 - *h } else { *h };
                    re[b] *= gain;
                    im[b] *= gain;
                }
            },
            progress,
            c as f64 / channels as f64,
            1.0 / channels as f64,
        );
        if stop(progress) {
            return;
        }
        let ch = &mut doc.audio.channels[c];
        for i in r.start..r.end {
            ch[i as usize] = out[(i - from) as usize];
        }
    }
    report(progress, 1.0);
}

/// Vocal denoise / isolator: mix -1 (only the noise) .. 0 .. 1 (only the voice).
pub fn vocal_denoise(doc: &mut Document, r: Range, mix: f64, progress: Option<&Progress>) {
    let r = or_all(doc, r);
    if r.empty() {
        return;
    }
    const SIZE: usize = 2048;
    let hop = SIZE / 4;
    let bins = SIZE / 2 + 1;
    let from = r.start - SIZE as i64;
    let to = r.end + SIZE as i64;
    let parts = excerpt(&doc.audio, from, to);
    let channels = parts.len();
    let mix = mix.clamp(-1.0, 1.0);
    let window = sqrt_hann(SIZE);
    for c in 0..channels {
        // pass 1: the noise floor (at most ~400 frames looked at)
        let x = &parts[c];
        let n = x.len() as i64;
        let frames = 1.max((n - SIZE as i64) / hop as i64 + 1);
        let stride = 1.max(frames / 400);
        let mut powers: Vec<Vec<f32>> = vec![Vec::new(); bins];
        let mut re = vec![0.0f64; SIZE];
        let mut im = vec![0.0f64; SIZE];
        let mut f = 0i64;
        while f < frames {
            for i in 0..SIZE {
                let k = f * hop as i64 + i as i64;
                re[i] = if k < n { x[k as usize] as f64 } else { 0.0 } * window[i];
                im[i] = 0.0;
            }
            fft_in_place(&mut re, &mut im, false);
            for b in 0..bins {
                powers[b].push((re[b] * re[b] + im[b] * im[b]) as f32);
            }
            f += stride;
        }
        let mut noise = vec![0.0f64; bins];
        let mut prev_clean = vec![0.0f64; bins];
        for b in 0..bins {
            let v = &mut powers[b];
            let at = v.len() / 5;
            let (_, value, _) = v.select_nth_unstable_by(at, |a, c| a.partial_cmp(c).unwrap_or(std::cmp::Ordering::Equal));
            noise[b] = (1.0e-20f64).max(*value as f64 * 4.48);
        }
        powers.clear();
        if stop(progress) {
            return;
        }
        // pass 2: the gains
        let out = stft_process(
            x,
            SIZE,
            |fre, fim, _| {
                for b in 0..bins {
                    let power = fre[b] * fre[b] + fim[b] * fim[b];
                    let post = power / noise[b];
                    let prior = 0.003f64.max(0.98 * prev_clean[b] / noise[b] + 0.02 * (post - 1.0).max(0.0));
                    let gain = 0.08f64.max(prior / (1.0 + prior));
                    prev_clean[b] = gain * gain * power;
                    let k = if mix >= 0.0 {
                        (1.0 - mix) + mix * gain
                    } else {
                        (1.0 + mix) + (-mix) * (1.0 - gain)
                    };
                    fre[b] *= k;
                    fim[b] *= k;
                }
            },
            progress,
            c as f64 / channels as f64,
            1.0 / channels as f64,
        );
        if stop(progress) {
            return;
        }
        let ch = &mut doc.audio.channels[c];
        for i in r.start..r.end {
            ch[i as usize] = out[(i - from) as usize];
        }
    }
    report(progress, 1.0);
}

// --- deverb -------------------------------------------------------------------------------------------------------

/// The reverberation time (T60, seconds) read from the free decays in the range (0: none found).
pub fn estimate_reverb_time(audio: &Audio, r: Range) -> f64 {
    let r = Range::new(0.max(r.start), audio.frames().min(r.end));
    if audio.empty() || r.length() < 4 {
        return 0.0;
    }
    let rate = audio.sample_rate;
    let step = 1.max((rate * 0.01) as i64);
    let mut db = Vec::new();
    let mut s = r.start;
    while s + step <= r.end {
        let mut e = 0.0;
        for ch in &audio.channels {
            for i in s..s + step {
                e += ch[i as usize] as f64 * ch[i as usize] as f64;
            }
        }
        db.push(10.0 * (e / step as f64 + 1.0e-12).log10());
        s += step;
    }
    // free decays: runs of falling energy at least 150 ms long, from a peak at least 15 dB above the floor
    let mut sorted = db.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let floor_db = if sorted.is_empty() { -120.0 } else { sorted[sorted.len() / 10] };
    let mut slopes = Vec::new();
    let n = db.len() as i32;
    let mut i = 1i32;
    while i + 15 < n {
        if !(db[i as usize] >= db[(i - 1) as usize]
            && db[i as usize] > db[(i + 1) as usize]
            && db[i as usize] > floor_db + 15.0)
        {
            i += 1;
            continue;
        }
        // the run goes on while the level keeps falling (a 1 dB rise is tolerated) and stays 5 dB over the floor
        let mut j = i + 1;
        let mut low = db[i as usize];
        while j < n && db[j as usize] < low + 1.0 && db[j as usize] > floor_db + 5.0 {
            low = low.min(db[j as usize]);
            j += 1;
        }
        // skip the direct sound's first 30 ms
        let a = i + 3;
        let b = j;
        if b - a >= 15 {
            let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
            for k in a..b {
                let x = (k - a) as f64 * 0.01;
                let y = db[k as usize];
                sx += x;
                sy += y;
                sxx += x * x;
                sxy += x * y;
            }
            let m = (b - a) as f64;
            let slope = (m * sxy - sx * sy) / (1.0e-12f64).max(m * sxx - sx * sx);
            if slope < -1.0 {
                slopes.push(slope);
            }
        }
        i = (i + 1).max(j);
    }
    if slopes.is_empty() {
        return 0.0;
    }
    slopes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    (60.0 / -slopes[slopes.len() / 2]).clamp(0.1, 8.0)
}

#[derive(Clone)]
pub struct DeverbSettings {
    pub voice: bool,
    pub block_size: i32,
    pub mix: f64,
}

impl Default for DeverbSettings {
    fn default() -> Self {
        Self { voice: false, block_size: 1, mix: 1.0 }
    }
}

pub fn deverb(doc: &mut Document, r: Range, s: &DeverbSettings, progress: Option<&Progress>) {
    let r = or_all(doc, r);
    if r.empty() {
        return;
    }
    let rate = doc.audio.sample_rate;
    let size = (512.0 * 2.0f64.powf(s.block_size.clamp(1, 5) as f64 - 1.0) * (rate / 44100.0).max(1.0)).round() as i32;
    let mut fft = 256usize;
    while (fft as i32) < size {
        fft *= 2;
    }
    let hop = fft / 4;
    let bins = fft / 2 + 1;
    // the room: measured on the whole sample
    let mut t60 = estimate_reverb_time(&doc.audio, Range::new(0, doc.audio.frames()));
    if t60 <= 0.0 {
        t60 = 0.8;
    }
    // voice: an earlier start of the late part, a deeper subtraction and floor
    let early = if s.voice { 0.032 } else { 0.05 };
    let over = if s.voice { 3.0 } else { 2.0 };
    let floor_gain = if s.voice { 0.05 } else { 0.1 };
    let delta = 3.0 * 10.0f64.ln() / t60;
    let lag = 1.max((early * rate / hop as f64).round() as usize);
    let decay = (-2.0 * delta * lag as f64 * hop as f64 / rate).exp();
    let from = r.start - fft as i64;
    let to = r.end + fft as i64;
    let parts = excerpt(&doc.audio, from, to);
    let channels = parts.len();
    let share = (s.mix.clamp(-1.0, 1.0) + 1.0) * 0.5;
    let mut processed: Vec<Vec<f32>> = vec![Vec::new(); channels];
    for c in 0..channels {
        let mut past = vec![vec![0.0f64; bins]; lag];
        let mut smooth = vec![0.0f64; bins];
        let mut last_gain = vec![1.0f64; bins];
        processed[c] = stft_process(
            &parts[c],
            fft,
            |re, im, f| {
                let idx = (f as usize) % lag;
                for b in 0..bins {
                    let power = re[b] * re[b] + im[b] * im[b];
                    smooth[b] = 0.85 * smooth[b] + 0.15 * power;
                    let now = smooth[b];
                    let predicted = over * decay * past[idx][b];
                    let mut g = if now > 0.0 { (1.0 - predicted / now).max(0.0).sqrt() } else { 1.0 };
                    g = g.max(floor_gain);
                    g = g.max(0.5 * last_gain[b]);
                    last_gain[b] = g;
                    re[b] *= g;
                    im[b] *= g;
                }
                past[idx] = smooth.clone();
            },
            progress,
            c as f64 / channels as f64,
            1.0 / channels as f64,
        );
        if stop(progress) {
            return;
        }
    }
    // as FL: the processed sound gets the original's peak back (at most full scale) when they differ by over 0.01
    let mut peak_in = 0.0f64;
    let mut peak_out = 0.0f64;
    for c in 0..channels {
        for i in r.start..r.end {
            peak_in = peak_in.max(doc.audio.channels[c][i as usize].abs() as f64);
            peak_out = peak_out.max(processed[c][(i - from) as usize].abs() as f64);
        }
    }
    let peak_in = peak_in.min(1.0);
    let make_up = if peak_out > 0.0 && (peak_in - peak_out).abs() > 0.01 {
        peak_in / peak_out
    } else {
        1.0
    };
    for c in 0..channels {
        let ch = &mut doc.audio.channels[c];
        for i in r.start..r.end {
            ch[i as usize] = ((1.0 - share) * ch[i as usize] as f64
                + share * make_up * processed[c][(i - from) as usize] as f64) as f32;
        }
    }
    report(progress, 1.0);
}

// --- match spectrum -----------------------------------------------------------------------------------------------

fn long_term_spectrum(audio: &Audio, r: Range, size: usize) -> Vec<f64> {
    let bins = size / 2 + 1;
    let mut sum = vec![0.0f64; bins];
    let window = sqrt_hann(size);
    let mut re = vec![0.0f64; size];
    let mut im = vec![0.0f64; size];
    let mut frames = 0;
    let mut start = r.start;
    loop {
        for ch in &audio.channels {
            for i in 0..size {
                let k = start + i as i64;
                re[i] = if k < r.end { ch[k as usize] as f64 * window[i] } else { 0.0 };
                im[i] = 0.0;
            }
            fft_in_place(&mut re, &mut im, false);
            for b in 0..bins {
                sum[b] += re[b] * re[b] + im[b] * im[b];
            }
            frames += 1;
        }
        start += (size / 2) as i64;
        if start + size as i64 > r.end {
            break;
        }
    }
    for v in &mut sum {
        *v = (*v / frames.max(1) as f64).sqrt();
    }
    sum
}

fn smooth_octaves(v: &[f64], octaves: f64) -> Vec<f64> {
    let n = v.len();
    let mut out = vec![0.0f64; n];
    let f = 2.0f64.powf(octaves * 0.5);
    let mut prefix = vec![0.0f64; n + 1];
    for i in 0..n {
        prefix[i + 1] = prefix[i] + v[i];
    }
    for i in 0..n {
        let lo = 0.max((i as f64 / f).floor() as i32) as usize;
        let hi = (n - 1).min((i as f64 * f).ceil() as usize);
        out[i] = (prefix[hi + 1] - prefix[lo]) / (hi - lo + 1) as f64;
    }
    out
}

pub fn match_spectrum(
    doc: &mut Document,
    r: Range,
    reference: &Audio,
    amount: f64,
    smoothing_octaves: f64,
    progress: Option<&Progress>,
) {
    let r = or_all(doc, r);
    if r.empty() || reference.empty() {
        return;
    }
    const SIZE: usize = 8192;
    let reference = crate::audio_edit::conform(reference, doc.audio.num_channels() as i32, doc.audio.sample_rate);
    let mine = smooth_octaves(&long_term_spectrum(&doc.audio, r, SIZE), smoothing_octaves);
    let theirs = smooth_octaves(&long_term_spectrum(&reference, Range::new(0, reference.frames()), SIZE), smoothing_octaves);
    // the correction, limited to +-24 dB and with the overall level kept (the median correction is 0 dB)
    let bins = SIZE / 2 + 1;
    let mut db = vec![0.0f64; bins];
    for b in 0..bins {
        db[b] = (20.0 * ((theirs[b] + 1.0e-9) / (mine[b] + 1.0e-9)).log10()).clamp(-24.0, 24.0);
    }
    let mut sorted = db.clone();
    let (_, median, _) = sorted.select_nth_unstable_by(bins / 2, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = *median;
    let gains: Vec<f64> = (0..bins).map(|b| db_to_gain((db[b] - median) * clamp01(amount))).collect();
    apply_gains(doc, r, &gains, SIZE, 1.0, progress, None);
    report(progress, 1.0);
}

// --- claw machine -------------------------------------------------------------------------------------------------

fn slice(a: &Audio, from: i64, to: i64) -> Audio {
    copy(a, Range::new(from, to))
}

fn append(dst: &mut Audio, src: &Audio) {
    if dst.channels.is_empty() {
        *dst = src.clone();
        return;
    }
    for c in 0..dst.channels.len() {
        let s = &src.channels[c.min(src.channels.len() - 1)];
        dst.channels[c].extend_from_slice(s);
    }
}

/// `part` brought to `frames` frames: resampled (pitch follows) or time-stretched (pitch kept).
fn refit(part: &Audio, frames: i64, resample_it: bool) -> Audio {
    if part.empty() || frames <= 0 {
        return silence(part.num_channels().max(1) as i32, part.sample_rate, frames.max(0));
    }
    if frames == part.frames() {
        return part.clone();
    }
    let mut d = Document::new();
    d.audio = part.clone();
    let ratio = frames as f64 / part.frames() as f64;
    if resample_it || part.frames() < 256 {
        change_speed(&mut d, Range::default(), ratio);
    } else {
        time_stretch(&mut d, Range::default(), ratio);
    }
    for ch in &mut d.audio.channels {
        ch.resize(frames as usize, 0.0);
    }
    d.audio
}

/// Short fades at both ends of a piece (no clicks where pieces are joined).
fn edge_fades(a: &mut Audio, frames: i64) {
    let n = a.frames();
    let f = frames.min(n / 4);
    fade_frames(a, 0, f, true);
    fade_frames(a, n - f, n, false);
}

#[derive(Clone)]
pub struct ClawSettings {
    pub period_beats: f64,
    pub trash_part: i32,
    pub trash_of: i32,
    pub snap_to_markers: bool,
    pub compensation: f64,
    pub resample: bool,
}

impl Default for ClawSettings {
    fn default() -> Self {
        Self {
            period_beats: 1.0,
            trash_part: 4,
            trash_of: 4,
            snap_to_markers: true,
            compensation: 0.0,
            resample: false,
        }
    }
}

pub fn claw_machine(doc: &mut Document, r: Range, s: &ClawSettings, bpm: f64, progress: Option<&Progress>) {
    let r = or_all(doc, r);
    if r.empty() || bpm <= 0.0 {
        return;
    }
    let sr = doc.audio.sample_rate;
    let period = s.period_beats * 60.0 / bpm * sr;
    let of = s.trash_of.max(1);
    let part = s.trash_part.clamp(1, of);
    let cut_len = period / of as f64;
    if period < 16.0 || cut_len < 1.0 {
        return;
    }
    let marker_starts: Vec<i64> = if s.snap_to_markers {
        doc.markers.iter().map(|m| m.start).collect()
    } else {
        Vec::new()
    };
    // the cuts, from the last to the first (so the positions of the earlier ones stay valid)
    let mut cuts = Vec::new();
    let mut k = (r.start as f64 / period).floor() as i64;
    while (k as f64) * period < r.end as f64 {
        let mut end = (k as f64 * period + cut_len * part as f64).round() as i64;
        let mut start = (k as f64 * period + cut_len * (part - 1) as f64).round() as i64;
        if !marker_starts.is_empty() {
            let mut best = -1i64;
            let mut best_dist = (cut_len / 2.0) as i64;
            for &m in &marker_starts {
                if (m - end).abs() < best_dist {
                    best_dist = (m - end).abs();
                    best = m;
                }
            }
            if best >= 0 {
                start += best - end;
                end = best;
            }
        }
        start = start.max(r.start);
        end = end.min(r.end);
        if start < end {
            cuts.push(Range::new(start, end));
        }
        k += 1;
    }
    if cuts.is_empty() {
        return;
    }
    let fade = 1.max((sr * 0.015).round() as i64);
    let mut end = r.end;
    for i in (0..cuts.len()).rev() {
        if stop(progress) {
            return;
        }
        report(progress, 0.8 * (cuts.len() - i) as f64 / cuts.len() as f64);
        let c = cuts[i];
        let f = fade.min(c.length()).min(c.start - r.start);
        for ch in &mut doc.audio.channels {
            for j in 0..f {
                let w = (j + 1) as f32 / (f + 1) as f32;
                let other = ch[(c.end - f + j) as usize];
                let v = &mut ch[(c.start - f + j) as usize];
                *v = *v * (1.0 - w) + other * w;
            }
        }
        erase(doc, c);
        end -= c.length();
    }
    let ratio = if of > 1 {
        1.0 + (of as f64 / (of - 1) as f64 - 1.0) * clamp01(s.compensation)
    } else {
        1.0
    };
    if ratio != 1.0 && end > r.start {
        let target = 1.max(((end - r.start) as f64 * ratio.clamp(0.01, 100.0)).round() as i64);
        let stretched = refit(&slice(&doc.audio, r.start, end), target, s.resample);
        erase(doc, Range::new(r.start, end));
        insert(doc, r.start, &stretched);
    }
    report(progress, 1.0);
}

// --- time stretch / pitch shift -----------------------------------------------------------------------------------

// a cepstrally smoothed log-magnitude envelope of one spectrum (bins 0..size/2), `order` cepstral coefficients kept
fn cepstral_envelope(re: &[f64], im: &[f64], size: usize, order: i32, env: &mut Vec<f64>) {
    let mut cr = vec![0.0f64; size];
    let mut ci = vec![0.0f64; size];
    let half = size / 2;
    for b in 0..=half {
        let m = (re[b].hypot(im[b]) + 1.0e-9).ln();
        cr[b] = m;
        if b > 0 && b < half {
            cr[size - b] = m;
        }
    }
    fft_in_place(&mut cr, &mut ci, true);
    let keep = order.clamp(2, half as i32 - 1) as usize;
    for k in 0..size {
        let q = k.min(size - k);
        if q >= keep {
            cr[k] = 0.0;
            ci[k] = 0.0;
        } else {
            cr[k] /= size as f64;
            ci[k] = 0.0;
        }
    }
    fft_in_place(&mut cr, &mut ci, false);
    env.resize(half + 1, 0.0);
    for b in 0..=half {
        env[b] = cr[b]; // log magnitude
    }
}

/// The spectral envelope (formants) of `processed` replaced by the one of `original` at the same moment.
pub fn correct_formants(
    original: &Audio,
    processed: &mut Audio,
    time_ratio: f64,
    formant_semitones: f64,
    order: i32,
    progress: Option<&Progress>,
) {
    const SIZE: usize = 2048;
    let half = SIZE / 2;
    let window = sqrt_hann(SIZE);
    let shift = 2.0f64.powf(formant_semitones / 12.0);
    let lifter = order.clamp(8, 512) / 4; // FL's order is over a larger frame; ~1/4 of it here
    let channels = original.channels.len().min(processed.channels.len());
    for c in 0..channels {
        let src = original.channels[c].clone();
        let src_n = src.len() as i64;
        let mut ore = vec![0.0f64; SIZE];
        let mut oim = vec![0.0f64; SIZE];
        let mut want = Vec::new();
        let mut have = Vec::new();
        let input = processed.channels[c].clone();
        let out = stft_process(
            &input,
            SIZE,
            |re, im, f| {
                // the original's frame at the same moment
                let centre = (f * (SIZE as i64 / 4) - SIZE as i64 / 2) as f64;
                let first = (centre / time_ratio.max(1.0e-6)).round() as i64 - SIZE as i64 / 2;
                for i in 0..SIZE {
                    let k = first + i as i64;
                    ore[i] = if k >= 0 && k < src_n { src[k as usize] as f64 } else { 0.0 } * window[i];
                    oim[i] = 0.0;
                }
                fft_in_place(&mut ore, &mut oim, false);
                cepstral_envelope(&ore, &oim, SIZE, lifter, &mut want);
                cepstral_envelope(re, im, SIZE, lifter, &mut have);
                for b in 0..=half {
                    // the wanted envelope at this bin: the original's, read at b / shift
                    let x = b as f64 / shift;
                    let k = (half as i32 - 1).min(x as i32).max(0) as usize;
                    let t = (x - k as f64).clamp(0.0, 1.0);
                    let w = if x >= half as f64 {
                        want[half] - 4.0
                    } else {
                        want[k] * (1.0 - t) + want[k + 1] * t
                    };
                    let g = (w - have[b]).clamp(-4.0, 4.0).exp(); // at most about +-35 dB
                    re[b] *= g;
                    im[b] *= g;
                }
            },
            progress,
            c as f64 / channels as f64,
            1.0 / channels as f64,
        );
        processed.channels[c] = out;
    }
}

#[derive(Clone)]
pub struct StretchSettings {
    pub semitones: f64,
    pub length_ratio: f64,
    pub resample: bool,
    pub insert: bool,
    pub preserve_formants: bool,
    pub formant_semitones: f64,
    pub formant_order: i32,
}

impl Default for StretchSettings {
    fn default() -> Self {
        Self {
            semitones: 0.0,
            length_ratio: 1.0,
            resample: false,
            insert: true,
            preserve_formants: false,
            formant_semitones: 0.0,
            formant_order: 128,
        }
    }
}

/// Edison's Time stretcher / pitch shifter.
pub fn stretch_tool(doc: &mut Document, r: Range, s: &StretchSettings, progress: Option<&Progress>) {
    let r = or_all(doc, r);
    if r.empty() || !(s.length_ratio > 0.0) {
        return;
    }
    let mut part = Document::new();
    part.audio = copy(&doc.audio, r);
    let original = part.audio.clone();
    let mut ratio = s.length_ratio;
    if s.resample {
        // the speed sets both: semitones up = shorter
        let speed = 2.0f64.powf(s.semitones / 12.0) / s.length_ratio.max(1.0e-6);
        change_speed(&mut part, Range::default(), 1.0 / speed);
        ratio = part.audio.frames() as f64 / original.frames().max(1) as f64;
    } else {
        if (s.length_ratio - 1.0).abs() > 1.0e-9 {
            time_stretch(&mut part, Range::default(), s.length_ratio);
        }
        report(progress, 0.3);
        if s.semitones.abs() > 1.0e-9 {
            pitch_shift(&mut part, Range::default(), s.semitones);
        }
    }
    report(progress, 0.5);
    if stop(progress) {
        return;
    }
    if s.preserve_formants && (s.semitones.abs() > 1.0e-9 || s.formant_semitones.abs() > 1.0e-9) {
        correct_formants(&original, &mut part.audio, ratio, s.formant_semitones, s.formant_order, progress);
    }
    if stop(progress) {
        return;
    }
    if !s.insert {
        for ch in &mut part.audio.channels {
            ch.resize(r.length() as usize, 0.0); // the old length: cut, or padded with silence
        }
    }
    erase(doc, r);
    insert(doc, r.start, &part.audio);
    report(progress, 1.0);
}

// --- drum(loop) stretch ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DrumFill {
    None,
    EchoGrains,
    Stretch,
    Pogo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DrumTail {
    None,
    SmoothFade,
    Append,
}

#[derive(Clone)]
pub struct DrumStretchSettings {
    pub ratio: f64,
    pub pitch_semitones: f64,
    pub insert_tails: bool,
    pub auto_slice: bool,
    pub fill: DrumFill,
    pub blur: bool,
    pub random_presence: bool,
    pub looping: bool,
    pub tail: DrumTail,
    pub transient: f64,
    pub tail_slope: f64,
    pub tail_smoothing: f64,
}

impl Default for DrumStretchSettings {
    fn default() -> Self {
        Self {
            ratio: 1.0,
            pitch_semitones: 0.0,
            insert_tails: true,
            auto_slice: false,
            fill: DrumFill::EchoGrains,
            blur: true,
            random_presence: false,
            looping: false,
            tail: DrumTail::SmoothFade,
            transient: 0.7,
            tail_slope: 1.0,
            tail_smoothing: 0.25,
        }
    }
}

pub fn drumloop_stretch(doc: &mut Document, r: Range, s: &DrumStretchSettings, progress: Option<&Progress>) {
    let r = or_all(doc, r);
    if r.length() < 64 || !(s.ratio > 0.0) {
        return;
    }
    let sr = doc.audio.sample_rate;
    let channels = doc.audio.num_channels();
    // the slice starts
    let mut starts = vec![r.start];
    if !s.auto_slice {
        for m in &doc.markers {
            if m.start > r.start && m.start < r.end {
                starts.push(m.start);
            }
        }
    }
    if starts.len() == 1 {
        let part = copy(&doc.audio, r);
        for f in detect_onsets(&part, s.transient.clamp(0.05, 1.0) as f32) {
            if f > (sr * 0.01) as i64 {
                starts.push(r.start + f);
            }
        }
    }
    starts.sort_unstable();
    starts.dedup();

    let new_length = 1.max((r.length() as f64 * s.ratio).round() as i64);
    let mut out = silence(channels as i32, sr, new_length);
    let pitch = 2.0f64.powf(s.pitch_semitones / 12.0);
    let fade = (sr * 0.003) as i64;
    let mut rng = Rng::new(777);

    for i in 0..starts.len() {
        if stop(progress) {
            return;
        }
        report(progress, i as f64 / starts.len() as f64);
        let a = starts[i];
        let b = if i + 1 < starts.len() { starts[i + 1] } else { r.end };
        let at = ((a - r.start) as f64 * s.ratio).round() as i64;
        let slot_end = if i + 1 < starts.len() {
            ((b - r.start) as f64 * s.ratio).round() as i64
        } else {
            new_length
        };
        let slot = 1.max(slot_end - at);
        let mut piece = slice(&doc.audio, a, b);
        if (pitch - 1.0).abs() > 1.0e-6 {
            // the slice's pitch (and so its speed) changes
            piece = refit(&piece, 1.max((piece.frames() as f64 / pitch).round() as i64), true);
        }
        let len = piece.frames();

        let mut filled = piece.clone();
        if slot > len {
            let missing = slot - len;
            match s.fill {
                DrumFill::None => {}
                DrumFill::Stretch => filled = refit(&piece, slot, false),
                DrumFill::EchoGrains | DrumFill::Pogo => {
                    // grains from the slice's end (or its start with Loop), repeated, each a little quieter
                    let grain_len = (len / 2).clamp(len.min(64), ((sr * 0.08) as i64).max(1));
                    let mut grain = if s.looping {
                        slice(&piece, 0, grain_len)
                    } else {
                        slice(&piece, len - grain_len, len)
                    };
                    edge_fades(&mut grain, 8.max(grain_len / 4));
                    let mut tail_audio = silence(channels as i32, sr, missing + grain_len);
                    let mut level = 1.0;
                    let mut backwards = false;
                    let hop = 1.max(grain_len / 2);
                    let mut p = 0i64;
                    while p < missing {
                        level *= 0.92;
                        let presence = if s.random_presence { 0.4 + 0.6 * rng.uniform() } else { 1.0 };
                        for c in 0..channels {
                            for k in 0..grain_len {
                                if p + k < tail_audio.frames() {
                                    let src = if backwards { grain_len - 1 - k } else { k };
                                    tail_audio.channels[c][(p + k) as usize] += (grain.channels[c][src as usize] as f64
                                        * level
                                        * presence
                                        * 0.7) as f32;
                                }
                            }
                        }
                        if s.fill == DrumFill::Pogo {
                            backwards = !backwards;
                        }
                        p += hop;
                    }
                    for ch in &mut tail_audio.channels {
                        ch.resize(missing as usize, 0.0);
                    }
                    // the joint: a short crossfade from the slice's end into the grains
                    let x = (fade * 2).min(len.min(missing));
                    fade_frames(&mut tail_audio, 0, x, true);
                    append(&mut filled, &tail_audio);
                    if s.blur {
                        // a gentle low-pass over the fill
                        for ch in &mut filled.channels {
                            let mut lp = ch[(len - 1) as usize] as f64;
                            for k in len as usize..ch.len() {
                                lp += (ch[k] as f64 - lp) * 0.35;
                                ch[k] = lp as f32;
                            }
                        }
                    }
                }
            }
        }
        // the tail envelope over what stands past the slice's natural end (or the cut when the slot is shorter)
        for ch in &mut filled.channels {
            ch.resize(slot as usize, 0.0);
        }
        let smoothing = (s.tail_smoothing.clamp(0.05, 2.0) * 0.02 * sr) as i64;
        if s.tail == DrumTail::Append && slot < len {
            // append: the slice's own ending is played at the cut (crossfaded in), instead of a fade-out
            let x = smoothing.min(slot / 2);
            for c in 0..channels {
                for k in 0..x {
                    let t = (k as f64 + 0.5) / x as f64;
                    let v = &mut filled.channels[c][(slot - x + k) as usize];
                    *v = (*v as f64 * (1.0 - t) + piece.channels[c][(len - x + k) as usize] as f64 * t) as f32;
                }
            }
            fade_frames(&mut filled, slot - fade.min(slot), slot, false);
        } else if s.tail != DrumTail::None {
            // smooth fade: over the extension (stretching) or the last `smoothing` frames of the slot (shortening)
            let fa = if slot > len { len.min(slot) } else { 0.max(slot - smoothing) };
            let span = 1.max(slot - fa);
            let slope = s.tail_slope.clamp(0.0, 2.0);
            for ch in &mut filled.channels {
                for k in fa..slot {
                    let t = (k - fa) as f64 / span as f64;
                    ch[k as usize] *= (1.0 - t).powf(0.25 + slope) as f32;
                }
            }
        } else if slot < len {
            fade_frames(&mut filled, slot - fade.min(slot), slot, false);
        }
        fade_frames(&mut filled, 0, 4.min(slot), true); // (just against a click: the attack stays)
        for c in 0..channels {
            for k in 0..slot {
                if at + k < new_length {
                    out.channels[c][(at + k) as usize] += filled.channels[c][k as usize];
                }
            }
        }
    }

    if s.insert_tails {
        // markers follow the slices
        let map = |x: i64| -> i64 {
            if x <= r.start {
                x
            } else if x >= r.end {
                x + new_length - r.length()
            } else {
                r.start + ((x - r.start) as f64 * s.ratio).round() as i64
            }
        };
        let mut kept = Vec::new();
        for mut m in doc.markers.clone() {
            m.start = map(m.start);
            m.end = if m.end == m.start { m.start } else { map(m.end) };
            kept.push(m);
        }
        let markers = kept;
        let loop_s = doc.loop_start;
        let loop_e = doc.loop_end;
        erase(doc, r);
        insert(doc, r.start, &out);
        doc.markers = markers;
        if loop_s >= 0 {
            doc.loop_start = map(loop_s);
            doc.loop_end = map(loop_e);
        }
        sort_markers(doc);
    } else {
        // pasted over: the original length stays
        for c in 0..channels {
            for k in 0..r.length() {
                let original = doc.audio.channels[c][(r.start + k) as usize];
                doc.audio.channels[c][(r.start + k) as usize] = if k < new_length {
                    out.channels[c][k as usize]
                } else {
                    original
                };
            }
        }
    }
    report(progress, 1.0);
}

// --- loop tuner ----------------------------------------------------------------------------------------------------

// the period (frames) of the strongest pitch around `at` (autocorrelation, 40..1000 Hz); 0 if none is clear
fn period_at(a: &Audio, at: i64) -> i64 {
    let sr = a.sample_rate;
    let win = (sr * 0.04) as i64;
    let lo = (sr / 1000.0) as i64;
    let hi = (sr / 40.0) as i64;
    let from = 0.max(at - win);
    let to = a.frames().min(at + win);
    if to - from < 2 * hi {
        return 0;
    }
    let mut m = vec![0.0f64; (to - from) as usize];
    for i in from..to {
        let mut v = 0.0;
        for ch in &a.channels {
            v += ch[i as usize] as f64;
        }
        m[(i - from) as usize] = v;
    }
    let n = m.len() as i64;
    let mut energy = 0.0;
    for i in 0..n {
        if i + hi < n {
            energy += m[i as usize] * m[i as usize];
        }
    }
    if energy <= 1.0e-12 {
        return 0;
    }
    let mut best = 0.0;
    let mut lag = 0i64;
    for l in lo..=hi {
        let mut acc = 0.0;
        for i in 0..n {
            if i + hi < n {
                acc += m[i as usize] * m[(i + l) as usize];
            }
        }
        if acc > best {
            best = acc;
            lag = l;
        }
    }
    if best / energy > 0.5 { lag } else { 0 }
}

// the position near `at` (within `radius`) where the audio best continues the audio just before `ref`
fn best_match(a: &Audio, at: i64, reference: i64, radius: i64, span: i64) -> i64 {
    let mut best = 1.0e300;
    let mut pos = at;
    for p in at - radius..=at + radius {
        if p - span < 0 || p >= a.frames() || reference - span < 0 {
            continue;
        }
        let mut d = 0.0;
        for ch in &a.channels {
            for k in 1..=span {
                let e = ch[(p - k) as usize] as f64 - ch[(reference - k) as usize] as f64;
                d += e * e;
            }
        }
        if d < best {
            best = d;
            pos = p;
        }
    }
    pos
}

#[derive(Clone)]
pub struct LoopTuneSettings {
    pub crossfade: f64,
    pub tension: f64,
    pub period_snap: i32,
    pub blur_order: i32,
    pub blur_scale: f64,
    pub blur_gain: f64,
}

impl Default for LoopTuneSettings {
    fn default() -> Self {
        Self {
            crossfade: 0.5,
            tension: 0.25,
            period_snap: 5,
            blur_order: 5,
            blur_scale: 0.0,
            blur_gain: 1.0,
        }
    }
}

/// Makes the loop (or the selection, or the whole audio) loop seamlessly.
pub fn tune_loop(doc: &mut Document, r: Range, s: &LoopTuneSettings, progress: Option<&Progress>) {
    let mut lp = if doc.has_loop() {
        Range::new(doc.loop_start, doc.loop_end)
    } else {
        or_all(doc, r)
    };
    if !r.empty() && !doc.has_loop() {
        lp = r;
    }
    lp = clamp(doc, lp);
    if lp.length() < 64 {
        return;
    }
    let sr = doc.audio.sample_rate;
    report(progress, 0.1);
    // 1. the loop end moves (by up to a pitch period, with snap > 1) to where the audio best continues into the start
    if s.period_snap > 1 {
        let period = period_at(&doc.audio, lp.end);
        let radius = if period > 0 {
            period.min((sr * 0.025) as i64) * (s.period_snap as i64 - 1) / 6
        } else {
            (sr * 0.001 * (s.period_snap - 1) as f64) as i64
        };
        if radius > 0 {
            let span = 16.max(if period > 0 { period } else { (sr * 0.005) as i64 });
            // compare what precedes the end with what precedes the start
            let e = best_match(&doc.audio, lp.end, lp.start, radius, span.min(lp.start));
            if e - lp.start > 64 {
                lp.end = e;
            }
        }
        lp.start = nearest_zero_crossing(&doc.audio, lp.start, (sr * 0.001) as i64);
    }
    report(progress, 0.4);
    // 2. crossfade: the end of the loop fades into the audio that comes before the loop start
    let frames = doc.audio.frames();
    let use_pre = lp.start >= frames - lp.end; // more audio before the start than after the end
    let available = if use_pre { lp.start } else { frames - lp.end };
    let max_fade = (lp.length() / 2).min(available.max(0));
    let fade_len = (clamp01(s.crossfade) * max_fade as f64).round() as i64;
    if fade_len > 8 {
        let tension = ((clamp01(s.tension) * 2.0 - 1.0) * 0.8) as f32;
        let blur_order = s.blur_order.clamp(1, 25);
        let gain = if blur_order > 1 { s.blur_gain.clamp(0.5, 1.5) } else { 1.0 };
        for ch in &mut doc.audio.channels {
            let at = if use_pre { lp.end - fade_len } else { lp.start };
            let other = if use_pre { lp.start - fade_len } else { lp.end };
            let mine: Vec<f32> = ch[at as usize..(at + fade_len) as usize].to_vec();
            for k in 0..fade_len {
                let t0 = tension_curve((k as f64 + 0.5) / fade_len as f64, tension);
                let towards_other = if use_pre { t0 } else { 1.0 - t0 }; // share of `other` in the blend
                // blur: several crossfades of slightly different shapes averaged
                let mut blend = 0.0;
                for o in 0..blur_order {
                    let spread = 1.0 + s.blur_scale.clamp(-1.0, 1.0) * o as f64 / blur_order.max(1) as f64;
                    let t = (0.5 + (towards_other - 0.5) * spread).clamp(0.0, 1.0);
                    blend += (1.0 - t).sqrt() * mine[k as usize] as f64
                        + t.sqrt() * ch[(other + k) as usize] as f64;
                }
                ch[(at + k) as usize] = (blend / blur_order as f64 * gain) as f32;
            }
        }
    }
    doc.loop_start = lp.start;
    doc.loop_end = lp.end;
    report(progress, 1.0);
}
