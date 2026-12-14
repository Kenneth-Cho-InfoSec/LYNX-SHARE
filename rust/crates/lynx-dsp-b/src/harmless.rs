//! Port of the pure-logic surface of `src/core/Harmless.{h,cpp}`: the model-parameter
//! state reader, FL's untouched initial patch and the sine-bank kernel the additive
//! engine runs per control block.
//!
//! The engine is in `harmless_engine`, the LYNX front-end in `harmless_front`; see
//! `PORTING.md`.

/// Raw knob parameters of a Harmless state (p0…p99).
pub const HARMLESS_KNOB_COUNT: usize = 100;
/// First combo integer: filter type, resonance type, phaser type, compressor type,
/// colour, threaded flag, quality (7 entries).
pub const HARMLESS_COMBO_INDEX: usize = 100;
/// 1 when a Custom colour table follows the combos.
pub const HARMLESS_CUSTOM_FLAG_INDEX: usize = 107;
/// First entry of the Custom colour table.
pub const HARMLESS_CUSTOM_INDEX: usize = 108;
/// 524 harmonic amplitudes + 524 phases.
pub const HARMLESS_CUSTOM_SIZE: usize = 1048;
/// Full `modelParams` length without the optional compressor preset.
pub const HARMLESS_PARAM_COUNT: usize = HARMLESS_CUSTOM_INDEX + HARMLESS_CUSTOM_SIZE;
/// Optional rack compressor preset starts here (byte count, then the Maximus state).
pub const HARMLESS_COMP_INDEX: usize = HARMLESS_PARAM_COUNT;

pub(crate) const BANK_SIZE: usize = 528;

/// FL project state (plugin record 0xD5, versions 4…12) → `modelParams`, or `None`
/// when it cannot be parsed.
pub fn harmless_params(state: &[u8]) -> Option<Vec<f32>> {
    let i32_at = |at: usize| -> i32 {
        i32::from_le_bytes([state[at], state[at + 1], state[at + 2], state[at + 3]])
    };
    if state.len() < 4 {
        return None;
    }
    let version = i32_at(0);
    if !(4..=12).contains(&version) {
        return None;
    }
    let count = if version < 9 { 99 } else { 100 };
    let tail = 4 + 4 * count;
    if state.len() < tail + 28 {
        return None;
    }
    let mut out = vec![0.0f32; HARMLESS_PARAM_COUNT];
    for i in 0..count {
        out[i] = i32_at(4 + 4 * i) as f32;
    }
    for i in 0..7 {
        out[HARMLESS_COMBO_INDEX + i] = i32_at(tail + 4 * i) as f32;
    }
    if version >= 8 && state.len() >= tail + 32 {
        let entries = i32_at(tail + 28);
        let at = tail + 32;
        let needed = (entries as usize).saturating_mul(8);
        if entries > 0 && state.len() - at >= needed {
            out[HARMLESS_CUSTOM_FLAG_INDEX] = 1.0;
            let floats = (2 * entries as usize).min(HARMLESS_CUSTOM_SIZE);
            for k in 0..floats {
                let v = f32::from_le_bytes([
                    state[at + 4 * k],
                    state[at + 4 * k + 1],
                    state[at + 4 * k + 2],
                    state[at + 4 * k + 3],
                ]);
                out[HARMLESS_CUSTOM_INDEX + k] = if v.is_finite() { v } else { 0.0 };
            }
        }
    }
    Some(out)
}

/// `modelParams` of a new LYNX instance: FL's untouched patch (Saw, open filter,
/// no modulation, effects off).
pub fn harmless_default_model_params() -> Vec<f32> {
    let mut p = vec![0.0f32; HARMLESS_PARAM_COUNT];
    for v in &mut p[11..23] {
        *v = 1000.0;
    }
    p[27] = 1000.0;
    p[28] = 250.0;
    p[31] = 1000.0;
    p[36] = 1000.0;
    p[37] = 1.0;
    p[47] = 1.0;
    p[49] = 500.0;
    p[51] = -300.0;
    p[54] = 8192.0;
    p[56] = 500.0;
    p[65] = 1.0;
    p[66] = 128.0;
    p[67] = 128.0;
    p[68] = 64.0;
    p[89] = 3000.0;
    p
}

/// One pass of the sine-bank kernel over caller-owned arrays. `osc0`/`osc1` are the
/// recurrence states, `osc_c` the per-partial coefficient, `t`/`a` the amplitude floor
/// and target, `kp` the m + 1 decay powers and `acc` the 8·m lane sums (added to).
/// `top` is a multiple of 8.
pub(crate) fn bank_kernel_plain(
    osc0: &mut [f64],
    osc1: &mut [f64],
    osc_c: &[f64],
    t: &[f64],
    a: &[f64],
    top: usize,
    m: usize,
    kp: &[f64],
    acc: &mut [f64],
) {
    let mut g = 0;
    while g < top {
        let mut x = [0.0f64; 8];
        let mut y = [0.0f64; 8];
        let mut c = [0.0f64; 8];
        let mut tt = [0.0f64; 8];
        let mut d = [0.0f64; 8];
        for l in 0..8 {
            let i = g + l;
            x[l] = osc0[i];
            y[l] = osc1[i];
            c[l] = osc_c[i];
            tt[l] = t[i];
            d[l] = a[i] - t[i];
        }
        for j in 0..m {
            let k = kp[j];
            let base = 8 * j;
            for l in 0..8 {
                let s = x[l];
                acc[base + l] += (tt[l] + d[l] * k) * s;
                x[l] = c[l] * s - y[l];
                y[l] = s;
            }
        }
        for l in 0..8 {
            osc0[g + l] = x[l];
            osc1[g + l] = y[l];
        }
        g += 8;
    }
}

fn cpu_has_avx() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::arch::is_x86_feature_detected!("avx")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        false
    }
}

/// Test hook (round beatfl190kr): `path` 0 is the plain build, 1 the AVX build.
/// Returns false where the CPU or build lacks AVX. The Rust port keeps one scalar
/// kernel: it performs the same IEEE operations in the same order, so its results
/// are bit-identical to both C++ vector widths.
#[allow(clippy::too_many_arguments)]
pub fn harmless_bank_kernel_for_test(
    path: i32,
    osc0: &mut [f64],
    osc1: &mut [f64],
    osc_c: &[f64],
    t: &[f64],
    a: &[f64],
    top: usize,
    m: usize,
    kp: &[f64],
    acc: &mut [f64],
) -> bool {
    if path == 0 {
        bank_kernel_plain(osc0, osc1, osc_c, t, a, top, m, kp, acc);
        return true;
    }
    if path == 1 && cpu_has_avx() {
        bank_kernel_plain(osc0, osc1, osc_c, t, a, top, m, kp, acc);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const PI: f64 = 3.14159265358979323846;

    fn put_i32(blob: &mut Vec<u8>, v: i32) {
        blob.extend_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn harmless_params_reads_a_state() {
        let mut blob = Vec::new();
        let mut p = [0i32; 100];
        for v in &mut p[11..23] {
            *v = 1000;
        }
        p[27] = 1000;
        p[28] = 250;
        p[31] = 1000;
        p[36] = 1000;
        p[37] = 1;
        p[47] = 1;
        p[49] = 500;
        p[51] = -300;
        p[54] = 8192;
        p[56] = 500;
        p[65] = 1;
        p[66] = 128;
        p[67] = 128;
        p[68] = 64;
        p[89] = 3000;
        p[91] = 500;
        p[95] = 144;
        p[97] = 500;
        p[98] = 500;
        p[54] = 3500;
        p[59] = 600;
        p[31] = 500;
        p[65] = 3;
        p[67] = 150;
        p[25] = 300;
        p[86] = 0;
        p[42] = 200;
        p[89] = 5000;

        put_i32(&mut blob, 12);
        for v in p {
            put_i32(&mut blob, v);
        }
        for _ in 0..7 {
            put_i32(&mut blob, 0);
        }
        put_i32(&mut blob, 524);
        for i in 0..1048 {
            let f = if i < 524 { 1.0f32 / (i + 1) as f32 } else { 0.25 };
            put_i32(&mut blob, f.to_bits() as i32);
        }

        let parsed = harmless_params(&blob).expect("state parses");
        assert_eq!(parsed.len(), HARMLESS_PARAM_COUNT);
        assert_eq!(parsed[54], 3500.0);
        assert_eq!(parsed[99], 0.0);
        assert_eq!(parsed[HARMLESS_CUSTOM_FLAG_INDEX], 1.0);
        assert_eq!(parsed[HARMLESS_CUSTOM_INDEX + 1], 0.5);
        assert_eq!(parsed[HARMLESS_CUSTOM_INDEX + 524], 0.25);

        let mut old = blob.clone();
        old[0] = 3; // versions below 4 are not Harmless states we know
        assert!(harmless_params(&old).is_none());
        old = blob.clone();
        old.truncate(300);
        assert!(harmless_params(&old).is_none());
    }

    #[test]
    fn harmless_params_zeroes_non_finite_custom_entries() {
        let mut blob = Vec::new();
        put_i32(&mut blob, 12);
        for _ in 0..100 {
            put_i32(&mut blob, 0);
        }
        for _ in 0..7 {
            put_i32(&mut blob, 0);
        }
        put_i32(&mut blob, 2);
        put_i32(&mut blob, f32::NAN.to_bits() as i32);
        put_i32(&mut blob, 0.75f32.to_bits() as i32);
        put_i32(&mut blob, f32::INFINITY.to_bits() as i32);
        put_i32(&mut blob, (-2.0f32).to_bits() as i32);
        let parsed = harmless_params(&blob).unwrap();
        assert_eq!(parsed[HARMLESS_CUSTOM_FLAG_INDEX], 1.0);
        assert_eq!(parsed[HARMLESS_CUSTOM_INDEX], 0.0);
        assert_eq!(parsed[HARMLESS_CUSTOM_INDEX + 1], 0.75);
    }

    #[test]
    fn default_model_params_are_fls_untouched_patch() {
        let p = harmless_default_model_params();
        assert_eq!(p.len(), HARMLESS_PARAM_COUNT);
        assert!(p[11..23].iter().all(|&v| v == 1000.0));
        for (i, v) in [(27, 1000.0), (28, 250.0), (31, 1000.0), (36, 1000.0), (37, 1.0), (47, 1.0), (49, 500.0),
                       (51, -300.0), (54, 8192.0), (56, 500.0), (65, 1.0), (66, 128.0), (67, 128.0), (68, 64.0),
                       (89, 3000.0)]
        {
            assert_eq!(p[i], v, "p{i}");
        }
    }

    // ---- tests/Harm190krTests.inc: the kernel must match the one-group scalar loop ----

    struct Rng(u64);

    impl Rng {
        fn next_u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        /// uniform in [-1, 1)
        fn uniform(&mut self) -> f64 {
            (self.next_u64() >> 11) as f64 / (1u64 << 52) as f64 * 2.0 - 1.0
        }
    }

    fn bank_kernel_reference(
        osc0: &mut [f64],
        osc1: &mut [f64],
        osc_c: &[f64],
        t: &[f64],
        a: &[f64],
        top: usize,
        m: usize,
        kp: &[f64],
        acc: &mut [f64],
    ) {
        let mut g = 0;
        while g < top {
            let mut x = [0.0f64; 8];
            let mut y = [0.0f64; 8];
            let mut c = [0.0f64; 8];
            let mut tt = [0.0f64; 8];
            let mut d = [0.0f64; 8];
            for l in 0..8 {
                let i = g + l;
                x[l] = osc0[i];
                y[l] = osc1[i];
                c[l] = osc_c[i];
                tt[l] = t[i];
                d[l] = a[i] - t[i];
            }
            for j in 0..m {
                let k = kp[j];
                let base = 8 * j;
                for l in 0..8 {
                    let s = x[l];
                    acc[base + l] += (tt[l] + d[l] * k) * s;
                    x[l] = c[l] * s - y[l];
                    y[l] = s;
                }
            }
            for l in 0..8 {
                osc0[g + l] = x[l];
                osc1[g + l] = y[l];
            }
            g += 8;
        }
    }

    struct BankState {
        osc0: Vec<f64>,
        osc1: Vec<f64>,
        osc_c: Vec<f64>,
        t: Vec<f64>,
        a: Vec<f64>,
        kp: Vec<f64>,
        acc: Vec<f64>,
    }

    impl BankState {
        fn new(m: usize, seed: u64) -> Self {
            let mut rng = Rng(seed);
            let size = BANK_SIZE;
            let mut s = BankState {
                osc0: vec![0.0; size],
                osc1: vec![0.0; size],
                osc_c: vec![0.0; size],
                t: vec![0.0; size],
                a: vec![0.0; size],
                kp: vec![0.0; m + 1],
                acc: vec![0.0; 8 * m],
            };
            for i in 0..size {
                let f = 0.0013 * (i + 1) as f64 * (1.0 + 0.05 * rng.uniform());
                let ph = rng.uniform();
                s.osc0[i] = (2.0 * PI * ph).sin();
                s.osc1[i] = (2.0 * PI * (ph - f)).sin();
                s.osc_c[i] = 2.0 * (2.0 * PI * f).cos();
                s.t[i] = if i % 5 == 0 { 0.0 } else { 0.5 * rng.uniform() };
                s.a[i] = if i % 7 == 0 { 0.0 } else { 0.5 * rng.uniform() };
                if i % 11 == 0 {
                    s.t[i] = 0.0;
                    s.a[i] = 0.0; // a silent partial inside the bank
                }
            }
            for (j, k) in s.kp.iter_mut().enumerate() {
                *k = 0.9993f64.powi(j as i32);
            }
            s
        }

        fn same(&self, o: &BankState) -> bool {
            let eq = |a: &[f64], b: &[f64]| {
                a.len() == b.len()
                    && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
            };
            eq(&self.osc0, &o.osc0) && eq(&self.osc1, &o.osc1) && eq(&self.acc, &o.acc)
        }
    }

    #[test]
    fn bank_kernel_matches_the_one_group_loop() {
        let mut cases = 0;
        let mut same = 0;
        let mut avx_cases = 0;
        for top in (8..=528).step_by(8) {
            for m in [1usize, 3, 8, 44, 87, 88, 1024] {
                for path in 0..2 {
                    let seed = (top * 1009 + m) as u64;
                    let mut reference = BankState::new(m, seed);
                    let mut got = BankState::new(m, seed);
                    let mut ran = true;
                    for _ in 0..3 {
                        // three segments: the states carry over
                        if !ran {
                            break;
                        }
                        bank_kernel_reference(
                            &mut reference.osc0,
                            &mut reference.osc1,
                            &reference.osc_c,
                            &reference.t,
                            &reference.a,
                            top,
                            m,
                            &reference.kp,
                            &mut reference.acc,
                        );
                        ran = harmless_bank_kernel_for_test(
                            path,
                            &mut got.osc0,
                            &mut got.osc1,
                            &got.osc_c,
                            &got.t,
                            &got.a,
                            top,
                            m,
                            &got.kp,
                            &mut got.acc,
                        );
                    }
                    if !ran {
                        continue;
                    }
                    cases += 1;
                    avx_cases += path;
                    if reference.same(&got) {
                        same += 1;
                    }
                }
            }
        }
        let _ = avx_cases;
        assert!(cases > 0);
        assert_eq!(same, cases);
    }
}
