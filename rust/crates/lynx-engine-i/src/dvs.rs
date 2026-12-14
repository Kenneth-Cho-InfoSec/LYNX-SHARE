//! DVS (Digital Vinyl System) timecode decoding. Port of `src/core/Dvs.{h,cpp}`.
//!
//! A control record (vinyl or CD) plays a "timecode": a sine carrier on both channels, the right one
//! 90° from the left, whose peaks are loud or quiet to spell a pseudo-random bit sequence (a linear
//! feedback shift register). The carrier's phase gives the speed and direction; once enough bits
//! agree with the register's rule, the register's value names the absolute place on the record. The
//! decoder turns the input into a position on the record, in seconds, which the Scratcher uses to
//! play its sample (1 s of record = 1 s of sample, looping).
//!
//! FL's Timecode type list and the decoder each entry creates (the state's timecode index in
//! brackets):
//!   Off [-1] · Serato Mk2, Side A [1] · Serato Mk2, Side B [2] · Serato CD [3] · Traktor Skratch
//!   Mk1, Side A [4] · Traktor Skratch Mk1, Side B [5] · Traktor Skratch Mk2, Side A [6] · Traktor
//!   Skratch Mk2, Side B [7] · Timecode CD [0].
//! LYNX decodes the five sine-and-amplitude formats (Serato Mk2 A / B, Serato CD, Traktor Mk1 A / B).
//! Traktor Mk2 and FL's "Timecode CD" use two other decoders in FL's engine that LYNX does not have
//! yet: [`supported`] says so and the decoder then reports no signal.
//!
//! Real-time safe after [`warm`]: the position tables (one per format, up to 2.1 M entries) are built
//! off the audio thread by `warm` and shared; until a table is ready the decoder still follows speed
//! and direction, it just cannot find the absolute place yet. No JUCE here (tests/Dvs167Tests.inc).

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// FL's Timecode type list, "Off" included (`comboCount`).
pub const COMBO_COUNT: i32 = 9;

// [DECOMP engine_x64 0x1800037c0] the five formats of FL's sine-and-amplitude decoder, by the
// state's timecode index.
const SERATO_A: Format = Format { bits: 20, seed: 0xa5411, taps: 0xa786c, length: 710_000, resolution: 1000, offset: 25.7, flags: 0x00 };
const SERATO_B: Format = Format { bits: 20, seed: 0xd76c6, taps: 0x9b0f2, length: 940_000, resolution: 1000, offset: 8.5, flags: 0x00 };
const SERATO_CD: Format = Format { bits: 20, seed: 0x30aef, taps: 0x34d54, length: 982_000, resolution: 1000, offset: 0.0, flags: 0x00 };
const TRAKTOR_A: Format = Format { bits: 23, seed: 0x759c41, taps: 0x410410, length: 1_500_001, resolution: 2000, offset: 0.0, flags: 0x70 };
const TRAKTOR_B: Format = Format { bits: 23, seed: 0x53e4f7, taps: 0x410410, length: 2_109_993, resolution: 2000, offset: 0.0, flags: 0x70 };

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Format {
    pub bits: i32,           // register length
    pub seed: u32,           // the register at the record's first cycle
    pub taps: u32,           // the feedback taps
    pub length: u32,         // cycles on the record
    pub resolution: i32,     // carrier frequency (cycles per second of record)
    pub offset: f64,         // seconds subtracted from the place the register names
    pub flags: u8,           // 0x10 reversed direction, 0x20 bits on the negative peaks, 0x40 left = primary
}

/// FL's list entry (0 = Off … 8 = Timecode CD) ↔ the state's timecode index (−1 = off).
///
/// [DECOMP Fruity Scratcher 0x733fe0] Off → −1, Timecode CD (the last entry) → 0, the others keep
/// their index.
pub fn state_of_combo(combo: i32) -> i32 {
    if combo <= 0 || combo >= COMBO_COUNT {
        return -1;
    }
    if combo == COMBO_COUNT - 1 { 0 } else { combo }
}

pub fn combo_of_state(state: i32) -> i32 {
    if state == 0 {
        return COMBO_COUNT - 1;
    }
    if state >= 1 && state < COMBO_COUNT - 1 { state } else { 0 }
}

pub fn combo_name(combo: i32) -> &'static str {
    const NAMES: [&str; COMBO_COUNT as usize] = [
        "Off",
        "Serato Mk2, Side A",
        "Serato Mk2, Side B",
        "Serato CD",
        "Traktor Skratch Mk1, Side A",
        "Traktor Skratch Mk1, Side B",
        "Traktor Skratch Mk2, Side A",
        "Traktor Skratch Mk2, Side B",
        "Timecode CD",
    ];
    if (0..COMBO_COUNT).contains(&combo) { NAMES[combo as usize] } else { NAMES[0] }
}

/// The format of a state's timecode index; `None` when LYNX has no decoder for it (off, Traktor Mk2,
/// Timecode CD).
///
/// [DECOMP engine_x64 createTimecodeDecoder 0x180001080]: 1 → Serato A (id 1), 2 → Serato B (id 0),
/// 3 → Serato CD (id 2), 4 / 5 → Traktor Mk1 A / B (ids 3 / 4); 6 / 7 = the Traktor Mk2 decoder,
/// 0 = the CD decoder.
pub fn format(state: i32) -> Option<&'static Format> {
    match state {
        1 => Some(&SERATO_A),
        2 => Some(&SERATO_B),
        3 => Some(&SERATO_CD),
        4 => Some(&TRAKTOR_A),
        5 => Some(&TRAKTOR_B),
        _ => None,
    }
}

pub fn supported(state: i32) -> bool {
    format(state).is_some()
}

fn parity(mut x: u32) -> i32 {
    let mut p = 0;
    while x != 0 {
        p ^= (x & 1) as i32;
        x >>= 1;
    }
    p
}

/// The register's next value (forwards), as the record spells it.
pub fn next_state(state: u32, f: &Format) -> u32 {
    let mask = (1u32 << f.bits) - 1;
    ((state << 1) & mask) | parity(state & f.taps) as u32
}

// --------------------------------------------------------------------------- position tables

/// The position table: (register << 32 | cycle) sorted by register.
struct Table {
    entries: Vec<u64>,
}

impl Table {
    fn find(&self, state: u32) -> Option<u32> {
        // std::lower_bound for the key (state << 32)
        let key = (state as u64) << 32;
        let at = self.entries.partition_point(|&e| e < key);
        let e = *self.entries.get(at)?;
        if (e >> 32) as u32 != state {
            return None;
        }
        Some(e as u32)
    }
}

const SLOTS: usize = 8;

fn tables() -> &'static Mutex<[Option<Arc<Table>>; SLOTS]> {
    static TABLES: OnceLock<Mutex<[Option<Arc<Table>>; SLOTS]>> = OnceLock::new();
    TABLES.get_or_init(|| Mutex::new(std::array::from_fn(|_| None)))
}

fn building() -> &'static Mutex<[bool; SLOTS]> {
    static BUILDING: OnceLock<Mutex<[bool; SLOTS]>> = OnceLock::new();
    BUILDING.get_or_init(|| Mutex::new([false; SLOTS]))
}

fn table_of(state: i32) -> Option<Arc<Table>> {
    if state < 0 || state as usize >= SLOTS {
        return None;
    }
    tables().lock().unwrap()[state as usize].clone()
}

fn build(state: i32) {
    let f = format(state).expect("build only for a supported state");
    let mut entries = Vec::with_capacity(f.length as usize);
    let mut s = f.seed;
    for i in 0..f.length {
        entries.push(((s as u64) << 32) | i as u64);
        s = next_state(s, f);
    }
    entries.sort_unstable();
    let table = Table { entries };
    // Kept for the program's life (shared by every decoder), as in the C++.
    tables().lock().unwrap()[state as usize] = Some(Arc::new(table));
    building().lock().unwrap()[state as usize] = false;
}

/// Builds the format's position table in the background (any thread but the audio thread; returns at
/// once). With `wait` it blocks until the table is ready (tests, offline renders).
pub fn warm(state: i32, wait: bool) {
    if format(state).is_none() {
        return;
    }
    let start = {
        let mut b = building().lock().unwrap();
        let ready = tables().lock().unwrap()[state as usize].is_some();
        if !ready && !b[state as usize] {
            b[state as usize] = true;
            true
        } else {
            false
        }
    };
    if start {
        if wait {
            build(state);
        } else {
            std::thread::spawn(move || build(state));
        }
    }
    if wait {
        while table_of(state).is_none() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

// --------------------------------------------------------------------------- decoder

#[derive(Clone, Copy)]
struct Crossing {
    positive: bool,
    crossed: bool,
    zero: f32,
}

impl Crossing {
    fn new() -> Self {
        Self { positive: false, crossed: false, zero: 0.0 }
    }

    fn feed(&mut self, x: f32, k: f32) {
        // [DECOMP 0x180003c10] a zero crossing with 0.004 of hysteresis around a fast-moving zero
        // (the signal's own low frequencies: rumble and DC follow the record)
        self.crossed = false;
        if !self.positive {
            if x > self.zero + 0.004 {
                self.positive = true;
                self.crossed = true;
            }
        } else if x < self.zero - 0.004 {
            self.positive = false;
            self.crossed = true;
        }
        self.zero += (x - self.zero) * k;
    }
}

pub struct Decoder {
    fmt: Option<&'static Format>,
    state_index: i32,
    rate: f64,
    dt: f64,
    zero_k: f32,
    primary: Crossing,
    secondary: Crossing,
    dir_forward: bool,
    reg: u32,
    valid: i32,
    ref_level: f32,
    filt_x: f64,
    velocity: f64,
    pos: f64,
    lock_count: i32,
}

impl Default for Decoder {
    fn default() -> Self {
        Self {
            fmt: None,
            state_index: -1,
            rate: 44100.0,
            dt: 1.0 / 44100.0,
            zero_k: 0.02,
            primary: Crossing::new(),
            secondary: Crossing::new(),
            dir_forward: true,
            reg: 0,
            valid: 0,
            ref_level: 1.0,
            filt_x: 0.0,
            velocity: 0.0,
            pos: 0.0,
            lock_count: 0,
        }
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Configure: the state's timecode index and the sample rate (no allocation: callable on the
    /// audio thread).
    pub fn configure(&mut self, state: i32, sample_rate: f64) {
        self.fmt = format(state);
        self.state_index = state;
        self.rate = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.dt = 1.0 / self.rate;
        // [DECOMP 0x1800037c0] the zero's time constant: 1/900 s
        self.zero_k = (1.0 - (-1.0 / (self.rate / 900.0)).exp()) as f32;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.primary = Crossing::new();
        self.secondary = Crossing::new();
        self.dir_forward = true;
        self.reg = 0;
        self.valid = 0;
        self.ref_level = 1.0;
        self.filt_x = 0.0;
        self.velocity = 0.0;
        self.pos = 0.0;
        self.lock_count = 0;
    }

    fn shift_in(&mut self, bit: bool) {
        // [DECOMP 0x180003aa0] the bit enters the register at the end the needle moves towards;
        // 25 bits in a row that follow the register's rule name a place on the record.
        let f = self.fmt.expect("shift_in only with a format");
        let mask = (1u32 << f.bits) - 1;
        let (predicted, next);
        if self.dir_forward {
            predicted = ((self.reg << 1) & mask) | parity(self.reg & f.taps) as u32;
            next = ((self.reg << 1) & mask) | if bit { 1 } else { 0 };
        } else {
            predicted = ((parity((((f.taps << 1) & mask) | 1) & self.reg) as u32) << (f.bits - 1)) | (self.reg >> 1);
            next = (if bit { 1u32 } else { 0 }) << (f.bits - 1) | (self.reg >> 1);
        }
        self.reg = next;
        if predicted != next {
            self.valid = 0;
            return;
        }
        self.valid += 1;
        if self.valid <= 24 {
            return;
        }
        let cycle = match table_of(self.state_index).and_then(|t| t.find(next)) {
            Some(c) => c,
            None => return,
        };
        // [DECOMP 0x180003e80] the place the register names; the running position jumps there when
        // it is 0.1 s away.
        let named = cycle as f64 / f.resolution as f64 - f.offset;
        if (named - self.pos).abs() > 0.1 {
            self.pos = named;
        }
        self.lock_count += 1;
    }

    /// One stereo frame of the input.
    pub fn process(&mut self, left: f32, right: f32) {
        let f = match self.fmt {
            Some(f) => f,
            None => return,
        };
        // [DECOMP 0x180003df0] the primary channel is the right one unless the format says left.
        let left_primary = (f.flags & 0x40) != 0;
        let (p_in, s_in) = if left_primary { (left, right) } else { (right, left) };
        self.primary.feed(p_in, self.zero_k);
        self.secondary.feed(s_in, self.zero_k);

        let mut step = 0.0f64;
        if self.primary.crossed || self.secondary.crossed {
            // the order of the two channels' crossings gives the direction
            let mut fwd = if self.primary.crossed {
                self.primary.positive != self.secondary.positive
            } else {
                self.primary.positive == self.secondary.positive
            };
            if (f.flags & 0x10) != 0 {
                fwd = !fwd;
            }
            if fwd != self.dir_forward {
                self.dir_forward = fwd;
                self.valid = 0;
            }
            step = 0.25 / f.resolution as f64; // a quarter of a cycle per crossing
        }
        if !self.dir_forward {
            step = -step;
        }

        // the speed tracker (alpha 1/512, beta 1/131072 per sample)
        let predicted = self.dt * self.velocity + self.filt_x;
        let err = step - predicted;
        self.filt_x = (err * 0.001953121185 + predicted) - step;
        self.velocity += err * 7.62937963e-06 / self.dt;

        // a bit on each peak of the primary channel (the secondary's crossing): loud = 1, quiet = 0
        let want_positive = (f.flags & 0x20) == 0;
        if self.secondary.crossed && self.primary.positive == want_positive {
            let level = (p_in - self.primary.zero).abs();
            self.shift_in(level > self.ref_level);
            self.ref_level += (level - self.ref_level) * (1.0 / 48.0);
        }

        // [DECOMP 0x180003f10] the running position follows the speed
        self.pos += self.velocity / self.rate;
    }

    pub fn active(&self) -> bool {
        self.fmt.is_some()
    }
    /// Seconds on the record.
    pub fn position(&self) -> f64 {
        self.pos
    }
    /// Record seconds per second (1 = normal speed, < 0 backwards).
    pub fn pitch(&self) -> f64 {
        self.velocity
    }
    pub fn forwards(&self) -> bool {
        self.dir_forward
    }
    /// The register named a place at least once.
    pub fn locked(&self) -> bool {
        self.lock_count > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    // tests/DvsSignal.h: a generated control record — a sine carrier on both channels a quarter
    // cycle apart, each cycle's peak loud (bit 1) or quiet (bit 0) to spell the register's bit
    // sequence.
    struct Signal {
        left: Vec<f32>,
        right: Vec<f32>,
        place: Vec<f64>, // the record's place under the needle at each frame (seconds, as the decoder names it)
    }

    fn make(f: &Format, start: f64, speed: &dyn Fn(f64) -> f64, frames: usize, rate: f64) -> Signal {
        let amp = 0.5f64;
        let quiet = 0.7f64;
        // the cycles the signal can reach, and their bits (the register's newest bit at each cycle)
        let mut c = (start + f.offset) * f.resolution as f64;
        let (mut lo, mut hi) = (c, c);
        {
            let mut x = c;
            for i in 0..frames {
                x += speed(i as f64 / rate) * f.resolution as f64 / rate;
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        let first = (0.0f64).max(lo.floor() - 2.0) as i64;
        let last = hi.ceil() as i64 + 2;
        let mut bits = vec![0u8; (last - first + 1) as usize];
        let mut s = f.seed;
        for i in 0..=last {
            if i >= first {
                bits[(i - first) as usize] = (s & 1) as u8;
            }
            s = next_state(s, f);
        }

        let mut out = Signal { left: vec![0.0; frames], right: vec![0.0; frames], place: vec![0.0; frames] };
        let flip = (f.flags & 0x10) != 0;
        let left_primary = (f.flags & 0x40) != 0;
        for i in 0..frames {
            let cycle = c.floor() as i64;
            let phase = 2.0 * std::f64::consts::PI * (c - cycle as f64);
            let bit = if (first..=last).contains(&cycle) { bits[(cycle - first) as usize] } else { 0 };
            let a = amp * if bit != 0 { 1.0 } else { quiet };
            let primary = (a * phase.sin()) as f32;
            let secondary = (a * if flip { phase.cos() } else { -phase.cos() }) as f32;
            out.left[i] = if left_primary { primary } else { secondary };
            out.right[i] = if left_primary { secondary } else { primary };
            out.place[i] = c / f.resolution as f64 - f.offset;
            c += speed(i as f64 / rate) * f.resolution as f64 / rate;
        }
        out
    }

    // dvs167_types_and_state (DVS part; the Scratcher state checks belong to the Scratcher port).
    #[test]
    fn types_and_state() {
        // FL's list: Off → −1, Timecode CD (last) → 0, the others keep their index [DECOMP 0x733fe0]
        assert_eq!(state_of_combo(0), -1);
        assert_eq!(state_of_combo(1), 1);
        assert_eq!(state_of_combo(7), 7);
        assert_eq!(state_of_combo(8), 0);
        for c in 0..COMBO_COUNT {
            assert_eq!(combo_of_state(state_of_combo(c)), c);
        }
        assert_eq!(combo_name(3), "Serato CD");
        assert_eq!(combo_name(8), "Timecode CD");
        assert_eq!(combo_name(-1), "Off");
        assert_eq!(combo_name(99), "Off");
        assert!(supported(1) && supported(5) && !supported(0) && !supported(6) && !supported(-1));
        // the formats [DECOMP engine_x64 0x1800037c0]
        assert_eq!(format(1).unwrap().length, 710_000);
        assert_eq!(format(1).unwrap().offset, 25.7);
        assert_eq!(format(4).unwrap().resolution, 2000);
        assert_eq!(format(5).unwrap().bits, 23);
        assert_eq!(format(5).unwrap().flags, 0x70);
        assert_eq!(format(3).unwrap().taps, 0x34d54);
    }

    // dvs167_register_and_table
    #[test]
    fn register_and_table() {
        // the register's sequence: maximal length over the record (no repeat within it), Serato A
        let f = *format(1).unwrap();
        let mut s = f.seed;
        let mut seen = HashSet::new();
        for _ in 0..20_000 {
            seen.insert(s);
            s = next_state(s, &f);
        }
        assert_eq!(seen.len(), 20_000);
        // the position table: a record decoded from its own start names the right place
        warm(1, true);
        warm(4, true);
        let mut dec = Decoder::new();
        dec.configure(1, 44100.0);
        let sig = make(&f, 0.0, &|_| 1.0, 44100, 44100.0);
        for i in 0..44100 {
            dec.process(sig.left[i], sig.right[i]);
        }
        // (from a cold start the place runs on the pitch until it is 0.1 s off, as in FL: the first
        // lock's few ms stay)
        assert!(dec.locked() && (dec.position() - sig.place[44099]).abs() < 0.01);
    }

    // dvs167_decoder_follows_the_record
    #[test]
    fn decoder_follows_the_record() {
        for st in [1, 2, 3, 4, 5] {
            warm(st, true);
            let f = *format(st).unwrap();
            for speed in [1.0, 0.5, 1.5, -1.0] {
                let rate = if st == 2 { 48000.0 } else { 44100.0 };
                let sig = make(&f, 60.0, &|_| speed, (rate * 2.0) as usize, rate);
                let mut dec = Decoder::new();
                dec.configure(st, rate);
                for i in 0..sig.left.len() {
                    dec.process(sig.left[i], sig.right[i]);
                }
                assert!((dec.pitch() - speed).abs() < 0.005, "state {st} speed {speed}: pitch {}", dec.pitch());
                assert_eq!(dec.forwards(), speed > 0.0, "state {st} speed {speed}");
                // forwards the register names the place; backwards it lags by its own length (FL's
                // reading); Serato CD's taps miss the register's top bit, so FL's backwards rule
                // never agrees: speed only (position from 0)
                if speed > 0.0 {
                    assert!(
                        dec.locked() && (dec.position() - sig.place[sig.place.len() - 1]).abs() < 0.005,
                        "state {st} speed {speed}: pos {} want {}",
                        dec.position(),
                        sig.place[sig.place.len() - 1]
                    );
                } else if st != 3 {
                    assert!(
                        dec.locked()
                            && (dec.position() - sig.place[sig.place.len() - 1]).abs()
                                < (f.bits as f64 + 1.0) / f.resolution as f64,
                        "state {st} speed {speed}: pos {} want {}",
                        dec.position(),
                        sig.place[sig.place.len() - 1]
                    );
                } else {
                    assert!(!dec.locked(), "state {st} backwards must not lock");
                }
            }
        }
        // a scratch: forwards, a stop, backwards, forwards again; the decoder keeps up (within
        // 30 ms) once locked
        let f = *format(1).unwrap();
        let scratch = |t: f64| {
            if t < 1.0 {
                1.0
            } else if t < 1.3 {
                1.0 - (t - 1.0) / 0.15
            } else if t < 1.6 {
                -1.0
            } else {
                1.0
            }
        };
        let sig = make(&f, 120.0, &scratch, 44100 * 3, 44100.0);
        let mut dec = Decoder::new();
        dec.configure(1, 44100.0);
        let mut worst = 0.0f64;
        for i in 0..sig.left.len() {
            dec.process(sig.left[i], sig.right[i]);
            if i > 22050 {
                worst = worst.max((dec.position() - sig.place[i]).abs());
            }
        }
        assert!(worst < 0.03, "scratch worst error {worst}");
        // the unsupported types decode nothing
        let mut none = Decoder::new();
        none.configure(6, 44100.0);
        assert!(!none.active());
    }
}
