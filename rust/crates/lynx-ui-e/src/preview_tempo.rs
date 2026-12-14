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

/// What `find` does next: use the tempo the name / ACID gave, ask the detector, or play as is
/// (`previewtempo::find`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TempoLookup {
    Use(Found),
    Detect,
    None,
}

/// `quick`, then `detect` when the audio is worth it.
pub fn find_tempo(quick: Found, worth_detecting: bool) -> TempoLookup {
    if quick.bpm > 0.0 {
        TempoLookup::Use(quick)
    } else if worth_detecting {
        TempoLookup::Detect
    } else {
        TempoLookup::None
    }
}

/// A tempo detector's raw result (`tempodetect::Result`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Detection {
    pub bpm: f64,
    pub confidence: f64,
    /// The number of whole beats the file spans at `bpm`.
    pub beats: f64,
}

/// quick(), then detect() (`previewtempo::find`).
/// `detect` runs only when [`quick`] found nothing and the audio is worth analysing.
pub fn find<F>(frames: usize, sample_rate: f64, acid_beats: f32, name: &str, detect: F) -> Found
where
    F: FnOnce() -> Detection,
{
    let q = quick(frames, sample_rate, acid_beats, name);
    if q.bpm > 0.0 {
        return q;
    }
    if !worth_detecting(frames, sample_rate) {
        return Found::default();
    }
    let d = detect();
    accept_detection(frames, sample_rate, d.bpm, d.confidence, d.beats)
}

/// What a preview does (`AudioEngine::previewFile`'s in-time branch).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PreviewAction {
    /// Play the file as it is (no tempo, or not in time).
    Play,
    /// Start it now, stretched by `ratio` (1 = no stretch); `reused_stretch` when a stretched
    /// sample of that ratio was already made.
    StartInTime { ratio: f64, reused_stretch: bool },
    /// The tempo detection and / or the stretch run off the message thread.
    Prepare,
}

/// The preview's state: the switch, the file's cheap tempo, its cached analysis and the project.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewInput {
    pub preview_in_time: bool,
    pub has_sample: bool,
    /// [`quick`]'s answer.
    pub quick: Found,
    /// The tempo found for this file before (None: never analysed).
    pub cached_tempo: Option<Found>,
    pub worth_detecting: bool,
    pub project_bpm: f64,
    /// A stretched sample of this file's ratio is kept.
    pub has_cached_stretch: bool,
}

/// The preview's next step: play it, start it in time, or prepare it on the worker. A file known
/// to have no tempo plays as it is; an unknown one that is worth detecting is prepared.
pub fn preview_action(i: PreviewInput) -> PreviewAction {
    if !i.preview_in_time || !i.has_sample {
        return PreviewAction::Play;
    }
    let mut found = i.quick;
    let mut known = found.bpm > 0.0;
    if !known {
        if let Some(cached) = i.cached_tempo {
            found = cached;
            known = true;
        }
    }
    if !known && !i.worth_detecting {
        return PreviewAction::Play;
    }
    let ratio = stretch_ratio(found.bpm, i.project_bpm);
    if known {
        if found.bpm <= 0.0 {
            return PreviewAction::Play; // analysed before: no tempo
        }
        if ratio == 1.0 {
            return PreviewAction::StartInTime { ratio, reused_stretch: false };
        }
        if i.has_cached_stretch {
            return PreviewAction::StartInTime { ratio, reused_stretch: true };
        }
    }
    PreviewAction::Prepare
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

    #[test]
    fn audiox190aq_find_uses_the_cheap_tempo_then_detects() {
        let named = Found { bpm: 128.0, source: Source::Name };
        assert_eq!(find_tempo(named, false), TempoLookup::Use(named));
        assert_eq!(find_tempo(named, true), TempoLookup::Use(named));
        assert_eq!(find_tempo(Found::default(), true), TempoLookup::Detect);
        assert_eq!(find_tempo(Found::default(), false), TempoLookup::None);
    }

    #[test]
    fn audiox190aq_preview_action_follows_the_in_time_branches() {
        let base = PreviewInput {
            preview_in_time: true,
            has_sample: true,
            quick: Found::default(),
            cached_tempo: None,
            worth_detecting: true,
            project_bpm: 140.0,
            has_cached_stretch: false,
        };
        // the switch off or no sample: play as it is
        assert_eq!(preview_action(PreviewInput { preview_in_time: false, ..base }), PreviewAction::Play);
        assert_eq!(preview_action(PreviewInput { has_sample: false, ..base }), PreviewAction::Play);
        // no tempo anywhere and not worth detecting: play as it is
        assert_eq!(preview_action(PreviewInput { worth_detecting: false, ..base }), PreviewAction::Play);
        // no tempo anywhere but worth detecting: the worker
        assert_eq!(preview_action(base), PreviewAction::Prepare);
        // a tempo from the name, already the project's: start at once, no stretch
        let at_tempo = PreviewInput { quick: Found { bpm: 140.0, source: Source::Name }, ..base };
        assert_eq!(preview_action(at_tempo), PreviewAction::StartInTime { ratio: 1.0, reused_stretch: false });
        // within 0.1 % is the same
        let near = PreviewInput { quick: Found { bpm: 140.1, source: Source::Name }, ..base };
        assert_eq!(preview_action(near), PreviewAction::StartInTime { ratio: 1.0, reused_stretch: false });
        // a tempo to stretch to, no stretched sample kept: the worker
        let stretch = PreviewInput { quick: Found { bpm: 174.0, source: Source::Name }, ..base };
        assert_eq!(preview_action(stretch), PreviewAction::Prepare);
        // the same with a kept stretched sample: start now, reusing it
        let reused = PreviewInput { has_cached_stretch: true, ..stretch };
        assert_eq!(preview_action(reused), PreviewAction::StartInTime { ratio: 174.0 / 140.0, reused_stretch: true });
        // a cached analysis is used when the name gives none
        let cached = PreviewInput { cached_tempo: Some(Found { bpm: 90.0, source: Source::Detected }), ..base };
        assert_eq!(preview_action(cached), PreviewAction::Prepare);
        let cached_reused = PreviewInput { has_cached_stretch: true, ..cached };
        // 90 in 140 folds a double-time up (the ratio passes 1.5's octave fold)
        assert_eq!(preview_action(cached_reused), PreviewAction::StartInTime { ratio: 180.0 / 140.0, reused_stretch: true });
        // analysed before and no tempo found: play as it is
        let none_before = PreviewInput { cached_tempo: Some(Found::default()), ..base };
        assert_eq!(preview_action(none_before), PreviewAction::Play);
    }

    #[test]
    fn audiox190aq_preview_tempo_detected_only_for_loops() {
        // 4-bar drum loop, no name tempo: detection is used.
        let frames = (44100.0_f64 * 16.0 * 60.0 / 120.0).round() as usize; // 16 beats at 120 BPM
        let found = find(frames, 44100.0, 0.0, "Drums.wav", || Detection {
            bpm: 120.0,
            confidence: 0.9,
            beats: 16.0,
        });
        assert_eq!(found.source, Source::Detected);
        assert!((found.bpm - 120.0).abs() < 0.3);

        let slow_frames = (48000.0_f64 * 16.0 * 60.0 / 90.0).round() as usize;
        let slow = find(slow_frames, 48000.0, 0.0, "Groove.wav", || Detection {
            bpm: 90.0,
            confidence: 0.9,
            beats: 16.0,
        });
        assert!((slow.bpm - 90.0).abs() < 0.3);

        // not a loop of whole beats (a tail after it): detector says 8.3 beats -> rejected
        let tail_frames = (44100.0_f64 * (8.0 * 60.0 / 120.0 + 0.7)).round() as usize;
        let tail = find(tail_frames, 44100.0, 0.0, "Tail.wav", || Detection {
            bpm: 120.0,
            confidence: 0.9,
            beats: 8.3,
        });
        assert_eq!(tail.bpm, 0.0);

        // a decaying tone: no clear pulse
        let tone = find(44100 * 3, 44100.0, 0.0, "Bell.wav", || Detection {
            bpm: 110.0,
            confidence: 0.1,
            beats: 6.0,
        });
        assert_eq!(tone.bpm, 0.0);

        // silence: detector returns nothing useful
        let silence = find(44100 * 4, 44100.0, 0.0, "Nothing.wav", || Detection::default());
        assert_eq!(silence.bpm, 0.0);

        // quick tempo wins, detector not consulted
        let mut called = false;
        let named = find(96000, 48000.0, 0.0, "Loop 90 bpm.wav", || {
            called = true;
            Detection { bpm: 120.0, confidence: 1.0, beats: 4.0 }
        });
        assert_eq!(named, Found { bpm: 90.0, source: Source::Name });
        assert!(!called);

        // too short / too long to analyse: detector not consulted
        let mut called_short = false;
        let short = find(48000, 48000.0, 0.0, "Hit.wav", || {
            called_short = true;
            Detection { bpm: 120.0, confidence: 1.0, beats: 2.0 }
        });
        assert_eq!(short.bpm, 0.0);
        assert!(!called_short);
    }
}
