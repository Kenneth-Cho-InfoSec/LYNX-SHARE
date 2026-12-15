//! Live's rack chain list "Auto Select": which chains process now. Port of
//! `processingChains` in `src/core/Details190mr.h` (DL-92, round 190mr).
//!
//! A chain processes when it is audible (active; soloed when any chain is
//! soloed), the selector is in its chain-select zone and, for an Instrument /
//! MIDI Effect Rack, a sounding key is in its key zone (a Drum Rack pad: its
//! Receive note, or any key for "All Notes"). Velocity zones are not checked.

use lynx_core::song::mixer::{RackDoc, RackKind};
use lynx_core::song::values::RackZone;

// `rack::inZone` (core/Rack.cpp): x in [lo, hi]. Not in lynx-core; local copy, same formula.
fn in_zone(z: &RackZone, x: f32) -> bool {
    x >= z.lo as f32 && x <= z.hi as f32
}

/// The chains that process now, in list order.
pub fn processing_chains(rack: &RackDoc, keys: [u64; 2]) -> Vec<i32> {
    let mut out = Vec::new();
    let any_solo = rack.chains.iter().any(|c| c.solo);
    let sounding = |k: i32| k >= 0 && k < 128 && (keys[(k >> 6) as usize] >> (k & 63) & 1) != 0;
    let any_key = keys[0] != 0 || keys[1] != 0;
    for (i, c) in rack.chains.iter().enumerate() {
        if !c.active || (any_solo && !c.solo) || !in_zone(&c.select, rack.selector) {
            continue;
        }
        let mut plays = rack.kind == RackKind::AudioEffect;
        if !plays && rack.drum {
            plays = if c.receive < 0 { any_key } else { sounding(c.receive) };
        } else if !plays {
            for k in c.key.lo.max(0)..=c.key.hi.min(127) {
                if sounding(k) {
                    plays = true;
                    break;
                }
            }
        }
        if plays {
            out.push(i as i32);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::RackChain;

    // tests/Details190mrTests.inc: details190mr_rack_processing_chains
    #[test]
    fn rack_processing_chains() {
        let mut r = RackDoc { kind: RackKind::Instrument, ..Default::default() };
        r.chains.resize(3, RackChain::default());
        r.chains[0].key = RackZone { lo: 0, hi: 59, fade_lo: 0, fade_hi: 59 };
        r.chains[1].key = RackZone { lo: 60, hi: 127, fade_lo: 60, fade_hi: 127 };
        r.chains[2].key = RackZone { lo: 0, hi: 127, fade_lo: 0, fade_hi: 127 };
        r.chains[2].active = false;
        let mut keys = [0u64; 2];
        assert!(processing_chains(&r, keys).is_empty()); // nothing sounds: nothing processes
        keys[0] |= 1u64 << 48; // C3 (48)
        assert_eq!(processing_chains(&r, keys), vec![0]);
        keys[1] |= 1u64 << (72 - 64); // and C5 (72)
        assert_eq!(processing_chains(&r, keys), vec![0, 1]);
        r.chains[1].solo = true; // a solo: only the soloed chain is heard
        assert_eq!(processing_chains(&r, keys), vec![1]);
        r.chains[1].solo = false;
        r.chains[1].select = RackZone { lo: 10, hi: 20, fade_lo: 10, fade_hi: 20 }; // the selector (0) outside its zone
        assert_eq!(processing_chains(&r, keys), vec![0]);
        r.selector = 15.0;
        r.chains[0].select = RackZone { lo: 0, hi: 5, fade_lo: 0, fade_hi: 5 };
        assert_eq!(processing_chains(&r, keys), vec![1]);

        // an Audio Effect Rack: the selector alone decides
        let mut a = RackDoc { kind: RackKind::AudioEffect, ..Default::default() };
        a.chains.resize(2, RackChain::default());
        a.chains[1].select = RackZone { lo: 64, hi: 127, fade_lo: 64, fade_hi: 127 };
        assert_eq!(processing_chains(&a, [0, 0]), vec![0]);
        a.selector = 100.0;
        a.chains[0].select = RackZone { lo: 0, hi: 63, fade_lo: 0, fade_hi: 63 };
        assert_eq!(processing_chains(&a, [0, 0]), vec![1]);

        // a Drum Rack: the pad whose Receive note sounds; "All Notes" with any key
        let mut d = RackDoc { kind: RackKind::Instrument, drum: true, ..Default::default() };
        d.chains.resize(3, RackChain::default());
        d.chains[0].receive = 36;
        d.chains[1].receive = 38;
        d.chains[2].receive = -1;
        let mut snare = [0u64; 2];
        snare[0] |= 1u64 << 38;
        assert_eq!(processing_chains(&d, snare), vec![1, 2]);
        assert!(processing_chains(&d, [0, 0]).is_empty());
    }
}
