//! Voice helpers shared by the generic instruments (from the anonymous
//! namespace of `Instruments.cpp`): panning, note to Hz, decay, and a small
//! ADSR envelope.

/// Per-voice pan gains (constant power, 1 at centre).
pub fn voice_pan(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * std::f32::consts::PI;
    (angle.cos() * 1.41421356, angle.sin() * 1.41421356)
}

/// MIDI key to Hz.
pub fn midi_to_hz(key: i32) -> f64 {
    440.0 * 2.0f64.powf((key - 69) as f64 / 12.0)
}

/// Per-sample factor for an exponential decay that drops 60 dB in `seconds`.
pub fn decay_coefficient(seconds: f64, sample_rate: f64) -> f32 {
    (0.001f64.ln() / (seconds * sample_rate)).exp() as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvStage {
    Attack,
    Decay,
    Sustain,
    Release,
    Done,
}

/// A linear ADSR (attack to 1, decay to the sustain, release from where it is to 0).
#[derive(Clone, Copy, Debug)]
pub struct Adsr {
    pub stage: EnvStage,
    pub level: f32,
    pub sustain: f32,
    attack_step: f32,
    decay_step: f32,
    release_step: f32,
}

impl Default for Adsr {
    fn default() -> Self {
        Self { stage: EnvStage::Done, level: 0.0, sustain: 1.0, attack_step: 1.0, decay_step: 0.0, release_step: 0.0 }
    }
}

impl Adsr {
    pub fn start(&mut self, attack: f32, decay: f32, sustain: f32, sample_rate: f64) {
        self.level = 0.0;
        self.sustain = sustain.clamp(0.0, 1.0);
        if attack > 0.0 {
            self.stage = EnvStage::Attack;
            self.attack_step = (1.0 / (attack as f64 * sample_rate)) as f32;
        } else {
            self.level = 1.0;
            self.stage = EnvStage::Decay;
            self.attack_step = 1.0;
        }
        if decay > 0.0 {
            self.decay_step = ((1.0 - self.sustain) as f64 / (decay as f64 * sample_rate)) as f32;
        } else {
            self.decay_step = 0.0;
            // no decay time: an attack in progress still runs (next() jumps to
            // the sustain when it ends); otherwise start at the sustain
            if self.stage != EnvStage::Attack {
                self.level = self.sustain;
                self.stage = EnvStage::Sustain;
            }
        }
    }

    pub fn release(&mut self, release: f32, sample_rate: f64) {
        if release <= 0.0 {
            return;
        }
        self.release_step = (self.level as f64 / (release as f64 * sample_rate)) as f32;
        self.stage = EnvStage::Release;
    }

    pub fn next(&mut self) -> f32 {
        match self.stage {
            EnvStage::Attack => {
                self.level += self.attack_step;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    if self.decay_step <= 0.0 {
                        self.level = self.sustain;
                        self.stage = EnvStage::Sustain;
                    } else {
                        self.stage = EnvStage::Decay;
                    }
                }
            }
            EnvStage::Decay => {
                if self.decay_step <= 0.0 {
                    self.level = self.sustain;
                    self.stage = EnvStage::Sustain;
                } else {
                    self.level -= self.decay_step;
                    if self.level <= self.sustain {
                        self.level = self.sustain;
                        self.stage = EnvStage::Sustain;
                    }
                }
            }
            EnvStage::Sustain => {}
            EnvStage::Release => {
                self.level -= self.release_step;
                if self.level <= 0.0 {
                    self.level = 0.0;
                    self.stage = EnvStage::Done;
                }
            }
            EnvStage::Done => {}
        }
        self.level
    }

    pub fn active(&self) -> bool {
        self.stage != EnvStage::Done
    }
}
