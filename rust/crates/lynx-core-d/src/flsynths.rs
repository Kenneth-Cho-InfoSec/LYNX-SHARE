//! State of simple FL synthesizers approximated by the built-in 3-oscillator synth. Port of
//! `src/core/FlSynths.cpp` (the model side; the synth itself is a DSP engine).

use lynx_core::song::channel::SynthSettings;
use lynx_core::song::values::{ChannelLfo, LfoTarget, ModEnvelope, SynthOscillator, Waveform};

const SPECTRUM_SIZE: usize = 256;

fn i32_at(d: &[u8], offset: usize) -> i32 {
    if offset + 4 <= d.len() {
        i32::from_le_bytes(d[offset..offset + 4].try_into().unwrap())
    } else {
        0
    }
}

fn f32_at(d: &[u8], offset: usize) -> f32 {
    if offset + 4 <= d.len() {
        f32::from_le_bytes(d[offset..offset + 4].try_into().unwrap())
    } else {
        0.0
    }
}

// tuning in semitones -> oscillator octave + semitones (added to what it already has)
fn transpose(osc: &mut SynthOscillator, semitones: f64) {
    let total = osc.octave * 12 + osc.semitones + semitones.round() as i32;
    osc.octave = (total / 12).clamp(-3, 3);
    osc.semitones = (total - osc.octave * 12).clamp(-11, 11);
}

pub fn synth_from_harmless(d: &[u8], bpm: f64, synth: &mut SynthSettings, gain: &mut f32) -> bool {
    let version = i32_at(d, 0);
    if !(4..=12).contains(&version) {
        return false;
    }
    let count: i32 = if version < 9 { 99 } else { 100 };
    if d.len() < 4 + count as usize * 4 + 7 * 4 {
        return false;
    }

    let p = |i: i32| -> i32 { if i < count { i32_at(d, 4 + 4 * i as usize) } else { 0 } };
    let x = |i: i32| -> f64 { p(i) as f64 / 1000.0 };
    let tail = 4 + count as usize * 4;
    let filter_type = i32_at(d, tail).clamp(0, 16);
    let color = i32_at(d, tail + 16).clamp(0, 11);
    let beats_per_second = bpm.max(1.0) / 60.0;

    let mut s = SynthSettings::default();

    let mask = x(23).clamp(0.0, 1.0);
    let color_amplitude = |n: f64| -> f64 {
        let even = n % 2.0 == 0.0;
        let mod4 = n % 4.0 == 0.0;
        match color {
            1 => 2.0f64.sqrt() / (n + 1.0),
            2 => 2.0 / (n + 3.0),
            5 => if even { 1.1 / (n * (n - 1.0)) } else { 1.1 / n },
            6 => if even { 1.1 / (n * (n - 1.0).powf(0.2)) } else { 1.1 / n },
            7 => 0.29167 * (7.0f64.powf(1.0 / n) - 1.0),
            8 => 0.5 / n + if even { 1.0 / (n + 1.0) } else { 0.0 },
            9 => 1.0 / (3.0 * n) + if even { 2.0 / (3.0 * (n + 1.0)) } else { 0.0 } + if mod4 { 4.0 / (3.0 * (n + 3.0)) } else { 0.0 },
            10 => 0.5 / n + if even { 0.5 / (n + 1.0) } else { 0.0 } + if mod4 { 0.5 / (n + 3.0) } else { 0.0 },
            _ => 1.0 / n, // 0 Saw, 3/4 saws with shifted phase
        }
    };
    let color_phase = |n: i32| -> f64 {
        match color {
            3 => if n % 2 == 0 { 0.25 } else { 0.0 },
            4 => if n % 4 == 2 { 0.5 } else { 0.0 },
            5 | 6 => if n % 2 == 0 { 0.25 } else { 0.0 },
            7 => if n % 2 == 0 { 0.75 } else { 0.0 },
            _ => 0.0,
        }
    };
    // Custom color: n amplitudes + n phases after the combos
    let mut custom_amplitude: Vec<f32> = Vec::new();
    let mut custom_phase: Vec<f32> = Vec::new();
    let custom_count = i32_at(d, tail + 28);
    if color == 11 && custom_count > 0 && custom_count <= 4096 && d.len() >= tail + 32 + custom_count as usize * 8 {
        for k in 0..custom_count as usize {
            let a = f32_at(d, tail + 32 + 4 * k);
            let ph = f32_at(d, tail + 32 + 4 * (custom_count as usize + k));
            custom_amplitude.push(if a.is_finite() { a } else { 0.0 });
            custom_phase.push(if ph.is_finite() { ph } else { 0.0 });
        }
    }
    let mut mask_gain = [0.0f64; 12];
    for j in 0..12 {
        let g = p(11 + j as i32).clamp(-2000, 2000) as f64 / 1000.0;
        mask_gain[j] = if g < 0.0 { -1.0 } else { 1.0 } * (11.0f64.powf(g.abs()) - 1.0) / 10.0;
    }
    let detune = p(39).clamp(-2400, 2400);
    let mut stride = 1;
    let mut offset = 1;
    let mut octave_shift = 0;
    if detune == 1200 || detune == 2400 {
        stride = if detune == 1200 { 2 } else { 4 };
    } else if detune == -1200 || detune == -2400 {
        offset = if detune == -1200 { 2 } else { 4 };
        octave_shift = if detune == -1200 { -1 } else { -2 };
    }
    let mut eq_gain = [0.0f64; 6];
    for (b, g) in eq_gain.iter_mut().enumerate() {
        *g = (3.0f64.powf((p(5 + b as i32).clamp(-1024, 1024) + 1024) as f64 / 1024.0) - 1.0) / 2.0;
    }
    let timbre_eq = |ratio: f64| -> f64 {
        let mut sum = 0.0;
        for b in 0..6 {
            let x = ratio.log2() - b as f64;
            let mut w = ((std::f64::consts::PI * x.clamp(-1.0, 1.0)).cos() + 1.0) / 2.0;
            if (b == 0 && x < 0.0) || (b == 5 && x > 0.0) {
                w = 1.0;
            }
            sum += eq_gain[b] * w;
        }
        sum
    };
    let protection = (11.0f64.powf(p(1).clamp(0, 2048) as f64 / 1024.0) - 1.0) / 10.0;
    const PROTECTION_CURVE: [f64; 4] = [1.0, 0.0831, 0.000625, 2e-7];
    let half_series = detune == 0 && (p(3) > 0 || p(4) > 0);
    if half_series {
        stride = 2;
        offset = 2;
        octave_shift = -1;
    }
    for k in 1..=SPECTRUM_SIZE as i32 {
        let index = offset + (k - 1) * stride;
        if index > SPECTRUM_SIZE as i32 {
            break;
        }
        let (mut amplitude, phase) = if color == 11 {
            if k as usize <= custom_amplitude.len() {
                (custom_amplitude[k as usize - 1] as f64, custom_phase[k as usize - 1])
            } else {
                (0.0, 0.0)
            }
        } else {
            (color_amplitude(k as f64), color_phase(k) as f32)
        };
        let mask_factor = mask_gain[(k as usize - 1) % 12] * mask + (1.0 - mask);
        amplitude *= timbre_eq(k as f64);
        amplitude *= if k <= 4 {
            mask_factor + (1.0 - mask_factor) * PROTECTION_CURVE[k as usize - 1] * protection
        } else {
            mask_factor
        };
        s.spectrum[index as usize - 1] = amplitude as f32;
        s.spectrum_phase[index as usize - 1] = phase;
    }

    let voices = p(65).clamp(1, 9);
    let wave = Waveform::Spectral;
    s.osc = [SynthOscillator { wave, octave: octave_shift, detune: 0.0, level: 1.0, ..Default::default() }, SynthOscillator::default(), SynthOscillator::default()];

    if voices >= 2 {
        let spread = (41.0f64.powf(p(67).clamp(0, 256) as f64 / 256.0) - 1.0).max(5.0) * 1.875;
        let pan = p(66).clamp(0, 128) as f32 / 128.0;
        s.osc[0].level = 1.0 / 3.0;
        s.osc[1] = SynthOscillator { wave, octave: octave_shift, detune: spread.min(100.0) as f32, level: 1.0 / 3.0, semitones: 0, pan };
        s.osc[2] = SynthOscillator { wave, octave: octave_shift, detune: -(spread.min(100.0) as f32), level: 1.0 / 3.0, semitones: 0, pan: -pan };
    }
    let a1 = if color == 11 { custom_amplitude.first().copied().unwrap_or(0.0) as f64 } else { color_amplitude(1.0) };
    let sub1 = p(2).clamp(0, 2048) as f64 / 1024.0 * a1 * eq_gain[0];
    if half_series {
        s.spectrum[0] = sub1.clamp(0.0, 64.0) as f32;
        s.spectrum[2] = (p(3).clamp(0, 2048) as f64 / 1024.0 * color_amplitude(1.5) * (0.3681 * eq_gain[0] + 0.6319 * eq_gain[1])).clamp(0.0, 64.0) as f32;
        s.spectrum[4] = (p(4).clamp(0, 2048) as f64 / 1024.0 * color_amplitude(2.5) * (0.7654 * eq_gain[1] + 0.2346 * eq_gain[2])).clamp(0.0, 64.0) as f32;
        s.spectrum_phase[0] = 0.0;
        s.spectrum_phase[2] = 0.0;
        s.spectrum_phase[4] = 0.0;
    } else if voices < 2 && p(2) > 0 {
        s.osc[2] = SynthOscillator {
            wave: Waveform::Sine,
            octave: -1,
            detune: 0.0,
            level: (sub1 * 2.0 / std::f64::consts::PI).clamp(0.0, 4.0) as f32,
            ..Default::default()
        };
    }

    for o in &mut s.osc {
        transpose(o, p(38).clamp(-2400, 2400) as f64 / 100.0);
    }

    // volume envelope: decay falls to −40 dB (no sustain); 1000 = hold
    s.attack = (0.05 * (101.0f64.powf(x(26).clamp(0.0, 1.0)) - 1.0)).min(5.0) as f32;
    if p(27) >= 1000 {
        s.decay = 0.0;
        s.sustain = 1.0;
    } else {
        s.sustain = 0.0;
        s.decay = (1.5 * (0.11995 * (1001.0f64.powf(x(27).clamp(0.0, 1.0)) - 1.0) + 0.05)).min(10.0) as f32;
    }
    s.release = (1.5 * (0.0249 * (101.0f64.powf(x(28).clamp(0.0, 1.0)) - 1.0) + 0.01)).min(10.0) as f32;

    s.filter_type = match filter_type {
        1 | 5 | 14 | 15 | 16 => 1, // band-pass
        2 | 6 => 3,               // band-reject
        3 | 7 => 2,               // high-pass
        _ => 0,                   // the low-passes
    };
    let band = matches!(filter_type, 1 | 2 | 5 | 6 | 14 | 15 | 16);
    let el = if filter_type == 3 || filter_type == 7 { 0.0 } else { 1.0 };
    let er = if band || filter_type == 3 || filter_type == 7 { 1.0 } else { 0.0 };
    let margin = 2.0 / 3.0 * 2.0f64.powf(0.004 * p(56).clamp(0, 1000) as f64 - 1.0);
    let lo = (440.0 * 2.0f64.powf(-31.0 / 12.0)).log2() - (margin * el - 1.0).max(0.0);
    let hi = 17000.0f64.log2() + (margin * er - 1.0).max(0.0);
    let mut position = lo + p(54).clamp(0, 8192) as f64 / 8192.0 * (hi - lo);
    let key_track = p(57).clamp(-2000, 2000) as f64 / 1000.0;
    position += key_track * (130.81f64 / 128.0).log2();
    s.key_track = key_track as f32;
    s.resonance = (0.9 * x(59) + if p(62) > 0 { 0.1 } else { 0.0 }).clamp(0.0, 1.0) as f32;

    let amount = x(52).clamp(-1.0, 1.0);
    if amount.abs() > 0.01 && p(48) < 1000 {
        let adaptive = p(47) != 0;
        let mut octaves = 0.0;
        if adaptive {
            octaves = if amount > 0.0 { amount * (hi - position) } else { amount * (position - lo) };
        } else {
            octaves = amount * (hi - lo);
            position -= 0.5 * octaves;
        }
        let env_time = |v: f64| 0.12 * (1001.0f64.powf(v.clamp(0.0, 1.0)) - 1.0);
        let holds = p(49) >= 1000;
        s.filter_env = ModEnvelope {
            amount: octaves.clamp(-10.0, 10.0) as f32,
            attack: env_time(x(48)) as f32,
            hold: 0.0,
            decay: if holds { 0.0 } else { env_time(x(49)) as f32 },
            sustain: if holds { 1.0 } else { 0.0 },
            release: s.release,
            shape: 0,
        };
    } else if amount.abs() > 0.01 && p(47) == 0 {
        position -= 0.5 * amount * (hi - lo);
    }

    s.stereo_tremolo = p(25).clamp(0, 1000) as f32 / 1000.0;
    s.vibrato_cents = 0.075 * p(41).clamp(0, 1000) as f32;

    let shape = p(86).clamp(0, 13);
    let speed = p(89).clamp(-8000, 8000).abs();
    if speed > 0 && shape <= 8 {
        let lfo_shape = if shape == 3 || shape == 6 { 1 } else if shape == 2 || shape == 4 || shape == 5 { 2 } else { 0 };
        let period = (64.0 / 2.0f64.powf(speed as f64 / 1000.0)) as f32;
        let attack_beats = (0.05 * (101.0f64.powf(x(88).clamp(0.0, 1.0)) - 1.0) * beats_per_second) as f32;

        if p(42).abs() > 0 {
            let cents = (101.0f64.powf(x(42).abs()) - 1.0) * 12.0 * if p(42) < 0 { -1.0 } else { 1.0 };
            s.lfo[LfoTarget::Pitch as usize] =
                ChannelLfo { amount: (cents / 100.0) as f32, period, sync: true, shape: lfo_shape, delay: 0.0, attack: attack_beats, ..Default::default() };
        }
        if p(58).abs() > 0 {
            let a = (6.0 * x(58)).clamp(-8.0, 8.0);
            position += a / 2.0;
            s.lfo[LfoTarget::Cutoff as usize] =
                ChannelLfo { amount: (a / 2.0) as f32, period, sync: true, shape: lfo_shape, delay: 0.0, attack: attack_beats, ..Default::default() };
        }
        for lfo in &mut s.lfo {
            lfo.global = p(87) > 0;
        }
    }
    s.cutoff = position.exp2().clamp(20.0, 20000.0) as f32;

    s.mono = p(44) != 0;
    s.porta = p(43) != 0;
    s.porta_beats = ((41.0f64.powf(x(45).abs()) - 1.0) / 26.667 * beats_per_second).clamp(0.0, 8.0) as f32;

    let master = 0.75 * (3.0f64.powf(x(36).clamp(0.0, 2.0)) - 1.0) / 2.0;
    *gain = (master / 0.75).clamp(0.05, 4.0) as f32;

    *synth = s;
    true
}

pub fn synth_from_fruit_kick(d: &[u8], synth: &mut SynthSettings) -> bool {
    let version = i32_at(d, 0);
    if !(0..=1).contains(&version) || d.len() < 4 + 6 * 4 {
        return false;
    }
    let p = |i: i32| i32_at(d, 4 + 4 * i as usize);
    const FS: f64 = 44100.0;

    let tau = |coefficient: f64| -> f64 {
        if coefficient > 0.0 && coefficient < 1.0 { -1.0 / (FS * coefficient.ln()) } else { 0.002 }
    };
    let pitch_tau = tau(0.9997 - (1001.0f64.powf(1.0 - p(2).clamp(0, 256) as f64 / 256.0) - 1.0) * 9.7e-6);
    let amp_tau = tau(0.99998 - (1001.0f64.powf(1.0 - p(3).clamp(0, 256) as f64 / 256.0) - 1.0) * 4.98e-6);

    let end_cents = p(1).clamp(-1200, 1200) as f64 - 3600.0;
    let sweep = ((p(0).clamp(-2400, 3600) as f64 + 1200.0 - end_cents) / 100.0).clamp(0.0, 48.0);

    let mut s = SynthSettings::default();
    s.osc = [SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: 1.0, ..Default::default() }, SynthOscillator::default(), SynthOscillator::default()];
    let end_hz = 523.25 * 2.0f64.powf(end_cents / 1200.0);
    transpose(&mut s.osc[0], 12.0 * (end_hz / 261.63).log2());
    s.cutoff = 20000.0;
    s.attack = 0.0005;
    s.decay = (6.9 * amp_tau).clamp(0.01, 10.0) as f32;
    s.sustain = 0.0;
    s.release = 0.02;
    s.pitch_env = ModEnvelope {
        amount: sweep as f32,
        attack: 0.0,
        hold: 0.0,
        decay: (4.6 * pitch_tau).clamp(0.005, 2.0) as f32,
        sustain: 0.0,
        release: 0.02,
        shape: 0,
    };
    *synth = s;
    true
}

pub fn synth_from_mini_synth(d: &[u8], bpm: f64, synth: &mut SynthSettings) -> bool {
    // "SSLF" ... "DATA" chunk: "0rev" + 43 floats 0..1
    if d.len() < 16 || &d[0..4] != b"SSLF" {
        return false;
    }
    let mut pos: Option<usize> = None;
    let mut i = 8;
    while i + 8 + 4 + 43 * 4 <= d.len() {
        if &d[i..i + 4] == b"DATA" && &d[i + 8..i + 12] == b"0rev" {
            pos = Some(i + 12);
            break;
        }
        i += 1;
    }
    let Some(pos) = pos else { return false };

    let mut v = [0.0f32; 43];
    for (k, out) in v.iter_mut().enumerate() {
        let f = f32_at(d, pos + 4 * k);
        *out = if f.is_finite() { f.clamp(0.0, 1.0) } else { 0.0 };
    }

    let mut s = SynthSettings::default();
    let kind = (9.0 * v[5]) as i32;
    let kind = kind.clamp(0, 9);
    let m = v[6];
    s.osc = [SynthOscillator { wave: Waveform::Saw, octave: 0, detune: 0.0, level: 1.0, ..Default::default() }, SynthOscillator::default(), SynthOscillator::default()];

    let second = |w: Waveform| -> SynthOscillator {
        let mut osc = SynthOscillator { wave: w, octave: 0, detune: 7.5, level: 0.5, ..Default::default() };
        let semis = (24.0 * m - 12.0) as i32;
        let semis = semis.clamp(-12, 12);
        osc.octave = semis / 12;
        osc.semitones = semis - 12 * osc.octave;
        osc
    };
    match kind {
        1 => {
            s.osc[0].level = 0.5;
            s.osc[1] = second(Waveform::Saw);
        }
        2 => s.osc[0].wave = Waveform::Square,
        3 => {
            s.osc[0] = SynthOscillator { wave: Waveform::Square, octave: 0, detune: 0.0, level: 0.5, ..Default::default() };
            s.osc[1] = second(Waveform::Saw);
        }
        4 => {
            s.osc[0] = SynthOscillator { wave: Waveform::Square, octave: 0, detune: 0.0, level: 0.5, ..Default::default() };
            s.osc[1] = second(Waveform::Square);
        }
        5 => {
            let cents = (100.0f64).min(1200.0 * (1.0 + 0.05 * m.max(0.1) as f64).log2()) as f32;
            s.osc[0].level = 1.0 / 3.0;
            s.osc[1].level = 1.0 / 3.0;
            s.osc[2].level = 1.0 / 3.0;
            s.osc[1] = SynthOscillator { wave: Waveform::Saw, octave: 0, detune: cents, level: 1.0 / 3.0, ..Default::default() };
            s.osc[2] = SynthOscillator { wave: Waveform::Saw, octave: 0, detune: -cents, level: 1.0 / 3.0, ..Default::default() };
        }
        8 | 9 => {
            s.osc[0] = SynthOscillator { wave: Waveform::Saw, octave: 0, detune: 0.0, level: 0.4, ..Default::default() };
            s.osc[1] = SynthOscillator { wave: Waveform::Saw, octave: if kind == 8 { -1 } else { 0 }, detune: 0.0, level: 0.3, semitones: if kind == 8 { 0 } else { 7 }, ..Default::default() };
            s.osc[2] = SynthOscillator { wave: Waveform::Saw, octave: 1, detune: 0.0, level: 0.3, ..Default::default() };
        }
        _ => {}
    }

    if v[7] > 0.01 && s.osc[2].level == 0.0 {
        s.osc[2] = SynthOscillator { wave: Waveform::Noise, octave: 0, detune: 0.0, level: (v[7] * v[7]).min(1.0), ..Default::default() };
    }

    let trans = ((v[1] - 0.5) * 24.0) as i32;
    for osc in &mut s.osc {
        osc.semitones = (osc.semitones + trans).clamp(-11, 11);
    }

    s.cutoff = 2.0f64.powf(4.0 + 10.3 * v[8] as f64).clamp(20.0, 20000.0) as f32;
    s.resonance = (0.99 * v[9]).clamp(0.0, 1.0);

    let k = |p: f32| 0.95 * p + 0.05;
    let attack = |p: f32| if p < 0.001 { 0.0005 } else { 0.288 * 500.0 * k(p).powi(4) as f64 / 0.0002 / 44100.0 };
    let tau = |p: f32| 50.0 * k(p).powi(4) as f64 / 0.0002 / 44100.0;
    s.attack = attack(v[21]).min(5.0) as f32;
    s.sustain = v[23];
    s.decay = (6.9 * tau(v[22])).min(10.0) as f32;
    s.release = (6.9 * tau(0.95 * v[24] + 0.05) / 10.0).min(10.0) as f32;

    let env_amount = 10.0 * (2.0 * v[16] - 1.0);
    if env_amount.abs() > 0.05 {
        s.filter_env = ModEnvelope {
            amount: env_amount,
            attack: attack(v[12]).min(5.0) as f32,
            hold: 0.0,
            decay: (4.6 * tau(v[13])).min(10.0) as f32,
            sustain: v[14],
            release: (4.6 * tau(v[15])).min(10.0) as f32,
            shape: 0,
        };
    }

    const LFO_BEATS: [f32; 12] = [0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0, 64.0, 128.0, 256.0];
    let a = 2.0 * v[20] - 1.0;
    let amount = if a < 0.0 { -a * a } else { a * a };
    let dest = (2.0 * v[18]) as i32;
    let dest = dest.clamp(0, 2);
    if amount.abs() > 1e-4 && dest < 2 {
        let raw_shape = (2.0 * v[17]) as i32;
        let shape = if raw_shape.clamp(0, 2) == 0 { 0 } else if raw_shape.clamp(0, 2) == 1 { 1 } else { 2 };
        let period = LFO_BEATS[((11.0 * v[19]) as usize).min(11)];
        if dest == 0 {
            s.lfo[LfoTarget::Cutoff as usize] = ChannelLfo { amount: 4.0 * amount, period, sync: true, shape, delay: 0.0, attack: 0.0, global: true, ..Default::default() };
        } else {
            s.lfo[LfoTarget::Pitch as usize] = ChannelLfo { amount: 12.0 * amount, period, sync: true, shape, delay: 0.0, attack: 0.0, global: true, ..Default::default() };
        }
    }

    let voices = (2.0 * v[0]) as i32;
    let voices = voices.clamp(0, 2);
    s.mono = voices >= 1;
    s.porta = voices == 2 || v[2] > 0.01;
    s.porta_beats = (v[2] * 0.5 * bpm.max(1.0) as f32 / 60.0).clamp(0.01, 2.0);
    *synth = s;
    true
}

pub fn synth_from_dx10(d: &[u8], synth: &mut SynthSettings) -> bool {
    let version = i32_at(d, 0);
    if !(1..=2).contains(&version) || d.len() < 4 + 22 * 4 {
        return false;
    }
    let p = |i: i32| i32_at(d, 4 + 4 * i as usize).clamp(0, 65536) as f64 / 65536.0;
    let octave = i32_at(d, 4 + 4 * 21).clamp(-3, 3);

    let ratio = |coarse: i32, fine: i32| -> f64 {
        let mut r = (40.1 * p(coarse) * p(coarse)).floor();
        let f = p(fine);
        if f < 0.5 {
            r += 0.2 * f * f;
        } else {
            let step = (8.9 * f).round() as i32;
            r += match step {
                4 => 0.25,
                5 => 1.0 / 3.0,
                6 => 0.5,
                7 => 2.0 / 3.0,
                s if s >= 8 => 0.75,
                _ => 0.0,
            };
        }
        r.max(0.125)
    };
    let r = ratio(3, 4);
    let index = p(5);

    let mut s = SynthSettings::default();
    s.osc = [SynthOscillator { wave: Waveform::Sine, octave: octave.clamp(-3, 3), detune: 0.0, level: 1.0, ..Default::default() }, SynthOscillator::default(), SynthOscillator::default()];
    let modulator_semis = 12.0 * octave as f64 + 12.0 * (r / 2.0).log2();
    let set_modulator_pitch = |o: &mut SynthOscillator| {
        o.octave = 0;
        o.semitones = 0;
        transpose(o, modulator_semis);
        o.detune = ((modulator_semis - modulator_semis.round()) * 100.0).clamp(-50.0, 50.0) as f32;
    };

    if index > 0.01 {
        s.osc[2] = SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: 1.0, ..Default::default() };
        set_modulator_pitch(&mut s.osc[2]);
        s.fm = (11.0 * index * index / (r * 2.0f64.powf(octave as f64))).min(16.0) as f32;
        let sustain = p(7) * p(7) / (index * index).max(1e-6);
        if sustain < 0.98 {
            s.fm_decay = (6.9 * (7.0 * p(6) - 6.0).exp()).min(20.0) as f32;
            s.fm_sustain = sustain.clamp(0.0, 1.0) as f32;
        }
    }

    let thru = 0.25 * p(12) * p(12);
    if thru > 0.01 {
        s.osc[1] = SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: (thru * 2.0).min(0.5) as f32, ..Default::default() };
        set_modulator_pitch(&mut s.osc[1]);
    }

    s.attack = (3.0 * (8.0 * p(0) - 8.0).exp()).min(5.0) as f32;
    if p(1) > 0.98 {
        s.decay = 0.0;
        s.sustain = 1.0;
    } else {
        s.decay = (6.9 * (8.0 * p(1) - 5.0).exp()).min(10.0) as f32;
        s.sustain = 0.0;
    }
    s.release = (6.9 * (5.0 * p(2) - 5.0).exp()).min(10.0) as f32;
    s.cutoff = 20000.0;

    if p(10) > 0.01 {
        s.lfo[LfoTarget::Pitch as usize] = ChannelLfo {
            amount: (0.3 * p(10)) as f32,
            period: (1.0 / (25.0 * p(13) * p(13)).max(0.1)) as f32,
            sync: false,
            shape: 0,
            delay: 0.0,
            attack: 0.0,
            ..Default::default()
        };
    }

    *synth = s;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harmless_reads_a_state() {
        // version 12, 100 parameters, the 7 combo words
        let mut d = 12i32.to_le_bytes().to_vec();
        d.extend(std::iter::repeat(0i32).take(100).flat_map(|v| v.to_le_bytes()));
        d.extend(std::iter::repeat(0i32).take(7).flat_map(|v| v.to_le_bytes()));
        let mut s = SynthSettings::default();
        let mut gain = 0.0;
        assert!(synth_from_harmless(&d, 120.0, &mut s, &mut gain));
        assert!(gain > 0.0);
        assert_eq!(s.osc[0].wave, Waveform::Spectral);
        assert_eq!(s.spectrum[0], 1.0);
    }

    #[test]
    fn harmless_rejects_unknown_version() {
        let mut s = SynthSettings::default();
        let mut gain = 0.0;
        assert!(!synth_from_harmless(&0i32.to_le_bytes(), 120.0, &mut s, &mut gain));
    }

    #[test]
    fn fruit_kick_sets_pitch_envelope() {
        let mut d = 1i32.to_le_bytes().to_vec();
        d.extend(std::iter::repeat(0i32).take(6).flat_map(|v| v.to_le_bytes()));
        let mut s = SynthSettings::default();
        assert!(synth_from_fruit_kick(&d, &mut s));
        assert!(s.pitch_env.amount > 0.0);
        assert_eq!(s.sustain, 0.0);
    }

    #[test]
    fn mini_synth_finds_the_data_chunk() {
        let mut d = b"SSLF".to_vec();
        d.extend_from_slice(&[0, 0, 0, 0]);
        d.extend_from_slice(b"DATA");
        d.extend_from_slice(&[0, 0, 0, 0]);
        d.extend_from_slice(b"0rev");
        let mut v = [0.0f32; 43];
        v[5] = 0.0; // saw
        v[8] = 0.5;
        for f in v {
            d.extend_from_slice(&f.to_le_bytes());
        }
        let mut s = SynthSettings::default();
        assert!(synth_from_mini_synth(&d, 120.0, &mut s));
        assert_eq!(s.osc[0].wave, Waveform::Saw);
    }

    #[test]
    fn love_philter_map_and_rejects() {
        let empty = LovePhilterMap::default();
        assert_eq!(love_philter_map_at(&empty, 0.3), 1.0);
        let map = LovePhilterMap { points: vec![(0.25, 0.0), (0.5, 1.0), (0.25, 0.5)] };
        assert_eq!(love_philter_map_at(&map, 0.0), 0.0);
        assert!((love_philter_map_at(&map, 0.5) - 0.5).abs() < 1e-9);
        assert_eq!(love_philter_map_at(&map, 0.9), 0.7);
        assert_eq!(parse_love_philter(&[]), None);
        assert_eq!(parse_love_philter(&[1, 0, 0, 0, 0, 0, 0, 0]), None); // version 1, no zlib body
        let mut bad = 13u32.to_le_bytes().to_vec();
        bad.extend_from_slice(&[0; 8]);
        assert_eq!(parse_love_philter(&bad), None); // version out of range
    }

    #[test]
    fn dx10_makes_a_modulator() {
        let mut d = 2i32.to_le_bytes().to_vec();
        let mut p = [0i32; 22];
        p[3] = 65536; // coarse ratio
        p[5] = 65536; // FM index
        for v in p {
            d.extend_from_slice(&v.to_le_bytes());
        }
        let mut s = SynthSettings::default();
        assert!(synth_from_dx10(&d, &mut s));
        assert!(s.fm > 0.0);
        assert_eq!(s.osc[2].wave, Waveform::Sine);
    }

    // Derived from FlSynths.cpp: the version/count boundary and short-state rejects; extreme
    // fields stay finite.
    #[test]
    fn synth_state_edges_reject_and_clamp() {
        // Harmless: versions below 9 read 99 parameters, 9 and up 100, plus the 7 combo words.
        for version in [4i32, 8, 9, 12] {
            let count = if version < 9 { 99 } else { 100 };
            let mut d = version.to_le_bytes().to_vec();
            for _ in 0..count + 7 {
                d.extend_from_slice(&0i32.to_le_bytes());
            }
            let mut s = SynthSettings::default();
            let mut g = 0.0;
            assert!(synth_from_harmless(&d, 120.0, &mut s, &mut g), "harmless v{version}");
            assert!(!synth_from_harmless(&d[..d.len() - 1], 120.0, &mut s, &mut g));
        }

        let mut s = SynthSettings::default();
        assert!(!synth_from_fruit_kick(&2i32.to_le_bytes(), &mut s)); // only versions 0…1
        assert!(!synth_from_fruit_kick(&[0u8; 27], &mut s));
        let mut d = 1i32.to_le_bytes().to_vec();
        for _ in 0..6 {
            d.extend_from_slice(&i32::MAX.to_le_bytes());
        }
        assert!(synth_from_fruit_kick(&d, &mut s));
        assert!(s.decay.is_finite() && s.pitch_env.decay.is_finite() && s.pitch_env.amount.is_finite());

        assert!(!synth_from_dx10(&0i32.to_le_bytes(), &mut s)); // only versions 1…2
        assert!(!synth_from_dx10(&[0u8; 4 + 22 * 4 - 1], &mut s));
    }
}

// --------------------------------------------------------------------------------------------- Love Philter

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LovePhilterMap {
    pub points: Vec<(f64, f64)>, // (Δx, y)
}

#[derive(Clone, Debug, PartialEq)]
pub struct LovePhilterPoint {
    pub dt: f64,
    pub y: f64,
    pub tension: f32,
    pub curve: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LovePhilterPattern {
    pub on: bool,
    pub tempo: bool,
    pub points: Vec<LovePhilterPoint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LovePhilterLfo {
    pub on: bool,
    pub tempo: bool,
    pub frozen: bool,
    pub amplitude: f32,
    pub speed: i32,
    pub tension: i32,
    pub skew: i32,
    pub width: i32,
    pub phase: u32,
}

impl Default for LovePhilterLfo {
    fn default() -> Self {
        Self { on: false, tempo: false, frozen: false, amplitude: 0.5, speed: 0, tension: 0, skew: 0, width: 0, phase: 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LovePhilterArticulator {
    pub base: f32,
    pub env_depth: f32,
    pub lfo_depth: f32,
    pub map_x: LovePhilterMap,
    pub map_y: LovePhilterMap,
    pub pattern: LovePhilterPattern,
    pub lfo: LovePhilterLfo,
}

impl Default for LovePhilterArticulator {
    fn default() -> Self {
        Self {
            base: 1.0,
            env_depth: 0.0,
            lfo_depth: 0.0,
            map_x: LovePhilterMap::default(),
            map_y: LovePhilterMap::default(),
            pattern: LovePhilterPattern::default(),
            lfo: LovePhilterLfo::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LovePhilterUnit {
    pub params: [i32; 12],
    pub mode: i32,
    pub kind: i32,
    pub alt: bool,
    pub enabled: bool,
    pub waveshaper: bool,
    pub articulators: [LovePhilterArticulator; 8],
}

#[derive(Clone, Debug, PartialEq)]
pub struct LovePhilterState {
    pub version: i32,
    pub globals: [i32; 6],
    pub mod_x: i32,
    pub mod_y: i32,
    pub solo_unit: i32, // −1 = none
    pub units: [LovePhilterUnit; 8],
}

impl Default for LovePhilterState {
    fn default() -> Self {
        Self {
            version: 0,
            globals: [0; 6],
            mod_x: 512,
            mod_y: 512,
            solo_unit: -1,
            units: std::array::from_fn(|_| LovePhilterUnit::default()),
        }
    }
}

struct FlReader<'a> {
    data: &'a [u8],
    pos: usize,
    failed: bool,
}

impl<'a> FlReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, failed: false }
    }
    fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.failed || n > self.data.len() - self.pos {
            self.failed = true;
            return None;
        }
        let p = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(p)
    }
    fn i32(&mut self) -> i32 {
        match self.raw(4) {
            Some(p) => i32::from_le_bytes(p.try_into().unwrap()),
            None => 0,
        }
    }
    fn u8(&mut self) -> u8 {
        match self.raw(1) {
            Some(p) => p[0],
            None => 0,
        }
    }
    fn f32(&mut self) -> f32 {
        f32::from_bits(self.i32() as u32)
    }
    fn f64(&mut self) -> f64 {
        match self.raw(8) {
            Some(p) => f64::from_le_bytes(p.try_into().unwrap()),
            None => 0.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct FlEnvelope {
    points: Vec<(f64, f64)>,
    tensions: Vec<f32>,
    curves: Vec<i32>,
    flags: i32,
    on: bool,
    sustain: i32,
    decay: i32,
}

fn read_fl_envelope(r: &mut FlReader, e: &mut FlEnvelope) -> bool {
    let kind = r.i32();
    let version = r.i32();
    let n = r.i32();
    if r.failed || !(0..=5000).contains(&n) || !(0..=3).contains(&version) {
        return false;
    }
    e.points.clear();
    e.tensions.clear();
    e.curves.clear();
    for _ in 0..n {
        let (x, y);
        let mut tension = 0.0f32;
        let mut curve = 0i32;
        if version < 2 {
            x = if kind == 6 { r.f64() } else { r.f32() as f64 };
            y = r.f32() as f64;
            if r.raw(if version < 1 { 4 } else { 8 }).is_none() {
                return false;
            }
        } else {
            x = r.f64();
            y = r.f64();
            tension = r.f32();
            curve = r.u8() as i32;
            if r.raw(3).is_none() {
                return false;
            }
        }
        e.tensions.push(if tension.is_finite() { tension.clamp(-1.0, 1.0) } else { 0.0 });
        e.curves.push(curve);
        if r.failed {
            return false;
        }
        e.points.push((
            if x.is_finite() { x.clamp(0.0, 1000.0) } else { 0.0 },
            if y.is_finite() { y.clamp(0.0, 1.0) } else { 0.0 },
        ));
    }
    e.flags = r.i32();
    e.on = r.i32() != 0;
    e.decay = r.i32();
    r.i32(); // loop start
    e.sustain = r.i32();
    !r.failed
}

pub fn parse_love_philter(blob: &[u8]) -> Option<LovePhilterState> {
    if blob.len() < 8 {
        return None;
    }
    let mut version = u32::from_le_bytes(blob[0..4].try_into().unwrap());
    if version > 0xffff {
        version >>= 16;
    }
    if !(1..=12).contains(&version) {
        return None;
    }
    let body = lynx_formats::inflate::inflate_zlib(&blob[4..], false, 8 << 20)?;

    let mut out = LovePhilterState::default();
    out.version = version as i32;
    let v = out.version;
    let mut r = FlReader::new(&body);
    for g in &mut out.globals {
        *g = r.i32();
    }
    let globals2 = if v >= 11 { 0x21 } else if v == 10 { 0x20 } else { 0x1F };
    if let Some(g2) = r.raw(globals2) {
        out.mod_x = i32::from_le_bytes(g2[0..4].try_into().unwrap());
        out.mod_y = i32::from_le_bytes(g2[4..8].try_into().unwrap());
        let solo = i32::from_le_bytes(g2[16..20].try_into().unwrap());
        out.solo_unit = if (0..8).contains(&solo) { solo } else { -1 };
    }
    if v >= 2 {
        r.u8();
        r.i32();
    }
    if v < 6 {
        let n = r.i32();
        if n < 0 {
            return None;
        }
        r.raw(n as usize);
    } else {
        let mut n = r.u8() as usize;
        if n == 255 {
            let big = r.i32();
            if big < 0 {
                return None;
            }
            n = big as usize;
        }
        r.raw(2 * n);
    }

    let mut e = FlEnvelope::default();
    for unit in &mut out.units {
        for p in &mut unit.params {
            *p = r.i32();
        }
        unit.mode = r.i32();
        unit.kind = r.i32();
        unit.alt = r.u8() != 0;
        unit.enabled = r.u8() != 0;
        unit.waveshaper = r.u8() != 0;
        if !read_fl_envelope(&mut r, &mut e) {
            return None; // waveshaper curve
        }
        r.u8();
        for a in &mut unit.articulators {
            r.i32(); // version
            a.base = r.f32();
            a.env_depth = r.f32();
            a.lfo_depth = r.f32();
            // only the envelope of the selected pattern (global 5, PatNum 1…10) plays
            let pat_num = out.globals[5].clamp(1, 10) - 1;
            for pattern in 0..10 {
                if !read_fl_envelope(&mut r, &mut e) {
                    return None;
                }
                if pattern == pat_num && e.on {
                    a.pattern.on = true;
                    a.pattern.tempo = (e.flags & 1) != 0;
                    for k in 0..e.points.len() {
                        a.pattern.points.push(LovePhilterPoint {
                            dt: e.points[k].0,
                            y: e.points[k].1,
                            tension: e.tensions[k],
                            curve: e.curves[k],
                        });
                    }
                }
                r.raw(16);
            }
            let lfo_version_at = r.pos + 4;
            if !read_fl_envelope(&mut r, &mut e) {
                return None;
            }
            let lfo_version = if lfo_version_at + 4 <= body.len() {
                i32::from_le_bytes(body[lfo_version_at..lfo_version_at + 4].try_into().unwrap())
            } else {
                0
            };
            if e.on {
                a.lfo.on = true;
                a.lfo.tempo = (e.flags & 1) != 0;
                a.lfo.frozen = (e.flags & 8) != 0;
                a.lfo.amplitude = if e.points.is_empty() { 0.5 } else { (e.points[0].1 - 0.5) as f32 };
            }
            let knobs_at = r.pos;
            r.raw(if lfo_version >= 3 { 20 } else { 16 });
            if !r.failed && e.on {
                let span = if lfo_version >= 3 { 20 } else { 16 };
                let mut k = [0i32; 5];
                if knobs_at + span <= body.len() {
                    for (j, kj) in k.iter_mut().enumerate() {
                        *kj = i32::from_le_bytes(body[knobs_at + 4 * j..knobs_at + 4 * j + 4].try_into().unwrap());
                    }
                }
                a.lfo.speed = k[0];
                a.lfo.tension = k[1];
                a.lfo.skew = k[2];
                a.lfo.width = k[3];
                a.lfo.phase = k[4] as u32;
            }
            for m in 0..3 {
                if !read_fl_envelope(&mut r, &mut e) {
                    return None;
                }
                if m == 0 {
                    a.map_x.points = e.points.clone();
                } else if m == 1 {
                    a.map_y.points = e.points.clone();
                }
            }
        }
        if r.failed {
            return None;
        }
    }
    if v >= 12 {
        r.u8();
    }
    if r.failed || r.pos != body.len() {
        return None;
    }
    Some(out)
}

pub fn love_philter_map_at(map: &LovePhilterMap, x: f64) -> f64 {
    if map.points.is_empty() {
        return 1.0;
    }
    let mut t = 0.0;
    let mut prev_t = 0.0;
    let mut prev_y = map.points[0].1;
    for (i, &(dx, y)) in map.points.iter().enumerate() {
        t += dx;
        if x < t {
            return if i == 0 { y } else { prev_y + (y - prev_y) * (x - prev_t) / (t - prev_t).max(1e-12) };
        }
        prev_t = t;
        prev_y = y;
    }
    prev_y
}

// ------------------------------------------------------------------- FLEX, BooBass, Drumpad (FlGenerators.cpp)

// FLEX: pack and preset names, from the plugin state.
pub fn flex_preset_name(state: &[u8]) -> Option<(String, String)> {
    if state.len() < 0x411 + 1024 || i32_at(state, 0) as u32 != 1 {
        return None;
    }
    let text = |offset: usize| -> String {
        let end = state[offset..].iter().position(|&b| b == 0).unwrap_or(1024.min(state.len() - offset));
        String::from_utf8_lossy(&state[offset..offset + end]).into_owned()
    };
    let pack = text(0x10);
    let preset = text(0x411);
    if preset.is_empty() && pack.is_empty() {
        return None;
    }
    Some((pack, preset))
}

// BooBass: saw + low sine, cutoff from Treble.
pub fn synth_from_boo_bass(state: &[u8], synth: &mut SynthSettings) -> bool {
    if state.len() < 16 || i32_at(state, 0) as u32 != 1 {
        return false;
    }
    let knob = |i: usize| (i32_at(state, 4 + 4 * i).clamp(0, 65535) as f64) / 65535.0;
    let (bass, mid, treble) = (knob(0), knob(1), knob(2));
    let band = |x: f64, range: f64, top: f64| -> f32 {
        if x < 0.1 {
            0.0
        } else {
            10.0f64.powf((range * x - range + top) / 20.0) as f32
        }
    };
    let mut s = SynthSettings::default();
    s.osc = [
        SynthOscillator { wave: Waveform::Saw, octave: -1, detune: 0.0, level: 1.0, ..Default::default() },
        SynthOscillator::default(),
        SynthOscillator::default(),
    ];
    s.cutoff = 20000.0;
    s.band_gain = [band(bass, 12.0, 0.0), band(mid, 10.0, 0.0), band(treble, 12.0, 3.0)];
    s.attack = 0.002;
    s.decay = 0.6;
    s.sustain = 0.5;
    s.release = 0.08;
    *synth = s;
    true
}

// Drumpad: patch name ("War Drum Lo 01").
pub fn drumpad_patch_name(state: &[u8]) -> Option<String> {
    if state.len() < 0x40 || &state[0..4] != b"SSLF" || &state[8..12] != b"3PMD" {
        return None;
    }
    let end = state[12..].iter().position(|&b| b == 0).unwrap_or(0x30).min(0x30);
    let name = String::from_utf8_lossy(&state[12..12 + end]).into_owned();
    if name.is_empty() { None } else { Some(name) }
}

// Drumpad: the 38 state parameters.
pub fn drumpad_params(state: &[u8]) -> Option<[f32; 38]> {
    if state.len() < 140 + 38 * 4 || &state[0..4] != b"SSLF" || &state[8..12] != b"3PMD" {
        return None;
    }
    let mut p = [0.0f32; 38];
    for (i, v) in p.iter_mut().enumerate() {
        let f = f32_at(state, 140 + 4 * i);
        if !f.is_finite() {
            return None;
        }
        *v = f;
    }
    Some(p)
}

// A generic drum by patch name (kicks/snares/hi-hats use LYNX's drum instruments).
pub fn drum_tone_for_name(patch_name: &str) -> SynthSettings {
    let name = patch_name.to_lowercase();
    let has = |w: &str| name.contains(w);
    let mut s = SynthSettings::default();
    s.osc = [
        SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: 1.0, ..Default::default() },
        SynthOscillator { wave: Waveform::Noise, octave: 0, detune: 0.0, level: 0.12, ..Default::default() },
        SynthOscillator::default(),
    ];
    s.attack = 0.0;
    s.decay = 0.3;
    s.sustain = 0.0;
    s.release = 0.1;
    s.cutoff = 6000.0;
    s.pitch_env = ModEnvelope { amount: 5.0, attack: 0.0, hold: 0.0, decay: 0.06, sustain: 0.0, release: 0.05, shape: 0 };
    if has("war") || has("taiko") || has("lo") || has("floor") {
        s.osc[0].octave = -1;
        s.decay = 0.6;
    }
    if has("bongo") || has("hi ") {
        s.osc[0].octave = 1;
        s.decay = 0.15;
    }
    if has("conga") {
        s.decay = 0.25;
    }
    if has("wood") || has("block") || has("clave") || has("rim") {
        s.osc[0] = SynthOscillator { wave: Waveform::Triangle, octave: 1, detune: 0.0, level: 1.0, ..Default::default() };
        s.osc[1].level = 0.05;
        s.decay = 0.06;
        s.pitch_env.amount = 2.0;
    }
    s
}

// FL drum sample paths that replace a DrumSynth Live sound, in order of preference.
pub fn drum_sample_candidates(sound_name: &str) -> Vec<String> {
    let name = sound_name.to_lowercase();
    let is909 = name.contains("909");
    let (first, second) = if is909 { ("909", "808") } else { ("808", "909") };
    let root = "%FLStudioData%\\Patches\\Packs\\Drums\\";
    let has = |w: &str| name.contains(w);
    let mut out = Vec::new();
    let mut both = |folder: &str, rest909: &str, rest808: &str| {
        for kit in [first, second] {
            out.push(format!("{root}{folder}\\{kit} {}.wav", if kit == "909" { rest909 } else { rest808 }));
        }
    };
    if has("kick") {
        both("Kicks", "Kick", "Kick");
    } else if has("snare") {
        both("Snares", "Snare", "Snare");
    } else if has("rim") {
        both("Snares", "Rim", "Rim");
    } else if has("clap") {
        out.push(format!("{root}Percussion\\909 Clap.wav"));
        out.push("%FLStudioData%\\Patches\\Packs\\Legacy\\Drums\\Dance\\Basic 808 Clap.wav".to_string());
    } else if has("hat o") {
        both("Hats", "OH", "OH");
    } else if has("hat") {
        both("Hats", "CH 1", "CH");
    } else if has("ride") {
        out.push(format!("{root}Cymbals\\909 Ride.wav"));
    } else if has("crash") {
        both("Cymbals", "Crash", "Crash");
    } else if has("tom") {
        both("Toms", "Tom", "Tom");
    } else if has("cowbell") {
        out.push(format!("{root}Percussion\\808 Cowbell.wav"));
    } else if has("clave") {
        both("Percussion", "Clav", "Clav");
    } else if has("bongo") || has("conga") {
        out.push(format!("{root}Percussion\\808 Conga.wav"));
    } else if has("maracas") {
        out.push(format!("{root}Hats\\808 CH.wav"));
    }
    out
}
