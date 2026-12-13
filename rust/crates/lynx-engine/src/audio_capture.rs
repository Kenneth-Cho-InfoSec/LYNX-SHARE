//! Port of `src/core/AudioCapture.h`.
//!
//! Audio tap for the audio editor's recording: the audio thread pushes the frames of one chosen source into a
//! lock-free single-producer/single-consumer ring; the UI pulls them on a timer.
//!
//! The ring's samples are `AtomicU32` (float bits) so the port needs no `unsafe`: same lock-free SPSC behaviour.

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};

pub const OFF: i32 = -1;
pub const INPUT: i32 = -2; // the sound card input; 0 = Master, n = mixer insert n
pub const CAPACITY: usize = 1 << 18; // ~5.5 s at 48 kHz
const MASK: u64 = (CAPACITY as u64) - 1;

pub struct AudioCapture {
    left: Vec<AtomicU32>,
    right: Vec<AtomicU32>,
    source: AtomicI32,
    write_index: AtomicU64,
    read_index: AtomicU64,
    dropped: AtomicI32,
}

impl Default for AudioCapture {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioCapture {
    pub fn new() -> Self {
        let cells = || (0..CAPACITY).map(|_| AtomicU32::new(0)).collect::<Vec<_>>();
        Self {
            left: cells(),
            right: cells(),
            source: AtomicI32::new(OFF),
            write_index: AtomicU64::new(0),
            read_index: AtomicU64::new(0),
            dropped: AtomicI32::new(0),
        }
    }

    /// UI: what to capture (`off` stops). Choosing a source drops whatever was left in the ring.
    pub fn set_source(&self, new_source: i32) {
        self.source.store(OFF, Ordering::Release);
        self.read_index
            .store(self.write_index.load(Ordering::Acquire), Ordering::Release);
        self.dropped.store(0, Ordering::Relaxed);
        self.source.store(new_source, Ordering::Release);
    }
    pub fn get_source(&self) -> i32 {
        self.source.load(Ordering::Relaxed)
    }

    /// Audio thread. `r` may equal `l` (mono).
    pub fn push(&self, from: i32, l: &[f32], r: Option<&[f32]>, n: i32) {
        if self.source.load(Ordering::Relaxed) != from || n <= 0 || l.len() < n as usize {
            return;
        }
        let r = r.filter(|r| r.len() >= n as usize).unwrap_or(l);
        let w = self.write_index.load(Ordering::Relaxed);
        let rd = self.read_index.load(Ordering::Acquire);
        let space = CAPACITY as i64 - w.wrapping_sub(rd) as i64;
        let count = (n as i64).min(space) as i32;
        for i in 0..count as u64 {
            let idx = ((w + i) & MASK) as usize;
            self.left[idx].store(l[i as usize].to_bits(), Ordering::Relaxed);
            self.right[idx].store(r[i as usize].to_bits(), Ordering::Relaxed);
        }
        self.write_index
            .store(w.wrapping_add(count as u64), Ordering::Release);
        if count < n {
            self.dropped.fetch_add(n - count, Ordering::Relaxed);
        }
    }

    /// Audio thread: a silent block (the source was inactive), so the recording keeps its timing.
    pub fn push_silence(&self, from: i32, n: i32) {
        const ZEROS: [f32; 256] = [0.0; 256];
        let mut done = 0;
        while done < n {
            let len = (n - done).min(ZEROS.len() as i32) as usize;
            self.push(from, &ZEROS[..len], Some(&ZEROS[..len]), len as i32);
            done += len as i32;
        }
    }

    /// UI: appends what arrived since the last call. Returns the number of frames appended.
    pub fn pull(&self, l: &mut Vec<f32>, r: &mut Vec<f32>) -> i32 {
        let w = self.write_index.load(Ordering::Acquire);
        let rd = self.read_index.load(Ordering::Relaxed);
        let n = w.wrapping_sub(rd) as i32;
        for i in 0..n as u64 {
            let idx = ((rd + i) & MASK) as usize;
            l.push(f32::from_bits(self.left[idx].load(Ordering::Relaxed)));
            r.push(f32::from_bits(self.right[idx].load(Ordering::Relaxed)));
        }
        self.read_index.store(w, Ordering::Release);
        n
    }

    /// Frames lost because the UI did not pull in time (since the source was chosen).
    pub fn dropped_frames(&self) -> i32 {
        self.dropped.load(Ordering::Relaxed)
    }
}
