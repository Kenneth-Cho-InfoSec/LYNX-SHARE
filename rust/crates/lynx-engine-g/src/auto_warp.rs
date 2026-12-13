//! Port of `src/core/AutoWarp.h` / `AutoWarp.cpp`.
//!
//! Auto-warp: the warp markers that lock a sample to the song's beat. A loop (up to a minute) gets two markers: the
//! file's start and its last whole beat, one tempo. A longer recording gets a marker on the first beat of each bar, on
//! beats tracked through the whole file (dynamic programming over the onset curve) and moved onto the nearest attack.

use lynx_engine::time_stretch::{SampleData, detect_attacks};

use crate::tempo_detect;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub song_bpm: f64,  // a loop too short to read a tempo from: its length in a power of two of beats at this tempo
    pub known_bpm: f64, // the sample's tempo when known (its file name, ACID data); 0 = detected
    pub beats_per_bar: f64,
    pub track_bars: f64, // a recording over a minute and at least this many bars: the markers follow its bars
}

impl Default for Options {
    fn default() -> Self {
        Self { song_bpm: 120.0, known_bpm: 0.0, beats_per_bar: 4.0, track_bars: 8.0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Result {
    pub markers: Vec<lynx_core::song::WarpPoint>, // seconds → beats, increasing; empty = nothing to lock to (silence)
    pub bpm: f64,                                // the tempo the markers start from
    pub first_beat: f64,                         // seconds: where beat 0 is
    pub tracked: bool,                           // one marker per bar (a long sample)
}

// The attacks (seconds): TimeStretch's detector.
fn attacks_of(mono: &[f32], sample_rate: f64) -> Vec<f64> {
    detect_attacks(mono, sample_rate, 6.0).into_iter().map(|a| a as f64 / sample_rate).collect()
}

// The tempo: known, else a loop up to a minute as a power of two of beats nearest the song's tempo, else detected.
fn tempo_of(s: &SampleData, o: &Options, seconds: f64, from_length: &mut bool) -> f64 {
    *from_length = false;
    if o.known_bpm > 0.0 {
        return o.known_bpm;
    }
    let song = o.song_bpm.clamp(20.0, 400.0);
    let mut fit = || {
        *from_length = true;
        let beats = (seconds * song / 60.0).max(1.0).log2().round().exp2();
        beats * 60.0 / seconds
    };
    if seconds <= 60.0 {
        return fit();
    }
    let d = tempo_detect::Options { snap_to_length: false, ..Default::default() };
    let r = tempo_detect::detect(&s.left, if s.is_stereo() { Some(&s.right) } else { None }, s.frames() as usize, s.sample_rate, d);
    if r.bpm > 0.0 { r.bpm } else { fit() }
}

pub fn analyse(s: &SampleData, o: Options) -> Result {
    let mut r = Result::default();
    let frames = s.frames();
    if frames < 16 || !(s.sample_rate > 0.0) {
        return r;
    }
    let seconds = frames as f64 / s.sample_rate;
    let mut mono = s.left.clone();
    if s.is_stereo() {
        for i in 0..mono.len() {
            mono[i] = 0.5 * (mono[i] + s.right[i]);
        }
    }
    let attacks = attacks_of(&mono, s.sample_rate);

    let mut from_length = false;
    r.bpm = tempo_of(s, &o, seconds, &mut from_length);
    if !(r.bpm > 0.0) {
        return r;
    }
    let beat = 60.0 / r.bpm;
    let bar = o.beats_per_bar.max(1.0) * beat;

    // beat 0: the file's start; a loop (up to a minute) or a short recording gets two markers
    if from_length || seconds <= 60.0 || seconds / bar < o.track_bars {
        let beats = (seconds / beat + 1.0e-6).floor();
        if beats >= 1.0 {
            r.markers = vec![
                lynx_core::song::WarpPoint { seconds: 0.0, beats: 0.0 },
                lynx_core::song::WarpPoint { seconds: beats * beat, beats },
            ];
        }
        return r;
    }

    // a long recording: beat 0 near its first attack when it starts with silence, else the start; then a marker on the
    // first beat of every bar, on the beats tracked through the whole recording
    r.tracked = true;
    let mut peak = 0.0f64;
    for &v in &mono {
        peak = peak.max(v.abs() as f64);
    }
    if let Some(&first_attack) = attacks.first() {
        let first = frames.min(((first_attack - 0.002) * s.sample_rate) as i64).max(0) as usize;
        let mut before = 0.0f64;
        for &v in &mono[..first] {
            before = before.max(v.abs() as f64);
        }
        if before < 0.01 * peak {
            r.first_beat = first_attack;
        }
    }
    // (onsetCurve rounds its hop to whole frames)
    let hop = (((0.005 * s.sample_rate).round() as i64).max(16) as f64) / s.sample_rate;
    let curve = tempo_detect::onset_curve(&s.left, if s.is_stereo() { Some(&s.right) } else { None }, s.frames() as usize, s.sample_rate, hop);
    // the beats: dynamic programming over the onset curve
    let n = curve.len() as i64;
    let tau = beat / hop;
    let mut score = vec![0.0f64; n as usize];
    let mut from = vec![-1i64; n as usize];
    let mut norm = 0.0f64;
    for &v in &curve {
        norm = norm.max(v as f64);
    }
    norm = if norm > 0.0 { 1.0 / norm } else { 1.0 };
    const TIGHTNESS: f64 = 100.0;
    for i in 0..n {
        let mut best = 0.0;
        let mut arg = -1i64;
        let start = i - (2.0 * tau).ceil() as i64;
        let end = i - (0.5 * tau).floor() as i64;
        for j in start..=end {
            if j < 0 {
                continue;
            }
            let lg = ((i - j) as f64 / tau).ln();
            let v = score[j as usize] - TIGHTNESS * lg * lg;
            if arg < 0 || v > best {
                best = v;
                arg = j;
            }
        }
        score[i as usize] = curve[i as usize] as f64 * norm + if arg >= 0 { best } else { 0.0 };
        from[i as usize] = arg;
    }
    let mut end = n - 1;
    for i in (n - tau.ceil() as i64).max(0)..n {
        if score[i as usize] > score[end as usize] {
            end = i;
        }
    }
    let mut beats = Vec::new();
    let mut i = end;
    while i >= 0 {
        beats.push(i as f64 * hop);
        i = from[i as usize];
    }
    beats.reverse();
    let per_bar = o.beats_per_bar.round().max(1.0) as usize;
    // beat 0 = the tracked beat nearest the first beat; a marker on every bar's first beat from there
    let mut zero = 0usize;
    for k in 0..beats.len() {
        if (beats[k] - r.first_beat).abs() < (beats[zero] - r.first_beat).abs() {
            zero = k;
        }
    }
    if !beats.is_empty() {
        r.first_beat = beats[zero];
    }
    // each marker then moves onto the attack within a sixth of a beat, if any
    let mut next = 0usize;
    let mut local = beat;
    let mut k = zero;
    while k < beats.len() {
        let mut t = beats[k];
        while next < attacks.len() && attacks[next] < t - beat / 6.0 {
            next += 1;
        }
        let mut best_d = beat / 6.0;
        let mut a = next;
        while a < attacks.len() && attacks[a] <= t + beat / 6.0 {
            if (attacks[a] - t).abs() < best_d {
                best_d = (attacks[a] - t).abs();
                t = attacks[a];
            }
            a += 1;
        }
        // its beat: counted from the previous marker at the tempo found so far
        if r.markers.is_empty() {
            r.markers.push(lynx_core::song::WarpPoint { seconds: t, beats: 0.0 });
        } else if t > r.markers.last().unwrap().seconds + 0.5 * beat {
            let steps = ((t - r.markers.last().unwrap().seconds) / local).round().max(1.0);
            let last_beats = r.markers.last().unwrap().beats;
            r.markers.push(lynx_core::song::WarpPoint { seconds: t, beats: last_beats + steps });
            let len = r.markers.len();
            local = (0.7 * local + 0.3 * (t - r.markers[len - 2].seconds) / steps).clamp(0.92 * beat, 1.08 * beat);
        }
        k += per_bar;
    }
    if r.markers.len() < 2 {
        let beats = ((seconds - r.first_beat) / beat + 1.0e-6).floor();
        if beats >= 1.0 {
            r.markers.push(lynx_core::song::WarpPoint { seconds: r.first_beat + beats * beat, beats });
        }
    }
    r
}

/// A tempo written in a file name ("Break Scatty 174 bpm", "loop_128BPM", "90bpm groove"): 40…300, else 0.
pub fn bpm_in_name(name: &str) -> f64 {
    let s = name.to_lowercase();
    let mut at = s.find("bpm");
    while let Some(pos) = at {
        // the number right before "bpm" (a space, '_' or '-' allowed between)
        let bytes = s.as_bytes();
        let mut end = pos;
        while end > 0 && (bytes[end - 1] == b' ' || bytes[end - 1] == b'_' || bytes[end - 1] == b'-') {
            end -= 1;
        }
        let mut begin = end;
        while begin > 0 && (bytes[begin - 1].is_ascii_digit() || bytes[begin - 1] == b'.') {
            begin -= 1;
        }
        if begin != end {
            if let Ok(bpm) = s[begin..end].parse::<f64>() {
                if (40.0..=300.0).contains(&bpm) {
                    return bpm;
                }
            }
        }
        at = s[pos + 3..].find("bpm").map(|p| p + pos + 3);
    }
    0.0
}
