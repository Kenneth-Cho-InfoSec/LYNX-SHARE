//! Port of `core/RollingAudioLog.{h,cpp}`: the Audio logger's memory (the last
//! 1, 2, 5 or 10 minutes of the Master), a ring the audio thread fills without
//! locks and the control side resizes or dumps.
//!
//! The C++ keeps the ring in a raw buffer owned by the writer while `writable`
//! and by the control side otherwise, with a seq_cst handshake. Rust cannot
//! share one mutable buffer between two threads without either a lock on the
//! audio thread or an `UnsafeCell` guarded by that same handshake, so the
//! handshake is reproduced here and the exclusive accesses are documented.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;

pub const DEFAULT_SECONDS: i32 = 60;
/// A block counts as silent while every sample stays within this level.
pub const SILENCE_LEVEL: f32 = 1.0e-6;
/// After this long of silence nothing more is stored, so a pause does not push
/// the music out of the buffer.
pub const SILENCE_HOLD_SECONDS: i32 = 8;
/// While a dump or a new length has the ring, the audio waits in a small second
/// buffer; it joins at the next block.
pub const SPILL_SECONDS: f64 = 1.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Position {
    /// The Master's input, before its effects.
    PreEffects = 0,
    /// After the effects and the track EQ, before the fader.
    PostEffects = 1,
}

impl Default for Position {
    fn default() -> Self {
        Position::PostEffects
    }
}

impl Position {
    fn from_u8(v: u8) -> Self {
        if v == Position::PreEffects as u8 {
            Position::PreEffects
        } else {
            Position::PostEffects
        }
    }
}

#[derive(Default, Clone)]
pub struct Dump {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub rate: f64,
}

/// Fields only the writer touches while `writable`, or the control side while
/// the writer is stopped (see the handshake in the file comment).
struct Ring {
    samples: Option<Box<[f32]>>, // interleaved left / right
    head: usize,                // the frame written next
    silent_frames: i64,
    silence_limit: i64,
    spill: Option<Box<[f32]>>, // left, then right
    spill_capacity: usize,
    spill_used: usize,
}

struct Control {
    enabled: bool,
    seconds: i32,
    rate: f64,
}

pub struct RollingAudioLog {
    active: AtomicBool,   // a ring exists; false: the writer touches nothing
    writable: AtomicBool, // false: the control side has the ring, the writer fills the spill
    lost: AtomicUsize,
    writing: AtomicBool,
    position: AtomicU8,
    capacity: AtomicUsize, // frames; written by the control side while stopped
    // Exclusive by the handshake: the writer while `writable`, the control side
    // after `stop_writer` / `stop_completely` returned.
    ring: UnsafeCell<Ring>,
    control: Mutex<Control>,
}

// The handshake gives exactly one side access to `ring` at a time.
unsafe impl Send for RollingAudioLog {}
unsafe impl Sync for RollingAudioLog {}

fn zeroed(len: usize) -> Option<Box<[f32]>> {
    if len == 0 {
        return None;
    }
    let mut v = Vec::new();
    if v.try_reserve_exact(len).is_err() {
        return None;
    }
    v.resize(len, 0.0);
    Some(v.into_boxed_slice())
}

fn store_parts(
    samples: &mut Option<Box<[f32]>>,
    head: &mut usize,
    silent_frames: &mut i64,
    silence_limit: i64,
    capacity: usize,
    l: &[f32],
    r: &[f32],
    n: usize,
) {
    let mut silent = true;
    for i in 0..n {
        if !(l[i].abs() <= SILENCE_LEVEL && r[i].abs() <= SILENCE_LEVEL) {
            silent = false;
            break;
        }
    }

    if silent {
        *silent_frames += n as i64;
    } else {
        *silent_frames = 0;
    }
    if *silent_frames > silence_limit {
        return;
    }

    // a block longer than the whole buffer: only its end can stay
    let count = n.min(capacity);
    let skip = n - count;
    let Some(out) = samples.as_mut() else {
        return;
    };
    let mut at = *head;
    for i in 0..count {
        out[at * 2] = l[skip + i];
        out[at * 2 + 1] = r[skip + i];
        at += 1;
        if at == capacity {
            at = 0;
        }
    }
    *head = at;
}

impl Default for RollingAudioLog {
    fn default() -> Self {
        Self::new()
    }
}

impl RollingAudioLog {
    pub fn new() -> Self {
        RollingAudioLog {
            active: AtomicBool::new(false),
            writable: AtomicBool::new(false),
            lost: AtomicUsize::new(0),
            writing: AtomicBool::new(false),
            position: AtomicU8::new(Position::PostEffects as u8),
            capacity: AtomicUsize::new(0),
            ring: UnsafeCell::new(Ring {
                samples: None,
                head: 0,
                silent_frames: 0,
                silence_limit: 0,
                spill: None,
                spill_capacity: 0,
                spill_used: 0,
            }),
            control: Mutex::new(Control {
                enabled: false,
                seconds: DEFAULT_SECONDS,
                rate: 0.0,
            }),
        }
    }

    fn stop_writer(&self) {
        // pairs with push_block: either it sees writable == false, or this sees
        // writing == true and waits for that one block.
        self.writable.store(false, Ordering::SeqCst);
        while self.writing.load(Ordering::SeqCst) {
            thread::yield_now();
        }
    }

    fn start_writer(&self) {
        self.writable.store(true, Ordering::SeqCst);
    }

    fn stop_completely(&self) {
        self.active.store(false, Ordering::SeqCst);
        self.writable.store(false, Ordering::SeqCst);
        while self.writing.load(Ordering::SeqCst) {
            thread::yield_now();
        }
    }

    // --- control side ---

    pub fn set_enabled(&self, on: bool) {
        let mut c = self.control.lock().unwrap();
        if on == c.enabled {
            return;
        }
        c.enabled = on;
        let frames = if on && c.rate > 0.0 {
            (c.seconds as f64 * c.rate) as usize
        } else {
            0
        };
        self.reallocate(&mut c, frames, false);
    }

    pub fn set_length_seconds(&self, seconds: i32) {
        let mut c = self.control.lock().unwrap();
        let seconds = seconds.max(1);
        if seconds == c.seconds {
            return;
        }
        c.seconds = seconds;
        if c.enabled && c.rate > 0.0 {
            let frames = (c.seconds as f64 * c.rate) as usize;
            self.reallocate(&mut c, frames, true);
        }
    }

    pub fn set_sample_rate(&self, rate: f64) {
        let mut c = self.control.lock().unwrap();
        if rate <= 0.0 || rate == c.rate {
            return;
        }
        c.rate = rate;
        if c.enabled {
            let frames = (c.seconds as f64 * c.rate) as usize;
            self.reallocate(&mut c, frames, false);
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
        Position::from_u8(self.position.load(Ordering::Relaxed))
    }

    pub fn sample_rate(&self) -> f64 {
        self.control.lock().unwrap().rate
    }

    pub fn frames_capacity(&self) -> usize {
        let _c = self.control.lock().unwrap();
        self.capacity.load(Ordering::Relaxed)
    }

    pub fn bytes_in_use(&self) -> usize {
        self.frames_capacity() * 2 * std::mem::size_of::<f32>()
    }

    /// Frames that did not fit the second buffer during a pause.
    pub fn lost_frames(&self) -> usize {
        self.lost.load(Ordering::Relaxed)
    }

    /// The contents, oldest first, without the exact zeros at both ends. The log
    /// is not cleared and keeps logging. False when there is nothing above the
    /// silence level.
    pub fn dump(&self) -> Option<Dump> {
        let c = self.control.lock().unwrap();
        let capacity = self.capacity.load(Ordering::Relaxed);
        {
            let ring = unsafe { &*self.ring.get() };
            if ring.samples.is_none() {
                return None;
            }
        }

        // made before the writer stops; the pause is only the two copies
        self.stop_writer();
        let ring = unsafe { &*self.ring.get() };
        let head = ring.head;
        let samples = ring.samples.as_ref().unwrap();
        let mut copy = vec![0.0f32; capacity * 2];
        copy[..(capacity - head) * 2].copy_from_slice(&samples[head * 2..]);
        copy[(capacity - head) * 2..].copy_from_slice(&samples[..head * 2]);
        self.start_writer();

        let is_zero = |frame: usize| copy[frame * 2] == 0.0 && copy[frame * 2 + 1] == 0.0;
        let mut first = 0usize;
        let mut last = capacity; // [first, last)
        while first + 1 < last && is_zero(first) {
            first += 1;
        }
        while last - 1 > first && is_zero(last - 1) {
            last -= 1;
        }

        let mut audible = false;
        for frame in first..last {
            if copy[frame * 2].abs() > SILENCE_LEVEL || copy[frame * 2 + 1].abs() > SILENCE_LEVEL {
                audible = true;
                break;
            }
        }
        if !audible {
            return None;
        }

        let mut out = Dump {
            left: Vec::with_capacity(last - first),
            right: Vec::with_capacity(last - first),
            rate: c.rate,
        };
        for frame in first..last {
            out.left.push(copy[frame * 2]);
            out.right.push(copy[frame * 2 + 1]);
        }
        Some(out)
    }

    fn reallocate(&self, c: &mut Control, frames: usize, keep: bool) {
        let mut fresh = zeroed(frames.saturating_mul(2));

        if keep {
            if fresh.is_none() {
                // no memory for the new length: the log stays as it is
                return;
            }

            self.stop_writer();
            let ring = unsafe { &mut *self.ring.get() };
            let old = ring.samples.take();
            let old_capacity = self.capacity.load(Ordering::Relaxed);
            let old_head = ring.head;
            ring.samples = fresh;
            self.capacity.store(frames, Ordering::Relaxed);

            // the newest frames, in time order; an unfilled start stays zeros
            // and a dump trims it
            let kept = old_capacity.min(frames);
            if let (Some(old), Some(new)) = (old.as_ref(), ring.samples.as_mut()) {
                for i in 0..kept {
                    let from = (old_head + old_capacity - kept + i) % old_capacity;
                    new[i * 2] = old[from * 2];
                    new[i * 2 + 1] = old[from * 2 + 1];
                }
            }
            ring.head = if frames > 0 { kept % frames } else { 0 };
            self.start_writer();
            return;
        }

        let fresh_spill_capacity = if fresh.is_some() {
            (c.rate * SPILL_SECONDS).ceil() as usize
        } else {
            0
        };
        let fresh_spill = zeroed(fresh_spill_capacity.saturating_mul(2));
        if fresh_spill.is_none() {
            fresh = None;
        }

        self.stop_completely();
        let ring = unsafe { &mut *self.ring.get() };
        let _old_samples = std::mem::replace(&mut ring.samples, fresh);
        let _old_spill = std::mem::replace(&mut ring.spill, fresh_spill);
        let capacity = if ring.samples.is_some() { frames } else { 0 };
        self.capacity.store(capacity, Ordering::Relaxed);
        ring.spill_capacity = if ring.samples.is_some() {
            fresh_spill_capacity
        } else {
            0
        };
        ring.spill_used = 0;
        ring.head = 0;
        ring.silent_frames = 0;
        ring.silence_limit = (c.rate * SILENCE_HOLD_SECONDS as f64) as i64;
        self.lost.store(0, Ordering::Relaxed);
        if ring.samples.is_some() {
            self.writable.store(true, Ordering::SeqCst);
            self.active.store(true, Ordering::SeqCst);
        }
    }

    // --- audio thread ---

    /// `r` may be `None` (mono). `at` says where in the Master's chain the
    /// caller stands.
    pub fn push(&self, at: Position, l: &[f32], r: Option<&[f32]>) {
        if !self.active.load(Ordering::Relaxed) || self.position() != at {
            return;
        }
        let r = r.unwrap_or(l);
        let n = l.len().min(r.len());
        self.push_block(l, r, n);
    }

    fn push_block(&self, l: &[f32], r: &[f32], n: usize) {
        self.writing.store(true, Ordering::SeqCst);
        if self.active.load(Ordering::SeqCst) && n > 0 {
            let capacity = self.capacity.load(Ordering::Relaxed);
            if self.writable.load(Ordering::SeqCst) {
                let ring = unsafe { &mut *self.ring.get() };
                let Ring {
                    samples,
                    head,
                    silent_frames,
                    silence_limit,
                    spill,
                    spill_capacity,
                    spill_used,
                } = ring;

                if *spill_used > 0 {
                    // what came during a pause goes first
                    if let Some(sp) = spill.as_ref() {
                        let (left, right) = sp.split_at(*spill_capacity);
                        let used = *spill_used;
                        store_parts(
                            samples,
                            head,
                            silent_frames,
                            *silence_limit,
                            capacity,
                            &left[..used],
                            &right[..used],
                            used,
                        );
                    }
                    *spill_used = 0;
                }
                store_parts(
                    samples,
                    head,
                    silent_frames,
                    *silence_limit,
                    capacity,
                    l,
                    r,
                    n,
                );
            } else {
                // the control side has the ring for a moment: keep the audio
                // aside rather than lose it or wait
                let ring = unsafe { &mut *self.ring.get() };
                let cap = ring.spill_capacity;
                let used = ring.spill_used;
                let count = n.min(cap.saturating_sub(used));
                if let Some(sp) = ring.spill.as_mut() {
                    sp[used..used + count].copy_from_slice(&l[..count]);
                    sp[cap + used..cap + used + count].copy_from_slice(&r[..count]);
                }
                ring.spill_used = used + count;
                if count < n {
                    self.lost.fetch_add(n - count, Ordering::Relaxed);
                }
            }
        }
        self.writing.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    fn rolling_ramp(n: usize, start: f32) -> Vec<f32> {
        (0..n).map(|i| start + i as f32 * 0.001).collect()
    }

    #[test]
    fn memory_per_length() {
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
    fn off_writes_nothing_and_enable_waits_for_the_rate() {
        let log = RollingAudioLog::new();
        log.set_enabled(true); // on, but no device yet
        assert_eq!(log.bytes_in_use(), 0);
        let block = rolling_ramp(64, 0.1);
        log.push(Position::PostEffects, &block, Some(&block)); // must not crash
        assert!(log.dump().is_none());
        log.set_sample_rate(1000.0);
        assert_eq!(log.frames_capacity(), 60000);
        log.set_enabled(false);
        log.push(Position::PostEffects, &block, Some(&block));
        assert!(log.dump().is_none());
    }

    #[test]
    fn position_takes_only_its_own_tap() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(1000.0);
        log.set_enabled(true);
        assert_eq!(log.position(), Position::PostEffects); // FL's default
        let pre = vec![0.25f32; 10];
        let post = vec![0.5f32; 10];
        log.push(Position::PreEffects, &pre, Some(&pre));
        log.push(Position::PostEffects, &post, Some(&post));
        let d = log.dump().unwrap();
        assert_eq!(d.left.len(), 10);
        assert_eq!(d.left[0], 0.5);
        log.set_position(Position::PreEffects);
        log.push(Position::PostEffects, &post, Some(&post));
        log.push(Position::PreEffects, &pre, Some(&pre));
        let d = log.dump().unwrap();
        assert_eq!(d.left.len(), 20);
        assert_eq!(d.left[19], 0.25);
        assert_eq!(d.left[9], 0.5);
    }

    #[test]
    fn wraps_keeping_the_newest_in_order() {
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
            log.push(Position::PostEffects, &l, Some(&r));
        }
        let d = log.dump().unwrap();
        assert_eq!(d.left.len(), 100);
        assert_eq!(d.rate, 100.0);
        assert_eq!(d.left[0], 181.0);
        assert_eq!(*d.left.last().unwrap(), 280.0);
        assert_eq!(*d.right.last().unwrap(), -280.0);
        // the log isn't cleared by a dump and keeps logging
        log.push(Position::PostEffects, &[500.0], None);
        let d = log.dump().unwrap();
        assert_eq!(d.left[0], 182.0);
        assert_eq!(*d.left.last().unwrap(), 500.0);
        // a block longer than the buffer keeps its end
        let huge = rolling_ramp(250, 1.0);
        log.push(Position::PostEffects, &huge, Some(&huge));
        let d = log.dump().unwrap();
        assert_eq!(d.left.len(), 100);
        assert_eq!(*d.left.last().unwrap(), *huge.last().unwrap());
        assert_eq!(d.left[0], huge[150]);
    }

    #[test]
    fn silence_stops_storing_after_8_seconds() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(100.0);
        log.set_enabled(true); // 6000 frames, 800 of silence stay
        let tone = vec![0.5f32; 100];
        let zero = vec![0.0f32; 100];
        let faint = vec![0.9e-6f32; 100];
        log.push(Position::PostEffects, &tone, Some(&tone));
        for s in 0..40 {
            // 40 s of silence: 8 s stored
            let block = if s % 2 == 0 { &zero } else { &faint };
            log.push(Position::PostEffects, block, Some(&zero));
        }
        log.push(Position::PostEffects, &tone, Some(&tone));
        let d = log.dump().unwrap();
        assert_eq!(d.left.len(), 100 + 800 + 100);
        assert_eq!(d.left[99], 0.5);
        assert_eq!(d.left[100], 0.0);
        assert_eq!(d.left[900], 0.5);

        // only silence: nothing above the level, "the audio logger is empty"
        let quiet = RollingAudioLog::new();
        quiet.set_sample_rate(100.0);
        quiet.set_enabled(true);
        quiet.push(Position::PostEffects, &faint, Some(&faint));
        assert!(quiet.dump().is_none());
        assert!(quiet.is_enabled()); // and keeps working after that
        quiet.push(Position::PostEffects, &tone, Some(&tone));
        assert!(quiet.dump().is_some());
    }

    #[test]
    fn resize_keeps_the_newest_audio() {
        let log = RollingAudioLog::new();
        log.set_sample_rate(100.0);
        log.set_enabled(true);
        log.set_length_seconds(2);
        let a = rolling_ramp(150, 1.0);
        log.push(Position::PostEffects, &a, Some(&a));
        log.set_length_seconds(1); // shorter: the last 100 frames
        let d = log.dump().unwrap();
        assert_eq!(d.left.len(), 100);
        assert_eq!(d.left[0], a[50]);
        assert_eq!(*d.left.last().unwrap(), a[149]);
        log.set_length_seconds(3); // longer: the same audio, with room after it
        let d = log.dump().unwrap();
        assert_eq!(d.left.len(), 100);
        assert_eq!(d.left[0], a[50]);
        assert_eq!(*d.left.last().unwrap(), a[149]);
        log.push(Position::PostEffects, &a[..10], Some(&a[..10]));
        let d = log.dump().unwrap();
        assert_eq!(d.left.len(), 110);
        assert_eq!(d.left[100], a[0]);
        // another rate starts empty
        log.set_sample_rate(200.0);
        assert!(log.dump().is_none());
    }

    // Every frame carries its number, so a lost, repeated or torn frame shows
    // in a dump.
    #[test]
    fn no_audio_is_lost_while_dumps_and_new_lengths_have_the_ring() {
        let log = Arc::new(RollingAudioLog::new());
        log.set_sample_rate(48000.0);
        log.set_enabled(true);
        let stop = Arc::new(AtomicBool::new(false));
        let blocks = Arc::new(AtomicUsize::new(0));

        let audio = {
            let log = Arc::clone(&log);
            let stop = Arc::clone(&stop);
            let blocks = Arc::clone(&blocks);
            thread::spawn(move || {
                let mut next = 1.0f32;
                let mut l = vec![0.0f32; 64];
                let mut r = vec![0.0f32; 64];
                while !stop.load(Ordering::Relaxed) {
                    for i in 0..64 {
                        l[i] = next;
                        r[i] = -next;
                        next += 1.0;
                    }
                    log.push(Position::PostEffects, &l, Some(&r));
                    blocks.fetch_add(1, Ordering::Relaxed);
                    thread::sleep(Duration::from_micros(20));
                }
            })
        };

        let mut intact = true;
        for i in 0..60 {
            let before = blocks.load(Ordering::Relaxed);
            while blocks.load(Ordering::Relaxed) < before + 2 {
                thread::yield_now();
            }
            log.set_length_seconds(i % 3 + 1);
            if let Some(d) = log.dump() {
                for f in 0..d.left.len() {
                    intact = intact
                        && d.right[f] == -d.left[f]
                        && (f == 0 || d.left[f] == d.left[f - 1] + 1.0);
                }
            }
        }
        stop.store(true, Ordering::Relaxed);
        audio.join().unwrap();
        // (a thread stalled for over a second is the one case that may leave a gap)
        assert!(log.lost_frames() > 0 || intact);
        assert!(log.is_enabled());
    }

    #[test]
    fn audio_comes_back_after_switching_off_and_on() {
        let log = Arc::new(RollingAudioLog::new());
        log.set_sample_rate(1000.0);
        log.set_enabled(true);
        let stop = Arc::new(AtomicBool::new(false));
        let blocks = Arc::new(AtomicUsize::new(0));

        let audio = {
            let log = Arc::clone(&log);
            let stop = Arc::clone(&stop);
            let blocks = Arc::clone(&blocks);
            thread::spawn(move || {
                let block = rolling_ramp(64, 0.1);
                while !stop.load(Ordering::Relaxed) {
                    log.push(Position::PostEffects, &block, Some(&block));
                    blocks.fetch_add(1, Ordering::Relaxed);
                }
            })
        };

        for _ in 0..100 {
            log.set_enabled(false);
            log.set_enabled(true);
            let before = blocks.load(Ordering::Relaxed);
            while blocks.load(Ordering::Relaxed) < before + 3 {
                // the third block has certainly met the new ring
                thread::yield_now();
            }
            assert!(log.dump().is_some());
        }
        stop.store(true, Ordering::Relaxed);
        audio.join().unwrap();
    }
}
