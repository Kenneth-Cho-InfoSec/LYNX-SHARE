//! Port of the remaining LYNX SHARE plugin sources: the ARA 2 document / region / archive bookkeeping of the host
//! (`src/engine/AraHost.cpp`) and the CLAP plugin extensions of `src/plugin/ClapEntry.cpp` that decide what a plugin
//! says about itself and how it saves / loads its state. See `PORTING.md`.
//!
//! Already ported elsewhere and not duplicated here:
//! - `src/core/AraLink.h` -> `lynx-core::song::{AraLink, AraDocumentArchive}`;
//! - `src/core/AraRegions.h` -> `lynx-plugin-c::ara_regions`;
//! - `src/plugin/ClapEntry.cpp`'s module entry / factory -> `lynx-plugin-c::clap_entry`, its descriptors / events /
//!   routing / transport -> `lynx-platform-b::clap_entry`;
//! - `src/plugin/{Vst3Entry,Lv2Entry}.cpp`, `ExportCatalog.h`, `ExportProcessor.cpp`, `LinkAnchor.cpp` and
//!   `lv2/JuceLV2Defines.h` -> `lynx-plugin-c` / `lynx-platform` / `lynx-platform-b`.

pub mod ara_documents;
pub mod ara_sdk;
pub mod clap_ext;
pub mod clap_gui;
pub mod latency_transport;
pub mod low_latency;
pub mod piece_plan;
pub mod rack_latency;
pub mod rack_reuse;
pub mod stretch_key;
pub mod voice_shifters;
pub mod voices;

/// A tiny seeded PRNG (xorshift64*) for the property tests: deterministic sequences, no extra dependency.
#[cfg(test)]
pub(crate) mod test_rng {
    pub struct Rng(u64);

    impl Rng {
        pub fn new(seed: u64) -> Self {
            Self(seed.max(1))
        }

        pub fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        /// Uniform in `0..n` (n must be nonzero).
        pub fn below(&mut self, n: usize) -> usize {
            (self.next_u64() % n as u64) as usize
        }

        pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
            &items[self.below(items.len())]
        }
    }
}
