//! Port of `src/core/FixedBlock.h`.
//!
//! FL's wrapper option "Use fixed size buffers": the plugin is always called with the same
//! block length, whatever the host's chunk sizes are. Input is collected until a whole block is
//! there; the processed block is played back while the next one fills, so the output is the
//! input delayed by exactly `block` samples - reported to PDC as extra latency. No allocation
//! in `run`.

/// The block FL's wrapper uses: "Use fixed size buffers" alone = 2 ms of audio rounded up to a
/// multiple of 4 samples (88 at 44.1 kHz, 96 at 48 kHz); with "Process maximum size buffers"
/// the host's maximum block - more latency.
pub fn fl_fixed_block_size(sample_rate: f64, device_block: i32, maximum_size: bool) -> i32 {
    if maximum_size {
        return device_block.max(16);
    }
    let two_ms = (sample_rate * 2.0 / 1000.0 + 0.5) as i32;
    16.max((two_ms + 3) & !3)
}

/// Collects input into fixed blocks and plays the processed ones back `block` samples late.
pub struct FixedBlock {
    block: usize,
    num_channels: usize,
    pos: usize,
    input: Vec<f32>,
    output: Vec<f32>,
}

impl FixedBlock {
    pub fn new(block_size: i32, channels: i32) -> Self {
        let block = block_size.max(1) as usize;
        let num_channels = channels.max(1) as usize;
        Self { block, num_channels, pos: 0, input: vec![0.0; block * num_channels], output: vec![0.0; block * num_channels] }
    }

    pub fn block_size(&self) -> usize {
        self.block
    }

    pub fn latency(&self) -> usize {
        self.block
    }

    /// where the next input sample goes inside the block being collected (MIDI offsets of
    /// events arriving now)
    pub fn position(&self) -> usize {
        self.pos
    }

    /// `io[c]` (c < channels given at construction, `n` samples each) is replaced with the
    /// delayed output. `has_input` false: blocks start silent (instruments).
    ///
    /// `process` gets the interleaved-by-channel block (`channels` slices of `block` samples)
    /// and where that block's input ended in this call (`done` samples into `io`): the block
    /// began at `done - block`, negative when it began in an earlier call.
    pub fn run<F>(&mut self, io: &mut [&mut [f32]], n: usize, has_input: bool, mut process: F)
    where
        F: FnMut(&mut [&mut [f32]], usize),
    {
        let block = self.block;
        let chans = self.num_channels;
        let mut done = 0;
        while done < n {
            let count = (n - done).min(block - self.pos);

            for c in 0..chans {
                let base = c * block + self.pos;
                let x = &mut io[c][done..done + count];
                for i in 0..count {
                    let v = x[i];
                    x[i] = self.output[base + i];
                    self.input[base + i] = if has_input { v } else { 0.0 };
                }
            }

            self.pos += count;
            done += count;

            if self.pos == block {
                let mut pointers: Vec<&mut [f32]> =
                    self.input.chunks_mut(block).collect();
                process(&mut pointers, done);
                self.output.copy_from_slice(&self.input);
                self.pos = 0;
            }
        }
    }

    pub fn clear(&mut self) {
        self.input.fill(0.0);
        self.output.fill(0.0);
        self.pos = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fl_block_sizes() {
        assert_eq!(fl_fixed_block_size(44100.0, 512, false), 88);
        assert_eq!(fl_fixed_block_size(48000.0, 512, false), 96);
        assert_eq!(fl_fixed_block_size(22050.0, 512, false), 44);
        assert_eq!(fl_fixed_block_size(44100.0, 512, true), 512);
        assert_eq!(fl_fixed_block_size(44100.0, 8, true), 16);
    }

    #[test]
    fn output_is_the_input_delayed_by_one_block() {
        let block = 16usize;
        let mut fb = FixedBlock::new(block as i32, 2);
        let mut l: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let mut r: Vec<f32> = (0..100).map(|i| -(i as f32)).collect();
        let (el, er) = (l.clone(), r.clone());
        let mut io: [&mut [f32]; 2] = [&mut l, &mut r];
        fb.run(&mut io, 100, true, |chan, _done| {
            // identity plugin
            for c in chan.iter_mut() {
                for v in c.iter_mut() {
                    let _ = v;
                }
            }
        });
        for i in 0..100 - block {
            assert_eq!(l[i + block], el[i]);
            assert_eq!(r[i + block], er[i]);
        }
        assert!(l[..block].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn block_always_gets_the_fixed_length() {
        let block = 8;
        let mut fb = FixedBlock::new(block, 1);
        let mut x: Vec<f32> = vec![0.5; 37];
        let mut seen = Vec::new();
        let mut io: [&mut [f32]; 1] = [&mut x];
        fb.run(&mut io, 37, true, |chan, done| {
            seen.push((chan[0].len(), done));
            for v in chan[0].iter_mut() {
                *v *= 2.0;
            }
        });
        assert_eq!(seen, vec![(8, 8), (8, 16), (8, 24), (8, 32)]);
    }

    #[test]
    fn has_input_false_feeds_silence() {
        let mut fb = FixedBlock::new(4, 1);
        let mut x = vec![1.0f32; 8];
        let mut blocks = Vec::new();
        let mut io: [&mut [f32]; 1] = [&mut x];
        fb.run(&mut io, 8, false, |chan, _| blocks.push(chan[0].to_vec()));
        assert_eq!(blocks, vec![vec![0.0; 4], vec![0.0; 4]]);
        assert_eq!(x, vec![0.0; 8]);
    }

    #[test]
    fn clear_resets_the_delay() {
        let mut fb = FixedBlock::new(4, 1);
        let mut x = vec![1.0f32; 4];
        let mut io: [&mut [f32]; 1] = [&mut x];
        fb.run(&mut io, 4, true, |_, _| {});
        fb.clear();
        let mut y = vec![1.0f32; 4];
        let mut io: [&mut [f32]; 1] = [&mut y];
        fb.run(&mut io, 4, true, |_, _| {});
        assert_eq!(y, vec![0.0; 4]);
        assert_eq!(fb.position(), 0);
    }
}
