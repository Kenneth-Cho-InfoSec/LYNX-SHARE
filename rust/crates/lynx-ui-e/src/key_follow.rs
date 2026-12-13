//! Loops follow the project key. Port of `src/core/KeyFollow.h` and `src/core/KeyFollow.cpp`.
//!
//! Name parsing (`key_in_name`) is shared with [`crate::loop_keywords`]; this module adds the
//! audio key detector (`detect_key`, pitch-class profile against Krumhansl–Kessler major/minor
//! templates), channel loop-key storage, clip follow-key toggling, and project-key helpers.

use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::song::Song;
use lynx_midi::keyregions::{
    loop_shift, major_scale, minor_scale, project_key_get, retune_clip, retune_followers,
    root_name, Key,
};

pub use crate::loop_keywords::{key_in_name, LoopKey};

const MAJOR_PROFILE: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR_PROFILE: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Result of [`detect_key`].
#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    /// Detected key, or `None` when no clear key is present (percussion, noise, too short, ambiguous).
    pub key: Option<LoopKey>,
    /// Best key profile correlation (-1.0 ..= 1.0).
    pub correlation: f32,
    /// Margin over the best key with a different relative-major root.
    pub margin: f32,
    /// 12 pitch-class weights, C first, normalised to sum to 1.0.
    pub chroma: Vec<f32>,
}

/// `"D minor"`, `"F# major"` (`keyfollow::keyName`).
pub fn key_name(key: LoopKey) -> String {
    format!(
        "{}{}",
        root_name(key.root),
        if key.minor { " minor" } else { " major" }
    )
}

fn relative_major_root(k: LoopKey) -> i32 {
    (k.root + if k.minor { 3 } else { 0 }).rem_euclid(12)
}

fn profile_correlation(x: &[f64; 12], profile: &[f64; 12], root: usize) -> f64 {
    let mx = x.iter().sum::<f64>() / 12.0;
    let my = profile.iter().sum::<f64>() / 12.0;
    let mut sxy = 0.0;
    let mut sxx = 0.0;
    let mut syy = 0.0;
    for i in 0..12 {
        let a = x[(i + root) % 12] - mx;
        let b = profile[i] - my;
        sxy += a * b;
        sxx += a * a;
        syy += b * b;
    }
    if sxx > 0.0 && syy > 0.0 {
        sxy / (sxx * syy).sqrt()
    } else {
        0.0
    }
}

/// Radix-2 Cooley-Tukey in-place FFT (`audioedit::fftInPlace`). `re.len()` must be a power of two.
fn fft_in_place(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    debug_assert_eq!(n, im.len());
    debug_assert!(n.is_power_of_two());

    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= n {
        let angle = 2.0 * std::f64::consts::PI / (len as f64) * if inverse { 1.0 } else { -1.0 };
        let (wi, wr) = angle.sin_cos();
        let half = len / 2;
        for i in (0..n).step_by(len) {
            let mut cr = 1.0;
            let mut ci = 0.0;
            for k in 0..half {
                let a = i + k;
                let b = a + half;
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

/// Detect the musical key of an audio buffer (`keyfollow::detectKey`).
///
/// Analyses up to 30 seconds of mono-mixed audio using 8192-point Hanning-windowed spectra
/// every 4096 frames (55 Hz .. 2.1 kHz), accumulating spectral peaks well above their local
/// neighbourhood into a 12-bin chroma vector, then correlating against the Krumhansl–Kessler
/// major and minor profiles.
pub fn detect_key(left: &[f32], right: Option<&[f32]>, sample_rate: f64) -> Detection {
    let mut out = Detection {
        key: None,
        correlation: 0.0,
        margin: 0.0,
        chroma: vec![0.0; 12],
    };

    let rate = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
    let frames = match right {
        Some(r) => left.len().min(r.len()),
        None => left.len(),
    };
    let total = frames.min((rate * 30.0) as usize);
    const N: usize = 8192;
    const HOP: usize = 4096;
    if total < N {
        return out;
    }

    let window: Vec<f64> = (0..N)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * (i as f64) / ((N - 1) as f64)).cos())
        .collect();
    let lo = ((55.0 * N as f64 / rate).floor() as usize).max(2);
    let hi = ((2100.0 * N as f64 / rate).ceil() as usize).min(N / 2 - 2);

    let mut chroma = [0.0f64; 12];
    let mut re = vec![0.0f64; N];
    let mut im = vec![0.0f64; N];
    let mut mag = vec![0.0f64; N / 2];

    let mut start = 0usize;
    while start + N <= total {
        for i in 0..N {
            let lv = left[start + i] as f64;
            let rv = match right {
                Some(r) => r[start + i] as f64,
                None => lv,
            };
            re[i] = 0.5 * (lv + rv) * window[i];
            im[i] = 0.0;
        }
        fft_in_place(&mut re, &mut im, false);
        for k in 0..N / 2 {
            mag[k] = re[k].hypot(im[k]);
        }

        for k in lo..=hi {
            let m = mag[k];
            if m <= mag[k - 1] || m < mag[k + 1] {
                continue;
            }
            let mut local = 0.0;
            let mut count = 0usize;
            let j_lo = k.saturating_sub(24).max(1);
            let j_hi = (k + 24).min(N / 2 - 1);
            for j in j_lo..=j_hi {
                if j.abs_diff(k) > 2 {
                    local += mag[j];
                    count += 1;
                }
            }
            local /= count.max(1) as f64;
            if m < 4.0 * local {
                continue;
            }
            let a = mag[k - 1];
            let c = mag[k + 1];
            let denom = a - 2.0 * m + c;
            let delta = if denom != 0.0 { 0.5 * (a - c) / denom } else { 0.0 };
            let freq = (k as f64 + delta) * rate / (N as f64);
            let midi = 69.0 + 12.0 * (freq / 440.0).log2();
            let pc = (midi.round() as i32).rem_euclid(12) as usize;
            chroma[pc] += m - local;
        }
        start += HOP;
    }

    let sum: f64 = chroma.iter().sum();
    if sum <= 0.0 {
        return out;
    }
    for i in 0..12 {
        out.chroma[i] = (chroma[i] / sum) as f32;
    }

    let mut scores = Vec::with_capacity(24);
    for root in 0..12 {
        scores.push((
            LoopKey { root: root as i32, minor: false },
            profile_correlation(&chroma, &MAJOR_PROFILE, root),
        ));
        scores.push((
            LoopKey { root: root as i32, minor: true },
            profile_correlation(&chroma, &MINOR_PROFILE, root),
        ));
    }
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));

    let best = scores[0];
    let mut other = -1.0;
    for &(k, r) in &scores {
        if relative_major_root(k) != relative_major_root(best.0) {
            other = r;
            break;
        }
    }

    out.correlation = best.1 as f32;
    out.margin = (best.1 - other) as f32;

    let strong = out.chroma.iter().filter(|&&v| v >= 0.05).count();
    if best.1 >= 0.6 && best.1 - other >= 0.08 && strong >= 3 {
        out.key = Some(best.0);
    }
    out
}

/// The loop key of `channel` (`None` when not known) (`keyfollow::loopKeyOf`).
pub fn loop_key_of(song: &Song, channel: i32) -> Option<LoopKey> {
    if channel < 0 || channel >= song.channels.len() as i32 {
        return None;
    }
    let s = &song.channels[channel as usize].sampler;
    if s.loop_key_root < 0 {
        return None;
    }
    Some(LoopKey {
        root: s.loop_key_root % 12,
        minor: s.loop_key_minor,
    })
}

/// Sets the loop key of `channel` (`None`: not known) and how it was found, then re-tunes the
/// clips that follow (`keyfollow::setLoopKey`).
pub fn set_loop_key(song: &mut Song, channel: i32, key: Option<LoopKey>, source: i32) {
    if channel < 0 || channel >= song.channels.len() as i32 {
        return;
    }
    {
        let s = &mut song.channels.edit()[channel as usize].sampler;
        s.loop_key_root = match key {
            Some(k) => k.root.rem_euclid(12),
            None => -1,
        };
        s.loop_key_minor = key.is_some_and(|k| k.minor);
        s.loop_key_source = if key.is_some() {
            source.clamp(0, 3) as u8
        } else {
            0
        };
    }
    retune_followers(song);
}

/// Switches "follow the project key" on or off for these clips of the current Playlist (indices into
/// `Song::playlist`) and re-tunes them (`keyfollow::setFollow`).
pub fn set_follow(song: &mut Song, clips: &[i32], on: bool) {
    let project = project_key_get(song);
    let Song {
        playlist, channels, ..
    } = song;
    let playlist_len = playlist.len() as i32;
    let list = playlist.edit();
    for &i in clips {
        if i >= 0 && i < playlist_len && list[i as usize].kind == ClipKind::Audio {
            let c = &mut list[i as usize];
            c.follow_key = on;
            retune_clip(c, channels.as_slice(), project);
        }
    }
}

/// The semitones a following clip moves by now (0 when it doesn't follow, or nothing is known)
/// (`keyfollow::shiftOf`).
pub fn shift_of(song: &Song, clip: &Clip) -> i32 {
    let Some(project) = project_key_get(song) else {
        return 0;
    };
    if clip.kind != ClipKind::Audio || !clip.follow_key {
        return 0;
    }
    loop_key_of(song, clip.channel)
        .map_or(0, |key| loop_shift(key.root, key.minor, project))
}

/// Whether dropping a keyed loop in the Simple workflow should ask to set the project key
/// (`keyfollow::asksToSetKey`).
pub fn asks_to_set_key(song: &Song) -> bool {
    project_key_get(song).is_none()
}

/// The project key for a loop key: its root with Major or Minor (`keyfollow::projectKeyFor`).
pub fn project_key_for(key: LoopKey) -> Key {
    Key {
        root: key.root.rem_euclid(12),
        fl_scale: if key.minor { minor_scale() } else { major_scale() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::{ChannelDef, InstrumentKind};
    use lynx_core::song::project::ClipGrid;
    use lynx_midi::keyregions::{fl_scale_named, project_key_set};

    fn chord_loop(chords: &[&[i32]], seconds: f64, rate: f64) -> Vec<f32> {
        let frames = (seconds * rate) as usize;
        let mut out = vec![0.0f32; frames];
        for (i, sample) in out.iter_mut().enumerate() {
            let chord = chords[i * chords.len() / frames];
            let t = i as f64 / rate;
            let beat = t % 0.5;
            let mut v = 0.0;
            for &k in chord {
                let f = 440.0 * 2.0f64.powf((k - 69) as f64 / 12.0);
                for h in 1..=6 {
                    v += (2.0 * std::f64::consts::PI * f * h as f64 * t).sin() / (h * h) as f64;
                }
            }
            *sample = (0.08 * v * (1.0 - (-beat * 60.0).exp())) as f32;
        }
        out
    }

    fn tone(f0: f64, seconds: f64, rate: f64) -> Vec<f32> {
        let frames = (seconds * rate) as usize;
        let mut out = vec![0.0f32; frames];
        for (i, sample) in out.iter_mut().enumerate() {
            let t = i as f64 / rate;
            let mut v = 0.0;
            for h in 1..=6 {
                v += (2.0 * std::f64::consts::PI * f0 * h as f64 * t).sin() / h as f64;
            }
            *sample = (0.25 * v * (t * 200.0).min(1.0)) as f32;
        }
        out
    }

    #[test]
    fn simple190ds_key_detected_from_the_audio() {
        let cases: &[(i32, bool, &[&[i32]])] = &[
            (7, true, &[&[55, 58, 62], &[51, 55, 58], &[53, 57, 60], &[55, 58, 62]]), // G minor
            (4, true, &[&[52, 55, 59, 64], &[48, 52, 55, 60], &[50, 54, 57, 62], &[52, 55, 59, 64]]), // E minor
            (0, false, &[&[48, 52, 55], &[53, 57, 60], &[55, 59, 62], &[48, 52, 55]]), // C major
            (2, false, &[&[50, 54, 57], &[55, 59, 62], &[57, 61, 64], &[50, 54, 57]]), // D major
            (9, true, &[&[57, 60, 64], &[53, 57, 60], &[52, 56, 59], &[57, 60, 64]]), // A minor (harmonic V)
            (3, false, &[&[51, 55, 58], &[56, 60, 63], &[58, 62, 65], &[51, 55, 58]]), // Eb major
        ];

        let mut exact = 0;
        for &(root, minor, chords) in cases {
            let buf = chord_loop(chords, 4.0, 48000.0);
            let d = detect_key(&buf, None, 48000.0);
            let key = d.key.expect("expected a detected key");
            assert_eq!(
                relative_major_root(key),
                relative_major_root(LoopKey { root, minor })
            );
            if key.root == root && key.minor == minor {
                exact += 1;
            }
        }
        assert!(exact >= 5);

        // No key: noise, a drum loop, a single pure tone, silence, a file too short
        let mut seed = 190u32;
        let mut next_rand = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) & 0xffff) as f32 / 65536.0 - 0.5
        };

        let noise: Vec<f32> = (0..192000).map(|_| next_rand()).collect();
        assert!(detect_key(&noise, None, 48000.0).key.is_none());

        let drums: Vec<f32> = (0..192000)
            .map(|i| {
                let t = (i % 24000) as f64 / 48000.0;
                let w = next_rand() as f64;
                let kick = (2.0 * std::f64::consts::PI * (50.0 * t + 1.5 * (1.0 - (-t * 40.0).exp()))).sin()
                    * (-t * 9.0).exp();
                let snare = if (i / 24000) % 2 == 1 {
                    w * (-t * 20.0).exp()
                } else {
                    0.0
                };
                (kick + snare) as f32
            })
            .collect();
        assert!(detect_key(&drums, None, 48000.0).key.is_none());

        let pure_tone = tone(440.0, 4.0, 48000.0);
        assert!(detect_key(&pure_tone, None, 48000.0).key.is_none());

        let silence = vec![0.0f32; 96000];
        assert!(detect_key(&silence, None, 48000.0).key.is_none());

        let short_one = vec![0.1f32; 1000];
        assert!(detect_key(&short_one, None, 48000.0).key.is_none());
    }

    #[test]
    fn simple190ds_loops_follow_the_project_key() {
        let g_minor = Key {
            root: 7,
            fl_scale: fl_scale_named("Minor Natural (Aeolian)"),
        };
        let a_minor = Key {
            root: 9,
            fl_scale: fl_scale_named("Minor Natural (Aeolian)"),
        };
        let c_major = Key {
            root: 0,
            fl_scale: fl_scale_named("Major (Ionian)"),
        };

        assert_eq!(loop_shift(2, true, g_minor), 5);
        assert_eq!(loop_shift(9, true, c_major), 0);
        assert_eq!(loop_shift(7, false, c_major), 5);
        assert_eq!(loop_shift(6, false, c_major), -6);

        let mut s = Song::default();
        assert!(asks_to_set_key(&s));
        for _ in 0..2 {
            s.channels.push(ChannelDef {
                instrument: InstrumentKind::AudioClip,
                ..Default::default()
            });
        }
        set_loop_key(&mut s, 0, Some(LoopKey { root: 2, minor: true }), 1);
        set_loop_key(&mut s, 1, Some(LoopKey { root: 7, minor: true }), 2);

        let a = Clip {
            kind: ClipKind::Audio,
            channel: 0,
            ..Default::default()
        };
        let b = Clip {
            kind: ClipKind::Audio,
            channel: 1,
            pitch: 1.0,
            ..Default::default()
        };
        let pat = Clip {
            kind: ClipKind::Pattern,
            ..Default::default()
        };
        s.playlist.push(a);
        s.playlist.push(b);
        s.playlist.push(pat);

        // Nothing follows yet
        project_key_set(&mut s, Some(g_minor));
        assert!(!asks_to_set_key(&s));
        assert_eq!(s.playlist[0].pitch, 0.0);
        assert_eq!(s.playlist[1].pitch, 1.0);

        set_follow(&mut s, &[0, 1, 2], true);
        assert!(s.playlist[0].follow_key && s.playlist[1].follow_key && !s.playlist[2].follow_key);
        assert_eq!(s.playlist[0].key_shift, 5);
        assert_eq!(s.playlist[0].pitch, 5.0);
        assert_eq!(s.playlist[1].key_shift, 0);
        assert_eq!(s.playlist[1].pitch, 1.0);
        assert_eq!(shift_of(&s, &s.playlist[0]), 5);

        project_key_set(&mut s, Some(a_minor));
        assert_eq!(s.playlist[0].key_shift, -5);
        assert_eq!(s.playlist[0].pitch, -5.0);
        assert_eq!(s.playlist[1].key_shift, 2);
        assert_eq!(s.playlist[1].pitch, 3.0);

        project_key_set(&mut s, None);
        assert_eq!(s.playlist[0].key_shift, 0);
        assert_eq!(s.playlist[0].pitch, 0.0);
        assert_eq!(s.playlist[1].pitch, 1.0);

        project_key_set(&mut s, Some(a_minor));
        set_follow(&mut s, &[1], false);
        assert_eq!(s.playlist[1].key_shift, 0);
        assert_eq!(s.playlist[1].pitch, 1.0);
        assert!(!s.playlist[1].follow_key);

        set_loop_key(&mut s, 0, Some(LoopKey { root: 4, minor: true }), 3);
        assert_eq!(s.playlist[0].key_shift, 5);
        assert_eq!(s.channels[0].sampler.loop_key_source, 3);

        set_loop_key(&mut s, 0, None, 0);
        assert_eq!(s.playlist[0].key_shift, 0);
        assert_eq!(s.playlist[0].pitch, 0.0);
        assert!(s.playlist[0].follow_key);

        // ±12 pitch clamp
        set_loop_key(&mut s, 0, Some(LoopKey { root: 4, minor: true }), 3);
        s.playlist.edit()[0].pitch = 10.0 + s.playlist[0].key_shift as f32;
        project_key_set(&mut s, Some(a_minor));
        project_key_set(&mut s, Some(g_minor));
        assert_eq!(s.playlist[0].pitch, 12.0);
        assert_eq!(s.playlist[0].key_shift, 2);
        set_follow(&mut s, &[0], false);
        assert_eq!(s.playlist[0].pitch, 10.0);

        // Clip grid moves too
        let mut g = Song::default();
        g.channels.push(ChannelDef::default());
        set_loop_key(&mut g, 0, Some(LoopKey { root: 2, minor: true }), 1);
        let grid_clip = Clip {
            kind: ClipKind::Audio,
            channel: 0,
            follow_key: true,
            ..Default::default()
        };
        g.clip_grid = Some(ClipGrid {
            clips: vec![grid_clip],
            ..Default::default()
        });
        project_key_set(&mut g, Some(g_minor));
        assert_eq!(g.clip_grid.as_ref().unwrap().clips[0].key_shift, 5);
    }

    #[test]
    fn simple190ds_key_name_and_project_key_for() {
        assert_eq!(key_name(LoopKey { root: 2, minor: true }), "D minor");
        assert_eq!(key_name(LoopKey { root: 6, minor: false }), "F# major");
        let k = project_key_for(LoopKey { root: 2, minor: true });
        assert_eq!(k.root, 2);
        assert_eq!(k.fl_scale, minor_scale());
    }
}
