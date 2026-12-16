//! Port of `src/core/NativeCabinets.{h,cpp}` (+ `NativeCabinetsTable.inc`): LYNX's own cabinet impulses
//! (round 190sn) — Hardcore's 20 cabinets as 44.1 kHz float WAV files and Distructor's 55 impulses.
//! Each impulse is a textbook loudspeaker response (RBJ cookbook biquads: low resonance, mid scoop,
//! presence peak, notch, bass/treble shelves, 12 kHz low-pass) with floor/wall reflections for farther
//! microphones. All double math, same operation order as the C++; deterministic.

use std::sync::OnceLock;

/// Revision of the own cabinet sets (`revision`); a changed set gets a new revision.
pub const REVISION: i32 = 1;
/// Impulse length in samples at 44.1 kHz (`length`, 46 ms).
pub const LENGTH: usize = 2048;

const FS: f64 = 44100.0;
const PI: f64 = std::f64::consts::PI;

// five speaker families (closed 1x12, open 2x12, 4x12, small combo, a bass-heavy 4x12)
struct Family { hp: f64, hp_q: f64, scoop: f64, scoop_db: f64, presence: f64, presence_db: f64, notch: f64 }
const FAMILIES: [Family; 5] = [
    Family { hp: 95.0, hp_q: 1.1, scoop: 500.0, scoop_db: -3.0, presence: 2400.0, presence_db: 4.0, notch: 1.7 },
    Family { hp: 80.0, hp_q: 0.9, scoop: 650.0, scoop_db: -2.0, presence: 2000.0, presence_db: 3.0, notch: 1.9 },
    Family { hp: 75.0, hp_q: 1.3, scoop: 420.0, scoop_db: -4.0, presence: 2800.0, presence_db: 5.0, notch: 1.6 },
    Family { hp: 120.0, hp_q: 0.8, scoop: 800.0, scoop_db: -1.5, presence: 1800.0, presence_db: 3.0, notch: 2.1 },
    Family { hp: 70.0, hp_q: 1.4, scoop: 350.0, scoop_db: -3.5, presence: 3200.0, presence_db: 4.5, notch: 1.8 },
];

struct Row {
    family: usize, distance: i32, channels: i32, // distance: the microphone, 0 on the cone .. 5 farther
    low_shelf_db: f64, shelf_db: f64, scale: f64, // from rendered audio (see the C++ table comments)
}
// Hardcore Model A..T, then Distructor's table in its order without the headings
// (Stereo, Mono, Hardcore Stereo, Hardcore Mono). From `NativeCabinetsTable.inc`.
const ROWS: [Row; 75] = [
    Row { family:0, distance:0, channels:1, low_shelf_db:19.45, shelf_db:7.97, scale:1.75905 },
    Row { family:1, distance:0, channels:1, low_shelf_db:14.71, shelf_db:5.80, scale:2.25482 },
    Row { family:2, distance:0, channels:1, low_shelf_db:12.39, shelf_db:-0.64, scale:3.0062 },
    Row { family:3, distance:0, channels:1, low_shelf_db:13.47, shelf_db:3.57, scale:2.98839 },
    Row { family:4, distance:0, channels:1, low_shelf_db:17.26, shelf_db:7.41, scale:1.44532 },
    Row { family:0, distance:0, channels:1, low_shelf_db:-0.89, shelf_db:-11.14, scale:6.44047 },
    Row { family:1, distance:0, channels:1, low_shelf_db:-1.57, shelf_db:-13.81, scale:8.39043 },
    Row { family:2, distance:0, channels:1, low_shelf_db:6.10, shelf_db:-6.61, scale:3.78245 },
    Row { family:3, distance:0, channels:1, low_shelf_db:8.68, shelf_db:-3.36, scale:3.80798 },
    Row { family:4, distance:0, channels:1, low_shelf_db:7.61, shelf_db:-2.95, scale:2.64288 },
    Row { family:0, distance:0, channels:1, low_shelf_db:4.66, shelf_db:-9.16, scale:5.69241 },
    Row { family:1, distance:0, channels:1, low_shelf_db:9.02, shelf_db:-1.22, scale:3.04105 },
    Row { family:2, distance:0, channels:2, low_shelf_db:-2.43, shelf_db:-24.25, scale:13.3035 },
    Row { family:3, distance:0, channels:2, low_shelf_db:-6.58, shelf_db:-20.28, scale:11.9201 },
    Row { family:4, distance:0, channels:2, low_shelf_db:-3.23, shelf_db:-26.80, scale:19.132 },
    Row { family:0, distance:0, channels:2, low_shelf_db:2.84, shelf_db:-20.20, scale:13.3934 },
    Row { family:1, distance:0, channels:2, low_shelf_db:6.01, shelf_db:-16.77, scale:8.16204 },
    Row { family:2, distance:0, channels:2, low_shelf_db:-0.03, shelf_db:-23.47, scale:12.8602 },
    Row { family:3, distance:0, channels:2, low_shelf_db:-2.32, shelf_db:-18.83, scale:12.7363 },
    Row { family:4, distance:0, channels:2, low_shelf_db:-3.33, shelf_db:-29.26, scale:17.9726 },
    Row { family:1, distance:1, channels:2, low_shelf_db:-3.69, shelf_db:-30.00, scale:32.6042 },
    Row { family:2, distance:1, channels:2, low_shelf_db:-11.19, shelf_db:-11.87, scale:15.2169 },
    Row { family:3, distance:1, channels:2, low_shelf_db:-2.21, shelf_db:2.81, scale:8.93861 },
    Row { family:4, distance:1, channels:2, low_shelf_db:-5.97, shelf_db:-26.55, scale:30.2301 },
    Row { family:0, distance:1, channels:2, low_shelf_db:6.47, shelf_db:-6.32, scale:9.66818 },
    Row { family:1, distance:1, channels:2, low_shelf_db:15.78, shelf_db:4.62, scale:1.34151 },
    Row { family:2, distance:1, channels:2, low_shelf_db:9.59, shelf_db:-0.63, scale:2.3084 },
    Row { family:3, distance:1, channels:2, low_shelf_db:9.58, shelf_db:-0.67, scale:3.55418 },
    Row { family:4, distance:1, channels:2, low_shelf_db:2.83, shelf_db:-6.37, scale:5.50842 },
    Row { family:0, distance:1, channels:2, low_shelf_db:10.33, shelf_db:1.63, scale:2.42221 },
    Row { family:1, distance:1, channels:2, low_shelf_db:8.85, shelf_db:1.68, scale:3.00338 },
    Row { family:2, distance:1, channels:2, low_shelf_db:4.45, shelf_db:-4.03, scale:4.33814 },
    Row { family:3, distance:1, channels:2, low_shelf_db:3.50, shelf_db:-4.29, scale:6.86293 },
    Row { family:4, distance:1, channels:2, low_shelf_db:8.50, shelf_db:0.29, scale:2.6208 },
    Row { family:0, distance:1, channels:2, low_shelf_db:4.74, shelf_db:-2.81, scale:4.55958 },
    Row { family:1, distance:1, channels:2, low_shelf_db:1.27, shelf_db:-5.12, scale:7.04113 },
    Row { family:2, distance:1, channels:2, low_shelf_db:2.36, shelf_db:-5.08, scale:5.67399 },
    Row { family:3, distance:1, channels:2, low_shelf_db:1.34, shelf_db:-5.35, scale:8.24451 },
    Row { family:4, distance:1, channels:2, low_shelf_db:-4.36, shelf_db:-10.78, scale:11.0835 },
    Row { family:0, distance:0, channels:1, low_shelf_db:13.62, shelf_db:1.89, scale:1.61294 },
    Row { family:0, distance:1, channels:1, low_shelf_db:10.28, shelf_db:1.53, scale:2.66555 },
    Row { family:0, distance:2, channels:1, low_shelf_db:9.98, shelf_db:1.61, scale:2.68814 },
    Row { family:0, distance:3, channels:1, low_shelf_db:5.60, shelf_db:-0.49, scale:4.39201 },
    Row { family:0, distance:4, channels:1, low_shelf_db:-1.61, shelf_db:-7.22, scale:8.37918 },
    Row { family:0, distance:5, channels:1, low_shelf_db:-9.70, shelf_db:-14.45, scale:17.0215 },
    Row { family:0, distance:0, channels:2, low_shelf_db:5.69, shelf_db:-18.39, scale:26.4796 },
    Row { family:2, distance:0, channels:2, low_shelf_db:3.92, shelf_db:-7.50, scale:7.67049 },
    Row { family:4, distance:0, channels:2, low_shelf_db:5.98, shelf_db:-0.18, scale:3.67146 },
    Row { family:1, distance:0, channels:2, low_shelf_db:-3.46, shelf_db:-10.52, scale:9.15507 },
    Row { family:3, distance:0, channels:2, low_shelf_db:-3.19, shelf_db:-8.96, scale:17.4863 },
    Row { family:0, distance:0, channels:2, low_shelf_db:-22.47, shelf_db:-10.75, scale:8.69237 },
    Row { family:2, distance:0, channels:2, low_shelf_db:-4.63, shelf_db:-25.84, scale:26.3743 },
    Row { family:4, distance:0, channels:2, low_shelf_db:-0.98, shelf_db:-30.00, scale:39.1933 },
    Row { family:1, distance:0, channels:2, low_shelf_db:-9.30, shelf_db:-23.96, scale:39.3926 },
    Row { family:3, distance:0, channels:2, low_shelf_db:-4.17, shelf_db:-30.00, scale:41.4716 },
    Row { family:0, distance:0, channels:2, low_shelf_db:18.81, shelf_db:7.87, scale:1.55075 },
    Row { family:1, distance:0, channels:2, low_shelf_db:14.11, shelf_db:5.72, scale:2.00864 },
    Row { family:2, distance:0, channels:2, low_shelf_db:11.85, shelf_db:-0.67, scale:2.63024 },
    Row { family:3, distance:0, channels:2, low_shelf_db:12.88, shelf_db:3.51, scale:2.61272 },
    Row { family:4, distance:0, channels:2, low_shelf_db:16.70, shelf_db:7.35, scale:1.29714 },
    Row { family:0, distance:0, channels:2, low_shelf_db:11.41, shelf_db:-4.99, scale:4.11132 },
    Row { family:1, distance:0, channels:2, low_shelf_db:-2.03, shelf_db:-13.83, scale:8.92196 },
    Row { family:2, distance:0, channels:2, low_shelf_db:5.64, shelf_db:-6.62, scale:3.97701 },
    Row { family:3, distance:0, channels:2, low_shelf_db:10.47, shelf_db:-0.45, scale:4.95088 },
    Row { family:4, distance:0, channels:2, low_shelf_db:7.16, shelf_db:-2.98, scale:2.79506 },
    Row { family:0, distance:0, channels:2, low_shelf_db:4.19, shelf_db:-9.19, scale:6.00898 },
    Row { family:1, distance:0, channels:2, low_shelf_db:8.53, shelf_db:-1.27, scale:3.09717 },
    Row { family:2, distance:0, channels:2, low_shelf_db:-3.49, shelf_db:-25.30, scale:14.3274 },
    Row { family:3, distance:0, channels:2, low_shelf_db:-7.63, shelf_db:-21.21, scale:12.3534 },
    Row { family:4, distance:0, channels:2, low_shelf_db:-4.28, shelf_db:-27.81, scale:19.6638 },
    Row { family:0, distance:0, channels:2, low_shelf_db:1.91, shelf_db:-21.05, scale:13.6201 },
    Row { family:1, distance:0, channels:2, low_shelf_db:5.13, shelf_db:-17.59, scale:8.89478 },
    Row { family:2, distance:0, channels:2, low_shelf_db:-0.98, shelf_db:-24.40, scale:13.7908 },
    Row { family:3, distance:0, channels:2, low_shelf_db:-3.36, shelf_db:-19.83, scale:13.0676 },
    Row { family:4, distance:0, channels:2, low_shelf_db:-4.26, shelf_db:-30.00, scale:19.2704 },
];

/// RBJ cookbook biquad coefficients (normalized), as in the C++ `Biquad::make`.
struct Biquad { b0: f64, b1: f64, b2: f64, a1: f64, a2: f64 }
impl Biquad {
    fn make(kind: u8, f0: f64, q: f64, db: f64) -> Self {
        let a = (10.0f64).powf(db / 40.0);
        let w = 2.0 * PI * f0 / FS;
        let c = w.cos();
        let al = w.sin() / (2.0 * q);
        let (b, aa): ([f64; 3], [f64; 3]) = match kind {
            b'h' => ([(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al]),
            b'l' => ([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al]),
            b'L' => {
                let sq = 2.0 * a.sqrt() * al;
                ([a * ((a + 1.0) - (a - 1.0) * c + sq), 2.0 * a * ((a - 1.0) - (a + 1.0) * c), a * ((a + 1.0) - (a - 1.0) * c - sq)],
                 [(a + 1.0) + (a - 1.0) * c + sq, -2.0 * ((a - 1.0) + (a + 1.0) * c), (a + 1.0) + (a - 1.0) * c - sq])
            }
            b's' => {
                let sq = 2.0 * a.sqrt() * al;
                ([a * ((a + 1.0) + (a - 1.0) * c + sq), -2.0 * a * ((a - 1.0) + (a + 1.0) * c), a * ((a + 1.0) - (a - 1.0) * c - sq)],
                 [(a + 1.0) - (a - 1.0) * c + sq, 2.0 * ((a - 1.0) - (a + 1.0) * c), (a + 1.0) - (a - 1.0) * c - sq])
            }
            _ => ([1.0 + al * a, -2.0 * c, 1.0 - al * a], [1.0 + al / a, -2.0 * c, 1.0 - al / a]),
        };
        Self { b0: b[0] / aa[0], b1: b[1] / aa[0], b2: b[2] / aa[0], a1: aa[1] / aa[0], a2: aa[2] / aa[0] }
    }
    fn run(&self, x: &mut [f64; LENGTH]) {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        for v in x.iter_mut() {
            let y = self.b0 * *v + self.b1 * x1 + self.b2 * x2 - self.a1 * y1 - self.a2 * y2;
            x2 = x1; x1 = *v; y2 = y1; y1 = y; *v = y;
        }
    }
}

// one microphone; side -1 / +1 = the left / right one of a stereo pair (notch and reflections a little apart)
fn speaker(r: &Row, side: i32) -> Vec<f32> {
    let f = &FAMILIES[r.family % 5];
    let mut x = [0.0f64; LENGTH];
    x[0] = 1.0;
    let notch = f.notch * f.presence * (1.0 + 0.06 * side as f64);
    for q in [
        Biquad::make(b'h', f.hp, f.hp_q, 0.0),
        Biquad::make(b'p', f.scoop, 0.9, f.scoop_db),
        Biquad::make(b'p', f.presence, 1.4, f.presence_db),
        Biquad::make(b'p', notch, 3.0, -8.0),
        Biquad::make(b'L', 250.0, 0.7071, r.low_shelf_db),
        Biquad::make(b's', 1500.0, 0.7071, r.shelf_db),
        Biquad::make(b'l', 12000.0, 0.5412, 0.0),
        Biquad::make(b'l', 12000.0, 1.3066, 0.0),
    ] { q.run(&mut x); }
    let mut y = x;
    if r.distance > 0 {
        let ms = [1.1 + 2.2 * r.distance as f64, 3.0 + 4.1 * r.distance as f64, 5.5 + 6.3 * r.distance as f64];
        let g = [0.08 * r.distance as f64, 0.06 * r.distance as f64, 0.045 * r.distance as f64];
        for k in 0..3 {
            let d = (ms[k] * (1.0 + 0.11 * side as f64 * (k + 1) as f64) * FS / 1000.0).round() as i32;
            if d > 0 && (d as usize) < LENGTH {
                let d = d as usize;
                for i in d..LENGTH { y[i] += g[k] * x[i - d]; }
            }
        }
    }
    const FADE: usize = 512;
    let mut out = vec![0.0f32; LENGTH];
    for i in 0..LENGTH {
        let mut v = y[i] * r.scale;
        if i >= LENGTH - FADE {
            v *= 0.5 + 0.5 * (PI * (i - (LENGTH - FADE)) as f64 / (FADE - 1) as f64).cos();
        }
        out[i] = v as f32;
    }
    out
}

fn put32(b: &mut Vec<u8>, v: u32) { for k in 0..4 { b.push((v >> (8 * k)) as u8); } }

fn float_wav(l: &[f32], r: Option<&[f32]>) -> Vec<u8> {
    let ch: u32 = if r.is_some() { 2 } else { 1 };
    let frames = l.len() as u32;
    let data = frames * ch * 4;
    let mut b = Vec::with_capacity(44 + data as usize);
    let tag = |b: &mut Vec<u8>, t: &[u8; 4]| b.extend_from_slice(t);
    tag(&mut b, b"RIFF"); put32(&mut b, 36 + data); tag(&mut b, b"WAVE"); tag(&mut b, b"fmt "); put32(&mut b, 16);
    b.push(3); b.push(0); b.push(ch as u8); b.push(0);
    put32(&mut b, 44100); put32(&mut b, 44100 * ch * 4);
    b.push((ch * 4) as u8); b.push(0); b.push(32); b.push(0);
    tag(&mut b, b"data"); put32(&mut b, data);
    for i in 0..l.len() {
        for c in 0..ch as usize {
            let v = if c == 0 { l[i] } else { r.unwrap()[i] };
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
    b
}

// Distructor's table index -> row (the headings at 0, 20, 27, 38 have none)
fn distructor_row(impulse: i32) -> i32 {
    if (1..=19).contains(&impulse) { return 20 + impulse - 1; }
    if (21..=26).contains(&impulse) { return 39 + impulse - 21; }
    if (28..=37).contains(&impulse) { return 45 + impulse - 28; }
    if (39..=58).contains(&impulse) { return 55 + impulse - 39; }
    -1
}

/// Hardcore's cabinet 1..20 as a 44.1 kHz float WAV (what the effect reads from FL's Imp folder);
/// empty for any other number. Cached, like the C++ function-local statics: the same bytes every call.
pub fn hardcore_cabinet(cabinet: i32) -> &'static [u8] {
    static FILES: OnceLock<[Vec<u8>; 21]> = OnceLock::new();
    let files = FILES.get_or_init(|| {
        let mut f: [Vec<u8>; 21] = Default::default();
        for c in 1..=20usize {
            let r = &ROWS[c - 1];
            if r.channels > 1 {
                let right = speaker(r, 1);
                f[c] = float_wav(&speaker(r, -1), Some(&right));
            } else {
                f[c] = float_wav(&speaker(r, 0), None);
            }
        }
        f
    });
    if (1..=20).contains(&cabinet) { &files[cabinet as usize] } else { &[] }
}

/// Distructor's impulse table entry 1..58 (the four headings are empty): `(left, right)` —
/// equal for a mono impulse — or `None` for a heading or another number.
pub fn distructor_impulse(impulse: i32) -> Option<(Vec<f32>, Vec<f32>)> {
    let row = distructor_row(impulse);
    if row < 0 { return None; }
    let r = &ROWS[row as usize];
    let left = speaker(r, if r.channels > 1 { -1 } else { 0 });
    let right = if r.channels > 1 { speaker(r, 1) } else { left.clone() };
    Some((left, right))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn rms(x: &[f32]) -> f64 { if x.is_empty() { 0.0 } else { (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len() as f64).sqrt() } }

    // Port of the cabinet half of the C++ `nofl190sn_cabinets` test (tests/Nofl190snTests.inc):
    // Hardcore's 20 float WAVs are distinct, deterministic (same bytes each call), finite and not silent;
    // Distructor has 55 impulses, none at the four headings.
    #[test]
    fn cabinets_from_the_cpp_reference() {
        let mut seen = HashSet::new();
        for c in 1..=20 {
            let wav = hardcore_cabinet(c);
            assert!(wav.len() >= 44 + LENGTH * 4 && &wav[..4] == b"RIFF");
            assert!(seen.insert(wav.to_vec()), "cabinet {c} duplicates another");
            assert_eq!(hardcore_cabinet(c), wav, "cabinet {c} not deterministic");
            // the samples in the WAV are finite (float32 payload after the 44-byte header)
            for chunk in wav[44..].chunks_exact(4) {
                assert!(f32::from_le_bytes(chunk.try_into().unwrap()).is_finite());
            }
        }
        assert!(hardcore_cabinet(0).is_empty() && hardcore_cabinet(21).is_empty());
        assert!(hardcore_cabinet(-1).is_empty());
        let mut count = 0;
        for i in 0..=58 {
            match distructor_impulse(i) {
                None => assert!(i == 0 || i == 20 || i == 27 || i == 38, "impulse {i} missing"),
                Some((l, r)) => {
                    count += 1;
                    assert_eq!(l.len(), LENGTH);
                    assert_eq!(r.len(), l.len());
                    assert!(l.iter().all(|v| v.is_finite()) && r.iter().all(|v| v.is_finite()));
                    assert!(rms(&l) > 1e-4);
                }
            }
        }
        assert_eq!(count, 55);
        assert!(distructor_impulse(59).is_none() && distructor_impulse(-1).is_none());
    }

    #[test]
    fn wav_shape_and_channel_counts() {
        // mono cabinet (Model A) vs stereo (Model M, row 13): header fields follow the C++ floatWav layout
        let mono = hardcore_cabinet(1);
        assert_eq!(mono.len(), 44 + LENGTH * 4);
        assert_eq!(&mono[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(mono[40..44].try_into().unwrap()), (LENGTH * 4) as u32);
        assert_eq!(mono[22], 1); // channels
        let stereo = hardcore_cabinet(13);
        assert_eq!(stereo.len(), 44 + LENGTH * 4 * 2);
        assert_eq!(stereo[22], 2);
        assert_eq!(u32::from_le_bytes(stereo[40..44].try_into().unwrap()), (LENGTH * 8) as u32);
        // deterministic re-render of a Distructor impulse, and mono impulses have equal sides
        let (l, r) = distructor_impulse(24).unwrap(); // Closest: channels == 1
        assert_eq!(l, r);
        let (l2, _) = distructor_impulse(24).unwrap();
        assert_eq!(l, l2);
        // stereo impulses differ between sides (the notch/reflections sit a little apart)
        let (sl, sr) = distructor_impulse(1).unwrap();
        assert_ne!(sl, sr);
    }

    #[test]
    fn rows_are_the_cpp_table() {
        assert_eq!(ROWS.len(), 75);
        assert_eq!(REVISION, 1);
        // first and last rows pinned against NativeCabinetsTable.inc
        let (a, z) = (&ROWS[0], &ROWS[74]);
        assert_eq!((a.family, a.distance, a.channels), (0, 0, 1));
        assert!((a.low_shelf_db - 19.45).abs() < 1e-12 && (a.shelf_db - 7.97).abs() < 1e-12 && (a.scale - 1.75905).abs() < 1e-12);
        assert_eq!((z.family, z.distance, z.channels), (4, 0, 2));
        assert!((z.scale - 19.2704).abs() < 1e-12);
        // family index wraps modulo 5 as in the C++ (every row already 0..5)
        assert!(ROWS.iter().all(|r| r.family < 5));
    }
}
