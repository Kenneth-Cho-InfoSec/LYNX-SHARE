//! The end of an offline render after the audio graph, for one file. Port of `src/engine/RenderStream.h`
//! (round 190gj), with the small helpers it uses from `src/core/Dither.h`, `src/core/SoftClip.h` and
//! `src/core/TailSilence.h`.
//!
//! Overs are clamped (unless kept), the peak is measured, the dither and the PDC trim are applied, the writer /
//! capture gets the samples, and the tail ends half a second under -90 dB once the music is over. One stream makes
//! one file; the single-pass stems run one per file on the blocks that file's own render would have had.

use std::collections::VecDeque;
use std::time::Instant;

/// What receives the rendered samples (JUCE's `AudioFormatWriter`).
pub trait Writer {
    fn write(&mut self, left: &[f32], right: &[f32]);
}

/// Dither for lower bit depths: ±1 LSB TPDF noise with 2nd-order noise shaping.
pub struct Dither {
    scale: f32,
    shaping: bool,
    bias: f32,
    error1: [f32; 2],
    error2: [f32; 2],
    state: u32,
}

impl Dither {
    pub fn new(bits: i32, noise_shaping: bool) -> Self {
        let scale = (1u32 << (bits - 1)) as f32;
        Self {
            scale,
            shaping: noise_shaping,
            bias: 0.5 / scale,
            error1: [0.0; 2],
            error2: [0.0; 2],
            state: 0x9E37_79B9,
        }
    }

    /// What the writer adds to each quantized value so the float -> int conversion keeps it.
    pub fn writer_bias(&self) -> f32 {
        self.bias
    }

    fn random(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (self.state >> 8) as f32 * (1.0 / 16777216.0)
    }

    pub fn process(&mut self, samples: &mut [f32], channel: usize) {
        let ch = channel & 1;
        let (mut e1, mut e2) = (self.error1[ch], self.error2[ch]);
        for s in samples.iter_mut() {
            let shaped = if self.shaping { *s - (2.0 * e1 - e2) } else { *s };
            let tpdf = (self.random() - self.random()) / self.scale;
            let mut q = ((shaped + tpdf) * self.scale).round() / self.scale;
            q = if q > 1.0 - 1.0 / self.scale {
                1.0 - 1.0 / self.scale
            } else if q < -1.0 {
                -1.0
            } else {
                q
            };
            e2 = e1;
            e1 = q - shaped;
            *s = q + self.bias;
        }
        self.error1[ch] = e1;
        self.error2[ch] = e2;
    }
}

/// Clamps overs to ±1; NaN becomes silence.
pub fn clip_overs(samples: &mut [f32]) {
    for s in samples.iter_mut() {
        let x = *s;
        if !(x.abs() <= 1.0) {
            *s = if x.is_nan() { 0.0 } else { 1.0f32.copysign(x) };
        }
    }
}

/// The previous soft clip, kept for reference and measurements only (port of `legacySoftClip` in
/// `src/core/SoftClip.h`): below the 0.9 knee samples pass bit-exact; above it they bend along a tanh toward ±1,
/// which is why it was replaced by [`clip_overs`]. NaN passes through (it is not above the knee).
pub fn legacy_soft_clip(samples: &mut [f32]) {
    const KNEE: f32 = 0.9;
    const HEADROOM: f32 = 1.0 - KNEE;
    for s in samples.iter_mut() {
        let x = *s;
        let a = x.abs();
        if a > KNEE {
            *s = (KNEE + HEADROOM * ((a - KNEE) / HEADROOM).tanh()).copysign(x);
        }
    }
}

/// A block is quiet when its peak stays under `silence`, or when every channel is flat within `silence` (a DC offset).
pub fn quiet_block(channels: &[&[f32]], n: usize, silence: f32) -> bool {
    if n == 0 || channels.is_empty() {
        return true;
    }
    let mut peak = 0.0f32;
    let mut flat = true;
    for x in channels {
        let x = &x[..n.min(x.len())];
        let mut lo = x[0];
        let mut hi = x[0];
        for &v in &x[1..] {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        peak = peak.max((-lo).max(hi));
        flat = flat && hi - lo < silence;
    }
    peak < silence || flat
}

pub struct Setup {
    /// The start's samples left out (the delay compensation's latency).
    pub trim: i64,
    /// Where the music ends (trim included): the tail starts there.
    pub music_samples: i64,
    /// The most the render lasts (trim, music and the longest tail).
    pub total_samples: i64,
    pub sample_rate: f64,
    /// The total is the length; the tail's silence does not end it.
    pub exact: bool,
    /// false: samples above 0 dBFS are clamped to ±1 first.
    pub keep_overs: bool,
    /// > 0: TPDF dither for this bit depth.
    pub dither_bits: i32,
    pub dither_shaping: bool,
    pub output: Option<Box<dyn Writer>>,
    /// The kept samples, as `output` gets them.
    pub capture: Option<Box<dyn FnMut(&[f32], &[f32])>>,
    /// While the length is still to be found, the last `hold_back` samples are kept back.
    pub hold_back: i64,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            trim: 0,
            music_samples: 0,
            total_samples: 0,
            sample_rate: 44100.0,
            exact: false,
            keep_overs: false,
            dither_bits: 0,
            dither_shaping: true,
            output: None,
            capture: None,
            hold_back: 0,
        }
    }
}

struct Held {
    done: i64,
    left: Vec<f32>,
    right: Vec<f32>,
}

pub struct RenderStream {
    setup: Setup,
    held: VecDeque<Held>,
    processed_end: i64,
    total_known: bool,
    dither: Option<Dither>,
    peak: f32,
    quiet_samples: i64,
    ended: bool,
    ended_in_tail: bool,
    write_ms: f64,
}

impl RenderStream {
    pub const SILENCE: f32 = 3.0e-5; // ~ -90 dB

    pub fn new(setup: Setup) -> Self {
        let dither = if setup.dither_bits > 0 { Some(Dither::new(setup.dither_bits, setup.dither_shaping)) } else { None };
        Self {
            setup,
            held: VecDeque::new(),
            processed_end: 0,
            total_known: false,
            dither,
            peak: 0.0,
            quiet_samples: 0,
            ended: false,
            ended_in_tail: false,
            write_ms: 0.0,
        }
    }

    /// The size of the block at render sample `done`, 0 once the stream is over.
    pub fn block_at(&self, done: i64, block_size: i32) -> i32 {
        if self.ended || done >= self.setup.total_samples {
            0
        } else {
            block_size.min((self.setup.total_samples - done) as i32)
        }
    }

    /// The render's block [done, done + n) in `view` (each channel changed in place).
    pub fn block(&mut self, view: &mut [&mut [f32]], done: i64, n: i32) {
        let n = (n as i64).min(self.setup.total_samples - done);
        if n <= 0 {
            return;
        }
        let n = n as usize;
        if !self.setup.keep_overs {
            for ch in view.iter_mut() {
                let len = n.min(ch.len());
                clip_overs(&mut ch[..len]);
            }
        }
        self.processed_end = done + n as i64;

        if self.setup.hold_back > 0 && !self.total_known {
            let mut held = Held { done, left: vec![0.0; n], right: vec![0.0; n] };
            for (ch, out) in [&mut held.left, &mut held.right].into_iter().enumerate() {
                let src = &view[ch.min(view.len() - 1)];
                out.copy_from_slice(&src[..n]);
            }
            self.held.push_back(held);
            loop {
                let ready = match self.held.front() {
                    Some(front) => front.done + front.left.len() as i64 <= self.processed_end - self.setup.hold_back,
                    None => false,
                };
                if !ready {
                    break;
                }
                let h = self.held.pop_front().unwrap();
                let len = h.left.len();
                let mut left = h.left;
                let mut right = h.right;
                self.finish(&mut [&mut left, &mut right], h.done, len);
            }
        } else {
            self.finish(view, done, n);
        }

        if done + n as i64 >= self.setup.total_samples {
            self.ended = true;
        }
    }

    /// The length is found (the end at render sample `total`, after the trim): the blocks kept back are finished
    /// up to there.
    pub fn set_total(&mut self, total: i64) {
        self.setup.total_samples = total;
        self.total_known = true;
        while let Some(h) = self.held.pop_front() {
            let m = (h.left.len() as i64).min(total - h.done);
            if m > 0 {
                let mut left = h.left;
                let mut right = h.right;
                self.finish(&mut [&mut left, &mut right], h.done, m as usize);
            }
        }
        if self.processed_end >= total {
            self.ended = true;
        }
    }

    /// The samples after the trim the stream took in (the file's length once it has ended).
    pub fn kept_frames(&self) -> i64 {
        (self.processed_end.min(self.setup.total_samples) - self.setup.trim).max(0)
    }

    pub fn has_ended(&self) -> bool {
        self.ended
    }
    /// (not by reaching the total)
    pub fn ended_by_silence(&self) -> bool {
        self.ended_in_tail
    }
    pub fn peak(&self) -> f32 {
        self.peak
    }
    pub fn write_ms(&self) -> f64 {
        self.write_ms
    }
    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    fn finish(&mut self, view: &mut [&mut [f32]], done: i64, n: usize) {
        let block_peak = view.iter().fold(0.0f32, |m, ch| m.max(ch[..n.min(ch.len())].iter().fold(0.0, |a, v| a.max(v.abs()))));
        self.peak = self.peak.max(block_peak);
        let quiet = done + n as i64 > self.setup.music_samples
            && !self.setup.exact
            && {
                let channels: Vec<&[f32]> = view.iter().map(|ch| &ch[..n.min(ch.len())]).collect();
                quiet_block(&channels, n, Self::SILENCE)
            };

        if let Some(dither) = self.dither.as_mut() {
            for (ch, channel) in view.iter_mut().enumerate() {
                let len = n.min(channel.len());
                dither.process(&mut channel[..len], ch);
            }
        }

        if (self.setup.output.is_some() || self.setup.capture.is_some()) && done + n as i64 > self.setup.trim {
            let skip = (self.setup.trim - done).max(0) as usize;
            let begin = Instant::now();
            if let Some(output) = self.setup.output.as_mut() {
                output.write(&view[0][skip..n], &view[view.len().min(1)][skip..n]);
            }
            if let Some(capture) = self.setup.capture.as_mut() {
                capture(&view[0][skip..n], &view[view.len().min(1)][skip..n]);
            }
            self.write_ms += begin.elapsed().as_secs_f64() * 1000.0;
        }

        if done + n as i64 > self.setup.music_samples && !self.setup.exact {
            self.quiet_samples = if quiet { self.quiet_samples + n as i64 } else { 0 };
            if self.quiet_samples > (self.setup.sample_rate * 0.5) as i64 {
                self.ended_in_tail = true;
                self.ended = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Tap(Arc<Mutex<Vec<f32>>>);
    impl Writer for Tap {
        fn write(&mut self, left: &[f32], _right: &[f32]) {
            self.0.lock().unwrap().extend_from_slice(left);
        }
    }

    #[test]
    fn clamps_overs_and_measures_the_peak() {
        let mut s = RenderStream::new(Setup { total_samples: 4, ..Setup::default() });
        let mut l = vec![0.5f32, 2.0, -3.0, f32::NAN];
        let mut r = vec![0.0f32; 4];
        s.block(&mut [&mut l, &mut r], 0, 4);
        assert_eq!(l, vec![0.5, 1.0, -1.0, 0.0]);
        assert!((s.peak() - 1.0).abs() < 1e-6);
        assert!(s.has_ended());
        assert_eq!(s.kept_frames(), 4);
    }

    #[test]
    fn keeps_overs_when_asked() {
        let mut s = RenderStream::new(Setup { total_samples: 2, keep_overs: true, ..Setup::default() });
        let mut l = vec![2.0f32, -3.0];
        let mut r = vec![0.0f32; 2];
        s.block(&mut [&mut l, &mut r], 0, 2);
        assert_eq!(l, vec![2.0, -3.0]);
    }

    #[test]
    fn trim_skips_the_start_for_the_writer() {
        let out = Arc::new(Mutex::new(Vec::new()));
        let mut s = RenderStream::new(Setup {
            trim: 2,
            total_samples: 4,
            output: Some(Box::new(Tap(out.clone()))),
            ..Setup::default()
        });
        let mut l = vec![0.1f32, 0.2, 0.3, 0.4];
        let mut r = vec![0.0f32; 4];
        s.block(&mut [&mut l, &mut r], 0, 4);
        assert_eq!(*out.lock().unwrap(), vec![0.3, 0.4]);
        assert_eq!(s.kept_frames(), 2);
    }

    #[test]
    fn tail_silence_ends_the_render() {
        // music ends at 0; half a second of silence at 100 Hz is 50 samples
        let mut s = RenderStream::new(Setup {
            music_samples: 0,
            total_samples: 10_000,
            sample_rate: 100.0,
            ..Setup::default()
        });
        let mut done = 0;
        while done < 10_000 && !s.has_ended() {
            let mut l = vec![0.0f32; 10];
            let mut r = vec![0.0f32; 10];
            s.block(&mut [&mut l, &mut r], done, 10);
            done += 10;
        }
        assert!(s.has_ended() && s.ended_by_silence());
        assert!(done <= 60);
    }

    #[test]
    fn dc_offset_counts_as_silence() {
        let channels: [&[f32]; 2] = [&[0.001, 0.001, 0.001], &[0.001, 0.001, 0.001]];
        assert!(quiet_block(&channels, 3, RenderStream::SILENCE));
        let tone: [&[f32]; 1] = [&[0.0, 0.5, 0.0]];
        assert!(!quiet_block(&tone, 3, RenderStream::SILENCE));
    }

    #[test]
    fn hold_back_then_set_total() {
        let out = Arc::new(Mutex::new(Vec::new()));
        let mut s = RenderStream::new(Setup {
            total_samples: 1_000_000,
            hold_back: 2,
            output: Some(Box::new(Tap(out.clone()))),
            ..Setup::default()
        });
        let mut l = vec![1.0f32; 4];
        let mut r = vec![0.0f32; 4];
        s.block(&mut [&mut l, &mut r], 0, 4);
        assert!(out.lock().unwrap().is_empty()); // kept back
        s.set_total(4);
        assert_eq!(*out.lock().unwrap(), vec![1.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn legacy_soft_clip_bends_only_above_the_knee() {
        let mut v = vec![0.0f32, 0.5, -0.9, 0.95, -2.0, f32::INFINITY, f32::NAN];
        legacy_soft_clip(&mut v);
        assert_eq!(v[0], 0.0);
        assert_eq!(v[1], 0.5);
        assert_eq!(v[2], -0.9); // at the knee: not above it, untouched
        // 0.9 + 0.1·tanh(0.5) ≈ 0.94621 (and the sign is kept)
        assert!((v[3] - 0.946_211).abs() < 1e-6);
        assert!((v[4] - -(0.9 + 0.1 * (11.0f32).tanh())).abs() < 1e-6);
        assert!((v[4].abs() - 1.0).abs() < 1e-6); // asymptotically ±1, like the C++
        assert_eq!(v[5], 1.0); // tanh(+∞) = 1: knee + headroom
        assert!(v[6].is_nan()); // the C++ passes NaN through |x| > knee == false
        // unlike clip_overs (bit-exact within ±1), the legacy curve audibly changed a −0.9 dBFS peak
        let mut peak = vec![0.9f32];
        legacy_soft_clip(&mut peak);
        assert_eq!(peak[0], 0.9);
        let mut over = vec![0.97f32];
        legacy_soft_clip(&mut over);
        assert!(over[0] < 0.97 && over[0] > 0.9);
    }

    #[test]
    fn dither_quantizes_to_the_grid() {
        let mut d = Dither::new(16, true);
        let mut x = vec![0.25f32; 64];
        d.process(&mut x, 0);
        assert!(x.iter().all(|v| (*v - d.writer_bias()).abs() <= 1.0));
    }
}
