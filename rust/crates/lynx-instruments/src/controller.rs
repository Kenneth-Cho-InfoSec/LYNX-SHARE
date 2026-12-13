//! Fruity Envelope / Keyboard Controller (core/FlSynths.h, the parser and
//! evaluator in core/FlSytrus.cpp, `ControllerInstrument` in Instruments.cpp).
//! FL's state and LYNX's own "LYEC" state both parse; outputs 0..7 are the
//! articulators, 8/9 the last key/velocity.

pub const MAP_KEYBOARD: usize = 0;
pub const MAP_VELOCITY: usize = 1;
pub const MAP_MOD_X: usize = 2;
pub const MAP_MOD_Y: usize = 3;
pub const MAP_RANDOM: usize = 4;
pub const ENVELOPE_CONTROLLER_MOD_X_PARAM: i32 = 88;
pub const ENVELOPE_CONTROLLER_MOD_Y_PARAM: i32 = 89;
const CURVE_POINTS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControllerCurve {
    pub count: i32,
    pub time: [f32; CURVE_POINTS],
    pub level: [f32; CURVE_POINTS],
    pub tension: [f32; CURVE_POINTS],
    pub sustain: i32,
}

impl Default for ControllerCurve {
    fn default() -> Self {
        Self { count: 0, time: [0.0; CURVE_POINTS], level: [0.0; CURVE_POINTS], tension: [0.0; CURVE_POINTS], sustain: -1 }
    }
}


pub fn curve_at(c: &ControllerCurve, x: f64, fallback: f32) -> f32 {
    if c.count <= 0 {
        return fallback;
    }
    let n = (c.count as usize).min(CURVE_POINTS);
    if x <= c.time[0] as f64 {
        return c.level[0];
    }
    for i in 1..n {
        if x < c.time[i] as f64 {
            let (t0, t1) = (c.time[i - 1] as f64, c.time[i] as f64);
            let mut f = if t1 > t0 { (x - t0) / (t1 - t0) } else { 1.0 };
            let k = c.tension[i - 1];
            if k != 0.0 {
                f = f.powf(2.0f64.powf(k as f64 * 3.0));
            }
            return (c.level[i - 1] as f64 + (c.level[i] as f64 - c.level[i - 1] as f64) * f) as f32;
        }
    }
    c.level[n - 1]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControllerArticulator {
    pub bipolar: bool,
    pub env_on: bool,
    pub tempo: bool,
    pub base: f32,
    pub env_level: f32,
    pub sustain: i32,
    pub low_key: i32,
    pub high_key: i32,
    pub count: i32,
    pub time: [f32; CURVE_POINTS],
    pub level: [f32; CURVE_POINTS],
    pub tension: [f32; CURVE_POINTS],
    pub adsr: [i32; 4],
    pub decay_point: i32,
    pub lfo_on: bool,
    pub lfo_tempo: bool,
    pub lfo_global: bool,
    pub lfo_level: f32,
    pub lfo_speed: i32,
    pub lfo_tension: i32,
    pub lfo_skew: i32,
    pub lfo_pulse_width: i32,
    pub lfo_phase: i32,
    pub lfo_amp: ControllerCurve,
    pub maps: [ControllerCurve; 5],
}

impl Default for ControllerArticulator {
    fn default() -> Self {
        Self {
            bipolar: false,
            env_on: false,
            tempo: false,
            base: 0.5,
            env_level: 1.0,
            sustain: -1,
            low_key: 0,
            high_key: 256,
            count: 0,
            time: [0.0; CURVE_POINTS],
            level: [0.0; CURVE_POINTS],
            tension: [0.0; CURVE_POINTS],
            adsr: [128, 128, 0, 128],
            decay_point: -1,
            lfo_on: false,
            lfo_tempo: false,
            lfo_global: false,
            lfo_level: 0.5,
            lfo_speed: 40000,
            lfo_tension: 0,
            lfo_skew: 0,
            lfo_pulse_width: 0,
            lfo_phase: 0,
            lfo_amp: ControllerCurve::default(),
            maps: [ControllerCurve::default(); 5],
        }
    }
}

impl ControllerArticulator {
    fn envelope_curve(&self) -> ControllerCurve {
        ControllerCurve { count: self.count, time: self.time, level: self.level, tension: self.tension, sustain: self.sustain }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvelopeControllerData {
    pub articulators: [ControllerArticulator; 8],
    pub mod_x: f32,
    pub mod_y: f32,
    pub continuous: bool,
}

impl Default for EnvelopeControllerData {
    fn default() -> Self {
        Self { articulators: [ControllerArticulator::default(); 8], mod_x: 0.5, mod_y: 0.5, continuous: false }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ControllerNote {
    pub key: f32,
    pub velocity: f32,
    pub mod_x: f32,
    pub mod_y: f32,
    pub random: f32,
}

impl Default for ControllerNote {
    fn default() -> Self {
        Self { key: 60.0, velocity: 100.0 / 128.0, mod_x: 0.5, mod_y: 0.5, random: 0.5 }
    }
}

fn sustained_curve_at(c: &ControllerCurve, since_on: f64, since_release: f64, fallback: f32) -> f32 {
    if c.count == 0 {
        return fallback;
    }
    if c.sustain >= 0 {
        let st = c.time[c.sustain as usize] as f64;
        return if since_release < 0.0 {
            curve_at(c, since_on.min(st), fallback)
        } else {
            curve_at(c, st + since_release, fallback)
        };
    }
    curve_at(c, since_on, fallback)
}

fn curve_finished(c: &ControllerCurve, since_on: f64, since_release: f64) -> bool {
    if c.count == 0 {
        return true;
    }
    let last = c.time[(c.count - 1) as usize] as f64;
    if c.sustain >= 0 {
        since_release >= 0.0 && since_release >= last - c.time[c.sustain as usize] as f64
    } else {
        since_on >= last
    }
}

pub fn controller_value_basic(a: &ControllerArticulator, since_on: f64, since_release: f64) -> f32 {
    if !a.env_on || a.count == 0 {
        return a.base;
    }
    let env = sustained_curve_at(&a.envelope_curve(), since_on, since_release, 0.0);
    let v = if a.bipolar { a.base + (env - 0.5) * a.env_level } else { a.base + env * a.env_level };
    v.clamp(0.0, 1.0)
}

pub fn controller_velocity_input(velocity: f32) -> f32 {
    let v = velocity.clamp(0.0, 1.0) as f64;
    let init_vol = (11.0f64.powf(1.28 * v) - 1.0) / 10.0;
    ((1.0 + 10.0 * init_vol).ln() / 21.551182f64.ln() * 127.0 / 128.0) as f32
}

pub fn controller_lfo_rate(a: &ControllerArticulator) -> f64 {
    (10001.0f64.powf(a.lfo_speed.clamp(0, 65536) as f64 / 65536.0) - 1.0) / 625.0
}

struct LfoShape {
    end: f64,
    mid: f64,
    fall: f64,
    t: f64,
}

fn lfo_shape(a: &ControllerArticulator) -> LfoShape {
    let pw = a.lfo_pulse_width.clamp(-128, 128) as f64 / 128.0;
    let skew = a.lfo_skew.clamp(-128, 128) as f64 / 256.0;
    const TINY: f64 = 1.0 / 4294967296.0;
    let end = if pw > 0.0 { 1.0 - pw } else { 1.0 };
    let mid = ((1.0 - pw) / 2.0 - skew * (1.0 - pw.abs())).clamp(TINY, (end - TINY).max(TINY));
    let fall = if pw < 0.0 { (mid + pw).max(TINY) } else { mid };
    let k = a.lfo_tension.clamp(-128, 128).abs() as f64 / 128.0;
    let x = (21.0f64.powf(k) - 1.0) * 0.05;
    let t = if a.lfo_tension < 0 { -1.0 } else { 1.0 } * (1.0e18f64.powf(x) - 1.0);
    LfoShape { end, mid, fall, t: if a.lfo_tension == 0 { 0.0 } else { t } }
}

pub fn controller_lfo_wave(a: &ControllerArticulator, phase: f64) -> f32 {
    let s = lfo_shape(a);
    let u = phase - phase.floor();
    if u > s.end {
        return 1.0;
    }
    let c = if u < s.fall {
        1.0 - 2.0 * u / s.fall.max(1e-12)
    } else if u < s.mid {
        return -1.0;
    } else {
        2.0 * (u - s.mid) / (s.end - s.mid).max(1e-12) - 1.0
    };
    if s.t == 0.0 {
        return c as f32;
    }
    let (m, t) = (c.abs(), s.t.abs());
    let y = if s.t > 0.0 { 1.0 - ((t + 1.0).powf(1.0 - m) - 1.0) / t } else { ((t + 1.0).powf(m) - 1.0) / t };
    y.copysign(c) as f32
}

pub fn controller_lfo_start_phase(a: &ControllerArticulator) -> f64 {
    let s = lfo_shape(a);
    s.mid + (s.end - s.mid) * 0.5 + a.lfo_phase as f64 / 4294967296.0
}

pub fn controller_map_value(a: &ControllerArticulator, map: usize, x: f32) -> f32 {
    if map >= 5 || a.maps[map].count == 0 {
        return if a.bipolar { 0.0 } else { 1.0 };
    }
    let y = curve_at(&a.maps[map], x.clamp(0.0, 1.0) as f64, 0.5);
    if a.bipolar { y - 0.5 } else { y }
}

fn combine(a: &ControllerArticulator, v: f32, part: f32) -> f32 {
    if a.bipolar { v + part } else { v * part }
}

pub fn controller_value(
    a: &ControllerArticulator,
    since_on: f64,
    since_release: f64,
    lfo_phase: f64,
    note: &ControllerNote,
    global_mod_x: f32,
    global_mod_y: f32,
) -> f32 {
    let mut v = a.base as f64;
    if a.env_on && a.count > 0 {
        let env = sustained_curve_at(&a.envelope_curve(), since_on, since_release, 0.0);
        v += (if a.bipolar { env - 0.5 } else { env }) as f64 * a.env_level as f64;
    }
    if a.lfo_on {
        let out = sustained_curve_at(&a.lfo_amp, since_on, since_release, 1.0) * controller_lfo_wave(a, lfo_phase);
        v = if a.bipolar { v + out as f64 * a.lfo_level as f64 } else { v * (out as f64 * a.lfo_level as f64 * 2.0 + 1.0) };
    }
    v = combine(a, v as f32, controller_map_value(a, MAP_KEYBOARD, note.key / 120.0)) as f64;
    v = combine(a, v as f32, controller_map_value(a, MAP_MOD_X, global_mod_x + note.mod_x - 0.5)) as f64;
    v = combine(a, v as f32, controller_map_value(a, MAP_MOD_Y, global_mod_y + note.mod_y - 0.5)) as f64;
    let factor = combine(
        a,
        controller_map_value(a, MAP_VELOCITY, controller_velocity_input(note.velocity)),
        controller_map_value(a, MAP_RANDOM, note.random),
    );
    v = combine(a, v as f32, factor) as f64;
    (v as f32).clamp(0.0, 1.0)
}

pub fn controller_resting_value(a: &ControllerArticulator, global_mod_x: f32, global_mod_y: f32) -> f32 {
    let v = combine(a, a.base, controller_map_value(a, MAP_MOD_X, global_mod_x));
    let v = combine(a, v, controller_map_value(a, MAP_MOD_Y, global_mod_y));
    v.clamp(0.0, 1.0)
}

pub fn controller_with_knobs(a: &ControllerArticulator) -> ControllerArticulator {
    let mut out = *a;
    if a.adsr == [128, 128, 0, 128] || a.count < 2 {
        return out;
    }
    let decay_point = a.decay_point.max(0);
    let sustain = if a.sustain >= 0 { a.sustain } else { a.count - 1 };
    let scale = |knob: i32| knob.clamp(0, 256) as f32 / 128.0;
    let mut t = 0.0f32;
    for i in 1..a.count as usize {
        let dt = a.time[i] - a.time[i - 1];
        t += dt * if (i as i32) <= decay_point { scale(a.adsr[0]) } else if (i as i32) <= sustain { scale(a.adsr[1]) } else { scale(a.adsr[3]) };
        out.time[i] = t;
    }
    if a.adsr[2] != 0 && a.sustain >= 0 {
        let shift = a.adsr[2].clamp(-256, 256) as f32 / 128.0;
        let decay_start = a.time[decay_point.min(sustain) as usize];
        let decay_len = a.time[sustain as usize] - decay_start;
        let release_len = a.time[(a.count - 1) as usize] - a.time[sustain as usize];
        for i in (decay_point.min(sustain) as usize + 1)..a.count as usize {
            let w = if (i as i32) <= sustain {
                if decay_len > 0.0 { (a.time[i] - decay_start) / decay_len } else { 1.0 }
            } else if release_len > 0.0 {
                (a.time[(a.count - 1) as usize] - a.time[i]) / release_len
            } else {
                0.0
            };
            out.level[i] = (a.level[i] + w * shift).clamp(0.0, 1.0);
        }
    }
    out
}

pub fn controller_voice_finished(a: &ControllerArticulator, since_on: f64, since_release: f64) -> bool {
    if since_release < 0.0 {
        return false;
    }
    let env_done = !a.env_on || curve_finished(&a.envelope_curve(), since_on, since_release);
    let lfo_done = !a.lfo_on || curve_finished(&a.lfo_amp, since_on, since_release);
    env_done && lfo_done
}

// --- byte reader / state formats ---

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    failed: bool,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, failed: false }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.failed || n > self.data.len().saturating_sub(self.pos) {
            self.failed = true;
            return None;
        }
        let p = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(p)
    }
    fn i32(&mut self) -> i32 {
        self.take(4).map_or(0, |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f32(&mut self) -> f32 {
        self.take(4).map_or(0.0, |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f64(&mut self) -> f64 {
        self.take(8).map_or(0.0, |b| f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    fn u8(&mut self) -> u8 {
        self.take(1).map_or(0, |b| b[0])
    }
    fn skip(&mut self, n: usize) {
        let _ = self.take(n);
    }
}

fn read_curve(r: &mut Reader, max_x: f32) -> Option<ControllerCurve> {
    let mut c = ControllerCurve::default();
    c.count = r.i32().clamp(0, CURVE_POINTS as i32);
    c.sustain = r.i32();
    for i in 0..c.count as usize {
        c.time[i] = r.f32().clamp(0.0, max_x);
        c.level[i] = r.f32().clamp(0.0, 1.0);
        c.tension[i] = r.f32().clamp(-1.0, 1.0);
        if i > 0 {
            c.time[i] = c.time[i].max(c.time[i - 1]);
        }
    }
    if c.sustain >= c.count {
        c.sustain = -1;
    }
    if r.failed { None } else { Some(c) }
}

const LYEC_MAGIC: i32 = 0x4345_594C;

fn parse_lynx_envelope(state: &[u8]) -> Option<EnvelopeControllerData> {
    let mut r = Reader::new(state);
    if r.i32() != LYEC_MAGIC {
        return None;
    }
    let version = r.i32();
    if !(1..=2).contains(&version) {
        return None;
    }
    let mut out = EnvelopeControllerData::default();
    if version >= 2 {
        out.mod_x = r.f32().clamp(0.0, 1.0);
        out.mod_y = r.f32().clamp(0.0, 1.0);
        out.continuous = r.i32() & 1 != 0;
    }
    for a in &mut out.articulators {
        let flags = r.i32();
        a.bipolar = flags & 1 != 0;
        a.env_on = flags & 2 != 0;
        a.tempo = flags & 4 != 0;
        a.lfo_on = flags & 8 != 0;
        a.lfo_tempo = flags & 16 != 0;
        a.lfo_global = flags & 32 != 0;
        a.base = r.f32().clamp(0.0, 1.0);
        a.env_level = r.f32().clamp(-1.0, 1.0);
        a.sustain = r.i32();
        a.low_key = r.i32();
        a.high_key = r.i32();
        a.count = r.i32().clamp(0, CURVE_POINTS as i32);
        for i in 0..a.count as usize {
            a.time[i] = r.f32().max(0.0);
            a.level[i] = r.f32().clamp(0.0, 1.0);
            a.tension[i] = r.f32().clamp(-1.0, 1.0);
            if i > 0 {
                a.time[i] = a.time[i].max(a.time[i - 1]);
            }
        }
        if a.sustain >= a.count {
            a.sustain = -1;
        }
        if version >= 2 {
            for (k, knob) in a.adsr.iter_mut().enumerate() {
                *knob = if k == 2 { r.i32().clamp(-128, 128) } else { r.i32().clamp(0, 256) };
            }
            a.decay_point = r.i32();
            a.lfo_level = r.f32().clamp(-1.0, 1.0);
            a.lfo_speed = r.i32().clamp(0, 65536);
            a.lfo_tension = r.i32().clamp(-128, 128);
            a.lfo_skew = r.i32().clamp(-128, 128);
            a.lfo_pulse_width = r.i32().clamp(-128, 128);
            a.lfo_phase = r.i32();
            a.lfo_amp = read_curve(&mut r, 100000.0)?;
            for m in &mut a.maps {
                *m = read_curve(&mut r, 1.0)?;
            }
            if a.decay_point >= a.count {
                a.decay_point = -1;
            }
        }
        if r.failed {
            return None;
        }
    }
    Some(out)
}

struct FlEnvelope {
    points: Vec<(f64, f64)>,
    tensions: Vec<f32>,
    curves: Vec<i32>,
    flags: i32,
    on: bool,
    sustain: i32,
    decay: i32,
}

fn read_fl_envelope(r: &mut Reader) -> Option<FlEnvelope> {
    let kind = r.i32();
    let version = r.i32();
    let n = r.i32();
    if r.failed || !(0..=5000).contains(&n) || !(0..=3).contains(&version) {
        return None;
    }
    let mut e = FlEnvelope { points: Vec::new(), tensions: Vec::new(), curves: Vec::new(), flags: 0, on: false, sustain: -1, decay: -1 };
    for _ in 0..n {
        let (x, y, tension, curve);
        if version < 2 {
            x = if kind == 6 { r.f64() } else { r.f32() as f64 };
            y = r.f32() as f64;
            tension = 0.0;
            curve = 0;
            r.skip(if version < 1 { 4 } else { 8 });
        } else {
            x = r.f64();
            y = r.f64();
            tension = r.f32();
            curve = r.u8() as i32;
            r.skip(3);
        }
        e.tensions.push(if tension.is_finite() { tension.clamp(-1.0, 1.0) } else { 0.0 });
        e.curves.push(curve);
        if r.failed {
            return None;
        }
        e.points.push((
            if x.is_finite() { x.clamp(0.0, 1000.0) } else { 0.0 },
            if y.is_finite() { y.clamp(0.0, 1.0) } else { 0.0 },
        ));
    }
    e.flags = r.i32();
    e.on = r.i32() != 0;
    e.decay = r.i32();
    r.skip(4);
    e.sustain = r.i32();
    if r.failed { None } else { Some(e) }
}

fn curve_from_fl(e: &FlEnvelope, mut decay_out: Option<&mut i32>) -> ControllerCurve {
    let mut c = ControllerCurve::default();
    if let Some(d) = decay_out.as_deref_mut() {
        *d = -1;
    }
    let mut t = 0.0f64;
    for (i, &(dx, y)) in e.points.iter().enumerate() {
        if c.count as usize >= CURVE_POINTS {
            break;
        }
        t += dx;
        if i > 0 {
            let curve = e.curves.get(i).copied().unwrap_or(0);
            if curve == 2 && dx > 0.0 && (c.count as usize + 1) < CURVE_POINTS {
                c.time[c.count as usize] = t as f32;
                c.level[c.count as usize] = c.level[c.count as usize - 1];
                c.count += 1;
            } else if curve <= 1 {
                if let Some(&ten) = e.tensions.get(i) {
                    c.tension[(c.count as usize) - 1] = (-ten).clamp(-1.0, 1.0);
                }
            }
        }
        if i as i32 == e.sustain {
            c.sustain = c.count;
        }
        if let Some(d) = decay_out.as_deref_mut() {
            if i as i32 == e.decay {
                *d = c.count;
            }
        }
        if c.count as usize >= CURVE_POINTS {
            break;
        }
        c.time[c.count as usize] = t as f32;
        c.level[c.count as usize] = y as f32;
        c.count += 1;
    }
    c
}

fn map_from_fl(e: &FlEnvelope, bipolar: bool) -> ControllerCurve {
    let c = curve_from_fl(e, None);
    let neutral = if bipolar { 0.5 } else { 1.0 };
    let flat = (0..c.count as usize).all(|i| (c.level[i] - neutral).abs() < 1e-6);
    if flat { ControllerCurve::default() } else { c }
}

fn parse_fl_envelope(state: &[u8]) -> Option<EnvelopeControllerData> {
    let mut r = Reader::new(state);
    let mut version = r.i32() as u32;
    if version > 0xffff {
        version >>= 16;
    }
    if r.failed || !(1..=16).contains(&version) {
        return None;
    }
    let articulators = if version >= 6 { 8 } else { 4 };
    let maps = if version >= 6 { 5 } else { 2 };
    let params: Vec<i32> = (0..(articulators * 11 + 2)).map(|_| r.i32()).collect();
    r.skip(16); // shown articulator, shown part, global flags, ModeSelect combo
    let mut out = EnvelopeControllerData::default();
    out.mod_x = (params[params.len() - 2] as f32 / 65536.0).clamp(0.0, 1.0);
    out.mod_y = (params[params.len() - 1] as f32 / 65536.0).clamp(0.0, 1.0);
    let flags_at = r.pos - 8; // global flags is the 3rd of the 4 skipped ints
    let global_flags = i32::from_le_bytes([state[flags_at], state[flags_at + 1], state[flags_at + 2], state[flags_at + 3]]);
    out.continuous = global_flags & 4 != 0;
    for a in out.articulators.iter_mut().take(articulators as usize) {
        if r.failed {
            return None;
        }
        let flags = if version >= 2 { r.i32() } else { 0 };
        a.bipolar = flags & 1 != 0;
        r.skip(4);
        a.base = r.f32().clamp(0.0, 1.0);
        a.env_level = r.f32().clamp(-1.0, 1.0);
        a.lfo_level = r.f32().clamp(-1.0, 1.0);
        let env = read_fl_envelope(&mut r)?;
        for knob in &mut a.adsr {
            *knob = r.i32().clamp(0, 256);
        }
        let lfo_version_at = r.pos + 4;
        let lfo = read_fl_envelope(&mut r)?;
        let lfo_version = if lfo_version_at + 4 <= state.len() {
            i32::from_le_bytes([state[lfo_version_at], state[lfo_version_at + 1], state[lfo_version_at + 2], state[lfo_version_at + 3]])
        } else {
            0
        };
        a.lfo_speed = r.i32().clamp(0, 65536);
        a.lfo_tension = r.i32().clamp(-128, 128);
        a.lfo_skew = r.i32().clamp(-128, 128);
        a.lfo_pulse_width = r.i32().clamp(-128, 128);
        if lfo_version >= 3 {
            a.lfo_phase = r.i32();
        }
        for m in 0..maps {
            let map = read_fl_envelope(&mut r)?;
            a.maps[m] = map_from_fl(&map, a.bipolar);
        }
        a.low_key = r.i32();
        a.high_key = r.i32();
        a.env_on = env.on && !env.points.is_empty();
        a.tempo = env.flags & 1 != 0;
        let curve = curve_from_fl(&env, Some(&mut a.decay_point));
        a.count = curve.count;
        a.time = curve.time;
        a.level = curve.level;
        a.tension = curve.tension;
        a.sustain = curve.sustain;
        a.lfo_on = lfo.on;
        a.lfo_tempo = lfo.flags & 1 != 0;
        a.lfo_global = lfo.flags & 2 != 0;
        a.lfo_amp = curve_from_fl(&lfo, None);
        if a.lfo_amp.count == 1 && a.lfo_amp.level[0] >= 1.0 {
            a.lfo_amp = ControllerCurve::default();
        }
    }
    if r.failed { None } else { Some(out) }
}

pub fn parse_envelope_controller(state: &[u8]) -> Option<EnvelopeControllerData> {
    parse_lynx_envelope(state).or_else(|| parse_fl_envelope(state))
}

fn write_curve(out: &mut Vec<u8>, c: &ControllerCurve) {
    let count = c.count.clamp(0, CURVE_POINTS as i32);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&c.sustain.to_le_bytes());
    for i in 0..count as usize {
        out.extend_from_slice(&c.time[i].to_le_bytes());
        out.extend_from_slice(&c.level[i].to_le_bytes());
        out.extend_from_slice(&c.tension[i].to_le_bytes());
    }
}

pub fn write_envelope_controller(data: &EnvelopeControllerData) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&LYEC_MAGIC.to_le_bytes());
    out.extend_from_slice(&2i32.to_le_bytes());
    out.extend_from_slice(&data.mod_x.to_le_bytes());
    out.extend_from_slice(&data.mod_y.to_le_bytes());
    out.extend_from_slice(&(i32::from(data.continuous)).to_le_bytes());
    for a in &data.articulators {
        let flags = (i32::from(a.bipolar))
            | (i32::from(a.env_on) << 1)
            | (i32::from(a.tempo) << 2)
            | (i32::from(a.lfo_on) << 3)
            | (i32::from(a.lfo_tempo) << 4)
            | (i32::from(a.lfo_global) << 5);
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&a.base.to_le_bytes());
        out.extend_from_slice(&a.env_level.to_le_bytes());
        out.extend_from_slice(&a.sustain.to_le_bytes());
        out.extend_from_slice(&a.low_key.to_le_bytes());
        out.extend_from_slice(&a.high_key.to_le_bytes());
        let count = a.count.clamp(0, CURVE_POINTS as i32);
        out.extend_from_slice(&count.to_le_bytes());
        for i in 0..count as usize {
            out.extend_from_slice(&a.time[i].to_le_bytes());
            out.extend_from_slice(&a.level[i].to_le_bytes());
            out.extend_from_slice(&a.tension[i].to_le_bytes());
        }
        for k in a.adsr {
            out.extend_from_slice(&k.to_le_bytes());
        }
        out.extend_from_slice(&a.decay_point.to_le_bytes());
        out.extend_from_slice(&a.lfo_level.to_le_bytes());
        out.extend_from_slice(&a.lfo_speed.to_le_bytes());
        out.extend_from_slice(&a.lfo_tension.to_le_bytes());
        out.extend_from_slice(&a.lfo_skew.to_le_bytes());
        out.extend_from_slice(&a.lfo_pulse_width.to_le_bytes());
        out.extend_from_slice(&a.lfo_phase.to_le_bytes());
        write_curve(&mut out, &a.lfo_amp);
        for m in &a.maps {
            write_curve(&mut out, m);
        }
    }
    out
}

pub fn default_envelope_controller() -> EnvelopeControllerData {
    let mut out = EnvelopeControllerData::default();
    for a in &mut out.articulators {
        a.env_on = true;
        a.base = 0.0;
        a.env_level = 1.0;
        a.count = 4;
        a.time[..4].copy_from_slice(&[0.0, 0.02, 0.3, 0.8]);
        a.level[..4].copy_from_slice(&[0.0, 1.0, 0.6, 0.0]);
        a.sustain = 2;
        a.decay_point = 1;
    }
    out
}

// --- Keyboard Controller ---

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyboardControllerData {
    pub keys: [f32; 132],
    pub note_off_value: f32,
    pub auto_release: bool,
}

pub fn parse_keyboard_controller(d: &[u8]) -> Option<KeyboardControllerData> {
    if d.len() < 553 {
        return None;
    }
    let version = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
    if !(2..=3).contains(&version) {
        return None;
    }
    let mut out = KeyboardControllerData { keys: [0.0; 132], note_off_value: 0.0, auto_release: d[552] != 0 };
    for (k, v) in out.keys.iter_mut().enumerate() {
        let raw = f32::from_le_bytes([d[12 + k * 4], d[13 + k * 4], d[14 + k * 4], d[15 + k * 4]]);
        *v = if raw.is_finite() { raw.clamp(0.0, 1.0) } else { 0.0 };
    }
    let raw = f32::from_le_bytes([d[548], d[549], d[550], d[551]]);
    out.note_off_value = if raw.is_finite() { raw.clamp(0.0, 1.0) } else { 0.0 };
    Some(out)
}

pub fn default_keyboard_controller() -> Vec<u8> {
    let mut s = vec![0u8; 553];
    s[0..4].copy_from_slice(&3u32.to_le_bytes());
    for k in 0..132 {
        let v = ((k as f32 / 127.0).min(1.0)).to_le_bytes();
        s[12 + k * 4..16 + k * 4].copy_from_slice(&v);
    }
    s[552] = 1;
    s
}

// --- The instrument ---

use crate::instrument::{Instrument, NoteIdentity};
use lynx_core::song::ChannelDef;

struct Voice {
    active: bool,
    key: i32,
    since_on: f64,
    since_release: f64,
    note: ControllerNote,
    lfo_phase: f64,
    used: bool,
}

impl Default for Voice {
    fn default() -> Self {
        Self { active: false, key: 0, since_on: 0.0, since_release: -1.0, note: ControllerNote::default(), lfo_phase: 0.0, used: false }
    }
}

/// `ControllerInstrument`: no sound; outputs 0..7 drive links, 8/9 last key/velocity.
pub struct ControllerInstrument {
    sample_rate: f64,
    song_ticks: f64,
    articulators: EnvelopeControllerData,
    lfo_rate: [f64; 8],
    beat: f64,
    keyboard: Option<KeyboardControllerData>,
    voices: [Voice; 8],
    values: [f32; 8],
    held_key: i32,
    last_key: f32,
    last_velocity: f32,
    next_mod_x: f32,
    next_mod_y: f32,
    auto_mod_x: f32,
    auto_mod_y: f32,
    seen_mod_x: f32,
    seen_mod_y: f32,
    random_state: u32,
    sends_on_notes: bool,
    identity: NoteIdentity,
}

impl Default for ControllerInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl ControllerInstrument {
    pub fn new() -> Self {
        Self {
            sample_rate: 44100.0,
            song_ticks: 0.0,
            articulators: EnvelopeControllerData::default(),
            lfo_rate: [0.0; 8],
            beat: 0.5,
            keyboard: None,
            voices: std::array::from_fn(|_| Voice::default()),
            values: [0.5; 8],
            held_key: -1,
            last_key: -1.0,
            last_velocity: -1.0,
            next_mod_x: 0.5,
            next_mod_y: 0.5,
            auto_mod_x: f32::NAN,
            auto_mod_y: f32::NAN,
            seen_mod_x: -1.0,
            seen_mod_y: -1.0,
            random_state: 0x2545_F491,
            sends_on_notes: false,
            identity: NoteIdentity::default(),
        }
    }

    fn global_phase(&self, k: usize) -> f64 {
        let a = &self.articulators.articulators[k];
        let seconds = self.song_ticks / 960.0 * self.beat;
        controller_lfo_start_phase(a) + self.lfo_rate[k] * seconds
    }

    pub fn is_keyboard(&self) -> bool {
        self.keyboard.is_some()
    }
}

impl Instrument for ControllerInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
    }

    fn configure(&mut self, channel: &ChannelDef, bpm: f64) {
        self.keyboard = parse_keyboard_controller(&channel.controller_state);
        let mut data = EnvelopeControllerData::default();
        if self.keyboard.is_none() {
            if let Some(parsed) = parse_envelope_controller(&channel.controller_state) {
                data = parsed;
                let beat = 60.0 / bpm.max(1.0);
                self.beat = beat;
                for (k, a) in data.articulators.iter_mut().enumerate() {
                    *a = controller_with_knobs(a);
                    if a.tempo {
                        for t in a.time.iter_mut().take(a.count.max(0) as usize) {
                            *t *= beat as f32;
                        }
                        a.tempo = false;
                    }
                    self.lfo_rate[k] = controller_lfo_rate(a) / if a.lfo_tempo { beat } else { 1.0 };
                    if a.lfo_tempo {
                        for t in a.lfo_amp.time.iter_mut().take(a.lfo_amp.count.max(0) as usize) {
                            *t *= beat as f32;
                        }
                    }
                }
            }
        }
        self.sends_on_notes = channel.engine_rev >= 6 && self.keyboard.is_none() && !data.continuous;
        self.articulators = data;
        for (k, v) in self.values.iter_mut().enumerate() {
            if !self.voices[k].active && (!self.voices[k].used || self.articulators.continuous) {
                *v = if self.articulators.continuous {
                    controller_resting_value(&self.articulators.articulators[k], self.articulators.mod_x, self.articulators.mod_y)
                } else {
                    self.articulators.articulators[k].base
                };
            }
        }
    }

    fn set_next_note_modulation(&mut self, mod_x: f32, mod_y: f32) {
        self.next_mod_x = mod_x;
        self.next_mod_y = mod_y;
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        if index == ENVELOPE_CONTROLLER_MOD_X_PARAM {
            self.auto_mod_x = value.clamp(0.0, 1.0);
        } else if index == ENVELOPE_CONTROLLER_MOD_Y_PARAM {
            self.auto_mod_y = value.clamp(0.0, 1.0);
        }
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_ticks = ticks;
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        self.last_key = key as f32;
        self.last_velocity = velocity;
        if let Some(keys) = &self.keyboard {
            self.held_key = key;
            if (0..keys.keys.len() as i32).contains(&key) {
                self.values[0] = keys.keys[key as usize];
            }
            return;
        }
        let mut note = ControllerNote { key: key as f32, velocity, mod_x: self.next_mod_x, mod_y: self.next_mod_y, random: 0.5 };
        self.random_state = self.random_state.wrapping_mul(1664525).wrapping_add(1013904223);
        note.random = ((self.random_state >> 8) as f32) * (1.0 / 16777216.0);
        self.next_mod_x = 0.5;
        self.next_mod_y = 0.5;
        for k in 0..8 {
            let a = &self.articulators.articulators[k];
            if key >= a.low_key && key <= a.high_key {
                let lfo_phase = if a.lfo_global { self.global_phase(k) } else { controller_lfo_start_phase(a) };
                self.voices[k] = Voice { active: true, key, since_on: 0.0, since_release: -1.0, note, lfo_phase, used: true };
            }
        }
    }

    fn note_off(&mut self, key: i32) {
        if let Some(keys) = &self.keyboard {
            if key == self.held_key && keys.auto_release {
                self.values[0] = keys.note_off_value;
            }
            return;
        }
        for v in &mut self.voices {
            if v.active && v.key == key && v.since_release < 0.0 {
                v.since_release = 0.0;
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active && v.since_release < 0.0 {
                v.since_release = 0.0;
            }
        }
    }

    fn render(&mut self, _left: &mut [f32], _right: &mut [f32], n: usize, _gl: f32, _gr: f32) {
        if self.keyboard.is_some() {
            return;
        }
        if self.articulators.mod_x != self.seen_mod_x {
            self.seen_mod_x = self.articulators.mod_x;
            self.auto_mod_x = f32::NAN;
        }
        if self.articulators.mod_y != self.seen_mod_y {
            self.seen_mod_y = self.articulators.mod_y;
            self.auto_mod_y = f32::NAN;
        }
        let mod_x = if self.auto_mod_x.is_nan() { self.articulators.mod_x } else { self.auto_mod_x };
        let mod_y = if self.auto_mod_y.is_nan() { self.articulators.mod_y } else { self.auto_mod_y };
        let seconds = n as f64 / self.sample_rate;
        for k in 0..8 {
            let a = self.articulators.articulators[k];
            let global_phase = if a.lfo_global { Some(self.global_phase(k)) } else { None };
            let v = &mut self.voices[k];
            if !v.active {
                if self.articulators.continuous {
                    self.values[k] = controller_resting_value(&a, mod_x, mod_y);
                }
                continue;
            }
            v.since_on += seconds;
            if v.since_release >= 0.0 {
                v.since_release += seconds;
            }
            v.lfo_phase = global_phase.unwrap_or(v.lfo_phase + self.lfo_rate[k] * seconds);
            if v.lfo_phase > 1e6 {
                v.lfo_phase -= v.lfo_phase.floor();
            }
            self.values[k] = controller_value(&a, v.since_on, v.since_release, v.lfo_phase, &v.note, mod_x, mod_y);
            if controller_voice_finished(&a, v.since_on, v.since_release) {
                v.active = false;
            }
        }
    }

    fn control_output(&self, output: i32) -> f32 {
        if output == 8 {
            self.last_key
        } else if output == 9 {
            self.last_velocity
        } else if (0..8).contains(&output) {
            self.values[output as usize]
        } else {
            0.0
        }
    }

    fn control_sent(&self, output: i32) -> bool {
        // shortcut: the C++ voice-used check is per output; kept here
        !self.sends_on_notes || !(0..8).contains(&output) || self.voices[output as usize].used
    }

    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }
    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
}
