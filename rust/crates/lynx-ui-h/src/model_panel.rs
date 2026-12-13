//! The physical-model channel page (Sakura, Drumpad, BooBass, DrumSynth Live, Harmless...): its kind
//! flags, the DrumSynth patch key, the model-parameter knobs and the engine description. Port of the
//! logic of `ModelPanel` in `src/ui/ChannelSettings.cpp`; the knobs are drawn by the host.

use lynx_core::song::channel::{ChannelDef, InstrumentKind};

/// The patches of DrumSynth Live: 120 keys × 38 raw integers, then the editor's key and the version.
pub const DRUM_SYNTH_PATCHES: i32 = 120;
pub const DRUM_SYNTH_PATCH_PARAMS: i32 = 38;
pub const DRUM_SYNTH_PARAM_COUNT: i32 = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS + 2;
pub const DRUM_SYNTH_EDITOR_KEY_INDEX: i32 = DRUM_SYNTH_PATCHES * DRUM_SYNTH_PATCH_PARAMS;

/// Key → patch slot: keys 48…71 → slots 0…23, keys < 48 → key + 24, keys 72…119 → same; −1 = no patch.
pub fn drum_synth_key_to_slot(key: i32) -> i32 {
    let s = if (48..=71).contains(&key) { key - 48 } else if key < 48 { key + 24 } else { key };
    if (0..DRUM_SYNTH_PATCHES).contains(&s) { s } else { -1 }
}

/// Which engine's page this is (the C++ member flags).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelFlags {
    pub sakura: bool,
    pub boobass: bool,
    pub drumsynth: bool,
    pub harmless: bool,
    pub harmor: bool,
    pub gms: bool,
    pub morphine: bool,
    pub autogun: bool,
    pub transistor_bass: bool,
    /// Ogun's layout is Autogun's too.
    pub ogun: bool,
    pub minisynth: bool,
    pub dx10: bool,
    pub kepler: bool,
    pub kepler_exo: bool,
    pub poizone: bool,
    pub fruitkick: bool,
    pub bassdrum: bool,
    pub toxic: bool,
    pub threeosc: bool,
    pub simsynth: bool,
    pub wasp: bool,
    pub plucked: bool,
    pub beepmap: bool,
    pub sawer: bool,
    pub flkeys: bool,
    pub granulizer: bool,
    pub drumaxx: bool,
    pub slayer: bool,
    pub fruitydance: bool,
    pub pocket_super_saw: bool,
    pub sytrus: bool,
    pub lynx_drum: bool,
    pub drumpad: bool,
}

impl ModelFlags {
    pub fn from_kind(kind: InstrumentKind) -> Self {
        use InstrumentKind::*;
        let mut f = Self::default();
        f.sakura = kind == Sakura;
        f.boobass = kind == Boobass;
        f.drumsynth = kind == Drumsynth;
        f.harmless = kind == Harmless;
        f.harmor = kind == Harmor;
        f.gms = kind == Gms;
        f.morphine = kind == Morphine;
        f.autogun = kind == Autogun;
        f.transistor_bass = kind == Transistorbass;
        f.ogun = kind == Ogun || f.autogun;
        f.minisynth = kind == Minisynth;
        f.dx10 = kind == Dx10;
        f.kepler = kind == Kepler;
        f.kepler_exo = kind == KeplerExo;
        f.poizone = kind == Poizone;
        f.fruitkick = kind == Fruitkick;
        f.bassdrum = kind == Bassdrum;
        f.toxic = kind == Toxic;
        f.threeosc = kind == Threeosc;
        f.simsynth = kind == Simsynth;
        f.wasp = kind == Wasp;
        f.plucked = kind == Plucked;
        f.beepmap = kind == Beepmap;
        f.sawer = kind == Sawer;
        f.flkeys = kind == Flkeys;
        f.granulizer = kind == Granulizer;
        f.drumaxx = kind == Drumaxx;
        f.slayer = kind == Slayer;
        f.fruitydance = kind == Fruitydance;
        f.pocket_super_saw = kind == PocketSuperSaw;
        f.sytrus = kind == Sytrus;
        f.lynx_drum = matches!(kind, Kick | Snare | Clap | Hat);
        f.drumpad = kind == Drumpad;
        f
    }
}

/// The patch key the DrumSynth editor shows: the stored one, C5 when it has no patch.
pub fn drum_synth_editor_key(def: &ChannelDef) -> i32 {
    let mut key = 60;
    if (DRUM_SYNTH_EDITOR_KEY_INDEX as usize) < def.model_params.len() {
        key = def.model_params[DRUM_SYNTH_EDITOR_KEY_INDEX as usize] as i32;
    }
    if drum_synth_key_to_slot(key) < 0 {
        key = 60;
    }
    key
}

/// The model-parameter offset of the DrumSynth patch the editor shows.
pub fn drum_synth_offset(def: &ChannelDef) -> i32 {
    DRUM_SYNTH_PATCH_PARAMS * drum_synth_key_to_slot(drum_synth_editor_key(def)).max(0)
}

/// A knob of the model page, editing `ChannelDef::model_params`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelKnob {
    pub index: i32,
    pub name: &'static str,
    pub low: f64,
    pub high: f64,
    pub step: f64,
}

/// The model-parameter knobs of a kind. Empty for the kinds whose knobs live in the saved plugin state
/// (the host's plugin parameter helpers read those).
pub fn model_param_knobs(kind: InstrumentKind, editor_key: i32) -> Vec<ModelKnob> {
    let plain = |index: i32, name: &'static str| ModelKnob { index, name, low: 0.0, high: 1.0, step: 0.001 };
    let boo = |index: i32, name: &'static str| ModelKnob { index, name, low: 0.0, high: 65535.0, step: 1.0 };
    match kind {
        InstrumentKind::Sakura => [
            "Master", "Tune", "Attack", "Decay", "Sustain", "Release", "Str1 decay", "Str1 damp", "Str2 decay",
            "Str2 damp", "Saturation", "String mix", "Stereo sep", "Comb ratio", "Comb level", "Lo-cut", "Hi-cut",
            "Hi-cut res", "Noise level", "Noise rate",
        ]
        .iter()
        .enumerate()
        .map(|(i, n)| {
            // the C++ indices are not the visual order
            let index = [0, 1, 2, 3, 4, 5, 6, 9, 11, 14, 16, 17, 18, 19, 22, 24, 29, 30, 31, 32][i];
            plain(index, n)
        })
        .collect(),
        InstrumentKind::Drumpad => [
            "Mallet amp", "Mallet decay", "Mallet noise", "Decay", "Cutoff", "Tension", "Phase", "Material", "Size",
            "Shape", "Low freq", "Mid freq", "Mid level", "High freq", "High level", "Lo-fi", "Hold", "Pitch",
        ]
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let index = [2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 18, 19, 24, 25, 27, 28, 29][i];
            plain(index, n)
        })
        .collect(),
        InstrumentKind::Boobass => ["Bass", "Mid", "Treble"].iter().enumerate().map(|(i, n)| boo(i as i32, n)).collect(),
        InstrumentKind::Drumsynth => {
            let offset = DRUM_SYNTH_PATCH_PARAMS * drum_synth_key_to_slot(editor_key).max(0);
            [
                (0, "Level", 0.0, 128.0),
                (1, "Pan", -64.0, 64.0),
                (2, "Tone", -50.0, 50.0),
                (3, "Harmonics", -50.0, 50.0),
                (4, "Osc1 freq", 0.0, 1000.0),
                (7, "Osc1 decay", 0.0, 127.0),
                (8, "Osc1 level", 0.0, 127.0),
                (10, "Osc2 freq", 0.0, 1000.0),
                (13, "Osc2 decay", 0.0, 127.0),
                (14, "Osc2 level", 0.0, 127.0),
                (17, "Wave mix", 0.0, 127.0),
                (21, "Release", 0.0, 127.0),
                (23, "Click", 0.0, 100.0),
                (33, "Ring mod", 0.0, 127.0),
            ]
            .iter()
            .map(|&(index, name, low, high)| ModelKnob { index: index + offset, name, low, high, step: 1.0 })
            .collect()
        }
        InstrumentKind::Harmless => [
            (36, "Volume", 0.0, 2000.0),
            (26, "Attack", 0.0, 1000.0),
            (27, "Decay", 0.0, 1000.0),
            (28, "Release", 0.0, 1000.0),
            (54, "Cutoff", 0.0, 8192.0),
            (59, "Resonance", 0.0, 1000.0),
            (52, "Filter env", -1000.0, 1000.0),
            (31, "Pluck", 0.0, 1000.0),
            (23, "Mask mix", 0.0, 1000.0),
            (65, "Unison", 1.0, 9.0),
            (67, "Uni detune", 0.0, 256.0),
            (25, "Tremolo", 0.0, 1000.0),
            (71, "Phaser mix", 0.0, 1000.0),
            (79, "Harmonizer", 0.0, 1000.0),
        ]
        .iter()
        .map(|&(index, name, low, high)| ModelKnob { index, name, low, high, step: 1.0 })
        .collect(),
        _ => Vec::new(),
    }
}

/// The 3x Osc knobs' names, in the saved state's order.
pub const THREE_OSC_NAMES: [&str; 26] = [
    "Osc 1 pan", "Osc 1 shape", "Osc 1 coarse", "Osc 1 fine", "Osc 1 phase", "Osc 1 detune", "Osc 2 mix", "Osc 2 pan",
    "Osc 2 shape", "Osc 2 coarse", "Osc 2 fine", "Osc 2 phase", "Osc 2 detune", "Osc 3 mix", "Osc 3 pan", "Osc 3 shape",
    "Osc 3 coarse", "Osc 3 fine", "Osc 3 phase", "Osc 3 detune", "Phase rand", "Invert 1", "Invert 2", "Invert 3",
    "Osc 3 AM", "HQ",
];

/// The Granulizer knobs' names, in the saved state's order.
pub const GRANULIZER_NAMES: [&str; 12] = [
    "Grain attack", "Grain hold", "Grain spacing", "Wave spacing", "Effect depth", "Effect speed", "Randomness",
    "Stereo", "Loop", "Freeze", "Sample start", "Transient hold",
];

/// One knob editing a generator's saved `pluginState` (the C++ ModelPanel's state-backed lists:
/// `addFloat` / `addDouble` / `addSlayer` / `addSytrus` / `addOgun` / `addFruitKick` / `addDx10` /
/// `addThreeOsc` / `addGranulizer` / `addDrumaxx` / `addKepler` / `addPlucked` / `addBeepMap` /
/// `addSawer` / `addFlKeys` / `addHarmor`). `part` is Harmor's part (−1 global, 0/1 = A/B);
/// `double` marks SimSynth's f64 state; `invert` flips the shown value (Harmor's period knobs).
#[derive(Clone, Debug, PartialEq)]
pub struct StateKnob {
    pub index: i32,
    pub part: i32,
    pub name: String,
    pub low: f64,
    pub high: f64,
    pub step: f64,
    pub invert: bool,
    pub double: bool,
}

impl StateKnob {
    fn int(index: i32, name: &str, low: i32, high: i32) -> Self {
        Self { index, part: 0, name: name.to_owned(), low: low as f64, high: high as f64, step: 1.0, invert: false, double: false }
    }
    fn float(index: i32, name: &str) -> Self {
        Self { index, part: 0, name: name.to_owned(), low: 0.0, high: 1.0, step: 0.001, invert: false, double: false }
    }
}

/// Every state-backed knob list of the C++ ModelPanel, as data. Empty for the kinds whose knobs edit
/// `model_params` ([`model_param_knobs`]) or nothing (Wasp, Fruity Dance).
pub fn state_param_knobs(kind: InstrumentKind) -> Vec<StateKnob> {
    use crate::generator_state as gs;
    let f = |list: &[(i32, &str)]| list.iter().map(|&(i, n)| StateKnob::float(i, n)).collect::<Vec<_>>();
    let r = |list: &[(i32, &str, i32, i32)]| list.iter().map(|&(i, n, lo, hi)| StateKnob::int(i, n, lo, hi)).collect::<Vec<_>>();
    match kind {
        InstrumentKind::Gms => f(&[
            (0, "Master"), (1, "Pan"), (8, "Level"), (4, "Attack"), (5, "Decay"), (6, "Sustain"), (7, "Release"),
            (12, "Cutoff"), (13, "Resonance"), (16, "Env1 amount"), (50, "Modulation"), (48, "Osc2 mix"), (49, "Osc3 mix"),
            (45, "Noise"), (41, "Unison"), (42, "Uni detune"), (43, "Stereo"), (10, "Slide time"),
        ]),
        InstrumentKind::Morphine => f(&[
            (0, "Master"), (9, "Attack"), (10, "Decay"), (11, "Sustain"), (12, "Release"), (1, "Glide"), (4, "Vel curve"),
            (7, "Overdrive"), (14, "Chorus mix"), (21, "Delay mix"), (25, "Reverb mix"), (36, "Noise mix"),
        ]),
        InstrumentKind::Bassdrum => f(&[
            (0, "Output"), (6, "Base"), (7, "Peak"), (8, "Slide"), (2, "Duration"), (5, "Attack"), (4, "Drive"),
            (3, "Butt"), (15, "Click level"), (14, "Click freq"), (13, "Click cut"), (21, "Noise mix"), (22, "Noise filter"),
            (20, "Noise pitch"), (19, "Noise start"), (1, "Sampling"),
        ]),
        InstrumentKind::Minisynth => f(&[
            (5, "Osc kind"), (6, "Osc mod"), (7, "Noise"), (1, "Transpose"), (8, "Cutoff"), (9, "Resonance"),
            (16, "Filter env"), (21, "Attack"), (22, "Decay"), (23, "Sustain"), (24, "Release"), (20, "LFO amount"),
            (19, "LFO rate"), (2, "Slide time"),
        ]),
        InstrumentKind::Sawer => f(&[
            (0, "Level"), (27, "Cutoff"), (28, "Resonance"), (36, "EGF amount"), (2, "Attack"), (3, "Decay"),
            (4, "Sustain"), (5, "Release"), (19, "Sub level"), (18, "Sub harmonic"), (26, "Noise"), (14, "Unison"),
            (15, "Uni detune"), (45, "LFO amount"),
        ]),
        InstrumentKind::Kepler => f(&[
            (33, "Volume"), (19, "Cutoff"), (20, "Resonance"), (22, "Env amount"), (26, "Attack"), (27, "Decay"),
            (28, "Sustain"), (29, "Release"), (11, "PW"), (16, "Sub level"), (17, "Noise"), (5, "LFO rate"),
            (10, "Vibrato"), (18, "High-pass"), (30, "Chorus"),
        ]),
        InstrumentKind::KeplerExo => f(&[
            (0x48, "Volume"), (0x25, "Cutoff"), (0x26, "Resonance"), (0x2c, "Env amount"), (0x3d, "Attack"),
            (0x3e, "Decay"), (0x3f, "Sustain"), (0x40, "Release"), (0x21, "DCO2 level"), (0x0e, "DCO2 detune"),
            (0x30, "LFO1 rate"), (0x36, "LFO2 rate"), (0x50, "Portamento"), (0x24, "High-pass"), (0x87, "Saturation"),
            (0x70, "Delay amount"), (0x73, "Delay feedback"), (0x80, "Reverb decay"), (0x85, "Reverb wet"),
            (0x93, "Hyper chorus mix"),
        ]),
        InstrumentKind::Drumaxx => {
            let mut v = vec![StateKnob::float(0x2c1, "Master")];
            for pad in 0..16 {
                v.push(StateKnob::float(pad * 44, &format!("Pad {}", pad + 1)));
            }
            v
        }
        InstrumentKind::Simsynth => [
            (3, "Osc 1 level"), (10, "Osc 2 level"), (17, "Osc 3 level"), (26, "Cutoff"), (27, "Resonance"),
            (28, "Filter env"), (30, "Key track"), (35, "Attack"), (36, "Decay"), (37, "Sustain"), (38, "Release"),
            (22, "LFO rate"), (29, "LFO cutoff"), (39, "Volume"),
        ]
        .iter()
        .map(|&(i, n)| StateKnob { double: true, ..StateKnob::float(i, n) })
        .collect(),
        InstrumentKind::Slayer => r(&[
            (0, "Strings", 0, 6), (1, "Coils", 0, 2), (2, "Pickup", 0, 65535), (3, "Tone", 0, 65535),
            (4, "Slap", 0, 65535), (5, "Fret", 0, 65535), (6, "Harmonic", 0, 65535), (7, "Damp", 0, 65535),
            (8, "Vel volume", 0, 65535), (9, "Vel damp", 0, 65535), (12, "Amp type", 0, 3), (13, "Drive", 0, 65535),
            (14, "Presence", 0, 65535), (15, "Feedback", 0, 65535), (16, "EQ low", 0, 65535), (17, "EQ mid", 0, 65535),
            (18, "EQ high", 0, 65535), (19, "Cabinet", 0, 3), (20, "Effect", 0, 15), (21, "FX par 1", 0, 65535),
            (22, "FX par 2", 0, 65535), (24, "Mode", 0, 5), (25, "Timing", 0, 65535), (26, "Latch", 0, 1),
            (27, "Glissando", 0, 1),
        ]),
        InstrumentKind::Fruitkick => r(&[
            (0, "Max freq", -2400, 3600), (1, "Min freq", -1200, 1200), (2, "Freq decay", 0, 256),
            (3, "Amp decay", 0, 256), (4, "Click", 0, 64), (5, "Distortion", 0, 128),
        ]),
        InstrumentKind::Dx10 => r(&[
            (0, "Attack", 0, 65536), (1, "Decay", 0, 65536), (2, "Release", 0, 65536), (21, "Coarse", -3, 3),
            (11, "Waveform", 0, 65536), (10, "Vibrato", 0, 65536), (13, "LFO rate", 0, 65536),
            (3, "Mod 1 coarse", 0, 65536), (4, "Mod 1 fine", 0, 65536), (5, "Mod 1 init", 0, 65536),
            (6, "Mod 1 time", 0, 65536), (7, "Mod 1 sustain", 0, 65536), (8, "Mod 1 release", 0, 65536),
            (9, "Mod 1 velocity", 0, 65536), (14, "Mod 2 coarse", 0, 65536), (15, "Mod 2 fine", 0, 65536),
            (16, "Mod 2 init", 0, 65536), (17, "Mod 2 time", 0, 65536), (18, "Mod 2 sustain", 0, 65536),
            (19, "Mod 2 release", 0, 65536), (20, "Mod 2 velocity", 0, 65536), (12, "Mod thru", 0, 65536),
        ]),
        InstrumentKind::Plucked => r(&gs::PLUCKED_KNOBS),
        InstrumentKind::Beepmap => r(&[
            (0, "Frequency", 0, 9600), (1, "Length", 0, 4096), (2, "Scale", 0, 2), (3, "Use blue", 0, 1),
            (4, "Grainy", 0, 1), (5, "Loop", 0, 1), (6, "Widen", 0, 1),
        ]),
        InstrumentKind::Flkeys => gs::FLKEYS_KNOBS
            .iter()
            .enumerate()
            .map(|(i, &(lo, hi, n))| StateKnob::int(i as i32, n, lo, hi))
            .collect(),
        InstrumentKind::Threeosc => (0..26)
            .map(|i| {
                let (lo, hi) = three_osc_range(i);
                StateKnob::int(i, THREE_OSC_NAMES[i as usize], lo, hi)
            })
            .collect(),
        InstrumentKind::Granulizer => (0..12)
            .map(|i| {
                let (lo, hi) = GRANULIZER_RANGES[i as usize];
                StateKnob::int(i, GRANULIZER_NAMES[i as usize], lo, hi)
            })
            .collect(),
        InstrumentKind::Ogun | InstrumentKind::Autogun => {
            let mut v = r(&[
                (0, "Master vol", 0, 256), (5, "Pre-decay", 0, 1000), (6, "Decay", 0, 10000), (7, "Release", 0, 10000),
                (8, "Fullness", -1000, 1000), (9, "Morph", 0, 1000), (10, "Seed 1", 0, 1000), (11, "Seed 2", 0, 1000),
                (52, "Richness", 6, 16), (12, "Unison", 1, 9), (15, "Uni pitch", 0, 256), (17, "Cutoff", 0, 256),
                (18, "Resonance", 0, 256), (3, "Mod X", 0, 512), (4, "Mod Y", 0, 512), (54, "Quality", 0, 4),
            ]);
            if kind == InstrumentKind::Autogun {
                v.push(StateKnob::int(63, "Magic dust", 0, 1000));
            }
            v
        }
        InstrumentKind::Sytrus => (0..gs::param_count(kind))
            .map(|i| {
                let s = gs::sytrus_setting(i).expect("in range");
                StateKnob::int(i, &gs::sytrus_setting_name(i), s.low, s.high)
            })
            .collect(),
        InstrumentKind::Harmor => {
            let mut v = Vec::new();
            for &(i, n, lo, hi, inv) in &gs::HARMOR_GLOBAL_CONTROLS {
                v.push(StateKnob { part: -1, invert: inv, ..StateKnob::int(i, n, lo, hi) });
            }
            for part in 0..2 {
                for &(i, n, lo, hi, inv) in &gs::HARMOR_PART_CONTROLS {
                    let name = format!("{}: {}", if part == 0 { "A" } else { "B" }, n);
                    v.push(StateKnob { part, invert: inv, ..StateKnob::int(i, &name, lo, hi) });
                }
            }
            v
        }
        _ => Vec::new(),
    }
}

/// 3x Osc knob ranges (`threeOscParamRange`).
pub fn three_osc_range(index: i32) -> (i32, i32) {
    if index == 20 {
        return (0, 64);
    }
    if index > 20 {
        return (0, 1);
    }
    match (index + 1) % 7 {
        0 => (0, 128),
        1 => (-64, 64),
        2 => (0, 6),
        3 => (-24, 24),
        4 => (-100, 100),
        5 => (-64, 64),
        _ => (-50, 50),
    }
}

/// The Granulizer knobs' ranges (`granulizerParamRange`).
pub const GRANULIZER_RANGES: [(i32, i32); 12] = [
    (50, 500), (0, 500), (125, 1000), (-1000, 1000), (0, 384), (4, 200),
    (0, 256), (0, 64), (0, 1), (0, 1), (0, 4096), (0, 500),
];

/// The value a state knob shows (None when the state does not hold it): floats clamp to 0…1 with a
/// non-finite stored value shown as 0, integers clamp to their range, Harmor's inverted knob flips.
pub fn state_knob_value(kind: InstrumentKind, state: &[u8], knob: &StateKnob) -> Option<f64> {
    use crate::generator_state as gs;
    if knob.double {
        let v = gs::simsynth_param(state, knob.index)?;
        return Some(if v.is_finite() { v.clamp(knob.low, knob.high) } else { 0.0 });
    }
    match kind {
        InstrumentKind::Sytrus => {
            let v = gs::sytrus_setting_value(state, knob.index)? as f64;
            Some(v.clamp(knob.low, knob.high))
        }
        InstrumentKind::Ogun | InstrumentKind::Autogun => {
            let v = gs::ogun_param(state, knob.index)? as f64;
            Some(v.clamp(knob.low, knob.high))
        }
        InstrumentKind::Harmor => {
            let raw = gs::param(kind, state, harmor_fl_index(knob))? as f64;
            Some(if knob.invert { knob.low + knob.high - raw } else { raw.clamp(knob.low, knob.high) })
        }
        _ if knob.step < 1.0 => {
            let v = gs::param_f32(kind, state, knob.index)?;
            Some(if v.is_finite() { (v as f64).clamp(0.0, 1.0) } else { 0.0 })
        }
        _ => {
            let v = gs::param(kind, state, knob.index)? as f64;
            Some(v.clamp(knob.low, knob.high))
        }
    }
}

/// FL's Harmor parameter number of a knob (part A 0…, B 386…, global 772…).
fn harmor_fl_index(knob: &StateKnob) -> i32 {
    match knob.part {
        -1 => 772 + knob.index,
        1 => 386 + knob.index,
        _ => knob.index,
    }
}

/// Writes a state knob (clamped; Harmor's inverted knob flips back). False when the state is unusable.
pub fn set_state_knob_value(kind: InstrumentKind, state: &mut Vec<u8>, knob: &StateKnob, shown: f64) -> bool {
    use crate::generator_state as gs;
    if knob.double {
        let v = if shown.is_finite() { shown.clamp(knob.low, knob.high) } else { knob.low };
        return gs::simsynth_set_param(state, knob.index, v);
    }
    match kind {
        InstrumentKind::Sytrus => {
            let v = shown.round() as i32;
            gs::sytrus_set_setting(state, knob.index, v)
        }
        InstrumentKind::Ogun | InstrumentKind::Autogun => gs::ogun_set_param(state, knob.index, shown.round() as i32),
        InstrumentKind::Harmor => {
            let raw = if knob.invert { knob.low + knob.high - shown } else { shown };
            let v = raw.round() as i32;
            gs::set_param(kind, state, harmor_fl_index(knob), v, knob.low as i32, knob.high as i32)
        }
        _ if knob.step < 1.0 => {
            let v = if shown.is_finite() { shown.clamp(0.0, 1.0) as f32 } else { 0.0 };
            gs::set_param_f32(kind, state, knob.index, v)
        }
        _ => {
            let v = shown.round() as i32;
            gs::set_param(kind, state, knob.index, v, knob.low as i32, knob.high as i32)
        }
    }
}

/// Reads a model parameter (None when the index is past the channel's list).
pub fn model_param(def: &ChannelDef, index: i32) -> Option<f32> {
    if index < 0 { None } else { def.model_params.get(index as usize).copied() }
}

/// Writes a model parameter, as a knob turn does.
pub fn set_model_param(def: &mut ChannelDef, index: i32, v: f32) {
    if index >= 0 && (index as usize) < def.model_params.len() {
        def.model_params[index as usize] = v;
    }
}

/// Where the engine's data comes from (the C++ `natives::DataSource`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DataSource {
    #[default]
    NotNeeded,
    Fl,
    Own,
    OwnForFl,
    Missing,
}

/// The engine's description: what it is and where its data comes from.
pub fn description(def: &ChannelDef, data_source: DataSource, editor_key: i32, waves_found: bool) -> String {
    let f = ModelFlags::from_kind(def.instrument);
    if matches!(data_source, DataSource::Own | DataSource::OwnForFl) {
        return format!("{} - FL's engine on LYNX SHARE's own data set", engine_name(def.instrument));
    }
    if f.drumsynth {
        return format!(
            "DrumSynth Live - FL's engine, patch on key {editor_key} ({})",
            if waves_found { "next hit; recorded waves from your FL installation" } else { "next hit; recorded waves not found: silent" }
        );
    }
    let text = if f.harmless {
        "Harmless - FL's additive engine with its effects rack"
    } else if f.harmor {
        "Harmor - FL's additive engine with its effects rack"
    } else if f.gms {
        "GMS - FL's engine (waves read from your FL installation)"
    } else if f.morphine {
        "Morphine - FL's additive engine (new settings restart the voices)"
    } else if f.transistor_bass {
        "Transistor Bass - FL's engine with its sequencer and effects"
    } else if f.autogun {
        "Autogun - FL's engine with its effects and Magic Dust"
    } else if f.ogun {
        "Ogun - FL's engine with its effects"
    } else if f.poizone {
        "PoiZone - FL's engine with its gate, chorus, delay and arpeggiator"
    } else if f.minisynth {
        "MiniSynth - FL's engine with its effects"
    } else if f.dx10 {
        "Fruity DX10 - FL's FM engine"
    } else if f.kepler {
        "Kepler - FL's engine"
    } else if f.kepler_exo {
        "Kepler Exo - FL's engine with its effects"
    } else if f.fruitkick {
        "Fruit Kick - FL's engine (channel envelopes stepped per tick)"
    } else if f.bassdrum {
        "BassDrum - FL's engine"
    } else if f.toxic {
        "Toxic Biohazard - FL's engine with its effects"
    } else if f.threeosc {
        "3x Osc - FL's engine (custom wave from the channel's sample)"
    } else if f.simsynth {
        "SimSynth - FL's engine (new settings restart the voices)"
    } else if f.wasp {
        "Wasp - FL Studio 2026 has no 64-bit Wasp: the channel keeps its settings and stays silent, as in FL"
    } else if f.flkeys {
        "FL Keys - FL's engine"
    } else if f.plucked {
        "Plucked! - FL's plucked-string engine"
    } else if f.beepmap {
        "BeepMap - FL's engine (plays the bitmap saved with the channel)"
    } else if f.sawer {
        "Sawer - FL's engine with its effects"
    } else if f.granulizer {
        "Fruity Granulizer - FL's engine on the channel's sample"
    } else if f.drumaxx {
        "Drumaxx - FL's physical drum engine (pads on their keys; patterns not played)"
    } else if f.slayer {
        "FL Slayer - FL's engine with its effects, amp and cabinet"
    } else if f.sytrus {
        "Sytrus - FL's engine, main settings"
    } else if f.pocket_super_saw {
        "Pocket SuperSaw - LYNX's engine for FL Studio Mobile's SuperSaw"
    } else if f.lynx_drum {
        "LYNX's drum synth (new settings apply to the sounding hit too)"
    } else if f.fruitydance {
        "Fruity Dance - a visual plugin: it makes no sound, the channel keeps its settings"
    } else if f.boobass {
        "BooBass - FL's engine, its sound read from your FL installation (knobs: 3-band EQ)"
    } else if f.sakura {
        "Sakura - physical strings (FL's engine; new parameters apply to the next note)"
    } else {
        "Drumpad - physical drum (FL's engine; new parameters apply to the next hit)"
    };
    text.to_owned()
}

fn engine_name(kind: InstrumentKind) -> &'static str {
    match kind {
        InstrumentKind::Sakura => "Sakura",
        InstrumentKind::Drumpad => "Drumpad",
        InstrumentKind::Boobass => "BooBass",
        InstrumentKind::Drumsynth => "DrumSynth Live",
        InstrumentKind::Harmless => "Harmless",
        InstrumentKind::Harmor => "Harmor",
        InstrumentKind::Gms => "GMS",
        InstrumentKind::Morphine => "Morphine",
        InstrumentKind::Ogun => "Ogun",
        InstrumentKind::Autogun => "Autogun",
        InstrumentKind::Minisynth => "MiniSynth",
        InstrumentKind::Dx10 => "Fruity DX10",
        InstrumentKind::Kepler => "Kepler",
        InstrumentKind::KeplerExo => "Kepler Exo",
        InstrumentKind::Poizone => "PoiZone",
        InstrumentKind::Fruitkick => "Fruit Kick",
        InstrumentKind::Bassdrum => "BassDrum",
        InstrumentKind::Toxic => "Toxic Biohazard",
        InstrumentKind::Threeosc => "3x Osc",
        InstrumentKind::Simsynth => "SimSynth",
        InstrumentKind::Wasp => "Wasp",
        InstrumentKind::Plucked => "Plucked!",
        InstrumentKind::Beepmap => "BeepMap",
        InstrumentKind::Sawer => "Sawer",
        InstrumentKind::Flkeys => "FL Keys",
        InstrumentKind::Granulizer => "Fruity Granulizer",
        InstrumentKind::Drumaxx => "Drumaxx",
        InstrumentKind::Slayer => "FL Slayer",
        InstrumentKind::Sytrus => "Sytrus",
        InstrumentKind::PocketSuperSaw => "Pocket SuperSaw",
        _ => "LYNX",
    }
}

/// FL's arrangement of a generator's page, from `lynx-pluginmodel`'s `pluginlayout`.
pub fn plugin_layout(kind: InstrumentKind) -> Option<lynx_pluginmodel::pluginlayout::Layout> {
    crate::plugin_page::instrument_layout(kind)
}

/// The parameters a designed page draws as knobs (`Item::Knob` / `VSlider` / `HSlider`).
pub fn layout_knob_names(kind: InstrumentKind) -> Vec<&'static str> {
    plugin_layout(kind).map(|l| crate::plugin_page::layout_knobs(&l).into_iter().map(|(name, _)| name).collect()).unwrap_or_default()
}

/// Whether a generator has a designed page (FL's arrangement) instead of the plain knob grid.
pub fn has_designed_page(kind: InstrumentKind) -> bool {
    plugin_layout(kind).is_some()
}

/// The description shown on a designed page: up to the first bracket (the notes there are the tooltip).
pub fn shown_description(full: &str) -> &str {
    match full.find(['(', '\u{ff08}']) {
        Some(at) if at > 0 => full[..at].trim_end(),
        _ => full,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drum_synth_keys_map_to_slots() {
        assert_eq!(drum_synth_key_to_slot(60), 12);
        assert_eq!(drum_synth_key_to_slot(48), 0);
        assert_eq!(drum_synth_key_to_slot(71), 23);
        assert_eq!(drum_synth_key_to_slot(72), 72);
        assert_eq!(drum_synth_key_to_slot(0), 24);
        assert_eq!(drum_synth_key_to_slot(120), -1);
        assert_eq!(drum_synth_key_to_slot(150), -1);
    }

    #[test]
    fn editor_key_falls_back_to_c5() {
        let mut d = ChannelDef { instrument: InstrumentKind::Drumsynth, ..Default::default() };
        assert_eq!(drum_synth_editor_key(&d), 60);
        d.model_params.resize(DRUM_SYNTH_PARAM_COUNT as usize, 0.0);
        d.model_params[DRUM_SYNTH_EDITOR_KEY_INDEX as usize] = 72.0;
        assert_eq!(drum_synth_editor_key(&d), 72);
        assert_eq!(drum_synth_offset(&d), DRUM_SYNTH_PATCH_PARAMS * 72);
        d.model_params[DRUM_SYNTH_EDITOR_KEY_INDEX as usize] = 200.0; // no patch
        assert_eq!(drum_synth_editor_key(&d), 60);
    }

    #[test]
    fn flags_alias_autogun_to_ogun() {
        let f = ModelFlags::from_kind(InstrumentKind::Autogun);
        assert!(f.autogun && f.ogun);
        let f = ModelFlags::from_kind(InstrumentKind::Ogun);
        assert!(f.ogun && !f.autogun);
        assert!(ModelFlags::from_kind(InstrumentKind::Hat).lynx_drum);
        assert!(ModelFlags::from_kind(InstrumentKind::Drumpad).drumpad);
    }

    #[test]
    fn sakura_knob_indices_keep_fl_s_order() {
        let k = model_param_knobs(InstrumentKind::Sakura, 60);
        assert_eq!(k.len(), 20);
        assert_eq!((k[0].index, k[0].name), (0, "Master"));
        assert_eq!((k[7].index, k[7].name), (9, "Str1 damp"));
        assert_eq!(k[19].index, 32);
        let b = model_param_knobs(InstrumentKind::Boobass, 60);
        assert_eq!(b.iter().map(|k| k.high).collect::<Vec<_>>(), [65535.0; 3]);
        assert!(model_param_knobs(InstrumentKind::Harmor, 60).is_empty());
    }

    #[test]
    fn drumsynth_knobs_follow_the_patch_key() {
        let mut d = ChannelDef { instrument: InstrumentKind::Drumsynth, ..Default::default() };
        d.model_params.resize(DRUM_SYNTH_PARAM_COUNT as usize, 0.0);
        d.model_params[DRUM_SYNTH_EDITOR_KEY_INDEX as usize] = 60.0;
        let k = model_param_knobs(InstrumentKind::Drumsynth, drum_synth_editor_key(&d));
        assert_eq!(k[0].index, 12 * DRUM_SYNTH_PATCH_PARAMS);
        assert_eq!(k[0].high, 128.0);
        assert_eq!(k[13].index, 12 * DRUM_SYNTH_PATCH_PARAMS + 33);
    }

    #[test]
    fn model_params_read_and_write() {
        let mut d = ChannelDef::default();
        d.model_params = vec![0.1, 0.2];
        assert_eq!(model_param(&d, 1), Some(0.2));
        assert_eq!(model_param(&d, 2), None);
        assert_eq!(model_param(&d, -1), None);
        set_model_param(&mut d, 1, 0.9);
        assert_eq!(d.model_params[1], 0.9);
        set_model_param(&mut d, 5, 1.0); // past the list: ignored
        assert_eq!(d.model_params.len(), 2);
    }

    #[test]
    fn descriptions_name_the_engine_and_data() {
        let d = ChannelDef { instrument: InstrumentKind::Sakura, ..Default::default() };
        assert!(description(&d, DataSource::Fl, 60, false).starts_with("Sakura"));
        assert!(description(&d, DataSource::Own, 60, false).contains("own data set"));
        let ds = ChannelDef { instrument: InstrumentKind::Drumsynth, ..Default::default() };
        assert!(description(&ds, DataSource::Fl, 61, false).contains("key 61"));
        assert!(description(&ds, DataSource::Fl, 61, true).contains("recorded waves"));
        let wasp = ChannelDef { instrument: InstrumentKind::Wasp, ..Default::default() };
        assert!(description(&wasp, DataSource::Fl, 60, false).contains("no 64-bit Wasp"));
        assert_eq!(shown_description("Sakura - strings (FL's engine)"), "Sakura - strings");
        assert_eq!(shown_description("No bracket"), "No bracket");
    }

    #[test]
    fn the_designed_page_comes_from_pluginlayout() {
        assert!(has_designed_page(InstrumentKind::Harmor));
        assert!(!has_designed_page(InstrumentKind::Plugin));
        let names = layout_knob_names(InstrumentKind::Harmor);
        assert!(!names.is_empty());
        assert!(names.iter().all(|n| !n.is_empty()));
    }

    #[test]
    fn state_knob_lists_cover_the_panel_dispatch() {
        assert_eq!(state_param_knobs(InstrumentKind::Gms).len(), 18);
        assert_eq!(state_param_knobs(InstrumentKind::Morphine).len(), 12);
        assert_eq!(state_param_knobs(InstrumentKind::Dx10).len(), 22);
        assert_eq!(state_param_knobs(InstrumentKind::Threeosc).len(), 26);
        assert_eq!(state_param_knobs(InstrumentKind::Granulizer).len(), 12);
        assert_eq!(state_param_knobs(InstrumentKind::Drumaxx).len(), 17);
        assert_eq!(state_param_knobs(InstrumentKind::Simsynth).len(), 14);
        assert!(state_param_knobs(InstrumentKind::Simsynth).iter().all(|k| k.double));
        assert_eq!(state_param_knobs(InstrumentKind::Sytrus).len(), 160);
        assert_eq!(state_param_knobs(InstrumentKind::Ogun).len(), 16);
        assert_eq!(state_param_knobs(InstrumentKind::Autogun).len(), 17);
        assert_eq!(state_param_knobs(InstrumentKind::Autogun).last().unwrap().name, "Magic dust");
        let h = state_param_knobs(InstrumentKind::Harmor);
        assert_eq!(h.len(), 16 + 2 * crate::generator_state::HARMOR_PART_CONTROLS.len());
        assert_eq!(h[0].name, "Mod X");
        assert!(h.iter().any(|k| k.name == "A: Filter 1 frequency" && k.part == 0));
        assert!(h.iter().any(|k| k.name == "B: Filter 1 frequency" && k.part == 1));
        assert!(h.iter().any(|k| k.name == "A: Vibrato speed" && k.invert));
        assert!(state_param_knobs(InstrumentKind::Wasp).is_empty());
        assert!(state_param_knobs(InstrumentKind::Fruitydance).is_empty());
    }

    #[test]
    fn state_knobs_round_trip_through_the_state() {
        // DX10 integers
        let mut s = vec![0u8; 4 + 4 * 22];
        s[..4].copy_from_slice(&2i32.to_le_bytes());
        let k = state_param_knobs(InstrumentKind::Dx10).into_iter().find(|k| k.name == "Coarse").unwrap();
        assert!(set_state_knob_value(InstrumentKind::Dx10, &mut s, &k, 9.0)); // clamped to 3
        assert_eq!(state_knob_value(InstrumentKind::Dx10, &s, &k), Some(3.0));
        // GMS floats (non-finite stored shows 0)
        let n = 4 + 7 * 512 + 4 * 212;
        let mut g = vec![0u8; 8 + n];
        g[..4].copy_from_slice(b"SSLF");
        g[4..8].copy_from_slice(&(n as i32).to_le_bytes());
        g[8..12].copy_from_slice(&0x5379_6e33u32.to_le_bytes());
        let base = 8 + 4 + 7 * 512;
        g[base + 4 * 12..base + 4 * 12 + 4].copy_from_slice(&f32::NAN.to_le_bytes());
        let cut = state_param_knobs(InstrumentKind::Gms).into_iter().find(|k| k.name == "Cutoff").unwrap();
        assert_eq!(state_knob_value(InstrumentKind::Gms, &g, &cut), Some(0.0));
        assert!(set_state_knob_value(InstrumentKind::Gms, &mut g, &cut, 0.5));
        assert_eq!(state_knob_value(InstrumentKind::Gms, &g, &cut), Some(0.5));
        // unusable state: no knob resolves
        assert_eq!(state_knob_value(InstrumentKind::Gms, b"x", &cut), None);
        assert!(!set_state_knob_value(InstrumentKind::Gms, &mut vec![0u8; 3], &cut, 0.5));
    }

    #[test]
    fn knob_name_lists() {
        assert_eq!(THREE_OSC_NAMES.len(), 26);
        assert_eq!(THREE_OSC_NAMES[25], "HQ");
        assert_eq!(GRANULIZER_NAMES.len(), 12);
        assert_eq!(GRANULIZER_NAMES[0], "Grain attack");
    }
}
