//! Cheap, deterministic white noise (xorshift), identical on every platform.

/// `lynx::Noise`.
#[derive(Clone, Copy, Debug)]
pub struct Noise {
    pub state: u32,
}

impl Default for Noise {
    fn default() -> Self {
        Self { state: 0x1234_5678 }
    }
}

impl Noise {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn next(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (self.state as i32) as f32 * (1.0 / 2147483648.0)
    }
}
