//! The generic `SamplerInstrument` of `Instruments.cpp`: zones, loop,
//! envelopes, declick, pitch/pan and voices.
//!
//! The FL-specific parts (precomputed effects, Fruity Slicer state, FL's native
//! articulators, pitch shifters for "keep pitch") stay engine boundaries; the
//! generic behaviour here plays a decoded [`SampleData`] with FL's velocity law,
//! region / loop knobs, a linear ADSR and the six declick releases. The generic
//! voice's channel filter (TPT SVF, bypassed when open), its cutoff/pitch
//! modulation envelopes and channel LFOs on the 16-sample control tick, a
//! note's own Mod X/Y filter offsets (`notemod`, issue #63), channel porta
//! (gliding speed, or transposition for a keep-pitch voice), `slideTo` and the
//! stretch-to-beats read rate (`baseRate`) are ported here; FL's native/FL-volume
//! voices (`flVoice`/`flEnvelope`), the clip lanes and the host's stepped slides
//! are not.

use std::sync::Arc;

use lynx_core::song::samplerparam;
use lynx_core::song::links::ClipEnvelope;
use lynx_core::song::SamplerSettings;

use crate::instrument::{Instrument, NoteIdentity};
use crate::keep_pitch::KeepPitchShifter;
use crate::modulation::{LfoCoefficients, LfoState, ModCoefficients, ModState, SvfCoefficients};
use crate::sample::{sampler_gain, LoadedZone, SampleData};
use crate::synth::{adjusted_cutoff, adjusted_resonance};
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

/// `baseRate()`: sample frames read per output sample before note tuning.
/// With stretch the whole sample lasts `stretch_beats` at the current tempo
/// (resampling, like FL's Resample mode: the pitch follows).
fn base_rate(data: &SampleData, stretch_beats: f32, bpm: f64, sample_rate: f64) -> f64 {
    if stretch_beats > 0.0 {
        data.frames() as f64 / (stretch_beats as f64 * 60.0 / bpm.max(1.0) * sample_rate)
    } else {
        data.sample_rate / sample_rate
    }
}

// `notemod` (issue #63): a note's Mod X/Y offsets go to FL's X/Y through the
// laws of FL's 12 dB filters, move the channel filter's cutoff/resonance, and
// come back — at any sample rate (the 44100 figures are FL's table rate).
mod notemod {
    const TWO_PI: f64 = 6.283185307179586;
    fn x_of_hz(hz: f64) -> f64 {
        if hz >= 19500.0 {
            1.0
        } else {
            ((hz * TWO_PI / 44100.0 - 0.02) / 0.0596 + 1.0).max(1.0e-6).ln() / 51.0f64.ln()
        }
    }
    fn hz_of_x(x: f64) -> f64 {
        if x >= 1.0 {
            20000.0
        } else {
            ((51.0f64.powf(x) - 1.0) * 0.0596 + 0.02) * 44100.0 / TWO_PI
        }
        .clamp(20.0, 20000.0)
    }
    fn y_of_resonance(res: f64) -> f64 {
        let q = 1.0 / (2.0 - 1.9 * res.clamp(0.0, 1.0)).max(0.1);
        if q <= 0.1 { 0.0 } else { ((q - 0.1) / 0.4 + 1.0).ln() / (0.625 * 51.0f64.ln()) }
    }
    fn resonance_of_y(y: f64) -> f64 {
        let q = if y <= 0.0 { 0.1 } else { (51.0f64.powf(0.625 * y.min(1.0)) - 1.0) * 0.4 + 0.1 };
        ((2.0 - 1.0 / q) / 1.9).clamp(0.0, 1.0)
    }
    pub fn cutoff(hz: f32, offset: f32) -> f32 {
        if offset == 0.0 { hz } else { hz_of_x(x_of_hz(hz as f64) + offset as f64) as f32 }
    }
    pub fn resonance(res: f32, offset: f32) -> f32 {
        if offset == 0.0 { res } else { resonance_of_y(y_of_resonance(res as f64) + offset as f64) as f32 }
    }
}

// `channelpoly` porta ticks (FL's Slide time: `portaBeats` = the knob's
// n/192 beat; ticks = n·(96/4)/48 at FL's 96 PPQ, integer division) and the
// glide length in beats (ticks + 1 ticks).
fn porta_ticks(beats: f32) -> i32 {
    let n = (beats.clamp(0.0, 8.0) * 192.0).round() as i32;
    n * (96 / 4) / 48
}

fn glide_beats(beats: f32) -> f64 {
    (porta_ticks(beats) + 1) as f64 / 96.0
}

/// An audio clip voice's fade gain at its position (FL's S curve with its
/// tension, straight fades, or the equal-power comp-crossfade curve).
fn clip_fade_gain(elapsed: f32, remaining: f32, fade_in: f32, fade_out: f32, shape: u8, in_tension: f32, out_tension: f32) -> f32 {
    use lynx_core::song::clipops::{crossfade_curve, equal_power_curve, fade_tension_curve};
    let mut gain = 1.0f32;
    if fade_in > 0.0 && elapsed < fade_in && shape & 8 != 0 {
        gain *= equal_power_curve(elapsed / fade_in);
    } else if fade_in > 0.0 && elapsed < fade_in {
        let y = if shape & 1 != 0 { crossfade_curve((elapsed + 1.0) / (fade_in + 1.0)) } else { elapsed / fade_in };
        gain *= if in_tension != 0.0 { fade_tension_curve(y, in_tension) } else { y };
    }
    if fade_out > 0.0 && remaining < fade_out && shape & 16 != 0 {
        gain *= equal_power_curve(remaining.max(0.0) / fade_out);
    } else if fade_out > 0.0 && remaining < fade_out {
        let y = if shape & 2 != 0 { crossfade_curve(remaining.max(0.0) / (fade_out + 1.0)) } else { remaining.max(0.0) / fade_out };
        gain *= if out_tension != 0.0 { fade_tension_curve(y, out_tension) } else { y };
    }
    gain
}

/// FL plays a Playlist audio clip at unity gain at the channel's default
/// volume: `1 / channelGain(10000/12800)` (`channelGain` = (11^v − 1)/10).
fn audio_clip_unity() -> f32 {
    let v = (10000.0f32 / 12800.0).clamp(0.0, 1.0);
    1.0 / ((11.0f32.powf(v) - 1.0) / 10.0)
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
    /// Channel filter state (shared coefficients, per-voice state), plus this
    /// voice's own filter when its cutoff is modulated or its note carries a
    /// Mod X/Y offset.
    filter: SvfCoefficients,
    low_l: f32,
    band_l: f32,
    low_r: f32,
    band_r: f32,
    /// The note's Mod X/Y offsets ((b−128)/128), 0 = the channel filter as-is.
    note_cut: f32,
    note_res: f32,
    mod_state: [ModState; 2], // filter, pitch envelopes
    lfo: [LfoState; 4],
    lfo_gain: f32,
    lfo_gain_step: f32,
    base_pan: f32,
    pitch_mul: f64,
    control_countdown: i32,
    /// "Keep pitch": the transposition is a pitch shift, not a faster read.
    shifter: Option<Box<KeepPitchShifter>>,
    /// The shifter's ratio without the pitch envelope/LFO multiplier.
    shift_factor: f64,
    /// Porta/slide glide: per-sample multiplier of `rate` (a resampled voice)
    /// or of `shift_factor` (a shifted voice), for `glide_left` more samples.
    glide_ratio: f64,
    glide_left: i32,
    /// Audio-clip fades (samples in/out, shapes and tensions from the rack).
    clip_elapsed: f32,
    clip_remaining: f32,
    fade_in: f32,
    fade_out: f32,
    fade_shape: u8,
    fade_in_tension: f32,
    fade_out_tension: f32,
    /// Clip-edge declick attack state, and a hard (no-release) clip end.
    atk_frames: i32,
    atk_k: i32,
    atk_shape: i32,
    atk_curve: f32,
    atk_x0_l: f32,
    atk_x0_r: f32,
    clip_end_hard: bool,
    /// Audio-clip envelope: index (-1: none), clip tick and the 16-sample ramp.
    env_index: i32,
    env_tick: f64,
    env_gain: f32,
    env_gain_step: f32,
    env_l: f32,
    env_r: f32,
    env_l_step: f32,
    env_r_step: f32,
    env_left: i32,
    env_started: bool,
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
            filter: SvfCoefficients::default(),
            low_l: 0.0,
            band_l: 0.0,
            low_r: 0.0,
            band_r: 0.0,
            note_cut: 0.0,
            note_res: 0.0,
            mod_state: [ModState::default(); 2],
            lfo: [LfoState::default(); 4],
            lfo_gain: 1.0,
            lfo_gain_step: 0.0,
            base_pan: 0.0,
            pitch_mul: 1.0,
            control_countdown: 0,
            shifter: None,
            shift_factor: 1.0,
            glide_ratio: 1.0,
            glide_left: 0,
            clip_elapsed: 0.0,
            clip_remaining: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            fade_shape: 0,
            fade_in_tension: 0.0,
            fade_out_tension: 0.0,
            atk_frames: 0,
            atk_k: 0,
            atk_shape: 0,
            atk_curve: 0.0,
            atk_x0_l: 0.0,
            atk_x0_r: 0.0,
            clip_end_hard: false,
            env_index: -1,
            env_tick: 0.0,
            env_gain: 1.0,
            env_gain_step: 0.0,
            env_l: 1.0,
            env_r: 1.0,
            env_l_step: 0.0,
            env_r_step: 0.0,
            env_left: 0,
            env_started: false,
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
    bpm: f64,
    song_ticks: f64,
    mod_env: [ModCoefficients; 2],
    lfos: [LfoCoefficients; 4],
    any_lfo: bool,
    next_mod_x: f32,
    next_mod_y: f32,
    next_porta: bool,
    last_rate: f64,   // read speed of the last note (where porta starts from)
    last_factor: f64, // the last shifted note's transposition (its porta start)
    next_clip: [f32; 4], // elapsed, remaining, fade-in, fade-out for the next note
    next_clip_shape: u16,
    next_clip_tension: [f32; 2],
    next_clip_pitch: f32,
    next_clip_stretch: f32,
    next_clip_envelope: i32,
    next_clip_env_tick: f64,
    clip_envelopes: Vec<ClipEnvelope>,
    clip_env_tps: f64,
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
            bpm: 120.0,
            song_ticks: 0.0,
            mod_env: [ModCoefficients::default(); 2],
            lfos: [LfoCoefficients::default(); 4],
            any_lfo: false,
            next_mod_x: 0.5,
            next_mod_y: 0.5,
            next_porta: false,
            last_rate: 0.0,
            last_factor: 1.0,
            next_clip: [0.0; 4],
            next_clip_shape: 0,
            next_clip_tension: [0.0; 2],
            next_clip_pitch: 0.0,
            next_clip_stretch: 1.0,
            next_clip_envelope: -1,
            next_clip_env_tick: 0.0,
            clip_envelopes: Vec::new(),
            clip_env_tps: 0.0,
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

    /// `updateModulation`: the cutoff/pitch envelopes and channel LFO
    /// coefficients from the current settings (FL's native-voice rate setup
    /// is not ported).
    fn update_modulation(&mut self) {
        for e in 0..2 {
            let env = if e == 0 { &self.settings.filter_env } else { &self.settings.pitch_env };
            self.mod_env[e] = ModCoefficients::make(env, self.rate);
        }
        self.any_lfo = false;
        for i in 0..4 {
            self.lfos[i] = LfoCoefficients::make(&self.settings.lfo[i], self.rate, self.bpm);
            self.any_lfo = self.any_lfo || self.lfos[i].active;
        }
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
        // C stores 0 when "keep pitch" is on: the shifter transposes instead.
        self.settings.stretch_beats = if s.keep_pitch { 0.0 } else { s.stretch_beats.max(0.0) };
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
        self.settings.filter_type = s.filter_type.clamp(0, 3);
        self.settings.clip_note_legacy = s.clip_note_legacy;
        self.settings.filter_env = s.filter_env.clone();
        self.settings.pitch_env = s.pitch_env.clone();
        self.settings.lfo = s.lfo.clone();
        // the Misc tab's Levels adjustment Mod X/Y offsets, as in configure
        if channel.misc.levels.mod_x != 0.0 || channel.misc.levels.mod_y != 0.0 {
            self.settings.cutoff = adjusted_cutoff(s.cutoff, channel.misc.levels.mod_x);
            self.settings.resonance = adjusted_resonance(s.resonance, channel.misc.levels.mod_y);
        }
        self.bpm = bpm.max(1.0);
        self.update_modulation();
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

    /// An audio clip's edges: the end is a sharp cut for modes 0/1, a fade-out
    /// bit, or a fade out; the start takes the declicker attack unless a
    /// seamless join (shape bit 5) or a covering fade in / manual start
    /// (bits 7) — then only a voice starting more than 12 frames past it.
    fn start_clip_edges(v: &mut Voice, shape: u16, fades: [f32; 4], declick_mode: i32, rate: f64) {
        v.atk_frames = 0;
        v.atk_k = 0;
        v.atk_shape = 0;
        v.atk_curve = 0.0;
        v.clip_end_hard = false;
        let mode = declick_mode.clamp(0, 5);
        v.clip_end_hard = shape & (64 | 256) != 0 || fades[3] > 0.0 || mode < 2;
        if shape & 32 != 0 {
            return;
        }
        let covered = fades[2] > 0.0 || shape & 128 != 0;
        if covered && fades[0] <= fades[2] + 12.0 {
            return;
        }
        const ATTACK_MS: [f64; 6] = [0.0, 4.0, 4.0, 20.0, 100.0, 200.0];
        if mode == 0 {
            return;
        }
        v.atk_frames = (ATTACK_MS[mode as usize] * 0.001 * rate).round().max(1.0) as i32;
        v.atk_shape = if mode <= 2 { 2 } else { 3 };
        v.atk_curve = if mode == 5 { 5.0 } else { 0.0 };
    }

    /// Shape 2: out = x − x0·T[k], T[k] = (1+cos((k+1)π/(n+1)))/2 (x0 = the
    /// first frame); shape 3: out = x·g[k], g[k] = (1+cos((n−k)π/(n+1)))/2,
    /// bent by the curve as the releases are.
    fn clip_attack(v: &mut Voice, l: &mut f32, r: &mut f32) {
        if v.atk_k >= v.atk_frames {
            return;
        }
        let n = v.atk_frames;
        let k = v.atk_k;
        v.atk_k += 1;
        if v.atk_shape == 2 {
            if k == 0 {
                v.atk_x0_l = *l;
                v.atk_x0_r = *r;
            }
            let t = (0.5 * (1.0 + ((k as f64 + 1.0) * std::f64::consts::PI / (n as f64 + 1.0)).cos())) as f32;
            *l -= v.atk_x0_l * t;
            *r -= v.atk_x0_r * t;
            return;
        }
        let mut g = 0.5 * (1.0 + ((n - k) as f64 * std::f64::consts::PI / (n as f64 + 1.0)).cos());
        if v.atk_curve > 0.0 {
            let c = v.atk_curve as f64;
            g = 1.0 - (((1.0 - g) * (c + 1.0).ln()).exp() - 1.0) / c;
        }
        *l *= g as f32;
        *r *= g as f32;
    }

    /// One sample of a voice's clip envelope: every 16 samples the gain and the
    /// pan gains are read at the step's end and ramped there (C++
    /// `clipEnvelopeSample`).
    fn clip_envelope_sample(
        v: &mut Voice,
        envelopes: &[ClipEnvelope],
        tps: f64,
        l: &mut f32,
        r: &mut f32,
        gain: &mut f32,
    ) {
        const STEP: i32 = 16;
        if v.env_left <= 0 {
            let e = if v.env_index >= 0 { envelopes.get(v.env_index as usize) } else { None };
            let read = |tick: f64, g: &mut f32, ll: &mut f32, rr: &mut f32| {
                *g = e.map_or(1.0, |e| lynx_core::song::clipenv::gain_at(e, tick));
                *ll = 1.0;
                *rr = 1.0;
                if let Some(e) = e {
                    if !e.pan.is_empty() {
                        let (pl, pr) = voice_pan(lynx_core::song::clipenv::pan_at(e, tick));
                        *ll = pl;
                        *rr = pr;
                    }
                }
            };
            if !v.env_started {
                read(v.env_tick, &mut v.env_gain, &mut v.env_l, &mut v.env_r);
                v.env_started = true;
            }
            let (mut g, mut ll, mut rr) = (1.0, 1.0, 1.0);
            read(v.env_tick + STEP as f64 * tps, &mut g, &mut ll, &mut rr);
            v.env_gain_step = (g - v.env_gain) / STEP as f32;
            v.env_l_step = (ll - v.env_l) / STEP as f32;
            v.env_r_step = (rr - v.env_r) / STEP as f32;
            v.env_left = STEP;
        }
        *gain *= v.env_gain.max(0.0);
        *l *= v.env_l;
        *r *= v.env_r;
        v.env_gain += v.env_gain_step;
        v.env_l += v.env_l_step;
        v.env_r += v.env_r_step;
        v.env_tick += tps;
        v.env_left -= 1;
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
        // shape 0: no declick cut was running when the voice was stolen, so C++
        // subtracts its linear fade step (allNotesOff)
        if v.cut_shape == 0 {
            v.cut_k += 1;
            v.cut_fade -= v.cut_c;
            if v.cut_fade <= 0.0 {
                v.cut_fade = 0.0;
                v.active = false;
            }
            return;
        }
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

    fn advance(v: &mut Voice, frames: usize, pitch_mul: f64) -> bool {
        let step = v.rate * v.direction * pitch_mul;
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
        self.update_modulation();
        self.all_notes_off();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_ticks = ticks;
    }

    // issue #63: the note's Mod X/Y (0..1, 0.5 = centre)
    fn set_next_note_modulation(&mut self, mod_x: f32, mod_y: f32) {
        self.next_mod_x = if mod_x.is_finite() { mod_x.clamp(0.0, 1.0) } else { 0.5 };
        self.next_mod_y = if mod_y.is_finite() { mod_y.clamp(0.0, 1.0) } else { 0.5 };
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

    fn set_next_note_expression(&mut self, pan: f32, cents: f32, porta: bool) {
        self.next_pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
        self.next_cents = if cents.is_finite() { cents.clamp(-4800.0, 4800.0) } else { 0.0 };
        self.next_porta = porta;
    }

    fn follows_slides(&self) -> bool {
        true
    }

    // A slide note (no new voice): sounding voices glide to the new pitch over
    // `samples` samples, shifted voices glide their transposition instead of
    // their speed. The host's stepped-slide ticks and a slicer voice's own
    // slide key are not ported (no such lane here; every voice slides from
    // key 60, as `slideFromKey` defaults).
    fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        if self.clip_mode {
            return;
        }
        let semitones = (key - 60) as f64 + self.settings.pitch as f64 + cents as f64 / 100.0;
        let steps = (samples as i32).max(1);
        let target_factor = (semitones / 12.0).exp2();
        let out_rate = self.rate;
        let stretch = self.settings.stretch_beats;
        let bpm = self.bpm;
        for v in &mut self.voices {
            if !v.active || v.cutting || v.rate == 0.0 || v.data.is_none() {
                continue;
            }
            if v.shifter.is_some() {
                v.glide_ratio = (target_factor / v.shift_factor).powf(1.0 / steps as f64);
                v.glide_left = steps;
            } else {
                let base = base_rate(v.data.as_ref().unwrap(), stretch, bpm, out_rate);
                let target = base * target_factor;
                v.glide_ratio = (target / v.rate).powf(1.0 / steps as f64);
                v.glide_left = steps;
            }
        }
    }

    fn set_next_note_gain(&mut self, gain: f32) -> bool {
        self.next_gain = gain;
        true
    }

    fn set_next_clip_fades(&mut self, elapsed: f32, remaining: f32, fade_in: f32, fade_out: f32, shape: u16, in_tension: f32, out_tension: f32) {
        self.next_clip = [elapsed, remaining, fade_in, fade_out];
        self.next_clip_shape = shape;
        self.next_clip_tension = [in_tension, out_tension];
    }

    fn set_next_clip_pitch(&mut self, semitones: f32) {
        self.next_clip_pitch = if semitones.is_finite() { semitones } else { 0.0 };
    }

    fn set_next_clip_stretch(&mut self, stretch: f32) {
        self.next_clip_stretch = if stretch.is_finite() && stretch > 0.0 { stretch } else { 1.0 };
    }

    fn set_next_clip_envelope(&mut self, index: i32, tick: f64) {
        self.next_clip_envelope = index;
        self.next_clip_env_tick = tick;
    }

    fn set_clip_envelopes(&mut self, table: &[ClipEnvelope], ticks_per_sample: f64) {
        self.clip_envelopes.clear();
        self.clip_envelopes.extend_from_slice(table);
        self.clip_env_tps = if ticks_per_sample.is_finite() { ticks_per_sample.max(0.0) } else { 0.0 };
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        self.note_on_at(key, velocity, 0.0);
    }

    fn note_on_at(&mut self, key: i32, velocity: f32, start_seconds: f64) {
        let note_gain = std::mem::replace(&mut self.next_gain, 1.0);
        let note_cut = std::mem::replace(&mut self.next_mod_x, 0.5) * 2.0 - 1.0;
        let note_res = std::mem::replace(&mut self.next_mod_y, 0.5) * 2.0 - 1.0;
        // taken now, so a note that does not sound leaves none to the next one
        let clip_fades = std::mem::replace(&mut self.next_clip, [0.0; 4]);
        let clip_shape = std::mem::replace(&mut self.next_clip_shape, 0);
        let clip_pitch = std::mem::replace(&mut self.next_clip_pitch, 0.0).clamp(-48.0, 48.0);
        // FL 2026's clip stretch: the clip reads its file `stretch` times slower (only a clip takes it)
        let clip_stretch = if self.clip_mode {
            std::mem::replace(&mut self.next_clip_stretch, 1.0).clamp(0.01, 100.0) as f64
        } else {
            1.0
        };
        let clip_envelope = std::mem::replace(&mut self.next_clip_envelope, -1);
        let clip_env_tick = std::mem::replace(&mut self.next_clip_env_tick, 0.0);
        // an audio clip's own voice: a Playlist key (≥128), or any key of a
        // legacy clip channel; other notes of a clip channel are Sampler notes
        let as_clip = self.clip_mode && (key >= 128 || self.settings.clip_note_legacy);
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
        let mut last = (total * knob_end).floor().max(first + 1.0);
        let offset = self.settings.start_offset.clamp(0.0, 1.0) as f64;
        if offset > 0.0 {
            first += offset * (last - first + 1.0);
        }
        if as_clip {
            // audio clips use the whole file: no region knobs, no start offset
            first = 0.0;
            last = total;
        }
        let mut start_frame = first + (start_seconds * self.rate).max(0.0);
        if as_clip {
            start_frame = start_frame.round(); // FL starts a clip on a whole frame
        }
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
        // an audio clip has no key: its channel pitch and fine tune transpose it
        let semitones = if as_clip {
            self.settings.pitch + self.next_cents / 100.0
        } else {
            (key - root) as f32 + tune + self.settings.pitch + self.next_cents / 100.0
        };
        // the clip's own Transpose rides the shifter only; stretch compensates its slower read
        let shift_semitones = semitones
            + if as_clip {
                clip_pitch + if clip_stretch != 1.0 { 12.0 * clip_stretch.log2() as f32 } else { 0.0 }
            } else {
                0.0
            };
        // With "keep pitch" the source plays at its own speed and a per-voice pitch shifter transposes it, so the
        // note keeps its length (`Instruments.cpp`: keyShift + the voice's shifter, round 162 / 163).
        let base_rate = base_rate(&data, self.settings.stretch_beats, self.bpm, self.rate) / clip_stretch;
        let transposed = 2.0f64.powf(semitones as f64 / 12.0);
        let shift_target = 2.0f64.powf(shift_semitones as f64 / 12.0);
        let shifted = self.settings.keep_pitch && shift_semitones.abs() > 1.0e-6;
        let mut rate = if shifted { base_rate } else { base_rate * transposed };
        // portamento (channel porta, inverted by the note): starts from the
        // previous note's read speed; a shifted voice's transposition glides
        // instead (below), its length staying
        let (mut glide_ratio, mut glide_left) = (1.0f64, 0i32);
        if !as_clip {
            if self.settings.porta != self.next_porta
                && self.last_rate != 0.0
                && porta_ticks(self.settings.porta_beats) >= 1
            {
                let steps = (glide_beats(self.settings.porta_beats) * 60.0 / self.bpm * self.rate) as i32;
                let from = self.last_rate.abs();
                if steps >= 1 && from != 0.0 {
                    glide_ratio = (rate / from).powf(1.0 / steps as f64);
                    glide_left = steps;
                    rate = from;
                }
            }
            self.last_rate = if glide_left > 0 { rate * glide_ratio.powi(glide_left) } else { rate };
        }
        let mut shifter = None;
        let mut shift_factor = 1.0;
        if shifted {
            shift_factor = shift_target;
            if glide_left > 0 && self.last_factor > 0.0 {
                glide_ratio = (shift_target / self.last_factor).powf(1.0 / glide_left as f64);
                shift_factor = self.last_factor;
            }
            self.last_factor = shift_target;
            rate = base_rate;
            self.last_rate = base_rate;
            let mut s = KeepPitchShifter::new();
            s.prepare(self.rate);
            s.set_ratio(shift_factor);
            shifter = Some(Box::new(s));
        } else if self.settings.keep_pitch {
            self.last_factor = 1.0;
        }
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
            // a clip plays at unity gain at FL's default channel volume
            velocity: if as_clip {
                velocity * audio_clip_unity()
            } else if self.settings.fl_velocity_law {
                fl_init_volume(velocity)
            } else {
                velocity
            },
            zone_gain: zone.as_ref().map_or(1.0, |z| z.zone.gain) * note_gain,
            pan_l,
            pan_r,
            base_pan: self.next_pan,
            // a clip voice carries no Mod X/Y offset and starts no LFOs (C++)
            note_cut: if as_clip { 0.0 } else { note_cut },
            note_res: if as_clip { 0.0 } else { note_res },
            shift_factor,
            glide_ratio,
            glide_left,
            clip_elapsed: clip_fades[0],
            clip_remaining: clip_fades[1],
            fade_in: clip_fades[2],
            fade_out: clip_fades[3],
            fade_shape: (clip_shape & (3 | 8 | 16)) as u8,
            fade_in_tension: std::mem::replace(&mut self.next_clip_tension[0], 0.0),
            fade_out_tension: std::mem::replace(&mut self.next_clip_tension[1], 0.0),
            env_index: if as_clip { clip_envelope } else { -1 },
            env_tick: clip_env_tick,
            data: Some(data.clone()),
            shifter,
            ..Voice::default()
        };
        if as_clip {
            Self::start_clip_edges(&mut v, clip_shape, clip_fades, self.settings.declick_mode, self.rate);
        }
        if !as_clip {
            for i in 0..4 {
                if self.lfos[i].active {
                    self.lfos[i].start(&mut v.lfo[i], self.song_ticks);
                }
            }
        }
        if as_clip {
            v.env.start(0.0, 0.0, 1.0, self.rate);
        } else {
            v.env.start(self.settings.attack, self.settings.decay, self.settings.sustain, self.rate);
        }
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
        self.newest = Some(ti);
        self.voices[ti] = v;
        self.next_pan = 0.0;
        self.next_cents = 0.0;
        self.next_porta = false;
    }

    fn note_off(&mut self, key: i32) {
        // a Playlist clip's own key (≥128) ends its voice: hard cut when the
        // clip's end is hard, else the declicker's release
        if self.clip_mode && key >= 128 {
            for vi in 0..VOICES {
                let hard = {
                    let v = &mut self.voices[vi];
                    if v.active && !v.cutting && v.key == key {
                        if v.clip_end_hard {
                            v.active = false;
                            false
                        } else {
                            true
                        }
                    } else {
                        false
                    }
                };
                if hard {
                    self.start_cut(vi, false);
                }
            }
            return;
        }
        let off = self.ending_note_id();
        let rate = self.rate;
        let release = self.settings.release;
        let mods = self.mod_env;
        for v in &mut self.voices {
            if v.active && !v.released && v.key == key && (off == 0 || v.note_id == off) {
                v.released = true;
                // the cutoff/pitch envelopes always release
                for e in 0..2 {
                    mods[e].release(&mut v.mod_state[e]);
                }
                if release > 0.0 {
                    v.env.release(release, rate);
                }
            }
        }
    }

    fn all_notes_off(&mut self) {
        // C++ (`Instruments.cpp`, allNotesOff): every active voice is stolen.
        // A voice without a declick cut fades linearly over 3 ms
        // (fadeStep = 1/(0.003·rate)); a cut already running keeps its release.
        // The ADSR is not released, so a one-shot stops too.
        for v in &mut self.voices {
            if !v.active || v.cutting {
                continue;
            }
            v.cutting = true;
            v.cut_shape = 0;
            v.cut_k = 0;
            v.cut_frames = 0;
            v.cut_c = (1.0 / (0.003 * self.rate)) as f32;
            v.fol_l = 0.0;
            v.fol_r = 0.0;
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
        // channel filter (TPT SVF, same as the synth); off when open, without
        // resonance and without modulation
        let (fc, res, ftype) = (self.settings.cutoff, self.settings.resonance, self.settings.filter_type.clamp(0, 3));
        let filter_modulated = self.mod_env[0].active || self.lfos[2].active;
        let filtered = fc < 19500.0 || res > 0.0 || ftype != 0 || filter_modulated;
        let modulated = self.mod_env[0].active || self.mod_env[1].active || self.any_lfo;
        let mut shared = SvfCoefficients::default();
        if filtered {
            shared.set(fc as f64, res, rate, ftype, false);
        }
        let (mod_env, lfos) = (self.mod_env, self.lfos);
        let (clip_envelopes, clip_env_tps) = (&self.clip_envelopes, self.clip_env_tps);
        for vi in 0..VOICES {
            if !self.voices[vi].active {
                continue;
            }
            // the note's own Mod X/Y: its own filter, from the channel's moved by the note
            let own_filter = self.voices[vi].note_cut != 0.0 || self.voices[vi].note_res != 0.0;
            let voice_filtered = filtered || own_filter;
            let (voice_fc, voice_res) = if own_filter {
                (notemod::cutoff(fc, self.voices[vi].note_cut), notemod::resonance(res, self.voices[vi].note_res))
            } else {
                (fc, res)
            };
            if own_filter && !filter_modulated {
                self.voices[vi].filter.set(voice_fc as f64, voice_res, rate, ftype, false);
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
                // the pitch multiplier in force for this sample's read/advance;
                // a shifted voice reads at its own speed (the multiplier moves its shift)
                let read_mul = if v.shifter.is_some() { 1.0 } else { v.pitch_mul };
                let (mut l, mut r) = Self::read_frame(v, data, v.position);
                // a shifted voice's transposition glides (porta/slide), never its speed
                if v.shifter.is_some() && v.glide_left > 0 {
                    v.shift_factor *= v.glide_ratio;
                    v.glide_left -= 1;
                    if let Some(sh) = v.shifter.as_mut() {
                        sh.set_ratio((v.shift_factor * v.pitch_mul).clamp(0.25, 4.0));
                    }
                }
                if let Some(sh) = v.shifter.as_mut() {
                    let (mut ol, mut or) = ([0.0f32; 1], [0.0f32; 1]);
                    sh.process(&[l], &[r], &mut ol, &mut or, 1);
                    l = ol[0];
                    r = or[0];
                }
                if modulated {
                    for e in 0..2 {
                        if mod_env[e].active {
                            mod_env[e].advance(&mut v.mod_state[e]);
                        }
                    }
                    v.control_countdown -= 1;
                    if v.control_countdown <= 0 {
                        // the 16-sample control tick, as in the synth
                        v.control_countdown = 16;
                        let mut semitones = if mod_env[1].active { mod_env[1].amount * v.mod_state[1].level } else { 0.0 };
                        let mut octaves = if mod_env[0].active { mod_env[0].amount * v.mod_state[0].level } else { 0.0 };
                        if lfos[3].active {
                            semitones += lfos[3].amount * lfos[3].tick(&mut v.lfo[3], 16);
                        }
                        if lfos[2].active {
                            octaves += lfos[2].amount * lfos[2].tick(&mut v.lfo[2], 16);
                        }
                        if lfos[1].active {
                            let target = (1.0 + lfos[1].amount * lfos[1].tick(&mut v.lfo[1], 16)).max(0.0);
                            v.lfo_gain_step = (target - v.lfo_gain) / 16.0;
                        }
                        if lfos[0].active {
                            let (pl, pr) = voice_pan(v.base_pan + lfos[0].amount * lfos[0].tick(&mut v.lfo[0], 16));
                            v.pan_l = pl;
                            v.pan_r = pr;
                        }
                        v.pitch_mul = if semitones != 0.0 { (semitones as f64 / 12.0).exp2() } else { 1.0 };
                        if let Some(sh) = v.shifter.as_mut() {
                            sh.set_ratio((v.shift_factor * v.pitch_mul).clamp(0.25, 4.0));
                        }
                        if filter_modulated {
                            v.filter.set(voice_fc as f64 * (octaves as f64).exp2(), voice_res, rate, ftype, false);
                        }
                    }
                    v.lfo_gain += v.lfo_gain_step;
                }
                Self::cut_follow(v, &mut l, &mut r);
                if voice_filtered {
                    let f = if filter_modulated || own_filter { v.filter } else { shared };
                    l = f.process(l, &mut v.low_l, &mut v.band_l);
                    r = f.process(r, &mut v.low_r, &mut v.band_r);
                }
                Self::clip_attack(v, &mut l, &mut r);
                let env = v.env.next();
                let mut s = env * v.velocity * v.zone_gain * gain * v.lfo_gain;
                if v.fade_in > 0.0 || v.fade_out > 0.0 {
                    s *= clip_fade_gain(v.clip_elapsed, v.clip_remaining, v.fade_in, v.fade_out, v.fade_shape, v.fade_in_tension, v.fade_out_tension);
                    v.clip_elapsed += 1.0;
                    v.clip_remaining -= 1.0;
                }
                if v.env_index >= 0 {
                    Self::clip_envelope_sample(v, clip_envelopes, clip_env_tps, &mut l, &mut r, &mut s);
                }
                if v.cutting {
                    s *= v.cut_fade;
                    Self::step_fade(v, rate);
                }
                left[i] += l * s * gain_left * v.pan_l;
                right[i] += r * s * gain_right * v.pan_r;
                let done = !v.active || !Self::advance(v, frames, read_mul) || !v.env.active();
                // portamento/slide: the read speed glides after the advance
                if v.shifter.is_none() && v.glide_left > 0 {
                    v.rate *= v.glide_ratio;
                    v.glide_left -= 1;
                }
                if done {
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
