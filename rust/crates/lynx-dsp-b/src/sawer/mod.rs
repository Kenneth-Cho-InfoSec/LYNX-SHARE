//! FL Studio's Sawer. Port of `src/core/Sawer.{h,cpp}` (REA_rodada65).
//!
//! Sawer shares PoiZone's framework (wrapper, voice allocation, arpeggiator, chorus, delay); its own parts are
//! the drift/LFO/envelope modulation per voice, the saw + sub-saw oscillators with hard sync, the 4-pole filter
//! with three saturating feedback passes at 6x oversampling, the decimator, the DC guard, and the phaser/reverb
//! rack. Every operation keeps the C++ float/double types and order.

mod engine;
mod fx;
mod plugin;

pub use engine::{Engine, Voice, VOICE_COUNT};
pub use fx::{Biq, Chorus, DcFilter, Delay, Phaser, Reverb, Tape, TapeBuf};
pub use plugin::{Plugin, Slot};

use std::sync::OnceLock;

pub const PARAM_COUNT: usize = 96;
pub const TABLE_SIZE: usize = 8192;
pub const TINY_F: f32 = 9.99999972e-10;

#[inline]
pub fn fl(x: f32) -> f32 {
    if x < TINY_F && x > -TINY_F {
        0.0
    } else {
        x
    }
}
#[inline]
pub fn lcg(s: u32) -> u32 {
    s.wrapping_mul(0x0bb38435).wrapping_add(0x3619636b)
}
#[inline]
pub fn lcg_b(s: u32) -> u32 {
    s.wrapping_mul(0x77a73631).wrapping_add(0xf6ff3a94)
}
#[inline]
pub fn powf32(a: f32, b: f32) -> f32 {
    (a as f64).powf(b as f64) as f32
}
#[inline]
pub fn clampf(x: f32, lo: f32, hi: f32) -> f32 {
    if x <= lo {
        lo
    } else if x >= hi {
        hi
    } else {
        x
    }
}
#[inline]
pub fn u01(r: u32) -> f32 {
    r as f32 * 2.32830644e-10f32
}
#[inline]
pub fn minss(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}
#[inline]
pub fn maxss(a: f32, b: f32) -> f32 {
    if b < a {
        a
    } else {
        b
    }
}
/// cvttsd2si: truncation toward zero; out of range or NaN -> INT_MIN
#[inline]
pub fn i32_(x: f64) -> i32 {
    if x.is_nan() || x >= 2147483648.0 || x < -2147483648.0 {
        i32::MIN
    } else {
        x as i32
    }
}
#[inline]
pub fn i32f(x: f32) -> i32 {
    i32_(x as f64)
}

fn cos_poly(x: f64) -> f64 {
    let x2 = x * x;
    let t = 1.0 - x2 * 0.5;
    let mut p = x2.mul_add(-2.755731922398589e-07, 2.4801587301587298e-05);
    p = p.mul_add(x2, -0.0013888888888888887);
    p = p.mul_add(x2, 0.041666666666666664);
    p.mul_add(x2 * x2, t)
}

/// the engine CRT's cosf on its FMA path (REA_rodada65 §3.9)
pub fn cosf_crt(xf: f32) -> f32 {
    let x = (xf as f64).abs();
    if !xf.is_finite() || x >= 3373259520.0 {
        return (xf as f64).cos() as f32;
    }
    if x <= 0.78539816339744828 {
        if x < 0.0078125 {
            return if x < 0.0001220703125 {
                1.0
            } else {
                (-(x * 0.5)).mul_add(x, 1.0) as f32
            };
        }
        return cos_poly(x) as f32;
    }
    let n = x.mul_add(0.63661977236758138, 0.5) as i32;
    let nd = n as f64;
    let r1 = (-nd).mul_add(1.5707963267341256, x);
    let r = r1 - nd * 6.077100506506192e-11;
    let mut y;
    if (n & 1) != 0 {
        let x2 = r * r;
        let mut p = x2.mul_add(2.7557319223985893e-06, -0.0001984126984126984);
        p = p.mul_add(x2, 0.008333333333333333);
        p = p.mul_add(x2, -0.16666666666666666);
        y = p.mul_add(r * x2, r);
    } else {
        y = cos_poly(r);
    }
    if (((n & 3) + 1) & 2) != 0 {
        y = -y;
    }
    y as f32
}

fn vsinf(x: f32) -> f32 {
    let u = |b: u32| f32::from_bits(b);
    let inv_pi = u(0x3ea2f983);
    let magic = u(0x4b400000);
    let p1 = u(0x40490000);
    let p2 = u(0x3a7da000);
    let p3 = u(0x34222000);
    let p4 = u(0x2cb4611a);
    let c9 = u(0x362edef8);
    let c7 = u(0xb94fb7ff);
    let c5 = u(0x3c088766);
    let c3 = u(0xbe2aaaa6);
    let ax = x.abs();
    let neg = x.is_sign_negative();
    let k = ax * inv_pi + magic;
    let kb = k.to_bits();
    let n = k - magic;
    let mut r = ax - p1 * n;
    r = r - p2 * n;
    r = r - p3 * n;
    r = r - p4 * n;
    let r2 = r * r;
    if (kb & 1) != 0 {
        r = -r;
    }
    let mut p = c9 * r2 + c7;
    p = p * r2 + c5;
    p = p * r2 + c3;
    let t = (r2 * p) * r;
    let y = r + t;
    if neg {
        -y
    } else {
        y
    }
}

pub fn sincosf32(x: f32) -> (f32, f32) {
    let ax = x.abs();
    if ax < 0.000122070312f32 {
        return (x, 1.0f32 - (ax * ax) * 0.5f32);
    }
    (vsinf(x), vsinf(ax + 1.57079637f32))
}

pub fn f32_from(p: &[u8]) -> f32 {
    f32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

fn le32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

/// "SSLF" + u32 size + "1rwS" (or the demo tag "DrwS") + 96 floats (+ modulation block + name)
pub fn state_header(s: &[u8]) -> bool {
    if s.len() < 12 + 4 * PARAM_COUNT || &s[0..4] != b"SSLF" {
        return false;
    }
    let tag = le32(&s[8..12]);
    if tag != 0x53777231 && tag != 0x53777244 {
        return false;
    }
    let size = le32(&s[4..8]) as usize;
    if size < 4 + 4 * PARAM_COUNT || size > s.len() - 8 {
        return false;
    }
    true
}

pub fn state_usable(state: &[u8]) -> bool {
    state_header(state)
}

pub fn param_offset(state: &[u8], index: i32) -> i32 {
    if index < 0 || index as usize >= PARAM_COUNT || !state_header(state) {
        return -1;
    }
    12 + 4 * index
}

pub fn param(state: &[u8], index: i32) -> Option<f32> {
    let o = param_offset(state, index);
    if o < 0 {
        return None;
    }
    Some(f32_from(&state[o as usize..]))
}

/// the constructor values (§3.1): "SSLF" + size + "1rwS" + 96 floats
pub fn default_state() -> Vec<u8> {
    let mut s = vec![0u8; 12 + 4 * PARAM_COUNT];
    s[0..4].copy_from_slice(b"SSLF");
    let size = (s.len() - 8) as u32;
    s[4..8].copy_from_slice(&size.to_le_bytes());
    s[8..12].copy_from_slice(b"1rwS");
    for i in 0..PARAM_COUNT {
        let v = Plugin::default_param(i as i32);
        s[12 + 4 * i..16 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    s
}

/// the oscillator cycle (8192 floats) of a data.saw file; empty if unreadable or non-finite anywhere
pub fn read_table(path: &str) -> Vec<f32> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    if bytes.len() < TABLE_SIZE * 4 {
        return Vec::new();
    }
    let mut t = vec![0.0f32; TABLE_SIZE];
    for i in 0..TABLE_SIZE {
        t[i] = f32_from(&bytes[4 * i..]);
        if !t[i].is_finite() {
            return Vec::new();
        }
    }
    t
}

// ----------------------------------------------------------------------------------------------- parameters
#[derive(Clone, Debug, PartialEq)]
pub struct EngineParam {
    pub index: i32,
    pub name: String,
    pub low: f32,
    pub high: f32,
    pub stepped: bool,
}

impl EngineParam {
    pub fn normalised(&self, raw: f32) -> f32 {
        if self.high > self.low {
            if raw <= self.low {
                0.0
            } else if raw >= self.high {
                1.0
            } else {
                (raw - self.low) / (self.high - self.low)
            }
        } else {
            0.0
        }
    }
    pub fn raw(&self, value01: f32) -> f32 {
        let v = if value01 <= 0.0 {
            0.0
        } else if value01 >= 1.0 {
            1.0
        } else {
            value01
        };
        let r = self.low + v * (self.high - self.low);
        if self.stepped {
            let r = r + if r >= 0.0 { 0.5 } else { -0.5 };
            r as i32 as f32
        } else {
            r
        }
    }
}

pub fn find_engine_param(table: &[EngineParam], index: i32) -> Option<&EngineParam> {
    table.iter().find(|p| p.index == index)
}

pub fn sawer_params() -> &'static [EngineParam] {
    static TABLE: OnceLock<Vec<EngineParam>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let rows: [(i32, &str, f32, f32, bool); 94] = [
            (0, "Level", 0.0, 1.0, false),
            (1, "Pan", 0.0, 1.0, false),
            (2, "Attack", 0.0, 1.0, false),
            (3, "Decay", 0.0, 1.0, false),
            (4, "Sustain", 0.0, 1.0, false),
            (5, "Release", 0.0, 1.0, false),
            (6, "Transpose", 0.0, 1.0, false),
            (7, "Fine tune", 0.0, 1.0, false),
            (8, "Mono", 0.0, 1.0, false),
            (9, "Glide time mode", 0.0, 1.0, false),
            (10, "Glide key mode", 0.0, 1.0, false),
            (11, "Glide time", 0.0, 1.0, false),
            (12, "Octaver", 0.0, 1.0, false),
            (13, "Unison retrig", 0.0, 1.0, false),
            (14, "Unison voices", 0.0, 1.0, false),
            (15, "Unison detune", 0.0, 1.0, false),
            (16, "Unison pan", 0.0, 1.0, false),
            (17, "Sub phase", 0.0, 1.0, false),
            (18, "Sub harmonic", 0.0, 1.0, false),
            (19, "Sub level", 0.0, 1.0, false),
            (20, "Sub detune", 0.0, 1.0, false),
            (21, "Sub retrig", 0.0, 1.0, false),
            (22, "Sub invert", 0.0, 1.0, false),
            (23, "Sub pulse", 0.0, 1.0, false),
            (24, "Sync frequency", 0.0, 1.0, false),
            (25, "Sync on", 0.0, 1.0, false),
            (26, "Noise", 0.0, 1.0, false),
            (27, "Cutoff", 0.0, 1.0, false),
            (28, "Resonance", 0.0, 1.0, false),
            (29, "Key tracking", 0.0, 1.0, false),
            (30, "Velocity tracking", 0.0, 1.0, false),
            (31, "Filter mode", 0.0, 1.0, false),
            (32, "EGF attack", 0.0, 1.0, false),
            (33, "EGF decay", 0.0, 1.0, false),
            (34, "EGF sustain", 0.0, 1.0, false),
            (35, "EGF release", 0.0, 1.0, false),
            (36, "EGF amount", 0.0, 1.0, false),
            (37, "EGF destination", 0.0, 1.0, false),
            (38, "LFO shape", 0.0, 1.0, false),
            (39, "LFO speed", 0.0, 1.0, false),
            (40, "LFO tempo sync", 0.0, 1.0, false),
            (41, "LFO attack", 0.0, 1.0, false),
            (42, "LFO release", 0.0, 1.0, false),
            (43, "LFO retrig", 0.0, 1.0, false),
            (44, "LFO invert", 0.0, 1.0, false),
            (45, "LFO amount", 0.0, 1.0, false),
            (46, "LFO destination", 0.0, 1.0, false),
            (47, "Chorus on", 0.0, 1.0, false),
            (48, "Chorus depth", 0.0, 1.0, false),
            (49, "Chorus rate", 0.0, 1.0, false),
            (50, "Chorus mix", 0.0, 1.0, false),
            (51, "Phaser on", 0.0, 1.0, false),
            (52, "Phaser center", 0.0, 1.0, false),
            (53, "Phaser rate", 0.0, 1.0, false),
            (54, "Phaser depth", 0.0, 1.0, false),
            (55, "Phaser feedback", 0.0, 1.0, false),
            (56, "Phaser mix", 0.0, 1.0, false),
            (57, "Delay on", 0.0, 1.0, false),
            (58, "Delay left", 0.0, 1.0, false),
            (59, "Delay right", 0.0, 1.0, false),
            (60, "Delay feedback", 0.0, 1.0, false),
            (61, "Delay depth", 0.0, 1.0, false),
            (62, "Delay low cut", 0.0, 1.0, false),
            (63, "Delay high cut", 0.0, 1.0, false),
            (64, "Delay mix", 0.0, 1.0, false),
            (65, "Reverb on", 0.0, 1.0, false),
            (66, "Reverb decay", 0.0, 1.0, false),
            (67, "Reverb high cut", 0.0, 1.0, false),
            (68, "Reverb damp", 0.0, 1.0, false),
            (69, "Reverb mix", 0.0, 1.0, false),
            (70, "Arp on", 0.0, 1.0, false),
            (71, "Arp mode", 0.0, 1.0, false),
            (72, "Arp range", 0.0, 1.0, false),
            (74, "Arp division", 0.0, 6.0, true),
            (75, "Polyphony", 0.0, 5.0, true),
            (76, "Bend range", 0.0, 11.0, true),
            (78, "Mod 1 amount", 0.0, 1.0, false),
            (79, "Mod 2 amount", 0.0, 1.0, false),
            (80, "Mod 3 amount", 0.0, 1.0, false),
            (81, "Mod 4 amount", 0.0, 1.0, false),
            (82, "Mod 5 amount", 0.0, 1.0, false),
            (83, "Mod 6 amount", 0.0, 1.0, false),
            (84, "Mod 1 destination", -1.0, 72.0, true),
            (85, "Mod 2 destination", -1.0, 72.0, true),
            (86, "Mod 3 destination", -1.0, 72.0, true),
            (87, "Mod 4 destination", -1.0, 72.0, true),
            (88, "Mod 5 destination", -1.0, 72.0, true),
            (89, "Mod 6 destination", -1.0, 72.0, true),
            (90, "Mod 1 source", 0.0, 131.0, true),
            (91, "Mod 2 source", 0.0, 131.0, true),
            (92, "Mod 3 source", 0.0, 131.0, true),
            (93, "Mod 4 source", 0.0, 131.0, true),
            (94, "Mod 5 source", 0.0, 131.0, true),
            (95, "Mod 6 source", 0.0, 131.0, true),
        ];
        rows.iter()
            .map(|r| EngineParam { index: r.0, name: r.1.to_string(), low: r.2, high: r.3, stepped: r.4 })
            .collect()
    })
}

// ------------------------------------------------------------------------------------------ reference render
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

/// Renders like the reference model: the plugin created at 44 100 Hz, the state (and the 8192-float
/// oscillator cycle) loaded, the rate set, host blocks of `block` samples split at every event, tempo `bpm`,
/// max-polyphony event value `max_poly` (0 -> 24), host pan law A when `pan_law` (else L = R = Final.Vol).
/// Interleaved stereo (2*length); empty if the state is unusable.
pub fn render_reference(
    state: &[u8],
    table: &[f32],
    notes: &[RefNote],
    sample_rate: f64,
    length: i32,
    block: i32,
    bpm: f64,
    max_poly: i32,
    pan_law: bool,
) -> Vec<f32> {
    if !state_header(state) || length <= 0 {
        return Vec::new();
    }
    let mut plugin = Plugin::default();
    plugin.pan_law = pan_law;
    plugin.eng.tempo = bpm;
    plugin.init(state, table, sample_rate, max_poly);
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
    let mut n0 = 0;
    while n0 < length {
        for nt in notes {
            if nt.start == n0 {
                plugin.note_on(nt.key, nt.init_vol, nt.final_vol, nt.final_pan, nt.pitch_cents);
            }
            if nt.release == n0 {
                plugin.note_off(nt.key.clamp(0, 127));
            }
        }
        let mut ln = block.min(length - n0);
        for e in &evs {
            if n0 < *e && *e < n0 + ln {
                ln = *e - n0;
            }
        }
        for x in l[..ln as usize].iter_mut() {
            *x = 0.0;
        }
        for x in r[..ln as usize].iter_mut() {
            *x = 0.0;
        }
        plugin.render(&mut l[..ln as usize], &mut r[..ln as usize], ln as usize, -1.0);
        for j in 0..ln as usize {
            out[2 * (n0 as usize + j)] = l[j];
            out[2 * (n0 as usize + j) + 1] = r[j];
        }
        n0 += ln;
    }
    out
}

#[cfg(test)]
mod tests;
