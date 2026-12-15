//! Port of `src/core/PocketSuperSaw.{h,cpp}`: FLM's 60 parameter numbers and
//! defaults, the knob laws, the band-limited wave tables, `paramText`, the
//! automatable parameter table, the FLM→channel parameter conversion, the
//! sounding `Engine` (voices, ladder filter, arpeggiator, distortion/delay),
//! `renderReference`, and the instrument wrapper (`PocketSuperSawInstrument`).
//!
//! Boundaries: `HostSlide` is reproduced locally in [`host_slide`] (the
//! `lynx-dsp-b` port is not a dependency of this crate), and the model-params
//! get/set and the instrument wrapper operate on plain values instead of
//! `ChannelDef`/atomics (which live in `lynx-core`).

use std::sync::OnceLock;

pub const FLM_PARAM_COUNT: usize = 60;
pub const PARAM_COUNT: usize = FLM_PARAM_COUNT - 1;
pub const MAX_VOICES: i32 = 8;
pub const MAX_OSC: i32 = 12;
const TABLE_COUNT: usize = 1024;
const TABLE_SIZE: usize = 2048;
const TWO_PI: f64 = 6.283185307179586;

/// FLM's parameter numbers (index 0 = Enable). LYNX's parameter k is FLM's k + 1.
pub mod flm {
    pub const ENABLE: i32 = 0;
    pub const PULSE_WIDTH: i32 = 1;
    pub const PULSE_MODE: i32 = 2;
    pub const SUB_LEVEL: i32 = 3;
    pub const UNISON: i32 = 4;
    pub const DETUNE: i32 = 5;
    pub const UNISON_PAN: i32 = 6;
    pub const DETUNE_CURVE: i32 = 7;
    pub const RETRIG_PHASES: i32 = 8;
    pub const PHASES_OFFSET: i32 = 9;
    pub const SUPER_SYNC: i32 = 10;
    pub const SYNC: i32 = 11;
    pub const SYNC_PULSE_WIDTH: i32 = 12;
    pub const SYNC_ATTACK: i32 = 13;
    pub const SYNC_DECAY: i32 = 14;
    pub const SYNC_SUSTAIN: i32 = 15;
    pub const SYNC_RELEASE: i32 = 16;
    pub const SYNC_EG_AMOUNT: i32 = 17;
    pub const SYNC_KBD_DIR: i32 = 18;
    pub const CUTOFF: i32 = 19;
    pub const RESONANCE: i32 = 20;
    pub const FILTER_KBD: i32 = 21;
    pub const FILTER_ATTACK: i32 = 22;
    pub const FILTER_DECAY: i32 = 23;
    pub const FILTER_SUSTAIN: i32 = 24;
    pub const FILTER_RELEASE: i32 = 25;
    pub const FILTER_EG_AMOUNT: i32 = 26;
    pub const FILTER_VEL: i32 = 27;
    pub const LEVEL_ATTACK: i32 = 28;
    pub const LEVEL_DECAY: i32 = 29;
    pub const LEVEL_SUSTAIN: i32 = 30;
    pub const LEVEL_RELEASE: i32 = 31;
    pub const LEVEL: i32 = 32;
    pub const PAN: i32 = 33;
    pub const SLIDE_HELD: i32 = 34;
    pub const SLIDE_TIME: i32 = 35;
    pub const TRANSPOSE: i32 = 36;
    pub const BEND_RANGE: i32 = 37;
    pub const SLIDE_STATIC: i32 = 38;
    pub const LFO_SHAPE: i32 = 39;
    pub const LFO_RATE: i32 = 40;
    pub const LFO_MODE: i32 = 41;
    pub const LFO_BEAT: i32 = 42;
    pub const UNUSED43: i32 = 43;
    pub const LFO_AMOUNT: i32 = 44;
    pub const LFO_DEST: i32 = 45;
    pub const LFO_FADE: i32 = 46;
    pub const ARP_RATE: i32 = 47;
    pub const ARP_RANGE: i32 = 48;
    pub const ARP_MODE: i32 = 49;
    pub const MONO: i32 = 50;
    pub const VOICES: i32 = 51;
    pub const DISTORTION: i32 = 52;
    pub const TRIM: i32 = 53;
    pub const DELAY_TIME: i32 = 54;
    pub const DELAY_FEEDBACK: i32 = 55;
    pub const DELAY_MIX: i32 = 56;
    pub const DELAY_FILTER: i32 = 57;
    pub const MW_AMOUNT: i32 = 58;
    pub const MW_DEST: i32 = 59;
}

fn clamp01(v: f32) -> f32 {
    if v <= 0.0 { 0.0 } else if v >= 1.0 { 1.0 } else { v }
}

fn pow2(x: f32) -> f32 {
    (2.0f64).powf(x as f64) as f32
}

/// The envelope time law in seconds: T(v) = 2^(5·h⁷(v)) − 1 with h(x) = 2^x − 1 (0 … 31 s).
pub fn envelope_seconds(v: f32) -> f32 {
    let mut x = pow2(clamp01(v));
    for _ in 0..6 {
        x = pow2(x - 1.0);
    }
    pow2((x - 1.0) * 5.0) - 1.0
}

/// The step per tick of an envelope segment of T(v) seconds at `ticks_per_second` ticks: 1 / (⌊T·ticks⌋ + 1).
pub fn envelope_step(v: f32, ticks_per_second: f32) -> f32 {
    1.0 / ((envelope_seconds(v) * ticks_per_second) as i32 as f32 + 1.0)
}

/// ⌊11v + 1⌋ in single precision, 1…12.
pub fn unison_count(v: f32) -> i32 {
    ((v * 11.0 + 1.0) as i32).clamp(1, MAX_OSC)
}

fn detune_ratio_raw(u: i32, n: i32, d01: f32, curve_knob: f32) -> f32 {
    let c = curve_knob * 2.0 - 1.0;
    let e = if c >= 0.0 { 1.0 + 4.0 * c } else { 1.0 + 0.9 * c };
    let x = u as f32 / (n - 1) as f32;
    let bent = x.powf(e);
    pow2(((bent + bent) - 1.0) * (d01 / 12.0))
}

/// Oscillator u of n: its frequency ratio for Detune d (0…1) and Detune Curve c (0…1).
pub fn detune_ratio(u: i32, n: i32, detune_knob: f32, curve_knob: f32) -> f32 {
    if n > 1 {
        detune_ratio_raw(u, n, clamp01(detune_knob * detune_knob), curve_knob)
    } else {
        1.0
    }
}

/// 10^(−n/20): −1 dB per oscillator.
pub fn voice_normaliser(n: i32) -> f32 {
    (10.0f64).powf(-0.05 * n as f64) as f32
}

/// min(2^(10.3c + 4 + …), 20000).
pub fn cutoff_hz(c: f32, eg_amount: f32, env: f32, kbd: f32, note: f32) -> f64 {
    let oct = c * 10.3 + 4.0 + (eg_amount * 2.0 - 1.0) * env * 8.0 + (note - 48.0) * kbd * 0.083333336;
    (pow2(oct) as f64).min(20000.0)
}

/// 30(1 − v)³ + 1/30.
pub fn lfo_period_seconds(v: f32) -> f64 {
    let r = 1.0 - clamp01(v);
    (r * r * r * 30.0 + 0.033333335) as f64
}

/// ⌊9v⌋ → 1/8 … 32 beats (2 and 3 in FLM's order).
pub fn lfo_beat_length(v: f32) -> f64 {
    const BEATS: [f64; 10] = [0.125, 0.25, 0.75, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
    BEATS[((v * 9.0) as i32).clamp(0, 9) as usize]
}

/// ⌊5v⌋ → 1/8 … 1 beat.
pub fn arp_step_beats(v: f32) -> f64 {
    const BEATS: [f64; 6] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0];
    BEATS[((v * 5.0) as i32).clamp(0, 5) as usize]
}

/// ⌊4v⌋ → 1/4 … 1 beat.
pub fn delay_beats(v: f32) -> f64 {
    const BEATS: [f64; 5] = [0.25, 0.375, 0.5, 0.75, 1.0];
    BEATS[((v * 4.0) as i32).clamp(0, 4) as usize]
}

/// ⌊24v⌋ − 12.
pub fn transpose_semitones(v: f32) -> i32 {
    (v * 24.0) as i32 - 12
}

/// ⌊11v + 1⌋ clamped to 1…12.
pub fn bend_range_semitones(v: f32) -> i32 {
    ((v * 11.0 + 1.0) as i32).clamp(1, 12)
}

/// ⌊7v + 1⌋, 1…8.
pub fn voice_limit(v: f32) -> i32 {
    ((v * 7.0 + 1.0) as i32).clamp(1, MAX_VOICES)
}

fn table_index(f: f64, fs: f64) -> usize {
    if !(f > 0.0) {
        return TABLE_COUNT - 1;
    }
    let k = (fs * 0.5) / f;
    if k >= (TABLE_COUNT - 1) as f64 {
        TABLE_COUNT - 1
    } else if k < 1.0 {
        1
    } else {
        k as usize
    }
}

/// The number of harmonics below Nyquist in the table for frequency `f` at `fs`.
pub fn wave_table_harmonics(f: f64, fs: f64) -> i32 {
    table_index(f, fs) as i32 + 1
}

fn tables() -> &'static [f32] {
    static TABLES: OnceLock<Vec<f32>> = OnceLock::new();
    TABLES.get_or_init(|| {
        // §3.1: table k (0…1023) = the falling saw with k + 1 harmonics,
        // Σ sin(2π·h·i/2048)/h, summed in single precision; every table scaled
        // by one factor, 1 / (the largest sample of all tables) (≈ 0.5404).
        let sine: Vec<f64> = (0..TABLE_SIZE).map(|i| (TWO_PI * i as f64 / TABLE_SIZE as f64).sin()).collect();
        let mut data = vec![0.0f32; TABLE_COUNT * TABLE_SIZE];
        let mut acc = vec![0.0f32; TABLE_SIZE];
        let mut peak = 0.0f32;
        for k in 0..TABLE_COUNT {
            let h = k + 1;
            for i in 0..TABLE_SIZE {
                acc[i] += (sine[(h * i) & (TABLE_SIZE - 1)] / h as f64) as f32;
                let v = acc[i];
                data[k * TABLE_SIZE + i] = v;
                if v.abs() > peak {
                    peak = v.abs();
                }
            }
        }
        let scale = 1.0f32 / peak;
        for v in &mut data {
            *v *= scale;
        }
        data
    })
}

/// The wave table (2048 samples) an oscillator of frequency `f` reads at sample rate `fs`.
pub fn wave_table(f: f64, fs: f64) -> &'static [f32] {
    let k = table_index(f, fs);
    &tables()[k * TABLE_SIZE..(k + 1) * TABLE_SIZE]
}

/// FLM's defaults, by FLM's parameter number (60 values, [0] = 1).
pub fn defaults() -> [f32; FLM_PARAM_COUNT] {
    let mut v = [0.0f32; FLM_PARAM_COUNT];
    let set: [(usize, f32); 30] = [
        (0, 1.0), (1, 1.0), (5, 0.2), (7, 0.5), (12, 1.0), (14, 1.0), (15, 1.0),
        (16, 1.0), (17, 0.5), (19, 1.0), (23, 1.0), (24, 1.0), (25, 1.0), (26, 0.5),
        (29, 1.0), (30, 1.0), (32, 1.0), (33, 0.5), (36, 0.5), (37, 0.1), (38, 1.0),
        (44, 0.5), (47, 0.2), (48, 0.5), (51, 0.5), (53, 1.0), (54, 0.775),
        (55, 0.4), (57, 0.5), (58, 0.5),
    ];
    for (k, x) in set {
        v[k] = x;
    }
    v
}

/// One automatable parameter: LYNX index (FLM − 1), FLM's name, steps (0 = continuous).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    pub index: i32,
    pub name: &'static str,
    pub steps: i32,
}

/// The automatable table: every FLM parameter but the unused 43, by its own index.
pub const INFOS: [Info; 58] = {
    const fn info(flm: i32, name: &'static str, steps: i32) -> Info {
        Info { index: flm - 1, name, steps }
    }
    [
        info(1, "Osc pulse width", 0), info(2, "Osc pulse mode", 2), info(3, "Osc sub level", 0),
        info(4, "Osc unison", 12), info(5, "Osc unison detune", 0), info(6, "Osc unison pan", 0),
        info(7, "Osc unison detune curve", 0), info(8, "Osc re-trig phases", 2),
        info(9, "Osc phases offset", 0), info(10, "SuperSync mode", 2), info(11, "Osc sync", 0),
        info(12, "Osc sync pulse width", 0), info(13, "Osc sync attack", 0),
        info(14, "Osc sync decay", 0), info(15, "Osc sync sustain", 0),
        info(16, "Osc sync release", 0), info(17, "Osc sync EG amount", 0),
        info(18, "Osc sync kbd dir", 2), info(19, "Filter cutoff", 0),
        info(20, "Filter resonance", 0), info(21, "Filter kbd", 0),
        info(22, "Filter EG attack", 0), info(23, "Filter EG decay", 0),
        info(24, "Filter EG sustain", 0), info(25, "Filter EG release", 0),
        info(26, "Filter EG amount", 0), info(27, "Filter vel", 0),
        info(28, "Level EG attack", 0), info(29, "Level EG decay", 0),
        info(30, "Level EG sustain", 0), info(31, "Level EG release", 0),
        info(32, "Level", 0), info(33, "Pan", 0), info(34, "Slide held mode", 2),
        info(35, "Slide time", 0), info(36, "Transpose", 25), info(37, "Pitch bend range", 12),
        info(38, "Slide time static", 2), info(39, "LFO shape", 4), info(40, "LFO rate", 0),
        info(41, "LFO mode", 3), info(42, "LFO beat", 10), info(44, "LFO amount", 0),
        info(45, "LFO dest", 8), info(46, "LFO fade in", 0), info(47, "Arp rate", 6),
        info(48, "Arp range", 4), info(49, "Arp mode", 6), info(50, "Monophonic mode", 2),
        info(51, "Number of voices", 8), info(52, "Distortion", 0),
        info(53, "Output trim", 0), info(54, "Delay time", 5), info(55, "Delay feedback", 0),
        info(56, "Delay mix", 0), info(57, "Delay filter", 0), info(58, "Mod wheel amount", 0),
        info(59, "Mod wheel dest", 9),
    ]
};

/// The automatable parameter with LYNX `index`, if any (FLM's unused 43 has none).
pub fn info_by_index(index: i32) -> Option<&'static Info> {
    INFOS.iter().find(|i| i.index == index)
}

/// The automatable parameter named `name`, if any.
pub fn info_by_name(name: &str) -> Option<&'static Info> {
    INFOS.iter().find(|i| i.name == name)
}

fn seconds_text(s: f64) -> String {
    if s < 1.0 {
        format!("{:.0} ms", s * 1000.0)
    } else {
        format!("{:.2} s", s)
    }
}

fn beat_text(b: f64) -> String {
    if b >= 4.0 {
        if b == 4.0 {
            format!("{:.0} bar", b / 4.0)
        } else {
            format!("{:.0} bars", b / 4.0)
        }
    } else {
        const NAMES: [(f64, &str); 7] = [
            (0.125, "1/32"), (0.25, "1/16"), (0.375, "1/16."), (0.5, "1/8"),
            (0.75, "1/8."), (1.0, "1/4"), (2.0, "1/2"),
        ];
        for (x, n) in NAMES {
            if x == b {
                return n.to_string();
            }
        }
        format!("{:.3}", b)
    }
}

/// The text of LYNX parameter `param` (0…58) at value `v`, as FLM shows it where FLM shows a unit.
pub fn param_text(param: i32, v: f32) -> String {
    let id = param + 1;
    let percent = || format!("{:.0}%", v as f64 * 100.0);
    let on_off = || if v > 0.5 { "On".to_string() } else { "Off".to_string() };
    match id {
        flm::PULSE_MODE | flm::RETRIG_PHASES => on_off(),
        flm::SUPER_SYNC | flm::SYNC_KBD_DIR | flm::SLIDE_HELD | flm::SLIDE_STATIC | flm::MONO => {
            if v != 0.0 { "On".to_string() } else { "Off".to_string() }
        }
        flm::UNISON => unison_count(v).to_string(),
        flm::DETUNE => format!("{:.0} cents", clamp01(v * v) as f64 * 100.0),
        flm::SYNC_ATTACK | flm::SYNC_DECAY | flm::SYNC_RELEASE | flm::FILTER_ATTACK
        | flm::FILTER_DECAY | flm::FILTER_RELEASE | flm::LEVEL_DECAY | flm::LFO_FADE => {
            seconds_text(envelope_seconds(v) as f64)
        }
        flm::LEVEL_ATTACK => seconds_text(envelope_seconds(0.9 * v) as f64),
        flm::LEVEL_RELEASE => seconds_text(envelope_seconds(0.85 * v + 0.05) as f64),
        flm::SYNC_EG_AMOUNT | flm::FILTER_EG_AMOUNT | flm::MW_AMOUNT => {
            format!("{:+.0}%", (v as f64 * 2.0 - 1.0) * 100.0)
        }
        flm::CUTOFF => format!("{:.0} Hz", cutoff_hz(v, 0.5, 0.0, 0.0, 48.0)),
        flm::PAN => format!("{:.1}", 200.0 * v as f64 - 100.0),
        flm::SLIDE_TIME => seconds_text((v * 0.5 * v * 0.5) as f64),
        flm::TRANSPOSE => format!("{:+.0} st", transpose_semitones(v) as f64),
        flm::BEND_RANGE => format!("{:.0} st", bend_range_semitones(v) as f64),
        flm::LFO_SHAPE => ["Sine", "Ramp", "Square", "Random"]
            [((v * 3.0 + 0.5) as i32).clamp(0, 3) as usize]
            .to_string(),
        flm::LFO_RATE => format!("{:.2} Hz", 1.0 / lfo_period_seconds(v)),
        flm::LFO_MODE => ["Free", "One shot", "Tempo sync"][((v + v) as i32).clamp(0, 2) as usize].to_string(),
        flm::LFO_BEAT => beat_text(lfo_beat_length(v)),
        flm::LFO_AMOUNT => {
            let a = v as f64 * 2.0 - 1.0;
            format!("{:+.0}%", (if a < 0.0 { -a * a } else { a * a }) * 100.0)
        }
        flm::LFO_DEST => ["Cutoff", "Resonance", "Pitch", "Sync", "Pulse width", "Detune", "Level", "Pan"]
            [((v * 7.0 + 0.5) as i32).clamp(0, 7) as usize]
            .to_string(),
        flm::ARP_RATE => beat_text(arp_step_beats(v)),
        flm::ARP_RANGE => format!("+{:.0} oct", ((v * 3.0) as i32).clamp(0, 3) as f64),
        flm::ARP_MODE => ["Off", "Up", "Down", "Up-down", "Up-down (ends twice)", "Random"]
            [((v * 5.0) as i32).clamp(0, 5) as usize]
            .to_string(),
        flm::VOICES => voice_limit(v).to_string(),
        flm::TRIM => format!("{:.1} dB", ((-180.0f32 * (1.0 - v)) as i32) as f64 * 0.1),
        flm::DELAY_TIME => beat_text(delay_beats(v)),
        flm::DELAY_FILTER => {
            if v > 0.5 {
                format!("HP {:.0}%", (v as f64 * 2.0 - 1.0) * 100.0)
            } else if v < 0.5 {
                format!("LP {:.0}%", (1.0 - v as f64 * 2.0) * 100.0)
            } else {
                "Off".to_string()
            }
        }
        flm::MW_DEST => ["Cutoff", "Resonance", "Sync", "Pulse width", "Detune", "Level", "Pan", "LFO amount", "LFO rate"]
            [((v * 8.0) as i32).clamp(0, 8) as usize]
            .to_string(),
        _ => percent(),
    }
}

/// The channel's 59 values from FLM's 60 (PRMS); empty when there are fewer than 60.
pub fn pocket_super_saw_params(flm_params: &[f32]) -> Vec<f32> {
    if flm_params.len() < FLM_PARAM_COUNT {
        return Vec::new();
    }
    flm_params[1..FLM_PARAM_COUNT]
        .iter()
        .map(|&v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 })
        .collect()
}

/// A new channel's values (FLM's defaults).
pub fn pocket_super_saw_defaults() -> Vec<f32> {
    defaults()[1..].to_vec()
}

/// The channel value at LYNX `index` (0…58): the stored value, or the FLM default;
/// `None` outside the parameter range (the C++ `getSaw` without the kind check).
pub fn raw_value(model_params: &[f32], index: i32) -> Option<f32> {
    if index < 0 || index >= PARAM_COUNT as i32 {
        return None;
    }
    if (index as usize) < model_params.len() {
        Some(model_params[index as usize])
    } else {
        Some(defaults()[index as usize + 1])
    }
}

/// Sets LYNX `index` to `raw`, growing `model_params` with defaults first (the
/// C++ `setSaw` without the kind check); false outside the parameter range.
pub fn set_value(model_params: &mut Vec<f32>, index: i32, raw: f32) -> bool {
    if index < 0 || index >= PARAM_COUNT as i32 {
        return false;
    }
    if model_params.len() < PARAM_COUNT {
        let d = pocket_super_saw_defaults();
        let have = model_params.len();
        model_params.resize(PARAM_COUNT, 0.0);
        model_params[have..].copy_from_slice(&d[have..]);
    }
    model_params[index as usize] = raw;
    true
}

// =====================================================================================================================
// The sounding engine (`Engine::Impl`, `Voice`, `Shared` in PocketSuperSaw.cpp)
// =====================================================================================================================

const TICK_SAMPLES: usize = 24;
const PHASE_SCALE: f32 = 4292870144.0; // 2³² − 2²¹: one cycle of the 32-bit phase as FLM scales it

/// Local copy of `src/core/HostSlide.h` (the `lynx-dsp-b` port is not a dependency
/// of this crate; `pocket_fx_c` sets the same precedent for Spreader). Only the
/// surface the SuperSaw voices use, plus the thread-local pending state the rack sets.
pub mod host_slide {
    use std::cell::RefCell;

    #[derive(Clone, Copy, Debug, Default)]
    pub struct GlideIn {
        pub from_cents: f32,
        pub samples: f32,
        pub taken: bool,
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub struct Steps {
        pub ticks: i32,
        pub fraction: f32,
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Shift {
        pub on: bool,
        pub cents: f32,
        pub slide_key: i32,
        pub keys: [u64; 2],
    }

    impl Default for Shift {
        fn default() -> Self {
            Self { on: false, cents: 0.0, slide_key: 60, keys: [0; 2] }
        }
    }

    impl Shift {
        pub fn moves(&self, key: i32) -> bool {
            key >= 0 && key < 128 && ((self.keys[(key >> 6) as usize] >> (key & 63)) & 1) != 0
        }
    }

    thread_local! {
        static PENDING_GLIDE: RefCell<GlideIn> = RefCell::new(GlideIn::default());
        static PENDING_STEPS: RefCell<Steps> = RefCell::new(Steps::default());
        static PENDING_SHIFT: RefCell<Shift> = RefCell::new(Shift::default());
    }

    pub fn pending_glide<R>(f: impl FnOnce(&mut GlideIn) -> R) -> R {
        PENDING_GLIDE.with(|g| f(&mut g.borrow_mut()))
    }
    pub fn set_pending_glide(g: GlideIn) {
        PENDING_GLIDE.with(|p| *p.borrow_mut() = g);
    }
    pub fn pending_steps<R>(f: impl FnOnce(&Steps) -> R) -> R {
        PENDING_STEPS.with(|s| f(&s.borrow()))
    }
    pub fn set_pending_steps(s: Steps) {
        PENDING_STEPS.with(|p| *p.borrow_mut() = s);
    }
    pub fn pending_shift<R>(f: impl FnOnce(&Shift) -> R) -> R {
        PENDING_SHIFT.with(|s| f(&s.borrow()))
    }
    pub fn set_pending_shift(s: Shift) {
        PENDING_SHIFT.with(|p| *p.borrow_mut() = s);
    }

    #[derive(Clone, Copy, Debug)]
    pub struct HostSlide {
        pub cents: f32,
        pub target: f32,
        pub left: f32,
        pub step: f32,
        pub live_ref: f32,
        pub live_applied: f32,
        pub jump: f32,
        pub steps_left: i32,
        pub step_size: f32,
        pub step_every: f64,
        pub step_due: f64,
    }

    impl Default for HostSlide {
        fn default() -> Self {
            Self {
                cents: 0.0, target: 0.0, left: 0.0, step: 0.0, live_ref: f32::NAN,
                live_applied: 0.0, jump: 0.0, steps_left: 0, step_size: 0.0,
                step_every: 0.0, step_due: 0.0,
            }
        }
    }

    impl HostSlide {
        pub fn anchor(&mut self, live_ref: f32) {
            self.live_ref = live_ref;
            self.live_applied = 0.0;
            let (from, samples) = pending_glide(|g| (g.from_cents, g.samples));
            if samples > 0.0 {
                self.jump = 0.0;
                self.cents = 0.0;
                self.start(-from, samples);
                pending_glide(|g| g.taken = true);
            }
        }

        pub fn follow(&mut self, now: f32) {
            if self.live_ref.is_nan() || !now.is_finite() {
                return;
            }
            let want = now - self.live_ref;
            if want != self.live_applied {
                self.jump += want - self.live_applied;
                self.live_applied = want;
            }
        }

        pub fn start(&mut self, mut to_cents: f32, samples: f32) {
            let (shift_on, moves, shift_cents) = pending_shift(|s| {
                (s.on, s.moves(s.slide_key - (to_cents / 100.0).round() as i32), s.cents)
            });
            if shift_on {
                if !moves {
                    return;
                }
                to_cents = shift_cents + if self.live_ref.is_nan() { 0.0 } else { self.live_applied };
            }
            self.target = to_cents - self.jump;
            self.left = samples.max(1.0);
            let (ticks, fraction) = pending_steps(|s| (s.ticks, s.fraction));
            if ticks > 0 {
                self.steps_left = ticks + 1;
                self.step_size = (self.target - self.cents) / self.steps_left as f32;
                self.step_every = self.left as f64 * fraction as f64;
                self.step_due = 0.0;
                self.step = 0.0;
                return;
            }
            self.steps_left = 0;
            self.step = (self.target - self.cents) / self.left;
        }

        pub fn advance(&mut self, n: f32) -> f32 {
            if self.jump != 0.0 {
                self.cents += self.jump;
                self.target += self.jump;
                self.jump = 0.0;
            }
            if self.left <= 0.0 {
                return self.cents;
            }
            if self.steps_left > 0 {
                let mut remaining = n as f64;
                let tolerance = 1.0e-3 * self.step_every + 1.0e-6;
                while self.steps_left > 0 && remaining + tolerance >= self.step_due {
                    remaining -= self.step_due;
                    self.step_due = self.step_every;
                    self.cents += self.step_size;
                    self.steps_left -= 1;
                }
                if self.steps_left == 0 {
                    self.cents = self.target;
                    self.left = 0.0;
                } else {
                    self.step_due -= remaining;
                }
                return self.cents;
            }
            if n >= self.left {
                self.cents = self.target;
                self.left = 0.0;
            } else {
                self.cents += self.step * n;
                self.left -= n;
            }
            self.cents
        }

        pub fn advance_first(&mut self, n: f32) -> f32 {
            if self.steps_left <= 0 {
                return self.advance(n);
            }
            let now = self.advance(0.0);
            if self.steps_left > 0 {
                self.step_due -= n as f64;
            }
            now
        }

        pub fn moving(&self) -> bool {
            self.left > 0.0 || self.jump != 0.0
        }

        pub fn stepping(&self) -> bool {
            self.steps_left > 0
        }
    }

    /// What an engine keeps of `Instrument::setChannelPitchNow` (round 167a).
    #[derive(Clone, Copy, Debug)]
    pub struct LiveChannelPitch {
        pub knob: f32,
        pub rest: f32,
    }

    impl Default for LiveChannelPitch {
        fn default() -> Self {
            Self { knob: f32::NAN, rest: f32::NAN }
        }
    }

    impl LiveChannelPitch {
        pub fn set(&mut self, k: f32, r: f32) {
            self.knob = k;
            self.rest = r;
        }
        pub fn now(&self) -> f32 {
            self.knob + self.rest
        }
        pub fn reference(&self, knob_used: f32) -> f32 {
            knob_used + self.rest
        }
    }
}

struct Lcg {
    s: u32,
}

impl Default for Lcg {
    fn default() -> Self {
        Lcg { s: 1 }
    }
}

impl Lcg {
    // the per-sample dither draw
    fn dither(&mut self) -> u32 {
        self.s = self.s.wrapping_mul(0x0bb38435).wrapping_add(0x3619636b);
        self.s
    }
    // a start phase
    fn phase(&mut self) -> u32 {
        self.s = self.s.wrapping_mul(0x77a73631).wrapping_sub(0x0900c56c);
        self.s
    }
    // the random LFO / random arp step: the value is the state before the step
    fn unit(&mut self) -> f32 {
        let v = (self.s as f64 * 2.3283064370807974e-10) as f32;
        self.s = self.s.wrapping_mul(0x4d66b561).wrapping_add(0x16c0a8e8);
        v
    }
}

const STAGE_ATTACK: u8 = 0;
const STAGE_DECAY: u8 = 1;
const STAGE_RELEASE: u8 = 2;

#[derive(Clone, Copy)]
struct Envelope {
    value: f32,
    stage: u8,
}

impl Default for Envelope {
    fn default() -> Self {
        Envelope { value: 0.0, stage: STAGE_ATTACK }
    }
}

impl Envelope {
    // one step of the linear ADSR; true when a release reached 0
    fn step(&mut self, attack_step: f32, decay_step: f32, sustain: f32, release_step: f32) -> bool {
        if self.stage == STAGE_ATTACK {
            self.value += attack_step;
            if self.value >= 1.0 {
                self.value = 1.0;
                self.stage = STAGE_DECAY;
            }
        } else if self.stage == STAGE_DECAY {
            if sustain < self.value {
                self.value -= decay_step;
                if !(sustain < self.value) {
                    self.value = sustain;
                }
            } else {
                self.value = sustain;
            }
        } else {
            self.value -= release_step;
            if self.value <= 0.0 {
                self.value = 0.0;
                return true;
            }
        }
        false
    }
}

// what the control tick reads of the module (derived from the parameters when they change, §2)
struct Shared {
    p: [f32; FLM_PARAM_COUNT],
    fs: f64,
    rng: Lcg,
    super_sync: bool,
    lfo_dest: i32,
    lfo_shape: i32,
    lfo_mode: i32,
    mw_dest: i32,
    bend_range: i32,
    lfo_amount: f32,
    lfo_fade_step: f32,
    lfo_beat: f64,
    lfo_inc: f64,
    lfo_free: f64,
    mw: f32,
    mw_amount: f32,
    bend: f32,
    pitch_offset: f32,
    f_attack: f32,
    f_decay: f32,
    f_sustain: f32,
    f_release: f32,
    a_decay: f32,
    a_sustain: f32,
    a_release: f32,
    s_attack: f32,
    s_decay: f32,
    s_sustain: f32,
    s_release: f32,
}

impl Shared {
    fn mw_term(&self) -> f32 {
        self.mw_amount * self.mw
    }
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            p: defaults(), fs: 44100.0, rng: Lcg::default(), super_sync: false,
            lfo_dest: 0, lfo_shape: 0, lfo_mode: 0, mw_dest: 0, bend_range: 2,
            lfo_amount: 0.0, lfo_fade_step: 1.0, lfo_beat: 0.25, lfo_inc: 0.0, lfo_free: 0.0,
            mw: 0.0, mw_amount: 0.0, bend: 0.0, pitch_offset: 0.0,
            f_attack: 1.0, f_decay: 1.0, f_sustain: 1.0, f_release: 1.0,
            a_decay: 1.0, a_sustain: 1.0, a_release: 1.0,
            s_attack: 1.0, s_decay: 1.0, s_sustain: 1.0, s_release: 1.0,
        }
    }
}

struct Voice {
    key: i32,
    velocity: f32,
    pan: f32,
    note: f32,
    target: f32,
    glide: f32,
    rising: bool,
    phase: [u32; MAX_OSC as usize],
    inc: [u32; MAX_OSC as usize],
    table: [usize; MAX_OSC as usize],
    sub_table: [usize; MAX_OSC as usize],
    gain_l: [f32; MAX_OSC as usize],
    gain_r: [f32; MAX_OSC as usize],
    count: usize,
    pulse: bool,
    sub: bool,
    stereo: bool,
    pulse_offset: u32,
    sub_gain: f32,
    normaliser: f32,
    hz: f32,
    cycles: f32,
    y_l: [f32; 4],
    y_r: [f32; 4],
    a: [[f32; 4]; 4],
    b: [f32; 4],
    amp: Envelope,
    filter: Envelope,
    sync: Envelope,
    attack_step: f32,
    lfo: f32,
    lfo_hold: f32,
    fade: f32,
    lfo_phase: f64,
    tick: usize,
    started: u32,
    g_l: f32,
    g_r: f32,
    target_l: f32,
    target_r: f32,
    note_pitch: f32,
    slide: host_slide::HostSlide,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            key: -1, velocity: 0.0, pan: 0.5, note: 0.0, target: 0.0, glide: 0.0, rising: false,
            phase: [0; 12], inc: [0; 12], table: [0; 12], sub_table: [0; 12],
            gain_l: [0.0; 12], gain_r: [0.0; 12], count: 1, pulse: false, sub: false,
            stereo: false, pulse_offset: 0, sub_gain: 0.0, normaliser: 1.0, hz: 0.0, cycles: 0.0,
            y_l: [0.0; 4], y_r: [0.0; 4], a: [[0.0; 4]; 4], b: [0.0; 4],
            amp: Envelope::default(), filter: Envelope::default(), sync: Envelope::default(),
            attack_step: 1.0, lfo: 0.0, lfo_hold: 0.0, fade: 0.0, lfo_phase: 0.0, tick: 0,
            started: 0, g_l: -1.0, g_r: -1.0, target_l: 0.0, target_r: 0.0, note_pitch: 0.0,
            slide: host_slide::HostSlide::default(),
        }
    }
}

impl Voice {
    fn active(&self) -> bool {
        self.velocity != 0.0
    }

    fn reset(&mut self, m: &mut Shared) {
        self.phase = [0; 12];
        self.inc = [0; 12];
        self.y_l = [0.0; 4];
        self.y_r = [0.0; 4];
        self.amp = Envelope::default();
        self.filter = Envelope::default();
        self.sync = Envelope::default();
        self.fade = 0.0;
        self.tick = 0;
        self.velocity = 0.0;
        self.lfo_phase = 0.0;
        self.g_l = -1.0;
        self.g_r = -1.0;
        self.key = -1;
        self.slide = host_slide::HostSlide::default();
        self.lfo_hold = m.rng.unit();
    }

    fn release_now(&mut self) {
        self.amp.stage = STAGE_RELEASE;
        self.filter.stage = STAGE_RELEASE;
        self.sync.stage = STAGE_RELEASE;
    }

    // §3.7: a note on this voice. glide_from < 0: no glide; retrigger = false: a mono legato note
    fn start(&mut self, m: &mut Shared, k: i32, vel: f32, note_pan: f32, glide_from: f32, retrigger_in: bool, pitch: f32) {
        let silent = self.velocity == 0.0;
        let mut retrigger = retrigger_in;
        if self.amp.stage == STAGE_RELEASE {
            retrigger = true;
        }
        self.velocity = vel;
        if note_pan >= 0.0 {
            self.pan = note_pan;
        }
        self.key = k;
        self.target = k as f32;
        self.note = k as f32;
        if glide_from >= 0.0 {
            self.note = glide_from;
        }
        self.glide = 0.0;
        self.rising = glide_from < k as f32;
        let t = m.p[flm::SLIDE_TIME as usize] * 0.5 * m.p[flm::SLIDE_TIME as usize] * 0.5;
        if t > 0.001 {
            if m.p[flm::SLIDE_STATIC as usize] == 0.0 {
                self.glide = (24.0 / (t as f64 * m.fs)) as f32;
                if self.target < self.note {
                    self.glide = -self.glide;
                }
            } else {
                self.glide = (((self.target - self.note) as f64 / (t as f64 * m.fs)) * 24.0) as f32;
            }
        }
        let retrig_phases = m.p[flm::RETRIG_PHASES as usize] != 0.0;
        if silent && !retrig_phases {
            for ph in &mut self.phase {
                *ph = m.rng.phase();
            }
        }
        if retrigger {
            if retrig_phases && m.p[flm::SUPER_SYNC as usize] == 0.0 {
                let step = (m.p[flm::PHASES_OFFSET as usize] * m.p[flm::PHASES_OFFSET as usize] * 4.2520177e9) as i64 as u32;
                let mut p = 0u32;
                for ph in &mut self.phase {
                    *ph = p;
                    p = p.wrapping_add(step);
                }
            }
            if m.lfo_mode == 1 {
                self.lfo_phase = 0.0;
            }
            self.fade = 0.0;
            self.filter = Envelope::default();
            self.sync = Envelope::default();
            self.amp.stage = STAGE_ATTACK;
        }
        if silent && m.lfo_mode == 0 {
            self.lfo_phase = m.lfo_free;
        }
        self.note_pitch = pitch;
        // the attack always lasts its time from the level it starts at; a voice still sounding rises no faster
        // than the 2.7 ms declick
        let a = envelope_step(0.9 * m.p[flm::LEVEL_ATTACK as usize], m.fs as f32);
        let declick = envelope_step(0.01, m.fs as f32);
        self.attack_step = if silent || a <= declick { (1.0 - self.amp.value) * a } else { declick };
    }

    fn lfo_to(&self, m: &Shared, dest: i32) -> f32 {
        if m.lfo_dest == dest { self.lfo } else { 0.0 }
    }

    fn wheel_to(&self, m: &Shared, dest: i32) -> f32 {
        if m.mw_dest == dest { m.mw_term() } else { 0.0 }
    }

    fn lfo_tick(&mut self, m: &mut Shared) {
        let shape = match m.lfo_shape {
            0 => (self.lfo_phase * TWO_PI).sin() as f32,
            1 => (1.0 - self.lfo_phase) as f32,
            2 => if self.lfo_phase < 0.5 { 1.0 } else { 0.0 },
            _ => self.lfo_hold,
        };
        self.lfo = shape * m.lfo_amount;
        if self.fade < 1.0 {
            self.fade += m.lfo_fade_step * 24.0;
            if self.fade > 1.0 {
                self.fade = 1.0;
            }
        }
        self.lfo *= self.fade;
        self.lfo_phase += m.lfo_inc * 24.0;
        if self.lfo_phase >= 1.0 {
            if m.lfo_mode == 1 {
                self.lfo_phase = 1.0;
            } else {
                self.lfo_phase -= 1.0;
                if m.lfo_shape > 2 {
                    self.lfo_hold = m.rng.unit();
                    self.lfo = self.lfo_hold * m.lfo_amount;
                }
            }
        }
    }

    // §3.2 normal mode, part 1: the stack's size, flags, normaliser and stereo spread
    fn layout_unison(&mut self, m: &Shared) {
        let mut spread = m.p[flm::UNISON_PAN as usize];
        if spread < 0.001 {
            spread = 0.0;
        }
        self.pulse = m.p[flm::PULSE_MODE as usize] > 0.5;
        self.sub_gain = m.p[flm::SUB_LEVEL as usize] * m.p[flm::SUB_LEVEL as usize];
        self.sub = self.sub_gain >= 0.001;
        if !self.sub {
            self.sub_gain = 0.0;
        }
        self.count = unison_count(m.p[flm::UNISON as usize]) as usize;
        self.normaliser = voice_normaliser(self.count as i32);
        self.stereo = false;
        if self.count > 1 && spread != 0.0 {
            self.stereo = true;
            for u in 0..self.count {
                let x = u as f32 / (self.count - 1) as f32;
                let s = ((x + x) - 1.0) * spread;
                self.gain_l[u] = if s >= 0.0 { 1.0 - s } else { 1.0 };
                self.gain_r[u] = if s >= 0.0 { 1.0 } else { s + 1.0 };
            }
        }
    }

    // §3.2 normal mode, part 2: increments, tables and the pulse offset
    fn tune_unison(&mut self, m: &Shared) {
        let width = clamp01(m.p[flm::PULSE_WIDTH as usize] + self.lfo_to(m, 4) + self.wheel_to(m, 3));
        let detune_knob = m.p[flm::DETUNE as usize] * m.p[flm::DETUNE as usize] + self.lfo_to(m, 5) + self.wheel_to(m, 4);
        self.inc = [0; 12];
        for u in 0..self.count {
            let ratio = if self.count > 1 {
                detune_ratio_raw(u as i32, self.count as i32, clamp01(detune_knob), m.p[flm::DETUNE_CURVE as usize])
            } else {
                1.0
            };
            self.inc[u] = (ratio * self.cycles * 0.5 * PHASE_SCALE) as i64 as u32;
            let f = ratio * self.hz;
            self.table[u] = table_index(f as f64, m.fs);
            if self.pulse {
                self.pulse_offset = (width * 2.1464351e9) as i64 as u32;
            }
            if self.sub {
                self.sub_table[u] = table_index((f * 0.5) as f64, m.fs);
            }
        }
    }

    // §3.2 SuperSync: pairs of saws (+1 at the pulse's start, −1 at its end) laid out again from oscillator 0's phase
    fn layout_sync(&mut self, m: &mut Shared) {
        self.normaliser = 1.0;
        self.pulse = false;
        self.sub = false;
        self.stereo = true;
        let width = clamp01(m.p[flm::SYNC_PULSE_WIDTH as usize] * 0.5 + self.lfo_to(m, 4) + self.wheel_to(m, 3));
        self.sync.step(m.s_attack, m.s_decay, m.s_sustain, m.s_release);
        let mut amount = m.p[flm::SYNC_EG_AMOUNT as usize] * 2.0 - 1.0;
        amount = amount * amount * amount;
        if m.p[flm::SYNC_KBD_DIR as usize] != 0.0 && !self.rising {
            amount = -amount;
        }
        let s = clamp01(amount * self.sync.value + m.p[flm::SYNC as usize] + self.lfo_to(m, 3) + self.wheel_to(m, 2));
        let spacing = 1.0f32 / (s * 5.0 + 1.0);
        let base = self.phase[0];
        let step = (self.cycles * PHASE_SCALE) as i64 as u32;
        let t = table_index(self.hz as f64, m.fs);
        let mut at = 0.0f64;
        self.count = 0;
        for pair in 0..(MAX_OSC as usize / 2) {
            let a = 2 * pair;
            let b = a + 1;
            self.gain_l[a] = 1.0;
            self.gain_r[a] = 1.0;
            self.gain_l[b] = -1.0;
            self.gain_r[b] = -1.0;
            let end = ((spacing * width) as f64 + at).min(1.0);
            self.phase[a] = (at * 4294967295.0) as i64 as u32;
            self.phase[a] = self.phase[a].wrapping_add(base);
            self.phase[b] = (end * 4294967295.0) as i64 as u32;
            self.phase[b] = self.phase[b].wrapping_add(base);
            self.inc[a] = step;
            self.inc[b] = step;
            self.table[a] = t;
            self.table[b] = t;
            at += spacing as f64;
            self.count += 2;
            if at >= 1.0 {
                break;
            }
        }
    }

    // §3.3: the ladder's one-sample transition from the cutoff and resonance now
    fn tune_filter(&mut self, m: &mut Shared) {
        self.filter.step(m.f_attack, m.f_decay, m.f_sustain, m.f_release);
        let vel = clamp01(self.velocity);
        let c = clamp01(m.p[flm::CUTOFF as usize] + self.lfo_to(m, 0) + m.p[flm::FILTER_VEL as usize] * vel + self.wheel_to(m, 0));
        let res = clamp01(m.p[flm::RESONANCE as usize] + self.lfo_to(m, 1) + self.wheel_to(m, 1));
        let fc = cutoff_hz(c, m.p[flm::FILTER_EG_AMOUNT as usize], self.filter.value, m.p[flm::FILTER_KBD as usize], self.note) as f32;
        // 4096 Euler sub-steps of the four-stage ladder per sample: the sub-step as a matrix, squared 12 times
        let g = clamp01(((0.000244140625 / m.fs) * (fc * 6.25) as f64) as f32);
        let a = 1.0f32 - g;
        let k = res * -4.0 * g;
        let mut mat: [[f32; 4]; 4] = [
            [a, 0.0, 0.0, k],
            [a * g, a, 0.0, k * g],
            [a * g * g, a * g, a, k * g * g],
            [a * g * g * g, a * g * g, a * g, k * g * g * g + a],
        ];
        let mut vec = [g, g * g, g * g * g, g * g * g * g];
        for _ in 0..12 {
            let mut m2 = [[0.0f32; 4]; 4];
            let mut v2 = [0.0f32; 4];
            for i in 0..4 {
                for j in 0..4 {
                    m2[i][j] = mat[i][0] * mat[0][j] + mat[i][1] * mat[1][j] + mat[i][2] * mat[2][j] + mat[i][3] * mat[3][j];
                }
                v2[i] = mat[i][0] * vec[0] + mat[i][1] * vec[1] + mat[i][2] * vec[2] + mat[i][3] * vec[3] + vec[i];
            }
            mat = m2;
            vec = v2;
        }
        self.a = mat;
        self.b = vec;
    }

    fn control_tick(&mut self, m: &mut Shared) {
        self.lfo_tick(m);
        if !m.super_sync {
            self.layout_unison(m);
        }
        if self.glide != 0.0 && self.note != self.target {
            self.note += self.glide;
            if (self.glide < 0.0 && self.note < self.target) || (self.glide > 0.0 && self.target < self.note) {
                self.glide = 0.0;
                self.note = self.target;
            }
        } else {
            self.note = self.target;
        }
        self.hz = if self.note >= 1.0 { pow2((self.note - 69.0) / 12.0) * 440.0 } else { 0.0 };
        let semis = (m.bend_range as f32 * m.bend + (m.p[flm::TRANSPOSE as usize] * 24.0) as i32 as f32) - 12.0;
        if self.slide.moving() {
            self.slide.advance(TICK_SAMPLES as f32);
        }
        self.hz = ((2.0f64).powf((semis * 0.083333336 + self.lfo_to(m, 2)) as f64
            + (self.note_pitch + m.pitch_offset + self.slide.cents * 0.01) as f64 * 0.08333333333333333)
            * self.hz as f64) as f32;
        self.cycles = (self.hz as f64 / m.fs) as f32;
        if m.super_sync {
            self.layout_sync(m);
        } else {
            self.tune_unison(m);
        }
        self.tune_filter(m);
        let lv = clamp01(m.p[flm::LEVEL as usize] + self.lfo_to(m, 6) + self.wheel_to(m, 5));
        let p = clamp01((self.pan - 0.5) + m.p[flm::PAN as usize] + self.lfo_to(m, 7) + self.wheel_to(m, 6));
        let left = ((1.0 - p) + (1.0 - p)).min(1.0);
        let right = (p + p).min(1.0);
        let g = clamp01(self.velocity) * lv * lv * self.normaliser;
        self.target_l = g * left;
        self.target_r = g * right;
        if self.g_l < 0.0 {
            self.g_l = self.target_l;
        }
        if self.g_r < 0.0 {
            self.g_r = self.target_r;
        }
    }

    // adds n samples; a release that ends resets the voice
    fn render(&mut self, m: &mut Shared, left: &mut [f32], right: &mut [f32], n: usize, song_beats: f64) {
        if m.lfo_mode == 2 && song_beats >= 0.0 {
            let p = song_beats / m.lfo_beat;
            self.lfo_phase = p - p as i32 as f64;
        }
        let sync_read = m.super_sync;
        let all = tables();
        for i in 0..n {
            if self.tick == 0 {
                self.control_tick(m);
            }
            self.tick += 1;
            if self.tick == TICK_SAMPLES {
                self.tick = 0;
            }
            let dither = m.rng.dither() & 0x3fffff;
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            for u in 0..self.count {
                let p = self.phase[u];
                let at = if sync_read { p } else { p.wrapping_mul(2) }.wrapping_add(dither);
                let row = self.table[u] * TABLE_SIZE;
                let mut o = all[row + (at >> 21) as usize];
                if self.pulse {
                    o -= all[row + (at.wrapping_add(self.pulse_offset) >> 21) as usize];
                }
                if self.sub {
                    let srow = self.sub_table[u] * TABLE_SIZE;
                    o += all[srow + (p.wrapping_add(dither) >> 21) as usize] * self.sub_gain;
                }
                if self.stereo {
                    sum_r += o * self.gain_r[u];
                    o *= self.gain_l[u];
                }
                sum_l += o;
                self.phase[u] = p.wrapping_add(self.inc[u]);
            }
            if !self.stereo {
                sum_r = sum_l;
            }
            Self::run_ladder(&mut self.y_l, self.a, self.b, sum_l);
            Self::run_ladder(&mut self.y_r, self.a, self.b, sum_r);
            if self.amp.stage == STAGE_ATTACK {
                self.amp.value += self.attack_step;
                if self.amp.value >= 1.0 {
                    self.amp.value = 1.0;
                    self.amp.stage = STAGE_DECAY;
                }
            } else if self.amp.step(0.0, m.a_decay, m.a_sustain, m.a_release) {
                self.reset(m);
                return;
            }
            let level = self.amp.value * self.amp.value;
            left[i] += level * self.y_l[3] * self.g_l;
            right[i] += self.y_r[3] * level * self.g_r;
            self.g_l += (self.target_l - self.g_l) * 0.01;
            self.g_r += (self.target_r - self.g_r) * 0.01;
        }
    }

    fn run_ladder(y: &mut [f32; 4], a: [[f32; 4]; 4], b: [f32; 4], x: f32) {
        let (y0, y1, y2, y3) = (y[0], y[1], y[2], y[3]);
        let n0 = x * b[0] + a[0][3] * y3 + a[0][2] * y2 + a[0][0] * y0 + a[0][1] * y1;
        y[1] = x * b[1] + y3 * a[1][3] + y2 * a[1][2] + y1 * a[1][1] + a[1][0] * y0;
        y[2] = x * b[2] + a[2][3] * y3 + a[2][2] * y2 + a[2][1] * y1 + a[2][0] * y0;
        y[3] = x * b[3] + a[3][3] * y3 + a[3][2] * y2 + a[3][0] * y0 + a[3][1] * y1;
        y[0] = n0 / (n0 * n0 * 1e-05 + 1.0); // the first stage alone is softened
    }
}

struct EngineImpl {
    m: Shared,
    voices: [Voice; MAX_VOICES as usize],
    env_dirty: bool,
    lfo_dirty: bool,
    mono_switched: bool,
    held: [f32; 128],
    last_key: i32,
    counter: u32,
    arp_mode: i32,
    arp_count: usize,
    arp_index: usize,
    arp_clock: f64,
    arp_key: [u16; 1024],
    arp_velocity: [f32; 1024],
    distortion: bool,
    drive: f32,
    drive_norm: f32,
    trim: f32,
    delay_feedback: f32,
    delay_mix: f32,
    delay_length: f64,
    line_l: Vec<f32>,
    line_r: Vec<f32>,
    at: [usize; 2],
    lp: [f32; 2],
    tail: i32,
    scratch_l: [f32; 512],
    scratch_r: [f32; 512],
}

impl EngineImpl {
    fn new() -> Self {
        let mut s = EngineImpl {
            m: Shared::default(),
            voices: Default::default(),
            env_dirty: true, lfo_dirty: true, mono_switched: false,
            held: [0.0; 128], last_key: -1, counter: 0,
            arp_mode: 0, arp_count: 0, arp_index: 0, arp_clock: 0.0,
            arp_key: [0; 1024], arp_velocity: [0.0; 1024],
            distortion: false, drive: 1.0, drive_norm: 1.0, trim: 1.0,
            delay_feedback: 0.0, delay_mix: 0.0, delay_length: 0.75,
            line_l: Vec::new(), line_r: Vec::new(), at: [0, 0], lp: [0.0, 0.0], tail: 0,
            scratch_l: [0.0; 512], scratch_r: [0.0; 512],
        };
        let _ = tables();
        s.apply_all();
        s
    }

    fn apply_all(&mut self) {
        for i in 0..FLM_PARAM_COUNT {
            self.apply(i as i32);
        }
    }

    // the setter's side effects (§2)
    fn apply(&mut self, id: i32) {
        let v = self.m.p[id as usize];
        match id {
            flm::SUPER_SYNC => self.m.super_sync = v != 0.0,
            flm::SYNC_ATTACK | flm::SYNC_DECAY | flm::SYNC_SUSTAIN | flm::SYNC_RELEASE
            | flm::FILTER_ATTACK | flm::FILTER_DECAY | flm::FILTER_SUSTAIN | flm::FILTER_RELEASE
            | flm::LEVEL_DECAY | flm::LEVEL_SUSTAIN | flm::LEVEL_RELEASE => self.env_dirty = true,
            flm::BEND_RANGE => self.m.bend_range = bend_range_semitones(v),
            flm::LFO_SHAPE | flm::LFO_RATE | flm::LFO_BEAT | flm::LFO_AMOUNT | flm::LFO_DEST | flm::LFO_FADE => {
                self.lfo_dirty = true
            }
            flm::LFO_MODE => self.m.lfo_mode = ((v + v) as i32).clamp(0, 2),
            flm::ARP_RATE | flm::ARP_RANGE | flm::ARP_MODE => {
                self.arp_mode = ((self.m.p[flm::ARP_MODE as usize] * 5.0) as i32).clamp(0, 5);
                self.build_arp();
            }
            flm::MONO => {
                if v != 0.0 {
                    self.mono_switched = true;
                }
            }
            flm::DISTORTION => {
                self.distortion = v > 0.005;
                self.drive = (10.0f64).powf((v + v) as f64) as f32 - 0.99;
                self.drive_norm = if self.distortion { 1.0 / self.drive.tanh() } else { 1.0 };
            }
            flm::TRIM => self.trim = (10.0f64).powf(-0.9 * (1.0 - v) as f64) as f32,
            flm::DELAY_TIME => self.delay_length = delay_beats(v),
            flm::DELAY_FEEDBACK => self.delay_feedback = v * 0.99,
            flm::DELAY_MIX => self.delay_mix = v * v,
            flm::MW_AMOUNT => {
                self.m.mw_amount = v + v - 1.0;
                self.lfo_dirty = true;
            }
            flm::MW_DEST => {
                self.m.mw_dest = ((v * 8.0) as i32).clamp(0, 8);
                self.lfo_dirty = true;
            }
            _ => {}
        }
    }

    fn update_envelopes(&mut self) {
        self.env_dirty = false;
        let fs = self.m.fs as f32;
        let ticks = (self.m.fs * 0.041666666666666664) as f32;
        let p = self.m.p;
        self.m.f_attack = envelope_step(p[flm::FILTER_ATTACK as usize], ticks);
        self.m.f_decay = envelope_step(p[flm::FILTER_DECAY as usize], ticks);
        self.m.f_release = envelope_step(p[flm::FILTER_RELEASE as usize], ticks);
        self.m.f_sustain = p[flm::FILTER_SUSTAIN as usize];
        self.m.a_decay = envelope_step(p[flm::LEVEL_DECAY as usize], fs);
        self.m.a_release = envelope_step(p[flm::LEVEL_RELEASE as usize] * 0.85 + 0.05, fs);
        self.m.a_sustain = p[flm::LEVEL_SUSTAIN as usize];
        self.m.s_attack = envelope_step(p[flm::SYNC_ATTACK as usize], ticks);
        self.m.s_decay = envelope_step(p[flm::SYNC_DECAY as usize], ticks);
        self.m.s_release = envelope_step(p[flm::SYNC_RELEASE as usize], ticks);
        self.m.s_sustain = p[flm::SYNC_SUSTAIN as usize];
    }

    fn update_lfo(&mut self) {
        self.lfo_dirty = false;
        let p = self.m.p;
        self.m.lfo_dest = ((p[flm::LFO_DEST as usize] * 7.0 + 0.5) as i32).clamp(0, 7);
        self.m.lfo_shape = ((p[flm::LFO_SHAPE as usize] * 3.0 + 0.5) as i32).clamp(0, 3);
        self.m.lfo_fade_step = envelope_step(p[flm::LFO_FADE as usize], self.m.fs as f32);
        let mut a = clamp01(p[flm::LFO_AMOUNT as usize] + if self.m.mw_dest == 7 { self.m.mw_term() } else { 0.0 });
        a = (a + a) - 1.0;
        self.m.lfo_amount = if a < 0.0 { -(a * a) } else { a * a };
        self.m.lfo_beat = lfo_beat_length(p[flm::LFO_BEAT as usize]);
    }

    // §3.7: the held keys ascending, repeated an octave up per range step, ordered by the mode
    fn build_arp(&mut self) {
        let mut keys = [0i32; 128];
        let mut vels = [0.0f32; 128];
        let mut n = 0usize;
        for k in 0..128 {
            if self.held[k] != 0.0 {
                keys[n] = k as i32;
                vels[n] = self.held[k];
                n += 1;
            }
        }
        if n == 0 || self.arp_mode == 0 {
            self.arp_clock = 0.0;
            self.arp_index = 0;
            self.arp_count = 0;
            for v in &mut self.voices {
                if v.active() {
                    v.release_now();
                }
            }
            return;
        }
        let octaves = ((self.m.p[flm::ARP_RANGE as usize] * 3.0) as i32).clamp(0, 3) as usize + 1;
        let mut up_key = [0u16; 512];
        let mut up_vel = [0.0f32; 512];
        let mut up = 0usize;
        for o in 0..octaves {
            for i in 0..n {
                up_key[up] = (keys[i] + 12 * o as i32) as u16;
                up_vel[up] = vels[i];
                up += 1;
            }
        }
        let mut c = 0usize;
        if self.arp_mode == 2 {
            for i in (0..up).rev() {
                self.arp_key[c] = up_key[i];
                self.arp_velocity[c] = up_vel[i];
                c += 1;
            }
        } else {
            for i in 0..up {
                self.arp_key[c] = up_key[i];
                self.arp_velocity[c] = up_vel[i];
                c += 1;
            }
            if self.arp_mode == 3 {
                for i in (1..up - 1).rev() {
                    self.arp_key[c] = up_key[i];
                    self.arp_velocity[c] = up_vel[i];
                    c += 1;
                }
            } else if self.arp_mode == 4 {
                for i in (0..up).rev() {
                    self.arp_key[c] = up_key[i];
                    self.arp_velocity[c] = up_vel[i];
                    c += 1;
                }
            }
        }
        self.arp_count = c;
    }

    fn note_on(&mut self, key: i32, velocity: f32, pan: f32, pitch: f32) {
        let mut vi = 0usize;
        let mut retrigger = false;
        if self.m.p[flm::MONO as usize] == 0.0 {
            retrigger = true;
            let limit = voice_limit(self.m.p[flm::VOICES as usize]) as usize;
            let mut found: Option<usize> = None;
            for i in 0..limit {
                if !self.voices[i].active() {
                    found = Some(i);
                    break;
                }
            }
            vi = match found {
                Some(i) => i,
                None => {
                    let mut best = 0usize;
                    for i in 1..limit {
                        if self.voices[i].started < self.voices[best].started {
                            best = i;
                        }
                    }
                    best
                }
            };
        }
        let mut from = self.last_key as f32;
        if self.m.p[flm::SLIDE_HELD as usize] != 0.0 {
            let mut other = false;
            for k in 0..128 {
                if self.held[k] != 0.0 && k as i32 != key {
                    other = true;
                    break;
                }
            }
            if !other {
                from = key as f32;
            }
        }
        self.counter += 1;
        self.voices[vi].started = self.counter;
        self.voices[vi].start(&mut self.m, key, velocity, pan, from, retrigger, pitch);
        // a new note: no slide of an older one; LYNX's channel porta (the rack set it around this note on) glides it in
        self.voices[vi].slide = host_slide::HostSlide::default();
        self.voices[vi].slide.anchor(f32::NAN);
        self.last_key = key;
    }

    // a slide note of the host: every sounding, unreleased voice glides to `key` + `cents` over `samples`, keeping
    // its key (HostSlide.h); `cents` is measured like the `pitch` its note on gave (× 100)
    fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        for v in &mut self.voices {
            if v.active() && v.amp.stage != STAGE_RELEASE {
                let to = 100.0 * (key - v.key) as f32 + cents - v.note_pitch * 100.0;
                v.slide.start(to, samples);
            }
        }
    }

    fn note_off(&mut self, key: i32) {
        if self.m.p[flm::MONO as usize] == 0.0 {
            for v in &mut self.voices {
                if v.key == key && v.active() {
                    v.release_now();
                }
            }
            return;
        }
        if !self.voices[0].active() {
            return;
        }
        let mut top = -1i32;
        for k in 0..128 {
            if self.held[k] != 0.0 {
                top = k as i32;
            }
        }
        if top >= 0 {
            let (vel, cur_key, cur_pitch) = (self.held[top as usize], self.voices[0].key, self.voices[0].note_pitch);
            self.voices[0].start(&mut self.m, top, vel, -1.0, cur_key as f32, false, cur_pitch);
        } else {
            self.voices[0].release_now();
        }
    }

    fn note(&mut self, key: i32, velocity: f32, pan: f32, pitch: f32) {
        let key = key.clamp(0, 127);
        self.held[key as usize] = velocity;
        if self.arp_mode != 0 {
            self.build_arp();
            return;
        }
        if velocity == 0.0 {
            self.note_off(key);
        } else {
            self.note_on(key, velocity, pan, pitch);
        }
    }

    // §3.6: distortion / trim on the blocks where a voice played, then the delay while it has a tail
    fn effects(&mut self, l: &mut [f32], r: &mut [f32], n: usize, tempo: f64, played: bool) -> bool {
        if played && (self.distortion || self.trim < 1.0) {
            let g = self.trim * self.drive_norm;
            for i in 0..n {
                let (mut a, mut b) = (l[i], r[i]);
                if self.distortion {
                    a = (self.drive * a).tanh();
                    b = (self.drive * b).tanh();
                }
                l[i] = a * g;
                r[i] = b * g;
            }
        }
        if !played && self.tail < 1 {
            return false;
        }
        let mut f = self.m.p[flm::DELAY_FILTER as usize] * 2.0;
        let high = f > 1.0;
        if high {
            f = (f - 1.0) * (f - 1.0);
            f *= f;
        }
        let length = ((self.delay_length * self.m.fs * (60.0 / tempo)) as i32).clamp(1, self.line_l.len() as i32) as usize;
        let hold = (self.m.fs * 4.0) as i32;
        for i in 0..n {
            let mut out = [0.0f32; 2];
            for c in 0..2 {
                if self.at[c] >= length {
                    self.at[c] = 0;
                }
                let x = if c == 0 { l[i] } else { r[i] };
                let z = if c == 0 { self.line_l[self.at[c]] } else { self.line_r[self.at[c]] } + 1e-30;
                self.lp[c] += (z - self.lp[c]) * f;
                let y = if high { z - self.lp[c] } else { self.lp[c] };
                out[c] = y * self.delay_mix + x;
                let w = (x + y) * self.delay_feedback; // (the first echo is already scaled by the feedback)
                if c == 0 {
                    self.line_l[self.at[c]] = w;
                } else {
                    self.line_r[self.at[c]] = w;
                }
                self.at[c] += 1;
            }
            self.tail = if out[0].abs() > 0.001 || out[1].abs() > 0.001 { hold } else { self.tail - 1 };
            l[i] = out[0];
            r[i] = out[1];
        }
        true
    }

    fn render_voices(&mut self, l: &mut [f32], r: &mut [f32], n: usize, song_beats: f64) -> bool {
        let mut played = false;
        for v in &mut self.voices {
            if v.active() {
                played = true;
                v.render(&mut self.m, l, r, n, song_beats);
            }
        }
        played
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, tempo_in: f64, song_beats: f64) {
        if self.m.p[flm::ENABLE as usize] < 0.5 || n == 0 {
            return;
        }
        debug_assert!(n <= 512);
        let tempo = if tempo_in > 0.0 { tempo_in } else { 120.0 };
        if self.mono_switched {
            self.mono_switched = false;
            if self.m.p[flm::MONO as usize] != 0.0 {
                for i in 1..MAX_VOICES as usize {
                    let mut v = std::mem::take(&mut self.voices[i]);
                    v.reset(&mut self.m);
                    self.voices[i] = v;
                }
            }
        }
        if self.env_dirty {
            self.update_envelopes();
        }
        if self.lfo_dirty {
            self.update_lfo();
        }
        let period = if self.m.lfo_mode == 2 {
            ((self.m.lfo_beat * 60.0) / tempo) as f32
        } else {
            lfo_period_seconds(self.m.p[flm::LFO_RATE as usize] + if self.m.mw_dest == 8 { self.m.mw_term() } else { 0.0 }) as f32
        };
        self.m.lfo_inc = 1.0 / (period as f64 * self.m.fs);
        self.scratch_l[..n].fill(0.0);
        self.scratch_r[..n].fill(0.0);
        let mut any = false;
        if self.arp_mode == 0 {
            let played = {
                let (sl, sr) = (std::mem::replace(&mut self.scratch_l, [0.0; 512]), std::mem::replace(&mut self.scratch_r, [0.0; 512]));
                // render_voices borrows self.voices/self.m; scratch taken out to satisfy the borrow checker
                let mut sl = sl;
                let mut sr = sr;
                let played = self.render_voices(&mut sl, &mut sr, n, song_beats);
                self.scratch_l = sl;
                self.scratch_r = sr;
                played
            };
            let eff = {
                let mut sl = std::mem::replace(&mut self.scratch_l, [0.0; 512]);
                let mut sr = std::mem::replace(&mut self.scratch_r, [0.0; 512]);
                let eff = self.effects(&mut sl[..n], &mut sr[..n], n, tempo, played);
                self.scratch_l = sl;
                self.scratch_r = sr;
                eff
            };
            any = eff || played;
            let p = n as f64 * self.m.lfo_inc + self.m.lfo_free;
            self.m.lfo_free = p - p as i32 as f64;
        } else {
            let step = arp_step_beats(self.m.p[flm::ARP_RATE as usize]) * 60.0 * (self.m.fs / tempo);
            let mut pos = 0usize;
            while pos < n {
                if self.arp_clock >= 0.0 {
                    self.arp_clock -= step;
                    for v in &mut self.voices {
                        if v.active() {
                            v.release_now();
                        }
                    }
                    if self.arp_count != 0 {
                        self.arp_index = self.arp_index.clamp(0, self.arp_count - 1);
                        let (k, vel) = (self.arp_key[self.arp_index] as i32, self.arp_velocity[self.arp_index]);
                        self.note_on(k, vel, 0.5, 0.0);
                        if self.arp_mode == 5 {
                            self.arp_index = (((self.arp_count - 1) as f64 * self.m.rng.unit() as f64 + 0.5) as i32)
                                .clamp(0, self.arp_count as i32 - 1) as usize;
                        } else {
                            self.arp_index += 1;
                            if self.arp_index >= self.arp_count {
                                self.arp_index = 0;
                            }
                        }
                    }
                }
                let seg = (((-self.arp_clock) as i32).max(1) as usize).min(n - pos);
                self.arp_clock += seg as f64;
                let played = {
                    let mut sl = std::mem::replace(&mut self.scratch_l, [0.0; 512]);
                    let mut sr = std::mem::replace(&mut self.scratch_r, [0.0; 512]);
                    let played = self.render_voices(&mut sl[pos..pos + seg], &mut sr[pos..pos + seg], seg, song_beats);
                    self.scratch_l = sl;
                    self.scratch_r = sr;
                    played
                };
                let eff = {
                    let mut sl = std::mem::replace(&mut self.scratch_l, [0.0; 512]);
                    let mut sr = std::mem::replace(&mut self.scratch_r, [0.0; 512]);
                    let eff = self.effects(&mut sl[pos..pos + seg], &mut sr[pos..pos + seg], seg, tempo, played);
                    self.scratch_l = sl;
                    self.scratch_r = sr;
                    eff
                };
                any = (eff || played) || any;
                pos += seg;
            }
        }
        if any {
            for i in 0..n {
                left[i] += self.scratch_l[i];
                right[i] += self.scratch_r[i];
            }
        }
    }

    fn reset(&mut self) {
        self.line_l.fill(0.0);
        self.line_r.fill(0.0);
        self.at = [0, 0];
        self.lp = [0.0, 0.0];
        self.held = [0.0; 128];
        self.counter = 0;
        for i in 0..MAX_VOICES as usize {
            let mut v = std::mem::take(&mut self.voices[i]);
            v.reset(&mut self.m);
            self.voices[i] = v;
        }
        self.last_key = -1;
        self.tail = 0;
        self.m.lfo_free = 0.0;
        self.arp_clock = 0.0;
        self.arp_index = 0;
        self.arp_count = 0;
    }
}

/// The engine as the instrument drives it (audio thread, except the constructor and prepare).
pub struct Engine {
    imp: EngineImpl,
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Engine { imp: EngineImpl::new() };
        e.prepare(44100.0);
        e
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.imp.m.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        let frames = ((self.imp.m.fs + self.imp.m.fs) as i32).max(1) as usize;
        self.imp.line_l = vec![0.0; frames];
        self.imp.line_r = vec![0.0; frames];
        self.imp.env_dirty = true;
        self.imp.lfo_dirty = true;
        self.imp.reset();
    }

    pub fn sample_rate(&self) -> f64 {
        self.imp.m.fs
    }

    /// FLM's parameter `index` (1…59; 0 = Enable), value 0…1.
    pub fn set_param(&mut self, index: i32, value: f32) {
        if index < 0 || index >= FLM_PARAM_COUNT as i32 || !value.is_finite() {
            return;
        }
        if self.imp.m.p[index as usize] == value {
            return;
        }
        self.imp.m.p[index as usize] = value;
        self.imp.apply(index);
    }

    pub fn param(&self, index: i32) -> f32 {
        if index >= 0 && index < FLM_PARAM_COUNT as i32 {
            self.imp.m.p[index as usize]
        } else {
            0.0
        }
    }

    /// velocity 0…1 (0 = note off), pan 0…1 (½ = centre), pitch = the note's own offset in semitones
    pub fn note(&mut self, key: i32, velocity: f32, pan: f32, pitch: f32) {
        self.imp.note(key, velocity, pan, pitch);
    }

    pub fn set_pitch_offset(&mut self, semitones: f32) {
        self.imp.m.pitch_offset = semitones;
    }

    /// a slide note of the host: the sounding voices glide to `key` + `cents` over `samples`, keeping their keys
    pub fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        self.imp.slide_to(key, cents, samples);
    }

    pub fn set_mod_wheel(&mut self, value: f32) {
        self.imp.m.mw = value;
        self.imp.lfo_dirty = true;
    }

    pub fn set_pitch_bend(&mut self, value: f32) {
        self.imp.m.bend = value;
    }

    pub fn all_notes_off(&mut self) {
        self.imp.held = [0.0; 128];
        self.imp.arp_count = 0;
        self.imp.arp_index = 0;
        self.imp.arp_clock = 0.0;
        for v in &mut self.imp.voices {
            if v.active() {
                v.release_now();
            }
        }
    }

    pub fn reset(&mut self) {
        self.imp.reset();
    }

    /// adds `n` samples; song_beats ≥ 0 = the transport plays (the position at the first sample)
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, tempo: f64, song_beats: f64) {
        let mut pos = 0usize;
        while pos < n {
            let c = 512.min(n - pos);
            let sb = if song_beats >= 0.0 {
                song_beats + pos as f64 * (if tempo > 0.0 { tempo } else { 120.0 }) / (60.0 * self.imp.m.fs)
            } else {
                song_beats
            };
            self.imp.render(&mut left[pos..pos + c], &mut right[pos..pos + c], c, tempo, sb);
            pos += c;
        }
    }

    pub fn idle(&self) -> bool {
        self.active_voices() == 0 && self.imp.tail < 1
    }

    pub fn active_voices(&self) -> i32 {
        self.imp.voices.iter().filter(|v| v.active()).count() as i32
    }

    pub fn seed(&mut self, s: u32) {
        self.imp.m.rng.s = s;
    }
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new()
    }
}

/// One note for the reference renderer
#[derive(Clone, Copy, Debug)]
pub struct RefNote {
    pub start: i32,
    pub key: i32,
    pub velocity: f32,
    pub pan: f32,
    pub release: i32, // sample of the note-off (−1: held)
}

/// Renders FLM's parameters (60 values, [0] = Enable) like the module: host blocks of `block` samples split at every
/// event, tempo `bpm`, song_pos ≥ 0 = the transport plays from that position (beats). Interleaved stereo (2·length).
pub fn render_reference(
    flm_params: &[f32],
    notes: &[RefNote],
    sample_rate: f64,
    length: i32,
    block_in: i32,
    bpm: f64,
    song_pos: f64,
    seed: u32,
) -> Vec<f32> {
    let mut e = Engine::new();
    e.prepare(sample_rate);
    e.seed(seed);
    for i in 0..FLM_PARAM_COUNT.min(flm_params.len()) {
        e.set_param(i as i32, flm_params[i]);
    }
    struct Event {
        at: i32,
        key: i32,
        velocity: f32,
        pan: f32,
    }
    let mut events: Vec<Event> = Vec::new();
    for n in notes {
        events.push(Event { at: n.start, key: n.key, velocity: n.velocity, pan: n.pan });
        if n.release >= 0 {
            events.push(Event { at: n.release, key: n.key, velocity: 0.0, pan: 0.5 });
        }
    }
    events.sort_by_key(|e| e.at);
    let len = length.max(0) as usize;
    let mut l = vec![0.0f32; len];
    let mut r = vec![0.0f32; len];
    let mut next = 0usize;
    let block = block_in.max(1);
    let mut pos = 0i32;
    while pos < length {
        while next < events.len() && events[next].at <= pos {
            e.note(events[next].key, events[next].velocity, events[next].pan, 0.0);
            next += 1;
        }
        let mut n = (block - pos % block).min(length - pos);
        if next < events.len() {
            n = n.min(events[next].at - pos);
        }
        let sb = if song_pos >= 0.0 {
            song_pos + pos as f64 * bpm / (60.0 * sample_rate)
        } else {
            -1.0
        };
        let p = pos as usize;
        e.render(&mut l[p..], &mut r[p..], n as usize, bpm, sb);
        pos += n;
    }
    let mut out = vec![0.0f32; len * 2];
    for i in 0..len {
        out[i * 2] = l[i];
        out[i * 2 + 1] = r[i];
    }
    out
}

// --- the instrument (PocketSuperSawInstrument in PocketSuperSaw.cpp) ---
//
// Boundary: the C++ wrapper is an `Instrument` driven through `ChannelDef`
// atomics; here it is a plain struct with the same semantics (values taken at
// render/note-on, live channel pitch, next-note expression), fed by
// `configure` with the channel fields it reads instead of a `ChannelDef`.

const CHUNK: usize = 512;
/// `midictl::ccBase + 1`: an imported .flm mod-wheel lane.
pub const CC_BASE_PLUS_1: i32 = 0x1000 + 1;

/// The Pocket SuperSaw instrument wrapper.
pub struct PocketSuperSawInstrument {
    engine: Engine,
    values: [f32; PARAM_COUNT],
    version: u32,
    taken: u32,
    tempo: f32,
    pitch_cents: f32,
    wheel_range: f32,
    live: host_slide::LiveChannelPitch,
    next_pan: f32,
    next_cents: f32,
    rate: f64,
    last_ticks: f64,
    song_beats: f64,
    playing: bool,
    buf_l: [f32; CHUNK],
    buf_r: [f32; CHUNK],
}

impl Default for PocketSuperSawInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl PocketSuperSawInstrument {
    pub fn new() -> Self {
        let d = pocket_super_saw_defaults();
        let mut values = [0.0f32; PARAM_COUNT];
        values.copy_from_slice(&d);
        PocketSuperSawInstrument {
            engine: Engine::new(), values, version: 1, taken: 0, tempo: 120.0,
            pitch_cents: 0.0, wheel_range: 2.0, live: host_slide::LiveChannelPitch::default(),
            next_pan: 0.0, next_cents: 0.0, rate: 44100.0, last_ticks: -1.0, song_beats: 0.0,
            playing: false, buf_l: [0.0; CHUNK], buf_r: [0.0; CHUNK],
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.engine.prepare(sample_rate);
        self.rate = sample_rate;
        self.last_ticks = -1.0;
        self.version = self.version.wrapping_add(1);
    }

    /// UI thread: the channel's values; the audio thread takes them at its next call.
    /// `pitch` = the channel's sampler pitch (semitones), `pitch_range` = its misc pitch range.
    pub fn configure(&mut self, model_params: &[f32], bpm: f64, pitch: f32, pitch_range: i32) {
        self.tempo = if bpm > 0.0 { bpm as f32 } else { 120.0 };
        self.pitch_cents = pitch * 100.0;
        self.wheel_range = pitch_range.max(1) as f32;
        let d = pocket_super_saw_defaults();
        let mut changed = false;
        for i in 0..PARAM_COUNT {
            let raw = if i < model_params.len() { model_params[i] } else { d[i] };
            let v = if raw.is_finite() { raw.clamp(0.0, 1.0) } else { d[i] };
            if self.values[i] != v {
                self.values[i] = v;
                changed = true;
            }
        }
        if changed {
            self.version = self.version.wrapping_add(1);
        }
    }

    pub fn set_parameter(&mut self, index: i32, value: f32) {
        if index == CC_BASE_PLUS_1 && value.is_finite() {
            // round 190dw item 4: an imported .flm mod-wheel lane
            self.engine.set_mod_wheel(value.clamp(0.0, 1.0));
            return;
        }
        if index < 0 || index >= PARAM_COUNT as i32 || !value.is_finite() {
            return;
        }
        let v = value.clamp(0.0, 1.0);
        self.values[index as usize] = v;
        self.engine.set_param(index + 1, v);
    }

    pub fn set_next_note_expression(&mut self, pan: f32, cents: f32) {
        self.next_pan = pan;
        self.next_cents = cents;
    }

    /// the channel's pitch as the rack gives it before every render (PITCH knob; fine tune + main pitch)
    pub fn set_channel_pitch_now(&mut self, knob: f32, rest: f32) {
        self.live.set(knob, rest);
    }

    /// the MIDI wheel: the rack gives it in semitones of the channel's pitch range; the module bends by its own
    /// Pitch bend range (as FLM's does), so the wheel's throw (−1…1) goes to the engine
    pub fn pitch_bend(&mut self, semitones: f32) {
        self.engine.set_pitch_bend(if semitones.is_finite() { semitones / self.wheel_range } else { 0.0 });
    }

    /// FL's channel Porta / Mono and slide notes: the voices take the rack's glide at note on and follow a slide note
    pub fn follows_channel_porta(&self) -> bool {
        true
    }

    pub fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        self.engine.slide_to(key.clamp(0, 127), cents - self.live_rest(), samples);
    }

    pub fn note_on(&mut self, key: i32, velocity: f32) {
        self.take();
        // FLM's note: the velocity as it is (0 would be a note off), pan 0…1
        let vel = velocity.clamp(0.0, 1.0).max(1.0 / 255.0);
        let pan = (0.5 + 0.5 * self.next_pan).clamp(0.0, 1.0);
        let pitch = (self.next_cents - self.live_rest()) * 0.01;
        self.engine.note(key.clamp(0, 127), vel, pan, pitch);
        self.next_pan = 0.0;
        self.next_cents = 0.0;
    }

    pub fn note_off(&mut self, key: i32) {
        self.engine.note(key.clamp(0, 127), 0.0, 0.5, 0.0);
    }

    pub fn all_notes_off(&mut self) {
        self.engine.all_notes_off();
    }

    pub fn panic(&mut self) {
        self.engine.reset();
    }

    pub fn control_change(&mut self, cc: i32, value: f32) {
        if cc == 1 {
            self.engine.set_mod_wheel(value.clamp(0.0, 1.0));
        }
    }

    pub fn idle(&self) -> bool {
        self.engine.idle()
    }

    /// `ppq` = the project's pulses per quarter (the C++ transport's).
    pub fn set_song_position(&mut self, ticks: f64, ppq: f64) {
        self.playing = self.last_ticks >= 0.0 && ticks != self.last_ticks;
        self.last_ticks = ticks;
        self.song_beats = ticks / ppq;
    }

    pub fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        self.take();
        if n == 0 || self.engine.sample_rate() != self.rate {
            return;
        }
        self.engine.set_pitch_offset((if self.live.knob.is_nan() { self.pitch_cents } else { self.live.now() }) * 0.01);
        let bpm = self.tempo as f64;
        let mut pos = 0usize;
        while pos < n {
            let c = CHUNK.min(n - pos);
            self.buf_l[..c].fill(0.0);
            self.buf_r[..c].fill(0.0);
            let sb = if self.playing {
                self.song_beats + pos as f64 * bpm / (60.0 * self.rate)
            } else {
                -1.0
            };
            self.engine.render(&mut self.buf_l[..c], &mut self.buf_r[..c], c, bpm, sb);
            for i in 0..c {
                left[pos + i] += self.buf_l[i] * gain_left;
                right[pos + i] += self.buf_r[i] * gain_right;
            }
            pos += c;
        }
    }

    fn live_rest(&self) -> f32 {
        if self.live.rest.is_nan() { 0.0 } else { self.live.rest }
    }

    fn take(&mut self) {
        if self.version == self.taken {
            return;
        }
        self.taken = self.version;
        for i in 0..PARAM_COUNT {
            self.engine.set_param(i as i32 + 1, self.values[i]);
        }
    }
}

/// `makePocketSuperSawInstrument()` in the C++.
pub fn make_pocket_super_saw_instrument() -> PocketSuperSawInstrument {
    PocketSuperSawInstrument::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    // PocketSuperSaw190byTests.inc (pocket190by_supersaw_laws_and_defaults and
    // pocket190by_supersaw_channel_parameters_round_trip).

    #[test]
    fn laws() {
        assert_eq!(envelope_seconds(0.0), 0.0);
        assert!((envelope_seconds(0.01) - 0.00270).abs() < 0.00005);
        assert!((envelope_seconds(0.1) - 0.0302).abs() < 0.0003);
        assert!((envelope_seconds(0.5) - 0.305).abs() < 0.003);
        assert!((envelope_seconds(0.9) - 3.93).abs() < 0.03);
        assert!((envelope_seconds(1.0) - 31.0).abs() < 0.01);
        assert_eq!(envelope_seconds(2.0), envelope_seconds(1.0)); // clamped
        assert_eq!(envelope_step(0.0, 44100.0), 1.0);
        assert!((1.0 / envelope_step(0.5, 44100.0) - 0.305 * 44100.0).abs() < 200.0);

        assert_eq!(unison_count(0.0), 1);
        assert_eq!(unison_count(0.09090909), 2);
        assert_eq!(unison_count(0.5), 6);
        assert_eq!(unison_count(1.0), 12);
        for n in 1..=12 {
            let v = (n as f32 - 0.5) / 11.0;
            assert_eq!(unison_count(v), n);
        }

        assert_eq!(detune_ratio(0, 1, 1.0, 0.5), 1.0);
        assert!((detune_ratio(0, 7, 1.0, 0.5) - (2.0f32).powf(-1.0 / 12.0)).abs() < 1e-6);
        assert!((detune_ratio(6, 7, 1.0, 0.5) - (2.0f32).powf(1.0 / 12.0)).abs() < 1e-6);
        assert!((detune_ratio(3, 7, 1.0, 0.5) - 1.0).abs() < 1e-6);
        assert!((detune_ratio(6, 7, 0.5, 0.5) - (2.0f32).powf(0.25 / 12.0)).abs() < 1e-6);
        for curve in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            for u in 1..7 {
                assert!(detune_ratio(u, 7, 0.7, curve) > detune_ratio(u - 1, 7, 0.7, curve));
            }
        }
        assert!(detune_ratio(3, 7, 1.0, 1.0) < detune_ratio(3, 7, 1.0, 0.5));
        assert!(detune_ratio(3, 7, 1.0, 0.0) > detune_ratio(3, 7, 1.0, 0.5));

        assert!((20.0 * (voice_normaliser(1) as f64).log10() + 1.0).abs() < 1e-4);
        assert!((20.0 * (voice_normaliser(12) as f64).log10() + 12.0).abs() < 1e-4);

        assert!((cutoff_hz(0.0, 0.5, 0.0, 0.0, 60.0) - 16.0).abs() < 1e-3);
        assert_eq!(cutoff_hz(1.0, 0.5, 0.0, 0.0, 60.0), 20000.0);
        assert!((cutoff_hz(0.5, 0.5, 0.0, 0.0, 60.0) - (2.0f64).powf(9.15)).abs() < 0.1);
        assert!((cutoff_hz(0.2, 1.0, 0.25, 0.0, 60.0) / cutoff_hz(0.2, 0.5, 0.0, 0.0, 60.0) - 4.0).abs() < 1e-3);
        assert!((cutoff_hz(0.2, 0.5, 0.0, 1.0, 60.0) / cutoff_hz(0.2, 0.5, 0.0, 1.0, 48.0) - 2.0).abs() < 1e-3);

        assert!((lfo_period_seconds(0.0) - (30.0 + 1.0 / 30.0)).abs() < 1e-4);
        assert!((lfo_period_seconds(1.0) - 1.0 / 30.0).abs() < 1e-6);
        assert_eq!(lfo_beat_length(0.0), 0.125);
        assert_eq!(lfo_beat_length(2.5 / 9.0), 0.75);
        assert_eq!(lfo_beat_length(3.5 / 9.0), 0.5);
        assert_eq!(lfo_beat_length(1.0), 32.0);
        assert_eq!(arp_step_beats(0.2), 0.25);
        assert_eq!(arp_step_beats(1.0), 1.0);
        assert_eq!(arp_step_beats(0.0), 0.125);
        assert_eq!(delay_beats(0.775), 0.75);
        assert_eq!(delay_beats(0.0), 0.25);
        assert_eq!(delay_beats(1.0), 1.0);
        assert_eq!(transpose_semitones(0.5), 0);
        assert_eq!(transpose_semitones(0.0), -12);
        assert_eq!(transpose_semitones(1.0), 12);
        assert_eq!(bend_range_semitones(0.1), 2);
        assert_eq!(bend_range_semitones(1.0), 12);
        assert_eq!(bend_range_semitones(0.0), 1);
        assert_eq!(voice_limit(0.5), 4);
        assert_eq!(voice_limit(0.0), 1);
        assert_eq!(voice_limit(1.0), 8);
    }

    #[test]
    fn wave_tables() {
        assert_eq!(wave_table_harmonics(440.0, 44100.0), 51);
        assert_eq!(wave_table_harmonics(440.0, 96000.0), 110);
        assert_eq!(wave_table_harmonics(20.0, 44100.0), 1024);
        assert_eq!(wave_table_harmonics(15000.0, 44100.0), 2);
        for f in [55.0, 440.0, 3520.0, 9000.0] {
            for fs in [44100.0, 48000.0, 96000.0] {
                assert!((wave_table_harmonics(f, fs) - 1) as f64 * f <= fs * 0.5 + 1e-6);
            }
        }
        let t = wave_table(20.0, 44100.0);
        assert_eq!(t.len(), 2048);
        let peak = t.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        let mean: f64 = t.iter().map(|&v| v as f64).sum::<f64>() / 2048.0;
        assert!(peak > 0.95 && peak <= 1.0);
        assert!(mean.abs() < 1e-3);
        assert!((t[512] - 0.849f32 * 0.5).abs() < 0.01); // the falling ramp
        let one = wave_table(15000.0, 44100.0); // two harmonics
        let expect = 0.540423f32
            * ((6.283185307f32 * 100.0 / 2048.0).sin()
                + 0.5 * (6.283185307f32 * 200.0 / 2048.0).sin());
        assert!((one[100] - expect).abs() < 1e-4);
    }

    #[test]
    fn defaults_and_params() {
        let d = defaults();
        assert_eq!(d[0], 1.0);
        assert_eq!(d[1], 1.0);
        assert_eq!(d[4], 0.0);
        assert_eq!(d[5], 0.2);
        assert_eq!(d[19], 1.0);
        assert_eq!(d[32], 1.0);
        assert_eq!(d[33], 0.5);
        assert_eq!(d[36], 0.5);
        assert_eq!(d[51], 0.5);
        assert_eq!(d[53], 1.0);
        assert_eq!(d[54], 0.775);
        assert_eq!(d[55], 0.4);
        assert_eq!(d[56], 0.0);
        assert_eq!(d[57], 0.5);
        assert_eq!(d[58], 0.5);
        assert_eq!(d[43], 0.0);

        // FLM's 60 values → the channel's 59 (FLM k + 1 at k), clamped; fewer than 60 = no state
        let mut flm_params: Vec<f32> = (0..60).map(|i| i as f32 / 64.0).collect();
        let values = pocket_super_saw_params(&flm_params);
        assert_eq!(values.len(), PARAM_COUNT);
        for i in 0..PARAM_COUNT {
            assert_eq!(values[i], flm_params[i + 1]);
        }
        assert!(pocket_super_saw_params(&vec![0.5f32; 59]).is_empty());
        flm_params[5] = 7.0;
        flm_params[6] = -2.0;
        flm_params[7] = f32::NAN;
        let clamped = pocket_super_saw_params(&flm_params);
        assert_eq!(clamped[4], 1.0);
        assert_eq!(clamped[5], 0.0);
        assert_eq!(clamped[6], 0.0);

        let d = pocket_super_saw_defaults();
        assert_eq!(d.len(), PARAM_COUNT);
        assert_eq!(d[0], 1.0);
        assert_eq!(d[4], 0.2);
        assert_eq!(d[18], 1.0);
        assert_eq!(d[53], 0.775);
    }

    #[test]
    fn channel_parameters_round_trip() {
        // the automatable table: every FLM parameter but the unused 43
        assert_eq!(INFOS.len(), 58);
        assert!(info_by_index(42).is_none());
        let cutoff = info_by_name("Filter cutoff").expect("cutoff info");
        assert_eq!(cutoff.index, 18);

        // an empty channel reads the defaults
        let mut params: Vec<f32> = Vec::new();
        assert_eq!(raw_value(&params, 18), Some(1.0));
        assert_eq!(raw_value(&params, 4), Some(0.2));
        assert_eq!(raw_value(&params, 42), Some(0.0));
        assert_eq!(raw_value(&params, 59), None);
        assert_eq!(raw_value(&params, -1), None);
        assert!(!set_value(&mut params, 59, 0.5));
        for info in INFOS {
            let v = 0.01 * (info.index + 1) as f32;
            assert!(set_value(&mut params, info.index, v));
            assert!((raw_value(&params, info.index).unwrap() - v).abs() < 1e-6);
            assert!(!param_text(info.index, v).is_empty());
        }
        assert_eq!(params.len(), PARAM_COUNT);
        assert_eq!(params[42], 0.0); // (FLM's unused 43 keeps its default)
    }

    #[test]
    fn param_texts() {
        // texts as FLM shows them (PocketSuperSaw190byTests.inc)
        assert_eq!(param_text(flm::UNISON - 1, 0.09090909), "2");
        assert_eq!(param_text(flm::TRANSPOSE - 1, 1.0), "+12 st");
        assert_eq!(param_text(flm::PAN - 1, 0.5), "0.0");
        assert_eq!(param_text(flm::TRIM - 1, 0.5), "-9.0 dB");
        assert_eq!(param_text(flm::LFO_RATE - 1, 1.0), "30.00 Hz");
        assert_eq!(param_text(flm::DELAY_TIME - 1, 0.775), "1/8.");
        // further branches of the same switch
        assert_eq!(param_text(flm::PULSE_MODE - 1, 0.6), "On");
        assert_eq!(param_text(flm::PULSE_MODE - 1, 0.4), "Off");
        assert_eq!(param_text(flm::SUPER_SYNC - 1, 0.0), "Off");
        assert_eq!(param_text(flm::DETUNE - 1, 0.5), "25 cents");
        assert_eq!(param_text(flm::CUTOFF - 1, 0.0), "16 Hz");
        assert_eq!(param_text(flm::BEND_RANGE - 1, 0.0), "1 st");
        assert_eq!(param_text(flm::LFO_SHAPE - 1, 0.0), "Sine");
        assert_eq!(param_text(flm::LFO_MODE - 1, 0.0), "Free");
        assert_eq!(param_text(flm::LFO_MODE - 1, 1.0), "Tempo sync");
        assert_eq!(param_text(flm::LFO_BEAT - 1, 0.0), "1/32");
        assert_eq!(param_text(flm::LFO_BEAT - 1, 1.0), "8 bars");
        assert_eq!(param_text(flm::ARP_MODE - 1, 1.0), "Random");
        assert_eq!(param_text(flm::VOICES - 1, 0.5), "4");
        assert_eq!(param_text(flm::DELAY_FILTER - 1, 0.5), "Off");
        assert_eq!(param_text(flm::DELAY_FILTER - 1, 1.0), "HP 100%");
        assert_eq!(param_text(flm::DELAY_FILTER - 1, 0.0), "LP 100%");
        assert_eq!(param_text(flm::LEVEL - 1, 0.25), "25%");
        assert!(!param_text(flm::LEVEL_ATTACK - 1, 0.0).is_empty());
    }

    // --- engine tests, derived from ../tests/PocketSuperSaw190byTests.inc ---

    fn patch(changes: &[(i32, f32)]) -> Vec<f32> {
        let mut p = defaults().to_vec();
        for &(k, v) in changes {
            p[k as usize] = v;
        }
        p
    }

    fn rnote(start: i32, key: i32, velocity: f32, pan: f32, release: i32) -> RefNote {
        RefNote { start, key, velocity, pan, release }
    }

    fn render(p: &[f32], notes: &[RefNote], fs: f64, seconds: f64) -> Vec<f32> {
        render_reference(p, notes, fs, (seconds * fs) as i32, 512, 120.0, -1.0, 12345)
    }

    fn render_at(p: &[f32], notes: &[RefNote], fs: f64, seconds: f64, bpm: f64, song_pos: f64) -> Vec<f32> {
        render_reference(p, notes, fs, (seconds * fs) as i32, 512, bpm, song_pos, 12345)
    }

    fn mono(y: &[f32], channel: usize) -> Vec<f32> {
        y.iter().skip(channel).step_by(2).copied().collect()
    }

    fn rms(x: &[f32], from: usize, to: usize) -> f64 {
        let from = from.min(x.len());
        let to = to.min(x.len()).max(from);
        let mut a = 0.0f64;
        for v in &x[from..to] {
            a += *v as f64 * *v as f64;
        }
        (a / (to - from).max(1) as f64).sqrt()
    }

    fn db(v: f64) -> f64 {
        20.0 * v.max(1e-12).log10()
    }

    // amplitude of the component at f (Hz) over [from, to), Hann window
    fn tone(x: &[f32], from: usize, to: usize, f: f64, fs: f64) -> f64 {
        let (mut re, mut im, mut wsum) = (0.0f64, 0.0f64, 0.0f64);
        let n = to - from;
        for i in 0..n {
            let w = 0.5 - 0.5 * (6.283185307179586 * i as f64 / (n - 1) as f64).cos();
            let a = 6.283185307179586 * f * i as f64 / fs;
            re += w * x[from + i] as f64 * a.cos();
            im += w * x[from + i] as f64 * a.sin();
            wsum += w;
        }
        2.0 * (re * re + im * im).sqrt() / wsum
    }

    // the strongest component near `guess` (± 3 %), in Hz, to about 0.01 %
    fn pitch_near(x: &[f32], from: usize, to: usize, guess: f64, fs: f64) -> f64 {
        let (mut best, mut best_a) = (guess, -1.0f64);
        let mut span = 0.03f64;
        while span > 1e-5 {
            let centre = best;
            for k in -8..=8 {
                let f = centre * (1.0 + span * k as f64 / 8.0);
                let a = tone(x, from, to, f, fs);
                if a > best_a {
                    best_a = a;
                    best = f;
                }
            }
            span *= 0.25;
        }
        best
    }

    fn cents_err(f: f64, hz: f64) -> f64 {
        1200.0 * (f / hz).log2()
    }

    fn unison_value(n: i32) -> f32 {
        (n as f32 - 0.5) / 11.0
    }

    #[test]
    fn engine_tuning_and_sample_rates() {
        let p = patch(&[(flm::RETRIG_PHASES, 1.0)]);
        let mut levels = [0.0f64; 2];
        for (r, fs) in [(0usize, 44100.0f64), (1, 96000.0)] {
            for (key, hz) in [(69i32, 440.0f64), (57, 220.0), (81, 880.0), (36, 65.40639)] {
                let x = mono(&render(&p, &[rnote(0, key, 1.0, 0.5, -1)], fs, 1.0), 0);
                let f = pitch_near(&x, (0.2 * fs) as usize, (0.9 * fs) as usize, hz, fs);
                assert!(cents_err(f, hz).abs() < 1.0, "fs={fs} key={key} f={f}");
            }
            // transpose +12 st: key 57 sounds 440
            let x = mono(
                &render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::TRANSPOSE, 1.0)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.6),
                0,
            );
            assert!(cents_err(pitch_near(&x, (0.1 * fs) as usize, (0.55 * fs) as usize, 440.0, fs), 440.0).abs() < 1.0);
            // level of the default patch (one saw, −1 dB normaliser): the same at every rate
            let y = render(&p, &[rnote(0, 60, 1.0, 0.5, (0.5 * fs) as i32)], fs, 1.0);
            let x = mono(&y, 0);
            levels[r] = db(rms(&x, (0.1 * fs) as usize, (0.4 * fs) as usize));
            assert!((levels[r] - db(0.849 / (3.0f64).sqrt() * (10.0f64).powf(-0.05))).abs() < 0.35);
            // left = right at the centre
            assert!((rms(&mono(&y, 1), (0.1 * fs) as usize, (0.4 * fs) as usize) - rms(&x, (0.1 * fs) as usize, (0.4 * fs) as usize)).abs() < 1e-6);
            // the default release (T(0.05) = 14.2 ms): silent 50 ms after the note-off
            assert_eq!(rms(&x, (0.55 * fs) as usize, (0.6 * fs) as usize), 0.0);
            // a 0.25 s attack (Level EG Attack 0.5 → T(0.45)) reaches half amplitude (level = value²) at 70.7 % of it
            let slow = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::LEVEL_ATTACK, 0.5)]), &[rnote(0, 60, 1.0, 0.5, -1)], fs, 0.6), 0);
            let full = rms(&slow, (0.4 * fs) as usize, (0.55 * fs) as usize);
            let mut attack_at = 0.0f64;
            let mut i = 0usize;
            while i + (0.01 * fs) as usize <= slow.len() {
                if rms(&slow, i, i + (0.01 * fs) as usize) >= 0.5 * full {
                    attack_at = (i as f64 + 0.005 * fs) / fs;
                    break;
                }
                i += (0.001 * fs) as usize;
            }
            let t = envelope_seconds(0.45) as f64;
            assert!((attack_at - (0.5f64).sqrt() * t).abs() < 0.012, "fs={fs} attack_at={attack_at} t={t}");
        }
        assert!((levels[0] - levels[1]).abs() < 0.1);
    }

    #[test]
    fn engine_silence_and_idle() {
        for fs in [44100.0f64, 96000.0] {
            // no note: nothing, whatever the settings
            let loud = patch(&[
                (flm::DELAY_MIX, 1.0), (flm::DISTORTION, 1.0), (flm::RESONANCE, 1.0),
                (flm::UNISON, 1.0), (flm::ARP_MODE, 0.3), (flm::SUPER_SYNC, 1.0),
            ]);
            for p in [defaults().to_vec(), loud] {
                let y = render(&p, &[], fs, 0.5);
                assert!(y.iter().all(|&v| v == 0.0));
            }
            // Enable off: nothing even with a note
            let y = render(&patch(&[(flm::ENABLE, 0.0)]), &[rnote(0, 60, 1.0, 0.5, -1)], fs, 0.2);
            assert!(y.iter().all(|&v| v == 0.0));
            // a released voice ends, the engine goes idle and its output is exactly zero; no NaN on the way
            let mut e = Engine::new();
            e.prepare(fs);
            assert!(e.idle() && e.active_voices() == 0);
            e.set_param(flm::RESONANCE, 1.0);
            e.set_param(flm::CUTOFF, 0.6);
            e.set_param(flm::UNISON, 1.0);
            e.set_param(flm::DISTORTION, 0.7);
            let mut l = vec![0.0f32; 4096];
            let mut r = vec![0.0f32; 4096];
            e.note(60, 1.0, 0.5, 0.0);
            e.note(64, 0.5, 0.2, 0.0);
            let (mut finite, mut sounded) = (true, false);
            let blocks = 6 + (4.5 * fs / 4096.0) as i32;
            for b in 0..blocks {
                l.fill(0.0);
                r.fill(0.0);
                e.render(&mut l, &mut r, 4096, 120.0, -1.0);
                for i in 0..4096 {
                    finite = finite && l[i].is_finite() && r[i].is_finite() && l[i].abs() < 8.0;
                    sounded = sounded || l[i] != 0.0;
                }
                if b == 4 {
                    assert_eq!(e.active_voices(), 2);
                    assert!(!e.idle());
                    e.note(60, 0.0, 0.5, 0.0);
                    e.note(64, 0.0, 0.5, 0.0);
                }
            }
            assert!(finite && sounded);
            assert_eq!(e.active_voices(), 0);
            assert!(e.idle());
            l.fill(0.0);
            r.fill(0.0);
            e.render(&mut l, &mut r, 4096, 120.0, -1.0);
            assert!(l.iter().all(|&v| v == 0.0) && r.iter().all(|&v| v == 0.0));
        }
    }

    #[test]
    fn engine_unison_detune_stereo_sub_pulse() {
        let fs = 48000.0f64;
        // two oscillators at Detune 1: one semitone below and above the note; nothing at the centre
        {
            let x = mono(
                &render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::UNISON, unison_value(2)), (flm::DETUNE, 1.0)]), &[rnote(0, 69, 1.0, 0.5, -1)], fs, 1.5),
                0,
            );
            let lo = 440.0 * (2.0f64).powf(-1.0 / 12.0);
            let hi = 440.0 * (2.0f64).powf(1.0 / 12.0);
            assert!(cents_err(pitch_near(&x, 4800, 67200, lo, fs), lo).abs() < 1.5);
            assert!(cents_err(pitch_near(&x, 4800, 67200, hi, fs), hi).abs() < 1.5);
            assert!(tone(&x, 4800, 67200, 440.0, fs) < 0.05 * tone(&x, 4800, 67200, lo, fs));
        }
        // level: n in-phase oscillators without detune add up to n × the normaliser (−1 dB each)
        {
            let one = rms(&mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.4), 0), 4800, 19200);
            for n in [2i32, 7, 12] {
                let many = rms(
                    &mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::UNISON, unison_value(n)), (flm::DETUNE, 0.0)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.4), 0),
                    4800, 19200,
                );
                assert!((db(many / one) - (db(n as f64) - (n - 1) as f64)).abs() < 0.2, "n={n}");
            }
        }
        // Unison Pan: the low oscillator right and the high one left; centre is mono
        {
            let y = render(
                &patch(&[(flm::RETRIG_PHASES, 1.0), (flm::UNISON, unison_value(2)), (flm::DETUNE, 1.0), (flm::UNISON_PAN, 1.0)]),
                &[rnote(0, 69, 1.0, 0.5, -1)], fs, 1.0,
            );
            let (l, r) = (mono(&y, 0), mono(&y, 1));
            let lo = 440.0 * (2.0f64).powf(-1.0 / 12.0);
            let hi = 440.0 * (2.0f64).powf(1.0 / 12.0);
            assert!(tone(&l, 4800, 43200, hi, fs) < 0.02 * tone(&l, 4800, 43200, lo, fs));
            assert!(tone(&r, 4800, 43200, lo, fs) < 0.02 * tone(&r, 4800, 43200, hi, fs));
            let centre = render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::UNISON, unison_value(2)), (flm::DETUNE, 1.0)]), &[rnote(0, 69, 1.0, 0.5, -1)], fs, 0.3);
            assert_eq!(mono(&centre, 0), mono(&centre, 1));
        }
        // sub: an octave below, level = knob²
        {
            let x = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::SUB_LEVEL, 0.5)]), &[rnote(0, 69, 1.0, 0.5, -1)], fs, 0.6), 0);
            let base = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.6), 0);
            let ratio = tone(&x, 4800, 24000, 220.0, fs) / tone(&base, 4800, 24000, 220.0, fs);
            assert!((ratio - 0.25).abs() < 0.01, "ratio={ratio}");
            let none = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0)]), &[rnote(0, 69, 1.0, 0.5, -1)], fs, 0.6), 0);
            assert!(tone(&none, 4800, 24000, 220.0, fs) < 1e-3);
        }
        // pulse mode: Pulse Width 1 = a square (no even harmonics), the fundamental twice the saw's
        {
            let saw = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.6), 0);
            let sq = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::PULSE_MODE, 1.0)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.6), 0);
            assert!((tone(&sq, 4800, 24000, 220.0, fs) / tone(&saw, 4800, 24000, 220.0, fs) - 2.0).abs() < 0.03);
            assert!(tone(&sq, 4800, 24000, 440.0, fs) < 0.02 * tone(&sq, 4800, 24000, 220.0, fs));
            assert!((tone(&sq, 4800, 24000, 660.0, fs) / tone(&sq, 4800, 24000, 220.0, fs) - 1.0 / 3.0).abs() < 0.02);
            let off = mono(
                &render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::PULSE_MODE, 1.0), (flm::PULSE_WIDTH, 0.0)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.3),
                0,
            );
            assert!(rms(&off, 4800, 14000) < 0.01); // width 0: the two saws cancel (the dither's noise is left)
        }
    }

    #[test]
    fn engine_is_band_limited() {
        // a high note: nothing folds back below the fundamental except the table read's dither noise
        for fs in [44100.0f64, 48000.0] {
            let hz = 440.0 * (2.0f64).powf((100.0 - 69.0) / 12.0);
            let x = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0)]), &[rnote(0, 100, 1.0, 0.5, -1)], fs, 1.0), 0);
            let (a, b) = ((0.2 * fs) as usize, (0.9 * fs) as usize);
            let fundamental = tone(&x, a, b, hz, fs);
            assert!(fundamental > 0.2);
            for h in 9..=16 {
                let alias = ((h as f64 * hz + fs * 0.5) % fs - fs * 0.5).abs();
                if alias < 30.0 || (alias / hz - (alias / hz).round()).abs() < 0.02 {
                    continue;
                }
                assert!(db(tone(&x, a, b, alias, fs) / fundamental) < -60.0, "fs={fs} h={h}");
            }
        }
    }

    #[test]
    fn engine_filter_and_envelopes() {
        let fs = 48000.0f64;
        let open = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.6), 0);
        // cutoff 0.5 = 568 Hz: four equal one-pole stages at fc' = 6.25 fc / 2π
        {
            let x = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::CUTOFF, 0.5)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.6), 0);
            let gain = |f: f64| db(tone(&x, 9600, 28000, f, fs) / tone(&open, 9600, 28000, f, fs));
            let fc = (2.0f64).powf(9.15) * 6.25 / 6.283185307179586;
            assert!(gain(110.0) > -1.0 && gain(110.0) < 0.0);
            for f in [110.0f64, 550.0, 1100.0, 2200.0, 4400.0] {
                assert!((gain(f) - (-40.0 * (1.0 + (f / fc) * (f / fc)).log10())).abs() < 1.0, "f={f} gain={}", gain(f));
            }
            assert!(gain(4400.0) - gain(2200.0) < -21.0);
        }
        // resonance: a peak near the cutoff, and the feedback lowers the pass band
        {
            let x = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::CUTOFF, 0.5), (flm::RESONANCE, 0.7)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.6), 0);
            let plain = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::CUTOFF, 0.5)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.6), 0);
            assert!(db(tone(&x, 9600, 28000, 550.0, fs) / tone(&plain, 9600, 28000, 550.0, fs)) > 6.0);
            assert!(db(tone(&x, 9600, 28000, 110.0, fs) / tone(&plain, 9600, 28000, 110.0, fs)) < -6.0);
        }
        // the filter envelope opens the filter by ±8 octaves × amount; velocity moves the cutoff too
        {
            let closed = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::CUTOFF, 0.2)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.6), 0);
            let env = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::CUTOFF, 0.2), (flm::FILTER_EG_AMOUNT, 1.0)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.6), 0);
            let vel = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::CUTOFF, 0.2), (flm::FILTER_VEL, 0.5)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.6), 0);
            let h = |x: &[f32]| tone(x, 9600, 28000, 1100.0, fs);
            assert!(db(h(&env) / h(&closed)) > 40.0);
            assert!(db(h(&vel) / h(&closed)) > 30.0);
            assert!(db(h(&env) / h(&open)) > -1.0);
        }
        // level envelope: decay to the sustain level (output = value²), then the release
        {
            let p = patch(&[(flm::RETRIG_PHASES, 1.0), (flm::LEVEL_DECAY, 0.4), (flm::LEVEL_SUSTAIN, 0.5), (flm::LEVEL_RELEASE, 0.5)]);
            let x = mono(&render(&p, &[rnote(0, 57, 1.0, 0.5, (0.6 * fs) as i32)], fs, 1.4), 0);
            let plain = rms(&mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.6), 0), (0.4 * fs) as usize, (0.55 * fs) as usize);
            let sustain = rms(&x, (0.4 * fs) as usize, (0.55 * fs) as usize);
            assert!((db(sustain / plain) - db(0.25)).abs() < 0.3);
            assert!(rms(&x, 480, 1440) > 2.5 * sustain);
            let t = 0.5 * envelope_seconds(0.475) as f64;
            let at = (0.6 * fs) as usize + (0.5 * t * fs) as usize;
            assert!(rms(&x, at, at + 960) < 0.4 * sustain);
            assert!(rms(&x, at, at + 960) > 0.1 * sustain);
            let gone = ((0.6 + t) * fs) as usize + 480;
            assert_eq!(rms(&x, gone, gone + 4320), 0.0);
        }
        // velocity is linear; Level is squared; Pan is a balance (the louder side stays at 1)
        {
            let p = patch(&[(flm::RETRIG_PHASES, 1.0)]);
            let full = rms(&mono(&render(&p, &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.4), 0), 4800, 19000);
            assert!((rms(&mono(&render(&p, &[rnote(0, 57, 0.5, 0.5, -1)], fs, 0.4), 0), 4800, 19000) / full - 0.5).abs() < 0.01);
            assert!((rms(&mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::LEVEL, 0.5)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.4), 0), 4800, 19000) / full - 0.25).abs() < 0.01);
            let y = render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::PAN, 0.75)]), &[rnote(0, 57, 1.0, 0.5, -1)], fs, 0.4);
            assert!((rms(&mono(&y, 1), 4800, 19000) / full - 1.0).abs() < 0.01);
            assert!((rms(&mono(&y, 0), 4800, 19000) / full - 0.5).abs() < 0.01);
            let z = render(&p, &[rnote(0, 57, 1.0, 0.0, -1)], fs, 0.4);
            assert!(rms(&mono(&z, 1), 4800, 19000) < 1e-4 && (rms(&mono(&z, 0), 4800, 19000) / full - 1.0).abs() < 0.01);
        }
    }

    #[test]
    fn engine_supersync_lfo_and_effects() {
        let fs = 48000.0f64;
        // SuperSync: Sync 0 = a square at the note's pitch; Sync 1 = six pulses per period
        {
            let s0 = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::SUPER_SYNC, 1.0)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.6), 0);
            assert!(tone(&s0, 4800, 24000, 110.0, fs) > 0.3);
            assert!(tone(&s0, 4800, 24000, 220.0, fs) < 0.03 * tone(&s0, 4800, 24000, 110.0, fs));
            let s1 = mono(
                &render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::SUPER_SYNC, 1.0), (flm::SYNC, 1.0)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.6),
                0,
            );
            assert!(tone(&s1, 4800, 24000, 660.0, fs) > 5.0 * tone(&s1, 4800, 24000, 110.0, fs));
            assert!(cents_err(pitch_near(&s0, 4800, 24000, 110.0, fs), 110.0).abs() < 1.0);
        }
        // LFO → pitch, sine, free: the pitch swings by ± amount octaves
        {
            let p = patch(&[(flm::RETRIG_PHASES, 1.0), (flm::LFO_DEST, 2.0 / 7.0), (flm::LFO_AMOUNT, 0.75), (flm::LFO_RATE, 0.6), (flm::CUTOFF, 0.45)]);
            let x = mono(&render(&p, &[rnote(0, 69, 1.0, 0.5, -1)], fs, 3.0), 0);
            let (mut lo, mut hi, mut last) = (1e9f64, 0.0f64, -1i64);
            for i in 4800..x.len() {
                if x[i - 1] < 0.0 && x[i] >= 0.0 {
                    if last > 0 && i as i64 - last > 20 {
                        let f = fs / (i as f64 - last as f64);
                        lo = lo.min(f);
                        hi = hi.max(f);
                    }
                    if last < 0 || i as i64 - last > 20 {
                        last = i as i64;
                    }
                }
            }
            assert!(((hi / 440.0).log2() - 0.25).abs() < 0.03, "hi={hi}");
            assert!(((lo / 440.0).log2() + 0.25).abs() < 0.03, "lo={lo}");
        }
        // LFO tempo-synced square → level: the level gates on the beat (phase = song position / beat length)
        {
            let p = patch(&[
                (flm::RETRIG_PHASES, 1.0), (flm::LFO_DEST, 6.0 / 7.0), (flm::LFO_AMOUNT, 0.0),
                (flm::LFO_MODE, 1.0), (flm::LFO_BEAT, 4.5 / 9.0), (flm::LFO_SHAPE, 2.0 / 3.0),
            ]);
            let x = mono(&render_at(&p, &[rnote(0, 57, 1.0, 0.5, -1)], fs, 2.0, 120.0, 0.0), 0);
            let beat = (0.5 * fs) as usize;
            for b in 0..3 {
                assert!(rms(&x, b * beat + beat / 8, b * beat + beat * 3 / 8) < 0.02);
                assert!(rms(&x, b * beat + beat * 5 / 8, b * beat + beat * 7 / 8) > 0.3);
            }
        }
        // distortion: tanh(k·x) / tanh(k) keeps a full-scale peak at 1 and squares the wave; the trim is a plain −9 dB
        {
            let clean = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::CUTOFF, 0.45)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.5), 0);
            let dist = mono(
                &render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::CUTOFF, 0.45), (flm::DISTORTION, 1.0)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.5),
                0,
            );
            let peak = dist[4800..20000].iter().fold(0.0f32, |m, &v| m.max(v.abs()));
            assert!(peak > 0.98 && peak <= 1.0001, "peak={peak}");
            assert!(rms(&dist, 4800, 20000) > 0.9);
            let trimmed = mono(
                &render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::CUTOFF, 0.45), (flm::TRIM, 0.5)]), &[rnote(0, 45, 1.0, 0.5, -1)], fs, 0.5),
                0,
            );
            assert!((db(rms(&trimmed, 4800, 20000) / rms(&clean, 4800, 20000)) + 9.0).abs() < 0.05);
        }
        // delay: the echo comes one delay time later (¾ beat at 120 BPM = 0.375 s), scaled by feedback × mix
        {
            let note = [rnote(0, 57, 1.0, 0.5, (0.1 * fs) as i32)];
            let p = patch(&[(flm::RETRIG_PHASES, 1.0), (flm::DELAY_MIX, 1.0), (flm::DELAY_FEEDBACK, 0.5)]);
            let x = mono(&render(&p, &note, fs, 1.4), 0);
            let direct = rms(&x, 480, (0.09 * fs) as usize);
            let d = (0.375 * fs) as usize;
            assert!(rms(&x, (0.2 * fs) as usize, (0.36 * fs) as usize) < 1e-4);
            assert!((rms(&x, d + 480, d + (0.09 * fs) as usize) / direct - 0.495).abs() < 0.01);
            assert!((rms(&x, 2 * d + 480, 2 * d + (0.09 * fs) as usize) / direct - 0.495 * 0.495).abs() < 0.01);
            let none = mono(&render(&patch(&[(flm::RETRIG_PHASES, 1.0), (flm::DELAY_MIX, 1.0), (flm::DELAY_FEEDBACK, 0.0)]), &note, fs, 1.0), 0);
            assert!(rms(&none, d, d + (0.1 * fs) as usize) < 1e-20);
            let fast = mono(&render_at(&p, &note, fs, 1.0, 180.0, -1.0), 0);
            assert!((rms(&fast, (0.25 * fs) as usize + 480, (0.34 * fs) as usize) / direct - 0.495).abs() < 0.01);
        }
    }

    #[test]
    fn engine_voices_glide_and_arpeggiator() {
        let fs = 48000.0f64;
        // polyphony: Number Of Voices (default 4), the oldest voice is taken
        {
            let mut e = Engine::new();
            e.prepare(fs);
            let (mut l, mut r) = (vec![0.0f32; 480], vec![0.0f32; 480]);
            for k in 0..6 {
                e.note(60 + k, 1.0, 0.5, 0.0);
                e.render(&mut l, &mut r, 480, 120.0, -1.0);
            }
            assert_eq!(e.active_voices(), 4);
            e.set_param(flm::VOICES, 1.0);
            for k in 6..12 {
                e.note(60 + k, 1.0, 0.5, 0.0);
            }
            e.render(&mut l, &mut r, 480, 120.0, -1.0);
            assert_eq!(e.active_voices(), 8);
            e.all_notes_off();
            for _ in 0..20 {
                e.render(&mut l, &mut r, 480, 120.0, -1.0);
            }
            assert_eq!(e.active_voices(), 0);
            // mono: one voice whatever is held; releasing the top key goes back to the key below
            e.set_param(flm::MONO, 1.0);
            e.note(48, 1.0, 0.5, 0.0);
            e.note(60, 1.0, 0.5, 0.0);
            for _ in 0..4 {
                e.render(&mut l, &mut r, 480, 120.0, -1.0);
            }
            assert_eq!(e.active_voices(), 1);
            e.note(60, 0.0, 0.5, 0.0);
            for _ in 0..10 {
                e.render(&mut l, &mut r, 480, 120.0, -1.0);
            }
            assert_eq!(e.active_voices(), 1);
            e.note(48, 0.0, 0.5, 0.0);
            for _ in 0..20 {
                e.render(&mut l, &mut r, 480, 120.0, -1.0);
            }
            assert_eq!(e.active_voices(), 0);
        }
        // mono glide: Slide Time 0.6 → (0.3)² = 90 ms from the last note to the new one (static time)
        {
            let p = patch(&[(flm::RETRIG_PHASES, 1.0), (flm::MONO, 1.0), (flm::SLIDE_TIME, 0.6), (flm::CUTOFF, 0.5)]);
            let x = mono(&render(&p, &[rnote(0, 57, 1.0, 0.5, -1), rnote((0.3 * fs) as i32, 69, 1.0, 0.5, -1)], fs, 0.8), 0);
            assert!(cents_err(pitch_near(&x, (0.1 * fs) as usize, (0.29 * fs) as usize, 220.0, fs), 220.0).abs() < 2.0);
            assert!(cents_err(pitch_near(&x, (0.45 * fs) as usize, (0.75 * fs) as usize, 440.0, fs), 440.0).abs() < 2.0);
            let mid = 220.0 * (2.0f64).powf(0.5);
            let f = pitch_near(&x, (0.335 * fs) as usize, (0.355 * fs) as usize, mid, fs);
            assert!((12.0 * (f / mid).log2()).abs() < 1.0);
        }
        // arpeggiator: up over a held chord at 1/16, each step retriggers one note; down variant; release stops it
        {
            let p = patch(&[(flm::RETRIG_PHASES, 1.0), (flm::ARP_MODE, 0.3), (flm::ARP_RANGE, 0.0), (flm::CUTOFF, 0.6)]);
            let x = mono(&render(&p, &[rnote(0, 57, 1.0, 0.5, -1), rnote(0, 64, 1.0, 0.5, -1), rnote(0, 69, 1.0, 0.5, -1)], fs, 1.0), 0);
            let step = (0.125 * fs) as usize;
            let want = [220.0, 329.6276, 440.0, 220.0, 329.6276, 440.0];
            for s in 0..6 {
                let f = pitch_near(&x, s * step + step / 4, s * step + step * 7 / 8, want[s], fs);
                assert!(cents_err(f, want[s]).abs() < 3.0, "s={s} f={f} want={}", want[s]);
            }
            let q = patch(&[(flm::RETRIG_PHASES, 1.0), (flm::ARP_MODE, 0.5), (flm::ARP_RANGE, 0.4), (flm::CUTOFF, 0.6)]);
            let y = mono(&render(&q, &[rnote(0, 57, 1.0, 0.5, -1), rnote(0, 64, 1.0, 0.5, -1)], fs, 0.6), 0);
            let down = [659.2551, 440.0, 329.6276, 220.0];
            for s in 0..4 {
                let f = pitch_near(&y, s * step + step / 4, s * step + step * 7 / 8, down[s], fs);
                assert!(cents_err(f, down[s]).abs() < 3.0, "s={s} f={f}");
            }
            let z = mono(&render(&p, &[rnote(0, 57, 1.0, 0.5, (0.3 * fs) as i32)], fs, 0.8), 0);
            assert_eq!(rms(&z, (0.5 * fs) as usize, (0.8 * fs) as usize), 0.0);
        }
    }

    #[test]
    fn engine_slide_modwheel_bend_and_porta() {
        let fs = 48000.0f64;
        // host slide: a sounding voice glides to the slide note's key, keeping its own
        {
            let mut e = Engine::new();
            e.prepare(fs);
            e.set_param(flm::RETRIG_PHASES, 1.0);
            e.note(69, 1.0, 0.5, 0.0);
            let (mut l, mut r) = (vec![0.0f32; 48000], vec![0.0f32; 48000]);
            e.render(&mut l, &mut r, 48000, 120.0, -1.0);
            e.slide_to(81, 0.0, 48000.0);
            let mut tail = vec![0.0f32; 96000];
            let mut tail_r = vec![0.0f32; 96000];
            e.render(&mut tail, &mut tail_r, 96000, 120.0, -1.0);
            let f = pitch_near(&tail, 84000, 95000, 880.0, fs);
            assert!(cents_err(f, 880.0).abs() < 3.0, "slide pitch f={f}");
        }
        // pitch bend: the module's own bend range (default 2 semitones at throw 1)
        {
            let mut e = Engine::new();
            e.prepare(fs);
            e.set_param(flm::RETRIG_PHASES, 1.0);
            e.note(69, 1.0, 0.5, 0.0);
            e.set_pitch_bend(1.0);
            let (mut l, mut r) = (vec![0.0f32; 24000], vec![0.0f32; 24000]);
            e.render(&mut l, &mut r, 24000, 120.0, -1.0);
            let want = 440.0 * (2.0f64).powf(2.0 / 12.0);
            assert!(cents_err(pitch_near(&l, 12000, 23000, want, fs), want).abs() < 3.0);
        }
        // mod wheel routed to Level at −100 % amount silences the voice at full wheel
        {
            let mut e = Engine::new();
            e.prepare(fs);
            e.set_param(flm::MW_DEST, 5.5 / 8.0);
            e.set_param(flm::MW_AMOUNT, 0.0);
            e.set_mod_wheel(1.0);
            e.note(57, 1.0, 0.5, 0.0);
            let (mut l, mut r) = (vec![0.0f32; 24000], vec![0.0f32; 24000]);
            e.render(&mut l, &mut r, 24000, 120.0, -1.0);
            assert!(rms(&l, 6000, 24000) < 1e-4);
            e.set_mod_wheel(0.0);
            l.fill(0.0);
            e.render(&mut l, &mut r, 24000, 120.0, -1.0);
            assert!(rms(&l, 6000, 24000) > 0.2);
        }
        // channel porta: a pending glide starts the new voice an octave away and it glides back
        {
            host_slide::set_pending_glide(host_slide::GlideIn { from_cents: 1200.0, samples: 24000.0, taken: false });
            let mut e = Engine::new();
            e.prepare(fs);
            e.set_param(flm::RETRIG_PHASES, 1.0);
            e.note(69, 1.0, 0.5, 12.0);
            let taken = host_slide::pending_glide(|g| g.taken);
            host_slide::set_pending_glide(host_slide::GlideIn::default());
            assert!(taken);
            let (mut l, mut r) = (vec![0.0f32; 48000], vec![0.0f32; 48000]);
            e.render(&mut l, &mut r, 48000, 120.0, -1.0);
            assert!(cents_err(pitch_near(&l, 36000, 47000, 440.0, fs), 440.0).abs() < 3.0);
        }
        // determinism: same seed renders identically; a different seed differs (dither)
        {
            let p = patch(&[(flm::RETRIG_PHASES, 1.0)]);
            let a = render(&p, &[rnote(0, 60, 1.0, 0.5, -1)], fs, 0.2);
            let b = render(&p, &[rnote(0, 60, 1.0, 0.5, -1)], fs, 0.2);
            assert_eq!(a, b);
            let c = render_reference(&p, &[rnote(0, 60, 1.0, 0.5, -1)], fs, (0.2 * fs) as i32, 512, 120.0, -1.0, 999);
            assert!(a.iter().zip(&c).any(|(x, y)| x != y));
        }
    }

    #[test]
    fn instrument_plays_the_channel() {
        let fs = 44100.0f64;
        let mut inst = make_pocket_super_saw_instrument();
        assert!(inst.follows_channel_porta());
        let mut params = pocket_super_saw_defaults();
        params[flm::RETRIG_PHASES as usize - 1] = 1.0;
        inst.prepare(fs);
        inst.configure(&params, 120.0, 0.0, 2);
        let n = (0.5 * fs) as usize;
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        assert!(inst.idle());
        inst.render(&mut l, &mut r, n, 1.0, 1.0);
        assert!(l.iter().all(|&v| v == 0.0));
        inst.note_on(69, 1.0);
        assert!(!inst.idle());
        inst.render(&mut l, &mut r, n, 0.5, 0.25);
        let want = db(0.849 / (3.0f64).sqrt() * (10.0f64).powf(-0.05));
        assert!((db(rms(&l, n / 4, n)) - (want - 6.02)).abs() < 0.4);
        assert!((db(rms(&r, n / 4, n)) - (want - 12.04)).abs() < 0.4);
        assert!(cents_err(pitch_near(&l, n / 4, n, 440.0, fs), 440.0).abs() < 1.0);
        // the channel's pitch (semitones) and the MIDI wheel move the sounding voice
        inst.configure(&params, 120.0, 12.0, 2);
        l.fill(0.0);
        inst.render(&mut l, &mut r, n, 1.0, 1.0);
        assert!(cents_err(pitch_near(&l, n / 4, n, 880.0, fs), 880.0).abs() < 1.0);
        inst.pitch_bend(-12.0);
        l.fill(0.0);
        inst.render(&mut l, &mut r, n, 1.0, 1.0);
        assert!(cents_err(pitch_near(&l, n / 4, n, 440.0, fs), 440.0).abs() < 1.0);
        // automation: Level (LYNX parameter 31) to 0.5 → −12 dB, without restarting the voice
        let before = rms(&l, n / 2, n);
        inst.set_parameter(flm::LEVEL - 1, 0.5);
        l.fill(0.0);
        inst.render(&mut l, &mut r, n, 1.0, 1.0);
        assert!((db(rms(&l, n / 2, n) / before) + 12.04).abs() < 0.3);
        inst.note_off(69);
        for _ in 0..10 {
            inst.render(&mut l, &mut r, n, 1.0, 1.0);
        }
        assert!(inst.idle());
        l.fill(0.0);
        inst.render(&mut l, &mut r, n, 1.0, 1.0);
        assert!(l.iter().all(|&v| v == 0.0));
        // the mod wheel (CC 1) through the module's router: destination Level, amount −100 % → silence at full wheel
        params[flm::MW_DEST as usize - 1] = 5.5 / 8.0;
        params[flm::MW_AMOUNT as usize - 1] = 0.0;
        inst.configure(&params, 120.0, 0.0, 2);
        inst.pitch_bend(0.0);
        inst.control_change(1, 1.0);
        inst.note_on(57, 1.0);
        l.fill(0.0);
        inst.render(&mut l, &mut r, n, 1.0, 1.0);
        assert!(rms(&l, n / 4, n) < 1e-4);
        inst.control_change(1, 0.0);
        l.fill(0.0);
        inst.render(&mut l, &mut r, n, 1.0, 1.0);
        assert!(rms(&l, n / 4, n) > 0.2);
        // an imported .flm mod-wheel lane (midictl::ccBase + 1) reaches the same wheel
        inst.set_parameter(CC_BASE_PLUS_1, 1.0);
        l.fill(0.0);
        inst.render(&mut l, &mut r, n, 1.0, 1.0);
        assert!(rms(&l, n / 4, n) < 1e-4);
        inst.panic();
        assert!(inst.idle());
    }
}
