//! Fruity DX10's reference engine (`src/core/Dx10.cpp`), the half `tools/dx10render.cpp`
//! drives: the 22 raw parameters, the per-voice FM pair, the amplitude envelope and the
//! plugin voice processor (`lynx-dsp-e`'s `fl_voice_processor`: articulators, filter, pan law,
//! gain ramps, end fade).
//!
//! Ported here rather than in `lynx-dsp-e` because the task confines the work to this crate;
//! the engine half is the only part the render tool uses (the `Instrument` wrapper, the
//! mailbox and the live pitch/slide paths stay in the C++).

use lynx_dsp_e::fl_voice_processor::{default_snapshot, mix_voice, Proc, Settings};

const PARAM_COUNT: usize = 22;
const MAX_VOICES: usize = 256;
const SNAPSHOT_SIZE: usize = 364;
/// the plugin applies a snapshot when this many bytes follow the 92-byte parameter block
const STATE_WITH_SNAPSHOT: usize = 4 + 0x5c + SNAPSHOT_SIZE;

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn round_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

fn bits_of(x: f32) -> i32 {
    x.to_bits() as i32
}

fn sine_table() -> &'static [f32; 16384] {
    static TABLE: std::sync::OnceLock<[f32; 16384]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0f32; 16384];
        for (i, v) in t.iter_mut().enumerate() {
            *v = ((2 * i) as f64 * std::f64::consts::PI / 16384.0).sin() as f32;
        }
        t
    })
}

#[derive(Clone, Copy, Default)]
struct Params {
    raw: [i32; PARAM_COUNT],
}

impl Params {
    fn p(&self, i: usize) -> f32 {
        let (lo, hi) = if i == 21 { (-3, 3) } else { (0, 65536) };
        (self.raw[i] - lo) as f32 / (hi - lo) as f32
    }
}

fn parse_state(d: &[u8]) -> Option<Params> {
    if d.len() < 4 + 4 * PARAM_COUNT {
        return None;
    }
    let version = i32_at(d, 0); // FUN_00734940: any version below 3 (signed) except 0x7fffffff
    if version == 0x7fffffff || version >= 3 {
        return None;
    }
    let mut p = Params::default();
    for i in 0..PARAM_COUNT {
        p.raw[i] = i32_at(d, 4 + 4 * i);
    }
    Some(p)
}

fn snapshot_of<'a>(state: &'a [u8], fallback: &'a [u8; SNAPSHOT_SIZE]) -> &'a [u8] {
    if state.len() >= STATE_WITH_SNAPSHOT { &state[96..96 + SNAPSHOT_SIZE] } else { fallback }
}

#[derive(Clone)]
struct Voice {
    fpitch: f32,
    fpitch_base: f32,
    fvol: f32,
    fpan: f32,
    cur_pitch: f32,
    phi: f32,
    d: f32,
    vibofs: f32,
    l1: f32,
    t1: f32,
    c1: f32,
    k1: f32,
    l2: f32,
    t2: f32,
    c2: f32,
    k2: f32,
    ph1: u32,
    inc1: u32,
    ph2: u32,
    inc2: u32,
    target: f32,
    g: f32,
    a: f32,
    env: f32,
    dec: f32,
    cnt: i32,
    ended: bool,
    released: bool,
    serial: u64,
    proc: Proc,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            fpitch: 0.0,
            fpitch_base: 0.0,
            fvol: 1.0,
            fpan: 0.0,
            cur_pitch: 0.0,
            phi: 0.0,
            d: 0.0,
            vibofs: 0.0,
            l1: 0.0,
            t1: 0.0,
            c1: 0.0,
            k1: 1.0,
            l2: 0.0,
            t2: 0.0,
            c2: 0.0,
            k2: 1.0,
            ph1: 0,
            inc1: 0,
            ph2: 0,
            inc2: 0,
            target: 0.0,
            g: 0.0,
            a: 0.0,
            env: 0.0,
            dec: 0.0,
            cnt: 0,
            ended: false,
            released: false,
            serial: 0,
            proc: Proc::default(),
        }
    }
}

#[derive(Default)]
struct Engine {
    p: Params,
    s: Settings,
    snap: Vec<u8>,
    fs: i32,
    max_poly: i32,
    d0: f32,
    ratio1: f32,
    init1: f32,
    sus1: f32,
    vel1: f32,
    ratio2: f32,
    init2: f32,
    sus2: f32,
    vel2: f32,
    vib: f32,
    att: f32,
    dec: f32,
    rel: f32,
    time1: f32,
    mrel1: f32,
    time2: f32,
    mrel2: f32,
    rich: f32,
    thru: f32,
    lfo_rate: f32,
    waveform: f32,
    lfo_s: f32,
    lfo_c: f32,
    mod_wheel: f32,
    bend: f32,
    listed: bool,
    tick_pending: bool,
    voices: Vec<Voice>,
    used: Vec<bool>,
    order: Vec<usize>,
    count: usize,
    serials: u64,
    mono: Vec<f32>,
    buf_a: Vec<f32>,
    buf_b: Vec<f32>,
}

impl Engine {
    fn new() -> Self {
        let mut e = Self { lfo_c: 1.0, bend: 1.0, ..Default::default() };
        e.voices = (0..MAX_VOICES).map(|_| Voice::default()).collect();
        e.used = vec![false; MAX_VOICES];
        e.order = vec![0; MAX_VOICES];
        e.snap = vec![0; SNAPSHOT_SIZE];
        e
    }

    fn init(&mut self, params: Params, sample_rate: f64, snapshot: &[u8], ppq: i32, tempo: f64) {
        self.p = params;
        self.fs = sample_rate.round() as i32;
        self.snap.copy_from_slice(&snapshot[..SNAPSHOT_SIZE]);
        self.timing(ppq, tempo);
        self.update();
    }

    fn timing(&mut self, ppq: i32, tempo: f64) {
        self.s.retime(&self.snap, ppq, tempo);
    }

    fn update(&mut self) {
        let inv = (1.0 / self.fs as f64) as f32;
        let r44 = (44100.0 / self.fs as f64) as f32;
        let p = |i: usize| self.p.p(i) as f64;
        let oct = (p(21) * 6.9).floor();
        self.d0 = (inv as f64 * 8.175798915644 * 2.0f64.powf(oct - 2.0)) as f32;
        let coarse = |i: usize| (p(i) * 40.1 * p(i)).floor() as f32;
        let fine = |i: usize| {
            if p(i) >= 0.5 {
                match round_even(p(i) * 8.9) {
                    4 => 0.25f32,
                    5 => 0.333333343f32,
                    6 => 0.5f32,
                    7 => 0.666666687f32,
                    _ => 0.75f32,
                }
            } else {
                (p(i) * 0.2 * p(i)) as f32
            }
        };
        self.ratio1 = (coarse(3) + fine(4)) * 1073741824.0f32;
        self.init1 = (r44 as f64 * 0.0002 * p(5) * p(5)) as f32;
        self.sus1 = (r44 as f64 * 0.0002 * p(7) * p(7)) as f32;
        self.vel1 = self.p.p(9);
        self.ratio2 = (coarse(14) + fine(15)) * 1073741824.0f32;
        self.init2 = (r44 as f64 * 0.0002 * p(16) * p(16)) as f32;
        self.sus2 = (r44 as f64 * 0.0002 * p(18) * p(18)) as f32;
        self.vel2 = self.p.p(20);
        self.vib = (p(10) * 0.001 * p(10)) as f32;
        let ninv = -(inv as f64);
        self.att = (1.0 - (ninv * (8.0 - p(0) * 8.0).exp()).exp()) as f32;
        self.dec = if p(1) > 0.98 { 1.0 } else { (ninv * (5.0 - p(1) * 8.0).exp()).exp() as f32 };
        self.rel = (ninv * (5.0 - p(2) * 5.0).exp()).exp() as f32;
        self.time1 = (1.0 - (ninv * (6.0 - p(6) * 7.0).exp()).exp()) as f32;
        self.mrel1 = (1.0 - (ninv * (5.0 - p(8) * 8.0).exp()).exp()) as f32;
        self.time2 = (1.0 - (ninv * (6.0 - p(17) * 7.0).exp()).exp()) as f32;
        self.mrel2 = (1.0 - (ninv * (5.0 - p(19) * 8.0).exp()).exp()) as f32;
        self.rich = (0.5 - p(11) * 3.0 * p(11)) as f32;
        self.thru = (p(12) * 0.25 * p(12)) as f32;
        self.lfo_rate = (inv as f64 * 15707.499999999998 * p(13) * p(13)) as f32;
        self.waveform = self.p.p(11);
    }

    fn steal(&mut self) {
        if self.max_poly <= 0 || self.max_poly as usize > self.count {
            return;
        }
        let mut unfinished = 0;
        let mut best: Option<usize> = None;
        let mut lowest = 2.0f32;
        for i in 0..self.count {
            let slot = self.order[i];
            let v = &self.voices[slot];
            if !v.ended {
                unfinished += 1;
                if v.target < lowest {
                    lowest = v.target;
                    best = Some(slot);
                }
            }
        }
        if unfinished >= self.max_poly as usize {
            if let Some(b) = best {
                self.voices[b].ended = true;
                self.voices[b].target = 0.0;
            }
        }
    }

    fn trigger(&mut self, init_vol: f32, final_pitch: f32, final_vol: f32, final_pan: f32) -> usize {
        self.steal();
        if self.count >= MAX_VOICES {
            let old = self.oldest();
            self.remove_at(old);
        }
        let mut slot = 0;
        while self.used[slot] {
            slot += 1;
        }
        self.used[slot] = true;
        self.serials += 1;
        let mut v = Voice { serial: self.serials, ..Default::default() };
        v.fpitch = final_pitch;
        v.fpitch_base = final_pitch;
        v.cur_pitch = final_pitch;
        v.fvol = final_vol;
        v.fpan = final_pan;
        let k = round_even(final_pitch as f64);
        let q = k / 100; // C division
        let frac = (k - 100 * q) as f32 * 0.01;
        let mut note = ((final_pitch * 0.01 - frac) + 60.0) as i32;
        note = note.min(127).max(0);
        let mut x = init_vol * 10.0;
        let lim = 20.5511818f32;
        if x > lim {
            x = lim;
        }
        let a = (x + 1.0).ln();
        let b = (lim + 1.0).ln();
        let mut val = round_even(((a / b) as f32 * 127.0) as f64);
        val = val.min(1270).max(0);
        let vf = val as f32;
        let mut ratio = ((note as f32 + frac) as f64 * 0.05776226505).exp() as f32;
        v.d = self.d0 * self.bend * ratio;
        if ratio as f64 > 50.0 {
            ratio = 50.0;
        }
        let l1 = (ratio as f64 * (self.vel1 * (vf - 64.0) + 64.0) as f64) as f32;
        v.l1 = self.init1 * l1;
        v.t1 = self.sus1 * l1;
        v.c1 = self.time1;
        v.inc1 = round_even((self.ratio1 * v.d) as f64) as u32;
        let l2 = (ratio as f64 * (self.vel2 * (vf - 64.0) + 64.0) as f64) as f32;
        v.l2 = self.init2 * l2;
        v.t2 = self.sus2 * l2;
        v.c2 = self.time2;
        v.inc2 = round_even((self.ratio2 * v.d) as f64) as u32;
        v.target = ((1.5 - self.waveform as f64) * 0.0035000001080334187 * (vf + 10.0) as f64) as f32;
        v.g = (1.2 / v.target as f64) as f32;
        v.a = self.att;
        v.env = 0.0;
        v.dec = self.dec;
        v.proc.init(&self.s);
        self.voices[slot] = v;
        self.order[self.count] = slot;
        self.count += 1;
        slot
    }

    fn release(&mut self, slot: usize) {
        let v = &mut self.voices[slot];
        v.released = true;
        v.dec = self.rel;
        v.target = v.env;
        v.a = 1.0;
        v.t1 = 0.0;
        v.c1 = self.mrel1;
        v.t2 = 0.0;
        v.c2 = self.mrel2;
    }

    fn repitch(&mut self, slot: usize) {
        let v = &mut self.voices[slot];
        let k = round_even(v.cur_pitch as f64);
        let q = k / 100;
        let note = (q + 60).clamp(0, 127) as f32;
        let frac = ((k - 100 * q) as f64 / 100.0) as f32;
        let r = ((note + frac) as f64 * 0.05776226505).exp() as f32;
        v.d = self.d0 * self.bend * r;
        v.inc1 = round_even((self.ratio1 * v.d) as f64) as u32;
        v.inc2 = round_even((self.ratio2 * v.d) as f64) as u32;
    }

    fn voice_render(&mut self, slot: usize, x: &mut [f32], n: usize) {
        if self.voices[slot].fpitch != self.voices[slot].cur_pitch {
            self.voices[slot].cur_pitch = self.voices[slot].fpitch;
            self.repitch(slot);
        }
        let v = &mut self.voices[slot];
        let sine = sine_table();
        let mut phi = v.phi;
        let mut d = v.d + v.vibofs;
        for i in 0..n {
            if v.cnt == 0 {
                self.lfo_s += self.lfo_rate * self.lfo_c;
                self.lfo_c -= self.lfo_rate * self.lfo_s;
                v.vibofs = self.lfo_c * (self.mod_wheel + self.vib);
                d = v.d + v.vibofs;
                v.cnt = 100;
            } else {
                v.cnt -= 1;
            }
            v.env += v.a * (v.target - v.env);
            v.target *= v.dec;
            let m1 = v.k1 * sine[(v.ph1 >> 18) as usize];
            phi = ((phi + d) + v.l1 * m1) + (v.l2 * v.k2) * sine[(v.ph2 >> 18) as usize];
            v.l1 += v.c1 * (v.t1 - v.l1);
            v.l2 += v.c2 * (v.t2 - v.l2);
            v.ph1 = v.ph1.wrapping_add(v.inc1);
            v.ph2 = v.ph2.wrapping_add(v.inc2);
            if phi.abs() > 1.0 {
                if phi < 0.0 {
                    while phi.abs() > 1.0 {
                        phi += 2.0;
                    }
                } else {
                    while phi.abs() > 1.0 {
                        phi -= 2.0;
                    }
                }
            }
            let pp = phi * phi;
            let shaped = phi + (pp * phi) * ((self.rich * (pp - 1.0)) - 1.0);
            x[i] = (v.g * v.env) * (self.thru * m1 + shaped);
        }
        v.phi = phi;
        if bits_of(v.target) < 961656599 {
            v.dec = 1.0;
            v.ended = true;
        }
        if bits_of(v.l1) < 864026624 {
            v.l1 = 0.0;
            v.t1 = 0.0;
        }
        if bits_of(v.l2) < 864026624 {
            v.l2 = 0.0;
            v.t2 = 0.0;
        }
    }

    fn new_tick(&mut self) {
        self.tick_pending = true;
        if self.listed {
            self.s.advance_global();
        }
    }

    fn render(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        if self.count > 0 {
            self.listed = true;
        }
        let tick = self.tick_pending;
        self.tick_pending = false;
        if self.mono.len() < n {
            return;
        }
        for i in 0..self.count {
            let slot = self.order[i];
            if tick || self.voices[slot].proc.first > 0 {
                self.voices[slot].proc.control(&self.s);
                let pitch = self.voices[slot].proc.pitch;
                self.voices[slot].fpitch = self.voices[slot].fpitch_base + pitch;
            }
            let mut mono = std::mem::take(&mut self.mono);
            self.voice_render(slot, &mut mono, n);
            for j in 0..n {
                self.buf_a[2 * j] = mono[j];
                self.buf_a[2 * j + 1] = mono[j];
            }
            self.mono = mono;
            let fvol = self.voices[slot].fvol;
            let fpan = self.voices[slot].fpan;
            let mut proc = std::mem::take(&mut self.voices[slot].proc);
            let ended = mix_voice(&self.s, &mut proc, &mut self.buf_a, &mut self.buf_b, n, fvol, fpan, l, r);
            self.voices[slot].proc = proc;
            if ended {
                self.voices[slot].ended = true;
            }
        }
        // the plugin asks the host to kill finished voices, last to first
        let mut i = self.count as i32 - 1;
        while i >= 0 {
            if self.voices[self.order[i as usize]].ended {
                self.remove_at(i as usize);
            }
            i -= 1;
        }
    }

    fn remove_at(&mut self, i: usize) {
        if i >= self.count {
            return;
        }
        self.used[self.order[i]] = false;
        self.order[i] = self.order[self.count - 1];
        self.count -= 1;
    }

    fn oldest(&self) -> usize {
        let mut best = 0;
        for i in 1..self.count {
            if self.voices[self.order[i]].serial < self.voices[self.order[best]].serial {
                best = i;
            }
        }
        best
    }

    fn prepare_block(&mut self, max_block: usize) {
        let m = max_block.max(1);
        self.mono = vec![0.0; m];
        self.buf_a = vec![0.0; 2 * m];
        self.buf_b = vec![0.0; 2 * m];
    }
}

/// One note for the reference renderer.
#[derive(Clone, Debug)]
pub struct RefNote {
    pub start: i32,
    pub key: i32,
    pub init_vol: f64,
    pub final_vol: f64,
    pub final_pan: f64,
    pub pitch_offset: f64,
    /// sample of the note-off (-1: held)
    pub release: i32,
}

impl Default for RefNote {
    fn default() -> Self {
        Self { start: 0, key: 60, init_vol: 1.0, final_vol: 1.0, final_pan: 0.0, pitch_offset: 0.0, release: -1 }
    }
}

/// Host options.
#[derive(Clone, Debug)]
pub struct RefOptions {
    pub block: i32,
    pub max_poly: i32,
    pub tick: i32,
    pub ppq: i32,
    pub tempo: f64,
}

impl Default for RefOptions {
    fn default() -> Self {
        Self { block: 512, max_poly: 0, tick: 0, ppq: 96, tempo: 140.0 }
    }
}

/// Renders `notes` from `state` like the C++ reference model. Interleaved stereo float samples
/// (2·length); empty if the state is unusable or the length is not positive.
pub fn render_reference(state: &[u8], notes: &[RefNote], sample_rate: f64, length: i32, opt: &RefOptions) -> Vec<f32> {
    let Some(params) = parse_state(state) else { return Vec::new() };
    if length <= 0 {
        return Vec::new();
    }
    let defaults = default_snapshot();
    let snapshot = snapshot_of(state, &defaults);
    let mut engine = Engine::new();
    engine.init(params, sample_rate, snapshot, opt.ppq, opt.tempo);
    engine.max_poly = opt.max_poly;
    let block = opt.block.max(1) as usize;
    engine.prepare_block(block);
    let mut slot = vec![-1i32; notes.len()];
    let mut serial = vec![0u64; notes.len()];
    let length = length as usize;
    let mut out = vec![0.0f32; 2 * length];
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    // events at a sample in the model's order: sorted by sample, then in list order (stable)
    let mut order: Vec<(i32, usize)> = Vec::new();
    for (i, nt) in notes.iter().enumerate() {
        order.push((nt.start, 2 * i));
        if nt.release >= 0 {
            order.push((nt.release, 2 * i + 1));
        }
    }
    order.sort_by_key(|e| e.0);
    let mut n0 = 0usize;
    let mut next = 0usize;
    while n0 < length {
        let mut ln = block.min(length - n0);
        for e in &order {
            if e.0 > n0 as i32 && e.0 < (n0 + ln) as i32 {
                ln = e.0 as usize - n0;
            }
        }
        if opt.tick > 0 {
            let tick = opt.tick as usize;
            let nt = (n0 / tick + 1) * tick;
            if nt < n0 + ln {
                ln = nt - n0;
            }
            if n0 % tick == 0 {
                engine.new_tick();
            }
        }
        while next < order.len() && order[next].0 < n0 as i32 {
            next += 1;
        }
        while next < order.len() && order[next].0 == n0 as i32 {
            let i = order[next].1 / 2;
            let nt = &notes[i];
            if order[next].1 % 2 == 0 {
                let s = engine.trigger(
                    nt.init_vol as f32,
                    (100.0 * nt.key as f64 - 6000.0 + nt.pitch_offset) as f32,
                    nt.final_vol as f32,
                    nt.final_pan as f32,
                );
                slot[i] = s as i32;
                serial[i] = engine.voices[s].serial;
            } else if slot[i] >= 0 {
                let s = slot[i] as usize;
                if engine.used[s] && engine.voices[s].serial == serial[i] {
                    engine.release(s);
                }
            }
            next += 1;
        }
        engine.render(&mut l, &mut r, ln);
        for j in 0..ln {
            out[2 * (n0 + j)] = l[j];
            out[2 * (n0 + j) + 1] = r[j];
        }
        n0 += ln;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(version: i32, params: &[i32]) -> Vec<u8> {
        let mut d = version.to_le_bytes().to_vec();
        for v in params {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d
    }

    #[test]
    fn state_versions() {
        let p = [0i32; PARAM_COUNT];
        assert!(parse_state(&state(1, &p)).is_some());
        assert!(parse_state(&state(2, &p)).is_some());
        assert!(parse_state(&state(-1, &p)).is_some());
        assert!(parse_state(&state(3, &p)).is_none());
        assert!(parse_state(&state(0x7fffffff, &p)).is_none());
        assert!(parse_state(&state(1, &p[..PARAM_COUNT - 1])).is_none());
    }

    #[test]
    fn parameter_normalisation_matches_the_cpp_knobs() {
        let mut raw = [0i32; PARAM_COUNT];
        raw[0] = 0;
        raw[1] = 65536;
        raw[2] = 32768;
        raw[21] = -3;
        let p = Params { raw };
        assert_eq!(p.p(0), 0.0);
        assert_eq!(p.p(1), 1.0);
        assert_eq!(p.p(2), 0.5);
        assert_eq!(p.p(21), 0.0);
    }

    #[test]
    fn every_knob_normalises_between_its_ends() {
        let mut raw = [0i32; PARAM_COUNT];
        for i in 0..PARAM_COUNT {
            let (lo, hi) = if i == 21 { (-3, 3) } else { (0, 65536) };
            raw[i] = hi;
            assert_eq!(Params { raw }.p(i), 1.0, "param {i} high");
            raw[i] = lo;
            assert_eq!(Params { raw }.p(i), 0.0, "param {i} low");
        }
    }

    #[test]
    fn snapshot_needs_the_whole_block() {
        let defaults = default_snapshot();
        let exact = vec![7u8; STATE_WITH_SNAPSHOT];
        assert_eq!(snapshot_of(&exact, &defaults)[0], 7);
        let short = vec![7u8; STATE_WITH_SNAPSHOT - 1];
        assert_eq!(snapshot_of(&short, &defaults), &defaults[..]);
    }

    fn render_state() -> Vec<u8> {
        state(1, &[
            30000, 20000, 15000, 25000, 35000, 40000, 12000, 22000, 32000, 42000, 10000, 26000, 36000, 46000, 18000,
            28000, 38000, 48000, 8000, 20000, 30000, 1,
        ])
    }

    fn note(release: i32) -> RefNote {
        RefNote { start: 0, key: 60, init_vol: 0.8, final_vol: 0.7, final_pan: 0.0, pitch_offset: 0.0, release }
    }

    #[test]
    fn unusable_state_and_non_positive_length_render_nothing() {
        let opt = RefOptions::default();
        assert!(render_reference(&state(3, &[0; PARAM_COUNT]), &[], 44100.0, 64, &opt).is_empty());
        assert!(render_reference(&render_state(), &[], 44100.0, 0, &opt).is_empty());
        assert!(render_reference(&render_state(), &[], 44100.0, -5, &opt).is_empty());
    }

    #[test]
    fn block_size_does_not_change_the_render() {
        let st = render_state();
        let base = RefOptions { block: 512, tick: 0, max_poly: 4, ..RefOptions::default() };
        let want = render_reference(&st, &[note(-1)], 44100.0, 1000, &base);
        for block in [1, 7, 64, 333] {
            let opt = RefOptions { block, ..base.clone() };
            assert_eq!(render_reference(&st, &[note(-1)], 44100.0, 1000, &opt), want, "block {block}");
        }
    }

    #[test]
    fn release_decays_the_tail() {
        let st = render_state();
        let opt = RefOptions { block: 64, tick: 0, ..RefOptions::default() };
        let held = render_reference(&st, &[note(-1)], 44100.0, 1000, &opt);
        let released = render_reference(&st, &[note(500)], 44100.0, 1000, &opt);
        let tail = |o: &[f32]| o[1400..].iter().map(|x| x.abs()).sum::<f32>();
        assert!(tail(&released) < tail(&held) * 0.75, "released {} vs held {}", tail(&released), tail(&held));
    }

    #[test]
    fn polyphony_limit_steals_voices_and_stays_finite() {        let st = render_state();
        let notes: Vec<RefNote> = (0..3)
            .map(|i| RefNote { start: i * 100, key: 60 + i as i32, release: -1, ..RefNote::default() })
            .collect();
        let limited = RefOptions { block: 64, max_poly: 1, tick: 0, ..RefOptions::default() };
        let unlimited = RefOptions { max_poly: 0, ..limited.clone() };
        let a = render_reference(&st, &notes, 44100.0, 1000, &limited);
        let b = render_reference(&st, &notes, 44100.0, 1000, &unlimited);
        assert!(a.iter().all(|x| x.is_finite()));
        assert!(a.iter().any(|x| *x != 0.0));
        assert_ne!(a, b, "the steal changed the render");
    }

    #[test]
    fn steal_takes_the_quietest_unfinished_voice() {
        let st = state(1, &[0; PARAM_COUNT]);
        let opt = RefOptions { block: 64, max_poly: 2, tick: 0, ..RefOptions::default() };
        let at = |start: i32, key: i32, vol: f64| RefNote { start, key, init_vol: vol, release: -1, ..RefNote::default() };
        let (loud, quiet, third) = (at(0, 60, 1.0), at(0, 64, 0.1), at(200, 67, 1.0));
        let with_quiet = render_reference(&st, &[loud.clone(), quiet, third.clone()], 44100.0, 1000, &opt);
        let without_quiet = render_reference(&st, &[loud, third], 44100.0, 1000, &opt);
        // after the third note steals, the quiet voice is gone: the tail matches the two-voice render
        assert_eq!(with_quiet[800..], without_quiet[800..]);
    }

    #[test]
    fn snapshot_comes_from_the_state_only_when_it_follows_the_parameters() {
        let defaults = default_snapshot();
        let short = vec![0u8; 4 + 4 * PARAM_COUNT];
        assert_eq!(snapshot_of(&short, &defaults), &defaults[..]);
        let mut long = vec![0u8; STATE_WITH_SNAPSHOT];
        for (i, b) in long.iter_mut().enumerate().skip(96).take(SNAPSHOT_SIZE) {
            *b = (i % 251) as u8;
        }
        assert_eq!(snapshot_of(&long, &defaults).len(), SNAPSHOT_SIZE);
        assert_eq!(snapshot_of(&long, &defaults)[0], (96 % 251) as u8);
    }
}
