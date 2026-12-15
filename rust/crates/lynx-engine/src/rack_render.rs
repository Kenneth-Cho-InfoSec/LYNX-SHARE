//! Port of `src/core/RackRenderer.h` / `RackRenderer.cpp`, in slices: the mixer-matrix laws, the level helpers, the
//! buffer allocation, the mixer/task graphs, the FL automation timing, and now the split (render-ahead boundary),
//! the piece planning, and the serial `process` / chunk / track bodies with freeze / bounce, and the Master's level.
//!
//! Boundary: the C++ pan kernel runs in x87 extended precision (`FlVoiceProcessor.h`'s `panLaw`); this port evaluates the
//! same circular law in `f64`, so the last bits of a panned gain can differ. Instrument and effect DSP themselves are
//! not in this crate: `RackCore::process` takes the channel render as a closure (the engines of `Instruments.cpp`
//! / `lynx-instruments`), and effect-slot DSP (the `lynx-fx` engines) is documented at `process_track` — the routing,
//! summing, taps, fader glide and master mix around them are ported here.

use lynx_core::song::MixerTrack;

/// The insert's 2x2 level matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerMatrix {
    pub ll: f32,
    pub rl: f32,
    pub lr: f32,
    pub rr: f32,
}

impl Default for MixerMatrix {
    fn default() -> Self {
        Self { ll: 1.0, rl: 0.0, lr: 0.0, rr: 1.0 }
    }
}

/// FL's circular pan law (host pan law A): `pan` -1..1, gains scaled by `vol`.
pub fn pan_law(pan: f32, vol: f32) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0) as f64;
    let t = (1.0 + pan) * std::f64::consts::FRAC_PI_4;
    let quarter = std::f64::consts::FRAC_PI_4;
    let (c, s) = if t > quarter {
        // the FPU reduces above π/4 with its 66-bit π: cos t = sin(P/2 − t), sin t = cos(P/2 − t)
        let r = std::f64::consts::FRAC_PI_2 - t;
        (r.sin(), r.cos())
    } else {
        (t.cos(), t.sin())
    };
    ((c * vol as f64) as f32, (s * vol as f64) as f32)
}

/// `volume` = the fader position (0..1), `pan` -1..1, both possibly automated.
pub fn mixer_matrix(track: &MixerTrack, volume: f32, pan: f32, triangular: bool) -> MixerMatrix {
    mixer_matrix_stereo(track, volume, pan, triangular, track.stereo)
}

/// The same with the separation given (a live value) instead of `track.stereo`.
pub fn mixer_matrix_stereo(track: &MixerTrack, volume: f32, pan: f32, triangular: bool, stereo: f32) -> MixerMatrix {
    // FL keeps the fader as an int (12800 = 0 dB), the pan ±6400 and the separation ±64; LYNX keeps them /16000,
    // /6400 and /64.
    let x = volume.clamp(0.0, 1.0) * 1.25;
    let p = pan.clamp(-1.0, 1.0);
    let sep = stereo.clamp(-1.0, 1.0);
    let mut m = MixerMatrix::default();
    if x == 1.0 && p == 0.0 && sep == 0.0 {
        // FL's fast path: exactly unity
        m.ll = if track.invert_phase { -1.0 } else { 1.0 };
        m.rr = m.ll;
        m.rl = 0.0;
        m.lr = 0.0;
    } else if x == 0.0 {
        m = MixerMatrix { ll: 0.0, rl: 0.0, lr: 0.0, rr: 0.0 };
    } else {
        let ln11 = 2.3978953f32;
        let sqrt2 = 1.4142135f32;
        let sin45 = 0.70710677f32;
        let mut g = if x == 1.0 { 1.0 } else { (((x * ln11) as f64).exp() - 1.0) as f32 * 0.1 };
        if track.invert_phase {
            g = -g;
        }
        let (mut gl, mut gr);
        if triangular {
            // the louder side keeps the level
            let v = g * sqrt2 * sin45;
            if p.is_sign_negative() {
                gl = v;
                gr = (p + 1.0) * v;
            } else {
                gr = v;
                gl = (1.0 - p) * v;
            }
        } else {
            let (l, r) = pan_law(p, g * sqrt2);
            gl = l;
            gr = r;
        }
        let (mut fl, mut fr) = (0.0f32, 0.0f32); // the share of each side that folds into the other
        if p != 0.0 {
            if p < 0.0 {
                fl = 1.0 - gr / g;
            } else {
                fr = 1.0 - gl / g;
            }
        }
        if sep != 0.0 {
            // narrowing (5^s − 1)/4 (up to mono), widening linear (−1: side ×2)
            let s = if sep < 0.0 { sep } else { ((sep as f64) * 5.0f64.ln()).exp() as f32 - 1.0 } * 0.25;
            fl = (fl + s).min(1.0);
            fr = (fr + s).min(1.0);
        }
        m.rl = gl * fl * 0.5;
        m.ll = gl * (1.0 - fl * 0.5);
        m.lr = gr * fr * 0.5;
        m.rr = gr * (1.0 - fr * 0.5);
    }
    if track.swap_channels {
        // the outputs trade places
        m = MixerMatrix { ll: m.lr, rl: m.rr, lr: m.ll, rr: m.rl };
    }
    m
}

/// The matrix over a block, each coefficient gliding toward its target by at most 0.001 per sample. `from` = the
/// previous block's matrix (NaN: none). The output may be the input. Returns the matrix reached.
pub fn apply_matrix(
    in_l: &[f32],
    in_r: &[f32],
    out_l: &mut [f32],
    out_r: &mut [f32],
    n: usize,
    mut from: MixerMatrix,
    to: &MixerMatrix,
) -> MixerMatrix {
    if from.ll.is_nan() {
        from = *to;
    }
    const STEP: f32 = 0.001;
    let toward = |g: f32, target: f32| if target > g { target.min(g + STEP) } else { target.max(g - STEP) };
    let mut m = from;
    let mut i = 0;
    while i < n && m != *to {
        m = MixerMatrix {
            ll: toward(m.ll, to.ll),
            rl: toward(m.rl, to.rl),
            lr: toward(m.lr, to.lr),
            rr: toward(m.rr, to.rr),
        };
        let (a, b) = (in_l[i], in_r[i]);
        out_l[i] = m.ll * a + m.rl * b;
        out_r[i] = m.rr * b + m.lr * a;
        i += 1;
    }
    if i < n {
        if m.rl == 0.0 && m.lr == 0.0 {
            // no fold: two gains (the common case)
            for k in i..n {
                out_l[k] = in_l[k] * m.ll;
                out_r[k] = in_r[k] * m.rr;
            }
        } else {
            for k in i..n {
                let (a, b) = (in_l[k], in_r[k]);
                out_l[k] = m.ll * a + m.rl * b;
                out_r[k] = m.rr * b + m.lr * a;
            }
        }
    }
    m
}

// --- the mixer's level helpers and the rack's pure block helpers -----------------------------------------------------

use std::sync::atomic::{AtomicU32, Ordering};
use lynx_core::song::{AutomationTarget, AutomationTargetKind, ChannelDef, Song};

/// `std::atomic<float>`: the bits in an `AtomicU32`.
#[derive(Debug, Default)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    pub fn store(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
}

/// The levels a drag moves: a snapshot carries its own copy as atomics.
#[derive(Debug)]
pub struct LiveLevels {
    pub mixer_volume: Vec<AtomicF32>,
    pub mixer_pan: Vec<AtomicF32>,
    pub mixer_stereo: Vec<AtomicF32>,
    pub channel_volume: Vec<AtomicF32>,
    pub channel_pan: Vec<AtomicF32>,
    pub vca_level: Vec<AtomicF32>, // VCA faders
    pub crossfader: AtomicF32,     // Live's crossfader position (-1..1)
}

impl LiveLevels {
    pub fn new(song: &Song) -> Self {
        let mut l = Self {
            mixer_volume: (0..song.mixer.size()).map(|_| AtomicF32::default()).collect(),
            mixer_pan: (0..song.mixer.size()).map(|_| AtomicF32::default()).collect(),
            mixer_stereo: (0..song.mixer.size()).map(|_| AtomicF32::default()).collect(),
            channel_volume: (0..song.channels.size()).map(|_| AtomicF32::default()).collect(),
            channel_pan: (0..song.channels.size()).map(|_| AtomicF32::default()).collect(),
            vca_level: (0..song.vcas.len()).map(|_| AtomicF32::default()).collect(),
            crossfader: AtomicF32::default(),
        };
        l.store(song);
        l
    }

    /// False = the song's mixer or channel count differs from this snapshot's (a structural edit: rebuild instead).
    pub fn matches(&self, song: &Song) -> bool {
        self.mixer_volume.len() == song.mixer.size()
            && self.channel_volume.len() == song.channels.size()
            && self.vca_level.len() == song.vcas.len()
    }

    /// The song's values into the atomics (UI thread; the layout must match).
    pub fn store(&self, song: &Song) {
        if !self.matches(song) {
            return;
        }
        for t in 0..song.mixer.size() {
            self.mixer_volume[t].store(song.mixer[t].volume);
            self.mixer_pan[t].store(song.mixer[t].pan);
            self.mixer_stereo[t].store(song.mixer[t].stereo);
        }
        for c in 0..song.channels.size() {
            self.channel_volume[c].store(song.channels[c].volume);
            self.channel_pan[c].store(song.channels[c].pan);
        }
        for v in 0..song.vcas.len() {
            self.vca_level[v].store(song.vcas[v].level);
        }
        self.crossfader.store(song.crossfader);
    }
}

/// Constant-power pan: at center both sides are 1 (0 dB).
pub fn pan_gains(pan: f32, gain: f32) -> (f32, f32) {
    let angle = (pan + 1.0) * 0.25 * std::f32::consts::PI;
    (gain * angle.cos() * 1.41421356, gain * angle.sin() * 1.41421356)
}

/// A hosted plugin channel in a project with FL's levels: the wrapper's output gains.
pub fn fl_wrapper_gains(pan: f32, gain: f32, triangular: bool) -> (f32, f32) {
    let p = (pan.clamp(-1.0, 1.0) * 64.0).trunc() / 64.0;
    let vol = gain * 2.0;
    if triangular {
        let v = vol * 0.70710677;
        if p.is_sign_negative() { (v, (p + 1.0) * v) } else { ((1.0 - p) * v, v) }
    } else {
        pan_law(p, vol)
    }
}

pub fn peak_of(data: &[f32]) -> f32 {
    let mut peak = 0.0;
    for &x in data {
        let a = x.abs();
        peak = if a > peak { a } else { peak };
    }
    peak
}

/// The block's sum of squares (the Session mixer's RMS bars).
pub fn squares_of(data: &[f32]) -> f32 {
    let mut s = [0.0f32; 4];
    let mut i = 0;
    while i + 4 <= data.len() {
        for k in 0..4 {
            s[k] += data[i + k] * data[i + k];
        }
        i += 4;
    }
    while i < data.len() {
        s[0] += data[i] * data[i];
        i += 1;
    }
    let sum = (s[0] + s[1]) + (s[2] + s[3]);
    if sum.is_finite() { sum } else { 0.0 }
}

/// The block's sum of L·R (the Mixer's correlation bars).
pub fn products_of(l: &[f32], r: &[f32]) -> f32 {
    let n = l.len().min(r.len());
    let mut s = [0.0f32; 4];
    let mut i = 0;
    while i + 4 <= n {
        for k in 0..4 {
            s[k] += l[i + k] * r[i + k];
        }
        i += 4;
    }
    while i < n {
        s[0] += l[i] * r[i];
        i += 1;
    }
    let sum = (s[0] + s[1]) + (s[2] + s[3]);
    if sum.is_finite() { sum } else { 0.0 }
}

/// No NaN / inf in the block?
pub fn finite_block(l: &[f32], r: &[f32]) -> bool {
    let n = l.len().min(r.len());
    let mut acc_l = 0.0f32;
    let mut acc_r = 0.0f32;
    // x - x is exactly 0 for every finite x and NaN for an inf or a NaN; a NaN stays in a sum
    for i in 0..n {
        acc_l += l[i] - l[i];
        acc_r += r[i] - r[i];
    }
    !(acc_l.is_nan() || acc_r.is_nan())
}

/// Any sample above `level`?
pub fn any_above(l: &[f32], r: &[f32], level: f32) -> bool {
    let n = l.len().min(r.len());
    let mut i = 0;
    while i + 32 <= n {
        let mut m = 0.0f32;
        for k in i..i + 32 {
            let a = l[k].abs();
            let b = r[k].abs();
            m = if a > m { a } else { m };
            m = if b > m { b } else { m };
        }
        if m > level {
            return true;
        }
        i += 32;
    }
    for k in i..n {
        if l[k].abs() > level || r[k].abs() > level {
            return true;
        }
    }
    false
}

/// Every automation slot that plays `target`: the song's automation clips, then the patterns' event lanes.
pub fn slots_of_target(song: &Song, target: &AutomationTarget, out: &mut Vec<i32>) {
    out.clear();
    if target.kind == AutomationTargetKind::None {
        return;
    }
    let count = song.automations.size();
    for a in 0..count {
        if song.automations[a].target == *target {
            out.push(a as i32);
        }
    }
    let mut slot = count;
    for pattern in &song.patterns {
        for lane in &pattern.events {
            if lane.events.is_empty() || lane.target.kind == AutomationTargetKind::Tempo {
                continue;
            }
            if lane.target == *target {
                out.push(slot as i32);
            }
            slot += 1;
        }
    }
}

/// A channel's volume curve helper used by the level tests.
#[allow(dead_code)]
fn _channel_volume(c: &ChannelDef) -> f32 {
    c.volume
}

// --- buffer allocation ----------------------------------------------------------------------------------------------

pub const CHUNK_CAPACITY: usize = 512; // chunks processed at once
pub const MAX_RENDER_CHANNELS: usize = 1024;
pub const MAX_MIXER_TRACKS: usize = 501;

/// The renderer's working buffers: per channel (2 sides) and per track (2 sides) for a chunk, and each track's
/// mixed output for the piece.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Buffers {
    pub channels: i32,
    pub tracks: i32,
    pub frames: i32, // frames of each mix buffer: min (blockCapacity, chunkCapacity)
    pub channel: Vec<f32>, // channels * 2 * chunkCapacity
    pub scratch: Vec<f32>, // tracks * 2 * chunkCapacity
    pub mix: Vec<f32>,     // tracks * 2 * frames
    pub taps: Vec<f32>,    // maxSendTaps * 2 * chunkCapacity (the send-tap pool)
}

impl Buffers {
    /// The C++ `RackRenderer::makeBuffers`: the sizes clamped to the renderer's limits.
    pub fn new(channels: i32, tracks: i32, frames: i32) -> Self {
        let channels = channels.clamp(1, MAX_RENDER_CHANNELS as i32);
        let tracks = tracks.clamp(1, MAX_MIXER_TRACKS as i32);
        let frames = frames.clamp(1, CHUNK_CAPACITY as i32);
        Self {
            channels,
            tracks,
            frames,
            channel: vec![0.0; channels as usize * 2 * CHUNK_CAPACITY],
            scratch: vec![0.0; tracks as usize * 2 * CHUNK_CAPACITY],
            mix: vec![0.0; tracks as usize * 2 * frames as usize],
            taps: vec![0.0; MAX_SEND_TAPS * 2 * CHUNK_CAPACITY],
        }
    }

    fn track_offset(&self, track: i32, channel: i32, piece_offset: usize) -> Option<usize> {
        if track < 0 || track >= self.tracks || !(0..2).contains(&channel) || piece_offset as i32 >= self.frames {
            return None;
        }
        Some(((track as usize * 2 + channel as usize) * self.frames as usize) + piece_offset)
    }

    /// `RackRenderer::rawTrackBuffer`: a track's mixed output for one side, from `piece_offset`.
    pub fn raw_track(&self, track: i32, channel: i32, piece_offset: usize) -> Option<&[f32]> {
        let at = self.track_offset(track, channel, piece_offset)?;
        let end = (track as usize * 2 + channel as usize + 1) * self.frames as usize;
        Some(&self.mix[at..end])
    }

    pub fn raw_track_mut(&mut self, track: i32, channel: i32, piece_offset: usize) -> Option<&mut [f32]> {
        let at = self.track_offset(track, channel, piece_offset)?;
        let end = (track as usize * 2 + channel as usize + 1) * self.frames as usize;
        Some(&mut self.mix[at..end])
    }

    /// A channel's input buffer for one side (a whole chunk).
    pub fn channel_buffer(&self, channel: i32, side: i32) -> Option<&[f32]> {
        if channel < 0 || channel >= self.channels || !(0..2).contains(&side) {
            return None;
        }
        let at = (channel as usize * 2 + side as usize) * CHUNK_CAPACITY;
        Some(&self.channel[at..at + CHUNK_CAPACITY])
    }

    /// Where a send tap's side starts in the tap pool.
    pub fn tap_offset(tap: i32, side: i32, piece_offset: usize) -> usize {
        ((tap as usize * 2 + side as usize) * CHUNK_CAPACITY) + piece_offset
    }

    /// A send tap's buffer for one side, from `piece_offset` (a whole chunk minus the offset).
    pub fn tap_buffer(&self, tap: i32, side: i32, piece_offset: usize) -> Option<&[f32]> {
        if tap < 0 || tap as usize >= MAX_SEND_TAPS || !(0..2).contains(&side) {
            return None;
        }
        let at = Self::tap_offset(tap, side, piece_offset);
        let end = ((tap as usize * 2 + side as usize + 1) * CHUNK_CAPACITY).min(self.taps.len());
        if at >= end { None } else { Some(&self.taps[at..end]) }
    }

    pub fn tap_buffer_mut(&mut self, tap: i32, side: i32, piece_offset: usize) -> Option<&mut [f32]> {
        if tap < 0 || tap as usize >= MAX_SEND_TAPS || !(0..2).contains(&side) {
            return None;
        }
        let at = Self::tap_offset(tap, side, piece_offset);
        let end = ((tap as usize * 2 + side as usize + 1) * CHUNK_CAPACITY).min(self.taps.len());
        if at >= end { None } else { Some(&mut self.taps[at..end]) }
    }
}

// --- FL automation timing -------------------------------------------------------------------------------------------

use std::sync::OnceLock;
use lynx_core::song::PPQ;

/// LYNX ticks per FL tick for a song, 0 = LYNX's own timing.
pub fn fl_automation_ticks_of(song: &Song) -> f64 {
    // LYNX_AUTOTIME = off | <ppq> overrides (the measurement switch)
    static FORCED: OnceLock<i32> = OnceLock::new();
    let forced = *FORCED.get_or_init(|| match std::env::var("LYNX_AUTOTIME") {
        Err(_) => -1,
        Ok(e) if e == "off" => 0,
        Ok(e) => e.parse::<i32>().unwrap_or(0).max(0),
    });
    let p = if forced >= 0 { forced } else { song.fl_automation_ppq };
    if p > 0 { PPQ as f64 / p as f64 } else { 0.0 }
}

/// The cut mode: 2 = every FL tick, 1 = where a value may change, 0 = none.
pub fn fl_automation_cuts() -> i32 {
    static MODE: OnceLock<i32> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("LYNX_AUTOTIME_CUTS") {
        Err(_) => 1,
        Ok(e) if e == "all" => 2,
        Ok(e) => if e.parse::<i32>().unwrap_or(0) != 0 { 1 } else { 0 },
    })
}

/// The FL tick a sample whose song position is `tick` belongs to.
pub fn fl_tick_of(tick: f64, tps: f64, fl_t: f64) -> f64 {
    ((tick + 0.5 * tps) / fl_t + 1.0e-9).floor()
}

/// FL's tick clock: the exact running sum of samples per tick, so a tick's first sample is the same as the
/// transport's own count (no drift from rounding each tick separately).
#[derive(Clone, Debug, PartialEq)]
pub struct FlTickClock {
    pub exact: bool,
    pub origin: i64, // the FL tick that starts at grid sample 0
    pub spt: f64,
    pub bpm: f64,
    pub last: i64, // the highest relative tick computed, its sum in acc
    pub acc: f64,
    pub starts: [i64; Self::RING], // [j % RING]: where relative tick j starts (the last RING ticks)
}

impl Default for FlTickClock {
    fn default() -> Self {
        Self { exact: false, origin: 0, spt: 0.0, bpm: 0.0, last: -1, acc: 0.0, starts: [0; Self::RING] }
    }
}

impl FlTickClock {
    pub const RING: usize = 1024;

    /// The grid sample where FL tick `origin + j` starts (j >= 0).
    pub fn start(&mut self, j: i64) -> i64 {
        if j <= 0 {
            return 0;
        }
        if j <= self.last - Self::RING as i64 {
            // (further back than the ring keeps: sum again from the origin)
            self.last = -1;
        }
        while self.last < j {
            self.last += 1;
            self.acc = if self.last == 0 { 0.0 } else { self.acc + self.spt };
            self.starts[(self.last % Self::RING as i64) as usize] = self.acc.round_ties_even() as i64;
        }
        self.starts[(j % Self::RING as i64) as usize]
    }

    /// The FL tick (absolute) grid sample `pos` is in.
    pub fn tick_at(&mut self, pos: i64) -> i64 {
        let mut j = 0.max((pos as f64 / self.spt).floor() as i64);
        while self.start(j + 1) <= pos {
            j += 1;
        }
        while j > 0 && self.start(j) > pos {
            j -= 1;
        }
        self.origin + j
    }
}

// --- slot setup equality (whether a built container can be reused) --------------------------------------------------

use lynx_core::song::mixer::EffectSlot;

/// The branches and links of two slots are the same.
pub fn same_branches(a: &EffectSlot, b: &EffectSlot) -> bool {
    if a.branches.len() != b.branches.len() || a.links.len() != b.links.len() {
        return false;
    }
    for (x, y) in a.branches.iter().zip(&b.branches) {
        if x.gain != y.gain || x.chain.len() != y.chain.len() {
            return false;
        }
        for (cx, cy) in x.chain.iter().zip(&y.chain) {
            if !same_slot_setup(cx, cy) {
                return false;
            }
        }
    }
    for (x, y) in a.links.iter().zip(&b.links) {
        if x.branch != y.branch || x.source != y.source || x.target != y.target || x.param != y.param || x.curve != y.curve {
            return false;
        }
    }
    true
}

/// Everything a container bakes in when it is built.
pub fn same_slot_setup(a: &EffectSlot, b: &EffectSlot) -> bool {
    a.kind == b.kind
        && a.enabled == b.enabled
        && a.params == b.params
        && a.mix == b.mix
        && a.plugin.id == b.plugin.id
        && a.sidechain == b.sidechain
        && a.sidechain2 == b.sidechain2
        && a.send_tracks == b.send_tracks
        && a.state == b.state
        && a.sample_path == b.sample_path
        && same_branches(a, b)
}

/// A Patcher-style container is reusable only if its children's setup is unchanged.
pub fn same_container(a: &EffectSlot, b: &EffectSlot) -> bool {
    same_branches(a, b)
}

// --- the song analysis helpers ---------------------------------------------------------------------------------------

use lynx_core::song::{ClipKind, InstrumentKind};

/// Whether a channel needs the clip pitch shift: an audio-clip channel that keeps no pitch and has a pitched clip.
pub fn clip_shift_wanted(song: &Song, channel: usize) -> bool {
    if channel >= song.channels.size()
        || song.channels[channel].instrument != InstrumentKind::AudioClip
        || song.channels[channel].sampler.keep_pitch
    {
        return false;
    }
    song.playlist
        .iter()
        .any(|c| c.kind == ClipKind::Audio && c.channel == channel as i32 && c.pitch != 0.0)
}

/// Each pattern's notes by channel: `(channel, note index)` sorted.
pub fn notes_by_channel(patterns: &[lynx_core::song::pattern::Pattern]) -> Vec<Vec<(i32, u32)>> {
    let mut index = Vec::with_capacity(patterns.len());
    for p in patterns {
        let notes = &p.notes;
        let mut list: Vec<(i32, u32)> = notes.iter().enumerate().map(|(k, n)| (n.channel, k as u32)).collect();
        // (the pairs are unique: skipping the sort of an already ordered list gives the same list)
        if !list.windows(2).all(|w| w[0].0 <= w[1].0) {
            list.sort();
        }
        index.push(list);
    }
    index
}

/// The song as the voice analysis reads it, once per build (`RackRenderer.cpp` round 190gn): Pattern Blocks
/// expanded to their clips, and the fastest tempo. `ticks_per_second` is 0 when unknown (a pattern's own tempo
/// lane outside song mode finishes the plan early, as in the C++).
#[derive(Clone, Debug, Default)]
pub struct VoicePlan {
    pub expanded: Option<Song>,
    pub ticks_per_second: f64,
    pub played_notes: Vec<Vec<(i32, u32)>>,
    pub song_notes: Vec<Vec<(i32, u32)>>,
}

pub fn voice_plan(song: &Song) -> VoicePlan {
    use lynx_core::song::project::PlayMode;
    let mut plan = VoicePlan::default();
    if lynx_core::song::patternblocks::active(song) {
        let mut expanded = song.clone();
        lynx_core::song::patternblocks::expand_song(&mut expanded);
        plan.expanded = Some(expanded);
    }
    let mut bpm = song.bpm.max(1.0);
    if lynx_core::song::tempomap::active(song) {
        if song.mode != PlayMode::Song {
            return plan;
        }
        let length = (PPQ.max(song.song_length())) as f64;
        let clips = lynx_core::song::tempomap::tempo_clips(song);
        let mut t = 0.0;
        while t <= length {
            bpm = bpm.max(lynx_core::song::tempomap::tempo_at_in(song, &clips, t));
            t += PPQ as f64 / 16.0;
        }
        bpm *= 1.01;
    }
    plan.ticks_per_second = bpm * PPQ as f64 / 60.0;
    plan.song_notes = notes_by_channel(&song.patterns);
    if let Some(expanded) = &plan.expanded {
        plan.played_notes = notes_by_channel(&expanded.patterns);
    }
    plan
}

/// How many voices of channel `c` can sound at once: a bound for the pitch shifters it can use (at most 8).
/// Every note the song can play for the channel (pattern clips with repeats, audio clips, each pattern looped
/// on its own, Layer parents' notes, echo repeats; 8 when a VFX channel or an arpeggiator can move notes)
/// lasts at most `voice_seconds`, counted with a quarter beat of slack each side (plus Time › Shift) at the
/// fastest tempo. `voice_seconds` infinite (a loop) keeps all 8.
pub fn voices_at_once(song: &Song, plan: &VoicePlan, c: usize, voice_seconds: f64) -> i32 {
    const ALL: i32 = 8;
    if c >= song.channels.len() || !voice_seconds.is_finite() || song.channels[c].arp.enabled() || plan.ticks_per_second <= 0.0 {
        return ALL;
    }
    let channel = &song.channels[c];
    let ticks_per_second = plan.ticks_per_second;
    let slack = PPQ as f64 / 4.0 + (channel.misc.shift_beats as f64 * PPQ as f64).max(0.0);
    let voice_ticks = voice_seconds * ticks_per_second;
    if song.channels.iter().any(|other| other.instrument == InstrumentKind::Vfx) {
        return ALL;
    }
    let mut plays = vec![false; song.channels.len()];
    plays[c] = true;
    loop {
        let mut grew = false;
        for l in 0..song.channels.len() {
            if !plays[l] && song.channels[l].instrument == InstrumentKind::Layer {
                for &child in &song.channels[l].layer.children {
                    if child >= 0 && (child as usize) < plays.len() && plays[child as usize] {
                        if song.channels[l].arp.enabled() {
                            return ALL;
                        }
                        plays[l] = true;
                        grew = true;
                        break;
                    }
                }
            }
        }
        if !grew {
            break;
        }
    }
    let of_channel = |n: &lynx_core::song::note::Note| n.channel >= 0 && (n.channel as usize) < plays.len() && plays[n.channel as usize] && !n.slide;
    let echo_setting = &channel.misc.echo;
    let echo = if echo_setting.enabled() { echo_setting.echoes.clamp(0, 64) * if echo_setting.fat { 2 } else { 1 } } else { 0 };
    let echo_ticks = echo_setting.time_beats as f64 * PPQ as f64;
    let fat = echo_setting.fat;

    let mut edges: Vec<(f64, i32)> = Vec::new();
    let mut best = 0i32;
    // (closures borrowing edges/best mutably are spelled out below, as in the C++ lambdas)
    macro_rules! add_voice {
        ($start:expr, $ticks:expr) => {{
            edges.push(($start - slack, 1));
            edges.push(($start + $ticks + slack, -1));
        }};
    }
    macro_rules! add_note {
        ($start:expr) => {{
            add_voice!($start, voice_ticks);
            for k in 1..=echo {
                let step = if fat { (k + 1) / 2 } else { k };
                add_voice!($start + step as f64 * echo_ticks, voice_ticks);
            }
        }};
    }
    macro_rules! count {
        () => {{
            edges.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
            let mut now = 0i32;
            for &(_, delta) in &edges {
                now += delta;
                best = best.max(now);
            }
            edges.clear();
        }};
    }
    let players: Vec<i32> = (0..plays.len()).filter(|&k| plays[k]).map(|k| k as i32).collect();
    macro_rules! for_notes {
        ($by_channel:expr, $pattern:expr, $body:expr) => {{
            if let Some(by_channel) = $by_channel {
                for &ch in &players {
                    let from = by_channel.partition_point(|&(got, _)| got < ch);
                    for &(got, note_index) in &by_channel[from..] {
                        if got != ch {
                            break;
                        }
                        if let Some(note) = $pattern.notes.get(note_index as usize) {
                            $body(note);
                        }
                    }
                }
            }
        }};
    }

    let played: &Song = plan.expanded.as_ref().unwrap_or(song);
    let played_notes: &[Vec<(i32, u32)>] = if plan.expanded.is_some() { &plan.played_notes } else { &plan.song_notes };
    for clip in played.playlist.iter() {
        if clip.kind == ClipKind::Audio && clip.channel >= 0 && (clip.channel as usize) < plays.len() && plays[clip.channel as usize] {
            add_voice!(clip.start as f64, clip.length as f64 + 0.3 * ticks_per_second);
        }
        if clip.kind != ClipKind::Pattern || clip.pattern < 0 || clip.pattern as usize >= played.patterns.len() || clip.length <= 0 {
            continue;
        }
        let pattern = &played.patterns[clip.pattern as usize];
        let period = pattern.effective_length(played.meter()).max(1);
        let last_pass = (clip.offset + clip.length - 1) / period;
        for_notes!(played_notes.get(clip.pattern as usize), pattern, |n: &lynx_core::song::note::Note| {
            if !of_channel(n) {
                return;
            }
            for pass in 0..=last_pass {
                let at = n.start + pass * period;
                if pass > 0 && n.start >= period {
                    break;
                }
                if at >= clip.offset && at < clip.offset + clip.length {
                    add_note!((clip.start + at - clip.offset) as f64);
                }
            }
        });
    }
    count!();

    for p in 0..song.patterns.len() {
        let pattern = &song.patterns[p];
        let period = pattern.effective_length(song.meter()).max(1) as f64;
        let loops = (((voice_ticks + 2.0 * slack) / period).ceil() + 1.0).max(2.0);
        let mut any = false;
        for_notes!(plan.song_notes.get(p), pattern, |n: &lynx_core::song::note::Note| {
            if of_channel(n) {
                any = true;
                let mut k = 0.0;
                while k < loops {
                    add_note!(n.start as f64 + k * period);
                    k += 1.0;
                }
            }
        });
        if any {
            count!();
        }
        if best >= ALL {
            break;
        }
    }
    best.clamp(0, ALL)
}

/// Matches the new list to the old one by instance id, then keeps the old position for an item the old list did not
/// have. Returns, for each new item, its old index (-1 = none).
pub fn match_by_instance<T>(now: &[T], before: Option<&[T]>, usable: usize, id: impl Fn(&T) -> u64) -> Vec<i64> {
    let mut origin = vec![-1i64; now.len()];
    let Some(before) = before else { return origin };
    let usable = usable.min(before.len());
    let mut was_at: std::collections::BTreeMap<u64, usize> = std::collections::BTreeMap::new();
    for (k, item) in before.iter().take(usable).enumerate() {
        was_at.entry(id(item)).or_insert(k);
    }
    let mut still_there: std::collections::BTreeMap<u64, i32> = std::collections::BTreeMap::new();
    for item in now {
        *still_there.entry(id(item)).or_insert(0) += 1;
    }
    let mut taken = vec![false; usable];
    for (i, item) in now.iter().enumerate() {
        if let Some(&at) = was_at.get(&id(item)) {
            if !taken[at] {
                origin[i] = at as i64;
                taken[at] = true;
            }
        }
    }
    for i in 0..now.len().min(usable) {
        if origin[i] < 0 && !taken[i] && !still_there.contains_key(&id(&before[i])) {
            origin[i] = i as i64;
            taken[i] = true;
        }
    }
    origin
}

// --- VCA chains -----------------------------------------------------------------------------------------------------

use lynx_core::song::fader_gain;

/// Every VCA a track is a member of, following parents (a cycle stops).
pub fn vcas_of(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let n = song.vcas.len() as i32;
    for v in 0..n {
        if song.vcas[v as usize].members.binary_search(&track).is_ok() {
            let mut p = v;
            let mut guard = 0;
            while p >= 0 && p < n && guard <= n {
                if !out.contains(&p) {
                    out.push(p);
                }
                p = song.vcas[p as usize].parent;
                guard += 1;
            }
        }
    }
    out
}

/// The product of the VCA faders over a track.
pub fn vca_gain(song: &Song, track: i32) -> f32 {
    if song.vcas.is_empty() {
        return 1.0;
    }
    let mut g = 1.0;
    for v in vcas_of(song, track) {
        g *= fader_gain(song.vcas[v as usize].level);
    }
    g
}

/// A muted VCA silences its members (through a parent too).
pub fn vca_muted(song: &Song, track: i32) -> bool {
    if song.vcas.is_empty() {
        return false;
    }
    vcas_of(song, track).iter().any(|&v| song.vcas[v as usize].muted)
}

/// `RackState::applyVcas`: each insert's VCA chain, and the audible flags cleared for a muted VCA.
pub fn apply_vcas(song: &Song, mixer_audible: &mut [bool]) -> Vec<Vec<i32>> {
    if song.vcas.is_empty() {
        return Vec::new();
    }
    let mut chains = vec![Vec::new(); song.mixer.size()];
    for t in 1..song.mixer.size() as i32 {
        chains[t as usize] = vcas_of(song, t);
        if vca_muted(song, t) && (t as usize) < mixer_audible.len() {
            mixer_audible[t as usize] = false;
        }
    }
    chains
}

// --- FL change ticks ------------------------------------------------------------------------------------------------

use lynx_core::flcurve;
use lynx_core::song::Clip;

/// The FL timing of a song and the tick ranges where an automated value may change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlChangePlan {
    pub fl_tick: f64, // LYNX ticks per FL tick (0 = LYNX's own timing)
    pub fl_ppq: i32,
    pub ranges: Vec<(i64, i64)>,
}

/// `RackState::buildFlChangeTicks`: the ranges where automation values move, per FL tick.
pub fn fl_change_plan(
    song: &Song,
    count: usize,
    automation_clips: &[Vec<usize>], // per automation: Playlist clip indices
    trigger_clips: &[Vec<Clip>],     // per automation: the automation's own trigger clips
) -> FlChangePlan {
    let mut plan = FlChangePlan { fl_tick: fl_automation_ticks_of(song), fl_ppq: 0, ranges: Vec::new() };
    if plan.fl_tick > 0.0 {
        plan.fl_ppq = (PPQ as f64 / plan.fl_tick).round() as i32;
    }
    if plan.fl_tick <= 0.0 {
        return plan;
    }
    let t = plan.fl_tick;
    let tick_at_or_after = |song_tick: f64| (song_tick / t - 1.0e-9).ceil() as i64;
    let mut ranges: Vec<(i64, i64)> = Vec::new();
    for a in 0..count.min(song.automations.size()) {
        let automation = &song.automations[a];
        if automation.is_live()
            || (automation.target.kind == AutomationTargetKind::None && automation.links.is_empty())
        {
            continue;
        }
        let mut clip_ranges = |c: &Clip| {
            let (start, end, offset) = (c.start as f64, c.end() as f64, c.offset as f64);
            let k0 = tick_at_or_after(start);
            let k_end = tick_at_or_after(end);
            ranges.push((k0 - 1, k0 + 1));
            ranges.push((k_end - 1, k_end + 1));
            if automation.lfo.on {
                ranges.push((k0 - 1, k_end + 1));
                return;
            }
            let points = &automation.points;
            for i in 0..points.size().saturating_sub(1) {
                let p = points[i];
                let q = points[i + 1];
                if p.value == q.value && p.mode as i32 != flcurve::SMOOTH {
                    continue; // (a flat segment)
                }
                // (a Hold segment keeps its first value and jumps at its end: only that point counts)
                let from = start.max((if p.mode as i32 == flcurve::HOLD { q.tick } else { p.tick }) as f64 + start - offset);
                let to = end.min(q.tick as f64 + start - offset);
                if to < start || from > end {
                    continue;
                }
                ranges.push((
                    (k0 - 1).max((from / t).floor() as i64 - 1),
                    (k_end + 1).min((to / t).ceil() as i64 + 1),
                ));
            }
        };
        if let Some(list) = automation_clips.get(a) {
            for &i in list {
                if i < song.playlist.size() {
                    clip_ranges(&song.playlist[i]);
                }
            }
        }
        if let Some(list) = trigger_clips.get(a) {
            for c in list {
                clip_ranges(c);
            }
        }
    }
    ranges.sort();
    for r in ranges {
        match plan.ranges.last_mut() {
            Some(last) if r.0 <= last.1 + 1 => last.1 = last.1.max(r.1),
            _ => plan.ranges.push(r),
        }
    }
    plan
}

// --- MIDI routes (RackState::buildMidiRoutes) ---------------------------------------------------------------------

/// `RackState::MidiRoute`: one channel-to-channel MIDI route, with the port and channel it goes out on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiRoute {
    pub other: i32, // [source] -> the target channel; [target] -> the source channel
    pub port: i32,
    pub midi_channel: i32,
    pub port_only: bool, // only what the source sends on that port (a Patcher's VFX output, round 165c)
}

/// `RackState::EffectMidiRoute`: a source channel's route into a mixer slot (a Patcher, Gross Beat, Pitcher).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectMidiRoute {
    pub track: i32,
    pub slot: i32,
    pub port: i32,
    pub midi_channel: i32,
    pub port_only: bool,
}

/// `patcher::MidiPortRoute`: a port a Patcher sends on, and the MIDI channel (-1 = the sender's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiPortRoute {
    pub port: i32,
    pub midi_channel: i32,
}

/// What `vfx::readState` + `vfx::outputCount` report for a VFX channel, as the caller port supplies it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VfxMidiState {
    pub port: i32,
    pub outputs: i32,
}

/// The Patcher/VFX internals `buildMidiRoutes` reads. Boundary: they live with the Patcher/VFX ports
/// (`patcher::midiInputPorts` / `midiOutputsOf` / `vfxHostPorts`, `rack::rackOf`, `vfx::readState`,
/// `effectMidiInPort`), which lynx-core does not have yet; the route decisions over Song are ported here.
pub struct MidiRouteSources<'a> {
    pub patcher_input_ports: &'a dyn Fn(&lynx_core::song::PatcherDoc) -> Vec<i32>,
    pub patcher_outputs_of: &'a dyn Fn(&lynx_core::song::PatcherDoc, i32) -> Vec<MidiPortRoute>,
    pub patcher_vfx_host_ports: &'a dyn Fn(&lynx_core::song::PatcherDoc) -> Vec<i32>,
    /// `rack::rackOf(doc)` when it is a standalone MIDI Effect Rack: the value is whether it has children.
    pub patcher_midi_effect_rack: &'a dyn Fn(&lynx_core::song::PatcherDoc) -> Option<bool>,
    pub vfx_state: &'a dyn Fn(&ChannelDef) -> Option<VfxMidiState>,
    /// `effectMidiInPort` (Gross Beat, Pitcher): the slot's MIDI input port, or -1.
    pub effect_midi_in_port: &'a dyn Fn(&lynx_core::song::EffectSlot) -> i32,
}

/// What `RackState::buildMidiRoutes` works out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MidiRoutes {
    pub midi_targets: Vec<Vec<i32>>,
    pub midi_sources: Vec<Vec<i32>>,
    pub midi_out_channel: Vec<i32>,
    pub midi_out_targets: Vec<Vec<i32>>,
    pub midi_routes_out: Vec<Vec<MidiRoute>>,
    pub midi_routes_in: Vec<Vec<MidiRoute>>,
    pub effect_midi_routes: Vec<Vec<EffectMidiRoute>>,
    pub vfx_channels: Vec<i32>,
    pub vfx_port: Vec<i32>,
    pub port_event_channels: Vec<i32>,
    pub dashboard_channels: Vec<i32>,
    pub map_note_colour: Vec<u8>,
    pub hardware_midi_port: Vec<i32>,
    pub hardware_midi_channels: Vec<i32>,
    pub has_midi_routes: bool,
    pub has_midi_outputs: bool,
    pub has_effect_midi_routes: bool,
}

/// The MIDI ports a project has (`Song.h` patchMidiPorts).
pub const PATCH_MIDI_PORTS: i32 = 256;

struct SlotPortList {
    track: i32,
    slot: i32,
    ports: Vec<i32>,
}

#[allow(clippy::too_many_arguments)]
fn midi_send(
    song: &Song,
    src: &MidiRouteSources,
    routes: &mut MidiRoutes,
    channel_ports: &[Vec<i32>],
    slot_ports: &[SlotPortList],
    c: usize,
    port: i32,
    midi_channel: i32,
    depth: i32,
    port_only: bool,
) {
    // a Patcher that takes the port may pass it on to "To LYNX" MIDI ports: those are sent on too, a few levels deep
    let pass_on = |routes: &mut MidiRoutes, doc: &lynx_core::song::PatcherDoc| {
        if depth < 4 {
            for r in (src.patcher_outputs_of)(doc, lynx_core::song::values::patch_midi_port_pin(port)) {
                if r.port != port {
                    midi_send(song, src, routes, channel_ports, slot_ports, c, r.port, if r.midi_channel >= 0 { r.midi_channel } else { midi_channel }, depth + 1, port_only);
                }
            }
        }
    };
    if routes.midi_out_channel[c] < 0 {
        routes.midi_out_channel[c] = midi_channel;
    }
    for t in 0..song.channels.size() {
        if t == c {
            continue;
        }
        let target = &song.channels[t];
        let plugin = target.instrument == InstrumentKind::Plugin && target.plugin.midi_in_port == port;
        let patch = channel_ports.get(t).is_some_and(|ports| ports.contains(&port));
        if !plugin && !patch {
            continue;
        }
        if routes.midi_routes_out[c].iter().any(|r| r.other == t as i32 && r.port == port && r.midi_channel == midi_channel) {
            continue;
        }
        routes.midi_routes_out[c].push(MidiRoute { other: t as i32, port, midi_channel, port_only });
        routes.midi_routes_in[t].push(MidiRoute { other: c as i32, port, midi_channel, port_only });
        if !routes.midi_sources[t].contains(&(c as i32)) {
            routes.midi_sources[t].push(c as i32);
        }
        if plugin && !port_only && !routes.midi_targets[c].contains(&(t as i32)) {
            routes.midi_targets[c].push(t as i32); // (controls and program changes: the plugins)
        }
        routes.has_midi_routes = true;
        if patch {
            pass_on(routes, &target.patcher);
        }
    }
    for s in slot_ports {
        if s.ports.contains(&port)
            && !routes.effect_midi_routes[c].iter().any(|r| r.track == s.track && r.slot == s.slot && r.port == port && r.midi_channel == midi_channel)
        {
            routes.effect_midi_routes[c].push(EffectMidiRoute { track: s.track, slot: s.slot, port, midi_channel, port_only });
            routes.has_effect_midi_routes = true;
            let fx = &song.mixer[s.track as usize].effects[s.slot as usize];
            if fx.kind == EffectKind::Patcher {
                pass_on(routes, &fx.patcher);
            }
        }
    }
}

/// `RackState::buildMidiRoutes`: which channels each MIDI sender reaches (plugins on its port, Patchers taking
/// the port, mixer-slot Patchers/Gross Beat/Pitcher), with the port and channel of each route.
pub fn build_midi_routes(song: &Song, src: &MidiRouteSources) -> MidiRoutes {
    let count = song.channels.size();
    let mut routes = MidiRoutes {
        midi_targets: vec![Vec::new(); count],
        midi_sources: vec![Vec::new(); count],
        midi_out_channel: vec![-1; count],
        midi_out_targets: vec![Vec::new(); count],
        midi_routes_out: vec![Vec::new(); count],
        midi_routes_in: vec![Vec::new(); count],
        effect_midi_routes: vec![Vec::new(); count],
        vfx_port: vec![-1; count],
        map_note_colour: vec![0; count],
        hardware_midi_port: vec![-1; count],
        ..Default::default()
    };
    for c in 0..count.min(MAX_RENDER_CHANNELS) {
        let ch = &song.channels[c];
        if ch.instrument == InstrumentKind::Plugin && ch.plugin.midi_out_port >= 0 {
            routes.hardware_midi_port[c] = ch.plugin.midi_out_port.min(255);
            routes.hardware_midi_channels.push(c as i32);
        }
    }
    for c in 0..count {
        let ch = &song.channels[c];
        if ch.instrument == InstrumentKind::Plugin && ch.plugin.midi_out_port >= 0 {
            for t in 0..count {
                let tgt = &song.channels[t];
                if t != c && tgt.instrument == InstrumentKind::Plugin && tgt.plugin.midi_in_port == ch.plugin.midi_out_port {
                    routes.midi_out_targets[c].push(t as i32);
                    routes.has_midi_outputs = true;
                }
            }
        }
    }
    // the Patchers that take MIDI ports through their "From LYNX" pins (round 162)
    let mut channel_ports: Vec<Vec<i32>> = vec![Vec::new(); count];
    for (t, ch) in song.channels.iter().enumerate() {
        if ch.instrument == InstrumentKind::Patcher {
            channel_ports[t] = (src.patcher_input_ports)(&ch.patcher);
        }
    }
    let mut slot_ports: Vec<SlotPortList> = Vec::new();
    for t in 0..song.mixer.size() {
        for (k, fx) in song.mixer[t].effects.iter().enumerate() {
            if fx.kind == EffectKind::Patcher {
                let ports = (src.patcher_input_ports)(&fx.patcher);
                if !ports.is_empty() {
                    slot_ports.push(SlotPortList { track: t as i32, slot: k as i32, ports });
                }
            } else if let port @ 0.. = (src.effect_midi_in_port)(fx) {
                slot_ports.push(SlotPortList { track: t as i32, slot: k as i32, ports: vec![port] });
            }
        }
    }
    for c in 0..count {
        let ch = &song.channels[c];
        if ch.instrument == InstrumentKind::Patcher {
            // a standalone MIDI Effect Rack (round 183c, decision R1): what its chains play goes to its children only
            if let Some(has_children) = (src.patcher_midi_effect_rack)(&ch.patcher) {
                if has_children && !(src.patcher_vfx_host_ports)(&ch.patcher).is_empty() {
                    routes.port_event_channels.push(c as i32);
                }
                continue;
            }
            for r in (src.patcher_outputs_of)(&ch.patcher, 0) {
                midi_send(song, src, &mut routes, &channel_ports, &slot_ports, c, r.port, r.midi_channel.max(0), 0, false);
            }
            // its VFX nodes' outputs cabled to "To LYNX" MIDI ports (round 165c): what they play goes out there
            let ports = (src.patcher_vfx_host_ports)(&ch.patcher);
            if !ports.is_empty() {
                routes.port_event_channels.push(c as i32);
                for port in ports {
                    midi_send(song, src, &mut routes, &channel_ports, &slot_ports, c, port, 0, 0, true);
                }
            }
            continue;
        }
        if ch.instrument == InstrumentKind::Vfx {
            // a VFX channel: output k on port + k (round 164b)
            if let Some(vs) = (src.vfx_state)(ch) {
                routes.vfx_channels.push(c as i32);
                routes.vfx_port[c] = vs.port;
                for k in 0..vs.outputs {
                    if vs.port + k < PATCH_MIDI_PORTS {
                        midi_send(song, src, &mut routes, &channel_ports, &slot_ports, c, vs.port + k, 0, 0, false);
                    }
                }
            }
            continue;
        }
        if ch.instrument == InstrumentKind::Dashboard {
            // its notes and controls' MIDI (round 165)
            let settings = lynx_core::song::controlsurface::dashboard_midi(ch.plugin_state.as_slice());
            routes.midi_out_channel[c] = settings.channel;
            routes.dashboard_channels.push(c as i32);
            midi_send(song, src, &mut routes, &channel_ports, &slot_ports, c, settings.port, settings.channel, 0, false);
            continue;
        }
        if ch.instrument != InstrumentKind::MidiOut {
            continue;
        }
        // its knobs' MIDI (round 167i) goes out like a Dashboard's
        let settings = lynx_core::midiout::state_of(ch.plugin_state.as_slice());
        routes.midi_out_channel[c] = settings.channel;
        routes.map_note_colour[c] = settings.map_note_colour as u8;
        routes.dashboard_channels.push(c as i32);
        midi_send(song, src, &mut routes, &channel_ports, &slot_ports, c, settings.port, settings.channel, 0, false);
        if c < MAX_RENDER_CHANNELS {
            // the hardware outputs on its port (round 190jl)
            routes.hardware_midi_port[c] = settings.port.clamp(0, 255);
            routes.hardware_midi_channels.push(c as i32);
        }
    }
    routes
}

// --- triggered automation clips (RackState::buildTriggerClips, round 190ow) ----------------------------------------

/// FL's triggered automation (`triggerLength`): a step of no length plays the clip once, to its last point.
pub fn trigger_length(automation: &lynx_core::song::Automation, note: &lynx_core::song::Note) -> i64 {
    if note.length > 0 { note.length } else { automation.length() }
}

/// `RackState::buildTriggerClips`'s result: per automation the clips its steps/notes start, the triggered flags,
/// and whether any pattern carries such steps at all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriggerClips {
    pub clips: Vec<Vec<Clip>>,
    pub triggered: Vec<u8>,
    pub pattern_triggers: bool,
}

/// The clips the automation rows' steps/notes start in song time: each pattern clip plays its pattern's
/// auto-notes where its notes play (offset and passes), a note the clip's end cuts plays on to its own end.
pub fn build_trigger_clips(song: &Song, count: i32) -> TriggerClips {
    let count = count.max(0) as usize;
    let mut out = TriggerClips { pattern_triggers: song.patterns.iter().any(|p| !p.auto_notes.is_empty()), ..Default::default() };
    if !out.pattern_triggers {
        return out;
    }
    out.clips = vec![Vec::new(); count];
    out.triggered = vec![0; count];
    for p in &song.patterns {
        for n in p.auto_notes.iter() {
            if n.channel >= 0 && (n.channel as usize) < count && !n.muted {
                out.triggered[n.channel as usize] = 1;
            }
        }
    }
    let meter = song.meter();
    let zone_end = song.performance_zone_end();
    for c in song.playlist.iter() {
        if c.kind != ClipKind::Pattern
            || c.pattern < 0
            || c.pattern as usize >= song.patterns.len()
            || c.length <= 0
            || c.muted
            || song.is_track_muted(c.track)
            || c.start < zone_end
        {
            continue;
        }
        let pattern = &song.patterns[c.pattern as usize];
        if pattern.auto_notes.is_empty() {
            continue;
        }
        let passes = lynx_core::song::clip::clip_passes(c, pattern.effective_length(meter));
        for k in passes.first..=passes.last {
            for n in pattern.auto_notes.iter() {
                if n.muted || n.channel < 0 || n.channel as usize >= count || (passes.loops && n.start >= passes.length) {
                    continue;
                }
                let at = c.start - c.offset + if passes.loops { k * passes.length } else { 0 } + n.start;
                if at < c.start || at >= c.end() {
                    continue;
                }
                let Some(automation) = song.automations.get(n.channel as usize) else { continue };
                out.clips[n.channel as usize].push(Clip {
                    kind: ClipKind::Automation,
                    automation: n.channel,
                    start: at,
                    // (not cut at the pattern clip's end: FL plays the note on)
                    length: trigger_length(automation, n).max(1),
                    ..Default::default()
                });
            }
        }
    }
    for clips in &mut out.clips {
        clips.sort_by_key(|c| c.start); // stable, as the C++ stable_sort
    }
    out
}

/// `RackState::positional`: the automation's value follows the song position (its clips or triggered ones play).
pub fn automation_positional(automation: i32, automation_clips: &[Vec<usize>], trigger_clips: &[Vec<Clip>]) -> bool {
    automation >= 0
        && (automation as usize) < automation_clips.len()
        && (!automation_clips[automation as usize].is_empty()
            || trigger_clips.get(automation as usize).is_some_and(|c| !c.is_empty()))
}

/// `RackState::driven`: positional, or steps/notes of it exist in some pattern.
pub fn automation_driven(automation: i32, automation_clips: &[Vec<usize>], trigger_clips: &[Vec<Clip>], triggered: &[u8]) -> bool {
    automation_positional(automation, automation_clips, trigger_clips)
        || (automation >= 0 && triggered.get(automation as usize).copied().unwrap_or(0) != 0)
}

// --- automation groups and target-link slots (buildAutomationTables' slot decisions, rounds 190ov/190gw) -----------

/// The automations with clips on one target share a slot (issue #97): `groups[a]` holds the slot's automations
/// (followers first, holder last) and `followers[a]` marks one that is kept by another's slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutomationGroups {
    pub groups: Vec<Vec<i32>>,
    pub followers: Vec<u8>,
}

fn plays_clips(
    song: &Song,
    a: i32,
    zone_automations: &[u8],
    triggered: &[u8],
    automation_clips: &[Vec<usize>],
    trigger_clips: &[Vec<Clip>],
) -> bool {
    let automation = &song.automations[a as usize];
    automation_driven(a, automation_clips, trigger_clips, triggered)
        && !automation.is_live()
        && zone_automations.get(a as usize).copied().unwrap_or(0) == 0
        && automation.target.kind != lynx_core::song::AutomationTargetKind::None
        && automation.links.is_empty()
}

/// Issue #97's grouping: from the last automation backwards, an automation that plays clips gathers every earlier
/// one playing clips on the same target into its slot.
pub fn automation_groups(
    song: &Song,
    count: i32,
    zone_automations: &[u8],
    triggered: &[u8],
    automation_clips: &[Vec<usize>],
    trigger_clips: &[Vec<Clip>],
) -> AutomationGroups {
    let count = count.max(0) as usize;
    let mut out = AutomationGroups { groups: vec![Vec::new(); count], followers: vec![0; count] };
    for a in (1..count).rev() {
        if out.followers[a] != 0 || !plays_clips(song, a as i32, zone_automations, triggered, automation_clips, trigger_clips) {
            continue;
        }
        let mut group = Vec::new();
        for b in 0..a {
            if plays_clips(song, b as i32, zone_automations, triggered, automation_clips, trigger_clips)
                && song.automations[b].target == song.automations[a].target
            {
                group.push(b as i32);
                out.followers[b] = 1;
            }
        }
        if !group.is_empty() {
            group.push(a as i32);
            out.groups[a] = group;
        }
    }
    out
}

/// `triggerSlot` (round 190ow): where a triggered automation's value goes — its own slot, or its group's holder's.
pub fn trigger_slots(count: i32, followers: &[u8], groups: &[Vec<i32>], has_trigger_clips: bool, pattern_triggers: bool) -> Vec<i32> {
    let count = count.max(0) as usize;
    let mut slots = vec![-1; count];
    if !has_trigger_clips && !pattern_triggers {
        return slots;
    }
    for a in 0..count {
        slots[a] = a as i32;
        if followers.get(a).copied().unwrap_or(0) != 0 {
            for holder in a + 1..count {
                if groups.get(holder).is_some_and(|g| g.contains(&(a as i32))) {
                    slots[a] = holder as i32;
                    break;
                }
            }
        }
    }
    slots
}

/// `linkScaled`: a value through a link's scale curve (clamped to 0..1; the value itself when there is none).
pub fn link_scaled(scale: &[f32], v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if scale.len() < 2 {
        return v;
    }
    let x = v * (scale.len() - 1) as f32;
    let i = (x as usize).min(scale.len() - 2);
    let f = x - i as f32;
    (scale[i] + (scale[i + 1] - scale[i]) * f).clamp(0.0, 1.0)
}

/// One clip driving a shared link target (`RackState::LinkMember`): `link` -1 = the automation's own target.
#[derive(Clone)]
pub struct LinkMember {
    pub automation: i32,
    pub link: i32,
    pub formula: lynx_core::linkformula::Formula,
    pub scale: Vec<f32>,
}

impl LinkMember {
    /// The member for automation `a`'s link `l` (compiled from the song; a default mapping for its own target).
    pub fn from_automation(song: &Song, automation: i32, link: i32) -> Self {
        let mut member = Self { automation, link, formula: lynx_core::linkformula::Formula::default(), scale: Vec::new() };
        if link >= 0 {
            if let Some(auto) = song.automations.get(automation as usize) {
                if let Some(l) = auto.links.get(link as usize) {
                    member.formula = lynx_core::linkformula::Formula::compile(&l.formula).0;
                    member.scale = l.scale.clone();
                }
            }
        }
        member
    }
    fn through(&self, v: f32) -> f32 {
        if self.link < 0 {
            v
        } else {
            link_scaled(&self.scale, self.formula.map(v))
        }
    }
}

impl std::fmt::Debug for LinkMember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkMember").field("automation", &self.automation).field("link", &self.link).field("scale", &self.scale).finish()
    }
}

/// One target-link slot (`RackState::LinkSlot`): either one automation's one link, or every clip driving a target.
#[derive(Clone)]
pub struct LinkSlot {
    pub automation: i32, // -1: the shared slot (see members)
    pub slot: i32,
    pub formula: lynx_core::linkformula::Formula,
    pub scale: Vec<f32>,
    pub members: Vec<LinkMember>,
}

impl std::fmt::Debug for LinkSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkSlot")
            .field("automation", &self.automation)
            .field("slot", &self.slot)
            .field("scale", &self.scale)
            .field("members", &self.members)
            .finish()
    }
}

/// The shared-target link slots (round 190ov/190gw): one slot per target the links drive, numbered from
/// `first_slot`, sharing the slot with the automations of that one target (which become followers, their groups
/// cleared). Returns the slots and the next free slot number. The bind() that follows in the C++ is the caller's.
pub fn build_link_slots(
    song: &Song,
    count: i32,
    zone_automations: &[u8],
    triggered: &[u8],
    automation_clips: &[Vec<usize>],
    trigger_clips: &[Vec<Clip>],
    groups: &mut AutomationGroups,
    first_slot: i32,
    max_automations: i32,
) -> (Vec<LinkSlot>, i32) {
    let count = count.max(0) as usize;
    // (target, [(automation, link)]) in first-appearance order
    let mut shared: Vec<(lynx_core::song::AutomationTarget, Vec<(i32, i32)>)> = Vec::new();
    for a in 0..count {
        let automation = &song.automations[a];
        if automation.links.is_empty() || automation.is_live() {
            continue;
        }
        for (l, link) in automation.links.iter().enumerate() {
            let t = link.target;
            match shared.iter_mut().find(|(target, _)| *target == t) {
                Some((_, members)) => members.push((a as i32, l as i32)),
                None => shared.push((t, vec![(a as i32, l as i32)])),
            }
        }
    }
    for (target, members) in &mut shared {
        if target.kind == lynx_core::song::AutomationTargetKind::None {
            continue;
        }
        for b in 0..count {
            if plays_clips(song, b as i32, zone_automations, triggered, automation_clips, trigger_clips)
                && song.automations[b].target == *target
            {
                members.push((b as i32, -1));
                if b < groups.followers.len() {
                    groups.followers[b] = 1;
                }
                if let Some(g) = groups.groups.get_mut(b) {
                    g.clear();
                }
            }
        }
        members.sort();
    }
    let mut slots = Vec::new();
    let mut slot = first_slot;
    for (target, members) in &shared {
        let _ = target;
        if slot >= max_automations {
            break;
        }
        let mut made = LinkSlot { automation: 0, slot, formula: lynx_core::linkformula::Formula::default(), scale: Vec::new(), members: Vec::new() };
        if members.len() == 1 {
            let (first, first_link) = members[0];
            made.automation = first;
            if let Some(auto) = song.automations.get(first as usize) {
                if let Some(l) = auto.links.get(first_link as usize) {
                    made.formula = lynx_core::linkformula::Formula::compile(&l.formula).0;
                    made.scale = l.scale.clone();
                }
            }
        } else {
            made.automation = -1;
            made.members = members.iter().map(|&(a, l)| LinkMember::from_automation(song, a, l)).collect();
        }
        slots.push(made);
        slot += 1;
    }
    (slots, slot)
}

fn pick_clip<'c>(playing: &mut Option<(&'c Clip, i32)>, ended: &mut Option<(&'c Clip, i32)>, c: &'c Clip, a: i32, tick: f64) {
    if tick < c.end() as f64 {
        if playing.is_none_or(|(p, _)| c.start > p.start) {
            *playing = Some((c, a));
        }
    } else if ended.is_none_or(|(e, _)| c.end() > e.end() || (c.end() == e.end() && c.start > e.start)) {
        *ended = Some((c, a));
    }
}

/// The value of a target several clips drive (`linkGroupValueAt`), then through the playing clip's link.
pub fn link_group_value_at(song: &Song, automation_clips: &[Vec<usize>], link: &LinkSlot, tick: f64, eval_tick: f64) -> f32 {
    let mut playing: Option<(&Clip, &LinkMember)> = None;
    let mut ended: Option<(&Clip, &LinkMember)> = None;
    for member in &link.members {
        let Some(list) = automation_clips.get(member.automation as usize) else { continue };
        for &i in list {
            let Some(c) = song.playlist.get(i) else { continue };
            if tick < c.start as f64 {
                break;
            }
            if tick < c.end() as f64 {
                if playing.is_none_or(|(p, _)| c.start > p.start) {
                    playing = Some((c, member));
                }
            } else if ended.is_none_or(|(e, _)| c.end() > e.end() || (c.end() == e.end() && c.start > e.start)) {
                ended = Some((c, member));
            }
        }
    }
    if let Some((clip, member)) = playing {
        // (round 190tk: FL's timing reads the playing clip one tick on, at most at its end)
        let at = if eval_tick >= 0.0 { eval_tick.min(clip.end() as f64) } else { tick };
        let v = song.automations[member.automation as usize].play_at(at - clip.start as f64 + clip.offset as f64, at);
        return member.through(v);
    }
    if let Some((clip, member)) = ended {
        let v = song.automations[member.automation as usize].play_at((clip.length + clip.offset) as f64, clip.end() as f64);
        return member.through(v);
    }
    f32::NAN
}

/// The value an automation slot drives at `tick` (`automationValueAt`): the playing clip of its group (lowest
/// automation keeps a tie), else the last ended one, reading triggered clips by the same rule.
pub fn automation_value_at(
    song: &Song,
    slot: i32,
    tick: f64,
    eval_tick: f64,
    groups: &[Vec<i32>],
    automation_clips: &[Vec<usize>],
    trigger_clips: &[Vec<Clip>],
) -> f32 {
    let mut playing: Option<(&Clip, i32)> = None;
    let mut ended: Option<(&Clip, i32)> = None;
    let mut scan = |a: i32| {
        if let Some(list) = automation_clips.get(a as usize) {
            for &i in list {
                let Some(c) = song.playlist.get(i) else { continue };
                if tick < c.start as f64 {
                    break;
                }
                pick_clip(&mut playing, &mut ended, c, a, tick);
            }
        }
        // round 190ow (DE-123): the clips its steps / notes start play by the same rule (the one started last wins)
        if let Some(list) = trigger_clips.get(a as usize) {
            for c in list {
                if tick < c.start as f64 {
                    break;
                }
                pick_clip(&mut playing, &mut ended, c, a, tick);
            }
        }
    };
    match groups.get(slot as usize) {
        Some(group) if !group.is_empty() => {
            for &a in group {
                scan(a);
            }
        }
        _ => scan(slot),
    }
    if let Some((clip, a)) = playing {
        let at = if eval_tick >= 0.0 { eval_tick.min(clip.end() as f64) } else { tick };
        return song.automations[a as usize].play_at(at - clip.start as f64 + clip.offset as f64, at);
    }
    if let Some((clip, a)) = ended {
        return song.automations[a as usize].play_at((clip.length + clip.offset) as f64, clip.end() as f64);
    }
    f32::NAN
}

// --- automation tables: clips, lanes, binds, event lanes (RackState::buildAutomationTables) -----------------------

/// The automation clips per automation (`automationClips`, sorted by start) and the zone flags
/// (`zoneAutomations`: the automation has clips in the performance zone, which play only when launched).
pub fn build_automation_clips(song: &Song, count: i32) -> (Vec<Vec<usize>>, Vec<u8>) {
    let count = count.max(0).min(song.automations.size() as i32).min(MAX_AUTOMATIONS as i32) as usize;
    let mut clips = vec![Vec::new(); count];
    let mut zone = vec![0u8; count];
    let zone_end = song.performance_zone_end();
    for (i, c) in song.playlist.iter().enumerate() {
        if c.kind == ClipKind::Automation && c.automation >= 0 && (c.automation as usize) < count && c.length > 0 && !c.muted && !song.is_track_muted(c.track) {
            if c.start < zone_end {
                zone[c.automation as usize] = 1;
            } else {
                clips[c.automation as usize].push(i);
            }
        }
    }
    for list in &mut clips {
        list.sort_by_key(|&i| song.playlist[i].start);
    }
    (clips, zone)
}

/// One played automation lane (`RackState::LanePlay`): its automation, the same-target automations with clips
/// (where one of their clips plays, it wins over the lane), and those peers' group holder slots.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LanePlay {
    pub automation: i32,
    pub clip_peers: Vec<i32>,
    pub clip_slots: Vec<(i32, i32)>,
}

/// The lanes of unmuted tracks (round 177b): a lane automation's own clips (and triggered ones) don't play as
/// clips; its clip peers are the other automations of the same target that still have clips.
pub fn lane_automations(
    song: &Song,
    count: i32,
    automation_clips: &mut [Vec<usize>],
    trigger_clips: &mut [Vec<Clip>],
    triggered: &mut [u8],
) -> Vec<LanePlay> {
    let count = count.max(0).min(song.automations.size() as i32) as usize;
    let mut lanes: Vec<LanePlay> = Vec::new();
    for (t, track) in song.playlist_tracks.iter().enumerate() {
        for lane in &track.lanes {
            if lane.automation >= 0 && (lane.automation as usize) < count && !song.is_track_muted(t as i32) && !song.automations[lane.automation as usize].points.is_empty() {
                automation_clips[lane.automation as usize].clear();
                if let Some(list) = trigger_clips.get_mut(lane.automation as usize) {
                    list.clear();
                }
                if let Some(flag) = triggered.get_mut(lane.automation as usize) {
                    *flag = 0;
                }
                lanes.push(LanePlay { automation: lane.automation, ..Default::default() });
            }
        }
    }
    for lane in &mut lanes {
        for a in 0..count {
            if a as i32 != lane.automation
                && !automation_clips.get(a).is_none_or(|c| c.is_empty())
                && song.automations[a].target == song.automations[lane.automation as usize].target
            {
                lane.clip_peers.push(a as i32);
            }
        }
    }
    lanes
}

/// `lane.clipSlots`: a peer that is a follower takes its value from the slot that holds its group.
pub fn lane_clip_slots(lanes: &mut [LanePlay], groups: &AutomationGroups) {
    let count = groups.groups.len();
    for lane in lanes.iter_mut() {
        let peers = lane.clip_peers.clone();
        for peer in peers {
            if groups.followers.get(peer as usize).copied().unwrap_or(0) != 0 {
                for a in 0..count {
                    if groups.groups[a].contains(&peer) {
                        lane.clip_slots.push((peer, a as i32));
                        break;
                    }
                }
            }
        }
    }
}

/// The live automations' slots (`liveAutomations`).
pub fn live_automations(song: &Song, count: i32) -> Vec<i32> {
    let count = count.max(0).min(song.automations.size() as i32) as usize;
    (0..count as i32).filter(|&a| song.automations[a as usize].is_live()).collect()
}

/// `buildAutomationTables`' clip half: the clips by automation (muted ones silenced), their triggered clips,
/// and the played lanes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutomationTables {
    pub clips: Vec<Vec<usize>>,
    pub zone: Vec<u8>,
    pub triggers: TriggerClips,
    pub lanes: Vec<LanePlay>,
    pub live: Vec<i32>,
}

pub fn build_automation_tables(song: &Song, count: i32) -> AutomationTables {
    let count = count.max(0).min(song.automations.size() as i32).min(MAX_AUTOMATIONS as i32);
    let (mut clips, zone) = build_automation_clips(song, count);
    let mut triggers = build_trigger_clips(song, count);
    // a muted automation's clip light silences its clips and triggered ones (round 190ow)
    for a in 0..count.max(0) as usize {
        if song.automations[a].muted {
            clips[a].clear();
            if let Some(list) = triggers.clips.get_mut(a) {
                list.clear();
            }
            if let Some(flag) = triggers.triggered.get_mut(a) {
                *flag = 0;
            }
        }
    }
    let lanes = lane_automations(song, count, &mut clips, &mut triggers.clips, &mut triggers.triggered);
    let live = live_automations(song, count);
    AutomationTables { clips, zone, triggers, lanes, live }
}

// --- bind(): which slot drives each target ---------------------------------------------------------------------------

/// `channelPitchParam` (Song.h): a channelParam automation at this param is the channel's pitch knob.
pub const CHANNEL_PITCH_PARAM: i32 = 0x10A0;
/// FL's Envelope Controller global Mod X / Mod Y params (FlSynths.h).
pub const ENVELOPE_CONTROLLER_MOD_X_PARAM: i32 = 88;
pub const ENVELOPE_CONTROLLER_MOD_Y_PARAM: i32 = 89;

fn sytrus_automatable(param: i32) -> bool {
    // SytrusEngine.h: the main page (master level / LFO / pitch, Mod X / Y)
    (0..=2).contains(&param) || param == 18 || param == 19
}
fn harmor_automatable(param: i32) -> bool {
    // Harmor.cpp: both parts' filter 1 / 2 frequency (52, 64, 438, 450) and Mod X / Y / Z (772..774)
    param == 52 || param == 64 || param == 438 || param == 450 || (772..=774).contains(&param)
}
fn flmdw_is_channel(ch: &ChannelDef) -> bool {
    // FlmDwSampler.cpp: a Sampler channel carrying the module's values
    ch.instrument == InstrumentKind::Sampler && ch.model_params.len() >= 3 + 34 && ch.model_params[0] == 1901.0
}
fn flmslicer_is_channel(ch: &ChannelDef) -> bool {
    // FlmSlicer.cpp: a Sampler channel carrying the module's values
    ch.instrument == InstrumentKind::Sampler && ch.model_params.len() >= 3 + 7 && ch.model_params[0] == 1902.0
}
fn threeosc_is_flm(ch: &ChannelDef) -> bool {
    // ThreeOsc.cpp: an imported .flm 3x Osc (its second model param marks it)
    ch.instrument == InstrumentKind::Threeosc && ch.model_params.len() > 1 && ch.model_params[1] >= 0.5
}
fn threeosc_fl_range(k: i32) -> (i32, i32) {
    // ThreeOsc.cpp flRange: FL's raw range of a desktop 3x Osc target
    if (0..=20).contains(&k) {
        if k == 20 {
            return (0, 64);
        }
        const OSC: [(i32, i32); 7] = [(-64, 64), (0, 6), (-24, 24), (-100, 100), (-64, 64), (-50, 50), (0, 128)];
        return OSC[(k % 7) as usize];
    }
    if (24..=107).contains(&k) {
        let e = (k - 23) / 17;
        let i = (k - 23) % 17;
        let amount = if e == 0 { (-64, 64) } else if e == 4 { (-2400, 2400) } else { (-128, 128) };
        return match i {
            0 => (0, 0),     // (unscaled in FL)
            1 => (0, 1),
            6 => (0, 128),
            8 | 11 => amount,
            12 => (200, 65536),
            13 => (0, 2),
            14 | 15 | 16 => (-128, 128),
            _ => (100, 65536), // 2..5, 7, 9, 10: times
        };
    }
    if k == 110 || k == 111 {
        return (0, 256);
    }
    if k == 113 {
        return (0, 7);
    }
    (0, 0)
}
fn threeosc_is_fl_target(k: i32) -> bool {
    let (lo, hi) = threeosc_fl_range(k);
    hi > lo
}
fn threeosc_is_flm_target(k: i32) -> bool {
    // ThreeOsc.cpp isFlmTarget: k = 1..112 except 25 and 106, plus 114
    (1..=112).contains(&k) && k != 25 && k != 106 || k == 114
}

/// Whether a channelParam automation at `param` is taken by channel `ch`'s engine (`bind`'s channelParam branch,
/// round 190py and friends): the pitch knob itself is bound separately by the caller.
fn channel_param_taken(ch: &ChannelDef, param: i32) -> bool {
    use InstrumentKind::*;
    matches!(ch.instrument, Plugin | Patcher | Slayer | Soundfont)
        || (ch.instrument == MidiOut
            && (lynx_core::midicontrols::is_midi_param(param) || (0..=lynx_core::midiout::CONTROL_COUNT as i32).contains(&param)))
        || lynx_core::midicontrols::is_pitch_bend(param)
        || (ch.instrument == Controller && (param == ENVELOPE_CONTROLLER_MOD_X_PARAM || param == ENVELOPE_CONTROLLER_MOD_Y_PARAM))
        || (ch.instrument == Dashboard && (0..lynx_core::song::controlsurface::MAX_OUTPUTS).contains(&param))
        || (ch.instrument == Voltage && (0..lynx_core::song::voltage::PARAM_COUNT).contains(&param))
        || (ch.instrument == Sampler && (0..lynx_core::song::samplerparam::COUNT).contains(&param))
        || lynx_core::song::modelparams::find_param(ch.instrument, param).is_some()
        || (ch.instrument == Sytrus && sytrus_automatable(param))
        || (ch.instrument == Harmor && ch.engine_rev >= 3 && harmor_automatable(param))
        || (ch.instrument == Synth && lynx_core::song::synthparams::valid(param))
        || (flmdw_is_channel(ch) && (0x2400..0x2400 + 34).contains(&param))
        || (flmslicer_is_channel(ch) && (0x2400..0x2400 + 7).contains(&param))
        || (threeosc_is_flm(ch) && param > 0x3000 && threeosc_is_flm_target(param - 0x3000))
        || (ch.instrument == Threeosc && ch.engine_rev >= 4 && !threeosc_is_flm(ch) && threeosc_is_fl_target(param))
        || (ch.instrument == Gms && ch.model_params.len() == 1 && ch.model_params[0] == 1.0 && (0..75).contains(&param))
}

/// A hosted plugin parameter bound to a slot (`RackState::PluginParamBinding`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PluginParamBinding {
    pub automation: i32,
    pub channel: i32, // channel instrument, or
    pub track: i32,   // effect in the slot
    pub slot: i32,
    pub param: i32,
}

/// What `bind()` writes: the slot driving each target kind. `has_automation` collects every used bind (the C++
/// then overwrites it with the song's automationChunks flag once all binds are in).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutomationBinds {
    pub channel_volume: Vec<i32>,
    pub channel_pitch: Vec<i32>,
    pub channel_pan: Vec<i32>,
    pub channel_adjust: Vec<[i32; 2]>, // [pan, volume] (leveladjust)
    pub mixer_volume: Vec<i32>,
    pub mixer_pan: Vec<i32>,
    pub vca_level: Vec<i32>,
    pub effect_param: Vec<Vec<[i32; lynx_core::song::mixer::MAX_EFFECT_PARAMS]>>,
    pub effect_mix: Vec<Vec<i32>>,
    pub plugin_params: Vec<PluginParamBinding>,
    pub route_autos: Vec<RouteAuto>,
    pub mod_feed_macro: Vec<i32>,
    pub tempo_automation: i32,
    pub crossfader_automation: i32,
    pub has_automation: bool,
}

impl AutomationBinds {
    pub fn new(song: &Song) -> Self {
        let channels = song.channels.size();
        let tracks = song.mixer.size();
        Self {
            channel_volume: vec![-1; channels],
            channel_pitch: vec![-1; channels],
            channel_pan: vec![-1; channels],
            channel_adjust: vec![[-1, -1]; channels],
            mixer_volume: vec![-1; tracks],
            mixer_pan: vec![-1; tracks],
            vca_level: vec![-1; song.vcas.len()],
            effect_param: (0..tracks)
                .map(|t| vec![[-1; lynx_core::song::mixer::MAX_EFFECT_PARAMS]; song.mixer[t].effects.size()])
                .collect(),
            effect_mix: (0..tracks).map(|t| vec![-1; song.mixer[t].effects.size()]).collect(),
            mod_feed_macro: vec![-1; song.modulators.len()],
            tempo_automation: -1,
            crossfader_automation: -1,
            ..Default::default()
        }
    }
}

/// One `bind(a, t)`: binds automation slot `a` to its target. True: the bind is used (drives something).
pub fn bind_automation_target(song: &Song, binds: &mut AutomationBinds, a: i32, t: &lynx_core::song::AutomationTarget) -> bool {
    use lynx_core::song::AutomationTargetKind::*;
    let channel_ok = t.index >= 0 && (t.index as usize) < song.channels.size();
    let track_ok = t.index >= 0 && (t.index as usize) < song.mixer.size();
    let mut used = true;
    match t.kind {
        ChannelVolume => {
            if channel_ok { binds.channel_volume[t.index as usize] = a; } else { used = false; }
        }
        ChannelPan => {
            if channel_ok { binds.channel_pan[t.index as usize] = a; } else { used = false; }
        }
        ChannelAdjust => {
            // (pan and volume move live; Mod X / Y offsets are not automatable yet)
            if channel_ok && (t.param == 0 || t.param == 1) {
                binds.channel_adjust[t.index as usize][t.param as usize] = a;
            } else {
                used = false;
            }
        }
        MixerVolume => {
            if track_ok { binds.mixer_volume[t.index as usize] = a; } else { used = false; }
        }
        MixerPan => {
            if track_ok { binds.mixer_pan[t.index as usize] = a; } else { used = false; }
        }
        ChannelParam => {
            if channel_ok && t.param == CHANNEL_PITCH_PARAM {
                binds.channel_pitch[t.index as usize] = a;
            } else if channel_ok && channel_param_taken(&song.channels[t.index as usize], t.param) {
                binds.plugin_params.push(PluginParamBinding { automation: a, channel: t.index, track: 0, slot: 0, param: t.param });
            } else {
                used = false;
            }
        }
        EffectParam => {
            let slot_ok = track_ok && t.slot >= 0 && (t.slot as usize) < song.mixer[t.index as usize].effects.size();
            if !slot_ok {
                used = false;
            } else if matches!(song.mixer[t.index as usize].effects[t.slot as usize].kind, EffectKind::Plugin | EffectKind::Patcher) {
                binds.plugin_params.push(PluginParamBinding { automation: a, channel: -1, track: t.index, slot: t.slot, param: t.param });
            } else if song.mixer[t.index as usize].effects[t.slot as usize].is_substitute() {
                used = false; // the missing plugin's parameters: kept for when it is back, they don't drive the substitute
            } else if t.param >= 0 && (t.param as usize) < lynx_core::song::mixer::MAX_EFFECT_PARAMS {
                binds.effect_param[t.index as usize][t.slot as usize][t.param as usize] = a;
            } else {
                used = false;
            }
        }
        EffectMix => {
            if track_ok && t.slot >= 0 && (t.slot as usize) < song.mixer[t.index as usize].effects.size() {
                binds.effect_mix[t.index as usize][t.slot as usize] = a;
            } else {
                used = false;
            }
        }
        Tempo => binds.tempo_automation = a,
        Crossfader => binds.crossfader_automation = a,
        ModulatorMacro => {
            if t.index >= 0
                && (t.index as usize) < song.modulators.len()
                && song.modulators[t.index as usize].kind == lynx_core::song::links::ModKind::Macro
            {
                binds.mod_feed_macro[t.index as usize] = a;
            } else {
                used = false;
            }
        }
        VcaLevel => {
            if t.index >= 0 && (t.index as usize) < song.vcas.len() {
                binds.vca_level[t.index as usize] = a;
            } else {
                used = false;
            }
        }
        MixerSend => {
            if track_ok && song.routes(t.index, t.slot) {
                // the last one of the same route wins (as the loop's order makes it for the other targets)
                match binds.route_autos.iter_mut().find(|r| r.from == t.index && r.to == t.slot) {
                    Some(r) => r.slot = a,
                    Option::None => binds.route_autos.push(RouteAuto { from: t.index, to: t.slot, slot: a }),
                }
            } else {
                used = false;
            }
        }
        None => used = false,
    }
    binds.has_automation = binds.has_automation || used;
    used
}

/// `boundSlot`: the slot bound to a target (the last bind of it wins), or -1.
pub fn bound_slot(song: &Song, binds: &AutomationBinds, t: &lynx_core::song::AutomationTarget) -> i32 {
    use lynx_core::song::AutomationTargetKind::*;
    let channel_ok = t.index >= 0 && (t.index as usize) < song.channels.size();
    let track_ok = t.index >= 0 && (t.index as usize) < song.mixer.size();
    match t.kind {
        ChannelVolume => if channel_ok { binds.channel_volume[t.index as usize] } else { -1 },
        ChannelPan => if channel_ok { binds.channel_pan[t.index as usize] } else { -1 },
        ChannelAdjust => {
            if channel_ok && (t.param == 0 || t.param == 1) {
                binds.channel_adjust[t.index as usize][t.param as usize]
            } else {
                -1
            }
        }
        MixerVolume => if track_ok { binds.mixer_volume[t.index as usize] } else { -1 },
        MixerPan => if track_ok { binds.mixer_pan[t.index as usize] } else { -1 },
        EffectParam => {
            if track_ok
                && t.slot >= 0
                && (t.slot as usize) < binds.effect_param.get(t.index as usize).map_or(0, |v| v.len())
                && t.param >= 0
                && (t.param as usize) < lynx_core::song::mixer::MAX_EFFECT_PARAMS
            {
                binds.effect_param[t.index as usize][t.slot as usize][t.param as usize]
            } else {
                -1
            }
        }
        EffectMix => {
            if track_ok && t.slot >= 0 && (t.slot as usize) < binds.effect_mix.get(t.index as usize).map_or(0, |v| v.len()) {
                binds.effect_mix[t.index as usize][t.slot as usize]
            } else {
                -1
            }
        }
        MixerSend => binds.route_autos.iter().find(|r| r.from == t.index && r.to == t.slot).map_or(-1, |r| r.slot),
        ChannelParam => {
            if t.param == CHANNEL_PITCH_PARAM {
                if channel_ok { binds.channel_pitch[t.index as usize] } else { -1 }
            } else {
                let mut found = -1;
                for p in &binds.plugin_params {
                    if p.channel == t.index && p.param == t.param {
                        found = p.automation;
                    }
                }
                found
            }
        }
        VcaLevel => {
            if t.index >= 0 && (t.index as usize) < binds.vca_level.len() {
                binds.vca_level[t.index as usize]
            } else {
                -1
            }
        }
        Tempo | Crossfader | ModulatorMacro | None => -1,
    }
}

/// `hostedSlot`: a hosted plugin parameter's slot (the last bind of it wins), or -1.
pub fn hosted_slot(binds: &AutomationBinds, t: &lynx_core::song::AutomationTarget) -> i32 {
    let mut found = -1;
    for p in &binds.plugin_params {
        if if t.kind == lynx_core::song::AutomationTargetKind::ChannelParam {
            p.channel == t.index && p.param == t.param
        } else {
            p.channel < 0 && p.track == t.index && p.slot == t.slot && p.param == t.param
        } {
            found = p.automation;
        }
    }
    found
}

// --- pattern event lanes (buildAutomationTables' eventLanes / sharedLanes) -------------------------------------------

/// One pattern event lane's slot (`RackState::EventLane`): `shared` is the slot of the last lane of the same
/// target (itself when unshared).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventLane {
    pub pattern: i32,
    pub lane: i32,
    pub slot: i32,
    pub shared: i32,
}

/// `patternClips`: per pattern its clips in the Playlist, by start.
pub fn pattern_clips(song: &Song) -> Vec<Vec<usize>> {
    let mut out = vec![Vec::new(); song.patterns.len()];
    for (i, c) in song.playlist.iter().enumerate() {
        if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len() && c.length > 0 && !c.muted && !song.is_track_muted(c.track) {
            out[c.pattern as usize].push(i);
        }
    }
    for clips in &mut out {
        clips.sort_by_key(|&i| song.playlist[i].start);
    }
    out
}

/// The event lanes' slots (after the automations; the tempo is not driven by pattern events) and the shared
/// grouping (round 190om: lanes of several patterns on one target, the last one bound to it, grouped with the
/// bound slot first). Returns the lanes, the shared groups (indices into the lanes), and the next free slot.
pub fn event_lanes(song: &Song, first_slot: i32, max_automations: i32) -> (Vec<EventLane>, Vec<Vec<i32>>, i32) {
    let mut lanes: Vec<EventLane> = Vec::new();
    let mut slot = first_slot;
    for (p, pattern) in song.patterns.iter().enumerate() {
        for (l, lane) in pattern.events.iter().enumerate() {
            if lane.events.is_empty() || lane.target.kind == lynx_core::song::AutomationTargetKind::Tempo || slot >= max_automations {
                continue;
            }
            lanes.push(EventLane { pattern: p as i32, lane: l as i32, slot, shared: -1 });
            slot += 1;
        }
    }
    // lanes of several patterns on one target (the last one is bound to it): grouped, the bound slot first
    let mut by_target: Vec<(lynx_core::song::AutomationTarget, Vec<i32>)> = Vec::new();
    for i in (0..lanes.len() as i32).rev() {
        let lane = &lanes[i as usize];
        let t = song.patterns[lane.pattern as usize].events[lane.lane as usize].target;
        match by_target.iter_mut().find(|(target, _)| *target == t) {
            Some((_, group)) => group.push(i),
            None => by_target.push((t, vec![i])),
        }
    }
    by_target.sort_by_key(|(t, _)| (t.kind as i32, t.index, t.slot, t.param));
    let mut shared_lanes: Vec<Vec<i32>> = Vec::new();
    for (_, group) in by_target {
        if group.len() < 2 {
            continue;
        }
        let front_slot = lanes[group[0] as usize].slot;
        for &k in &group {
            lanes[k as usize].shared = front_slot;
        }
        shared_lanes.push(group);
    }
    (lanes, shared_lanes, slot)
}

/// `updateAutomation`'s event-lane read in Song mode: the value a lane's pattern events give at song `tick`
/// from the pattern clips playing it (sorted by start), and the start of the clip that gave it (-inf before
/// the first). Inside a clip the events play at the clip's own position, after one the value it ended with.
pub fn event_lane_value(song: &Song, pattern_clips: &[Vec<usize>], lane: &EventLane, tick: f64, pattern_length: &[i64]) -> (f32, f64) {
    let mut value = f32::NAN;
    let mut from = f64::NEG_INFINITY;
    if lane.pattern < 0 || lane.lane < 0 {
        return (value, from);
    }
    let p = lane.pattern as usize;
    let Some(pattern) = song.patterns.get(p) else { return (value, from) };
    let Some(events) = pattern.events.get(lane.lane as usize) else { return (value, from) };
    let Some(clips) = pattern_clips.get(p) else { return (value, from) };
    let period = pattern_length.get(p).copied().unwrap_or(0);
    for &i in clips {
        let Some(c) = song.playlist.get(i) else { continue };
        if tick < c.start as f64 {
            break;
        }
        let at = if tick < c.end() as f64 { tick } else { c.end() as f64 - 1.0 };
        value = events.value_at(lynx_core::song::pattern_tick_in_clip(c, at, period));
        from = c.start as f64;
    }
    (value, from)
}

/// `updateAutomation`'s event-lane values: each unshared lane writes its own slot; a target several patterns'
/// lanes drive takes the value of the pattern whose clip started last (a tie: the group's first, bound lane).
pub fn event_lane_values(
    song: &Song,
    pattern_clips: &[Vec<usize>],
    lanes: &[EventLane],
    shared_lanes: &[Vec<i32>],
    tick: f64,
    pattern_length: &[i64],
    values: &mut [f32],
) {
    for lane in lanes.iter().filter(|lane| lane.shared < 0) {
        let (v, _) = event_lane_value(song, pattern_clips, lane, tick, pattern_length);
        if lane.slot >= 0 {
            if let Some(slot) = values.get_mut(lane.slot as usize) {
                *slot = v;
            }
        }
    }
    for group in shared_lanes {
        let mut best = f64::NEG_INFINITY;
        let mut value = f32::NAN;
        for &k in group {
            let Some(lane) = lanes.get(k as usize) else { continue };
            let (v, from) = event_lane_value(song, pattern_clips, lane, tick, pattern_length);
            if from > best {
                best = from;
                value = v;
            }
        }
        if let Some(first) = group.first().and_then(|&k| lanes.get(k as usize)) {
            if first.shared >= 0 {
                if let Some(slot) = values.get_mut(first.shared as usize) {
                    *slot = value;
                }
            }
        }
    }
}

// --- the mixer graph ------------------------------------------------------------------------------------------------

use lynx_core::song::{fruity_sends_of, slot_connections, EffectKind, SlotConnections};

/// A route level knob's automation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteAuto {
    pub from: i32,
    pub to: i32,
    pub slot: i32,
}

/// One insert's input from another track (or from a send tap).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MixerInput {
    pub source: i32,
    pub delay: i32, // index into sendDelays[source]
    pub level: f32,
    pub tap: i32,        // >= 0: a Fruity Send slot's signal (send_taps[tap]) instead of the source's output
    pub automation: i32, // the route's level automation: its slot; -1 = none
    pub pre: bool,       // a pre-fader send: `tap` is the source's pre-fader signal
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SendTap {
    pub track: i32,
    pub slot: i32,
    pub target: i32,
}

/// What `RackState::buildMixerGraph` works out: the routing order, the layers and the thread split.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixerGraph {
    pub mixer_order: Vec<i32>,
    pub current_track: i32,
    pub mixer_audible: Vec<bool>,
    pub vca_chains: Vec<Vec<i32>>,
    pub mixer_inputs: Vec<Vec<MixerInput>>, // [track]; [0] = Master
    pub send_taps: Vec<SendTap>,
    pub slot_tap: Vec<Vec<i32>>, // [track][slot * MAX_SLOT_SENDS + output]
    pub pre_tap: Vec<i32>,
    pub slot_connections: Vec<Vec<SlotConnections>>,
    pub mixer_layers: Vec<Vec<i32>>,
    pub parallel: bool,
    pub threaded_channels: Vec<i32>,
    pub audio_thread_channels: Vec<i32>,
    pub threaded_layers: Vec<Vec<i32>>,
    pub audio_thread_layers: Vec<Vec<i32>>,
    pub depth: Vec<i32>,
}

/// Output pairs a slot may send to (`Song.h`'s `maxSlotSends`).
pub const MAX_SLOT_SENDS: usize = 8;
/// Fruity Send taps the graph keeps (`RackState::maxSendTaps`).
pub const MAX_SEND_TAPS: usize = 64;

/// The last insert flagged as FL's Current track.
pub fn current_track(song: &Song) -> i32 {
    for t in (1..song.mixer.size() as i32).rev() {
        if song.mixer[t as usize].current {
            return t;
        }
    }
    -1
}

/// A Patcher holding a Hardware Insert (round 165c).
pub fn patcher_uses_hardware_io(doc: &lynx_core::song::PatcherDoc) -> bool {
    doc.nodes.iter().any(|n| {
        !n.generator
            && (n.effect.kind == EffectKind::HardwareInsert
                || (n.effect.kind == EffectKind::Patcher && patcher_uses_hardware_io(&n.effect.patcher)))
    })
}

/// `RackState::buildMixerGraph`: the routing order, inputs, send taps, layers and the thread split.
pub fn build_mixer_graph(song: &Song, route_autos: &[RouteAuto]) -> MixerGraph {
    let mut g = MixerGraph::default();
    g.mixer_order = song.mixer_order();
    g.current_track = current_track(song);
    if g.current_track > 0 {
        g.mixer_order.retain(|&t| t != g.current_track);
    }
    g.mixer_audible = song.solo_audible();
    g.vca_chains = apply_vcas(song, &mut g.mixer_audible);

    let tracks = 1.max(song.mixer.size() as i32);
    g.mixer_inputs = vec![Vec::new(); tracks as usize];
    g.slot_tap = vec![Vec::new(); tracks as usize];
    g.pre_tap = vec![-1; tracks as usize];
    let mut depth = vec![0i32; tracks as usize];

    // the hosted effects' Connections: an input taken from another insert orders it like a sidechain
    g.slot_connections = vec![Vec::new(); tracks as usize];
    for t in 1..tracks {
        let effects = &song.mixer[t as usize].effects;
        for (i, fx) in effects.iter().enumerate() {
            let c = slot_connections(song, t, fx);
            if c.routed {
                g.slot_connections[t as usize].resize(effects.size(), SlotConnections::default());
                g.slot_connections[t as usize][i] = c;
            }
        }
    }
    let source_of = |g: &MixerGraph, t: i32, i: usize, side: bool| -> i32 {
        let list = &g.slot_connections[t as usize];
        let source = if i < list.len() {
            if side { list[i].side_source } else { list[i].main_source }
        } else {
            -1
        };
        if source > 0 && source < tracks && source != t { source } else { -1 }
    };

    // who listens to each track via sidechain (the source goes in an earlier layer)
    let mut sidechain_listeners: Vec<Vec<i32>> = vec![Vec::new(); tracks as usize];
    for t in 1..tracks {
        let effects = &song.mixer[t as usize].effects;
        for (i, fx) in effects.iter().enumerate() {
            for source in [fx.sidechain, fx.sidechain2, source_of(&g, t, i, false), source_of(&g, t, i, true)] {
                if source > 0 && source < tracks && source != t {
                    sidechain_listeners[source as usize].push(t);
                }
            }
        }
    }

    let order = g.mixer_order.clone();
    for t in order {
        let track = song.mixer[t as usize].clone();

        for &listener in &sidechain_listeners[t as usize] {
            depth[listener as usize] = depth[listener as usize].max(depth[t as usize] + 1);
        }

        // a route whose level knob is automated
        let route_auto = |to: i32| route_autos.iter().find(|r| r.from == t && r.to == to).map_or(-1, |r| r.slot);

        if track.to_master {
            let auto = route_auto(0);
            g.mixer_inputs[0].push(MixerInput { source: t, delay: 0, level: track.master_level, tap: -1, automation: auto, pre: false });
        }

        for (k, send) in track.sends.iter().enumerate() {
            let automation = if send.target > 0 { route_auto(send.target) } else { -1 };
            // (a send at 0 is left out, unless an automation brings it up)
            if send.target > 0
                && send.target < tracks
                && send.target != t
                && (send.level > 0.0 || automation >= 0)
            {
                // a pre-fader send pulls the insert's pre-fader tap, made on its first such send
                let mut tap = -1;
                if send.pre {
                    if g.pre_tap[t as usize] < 0 && g.send_taps.len() < MAX_SEND_TAPS {
                        g.pre_tap[t as usize] = g.send_taps.len() as i32;
                        g.send_taps.push(SendTap { track: t, slot: -1, target: 0 });
                    }
                    tap = g.pre_tap[t as usize];
                }
                g.mixer_inputs[send.target as usize].push(MixerInput {
                    source: t,
                    delay: k as i32 + 1,
                    level: send.level,
                    tap,
                    automation,
                    pre: tap >= 0,
                });
                depth[send.target as usize] = depth[send.target as usize].max(depth[t as usize] + 1);
            }
        }

        // Fruity Send slots: their own signal, delay lines after the sends'
        let taps = fruity_sends_of(song, t);
        for (j, tap) in taps.iter().enumerate() {
            if g.send_taps.len() >= MAX_SEND_TAPS {
                break;
            }
            let (slot, target) = (tap.slot, tap.target);
            if t as usize >= g.slot_tap.len() {
                g.slot_tap.resize(t as usize + 1, Vec::new());
            }
            // (two entries per slot: its outputs 0 and 1, the Transmitter's transient / sustain sends)
            let key = slot as usize * MAX_SLOT_SENDS + tap.output as usize;
            if key >= g.slot_tap[t as usize].len() {
                g.slot_tap[t as usize].resize(key + 1, -1);
            }
            g.slot_tap[t as usize][key] = g.send_taps.len() as i32;
            g.mixer_inputs[target as usize].push(MixerInput {
                source: t,
                delay: 1 + track.sends.len() as i32 + j as i32,
                level: 1.0,
                tap: g.send_taps.len() as i32,
                automation: -1,
                pre: false,
            });
            g.send_taps.push(SendTap { track: t, slot, target });
            depth[target as usize] = depth[target as usize].max(depth[t as usize] + 1);
        }
    }

    g.mixer_layers.clear();
    for &t in &g.mixer_order {
        let d = depth[t as usize] as usize;
        if g.mixer_layers.len() <= d {
            g.mixer_layers.resize(d + 1, Vec::new());
        }
        g.mixer_layers[d].push(t);
    }

    // splitting across threads only pays with plugins or many channels
    let plugins = song.channels.iter().filter(|c| c.instrument == InstrumentKind::Plugin).count();
    let mut plugin_effects = 0;
    for t in song.mixer.iter() {
        plugin_effects += t.effects.iter().filter(|e| e.kind == EffectKind::Plugin).count();
    }
    g.parallel = plugins + plugin_effects >= 2 || song.channels.size() >= 24;

    // plugins whose "Allow threaded processing" is off pin their channel / insert to the audio thread
    for c in 0..song.channels.size() as i32 {
        let ch = &song.channels[c as usize];
        let pinned = (ch.instrument == InstrumentKind::Plugin && !ch.plugin.threaded)
            || (ch.instrument == InstrumentKind::Patcher && patcher_uses_hardware_io(&ch.patcher));
        if pinned {
            g.audio_thread_channels.push(c);
        } else {
            g.threaded_channels.push(c);
        }
    }
    g.threaded_layers = vec![Vec::new(); g.mixer_layers.len()];
    g.audio_thread_layers = vec![Vec::new(); g.mixer_layers.len()];
    for (d, layer) in g.mixer_layers.clone().iter().enumerate() {
        for &t in layer {
            let effects = &song.mixer[t as usize].effects;
            let pinned = !song.mixer[t as usize].threaded
                || effects.iter().any(|e| {
                    (e.kind == EffectKind::Plugin && !e.plugin.threaded)
                        || e.kind == EffectKind::HardwareInsert
                        || (e.kind == EffectKind::Patcher && patcher_uses_hardware_io(&e.patcher))
                });
            if pinned {
                g.audio_thread_layers[d].push(t);
            } else {
                g.threaded_layers[d].push(t);
            }
        }
    }
    g.depth = depth;
    g
}

// --- the task graph -------------------------------------------------------------------------------------------------

/// The render task graph: one task per channel, then one per insert (1..), with the edges a source must run before
/// its destination.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskGraph {
    pub graph_channels: i32,
    pub track_channels: Vec<Vec<i32>>, // per mixer track: the channels feeding it
    pub graph_ok: bool,
    pub graph_indegree: Vec<i32>,
    pub graph_next_start: Vec<i32>,
    pub graph_next: Vec<i32>,
    pub graph_roots: Vec<i32>,
    pub graph_fused: Vec<i32>, // a serial insert chain: the insert this one runs itself
    pub graph_fused_count: i32,
}

/// `RackState::buildTaskGraph`: the channels and inserts as a DAG, or not (a pinned unit, FL's Current track or a
/// cycle keeps the layered path).
pub fn build_task_graph(song: &Song, g: &MixerGraph) -> TaskGraph {
    let tracks = 1.max(song.mixer.size() as i32);
    let mut out = TaskGraph::default();
    out.graph_channels = song.channels.size().min(MAX_RENDER_CHANNELS) as i32;
    out.track_channels = vec![Vec::new(); tracks as usize];
    for c in 0..out.graph_channels {
        let t = song.channels[c as usize].mixer_track.clamp(0, tracks - 1);
        out.track_channels[t as usize].push(c);
    }

    let pinned = !g.audio_thread_channels.is_empty()
        || g.audio_thread_layers.iter().any(|l| !l.is_empty());
    if pinned || g.current_track > 0 {
        // (with FL's Current track, the layers run the mixer)
        return out;
    }

    let tasks = (out.graph_channels + tracks - 1) as usize;
    let track_task = |t: i32| out.graph_channels + t - 1;
    let mut next: Vec<Vec<i32>> = vec![Vec::new(); tasks];
    let mut ok = true;
    let mut edge = |next: &mut Vec<Vec<i32>>, ok: &mut bool, from: i32, to: i32| {
        // the layers run a source in an earlier layer than its destination; a cycle breaks that
        if g.depth[to as usize] <= g.depth[from as usize] {
            *ok = false;
        }
        next[track_task(from) as usize].push(track_task(to));
    };

    for c in 0..out.graph_channels {
        let t = song.channels[c as usize].mixer_track.clamp(0, tracks - 1);
        if t > 0 {
            next[c as usize].push(track_task(t));
        }
    }
    for t in 1..tracks {
        for input in &g.mixer_inputs[t as usize] {
            if input.source > 0 && input.source < tracks && input.source != t {
                edge(&mut next, &mut ok, input.source, t);
            }
        }
        let effects = &song.mixer[t as usize].effects;
        let connections = &g.slot_connections[t as usize];
        for (i, fx) in effects.iter().enumerate() {
            let main = if i < connections.len() { connections[i].main_source } else { -1 };
            let side = if i < connections.len() { connections[i].side_source } else { -1 };
            for source in [fx.sidechain, fx.sidechain2, main, side] {
                if source > 0 && source < tracks && source != t {
                    edge(&mut next, &mut ok, source, t);
                }
            }
        }
    }
    if !ok {
        return out;
    }

    out.graph_indegree = vec![0; tasks];
    out.graph_next_start = vec![0; tasks + 1];
    for i in 0..tasks {
        let n = &mut next[i];
        n.sort();
        n.dedup();
        out.graph_next_start[i + 1] = out.graph_next_start[i] + n.len() as i32;
        for &j in n.iter() {
            out.graph_next.push(j);
            out.graph_indegree[j as usize] += 1;
        }
    }
    // the channels first, then the inserts nothing feeds
    for i in 0..tasks {
        if out.graph_indegree[i] == 0 {
            out.graph_roots.push(i as i32);
        }
    }
    // serial chains: an insert whose only successor is an insert fed by nothing else runs that insert itself
    out.graph_fused = vec![-1; tasks];
    let chains_on = env_flag_on(std::env::var("LYNX_CHAINS").ok().as_deref()); // (LYNX_CHAINS: `atoi` semantics, as in the C++)
    if chains_on {
        for i in out.graph_channels as usize..tasks {
            if out.graph_next_start[i + 1] - out.graph_next_start[i] == 1 {
                let j = out.graph_next[out.graph_next_start[i] as usize];
                if out.graph_indegree[j as usize] == 1 {
                    out.graph_fused[i] = j;
                    out.graph_fused_count += 1;
                }
            }
        }
    }
    out.graph_ok = true;
    out
}

/// The FL tick of a piece (exact on the grid; else from its song position).
pub fn fl_tick_of_piece(clock: &mut FlTickClock, fl_tick: f64, tick: f64, grid_pos: i64, tps: f64) -> i64 {
    if clock.exact && grid_pos >= 0 {
        return clock.tick_at(grid_pos);
    }
    fl_tick_of(tick, tps, fl_tick) as i64
}

/// The samples from a piece's start to FL tick `to`.
pub fn samples_to_fl_tick_at(clock: &mut FlTickClock, fl_tick: f64, tick: f64, grid_pos: i64, tps: f64, to: i64) -> i32 {
    if clock.exact && grid_pos >= 0 {
        let s = if to >= clock.origin { clock.start(to - clock.origin) - grid_pos } else { 1 };
        return s.clamp(1, 1_000_000_000) as i32;
    }
    let s = ((to as f64 * fl_tick - tick) / tps - 0.5 - 1.0e-9).ceil();
    if s >= 1.0e9 { 1_000_000_000 } else { 1.max(s as i32) }
}

/// Whether grid sample `grid_pos` is the first sample of an FL tick a piece is cut at (mode 2: any, mode 1: one where
/// a value may change).
pub fn fl_cut_starts_at(
    clock: &mut FlTickClock,
    fl_tick: f64,
    changes: &[(i64, i64)],
    tick: f64,
    grid_pos: i64,
    tps: f64,
    mode: i32,
) -> bool {
    let k = fl_tick_of_piece(clock, fl_tick, tick, grid_pos, tps);
    let first = if clock.exact && grid_pos >= 0 {
        k >= clock.origin && clock.start(k - clock.origin) == grid_pos
    } else {
        fl_tick_of(tick - tps, tps, fl_tick) < k as f64
    };
    if !first {
        return false;
    }
    if mode == 2 {
        return true;
    }
    fl_in_range(clock, fl_tick, changes, tick, grid_pos, tps)
}

/// Whether the FL tick of a position is inside the change ranges.
pub fn fl_in_range(
    clock: &mut FlTickClock,
    fl_tick: f64,
    changes: &[(i64, i64)],
    tick: f64,
    grid_pos: i64,
    tps: f64,
) -> bool {
    let k = fl_tick_of_piece(clock, fl_tick, tick, grid_pos, tps);
    let it = changes.partition_point(|r| r.1 < k);
    it < changes.len() && changes[it].0 <= k
}

/// How many samples from a piece's start to the first sample of the FL tick it is cut at.
pub fn samples_to_fl_cut(
    clock: &mut FlTickClock,
    fl_tick: f64,
    changes: &[(i64, i64)],
    tick: f64,
    grid_pos: i64,
    tps: f64,
    mode: i32,
) -> i32 {
    let k = fl_tick_of_piece(clock, fl_tick, tick, grid_pos, tps) + 1;
    let mut c = k;
    if mode != 2 {
        let it = changes.partition_point(|r| r.1 < k);
        if it == changes.len() {
            return 1_000_000_000;
        }
        c = k.max(changes[it].0);
    }
    samples_to_fl_tick_at(clock, fl_tick, tick, grid_pos, tps, c)
}

// --- touched / released automation slots ----------------------------------------------------------------------------

/// The automation slots a control takes over while recording or after the user moved it, and the evaluated values.
pub struct SlotOverrides {
    overridden: [AtomicU32; Self::MAX / 32],
    released: [AtomicU32; Self::MAX / 32],
    any_overridden: std::sync::atomic::AtomicBool,
    any_released: std::sync::atomic::AtomicBool,
    release_was_playing: bool, // (audio thread) the last chunk played
    keep_released_on_play: std::sync::atomic::AtomicBool,
    values: Vec<AtomicF32>, // NaN = not evaluated yet (the control's own value)
}

impl Default for SlotOverrides {
    fn default() -> Self {
        Self::new()
    }
}

impl SlotOverrides {
    pub const MAX: usize = 1024;

    pub fn new() -> Self {
        Self {
            overridden: std::array::from_fn(|_| AtomicU32::new(0)),
            released: std::array::from_fn(|_| AtomicU32::new(0)),
            any_overridden: std::sync::atomic::AtomicBool::new(false),
            any_released: std::sync::atomic::AtomicBool::new(false),
            release_was_playing: false,
            keep_released_on_play: std::sync::atomic::AtomicBool::new(false),
            values: (0..Self::MAX).map(|_| AtomicF32::new(f32::NAN)).collect(),
        }
    }

    fn bits(slots: &[i32]) -> [u32; Self::MAX / 32] {
        let mut bits = [0u32; Self::MAX / 32];
        for &s in slots {
            if s >= 0 && (s as usize) < Self::MAX {
                bits[s as usize / 32] |= 1 << (s as u32 % 32);
            }
        }
        bits
    }

    pub fn set_overridden_slots(&self, slots: &[i32]) {
        let bits = Self::bits(slots);
        for (i, b) in bits.iter().enumerate() {
            self.overridden[i].store(*b, Ordering::Relaxed);
        }
        self.any_overridden.store(!slots.is_empty(), Ordering::Release);
    }

    pub fn set_released_slots(&self, slots: &[i32]) {
        let bits = Self::bits(slots);
        for (i, b) in bits.iter().enumerate() {
            self.released[i].store(*b, Ordering::Relaxed);
        }
        self.any_released.store(!slots.is_empty(), Ordering::Release);
    }

    /// Live's override: the released slots stay released when playback starts.
    pub fn set_keep_released_on_play(&self, keep: bool) {
        self.keep_released_on_play.store(keep, Ordering::Relaxed);
    }

    pub fn is_slot_overridden(&self, slot: i32) -> bool {
        if slot < 0 || slot as usize >= Self::MAX {
            return false;
        }
        let bit = 1u32 << (slot as u32 % 32);
        let w = slot as usize / 32;
        ((self.overridden[w].load(Ordering::Relaxed) | self.released[w].load(Ordering::Relaxed)) & bit) != 0
    }

    /// Clears the evaluated values of every touched or released slot (back to the control's own value).
    pub fn clear_overridden_values(&self) {
        let touched = self.any_overridden.load(Ordering::Acquire);
        let moved = self.any_released.load(Ordering::Acquire);
        if !touched && !moved {
            return;
        }
        for w in 0..Self::MAX / 32 {
            let bits = (if touched { self.overridden[w].load(Ordering::Relaxed) } else { 0 })
                | (if moved { self.released[w].load(Ordering::Relaxed) } else { 0 });
            if bits == 0 {
                continue;
            }
            for b in 0..32 {
                if bits & (1 << b) != 0 {
                    self.values[w * 32 + b].store(f32::NAN);
                }
            }
        }
    }

    /// A play chunk starts: playback starting puts every control the user moved back under its automation.
    pub fn on_play(&mut self, playing: bool) {
        if playing
            && !self.release_was_playing
            && self.any_released.load(Ordering::Relaxed)
            && !self.keep_released_on_play.load(Ordering::Relaxed)
        {
            for w in &self.released {
                w.store(0, Ordering::Relaxed);
            }
            self.any_released.store(false, Ordering::Relaxed);
        }
        self.release_was_playing = playing;
    }

    pub fn value(&self, slot: i32) -> f32 {
        if slot < 0 || slot as usize >= Self::MAX {
            return f32::NAN;
        }
        self.values[slot as usize].load()
    }
    pub fn set_value(&self, slot: i32, v: f32) {
        if slot >= 0 && (slot as usize) < Self::MAX {
            self.values[slot as usize].store(v);
        }
    }
}

// --- per-unit process times -----------------------------------------------------------------------------------------

use std::sync::atomic::{AtomicBool, AtomicU64};

/// The Plugin monitor's / profiler's per-unit counters.
pub struct ProcessTimes {
    pub enabled: AtomicBool,
    pub channel_ns: Vec<AtomicU64>,
    pub effect_ns: Vec<AtomicU64>, // [track * MAX_EFFECT_SLOTS + slot]
    pub audio_ns: AtomicU64,       // duration of the audio rendered while enabled
    pub wall_ns: AtomicU64,        // time the whole rack took for it
    pub channel_longest_ns: Vec<AtomicU32>,
    pub effect_longest_ns: Vec<AtomicU32>,
    pub channel_spikes: Vec<AtomicU32>,
    pub effect_spikes: Vec<AtomicU32>,
}

impl Default for ProcessTimes {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessTimes {
    pub const CHANNELS: usize = 1024;
    pub const EFFECT_SLOTS: usize = MAX_MIXER_TRACKS * 25;
    pub const METER_OUTPUTS: usize = 14;

    pub fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            channel_ns: (0..Self::CHANNELS).map(|_| AtomicU64::new(0)).collect(),
            effect_ns: (0..Self::EFFECT_SLOTS).map(|_| AtomicU64::new(0)).collect(),
            audio_ns: AtomicU64::new(0),
            wall_ns: AtomicU64::new(0),
            channel_longest_ns: (0..Self::CHANNELS).map(|_| AtomicU32::new(0)).collect(),
            effect_longest_ns: (0..Self::EFFECT_SLOTS).map(|_| AtomicU32::new(0)).collect(),
            channel_spikes: (0..Self::CHANNELS).map(|_| AtomicU32::new(0)).collect(),
            effect_spikes: (0..Self::EFFECT_SLOTS).map(|_| AtomicU32::new(0)).collect(),
        }
    }

    /// One timed call of an instrument (`channel` = true, `key` = its channel) or effect slot
    /// (`key` = track * slots + slot): `spent` ns for `audio` ns of sound.
    pub fn add_call(&self, channel: bool, key: usize, spent: u64, audio: u64) {
        let (sum, longest, spikes) = if channel {
            if key >= self.channel_ns.len() {
                return;
            }
            (&self.channel_ns[key], &self.channel_longest_ns[key], &self.channel_spikes[key])
        } else {
            if key >= self.effect_ns.len() {
                return;
            }
            (&self.effect_ns[key], &self.effect_longest_ns[key], &self.effect_spikes[key])
        };
        sum.fetch_add(spent, Ordering::Relaxed);
        let value = spent.min(u32::MAX as u64) as u32;
        let mut seen = longest.load(Ordering::Relaxed);
        while value > seen
            && longest.compare_exchange_weak(seen, value, Ordering::Relaxed, Ordering::Relaxed).is_err()
        {}
        if audio > 0 && spent * 2 > audio {
            spikes.fetch_add(1, Ordering::Relaxed);
        }
    }
}

// --- stepsSlides (RackRenderer.cpp) --------------------------------------------------------------------------------

/// Whether an instrument kind's slide notes step on FL ticks (`RackRenderer::stepsSlides`; issue #236 slide law).
pub fn steps_slides(kind: InstrumentKind) -> bool {
    use InstrumentKind::*;
    matches!(
        kind,
        Sampler
            | Sakura
            | Drumpad
            | Boobass
            | Drumsynth
            | Harmless
            | Sytrus
            | Harmor
            | Gms
            | Morphine
            | Ogun
            | Minisynth
            | Dx10
            | Kepler
            | Poizone
            | Fruitkick
            | Bassdrum
            | Toxic
            | Threeosc
            | Autogun
            | Transistorbass
            | Simsynth
            | Plucked
            | Beepmap
            | Sawer
            | Flkeys
            | Granulizer
            | Drumaxx
            | Slayer
            | Directwave
            | Patcher
            | Soundfont
            | KeplerExo
            | Wavetraveller
            | Fruityslicer
            | Slicex
            | Fpc
    )
}

// --- the render-ahead split (RackRenderer.h `Split` / `SplitBlock`, RackRenderer.cpp export/import) -----------------

/// Boundary slots a split may name.
pub const SPLIT_MAX_SLOTS: usize = 256;
/// Chunks a split block may hold.
pub const SPLIT_MAX_CHUNKS: usize = 64;

/// What a boundary slot carries: a channel's, an insert's, or a send tap's output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitKind {
    Channel,
    Track,
    Tap,
}

/// Two renderers share one rack, each channel and insert rendered by exactly one of them; a `Split` names the other
/// renderer's units and the boundary units of the part rendered ahead that a live insert takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub foreign_channel: Vec<u8>, // 1 = the other renderer renders this channel
    pub foreign_track: Vec<u8>,   // ... this insert (0 = the Master)
    pub channel_slot: Vec<i16>,   // its boundary slot, -1 = none
    pub track_slot: Vec<i16>,
    pub tap_slot: Vec<i16>,
    pub slot_kind: Vec<SplitKind>,
    pub slot_unit: Vec<i16>,
    pub slots: i32,
    pub exports: bool, // true: this renderer writes the boundary (it renders ahead); false: it reads it
}

impl Default for Split {
    fn default() -> Self {
        Self::new()
    }
}

impl Split {
    pub fn new() -> Self {
        Self {
            foreign_channel: vec![0; MAX_RENDER_CHANNELS],
            foreign_track: vec![0; MAX_MIXER_TRACKS],
            channel_slot: vec![-1; MAX_RENDER_CHANNELS],
            track_slot: vec![-1; MAX_MIXER_TRACKS],
            tap_slot: vec![-1; MAX_SEND_TAPS],
            slot_kind: vec![SplitKind::Channel; SPLIT_MAX_SLOTS],
            slot_unit: vec![0; SPLIT_MAX_SLOTS],
            slots: 0,
            exports: false,
        }
    }

    pub fn clear(&mut self) {
        self.foreign_channel.iter_mut().for_each(|v| *v = 0);
        self.foreign_track.iter_mut().for_each(|v| *v = 0);
        self.channel_slot.iter_mut().for_each(|v| *v = -1);
        self.track_slot.iter_mut().for_each(|v| *v = -1);
        self.tap_slot.iter_mut().for_each(|v| *v = -1);
        self.slots = 0;
        self.exports = false;
    }

    pub fn foreign_channel(&self, c: i32) -> bool {
        c >= 0 && (c as usize) < MAX_RENDER_CHANNELS && self.foreign_channel[c as usize] != 0
    }
    pub fn foreign_track(&self, t: i32) -> bool {
        t >= 0 && (t as usize) < MAX_MIXER_TRACKS && self.foreign_track[t as usize] != 0
    }

    pub fn slot_of(&self, kind: SplitKind, unit: i32) -> i16 {
        match kind {
            SplitKind::Channel if unit >= 0 && (unit as usize) < self.channel_slot.len() => self.channel_slot[unit as usize],
            SplitKind::Track if unit >= 0 && (unit as usize) < self.track_slot.len() => self.track_slot[unit as usize],
            SplitKind::Tap if unit >= 0 && (unit as usize) < self.tap_slot.len() => self.tap_slot[unit as usize],
            _ => -1,
        }
    }

    /// Names a boundary unit (the partition's `addSlot`): false = the slot table is full.
    pub fn add_slot(&mut self, kind: SplitKind, unit: i32) -> bool {
        let slot = match kind {
            SplitKind::Channel => {
                if unit < 0 || unit as usize >= self.channel_slot.len() {
                    return false;
                }
                &mut self.channel_slot[unit as usize]
            }
            SplitKind::Track => {
                if unit < 0 || unit as usize >= self.track_slot.len() {
                    return false;
                }
                &mut self.track_slot[unit as usize]
            }
            SplitKind::Tap => {
                if unit < 0 || unit as usize >= self.tap_slot.len() {
                    return false;
                }
                &mut self.tap_slot[unit as usize]
            }
        };
        if *slot >= 0 {
            return true;
        }
        if self.slots as usize >= SPLIT_MAX_SLOTS {
            return false;
        }
        *slot = self.slots as i16;
        self.slot_kind[self.slots as usize] = kind;
        self.slot_unit[self.slots as usize] = unit as i16;
        self.slots += 1;
        true
    }
}

/// The boundary a block of the part rendered ahead writes, chunk by chunk; the live renderer reads it where the
/// unit would have run. Owned storage (the C++ points into the ring's pool).
#[derive(Clone, Debug, PartialEq)]
pub struct SplitBlock {
    pub audio: Vec<f32>, // slot s, side d: audio + (s * 2 + d) * stride, each chunk at its offset in the block
    pub stride: i32,
    pub flags: Vec<u8>, // [chunk * SPLIT_MAX_SLOTS + slot]
    pub chunks: i32,
    pub chunk_offset: [i32; SPLIT_MAX_CHUNKS],
}

impl SplitBlock {
    pub fn new(stride: i32) -> Self {
        let stride = stride.max(0) as usize;
        Self {
            audio: vec![0.0; SPLIT_MAX_SLOTS * 2 * stride],
            stride: stride as i32,
            flags: vec![0; SPLIT_MAX_CHUNKS * SPLIT_MAX_SLOTS],
            chunks: 0,
            chunk_offset: [0; SPLIT_MAX_CHUNKS],
        }
    }

    pub fn flag(&self, chunk: i32, slot: i32) -> u8 {
        if chunk < 0 || slot < 0 {
            return 0;
        }
        let at = chunk as usize * SPLIT_MAX_SLOTS + slot as usize;
        self.flags.get(at).copied().unwrap_or(0)
    }
}

/// `RackRenderer::splitRow`: the chunk row for `live_offset`, or -1 when the boundary did not line up.
pub fn split_row(block: &SplitBlock, split_chunk: i32, live_offset: i32) -> i32 {
    if split_chunk < 0
        || split_chunk as usize >= SPLIT_MAX_CHUNKS
        || split_chunk >= block.chunks
        || block.chunk_offset[split_chunk as usize] != live_offset
    {
        -1
    } else {
        split_chunk
    }
}

/// `RackRenderer::exportSplit`: writes the boundary slots of one chunk (zeros for a silent unit, always written).
/// Source flags: `channel_silent`, `track_active`, `tap_active` (the C++ members).
pub fn export_split(
    split: &Split,
    block: &mut SplitBlock,
    buffers: &Buffers,
    split_chunk: i32,
    live_offset: i32,
    src_offset: i32,
    n: i32,
    channel_silent: &[u8],
    track_active: &[u8],
    tap_active: &[u8],
) {
    if split_chunk >= 0 && (split_chunk as usize) < SPLIT_MAX_CHUNKS {
        block.chunk_offset[split_chunk as usize] = live_offset;
        block.chunks = split_chunk + 1;
    }
    let row = split_chunk.min(SPLIT_MAX_CHUNKS as i32 - 1).max(0) as usize;
    let n = n.max(0) as usize;
    for s in 0..split.slots.max(0) as usize {
        let u = split.slot_unit[s] as i32;
        let (flag, src_l, src_r): (u8, Option<&[f32]>, Option<&[f32]>) = match split.slot_kind[s] {
            SplitKind::Channel => {
                let flag = channel_silent.get(u as usize).copied().unwrap_or(1);
                if flag == 0 {
                    (flag, buffers.channel_buffer(u, 0), buffers.channel_buffer(u, 1))
                } else {
                    (flag, None, None)
                }
            }
            SplitKind::Track => {
                let flag = track_active.get(u as usize).copied().unwrap_or(0);
                if flag != 0 {
                    (
                        flag,
                        buffers.raw_track(u, 0, src_offset.max(0) as usize),
                        buffers.raw_track(u, 1, src_offset.max(0) as usize),
                    )
                } else {
                    (flag, None, None)
                }
            }
            SplitKind::Tap => {
                let flag = tap_active.get(u as usize).copied().unwrap_or(0);
                if flag != 0 {
                    (
                        flag,
                        buffers.tap_buffer(u, 0, src_offset.max(0) as usize),
                        buffers.tap_buffer(u, 1, src_offset.max(0) as usize),
                    )
                } else {
                    (flag, None, None)
                }
            }
        };
        let at = row * SPLIT_MAX_SLOTS + s;
        if at < block.flags.len() {
            block.flags[at] = flag;
        }
        let stride = block.stride.max(0) as usize;
        let dl = (s * 2) * stride + live_offset.max(0) as usize;
        for (side, src) in [(0usize, src_l), (1usize, src_r)] {
            let dst_at = dl + side * stride;
            if dst_at + n > block.audio.len() {
                continue;
            }
            match src {
                Some(data) => {
                    let avail = data.len().min(n);
                    block.audio[dst_at..dst_at + avail].copy_from_slice(&data[..avail]);
                    block.audio[dst_at + avail..dst_at + n].fill(0.0);
                }
                None => block.audio[dst_at..dst_at + n].fill(0.0),
            }
        }
    }
}

/// `RackRenderer::importChannel`: fills a foreign channel's buffer from the boundary. Returns (silent, mismatch).
pub fn import_channel(
    split: &Split,
    block: Option<&SplitBlock>,
    buffers: &mut Buffers,
    channel: i32,
    n: i32,
    live_offset: i32,
    piece_offset: i32,
    split_chunk: i32,
) -> (u8, bool) {
    let slot = split.slot_of(SplitKind::Channel, channel);
    let Some(block) = block else { return (1, false) };
    if split.exports || slot < 0 {
        return (1, false);
    }
    let row = split_row(block, split_chunk, live_offset);
    let mismatch = row < 0;
    let flag = if row >= 0 { block.flag(row, slot as i32) } else { 0 };
    if flag != 0 {
        return (flag, mismatch);
    }
    let n = n.max(0) as usize;
    let stride = block.stride.max(0) as usize;
    let src = (slot as usize * 2) * stride + live_offset.max(0) as usize;
    if channel >= 0 && (channel as usize) < buffers.channels as usize {
        let at = (channel as usize * 2) * CHUNK_CAPACITY + piece_offset.max(0) as usize;
        for side in 0..2 {
            let (s_at, d_at) = (src + side * stride, at + side * CHUNK_CAPACITY);
            if s_at + n <= block.audio.len() && d_at + n <= buffers.channel.len() {
                buffers.channel[d_at..d_at + n].copy_from_slice(&block.audio[s_at..s_at + n]);
            }
        }
    }
    (flag, mismatch)
}

/// `RackRenderer::importTrack` (its `take`): fills a foreign insert's (and its taps') buffers from the boundary.
/// Returns (the insert's active flag, its taps' flags in order, mismatch).
pub fn import_track(
    split: &Split,
    block: Option<&SplitBlock>,
    buffers: &mut Buffers,
    track: i32,
    taps: &[i32],
    n: i32,
    live_offset: i32,
    piece_offset: i32,
    split_chunk: i32,
) -> (u8, Vec<u8>, bool) {
    let row = if split.exports || block.is_none() { -2 } else { split_row(block.unwrap(), split_chunk, live_offset) };
    let mismatch = row == -1;
    let n = n.max(0) as usize;
    let flags_for = |slot: i16| -> u8 {
        if slot < 0 || row == -2 {
            0
        } else if row >= 0 {
            block.unwrap().flag(row, slot as i32)
        } else {
            1
        }
    };
    let copy_into = |buffers: &mut Buffers, kind: SplitKind, unit: i32, slot: i16, flag: u8| {
        if slot < 0 || flag == 0 || row == -2 {
            return;
        }
        let block = block.unwrap();
        let stride = block.stride.max(0) as usize;
        let src = (slot as usize * 2) * stride + live_offset.max(0) as usize;
        for side in 0..2i32 {
            let s_at = src + side as usize * stride;
            if s_at + n > block.audio.len() {
                continue;
            }
            match kind {
                SplitKind::Track => {
                    if let Some(dst) = buffers.raw_track_mut(unit, side, piece_offset.max(0) as usize) {
                        let avail = dst.len().min(n);
                        dst[..avail].copy_from_slice(&block.audio[s_at..s_at + avail]);
                    }
                }
                SplitKind::Tap => {
                    if let Some(dst) = buffers.tap_buffer_mut(unit, side, piece_offset.max(0) as usize) {
                        let avail = dst.len().min(n);
                        dst[..avail].copy_from_slice(&block.audio[s_at..s_at + avail]);
                    }
                }
                SplitKind::Channel => {}
            }
        }
    };
    let track_slot = split.slot_of(SplitKind::Track, track);
    let track_flag = flags_for(track_slot);
    copy_into(buffers, SplitKind::Track, track, track_slot, track_flag);
    let mut tap_flags = Vec::with_capacity(taps.len());
    for &tap in taps {
        if tap < 0 || tap as usize >= MAX_SEND_TAPS {
            tap_flags.push(0);
            continue;
        }
        let slot = split.slot_of(SplitKind::Tap, tap);
        let flag = flags_for(slot);
        copy_into(buffers, SplitKind::Tap, tap, slot, flag);
        tap_flags.push(flag);
    }
    (track_flag, tap_flags, mismatch)
}

// --- ticks to the next pattern event (RackRenderer.cpp `ticksToNextEvent`) -----------------------------------------

/// The ticks from `tick` to the next event of `event_lanes` ((pattern, lane) pairs), as `ticksToNextEvent`:
/// in Pattern mode the current pattern's lanes (its loop restart included); in Song mode each lane's pattern
/// clips on the playlist. `song_length` is the schedule's song length.
pub fn ticks_to_next_event(song: &Song, tick: f64, event_lanes: &[(i32, i32)], song_length: i64, stretched_loop: bool) -> f64 {
    let mut best = f64::INFINITY;
    let after = |pattern: i32, lane: i32, t: f64| -> f64 {
        let Some(p) = song.patterns.get(pattern as usize) else { return f64::INFINITY };
        let Some(l) = p.events.get(lane as usize) else { return f64::INFINITY };
        match l.events.iter().find(|e| (e.tick as f64) > t) {
            Some(e) => e.tick as f64,
            None => f64::INFINITY,
        }
    };
    if song.mode != lynx_core::song::project::PlayMode::Song {
        let current = song.current_pattern;
        let Some(pattern) = song.patterns.get(current as usize) else { return best };
        let length = pattern.effective_length(song.meter()).max(1) as f64;
        let t = tick.max(0.0) % length;
        for &(p, lane) in event_lanes {
            if p != current {
                continue;
            }
            if let Some(l) = pattern.events.get(lane as usize) {
                best = best.min(after(p, lane, t) - t);
                if !l.events.is_empty() {
                    best = best.min(length - t);
                }
            }
        }
        return best;
    }
    let length = song_length.max(1) as f64;
    let t = tick.max(0.0) % length;
    for &(p, lane) in event_lanes {
        let Some(pattern) = song.patterns.get(p as usize) else { continue };
        let period = pattern.effective_length(song.meter());
        if p < 0 || lane < 0 || lane as usize >= pattern.events.len() {
            continue;
        }
        for c in song.playlist.iter() {
            if c.kind != ClipKind::Pattern || c.pattern != p {
                continue;
            }
            if (c.end() as f64) <= t {
                continue;
            }
            if (c.start as f64) > t {
                best = best.min(c.start as f64 - t);
                break;
            }
            let local = lynx_core::song::pattern_tick_in_clip(c, t, period);
            let mut ahead = after(p, lane, local) - local;
            if stretched_loop && period > 0 && c.offset + c.length > period {
                ahead = ahead.min(period as f64 - local);
            }
            best = best.min((t + ahead).min(c.end() as f64) - t);
        }
    }
    best
}

// --- piece planning (RackRenderer.cpp `planPieces`) ------------------------------------------------------------------

/// Pieces a block may be cut into (`RackRenderer::maxPieces`).
pub const MAX_PIECES: usize = 8;

/// One planned piece of a block (`RackRenderer::Piece`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Piece {
    pub samples: i32,
    pub offset: i32,
    pub start_tick: f64,
    pub continuing: bool,
    pub grid_pos: i64,
}

/// `RackRenderer::planPieces` (process()'s loop, without rendering): refuses (returns None, with `count` = -1 for
/// more than MAX_PIECES, -2 for a later continuing piece with live batching, 0 for one piece) or plans the pieces.
/// `next_event` is `ticksToNextEvent` at a tick; `fl_cuts`/`changes`/`clock` carry the FL automation timing
/// (`clock.exact` off: the arithmetic form). `piece_start`/`grid_sample` are carried in and out as in the C++.
#[allow(clippy::too_many_arguments)]
pub fn plan_pieces(
    num_samples: i32,
    chunk: i32,
    playing: bool,
    start_tick: f64,
    tps: f64,
    grid_sample: i64,
    piece_start: &mut i64,
    fl_tick: f64,
    fl_cuts: i32,
    changes: &[(i64, i64)],
    clock: &mut FlTickClock,
    live_batch: bool,
    has_event_lanes: bool,
    next_event: &dyn Fn(f64) -> f64,
) -> (Option<Vec<Piece>>, i32) {
    const PIECE: i32 = 128;
    const EXPORT_BLOCK: i64 = 512;
    let grid = grid_sample >= 0;
    let piece_start_before = *piece_start;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut done = 0i32;
    while done < num_samples {
        if pieces.len() >= MAX_PIECES {
            *piece_start = piece_start_before;
            return (None, -1);
        }
        let mut n = chunk.min(num_samples - done);
        let mut continuing = false;
        let pos = grid_sample + done as i64;
        if grid {
            let block_end = (pos / EXPORT_BLOCK + 1) * EXPORT_BLOCK;
            let piece_length = |from: i64, clock: &mut FlTickClock| -> i64 {
                if fl_cuts != 0
                    && clock.exact
                    && fl_in_range(clock, fl_tick, changes, start_tick + (done as i64 - (pos - from)) as f64 * tps, from, tps)
                {
                    EXPORT_BLOCK
                } else {
                    PIECE as i64
                }
            };
            let mut piece_end = (*piece_start + piece_length(*piece_start, clock)).min(block_end);
            if pos >= piece_end {
                *piece_start = pos;
                piece_end = (pos + piece_length(pos, clock)).min(block_end);
            }
            continuing = pos > *piece_start;
            if continuing && fl_cuts != 0 && fl_cut_starts_at(clock, fl_tick, changes, start_tick + done as f64 * tps, pos, tps, fl_cuts) {
                *piece_start = pos;
                piece_end = (pos + piece_length(pos, clock)).min(block_end);
                continuing = false;
            }
            n = (piece_end - pos).min((num_samples - done) as i64) as i32;
        }
        let mut at_event = false;
        if playing && has_event_lanes && tps > 0.0 {
            let ahead = next_event(start_tick + done as f64 * tps);
            if ahead < n as f64 * tps {
                n = ((ahead / tps - 1.0e-9).ceil() as i32).max(1);
                at_event = true;
            }
        }
        if fl_cuts != 0 {
            let b = samples_to_fl_cut(clock, fl_tick, changes, start_tick + done as f64 * tps, if grid { pos } else { -1 }, tps, fl_cuts);
            if b < n {
                n = b;
                at_event = true;
            }
        }
        pieces.push(Piece {
            samples: n,
            offset: done,
            start_tick: start_tick + done as f64 * tps,
            continuing,
            grid_pos: if grid { pos } else { -1 },
        });
        done += n;
        if grid && at_event {
            *piece_start = pos + n as i64;
        }
        if n <= 0 {
            *piece_start = piece_start_before;
            return (None, -1);
        }
    }
    let count = pieces.len() as i32;
    if count < 2 {
        *piece_start = piece_start_before;
        return (None, 0);
    }
    if live_batch && count < 3 {
        *piece_start = piece_start_before;
        return (None, 0);
    }
    if live_batch && pieces.iter().skip(1).any(|p| p.continuing) {
        *piece_start = piece_start_before;
        return (None, -2);
    }
    (Some(pieces), count)
}

// --- the batched block's plans (RackRenderer.cpp buildUnitParams / buildLivePlan) ----------------------------------

/// What `buildUnitParams` learns of one effect slot (the C++ reads it from the `Effect`; this crate has no effect
/// DSP): whether it takes sample-accurate parameters and whether it follows the Channel rack's held notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectUnit {
    pub takes_timed_parameters: bool,
    pub follows_held_notes: bool,
    /// `Effect::followsHeldNotesWith (params)`: its current settings read the held notes.
    pub follows_held_notes_with_params: bool,
}

/// The `RackState` fields `buildUnitParams` reads, as pure predicates (instruments/effects are described, not run).
#[derive(Clone, Copy, Debug, Default)]
pub struct UnitParamsState<'a> {
    pub channel_kinds: &'a [InstrumentKind],
    pub instruments_present: &'a [bool],
    pub instrument_takes_timed: &'a [bool],
    pub midi_targets_nonempty: &'a [bool],
    pub has_midi_routes: bool,
    pub mixer_tracks: usize, // song.mixer.size()
    pub effects: &'a [Vec<EffectUnit>],
    pub effect_param_auto: &'a [Vec<[i32; lynx_core::song::mixer::MAX_EFFECT_PARAMS]>],
    pub plugin_params: &'a [PluginParamBinding],
}

/// What `RackRenderer::buildUnitParams` works out: the per-unit CSR of plugin bindings, and the flags that
/// `batchable` refuses on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitParams {
    pub ok: bool,
    pub bend: bool,   // a live pitch bend on a channel that reads it in place
    pub timed: bool,  // a bound instrument/effect takes sample-accurate parameters
    pub held: bool,   // an effect that follows the held notes has automated settings
    pub start: Vec<usize>, // [unit + 1]: binding indices of each unit
    pub params: Vec<usize>,
}

/// `buildUnitParams`'s `unitOf`: the unit a binding reaches, -1 = it sets nothing, -2 = another unit (or one not
/// rendered as a task). Sets `bend` / `timed` as the C++ does.
fn unit_of(state: &UnitParamsState, b: &PluginParamBinding, bend: &mut bool, timed: &mut bool) -> i32 {
    let channels = state.instruments_present.len().min(state.channel_kinds.len()).min(MAX_RENDER_CHANNELS);
    let tracks = state.mixer_tracks.max(1);
    use lynx_core::midicontrols::{is_midi_param, is_pitch_bend};
    if b.channel >= 0 {
        let c = b.channel as usize;
        if c < state.midi_targets_nonempty.len() && is_midi_param(b.param) && state.midi_targets_nonempty[c] {
            return -2; // (a MIDI Out's controls reach the plugins on its port)
        }
        let kind = state.channel_kinds.get(c).copied().unwrap_or(InstrumentKind::Plugin);
        if is_pitch_bend(b.param)
            && kind != InstrumentKind::Plugin
            && kind != InstrumentKind::MidiOut
            && b.channel < state.instruments_present.len() as i32
            && b.channel < MAX_RENDER_CHANNELS as i32
        {
            // (applyLiveControl: a Layer's children, a MIDI Out's port)
            if kind == InstrumentKind::Layer
                || (state.has_midi_routes && c < state.midi_targets_nonempty.len() && state.midi_targets_nonempty[c])
            {
                return -2;
            }
            *bend = true;
            return if b.channel < channels as i32 { b.channel } else { -2 };
        }
        if b.channel >= state.instruments_present.len() as i32 {
            return -1;
        }
        if state.instrument_takes_timed.get(c).copied().unwrap_or(false) {
            *timed = true;
        }
        return if b.channel < channels as i32 { b.channel } else { -2 };
    }
    if b.track < 0 {
        return -2;
    }
    let t = b.track as usize;
    if t >= state.effects.len() || b.slot < 0 || b.slot as usize >= state.effects[t].len() {
        return if b.slot < 0 { -2 } else { -1 };
    }
    if state.effects[t][b.slot as usize].takes_timed_parameters {
        *timed = true;
    }
    if b.track < tracks as i32 && b.track < MAX_MIXER_TRACKS as i32 {
        MAX_RENDER_CHANNELS as i32 + b.track
    } else {
        -2
    }
}

/// `RackRenderer::buildUnitParams`: groups the plugin parameter bindings by unit, or refuses (ok = false) when one
/// reaches another unit. The C++ buffer-capacity checks are vacuous here: the vectors are sized from the input.
pub fn build_unit_params(state: &UnitParamsState) -> UnitParams {
    let units = MAX_RENDER_CHANNELS + MAX_MIXER_TRACKS;
    let tracks = state.mixer_tracks.max(1);
    let mut out = UnitParams { start: vec![0; units + 1], ..Default::default() };
    let mut unit_of_binding: Vec<i32> = Vec::with_capacity(state.plugin_params.len());
    for b in state.plugin_params {
        let u = unit_of(state, b, &mut out.bend, &mut out.timed);
        if u == -2 {
            return out;
        }
        unit_of_binding.push(u);
    }
    for &u in &unit_of_binding {
        if u >= 0 {
            out.start[u as usize + 1] += 1;
        }
    }
    for u in 0..units {
        out.start[u + 1] += out.start[u];
    }
    // (a second pass, in the bindings' order: each unit keeps applyPluginParams' order)
    let count = unit_of_binding.iter().filter(|&&u| u >= 0).count();
    out.params = vec![0; count];
    for (k, &u) in unit_of_binding.iter().enumerate() {
        if u >= 0 {
            out.params[out.start[u as usize]] = k;
            out.start[u as usize] += 1;
        }
    }
    for u in (1..=units).rev() {
        out.start[u] = out.start[u - 1];
    }
    out.start[0] = 0;
    // the effects that follow the Channel rack's held notes read every channel's at their piece: not batched
    for t in 0..state.effects.len().min(tracks) {
        for (s, effect) in state.effects[t].iter().enumerate() {
            if !effect.follows_held_notes {
                continue;
            }
            let automated = state
                .effect_param_auto
                .get(t)
                .and_then(|slots| slots.get(s))
                .is_some_and(|params| params.iter().any(|&a| a >= 0))
                || state.plugin_params.iter().any(|b| b.channel < 0 && b.track == t as i32 && b.slot == s as i32);
            if automated || effect.follows_held_notes_with_params {
                out.held = true;
            }
        }
    }
    out.ok = true;
    out
}

/// One modulator routing as `buildLivePlan` reads it (`RackState::ModPlay`): the slot it drives and the slot that
/// drove the target before it. The modulator's feed (what it reads) is only the runtime, not this predicate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModRoutePlay {
    pub slot: i32,
    pub source: i32,
}

/// The `RackState` fields `buildLivePlan` reads besides the song, as pure data.
#[derive(Clone, Copy, Debug)]
pub struct LivePlanState<'a> {
    pub instruments_present: &'a [bool],
    pub effects_present: &'a [Vec<bool>], // [track][slot]
    pub live_automations: &'a [i32],
    pub automation_clips: &'a [Vec<usize>],
    pub trigger_clips: &'a [Vec<Clip>],
    pub zone_automations: &'a [u8],
    pub tempo_automation: i32,
    pub crossfader_automation: i32,
    pub vca_level_auto: &'a [i32],
    pub lane_automations: &'a [LanePlay],
    pub link_slots: &'a [LinkSlot],
    pub mod_routes: &'a [ModRoutePlay],
    pub event_lanes: &'a [EventLane],
    pub graph_next_start: &'a [i32],
    pub graph_next: &'a [i32],
    pub graph_fused: &'a [i32],
    pub graph_indegree: &'a [i32],
    /// 0 = the renderer's graph capacity (`maxChannels + maxMixerTracks`)
    pub graph_capacity: usize,
    pub channel_volume_auto: &'a [i32],
    pub channel_pan_auto: &'a [i32],
    pub channel_pitch_auto: &'a [i32],
    pub channel_adjust_auto: &'a [[i32; 2]],
    pub mixer_volume_auto: &'a [i32],
    pub mixer_pan_auto: &'a [i32],
    pub effect_param_auto: &'a [Vec<[i32; lynx_core::song::mixer::MAX_EFFECT_PARAMS]>],
    pub effect_mix_auto: &'a [Vec<i32>],
    pub mixer_inputs: &'a [Vec<MixerInput>],
    pub plugin_params: &'a [PluginParamBinding],
}

impl Default for LivePlanState<'_> {
    fn default() -> Self {
        Self {
            instruments_present: &[],
            effects_present: &[],
            live_automations: &[],
            automation_clips: &[],
            trigger_clips: &[],
            zone_automations: &[],
            tempo_automation: -1,
            crossfader_automation: -1,
            vca_level_auto: &[],
            lane_automations: &[],
            link_slots: &[],
            mod_routes: &[],
            event_lanes: &[],
            graph_next_start: &[],
            graph_next: &[],
            graph_fused: &[],
            graph_indegree: &[],
            graph_capacity: 0,
            channel_volume_auto: &[],
            channel_pan_auto: &[],
            channel_pitch_auto: &[],
            channel_adjust_auto: &[],
            mixer_volume_auto: &[],
            mixer_pan_auto: &[],
            effect_param_auto: &[],
            effect_mix_auto: &[],
            mixer_inputs: &[],
            plugin_params: &[],
        }
    }
}

/// What `buildLivePlan` works out: the two rounds' membership, each source's live automations, the roots and how
/// many positions each round hands out. `ok = false` with `why` when the state plays piece by piece.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LivePlan {
    pub ok: bool,
    pub why: &'static str,
    pub in_a: Vec<bool>,      // [task]
    pub source_start: Vec<i32>, // [task + 1]: live automations per source
    pub sources: Vec<i32>,
    pub roots_a: Vec<i32>,
    pub roots_b: Vec<i32>,
    pub count_a: i32,
    pub count_b: i32,
}

fn refuse_live(mut plan: LivePlan, why: &'static str) -> LivePlan {
    plan.why = why;
    plan.ok = false;
    plan
}

/// `reaches(from, to)` on the task graph (a visit of `from`'s downstream closure).
fn reaches(next_start: &[i32], next: &[i32], tasks: usize, from: i32, to: i32) -> bool {
    let mut seen = vec![false; tasks];
    let mut stack = vec![0i32; tasks];
    let mut depth = 0usize;
    stack[depth] = from;
    depth += 1;
    seen[from as usize] = true;
    while depth > 0 {
        depth -= 1;
        let at = stack[depth];
        if at == to {
            return true;
        }
        for k in next_start[at as usize]..next_start[at as usize + 1] {
            let j = next[k as usize];
            if !seen[j as usize] {
                seen[j as usize] = true;
                stack[depth] = j;
                depth += 1;
            }
        }
    }
    false
}

/// `RackRenderer::buildLivePlan` (round 190lv): whether a state's live controllers can run in two rounds. It is
/// exact only when nothing else reads or writes a live slot in a later piece's serial part, and a round-A unit
/// reads only its own source's or an upstream source's live values. Graph execution is out of scope; the plan is.
pub fn build_live_plan(song: &Song, state: &LivePlanState) -> LivePlan {
    let mut out = LivePlan::default();
    let channels = state
        .instruments_present
        .len()
        .min(song.channels.size())
        .min(MAX_RENDER_CHANNELS);
    let tracks = song.mixer.size().max(1);
    let tasks = channels as i32 + tracks as i32 - 1;
    let capacity = if state.graph_capacity != 0 { state.graph_capacity } else { MAX_RENDER_CHANNELS + MAX_MIXER_TRACKS };
    if state.live_automations.is_empty()
        || tasks <= 0
        || tasks as usize > capacity
        || state.graph_next_start.len() < tasks as usize + 1
        || state.graph_fused.len() < tasks as usize
        || state.graph_indegree.len() < tasks as usize
    {
        return refuse_live(out, "no graph");
    }
    let tasks = tasks as usize;
    let mut live = [false; MAX_AUTOMATIONS];
    for &a in state.live_automations {
        if a < 0 || a as usize >= MAX_AUTOMATIONS || a as usize >= song.automations.size() {
            return refuse_live(out, "automation index");
        }
        live[a as usize] = true;
    }
    let is_live = |slot: i32| slot >= 0 && (slot as usize) < MAX_AUTOMATIONS && live[slot as usize];

    // a slot a later piece's serial part reads or writes besides the live loop: clips, Performance zone, lanes,
    // links, modulators, pattern events; the tempo, VCAs, the crossfader (their readers are not one unit)
    for &a in state.live_automations {
        if automation_positional(a, state.automation_clips, state.trigger_clips)
            || (a as usize) < state.zone_automations.len() && state.zone_automations[a as usize] != 0
            || a == state.tempo_automation
            || a == state.crossfader_automation
        {
            return refuse_live(out, "clips, zone, tempo or crossfader on a live automation");
        }
        if state.vca_level_auto.contains(&a) {
            return refuse_live(out, "a live VCA level");
        }
    }
    for lane in state.lane_automations {
        if is_live(lane.automation) {
            return refuse_live(out, "a live automation's lane");
        }
        for &peer in &lane.clip_peers {
            if is_live(peer) {
                return refuse_live(out, "a live lane peer");
            }
        }
        for &(first, second) in &lane.clip_slots {
            if is_live(first) || is_live(second) {
                return refuse_live(out, "a live lane peer");
            }
        }
    }
    for link in state.link_slots {
        if is_live(link.automation) || is_live(link.slot) {
            return refuse_live(out, "a link on a live slot");
        }
    }
    for route in state.mod_routes {
        if is_live(route.source) || is_live(route.slot) {
            return refuse_live(out, "a modulator on a live slot");
        }
    }
    for lane in state.event_lanes {
        if is_live(lane.slot) {
            return refuse_live(out, "pattern events on a live slot");
        }
    }

    let track_task = |t: i32| channels as i32 + t - 1;
    // the sources: a channel's controller instrument or an insert's effect (not the Master: it runs after the rounds)
    let mut in_a = vec![false; tasks];
    let mut source_start = vec![0i32; tasks + 1];
    let source_of = |a: i32| -> i32 {
        let src = song.automations[a as usize].source;
        if src.channel >= 0 {
            if (src.channel as usize) < channels
                && state.instruments_present.get(src.channel as usize).copied().unwrap_or(false)
            {
                src.channel
            } else {
                -1
            }
        } else {
            let t = src.track;
            if t <= 0
                || t >= tracks as i32
                || t >= MAX_MIXER_TRACKS as i32
                || (t as usize) >= state.effects_present.len()
                || src.slot < 0
                || (src.slot as usize) >= state.effects_present[t as usize].len()
                || !state.effects_present[t as usize][src.slot as usize]
            {
                -1
            } else {
                track_task(t)
            }
        }
    };
    for &a in state.live_automations {
        let node = source_of(a);
        if node < 0 {
            return refuse_live(out, "a source that is not a task (the Master, an empty slot, a channel past the graph)");
        }
        in_a[node as usize] = true;
        source_start[node as usize + 1] += 1;
    }
    for i in 0..tasks {
        source_start[i + 1] += source_start[i];
    }
    let mut sources = vec![0i32; state.live_automations.len()];
    for &a in state.live_automations {
        let node = source_of(a) as usize;
        sources[source_start[node] as usize] = a;
        source_start[node] += 1;
    }
    for i in (1..=tasks).rev() {
        source_start[i] = source_start[i - 1];
    }
    source_start[0] = 0;

    // round A: every unit that reaches a source (the upstream closure: its units wait only for each other)
    let next_start = state.graph_next_start;
    let next = state.graph_next;
    let mut changed = true;
    while changed {
        changed = false;
        for i in 0..tasks {
            if in_a[i] {
                continue;
            }
            for k in next_start[i]..next_start[i + 1] {
                if in_a[next[k as usize] as usize] {
                    in_a[i] = true;
                    changed = true;
                    break;
                }
            }
        }
    }
    let read_ok = |node: i32, a: i32| -> bool {
        if !is_live(a) || !in_a[node as usize] {
            return true;
        }
        let source = source_of(a);
        source == node || reaches(next_start, next, tasks, source, node)
    };
    for c in 0..channels {
        let at = c;
        let bad = state.channel_volume_auto.get(at).is_some_and(|&a| !read_ok(c as i32, a))
            || state.channel_pan_auto.get(at).is_some_and(|&a| !read_ok(c as i32, a))
            || state.channel_pitch_auto.get(at).is_some_and(|&a| !read_ok(c as i32, a))
            || state
                .channel_adjust_auto
                .get(at)
                .is_some_and(|a| !read_ok(c as i32, a[0]) || !read_ok(c as i32, a[1]));
        if bad {
            return refuse_live(out, "a round-A channel reads a live value its source may not have written yet");
        }
    }
    for t in 1..tracks {
        let node = track_task(t as i32);
        let mut ok = state.mixer_volume_auto.get(t).is_none_or(|&a| read_ok(node, a))
            && state.mixer_pan_auto.get(t).is_none_or(|&a| read_ok(node, a));
        if let Some(slots) = state.effect_param_auto.get(t) {
            for slot in slots {
                for &a in slot {
                    ok = ok && read_ok(node, a);
                }
            }
        }
        if let Some(slots) = state.effect_mix_auto.get(t) {
            for &a in slots {
                ok = ok && read_ok(node, a);
            }
        }
        if let Some(inputs) = state.mixer_inputs.get(t) {
            for input in inputs {
                ok = ok && read_ok(node, input.automation);
            }
        }
        if !ok {
            return refuse_live(out, "a round-A insert reads a live value its source may not have written yet");
        }
    }
    for b in state.plugin_params {
        if !is_live(b.automation) {
            continue;
        }
        if b.channel >= 0 {
            if lynx_core::midicontrols::is_pitch_bend(b.param) {
                return refuse_live(out, "a live pitch bend");
            }
            if b.channel < channels as i32 && !read_ok(b.channel, b.automation) {
                return refuse_live(out, "a round-A channel reads a live value its source may not have written yet");
            }
        } else if b.track > 0
            && b.track < tracks as i32
            && !read_ok(track_task(b.track), b.automation)
        {
            return refuse_live(out, "a round-A insert reads a live value its source may not have written yet");
        }
    }

    // the rounds' roots, pending counts and positions (round B's units count only their round-B predecessors; a fused
    // chain from round A into round B starts round B)
    let mut pending_b: Vec<i32> = state.graph_indegree[..tasks].to_vec();
    for i in 0..tasks {
        if in_a[i] {
            for k in next_start[i]..next_start[i + 1] {
                let j = next[k as usize] as usize;
                if !in_a[j] {
                    pending_b[j] -= 1;
                }
            }
        }
    }
    let mut roots_a = Vec::new();
    let mut roots_b = Vec::new();
    let mut count_a = 0;
    let mut count_b = 0;
    for i in 0..tasks {
        let ina = in_a[i];
        let fused = state.graph_fused[i];
        let fused_same_round = fused >= 0 && in_a[fused as usize] == ina;
        if ina {
            if state.graph_indegree[i] == 0 {
                roots_a.push(i as i32);
            }
            if !fused_same_round {
                count_a += 1;
            }
        } else {
            if pending_b[i] == 0 {
                roots_b.push(i as i32);
            }
            if !fused_same_round {
                count_b += 1;
            }
        }
    }
    out.in_a = in_a;
    out.source_start = source_start;
    out.sources = sources;
    out.roots_a = roots_a;
    out.roots_b = roots_b;
    out.count_a = count_a;
    out.count_b = count_b;
    out.ok = count_a > 0;
    out.why = if count_a > 0 { "" } else { "no round A" };
    out
}

/// Why a block is not batched (`RackRenderer::BatchRefusal`), in the C++ order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatchRefusal {
    #[default]
    SwitchedOff, // LYNX_POOL rounds=chunk
    NoGraph,     // no worker pool or no task graph (render-ahead's split, FL's CPU options, extra outputs...)
    BigBlock,    // more samples than one mixer buffer holds
    LiveControllers, // a controller's output drives the next piece's values
    MidiBetweenUnits, // MIDI from one unit to another between pieces
    Launchers,   // Performance mode or the clip grid
    Bindings,    // a plugin parameter binding reaching another unit
    HeldNotes,   // an effect that follows the Channel rack's held notes
    TimedParams, // sample-accurate plugin parameters
    ManyPieces,  // (planPieces) more than maxPieces pieces
    Other,       // FL's "When recording or not playing" PDC switch
}

/// The renderer / environment switches `batchable` reads. The state-dependent parts are in `unit` and `live`.
#[derive(Clone, Copy, Debug, Default)]
pub struct BatchableState<'a> {
    pub unit: UnitParamsState<'a>,
    pub live: LivePlanState<'a>,
    pub block_rounds: bool, // WorkerPool::tuning().blockRounds != 0
    pub has_workers: bool,
    pub worker_count: usize,
    pub split: bool,
    pub own_timeline: bool,
    pub has_buffers: bool,
    pub task_graph_enabled: bool,
    pub graph_ok: bool,
    pub multithread_generators: bool,
    pub multithread_mixer: bool,
    pub chunk_capacity: i32,
    pub buffer_frames: i32,
    pub zero_block_len: i32,
    pub live_rounds: bool, // WorkerPool::tuning().liveRounds != 0
    pub has_midi_outputs: bool,
    pub port_event_channels: usize,
    pub dashboard_channels: usize,
    pub vfx_channels: usize,
    pub has_effect_midi_routes: bool,
    pub hardware_midi_channels: usize,
    pub own_any_on: bool,
    pub own_wanted_any: bool,
    pub any_bypass_when_idle: bool,
    pub launchers: bool,
    pub launchers_running: bool,
    pub running_launcher: bool,
    pub performance_zone: usize,
    pub perf_running: bool,
    pub perf_live_any_playing: bool,
    pub graph_channels: i32,
    pub aux_output_channels: &'a [usize], // per channel: Instrument::auxOutputCount()
    pub override_params: bool,
    pub override_track: i32,
    pub override_slot: i32,
    pub sample_accurate_automation: bool,
    pub serial: u64, // RackState::serial, the plan cache's key
}

/// The C++ `unitParams*` / `livePlanOk` members: the plans of one state, kept until its serial changes. The C++
/// also compares the state pointer; Rust keys on the serial alone (the caller owns the state).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatchPlanCache {
    pub serial: u64,
    pub built: bool,
    pub unit_params: UnitParams,
    pub live_plan: Option<LivePlan>,
    pub unit_params_ok: bool,
    pub live_plan_ok: bool,
}

impl BatchPlanCache {
    /// Rebuilds only for a new serial. Returns true when it rebuilt (the C++ `if` branch).
    pub fn ensure(&mut self, serial: u64, song: &Song, unit: &UnitParamsState, live: &LivePlanState) -> bool {
        if self.built && self.serial == serial {
            return false;
        }
        self.serial = serial;
        self.built = true;
        self.unit_params = build_unit_params(unit);
        self.unit_params_ok = self.unit_params.ok;
        self.live_plan = if self.unit_params_ok && !live.live_automations.is_empty() {
            Some(build_live_plan(song, live))
        } else {
            None
        };
        self.live_plan_ok = self.live_plan.as_ref().is_some_and(|p| p.ok);
        true
    }
}

/// `batchable`'s answer: the first refusal (None = batched), and the plans it used.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batchable {
    pub accepted: bool,
    pub refusal: Option<BatchRefusal>,
    pub live_batch: bool,
    pub unit_params_ok: bool,
    pub live_plan_ok: bool,
    pub live_plan_why: &'static str,
}

fn refuse_batch(mut out: Batchable, why: BatchRefusal) -> Batchable {
    out.refusal = Some(why);
    out.accepted = false;
    out
}

/// `RackRenderer::batchable` (round 190kz / 190lv): whether this block may run as one task-graph round. The plan
/// decisions are `buildUnitParams` / `buildLivePlan`; worker execution and the tuning atomics are inputs here.
/// The C++'s plan cache (by state pointer and serial) is not needed: a pure call always plans the state it is given.
pub fn batchable(song: &Song, num_samples: i32, state: &BatchableState) -> Batchable {
    batchable_inner(song, num_samples, state, None)
}

/// `batchable` with the C++ plan cache: the unit-parameter and live plans are rebuilt only when the state's serial
/// changes.
pub fn batchable_cached(song: &Song, num_samples: i32, state: &BatchableState, cache: &mut BatchPlanCache) -> Batchable {
    batchable_inner(song, num_samples, state, Some(cache))
}

fn batchable_inner(song: &Song, num_samples: i32, state: &BatchableState, mut cache: Option<&mut BatchPlanCache>) -> Batchable {
    let mut out = Batchable::default();
    if !state.block_rounds {
        return refuse_batch(out, BatchRefusal::SwitchedOff);
    }
    if !state.has_workers
        || state.worker_count == 0
        || state.split
        || state.own_timeline
        || !state.has_buffers
        || !state.task_graph_enabled
        || !state.graph_ok
    {
        return refuse_batch(out, BatchRefusal::NoGraph);
    }
    if !state.multithread_generators || !state.multithread_mixer {
        return refuse_batch(out, BatchRefusal::NoGraph);
    }
    if num_samples > state.chunk_capacity || num_samples > state.buffer_frames || num_samples > state.zero_block_len {
        return refuse_batch(out, BatchRefusal::BigBlock);
    }
    if !state.live.live_automations.is_empty() && !state.live_rounds {
        return refuse_batch(out, BatchRefusal::LiveControllers);
    }
    if state.has_midi_outputs
        || state.port_event_channels > 0
        || state.dashboard_channels > 0
        || state.vfx_channels > 0
        || state.has_effect_midi_routes
        || state.hardware_midi_channels > 0
    {
        return refuse_batch(out, BatchRefusal::MidiBetweenUnits);
    }
    if state.own_any_on || state.own_wanted_any {
        return refuse_batch(out, BatchRefusal::MidiBetweenUnits);
    }
    if state.any_bypass_when_idle {
        return refuse_batch(out, BatchRefusal::Other);
    }
    if state.launchers
        || state.launchers_running
        || state.running_launcher
        || state.performance_zone > 0
        || state.perf_running
        || state.perf_live_any_playing
    {
        return refuse_batch(out, BatchRefusal::Launchers);
    }
    let channels = state
        .unit
        .instruments_present
        .len()
        .min(song.channels.size())
        .min(MAX_RENDER_CHANNELS);
    let tracks = song.mixer.size().max(1);
    let tasks = channels as i32 + tracks as i32 - 1;
    let graph_capacity = if state.live.graph_capacity != 0 { state.live.graph_capacity } else { MAX_RENDER_CHANNELS + MAX_MIXER_TRACKS };
    if state.graph_channels != channels as i32
        || tasks <= 0
        || tasks as usize > graph_capacity
        || state.live.graph_indegree.len() != tasks as usize
    {
        return refuse_batch(out, BatchRefusal::NoGraph);
    }
    for c in 0..channels {
        // (runTaskGraph's check: a generator's extra outputs go to inserts known only now)
        if state.unit.instruments_present.get(c).copied().unwrap_or(false)
            && state.aux_output_channels.get(c).copied().unwrap_or(0) > 0
        {
            return refuse_batch(out, BatchRefusal::NoGraph);
        }
    }
    // the C++'s cached plans (rebuilt when the state's serial changes)
    let mut unit_local = UnitParams::default();
    let mut live_local: Option<LivePlan> = None;
    let (unit_params, live_plan) = match cache.as_deref_mut() {
        Some(cache) => {
            cache.ensure(state.serial, song, &state.unit, &state.live);
            (&cache.unit_params, cache.live_plan.as_ref())
        }
        None => {
            unit_local = build_unit_params(&state.unit);
            if unit_local.ok && !state.live.live_automations.is_empty() {
                live_local = Some(build_live_plan(song, &state.live));
            }
            (&unit_local, live_local.as_ref())
        }
    };
    out.unit_params_ok = unit_params.ok;
    if let Some(plan) = live_plan {
        out.live_plan_ok = plan.ok;
        out.live_plan_why = plan.why;
    }
    if !unit_params.ok {
        return refuse_batch(out, BatchRefusal::Bindings);
    }
    if unit_params.held {
        return refuse_batch(out, BatchRefusal::HeldNotes);
    }
    // (an editor previewing a slot's settings: they are not the slot's own, which buildUnitParams judged)
    if state.override_params
        && state.override_track >= 0
        && (state.override_track as usize) < state.unit.effects.len()
        && state.override_slot >= 0
        && (state.override_slot as usize) < state.unit.effects[state.override_track as usize].len()
        && state.unit.effects[state.override_track as usize][state.override_slot as usize].follows_held_notes
    {
        return refuse_batch(out, BatchRefusal::HeldNotes);
    }
    if unit_params.timed && state.sample_accurate_automation {
        return refuse_batch(out, BatchRefusal::TimedParams);
    }
    if !state.live.live_automations.is_empty() {
        if !live_plan.as_ref().is_some_and(|p| p.ok) {
            return refuse_batch(out, BatchRefusal::LiveControllers);
        }
        out.live_batch = true;
    }
    out.accepted = true;
    out
}

/// `applyUnitParams`'s pure part: the plugin bindings a unit applies for a piece (`piece.params`), in the C++'s
/// order. The caller runs them through `applyPluginParam` with the piece's `paramsFirst` / `paramsLive`.
pub fn apply_unit_params(plan: &UnitParams, unit: i32, params: bool) -> &[usize] {
    if !params || unit < 0 || (unit as usize) + 1 >= plan.start.len() {
        return &[];
    }
    let (first, last) = (plan.start[unit as usize], plan.start[unit as usize + 1]);
    plan.params.get(first..last).unwrap_or(&[])
}

/// `writeLiveValue`'s pure part: a controller's value for piece `slot`, unless the control's own value plays there
/// (`value` is NaN: clearOverriddenValues left it). `sent` / `output` are the source view: the caller resolves the
/// automation's source (a channel instrument or an insert effect) and passes `controlSent` / `controlOutput`.
pub fn write_live_value(value: &mut f32, automation: &lynx_core::song::Automation, sent: bool, output: f32) {
    if value.is_nan() {
        return;
    }
    *value = if sent { automation.map_live(output) } else { f32::NAN };
}

// --- the serial process body (RackRenderer::process / processChunk / renderChannel / processTrack) -------------------

/// FL's channel volume law (Song.cpp `channelGain`): 1.0 = 0 dB, clamped.
pub fn channel_gain(volume: f32) -> f32 {
    let v = volume.clamp(0.0, 1.0) as f64;
    ((11.0f64.powf(v) - 1.0) / 10.0) as f32
}

/// Freeze (round 190ay): a frozen channel plays its rendered audio as a clip, so a live note on it (typing
/// keyboard, MIDI input, a preview) must not stop or restart that audio: `process` skips on/off for it.
pub fn skips_live_note(song: &Song, channel: i32, is_on_or_off: bool) -> bool {
    is_on_or_off
        && channel >= 0
        && (channel as usize) < song.channels.size()
        && song.channels[channel as usize].freeze.on()
}

/// The serial renderer: the buffers, the per-track fader matrices (the glide lasts across blocks), the split
/// boundary state and the activity flags. One `process` call renders one block the way `RackRenderer::process`
/// does serially: zero the output, render each chunk (channels, then the inserts in their layers), mix the Master.
#[derive(Clone, Debug)]
pub struct RackCore {
    pub buffers: Buffers,
    pub split: Option<Split>,
    pub split_block: Option<SplitBlock>,
    pub split_chunk: i32,
    pub split_mismatches: u64,
    pub last_track_gain: Vec<MixerMatrix>,
    pub last_pre_gain: Vec<f32>,
    pub channel_silent: Vec<u8>,
    pub track_active: Vec<u8>,
    pub tap_active: Vec<u8>,
    /// scratch for the hardware-output feed's delay lines (the C++ `hwScratch`)
    pub hw_scratch_l: Vec<f32>,
    pub hw_scratch_r: Vec<f32>,
    /// FL's "Bypass track latency compensation › When recording or not playing" was on last block
    pub pdc_bypass_before: bool,
}

impl Default for RackCore {
    fn default() -> Self {
        Self {
            buffers: Buffers::default(),
            split: None,
            split_block: None,
            split_chunk: 0,
            split_mismatches: 0,
            last_track_gain: Vec::new(),
            last_pre_gain: Vec::new(),
            channel_silent: Vec::new(),
            track_active: Vec::new(),
            tap_active: Vec::new(),
            hw_scratch_l: Vec::new(),
            hw_scratch_r: Vec::new(),
            pdc_bypass_before: false,
        }
    }
}

impl RackCore {
    /// (Re)allocates the buffers for a state the way process() does (`buffersFor`): false sizes clamp inside
    /// `Buffers::new`; the activity vectors follow the state.
    pub fn buffers_for(&mut self, song: &Song, num_samples: i32) -> bool {
        let channels = (song.channels.size() as i32).clamp(1, MAX_RENDER_CHANNELS as i32);
        let tracks = (song.mixer.size() as i32).clamp(1, MAX_MIXER_TRACKS as i32);
        let frames = num_samples.clamp(1, CHUNK_CAPACITY as i32);
        let want = Buffers::new(channels, tracks, frames);
        if want.channels != self.buffers.channels || want.tracks != self.buffers.tracks || want.frames != self.buffers.frames {
            self.buffers = want;
        }
        let nan = MixerMatrix { ll: f32::NAN, rl: f32::NAN, lr: f32::NAN, rr: f32::NAN };
        self.last_track_gain.resize(tracks as usize, nan);
        self.last_pre_gain.resize(tracks as usize, f32::NAN);
        self.channel_silent.resize(channels as usize, 1);
        self.track_active.resize(tracks as usize, 0);
        self.tap_active.resize(MAX_SEND_TAPS, 0);
        self.buffers.mix.iter_mut().for_each(|v| *v = 0.0);
        true
    }

    pub fn foreign_channel(&self, c: i32) -> bool {
        self.split.as_ref().is_some_and(|s| s.foreign_channel(c))
    }
    pub fn foreign_track(&self, t: i32) -> bool {
        self.split.as_ref().is_some_and(|s| s.foreign_track(t))
    }

    /// `RackRenderer::renderChannel`'s gain law: the channel volume/pan (no automation here: the live snapshot's
    /// own values) through `channelGain` and the pan law (FL wrapper levels for a hosted plugin in an FL project).
    pub fn channel_gains(song: &Song, channel: usize) -> (f32, f32) {
        let c = &song.channels[channel];
        let volume = channel_gain(c.volume);
        if c.instrument == InstrumentKind::Plugin && song.fl_plugin_levels {
            fl_wrapper_gains(c.pan, volume, song.pan_triangular)
        } else {
            pan_gains(c.pan, volume)
        }
    }

    /// `RackRenderer::process`, serially. Buffers are chunk-local (pieces of at most CHUNK_CAPACITY, as in the
    /// C++); the split block's offsets are block-level. `render` fills one channel's chunk buffer (already zeroed;
    /// `gl`/`gr` are the gains its raw output is scaled by) and reports whether it sounded; a frozen channel gets
    /// the same call (its stems are the caller's render — `skips_live_note` keeps live notes off it).
    /// Foreign (split) channels/tracks come from the boundary block instead.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        song: &Song,
        graph: &MixerGraph,
        num_samples: i32,
        left: &mut [f32],
        right: &mut [f32],
        render: &mut dyn FnMut(usize, f32, f32, &mut [f32], &mut [f32]) -> bool,
    ) {
        self.process_inner(song, graph, None, None, false, None, num_samples, left, right, render);
    }

    /// `process` with the live-input / hardware-output feed on (RackRenderer with
    /// `setLiveInput` / `setHardwareOutput`): monitored inserts hear the live input before their
    /// fader, and each targeted insert's post-fader output also lands in the hardware buses
    /// (only while `hw.active`, as in the C++). `state` is the snapshot the hw routes were built
    /// from (`RackState::build`); it is mutated because its delay lines run.
    #[allow(clippy::too_many_arguments)]
    pub fn process_hardware(
        &mut self,
        song: &Song,
        graph: &MixerGraph,
        state: &mut RackState,
        num_samples: i32,
        left: &mut [f32],
        right: &mut [f32],
        live: Option<&LiveInput>,
        playing: bool,
        hw: Option<&mut HardwareOutput>,
        render: &mut dyn FnMut(usize, f32, f32, &mut [f32], &mut [f32]) -> bool,
    ) {
        self.process_inner(song, graph, Some(state), live, playing, hw, num_samples, left, right, render);
    }

    #[allow(clippy::too_many_arguments)]
    fn process_inner(
        &mut self,
        song: &Song,
        graph: &MixerGraph,
        mut state: Option<&mut RackState>,
        live: Option<&LiveInput>,
        playing: bool,
        hw: Option<&mut HardwareOutput>,
        num_samples: i32,
        left: &mut [f32],
        right: &mut [f32],
        render: &mut dyn FnMut(usize, f32, f32, &mut [f32], &mut [f32]) -> bool,
    ) {
        let n = num_samples.max(0) as usize;
        let ln = n.min(left.len());
        left[..ln].fill(0.0);
        let rn = n.min(right.len());
        right[..rn].fill(0.0);
        self.split_chunk = 0;
        if let (Some(split), Some(block)) = (&self.split, &mut self.split_block) {
            if split.exports {
                block.chunks = 0;
            }
        }
        if n == 0 || !self.buffers_for(song, num_samples) {
            return;
        }
        // FL's latency-bypass window (RackRenderer::updatePdcBypass): bypassed while stopped or
        // recording; returning to compensated empties those tracks' hw delay lines
        let recording = live.map(|l| l.recording).unwrap_or(false);
        let bypass_now = state.as_ref().map(|s| s.any_bypass_when_idle && (!playing || recording)).unwrap_or(false);
        if self.pdc_bypass_before && !bypass_now {
            if let Some(state) = state.as_mut().map(|s| &mut **s) {
                let bypassed: Vec<i32> = state.bypass_when_idle.iter().enumerate().filter(|(_, b)| **b != 0).map(|(t, _)| t as i32).collect();
                for route in state.hw_routes.iter_mut() {
                    // (the C++ also empties the tracks' send/side lines; those live with the PDC snapshot, not here)
                    if bypassed.contains(&route.track) {
                        if let Some(delay) = &mut route.delay {
                            delay.clear();
                        }
                    }
                }
            }
        }
        self.pdc_bypass_before = bypass_now;
        let ctx = LiveCtx { live, playing, recording };
        let mut hw = hw;
        let has_live = live.is_some();
        let channels = song.channels.size().min(MAX_RENDER_CHANNELS);
        let frames = self.buffers.frames as usize;
        let mut done = 0usize;
        while done < n {
            let chunk = CHUNK_CAPACITY.min(n - done);
            self.process_chunk(song, graph, channels, chunk, done, state.as_mut().map(|s| &mut **s), has_live.then_some(&ctx), &mut hw, bypass_now, render);
            // this chunk of the Master (track 0) out
            for k in 0..chunk {
                left[done + k] = self.buffers.mix[k];
                right[done + k] = self.buffers.mix[frames + k];
            }
            if self.split.as_ref().is_some_and(|s| s.exports) {
                let split = self.split.clone().unwrap();
                if let Some(block) = &mut self.split_block {
                    export_split(
                        &split,
                        block,
                        &self.buffers,
                        self.split_chunk,
                        done as i32,
                        0,
                        chunk as i32,
                        &self.channel_silent,
                        &self.track_active,
                        &self.tap_active,
                    );
                }
            }
            self.split_chunk += 1;
            done += chunk;
        }
    }

    /// `RackRenderer::renderChannel`: fills one channel's chunk buffer (already zeroed) through the render callback
    /// and records whether it sounded. Foreign (split) channels come from the boundary block instead.
    pub fn render_channel(
        &mut self,
        song: &Song,
        c: usize,
        n: usize,
        offset: usize,
        render: &mut dyn FnMut(usize, f32, f32, &mut [f32], &mut [f32]) -> bool,
    ) {
        if c >= self.channel_silent.len() { return; }
        if self.foreign_channel(c as i32) {
            let (flag, mismatch) = import_channel(
                self.split.as_ref().unwrap(),
                self.split_block.as_ref(),
                &mut self.buffers,
                c as i32,
                n as i32,
                offset as i32,
                0,
                self.split_chunk,
            );
            self.channel_silent[c] = flag;
            if mismatch { self.split_mismatches += 1; }
            return;
        }
        let (gl, gr) = Self::channel_gains(song, c);
        for side in 0..2 {
            let start = (c * 2 + side) * CHUNK_CAPACITY;
            let end = (start + n).min(self.buffers.channel.len());
            if start < end { self.buffers.channel[start..end].fill(0.0); }
        }
        let sounded = {
            let (first, second) = self.buffers.channel.split_at_mut((c * 2 + 1) * CHUNK_CAPACITY);
            let lbuf = &mut first[c * 2 * CHUNK_CAPACITY..c * 2 * CHUNK_CAPACITY + n];
            let rbuf = &mut second[..n];
            render(c, gl, gr, lbuf, rbuf)
        };
        self.channel_silent[c] = if sounded { 0 } else { 1 };
    }

    /// `RackRenderer::sumChannelsInto`: sums the non-silent channels routed to `track` into the track's mix buffer.
    pub fn sum_channels_into(&mut self, song: &Song, track: i32, channels: usize, n: usize) {
        let frames = self.buffers.frames as usize;
        let at = track as usize * 2 * frames;
        let last = (song.mixer.size() as i32 - 1).max(0);
        for c in 0..channels.min(song.channels.size()).min(MAX_RENDER_CHANNELS) {
            if song.channels[c].mixer_track.clamp(0, last) != track || self.channel_silent[c] != 0 {
                continue;
            }
            for side in 0..2 {
                let s_at = (c * 2 + side) * CHUNK_CAPACITY;
                for k in 0..n {
                    self.buffers.mix[at + side * frames + k] += self.buffers.channel[s_at + k];
                }
            }
        }
    }

    /// `RackRenderer::pullInputs`: pulls sends/taps feeding `track` into its mix buffer (direct, no PDC delay line).
    pub fn pull_inputs(&mut self, graph: &MixerGraph, track: i32, n: usize) {
        let frames = self.buffers.frames as usize;
        let at = track as usize * 2 * frames;
        let Some(inputs) = graph.mixer_inputs.get(track as usize).cloned() else { return; };
        for input in inputs {
            let level = input.level;
            let active = if input.tap >= 0 {
                self.tap_active.get(input.tap as usize).copied().unwrap_or(0) != 0
            } else {
                self.track_active.get(input.source as usize).copied().unwrap_or(0) == 1
            };
            if !active { continue; }
            let mut sl = vec![0.0f32; n];
            let mut sr = vec![0.0f32; n];
            if input.tap >= 0 {
                if let Some(s) = self.buffers.tap_buffer(input.tap, 0, 0) { sl[..n.min(s.len())].copy_from_slice(&s[..n.min(s.len())]); }
                if let Some(s) = self.buffers.tap_buffer(input.tap, 1, 0) { sr[..n.min(s.len())].copy_from_slice(&s[..n.min(s.len())]); }
            } else {
                let src = input.source as usize * 2 * frames;
                sl[..n.min(frames)].copy_from_slice(&self.buffers.mix[src..src + n.min(frames)]);
                sr[..n.min(frames)].copy_from_slice(&self.buffers.mix[src + frames..src + frames + n.min(frames)]);
            }
            for k in 0..n {
                self.buffers.mix[at + k] += sl[k] * level;
                self.buffers.mix[at + frames + k] += sr[k] * level;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn process_chunk(
        &mut self,
        song: &Song,
        graph: &MixerGraph,
        channels: usize,
        n: usize,
        offset: usize,
        state: Option<&mut RackState>,
        live: Option<&LiveCtx>,
        hw: &mut Option<&mut HardwareOutput>,
        bypass_now: bool,
        render: &mut dyn FnMut(usize, f32, f32, &mut [f32], &mut [f32]) -> bool,
    ) {
        for c in 0..channels {
            self.render_channel(song, c, n, offset, render);
        }
        // the inserts in their routing layers (a source before what it feeds), then the Master
        let layers = graph.mixer_layers.clone();
        for layer in &layers {
            for &track in layer {
                if track > 0 && (track as usize) < song.mixer.size() {
                    self.process_track(song, graph, track, n, offset, live);
                }
            }
        }
        self.process_master(song, graph, n, offset, live);
        // 4) inserts with a hardware output target: their post-fader output into the device buses
        // (RackRenderer::chunkMaster's tail; only while a device plays live)
        if let Some(state) = state {
            if let Some(hw_out) = hw.as_mut() {
                let hw_out: &mut HardwareOutput = &mut **hw_out;
                if hw_out.active && !state.hw_routes.is_empty() {
                    self.mix_hardware_outputs(state, hw_out, n, offset, bypass_now);
                }
            }
        }
    }

    /// `RackRenderer::processTrack` serially: sum the track's channels, pull its inputs, copy the pre-fader tap,
    /// then glide the fader matrix. Effect-slot DSP and the built-in EQ are the boundary (lynx-fx): slots run
    /// nowhere here, so a track's effects do not sound in this slice — routing into and out of the insert does.
    fn process_track(&mut self, song: &Song, graph: &MixerGraph, t: i32, n: usize, offset: usize, live: Option<&LiveCtx>) {
        let frames = self.buffers.frames as usize;
        let at = t as usize * 2 * frames;
        self.buffers.mix[at..at + 2 * frames].fill(0.0);
        let taps_here: Vec<i32> = graph
            .send_taps
            .iter()
            .enumerate()
            .filter(|(_, tap)| tap.track == t)
            .map(|(i, _)| i as i32)
            .chain(graph.pre_tap.get(t as usize).copied().filter(|&p| p >= 0))
            .collect();
        if self.foreign_track(t) {
            let (flag, tap_flags, mismatch) = import_track(
                self.split.as_ref().unwrap(),
                self.split_block.as_ref(),
                &mut self.buffers,
                t,
                &taps_here,
                n as i32,
                offset as i32,
                0,
                self.split_chunk,
            );
            self.track_active[t as usize] = flag;
            for (tap, f) in taps_here.iter().zip(tap_flags) {
                if *tap >= 0 && (*tap as usize) < self.tap_active.len() {
                    self.tap_active[*tap as usize] = f;
                }
            }
            if mismatch {
                self.split_mismatches += 1;
            }
            return;
        }
        let track = &song.mixer[t as usize];
        let silent = track.muted || !graph.mixer_audible.get(t as usize).copied().unwrap_or(true);
        self.gather_inputs(song, graph, t, n, offset, live, silent);
        // the fader matrix (VCA gain included), gliding from the last block; a muted insert targets zero
        let mut level = mixer_matrix_stereo(track, track.volume, track.pan, song.pan_triangular, track.stereo);
        let vg = vca_gain(song, t);
        if vg != 1.0 {
            level.ll *= vg;
            level.rl *= vg;
            level.lr *= vg;
            level.rr *= vg;
        }
        let target = if silent { MixerMatrix { ll: 0.0, rl: 0.0, lr: 0.0, rr: 0.0 } } else { level };
        let from = if self.last_track_gain[t as usize].ll.is_nan() { target } else { self.last_track_gain[t as usize] };
        let lin: Vec<f32> = self.buffers.mix[at..at + n].to_vec();
        let rin: Vec<f32> = self.buffers.mix[at + frames..at + frames + n].to_vec();
        let mut lo = vec![0.0f32; n];
        let mut ro = vec![0.0f32; n];
        let reached = apply_matrix(&lin, &rin, &mut lo, &mut ro, n, from, &target);
        self.buffers.mix[at..at + n].copy_from_slice(&lo);
        self.buffers.mix[at + frames..at + frames + n].copy_from_slice(&ro);
        self.last_track_gain[t as usize] = reached;
        self.track_active[t as usize] = if silent { 2 } else { 1 };
    }

    /// The input half of one track's block (`processTrack` before its fader): sum its channels, pull its sends /
    /// taps, mix its live input, and copy its pre-fader tap (its mute ramps at the fader's step).
    fn gather_inputs(&mut self, song: &Song, graph: &MixerGraph, t: i32, n: usize, offset: usize, live: Option<&LiveCtx>, silent: bool) {
        let frames = self.buffers.frames as usize;
        let at = t as usize * 2 * frames;
        // sumChannelsInto: this insert's channels
        let channels = song.channels.size().min(MAX_RENDER_CHANNELS);
        self.sum_channels_into(song, t, channels, n);
        // pullInputs: sends and taps into this insert (PDC delay lines are the snapshot's; here direct)
        self.pull_inputs(graph, t, n);
        // mixLiveInputTrack: the insert's external input, before the fader (the Master's too)
        if let Some(ctx) = live {
            self.mix_live_input_track(song, t, n, offset, ctx);
        }
        // pre-fader send tap: the signal before the fader, the mute ramping at the fader's step
        let pre_tap = graph.pre_tap.get(t as usize).copied().unwrap_or(-1);
        let pre_target = if silent { 0.0 } else { 1.0 };
        if pre_tap >= 0 {
            let mut g = if self.last_pre_gain[t as usize].is_nan() { pre_target } else { self.last_pre_gain[t as usize] };
            if g > 0.0 || pre_target > 0.0 {
                let lin: Vec<f32> = self.buffers.mix[at..at + n].to_vec();
                let rin: Vec<f32> = self.buffers.mix[at + frames..at + frames + n].to_vec();
                for k in 0..n {
                    g = if pre_target > g { pre_target.min(g + 0.001) } else { pre_target.max(g - 0.001) };
                    if let Some(pl) = self.buffers.tap_buffer_mut(pre_tap, 0, 0) {
                        pl[k] = lin[k] * g;
                    }
                    if let Some(pr) = self.buffers.tap_buffer_mut(pre_tap, 1, 0) {
                        pr[k] = rin[k] * g;
                    }
                }
            }
            self.last_pre_gain[t as usize] = g;
            self.tap_active[pre_tap as usize] = 1;
        }
    }

    /// `RackRenderer::chunkMaster`'s Master path: a foreign Master is another renderer's (nothing here, as in the
    /// C++), otherwise the same input gathering as an insert, then the Master's level from `master_levels`. The
    /// Master is not a `processTrack` insert: no VCA gain, and its mute / live levels / automation come from
    /// `master_levels`. A muted Master's meter level needs a `MeterBank`, which this slice does not have.
    fn process_master(&mut self, song: &Song, graph: &MixerGraph, n: usize, offset: usize, live: Option<&LiveCtx>) {
        if self.foreign_track(0) {
            return;
        }
        let frames = self.buffers.frames as usize;
        self.buffers.mix[..2 * frames].fill(0.0);
        let master = &song.mixer[0];
        self.gather_inputs(song, graph, 0, n, offset, live, master.muted);
        let comp = Compensation::default();
        let view = AutomationClipsView::default();
        let target = master_levels(
            song,
            &MasterLevelInput {
                comp: &comp,
                view: &view,
                live: None,
                has_automation: false,
                mixer_volume_auto: -1,
                mixer_pan_auto: -1,
                meters: false,
            },
        )
        .target;
        let from = if self.last_track_gain[0].ll.is_nan() { target } else { self.last_track_gain[0] };
        let lin: Vec<f32> = self.buffers.mix[..n].to_vec();
        let rin: Vec<f32> = self.buffers.mix[frames..frames + n].to_vec();
        let mut lo = vec![0.0f32; n];
        let mut ro = vec![0.0f32; n];
        let reached = apply_matrix(&lin, &rin, &mut lo, &mut ro, n, from, &target);
        self.buffers.mix[..n].copy_from_slice(&lo);
        self.buffers.mix[frames..frames + n].copy_from_slice(&ro);
        self.last_track_gain[0] = reached;
        self.track_active[0] = if master.muted { 2 } else { 1 };
    }

    /// Bounce / freeze render: renders `total_samples` through `process` in blocks of at most `block` samples,
    /// starting at song tick `start_tick` (the render callback decides what a frozen channel plays). Returns the
    /// stereo bounce.
    pub fn bounce(
        &mut self,
        song: &Song,
        graph: &MixerGraph,
        total_samples: i32,
        block: i32,
        render: &mut dyn FnMut(usize, f32, f32, &mut [f32], &mut [f32]) -> bool,
    ) -> (Vec<f32>, Vec<f32>) {
        let total = total_samples.max(0) as usize;
        let block = block.clamp(1, 2048) as usize;
        let (mut left, mut right) = (vec![0.0; total], vec![0.0; total]);
        let mut done = 0;
        while done < total {
            let n = block.min(total - done);
            self.process(song, graph, n as i32, &mut left[done..done + n], &mut right[done..done + n], render);
            done += n;
        }
        (left, right)
    }
}

// --- cut groups (RackRenderer.cpp `RackState::build`'s flCutsIt / cutTargets) ----------------------------------------

/// Whether FL's cut groups cut this instrument kind. FL's native generators and hosted plugins are not cut
/// (their renders with and without "cut itself" are the same); every other kind is.
pub fn fl_cuts_it(kind: InstrumentKind) -> bool {
    use InstrumentKind::*;
    !matches!(
        kind,
        Sakura
            | Drumpad
            | Boobass
            | Drumsynth
            | Harmless
            | Sytrus
            | Harmor
            | Gms
            | Morphine
            | Ogun
            | Minisynth
            | Dx10
            | Kepler
            | KeplerExo
            | Poizone
            | Fruitkick
            | Bassdrum
            | Toxic
            | Threeosc
            | Autogun
            | Transistorbass
            | Simsynth
            | Plucked
            | Beepmap
            | Sawer
            | Flkeys
            | Granulizer
            | Drumaxx
            | Slayer
            | Directwave
            | Wavetraveller
            | Slicex
            | Fpc // (its pads have their own cut groups, inside)
            | Plugin
    )
}

/// `RackState::cutTargets`: per channel, the channels it cuts when it plays
/// (`cutBy == its cutGroup`, FL cutting the target, a pad sparing itself with `cut_others_only`).
pub fn cut_targets(song: &Song) -> Vec<Vec<i32>> {
    let channels = &song.channels;
    let mut targets = vec![Vec::new(); channels.size()];
    for c in 0..channels.size() {
        if channels[c].cut_group <= 0 {
            continue;
        }
        for d in 0..channels.size() {
            if channels[d].cut_by == channels[c].cut_group
                && fl_cuts_it(channels[d].instrument)
                && !(d == c && channels[c].cut_others_only)
            {
                targets[c].push(d as i32);
            }
        }
    }
    targets
}

/// `RackState::hasCutGroups`: any channel cuts another.
pub fn has_cut_groups(song: &Song) -> bool {
    cut_targets(song).iter().any(|t| !t.is_empty())
}

// --- automation values read by the process core (RackRenderer::automated / automationValueForCheck / channelKnobCents) --

/// `RackState::maxAutomations`: automation slots a renderer holds values for.
pub const MAX_AUTOMATIONS: usize = 1024;

/// `RackRenderer::automated`: the slot's evaluated value, or `base` (no slot, unevaluated or out of range).
pub fn automated(automation_values: &[f32], automation: i32, base: f32) -> f32 {
    if automation < 0 {
        return base;
    }
    match automation_values.get(automation as usize) {
        Some(&v) if !v.is_nan() => v,
        _ => base,
    }
}

/// `RackRenderer::automationValueForCheck`: the slot's value, NaN outside the slot table.
pub fn automation_value_for_check(automation_values: &[f32], slot: i32) -> f32 {
    if slot >= 0 && (slot as usize) < MAX_AUTOMATIONS {
        automation_values.get(slot as usize).copied().unwrap_or(f32::NAN)
    } else {
        f32::NAN
    }
}

/// The automation clips a value reader walks: the groups, playlist clips and triggered clips of a `RackState`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AutomationClipsView<'a> {
    pub groups: &'a [Vec<i32>],
    pub automation_clips: &'a [Vec<usize>],
    pub trigger_clips: &'a [Vec<Clip>],
}

/// The renderer's PDC / automation-value members `compensatedAutomation` and `automatedLevel` read.
#[derive(Clone, Copy, Debug, Default)]
pub struct Compensation<'a> {
    pub ticks_per_sample: f64,
    pub tick: f64,
    pub slot_input: &'a [Vec<i32>], // state.pdc.slotInput
    pub level_lag: &'a [i32],       // state.pdc.levelLag
    pub values: &'a [f32],          // automationValues
}

fn earlier_automation_value(song: &Song, c: &Compensation, view: &AutomationClipsView, automation: i32, lag: i32) -> f32 {
    automation_value_at(
        song,
        automation,
        (c.tick - lag as f64 * c.ticks_per_sample).max(0.0),
        -1.0,
        view.groups,
        view.automation_clips,
        view.trigger_clips,
    )
}

/// `RackRenderer::compensatedAutomation`: the automated value at the tick the track's input was played, so a
/// latency-compensated insert reads what lines up with its delayed audio. Everything else keeps `current`.
pub fn compensated_automation(
    song: &Song,
    c: &Compensation,
    view: &AutomationClipsView,
    automation: i32,
    track: usize,
    slot: usize,
    current: f32,
) -> f32 {
    if c.ticks_per_sample <= 0.0
        || c.tick < 0.0
        || automation < 0
        || current.is_nan()
        || track >= c.slot_input.len()
        || slot >= c.slot_input[track].len()
        || !automation_positional(automation, view.automation_clips, view.trigger_clips)
        || automation as usize >= MAX_AUTOMATIONS
        || c.values.get(automation as usize).copied().unwrap_or(f32::NAN).is_nan()
    {
        return current;
    }
    let lag = c.slot_input[track][slot];
    if lag <= 0 {
        return current;
    }
    let earlier = earlier_automation_value(song, c, view, automation, lag);
    if earlier.is_nan() { current } else { earlier }
}

/// `RackRenderer::automatedLevel`: `automated` with the mixer level's latency compensation (when the song has
/// "compensate mixer levels" on). Track out of range, no lag or an unevaluated earlier value keeps the current one.
pub fn automated_level(
    song: &Song,
    c: &Compensation,
    view: &AutomationClipsView,
    automation: i32,
    base: f32,
    track: usize,
) -> f32 {
    let current = automated(c.values, automation, base);
    if !song.compensate_mixer_levels
        || c.ticks_per_sample <= 0.0
        || c.tick < 0.0
        || automation < 0
        || automation as usize >= MAX_AUTOMATIONS
        || !automation_positional(automation, view.automation_clips, view.trigger_clips)
        || c.values.get(automation as usize).copied().unwrap_or(f32::NAN).is_nan()
        || track >= c.level_lag.len()
    {
        return current;
    }
    let lag = c.level_lag[track];
    if lag <= 0 {
        return current;
    }
    let earlier = earlier_automation_value(song, c, view, automation, lag);
    if earlier.is_nan() { current } else { earlier }
}

/// `RackRenderer::channelKnobCents`: the pitch knob in cents, from the pitch automation when it has a value.
pub fn channel_knob_cents(
    song: &Song,
    channel: usize,
    pitch_auto_slot: i32,
    has_automation: bool,
    automation_values: &[f32],
) -> f32 {
    let Some(c) = song.channels.get(channel) else { return 0.0 };
    if has_automation && pitch_auto_slot >= 0 {
        if let Some(&v) = automation_values.get(pitch_auto_slot as usize) {
            if !v.is_nan() {
                let shift = lynx_core::song::channel_pitch_shift(c);
                let semis = lynx_core::song::channel_pitch_semitones(v);
                return (shift + semis) * 100.0;
            }
        }
    }
    c.sampler.pitch * 100.0
}

// --- the Master's level (RackRenderer::chunkMaster's pure part) -------------------------------------------------------

/// `liveLevel`: a level as the UI last set it (the snapshot's live atomics), or the snapshot's own value when
/// there is no live snapshot or the index is out of range.
pub fn live_level(values: Option<&[AtomicF32]>, index: i32, fallback: f32) -> f32 {
    if index < 0 {
        return fallback;
    }
    match values {
        Some(v) if (index as usize) < v.len() => v[index as usize].load(),
        _ => fallback,
    }
}

/// What `chunkMaster` works out for the Master: the matrix its fader applies, and the level its meter shows
/// while it is muted (FL meters a muted insert's own level).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasterLevels {
    pub target: MixerMatrix,
    pub muted_level: Option<MixerMatrix>,
}

/// The renderer's Master-level reads: the automation values and the UI's live levels.
pub struct MasterLevelInput<'a> {
    pub comp: &'a Compensation<'a>,
    pub view: &'a AutomationClipsView<'a>,
    pub live: Option<&'a LiveLevels>,
    pub has_automation: bool,
    pub mixer_volume_auto: i32,
    pub mixer_pan_auto: i32,
    pub meters: bool,
}

/// `chunkMaster`'s Master level: the fader / pan / separation matrix with FL's live levels and automation, the
/// mute (a zero target), and - for a muted Master whose meter runs, unless muted inserts skip - the level it shows.
/// Without a mixer the Master stays at unity.
pub fn master_levels(song: &Song, inp: &MasterLevelInput) -> MasterLevels {
    let mut target = MixerMatrix::default();
    let mut muted_level = None;
    if !song.mixer.is_empty() {
        let master = &song.mixer[0];
        let fader = live_level(inp.live.map(|l| l.mixer_volume.as_slice()), 0, master.volume);
        let knob = live_level(inp.live.map(|l| l.mixer_pan.as_slice()), 0, master.pan);
        let volume = if inp.has_automation {
            automated_level(song, inp.comp, inp.view, inp.mixer_volume_auto, fader, 0)
        } else {
            fader
        };
        let pan = if inp.has_automation {
            automated_level(song, inp.comp, inp.view, inp.mixer_pan_auto, (knob + 1.0) * 0.5, 0) * 2.0 - 1.0
        } else {
            knob
        };
        let stereo = live_level(inp.live.map(|l| l.mixer_stereo.as_slice()), 0, master.stereo);
        let level = mixer_matrix_stereo(master, volume, pan, song.pan_triangular, stereo);
        target = if master.muted { MixerMatrix { ll: 0.0, rl: 0.0, lr: 0.0, rr: 0.0 } } else { level };
        if master.muted && inp.meters && !song.muted_inserts_skip {
            muted_level = Some(level);
        }
    }
    MasterLevels { target, muted_level }
}

/// The peaks a muted Master's meter accumulates from its level: `(left, right)` of the matrixed block, without
/// the mute.
pub fn muted_peak(m: &MixerMatrix, l: &[f32], r: &[f32]) -> (f32, f32) {
    let n = l.len().min(r.len());
    let (mut pl, mut pr) = (0.0f32, 0.0f32);
    for i in 0..n {
        let a = m.ll * l[i] + m.rl * r[i];
        let b = m.rr * r[i] + m.lr * l[i];
        pl = pl.max(a.abs());
        pr = pr.max(b.abs());
    }
    (pl, pr)
}

// --- render taps (RackRenderer.h `RenderTaps`, RackRenderer.cpp `copyToRenderTap`) ------------------------------------

/// FL's "Split mixer tracks" taps: each wanted insert's post-fader output at its place in the block
/// (index 0 = the Master's own input, before its routes arrive).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderTaps {
    pub capacity: i32, // samples per block
    pub wanted: Vec<u8>, // [track]
    pub data: Vec<Vec<f32>>, // [track]: left (capacity samples) then right
}

impl RenderTaps {
    pub fn new(capacity: i32, tracks: usize) -> Self {
        let capacity = capacity.max(0);
        Self { capacity, wanted: vec![0; tracks], data: vec![vec![0.0; capacity as usize * 2]; tracks] }
    }

    pub fn wants(&self, t: i32) -> bool {
        t >= 0 && (t as usize) < self.wanted.len() && self.wanted[t as usize] != 0
    }

    pub fn left(&mut self, t: i32) -> Option<&mut [f32]> {
        let at = t as usize;
        let cap = self.capacity.max(0) as usize;
        self.data.get_mut(at).map(|d| &mut d[..cap])
    }

    pub fn right(&mut self, t: i32) -> Option<&mut [f32]> {
        let at = t as usize;
        let cap = self.capacity.max(0) as usize;
        self.data.get_mut(at).map(|d| &mut d[cap..cap * 2])
    }
}

/// `RackRenderer::copyToRenderTap`: copies one block of a wanted insert into its tap
/// (nothing wanted, or the block does not fit the tap's capacity).
pub fn copy_to_render_tap(taps: &mut RenderTaps, t: i32, l: &[f32], r: &[f32], offset: i32) {
    let n = l.len().min(r.len());
    if !taps.wants(t) || offset < 0 || offset as usize + n > taps.capacity.max(0) as usize {
        return;
    }
    let (off, cap) = (offset as usize, taps.capacity.max(0) as usize);
    if let Some(data) = taps.data.get_mut(t as usize) {
        data[off..off + n].copy_from_slice(&l[..n]);
        data[cap + off..cap + off + n].copy_from_slice(&r[..n]);
    }
}

// --- hardware output routes and the live-input feed (RackState::buildPdc's hwRoutes, RackRenderer::mixHardwareOutputs / mixLiveInputTrack) ---

use lynx_core::song::project::{OutputMode, SessionCue};
use lynx_core::song::{InputMonitor, LatencyBypass};

/// `HardwareOutput::maxChannels` / `capacity`: the device-channel buses the renderer fills.
pub const HW_MAX_CHANNELS: i32 = 64;
pub const HW_CAPACITY: usize = 8192;

/// A stereo integer delay line (core/Pdc.h `DelayLine`, first constructor: no allocation after
/// creation, `process` in place). The live-edit crossfade move (second constructor) is not ported:
/// a changed length starts a fresh line, as every export/render build does in the C++.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DelayLine {
    delay: i32,
    left: Vec<f32>,
    right: Vec<f32>,
    pos: usize,
}

impl DelayLine {
    pub fn new(delay_samples: i32) -> Self {
        let delay = delay_samples.max(0);
        Self { delay, left: vec![0.0; delay as usize], right: vec![0.0; delay as usize], pos: 0 }
    }

    pub fn length(&self) -> i32 {
        self.delay
    }

    /// Delays the audio in place: what comes out is what went in `delay` samples ago.
    pub fn process_in_place(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.delay <= 0 {
            return;
        }
        let cap = self.delay as usize;
        let n = left.len().min(right.len());
        for i in 0..n {
            std::mem::swap(&mut self.left[self.pos], &mut left[i]);
            std::mem::swap(&mut self.right[self.pos], &mut right[i]);
            self.pos = (self.pos + 1) % cap;
        }
    }

    /// Empties the line (used when a bypassed edge goes back to being compensated).
    pub fn clear(&mut self) {
        self.left.fill(0.0);
        self.right.fill(0.0);
        self.pos = 0;
    }

    pub fn silent(&self) -> bool {
        self.left.iter().all(|v| *v == 0.0) && self.right.iter().all(|v| *v == 0.0)
    }
}

/// Device channels a target uses: `{ first, count }` (count 0 = none; HardwareOutput.h).
pub fn output_channels_of(channel: i32, mode: OutputMode) -> (i32, i32) {
    if channel < 0 {
        (0, 0)
    } else {
        (channel, if mode == OutputMode::Stereo { 2 } else { 1 })
    }
}

/// Adds a stereo signal into its target (HardwareOutput.h `addToOutput`): mono sum = (L+R)/2, so
/// a centred source keeps its level on the single output. `a`/`b` may be None (nothing to add to).
pub fn add_to_output(left: Option<&[f32]>, right: Option<&[f32]>, mode: OutputMode, a: Option<&mut [f32]>, b: Option<&mut [f32]>) {
    let (Some(left), Some(right), Some(a)) = (left, right, a) else { return };
    match mode {
        OutputMode::Stereo => {
            for (dst, src) in a.iter_mut().zip(left.iter()) {
                *dst += *src;
            }
            if let Some(b) = b {
                for (dst, src) in b.iter_mut().zip(right.iter()) {
                    *dst += *src;
                }
            }
        }
        OutputMode::MonoSum => {
            for (dst, (l, r)) in a.iter_mut().zip(left.iter().zip(right.iter())) {
                *dst += 0.5 * (*l + *r);
            }
        }
        OutputMode::MonoLeft => {
            for (dst, src) in a.iter_mut().zip(left.iter()) {
                *dst += *src;
            }
        }
        OutputMode::MonoRight => {
            for (dst, src) in a.iter_mut().zip(right.iter()) {
                *dst += *src;
            }
        }
    }
}

/// The Cue Out of the song's session (core/SessionMixer.h `cueOf`): the default cue when the
/// project has no Clip Grid.
fn cue_of(song: &Song) -> SessionCue {
    song.clip_grid.as_ref().map(|grid| grid.cue.clone()).unwrap_or_default()
}

/// The device channels of the Main Out (the Master's output; outputDefault = the first pair).
fn main_out_channels(song: &Song) -> (i32, i32) {
    if song.mixer.is_empty() || song.mixer[0].output_channel == lynx_core::song::project::OUTPUT_DEFAULT {
        return (0, 2);
    }
    output_channels_of(song.mixer[0].output_channel, song.mixer[0].output_mode)
}

/// The device channels of the Cue Out (cueOutputSeparate's pair).
fn cue_out_channels(song: &Song) -> (i32, i32) {
    let cue = cue_of(song);
    if cue.out == lynx_core::song::project::OUTPUT_DEFAULT {
        main_out_channels(song)
    } else {
        output_channels_of(cue.out, cue.out_mode)
    }
}

/// Cue mode in effect: the switch on Cue and the Cue Out separate from the Main Out
/// (SessionMixer.h `cueActive`).
pub fn cue_active(song: &Song, device_channels: i32) -> bool {
    if !cue_of(song).cue_mode {
        return false;
    }
    let (m0, mn) = main_out_channels(song);
    let (c0, cn) = cue_out_channels(song);
    cn > 0 && c0 >= 0 && c0 + cn <= device_channels && c0 + cn <= HW_MAX_CHANNELS && (c0 + cn <= m0 || m0 + mn <= c0)
}

/// One insert with a hardware output target, delayed by what it lacks to line up with the Master
/// output (`pdc.total − outLat[track]`; `delay` None = no delay). Built with the PDC plan.
#[derive(Clone, Debug, PartialEq)]
pub struct HwRoute {
    pub track: i32,
    pub channel: i32,
    pub mode: OutputMode,
    pub delay: Option<DelayLine>,
    pub cue: bool, // a cued track to the Cue Out, at the cue gain
}

/// The hw-route slice of `RackState`: built `hwRoutes` plus the latency-bypass window flags.
/// The rest of `RackState::build` is ported as the separate builders in this module
/// (`build_mixer_graph`, `cut_targets`, …); the PDC plan itself (`pdc_total`/`out_lat` here) is
/// the snapshot's, taken as a parameter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RackState {
    pub hw_routes: Vec<HwRoute>,
    pub bypass_when_idle: Vec<u8>, // [track]
    pub any_bypass_when_idle: bool,
}

impl RackState {
    /// `RackState::buildPdc`'s hardware routes, from the PDC plan's totals: an insert with a
    /// target at 0..64 gets a route, delayed to line up with the Master only when its master
    /// latency is compensated; each cued track also gets a Cue route while cue mode is active.
    /// A previous route of the same track (and cue kind) with the same delay length keeps its
    /// line, so editing the song does not click the audio.
    pub fn build(song: &Song, previous: Option<&RackState>, pdc_total: i32, out_lat: &[i32]) -> Self {
        fn line(previous: Option<&RackState>, track: i32, cue: bool, length: i32) -> Option<DelayLine> {
            if length <= 0 {
                return None;
            }
            if let Some(old) = previous.and_then(|p| p.hw_routes.iter().find(|r| r.track == track && r.cue == cue)) {
                if let Some(delay) = &old.delay {
                    if delay.length() == length {
                        return Some(delay.clone());
                    }
                }
            }
            Some(DelayLine::new(length))
        }
        fn lateness(out_lat: &[i32], t: usize, total: i32) -> i32 {
            if t < out_lat.len() { (total - out_lat[t]).max(0) } else { 0 }
        }
        let tracks = song.mixer.size().min(MAX_MIXER_TRACKS);
        let mut hw_routes = Vec::new();
        for t in 1..tracks {
            let track = &song.mixer[t];
            if track.output_channel < 0 || track.output_channel >= HW_MAX_CHANNELS {
                continue;
            }
            // FL: only with "Compensate for master latency" on and the track not bypassed
            let compensated = track.compensate_master_latency && track.latency_bypass != LatencyBypass::Always;
            let length = if compensated { lateness(out_lat, t, pdc_total) } else { 0 };
            let delay = line(previous, t as i32, false, length);
            hw_routes.push(HwRoute { track: t as i32, channel: track.output_channel, mode: track.output_mode, delay, cue: false });
        }
        if cue_active(song, HW_MAX_CHANNELS) {
            let cue = cue_of(song);
            for t in 1..tracks {
                if !song.mixer[t].cue {
                    continue;
                }
                let length = lateness(out_lat, t, pdc_total);
                let delay = line(previous, t as i32, true, length);
                hw_routes.push(HwRoute { track: t as i32, channel: cue.out, mode: cue.out_mode, delay, cue: true });
            }
        }
        let mut bypass_when_idle = vec![0u8; song.mixer.size()];
        let mut any_bypass_when_idle = false;
        for (t, track) in song.mixer.iter().enumerate() {
            if t > 0 && track.latency_bypass == LatencyBypass::WhenRecordingOrStopped {
                bypass_when_idle[t] = 1;
                any_bypass_when_idle = true;
            }
        }
        Self { hw_routes, bypass_when_idle, any_bypass_when_idle }
    }

    /// A build with no latency anywhere (an export, the C++ test's device): every route's delay is None.
    pub fn build_no_latency(song: &Song, previous: Option<&RackState>) -> Self {
        Self::build(song, previous, 0, &[])
    }
}

/// External audio input for one render (core/LiveInput.h `LiveInput`, the audio thread's view):
/// the device's input channel buffers for this block, the arm switches and the recording flag.
#[derive(Clone, Debug, Default)]
pub struct LiveInput<'a> {
    pub channels: Vec<Option<&'a [f32]>>,
    pub num_channels: i32,
    pub armed: Vec<bool>,
    pub recording: bool,
    // `LiveInput::linearSong`: audio takes are recording in Song mode without a loop region: the song plays
    // once, then silence (no start over at its end), so the take is one piece (round 163).
    pub linear_song: bool,
}

impl<'a> LiveInput<'a> {
    /// Channel `c` from `offset` into the block (None when the device has no such channel).
    pub fn channel(&self, c: i32, offset: usize) -> Option<&'a [f32]> {
        if c < 0 || c >= self.num_channels {
            return None;
        }
        self.channels.get(c as usize).copied().flatten().and_then(|ch| ch.get(offset..))
    }
}

/// Device input channels an insert's source uses: `{ first, count }` (count 0 = none or not available).
pub fn input_channels_of(track: &MixerTrack, device_channels: i32) -> (i32, i32) {
    if track.input_channel < 0 || track.input_channel >= device_channels {
        return (0, 0);
    }
    (track.input_channel, if track.input_stereo && track.input_channel + 1 < device_channels { 2 } else { 1 })
}

/// Whether an insert hears its external input now (LiveInput.h `inputMonitored`).
pub fn input_monitored(mode: InputMonitor, armed: bool, playing: bool, recording: bool) -> bool {
    match mode {
        InputMonitor::Off => false,
        InputMonitor::WhenArmed => armed,
        InputMonitor::Automatic => armed && (recording || !playing),
        InputMonitor::On => true,
    }
}

/// Per-device-output-channel buses filled by the renderer and drained by the device callback
/// (core/HardwareOutput.h `HardwareOutput`). `active` is set by the engine: true only while a
/// device plays live (not during an export).
#[derive(Clone, Debug)]
pub struct HardwareOutput {
    buffers: Vec<f32>,
    pub active: bool,
    pub cue_gain: f32,
    dirty: u64,
}

impl Default for HardwareOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl HardwareOutput {
    pub fn new() -> Self {
        Self { buffers: vec![0.0; HW_MAX_CHANNELS as usize * HW_CAPACITY], active: false, cue_gain: 1.0, dirty: 0 }
    }

    pub const CAPACITY: usize = HW_CAPACITY;
    pub const MAX_CHANNELS: i32 = HW_MAX_CHANNELS;

    /// Renderer: the bus of channel `c` at `offset` within the current callback piece (None past
    /// the buses or the piece).
    pub fn bus(&mut self, c: i32, offset: usize, n: usize) -> Option<&mut [f32]> {
        if c < 0 || c >= HW_MAX_CHANNELS || offset + n > HW_CAPACITY {
            return None;
        }
        self.dirty |= 1u64 << c;
        let base = c as usize * HW_CAPACITY + offset;
        Some(&mut self.buffers[base..base + n])
    }

    /// The `addToOutput` law straight into the buses of `channel`/`mode` at `offset`.
    fn add_bus(&mut self, channel: i32, mode: OutputMode, offset: usize, left: &[f32], right: &[f32], n: usize) {
        let (first, count) = output_channels_of(channel, mode);
        if count == 0 {
            return;
        }
        match mode {
            OutputMode::Stereo => {
                if let Some(a) = self.bus(first, offset, n) {
                    for (dst, src) in a.iter_mut().zip(left.iter()) {
                        *dst += *src;
                    }
                }
                if count > 1 {
                    if let Some(b) = self.bus(first + 1, offset, n) {
                        for (dst, src) in b.iter_mut().zip(right.iter()) {
                            *dst += *src;
                        }
                    }
                }
            }
            OutputMode::MonoSum => {
                if let Some(a) = self.bus(first, offset, n) {
                    for (dst, (l, r)) in a.iter_mut().zip(left.iter().zip(right.iter())) {
                        *dst += 0.5 * (*l + *r);
                    }
                }
            }
            OutputMode::MonoLeft => {
                if let Some(a) = self.bus(first, offset, n) {
                    for (dst, src) in a.iter_mut().zip(left.iter()) {
                        *dst += *src;
                    }
                }
            }
            OutputMode::MonoRight => {
                if let Some(a) = self.bus(first, offset, n) {
                    for (dst, src) in a.iter_mut().zip(right.iter()) {
                        *dst += *src;
                    }
                }
            }
        }
    }

    /// Callback: adds the buses into the device outputs (`slot_of(c)` = callback index of device
    /// channel `c`, -1 = closed: that channel's sound is dropped) and clears them.
    pub fn drain_into(&mut self, outputs: &mut [&mut [f32]], num_outputs: usize, slot_of: impl Fn(i32) -> i32, n: usize) {
        if self.dirty == 0 {
            return;
        }
        let n = n.min(HW_CAPACITY);
        for c in 0..HW_MAX_CHANNELS {
            if self.dirty & (1u64 << c) == 0 {
                continue;
            }
            let slot = slot_of(c);
            let base = c as usize * HW_CAPACITY;
            if slot >= 0 && (slot as usize) < num_outputs {
                let out = &mut outputs[slot as usize];
                for i in 0..n.min(out.len()) {
                    out[i] += self.buffers[base + i];
                }
            }
            self.buffers[base..base + HW_CAPACITY].fill(0.0); // the whole bus: a piece may have been written past n
        }
        self.dirty = 0;
    }

    /// What channel `c` holds from the start of the piece (None when nothing was written into it
    /// since the last clear; the hardware-outputs export reads this).
    pub fn written(&self, c: i32) -> Option<&[f32]> {
        if c < 0 || c >= HW_MAX_CHANNELS || self.dirty & (1u64 << c) == 0 {
            return None;
        }
        let base = c as usize * HW_CAPACITY;
        Some(&self.buffers[base..base + HW_CAPACITY])
    }

    /// Drops whatever was written (an export ran, the device changed).
    pub fn clear(&mut self) {
        if self.dirty != 0 {
            self.buffers.fill(0.0);
        }
        self.dirty = 0;
    }

    pub fn dirty_mask(&self) -> u64 {
        self.dirty
    }
}

/// The live-input context of one `process` call.
struct LiveCtx<'a> {
    live: Option<&'a LiveInput<'a>>,
    playing: bool,
    recording: bool,
}

impl RackCore {
    /// `RackRenderer::mixLiveInputTrack`: adds the insert's monitored input source (stereo pair,
    /// or the one channel on both sides) into its track buffer. The Master plays whenever its
    /// monitoring is not off. (Its input meters are the boundary, as in the C++ they only report.)
    fn mix_live_input_track(&mut self, song: &Song, t: i32, n: usize, offset: usize, ctx: &LiveCtx) {
        let Some(live) = ctx.live else { return };
        let track = &song.mixer[t as usize];
        let (first, count) = input_channels_of(track, live.num_channels);
        if count == 0 {
            return;
        }
        let Some(a) = live.channel(first, offset) else { return };
        let b = if count > 1 {
            match live.channel(first + 1, offset) {
                Some(b) => b,
                None => return,
            }
        } else {
            a
        };
        if a.len() < n || b.len() < n {
            return; // the C++ assumes block-sized channel buffers
        }
        let armed = live.armed.get(t as usize).copied().unwrap_or(false);
        let heard = if t == 0 { track.monitor != InputMonitor::Off } else { input_monitored(track.monitor, armed, ctx.playing, ctx.recording) };
        if !heard {
            return;
        }
        let frames = self.buffers.frames as usize;
        let at = t as usize * 2 * frames;
        for k in 0..n {
            self.buffers.mix[at + k] += a[k];
            self.buffers.mix[at + frames + k] += b[k];
        }
    }

    /// `RackRenderer::mixHardwareOutputs`: each route's post-fader output (the same signal the
    /// Master gets), delayed like the Master's path unless the latency bypass is on, into the
    /// device-channel buses. A silent/inactive track contributes silence through its delay line.
    fn mix_hardware_outputs(&mut self, state: &mut RackState, hw: &mut HardwareOutput, n: usize, offset: usize, bypass_now: bool) {
        if self.hw_scratch_l.len() < n {
            self.hw_scratch_l.resize(n, 0.0);
            self.hw_scratch_r.resize(n, 0.0);
        }
        let frames = self.buffers.frames as usize;
        for route in state.hw_routes.iter_mut() {
            let t = route.track;
            if t <= 0 || t >= MAX_MIXER_TRACKS as i32 {
                continue;
            }
            let active = self.track_active.get(t as usize).copied().unwrap_or(0) != 0;
            let bypassed = bypass_now && state.bypass_when_idle.get(t as usize).copied().unwrap_or(0) != 0;
            let at = t as usize * 2 * frames;
            if active {
                self.hw_scratch_l[..n].copy_from_slice(&self.buffers.mix[at..at + n]);
                self.hw_scratch_r[..n].copy_from_slice(&self.buffers.mix[at + frames..at + frames + n]);
            } else {
                self.hw_scratch_l[..n].fill(0.0);
                self.hw_scratch_r[..n].fill(0.0);
            }
            if route.delay.is_some() && !bypassed {
                let (sl, sr) = (&mut self.hw_scratch_l[..n], &mut self.hw_scratch_r[..n]);
                route.delay.as_mut().unwrap().process_in_place(sl, sr);
            }
            if route.cue && hw.cue_gain != 1.0 {
                let g = hw.cue_gain;
                for v in &mut self.hw_scratch_l[..n] {
                    *v *= g;
                }
                for v in &mut self.hw_scratch_r[..n] {
                    *v *= g;
                }
            }
            let (mode, channel) = (route.mode, route.channel);
            let (sl, sr) = (&self.hw_scratch_l[..n], &self.hw_scratch_r[..n]);
            hw.add_bus(channel, mode, offset, sl, sr, n);
        }
    }
}

// --- RackRenderer.cpp namespace helpers --------------------------------------------------------------------------------
//
// The small pure-logic helpers the renderer is built from, ported with their C++ arithmetic and comments.
// `RackRenderer::maxChannels` is already here as `MAX_RENDER_CHANNELS` (1024).

/// Issue #187 (round 190ik): warped samples follow the playing tempo (`Instrument::setTempoRatio`, every block).
/// The switch exists for the tests' A/B (off = the renderer before 190ik); it is always on in the app.
/// (`tempofollow` in `RackRenderer.h` / `.cpp`.)
pub mod tempofollow {
    use std::sync::atomic::{AtomicBool, Ordering};

    static ON: AtomicBool = AtomicBool::new(true);

    pub fn enabled() -> bool {
        ON.load(Ordering::Relaxed)
    }

    pub fn set_enabled(yes: bool) {
        ON.store(yes, Ordering::Relaxed);
    }
}

/// A hosted plugin is created again when its processing options change (fixed blocks, own process) or the options
/// it gets at creation (`HostedOptions`: the wrapper's MIDI and reset options, which did nothing until a reload
/// otherwise). (`samePluginProcessing`.)
pub fn same_plugin_processing(a: &lynx_core::song::PluginRef, b: &lynx_core::song::PluginRef) -> bool {
    a.fixed_buffers == b.fixed_buffers
        && a.separate_process == b.separate_process
        && a.max_size_buffers == b.max_size_buffers
        && a.host_max_buffer == b.host_max_buffer
        && a.bit_size == b.bit_size
        && a.release_velocity == b.release_velocity
        && a.send_bend_range == b.send_bend_range
        && a.bend_range == b.bend_range
        && a.mod_x_aftertouch == b.mod_x_aftertouch
        && a.all_notes_off_on_stop == b.all_notes_off_on_stop
        && a.reset_on_flush == b.reset_on_flush
        && a.send_loop_position == b.send_loop_position
        && a.mpe == b.mpe
        && a.dpi_aware == b.dpi_aware // (FL: "DPI aware (requires reloading the plugin)", round 190oh)
}

/// What `sameHostedPlugin` reads off a channel / slot: its instance tag and its hosted plugin's saved state.
/// (The C++ template reads `before.instance.id` and `before.plugin.state`.)
pub trait HostedPluginUnit {
    fn hosted_instance_id(&self) -> u64;
    fn hosted_plugin_state(&self) -> &lynx_core::cowvector::CowString;
}

impl HostedPluginUnit for ChannelDef {
    fn hosted_instance_id(&self) -> u64 {
        self.instance.id
    }
    fn hosted_plugin_state(&self) -> &lynx_core::cowvector::CowString {
        &self.plugin.state
    }
}

impl HostedPluginUnit for lynx_core::song::mixer::EffectSlot {
    fn hosted_instance_id(&self) -> u64 {
        self.instance.id
    }
    fn hosted_plugin_state(&self) -> &lynx_core::cowvector::CowString {
        &self.plugin.state
    }
}

/// A hosted plugin's settings live in its running instance: the song only holds what was saved, and the instance
/// is given that once, when it is created. So the running instance stays with its own channel / slot whatever the
/// song says (an edit, an undo back to an older save: the instance tag is the same), but a channel / slot that
/// merely sits where another one was (another project opened over this one, a session joined, a channel
/// replaced) keeps the plugin running there only when it was saved with the same settings. Without this, a
/// project opened over one with the same plugin in the same place played, and then saved, the first project's
/// settings (round 190az). (`sameHostedPlugin`.)
pub fn same_hosted_plugin<T: HostedPluginUnit>(before: &T, now: &T) -> bool {
    before.hosted_instance_id() == now.hosted_instance_id() || before.hosted_plugin_state() == now.hosted_plugin_state()
}

/// What a state's blocks index the buffers by (`bufferNeeds`): channels < min (instruments, channels,
/// `maxChannels`); inserts < max (1, mixer size), at most `maxMixerTracks`. A channel count below 1 still
/// reserves one channel's buffer.
pub fn buffer_needs(instruments: usize, channels: usize, mixer_tracks: usize) -> (i32, i32) {
    let channels = instruments.min(channels).min(MAX_RENDER_CHANNELS) as i32;
    let tracks = (mixer_tracks as i32).clamp(1, MAX_MIXER_TRACKS as i32);
    (channels.max(1), tracks)
}

/// Inside FL's change ranges a piece is not cut at 128 samples, only at FL's ticks and the export blocks (FL's own
/// blocks are its ticks): the values move per FL tick there anyway, and the 128 cuts would only add pieces.
/// `LYNX_AUTOTIME_GRID=128` keeps them (measurements). (`RackRenderer::flTicksGrid`, read once.)
fn fl_ticks_grid_from(env: Option<&str>) -> bool {
    env != Some("128")
}

pub fn fl_ticks_grid() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| fl_ticks_grid_from(std::env::var("LYNX_AUTOTIME_GRID").ok().as_deref()))
}

/// Round 190gh (B7): where the song is for its automation and tempo: within the song (the transport wraps at its
/// end), except while it plays on past its end (a real-time bounce, a linear recording: `liveInput`'s
/// `linearSong`), where the values hold as the song ended them — as an export's tail does — instead of starting
/// over from the song's start. (`linearSongTick`; a missing live input wraps, as a null pointer does.)
pub fn linear_song_tick(live_input: Option<&LiveInput>, start_tick: f64, length: f64) -> f64 {
    if live_input.is_some_and(|live| live.linear_song) {
        return start_tick.max(0.0);
    }
    start_tick.max(0.0) % length
}

/// Round 190sp: whether both sides of a block are exactly silent. `!= 0.0` is true for a NaN, so a block holding
/// one is not silent (the SIMD form in the C++ says the same). (`isSilentBlock`; `l` / `r` hold at least `n`
/// samples, as the C++ pointers do.)
pub fn is_silent_block(l: &[f32], r: &[f32], n: usize) -> bool {
    (0..n).all(|i| l[i] == 0.0 && r[i] == 0.0)
}

/// Issue #144: a silenced insert (its mute, a solo elsewhere, a muted VCA) still shows its level, as in FL. Its
/// effects run for that only when nothing else can hear them: no slot reaches outside the insert (hardware I/O,
/// controllers that move other controls, sends into other inserts are cut below), so what comes out of LYNX stays
/// the same. (`canMeterSilenced`.)
pub fn can_meter_silenced(track: &MixerTrack) -> bool {
    use lynx_core::song::EffectKind;
    for slot in track.effects.iter() {
        match slot.kind {
            EffectKind::HardwareInsert
            | EffectKind::FormulaController
            | EffectKind::XyController
            | EffectKind::XyzController
            | EffectKind::ControlSurface
            | EffectKind::PeakController => return false,
            EffectKind::Patcher => {
                if patcher_uses_hardware_io(&slot.patcher) {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

// --- every unit's latency (`eachLatency` / `currentLatencies` / `latenciesDiffer`, round 190of) ---------------------
//
// The Rust `RackState` here is the PDC / hardware-route slice of the C++ `RackState`; the units themselves are the
// caller's instruments / effects, each reduced to what the check reads: the latency it reports now, and its
// `PluginRef` when the unit is a hosted plugin (a channel / slot of kind plugin), `None` otherwise.

/// One unit whose reported latency the mixer polls: an instrument (in channel order) or an effect slot (per
/// insert, in slot order).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LatencyUnit<'a> {
    pub reported: i32,
    /// `Some` only for a hosted-plugin unit: its manual latency (if set) replaces `reported`.
    pub plugin: Option<&'a lynx_core::song::PluginRef>,
}

/// A hosted plugin's latency set by hand in its wrapper settings (round 149) replaces what it reports: no
/// override (`latencyOverrideMs < 0`) keeps the reported latency.
pub fn manual_plugin_latency(plugin: &lynx_core::song::PluginRef, reported: i32, sample_rate: f64) -> i32 {
    if plugin.latency_override_ms >= 0.0 {
        (plugin.latency_override_ms as f64 * 0.001 * sample_rate).round() as i32
    } else {
        reported
    }
}

/// `lowlatency::bypassed`: bit `s` of `masks[track]` set, slot within `maxEffectSlots` (the `SlotMask` width).
pub fn low_latency_bypassed(masks: &[u32], track: i32, slot: i32) -> bool {
    track >= 0
        && (track as usize) < masks.len()
        && slot >= 0
        && slot < lynx_core::song::mixer::MAX_EFFECT_SLOTS as i32
        && ((masks[track as usize] >> slot) & 1) != 0
}

/// Every unit's latency in `currentLatencies` order (instruments, then each insert's slots); `take (value)`
/// returns false to stop early (round 190of: shared by `currentLatencies` and `latenciesDiffer`). A slot
/// bypassed for low-latency monitoring counts 0 (round 190aq: bypassed, nothing to compensate).
pub fn each_latency(
    channels: &[LatencyUnit],
    tracks: &[&[LatencyUnit]],
    low_latency_slots: &[u32],
    sample_rate: f64,
    take: &mut dyn FnMut(i32) -> bool,
) {
    for unit in channels {
        let value = match unit.plugin {
            Some(plugin) => manual_plugin_latency(plugin, unit.reported, sample_rate),
            None => unit.reported,
        };
        if !take(value) {
            return;
        }
    }
    for (t, slots) in tracks.iter().enumerate() {
        for (s, unit) in slots.iter().enumerate() {
            if low_latency_bypassed(low_latency_slots, t as i32, s as i32) {
                if !take(0) {
                    return;
                }
                continue;
            }
            let value = match unit.plugin {
                Some(plugin) => manual_plugin_latency(plugin, unit.reported, sample_rate),
                None => unit.reported,
            };
            if !take(value) {
                return;
            }
        }
    }
}

/// `RackState::currentLatencies`: every unit's current latency, in `eachLatency` order.
pub fn current_latencies(channels: &[LatencyUnit], tracks: &[&[LatencyUnit]], low_latency_slots: &[u32], sample_rate: f64) -> Vec<i32> {
    let mut out = Vec::new();
    each_latency(channels, tracks, low_latency_slots, sample_rate, &mut |latency| {
        out.push(latency);
        true
    });
    out
}

/// `RackState::latenciesDiffer`: whether the units' current latencies differ from `known` (the list the plan was
/// made with), without making the list. Stops at the first difference; a `known` that runs out early, or has
/// entries left over, also differs (Perf190ofTests).
pub fn latencies_differ(channels: &[LatencyUnit], tracks: &[&[LatencyUnit]], low_latency_slots: &[u32], sample_rate: f64, known: &[i32]) -> bool {
    let mut at = 0usize;
    let mut differ = false;
    each_latency(channels, tracks, low_latency_slots, sample_rate, &mut |latency| {
        differ = at >= known.len() || known[at] != latency;
        at += 1;
        !differ
    });
    differ || at != known.len()
}


// --- low-latency monitoring (`core/LowLatency.h`, round 190aq) --------------------------------------------------------
//
// "Low latency while recording" (LYNX extra): while an insert carries a live input, the effects that add latency on
// its way to the listener are bypassed, and the PDC plan is made without them, so the player hears the input without
// the delay those effects (and the compensation for them) add. What is recorded never changes: an insert tapped
// after its slots keeps them (see `low_latency_bypass_tracks`).

/// The inserts audio leaving `from` passes through (`from` itself not included unless a cycle leads back;
/// 0 = Master). (`lowlatency::reachOf`.)
pub fn low_latency_reach_of(song: &Song, from: i32) -> Vec<u8> {
    use lynx_core::song::mixer::slot_send_target;
    let n = song.mixer.size() as i32;
    let mut seen = vec![0u8; n.max(0) as usize];
    if from < 0 || from >= n {
        return seen;
    }
    let mut stack = vec![from];
    while let Some(t) = stack.pop() {
        if t == 0 {
            continue; // the Master goes to the device
        }
        let track = &song.mixer[t as usize];
        let mut visit = |x: i32, seen: &mut Vec<u8>, stack: &mut Vec<i32>| {
            if x >= 0 && x < n && seen[x as usize] == 0 {
                seen[x as usize] = 1;
                stack.push(x);
            }
        };
        if track.to_master {
            visit(0, &mut seen, &mut stack);
        }
        for s in &track.sends {
            if s.level > 0.0 {
                // (a level-0 send is a side-chain link: it carries no sound)
                visit(s.target, &mut seen, &mut stack);
            }
        }
        for fx in track.effects.iter() {
            if song.slot_active_on(track, fx) {
                for o in 0..lynx_core::song::values::MAX_SLOT_SENDS {
                    visit(slot_send_target(fx, o), &mut seen, &mut stack);
                }
            }
        }
    }
    seen
}

/// An insert that carries a live input: an audio input source, and armed or monitored "On".
/// (`lowlatency::isLive`.)
pub fn low_latency_is_live(song: &Song, track: i32, armed: &[i32]) -> bool {
    use lynx_core::song::InputMonitor;
    if track <= 0 || track >= song.mixer.size() as i32 {
        return false;
    }
    let t = &song.mixer[track as usize];
    if t.input_channel < 0 {
        return false;
    }
    t.monitor == InputMonitor::On || armed.contains(&track)
}

/// [track] 1 = the latency-adding slots of this insert are bypassed now (empty: none, nothing is live).
/// (`lowlatency::bypassTracks`.)
pub fn low_latency_bypass_tracks(song: &Song, armed: &[i32]) -> Vec<u8> {
    use lynx_core::song::mixer::RecordSource;
    let n = song.mixer.size() as i32;
    let mut path = vec![0u8; n.max(0) as usize];
    let mut any = false;
    for t in 1..n {
        if low_latency_is_live(song, t, armed) {
            any = true;
            path[t as usize] = 1;
            let reach = low_latency_reach_of(song, t);
            for x in 0..n {
                path[x as usize] = (path[x as usize] != 0 || reach[x as usize] != 0) as u8;
            }
        }
    }
    if !any {
        return Vec::new();
    }
    // what a take holds stays as it is: the inserts an armed insert records keep their slots
    for &d in armed {
        if d <= 0 || d >= n {
            continue;
        }
        let source = song.mixer[d as usize].record_source;
        if source != RecordSource::ExternalInput && source != RecordSource::ExternalAndMixer {
            path[d as usize] = 0; // tapped after its own slots
        }
        if source == RecordSource::ExternalInput {
            continue; // the device input alone: nothing routed into it is in the take
        }
        for x in 1..n {
            if x != d && path[x as usize] != 0 && low_latency_reach_of(song, x)[d as usize] != 0 {
                path[x as usize] = 0;
            }
        }
    }
    if path.iter().any(|&c| c != 0) {
        path
    } else {
        Vec::new()
    }
}

/// The slot masks `RackState::buildPdc` makes for "low latency while recording" (round 190aq): on the engine's
/// live inserts (`low_latency_tracks[t] != 0`), the active slots with a latency are bypassed; the plan below is
/// made without them. `all_latencies` is `currentLatencies()` made with no slot bypassed yet (the real
/// latencies, instruments first), `effect_counts[t]` the slot count of insert `t`. Returns the masks and the
/// bypassed slots' latencies, both empty when nothing is bypassed (the C++ clears both then).
pub fn low_latency_slot_masks(song: &Song, low_latency_tracks: &[u8], all_latencies: &[i32], instruments: usize, effect_counts: &[usize]) -> (Vec<u32>, Vec<Vec<i32>>) {
    let mut masks = vec![0u32; effect_counts.len()];
    let mut saved: Vec<Vec<i32>> = effect_counts.iter().map(|&count| vec![0; count]).collect();
    let mut any = false;
    let mut next = instruments;
    for t in 0..effect_counts.len() {
        for s in 0..effect_counts[t] {
            let latency = all_latencies[next];
            next += 1;
            if t < low_latency_tracks.len()
                && low_latency_tracks[t] != 0
                && s < lynx_core::song::mixer::MAX_EFFECT_SLOTS
                && latency > 0
                && t < song.mixer.size()
                && s < song.mixer[t].effects.size()
                && song.slot_active_on(&song.mixer[t], &song.mixer[t].effects[s])
            {
                masks[t] |= 1u32 << s;
                saved[t][s] = latency;
                any = true;
            }
        }
    }
    if any {
        (masks, saved)
    } else {
        (Vec::new(), Vec::new())
    }
}

// --- the renderer's environment switches (RackRenderer.cpp `getenv` reads) ---------------------------------------------
//\
// The A/B measurement switches: read once (`static const bool` in the C++), with `atoi` semantics where the C++
// uses `std::atoi`. Each getter has its pure `_from` half so the law is testable without touching the process env.

/// C `atoi`: leading whitespace and an optional sign, then the longest digit prefix; no digits is 0. (Overflow is
/// undefined in C; here it saturates at the `i32` ends.)
pub fn c_atoi(s: &str) -> i32 {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let negative = matches!(bytes.get(i), Some(b'-'));
    if matches!(bytes.get(i), Some(b'-') | Some(b'+')) {
        i += 1;
    }
    let mut value: i64 = 0;
    let mut any = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        any = true;
        value = (value * 10 + (bytes[i] - b'0') as i64).min(i32::MAX as i64 + 1);
        i += 1;
    }
    if !any {
        return 0;
    }
    if negative {
        if value >= i32::MAX as i64 + 1 {
            i32::MIN
        } else {
            -(value as i32)
        }
    } else {
        value.min(i32::MAX as i64) as i32
    }
}

/// `getenv(name) == nullptr || std::atoi(getenv(name)) != 0`: unset is on, "0" (or anything `atoi` reads as 0)
/// is off, every other number is on.
pub fn env_flag_on(env: Option<&str>) -> bool {
    env.map_or(true, |e| c_atoi(e) != 0)
}

/// LYNX_A7=0: the round 190ge dispatch (A/B measurements with one build, as LYNX_TASKGRAPH).
/// (`adaptiveThreads`, read once.)
pub fn adaptive_threads() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| env_flag_on(std::env::var("LYNX_A7").ok().as_deref()))
}

/// LYNX_TASKGRAPH=0 turns the task graph off (the serial unit order instead). (`taskGraphEnabled`, read once;
/// the same switch gates `runTaskGraph` and `buildUnitParams`.)
pub fn task_graph_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| env_flag_on(std::env::var("LYNX_TASKGRAPH").ok().as_deref()))
}

/// LYNX_PARALLEL_KEYSHIFT: "0" prepares the key shifts one by one (A/B and the null test). The C++ reads it on
/// every `prepareKeyShifts` call and checks only the first character (`off[0] == '0'`; an empty value is not
/// "0", its first character is the terminator).
pub fn parallel_keyshift_disabled_from(env: Option<&str>) -> bool {
    env.is_some_and(|e| e.starts_with('0'))
}

pub fn parallel_keyshifts() -> bool {
    !parallel_keyshift_disabled_from(std::env::var("LYNX_PARALLEL_KEYSHIFT").ok().as_deref())
}

/// LYNX_AUTOTIME_CLOCK=nearest: only the nearest FL tick starts the exact tick clock (round 190tk).
/// (`nearestOnly` in `planPieces`, read once.)
pub fn autotime_clock_nearest_from(env: Option<&str>) -> bool {
    env == Some("nearest")
}

pub fn autotime_clock_nearest() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| autotime_clock_nearest_from(std::env::var("LYNX_AUTOTIME_CLOCK").ok().as_deref()))
}

/// LYNX_PROFILE_CPU: diagnostics on a busy machine; set (to anything, even "0": the C++ checks presence only)
/// each unit is measured in its thread's CPU time (renderwav). (`nowNs`, read once.)
pub fn profile_thread_cpu_from(env: Option<&str>) -> bool {
    env.is_some()
}

pub fn profile_thread_cpu() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| profile_thread_cpu_from(std::env::var("LYNX_PROFILE_CPU").ok().as_deref()))
}

// --- poly mode (`RackRenderer::polyMode`, `core/ChannelPoly.h` Mode) ---------------------------------------------------
//
// (the LYNX Synth plays its own Mono / Porta, the Sampler its own Porta: the layer leaves those to them)

/// What the rack does for a channel's notes (`channelpoly::Mode`): the defaults are the C++ struct's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PolyMode {
    pub mono: bool,        // the channel's Mono (handled here)
    pub porta: bool,       // the channel's Porta (handled here)
    pub porta_beats: f32,
    pub arpeggiator: bool, // FL: no mono list, no glide with the arpeggiator on
    pub echo: bool,        // FL: no glide with the echo delay's feedback up
    pub slides: bool,      // the instrument can move a sounding voice's pitch (`Instrument::slideTo`)
    pub glides_in: bool,   // the instrument's new voices can glide from another pitch (`Instrument::followsChannelPorta`)
}

impl Default for PolyMode {
    fn default() -> Self {
        Self { mono: false, porta: false, porta_beats: 0.125, arpeggiator: false, echo: false, slides: true, glides_in: true }
    }
}

/// `RackRenderer::polyMode`. The two booleans are the instrument's own answers (`followsSlides()` /
/// `followsChannelPorta()`), which the instrument engines (not this crate) provide.
pub fn poly_mode(c: &ChannelDef, instrument_follows_slides: bool, instrument_follows_channel_porta: bool) -> PolyMode {
    use lynx_core::song::InstrumentKind;
    use lynx_core::song::rackops::{channel_mono, channel_portamento, channel_portamento_beats};
    PolyMode {
        mono: c.instrument != InstrumentKind::Synth && channel_mono(c),
        porta: channel_portamento(c),
        porta_beats: channel_portamento_beats(c),
        arpeggiator: c.arp.direction != 0,
        echo: c.misc.echo.feedback > 0.0,
        slides: instrument_follows_slides,
        glides_in: instrument_follows_channel_porta,
    }
}

// --- Patcher hosted-plugin tests (`hostsPlugins` / `rebuildsInside`, rounds 190ap / #134) -------------------------

/// Whether a Patcher graph holds a hosted plugin anywhere, nested Patchers included (`hostsPlugins`): such a
/// Patcher is built from nothing at a new sample rate, because a kept hosted plugin would go on running at the
/// rate it was made at (issue #134).
pub fn hosts_plugins(doc: &lynx_core::song::PatcherDoc) -> bool {
    doc.nodes.iter().any(|n| {
        if n.generator {
            n.channel.instrument == InstrumentKind::Plugin
                || (n.channel.instrument == InstrumentKind::Patcher && hosts_plugins(&n.channel.patcher))
        } else {
            n.effect.kind == EffectKind::Plugin
                || (n.effect.kind == EffectKind::Patcher && hosts_plugins(&n.effect.patcher))
        }
    })
}

/// `rebuilds (factories, ref)`: a plugin the build must create anew (`Factories::rebuildPlugin`), when the app
/// gave such a factory at all.
pub fn rebuilds(rebuild_plugin: Option<&dyn Fn(&lynx_core::song::PluginRef) -> bool>, reference: &lynx_core::song::PluginRef) -> bool {
    rebuild_plugin.is_some_and(|rebuild| rebuild(reference))
}

/// Whether any hosted plugin inside a Patcher must be created anew (`rebuildsInside`, round 190ap): a plugin
/// alone, or inside nested Patchers. Without a rebuild factory nothing rebuilds.
pub fn rebuilds_inside(doc: &lynx_core::song::PatcherDoc, rebuild_plugin: Option<&dyn Fn(&lynx_core::song::PluginRef) -> bool>) -> bool {
    if rebuild_plugin.is_none() {
        return false;
    }
    doc.nodes.iter().any(|n| {
        if n.generator {
            (n.channel.instrument == InstrumentKind::Plugin && rebuilds(rebuild_plugin, &n.channel.plugin))
                || (n.channel.instrument == InstrumentKind::Patcher && rebuilds_inside(&n.channel.patcher, rebuild_plugin))
        } else {
            (n.effect.kind == EffectKind::Plugin && rebuilds(rebuild_plugin, &n.effect.plugin))
                || (n.effect.kind == EffectKind::Patcher && rebuilds_inside(&n.effect.patcher, rebuild_plugin))
        }
    })
}

// --- meter power / correlation accumulation (`meterPower`) ---------------------------------------------------------

/// Feed a block's power and correlation sums to the meter bank, each only while a reader wants it (`meterPower`).
/// `l` / `r` hold at least `n` samples, as the C++ pointers do.
pub fn meter_power(meters: Option<&lynx_core::meters::MeterBank>, track: i32, l: &[f32], r: &[f32], n: usize) {
    if let Some(meters) = meters {
        if meters.power_wanted.load(std::sync::atomic::Ordering::Relaxed) {
            meters.accumulate_power(track, squares_of(&l[..n]), squares_of(&r[..n]), n as i32);
        }
        if meters.correlation_wanted.load(std::sync::atomic::Ordering::Relaxed) {
            meters.accumulate_correlation(track, products_of(&l[..n], &r[..n]), squares_of(&l[..n]), squares_of(&r[..n]));
        }
    }
}

// --- the deferred-stretch request key (`stretchRequestKey` / `stretchDeferrable`, round 190un) ---------------------
//
// Local ports of the two small pieces `stretchRequestKey` reads from other core modules, until those modules land
// in `lynx-core` (the engine's only dependency): `precompute::variantKey` (`core/SamplePrecompute.h`) and
// `polyedit::stateKey` (`core/PolyEdit.h` / `.cpp`). The `flmslicer::isChannel` / `flmdw::isChannel` tests are the
// local `flmslicer_is_channel` / `flmdw_is_channel` above.

/// `precompute::variantKey (const SamplerSettings& s, bool wholeRegion)`: what makes two precomputed spans of one
/// file the same (the stretch cache's key for a stretched span). `std::to_string (double)` is `"%f"`: six decimals.
pub fn variant_key(s: &lynx_core::song::SamplerSettings, whole_region: bool) -> String {
    let p = &s.precompute;
    let mut k = String::new();
    fn add(k: &mut String, v: f64) {
        k.push_str(&format!("{v:.6},"));
    }
    add(&mut k, if whole_region { 0.0 } else { s.region_start as f64 });
    add(&mut k, if whole_region { 1.0 } else { s.region_end as f64 });
    for v in [
        s.reverse as i32,
        s.use_loop_points as i32,
        p.remove_dc as i32,
        p.normalize as i32,
        p.reverse_polarity as i32,
        p.fade_stereo as i32,
        p.swap_stereo as i32,
        p.fade_in,
        p.fade_out,
        p.crossfade,
        p.trim,
        p.ping_pong as i32,
        p.boost,
        p.eq,
        p.ring_mix,
        p.ring_freq,
        p.stereo_delay,
        p.cutoff,
        p.resonance,
        p.reverb,
        p.reverb_type,
        p.pogo,
        p.clip as i32,
    ] {
        add(&mut k, v as f64);
    }
    for &v in &s.fl_channel {
        add(&mut k, v as f64);
    }
    if s.has_loop_override() {
        // (round 190dh; absent otherwise, so the keys of older spans stay as they were)
        k.push('L');
        add(&mut k, s.loop_start as f64);
        add(&mut k, s.loop_end as f64);
    }
    k
}

/// `polyedit::stateKey (const std::vector<std::uint8_t>& blob)`: "" for no edits, else `"pe"` + the FNV-1a hash of
/// the blob in hex (`PolyEdit.cpp`'s `fnv`, whose starting value is the C++ code's own).
pub fn polyedit_state_key(blob: &[u8]) -> String {
    if blob.is_empty() {
        return String::new();
    }
    let mut h: u64 = 1469598103934665603;
    for &c in blob {
        h = (h ^ c as u64).wrapping_mul(1099511628211);
    }
    format!("pe{h:016x}")
}

/// `stretchRequestKey (const ChannelDef& channel, double bpm)`: the key of a deferred stretch render — the sample
/// path, then everything the stretch depends on (`|%.17g` each) and nothing else (the channel's name, volume…).
/// Rust's `Display` for `f64` prints the shortest string that round-trips, which separates distinct values the
/// same way `%.17g` does.
pub fn stretch_request_key(channel: &ChannelDef, bpm: f64) -> String {
    let s = &channel.sampler;
    let mut key = channel.sample_path.clone();
    let options_key = crate::time_stretch::stretch_options_key(&crate::time_stretch::stretch_options_of(s), s.stretch_method);
    fn add(key: &mut String, v: f64) {
        key.push_str(&format!("|{v}"));
    }
    add(&mut key, channel.instrument as i32 as f64);
    add(&mut key, bpm);
    add(&mut key, s.stretch_beats as f64);
    add(&mut key, s.stretch_method as i32 as f64);
    add(&mut key, s.stretch_pitch as f64);
    add(&mut key, s.warp.len() as f64);
    for w in &s.warp {
        add(&mut key, w.seconds);
        add(&mut key, w.beats);
    }
    key.push_str(&options_key);
    // (the warp modes' every setting, not only those stretchOptionsKey keeps: a key a little too fine only costs a render)
    let m = &s.warp_modes;
    for v in [
        m.warp_law as f64,
        m.beats_law as f64,
        m.beats_preserve as f64,
        m.beats_loop as f64,
        m.beats_envelope as f64,
        m.tones_grain as f64,
        m.texture_grain as f64,
        m.texture_flux as f64,
        m.complex_pro as i32 as f64,
        m.pro_formants as f64,
        m.pro_envelope as f64,
    ] {
        add(&mut key, v);
    }
    let mut span = s.clone();
    if channel.instrument == InstrumentKind::AudioClip {
        span.region_start = 0.0;
        span.region_end = 1.0;
    }
    key.push('|');
    key.push_str(&variant_key(&span, channel.instrument == InstrumentKind::AudioClip));
    if channel.instrument == InstrumentKind::AudioClip {
        key.push('|');
        key.push_str(&polyedit_state_key(&channel.poly_edit));
    }
    key
}

/// `stretchDeferrable (const ChannelDef& before, const ChannelDef& now)` (round 190un): whether `now`'s stretch
/// may render in the background while `before`'s instrument (its own stretch, or none) keeps playing. A
/// single-file sampler / audio clip with no zones and no FLM module state, whose file and kind did not change.
pub fn stretch_deferrable(before: &ChannelDef, now: &ChannelDef) -> bool {
    fn sample_like(c: &ChannelDef) -> bool {
        (c.instrument == InstrumentKind::Sampler || c.instrument == InstrumentKind::AudioClip)
            && c.zones.is_empty()
            && !c.sample_path.is_empty()
            && !flmslicer_is_channel(c)
            && !flmdw_is_channel(c)
    }
    // (before: its own stretch, or none — keep pitch turned on by Auto-warp or a stretch mode; now: a stretch to render)
    sample_like(before)
        && sample_like(now)
        && now.sampler.keep_pitch
        && now.sampler.stretch_beats > 0.0
        && (!before.sampler.keep_pitch || before.sampler.stretch_beats > 0.0)
        && before.instrument == now.instrument
        && before.sample_path == now.sample_path
}
