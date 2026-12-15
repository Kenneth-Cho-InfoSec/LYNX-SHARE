//! FL Edison's "Sample properties" form: the form's arithmetic. Port of the pure helpers of
//! `core/SampleProps.{h,cpp}`.
//!
//! The document side (`formOf`, `toInt16`, `setChannels`, `accept`) works on the audio editor's `Document`, which
//! lives in `lynx-engine`: it is not ported here (see `PORTING.md`).

/// FL's Round (banker's rounding, as cvtsd2si in the default mode).
fn fl_round(v: f64) -> i64 {
    v.round_ties_even() as i64
}

/// FL 0x62c120: `frames` = the selection's length (the whole sample without one).
pub fn beats_of(tempo: f64, frames: f64, sample_rate: f64) -> f64 {
    if sample_rate > 0.0 { frames * tempo / (sample_rate * 60.0) } else { 0.0 }
}

pub fn tempo_of(beats: f64, frames: f64, sample_rate: f64) -> f64 {
    if frames > 0.0 { sample_rate * beats * 60.0 / frames } else { 0.0 }
}

/// The Tempo box's value as FL takes it (0x7b2910): held in 0 … 100 000.
pub fn clamp_typed_tempo(tempo: f64) -> f64 {
    if !(tempo >= 0.0) { 0.0 } else { tempo.min(100000.0) }
}

/// "Quick estimation for short loops" (0x7b30c0): the length in beats (0 = none) from the bars the selection lasts
/// at the project tempo — under 0.75 bar: 2 beats; else 4 × the rounded bars (at most 256); none when the tempo it
/// gives lies outside 30 … 240 BPM. Returns `(beats, tempo)` (the tempo whatever the beats).
pub fn quick_beats(frames: f64, sample_rate: f64, project_tempo: f64) -> (i32, f64) {
    let bar_frames = 240000.0 / project_tempo.max(1.0e-9) * sample_rate * 0.001; // (240000 / tempo ms: one bar)
    let mut beats: i64 = 4;
    if frames >= 1.0 {
        if frames / bar_frames >= 0.75 {
            beats = (fl_round(frames / bar_frames) * 4).min(256);
        } else {
            beats = 2;
        }
    }
    let tempo_out = tempo_of(beats as f64, frames, sample_rate);
    if tempo_out < 30.0 || tempo_out > 240.0 {
        beats = 0;
    }
    (beats as i32, tempo_out)
}

/// The Limit menu (0x7b3470: 50 to 100, 75 to 150, 100 to 200, 150 to 300): a tempo above 1 halved or doubled into
/// `[low, 2·low]`.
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

/// Round (0x7b3240): the fine tune's whole semitones go into the middle note (0 … 127), the fine tune becomes 0.
pub fn round_pitch(middle_note: &mut i32, fine_tune: &mut f64) {
    *middle_note = (*middle_note as i64 + fl_round(*fine_tune / 100.0)).clamp(0, 127) as i32;
    *fine_tune = 0.0;
}

/// Autodetect (0x7b2ed0): a detected pitch (MIDI semitones, < 0 = none) → middle note and fine tune (cents): the
/// pitch in cents rounded, its hundreds the note and the rest the fine tune. None (nothing set) for no pitch.
pub fn from_detected_pitch(semitones: f64) -> Option<(i32, i32)> {
    if !(semitones >= 0.0) {
        return None;
    }
    let cents = fl_round((semitones as f32 * 100.0f32) as f64) as i32;
    // (the C++ clamps the note; the cents keep the remainder)
    Some(((cents / 100).clamp(0, 127), cents % 100))
}

/// The rate FL accepts (below 1: 1, above 100 000 000: that).
pub fn accepted_rate(rate: f64) -> f64 {
    if !(rate >= 1.0) { 1.0 } else { rate.min(100000000.0) }
}

/// The tempo FL accepts (below 0: 0, above 960: 960).
pub fn accepted_tempo(tempo: f64) -> f64 {
    if !(tempo >= 0.0) { 0.0 } else { tempo.min(960.0) }
}

/// MIDI note name as FL's note lists show them (C5 = 60).
pub fn note_name(note: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let note = note.clamp(0, 127);
    format!("{}{}", NAMES[(note % 12) as usize], note / 12)
}

// ---- the document side (the form) ----

use lynx_engine::audio_edit::{self as audioedit, Document, MonoSource};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channels {
    /// "Stereo" (a mono sample is doubled)
    #[default]
    Stereo,
    /// "Mono - Merged" ((L + R) / 2)
    MonoMerged,
    /// "Mono - Left only"
    MonoLeft,
    /// "Mono - Right only"
    MonoRight,
}

#[derive(Clone, Debug)]
pub struct Form {
    pub name: String,
    pub comments: String,
    pub file_name: String,
    pub sample_rate: f64,
    /// "Resample": resampled to the rate; off: the rate changes and the audio stays
    pub resample: bool,
    /// Format: 16Bit int / 32Bit float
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

/// The form's values for a document (what FL fills in when it opens: 0x7b2140).
pub fn form_of(doc: &Document, file_name: &str) -> Form {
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
        ..Form::default()
    }
}

/// FL's precision change to 16-bit integers (0x626d00): a peak above 0 dB is first brought to 0 dB, then every sample
/// is held in ±1 and set on the 16-bit grid (×32767, rounded). The document keeps floats on that grid.
pub fn to_int16(doc: &mut Document) {
    let mut peak = 0.0f32;
    for c in &doc.audio.channels {
        for v in c {
            peak = peak.max(v.abs());
        }
    }
    let scale = if peak > 1.0 { 1.0 / peak } else { 1.0 };
    for c in &mut doc.audio.channels {
        for v in c {
            *v = (fl_round(((*v * scale).clamp(-1.0, 1.0)) as f64 * 32767.0) as f64 / 32767.0) as f32;
        }
    }
    doc.props.int16 = true;
}

/// FL's channel change (0x627330): Stereo doubles a mono sample; the Mono items act on a stereo one.
pub fn set_channels(doc: &mut Document, channels: Channels) {
    if doc.audio.num_channels() < 2 {
        if channels == Channels::Stereo {
            audioedit::to_stereo(doc);
        }
        return;
    }
    match channels {
        Channels::MonoMerged => audioedit::to_mono(doc, MonoSource::Merged),
        Channels::MonoLeft => audioedit::to_mono(doc, MonoSource::Left),
        Channels::MonoRight => audioedit::to_mono(doc, MonoSource::Right),
        Channels::Stereo => {}
    }
}

/// Everything Accept does to the document, in FL's order: name and comments, the rate (resampled or not), the channels
/// and the precision, the tempo and tempo-sync, the fine tune and the note mapping. Returns true when the rate changed.
/// `fileName` is the caller's (it names the file the document is saved to).
pub fn accept(doc: &mut Document, form: &Form) -> bool {
    doc.props.name = form.name.clone();
    doc.props.comments = form.comments.clone();
    let rate = accepted_rate(form.sample_rate);
    let rate_changed = rate != doc.audio.sample_rate;
    if rate_changed {
        if form.resample && !doc.audio.empty() {
            audioedit::resample(doc, rate);
        }
        doc.audio.sample_rate = rate;
    }
    set_channels(doc, form.channels);
    if form.int16 && !doc.props.int16 {
        to_int16(doc);
    }
    doc.props.int16 = form.int16;
    doc.props.tempo = accepted_tempo(form.tempo);
    doc.props.tempo_sync = form.tempo_sync;
    doc.props.fine_tune = form.fine_tune;
    doc.props.middle_note = form.middle_note.clamp(0, 127);
    doc.props.low_note = form.low_note.clamp(0, 127);
    doc.props.high_note = form.high_note.clamp(0, 127);
    rate_changed
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn props_tempo_length_link() {
        // FL 0x62c120: beats = frames · tempo / (rate · 60); tempo back from beats; no frames → 0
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
    fn props_quick_estimation() {
        // FL 0x7b30c0 at project tempo 120 (one bar = 2 s): a 2-bar loop of 4 s → 8 beats at 120 BPM
        let (beats, tempo) = quick_beats(4.0 * 44100.0, 44100.0, 120.0);
        assert_eq!(beats, 8);
        assert!((tempo - 120.0).abs() < 1e-9);
        // 2.1 s (1.05 bars) → 4 beats, tempo 114.28…
        let (beats, tempo) = quick_beats(2.1 * 44100.0, 44100.0, 120.0);
        assert_eq!(beats, 4);
        assert!((tempo - 4.0 * 60.0 / 2.1).abs() < 1e-9);
        // under 0.75 bar: 2 beats (1 s → 120 BPM)
        let (beats, tempo) = quick_beats(1.0 * 44100.0, 44100.0, 120.0);
        assert_eq!(beats, 2);
        assert!((tempo - 120.0).abs() < 1e-9);
        // a tempo outside 30…240 gives none: 0.3 s → 2 beats = 400 BPM
        assert_eq!(quick_beats(0.3 * 44100.0, 44100.0, 120.0).0, 0);
        // capped at 256 beats (a long song: 300 s = 150 bars → 600 → 256 → tempo 51.2)
        let (beats, tempo) = quick_beats(300.0 * 44100.0, 44100.0, 120.0);
        assert_eq!(beats, 256);
        assert!((tempo - 51.2).abs() < 1e-9);
        // no selection length → 4 beats, tempo 0 (out of range)
        assert_eq!(quick_beats(0.0, 44100.0, 120.0).0, 0);
    }

    #[test]
    fn props_limit_round_pitch() {
        // FL 0x7b3470: into [low, 2·low] by halving / doubling; ≤ 1 untouched
        assert_eq!(limit_tempo(280.0, 50), 70.0);
        assert_eq!(limit_tempo(45.0, 100), 180.0);
        assert_eq!(limit_tempo(140.0, 100), 140.0);
        assert_eq!(limit_tempo(200.0, 100), 200.0);
        assert_eq!(limit_tempo(0.5, 100), 0.5);
        // FL 0x7b3240: the fine tune's rounded semitones into the middle note
        let (mut middle, mut fine) = (60, 151.0);
        round_pitch(&mut middle, &mut fine);
        assert_eq!((middle, fine), (62, 0.0));
        let (mut middle, mut fine) = (1, -250.0); // (−2.5 → −2 with banker's rounding)
        round_pitch(&mut middle, &mut fine);
        assert_eq!(middle, 0);
        let (mut middle, mut fine) = (126, 400.0);
        round_pitch(&mut middle, &mut fine);
        assert_eq!(middle, 127);
        // FL 0x7b2ed0: 69.37 st → A5 (69) + 37 cents; none below 0
        assert_eq!(from_detected_pitch(69.37), Some((69, 37)));
        assert_eq!(from_detected_pitch(-1.0), None);
        assert_eq!(note_name(60), "C5");
        assert_eq!(note_name(69), "A5");
        assert_eq!(note_name(61), "C#5");
    }

    #[test]
    fn props_more_cpp_edges() {
        // zero rate / frames / non-finite input
        assert_eq!(beats_of(120.0, 100.0, 0.0), 0.0);
        assert_eq!(tempo_of(4.0, -1.0, 44100.0), 0.0);
        assert_eq!(clamp_typed_tempo(f64::NAN), 0.0);
        assert_eq!(clamp_typed_tempo(f64::INFINITY), 100000.0);
        assert_eq!(accepted_rate(f64::NAN), 1.0);
        assert_eq!(accepted_tempo(f64::NAN), 0.0);

        // quick estimation: one bar is 2 s at 120 BPM and 44.1 kHz
        assert_eq!(quick_beats(0.75 * 88200.0, 44100.0, 120.0).0, 4);
        assert_eq!(quick_beats(0.75 * 88200.0 - 1.0, 44100.0, 120.0).0, 2);
        // banker's rounding of the bars: 2.5 bars -> 2 -> 8 beats
        assert_eq!(quick_beats(2.5 * 88200.0, 44100.0, 120.0).0, 8);
        // a zero project tempo is floored at 1e-9: a very long bar, so 2 beats
        assert_eq!(quick_beats(44100.0, 44100.0, 0.0), (2, 120.0));

        // limit: no range for low <= 0; the [low, 2 low] window
        assert_eq!(limit_tempo(280.0, 0), 280.0);
        assert_eq!(limit_tempo(100.0, 50), 100.0);
        assert_eq!(limit_tempo(25.0, 50), 50.0);
        assert_eq!(limit_tempo(400.0, 50), 100.0);

        // round: ties to even, then clamp
        let (mut n, mut f) = (60, 50.0);
        round_pitch(&mut n, &mut f);
        assert_eq!((n, f), (60, 0.0));
        let (mut n, mut f) = (60, 150.0);
        round_pitch(&mut n, &mut f);
        assert_eq!(n, 62);
        let (mut n, mut f) = (60, -50.0);
        round_pitch(&mut n, &mut f);
        assert_eq!(n, 60);
        let (mut n, mut f) = (60, -150.0);
        round_pitch(&mut n, &mut f);
        assert_eq!(n, 58);
        let (mut n, mut f) = (0, -1000.0);
        round_pitch(&mut n, &mut f);
        assert_eq!(n, 0);

        // detected pitch: the note is clamped, the cents are the remainder
        assert_eq!(from_detected_pitch(0.0), Some((0, 0)));
        assert_eq!(from_detected_pitch(127.99), Some((127, 99)));
        assert_eq!(from_detected_pitch(128.0), Some((127, 0)));
        assert_eq!(from_detected_pitch(200.0), Some((127, 0)));
        assert_eq!(from_detected_pitch(f64::NAN), None);

        // note names clamp to 0..127
        assert_eq!(note_name(-5), "C0");
        assert_eq!(note_name(0), "C0");
        assert_eq!(note_name(127), "G10");
        assert_eq!(note_name(200), "G10");
    }

    #[test]
    fn props_document_edges() {
        // mono -> Stereo doubles; the mono items do nothing to a mono document
        let mut d = sine_doc(0.01, 44100.0, 440.0, 1);
        let before = d.audio.channels[0].clone();
        set_channels(&mut d, Channels::MonoLeft);
        assert_eq!(d.audio.num_channels(), 1);
        set_channels(&mut d, Channels::Stereo);
        assert_eq!(d.audio.num_channels(), 2);
        assert_eq!(d.audio.channels[0], before);
        assert_eq!(d.audio.channels[1], before);

        // stereo -> left / right / merged
        let stereo = || {
            let mut d = sine_doc(0.01, 44100.0, 440.0, 2);
            d.audio.channels[0] = vec![1.0, 2.0, 3.0];
            d.audio.channels[1] = vec![10.0, 20.0, 30.0];
            d
        };
        let mut d = stereo();
        set_channels(&mut d, Channels::MonoLeft);
        assert_eq!(d.audio.channels[0], vec![1.0, 2.0, 3.0]);
        let mut d = stereo();
        set_channels(&mut d, Channels::MonoRight);
        assert_eq!(d.audio.channels[0], vec![10.0, 20.0, 30.0]);
        let mut d = stereo();
        set_channels(&mut d, Channels::MonoMerged);
        assert_eq!(d.audio.channels[0], vec![5.5, 11.0, 16.5]);

        // the 16-bit grid: bring a peak above 0 dB to 0 dB, clamp, round
        let mut d = Document::new();
        d.audio.channels = vec![vec![-2.0, 0.5, 1.0, 0.0]];
        to_int16(&mut d);
        let want = |v: f64| (v.round_ties_even() / 32767.0) as f32;
        assert_eq!(d.audio.channels[0], vec![want(-32767.0), want(8191.75), want(16383.5), 0.0]);
        assert!(d.props.int16);

        // accept: an unchanged rate is not a change; the note bounds clamp independently
        let mut d = sine_doc(0.01, 44100.0, 440.0, 1);
        let mut f = form_of(&d, "x");
        assert!(!accept(&mut d, &f));
        f.low_note = 200;
        f.high_note = -5;
        f.tempo = -3.0;
        accept(&mut d, &f);
        assert_eq!((d.props.low_note, d.props.high_note, d.props.tempo), (127, 0, 0.0));
    }

    fn sine_doc(seconds: f64, rate: f64, hz: f64, channels: usize) -> Document {
        let mut d = Document::new();
        d.audio.sample_rate = rate;
        let n = (seconds * rate).round() as usize;
        d.audio.channels = (0..channels)
            .map(|_| (0..n).map(|i| 0.5 * (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32).collect())
            .collect();
        d
    }

    #[test]
    fn props_accept() {
        let mut d = sine_doc(1.0, 44100.0, 440.0, 2);
        let n = d.audio.frames() as usize;
        d.audio.channels[1] = vec![0.0; n];
        let mut f = form_of(&d, "loop");
        assert!(f.channels == Channels::Stereo && f.sample_rate == 44100.0 && f.middle_note == 60 && !f.int16);
        // merged mono = (L + R) / 2; the rate changed without Resample keeps the frames
        f.channels = Channels::MonoMerged;
        f.sample_rate = 48000.0;
        f.tempo = 1200.0;
        f.middle_note = 200;
        assert!(accept(&mut d, &f));
        assert!(d.audio.num_channels() == 1 && d.audio.frames() == 44100 && d.audio.sample_rate == 48000.0);
        let expected = 0.25 * (2.0 * std::f64::consts::PI * 440.0 * 100.0 / 44100.0).sin();
        assert!((d.audio.channels[0][100] - expected as f32).abs() < 1e-6);
        assert_eq!(d.props.tempo, 960.0);
        assert_eq!(d.props.middle_note, 127);
    }
}
