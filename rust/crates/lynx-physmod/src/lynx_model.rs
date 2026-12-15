//! Port of `src/core/physmod/LynxModel.h` and `LynxModel.cpp`.
//!
//! LYNX Model: mallets on a shared modal core (see `lynx_dsp::physmod::modal_bank`).
//! The parameter tables are compiled in (`crate::tables`), parsed at first use.
//! The C++ instrument plumbing (`Instrument`, `ChannelDef`, the bank and catalog)
//! belongs to the engine crate; this module is the self-contained engine and the
//! table / interpolation layer.

use std::sync::OnceLock;

use lynx_dsp::physmod::modal_bank::modal_energy;

pub use lynx_dsp::physmod::modal_bank::{
    modes_use_avx, run_modes, run_modes_baseline, ModalBank, LANE_GROUP, MAX_BLOCK, MAX_MODES,
};

use crate::tables;

pub const MODEL_COUNT: usize = 6;
pub const MAX_VOICES: usize = 32;

/// `lm::Model`.
pub mod model {
    pub const MARIMBA: i32 = 0;
    pub const VIBRAPHONE: i32 = 1;
    pub const XYLOPHONE: i32 = 2;
    pub const GLOCKENSPIEL: i32 = 3;
    pub const TUBULAR_BELLS: i32 = 4;
    pub const KALIMBA: i32 = 5;
}

/// `lm::p`: parameter indexes in a channel's model parameters.
pub mod p {
    pub const MODEL: usize = 0;
    pub const HARDNESS: usize = 1;
    pub const POSITION: usize = 2;
    pub const DAMPING: usize = 3;
    pub const RESONATOR: usize = 4;
    pub const MOTOR: usize = 5;
    pub const RELEASE: usize = 6;
    pub const TONE: usize = 7;
    pub const VELOCITY: usize = 8;
    pub const VOLUME: usize = 9;
    pub const NOISE: usize = 10;
    pub const COUNT: usize = 11;
}

pub const PARAM_COUNT: usize = p::COUNT;
pub const STATE_SIZE: usize = PARAM_COUNT;

const TWO_PI: f64 = 6.283_185_307_179_586_476_925;
const H_DRIVE: f64 = 0.1; // modes the contact pulse reaches less than this get a kick

// ---------------------------------------------------------------------------
// Tables

#[derive(Clone, Copy, Debug)]
pub struct TableMode {
    pub ratio: f32,
    pub amp_db: f32,
    pub t60: f32,
    pub shape: u8,
    pub invert: bool,
    pub family: u8,
}

impl Default for TableMode {
    fn default() -> Self {
        Self { ratio: 1.0, amp_db: 0.0, t60: 1.0, shape: 0, invert: false, family: 0 }
    }
}

pub const ABSOLUTE_FAMILY: u8 = 255;

#[derive(Clone, Copy, Debug)]
pub struct TableAnchor {
    pub key: f32,
    pub velocity: f32,
    pub gain_db: f32,
    pub contact: f32,
    pub noise_db: f32,
    pub noise_hz: f32,
    pub noise_q: f32,
    pub noise_ms: f32,
    pub rise_ms: f32,
    pub first: u16,
    pub count: u16,
}

impl Default for TableAnchor {
    fn default() -> Self {
        Self {
            key: 60.0,
            velocity: 1.0,
            gain_db: 0.0,
            contact: 0.0005,
            noise_db: -60.0,
            noise_hz: 2000.0,
            noise_q: 1.0,
            noise_ms: 10.0,
            rise_ms: 0.0,
            first: 0,
            count: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub model: i32,
    pub beam: i32,
    pub noise_order: i32,
    pub fade: i32,
    pub onset: i32,
    pub pos_ref: f32,
    pub pos_u0: f32,
    pub pos_u1: f32,
    pub gain_offset_db: f32,
    pub provenance: [u8; 8],
    pub anchors: Vec<TableAnchor>,
    pub modes: Vec<TableMode>,
    pub bytes: usize,
}

fn half_to_float(h: u16) -> f32 {
    let sign = ((h >> 15) as u32) << 31;
    let mut exp = ((h >> 10) & 0x1f) as u32;
    let mut man = (h & 0x3ff) as u32;
    let bits;
    if exp == 0 {
        if man == 0 {
            bits = sign;
        } else {
            exp = 127 - 15 + 1;
            while man & 0x400 == 0 {
                man <<= 1;
                exp = exp.wrapping_sub(1);
            }
            bits = sign | (exp << 23) | ((man & 0x3ff) << 13);
        }
    } else if exp == 31 {
        bits = sign | 0x7f80_0000 | (man << 13);
    } else {
        bits = sign | (exp.wrapping_sub(15).wrapping_add(127) << 23) | (man << 13);
    }
    f32::from_bits(bits)
}

fn u16_at(p: &[u8]) -> u16 {
    u16::from_le_bytes([p[0], p[1]])
}

fn f32_at(p: &[u8]) -> f32 {
    f32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

fn f16_at(p: &[u8]) -> f32 {
    half_to_float(u16_at(p))
}

// a table that still plays (one sine) when a compiled-in table could not be read
fn fallback_table(model: i32) -> Table {
    let mut t = Table { model, ..Table::default() };
    let mut a = TableAnchor::default();
    a.count = 1;
    t.anchors.push(a);
    t.modes.push(TableMode::default());
    t
}

/// `lm::parseTable`.
pub fn parse_table(d: &[u8], mut error: Option<&mut String>) -> Option<Table> {
    let mut fail = |why: &str| -> Option<Table> {
        if let Some(e) = error.as_deref_mut() {
            *e = why.to_string();
        }
        None
    };
    if d.len() < 40 || &d[0..4] != b"LPM1" {
        return fail("not an LPM1 table");
    }
    if u16_at(&d[4..]) != 1 {
        return fail("unknown LPM version");
    }
    let mut t = Table::default();
    t.model = u16_at(&d[6..]) as i32;
    let anchors = u16_at(&d[8..]) as usize;
    let modes = u16_at(&d[10..]) as usize;
    t.beam = d[12] as i32;
    t.noise_order = if d[13] == 2 { 2 } else { 1 };
    t.onset = if d[14] == 1 || d[14] == 2 { d[14] as i32 } else { 0 };
    t.fade = if d[15] == 1 { 1 } else { 0 };
    t.pos_ref = f32_at(&d[16..]);
    t.pos_u0 = f32_at(&d[20..]);
    t.pos_u1 = f32_at(&d[24..]);
    t.gain_offset_db = f32_at(&d[28..]);
    t.provenance.copy_from_slice(&d[32..40]);
    if t.model < 0
        || t.model >= MODEL_COUNT as i32
        || anchors == 0
        || d.len() != 40 + 32 * anchors + 10 * modes
    {
        return fail("bad LPM size or model");
    }
    for i in 0..anchors {
        let a = &d[40 + 32 * i..];
        let mut x = TableAnchor::default();
        x.key = f32_at(a);
        x.velocity = f32_at(&a[4..]);
        x.gain_db = f32_at(&a[8..]);
        x.contact = f32_at(&a[12..]);
        x.noise_db = f16_at(&a[16..]);
        x.noise_hz = f16_at(&a[18..]);
        x.noise_q = f16_at(&a[20..]);
        x.noise_ms = f16_at(&a[22..]);
        x.first = u16_at(&a[24..]);
        x.count = u16_at(&a[26..]);
        x.rise_ms = f32_at(&a[28..]);
        if !x.rise_ms.is_finite() || x.rise_ms < 0.0 || x.rise_ms > 200.0 {
            return fail("bad LPM anchor");
        }
        if x.first as i32 + x.count as i32 > modes as i32
            || !x.key.is_finite()
            || !x.gain_db.is_finite()
            || !(x.contact > 0.0)
        {
            return fail("bad LPM anchor");
        }
        if let Some(prev) = t.anchors.last() {
            if x.key < prev.key || (x.key == prev.key && x.velocity < prev.velocity) {
                return fail("LPM anchors out of order");
            }
        }
        t.anchors.push(x);
    }
    for i in 0..modes {
        let m = &d[40 + 32 * anchors + 10 * i..];
        let mut x = TableMode::default();
        x.ratio = f32_at(m);
        x.amp_db = f16_at(&m[4..]);
        x.t60 = f16_at(&m[6..]);
        x.shape = m[8] & 0x7f;
        x.invert = m[8] & 0x80 != 0;
        x.family = m[9];
        if !(x.ratio > 0.0) || !x.ratio.is_finite() || !(x.t60 > 0.0) || !x.amp_db.is_finite() {
            return fail("bad LPM mode");
        }
        t.modes.push(x);
    }
    t.bytes = d.len();
    Some(t)
}

/// `lm::builtInTable`.
pub fn built_in_table(model: i32) -> &'static Table {
    static TABLES: OnceLock<[Table; MODEL_COUNT]> = OnceLock::new();
    let tables = TABLES.get_or_init(|| {
        std::array::from_fn(|i| match parse_table(tables::BUILT_IN[i], None) {
            Some(t) if t.model == i as i32 => t,
            _ => fallback_table(i as i32),
        })
    });
    &tables[model.clamp(0, MODEL_COUNT as i32 - 1) as usize]
}

/// `lm::builtInTableBytes`.
pub fn built_in_table_bytes(model: i32) -> usize {
    tables::BUILT_IN[model.clamp(0, MODEL_COUNT as i32 - 1) as usize].len()
}

/// `lm::tableMemoryBytes`.
pub fn table_memory_bytes(t: &Table) -> usize {
    std::mem::size_of::<Table>()
        + t.anchors.capacity() * std::mem::size_of::<TableAnchor>()
        + t.modes.capacity() * std::mem::size_of::<TableMode>()
}

// ---------------------------------------------------------------------------
// std::sort's exact order (libstdc++ introsort), so ties come out as in the C++

const SORT_THRESHOLD: usize = 16;

fn insertion_sort<F: Fn(usize, usize) -> bool>(v: &mut [usize], first: usize, last: usize, comp: &F) {
    if first == last {
        return;
    }
    for i in first + 1..last {
        if comp(v[i], v[first]) {
            let val = v[i];
            v.copy_within(first..i, first + 1);
            v[first] = val;
        } else {
            unguarded_linear_insert(v, i, comp);
        }
    }
}

fn unguarded_linear_insert<F: Fn(usize, usize) -> bool>(v: &mut [usize], last: usize, comp: &F) {
    let val = v[last];
    let mut hole = last;
    let mut next = last - 1;
    while comp(val, v[next]) {
        v[hole] = v[next];
        hole = next;
        if next == 0 {
            break;
        }
        next -= 1;
    }
    v[hole] = val;
}

fn unguarded_insertion_sort<F: Fn(usize, usize) -> bool>(v: &mut [usize], first: usize, last: usize, comp: &F) {
    for i in first..last {
        unguarded_linear_insert(v, i, comp);
    }
}

fn final_insertion_sort<F: Fn(usize, usize) -> bool>(v: &mut [usize], first: usize, last: usize, comp: &F) {
    if last - first > SORT_THRESHOLD {
        insertion_sort(v, first, first + SORT_THRESHOLD, comp);
        unguarded_insertion_sort(v, first + SORT_THRESHOLD, last, comp);
    } else {
        insertion_sort(v, first, last, comp);
    }
}

fn move_median_to_first<F: Fn(usize, usize) -> bool>(
    v: &mut [usize],
    result: usize,
    a: usize,
    b: usize,
    c: usize,
    comp: &F,
) {
    if comp(v[a], v[b]) {
        if comp(v[b], v[c]) {
            v.swap(result, b);
        } else if comp(v[a], v[c]) {
            v.swap(result, c);
        } else {
            v.swap(result, a);
        }
    } else if comp(v[a], v[c]) {
        v.swap(result, a);
    } else if comp(v[b], v[c]) {
        v.swap(result, c);
    } else {
        v.swap(result, b);
    }
}

fn unguarded_partition<F: Fn(usize, usize) -> bool>(
    v: &mut [usize],
    mut first: usize,
    mut last: usize,
    pivot: usize,
    comp: &F,
) -> usize {
    loop {
        while comp(v[first], v[pivot]) {
            first += 1;
        }
        last -= 1;
        while comp(v[pivot], v[last]) {
            last -= 1;
        }
        if !(first < last) {
            return first;
        }
        v.swap(first, last);
        first += 1;
    }
}

fn unguarded_partition_pivot<F: Fn(usize, usize) -> bool>(v: &mut [usize], first: usize, last: usize, comp: &F) -> usize {
    let mid = first + (last - first) / 2;
    move_median_to_first(v, first, first + 1, mid, last - 1, comp);
    unguarded_partition(v, first + 1, last, first, comp)
}

fn push_heap<F: Fn(usize, usize) -> bool>(v: &mut [usize], base: usize, hole: isize, top: isize, value: usize, comp: &F) {
    let mut hole = hole;
    let mut parent = (hole - 1) / 2;
    while hole > top && comp(v[base + parent as usize], value) {
        v[base + hole as usize] = v[base + parent as usize];
        hole = parent;
        parent = (hole - 1) / 2;
    }
    v[base + hole as usize] = value;
}

fn adjust_heap<F: Fn(usize, usize) -> bool>(
    v: &mut [usize],
    base: usize,
    hole: isize,
    len: isize,
    value: usize,
    comp: &F,
) {
    let top = hole;
    let mut hole = hole;
    let mut second_child = hole;
    while second_child < (len - 1) / 2 {
        second_child = 2 * (second_child + 1);
        if comp(v[base + second_child as usize], v[base + (second_child - 1) as usize]) {
            second_child -= 1;
        }
        v[base + hole as usize] = v[base + second_child as usize];
        hole = second_child;
    }
    if (len & 1) == 0 && second_child == (len - 2) / 2 {
        second_child = 2 * (second_child + 1);
        v[base + hole as usize] = v[base + (second_child - 1) as usize];
        hole = second_child - 1;
    }
    push_heap(v, base, hole, top, value, comp);
}

fn pop_heap<F: Fn(usize, usize) -> bool>(
    v: &mut [usize],
    base: usize,
    first: usize,
    last: usize,
    result: usize,
    comp: &F,
) {
    let value = v[result];
    v[result] = v[base + first];
    adjust_heap(v, base, first as isize, (last - first) as isize, value, comp);
}

fn make_heap<F: Fn(usize, usize) -> bool>(v: &mut [usize], base: usize, len: usize, comp: &F) {
    if len < 2 {
        return;
    }
    let mut parent = (len - 2) / 2;
    loop {
        let value = v[base + parent];
        adjust_heap(v, base, parent as isize, len as isize, value, comp);
        if parent == 0 {
            return;
        }
        parent -= 1;
    }
}

fn sort_heap<F: Fn(usize, usize) -> bool>(v: &mut [usize], base: usize, mut len: usize, comp: &F) {
    while len > 1 {
        len -= 1;
        pop_heap(v, base, 0, len, base + len, comp);
    }
}

fn heap_select<F: Fn(usize, usize) -> bool>(v: &mut [usize], first: usize, middle: usize, last: usize, comp: &F) {
    make_heap(v, first, middle - first, comp);
    for i in middle..last {
        if comp(v[i], v[first]) {
            pop_heap(v, first, 0, middle - first, i, comp);
        }
    }
}

fn introsort_loop<F: Fn(usize, usize) -> bool>(
    v: &mut [usize],
    first: usize,
    last: usize,
    depth_limit: usize,
    comp: &F,
) {
    let mut last = last;
    let mut depth_limit = depth_limit;
    while last - first > SORT_THRESHOLD {
        if depth_limit == 0 {
            heap_select(v, first, last, last, comp);
            sort_heap(v, first, last - first, comp);
            return;
        }
        depth_limit -= 1;
        let cut = unguarded_partition_pivot(v, first, last, comp);
        introsort_loop(v, cut, last, depth_limit, comp);
        last = cut;
    }
}

/// `std::sort` (libstdc++ introsort) on indices, with the same comparator order.
fn cpp_sort_by<F: Fn(usize, usize) -> bool>(v: &mut [usize], comp: F) {
    if v.is_empty() {
        return;
    }
    let bits = usize::BITS as usize;
    let depth = (bits - 1 - v.len().leading_zeros() as usize) * 2;
    introsort_loop(v, 0, v.len(), depth, &comp);
    final_insertion_sort(v, 0, v.len(), &comp);
}

// ---------------------------------------------------------------------------
// Interpolation

const SET_CAP: usize = 96; // two anchors' modes, before the strongest MAX_MODES are kept

#[derive(Clone, Copy)]
struct ModeSet {
    n: usize,
    ratio: [f32; SET_CAP],
    amp_db: [f32; SET_CAP],
    t60: [f32; SET_CAP],
    shape: [u8; SET_CAP],
    fam: [u8; SET_CAP],
    invert: [bool; SET_CAP],
    gain_db: f32,
    contact: f32,
    noise_db: f32,
    noise_hz: f32,
    noise_q: f32,
    noise_ms: f32,
    rise_ms: f32,
}

impl ModeSet {
    fn new() -> Self {
        Self {
            n: 0,
            ratio: [0.0; SET_CAP],
            amp_db: [0.0; SET_CAP],
            t60: [0.0; SET_CAP],
            shape: [0; SET_CAP],
            fam: [0; SET_CAP],
            invert: [false; SET_CAP],
            gain_db: 0.0,
            contact: 0.0005,
            noise_db: -60.0,
            noise_hz: 2000.0,
            noise_q: 1.0,
            noise_ms: 10.0,
            rise_ms: 0.0,
        }
    }
}

fn from_anchor(t: &Table, a: &TableAnchor, key: f32) -> ModeSet {
    let mut s = ModeSet::new();
    let to_key = 2.0f32.powf((a.key - key) / 12.0);
    for k in 0..a.count as usize {
        if s.n >= SET_CAP {
            break;
        }
        let idx = a.first as usize + k;
        if idx >= t.modes.len() {
            break;
        }
        let m = &t.modes[idx];
        s.ratio[s.n] = if m.family == ABSOLUTE_FAMILY { m.ratio * to_key } else { m.ratio };
        s.amp_db[s.n] = m.amp_db;
        s.t60[s.n] = m.t60;
        s.shape[s.n] = m.shape;
        s.invert[s.n] = m.invert;
        s.fam[s.n] = m.family;
        s.n += 1;
    }
    s.gain_db = a.gain_db;
    s.contact = a.contact;
    s.noise_db = a.noise_db;
    s.noise_hz = a.noise_hz;
    s.noise_q = a.noise_q;
    s.noise_ms = a.noise_ms;
    s.rise_ms = a.rise_ms;
    s
}

fn energy_of(s: &ModeSet, k: usize) -> f32 {
    let a = 10.0f32.powf(s.amp_db[k] / 20.0);
    a * a * s.t60[k].min(3.0)
}

#[derive(Clone, Copy)]
struct Pair {
    d: f32,
    i: usize,
    j: usize,
}

// a weighted blend of two sets (t = the weight of b)
fn blend(a: &ModeSet, b: &ModeSet, t: f32, families: bool, fade: i32) -> ModeSet {
    let fade_db = if fade == 1 { 10.0f32 } else { 20.0f32 };
    if t <= 0.0 {
        return *a;
    }
    if t >= 1.0 {
        return *b;
    }
    let mut o = ModeSet::new();
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    let glerp = |x: f32, y: f32| (x.max(1e-6).ln() * (1.0 - t) + y.max(1e-6).ln() * t).exp();

    let mut pair_of = [-1i32; SET_CAP];
    let mut used = [false; SET_CAP];
    let mut pairs: Vec<Pair> = Vec::new();
    for i in 0..a.n {
        for j in 0..b.n {
            if pairs.len() >= SET_CAP * 8 {
                break;
            }
            let d = (b.ratio[j] / a.ratio[i]).ln().abs();
            if families
                && a.fam[i] != 0
                && b.fam[j] != 0
                && a.fam[i] != ABSOLUTE_FAMILY
                && b.fam[j] != ABSOLUTE_FAMILY
            {
                if a.fam[i] == b.fam[j] {
                    pairs.push(Pair { d: -1.0 + d * 1.0e-3, i, j });
                }
            } else if d < 0.0392 {
                pairs.push(Pair { d, i, j });
            }
        }
    }
    pairs.sort_unstable_by(|x, y| {
        if x.d < y.d {
            std::cmp::Ordering::Less
        } else if x.d > y.d {
            std::cmp::Ordering::Greater
        } else if x.i < y.i || (x.i == y.i && x.j < y.j) {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });
    for pair in &pairs {
        if pair_of[pair.i] < 0 && !used[pair.j] {
            pair_of[pair.i] = pair.j as i32;
            used[pair.j] = true;
        }
    }
    for i in 0..a.n {
        if o.n >= SET_CAP {
            break;
        }
        if pair_of[i] >= 0 {
            let best = pair_of[i] as usize;
            o.ratio[o.n] = glerp(a.ratio[i], b.ratio[best]);
            o.amp_db[o.n] = lerp(a.amp_db[i], b.amp_db[best]);
            o.t60[o.n] = glerp(a.t60[i], b.t60[best]);
            o.shape[o.n] = if a.shape[i] != 0 { a.shape[i] } else { b.shape[best] };
            o.invert[o.n] = a.invert[i];
            o.fam[o.n] = a.fam[i];
        } else {
            o.ratio[o.n] = a.ratio[i];
            o.amp_db[o.n] = a.amp_db[i] + fade_db * (1.0 - t).log10();
            o.t60[o.n] = a.t60[i];
            o.shape[o.n] = a.shape[i];
            o.invert[o.n] = a.invert[i];
            o.fam[o.n] = a.fam[i];
        }
        o.n += 1;
    }
    for j in 0..b.n {
        if o.n >= SET_CAP {
            break;
        }
        if !used[j] {
            o.ratio[o.n] = b.ratio[j];
            o.amp_db[o.n] = b.amp_db[j] + fade_db * t.log10();
            o.t60[o.n] = b.t60[j];
            o.shape[o.n] = b.shape[j];
            o.invert[o.n] = b.invert[j];
            o.fam[o.n] = b.fam[j];
            o.n += 1;
        }
    }
    o.gain_db = lerp(a.gain_db, b.gain_db);
    o.contact = glerp(a.contact, b.contact);
    o.noise_db = lerp(a.noise_db, b.noise_db);
    o.noise_hz = glerp(a.noise_hz, b.noise_hz);
    o.noise_q = glerp(a.noise_q, b.noise_q);
    o.noise_ms = glerp(a.noise_ms, b.noise_ms);
    o.rise_ms = lerp(a.rise_ms, b.rise_ms);
    o
}

fn at_velocity(t: &Table, first: usize, end: usize, v: f32, key: f32) -> ModeSet {
    let lo = t.anchors[first];
    let hi = t.anchors[end - 1];
    if v <= lo.velocity || end - first == 1 {
        let mut s = from_anchor(t, if v <= lo.velocity { &lo } else { &hi }, key);
        let r = v.max(0.02) / if v <= lo.velocity { lo.velocity } else { hi.velocity }.max(0.02);
        s.gain_db += 20.0 * r.log10();
        s.contact *= r.powf(-0.2);
        return s;
    }
    if v >= hi.velocity {
        return from_anchor(t, &hi, key);
    }
    for i in first..end - 1 {
        if v <= t.anchors[i + 1].velocity {
            let a = t.anchors[i];
            let b = t.anchors[i + 1];
            let w = (v - a.velocity) / (b.velocity - a.velocity).max(1e-6);
            return blend(&from_anchor(t, &a, key), &from_anchor(t, &b, key), w, false, 0);
        }
    }
    from_anchor(t, &hi, key)
}

/// What a note plays: the table interpolated at its key and velocity, before the knobs.
#[derive(Clone, Copy, Debug)]
pub struct NoteModes {
    pub count: usize,
    pub hz: [f32; MAX_MODES],
    pub amp: [f32; MAX_MODES],
    pub t60: [f32; MAX_MODES],
    pub shape: [u8; MAX_MODES],
    pub invert: [bool; MAX_MODES],
    pub main_hz: f32,
    pub gain: f32,
    pub contact: f32,
    pub noise_amp: f32,
    pub noise_hz: f32,
    pub noise_q: f32,
    pub noise_ms: f32,
    pub rise_ms: f32,
}

impl Default for NoteModes {
    fn default() -> Self {
        Self {
            count: 0,
            hz: [0.0; MAX_MODES],
            amp: [0.0; MAX_MODES],
            t60: [0.0; MAX_MODES],
            shape: [0; MAX_MODES],
            invert: [false; MAX_MODES],
            main_hz: 440.0,
            gain: 1.0,
            contact: 0.0005,
            noise_amp: 0.0,
            noise_hz: 2000.0,
            noise_q: 1.0,
            noise_ms: 10.0,
            rise_ms: 0.0,
        }
    }
}

fn key_hz(key: f64) -> f64 {
    440.0 * 2.0f64.powf((key - 69.0) / 12.0)
}

/// `lm::interpolate`.
pub fn interpolate(t: &Table, key: f32, velocity: f32) -> NoteModes {
    let mut out = NoteModes::default();
    if t.anchors.is_empty() {
        return out;
    }
    // the recorded keys: [first, end) anchor ranges of equal key
    let (mut lo, mut hi);
    {
        let mut i = 0usize;
        let mut prev_start = 0usize;
        let mut found = false;
        lo = 0;
        hi = 0;
        while i < t.anchors.len() {
            let mut j = i;
            while j < t.anchors.len() && t.anchors[j].key == t.anchors[i].key {
                j += 1;
            }
            if t.anchors[i].key >= key {
                lo = if i == 0 { 0 } else { prev_start };
                hi = i;
                if t.anchors[i].key == key || i == 0 {
                    lo = i;
                    hi = i;
                }
                found = true;
                break;
            }
            prev_start = i;
            i = j;
        }
        if !found {
            lo = prev_start;
            hi = prev_start;
        }
    }
    let end_of = |s: usize| {
        let mut e = s;
        while e < t.anchors.len() && t.anchors[e].key == t.anchors[s].key {
            e += 1;
        }
        e
    };
    let v = velocity.clamp(0.0, 1.0);
    let s;
    if lo == hi {
        s = at_velocity(t, lo, end_of(lo), v, key);
    } else {
        let k0 = t.anchors[lo].key;
        let k1 = t.anchors[hi].key;
        let w = (key - k0) / (k1 - k0).max(1e-6);
        s = blend(
            &at_velocity(t, lo, end_of(lo), v, key),
            &at_velocity(t, hi, end_of(hi), v, key),
            w,
            true,
            t.fade,
        );
    }
    // beyond the recorded keys: the nearest key's modes transposed
    let beyond = if lo == hi { (key - t.anchors[lo].key) / 12.0 } else { 0.0 };
    let t60_scale = if beyond > 0.0 {
        2.0f32.powf(-0.5 * beyond)
    } else if beyond < 0.0 {
        2.0f32.powf(-0.25 * beyond)
    } else {
        1.0
    };
    // the strongest MAX_MODES, then in frequency order
    let mut order: Vec<usize> = (0..s.n).collect();
    cpp_sort_by(&mut order, |a, b| energy_of(&s, a) > energy_of(&s, b));
    let n = s.n.min(MAX_MODES - if t.onset == 0 && s.rise_ms > 0.05 { 4 } else { 0 });
    order.truncate(n);
    cpp_sort_by(&mut order, |a, b| s.ratio[a] < s.ratio[b]);
    let base = key_hz(key as f64);
    let main = 10.0f32.powf((s.gain_db + t.gain_offset_db) / 20.0);
    let mut best_main = 1e9f32;
    for i in 0..n {
        let k = order[i];
        out.hz[i] = (base * s.ratio[k] as f64) as f32;
        out.amp[i] = main * 10.0f32.powf(s.amp_db[k] / 20.0);
        out.t60[i] = (s.t60[k] * t60_scale).max(0.005);
        out.shape[i] = s.shape[k];
        out.invert[i] = s.invert[k];
        let d = s.ratio[k].ln().abs();
        if d < best_main {
            best_main = d;
            out.main_hz = out.hz[i];
        }
    }
    out.count = n;
    out.gain = main;
    out.contact = s.contact;
    out.noise_amp = main * 10.0f32.powf(s.noise_db / 20.0);
    out.noise_hz = s.noise_hz;
    out.noise_q = s.noise_q;
    out.noise_ms = s.noise_ms;
    out.rise_ms = s.rise_ms;
    out
}

// ---------------------------------------------------------------------------
// The strike-position law

const FREE_BETA: [f64; 8] =
    [4.730040745, 7.853204624, 10.99560784, 14.13716549, 17.27875966, 20.42035225, 23.56194490, 26.70353756];
const CLAMPED_BETA: [f64; 8] =
    [1.875104069, 4.694091133, 7.854757438, 10.99554073, 14.13716839, 17.27875953, 20.42035225, 23.56194490];

/// `lm::modeShape`: the shape of bending mode `shape` of the beam at u (0..1).
pub fn mode_shape(beam: i32, shape: i32, u: f32) -> f32 {
    if shape <= 0 {
        return 1.0;
    }
    let x = u.clamp(0.0, 1.0) as f64;
    let k = (shape - 1) as usize;
    if k < 8 {
        let b = if beam == 1 { CLAMPED_BETA[k] } else { FREE_BETA[k] };
        let bx = b * x;
        if beam == 1 {
            let s = (b.cosh() + b.cos()) / (b.sinh() + b.sin());
            return (bx.cosh() - bx.cos() - s * (bx.sinh() - bx.sin())) as f32;
        }
        let s = (b.cosh() - b.cos()) / (b.sinh() - b.sin());
        return (bx.cosh() + bx.cos() - s * (bx.sinh() + bx.sin())) as f32;
    }
    // higher orders: the interior's asymptotic form
    let b = if beam == 1 {
        (2 * shape - 1) as f64 * 1.5707963267948966
    } else {
        (2 * shape + 1) as f64 * 1.5707963267948966
    };
    (if beam == 1 {
        std::f64::consts::SQRT_2 * (b * x - 0.7853981633974483).sin()
    } else {
        std::f64::consts::SQRT_2 * (b * x + 0.7853981633974483).cos()
    }) as f32
}

// ---------------------------------------------------------------------------
// Names, presets, parameter text

pub fn model_name(model: i32) -> &'static str {
    const N: [&str; MODEL_COUNT] =
        ["Marimba", "Vibraphone", "Xylophone", "Glockenspiel", "Tubular Bells", "Kalimba"];
    N[model.clamp(0, MODEL_COUNT as i32 - 1) as usize]
}

pub fn model_id(model: i32) -> &'static str {
    const N: [&str; MODEL_COUNT] =
        ["marimba", "vibraphone", "xylophone", "glockenspiel", "tubularbells", "kalimba"];
    N[model.clamp(0, MODEL_COUNT as i32 - 1) as usize]
}

/// `lm::presetValues`: a model's own starting values.
pub fn preset_values(model: i32) -> [f64; STATE_SIZE] {
    let model = model.clamp(0, MODEL_COUNT as i32 - 1);
    let mut v = [0.0f64; STATE_SIZE];
    v[p::MODEL] = model as f64;
    v[p::HARDNESS] = 0.5;
    v[p::POSITION] = built_in_table(model).pos_ref as f64;
    v[p::DAMPING] = 0.5;
    v[p::RESONATOR] = 0.5;
    v[p::MOTOR] = 0.0;
    v[p::RELEASE] = if model == model::VIBRAPHONE { 0.35 } else { 1.0 };
    v[p::TONE] = 0.0;
    v[p::VELOCITY] = 0.5;
    v[p::VOLUME] = 0.0;
    v[p::NOISE] = 0.0;
    v
}

/// `lm::defaults`: the marimba.
pub fn defaults() -> &'static [f64; STATE_SIZE] {
    static D: OnceLock<[f64; STATE_SIZE]> = OnceLock::new();
    D.get_or_init(|| preset_values(model::MARIMBA))
}

pub fn param_name(index: usize) -> &'static str {
    const N: [&str; PARAM_COUNT] = [
        "Model", "Hardness", "Position", "Damping", "Resonator", "Motor", "Release", "Tone", "Velocity", "Volume", "Noise",
    ];
    if index < PARAM_COUNT { N[index] } else { "" }
}

fn fixed(v: f64, decimals: usize) -> String {
    // the C++ formats with snprintf "%.*f": non-finite values print as
    // lower-case `inf` / `nan` there, where Rust would print `inf` / `NaN`
    if v.is_nan() {
        return if v.is_sign_negative() { "-nan" } else { "nan" }.to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    format!("{:.*}", decimals, v)
}

fn release_seconds(x: f64) -> f64 {
    0.03 * 600.0f64.powf(x.clamp(0.0, 1.0))
}

fn release_rings(x: f64) -> bool {
    x >= 0.995
}

/// `lm::paramText`.
pub fn param_text(index: usize, v: f64) -> String {
    match index {
        p::MODEL => return model_name(v.round() as i32).to_string(),
        p::HARDNESS | p::POSITION | p::DAMPING | p::RESONATOR | p::VELOCITY => {
            return fixed(100.0 * v, 0) + " %";
        }
        p::MOTOR => return if v < 0.05 { "Off".to_string() } else { fixed(v, 1) + " Hz" },
        p::RELEASE => {
            if release_rings(v) {
                return "Ring".to_string();
            }
            let s = release_seconds(v);
            return if s < 1.0 { fixed(s * 1000.0, 0) + " ms" } else { fixed(s, 2) + " s" };
        }
        p::TONE => return (if v > 0.0005 { "+" } else { "" }).to_string() + &fixed(100.0 * v, 0) + " %",
        p::VOLUME => return (if v > 0.05 { "+" } else { "" }).to_string() + &fixed(v, 1) + " dB",
        p::NOISE => {
            return if v <= -39.95 {
                "Off".to_string()
            } else {
                (if v > 0.05 { "+" } else { "" }).to_string() + &fixed(v, 1) + " dB"
            };
        }
        _ => {}
    }
    fixed(v, 2)
}

/// An entry of the channel's parameter table (`core/EngineParams.h`).
pub use lynx_core::song::engineparams::EngineParam;

/// `lynxModelEngineParams`.
pub fn engine_params() -> &'static [EngineParam] {
    static LIST: OnceLock<Vec<EngineParam>> = OnceLock::new();
    LIST.get_or_init(|| {
        const SPEC: [(f32, f32, bool); PARAM_COUNT] = [
            (0.0, 5.0, true),
            (0.0, 1.0, false),
            (0.0, 1.0, false),
            (0.0, 1.0, false),
            (0.0, 1.0, false),
            (0.0, 10.0, false),
            (0.0, 1.0, false),
            (-1.0, 1.0, false),
            (0.0, 1.0, false),
            (-40.0, 6.0, false),
            (-40.0, 12.0, false),
        ];
        (0..PARAM_COUNT)
            .map(|i| EngineParam {
                index: i as i32,
                name: param_name(i).to_string(),
                low: SPEC[i].0,
                high: SPEC[i].1,
                stepped: SPEC[i].2,
                ..EngineParam::default()
            })
            .collect()
    })
}

/// `lynxModelPreset`.
pub fn preset(model: i32) -> Vec<f32> {
    preset_values(model).iter().map(|&x| x as f32).collect()
}

/// `lynxModelDefaults`.
pub fn preset_defaults() -> Vec<f32> {
    preset(model::MARIMBA)
}

/// `lynxModelState`: the defaults with a channel's model parameters over them.
pub fn state_from_model_params(model_params: &[f32]) -> Vec<f64> {
    let mut s = defaults().to_vec();
    for (i, v) in model_params.iter().take(s.len()).enumerate() {
        if v.is_finite() {
            s[i] = *v as f64;
        }
    }
    s
}

// ---------------------------------------------------------------------------
// The engine

#[derive(Clone, Copy)]
struct Voice {
    bank: ModalBank,
    rabs: [f32; MAX_MODES],
    omega: [f32; MAX_MODES],
    amw: [f32; MAX_MODES],
    modes: usize,
    key: i32,
    active: bool,
    released: bool,
    age: u32,
    // the contact force: an impulse through two one-pole low-passes (t e^(-t / tau))
    c: f64,
    y1: f64,
    y2: f64,
    pulse_left: i32,
    pulse_pos: i32,
    peak_at: i32,
    pulse_start: bool,
    kick: [f32; MAX_MODES],
    // the strike noise
    n_amp: f32,
    n_env: f32,
    n_mul: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    nk: f32,
    ic1: f32,
    ic2: f32,
    ic3: f32,
    ic4: f32,
    n_two: bool,
    n_pos: i32,
    n_peak_at: i32,
    n_peak: f32,
    rng: u32,
    on_left: f32,
    on_mul: f32,
    on_squared: bool,
    am_gain: f32,
    pitch_used: f32,
    peak_energy: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            bank: ModalBank::default(),
            rabs: [0.0; MAX_MODES],
            omega: [0.0; MAX_MODES],
            amw: [0.0; MAX_MODES],
            modes: 0,
            key: -1,
            active: false,
            released: false,
            age: 0,
            c: 0.0,
            y1: 0.0,
            y2: 0.0,
            pulse_left: 0,
            pulse_pos: 0,
            peak_at: 0,
            pulse_start: false,
            kick: [0.0; MAX_MODES],
            n_amp: 0.0,
            n_env: 0.0,
            n_mul: 0.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            nk: 1.0,
            ic1: 0.0,
            ic2: 0.0,
            ic3: 0.0,
            ic4: 0.0,
            n_two: false,
            n_pos: 0,
            n_peak_at: 0,
            n_peak: 1.0,
            rng: 1,
            on_left: 0.0,
            on_mul: 0.0,
            on_squared: false,
            am_gain: 1.0,
            pitch_used: 0.0,
            peak_energy: 0.0,
        }
    }
}

fn set_poles(v: &mut Voice, semis: f32) {
    let scale = 2.0f32.powf(semis / 12.0);
    for k in 0..v.modes {
        let w = v.omega[k] as f64 * scale as f64;
        if w >= TWO_PI * 0.45 {
            v.bank.pr[k] = 0.0;
            v.bank.pi[k] = 0.0;
            continue;
        }
        v.bank.pr[k] = (v.rabs[k] as f64 * w.cos()) as f32;
        v.bank.pi[k] = (v.rabs[k] as f64 * w.sin()) as f32;
    }
    v.pitch_used = semis;
}

/// The LYNX Model engine (the C++ `lm::Engine`).
pub struct Engine {
    voices: [Voice; MAX_VOICES],
    values: [f64; STATE_SIZE],
    rate: f64,
    override_table: Option<Table>,
    pitch: f32,
    motor_phase: f64,
    counter: u32,
    seeds: u32,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            voices: std::array::from_fn(|_| Voice::default()),
            values: *defaults(),
            rate: 48000.0,
            override_table: None,
            pitch: 0.0,
            motor_phase: 0.0,
            counter: 0,
            seeds: 0x1234567,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = if sample_rate > 1000.0 { sample_rate } else { 48000.0 };
        self.reset();
    }

    pub fn sample_rate(&self) -> f64 {
        self.rate
    }

    pub fn set_values(&mut self, v: &[f64]) {
        for i in 0..STATE_SIZE {
            if let Some(x) = v.get(i) {
                if x.is_finite() {
                    self.values[i] = *x;
                }
            }
        }
    }

    pub fn set_param(&mut self, index: usize, value: f64) {
        if index < STATE_SIZE && value.is_finite() {
            self.values[index] = value;
        }
    }

    pub fn param(&self, index: usize) -> f64 {
        if index < STATE_SIZE { self.values[index] } else { 0.0 }
    }

    pub fn set_table(&mut self, table: &Table) {
        self.override_table = Some(table.clone());
    }

    pub fn clear_table(&mut self) {
        self.override_table = None;
    }

    fn table(&self) -> &Table {
        match &self.override_table {
            Some(t) => t,
            None => built_in_table(self.values[p::MODEL].round() as i32),
        }
    }

    pub fn note(&mut self, key: i32, velocity: f32, cents: f32) {
        let key = key.clamp(0, 127);
        if velocity <= 0.0 {
            for i in 0..MAX_VOICES {
                if self.voices[i].active && self.voices[i].key == key && !self.voices[i].released {
                    self.release(i);
                }
            }
            return;
        }
        let idx = self.free_voice();
        self.start(idx, key, velocity, cents);
    }

    pub fn set_pitch_offset(&mut self, semitones: f32) {
        self.pitch = if semitones.is_finite() { semitones } else { 0.0 };
    }

    pub fn all_notes_off(&mut self) {
        for i in 0..MAX_VOICES {
            if self.voices[i].active && !self.voices[i].released {
                self.release(i);
            }
        }
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            *v = Voice::default();
        }
        self.motor_phase = 0.0;
        self.seeds = 0x1234567;
        self.counter = 0;
    }

    pub fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let pitch = self.pitch;
        for i in 0..MAX_VOICES {
            if self.voices[i].active && self.voices[i].pitch_used != pitch {
                set_poles(&mut self.voices[i], pitch);
            }
        }
        let motor = self.values[p::MOTOR].clamp(0.0, 10.0);
        let depth = (0.8 * (1.0f64).min(2.0 * self.values[p::RESONATOR].clamp(0.0, 1.0))) as f32;
        let step = if motor > 0.05 { 32 } else { MAX_BLOCK };
        let gain = 10.0f64.powf(self.values[p::VOLUME].clamp(-40.0, 6.0) / 20.0) as f32;
        let mut mono = [0.0f32; MAX_BLOCK];
        let mut pos = 0;
        while pos < n {
            let c = step.min(n - pos);
            for x in &mut mono[..c] {
                *x = 0.0;
            }
            for i in 0..MAX_VOICES {
                if self.voices[i].active {
                    self.render_voice(i, &mut mono[..c], c);
                }
            }
            if motor > 0.05 {
                self.motor_phase = (self.motor_phase + TWO_PI * motor * c as f64 / self.rate) % TWO_PI;
                self.apply_motor(depth, self.motor_phase);
            } else {
                self.apply_motor(0.0, 0.0);
            }
            for i in 0..c {
                left[pos + i] += mono[i] * gain;
                right[pos + i] += mono[i] * gain;
            }
            pos += c;
        }
    }

    pub fn idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active)
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn modes_of_voice(&self, voice: usize) -> usize {
        if voice < MAX_VOICES && self.voices[voice].active { self.voices[voice].modes } else { 0 }
    }

    pub fn footprint_bytes() -> usize {
        std::mem::size_of::<Engine>()
    }

    fn start(&mut self, idx: usize, key: i32, velocity: f32, cents: f32) {
        let t = self.table().clone();
        let rate = self.rate;
        let sens = self.values[p::VELOCITY].clamp(0.0, 1.0);
        let veff = if sens <= 0.0 {
            1.0f32
        } else {
            (velocity.clamp(1.0 / 127.0, 1.0) as f64).powf(2.0 * sens) as f32
        };
        let nm = interpolate(&t, key as f32 + cents * 0.01, veff);
        self.seeds = self.seeds.wrapping_mul(1664525).wrapping_add(1013904223);
        let rng_seed = self.seeds | 1;
        self.counter = self.counter.wrapping_add(1);
        let age = self.counter;

        let v = &mut self.voices[idx];
        *v = Voice::default();
        v.key = key;
        v.active = true;
        v.age = age;
        v.rng = rng_seed;

        let hard = self.values[p::HARDNESS].clamp(0.0, 1.0);
        let tau_ref = (nm.contact as f64).max(1.0e-5);
        let tau = tau_ref * 2.0f64.powf((0.5 - hard) * 3.0);
        let c_ref = (-1.0 / (tau_ref * rate).max(0.05)).exp();
        v.c = (-1.0 / (tau * rate).max(0.05)).exp();
        v.pulse_left = (((tau * rate).max(0.05) * 18.0).ceil() as i32 + 2).min(8192);
        v.pulse_start = true;
        v.peak_at = ((-1.0 / v.c.max(1e-9).ln() - 1.0).round() as i32).max(0);
        v.pulse_pos = 0;

        let pos = self.values[p::POSITION].clamp(0.0, 1.0);
        let u = t.pos_u0 + (t.pos_u1 - t.pos_u0) * pos as f32;
        let u_ref = t.pos_u0 + (t.pos_u1 - t.pos_u0) * t.pos_ref;
        let damp = 2.0f64.powf((0.5 - self.values[p::DAMPING].clamp(0.0, 1.0)) * 4.0);
        let res = self.values[p::RESONATOR].clamp(0.0, 1.0);
        let res_gain = 10.0f64.powf(24.0 * (res - 0.5) / 20.0);
        let res_t60 = 2.0f64.powf(-1.5 * (res - 0.5));
        let tone = self.values[p::TONE].clamp(-1.0, 1.0);
        let mut m = 0usize;
        let twins = t.onset == 0 && nm.rise_ms > 0.05;
        let room = MAX_MODES - if twins { 4 } else { 0 };
        for k in 0..nm.count {
            if m >= room {
                break;
            }
            let hz = nm.hz[k] as f64;
            if hz <= 0.0 || hz >= 0.45 * rate {
                continue;
            }
            let w = TWO_PI * hz / rate;
            let resonated = (hz / nm.main_hz as f64 - 1.0).abs() < 0.06;
            let mut t60 = nm.t60[k] as f64 * damp * if resonated { res_t60 } else { 1.0 };
            t60 = t60.clamp(0.003, 120.0);
            let h_of = |c: f64| (1.0 - c) * (1.0 - c) / (1.0 - 2.0 * c * w.cos() + c * c);
            let h = h_of(v.c);
            let h_ref = h_of(c_ref);
            let mut target = nm.amp[k] as f64 * (h / h_ref.max(1e-12)).min(8.0);
            target *= (hz / nm.main_hz as f64).powf(0.75 * tone);
            if resonated {
                target *= res_gain;
            }
            let mut sign = if nm.invert[k] { -1.0 } else { 1.0 };
            let sh = nm.shape[k];
            if sh > 0 {
                let a = mode_shape(t.beam, sh as i32, u) as f64;
                let r = mode_shape(t.beam, sh as i32, u_ref) as f64;
                target *= (a.abs() / r.abs().max(1e-6)).clamp(0.03, 4.0);
                if a < 0.0 {
                    sign = -sign;
                }
            }
            v.rabs[m] = 10.0f64.powf(-3.0 / (t60 * rate)) as f32;
            v.omega[m] = w as f32;
            v.amw[m] = if resonated { 1.0 } else { 0.0 };
            if h >= H_DRIVE {
                v.bank.drive[m] = (sign * target / h) as f32;
            } else {
                v.kick[m] = (sign * target) as f32;
            }
            m += 1;
        }
        // the tube's build-up: a twin of opposite sign that dies with the rise time
        if twins {
            let twin_r = (-1.0 / (nm.rise_ms as f64 * 0.001 * rate)).exp() as f32;
            let end = m;
            for k in 0..end {
                if m >= MAX_MODES {
                    break;
                }
                if v.amw[k] != 0.0 {
                    v.rabs[m] = twin_r.min(v.rabs[k]);
                    v.omega[m] = v.omega[k];
                    v.amw[m] = 1.0;
                    v.bank.drive[m] = -v.bank.drive[k];
                    v.kick[m] = -v.kick[k];
                    m += 1;
                }
            }
        }
        // the whole note's onset: the output rises as 1 - e^(-t / rise)
        if t.onset != 0 && nm.rise_ms > 0.05 {
            v.on_mul = (-1.0 / (nm.rise_ms as f64 * 0.001 * rate)).exp() as f32;
            v.on_left = 1.0;
            v.on_squared = t.onset == 2;
        }
        v.modes = m;
        v.bank.groups = ((m + LANE_GROUP - 1) / LANE_GROUP) as i32;
        set_poles(v, self.pitch);

        // strike noise: harder mallets click louder and brighter
        let n_db = self.values[p::NOISE];
        if n_db > -39.95 && nm.noise_amp > 0.0 {
            let hr = tau_ref / tau;
            let fc = ((nm.noise_hz as f64) * hr.sqrt()).clamp(60.0, 0.42 * rate);
            let q = (nm.noise_q as f64).clamp(0.4, 8.0);
            let g = (std::f64::consts::PI * fc / rate).tan();
            v.nk = (1.0 / q) as f32;
            v.n_two = t.noise_order == 2;
            v.a1 = (1.0 / (1.0 + g * (g + 1.0 / q))) as f32;
            v.a2 = (g * v.a1 as f64) as f32;
            v.a3 = (g * v.a2 as f64) as f32;
            v.n_amp = (nm.noise_amp as f64 * 10.0f64.powf(n_db / 20.0) * hr.powf(0.7)) as f32;
            v.n_env = 1.0;
            v.n_mul = (-1.0 / (nm.noise_ms.max(0.5) as f64 * 0.001 * rate)).exp() as f32;
            v.n_peak_at = v.peak_at;
            v.n_peak =
                ((1.0 - v.c) * (1.0 - v.c) * (v.n_peak_at + 1) as f64 * v.c.powf(v.n_peak_at as f64)) as f32;
            v.n_pos = 0;
        }
        v.peak_energy = 0.0;
    }

    fn release(&mut self, idx: usize) {
        let x = self.values[p::RELEASE];
        let v = &mut self.voices[idx];
        v.released = true;
        if release_rings(x) {
            return;
        }
        let r = 10.0f64.powf(-3.0 / (release_seconds(x) * self.rate)) as f32;
        let mut changed = false;
        for k in 0..v.modes {
            if v.rabs[k] > r {
                v.rabs[k] = r;
                changed = true;
            }
        }
        if changed {
            let p = v.pitch_used;
            set_poles(v, p);
        }
    }

    fn free_voice(&mut self) -> usize {
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                return i;
            }
        }
        let mut best: Option<usize> = None;
        let mut best_e = 0.0f32;
        for (i, v) in self.voices.iter().enumerate() {
            let e = modal_energy(&v.bank) / v.peak_energy.max(1e-30) + if v.pulse_left > 0 { 10.0 } else { 0.0 };
            if best.is_none() || e < best_e || (e == best_e && v.age < self.voices[best.unwrap()].age) {
                best = Some(i);
                best_e = e;
            }
        }
        best.unwrap()
    }

    fn render_voice(&mut self, idx: usize, out: &mut [f32], n: usize) {
        if self.voices[idx].on_left <= 1.0e-4 {
            self.render_voice_into(idx, out, n);
            return;
        }
        // the onset: the voice into its own buffer, scaled while 1 - e^(-t / rise) rises
        let mut own = [0.0f32; MAX_BLOCK];
        for x in &mut own[..n] {
            *x = 0.0;
        }
        self.render_voice_into(idx, &mut own[..n], n);
        let v = &mut self.voices[idx];
        let mut left = v.on_left;
        if v.on_squared {
            for i in 0..n {
                let g = 1.0 - left;
                out[i] += own[i] * g * g;
                left *= v.on_mul;
            }
        } else {
            for i in 0..n {
                out[i] += own[i] * (1.0 - left);
                left *= v.on_mul;
            }
        }
        v.on_left = left;
    }

    fn render_voice_into(&mut self, idx: usize, out: &mut [f32], n: usize) {
        let v = &mut self.voices[idx];
        let mut force = [0.0f32; MAX_BLOCK];
        let mut done = 0usize;
        if v.pulse_left > 0 {
            let m = (v.pulse_left as usize).min(n);
            let g = 1.0 - v.c;
            for i in 0..m {
                let x = if v.pulse_start { 1.0 } else { 0.0 };
                v.pulse_start = false;
                v.y1 = g * x + v.c * v.y1;
                v.y2 = g * v.y1 + v.c * v.y2;
                force[i] = v.y2 as f32;
            }
            let k = v.peak_at - v.pulse_pos;
            if k >= 0 && (k as usize) < m {
                let k = k as usize;
                run_modes(&mut v.bank, Some(&force[..k]), &mut out[..k], k);
                for j in 0..v.modes {
                    v.bank.re[j] += v.kick[j];
                }
                run_modes(&mut v.bank, Some(&force[k..m]), &mut out[k..m], m - k);
            } else {
                run_modes(&mut v.bank, Some(&force[..m]), &mut out[..m], m);
            }
            v.pulse_left -= m as i32;
            v.pulse_pos += m as i32;
            done = m;
        }
        if done < n {
            run_modes(&mut v.bank, None, &mut out[done..n], n - done);
        }
        if v.n_amp > 0.0 && v.n_env > 1.0e-4 {
            for i in 0..n {
                v.rng = v.rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let x = (v.rng as i32) as f32 * (1.0 / 2147483648.0);
                let v3 = x - v.ic2;
                let v1 = v.a1 * v.ic1 + v.a2 * v3;
                let v2 = v.ic2 + v.a2 * v.ic1 + v.a3 * v3;
                v.ic1 = 2.0 * v1 - v.ic1;
                v.ic2 = 2.0 * v2 - v.ic2;
                let mut bp = v1 * v.nk; // unity at the centre
                if v.n_two {
                    let w3 = bp - v.ic4;
                    let w1 = v.a1 * v.ic3 + v.a2 * w3;
                    let w2 = v.ic4 + v.a2 * v.ic3 + v.a3 * w3;
                    v.ic3 = 2.0 * w1 - v.ic3;
                    v.ic4 = 2.0 * w2 - v.ic4;
                    bp = w1 * v.nk;
                }
                let env;
                if v.n_pos < v.n_peak_at {
                    env = if i < done { force[i] / v.n_peak } else { 1.0 };
                } else {
                    env = v.n_env;
                    v.n_env *= v.n_mul;
                }
                v.n_pos += 1;
                out[i] += bp * v.n_amp * env;
            }
        }
        let e = modal_energy(&v.bank);
        v.peak_energy = v.peak_energy.max(e);
        if v.pulse_left <= 0
            && (v.n_amp <= 0.0 || v.n_env <= 1.0e-4)
            && (e < v.peak_energy * 1.0e-12 || e < 1.0e-16)
        {
            v.active = false;
        }
    }

    fn apply_motor(&mut self, depth: f32, phase_end: f64) {
        let g = (1.0 - depth as f64 * (0.5 - 0.5 * phase_end.cos())) as f32;
        for v in &mut self.voices {
            if !v.active || v.am_gain == g {
                continue;
            }
            let ratio = g / v.am_gain;
            for k in 0..v.modes {
                if v.amw[k] != 0.0 {
                    v.bank.re[k] *= ratio;
                    v.bank.im[k] *= ratio;
                }
            }
            v.am_gain = g;
        }
    }
}

/// A note for `render_reference`.
#[derive(Clone, Copy, Debug)]
pub struct RefNote {
    pub start: i32,
    pub key: i32,
    pub velocity: f32,
    pub release: i32, // sample of the note-off (-1: held)
    pub cents: f32,
}

impl Default for RefNote {
    fn default() -> Self {
        Self { start: 0, key: 60, velocity: 0.8, release: -1, cents: 0.0 }
    }
}

/// `lm::renderReference`: renders a state with notes in blocks; interleaved stereo.
pub fn render_reference(
    state: &[f64],
    notes: &[RefNote],
    sample_rate: f64,
    length: i32,
    block: i32,
    table: Option<&Table>,
) -> Vec<f32> {
    let mut e = Engine::new();
    e.prepare(sample_rate);
    let mut v = *defaults();
    for i in 0..state.len().min(v.len()) {
        v[i] = state[i];
    }
    e.set_values(&v);
    if let Some(t) = table {
        e.set_table(t);
    }
    let length = length.max(0) as usize;
    let mut out = vec![0.0f32; length * 2];
    let block = block.clamp(1, MAX_BLOCK as i32) as usize;
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let mut pos = 0usize;
    while pos < length {
        let c = block.min(length - pos);
        for nt in notes {
            if nt.start >= pos as i32 && nt.start < (pos + c) as i32 {
                e.note(nt.key, nt.velocity, nt.cents);
            }
            if nt.release >= pos as i32 && nt.release < (pos + c) as i32 {
                e.note(nt.key, 0.0, 0.0);
            }
        }
        for x in &mut l[..c] {
            *x = 0.0;
        }
        for x in &mut r[..c] {
            *x = 0.0;
        }
        e.render(&mut l[..c], &mut r[..c], c);
        for i in 0..c {
            out[(pos + i) * 2] = l[i];
            out[(pos + i) * 2 + 1] = r[i];
        }
        pos += c;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected orders from libstdc++ 15's std::sort (g++ -O2) on the same inputs.
    #[test]
    fn cpp_sort_ties_match_libstdcxx() {
        let n = 48;
        let key: Vec<i32> = (0..n).map(|i| ((i * 7 + i / 3) % 5) as i32).collect();
        let mut v: Vec<usize> = (0..n).collect();
        cpp_sort_by(&mut v, |a, b| key[a] > key[b]);
        assert_eq!(
            v,
            vec![
                47, 2, 4, 6, 21, 19, 17, 32, 34, 36, 25, 23, 27, 12, 38, 10, 40, 8, 42, 33, 31, 29, 44, 46, 1,
                3, 18, 16, 14, 5, 7, 9, 39, 37, 24, 35, 20, 22, 13, 45, 43, 0, 41, 11, 15, 30, 28, 26
            ]
        );
        let mut v: Vec<usize> = (0..n).collect();
        cpp_sort_by(&mut v, |a, b| key[a] < key[b]);
        assert_eq!(
            v,
            vec![
                0, 26, 45, 28, 43, 41, 30, 15, 11, 13, 24, 22, 20, 35, 37, 39, 9, 7, 5, 33, 31, 29, 44, 46, 1,
                18, 3, 16, 14, 8, 40, 10, 38, 12, 42, 25, 27, 23, 6, 4, 2, 47, 36, 34, 32, 17, 19, 21
            ]
        );
        let n = 96;
        let key: Vec<i32> = (0..n).map(|i| ((i * 13) % 7) as i32).collect();
        let mut v: Vec<usize> = (0..n).collect();
        cpp_sort_by(&mut v, |a, b| key[a] > key[b]);
        assert_eq!(
            v,
            vec![
                1, 50, 43, 57, 36, 64, 29, 71, 22, 78, 15, 85, 92, 8, 23, 93, 65, 37, 30, 72, 58, 2, 9, 79, 44,
                16, 51, 86, 87, 3, 59, 38, 45, 52, 94, 66, 31, 73, 24, 80, 17, 10, 60, 67, 88, 53, 74, 81, 95, 4,
                25, 46, 18, 32, 39, 11, 75, 26, 19, 68, 82, 33, 12, 61, 40, 89, 54, 5, 47, 13, 83, 90, 6, 20, 76,
                48, 27, 69, 55, 34, 62, 41, 0, 21, 49, 42, 91, 56, 7, 35, 63, 84, 28, 14, 70, 77
            ]
        );
    }

    #[test]
    fn param_text_matches_snprintf_edges() {
        use super::p::*;
        assert_eq!(param_text(HARDNESS, 0.5), "50 %");
        assert_eq!(param_text(MOTOR, 0.0), "Off");
        assert_eq!(param_text(MOTOR, 5.5), "5.5 Hz");
        assert_eq!(param_text(RELEASE, 1.0), "Ring");
        assert_eq!(param_text(RELEASE, 0.0), "30 ms");
        assert_eq!(param_text(TONE, 0.25), "+25 %");
        assert_eq!(param_text(TONE, -0.25), "-25 %");
        assert_eq!(param_text(VOLUME, 3.0), "+3.0 dB");
        assert_eq!(param_text(VOLUME, -6.0), "-6.0 dB");
        assert_eq!(param_text(NOISE, -40.0), "Off");
        assert_eq!(param_text(NOISE, 12.0), "+12.0 dB");
        assert_eq!(param_text(MODEL, 4.0), "Tubular Bells");
        assert_eq!(param_text(MODEL, 99.0), "Kalimba");
        // snprintf "%.*f" spellings for non-finite values (the C++ `fixed`)
        assert_eq!(param_text(HARDNESS, f64::NAN), "nan %");
        assert_eq!(param_text(VOLUME, f64::INFINITY), "+inf dB");
        assert_eq!(param_text(VOLUME, f64::NEG_INFINITY), "-inf dB");
        assert_eq!(param_text(MOTOR, f64::NAN), "nan Hz");
        assert_eq!(param_text(RELEASE, f64::NAN), "nan s");
        assert_eq!(param_text(TONE, f64::NAN), "nan %");
    }

    #[test]
    fn negative_length_is_empty() {
        let s = preset_values(model::MARIMBA);
        assert!(render_reference(&s, &[RefNote::default()], 48000.0, -5, 256, None).is_empty());
        assert!(render_reference(&s, &[], 48000.0, 0, 256, None).is_empty());
    }

    #[test]
    fn metadata_and_table_override_work() {
        assert_eq!(model_id(model::MARIMBA), "marimba");
        assert_eq!(model_id(model::KALIMBA), "kalimba");
        assert_eq!(param_name(p::HARDNESS), "Hardness");
        assert_eq!(param_name(999), "");
        assert!(Engine::footprint_bytes() > 0);
        for m in 0..MODEL_COUNT as i32 {
            let t = built_in_table(m);
            assert!(table_memory_bytes(t) >= built_in_table_bytes(m));
        }

        let mut e = Engine::new();
        e.prepare(48000.0);
        e.set_table(built_in_table(model::KALIMBA));
        e.note(60, 0.8, 0.0);
        assert_eq!(e.active_voices(), 1);
        assert!(e.modes_of_voice(0) > 0);
        e.clear_table();
        e.reset();
        assert!(e.idle());
    }
}
