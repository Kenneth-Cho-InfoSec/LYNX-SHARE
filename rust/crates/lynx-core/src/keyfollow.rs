//! Loops follow the project key (round 190ds): an audio file's key is read from its name ("Dm", "G minor", "F#maj",
//! or a bare "C" beside a tempo) or, when the name has none, detected from the audio (a pitch-class profile of its
//! spectrum against major and minor key profiles; percussion and noise give no key); the key is kept on the file's
//! channel (`SamplerSettings::loop_key_*`); each audio clip has a "follow the project key" switch (`Clip::follow_key`)
//! and a following clip is moved to the project key through the clip's own pitch by `crate::projectkey`.
//! Port of `core/KeyFollow.h` + `core/KeyFollow.cpp`. Boundary: the C++ `detectKey` takes the engine's `SampleData`;
//! here it takes the left/right sample slices and the rate directly (this crate owns no sample buffers), with the
//! same mono mix (right absent or the same buffer as left mixes as left alone, through the 0.5 factor).

use crate::projectkey::{self, Key};
use crate::song::clip::ClipKind;
use crate::song::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoopKey {
    pub root: i32, // 0 = C … 11 = B
    pub minor: bool,
}

/// "D minor", "F# major" (English; the UI translates "major" / "minor")
pub fn key_name(key: &LoopKey) -> String {
    format!("{} {}", projectkey::root_name(key.root), if key.minor { "minor" } else { "major" })
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

// "C", "C#", "Db", "Csharp", "Dflat" -> pitch class; the rest of the token after the note goes to `rest`
fn note_of(token: &str) -> Option<(i32, &str)> {
    let bytes = token.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    const NATURAL: [i32; 7] = [9, 11, 0, 2, 4, 5, 7]; // A B C D E F G
    let letter = bytes[0].to_ascii_uppercase();
    if !(b'A'..=b'G').contains(&letter) {
        return None;
    }
    let mut pc = NATURAL[(letter - b'A') as usize];
    let mut i = 1usize;
    let tail = lower(&token[1..]);
    if tail.starts_with("sharp") {
        pc += 1;
        i += 5;
    } else if tail.starts_with("flat") {
        pc -= 1;
        i += 4;
    } else if i < token.len() && bytes[i] == b'#' {
        pc += 1;
        i += 1;
    } else if i < token.len() && bytes[i] == b'b' && (token.len() == 2 || lower(&token[2..]).starts_with('m')) {
        pc -= 1;
        i += 1; // "Bb", "Ebm", "Abmaj" (a 'b' then nothing or a mode word)
    }
    Some((pc.rem_euclid(12), &token[i..]))
}

// m / min / minor -> minor, maj / major -> major, M -> major; None for anything else ("" too)
fn mode_word(word: &str) -> Option<bool> {
    if word == "M" {
        return Some(false);
    }
    let w = lower(word);
    if w == "m" || w == "min" || w == "minor" {
        return Some(true);
    }
    if w == "maj" || w == "major" {
        return Some(false);
    }
    None
}

fn is_tempo_token(t: &str) -> bool {
    // "120", "120bpm", "98BPM"
    let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits < 2 || digits > 3 || (digits < t.len() && lower(&t[digits..]) != "bpm") {
        return false;
    }
    let v: i32 = t[..digits].parse().unwrap_or(0);
    (60..=200).contains(&v)
}

/// The key written in a file's name (without folder; the extension is ignored), or None. Tokens are split at
/// anything but letters, digits and '#'. A token is a key when it is a note (A–G, then #, b, "sharp" or "flat")
/// followed by m / min / minor / maj / major (in the token or as the next token), e.g. "Dm", "Ebmaj", "C#min",
/// "A minor". A bare upper-case note ("C", "F#") counts only when the name also holds a tempo (a number from 60 to
/// 200), as loop packs write "Keys_120_C"; a lower-case note without a mode word never does ("am" is a word).
pub fn key_in_name(file_name: &str) -> Option<LoopKey> {
    let mut name = file_name;
    if let Some(dot) = name.rfind('.') {
        if dot > 0 && name.len() - dot <= 5 {
            name = &name[..dot];
        }
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '#' {
            cur.push(c);
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    // "120Am" / "Am120": a tempo glued to the key is split off
    let mut split: Vec<String> = Vec::new();
    for t in &tokens {
        let bytes = t.as_bytes();
        let d = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if d > 0 && d < t.len() && bytes[d].is_ascii_alphabetic() && lower(&t[d..]) != "bpm" {
            split.push(t[..d].to_string());
            split.push(t[d..].to_string());
            continue;
        }
        let mut e = t.len();
        while e > 0 && bytes[e - 1].is_ascii_digit() {
            e -= 1;
        }
        if e > 0 && e < t.len() && t.len() - e >= 2 {
            split.push(t[..e].to_string());
            split.push(t[e..].to_string());
            continue;
        }
        split.push(t.clone());
    }
    let tokens = split;
    let tempo = tokens.iter().any(|t| is_tempo_token(t));

    let mut bare: Option<LoopKey> = None;
    for i in 0..tokens.len() {
        let Some((pc, rest)) = note_of(&tokens[i]) else { continue };
        let upper = tokens[i].as_bytes()[0].is_ascii_uppercase();
        if !rest.is_empty() {
            if let Some(minor) = mode_word(rest) {
                // "am" alone is a word; "amin" / "aminor" are keys
                if !upper && lower(rest) == "m" {
                    continue;
                }
                return Some(LoopKey { root: pc, minor });
            }
            continue;
        }
        // a note alone: the next token may be its mode ("A minor")
        if i + 1 < tokens.len() {
            if let Some(minor) = mode_word(&tokens[i + 1]) {
                if upper || tokens[i + 1].len() > 1 {
                    return Some(LoopKey { root: pc, minor });
                }
            }
        }
        if upper && tempo && bare.is_none() && tokens[i].len() <= 2 {
            bare = Some(LoopKey { root: pc, minor: false });
        }
    }
    bare
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detection {
    pub key: Option<LoopKey>, // None: no clear key (percussion, noise, too short, too ambiguous)
    pub correlation: f32,      // the best key's profile correlation (−1 … 1)
    pub margin: f32,           // over the best key with other notes (a different relative-major root)
    pub chroma: Vec<f32>,      // the 12 pitch-class weights, C first, normalised to a sum of 1
}

const MAJOR_PROFILE: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR_PROFILE: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

fn correlation(x: &[f64; 12], profile: &[f64; 12], root: i32) -> f64 {
    let (mut mx, mut my) = (0.0, 0.0);
    for i in 0..12 {
        mx += x[i];
        my += profile[i];
    }
    mx /= 12.0;
    my /= 12.0;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        let a = x[((i as i32 + root) % 12) as usize] - mx;
        let b = profile[i] - my;
        sxy += a * b;
        sxx += a * a;
        syy += b * b;
    }
    if sxx > 0.0 && syy > 0.0 { sxy / (sxx * syy).sqrt() } else { 0.0 }
}

fn relative_major_root(k: &LoopKey) -> i32 {
    (k.root + if k.minor { 3 } else { 0 }).rem_euclid(12)
}

// Iterative radix-2 FFT (forward), the magnitudes only matter here: the C++ calls audioedit::fftInPlace(re, im, false).
fn fft_magnitudes(re: &mut [f64], im: &mut [f64]) -> Vec<f64> {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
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
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cwr, mut cwi) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cwr - im[b] * cwi, re[b] * cwi + im[b] * cwr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nextr = cwr * wr - cwi * wi;
                cwi = cwr * wi + cwi * wr;
                cwr = nextr;
            }
        }
        len <<= 1;
    }
    (0..n / 2).map(|k| re[k].hypot(im[k])).collect()
}

/// The key of the audio itself: up to 30 s of it, mixed to mono, as a pitch-class profile (8192-point spectra every
/// 4096 frames, 55 Hz – 2.1 kHz, each bin's magnitude above its neighbourhood's median added to its pitch class),
/// scored against the Krumhansl–Kessler major and minor profiles on the 12 roots. A key is given when the best
/// correlation is at least 0.6 and at least 0.08 above every key with other notes (its relative major / minor has the
/// same notes and the same move, so it doesn't count against it).
/// `right`: the right channel, or None for the same buffer as `left` (mono) — as in the C++ `r == l` case.
pub fn detect_key(left: &[f32], right: Option<&[f32]>, sample_rate: f64) -> Detection {
    let mut out = Detection { chroma: vec![0.0; 12], ..Default::default() };
    let rate = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
    let total = (left.len() as f64).min(rate * 30.0) as usize;
    const N: usize = 8192;
    const HOP: usize = 4096;
    if total < N {
        return out;
    }
    let right = right.filter(|r| r.as_ptr() != left.as_ptr());
    let window: Vec<f64> = (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (N - 1) as f64).cos()).collect();
    let lo = (55.0 * N as f64 / rate).floor() as i32;
    let lo = lo.max(2) as usize;
    let hi = (((N / 2) as i32 - 2).min((2100.0 * N as f64 / rate).ceil() as i32)).max(0) as usize;
    let mut chroma = [0.0f64; 12];
    let mut start = 0usize;
    while start + N <= total {
        let (mut re, mut im) = (vec![0.0f64; N], vec![0.0f64; N]);
        for i in 0..N {
            let l = left[start + i] as f64;
            let x = match right {
                Some(r) if start + i < r.len() => l + r[start + i] as f64,
                Some(_) => l + l,
                None => l + l,
            };
            re[i] = 0.5 * x * window[i];
        }
        let mag = fft_magnitudes(&mut re, &mut im);
        // spectral peaks well above their neighbourhood (noise and drums give few), parabolic frequency
        for k in lo..=hi {
            let m = mag[k];
            if m <= mag[k - 1] || m < mag[k + 1] {
                continue;
            }
            let (mut local, mut count) = (0.0, 0);
            for j in (k.saturating_sub(24).max(1))..=(k + 24).min(N / 2 - 1) {
                if j.abs_diff(k) > 2 {
                    local += mag[j];
                    count += 1;
                }
            }
            local /= count.max(1) as f64;
            if m < 4.0 * local {
                continue;
            }
            let (a, c) = (mag[k - 1], mag[k + 1]);
            let denom = a - 2.0 * m + c;
            let delta = if denom != 0.0 { 0.5 * (a - c) / denom } else { 0.0 };
            let freq = (k as f64 + delta) * rate / N as f64;
            let midi = 69.0 + 12.0 * (freq / 440.0).log2();
            let pc = (midi.round() as i32).rem_euclid(12);
            chroma[pc as usize] += m - local;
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

    let mut scores: Vec<(LoopKey, f64)> = Vec::new();
    for root in 0..12 {
        scores.push((LoopKey { root, minor: false }, correlation(&chroma, &MAJOR_PROFILE, root)));
        scores.push((LoopKey { root, minor: true }, correlation(&chroma, &MINOR_PROFILE, root)));
    }
    scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let best = scores[0];
    let mut other = -1.0;
    for s in &scores {
        if relative_major_root(&s.0) != relative_major_root(&best.0) {
            other = s.1;
            break;
        }
    }
    out.correlation = best.1 as f32;
    out.margin = (best.1 - other) as f32;
    // a pure tone or a single chord also correlates: it needs at least three pitch classes of weight
    let strong = out.chroma.iter().filter(|v| **v >= 0.05).count() as i32;
    if best.1 >= 0.6 && best.1 - other >= 0.08 && strong >= 3 {
        out.key = Some(best.0);
    }
    out
}

/// The loop key of channel `channel` (None when not known)
pub fn loop_key_of(song: &Song, channel: i32) -> Option<LoopKey> {
    if channel < 0 || channel as usize >= song.channels.size() {
        return None;
    }
    let s = &song.channels[channel as usize].sampler;
    if s.loop_key_root < 0 {
        return None;
    }
    Some(LoopKey { root: s.loop_key_root % 12, minor: s.loop_key_minor })
}

/// Sets the loop key of `channel` (None: not known) and how it was found, then re-tunes the clips that follow.
pub fn set_loop_key(song: &mut Song, channel: i32, key: Option<LoopKey>, source: i32) {
    if channel < 0 || channel as usize >= song.channels.size() {
        return;
    }
    {
        let s = &mut song.channels.edit()[channel as usize].sampler;
        s.loop_key_root = key.map(|k| k.root.rem_euclid(12)).unwrap_or(-1);
        s.loop_key_minor = key.map(|k| k.minor).unwrap_or(false);
        s.loop_key_source = if key.is_some() { source.clamp(0, 3) as u8 } else { 0 };
    }
    projectkey::retune_followers(song);
}

/// Switches "follow the project key" on or off for these clips of the current Playlist (indices into
/// `Song::playlist`) and re-tunes them. A clip whose channel has no loop key keeps the switch but doesn't move.
/// (Only the playlist's own clips — the C++ `Song::playlist`, the current arrangement's list.)
pub fn set_follow(song: &mut Song, clips: &[i32], on: bool) {
    let project = projectkey::get(song);
    let loop_keys: Vec<Option<(i32, bool)>> = song
        .channels
        .iter()
        .map(|ch| {
            if ch.sampler.loop_key_root >= 0 {
                Some((ch.sampler.loop_key_root, ch.sampler.loop_key_minor))
            } else {
                None
            }
        })
        .collect();
    for i in clips {
        if *i >= 0 && (*i as usize) < song.playlist.size() && song.playlist[*i as usize].kind == ClipKind::Audio {
            let c = &mut song.playlist.edit()[*i as usize];
            c.follow_key = on;
            let loop_key = if on && c.channel >= 0 {
                loop_keys.get(c.channel as usize).copied().flatten()
            } else {
                None
            };
            projectkey::retune_clip_inner(c, project.as_ref(), loop_key);
        }
    }
}

/// The semitones a following clip moves by now (0 when it doesn't follow, or nothing is known)
pub fn shift_of(song: &Song, clip: &crate::song::clip::Clip) -> i32 {
    let project = projectkey::get(song);
    if clip.kind != ClipKind::Audio || !clip.follow_key {
        return 0;
    }
    let Some(project) = project else { return 0 };
    match loop_key_of(song, clip.channel) {
        Some(key) => projectkey::loop_shift(key.root, key.minor, &project),
        None => 0,
    }
}

/// What a dropped keyed loop does to a project (Simple workflow): with no project key the user is asked whether to
/// set it to the loop's (the loop then plays as it is either way); with a key the loop is moved to it.
pub fn asks_to_set_key(song: &Song) -> bool {
    projectkey::get(song).is_none()
}

/// The project key for a loop key: its root with Major or Minor (FL's scale list)
pub fn project_key_for(key: &LoopKey) -> Key {
    let order = projectkey::common_first(); // Major (Ionian), Minor Natural (Aeolian) first
    Key { root: key.root.rem_euclid(12), fl_scale: order[if key.minor { 1 } else { 0 } as usize] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::clip::Clip;

    fn named(name: &str) -> i32 {
        projectkey::fl_reference_scales().iter().position(|s| s.name == name).map(|i| i as i32).unwrap_or(-1)
    }

    // simple190ds_key_in_the_file_name (SimpleNext190dsTests.inc)
    #[test]
    fn key_in_the_file_name() {
        let cases: &[(&str, Option<LoopKey>)] = &[
            ("Night Pad 120 Gm.wav", Some(LoopKey { root: 7, minor: true })),
            ("DL_102_Dm_Stack.wav", Some(LoopKey { root: 2, minor: true })),
            ("Pluck_120_D_minor.wav", Some(LoopKey { root: 2, minor: true })),
            ("Guitar Loop - F# Major - 95 BPM.wav", Some(LoopKey { root: 6, minor: false })),
            ("Keys_Ebmaj_128.wav", Some(LoopKey { root: 3, minor: false })),
            ("bass_c#min_140.wav", Some(LoopKey { root: 1, minor: true })),
            ("Lead 140bpm Bbm.wav", Some(LoopKey { root: 10, minor: true })),
            ("120Am_vox.wav", Some(LoopKey { root: 9, minor: true })),
            ("Synth Loop 128 C.wav", Some(LoopKey { root: 0, minor: false })),
            ("Brass Csharp minor.aif", Some(LoopKey { root: 1, minor: true })),
            ("Strings A minor.wav", Some(LoopKey { root: 9, minor: true })),
            // no key
            ("Kick 01.wav", None),
            ("Drum Loop 120.wav", None),
            ("I am here.wav", None),
            ("Bass Groove 98.wav", None),
            ("Ambient Texture.wav", None),
            ("Piano C.wav", None),      // a bare note needs a tempo beside it
            ("Cmaj7 stab 120.wav", None), // a chord name, not a key
            ("Vocal take 3.wav", None),
        ];
        for (name, expected) in cases {
            assert_eq!(key_in_name(name), *expected, "key in name {name:?}: got {:?}, expected {:?}", key_in_name(name), expected);
        }
        assert_eq!(key_name(&LoopKey { root: 2, minor: true }), "D minor");
        assert_eq!(key_name(&LoopKey { root: 6, minor: false }), "F# major");
    }

    // simple190ds_loops_follow_the_project_key (the keyfollow half) and the projectKeyFor line of
    // simple190ds_simple_tracks_patterns_and_keyed_loops (SimpleNext190dsTests.inc)
    #[test]
    fn loops_follow_the_project_key() {
        let g_minor = Key { root: 7, fl_scale: named("Minor Natural (Aeolian)") };
        let mut s = Song::default();
        s.channels.push(Default::default());
        s.channels.push(Default::default());
        set_loop_key(&mut s, 0, Some(LoopKey { root: 2, minor: true }), 1); // D minor
        set_loop_key(&mut s, 1, Some(LoopKey { root: 7, minor: true }), 2); // G minor
        assert_eq!(loop_key_of(&s, 0), Some(LoopKey { root: 2, minor: true }));
        assert_eq!(s.channels[0].sampler.loop_key_source, 1);
        let a = Clip { kind: ClipKind::Audio, channel: 0, ..Default::default() };
        let b = Clip { kind: ClipKind::Audio, channel: 1, pitch: 1.0, ..Default::default() };
        let pat = Clip { kind: ClipKind::Pattern, ..Default::default() };
        s.playlist.push(a);
        s.playlist.push(b);
        s.playlist.push(pat);
        // nothing follows yet: nothing moves when the key is set
        projectkey::set(&mut s, Some(g_minor));
        assert_eq!((s.playlist[0].pitch, s.playlist[1].pitch), (0.0, 1.0));
        set_follow(&mut s, &[0, 1, 2], true);
        assert!(s.playlist[0].follow_key && s.playlist[1].follow_key && !s.playlist[2].follow_key); // (a pattern clip: no)
        assert_eq!((s.playlist[0].key_shift, s.playlist[0].pitch), (5, 5.0));
        assert_eq!((s.playlist[1].key_shift, s.playlist[1].pitch), (0, 1.0));
        assert_eq!(shift_of(&s, &s.playlist[0].clone()), 5);
        // the key moves: every follower moves, the user's pitch stays on top
        projectkey::set(&mut s, Some(Key { root: 9, fl_scale: named("Minor Natural (Aeolian)") }));
        assert_eq!((s.playlist[0].key_shift, s.playlist[0].pitch), (-5, -5.0));
        assert_eq!((s.playlist[1].key_shift, s.playlist[1].pitch), (2, 3.0));
        // no key: back to their own keys
        projectkey::set(&mut s, None);
        assert_eq!((s.playlist[0].key_shift, s.playlist[0].pitch), (0, 0.0));
        assert_eq!((s.playlist[1].key_shift, s.playlist[1].pitch), (0, 1.0));
        assert!(asks_to_set_key(&s));
        projectkey::set(&mut s, Some(Key { root: 9, fl_scale: named("Minor Natural (Aeolian)") }));
        assert!(!asks_to_set_key(&s));
        // switched off: its own key again; the loop's key corrected by hand: it moves from there
        set_follow(&mut s, &[1], false);
        assert_eq!((s.playlist[1].key_shift, s.playlist[1].pitch), (0, 1.0));
        assert!(!s.playlist[1].follow_key);
        set_loop_key(&mut s, 0, Some(LoopKey { root: 4, minor: true }), 3); // E minor (the user's)
        assert_eq!(s.playlist[0].key_shift, 5);
        assert_eq!(s.channels[0].sampler.loop_key_source, 3);
        set_loop_key(&mut s, 0, None, 0); // not known: it stays where it is in its own key
        assert_eq!((s.playlist[0].key_shift, s.playlist[0].pitch), (0, 0.0));
        assert!(s.playlist[0].follow_key);
        assert_eq!(loop_key_of(&s, 0), None);
        // out-of-range channel: a no-op
        set_loop_key(&mut s, 99, Some(LoopKey { root: 0, minor: false }), 1);
        assert_eq!(loop_key_of(&s, 99), None);
        // the project key for a loop key: its root, Major or Minor
        let k = project_key_for(&LoopKey { root: 2, minor: true });
        assert_eq!(k.root, 2);
        assert!(projectkey::is_minor(&k));
        assert_eq!(projectkey::fl_reference_scales()[k.fl_scale as usize].name, "Minor Natural (Aeolian)");
        let k = project_key_for(&LoopKey { root: 14, minor: false });
        assert_eq!((k.root, k.fl_scale), (2, named("Major (Ionian)")));
    }

    // chordLoop / tone of SimpleNext190dsTests.inc, mono: the detected-key half of
    // simple190ds_key_detected_from_the_audio (the exact/margin assertions on the clear cases)
    fn chord_loop(chords: &[Vec<i32>], seconds: f64, rate: f64) -> Vec<f32> {
        let frames = (seconds * rate) as usize;
        let mut out = vec![0.0f32; frames];
        for i in 0..frames {
            let chord = &chords[i * chords.len() / frames];
            let t = i as f64 / rate;
            let beat = t % 0.5;
            let mut v = 0.0f64;
            for k in chord.iter() {
                let f = 440.0 * 2f64.powf((*k - 69) as f64 / 12.0);
                for h in 1..=6 {
                    v += (2.0 * std::f64::consts::PI * f * h as f64 * t).sin() / (h * h) as f64;
                }
            }
            out[i] = (0.08 * v * (1.0 - (-beat * 60.0).exp())) as f32;
        }
        out
    }

    fn tone(f0: f64, seconds: f64, rate: f64) -> Vec<f32> {
        let frames = (seconds * rate) as usize;
        (0..frames)
            .map(|i| {
                let t = i as f64 / rate;
                let mut v = 0.0f64;
                for h in 1..=6 {
                    v += (2.0 * std::f64::consts::PI * f0 * h as f64 * t).sin() / h as f64;
                }
                (0.25 * v * (t * 200.0).min(1.0)) as f32
            })
            .collect()
    }

    fn relative(k: &LoopKey) -> i32 {
        (k.root + if k.minor { 3 } else { 0 }).rem_euclid(12)
    }

    // simple190ds_key_detected_from_the_audio (SimpleNext190dsTests.inc)
    #[test]
    fn key_detected_from_the_audio() {
        let rate = 48000.0;
        let cases: Vec<(i32, bool, Vec<Vec<i32>>)> = vec![
            (7, true, vec![vec![55, 58, 62], vec![51, 55, 58], vec![53, 57, 60], vec![55, 58, 62]]),
            (4, true, vec![vec![52, 55, 59, 64], vec![48, 52, 55, 60], vec![50, 54, 57, 62], vec![52, 55, 59, 64]]),
            (0, false, vec![vec![48, 52, 55], vec![53, 57, 60], vec![55, 59, 62], vec![48, 52, 55]]),
            (2, false, vec![vec![50, 54, 57], vec![55, 59, 62], vec![57, 61, 64], vec![55, 59, 62]]),
            (9, true, vec![vec![57, 60, 64], vec![53, 57, 60], vec![52, 56, 59], vec![57, 60, 64]]),
            (3, false, vec![vec![51, 55, 58], vec![56, 60, 63], vec![58, 62, 65], vec![51, 55, 58]]),
        ];
        let mut exact = 0;
        for (root, minor, chords) in &cases {
            let data = chord_loop(chords, 4.0, rate);
            let d = detect_key(&data, None, rate);
            let det = d.key.expect("a clear progression has a key");
            assert_eq!(relative(&det), relative(&LoopKey { root: *root, minor: *minor }), "case root {root} minor {minor}: got {det:?} r={} margin={}", d.correlation, d.margin);
            if det.root == *root && det.minor == *minor {
                exact += 1;
            }
        }
        assert!(exact >= 5, "exact = {exact}");

        // no key: noise, a single pure tone, silence, a file too short
        let mut seed = 190u32;
        let noise: Vec<f32> = (0..192000)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (((seed >> 8) & 0xffff) as f32) / 65536.0 - 0.5
            })
            .collect();
        assert_eq!(detect_key(&noise, None, rate).key, None);
        assert_eq!(detect_key(&tone(440.0, 4.0, rate), None, rate).key, None);
        let silence = vec![0.0f32; 96000];
        assert_eq!(detect_key(&silence, None, rate).key, None);
        assert_eq!(detect_key(&[0.1f32; 1000], None, rate).key, None);
    }
}
