//! FL generator -> SynthSettings converters from `src/core/FlGenerators.cpp`:
//! GMS, Ogun/Autogun, Sakura, Kepler, PoiZone, BassDrum, Toxic Biohazard, Morphine,
//! plus DrumSynth Live sound name. (FLEX / BooBass / Drumpad live in `flsynths`.)

use lynx_core::song::channel::SynthSettings;
use lynx_core::song::values::{ChannelLfo, LfoTarget, ModEnvelope, SynthOscillator, Waveform};

const PI: f64 = 3.141592653589793;

fn u32_at(d: &[u8], o: usize) -> u32 {
    if o + 4 <= d.len() { u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) } else { 0 }
}
fn i32_at(d: &[u8], o: usize) -> i32 {
    u32_at(d, o) as i32
}
fn f32_at(d: &[u8], o: usize) -> f32 {
    f32::from_bits(u32_at(d, o))
}
fn f64_at(d: &[u8], o: usize) -> f64 {
    if o + 8 <= d.len() { f64::from_le_bytes(d[o..o + 8].try_into().unwrap()) } else { 0.0 }
}
fn clamp01_f32s(v: &mut [f32]) {
    for x in v.iter_mut() {
        *x = if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
    }
}

pub fn set_pitch(osc: &mut SynthOscillator, semitones_in: f64) {
    let mut semitones = if semitones_in.is_finite() { semitones_in } else { 0.0 };
    while semitones < -47.0 {
        semitones += 12.0;
    }
    while semitones > 47.0 {
        semitones -= 12.0;
    }
    let whole = semitones.round() as i32;
    osc.octave = (whole / 12).clamp(-3, 3);
    osc.semitones = (whole - osc.octave * 12).clamp(-11, 11);
    osc.detune = ((semitones - whole as f64) * 100.0 + osc.detune as f64).clamp(-100.0, 100.0) as f32;
}

fn truncf32(x: f32) -> i32 {
    x as i32
}

// ---------------------------------------------------------------- GMS
fn gms_wave(path: &str) -> (Waveform, bool) {
    let base = path.rsplit(|c| c == '\\' || c == '/').next().unwrap_or(path);
    let name = match base.rfind('.') {
        Some(i) => &base[..i],
        None => base,
    }
    .to_lowercase();
    let octave_up = matches!(name.as_str(), "digital" | "double spike" | "devils horn" | "liquid");
    let w = if name.is_empty() || name == "sine" || name == "keys" {
        Waveform::Sine
    } else if matches!(name.as_str(), "triangle" | "smooth sub" | "rhodes" | "string") {
        Waveform::Triangle
    } else if name.starts_with("square") || name == "digital" {
        Waveform::Square
    } else {
        Waveform::Saw
    };
    (w, octave_up)
}

fn gms_cutoff_hz(u: f64) -> f64 {
    let g = 0.0005 * 2.0f64.powf(9.7734 * u.clamp(0.0, 0.999));
    (-(1.0 - g).ln() * 4.0 * 44100.0 / (2.0 * PI)).clamp(20.0, 20000.0)
}

pub fn synth_from_gms(state: &[u8], bpm: f64, synth: &mut SynthSettings, gain: &mut f32) -> bool {
    if state.len() < 8 || &state[0..4] != b"SSLF" {
        return false;
    }
    let size = u32_at(state, 4) as usize;
    if size + 8 > state.len() || size < 4 {
        return false;
    }
    let d = &state[8..8 + size];
    let tag = u32_at(d, 0);
    let syn4 = tag == 0x53796E34;
    let syn3 = tag == 0x53796E33;
    if !syn4 && !syn3 {
        return false;
    }
    let params_at = if syn4 { 0xE10 } else { 0xE04 };
    if params_at + 212 * 4 > size {
        return false;
    }
    let mut x = [0.0f32; 212];
    for i in 0..212 {
        x[i] = f32_at(d, params_at + 4 * i);
    }
    let velocity_to_cutoff = x[199] == 1.0;
    for i in 0..212 {
        if !x[i].is_finite() || !(0.0..=1.0).contains(&x[i]) {
            x[i] = if i < 197 {
                if x[i].is_finite() { x[i].clamp(0.0, 1.0) } else { 0.0 }
            } else {
                0.0
            };
        }
    }
    let mut waves = [String::new(), String::new(), String::new()];
    for k in 0..3 {
        let slot = &d[4 + 512 * k..4 + 512 * (k + 1)];
        let end = slot.iter().position(|&b| b == 0).unwrap_or(512);
        waves[k] = String::from_utf8_lossy(&slot[..end]).into_owned();
    }
    let mut s = SynthSettings::default();
    let octave = (truncf32(4.0 * x[44]) - 2).clamp(-2, 2);
    let channel = -truncf32(24.0 - 48.0 * x[2]);
    let mut semis = [0.0f64; 3];
    for k in 0..3 {
        let (wave, up) = gms_wave(&waves[k]);
        s.osc[k].wave = wave;
        semis[k] = 12.0 * octave as f64 + channel as f64 + truncf32(72.0 * x[55 + 2 * k] - 36.0) as f64
            + truncf32(100.0 * x[56 + 2 * k] - 50.0) as f64 / 100.0
            + if up { 12.0 } else { 0.0 };
    }
    let a = x[48] as f64 * x[48] as f64;
    let b = x[49] as f64 * x[49] as f64;
    let n = x[45] as f64 * x[45] as f64;
    let level = [(1.0 - a) * (1.0 - b) * (1.0 - n), a * (1.0 - b) * (1.0 - n), b * (1.0 - n)];
    for k in 0..3 {
        s.osc[k].detune = 0.0;
        set_pitch(&mut s.osc[k], semis[k]);
        s.osc[k].level = level[k].clamp(0.0, 1.0) as f32;
        s.osc[k].pan = 0.0;
    }
    let mod_kind = truncf32(2.0 * x[51]).clamp(0, 2);
    let m = x[50] as f64 * x[50] as f64;
    if m > 0.0 && mod_kind == 2 {
        let osc3 = s.osc[2].clone();
        let mut modulator = s.osc[1].clone();
        modulator.level = (3.0 * m).min(1.0) as f32;
        s.am = true;
        s.osc[1] = osc3;
        s.osc[2] = modulator;
    } else if m > 0.0 && mod_kind == 1 && level[2] < 0.05 {
        let mut modulator = s.osc[1].clone();
        modulator.level = 1.0;
        modulator.pan = 0.0;
        s.fm = (3.75 * m).min(8.0) as f32;
        s.osc[2] = modulator;
        if level[1] < 0.05 {
            s.osc[1].level = 0.0;
        }
    } else if m > 0.0 && mod_kind == 0 {
        s.osc[0].wave = Waveform::Saw;
        set_pitch(&mut s.osc[0], semis[0] + 12.0 * (1.0 + 3.0 * m).log2());
    }
    if n > 0.05 {
        for k in 0..3 {
            if s.osc[k].level < 0.05 && !((s.am || s.fm > 0.0) && k == 2) {
                s.osc[k] = SynthOscillator { wave: Waveform::Noise, octave: 0, semitones: 0, detune: 0.0, level: n.min(1.0) as f32, pan: 0.0 };
                break;
            }
        }
    }
    let voices = 1 + truncf32(15.0 * x[41]);
    if voices >= 2 {
        let spread = (600.0 * (0.4 * x[42] as f64).powi(2)).max(3.0);
        let compensation = 1.0 / (1.0 + 0.15 * (voices - 1) as f64);
        let mut sign = 1.0f32;
        for k in 1..3 {
            if s.osc[k].level < 0.05 && !((s.am || s.fm > 0.0) && k == 2) {
                s.osc[k] = s.osc[0].clone();
                s.osc[k].detune = (s.osc[0].detune + sign * spread as f32).clamp(-100.0, 100.0);
                s.osc[k].pan = sign * x[43];
                sign = -sign;
            }
        }
        for k in 0..3 {
            if !((s.am || s.fm > 0.0) && k == 2) {
                s.osc[k].level = (s.osc[k].level as f64 * compensation * 1.5).clamp(0.0, 1.0) as f32;
            }
        }
    }
    s.attack = (1.265 * (x[4] as f64).powi(3)).min(5.0) as f32;
    let td = 50.0 * (x[5] as f64).powi(4) + 0.001;
    let tr = 25.0 * (0.55 * x[7] as f64 + 0.1).powi(3) + 0.001;
    s.sustain = x[6] * x[6];
    s.decay = if s.sustain >= 0.999 { 0.0 } else { (2.3 * td / 8.82).min(20.0) as f32 };
    s.release = (2.3 * tr / 8.82).clamp(0.003, 10.0) as f32;

    let mut u = x[12] as f64;
    if velocity_to_cutoff {
        u += (2.0 * x[198] as f64 - 1.0) * 0.8;
    }
    u = u.clamp(0.0, 0.999);
    let filter_type = truncf32(2.0 * x[15]).clamp(0, 2);
    s.filter_type = filter_type;
    s.cutoff = gms_cutoff_hz(u) as f32;
    s.resonance = x[13].min(0.95);
    let octaves_from = |du: f64| (gms_cutoff_hz(u + du) / gms_cutoff_hz(u)).log2();

    for k in 0..2 {
        let mut amount = x[16 + k] as f64 * x[16 + k] as f64;
        if x[18 + k] >= 0.5 {
            amount = -amount;
        }
        if amount.abs() < 1e-4 {
            continue;
        }
        let attack = (7.59 * (x[20 + k] as f64).powi(5)).min(10.0);
        let decay = (4.6 * (70.0 * (0.8 * x[22 + k] as f64 + 0.2).powi(5) + 0.001) / 8.82).min(20.0);
        let dest = truncf32(3.0 * x[24 + k]).clamp(0, 3);
        if dest == 0 && s.filter_env.amount == 0.0 {
            s.filter_env = ModEnvelope {
                amount: octaves_from(amount).clamp(-10.0, 10.0) as f32,
                attack: attack as f32,
                hold: 0.0,
                decay: decay as f32,
                sustain: 0.0,
                release: s.release,
                shape: 0,
            };
        } else if dest == 2 && s.pitch_env.amount == 0.0 {
            s.pitch_env = ModEnvelope {
                amount: (24.0 * amount) as f32,
                attack: attack as f32,
                hold: 0.0,
                decay: decay as f32,
                sustain: 0.0,
                release: s.release,
                shape: 0,
            };
        }
    }
    for k in 0..2 {
        let mut amount = x[28 + k] as f64 * x[28 + k] as f64;
        if x[30 + k] >= 0.5 {
            amount = -amount;
        }
        if amount.abs() < 1e-4 {
            continue;
        }
        let mut lfo = ChannelLfo::default();
        let shape = truncf32(3.0 * x[32 + k]).clamp(0, 3);
        lfo.shape = if shape == 0 { 0 } else if shape == 3 { 2 } else { 1 };
        let sync = truncf32(2.0 * x[36 + k]).clamp(0, 2);
        if sync == 0 {
            lfo.period = (1.0 / (25.0 * (1.0 - x[34 + k] as f64).powi(2) + 0.01)) as f32;
        } else {
            const BEATS: [f64; 9] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0];
            lfo.period = (BEATS[truncf32(9.0 * x[34 + k]).clamp(0, 8) as usize] * if sync == 2 { 4.0 } else { 1.0 }) as f32;
            lfo.sync = true;
        }
        lfo.global = x[26 + k] < 0.5;
        if truncf32(3.0 * x[24 + k]).clamp(0, 3) == 3 && x[16 + k] > 0.0 {
            lfo.attack = (7.59 * (x[20 + k] as f64).powi(5)).min(10.0) as f32;
        }
        if lfo.sync && lfo.attack > 0.0 {
            lfo.attack = (lfo.attack as f64 * bpm.max(1.0) / 60.0) as f32;
        }
        match truncf32(3.0 * x[38 + k]).clamp(0, 3) {
            0 => {
                lfo.amount = (octaves_from(amount.abs()) * if amount < 0.0 { -1.0 } else { 1.0 }).clamp(-10.0, 10.0) as f32;
                s.lfo[LfoTarget::Cutoff as usize] = lfo;
            }
            2 => {
                lfo.amount = (12.0 * amount) as f32;
                s.lfo[LfoTarget::Pitch as usize] = lfo;
            }
            3 => {
                lfo.amount = amount.abs() as f32;
                s.lfo[LfoTarget::Volume as usize] = lfo;
            }
            _ => {}
        }
    }
    s.mono = x[40] > 0.0;
    s.porta = x[11] > 0.0;
    if s.porta {
        s.porta_beats = (0.52 * (2.0 * (x[10] as f64).powi(3)) * bpm.max(1.0) / 60.0).clamp(0.01, 8.0) as f32;
    }
    let pan = 2.0 * x[1] - 1.0;
    if pan.abs() > 0.01 {
        for o in &mut s.osc {
            o.pan = (o.pan + pan).clamp(-1.0, 1.0);
        }
    }
    *gain = (10.0f64.powf((80.0 * x[0] as f64 - 60.0) / 20.0) * 10.0f64.powf((50.0 * x[8] as f64 - 25.0) / 20.0)).clamp(0.0, 8.0) as f32;
    *synth = s;
    true
}

// ---------------------------------------------------------------- Ogun
pub fn synth_resonance_for_q(q: f64) -> f32 {
    ((2.0 - 1.0 / q.max(1e-3)) / 1.9).clamp(0.0, 1.0) as f32
}

pub fn ogun_uniform(count: i32, lo: f32, hi: f32, seed: i32) -> Vec<f32> {
    let a: u32 = 69069;
    let c: u32 = 0x3c6ef373;
    let sd = seed as u32;
    let mut e3 = sd.wrapping_mul(a).wrapping_add(c).wrapping_mul(a).wrapping_add(c);
    let mut e2 = sd.wrapping_mul(a).wrapping_add(c);
    let mut e1 = sd;
    let mut l: u32 = 0x436cbae9;
    let mut borrow: i32 = -1;
    let scale = (hi - lo) as f64 * 2.0f64.powi(-32);
    let offset = (lo as f64 + hi as f64) * 0.5;
    let mut out = vec![0.0f32; count.max(0) as usize];
    for o in out.iter_mut() {
        let mut v = e2.wrapping_sub(e3).wrapping_add(borrow as u32) as i32;
        borrow = if v < 0 { -1 } else { 0 };
        if v < 0 {
            v = (v as u32).wrapping_sub(18) as i32;
        }
        e3 = e2;
        e2 = e1;
        e1 = v as u32;
        l = l.wrapping_mul(a).wrapping_add(c);
        *o = (((v as u32).wrapping_add(l) as i32) as f64 * scale + offset) as f32;
    }
    out
}

pub fn ogun_mix(value: i32, k1: u32) -> i32 {
    let a = value as u32;
    let mut u6 = (0u32.wrapping_sub(a).wrapping_sub(k1)) ^ (a << 8);
    let mut u7 = (0x1eefu32.wrapping_sub(a).wrapping_sub(u6)) ^ (u6 >> 13);
    let mut u5 = (a.wrapping_sub(u6).wrapping_sub(u7)) ^ (u7 >> 12);
    u6 = (u6.wrapping_sub(u7).wrapping_sub(u5)) ^ (u5 << 16);
    u7 = (u7.wrapping_sub(u5).wrapping_sub(u6)) ^ (u6 >> 5);
    u5 = (u5.wrapping_sub(u6).wrapping_sub(u7)) ^ (u7 >> 3);
    u6 = (u6.wrapping_sub(u7).wrapping_sub(u5)) ^ (u5 << 10);
    u7 = (u7.wrapping_sub(u5).wrapping_sub(u6)) ^ (u6 >> 15);
    if u6 as i32 == i32::MIN { i32::MAX } else { (u6 as i32).abs() }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OgunPoint {
    pub dx: f64,
    pub y: f64,
    pub tension: f32,
    pub mode: i32,
}

pub fn ogun_envelopes(body: &[u8]) -> Vec<Vec<OgunPoint>> {
    let mut out = Vec::new();
    let mut i = 0x110usize;
    while i + 12 <= body.len() {
        let kind = i32_at(body, i);
        let version = i32_at(body, i + 4);
        let n = i32_at(body, i + 8);
        if (0..64).contains(&kind) && version == 3 && (1..=70000).contains(&n) && i + 12 + n as usize * 24 + 20 <= body.len() {
            let mut env = Vec::with_capacity(n as usize);
            let mut ok = true;
            let mut j = i + 12;
            for _ in 0..n {
                let p = OgunPoint { dx: f64_at(body, j), y: f64_at(body, j + 8), tension: f32_at(body, j + 16), mode: body[j + 20] as i32 };
                ok = p.dx.is_finite() && p.y.is_finite() && (-1e-9..=1e6).contains(&p.dx) && p.y.abs() < 1e6 && p.tension.abs() <= 1.0001;
                if !ok {
                    break;
                }
                env.push(p);
                j += 24;
            }
            if ok {
                out.push(env);
                i = j + 20;
                continue;
            }
        }
        i += 1;
    }
    out
}

pub fn ogun_segment(t: f64, mode: i32, tension: f64) -> f64 {
    let sign = if tension > 0.0 { 1 } else if tension < 0.0 { -1 } else { 0 };
    let count = ((1000001.0f64.powf(1.0 - 0.6 * tension.abs()) - 1.0) * 0.001).round();
    match mode {
        0 => ogun_segment0(t, tension),
        2 => 0.0,
        5 => {
            let c10 = 2.0 * (count + 1.0);
            ((t * c10 - if tension < 0.0 { -0.5 } else { 0.5 }).round() as i64 & 1) as f64
        }
        6 => {
            let c10 = count + 0.5;
            if sign > 0 && count == 0.0 {
                return t;
            }
            if sign < 0 {
                return ((t * c10 + 0.75) * 2.0 * PI).sin() * 0.5 + 0.5;
            }
            let v = t * c10 - 0.5;
            let r = (v - 0.5).round();
            ((v - r) * 2.0 - 1.0).abs()
        }
        7 => {
            let u = if sign > 0 { 1.0 - t } else { t };
            t - ((u * u * u * u * u * u) - u) * tension
        }
        _ => t,
    }
}

fn ogun_segment0(t: f64, tension: f64) -> f64 {
    if tension == 0.0 {
        return t;
    }
    let k = 1000001.0f64.powf(tension.abs()) - 1.0;
    let l = (k + 1.0).ln();
    if tension > 0.0 {
        1.0 - (((1.0 - t) * l).exp() - 1.0) / k
    } else {
        ((t * l).exp() - 1.0) / k
    }
}

pub fn ogun_envelope_at(env: &[OgunPoint], x: f64) -> f64 {
    if env.is_empty() {
        return 0.0;
    }
    let mut total = 0.0;
    for j in 1..env.len() {
        total += env[j].dx;
    }
    if total <= 0.0 {
        total = 1.0;
    }
    if x <= 0.0 {
        return env[0].y;
    }
    let mut start = 0.0;
    for j in 1..env.len() {
        let end = start + env[j].dx / total;
        if x < end || j + 1 == env.len() {
            if x >= end {
                return env[j].y;
            }
            let t = if end > start { (x - start) / (end - start) } else { 0.0 };
            let seg = if env[j].mode == 0 { ogun_segment0(t, env[j].tension as f64) } else { ogun_segment(t, env[j].mode, env[j].tension as f64) };
            return env[j - 1].y + seg * (env[j].y - env[j - 1].y);
        }
        start = end;
    }
    env.last().unwrap().y
}

#[derive(Clone, Debug)]
pub struct OgunSpectrum {
    pub amplitude: [f32; 256],
    pub phase: [f32; 256],
    pub decay: [f32; 256],
    pub target: [f32; 256],
    pub octave: i32,
    pub decay_seconds: f64,
    pub release_seconds: f64,
}

impl Default for OgunSpectrum {
    fn default() -> Self {
        Self {
            amplitude: [0.0; 256],
            phase: [0.0; 256],
            decay: [0.0; 256],
            target: [0.0; 256],
            octave: 0,
            decay_seconds: 0.0,
            release_seconds: 0.0,
        }
    }
}

pub fn ogun_spectrum(p: &[i32; 64], body: &[u8]) -> Option<OgunSpectrum> {
    let envelopes = ogun_envelopes(body);
    if envelopes.len() != 82 || body.len() < 0xFC {
        return None;
    }
    let forced = &envelopes[78];
    let impulse_map = &envelopes[79];
    let decay_map = &envelopes[80];
    let release_map = &envelopes[81];
    let per_note_seed = body[0xE0] != 0;
    let log_axis = body[0xE7] != 0;
    let alt_decay = body[0xF8] != 0;
    let normalise = body[0xF9] != 0;
    let inv_sqrt = body[0xFA] != 0;
    let mut pattern = [0i32; 4];
    for i in 0..4 {
        pattern[i] = i32_at(body, 0xE8 + 4 * i);
    }
    let richness = p[52].clamp(6, 16);
    let m = (1i32 << (richness - 1)) - 1;
    let map_length = ((m * 3 / 2) as usize).min(0x8000);
    let len_m = m as usize;
    let sample = |env: &[OgunPoint], length: usize, eq: bool, sqrt_scaled: bool, pattern_value: i32| -> Vec<f64> {
        let mut v = vec![0.0; length];
        for i in 0..length {
            let x = (if log_axis { (i as f64 + 1.0).log2() / 15.0 } else { i as f64 / 32767.0 }) + 5.96e-8;
            let mut y = ogun_envelope_at(env, x).clamp(0.0, 1.0);
            if eq {
                y = if y * 2.0 == 1.0 { 1.0 } else { (3.0f64.powf(2.0 * y) - 1.0) / 2.0 };
            }
            if sqrt_scaled {
                y /= (i as f64 + 1.0).sqrt();
            }
            if pattern_value > 0 && ((pattern_value < 5 && (i as i32 % (pattern_value + 1)) == pattern_value) || (pattern_value >= 5 && (i as i32 % (pattern_value - 2)) != 0)) {
                y = 0.0;
            }
            v[i] = y;
        }
        v
    };
    let forced_on = forced.iter().any(|pt| pt.y != 0.0);
    let forced_values = if forced_on { sample(forced, len_m, false, inv_sqrt, pattern[0]) } else { Vec::new() };
    let impulse = sample(impulse_map, map_length, true, inv_sqrt, pattern[1]);
    let decay_eq = sample(decay_map, map_length, true, inv_sqrt && alt_decay, pattern[2]);
    let release_eq = sample(release_map, map_length, true, false, pattern[3]);
    let map_at = |v: &[f64], i: usize| if v.is_empty() { 1.0 } else { v[i.min(v.len() - 1)] };

    let fullness = (p[8] as f64 / 1000.0).clamp(-1.0, 1.0);
    let shape = (10000001.0f64.powf(fullness.abs()) - 1.0) * 0.01 * if fullness > 0.0 { -1.0 } else if fullness < 0.0 { 1.0 } else { 0.0 };
    let morph = p[9] as f64 / 1000.0;
    let pre_decay = (p[5] as f64 / 1000.0).max(0.001);
    let seed_of = |v: i32| if v - 1 < 0 { -1 } else { ogun_mix(v - 0x20cf, 0x1cfc) };
    let seed1 = if per_note_seed { ogun_mix(p[10] + 60 - 0x1f88, 0x1e42) } else { seed_of(p[10]) };
    let seed2 = if p[11] - 1 < 0 { ogun_mix(-0x200e, 0x1dbc) } else { seed_of(p[11]) };

    let weights = |seed: i32| -> Vec<f64> {
        let u = ogun_uniform(m, 0.0, 1.0, seed);
        let mut g = vec![0.0; len_m];
        for i in 0..len_m {
            let xv = u[i] as f64;
            g[i] = if shape == 0.0 {
                xv
            } else if shape > 0.0 {
                ((1.0 + shape).powf(xv) - 1.0) / shape
            } else {
                ((1.0 - shape) - (1.0 - shape).powf(1.0 - xv)) / -shape
            };
        }
        g
    };
    let mut b = vec![0.0; len_m];
    if morph != 0.0 {
        let g = weights(seed2);
        for i in 0..len_m {
            b[i] += morph * g[i];
        }
    }
    if morph < 1.0 {
        let g = if seed1 < 0 { vec![1.0; len_m] } else { weights(seed1) };
        for i in 0..len_m {
            b[i] += (1.0 - morph) * g[i];
        }
    }
    for i in 0..len_m {
        b[i] = b[i].max(0.0);
        if forced_on {
            b[i] = 1.0 - forced_values[i] * (1.0 - b[i]);
        }
    }
    let mut d = vec![0.0; len_m];
    let mut sum_d = 0.0;
    for i in 0..len_m {
        d[i] = 0.01f64.powf(1.0 / (b[i] / pre_decay + 0.001));
        sum_d += d[i] * d[i];
    }
    let rms = (sum_d / m as f64).sqrt();
    if rms <= 0.0 {
        return None;
    }
    let mut gain_v = 1.0;
    if normalise {
        let map_rms = |v: &[f64]| ((0..len_m).map(|i| { let x = map_at(v, i); x * x }).sum::<f64>() / m as f64).sqrt();
        let mut r = map_rms(&impulse);
        if alt_decay {
            r = r.max(map_rms(&decay_eq));
        }
        if r > 5.96e-8 {
            gain_v = 0.5 / r;
        }
    }
    let (mut first, mut last) = (len_m as i32, -1i32);
    for i in 0..impulse.len() {
        if impulse[i] > 5.96e-8 {
            first = first.min(i as i32);
            last = i as i32;
        }
    }
    let theta = ogun_uniform(m, 0.0, 6.2831855, 3);
    let decay_knob = if p[6] >= 10000 { -1.0 } else { ((21.0f64.powf(p[6].clamp(0, 10000) as f64 / 10000.0) - 1.0) * 997.5 + 50.0) / 1000.0 };
    let release_knob = if p[7] >= 10000 { 20.0 } else { ((21.0f64.powf(p[7].clamp(0, 10000) as f64 / 10000.0) - 1.0) * 997.5 + 50.0) / 1000.0 };

    let mut out = OgunSpectrum::default();
    out.octave = (7 - richness).max(-2);
    let stride = 1i32 << (richness - 7 + out.octave);
    let mut energy = [0.0f64; 256];
    let mut strongest = [0.0f64; 256];
    let mut weighted_tau = [0.0f64; 256];
    let mut target_energy = [0.0f64; 256];
    let mut amp = vec![0.0; len_m];
    for i in 0..len_m {
        if alt_decay && decay_knob >= 0.0 {
            let index = ((i as f64 + 1.0) / stride as f64).round() as i32;
            if (1..=256).contains(&index) {
                let y = 2.0 / (m as f64).sqrt() * d[i] * gain_v / rms * map_at(&decay_eq, i);
                target_energy[index as usize - 1] += y * y;
                if y > strongest[index as usize - 1] && (i as i32) < first || y > strongest[index as usize - 1] && (i as i32) > last {
                    out.phase[index as usize - 1] = ((theta[i] as f64 / (2.0 * PI) + 0.25) % 1.0) as f32;
                }
            }
        }
        if (i as i32) < first || (i as i32) > last {
            continue;
        }
        let a = 2.0 / (m as f64).sqrt() * d[i] * gain_v / rms * map_at(&impulse, i);
        amp[i] = a;
        let index = ((i as f64 + 1.0) / stride as f64).round() as i32;
        if !(1..=256).contains(&index) {
            continue;
        }
        let k = index as usize - 1;
        energy[k] += a * a;
        if decay_knob >= 0.0 {
            weighted_tau[k] += a * a * ((decay_knob - 0.025) * b[i] * map_at(&decay_eq, i) + 0.025).max(0.001);
        }
        if a > strongest[k] {
            strongest[k] = a;
            out.phase[k] = ((theta[i] as f64 / (2.0 * PI) + 0.25) % 1.0) as f32;
        }
    }
    for k in 0..256 {
        out.amplitude[k] = (energy[k].sqrt() * PI / 2.0) as f32;
        if alt_decay && decay_knob >= 0.0 {
            out.target[k] = (target_energy[k].sqrt() * PI / 2.0) as f32;
            if energy[k] > 0.0 || target_energy[k] > 0.0 {
                out.decay[k] = (1.5 * (decay_knob - 0.025).max(0.001)).min(60.0) as f32;
            }
        } else if energy[k] > 0.0 && decay_knob >= 0.0 {
            out.decay[k] = (1.5 * weighted_tau[k] / energy[k]).min(60.0) as f32;
        }
    }
    let overall = |knob: f64, eq: &[f64]| -> f64 {
        let mut parts: Vec<(f64, f64)> = Vec::new();
        let mut total = 0.0;
        for i in 0..len_m {
            if amp[i] > 0.0 {
                let tau = ((knob - 0.025) * b[i] * map_at(eq, i) + 0.025).max(0.001);
                parts.push((amp[i] * amp[i], tau));
                total += parts.last().unwrap().0;
            }
        }
        if total <= 0.0 {
            return knob;
        }
        let (mut lo, mut hi) = (0.0, 60.0);
        for _ in 0..50 {
            let t = (lo + hi) / 2.0;
            let e: f64 = parts.iter().map(|&(a2, tau)| a2 * 10.0f64.powf(-4.0 * t / tau)).sum();
            if e > total * 1e-4 { lo = t } else { hi = t };
        }
        hi
    };
    out.decay_seconds = if decay_knob < 0.0 { -1.0 } else { overall(decay_knob, &decay_eq) };
    out.release_seconds = overall(release_knob, &release_eq);
    Some(out)
}

pub fn synth_from_ogun(state: &[u8], synth: &mut SynthSettings, gain: &mut f32) -> bool {
    if state.len() < 8 {
        return false;
    }
    let mut version = u32_at(state, 0);
    if version > 0xFFFF {
        version >>= 16;
    }
    if !(14..=19).contains(&version) {
        return false;
    }
    let Some(body) = lynx_formats::inflate::inflate_zlib(&state[4..], false, 8 << 20) else { return false };
    if body.len() < 64 * 4 {
        return false;
    }
    let mut p = [0i32; 64];
    for i in 0..64 {
        p[i] = i32_at(&body, 4 * i);
    }
    let seconds = |v: i32| if v >= 10000 { -1.0 } else { ((21.0f64.powf(v.clamp(0, 10000) as f64 / 10000.0) - 1.0) * 997.5 + 50.0) / 1000.0 };
    let mut s = SynthSettings::default();
    let fullness = p[8].clamp(-1000, 1000);
    let richness = (p[52] - 5).clamp(1, 11);
    let wave = if fullness <= -800 && richness <= 3 {
        Waveform::Sine
    } else if fullness < -300 {
        Waveform::Triangle
    } else {
        Waveform::Saw
    };
    let transpose = p[1].clamp(-24, 24) as f64 + p[2].clamp(-50, 50) as f64 / 100.0;
    let spectrum = ogun_spectrum(&p, &body);
    let spectral = spectrum.is_some();
    if let Some(sp) = &spectrum {
        s.spectrum = sp.amplitude;
        s.spectrum_phase = sp.phase;
        s.spectrum_decay = sp.decay;
        s.spectrum_target = sp.target;
        s.osc = [
            SynthOscillator { wave: Waveform::Spectral, octave: 0, detune: 0.0, level: 1.0, semitones: 0, pan: 0.0 },
            SynthOscillator::default(),
            SynthOscillator::default(),
        ];
        set_pitch(&mut s.osc[0], transpose);
        s.osc[0].octave = (s.osc[0].octave + sp.octave).clamp(-3, 3);
    } else {
        s.osc = [
            SynthOscillator { wave, octave: 0, detune: 0.0, level: 0.8, semitones: 0, pan: 0.0 },
            SynthOscillator::default(),
            SynthOscillator::default(),
        ];
        set_pitch(&mut s.osc[0], transpose);
        if fullness > 300 {
            s.osc[1] = SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: 0.3, semitones: 0, pan: 0.0 };
            set_pitch(&mut s.osc[1], transpose + 12.0);
        }
    }
    let decay = if spectral { -1.0 } else { seconds(p[6]) };
    let release = if let Some(sp) = &spectrum { 1.5 * sp.release_seconds } else { seconds(p[7]) };
    s.attack = 0.0;
    if decay < 0.0 {
        s.decay = 0.0;
        s.sustain = 1.0;
    } else {
        s.decay = decay.min(30.0) as f32;
        s.sustain = 0.0;
    }
    s.release = (if release < 0.0 { 20.0 } else { release }).clamp(0.005, 30.0) as f32;
    let voices = p[12].clamp(1, 9);
    if voices >= 2 {
        let pan = p[13].clamp(0, 128) as f32 / 128.0;
        let spread = (5.0 * (11.0f64.powf(p[15].clamp(0, 256) as f64 / 256.0) - 1.0)) as f32;
        for k in 1..3 {
            if s.osc[k].level == 0.0 {
                s.osc[k] = s.osc[0].clone();
                s.osc[k].detune = (s.osc[0].detune + if k == 1 { spread } else { -spread }).clamp(-100.0, 100.0);
                s.osc[k].pan = if k == 1 { pan } else { -pan };
            }
        }
        for o in &mut s.osc {
            o.level *= 0.6;
        }
    }
    s.cutoff = 20000.0;
    let order = p[50].clamp(0, 3);
    if order > 0 {
        let ty = p[49].clamp(0, 3);
        let u = p[17].clamp(0, 256) as f64 / 256.0;
        let (c, c0) = if ty == 0 {
            (0.0006646667 * (1501.0f64.powf(u) - 1.0), 0.003)
        } else {
            ((if ty == 3 { 0.6001f64 } else { 1.0001f64 }).min(0.00039993 * (1501.0f64.powf(u) - 1.0)), 0.0001)
        };
        s.filter_type = match ty {
            0 => 0,
            1 => 1,
            2 => 3,
            _ => 2,
        };
        s.cutoff = (44100.0 * (c + c0)).clamp(20.0, (2.8495 / (2.0 * PI) * 44100.0).min(20000.0)) as f32;
        let mut r = p[18].clamp(0, 256) as f64 / 256.0;
        if p[51] != 0 {
            r *= (u + 1.0) / 2.0;
        }
        let q = if ty == 0 || ty == 3 {
            (if r <= 0.0 {
                0.1
            } else if r >= 1.0 {
                50.0
            } else {
                0.02495 * (2001.0f64.powf(r) - 1.0) + 0.1
            })
            .powf(1.0 / order as f64)
        } else {
            let bw = if r <= 0.0 {
                0.01
            } else if r >= 1.0 {
                12.0
            } else {
                0.1199 * (101.0f64.powf(r) - 1.0) + 0.01
            };
            1.0 / (2.0 * (2.0f64.ln() / 2.0 * bw).sinh())
        };
        s.resonance = synth_resonance_for_q(q);
    }
    *gain = ((3.0f64.powf(p[0].clamp(0, 256) as f64 / 128.0) - 1.0) / 2.0).clamp(0.0, 4.0) as f32;
    *synth = s;
    true
}

// ---------------------------------------------------------------- Sakura
pub fn sakura_params(state: &[u8]) -> Option<Vec<f32>> {
    if state.len() < 12 + 146 * 4 || &state[0..4] != b"SSLF" || u32_at(state, 8) != 0x536B7231 {
        return None;
    }
    let mut p = vec![0.0f32; 146];
    for i in 0..146 {
        p[i] = f32_at(state, 12 + 4 * i);
    }
    for k in 0..114 {
        if !p[k].is_finite() {
            return None;
        }
    }
    Some(p)
}

pub fn synth_from_sakura(state: &[u8], synth: &mut SynthSettings) -> bool {
    if state.len() < 12 + 146 * 4 || &state[0..4] != b"SSLF" || u32_at(state, 8) != 0x536B7231 {
        return false;
    }
    let mut t = [0.0f32; 146];
    for i in 0..146 {
        let v = f32_at(state, 12 + 4 * i);
        t[i] = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    }
    let mut s = SynthSettings::default();
    let mix = t[17];
    s.osc = [
        SynthOscillator { wave: Waveform::Saw, octave: 0, detune: 0.0, level: 1.0 - mix, semitones: 0, pan: 0.0 },
        SynthOscillator { wave: Waveform::Triangle, octave: 0, detune: 0.0, level: mix, semitones: 0, pan: 0.0 },
        SynthOscillator::default(),
    ];
    let tune = ((198.0 * t[1] - 99.0) as i32).clamp(-99, 99) as f64 * 0.01;
    set_pitch(&mut s.osc[0], tune);
    set_pitch(&mut s.osc[1], tune);
    let p5 = |x: f32| (x as f64).powi(5);
    const TO_LYNX: f64 = 6.907755 / 8.82;
    s.attack = (35.0 * p5(t[2]) + 0.001) as f32;
    s.decay = ((50.0 * p5(t[3]) + 0.001) * TO_LYNX) as f32;
    s.sustain = t[4] * t[4];
    s.release = ((10.0 * p5(t[5]) + 0.1) * TO_LYNX) as f32;
    let d = (t[6] as f64).clamp(0.0, 0.999999);
    let string_t60 = if d <= 0.0 { 0.01 } else { 60.0 / (261.63 * -d.log10()) };
    if string_t60 < 30.0 && (s.sustain > 0.0 || string_t60 < s.decay as f64) {
        s.sustain = 0.0;
        s.decay = string_t60.max(0.01) as f32;
    }
    s.cutoff = 20000.0;
    let c = t[29] as f64 * t[29] as f64;
    if c < 0.999 {
        s.cutoff = (0.435 * -48000.0 * (1.0 - c).ln() / (2.0 * PI)).clamp(20.0, 20000.0) as f32;
    }
    *synth = s;
    true
}

pub fn drum_synth_live_sound(state: &[u8]) -> Option<String> {
    if state.len() < 9 {
        return None;
    }
    let version = u32_at(state, 0);
    let index = u32_at(state, 4);
    if !(3..=8).contains(&version) || index >= 120 {
        return None;
    }
    let mut pos = 8usize;
    let mut name = String::new();
    for _ in 0..=index {
        if pos >= state.len() {
            return None;
        }
        let len = state[pos] as usize;
        if pos + 1 + len > state.len() {
            return None;
        }
        name = String::from_utf8_lossy(&state[pos + 1..pos + 1 + len]).into_owned();
        pos += 1 + len;
    }
    if name.is_empty() { None } else { Some(name) }
}

// ---------------------------------------------------------------- Kepler
pub fn synth_from_kepler(state: &[u8], synth: &mut SynthSettings, gain: &mut f32) -> bool {
    if state.len() < 0x21 + 34 * 4 || u32_at(state, 12) != 9 || &state[16..24] != b"Kepler-1" {
        return false;
    }
    let count = i32_at(state, 0x1D);
    if !(34..=64).contains(&count) || 0x21 + count as usize * 4 > state.len() {
        return false;
    }
    let mut k = [0.0f32; 64];
    for i in 0..count as usize {
        k[i] = f32_at(state, 0x21 + 4 * i);
    }
    clamp01_f32s(&mut k);
    let table = |t: &[f64; 11], x: f32| -> f64 {
        let pos = (x as f64).clamp(0.0, 1.0) * 10.0;
        let i = (pos as usize).min(9);
        t[i] + (t[i + 1] - t[i]) * (pos - i as f64)
    };
    const ATTACK_T: [f64; 11] = [0.003, 0.004, 0.013, 0.05, 0.128, 0.243, 0.401, 0.7, 1.3, 2.403, 3.049];
    const DECAY_T: [f64; 11] = [0.0015, 0.0027, 0.043, 0.141, 0.328, 0.651, 1.144, 2.053, 3.956, 8.466, 10.124];
    const RELEASE_T: [f64; 11] = [0.001, 0.002, 0.02, 0.112, 0.321, 0.572, 1.063, 1.964, 3.38, 6.91, 10.967];
    const CUTOFF_T: [f64; 11] = [2.0, 2.4594, 3.3219, 4.3219, 5.6837, 6.9542, 8.543, 10.4717, 12.388, 15.1635, 15.6096];
    const ENV_AMOUNT_T: [f64; 11] = [0.0, 0.389, 1.681, 2.888, 4.017, 5.039, 6.069, 7.288, 8.475, 8.957, 8.972];
    let mut s = SynthSettings::default();
    let octave = ((2.0 * k[32]).round() as i32 - 1).clamp(-1, 1);
    let saw = k[14] >= 0.5;
    let pulse = k[13] >= 0.5;
    let sub = k[15] >= 0.5;
    s.osc = [
        SynthOscillator { wave: Waveform::Saw, octave, detune: 0.0, level: if saw { 1.0 } else { 0.0 }, semitones: 0, pan: 0.0 },
        SynthOscillator { wave: Waveform::Square, octave, detune: 0.0, level: if pulse { 1.0 } else { 0.0 }, semitones: 0, pan: 0.0 },
        SynthOscillator::default(),
    ];
    if !saw && !pulse {
        s.osc[0].level = 1.0;
    }
    if k[17] > k[16] * if sub { 1.0 } else { 0.0 } && k[17] > 0.05 {
        s.osc[2] = SynthOscillator { wave: Waveform::Noise, octave: 0, detune: 0.0, level: k[17], semitones: 0, pan: 0.0 };
    } else if sub {
        s.osc[2] = SynthOscillator {
            wave: Waveform::Square,
            octave: (octave - 1).max(-3),
            detune: 0.0,
            level: k[16].max(0.05),
            semitones: 0,
            pan: 0.0,
        };
    }
    s.attack = table(&ATTACK_T, k[26]) as f32;
    s.decay = (3.0 * table(&DECAY_T, k[27])) as f32;
    s.sustain = k[28];
    s.release = (3.0 * table(&RELEASE_T, k[29])).max(0.003) as f32;
    if k[25] >= 0.5 {
        s.attack = 0.002;
        s.decay = 0.0;
        s.sustain = 1.0;
        s.release = 0.01;
    }
    s.cutoff = (2.0f64.powf(table(&CUTOFF_T, k[19]))).clamp(20.0, 20000.0) as f32;
    s.resonance = k[20].min(0.95);
    let octaves = table(&ENV_AMOUNT_T, k[22]);
    if octaves > 0.01 {
        let sign = if k[21] >= 0.5 { -1.0 } else { 1.0 };
        s.filter_env = ModEnvelope {
            amount: (sign * octaves) as f32,
            attack: s.attack,
            hold: 0.0,
            decay: s.decay,
            sustain: s.sustain,
            release: s.release,
            shape: 0,
        };
    }
    const LFO_RATE_T: [f64; 11] = [7.4422, 5.8074, 4.3499, 3.6563, 3.1131, 2.6712, 2.0463, 1.3093, 0.8515, 0.2838, 0.0];
    const VIBRATO_T: [f64; 11] = [0.0, 0.00116, 0.00813, 0.01506, 0.02196, 0.02882, 0.05259, 0.07819, 0.12057, 0.17728, 0.21388];
    const LFO_CUTOFF_T: [f64; 11] = [0.0, 0.0914, 0.38038, 0.662, 0.96846, 1.23732, 1.48249, 1.85735, 2.27554, 2.66441, 2.82];
    const LFO_DELAY_T: [f64; 11] = [0.0, 0.229, 0.447, 0.547, 0.833, 1.0, 2.074, 4.775, 5.612, 6.774, 6.706];
    let mut lfo = ChannelLfo::default();
    s.chorus = (3.0 * k[30] + 0.5) as i32;
    lfo.period = (1.0 / (21.739 * 2.0f64.powf(-table(&LFO_RATE_T, k[5])))) as f32;
    if k[6] >= 0.5 {
        let curve = (((1.0f32 - k[5]) * 7.0).exp2() - 1.0) as f64;
        let n = (curve * 48.370079 + 1.1) as i32;
        lfo.sync = true;
        lfo.period = (n.max(1) as f64 / 192.0) as f32;
        lfo.seconds_timing = true;
    }
    lfo.attack = table(&LFO_DELAY_T, k[7]) as f32;
    lfo.global = true;
    let oct = table(&VIBRATO_T, k[10]);
    if oct > 1e-4 {
        s.lfo[LfoTarget::Pitch as usize] = lfo.clone();
        s.lfo[LfoTarget::Pitch as usize].amount = (12.0 * oct) as f32;
    }
    let oct = table(&LFO_CUTOFF_T, k[23]);
    if oct > 1e-3 {
        s.lfo[LfoTarget::Cutoff as usize] = lfo;
        s.lfo[LfoTarget::Cutoff as usize].amount = oct as f32;
    }
    let v = k[33] as f64;
    *gain = (0.34968 * v - 0.32754 * v * v + 1.39229 * v * v * v).clamp(0.0, 2.0) as f32;
    *synth = s;
    true
}

// ---------------------------------------------------------------- PoiZone / BassDrum / Toxic helpers
fn sslf_floats(state: &[u8], tag: &[u8; 4], offset: usize, count: usize) -> Option<Vec<f32>> {
    if state.len() < offset + count * 4 || &state[0..4] != b"SSLF" || &state[8..12] != tag {
        return None;
    }
    let mut out = vec![0.0f32; count];
    for i in 0..count {
        let v = f32_at(state, offset + 4 * i);
        out[i] = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    }
    Some(out)
}

fn ms4(lo: f64, span: f64, x: f32) -> f64 {
    (lo + span * (x as f64).powi(4)) / 1000.0
}

pub fn synth_from_poi_zone(state: &[u8], synth: &mut SynthSettings, gain: &mut f32) -> bool {
    let Some(p) = sslf_floats(state, b"4reV", 12, 74).or_else(|| sslf_floats(state, b"3reV", 12, 74)) else { return false };
    let mut s = SynthSettings::default();
    let transpose = (48.0 * p[17]).floor() as f64 - 24.0 + (200.0 * p[16] as f64 - 100.0) / 100.0;
    let wave_a = if p[0] > 0.0 { Waveform::Square } else { Waveform::Saw };
    let wave_b = if p[4] > 0.0 { Waveform::Square } else { Waveform::Saw };
    s.osc[0] = SynthOscillator { wave: wave_a, octave: 0, detune: 0.0, level: (1.0 - p[8]).clamp(0.0, 1.0), semitones: 0, pan: 0.0 };
    s.osc[1] = SynthOscillator { wave: wave_b, octave: 0, detune: 50.0 * p[7], level: p[8].clamp(0.0, 1.0), semitones: 0, pan: 0.0 };
    s.osc[2] = SynthOscillator { wave: Waveform::Noise, octave: 0, detune: 0.0, level: p[9] * 0.5, semitones: 0, pan: 0.0 };
    set_pitch(&mut s.osc[0], transpose);
    set_pitch(&mut s.osc[1], transpose + (48.0 * p[6]).floor() as f64 - 24.0);
    s.osc[1].detune = (s.osc[1].detune + 50.0 * p[7]).clamp(-100.0, 100.0);
    s.attack = ms4(1.0, 4999.0, p[22]) as f32;
    s.decay = ms4(1.0, 19999.0, p[23]) as f32;
    s.sustain = p[24];
    s.release = ms4(15.0, 9985.0, p[25]) as f32;
    s.cutoff = (2.0f64.powf(10.0 * (1.1 * p[18] as f64).min(0.91) + 6.0)).clamp(20.0, 20000.0) as f32;
    s.resonance = p[19].min(0.95);
    let ft = (2.0 * p[66]) as i32;
    s.filter_type = if ft.clamp(0, 2) == 0 { 0 } else if ft == 1 { 1 } else { 2 };
    let a = 2.0 * p[10] - 1.0;
    if (4.0 * p[65]) as i32 == 0 && a.abs() > 0.01 {
        s.filter_env = ModEnvelope {
            amount: (if a < 0.0 { -10.0 } else { 10.0 }) * a * a,
            attack: ms4(5.0, 49995.0, p[11]) as f32,
            hold: 0.0,
            decay: ms4(5.0, 49995.0, p[12]) as f32,
            sustain: p[13],
            release: ms4(5.0, 49995.0, p[14]) as f32,
            shape: 0,
        };
    }
    if (p[26] - 0.5).abs() > 0.01 && p[28] > 0.0 {
        let mut lfo = ChannelLfo::default();
        lfo.period = (1.0 / (30.0 * (p[28] as f64).powi(5)).max(0.02)) as f32;
        let shape = (4.0 * p[68]) as i32;
        lfo.shape = if shape.clamp(0, 4) == 1 { 2 } else if shape.clamp(0, 4) == 2 { 1 } else { 0 };
        let amount = 2.0 * p[26] - 1.0;
        match (5.0 * p[67]) as i32 {
            0 => {
                lfo.amount = (if amount < 0.0 { -10.0 } else { 10.0 }) * amount * amount;
                s.lfo[LfoTarget::Cutoff as usize] = lfo;
            }
            1 | 2 => {
                lfo.amount = (24.0 * amount).floor();
                s.lfo[LfoTarget::Pitch as usize] = lfo;
            }
            _ => {}
        }
    }
    s.mono = p[44] >= 0.5;
    s.porta = p[46] > 0.0;
    *gain = 10.0f64.powf((30.0 * p[15] as f64 - 20.0) / 20.0) as f32;
    *synth = s;
    true
}

pub fn synth_from_bass_drum(state: &[u8], synth: &mut SynthSettings, gain: &mut f32) -> bool {
    let Some(p) = sslf_floats(state, b"1kiK", 0x50C, 23).or_else(|| sslf_floats(state, b"2kiK", 0x50C, 23)) else { return false };
    let base_hz = 2.0f64.powf(4.0 * p[6] as f64 + 4.0);
    let mut s = SynthSettings::default();
    s.osc = [
        SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: 1.0, semitones: 0, pan: 0.0 },
        SynthOscillator::default(),
        SynthOscillator::default(),
    ];
    set_pitch(&mut s.osc[0], 12.0 * (base_hz / 261.63).log2());
    let duration = ((p[2] as f64).powi(3) + 0.001) as f32;
    s.attack = 0.0005;
    s.decay = duration;
    s.sustain = 0.0;
    s.release = duration;
    s.cutoff = 20000.0;
    s.sweep = (100.0 * (p[7] as f64).powi(3)) as f32;
    let slide = 20.0 * (p[8] as f64).powi(3) + 0.001;
    s.sweep_time = (-1.0 / (44100.0 * (1.0 - 0.0002 / slide).ln())) as f32;
    *gain = 10.0f64.powf(40.0 * (p[0] as f64 - 0.5) / 20.0) as f32;
    *synth = s;
    true
}

pub fn synth_from_toxic(state: &[u8], synth: &mut SynthSettings, gain: &mut f32) -> bool {
    let Some(mut p294) = sslf_floats(state, b"2iBT", 0x204C, 294) else { return false };
    let mut p = [0.0f32; 301];
    p[..294].copy_from_slice(&p294);
    if state.len() >= 0x204C + 301 * 4 {
        for i in 294..301 {
            p[i] = f32_at(state, 0x204C + 4 * i);
        }
    }
    let _ = &mut p294;
    let filter_mode = if p[300].is_finite() { (p[300] as i32).clamp(0, 3) } else { 0 };
    let mut carrier = -1i32;
    for i in 0..6 {
        if p[25 + i] >= 0.5 && (carrier < 0 || p[103 + i] > p[103 + carrier as usize]) {
            carrier = i as i32;
        }
    }
    if carrier < 0 {
        carrier = 0;
    }
    let c = carrier as usize;
    let steps = |x: f32| ((198.0 * x - 99.0) as i32).clamp(-99, 99) as f64;
    let semis = steps(p[31 + c]) + steps(p[37 + c]) * 0.01 + (48.0 * p[2] - 24.0) as i32 as f64;
    let seconds = |x: f32| (50.0 * (x as f64).powi(4)).max(0.00101) as f32;
    let mut s = SynthSettings::default();
    s.osc = [
        SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: 1.0, semitones: 0, pan: 0.0 },
        SynthOscillator::default(),
        SynthOscillator::default(),
    ];
    set_pitch(&mut s.osc[0], semis);
    let mut modulator = -1i32;
    for j in 0..6usize {
        if j != c && p[25 + j] >= 0.5 && p[109 + 6 * c + j] > 0.005 && (modulator < 0 || p[109 + 6 * c + j] > p[109 + 6 * c + modulator as usize]) {
            modulator = j as i32;
        }
    }
    if modulator >= 0 {
        let mj = modulator as usize;
        let cell = (100.0 * p[109 + 6 * c + mj]).floor() * 0.01;
        s.osc[2] = SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: 1.0, semitones: 0, pan: 0.0 };
        set_pitch(&mut s.osc[2], steps(p[31 + mj]) + steps(p[37 + mj]) * 0.01 + (48.0 * p[2] - 24.0) as i32 as f64);
        s.fm = 2.0 * cell * cell;
        s.fm_decay = seconds(p[79 + mj]);
        s.fm_sustain = p[85 + mj] * p[85 + mj];
    }
    s.attack = seconds(p[3]);
    s.decay = seconds(p[4]);
    s.sustain = p[5] * p[5];
    s.release = 0.35 * seconds(p[6]) + 0.02;
    s.cutoff = 20000.0;
    if filter_mode != 0 {
        let u = p[15] as f64;
        let kt = 0.09 * 12.0 * p[17] as f64;
        s.filter_type = match filter_mode {
            1 => 0,
            2 => 1,
            _ => 2,
        };
        s.key_track = kt as f32;
        s.cutoff = (2.0f64.powf(9.0 * u + 5.0 - kt)).clamp(20.0, 20000.0) as f32;
        s.ladder = true;
        s.resonance = p[16].clamp(0.0, 1.0);
        let eg = 2.0 * p[23] as f64 - 1.0;
        let eg_amount = 9.0 * if eg < 0.0 { -eg * eg } else { eg * eg };
        if eg_amount.abs() > 0.01 {
            s.filter_env = ModEnvelope {
                amount: eg_amount as f32,
                attack: seconds(p[19]),
                hold: 0.0,
                decay: seconds(p[20]),
                sustain: p[21] * p[21],
                release: seconds(p[22]),
                shape: 1,
            };
        }
    }
    *gain = 1.0;
    *synth = s;
    true
}

// ---------------------------------------------------------------- Morphine
fn mor_tag(d: &[u8], o: usize) -> u32 {
    u32_at(d, o)
}

struct MorphineGenerator {
    energy: [f64; 128],
    weight: f64,
    mix: f32,
}

impl Default for MorphineGenerator {
    fn default() -> Self {
        Self { energy: [0.0; 128], weight: 0.0, mix: 0.0 }
    }
}

fn read_partials(d: &[u8], o: &mut usize, end: usize, amplitude: &mut [f32; 128]) -> bool {
    if *o + 4 > end || mor_tag(d, *o) != u32::from_le_bytes(*b"0PBM") {
        return false;
    }
    *o += 4;
    for a in 0..3 {
        for g in 0..16 {
            if *o >= end {
                return false;
            }
            let mask = d[*o];
            *o += 1;
            for b in 0..8 {
                if (mask >> b) & 1 != 0 {
                    if *o + 4 > end {
                        return false;
                    }
                    let v = f32_at(d, *o);
                    *o += 4;
                    if a == 0 {
                        amplitude[g * 8 + b] = if v.is_finite() { v } else { 0.0 };
                    }
                }
            }
        }
    }
    true
}

fn read_generator(d: &[u8], mut o: usize, end: usize, generator: &mut MorphineGenerator) -> bool {
    if o + 8 > end || mor_tag(d, o) != u32::from_le_bytes(*b"0CVM") {
        return false;
    }
    o += 8;
    if o + 8 > end || mor_tag(d, o) != u32::from_le_bytes(*b"MZH0") {
        return false;
    }
    let zones = i32_at(d, o + 4);
    o += 8;
    for _ in 0..zones {
        if o + 12 > end {
            return false;
        }
        let zone_end = o + 12 + u32_at(d, o + 8) as usize;
        o += 12;
        if o + 8 > end || mor_tag(d, o) != u32::from_le_bytes(*b"0PSM") {
            return false;
        }
        let frames = i32_at(d, o + 4);
        o += 8;
        for _ in 0..frames {
            if o + 12 > end {
                return false;
            }
            let duration = i32_at(d, o) as f64;
            let frame_gain = f32_at(d, o + 4);
            let next = o + 12 + u32_at(d, o + 8) as usize;
            o += 12;
            let mut amplitude = [0.0f32; 128];
            if !read_partials(d, &mut o, end, &mut amplitude) || o != next {
                return false;
            }
            let w = duration.max(0.0) * (frame_gain as f64).abs();
            for n in 0..128 {
                generator.energy[n] += w * amplitude[n] as f64 * amplitude[n] as f64;
            }
            generator.weight += w;
        }
        if zone_end > o {
            o = zone_end;
        }
        if o > end {
            return false;
        }
    }
    if o + 8 > end {
        return false;
    }
    let mix = f32_at(d, o + 4);
    generator.mix = if mix.is_finite() { mix.clamp(0.0, 1.0) } else { 0.0 };
    true
}

pub fn wave_from_spectrum(e: &[f64; 128]) -> Waveform {
    let mut total = 0.0;
    let mut odd = 0.0;
    let mut peak = 0.0f64;
    for (n, &v) in e.iter().enumerate() {
        total += v;
        if n % 2 == 0 {
            odd += v;
        }
        peak = peak.max(v);
    }
    if total <= 0.0 {
        return Waveform::Sine;
    }
    let strong = e.iter().filter(|&&v| (v / peak).sqrt() > 0.05).count();
    if e[0] / total >= 0.7 && strong <= 6 {
        return Waveform::Sine;
    }
    if odd / total >= 0.8 {
        let (mut sx, mut sy, mut sxx, mut sxy, mut count) = (0.0, 0.0, 0.0, 0.0, 0);
        for n in (0..128).step_by(2) {
            if e[n] > peak * 1e-6 {
                let x = (n as f64 + 1.0).ln();
                let y = 0.5 * e[n].ln();
                sx += x;
                sy += y;
                sxx += x * x;
                sxy += x * y;
                count += 1;
            }
        }
        let slope = if count >= 2 { (count as f64 * sxy - sx * sy) / (count as f64 * sxx - sx * sx).max(1e-12) } else { -1.0 };
        return if slope >= -1.4 { Waveform::Square } else { Waveform::Triangle };
    }
    Waveform::Saw
}

pub fn synth_from_morphine(d: &[u8], synth: &mut SynthSettings, gain: &mut f32) -> bool {
    if d.len() < 32 || &d[0..4] != b"SSLF" || mor_tag(d, 8) != u32::from_le_bytes(*b"0roM") || mor_tag(d, 12) != u32::from_le_bytes(*b"0RPM") {
        return false;
    }
    let mut o = 16usize;
    let mut gens: Vec<MorphineGenerator> = (0..4).map(|_| MorphineGenerator::default()).collect();
    for generator in gens.iter_mut() {
        if o + 4 > d.len() {
            return false;
        }
        let n = u32_at(d, o) as usize;
        if n > d.len() - o - 4 || !read_generator(d, o + 4, o + 4 + n, generator) {
            return false;
        }
        o += 4 + n;
    }
    for _ in 0..2 {
        if o + 8 > d.len() {
            return false;
        }
        o += 4 + u32_at(d, o) as usize;
    }
    if o + 4 + 40 * 4 > d.len() || u32_at(d, o) != 0x5C4 {
        return false;
    }
    let mut a = [0.0f32; 40];
    for i in 0..40 {
        let v = f32_at(d, o + 4 + 4 * i);
        a[i] = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    }
    let mut active: Vec<usize> = (0..4).filter(|&g| gens[g].weight > 0.0 && gens[g].energy.iter().any(|&v| v > 0.0)).collect();
    active.sort_by(|&x, &y| gens[y].mix.partial_cmp(&gens[x].mix).unwrap_or(std::cmp::Ordering::Equal));
    let mut s = SynthSettings::default();
    s.osc = [
        SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: 1.0, semitones: 0, pan: 0.0 },
        SynthOscillator::default(),
        SynthOscillator::default(),
    ];
    let transpose = ((a[5] - 0.5) * 48.0) as i32 as f64 + ((a[6] - 0.5) * 200.0) as i32 as f64 / 100.0;
    let mut energy = [0.0f64; 128];
    for &g in &active {
        let generator = &gens[g];
        for n in 0..128 {
            energy[n] += generator.energy[n] / generator.weight.max(1e-12) * generator.mix as f64 * generator.mix as f64;
        }
    }
    let strongest = energy.iter().copied().fold(0.0f64, f64::max);
    if strongest > 0.0 {
        for n in 0..128 {
            s.spectrum[n] = (energy[n] / strongest).sqrt() as f32;
        }
        s.osc[0] = SynthOscillator { wave: Waveform::Spectral, octave: 0, detune: 0.0, level: 1.0, semitones: 0, pan: 0.0 };
    }
    set_pitch(&mut s.osc[0], transpose);
    s.attack = (15.0 * (a[9] as f64).powf(3.5)) as f32;
    s.decay = (30.0 * (a[10] as f64).powi(3)) as f32;
    s.sustain = a[11] * a[11];
    s.release = (10.0 * (a[12] as f64).powi(3)).max(0.003) as f32;
    s.cutoff = 20000.0;
    *gain = 10.0f64.powf((48.0 * a[0] as f64 - 24.0) / 20.0) as f32;
    *synth = s;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sslf(tag: &[u8; 4], offset: usize, floats: &[f32]) -> Vec<u8> {
        let mut d = vec![0u8; offset + floats.len() * 4 + 16];
        d[0..4].copy_from_slice(b"SSLF");
        d[8..12].copy_from_slice(tag);
        for (i, f) in floats.iter().enumerate() {
            d[offset + 4 * i..offset + 4 * i + 4].copy_from_slice(&f.to_le_bytes());
        }
        d
    }

    #[test]
    fn gms_roundtrip_state() {
        // Syn4 tag, params at 0xE10
        let mut d = vec![0u8; 8 + 0xE10 + 212 * 4];
        d[0..4].copy_from_slice(b"SSLF");
        d[4..8].copy_from_slice(&((0xE10 + 212 * 4) as u32).to_le_bytes());
        d[8..12].copy_from_slice(&0x53796E34u32.to_le_bytes());
        // wave names at +4 (sine/triangle/square x.wav)
        for (k, name) in ["sine.wav", "triangle.wav", "square.wav"].iter().enumerate() {
            let at = 8 + 4 + 512 * k;
            d[at..at + name.len()].copy_from_slice(name.as_bytes());
        }
        let set = |d: &mut Vec<u8>, i: usize, v: f32| {
            let at = 8 + 0xE10 + 4 * i;
            d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        };
        for i in 0..212 {
            set(&mut d, i, 0.5);
        }
        set(&mut d, 4, 0.0);
        set(&mut d, 12, 0.5);
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(synth_from_gms(&d, 120.0, &mut s, &mut g));
        assert_eq!(s.osc[0].wave, Waveform::Sine);
        assert_eq!(s.osc[1].wave, Waveform::Triangle);
        assert!(g > 0.0);
        assert!(!synth_from_gms(&[0u8; 8], 120.0, &mut s, &mut g));
    }

    #[test]
    fn sakura_poi_bass_toxic_kepler() {
        // Sakura
        let mut floats = vec![0.2f32; 146];
        floats[1] = 0.5;
        let d = sslf(b"1rkS", 12, &floats);
        // tag is u32 at 8: sslf helper writes tag bytes "Skr1" LE = 0x536B7231 ok
        let mut s = SynthSettings::default();
        assert!(synth_from_sakura(&d, &mut s));
        assert_eq!(s.osc[0].wave, Waveform::Saw);
        assert_eq!(sakura_params(&d).unwrap().len(), 146);

        // PoiZone
        let mut pf = vec![0.5f32; 74];
        pf[18] = 0.5;
        let d = sslf(b"4reV", 12, &pf);
        let mut g = 0.0;
        assert!(synth_from_poi_zone(&d, &mut s, &mut g));
        assert!(s.cutoff > 20.0);

        // BassDrum
        let mut bf = vec![0.5f32; 23];
        bf[6] = 0.25;
        let d = sslf(b"1kiK", 0x50C, &bf);
        assert!(synth_from_bass_drum(&d, &mut s, &mut g));
        assert_eq!(s.osc[0].wave, Waveform::Sine);
        assert!(s.decay > 0.0);

        // Toxic: needs 0x204C + 301 floats; carrier p25.., filtermode at 300 raw
        let mut tf = vec![0.0f32; 301];
        tf[25] = 1.0;
        tf[103] = 0.8;
        tf[300] = 1.0;
        let d = sslf(b"2iBT", 0x204C, &tf);
        assert!(synth_from_toxic(&d, &mut s, &mut g));
        assert_eq!(s.filter_type, 0);
        assert!(s.ladder);

        // Kepler
        let mut kd = vec![0u8; 0x21 + 34 * 4];
        kd[12..16].copy_from_slice(&9u32.to_le_bytes());
        kd[16..24].copy_from_slice(b"Kepler-1");
        kd[0x1D..0x21].copy_from_slice(&34u32.to_le_bytes());
        for i in 0..34 {
            kd[0x21 + 4 * i..0x21 + 4 * i + 4].copy_from_slice(&0.5f32.to_le_bytes());
        }
        assert!(synth_from_kepler(&kd, &mut s, &mut g));
        assert_eq!(s.osc[0].wave, Waveform::Saw);
    }

    #[test]
    fn ogun_helpers_and_fallback() {
        let u = ogun_uniform(4, 0.0, 1.0, 42);
        assert_eq!(u.len(), 4);
        assert!(u.iter().all(|v| v.is_finite()));
        assert!(ogun_mix(123, 7) >= 0);
        // Ogun fallback (no readable maps -> waveform path inside zlib body with <82 envelopes)
        let mut body = vec![0u8; 64 * 4];
        let put = |body: &mut Vec<u8>, i: usize, v: i32| body[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut body, 0, 128);
        put(&mut body, 52, 6);
        put(&mut body, 8, -900);
        let mut state = 16u32.to_le_bytes().to_vec();
        state.extend_from_slice(&lynx_formats::inflate::zlib_stored(&body));
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(synth_from_ogun(&state, &mut s, &mut g));
        assert_eq!(s.osc[0].wave, Waveform::Sine); // fullness<=-800, richness<=3
        assert!(!synth_from_ogun(&[0u8; 8], &mut s, &mut g));
    }

    #[test]
    fn morphine_minimal() {
        // Build minimal Morphine state: SSLF, tags, 4 empty-ish generators, 2 blocks, master 0x5C4 floats
        fn gen_bytes() -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(b"0CVM");
            v.extend_from_slice(&0i32.to_le_bytes());
            v.extend_from_slice(b"MZH0");
            v.extend_from_slice(&0i32.to_le_bytes()); // zones=0
            v.extend_from_slice(&0i32.to_le_bytes());
            v.extend_from_slice(&0.0f32.to_le_bytes()); // mix at +4
            v.extend_from_slice(&[0u8; 4]);
            v
        }
        let mut d = b"SSLF".to_vec();
        d.extend_from_slice(&[0u8; 4]);
        d.extend_from_slice(b"0roM");
        d.extend_from_slice(b"0RPM");
        let g = gen_bytes();
        for _ in 0..4 {
            d.extend_from_slice(&(g.len() as u32).to_le_bytes());
            d.extend_from_slice(&g);
        }
        for _ in 0..2 {
            d.extend_from_slice(&0i32.to_le_bytes()); // size word (C++: o += 4 + u32At(o))
        }
        d.extend_from_slice(&0x5C4u32.to_le_bytes());
        for _ in 0..40 {
            d.extend_from_slice(&0.5f32.to_le_bytes());
        }
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(synth_from_morphine(&d, &mut s, &mut g), "morphine parse");
        let mut spec = [0.0f64; 128];
        spec[0] = 1.0;
        assert_eq!(wave_from_spectrum(&spec), Waveform::Sine);
    }

    // Derived from FlGenerators.cpp Sakura: the parameter reader rejects a non-finite
    // control while the synth clamps it, and both need the full tag and size.
    #[test]
    fn sakura_rejects_nonfinite_but_synth_clamps() {
        let base = sslf(b"1rkS", 12, &[0.2f32; 146]);
        assert!(sakura_params(&base).is_some());
        let mut bad = base.clone();
        bad[12 + 4 * 50..12 + 4 * 51].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(sakura_params(&bad).is_none());
        let mut s = SynthSettings::default();
        assert!(synth_from_sakura(&bad, &mut s)); // the synth clamps instead
        assert!(sakura_params(&base[..12 + 146 * 4 - 1]).is_none());
        let mut tag = base.clone();
        tag[8..12].copy_from_slice(&0u32.to_le_bytes());
        assert!(sakura_params(&tag).is_none());
    }

    // Derived from FlGenerators.cpp GMS: the Syn3 tag reads its parameters at 0xE04, and
    // "digital" is a square an octave up while "smooth sub" / "string" are triangles.
    #[test]
    fn gms_syn3_and_wave_names() {
        let size = 0xE04 + 212 * 4;
        let mut d = vec![0u8; 8 + size];
        d[0..4].copy_from_slice(b"SSLF");
        d[4..8].copy_from_slice(&(size as u32).to_le_bytes());
        d[8..12].copy_from_slice(&0x53796E33u32.to_le_bytes()); // Syn3
        for (k, name) in ["digital.wav", "smooth sub.wav", "string.wav"].iter().enumerate() {
            let at = 8 + 4 + 512 * k;
            d[at..at + name.len()].copy_from_slice(name.as_bytes());
        }
        for i in 0..212 {
            let at = 8 + 0xE04 + 4 * i;
            d[at..at + 4].copy_from_slice(&0.5f32.to_le_bytes());
        }
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(synth_from_gms(&d, 120.0, &mut s, &mut g));
        assert_eq!(s.osc[0].wave, Waveform::Square);
        assert_eq!((s.osc[1].wave, s.osc[2].wave), (Waveform::Triangle, Waveform::Triangle));
        assert_eq!((s.osc[0].octave, s.osc[1].octave), (1, 0)); // digital goes up an octave
    }

    // Derived from FlGenerators.cpp synthResonanceForQ / ogunUniform: both ends clamp, a
    // negative count is empty, lo == hi is flat, and the seed decides the sequence.
    #[test]
    fn resonance_and_uniform_edges() {
        assert_eq!(synth_resonance_for_q(0.0), synth_resonance_for_q(1e-3));
        assert_eq!(synth_resonance_for_q(0.0), 0.0); // the lower clamp
        assert_eq!(synth_resonance_for_q(1e9), 1.0); // the upper clamp
        assert!((synth_resonance_for_q(1.0) - ((2.0 - 1.0) / 1.9) as f32).abs() < 1e-6);
        assert!(synth_resonance_for_q(-1.0).is_finite());

        assert!(ogun_uniform(-3, 0.0, 1.0, 7).is_empty());
        assert!(ogun_uniform(5, 0.5, 0.5, 7).iter().all(|&v| v == 0.5));
        assert_eq!(ogun_uniform(4, 0.0, 1.0, 42), ogun_uniform(4, 0.0, 1.0, 42));
        assert_ne!(ogun_uniform(4, 0.0, 1.0, 42), ogun_uniform(4, 0.0, 1.0, 43));
    }

    // Derived from FlGenerators.cpp Kepler: the "Kepler-1" signature, count 34…64, and the
    // state long enough for that many parameters.
    #[test]
    fn kepler_count_and_signature_branches() {
        let header = |count: i32, sig: &[u8; 8]| {
            let mut kd = vec![0u8; 0x21];
            kd[12..16].copy_from_slice(&9u32.to_le_bytes());
            kd[16..24].copy_from_slice(sig);
            kd[0x1D..0x21].copy_from_slice(&count.to_le_bytes());
            kd
        };
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(!synth_from_kepler(&header(33, b"Kepler-1"), &mut s, &mut g));
        assert!(!synth_from_kepler(&header(65, b"Kepler-1"), &mut s, &mut g));
        assert!(!synth_from_kepler(&header(34, b"Kepler-1"), &mut s, &mut g)); // no parameters yet
        assert!(!synth_from_kepler(&header(34, b"Kepler-2"), &mut s, &mut g));
        let mut ok = header(34, b"Kepler-1");
        ok.extend_from_slice(&[0u8; 34 * 4]);
        assert!(synth_from_kepler(&ok, &mut s, &mut g));
    }

    // Derived from FlGenerators.cpp Ogun's segment modes and the envelope lookup ends.
    #[test]
    fn ogun_segment_modes() {
        assert_eq!(ogun_segment(0.5, 0, 0.0), 0.5);
        assert!(ogun_segment(0.5, 0, 5.0) > 0.5 && ogun_segment(0.5, 0, -5.0) < 0.5);
        assert_eq!(ogun_segment(0.3, 2, 5.0), 0.0); // stairs mode: flat
        assert_eq!((ogun_segment(0.1, 5, 0.0), ogun_segment(0.5, 5, 0.0)), (0.0, 1.0));
        assert_eq!(ogun_segment(0.3, 6, 1.0), 0.3); // count 0, positive: the plain ramp
        assert!((0.0..=1.0).contains(&ogun_segment(0.4, 6, -1.0)));
        assert!((ogun_segment(0.5, 7, 2.0) - 1.46875).abs() < 1e-12);
        assert_eq!(ogun_segment(0.25, 9, 0.0), 0.25); // unknown mode: the ramp

        assert_eq!(ogun_envelope_at(&[], 0.5), 0.0);
        let env = vec![
            OgunPoint { dx: 0.0, y: 0.2, tension: 0.0, mode: 0 },
            OgunPoint { dx: 1.0, y: 1.0, tension: 0.0, mode: 0 },
        ];
        assert_eq!(ogun_envelope_at(&env, 0.0), 0.2);
        assert_eq!(ogun_envelope_at(&env, 2.0), 1.0);
    }

    // Derived from FlGenerators.cpp drumSynthLiveSound: versions 3…8, indices below 120, and
    // the index-th length-prefixed name.
    #[test]
    fn drum_synth_live_sound_branches() {
        let state = |version: u32, index: u32, names: &[&str]| {
            let mut d = version.to_le_bytes().to_vec();
            d.extend_from_slice(&index.to_le_bytes());
            for n in names {
                d.push(n.len() as u8);
                d.extend_from_slice(n.as_bytes());
            }
            d
        };
        assert_eq!(drum_synth_live_sound(&state(3, 0, &["Kick"])), Some("Kick".to_string()));
        assert_eq!(drum_synth_live_sound(&state(8, 1, &["Kick", "Snare"])), Some("Snare".to_string()));
        assert_eq!(drum_synth_live_sound(&state(2, 0, &["Kick"])), None);
        assert_eq!(drum_synth_live_sound(&state(9, 0, &["Kick"])), None);
        assert_eq!(drum_synth_live_sound(&state(3, 120, &["Kick"])), None);
        assert_eq!(drum_synth_live_sound(&[3, 0, 0, 0, 0, 0, 0, 0]), None); // no name
        let mut cut = state(3, 0, &["Kick"]);
        cut.pop();
        assert_eq!(drum_synth_live_sound(&cut), None); // name past the end
        assert_eq!(drum_synth_live_sound(&state(3, 0, &[""])), None);
    }

    // Derived from FlGenerators.cpp Toxic's filter-mode switch: 0 is off, 1/2/3 map to the
    // three filter types; a non-finite mode reads as 0.
    #[test]
    fn toxic_filter_mode_branches() {
        let build = |mode: f32| {
            let mut tf = vec![0.0f32; 301];
            tf[25] = 1.0; // carrier 0
            tf[103] = 0.8;
            tf[15] = 0.5; // cutoff
            tf[17] = 0.5; // key track
            tf[300] = mode;
            sslf(b"2iBT", 0x204C, &tf)
        };
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(synth_from_toxic(&build(2.0), &mut s, &mut g));
        assert_eq!(s.filter_type, 1);
        assert!(s.ladder);
        assert!(synth_from_toxic(&build(3.0), &mut s, &mut g));
        assert_eq!(s.filter_type, 2);
        let mut s = SynthSettings::default();
        assert!(synth_from_toxic(&build(f32::NAN), &mut s, &mut g));
        assert_eq!((s.filter_type, s.cutoff, s.ladder), (0, 20000.0, false));
    }

    // Derived from tests.cpp plugin_state_decoders_survive_garbage: random blobs must not crash,
    // and whatever a generator accepts must give finite settings.
    #[test]
    fn garbage_states_never_panic() {
        fn next(seed: &mut u32) -> u32 {
            *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *seed >> 8
        }
        let mut seed = 77u32;
        for _ in 0..200 {
            let n = (next(&mut seed) % 600) as usize;
            let blob: Vec<u8> = (0..n).map(|_| (next(&mut seed) & 0xFF) as u8).collect();
            let mut s = SynthSettings::default();
            let mut g = 0.0;
            if synth_from_gms(&blob, 120.0, &mut s, &mut g) {
                assert!(s.cutoff.is_finite() && s.attack.is_finite() && g.is_finite());
            }
            if synth_from_ogun(&blob, &mut s, &mut g) {
                assert!(s.cutoff.is_finite() && s.attack.is_finite() && g.is_finite());
            }
            if synth_from_sakura(&blob, &mut s) {
                assert!(s.cutoff.is_finite() && s.attack.is_finite());
            }
            if synth_from_poi_zone(&blob, &mut s, &mut g) {
                assert!(s.cutoff.is_finite() && s.attack.is_finite() && g.is_finite());
            }
            if synth_from_bass_drum(&blob, &mut s, &mut g) {
                assert!(s.decay.is_finite() && s.pitch_env.amount.is_finite() && g.is_finite());
            }
            if synth_from_toxic(&blob, &mut s, &mut g) {
                assert!(s.cutoff.is_finite() && s.attack.is_finite() && g.is_finite());
            }
            if synth_from_kepler(&blob, &mut s, &mut g) {
                assert!(s.cutoff.is_finite() && s.attack.is_finite() && g.is_finite());
            }
            if synth_from_morphine(&blob, &mut s, &mut g) {
                assert!(s.cutoff.is_finite() && s.attack.is_finite() && g.is_finite());
            }
            // the lenient probes only need to survive
            let _ = sakura_params(&blob);
        }
    }
}
