//! FL Studio's own saved state written from LYNX slot parameters.
//! Port of `src/core/FlStateWrite.h` (pure logic, no JUCE).

use crate::fl_exact::{fldyn, flmb, flshape, stereofx};

fn put_i32(d: &mut Vec<u8>, at: usize, v: i32) {
    if d.len() < at + 4 {
        d.resize(at + 4, 0);
    }
    let b = v.to_le_bytes();
    d[at..at + 4].copy_from_slice(&b);
}

fn raw_of(v: f32, min: i32, max: i32) -> i32 {
    let c = (v as f64).clamp(0.0, 1.0);
    min + (c * (max - min) as f64).round() as i32
}

/// Fruity Soft Clipper: two i32 (threshold 1..127, post 0..160), no version word.
pub fn soft_clipper(params: &[f32]) -> Vec<u8> {
    let s = flshape::soft_clipper_from_params(params);
    let mut d = Vec::new();
    put_i32(&mut d, 0, s.threshold);
    put_i32(&mut d, 4, s.post);
    d
}

/// Fruity Stereo Enhancer: six i32 in FL's order (pan, volume, separation, phase offset, effects order, inversion).
pub fn stereo_enhancer(params: &[f32]) -> Vec<u8> {
    let s = stereofx::stereo_enhancer_from_params(params);
    let mut d = Vec::new();
    let mut at = 0usize;
    for v in [s.pan, s.volume, s.separation, s.delay, s.post, s.invert] {
        put_i32(&mut d, 4 * at, v);
        at += 1;
    }
    d
}

/// Fruity Limiter: a fresh FL instance's state (`base`) with the 18 controls at 0x04,
/// side input 0 at 0xA4 and the "ceiling exactly" option in bit 0 of byte 0xA8.
pub fn limiter(params: &[f32], mut base: Vec<u8>) -> Vec<u8> {
    if base.len() < 0xA9 {
        base.resize(0xA9, 0);
    }
    for i in 0..fldyn::LIMITER_CONTROLS {
        put_i32(
            &mut base,
            4 + 4 * i,
            raw_of(params.get(i).copied().unwrap_or(0.0), fldyn::LIMITER_MIN[i], fldyn::LIMITER_MAX[i]),
        );
    }
    put_i32(&mut base, 0xA4, 0);
    let exact = params.get(fldyn::LIMITER_CONTROLS).copied().unwrap_or(0.0) >= 0.5;
    base[0xA8] = (base[0xA8] & !1u8) | if exact { 1 } else { 0 };
    base
}

/// Fruity Multiband Compressor: version 0 and 30 words (124 bytes): 28 controls + 2 UI words.
pub fn multiband(params: &[f32]) -> Vec<u8> {
    let mut d = Vec::new();
    put_i32(&mut d, 0, 0);
    for i in 0..flmb::CONTROLS {
        put_i32(
            &mut d,
            4 + 4 * i,
            raw_of(params.get(i).copied().unwrap_or(0.0), flmb::CONTROL_MIN[i], flmb::CONTROL_MAX[i]),
        );
    }
    put_i32(&mut d, 4 + 4 * flmb::CONTROLS, 0);
    put_i32(&mut d, 8 + 4 * flmb::CONTROLS, 0);
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fl_exact::{fldyn, flmb, flshape, stereofx};

    // Derived from tests/FlStateWrite184aTests.inc (simple184a_flstate_soft_clipper_enhancer)
    #[test]
    fn simple184a_flstate_soft_clipper_enhancer() {
        for (t, post) in [(100i32, 128i32), (1, 0), (127, 160), (64, 90)] {
            let s = flshape::SoftClipperState { threshold: t, post };
            let mut params = [0.0f32; 8];
            flshape::soft_clipper_to_params(&s, &mut params);
            let d = soft_clipper(&params);
            assert_eq!(d.len(), 8);
            let back = flshape::parse_soft_clipper(&d).expect("parse soft clipper");
            assert_eq!(back.threshold, t);
            assert_eq!(back.post, post);
        }

        let cases = [
            stereofx::StereoEnhancerState::default(),
            stereofx::StereoEnhancerState { pan: -128, volume: 0, separation: -96, delay: -512, post: 0, invert: 2 },
            stereofx::StereoEnhancerState { pan: 128, volume: 320, separation: 96, delay: 512, post: 1, invert: 1 },
            stereofx::StereoEnhancerState { pan: 10, volume: 250, separation: -40, delay: 0, post: 1, invert: 0 },
        ];
        for s in cases {
            let mut p = [0.0f32; 8];
            stereofx::stereo_enhancer_to_params(&s, &mut p);
            let d = stereo_enhancer(&p);
            assert_eq!(d.len(), 24);
            let back = stereofx::parse_stereo_enhancer(&d).expect("parse stereo enhancer");
            assert_eq!(back.pan, s.pan);
            assert_eq!(back.volume, s.volume);
            assert_eq!(back.separation, s.separation);
            assert_eq!(back.delay, s.delay);
            assert_eq!(back.post, s.post);
            assert_eq!(back.invert, s.invert);
        }
    }

    // Derived from tests/FlStateWrite184aTests.inc (simple184a_flstate_limiter)
    #[test]
    fn simple184a_flstate_limiter() {
        // A fresh FL instance base (version 7). Build a minimal base like fruityLimiterDefaultState would produce:
        // version + 18 controls + trailing bytes up to 0xA9.
        let mut base = vec![0u8; 0xA9];
        // version 7
        base[0..4].copy_from_slice(&7i32.to_le_bytes());
        // defaults
        for i in 0..fldyn::LIMITER_CONTROLS {
            let off = 4 + 4 * i;
            base[off..off + 4].copy_from_slice(&fldyn::LIMITER_DEFAULT[i].to_le_bytes());
        }

        // a new LYNX slot writes FL's own fresh state byte for byte (round 189k: default gate threshold is FL's 0)
        let mut slot = [0.0f32; 24];
        fldyn::limiter_to_params(&fldyn::LimiterState::default(), &mut slot);
        assert_eq!(limiter(&slot, base.clone()), base);

        // every control at its minimum, its maximum and in between comes back
        for pass in 0..3 {
            let mut s = fldyn::LimiterState::default();
            for i in 0..fldyn::LIMITER_CONTROLS {
                let lo = fldyn::LIMITER_MIN[i];
                let hi = fldyn::LIMITER_MAX[i];
                s.p[i] = if pass == 0 {
                    lo
                } else if pass == 1 {
                    hi
                } else {
                    lo + (hi - lo) * (i as i32 + 1) / 23
                };
            }
            s.exact_ceiling = pass == 1;
            let mut p = [0.0f32; 24];
            fldyn::limiter_to_params(&s, &mut p);
            let d = limiter(&p, base.clone());
            assert_eq!(d.len(), base.len());
            let back = fldyn::parse_limiter(&d).expect("parse limiter");
            assert_eq!(back.p, s.p);
            assert_eq!(back.exact_ceiling, s.exact_ceiling);
            assert_eq!(back.sidechain, 0);
            assert_eq!(back.version, 7);
        }
    }

    // Derived from tests/FlStateWrite184aTests.inc (simple184a_flstate_multiband)
    #[test]
    fn simple184a_flstate_multiband() {
        for pass in 0..4 {
            let mut s = flmb::State::default();
            for i in 0..flmb::CONTROLS {
                let lo = flmb::CONTROL_MIN[i];
                let hi = flmb::CONTROL_MAX[i];
                s.c[i] = if pass == 0 {
                    flmb::CONTROL_DEFAULT[i]
                } else if pass == 1 {
                    lo
                } else if pass == 2 {
                    hi
                } else {
                    lo + (hi - lo) * (i as i32 + 3) / 37
                };
            }
            let mut p = [0.0f32; flmb::CONTROLS];
            flmb::to_params(&s, &mut p);
            let d = multiband(&p);
            assert_eq!(d.len(), 124); // FL's size (version 0, 30 words)
            let back = flmb::parse(&d).expect("parse multiband");
            assert_eq!(back.version, 0);
            assert_eq!(back.c, s.c);
        }
    }
}
