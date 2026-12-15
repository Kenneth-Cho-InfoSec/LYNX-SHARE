//! Sytrus and Harmor -> SynthSettings converters, plus the Fruity Keyboard Controller
//! state, from `src/core/FlSytrus.cpp` (model/conversion parts only).

use lynx_core::song::channel::SynthSettings;
use lynx_core::song::values::{ChannelLfo, LfoTarget, ModEnvelope, SynthOscillator, Waveform};

const PI: f64 = 3.141592653589793;

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    failed: bool,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, failed: false }
    }
    fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.failed || n > self.data.len().saturating_sub(self.pos) {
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
        match self.raw(4) {
            Some(p) => f32::from_le_bytes(p.try_into().unwrap()),
            None => 0.0,
        }
    }
    fn f64(&mut self) -> f64 {
        match self.raw(8) {
            Some(p) => f64::from_le_bytes(p.try_into().unwrap()),
            None => 0.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Envelope {
    pub points: Vec<(f64, f64)>,
    pub tensions: Vec<f32>,
    pub curves: Vec<i32>,
    pub flags: i32,
    pub on: bool,
    pub sustain: i32,
    pub decay: i32,
}

fn read_envelope(r: &mut Reader, e: &mut Envelope) -> bool {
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
    r.i32();
    e.sustain = r.i32();
    !r.failed
}

#[derive(Clone, Debug)]
pub struct Articulator {
    pub env: Envelope,
    pub lfo: Envelope,
    pub knobs: [i32; 4],
    pub lfo_speed: i32,
    pub env_depth: f32,
    pub lfo_depth: f32,
}

impl Default for Articulator {
    fn default() -> Self {
        Self { env: Envelope { sustain: -1, decay: -1, ..Default::default() }, lfo: Envelope { sustain: -1, decay: -1, ..Default::default() }, knobs: [128, 128, 0, 128], lfo_speed: 0, env_depth: 1.0, lfo_depth: 0.0 }
    }
}

fn read_articulator(r: &mut Reader, a: &mut Articulator, maps: usize) -> bool {
    r.i32();
    r.i32();
    a.env_depth = r.f32();
    a.lfo_depth = r.f32();
    if !read_envelope(r, &mut a.env) {
        return false;
    }
    for k in a.knobs.iter_mut() {
        *k = r.i32();
    }
    let lfo_version_at = r.pos + 4;
    if !read_envelope(r, &mut a.lfo) {
        return false;
    }
    let lfo_version = if lfo_version_at + 4 <= r.data.len() { i32::from_le_bytes(r.data[lfo_version_at..lfo_version_at + 4].try_into().unwrap()) } else { 0 };
    a.lfo_speed = r.i32();
    r.raw(12);
    if lfo_version >= 3 {
        r.i32();
    }
    let mut map = Envelope::default();
    for _ in 0..maps {
        if !read_envelope(r, &mut map) {
            return false;
        }
    }
    !r.failed
}

#[derive(Clone, Debug, Default)]
struct Unit {
    p: [i32; 10],
    ratio: f64,
    offset_hz: f64,
    harmonics: Vec<f32>,
    phases: Vec<f32>,
    shape: i32,
    form: [i32; 5],
    half: bool,
    even: bool,
    absolute: bool,
    gibbs: bool,
    filter_kind: i32,
    art: Vec<Articulator>,
}

impl Unit {
    fn new() -> Self {
        Self { ratio: 1.0, form: [0, 0, 0, 0, 128], filter_kind: 3, ..Default::default() }
    }
}

struct SyState {
    version: i32,
    main: [i32; 200],
    mute: [u8; 162],
    porta: bool,
    alt_unison_pitch: bool,
    units: [Unit; 10],
}

impl Default for SyState {
    fn default() -> Self {
        Self {
            version: 0,
            main: [0; 200],
            mute: [0; 162],
            porta: false,
            alt_unison_pitch: false,
            units: Default::default(),
        }
    }
}

impl SyState {
    fn cell(&self, layer: usize, row: usize, col: usize) -> i32 {
        let i = layer * 81 + row * 9 + col;
        if self.mute[i] != 0 { 0 } else { self.main[3 + i] }
    }
}

fn curve(v: i32, full: f64) -> f64 {
    let g = (11.0f64.powf((v as f64 / full).abs().min(2.0)) - 1.0) / 10.0;
    if v < 0 { -g } else { g }
}

#[derive(Clone, Debug, Default)]
struct Adsr {
    a: f64,
    d: f64,
    s: f64,
    r: f64,
    peak: f64,
}

fn adsr_of(e: &Envelope, knobs: &[i32; 4], time_scale: f64) -> Adsr {
    let mut out = Adsr { s: 1.0, r: 0.01, peak: 1.0, ..Default::default() };
    if e.points.is_empty() {
        return out;
    }
    let mut t = Vec::with_capacity(e.points.len());
    let mut acc = 0.0;
    let mut peak = 0usize;
    for (i, &(dt, y)) in e.points.iter().enumerate() {
        acc += dt;
        t.push(acc);
        if y > e.points[peak].1 {
            peak = i;
        }
    }
    let last = e.points.len() - 1;
    let one_shot = e.sustain < 0 || e.sustain as usize > last;
    let sus = if one_shot { last } else { e.sustain as usize };
    let peak_level = e.points[peak].1.max(1e-6);
    out.peak = e.points[peak].1;
    out.a = t[peak] - t[0];
    if one_shot {
        out.d = t[last] - t[peak];
        out.s = e.points[last].1 / peak_level;
        out.r = out.d;
    } else {
        out.d = if sus > peak { t[sus] - t[peak] } else { 0.0 };
        out.s = e.points[sus].1 / peak_level;
        out.r = t[last] - t[sus];
    }
    let knob = |i: usize| knobs[i].clamp(0, 1024) as f64 / 128.0;
    out.a *= knob(0) * time_scale;
    out.d *= knob(1) * time_scale;
    out.r *= knob(3) * time_scale;
    out.s = (out.s + knobs[2].clamp(-128, 128) as f64 / 128.0).clamp(0.0, 1.0);
    out.a = out.a.min(20.0);
    out.d = out.d.min(20.0);
    out.r = out.r.clamp(0.003, 20.0);
    out
}

fn cutoff_hz(kind: i32, c_in: f64) -> f64 {
    let c = c_in.clamp(0.0, 1.0);
    let hz = match kind {
        0 => 22050.0 * 0.0396 * (26.0f64.powf(c) - 1.0),
        1 | 2 => 17640.0f64.min(22050.0 * (0.007 + 0.01324 * (76.0f64.powf(c) - 1.0))),
        3 | 11 => 44100.0 * (0.003 + 0.000665 * (1501.0f64.powf(c) - 1.0)),
        _ => 44100.0 * (0.0001 + 0.0004 * (1501.0f64.powf(c) - 1.0)),
    };
    hz.clamp(20.0, 20000.0)
}

fn set_pitch(osc: &mut SynthOscillator, semitones_in: f64) {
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
    osc.detune = ((semitones - whole as f64) * 100.0).clamp(-100.0, 100.0) as f32;
}

fn op_semitones(op: &Unit) -> f64 {
    if op.ratio <= 1e-6 {
        return 12.0 * (op.offset_hz.abs().max(1.0) / 261.63).log2();
    }
    let mut semis = 12.0 * op.ratio.log2();
    if op.offset_hz.abs() > 1e-6 {
        semis += 12.0 * (1.0 + op.offset_hz / (261.63 * op.ratio)).max(0.01).log2();
    }
    semis
}

fn wave_of(op: &Unit) -> Waveform {
    let n = op.harmonics.len().min(32);
    let mut a: Vec<f64> = Vec::with_capacity(n);
    let mut peak = 0.0f64;
    for k in 0..n {
        let h = op.harmonics[k];
        let v = if h.is_finite() { (h as f64).abs() } else { 0.0 };
        peak = peak.max(v);
        a.push(v);
    }
    let mut nonzero = 0;
    for x in a.iter_mut() {
        *x /= peak.max(1e-12);
        if *x > 0.02 {
            nonzero += 1;
        }
    }
    if peak <= 0.0 || (nonzero == 1 && !a.is_empty() && a[0] > 0.02) {
        let x = op.shape.clamp(0, 512);
        return if x == 0 {
            Waveform::Sine
        } else if x < 192 {
            Waveform::Triangle
        } else if x < 320 {
            Waveform::Saw
        } else {
            Waveform::Square
        };
    }
    let error = |kind: i32| -> f64 {
        let (mut ref_sum, mut sum, mut e) = (0.0, 0.0, 0.0);
        let mut refr = vec![0.0; a.len()];
        for k in 0..a.len() {
            let h = k as f64 + 1.0;
            let odd = k % 2 == 0;
            refr[k] = if kind == 0 {
                1.0 / h
            } else if !odd {
                0.0
            } else if kind == 1 {
                1.0 / h
            } else {
                1.0 / (h * h)
            };
            ref_sum += refr[k];
            sum += a[k];
        }
        for k in 0..a.len() {
            e += (a[k] / sum.max(1e-9) - refr[k] / ref_sum).abs();
        }
        e
    };
    let errors = [error(0), error(1), error(2)];
    let best = errors.iter().enumerate().min_by(|x, y| x.1.partial_cmp(y.1).unwrap()).unwrap().0;
    if errors[best] < 0.35 {
        return [Waveform::Saw, Waveform::Square, Waveform::Triangle][best];
    }
    let high: f64 = if a.len() > 4 { a[4..].iter().sum() } else { 0.0 };
    if high > 1.0 { Waveform::Saw } else { Waveform::Triangle }
}

fn operator_spectrum(op: &Unit, amplitude: &mut [f32; 256], phase: &mut [f32; 256]) -> bool {
    const SIZE: usize = 16384;
    if op.harmonics.is_empty() {
        return false;
    }
    let x = op.form[0].clamp(0, 512) as f64 / 128.0;
    let (mut m, mut d, mut t, mut pulse) = (1.0f64, 0.0f64, 0.0f64, 0.0f64);
    if x <= 1.0 {
        m = x;
        d = 0.5;
    } else if x <= 2.0 {
        d = (2.0 - x) / 2.0;
    } else if x <= 3.0 {
        t = x - 2.0;
    } else {
        t = 1.0;
        pulse = x - 3.0;
    }
    let base = |theta: f64| -> f64 {
        if pulse > 0.0 {
            return if theta < (1.0 - 0.75 * pulse) / 2.0 { 1.0 } else { -1.0 };
        }
        let u = (theta + d / 2.0).rem_euclid(1.0);
        let mut w = 0.0;
        if u < d {
            w = 2.0 * u / d - 1.0;
        } else {
            w = 1.0 - 2.0 * (u - d) / (1.0 - d).max(1e-12);
            if t > 0.0 {
                w = (if u < 0.5 { t } else { -t }) + (1.0 - t) * w;
            }
        }
        (1.0 - m) * (2.0 * PI * theta).sin() + m * w
    };
    let skew_a = (21.0f64.powf(op.form[2].clamp(0, 128) as f64 / 128.0) - 1.0) / 20.0;
    let skew_k = 1e9f64.powf(skew_a) - 1.0;
    let sine = op.form[3].clamp(0, 128) as f64 * 1.5 * PI / 128.0;
    let eval_partial = |c_in: f64| -> f64 {
        let mut c = c_in;
        if skew_k > 1e-9 {
            let phi = 2.0 * c;
            let delta = (phi - 1.0).abs();
            let bent = 1.0 - ((skew_k + 1.0).powf(1.0 - delta) - 1.0) / skew_k;
            c = (if phi <= 1.0 { 1.0 - bent } else { 1.0 + bent }) / 2.0;
        }
        let v = base(c.clamp(0.0, 0.999999));
        if sine > 0.0 { (v * sine).sin() } else { v }
    };
    let mut wave = vec![0.0f64; SIZE];
    for k in 0..op.harmonics.len() {
        let a = op.harmonics[k] as f64;
        if !a.is_finite() || a == 0.0 {
            continue;
        }
        let p = if k < op.phases.len() && op.phases[k].is_finite() { op.phases[k] as f64 } else { 0.0 };
        let harmonic = (k + 1) as f64;
        for i in 0..SIZE {
            let theta = i as f64 / SIZE as f64;
            let value = if op.half && op.even {
                let c = (harmonic * theta + p).rem_euclid(1.0);
                if c <= 0.5 { eval_partial(c) } else { 0.0 }
            } else if op.half {
                eval_partial((harmonic * theta + 2.0 * p).rem_euclid(1.0) / 2.0)
            } else if op.even {
                let c = (harmonic * theta + p / 2.0).rem_euclid(1.0);
                if c <= 0.5 { eval_partial(2.0 * c) } else { 0.0 }
            } else {
                eval_partial((harmonic * theta + p).rem_euclid(1.0))
            };
            wave[i] += a * value;
        }
    }
    let peak = wave.iter().fold(0.0f64, |m, &v| m.max(v.abs()));
    if peak <= 5.96e-8 {
        return false;
    }
    let ta = (21.0f64.powf((op.form[1].clamp(-128, 128) as f64).abs() / 128.0) - 1.0) / 20.0;
    let tk = (if op.form[1] < 0 { -1.0 } else { 1.0 }) * (9.99999984e17f64.powf(ta) - 1.0);
    for v in wave.iter_mut() {
        *v /= peak;
        if tk.abs() > 1e-9 {
            let u = v.abs();
            let curved = if tk > 0.0 {
                1.0 - ((tk + 1.0).powf(1.0 - u) - 1.0) / tk
            } else {
                (((-tk + 1.0).powf(u)) - 1.0) / -tk
            };
            *v = if *v < 0.0 { -curved } else { curved };
        }
        if op.absolute {
            *v = v.abs();
        }
    }
    // radix-2 FFT
    let mut re = wave.clone();
    let mut im = vec![0.0f64; SIZE];
    // bit reversal
    let mut j = 0usize;
    for i in 1..SIZE {
        let mut bit = SIZE >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= SIZE {
        let ang = -2.0 * PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < SIZE {
            let (mut wn_r, mut wn_i) = (1.0, 0.0);
            for k in 0..len / 2 {
                let ur = re[i + k];
                let ui = im[i + k];
                let vr = re[i + k + len / 2] * wn_r - im[i + k + len / 2] * wn_i;
                let vi = re[i + k + len / 2] * wn_i + im[i + k + len / 2] * wn_r;
                re[i + k] = ur + vr;
                im[i + k] = ui + vi;
                re[i + k + len / 2] = ur - vr;
                im[i + k + len / 2] = ui - vi;
                let nwr = wn_r * wr - wn_i * wi;
                wn_i = wn_r * wi + wn_i * wr;
                wn_r = nwr;
            }
            i += len;
        }
        len <<= 1;
    }
    let pre = op.form[4].clamp(0, 128);
    let cut = ((10.0f64.powf(10.0 * (0.65 + 0.35 * pre as f64 / 128.0)) - 1.0) * 1.6384e-6).round() as i32;
    for h in 1..=256usize {
        let (mut cr, mut ci) = (re[h], im[h]);
        if cut <= (SIZE / 2) as i32 && h as i32 >= cut {
            cr = 0.0;
            ci = 0.0;
        } else if cut <= (SIZE / 2) as i32 && op.gibbs && cut > 1 {
            let z = PI * h as f64 / (cut - 1) as f64;
            let f = z.sin() / z;
            cr *= f;
            ci *= f;
        }
        let mag = (cr * cr + ci * ci).sqrt();
        amplitude[h - 1] = (2.0 * mag / SIZE as f64 * PI / 2.0) as f32;
        let ph = ci.atan2(cr) / (2.0 * PI) + 0.25;
        phase[h - 1] = (ph - ph.floor()) as f32;
    }
    true
}

pub fn synth_from_sytrus(state: &[u8], bpm: f64, synth: &mut SynthSettings, gain: &mut f32) -> bool {
    let Some(s) = parse_sytrus2(state) else { return false };
    let beat_seconds = 60.0 / bpm.max(1.0);
    let time_scale = |e: &Envelope| if e.flags & 1 != 0 { beat_seconds } else { 1.0 };
    let op_volume = |i: usize| s.units[i].p[1] as f64 / 256.0;

    let mut filter_out = [0.0f64; 3];
    for f in (0..3).rev() {
        filter_out[f] = curve(s.cell(0, 6 + f, 8), 256.0);
        if f < 2 {
            filter_out[f] += curve(s.units[6 + f].p[9], 256.0) * filter_out[f + 1];
        }
    }
    let mut direct = [0.0f64; 6];
    let mut via_filter = [0.0f64; 6];
    for i in 0..6 {
        direct[i] = curve(s.cell(0, i, 8), 256.0) * op_volume(i);
        for f in 0..3 {
            via_filter[i] += curve(s.cell(0, 6 + f, i), 256.0) * filter_out[f] * op_volume(i);
        }
    }
    let amp = |i: usize| (direct[i] + via_filter[i]).abs();
    let mut order: Vec<usize> = (0..6).collect();
    order.sort_by(|&a, &b| amp(b).partial_cmp(&amp(a)).unwrap_or(std::cmp::Ordering::Equal));
    let mut carriers: Vec<usize> = Vec::new();
    for &i in &order {
        if amp(i) > 0.01 && carriers.len() < 3 {
            carriers.push(i);
        }
    }
    let mut out = SynthSettings::default();
    out.osc = [
        SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: 1.0, semitones: 0, pan: 0.0 },
        SynthOscillator::default(),
        SynthOscillator::default(),
    ];
    out.attack = 0.0;
    out.decay = 0.0;
    out.sustain = 1.0;
    out.release = 0.1;
    out.cutoff = 20000.0;
    out.porta = s.porta;
    let mut master_pitch = s.main[2].clamp(-48, 48) as f64;
    *gain = curve(s.main[0].clamp(0, 256), 128.0).clamp(0.0, 4.0) as f32;
    if carriers.is_empty() {
        *synth = out;
        return true;
    }
    let mut lowest = 0.0f64;
    for &i in &carriers {
        lowest = lowest.min(op_semitones(&s.units[i]) + master_pitch);
    }
    while lowest < -47.0 {
        lowest += 12.0;
        master_pitch += 12.0;
    }
    let mut fm_index = 0.0;
    let mut used_spectrum = false;
    let mut fm_modulator: i32 = -1;
    for k in 0..carriers.len() {
        let i = carriers[k];
        let op = &s.units[i];
        let mut osc = out.osc[k].clone();
        osc.wave = wave_of(op);
        if !used_spectrum {
            let rich = op.harmonics.iter().filter(|&&h| h.is_finite() && h.abs() > 1e-4).count();
            let plain_sine = rich <= 1 && op.form == [0, 0, 0, 0, 128] && !op.half && !op.even && !op.absolute;
            if !plain_sine {
                let (mut a, mut ph) = ([0.0f32; 256], [0.0f32; 256]);
                if operator_spectrum(op, &mut a, &mut ph) {
                    used_spectrum = true;
                    out.spectrum = a;
                    out.spectrum_phase = ph;
                    osc.wave = Waveform::Spectral;
                }
            }
        }
        set_pitch(&mut osc, op_semitones(op) + master_pitch);
        osc.level = amp(i).min(1.0) as f32;
        osc.pan = (2.0 * s.cell(0, i, 6) as f64 / 512.0).clamp(-1.0, 1.0) as f32;
        out.osc[k] = osc;

        let (mut fm, mut strongest, mut modulator) = (0.0f64, 0.0f64, -1i32);
        for j in 0..6 {
            if j == i {
                continue;
            }
            let g = (curve(s.cell(0, i, j), 256.0) * op_volume(j)).abs();
            fm += g;
            if g > strongest {
                strongest = g;
                modulator = j as i32;
            }
        }
        let feedback = curve(s.cell(0, i, i), 256.0).abs();
        if feedback > 0.3 && out.osc[k].wave == Waveform::Sine {
            out.osc[k].wave = Waveform::Saw;
        }
        if fm >= 0.15 && modulator >= 0 {
            let mj = modulator as usize;
            let ratio = s.units[mj].ratio / s.units[i].ratio.max(1e-6);
            let nearest = ratio.round();
            if (ratio - nearest).abs() < 0.02 && nearest >= 1.0 {
                if matches!(out.osc[k].wave, Waveform::Sine | Waveform::Triangle) {
                    out.osc[k].wave = if (nearest as i32) % 2 == 0 { Waveform::Square } else { Waveform::Saw };
                }
            } else if carriers.len() < 3 && out.osc[2].level == 0.0 {
                out.osc[2] = SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: (fm.min(1.0) as f32) * out.osc[k].level * 0.5, semitones: 0, pan: 0.0 };
                let p = op_semitones(&s.units[mj]) + master_pitch;
                set_pitch(&mut out.osc[2], p);
            }
            if k == 0 {
                fm_index = fm;
                fm_modulator = modulator;
            }
        }
    }
    // merged integer-multiple carriers into main spectrum
    if carriers.len() >= 2 && s.units[carriers[0]].ratio > 1e-6 && s.units[carriers[0]].offset_hz.abs() < 1e-6 {
        let fm_on = |i: usize| -> f64 {
            (0..6).filter(|&j| j != i).map(|j| (curve(s.cell(0, i, j), 256.0) * op_volume(j)).abs()).sum()
        };
        let mut sum_re = [0.0f64; 256];
        let mut sum_im = [0.0f64; 256];
        let mut add = |op: &Unit, multiple: i32, scale: f64, sum_re: &mut [f64; 256], sum_im: &mut [f64; 256]| -> bool {
            let (mut a, mut ph) = ([0.0f32; 256], [0.0f32; 256]);
            if !operator_spectrum(op, &mut a, &mut ph) {
                return false;
            }
            let mut h = 1i32;
            while h * multiple <= 256 {
                let ang = 2.0 * PI * ph[(h - 1) as usize] as f64;
                let mag = a[(h - 1) as usize] as f64 * scale;
                sum_re[(h * multiple - 1) as usize] += mag * ang.cos();
                sum_im[(h * multiple - 1) as usize] += mag * ang.sin();
                h += 1;
            }
            true
        };
        let main_level = (out.osc[0].level as f64).max(1e-6);
        let mut merged: Vec<usize> = Vec::new();
        if fm_on(carriers[0]) < 0.15 && add(&s.units[carriers[0]], 1, 1.0, &mut sum_re, &mut sum_im) {
            for k in 1..carriers.len() {
                let op = &s.units[carriers[k]];
                let m = op.ratio / s.units[carriers[0]].ratio;
                let multiple = m.round();
                if op.ratio <= 1e-6 || op.offset_hz.abs() > 1e-6 || multiple < 1.0 || (m - multiple).abs() > 1e-3 * multiple || (out.osc[k].pan - out.osc[0].pan).abs() > 0.02 || fm_on(carriers[k]) >= 0.15 {
                    continue;
                }
                if add(op, multiple as i32, out.osc[k].level as f64 / main_level, &mut sum_re, &mut sum_im) {
                    merged.push(k);
                }
            }
        }
        if !merged.is_empty() {
            for h in 0..256 {
                out.spectrum[h] = (sum_re[h] * sum_re[h] + sum_im[h] * sum_im[h]).sqrt() as f32;
                let mut p = sum_im[h].atan2(sum_re[h]) / (2.0 * PI);
                if p < 0.0 {
                    p += 1.0;
                }
                out.spectrum_phase[h] = p as f32;
            }
            out.osc[0].wave = Waveform::Spectral;
            for &k in merged.iter().rev() {
                out.osc[k] = SynthOscillator::default();
                if k < carriers.len() {
                    // carriers list is only used for counts below; mark removed by clearing via a parallel approach
                }
            }
            // compact oscillators: move non-empty up
            for k in 0..3 {
                if out.osc[k].level == 0.0 {
                    for j in k + 1..3 {
                        if out.osc[j].level > 0.0 {
                            out.osc.swap(k, j);
                            break;
                        }
                    }
                }
            }
            let merged_vals: Vec<usize> = merged.iter().map(|&mk| carriers[mk]).collect();
            carriers.retain(|ci| !merged_vals.contains(ci));
            if carriers.is_empty() {
                carriers.push(0);
            }
        }
    }
    if carriers.len() < 3 && !carriers.is_empty() {
        let i = carriers[0];
        for j in 0..6 {
            if j != i && curve(s.cell(1, i, j), 256.0).abs() >= 0.2 {
                out.am = true;
                out.ring = true;
                out.osc[2] = SynthOscillator { wave: Waveform::Sine, octave: 0, detune: 0.0, level: curve(s.cell(1, i, j), 256.0).abs().min(1.0) as f32, semitones: 0, pan: 0.0 };
                let p = op_semitones(&s.units[j]) + master_pitch;
                set_pitch(&mut out.osc[2], p);
                break;
            }
        }
    }
    let main_idx = carriers[0];
    let main_unit = &s.units[main_idx];
    if main_unit.art.len() > 1 && main_unit.art[1].env.on {
        let vol = &main_unit.art[1];
        let adsr = adsr_of(&vol.env, &vol.knobs, time_scale(&vol.env));
        let global = |i: usize| s.main[165 + i].clamp(0, 1024) as f64 / 128.0;
        out.attack = (adsr.a * global(0)).min(20.0) as f32;
        out.decay = (adsr.d * global(1)).min(20.0) as f32;
        out.sustain = adsr.s as f32;
        out.release = (adsr.r * global(3)).clamp(0.003, 20.0) as f32;
        for o in &mut out.osc {
            o.level = (o.level as f64 * adsr.peak).clamp(0.0, 1.0) as f32;
        }
    } else {
        out.attack = 0.002;
        out.release = 0.01;
    }
    let total: f64 = carriers.iter().map(|&i| amp(i)).sum();
    let filtered: f64 = carriers.iter().map(|&i| via_filter[i].abs()).sum();
    let mut has_filter = false;
    for f in 0..3 {
        if !(filtered >= 0.5 * total) {
            break;
        }
        let unit = &s.units[6 + f];
        let mode = unit.p[0].clamp(0, 5);
        let fed = carriers.iter().any(|&i| s.cell(0, 6 + f, i) != 0);
        if mode == 0 || !fed || filter_out[f].abs() < 1e-4 {
            continue;
        }
        let kind = unit.filter_kind.clamp(0, 12);
        let lynx_type = match kind {
            1 | 3 | 11 => 0,
            2 | 6 => 2,
            4 => 1,
            5 => 3,
            0 => {
                let (low, band, high) = (unit.p[4], unit.p[5], unit.p[6]);
                if low >= band && low >= high { 0 } else if band >= high { 1 } else { 2 }
            }
            _ => -1,
        };
        if lynx_type < 0 {
            break;
        }
        let c = unit.p[2].clamp(0, 256) as f64 / 256.0;
        let r = unit.p[3].clamp(0, 256) as f64 / 256.0;
        const STAGES: [i32; 6] = [1, 1, 2, 3, 2, 3];
        let stage_factor = 0.9f64.powi(STAGES[mode as usize] - 1);
        if kind == 0 {
            out.resonance = (0.8 * r).clamp(0.0, 0.95) as f32;
        } else {
            let q = if kind <= 2 { 1.0 + 0.049 * (1001.0f64.powf(r) - 1.0) } else { 0.1 + 0.02495 * (2001.0f64.powf(r) - 1.0) };
            out.resonance = ((q - 0.707) / 8.0).clamp(0.0, 0.95) as f32;
        }
        out.filter_type = lynx_type;
        let cut_art = &unit.art[2];
        let depth = unit.p[1].clamp(0, 256) as f64 / 128.0;
        if cut_art.env.on && !cut_art.env.points.is_empty() && depth > 0.0 {
            let adsr = adsr_of(&cut_art.env, &cut_art.knobs, time_scale(&cut_art.env));
            let start = cut_art.env.points[0].1;
            let peak = cut_art.env.points.iter().map(|p| p.1).fold(start, f64::max);
            let at = |level: f64| cutoff_hz(kind, c + depth * (level - 0.5));
            let sus_level = adsr.s * peak;
            let base = at(start.min(sus_level));
            let top = at(peak);
            let sus_hz = at(sus_level);
            let octaves = (top / base).log2();
            out.cutoff = (base * stage_factor).clamp(20.0, 20000.0) as f32;
            if octaves > 0.05 {
                out.filter_env = ModEnvelope {
                    amount: octaves.min(10.0) as f32,
                    attack: adsr.a as f32,
                    hold: 0.0,
                    decay: adsr.d as f32,
                    sustain: ((sus_hz / base).log2() / octaves).clamp(0.0, 1.0) as f32,
                    release: adsr.r as f32,
                    shape: 0,
                };
            }
        } else {
            out.cutoff = (cutoff_hz(kind, c) * stage_factor).clamp(20.0, 20000.0) as f32;
        }
        has_filter = true;
        break;
    }
    if fm_index >= 0.15 && fm_modulator >= 0 && carriers.len() == 1 && !out.am {
        let mod_op = &s.units[fm_modulator as usize];
        out.osc[0].wave = wave_of(&s.units[main_idx]);
        out.osc[2] = SynthOscillator { wave: wave_of(mod_op), octave: 0, detune: 0.0, level: 1.0, semitones: 0, pan: 0.0 };
        let p = op_semitones(mod_op) + master_pitch;
        set_pitch(&mut out.osc[2], p);
        out.fm = (4.0 * fm_index).min(8.0) as f32;
        if mod_op.art.len() > 1 && mod_op.art[1].env.on {
            let mv = &mod_op.art[1];
            let adsr = adsr_of(&mv.env, &mv.knobs, time_scale(&mv.env));
            if adsr.s < 0.98 {
                out.fm_decay = (adsr.d * 2.0).clamp(0.01, 20.0) as f32;
                out.fm_sustain = adsr.s as f32;
            }
        }
    } else if fm_index >= 0.15 && fm_modulator >= 0 && (!has_filter || (out.filter_type == 0 && out.filter_env.amount == 0.0)) {
        let octaves = (4.0 * fm_index).min(6.0);
        let mod_vol = &s.units[fm_modulator as usize].art[1];
        if mod_vol.env.on {
            let adsr = adsr_of(&mod_vol.env, &mod_vol.knobs, time_scale(&mod_vol.env));
            if !has_filter {
                out.cutoff = 400.0;
            }
            out.filter_env = ModEnvelope {
                amount: octaves as f32,
                attack: adsr.a as f32,
                hold: 0.0,
                decay: adsr.d.max(0.02) as f32,
                sustain: adsr.s as f32,
                release: adsr.r as f32,
                shape: 0,
            };
        } else if !has_filter {
            out.cutoff = (400.0 * 2.0f64.powf(octaves)).clamp(20.0, 20000.0) as f32;
        }
    }
    if main_unit.art.len() > 3 {
        let pitch = &main_unit.art[3];
        if pitch.env.on && pitch.env.points.len() >= 2 {
            let start = pitch.env.points[0].1;
            let semis = (start - 0.5) * 2.0 * main_unit.p[2].clamp(0, 4800) as f64 / 100.0;
            if semis.abs() > 0.1 {
                let (mut t, mut settle) = (0.0, 0.0);
                for p in &pitch.env.points {
                    t += p.0;
                    settle = t;
                    if (p.1 - 0.5).abs() < 0.02 {
                        break;
                    }
                }
                out.pitch_env = ModEnvelope {
                    amount: semis.clamp(-48.0, 48.0) as f32,
                    attack: 0.0,
                    hold: 0.0,
                    decay: (settle * time_scale(&pitch.env)).min(20.0) as f32,
                    sustain: 0.0,
                    release: 0.05,
                    shape: 0,
                };
            }
        }
    }
    let lfo_from = |a: &Articulator, amount: f32| -> ChannelLfo {
        let mut lfo = ChannelLfo::default();
        let speed = a.lfo_speed.clamp(512, 65536);
        lfo.period = (625.0 / (10001.0f64.powf(speed as f64 / 65536.0) - 1.0)).clamp(0.01, 600.0) as f32;
        lfo.sync = a.lfo.flags & 1 != 0;
        lfo.global = a.lfo.flags & 2 != 0;
        lfo.amount = amount;
        lfo
    };
    let depth_of = |a: &Articulator| if a.lfo_depth.is_finite() { (a.lfo_depth as f64).abs().clamp(0.0, 1.0) } else { 0.5 };
    if main_unit.art.len() > 3 {
        if main_unit.art[1].lfo.on {
            out.lfo[LfoTarget::Volume as usize] = lfo_from(&main_unit.art[1], (0.5 * depth_of(&main_unit.art[1])) as f32);
        }
        if main_unit.art[3].lfo.on {
            out.lfo[LfoTarget::Pitch as usize] = lfo_from(&main_unit.art[3], (main_unit.p[2].clamp(0, 4800) as f64 / 100.0 * depth_of(&main_unit.art[3])) as f32);
        }
        if main_unit.art[0].lfo.on {
            out.lfo[LfoTarget::Pan as usize] = lfo_from(&main_unit.art[0], depth_of(&main_unit.art[0]) as f32);
        }
    }
    for f in 0..3 {
        if has_filter {
            let u = &s.units[6 + f];
            if u.p[0] != 0 && u.art.len() > 2 && u.art[2].lfo.on {
                out.lfo[LfoTarget::Cutoff as usize] = lfo_from(&u.art[2], (3.0 * depth_of(&u.art[2])) as f32);
                break;
            }
        }
    }
    let unison = s.main[173].clamp(1, 9);
    if unison >= 2 && carriers.len() == 1 && !out.am && out.fm > 0.0 {
        let pv = s.main[176].clamp(0, 256) as f64 / 256.0;
        let spread = if s.alt_unison_pitch { (41.0f64.powf(pv) - 1.0) * 1.875 } else { (11.0f64.powf(pv) - 1.0) * 5.0 };
        let spread = spread.max(5.0);
        let pan = s.main[174].clamp(0, 128) as f32 / 128.0;
        out.osc[1] = out.osc[0].clone();
        let lv = (out.osc[0].level * 0.75).min(1.0);
        out.osc[0].level = lv;
        out.osc[1].level = lv;
        out.osc[1].detune = (out.osc[0].detune + spread as f32).clamp(-100.0, 100.0);
        out.osc[0].detune = (out.osc[0].detune - spread as f32).clamp(-100.0, 100.0);
        out.osc[0].pan = (out.osc[0].pan - pan).clamp(-1.0, 1.0);
        out.osc[1].pan = (out.osc[1].pan + pan).clamp(-1.0, 1.0);
    } else if unison >= 2 && carriers.len() == 1 && !out.am {
        let pv = s.main[176].clamp(0, 256) as f64 / 256.0;
        let spread = if s.alt_unison_pitch { (41.0f64.powf(pv) - 1.0) * 1.875 } else { (11.0f64.powf(pv) - 1.0) * 5.0 };
        let spread = spread.max(5.0);
        let pan = s.main[174].clamp(0, 128) as f32 / 128.0;
        let base = out.osc[0].clone();
        let level = (base.level / 3.0 * 1.5).min(1.0);
        for k in 0..3 {
            out.osc[k] = base.clone();
            out.osc[k].level = level;
        }
        out.osc[1].detune = (base.detune + spread as f32).clamp(-100.0, 100.0);
        out.osc[1].pan = (base.pan + pan).clamp(-1.0, 1.0);
        out.osc[2].detune = (base.detune - spread as f32).clamp(-100.0, 100.0);
        out.osc[2].pan = (base.pan - pan).clamp(-1.0, 1.0);
    }
    for o in &out.osc {
        if !o.level.is_finite() || !o.detune.is_finite() || !o.pan.is_finite() {
            return false;
        }
    }
    *synth = out;
    true
}

fn parse_sytrus2(blob: &[u8]) -> Option<SyState> {
    if blob.len() < 8 {
        return None;
    }
    let mut version = u32::from_le_bytes(blob[0..4].try_into().unwrap());
    if version > 0xFFFF {
        version >>= 16;
    }
    if version > 64 {
        return None;
    }
    let v = version as i32;
    let body: Vec<u8> = if v >= 5 {
        lynx_formats::inflate::inflate_zlib(&blob[4..], false, 4 << 20)?
    } else {
        blob[4..].to_vec()
    };
    let mut s = SyState { version: v, units: std::array::from_fn(|_| Unit::new()), ..Default::default() };
    let mut r = Reader::new(&body);
    let main_size = 962usize - if v < 1 { 9 } else { 0 } - if v < 2 { 162 } else { 0 };
    let main = r.raw(main_size)?.to_vec();
    let ncopy = (main_size / 4 * 4).min(200 * 4);
    for i in 0..ncopy / 4 {
        s.main[i] = i32::from_le_bytes(main[4 * i..4 * i + 4].try_into().unwrap());
    }
    if v >= 2 && main.len() >= 0x320 + 162 {
        s.mute.copy_from_slice(&main[0x320..0x320 + 162]);
    }
    if v > 3 {
        r.i32();
    }
    if v > 5 {
        r.u8();
    }
    if v > 6 {
        r.u8();
    }
    if v > 12 {
        r.u8();
    }
    if v > 13 {
        let k = 1 + if v > 14 { 4 } else { 0 } + if v > 17 { 3 } else { 0 } + if v > 18 { 1 } else { 0 };
        if let Some(flags) = r.raw(k).map(|x| x.to_vec()) {
            if k > 1 {
                s.porta = flags[1] != 0;
            }
            if k > 8 {
                s.alt_unison_pitch = flags[8] != 0;
            }
        }
    }
    r.raw(3 * 23);
    if v >= 10 {
        r.raw(0x25 + if v > 10 { 1 } else { 0 });
    }
    if v > 2 {
        r.i32();
        r.raw(3 * 4 * if v > 13 { 4 } else { 3 });
    }
    if v < 0x17 {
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
    for u in 0..10 {
        if r.failed {
            return None;
        }
        // take unit out temporarily via index operations on fields (avoid borrow issues by working on clones is wasteful; use direct field access)
        for pi in 0..10 {
            let pv = r.i32();
            s.units[u].p[pi] = pv;
        }
        if u < 6 {
            let block_size = if v < 8 { 0xE7 } else if v < 0x11 { 0x428 } else { 0x828 };
            let op = r.raw(block_size)?.to_vec();
            let ratio = i32::from_le_bytes(op[0..4].try_into().unwrap());
            let offset = i32::from_le_bytes(op[4..8].try_into().unwrap());
            s.units[u].ratio = ratio as f64 / 20000.0;
            s.units[u].offset_hz = offset as f64 / 100.0;
            let (harmonics_at, count) = if v < 8 { (8usize, 24usize) } else if v < 0x11 { (0xC, 128) } else { (0xC, 256) };
            s.units[u].harmonics = (0..count).map(|k| f32::from_le_bytes(op[harmonics_at + 4 * k..harmonics_at + 4 * k + 4].try_into().unwrap())).collect();
            if v >= 0x11 {
                s.units[u].shape = i32::from_le_bytes(op[0x80C..0x810].try_into().unwrap());
                for i in 0..5 {
                    s.units[u].form[i] = i32::from_le_bytes(op[0x80C + 4 * i..0x80C + 4 * i + 4].try_into().unwrap());
                }
                s.units[u].half = op[0x820] != 0;
                s.units[u].even = op[0x821] != 0;
                s.units[u].absolute = op[0x822] != 0;
                s.units[u].phases = (0..count).map(|k| f32::from_le_bytes(op[0x40C + 4 * k..0x40C + 4 * k + 4].try_into().unwrap())).collect();
            }
        } else if u < 9 {
            let f = r.raw(if v < 9 { 0x29 } else { 0x30 })?.to_vec();
            if v >= 9 {
                s.units[u].filter_kind = i32::from_le_bytes(f[0x2C..0x30].try_into().unwrap());
            }
            let mut shaper = Envelope::default();
            if !read_envelope(&mut r, &mut shaper) {
                return None;
            }
            if v >= 12 {
                r.u8();
            }
        }
        let nart = if u < 6 { 6 } else if u < 9 { 8 } else { 2 };
        s.units[u].art = (0..nart).map(|_| Articulator::default()).collect();
        for ai in 0..nart {
            let mut a = Articulator::default();
            if !read_articulator(&mut r, &mut a, 6) {
                return None;
            }
            s.units[u].art[ai] = a;
        }
    }
    if r.failed { None } else { Some(s) }
}

// ---------------------------------------------------------------- Harmor
fn shaping_at(e: &Envelope, x_in: f64) -> f64 {
    if e.points.is_empty() {
        return 0.25;
    }
    let total: f64 = e.points.iter().map(|p| p.0).sum();
    if total <= 0.0 {
        return e.points[0].1;
    }
    let x = x_in * total;
    let mut start = 0.0;
    for j in 1..e.points.len() {
        let end = start + e.points[j].0;
        if x <= end || j + 1 == e.points.len() {
            let t = if e.points[j].0 > 0.0 { ((x - start) / e.points[j].0).clamp(0.0, 1.0) } else { 1.0 };
            let tension = if j < e.tensions.len() { e.tensions[j] as f64 } else { 0.0 };
            let mode = if j < e.curves.len() { e.curves[j] } else { 0 };
            let (a, b) = (e.points[j - 1].1, e.points[j].1);
            let n = ((1000001.0f64.powf(1.0 - 0.6 * tension.abs()) - 1.0) * 0.001).round();
            let mut f = t;
            match mode {
                2 => f = 0.0,
                5 => f = (t * 2.0 * (n + 1.0) - if tension < 0.0 { -0.5 } else { 0.5 }).round().rem_euclid(2.0),
                6 => {
                    if tension < 0.0 {
                        f = ((2.0 * PI * (t * (n + 0.5) + 0.75)).sin() + 1.0) / 2.0;
                    } else if n > 0.0 {
                        let u = t * (n + 0.5);
                        f = (2.0 * (u - u.floor()) - 1.0).abs();
                    }
                }
                7 => {
                    let u = if tension <= 0.0 { t } else { 1.0 - t };
                    f = t - ((u.powi(6)) - u) * tension;
                }
                9 => {
                    let g = if tension > 0.0 { (t * PI / 2.0).sin() } else { 1.0 - (t * PI / 2.0).cos() };
                    f = t - (t - g) * tension.abs();
                }
                _ => {
                    if tension.abs() > 1e-9 {
                        let k = 1000001.0f64.powf(tension.abs()) - 1.0;
                        f = if tension > 0.0 { 1.0 - ((k + 1.0).powf(1.0 - t) - 1.0) / k } else { (((k + 1.0).powf(t)) - 1.0) / k };
                    }
                }
            }
            return a + f * (b - a);
        }
        start = end;
    }
    e.points.last().unwrap().1
}

fn harmor_gain(x: f64) -> f64 {
    if x == 1.0 { 1.0 } else { (3.0f64.powf(x) - 1.0) / 2.0 }
}

#[derive(Default)]
struct HarmorPart {
    present: bool,
    p: Vec<i32>,
    filter_type: [i32; 2],
    resonance_type: [i32; 2],
    blend_mode: i32,
    partial_mode: i32,
    art: Vec<Articulator>,
    shaping: Vec<Envelope>,
}

pub fn synth_from_harmor(state: &[u8], synth: &mut SynthSettings, gain: &mut f32) -> bool {
    if state.len() < 12 {
        return false;
    }
    let mut r = Reader::new(state);
    let mut version = r.i32() as u32;
    if version > 0xFFFF {
        version >>= 16;
    }
    if !(11..=32).contains(&version) {
        return false;
    }
    let v = version as i32;
    let mask = r.i32() as u32;
    if mask & 1 == 0 {
        return false;
    }
    let mut parts: Vec<HarmorPart> = (0..2).map(|_| HarmorPart { resonance_type: [108, 108], partial_mode: 1, ..Default::default() }).collect();
    for k in 0..2 {
        if (mask >> k) & 1 == 0 {
            continue;
        }
        let size = r.i32() as u32 as usize;
        let start = r.pos;
        if r.failed || size > state.len().saturating_sub(start) {
            return false;
        }
        let part = &mut parts[k];
        let np = if v >= 16 { 386 } else { 385 };
        part.p = (0..np).map(|_| r.i32()).collect();
        r.raw(0x30);
        if let Some(misc) = r.raw(if v >= 11 { 0x4B } else { 0x47 }).map(|x| x.to_vec()) {
            part.filter_type[0] = i32::from_le_bytes(misc[52..56].try_into().unwrap());
            part.filter_type[1] = i32::from_le_bytes(misc[56..60].try_into().unwrap());
            part.resonance_type[0] = i32::from_le_bytes(misc[0x3C..0x40].try_into().unwrap());
            part.resonance_type[1] = i32::from_le_bytes(misc[0x40..0x44].try_into().unwrap());
            part.blend_mode = i32::from_le_bytes(misc[0..4].try_into().unwrap());
            part.partial_mode = i32::from_le_bytes(misc[0x1C..0x20].try_into().unwrap());
        }
        if r.failed {
            return false;
        }
        if v >= 16 {
            let mut arts = Vec::new();
            let mut ok = true;
            for _ in 0..43 {
                let mut a = Articulator::default();
                if !read_articulator(&mut r, &mut a, 9) {
                    ok = false;
                    break;
                }
                arts.push(a);
            }
            if ok {
                part.art = arts;
                let mut shaping = Vec::new();
                let mut ok2 = true;
                for _ in 0..26 {
                    let mut e = Envelope::default();
                    if !read_envelope(&mut r, &mut e) {
                        ok2 = false;
                        break;
                    }
                    shaping.push(e);
                }
                if ok2 {
                    part.shaping = shaping;
                }
            }
        }
        part.present = true;
        r.pos = start + size;
        r.failed = false;
    }
    let mut g = [0i32; 53];
    if mask & 4 != 0 {
        for x in g.iter_mut() {
            *x = r.i32();
        }
    }
    if r.failed {
        g = [0; 53];
    }
    let ab_mix = if mask & 4 != 0 && !r.failed { g[10].clamp(0, 1000) as f64 / 1000.0 } else { 0.5 };
    let main_pitch = g[14].clamp(-4800, 4800) as f64 / 100.0;

    let mut out = SynthSettings::default();
    out.osc = [
        SynthOscillator { wave: Waveform::Saw, octave: 0, detune: 0.0, level: 0.0, semitones: 0, pan: 0.0 },
        SynthOscillator { wave: Waveform::Saw, octave: 0, detune: 0.0, level: 0.0, semitones: 0, pan: 0.0 },
        SynthOscillator::default(),
    ];
    for k in 0..2 {
        if !parts[k].present {
            continue;
        }
        let p = &parts[k].p;
        let get = |i: usize| if i < p.len() { p[i] } else { 0 };
        let ratio = get(40).clamp(1000, 640000) as f64 / 10000.0 / get(41).clamp(1, 16) as f64;
        let semis = main_pitch + 12.0 * ratio.log2();
        let osc = &mut out.osc[k];
        osc.detune = 0.0;
        set_pitch(osc, semis);
        let mix = if k == 0 { 1.0 - ab_mix } else { ab_mix };
        osc.level = (harmor_gain((get(11) as f64).abs() / 1000.0) * harmor_gain(get(12).clamp(0, 2000) as f64 / 1000.0) * mix).clamp(0.0, 4.0) as f32;
    }
    if out.osc[0].level + out.osc[1].level < 0.01 {
        out.osc[0].level = 1.0;
    }
    let lead = if out.osc[0].level >= out.osc[1].level { 0 } else { 1 };
    // main part spectrum
    {
        let main = &parts[lead];
        let pget = |i: usize| if i < main.p.len() { main.p[i] } else { 0 };
        if main.shaping.len() == 26 && main.partial_mode >= 1 && (0..=4).contains(&main.blend_mode) && main.p.len() > 43 && pget(42) == 10000 * pget(43).max(1) {
            let m = (pget(4) as f64 / 1000.0).clamp(0.0, 1.0);
            for n in 1..=256usize {
                let x = (n - 1) as f64 / 515.0;
                let g1 = (4.0 * shaping_at(&main.shaping[2], x)).powi(2);
                let mut g2 = (4.0 * shaping_at(&main.shaping[3], x)).powi(2);
                match main.blend_mode {
                    1 => g2 = (g1 - g2).max(0.0),
                    2 => g2 = g1 * g2,
                    3 => g2 = g1.max(g2),
                    4 => g2 = g1.min(g2),
                    _ => {}
                }
                let local_eq = (4.0 * shaping_at(&main.shaping[0], (n as f64).log2() / 9.0)).powi(2);
                out.spectrum[n - 1] = (((1.0 - m) * g1 + m * g2) * local_eq / n as f64).clamp(0.0, 64.0) as f32;
                let ph = shaping_at(&main.shaping[1], x) - 0.5;
                out.spectrum_phase[n - 1] = (ph - ph.floor()) as f32;
            }
            out.osc[lead].wave = Waveform::Spectral;
        }
    }
    out.attack = 0.002;
    out.decay = 0.0;
    out.sustain = 1.0;
    out.release = 0.1;
    {
        let main = &parts[lead];
        if main.art.len() > 1 && main.art[1].env.on {
            let adsr = adsr_of(&main.art[1].env, &main.art[1].knobs, 1.0);
            out.attack = adsr.a as f32;
            out.decay = adsr.d as f32;
            out.sustain = (adsr.s * adsr.s) as f32;
            out.release = adsr.r as f32;
        }
    }
    // filter
    out.cutoff = 20000.0;
    {
        let main = &parts[lead];
        let pget = |i: usize| if i < main.p.len() { main.p[i] } else { 0 };
        let which: i32 = if pget(52) < 8192 { 0 } else if pget(64) < 8192 { 1 } else { -1 };
        if which >= 0 {
            let w = which as usize;
            let ty = main.filter_type[w];
            let lynx_type = match ty {
                0 | 4 | 8 | 9 | 10 | 11 | 12 | 13 => 0,
                1 | 5 | 16 => 1,
                2 | 6 => 3,
                3 | 7 => 2,
                _ => -1,
            };
            if lynx_type >= 0 {
                let freq = pget(if which == 0 { 52 } else { 64 }).clamp(0, 8192) as f64;
                let lo = 73.416f64.log2();
                let hi = 17739.7f64.log2();
                out.filter_type = lynx_type;
                out.cutoff = (2.0f64.powf(lo + freq / 8192.0 * (hi - lo))).clamp(20.0, 20000.0) as f32;
                out.key_track = (pget(if which == 0 { 55 } else { 67 }) as f64 / 1000.0).clamp(-2.0, 2.0) as f32;
                let res_amount = pget(if which == 0 { 57 } else { 69 }).clamp(0, 1000) as f64 / 1000.0;
                let code = main.resonance_type[w];
                let (mut peak, mut below) = (0.0f64, 0.0f64);
                match code {
                    100 => { peak = 6.0; below = -1.0; }
                    101 => peak = 6.25,
                    102 => peak = 5.8,
                    103 => peak = 6.9,
                    104 => peak = 5.4,
                    105 => peak = 6.2,
                    107 => peak = 2.168,
                    108 => { peak = 6.0; below = -0.8; }
                    110 | 111 => {
                        if main.shaping.len() == 26 {
                            let e = &main.shaping[(12 + code - 110) as usize];
                            let top = e.points.iter().map(|p| p.1).fold(0.0f64, f64::max);
                            peak = 24.0 * (top - 0.5);
                            below = 24.0 * (shaping_at(e, 0.0) - 0.5);
                        }
                    }
                    _ => {}
                }
                if res_amount > 0.0 && peak > below {
                    let bump = out.cutoff as f64 * 2.0f64.powf(pget(if which == 0 { 60 } else { 72 }).clamp(-2400, 2400) as f64 / 1200.0);
                    let x = ((bump.log2() - 32.7032f64.log2()) / 9.0).clamp(0.0, 1.0);
                    let mm = if main.shaping.len() == 26 { shaping_at(&main.shaping[20 + w], x).powi(2) } else { 1.0 };
                    let delta_db = 6.0206 * res_amount * mm * (peak - below);
                    let gv = 10.0f64.powf(delta_db / 20.0);
                    if gv > 1.0 {
                        let q = (gv * gv * (1.0 + (1.0 - 1.0 / (gv * gv)).sqrt()) / 2.0).sqrt();
                        out.resonance = ((2.0 - 1.0 / q) / 1.9).clamp(0.0, 1.0) as f32;
                    }
                }
                let amount = 2.0 * (hi - lo) * pget(if which == 0 { 56 } else { 68 }).clamp(-1000, 1000) as f64 / 1000.0;
                if amount.abs() > 0.01 && main.art.len() > 4 + w {
                    let art = &main.art[4 + w];
                    if art.env.on && !art.env.points.is_empty() {
                        let adsr = adsr_of(&art.env, &art.knobs, 1.0);
                        let start_level = art.env.points[0].1;
                        let peak = art.env.points.iter().map(|p| p.1).fold(start_level, f64::max);
                        let sus_level = adsr.s * peak;
                        let low = start_level.min(sus_level);
                        out.cutoff = (out.cutoff as f64 * 2.0f64.powf((low - 0.5) * amount)).clamp(20.0, 20000.0) as f32;
                        let span = (peak - low) * amount;
                        if span.abs() > 0.05 {
                            out.filter_env = ModEnvelope {
                                amount: span.clamp(-10.0, 10.0) as f32,
                                attack: adsr.a as f32,
                                hold: 0.0,
                                decay: adsr.d as f32,
                                sustain: ((sus_level - low) / (peak - low).max(1e-6)).clamp(0.0, 1.0) as f32,
                                release: adsr.r as f32,
                                shape: 0,
                            };
                        }
                    }
                }
            }
        }
        // unison
        let order = pget(34).clamp(1, 9);
        if order >= 2 {
            let n = order;
            let ty = pget(35).clamp(0, 4);
            let mut d: Vec<f64> = (0..n as usize)
                .map(|k| {
                    let mut base = (2.0 * k as f64 / (n - 1) as f64 - 1.0).abs();
                    if k % 2 == 1 {
                        base = -base;
                    }
                    if n % 2 == 1 && 2 * k > n as usize {
                        base = -base;
                    }
                    base
                })
                .collect();
            const J0: [f64; 9] = [0.306931, -0.28972, 0.392405, -0.223022, 0.508197, -0.236641, 0.43662, -0.348315, 0.274336];
            const J1: [f64; 9] = [0.890472, 1.076426, 0.911577, 1.102536, 1.034126, 1.166861, 0.853971, 1.206273, 1.0];
            if ty == 0 || ty == 1 {
                let mut mean = 0.0;
                for k in 0..n as usize {
                    d[k] = if ty == 0 { d[k] + J0[k] / (n - 1) as f64 } else { d[k] * J1[k] };
                    mean += d[k] / n as f64;
                }
                for v in d.iter_mut() {
                    *v -= mean;
                }
            }
            let spread = (41.0f64.powf(pget(38).clamp(0, 256) as f64 / 256.0) - 1.0) * 1.875;
            let pan_raw = pget(37).clamp(0, 256);
            let pan = if pan_raw <= 192 { pan_raw as f64 / 192.0 } else { 1.0 + (pan_raw - 192) as f64 * 0.046875 };
            let voice_gain = 1.0 - (3.0f64.powf(1.0 - 1.0 / n as f64) - 1.0) / 2.0;
            let free = if out.osc[1 - lead].level < 0.05 { 3 } else { 2 };
            let picks: Vec<usize> = if n as usize <= free {
                (0..n as usize).collect()
            } else if free == 3 {
                vec![0, n as usize / 2, n as usize - 1]
            } else {
                vec![0, n as usize - 1]
            };
            let energy = ((n as f64) / picks.len() as f64).sqrt();
            let source = out.osc[lead].clone();
            let slots = [lead, 2, 1 - lead];
            for (i, &k) in picks.iter().enumerate() {
                let mut voice = source.clone();
                voice.detune = (source.detune as f64 + d[k] * spread).clamp(-100.0, 100.0) as f32;
                voice.pan = ((2.0 * k as f64 / (n - 1) as f64 - 1.0) * pan).clamp(-1.0, 1.0) as f32;
                voice.level = (source.level as f64 * voice_gain * energy).min(4.0) as f32;
                out.osc[slots[i]] = voice;
            }
        }
    }
    out.porta = g[5] != 0;
    out.mono = g[4] != 0;
    let mut gv = if mask & 4 != 0 { harmor_gain(g[11].clamp(0, 2000) as f64 / 1000.0) } else { 1.0 };
    gv = gv.clamp(0.0, 4.0);
    if gv <= 0.0 {
        gv = 1.0;
    }
    *gain = gv as f32;
    *synth = out;
    true
}

// ---------------------------------------------------------------- Keyboard Controller
#[derive(Clone, Debug, PartialEq)]
pub struct KeyboardControllerData {
    pub keys: [f32; 132],
    pub note_off_value: f32,
    pub auto_release: bool,
}

pub fn parse_keyboard_controller(d: &[u8]) -> Option<KeyboardControllerData> {
    if d.len() < 553 {
        return None;
    }
    let version = u32::from_le_bytes(d[0..4].try_into().unwrap());
    if !(2..=3).contains(&version) {
        return None;
    }
    let mut keys = [0.0f32; 132];
    for i in 0..132 {
        let v = f32::from_le_bytes(d[12 + 4 * i..12 + 4 * i + 4].try_into().unwrap());
        keys[i] = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    }
    let nov = f32::from_le_bytes(d[548..552].try_into().unwrap());
    Some(KeyboardControllerData {
        keys,
        note_off_value: if nov.is_finite() { nov.clamp(0.0, 1.0) } else { 0.0 },
        auto_release: d[552] != 0,
    })
}

pub fn default_keyboard_controller() -> Vec<u8> {
    let mut s = vec![0u8; 553];
    s[0..4].copy_from_slice(&3u32.to_le_bytes());
    for k in 0..132 {
        let v = (k as f32 / 127.0).min(1.0);
        s[12 + 4 * k..12 + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
    }
    s[552] = 1;
    s
}

pub fn write_keyboard_controller(data: &KeyboardControllerData, state: &mut Vec<u8>) {
    if parse_keyboard_controller(state).is_none() {
        // FL's fresh block: version 3, smoothing 32 for attack and release
        *state = vec![0u8; 554];
        state[0..4].copy_from_slice(&3u32.to_le_bytes());
        state[4..8].copy_from_slice(&32i32.to_le_bytes());
        state[8..12].copy_from_slice(&32i32.to_le_bytes());
    }
    for i in 0..132 {
        let v = if data.keys[i].is_finite() { data.keys[i].clamp(0.0, 1.0) } else { 0.0 };
        state[12 + 4 * i..12 + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    let off = if data.note_off_value.is_finite() { data.note_off_value.clamp(0.0, 1.0) } else { 0.0 };
    state[548..552].copy_from_slice(&off.to_le_bytes());
    state[552] = if data.auto_release { 1 } else { 0 };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_env() -> Vec<u8> {
        // kind, version, n=0, flags, on, decay, loop, sustain
        let mut v = Vec::new();
        for x in [0i32, 0, 0, 0, 0, -1, -1, -1] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v
    }

    fn articulator() -> Vec<u8> {
        let mut v = vec![0u8; 16]; // version, ?, envDepth, lfoDepth
        v.extend_from_slice(&empty_env()); // env
        v.extend_from_slice(&[128i32.to_le_bytes(), 128i32.to_le_bytes(), 0i32.to_le_bytes(), 128i32.to_le_bytes()].concat()); // knobs
        v.extend_from_slice(&empty_env()); // lfo
        v.extend_from_slice(&[0u8; 16]); // speed etc
        for _ in 0..6 {
            v.extend_from_slice(&empty_env());
        }
        v
    }

    fn harmor_part() -> Vec<u8> {
        let mut part = Vec::new();
        for _ in 0..385 {
            part.extend_from_slice(&0i32.to_le_bytes());
        }
        let set = |part: &mut Vec<u8>, i: usize, v: i32| part[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        set(&mut part, 40, 10000);
        set(&mut part, 41, 1);
        set(&mut part, 11, 1000);
        set(&mut part, 12, 1000);
        part.extend_from_slice(&[0u8; 0x30]);
        part.extend_from_slice(&[0u8; 0x4B]);
        part
    }

    // An old Sytrus state (v1-v4): raw body, the 0xE7 operator block and the i32 info-text length.
    // The main block shrinks before v1/v2, and only v>2 has the extra word and EQ bytes.
    fn sytrus_layout_state(version: u32) -> Vec<u8> {
        let v = version as i32;
        let main_size = 962 - if v < 1 { 9 } else { 0 } - if v < 2 { 162 } else { 0 };
        let mut body = vec![0u8; main_size];
        body[0..4].copy_from_slice(&128i32.to_le_bytes()); // main gain
        if v > 3 {
            body.extend_from_slice(&0i32.to_le_bytes());
        }
        body.extend_from_slice(&[0u8; 3 * 23]);
        if v > 2 {
            body.extend_from_slice(&0i32.to_le_bytes());
            body.extend_from_slice(&[0u8; 3 * 4 * 3]);
        }
        body.extend_from_slice(&0i32.to_le_bytes()); // v<0x17: info text length
        for u in 0..10 {
            for _ in 0..10 {
                body.extend_from_slice(&0i32.to_le_bytes());
            }
            if u < 6 {
                body.extend_from_slice(&[0u8; 0xE7]); // the old operator block
            } else if u < 9 {
                body.extend_from_slice(&[0u8; 0x29]);
                body.extend_from_slice(&empty_env());
            }
            let nart = if u < 6 { 6 } else if u < 9 { 8 } else { 2 };
            for _ in 0..nart {
                body.extend_from_slice(&articulator());
            }
        }
        let mut blob = version.to_le_bytes().to_vec(); // v<5: the body is not zlib
        blob.extend_from_slice(&body);
        blob
    }

    fn sytrus_state() -> Vec<u8> {
        // version 17 (>=0x11) zlib body
        let mut body = vec![0u8; 962];
        // main[0]=128 gain, main[2]=0 pitch; cell(0,0,8) at main index 3+0*81+0*9+8=11 -> direct carrier 0
        let put = |body: &mut Vec<u8>, i: usize, v: i32| body[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut body, 0, 128);
        put(&mut body, 3 + 8, 256);
        put(&mut body, 1, 256); // op0 volume? main[1] unused here; unit p[1] set below
        // v17: after main: i32 if v>3, u8 x3 (v>5,>6,>12), flags k=1+4+3+0=8 (v>14,v>17? no: v=17 >14 yes, >17 no, >18 no -> 1+4=5)... compute in code: v>13: k=1+(v>14?4:0)+(v>17?3:0)+(v>18?1:0)=5
        body.extend_from_slice(&0i32.to_le_bytes());
        body.push(0);
        body.push(0);
        body.push(0);
        body.extend_from_slice(&[0u8; 5]); // flags
        body.extend_from_slice(&[0u8; 3 * 23]); // delays
        body.extend_from_slice(&[0u8; 0x26]); // reverb v>10
        body.extend_from_slice(&0i32.to_le_bytes()); // v>2 i32
        body.extend_from_slice(&[0u8; 3 * 4 * 4]); // EQ v>13
        body.extend_from_slice(&0i32.to_le_bytes()); // info text len (v<0x17)
        for u in 0..10 {
            for _ in 0..10 {
                body.extend_from_slice(&0i32.to_le_bytes());
            }
            if u == 0 {
                // patch unit 0 params: p[1]=256 volume — rewrite those bytes: they are the first 10 ints just written
                let at = body.len() - 10 * 4 + 4;
                body[at..at + 4].copy_from_slice(&256i32.to_le_bytes());
            }
            if u < 6 {
                let mut op = vec![0u8; 0x828];
                op[0..4].copy_from_slice(&20000i32.to_le_bytes()); // ratio 1.0
                // harmonics at 0xC: first = 1.0 (sine)
                op[0xC..0x10].copy_from_slice(&1.0f32.to_le_bytes());
                // shape/form at 0x80c: zeros, pre-filter 128
                op[0x80C + 16..0x80C + 20].copy_from_slice(&128i32.to_le_bytes());
                body.extend_from_slice(&op);
            } else if u < 9 {
                body.extend_from_slice(&[0u8; 0x30]);
                body.extend_from_slice(&empty_env()); // shaper
                body.push(0); // v>=12
            }
            let nart = if u < 6 { 6 } else if u < 9 { 8 } else { 2 };
            for _ in 0..nart {
                body.extend_from_slice(&articulator());
            }
        }
        let mut blob = 17u32.to_le_bytes().to_vec();
        blob.extend_from_slice(&lynx_formats::inflate::zlib_stored(&body));
        blob
    }

    #[test]
    fn sytrus_minimal_carrier() {
        let blob = sytrus_state();
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(synth_from_sytrus(&blob, 120.0, &mut s, &mut g), "sytrus parse");
        assert!(s.osc[0].level > 0.0);
        assert!(!synth_from_sytrus(&[0u8; 4], 120.0, &mut s, &mut g));
    }

    #[test]
    fn harmor_minimal_and_keyboard() {
        // version 11, mask=1 (part 0 only), size covers part
        let mut part = Vec::new();
        for _ in 0..385 {
            part.extend_from_slice(&0i32.to_le_bytes());
        }
        // p40 ratio numerator=10000 (idx40), p41=1, p11=1000, p12=1000, p52 big (filter open)
        let set = |part: &mut Vec<u8>, i: usize, v: i32| part[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        set(&mut part, 40, 10000);
        set(&mut part, 41, 1);
        set(&mut part, 11, 1000);
        set(&mut part, 12, 1000);
        set(&mut part, 52, 8192);
        set(&mut part, 64, 8192);
        part.extend_from_slice(&[0u8; 0x30]);
        part.extend_from_slice(&[0u8; 0x4B]); // misc
        let mut state = Vec::new();
        state.extend_from_slice(&11i32.to_le_bytes());
        state.extend_from_slice(&1i32.to_le_bytes()); // mask bit0
        state.extend_from_slice(&(part.len() as i32).to_le_bytes());
        state.extend_from_slice(&part);
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(synth_from_harmor(&state, &mut s, &mut g), "harmor parse");
        assert_eq!(s.osc[0].level, 0.5); // abMix default 0.5 (no globals block)
        assert!(!synth_from_harmor(&[0u8; 12], &mut s, &mut g));

        // keyboard controller roundtrip
        let mut st = default_keyboard_controller();
        let parsed = parse_keyboard_controller(&st).unwrap();
        assert_eq!(parsed.keys[127], 1.0);
        assert!(parsed.auto_release);
        let mut edited = parsed.clone();
        edited.keys[10] = 0.25;
        write_keyboard_controller(&edited, &mut st);
        assert_eq!(parse_keyboard_controller(&st).unwrap().keys[10], 0.25);
    }

    // Derived from FlSytrus.cpp parseKeyboardController / writeKeyboardController.
    #[test]
    fn keyboard_controller_clamps_and_writes_fls_fresh_block() {
        assert!(parse_keyboard_controller(&[]).is_none());
        let mut old = default_keyboard_controller();
        old[0..4].copy_from_slice(&1u32.to_le_bytes()); // v0/v1 have another layout
        assert!(parse_keyboard_controller(&old).is_none());

        let mut d = default_keyboard_controller();
        d[12..16].copy_from_slice(&f32::NAN.to_le_bytes());
        d[16..20].copy_from_slice(&(-2.0f32).to_le_bytes());
        d[20..24].copy_from_slice(&3.0f32.to_le_bytes());
        d[548..552].copy_from_slice(&f32::INFINITY.to_le_bytes());
        d[552] = 2;
        let p = parse_keyboard_controller(&d).unwrap();
        assert_eq!((p.keys[0], p.keys[1], p.keys[2]), (0.0, 0.0, 1.0)); // non-finite -> 0, clamped
        assert_eq!(p.note_off_value, 0.0);
        assert!(p.auto_release);

        let mut fresh = vec![9u8; 3];
        write_keyboard_controller(&p, &mut fresh);
        assert_eq!(fresh.len(), 554); // FL's fresh block is one byte longer
        assert_eq!(u32::from_le_bytes(fresh[0..4].try_into().unwrap()), 3);
        assert_eq!(i32::from_le_bytes(fresh[4..8].try_into().unwrap()), 32);
        assert_eq!(i32::from_le_bytes(fresh[8..12].try_into().unwrap()), 32);

        let mut valid = default_keyboard_controller();
        write_keyboard_controller(&p, &mut valid);
        assert_eq!(valid.len(), 553); // a readable block keeps its length
    }

    // Derived from FlSytrus.cpp Harmor's version word: a high word is dropped, then 11…32 is accepted,
    // and a mask without part 0 reads nothing.
    #[test]
    fn harmor_version_word_and_range() {
        let part = harmor_part();
        let make = |version: u32| {
            let mut state = version.to_le_bytes().to_vec();
            state.extend_from_slice(&1i32.to_le_bytes()); // mask: part 0
            state.extend_from_slice(&(part.len() as i32).to_le_bytes());
            state.extend_from_slice(&part);
            state
        };
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(synth_from_harmor(&make(11), &mut s, &mut g));
        assert!(synth_from_harmor(&make(0x000B_0000), &mut s, &mut g)); // the high word is dropped
        assert!(!synth_from_harmor(&make(10), &mut s, &mut g));
        assert!(!synth_from_harmor(&make(33), &mut s, &mut g));
        let mut no_part = make(11);
        no_part[4..8].copy_from_slice(&4i32.to_le_bytes()); // only the globals mask
        assert!(!synth_from_harmor(&no_part, &mut s, &mut g));
    }

    // Two Harmor parts (mask 3): both reach the oscillators.
    #[test]
    fn harmor_two_parts_both_sound() {
        let part = harmor_part();
        let mut state = 11u32.to_le_bytes().to_vec();
        state.extend_from_slice(&3i32.to_le_bytes());
        for _ in 0..2 {
            state.extend_from_slice(&(part.len() as i32).to_le_bytes());
            state.extend_from_slice(&part);
        }
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        assert!(synth_from_harmor(&state, &mut s, &mut g));
        assert!(s.osc[0].level > 0.0 && s.osc[1].level > 0.0);
        assert!(!synth_from_harmor(&state[..state.len() - 1], &mut s, &mut g));
    }

    // Old Sytrus states (v1-v4) are read, and a cut one is not.
    #[test]
    fn sytrus_old_layout_reads() {
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        for version in [1u32, 2, 3, 4] {
            let blob = sytrus_layout_state(version);
            assert!(synth_from_sytrus(&blob, 120.0, &mut s, &mut g), "sytrus v{version}");
            assert!(!synth_from_sytrus(&blob[..blob.len() - 1], 120.0, &mut s, &mut g), "cut v{version}");
        }
    }

    // Harmor globals (mask 4): the main pitch and A/B mix come from the 53-word block.
    #[test]
    fn harmor_globals_mask() {
        let part = harmor_part();
        let mut state = 11u32.to_le_bytes().to_vec();
        state.extend_from_slice(&5i32.to_le_bytes()); // part 0 + globals
        state.extend_from_slice(&(part.len() as i32).to_le_bytes());
        state.extend_from_slice(&part);
        let mut g = [0i32; 53];
        g[10] = 1000; // A/B mix
        g[14] = 1200; // main pitch: +12 semitones
        for v in g {
            state.extend_from_slice(&v.to_le_bytes());
        }
        let mut s = SynthSettings::default();
        let mut gain = 0.0;
        assert!(synth_from_harmor(&state, &mut s, &mut gain));
        assert_eq!(s.osc[0].octave, 1);
        assert_eq!(s.osc[0].semitones, 0);
    }

    // The reader must reject a cut state, not index past it.
    #[test]
    fn sytrus_truncated_states_are_rejected() {
        let blob = sytrus_state();
        let mut s = SynthSettings::default();
        let mut g = 0.0;
        for n in [0, 4, 8, blob.len() / 2] {
            assert!(!synth_from_sytrus(&blob[..n], 120.0, &mut s, &mut g), "prefix {n}");
        }
    }
}
