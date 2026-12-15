//! Port of `src/core/MetronomeVoice.h`: FL-style metronome sounds and click voice.
//!
//! Five sounds (Hi-hat, Tick, Beep, Cowbell, Pulse). Fallback synthesis matches FL's file
//! lengths/peaks when the FL install is unavailable. The click voice resamples to the output
//! rate and applies beat/downbeat gain and pitch.

pub const SOUND_COUNT: usize = 5;
pub const DEFAULT_SOUND: i32 = 1; // Tick
pub const BEAT_GAIN: f32 = 0.6233;
pub const DOWNBEAT_GAIN: f32 = 0.9404;
pub const DOWNBEAT_PITCH: f64 = 1.122462048309373; // 2^(2/12)
pub const MASTER_TRACK: i32 = 0;

const NAMES: [&str; SOUND_COUNT] = ["Hi-hat", "Tick", "Beep", "Cowbell", "Pulse"];
const FILES: [&str; SOUND_COUNT] = [
    "Metronome.wav",
    "Metronome2.wav",
    "Metronome3.wav",
    "Metronome4.wav",
    "Metronome5.wav",
];

pub fn sound_name(sound: i32) -> &'static str {
    NAMES[clamp_sound(sound) as usize]
}

pub fn sound_file_name(sound: i32) -> &'static str {
    FILES[clamp_sound(sound) as usize]
}

pub fn clamp_sound(sound: i32) -> i32 {
    if sound >= 0 && (sound as usize) < SOUND_COUNT { sound } else { DEFAULT_SOUND }
}

/// ui-options.txt before round 165z-a2 kept 0 as the old LYNX click (now mapped to Tick).
pub fn sound_from_legacy(legacy: i32) -> i32 {
    if legacy >= 1 && legacy <= SOUND_COUNT as i32 { legacy - 1 } else { DEFAULT_SOUND }
}

/// 0 = Master ("---"), or an insert if it exists in this song.
pub fn target_track(setting: i32, mixer_tracks: i32) -> i32 {
    if setting > 0 && setting < mixer_tracks { setting } else { MASTER_TRACK }
}

#[derive(Clone, Debug)]
pub struct Sample {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub rate: f64,
    pub from_fl: bool,
}

impl Sample {
    pub fn frames(&self) -> i32 {
        self.left.len() as i32
    }
}

struct Shape {
    seconds: f64,
    hz: f64,
    peak: f32,
}

/// LYNX's stand-in for FL's file when FL is not installed: same length and peak, synthesised.
pub fn fallback_sound(sound: i32, rate: f64) -> Sample {
    const SHAPES: [Shape; SOUND_COUNT] = [
        Shape { seconds: 4612.0 / 44100.0, hz: 0.0, peak: 0.8 },
        Shape { seconds: 657.0 / 44100.0, hz: 2500.0, peak: 1.0 },
        Shape { seconds: 3000.0 / 44100.0, hz: 1000.0, peak: 0.645 },
        Shape { seconds: 9467.0 / 44100.0, hz: 587.0, peak: 1.0 },
        Shape { seconds: 67.0 / 44100.0, hz: 0.0, peak: 0.488 },
    ];
    let sound = clamp_sound(sound);
    let shape = &SHAPES[sound as usize];
    let frames = (shape.seconds * rate).round() as i32;
    let frames = frames.max(2) as usize;
    let mut left = vec![0.0f32; frames];
    let two_pi = 6.283185307179586f64;
    let mut noise: u32 = 0x9e3779b9;
    let mut hp1 = 0.0f32;
    let mut hp2 = 0.0f32;
    let mut last_noise = 0.0f32;
    let mut last_hp = 0.0f32;
    for i in 0..frames {
        let t = i as f32 / frames as f32;
        let phase = two_pi * shape.hz * i as f64 / rate;
        let mut v = 0.0f32;
        match sound {
            0 => {
                // hi-hat: high-passed noise, a fast decay
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                let n = (noise as i32) as f32 * (1.0f32 / 2147483648.0f32);
                hp1 = 0.35 * (hp1 + n - last_noise);
                last_noise = n;
                hp2 = 0.35 * (hp2 + hp1 - last_hp);
                last_hp = hp1;
                v = hp2 * (-6.0f32 * t).exp();
            }
            1 => {
                // tick: a very short, bright sine
                v = (phase.sin() as f32) * (-5.0f32 * t).exp();
            }
            2 => {
                // beep: a flat sine with soft edges
                let edge = (t / 0.05).min((1.0 - t) / 0.05).min(1.0);
                v = (phase.sin() as f32) * edge;
            }
            3 => {
                // cowbell: two square partials (x1.44), ringing decay
                let a: f32 = if phase.sin() >= 0.0 { 1.0 } else { -1.0 };
                let b: f32 = if (phase * 1.44).sin() >= 0.0 { 1.0 } else { -1.0 };
                v = (a + b) * (-4.0f32 * t).exp();
            }
            _ => {
                // pulse: one raised-cosine bump
                v = 0.5 * (1.0 - (two_pi * t as f64).cos() as f32);
            }
        }
        left[i] = v;
    }
    let mut peak = 0.0f32;
    for &v in &left {
        peak = peak.max(v.abs());
    }
    if peak > 0.0 {
        let scale = shape.peak / peak;
        for v in &mut left {
            *v *= scale;
        }
    }
    let right = left.clone();
    Sample { left, right, rate, from_fl: false }
}

/// One click playing: a beat or downbeat of a Sample, resampled to the output rate.
#[derive(Clone, Debug)]
pub struct Voice {
    sample: Option<*const Sample>,
    output_rate: f64,
    position: f64,
    step: f64,
    gain: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self::new()
    }
}

impl Voice {
    pub fn new() -> Self {
        Self {
            sample: None,
            output_rate: 44100.0,
            position: 0.0,
            step: 1.0,
            gain: BEAT_GAIN,
        }
    }

    pub fn set_output_rate(&mut self, rate: f64) {
        self.output_rate = if rate > 0.0 { rate } else { 44100.0 };
    }

    /// A new click cuts the one before.
    pub fn trigger(&mut self, s: Option<&Sample>, downbeat: bool) {
        let s = s.filter(|s| s.frames() > 0);
        self.sample = s.map(|p| p as *const Sample);
        self.position = 0.0;
        if let Some(sp) = s {
            self.step = sp.rate / self.output_rate * if downbeat { DOWNBEAT_PITCH } else { 1.0 };
            self.gain = if downbeat { DOWNBEAT_GAIN } else { BEAT_GAIN };
        }
    }

    pub fn stop(&mut self) {
        self.sample = None;
    }

    pub fn playing(&self) -> bool {
        self.sample.is_some()
    }

    /// Adds the next frame * `level`; returns false once the sound has ended.
    pub fn next_frame(&mut self, level: f32, l: &mut f32, r: &mut f32) -> bool {
        let Some(ptr) = self.sample else { return false; };
        // SAFETY: caller must ensure the Sample passed to trigger() outlives this Voice.
        let sample = unsafe { &*ptr };
        let i = self.position as i32;
        let frames = sample.frames();
        if i >= frames {
            self.sample = None;
            return false;
        }
        let frac = (self.position - i as f64) as f32;
        let at = |v: &[f32], k: i32| -> f32 {
            if k < frames { v[k as usize] } else { 0.0 }
        };
        let g = self.gain * level;
        *l += g * (at(&sample.left, i) + (at(&sample.left, i + 1) - at(&sample.left, i)) * frac);
        *r += g * (at(&sample.right, i) + (at(&sample.right, i + 1) - at(&sample.right, i)) * frac);
        self.position += self.step;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub tick: i64,
    pub bar: i64,
    pub beat: i64,
}

impl Default for Span {
    fn default() -> Self {
        Self { tick: 0, bar: 4, beat: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beat {
    pub start: i64,
    pub downbeat: bool,
}

/// The beat a position falls in: its first tick, and whether a bar starts there.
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
    let floor_div = |a: i64, b: i64| -> i64 { a / b - if (a % b != 0) && ((a < 0) != (b < 0)) { 1 } else { 0 } };
    let k = floor_div(t - s.tick, beat);
    let start = s.tick + k * beat;
    let into_bar = (start - s.tick) - floor_div(start - s.tick, bar) * bar;
    Beat { start, downbeat: into_bar == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_files_and_clamp() {
        assert_eq!(sound_name(0), "Hi-hat");
        assert_eq!(sound_name(4), "Pulse");
        assert_eq!(sound_name(99), "Tick"); // clamped to default
        assert_eq!(sound_file_name(1), "Metronome2.wav");
        assert_eq!(clamp_sound(-1), DEFAULT_SOUND);
        assert_eq!(clamp_sound(3), 3);
    }

    #[test]
    fn legacy_mapping() {
        assert_eq!(sound_from_legacy(0), DEFAULT_SOUND); // old LYNX click -> Tick
        assert_eq!(sound_from_legacy(1), 0); // hi-hat
        assert_eq!(sound_from_legacy(5), 4); // pulse
        assert_eq!(sound_from_legacy(99), DEFAULT_SOUND);
    }

    #[test]
    fn target_track_rules() {
        assert_eq!(target_track(0, 10), MASTER_TRACK);
        assert_eq!(target_track(5, 10), 5);
        assert_eq!(target_track(10, 10), MASTER_TRACK); // out of range (== mixerTracks)
        assert_eq!(target_track(-1, 10), MASTER_TRACK);
    }

    #[test]
    fn fallback_sound_lengths_and_peaks() {
        // expected frames at 44100 Hz and peak per C++ shape table
        let cases = [(4612usize, 0.8f32), (657, 1.0), (3000, 0.645), (9467, 1.0), (67, 0.488)];
        for (i, (frames, peak)) in cases.iter().enumerate() {
            let s = fallback_sound(i as i32, 44100.0);
            assert_eq!(s.left.len(), *frames, "sound {i} frames");
            assert_eq!(s.right.len(), *frames);
            assert!(!s.from_fl);
            let got = s.left.iter().fold(0.0f32, |a, &v| a.max(v.abs()));
            assert!((got - *peak).abs() < 0.01, "sound {i} peak {got} != {peak}");
        }
    }

    #[test]
    fn voice_plays_and_stops() {
        let s = fallback_sound(1, 44100.0);
        let mut v = Voice::new();
        v.set_output_rate(44100.0);
        assert!(!v.playing());
        v.trigger(Some(&s), false);
        assert!(v.playing());
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        let mut n = 0;
        while v.next_frame(1.0, &mut l, &mut r) {
            n += 1;
            if n > 100000 { break; }
        }
        assert_eq!(n, s.frames() as usize);
        assert!(!v.playing());
        assert!(l.abs() > 0.0 || r.abs() > 0.0);
    }

    #[test]
    fn downbeat_uses_downbeat_gain_and_pitch() {
        let s = fallback_sound(2, 44100.0); // beep, flat
        let mut v1 = Voice::new();
        v1.set_output_rate(44100.0);
        v1.trigger(Some(&s), false);
        let mut v2 = Voice::new();
        v2.set_output_rate(44100.0);
        v2.trigger(Some(&s), true);
        // downbeat advances faster (pitch up) so it finishes sooner
        let mut n1 = 0;
        let mut l = 0.0;
        let mut r = 0.0;
        while v1.next_frame(1.0, &mut l, &mut r) { n1 += 1; if n1 > 200000 { break; } }
        let mut n2 = 0;
        let mut l = 0.0;
        let mut r = 0.0;
        while v2.next_frame(1.0, &mut l, &mut r) { n2 += 1; if n2 > 200000 { break; } }
        assert!(n2 < n1, "downbeat should finish sooner: {n2} vs {n1}");
    }

    // ---- tests/Audit165zA2Tests.inc: the FL menu table and the measured click levels, exact.
    #[test]
    fn fl_menu_table_matches_audit165za2() {
        assert_eq!(SOUND_COUNT, 5);
        assert_eq!(DEFAULT_SOUND, 1);
        let names: [&str; 5] = ["Hi-hat", "Tick", "Beep", "Cowbell", "Pulse"];
        for (i, n) in names.iter().enumerate() {
            assert_eq!(sound_name(i as i32), *n);
        }
        assert_eq!(sound_file_name(0), "Metronome.wav");
        assert_eq!(sound_file_name(1), "Metronome2.wav");
        assert_eq!(sound_file_name(4), "Metronome5.wav");
        assert_eq!(clamp_sound(-1), DEFAULT_SOUND);
        assert_eq!(clamp_sound(5), DEFAULT_SOUND);
        assert_eq!(clamp_sound(3), 3);
        assert_eq!(sound_from_legacy(0), 1);
        assert_eq!(sound_from_legacy(1), 0);
        assert_eq!(sound_from_legacy(2), 1);
        assert_eq!(sound_from_legacy(3), 2);
        assert_eq!(sound_from_legacy(4), 3);
        assert_eq!(sound_from_legacy(5), 4);
        assert_eq!(sound_from_legacy(9), 1);
        assert_eq!(sound_from_legacy(-3), 1);
        assert_eq!(target_track(0, 17), 0);
        assert_eq!(target_track(5, 17), 5);
        assert_eq!(target_track(17, 17), 0);
        assert_eq!(target_track(-2, 17), 0);
    }

    #[test]
    fn click_levels_measured_in_fl_audit165za2() {
        // a ramp stands in for a sound: the output shows the gain, the pitch and the interpolation
        let ramp: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
        let s = Sample { left: ramp.clone(), right: ramp, rate: 44100.0, from_fl: false };
        let collect = |v: &mut Voice, level: f32| -> Vec<f32> {
            let mut out = Vec::new();
            let (mut a, mut b);
            loop {
                a = 0.0;
                b = 0.0;
                if !v.next_frame(level, &mut a, &mut b) {
                    break;
                }
                out.push(a);
            }
            out
        };
        let mut v = Voice::new();
        v.set_output_rate(44100.0);
        v.trigger(Some(&s), false);
        let l = collect(&mut v, 1.0);
        assert_eq!(l.len(), 100);
        assert!((l[50] - 0.6233f32 * 0.5).abs() < 1e-5, "beat {} ", l[50]);
        // the downbeat: two semitones up x 0.9404
        v.trigger(Some(&s), true);
        let l = collect(&mut v, 1.0);
        assert_eq!(l.len(), 90); // ceil(100 / 1.1225)
        let want = 0.9404f32 * (40.0f32 * DOWNBEAT_PITCH as f32 / 100.0);
        assert!((l[40] - want).abs() < 1e-4, "downbeat {} want {}", l[40], want);
        // at 48 kHz the 44.1 kHz file keeps its pitch (and length in time)
        v.set_output_rate(48000.0);
        v.trigger(Some(&s), false);
        assert_eq!(collect(&mut v, 0.5).len(), 109); // ceil(100 * 48000 / 44100)
        // the volume trim scales it; a new click cuts the one before
        v.set_output_rate(44100.0);
        v.trigger(Some(&s), false);
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for _ in 0..60 {
            a = 0.0;
            b = 0.0;
            assert!(v.next_frame(0.5, &mut a, &mut b));
        }
        assert!((a - 0.5f32 * 0.6233 * 0.59).abs() < 1e-5, "trim {}", a);
        v.trigger(Some(&s), false);
        a = 0.0;
        b = 0.0;
        assert!(v.next_frame(1.0, &mut a, &mut b));
        assert_eq!(a, 0.0);
        assert!(v.playing());
    }

    #[test]
    fn beat_at_basic_grid() {
        let base = Span { tick: 0, bar: 4, beat: 1 };
        let b0 = beat_at(0.0, &[], base);
        assert_eq!(b0.start, 0);
        assert!(b0.downbeat);
        let b1 = beat_at(1.0, &[], base);
        assert_eq!(b1.start, 1);
        assert!(!b1.downbeat);
        let b4 = beat_at(4.0, &[], base);
        assert_eq!(b4.start, 4);
        assert!(b4.downbeat);
        // before first span runs backwards
        let bm1 = beat_at(-1.0, &[], base);
        assert_eq!(bm1.start, -1);
        assert!(!bm1.downbeat);
    }
}
