// comparewav: compares two WAVs (e.g. FL render vs LYNX render of the same project).
// Usage: comparewav reference.wav test.wav
// Shows the level (RMS and peak), the average spectrum in octave bands (difference in dB), the brightness
// (spectral centroid) and the correlation of the volume envelopes (10 ms) after aligning the start.
//
// Port of tools/comparewav.cpp.

use std::path::Path;

use lynx_tools::wav_reader::read_wav;

type Signal = Vec<f32>;

fn rms_db(x: &Signal) -> f64 {
    let mut e = 0.0;
    for &v in x {
        e += v as f64 * v as f64;
    }
    10.0 * (1e-20f64).max(e / x.len().max(1) as f64).log10()
}

fn peak_db(x: &Signal) -> f64 {
    let mut p = 0.0f32;
    for &v in x {
        p = p.max(v.abs());
    }
    20.0 * (1e-9f32.max(p) as f64).log10()
}

#[derive(Clone, Copy)]
struct C {
    re: f64,
    im: f64,
}

impl C {
    fn add(self, o: C) -> C {
        C { re: self.re + o.re, im: self.im + o.im }
    }
    fn sub(self, o: C) -> C {
        C { re: self.re - o.re, im: self.im - o.im }
    }
    fn mul(self, o: C) -> C {
        C { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
    fn norm_sqr(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
}

fn fft(a: &mut [C]) {
    let n = a.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        let w = C { re: angle.cos(), im: angle.sin() };
        for i in (0..n).step_by(len) {
            let mut wn = C { re: 1.0, im: 0.0 };
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = a[i + k + len / 2].mul(wn);
                a[i + k] = u.add(v);
                a[i + k + len / 2] = u.sub(v);
                wn = wn.mul(w);
            }
        }
        len <<= 1;
    }
}

// average power spectrum (4096-sample Hann windows)
fn spectrum(x: &Signal) -> Vec<f64> {
    const N: usize = 4096;
    let mut power = vec![0.0f64; N / 2];
    let mut frames = 0i32;

    if x.len() >= N {
        for start in (0..=x.len() - N).step_by(N / 2) {
            let mut a = vec![C { re: 0.0, im: 0.0 }; N];
            for i in 0..N {
                let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos();
                a[i] = C { re: x[start + i] as f64 * w, im: 0.0 };
            }
            fft(&mut a);
            for k in 0..N / 2 {
                power[k] += a[k].norm_sqr();
            }
            frames += 1;
        }
    }

    for p in &mut power {
        *p /= frames.max(1) as f64;
    }
    power
}

fn envelope(x: &Signal, rate: f64, offset: usize) -> Vec<f64> {
    let hop = (rate * 0.01) as usize;
    let mut env = Vec::new();
    if hop == 0 {
        return env;
    }
    let mut start = offset;
    while start + hop <= x.len() {
        let mut e = 0.0;
        for i in start..start + hop {
            e += x[i] as f64 * x[i] as f64;
        }
        env.push((e / hop as f64).sqrt());
        start += hop;
    }
    env
}

fn onset(x: &Signal) -> usize {
    for (i, &v) in x.iter().enumerate() {
        if v.abs() > 0.001 {
            return i;
        }
    }
    0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: comparewav reference.wav test.wav");
        std::process::exit(2);
    }

    let a = read_wav(Path::new(&args[1]));
    let b = read_wav(Path::new(&args[2]));

    let (Some(a), Some(b)) = (a, b) else {
        eprintln!("could not read both WAVs (PCM 16/24/32 or float)");
        std::process::exit(1);
    };

    let x = a.mono();
    let y = b.mono();
    println!(
        "RMS level: {:.1} dB vs {:.1} dB (difference {:+.1})",
        rms_db(&x),
        rms_db(&y),
        rms_db(&y) - rms_db(&x)
    );
    println!("peak: {:.1} dB vs {:.1} dB", peak_db(&x), peak_db(&y));

    // octave bands starting at 31 Hz
    let sx = spectrum(&x);
    let sy = spectrum(&y);
    let bin_hz = a.sample_rate as f64 / 4096.0;
    let mut centroid_x = 0.0;
    let mut centroid_y = 0.0;
    let mut sum_x = 0.0;
    let mut sum_y = 0.0;
    print!("octaves (dB test − reference):");

    let mut lo = 31.25;
    while lo < 16000.0 {
        let mut ex = 0.0;
        let mut ey = 0.0;
        let from = (lo / bin_hz) as usize;
        let to = sx.len().min((2.0 * lo / bin_hz) as usize);
        for k in from..to {
            ex += sx[k];
            ey += if k < sy.len() { sy[k] } else { 0.0 };
        }
        print!(
            " {}:{:+.1}",
            lo * 1.414,
            10.0 * (1e-20f64.max(ey) / 1e-20f64.max(ex)).log10()
        );
        lo *= 2.0;
    }

    for k in 0..sx.len().min(sy.len()) {
        centroid_x += sx[k] * k as f64 * bin_hz;
        centroid_y += sy[k] * k as f64 * bin_hz;
        sum_x += sx[k];
        sum_y += sy[k];
    }

    println!(
        "\nbrightness (centroid): {:.0} Hz vs {:.0} Hz",
        centroid_x / 1e-20f64.max(sum_x),
        centroid_y / 1e-20f64.max(sum_y)
    );

    // envelopes aligned by the first sound
    let ex = envelope(&x, a.sample_rate as f64, onset(&x));
    let ey = envelope(&y, b.sample_rate as f64, onset(&y));
    let n = ex.len().min(ey.len());
    let mut mx = 0.0;
    let mut my = 0.0;
    for i in 0..n {
        mx += ex[i];
        my += ey[i];
    }
    mx /= n.max(1) as f64;
    my /= n.max(1) as f64;
    let mut cov = 0.0;
    let mut vx = 0.0;
    let mut vy = 0.0;
    for i in 0..n {
        cov += (ex[i] - mx) * (ey[i] - my);
        vx += (ex[i] - mx) * (ex[i] - mx);
        vy += (ey[i] - my) * (ey[i] - my);
    }
    println!(
        "envelope: correlation {:.2} over {:.1} s; onset {:.1} ms vs {:.1} ms",
        cov / 1e-20f64.max(vx * vy).sqrt(),
        n as f64 * 0.01,
        onset(&x) as f64 * 1000.0 / a.sample_rate as f64,
        onset(&y) as f64 * 1000.0 / b.sample_rate as f64
    );
}
