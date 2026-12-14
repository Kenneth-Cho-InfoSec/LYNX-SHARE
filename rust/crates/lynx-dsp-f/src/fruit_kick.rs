//! Port of `src/core/FruitKick.{h,cpp}`: FL Studio's Fruit Kick.
//!
//! A 16384-point sine read with a 32-bit phase (start phase = Click << 24), a per-sample multiplicative pitch
//! fall from Max freq (+ half the note offset) to the Min freq floor, and an amplitude that starts at 1.5 and
//! falls until it is below 0.0002; the optional distortion is FL's host waveshaper. Around it, FL's plugin voice
//! framework (`FlVoiceProcessor`, ported in `lynx-dsp-e`): five channel articulators stepped once per sequencer
//! tick, the channel filter, the sin/cos pan law, level ramps and the 10 ms end fade.
//!
//! The C++ keeps the plugin's raw saved state; the engine reads it here too. The `Settings` snapshot is 364
//! bytes from offset 32 for version-1 states (the framework's defaults otherwise).

use crate::drum_param_ranges as drumranges;
use crate::host_shaper::host_shaper;
use lynx_dsp_e::fl_voice_processor as flvp;
use lynx_instruments::instrument::{Instrument, NoteIdentity, Prop};
use std::sync::OnceLock;

const MAX_BLOCK: usize = 4096;
const MAX_VOICES: usize = 64;
const HOST_BLOCK: usize = 512;
const TWO: f64 = 2.0;

fn sine_table() -> &'static [f32; 16384] {
    static T: OnceLock<[f32; 16384]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [0.0f32; 16384];
        for (i, v) in t.iter_mut().enumerate() {
            *v = ((2 * i) as f64 * std::f64::consts::PI / 16384.0).sin() as f32;
        }
        t
    })
}

fn i32_at(d: &[u8], o: usize) -> i32 {
    if o + 4 > d.len() {
        return 0;
    }
    let mut b = [0u8; 4];
    b.copy_from_slice(&d[o..o + 4]);
    i32::from_le_bytes(b)
}

fn rint64(x: f64) -> i64 {
    // cvtsd2si: round half to even
    x.round_ties_even() as i64
}

/// Delphi `Power(single, single)` as the plugin calls it.
fn fpower(x: f32, y: f32) -> f32 {
    if y == 0.0 {
        return 1.0;
    }
    if x == 0.0 && y > 0.0 {
        return 0.0;
    }
    let n = y as i64;
    if (n as f32) == y && y.abs() < 2147483648.0 {
        let mut r = 1.0f64;
        for _ in 0..n.unsigned_abs() {
            r *= x as f64;
        }
        return if n >= 0 { r as f32 } else { (1.0 / r) as f32 };
    }
    ((y as f64) * (x as f64).ln()).exp() as f32
}

#[derive(Clone, Debug)]
struct Params {
    p: [i32; 6],
    e4: f32,
    r154: f32,
    fdec: f32,
    adec: f32,
    dry: f32,
    wet: f32,
    floor: i32,
}

impl Default for Params {
    fn default() -> Self {
        Self { p: [0; 6], e4: 0.0, r154: 1.0, fdec: 1.0, adec: 1.0, dry: 1.0, wet: 0.0, floor: 0 }
    }
}

impl Params {
    fn inc_of(&self, cents: f64) -> i64 {
        rint64(self.e4 as f64 * (cents * (TWO.ln() / 1200.0)).exp())
    }

    fn init(&mut self, state: &[u8], fs: f64) {
        for i in 0..6 {
            self.p[i] = i32_at(state, 4 + 4 * i);
        }
        self.derive(fs);
    }

    fn derive(&mut self, fs: f64) {
        self.e4 = (2247346493527.166 / fs) as f32; // 2³² · 523.25 Hz / fs
        self.r154 = (44100.0 / fs) as f32;
        let ln1001 = 1001.0f64.ln();
        self.floor = self.inc_of((self.p[1] - 3600) as f64) as i32;
        let exp_part = |v: i32| ((1.0f32 - v as f32 * 0.00390625) as f64 * ln1001).exp();
        self.fdec = fpower(0.9997f32 - (exp_part(self.p[2]) - 1.0) as f32 * 9.7e-6, self.r154);
        self.adec = fpower((0.99998f64 - (exp_part(self.p[3]) - 1.0) as f32 as f64 * 4.98e-6) as f32, self.r154);
        let d = self.p[5] as f32 * 0.0078125;
        self.dry = 1.0 - d;
        self.wet = (d as f64 * 3.3) as f32;
    }
}

struct Voice {
    phase: u32,
    inc: f32,
    amp: f32,
    key: i32,
    init_vol: f64,
    note_pan: f64,
    lynx_note: u32,
    fvol: f32,
    fpan: f32,
    released: bool,
    id: i32,
    pr: flvp::Proc,
}

impl Voice {
    fn new() -> Self {
        Self {
            phase: 0,
            inc: 0.0,
            amp: 1.5,
            key: 60,
            init_vol: 1.0,
            note_pan: 0.0,
            lynx_note: 0,
            fvol: 1.0,
            fpan: 0.0,
            released: false,
            id: 0,
            pr: flvp::Proc::default(),
        }
    }
}

struct Engine {
    p: Params,
    fs: f64,
    s: flvp::Settings,
    buf_a: Vec<f32>,
    buf_b: Vec<f32>,
    voices: Vec<Voice>,
    tick: bool,
    max_poly: i32,
    next_id: i32,
    offline: bool,
}

impl Engine {
    fn init(&mut self, state: &[u8], fs: f64, tempo: f64, ppq: i32, offline: bool) -> bool {
        if !state_usable(state) {
            return false;
        }
        self.p.init(state, fs);
        self.fs = fs;
        self.offline = offline;
        // envelope snapshot (version 1, ≥ 364 B) or the framework's defaults
        let defaults = flvp::default_snapshot();
        let snap = i32_at(state, 0) == 1 && state.len() >= 32 + 364;
        if snap {
            self.s.build(&state[32..32 + 364], ppq, tempo);
        } else {
            self.s.build(&defaults, ppq, tempo);
        }
        true
    }

    /// A live knob change: the decays / floor / distortion apply to the sounding kicks, the start pitch
    /// and click phase to the next ones.
    fn set_param(&mut self, i: i32, v: i32) {
        if !(0..6).contains(&i) || self.p.p[i as usize] == v {
            return;
        }
        self.p.p[i as usize] = v;
        self.p.derive(self.fs);
    }

    fn trigger(&mut self, key: i32, init_vol: f64, fvol: f32, fpan: f32, pitch_cents: f64) -> i32 {
        // max polyphony: the first voice not yet released gets the end fade
        if self.max_poly > 0 && self.voices.len() >= self.max_poly as usize {
            let mut target = None;
            for (i, w) in self.voices.iter().enumerate() {
                target = Some(i);
                if !w.released {
                    break;
                }
            }
            if let Some(i) = target {
                self.start_fade(i);
            }
        }
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        let mut v = Voice::new();
        v.id = self.next_id;
        self.next_id += 1;
        v.key = key;
        v.init_vol = init_vol;
        v.phase = (self.p.p[4] as u32) << 24;
        let fpitch = (100.0 * key as f64 - 6000.0 + pitch_cents) as f32;
        let c = (self.p.p[0] as f32 + fpitch * 0.5) + 1200.0;
        let lo = (self.p.p[1] - 3600) as f32;
        let mut st = lo;
        if lo <= c {
            st = if 4800.0 < c { 4800.0 } else { c };
        }
        v.inc = self.p.inc_of(st as f64) as f32;
        v.amp = 1.5;
        v.fvol = fvol;
        v.fpan = fpan;
        v.pr.init(&self.s);
        let id = v.id;
        self.voices.push(v);
        id
    }

    fn start_fade(&mut self, vi: usize) {
        let v = &mut self.voices[vi];
        v.released = true;
        if v.pr.end_pos < 0 {
            v.pr.end_pos = 0;
        }
    }

    fn release(&mut self, vi: usize) {
        let s = &self.s;
        let v = &mut self.voices[vi];
        v.released = true;
        for k in 1..5 {
            v.pr.arts[k].release(&s.recs[k]);
        }
        if s.recs[1].enabled == 0 {
            if v.pr.end_pos < 0 {
                v.pr.end_pos = 0;
            }
        }
    }

    /// Only that LYNX note's voice (`note` 0 = every voice of the key).
    fn release_key(&mut self, key: i32, note: u32) {
        for vi in 0..self.voices.len() {
            let v = &self.voices[vi];
            if v.key == key && !v.released && (note == 0 || v.lynx_note == note) {
                self.release(vi);
            }
        }
    }

    fn quiet(&self) -> bool {
        self.voices.is_empty()
    }

    fn set_levels(&mut self, chan_vol: f64, chan_pan: f64) {
        for v in &mut self.voices {
            v.fvol = (v.init_vol * chan_vol) as f32;
            v.fpan = (v.note_pan + chan_pan) as f32;
        }
    }

    /// One host block: overwrites `l`/`r` (silence when no voice is alive).
    fn block(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        if self.voices.is_empty() {
            return;
        }
        let mut mono = [0.0f32; MAX_BLOCK];
        let mut vi = 0usize;
        while vi < self.voices.len() {
            {
                let v = &mut self.voices[vi];
                if self.tick || v.pr.first > 0 {
                    v.pr.control(&self.s); // (the pitch target does not reach Fruit Kick)
                }
            }
            let finished = self.render_voice(vi, &mut mono, n);
            for j in 0..n {
                self.buf_a[2 * j] = mono[j];
                self.buf_a[2 * j + 1] = mono[j];
            }
            let v = &mut self.voices[vi];
            let ended = flvp::mix_voice(
                &self.s,
                &mut v.pr,
                &mut self.buf_a[..2 * n],
                &mut self.buf_b[..2 * n],
                n,
                v.fvol,
                v.fpan,
                l,
                r,
            );
            if finished || ended {
                self.voices.remove(vi);
            } else {
                vi += 1;
            }
        }
        self.tick = false;
    }

    /// The host's per-tick callback: the next block steps the articulators; global LFO phases advance now.
    fn on_tick(&mut self) {
        self.tick = true;
        self.s.advance_global();
    }

    fn render_voice(&mut self, vi: usize, buf: &mut [f32], n: usize) -> bool {
        let t = sine_table();
        let p = self.p.clone();
        let v = &mut self.voices[vi];
        let mut ph = v.phase;
        let mut inc = v.inc;
        let mut amp = v.amp;
        let floor = p.floor as f32;
        for b in buf.iter_mut().take(n) {
            *b = t[(ph >> 18) as usize] * amp;
            ph = ph.wrapping_add(rint64(inc as f64) as u32);
            amp *= p.adec;
            if floor < inc {
                inc *= p.fdec;
            } else {
                inc = floor;
            }
        }
        v.phase = ph;
        v.inc = inc;
        v.amp = amp;
        if p.p[5] > 0 {
            // FL's host waveshaper: curve set 0, curve 10, drive 0.1
            host_shaper(&mut buf[..n], 0, 10, p.dry, p.wet, 0.1, self.offline);
        }
        (amp.to_bits() as i32) < (0.0002f32.to_bits() as i32)
    }
}

// ---- state ----

/// True when the engine can read this Fruit Kick state (version 0 or 1, the six parameters present).
pub fn state_usable(state: &[u8]) -> bool {
    let v = i32_at(state, 0);
    (v == 0 || v == 1) && state.len() >= 4 + 6 * 4
}

/// A version-0 state turned into a version-1 one whose snapshot holds the five 68-byte channel envelope records
/// (0xDA: Pan, Vol, Cutoff, Res, Pitch) and the filter cutoff/resonance/type (0xDB); other states unchanged.
pub fn with_channel_envelope(state: &[u8], envelope_records: &[Vec<u8>], cutoff: i32, resonance: i32, filter_type: i32) -> Vec<u8> {
    if i32_at(state, 0) != 0 || state.len() < 28 || envelope_records.len() < 5 {
        return state.to_vec();
    }
    for k in 0..5 {
        if envelope_records[k].len() < 68 {
            return state.to_vec();
        }
    }
    let mut out = vec![0u8; 400];
    out[..4].copy_from_slice(&1i32.to_le_bytes());
    out[4..28].copy_from_slice(&state[4..28]);
    for k in 0..5 {
        out[32 + 68 * k..32 + 68 * k + 68].copy_from_slice(&envelope_records[k][..68]);
    }
    out[32 + 0x15c..32 + 0x160].copy_from_slice(&cutoff.to_le_bytes());
    out[32 + 0x160..32 + 0x164].copy_from_slice(&resonance.to_le_bytes());
    out[32 + 0x168..32 + 0x16c].copy_from_slice(&filter_type.to_le_bytes());
    out
}

/// What this state uses that is not modelled exactly (empty: nothing), for reports.
pub fn fallbacks(state: &[u8]) -> Vec<String> {
    if !state_usable(state) {
        return vec!["unreadable state".to_string()];
    }
    Vec::new()
}

/// Raw integer parameter 0…5 (Max freq, Min freq, Freq decay, Amp decay, Click, Distortion), 0 if absent.
pub fn param(state: &[u8], index: i32) -> i32 {
    if state_usable(state) && (0..6).contains(&index) { i32_at(state, 4 + 4 * index as usize) } else { 0 }
}

pub fn set_param(state: &mut [u8], index: i32, value: i32) -> bool {
    if !state_usable(state) || !(0..6).contains(&index) {
        return false;
    }
    state[4 + 4 * index as usize..4 + 4 * index as usize + 4].copy_from_slice(&value.to_le_bytes());
    true
}

/// One reference note (`fruitkick::RefNote`).
#[derive(Clone, Copy, Debug)]
pub struct RefNote {
    pub start: usize,
    pub key: i32,
    pub final_vol: f64,
    pub final_pan: f64,
    pub pitch_cents: f64,
    pub release: i64,
}

impl Default for RefNote {
    fn default() -> Self {
        Self { start: 0, key: 60, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }
    }
}

/// Renders like `fruitkick::renderReference`: host blocks split at every note and tick event, the plugin's tick
/// callback before the block that starts at each sample in `ticks`; tempo/PPQ for the envelope time conversion.
/// Interleaved stereo; empty if the state is unusable.
#[allow(clippy::too_many_arguments)]
pub fn render_reference(
    state: &[u8],
    notes: &[RefNote],
    sample_rate: f64,
    length: usize,
    block: usize,
    ticks: &[usize],
    tempo: f64,
    ppq: i32,
    offline: bool,
) -> Vec<f32> {
    let mut e = Engine {
        p: Params::default(),
        fs: sample_rate,
        s: flvp::Settings::default(),
        buf_a: vec![0.0; 2 * MAX_BLOCK],
        buf_b: vec![0.0; 2 * MAX_BLOCK],
        voices: Vec::with_capacity(MAX_VOICES),
        tick: false,
        max_poly: 0,
        next_id: 0,
        offline,
    };
    if length == 0 || !e.init(state, sample_rate, tempo, ppq, offline) {
        return Vec::new();
    }
    let mut evs: Vec<usize> = ticks.to_vec();
    for nt in notes {
        evs.push(nt.start);
        if nt.release >= 0 {
            evs.push(nt.release as usize);
        }
    }
    let block = block.clamp(1, MAX_BLOCK);
    let mut out = vec![0.0f32; 2 * length];
    let mut id: Vec<i64> = vec![-1; notes.len()];
    let mut l = [0.0f32; MAX_BLOCK];
    let mut r = [0.0f32; MAX_BLOCK];
    let mut t = 0usize;
    while t < length {
        for (i, nt) in notes.iter().enumerate() {
            if nt.start == t {
                id[i] = e.trigger(nt.key, 1.0, nt.final_vol as f32, nt.final_pan as f32, nt.pitch_cents) as i64;
            }
            if nt.release == t as i64 && id[i] >= 0 {
                for vi in 0..e.voices.len() {
                    if e.voices[vi].id as i64 == id[i] && !e.voices[vi].released {
                        e.release(vi);
                    }
                }
            }
        }
        for &tk in ticks {
            if tk == t {
                e.on_tick();
            }
        }
        let mut m = block.min(length - t);
        for &ev in &evs {
            if t < ev && ev < t + m {
                m = ev - t;
            }
        }
        if !e.voices.is_empty() {
            e.block(&mut l, &mut r, m);
            for j in 0..m {
                out[2 * (t + j)] = l[j];
                out[2 * (t + j) + 1] = r[j];
            }
        }
        t += m;
    }
    out
}

/// The Fruit Kick instrument front-end (`FruitKickInstrument`).
pub struct FruitKickInstrument {
    state: Vec<u8>,
    engine: Option<Engine>,
    rate: f64,
    tempo: f64,
    pitch_cents: f32,
    mono: bool,
    voice_props: bool,
    channel_vol: f64,
    channel_pan: f64,
    tick_in: f64,
    next_pan: f32,
    next_cents: f32,
    buf_l: [f32; MAX_BLOCK],
    buf_r: [f32; MAX_BLOCK],
    identity: NoteIdentity,
}

impl Default for FruitKickInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl FruitKickInstrument {
    pub fn new() -> Self {
        Self {
            state: Vec::new(),
            engine: None,
            rate: 44100.0,
            tempo: 120.0,
            pitch_cents: 0.0,
            mono: false,
            voice_props: true,
            channel_vol: 1.0,
            channel_pan: 0.0,
            tick_in: 0.0,
            next_pan: 0.0,
            next_cents: 0.0,
            buf_l: [0.0; MAX_BLOCK],
            buf_r: [0.0; MAX_BLOCK],
            identity: NoteIdentity::default(),
        }
    }

    fn rebuild(&mut self) {
        let mut e = Engine {
            p: Params::default(),
            fs: self.rate,
            s: flvp::Settings::default(),
            buf_a: vec![0.0; 2 * MAX_BLOCK],
            buf_b: vec![0.0; 2 * MAX_BLOCK],
            voices: Vec::with_capacity(MAX_VOICES),
            tick: false,
            max_poly: 0,
            next_id: 0,
            offline: false,
        };
        if e.init(&self.state, self.rate, self.tempo, 96, false) {
            self.engine = Some(e);
        } else {
            self.engine = None;
        }
    }
}

impl Instrument for FruitKickInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        self.rebuild();
    }

    fn configure(&mut self, channel: &lynx_core::song::ChannelDef, bpm: f64) {
        self.pitch_cents = channel.sampler.pitch * 100.0;
        self.mono = channel.max_polyphony == 1;
        self.voice_props = channel.engine_rev >= 5;
        let b = if bpm > 0.0 { bpm } else { 120.0 };
        let state = channel.plugin_state.as_slice().to_vec();
        if state == self.state && b == self.tempo {
            return;
        }
        // a knob turned on the page: only the six parameters differ → the running engine takes them
        if b == self.tempo
            && self.engine.is_some()
            && state.len() == self.state.len()
            && state_usable(&state)
            && state_usable(&self.state)
            && state[..4] == self.state[..4]
            && state[28..] == self.state[28..]
        {
            for i in 0..6 {
                let v = param(&state, i);
                if v != param(&self.state, i) {
                    if let Some(e) = self.engine.as_mut() {
                        e.set_param(i, v);
                    }
                }
            }
            self.state = state;
            return;
        }
        self.state = state;
        self.tempo = b;
        self.rebuild();
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        let Some(e) = self.engine.as_mut() else { return };
        e.max_poly = if self.mono { 1 } else { 0 };
        let vel = velocity.clamp(0.0, 1.0) as f64;
        let init_vol = (11.0f64.powf(1.28 * vel) - 1.0) / 10.0; // FL's Init.Vol
        e.trigger(
            key.clamp(0, 127),
            init_vol,
            (init_vol * self.channel_vol) as f32,
            (self.next_pan as f64 + self.channel_pan) as f32,
            self.pitch_cents as f64 + self.next_cents as f64,
        );
        if let Some(v) = e.voices.last_mut() {
            v.note_pan = self.next_pan as f64;
            v.lynx_note = self.identity.on_note_id;
        }
        self.next_pan = 0.0;
        self.next_cents = 0.0;
    }

    fn note_off(&mut self, key: i32) {
        if let Some(e) = self.engine.as_mut() {
            e.release_key(key, self.identity.off_note_id);
        }
    }

    fn all_notes_off(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            for vi in 0..e.voices.len() {
                if !e.voices[vi].released {
                    e.release(vi);
                }
            }
        }
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        let r = drumranges::fruit_kick(index);
        if let Some(e) = self.engine.as_mut() {
            if r.valid && value.is_finite() {
                e.set_param(index, r.raw(value) as i32);
            }
        }
    }

    fn set_next_note_expression(&mut self, pan: f32, cents: f32, _porta: bool) {
        self.next_pan = pan;
        self.next_cents = cents;
    }

    fn voice_property(&mut self, key: i32, prop: Prop, value: f32) {
        if !self.voice_props || !value.is_finite() {
            return;
        }
        let Some(e) = self.engine.as_mut() else { return };
        let key = key.clamp(0, 127);
        for v in e.voices.iter_mut() {
            if v.key != key || v.released {
                continue;
            }
            match prop {
                Prop::Velocity => v.init_vol = (11.0f64.powf(1.28 * (value.clamp(0.0, 1.0) as f64)) - 1.0) / 10.0,
                Prop::Pan => v.note_pan = value.clamp(-1.0, 1.0) as f64,
                _ => continue,
            }
            v.fvol = (v.init_vol * self.channel_vol) as f32;
            v.fpan = (v.note_pan + self.channel_pan) as f32;
        }
    }

    fn idle(&self) -> bool {
        self.engine.as_ref().is_none_or(|e| e.quiet())
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        let Some(e) = self.engine.as_mut() else { return };
        if n == 0 {
            return;
        }
        let vol = ((gain_left as f64 * gain_left as f64 + gain_right as f64 * gain_right as f64) * 0.5).sqrt();
        let mut pan = if vol > 0.0 {
            (gain_right as f64).atan2(gain_left as f64) * (4.0 / std::f64::consts::PI) - 1.0
        } else {
            0.0
        };
        if pan.abs() < 1e-9 {
            pan = 0.0;
        }
        if vol != self.channel_vol || pan != self.channel_pan {
            self.channel_vol = vol;
            self.channel_pan = pan;
            e.set_levels(vol, pan);
        }
        // the framework steps its envelopes once per sequencer tick (96 PPQ of the song tempo)
        let per_tick = self.rate * 60.0 / (self.tempo * 96.0);
        let mut done = 0;
        while done < n {
            let mut m = HOST_BLOCK.min(n - done);
            if self.tick_in <= 0.0 {
                e.on_tick();
                self.tick_in += per_tick;
            }
            let until_tick = self.tick_in.ceil() as i32;
            if until_tick > 0 && (until_tick as usize) < m {
                m = until_tick as usize;
            }
            if !e.quiet() {
                e.block(&mut self.buf_l[..m], &mut self.buf_r[..m], m);
                for i in 0..m {
                    left[done + i] += self.buf_l[i];
                    right[done + i] += self.buf_r[i];
                }
            }
            self.tick_in -= m as f64;
            done += m;
        }
    }

    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }

    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_state(version: i32) -> Vec<u8> {
        let mut s = vec![0u8; 28];
        s[..4].copy_from_slice(&version.to_le_bytes());
        for i in 0..6 {
            let v = [0x8000_0000u32 as i32, 3600, 0x2000_0000u32 as i32, 0x2000_0000u32 as i32, 0, 0][i];
            s[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        s
    }

    #[test]
    fn state_helpers() {
        let mut s = make_state(0);
        assert!(state_usable(&s));
        assert_eq!(param(&s, 1), 3600);
        assert!(set_param(&mut s, 2, 1234));
        assert_eq!(param(&s, 2), 1234);
        assert!(!set_param(&mut s, 6, 1));
        assert_eq!(param(&s, 6), 0);
        assert!(fallbacks(&s).is_empty());
        assert_eq!(fallbacks(&[]), vec!["unreadable state".to_string()]);
        assert!(!state_usable(&make_state(2)));
    }

    #[test]
    fn a_version_zero_state_takes_the_channel_envelope() {
        let s = make_state(0);
        let recs: Vec<Vec<u8>> = (0..5).map(|_| vec![7u8; 68]).collect();
        let out = with_channel_envelope(&s, &recs, 100, 20, 3);
        assert_eq!(i32_at(&out, 0), 1);
        assert_eq!(out.len(), 400);
        assert_eq!(&out[32..32 + 68], &recs[0][..]);
        assert_eq!(i32_at(&out, 32 + 0x15c), 100);
        assert_eq!(i32_at(&out, 32 + 0x160), 20);
        assert_eq!(i32_at(&out, 32 + 0x168), 3);
        // not version 0: unchanged
        assert_eq!(with_channel_envelope(&make_state(1), &recs, 100, 20, 3), make_state(1));
    }

    #[test]
    fn the_instrument_plays_configures_and_moves_its_voices() {
        use crate::drum_param_ranges;
        use lynx_core::cowvector::CowVector;
        use lynx_core::song::ChannelDef;

        let mut inst = FruitKickInstrument::new();
        inst.prepare(48000.0);
        let mut ch = ChannelDef::default();
        ch.plugin_state = CowVector::from_vec(make_state(0));
        ch.max_polyphony = 1;
        ch.engine_rev = 5;
        inst.configure(&ch, 120.0);
        inst.note_on(60, 1.0);
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        assert!(l.iter().any(|&x| x != 0.0));
        // a live knob and a voice property act without a rebuild
        inst.set_parameter(0, drum_param_ranges::fruit_kick(0).raw(0.5) / drum_param_ranges::fruit_kick(0).high);
        inst.voice_property(60, Prop::Pan, 0.5);
        inst.voice_property(60, Prop::Velocity, 0.25);
        let mut l2 = vec![0.0f32; 512];
        let mut r2 = vec![0.0f32; 512];
        inst.render(&mut l2, &mut r2, 512, 1.0, 1.0);
        assert!(l2.iter().any(|&x| x != 0.0));
        inst.note_off(60);
        inst.all_notes_off();
        assert!(!inst.idle()); // released voices still ring through the end fade
        let mut l3 = vec![0.0f32; 2048];
        let mut r3 = vec![0.0f32; 2048];
        inst.render(&mut l3, &mut r3, 2048, 1.0, 1.0);
        assert!(inst.idle());
    }

    #[test]
    fn a_hit_renders_and_decays() {
        let state = make_state(0);
        let notes = [RefNote { start: 0, key: 60, ..Default::default() }];
        let out = render_reference(&state, &notes, 48000.0, 24000, 512, &[], 120.0, 96, false);
        assert_eq!(out.len(), 48000);
        let peak = out.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(peak > 1e-3, "peak {peak}");
        let head = out[..2 * 2000].iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        let tail = out[2 * 20000..].iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(tail < head, "tail {tail} head {head}");
    }

    /// The C++ test's state A: 8 int32 head fields, version 0.
    fn cpp_state_a() -> Vec<u8> {
        let w: [i32; 8] = [0, 0, -600, 64, 128, 32, 20, 0];
        let mut b = Vec::new();
        for v in w {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// The C++ test's state B: version 1, five envelope records, a cutoff.
    fn cpp_state_b() -> Vec<u8> {
        let mut b = vec![0u8; 400];
        let head: [i32; 7] = [1, 624, -8, 42, 86, 64, 0];
        for (i, v) in head.iter().enumerate() {
            b[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        let mut recs = [[0i32; 17]; 5];
        for r in recs.iter_mut() {
            *r = [0, 0, 100, 20000, 20000, 30000, 50, 20000, 0, 100, 20000, 0, 32950, 0, 0, 0, 0];
        }
        recs[0] = [0, 0, 100, 20000, 20000, 30000, 50, 20000, 0, 100, 3000, 64, 20000, 1, 0, 0, 0];
        recs[1] = [4, -1, 100, 3000, 100, 25000, 64, 15000, 0, 100, 20000, 0, 32950, 0, 0, 40, -101];
        for (k, r) in recs.iter().enumerate() {
            for (i, v) in r.iter().enumerate() {
                b[32 + 68 * k + 4 * i..32 + 68 * k + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        b[32 + 0x15c..32 + 0x160].copy_from_slice(&256i32.to_le_bytes());
        b
    }

    fn matches_golden(y: &[f32], golden: &[(usize, f32, f32)], rms: f64) {
        for &(i, l, r) in golden {
            assert!((y[2 * i] - l).abs() < 1e-6, "left[{i}] = {} not {l}", y[2 * i]);
            assert!((y[2 * i + 1] - r).abs() < 1e-6, "right[{i}] = {} not {r}", y[2 * i + 1]);
        }
        let e: f64 = y.iter().map(|&v| (v as f64) * (v as f64)).sum();
        let got = (e / y.len() as f64).sqrt();
        assert!((got - rms).abs() < 1e-6, "rms {got} not {rms}");
    }

    #[test]
    fn fruitkick_engine_from_the_cpp_reference() {
        // Port of tests/tests.cpp TEST (fruitkick_engine)'s goldens: the two states, 44.1 kHz, host blocks
        // of 512; C5 at 0 held, C6 at 3000 (Final.Vol 0.5, pan 0.3) released at 9000. Tempo 140, PPQ 96.
        let a = cpp_state_a();
        let b = cpp_state_b();
        assert!(state_usable(&a) && state_usable(&b));
        assert!(!state_usable(&a[..20]));
        assert_eq!(param(&a, 1), -600);
        assert_eq!(param(&b, 0), 624);
        assert!(fallbacks(&a).is_empty() && fallbacks(&b).is_empty());

        let notes = [
            RefNote { start: 0, key: 60, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 },
            RefNote { start: 3000, key: 72, final_vol: 0.5, final_pan: 0.3, pitch_cents: 0.0, release: 9000 },
        ];
        let ya = render_reference(&a, &notes, 44100.0, 20000, 512, &[], 140.0, 96, false);
        assert_eq!(ya.len(), 40000);
        matches_golden(
            &ya,
            &[
                (10, 0.803601742, 0.803601742),
                (700, 0.185467482, 0.185467482),
                (2900, -0.63492614, -0.63492614),
                (3100, 0.339092523, 0.544403195),
                (5000, -0.0974622667, -0.150664076),
                (9100, 0.124622017, 0.0544089526),
                (9400, -0.146487325, -0.144867823),
                (15000, 0.009439799, 0.009439799),
            ],
            0.284267665614,
        );
        let ticks: Vec<usize> = (115..20000).step_by(230).collect();
        let yb = render_reference(&b, &notes, 44100.0, 20000, 512, &ticks, 140.0, 96, false);
        matches_golden(
            &yb,
            &[
                (10, -0.00760388654, -0.00760388654),
                (700, 0.386696398, 0.442232877),
                (2900, -0.123097703, -0.302172035),
                (3100, 0.0523624197, 0.0877688825),
                (5000, 0.045177035, 0.100505695),
                (9100, -0.00423920294, 0.00810315367),
                (9400, 0.00482427329, -0.010199016),
                (15000, -0.000171193431, 1.01026744e-05),
            ],
            0.117964927585,
        );
    }

    #[test]
    fn fruitkick_instrument_from_the_cpp_reference() {
        // Port of tests/tests.cpp TEST (fruitkick_engine)'s instrument part: the same engine behind
        // LYNX's channel gains (V = 1, centre), velocity → Init.Vol (link velocity on).
        use lynx_core::cowvector::CowVector;
        use lynx_core::song::ChannelDef;
        let a = cpp_state_a();
        let mut ch = ChannelDef::default();
        ch.plugin_state = CowVector::from_vec(a.clone());
        let mut inst = FruitKickInstrument::new();
        inst.configure(&ch, 140.0);
        inst.prepare(44100.0);
        let (mut l, mut r) = (vec![0.0f32; 8192], vec![0.0f32; 8192]);
        for b in 0..16 {
            if b == 0 {
                inst.note_on(60, 0.78125);
            }
            if b == 10 {
                inst.note_off(60);
            }
            inst.render(&mut l[512 * b..512 * (b + 1)], &mut r[512 * b..512 * (b + 1)], 512, 1.0, 1.0);
        }
        let iv = (11.0f64.powf(1.28 * 0.78125) - 1.0) / 10.0;
        let notes = [RefNote { start: 0, key: 60, final_vol: iv, release: 5120, ..Default::default() }];
        let reference = render_reference(&a, &notes, 44100.0, 8192, 512, &[], 140.0, 96, false);
        let mut diff = 0.0f64;
        let mut energy = 0.0f64;
        for i in 0..8192 {
            diff = diff.max((l[i] - reference[2 * i]).abs() as f64);
            diff = diff.max((r[i] - reference[2 * i + 1]).abs() as f64);
            energy += (l[i] as f64) * (l[i] as f64);
        }
        assert!(diff < 1e-6, "diff {diff}");
        assert!(energy > 1e-2, "energy {energy}");
    }

    #[test]
    fn golden_vector_matches_the_cpp_reference() {
        // C++ `fruitkick::renderReference`, captured from build-cpp/liblynx_core.a with the same input:
        // FNV-1a over every output sample's bits = 02016b20a52720cb (48000 samples)
        let state = make_state(0);
        let notes = [RefNote { start: 0, key: 60, ..Default::default() }];
        let out = render_reference(&state, &notes, 48000.0, 24000, 512, &[], 120.0, 96, false);
        let mut h: u64 = 1469598103934665603;
        for f in &out {
            h ^= f.to_bits() as u64;
            h = h.wrapping_mul(1099511628211);
        }
        assert_eq!(out.len(), 48000);
        assert_eq!(format!("{h:016x}"), "02016b20a52720cb");
    }

    #[test]
    fn a_release_starts_the_end_fade() {
        let state = make_state(0);
        let held = [RefNote { start: 0, key: 60, ..Default::default() }];
        let released = [RefNote { start: 0, key: 60, release: 4800, ..Default::default() }];
        let a = render_reference(&state, &held, 48000.0, 24000, 512, &[], 120.0, 96, false);
        let b = render_reference(&state, &released, 48000.0, 24000, 512, &[], 120.0, 96, false);
        assert_ne!(a, b);
        let tail = b[2 * 16000..].iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(tail < 1e-3, "the end fade leaves silence, tail {tail}");
    }
}

