//! Port of `asio/InputDrift.h`: the input side of a LYNX ASIO full-duplex stream.
//!
//! The capture device delivers packets on its own clock; the host's blocks are paced by the playback device.
//! Two clocks never run at exactly the same speed, so a plain FIFO between them slowly fills up or runs dry and
//! the input clicks every few seconds when it is trimmed or padded. [`InputDrift`] is that FIFO plus a small
//! adaptive resampler: a PI controller watches the average fill level and reads the FIFO slightly faster or
//! slower (at most ±0.5 %, normally a few hundred ppm) so the level stays at its target. The fractional reader
//! is a 16-tap Kaiser-windowed sinc (flat to ~20 kHz at 48 kHz). Only when the stream is really interrupted does
//! it resynchronise, which is counted.
//!
//! Plain Rust without OS headers, so it is checked on every platform.

pub const TAPS: usize = 16; // interpolation filter length (frames)
pub const HALF: usize = TAPS / 2; // frames needed on each side of the read position
pub const PHASES: usize = 256; // filter table resolution between two frames
pub const MAX_CORRECTION: f64 = 0.005;

pub struct InputDrift {
    channels: usize,
    target_fill: i32,
    initial_target: i32,
    target_raises: i32,
    capacity: i64,
    sample_rate: f64,
    ring: Vec<f32>,
    table: Vec<f32>,
    write_index: i64,
    read_index: i64,
    frac: f64,
    smoothed_fill: f64,
    integral: f64,
    ratio_now: f64,
    last_push_time: f64,
    last_packet: i32,
    pub underflows: i64,
    pub overflows: i64,
    pub min_ratio: f64,
    pub max_ratio: f64,
}

impl Default for InputDrift {
    fn default() -> Self {
        Self::new()
    }
}

impl InputDrift {
    pub fn new() -> Self {
        Self {
            channels: 1,
            target_fill: 256,
            initial_target: 256,
            target_raises: 0,
            capacity: 1,
            sample_rate: 48000.0,
            ring: Vec::new(),
            table: Vec::new(),
            write_index: 0,
            read_index: 0,
            frac: 0.0,
            smoothed_fill: 0.0,
            integral: 0.0,
            ratio_now: 1.0,
            last_push_time: -1.0,
            last_packet: 0,
            underflows: 0,
            overflows: 0,
            min_ratio: 1.0,
            max_ratio: 1.0,
        }
    }

    /// `target`: the fill level (frames) the controller keeps; `rate`: frames per second (time constants).
    pub fn reset(&mut self, num_channels: i32, target: i32, rate: f64) {
        self.channels = num_channels.max(1) as usize;
        self.target_fill = target.max((HALF + 1) as i32);
        self.initial_target = self.target_fill;
        self.target_raises = 0;
        self.sample_rate = if rate > 0.0 { rate } else { 48000.0 };
        self.capacity = 1;
        while self.capacity < 4 * self.target_fill as i64 + 16384 {
            self.capacity <<= 1;
        }
        self.ring = vec![0.0; (self.capacity as usize) * self.channels];
        self.write_index = 0;
        self.read_index = 0;
        self.frac = 0.0;
        self.last_push_time = -1.0;
        self.last_packet = 0;
        self.integral = 0.0;
        self.ratio_now = 1.0;
        self.underflows = 0;
        self.overflows = 0;
        self.min_ratio = 1.0;
        self.max_ratio = 1.0;
        self.build_table();
        // the history before the first frame is silence, and the FIFO starts at its target level
        self.write_index = HALF as i64 + self.target_fill as i64;
        self.read_index = HALF as i64;
        self.smoothed_fill = self.target_fill as f64;
    }

    pub fn num_channels(&self) -> usize {
        self.channels
    }
    pub fn target(&self) -> i32 {
        self.target_fill
    }
    /// how often an underflow raised the target (the latency changed)
    pub fn raises(&self) -> i32 {
        self.target_raises
    }
    pub fn fill(&self) -> f64 {
        (self.write_index - self.read_index) as f64 - self.frac
    }
    pub fn ratio(&self) -> f64 {
        self.ratio_now
    }
    pub fn average_fill(&self) -> f64 {
        self.smoothed_fill
    }

    #[inline]
    fn at(&self, index: i64) -> usize {
        // the C++ masks with capacity-1; two's complement gives the same for negative indices
        (index & (self.capacity - 1)) as usize
    }

    /// Captured frames (interleaved), `now` = when they arrived (seconds, any steady clock; < 0 = unknown).
    /// On overflow the oldest frames are dropped (counted once per event).
    pub fn push(&mut self, interleaved: Option<&[f32]>, frames: i32, now: f64) {
        if frames <= 0 {
            return;
        }
        if now >= 0.0 {
            self.last_push_time = now;
            self.last_packet = frames;
        }
        // keep `HALF` frames of history behind the read position for the filter
        if self.write_index + frames as i64 - (self.read_index - HALF as i64) > self.capacity {
            self.overflows += 1;
            self.resync_to((self.target_fill - frames).max(0));
        }
        for i in 0..frames as i64 {
            let dst = self.at(self.write_index + i) * self.channels;
            match interleaved {
                Some(src) => {
                    let from = (i as usize) * self.channels;
                    self.ring[dst..dst + self.channels].copy_from_slice(&src[from..from + self.channels]);
                }
                None => self.ring[dst..dst + self.channels].fill(0.0),
            }
        }
        self.write_index += frames as i64;
        if self.fill() > (4 * self.target_fill + 4096) as f64 {
            // the host stopped reading: come back to the target
            self.overflows += 1;
            self.resync_to(self.target_fill);
        }
    }

    pub fn push_silence(&mut self, frames: i32) {
        self.push(None, frames, -1.0);
    }

    /// `target` is the level left in the FIFO right after a host block, averaged over time.
    /// One host block: `frames` interleaved frames at the playback clock. Returns false when the FIFO ran dry
    /// (the block is still complete: the stream is resynchronised with silence first).
    pub fn pull(&mut self, out: &mut [f32], frames: i32, now: f64) -> bool {
        let mut ok = true;
        let needed = frames as f64 * self.ratio_now + HALF as f64 + 2.0;
        if self.fill() < needed {
            self.underflows += 1;
            ok = false;
            // The packets came later than the target allows for: keep a larger level from now on (at most twice
            // the initial target), so a device with irregular timing clicks once instead of again and again.
            let raised = (2 * self.initial_target).min(self.target_fill + (needed - self.fill()).ceil() as i32 + 32);
            if raised > self.target_fill {
                self.target_fill = raised;
                self.target_raises += 1;
            }
            // pad with silence so that the target level is left after this block; the level jump is not drift
            self.push_silence((needed - self.fill()).ceil() as i32 + self.target_fill);
            self.smoothed_fill = self.target_fill as f64;
        }

        for i in 0..frames as usize {
            let p = self.frac * PHASES as f64;
            let ph = (p as usize).min(PHASES - 1);
            let mix = (p - ph as f64) as f32;
            let h0 = ph * TAPS;
            let h1 = (ph + 1) * TAPS;
            let dst = i * self.channels;
            out[dst..dst + self.channels].fill(0.0);
            for k in 0..TAPS {
                let h = self.table[h0 + k] + mix * (self.table[h1 + k] - self.table[h0 + k]);
                let x = self.at(self.read_index - HALF as i64 + 1 + k as i64) * self.channels;
                for c in 0..self.channels {
                    out[dst + c] += h * self.ring[x + c];
                }
            }
            self.frac += self.ratio_now;
            let whole = self.frac as i64;
            self.read_index += whole;
            self.frac -= whole as f64;
        }
        self.update_ratio(frames, now); // measured on what is left after the block, for the next one
        ok
    }

    /// Moves the read position so that the level is the target now (once, when the stream has settled: devices
    /// often deliver a burst of frames, or nothing, during their first periods). Call it between two blocks.
    pub fn recenter(&mut self, now: f64) {
        let mut level = self.fill();
        if now >= 0.0 && self.last_push_time >= 0.0 {
            level += ((now - self.last_push_time) * self.sample_rate).clamp(0.0, 4.0 * self.last_packet as f64);
        }
        let shift = (level - self.target_fill as f64).round() as i64;
        if shift > 0 {
            self.read_index += shift.min(self.write_index - self.read_index - HALF as i64 - 1);
        } else if shift < 0 {
            self.push_silence(-shift as i32); // rare: the device started late
        }
        self.smoothed_fill = self.target_fill as f64;
        self.integral = 0.0;
        self.ratio_now = 1.0;
    }

    fn resync_to(&mut self, level: i32) {
        // drop the oldest frames (or step back) so that exactly `level` frames remain unread
        self.read_index = self.write_index - level as i64;
        self.frac = 0.0;
        self.smoothed_fill = level as f64;
        self.integral = 0.0;
    }

    fn update_ratio(&mut self, frames: i32, now: f64) {
        // The level seen by a block depends on when the last capture packet came: just after one it is a packet
        // higher than just before the next. The device has been recording since that packet, so those frames are
        // counted too ("virtual fill"); otherwise the slow phase walk between the two clocks would look like a
        // level change. Averaged over ~0.5 s, then PI control: 1000 ppm of correction per 500 frames of error; the
        // integral term absorbs a constant clock difference.
        let mut level = self.fill();
        if now >= 0.0 && self.last_push_time >= 0.0 {
            level += ((now - self.last_push_time) * self.sample_rate).clamp(0.0, 4.0 * self.last_packet as f64);
        }
        let a = (frames as f64 / (0.5 * self.sample_rate)).min(1.0);
        self.smoothed_fill += a * (level - self.smoothed_fill);
        let err = self.smoothed_fill - self.target_fill as f64;
        self.integral = (self.integral + 2.0e-12 * err * frames as f64).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        self.ratio_now = 1.0 + (2.0e-6 * err + self.integral).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        self.min_ratio = self.min_ratio.min(self.ratio_now);
        self.max_ratio = self.max_ratio.max(self.ratio_now);
    }

    fn bessel_i0(x: f64) -> f64 {
        let mut sum = 1.0;
        let mut term = 1.0;
        for k in 1..30 {
            term *= (x / (2.0 * k as f64)) * (x / (2.0 * k as f64));
            sum += term;
        }
        sum
    }

    fn build_table(&mut self) {
        // h(t) for t = k - HALF + 1 - phase/PHASES (distance from the read position), cutoff 0.92 x Nyquist,
        // Kaiser window (beta 8); each phase normalised to unity gain at DC. Row `PHASES` = the next frame's row 0.
        const PI: f64 = std::f64::consts::PI;
        const CUTOFF: f64 = 0.92;
        const BETA: f64 = 8.0;
        self.table = vec![0.0f32; (PHASES + 1) * TAPS];
        for ph in 0..=PHASES {
            let f = ph as f64 / PHASES as f64;
            let mut sum = 0.0;
            let mut row = vec![0.0f64; TAPS];
            for k in 0..TAPS {
                let t = (k as f64 - HALF as f64 + 1.0) - f;
                let x = PI * CUTOFF * t;
                let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                let w = t / HALF as f64;
                let win = if w.abs() >= 1.0 { 0.0 } else { Self::bessel_i0(BETA * (1.0 - w * w).sqrt()) / Self::bessel_i0(BETA) };
                row[k] = CUTOFF * sinc * win;
                sum += row[k];
            }
            for k in 0..TAPS {
                self.table[ph * TAPS + k] = (row[k] / sum) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DuplexRun {
        out: Vec<f32>,
        underflows: i64,
        overflows: i64,
        underflows_late: i64,
        ratio: f64,
        max_fill_error: f64,
        target: i32,
    }

    fn simulate(ppm: f64, packet: i32, period: i32, block: i32, target: i32, seconds: f64, stall_at: f64) -> DuplexRun {
        const RATE: f64 = 48000.0;
        const FREQ: f64 = 1000.0;
        let pi = std::f64::consts::PI;
        let mut fifo = InputDrift::new();
        fifo.reset(2, target, RATE);
        let capture_rate = RATE * (1.0 + ppm * 1.0e-6);
        let mut captured: i64 = 0;
        let mut produced: i64 = 0;
        let mut render_events: i64 = 0;
        let mut packets: i64 = 0;
        let mut seed: u32 = 12345;
        let mut jitter = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f64 / 16777216.0 - 0.5) * 0.002 // ±1 ms
        };
        let mut pkt = vec![0.0f32; packet as usize * 2];
        let mut blk = vec![0.0f32; block as usize * 2];
        let mut next_capture = packet as f64 / capture_rate + jitter();
        let mut next_render = period as f64 / RATE;
        let mut out = Vec::new();
        let mut max_fill_error = 0.0f64;
        let mut underflows_late = 0i64;
        while next_render < seconds {
            if next_capture <= next_render {
                let stalled = stall_at >= 0.0 && next_capture >= stall_at && next_capture < stall_at + 0.1;
                if !stalled {
                    for i in 0..packet as i64 {
                        let v = 0.5 * (2.0 * pi * FREQ * (captured + i) as f64 / capture_rate).sin() as f32;
                        pkt[2 * i as usize] = v;
                        pkt[2 * i as usize + 1] = -v;
                    }
                    fifo.push(Some(&pkt), packet, next_capture);
                }
                captured += packet as i64; // a stalled device loses those frames
                packets += 1;
                next_capture = (packets + 1) as f64 * packet as f64 / capture_rate + jitter();
            } else {
                render_events += 1;
                while produced < render_events * period as i64 {
                    fifo.pull(&mut blk, block, next_render);
                    out.extend_from_slice(&blk);
                    produced += block as i64;
                    if produced > (RATE * 20.0) as i64 {
                        // settled (after 20 s)
                        max_fill_error = max_fill_error.max((fifo.average_fill() - fifo.target() as f64).abs());
                    }
                    if produced == (RATE * 20.0) as i64 / block as i64 * block as i64 {
                        underflows_late = -fifo.underflows;
                    }
                }
                next_render = (render_events + 1) as f64 * period as f64 / RATE;
            }
        }
        let mut underflows_late_total = underflows_late;
        underflows_late_total += fifo.underflows;
        DuplexRun {
            out,
            underflows: fifo.underflows,
            overflows: fifo.overflows,
            underflows_late: underflows_late_total,
            ratio: fifo.ratio(),
            max_fill_error,
            target: fifo.target(),
        }
    }

    // Largest deviation from a pure sine: a sine obeys y[n+1] = 2 cos(w) y[n] - y[n-1]; a dropped or repeated frame
    // breaks that by ~amplitude x w. Checked from `from` (frames) on, left channel.
    fn sine_break(out: &[f32], from: usize, w: f64) -> f64 {
        let mut worst = 0.0f64;
        let c = 2.0 * w.cos();
        let frames = out.len() / 2;
        for n in from + 1..frames.saturating_sub(1) {
            let v = out[2 * (n + 1)] as f64 - c * out[2 * n] as f64 + out[2 * (n - 1)] as f64;
            worst = worst.max(v.abs());
        }
        worst
    }

    #[test]
    fn input_drift_tracks_clock_difference() {
        let pi = std::f64::consts::PI;
        // shared-mode like: 10 ms capture packets and playback periods, 128-frame host blocks, ±300 ppm clocks
        for ppm in [300.0, -300.0, 0.0] {
            let run = simulate(ppm, 480, 480, 128, 928, 90.0, -1.0);
            assert_eq!(run.underflows, 0);
            assert_eq!(run.overflows, 0);
            assert_eq!(run.target, 928);
            // the controller found the clock ratio (input frames read per output frame) within 30 ppm
            assert!(((run.ratio - 1.0) * 1.0e6 - ppm).abs() < 30.0, "ppm {ppm}: ratio {}", run.ratio);
            assert!(run.max_fill_error < 400.0, "ppm {ppm}: fill error {}", run.max_fill_error);
            // after 20 s the input sine reaches the host without a dropped or repeated frame
            let w = 2.0 * pi * 1000.0 / 48000.0 * (1.0 + ppm * 1.0e-6) / run.ratio;
            assert!(sine_break(&run.out, 48000 * 20, w) < 2.0e-3);
        }
        // exclusive-mode like: 3 ms packets and periods, 144-frame blocks, a small target
        let fast = simulate(120.0, 144, 144, 144, 332, 60.0, -1.0);
        assert_eq!(fast.underflows, 0);
        assert_eq!(fast.overflows, 0);
        assert!(((fast.ratio - 1.0) * 1.0e6 - 120.0).abs() < 30.0);
    }

    #[test]
    fn input_drift_unity_is_transparent() {
        // same clock: the interpolator must not colour the sound (16-tap windowed sinc, flat below 20 kHz)
        let pi = std::f64::consts::PI;
        let mut fifo = InputDrift::new();
        fifo.reset(1, 400, 48000.0);
        let mut input = vec![0.0f32; 256];
        let mut out = vec![0.0f32; 256];
        let mut peak = 0.0f64;
        for b in 0..400 {
            for i in 0..256 {
                input[i] = (2.0 * pi * 15000.0 * (b * 256 + i) as f64 / 48000.0).sin() as f32;
            }
            fifo.push(Some(&input), 256, -1.0);
            fifo.pull(&mut out, 256, -1.0);
            if b > 100 {
                for v in &out {
                    peak = peak.max(v.abs() as f64);
                }
            }
        }
        assert_eq!(fifo.underflows, 0);
        assert_eq!(fifo.overflows, 0);
        assert!((fifo.ratio() - 1.0).abs() < 1.0e-6);
        assert!(peak > 0.97 && peak < 1.03, "peak {peak}"); // 15 kHz within ±0.3 dB
    }

    #[test]
    fn input_drift_recovers_from_a_stall() {
        // the capture device stops for 100 ms (frames lost), then continues: one resynchronisation, then clean again
        let run = simulate(0.0, 480, 480, 128, 928, 40.0, 15.0);
        assert!(run.underflows >= 1 && run.underflows <= 8, "underflows {}", run.underflows); // one per block that found the FIFO empty during the 100 ms
        assert_eq!(run.underflows_late, 0);
        assert!(run.target > 928 && run.target <= 2 * 928, "target {}", run.target); // the target was raised, within its limit
        assert_eq!(run.overflows, 0);
        let w = 2.0 * std::f64::consts::PI * 1000.0 / 48000.0 / run.ratio;
        assert!(sine_break(&run.out, 48000 * 25, w) < 2.0e-3);
    }
}
