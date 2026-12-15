//! Port of `src/core/HelixBank.cpp`: LYNX's own Helix presets (rounds 190mi / 190ml / 190mt / 190oc). A preset is a
//! patch over `helixDefaults()` (the model layout in `lynx-core-g::wavetable`) plus optional user data (drawn /
//! formula tables, made samples and their spectral analysis) encoded into `pluginState`. Clean-room: no Serum or
//! Live preset was read; the tables and samples are LYNX's own.
//!
//! The table-name registry and the user-data builders (formula language, cycle → partials, sample synthesis and
//! spectral analysis) are the pure-logic parts of `core/WavetableTables.cpp` / `core/WavetableUser.cpp` this bank
//! calls; they live here because the Helix engine is not in this Rust workspace.

#![allow(dead_code)]

use std::sync::OnceLock;

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_core_g::wavetable as w;
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset};

const PI: f64 = std::f64::consts::PI;
const USER_FRAME_LENGTH: usize = 2048;
const MAX_USER_PARTIALS: usize = 1023;
const MAX_SPECTRAL_PARTIALS: usize = 64;
const SPECTRAL_FRAMES: i32 = 64;

// modulation sources and targets (WavetableSynth.h)
mod src {
    pub const AMP: i32 = 0;
    pub const ENV2: i32 = 1;
    pub const LFO1: i32 = 3;
    pub const LFO2: i32 = 4;
    pub const VELOCITY: i32 = 5;
    pub const NOTE: i32 = 6;
    pub const MACRO1: i32 = 13;
    pub const CHAOS1: i32 = 21;
}
mod tgt {
    pub const OSC_PITCH: i32 = 0;
    pub const OSC_POS: i32 = 1;
    pub const OSC_FX1: i32 = 2;
    pub const OSC_PAN: i32 = 4;
    pub const OSC_GAIN: i32 = 5;
    pub const OSC_STRIDE: i32 = 6;
    pub const FILTER_FREQ: i32 = 14;
    pub const FILTER_MORPH: i32 = 17;
    pub const FILTER_STRIDE: i32 = 4;
    pub const WARP_AMOUNT: i32 = 52;
    pub const OSC3: i32 = 56;
    pub const SHIFT: i32 = 66;
    pub const GRAIN_POS: i32 = 68;
    pub const GRAIN_SIZE: i32 = 69;
    pub const GRAIN_DENSITY: i32 = 70;
    pub const SPEC_POS: i32 = 74;
    pub const SPEC_STRETCH: i32 = 75;
    pub const SPEC_BAND: i32 = 78;
}
mod warp {
    pub const OFF: i32 = 0;
    pub const SYNC: i32 = 1;
    pub const BEND_BOTH: i32 = 5;
    pub const PWM: i32 = 6;
    pub const CRUSH: i32 = 13;
    pub const FM: i32 = 14;
}
mod xfilter {
    pub const COMB_PLUS: i32 = 1;
    pub const FORMANT: i32 = 3;
    pub const PHASER: i32 = 4;
}
mod effect {
    pub const NONE: i32 = 0;
    pub const FM: i32 = 2;
    pub const MODERN: i32 = 3;
}
mod unison {
    pub const CLASSIC: i32 = 1;
}

// ---------------------------------------------------------------------------------------------------------------
// the factory table registry: `tableByName` over WavetableTables.cpp's recipes, in their declared order

fn table_names() -> &'static Vec<&'static str> {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let source = include_str!("../../../../../src/core/WavetableTables.cpp");
        let mut names = Vec::new();
        let mut inside = false;
        for line in source.lines() {
            if line.contains("std::vector<Recipe> makeRecipes()") {
                inside = true;
                continue;
            }
            if inside && line.trim_start().starts_with("return r;") {
                break;
            }
            if !inside {
                continue;
            }
            let text = line.trim_start();
            let rest = if let Some(r) = text.strip_prefix("shape (") {
                r
            } else if let Some(r) = text.strip_prefix("add (") {
                r
            } else {
                continue;
            };
            if let Some(q) = rest.find('"') {
                let after = &rest[q + 1..];
                if let Some(end) = after.find('"') {
                    let tail = &after[end + 1..];
                    if let Some(q2) = tail.find('"') {
                        let name = &tail[q2 + 1..];
                        if let Some(end2) = name.find('"') {
                            names.push(&name[..end2]);
                        }
                    }
                }
            }
        }
        names
    })
}

fn table_by_name(name: &str) -> i32 {
    table_names().iter().position(|&n| n == name).map_or(-1, |i| i as i32)
}

// ---------------------------------------------------------------------------------------------------------------
// a small FFT and the cycle/spectrum helpers of WavetableUser.cpp

type C = (f64, f64);
fn cmul(a: C, b: C) -> C {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}
fn fft(a: &mut [C], inverse: bool) {
    let n = a.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        let wl = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let mut w = (1.0, 0.0);
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = cmul(a[i + k + len / 2], w);
                a[i + k] = (u.0 + v.0, u.1 + v.1);
                a[i + k + len / 2] = (u.0 - v.0, u.1 - v.1);
                w = cmul(w, wl);
            }
            i += len;
        }
        len <<= 1;
    }
}

fn resample_cycle(src: &[f32], length: usize) -> Vec<f64> {
    (0..length).map(|i| {
        let at = i as f64 * src.len() as f64 / length as f64;
        let k = at.floor() as usize;
        let f = at - k as f64;
        let a = src.get(k).copied().unwrap_or(0.0) as f64;
        let b = src.get(k + 1).copied().unwrap_or(a as f32) as f64;
        a + (b - a) * f
    }).collect()
}

fn spectrum_of_cycle(cycle: &[f64], partials: usize, amp: &mut [f32], phase: &mut [f32]) {
    let mut a: Vec<C> = cycle.iter().map(|&x| (x, 0.0)).collect();
    fft(&mut a, false);
    let n = cycle.len() as f64;
    for h in 1..=partials {
        if h >= cycle.len() / 2 {
            amp[h - 1] = 0.0;
            phase[h - 1] = 0.0;
            continue;
        }
        let c = (a[h].0 * 2.0 / n, a[h].1 * 2.0 / n);
        amp[h - 1] = (c.0.hypot(c.1)) as f32;
        phase[h - 1] = (c.1.atan2(c.0) + PI * 0.5) as f32;
    }
}

fn empty_table(name: &str, partials: usize) -> w::UserTable {
    w::UserTable {
        name: name.to_owned(),
        partials: partials as i32,
        amp: vec![0.0; w::FRAME_COUNT * partials],
        phase: vec![0.0; w::FRAME_COUNT * partials],
    }
}

fn spread_frames(amps: &[Vec<f32>], phases: &[Vec<f32>], partials: usize, name: &str) -> w::UserTable {
    let mut t = empty_table(name, partials);
    let keys = amps.len();
    for f in 0..w::FRAME_COUNT {
        let pos = if keys > 1 { f as f64 * (keys - 1) as f64 / (w::FRAME_COUNT - 1) as f64 } else { 0.0 };
        let k0 = (pos as usize).min(keys.saturating_sub(2));
        let weight = if keys > 1 { pos - k0 as f64 } else { 0.0 };
        let k1 = (k0 + 1).min(keys - 1);
        for h in 0..partials {
            let a = polar(amps[k0][h] as f64, phases[k0][h] as f64);
            let b = polar(amps[k1][h] as f64, phases[k1][h] as f64);
            let c = (a.0 + (b.0 - a.0) * weight, a.1 + (b.1 - a.1) * weight);
            t.amp[f * partials + h] = c.0.hypot(c.1) as f32;
            t.phase[f * partials + h] = c.1.atan2(c.0) as f32;
        }
    }
    t
}

fn polar(r: f64, theta: f64) -> C {
    (r * theta.cos(), r * theta.sin())
}

fn used_partials(t: &w::UserTable) -> usize {
    let top = t.amp.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    if top <= 0.0 {
        return 1;
    }
    let mut used = 1;
    for f in 0..w::FRAME_COUNT {
        for h in (used..t.partials as usize).rev() {
            if t.amp[f * t.partials as usize + h].abs() > top * 1.0e-6 {
                used = h + 1;
                break;
            }
        }
    }
    used
}

fn user_table_from_cycles(cycles: &[f32], length: usize, frames: usize, name: &str) -> w::UserTable {
    let frames = frames.clamp(1, cycles.len() / length.max(1));
    let mut n = 1;
    while n < length && n < 8192 {
        n *= 2;
    }
    let partials = (n / 2 - 1).min(MAX_USER_PARTIALS);
    let mut amps = vec![vec![0.0f32; partials]; frames];
    let mut phases = vec![vec![0.0f32; partials]; frames];
    for f in 0..frames {
        let c = &cycles[f * length..(f + 1) * length];
        let cycle = if n == length { c.iter().map(|&v| v as f64).collect() } else { resample_cycle(c, n) };
        spectrum_of_cycle(&cycle, partials, &mut amps[f], &mut phases[f]);
    }
    let t = spread_frames(&amps, &phases, partials, name);
    let used = used_partials(&t);
    if used < partials {
        let mut s = empty_table(name, used);
        for f in 0..w::FRAME_COUNT {
            for h in 0..used {
                s.amp[f * used + h] = t.amp[f * partials + h];
                s.phase[f * used + h] = t.phase[f * partials + h];
            }
        }
        return s;
    }
    t
}

// ---------------------------------------------------------------------------------------------------------------
// the formula language (WavetableUser.cpp): a small expression language

#[derive(Clone, Debug)]
enum Expr {
    Num(f64),
    Var(usize),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Call(usize, Vec<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Copy, Debug)]
enum Op { Add, Sub, Mul, Div, Mod, Pow, Lt, Gt, Le, Ge, Eq, Ne, And, Or }

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
    depth: i32,
}

const FUNCTIONS: [(&str, usize); 31] = [
    ("sin", 1), ("cos", 1), ("tan", 1), ("asin", 1), ("acos", 1), ("atan", 1), ("atan2", 2), ("sinh", 1),
    ("cosh", 1), ("tanh", 1), ("exp", 1), ("log", 1), ("log2", 1), ("log10", 1), ("sqrt", 1), ("abs", 1),
    ("sign", 1), ("floor", 1), ("ceil", 1), ("round", 1), ("frac", 1), ("min", 2), ("max", 2), ("pow", 2),
    ("clamp", 3), ("mix", 3), ("step", 2), ("saw", 1), ("square", 1), ("tri", 1), ("rand", 1),
];

impl<'a> Parser<'a> {
    fn skip(&mut self) {
        while self.at < self.s.len() && (self.s[self.at] as char).is_whitespace() {
            self.at += 1;
        }
    }
    fn take(&mut self, t: &str) -> bool {
        self.skip();
        if self.s[self.at..].starts_with(t.as_bytes()) {
            self.at += t.len();
            true
        } else {
            false
        }
    }
    fn expression(&mut self) -> Option<Expr> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let mut c = self.or_expr()?;
        if self.take("?") {
            let a = self.expression()?;
            if !self.take(":") {
                return None;
            }
            let b = self.expression()?;
            c = Expr::Cond(Box::new(c), Box::new(a), Box::new(b));
        }
        self.depth -= 1;
        Some(c)
    }
    fn or_expr(&mut self) -> Option<Expr> {
        let mut l = self.and_expr()?;
        while self.take("||") {
            l = Expr::Bin(Op::Or, Box::new(l), Box::new(self.and_expr()?));
        }
        Some(l)
    }
    fn and_expr(&mut self) -> Option<Expr> {
        let mut l = self.compare()?;
        while self.take("&&") {
            l = Expr::Bin(Op::And, Box::new(l), Box::new(self.compare()?));
        }
        Some(l)
    }
    fn compare(&mut self) -> Option<Expr> {
        let mut l = self.sum()?;
        loop {
            let op = if self.take("<=") {
                Op::Le
            } else if self.take(">=") {
                Op::Ge
            } else if self.take("==") {
                Op::Eq
            } else if self.take("!=") {
                Op::Ne
            } else if self.take("<") {
                Op::Lt
            } else if self.take(">") {
                Op::Gt
            } else {
                break;
            };
            l = Expr::Bin(op, Box::new(l), Box::new(self.sum()?));
        }
        Some(l)
    }
    fn sum(&mut self) -> Option<Expr> {
        let mut l = self.product()?;
        loop {
            let op = if self.take("+") {
                Op::Add
            } else if self.take("-") {
                Op::Sub
            } else {
                break;
            };
            l = Expr::Bin(op, Box::new(l), Box::new(self.product()?));
        }
        Some(l)
    }
    fn product(&mut self) -> Option<Expr> {
        let mut l = self.unary()?;
        loop {
            let op = if self.take("*") {
                Op::Mul
            } else if self.take("/") {
                Op::Div
            } else if self.take("%") {
                Op::Mod
            } else {
                break;
            };
            l = Expr::Bin(op, Box::new(l), Box::new(self.unary()?));
        }
        Some(l)
    }
    fn unary(&mut self) -> Option<Expr> {
        if self.take("-") {
            return Some(Expr::Neg(Box::new(self.unary()?)));
        }
        if self.take("+") {
            return self.unary();
        }
        if self.take("!") {
            return Some(Expr::Not(Box::new(self.unary()?)));
        }
        self.power()
    }
    fn power(&mut self) -> Option<Expr> {
        let base = self.atom()?;
        if self.take("^") {
            self.depth += 1;
            if self.depth > 64 {
                return None;
            }
            let e = self.unary()?;
            self.depth -= 1;
            return Some(Expr::Bin(Op::Pow, Box::new(base), Box::new(e)));
        }
        Some(base)
    }
    fn atom(&mut self) -> Option<Expr> {
        self.skip();
        if self.at >= self.s.len() {
            return None;
        }
        let ch = self.s[self.at] as char;
        if ch.is_ascii_digit() || ch == '.' {
            let from = self.at;
            while self.at < self.s.len() && ((self.s[self.at] as char).is_ascii_digit() || self.s[self.at] == b'.') {
                self.at += 1;
            }
            if self.at < self.s.len() && (self.s[self.at] == b'e' || self.s[self.at] == b'E') {
                self.at += 1;
                if self.at < self.s.len() && (self.s[self.at] == b'-' || self.s[self.at] == b'+') {
                    self.at += 1;
                }
                while self.at < self.s.len() && (self.s[self.at] as char).is_ascii_digit() {
                    self.at += 1;
                }
            }
            let text = std::str::from_utf8(&self.s[from..self.at]).ok()?;
            return Some(Expr::Num(text.parse().ok()?));
        }
        if self.take("(") {
            let e = self.expression()?;
            if !self.take(")") {
                return None;
            }
            return Some(e);
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let from = self.at;
            while self.at < self.s.len() && ((self.s[self.at] as char).is_ascii_alphanumeric() || self.s[self.at] == b'_') {
                self.at += 1;
            }
            let word = std::str::from_utf8(&self.s[from..self.at]).ok()?.to_ascii_lowercase();
            for (v, name) in ["x", "p", "t", "f"].iter().enumerate() {
                if word == *name {
                    return Some(Expr::Var(v));
                }
            }
            if word == "pi" {
                return Some(Expr::Num(PI));
            }
            if word == "e" {
                return Some(Expr::Num(std::f64::consts::E));
            }
            let (index, args) = FUNCTIONS.iter().enumerate().find(|(_, (name, _))| *name == word).map(|(i, &(_, n))| (i, n))?;
            if !self.take("(") {
                return None;
            }
            let mut values = Vec::new();
            for k in 0..args {
                if k > 0 && !self.take(",") {
                    return None;
                }
                values.push(self.expression()?);
            }
            if !self.take(")") {
                return None;
            }
            return Some(Expr::Call(index, values));
        }
        None
    }
}

fn evaluate(e: &Expr, vars: &[f64; 4]) -> f64 {
    match e {
        Expr::Num(v) => *v,
        Expr::Var(v) => vars[*v],
        Expr::Neg(a) => -evaluate(a, vars),
        Expr::Not(a) => {
            if evaluate(a, vars) == 0.0 { 1.0 } else { 0.0 }
        }
        Expr::Cond(c, a, b) => {
            if evaluate(c, vars) != 0.0 { evaluate(a, vars) } else { evaluate(b, vars) }
        }
        Expr::Bin(op, a, b) => {
            let x = evaluate(a, vars);
            if matches!(op, Op::And) {
                return if x != 0.0 && evaluate(b, vars) != 0.0 { 1.0 } else { 0.0 };
            }
            if matches!(op, Op::Or) {
                return if x != 0.0 || evaluate(b, vars) != 0.0 { 1.0 } else { 0.0 };
            }
            let y = evaluate(b, vars);
            match op {
                Op::Add => x + y,
                Op::Sub => x - y,
                Op::Mul => x * y,
                Op::Div => if y != 0.0 { x / y } else { 0.0 },
                Op::Mod => if y != 0.0 { x - y * (x / y).floor() } else { 0.0 },
                Op::Pow => x.powf(y),
                Op::Lt => if x < y { 1.0 } else { 0.0 },
                Op::Gt => if x > y { 1.0 } else { 0.0 },
                Op::Le => if x <= y { 1.0 } else { 0.0 },
                Op::Ge => if x >= y { 1.0 } else { 0.0 },
                Op::Eq => if x == y { 1.0 } else { 0.0 },
                Op::Ne => if x != y { 1.0 } else { 0.0 },
                Op::And | Op::Or => 0.0,
            }
        }
        Expr::Call(index, args) => {
            let v: Vec<f64> = args.iter().map(|a| evaluate(a, vars)).collect();
            let a = v.first().copied().unwrap_or(0.0);
            let b = v.get(1).copied().unwrap_or(0.0);
            let c = v.get(2).copied().unwrap_or(0.0);
            let wrap = |x: f64| x - x.floor();
            match *index {
                0 => a.sin(), 1 => a.cos(), 2 => a.tan(), 3 => a.clamp(-1.0, 1.0).asin(), 4 => a.clamp(-1.0, 1.0).acos(),
                5 => a.atan(), 6 => a.atan2(b), 7 => a.clamp(-50.0, 50.0).sinh(), 8 => a.clamp(-50.0, 50.0).cosh(), 9 => a.tanh(),
                10 => a.min(50.0).exp(), 11 => if a > 0.0 { a.ln() } else { 0.0 }, 12 => if a > 0.0 { a.log2() } else { 0.0 },
                13 => if a > 0.0 { a.log10() } else { 0.0 }, 14 => if a > 0.0 { a.sqrt() } else { 0.0 }, 15 => a.abs(),
                16 => if a > 0.0 { 1.0 } else if a < 0.0 { -1.0 } else { 0.0 }, 17 => a.floor(), 18 => a.ceil(), 19 => a.round(),
                20 => wrap(a), 21 => a.min(b), 22 => a.max(b), 23 => a.powf(b), 24 => a.clamp(b.min(c), b.max(c)),
                25 => a + (b - a) * c, 26 => if b >= a { 1.0 } else { 0.0 }, 27 => 1.0 - 2.0 * wrap(a),
                28 => if wrap(a) < 0.5 { 1.0 } else { -1.0 }, 29 => 1.0 - 4.0 * (wrap(a + 0.25) - 0.5).abs(),
                _ => {
                    let mut k = (a.floor() as i64 as u32).wrapping_mul(2654435761);
                    k ^= k >> 16;
                    k = k.wrapping_mul(0x7feb352d);
                    k ^= k >> 15;
                    k = k.wrapping_mul(0x846ca68b);
                    k ^= k >> 16;
                    (k >> 8) as f64 / 8388608.0 - 1.0
                }
            }
        }
    }
}

fn formula_table(formula: &str, name: &str) -> w::UserTable {
    let mut p = Parser { s: formula.as_bytes(), at: 0, depth: 0 };
    let root = p.expression().expect("the bank's formulas parse");
    p.skip();
    assert!(p.at == formula.len(), "the bank's formulas end cleanly");
    let mut cycles = vec![0.0f32; w::FRAME_COUNT * USER_FRAME_LENGTH];
    for f in 0..w::FRAME_COUNT {
        for i in 0..USER_FRAME_LENGTH {
            let ph = i as f64 / USER_FRAME_LENGTH as f64;
            let vars = [2.0 * ph - 1.0, ph, f as f64 / (w::FRAME_COUNT - 1) as f64, f as f64];
            let v = evaluate(&root, &vars);
            cycles[f * USER_FRAME_LENGTH + i] = if v.is_finite() { v.clamp(-1.0e3, 1.0e3) as f32 } else { 0.0 };
        }
    }
    let short = if formula.len() > 40 { format!("{}...", &formula[..40]) } else { formula.to_owned() };
    let _ = short;
    user_table_from_cycles(&cycles, USER_FRAME_LENGTH, w::FRAME_COUNT, name)
}

fn partial_table(name: &str, partials: i32, amp: impl Fn(i32, f64) -> f64) -> w::UserTable {
    let mut t = w::UserTable { name: name.to_owned(), partials, ..Default::default() };
    t.amp = vec![0.0; w::FRAME_COUNT * partials as usize];
    t.phase = vec![0.0; t.amp.len()];
    for f in 0..w::FRAME_COUNT {
        for h in 1..=partials {
            t.amp[f * partials as usize + h as usize - 1] = amp(h, f as f64 / (w::FRAME_COUNT - 1) as f64) as f32;
        }
    }
    t
}

fn mix(x: u32) -> u32 {
    let mut x = x;
    x ^= x >> 16; x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15; x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    x
}

fn vowel_sample() -> w::SampleBuffer {
    let mut b = w::SampleBuffer { rate: 22050.0, ..Default::default() };
    let n = (1.2 * b.rate) as usize;
    b.l = vec![0.0; n];
    let mut ph = 0.0;
    let mut z = [[0.0f64; 2]; 3];
    for i in 0..n {
        let t = i as f64 / n as f64;
        ph += 110.0 * (1.0 + 0.004 * (2.0 * PI * 5.0 * i as f64 / b.rate).sin()) / b.rate;
        ph -= ph.floor();
        let src = if ph < 0.6 { (PI * ph / 0.6).sin() } else { 0.0 };
        let f = [730.0 + (570.0 - 730.0) * t, 1090.0 + (840.0 - 1090.0) * t, 2440.0];
        let g = [1.0, 0.5, 0.25];
        let mut y = 0.0;
        for k in 0..3 {
            let rr = (-PI * 80.0 / b.rate).exp();
            let c = 2.0 * rr * (2.0 * PI * f[k] / b.rate).cos();
            let v = src * (1.0 - rr) + c * z[k][0] - rr * rr * z[k][1];
            z[k][1] = z[k][0];
            z[k][0] = v;
            y += g[k] * v;
        }
        let env = (i as f64 / (0.05 * b.rate)).min(1.0) * ((n - i) as f64 / (0.1 * b.rate)).min(1.0);
        b.l[i] = (0.9 * y * env) as f32;
    }
    let peak = b.l.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    if peak > 0.0 {
        for v in &mut b.l {
            *v *= 0.9 / peak;
        }
    }
    b
}

fn hit_sample() -> w::SampleBuffer {
    let mut b = w::SampleBuffer { rate: 44100.0, ..Default::default() };
    let n = (0.4 * b.rate) as usize;
    b.l = vec![0.0; n];
    b.r = vec![0.0; n];
    let mut lp = [0.0f64; 2];
    for i in 0..n {
        let e = (-(i as f64) / (0.06 * b.rate)).exp();
        for s in 0..2 {
            let nz = (mix(i as u32 * 2 + s as u32 + 190) >> 8) as f64 / 8388608.0 - 1.0;
            lp[s] += 0.35 * (nz - lp[s]);
            let ring = (2.0 * PI * if s == 0 { 1870.0 } else { 1910.0 } * i as f64 / b.rate).sin()
                * (-(i as f64) / (0.15 * b.rate)).exp();
            let v = (0.6 * lp[s] * e + 0.35 * ring) as f32;
            if s == 0 { b.l[i] = v } else { b.r[i] = v }
        }
    }
    b
}

fn glass_sample() -> w::SampleBuffer {
    let mut b = w::SampleBuffer { rate: 44100.0, ..Default::default() };
    let n = (1.5 * b.rate) as usize;
    b.l = vec![0.0; n];
    let ratio = [1.0, 2.32, 4.25, 6.63, 9.38];
    let level = [0.5, 0.3, 0.2, 0.12, 0.08];
    let decay = [1.2, 0.7, 0.45, 0.3, 0.2];
    for i in 0..n {
        let t = i as f64 / b.rate;
        let mut y = 0.0;
        for k in 0..5 {
            y += level[k] * (-t / decay[k]).exp() * (2.0 * PI * 440.0 * ratio[k] * t).sin();
        }
        b.l[i] = (y * (t / 0.002).min(1.0)) as f32;
    }
    b
}

fn analyse_spectrum(smp: &w::SampleBuffer) -> w::SpectralData {
    let n = smp.l.len();
    if n < 16 || !(smp.rate > 0.0) {
        return w::SpectralData::default();
    }
    let stereo = smp.r.len() == smp.l.len();
    let x: Vec<f64> = (0..n).map(|i| if stereo { 0.5 * (smp.l[i] + smp.r[i]) as f64 } else { smp.l[i] as f64 }).collect();
    let mut nn = 1024usize;
    while (nn as f64) < 0.085 * smp.rate && nn < 16384 {
        nn *= 2;
    }
    let m = 2 * nn;
    let frames = if n > nn { SPECTRAL_FRAMES } else { 1 };
    let mut win = vec![0.0f64; nn];
    let mut wsum = 0.0;
    for i in 0..nn {
        let t = 2.0 * PI * i as f64 / (nn - 1) as f64;
        win[i] = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
        wsum += win[i];
    }
    let mut peaks: Vec<Vec<(f64, f64)>> = vec![Vec::new(); frames as usize];
    let mut loudest = 0.0f64;
    let mut a = vec![(0.0, 0.0); m];
    let mut db = vec![0.0f64; m / 2 + 1];
    for f in 0..frames as usize {
        let centre = if frames > 1 { nn / 2 + f * (n - nn) / (frames as usize - 1) } else { n / 2 };
        let start = centre as i64 - nn as i64 / 2;
        a.iter_mut().for_each(|v| *v = (0.0, 0.0));
        for i in 0..nn {
            let j = start + i as i64;
            a[i] = if j >= 0 && (j as usize) < n { (x[j as usize] * win[i], 0.0) } else { (0.0, 0.0) };
        }
        fft(&mut a, false);
        for k in 0..=m / 2 {
            let mag = a[k].0.hypot(a[k].1) * 2.0 / wsum;
            db[k] = 20.0 * mag.max(1.0e-12).log10();
        }
        let list = &mut peaks[f];
        for k in 2..m / 2 - 2 {
            let (al, be, ga) = (db[k - 1], db[k], db[k + 1]);
            if !(be > al && be >= ga) || be < -100.0 {
                continue;
            }
            let den = al - 2.0 * be + ga;
            let p = if den < 0.0 { (0.5 * (al - ga) / den).clamp(-0.5, 0.5) } else { 0.0 };
            let hz = (k as f64 + p) * smp.rate / m as f64;
            if hz < 20.0 || hz > 0.48 * smp.rate {
                continue;
            }
            list.push((hz, 10.0f64.powf((be - 0.25 * (al - ga) * p) / 20.0)));
        }
        list.sort_by(|u, v| v.1.partial_cmp(&u.1).unwrap_or(std::cmp::Ordering::Equal).then(u.0.partial_cmp(&v.0).unwrap_or(std::cmp::Ordering::Equal)));
        list.truncate(MAX_SPECTRAL_PARTIALS);
        if let Some(first) = list.first() {
            loudest = loudest.max(first.1);
        }
    }
    if loudest <= 0.0 {
        return w::SpectralData::default();
    }
    let k = MAX_SPECTRAL_PARTIALS;
    let mut hz = vec![0.0f64; frames as usize * k];
    let mut amp = vec![0.0f64; frames as usize * k];
    for f in 0..frames as usize {
        let list = &peaks[f];
        let frame_top = list.first().map_or(0.0, |p| p.1);
        let mut taken = [false; MAX_SPECTRAL_PARTIALS];
        for &(phz, pamp) in list {
            if pamp < loudest * 1.0e-4 || pamp < frame_top * 3.16e-4 {
                continue;
            }
            let mut best = None;
            let mut best_dist = 1.0e30;
            if f > 0 {
                for s in 0..k {
                    let prev_hz = hz[(f - 1) * k + s];
                    let prev_amp = amp[(f - 1) * k + s];
                    let d = (phz - prev_hz).abs();
                    if !taken[s] && prev_amp > 0.0 && d < 15.0f64.max(0.03 * prev_hz) && d < best_dist {
                        best = Some(s);
                        best_dist = d;
                    }
                }
            }
            if best.is_none() {
                for s in 0..k {
                    if !taken[s] && (f == 0 || amp[(f - 1) * k + s] <= 0.0) {
                        best = Some(s);
                        break;
                    }
                }
            }
            if let Some(s) = best {
                taken[s] = true;
                hz[f * k + s] = phz;
                amp[f * k + s] = pamp;
            }
        }
    }
    w::SpectralData { frames, partials: k as i32, hz: hz.into_iter().map(|v| v as f32).collect(), amp: amp.into_iter().map(|v| v as f32).collect() }
}

// ---------------------------------------------------------------------------------------------------------------
// the patch

struct Patch {
    v: Vec<f32>,
}

impl Patch {
    fn new() -> Self {
        Self { v: w::helix_defaults() }
    }
    fn set(&mut self, index: i32, value: f64) -> &mut Self {
        self.v[index as usize] = value as f32;
        self
    }
    fn x(&mut self, ext_index: i32, value: f64) -> &mut Self { self.set(w::EXT_BASE + ext_index, value) }
    fn x2(&mut self, ext2_index: i32, value: f64) -> &mut Self { self.set(w::EXT2_BASE + ext2_index, value) }
    fn x3(&mut self, ext3_index: i32, value: f64) -> &mut Self { self.set(w::EXT3_BASE + ext3_index, value) }
    fn x4(&mut self, ext4_index: i32, value: f64) -> &mut Self { self.set(w::EXT4_BASE + ext4_index, value) }
    fn osc3(&mut self, param: i32, value: f64) -> &mut Self { self.x2(w::ext2::OSC3 + param, value) }
    fn table3(&mut self, name: &str) -> &mut Self { let t = table_by_name(name); self.x2(w::ext2::OSC3_TABLE, t.max(0) as f64) }
    fn cell(&mut self, target: i32, source: i32, amount: f64) -> &mut Self { self.set(cell_index(target, source), amount) }
    fn table(&mut self, osc: i32, name: &str) -> &mut Self { let t = table_by_name(name); self.set(w::TABLE_BASE + osc, t.max(0) as f64) }
    fn osc(&mut self, k: i32, param: i32, value: f64) -> &mut Self { self.set(w::osc_base(k) + param, value) }
    fn filter(&mut self, k: i32, param: i32, value: f64) -> &mut Self { self.set(w::filter_base(k) + param, value) }
    fn env(&mut self, k: i32, a: f64, d: f64, s: f64, r: f64) -> &mut Self {
        let b = w::env_base(k);
        self.set(b + w::env::ATTACK, a).set(b + w::env::DECAY, d).set(b + w::env::SUSTAIN, s).set(b + w::env::RELEASE, r)
    }
    fn lfo(&mut self, k: i32, typ: i32, rate: f64, synced: bool, synced_rate: i32) -> &mut Self {
        let b = w::lfo_base(k);
        self.set(b + w::lfo::TYP, typ as f64).set(b + w::lfo::RATE, rate).set(b + w::lfo::SYNC, if synced { 1.0 } else { 0.0 }).set(b + w::lfo::SYNCED_RATE, synced_rate as f64)
    }
    fn draw(&mut self, k: i32, points: &[(f64, f64, f64)]) -> &mut Self {
        let b = w::ext::POINTS + k * w::ext::LFO_POINTS_SIZE;
        self.x(w::ext::LFO_DRAW + k, 1.0).x(b, points.len() as f64);
        for (i, p) in points.iter().enumerate() {
            for j in 0..3 {
                let value = [p.0, p.1, p.2][j];
                self.x(b + 1 + i as i32 * w::ext::POINT_STRIDE + j as i32, value);
            }
        }
        self
    }
}

fn cell_index(target: i32, source: i32) -> i32 {
    // WavetableSynth.h cellIndex
    let rev2_target_count = w::REV2_TARGET_COUNT;
    let plus_source_count = w::PLUS_SOURCE_COUNT;
    let plus_target_count = w::PLUS_TARGET_COUNT;
    let target_count = w::TARGET_COUNT;
    let source_count = w::SOURCE_COUNT;
    if target >= rev2_target_count {
        return w::EXT3_BASE + w::ext3::CELLS + (target - rev2_target_count) * w::ALL_SOURCE_COUNT + source;
    }
    if source >= plus_source_count && target < plus_target_count {
        return w::EXT2_BASE + w::ext2::CELLS_A + target * w::NEW_SOURCE_COUNT + (source - plus_source_count);
    }
    if target >= plus_target_count {
        return w::EXT2_BASE + w::ext2::CELLS_B + (target - plus_target_count) * w::ALL_SOURCE_COUNT + source;
    }
    if target < target_count && source < source_count {
        return w::matrix_index(target, source);
    }
    if target < target_count {
        return w::EXT_BASE + w::ext::MACRO_CELLS + target * w::PLUS_MACRO_COUNT + (source - source_count);
    }
    w::EXT_BASE + w::ext::EXT_CELLS + (target - target_count) * w::PLUS_SOURCE_COUNT + source
}

fn make(name: &str, category: &str, tags: &[&str], build: impl FnOnce(&mut Patch)) -> BankPreset {
    let mut p = Patch::new();
    build(&mut p);
    let state = p.v.clone();
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), super::ParamTable::new(), move |c: &mut ChannelDef| {
        c.model_params = state.clone();
        c.plugin_state = Default::default();
    })
}

fn make_data(name: &str, category: &str, tags: &[&str], build: impl FnOnce(&mut Patch), data: impl FnOnce() -> w::HelixUserData) -> BankPreset {
    let mut p = Patch::new();
    build(&mut p);
    let state = p.v.clone();
    let data = w::encode_user_data(&data());
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), super::ParamTable::new(), move |c: &mut ChannelDef| {
        c.model_params = state.clone();
        set_plugin_state(c, data.clone());
    })
}

/// `lynx::banks::helixBank`.
pub fn bank() -> Vec<BankPreset> {
    use tgt::*;
    let mut b = Vec::new();
    b.push(make("Init", "Init", &["init", "default"], |_| {}));
    b.push(make("Wide Supersaw", "Lead", &["supersaw", "unison", "trance", "wide"], |p| {
        p.table(0, "Analog Saw").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64);
        p.set(w::UNISON_MODE, unison::CLASSIC as f64).set(w::UNISON_AMOUNT, 0.35).x(w::ext::UNISON_COUNT, 12.0).x(w::ext::UNISON_BLEND, 0.6);
        p.filter(0, w::flt::FREQ, 9000.0).filter(0, w::flt::SLOPE, 1.0).env(0, 0.005, 0.4, 0.8, 0.35).set(w::VOLUME, 0.3);
        p.cell(FILTER_FREQ, src::MACRO1, 0.4).cell(src::MACRO1, src::VELOCITY, 0.3);
        p.x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_MIX, 0.2).x(w::ext::DELAY_ON, 1.0).x(w::ext::DELAY_MIX, 0.15);
    }));
    b.push(make("Reese Bend", "Bass", &["reese", "warp", "dnb", "dark"], |p| {
        p.table(0, "Analog Saw").table(1, "Analog Saw").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64);
        p.osc(1, w::osc::ON, 1.0).osc(1, w::osc::DETUNE, 0.12).osc(1, w::osc::GAIN, 0.8);
        p.x(w::ext::WARP_MODE, warp::BEND_BOTH as f64).x(w::ext::WARP_AMOUNT, 0.65);
        p.set(w::UNISON_MODE, unison::CLASSIC as f64).set(w::UNISON_VOICES, 4.0).set(w::UNISON_AMOUNT, 0.2).x(w::ext::UNISON_WIDTH, 0.4);
        p.filter(0, w::flt::FREQ, 700.0).filter(0, w::flt::SLOPE, 1.0).filter(0, w::flt::RES, 0.3).env(0, 0.003, 0.6, 1.0, 0.25);
        p.set(w::SUB_ON, 1.0).set(w::SUB_GAIN, 0.45).set(w::VOLUME, 0.3);
        p.lfo(0, 0, 0.3, false, 15).cell(WARP_AMOUNT, src::LFO1, 0.25);
    }));
    b.push(make("Growl FM", "Bass", &["growl", "fm", "dubstep", "drawn lfo"], |p| {
        p.table(0, "Shapes").osc(0, w::osc::POSITION, 0.66).osc(0, w::osc::EFFECT_MODE, effect::NONE as f64);
        p.table(1, "Shapes").osc(1, w::osc::POSITION, 0.0).osc(1, w::osc::TRANSPOSE, 12.0).osc(1, w::osc::GAIN, 0.0);
        p.x(w::ext::WARP_MODE, warp::FM as f64).x(w::ext::WARP_AMOUNT, 0.35);
        p.lfo(0, 0, 1.0, true, 15).draw(0, &[(0.0, -1.0, 0.6), (0.3, 1.0, -0.4), (0.55, -0.4, 0.0), (0.75, 0.8, 0.5)]);
        p.cell(WARP_AMOUNT, src::LFO1, 0.35).cell(FILTER_FREQ, src::LFO1, 0.25);
        p.filter(0, w::flt::FREQ, 900.0).filter(0, w::flt::SLOPE, 1.0).filter(0, w::flt::RES, 0.4).filter(0, w::flt::CIRCUIT_LP_HP, 2.0).filter(0, w::flt::DRIVE, 6.0);
        p.set(w::MONO_POLY, 0.0).set(w::GLIDE, 0.04).env(0, 0.002, 0.5, 1.0, 0.15).set(w::VOLUME, 0.28);
        p.x(w::ext::DIST_ON, 1.0).x(w::ext::DIST_DRIVE, 0.35).x(w::ext::DIST_MIX, 0.6);
    }));
    b.push(make("Comb Pluck", "Pluck", &["comb", "pluck", "string", "bright"], |p| {
        p.table(0, "Analog Square").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64);
        p.x(w::ext::FILTER_TYPE, xfilter::COMB_PLUS as f64).filter(0, w::flt::FREQ, 261.63).filter(0, w::flt::RES, 1.1);
        p.cell(FILTER_FREQ, src::NOTE, 1.0);
        p.env(0, 0.0, 0.5, 0.0, 0.4).set(w::VOLUME, 0.35);
        p.x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_MIX, 0.25);
    }));
    b.push(make("Vox Pad", "Pad", &["formant", "vowel", "pad", "choir"], |p| {
        p.table(0, "Analog Saw").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64);
        p.x(w::ext::FILTER_TYPE, xfilter::FORMANT as f64).filter(0, w::flt::FREQ, 640.0).filter(0, w::flt::RES, 0.7).filter(0, w::flt::MORPH, 0.2);
        p.lfo(0, 0, 0.15, false, 15).cell(FILTER_MORPH, src::LFO1, 0.5);
        p.set(w::UNISON_MODE, unison::CLASSIC as f64).set(w::UNISON_VOICES, 6.0).set(w::UNISON_AMOUNT, 0.25);
        p.env(0, 0.6, 1.0, 1.0, 1.5).set(w::VOLUME, 0.4);
        p.x(w::ext::CHORUS_ON, 1.0).x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_SIZE, 0.8).x(w::ext::REVERB_MIX, 0.35);
    }));
    b.push(make("Octave Stack Pad", "Pad", &["stack", "octaves", "wide", "pad"], |p| {
        p.table(0, "Glass").osc(0, w::osc::POSITION, 0.2).osc(0, w::osc::EFFECT_MODE, effect::NONE as f64);
        p.lfo(1, 1, 0.08, false, 15).cell(OSC_POS, src::LFO2, 0.3);
        p.set(w::UNISON_MODE, unison::CLASSIC as f64).set(w::UNISON_AMOUNT, 0.2).x(w::ext::UNISON_COUNT, 8.0).x(w::ext::UNISON_STACK, 2.0).x(w::ext::UNISON_BLEND, 0.5);
        p.filter(0, w::flt::FREQ, 3000.0).env(0, 1.2, 1.0, 1.0, 2.5).set(w::VOLUME, 0.35);
        p.x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_SIZE, 0.9).x(w::ext::REVERB_MIX, 0.4);
    }));
    b.push(make("Wobble Draw", "Bass", &["wobble", "drawn lfo", "dubstep", "sub"], |p| {
        p.table(0, "Analog Saw").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64);
        p.table(1, "Analog Square").osc(1, w::osc::ON, 1.0).osc(1, w::osc::TRANSPOSE, -12.0).osc(1, w::osc::GAIN, 0.6);
        p.lfo(0, 0, 1.0, true, 15).draw(0, &[(0.0, -1.0, 0.0), (0.1, 1.0, 0.7), (0.5, -0.6, 0.0), (0.6, 0.6, 0.7)]);
        p.cell(FILTER_FREQ, src::LFO1, 0.45);
        p.filter(0, w::flt::FREQ, 200.0).filter(0, w::flt::SLOPE, 1.0).filter(0, w::flt::RES, 0.5).filter(0, w::flt::CIRCUIT_LP_HP, 2.0);
        p.set(w::SUB_ON, 1.0).set(w::SUB_GAIN, 0.5).env(0, 0.003, 0.4, 1.0, 0.2).set(w::VOLUME, 0.3);
        p.x(w::ext::DIST_ON, 1.0).x(w::ext::DIST_DRIVE, 0.25).x(w::ext::DIST_MIX, 0.5);
    }));
    b.push(make("Noise Riser", "FX", &["riser", "noise", "sweep", "build-up"], |p| {
        p.osc(0, w::osc::ON, 0.0).x(w::ext::NOISE_ON, 1.0).x(w::ext::NOISE_LEVEL, 0.8).x(w::ext::NOISE_COLOUR, 0.7);
        p.filter(0, w::flt::FREQ, 300.0).env(1, 4.0, 1.0, 1.0, 1.0).cell(FILTER_FREQ, src::ENV2, 0.7);
        p.env(0, 3.0, 1.0, 1.0, 1.5).set(w::VOLUME, 0.4);
        p.x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_MIX, 0.4).x(w::ext::DELAY_ON, 1.0).x(w::ext::DELAY_TIME, 6.0).x(w::ext::DELAY_FEEDBACK, 0.4);
    }));
    b.push(make("Phaser Keys", "Keys", &["phaser", "keys", "organ", "warm"], |p| {
        p.table(0, "Organ Cycle").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64);
        p.filter(1, w::flt::ON, 1.0).x(w::ext::FILTER_TYPE + 1, xfilter::PHASER as f64).filter(1, w::flt::FREQ, 900.0).filter(1, w::flt::RES, 0.6).filter(1, w::flt::MORPH, 0.6);
        p.lfo(1, 0, 0.3, false, 15).cell(FILTER_FREQ + FILTER_STRIDE, src::LFO2, 0.2);
        p.env(0, 0.003, 1.0, 0.5, 0.4).set(w::VOLUME, 0.35);
        p.x(w::ext::CHORUS_ON, 1.0).x(w::ext::CHORUS_MIX, 0.4);
    }));
    // Helix+ 2
    b.push(make("Triple Stack", "Lead", &["supersaw", "three oscillators", "multiband", "anthem"], |p| {
        p.table(0, "Analog Saw").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64).table(1, "Analog Saw").osc(1, w::osc::ON, 1.0).osc(1, w::osc::DETUNE, 0.08);
        p.table3("Analog Saw").osc3(w::osc::ON, 1.0).osc3(w::osc::TRANSPOSE, 12.0).osc3(w::osc::DETUNE, -0.06).osc3(w::osc::GAIN, 0.6);
        p.set(w::UNISON_MODE, unison::CLASSIC as f64).set(w::UNISON_AMOUNT, 0.3).x(w::ext::UNISON_COUNT, 8.0).x(w::ext::UNISON_BLEND, 0.7);
        p.filter(0, w::flt::FREQ, 7000.0).filter(0, w::flt::SLOPE, 1.0).env(0, 0.004, 0.5, 0.85, 0.3).set(w::VOLUME, 0.22);
        p.cell(FILTER_FREQ, src::MACRO1 + 4, 0.35);
        p.x2(w::ext2::MB_ON, 1.0).x2(w::ext2::MB_DEPTH, 0.4).x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_MIX, 0.18);
    }));
    b.push(make_data("Formula Bell", "Keys", &["formula", "user table", "bell", "glassy"], |p| {
        p.osc(0, w::osc::EFFECT_MODE, effect::NONE as f64).x2(w::ext2::USER_TABLE, 1.0).osc(0, w::osc::POSITION, 0.0);
        p.env(1, 0.0, 1.2, 0.0, 1.0).cell(OSC_POS, src::ENV2, 0.8);
        p.env(0, 0.001, 2.2, 0.0, 1.6).set(w::VOLUME, 0.35);
        p.x(w::ext::DELAY_ON, 1.0).x(w::ext::DELAY_MIX, 0.18).x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_MIX, 0.25);
    }, || {
        let mut d = w::HelixUserData::default();
        d.tables[0] = formula_table("sin(pi*x + (0.2 + 2.5*(1-t)) * sin(3*pi*x)) * (0.7 + 0.3*cos(pi*x*t))", "Formula Bell");
        d
    }));
    b.push(make_data("Organ Harmonics", "Keys", &["harmonics", "user table", "organ", "drawbars"], |p| {
        p.osc(0, w::osc::EFFECT_MODE, effect::NONE as f64).x2(w::ext2::USER_TABLE, 1.0).x(w::ext::MACRO, 0.0).cell(OSC_POS, src::MACRO1, 1.0);
        p.env(0, 0.005, 0.2, 1.0, 0.12).set(w::VOLUME, 0.3).x(w::ext::CHORUS_ON, 1.0).x(w::ext::CHORUS_MIX, 0.35);
    }, || {
        let mut d = w::HelixUserData::default();
        d.tables[0] = partial_table("Organ Harmonics", 16, |h, t| {
            let bar = [1, 2, 3, 4, 6, 8, 10, 12, 16].contains(&h);
            if bar { if h <= 2 { 0.8 } else { (0.15 + 0.6 * t) / (h as f64).sqrt() } } else { 0.0 }
        });
        d
    }));
    b.push(make("Chaos Drift Pad", "Pad", &["chaos", "lorenz", "evolving", "ambient"], |p| {
        p.table(0, "Glass").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64).table3("Vowels").osc3(w::osc::ON, 1.0).osc3(w::osc::GAIN, 0.5).osc3(w::osc::TRANSPOSE, 7.0);
        p.x2(w::ext2::CHAOS_MODE, 1.0).x2(w::ext2::CHAOS_RATE, 0.15).x2(w::ext2::CHAOS_MODE + w::ext2::CHAOS_STRIDE, 0.0).x2(w::ext2::CHAOS_RATE + w::ext2::CHAOS_STRIDE, 0.4);
        p.cell(OSC_POS, src::CHAOS1, 0.45).cell(tgt::OSC3 + OSC_POS, src::CHAOS1 + 1, 0.5).cell(FILTER_FREQ, src::CHAOS1 + 1, 0.12);
        p.set(w::UNISON_MODE, unison::CLASSIC as f64).set(w::UNISON_VOICES, 4.0).set(w::UNISON_AMOUNT, 0.2);
        p.filter(0, w::flt::FREQ, 3500.0).env(0, 0.5, 1.0, 1.0, 2.0).set(w::VOLUME, 0.3);
        p.x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_SIZE, 0.9).x(w::ext::REVERB_MIX, 0.4);
    }));
    b.push(make("Shifted Bells", "FX", &["frequency shifter", "bells", "metallic", "inharmonic"], |p| {
        p.table(0, "Shapes").osc(0, w::osc::EFFECT_MODE, effect::FM as f64).osc(0, w::osc::EFFECT1, 0.5).osc(0, w::osc::EFFECT2, 0.35);
        p.env(0, 0.0, 1.5, 0.0, 1.2).set(w::VOLUME, 0.35);
        p.x2(w::ext2::SHIFT_ON, 1.0).x2(w::ext2::SHIFT, 0.28).x2(w::ext2::SHIFT_MIX, 0.6).x(w::ext::DELAY_ON, 1.0).x(w::ext::DELAY_MIX, 0.25);
        p.lfo(1, 0, 0.2, false, 15).cell(SHIFT, src::LFO2, 0.1);
    }));
    b.push(make("OTT Growl", "Bass", &["multiband", "growl", "dubstep", "eq"], |p| {
        p.table(0, "Analog Saw").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64).x(w::ext::WARP_MODE, warp::SYNC as f64).x(w::ext::WARP_AMOUNT, 0.35);
        p.lfo(0, 0, 1.0, true, 15).cell(WARP_AMOUNT, src::LFO1, 0.3).cell(FILTER_FREQ, src::LFO1, 0.2);
        p.filter(0, w::flt::FREQ, 1400.0).filter(0, w::flt::SLOPE, 1.0).filter(0, w::flt::RES, 0.35).filter(0, w::flt::CIRCUIT_LP_HP, 2.0);
        p.set(w::MONO_POLY, 0.0).set(w::GLIDE, 0.03).set(w::SUB_ON, 1.0).set(w::SUB_GAIN, 0.4).env(0, 0.002, 0.5, 1.0, 0.12).set(w::VOLUME, 0.26);
        p.x(w::ext::DIST_ON, 1.0).x(w::ext::DIST_DRIVE, 0.3).x(w::ext::DIST_MIX, 0.5);
        p.x2(w::ext2::EQ_ON, 1.0).x2(w::ext2::EQ_LOW, 3.0).x2(w::ext2::EQ_MID_FREQ, 450.0).x2(w::ext2::EQ_MID, -4.0).x2(w::ext2::EQ_HIGH, 2.0);
        p.x2(w::ext2::MB_ON, 1.0).x2(w::ext2::MB_DEPTH, 0.7).x2(w::ext2::MB_UP, 0.7).x2(w::ext2::MB_DOWN, 0.7);
    }));
    b.push(make_data("Vowel Sync", "Lead", &["sample", "sync", "vocal", "talking"], |p| {
        p.osc(0, w::osc::ON, 0.0).x2(w::ext2::SAMPLE_ON, 1.0).x2(w::ext2::SAMPLE_LOOP, 1.0).x2(w::ext2::SAMPLE_ROOT, 45.0).x2(w::ext2::SAMPLE_START, 0.1);
        p.x2(w::ext2::SAMPLE_WARP_MODE, warp::SYNC as f64).x2(w::ext2::SAMPLE_WARP_AMOUNT, 0.25);
        p.set(w::MONO_POLY, 0.0).set(w::GLIDE, 0.05).env(0, 0.01, 0.5, 1.0, 0.25).set(w::VOLUME, 0.35);
        p.filter(0, w::flt::FREQ, 5000.0).x(w::ext::CHORUS_ON, 1.0).x(w::ext::CHORUS_MIX, 0.3);
    }, || {
        let mut d = w::HelixUserData::default();
        d.sample_name = "LYNX Vowel (made in Helix)".to_owned();
        d.sample = vowel_sample();
        d
    }));
    b.push(make_data("Hit Pluck", "Pluck", &["sample", "transient", "pluck", "layered"], |p| {
        p.table(0, "Analog Square").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64).osc(0, w::osc::GAIN, 0.7);
        p.x2(w::ext2::SAMPLE_ON, 1.0).x2(w::ext2::SAMPLE_ROOT, 60.0).x2(w::ext2::SAMPLE_GAIN, 0.6);
        p.filter(0, w::flt::FREQ, 1800.0).env(1, 0.0, 0.25, 0.0, 0.2).cell(FILTER_FREQ, src::ENV2, 0.35);
        p.env(0, 0.0, 0.45, 0.0, 0.3).set(w::VOLUME, 0.35).x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_MIX, 0.2);
    }, || {
        let mut d = w::HelixUserData::default();
        d.sample_name = "LYNX Hit (made in Helix)".to_owned();
        d.sample = hit_sample();
        d
    }));
    b.push(make("Macro Morph", "Pad", &["macros", "morph", "performance", "wide"], |p| {
        p.table(0, "Vowels").osc(0, w::osc::EFFECT_MODE, effect::MODERN as f64).table3("Glass").osc3(w::osc::ON, 1.0).osc3(w::osc::GAIN, 0.0);
        p.cell(OSC_POS, src::MACRO1 + 4, 1.0).cell(tgt::OSC3 + OSC_GAIN, src::MACRO1 + 5, 1.0);
        p.cell(OSC_FX1, src::MACRO1 + 6, 0.6).cell(FILTER_FREQ, src::MACRO1 + 7, 0.5);
        p.x2(w::ext2::MACRO5, 0.3).x2(w::ext2::MACRO5 + 1, 0.5).x2(w::ext2::MACRO5 + 3, 0.4);
        p.set(w::UNISON_MODE, unison::CLASSIC as f64).set(w::UNISON_AMOUNT, 0.25).x(w::ext::UNISON_COUNT, 6.0).x(w::ext::UNISON_WIDTH, 0.8);
        p.filter(0, w::flt::FREQ, 2500.0).env(0, 0.8, 1.0, 1.0, 2.0).set(w::VOLUME, 0.3).x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_MIX, 0.3);
    }));
    b.push(make("Clean Sync Lead", "Lead", &["sync", "anti-aliased", "bright", "classic"], |p| {
        p.table(0, "Analog Saw").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64).x(w::ext::WARP_MODE, warp::SYNC as f64).x(w::ext::WARP_AMOUNT, 0.2);
        p.env(1, 0.0, 0.8, 0.2, 0.5).cell(WARP_AMOUNT, src::ENV2, 0.5);
        p.table3("Analog Square").osc3(w::osc::ON, 1.0).osc3(w::osc::TRANSPOSE, -12.0).osc3(w::osc::GAIN, 0.45).x2(w::ext2::OSC3_WARP_MODE, warp::PWM as f64).x2(w::ext2::OSC3_WARP_AMOUNT, 0.3);
        p.set(w::MONO_POLY, 0.0).set(w::GLIDE, 0.04).filter(0, w::flt::FREQ, 8000.0).env(0, 0.003, 0.5, 0.8, 0.2).set(w::VOLUME, 0.25);
        p.x(w::ext::DELAY_ON, 1.0).x(w::ext::DELAY_MIX, 0.15);
    }));
    b.push(make("Random Keys", "Keys", &["chaos", "smooth random", "lofi", "wobbly"], |p| {
        p.table(0, "Organ Cycle").osc(0, w::osc::EFFECT_MODE, effect::NONE as f64).x(w::ext::WARP_MODE, warp::CRUSH as f64).x(w::ext::WARP_AMOUNT, 0.35);
        p.x2(w::ext2::CHAOS_MODE, 0.0).x2(w::ext2::CHAOS_RATE, 2.0).cell(OSC_PITCH, src::CHAOS1, 0.004).cell(OSC_PAN, src::CHAOS1, 0.3);
        p.env(0, 0.004, 1.0, 0.6, 0.35).set(w::VOLUME, 0.32).x(w::ext::CHORUS_ON, 1.0).x2(w::ext2::EQ_ON, 1.0).x2(w::ext2::EQ_HIGH, -6.0);
    }));
    b.push(make_data("Drawn Pulse Bass", "Bass", &["user table", "drawn", "pulse", "sub"], |p| {
        p.osc(0, w::osc::EFFECT_MODE, effect::NONE as f64).x2(w::ext2::USER_TABLE, 1.0).lfo(0, 1, 0.25, false, 15).cell(OSC_POS, src::LFO1, 0.5).osc(0, w::osc::POSITION, 0.5);
        p.set(w::SUB_ON, 1.0).set(w::SUB_GAIN, 0.5).filter(0, w::flt::FREQ, 1200.0).filter(0, w::flt::SLOPE, 1.0).set(w::MONO_POLY, 0.0);
        p.env(0, 0.002, 0.4, 1.0, 0.15).set(w::VOLUME, 0.3).x2(w::ext2::MB_ON, 1.0).x2(w::ext2::MB_DEPTH, 0.3);
    }, || {
        let mut d = w::HelixUserData::default();
        d.tables[0] = formula_table("p < 0.08 + 0.84*t ? 0.9 : -0.9", "Drawn Pulse");
        d
    }));
    // Helix round 3
    b.push(make_data("Grain Cloud", "Pad", &["granular", "cloud", "ambient", "evolving"], |p| {
        p.osc(0, w::osc::ON, 0.0).x2(w::ext2::SAMPLE_ROOT, 45.0);
        p.x3(w::ext3::GRAIN_ON, 1.0).x3(w::ext3::GRAIN_POSITION, 0.35).x3(w::ext3::GRAIN_SIZE, 0.14).x3(w::ext3::GRAIN_DENSITY, 28.0).x3(w::ext3::GRAIN_SPRAY, 0.3).x3(w::ext3::GRAIN_SPREAD, 0.85);
        p.lfo(0, 1, 0.07, false, 15).cell(GRAIN_POS, src::LFO1, 0.25).cell(GRAIN_SIZE, src::MACRO1, 0.5);
        p.env(0, 0.9, 1.0, 1.0, 2.5).set(w::VOLUME, 0.32).filter(0, w::flt::FREQ, 6500.0);
        p.x(w::ext::CHORUS_ON, 1.0).x(w::ext::CHORUS_MIX, 0.35).x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_SIZE, 0.8).x(w::ext::REVERB_MIX, 0.35);
    }, || {
        let mut d = w::HelixUserData::default();
        d.sample_name = "LYNX Vowel (made in Helix)".to_owned();
        d.sample = vowel_sample();
        d
    }));
    b.push(make_data("Spectral Glass", "Keys", &["spectral", "glass", "bell", "inharmonic"], |p| {
        p.osc(0, w::osc::ON, 0.0).x2(w::ext2::SAMPLE_ROOT, 69.0);
        p.x3(w::ext3::SPEC_ON, 1.0).x3(w::ext3::SPEC_STRETCH, 0.12).x3(w::ext3::SPEC_TILT, -0.25).x3(w::ext3::SPEC_PARTIALS, 16.0);
        p.env(1, 0.0, 1.4, 0.0, 1.0).cell(SPEC_POS, src::ENV2, 0.8).cell(SPEC_STRETCH, src::VELOCITY, 0.15);
        p.env(0, 0.002, 1.8, 0.0, 1.2).set(w::VOLUME, 0.4).filter(0, w::flt::FREQ, 12000.0);
        p.x(w::ext::DELAY_ON, 1.0).x(w::ext::DELAY_MIX, 0.18).x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_MIX, 0.25);
    }, || {
        let mut d = w::HelixUserData::default();
        d.sample_name = "LYNX Glass (made in Helix)".to_owned();
        d.sample = glass_sample();
        d.spectral = analyse_spectrum(&d.sample);
        d
    }));
    b.push(make_data("Frozen Choir", "Pad", &["spectral", "granular", "choir", "frozen"], |p| {
        p.osc(0, w::osc::ON, 0.0).x2(w::ext2::SAMPLE_ROOT, 45.0);
        p.x3(w::ext3::SPEC_ON, 1.0).x3(w::ext3::SPEC_POSITION, 0.5).x3(w::ext3::SPEC_SHIFT, 0.12).x3(w::ext3::SPEC_PARTIALS, 40.0).x3(w::ext3::SPEC_GAIN, 0.8);
        p.x3(w::ext3::GRAIN_ON, 1.0).x3(w::ext3::GRAIN_POSITION, 0.6).x3(w::ext3::GRAIN_SIZE, 0.25).x3(w::ext3::GRAIN_DENSITY, 12.0).x3(w::ext3::GRAIN_SPRAY, 0.15).x3(w::ext3::GRAIN_PITCH, 12.0).x3(w::ext3::GRAIN_GAIN, 0.35);
        p.lfo(0, 0, 0.11, false, 15).cell(SPEC_POS, src::LFO1, 0.3).cell(SPEC_BAND, src::MACRO1, 0.4).x3(w::ext3::SPEC_BAND, 900.0).x3(w::ext3::SPEC_WIDTH, 6.0);
        p.env(0, 1.2, 1.0, 1.0, 3.0).set(w::VOLUME, 0.3).x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_SIZE, 0.9).x(w::ext::REVERB_MIX, 0.4);
    }, || {
        let mut d = w::HelixUserData::default();
        d.sample_name = "LYNX Vowel (made in Helix)".to_owned();
        d.sample = vowel_sample();
        d.spectral = analyse_spectrum(&d.sample);
        d
    }));
    // Helix round 4
    b.push(make_data("Grain Swarm", "Pad", &["granular", "unison", "reverse", "wide"], |p| {
        p.osc(0, w::osc::ON, 0.0).x2(w::ext2::SAMPLE_ROOT, 45.0);
        p.x3(w::ext3::GRAIN_ON, 1.0).x3(w::ext3::GRAIN_POSITION, 0.45).x3(w::ext3::GRAIN_SIZE, 0.12).x3(w::ext3::GRAIN_DENSITY, 14.0).x3(w::ext3::GRAIN_SPRAY, 0.25).x3(w::ext3::GRAIN_SPREAD, 0.3);
        p.x4(w::ext4::GRAIN_UNISON, 5.0).x4(w::ext4::GRAIN_DETUNE, 0.3).x4(w::ext4::GRAIN_WIDTH, 0.9).x4(w::ext4::GRAIN_REVERSE, 0.35);
        p.lfo(0, 1, 0.05, false, 15).cell(GRAIN_POS, src::LFO1, 0.2).cell(GRAIN_DENSITY, src::MACRO1, 0.4);
        p.env(0, 0.08, 1.0, 1.0, 2.0).set(w::VOLUME, 0.32).filter(0, w::flt::FREQ, 7000.0);
        p.x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_SIZE, 0.7).x(w::ext::REVERB_MIX, 0.3);
    }, || {
        let mut d = w::HelixUserData::default();
        d.sample_name = "LYNX Vowel (made in Helix)".to_owned();
        d.sample = vowel_sample();
        d
    }));
    b.push(make_data("Spectral Ensemble", "Pad", &["spectral", "unison", "glass", "wide"], |p| {
        p.osc(0, w::osc::ON, 0.0).x2(w::ext2::SAMPLE_ROOT, 69.0);
        p.x3(w::ext3::SPEC_ON, 1.0).x3(w::ext3::SPEC_STRETCH, 0.06).x3(w::ext3::SPEC_TILT, -0.15).x3(w::ext3::SPEC_PARTIALS, 24.0).x3(w::ext3::SPEC_BAND, 1400.0).x3(w::ext3::SPEC_WIDTH, 5.0);
        p.x4(w::ext4::SPEC_UNISON, 4.0).x4(w::ext4::SPEC_DETUNE, 0.25).x4(w::ext4::SPEC_WIDTH, 0.8);
        p.lfo(0, 0, 0.09, false, 15).cell(SPEC_POS, src::LFO1, 0.25).cell(SPEC_BAND, src::MACRO1, 0.4);
        p.env(0, 0.4, 1.0, 1.0, 1.8).set(w::VOLUME, 0.3).x(w::ext::CHORUS_ON, 1.0).x(w::ext::CHORUS_MIX, 0.25).x(w::ext::REVERB_ON, 1.0).x(w::ext::REVERB_MIX, 0.3);
    }, || {
        let mut d = w::HelixUserData::default();
        d.sample_name = "LYNX Glass (made in Helix)".to_owned();
        d.sample = glass_sample();
        d.spectral = analyse_spectrum(&d.sample);
        d
    }));
    b
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Helix's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Helix, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bank_has_the_cpp_presets_in_order() {
        let bank = bank();
        let names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.len(), 27);
        assert_eq!(&names[..3], &["Init", "Wide Supersaw", "Reese Bend"]);
        assert_eq!(&names[names.len() - 2..], &["Grain Swarm", "Spectral Ensemble"]);
    }

    #[test]
    fn init_is_the_helix_default_state() {
        let mut c = ChannelDef::default();
        bank()[0].apply(&mut c);
        assert_eq!(c.model_params, w::helix_defaults());
        assert!(c.plugin_state.vec().is_empty());
    }

    #[test]
    fn a_preset_sets_the_named_knobs() {
        let mut c = ChannelDef::default();
        bank().into_iter().find(|p| p.name == "Wide Supersaw").unwrap().apply(&mut c);
        let v = &c.model_params;
        assert_eq!(v[(w::TABLE_BASE) as usize], table_by_name("Analog Saw") as f32);
        assert_eq!(v[(w::UNISON_MODE) as usize], 1.0);
        assert!((v[(w::UNISON_AMOUNT) as usize] - 0.35).abs() < 1e-6);
        assert_eq!(v[(w::EXT_BASE + w::ext::UNISON_COUNT) as usize], 12.0);
        assert_eq!(v[(w::EXT_BASE + w::ext::REVERB_ON) as usize], 1.0);
    }

    #[test]
    fn table_names_are_the_cpp_registry_order() {
        let names = table_names();
        assert!(names.len() > 60);
        assert_eq!(table_by_name("Analog Saw"), names.iter().position(|&n| n == "Analog Saw").unwrap() as i32);
        for name in ["Shapes", "Analog Square", "Glass", "Organ Cycle", "Vowels"] {
            assert!(table_by_name(name) >= 0, "{name}");
        }
        assert_eq!(table_by_name("no such table"), -1);
    }

    #[test]
    fn user_tables_and_samples_are_encoded() {
        for name in ["Formula Bell", "Organ Harmonics", "Vowel Sync", "Hit Pluck", "Drawn Pulse Bass", "Grain Cloud", "Spectral Glass", "Frozen Choir", "Grain Swarm", "Spectral Ensemble"] {
            let mut c = ChannelDef::default();
            bank().into_iter().find(|p| p.name == name).unwrap().apply(&mut c);
            let d = w::decode_user_data(c.plugin_state.vec()).unwrap_or_else(|| panic!("{name} data"));
            assert!(!d.empty(), "{name}");
        }
    }

    #[test]
    fn the_samples_and_analyses_come_out() {
        let v = vowel_sample();
        assert_eq!(v.rate, 22050.0);
        assert_eq!(v.frames(), (1.2 * 22050.0) as i32);
        let h = hit_sample();
        assert_eq!(h.l.len(), h.r.len());
        let g = glass_sample();
        assert_eq!(g.frames(), (1.5 * 44100.0) as i32);
        let s = analyse_spectrum(&g);
        assert!(s.frames > 0 && s.partials > 0 && s.amp.len() == s.hz.len());
        assert!(s.amp.iter().any(|&a| a > 0.0));
    }

    #[test]
    fn the_formula_language_evaluates() {
        let t = formula_table("sin(pi*x) * (1 - t) + p", "test");
        assert_eq!(t.partials > 0, true);
        assert_eq!(t.amp.len(), w::FRAME_COUNT * t.partials as usize);
        assert!(t.amp.iter().any(|&a| a > 0.0));
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_banks::has_bank(InstrumentKind::Helix));
        assert_eq!(lynx_banks::bank_of(InstrumentKind::Helix).unwrap().len(), 27);
    }
}
