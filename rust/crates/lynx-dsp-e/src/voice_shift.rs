//! Port of `src/core/VoiceShift.{h,cpp}`: LYNX's monophonic voice shifter (pitch, formant, a
//! hard-tune mode and a robot mode with a bit of tube drive) on the YIN detector and TD-PSOLA
//! shifter of [`crate::vocal_pitch`].
//!
//! Each channel has its own detector and shifter (as the measured reference); once shifted the
//! right channel runs 1.25 ms behind the left. Latency is two periods of the lowest detected
//! pitch (70 Hz), reported to PDC; the dry signal is delayed to match.

use lynx_dsp::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams, NoteMask};

use crate::vocal_pitch::{self as vocal, PitchDetector, Psola};

pub const MIN_HZ: f64 = 70.0;
pub const MAX_HZ: f64 = 1000.0;
pub const ROBOT_NOTE: f64 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Param {
    Pitch = 0,
    Formant = 1,
    Link = 2,
    Mode = 3,
    Drive = 4,
    Mix = 5,
    Midi = 6,
    Law = 7,
    Count = 8,
}
/// round 190ho: hidden revision of the Measured law (same index as `Count` in the C++).
pub const REVISION: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Transpose = 0,
    Quantize = 1,
    Robot = 2,
}

pub fn pitch_semitones(v: f32) -> f64 {
    -12.0 + 24.0 * v.clamp(0.0, 1.0) as f64
}
pub fn formant_semitones(v: f32) -> f64 {
    pitch_semitones(v)
}
pub fn semitone_value(st: f64) -> f32 {
    ((st + 12.0) / 24.0).clamp(0.0, 1.0) as f32
}
pub fn mode_of(v: f32) -> Mode {
    match ((v.clamp(0.0, 1.0) * 2.0).round() as i32).clamp(0, 2) {
        1 => Mode::Quantize,
        2 => Mode::Robot,
        _ => Mode::Transpose,
    }
}
pub fn drive_amount(v: f32) -> f64 {
    10.0 * v.clamp(0.0, 1.0) as f64
}
pub fn midi_channel_index(v: f32) -> i32 {
    let k = (v.clamp(0.0, 1.0) * 128.0).round() as i32;
    if k <= 0 {
        -1
    } else {
        k - 1
    }
}
pub fn midi_channel_value(channel: i32) -> f32 {
    if channel < 0 {
        0.0
    } else {
        (channel + 1).clamp(0, 128) as f32 / 128.0
    }
}
pub fn latency_for(sample_rate: f64) -> i32 {
    (2.0 * sample_rate / MIN_HZ).ceil() as i32 + 4
}

fn db_to_gain(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// the drive stage's static curve (no state): input → output at a drive amount 0 … 10
pub fn drive_curve(x: f32, amount: f64) -> f32 {
    if amount <= 0.0 {
        return x;
    }
    let g = 10f64.powf(1.72 * amount / 20.0) as f32;
    let ceiling = 10f64.powf((2.4 - 1.46 * amount - 0.025 * amount * amount) / 20.0) as f32;
    const BIAS: f32 = 0.15;
    let shaped = ceiling * ((g * x / ceiling + BIAS).tanh() - BIAS.tanh())
        / (1.0 - BIAS.tanh() * BIAS.tanh());
    let w = amount.min(1.0) as f32;
    x + w * (shaped - x)
}

/// the level (dB) the reference's voice gains when the pitch moves this many semitones against
/// the formants
pub fn tilt_db(semitones: f64) -> f64 {
    let x = semitones.clamp(-36.0, 36.0);
    if x >= 0.0 {
        3.2 * (x / 4.0).tanh()
    } else {
        0.43 * x
    }
}

pub fn info() -> EffectInfo {
    EffectInfo {
        name: "Voice Shift",
        params: vec![
            EffectParamInfo { name: "Pitch", default_value: 0.5 },
            EffectParamInfo { name: "Formant", default_value: 0.5 },
            EffectParamInfo { name: "Link", default_value: 0.0 },
            EffectParamInfo { name: "Mode", default_value: 0.0 },
            EffectParamInfo { name: "Drive", default_value: 0.0 },
            EffectParamInfo { name: "Mix", default_value: 1.0 },
            EffectParamInfo { name: "MIDI", default_value: 0.0 },
            EffectParamInfo { name: "Law", default_value: 1.0 },
        ],
    }
}

pub fn param_text(param: usize, v: f32) -> String {
    match param {
        0 | 1 => format!("{:+.1} st", pitch_semitones(v)),
        2 => if v >= 0.5 { "On" } else { "Off" }.into(),
        3 => ["Transpose", "Quantize", "Robot"][mode_of(v) as usize].into(),
        4 => format!("{:.1}", drive_amount(v)),
        5 => format!("{:.0}%", 100.0 * v.clamp(0.0, 1.0)),
        7 => if v >= 0.5 { "Measured" } else { "Classic" }.into(),
        6 => {
            let c = midi_channel_index(v);
            if c < 0 {
                "Off".into()
            } else {
                format!("Channel {}", c + 1)
            }
        }
        _ => format!("{:.2}", v),
    }
}

const DRY_RING: usize = 16384;
const LAG_RING: usize = 1024;
const RIGHT_LAG_MS: f64 = 1.25;

struct Voice {
    det: PitchDetector,
    psola: Psola,
    sung: f64,
    wanted: f64,
    shift: f64,
    unvoiced_for: f64,
    fast: f64,
    slow: f64,
    plain_left: f64,
    target: i32,
}

pub struct Shifter {
    sr: f64,
    hop: i32,
    latency: i32,
    right_lag: i32,
    voices: [Voice; 2],
    dry: Vec<f32>,
    lag_line: Vec<f32>,
    dry_pos: i64,
    lag_pos: i64,
    still: f64,
    apart: f64,
    dc_a: f32,
    dc_x: [f32; 2],
    dc_y: [f32; 2],
    meter_sung: f32,
    meter_out: f32,
    meter_midi: f32,
    held: [NoteMask; 128],
    held_count: usize,
}

impl Default for Shifter {
    fn default() -> Self {
        Self::new()
    }
}

impl Shifter {
    pub fn new() -> Self {
        Self {
            sr: 44100.0,
            hop: 128,
            latency: 1264,
            right_lag: 60,
            voices: std::array::from_fn(|_| Voice {
                det: PitchDetector::new(),
                psola: Psola::new(),
                sung: -1.0,
                wanted: 0.0,
                shift: 0.0,
                unvoiced_for: 1e9,
                fast: 0.0,
                slow: 0.0,
                plain_left: 0.0,
                target: -1,
            }),
            dry: vec![0.0; 2 * DRY_RING],
            lag_line: vec![0.0; LAG_RING],
            dry_pos: 0,
            lag_pos: 0,
            still: 1.0,
            apart: 0.0,
            dc_a: 0.999,
            dc_x: [0.0; 2],
            dc_y: [0.0; 2],
            meter_sung: -1.0,
            meter_out: -1.0,
            meter_midi: 0.0,
            held: [[0; 2]; 128],
            held_count: 0,
        }
    }
}

impl Effect for Shifter {
    fn prepare(&mut self, sample_rate: f64) {
        self.sr = if sample_rate > 0.0 { sample_rate } else { 44100.0 }.clamp(8000.0, 192000.0);
        self.hop = (128.0 * self.sr / 44100.0).round().max(16.0) as i32;
        self.latency = latency_for(self.sr).min(DRY_RING as i32 - 1);
        for v in &mut self.voices {
            v.det.prepare(self.sr, MIN_HZ, MAX_HZ, self.hop);
            v.det.set_threshold(0.15);
            v.psola.prepare(self.sr, self.sr / MIN_HZ, self.latency);
            let centre = v.det.window_centre();
            v.psola.set_mark_lag(centre);
        }
        self.right_lag = (RIGHT_LAG_MS * 0.001 * self.sr).round().clamp(0.0, LAG_RING as f64 - 1.0) as i32;
        self.dc_a = (-2.0 * std::f64::consts::PI * 10.0 / self.sr).exp() as f32;
        self.reset();
    }

    fn reset(&mut self) {
        for v in &mut self.voices {
            v.det.reset();
            v.psola.reset();
            v.sung = -1.0;
            v.wanted = 0.0;
            v.shift = 0.0;
            v.unvoiced_for = 1e9;
            v.fast = 0.0;
            v.slow = 0.0;
            v.plain_left = 0.0;
            v.target = -1;
        }
        self.dry.fill(0.0);
        self.lag_line.fill(0.0);
        self.dry_pos = 0;
        self.lag_pos = 0;
        self.still = 1.0;
        self.apart = 0.0;
        self.dc_x = [0.0; 2];
        self.dc_y = [0.0; 2];
    }

    fn set_held_notes(&mut self, channels: &[NoteMask]) {
        let count = channels.len().min(128);
        self.held[..count].copy_from_slice(&channels[..count]);
        self.held_count = count;
    }

    fn follows_held_notes(&self) -> bool {
        true
    }

    fn follows_held_notes_with(&self, params: &EffectParams) -> bool {
        midi_channel_index(params[Param::Midi as usize]) >= 0
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        let mut midi_note = -1i32;
        let ch = midi_channel_index(p[Param::Midi as usize]);
        if ch >= 0 && (ch as usize) < self.held_count {
            for k in (0..128).rev() {
                if (self.held[ch as usize][k >> 6] >> (k & 63)) & 1 != 0 {
                    midi_note = k as i32;
                    break;
                }
            }
        }
        self.meter_midi = if midi_note < 0 { 0.0 } else { midi_note as f32 };
        let robot_at = if midi_note >= 0 { midi_note as f64 } else { ROBOT_NOTE };
        let md = mode_of(p[Param::Mode as usize]);
        let pitch_st = if midi_note >= 0 {
            if md == Mode::Robot {
                0.0
            } else {
                (midi_note as f64 - ROBOT_NOTE).clamp(-24.0, 24.0)
            }
        } else {
            pitch_semitones(p[Param::Pitch as usize])
        };
        let formant_st = formant_semitones(p[Param::Formant as usize]);
        let linked = p[Param::Link as usize] >= 0.5;
        let amount = drive_amount(p[Param::Drive as usize]);
        let wet = p[Param::Mix as usize].clamp(0.0, 1.0);
        let measured = p[Param::Law as usize] >= 0.5;
        let rev1 = measured && p[REVISION] >= 0.5;

        // round 190ho: the onset gate's constants
        let (rise_db, plain_ms, fast_ms, slow_ms, floor_db, quiet_db) =
            (12.0f64, 60.0f64, 1.0f64, 30.0f64, -60.0f64, -60.0f64);
        let a_fast = 1.0 - (-1.0 / (fast_ms * 0.001 * self.sr)).exp();
        let a_slow = 1.0 - (-1.0 / (slow_ms * 0.001 * self.sr)).exp();
        let rise = db_to_gain(rise_db);
        let floor_gain = db_to_gain(floor_db);
        let quiet = db_to_gain(quiet_db);
        let plain_for = plain_ms * 0.001 * self.sr;

        let stereo = !std::ptr::eq(left.as_ptr(), right.as_ptr());
        let channels = if stereo { 2 } else { 1 };
        let glide = 1.0 - (-1.0 / (0.002 * self.sr)).exp();
        let f_shift = (formant_st / 12.0).exp2();
        let unshifted = md == Mode::Transpose
            && midi_note < 0
            && pitch_st.abs() < 1e-6
            && formant_st.abs() < 1e-6;
        let fade = 1.0 - (-1.0 / (0.02 * self.sr)).exp();
        let dc_a = self.dc_a;

        for i in 0..n {
            let clean = |v: f32| if v.is_finite() { v } else { 0.0 };
            let xin = [clean(left[i]), clean(if stereo { right[i] } else { left[i] })];
            let mut y = [0.0f32; 2];
            let mut shifted = 0.0f64;
            for c in 0..channels {
                let v = &mut self.voices[c];
                v.psola.set_unvoiced_shift(measured);
                if rev1 {
                    let mag = (xin[c] as f64).abs();
                    v.fast += a_fast * (mag - v.fast);
                    v.slow += a_slow * (mag - v.slow);
                    if v.fast > floor_gain && v.fast > rise * v.slow && v.slow < quiet && v.unvoiced_for > 0.0 {
                        v.plain_left = plain_for;
                    }
                    v.plain_left = (v.plain_left - 1.0).max(0.0);
                }
                v.psola.set_unvoiced_plain(rev1 && v.plain_left > 0.0);
                if v.det.push(xin[c]) {
                    let e = *v.det.estimate();
                    if e.voiced && e.hz > 0.0 {
                        v.psola.set_pitch(e.period, true);
                        v.sung = vocal::hz_to_note(e.hz, 440.0);
                        v.unvoiced_for = 0.0;
                        if md == Mode::Quantize {
                            v.target = vocal::nearest_note(v.sung, 0xfff, v.target, 0.03);
                            v.wanted = v.target as f64 - v.sung;
                        } else if md == Mode::Robot {
                            v.target = robot_at as i32;
                            v.wanted = robot_at - v.sung;
                        } else {
                            v.target = -1;
                            v.wanted = 0.0;
                        }
                    } else {
                        v.psola.set_pitch(0.0, false);
                        v.unvoiced_for += self.hop as f64 / self.sr;
                        if v.unvoiced_for > 0.06 {
                            v.sung = -1.0;
                            v.target = -1;
                        }
                    }
                }
                v.shift += (if md == Mode::Transpose { 1.0 } else { glide }) * (v.wanted - v.shift);
                let semis = (v.shift + pitch_st).clamp(-24.0, 24.0);
                let ratio = (semis / 12.0).exp2();
                v.psola.set_shift(ratio, if linked { ratio * f_shift } else { f_shift });
                let mut yc = [0.0f32];
                v.psola.process(&xin[c..c + 1], &mut yc, 1);
                y[c] = yc[0];
                let formant_total = if linked { semis + formant_st } else { formant_st };
                y[c] *= db_to_gain(tilt_db(semis - formant_total)) as f32;
                shifted = shifted.max(semis.abs() + formant_total.abs());
            }

            let w = (self.dry_pos & (DRY_RING as i64 - 1)) as usize;
            let rd = ((self.dry_pos - self.latency as i64) & (DRY_RING as i64 - 1)) as usize;
            self.dry[w] = xin[0];
            self.dry[w + DRY_RING] = xin[1];
            let d0 = self.dry[rd];
            let d1 = self.dry[rd + DRY_RING];
            self.dry_pos += 1;

            self.still += ((if unshifted { 1.0 } else { 0.0 }) - self.still) * fade;
            if self.still > 1e-6 {
                y[0] = (y[0] as f64 + self.still * (d0 as f64 - y[0] as f64)) as f32;
                y[1] = (y[1] as f64 + self.still * (d1 as f64 - y[1] as f64)) as f32;
            }
            if stereo {
                self.apart += ((shifted / 0.5).min(1.0) * (1.0 - self.still) - self.apart) * fade;
                self.lag_line[(self.lag_pos & (LAG_RING as i64 - 1)) as usize] = y[1];
                let late = self.lag_line[((self.lag_pos - self.right_lag as i64) & (LAG_RING as i64 - 1)) as usize];
                self.lag_pos += 1;
                y[1] = (y[1] as f64 + self.apart * (late as f64 - y[1] as f64)) as f32;
            }
            if amount > 0.0 {
                for c in 0..channels {
                    let sh = drive_curve(y[c], amount);
                    self.dc_y[c] = sh - self.dc_x[c] + dc_a * self.dc_y[c];
                    self.dc_x[c] = sh;
                    y[c] = self.dc_y[c];
                }
            }

            const WET_TRIM: f32 = 0.733;
            left[i] = d0 + wet * (WET_TRIM * y[0] - d0);
            if stereo {
                right[i] = d1 + wet * (WET_TRIM * y[1] - d1);
            }
        }
        let v0 = &self.voices[0];
        self.meter_sung = v0.sung as f32;
        self.meter_out = if v0.sung > 0.0 { (v0.sung + v0.shift + pitch_st) as f32 } else { -1.0 };
    }

    fn control_output(&self, o: usize) -> f32 {
        let v = match o {
            0 => self.meter_sung,
            2 => self.meter_midi,
            _ => self.meter_out,
        };
        v.clamp(0.0, 127.0) / 127.0
    }

    fn latency_samples(&self) -> i32 {
        self.latency
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub fn make() -> Box<dyn Effect> {
    let mut e = Shifter::new();
    e.prepare(44100.0);
    Box::new(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params_with(defaults: bool) -> EffectParams {
        let mut p = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        if defaults {
            for (k, d) in info().params.iter().enumerate() {
                p[k] = d.default_value;
            }
        }
        p
    }

    #[test]
    fn laws() {
        assert!((pitch_semitones(0.5)).abs() < 1e-9);
        assert!((pitch_semitones(1.0) - 12.0).abs() < 1e-9);
        assert_eq!(mode_of(0.0), Mode::Transpose);
        assert_eq!(mode_of(0.5), Mode::Quantize);
        assert_eq!(mode_of(1.0), Mode::Robot);
        assert_eq!(midi_channel_index(0.0), -1);
        assert_eq!(midi_channel_index(1.0), 127);
        assert!((midi_channel_value(0) - 1.0 / 128.0).abs() < 1e-9);
        assert!(latency_for(48000.0) > 0);
        assert!((drive_curve(0.5, 0.0) - 0.5).abs() < 1e-9);
        assert!(tilt_db(0.0).abs() < 1e-9);
        assert!(tilt_db(12.0) > tilt_db(6.0));
        assert_eq!(param_text(3, 1.0), "Robot");
    }

    #[test]
    fn processes_and_is_deterministic() {
        let n = 4096;
        let params = params_with(true);
        let mut run = || {
            let mut fx = Shifter::new();
            fx.prepare(48000.0);
            fx.reset();
            let mut l: Vec<f32> = (0..n).map(|i| 0.2 * (i as f32 * 0.02).sin()).collect();
            let mut r = l.clone();
            for off in (0..n).step_by(256) {
                let m = 256.min(n - off);
                fx.process(&mut l[off..off + m], &mut r[off..off + m], m, &params, 120.0);
            }
            (l, r)
        };
        let (a, b) = run();
        let (c, d) = run();
        assert_eq!(a, c);
        assert_eq!(b, d);
        assert!(a.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn unshifted_passes_the_delayed_input() {
        let n = 3000;
        let mut p = params_with(true);
        p[Param::Mix as usize] = 0.0;
        let mut fx = Shifter::new();
        fx.prepare(48000.0);
        fx.reset();
        let x: Vec<f32> = (0..n).map(|i| 0.25 * (i as f32 * 0.05).sin()).collect();
        let mut l = x.clone();
        let mut r = x.clone();
        fx.process(&mut l, &mut r, n, &p, 120.0);
        // dry: delayed by the latency
        let lat = fx.latency as usize;
        assert_eq!(&l[lat..lat + 100], &x[..100]);
    }

    fn voice(hz: f64, secs: f64) -> Vec<f32> {
        let n = (secs * 48000.0) as usize;
        (0..n).map(|i| (2.0 * std::f64::consts::PI * hz * i as f64 / 48000.0).sin() as f32).collect()
    }

    fn run(p: &EffectParams, l: &mut [f32], r: &mut [f32]) {
        let mut fx = Shifter::new();
        fx.prepare(48000.0);
        fx.reset();
        for off in (0..l.len()).step_by(256) {
            let m = 256.min(l.len() - off);
            fx.process(&mut l[off..off + m], &mut r[off..off + m], m, p, 120.0);
        }
    }

    // the strongest frequency (1 Hz grid) over [from, from + n)
    fn peak_hz(v: &[f32], from: usize, n: usize, lo: f64, hi: f64) -> f64 {
        let mut best = 0.0;
        let mut best_hz = lo;
        let mut hz = lo;
        while hz <= hi {
            let w = 2.0 * std::f64::consts::PI * hz / 48000.0;
            let (mut re, mut im) = (0.0, 0.0);
            for i in from..from + n {
                let ph = w * i as f64;
                re += v[i] as f64 * ph.cos();
                im += v[i] as f64 * ph.sin();
            }
            if re * re + im * im > best {
                best = re * re + im * im;
                best_hz = hz;
            }
            hz += 1.0;
        }
        best_hz
    }

    /// `tests/Parity135sTests.inc` + `tests/Vqe190dpTests.inc`: the parameter list and its texts.
    #[test]
    fn param_texts_match_the_cpp() {
        assert_eq!(info().params.len(), Param::Count as usize);
        assert_eq!(info().params[Param::Law as usize].default_value, 1.0); // Measured
        assert_eq!(param_text(0, semitone_value(2.5)), "+2.5 st");
        assert_eq!(param_text(3, 0.5), "Quantize");
        assert_eq!(param_text(4, 0.46), "4.6");
        assert_eq!(param_text(7, 1.0), "Measured");
        assert_eq!(param_text(7, 0.0), "Classic");
        assert_eq!(param_text(6, 0.0), "Off");
        assert_eq!(param_text(6, midi_channel_value(3)), "Channel 4");
        assert!(latency_for(48000.0) > 0);
    }

    /// `tests/Trial187bTests.inc` (`voice_shift_level_laws_trial187b`) and the drive law of
    /// `tests/Parity135sTests.inc`.
    #[test]
    fn level_laws_match_the_trial() {
        assert!((tilt_db(5.0) - 2.6).abs() < 0.3 && (tilt_db(12.0) - 3.0).abs() < 0.3);
        assert!((tilt_db(-12.0) + 5.16).abs() < 0.05 && tilt_db(0.0) == 0.0);
        assert_eq!(drive_curve(0.25, 0.0), 0.25);
        let g = 20.0 * ((drive_curve(0.01, 2.5) / 0.01) as f64).log10();
        assert!(g > 3.0 && g < 6.0, "drive gain {g} dB");
        let hot = 20.0 * (drive_curve(2.0, 10.0).abs() as f64).log10();
        assert!(hot < 2.4 - 14.6 - 2.0, "hot ceiling {hot} dB");
    }

    /// `tests/Parity135sTests.inc` (`voice_shift_modes_round135s`): the three modes' output
    /// pitches on a 200 / 210 Hz voice.
    #[test]
    fn modes_shift_to_the_trial_pitches() {
        let (from, n) = (36000, 9600);
        let mut p = params_with(true);
        let mut l = voice(200.0, 1.0);
        let mut r = l.clone();
        p[Param::Pitch as usize] = semitone_value(2.5);
        run(&p, &mut l, &mut r);
        let hz = peak_hz(&l, from, n, 150.0, 300.0);
        assert!((hz - 200.0 * (2.5f64 / 12.0).exp2()).abs() < 3.0, "transpose {hz} Hz");

        let mut p = params_with(true);
        p[Param::Mode as usize] = 0.5;
        let mut l = voice(210.0, 1.0);
        let mut r = l.clone();
        run(&p, &mut l, &mut r);
        let hz = peak_hz(&l, from, n, 150.0, 300.0);
        assert!((hz - 207.65).abs() < 3.0, "quantize {hz} Hz");

        let mut p = params_with(true);
        p[Param::Mode as usize] = 1.0;
        let mut l = voice(200.0, 1.0);
        let mut r = l.clone();
        run(&p, &mut l, &mut r);
        let hz = peak_hz(&l, from, n, 150.0, 400.0);
        assert!((hz - 261.6).abs() < 4.0, "robot {hz} Hz");
        let mut l = voice(200.0, 1.0);
        let mut r = l.clone();
        p[Param::Pitch as usize] = semitone_value(3.0);
        run(&p, &mut l, &mut r);
        let hz = peak_hz(&l, from, n, 150.0, 400.0);
        assert!((hz - 311.1).abs() < 4.0, "robot +3 st {hz} Hz");
    }

    /// `tests/Trial187bTests.inc` (`voice_shift_channels_are_independent_trial187b`): the
    /// channels are independent, and a shifted stereo voice runs the right 1.25 ms behind.
    #[test]
    fn channels_are_independent_and_right_lags() {
        let mut p = params_with(true);
        p[Param::Pitch as usize] = semitone_value(5.0);
        let x = voice(200.0, 1.5);
        let mut l = x.clone();
        let mut r = vec![0.0f32; x.len()];
        run(&p, &mut l, &mut r);
        assert!(rms(&r) < 1e-6);
        let mut l2 = x.clone();
        let mut r2 = voice(330.0, 1.5);
        run(&p, &mut l2, &mut r2);
        let mut diff = 0.0f32;
        for i in 0..l.len() {
            diff = diff.max((l[i] - l2[i]).abs());
        }
        assert!(diff < 1e-6);

        let a = voice(200.0, 1.5);
        let mut l = a.clone();
        let mut r = a;
        run(&p, &mut l, &mut r);
        let mut best_lag = 0usize;
        let mut best = f64::MIN;
        for lag in 0..=120usize {
            let mut c = 0.0;
            for i in 36000..48000 {
                c += l[i] as f64 * r[i + lag] as f64;
            }
            if c > best {
                best = c;
                best_lag = lag;
            }
        }
        assert!((best_lag as i64 - 60).abs() <= 2, "lag {best_lag}");
    }

    fn rms(v: &[f32]) -> f64 {
        (v.iter().map(|x| *x as f64 * *x as f64).sum::<f64>() / v.len() as f64).sqrt()
    }

    // ---- tests/Parity190hoTests.inc: revision 1 keeps the onset out of the formant shift.
    // At Formant -6 the start of each note, heard as unvoiced while the detector decides, was
    // read at the formant factor (fundamental near 127 Hz); the energy under ~110 Hz in the
    // 60 ms after each onset (+ latency) must drop by more than 3 dB under revision 1.
    #[test]
    fn revision1_keeps_onset_out_of_formant_shift_round190ho() {
        let sr = 48000.0f64;
        let n = (1.6 * sr) as usize;
        let mut input = vec![0.0f32; n];
        for t0 in [0.2f64, 1.0] {
            for i in (t0 * sr) as usize..((t0 + 0.5) * sr) as usize {
                let t = i as f64 / sr - t0;
                let mut v = 0.0f64;
                for h in 1..=8usize {
                    v += (2.0 * std::f64::consts::PI * 180.0 * h as f64 * t).sin() / h as f64;
                }
                input[i] = (0.2 * v * (1.0f64).min(t / 0.005)) as f32;
            }
        }
        let low_at_onsets = |revision: f32| -> f64 {
            let mut p = params_with(true);
            p[Param::Formant as usize] = 0.25;
            p[REVISION] = revision;
            let mut fx = Shifter::new();
            fx.prepare(sr);
            fx.reset();
            let lat = fx.latency_samples() as usize;
            let (mut l, mut r) = (input.clone(), input.clone());
            for off in (0..n).step_by(256) {
                let m = 256.min(n - off);
                fx.process(&mut l[off..off + m], &mut r[off..off + m], m, &p, 120.0);
            }
            let a = 1.0 - (-2.0 * std::f64::consts::PI * 110.0 / sr).exp();
            let mut z = [0.0f64; 4];
            let mut low = vec![0.0f64; n];
            for i in 0..n {
                let mut x = l[i] as f64;
                for q in &mut z {
                    *q += a * (x - *q);
                    x = *q;
                }
                low[i] = x;
            }
            let mut e = 0.0f64;
            for t0 in [0.2f64, 1.0] {
                for i in (t0 * sr) as usize + lat..((t0 + 0.06) * sr) as usize + lat {
                    if i < n {
                        e += low[i] * low[i];
                    }
                }
            }
            10.0 * (e + 1e-20).log10()
        };
        let r0 = low_at_onsets(0.0);
        let r1 = low_at_onsets(1.0);
        assert!(r1 < r0 - 3.0, "revision 0 {} dB, revision 1 {} dB", r0, r1);
    }
}
