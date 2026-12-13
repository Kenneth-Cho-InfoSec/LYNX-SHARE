//! Port of `src/core/physmod/ModalBank.h` and `ModalBank.cpp`.
//!
//! LYNX Model's modal core: a bank of damped modes, each a rotating phasor
//! z <- p z (+ d f), |p| < 1, whose imaginary part is the mode's output.
//! Structure of arrays, 8 modes per lane group.
//!
//! The C++ runs this with SSE (or AVX where available). Both paths do the same IEEE
//! operations in the same order per mode (no FMA, a fixed lane-sum order), so they
//! render the same bits; the scalar per-lane loop here is that baseline path.
//! Runtime CPU dispatch is not part of the port: `run_modes` is the baseline.

pub const MAX_MODES: usize = 48; // per voice: six groups of eight
pub const LANE_GROUP: usize = 8;
pub const MAX_BLOCK: usize = 256; // samples per runModes call

#[derive(Clone, Copy, Debug)]
pub struct ModalBank {
    pub re: [f32; MAX_MODES], // the state (z)
    pub im: [f32; MAX_MODES],
    pub pr: [f32; MAX_MODES], // the pole p = r e^(i w)
    pub pi: [f32; MAX_MODES],
    pub drive: [f32; MAX_MODES], // the force's gain into Re z
    pub groups: i32,             // groups of 8 modes in use (unused lanes have p = 0, drive = 0)
}

impl Default for ModalBank {
    fn default() -> Self {
        Self {
            re: [0.0; MAX_MODES],
            im: [0.0; MAX_MODES],
            pr: [0.0; MAX_MODES],
            pi: [0.0; MAX_MODES],
            drive: [0.0; MAX_MODES],
            groups: 0,
        }
    }
}

// one group of 8 modes over n samples: the per-lane outputs added into lanes[i * 8 + lane]
// (first = store)
fn group(b: &mut ModalBank, g: usize, force: Option<&[f32]>, lanes: &mut [f32], n: usize, first: bool) {
    let o = g * LANE_GROUP;
    for i in 0..n {
        for lane in 0..LANE_GROUP {
            let k = o + lane;
            let nr = b.re[k] * b.pr[k] - b.im[k] * b.pi[k];
            let ni = b.re[k] * b.pi[k] + b.im[k] * b.pr[k];
            b.re[k] = match force {
                Some(f) => nr + b.drive[k] * f[i],
                None => nr,
            };
            b.im[k] = ni;
            let l = i * LANE_GROUP + lane;
            if first {
                lanes[l] = ni;
            } else {
                lanes[l] += ni;
            }
        }
    }
}

// the 8 lanes of each sample summed in a fixed order: s = lanes 0-3 + lanes 4-7, then (s0 + s2) + (s1 + s3)
fn sum_lanes(lanes: &[f32], out: &mut [f32], n: usize) {
    for i in 0..n {
        let l = &lanes[i * LANE_GROUP..i * LANE_GROUP + LANE_GROUP];
        let s0 = l[0] + l[4];
        let s1 = l[1] + l[5];
        let s2 = l[2] + l[6];
        let s3 = l[3] + l[7];
        out[i] += (s0 + s2) + (s1 + s3);
    }
}

fn run(b: &mut ModalBank, force: Option<&[f32]>, out: &mut [f32], n: usize) {
    if b.groups <= 0 || n <= 0 {
        return;
    }
    let mut lanes = vec![0.0f32; n * LANE_GROUP];
    for g in 0..b.groups as usize {
        group(b, g, force, &mut lanes, n, g == 0);
    }
    sum_lanes(&lanes, out, n);
}

/// Adds the modes' summed output (sum of Im z after each step) to out[0..n), n <= MAX_BLOCK.
/// With `force` (n values) each mode is driven: z <- p z + drive * force[i].
pub fn run_modes(bank: &mut ModalBank, force: Option<&[f32]>, out: &mut [f32], n: usize) {
    run(bank, force, out, n);
}

/// The same on the portable path only (tests: both paths must give the same bits).
pub fn run_modes_baseline(bank: &mut ModalBank, force: Option<&[f32]>, out: &mut [f32], n: usize) {
    run(bank, force, out, n);
}

/// Whether run_modes takes the AVX path on this CPU. The port has no runtime dispatch.
pub fn modes_use_avx() -> bool {
    false
}

/// The bank's energy (sum of |z|^2), in a fixed order.
pub fn modal_energy(bank: &ModalBank) -> f32 {
    let mut e = 0.0f32;
    for k in 0..(bank.groups.max(0) as usize) * LANE_GROUP {
        e += bank.re[k] * bank.re[k] + bank.im[k] * bank.im[k];
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank() -> ModalBank {
        let mut b = ModalBank::default();
        b.groups = 3;
        for k in 0..24 {
            let w = 0.05 + 0.01 * k as f32;
            b.pr[k] = 0.999 * w.cos();
            b.pi[k] = 0.999 * w.sin();
            b.drive[k] = 0.001 * (k as f32 + 1.0);
            b.re[k] = 0.5;
            b.im[k] = -0.25;
        }
        b
    }

    #[test]
    fn baseline_and_run_modes_are_the_same_bits() {
        let mut a = bank();
        let mut b = bank();
        let force: Vec<f32> = (0..64).map(|i| ((i as f32) * 0.3).sin()).collect();
        let mut oa = vec![0.0f32; 64];
        let mut ob = vec![0.0f32; 64];
        run_modes_baseline(&mut a, Some(&force), &mut oa, 64);
        run_modes(&mut b, Some(&force), &mut ob, 64);
        assert_eq!(oa, ob);
        assert_eq!(a.re, b.re);
        assert_eq!(a.im, b.im);
    }

    #[test]
    fn undriven_matches_driven_with_zero_force() {
        let mut a = bank();
        let mut b = bank();
        let force = vec![0.0f32; 32];
        let mut oa = vec![0.0f32; 32];
        let mut ob = vec![0.0f32; 32];
        run_modes(&mut a, None, &mut oa, 32);
        run_modes(&mut b, Some(&force), &mut ob, 32);
        assert_eq!(oa, ob);
    }

    #[test]
    fn drive_adds_energy_and_free_decay_removes_it() {
        let mut driven = bank();
        let mut free = bank();
        let force = vec![1.0f32; 128];
        let mut out = vec![0.0f32; 128];
        let mut out2 = vec![0.0f32; 128];
        run_modes(&mut driven, Some(&force), &mut out, 128);
        run_modes(&mut free, None, &mut out2, 128);
        assert!(modal_energy(&driven) > modal_energy(&free));
        // free decay: poles inside the unit circle -> energy shrinks
        assert!(modal_energy(&free) < modal_energy(&bank()));
    }

    #[test]
    fn no_groups_is_a_noop() {
        let mut b = ModalBank::default();
        let mut out = [1.5f32; 8];
        run_modes(&mut b, None, &mut out, 8);
        assert_eq!(out, [1.5f32; 8]);
    }
}
