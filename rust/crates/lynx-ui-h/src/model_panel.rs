//! The physical-model channel page (Sakura, Drumpad, BooBass, DrumSynth Live, Harmless...): its kind
//! flags, the DrumSynth patch key, the model-parameter knobs and the engine description. Port of the
//! logic of `ModelPanel` in `src/ui/ChannelSettings.cpp`; the knobs are drawn by the host.

use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_platform::window_places::Rect;
use lynx_pluginmodel::pluginlayout::Layout;

use crate::geom::RectF;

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

/// The designed page's window size: FL's layout at 1.25 (at most about 1200 × 760), plus its margins and
/// the top strip.
pub fn designed_page_size(layout: &Layout, top: i32) -> (i32, i32) {
    let f = crate::plugin_page::LAYOUT_SCALE
        .min(1200.0 / layout.width.max(1) as f32)
        .min(720.0 / layout.height.max(1) as f32);
    (
        (f * layout.width as f32).ceil() as i32 + 16,
        (f * layout.height as f32).ceil() as i32 + top + 8,
    )
}

/// The engine description's area: clear of the sample button, a lower strip on a designed page.
pub fn description_area(width: i32, has_layout: bool, sample_button_visible: bool) -> Rect {
    let right = if sample_button_visible { width - 136 } else { width - 10 };
    Rect::new(10, if has_layout { 6 } else { 2 }, (right - 10).max(40), if has_layout { 20 } else { 30 })
}

/// A DrumSynth Live key's cell: the 120 patch keys in 4 rows of 30.
pub fn dsl_key_cell(area: RectF, key: i32) -> RectF {
    let w = area.w / 30.0;
    let h = area.h / 4.0;
    RectF::new(area.x + w * (key % 30) as f32, area.y + h * (key / 30) as f32, w, h)
}

/// FL's black-key pattern of an octave (C, C#, D, ...).
pub fn is_black_key(key: i32) -> bool {
    const BLACK: [bool; 12] = [false, true, false, true, false, false, true, false, true, false, true, false];
    BLACK[(((key % 12) + 12) % 12) as usize]
}

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// FL's note name as the C++ builds it: C5 for key 60, its octave `key / 12`.
pub fn fl_note_name(key: i32) -> String {
    format!("{}{}", NOTE_NAMES[(((key % 12) + 12) % 12) as usize], key / 12)
}

/// The text of a stepper: the engine's unit text when the parameter has units, else FL's own reading
/// (oversampling orders as 1x…8x, "... note" as a note name, Transistor Bass's program as its key and its
/// sequence / patch numbers from 1).
pub fn stepper_text(param: &str, value: f64, unit: Option<&str>, transistor_bass: bool) -> String {
    if let Some(unit) = unit {
        return unit.to_owned();
    }
    let whole = value.round() as i32;
    if param.to_lowercase().contains("oversampling") {
        let order = whole.clamp(0, 8);
        return format!("{}x", 1i32 << order);
    }
    if param.ends_with(" note") {
        return fl_note_name(whole);
    }
    if transistor_bass && param == "Program" {
        return fl_note_name(whole);
    }
    if transistor_bass && (param == "Sequence number" || param == "Patch number") {
        return (whole + 1).to_string();
    }
    whole.to_string()
}

/// The units a vertical stepper drag has moved (6 px a unit at factor 1).
pub fn stepper_drag_units(start_y: f32, y: f32, factor: f32) -> i32 {
    ((start_y - y) / (6.0 * factor)) as i32
}

/// The DrumSynth Live patch display: the key's name and number.
pub fn dsl_patch_text(part: i32) -> String {
    format!("{}  ({})", lynx_core::notenames::key_name(part), part)
}

/// The DrumSynth Live send / morph display of a key's patch: the send value ("-" = none), or the morph
/// target's key ("(none)" past 119).
pub fn dsl_send_text(def: &ChannelDef, part: i32) -> String {
    match dsl_patch_value(def, part, 34) {
        Some(v) if v >= 0 => v.to_string(),
        _ => "-".into(),
    }
}

pub fn dsl_morph_text(def: &ChannelDef, part: i32) -> String {
    match dsl_patch_value(def, part, 36) {
        Some(v) if (0..120).contains(&v) => lynx_core::notenames::key_name(v),
        _ => "(none)".into(),
    }
}

fn dsl_patch_value(def: &ChannelDef, part: i32, field: i32) -> Option<i32> {
    let slot = drum_synth_key_to_slot(part);
    if slot < 0 {
        return None;
    }
    let at = DRUM_SYNTH_PATCH_PARAMS * slot + field;
    def.model_params.get(at as usize).map(|v| v.round() as i32)
}

fn reduced_f(r: RectF, dx: f32, dy: f32) -> RectF {
    RectF::new(r.x + dx, r.y + dy, r.w - 2.0 * dx, r.h - 2.0 * dy)
}

/// Which of BeepMap's file-row buttons a press chose (`beepMapAction`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BeepMapFileAction {
    /// Open a bitmap through the file chooser (the host shows it).
    Open,
    /// Paste: the clipboard text trimmed and unquoted (a BMP path; the host reads the file).
    Paste(String),
}

impl BeepMapFileAction {
    pub fn from_button(button: i32, clipboard: &str) -> Option<Self> {
        match button {
            0 => Some(Self::Open),
            1 => Some(Self::Paste(beepmap_clipboard_path(clipboard))),
            _ => None,
        }
    }
}

/// The clipboard text of a BeepMap paste as the C++ reads it: `trim().unquoted()`.
pub fn beepmap_clipboard_path(clipboard: &str) -> String {
    let text = clipboard.trim();
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[0] == bytes[bytes.len() - 1] && (bytes[0] == b'"' || bytes[0] == b'\'') {
        text[1..text.len() - 1].to_owned()
    } else {
        text.to_owned()
    }
}

/// BeepMap's file-row buttons (Open / Paste): their captions, in order.
pub const BEEPMAP_FILE_CAPTIONS: [&str; 2] = ["Open...", "Paste"];

/// The row of BeepMap's file buttons inside its display: reduced by 4×factor a side.
pub fn beepmap_file_row(area: RectF, factor: f32) -> RectF {
    reduced_f(area, 4.0 * factor, 4.0 * factor)
}

/// The drawn cell of BeepMap file button `i` (None outside 0…1): its third-of-the-row segment
/// (row width / 3.2) reduced by 2×factor left/right. The third segment is the bitmap text.
pub fn beepmap_file_button_cell(area: RectF, factor: f32, button: i32) -> Option<RectF> {
    if !(0..2).contains(&button) {
        return None;
    }
    let row = beepmap_file_row(area, factor);
    let w = row.w / 3.2;
    let seg = RectF::new(row.x + w * button as f32, row.y, w, row.h);
    Some(reduced_f(seg, 2.0 * factor, 0.0))
}

/// Which BeepMap file button is under (x, y) (0 open, 1 paste, −1 none). As in the C++ the hit
/// test uses the unreduced segments, slightly wider than the drawn cells.
pub fn beepmap_file_button(area: RectF, factor: f32, x: f32, y: f32) -> i32 {
    let row = beepmap_file_row(area, factor);
    let w = row.w / 3.2;
    for i in 0..2 {
        if RectF::new(row.x + w * i as f32, row.y, w, row.h).contains(x, y) {
            return i;
        }
    }
    -1
}

/// BeepMap's file-row text beside the buttons: the bitmap's size, or "No bitmap".
pub fn beepmap_file_text(picture: Option<(i32, i32)>) -> String {
    match picture {
        Some((w, h)) => format!("{w} × {h} pixels"),
        None => "No bitmap".into(),
    }
}

/// Transistor Bass's READ / WRITE row buttons: half the row each, reduced 1.5 px left/right.
pub fn transistor_bass_row_button(area: RectF, button: i32) -> RectF {
    let w = area.w * 0.5;
    reduced_f(RectF::new(area.x + w * button as f32, area.y, w, area.h), 1.5, 0.0)
}

/// Whether a press on Transistor Bass's READ / WRITE row is on READ (button 0). As in the C++
/// a press in neither drawn button reads as WRITE.
pub fn transistor_bass_row_is_read(area: RectF, x: f32, y: f32) -> bool {
    transistor_bass_row_button(area, 0).contains(x, y)
}

/// Transistor Bass's sequence tools (CLEAR and the octave buttons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransistorBassTool {
    Clear,
    OctaveUp,
    OctaveDown,
}

impl TransistorBassTool {
    pub fn from_button(button: i32) -> Option<Self> {
        match button {
            0 => Some(Self::Clear),
            1 => Some(Self::OctaveUp),
            2 => Some(Self::OctaveDown),
            _ => None,
        }
    }
    /// The whole-sequence shift the tool applies (CLEAR: 0, it clears instead).
    pub fn octave_shift(self) -> i32 {
        match self {
            Self::Clear => 0,
            Self::OctaveUp => 1,
            Self::OctaveDown => -1,
        }
    }
    pub fn caption(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::OctaveUp => "Oct +",
            Self::OctaveDown => "Oct −",
        }
    }
}

/// The number of Transistor Bass sequence tools stacked in their column.
pub const TRANSISTOR_BASS_TOOLS: i32 = 3;

/// Tool `i`'s cell: a third of the column's height, reduced by 2×factor a side.
pub fn transistor_bass_tool_cell(area: RectF, factor: f32, tool: i32) -> RectF {
    let h = area.h / TRANSISTOR_BASS_TOOLS as f32;
    reduced_f(RectF::new(area.x, area.y + h * tool as f32, area.w, h), 2.0 * factor, 2.0 * factor)
}

/// Which Transistor Bass tool is under (x, y) (0 clear, 1 octave up, 2 octave down, −1 none).
pub fn transistor_bass_tool_button(area: RectF, factor: f32, x: f32, y: f32) -> i32 {
    for i in 0..TRANSISTOR_BASS_TOOLS {
        if transistor_bass_tool_cell(area, factor, i).contains(x, y) {
            return i;
        }
    }
    -1
}

/// How many of Transistor Bass's 16 step numbers are lit: the program's length clamped to
/// 1…16, or all 16 when there is no program.
pub fn transistor_bass_steps_length(program_length: Option<i32>) -> i32 {
    program_length.map_or(16, |n| n.clamp(1, 16))
}

/// Whether step `step` (0…) is lit at the given lit length.
pub fn transistor_bass_step_lit(step: i32, length: i32) -> bool {
    step < length
}

/// The DrumSynth Live key under (x, y) on its key display (None outside the reduced display).
/// The display is reduced by 3×factor a side first, as in `clickDrumDisplay`.
pub fn dsl_key_at(area: RectF, factor: f32, x: f32, y: f32) -> Option<i32> {
    let inner = reduced_f(area, 3.0 * factor, 3.0 * factor);
    (0..DRUM_SYNTH_PATCHES).find(|&key| dsl_key_cell(inner, key).contains(x, y))
}

/// Transistor Bass's program line (`paintTransistorBass`): "Program n   sequencer on/off",
/// plus "   transpose t" when the transpose is not 0. `None` program: the C++ draws nothing.
pub fn transistor_bass_program_text(program: i32, sequencer: bool, transpose: i32) -> String {
    let mut text = format!("Program {}   {}", program + 1, if sequencer { "sequencer on" } else { "sequencer off" });
    if transpose != 0 {
        text += &format!("   transpose {transpose}");
    }
    text
}

/// The program line's area: the display reduced by 6×factor left/right.
pub fn transistor_bass_program_area(area: RectF, factor: f32) -> RectF {
    reduced_f(area, 6.0 * factor, 0.0)
}

/// Its font size: at least 9, scaled 11×factor (no cap, as in the C++).
pub fn transistor_bass_program_font_size(factor: f32) -> f32 {
    (11.0 * factor).max(9.0)
}

/// Which part of Transistor Bass's program row a display id names (`paintTransistorBassRow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransistorBassRowKind {
    SequenceName,
    PatchName,
    SequenceShared,
    PatchShared,
    ReadWrite,
}

impl TransistorBassRowKind {
    pub fn from_display(which: &str) -> Option<Self> {
        match which {
            "tbrowseqname" => Some(Self::SequenceName),
            "tbrowpatchname" => Some(Self::PatchName),
            "tbrowseqshared" => Some(Self::SequenceShared),
            "tbrowpatchshared" => Some(Self::PatchShared),
            "tbrowreadwrite" => Some(Self::ReadWrite),
            _ => None,
        }
    }
    /// The patch side (vs the sequence side) of the row.
    pub fn is_patch(self) -> bool {
        matches!(self, Self::PatchName | Self::PatchShared)
    }
}

/// A row name field's text: "(no name)" when the stored name is empty.
pub fn transistor_bass_row_name_text(name: &str) -> &str {
    if name.is_empty() { "(no name)" } else { name }
}

/// A row name field's text area: reduced 5×factor a side, then 10×factor trimmed off the right
/// (room for FL's share glyph).
pub fn transistor_bass_row_name_area(area: RectF, factor: f32) -> RectF {
    let r = reduced_f(area, 5.0 * factor, 0.0);
    RectF::new(r.x, r.y, r.w - 10.0 * factor, r.h)
}

/// FL's share glyph in a name field: three linked dots. Centre at (right − 7×factor, centreY);
/// dots left, upper-right, lower-right. Drawn 2.6×factor across.
pub fn transistor_bass_share_dots(area: RectF, factor: f32) -> [(f32, f32); 3] {
    let cx = area.x + area.w - 7.0 * factor;
    let cy = area.y + area.h / 2.0;
    [(cx - 2.5 * factor, cy), (cx + 2.5 * factor, cy - 3.5 * factor), (cx + 2.5 * factor, cy + 3.5 * factor)]
}

/// A "shared" indicator's bar: the row reduced 2×factor left/right and 3×factor top/bottom.
pub fn transistor_bass_shared_bar(area: RectF, factor: f32) -> RectF {
    reduced_f(area, 2.0 * factor, 3.0 * factor)
}

/// Whether a shared indicator is lit: more than one program uses the sequence / patch.
pub fn transistor_bass_shared_lit(users: i32) -> bool {
    users > 1
}

/// Transistor Bass's READ / WRITE row captions (FL's, upper case).
pub const TRANSISTOR_BASS_READ_WRITE_CAPTIONS: [&str; 2] = ["READ", "WRITE"];

/// Whether row button `button` (0 READ, 1 WRITE) is lit: WRITE while the working patch differs
/// from the stored one (`bank->edited`); READ never.
pub fn transistor_bass_row_button_lit(button: i32, edited: bool) -> bool {
    button == 1 && edited
}

/// The step-number cell under the sequence (`paintTransistorBassSteps`): a sixteenth of the
/// width, reduced 2×factor left/right and 4×factor top/bottom.
pub fn transistor_bass_step_cell(area: RectF, factor: f32, step: i32) -> RectF {
    let w = area.w / 16.0;
    reduced_f(RectF::new(area.x + w * step as f32, area.y, w, area.h), 2.0 * factor, 4.0 * factor)
}

/// Transistor Bass's MIDI button cell (`paintTransistorBassMidi`): the display reduced 1×factor
/// a side.
pub fn transistor_bass_midi_cell(area: RectF, factor: f32) -> RectF {
    reduced_f(area, factor, factor)
}

/// The MIDI button's caption: "tbseqmidicopy" copies, any other tbseqmidi id exports.
pub fn transistor_bass_midi_caption(which: &str) -> &'static str {
    if which == "tbseqmidicopy" { "Copy as MIDI" } else { "Export MIDI..." }
}

/// The MIDI button's font size: at least 8, at most 10×factor, at most half the cell height.
pub fn transistor_bass_midi_font_size(cell: RectF, factor: f32) -> f32 {
    (10.0 * factor).min(cell.h * 0.5).max(8.0)
}

/// The tools column's font size: at least 8, at most 10×factor, at most 45% of the cell height.
pub fn transistor_bass_tool_font_size(cell: RectF, factor: f32) -> f32 {
    (10.0 * factor).min(cell.h * 0.45).max(8.0)
}

/// One entry of Transistor Bass's right-click program list (`showTransistorBassList`): its text
/// ("n  name", "(no name)" when empty) and whether it is the shown one (ticked).
pub fn transistor_bass_list_entry(names: &[String], index: i32, current: i32) -> (String, bool) {
    let name = names.get(index as usize).map_or("", String::as_str);
    (format!("{}  {}", index + 1, transistor_bass_row_name_text(name)), index == current)
}

/// Whether list entry `index` sits in the "65 - 128" submenu (the first 64 are the main menu).
pub fn transistor_bass_list_in_submenu(index: i32) -> bool {
    index >= 64
}

/// The columns of the Granulizer waveform's peak summary (`paintGranulizerWave`).
pub const GRANULIZER_WAVE_COLUMNS: i64 = 400;

/// The Granulizer waveform's peak columns: per column, the largest |sample| of either channel
/// over its slice of the left channel, clamped to 1. Exactly 400 peaks for a non-empty sample
/// (empty slices peak at 0); a right channel shorter than the left reads 0 past its end.
///
/// A sample at least as long as the display uses the C++'s integer slices
/// (`[n*i/400, n*(i+1)/400)`); a shorter one is spread over the whole width with its first and
/// last samples pinned to the first and last columns (the C++'s slices would leave all but the
/// last few columns empty).
pub fn granulizer_peaks(left: &[f32], right: &[f32]) -> Vec<f32> {
    let n = left.len();
    if n == 0 {
        return Vec::new();
    }
    let columns = GRANULIZER_WAVE_COLUMNS as usize;
    let sample_peak = |k: usize| {
        let l = left[k].abs();
        let r = right.get(k).map_or(0.0, |v| v.abs());
        l.max(r)
    };
    let mut peaks = vec![0.0f32; columns];
    if n >= columns {
        for (i, peak) in peaks.iter_mut().enumerate() {
            let start = n * i / columns;
            let end = n * (i + 1) / columns;
            let mut p = 0.0f32;
            for k in start..end {
                p = p.max(sample_peak(k));
            }
            *peak = p.min(1.0);
        }
    } else {
        for k in 0..n {
            let column = if n == 1 { 0 } else { (k * (columns - 1) + (n - 1) / 2) / (n - 1) };
            peaks[column] = peaks[column].max(sample_peak(k));
        }
        for peak in &mut peaks {
            *peak = peak.min(1.0);
        }
    }
    peaks
}

/// The Granulizer waveform's area: the display reduced by 4×factor a side (the dispatch).
pub fn granulizer_wave_area(area: RectF, factor: f32) -> RectF {
    reduced_f(area, 4.0 * factor, 4.0 * factor)
}

/// Whether the Granulizer wave shows its drop text: no sample path set.
pub fn granulizer_wave_shows_drop_text(path: &str) -> bool {
    path.is_empty()
}

/// The drop text of the Granulizer wave when no sample is set.
pub const GRANULIZER_DROP_TEXT: &str = "Drop a sample here (or on the channel button)";

/// The waveform bars for `peaks` in `area`: one per peak, centred on the area's middle,
/// `peak × 0.96 × height` tall (at least 1 px), spaced edge to edge. (One peak divides by
/// peaks − 1, as in the C++; the page only ever draws 0 or 400.)
pub fn granulizer_wave_bars(area: RectF, peaks: &[f32]) -> Vec<RectF> {
    let mid = area.y + area.h / 2.0;
    let len = peaks.len() as f32;
    peaks
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let x = area.x + area.w * i as f32 / (len - 1.0);
            RectF::new(x, mid - p * area.h * 0.48, (area.w / len).max(1.0), (p * area.h * 0.96).max(1.0))
        })
        .collect()
}

/// The x of the Granulizer wave's "Sample start" line at the knob's normalised value.
pub fn granulizer_start_line_x(area: RectF, normalised: f32) -> f32 {
    area.x + area.w * normalised
}

/// The file name strip at the wave's top: 14×factor tall off the top.
pub fn granulizer_filename_area(area: RectF, factor: f32) -> RectF {
    RectF::new(area.x, area.y, area.w, 14.0 * factor)
}

/// The file name shown over the wave: the path's last component ('/' or '\\' separated).
pub fn granulizer_file_name(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(at) => &path[at + 1..],
        None => path,
    }
}

/// The Granulizer grains display's area: the display reduced by 5×factor a side (the dispatch).
pub fn granulizer_grains_area(area: RectF, factor: f32) -> RectF {
    reduced_f(area, 5.0 * factor, 5.0 * factor)
}

/// One grain's envelope outline (`paintGranulizerGrains`): bottom at t0 (grain × spacing), up
/// over the attack to the top, along the hold, down over the rest of the attack at t0 + 2a + h.
/// The span total is max(1, 2a + h + spacing); times map linearly across `area`.
pub fn granulizer_grain_points(area: RectF, attack: f32, hold: f32, spacing: f32, grain: i32) -> [(f32, f32); 4] {
    let total = (2.0 * attack + hold + spacing).max(1.0);
    let x_of = |t: f32| area.x + area.w * t / total;
    let t0 = grain as f32 * spacing;
    [
        (x_of(t0), area.y + area.h),
        (x_of(t0 + attack), area.y),
        (x_of(t0 + attack + hold), area.y),
        (x_of(t0 + 2.0 * attack + hold), area.y + area.h),
    ]
}

/// A Drumaxx pad's key name, from its key parameter (44 a pad; parameter 4 is the key).
pub fn drumaxx_pad_key_name(state: &[u8], pad: i32) -> Option<String> {
    let v = crate::generator_state::param_f32(InstrumentKind::Drumaxx, state, 44 * pad + 4)?;
    if !v.is_finite() {
        return None;
    }
    let key = v as i32;
    (0..128).contains(&key).then(|| lynx_core::notenames::key_name(key))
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

    #[test]
    fn designed_page_size_and_description_area_follow_fl() {
        let l = plugin_layout(InstrumentKind::Harmor).unwrap();
        let (w, h) = designed_page_size(&l, 8);
        // × 1.25 unless that is over 1200 wide or 760 high
        let f = 1.25f32.min(1200.0 / l.width as f32).min(720.0 / l.height as f32);
        assert_eq!(w, (f * l.width as f32).ceil() as i32 + 16);
        assert_eq!(h, (f * l.height as f32).ceil() as i32 + 16);
        assert_eq!(description_area(500, false, false), Rect::new(10, 2, 480, 30));
        assert_eq!(description_area(500, true, false), Rect::new(10, 6, 480, 20));
        assert_eq!(description_area(500, true, true), Rect::new(10, 6, 354, 20));
    }

    #[test]
    fn drum_key_cells_and_black_keys() {
        let area = RectF::new(0.0, 0.0, 300.0, 40.0);
        assert_eq!(dsl_key_cell(area, 0), RectF::new(0.0, 0.0, 10.0, 10.0));
        assert_eq!(dsl_key_cell(area, 31), RectF::new(10.0, 10.0, 10.0, 10.0));
        assert_eq!(dsl_key_cell(area, 119), RectF::new(290.0, 30.0, 10.0, 10.0));
        let black: Vec<bool> = (0..12).map(is_black_key).collect();
        assert_eq!(black, [false, true, false, true, false, false, true, false, true, false, true, false]);
        assert_eq!(is_black_key(-1), is_black_key(11));
    }

    #[test]
    fn note_names_are_fl_s() {
        assert_eq!(fl_note_name(60), "C5");
        assert_eq!(fl_note_name(61), "C#5");
        assert_eq!(fl_note_name(0), "C0");
        assert_eq!(fl_note_name(-1), "B0"); // the C++ whole / 12 truncates
    }

    #[test]
    fn stepper_texts_read_fl_s_units() {
        assert_eq!(stepper_text("Cutoff", 12.6, Some("13 Hz"), false), "13 Hz");
        assert_eq!(stepper_text("Oversampling", 2.0, None, false), "4x");
        assert_eq!(stepper_text("overSampling", 9.0, None, false), "256x"); // clamped to 8
        assert_eq!(stepper_text("Step note", 61.0, None, false), "C#5");
        assert_eq!(stepper_text("Program", 60.0, None, true), "C5");
        assert_eq!(stepper_text("Sequence number", 4.0, None, true), "5");
        assert_eq!(stepper_text("Patch number", 0.0, None, true), "1");
        assert_eq!(stepper_text("Patch number", 0.0, None, false), "0"); // TB's reading only
        assert_eq!(stepper_text("Level", 3.7, None, false), "4");
    }

    #[test]
    fn stepper_drag_is_six_pixels_a_unit() {
        assert_eq!(stepper_drag_units(100.0, 100.0, 1.0), 0);
        assert_eq!(stepper_drag_units(100.0, 87.0, 1.0), 2); // up is more
        assert_eq!(stepper_drag_units(100.0, 113.0, 1.0), -2);
        assert_eq!(stepper_drag_units(100.0, 70.0, 2.0), 2); // 30 px at factor 2 = 2.5 units
    }

    #[test]
    fn drum_synth_displays_read_the_selected_patch() {
        let mut d = ChannelDef { instrument: InstrumentKind::Drumsynth, ..Default::default() };
        d.model_params.resize(DRUM_SYNTH_PARAM_COUNT as usize, 0.0);
        // key 60 -> slot 12
        d.model_params[(DRUM_SYNTH_PATCH_PARAMS * 12 + 34) as usize] = 7.0;
        d.model_params[(DRUM_SYNTH_PATCH_PARAMS * 12 + 36) as usize] = 64.0;
        assert_eq!(dsl_patch_text(60), "C5  (60)");
        assert_eq!(dsl_send_text(&d, 60), "7");
        assert_eq!(dsl_morph_text(&d, 60), "E5");
        d.model_params[(DRUM_SYNTH_PATCH_PARAMS * 12 + 36) as usize] = 200.0;
        assert_eq!(dsl_morph_text(&d, 60), "(none)");
        let short = ChannelDef { instrument: InstrumentKind::Drumsynth, ..Default::default() };
        assert_eq!(dsl_send_text(&short, 60), "-");
        assert_eq!(dsl_morph_text(&short, 60), "(none)");
    }

    #[test]
    fn drumaxx_pad_key_name_reads_the_pad_parameter() {
        // a Drumaxx state: "SSLF", its size, a known tag, then the parameter block
        let size = 0x200usize;
        let mut s = vec![0u8; 8 + size];
        s[..4].copy_from_slice(b"SSLF");
        s[4..8].copy_from_slice(&(size as u32).to_le_bytes());
        s[8..12].copy_from_slice(&0u32.wrapping_sub(0xbbb2_accd).to_le_bytes());
        let at = crate::generator_state::param_offset(InstrumentKind::Drumaxx, &s, 44 + 4).unwrap();
        s[at..at + 4].copy_from_slice(&60.0f32.to_le_bytes());
        assert_eq!(drumaxx_pad_key_name(&s, 1).as_deref(), Some("C5"));
        s[at..at + 4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(drumaxx_pad_key_name(&s, 1), None);
        assert_eq!(drumaxx_pad_key_name(b"x", 0), None);
    }

    #[test]
    fn beepmap_file_row_buttons_and_paste_path() {
        let area = RectF::new(0.0, 0.0, 320.0, 40.0);
        assert_eq!(BEEPMAP_FILE_CAPTIONS, ["Open...", "Paste"]);
        assert_eq!(beepmap_file_row(area, 1.0), RectF::new(4.0, 4.0, 312.0, 32.0));
        // drawn cells are the row's /3.2 segments reduced 2 px left/right
        assert_eq!(beepmap_file_button_cell(area, 1.0, 0), Some(RectF::new(6.0, 4.0, 93.5, 32.0)));
        assert_eq!(beepmap_file_button_cell(area, 1.0, 1).unwrap().x, 103.5);
        assert_eq!(beepmap_file_button_cell(area, 1.0, 2), None);
        // hits use the unreduced segments: Open, Paste, then the text segment is none
        assert_eq!(beepmap_file_button(area, 1.0, 50.0, 10.0), 0);
        assert_eq!(beepmap_file_button(area, 1.0, 110.0, 10.0), 1);
        assert_eq!(beepmap_file_button(area, 1.0, 250.0, 10.0), -1);
        assert_eq!(beepmap_file_button(area, 1.0, 2.0, 10.0), -1); // the 4 px row margin
        assert_eq!(beepmap_file_button(area, 2.0, 50.0, 10.0), 0); // factor scales the row
        assert_eq!(beepmap_file_text(Some((640, 480))), "640 × 480 pixels");
        assert_eq!(beepmap_file_text(None), "No bitmap");
        assert_eq!(beepmap_clipboard_path("  /a/b.bmp  "), "/a/b.bmp");
        assert_eq!(beepmap_clipboard_path("\"C:\\x.bmp\""), "C:\\x.bmp");
        assert_eq!(beepmap_clipboard_path("'x.bmp'"), "x.bmp");
        assert_eq!(beepmap_clipboard_path("\"open.bmp"), "\"open.bmp"); // unmatched quote kept
        assert_eq!(BeepMapFileAction::from_button(0, ""), Some(BeepMapFileAction::Open));
        assert_eq!(BeepMapFileAction::from_button(1, " /a.bmp "), Some(BeepMapFileAction::Paste("/a.bmp".into())));
        assert_eq!(BeepMapFileAction::from_button(2, "/a.bmp"), None);
        assert_eq!(BeepMapFileAction::from_button(-1, "/a.bmp"), None);
    }

    #[test]
    fn transistor_bass_row_tools_and_steps() {
        let area = RectF::new(10.0, 20.0, 200.0, 30.0);
        assert_eq!(transistor_bass_row_button(area, 0), RectF::new(11.5, 20.0, 97.0, 30.0));
        assert_eq!(transistor_bass_row_button(area, 1).x, 111.5);
        assert!(transistor_bass_row_is_read(area, 50.0, 35.0));
        assert!(!transistor_bass_row_is_read(area, 150.0, 35.0));
        assert!(!transistor_bass_row_is_read(area, 110.0, 35.0)); // the gap also reads WRITE, as in the C++
        let tools = RectF::new(0.0, 0.0, 90.0, 60.0);
        assert_eq!(TRANSISTOR_BASS_TOOLS, 3);
        assert_eq!(transistor_bass_tool_cell(tools, 1.0, 1), RectF::new(2.0, 22.0, 86.0, 16.0));
        assert_eq!(transistor_bass_tool_button(tools, 1.0, 45.0, 10.0), 0);
        assert_eq!(transistor_bass_tool_button(tools, 1.0, 45.0, 30.0), 1);
        assert_eq!(transistor_bass_tool_button(tools, 1.0, 45.0, 50.0), 2);
        assert_eq!(transistor_bass_tool_button(tools, 1.0, 45.0, 20.0), -1); // between cells
        assert_eq!(transistor_bass_tool_button(tools, 1.0, 1.0, 30.0), -1); // the 2 px margin
        assert_eq!(TransistorBassTool::from_button(0), Some(TransistorBassTool::Clear));
        assert_eq!(TransistorBassTool::Clear.octave_shift(), 0);
        assert_eq!(TransistorBassTool::OctaveUp.octave_shift(), 1);
        assert_eq!(TransistorBassTool::OctaveDown.octave_shift(), -1);
        assert_eq!(TransistorBassTool::OctaveDown.caption(), "Oct −");
        assert_eq!(TransistorBassTool::from_button(3), None);
        assert_eq!(transistor_bass_steps_length(None), 16);
        assert_eq!(transistor_bass_steps_length(Some(0)), 1);
        assert_eq!(transistor_bass_steps_length(Some(25)), 16);
        assert_eq!(transistor_bass_steps_length(Some(5)), 5);
        assert!(transistor_bass_step_lit(4, 5));
        assert!(!transistor_bass_step_lit(5, 5));
    }

    #[test]
    fn dsl_key_at_follows_the_reduced_display() {
        let area = RectF::new(0.0, 0.0, 300.0, 40.0);
        // inner display (3, 3, 294, 34): cell 9.8 × 8.5
        assert_eq!(dsl_key_at(area, 1.0, 4.0, 4.0), Some(0));
        assert_eq!(dsl_key_at(area, 1.0, 13.0, 13.0), Some(31));
        assert_eq!(dsl_key_at(area, 1.0, 296.0, 36.0), Some(119));
        assert_eq!(dsl_key_at(area, 1.0, 1.0, 4.0), None); // the 3 px margin
        assert_eq!(dsl_key_at(area, 1.0, 299.0, 39.0), None);
        assert_eq!(dsl_key_at(area, 1.0, 4.0, 40.0), None);
    }

    #[test]
    fn transistor_bass_program_and_row_paint_geometry() {
        assert_eq!(transistor_bass_program_text(0, true, 0), "Program 1   sequencer on");
        assert_eq!(transistor_bass_program_text(60, false, -2), "Program 61   sequencer off   transpose -2");
        assert_eq!(transistor_bass_program_text(127, true, 3), "Program 128   sequencer on   transpose 3");
        assert_eq!(transistor_bass_program_area(RectF::new(10.0, 20.0, 200.0, 30.0), 2.0), RectF::new(22.0, 20.0, 176.0, 30.0));
        assert_eq!(transistor_bass_program_font_size(1.0), 11.0);
        assert_eq!(transistor_bass_program_font_size(0.5), 9.0);
        assert_eq!(transistor_bass_program_font_size(2.0), 22.0);
        assert_eq!(TransistorBassRowKind::from_display("tbrowseqname"), Some(TransistorBassRowKind::SequenceName));
        assert_eq!(TransistorBassRowKind::from_display("tbrowpatchname"), Some(TransistorBassRowKind::PatchName));
        assert_eq!(TransistorBassRowKind::from_display("tbrowseqshared"), Some(TransistorBassRowKind::SequenceShared));
        assert_eq!(TransistorBassRowKind::from_display("tbrowpatchshared"), Some(TransistorBassRowKind::PatchShared));
        assert_eq!(TransistorBassRowKind::from_display("tbrowreadwrite"), Some(TransistorBassRowKind::ReadWrite));
        assert_eq!(TransistorBassRowKind::from_display("tbseqtools"), None);
        assert!(TransistorBassRowKind::PatchName.is_patch() && TransistorBassRowKind::PatchShared.is_patch());
        assert!(!TransistorBassRowKind::SequenceName.is_patch() && !TransistorBassRowKind::ReadWrite.is_patch());
        assert_eq!(transistor_bass_row_name_text(""), "(no name)");
        assert_eq!(transistor_bass_row_name_text("Lead"), "Lead");
        let area = RectF::new(0.0, 0.0, 200.0, 30.0);
        assert_eq!(transistor_bass_row_name_area(area, 1.0), RectF::new(5.0, 0.0, 180.0, 30.0));
        assert_eq!(transistor_bass_row_name_area(area, 2.0), RectF::new(10.0, 0.0, 160.0, 30.0));
        assert_eq!(transistor_bass_share_dots(area, 2.0), [(181.0, 15.0), (191.0, 8.0), (191.0, 22.0)]);
        assert_eq!(transistor_bass_shared_bar(RectF::new(0.0, 0.0, 100.0, 40.0), 1.0), RectF::new(2.0, 3.0, 96.0, 34.0));
        assert!(!transistor_bass_shared_lit(0) && !transistor_bass_shared_lit(1));
        assert!(transistor_bass_shared_lit(2) && transistor_bass_shared_lit(9));
        assert_eq!(TRANSISTOR_BASS_READ_WRITE_CAPTIONS, ["READ", "WRITE"]);
        assert!(!transistor_bass_row_button_lit(0, true));
        assert!(transistor_bass_row_button_lit(1, true));
        assert!(!transistor_bass_row_button_lit(1, false));
        assert_eq!(transistor_bass_step_cell(RectF::new(0.0, 0.0, 320.0, 40.0), 1.0, 0), RectF::new(2.0, 4.0, 16.0, 32.0));
        assert_eq!(transistor_bass_step_cell(RectF::new(0.0, 0.0, 320.0, 40.0), 1.0, 15).x, 302.0);
    }

    #[test]
    fn transistor_bass_midi_and_list_paint_plan() {
        let area = RectF::new(10.0, 10.0, 100.0, 40.0);
        assert_eq!(transistor_bass_midi_cell(area, 2.0), RectF::new(12.0, 12.0, 96.0, 36.0));
        assert_eq!(transistor_bass_midi_caption("tbseqmidicopy"), "Copy as MIDI");
        assert_eq!(transistor_bass_midi_caption("tbseqmidiexport"), "Export MIDI...");
        assert_eq!(transistor_bass_midi_font_size(RectF::new(0.0, 0.0, 10.0, 36.0), 1.0), 10.0);
        assert_eq!(transistor_bass_midi_font_size(RectF::new(0.0, 0.0, 10.0, 12.0), 1.0), 8.0);
        assert_eq!(transistor_bass_midi_font_size(RectF::new(0.0, 0.0, 10.0, 36.0), 2.0), 18.0);
        assert_eq!(transistor_bass_tool_font_size(RectF::new(0.0, 0.0, 10.0, 40.0), 1.0), 10.0);
        assert_eq!(transistor_bass_tool_font_size(RectF::new(0.0, 0.0, 10.0, 10.0), 1.0), 8.0);
        assert_eq!(transistor_bass_tool_font_size(RectF::new(0.0, 0.0, 10.0, 100.0), 2.0), 20.0);
        let names = vec![String::new(), "Lead".to_string()];
        assert_eq!(transistor_bass_list_entry(&names, 0, 1), ("1  (no name)".into(), false));
        assert_eq!(transistor_bass_list_entry(&names, 1, 1), ("2  Lead".into(), true));
        assert_eq!(transistor_bass_list_entry(&names, 5, 1), ("6  (no name)".into(), false));
        assert!(!transistor_bass_list_in_submenu(63));
        assert!(transistor_bass_list_in_submenu(64) && transistor_bass_list_in_submenu(127));
    }

    #[test]
    fn granulizer_wave_peaks_bars_and_labels() {
        let mut left = vec![0.0f32; 800];
        let mut right = vec![0.0f32; 800];
        left[0] = 0.5;
        left[799] = -2.0;
        right[400] = 0.25;
        let peaks = granulizer_peaks(&left, &right);
        assert_eq!(peaks.len(), 400);
        assert_eq!(peaks[0], 0.5);
        assert_eq!(peaks[200], 0.25);
        assert_eq!(peaks[399], 1.0); // clamped
        assert!(granulizer_peaks(&[], &[]).is_empty());
        // shorter than the column count: empty slices peak at 0, still 400 peaks
        let sparse = granulizer_peaks(&[0.1], &[]);
        assert_eq!(sparse.len(), 400);
        assert_eq!(sparse[0], 0.1);
        assert_eq!(sparse[200], 0.0);
        // right channel past its end reads 0
        let short = granulizer_peaks(&[0.3, -0.4], &[0.9]);
        assert_eq!(short[0], 0.9);
        assert_eq!(short[399], 0.4);
        assert_eq!(granulizer_wave_area(RectF::new(0.0, 0.0, 100.0, 50.0), 1.0), RectF::new(4.0, 4.0, 92.0, 42.0));
        assert!(granulizer_wave_shows_drop_text(""));
        assert!(!granulizer_wave_shows_drop_text("a.wav"));
        assert_eq!(GRANULIZER_DROP_TEXT, "Drop a sample here (or on the channel button)");
        let area = RectF::new(10.0, 20.0, 300.0, 100.0);
        let bars = granulizer_wave_bars(area, &[0.0, 0.5, 1.0]);
        assert_eq!(bars.len(), 3);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(close(bars[0].x, 10.0) && close(bars[0].y, 70.0) && close(bars[0].w, 100.0) && close(bars[0].h, 1.0));
        assert!(close(bars[1].x, 160.0) && close(bars[1].y, 46.0) && close(bars[1].h, 48.0));
        assert!(close(bars[2].x, 310.0) && close(bars[2].y, 22.0) && close(bars[2].h, 96.0));
        assert!(granulizer_wave_bars(area, &[]).is_empty());
        assert_eq!(granulizer_start_line_x(area, 0.25), 85.0);
        assert_eq!(granulizer_start_line_x(area, 0.0), 10.0);
        assert_eq!(granulizer_filename_area(area, 2.0), RectF::new(10.0, 20.0, 300.0, 28.0));
        assert_eq!(granulizer_file_name("a/b/c.wav"), "c.wav");
        assert_eq!(granulizer_file_name("C:\\x\\y.bmp"), "y.bmp");
        assert_eq!(granulizer_file_name("plain"), "plain");
    }

    #[test]
    fn granulizer_grain_outlines_follow_the_knobs() {
        assert_eq!(granulizer_grains_area(RectF::new(0.0, 0.0, 110.0, 60.0), 1.0), RectF::new(5.0, 5.0, 100.0, 50.0));
        let area = RectF::new(0.0, 0.0, 200.0, 100.0);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        // total span 2*10 + 20 + 30 = 70 across 200 px
        let g0 = granulizer_grain_points(area, 10.0, 20.0, 30.0, 0);
        assert!(close(g0[0].0, 0.0) && close(g0[0].1, 100.0));
        assert!(close(g0[1].0, 200.0 * 10.0 / 70.0) && close(g0[1].1, 0.0));
        assert!(close(g0[2].0, 200.0 * 30.0 / 70.0) && close(g0[2].1, 0.0));
        assert!(close(g0[3].0, 200.0 * 40.0 / 70.0) && close(g0[3].1, 100.0));
        let g1 = granulizer_grain_points(area, 10.0, 20.0, 30.0, 1);
        assert!(close(g1[0].0, 200.0 * 30.0 / 70.0)); // second grain starts one spacing later
        assert!(close(g1[3].0, 200.0)); // and ends exactly at the span's end
        // zero knobs: the total clamps to 1, both grains collapse to the left edge
        let gz = granulizer_grain_points(area, 0.0, 0.0, 0.0, 1);
        assert!(gz.iter().all(|p| close(p.0, 0.0)));
        assert!(close(gz[1].1, 0.0) && close(gz[0].1, 100.0));
    }

    #[test]
    fn three_osc_ranges_clamp_at_the_ends() {
        assert_eq!(three_osc_range(20), (0, 64));
        assert_eq!(three_osc_range(21), (0, 1));
        assert_eq!(three_osc_range(999), (0, 1));
        assert_eq!(three_osc_range(-1), (0, 128)); // (-1 + 1) % 7 == 0
        assert_eq!(three_osc_range(0), (-64, 64)); // 1
        assert_eq!(three_osc_range(5), (-50, 50)); // 6
        assert_eq!(three_osc_range(6), (0, 128)); // wraps
    }
}
