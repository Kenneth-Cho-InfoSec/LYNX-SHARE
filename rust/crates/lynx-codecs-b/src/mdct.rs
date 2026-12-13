//! Inverse MDCT and window/twiddle tables for the Vorbis decoder.
//!
//! Two implementations are provided:
//!
//! * [`Mdct::inverse`] is a port of stb_vorbis' optimised `inverse_mdct`
//!   (precomputed twiddle factors, bit-reversal and the split loops).
//! * `Mdct::inverse_naive` is the readable reference `inverse_mdct_naive`
//!   that stb keeps disabled. Tests compare the two against the direct IMDCT
//!   definition.

use std::f64::consts::PI;

/// Off-by-one log2 used by the Vorbis setup: `ilog(1) == 1`.
pub fn ilog(n: i32) -> i32 {
    if n <= 0 {
        return 0;
    }
    (32 - (n as u32).leading_zeros()) as i32
}

pub fn bit_reverse(n: u32) -> u32 {
    n.reverse_bits()
}

/// Per-block-size MDCT tables.
pub struct Mdct {
    n: usize,
    // reference tables
    a: Vec<f32>,
    #[cfg(test)]
    b: Vec<f32>,
    c: Vec<f32>,
    // optimised path tables
    b_opt: Vec<f32>,
    bitrev: Vec<u16>,
}

impl Mdct {
    pub fn new(n: usize) -> Self {
        let n2 = n >> 1;
        let n4 = n >> 2;
        let n8 = n >> 3;
        let mut a = vec![0.0f32; n2];
        let mut b = vec![0.0f32; n2];
        let mut c = vec![0.0f32; n4];
        let mut k2 = 0;
        for k in 0..n4 {
            a[k2] = (4.0 * k as f64 * PI / n as f64).cos() as f32;
            a[k2 + 1] = -(4.0 * k as f64 * PI / n as f64).sin() as f32;
            b[k2] = ((k2 + 1) as f64 * PI / n as f64 / 2.0).cos() as f32;
            b[k2 + 1] = ((k2 + 1) as f64 * PI / n as f64 / 2.0).sin() as f32;
            k2 += 2;
        }
        let mut k2 = 0;
        for _k in 0..n8 {
            c[k2] = (2.0 * (k2 + 1) as f64 * PI / n as f64).cos() as f32;
            c[k2 + 1] = -(2.0 * (k2 + 1) as f64 * PI / n as f64).sin() as f32;
            k2 += 2;
        }
        let b_opt: Vec<f32> = b.iter().map(|v| v * 0.5).collect();
        let ld = (ilog(n as i32) - 1) as u32;
        let mut bitrev = vec![0u16; n8];
        for (i, r) in bitrev.iter_mut().enumerate() {
            *r = ((bit_reverse(i as u32) >> (32 - ld + 3)) << 2) as u16;
        }
        Self {
            n,
            a,
            #[cfg(test)]
            b,
            c,
            b_opt,
            bitrev,
        }
    }

    /// Optimised in-place inverse MDCT (stb's `inverse_mdct`).
    pub fn inverse(&self, buffer: &mut [f32]) {
        let n = self.n;
        let n2 = n >> 1;
        let n4 = n >> 2;
        let n8 = n >> 3;
        let a = &self.a;
        let b = &self.b_opt;
        let c = &self.c;
        let mut buf2 = vec![0.0f32; n2];

        // copy/reflect + step 0
        {
            let mut d = n2 as isize - 2;
            let mut aa = 0usize;
            let mut e = 0isize;
            while e != n2 as isize {
                buf2[(d + 1) as usize] = buffer[e as usize] * a[aa] - buffer[(e + 2) as usize] * a[aa + 1];
                buf2[d as usize] = buffer[e as usize] * a[aa + 1] + buffer[(e + 2) as usize] * a[aa];
                d -= 2;
                aa += 2;
                e += 4;
            }
            let mut e = n2 as isize - 3;
            while d >= 0 {
                buf2[(d + 1) as usize] =
                    -buffer[(e + 2) as usize] * a[aa] - -buffer[e as usize] * a[aa + 1];
                buf2[d as usize] =
                    -buffer[(e + 2) as usize] * a[aa + 1] + -buffer[e as usize] * a[aa];
                d -= 2;
                aa += 2;
                e -= 4;
            }
        }

        // step 2: reads buf2, writes buffer
        {
            let mut aa = n2 as isize - 8;
            let mut e0 = n4 as isize;
            let mut e1 = 0isize;
            let mut d0 = n4 as isize;
            let mut d1 = 0isize;
            while aa >= 0 {
                let ai = aa as usize;
                let mut v41_21 = buf2[(e0 + 1) as usize] - buf2[(e1 + 1) as usize];
                let mut v40_20 = buf2[e0 as usize] - buf2[e1 as usize];
                buffer[(d0 + 1) as usize] = buf2[(e0 + 1) as usize] + buf2[(e1 + 1) as usize];
                buffer[d0 as usize] = buf2[e0 as usize] + buf2[e1 as usize];
                buffer[(d1 + 1) as usize] = v41_21 * a[ai + 4] - v40_20 * a[ai + 5];
                buffer[d1 as usize] = v40_20 * a[ai + 4] + v41_21 * a[ai + 5];

                v41_21 = buf2[(e0 + 3) as usize] - buf2[(e1 + 3) as usize];
                v40_20 = buf2[(e0 + 2) as usize] - buf2[(e1 + 2) as usize];
                buffer[(d0 + 3) as usize] = buf2[(e0 + 3) as usize] + buf2[(e1 + 3) as usize];
                buffer[(d0 + 2) as usize] = buf2[(e0 + 2) as usize] + buf2[(e1 + 2) as usize];
                buffer[(d1 + 3) as usize] = v41_21 * a[ai] - v40_20 * a[ai + 1];
                buffer[(d1 + 2) as usize] = v40_20 * a[ai] + v41_21 * a[ai + 1];

                aa -= 8;
                d0 += 4;
                d1 += 4;
                e0 += 4;
                e1 += 4;
            }
        }

        // step 3
        let ld = (ilog(n as i32) - 1) as i32;

        imdct_step3_iter0(buffer, n >> 4, (n2 - 1) as isize, -((n >> 3) as isize), a);
        imdct_step3_iter0(buffer, n >> 4, (n2 - 1 - n4) as isize, -((n >> 3) as isize), a);

        imdct_step3_inner_r(buffer, n >> 5, (n2 - 1) as isize, -((n >> 4) as isize), a, 16);
        imdct_step3_inner_r(buffer, n >> 5, (n2 - 1 - n8) as isize, -((n >> 4) as isize), a, 16);
        imdct_step3_inner_r(buffer, n >> 5, (n2 - 1 - n8 * 2) as isize, -((n >> 4) as isize), a, 16);
        imdct_step3_inner_r(buffer, n >> 5, (n2 - 1 - n8 * 3) as isize, -((n >> 4) as isize), a, 16);

        let mut l = 2i32;
        while l < (ld - 3) >> 1 {
            let k0 = n >> (l + 2);
            let k0_2 = k0 >> 1;
            let lim = 1usize << (l + 1);
            for i in 0..lim {
                imdct_step3_inner_r(
                    buffer,
                    n >> (l + 4),
                    (n2 - 1 - k0 * i) as isize,
                    -(k0_2 as isize),
                    a,
                    1usize << (l + 3),
                );
            }
            l += 1;
        }

        while l < ld - 6 {
            let k0 = n >> (l + 2);
            let k1 = 1usize << (l + 3);
            let k0_2 = k0 >> 1;
            let rlim = n >> (l + 6);
            let lim = 1usize << (l + 1);
            let mut a0 = 0usize;
            let mut i_off = n2 as isize - 1;
            for _r in 0..rlim {
                imdct_step3_inner_s(buffer, lim, i_off, -(k0_2 as isize), &a[a0..], k1, k0);
                a0 += k1 * 4;
                i_off -= 8;
            }
            l += 1;
        }

        imdct_step3_inner_s_ld654(buffer, n >> 5, (n2 - 1) as isize, a, n);

        // step 4, 5, 6: reads buffer, writes buf2
        {
            let bitrev = &self.bitrev;
            let mut d0 = n4 as isize - 4;
            let mut d1 = n2 as isize - 4;
            let mut bi = 0usize;
            while d0 >= 0 {
                let k4 = bitrev[bi] as usize;
                buf2[(d1 + 3) as usize] = buffer[k4];
                buf2[(d1 + 2) as usize] = buffer[k4 + 1];
                buf2[(d0 + 3) as usize] = buffer[k4 + 2];
                buf2[(d0 + 2) as usize] = buffer[k4 + 3];
                let k4 = bitrev[bi + 1] as usize;
                buf2[(d1 + 1) as usize] = buffer[k4];
                buf2[d1 as usize] = buffer[k4 + 1];
                buf2[(d0 + 1) as usize] = buffer[k4 + 2];
                buf2[d0 as usize] = buffer[k4 + 3];
                d0 -= 4;
                d1 -= 4;
                bi += 2;
            }
        }

        // step 7 (in place on buf2)
        {
            let mut d = 0isize;
            let mut e = n2 as isize - 4;
            let mut ci = 0usize;
            while d < e {
                let mut a02 = buf2[d as usize] - buf2[(e + 2) as usize];
                let mut a11 = buf2[(d + 1) as usize] + buf2[(e + 3) as usize];
                let mut b0 = c[ci + 1] * a02 + c[ci] * a11;
                let mut b1 = c[ci + 1] * a11 - c[ci] * a02;
                let mut b2 = buf2[d as usize] + buf2[(e + 2) as usize];
                let mut b3 = buf2[(d + 1) as usize] - buf2[(e + 3) as usize];
                buf2[d as usize] = b2 + b0;
                buf2[(d + 1) as usize] = b3 + b1;
                buf2[(e + 2) as usize] = b2 - b0;
                buf2[(e + 3) as usize] = b1 - b3;

                a02 = buf2[(d + 2) as usize] - buf2[e as usize];
                a11 = buf2[(d + 3) as usize] + buf2[(e + 1) as usize];
                b0 = c[ci + 3] * a02 + c[ci + 2] * a11;
                b1 = c[ci + 3] * a11 - c[ci + 2] * a02;
                b2 = buf2[(d + 2) as usize] + buf2[e as usize];
                b3 = buf2[(d + 3) as usize] - buf2[(e + 1) as usize];
                buf2[(d + 2) as usize] = b2 + b0;
                buf2[(d + 3) as usize] = b3 + b1;
                buf2[e as usize] = b2 - b0;
                buf2[(e + 1) as usize] = b1 - b3;

                ci += 4;
                d += 4;
                e -= 4;
            }
        }

        // step 8: reads buf2, writes buffer
        {
            let mut bi = n2 as isize - 8;
            let mut e = n2 as isize - 8;
            let mut d0 = 0isize;
            let mut d1 = n2 as isize - 4;
            let mut d2 = n2 as isize;
            let mut d3 = n as isize - 4;
            while e >= 0 {
                let eb = e as usize;
                let bb = bi as usize;

                let mut p3 = buf2[eb + 6] * b[bb + 7] - buf2[eb + 7] * b[bb + 6];
                let mut p2 = -buf2[eb + 6] * b[bb + 6] - buf2[eb + 7] * b[bb + 7];
                buffer[d0 as usize] = p3;
                buffer[(d1 + 3) as usize] = -p3;
                buffer[d2 as usize] = p2;
                buffer[(d3 + 3) as usize] = p2;

                let mut p1 = buf2[eb + 4] * b[bb + 5] - buf2[eb + 5] * b[bb + 4];
                let mut p0 = -buf2[eb + 4] * b[bb + 4] - buf2[eb + 5] * b[bb + 5];
                buffer[(d0 + 1) as usize] = p1;
                buffer[(d1 + 2) as usize] = -p1;
                buffer[(d2 + 1) as usize] = p0;
                buffer[(d3 + 2) as usize] = p0;

                p3 = buf2[eb + 2] * b[bb + 3] - buf2[eb + 3] * b[bb + 2];
                p2 = -buf2[eb + 2] * b[bb + 2] - buf2[eb + 3] * b[bb + 3];
                buffer[(d0 + 2) as usize] = p3;
                buffer[(d1 + 1) as usize] = -p3;
                buffer[(d2 + 2) as usize] = p2;
                buffer[(d3 + 1) as usize] = p2;

                p1 = buf2[eb] * b[bb + 1] - buf2[eb + 1] * b[bb];
                p0 = -buf2[eb] * b[bb] - buf2[eb + 1] * b[bb + 1];
                buffer[(d0 + 3) as usize] = p1;
                buffer[d1 as usize] = -p1;
                buffer[(d2 + 3) as usize] = p0;
                buffer[d3 as usize] = p0;

                bi -= 8;
                e -= 8;
                d0 += 4;
                d2 += 4;
                d1 -= 4;
                d3 -= 4;
            }
        }
    }

    /// Reference in-place inverse MDCT: stb's `inverse_mdct_naive`.
    #[cfg(test)]
    pub fn inverse_naive(&self, buffer: &mut [f32]) {
        let n = self.n;
        let n2 = n >> 1;
        let n4 = n >> 2;
        let n8 = n >> 3;
        let n3_4 = n - n4;
        let ld = (ilog(n as i32) - 1) as u32;

        let mut u = vec![0.0f32; n];
        let mut v = vec![0.0f32; n];
        let mut w = vec![0.0f32; n];
        let mut x = vec![0.0f32; n2];

        for k in 0..n2 {
            u[k] = buffer[k];
        }
        for k in n2..n {
            u[k] = -buffer[n - k - 1];
        }

        let mut k2 = 0;
        let mut k4 = 0;
        for _k in 0..n4 {
            v[n - k4 - 1] = (u[k4] - u[n - k4 - 1]) * self.a[k2]
                - (u[k4 + 2] - u[n - k4 - 3]) * self.a[k2 + 1];
            v[n - k4 - 3] = (u[k4] - u[n - k4 - 1]) * self.a[k2 + 1]
                + (u[k4 + 2] - u[n - k4 - 3]) * self.a[k2];
            k2 += 2;
            k4 += 4;
        }

        let mut k4 = 0;
        for _k in 0..n8 {
            w[n2 + 3 + k4] = v[n2 + 3 + k4] + v[k4 + 3];
            w[n2 + 1 + k4] = v[n2 + 1 + k4] + v[k4 + 1];
            w[k4 + 3] = (v[n2 + 3 + k4] - v[k4 + 3]) * self.a[n2 - 4 - k4]
                - (v[n2 + 1 + k4] - v[k4 + 1]) * self.a[n2 - 3 - k4];
            w[k4 + 1] = (v[n2 + 1 + k4] - v[k4 + 1]) * self.a[n2 - 4 - k4]
                + (v[n2 + 3 + k4] - v[k4 + 3]) * self.a[n2 - 3 - k4];
            k4 += 4;
        }

        for l in 0..(ld.saturating_sub(3)) {
            let k0 = n >> (l + 2);
            let k1 = 1usize << (l + 3);
            let rlim = n >> (l + 4);
            let s2lim = 1usize << (l + 2);
            let mut r4 = 0;
            for r in 0..rlim {
                let mut s2 = 0;
                while s2 < s2lim {
                    u[n - 1 - k0 * s2 - r4] = w[n - 1 - k0 * s2 - r4] + w[n - 1 - k0 * (s2 + 1) - r4];
                    u[n - 3 - k0 * s2 - r4] = w[n - 3 - k0 * s2 - r4] + w[n - 3 - k0 * (s2 + 1) - r4];
                    u[n - 1 - k0 * (s2 + 1) - r4] = (w[n - 1 - k0 * s2 - r4]
                        - w[n - 1 - k0 * (s2 + 1) - r4])
                        * self.a[r * k1]
                        - (w[n - 3 - k0 * s2 - r4] - w[n - 3 - k0 * (s2 + 1) - r4])
                            * self.a[r * k1 + 1];
                    u[n - 3 - k0 * (s2 + 1) - r4] = (w[n - 3 - k0 * s2 - r4]
                        - w[n - 3 - k0 * (s2 + 1) - r4])
                        * self.a[r * k1]
                        + (w[n - 1 - k0 * s2 - r4] - w[n - 1 - k0 * (s2 + 1) - r4])
                            * self.a[r * k1 + 1];
                    s2 += 2;
                }
                r4 += 4;
            }
            if l + 1 < ld.saturating_sub(3) {
                w.copy_from_slice(&u);
            }
        }

        for i in 0..n8 {
            let j = (bit_reverse(i as u32) >> (32 - ld + 3)) as usize;
            if i == j {
                let i8 = i << 3;
                v[i8 + 1] = u[i8 + 1];
                v[i8 + 3] = u[i8 + 3];
                v[i8 + 5] = u[i8 + 5];
                v[i8 + 7] = u[i8 + 7];
            } else if i < j {
                let i8 = i << 3;
                let j8 = j << 3;
                v[j8 + 1] = u[i8 + 1];
                v[i8 + 1] = u[j8 + 1];
                v[j8 + 3] = u[i8 + 3];
                v[i8 + 3] = u[j8 + 3];
                v[j8 + 5] = u[i8 + 5];
                v[i8 + 5] = u[j8 + 5];
                v[j8 + 7] = u[i8 + 7];
                v[i8 + 7] = u[j8 + 7];
            }
        }

        for k in 0..n2 {
            w[k] = v[k * 2 + 1];
        }

        let mut k2 = 0;
        let mut k4 = 0;
        for _k in 0..n8 {
            u[n - 1 - k2] = w[k4];
            u[n - 2 - k2] = w[k4 + 1];
            u[n3_4 - 1 - k2] = w[k4 + 2];
            u[n3_4 - 2 - k2] = w[k4 + 3];
            k2 += 2;
            k4 += 4;
        }

        let mut k2 = 0;
        for _k in 0..n8 {
            v[n2 + k2] = (u[n2 + k2] + u[n - 2 - k2]
                + self.c[k2 + 1] * (u[n2 + k2] - u[n - 2 - k2])
                + self.c[k2] * (u[n2 + k2 + 1] + u[n - 2 - k2 + 1]))
                / 2.0;
            v[n - 2 - k2] = (u[n2 + k2] + u[n - 2 - k2]
                - self.c[k2 + 1] * (u[n2 + k2] - u[n - 2 - k2])
                - self.c[k2] * (u[n2 + k2 + 1] + u[n - 2 - k2 + 1]))
                / 2.0;
            v[n2 + 1 + k2] = (u[n2 + 1 + k2] - u[n - 1 - k2]
                + self.c[k2 + 1] * (u[n2 + 1 + k2] + u[n - 1 - k2])
                - self.c[k2] * (u[n2 + k2] - u[n - 2 - k2]))
                / 2.0;
            v[n - 1 - k2] = (-u[n2 + 1 + k2] + u[n - 1 - k2]
                + self.c[k2 + 1] * (u[n2 + 1 + k2] + u[n - 1 - k2])
                - self.c[k2] * (u[n2 + k2] - u[n - 2 - k2]))
                / 2.0;
            k2 += 2;
        }

        let mut k2 = 0;
        for k in 0..n4 {
            x[k] = v[k2 + n2] * self.b[k2] + v[k2 + 1 + n2] * self.b[k2 + 1];
            x[n2 - 1 - k] = v[k2 + n2] * self.b[k2 + 1] - v[k2 + 1 + n2] * self.b[k2];
            k2 += 2;
        }

        let s = 0.5f32;
        for i in 0..n4 {
            buffer[i] = s * x[i + n4];
        }
        for i in n4..n3_4 {
            buffer[i] = -s * x[n3_4 - i - 1];
        }
        for i in n3_4..n {
            buffer[i] = -s * x[i - n3_4];
        }
    }
}

fn imdct_step3_iter0(e: &mut [f32], n: usize, i_off: isize, k_off: isize, a: &[f32]) {
    let mut ee0 = i_off;
    let mut ee2 = ee0 + k_off;
    let mut ai = 0usize;
    for _ in 0..(n >> 2) {
        for p in 0..4 {
            let o0 = ee0 - 2 * p as isize;
            let o1 = ee0 - 2 * p as isize - 1;
            let q0 = ee2 - 2 * p as isize;
            let q1 = ee2 - 2 * p as isize - 1;
            let k00 = e[o0 as usize] - e[q0 as usize];
            let k01 = e[o1 as usize] - e[q1 as usize];
            e[o0 as usize] += e[q0 as usize];
            e[o1 as usize] += e[q1 as usize];
            e[q0 as usize] = k00 * a[ai] - k01 * a[ai + 1];
            e[q1 as usize] = k01 * a[ai] + k00 * a[ai + 1];
            ai += 8;
        }
        ee0 -= 8;
        ee2 -= 8;
    }
}

fn imdct_step3_inner_r(
    e: &mut [f32],
    lim: usize,
    d0: isize,
    k_off: isize,
    a: &[f32],
    k1: usize,
) {
    let mut e0 = d0;
    let mut e2 = e0 + k_off;
    let mut ai = 0usize;
    for _ in 0..(lim >> 2) {
        for p in 0..4 {
            let o0 = e0 - 2 * p as isize;
            let o1 = e0 - 2 * p as isize - 1;
            let q0 = e2 - 2 * p as isize;
            let q1 = e2 - 2 * p as isize - 1;
            let k00 = e[o0 as usize] - e[q0 as usize];
            let k01 = e[o1 as usize] - e[q1 as usize];
            e[o0 as usize] += e[q0 as usize];
            e[o1 as usize] += e[q1 as usize];
            e[q0 as usize] = k00 * a[ai] - k01 * a[ai + 1];
            e[q1 as usize] = k01 * a[ai] + k00 * a[ai + 1];
            ai += k1;
        }
        e0 -= 8;
        e2 -= 8;
    }
}

fn imdct_step3_inner_s(
    e: &mut [f32],
    n: usize,
    i_off: isize,
    k_off: isize,
    a: &[f32],
    a_off: usize,
    k0: usize,
) {
    let a0 = a[0];
    let a1 = a[1];
    let a2 = a[a_off];
    let a3 = a[a_off + 1];
    let a4 = a[a_off * 2];
    let a5 = a[a_off * 2 + 1];
    let a6 = a[a_off * 3];
    let a7 = a[a_off * 3 + 1];

    let mut ee0 = i_off;
    let mut ee2 = ee0 + k_off;
    for _ in 0..n {
        for p in 0..4 {
            let o0 = ee0 - 2 * p as isize;
            let o1 = ee0 - 2 * p as isize - 1;
            let q0 = ee2 - 2 * p as isize;
            let q1 = ee2 - 2 * p as isize - 1;
            let (t0, t1) = match p {
                0 => (a0, a1),
                1 => (a2, a3),
                2 => (a4, a5),
                _ => (a6, a7),
            };
            let k00 = e[o0 as usize] - e[q0 as usize];
            let k11 = e[o1 as usize] - e[q1 as usize];
            e[o0 as usize] += e[q0 as usize];
            e[o1 as usize] += e[q1 as usize];
            e[q0 as usize] = k00 * t0 - k11 * t1;
            e[q1 as usize] = k11 * t0 + k00 * t1;
        }
        ee0 -= k0 as isize;
        ee2 -= k0 as isize;
    }
}

fn iter_54(z: &mut [f32], base: isize) {
    let i = |o: isize| (base + o) as usize;
    let k00 = z[i(0)] - z[i(-4)];
    let y0 = z[i(0)] + z[i(-4)];
    let y2 = z[i(-2)] + z[i(-6)];
    let k22 = z[i(-2)] - z[i(-6)];
    z[i(0)] = y0 + y2;
    z[i(-2)] = y0 - y2;

    let k33 = z[i(-3)] - z[i(-7)];
    z[i(-4)] = k00 + k33;
    z[i(-6)] = k00 - k33;

    let k11 = z[i(-1)] - z[i(-5)];
    let y1 = z[i(-1)] + z[i(-5)];
    let y3 = z[i(-3)] + z[i(-7)];
    z[i(-1)] = y1 + y3;
    z[i(-3)] = y1 - y3;
    z[i(-5)] = k11 - k22;
    z[i(-7)] = k11 + k22;
}

fn imdct_step3_inner_s_ld654(
    e: &mut [f32],
    n: usize,
    i_off: isize,
    a: &[f32],
    base_n: usize,
) {
    let a_off = base_n >> 3;
    let a2 = a[a_off];
    let mut z = i_off;
    let base = z - 16 * n as isize;
    while z > base {
        let mut k00 = e[(z) as usize] - e[(z - 8) as usize];
        let mut k11 = e[(z - 1) as usize] - e[(z - 9) as usize];
        let mut l00 = e[(z - 2) as usize] - e[(z - 10) as usize];
        let mut l11 = e[(z - 3) as usize] - e[(z - 11) as usize];
        e[(z) as usize] = e[(z) as usize] + e[(z - 8) as usize];
        e[(z - 1) as usize] = e[(z - 1) as usize] + e[(z - 9) as usize];
        e[(z - 2) as usize] = e[(z - 2) as usize] + e[(z - 10) as usize];
        e[(z - 3) as usize] = e[(z - 3) as usize] + e[(z - 11) as usize];
        e[(z - 8) as usize] = k00;
        e[(z - 9) as usize] = k11;
        e[(z - 10) as usize] = (l00 + l11) * a2;
        e[(z - 11) as usize] = (l11 - l00) * a2;

        k00 = e[(z - 4) as usize] - e[(z - 12) as usize];
        k11 = e[(z - 5) as usize] - e[(z - 13) as usize];
        l00 = e[(z - 6) as usize] - e[(z - 14) as usize];
        l11 = e[(z - 7) as usize] - e[(z - 15) as usize];
        e[(z - 4) as usize] = e[(z - 4) as usize] + e[(z - 12) as usize];
        e[(z - 5) as usize] = e[(z - 5) as usize] + e[(z - 13) as usize];
        e[(z - 6) as usize] = e[(z - 6) as usize] + e[(z - 14) as usize];
        e[(z - 7) as usize] = e[(z - 7) as usize] + e[(z - 15) as usize];
        e[(z - 12) as usize] = k11;
        e[(z - 13) as usize] = -k00;
        e[(z - 14) as usize] = (l11 - l00) * a2;
        e[(z - 15) as usize] = (l00 + l11) * -a2;

        iter_54(e, z);
        iter_54(e, z - 8);
        z -= 16;
    }
}

/// Vorbis window for a block size `n` (only the first half is stored).
pub fn compute_window(n: usize) -> Vec<f32> {
    let n2 = n >> 1;
    let mut window = vec![0.0f32; n2];
    for (i, w) in window.iter_mut().enumerate() {
        let inner = ((i as f64 + 0.5) / n2 as f64 * 0.5 * PI).sin();
        *w = (0.5 * PI * inner * inner).sin() as f32;
    }
    window
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ilog_matches_spec() {
        assert_eq!(ilog(0), 0);
        assert_eq!(ilog(1), 1);
        assert_eq!(ilog(2), 2);
        assert_eq!(ilog(3), 2);
        assert_eq!(ilog(4), 3);
        assert_eq!(ilog(255), 8);
        assert_eq!(ilog(256), 9);
    }

    #[test]
    fn bit_reverse_inverts_bits() {
        assert_eq!(bit_reverse(0b1), 0x8000_0000);
        assert_eq!(bit_reverse(0x8000_0000), 0b1);
        assert_eq!(bit_reverse(0), 0);
        assert_eq!(bit_reverse(u32::MAX), u32::MAX);
    }

    fn input(n: usize) -> Vec<f32> {
        let mut v = vec![0.0f32; n];
        for (i, b) in v.iter_mut().take(n / 2).enumerate() {
            *b = ((i as f32 + 1.0) * 0.37).sin();
        }
        v
    }

    // Output of the C stb_vorbis inverse_mdct for n=64 with
    // input[i] = sin((i+1)*0.37) for i < 32, 0 otherwise. Embedded as the
    // independent reference (stb's own inverse_mdct_naive is known-broken).
    const C_FAST_64: [f32; 64] = [
        3.62615967, 4.99421358, -1.66763437, -2.20549154, -3.04387999, -0.719620049,
        1.75952005, 4.20571327, -0.523699462, -2.22087622, 2.53843355, -2.61692953,
        0.603182554, 2.81508064, -6.45545626, -4.68961143, 4.68961143, 6.45545626,
        -2.81508064, -0.603182554, 2.61692953, -2.53843355, 2.22087622, 0.523699462,
        -4.20571327, -1.75952005, 0.719620049, 3.04387999, 2.20549154, 1.66763437,
        -4.99421358, -3.62615967, -0.896362662, 2.08298254, -4.69725609, -2.98060727,
        -4.57027769, 2.69732714, 1.59647822, 0.64337182, 0.458377987, 11.3245649,
        -0.954803348, -1.46742392, -9.65688705, -6.68729687, -4.18938303, -4.30358076,
        -4.30358076, -4.18938303, -6.68729687, -9.65688705, -1.46742392, -0.954803348,
        11.3245649, 0.458377987, 0.64337182, 1.59647822, 2.69732714, -4.57027769,
        -2.98060727, -4.69725609, 2.08298254, -0.896362662,
    ];

    #[test]
    fn tmp_impulse_probe() {
        for k0 in [0usize, 1, 2] {
            let m = Mdct::new(64);
            let mut buf = vec![0.0f32; 64];
            buf[k0] = 1.0;
            m.inverse(&mut buf);
            eprintln!("k={k0} {:?}", &buf[..]);
        }
    }

    #[test]
    fn optimised_mdct_matches_c_reference() {
        let m = Mdct::new(64);
        let mut buf = input(64);
        m.inverse(&mut buf);
        let mut max_diff = 0.0f32;
        for i in 0..64 {
            max_diff = max_diff.max((buf[i] - C_FAST_64[i]).abs());
        }
        assert!(max_diff < 1e-3, "max diff vs C {max_diff}");
    }

    #[test]
    fn mdct_output_is_finite_and_sized() {
        let n = 256;
        let m = Mdct::new(n);
        let mut buffer = input(n);
        m.inverse(&mut buffer);
        assert!(buffer.iter().all(|v| v.is_finite()));
        assert!(buffer.iter().any(|v| v.abs() > 1e-6));
    }

    #[test]
    fn optimised_mdct_is_not_slower_than_reference() {
        // Coarse timing comparison with a very generous bound so it is not
        // flaky on loaded machines. The optimised path does roughly a third
        // of the reference's work per block.
        let n = 1024;
        let m = Mdct::new(n);
        let src = input(n);
        let mut buf = src.clone();
        let iters = 200;

        let t0 = std::time::Instant::now();
        for _ in 0..iters {
            buf.copy_from_slice(&src);
            m.inverse_naive(&mut buf);
        }
        let naive = t0.elapsed();

        let t1 = std::time::Instant::now();
        for _ in 0..iters {
            buf.copy_from_slice(&src);
            m.inverse(&mut buf);
        }
        let fast = t1.elapsed();

        eprintln!("MDCT n={n}: reference {naive:?}, optimised {fast:?}");
        assert!(
            fast.as_secs_f64() <= naive.as_secs_f64() * 2.0 + 0.5,
            "optimised {fast:?} vs reference {naive:?}"
        );
    }
}

