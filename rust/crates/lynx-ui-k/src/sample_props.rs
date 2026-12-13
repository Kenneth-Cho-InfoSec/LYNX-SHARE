//! FL Edison's "Sample properties" form (Format › Edit properties…, F2).
//!
//! Port of `src/core/SampleProps.h` / `.cpp`: the form's arithmetic (tempo ↔ length, quick tempo estimation, the Limit
//! menu, Round pitch, pitch autodetect), Accept (what it does to the document), and FL's note names. The JUCE form
//! itself stays with the host.

use lynx_engine::audio_edit as ae;

/// FL's Round: to the nearest, halves to even.
fn fl_round(v: f64) -> i64 {
    v.round_ties_even() as i64
}

// --- tempo ↔ length ---

/// `frames · tempo / (rate · 60)`.
pub fn beats_of(tempo: f64, frames: f64, sample_rate: f64) -> f64 {
    if sample_rate > 0.0 {
        frames * tempo / (sample_rate * 60.0)
    } else {
        0.0
    }
}

/// `rate · beats · 60 / frames` (0 for no frames).
pub fn tempo_of(beats: f64, frames: f64, sample_rate: f64) -> f64 {
    if frames > 0.0 {
        sample_rate * beats * 60.0 / frames
    } else {
        0.0
    }
}

/// The Tempo box's value as FL takes it: held in 0 … 100 000.
pub fn clamp_typed_tempo(tempo: f64) -> f64 {
    if !(tempo >= 0.0) { 0.0 } else { tempo.min(100_000.0) }
}

/// "Quick estimation for short loops": the length in beats (0 = none) from the bars the selection lasts at the
/// project tempo; `tempo_out` gets the tempo it gives (whatever the beats).
pub fn quick_beats(frames: f64, sample_rate: f64, project_tempo: f64, tempo_out: &mut f64) -> i32 {
    // (240000 / tempo ms: one bar)
    let bar_frames = 240_000.0 / project_tempo.max(1.0e-9) * sample_rate * 0.001;
    let mut beats: i64 = 4;
    if frames >= 1.0 {
        if frames / bar_frames >= 0.75 {
            beats = (fl_round(frames / bar_frames) * 4).min(256);
        } else {
            beats = 2;
        }
    }
    *tempo_out = tempo_of(beats as f64, frames, sample_rate);
    if *tempo_out < 30.0 || *tempo_out > 240.0 {
        beats = 0;
    }
    beats as i32
}

/// The Limit menu: a tempo above 1 halved or doubled into `[low, 2·low]`.
pub fn limit_tempo(mut tempo: f64, low: i32) -> f64 {
    if tempo > 1.0 && low > 0 {
        if tempo <= (low * 2) as f64 {
            while tempo < low as f64 {
                tempo *= 2.0;
            }
        } else {
            while ((low * 2) as f64) < tempo {
                tempo /= 2.0;
            }
        }
    }
    tempo
}

/// Round: the fine tune's whole semitones go into the middle note (0 … 127), the fine tune becomes 0.
pub fn round_pitch(middle_note: &mut i32, fine_tune: &mut f64) {
    *middle_note = ((*middle_note as i64 + fl_round(*fine_tune / 100.0)).clamp(0, 127)) as i32;
    *fine_tune = 0.0;
}

/// Autodetect: a detected pitch (MIDI semitones, < 0 = none) → middle note and fine tune (cents).
pub fn from_detected_pitch(semitones: f64, middle_note: &mut i32, fine_cents: &mut i32) -> bool {
    if !(semitones >= 0.0) {
        return false;
    }
    let cents = fl_round((semitones as f32 * 100.0f32) as f64) as i32;
    *middle_note = (cents / 100).clamp(0, 127);
    *fine_cents = cents % 100;
    true
}

// --- the form ---

/// "Stereo" (a mono sample is doubled), "Mono - Merged" ((L + R) / 2), "Mono - Left only", "Mono - Right only".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Channels {
    #[default]
    Stereo,
    MonoMerged,
    MonoLeft,
    MonoRight,
}

/// The form's values.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub name: String,
    pub comments: String,
    pub file_name: String,
    pub sample_rate: f64,
    /// "Resample": resampled to the rate; off: the rate changes and the audio stays.
    pub resample: bool,
    /// Format: 16Bit int / 32Bit float.
    pub int16: bool,
    pub channels: Channels,
    pub tempo: f64,
    pub tempo_sync: bool,
    pub middle_note: i32,
    pub low_note: i32,
    pub high_note: i32,
    pub fine_tune: f64,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            name: String::new(),
            comments: String::new(),
            file_name: String::new(),
            sample_rate: 44100.0,
            resample: false,
            int16: false,
            channels: Channels::Stereo,
            tempo: 0.0,
            tempo_sync: false,
            middle_note: 60,
            low_note: 0,
            high_note: 127,
            fine_tune: 0.0,
        }
    }
}

/// The form's values for a document (what FL fills in when it opens).
pub fn form_of(doc: &ae::Document, file_name: &str) -> Form {
    let p = &doc.props;
    Form {
        name: p.name.clone(),
        comments: p.comments.clone(),
        file_name: file_name.to_string(),
        sample_rate: doc.audio.sample_rate,
        int16: p.int16,
        // (FL: item 1 for a mono sample)
        channels: if doc.audio.num_channels() == 1 { Channels::MonoMerged } else { Channels::Stereo },
        tempo: p.tempo,
        tempo_sync: p.tempo_sync,
        middle_note: p.middle_note,
        low_note: p.low_note,
        high_note: p.high_note,
        fine_tune: p.fine_tune,
        resample: false,
    }
}

/// The rate FL accepts (below 1: 1, above 100 000 000: that).
pub fn accepted_rate(rate: f64) -> f64 {
    if !(rate >= 1.0) { 1.0 } else { rate.min(100_000_000.0) }
}

/// The tempo FL accepts (below 0: 0, above 960: 960).
pub fn accepted_tempo(tempo: f64) -> f64 {
    if !(tempo >= 0.0) { 0.0 } else { tempo.min(960.0) }
}

/// FL's precision change to 16-bit integers: a peak above 0 dB is first brought to 0 dB, then every sample is held in
/// ±1 and set on the 16-bit grid. The document keeps floats on that grid.
pub fn to_int16(doc: &mut ae::Document) {
    let mut peak = 0.0f32;
    for c in &doc.audio.channels {
        for v in c {
            peak = peak.max(v.abs());
        }
    }
    let scale = if peak > 1.0 { 1.0 / peak } else { 1.0 };
    for c in &mut doc.audio.channels {
        for v in c {
            *v = (fl_round(((*v * scale) as f64).clamp(-1.0, 1.0) * 32767.0) as f64 / 32767.0) as f32;
        }
    }
    doc.props.int16 = true;
}

/// FL's channel change: Stereo doubles a mono sample; the Mono items act on a stereo one.
pub fn set_channels(doc: &mut ae::Document, channels: Channels) {
    if doc.audio.num_channels() < 2 {
        if channels == Channels::Stereo {
            ae::to_stereo(doc);
        }
        return;
    }
    match channels {
        Channels::MonoMerged => ae::to_mono(doc, ae::MonoSource::Merged),
        Channels::MonoLeft => ae::to_mono(doc, ae::MonoSource::Left),
        Channels::MonoRight => ae::to_mono(doc, ae::MonoSource::Right),
        Channels::Stereo => {}
    }
}

/// Everything Accept does to the document, in FL's order. Returns true when the rate changed.
pub fn accept(doc: &mut ae::Document, form: &Form) -> bool {
    doc.props.name = form.name.clone();
    doc.props.comments = form.comments.clone();
    let rate = accepted_rate(form.sample_rate);
    let rate_changed = rate != doc.audio.sample_rate;
    if rate_changed {
        if form.resample && !doc.audio.empty() {
            ae::resample(doc, rate);
        }
        doc.audio.sample_rate = rate;
    }
    set_channels(doc, form.channels);
    if form.int16 && !doc.props.int16 {
        to_int16(doc);
    }
    let p = &mut doc.props;
    p.int16 = form.int16;
    p.tempo = accepted_tempo(form.tempo);
    p.tempo_sync = form.tempo_sync;
    p.fine_tune = form.fine_tune;
    p.middle_note = form.middle_note.clamp(0, 127);
    p.low_note = form.low_note.clamp(0, 127);
    p.high_note = form.high_note.clamp(0, 127);
    rate_changed
}

/// MIDI note name as FL's note lists show them (C5 = 60).
pub fn note_name(note: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let note = note.clamp(0, 127);
    format!("{}{}", NAMES[note as usize % 12], note / 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(seconds: f64, rate: f64, hz: f64, channels: i32) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio.sample_rate = rate;
        let n = (seconds * rate).round() as i64;
        d.audio.channels = vec![vec![0.0f32; n as usize]; channels as usize];
        for c in &mut d.audio.channels {
            for (i, v) in c.iter_mut().enumerate() {
                *v = 0.5 * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32;
            }
        }
        d
    }

    #[test]
    fn tempo_length_link() {
        // FL 0x62c120
        assert!((beats_of(120.0, 88200.0, 44100.0) - 4.0).abs() < 1e-12);
        assert!((tempo_of(4.0, 88200.0, 44100.0) - 120.0).abs() < 1e-12);
        assert_eq!(tempo_of(4.0, 0.0, 44100.0), 0.0);
        assert_eq!(clamp_typed_tempo(-5.0), 0.0);
        assert_eq!(clamp_typed_tempo(2.0e5), 100000.0);
        assert_eq!(clamp_typed_tempo(97.5), 97.5);
        assert_eq!(accepted_tempo(1000.0), 960.0);
        assert_eq!(accepted_tempo(-1.0), 0.0);
        assert_eq!(accepted_rate(0.5), 1.0);
        assert_eq!(accepted_rate(2.0e8), 1.0e8);
        assert_eq!(accepted_rate(48000.0), 48000.0);
    }

    #[test]
    fn quick_estimation() {
        let mut tempo = 0.0;
        // 2-bar loop of 4 s → 8 beats at 120 BPM
        assert_eq!(quick_beats(4.0 * 44100.0, 44100.0, 120.0, &mut tempo), 8);
        assert!((tempo - 120.0).abs() < 1e-9);
        // 2.1 s (1.05 bars) → 4 beats, tempo 114.28…
        assert_eq!(quick_beats(2.1 * 44100.0, 44100.0, 120.0, &mut tempo), 4);
        assert!((tempo - 4.0 * 60.0 / 2.1).abs() < 1e-9);
        // under 0.75 bar: 2 beats (1 s → 120 BPM)
        assert_eq!(quick_beats(1.0 * 44100.0, 44100.0, 120.0, &mut tempo), 2);
        assert!((tempo - 120.0).abs() < 1e-9);
        // a tempo outside 30…240 gives none: 0.3 s → 2 beats = 400 BPM
        assert_eq!(quick_beats(0.3 * 44100.0, 44100.0, 120.0, &mut tempo), 0);
        // capped at 256 beats (300 s = 150 bars → 600 → 256 → tempo 51.2)
        assert_eq!(quick_beats(300.0 * 44100.0, 44100.0, 120.0, &mut tempo), 256);
        assert!((tempo - 51.2).abs() < 1e-9);
        // no selection length → 4 beats, tempo 0: out of range
        assert_eq!(quick_beats(0.0, 44100.0, 120.0, &mut tempo), 0);
    }

    #[test]
    fn limit_round_pitch() {
        // FL 0x7b3470
        assert_eq!(limit_tempo(280.0, 50), 70.0);
        assert_eq!(limit_tempo(45.0, 100), 180.0);
        assert_eq!(limit_tempo(140.0, 100), 140.0);
        assert_eq!(limit_tempo(200.0, 100), 200.0);
        assert_eq!(limit_tempo(0.5, 100), 0.5);
        // FL 0x7b3240
        let (mut middle, mut fine) = (60, 151.0);
        round_pitch(&mut middle, &mut fine);
        assert_eq!((middle, fine), (62, 0.0));
        // (−2.5 → −2 with banker's rounding)
        let (mut middle, mut fine) = (1, -250.0);
        round_pitch(&mut middle, &mut fine);
        assert_eq!(middle, 0);
        let (mut middle, mut fine) = (126, 400.0);
        round_pitch(&mut middle, &mut fine);
        assert_eq!(middle, 127);
        // FL 0x7b2ed0
        let (mut m, mut c) = (0, 0);
        assert!(from_detected_pitch(69.37, &mut m, &mut c));
        assert_eq!((m, c), (69, 37));
        assert!(!from_detected_pitch(-1.0, &mut m, &mut c));
        assert_eq!(note_name(60), "C5");
        assert_eq!(note_name(69), "A5");
        assert_eq!(note_name(61), "C#5");
    }

    #[test]
    fn accept_applies_the_form() {
        let mut d = sine(1.0, 44100.0, 440.0, 2);
        let n = d.audio.frames();
        d.audio.channels[1] = vec![0.0; n as usize];
        let mut f = form_of(&d, "loop");
        assert_eq!(f.channels, Channels::Stereo);
        assert_eq!(f.sample_rate, 44100.0);
        assert_eq!(f.middle_note, 60);
        assert!(!f.int16);
        // merged mono = (L + R) / 2; the rate changed without Resample keeps the frames
        f.channels = Channels::MonoMerged;
        f.sample_rate = 48000.0;
        f.tempo = 1200.0;
        f.middle_note = 200;
        assert!(accept(&mut d, &f));
        assert_eq!(d.audio.num_channels(), 1);
        assert_eq!(d.audio.frames(), 44100);
        assert_eq!(d.audio.sample_rate, 48000.0);
        let want = 0.25 * (2.0 * std::f64::consts::PI * 440.0 * 100.0 / 44100.0).sin() as f32;
        assert!((d.audio.channels[0][100] - want).abs() < 1e-6);
        assert_eq!(d.props.tempo, 960.0);
        assert_eq!(d.props.middle_note, 127);
        // with Resample the length follows the rate
        let mut f = form_of(&d, "loop");
        f.sample_rate = 24000.0;
        f.resample = true;
        assert!(accept(&mut d, &f));
        assert_eq!(d.audio.sample_rate, 24000.0);
        assert_eq!(d.audio.frames(), 22050);
    }

    #[test]
    fn sixteen_bit_and_channels() {
        // a peak over 0 dB is brought to 0 dB first, then every sample on the 16-bit grid
        let mut h = sine(0.1, 44100.0, 1000.0, 1);
        for v in &mut h.audio.channels[0] {
            *v *= 4.0;
        }
        to_int16(&mut h);
        let mut peak = 0.0f32;
        let mut on_grid = true;
        for &v in &h.audio.channels[0] {
            peak = peak.max(v.abs());
            let q = v as f64 * 32767.0;
            on_grid = on_grid && (q - q.round_ties_even()).abs() < 1e-3;
        }
        assert!(peak <= 1.0 && peak > 0.999 && on_grid && h.props.int16);
        // a mono sample made stereo doubles it; the Mono items leave a mono sample as it is
        let mut m = sine(0.1, 44100.0, 300.0, 1);
        set_channels(&mut m, Channels::MonoLeft);
        assert_eq!(m.audio.num_channels(), 1);
        set_channels(&mut m, Channels::Stereo);
        assert_eq!(m.audio.num_channels(), 2);
        assert_eq!(m.audio.channels[0], m.audio.channels[1]);
    }
}
