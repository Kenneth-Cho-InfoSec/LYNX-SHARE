//! FL Studio's Morphine. Port of `src/core/Morphine.{h,cpp}` (REA_rodada39 §2).
//!
//! The plugin's raw saved state ("SSLF" + the Mor0 chunk tree) is parsed into a `Patch`; `Synth` plays it with
//! 32 voices, four generators, a 128-partial coupled-form bank, the noise sample player and the overdrive →
//! chorus → delay → reverb → EQ effects. Every arithmetic step keeps the C++ double/float split (the `F()`
//! helper rounds to float32 and keeps it as a double, as the round-39 Python model does).

mod engine;
mod fx;
mod noise;

use engine::Patch;
pub use engine::{ModProc, Synth, Voice};
pub use noise::NoiseSample;


use crate::host_slide::{fmax64, fmin64};

pub const PARTIALS: usize = 128;
pub const VOICE_COUNT: usize = 32;

pub const TWO_PI: f64 = 6.283185307179586;
pub const TINY_D: f64 = 9.999999717180685e-10;

/// round to float32, keep as a double (the Python model's float32 emulation)
#[inline]
pub fn f(x: f64) -> f64 {
    x as f32 as f64
}
#[inline]
pub fn flush(x: f64) -> f64 {
    if -TINY_D < x && x < TINY_D { 0.0 } else { x }
}
#[inline]
pub fn clamp_d(x: f64, lo: f64, hi: f64) -> f64 {
    fmin64(fmax64(x, lo), hi)
}
#[inline]
pub fn cl01(x: f64) -> f64 {
    fmin64(fmax64(x, 0.0), 1.0)
}
/// Python int() of a float (truncation, saturated)
#[inline]
pub fn py_int(x: f64) -> i32 {
    if x.is_nan() {
        return 0;
    }
    clamp_d(x, -2147483648.0, 2147483647.0) as i32
}
/// Python's % (sign of the divisor)
#[inline]
pub fn py_mod(a: i64, b: i64) -> i64 {
    if b == 0 {
        return 0;
    }
    let mut r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        r += b;
    }
    r
}

// ------------------------------------------------------------------------------------------------------- state
#[derive(Clone)]
pub struct Frame {
    pub dur: i32,
    pub gain: f64,
    pub amp: [f32; PARTIALS],
    pub pan: [f32; PARTIALS],
    pub det: [f32; PARTIALS],
}
impl Default for ZoneOpts {
    fn default() -> Self {
        Self { o40: 0, o44: 0, loop_mode: 0, rel_loop: false, tsync: false, rate: 0.0, keytrk: 0.0, veltrk: 0.0, arr60: [0.0; PARTIALS], arr68: [0.0; PARTIALS] }
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self { dur: 1, gain: 0.0, amp: [0.0; PARTIALS], pan: [0.0; PARTIALS], det: [0.0; PARTIALS] }
    }
}
#[derive(Clone)]
pub struct ZoneOpts {
    pub o40: i32,
    pub o44: i32,
    pub loop_mode: i32,
    pub rel_loop: bool,
    pub tsync: bool,
    pub rate: f64,
    pub keytrk: f64,
    pub veltrk: f64,
    pub arr60: [f32; PARTIALS],
    pub arr68: [f32; PARTIALS],
}
#[derive(Clone, Default)]
pub struct Zone {
    pub key: i32,
    pub level: f64,
    pub frames: Vec<Frame>,
    pub opt: ZoneOpts,
}
#[derive(Clone, Default)]
pub struct Gen {
    pub zones: Vec<Zone>,
    pub pwm_rate: f64,
    pub pwm_mode: f64,
    pub pwm_phase: f64,
    pub detune_range: f64,
    pub pan_range: f64,
    pub pwm_free: bool,
}
#[derive(Clone, Default)]
pub struct MorphLine {
    pub pts: Vec<[f64; 3]>,
    pub o40: i32,
    pub o44: i32,
    pub loop_mode: i32,
    pub o80: i32,
    pub tsync: bool,
    pub mix: [f64; 4],
    pub pan: [f64; 4],
    pub rate: f64,
    pub keytrk: f64,
    pub veltrk: f64,
    pub mute: [bool; 4],
}
#[derive(Clone, Default)]
pub struct Env {
    pub pts: Vec<[f64; 2]>,
    pub o40: i32,
    pub o44: i32,
    pub loop_mode: i32,
    pub rel_loop: bool,
    pub tsync: bool,
    pub o49: bool,
    pub velocity: f64,
    pub rate: f64,
    pub veltrk: f64,
    pub keytrk: f64,
}
#[derive(Clone, Copy, Default)]
pub struct Slot {
    pub src: i32,
    pub dst: i32,
    pub amt: f64,
}

pub struct Reader<'a> {
    pub d: &'a [u8],
    pub n: usize,
}

impl<'a> Reader<'a> {
    pub fn need(&self, o: usize, k: usize) -> Result<(), ()> {
        if o > self.n || k > self.n - o { Err(()) } else { Ok(()) }
    }
    pub fn i32(&self, o: usize) -> Result<i32, ()> {
        self.need(o, 4)?;
        Ok(i32::from_le_bytes([self.d[o], self.d[o + 1], self.d[o + 2], self.d[o + 3]]))
    }
    pub fn f32(&self, o: usize) -> Result<f64, ()> {
        self.need(o, 4)?;
        Ok(f32::from_le_bytes([self.d[o], self.d[o + 1], self.d[o + 2], self.d[o + 3]]) as f64)
    }
    /// chunk tags are stored reversed ("0roM" for Mor0)
    pub fn tag(&self, o: usize, t: &[u8; 4]) -> Result<(), ()> {
        self.need(o, 4)?;
        for i in 0..4 {
            if self.d[o + i] != t[3 - i] {
                return Err(());
            }
        }
        Ok(())
    }
    /// `size` bytes from `o`, zero-padded to `pad`
    pub fn block(&self, o: usize, size: i32, pad: usize) -> Result<Vec<u8>, ()> {
        if size < 0 {
            return Err(());
        }
        let size = size as usize;
        self.need(o, size)?;
        let mut b = vec![0u8; size.max(pad)];
        b[..size].copy_from_slice(&self.d[o..o + size]);
        Ok(b)
    }
}

pub fn at(o: usize, sz: i32) -> Result<usize, ()> {
    if sz < 0 { Err(()) } else { Ok(o + sz as usize) }
}
pub fn wi(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
pub fn wf(b: &[u8], o: usize) -> f64 {
    f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as f64
}

fn mbp(r: &Reader, mut o: usize, n: i32, fr: &mut Frame) -> Result<(), ()> {
    r.tag(o, b"MBP0")?;
    let e = at(o, n)?;
    o += 4;
    for ai in 0..3 {
        let mut k = 0usize;
        while k < PARTIALS {
            if o >= e {
                return Ok(());
            }
            r.need(o, 1)?;
            let m = r.d[o];
            o += 1;
            for b in 0..8 {
                if (m >> b) & 1 != 0 {
                    let v = r.f32(o)? as f32;
                    if k < PARTIALS {
                        match ai {
                            0 => fr.amp[k] = v,
                            1 => fr.pan[k] = v,
                            _ => fr.det[k] = v,
                        }
                    }
                    o += 4;
                }
                k += 1;
            }
        }
    }
    Ok(())
}

fn msp(r: &Reader, mut o: usize, n: i32, z: &mut Zone) -> Result<(), ()> {
    r.tag(o, b"MSP0")?;
    let e = at(o, n)?;
    let cnt = r.i32(o + 4)?;
    o += 8;
    for _ in 0..cnt {
        let mut fr = Frame::default();
        fr.dur = r.i32(o)?.max(1);
        fr.gain = cl01(r.f32(o + 4)?);
        let sz = r.i32(o + 8)?;
        mbp(r, o + 12, sz, &mut fr)?;
        o = at(o + 12, sz)?;
        z.frames.push(fr);
    }
    let sz = r.i32(o)?;
    let opt = r.block(o, sz, 0x424)?;
    o = at(o, sz)?;
    if o != e {
        return Err(());
    }
    let so = &mut z.opt;
    so.o40 = wi(&opt, 4);
    so.o44 = wi(&opt, 8);
    so.rel_loop = wi(&opt, 12) != 0;
    so.loop_mode = wi(&opt, 16);
    so.rate = wf(&opt, 20);
    so.keytrk = wf(&opt, 24);
    so.veltrk = wf(&opt, 28);
    so.tsync = wi(&opt, 32) != 0;
    for k in 0..PARTIALS {
        so.arr60[k] = wf(&opt, 36 + 4 * k) as f32;
        so.arr68[k] = wf(&opt, 548 + 4 * k) as f32;
    }
    Ok(())
}

fn mzh(r: &Reader, mut o: usize, n: i32, g: &mut Gen) -> Result<(), ()> {
    r.tag(o, b"MZH0")?;
    let e = at(o, n)?;
    let cnt = r.i32(o + 4)?;
    o += 8;
    for _ in 0..cnt {
        let mut z = Zone::default();
        z.key = r.i32(o)?.max(1);
        z.level = cl01(r.f32(o + 4)?);
        let sz = r.i32(o + 8)?;
        msp(r, o + 12, sz, &mut z)?;
        o = at(o + 12, sz)?;
        g.zones.push(z);
    }
    if o != e {
        return Err(());
    }
    Ok(())
}

fn mvc(r: &Reader, mut o: usize, n: i32, g: &mut Gen) -> Result<(), ()> {
    r.tag(o, b"MVC0")?;
    let e = at(o, n)?;
    let sz = r.i32(o + 4)?;
    mzh(r, o + 8, sz, g)?;
    o = at(o + 8, sz)?;
    let osz = r.i32(o)?;
    let opt = r.block(o, osz, 28)?;
    g.pwm_rate = wf(&opt, 4);
    g.pwm_mode = wi(&opt, 8) as f64 * 0.5;
    g.pwm_phase = wf(&opt, 12);
    g.pwm_free = wi(&opt, 16) != 0;
    g.detune_range = wf(&opt, 20);
    g.pan_range = wf(&opt, 24);
    o = at(o, osz)?;
    if o != e {
        return Err(());
    }
    Ok(())
}

fn mml(r: &Reader, mut o: usize, n: i32, ml: &mut MorphLine) -> Result<(), ()> {
    r.tag(o, b"MML0")?;
    let e = at(o, n)?;
    let cnt = r.i32(o + 4)?;
    let step = r.i32(o + 8)?;
    o += 12;
    for _ in 0..cnt {
        ml.pts.push([cl01(r.f32(o)?), cl01(r.f32(o + 4)?), r.i32(o + 8)?.max(1) as f64]);
        o = at(o, step)?;
    }
    let osz = r.i32(o)?;
    let raw = r.block(o, osz, 0x54)?;
    o = at(o, osz)?;
    if o != e {
        return Err(());
    }
    ml.o40 = wi(&raw, 4);
    ml.o44 = wi(&raw, 8);
    ml.loop_mode = wi(&raw, 12);
    ml.tsync = wi(&raw, 16) != 0;
    for k in 0..4 {
        ml.mix[k] = wf(&raw, 20 + 4 * k);
        ml.pan[k] = wf(&raw, 36 + 4 * k);
        ml.mute[k] = wi(&raw, 52 + 4 * k) != 0;
    }
    ml.rate = wf(&raw, 68);
    ml.keytrk = wf(&raw, 72);
    ml.veltrk = wf(&raw, 76);
    ml.o80 = wi(&raw, 80);
    Ok(())
}

fn meg(r: &Reader, mut o: usize, n: i32, ev: &mut Env) -> Result<(), ()> {
    r.tag(o, b"MEG0")?;
    let e = at(o, n)?;
    let cnt = r.i32(o + 4)?;
    let step = r.i32(o + 8)?;
    o += 12;
    for _ in 0..cnt {
        ev.pts.push([cl01(r.f32(o)?), r.i32(o + 4)?.max(1) as f64]);
        o = at(o, step)?;
    }
    let osz = r.i32(o)?;
    let raw = r.block(o, osz, 0x2c)?;
    o = at(o, osz)?;
    if o != e {
        return Err(());
    }
    ev.o40 = wi(&raw, 4);
    ev.o44 = wi(&raw, 8);
    ev.rel_loop = wi(&raw, 12) != 0;
    ev.velocity = wf(&raw, 16);
    ev.loop_mode = wi(&raw, 20);
    ev.rate = wf(&raw, 24);
    ev.tsync = wi(&raw, 28) != 0;
    ev.veltrk = wf(&raw, 32);
    ev.keytrk = wf(&raw, 36);
    ev.o49 = wi(&raw, 40) != 0;
    Ok(())
}

fn mmd(r: &Reader, mut o: usize, n: i32, p: &mut Patch) -> Result<(), ()> {
    r.tag(o, b"MMD0")?;
    let e = at(o, n)?;
    let cnt = r.i32(o + 4)?;
    o += 8;
    for _ in 0..cnt {
        let sz = r.i32(o)?;
        let mut ev = Env::default();
        meg(r, o + 4, sz, &mut ev)?;
        p.envs.push(ev);
        o = at(o + 4, sz)?;
    }
    let osz = r.i32(o)?;
    let raw = r.block(o, osz, 0x94)?;
    o = at(o, osz)?;
    if o != e {
        return Err(());
    }
    for k in 0..12 {
        p.matrix.push(Slot { src: wi(&raw, 4 + 4 * k), dst: wi(&raw, 52 + 4 * k), amt: wf(&raw, 100 + 4 * k) });
    }
    Ok(())
}

fn parse_state_throwing(blob: &[u8]) -> Result<Option<Patch>, ()> {
    if blob.len() < 8 || &blob[0..4] != b"SSLF" {
        return Ok(None);
    }
    let n = u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]) as usize;
    if blob.len() < 8 + n {
        return Ok(None);
    }
    let r = Reader { d: &blob[8..], n };
    r.tag(0, b"Mor0")?;
    r.tag(4, b"MPR0")?;
    let mut p = Patch::default();
    let mut o = 8usize;
    for gi in 0..4 {
        let sz = r.i32(o)?;
        mvc(&r, o + 4, sz, &mut p.gens[gi])?;
        o = at(o + 4, sz)?;
    }
    let sz = r.i32(o)?;
    mml(&r, o + 4, sz, &mut p.morph)?;
    o = at(o + 4, sz)?;
    let sz = r.i32(o)?;
    mmd(&r, o + 4, sz, &mut p)?;
    o = at(o + 4, sz)?;
    let bsz = r.i32(o)?;
    let g = r.block(o, bsz, 0x5c4)?;
    p.global_offset = (o + 8 + 4) as i32;
    for k in 0..40 {
        p.a[k] = wf(&g, 4 + 4 * k);
    }
    p.f6a8 = wf(&g, 164);
    p.f6ac = wf(&g, 168);
    for i in 172..172 + 1024 {
        if g[i] == 0 {
            break;
        }
        p.noise.push(g[i] as char);
    }
    for i in 1200..1200 + 256 {
        if g[i] == 0 {
            break;
        }
        p.name.push(g[i] as char);
    }
    p.f6bc = wf(&g, 1456);
    p.f6b0 = wf(&g, 1460);
    p.f6b4 = wf(&g, 1464);
    p.f6b8 = wf(&g, 1468);
    p.f6c0 = wf(&g, 1472);
    Ok(Some(p))
}

pub fn parse_state(blob: &[u8]) -> Option<Patch> {
    parse_state_throwing(blob).ok().flatten()
}

pub fn state_usable(state: &[u8]) -> bool {
    parse_state(state).is_some()
}

pub fn noise_name(state: &[u8]) -> String {
    parse_state(state).map(|p| p.noise.clone()).unwrap_or_default()
}

pub fn param_offset(state: &[u8], index: i32) -> i32 {
    match parse_state(state) {
        Some(p) if (0..40).contains(&index) => p.global_offset + 4 * index,
        _ => -1,
    }
}

// ------------------------------------------------------------------------------------------------------- helpers
/// FUN_1800eb970 / FUN_180101e20
pub fn loopmap(mut p: f64, s: i32, e: i32, mode: i32) -> f64 {
    if mode == 0 {
        return p;
    }
    if e == s && p >= e as f64 {
        return e as f64;
    }
    let l = (e - s) as i64;
    if mode == 1 {
        if p > e as f64 {
            p = p - (((p - s as f64) / l as f64) as i64 * l) as f64;
        }
        return p;
    }
    if mode == 2 {
        if p > e as f64 {
            let q = e as f64 - p;
            if q >= s as f64 {
                return q;
            }
            let mut c = (q - e as f64) as i64;
            c = c.abs();
            c = c - if l != 0 { py_mod(c, l) } else { 0 };
            return q + c as f64;
        }
        return p;
    }
    if mode == 3 {
        if p < e as f64 {
            return p;
        }
        let mut d = p - e as f64;
        let k = (d / l as f64) as i64;
        d = d - (k * l) as f64;
        return if (k & 1) != 0 { s as f64 + d } else { e as f64 - d };
    }
    p
}

/// breakpoint list evaluated at pos: linear from value i to value i+1 over duration i; after the last point its
/// value holds. `vi`: index of the value in a point, the duration is its last element.
pub fn bp_eval<const W: usize>(pts: &[[f64; W]], vi: usize, mut pos: f64) -> f64 {
    let n = pts.len();
    if n == 0 {
        return 0.0;
    }
    let mut i = 0usize;
    let di = W - 1;
    while i < n && pos >= pts[i][di] {
        if i + 1 >= n {
            break;
        }
        pos -= pts[i][di];
        i += 1;
    }
    if i + 1 < n {
        let fr = pos / pts[i][di];
        return f(f(pts[i][vi]) * (1.0 - fr) + f(pts[i + 1][vi]) * fr);
    }
    f(pts[i][vi])
}

/// FUN_1800fb9d0 & co.
pub fn rate2(rate: f64, kt: f64, vt: f64, key: i32, vel: f64) -> f64 {
    let kt2 = f(f(f(kt - 0.5) + kt) - 0.5);
    let vt2 = f(f(f(vt - 0.5) + vt) - 0.5);
    let e = kt2 * f(key as f64 - 48.0) * (1.0 / 12.0) + (rate + vt2 * (vel - 0.5)) * 8.0 - 4.0;
    2.0f64.powf(e)
}

// ------------------------------------------------------------------------------------------ reference render
/// One note for the reference renderer.
#[derive(Clone, Copy, Debug)]
pub struct RefNote {
    pub start: i32,
    pub key: i32,
    pub init_vol: f64,
    pub final_vol: f64,
    pub final_pan: f64,
    pub pitch_cents: f64,
    pub release: i32,
}

impl Default for RefNote {
    fn default() -> Self {
        Self { start: 0, key: 60, init_vol: 1.0, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }
    }
}

/// Renders like the round-39 reference model: host blocks of `block` samples split at every event, tempo `bpm`,
/// host law A for the per-note levels. `noise_path` = the noise sample file (empty: none). `rate_change` = the
/// host set a rate different from 44 100 Hz after loading the state. Interleaved stereo; empty if unusable.
pub fn render_reference(
    state: &[u8],
    notes: &[RefNote],
    sample_rate: f64,
    length: i32,
    noise_path: &str,
    block: i32,
    bpm: f64,
    rate_change: bool,
) -> Vec<f32> {
    let Some(patch) = parse_state(state) else { return Vec::new() };
    if length <= 0 {
        return Vec::new();
    }
    let ns = if patch.noise.is_empty() { None } else { noise::load_noise(noise_path) };
    let mut synth = Synth::new();
    synth.init(&patch, ns, sample_rate, bpm, rate_change);
    let mut evs: Vec<i32> = Vec::new();
    for nt in notes {
        evs.push(nt.start);
        if nt.release >= 0 {
            evs.push(nt.release);
        }
    }
    let block = block.max(1);
    let mut out = vec![0.0f32; 2 * length as usize];
    let mut l = vec![0.0f32; block as usize];
    let mut r = vec![0.0f32; block as usize];
    let mut t = 0;
    while t < length {
        for nt in notes {
            if nt.start == t {
                synth.note_on(nt.key, nt.init_vol, nt.final_vol, nt.final_pan, nt.pitch_cents);
            }
            if nt.release == t {
                synth.note_off(nt.key.clamp(0, 127));
            }
        }
        let mut m = block.min(length - t);
        for e in &evs {
            if t < *e && *e < t + m {
                m = *e - t;
            }
        }
        synth.render(&mut l[..m as usize], &mut r[..m as usize], m as usize);
        for j in 0..m as usize {
            out[2 * (t as usize + j)] = l[j];
            out[2 * (t as usize + j) + 1] = r[j];
        }
        t += m;
    }
    out
}

#[cfg(test)]
mod tests;

