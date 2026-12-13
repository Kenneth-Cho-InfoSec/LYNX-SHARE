//! FL Studio's Toxic Biohazard. Port of `src/core/Toxic.{h,cpp}` (REA_rodada45).
//!
//! The plugin's raw saved state ("SSLF" + the TBi2 preset) is parsed into a `Patch`; the engine plays it with six
//! operators (up to eight unison lanes each) reading band-limited tables, phase-modulated through the FM matrix,
//! FL's 4-pole ladder, the sequencer/arpeggiator, then the output rack (distortion, two effect slots, EQ) and the
//! master gain. Float/double types and operation order follow the C++.

mod engine;
mod fx;

pub use engine::{Engine, Osc, Voice};
pub use fx::ToxicFxRack;

use std::sync::{Arc, OnceLock};

use crate::host_slide::{fmax64, fmin64};

pub(crate) use crate::il_fx_kit::i32_;

pub const PARAM_COUNT: usize = 340;
pub const CHUNK: usize = 64;
pub const VOICE_COUNT: usize = 32;
pub const MAX_LANES: usize = 48;
pub const BLOCK_LEN: usize = 128;
pub const STATE_SIZE: usize = 10050;
pub const PARAMS_AT: usize = 8 + 4 + 0x40 + 8192;
pub const DLL_SHA256: &str = "5c326637be38fcea7148e170b83e6bec8600c87f00fa774eb610ed68f136cb46";

// ------------------------------------------------------------------------------------------------------- parameter laws
pub fn acb(x: f32, lo: i32, hi: i32) -> i32 {
    let v = i32_(((hi - lo) as f32 * x + lo as f32) as f64);
    v.clamp(lo, hi)
}

/// FUN_18003d480, seconds
pub fn tlaw(x: f32) -> f64 {
    let mut d = x as f64;
    d = d * 50.0 * d * d * d;
    fmax64(d, 0.00101)
}

/// FUN_18003d4b0, Hz
pub fn shift_law(x: f32) -> f64 {
    let d = ((x + x) - 1.0) as f64;
    d * d * d * d * 4000.0 * d
}

pub fn lfo_amount_a(x: f32) -> f32 {
    acb(x, -99, 100) as f32 * 0.00999999978
}

pub fn lfo_amount_b(x: f32) -> f32 {
    let mut i = -99 - i32_((x * -199.0) as f64);
    if i as f64 > 100.0 {
        i = 100;
    }
    if (i as f32) < -99.0 {
        i = -99;
    }
    i as f32 * 0.00999999978
}

pub fn fm_cell(x: f32) -> f32 {
    let v = x * 100.0;
    let c = (i32_(v as f64) as f64 * 0.01) as f32;
    c * c
}

// constructor values of the 340 raw parameters
pub fn defaults() -> [f32; PARAM_COUNT] {
    let mut d = [0.0f32; PARAM_COUNT];
    const HEAD: [f32; 31] = [
        0.5, 0.0, 0.5, 0.0, 1.0, 1.0, 0.0, 0.0, 0.2, 0.0, 0.0, 0.5, 0.0, 0.4, 0.4, 0.5, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.5, 0.0,
        1.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    ];
    d[..31].copy_from_slice(&HEAD);
    let fill = |d: &mut [f32; PARAM_COUNT], from: usize, count: usize, v: f32| d[from..from + count].fill(v);
    fill(&mut d, 31, 18, 0.5); // coarse, fine, frequency shift
    fill(&mut d, 49, 6, 1.0); // free run
    fill(&mut d, 61, 6, 1.0); // velocity sensitivity
    fill(&mut d, 79, 6, 1.0); // decay
    fill(&mut d, 85, 6, 1.0); // sustain
    fill(&mut d, 91, 6, 1.0); // release
    fill(&mut d, 97, 6, 0.5); // pan
    d[103] = 1.0; // O1 mix
    fill(&mut d, 145, 12, 0.5); // LFO amounts
    d[162] = 0.25; // sequencer steps
    fill(&mut d, 228, 8, 0.5); // EQ bands
    const FX: [f32; 58] = [
        0.0, 0.0, 0.22, 0.22, 0.8, 0.8, 1.0, 1.0, 0.15, 0.15, 0.8, 0.8, 1.0, 1.0, 1.0, 1.0, 0.55, 0.55, 0.2, 0.2, 0.4, 0.4, 0.5, 0.5, 0.5,
        0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.6, 0.6, 0.24, 0.24, 0.2, 0.2, 0.5, 0.5, 0.35, 0.35, 1.0, 1.0, 0.4, 0.4, 1.0, 1.0, 0.4, 0.4, 0.4,
        0.4, 0.5, 0.5, 0.5, 0.5, 0.7, 0.7,
    ];
    d[236..236 + 58].copy_from_slice(&FX);
    const INTERNAL: [f32; 12] = [0.0, 0.175, 0.0, 1.0, 0.0, 1.0, 0.0, 8.0, 0.0, 0.0, 0.0, 0.0];
    d[294..294 + 12].copy_from_slice(&INTERNAL);
    fill(&mut d, 306, 8, 1.0); // waves
    d[314] = 1.0; // effect slot 1 type
    fill(&mut d, 332, 8, 0.5); // modulation amounts
    d
}

// ------------------------------------------------------------------------------------------------------- state
#[derive(Clone)]
pub struct Spectrum {
    pub amp: [f32; 128],
    pub phase: [f32; 128], // phase in cycles
}

impl Default for Spectrum {
    fn default() -> Self {
        Self { amp: [0.0; 128], phase: [0.0; 128] }
    }
}

#[derive(Clone)]
pub struct Patch {
    pub p: [f32; PARAM_COUNT],
    pub drawn: [Spectrum; 8], // wave 0 of operators 1…6 and LFOs 1/2
    pub link: [u8; 294],      // the CC link map: parameter -> MIDI CC, 0xFF = none (§2.1)
}

impl Default for Patch {
    fn default() -> Self {
        Self { p: [0.0; PARAM_COUNT], drawn: std::array::from_fn(|_| Spectrum::default()), link: [0xff; 294] }
    }
}

pub fn parse_state(s: &[u8]) -> Option<Patch> {
    if s.len() < PARAMS_AT + 4 * PARAM_COUNT || &s[0..4] != b"SSLF" {
        return None;
    }
    let tag = &s[8..12];
    if tag != b"2iBT" && tag != b"oiBT" && tag != b"DiBT" {
        return None;
    }
    let mut p = Patch::default();
    for k in 0..PARAM_COUNT {
        p.p[k] = f32::from_le_bytes([s[PARAMS_AT + 4 * k], s[PARAMS_AT + 4 * k + 1], s[PARAMS_AT + 4 * k + 2], s[PARAMS_AT + 4 * k + 3]]);
    }
    for k in 0..8 {
        let at = 12 + 0x40 + 1024 * k;
        for h in 0..128 {
            p.drawn[k].amp[h] = f32::from_le_bytes([s[at + 4 * h], s[at + 4 * h + 1], s[at + 4 * h + 2], s[at + 4 * h + 3]]);
            p.drawn[k].phase[h] = f32::from_le_bytes([s[at + 512 + 4 * h], s[at + 512 + 4 * h + 1], s[at + 512 + 4 * h + 2], s[at + 512 + 4 * h + 3]]);
        }
    }
    for v in &mut p.p {
        if !v.is_finite() {
            *v = 0.0;
        }
    }
    if s.len() >= PARAMS_AT + 4 * PARAM_COUNT + 294 {
        p.link.copy_from_slice(&s[PARAMS_AT + 4 * PARAM_COUNT..PARAMS_AT + 4 * PARAM_COUNT + 294]);
    }
    Some(p)
}

pub fn state_usable(state: &[u8]) -> bool {
    parse_state(state).is_some()
}

pub fn wave_of(p: &Patch, slot: usize) -> i32 {
    i32_(p.p[306 + slot] as f64)
}

pub fn needs_dll(p: &Patch) -> bool {
    (0..8).any(|k| (2..=32).contains(&wave_of(p, k)))
}

pub fn param_offset(state: &[u8], index: i32) -> i32 {
    if index < 0 || index >= PARAM_COUNT as i32 || parse_state(state).is_none() {
        return -1;
    }
    PARAMS_AT as i32 + 4 * index
}

pub fn default_state() -> Vec<u8> {
    let mut s = vec![0u8; STATE_SIZE];
    s[0..4].copy_from_slice(b"SSLF");
    s[4..8].copy_from_slice(&((STATE_SIZE - 8) as u32).to_le_bytes());
    s[8..12].copy_from_slice(b"2iBT");
    let d = defaults();
    for (i, v) in d.iter().enumerate() {
        s[PARAMS_AT + 4 * i..PARAMS_AT + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    s[PARAMS_AT + 4 * PARAM_COUNT..PARAMS_AT + 4 * PARAM_COUNT + 294].fill(0xff);
    s
}

// ------------------------------------------------------------------------------------------------ built-in spectra
/// The 33 spectra the engine plays (1 = sine). Only the sine and the state's drawn waves are available here: FL's
/// built-in spectra (2…32) live inside Toxic Biohazard_x64.dll and are not ported yet (see PORTING.md).
pub struct BuiltinSpectra {
    pub waves: [Spectrum; 33],
    pub from_dll: bool, // FL's
    pub usable: bool,   // waves 2…32 are there
}

impl BuiltinSpectra {
    fn new() -> Self {
        let mut s = Self { waves: std::array::from_fn(|_| Spectrum::default()), from_dll: false, usable: false };
        s.waves[1].amp[0] = 1.0;
        s
    }
}

/// The spectra of a channel (path = the DLL's location). Without a readable DLL build only the sine is there.
pub fn builtin_spectra(_saved: &str) -> Arc<BuiltinSpectra> {
    Arc::new(BuiltinSpectra::new())
}

pub fn dll_usable(dll_path: &str) -> bool {
    builtin_spectra(dll_path).from_dll
}

// ------------------------------------------------------------------------------------------------- wave tables
/// 128 levels x 256 segments x 4 cubic coefficients; level L holds harmonics 1…128 − L (FUN_18002fa50, §2.2)
pub struct WaveTable {
    pub c: Vec<f32>,
}

impl WaveTable {
    pub fn level(&self, l: usize) -> &[f32] {
        &self.c[1024 * l..1024 * l + 1024]
    }
}

pub fn build_table(s: &Spectrum) -> Arc<WaveTable> {
    let mut rows = vec![0.0f32; 128 * 260];
    let mut buf = [0.0f32; 260];
    for h in 0..128 {
        let a = s.amp[h] as f64;
        let w = (h + 1) as f64 * 0.024543692606171875;
        let ph = s.phase[h] as f64 * 6.28318530718;
        for n in 0..256 {
            buf[n] = ((n as f64 * w + ph).sin() * a + buf[n] as f64) as f32;
        }
        for n in 0..4 {
            buf[256 + n] = buf[n];
        }
        rows[260 * h..260 * h + 260].copy_from_slice(&buf);
    }
    let mut t = WaveTable { c: vec![0.0f32; 128 * 1024] };
    for l in 0..128 {
        let y = &rows[260 * (127 - l)..260 * (127 - l) + 260];
        let o = &mut t.c[1024 * l..1024 * l + 1024];
        for i in 0..256 {
            let ym1 = if i == 0 { y[255] } else { y[i - 1] };
            let y0 = y[i];
            let y1 = y[i + 1];
            let y2 = y[i + 2];
            let c1 = (y1 - ym1) * 0.5;
            let c3 = (y2 - ym1) * 0.5 + (y0 - y1) * 1.5;
            let c2 = ((ym1 - y0) + c1) - c3;
            o[4 * i] = y0;
            o[4 * i + 1] = c1;
            o[4 * i + 2] = c2;
            o[4 * i + 3] = c3;
        }
    }
    Arc::new(t)
}

// ------------------------------------------------------------------------------------------------ ladder table
/// FUN_180038890 (REA_rodada26 §2.1): 65 536 entries of (k, p, R) for fc = 2^(9u + 5) Hz at 44.1 kHz
pub struct LadderTable {
    pub t: Vec<f32>,
}

impl LadderTable {
    fn new() -> Self {
        let mut t = vec![0.0f32; 3 * 65536];
        for i in 0..65536 {
            let u = i as f64 / 65535.0;
            let f = 2.0 * 2.0f64.powf(9.0 * u + 5.0) / 44100.0;
            let k = 3.6 * f - 1.6 * f * f - 1.0;
            let p = (k + 1.0) * 0.5;
            let mut sc = 0.95 * ((1.0 - p) * 1.386249).exp();
            if u > 0.7 {
                sc += (u - 0.7) * (u - 0.7) * (0.26666666666666666 * 3.3333333333333333);
            }
            let r = 1.96 * (1.0 - u).powf(1.5) + 0.98 * sc;
            t[3 * i] = k as f32;
            t[3 * i + 1] = p as f32;
            t[3 * i + 2] = r as f32;
        }
        Self { t }
    }
}

pub fn ladder_table() -> &'static LadderTable {
    static TABLE: OnceLock<LadderTable> = OnceLock::new();
    TABLE.get_or_init(LadderTable::new)
}

pub fn saturate(v: f32) -> f32 {
    let mut a = v.abs() * 0.0666666701;
    if a >= 1.0 {
        a = 1.0;
    }
    v * ((((4.0 - a * 2.0) * a) - 3.0) * a + 1.0)
}

// -------------------------------------------------------------------------------------------------- operator record
#[derive(Clone)]
pub struct Op {
    pub coarse: f32,
    pub fine: f32,
    pub shift: f64,
    pub shift_s: f64,
    pub mix: f32,
    pub pan: f32,
    pub phase: f32,
    pub free: bool,
    pub enable: bool,
    pub vs: f32,
    pub init: f32,
    pub a: f32,
    pub d: f32,
    pub s: f32,
    pub r: f32,
    pub fm: [f32; 6],
    pub l1: f32,
    pub l2: f32,
}

impl Default for Op {
    fn default() -> Self {
        Self {
            coarse: 0.0,
            fine: 0.0,
            shift: 0.0,
            shift_s: 0.0,
            mix: 0.0,
            pan: 0.5,
            phase: 0.0,
            free: false,
            enable: false,
            vs: 0.0,
            init: 0.0,
            a: 0.0,
            d: 0.0,
            s: 0.0,
            r: 0.0,
            fm: [0.0; 6],
            l1: 0.0,
            l2: 0.0,
        }
    }
}

// ------------------------------------------------------------------------------------------------------- wrapper
fn vel_from_init_vol(iv: f64) -> i32 {
    let x = iv as f32 * 10.0 + 1.0;
    let v = (x as f64).ln() as f32 * 0.3284587264060974 * 127.0;
    i32_(v as f64).clamp(0, 127)
}

fn law_a(pan: f64, vol: f64, l: &mut f32, r: &mut f32) {
    let t = (1.0 + pan.clamp(-1.0, 1.0)) * 0.78539816339744831;
    *l = (vol * t.cos()) as f32;
    *r = (vol * t.sin()) as f32;
}

pub struct Held {
    pub on: bool,
    pub fvol: f64,
    pub fpan: f64,
    pub pitch_cents: f64,
    pub released: bool,
    pub slide: crate::host_slide::HostSlide,
}

impl Default for Held {
    fn default() -> Self {
        Self { on: false, fvol: 1.0, fpan: 0.0, pitch_cents: 0.0, released: false, slide: Default::default() }
    }
}

pub struct Plugin {
    pub eng: Engine,
    pub held: [Held; 128],
    pub sliding: bool,
    pub chunk_l: [f32; CHUNK],
    pub chunk_r: [f32; CHUNK],
}

impl Plugin {
    pub fn init(&mut self, fs: f64, p: &Patch, spectra: Arc<BuiltinSpectra>, with_effects: bool) {
        self.eng.init(fs, p, spectra, with_effects);
        self.held = std::array::from_fn(|_| Held::default());
    }
    pub fn note_on(&mut self, key: i32, init_vol: f64, fvol: f64, fpan: f64, pitch_cents: f64) {
        let key = key.clamp(0, 127);
        if self.held[key as usize].on {
            self.eng.note_off(key);
        }
        self.held[key as usize] = Held { on: true, fvol, fpan, pitch_cents, released: false, slide: Default::default() };
        let vel = vel_from_init_vol(init_vol);
        self.eng.note_on(key, vel);
    }
    pub fn note_off(&mut self, key: i32) {
        if (0..128).contains(&key) {
            self.held[key as usize].released = true;
            self.eng.note_off(key);
        }
    }
    pub fn slide_to(&mut self, to_cents: f64, samples: f32) {
        for i in 0..128 {
            if self.held[i].on && !self.held[i].released {
                let target = (to_cents - (100.0 * i as f64 - 6000.0 + self.held[i].pitch_cents)) as f32;
                self.held[i].slide.start(target, samples);
                self.sliding = true;
            }
        }
    }
    pub fn set_levels(&mut self, key: i32, fvol: f64, fpan: f64) {
        if (0..128).contains(&key) && self.held[key as usize].on {
            self.held[key as usize].fvol = fvol;
            self.held[key as usize].fpan = fpan;
        }
    }
    pub fn tables(&mut self) {
        let mut cl = 0.0f32;
        let mut cr = 0.0f32;
        let mut cp = 0.0f32;
        let mut first = true;
        for i in 0..128 {
            if self.held[i].on {
                let h = &self.held[i];
                law_a(h.fpan as f32 as f64, h.fvol as f32 as f64, &mut cl, &mut cr);
                let fp = (100.0 * i as f32 - 6000.0)
                    + if h.slide.cents != 0.0 { (h.pitch_cents + h.slide.cents as f64) as f32 } else { h.pitch_cents as f32 };
                cp = (fp as f64 * 0.01 - i as f64 + 60.0) as f32;
                if first {
                    for j in 0..i {
                        self.eng.lr[j] = [cl, cr];
                        self.eng.ptab[j] = cp;
                    }
                    first = false;
                }
            }
            self.eng.lr[i] = [cl, cr];
            self.eng.ptab[i] = cp;
        }
    }
    pub fn idle(&self) -> bool {
        if self.eng.any_active() || self.eng.fx.active() || self.eng.lfo_running() {
            return false;
        }
        !self.held.iter().any(|h| h.on)
    }
    pub fn render(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        self.tables();
        let mut c0 = 0;
        while c0 < n {
            let cn = CHUNK.min(n - c0);
            self.eng.process(cn, &mut self.chunk_l, &mut self.chunk_r);
            for i in 0..cn {
                out_l[c0 + i] += self.chunk_l[i];
                out_r[c0 + i] += self.chunk_r[i];
            }
            if self.sliding {
                self.sliding = false;
                for h in &mut self.held {
                    if h.slide.moving() {
                        h.slide.advance(cn as f32);
                        self.sliding = self.sliding || h.slide.moving();
                    }
                }
                self.tables();
            }
            c0 += CHUNK;
        }
        for key in 0..128 {
            if self.held[key].on
                && self.eng.vtab[key] == 0
                && self.eng.host_vel[key] == 0.0
                && !self.eng.voices.iter().any(|v| v.note == key as i32)
            {
                self.held[key].on = false;
            }
        }
    }
}

// ------------------------------------------------------------------------------------------ reference render
#[derive(Clone, Copy, Debug, Default)]
pub struct RefNote {
    pub start: i32,
    pub key: i32,
    pub init_vol: f64,
    pub final_vol: f64,
    pub final_pan: f64,
    pub pitch_cents: f64,
    pub release: i32, // sample of the note-off (-1: held)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RefMidi {
    pub at: i32,
    pub status: i32,
    pub data1: i32,
    pub data2: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SeqEvent {
    pub sample: i64,
    pub key: i32,
    pub velocity: f32,
}

/// Renders like the reference model: host blocks split at every event, engine chunks of 64, law A levels.
/// Interleaved stereo; empty if the state is unusable or needs the DLL and it is not usable.
pub fn render_reference(
    state: &[u8],
    notes: &[RefNote],
    sample_rate: f64,
    length: i32,
    dll_path: &str,
    block: i32,
    bpm: f64,
    max_poly: i32,
    effects: bool,
) -> Vec<f32> {
    let Some(p) = parse_state(state) else { return Vec::new() };
    let spectra = builtin_spectra(dll_path);
    if length <= 0 || (needs_dll(&p) && !spectra.usable) {
        return Vec::new();
    }
    let mut plugin = Plugin {
        eng: Engine::new(),
        held: std::array::from_fn(|_| Held::default()),
        sliding: false,
        chunk_l: [0.0; CHUNK],
        chunk_r: [0.0; CHUNK],
    };
    plugin.init(sample_rate, &p, spectra, effects);
    plugin.eng.tempo = bpm;
    plugin.eng.npoly_event = max_poly;
    let mut evs: Vec<i32> = Vec::new();
    for nt in notes {
        evs.push(nt.start);
        if nt.release >= 0 {
            evs.push(nt.release);
        }
    }
    evs.sort_unstable();
    let block = block.max(1);
    let mut out = vec![0.0f32; 2 * length as usize];
    let mut l = vec![0.0f32; block as usize];
    let mut r = vec![0.0f32; block as usize];
    let mut n0 = 0;
    while n0 < length {
        for nt in notes {
            if nt.start == n0 {
                plugin.note_on(nt.key, nt.init_vol, nt.final_vol, nt.final_pan, nt.pitch_cents);
            }
            if nt.release == n0 {
                plugin.note_off(nt.key.clamp(0, 127));
            }
        }
        let mut ln = block.min(length - n0);
        for e in &evs {
            if n0 < *e && *e < n0 + ln {
                ln = *e - n0;
            }
        }
        l[..ln as usize].fill(0.0);
        r[..ln as usize].fill(0.0);
        plugin.render(&mut l, &mut r, ln as usize);
        for j in 0..ln as usize {
            out[2 * (n0 as usize + j)] = l[j];
            out[2 * (n0 as usize + j) + 1] = r[j];
        }
        n0 += ln;
    }
    out
}

pub fn sequencer_events(
    state: &[u8],
    notes: &[RefNote],
    midi: &[RefMidi],
    sample_rate: f64,
    length: i32,
    bpm: f64,
) -> Vec<SeqEvent> {
    let events = Vec::new();
    let Some(p) = parse_state(state) else { return events };
    if needs_dll(&p) {
        return events;
    }
    let mut plugin = Plugin {
        eng: Engine::new(),
        held: std::array::from_fn(|_| Held::default()),
        sliding: false,
        chunk_l: [0.0; CHUNK],
        chunk_r: [0.0; CHUNK],
    };
    plugin.init(sample_rate, &p, builtin_spectra(""), false);
    plugin.eng.tempo = bpm;
    plugin.eng.trace = Some(std::rc::Rc::new(std::cell::RefCell::new(Vec::new())));
    let trace = plugin.eng.trace.clone().unwrap();
    let mut l = [0.0f32; CHUNK];
    let mut r = [0.0f32; CHUNK];
    let mut n0 = 0;
    while n0 < length {
        for m in midi {
            if m.at >= n0 && m.at < n0 + CHUNK as i32 {
                if m.status == 0xB0 {
                    plugin.eng.control_change(m.data1, m.data2);
                } else if m.status == 0xD0 {
                    plugin.eng.channel_pressure(m.data1);
                }
            }
        }
        for nt in notes {
            if nt.start >= n0 && nt.start < n0 + CHUNK as i32 {
                plugin.note_on(nt.key, nt.init_vol, nt.final_vol, nt.final_pan, nt.pitch_cents);
            }
            if nt.release >= n0 && nt.release < n0 + CHUNK as i32 {
                plugin.note_off(nt.key.clamp(0, 127));
            }
        }
        l.fill(0.0);
        r.fill(0.0);
        plugin.render(&mut l, &mut r, (CHUNK as i32).min(length - n0) as usize);
        n0 += CHUNK as i32;
    }
    let ev = trace.borrow();
    ev.iter()
        .map(|e| SeqEvent { sample: e.sample, key: e.key, velocity: e.velocity })
        .collect()
}

pub fn modulated_param(state: &[u8], midi: &[RefMidi], index: i32) -> f32 {
    let Some(p) = parse_state(state) else { return 0.0 };
    if index < 0 || index >= PARAM_COUNT as i32 {
        return 0.0;
    }
    let mut plugin = Plugin {
        eng: Engine::new(),
        held: std::array::from_fn(|_| Held::default()),
        sliding: false,
        chunk_l: [0.0; CHUNK],
        chunk_r: [0.0; CHUNK],
    };
    plugin.init(44100.0, &p, builtin_spectra(""), false);
    for m in midi {
        if m.status == 0xB0 {
            plugin.eng.control_change(m.data1, m.data2);
        } else if m.status == 0xD0 {
            plugin.eng.channel_pressure(m.data1);
        }
    }
    let raw = plugin.eng.raw[index as usize];
    plugin.eng.modded(index, raw)
}

// ------------------------------------------------------------------------------------------------- parameters
#[derive(Clone, Debug)]
pub struct EngineParam {
    pub index: i32,
    pub name: String,
    pub low: f32,
    pub high: f32,
    pub stepped: bool,
    pub unit_low: i32,
    pub unit_high: i32,
    pub unit_text: Option<fn(i32) -> String>,
}

impl EngineParam {
    pub fn raw(&self, value01: f32) -> f32 {
        let v = if value01 <= 0.0 { 0.0 } else if value01 >= 1.0 { 1.0 } else { value01 };
        let r = self.low + v * (self.high - self.low);
        if self.stepped { (r + if r >= 0.0 { 0.5 } else { -0.5 }) as i32 as f32 } else { r }
    }
    pub fn has_units(&self) -> bool {
        self.unit_high > self.unit_low
    }
}

pub fn find_engine_param(table: &[EngineParam], index: i32) -> Option<&EngineParam> {
    table.iter().find(|p| p.index == index)
}

pub fn toxic_params() -> &'static [EngineParam] {
    static TABLE: OnceLock<Vec<EngineParam>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t: Vec<EngineParam> = Vec::new();
        let mut add = |index: i32, name: String, low: f32, high: f32, stepped: bool, ul: i32, uh: i32, ut: Option<fn(i32) -> String>| {
            t.push(EngineParam { index, name, low, high, stepped, unit_low: ul, unit_high: uh, unit_text: ut });
        };
        const HEAD: [&str; 25] = [
            "Gain", "Distortion", "Transpose", "Attack", "Decay", "Sustain", "Release", "Velocity curve", "Unison detune",
            "Unison pan", "Glide time", "Filter env to pitch", "LFO 2 to pitch", "LFO 1 speed", "LFO 2 speed", "Cutoff",
            "Resonance", "Key tracking", "Velocity tracking", "Filter attack", "Filter decay", "Filter sustain", "Filter release",
            "Filter env amount", "Filter LFO 1 amount",
        ];
        for (i, name) in HEAD.iter().enumerate() {
            add(i as i32, name.to_string(), 0.0, 1.0, false, 0, 0, None);
        }
        const FIELDS: [&str; 14] = [
            "on", "coarse", "fine", "freq shift", "free run", "phase", "velocity", "init", "attack", "decay", "sustain", "release",
            "pan", "mix",
        ];
        for (f, field) in FIELDS.iter().enumerate() {
            for o in 0..6 {
                add(25 + 6 * f as i32 + o, format!("Osc {} {}", o + 1, field), 0.0, 1.0, f == 0 || f == 4, 0, 0, None);
            }
        }
        for j in 0..6 {
            for i in 0..6 {
                add(109 + 6 * j + i, format!("FM {} to {}", i + 1, j + 1), 0.0, 1.0, false, 0, 0, None);
            }
        }
        for l in 0..2 {
            for o in 0..6 {
                add(145 + 6 * l + o, format!("LFO {} to osc {}", l + 1, o + 1), 0.0, 1.0, false, 0, 0, None);
            }
        }
        add(227, "EQ on".into(), 0.0, 1.0, true, 0, 0, None);
        const BANDS: [&str; 8] = ["62", "125", "250", "500", "1k", "2k", "4k", "8k"];
        for (b, band) in BANDS.iter().enumerate() {
            add(228 + b as i32, format!("EQ {band}"), 0.0, 1.0, false, 0, 0, None);
        }
        add(236, "FX 1 on".into(), 0.0, 1.0, true, 0, 0, None);
        add(237, "FX 2 on".into(), 0.0, 1.0, true, 0, 0, None);
        const SLOT: [&str; 28] = [
            "flanger delay", "flanger feedback", "flanger depth", "flanger rate", "flanger mix", "flanger invert feedback",
            "flanger invert mix", "chorus depth", "chorus rate", "chorus mix", "reverb mix", "reverb decay", "reverb damping",
            "reverb high cut", "delay time", "delay feedback", "delay rate", "delay depth", "delay blur", "delay mix", "lo-fi bits",
            "lo-fi rate", "lo-fi filter", "phaser frequency", "phaser rate", "phaser depth", "phaser feedback", "phaser mix",
        ];
        for (f, field) in SLOT.iter().enumerate() {
            for s in 0..2 {
                add(238 + 2 * f as i32 + s, format!("FX {} {}", s + 1, field), 0.0, 1.0, f == 5 || f == 6, 0, 0, None);
            }
        }
        add(295, "Bend range".into(), 0.0, 1.0, false, 0, 0, None);
        add(296, "LFO 1 sync".into(), 0.0, 9.0, true, 0, 0, None);
        add(297, "LFO 1 free".into(), 0.0, 1.0, true, 0, 0, None);
        add(298, "LFO 2 sync".into(), 0.0, 9.0, true, 0, 0, None);
        add(299, "LFO 2 free".into(), 0.0, 1.0, true, 0, 0, None);
        add(300, "Filter mode".into(), 0.0, 3.0, true, 0, 0, None);
        add(301, "Polyphony".into(), 0.0, 32.0, true, 0, 0, None);
        add(302, "Unison voices".into(), 0.0, 7.0, true, 0, 0, None);
        add(303, "Glide mode".into(), 0.0, 3.0, true, 0, 0, None);
        add(304, "FX 1 delay sync".into(), 0.0, 9.0, true, 0, 0, None);
        add(305, "FX 2 delay sync".into(), 0.0, 9.0, true, 0, 0, None);
        for o in 0..6 {
            add(306 + o, format!("Osc {} wave", o + 1), 0.0, 32.0, true, 0, 0, None);
        }
        add(312, "LFO 1 wave".into(), 0.0, 32.0, true, 0, 0, None);
        add(313, "LFO 2 wave".into(), 0.0, 32.0, true, 0, 0, None);
        add(314, "FX 1 type".into(), 0.0, 5.0, true, 0, 0, None);
        add(315, "FX 2 type".into(), 0.0, 5.0, true, 0, 0, None);
        add(157, "Seq play".into(), 0.0, 1.0, true, 0, 0, None);
        add(158, "Seq swing".into(), 0.0, 1.0, true, 0, 0, None);
        add(159, "Seq ping-pong".into(), 0.0, 1.0, true, 0, 0, None);
        add(160, "Seq random".into(), 0.0, 1.0, true, 0, 0, None);
        add(161, "Seq dual".into(), 0.0, 1.0, true, 0, 0, None);
        add(162, "Seq steps".into(), 0.0, 1.0, false, 1, 64, None);
        for i in 0..64 {
            add(163 + i, format!("Seq step {}", i + 1), 0.0, 1.0, false, -26, 24, Some(step_text));
        }
        for k in 0..8 {
            let name = format!("Mod {}", k + 1);
            add(316 + k, format!("{name} source"), 0.0, 134.0, true, 0, 0, None);
            add(324 + k, format!("{name} destination"), 0.0, 294.0, true, 0, 0, None);
            add(332 + k, format!("{name} amount"), 0.0, 1.0, false, -100, 100, None);
        }
        t.sort_by_key(|a| a.index);
        t
    })
}

pub fn step_text(unit: i32) -> String {
    if unit <= -26 {
        "---".into()
    } else if unit == -25 {
        "SUS".into()
    } else {
        unit.to_string()
    }
}

pub fn mod_source_name(source: i32) -> String {
    const FIXED: [&str; 6] = ["---", "Velocity", "LFO 1", "LFO 2", "Aftertouch", "Pitch wheel"];
    if (0..6).contains(&source) {
        return FIXED[source as usize].into();
    }
    if (7..135).contains(&source) {
        return format!("CC {}", source - 7);
    }
    "---".into()
}

#[cfg(test)]
mod tests;

