//! FL drives a hosted FL Studio Mobile rack in chunks of one song tick (1/96 beat) cut on the song's grid, each
//! with its tick's exact position (REA_rodada182c.md "F5 effects, round 189h"). FLM's modules read their LFOs and
//! song phases once per call, so the Pocket engines cut their host blocks on the same grid. A chunk that a host
//! block boundary cuts goes on with what it started with ("continuing"); a chunk that starts on the grid gets its
//! tick's exact position.
//!
//! Port of `core/PocketGrid.h`. The C++ `Block::forEach(F&&)` callback becomes `Block::chunks()` returning the same
//! sequence of (offset, frames, beats, continuing) tuples; callers iterate that. `fmod` keeps the C++ sign rules
//! via Rust's `%` on floats (both truncate toward zero)."""

#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub offset: i32, // done
    pub frames: i32, // m
    pub beats: f64,
    pub continuing: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub start: f64,
    pub tick_len: f64,
    pub first_beats: f64,
    pub on_grid: bool,
    pub contiguous: bool,
    pub playing: bool,
    pub n: i32,
}

impl Default for Block {
    fn default() -> Self {
        Self {
            start: 0.0,
            tick_len: 0.0,
            first_beats: -1.0,
            on_grid: true,
            contiguous: false,
            playing: false,
            n: 0,
        }
    }
}

impl Block {
    /// The chunk list `forEach` visits, in order (pass = false in the C++ replays the same list).
    pub fn chunks(&self) -> Vec<Chunk> {
        let mut out = Vec::new();
        if self.tick_len < 1.0 {
            out.push(Chunk {
                offset: 0,
                frames: self.n,
                beats: if self.playing { self.first_beats } else { -1.0 },
                continuing: false,
            });
            return out;
        }
        let mut beats = self.first_beats;
        let mut continuing = !self.on_grid && self.contiguous;
        let mut done = 0i32;
        while done < self.n {
            let mut k = ((self.start + done as f64) / self.tick_len).floor() as i64;
            let mut next = (k as f64 * self.tick_len + 0.5 - self.start).floor() as i32;
            while next <= done {
                k += 1;
                next = (k as f64 * self.tick_len + 0.5 - self.start).floor() as i32;
            }
            let m = (if next < self.n { next } else { self.n }) - done;
            out.push(Chunk {
                offset: done,
                frames: m,
                beats,
                continuing,
            });
            done += m;
            continuing = false;
            if self.playing {
                beats = k as f64 / 96.0;
            }
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TickGrid {
    pub free_samples: f64,
    pub expected: f64,
    pub was_playing: bool,
    pub started: bool,
}

impl TickGrid {
    pub fn reset(&mut self) {
        self.free_samples = 0.0;
        self.was_playing = false;
        self.started = false;
    }

    /// One block: `song_beats` < 0 = stopped (the grid then runs on its own).
    pub fn begin(&mut self, song_beats: f64, bpm: f64, fs: f64, n: i32) -> Block {
        let mut b = Block {
            n,
            ..Block::default()
        };
        b.playing = song_beats >= 0.0;
        b.tick_len = if bpm >= 1.0 { fs * 60.0 / (bpm * 96.0) } else { 0.0 };
        if b.tick_len < 1.0 {
            b.first_beats = song_beats;
            self.started = true;
            return b;
        }
        let mut start = if b.playing {
            song_beats * 96.0 * b.tick_len
        } else {
            self.free_samples
        }; // the block's first sample on the grid
        if (start - start.round()).abs() < 1e-6 {
            start = start.round(); // a whole sample (the grid's half-sample ties must not flip on a rounding error)
        }
        b.start = start;
        let k_here = (start / b.tick_len + 0.5).floor() as i64;
        b.on_grid = (k_here as f64 * b.tick_len + 0.5 - start).floor() == 0.0;
        b.contiguous = if b.playing {
            self.was_playing && (start - self.expected).abs() < 0.25
        } else {
            !self.was_playing && self.started
        };
        b.first_beats = if !b.playing {
            -1.0
        } else if b.on_grid {
            k_here as f64 / 96.0
        } else {
            song_beats
        };
        self.free_samples = if b.playing {
            0.0
        } else {
            (self.free_samples + n as f64) % b.tick_len
        };
        self.expected = start + n as f64;
        self.was_playing = b.playing;
        self.started = true;
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 48000/120bpm: one tick (1/96 beat) = 48000*60/(120*96) = 250 samples exactly.
    const FS: f64 = 48000.0;
    const BPM: f64 = 120.0;

    #[test]
    fn stopped_grid_runs_on_its_own_clock() {
        let mut g = TickGrid::default();
        let b = g.begin(-1.0, BPM, FS, 300);
        assert!(!b.playing);
        assert_eq!(b.tick_len, 250.0);
        assert_eq!(b.first_beats, -1.0);
        // chunks cut at 0,250 (the last partial to the block end); none is "continuing" on the first block
        let chunks = b.chunks();
        assert_eq!(
            chunks.iter().map(|c| (c.offset, c.frames)).collect::<Vec<_>>(),
            vec![(0, 250), (250, 50)]
        );
        assert!(chunks.iter().all(|c| !c.continuing && c.beats == -1.0));
        // the next stopped block continues the free-running grid at 300 mod 250 = 50
        let b = g.begin(-1.0, BPM, FS, 250);
        assert!(b.contiguous); // stopped again and started before
        assert_eq!(b.start, 50.0);
        let chunks = b.chunks();
        assert_eq!(
            chunks.iter().map(|c| (c.offset, c.frames)).collect::<Vec<_>>(),
            vec![(0, 200), (200, 50)]
        );
        assert!(chunks[0].continuing); // the chunk the boundary cut goes on as it started
        assert!(!chunks[1].continuing);
    }

    #[test]
    fn playing_on_the_grid_gives_each_tick_its_exact_position() {
        let mut g = TickGrid::default();
        // beat 1.0 exactly on tick 96
        let b = g.begin(1.0, BPM, FS, 500);
        assert!(b.playing && b.on_grid);
        assert_eq!(b.first_beats, 1.0);
        let chunks = b.chunks();
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[1].beats, 97.0 / 96.0);
        assert!(chunks.iter().all(|c| !c.continuing));

        // the very next block at its expected sample: contiguous, still on the grid
        // (one beat = 24000 samples at 48 kHz / 120 bpm, so 500 samples = 500/24000 beats)
        let b = g.begin(1.0 + 500.0 / 24000.0, BPM, FS, 250);
        assert!(b.contiguous && b.on_grid);
        assert_eq!(b.chunks().len(), 1);
        assert_eq!(b.chunks()[0].frames, 250);
    }

    #[test]
    fn playing_off_the_grid_keeps_the_blocks_position_for_the_first_chunk() {
        let mut g = TickGrid::default();
        // 0.4 of a tick into the block: first chunk runs to the next tick boundary with the block's beats
        let beats = 0.4 / 96.0;
        let b = g.begin(beats, BPM, FS, 200);
        assert!(b.playing && !b.on_grid);
        assert_eq!(b.first_beats, beats);
        let chunks = b.chunks();
        assert_eq!(chunks[0].frames, 150); // 250 - 100 into the tick
        assert_eq!(chunks[0].beats, beats);
        assert_eq!(chunks[1].beats, 1.0 / 96.0);
        assert!(!chunks[0].continuing); // not contiguous: a fresh (non-continuing) start
    }

    #[test]
    fn no_tick_rate_means_one_chunk_and_reset_clears_the_grid() {
        let mut g = TickGrid::default();
        let b = g.begin(2.0, 0.0, FS, 64);
        assert_eq!(b.tick_len, 0.0);
        assert_eq!(b.first_beats, 2.0);
        let chunks = b.chunks();
        assert_eq!(chunks.len(), 1);
        assert_eq!((chunks[0].offset, chunks[0].frames, chunks[0].beats), (0, 64, 2.0));

        let mut g = TickGrid::default();
        let _ = g.begin(-1.0, BPM, FS, 300);
        g.reset();
        assert_eq!((g.free_samples, g.was_playing, g.started), (0.0, false, false));
        let b = g.begin(-1.0, BPM, FS, 10);
        assert_eq!(b.start, 0.0);
        assert!(!b.contiguous);
    }
}
