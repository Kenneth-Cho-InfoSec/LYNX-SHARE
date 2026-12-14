//! Port of `src/core/RackRenderer.h` / `RackRenderer.cpp`, in slices: the mixer-matrix laws, the level helpers, the
//! buffer allocation, the mixer/task graphs, the FL automation timing, and now the split (render-ahead boundary),
//! the piece planning, and the serial `process` / chunk / track bodies with freeze / bounce.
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
    let chains_on = std::env::var("LYNX_CHAINS").map_or(true, |v| v.parse::<i32>().unwrap_or(0) != 0);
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
        self.process_track(song, graph, 0, n, offset, live);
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

