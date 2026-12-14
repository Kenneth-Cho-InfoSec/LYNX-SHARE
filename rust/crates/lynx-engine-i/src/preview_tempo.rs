//! The Browser's "Preview in time". Port of `src/core/PreviewTempo.h`.
//!
//! A loop auditioned in the Browser plays stretched to the project's tempo and,
//! while the transport plays, starts on the next beat. The file's tempo comes
//! from its ACID beat count, its file name, or LYNX's tempo detection (in that
//! order). A file with no usable tempo plays as it always did.

use lynx_engine::time_stretch::SampleData;
use lynx_engine_g::{auto_warp, tempo_detect};

use crate::tempo_markers::PPQ;

/// Where a file's preview tempo came from (`previewtempo::Source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    None,
    /// The file's ACID beat count.
    Acid,
    /// The file name.
    Name,
    /// LYNX's tempo detection.
    Detected,
}

/// The tempo found for a file (`previewtempo::Found`). `bpm == 0.0` means no
/// usable tempo: the file plays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Found {
    pub bpm: f64,
    pub source: Source,
}

pub const MIN_BPM: f64 = 40.0;
pub const MAX_BPM: f64 = 300.0;
/// Longer files are a song or a take, not a loop.
pub const MAX_LOOP_SECONDS: f64 = 70.0;
/// Shorter files are not analysed (one-shots).
pub const MIN_DETECT_SECONDS: f64 = 2.0;
/// How much the pulse must stand out (`tempodetect::Result::confidence`).
pub const MIN_DETECT_CONFIDENCE: f64 = 0.35;

/// "… 98 bpm …" (`autowarp::bpmInName`), "bpm98" / "BPM_98", or 0.
pub fn explicit_name_tempo(name: &str) -> f64 {
    let bpm = auto_warp::bpm_in_name(name);
    if bpm > 0.0 {
        return bpm;
    }
    let s = name.to_lowercase();
    let bytes = s.as_bytes();
    let mut at = s.find("bpm");
    while let Some(pos) = at {
        let mut begin = pos + 3;
        while begin < s.len() && matches!(bytes[begin], b' ' | b'_' | b'-') {
            begin += 1;
        }
        let mut end = begin;
        while end < s.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
            end += 1;
        }
        if end == begin {
            at = s[pos + 3..].find("bpm").map(|p| p + pos + 3);
            continue;
        }
        if let Ok(bpm) = s[begin..end].parse::<f64>() {
            if (MIN_BPM..=MAX_BPM).contains(&bpm) {
                return bpm;
            }
        }
        at = s[pos + 3..].find("bpm").map(|p| p + pos + 3);
    }
    0.0
}

/// A whole number from 60 to 200 standing alone between separators ("Dm7",
/// "808s", "4bars" do not count), or 0.
pub fn bare_name_tempo(stem: &str) -> f64 {
    let bytes = stem.as_bytes();
    let mut i = 0;
    while i < stem.len() {
        if !bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let mut end = i;
        let mut digits = true;
        while end < stem.len() && bytes[end].is_ascii_alphanumeric() {
            digits = bytes[end].is_ascii_digit() && digits;
            end += 1;
        }
        if digits && (2..=3).contains(&(end - i)) {
            if let Ok(bpm) = stem[i..end].parse::<i32>() {
                if (60..=200).contains(&bpm) {
                    return bpm as f64;
                }
            }
        }
        i = end;
    }
    0.0
}

/// How far `beats` is from a whole number of beats (`previewtempo::offBeat`).
#[inline]
pub fn off_beat(beats: f64) -> f64 {
    (beats - beats.round()).abs()
}

/// The tempo in a file name for a file of `seconds` (0 = none). `name` may
/// carry its extension.
pub fn name_tempo(name: &str, seconds: f64) -> f64 {
    let stem = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    };
    let bpm = explicit_name_tempo(stem);
    if bpm > 0.0 {
        // (says "bpm": a loop with a tail counts; under a beat is a hit)
        return if seconds * bpm / 60.0 >= 1.0 { bpm } else { 0.0 };
    }
    let bpm = bare_name_tempo(stem);
    if bpm > 0.0 {
        // a bare number may be anything ("Snare 100"): only when the file is
        // that many whole beats, two or more
        let beats = seconds * bpm / 60.0;
        if beats >= 1.9 && off_beat(beats) <= 0.06 {
            return bpm;
        }
    }
    0.0
}

/// The tempo ACID / the name give, without reading the audio (cheap: the
/// message thread may call it).
pub fn quick(sample: &SampleData, name: &str) -> Found {
    if sample.frames() == 0 || !(sample.sample_rate > 0.0) {
        return Found::default();
    }
    let seconds = sample.frames() as f64 / sample.sample_rate;
    if seconds > MAX_LOOP_SECONDS {
        return Found::default();
    }
    if sample.acid_beats > 0.0 {
        let bpm = sample.acid_beats as f64 * 60.0 / seconds;
        if (MIN_BPM..=MAX_BPM).contains(&bpm) {
            return Found { bpm, source: Source::Acid };
        }
    }
    let bpm = name_tempo(name, seconds);
    if bpm > 0.0 {
        return Found { bpm, source: Source::Name };
    }
    Found::default()
}

/// Whether the audio itself is worth analysing when [`quick`] found nothing.
pub fn worth_detecting(sample: &SampleData) -> bool {
    if sample.frames() == 0 || !(sample.sample_rate > 0.0) {
        return false;
    }
    let seconds = sample.frames() as f64 / sample.sample_rate;
    (MIN_DETECT_SECONDS..=MAX_LOOP_SECONDS).contains(&seconds)
}

/// LYNX's tempo detection, kept only for a loop of whole beats with a clear
/// pulse (reads the audio: a worker thread).
pub fn detect(sample: &SampleData) -> Found {
    if !worth_detecting(sample) {
        return Found::default();
    }
    let right = if sample.is_stereo() { Some(sample.right_data()) } else { None };
    let result = tempo_detect::detect(
        sample.left_data(),
        right,
        sample.frames() as usize,
        sample.sample_rate,
        tempo_detect::Options::default(),
    );
    if !(MIN_BPM..=MAX_BPM).contains(&result.bpm) || result.confidence < MIN_DETECT_CONFIDENCE {
        return Found::default();
    }
    if result.beats < 3.9 || off_beat(result.beats) > 0.04 {
        return Found::default();
    }
    Found { bpm: result.bpm, source: Source::Detected }
}

/// [`quick`], then [`detect`].
pub fn find(sample: &SampleData, name: &str) -> Found {
    let found = quick(sample, name);
    if found.bpm > 0.0 {
        return found;
    }
    detect(sample)
}

/// The stretch that brings a file of `file_bpm` to `project_bpm`: output length
/// / input length.
///
/// Up to one and a half times faster or slower the file simply takes the
/// project's tempo. Beyond that its tempo is read an octave up or down,
/// whichever is nearer, so a 70 BPM loop in a 140 BPM song plays as it is
/// (half-time) instead of twice as fast. 1 = nothing to do (no usable tempo, or
/// within 0.1%: no stretch at all).
pub fn stretch_ratio(file_bpm: f64, project_bpm: f64) -> f64 {
    if !(file_bpm > 0.0) || !(project_bpm > 0.0) {
        return 1.0;
    }
    let mut ratio = file_bpm / project_bpm;
    if ratio > 1.5 || ratio < 1.0 / 1.5 {
        while ratio > 1.41421356237 {
            ratio *= 0.5;
        }
        while ratio < 0.70710678118 {
            ratio *= 2.0;
        }
    }
    if (ratio - 1.0).abs() < 0.001 {
        1.0
    } else {
        ratio
    }
}

/// How many samples from the start of a block until the next beat is heard.
/// `position_ticks` is the transport at the block's start, `latency_samples`
/// the PDC delay of what is heard. 0 = on a beat now.
pub fn samples_to_next_beat(position_ticks: f64, ticks_per_sample: f64, latency_samples: i32) -> f64 {
    if !(ticks_per_sample > 0.0) {
        return 0.0;
    }
    let ppq = PPQ as f64;
    let heard = position_ticks - latency_samples as f64 * ticks_per_sample;
    let mut phase = heard % ppq;
    if phase < 0.0 {
        phase += ppq;
    }
    if phase < 1.0e-9 {
        return 0.0;
    }
    (ppq - phase) / ticks_per_sample
}

#[cfg(test)]
mod tests {
    use super::*;

    // a drum-like loop of `beats` beats at `bpm`: a kick on each beat, a noise
    // hat between, over a quiet tone
    fn drum_loop(bpm: f64, beats: i32, rate: f64, tail_seconds: f64) -> SampleData {
        let mut d = SampleData { sample_rate: rate, ..SampleData::default() };
        let n = (((beats as f64 * 60.0 / bpm) + tail_seconds) * rate).round() as usize;
        d.left.resize(n, 0.0);
        let mut seed: u32 = 7;
        let beat = 60.0 / bpm * rate;
        for b in 0..beats * 2 {
            let start = (b as f64 * beat * 0.5).round() as usize;
            let kick = b % 2 == 0;
            let count = (0.12 * rate) as usize;
            for i in 0..count {
                if start + i >= n {
                    break;
                }
                let t = i as f64 / rate;
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 / 8388608.0 - 1.0;
                d.left[start + i] += if kick {
                    (0.8 * (-t * 30.0).exp()
                        * (std::f64::consts::TAU * (50.0 + 80.0 * (-t * 40.0).exp()) * t).sin()) as f32
                } else {
                    0.25 * noise * (-t * 90.0).exp() as f32
                };
            }
        }
        for i in 0..n {
            d.left[i] += (0.1 * (std::f64::consts::TAU * 110.0 * i as f64 / rate).sin()) as f32;
        }
        d
    }

    // tests/AudioX190aqTests.inc: audiox190aq_preview_tempo_from_the_name
    #[test]
    fn preview_tempo_from_the_name() {
        // "bpm" beside a number, either side, any case; the file must be a beat long or more
        assert_eq!(name_tempo("Break Scatty 174 bpm.wav", 4.0), 174.0);
        assert_eq!(name_tempo("loop_128BPM.wav", 7.5), 128.0);
        assert_eq!(name_tempo("BPM_98 groove.flac", 4.0), 98.0);
        assert_eq!(name_tempo("bpm140-top.wav", 3.0), 140.0);
        assert_eq!(name_tempo("Kick 120 bpm.wav", 0.3), 0.0); // a hit cut from a 120 BPM kit
        assert_eq!(name_tempo("Riser 500bpm.wav", 4.0), 0.0); // out of range
        // a bare number: only when the file is that many whole beats (two or more)
        assert_eq!(name_tempo("Loop_128_Am.wav", 7.5), 128.0); // 16 beats
        assert_eq!(name_tempo("Drums 120 A.wav", 2.0), 120.0); // 4 beats
        assert_eq!(name_tempo("Snare 100.wav", 0.35), 0.0); // a one-shot with a number
        assert_eq!(name_tempo("Pad 100.wav", 3.1), 0.0); // 5.17 beats: not a loop at that tempo
        assert_eq!(name_tempo("808 Sub.wav", 2.0), 0.0);
        assert_eq!(name_tempo("Dm7 chord 4bars.wav", 8.0), 0.0);
        assert_eq!(name_tempo("Vocal take 12.wav", 8.0), 0.0);

        // ACID first, then the name; a file longer than a loop has none
        let mut s = SampleData { sample_rate: 48000.0, ..SampleData::default() };
        s.left.resize(96000, 0.0); // 2 s
        s.acid_beats = 4.0;
        let found = quick(&s, "Loop 90 bpm.wav");
        assert_eq!(found.source, Source::Acid);
        assert!((found.bpm - 120.0).abs() < 1.0e-9);
        s.acid_beats = 0.0;
        let found = quick(&s, "Loop 90 bpm.wav");
        assert_eq!((found.source, found.bpm), (Source::Name, 90.0));
        let found = quick(&s, "Loop.wav");
        assert_eq!((found.source, found.bpm), (Source::None, 0.0));
        s.acid_beats = 0.25; // 7.5 BPM: not a usable tempo
        assert_eq!(quick(&s, "Loop.wav").bpm, 0.0);
        s.left.resize(48000 * 80, 0.0); // 80 s: a song or a take
        s.acid_beats = 160.0;
        assert_eq!(quick(&s, "Song 120 bpm.wav").bpm, 0.0);
        assert!(!worth_detecting(&s));
        s.left.resize(48000, 0.0); // 1 s: too short to analyse
        assert!(!worth_detecting(&s));
    }

    // tests/AudioX190aqTests.inc: audiox190aq_preview_tempo_detected_only_for_loops
    #[test]
    fn preview_tempo_detected_only_for_loops() {
        // a 4-bar drum loop with no tempo in its name: LYNX's detection finds it
        let lp = drum_loop(120.0, 16, 44100.0, 0.0);
        let found = find(&lp, "Drums.wav");
        assert_eq!(found.source, Source::Detected);
        assert!((found.bpm - 120.0).abs() < 0.3);
        let slow = drum_loop(90.0, 16, 48000.0, 0.0);
        assert!((find(&slow, "Groove.wav").bpm - 90.0).abs() < 0.3);

        // not a loop of whole beats (a tail after it), a decaying tone, silence:
        // no tempo, they play as they are
        let tail = drum_loop(120.0, 8, 44100.0, 0.7);
        assert_eq!(find(&tail, "Tail.wav").bpm, 0.0);
        let mut tone = SampleData { sample_rate: 44100.0, ..SampleData::default() };
        tone.left.resize(44100 * 3, 0.0);
        for i in 0..tone.left.len() {
            tone.left[i] = (0.7 * (-(i as f64) / 44100.0 * 1.5).exp()
                * (std::f64::consts::TAU * 220.0 * i as f64 / 44100.0).sin()) as f32;
        }
        assert_eq!(find(&tone, "Bell.wav").bpm, 0.0);
        let silence = SampleData { sample_rate: 44100.0, left: vec![0.0; 44100 * 4], ..SampleData::default() };
        assert_eq!(find(&silence, "Nothing.wav").bpm, 0.0);
    }

    // tests/AudioX190aqTests.inc: audiox190aq_preview_stretch_ratio_and_beat_start
    #[test]
    fn preview_stretch_ratio_and_beat_start() {
        assert!((stretch_ratio(120.0, 140.0) - 120.0 / 140.0).abs() < 1.0e-12); // faster: shorter
        assert!((stretch_ratio(174.0, 140.0) - 174.0 / 140.0).abs() < 1.0e-12);
        assert!((stretch_ratio(90.0, 128.0) - 90.0 / 128.0).abs() < 1.0e-12); // up to 1.5 times: the project's tempo
        assert_eq!(stretch_ratio(128.0, 128.0), 1.0);
        assert_eq!(stretch_ratio(128.05, 128.0), 1.0); // within 0.1%: untouched
        assert_eq!(stretch_ratio(70.0, 140.0), 1.0); // half-time: as it is
        assert!((stretch_ratio(87.0, 140.0) - 174.0 / 140.0).abs() < 1.0e-12); // read an octave up
        assert!((stretch_ratio(170.0, 80.0) - 85.0 / 80.0).abs() < 1.0e-12); // read an octave down
        assert_eq!(stretch_ratio(0.0, 140.0), 1.0);
        assert_eq!(stretch_ratio(120.0, 0.0), 1.0);
        for file in [40.0, 61.0, 87.0, 99.0, 133.0, 174.0, 300.0] {
            for project in [60.0, 95.0, 128.0, 140.0, 175.0] {
                let r = stretch_ratio(file, project);
                assert!(r >= 1.0 / 1.5 - 1.0e-9 && r <= 1.5 + 1.0e-9);
            }
        }

        // the stretch itself (LYNX's own stretcher): the loop comes out at the
        // project's tempo, the same pitch
        use lynx_engine::time_stretch::{time_stretch, StretchMethod, StretchOptions};
        let lp = drum_loop(120.0, 16, 44100.0, 0.0);
        let ratio = stretch_ratio(120.0, 140.0);
        let out = time_stretch(&lp, ratio, StretchMethod::General, 0.0, &StretchOptions::default());
        let out = out.expect("stretch");
        assert!((out.frames() as f64 - lp.frames() as f64 * ratio).abs() < 4.0);
        assert_eq!(out.sample_rate, lp.sample_rate);
        assert!((detect(&out).bpm - 140.0).abs() < 0.5, "got {}", detect(&out).bpm); // 16 beats in 6.857 s

        // the start: how long until the next beat is heard (960 ticks per
        // beat; 0.04 ticks per sample = 120 BPM at 48 kHz)
        assert_eq!(samples_to_next_beat(0.0, 0.04, 0), 0.0);
        assert_eq!(samples_to_next_beat(1920.0, 0.04, 0), 0.0);
        assert!((samples_to_next_beat(480.0, 0.04, 0) - 12000.0).abs() < 1.0e-6);
        assert!((samples_to_next_beat(959.0, 0.04, 0) - 25.0).abs() < 1.0e-6);
        assert!((samples_to_next_beat(480.0, 0.04, 100) - 12100.0).abs() < 1.0e-6); // what is heard is 100 samples behind
        assert!((samples_to_next_beat(0.0, 0.04, 100) - 100.0).abs() < 1.0e-6); // (before the song's first beat is heard)
        assert_eq!(samples_to_next_beat(480.0, 0.0, 0), 0.0); // stopped tempo: now
    }
}
