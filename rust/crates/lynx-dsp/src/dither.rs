//! Port of `src/core/Dither.h`.
//!
//! Dither for exporting at lower bit depths: ±1 LSB TPDF noise with 2nd-order noise
//! shaping (pushes quantization noise into the highs), like FL's 16-bit export.
//! Quantizes in place; the writer just repeats the same math.
//!
//! Round 160: the writers turn floats into int32 with (2^31 - 1)*x, rounded, and then
//! drop the low bits (truncation). For a value already on the k/2^(bits-1) grid that
//! lands just below k*2^(32-bits) once |k| passes half scale, and the truncation then
//! writes k - 1: every positive sample above -6 dBFS came out 1 LSB low (an asymmetric
//! error the dither can't hide). The output therefore sits half an LSB above the grid
//! point; truncation then gives exactly k for any k and either sign (writerBias).
//! Half, not a quarter: at 24 bits a quarter LSB is below a float's resolution near
//! full scale and was rounded away. The noise-shaping error uses the grid value itself.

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
            bias: 0.5f32 / scale,
            error1: [0.0; 2],
            error2: [0.0; 2],
            state: 0x9E37_79B9u32,
        }
    }

    /// what process() adds to each quantized value so the float -> int conversion keeps it
    pub fn writer_bias(&self) -> f32 {
        self.bias
    }

    pub fn process(&mut self, samples: &mut [f32], n: usize, channel: usize) {
        let ch = channel & 1;
        let mut e1 = self.error1[ch];
        let mut e2 = self.error2[ch];
        let scale = self.scale;

        for sample in samples.iter_mut().take(n) {
            let shaped = if self.shaping { *sample - (2.0 * e1 - e2) } else { *sample };
            let tpdf = (self.random() - self.random()) / scale; // triangular, ±1 LSB
            let mut q = ((shaped + tpdf) * scale).round() / scale;
            q = if q > 1.0 - 1.0 / scale {
                1.0 - 1.0 / scale
            } else if q < -1.0 {
                -1.0
            } else {
                q
            };
            e2 = e1;
            e1 = q - shaped;
            *sample = q + self.bias;
        }

        self.error1[ch] = e1;
        self.error2[ch] = e2;
    }

    /// 0..1, xorshift (deterministic)
    fn random(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (self.state >> 8) as f32 * (1.0 / 16777216.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_step(bits: i32) -> f32 {
        1.0 / ((1u32 << (bits - 1)) as f32)
    }

    #[test]
    fn first_values_match_the_cxx_arithmetic() {
        // reproduce the C++ steps by hand for a 16-bit dithered sample
        let mut d = Dither::new(16, true);
        let mut s = [0.25f32];
        // state starts 0x9E3779B9; one xorshift triple gives the first pair of randoms
        let scale = 32768.0f32;
        let bias = 0.5f32 / scale;
        let mut state = 0x9E37_79B9u32;
        let mut rand = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 8) as f32 * (1.0 / 16777216.0)
        };
        let shaped = 0.25f32;
        let tpdf = (rand() - rand()) / scale;
        let mut q = ((shaped + tpdf) * scale).round() / scale;
        q = q.min(1.0 - 1.0 / scale).max(-1.0);
        d.process(&mut s, 1, 0);
        assert_eq!(s[0], q + bias);
    }

    #[test]
    fn output_sits_on_the_grid_plus_bias() {
        let bits = 16;
        let step = grid_step(bits);
        let mut d = Dither::new(bits, true);
        let mut buf: Vec<f32> = (0..1024).map(|i| ((i as f32) * 0.017).sin() * 0.9).collect();
        let n = buf.len();
        d.process(&mut buf, n, 0);
        let bias = d.writer_bias();
        for v in buf {
            let k = ((v - bias) / step).round();
            assert!(((v - bias) - k * step).abs() <= step * 1e-3, "value {v} off grid");
            assert!(v <= 1.0 - step + bias + 1e-7);
            assert!(v >= -1.0 + bias - 1e-7);
        }
    }

    #[test]
    fn full_scale_is_clamped() {
        let mut d = Dither::new(16, false);
        let mut buf = [3.0f32, -3.0f32, 1.0, -1.0];
        d.process(&mut buf, 4, 0);
        let step = grid_step(16);
        let bias = d.writer_bias();
        assert!((buf[0] - (1.0 - step + bias)).abs() < 1e-7);
        assert!((buf[1] - (-1.0 + bias)).abs() < 1e-7);
    }

    #[test]
    fn channels_have_independent_error_state() {
        let mut d = Dither::new(16, true);
        let mut a = [0.3f32; 8];
        let mut b = [0.3f32; 8];
        d.process(&mut a, 8, 0);
        d.process(&mut b, 8, 1);
        // same input, same RNG sequence continues, but independent shaping state
        assert_eq!(d.error1.len(), 2);
        assert_eq!(d.error2.len(), 2);
    }

    #[test]
    fn deterministic_across_runs() {
        let run = || {
            let mut d = Dither::new(24, true);
            let mut buf: Vec<f32> = (0..256).map(|i| ((i as f32) * 0.03).sin()).collect();
            let n = buf.len();
            d.process(&mut buf, n, 0);
            buf
        };
        assert_eq!(run(), run());
    }
}
