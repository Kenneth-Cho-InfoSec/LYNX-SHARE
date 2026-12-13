//! The Browser's "Preview in time". Port of `src/core/PreviewTempo.h`.
//!
//! Computes a loop's tempo from ACID beat count or its file name, decides whether audio
//! analysis is worthwhile, filters a tempo detector's result for loop-worthiness, computes the
//! octave-folded stretch ratio to match the project tempo, and computes beat-synced start delay.

use lynx_core::song::meter::PPQ;

pub use crate::loop_keywords::{bare_name_tempo, explicit_name_tempo};

pub const MIN_BPM: f64 = 40.0;
pub const MAX_BPM: f64 = 300.0;
/// Longer files are treated as a song or a take, not a loop.
pub const MAX_LOOP_SECONDS: f64 = 70.0;
/// Shorter files are not analysed (one-shots).
pub const MIN_DETECT_SECONDS: f64 = 2.0;
/// Minimum pulse confidence (`tempodetect::Result::confidence`).
pub const MIN_DETECT_CONFIDENCE: f64 = 0.35;

/// Where a file's preview tempo came from (`previewtempo::Source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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

/// Result of tempo lookup (`previewtempo::Found`). `bpm == 0.0` means no usable tempo.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Found {
    pub bpm: f64,
    pub source: Source,
}

/// How far `beats` is from a whole number of beats (`previewtempo::offBeat`).
#[inline]
pub fn off_beat(beats: f64) -> f64 {
    (beats - beats.round()).abs()
}

/// The tempo in a file name for a file of `seconds` (`0.0` = none) (`previewtempo::nameTempo`).
/// `name` may carry its extension.
pub fn name_tempo(name: &str, seconds: f64) -> f64 {
    let stem = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    };
    let bpm = explicit_name_tempo(stem);
    if bpm > 0.0 {
        return if seconds * bpm / 60.0 >= 1.0 { bpm } else { 0.0 };
    }
    let bpm = bare_name_tempo(stem);
    if bpm > 0.0 {
        let beats = seconds * bpm / 60.0;
        if beats >= 1.9 && off_beat(beats) <= 0.06 {
            return bpm;
        }
    }
    0.0
}

/// The tempo ACID / the name give, without reading the audio (`previewtempo::quick`).
pub fn quick(frames: usize, sample_rate: f64, acid_beats: f32, name: &str) -> Found {
    if frames == 0 || !(sample_rate > 0.0) {
        return Found::default();
    }
    let seconds = frames as f64 / sample_rate;
    if seconds > MAX_LOOP_SECONDS {
        return Found::default();
    }
    if acid_beats > 0.0 {
        let bpm = (acid_beats as f64) * 60.0 / seconds;
        if (MIN_BPM..=MAX_BPM).contains(&bpm) {
            return Found {
                bpm,
                source: Source::Acid,
            };
        }
    }
    let bpm = name_tempo(name, seconds);
    if bpm > 0.0 {
        return Found {
            bpm,
            source: Source::Name,
        };
    }
    Found::default()
}

/// Whether the audio itself is worth analysing when [`quick`] found nothing
/// (`previewtempo::worthDetecting`).
pub fn worth_detecting(frames: usize, sample_rate: f64) -> bool {
    if frames == 0 || !(sample_rate > 0.0) {
        return false;
    }
    let seconds = frames as f64 / sample_rate;
    (MIN_DETECT_SECONDS..=MAX_LOOP_SECONDS).contains(&seconds)
}

/// Filters a tempo detector's output (`bpm`, `confidence`, `beats`) for loop-worthiness
/// (`previewtempo::detect` decision logic).
pub fn accept_detection(
    frames: usize,
    sample_rate: f64,
    bpm: f64,
    confidence: f64,
    beats: f64,
) -> Found {
    if !worth_detecting(frames, sample_rate) {
        return Found::default();
    }
    if !(MIN_BPM..=MAX_BPM).contains(&bpm) || confidence < MIN_DETECT_CONFIDENCE {
        return Found::default();
    }
    if beats < 3.9 || off_beat(beats) > 0.04 {
        return Found::default();
    }
    Found {
        bpm,
        source: Source::Detected,
    }
}

/// The stretch that brings a file of `file_bpm` to `project_bpm`: output length / input length
/// (`previewtempo::stretchRatio`).
///
/// Up to 1.5x faster or slower the file simply takes the project's tempo. Beyond that, its tempo
/// is octave-folded (half-time or double-time) to whichever is nearer. Returns `1.0` if either
/// tempo is non-positive or the ratio is within 0.1%.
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

/// How many samples from the start of a block until the next beat is heard
/// (`previewtempo::samplesToNextBeat`). `0.0` = on a beat now.
pub fn samples_to_next_beat(
    position_ticks: f64,
    ticks_per_sample: f64,
    latency_samples: i32,
) -> f64 {
    if !(ticks_per_sample > 0.0) {
        return 0.0;
    }
    let ppq = PPQ as f64;
    let heard = position_ticks - (latency_samples as f64) * ticks_per_sample;
    let mut phase = heard % ppq;
    if phase < 0.0 {
        phase += ppq;
    }
    if phase < 1.0e-9 {
        0.0
    } else {
        (ppq - phase) / ticks_per_sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audiox190aq_preview_tempo_from_the_name() {
        // "bpm" beside a number, either side, any case; the file must be a beat long or more
        assert_eq!(name_tempo("Break Scatty 174 bpm.wav", 4.0), 174.0);
        assert_eq!(name_tempo("loop_128BPM.wav", 7.5), 128.0);
        assert_eq!(name_tempo("BPM_98 groove.flac", 4.0), 98.0);
        assert_eq!(name_tempo("bpm140-top.wav", 3.0), 140.0);
        assert_eq!(name_tempo("Kick 120 bpm.wav", 0.3), 0.0);
        assert_eq!(name_tempo("Riser 500bpm.wav", 4.0), 0.0);

        // a bare number: only when the file is that many whole beats (two or more)
        assert_eq!(name_tempo("Loop_128_Am.wav", 7.5), 128.0);
        assert_eq!(name_tempo("Drums 120 A.wav", 2.0), 120.0);
        assert_eq!(name_tempo("Snare 100.wav", 0.35), 0.0);
        assert_eq!(name_tempo("Pad 100.wav", 3.1), 0.0);
        assert_eq!(name_tempo("808 Sub.wav", 2.0), 0.0);
        assert_eq!(name_tempo("Dm7 chord 4bars.wav", 8.0), 0.0);
        assert_eq!(name_tempo("Vocal take 12.wav", 8.0), 0.0);

        // ACID first, then the name; a file longer than a loop has none
        let found = quick(96000, 48000.0, 4.0, "Loop 90 bpm.wav");
        assert_eq!(found.source, Source::Acid);
        assert!((found.bpm - 120.0).abs() < 1.0e-9);

        let found = quick(96000, 48000.0, 0.0, "Loop 90 bpm.wav");
        assert_eq!(found, Found { bpm: 90.0, source: Source::Name });

        let found = quick(96000, 48000.0, 0.0, "Loop.wav");
        assert_eq!(found, Found { bpm: 0.0, source: Source::None });

        // 0.25 beats in 2s -> 7.5 BPM: not a usable tempo
        assert_eq!(quick(96000, 48000.0, 0.25, "Loop.wav").bpm, 0.0);

        // 80s: a song or a take
        assert_eq!(quick(48000 * 80, 48000.0, 160.0, "Song 120 bpm.wav").bpm, 0.0);
        assert!(!worth_detecting(48000 * 80, 48000.0));

        // 1s: too short to analyse
        assert!(!worth_detecting(48000, 48000.0));
        assert!(worth_detecting(96000, 48000.0));
    }

    #[test]
    fn audiox190aq_preview_stretch_ratio_and_beat_start() {
        assert!((stretch_ratio(120.0, 140.0) - 120.0 / 140.0).abs() < 1.0e-12);
        assert!((stretch_ratio(174.0, 140.0) - 174.0 / 140.0).abs() < 1.0e-12);
        assert!((stretch_ratio(90.0, 128.0) - 90.0 / 128.0).abs() < 1.0e-12);
        assert_eq!(stretch_ratio(128.0, 128.0), 1.0);
        assert_eq!(stretch_ratio(128.05, 128.0), 1.0);
        assert_eq!(stretch_ratio(70.0, 140.0), 1.0);
        assert!((stretch_ratio(87.0, 140.0) - 174.0 / 140.0).abs() < 1.0e-12);
        assert!((stretch_ratio(170.0, 80.0) - 85.0 / 80.0).abs() < 1.0e-12);
        assert_eq!(stretch_ratio(0.0, 140.0), 1.0);
        assert_eq!(stretch_ratio(120.0, 0.0), 1.0);

        for &file in &[40.0, 61.0, 87.0, 99.0, 133.0, 174.0, 300.0] {
            for &project in &[60.0, 95.0, 128.0, 140.0, 175.0] {
                let r = stretch_ratio(file, project);
                assert!(r >= 1.0 / 1.5 - 1.0e-9 && r <= 1.5 + 1.0e-9);
            }
        }

        assert_eq!(samples_to_next_beat(0.0, 0.04, 0), 0.0);
        assert_eq!(samples_to_next_beat(1920.0, 0.04, 0), 0.0);
        assert!((samples_to_next_beat(480.0, 0.04, 0) - 12000.0).abs() < 1.0e-6);
        assert!((samples_to_next_beat(959.0, 0.04, 0) - 25.0).abs() < 1.0e-6);
        assert!((samples_to_next_beat(480.0, 0.04, 100) - 12100.0).abs() < 1.0e-6);
        assert!((samples_to_next_beat(0.0, 0.04, 100) - 100.0).abs() < 1.0e-6);
        assert_eq!(samples_to_next_beat(480.0, 0.0, 0), 0.0);
    }

    #[test]
    fn audiox190aq_accept_detection_filters_loops() {
        // 8s at 44.1 kHz, 120 BPM, 16 beats, high confidence
        assert_eq!(
            accept_detection(44100 * 8, 44100.0, 120.0, 0.8, 16.0),
            Found {
                bpm: 120.0,
                source: Source::Detected,
            }
        );
        // Low confidence (bell/tone)
        assert_eq!(accept_detection(44100 * 3, 44100.0, 120.0, 0.2, 6.0).bpm, 0.0);
        // Not whole beats (tail)
        assert_eq!(accept_detection(44100 * 4, 44100.0, 120.0, 0.9, 8.3).bpm, 0.0);
        // Too few beats
        assert_eq!(accept_detection(44100 * 2, 44100.0, 90.0, 0.9, 3.0).bpm, 0.0);
    }
}
