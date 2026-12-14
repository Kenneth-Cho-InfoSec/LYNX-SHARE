//! The audio logger's memory: the last 1, 2, 5 or 10 minutes of the Master, kept in RAM, nothing on
//! disk until a dump. Port of `src/core/RollingAudioLog.{h,cpp}` (round 181b).
//!
//! Real-time rules, as in the C++:
//!  - the whole buffer is allocated by the control side (UI / device start), never by the audio thread;
//!  - off costs one relaxed atomic load per call and no memory (the buffer is freed);
//!  - on costs a copy of the block plus a scan that stops at the first sample that isn't silent;
//!  - the audio thread never waits and takes no lock: while the control side swaps or copies the buffer
//!    (a few ms), the blocks in between are simply not logged.
//!
//! Memory: 8 bytes per frame (stereo 32-bit float), that is seconds * rate * 8 bytes:
//!                44.1 kHz    48 kHz     96 kHz
//!     1 minute     20 MiB     22 MiB     44 MiB
//!     2 minutes    40 MiB     44 MiB     88 MiB
//!     5 minutes   101 MiB    110 MiB    220 MiB
//!    10 minutes   202 MiB    220 MiB    440 MiB
//! A dump needs the same amount again for as long as it takes to write the file.
//!
//! # Why `unsafe`
//! The C++ shares the ring and the spill between the audio thread and the control side with a
//! store/load handshake and plain buffers. Rust has no safe way to express a non-blocking,
//! allocation-free audio writer over a buffer the control side may take over. The handshake is the
//! same one as the C++ (`writable` / `writing`, `active` / `writing`, all sequentially consistent),
//! and it gives exclusive access to each buffer: the writer owns the ring while `writable`, the
//! control side owns it after [`RollingAudioLog::stop_writer`]; the spill is the writer's while
//! `active` and the control side's only after [`RollingAudioLog::stop_completely`].

use std::cell::UnsafeCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

const SEQ: Ordering = Ordering::SeqCst;

pub const DEFAULT_SECONDS: i32 = 60;
/// A block counts as silent while every sample stays within this level ...
pub const SILENCE_LEVEL: f32 = 1.0e-6;
/// ... and after this long of it nothing more is stored, so a pause doesn't push the music out of the buffer.
pub const SILENCE_HOLD_SECONDS: i32 = 8;
/// While a dump or a new length has the ring, the audio waits in a small second buffer; it joins at the next block.
pub const SPILL_SECONDS: f64 = 1.0;

/// Where in the Master's chain the caller stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Position {
    /// The Master's input, before its effects.
    PreEffects = 0,
    /// After the effects and the track EQ, before the fader.
    #[default]
    PostEffects = 1,
}

/// The contents of the log, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dump {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub rate: f64,
}

/// The ring: owned by the writer while `writable`, by the control side otherwise.
struct Ring {
    samples: Vec<f32>, // interleaved left / right
    head: usize,       // the frame written next
    silent_frames: i64,
    silence_limit: i64,
}

impl Ring {
    fn new() -> Self {
        Self {
            samples: Vec::new(),
            head: 0,
            silent_frames: 0,
            silence_limit: 0,
        }
    }

    /// Copies `n` frames in (the last ones that fit), or drops the whole block while it is silent.
    ///
    /// # Safety
    /// `l` and `r` must point to at least `n` readable floats, and `capacity > 0`.
    unsafe fn store(&mut self, capacity: usize, l: *const f32, r: *const f32, n: usize) {
        // both channels within the level? stops at the first sample that isn't (at once, while music plays)
        let mut silent = true;
        let mut i = 0;
        while i < n && silent {
            // SAFETY: i < n and the caller guarantees n readable samples.
            let left = unsafe { *l.add(i) };
            let right = unsafe { *r.add(i) };
            silent = left.abs() <= SILENCE_LEVEL && right.abs() <= SILENCE_LEVEL;
            i += 1;
        }

        self.silent_frames = if silent {
            self.silent_frames + n as i64
        } else {
            0
        };
        if self.silent_frames > self.silence_limit || capacity == 0 {
            return;
        }

        // a block longer than the whole buffer: only its end can stay
        let count = n.min(capacity);
        let skip = n - count;
        let out = self.samples.as_mut_ptr();
        let mut at = self.head;
        for i in 0..count {
            // SAFETY: `at < capacity` (the ring's own length) and the ring holds capacity * 2 floats;
            // `skip + i < n` and the caller guarantees n readable samples.
            unsafe {
                *out.add(at * 2) = *l.add(skip + i);
                *out.add(at * 2 + 1) = *r.add(skip + i);
            }
            at += 1;
            if at == capacity {
                at = 0;
            }
        }
        self.head = at;
    }
}

/// The small second buffer: the writer's while `active`, the control side's after `stop_completely`.
struct Spill {
    data: Vec<f32>, // left, then right
    capacity: usize,
    used: usize,
}

impl Spill {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            capacity: 0,
            used: 0,
        }
    }
}

struct Control {
    enabled: bool,
    seconds: i32,
    rate: f64,
}

/// Clears `writing` even if the audio path panics (a stuck `writing` would hang the control side).
struct Writing<'a>(&'a AtomicBool);

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        self.0.store(false, SEQ);
    }
}

fn try_zeroed(len: usize) -> Option<Vec<f32>> {
    if len == 0 {
        return None;
    }
    let mut v: Vec<f32> = Vec::new();
    if v.try_reserve_exact(len).is_err() {
        return None;
    }
    v.resize(len, 0.0);
    Some(v)
}

pub struct RollingAudioLog {
    active: AtomicBool,   // a ring exists; false: the writer touches nothing
    writable: AtomicBool, // false: the control side has the ring, the writer fills the spill
    lost: AtomicUsize,
    writing: AtomicBool,
    position: AtomicU8,
    capacity: AtomicUsize, // frames; also inside Ring's writer, read here by the control side
    ring: UnsafeCell<Ring>,
    spill: UnsafeCell<Spill>,
    control: Mutex<Control>,
}

// SAFETY: every buffer access is exclusive, enforced by the handshake described in the module docs.
unsafe impl Sync for RollingAudioLog {}

impl Default for RollingAudioLog {
    fn default() -> Self {
        Self::new()
    }
}

impl RollingAudioLog {
    pub fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            writable: AtomicBool::new(false),
            lost: AtomicUsize::new(0),
            writing: AtomicBool::new(false),
            position: AtomicU8::new(Position::PostEffects as u8),
            capacity: AtomicUsize::new(0),
            ring: UnsafeCell::new(Ring::new()),
            spill: UnsafeCell::new(Spill::new()),
            control: Mutex::new(Control {
                enabled: false,
                seconds: DEFAULT_SECONDS,
                rate: 0.0,
            }),
        }
    }

    // --- control side (any non-audio thread; serialised by a mutex the audio thread never touches) ---

    /// Nothing is allocated until it is enabled AND the rate is known.
    pub fn set_enabled(&self, on: bool) {
        let mut control = self.control.lock().unwrap();
        if on == control.enabled {
            return;
        }
        control.enabled = on;
        let frames = if on && control.rate > 0.0 {
            (control.seconds as f64 * control.rate) as usize
        } else {
            0
        };
        self.reallocate(frames, false, control.rate);
    }

    /// Keeps the newest audio that fits the new length.
    pub fn set_length_seconds(&self, new_seconds: i32) {
        let mut control = self.control.lock().unwrap();
        let new_seconds = new_seconds.max(1);
        if new_seconds == control.seconds {
            return;
        }
        control.seconds = new_seconds;
        if control.enabled && control.rate > 0.0 {
            self.reallocate((control.seconds as f64 * control.rate) as usize, true, control.rate);
        }
    }

    /// Audio at the old rate would play wrong: another rate starts empty.
    pub fn set_sample_rate(&self, new_rate: f64) {
        let mut control = self.control.lock().unwrap();
        if new_rate <= 0.0 || new_rate == control.rate {
            return;
        }
        control.rate = new_rate;
        if control.enabled {
            self.reallocate((control.seconds as f64 * control.rate) as usize, false, control.rate);
        }
    }

    pub fn set_position(&self, p: Position) {
        self.position.store(p as u8, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.control.lock().unwrap().enabled
    }

    pub fn length_seconds(&self) -> i32 {
        self.control.lock().unwrap().seconds
    }

    pub fn position(&self) -> Position {
        match self.position.load(Ordering::Relaxed) {
            0 => Position::PreEffects,
            _ => Position::PostEffects,
        }
    }

    pub fn sample_rate(&self) -> f64 {
        self.control.lock().unwrap().rate
    }

    pub fn bytes_in_use(&self) -> usize {
        self.frames_capacity() * 2 * std::mem::size_of::<f32>()
    }

    pub fn frames_capacity(&self) -> usize {
        let _control = self.control.lock().unwrap();
        self.capacity.load(SEQ)
    }

    /// Frames that didn't fit the second buffer during a pause (a control thread stalled for over
    /// [`SPILL_SECONDS`]).
    pub fn lost_frames(&self) -> usize {
        self.lost.load(Ordering::Relaxed)
    }

    /// The contents, oldest first, without the exact zeros at both ends. The log is not cleared and
    /// keeps logging. False when there is nothing above the silence level ("the logger is empty").
    pub fn dump(&self, out: &mut Dump) -> bool {
        let control = self.control.lock().unwrap();
        *out = Dump::default();
        let capacity = self.capacity.load(SEQ);
        if capacity == 0 {
            return false;
        }

        // made before the writer stops; the pause is only the two copies
        let mut copy = vec![0.0f32; capacity * 2];
        self.stop_writer();
        {
            // SAFETY: `writable` is false and the writer has left the ring (stop_writer).
            let ring = unsafe { &mut *self.ring.get() };
            let oldest = ring.head;
            copy[..(capacity - oldest) * 2].copy_from_slice(&ring.samples[oldest * 2..]);
            copy[(capacity - oldest) * 2..].copy_from_slice(&ring.samples[..oldest * 2]);
        }
        self.start_writer();

        let is_zero =
            |frame: usize| copy[frame * 2] == 0.0 && copy[frame * 2 + 1] == 0.0;
        let mut first = 0;
        let mut last = capacity; // [first, last)
        while first + 1 < last && is_zero(first) {
            first += 1;
        }
        while last - 1 > first && is_zero(last - 1) {
            last -= 1;
        }

        let mut audible = false;
        for frame in first..last {
            if !audible {
                audible =
                    copy[frame * 2].abs() > SILENCE_LEVEL || copy[frame * 2 + 1].abs() > SILENCE_LEVEL;
            }
        }
        if !audible {
            return false;
        }

        out.left.resize(last - first, 0.0);
        out.right.resize(last - first, 0.0);
        for frame in first..last {
            out.left[frame - first] = copy[frame * 2];
            out.right[frame - first] = copy[frame * 2 + 1];
        }
        out.rate = control.rate;
        true
    }

    // --- audio thread ---

    /// `right` may be `None` (mono). `at` says where in the Master's chain the caller stands.
    /// Never allocates, locks or waits.
    pub fn push(&self, at: Position, left: &[f32], right: Option<&[f32]>, n: usize) {
        if !self.active.load(Ordering::Relaxed) || self.position.load(Ordering::Relaxed) != at as u8 {
            return;
        }
        self.push_block(left, right, n);
    }

    fn push_block(&self, left: &[f32], right: Option<&[f32]>, n: usize) {
        self.writing.store(true, SEQ);
        let _writing = Writing(&self.writing);

        if !self.active.load(SEQ) || n == 0 || left.is_empty() {
            return;
        }
        let right = right.unwrap_or(left);
        // The C++ trusts the caller's n; slices carry their length, so clamp instead of reading past them.
        let n = n.min(left.len()).min(right.len());
        if n == 0 {
            return;
        }

        if self.writable.load(SEQ) {
            let capacity = self.capacity.load(SEQ);
            // SAFETY: the writer owns the ring while `writable`, and the spill while `active`.
            unsafe {
                let ring = &mut *self.ring.get();
                let spill = &mut *self.spill.get();
                if spill.used > 0 {
                    // what came during a pause goes first
                    let used = spill.used;
                    let at = spill.data.as_ptr();
                    ring.store(capacity, at, at.add(spill.capacity), used);
                    spill.used = 0;
                }
                ring.store(capacity, left.as_ptr(), right.as_ptr(), n);
            }
        } else {
            // SAFETY: the writer owns the spill while `active`; the ring belongs to the control side.
            unsafe {
                let spill = &mut *self.spill.get();
                // the control side has the ring for a moment: keep the audio aside rather than lose it or wait
                let count = n.min(spill.capacity.saturating_sub(spill.used));
                if count > 0 {
                    std::ptr::copy_nonoverlapping(
                        left.as_ptr(),
                        spill.data.as_mut_ptr().add(spill.used),
                        count,
                    );
                    std::ptr::copy_nonoverlapping(
                        right.as_ptr(),
                        spill.data.as_mut_ptr().add(spill.capacity + spill.used),
                        count,
                    );
                }
                spill.used += count;
                if count < n {
                    self.lost.fetch_add(n - count, Ordering::Relaxed);
                }
            }
        }
    }

    fn stop_writer(&self) {
        // pairs with push_block: either it sees writable == false, or this sees writing == true and
        // waits for that one block. From here on the writer leaves the ring alone and fills the spill.
        self.writable.store(false, SEQ);
        while self.writing.load(SEQ) {
            std::thread::yield_now();
        }
    }

    fn start_writer(&self) {
        self.writable.store(true, SEQ);
    }

    fn stop_completely(&self) {
        // the same handshake: after this the writer touches nothing at all
        self.active.store(false, SEQ);
        self.writable.store(false, SEQ);
        while self.writing.load(SEQ) {
            std::thread::yield_now();
        }
    }

    fn reallocate(&self, frames: usize, keep: bool, rate: f64) {
        // (the new buffers are made and cleared before the writer stops, so the pause is only the copy)
        let mut fresh = try_zeroed(frames * 2);

        if keep {
            if frames == 0 || fresh.is_none() {
                // no memory for the new length: the log stays as it is
                return;
            }

            self.stop_writer();
            let old;
            {
                // SAFETY: `writable` is false and the writer has left the ring.
                let ring = unsafe { &mut *self.ring.get() };
                let old_capacity = self.capacity.load(SEQ);
                let old_head = ring.head;
                old = std::mem::take(&mut ring.samples);
                ring.samples = fresh.take().expect("checked above");
                self.capacity.store(frames, SEQ);

                // the newest frames, in time order; an unfilled start stays zeros and a dump trims it
                let kept = old_capacity.min(frames);
                for i in 0..kept {
                    let from = (old_head + old_capacity - kept + i) % old_capacity;
                    ring.samples[i * 2] = old[from * 2];
                    ring.samples[i * 2 + 1] = old[from * 2 + 1];
                }
                ring.head = if frames == 0 { 0 } else { kept % frames };
            }
            self.start_writer();
            drop(old); // off the audio thread
            return;
        }

        let fresh_spill_capacity = if fresh.is_some() {
            (rate * SPILL_SECONDS).ceil() as usize
        } else {
            0
        };
        let fresh_spill = try_zeroed(fresh_spill_capacity * 2);
        if fresh_spill.is_none() {
            fresh = None;
        }

        self.stop_completely();
        let old_samples;
        let old_spill;
        {
            // SAFETY: the writer touches nothing (stop_completely).
            let ring = unsafe { &mut *self.ring.get() };
            let spill = unsafe { &mut *self.spill.get() };
            old_samples = std::mem::take(&mut ring.samples);
            old_spill = std::mem::take(&mut spill.data);
            let has_samples = fresh.is_some();
            ring.samples = fresh.take().unwrap_or_default();
            spill.data = fresh_spill.unwrap_or_default();
            self.capacity.store(if has_samples { frames } else { 0 }, SEQ);
            spill.capacity = if has_samples { fresh_spill_capacity } else { 0 };
            spill.used = 0;
            ring.head = 0;
            ring.silent_frames = 0;
            ring.silence_limit = (rate * SILENCE_HOLD_SECONDS as f64) as i64;
            self.lost.store(0, Ordering::Relaxed);
            if has_samples {
                self.writable.store(true, SEQ);
                self.active.store(true, SEQ);
            }
        }
        drop(old_samples);
        drop(old_spill);
    }
}

impl Drop for RollingAudioLog {
    fn drop(&mut self) {
        self.stop_completely();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::thread;
    use std::time::Duration;

    fn rolling_ramp(n: usize, start: f32) -> Vec<f32> {
        (0..n).map(|i| start + i as f32 * 0.001).collect()
    }

    #[test]
    fn logger181b_memory_per_length() {
        let log = RollingAudioLog::new();
        assert_eq!(log.bytes_in_use(), 0); // off: nothing allocated
        log.set_sample_rate(48000.0);
        assert_eq!(log.bytes_in_use(), 0);
        log.set_enabled(true);
        assert_eq!(log.bytes_in_use(), 60 * 48000 * 8); // 22 MiB
        log.set_length_seconds(120);
        assert_eq!(log.bytes_in_use(), 120 * 48000 * 8);
        log.set_length_seconds(300);
        assert_eq!(log.bytes_in_use(), 300 * 48000 * 8);
        log.set_length_seconds(600);
        assert_eq!(log.bytes_in_use(), 600 * 48000 * 8); // 220 MiB
        log.set_sample_rate(44100.0);
        assert_eq!(log.bytes_in_use(), 600 * 44100 * 8);
        log.set_enabled(false);
        assert_eq!(log.bytes_in_use(), 0); // freed when off
    }

    #[test]
    fn logger181b_off_writes_nothing_and_enable_waits_for_the_rate() {
        let log = RollingAudioLog::new();
        log.set_enabled(true); // on, but no device yet
        assert_eq!(log.bytes_in_use(), 0);
        let block = rolling_ramp(64, 0.1);
        log.push(Position::PostEffects, &block, Some(&block), 64); // must not crash
        let mut dump = Dump::default();
        assert!(!log.dump(&mut dump));
        log.set_sample_rate(1000.0);
        assert_eq!(log.frames_capacity(), 60000);
        log.set_enabled(false);
        log.push(Position::PostEffects, &block, Some(&block), 64);
        assert!(!log.dump(&mut dump));
    }

    #[test]
    fn logger181b_position_takes_only_its_own_tap() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(1000.0);
        log.set_enabled(true);
        assert_eq!(log.position(), Position::PostEffects); // FL's default
        let pre = vec![0.25f32; 10];
        let post = vec![0.5f32; 10];
        log.push(Position::PreEffects, &pre, Some(&pre), 10);
        log.push(Position::PostEffects, &post, Some(&post), 10);
        let mut d = Dump::default();
        assert!(log.dump(&mut d) && d.left.len() == 10 && d.left[0] == 0.5);
        log.set_position(Position::PreEffects);
        log.push(Position::PostEffects, &post, Some(&post), 10);
        log.push(Position::PreEffects, &pre, Some(&pre), 10);
        assert!(log.dump(&mut d) && d.left.len() == 20 && d.left[19] == 0.25 && d.left[9] == 0.5);
    }

    #[test]
    fn logger181b_wraps_keeping_the_newest_in_order() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(100.0);
        log.set_enabled(true); // 6000 frames
        log.set_length_seconds(1); // 100 frames
        assert_eq!(log.frames_capacity(), 100);
        let mut value = 1.0f32;
        for _ in 0..7 {
            // 280 frames: 180 fall out
            let mut l = vec![0.0f32; 40];
            let mut r = vec![0.0f32; 40];
            for i in 0..40 {
                l[i] = value;
                r[i] = -value;
                value += 1.0;
            }
            log.push(Position::PostEffects, &l, Some(&r), 40);
        }
        let mut d = Dump::default();
        assert!(log.dump(&mut d));
        assert!(d.left.len() == 100 && d.rate == 100.0);
        assert!(d.left[0] == 181.0 && d.left[99] == 280.0 && d.right[99] == -280.0);

        // the log isn't cleared by a dump and keeps logging
        log.push(Position::PostEffects, &[500.0], Some(&[500.0]), 1);
        assert!(log.dump(&mut d) && d.left[0] == 182.0 && d.left[99] == 500.0);

        // a block longer than the buffer keeps its end
        let huge = rolling_ramp(250, 1.0);
        log.push(Position::PostEffects, &huge, Some(&huge), 250);
        assert!(log.dump(&mut d) && d.left.len() == 100 && d.left[99] == huge[249]);
        assert_eq!(d.left[0], huge[150]);
    }

    #[test]
    fn logger181b_silence_stops_storing_after_8_seconds() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(100.0);
        log.set_enabled(true); // 6000 frames, 800 of silence stay
        let tone = vec![0.5f32; 100];
        let zero = vec![0.0f32; 100];
        let faint = vec![0.9e-6f32; 100];
        log.push(Position::PostEffects, &tone, Some(&tone), 100);
        for s in 0..40 {
            // 40 s of silence: 8 s stored
            let left = if s % 2 == 0 { &zero } else { &faint };
            log.push(Position::PostEffects, left, Some(&zero), 100);
        }
        log.push(Position::PostEffects, &tone, Some(&tone), 100);
        let mut d = Dump::default();
        assert!(log.dump(&mut d));
        assert_eq!(d.left.len(), 100 + 800 + 100);
        assert!(d.left[99] == 0.5 && d.left[100] == 0.0 && d.left[900] == 0.5);

        // only silence: nothing above the level, "the audio logger is empty"
        let quiet = RollingAudioLog::new();
        quiet.set_sample_rate(100.0);
        quiet.set_enabled(true);
        quiet.push(Position::PostEffects, &faint, Some(&faint), 100);
        assert!(!quiet.dump(&mut d));
        assert!(quiet.is_enabled()); // and it keeps working after that (FL's bug 21682)
        quiet.push(Position::PostEffects, &tone, Some(&tone), 100);
        assert!(quiet.dump(&mut d));
    }

    #[test]
    fn logger181b_resize_keeps_the_newest_audio() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(100.0);
        log.set_enabled(true);
        log.set_length_seconds(2);
        let a = rolling_ramp(150, 1.0);
        log.push(Position::PostEffects, &a, Some(&a), 150);
        log.set_length_seconds(1); // shorter: the last 100 frames
        let mut d = Dump::default();
        assert!(log.dump(&mut d) && d.left.len() == 100 && d.left[0] == a[50] && d.left[99] == a[149]);
        log.set_length_seconds(3); // longer: the same audio, with room after it
        assert!(log.dump(&mut d) && d.left.len() == 100 && d.left[0] == a[50] && d.left[99] == a[149]);
        log.push(Position::PostEffects, &a[..10], Some(&a[..10]), 10);
        assert!(log.dump(&mut d) && d.left.len() == 110 && d.left[100] == a[0]);
        // another rate starts empty
        log.set_sample_rate(200.0);
        assert!(!log.dump(&mut d));
    }

    // Every frame carries its number, so a lost, repeated or torn frame shows in a dump.
    #[test]
    fn logger181b_no_audio_is_lost_while_dumps_and_new_lengths_have_the_ring() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(48000.0);
        log.set_enabled(true);
        let stop = AtomicBool::new(false);
        let blocks = AtomicUsize::new(0);
        let mut intact = true;

        thread::scope(|scope| {
            scope.spawn(|| {
                let mut next = 1.0f32;
                let mut l = vec![0.0f32; 64];
                let mut r = vec![0.0f32; 64];
                while !stop.load(SEQ) {
                    for i in 0..64 {
                        l[i] = next;
                        r[i] = -next;
                        next += 1.0;
                    }
                    log.push(Position::PostEffects, &l, Some(&r), 64);
                    blocks.fetch_add(1, SEQ);
                    thread::sleep(Duration::from_micros(20)); // (faster than real time, not free-running)
                }
            });

            let mut d = Dump::default();
            for i in 0..60 {
                let before = blocks.load(SEQ);
                while blocks.load(SEQ) < before + 2 {
                    thread::yield_now();
                }
                log.set_length_seconds(i % 3 + 1);
                if log.dump(&mut d) {
                    for f in 0..d.left.len() {
                        intact = intact
                            && d.right[f] == -d.left[f]
                            && (f == 0 || d.left[f] == d.left[f - 1] + 1.0);
                    }
                }
            }
            stop.store(true, SEQ);
        });

        assert!(log.lost_frames() > 0 || intact); // (a thread stalled for over a second is the one case that may leave a gap)
        assert!(log.is_enabled());
    }

    #[test]
    fn logger181b_audio_comes_back_after_switching_off_and_on() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(1000.0);
        log.set_enabled(true);
        let stop = AtomicBool::new(false);
        let blocks = AtomicUsize::new(0);

        thread::scope(|scope| {
            scope.spawn(|| {
                let block = rolling_ramp(64, 0.1);
                while !stop.load(SEQ) {
                    log.push(Position::PostEffects, &block, Some(&block), 64);
                    blocks.fetch_add(1, SEQ);
                }
            });

            let mut d = Dump::default();
            for _ in 0..100 {
                log.set_enabled(false);
                log.set_enabled(true);
                let before = blocks.load(SEQ);
                while blocks.load(SEQ) < before + 3 {
                    // the third block has certainly met the new ring
                    thread::yield_now();
                }
                assert!(log.dump(&mut d));
            }
            stop.store(true, SEQ);
        });
    }

    #[test]
    fn logger181b_overrun_drops_and_counts_what_the_spill_cannot_hold() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(100.0);
        log.set_enabled(true); // spill holds one second: 100 frames
        // pretend the control side has the ring for longer than the spill lasts
        log.writable.store(false, SEQ);
        let block: Vec<f32> = (0..150).map(|i| (i + 1) as f32).collect();
        log.push(Position::PostEffects, &block, Some(&block), 150);
        assert_eq!(log.lost_frames(), 50);

        // the ring is free again: the spill joins at the next block
        log.writable.store(true, SEQ);
        let tail = vec![1000.0f32; 10];
        log.push(Position::PostEffects, &tail, Some(&tail), 10);
        let mut d = Dump::default();
        assert!(log.dump(&mut d));
        assert_eq!(d.left.len(), 110);
        assert_eq!(d.left[0], 1.0);
        assert_eq!(d.left[99], 100.0);
        assert_eq!(d.left[100], 1000.0);
        assert_eq!(d.right, d.left);
    }

    #[test]
    fn logger181b_mono_and_wrap() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(10.0);
        log.set_enabled(true); // 600 frames
        log.set_length_seconds(5); // 50 frames
        for i in 0..20 {
            let block = vec![(i + 1) as f32; 3];
            log.push(Position::PostEffects, &block, None, 3); // mono: right follows left
        }
        let mut d = Dump::default();
        assert!(log.dump(&mut d));
        assert_eq!(d.left.len(), 50);
        assert_eq!(d.right, d.left);
        assert_eq!(d.left[49], 20.0);
    }

    #[test]
    fn logger181b_control_edges() {
        let log = RollingAudioLog::new();
        assert_eq!(log.length_seconds(), DEFAULT_SECONDS);
        assert_eq!(log.sample_rate(), 0.0);
        assert!(!log.is_enabled());
        log.set_sample_rate(0.0); // not a rate: ignored
        log.set_sample_rate(-48000.0);
        assert_eq!(log.sample_rate(), 0.0);
        log.set_length_seconds(0); // at least one second
        assert_eq!(log.length_seconds(), 1);
        log.set_sample_rate(1000.0);
        log.set_enabled(true);
        assert_eq!(log.frames_capacity(), 1000);
        assert_eq!(log.bytes_in_use(), 1000 * 2 * 4);
        log.set_enabled(true); // already on: the ring stays
        assert_eq!(log.frames_capacity(), 1000);
        log.set_length_seconds(1); // unchanged: the ring stays
        assert_eq!(log.frames_capacity(), 1000);
        log.set_sample_rate(1000.0); // unchanged: the ring stays
        assert_eq!(log.frames_capacity(), 1000);
        log.set_position(Position::PreEffects);
        assert_eq!(log.position(), Position::PreEffects);
        log.set_position(Position::PostEffects);
        assert_eq!(log.position(), Position::PostEffects);
        assert_eq!(log.lost_frames(), 0);
    }
}
