//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.

pub mod adr_cycle;
pub mod dialogue_align;
pub mod tempo_map;
pub mod video_media;
pub mod video_media_os;
pub mod video_player;
pub mod video_player_view;
pub mod video_tracks;

// Shared deterministic generator for the property tests (no runtime dependency, no rand crate).
#[cfg(test)]
pub(crate) mod test_util {
    /// SplitMix64: the same seed gives the same sequence on every platform.
    pub struct Rng(u64);

    impl Rng {
        pub fn new(seed: u64) -> Self {
            Self(seed)
        }

        pub fn next_u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        /// A value in `0..n` (`0` when `n` is `0`).
        pub fn below(&mut self, n: u64) -> u64 {
            if n == 0 { 0 } else { self.next_u64() % n }
        }

        /// A value in `[lo, hi)`; the unit interval of the generator is `[0, 1)`.
        pub fn f64_in(&mut self, lo: f64, hi: f64) -> f64 {
            let unit = (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
            lo + (hi - lo) * unit
        }

        pub fn usize_below(&mut self, n: usize) -> usize {
            self.below(n as u64) as usize
        }

        /// A short string from an alphabet that stresses argument handling: spaces, quotes,
        /// separators, non-ASCII, and the empty string.
        pub fn string(&mut self, max_len: usize) -> String {
            const CHARS: [&str; 16] =
                ["a", "Z", "0", " ", "'", "\"", "-", ":", ";", "/", "\\", "日", "🎬", ".", "_", "\t"];
            let len = self.usize_below(max_len + 1);
            let mut s = String::new();
            for _ in 0..len {
                s.push_str(CHARS[self.usize_below(CHARS.len())]);
            }
            s
        }
    }

    /// The two argument lists differ exactly where `p` became `q`: the path is one whole
    /// argument, never split, merged or escaped, so the builder is injective in that path.
    pub fn assert_path_swap(a: &[String], b: &[String], p: &str, q: &str) {
        assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
        let mut diffs = 0;
        for (x, y) in a.iter().zip(b) {
            if x != y {
                assert_eq!((x.as_str(), y.as_str()), (p, q), "{a:?} vs {b:?}");
                diffs += 1;
            }
        }
        assert_eq!(diffs, 1, "one path, one argument: {a:?} vs {b:?}");
    }
}
