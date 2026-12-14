//! The generic `SamplerInstrument` of `Instruments.cpp`: zones, loop,
//! envelopes, declick, pitch/pan and voices.
//!
//! The FL-specific parts (precomputed effects, Fruity Slicer state, FL's native
//! articulators, pitch shifters for "keep pitch") stay engine boundaries; the
//! generic behaviour here plays a decoded [`SampleData`] with FL's velocity law,
//! region / loop knobs, a linear ADSR and the six declick releases.

use std::sync::Arc;

use lynx_core::song::samplerparam;
use lynx_core::song::SamplerSettings;
use lynx_dsp::biquad::Biquad;

use crate::instrument::{Instrument, NoteIdentity};
use crate::keep_pitch::KeepPitchShifter;
use crate::sample::{sampler_gain, LoadedZone, SampleData};
use crate::voice::{voice_pan, Adsr};

/// FL's declicker cut releases, ms (`SamplerPage.h`).
pub const DECLICK_RELEASE_MS: [f64; 6] = [10.0, 10.0, 20.0, 20.0, 100.0, 200.0];

/// FL's declicking mode names (`SamplerPage.h`, `DeclickModeSelect`).
pub const DECLICK_MODE_NAMES: [&str; 6] = [
    "Out only (no bleeding)",
    "Transient (no bleeding)",
    "Transient (bleeding)",
    "Generic (bleeding)",
    "Smooth (bleeding)",
    "Crossfade (bleeding)",
];

/// FL's note velocity to initial volume (FLEngine FUN_00d29aa0).
pub fn fl_init_volume(velocity: f32) -> f32 {
    let ln11 = 11.0f32.ln();
    let x = (velocity.clamp(0.0, 1.0) * 128.0).round() * 0.01;
    if x == 1.0 {
        1.0
    } else {
        ((x * ln11).exp() - 1.0) * 0.1
    }
}

const VOICES: usize = 16;

struct Voice {
    active: bool,
    key: i32,
    note_id: u32,
    age: u32,
    position: f64,
    rate: f64,
    direction: f64,
    first: f64,
    last: f64,
    loop_start: f64,
    loop_end: f64,
    looping: bool,
    loop_while_held: bool,
    ping_pong: bool,
    released: bool,
    env: Adsr,
    velocity: f32,
    zone_gain: f32,
    pan_l: f32,
    pan_r: f32,
    cut_fade: f32,
    cut_frames: i32,
    cut_k: i32,
    cut_shape: i32,
    cut_curve: f32,
    cut_c: f32,
    fol_l: f32,
    fol_r: f32,
    cutting: bool,
    data: Option<Arc<SampleData>>,
    filter: Biquad,
    /// "Keep pitch": the transposition is a pitch shift, not a faster read.
    shifter: Option<Box<KeepPitchShifter>>,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            key: 0,
            note_id: 0,
            age: 0,
            position: 0.0,
            rate: 1.0,
            direction: 1.0,
            first: 0.0,
            last: 0.0,
            loop_start: 0.0,
            loop_end: 0.0,
            looping: false,
            loop_while_held: false,
            ping_pong: false,
            released: false,
            env: Adsr::default(),
            velocity: 1.0,
            zone_gain: 1.0,
            pan_l: 1.0,
            pan_r: 1.0,
            cut_fade: 1.0,
            cut_frames: 0,
            cut_k: 0,
            cut_shape: 3,
            cut_curve: 0.0,
            cut_c: 0.0,
            fol_l: 0.0,
            fol_r: 0.0,
            cutting: false,
            data: None,
            filter: Biquad::default(),
            shifter: None,
        }
    }
}

/// `SamplerInstrument`.
pub struct SamplerInstrument {
    sample: Option<Arc<SampleData>>,
    zones: Vec<LoadedZone>,
    last_zone: Option<usize>,
    clip_mode: bool,
    rate: f64,
    settings: SamplerSettings,
    automated: [Option<f32>; samplerparam::COUNT as usize],
    configured: [f32; samplerparam::COUNT as usize],
    gain: f32,
    voices: [Voice; VOICES],
    age: u32,
    identity: NoteIdentity,
    next_pan: f32,
    next_cents: f32,
    next_gain: f32,
    newest: Option<usize>,
    fast_declick: bool,
}

impl SamplerInstrument {
    pub fn new(sample: Option<Arc<SampleData>>, clip_mode: bool) -> Self {
        Self {
            sample,
            zones: Vec::new(),
            last_zone: None,
            clip_mode,
            rate: 44100.0,
            settings: SamplerSettings::default(),
            automated: [None; samplerparam::COUNT as usize],
            configured: [f32::NAN; samplerparam::COUNT as usize],
            gain: 1.0,
            voices: std::array::from_fn(|_| Voice::default()),
            age: 0,
            identity: NoteIdentity::default(),
            next_pan: 0.0,
            next_cents: 0.0,
            next_gain: 1.0,
            newest: None,
            fast_declick: false,
        }
    }

    /// Enables or disables the 2 ms fast declick on cut-group cuts.
    pub fn set_fast_declick(&mut self, on: bool) {
        self.fast_declick = on;
    }

    /// Multi-sample: called before the instrument goes to the audio thread.
    pub fn set_zones(&mut self, zones: Vec<LoadedZone>) {
        self.zones = zones.into_iter().filter(|z| z.sample.as_ref().is_some_and(|s| s.frames() >= 2)).collect();
        if self.sample.is_none() {
            self.sample = self.zones.first().and_then(|z| z.sample.clone());
        }
    }

    pub fn zones(&self) -> &[LoadedZone] {
        &self.zones
    }

    /// The zone for the key/velocity; matching zones take turns, else the nearest root.
    pub fn zone_for(&mut self, key: i32, velocity: f32) -> Option<&LoadedZone> {
        if self.zones.is_empty() {
            return None;
        }
        let vel = (velocity.clamp(0.0, 1.0) * 128.0).round().min(127.0) as i32;
        let mut nearest: Option<usize> = None;
        let mut matches = [0usize; 16];
        let mut match_count = 0;
        let mut last_at: Option<usize> = None;
        for (i, z) in self.zones.iter().enumerate() {
            if key >= z.zone.low_key
                && key <= z.zone.high_key
                && vel >= z.zone.low_velocity
                && vel <= z.zone.high_velocity
                && match_count < 16
            {
                if Some(i) == self.last_zone {
                    last_at = Some(match_count);
                }
                matches[match_count] = i;
                match_count += 1;
            }
            if nearest.is_none()
                || (z.zone.root_key - key).abs() < (self.zones[nearest.unwrap()].zone.root_key - key).abs()
            {
                nearest = Some(i);
            }
        }
        if match_count == 0 {
            return nearest.map(|i| &self.zones[i]);
        }
        let pick = if match_count == 1 || last_at.is_none() || last_at.unwrap() + 1 >= match_count {
            0
        } else {
            last_at.unwrap() + 1
        };
        self.last_zone = Some(matches[pick]);
        Some(&self.zones[matches[pick]])
    }

    pub fn configure_channel(&mut self, channel: &lynx_core::song::ChannelDef, bpm: f64) {
        let s = &channel.sampler;
        for k in 0..samplerparam::COUNT {
            let natural = samplerparam::get(s, k);
            if self.configured[k as usize] != natural {
                self.configured[k as usize] = natural;
                self.automated[k as usize] = None;
            }
            if self.automated[k as usize].is_none() {
                samplerparam::set(&mut self.settings, k, natural);
            }
        }
        self.settings.reverse = s.reverse;
        self.settings.cut = s.cut;
        self.settings.use_loop_points = s.use_loop_points;
        self.settings.fl_velocity_law = s.fl_velocity_law;
        self.settings.keep_pitch = s.keep_pitch;
        self.settings.declick_mode = s.declick_mode.clamp(0, 5);
        self.settings.precompute = s.precompute.clone();
        self.settings.region_start = s.region_start;
        self.settings.region_end = s.region_end;
        self.settings.start_offset = s.start_offset;
        self.settings.porta = s.porta;
        self.settings.porta_beats = s.porta_beats.max(0.0);
        self.settings.pitch = s.pitch.clamp(-24.0, 24.0);
        self.settings.loop_start = s.loop_start;
        self.settings.loop_end = s.loop_end;
        let _ = bpm;
        self.gain = sampler_gain(s.gain_db);
    }

    fn start_cut(&mut self, vi: usize, by_cut: bool) {
        let v = &mut self.voices[vi];
        if v.cutting {
            return;
        }
        let mode = self.settings.declick_mode.clamp(0, 5);
        let fast = by_cut && self.fast_declick;
        let ms = if fast {
            2.0
        } else {
            DECLICK_RELEASE_MS[mode as usize]
        };
        v.cutting = true;
        v.cut_fade = 1.0;
        v.cut_frames = ((ms * 0.001 * self.rate).round() as i32).max(1);
        v.cut_k = 0;
        v.cut_shape = if mode == 1 && !fast { 1 } else { 3 };
        v.cut_curve = if mode == 5 && !fast { 5.0 } else { 0.0 };
        v.fol_l = 0.0;
        v.fol_r = 0.0;
        v.cut_c = (2.0 / self.rate * (22050.0f64.ln() / v.cut_frames as f64).exp()).min(1.0) as f32;
    }

    fn cut_follow(v: &mut Voice, l: &mut f32, r: &mut f32) {
        if !v.cutting || v.cut_shape != 1 || v.cut_frames <= 0 {
            return;
        }
        v.fol_l += v.cut_c * (*l - v.fol_l);
        v.fol_r += v.cut_c * (*r - v.fol_r);
        *l -= v.fol_l;
        *r -= v.fol_r;
    }

    fn step_fade(v: &mut Voice, rate: f64) {
        let n = v.cut_frames;
        if n <= 0 {
            v.active = false;
            return;
        }
        v.cut_k += 1;
        if v.cut_k > n {
            v.cut_fade = 0.0;
            v.active = false;
        } else if v.cut_shape == 1 {
            let k = v.cut_k + 1;
            v.cut_c = (2.0 / rate * (k as f64 * 22050.0f64.ln() / n as f64).exp()).min(1.0) as f32;
            let m = n.min((rate * 0.001).round() as i32);
            let from = n - m;
            v.cut_fade = if k > n {
                0.0
            } else if k > from {
                (0.5 * (1.0 + ((k - from) as f64 * std::f64::consts::PI / (m + 1) as f64).cos())) as f32
            } else {
                1.0
            };
        } else {
            let mut g = 0.5 * (1.0 + (v.cut_k as f64 * std::f64::consts::PI / (n + 1) as f64).cos());
            if v.cut_curve > 0.0 {
                let c = v.cut_curve as f64;
                g = 1.0 - (((1.0 - g) * (c + 1.0).ln()).exp() - 1.0) / c;
            }
            v.cut_fade = g.max(0.0) as f32;
        }
    }

    fn read_frame(_v: &Voice, data: &SampleData, pos: f64) -> (f32, f32) {
        let frames = data.frames();
        if frames == 0 {
            return (0.0, 0.0);
        }
        let p = pos.max(0.0);
        let i0 = (p.floor() as usize).min(frames - 1);
        let i1 = (i0 + 1).min(frames - 1);
        let frac = (p - i0 as f64) as f32;
        let left = data.left_data();
        let right = data.right_data();
        let l = left[i0] + (left[i1] - left[i0]) * frac;
        let r = right[i0] + (right[i1] - right[i0]) * frac;
        (l, r)
    }

    fn advance(v: &mut Voice, frames: usize) -> bool {
        let step = v.rate * v.direction;
        v.position += step;
        let looping = v.looping && !(v.loop_while_held && v.released);
        if looping && v.loop_end > v.loop_start + 1.0 {
            if v.ping_pong {
                if v.direction > 0.0 && v.position >= v.loop_end {
                    v.position = v.loop_end - (v.position - v.loop_end);
                    v.direction = -1.0;
                } else if v.direction < 0.0 && v.position <= v.loop_start {
                    v.position = v.loop_start + (v.loop_start - v.position);
                    v.direction = 1.0;
                }
            } else if v.direction > 0.0 && v.position >= v.loop_end {
                v.position -= v.loop_end - v.loop_start;
            } else if v.direction < 0.0 && v.position <= v.loop_start {
                v.position += v.loop_end - v.loop_start;
            }
        }
        if v.direction > 0.0 {
            v.position < v.last + 1.0 && (v.position as usize) < frames
        } else {
            v.position >= v.first - 1.0 && v.position >= 0.0
        }
    }
}

impl Instrument for SamplerInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        self.all_notes_off();
    }

    fn configure(&mut self, channel: &lynx_core::song::ChannelDef, bpm: f64) {
        self.configure_channel(channel, bpm);
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        if !(0..samplerparam::COUNT).contains(&index) || !value.is_finite() {
            return;
        }
        self.automated[index as usize] = Some(value);
        samplerparam::set(&mut self.settings, index, value);
    }

    fn set_next_note_expression(&mut self, pan: f32, cents: f32, _porta: bool) {
        self.next_pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
        self.next_cents = if cents.is_finite() { cents.clamp(-4800.0, 4800.0) } else { 0.0 };
    }

    fn set_next_note_gain(&mut self, gain: f32) -> bool {
        self.next_gain = gain;
        true
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        self.note_on_at(key, velocity, 0.0);
    }

    fn note_on_at(&mut self, key: i32, velocity: f32, start_seconds: f64) {
        let note_gain = std::mem::replace(&mut self.next_gain, 1.0);
        let zone = if self.clip_mode { None } else { self.zone_for(key, velocity).cloned() };
        let data = match &zone {
            Some(z) => z.sample.clone(),
            None => self.sample.clone(),
        };
        let Some(data) = data else { return };
        if data.frames() < 2 {
            return;
        }
        if self.settings.cut {
            for vi in 0..VOICES {
                if self.voices[vi].active {
                    self.start_cut(vi, true);
                }
            }
        }
        let total = (data.frames() - 1) as f64;
        let mut knob_start = self.settings.region_start.min(self.settings.region_end) as f64;
        let mut knob_end = self.settings.region_end as f64;
        if data.cropped {
            let span = (data.crop_to - data.crop_from).max(1.0e-9);
            knob_start = ((knob_start - data.crop_from) / span).clamp(0.0, 1.0);
            knob_end = ((knob_end - data.crop_from) / span).clamp(0.0, 1.0);
            if knob_end >= 1.0 - 1.0e-6 {
                knob_end = 1.0;
            }
        }
        let mut first = (total * knob_start).floor();
        let last = (total * knob_end).floor().max(first + 1.0);
        let offset = self.settings.start_offset.clamp(0.0, 1.0) as f64;
        if offset > 0.0 {
            first += offset * (last - first + 1.0);
        }
        let mut start_frame = first + (start_seconds * self.rate).max(0.0);
        if start_frame >= last + 1.0 {
            return;
        }
        if start_frame < 0.0 {
            start_frame = 0.0;
        }
        // a free voice, else the oldest
        let mut target = None;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                target = Some(i);
                break;
            }
        }
        let ti = target.unwrap_or_else(|| {
            let mut oldest = 0;
            for i in 1..VOICES {
                if self.voices[i].age > self.voices[oldest].age {
                    oldest = i;
                }
            }
            oldest
        });
        self.age = self.age.wrapping_add(1);
        let root = zone.as_ref().map_or(60, |z| z.zone.root_key);
        let tune = zone.as_ref().map_or(0.0, |z| z.zone.tune);
        let semitones = (key - root) as f32 + tune + self.settings.pitch + self.next_cents / 100.0;
        // With "keep pitch" the source plays at its own speed and a per-voice pitch shifter transposes it, so the
        // note keeps its length (`Instruments.cpp`: keyShift + the voice's shifter, round 162 / 163).
        let base_rate = data.sample_rate / self.rate;
        let mut shifter = None;
        let rate = if self.settings.keep_pitch && semitones.abs() > 1.0e-6 {
            let mut s = KeepPitchShifter::new();
            s.prepare(self.rate);
            s.set_ratio(2.0f64.powf(semitones as f64 / 12.0));
            shifter = Some(Box::new(s));
            base_rate
        } else {
            base_rate * 2.0f64.powf(semitones as f64 / 12.0)
        };
        let backwards = self.settings.reverse;
        let (pan_l, pan_r) = voice_pan(self.next_pan);
        let mut v = Voice {
            active: true,
            key,
            note_id: self.starting_note_id(),
            age: self.age,
            position: if backwards { last.min(start_frame) } else { start_frame },
            rate,
            direction: if backwards { -1.0 } else { 1.0 },
            first,
            last,
            released: false,
            velocity: if self.settings.fl_velocity_law { fl_init_volume(velocity) } else { velocity },
            zone_gain: zone.as_ref().map_or(1.0, |z| z.zone.gain) * note_gain,
            pan_l,
            pan_r,
            data: Some(data.clone()),
            shifter,
            ..Voice::default()
        };
        v.env.start(self.settings.attack, self.settings.decay, self.settings.sustain, self.rate);
        // the loop: the knobs (when "use loop points") or the file's own
        let file_loop = if self.settings.use_loop_points {
            if data.loop_start >= 0 && data.loop_end > data.loop_start {
                (data.loop_start as f64, data.loop_end as f64)
            } else {
                (self.settings.loop_start as f64, self.settings.loop_end as f64)
            }
        } else {
            (-1.0, -1.0)
        };
        if file_loop.0 >= first && file_loop.1 > file_loop.0 + 1.0 && file_loop.1 <= last + 1.0 {
            v.loop_start = file_loop.0;
            v.loop_end = file_loop.1;
            v.looping = true;
            v.ping_pong = self.settings.precompute.ping_pong;
        }
        if let Some(z) = &zone {
            if z.zone.loop_mode != 0 && z.zone.loop_end > z.zone.loop_start + 16 {
                v.loop_start = z.zone.loop_start as f64;
                v.loop_end = z.zone.loop_end as f64;
                v.looping = true;
                v.loop_while_held = z.zone.loop_mode == 2;
            }
        }
        v.filter.filter(
            self.rate,
            self.settings.filter_type.clamp(0, 3),
            self.settings.cutoff.clamp(20.0, (self.rate * 0.45) as f32) as f64,
            (0.707 + self.settings.resonance.clamp(0.0, 1.0) as f64 * 9.0).max(0.1),
        );
        self.newest = Some(ti);
        self.voices[ti] = v;
        self.next_pan = 0.0;
        self.next_cents = 0.0;
    }

    fn note_off(&mut self, key: i32) {
        let off = self.ending_note_id();
        let rate = self.rate;
        let release = self.settings.release;
        for v in &mut self.voices {
            if v.active && !v.released && v.key == key && (off == 0 || v.note_id == off) {
                v.released = true;
                if release > 0.0 {
                    v.env.release(release, rate);
                }
            }
        }
    }

    fn all_notes_off(&mut self) {
        let rate = self.rate;
        let release = self.settings.release;
        for v in &mut self.voices {
            if v.active && !v.released {
                v.released = true;
                if release > 0.0 {
                    v.env.release(release, rate);
                }
            }
        }
    }

    fn cut(&mut self) {
        for vi in 0..VOICES {
            if self.voices[vi].active {
                self.start_cut(vi, false);
            }
        }
    }

    fn panic(&mut self) {
        for v in &mut self.voices {
            v.active = false;
        }
    }

    // FL's Sampler and audio clip channels are not plugins: "Reset plugins on transport" leaves their voices alone.
    fn transport_reset(&mut self) {}

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        let gain = self.gain;
        let rate = self.rate;
        for vi in 0..VOICES {
            if !self.voices[vi].active {
                continue;
            }
            for i in 0..n {
                let v = &mut self.voices[vi];
                let Some(data) = &v.data else {
                    v.active = false;
                    break;
                };
                let frames = data.frames();
                if frames == 0 {
                    v.active = false;
                    break;
                }
                let (mut l, mut r) = Self::read_frame(v, data, v.position);
                if let Some(sh) = v.shifter.as_mut() {
                    let (mut ol, mut or) = ([0.0f32; 1], [0.0f32; 1]);
                    sh.process(&[l], &[r], &mut ol, &mut or, 1);
                    l = ol[0];
                    r = or[0];
                }
                Self::cut_follow(v, &mut l, &mut r);
                l = v.filter.process(l, 0);
                r = v.filter.process(r, 1);
                let env = v.env.next();
                let mut s = env * v.velocity * v.zone_gain * gain;
                if v.cutting {
                    s *= v.cut_fade;
                    Self::step_fade(v, rate);
                }
                left[i] += l * s * gain_left * v.pan_l;
                right[i] += r * s * gain_right * v.pan_r;
                if !v.active || !Self::advance(v, frames) || !v.env.active() {
                    v.active = false;
                    break;
                }
            }
        }
    }

    fn idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active)
    }

    fn play_position(&self) -> f32 {
        let Some(i) = self.newest else { return -1.0 };
        let v = &self.voices[i];
        if !v.active || v.last <= v.first {
            return -1.0;
        }
        (((v.position - v.first) / (v.last - v.first)) as f32).clamp(0.0, 1.0)
    }

    fn note_identity(&self) -> &NoteIdentity {
        &self.identity
    }

    fn note_identity_mut(&mut self) -> &mut NoteIdentity {
        &mut self.identity
    }
}
