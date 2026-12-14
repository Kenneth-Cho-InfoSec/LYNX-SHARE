//! Per-voice modulation of the generic synth/sampler (`Instruments.cpp`):
//! `ModCoefficients`/`ModState` (the cutoff/pitch envelopes, linear and Toxic
//! shapes), `LfoCoefficients`/`LfoState` (the channel LFOs), and
//! `SvfCoefficients` (the TPT state-variable filter and the 4-pole ladder).
//! Operation order and constants match the C++ exactly.

use lynx_core::song::{ChannelLfo, ModEnvelope};

/// Ticks per quarter note (`Song.h` `ppq`), for a global LFO's phase.
pub const PPQ: f64 = 960.0;

// ---------------------------------------------------------------------------
// Modulation envelopes (cutoff and pitch), per voice: 0 attack, 1 hold,
// 2 decay, 3 sustain, 4 release. Straight segments (tension 0, the FL
// default; REA_rodada3 §1.5).

#[derive(Clone, Copy, Debug, Default)]
pub struct ModState {
    pub level: f32,
    pub release_step: f32, // fixed on note release: from the current level down to 0
    pub stage: i32,
    pub held: i32,
    // Toxic shape: samples left in the current 128-sample block, elapsed time
    // and the block's target/coefficient
    pub block_left: i32,
    pub elapsed: f64,
    pub target: f32,
    pub coefficient: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct ModCoefficients {
    pub active: bool,
    pub toxic: bool,
    pub amount: f32,
    pub attack_step: f32,
    pub decay_step: f32,
    pub release_per_level: f32,
    pub sustain: f32,
    pub toxic_attack: f32,
    pub toxic_decay: f32,
    pub toxic_release: f32, // per-sample coefficients
    pub hold_samples: i32,
}

impl Default for ModCoefficients {
    fn default() -> Self {
        Self {
            active: false,
            toxic: false,
            amount: 0.0,
            attack_step: 1.0,
            decay_step: 1.0,
            release_per_level: 1.0,
            sustain: 0.0,
            toxic_attack: 0.0,
            toxic_decay: 0.0,
            toxic_release: 0.0,
            hold_samples: 0,
        }
    }
}

impl ModCoefficients {
    pub fn make(e: &ModEnvelope, sample_rate: f64) -> Self {
        let mut c = Self::default();
        c.active = e.amount != 0.0;
        c.amount = e.amount;
        if e.shape == 1 {
            // REA_rodada33 §2.1–2.2: times in seconds (floor 0.001), sustain as-is
            let seconds = |t: f32| t.max(0.001);
            c.toxic = true;
            c.attack_step = seconds(e.attack); // the attack stage lasts while elapsed < A
            c.sustain = e.sustain;
            c.toxic_attack = (8.82 / ((seconds(e.attack) as f64) * 39.441975 * sample_rate)) as f32;
            c.toxic_decay = (8.82 / ((seconds(e.decay) as f64) * sample_rate)) as f32;
            c.toxic_release = (8.82 / ((seconds(e.release) as f64) * sample_rate)) as f32;
            return c;
        }
        c.attack_step = (1.0 / ((e.attack as f64).max(0.0005) * sample_rate)) as f32;
        c.hold_samples = ((e.hold.max(0.0)) as f64 * sample_rate) as i32;
        c.sustain = e.sustain.clamp(0.0, 1.0);
        c.decay_step = ((1.0 - c.sustain) as f64 / ((e.decay as f64).max(0.0005) * sample_rate)) as f32;
        c.release_per_level = (1.0 / ((e.release as f64).max(0.002) * sample_rate)) as f32;
        c
    }

    pub fn advance(&self, m: &mut ModState) {
        if self.toxic {
            // stage chosen at each block start (released → 0, attack → 5 while
            // elapsed < A, else decay → S + 1e-7); one-pole step, clipped at 1
            m.block_left -= 1;
            if m.block_left < 0 {
                m.block_left = 127;
                if m.stage == 4 {
                    m.target = 0.0;
                    m.coefficient = self.toxic_release;
                } else if (self.attack_step as f64) <= m.elapsed {
                    m.target = self.sustain + 1.0e-7;
                    m.coefficient = self.toxic_decay;
                } else {
                    m.target = 5.0;
                    m.coefficient = self.toxic_attack;
                }
                m.elapsed += 128.0 / 44100.0;
            }
            m.level = ((m.target - m.level) * m.coefficient + m.level).min(1.0);
            return;
        }
        match m.stage {
            0 => {
                m.level += self.attack_step;
                if m.level >= 1.0 {
                    m.level = 1.0;
                    m.stage = 1;
                }
            }
            1 => {
                m.held += 1;
                if m.held >= self.hold_samples {
                    m.stage = 2;
                }
            }
            2 => {
                m.level -= self.decay_step;
                if m.level <= self.sustain {
                    m.level = self.sustain;
                    m.stage = 3;
                }
            }
            3 => {}
            _ => {
                m.level = (m.level - m.release_step).max(0.0);
            }
        }
    }

    pub fn release(&self, m: &mut ModState) {
        m.stage = 4;
        m.release_step = m.level * self.release_per_level;
    }
}

// ---------------------------------------------------------------------------
// Channel LFO, advanced on the control tick.

#[derive(Clone, Copy, Debug, Default)]
pub struct LfoState {
    pub phase: f64,
    pub fade: f32,
    pub delay_left: f64, // samples
}

#[derive(Clone, Copy, Debug)]
pub struct LfoCoefficients {
    pub active: bool,
    pub amount: f32,
    pub increment: f64, // cycles per sample
    pub delay_samples: f64,
    pub fade_step: f32, // per sample
    pub shape: i32,
    pub global: bool,
    pub cycles_per_tick: f64, // global: phase = song position (ticks) × this
}

impl Default for LfoCoefficients {
    fn default() -> Self {
        Self {
            active: false,
            amount: 0.0,
            increment: 0.0,
            delay_samples: 0.0,
            fade_step: 1.0,
            shape: 0,
            global: false,
            cycles_per_tick: 0.0,
        }
    }
}

impl LfoCoefficients {
    pub fn make(l: &ChannelLfo, sample_rate: f64, bpm: f64) -> Self {
        let mut c = Self::default();
        c.active = l.amount != 0.0;
        c.amount = l.amount;
        let unit = if l.sync { 60.0 / bpm.max(1.0) } else { 1.0 }; // beats -> seconds
        c.increment = 1.0 / (((l.period as f64) * unit).max(0.005) * sample_rate);
        let time_unit = if l.seconds_timing { 1.0 } else { unit };
        c.delay_samples = ((l.delay as f64) * time_unit * sample_rate).max(0.0);
        c.fade_step = if l.attack > 0.0 {
            (1.0 / ((l.attack as f64) * time_unit * sample_rate)) as f32
        } else {
            1.0
        };
        c.shape = l.shape.clamp(0, 2);
        c.global = l.global;
        // period in beats (synced) or in seconds converted via BPM
        let period_beats = if l.sync {
            (l.period as f64).max(0.005)
        } else {
            (l.period as f64).max(0.005) * bpm.max(1.0) / 60.0
        };
        c.cycles_per_tick = 1.0 / (period_beats * PPQ);
        c
    }

    // `song_ticks`: song position (a global LFO starts at its phase; delay
    // and fade-in stay per note)
    pub fn start(&self, s: &mut LfoState, song_ticks: f64) {
        *s = LfoState {
            phase: 0.0,
            fade: if self.fade_step >= 1.0 { 1.0 } else { 0.0 },
            delay_left: self.delay_samples,
        };
        if self.global {
            s.phase = song_ticks * self.cycles_per_tick;
            s.phase -= s.phase.floor();
        }
    }

    /// Advances `n` samples and returns the output (±1, fade-in applied).
    pub fn tick(&self, s: &mut LfoState, n: i32) -> f32 {
        if s.delay_left > 0.0 {
            s.delay_left -= n as f64;
            return 0.0;
        }
        s.phase += self.increment * n as f64;
        s.phase -= s.phase.floor();
        s.fade = (s.fade + self.fade_step * n as f32).min(1.0);
        let p = s.phase;
        let value = match self.shape {
            1 => {
                if p < 0.25 {
                    4.0 * p
                } else if p < 0.75 {
                    2.0 - 4.0 * p
                } else {
                    4.0 * p - 4.0
                }
            }
            2 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            _ => (6.283185307179586 * p).sin(),
        };
        (value as f32) * s.fade
    }
}

// ---------------------------------------------------------------------------
// "TPT" SVF low-pass coefficients (stable at any cutoff), shared by the synth
// and the sampler. The same filter gives all four responses (mode: 0
// low-pass, 1 band-pass, 2 high-pass, 3 band-stop), like the LP/BP/HP/BS
// types of FL's channel filter.

#[derive(Clone, Copy, Debug)]
pub struct SvfCoefficients {
    pub a1: f32,
    pub a2: f32,
    pub a3: f32,
    pub k: f32,
    pub mode: i32,
    // 4-pole ladder (Toxic Biohazard, REA_rodada26 §2): f = 2fc/fs,
    // k = 3.6f − 1.6f² − 1, p = (k + 1)/2, feedback res·R(u) with
    // u = (log2 fc − 5)/9; stages s = (x + x_prev)·p − k·s_prev; input
    // saturated by v·(1 − 3a + 4a² − 2a³), a = min(|v|/15, 1). (FL builds its
    // table for 44.1 kHz; LYNX keeps fc in Hz at any rate.)
    pub ladder: bool,
    pub lp: f32,
    pub lk: f32,
    pub feedback: f32,
}

impl Default for SvfCoefficients {
    fn default() -> Self {
        Self { a1: 1.0, a2: 0.0, a3: 0.0, k: 2.0, mode: 0, ladder: false, lp: 0.0, lk: 0.0, feedback: 0.0 }
    }
}

impl SvfCoefficients {
    pub fn set_ladder(&mut self, cutoff_hz: f64, resonance: f32, sample_rate: f64, filter_mode: i32) {
        self.ladder = true;
        self.mode = filter_mode.clamp(0, 2);
        let fc = cutoff_hz.clamp(32.0, 16384.0 * sample_rate / 44100.0);
        let f = 2.0 * fc / sample_rate;
        let kk = 3.6 * f - 1.6 * f * f - 1.0;
        let p = (kk + 1.0) / 2.0;
        let u = ((fc.log2() - 5.0) / 9.0).clamp(0.0, 1.0);
        let r = 1.96 * (1.0 - u).powf(1.5)
            + 0.98
                * (0.95 * ((1.0 - p) * 1.386249).exp()
                    + (if u > 0.7 { 8.0 / 9.0 * (u - 0.7) * (u - 0.7) } else { 0.0 }));
        self.lp = p as f32;
        self.lk = kk as f32;
        self.feedback = (resonance.clamp(0.0, 1.0) as f64 * r) as f32;
    }

    // state: s1…s4 and the previous input of each stage
    pub fn process_ladder(&self, input: f32, st: &mut [f32; 8]) -> f32 {
        let mut v = input - self.feedback * st[3];
        let a = (v.abs() / 15.0).min(1.0);
        v *= 1.0 - 3.0 * a + 4.0 * a * a - 2.0 * a * a * a;
        let mut x = v;
        for i in 0..4 {
            let s = (x + st[i + 4]) * self.lp - self.lk * st[i];
            st[i + 4] = x;
            st[i] = s;
            x = s;
        }
        match self.mode {
            1 => st[2] - st[3],
            2 => v - st[3],
            _ => st[3],
        }
    }

    pub fn set(&mut self, cutoff_hz: f64, resonance: f32, sample_rate: f64, filter_mode: i32, use_ladder: bool) {
        if use_ladder {
            self.set_ladder(cutoff_hz, resonance, sample_rate, filter_mode);
            return;
        }
        self.ladder = false;
        let fc = cutoff_hz.clamp(20.0, sample_rate * 0.45);
        let g = (3.14159265358979 * fc / sample_rate).tan() as f32;
        self.k = 2.0 - 1.9 * resonance.clamp(0.0, 1.0); // 2 = no resonance
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
        self.mode = filter_mode.clamp(0, 3);
    }

    pub fn process(&self, input: f32, low: &mut f32, band: &mut f32) -> f32 {
        let v3 = input - *low;
        let v1 = self.a1 * *band + self.a2 * v3;
        let v2 = *low + self.a2 * *band + self.a3 * v3;
        *band = 2.0 * v1 - *band;
        *low = 2.0 * v2 - *low;
        match self.mode {
            1 => v1,
            2 => input - self.k * v1 - v2,
            3 => input - self.k * v1,
            _ => v2,
        }
    }
}
