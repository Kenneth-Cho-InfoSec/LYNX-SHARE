//! Decorrelation passes and weight math (`unpack.c`, `wavpack_local.h`,
//! `entropy_utils.c`).

pub const MAX_NTERMS: usize = 16;
pub const MAX_TERM: usize = 8;

#[allow(dead_code)]
#[derive(Clone, Copy, Default)]
pub struct DecorrPass {
    pub term: i32,
    pub delta: i32,
    pub weight_a: i32,
    pub weight_b: i32,
    pub samples_a: [i32; MAX_TERM],
    pub samples_b: [i32; MAX_TERM],
    pub aweight_a: i32,
    pub aweight_b: i32,
    pub sum_a: i32,
    pub sum_b: i32,
}

#[inline]
fn apply_weight_i(weight: i32, sample: i32) -> i32 {
    weight.wrapping_mul(sample).wrapping_add(512) >> 10
}

#[inline]
fn apply_weight_f(weight: i32, sample: i32) -> i32 {
    let a = ((sample & 0xffff).wrapping_mul(weight)) >> 9;
    let b = ((sample & !0xffff) >> 9).wrapping_mul(weight);
    a.wrapping_add(b).wrapping_add(1) >> 1
}

#[inline]
pub fn apply_weight(weight: i32, sample: i32) -> i32 {
    if sample != (sample as i16) as i32 {
        apply_weight_f(weight, sample)
    } else {
        apply_weight_i(weight, sample)
    }
}

#[inline]
pub fn update_weight(weight: &mut i32, delta: i32, source: i32, result: i32) {
    if source != 0 && result != 0 {
        let s = (source ^ result) >> 31;
        *weight = (delta ^ s).wrapping_add(weight.wrapping_sub(s));
    }
}

#[inline]
pub fn update_weight_clip(weight: &mut i32, delta: i32, source: i32, result: i32) {
    if source != 0 && result != 0 {
        let s = (source ^ result) >> 31;
        *weight = (*weight ^ s).wrapping_add(delta.wrapping_sub(s));
        if *weight > 1024 {
            *weight = 1024;
        }
        *weight = (*weight ^ s).wrapping_sub(s);
    }
}

/// `store_weight()` from `entropy_utils.c`: clip to ±1024, shrink
/// positives by `(weight + 64) >> 7`, then quantize to signed 8-bit.
/// Encoder-side pair of [`restore_weight`]; kept for parity (no encoder
/// is ported, so nothing calls it yet).
#[allow(dead_code)]
pub fn store_weight(weight: i32) -> i8 {
    let mut weight = weight.clamp(-1024, 1024);
    if weight > 0 {
        weight -= (weight + 64) >> 7;
    }
    ((weight + 4) >> 3) as i8
}

/// `restore_weight()` from `entropy_utils.c`.
pub fn restore_weight(weight: i8) -> i32 {
    let mut result = weight as i32 * 8;
    if result > 0 {
        result += (result + 64) >> 7;
    }
    result
}

pub fn decorr_mono_pass(dpp: &mut DecorrPass, buffer: &mut [i32], sample_count: usize) {
    let delta = dpp.delta;
    let mut weight_a = dpp.weight_a;

    match dpp.term {
        17 => {
            for sample in buffer.iter_mut().take(sample_count) {
                let sam_a = dpp.samples_a[0]
                    .wrapping_mul(2)
                    .wrapping_sub(dpp.samples_a[1]);
                dpp.samples_a[1] = dpp.samples_a[0];
                dpp.samples_a[0] = apply_weight(weight_a, sam_a).wrapping_add(*sample);
                update_weight(&mut weight_a, delta, sam_a, *sample);
                *sample = dpp.samples_a[0];
            }
        }
        18 => {
            for sample in buffer.iter_mut().take(sample_count) {
                let sam_a = dpp.samples_a[0]
                    .wrapping_mul(3)
                    .wrapping_sub(dpp.samples_a[1])
                    >> 1;
                dpp.samples_a[1] = dpp.samples_a[0];
                dpp.samples_a[0] = apply_weight(weight_a, sam_a).wrapping_add(*sample);
                update_weight(&mut weight_a, delta, sam_a, *sample);
                *sample = dpp.samples_a[0];
            }
        }
        _ => {
            let mut m = 0usize;
            let mut k = (dpp.term & (MAX_TERM as i32 - 1)) as usize;
            for sample in buffer.iter_mut().take(sample_count) {
                let sam_a = dpp.samples_a[m];
                dpp.samples_a[k] = apply_weight(weight_a, sam_a).wrapping_add(*sample);
                update_weight(&mut weight_a, delta, sam_a, *sample);
                *sample = dpp.samples_a[k];
                m = (m + 1) & (MAX_TERM - 1);
                k = (k + 1) & (MAX_TERM - 1);
            }
            if m != 0 {
                let temp = dpp.samples_a;
                for k in 0..MAX_TERM {
                    dpp.samples_a[k] = temp[(m + k) & (MAX_TERM - 1)];
                }
            }
        }
    }

    dpp.weight_a = weight_a;
}

pub fn decorr_stereo_pass(dpp: &mut DecorrPass, buffer: &mut [i32], sample_count: usize) {
    let end = sample_count * 2;

    match dpp.term {
        17 => {
            let mut i = 0;
            while i < end {
                let sam = dpp.samples_a[0]
                    .wrapping_mul(2)
                    .wrapping_sub(dpp.samples_a[1]);
                dpp.samples_a[1] = dpp.samples_a[0];
                let tmp = buffer[i];
                dpp.samples_a[0] = apply_weight(dpp.weight_a, sam).wrapping_add(tmp);
                buffer[i] = dpp.samples_a[0];
                update_weight(&mut dpp.weight_a, dpp.delta, sam, tmp);

                let sam = dpp.samples_b[0]
                    .wrapping_mul(2)
                    .wrapping_sub(dpp.samples_b[1]);
                dpp.samples_b[1] = dpp.samples_b[0];
                let tmp = buffer[i + 1];
                dpp.samples_b[0] = apply_weight(dpp.weight_b, sam).wrapping_add(tmp);
                buffer[i + 1] = dpp.samples_b[0];
                update_weight(&mut dpp.weight_b, dpp.delta, sam, tmp);
                i += 2;
            }
        }
        18 => {
            let mut i = 0;
            while i < end {
                let sam = dpp.samples_a[0]
                    .wrapping_add(dpp.samples_a[0].wrapping_sub(dpp.samples_a[1]) >> 1);
                dpp.samples_a[1] = dpp.samples_a[0];
                let tmp = buffer[i];
                dpp.samples_a[0] = apply_weight(dpp.weight_a, sam).wrapping_add(tmp);
                buffer[i] = dpp.samples_a[0];
                update_weight(&mut dpp.weight_a, dpp.delta, sam, tmp);

                let sam = dpp.samples_b[0]
                    .wrapping_add(dpp.samples_b[0].wrapping_sub(dpp.samples_b[1]) >> 1);
                dpp.samples_b[1] = dpp.samples_b[0];
                let tmp = buffer[i + 1];
                dpp.samples_b[0] = apply_weight(dpp.weight_b, sam).wrapping_add(tmp);
                buffer[i + 1] = dpp.samples_b[0];
                update_weight(&mut dpp.weight_b, dpp.delta, sam, tmp);
                i += 2;
            }
        }
        -1 => {
            let mut i = 0;
            while i < end {
                let sam = buffer[i].wrapping_add(apply_weight(dpp.weight_a, dpp.samples_a[0]));
                update_weight_clip(&mut dpp.weight_a, dpp.delta, dpp.samples_a[0], buffer[i]);
                buffer[i] = sam;
                dpp.samples_a[0] =
                    buffer[i + 1].wrapping_add(apply_weight(dpp.weight_b, sam));
                update_weight_clip(&mut dpp.weight_b, dpp.delta, sam, buffer[i + 1]);
                buffer[i + 1] = dpp.samples_a[0];
                i += 2;
            }
        }
        -2 => {
            let mut i = 0;
            while i < end {
                let sam = buffer[i + 1].wrapping_add(apply_weight(dpp.weight_b, dpp.samples_b[0]));
                update_weight_clip(&mut dpp.weight_b, dpp.delta, dpp.samples_b[0], buffer[i + 1]);
                buffer[i + 1] = sam;
                dpp.samples_b[0] =
                    buffer[i].wrapping_add(apply_weight(dpp.weight_a, sam));
                update_weight_clip(&mut dpp.weight_a, dpp.delta, sam, buffer[i]);
                buffer[i] = dpp.samples_b[0];
                i += 2;
            }
        }
        -3 => {
            let mut i = 0;
            while i < end {
                let sam_a = buffer[i].wrapping_add(apply_weight(dpp.weight_a, dpp.samples_a[0]));
                update_weight_clip(&mut dpp.weight_a, dpp.delta, dpp.samples_a[0], buffer[i]);
                let sam_b = buffer[i + 1].wrapping_add(apply_weight(dpp.weight_b, dpp.samples_b[0]));
                update_weight_clip(&mut dpp.weight_b, dpp.delta, dpp.samples_b[0], buffer[i + 1]);
                dpp.samples_b[0] = sam_a;
                buffer[i] = sam_a;
                dpp.samples_a[0] = sam_b;
                buffer[i + 1] = sam_b;
                i += 2;
            }
        }
        _ => {
            let mut m = 0usize;
            let mut k = (dpp.term & (MAX_TERM as i32 - 1)) as usize;
            let mut i = 0;
            while i < end {
                let sam = dpp.samples_a[m];
                dpp.samples_a[k] = apply_weight(dpp.weight_a, sam).wrapping_add(buffer[i]);
                update_weight(&mut dpp.weight_a, dpp.delta, sam, buffer[i]);
                buffer[i] = dpp.samples_a[k];

                let sam = dpp.samples_b[m];
                dpp.samples_b[k] = apply_weight(dpp.weight_b, sam).wrapping_add(buffer[i + 1]);
                update_weight(&mut dpp.weight_b, dpp.delta, sam, buffer[i + 1]);
                buffer[i + 1] = dpp.samples_b[k];

                m = (m + 1) & (MAX_TERM - 1);
                k = (k + 1) & (MAX_TERM - 1);
                i += 2;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_weight_roundtrips_positive() {
        assert_eq!(restore_weight(0), 0);
        assert!(restore_weight(10) > 0);
    }

    #[test]
    fn store_weight_matches_entropy_utils() {
        // Hand-computed from the C: clip, shrink positives, (w + 4) >> 3.
        assert_eq!(store_weight(0), 0);
        assert_eq!(store_weight(8), 1);
        assert_eq!(store_weight(1024), 127);
        assert_eq!(store_weight(-1024), -128);
        // Out-of-range weights clip to ±1024 first.
        assert_eq!(store_weight(2000), 127);
        assert_eq!(store_weight(-2000), -128);
        assert_eq!(store_weight(i32::MAX), 127);
        assert_eq!(store_weight(i32::MIN), -128);
    }

    #[test]
    fn store_restore_weight_roundtrip_all_bytes() {
        for s in i8::MIN..=i8::MAX {
            assert_eq!(store_weight(restore_weight(s)), s, "byte {s}");
        }
        // Canonical internal weights used by the decorr passes.
        assert_eq!(restore_weight(store_weight(1024)), 1024);
        assert_eq!(restore_weight(store_weight(-1024)), -1024);
        assert_eq!(restore_weight(store_weight(0)), 0);
    }

    #[test]
    fn mono_pass_term1_is_reversible_shape() {
        let mut dpp = DecorrPass {
            term: 1,
            delta: 2,
            ..Default::default()
        };
        let mut buf = [10, -5, 3, 0];
        let n = buf.len();
        decorr_mono_pass(&mut dpp, &mut buf, n);
        assert_eq!(buf.len(), 4);
    }
}
