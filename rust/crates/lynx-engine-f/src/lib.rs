//! Port of the LYNX SHARE C++ engine plugin-hosting sources. See ../PORTING.md and PORTING.md here.
//!
//! Each module is one C++ translation unit. The SDKs (JUCE, ysfx, CLAP, VST2, ARA) stay outside: the logic
//! around them is ported and the SDK call sites are documented host traits.

pub mod ara_host;
pub mod clap_format;
pub mod jsfx;
pub mod plugin_host;
pub mod plugin_instance;
pub mod plugin_sandbox;
pub mod sandbox_proxy;
pub mod vst2_format;

/// JUCE `String::substring (0, maximumLength)`: the first `maximumLength` characters (nothing for a
/// non-positive length).
pub(crate) fn prefix_chars(text: &str, maximum_length: i32) -> String {
    if maximum_length <= 0 {
        return String::new();
    }
    text.chars().take(maximum_length as usize).collect()
}

/// JUCE `String::getDoubleValue`: the numeric prefix of the text (leading whitespace, an optional sign,
/// digits with an optional fraction and exponent), or 0 when there is no number at the front.
pub(crate) fn juce_double_value(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return 0.0;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    text[start..i].parse().unwrap_or(0.0)
}

/// Deterministic generator for the property tests (no external dependency).
#[cfg(test)]
pub(crate) mod test_support {
    /// xorshift64*: same seed, same stream.
    pub struct Rng(u64);

    impl Rng {
        pub fn new(seed: u64) -> Self {
            Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
        }

        pub fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }

        /// 0 .. n (n > 0).
        pub fn below(&mut self, n: u32) -> u32 {
            (self.next_u64() % n as u64) as u32
        }

        pub fn range(&mut self, low: i32, high: i32) -> i32 {
            low + self.below((high - low + 1) as u32) as i32
        }
    }
}
