//! Port of `src/core/MetronomeVoice.h` and `src/engine/Metronome.{h,cpp}`.
//!
//! FL Studio's metronome: five sounds (Hi-hat, Tick, Beep, Cowbell, Pulse), a beat at `beatGain` and the
//! downbeat two semitones up and louder, one mixer track, and the beat grid of the song's meter and the
//! Playlist's time-signature changes.
//!
//! Reading FL's WAV files is behind [`SampleLoader`]; [`WavLoader`] is the basic PCM / float WAV reader
//! (what JUCE's `registerBasicFormats` covers for these files). The transport atomics are a snapshot,
//! [`TransportState`].

use std::path::{Path, PathBuf};

use lynx_core::song::meter::{Meter, meter_unit};
use lynx_platform::value_math::metronome_gain;

pub const SOUND_COUNT: usize = 5; // Hi-hat, Tick, Beep, Cowbell, Pulse
pub const DEFAULT_SOUND: usize = 1; // Tick
pub const BEAT_GAIN: f32 = 0.6233;
pub const DOWNBEAT_GAIN: f32 = 0.9404;
pub const DOWNBEAT_PITCH: f64 = 1.122462048309373; // 2^(2/12): two semitones up
pub const MASTER_TRACK: i32 = 0; // FL's "---"
pub const MAX_SIGNATURES: usize = 64;

/// The menu names (translated by the UI), in FL's order.
pub fn sound_name(sound: i32) -> &'static str {
    const NAMES: [&str; SOUND_COUNT] = ["Hi-hat", "Tick", "Beep", "Cowbell", "Pulse"];
    NAMES[sound.clamp(0, SOUND_COUNT as i32 - 1) as usize]
}

/// FL's file for the sound, in its `Data/System` folder.
pub fn sound_file_name(sound: i32) -> &'static str {
    const FILES: [&str; SOUND_COUNT] = [
        "Metronome.wav",
        "Metronome2.wav",
        "Metronome3.wav",
        "Metronome4.wav",
        "Metronome5.wav",
    ];
    FILES[sound.clamp(0, SOUND_COUNT as i32 - 1) as usize]
}

pub fn clamp_sound(sound: i32) -> i32 {
    if (0..SOUND_COUNT as i32).contains(&sound) { sound } else { DEFAULT_SOUND as i32 }
}

/// `ui-options.txt` before round 165z-a2 kept `metronomeSound` as 0 LYNX click, 1 hi-hat, … The LYNX click
/// is gone: it becomes FL's default, Tick; the others keep their sound.
pub fn sound_from_legacy(legacy: i32) -> i32 {
    if (1..=SOUND_COUNT as i32).contains(&legacy) { legacy - 1 } else { DEFAULT_SOUND as i32 }
}

/// The mixer track the click goes into: the setting (0 = "---", the Master; n = insert n), the Master when
/// that insert does not exist in this song.
pub fn target_track(setting: i32, mixer_tracks: i32) -> i32 {
    if setting > 0 && setting < mixer_tracks { setting } else { MASTER_TRACK }
}

/// One sound: its frames (a mono file has right == left) and their rate.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub rate: f64,
    pub from_fl: bool,
}

impl Sample {
    pub fn frames(&self) -> usize {
        self.left.len()
    }
}

/// LYNX's stand-in for FL's file when FL is not installed: the same length and peak, synthesised.
pub fn fallback_sound(sound: i32, rate: f64) -> Sample {
    struct Shape {
        seconds: f64,
        hz: f64,
        peak: f32,
    }
    // the length and peak of FL's files: 4612, 657, 3000, 9467 and 67 frames at 44.1 kHz
    const SHAPES: [Shape; SOUND_COUNT] = [
        Shape { seconds: 4612.0 / 44100.0, hz: 0.0, peak: 0.8 },
        Shape { seconds: 657.0 / 44100.0, hz: 2500.0, peak: 1.0 },
        Shape { seconds: 3000.0 / 44100.0, hz: 1000.0, peak: 0.645 },
        Shape { seconds: 9467.0 / 44100.0, hz: 587.0, peak: 1.0 },
        Shape { seconds: 67.0 / 44100.0, hz: 0.0, peak: 0.488 },
    ];
    let sound = clamp_sound(sound) as usize;
    let shape = &SHAPES[sound];
    let frames = ((shape.seconds * rate).round() as i64).max(2) as usize;
    let mut s = Sample { rate, ..Default::default() };
    let two_pi = std::f64::consts::TAU;
    let mut noise: u32 = 0x9e37_79b9;
    let (mut hp1, mut hp2, mut last_noise, mut last_hp) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for i in 0..frames {
        let t = i as f32 / frames as f32; // 0 → 1 over the sound
        let phase = two_pi * shape.hz * i as f64 / rate;
        let v = match sound {
            0 => {
                // hi-hat: high-passed noise, a fast decay
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                let n = noise as i32 as f32 * (1.0 / 2147483648.0);
                hp1 = 0.35 * (hp1 + n - last_noise);
                last_noise = n;
                hp2 = 0.35 * (hp2 + hp1 - last_hp);
                last_hp = hp1;
                hp2 * (-6.0 * t).exp()
            }
            1 => {
                // tick: a very short, bright sine
                (phase.sin() as f32) * (-5.0 * t).exp()
            }
            2 => {
                // beep: a flat sine with soft edges
                (phase.sin() as f32) * (1.0f32).min(t / 0.05).min((1.0 - t) / 0.05)
            }
            3 => {
                // cowbell: two square partials (× 1.44), ringing decay
                let a = if phase.sin() >= 0.0 { 1.0 } else { -1.0 };
                let b = if (phase * 1.44).sin() >= 0.0 { 1.0 } else { -1.0 };
                (a + b) * (-4.0 * t).exp()
            }
            _ => {
                // pulse: one raised-cosine bump
                0.5 * (1.0 - (two_pi * t as f64).cos() as f32)
            }
        };
        s.left.push(v);
    }
    let peak = s.left.iter().fold(0.0f32, |p, v| p.max(v.abs()));
    if peak > 0.0 {
        for v in &mut s.left {
            *v *= shape.peak / peak;
        }
    }
    s.right = s.left.clone();
    s
}

/// One click playing: a beat or a downbeat of a [`Sample`], resampled to the output rate. A new click cuts
/// the one before.
#[derive(Clone, Debug)]
pub struct Voice {
    sample: Option<Sample>,
    output_rate: f64,
    position: f64,
    step: f64,
    gain: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self { sample: None, output_rate: 44100.0, position: 0.0, step: 1.0, gain: BEAT_GAIN }
    }
}

impl Voice {
    pub fn set_output_rate(&mut self, rate: f64) {
        self.output_rate = if rate > 0.0 { rate } else { 44100.0 };
    }

    pub fn trigger(&mut self, sample: Option<&Sample>, downbeat: bool) {
        self.sample = sample.filter(|s| s.frames() > 0).cloned();
        self.position = 0.0;
        let Some(s) = &self.sample else { return };
        self.step = s.rate / self.output_rate * if downbeat { DOWNBEAT_PITCH } else { 1.0 };
        self.gain = if downbeat { DOWNBEAT_GAIN } else { BEAT_GAIN };
    }

    pub fn stop(&mut self) {
        self.sample = None;
    }

    pub fn playing(&self) -> bool {
        self.sample.is_some()
    }

    /// Adds the next frame × `level`; false once the sound has ended.
    pub fn next(&mut self, level: f32, l: &mut f32, r: &mut f32) -> bool {
        let Some(s) = &self.sample else { return false };
        let i = self.position as usize;
        let frames = s.frames();
        if i >= frames {
            self.sample = None;
            return false;
        }
        let frac = (self.position - i as f64) as f32;
        let at = |v: &[f32], k: usize| if k < frames { v[k] } else { 0.0 };
        let g = self.gain * level;
        *l += g * (at(&s.left, i) + (at(&s.left, i + 1) - at(&s.left, i)) * frac);
        *r += g * (at(&s.right, i) + (at(&s.right, i + 1) - at(&s.right, i)) * frac);
        self.position += self.step;
        true
    }
}

/// Where the clicks fall. A meter span starts a bar at `tick` and has bars of `bar` ticks and beats of
/// `beat` ticks (round 190fg: a 6/8 bar is 3 quarters clicked in six eighths).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub tick: i64,
    pub bar: i64,
    pub beat: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Beat {
    pub start: i64,
    pub downbeat: bool,
}

fn floor_div(a: i64, b: i64) -> i64 {
    a / b - if a % b != 0 && ((a < 0) != (b < 0)) { 1 } else { 0 }
}

/// The beat a position falls in: its first tick, and whether a bar starts there. Before the first span (a
/// count-in) the first span's grid runs backwards.
pub fn beat_at(position: f64, spans: &[Span], base: Span) -> Beat {
    let t = position.floor() as i64;
    let mut s = base;
    for (i, span) in spans.iter().enumerate() {
        if span.tick <= t || i == 0 {
            s = *span;
        }
    }
    let beat = s.beat.max(1);
    let bar = s.bar.max(1);
    let k = floor_div(t - s.tick, beat);
    let start = s.tick + k * beat;
    let into_bar = (start - s.tick) - floor_div(start - s.tick, bar) * bar;
    Beat { start, downbeat: into_bar == 0 }
}

/// Reads a sound file into a [`Sample`] (JUCE's `AudioFormatReader` in the C++).
pub trait SampleLoader {
    fn load(&self, path: &Path) -> Option<Sample>;
}

/// No files (the tests and any caller without an audio format library): every sound falls back.
pub struct NoLoader;
impl SampleLoader for NoLoader {
    fn load(&self, _path: &Path) -> Option<Sample> {
        None
    }
}

/// The basic WAV reader (PCM 8/16/24/32-bit and IEEE float), from a file.
pub struct WavLoader;
impl SampleLoader for WavLoader {
    fn load(&self, path: &Path) -> Option<Sample> {
        parse_wav(&std::fs::read(path).ok()?)
    }
}

fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*d.get(at)?, *d.get(at + 1)?]))
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*d.get(at)?, *d.get(at + 1)?, *d.get(at + 2)?, *d.get(at + 3)?]))
}

/// A RIFF/WAVE file's PCM or float samples as a [`Sample`] (up to 4 s, two channels; mono on both sides).
pub fn parse_wav(data: &[u8]) -> Option<Sample> {
    if data.get(0..4)? != b"RIFF" || data.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut at = 12;
    let (mut format, mut channels, mut rate, mut bits) = (0u16, 0u16, 0f64, 0u16);
    while at + 8 <= data.len() {
        let id = data.get(at..at + 4)?;
        let size = be32(data, at + 4)? as usize;
        let body = data.get(at + 8..(at + 8 + size).min(data.len()))?;
        if id == b"fmt " {
            format = be16(body, 0)?;
            channels = be16(body, 2)?;
            rate = be32(body, 4)? as f64;
            bits = be16(body, 14)?;
        } else if id == b"data" && channels > 0 && rate > 0.0 {
            let bytes = (bits as usize / 8).max(1);
            let frame_bytes = bytes * channels as usize;
            if frame_bytes == 0 {
                return None;
            }
            let frames = (body.len() / frame_bytes).min((rate * 4.0) as usize);
            let mut s = Sample { rate, from_fl: true, ..Default::default() };
            let mut right = Vec::with_capacity(frames);
            for f in 0..frames {
                let frame = &body[f * frame_bytes..];
                let read = |ch: usize| -> f32 {
                    let b = &frame[ch * bytes..];
                    match (format, bits) {
                        (3, 32) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                        (3, 64) => f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32,
                        (_, 8) => (b[0] as f32 - 128.0) / 128.0,
                        (_, 16) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
                        (_, 24) => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8388608.0,
                        (_, 32) => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2147483648.0,
                        _ => 0.0,
                    }
                };
                s.left.push(read(0));
                right.push(read(if channels > 1 { 1 } else { 0 }));
            }
            s.right = right;
            return Some(s);
        }
        at += 8 + size + (size & 1);
    }
    None
}

/// The five sounds, FL's files where `fl_data_folder/System` has them (empty folder: the fallbacks).
pub fn load_sounds(fl_data_folder: Option<&Path>, loader: &dyn SampleLoader) -> [Sample; SOUND_COUNT] {
    std::array::from_fn(|i| {
        if let Some(folder) = fl_data_folder {
            let file = folder.join("System").join(sound_file_name(i as i32));
            if let Some(s) = loader.load(&file) {
                if s.frames() > 0 && s.rate > 0.0 {
                    return s;
                }
            }
        }
        fallback_sound(i as i32, 44100.0)
    })
}

/// `Transport.h`'s state the metronome reads, as one block's snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Signature {
    pub tick: i64,
    pub length: i64,
    pub beat: i64,
}

#[derive(Clone, Debug)]
pub struct TransportState {
    pub playing: bool,
    pub metronome: bool,
    pub metronome_only_recording: bool,
    pub recording: bool,
    pub metronome_sound: i32,
    pub metronome_volume: f64,
    pub metronome_track: i32,
    pub beats_per_bar: i32,
    pub beat_unit: i32,
    pub song_mode: bool,
    pub signatures: Vec<Signature>,
    pub signature_version: u32,
    pub position_ticks: f64,
    pub count_in: f64,
    pub ticks_per_sample: f64,
}

impl Default for TransportState {
    fn default() -> Self {
        Self {
            playing: false,
            metronome: false,
            metronome_only_recording: false,
            recording: false,
            metronome_sound: DEFAULT_SOUND as i32,
            metronome_volume: 1.0,
            metronome_track: MASTER_TRACK,
            beats_per_bar: 4,
            beat_unit: 4,
            song_mode: false,
            signatures: Vec::new(),
            signature_version: 0,
            position_ticks: 0.0,
            count_in: 0.0,
            ticks_per_sample: 960.0 * 130.0 / (60.0 * 44100.0),
        }
    }
}

/// The metronome: one click per beat of the meter, the downbeat two semitones up and louder. The
/// Channel Rack node renders it each block and the mixer adds it to the "Metronome track".
pub struct Metronome {
    sounds: [Sample; SOUND_COUNT],
    voice: Voice,
    left: Vec<f32>,
    right: Vec<f32>,
    last_beat: i64,
    has_last_beat: bool,
    signatures: [Span; MAX_SIGNATURES],
    signature_count: usize,
    signature_version: u32,
}

impl Metronome {
    /// Loads the five sounds: FL's own files from `fl_data_folder` (FL's "Data" folder), LYNX's
    /// stand-ins for any that is missing. Off the audio thread.
    pub fn new(fl_data_folder: Option<&Path>, loader: &dyn SampleLoader) -> Self {
        Self {
            sounds: load_sounds(fl_data_folder, loader),
            voice: Voice::default(),
            left: Vec::new(),
            right: Vec::new(),
            last_beat: -1,
            has_last_beat: false,
            signatures: [Span::default(); MAX_SIGNATURES],
            signature_count: 0,
            signature_version: 0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64, maximum_block_size: usize) {
        self.voice.set_output_rate(sample_rate);
        self.voice.stop();
        self.last_beat = -1;
        self.has_last_beat = false;
        let size = maximum_block_size.max(8192);
        self.left = vec![0.0; size];
        self.right = vec![0.0; size];
    }

    pub fn sound(&self, index: i32) -> &Sample {
        &self.sounds[clamp_sound(index) as usize]
    }

    /// The block buffers the Channel Rack hands to the mixer (sized by `prepare`).
    pub fn buffer_left(&self) -> &[f32] {
        &self.left
    }
    pub fn buffer_right(&self) -> &[f32] {
        &self.right
    }
    pub fn capacity(&self) -> usize {
        self.left.len()
    }

    /// Audio thread: the block's click into `out_left` / `out_right` (cleared first). False = silent block.
    pub fn render(&mut self, transport: &TransportState, out_left: &mut [f32], out_right: &mut [f32]) -> bool {
        let n = out_left.len().min(out_right.len());
        out_left[..n].fill(0.0);
        out_right[..n].fill(0.0);

        let count_in = transport.count_in;
        let counting = count_in > 0.0 && !transport.playing;

        if !counting
            && (!transport.playing
                || !transport.metronome
                || (transport.metronome_only_recording && !transport.recording))
        {
            self.last_beat = -1;
            self.has_last_beat = false;
            self.voice.stop();
            return false;
        }

        let beats_per_bar = transport.beats_per_bar.max(1);
        let meter = Meter::new(beats_per_bar, meter_unit(transport.beat_unit));
        let song_mode = transport.song_mode;

        // in song mode, bars follow the Playlist time-signature changes (consistent copy of the table)
        if song_mode {
            let before = transport.signature_version;
            if (before & 1) == 0 && before != self.signature_version {
                let count = transport.signatures.len().min(MAX_SIGNATURES);
                let mut copy = [Span::default(); MAX_SIGNATURES];
                for (to, sig) in copy.iter_mut().zip(&transport.signatures[..count]) {
                    *to = Span { tick: sig.tick, bar: sig.length, beat: sig.beat };
                }
                self.signatures = copy;
                self.signature_count = count;
                self.signature_version = before;
            }
        }

        let base = Span { tick: 0, bar: meter.bar(), beat: meter.beat() };
        let start_tick = transport.position_ticks - if counting { count_in } else { 0.0 };
        let tps = transport.ticks_per_sample;
        let level = metronome_gain(transport.metronome_volume);
        let mut any = false;

        for i in 0..n {
            let spans = if song_mode { &self.signatures[..self.signature_count] } else { &[][..] };
            let beat = beat_at(start_tick + i as f64 * tps, spans, base);

            if !self.has_last_beat || beat.start != self.last_beat {
                self.last_beat = beat.start;
                self.has_last_beat = true;
                let sound = self.sounds[clamp_sound(transport.metronome_sound) as usize].clone();
                self.voice.trigger(Some(&sound), beat.downbeat);
            }

            if self.voice.next(level, &mut out_left[i], &mut out_right[i]) {
                any = true;
            }
        }
        any
    }
}

/// FL's Data folder's `System` sounds, for a caller that has one.
pub fn fl_sound_paths(fl_data_folder: &Path) -> [PathBuf; SOUND_COUNT] {
    std::array::from_fn(|i| fl_data_folder.join("System").join(sound_file_name(i as i32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_names_files_and_legacy_values() {
        assert_eq!(sound_name(0), "Hi-hat");
        assert_eq!(sound_name(4), "Pulse");
        assert_eq!(sound_name(99), "Pulse");
        assert_eq!(sound_file_name(2), "Metronome3.wav");
        assert_eq!(clamp_sound(-1), 1);
        assert_eq!(sound_from_legacy(0), 1);
        assert_eq!(sound_from_legacy(1), 0);
        assert_eq!(sound_from_legacy(5), 4);
        assert_eq!(sound_from_legacy(6), 1);
        assert_eq!(target_track(0, 10), 0);
        assert_eq!(target_track(3, 10), 3);
        assert_eq!(target_track(10, 10), 0);
    }

    #[test]
    fn fallback_sounds_have_fl_lengths_and_peaks() {
        let expected = [(4612usize, 0.8f32), (657, 1.0), (3000, 0.645), (9467, 1.0), (67, 0.488)];
        for (i, (frames, peak)) in expected.into_iter().enumerate() {
            let s = fallback_sound(i as i32, 44100.0);
            assert_eq!(s.frames(), frames, "sound {i}");
            let measured = s.left.iter().fold(0.0f32, |p, v| p.max(v.abs()));
            assert!((measured - peak).abs() < 1e-3, "sound {i}: {measured} != {peak}");
            assert_eq!(s.left, s.right);
        }
    }

    #[test]
    fn beats_follow_the_meter() {
        let base = Span { tick: 0, bar: 4 * 960, beat: 960 };
        assert_eq!(beat_at(0.0, &[], base), Beat { start: 0, downbeat: true });
        assert_eq!(beat_at(960.0, &[], base), Beat { start: 960, downbeat: false });
        assert_eq!(beat_at(3839.0, &[], base), Beat { start: 2880, downbeat: false });
        assert_eq!(beat_at(3840.0, &[], base), Beat { start: 3840, downbeat: true });
        // a count-in before 0 runs the first span's grid backwards
        assert_eq!(beat_at(-1.0, &[], base), Beat { start: -960, downbeat: false });
        assert_eq!(beat_at(-960.0, &[], base), Beat { start: -960, downbeat: false });
        // 6/8: a bar is 3 quarters, clicked in six eighths
        let six8 = Span { tick: 0, bar: 3 * 960, beat: 480 };
        assert_eq!(beat_at(480.0, &[], six8), Beat { start: 480, downbeat: false });
        assert_eq!(beat_at(2880.0, &[], six8), Beat { start: 2880, downbeat: true });
        // a signature change at 3840 starts a new bar
        let spans = [Span { tick: 3840, bar: 2 * 960, beat: 960 }];
        assert_eq!(beat_at(3840.0, &spans, base), Beat { start: 3840, downbeat: true });
    }

    // Port of tests/Follow190fgTests.inc `follow190fg_metronome_clicks_the_meters_beats`
    // (the meter-length and FLP/ALS/MIDI cases are lynx-core's / the formats crates').
    #[test]
    fn follow190fg_metronome_clicks_the_meters_beats() {
        let clicks = |base: Span, spans: &[Span], from: f64, to: f64| {
            let mut out: Vec<Beat> = Vec::new();
            let mut t = from;
            while t < to {
                let b = beat_at(t, spans, base);
                if out.last().is_none_or(|last| last.start != b.start) {
                    out.push(b);
                }
                t += 7.0;
            }
            out
        };
        let six = clicks(Span { tick: 0, bar: 3 * 960, beat: 480 }, &[], 0.0, 6.0 * 960.0);
        assert_eq!(six.len(), 12);
        for (i, b) in six.iter().enumerate() {
            assert_eq!(b.start, i as i64 * 960 / 2);
            assert_eq!(b.downbeat, i % 6 == 0);
        }
        let four = clicks(Span { tick: 0, bar: 4 * 960, beat: 960 }, &[], 0.0, 8.0 * 960.0);
        assert_eq!(four.len(), 8);
        for (i, b) in four.iter().enumerate() {
            assert_eq!(b.start, i as i64 * 960);
            assert_eq!(b.downbeat, i % 4 == 0);
        }
        // song mode: 6/8 from 0, 4/4 from beat 6 (spans as the engine's signature table)
        let spans = [
            Span { tick: 0, bar: 3 * 960, beat: 480 },
            Span { tick: 6 * 960, bar: 4 * 960, beat: 960 },
        ];
        let mixed = clicks(Span { tick: 0, bar: 4 * 960, beat: 960 }, &spans, 0.0, 10.0 * 960.0);
        assert_eq!(mixed.len(), 16);
        assert_eq!(mixed[12], Beat { start: 6 * 960, downbeat: true });
        assert_eq!(mixed[13], Beat { start: 7 * 960, downbeat: false });
        assert!(mixed[6].downbeat);
        // a one-bar count-in before 0 in 6/8: six clicks, the first the downbeat
        let count_in = clicks(Span { tick: 0, bar: 3 * 960, beat: 480 }, &[], -3.0 * 960.0, 0.0);
        assert_eq!(count_in.len(), 6);
        assert_eq!(count_in[0], Beat { start: -3 * 960, downbeat: true });
        assert!(!count_in[1].downbeat);
    }

    #[test]
    fn a_voice_resamples_and_ends() {
        let s = Sample { left: vec![1.0, 1.0, 1.0, 1.0], right: vec![1.0, 1.0, 1.0, 1.0], rate: 44100.0, from_fl: false };
        let mut v = Voice::default();
        v.set_output_rate(44100.0);
        v.trigger(Some(&s), false);
        let (mut l, mut r) = (0.0, 0.0);
        assert!(v.next(1.0, &mut l, &mut r));
        assert!((l - BEAT_GAIN).abs() < 1e-6);
        assert_eq!(l, r);
        for _ in 0..5 {
            let (mut l, mut r) = (0.0, 0.0);
            v.next(1.0, &mut l, &mut r);
        }
        assert!(!v.playing());
        v.trigger(Some(&s), true);
        let (mut l, mut r) = (0.0, 0.0);
        v.next(1.0, &mut l, &mut r);
        assert!((l - DOWNBEAT_GAIN).abs() < 1e-6);
    }

    fn wav(frames: &[i16], channels: u16, rate: u32) -> Vec<u8> {
        let data: Vec<u8> = frames.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
        out.extend_from_slice(&(channels * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    #[test]
    fn wav_reading() {
        let s = parse_wav(&wav(&[0, 16384, -16384, 32767], 2, 48000)).unwrap();
        assert_eq!(s.rate, 48000.0);
        assert_eq!(s.frames(), 2);
        assert_eq!(s.left, vec![0.0, -0.5]);
        assert_eq!(s.right, vec![0.5, 32767.0 / 32768.0]);
        assert!(s.from_fl);
        // mono goes to both sides
        let m = parse_wav(&wav(&[1000, 2000], 1, 44100)).unwrap();
        assert_eq!(m.left, m.right);
        assert!(parse_wav(b"not a wav").is_none());
        assert!(parse_wav(&wav(&[0], 2, 44100)[..20]).is_none());
    }

    #[test]
    fn missing_fl_files_fall_back() {
        let sounds = load_sounds(Some(Path::new("/nonexistent")), &NoLoader);
        assert_eq!(sounds[1].frames(), 657);
        assert!(!sounds[1].from_fl);
    }

    #[test]
    fn render_clicks_the_beats() {
        let mut m = Metronome::new(None, &NoLoader);
        m.prepare(44100.0, 512);
        let mut t = TransportState {
            playing: true,
            metronome: true,
            ticks_per_sample: 960.0 * 120.0 / (60.0 * 44100.0),
            ..Default::default()
        };
        let (mut l, mut r) = (vec![0.0; 4410], vec![0.0; 4410]);
        assert!(m.render(&t, &mut l, &mut r));
        assert!(l.iter().any(|v| *v != 0.0));
        assert_eq!(l, r);
        // the same beat does not retrigger
        let first = m.last_beat;
        let (mut l2, mut r2) = (vec![0.0; 100], vec![0.0; 100]);
        m.render(&t, &mut l2, &mut r2);
        assert_eq!(m.last_beat, first);
        // off: silent and reset
        t.metronome = false;
        assert!(!m.render(&t, &mut l2, &mut r2));
        assert_eq!(m.last_beat, -1);
        assert!(!m.voice.playing());
    }

    #[test]
    fn count_in_clicks_without_playing() {
        let mut m = Metronome::new(None, &NoLoader);
        m.prepare(44100.0, 256);
        let t = TransportState {
            count_in: 960.0,
            position_ticks: 0.0,
            metronome: false,
            ticks_per_sample: 960.0 * 120.0 / (60.0 * 44100.0),
            ..Default::default()
        };
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        assert!(m.render(&t, &mut l, &mut r));
    }
}
