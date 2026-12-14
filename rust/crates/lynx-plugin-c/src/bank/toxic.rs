//! Port of `src/core/ToxicBank.cpp`: LYNX's own Toxic Biohazard bank. Every preset starts from the plugin's
//! default state, plays only the operators' own drawn spectra (wave 0, written from simple harmonic recipes)
//! and the sine (wave 1), so it needs no FL Studio files. Values follow the parameter laws of REA_rodada45 §2.2.

#![allow(dead_code)] // the helper names every panel field; a preset uses a subset

use lynx_core::song::{ChannelDef, InstrumentKind};
use lynx_dsp_b::toxic;
use lynx_platform::lynx_banks;

use super::{set_plugin_state, BankPreset, ParamTable};

const SPECTRA_AT: usize = 12 + 0x40;

struct Tox {
    s: Vec<u8>,
}

impl Tox {
    fn new() -> Self {
        Self { s: toxic::default_state() }
    }

    fn p(&mut self, index: i32, x: f32) {
        let at = toxic::param_offset(&self.s, index);
        if at >= 0 {
            let at = at as usize;
            self.s[at..at + 4].copy_from_slice(&x.to_le_bytes());
        }
    }

    /// acb (x, −99, 99) = n
    fn steps99(n: i32) -> f32 {
        (n as f32 + if n < 0 { -0.25 } else { 0.25 } + 99.0) / 198.0
    }

    /// T(x) = 50·x⁴ seconds
    fn time(seconds: f32) -> f32 {
        (seconds.max(0.0011) / 50.0).powf(0.25)
    }

    fn op(&mut self, o: i32, on: bool) {
        self.p(25 + o, if on { 1.0 } else { 0.0 });
    }

    fn semis(&mut self, o: i32, n: i32) {
        self.p(31 + o, Self::steps99(n));
    }

    fn cents(&mut self, o: i32, c: i32) {
        self.p(37 + o, Self::steps99(c));
    }

    fn fixed_phase(&mut self, o: i32, phase: f32) {
        self.p(49 + o, 0.0);
        self.p(55 + o, phase);
    }

    fn velocity(&mut self, o: i32, amount: f32) {
        self.p(61 + o, amount);
    }

    /// init / sustain levels linear (their laws are x²), times in seconds
    fn env(&mut self, o: i32, attack: f32, decay: f32, sustain: f32, release: f32, init: f32) {
        self.p(67 + o, init.sqrt());
        self.p(73 + o, Self::time(attack));
        self.p(79 + o, Self::time(decay));
        self.p(85 + o, sustain.sqrt());
        self.p(91 + o, Self::time(release));
    }

    fn pan(&mut self, o: i32, x: f32) {
        self.p(97 + o, x);
    }

    fn mix(&mut self, o: i32, level: f32) {
        self.p(103 + o, level.sqrt());
    }

    /// operator `from` modulates `to` with a cell of k/100 (amount 2·(k/100)²)
    fn fm(&mut self, from: i32, to: i32, k: i32) {
        self.p(109 + 6 * to + from, (k as f32 + 0.5) / 100.0);
    }

    fn wave(&mut self, slot: i32, w: i32) {
        self.p(306 + slot, w as f32);
    }

    fn lfo_to_osc(&mut self, lfo: i32, o: i32, amount: f32) {
        self.p(145 + 6 * lfo + o, (amount * 100.0 + 99.0 + 0.5) / 199.0);
    }

    /// a drawn spectrum (wave 0) for operator / LFO slot: amplitude of harmonic h (1…128), phases 0
    fn spectrum(&mut self, slot: usize, amp: impl Fn(i32) -> f32) {
        let at = SPECTRA_AT + 1024 * slot;
        for h in 1..=128 {
            let a = amp(h);
            let a_at = at + 4 * (h as usize - 1);
            let phase = 0.0f32;
            let ph_at = at + 512 + 4 * (h as usize - 1);
            self.s[a_at..a_at + 4].copy_from_slice(&a.to_le_bytes());
            self.s[ph_at..ph_at + 4].copy_from_slice(&phase.to_le_bytes());
        }
        self.wave(slot as i32, 0);
    }

    fn master(&mut self, attack: f32, decay: f32, sustain: f32, release: f32) {
        self.p(3, Self::time(attack));
        self.p(4, Self::time(decay));
        self.p(5, sustain.sqrt());
        self.p(6, Self::time((release - 0.02).max(0.0) / 0.35));
    }

    fn gain(&mut self, x: f32) {
        self.p(0, x);
    }

    fn drive(&mut self, x: f32) {
        self.p(1, x);
    }

    fn transpose(&mut self, semis: i32) {
        self.p(2, (semis as f32 + 24.0 + if semis < 0 { -0.25 } else { 0.25 }) / 48.0);
    }

    fn velocity_curve(&mut self, x: f32) {
        self.p(7, x);
    }

    fn unison(&mut self, voices: i32, detune: f32, spread: f32) {
        self.p(302, (voices - 1) as f32);
        self.p(8, detune);
        self.p(9, spread);
    }

    fn poly(&mut self, voices: i32) {
        self.p(301, voices as f32);
    }

    fn mono(&mut self, glide_seconds: f32, mode: i32) {
        self.p(301, 0.0);
        self.p(10, glide_seconds.cbrt());
        self.p(303, mode as f32);
    }

    /// filter: 1 LP, 2 BP, 3 HP; env amount −1…1 (law sign·(2x − 1)²)
    #[allow(clippy::too_many_arguments)]
    fn filter(
        &mut self,
        mode: i32,
        cutoff: f32,
        resonance: f32,
        env_amount: f32,
        attack: f32,
        decay: f32,
        sustain: f32,
        release: f32,
        key_track: f32,
    ) {
        self.p(300, mode as f32);
        self.p(15, cutoff);
        self.p(16, resonance);
        self.p(17, key_track);
        self.p(23, 0.5 + if env_amount < 0.0 { -0.5 } else { 0.5 } * env_amount.abs().sqrt());
        self.p(19, Self::time(attack));
        self.p(20, Self::time(decay));
        self.p(21, sustain.sqrt());
        self.p(22, Self::time(release));
    }

    fn lfo(&mut self, l: i32, speed01: f32, sync: i32) {
        self.p(13 + l, speed01);
        self.p(296 + 2 * l, sync as f32);
    }

    fn lfo_to_cutoff(&mut self, x: f32) {
        self.p(24, x);
    }

    fn lfo2_to_pitch(&mut self, x: f32) {
        self.p(12, x);
    }

    /// effect slot (0 delay, 1 chorus, 2 reverb, 3 flanger, 4 phaser, 5 lo-fi); fields by their parameter offset
    fn fx(&mut self, slot: i32, kind: i32, fields: &[(i32, f32)]) {
        self.p(236 + slot, 1.0);
        self.p(314 + slot, kind as f32);
        for &(first, value) in fields {
            self.p(first + slot, value);
        }
    }

    fn reverb(&mut self, slot: i32, mix: f32, decay: f32, damp: f32, hi_cut: f32) {
        self.fx(slot, 2, &[(258, mix), (260, decay), (262, damp), (264, hi_cut)]);
    }

    fn delay(&mut self, slot: i32, time: f32, feedback: f32, mix: f32, sync: i32) {
        self.fx(slot, 0, &[(266, time), (268, feedback), (270, 0.2), (272, 0.1), (274, 0.3), (276, mix)]);
        self.p(304 + slot, sync as f32);
    }

    fn chorus(&mut self, slot: i32, depth: f32, rate: f32, mix: f32) {
        self.fx(slot, 1, &[(252, depth), (254, rate), (256, mix)]);
    }

    /// dB −18…18 per band, 62 Hz … 8 kHz
    fn eq(&mut self, bands: &[f32]) {
        self.p(227, 1.0);
        for (b, &db) in bands.iter().enumerate() {
            // gain = ±y²·18 with y = 2v − 1
            let y = (db.abs().min(18.0) / 18.0).sqrt() * if db < 0.0 { -1.0 } else { 1.0 };
            self.p(228 + b as i32, (y + 1.0) * 0.5);
        }
    }
}

fn saw(h: i32) -> f32 {
    1.0 / h as f32
}
fn square(h: i32) -> f32 {
    if h % 2 == 1 {
        1.0 / h as f32
    } else {
        0.0
    }
}
fn soft(h: i32) -> f32 {
    1.0 / (h * h) as f32
}
fn organ(h: i32) -> f32 {
    match h {
        1 => 1.0,
        2 => 0.8,
        3 => 0.6,
        4 => 0.5,
        6 => 0.35,
        8 => 0.3,
        _ => 0.0,
    }
}
fn hollow(h: i32) -> f32 {
    if h % 2 == 1 {
        1.0 / (h * h) as f32 * if h == 3 { 3.0 } else { 1.0 }
    } else {
        0.0
    }
}
/// two formant humps (about "ah" on C3)
fn vocal(h: i32) -> f32 {
    let f = h as f32;
    let a = (-((f - 5.5) / 2.2).powi(2)).exp();
    let b = (-((f - 9.5) / 2.5).powi(2)).exp();
    (a + 0.6 * b + 0.25 / f) / f.sqrt()
}

fn make(name: &str, category: &str, tags: &[&str], recipe: fn(&mut Tox)) -> BankPreset {
    let mut t = Tox::new();
    recipe(&mut t);
    let state = t.s;
    let params = toxic::parse_state(&state)
        .map(|p| ParamTable::from_pairs(p.p.iter().enumerate().map(|(i, &v)| (i as i32, v))))
        .unwrap_or_default();
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
    })
}

/// The parameter table of a saved Toxic state.
pub fn table_of_state(state: &[u8]) -> Option<ParamTable> {
    let p = toxic::parse_state(state)?;
    Some(ParamTable::from_pairs(p.p.iter().enumerate().map(|(i, &v)| (i as i32, v))))
}

fn init(_t: &mut Tox) {}

fn fm_sub_bass(t: &mut Tox) {
    t.poly(1);
    t.mono(0.03, 0);
    t.fixed_phase(0, 0.0);
    t.fixed_phase(1, 0.0);
    t.op(1, true);
    t.semis(1, 0);
    t.mix(1, 0.0);
    t.env(1, 0.001, 0.25, 0.15, 0.1, 0.6);
    t.fm(1, 0, 22);
    t.env(0, 0.002, 1.0, 1.0, 0.08, 0.0);
    t.master(0.002, 1.0, 1.0, 0.08);
    t.gain(0.55);
}

fn growl_bass(t: &mut Tox) {
    t.poly(1);
    t.mono(0.05, 0);
    t.spectrum(0, saw);
    t.op(1, true);
    t.semis(1, 0);
    t.cents(1, 7);
    t.mix(1, 0.0);
    t.env(1, 0.001, 0.6, 0.5, 0.1, 1.0);
    t.fm(1, 0, 35);
    t.fm(1, 1, 18);
    t.lfo(0, 0.35, 4);
    t.lfo_to_osc(0, 1, 0.8);
    t.filter(1, 0.62, 0.35, 0.3, 0.001, 0.4, 0.4, 0.1, 0.5);
    t.drive(0.35);
    t.master(0.002, 1.0, 1.0, 0.06);
    t.gain(0.45);
}

fn rubber_bass(t: &mut Tox) {
    t.poly(1);
    t.mono(0.0, 0);
    t.spectrum(0, square);
    t.filter(1, 0.32, 0.55, 0.55, 0.001, 0.22, 0.1, 0.1, 0.5);
    t.master(0.001, 0.6, 0.5, 0.06);
    t.gain(0.633);
}

fn saw_reese(t: &mut Tox) {
    t.poly(1);
    t.mono(0.06, 0);
    t.spectrum(0, saw);
    t.unison(4, 0.35, 0.5);
    t.filter(1, 0.55, 0.2, 0.0, 0.001, 0.5, 1.0, 0.3, 0.5);
    t.master(0.003, 1.0, 1.0, 0.1);
    t.chorus(0, 0.3, 0.15, 0.25);
    t.gain(0.42);
}

fn wobble_bass(t: &mut Tox) {
    t.poly(1);
    t.mono(0.04, 0);
    t.spectrum(0, saw);
    t.op(1, true);
    t.wave(1, 1);
    t.semis(1, -12);
    t.mix(1, 0.5);
    t.filter(1, 0.35, 0.5, 0.0, 0.001, 0.5, 1.0, 0.3, 0.5);
    t.lfo(0, 0.4, 4);
    t.lfo_to_cutoff(0.75);
    t.master(0.002, 1.0, 1.0, 0.08);
    t.gain(0.567);
}

fn deep_pluck_bass(t: &mut Tox) {
    t.poly(1);
    t.mono(0.0, 0);
    t.fixed_phase(0, 0.0);
    t.fixed_phase(1, 0.0);
    t.op(1, true);
    t.semis(1, 12);
    t.mix(1, 0.0);
    t.env(1, 0.001, 0.12, 0.0, 0.05, 1.0);
    t.fm(1, 0, 45);
    t.env(0, 0.001, 0.9, 0.3, 0.1, 0.0);
    t.master(0.001, 1.0, 1.0, 0.1);
    t.gain(0.55);
}

fn toxic_lead(t: &mut Tox) {
    t.poly(1);
    t.mono(0.06, 0);
    t.spectrum(0, saw);
    t.op(1, true);
    t.semis(1, 7);
    t.mix(1, 0.0);
    t.env(1, 0.01, 0.8, 0.4, 0.2, 0.0);
    t.fm(1, 0, 20);
    t.lfo(1, 0.3, 0);
    t.lfo2_to_pitch(0.12);
    t.filter(1, 0.75, 0.25, 0.2, 0.001, 0.6, 0.6, 0.2, 0.5);
    t.delay(0, 0.4, 0.35, 0.25, 4);
    t.master(0.005, 1.0, 1.0, 0.2);
    t.gain(0.52);
}

fn square_lead(t: &mut Tox) {
    t.poly(1);
    t.mono(0.03, 0);
    t.spectrum(0, square);
    t.lfo(1, 0.33, 0);
    t.lfo2_to_pitch(0.1);
    t.master(0.002, 1.0, 1.0, 0.1);
    t.delay(0, 0.3, 0.3, 0.2, 4);
    t.gain(0.537);
}

fn supersaw_lead(t: &mut Tox) {
    t.poly(6);
    t.spectrum(0, saw);
    t.unison(7, 0.4, 0.9);
    t.filter(1, 0.85, 0.1, 0.0, 0.001, 0.5, 1.0, 0.3, 0.5);
    t.reverb(0, 0.25, 0.5, 0.4, 0.3);
    t.delay(1, 0.4, 0.3, 0.18, 4);
    t.master(0.004, 1.0, 1.0, 0.25);
    t.gain(0.36);
}

fn vocal_lead(t: &mut Tox) {
    t.poly(1);
    t.mono(0.08, 0);
    t.spectrum(0, vocal);
    t.lfo(1, 0.3, 0);
    t.lfo2_to_pitch(0.15);
    t.reverb(0, 0.2, 0.45, 0.4, 0.3);
    t.master(0.03, 1.0, 1.0, 0.25);
    t.gain(0.5);
}

fn screamer(t: &mut Tox) {
    t.poly(1);
    t.mono(0.04, 0);
    t.op(1, true);
    t.semis(1, 12);
    t.mix(1, 0.0);
    t.fm(1, 0, 40);
    t.fm(1, 1, 30);
    t.drive(0.5);
    t.filter(1, 0.7, 0.3, 0.0, 0.001, 0.5, 1.0, 0.3, 0.5);
    t.master(0.002, 1.0, 1.0, 0.15);
    t.gain(0.513);
}

fn warm_pad(t: &mut Tox) {
    t.poly(16);
    t.spectrum(0, soft);
    t.unison(3, 0.3, 0.8);
    t.filter(1, 0.55, 0.1, 0.15, 0.8, 1.5, 0.6, 1.0, 0.5);
    t.reverb(0, 0.4, 0.7, 0.4, 0.3);
    t.master(0.6, 1.0, 1.0, 1.2);
    t.gain(0.42);
}

fn glass_pad(t: &mut Tox) {
    t.poly(16);
    t.op(1, true);
    t.semis(1, 19);
    t.mix(1, 0.15);
    t.fm(1, 0, 15);
    t.op(2, true);
    t.semis(2, 12);
    t.cents(2, 8);
    t.mix(2, 0.4);
    t.lfo(0, 0.15, 0);
    t.lfo_to_osc(0, 1, 0.5);
    t.reverb(0, 0.5, 0.8, 0.2, 0.1);
    t.chorus(1, 0.4, 0.2, 0.3);
    t.master(0.8, 1.0, 1.0, 1.5);
    t.gain(0.45);
}

fn organ_pad(t: &mut Tox) {
    t.poly(16);
    t.spectrum(0, organ);
    t.chorus(0, 0.35, 0.3, 0.4);
    t.reverb(1, 0.3, 0.6, 0.4, 0.3);
    t.master(0.15, 1.0, 1.0, 0.6);
    t.gain(0.4);
}

fn dark_choir(t: &mut Tox) {
    t.poly(16);
    t.spectrum(0, vocal);
    t.unison(4, 0.25, 0.9);
    t.filter(1, 0.45, 0.05, 0.0, 0.001, 0.5, 1.0, 0.3, 0.5);
    t.reverb(0, 0.5, 0.85, 0.4, 0.3);
    t.master(0.9, 1.0, 1.0, 1.6);
    t.gain(0.45);
}

fn fm_pluck(t: &mut Tox) {
    t.poly(12);
    t.op(1, true);
    t.semis(1, 12);
    t.mix(1, 0.0);
    t.env(1, 0.001, 0.15, 0.0, 0.1, 1.0);
    t.fm(1, 0, 35);
    t.env(0, 0.001, 0.6, 0.0, 0.2, 0.0);
    t.delay(0, 0.4, 0.4, 0.2, 4);
    t.master(0.001, 1.0, 1.0, 0.3);
    t.gain(0.5);
}

fn saw_pluck(t: &mut Tox) {
    t.poly(12);
    t.spectrum(0, saw);
    t.unison(2, 0.2, 0.6);
    t.filter(1, 0.3, 0.3, 0.6, 0.001, 0.25, 0.0, 0.2, 0.5);
    t.reverb(0, 0.25, 0.5, 0.4, 0.3);
    t.master(0.001, 0.5, 0.0, 0.25);
    t.gain(0.55);
}

fn kalimba(t: &mut Tox) {
    t.poly(12);
    t.fixed_phase(0, 0.0);
    t.fixed_phase(1, 0.0);
    t.op(1, true);
    t.semis(1, 41);
    t.cents(1, -14);
    t.mix(1, 0.0);
    t.env(1, 0.001, 0.05, 0.0, 0.05, 1.0);
    t.fm(1, 0, 30);
    t.env(0, 0.001, 0.9, 0.0, 0.4, 0.0);
    t.reverb(0, 0.2, 0.4, 0.4, 0.3);
    t.master(0.001, 1.0, 1.0, 0.5);
    t.gain(0.55);
}

fn harp_pluck(t: &mut Tox) {
    t.poly(16);
    t.spectrum(0, hollow);
    t.env(0, 0.002, 1.4, 0.0, 0.6, 0.0);
    t.reverb(0, 0.3, 0.6, 0.4, 0.3);
    t.master(0.002, 1.0, 1.0, 0.7);
    t.gain(0.55);
}

fn e_piano(t: &mut Tox) {
    t.poly(16);
    t.fixed_phase(0, 0.0);
    t.fixed_phase(1, 0.0);
    t.fixed_phase(2, 0.0);
    t.fixed_phase(3, 0.0);
    t.op(1, true);
    t.semis(1, 0);
    t.mix(1, 0.0);
    t.env(1, 0.001, 0.8, 0.1, 0.3, 0.8);
    t.fm(1, 0, 25);
    t.velocity(1, 1.0);
    t.op(2, true);
    t.semis(2, 0);
    t.cents(2, 3);
    t.mix(2, 0.5);
    t.env(2, 0.001, 2.0, 0.2, 0.4, 0.0);
    t.op(3, true);
    t.semis(3, 14);
    t.mix(3, 0.0);
    t.env(3, 0.001, 0.08, 0.0, 0.05, 1.0);
    t.fm(3, 2, 30);
    t.env(0, 0.001, 2.5, 0.2, 0.4, 0.0);
    t.chorus(0, 0.25, 0.3, 0.3);
    t.master(0.001, 1.0, 1.0, 0.4);
    t.gain(0.45);
}

fn dx_bell_keys(t: &mut Tox) {
    t.poly(16);
    t.fixed_phase(0, 0.0);
    t.fixed_phase(1, 0.0);
    t.op(1, true);
    t.semis(1, 27);
    t.cents(1, 7);
    t.mix(1, 0.0);
    t.env(1, 0.001, 1.2, 0.0, 0.5, 1.0);
    t.fm(1, 0, 28);
    t.env(0, 0.001, 2.2, 0.0, 0.8, 0.0);
    t.reverb(0, 0.3, 0.6, 0.4, 0.3);
    t.master(0.001, 1.0, 1.0, 0.8);
    t.gain(0.5);
}

fn drawbar_organ(t: &mut Tox) {
    t.poly(16);
    t.spectrum(0, organ);
    t.op(1, true);
    t.semis(1, 24);
    t.mix(1, 0.3);
    t.env(1, 0.001, 0.25, 0.0, 0.05, 0.0);
    t.chorus(0, 0.4, 0.55, 0.45);
    t.master(0.003, 1.0, 1.0, 0.06);
    t.gain(0.42);
}

fn clavinet(t: &mut Tox) {
    t.poly(12);
    t.spectrum(0, square);
    t.filter(3, 0.25, 0.1, 0.0, 0.001, 0.5, 1.0, 0.3, 0.5);
    t.env(0, 0.001, 0.7, 0.15, 0.05, 0.0);
    t.master(0.001, 1.0, 1.0, 0.06);
    t.gain(0.5);
}

fn bomb_drop(t: &mut Tox) {
    t.poly(2);
    t.op(1, true);
    t.semis(1, -5);
    t.mix(1, 0.0);
    t.fm(1, 0, 60);
    t.fm(1, 1, 40);
    t.filter(1, 0.85, 0.4, -0.8, 0.001, 3.0, 0.0, 1.0, 0.5);
    t.reverb(0, 0.4, 0.8, 0.4, 0.3);
    t.master(0.01, 3.0, 0.0, 1.0);
    t.gain(0.587);
}

fn laser_zap(t: &mut Tox) {
    t.poly(4);
    t.spectrum(0, square);
    t.filter(1, 0.4, 0.6, 0.7, 0.001, 0.15, 0.0, 0.1, 0.5);
    t.p(11, 0.9); // filter envelope to pitch: +19 semitones per unit of envelope
    t.delay(0, 0.25, 0.45, 0.3, 3);
    t.master(0.001, 0.25, 0.0, 0.1);
    t.gain(0.583);
}

fn alien_texture(t: &mut Tox) {
    t.poly(8);
    t.op(1, true);
    t.semis(1, 5);
    t.mix(1, 0.0);
    t.fm(1, 0, 30);
    t.lfo(0, 0.12, 0);
    t.lfo_to_osc(0, 1, 1.0);
    t.lfo(1, 0.25, 0);
    t.lfo2_to_pitch(0.3);
    t.fx(0, 4, &[(284, 0.4), (286, 0.2), (288, 0.6), (290, 0.5), (292, 0.7)]);
    t.reverb(1, 0.5, 0.85, 0.4, 0.3);
    t.master(1.0, 1.0, 1.0, 2.0);
    t.gain(0.45);
}

/// `lynx::banks::toxicBank`.
pub fn bank() -> Vec<BankPreset> {
    vec![
        make("Init", "Init", &["init", "sine"], init),
        // --- bass
        make("FM Sub Bass", "Bass", &["fm", "sub", "clean"], fm_sub_bass),
        make("Growl Bass", "Bass", &["fm", "dirty", "dubstep"], growl_bass),
        make("Rubber Bass", "Bass", &["pluck", "funk"], rubber_bass),
        make("Saw Reese", "Bass", &["reese", "unison", "dnb"], saw_reese),
        make("Wobble Bass", "Bass", &["wobble", "lfo"], wobble_bass),
        make("Deep Pluck Bass", "Bass", &["fm", "pluck", "deep"], deep_pluck_bass),
        // --- lead
        make("Toxic Lead", "Lead", &["fm", "bright"], toxic_lead),
        make("Square Lead", "Lead", &["chip", "square"], square_lead),
        make("Supersaw Lead", "Lead", &["unison", "trance"], supersaw_lead),
        make("Vocal Lead", "Lead", &["formant", "voice"], vocal_lead),
        make("Screamer", "Lead", &["fm", "distorted"], screamer),
        // --- pad
        make("Warm Pad", "Pad", &["soft", "unison"], warm_pad),
        make("Glass Pad", "Pad", &["fm", "airy"], glass_pad),
        make("Organ Pad", "Pad", &["organ", "drawbar"], organ_pad),
        make("Dark Choir", "Pad", &["formant", "choir", "dark"], dark_choir),
        // --- pluck
        make("FM Pluck", "Pluck", &["fm", "short"], fm_pluck),
        make("Saw Pluck", "Pluck", &["saw", "filter"], saw_pluck),
        make("Kalimba", "Pluck", &["fm", "mallet"], kalimba),
        make("Harp Pluck", "Pluck", &["soft", "harp"], harp_pluck),
        // --- keys
        make("E-Piano", "Keys", &["fm", "rhodes"], e_piano),
        make("DX Bell Keys", "Keys", &["fm", "bell"], dx_bell_keys),
        make("Drawbar Organ", "Keys", &["organ", "percussive"], drawbar_organ),
        make("Clavinet", "Keys", &["funk", "pluck"], clavinet),
        // --- fx
        make("Bomb Drop", "FX", &["fm", "riser", "noise"], bomb_drop),
        make("Laser Zap", "FX", &["zap", "pitch"], laser_zap),
        make("Alien Texture", "FX", &["atmosphere", "lfo"], alien_texture),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Toxic's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Toxic, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 27);
        let mut names: Vec<&str> = bank.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), bank.len());
        for preset in &bank {
            let mut channel = ChannelDef { instrument: InstrumentKind::Toxic, ..ChannelDef::default() };
            preset.apply(&mut channel);
            assert_eq!(table_of_state(channel.plugin_state.vec()).unwrap(), preset.params, "{}", preset.name);
        }
    }

    #[test]
    fn a_drawn_spectrum_is_written_into_the_state() {
        let preset = bank().into_iter().find(|p| p.name == "Growl Bass").unwrap();
        let mut channel = ChannelDef::default();
        preset.apply(&mut channel);
        let patch = toxic::parse_state(channel.plugin_state.vec()).unwrap();
        assert_eq!(toxic::wave_of(&patch, 0), 0);
        for h in 1..=8 {
            assert!((patch.drawn[0].amp[h - 1] - 1.0 / h as f32).abs() < 1e-6);
            assert_eq!(patch.drawn[0].phase[h - 1], 0.0);
        }
    }

    #[test]
    fn the_init_preset_keeps_the_default_state() {
        let preset = bank().into_iter().find(|p| p.name == "Init").unwrap();
        let mut channel = ChannelDef::default();
        preset.apply(&mut channel);
        assert_eq!(channel.plugin_state.vec(), toxic::default_state());
    }

    #[test]
    fn a_bad_state_has_no_table() {
        assert!(table_of_state(&[]).is_none());
        assert!(table_of_state(&[0u8; 68]).is_none());
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Toxic));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Toxic, "Toxic").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Toxic);
        assert!(!default.plugin_state.is_empty());
    }
}
