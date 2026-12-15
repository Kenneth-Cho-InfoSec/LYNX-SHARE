//! FL Studio's Gross Beat as a LYNX mixer effect: the state model, the envelope player and the
//! editing helpers (C++ `core/GrossBeat.h/.cpp`, REA_rodada53 / 168m / 190ee / 190mk).
//!
//! The effect slot carries FL's saved state inside LYNX's own small container:
//!
//! ```text
//! "LXGB", u8 container version (1), u8 0, u16 0, i32 project PPQ (FL's ticks per beat), then FL's state bytes.
//! ```
//!
//! The eight FL parameters live in the slot's params (0..1, see [`param_from_raw`]).
//!
//! Ported here: the state reader / writer, the factory bank, the envelope preparation and player,
//! the point editing, the envelope-file and clipboard helpers, the parameter mapping, the slot names
//! and the MIDI slot selection. Remaining: the DSP engine (`Engine::process`, the time-travel buffer
//! reader and volume stage), the `Effect` wrapper and the MIDI-pick bridge.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

use lynx_core::flcurve::{self, SmoothSide};
use lynx_core::song::meter::PPQ;
use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_dsp::effects::{Effect, EffectParams};

pub const PARAM_COUNT: usize = 9;
/// The scratch dial's "Time offset (scratching)" (FL raw 0 … 65536, 65536 = no offset).
pub const SCRATCH_PARAM: usize = 8;
pub const SLOTS_PER_KIND: usize = 36;
pub const TIME_BASE_KEY: i32 = 60;
pub const VOLUME_BASE_KEY: i32 = 24;
pub const BAR_BEATS: f64 = 4.0;
pub const MAX_EDIT_POINTS: usize = 512;

const BAR_LENGTH: f64 = 4.0;

/// One point of a slot envelope (FL's `TCustomMEnvelope` "map": Δx in beats, level 0..1, tension,
/// curve type) plus the per-point coefficients the plugin derives from the tension when the state
/// is loaded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub dx: f64,
    pub y: f32,
    pub tension: f32,
    pub curve_type: u8,
    /// 0 none, ±1 sign of the tension, 2 = evaluated as a straight line.
    pub dir: i8,
    pub k14: f32,
    pub k18: f32,
    pub k1c: f32,
}

impl Default for Point {
    fn default() -> Self {
        Self { dx: 0.0, y: 0.0, tension: 0.0, curve_type: 0, dir: 0, k14: 0.0, k18: 0.0, k1c: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub name: String,
    /// Sync combos 0 off, 1 ¼ beat … 5 4 beats; `hold` > 0 repeats.
    pub trigger_sync: i32,
    pub position_sync: i32,
    pub hold: i32,
    pub link: bool,
    pub key_held: bool,
    pub one_shot: bool,
    pub points: Vec<Point>,
    /// Every level equal to the default 1.0: the slot does nothing.
    pub flat: bool,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            name: String::new(),
            trigger_sync: 0,
            position_sync: 0,
            hold: 0,
            link: false,
            key_held: false,
            one_shot: false,
            points: Vec::new(),
            flat: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    /// FL's raw parameters 0…8.
    pub params: [i32; PARAM_COUNT],
    /// Option bytes (state offsets 0x168…0x170 of the plugin object).
    pub options: [u8; PARAM_COUNT],
    /// 0…35 time travel, 36…71 volume.
    pub slots: [Slot; 2 * SLOTS_PER_KIND],
    /// Options › "Trigger slots from MIDI notes".
    pub midi_trigger: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 8,
            params: [0; PARAM_COUNT],
            options: [0; PARAM_COUNT],
            slots: std::array::from_fn(|_| Slot::default()),
            midi_trigger: true,
        }
    }
}

/// The slot a key selects: kind 0 time / 1 volume and the slot index, or `(-1, -1)`.
pub fn slot_for_key(key: i32) -> (i32, i32) {
    let mut r = (-1, -1);
    if key >= TIME_BASE_KEY && key < TIME_BASE_KEY + SLOTS_PER_KIND as i32 {
        r = (0, key - TIME_BASE_KEY);
    }
    if key >= VOLUME_BASE_KEY && key < VOLUME_BASE_KEY + SLOTS_PER_KIND as i32 {
        r = (1, key - VOLUME_BASE_KEY);
    }
    r
}

/// FL's editor MIDI handling (`0x848330`), without the engine: which slot each note selects, the
/// key-held stack and the notes that are held.
#[derive(Clone, Debug)]
pub struct MidiSlots {
    held: [bool; 4096],
    stacks: [SlotStack; 2],
}

impl Default for MidiSlots {
    fn default() -> Self {
        Self { held: [false; 4096], stacks: Default::default() }
    }
}

#[derive(Clone, Debug)]
struct SlotStack {
    items: [i32; SLOTS_PER_KIND + 1],
    count: usize,
}

impl Default for SlotStack {
    fn default() -> Self {
        Self { items: [0; SLOTS_PER_KIND + 1], count: 0 }
    }
}

impl SlotStack {
    fn contains(&self, v: i32) -> bool {
        self.items[..self.count].contains(&v)
    }

    fn push(&mut self, v: i32) {
        if self.count < self.items.len() {
            self.items[self.count] = v;
            self.count += 1;
        }
    }

    fn remove(&mut self, v: i32) {
        if let Some(i) = self.items[..self.count].iter().position(|&x| x == v) {
            self.items.copy_within(i + 1..self.count, i);
            self.count -= 1;
        }
    }
}

impl MidiSlots {
    /// A note on (velocity > 0) or off. Returns the `(kind, slot)` to select, or `(-1, -1)` when
    /// nothing changes. `current` = the slot each kind plays now; `key_held(kind, slot)` = that
    /// slot's Key-held switch.
    pub fn note(
        &mut self,
        on: bool,
        channel: i32,
        key: i32,
        current: [i32; 2],
        key_held: impl Fn(i32, i32) -> bool,
    ) -> (i32, i32) {
        let id = ((((channel & 15) << 8) | (key & 127)) & 0xfff) as usize;
        let (kind, slot) = slot_for_key(key);
        if on {
            self.held[id] = true;
            if kind < 0 {
                return (-1, -1);
            }
            let st = &mut self.stacks[kind as usize];
            if key_held(kind, slot) {
                if st.count == 0 {
                    st.push(current[kind as usize]);
                }
                if !st.contains(slot) {
                    st.push(slot);
                }
            }
            return (kind, slot);
        }
        if !self.held[id] {
            // a release FL never saw pressed is ignored
            return (-1, -1);
        }
        self.held[id] = false;
        if kind < 0 || !key_held(kind, slot) {
            return (-1, -1);
        }
        let st = &mut self.stacks[kind as usize];
        st.remove(slot);
        if st.count == 0 {
            return (-1, -1);
        }
        let back = st.items[st.count - 1];
        if st.count == 1 {
            st.count = 0;
        }
        (kind, back)
    }

    pub fn clear(&mut self) {
        self.held = [false; 4096];
        self.stacks = [SlotStack::default(), SlotStack::default()];
    }
}

// ---------------------------------------------------------------------------------------------------------------
// envelope points: normalisation to one 4-beat bar and per-point coefficients

fn insert_point(pts: &mut Vec<Point>, x: f64, y: f32) {
    let x = x.clamp(0.0, BAR_LENGTH);
    let n = pts.len();
    let mut idx = n;
    let mut before = 0.0;
    if n >= 1 {
        let mut cum = pts[0].dx;
        before = cum;
        for i in 1..n {
            let next = cum + pts[i].dx;
            if x < next {
                idx = i;
                before = cum;
                break;
            }
            cum = next;
            before = cum;
        }
    }
    let mut p = Point::default();
    let gap = (x - before) as f32;
    p.dx = (if 0.0f32 < gap { gap } else { 0.0f32 }) as f64;
    p.y = y;
    pts.insert(idx, p);
    if idx < n {
        pts[idx + 1].dx -= pts[idx].dx;
    }
}

fn wave_count(p: &Point) -> i32 {
    if p.curve_type < 3 || p.curve_type > 6 {
        return -1;
    }
    let v = 1.0 - (p.tension as f64).abs() * 0.6;
    let e = ((v as f32) as f64 * 1_000_001.0f64.ln()).exp();
    let mut n = (((e - 1.0) as f32) as f64 * 0.001).round_ties_even() as i32;
    if p.curve_type == 3 && 0.0f32 <= p.tension {
        n += 1;
    }
    n
}

fn tension_curve(k: f32, k_out: &mut f32, inv: &mut f32, ln_k: &mut f32) {
    *k_out = k;
    if k != 0.0 {
        *inv = (1.0 / (k as f64).abs()) as f32;
        *ln_k = ((k as f64).abs() + 1.0).ln() as f32;
    }
}

fn precompute(pts: &mut [Point]) {
    for i in 0..pts.len() {
        if pts[i].dx < 0.0 {
            pts[i].dx = 0.0;
        }
        if i == 0 {
            continue;
        }
        let bits = pts[i].tension.to_bits();
        pts[i].dir = if bits & 0x7fff_ffff == 0 {
            0
        } else if bits >> 31 != 0 {
            -1
        } else {
            1
        };
        let n = wave_count(&pts[i]);
        let sign = if pts[i].tension < 0.0 { -1.0f32 } else { 1.0f32 };
        let mut p = pts[i];
        match p.curve_type {
            0 | 1 => {
                let mag = (p.tension as f64).abs() as f32 as f64;
                let mut k = ((mag * 1_000_001.0f64.ln()).exp() - 1.0) as f32;
                let s: i32 = if (bits << 1) == 0 { 0 } else { 1 - 2 * (bits >> 31) as i32 };
                k *= s as f32;
                let (mut a, mut b, mut c) = (p.k14, p.k18, p.k1c);
                tension_curve(k, &mut a, &mut b, &mut c);
                p.k14 = a;
                p.k18 = b;
                p.k1c = c;
            }
            3 => {
                p.k1c = sign * 0.5;
                p.k14 = (n + 1) as f32;
                p.k18 = 1.0 / (p.k14 - sign);
            }
            4 => {
                p.k14 = (n + 1) as f32;
                p.k18 = 1.0 / p.k14;
            }
            5 => {
                p.k1c = sign * 0.5;
                p.k14 = ((n + 1) * 2) as f32;
                p.k18 = 6.28318548;
            }
            6 => {
                p.k14 = (n as f64 + 0.5) as f32;
                p.k18 = 6.28318548;
                if n == 0 && p.dir > 0 {
                    p.dir = 2;
                }
            }
            7 | 8 => p.k14 = p.tension,
            9 => p.k14 = (p.tension as f64).abs() as f32,
            11 | 12 => {
                let mut k = (p.tension as f64).abs() * 0.9;
                if k <= 1.52587890625e-05 {
                    k = 1.52587890625e-05;
                }
                let a = 1.0 - k;
                p.k14 = (1.0 - a * a * a) as f32;
                p.k18 = (1.0 - p.k14) / p.k14;
                p.k1c = p.k18;
                if p.dir > 0 {
                    p.k18 = -p.k18;
                    p.k1c = p.k18 - 1.0;
                }
                if p.curve_type == 12 {
                    p.k18 = (p.k18 as f64 * 0.5) as f32;
                    p.k1c = (p.k1c as f64 * 0.5) as f32;
                }
            }
            10 => {
                // "Smooth": a cubic Hermite segment whose end slopes come from the neighbouring
                // Smooth segments (FL's own preparation, the same law as flcurve::prepare_smooth).
                let mut before = SmoothSide::default();
                let mut after = SmoothSide::default();
                if i >= 1 && pts[i - 1].curve_type == 10 {
                    before.smooth = true;
                    before.dx = pts[i - 1].dx;
                    before.has_y = i >= 2;
                    before.y = if i >= 2 { pts[i - 2].y as f64 } else { 0.0 };
                }
                if i + 1 < pts.len() && pts[i + 1].curve_type == 10 {
                    after.smooth = true;
                    after.dx = pts[i + 1].dx;
                    after.y = pts[i + 1].y as f64;
                }
                let s = flcurve::prepare_smooth(
                    p.tension,
                    p.dx,
                    pts[i - 1].y as f64,
                    p.y as f64,
                    &before,
                    &after,
                );
                p.k14 = s.c0;
                p.k18 = s.c1;
                p.k1c = s.c2;
                if s.sign == 2 {
                    p.dir = 2;
                }
            }
            _ => {} // 2 hold
        }
        // types 0, 1, 7, 8, 9, 11, 12 with no tension: straight line
        if p.curve_type < 16 && ((0x1b83u32 >> p.curve_type) & 1) != 0 && p.tension == 0.0 {
            p.dir = 2;
        }
        pts[i] = p;
    }
}

fn normalise(pts: &mut Vec<Point>) {
    if pts.is_empty() {
        insert_point(pts, 0.0, 1.0);
    } else if 0.0 < pts[0].dx {
        let y = pts[0].y;
        insert_point(pts, 0.0, y);
    }
    let total: f64 = pts.iter().map(|p| p.dx).sum();
    if 0.0 < total {
        let f = BAR_LENGTH / total;
        if f != 1.0 {
            for p in pts.iter_mut() {
                p.dx *= f;
            }
        }
    } else {
        let y = pts.last().map(|p| p.y).unwrap_or(1.0);
        insert_point(pts, BAR_LENGTH, y);
    }
}

fn at_least_one(phase: f64) -> bool {
    (phase.to_bits() >> 32) as u32 > 0x3fef_ffff
}

/// The curve of the segment that arrives at `p`, at phase `ph` (0…1).
fn shape(p: &Point, ph: f64) -> f64 {
    if p.dir == 2 {
        return ph;
    }
    let first_half = ((ph.to_bits() >> 32) as u32) < 0x3fe0_0000;
    let k14 = p.k14 as f64;
    let k18 = p.k18 as f64;
    let k1c = p.k1c as f64;
    let k_bits = p.k14.to_bits();
    match p.curve_type {
        0 => {
            if k_bits == 0 {
                return ph;
            }
            if k_bits & 0x8000_0000 == 0 {
                1.0 - (((1.0 - ph) * k1c).exp() - 1.0) * k18
            } else {
                ((ph * k1c).exp() - 1.0) * k18
            }
        }
        1 => {
            let v;
            if first_half {
                if k_bits == 0 {
                    v = ph * 2.0;
                } else if k_bits & 0x8000_0000 == 0 {
                    v = 1.0 - (((1.0 - ph * 2.0) * k1c).exp() - 1.0) * k18;
                } else {
                    v = ((ph * 2.0 * k1c).exp() - 1.0) * k18;
                }
                v * 0.5
            } else {
                if k_bits == 0 {
                    v = (1.0 - ph) * 2.0;
                } else if k_bits & 0x8000_0000 == 0 {
                    v = 1.0 - (((1.0 - (1.0 - ph) * 2.0) * k1c).exp() - 1.0) * k18;
                } else {
                    v = (((1.0 - ph) * 2.0 * k1c).exp() - 1.0) * k18;
                }
                1.0 - v * 0.5
            }
        }
        3 => ((ph * k14 - k1c).round_ties_even() as f32 * p.k18) as f64,
        4 => {
            let mut v = ph * k14 - 0.5;
            let i = (v - 0.5).round_ties_even();
            v = (v - i) * 2.0 - 1.0;
            if p.dir < 0 {
                let a = 1.0 - v.abs();
                v = (1.0 - a * a * a) * if v.is_sign_negative() { -1.0 } else { 1.0 };
            } else {
                v = v * v * v;
            }
            (i + v * 0.5 + 1.0) * k18
        }
        5 => ((ph * k14 - k1c).round_ties_even() as i64 & 1) as f64,
        6 => {
            if p.dir < 0 {
                (((ph * k14 + 0.75) * k18).sin() + 1.0) * 0.5
            } else {
                let v = ph * k14 - 0.5;
                let i = (v - 0.5).round_ties_even();
                ((v - i) * 2.0 - 1.0).abs()
            }
        }
        7 => {
            let c = if p.dir > 0 { 1.0 - ph } else { ph };
            let c3 = c * c * c;
            ph - (c3 * c3 - c) * k14
        }
        8 => {
            if first_half {
                let h = ph * 2.0;
                let c = if p.dir > 0 { 1.0 - h } else { h };
                let c3 = c * c * c;
                (h - (c3 * c3 - c) * k14) * 0.5
            } else {
                let h = (1.0 - ph) * 2.0;
                let c = if p.dir > 0 { 1.0 - h } else { h };
                let c3 = c * c * c;
                1.0 - (h - (c3 * c3 - c) * k14) * 0.5
            }
        }
        9 => {
            let q = ph * 1.57079637f64;
            let c = if p.dir < 1 { 1.0 - q.cos() } else { q.sin() };
            ph - (ph - c) * k14
        }
        10 => {
            let x2 = ph * ph;
            let x1 = ph - 1.0;
            ph + ((((x2 * 3.0 - x2 * 2.0 * ph) + x2 * x1 * k14) + ph * x1 * x1 * k18) - ph) * k1c
        }
        11 => {
            if p.dir < 1 {
                k18 / (1.0 - k14 * ph) - k1c
            } else {
                k18 / (1.0 - k14 * (1.0 - ph)) - k1c
            }
        }
        12 => {
            if first_half {
                if p.dir < 1 {
                    k18 / (1.0 - k14 * ph * 2.0) - k1c
                } else {
                    k18 / (1.0 - k14 * (1.0 - ph * 2.0)) - k1c
                }
            } else {
                let h = (1.0 - ph) * 2.0;
                if p.dir < 1 {
                    (1.0 - k18 / (1.0 - k14 * h)) + k1c
                } else {
                    (1.0 - k18 / (1.0 - k14 * (1.0 - h))) + k1c
                }
            }
        }
        _ => 0.0, // 2 = hold (and the undecoded ones)
    }
}

/// The plugin's envelope player (one per slot kind): loops over the bar, `adv` beats per step.
#[derive(Clone, Copy, Debug, Default)]
struct Player {
    idx: usize,
    phase: f64,
    rate: f64,
    start: f64,
    delta: f64,
}

impl Player {
    fn reset(&mut self, p: &[Point]) {
        self.idx = 0;
        if p[0].dx == 0.0 {
            self.rate = 1.0;
            self.phase = 1.0;
        } else {
            self.rate = 1.0 / p[0].dx;
            self.phase = 0.0;
        }
        self.start = p[0].y as f64;
        self.delta = 0.0;
    }

    fn step(&mut self, p: &[Point], inc: &mut f64, adv: f64) -> f64 {
        self.phase += *inc;
        while at_least_one(self.phase) {
            if self.rate == 0.0 {
                self.phase = adv;
            } else {
                self.phase = (self.phase - 1.0) / self.rate;
            }
            self.start = p[self.idx].y as f64;
            self.idx = if self.idx < p.len() - 1 { self.idx + 1 } else { 0 };
            self.delta = p[self.idx].y as f64 - self.start;
            let d = p[self.idx].dx;
            if d <= 0.0 {
                self.rate = 1.0;
                self.phase += 1.0;
            } else {
                self.rate = 1.0 / d;
                self.phase *= self.rate;
            }
            *inc = adv * self.rate;
        }
        self.start + shape(&p[self.idx], self.phase) * self.delta
    }

    fn render(&mut self, p: &[Point], out: &mut [f64], n: usize, adv: f64) {
        let mut inc = adv * self.rate;
        for i in 0..n {
            out[i] = self.step(p, &mut inc, adv);
        }
    }

    fn render_f32(&mut self, p: &[Point], out: &mut [f32], n: usize, adv: f64) {
        let mut inc = adv * self.rate;
        for i in 0..n {
            out[i] = self.step(p, &mut inc, adv) as f32;
        }
    }

    fn advance(&mut self, p: &[Point], adv: f64) {
        let mut inc = adv * self.rate;
        self.step(p, &mut inc, adv);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// state

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn f32_at(d: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn f64_at(d: &[u8], at: usize) -> f64 {
    f64::from_le_bytes(d[at..at + 8].try_into().unwrap())
}

/// FL's state (0xD5) → parsed slots; `None` when it is not a Gross Beat state this engine reads.
pub fn parse_state(d: &[u8]) -> Option<State> {
    if d.len() < 8 {
        return None;
    }
    let mut v = i32_at(d, 0);
    if v >= 0x90004 {
        return None;
    }
    if v > 0xffff {
        v = ((v as u32) >> 16) as i32;
    }
    let mut s = State { version: v, ..State::default() };
    s.params = [0, 0, 256, 256, 1765, 5000, 0, 0, 0x10000];
    s.options = [0, 0, 0, 0, 0, 0, 0, 1, 1];
    let mut pos = 4usize;
    let param_bytes = if v < 2 { 0x20 } else { 0x24 };
    if pos + param_bytes > d.len() {
        return None;
    }
    for i in 0..param_bytes / 4 {
        s.params[i] = i32_at(d, pos + 4 * i);
    }
    pos += param_bytes;
    let mut nopt = if v < 3 { 8 } else { 9 };
    if v < 5 {
        nopt -= 1;
    }
    if pos + nopt > d.len() {
        return None;
    }
    for i in 0..nopt {
        s.options[i] = d[pos + i];
    }
    pos += nopt;

    for k in 0..2 * SLOTS_PER_KIND {
        let slot = &mut s.slots[k];
        if pos >= d.len() {
            return None;
        }
        let mut len = d[pos] as usize;
        pos += 1;
        if len == 0xff {
            if pos + 4 > d.len() {
                return None;
            }
            len = i32_at(d, pos) as u32 as usize;
            pos += 4;
        }
        if pos + len + 15 + 12 > d.len() {
            return None;
        }
        slot.name = String::from_utf8_lossy(&d[pos..pos + len]).into_owned();
        pos += len;
        if v < 4 && slot.name == format!("Slot {}", k % SLOTS_PER_KIND + 1) {
            slot.name.clear();
        }
        slot.trigger_sync = i32_at(d, pos);
        slot.position_sync = i32_at(d, pos + 4);
        slot.hold = i32_at(d, pos + 8);
        slot.link = d[pos + 12] != 0;
        slot.key_held = d[pos + 13] != 0;
        slot.one_shot = d[pos + 14] != 0;
        pos += 15;
        // envelope stream: kind (3 = map), version, point count, points, five integers
        let kind = i32_at(d, pos);
        if kind != 3 {
            return None;
        }
        let ev = i32_at(d, pos + 4);
        pos += 8;
        if ev >= 4 {
            return None; // the plugin skips such a stream entirely (never written by FL)
        }
        let n = i32_at(d, pos);
        pos += 4;
        let point_bytes = (if ev < 2 { 8 } else { 16 }) + (if ev < 1 { 4 } else { 8 });
        if n < 0 || n > 100000 || pos + n as usize * point_bytes + 20 > d.len() {
            return None;
        }
        slot.points = vec![Point::default(); n as usize];
        for p in slot.points.iter_mut() {
            if ev < 2 {
                p.dx = f32_at(d, pos) as f64;
                p.y = f32_at(d, pos + 4);
                pos += 8;
            } else {
                p.dx = f64_at(d, pos);
                p.y = f64_at(d, pos + 8) as f32;
                pos += 16;
            }
            p.tension = f32_at(d, pos);
            if ev >= 1 {
                p.curve_type = d[pos + 4];
            }
            pos += if ev < 1 { 4 } else { 8 };
            if !p.dx.is_finite() {
                p.dx = 0.0;
            }
            if p.y.is_nan() {
                p.y = 1.0;
            }
        }
        pos += 20;
        normalise(&mut slot.points);
        precompute(&mut slot.points);
        slot.flat = flat_of(&slot.points);
    }
    // "Trigger slots from MIDI notes" — on for states before version 9, else the byte after the slots
    s.midi_trigger = true;
    if v > 8 && pos < d.len() {
        s.midi_trigger = d[pos] != 0;
    }
    Some(s)
}

fn flat_of(points: &[Point]) -> bool {
    let mut flat = true;
    for p in points {
        if p.y.to_bits() != points[0].y.to_bits() {
            flat = false;
        }
    }
    if points[0].y as f64 != 1.0 {
        flat = false;
    }
    flat
}

pub fn pack(fl_state: &[u8], ppq: i32) -> Vec<u8> {
    let mut out = vec![b'L', b'X', b'G', b'B', 1, 0, 0, 0, 0, 0, 0, 0];
    out[8..12].copy_from_slice(&ppq.to_le_bytes());
    out.extend_from_slice(fl_state);
    out
}

pub fn unpack(container: &[u8]) -> Option<(Vec<u8>, i32)> {
    if container.len() < 12 || &container[0..4] != b"LXGB" || container[4] != 1 {
        return None;
    }
    let mut ppq = i32_at(container, 8);
    if ppq <= 0 {
        ppq = 96;
    }
    Some((container[12..].to_vec(), ppq))
}

pub fn set_ppq(container: &mut [u8], ppq: i32) {
    if container.len() >= 12 && &container[0..4] == b"LXGB" && ppq > 0 {
        container[8..12].copy_from_slice(&ppq.to_le_bytes());
    }
}

// ---------------------------------------------------------------------------------------------------------------
// writing, defaults and point editing

fn put_i32(b: &mut Vec<u8>, v: i32) {
    b.extend_from_slice(&v.to_le_bytes());
}

fn put_f32(b: &mut Vec<u8>, v: f32) {
    b.extend_from_slice(&v.to_le_bytes());
}

fn put_f64(b: &mut Vec<u8>, v: f64) {
    b.extend_from_slice(&v.to_le_bytes());
}

fn finish_slot(slot: &mut Slot) {
    if slot.points.is_empty() {
        slot.points = vec![
            Point { dx: 0.0, y: 1.0, curve_type: 2, ..Point::default() },
            Point { dx: BAR_LENGTH, y: 1.0, curve_type: 2, ..Point::default() },
        ];
    }
    normalise(&mut slot.points);
    precompute(&mut slot.points);
    slot.flat = flat_of(&slot.points);
}

/// The state written back in FL's own layout (version 8, or 9 with the MIDI byte).
pub fn write_state(st: &State) -> Vec<u8> {
    let mut b = Vec::with_capacity(72 * 96);
    // version 8 in the high half, as FL's demo projects; version 9 when the state came as version 9
    // or has "Trigger slots from MIDI notes" off, which only version 9 can say.
    let v9 = st.version >= 9 || !st.midi_trigger;
    put_i32(&mut b, if v9 { 0x00090003 } else { 0x00080003 });
    for &v in &st.params {
        put_i32(&mut b, v);
    }
    b.extend_from_slice(&st.options);
    for slot in &st.slots {
        let len = slot.name.len();
        if len < 0xff {
            b.push(len as u8);
        } else {
            b.push(0xff);
            put_i32(&mut b, len as i32);
        }
        b.extend_from_slice(slot.name.as_bytes());
        put_i32(&mut b, slot.trigger_sync);
        put_i32(&mut b, slot.position_sync);
        put_i32(&mut b, slot.hold);
        b.push(slot.link as u8);
        b.push(slot.key_held as u8);
        b.push(slot.one_shot as u8);
        // TCustomMEnvelope "map" stream, version 3: Δx, level, tension, curve type, two zero bytes,
        // direction cache
        put_i32(&mut b, 3);
        put_i32(&mut b, 3);
        put_i32(&mut b, slot.points.len() as i32);
        for p in &slot.points {
            put_f64(&mut b, p.dx);
            put_f64(&mut b, p.y as f64);
            put_f32(&mut b, p.tension);
            b.push(p.curve_type);
            b.push(0);
            b.push(0);
            b.push(p.dir as u8);
        }
        put_i32(&mut b, 0); // flags, then no sustain / loop points
        for _ in 0..4 {
            put_i32(&mut b, -1);
        }
    }
    if v9 {
        b.push(st.midi_trigger as u8);
    }
    b
}

/// A new FL instance before its default preset loads: every slot unnamed, sync on 4 beats, a flat
/// bar of two hold points at level 1.
pub fn empty_state() -> State {
    let mut s = State { version: 9, midi_trigger: false, ..State::default() };
    s.params = [0, 0, 256, 256, 1765, 5000, 0, 0, 0x10000];
    s.options = [0, 0, 0, 0, 0, 0, 1, 1, 1];
    for slot in &mut s.slots {
        slot.trigger_sync = 5;
        slot.position_sync = 5;
        slot.points.clear();
        finish_slot(slot);
    }
    s
}

// a slot drawn as LYNX's own steps and lines (x in beats)
struct Shape {
    pts: Vec<EditPoint>,
}

impl Shape {
    fn new(y0: f32) -> Self {
        Self { pts: vec![EditPoint { x: 0.0, y: y0, tension: 0.0, curve_type: 2 }] }
    }

    fn step(mut self, x: f64, y: f32) -> Self {
        self.pts.push(EditPoint { x, y, tension: 0.0, curve_type: 2 });
        self
    }

    fn line(mut self, x: f64, y: f32, tension: f32) -> Self {
        self.pts.push(EditPoint { x, y, tension, curve_type: 0 });
        self
    }

    fn line_t(self, x: f64, y: f32) -> Self {
        self.line(x, y, 0.0)
    }
}

/// Time travel: a delay of d beats behind the present is level 1 − d/8 (level 0 = two bars back).
fn delay_level(beats: f64) -> f32 {
    (1.0 - beats / 8.0) as f32
}

/// Every `period` beats the first `cell` beats of the period play again.
fn stutter(period: f64, cell: f64) -> Shape {
    let mut s = Shape::new(1.0);
    let mut start = 0.0;
    while start < BAR_BEATS - 1.0e-9 {
        let mut c = cell;
        while c < period - 1.0e-9 {
            s = s.step(start + c, delay_level(c));
            c += cell;
        }
        s = s.step(start + period, 1.0);
        start += period;
    }
    s
}

/// A gate: in every period the sound plays during `open` of it (from the period's start, or after `shift`).
fn gate(period: f64, open: f64, shift: f64) -> Shape {
    let mut s = Shape::new(if shift > 0.0 { 0.0 } else { 1.0 });
    let mut start = 0.0;
    while start < BAR_BEATS - 1.0e-9 {
        if shift > 0.0 {
            s = s.step(start + shift, 1.0);
            if shift + open < period - 1.0e-9 {
                s = s.step(start + shift + open, 0.0);
            }
            s = s.step(start + period, 0.0);
        } else {
            s = s.step(start + open, 0.0);
            s = s.step(start + period, 1.0);
        }
        start += period;
    }
    s
}

/// Sixteen steps of a bar, on/off.
fn pattern(bits: &[u8; 16]) -> Shape {
    let mut s = Shape::new(if bits[0] == b'1' { 1.0 } else { 0.0 });
    for i in 1..=16 {
        let on = if i < 16 { bits[i] == b'1' } else { bits[0] == b'1' };
        s = s.step(i as f64 * 0.25, if on { 1.0 } else { 0.0 });
    }
    s
}

fn pat(bits: &str) -> Shape {
    let b: &[u8; 16] = bits.as_bytes().try_into().unwrap();
    pattern(b)
}

fn fill(slot: &mut Slot, name: &str, shape: Shape) {
    slot.name = name.to_string();
    set_points(slot, &shape.pts);
}

/// LYNX's own factory bank: empty slot 1 on both sides, then time and volume slots made for LYNX.
pub fn factory_state() -> State {
    let mut s = empty_state();
    let mut fill_at = |i: usize, name: &str, sh: Shape| fill(&mut s.slots[i], name, sh);

    fill_at(1, "Repeat 1/2 beat", stutter(1.0, 0.5));
    fill_at(2, "Repeat 1/4 beat", stutter(0.5, 0.25));
    fill_at(3, "Stutter 1/8", stutter(1.0, 0.125));
    fill_at(4, "Stutter 1/16", stutter(0.5, 0.0625));
    fill_at(5, "Stutter triplet", stutter(1.0, 1.0 / 3.0));
    {
        let mut roll = Shape::new(1.0);
        let mut c = 0.25;
        while c < 1.0 - 1.0e-9 {
            roll = roll.step(2.0 + c, delay_level(c));
            c += 0.25;
        }
        roll = roll.step(3.0, 1.0);
        c = 0.0625;
        while c < 1.0 - 1.0e-9 {
            roll = roll.step(3.0 + c, delay_level(c));
            c += 0.0625;
        }
        roll = roll.step(4.0, 1.0);
        fill_at(6, "Build-up roll", roll);
    }
    fill_at(7, "Half speed", Shape::new(1.0).line_t(4.0, delay_level(2.0)));
    fill_at(8, "Half speed 2 beats", Shape::new(1.0).line_t(2.0, delay_level(1.0)).step(2.0, 1.0).line_t(4.0, delay_level(1.0)));
    {
        let mut stop = Shape::new(1.0);
        for i in 1..=16 {
            let t = i as f64 * 0.25;
            stop = stop.line(t, delay_level(t * t / 8.0), 0.0);
        }
        fill_at(9, "Tape stop", stop);
    }
    {
        let mut stop = Shape::new(1.0);
        stop = stop.step(3.0, 1.0);
        for i in 1..=8 {
            let u = i as f64 * 0.125;
            stop = stop.line(3.0 + u, delay_level(u * u / 2.0), 0.0);
        }
        fill_at(10, "Tape stop last beat", stop);
    }
    {
        let mut rev = Shape::new(1.0);
        for b in 0..4 {
            rev = rev.line(b as f64 + 1.0, delay_level(2.0), 0.0).step(b as f64 + 1.0, 1.0);
        }
        fill_at(11, "Reverse beats", rev);
    }
    fill_at(12, "Reverse 2 beats", Shape::new(1.0).line_t(2.0, delay_level(4.0)).step(2.0, 1.0).line_t(4.0, delay_level(4.0)).step(4.0, 1.0));
    fill_at(13, "Reverse last beat", Shape::new(1.0).step(3.0, 1.0).line_t(4.0, delay_level(2.0)).step(4.0, 1.0));
    {
        let mut scratch = Shape::new(1.0);
        for b in 0..4 {
            scratch = scratch.line(b as f64 + 0.5, delay_level(1.0), 0.25).line(b as f64 + 1.0, 1.0, -0.25);
        }
        fill_at(14, "Scratch", scratch);
    }
    fill_at(15, "Echo beat 1", Shape::new(1.0).step(1.0, delay_level(1.0)).step(2.0, 1.0).step(4.0, 1.0));
    fill_at(16, "Repeat half bar", Shape::new(1.0).step(2.0, delay_level(2.0)).step(4.0, 1.0));
    fill_at(17, "Repeat 1 beat", Shape::new(1.0).step(1.0, delay_level(1.0)).step(2.0, delay_level(2.0)).step(3.0, delay_level(3.0)).step(4.0, 1.0));
    {
        let mut brake = Shape::new(1.0);
        brake = brake.step(2.0, 1.0);
        for i in 1..=16 {
            let u = i as f64 * 0.125;
            brake = brake.line(2.0 + u, delay_level(u * u / 4.0), 0.0);
        }
        fill_at(18, "Vinyl brake", brake);
    }
    fill_at(19, "Spin back", Shape::new(1.0).step(3.0, 1.0).line(4.0, delay_level(4.0), 0.2).step(4.0, 1.0));
    {
        let mut start = Shape::new(1.0);
        for i in 1..=8 {
            let u = i as f64 * 0.125;
            start = start.line(u, delay_level(u - u * u / 2.0), 0.0);
        }
        start = start.step(4.0, 1.0);
        fill_at(20, "Tape start", start);
    }
    fill_at(21, "Repeat 3-3-2", Shape::new(1.0).step(1.5, delay_level(1.5)).step(3.0, delay_level(3.0)).step(4.0, 1.0));
    {
        let mut wobble = Shape::new(1.0);
        for i in 1..=32 {
            let x = i as f64 * 0.125;
            wobble = wobble.line(x, delay_level(0.015 * (1.0 - (6.283185307179586 * x / 2.0).cos())), 0.0);
        }
        fill_at(22, "Lo-fi wobble", wobble);
    }
    {
        let mut mix = Shape::new(1.0);
        let mut c = 0.125;
        while c < 1.0 - 1.0e-9 {
            mix = mix.step(2.0 + c, delay_level(c));
            c += 0.125;
        }
        mix = mix.step(3.0, 1.0).line_t(4.0, delay_level(2.0)).step(4.0, 1.0);
        fill_at(23, "Stutter into reverse", mix);
    }
    {
        let mut roll = Shape::new(1.0);
        roll = roll.step(3.0, 1.0);
        for k in 1..12 {
            roll = roll.step(3.0 + k as f64 / 12.0, delay_level(k as f64 / 12.0));
        }
        roll = roll.step(4.0, 1.0);
        fill_at(24, "Triplet roll", roll);
    }
    fill_at(25, "Half speed last beat", Shape::new(1.0).step(3.0, 1.0).line_t(4.0, delay_level(0.5)).step(4.0, 1.0));

    fill_at(SLOTS_PER_KIND + 1, "Gate 1 beat", gate(1.0, 0.5, 0.0));
    fill_at(SLOTS_PER_KIND + 2, "Gate 1/2 beat", gate(0.5, 0.25, 0.0));
    fill_at(SLOTS_PER_KIND + 3, "Gate 1/4 beat", gate(0.25, 0.125, 0.0));
    fill_at(SLOTS_PER_KIND + 4, "Gate 1/8 beat", gate(0.125, 0.0625, 0.0));
    fill_at(SLOTS_PER_KIND + 5, "Gate triplet", gate(1.0 / 3.0, 1.0 / 6.0, 0.0));
    fill_at(SLOTS_PER_KIND + 6, "Off-beat", gate(1.0, 0.5, 0.5));
    fill_at(SLOTS_PER_KIND + 7, "Swing gate", gate(1.0, 2.0 / 3.0, 0.0));
    fill_at(SLOTS_PER_KIND + 8, "Dotted gate", gate(0.75, 0.375, 0.0));
    {
        let mut pump = Shape::new(0.0);
        for b in 0..4 {
            pump = pump.line(b as f64 + 0.75, 1.0, 0.35).step(b as f64 + 1.0, 0.0);
        }
        fill_at(SLOTS_PER_KIND + 9, "Pump", pump);
    }
    {
        let mut pump = Shape::new(0.0);
        for h in 0..8 {
            pump = pump.line(h as f64 * 0.5 + 0.375, 1.0, 0.35).step(h as f64 * 0.5 + 0.5, 0.0);
        }
        fill_at(SLOTS_PER_KIND + 10, "Pump 1/2 beat", pump);
    }
    fill_at(SLOTS_PER_KIND + 11, "Trance gate A", pat("1101101101101011"));
    fill_at(SLOTS_PER_KIND + 12, "Trance gate B", pat("1011011010110110"));
    fill_at(SLOTS_PER_KIND + 13, "Trance gate C", pat("1110111011101010"));
    fill_at(SLOTS_PER_KIND + 14, "Fade in", Shape::new(0.0).line(4.0, 1.0, -0.3).step(4.0, 0.0));
    fill_at(SLOTS_PER_KIND + 15, "Fade out", Shape::new(1.0).line(4.0, 0.0, 0.3).step(4.0, 1.0));
    fill_at(SLOTS_PER_KIND + 16, "Dip and back", Shape::new(1.0).line_t(2.0, 0.0).line_t(4.0, 1.0));
    {
        let mut trem = Shape::new(1.0);
        let mut fast = Shape::new(1.0);
        for i in 0..8 {
            trem = trem.line(i as f64 * 0.5 + 0.25, 0.35, 0.4).line(i as f64 * 0.5 + 0.5, 1.0, -0.4);
        }
        for i in 0..16 {
            fast = fast.line(i as f64 * 0.25 + 0.125, 0.35, 0.4).line(i as f64 * 0.25 + 0.25, 1.0, -0.4);
        }
        fill_at(SLOTS_PER_KIND + 17, "Tremolo", trem);
        fill_at(SLOTS_PER_KIND + 18, "Tremolo fast", fast);
    }
    {
        let mut build = Shape::new(1.0);
        for b in 0..4 {
            let period = 0.5 / (1 << b) as f64;
            let mut start = b as f64;
            while start < b as f64 + 1.0 - 1.0e-9 {
                build = build.step(start + period * 0.5, 0.0).step(start + period, 1.0);
                start += period;
            }
        }
        fill_at(SLOTS_PER_KIND + 19, "Build-up gate", build);
    }
    fill_at(SLOTS_PER_KIND + 20, "Stutter first beat", Shape::new(1.0).step(0.125, 0.0).step(0.25, 1.0).step(0.375, 0.0).step(0.5, 1.0).step(0.625, 0.0).step(0.75, 1.0).step(0.875, 0.0).step(1.0, 1.0).step(4.0, 1.0));
    fill_at(SLOTS_PER_KIND + 21, "Mute last 2 beats", Shape::new(1.0).step(2.0, 0.0).step(4.0, 1.0));
    fill_at(SLOTS_PER_KIND + 22, "Mute", Shape::new(0.0).step(4.0, 0.0));
    {
        let mut hard = Shape::new(0.0);
        let mut soft = Shape::new(0.3);
        let mut half = Shape::new(0.0);
        for b in 0..4 {
            hard = hard.line(b as f64 + 0.3, 1.0, 0.45).step(b as f64 + 1.0, 0.0);
            soft = soft.line(b as f64 + 0.7, 1.0, 0.3).step(b as f64 + 1.0, 0.3);
        }
        for h in 0..8 {
            half = half.line(h as f64 * 0.5 + 0.2, 1.0, 0.45).step(h as f64 * 0.5 + 0.5, 0.0);
        }
        fill_at(SLOTS_PER_KIND + 23, "Sidechain hard", hard);
        fill_at(SLOTS_PER_KIND + 24, "Sidechain soft", soft);
        fill_at(SLOTS_PER_KIND + 25, "Sidechain 1/2 beat", half);
    }
    fill_at(SLOTS_PER_KIND + 26, "Gate 3-3-2", pat("1101101011011010"));
    {
        let mut swell = Shape::new(0.05);
        let mut slow = Shape::new(0.0);
        for b in 0..4 {
            swell = swell.line(b as f64 + 1.0, 1.0, -0.45).step(b as f64 + 1.0, 0.05);
        }
        slow = slow.line(2.0, 1.0, -0.4).step(2.0, 0.0).line(4.0, 1.0, -0.4).step(4.0, 0.0);
        fill_at(SLOTS_PER_KIND + 27, "Reverse swell", swell);
        fill_at(SLOTS_PER_KIND + 28, "Half-bar swell", slow);
    }
    fill_at(SLOTS_PER_KIND + 29, "Mute last beat", Shape::new(1.0).step(3.0, 0.0).step(4.0, 1.0));
    fill_at(SLOTS_PER_KIND + 30, "Stutter gate 1/16", gate(0.0625, 0.03125, 0.0));
    // LYNX's bank stands in for FL's Default preset; kept as the version-8 bytes it always had
    s.version = 8;
    s.midi_trigger = true;
    s
}

pub fn factory_container() -> Vec<u8> {
    pack(&write_state(&factory_state()), 96)
}

/// The state of a container to show and edit: the saved one, else (empty or unreadable) the factory bank.
pub fn editable_state(container: &[u8], ppq: Option<&mut i32>) -> State {
    if let Some((fl, q)) = unpack(container) {
        if let Some(s) = parse_state(&fl) {
            if let Some(p) = ppq {
                *p = q;
            }
            return s;
        }
    }
    if let Some(p) = ppq {
        *p = 96;
    }
    factory_state()
}

/// `state` written back into a container (keeps the container's PPQ, 96 for a new one).
pub fn with_state(container: &[u8], state: &State) -> Vec<u8> {
    let q = match unpack(container) {
        Some((_, q)) => q,
        None => 96,
    };
    pack(&write_state(state), q)
}

// ---------------------------------------------------------------------------------------------------------------
// point editing (FL's MEnvEditor on a slot: x in beats 0…4, level 0…1)

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditPoint {
    pub x: f64,
    pub y: f32,
    pub tension: f32,
    /// FL's curve type of the segment that ends at the point (Gross Beat adds hold points).
    pub curve_type: u8,
}

pub fn edit_points(slot: &Slot) -> Vec<EditPoint> {
    let mut out = Vec::new();
    let mut x = 0.0;
    for p in &slot.points {
        x += p.dx;
        out.push(EditPoint { x: x.clamp(0.0, BAR_LENGTH), y: p.y, tension: p.tension, curve_type: p.curve_type });
    }
    out
}

/// Replaces the slot's points: x kept in order inside 0…4, the first at 0 and the last at 4.
pub fn set_points(slot: &mut Slot, points: &[EditPoint]) {
    slot.points.clear();
    let mut prev = 0.0;
    for (i, ep) in points.iter().enumerate() {
        let mut x = ep.x.clamp(prev, BAR_LENGTH);
        if i == 0 {
            x = 0.0;
        }
        if i + 1 == points.len() && points.len() > 1 {
            x = BAR_LENGTH;
        }
        let mut p = Point::default();
        p.dx = x - prev;
        p.y = ep.y.clamp(0.0, 1.0);
        p.tension = ep.tension.clamp(-1.0, 1.0);
        p.curve_type = ep.curve_type;
        slot.points.push(p);
        prev = x;
    }
    // the Δx add up to exactly one bar, so loading normalises nothing
    if slot.points.len() > 1 {
        for _ in 0..4 {
            let total: f64 = slot.points.iter().map(|p| p.dx).sum();
            if total == BAR_LENGTH {
                break;
            }
            let last = slot.points.last_mut().unwrap();
            last.dx = (last.dx + (BAR_LENGTH - total)).max(0.0);
        }
    }
    finish_slot(slot);
}

/// A point at `x` (after the points at or before x); its index.
pub fn add_point(points: &mut Vec<EditPoint>, x: f64, y: f32, curve_type: u8, tension: f32) -> usize {
    let x = x.clamp(0.0, BAR_LENGTH);
    let mut at = points.len();
    for i in 1..points.len() {
        if x < points[i].x || i + 1 == points.len() {
            at = i;
            break;
        }
    }
    if points.is_empty() {
        at = 0;
    }
    points.insert(at, EditPoint { x, y: y.clamp(0.0, 1.0), tension, curve_type });
    at
}

/// FL keeps the first point and at least two points; the last one is the end of the bar.
pub fn remove_point(points: &mut Vec<EditPoint>, index: usize) -> bool {
    if index == 0 || index + 1 >= points.len() || points.len() <= 2 {
        return false;
    }
    points.remove(index);
    true
}

/// Moves a point between its neighbours (the first and the last only up and down).
pub fn move_point(points: &mut [EditPoint], index: usize, x: f64, y: f32) {
    if index >= points.len() {
        return;
    }
    points[index].y = y.clamp(0.0, 1.0);
    if index == 0 || index + 1 == points.len() {
        return;
    }
    points[index].x = x.clamp(points[index - 1].x, points[index + 1].x);
}

/// FL's "Slide remaining points": the point moves and every later point but the bar's end moves by the same time.
pub fn slide_point(points: &mut [EditPoint], index: usize, x: f64, y: f32) {
    if index >= points.len() {
        return;
    }
    points[index].y = y.clamp(0.0, 1.0);
    if index == 0 || index + 1 == points.len() {
        return;
    }
    let end = points.last().unwrap().x;
    let from = points[index].x;
    points[index].x = x.clamp(points[index - 1].x, end);
    let dx = points[index].x - from;
    let mut prev = points[index].x;
    for i in index + 1..points.len() - 1 {
        points[i].x = (points[i].x + dx).clamp(prev, end);
        prev = points[i].x;
    }
}

/// FL's Step editing: a flat hold at `y` from x0 to x1 (the points strictly inside are replaced).
pub fn step_draw(points: &mut Vec<EditPoint>, x0: f64, x1: f64, y: f32) {
    if points.len() < 2 {
        return;
    }
    let x0 = x0.clamp(0.0, BAR_LENGTH);
    let x1 = x1.clamp(x0, BAR_LENGTH);
    let y = y.clamp(0.0, 1.0);
    // the old level where the step ends
    let mut old = Slot::default();
    set_points(&mut old, points);
    let after = level_at(&old, x1);
    const EPS: f64 = 1.0e-9;
    // the points strictly inside the step go (the first and the last stay, moved in level only)
    let mut out: Vec<EditPoint> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let edge = i == 0 || i + 1 == points.len();
        if !edge && p.x > x0 - EPS && p.x < x1 - EPS {
            continue;
        }
        out.push(*p);
    }
    if x0 <= EPS {
        out.first_mut().unwrap().y = y;
    } else {
        add_point(&mut out, x0, y, 2, 0.0);
    }
    let end_has_point = out.iter().any(|p| (p.x - x1).abs() < EPS);
    if !end_has_point && x1 < BAR_LENGTH - EPS {
        add_point(&mut out, x1, after, 2, 0.0);
    }
    if x1 >= BAR_LENGTH - EPS {
        out.last_mut().unwrap().y = y;
    }
    *points = out;
}

/// The slot's level at `beat` (0…4) as the engine plays it.
pub fn level_at(slot: &Slot, beat: f64) -> f32 {
    if slot.points.is_empty() {
        return 1.0;
    }
    let mut player = Player::default();
    player.reset(&slot.points);
    let mut inc = beat.clamp(0.0, BAR_LENGTH) * player.rate;
    player.step(&slot.points, &mut inc, beat) as f32
}

/// `n` levels over the bar (for drawing).
pub fn render_slot(slot: &Slot, n: usize) -> Vec<f32> {
    let mut out = vec![1.0f32; n];
    if slot.points.is_empty() || n == 0 {
        return out;
    }
    let mut player = Player::default();
    player.reset(&slot.points);
    let adv = BAR_LENGTH / n as f64;
    out[0] = player.start as f32;
    let mut inc = 0.0;
    out[0] = player.step(&slot.points, &mut inc, adv) as f32;
    inc = adv * player.rate;
    for i in 1..n {
        out[i] = player.step(&slot.points, &mut inc, adv) as f32;
    }
    out
}

/// FL's snap selector (off, 1/16, 1/12, 1/8, 1/6, 1/4, 1/3 beat): the step in beats (0 = off).
pub fn snap_step(selector: i32) -> f64 {
    const PER: [i32; 7] = [0, 16, 12, 8, 6, 4, 3];
    if selector > 0 && selector < 7 {
        1.0 / PER[selector as usize] as f64
    } else {
        0.0
    }
}

const RAW_MIN: [i32; PARAM_COUNT] = [0, 0, 0, 0, 0, 0, -256, 0, 0];
const RAW_MAX: [i32; PARAM_COUNT] = [35, 35, 256, 256, 10000, 10000, 256, 1, 65536];

pub fn param_from_raw(index: usize, raw: i32) -> f32 {
    if index >= PARAM_COUNT {
        return 0.0;
    }
    let (lo, hi) = (RAW_MIN[index], RAW_MAX[index]);
    let v = (raw.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
    if index == SCRATCH_PARAM {
        1.0 - v
    } else {
        v
    }
}

pub fn raw_from_param(index: usize, value: f32) -> i32 {
    if index >= PARAM_COUNT {
        return 0;
    }
    let (lo, hi) = (RAW_MIN[index], RAW_MAX[index]);
    let mut v = (value as f64).clamp(0.0, 1.0);
    if index == SCRATCH_PARAM {
        v = 1.0 - v;
    }
    lo + (v * (hi - lo) as f64).round() as i32
}

/// Names of the 36 time (volume = false) or volume slots of a container, for the UI.
pub fn slot_names(container: &[u8], volume: bool) -> Vec<String> {
    if !container.is_empty() {
        match unpack(container) {
            Some((fl, _)) if parse_state(&fl).is_some() => {}
            _ => return Vec::new(),
        }
    }
    let s = editable_state(container, None); // an empty container shows LYNX's factory slots
    (0..SLOTS_PER_KIND)
        .map(|i| s.slots[if volume { SLOTS_PER_KIND } else { 0 } + i].name.clone())
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------
// FL's envelope state files, Prepare for smooth editing, the point clipboard

/// FL's "Envelope state file (*.fnv)" (TCustomMEnvelope "map" stream); `None` when it is not such a stream.
pub fn read_envelope_file(d: &[u8]) -> Option<Vec<EditPoint>> {
    if d.len() < 12 || i32_at(d, 0) != 3 {
        return None;
    }
    let ev = i32_at(d, 4);
    let n = i32_at(d, 8);
    if ev < 0 || ev >= 4 || n < 1 || n as usize > MAX_EDIT_POINTS * 4 {
        return None;
    }
    let point_bytes = (if ev < 2 { 8 } else { 16 }) + (if ev < 1 { 4 } else { 8 });
    let mut pos = 12usize;
    if pos + n as usize * point_bytes > d.len() {
        return None;
    }
    let mut pts = vec![Point::default(); n as usize];
    for p in pts.iter_mut() {
        if ev < 2 {
            p.dx = f32_at(d, pos) as f64;
            p.y = f32_at(d, pos + 4);
            pos += 8;
        } else {
            p.dx = f64_at(d, pos);
            p.y = f64_at(d, pos + 8) as f32;
            pos += 16;
        }
        p.tension = f32_at(d, pos);
        if ev >= 1 {
            p.curve_type = d[pos + 4];
        }
        pos += if ev < 1 { 4 } else { 8 };
        if !p.dx.is_finite() || p.dx < 0.0 {
            p.dx = 0.0;
        }
        if !p.y.is_finite() {
            p.y = 1.0;
        }
        if !p.tension.is_finite() {
            p.tension = 0.0;
        }
    }
    normalise(&mut pts);
    let mut out = Vec::new();
    let mut x = 0.0;
    for p in &pts {
        x += p.dx;
        out.push(EditPoint { x: x.clamp(0.0, BAR_LENGTH), y: p.y.clamp(0.0, 1.0), tension: p.tension.clamp(-1.0, 1.0), curve_type: p.curve_type });
    }
    if out.len() < 2 {
        let y = out.last().map(|p| p.y).unwrap_or(1.0);
        out.push(EditPoint { x: BAR_LENGTH, y, tension: 0.0, curve_type: 2 });
    }
    if out.len() > MAX_EDIT_POINTS {
        out.truncate(MAX_EDIT_POINTS);
        out.last_mut().unwrap().x = BAR_LENGTH;
    }
    Some(out)
}

pub fn write_envelope_file(slot: &Slot) -> Vec<u8> {
    let mut b = Vec::new();
    put_i32(&mut b, 3);
    put_i32(&mut b, 3);
    put_i32(&mut b, slot.points.len() as i32);
    for p in &slot.points {
        put_f64(&mut b, p.dx);
        put_f64(&mut b, p.y as f64);
        put_f32(&mut b, p.tension);
        b.push(p.curve_type);
        b.push(0);
        b.push(0);
        b.push(p.dir as u8);
    }
    put_i32(&mut b, 0);
    for _ in 0..4 {
        put_i32(&mut b, -1);
    }
    b
}

/// One smooth point per beat at the level the envelope has there; every segment an S-curve.
pub fn prepare_for_smooth_editing(slot: &Slot) -> Vec<EditPoint> {
    let pts = edit_points(slot);
    let at = |beat: f64| -> f32 {
        let mut y = level_at(slot, beat);
        for p in &pts {
            if (p.x - beat).abs() < 1.0e-9 {
                y = p.y;
            }
        }
        y
    };
    let mut out = Vec::new();
    for beat in 0..BAR_LENGTH as i32 {
        out.push(EditPoint { x: beat as f64, y: at(beat as f64), tension: 0.0, curve_type: 10 });
    }
    let first = out.first().unwrap().y;
    out.push(EditPoint { x: BAR_LENGTH, y: first, tension: 0.0, curve_type: 10 });
    out.first_mut().unwrap().curve_type = 10;
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointClip {
    pub points: Vec<EditPoint>,
}

impl PointClip {
    pub fn length(&self) -> f64 {
        self.points.last().map(|p| p.x).unwrap_or(0.0)
    }
}

fn sorted_selection(points: &[EditPoint], mut selected: Vec<usize>) -> Vec<usize> {
    selected.sort_unstable();
    selected.dedup();
    selected.retain(|&i| i < points.len());
    selected
}

fn with_end(mut body: Vec<(EditPoint, bool)>, end: EditPoint) -> (Vec<EditPoint>, Vec<usize>) {
    body.sort_by(|a, b| a.0.x.partial_cmp(&b.0.x).unwrap_or(std::cmp::Ordering::Equal));
    let mut r: (Vec<EditPoint>, Vec<usize>) = (Vec::new(), Vec::new());
    for (p, sel) in body {
        if p.x >= BAR_LENGTH - 1.0e-9 && !r.0.is_empty() {
            continue;
        }
        if sel {
            r.1.push(r.0.len());
        }
        r.0.push(p);
    }
    if r.0.is_empty() {
        r.0.push(EditPoint { x: 0.0, y: end.y, tension: 0.0, curve_type: 2 });
    }
    r.0.first_mut().unwrap().x = 0.0;
    let mut last = end;
    last.x = BAR_LENGTH;
    r.0.push(last);
    r
}

pub fn copy_points(points: &[EditPoint], selected: &[usize]) -> PointClip {
    let mut clip = PointClip::default();
    let selected = sorted_selection(points, selected.to_vec());
    if selected.is_empty() {
        return clip;
    }
    let first = points[selected[0]].x;
    for &i in &selected {
        let mut p = points[i];
        p.x -= first;
        clip.points.push(p);
    }
    clip
}

pub fn paste_insert(
    points: &[EditPoint],
    selected_in: &[usize],
    clip: &PointClip,
    at: f64,
) -> (Vec<EditPoint>, Vec<usize>) {
    if points.len() < 2 || clip.points.is_empty() {
        return (points.to_vec(), sorted_selection(points, selected_in.to_vec()));
    }
    let selected = sorted_selection(points, selected_in.to_vec());
    let end_index = points.len() - 1;
    let last = selected.last().map(|&i| i as i64).unwrap_or(-1);
    let anchor = if last >= 0 { points[last as usize].x } else { at.clamp(0.0, BAR_LENGTH) };
    let length = clip.length();
    let mut body: Vec<(EditPoint, bool)> = Vec::new();
    for i in 0..end_index {
        let mut p = points[i];
        let before = if last >= 0 { i as i64 <= last } else { p.x <= anchor };
        if !before {
            p.x += length;
        }
        body.push((p, selected.binary_search(&i).is_ok()));
    }
    for p in &clip.points {
        let mut p = *p;
        p.x += anchor;
        body.push((p, true));
    }
    with_end(body, *points.last().unwrap())
}

pub fn paste_replace(
    points: &[EditPoint],
    selected_in: &[usize],
    clip: &PointClip,
) -> (Vec<EditPoint>, Vec<usize>) {
    let selected = sorted_selection(points, selected_in.to_vec());
    if points.len() < 2 || clip.points.is_empty() || selected.is_empty() {
        return (points.to_vec(), selected);
    }
    let end_index = points.len() - 1;
    let start = points[selected[0]].x;
    let shift = clip.length() - (points[*selected.last().unwrap()].x - start);
    let mut body: Vec<(EditPoint, bool)> = Vec::new();
    for i in 0..end_index {
        if selected.binary_search(&i).is_ok() {
            continue;
        }
        let mut p = points[i];
        if i > *selected.last().unwrap() {
            p.x += shift;
        }
        body.push((p, false));
    }
    for p in &clip.points {
        let mut p = *p;
        p.x += start;
        body.push((p, true));
    }
    body.sort_by(|a, b| a.0.x.partial_cmp(&b.0.x).unwrap_or(std::cmp::Ordering::Equal));
    with_end(body, *points.last().unwrap())
}

pub fn duplicate_points(points: &[EditPoint], selected: &[usize]) -> (Vec<EditPoint>, Vec<usize>) {
    let mut r = paste_insert(points, selected, &copy_points(points, selected), 0.0);
    let originals = sorted_selection(points, selected.to_vec());
    if r.1.len() > originals.len() {
        r.1.drain(..originals.len());
    } else {
        r.1.clear(); // the whole copy fell past the bar's end
    }
    r
}

pub fn cut_points(points: &[EditPoint], selected_in: &[usize]) -> Vec<EditPoint> {
    let mut selected = sorted_selection(points, selected_in.to_vec());
    let end_index = points.len() - 1;
    selected.retain(|&i| i != 0 && i != end_index);
    if points.len() < 3 || selected.is_empty() {
        return points.to_vec();
    }
    let prev_x = points[selected[0] - 1].x;
    let next = selected.last().unwrap() + 1;
    let gap = if next < end_index { points[next].x - prev_x } else { 0.0 };
    let mut body: Vec<(EditPoint, bool)> = Vec::new();
    for i in 0..end_index {
        if selected.binary_search(&i).is_ok() {
            continue;
        }
        let mut p = points[i];
        if i > *selected.last().unwrap() {
            p.x = prev_x.max(p.x - gap);
        }
        body.push((p, false));
    }
    with_end(body, *points.last().unwrap()).0
}

/// The whole file's level over the bar (loud = 1, silence = 0) as single-curve points, dense where it changes fast.
pub fn envelope_from_levels(peaks: &[f32], max_points: usize) -> Vec<EditPoint> {
    let n = peaks.len();
    if n < 2 {
        return vec![
            EditPoint { x: 0.0, y: 1.0, tension: 0.0, curve_type: 0 },
            EditPoint { x: BAR_LENGTH, y: 1.0, tension: 0.0, curve_type: 0 },
        ];
    }
    let top = peaks.iter().cloned().fold(0.0f32, f32::max).max(1.0e-9);
    let ys: Vec<f64> = peaks.iter().map(|&p| (p as f64 / top as f64).clamp(0.0, 1.0)).collect();
    let x_of = |i: usize| BAR_LENGTH * i as f64 / (n - 1) as f64;
    let simplify = |tolerance: f64| -> Vec<bool> {
        let mut keep = vec![false; n];
        keep[0] = true;
        keep[n - 1] = true;
        let mut stack: Vec<(usize, usize)> = vec![(0, n - 1)];
        while let Some((a, b)) = stack.pop() {
            let mut worst: i64 = -1;
            let mut worst_error = tolerance;
            for i in a + 1..b {
                let t = (i - a) as f64 / (b - a) as f64;
                let e = (ys[i] - (ys[a] + (ys[b] - ys[a]) * t)).abs();
                if e > worst_error {
                    worst = i as i64;
                    worst_error = e;
                }
            }
            if worst >= 0 {
                keep[worst as usize] = true;
                stack.push((a, worst as usize));
                stack.push((worst as usize, b));
            }
        }
        keep
    };
    let mut tolerance = 0.01;
    let mut keep = simplify(tolerance);
    let mut pass = 0;
    while pass < 40 && keep.iter().filter(|&&k| k).count() > 2.max(max_points) {
        tolerance *= 1.25;
        keep = simplify(tolerance);
        pass += 1;
    }
    let mut out = Vec::new();
    for i in 0..n {
        if keep[i] {
            // FL: single-curve points
            out.push(EditPoint { x: x_of(i), y: ys[i] as f32, tension: 0.0, curve_type: 0 });
        }
    }
    out.first_mut().unwrap().x = 0.0;
    out.last_mut().unwrap().x = BAR_LENGTH;
    out
}

// ---------------------------------------------------------------------------------------------------------------
// engine

const INT_MAX: i32 = i32::MAX;
const HOLD_NOW: i32 = i32::MIN + 1;
const PI: f64 = 3.141592653589793;
const TWO_PI_F: f32 = 6.28318548;
const GUARD: usize = 16;

fn round_even(x: f64) -> f64 {
    x.round_ties_even()
}

fn frame_offset(i: u32) -> usize {
    2 * (i as usize + GUARD)
}

/// The plugin's vector exp for the volume tension (IPP's 11-bit "A11" exp, matched over the range
/// the tension uses): x = n·ln2 + r, a float cubic in r with fused multiply-adds, scaled by 2^n.
fn exp11(x: f32) -> f32 {
    let n = (x * 1.44269502).round_ties_even();
    let nl = n * 0.693147182;
    let r = x - nl;
    let p = 0.165419281f32.mul_add(r, 0.503705382).mul_add(r, 1.00011802).mul_add(r, 1.0);
    let scale = f32::from_bits((((n as i32) + 127) as u32) << 23);
    p * scale
}

/// One-pole follower with separate rise/fall coefficients (the attack/release smoother).
#[derive(Clone, Copy, Debug, Default)]
struct Follower {
    up: f64,
    down: f64,
    state: f64,
}

impl Follower {
    fn set(&mut self, rise_samples: f64, fall_samples: f64) {
        let coef = |t: f64| if t > 0.0 { (0.01f64.ln() / t.max(1.0)).exp() } else { 0.0 };
        self.up = coef(rise_samples);
        self.down = coef(fall_samples);
    }

    fn run(&mut self, x: &mut [f32], n: usize) {
        let (u, d) = (self.up, self.down);
        let mut y = self.state;
        for v in x.iter_mut().take(n) {
            let vv = *v as f64;
            let c = if vv >= y { u } else { d };
            y = (y - vv) * c + vv;
            *v = y as f32;
        }
        self.state = if y.abs() > 5.96046448e-08f32 as f64 { y } else { 0.0 };
    }
}

/// The windowed-sinc reader of the time-travel buffer.
#[derive(Clone, Copy, Debug)]
struct Reader {
    base: u32,
    taps: i32,
    c80: f64,
    cw: f64,
    cutoff: f64,
    cc: f64,
    speed: Follower,
}

impl Default for Reader {
    fn default() -> Self {
        Self { base: 0, taps: 8, c80: 0.0, cw: 0.0, cutoff: PI, cc: -2.0, speed: Follower::default() }
    }
}

impl Reader {
    fn set_taps(&mut self, n: i32) {
        if self.taps == n {
            return;
        }
        self.taps = n;
        self.c80 = PI / n as f64;
        self.cw = self.c80.cos() * 2.0;
    }

    fn set_cutoff(&mut self, speed_ratio: f64) {
        let a = speed_ratio.abs();
        if a <= 1.0 {
            self.cutoff = PI;
            self.cc = -2.0;
        } else {
            self.cutoff = PI / a;
            self.cc = self.cutoff.cos() * 2.0;
        }
    }
}

/// The x87 part of the plugin's sinc reader: phases of the window cosines and band-limited
/// sines, their recurrence seeds and the tap distances. Rounded in f64 here (the C++ keeps
/// 80-bit extended on x86); the float lanes are the same.
fn reader_setup(fr: f64, c80: f64, cutoff: f64, cw: f64, cc: f64) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let e0 = fr * (-c80) + 1.574_796_326_794_896_6 / 1.0 - 0.004_000_000_000_000_1; // 1.5707963267948966
    let e1 = e0 + (-c80);
    let e2 = fr * cutoff;
    let e3 = e2 + cutoff;
    let (d0, d1, d2, d3) = (e0, e1, e2, e3);
    let s0 = if d0 == 1.5707963267948963 { 0.99999999999999989 } else { d0.sin() };
    let (s1, s2, s3) = (d1.sin(), d2.sin(), d3.sin());
    let v = s0 * cw - s1;
    let v2 = v * cw - s0;
    let w = s2 * cc - s3;
    let w2 = w * cc - s2;
    let x = fr * PI;
    let xm = x - PI;
    (
        [w as f32, s2 as f32, v as f32, s0 as f32],
        [w2 as f32, s3 as f32, v2 as f32, s1 as f32],
        [xm as f32, x as f32, (xm - PI) as f32, (x + PI) as f32],
    )
}

/// Windowed-sinc read of one frame at ring index `idx` + `fr` (0 ≤ fr < 1).
fn kernel(ring: &[f32], r: &Reader, idx: u32, mut fr: f64) -> (f32, f32) {
    fr = if fr < 1e-25 { 1e-25 } else { fr };
    let (a0, b0, x0) = reader_setup(fr, r.c80, r.cutoff, r.cw, r.cc);
    let mut a = a0;
    let mut b = b0;
    let mut xx = x0;
    let c = [r.cc as f32, r.cc as f32, r.cw as f32, r.cw as f32];
    let s = [-TWO_PI_F, TWO_PI_F, -TWO_PI_F, TWO_PI_F];
    let mut acc = [0.0f32; 4];
    let start = frame_offset(idx) as isize;
    let mut fwd = start + 2;
    let mut bwd = start - 2;
    for _ in 0..r.taps / 2 {
        let mut rcp = [0.0f32; 4];
        let mut prev = [0.0f32; 4];
        for j in 0..4 {
            let rr = 1.0 / xx[j];
            rcp[j] = (rr + rr) - (xx[j] * rr) * rr;
            prev[j] = a[j];
            a[j] = b[j];
            b[j] = b[j] * c[j] - prev[j];
            xx[j] += s[j];
        }
        let (h0, h1) = (prev[2], prev[3]);
        let q0 = (prev[0] * rcp[0]) * (((0.64 * h0) * h0 + h0) + 0.36);
        let q1 = (prev[1] * rcp[1]) * (((0.64 * h1) * h1 + h1) + 0.36);
        acc[0] += q0 * ring[fwd as usize];
        acc[1] += q0 * ring[fwd as usize + 1];
        acc[2] += q1 * ring[bwd as usize + 2];
        acc[3] += q1 * ring[bwd as usize + 3];
        let mut next = [0.0f32; 4];
        for j in 0..4 {
            next[j] = a[j];
            a[j] = b[j];
            b[j] = b[j] * c[j] - next[j];
        }
        let (h0, h1) = (next[2], next[3]);
        let q0 = (next[0] * rcp[2]) * (((0.64 * h0) * h0 + h0) + 0.36);
        let q1 = (next[1] * rcp[3]) * (((0.64 * h1) * h1 + h1) + 0.36);
        acc[0] += q0 * ring[fwd as usize + 2];
        acc[1] += q0 * ring[fwd as usize + 3];
        acc[2] += q1 * ring[bwd as usize];
        acc[3] += q1 * ring[bwd as usize + 1];
        fwd += 4;
        bwd -= 4;
    }
    ((acc[2] + acc[0]) * 0.5, (acc[3] + acc[1]) * 0.5)
}

/// Positions (samples, relative to the reader's moving base) → output frames.
#[allow(clippy::too_many_arguments)]
fn read(
    ring: &[f32],
    l: u32,
    r: &mut Reader,
    p: &[f64],
    out_l: &mut [f32],
    out_r: &mut [f32],
    n: usize,
    per_sample_cutoff: bool,
    cutoffs: &[f64],
    ccs: &[f64],
) {
    for i in 0..n {
        let ip = p[i] as i64;
        let fr = p[i] - ip as f64;
        let idx = (((r.base as u64).wrapping_add(ip as u64)) % l as u64) as u32;
        r.base = r.base.wrapping_add(1);
        if per_sample_cutoff {
            r.cutoff = cutoffs[i];
            r.cc = ccs[i];
        }
        let (ol, or) = kernel(ring, r, idx, fr);
        out_l[i] = ol;
        out_r[i] = or;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Kind {
    current: i32,
    requested: i32,
    pending_index: i32,
    pending_time: i32,
    player: Player,
    attack_comp: f64,
}

#[derive(Debug)]
struct Impl {
    st: State,
    loaded: bool,
    ppq: i32,
    fs: i32,
    max_block: usize,
    tempo: f32,
    sync_ticks: [i32; 6],

    spb: f64,
    span: f64,
    step: f64,

    kinds: [Kind; 2],

    p: [i32; PARAM_COUNT],
    tension_k: f32,
    tension_inv: f32,
    tension_ln: f32,
    vol_follow: [Follower; 2],
    attack_samples: f64,

    enabled: bool,
    reset_pending: bool,
    host_ticks: f64,
    last_l: f32,
    last_r: f32,

    ring: Vec<f32>,
    l: u32,
    write: u32,
    dirty: u32,
    reader: Reader,
    fade_reader: Reader,

    delay_buf: [f32; 30],
    delay_pos: usize,

    prev_pos: f64,
    click_off_l: f32,
    click_off_r: f32,
    prev_out_l: f32,
    prev_out_r: f32,
    jump_level: f32,
    click_decay: f32,
    fade_len: i32,
    fade_left: i32,
    fade_span: f64,
    quality: i32,

    hold_mask: i32,
    hold_time: i32,
    hold_sync: i32,
    hold_base: i32,
    saved_base: i32,
    frozen: bool,

    dc_s: [f64; 2],
    dc_v: [f64; 2],
    dc_c2: f32,
    dc_c1: f32,

    pos: Vec<f64>,
    pos_copy: Vec<f64>,
    scratch_state: [f64; 3],
    scratch_up: f64,
    scratch_down: f64,
    gain: Vec<f32>,
    spd: Vec<f32>,
    time_l: Vec<f32>,
    time_r: Vec<f32>,
    old_l: Vec<f32>,
    old_r: Vec<f32>,
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    cutoffs: Vec<f64>,
    ccs: Vec<f64>,
}

impl Impl {
    fn new() -> Self {
        let mut k = Kind::default();
        k.current = -1;
        k.pending_time = INT_MAX;
        Self {
            st: State::default(),
            loaded: false,
            ppq: 96,
            fs: 44100,
            max_block: 512,
            tempo: 120.0,
            sync_ticks: [0; 6],
            spb: 0.0,
            span: 0.0,
            step: 0.0,
            kinds: [k, Kind { current: -1, pending_time: INT_MAX, ..Kind::default() }],
            p: [0; PARAM_COUNT],
            tension_k: 0.0,
            tension_inv: 0.0,
            tension_ln: 0.0,
            vol_follow: [Follower::default(); 2],
            attack_samples: 0.0,
            enabled: false,
            reset_pending: false,
            host_ticks: 0.0,
            last_l: 0.0,
            last_r: 0.0,
            ring: Vec::new(),
            l: 0,
            write: 0,
            dirty: 0,
            reader: Reader::default(),
            fade_reader: Reader::default(),
            delay_buf: [0.0; 30],
            delay_pos: 0,
            prev_pos: 0.0,
            click_off_l: 0.0,
            click_off_r: 0.0,
            prev_out_l: 0.0,
            prev_out_r: 0.0,
            jump_level: 0.0,
            click_decay: 0.0,
            fade_len: 44,
            fade_left: 0,
            fade_span: 0.0,
            quality: 8,
            hold_mask: 0,
            hold_time: INT_MAX,
            hold_sync: 5,
            hold_base: 0,
            saved_base: 0,
            frozen: false,
            dc_s: [0.0; 2],
            dc_v: [0.0; 2],
            dc_c2: 0.0,
            dc_c1: 0.96,
            pos: Vec::new(),
            pos_copy: Vec::new(),
            scratch_state: [0.0; 3],
            scratch_up: 0.0,
            scratch_down: 0.0,
            gain: Vec::new(),
            spd: Vec::new(),
            time_l: Vec::new(),
            time_r: Vec::new(),
            old_l: Vec::new(),
            old_r: Vec::new(),
            dry_l: Vec::new(),
            dry_r: Vec::new(),
            cutoffs: Vec::new(),
            ccs: Vec::new(),
        }
    }

    fn slot_of(&self, kind: usize, index: i32) -> &Slot {
        &self.st.slots[kind * SLOTS_PER_KIND + index.clamp(0, SLOTS_PER_KIND as i32 - 1) as usize]
    }

    fn current_slot(&self, kind: usize) -> &Slot {
        self.slot_of(kind, self.kinds[kind].current.max(0))
    }

    fn host_pos(&self) -> i32 {
        round_even(self.host_ticks) as i32
    }

    fn timing(&mut self) {
        self.spb = ((self.fs * 240) as f32 / self.tempo) as f64;
        let old_span = self.span;
        self.span = self.spb * 2.0;
        self.step = 4.0 / self.spb;
        // read base relative to the write head: two bars back plus the 15-frame latency
        let mut d = round_even(self.span + 0.5) as i64 + 15;
        if d < 16 {
            d = 15;
        }
        if d > self.l as i64 - 15 {
            d = self.l as i64 - 15;
        }
        let new_base =
            (self.l as i64 + ((self.write as i64 - d) + 2 * self.l as i64) % self.l as i64) as u32;
        if self.enabled && old_span > 0.0 && (self.span - old_span).abs() > 8.0 {
            self.fade_reader.base = self.reader.base % self.l + self.l;
            self.fade_span = old_span;
            self.fade_left = self.fade_len;
        }
        self.reader.base = new_base;
        self.saved_base = new_base as i32;
    }

    fn set_followers(&mut self) {
        let ms = |raw: i32| {
            ((((raw as f32) * 9.99999975e-05f32) as f64 * 501.0f64.ln()).exp() - 1.0) as f32 as f64
        };
        let inv = 1.0 / 2.0f64.sqrt();
        self.attack_samples = ms(self.p[4]) * 0.001 * self.fs as f64;
        let comp = self.attack_samples * (self.st.options[5] as i8) as f64;
        self.kinds[0].attack_comp = comp;
        self.kinds[1].attack_comp = comp;
        let rel = ms(self.p[5]) * 0.001 * self.fs as f64 * 2.0;
        for f in &mut self.vol_follow {
            f.set(self.attack_samples * inv, rel * inv);
        }
    }

    fn set_click_reduction(&mut self) {
        let opt = (self.st.options[8] as usize).min(2);
        let click_ms = [25.0f32, 25.0, 35.0];
        let speed_ms = [1.0f32, 1.0, 5.0];
        self.click_decay =
            (0.01f64.ln() / (click_ms[opt] as f64 * 0.001 * self.fs as f64)).exp() as f32;
        let sm = speed_ms[opt] as f64 * 0.001 * self.fs as f64;
        self.reader.speed.set(sm, sm);
    }

    fn set_tension(&mut self) {
        let mag = ((self.p[6] as f32) * 0.00390625f32).abs() as f64;
        let mut k = ((mag * 1001.0f64.ln()).exp() - 1.0) as f32;
        k *= if self.p[6] == 0 { 0.0 } else if self.p[6] < 0 { -1.0 } else { 1.0 };
        self.tension_k = 0.0;
        tension_curve(k, &mut self.tension_k, &mut self.tension_inv, &mut self.tension_ln);
    }

    fn prepare(&mut self, sample_rate: i32, block: usize) {
        self.fs = sample_rate;
        // which of FL's two times goes with which direction was not resolved: the faster one
        // follows a rising offset
        self.scratch_up = (0.01f64.ln() / (0.2 * self.fs as f64 / 3.0f64.sqrt())).exp();
        self.scratch_down = (0.01f64.ln() / (0.3 * self.fs as f64 / 3.0f64.sqrt())).exp();
        self.scratch_state = [0.0; 3];
        self.max_block = block.max(16);
        // ring: three bars at 10 BPM plus margins (FL's size, independent of the block)
        let d = ((self.fs * 240) as f32 / 10.0f32) as f64;
        let size = round_even(d * 2.0 + d) as i64 + 16;
        self.l = size as u32 + 32 + 8192;
        let len = (self.l as usize + 2 * GUARD) * 2;
        if self.ring.len() != len {
            self.ring = vec![0.0; len];
        } else {
            self.ring.fill(0.0);
        }
        self.write = (size + 16) as u32;
        self.dirty = 0;
        let cap = self.max_block + 8;
        self.pos = vec![0.0; cap];
        self.pos_copy = vec![0.0; cap];
        self.cutoffs = vec![0.0; cap];
        self.ccs = vec![0.0; cap];
        self.gain = vec![0.0; cap];
        self.spd = vec![0.0; cap];
        self.time_l = vec![0.0; cap];
        self.time_r = vec![0.0; cap];
        self.old_l = vec![0.0; cap];
        self.old_r = vec![0.0; cap];
        self.dry_l = vec![0.0; cap];
        self.dry_r = vec![0.0; cap];
        self.reader.taps = 0;
        self.reader.set_taps(8);
        self.fade_reader.taps = 0;
        self.fade_reader.set_taps(16);
        self.reader.set_cutoff(1.0);
        self.fade_reader.set_cutoff(1.0);
        self.fade_len = (round_even(self.fs as f64 * 0.001) as i64).max(1) as i32;
        self.jump_level = (self.fs as f64 * 0.002) as f32;
        self.set_click_reduction();
        self.dc_c2 = (44100.0 / self.fs as f64 * 2.2834999999999997e-05) as f32;
        self.span = 0.0;
        self.timing();
        self.set_followers();
        self.quality = if self.st.options[6] != 0 { 16 } else { 8 };
    }

    /// Beats into the bar of a kind's player (to keep the place when its slot's points change).
    fn player_beats(player: &Player, p: &[Point]) -> f64 {
        let mut x = 0.0;
        let idx = player.idx.min(p.len() - 1);
        for point in &p[..idx] {
            x += point.dx;
        }
        let ph = player.phase.clamp(0.0, 1.0);
        x + ph * p[idx].dx
    }

    fn update(&mut self, s: &State) -> bool {
        for slot in &s.slots {
            if slot.points.is_empty() || slot.points.len() > MAX_EDIT_POINTS {
                return false;
            }
        }
        let mut at = [0.0f64; 2];
        for k in 0..2 {
            if self.kinds[k].current >= 0 {
                at[k] = Self::player_beats(&self.kinds[k].player, &self.current_slot(k).points);
            }
        }
        for (d, from) in self.st.slots.iter_mut().zip(s.slots.iter()) {
            d.points.clear();
            d.points.extend_from_slice(&from.points);
            d.trigger_sync = from.trigger_sync;
            d.position_sync = from.position_sync;
            d.hold = from.hold;
            d.link = from.link;
            d.key_held = from.key_held;
            d.one_shot = from.one_shot;
            d.flat = from.flat;
        }
        let old_options = self.st.options;
        self.st.options = s.options;
        if old_options[5] != self.st.options[5] {
            self.set_followers();
        }
        if old_options[8] != self.st.options[8] {
            self.set_click_reduction();
        }
        self.quality = if self.st.options[6] != 0 { 16 } else { 8 };
        for k in 0..2 {
            if self.kinds[k].current < 0 {
                continue;
            }
            let idx = self.kinds[k].current as usize;
            let pts = &self.st.slots[k * SLOTS_PER_KIND + idx].points;
            self.kinds[k].player.reset(pts);
            self.kinds[k].player.advance(pts, at[k]);
        }
        true
    }

    fn load(&mut self, s: &State, q: i32) {
        self.st = s.clone();
        self.ppq = if q > 0 { q } else { 96 };
        let p = self.ppq;
        self.sync_ticks = [0, p / 4, p / 2, p, p * 2, p * 4];
        self.p = s.params;
        for k in 0..2 {
            self.kinds[k].requested = self.p[k].clamp(0, SLOTS_PER_KIND as i32 - 1);
        }
        self.hold_mask = 0; // FL writes the stored value before ProcessParam: a stored hold does not engage by itself
        self.set_tension();
        self.loaded = true;
    }

    fn sync_time(&self, combo: i32) -> i32 {
        if combo <= 0 || combo > 5 {
            return INT_MAX;
        }
        let period = self.sync_ticks[combo as usize];
        ((self.host_pos() + period - 1) / period) * period
    }

    fn switch_slot(&mut self, kind: usize, mut index: i32, cascade: bool) {
        let old_link = self.kinds[kind].current >= 0 && self.current_slot(kind).link;
        if kind == 1 && self.kinds[0].current >= 0 && self.current_slot(0).link {
            index = self.kinds[0].current;
            self.kinds[1].pending_time = INT_MAX;
        }
        self.kinds[kind].current = index.clamp(0, SLOTS_PER_KIND as i32 - 1);
        let slot_index = kind * SLOTS_PER_KIND + self.kinds[kind].current as usize;
        {
            let pts = &self.st.slots[slot_index].points;
            self.kinds[kind].player.reset(pts);
        }
        let bit = 2 << kind;
        let slot_hold = self.st.slots[slot_index].hold;
        if slot_hold < 1 {
            let before = self.hold_mask;
            self.hold_mask &= !bit;
            if before > 0 && self.hold_mask == 0 {
                self.hold_time = HOLD_NOW;
            }
        } else {
            self.hold_mask |= bit;
            if self.hold_time == INT_MAX {
                self.hold_time = if slot_hold == 1 {
                    HOLD_NOW
                } else {
                    self.host_pos() + self.sync_ticks[self.hold_sync as usize]
                };
            }
        }
        let mut phase = 0.0;
        let position_sync = self.st.slots[slot_index].position_sync;
        if position_sync > 0 && position_sync <= 5 {
            let period = self.sync_ticks[position_sync as usize];
            let p = self.host_pos() as f64;
            let mut t = p;
            if self.hold_mask > 0 && self.hold_time != INT_MAX {
                t = 0.0;
                if self.hold_time != HOLD_NOW {
                    t = (p + ((self.ppq << 8) as f64)) - self.hold_time as f64;
                }
            }
            if t > 0.0 {
                let whole = (t / period as f64) as i64;
                phase = (t - whole as f64 * period as f64) / self.ppq as f64;
            }
        }
        let adv = phase + self.kinds[kind].attack_comp * self.step;
        {
            let pts = &self.st.slots[slot_index].points;
            self.kinds[kind].player.advance(pts, adv);
        }
        if self.st.slots[slot_index].one_shot {
            self.kinds[kind].pending_index = 0;
            self.kinds[kind].pending_time = self.host_pos() + self.sync_ticks[5];
        }
        if cascade && (self.st.slots[slot_index].link || old_link) {
            let requested = self.kinds[1].requested;
            self.switch_slot(1, requested, false);
        }
    }

    fn request_slot(&mut self, kind: usize, index: i32) {
        let index = index.clamp(0, SLOTS_PER_KIND as i32 - 1);
        if self.kinds[kind].requested == index {
            return;
        }
        self.kinds[kind].requested = index;
        if !self.enabled {
            return;
        }
        if kind == 1 && self.kinds[0].current >= 0 && self.current_slot(0).link {
            return;
        }
        let t = self.sync_time(self.slot_of(kind, index).trigger_sync);
        self.kinds[kind].pending_time = t;
        if t == INT_MAX {
            self.switch_slot(kind, index, true);
        } else {
            self.kinds[kind].pending_index = self.kinds[kind].requested;
        }
    }

    fn resync(&mut self) {
        if self.frozen {
            self.reader.base = self.saved_base as u32;
        }
        self.frozen = false;
        self.hold_time = INT_MAX;
        if self.hold_mask > 0 {
            self.hold_time = self.host_pos() + self.sync_ticks[self.hold_sync as usize];
        }
        self.kinds[0].pending_time = INT_MAX;
        self.kinds[1].pending_time = INT_MAX;
        let (r0, r1) = (self.kinds[0].requested, self.kinds[1].requested);
        self.switch_slot(0, r0, true);
        self.switch_slot(1, r1, true);
    }

    fn start(&mut self, ticks: f64) {
        self.host_ticks = ticks;
        if self.enabled {
            return;
        }
        self.enabled = true;
        self.dc_s = [0.0; 2];
        self.dc_v = [0.0; 2];
        self.clear_ring();
        self.delay_buf.fill(0.0);
        self.reset_pending = true;
        self.prev_pos = 0.0;
        self.reader.speed.state = 1.0;
        self.click_off_l = 0.0;
        self.click_off_r = 0.0;
        self.prev_out_l = 0.0;
        self.prev_out_r = 0.0;
        self.last_l = 0.0;
        self.last_r = 0.0;
        self.fade_left = 0;
        self.resync();
    }

    fn stop(&mut self) {
        if !self.enabled {
            return;
        }
        self.enabled = false;
        self.clear_ring();
        self.fade_left = 0;
        self.hold_mask &= 1;
        self.hold_time = INT_MAX;
        for k in &mut self.kinds {
            k.current = -1;
            k.pending_time = INT_MAX;
        }
    }

    fn set_param(&mut self, index: usize, raw: i32) {
        if index >= PARAM_COUNT {
            return;
        }
        let old = self.p[index];
        self.p[index] = raw;
        match index {
            0 | 1 => self.request_slot(index, raw),
            4 | 5 => self.set_followers(),
            6 => self.set_tension(),
            7 => {
                if (old > 0) != (raw > 0) {
                    self.hold_mask = (self.hold_mask & !1) | if raw > 0 { 1 } else { 0 };
                    if self.hold_time == INT_MAX {
                        self.hold_time = self.sync_time(self.hold_sync);
                    }
                }
            }
            _ => {}
        }
    }

    fn clear_ring(&mut self) {
        if self.ring.is_empty() {
            return;
        }
        if self.dirty >= self.l {
            self.ring.fill(0.0);
        } else if self.dirty > 0 {
            let first = (self.write + self.l - self.dirty) % self.l;
            let tail = self.dirty.min(self.l - first);
            let s = frame_offset(first);
            self.ring[s..s + 2 * tail as usize].fill(0.0);
            let s = frame_offset(0);
            self.ring[s..s + 2 * (self.dirty - tail) as usize].fill(0.0);
            let g = 2 * GUARD;
            self.ring[..g].fill(0.0);
            let len = self.ring.len();
            self.ring[len - g..].fill(0.0);
        }
        self.dirty = 0;
    }

    fn write_ring(&mut self, l: &[f32], r: &[f32], n: usize) {
        for i in 0..n {
            let f = frame_offset(self.write);
            self.ring[f] = l[i];
            self.ring[f + 1] = r[i];
            self.write += 1;
            if self.write >= self.l {
                self.write = 0;
            }
        }
        self.dirty = self.l.min(self.dirty + n as u32);
        // guard frames: the first frames repeated after the end, the last ones before the start
        let g = 2 * GUARD;
        self.ring.copy_within(g..g + g, 2 * (self.l as usize + GUARD));
        let src = 2 * self.l as usize;
        self.ring.copy_within(src..src + g, 0);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, ticks: f64) {
        self.host_ticks = ticks;
        if !self.enabled {
            if self.last_l != 0.0 || self.last_r != 0.0 {
                let last = (n.max(1) - 1).max(1) as f64;
                for i in 0..n {
                    let w = ((i as f64 * PI / last).cos() + 1.0) * 0.5;
                    l[i] = (l[i] as f64 * (1.0 - w) + self.last_l as f64 * w) as f32;
                    r[i] = (r[i] as f64 * (1.0 - w) + self.last_r as f64 * w) as f32;
                }
                self.last_l = 0.0;
                self.last_r = 0.0;
            }
            return;
        }
        let mb = self.max_block;
        let mut off = 0;
        let mut remaining = n;
        while remaining > mb {
            self.block(&mut l[off..off + mb], &mut r[off..off + mb], mb);
            off += mb;
            remaining -= mb;
            self.host_ticks += mb as f64 * self.tempo as f64 / 60.0 * self.ppq as f64 / self.fs as f64;
        }
        self.block(&mut l[off..off + remaining], &mut r[off..off + remaining], remaining);
    }

    fn block(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        let now = self.host_pos() as f64;
        for k in 0..2 {
            if self.kinds[k].pending_time as f64 <= now {
                self.kinds[k].pending_time = INT_MAX;
                let pi = self.kinds[k].pending_index;
                self.switch_slot(k, pi, true);
            }
        }

        // hold / repeat
        let mut hold_start = false;
        let declick = self.st.options[8] != 0;
        if self.hold_time as f64 <= now {
            if self.hold_mask < 1 {
                if self.frozen {
                    self.frozen = false;
                    self.reader.base = self.saved_base as u32;
                    self.hold_time = INT_MAX;
                    hold_start = declick;
                }
            } else {
                if !self.frozen {
                    self.saved_base = self.reader.base as i32;
                    let len = round_even(
                        self.spb * self.sync_ticks[self.hold_sync as usize] as f64
                            / ((self.ppq << 2) as f64),
                    ) as i32;
                    self.hold_base = (self.reader.base as i64 + self.l as i64) as i32 - len;
                    self.frozen = true;
                }
                self.reader.base = self.hold_base as u32;
                self.hold_time = round_even(now) as i32 + self.sync_ticks[self.hold_sync as usize];
                hold_start = declick;
            }
        }

        // the dry path is delayed by 15 frames; the input also feeds the buffer
        if !self.frozen {
            self.write_ring(l, r, n);
        }
        for i in 0..n {
            let d = 2 * self.delay_pos;
            self.dry_l[i] = self.delay_buf[d];
            self.dry_r[i] = self.delay_buf[d + 1];
            self.delay_buf[d] = l[i];
            self.delay_buf[d + 1] = r[i];
            self.delay_pos += 1;
            if self.delay_pos >= 15 {
                self.delay_pos = 0;
            }
        }
        self.reader.base = self.reader.base % self.l + self.l;

        let t_idx = self.kinds[0].current.max(0) as usize;
        let t_flat = self.st.slots[t_idx].flat;
        let scratch = self.p[8] as f64 / 65536.0 - 1.0;
        let scratching = scratch != 0.0
            || self.scratch_state.iter().any(|&v| (v - scratch).abs() > 5.96e-8);
        let time_on = (!t_flat && self.p[2] != 0)
            || self.frozen
            || self.click_off_l != 0.0
            || self.click_off_r != 0.0
            || hold_start
            || scratching;

        if time_on {
            let step = self.step;
            {
                let pts = &self.st.slots[t_idx].points;
                self.kinds[0].player.render(pts, &mut self.pos, n, step);
            }
            if scratching {
                for i in 0..n {
                    let mut x = scratch;
                    for stage in &mut self.scratch_state {
                        let c = if x > *stage { self.scratch_up } else { self.scratch_down };
                        *stage = x + c * (*stage - x);
                        x = *stage;
                    }
                    self.pos[i] = 0.0f64.max(self.pos[i] + x);
                }
            }
            let fading = self.fade_left > 0;
            if fading {
                self.pos_copy[..n].copy_from_slice(&self.pos[..n]);
            }
            for v in self.pos[..n].iter_mut() {
                *v *= self.span;
            }
            if self.reset_pending {
                self.prev_pos = self.pos[0];
            }
            let mut per_sample = false;
            let mut taps = 8;
            if self.quality < 9 {
                if declick {
                    for i in 0..n {
                        let pv = self.pos[i];
                        self.spd[i] = (pv - self.prev_pos) as f32;
                        self.prev_pos = pv;
                    }
                    for v in self.spd[..n].iter_mut() {
                        *v = (*v + 1.0).abs();
                    }
                }
                self.prev_pos = self.pos[n - 1];
                self.reader.set_cutoff(1.0);
            } else {
                for i in 0..n {
                    let pv = self.pos[i];
                    self.gain[i] = (pv - self.prev_pos) as f32;
                    self.prev_pos = pv;
                }
                for v in self.gain[..n].iter_mut() {
                    *v = (*v + 1.0).abs();
                }
                if declick {
                    self.spd[..n].copy_from_slice(&self.gain[..n]);
                }
                self.reader.speed.run(&mut self.gain, n);
                let (mut mn, mut mx) = (self.gain[0], self.gain[0]);
                for &v in &self.gain[1..n] {
                    mn = mn.min(v);
                    mx = mx.max(v);
                }
                let eps = 5.96046448e-08f32;
                per_sample = eps + 1.0 < mx;
                if !per_sample {
                    self.reader.set_cutoff(1.0);
                    taps = if 1.0 - eps <= mn { 8 } else { 16 };
                } else {
                    taps = 16;
                    for i in 0..n {
                        let sp = self.gain[i].max(1.0) as f64;
                        self.cutoffs[i] = PI / sp;
                        self.ccs[i] = self.cutoffs[i].cos() * 2.0;
                    }
                }
            }
            self.reader.set_taps(taps);
            let l32 = self.l;
            read(
                &self.ring,
                l32,
                &mut self.reader,
                &self.pos,
                &mut self.time_l,
                &mut self.time_r,
                n,
                per_sample,
                &self.cutoffs,
                &self.ccs,
            );
            if fading {
                let fs = self.fade_span;
                for v in self.pos_copy[..n].iter_mut() {
                    *v *= fs;
                }
                read(
                    &self.ring,
                    l32,
                    &mut self.fade_reader,
                    &self.pos_copy,
                    &mut self.old_l,
                    &mut self.old_r,
                    n,
                    per_sample,
                    &self.cutoffs,
                    &self.ccs,
                );
                let len = (self.fade_len as usize).min(n);
                for i in 0..n {
                    let mut w = i as f64 / len as f64;
                    w = w.clamp(0.0, 1.0);
                    let o = 1.0 - w;
                    self.time_l[i] = (self.time_l[i] as f64 * w + self.old_l[i] as f64 * o) as f32;
                    self.time_r[i] = (self.time_r[i] as f64 * w + self.old_r[i] as f64 * o) as f32;
                }
                self.fade_left = 0;
            }
            if declick {
                if hold_start {
                    self.spd[0] = self.jump_level * 2.0;
                }
                let lim = self.jump_level.to_bits() as i32;
                for i in 0..n {
                    if lim < self.spd[i].to_bits() as i32 {
                        self.click_off_l = (self.click_off_l + self.prev_out_l) - self.time_l[i];
                        self.click_off_r = (self.click_off_r + self.prev_out_r) - self.time_r[i];
                    }
                    self.prev_out_l = self.time_l[i];
                    self.prev_out_r = self.time_r[i];
                    self.time_l[i] += self.click_off_l;
                    self.time_r[i] += self.click_off_r;
                    self.click_off_l *= self.click_decay;
                    self.click_off_r *= self.click_decay;
                }
                let flush = |v: &mut f32| {
                    if v.to_bits().wrapping_mul(2) < (5.96046448e-08f32).to_bits().wrapping_mul(2) {
                        *v = 0.0;
                    }
                };
                flush(&mut self.click_off_l);
                flush(&mut self.click_off_r);
            }
            if self.p[2] != 256 {
                let m = self.p[2] as f32 * 0.00390625;
                for i in 0..n {
                    self.time_l[i] = self.time_l[i] * m + self.dry_l[i] * (1.0 - m);
                    self.time_r[i] = self.time_r[i] * m + self.dry_r[i] * (1.0 - m);
                }
            }
        } else {
            let step = self.step;
            {
                let pts = &self.st.slots[t_idx].points;
                self.kinds[0].player.advance(pts, n as f64 * step);
            }
            self.prev_pos = self.span;
            self.reader.base = self.reader.base.wrapping_add(n as u32);
            self.fade_left = 0;
        }

        // volume
        let v_idx = self.kinds[1].current.max(0) as usize;
        let v_flat = self.st.slots[SLOTS_PER_KIND + v_idx].flat;
        let step = self.step;
        if !v_flat && self.p[3] != 0 {
            {
                let pts = &self.st.slots[SLOTS_PER_KIND + v_idx].points;
                self.kinds[1].player.render_f32(pts, &mut self.gain, n, step);
            }
            let tk = self.tension_k;
            if tk != 0.0 {
                let rising = tk.to_bits() & 0x8000_0000 == 0;
                let (ln, inv) = (self.tension_ln, self.tension_inv);
                for v in self.gain[..n].iter_mut() {
                    let mut x = *v;
                    if rising {
                        x = 1.0 - x;
                    }
                    x *= ln;
                    x = exp11(x) + (-1.0);
                    x *= inv;
                    if rising {
                        x = 1.0 - x;
                    }
                    *v = x;
                }
            }
            if self.p[3] != 256 {
                let m = self.p[3] as f32 * 0.00390625;
                for v in self.gain[..n].iter_mut() {
                    *v = *v * m + (1.0 - m);
                }
            }
        } else {
            {
                let pts = &self.st.slots[SLOTS_PER_KIND + v_idx].points;
                self.kinds[1].player.advance(pts, n as f64 * step);
            }
            self.gain[..n].fill(1.0);
        }
        if self.reset_pending {
            let g0 = self.gain[0] as f64;
            for f in &mut self.vol_follow {
                f.state = g0;
            }
        }
        for f in &mut self.vol_follow {
            f.run(&mut self.gain, n);
        }
        for i in 0..n {
            let (ol, or) = if time_on { (self.time_l[i], self.time_r[i]) } else { (self.dry_l[i], self.dry_r[i]) };
            l[i] = self.gain[i] * ol;
            r[i] = self.gain[i] * or;
        }
        if self.st.options[4] != 0 {
            let (c2, c1) = (self.dc_c2 as f64, self.dc_c1 as f64);
            for i in 0..n {
                let x = l[i] as f64;
                self.dc_v[0] += (x - self.dc_s[0]) * c2;
                self.dc_s[0] += self.dc_v[0];
                self.dc_v[0] *= c1;
                l[i] = (x - self.dc_s[0]) as f32;
                let x = r[i] as f64;
                self.dc_v[1] += (x - self.dc_s[1]) * c2;
                self.dc_s[1] += self.dc_v[1];
                self.dc_v[1] *= c1;
                r[i] = (x - self.dc_s[1]) as f32;
            }
            let keep = |v: f64| if v.abs() <= 5.96046448e-08f32 as f64 { 0.0 } else { v };
            for c in 0..2 {
                self.dc_v[c] = keep(self.dc_v[c]);
                self.dc_s[c] = keep(self.dc_s[c]);
            }
        }
        self.last_l = l[n - 1];
        self.last_r = r[n - 1];
        self.reset_pending = false;
    }
}

/// Where each kind's envelope is now (round 190ih). Read after [`Engine::process`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Live {
    pub playing: bool,
    /// [0] time, [1] volume, 0 … 1 of the 4 beats.
    pub position: [f64; 2],
    /// The slot each kind plays and the slot queued (-1 = none).
    pub slot: [i32; 2],
    pub queued: [i32; 2],
}

/// The Gross Beat engine, also usable without the [`Effect`] wrapper (tools and tests). Host
/// model: the plugin is "playing" between [`Engine::start`] and [`Engine::stop`]; the song
/// position is given in FL ticks (PPQ of the state) at every block start.
pub struct Engine {
    inner: Box<Impl>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self { inner: Box::new(Impl::new()) }
    }

    pub fn load(&mut self, state: &State, ppq: i32) -> bool {
        self.inner.load(state, ppq);
        true
    }

    /// An edited state (same PPQ) taken while running: slots, options and per-slot settings
    /// change in place, the buffer and the playing slots' positions are kept.
    pub fn update(&mut self, state: &State) -> bool {
        self.inner.loaded && self.inner.update(state)
    }

    pub fn prepare(&mut self, sample_rate: i32, max_block: usize) {
        self.inner.prepare(sample_rate, max_block);
    }

    pub fn set_tempo(&mut self, bpm: f32) {
        if bpm <= 0.0 || bpm == self.inner.tempo {
            return;
        }
        self.inner.tempo = bpm;
        self.inner.timing();
    }

    pub fn set_param(&mut self, index: usize, raw: i32) {
        self.inner.set_param(index, raw);
    }

    pub fn start(&mut self, ticks: f64) {
        self.inner.start(ticks);
    }

    pub fn stop(&mut self) {
        self.inner.stop();
    }

    /// Song position changed while playing (re-sync).
    pub fn jump(&mut self, ticks: f64) {
        self.inner.host_ticks = ticks;
        if self.inner.enabled {
            self.inner.resync();
        }
    }

    pub fn playing(&self) -> bool {
        self.inner.enabled
    }

    /// In place on the two channels; `ticks` = song position at the block start.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, ticks: f64) {
        self.inner.process(left, right, n, ticks);
    }

    pub fn live(&self) -> Live {
        let mut out = Live { playing: self.inner.enabled, ..Live::default() };
        for k in 0..2 {
            let kind = &self.inner.kinds[k];
            out.slot[k] = kind.current;
            out.queued[k] = if kind.pending_time != INT_MAX { kind.pending_index } else { -1 };
            if kind.current >= 0 {
                let pts = &self.inner.current_slot(k).points;
                out.position[k] = player_beat(&kind.player, pts) / BAR_LENGTH;
            }
        }
        out
    }
}

/// The player's place in its envelope, in beats.
fn player_beat(player: &Player, p: &[Point]) -> f64 {
    if p.is_empty() {
        return 0.0;
    }
    let idx = player.idx.min(p.len() - 1);
    let mut x = 0.0;
    for point in &p[..idx] {
        x += point.dx;
    }
    x += player.phase.clamp(0.0, 1.0) * p[idx].dx.max(0.0);
    x.clamp(0.0, BAR_LENGTH)
}

// ---------------------------------------------------------------------------------------------------------------
// LYNX effect wrapper

/// The exact effect slot for an FL state (`None` if the state cannot be read).
pub fn slot_from_fl(fl_state: &[u8], ppq: i32) -> Option<EffectSlot> {
    let s = parse_state(fl_state)?;
    let mut slot = EffectSlot { kind: EffectKind::GrossBeat, ..EffectSlot::default() };
    for (i, p) in slot.params.iter_mut().take(PARAM_COUNT).enumerate() {
        *p = param_from_raw(i, s.params[i]);
    }
    slot.state = pack(fl_state, ppq).into();
    Some(slot)
}

/// MIDI control of the slots: the running effect publishes each pick here (audio thread:
/// slots first, then `serial`); the engine's timer writes it into the slot's parameter.
#[derive(Debug)]
pub struct MidiPicks {
    /// The slot each kind plays after the last pick (-1 = none yet).
    pub time_slot: AtomicI32,
    pub volume_slot: AtomicI32,
    /// Bumped after every pick.
    pub serial: AtomicU32,
    /// The serial the message thread last wrote into the parameters.
    pub taken: AtomicU32,
}

impl Default for MidiPicks {
    fn default() -> Self {
        Self {
            time_slot: AtomicI32::new(-1),
            volume_slot: AtomicI32::new(-1),
            serial: AtomicU32::new(0),
            taken: AtomicU32::new(0),
        }
    }
}

impl MidiPicks {
    pub fn slot_of(&self, kind: usize) -> i32 {
        let a = if kind == 0 { &self.time_slot } else { &self.volume_slot };
        a.load(Ordering::Relaxed)
    }
}

/// The parameter changes that bring a slot's Time slot / Volume slot parameters to the picked
/// slots, as (parameter index, value) pairs; empty when they already match.
pub fn params_for_picks(picks: &MidiPicks, params: &EffectParams) -> Vec<(usize, f32)> {
    let mut out = Vec::new();
    for kind in 0..2 {
        let slot = picks.slot_of(kind);
        if slot >= 0 && slot < SLOTS_PER_KIND as i32 && raw_from_param(kind, params[kind]) != slot {
            out.push((kind, param_from_raw(kind, slot)));
        }
    }
    out
}

#[derive(Clone, Copy, Default)]
struct Note {
    key: i32,
    velocity: i32,
    channel: i32,
}

struct GrossBeatEffect {
    state: State,
    incoming: State,
    incoming_full: AtomicBool,
    engine: Engine,
    ok: bool,
    fl_ppq: i32,
    sample_rate: i32,
    raw: [i32; PARAM_COUNT],
    song_ticks: f64,
    last_ticks: f64,
    expected: f64,
    queue: [Note; 256],
    queued: usize,
    midi: MidiSlots,
    midi_trigger: bool,
    key_held: [bool; 2 * SLOTS_PER_KIND],
    current: [i32; 2],
    picked_at: [[i64; SLOTS_PER_KIND]; 2],
    samples_done: i64,
    picks: MidiPicks,
    live: [f32; 7],
}

impl GrossBeatEffect {
    fn new(container: &[u8]) -> Self {
        // an empty (new) or unreadable container plays LYNX's factory bank instead of passing
        let mut ppq = 96;
        let state = editable_state(container, Some(&mut ppq));
        let mut engine = Engine::new();
        engine.load(&state, ppq);
        let raw = state.params;
        let mut e = Self {
            incoming: state.clone(),
            state,
            incoming_full: AtomicBool::new(false),
            engine,
            ok: true,
            fl_ppq: ppq,
            sample_rate: 44100,
            raw,
            song_ticks: 0.0,
            last_ticks: -1.0,
            expected: 0.0,
            queue: [Note::default(); 256],
            queued: 0,
            midi: MidiSlots::default(),
            midi_trigger: true,
            key_held: [false; 2 * SLOTS_PER_KIND],
            current: [raw[0], raw[1]],
            picked_at: [[i64::MIN / 2; SLOTS_PER_KIND]; 2],
            samples_done: 0,
            picks: MidiPicks::default(),
            live: [0.0; 7],
        };
        e.take_midi_settings();
        e
    }

    fn take_midi_settings(&mut self) {
        self.midi_trigger = self.state.midi_trigger;
        for (k, held) in self.key_held.iter_mut().enumerate() {
            *held = self.state.slots[k].key_held;
        }
    }

    fn publish_live(&mut self) {
        let s = self.engine.live();
        self.live[0] = if s.playing { 1.0 } else { 0.0 };
        for k in 0..2 {
            self.live[1 + k] = s.position[k] as f32;
            self.live[3 + k] = (s.slot[k] + 1) as f32;
            self.live[5 + k] = (s.queued[k] + 1) as f32;
        }
    }
}

impl Effect for GrossBeatEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate.round() as i32;
        if self.ok {
            self.engine.prepare(self.sample_rate, 4096);
        }
        self.last_ticks = -1.0;
    }

    fn reset(&mut self) {
        if self.ok {
            self.engine.stop();
        }
        self.last_ticks = -1.0;
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_ticks = ticks;
    }

    fn midi_note(&mut self, key: i32, velocity: i32, midi_channel: i32) {
        if self.queued < self.queue.len() {
            self.queue[self.queued] = Note { key, velocity, channel: midi_channel };
            self.queued += 1;
        }
    }

    fn accept_state(&mut self, bytes: &[u8]) -> bool {
        let mut ppq = 96;
        let s = if bytes.is_empty() {
            Some(factory_state())
        } else {
            unpack(bytes).and_then(|(fl, q)| {
                ppq = q;
                parse_state(&fl)
            })
        };
        let Some(s) = s else {
            return false;
        };
        if ppq != self.fl_ppq {
            return false;
        }
        for slot in &s.slots {
            if slot.points.is_empty() || slot.points.len() > MAX_EDIT_POINTS {
                return false;
            }
        }
        let mut wait = 0;
        while self.incoming_full.load(Ordering::Acquire) {
            if wait >= 30 {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
            wait += 1;
        }
        self.incoming = s;
        self.incoming_full.store(true, Ordering::Release);
        true
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
        if !self.ok {
            return;
        }
        if self.incoming_full.load(Ordering::Acquire) {
            self.engine.update(&self.incoming);
            self.state = self.incoming.clone();
            self.take_midi_settings();
            self.incoming_full.store(false, Ordering::Release);
        }
        for i in 0..PARAM_COUNT {
            let v = raw_from_param(i, params[i]);
            if v == self.raw[i] {
                continue;
            }
            self.raw[i] = v;
            // a slot MIDI picked comes back as the parameter: the slot already playing is not
            // selected again; a pick a later note replaced within the last half second is an
            // out-of-date echo, not a click
            if i < 2 && (0..SLOTS_PER_KIND as i32).contains(&v) {
                if v == self.current[i] {
                    continue;
                }
                if self.samples_done - self.picked_at[i][v as usize]
                    < (self.sample_rate / 2) as i64
                {
                    continue;
                }
            }
            self.engine.set_param(i, v);
            if i < 2 {
                self.current[i] = v;
            }
        }
        let key_held = self.key_held;
        for e in 0..self.queued {
            let ev = self.queue[e];
            if !self.midi_trigger {
                continue;
            }
            let (kind, slot) = self.midi.note(
                ev.velocity > 0,
                ev.channel,
                ev.key,
                self.current,
                |k, s| key_held[(k * SLOTS_PER_KIND as i32 + s) as usize],
            );
            if kind >= 0 {
                let k = kind as usize;
                self.current[k] = slot;
                self.engine.set_param(k, slot);
                self.picked_at[k][slot as usize] = self.samples_done;
                let a = if k == 0 { &self.picks.time_slot } else { &self.picks.volume_slot };
                a.store(slot, Ordering::Relaxed);
                self.picks.serial.fetch_add(1, Ordering::Release);
            }
        }
        self.queued = 0;
        self.engine.set_tempo(bpm as f32);
        let fl_ticks = self.song_ticks / PPQ as f64 * self.fl_ppq as f64;
        // LYNX's transport: a moving song position is FL's "playing"; a position that does not
        // follow the previous block is a jump (FL re-syncs the slots)
        let moving = self.last_ticks < 0.0 || self.song_ticks != self.last_ticks;
        if !moving {
            self.engine.stop();
        } else if !self.engine.playing() {
            self.engine.start(fl_ticks);
        } else if (self.song_ticks - self.expected).abs() > 1.0 {
            self.engine.jump(fl_ticks);
        }
        self.last_ticks = self.song_ticks;
        self.expected = self.song_ticks + n as f64 * bpm / 60.0 * PPQ as f64 / self.sample_rate as f64;
        self.engine.process(left, right, n, fl_ticks);
        self.samples_done += n as i64;
        self.publish_live();
    }

    fn control_output(&self, output: usize) -> f32 {
        self.live.get(output).copied().unwrap_or(0.0)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// A running Gross Beat for an LXGB container (an empty container plays the factory bank).
pub fn make(container: &[u8]) -> Box<dyn Effect> {
    Box::new(GrossBeatEffect::new(container))
}

/// The running Gross Beat's MIDI-pick bridge, or `None` when the effect is not one.
pub fn midi_picks_of(effect: &mut dyn Effect) -> Option<&MidiPicks> {
    effect.as_any_mut().downcast_mut::<GrossBeatEffect>().map(|g| &g.picks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_slots_are_named_and_used() {
        let state = factory_state();
        let mut names = std::collections::HashSet::new();
        let (mut time, mut volume) = (0, 0);
        for i in 0..2 * SLOTS_PER_KIND {
            let slot = &state.slots[i];
            if slot.name.is_empty() {
                continue;
            }
            assert!(names.insert(slot.name.clone()), "duplicate name {}", slot.name);
            let levels = render_slot(slot, 256);
            let lo = levels.iter().cloned().fold(f32::INFINITY, f32::min);
            let hi = levels.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
            assert!(hi - lo > 1.0e-3 || slot.name == "Mute");
            assert!(lo >= -1.0e-4 && hi <= 1.0 + 1.0e-4, "{}: {lo}…{hi}", slot.name);
            if i < SLOTS_PER_KIND { time += 1 } else { volume += 1 }
        }
        assert!(time >= 24 && volume >= 29);
    }

    #[test]
    fn new_instance_slot_names() {
        let fresh = factory_container();
        assert!(!fresh.is_empty());
        let volume_names = slot_names(&fresh, true);
        let time_names = slot_names(&fresh, false);
        assert_eq!(volume_names.len(), 36);
        assert_eq!(time_names.len(), 36);
        assert!(volume_names[0].is_empty() && time_names[0].is_empty());
        assert!(volume_names.iter().position(|n| n == "Gate 1/4 beat").unwrap() > 0);
        assert!(time_names.iter().position(|n| n == "Half speed").unwrap() > 0);
        let named = volume_names.iter().chain(time_names.iter()).filter(|n| !n.is_empty()).count();
        assert!(named >= 30);
        // an empty container shows the factory bank too
        assert_eq!(slot_names(&[], true), volume_names);
    }

    #[test]
    fn state_round_trip_is_exact() {
        let mut state = factory_state();
        state.slots[3].trigger_sync = 2;
        state.slots[3].position_sync = 0;
        state.slots[3].hold = 2;
        state.slots[3].link = true;
        state.slots[40].one_shot = true;
        state.slots[41].key_held = true;
        state.slots[42].name = "n".repeat(300); // a long name takes FL's 0xff + length form
        state.params[2] = 128;
        let bytes = write_state(&state);
        let parsed = parse_state(&bytes).expect("parsed");
        assert_eq!(write_state(&parsed), bytes);
        assert_eq!((parsed.slots[3].trigger_sync, parsed.slots[3].position_sync, parsed.slots[3].hold, parsed.slots[3].link), (2, 0, 2, true));
        assert!(parsed.slots[40].one_shot && parsed.slots[41].key_held);
        assert_eq!(parsed.slots[42].name.len(), 300);
        assert_eq!(parsed.params[2], 128);
        for k in 0..state.slots.len() {
            let a = edit_points(&state.slots[k]);
            let b = edit_points(&parsed.slots[k]);
            assert_eq!(a.len(), b.len());
            for i in 0..a.len() {
                assert!((a[i].x - b[i].x).abs() < 1e-12);
                assert_eq!((a[i].y, a[i].tension, a[i].curve_type), (b[i].y, b[i].tension, b[i].curve_type));
            }
        }
        // FL's empty instance: unnamed slots, sync on 4 beats, a flat hold bar
        let empty = empty_state();
        assert_eq!(empty.slots[0].trigger_sync, 5);
        assert_eq!(empty.slots[71].position_sync, 5);
        assert!(empty.slots[10].flat);
        assert_eq!(empty.options[6], 1);
        assert_eq!(empty.options[8], 1);
    }

    #[test]
    fn point_editing_writes_back() {
        let fresh = factory_container();
        let mut state = editable_state(&fresh, None);
        let slot = &mut state.slots[SLOTS_PER_KIND];
        let mut points = edit_points(slot);
        assert_eq!(points.len(), 2);
        assert_eq!((points[0].x, points[1].x), (0.0, BAR_BEATS));
        assert_eq!(points[0].y, 1.0);
        assert_eq!(points[1].curve_type, 2);
        // a hold point; at beat 2 down to 0 = the second half of the bar is muted
        let at = add_point(&mut points, 2.0, 0.0, 2, 0.0);
        assert_eq!((at, points.len(), points[1].curve_type), (1, 3, 2));
        set_points(slot, &points);
        assert!(!slot.flat);
        assert_eq!((level_at(slot, 1.0), level_at(slot, 2.5), level_at(slot, 3.9)), (1.0, 0.0, 0.0));
        let container = with_state(&fresh, &state);
        let back = editable_state(&container, None);
        assert_eq!(edit_points(&back.slots[SLOTS_PER_KIND]).len(), 3);

        // moving and deleting: the first point stays at 0, the last at 4 beats
        move_point(&mut points, 1, 9.0, 0.5);
        assert_eq!((points[1].x, points[1].y), (BAR_BEATS, 0.5));
        move_point(&mut points, 0, 3.0, 0.25);
        assert_eq!((points[0].x, points[0].y), (0.0, 0.25));
        assert!(!remove_point(&mut points, 0));
        assert!(!remove_point(&mut points, 2));
        assert!(remove_point(&mut points, 1));
        assert!(!remove_point(&mut points, 1));

        // the snap selector: off, 1/16, 1/12, 1/8, 1/6, 1/4, 1/3 beat
        assert_eq!(snap_step(0), 0.0);
        assert_eq!(snap_step(1), 1.0 / 16.0);
        assert_eq!(snap_step(3), 1.0 / 8.0);
        assert_eq!(snap_step(6), 1.0 / 3.0);
    }

    #[test]
    fn parameters_map_both_ways() {
        for index in 0..PARAM_COUNT {
            for raw in [RAW_MIN[index], RAW_MAX[index], (RAW_MIN[index] + RAW_MAX[index]) / 2] {
                assert_eq!(raw_from_param(index, param_from_raw(index, raw)), raw);
            }
        }
        assert_eq!(param_from_raw(0, 0), 0.0);
        assert_eq!(param_from_raw(0, 35), 1.0);
        assert_eq!(param_from_raw(SCRATCH_PARAM, 65536), 0.0); // FL's neutral
        assert_eq!(raw_from_param(SCRATCH_PARAM, 0.0), 65536);
    }

    #[test]
    fn envelope_file_round_trip() {
        let state = factory_state();
        let slot = &state.slots[SLOTS_PER_KIND + 9]; // Pump
        let bytes = write_envelope_file(slot);
        let back = read_envelope_file(&bytes).expect("read");
        let a = edit_points(slot);
        assert_eq!(a.len(), back.len());
        for i in 0..a.len() {
            assert!((a[i].x - back[i].x).abs() < 1e-12);
            assert_eq!(a[i].y, back[i].y);
        }
        assert!(read_envelope_file(&[0, 0, 0]).is_none());
    }

    #[test]
    fn smooth_editing_preparation() {
        let state = factory_state();
        let out = prepare_for_smooth_editing(&state.slots[9]);
        assert_eq!(out.len(), 5);
        assert!(out.iter().all(|p| p.curve_type == 10));
        assert_eq!(out.last().unwrap().x, BAR_BEATS);
        assert_eq!(out.last().unwrap().y, out[0].y);
    }

    #[test]
    fn clipboard_operations() {
        let points: Vec<EditPoint> = (0..=4)
            .map(|i| EditPoint { x: i as f64, y: 1.0 - i as f32 * 0.1, tension: 0.0, curve_type: 2 })
            .collect();
        let clip = copy_points(&points, &[1, 2]);
        assert_eq!(clip.points.len(), 2);
        assert_eq!((clip.points[0].x, clip.points[1].x), (0.0, 1.0));
        let (after, selected) = paste_insert(&points, &[2], &clip, 0.0);
        assert_eq!(selected, vec![2, 3, 4]);
        assert_eq!(after.len(), 6);
        let replaced = paste_replace(&points, &[1, 2], &clip);
        assert_eq!(replaced.0.len(), 5);
        let (dup, sel) = duplicate_points(&points, &[1, 2]);
        assert_eq!(dup.len(), 6);
        assert_eq!(sel, vec![3, 4]);
        let cut = cut_points(&points, &[1, 2]);
        assert_eq!(cut.len(), 3);
        // the bar's end is always the last point
        assert_eq!(cut.last().unwrap().x, BAR_BEATS);
    }

    #[test]
    fn levels_become_envelope_points() {
        let mut peaks = vec![0.0f32; 200];
        for (i, p) in peaks.iter_mut().enumerate() {
            *p = if (40..80).contains(&i) { 1.0 } else { 0.0 };
        }
        let pts = envelope_from_levels(&peaks, 110);
        assert!(pts.len() <= 110);
        assert_eq!((pts.first().unwrap().x, pts.last().unwrap().x), (0.0, BAR_BEATS));
        // dense where the level moves, sparse on the flat parts
        let inside = pts.iter().filter(|p| p.x > 1.0 && p.x < 2.0).count();
        let flat = pts.iter().filter(|p| p.x < 0.5).count();
        assert!(inside > flat);
    }

    #[test]
    fn factory_bytes_match_the_cpp_render() {
        // FNV-1a of the C++ core/GrossBeat's factory container and of writeState(factoryState());
        // the port reproduced both byte for byte (and every slot's rendered levels within 1e-6).
        fn fnv(b: &[u8]) -> u64 {
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for &x in b {
                h ^= x as u64;
                h = h.wrapping_mul(0x100_0000_01b3);
            }
            h
        }
        assert_eq!(fnv(&factory_container()), 0x2b43_b864_09fc_4601);
        assert_eq!(fnv(&write_state(&factory_state())), 0xea06_faa8_ebd2_43b5);
    }

    // GrossBeat168mTests.inc: gb168_new_instance_has_factory_slots_that_sound (the render part)
    #[test]
    fn factory_slots_sound_as_the_cpp() {
        fn render(state: &State, time_slot: i32, volume_slot: i32, samples: usize) -> Vec<f32> {
            let mut e = Engine::new();
            assert!(e.load(state, 96));
            e.prepare(48000, 512);
            e.set_tempo(120.0);
            e.set_param(0, time_slot);
            e.set_param(1, volume_slot);
            e.set_param(4, 0); // no smoothing: the gate edges stay sharp
            e.set_param(5, 0);
            e.start(0.0);
            let tps = 120.0 / 60.0 * 96.0 / 48000.0;
            let mut out = vec![0.0f32; samples];
            let mut done = 0usize;
            while done < samples {
                let n = 512.min(samples - done);
                let mut l = vec![1.0f32; n];
                let mut r = vec![1.0f32; n];
                e.process(&mut l, &mut r, n, done as f64 * tps);
                out[done..done + n].copy_from_slice(&l);
                done += n;
            }
            out
        }

        let fresh = factory_state();
        let gate = slot_names(&factory_container(), true).iter().position(|n| n == "Gate 1/4 beat").unwrap() as i32;
        let out = render(&fresh, 0, gate, 100000);
        assert_eq!(out[15 + 1000], 1.0);
        assert_eq!(out[15 + 4000], 0.0);
        assert_eq!(out[15 + 7000], 1.0);
        assert_eq!(out[15 + 10000], 0.0);
        // the default selection passes the input, 15 samples late (FL's dry path)
        let straight = render(&fresh, 0, 0, 20000);
        assert_eq!((straight[14], straight[15], straight[19999]), (0.0, 1.0, 1.0));
        // an old project's Gross Beat with no state at all plays the factory bank too
        let legacy = render(&fresh, 0, gate, 20000);
        assert_eq!(legacy[15 + 4000], 0.0);
    }

    // GrossBeat168mTests.inc: gb168_running_effect_takes_an_edit
    #[test]
    fn running_engine_takes_an_edit_in_place() {
        let mut state = factory_state();
        let mut e = Engine::new();
        assert!(e.load(&state, 96));
        e.prepare(48000, 512);
        e.set_tempo(120.0);
        e.set_param(0, 0);
        e.set_param(1, 0);
        e.set_param(4, 0);
        e.set_param(5, 0);
        e.start(0.0);
        let tps = 120.0 / 60.0 * 96.0 / 48000.0;
        let mut done = 0usize;
        let block = |e: &mut Engine, done: &mut usize| {
            let mut l = vec![1.0f32; 512];
            let mut r = vec![1.0f32; 512];
            e.process(&mut l, &mut r, 512, *done as f64 * tps);
            *done += 512;
            l
        };
        let mut l = Vec::new();
        for _ in 0..20 {
            l = block(&mut e, &mut done);
        }
        assert_eq!(l[100], 1.0);
        // mute volume slot 1 from beat 0: every level 0, taken in place (buffer and position kept)
        set_points(
            &mut state.slots[SLOTS_PER_KIND],
            &[EditPoint { x: 0.0, y: 0.0, tension: 0.0, curve_type: 2 }, EditPoint { x: BAR_BEATS, y: 0.0, tension: 0.0, curve_type: 2 }],
        );
        assert!(e.update(&state));
        let l = block(&mut e, &mut done);
        assert_eq!((l[100], l[511]), (0.0, 0.0));
        // a slot with more points than the running engine keeps: rebuild instead
        let many: Vec<EditPoint> = (0..=MAX_EDIT_POINTS + 4)
            .map(|i| EditPoint {
                x: BAR_BEATS * i as f64 / (MAX_EDIT_POINTS + 4) as f64,
                y: (i % 2) as f32,
                tension: 0.0,
                curve_type: 2,
            })
            .collect();
        set_points(&mut state.slots[5], &many);
        assert!(!e.update(&state));
    }

    #[test]
    fn midi_keys_select_slots() {
        assert_eq!(slot_for_key(60), (0, 0));
        assert_eq!(slot_for_key(95), (0, 35));
        assert_eq!(slot_for_key(24), (1, 0));
        assert_eq!(slot_for_key(59), (1, 35));
        assert_eq!(slot_for_key(96), (-1, -1));
        let mut m = MidiSlots::default();
        assert_eq!(m.note(true, 0, 60, [-1, -1], |_, _| false), (0, 0));
        assert_eq!(m.note(true, 0, 24, [-1, -1], |_, _| false), (1, 0));
        assert_eq!(m.note(false, 0, 60, [-1, -1], |_, _| false), (-1, -1));
        // a key-held slot goes back to the previous one
        let held = |k: i32, s: i32| k == 0 && (s == 5 || s == 7);
        assert_eq!(m.note(true, 1, 60 + 5, [0, -1], held), (0, 5));
        assert_eq!(m.note(true, 1, 60 + 7, [0, -1], held), (0, 7));
        assert_eq!(m.note(false, 1, 60 + 7, [0, -1], held), (0, 5));
        m.clear();
        assert_eq!(m.note(false, 1, 60 + 5, [0, -1], held), (-1, -1));
    }
}
