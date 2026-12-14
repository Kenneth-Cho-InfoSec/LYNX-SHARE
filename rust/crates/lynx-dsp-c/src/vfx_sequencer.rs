//! VFX Sequencer (`core/Vfx.h`'s `SequencerSettings`, `core/VfxSequencer.cpp`): FL's port of BlueARP, a bank of step
//! programs that turn held notes into arpeggios and sequences. The state is FL's (so FL's bank and projects load and
//! write back as they are); the engine follows the behaviour measured in FL's plugin (REA, clean-room: our own code).

use crate::vfx::{
    program_event, Event, EventList, EventType, Kind, Monitor, Processor, Prop, Transport, Voice,
};

// ---------------------------------------------------------------------------------------------------------------
// Parameters

struct ParamInfo {
    min: i32,
    max: i32,
    def: i32,
    per_program: bool,
}

// FL param 39 + i (the program-level block)
const PROGRAM_PARAMS: [ParamInfo; 43] = [
    ParamInfo { min: 0, max: 127, def: 17, per_program: false }, // 0 PatchVerProg
    ParamInfo { min: 0, max: 64, def: 16, per_program: true },  // 1 Steps
    ParamInfo { min: 1, max: 125, def: 90, per_program: true }, // 2 Gate %
    ParamInfo { min: 0, max: 12, def: 4, per_program: true },   // 3 Sync
    ParamInfo { min: 0, max: 1, def: 0, per_program: false },   // 4 Latch
    ParamInfo { min: 0, max: 4, def: 0, per_program: true },    // 5 Missing key substitution
    ParamInfo { min: 0, max: 127, def: 0, per_program: false }, // 6 Input range low
    ParamInfo { min: 0, max: 127, def: 127, per_program: false }, // 7 Input range high
    ParamInfo { min: 0, max: 127, def: 0, per_program: false }, // 8 Output wrap low
    ParamInfo { min: 0, max: 127, def: 127, per_program: false }, // 9 Output wrap high
    ParamInfo { min: 0, max: 7, def: 0, per_program: true },    // 10 Order algorithm
    ParamInfo { min: 0, max: 127, def: 64, per_program: true }, // 11 Fixed key
    ParamInfo { min: -3, max: 3, def: 0, per_program: true },   // 12 Transpose octaves
    ParamInfo { min: 0, max: 8, def: 1, per_program: false },   // 13 Input quantize
    ParamInfo { min: -12, max: 12, def: 0, per_program: false }, // 14 Transpose semitones
    ParamInfo { min: 0, max: 1, def: 0, per_program: false },   // 15 Page scroll
    ParamInfo { min: -50, max: 50, def: 0, per_program: true }, // 16 Swing
    ParamInfo { min: 0, max: 3, def: 0, per_program: false },   // 17 Restart on
    ParamInfo { min: 0, max: 13, def: 0, per_program: true },   // 18 Force scale: key
    ParamInfo { min: 0, max: 14, def: 0, per_program: true },   // 19 Force scale: scale
    ParamInfo { min: 0, max: 1, def: 0, per_program: true },    // 20 Force scale: mode
    ParamInfo { min: 0, max: 1, def: 0, per_program: false },   // 21 Page lock
    ParamInfo { min: 0, max: 3, def: 0, per_program: false },   // 22 Page selected
    ParamInfo { min: -8, max: 8, def: 0, per_program: false },  // 23 Pattern shift
    ParamInfo { min: 0, max: 127, def: 0, per_program: false }, // 24 Input wrap low
    ParamInfo { min: 0, max: 127, def: 127, per_program: false }, // 25 Input wrap high
    ParamInfo { min: 0, max: 1, def: 0, per_program: true },    // 26 Polyphonic octave
    ParamInfo { min: 0, max: 1, def: 0, per_program: true },    // 27 Polyphonic key select
    ParamInfo { min: 0, max: 2, def: 0, per_program: true },    // 28 Missing key octave
    ParamInfo { min: 0, max: 4, def: 0, per_program: false },   // 29 Selected layer
    ParamInfo { min: 0, max: 1, def: 0, per_program: true },    // 30 Gate lane mode
    ParamInfo { min: 0, max: 100, def: 0, per_program: true },  // 31 Randomize velocity
    ParamInfo { min: 0, max: 100, def: 0, per_program: true },  // 32 Randomize gate
    ParamInfo { min: 0, max: 100, def: 0, per_program: true },  // 33 Randomize start
    ParamInfo { min: 0, max: 1, def: 0, per_program: false },   // 34 Latch mode
    ParamInfo { min: 0, max: 1, def: 1, per_program: false },   // 35 Filter: pitch bend
    ParamInfo { min: 0, max: 1, def: 1, per_program: false },   // 36 Filter: mod wheel
    ParamInfo { min: 0, max: 1, def: 1, per_program: false },   // 37 Filter: aftertouch
    ParamInfo { min: 0, max: 1, def: 0, per_program: false },   // 38 Filter: other CC
    ParamInfo { min: 0, max: 3, def: 3, per_program: false },   // 39 Filter: sustain
    ParamInfo { min: 0, max: 1, def: 0, per_program: false },   // 40 Sustain polarity
    ParamInfo { min: -7, max: 7, def: 0, per_program: true },   // 41 Smart bend
    ParamInfo { min: 0, max: 1, def: 0, per_program: true },    // 42 Program mode
];

// FL params 0…19
const GLOBAL_PARAMS: [ParamInfo; 20] = [
    ParamInfo { min: 0, max: 127, def: 17, per_program: false },
    ParamInfo { min: -1, max: 15, def: -1, per_program: false },
    ParamInfo { min: 0, max: 15, def: 0, per_program: false },
    ParamInfo { min: 0, max: 5, def: 0, per_program: false },
    ParamInfo { min: 0, max: 13, def: 0, per_program: false },
    ParamInfo { min: 0, max: 6, def: 1, per_program: false },
    ParamInfo { min: 0, max: 0, def: 0, per_program: false },
    ParamInfo { min: 0, max: 120, def: 120, per_program: false },
    ParamInfo { min: 0, max: 127, def: 3, per_program: false },
    ParamInfo { min: 0, max: 5, def: 3, per_program: false },
    ParamInfo { min: 1, max: 16, def: 8, per_program: false },
    ParamInfo { min: -1, max: 15, def: -1, per_program: false },
    ParamInfo { min: 0, max: 8, def: 5, per_program: false },
    ParamInfo { min: 0, max: 1, def: 1, per_program: false },
    ParamInfo { min: 0, max: 3, def: 0, per_program: false },
    ParamInfo { min: 0, max: 2, def: 0, per_program: false },
    ParamInfo { min: 0, max: 1, def: 0, per_program: false },
    ParamInfo { min: 0, max: 2, def: 0, per_program: false },
    ParamInfo { min: 0, max: 2, def: 0, per_program: false },
    ParamInfo { min: 0, max: 1, def: 0, per_program: false },
];

fn info(param: i32) -> Option<&'static ParamInfo> {
    if (0..20).contains(&param) {
        return Some(&GLOBAL_PARAMS[param as usize]);
    }
    if (39..39 + 43).contains(&param) {
        return Some(&PROGRAM_PARAMS[(param - 39) as usize]);
    }
    None
}

// step length in beats per Sync index (1/64 … 3/8)
const SYNC_BEATS: [f64; 13] = [
    0.0625,
    1.0 / 12.0,
    0.125,
    1.0 / 6.0,
    0.25,
    1.0 / 3.0,
    0.5,
    2.0 / 3.0,
    1.0,
    0.1875,
    0.375,
    0.75,
    1.5,
];
// input quantize grid in beats (index 2 "1/12" is 0.75 in FL's plugin; kept)
const QUANTIZE_BEATS: [f64; 9] = [0.0, 0.25, 0.75, 0.5, 2.0 / 3.0, 1.0, 2.0, 4.0, 8.0];

fn chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + data.len());
    out.extend_from_slice(tag);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

fn name_bytes(s: &str) -> [u8; 48] {
    let mut out = [0u8; 48];
    let bytes = s.as_bytes();
    let n = bytes.len().min(47);
    out[..n].copy_from_slice(&bytes[..n]);
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The state

/// VFX Sequencer settings (FL's state).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequencerSettings {
    pub version: u32,
    pub engine_version: u32,
    pub fixp: Vec<i8>,  // FL params 0…19
    pub fpgp: Vec<i8>,  // the program-level params that are global (FL param 39 + i)
    pub chains: Vec<Chain>,
    pub programs: Vec<Program>,
    pub extra: Vec<Vec<u8>>, // unknown bank chunks
    pub gui: Vec<u8>,        // record 2 (the editor's combos)
    pub options: Vec<u8>,    // record 3 (absent in FL's default state)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub params: Vec<i8>, // FL param 39 + i (prgp), 42 or 43 bytes
    pub name: [u8; 48],   // NUL-padded Latin-1
    pub lanes: [[i8; 64]; 6],
    pub extra: Vec<Vec<u8>>, // unknown chunks (tag, size, data) kept as they are
}

impl Default for Program {
    fn default() -> Self {
        Self { params: Vec::new(), name: [0; 48], lanes: [[0; 64]; 6], extra: Vec::new() }
    }
}

impl Program {
    pub fn name_text(&self) -> String {
        let mut s = String::new();
        for &c in &self.name {
            if c == 0 {
                break;
            }
            s.push(c as char);
        }
        s
    }

    pub fn set_name(&mut self, n: &str) {
        self.name = name_bytes(n);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    pub head: Vec<u8>, // chnp (meaning unknown)
    pub slots: [i8; 8],
    pub name: [u8; 48],
}

impl Default for Chain {
    fn default() -> Self {
        Self { head: vec![0, 0xff, 0xff, 0xff, 0xff], slots: [-1; 8], name: [0; 48] }
    }
}

impl SequencerSettings {
    // FL's parameter numbers
    pub const MIDI_IN: i32 = 1;
    pub const ARP_MODE: i32 = 5;
    pub const NUM_PROGRAMS: i32 = 7;
    pub const CURRENT_PROGRAM: i32 = 8;
    pub const CHAIN_COUNT: i32 = 10;
    pub const CURRENT_CHAIN: i32 = 11;
    pub const CHAIN_QUANTIZE: i32 = 12;
    pub const PROGRAM_CHANGE: i32 = 15;
    pub const CHAIN_RESTART: i32 = 19;
    pub const STEPS: i32 = 40;
    pub const GATE: i32 = 41;
    pub const SYNC: i32 = 42;
    pub const LATCH: i32 = 43;
    pub const MISSING_KEYS: i32 = 44;
    pub const INPUT_LOW: i32 = 45;
    pub const INPUT_HIGH: i32 = 46;
    pub const OUTPUT_LOW: i32 = 47;
    pub const OUTPUT_HIGH: i32 = 48;
    pub const ORDER: i32 = 49;
    pub const FIXED_KEY: i32 = 50;
    pub const TRANSPOSE_OCTAVES: i32 = 51;
    pub const INPUT_QUANTIZE: i32 = 52;
    pub const TRANSPOSE_SEMITONES: i32 = 53;
    pub const SWING: i32 = 55;
    pub const RESTART_ON: i32 = 56;
    pub const FORCE_KEY: i32 = 57;
    pub const FORCE_SCALE: i32 = 58;
    pub const FORCE_MODE: i32 = 59;
    pub const PAGE_LOCK: i32 = 60;
    pub const PAGE: i32 = 61;
    pub const PATTERN_SHIFT: i32 = 62;
    pub const INPUT_WRAP_LOW: i32 = 63;
    pub const INPUT_WRAP_HIGH: i32 = 64;
    pub const POLY_OCTAVE: i32 = 65;
    pub const POLY_KEYS: i32 = 66;
    pub const MISSING_OCTAVE: i32 = 67;
    pub const GATE_LANE_MODE: i32 = 69;
    pub const RANDOM_VELOCITY: i32 = 70;
    pub const RANDOM_GATE: i32 = 71;
    pub const RANDOM_START: i32 = 72;
    pub const SMART_BEND: i32 = 80;
    pub const PROGRAM_MODE: i32 = 81;
    pub const INPUT_RANGE_MODE: i32 = 16;
    pub const VELOCITY_MODE: i32 = 17;
    pub const SELECTED_LAYER: i32 = 68;

    // lanes
    pub const SCALE_STEP: usize = 0;
    pub const OCTAVE: usize = 1;
    pub const STEP_TYPE: usize = 2;
    pub const KEY_SELECT: usize = 3;
    pub const VELOCITY: usize = 4;
    pub const GATE_STEP: usize = 5;
    pub const LANE_COUNT: usize = 6;

    // step types
    pub const OFF: i8 = 0;
    pub const NORMAL: i8 = 1;
    pub const REST: i8 = 2;
    pub const TIE: i8 = 3;
    pub const CHORD: i8 = 4;
    pub const RANDOM: i8 = 5;

    /// A parameter's value as the plugin uses it (FL's lookup: per program or global); 0 when it does not exist
    pub fn get(&self, param: i32) -> i32 {
        self.get_for(param, self.program() as i32)
    }

    /// As `get`, with `program` as the current one
    pub fn get_for(&self, param: i32, program: i32) -> i32 {
        let at = if self.programs.is_empty() {
            0
        } else {
            program.clamp(0, self.programs.len() as i32 - 1) as usize
        };
        if (0x80..0x200).contains(&param) {
            if self.programs.is_empty() {
                return 0;
            }
            let lane = ((param - 0x80) / 64) as usize;
            let step = ((param - 0x80) % 64) as usize;
            return self.programs[at].lanes[lane][step] as i32;
        }
        let Some(i) = info(param) else {
            return 0;
        };
        if param < 20 {
            return match self.fixp.get(param as usize) {
                Some(&v) => (v as i32).clamp(i.min, i.max),
                None => i.def,
            };
        }
        let k = (param - 39) as usize;
        if i.per_program {
            if self.programs.is_empty() {
                return i.def;
            }
            match self.programs[at].params.get(k) {
                Some(&v) => (v as i32).clamp(i.min, i.max),
                None => i.def,
            }
        } else {
            match self.fpgp.get(k) {
                Some(&v) => (v as i32).clamp(i.min, i.max),
                None => i.def,
            }
        }
    }

    pub fn set(&mut self, param: i32, value: i32) {
        let value = value.clamp(Self::minimum(param), Self::maximum(param));
        if (0x80..0x200).contains(&param) {
            if !self.programs.is_empty() {
                let p = self.program();
                let lane = ((param - 0x80) / 64) as usize;
                let step = ((param - 0x80) % 64) as usize;
                self.programs[p].lanes[lane][step] = value as i8;
            }
            return;
        }
        let Some(i) = info(param) else {
            return;
        };
        fn store(v: &mut Vec<i8>, k: usize, value: i32, def: i32) {
            if v.len() <= k {
                v.resize(k + 1, def as i8);
            }
            v[k] = value as i8;
        }
        if param < 20 {
            store(&mut self.fixp, param as usize, value, i.def);
        } else if i.per_program {
            if !self.programs.is_empty() {
                let p = self.program();
                store(&mut self.programs[p].params, (param - 39) as usize, value, i.def);
            }
        } else {
            store(&mut self.fpgp, (param - 39) as usize, value, i.def);
        }
    }

    pub fn per_program(param: i32) -> bool {
        info(param).is_some_and(|i| i.per_program)
    }

    pub fn minimum(param: i32) -> i32 {
        if (0x80..0x200).contains(&param) {
            const LO: [i32; 6] = [-12, 0, 0, 0, 0, -3];
            return LO[((param - 0x80) / 64) as usize];
        }
        info(param).map_or(0, |i| i.min)
    }

    pub fn maximum(param: i32) -> i32 {
        if (0x80..0x200).contains(&param) {
            const HI: [i32; 6] = [12, 127, 5, 127, 127, 16];
            return HI[((param - 0x80) / 64) as usize];
        }
        info(param).map_or(0, |i| i.max)
    }

    /// The current program 0…
    pub fn program(&self) -> usize {
        let p = self.fixp.get(8).copied().unwrap_or(0) as i32;
        if self.programs.is_empty() {
            0
        } else {
            p.clamp(0, self.programs.len() as i32 - 1) as usize
        }
    }

    pub fn current(&self) -> &Program {
        &self.programs[self.program()]
    }

    pub fn current_mut(&mut self) -> &mut Program {
        let p = self.program();
        &mut self.programs[p]
    }
}

/// Rotates all six lanes of the current program by `delta` steps (FL's Pattern shift)
pub fn shift_pattern(s: &mut SequencerSettings, delta: i32) {
    if s.programs.is_empty() {
        return;
    }
    let steps = s.get(SequencerSettings::STEPS).clamp(1, 64) as usize;
    let p = s.program();
    for lane in &mut s.programs[p].lanes {
        let old = *lane;
        for i in 0..steps {
            let j = ((((i as i32 + delta) % steps as i32) + steps as i32) % steps as i32) as usize;
            lane[j] = old[i];
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// LYNX's own bank (a fresh plugin without FL Studio's factory bank): a few programs written for LYNX

pub fn default_sequencer() -> SequencerSettings {
    let mut s = SequencerSettings {
        version: 2,
        engine_version: 1,
        fixp: vec![17, -1, 0, 0, 0, 1, 0, 120, 2, 3, 8, -1, 5, 1, 0, 0, 0, 0, 0, 0],
        fpgp: vec![
            17, 16, 90, 4, 0, 0, 0, 127, 0, 127, 0, 64, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 127, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 3, 0, 0,
        ],
        chains: Vec::new(),
        programs: Vec::new(),
        extra: Vec::new(),
        gui: vec![0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0],
        options: Vec::new(),
    };
    for c in 0..16 {
        let mut chain = Chain::default();
        chain.name = name_bytes(&format!("Chain {}{}", if c < 9 { "0" } else { "" }, c + 1));
        s.chains.push(chain);
    }
    let mut blank = Program::default();
    blank.params = s.fpgp.clone();
    for v in &mut blank.lanes[SequencerSettings::OCTAVE] {
        *v = 0x08;
    }
    for v in &mut blank.lanes[SequencerSettings::STEP_TYPE] {
        *v = SequencerSettings::NORMAL;
    }
    for v in &mut blank.lanes[SequencerSettings::KEY_SELECT] {
        *v = 0x04;
    }
    for v in &mut blank.lanes[SequencerSettings::VELOCITY] {
        *v = 96;
    }
    blank.set_name("Initial");
    s.programs = vec![blank.clone(); 128];

    fn param(p: &mut Program, fl_param: i32, v: i32) {
        p.params[(fl_param - 39) as usize] = v as i8;
    }
    fn keys(p: &mut Program, slots: &[i32]) {
        // 1…5 = N1…N5, 0 = Fixed, -1 = Root
        for step in 0..64 {
            let k = slots[step % slots.len()];
            p.lanes[SequencerSettings::KEY_SELECT][step] = if k == 0 {
                1
            } else if k < 0 {
                2
            } else {
                (1 << (k + 1)) as i8
            };
        }
    }

    let mut make = |index: usize, name: &str, fill: &mut dyn FnMut(&mut Program)| {
        let mut p = blank.clone();
        p.set_name(name);
        fill(&mut p);
        s.programs[index] = p;
    };
    make(1, "Thru", &mut |p| param(p, SequencerSettings::STEPS, 0));
    make(2, "Up 4 keys", &mut |p| {
        param(p, SequencerSettings::GATE, 50);
        param(p, SequencerSettings::MISSING_KEYS, 3);
        keys(p, &[1, 2, 3, 4]);
    });
    make(3, "Down 4 keys", &mut |p| {
        param(p, SequencerSettings::GATE, 50);
        param(p, SequencerSettings::MISSING_KEYS, 2);
        keys(p, &[4, 3, 2, 1]);
    });
    make(4, "Up and down 3 keys", &mut |p| {
        param(p, SequencerSettings::GATE, 60);
        param(p, SequencerSettings::MISSING_KEYS, 3);
        keys(p, &[1, 2, 3, 2]);
    });
    make(5, "Up 2 octaves", &mut |p| {
        param(p, SequencerSettings::STEPS, 12);
        param(p, SequencerSettings::GATE, 60);
        param(p, SequencerSettings::MISSING_KEYS, 1);
        keys(p, &[1, 2, 3]);
        for i in 3..6 {
            p.lanes[SequencerSettings::OCTAVE][i] = 0x10;
            p.lanes[SequencerSettings::OCTAVE][i + 6] = 0x10;
        }
    });
    make(6, "Chord stabs", &mut |p| {
        param(p, SequencerSettings::GATE, 40);
        const PATTERN: [i32; 16] = [1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 1, 0, 1, 0, 0, 0];
        for i in 0..64 {
            p.lanes[SequencerSettings::STEP_TYPE][i] = if PATTERN[i % 16] != 0 {
                SequencerSettings::CHORD
            } else {
                SequencerSettings::OFF
            };
        }
    });
    make(7, "Gated chords", &mut |p| {
        param(p, SequencerSettings::GATE, 70);
        const PATTERN: [i32; 16] = [1, 1, 0, 1, 1, 0, 1, 1, 1, 0, 1, 1, 0, 1, 0, 1];
        for i in 0..64 {
            p.lanes[SequencerSettings::STEP_TYPE][i] = if PATTERN[i % 16] != 0 {
                SequencerSettings::CHORD
            } else {
                SequencerSettings::OFF
            };
        }
    });
    make(8, "Random notes", &mut |p| {
        param(p, SequencerSettings::GATE, 50);
        for v in &mut p.lanes[SequencerSettings::STEP_TYPE] {
            *v = SequencerSettings::RANDOM;
        }
    });
    make(9, "Octave bass", &mut |p| {
        param(p, SequencerSettings::GATE, 40);
        for i in 0..64 {
            p.lanes[SequencerSettings::OCTAVE][i] = if i % 2 == 0 { 0x08 } else { 0x10 };
            p.lanes[SequencerSettings::VELOCITY][i] = if i % 4 == 0 { 120 } else { 90 };
        }
    });
    make(10, "A minor run", &mut |p| {
        param(p, SequencerSettings::GATE, 70);
        param(p, SequencerSettings::FORCE_KEY, 2 + 9);
        param(p, SequencerSettings::FORCE_SCALE, 3);
        const RUN: [i32; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 6, 5, 4, 3, 2, 1, 0, -1];
        for i in 0..64 {
            p.lanes[SequencerSettings::SCALE_STEP][i] = RUN[i % 16] as i8;
        }
    });
    make(11, "Scale of the chord", &mut |p| {
        param(p, SequencerSettings::GATE, 70);
        param(p, SequencerSettings::FORCE_KEY, 1);
        param(p, SequencerSettings::FORCE_SCALE, 1);
        keys(p, &[-1]);
        const RUN: [i32; 16] = [0, 2, 4, 7, 4, 2, 0, -1, 0, 2, 4, 5, 7, 5, 4, 2];
        for i in 0..64 {
            p.lanes[SequencerSettings::SCALE_STEP][i] = RUN[i % 16] as i8;
        }
    });
    make(12, "Accents", &mut |p| {
        param(p, SequencerSettings::GATE, 55);
        param(p, SequencerSettings::MISSING_KEYS, 1);
        keys(p, &[1, 2, 3, 4]);
        const VEL: [i32; 4] = [127, 64, 96, 64];
        for i in 0..64 {
            p.lanes[SequencerSettings::VELOCITY][i] = VEL[i % 4] as i8;
        }
    });
    make(13, "Legato ties", &mut |p| {
        param(p, SequencerSettings::GATE, 90);
        param(p, SequencerSettings::MISSING_KEYS, 1);
        keys(p, &[1, 2, 3, 2]);
        for i in 0..64 {
            if i % 4 == 1 {
                p.lanes[SequencerSettings::STEP_TYPE][i] = SequencerSettings::TIE;
            } else if i % 8 == 7 {
                p.lanes[SequencerSettings::STEP_TYPE][i] = SequencerSettings::REST;
            }
        }
    });
    make(14, "Triplets up", &mut |p| {
        param(p, SequencerSettings::STEPS, 12);
        param(p, SequencerSettings::SYNC, 5);
        param(p, SequencerSettings::GATE, 60);
        param(p, SequencerSettings::MISSING_KEYS, 1);
        keys(p, &[1, 2, 3]);
    });
    make(15, "Swing eighths", &mut |p| {
        param(p, SequencerSettings::STEPS, 8);
        param(p, SequencerSettings::SYNC, 6);
        param(p, SequencerSettings::GATE, 50);
        param(p, SequencerSettings::SWING, 30);
        param(p, SequencerSettings::MISSING_KEYS, 1);
        keys(p, &[1, 3, 2, 3]);
    });
    s
}

// ---------------------------------------------------------------------------------------------------------------
// FL's state

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    failed: bool,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, failed: false }
    }

    fn u32(&mut self) -> u32 {
        if self.failed || self.pos + 4 > self.data.len() {
            self.failed = true;
            return 0;
        }
        let v = u32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        v
    }

    fn u64(&mut self) -> u64 {
        if self.failed || self.pos + 8 > self.data.len() {
            self.failed = true;
            return 0;
        }
        let v = u64::from_le_bytes(self.data[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        v
    }

    fn left(&self) -> usize {
        if self.failed {
            0
        } else {
            self.data.len() - self.pos
        }
    }
}

fn walk_chunks(
    data: &[u8],
    from: usize,
    to: usize,
    on_chunk: &mut dyn FnMut(&[u8], &[u8]),
) -> bool {
    let mut p = from;
    while p + 8 <= to {
        let n = u32::from_le_bytes(data[p + 4..p + 8].try_into().unwrap()) as usize;
        if n > to - p - 8 {
            return false;
        }
        on_chunk(&data[p..p + 4], &data[p + 8..p + 8 + n]);
        p += 8 + n;
    }
    p == to
}

pub fn parse_sequencer(fl: &[u8]) -> Option<SequencerSettings> {
    let mut r = Reader::new(fl);
    let mut s = SequencerSettings {
        version: r.u32(),
        engine_version: 1,
        fixp: Vec::new(),
        fpgp: Vec::new(),
        chains: Vec::new(),
        programs: Vec::new(),
        extra: Vec::new(),
        gui: vec![0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0],
        options: Vec::new(),
    };
    if r.failed || s.version != 2 {
        return None;
    }
    s.gui.clear();
    let mut bank = false;
    while r.left() >= 12 {
        let id = r.u32();
        let size = r.u64() as usize;
        if r.failed || size > r.left() {
            return None;
        }
        let data = &fl[r.pos..r.pos + size];
        r.pos += size;
        match id {
            2 => s.gui = data.to_vec(),
            3 => s.options = data.to_vec(),
            1 => {
                let mut e = Reader::new(data);
                s.engine_version = e.u32();
                if e.left() < 8 {
                    return None;
                }
                let tag = &data[e.pos..e.pos + 4];
                e.pos += 4;
                let bank_size = e.u32() as usize;
                if e.failed || tag != b"bbnk" || bank_size > e.left() {
                    return None;
                }
                let mut ok = true;
                let walked = walk_chunks(data, e.pos, e.pos + bank_size, &mut |head, body| {
                    match head {
                        b"fixp" => s.fixp = body.iter().map(|&b| b as i8).collect(),
                        b"fpgp" => s.fpgp = body.iter().map(|&b| b as i8).collect(),
                        b"chnp" => {
                            s.chains.push(Chain::default());
                            s.chains.last_mut().unwrap().head = body.to_vec();
                        }
                        b"chns" => {
                            if let Some(c) = s.chains.last_mut() {
                                let n = body.len().min(8);
                                for (dst, src) in c.slots.iter_mut().zip(body[..n].iter()) {
                                    *dst = *src as i8;
                                }
                            }
                        }
                        b"chnn" => {
                            if let Some(c) = s.chains.last_mut() {
                                let n = body.len().min(48);
                                c.name[..n].copy_from_slice(&body[..n]);
                            }
                        }
                        b"prog" => {
                            let mut p = Program::default();
                            let from = body.as_ptr() as usize - data.as_ptr() as usize;
                            let inner = walk_chunks(data, from, from + body.len(), &mut |h, b| {
                                if h == b"prgp" {
                                    p.params = b.iter().map(|&x| x as i8).collect();
                                } else if h == b"pgnm" {
                                    let n = b.len().min(48);
                                    p.name[..n].copy_from_slice(&b[..n]);
                                } else if h[..3] == *b"stp" && (b'0'..=b'5').contains(&h[3]) && b.len() == 64 {
                                    let lane = (h[3] - b'0') as usize;
                                    for (dst, src) in p.lanes[lane].iter_mut().zip(b.iter()) {
                                        *dst = *src as i8;
                                    }
                                } else {
                                    let mut x = h.to_vec();
                                    x.extend_from_slice(b);
                                    p.extra.push(x);
                                }
                            });
                            ok = ok && inner;
                            s.programs.push(p);
                        }
                        _ => {
                            let mut x = head.to_vec();
                            x.extend_from_slice(body);
                            s.extra.push(x);
                        }
                    }
                });
                if !walked {
                    ok = false;
                }
                if !ok {
                    return None;
                }
                bank = true;
            }
            _ => {}
        }
    }
    if !bank || s.programs.is_empty() || s.fixp.len() < 20 {
        return None;
    }
    Some(s)
}

pub fn write_sequencer(s: &SequencerSettings) -> Vec<u8> {
    let mut bank = Vec::new();
    let fixp: Vec<u8> = s.fixp.iter().map(|&v| v as u8).collect();
    let fpgp: Vec<u8> = s.fpgp.iter().map(|&v| v as u8).collect();
    bank.extend_from_slice(&chunk(b"fixp", &fixp));
    bank.extend_from_slice(&chunk(b"fpgp", &fpgp));
    for c in &s.chains {
        bank.extend_from_slice(&chunk(b"chnp", &c.head));
        let slots: Vec<u8> = c.slots.iter().map(|&v| v as u8).collect();
        bank.extend_from_slice(&chunk(b"chns", &slots));
        bank.extend_from_slice(&chunk(b"chnn", &c.name));
    }
    for p in &s.programs {
        let mut prog = Vec::new();
        let params: Vec<u8> = p.params.iter().map(|&v| v as u8).collect();
        prog.extend_from_slice(&chunk(b"prgp", &params));
        prog.extend_from_slice(&chunk(b"pgnm", &p.name));
        for (l, lane) in p.lanes.iter().enumerate() {
            let tag = [b's', b't', b'p', b'0' + l as u8];
            let bytes: Vec<u8> = lane.iter().map(|&v| v as u8).collect();
            prog.extend_from_slice(&chunk(&tag, &bytes));
        }
        for x in &p.extra {
            prog.extend_from_slice(x);
        }
        bank.extend_from_slice(&chunk(b"prog", &prog));
    }
    for x in &s.extra {
        bank.extend_from_slice(x);
    }

    let mut engine = Vec::new();
    engine.extend_from_slice(&s.engine_version.to_le_bytes());
    engine.extend_from_slice(&chunk(b"bbnk", &bank));

    let mut out = Vec::new();
    out.extend_from_slice(&s.version.to_le_bytes());
    let mut record = |id: u32, data: &[u8]| {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(data);
    };
    record(1, &engine);
    if !s.gui.is_empty() {
        record(2, &s.gui);
    }
    if !s.options.is_empty() {
        record(3, &s.options);
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The engine

#[derive(Clone, Copy)]
struct Chord {
    mask: u16,
    inversion: bool,
    root_offset: i32,
    score: i32,
    completion: [i32; 2],
    scale: [i8; 7],
    scale_count: i32,
}

const fn m(intervals: &[i32]) -> u16 {
    let mut v = 0u16;
    let mut i = 0;
    while i < intervals.len() {
        v |= 1u16 << intervals[i] as u32;
        i += 1;
    }
    v
}

// chord masks, whether found on a note that is not the lowest, root offset, score, completion notes (order
// "chord normalized"), and the scale each one implies (Force scale "detect")
const CHORDS: [Chord; 38] = [
    Chord { mask: m(&[0, 7]), inversion: false, root_offset: 0, score: 20, completion: [0, 0], scale: [0, 0, 0, 0, 7, 7, 7], scale_count: 7 },
    Chord { mask: m(&[0, 5]), inversion: false, root_offset: 0, score: 20, completion: [0, 0], scale: [0, 0, 0, 5, 5, 5, 5], scale_count: 7 },
    Chord { mask: m(&[0, 4]), inversion: false, root_offset: 0, score: 20, completion: [7, 0], scale: [0, 2, 4, 5, 7, 7, 9], scale_count: 7 },
    Chord { mask: m(&[0, 3]), inversion: false, root_offset: 0, score: 20, completion: [7, 0], scale: [0, 2, 3, 5, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 4, 7]), inversion: true, root_offset: 0, score: 30, completion: [0, 0], scale: [0, 2, 4, 5, 7, 7, 9], scale_count: 7 },
    Chord { mask: m(&[0, 3, 7]), inversion: true, root_offset: 0, score: 30, completion: [0, 0], scale: [0, 2, 3, 5, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 5, 7]), inversion: false, root_offset: 0, score: 30, completion: [0, 0], scale: [0, 5, 5, 5, 7, 7, 7], scale_count: 7 },
    Chord { mask: m(&[0, 2, 7]), inversion: false, root_offset: 0, score: 30, completion: [0, 0], scale: [0, 2, 2, 2, 7, 7, 7], scale_count: 7 },
    Chord { mask: m(&[0, 3, 6]), inversion: true, root_offset: 0, score: 30, completion: [0, 0], scale: [0, 2, 3, 5, 6, 6, 6], scale_count: 7 },
    Chord { mask: m(&[0, 4, 6]), inversion: true, root_offset: 0, score: 30, completion: [0, 0], scale: [0, 2, 4, 6, 7, 7, 7], scale_count: 7 },
    Chord { mask: m(&[0, 4, 8]), inversion: false, root_offset: 0, score: 30, completion: [0, 0], scale: [0, 2, 5, 8, 9, 9, 11], scale_count: 7 },
    Chord { mask: m(&[0, 2, 4]), inversion: true, root_offset: 0, score: 30, completion: [7, 0], scale: [0, 2, 2, 4, 4, 7, 7], scale_count: 7 },
    Chord { mask: m(&[0, 2, 3]), inversion: true, root_offset: 0, score: 30, completion: [0, 0], scale: [0, 2, 2, 3, 3, 5, 7], scale_count: 7 },
    Chord { mask: m(&[0, 4, 11]), inversion: true, root_offset: 0, score: 30, completion: [7, 0], scale: [0, 2, 4, 5, 7, 9, 11], scale_count: 7 },
    Chord { mask: m(&[0, 3, 10]), inversion: true, root_offset: 0, score: 30, completion: [7, 0], scale: [0, 2, 3, 5, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 4, 10]), inversion: true, root_offset: 0, score: 30, completion: [7, 0], scale: [0, 2, 4, 5, 7, 9, 10], scale_count: 7 },
    Chord { mask: m(&[0, 4, 7, 11]), inversion: true, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 4, 5, 7, 9, 11], scale_count: 7 },
    Chord { mask: m(&[0, 4, 7, 9]), inversion: false, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 4, 5, 7, 9, 11], scale_count: 7 },
    Chord { mask: m(&[0, 4, 7, 10]), inversion: true, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 4, 5, 7, 9, 10], scale_count: 7 },
    Chord { mask: m(&[0, 2, 4, 7]), inversion: true, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 4, 5, 7, 9, 11], scale_count: 7 },
    Chord { mask: m(&[0, 2, 3, 7]), inversion: true, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 3, 5, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 5, 7, 10]), inversion: false, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 0, 5, 5, 7, 7, 10], scale_count: 7 },
    Chord { mask: m(&[0, 2, 7, 10]), inversion: false, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 5, 5, 7, 7, 10], scale_count: 7 },
    Chord { mask: m(&[0, 2, 4, 9]), inversion: false, root_offset: 2, score: 40, completion: [0, 0], scale: [0, 2, 5, 5, 7, 7, 10], scale_count: 7 },
    Chord { mask: m(&[0, 4, 5, 11]), inversion: false, root_offset: 0, score: 40, completion: [7, 9], scale: [0, 2, 4, 5, 7, 9, 11], scale_count: 7 },
    Chord { mask: m(&[0, 2, 3, 10]), inversion: true, root_offset: 0, score: 40, completion: [7, 0], scale: [0, 2, 3, 5, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 3, 7, 9]), inversion: true, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 3, 5, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 3, 7, 10]), inversion: true, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 3, 5, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 3, 7, 11]), inversion: true, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 3, 5, 7, 8, 11], scale_count: 7 },
    Chord { mask: m(&[0, 3, 6, 7]), inversion: true, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 3, 6, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 3, 6, 9]), inversion: false, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 3, 6, 7, 10, 0], scale_count: 6 },
    Chord { mask: m(&[0, 4, 6, 9]), inversion: false, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 4, 5, 6, 9, 0], scale_count: 6 },
    Chord { mask: m(&[0, 4, 8, 9]), inversion: false, root_offset: 0, score: 40, completion: [0, 0], scale: [0, 2, 4, 5, 7, 9, 0], scale_count: 6 },
    Chord { mask: m(&[0, 2, 4, 7, 11]), inversion: true, root_offset: 0, score: 50, completion: [0, 0], scale: [0, 2, 4, 5, 7, 9, 11], scale_count: 7 },
    Chord { mask: m(&[0, 4, 5, 7, 11]), inversion: true, root_offset: 0, score: 50, completion: [0, 0], scale: [0, 2, 4, 5, 7, 9, 11], scale_count: 7 },
    Chord { mask: m(&[0, 2, 3, 7, 10]), inversion: true, root_offset: 0, score: 50, completion: [0, 0], scale: [0, 2, 3, 5, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 3, 5, 7, 10]), inversion: true, root_offset: 0, score: 50, completion: [0, 0], scale: [0, 2, 3, 5, 7, 8, 10], scale_count: 7 },
    Chord { mask: m(&[0, 4, 5, 7, 9, 11]), inversion: true, root_offset: 0, score: 60, completion: [0, 0], scale: [0, 2, 4, 5, 7, 9, 11], scale_count: 7 },
];

struct Scale {
    degrees: [i8; 7],
    count: i32,
}

impl Clone for Scale {
    fn clone(&self) -> Self {
        Self { degrees: self.degrees, count: self.count }
    }
}

// Force scale 2…14
const SCALES: [Scale; 13] = [
    Scale { degrees: [0, 2, 4, 5, 7, 9, 11], count: 7 },
    Scale { degrees: [0, 2, 3, 5, 7, 8, 10], count: 7 },
    Scale { degrees: [0, 2, 3, 5, 7, 8, 11], count: 7 },
    Scale { degrees: [0, 2, 3, 5, 7, 9, 11], count: 7 },
    Scale { degrees: [0, 2, 4, 7, 9, 0, 0], count: 5 },
    Scale { degrees: [0, 3, 5, 7, 10, 0, 0], count: 5 },
    Scale { degrees: [0, 2, 5, 7, 10, 0, 0], count: 5 },
    Scale { degrees: [0, 3, 5, 6, 7, 10, 0], count: 6 },
    Scale { degrees: [0, 2, 3, 5, 7, 9, 10], count: 7 },
    Scale { degrees: [0, 1, 3, 5, 7, 8, 10], count: 7 },
    Scale { degrees: [0, 2, 4, 6, 7, 9, 11], count: 7 },
    Scale { degrees: [0, 2, 4, 5, 7, 9, 10], count: 7 },
    Scale { degrees: [0, 1, 3, 5, 6, 8, 10], count: 7 },
];

// The current program with every value resolved (built on the UI thread)
#[derive(Clone)]
struct Runtime {
    midi_in: i32,
    arp_mode: i32,
    steps: i32,
    gate: i32,
    sync: i32,
    latch: i32,
    missing: i32,
    in_low: i32,
    in_high: i32,
    out_low: i32,
    out_high: i32,
    order: i32,
    fixed_key: i32,
    transpose_octaves: i32,
    input_quantize: i32,
    transpose_semitones: i32,
    swing: i32,
    restart_on: i32,
    force_key: i32,
    force_scale: i32,
    force_mode: i32,
    page_lock: i32,
    page: i32,
    wrap_low: i32,
    wrap_high: i32,
    poly_octave: i32,
    poly_keys: i32,
    missing_octave: i32,
    gate_lane_mode: i32,
    random_velocity: i32,
    random_gate: i32,
    random_start: i32,
    smart_bend: i32,
    program_mode: i32,
    input_range_mode: i32,
    velocity_mode: i32,
    lanes: [[i8; 64]; 6],
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            midi_in: -1,
            arp_mode: 1,
            steps: 16,
            gate: 90,
            sync: 4,
            latch: 0,
            missing: 0,
            in_low: 0,
            in_high: 127,
            out_low: 0,
            out_high: 127,
            order: 0,
            fixed_key: 64,
            transpose_octaves: 0,
            input_quantize: 1,
            transpose_semitones: 0,
            swing: 0,
            restart_on: 0,
            force_key: 0,
            force_scale: 0,
            force_mode: 0,
            page_lock: 0,
            page: 0,
            wrap_low: 0,
            wrap_high: 127,
            poly_octave: 0,
            poly_keys: 0,
            missing_octave: 0,
            gate_lane_mode: 0,
            random_velocity: 0,
            random_gate: 0,
            random_start: 0,
            smart_bend: 0,
            program_mode: 0,
            input_range_mode: 0,
            velocity_mode: 0,
            lanes: [[0; 64]; 6],
        }
    }
}

fn resolve(s: &SequencerSettings, program: i32) -> Runtime {
    let g = |p: i32| s.get_for(p, program);
    let mut r = Runtime {
        midi_in: g(SequencerSettings::MIDI_IN),
        arp_mode: g(SequencerSettings::ARP_MODE),
        steps: g(SequencerSettings::STEPS),
        gate: g(SequencerSettings::GATE),
        sync: g(SequencerSettings::SYNC),
        latch: g(SequencerSettings::LATCH),
        missing: g(SequencerSettings::MISSING_KEYS),
        in_low: g(SequencerSettings::INPUT_LOW),
        in_high: g(SequencerSettings::INPUT_HIGH),
        out_low: g(SequencerSettings::OUTPUT_LOW),
        out_high: g(SequencerSettings::OUTPUT_HIGH),
        order: g(SequencerSettings::ORDER),
        fixed_key: g(SequencerSettings::FIXED_KEY),
        transpose_octaves: g(SequencerSettings::TRANSPOSE_OCTAVES),
        input_quantize: g(SequencerSettings::INPUT_QUANTIZE),
        transpose_semitones: g(SequencerSettings::TRANSPOSE_SEMITONES),
        swing: g(SequencerSettings::SWING),
        restart_on: g(SequencerSettings::RESTART_ON),
        force_key: g(SequencerSettings::FORCE_KEY),
        force_scale: g(SequencerSettings::FORCE_SCALE),
        force_mode: g(SequencerSettings::FORCE_MODE),
        page_lock: g(SequencerSettings::PAGE_LOCK),
        page: g(SequencerSettings::PAGE),
        wrap_low: g(SequencerSettings::INPUT_WRAP_LOW),
        wrap_high: g(SequencerSettings::INPUT_WRAP_HIGH),
        poly_octave: g(SequencerSettings::POLY_OCTAVE),
        poly_keys: g(SequencerSettings::POLY_KEYS),
        missing_octave: g(SequencerSettings::MISSING_OCTAVE),
        gate_lane_mode: g(SequencerSettings::GATE_LANE_MODE),
        random_velocity: g(SequencerSettings::RANDOM_VELOCITY),
        random_gate: g(SequencerSettings::RANDOM_GATE),
        random_start: g(SequencerSettings::RANDOM_START),
        smart_bend: g(SequencerSettings::SMART_BEND),
        program_mode: g(SequencerSettings::PROGRAM_MODE),
        input_range_mode: g(SequencerSettings::INPUT_RANGE_MODE),
        velocity_mode: g(SequencerSettings::VELOCITY_MODE),
        ..Runtime::default()
    };
    if !s.programs.is_empty() {
        let p = program.clamp(0, s.programs.len() as i32 - 1) as usize;
        r.lanes = s.programs[p].lanes;
    }
    r
}

// The whole bank resolved: program changes and chains switch the sequence on the audio thread
struct Bank {
    programs: Vec<Runtime>, // [program] (never empty)
    current: i32,          // the state's CurProgram
    chain: i32,            // Cur_Chain (−1: none)
    chain_quantize: i32,   // when a chain change takes effect (Input quantize's list)
    chain_restart: i32,    // a chain change restarts the chain's clock
    program_change: i32,   // incoming program changes: 0 ignored, 1 select the sequence, 2 passed on
    max_program: i32,
    chains: [[i32; 8]; 16], // [chain][slot] the program (−1 empty)
}

fn resolve_bank(s: &SequencerSettings) -> Bank {
    let count = 1.max(s.programs.len() as i32);
    let mut b = Bank {
        programs: Vec::with_capacity(count as usize),
        current: 0,
        chain: 0,
        chain_quantize: 5,
        chain_restart: 0,
        program_change: 0,
        max_program: 127,
        chains: [[-1; 8]; 16],
    };
    for p in 0..count {
        b.programs.push(resolve(s, p));
    }
    b.current = s.program() as i32;
    b.chain = s.get(SequencerSettings::CURRENT_CHAIN);
    b.chain_quantize = s.get(SequencerSettings::CHAIN_QUANTIZE);
    b.chain_restart = s.get(SequencerSettings::CHAIN_RESTART);
    b.program_change = s.get(SequencerSettings::PROGRAM_CHANGE);
    // FL clamps a program change to NumPrograms + 7 [DECOMP FUN_180010e00]
    b.max_program = (count - 1).min(s.get(SequencerSettings::NUM_PROGRAMS) + 7);
    for c in 0..s.chains.len().min(b.chains.len()) {
        for k in 0..8 {
            let slot = s.chains[c].slots[k] as i32;
            b.chains[c][k] = if slot >= 0 && slot < count { slot } else { -1 };
        }
    }
    if b.chain >= s.chains.len() as i32 {
        b.chain = -1;
    }
    b
}

// FL's "MIDI velocity" here is the voice volume × 100 (velocity 100/128 = 100)
fn midi_velocity(velocity: f32) -> i32 {
    let volume = (11.0f64.powf(1.28 * velocity as f64) - 1.0) / 10.0;
    (volume * 100.0 + 1e-9).clamp(0.0, 127.0) as i32
}

fn voice_velocity(midi: i32) -> f32 {
    let volume = midi.max(0) as f64 / 100.0;
    ((10.0 * volume + 1.0).ln() / 11.0f64.ln() / 1.28).clamp(0.0, 1.0) as f32
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    Arp,
    Thru,
}

#[derive(Clone, Copy, Default)]
struct Key {
    note: i32,
    velocity: i32,
    order: i32,
}

#[derive(Clone, Copy, Default)]
struct Sounding {
    note: i32,
    velocity: i32,
    id: i32,
    start_delay: f64,
    gate: f64,
    started: bool,
}

#[derive(Clone, Copy, Default)]
struct Thru {
    input: i32,
    id: i32,
    note: i32,
}

pub struct Sequencer {
    bank: Bank,
    pending: Option<Bank>,
    prog: i32,
    chain: i32,
    pending_chain: i32,
    state_program: i32,
    state_chain: i32,
    smart_bend: i32,
    pending_program: i32,
    chain_switch: bool,
    cut_but_first: bool,
    chain_start: f64,
    last_chain_rel: f64,
    block_bpm: f64,
    held: [Key; 16],
    arp: [Key; 16],
    keys: [Key; 16],
    held_count: i32,
    arp_count: i32,
    key_count: i32,
    real_keys: i32,
    filled: i32,
    chord_index: i32,
    root: i32,
    sounding: [Sounding; 16],
    sounding_count: i32,
    thru: [Thru; 64],
    thru_count: i32,
    next_id: i32,
    last_step: i32,
    last_arp_mode: i32,
    last_random: i32,
    random_repeats: i32,
    last_cell: i64,
    tail_samples: i64,
    keys_dirty: bool,
    regenerate: bool,
    was_playing: bool,
    anchored: bool,
    anchored_by_key: bool,
    free_run: i32,
    free_beats: f64,
    restart_offset: f64,
    last_song_beats: f64,
    step_samples: f64,
    sample_rate: f64,
    seed: u32,
    arrivals: i32,
    detected_scale: Scale,
    monitor: Monitor,
}

impl Sequencer {
    pub fn new(s: &SequencerSettings) -> Self {
        let bank = resolve_bank(s);
        let prog = bank.current.clamp(0, bank.programs.len() as i32 - 1);
        let chain = bank.chain;
        let smart_bend = bank.programs[prog as usize].smart_bend;
        Self {
            bank,
            pending: None,
            prog,
            chain,
            pending_chain: -1,
            state_program: prog,
            state_chain: chain,
            smart_bend,
            pending_program: -1,
            chain_switch: false,
            cut_but_first: false,
            chain_start: 0.0,
            last_chain_rel: -1.0,
            block_bpm: 140.0,
            held: [Key::default(); 16],
            arp: [Key::default(); 16],
            keys: [Key::default(); 16],
            held_count: 0,
            arp_count: 0,
            key_count: 0,
            real_keys: 0,
            filled: 0,
            chord_index: -1,
            root: 60,
            sounding: [Sounding::default(); 16],
            sounding_count: 0,
            thru: [Thru::default(); 64],
            thru_count: 0,
            next_id: 1,
            last_step: -1,
            last_arp_mode: -1,
            last_random: -1,
            random_repeats: 0,
            last_cell: -1,
            tail_samples: 0,
            keys_dirty: false,
            regenerate: false,
            was_playing: false,
            anchored: false,
            anchored_by_key: false,
            free_run: 0,
            free_beats: 0.0,
            restart_offset: 0.0,
            last_song_beats: 0.0,
            step_samples: 1.0,
            sample_rate: 44100.0,
            seed: 0x2545f491,
            arrivals: 0,
            detected_scale: Scale { degrees: [0; 7], count: 0 },
            monitor: Monitor::default(),
        }
    }

    fn current(&self) -> &Runtime {
        &self.bank.programs[self.prog as usize]
    }

    // another sequence plays from here (a program change, a chain's next slot)
    fn select_program(&mut self, program: i32, offset: i32, out: &mut EventList) {
        let program = program.clamp(0, self.bank.programs.len() as i32 - 1);
        if program == self.prog {
            return;
        }
        let before = self.mode(&self.current().clone());
        self.prog = program;
        let r = self.current().clone();
        self.step_samples = self.sample_rate * 60.0 / self.block_bpm * SYNC_BEATS[r.sync.clamp(0, 12) as usize];
        self.keys_dirty = self.arp_count > 0;
        if self.mode(&r) != before || r.steps < 2 {
            // [DECOMP FUN_180010e00: a thru program kills and restarts]
            self.mode_changed(offset, out);
        }
    }

    fn on_program(&mut self, program: i32, offset: i32, out: &mut EventList) {
        if self.bank.program_change == 1 {
            let p = program.clamp(0, self.bank.max_program);
            self.select_program(p, offset, out);
        } else if self.bank.program_change == 2 {
            out.add(program_event(program, offset));
        }
    }

    // FL's chains: the chain's slots play one after the other, each for its program's steps × step length; the
    // position in the chain picks the slot (and so the program), and the steps count from the slot's start. A chain
    // picked while playing takes over on the chain quantize grid. Returns the position for the steps.
    fn chain_position(&mut self, rel: f64, offset: i32, out: &mut EventList) -> f64 {
        if self.chain_switch {
            let grid = QUANTIZE_BEATS[self.bank.chain_quantize.clamp(0, 8) as usize];
            if grid <= 0.0
                || self.last_chain_rel < 0.0
                || (rel / grid + 1e-9).floor() != (self.last_chain_rel / grid + 1e-9).floor()
            {
                self.chain = self.pending_chain;
                self.chain_switch = false;
                if self.bank.chain_restart != 0 {
                    self.chain_start = if grid > 0.0 { (rel / grid).round() * grid } else { rel };
                }
            }
        }
        self.last_chain_rel = rel;
        if self.chain < 0 || self.chain >= self.bank.chains.len() as i32 {
            return rel;
        }
        let slots = self.bank.chains[self.chain as usize];
        let length = |r: &Runtime| r.steps.max(0) as f64 * SYNC_BEATS[r.sync.clamp(0, 12) as usize];
        let mut total = 0.0;
        for p in slots {
            if p >= 0 {
                total += length(&self.bank.programs[p as usize]);
            }
        }
        if total <= 0.0 {
            return rel;
        }
        let at = (rel - self.chain_start).max(0.0);
        let cycles = (at / total + 1e-9).floor();
        let within = at - cycles * total;
        let mut start = 0.0;
        for p in slots {
            if p < 0 {
                continue;
            }
            let end = start + length(&self.bank.programs[p as usize]);
            if within < end - 1e-9 {
                self.select_program(p, offset, out);
                return (within - start).max(0.0);
            }
            start = end;
        }
        rel
    }

    fn mode(&self, r: &Runtime) -> Mode {
        match r.arp_mode {
            0 => Mode::Off,
            2 => Mode::Thru,
            3..=6 => {
                let threshold = if r.arp_mode <= 4 { 2 } else { 3 };
                if self.held_count >= threshold {
                    return if r.steps < 2 { Mode::Thru } else { Mode::Arp };
                }
                if r.arp_mode == 4 || r.arp_mode == 6 {
                    Mode::Thru
                } else {
                    Mode::Off
                }
            }
            _ => {
                if r.steps < 2 {
                    Mode::Thru
                } else {
                    Mode::Arp
                }
            }
        }
    }

    fn quantize_up(&self, beats: f64, r: &Runtime) -> f64 {
        let grid = QUANTIZE_BEATS[r.input_quantize.clamp(0, 8) as usize];
        if grid > 0.0 {
            (beats / grid - 1e-9).ceil() * grid
        } else {
            beats
        }
    }

    fn step_index(&self, rel: f64, r: &Runtime) -> i32 {
        let steps = r.steps.max(1);
        let step_beats = SYNC_BEATS[r.sync.clamp(0, 12) as usize];
        let per_beat = 1.0 / step_beats;
        let mut x = rel * per_beat;
        if r.sync > 7 {
            // (FL's plugin wraps the long syncs this way)
            let span = (steps as f64 * per_beat).floor() * per_beat;
            if span > 0.0 {
                x = x % span;
            }
        }
        if r.swing != 0 {
            let k = (x / 2.0).floor();
            let f = x - 2.0 * k;
            let threshold = if r.swing >= 0 { 1.0 } else { 0.0 }; // (FL: (s + 100) div 100)
            if f >= threshold {
                x = 2.0 * k + 2.0 - (100.0 / (100.0 - r.swing as f64)) * (2.0 - f);
            } else {
                x = 2.0 * k + (100.0 / (100.0 + r.swing as f64)) * f;
            }
        }
        let step = (x + 1e-9).floor() as i64;
        if r.page_lock != 0 {
            return (steps - 1).min(r.page * 16 + (step % 16) as i32);
        }
        (step % steps as i64) as i32
    }

    // --- input ------------------------------------------------------------------------------------------------

    fn input(&mut self, e: &Event, offset: i32, song_beats: f64, playing: bool, r: &Runtime, out: &mut EventList) {
        let key = e.voice.key.clamp(0, 127);
        if e.typ == EventType::Off {
            let mut i = 0;
            while i < self.thru_count as usize {
                if self.thru[i].input == e.id {
                    let t = self.thru[i];
                    self.off(t.id, t.note, offset, out);
                    self.thru_count -= 1;
                    self.thru[i] = self.thru[self.thru_count as usize];
                    break;
                }
                i += 1;
            }
            let before = self.mode(r);
            remove_key(&mut self.held, &mut self.held_count, key);
            if r.latch == 0 {
                remove_key(&mut self.arp, &mut self.arp_count, key);
                self.keys_dirty = true;
            }
            if self.mode(r) != before {
                self.mode_changed(offset, out);
            }
            if self.held_count == 0 && self.arp_count == 0 {
                self.anchored_by_key = false;
                if !playing && self.free_run == 1 {
                    if r.restart_on == 1 {
                        self.free_run = 0;
                        self.free_beats = 0.0;
                        self.last_step = -1;
                    } else {
                        self.free_run = 2;
                        self.tail_samples = self.sample_rate as i64;
                    }
                }
                self.key_count = 0;
                if r.restart_on == 1 || r.restart_on == 2 {
                    self.last_step = -1;
                }
            }
            return;
        }
        if e.typ != EventType::On {
            return;
        }
        let in_range = key >= r.in_low && key <= r.in_high;
        let velocity = midi_velocity(e.voice.velocity);
        if !in_range && r.input_range_mode == 0 {
            return;
        }
        if !in_range || r.arp_mode == 2 {
            if r.arp_mode != 0 {
                self.thru_note(e, key, offset, r, out);
            }
            return;
        }
        let before = self.mode(r);
        if r.latch != 0 && self.held_count == 0 {
            // (a new chord replaces the latched one)
            self.arp_count = 0;
        }
        let was_empty = self.arp_count == 0;
        self.add_key(KeyLane::Held, key, velocity);
        self.add_key(KeyLane::Arp, key, velocity);
        self.keys_dirty = true;
        let now = self.mode(r);
        if now != before {
            self.mode_changed(offset, out);
        }
        if now == Mode::Thru {
            self.thru_note(e, key, offset, r, out);
            return;
        }
        if now != Mode::Arp {
            return;
        }
        if !playing {
            if self.free_run != 2 {
                self.free_beats = 0.0;
                self.last_step = -1;
            }
            self.free_run = 1;
        } else if was_empty && (r.restart_on == 1 || (r.restart_on == 2 && !self.anchored)) {
            self.restart_offset = self.quantize_up(song_beats, r);
            self.anchored = true;
            self.anchored_by_key = true;
            self.last_step = -1;
        }
        if was_empty {
            self.build_keys(r);
            self.keys_dirty = false;
            self.regenerate = true;
        }
    }

    fn add_key(&mut self, lane: KeyLane, note: i32, velocity: i32) {
        let (list, count) = match lane {
            KeyLane::Held => (&mut self.held, &mut self.held_count),
            KeyLane::Arp => (&mut self.arp, &mut self.arp_count),
        };
        remove_key(list, count, note);
        if *count >= 16 {
            return;
        }
        self.arrivals += 1;
        list[*count as usize] = Key { note, velocity, order: self.arrivals };
        *count += 1;
    }

    fn mode_changed(&mut self, offset: i32, out: &mut EventList) {
        self.kill_all(offset, out);
        self.last_step = -1;
        self.regenerate = true;
    }

    fn thru_note(&mut self, e: &Event, key: i32, offset: i32, r: &Runtime, out: &mut EventList) {
        if self.thru_count >= self.thru.len() as i32 {
            return;
        }
        let note = self.pitch(key, 0, false, r);
        let v = Voice { key: note, velocity: e.voice.velocity, ..Voice::default() };
        let id = self.new_id();
        out.add(on_event(offset, id, &v));
        self.thru[self.thru_count as usize] = Thru { input: e.id, id, note };
        self.thru_count += 1;
    }

    // --- the key list (FL: rebuilt on the input-quantize grid) -------------------------------------------------

    fn build_keys(&mut self, r: &Runtime) {
        // pitch-sorted copy for chord detection
        let mut sorted = self.arp;
        let n = self.arp_count;
        for i in 1..n {
            let k = sorted[i as usize];
            let mut j = i;
            while j > 0 && sorted[(j - 1) as usize].note > k.note {
                sorted[j as usize] = sorted[(j - 1) as usize];
                j -= 1;
            }
            sorted[j as usize] = k;
        }
        self.detect_chord(&sorted, n);

        self.key_count = 0;
        let mut push = |this: &mut Self, note: i32, velocity: i32| {
            if this.key_count < 16 {
                this.keys[this.key_count as usize] = Key { note: note.clamp(0, 127), velocity, order: 0 };
                this.key_count += 1;
            }
        };
        if r.program_mode == 1 {
            let scale = self.active_scale(r).cloned();
            push(self, r.fixed_key, 96);
            if let Some(scale) = scale.filter(|s| s.count > 5) {
                for d in [2usize, 4, 5] {
                    push(self, r.fixed_key + scale.degrees[d] as i32, 96);
                }
            } else {
                push(self, r.fixed_key + 5, 96);
                push(self, r.fixed_key + 7, 96);
            }
        } else if r.order == 6 && self.chord_index >= 0 && n > 0 {
            let c = CHORDS[self.chord_index as usize];
            let mut v = 0;
            for i in 0..12 {
                if c.mask & (1u16 << i) != 0 {
                    let velocity = sorted[(v % n) as usize].velocity;
                    v += 1;
                    push(self, self.root + i, velocity);
                }
            }
            for x in c.completion {
                if x != 0 {
                    let velocity = sorted[(v % n) as usize].velocity;
                    v += 1;
                    push(self, self.root + x, velocity);
                }
            }
        } else if r.order == 7 && self.chord_index >= 0 {
            let c = CHORDS[self.chord_index as usize];
            for i in 0..n {
                let rel = ((sorted[i as usize].note - self.root) % 12 + 12) % 12;
                if c.mask & (1u16 << rel) != 0 {
                    push(self, self.root + rel, sorted[i as usize].velocity);
                }
            }
        } else {
            let mut list = if r.order == 0 || r.order == 1 || r.order >= 6 { sorted } else { self.arp };
            if r.order == 4 || r.order == 5 {
                // by velocity (ties keep their order)
                for i in 1..n {
                    let k = list[i as usize];
                    let mut j = i;
                    while j > 0 && list[(j - 1) as usize].velocity > k.velocity {
                        list[j as usize] = list[(j - 1) as usize];
                        j -= 1;
                    }
                    list[j as usize] = k;
                }
            }
            let reverse = r.order == 1 || r.order == 3 || r.order == 5;
            for i in 0..n {
                let k = list[if reverse { n - 1 - i } else { i } as usize];
                push(self, k.note, k.velocity);
            }
        }
        // input range wrap
        for i in 0..self.key_count {
            let mut k = self.keys[i as usize].note;
            while k < r.wrap_low && k + 12 <= 127 {
                k += 12;
            }
            while k > r.wrap_high && k - 12 >= 0 {
                k -= 12;
            }
            self.keys[i as usize].note = k.clamp(r.wrap_low.min(r.wrap_high), r.wrap_low.max(r.wrap_high));
        }
        self.real_keys = self.key_count;
        // the missing keys N1…N5
        self.filled = 0;
        if self.key_count > 0 && self.key_count < 5 && r.missing != 0 {
            let octave = match r.missing_octave {
                1 => -12,
                2 => 12,
                _ => 0,
            };
            for i in self.key_count..5 {
                let mut k = match r.missing {
                    1 => self.keys[(i % self.real_keys) as usize],
                    2 => self.keys[0],
                    3 => self.keys[(self.real_keys - 1) as usize],
                    _ => Key { note: r.fixed_key, velocity: 96, order: 0 },
                };
                k.note = (k.note + octave).clamp(0, 127);
                self.keys[i as usize] = k;
            }
            self.filled = 5 - self.key_count;
        }
    }

    fn detect_chord(&mut self, sorted: &[Key; 16], n: i32) {
        self.chord_index = -1;
        self.root = if n > 0 { sorted[0].note } else { 60 };
        let mut best = 0;
        for b in 0..n {
            let candidate = sorted[b as usize].note;
            let mut mask = 0u16;
            for i in 0..n {
                mask |= 1u16 << (((sorted[i as usize].note - candidate) % 12 + 12) % 12);
            }
            for (c, entry) in CHORDS.iter().enumerate() {
                if (b == 0 || entry.inversion) && (entry.mask & !mask) == 0 && entry.score > best {
                    best = entry.score;
                    self.chord_index = c as i32;
                    self.root = candidate + entry.root_offset;
                }
            }
        }
        if self.chord_index >= 0 {
            self.detected_scale = Scale {
                degrees: CHORDS[self.chord_index as usize].scale,
                count: CHORDS[self.chord_index as usize].scale_count,
            };
        }
    }

    fn active_scale(&self, r: &Runtime) -> Option<&Scale> {
        if r.force_scale == 1 && self.chord_index >= 0 {
            return Some(&self.detected_scale);
        }
        if (2..=14).contains(&r.force_scale) {
            return Some(&SCALES[(r.force_scale - 2) as usize]);
        }
        None
    }

    // FL's pitch pipeline: scale forcing (snap down, move by scale steps), transpose, the output range
    fn pitch(&self, note: i32, scale_step: i32, force: bool, r: &Runtime) -> i32 {
        let mut key = r.force_key - 2;
        if key == -1 {
            key = ((self.root % 12) + 12) % 12;
        }
        if key == -2 && r.force_scale > 0 && self.key_count > 0 {
            key = self.keys[0].note % 12;
        }
        let scale = self.active_scale(r);
        let mut force = force;
        if r.force_mode == 1 && scale_step == 0 {
            force = false;
        }
        let mut n;
        match scale {
            Some(scale) if force && key >= 0 => {
                let rr = note - key + 12;
                let octave = (rr as f64 / 12.0).floor() as i32 - 1;
                let pc = ((rr % 12) + 12) % 12;
                let mut d = 0;
                for i in 0..scale.count {
                    if scale.degrees[i as usize] as i32 <= pc {
                        d = i;
                    }
                }
                d += scale_step;
                let carry = (d as f64 / scale.count as f64).floor() as i32;
                d -= carry * scale.count;
                n = (scale.degrees[d as usize] as i32 + key + (octave + carry) * 12).clamp(0, 127);
            }
            _ => n = note + scale_step,
        }
        n += r.transpose_semitones + 12 * r.transpose_octaves;
        if n < r.out_low {
            n += 12 * ((r.out_low - n) as f64 / 12.0).ceil() as i32;
            if n > r.out_high {
                n = r.out_low;
            }
        }
        if n > r.out_high {
            n -= 12 * ((n - r.out_high) as f64 / 12.0).ceil() as i32;
            if n < r.out_low {
                n = r.out_high;
            }
        }
        n.clamp(0, 127)
    }

    // --- one step ----------------------------------------------------------------------------------------------

    fn rand15(&mut self) -> i32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed & 0x7fff) as i32
    }

    fn generate(&mut self, step: i32, offset: i32, r: &Runtime, out: &mut EventList) {
        if self.key_count == 0 && r.program_mode == 0 {
            return;
        }
        if self.cut_but_first {
            // (Smart bend changed: the sounding notes are cut but the first)
            for i in 1..self.sounding_count as usize {
                if self.sounding[i].started {
                    let s = self.sounding[i];
                    self.off(s.id, s.note, offset, out);
                }
            }
            self.sounding_count = self.sounding_count.min(1);
            self.cut_but_first = false;
        }
        let s = step.clamp(0, 63) as usize;
        let typ = r.lanes[SequencerSettings::STEP_TYPE][s] as i32;
        if typ == SequencerSettings::OFF as i32 || typ == SequencerSettings::REST as i32 {
            return;
        }
        #[derive(Clone, Copy, Default)]
        struct Note {
            note: i32,
            velocity: i32,
        }
        let mut notes = [Note::default(); 32];
        let mut count = 0usize;
        fn add(notes: &mut [Note; 32], count: &mut usize, note: i32, velocity: i32) {
            if *count < notes.len() {
                notes[*count] = Note { note, velocity };
                *count += 1;
            }
        }
        if typ == SequencerSettings::CHORD as i32 {
            for i in 0..self.real_keys {
                add(&mut notes, &mut count, self.keys[i as usize].note, self.keys[i as usize].velocity);
            }
        } else if typ == SequencerSettings::RANDOM as i32 {
            let mut pick = 0;
            if self.real_keys == 2 {
                pick = self.rand15() % 2;
                if pick == self.last_random {
                    self.random_repeats += 1;
                    if self.random_repeats >= 3 {
                        pick = 1 - pick;
                    }
                }
                if pick != self.last_random {
                    self.random_repeats = 0;
                }
            } else if self.real_keys > 2 {
                pick = self.rand15() % (self.real_keys - 1);
                if pick >= self.last_random && self.last_random >= 0 {
                    pick += 1;
                }
            }
            self.last_random = pick;
            if self.real_keys > 0 {
                add(
                    &mut notes,
                    &mut count,
                    self.keys[pick as usize].note,
                    self.keys[pick as usize].velocity,
                );
            }
        } else {
            let select = r.lanes[SequencerSettings::KEY_SELECT][s] as u8;
            let first = if self.key_count > 0 { self.keys[0].velocity } else { 96 };
            for bit in 0..7 {
                if select & (1 << bit) == 0 {
                    continue;
                }
                if bit == 0 {
                    add(&mut notes, &mut count, r.fixed_key, 96);
                } else if bit == 1 {
                    add(&mut notes, &mut count, self.root, first);
                } else if bit - 2 < self.key_count + self.filled && bit - 2 < 5 {
                    let k = self.keys[(bit - 2) as usize];
                    add(&mut notes, &mut count, k.note, k.velocity);
                }
            }
        }
        if count == 0 {
            return;
        }
        // octaves (bit k = octave k − 3)
        let octaves = r.lanes[SequencerSettings::OCTAVE][s] as u8;
        if r.poly_octave == 0 {
            let mut shift = 0;
            for k in 0..7 {
                if octaves & (1 << k) != 0 {
                    shift += 12 * (k as i32 - 3);
                }
            }
            for note in &mut notes[..count] {
                note.note += shift;
            }
        } else {
            let mut first_bit = true;
            let base = notes[0];
            for k in 0..7 {
                if octaves & (1 << k) == 0 {
                    continue;
                }
                if first_bit {
                    for note in &mut notes[..count] {
                        note.note += 12 * (k as i32 - 3);
                    }
                    first_bit = false;
                } else {
                    add(&mut notes, &mut count, base.note + 12 * (k as i32 - 3), base.velocity);
                }
            }
        }
        let scale_step = r.lanes[SequencerSettings::SCALE_STEP][s] as i32 + r.smart_bend;
        // gate (in steps)
        let mut gate_percent = r.gate as f64;
        if r.gate_lane_mode == 0 {
            gate_percent = (2.0f64.powf(r.lanes[SequencerSettings::GATE_STEP][s] as f64) * gate_percent + 0.5).floor()
                .min(r.steps as f64 * 100.0 - 1.0);
        }
        let mut gate = gate_percent / 100.0;
        if r.random_gate > 0 {
            gate += r.random_gate as f64 * (self.rand15() - 16383) as f64 / 100.0 / 32767.0;
        }
        gate = gate.max(0.01);
        // the following rests lengthen it; a tie makes it overlap the next note (legato)
        for k in 1..r.steps {
            let t = r.lanes[SequencerSettings::STEP_TYPE][((step + k) % r.steps.max(1)) as usize] as i32;
            if t == SequencerSettings::REST as i32 {
                gate += 1.0;
                continue;
            }
            if t == SequencerSettings::TIE as i32 && gate < 1.25 {
                gate = 1.25;
            }
            break;
        }
        let mut delay = 0.0;
        if r.random_start > 0 && r.smart_bend == 0 {
            delay = self.rand15() as f64 / 32767.0 * self.step_samples * r.random_start as f64 / 200.0;
        }
        for i in 0..count {
            let note = self.pitch(notes[i].note, scale_step, true, r);
            let mut velocity = r.lanes[SequencerSettings::VELOCITY][s] as i32;
            if r.velocity_mode == 1 {
                velocity = notes[i].velocity;
            } else if r.velocity_mode == 2 {
                velocity = (notes[i].velocity + velocity - 96).clamp(0, 127);
            }
            if r.random_velocity > 0 {
                let rnd = (self.rand15() as f64 - 16383.5) / 32767.0;
                velocity = ((velocity as f64 + r.random_velocity as f64 * rnd * 1.27).round() as i32).clamp(0, 127);
            }
            self.start(note, velocity, offset, delay, gate * self.step_samples, out);
        }
    }

    fn start(&mut self, note: i32, velocity: i32, offset: i32, delay: f64, gate_samples: f64, out: &mut EventList) {
        for i in 0..self.sounding_count as usize {
            if self.sounding[i].note != note {
                continue;
            }
            if self.sounding[i].started {
                // (the same pitch: retriggered)
                let (id, note) = (self.sounding[i].id, self.sounding[i].note);
                self.off(id, note, offset, out);
            }
            let id = self.new_id();
            self.sounding[i] = Sounding { note, velocity, id, start_delay: delay, gate: gate_samples, started: false };
            if delay <= 0.0 {
                self.begin(i, offset, out);
            }
            return;
        }
        if self.sounding_count >= self.sounding.len() as i32 {
            return;
        }
        let i = self.sounding_count as usize;
        self.sounding[i] = Sounding {
            note,
            velocity,
            id: self.new_id(),
            start_delay: delay,
            gate: gate_samples,
            started: false,
        };
        self.sounding_count += 1;
        if delay <= 0.0 {
            self.begin(i, offset, out);
        }
    }

    fn begin(&mut self, i: usize, offset: i32, out: &mut EventList) {
        let e = self.sounding[i];
        let v = Voice { key: e.note, velocity: voice_velocity(e.velocity), ..Voice::default() };
        out.add(on_event(offset, e.id, &v));
        self.sounding[i].started = true;
    }

    // one sample of the sounding notes: delayed starts, gate countdowns
    fn schedule(&mut self, offset: i32, out: &mut EventList) {
        let mut i = 0;
        while i < self.sounding_count as usize {
            if !self.sounding[i].started {
                self.sounding[i].start_delay -= 1.0;
                if self.sounding[i].start_delay <= 0.0 {
                    self.begin(i, offset, out);
                }
                i += 1;
                continue;
            }
            self.sounding[i].gate -= 1.0;
            if self.sounding[i].gate < 0.01 {
                let s = self.sounding[i];
                self.off(s.id, s.note, offset, out);
                self.sounding_count -= 1;
                self.sounding[i] = self.sounding[self.sounding_count as usize];
                continue;
            }
            i += 1;
        }
    }

    fn kill_all(&mut self, offset: i32, out: &mut EventList) {
        for i in 0..self.sounding_count as usize {
            if self.sounding[i].started {
                let s = self.sounding[i];
                self.off(s.id, s.note, offset, out);
            }
        }
        self.sounding_count = 0;
        for i in 0..self.thru_count as usize {
            let t = self.thru[i];
            self.off(t.id, t.note, offset, out);
        }
        self.thru_count = 0;
    }

    fn new_id(&mut self) -> i32 {
        let id = self.next_id;
        self.next_id += 1;
        if self.next_id > 1 << 30 {
            self.next_id = 1;
        }
        id
    }

    fn off(&self, id: i32, note: i32, offset: i32, out: &mut EventList) {
        out.add(Event {
            typ: EventType::Off,
            offset,
            id,
            voice: Voice { key: note, ..Voice::default() },
            ..Event::default()
        });
    }
}

#[derive(Clone, Copy)]
enum KeyLane {
    Held,
    Arp,
}

fn remove_key(list: &mut [Key; 16], count: &mut i32, note: i32) {
    for i in 0..*count as usize {
        if list[i].note == note {
            for j in i + 1..*count as usize {
                list[j - 1] = list[j];
            }
            *count -= 1;
            return;
        }
    }
}

fn on_event(offset: i32, id: i32, v: &Voice) -> Event {
    Event { typ: EventType::On, offset, id, voice: *v, ..Event::default() }
}

impl Processor for Sequencer {
    fn kind(&self) -> Kind {
        Kind::Sequencer
    }

    fn configure(&mut self, fl: &[u8]) -> bool {
        let Some(s) = parse_sequencer(fl) else {
            return false;
        };
        self.pending = Some(resolve_bank(&s));
        true
    }

    fn monitor(&mut self) -> &mut Monitor {
        &mut self.monitor
    }

    // (audio thread) FL's Prog.chng msg = 1: the program change selects the sequence; 2: it is passed on
    fn program_change(&mut self, program: i32) {
        self.pending_program = program.clamp(0, 127);
    }

    fn busy(&self) -> bool {
        self.held_count > 0
            || self.arp_count > 0
            || self.sounding_count > 0
            || self.thru_count > 0
            || self.free_run != 0
    }

    fn release_all(&mut self, out: &mut EventList) {
        self.kill_all(0, out);
        self.held_count = 0;
        self.arp_count = 0;
        self.key_count = 0;
        self.free_run = 0;
        self.last_step = -1;
    }

    fn process(&mut self, input: &[Event], n: usize, t: &Transport, out: &mut EventList) {
        if let Some(b) = self.pending.take() {
            self.bank = b;
            // the editor picked another sequence or chain: it plays (a program change or a chain switched it here
            // otherwise; the state keeps what was picked)
            if self.bank.current != self.state_program {
                self.prog = self.bank.current;
            }
            self.state_program = self.bank.current;
            self.prog = self.prog.clamp(0, self.bank.programs.len() as i32 - 1);
            if self.bank.chain != self.state_chain {
                self.pending_chain = self.bank.chain;
                self.chain_switch = true;
            }
            self.state_chain = self.bank.chain;
            let r = self.current().clone();
            if r.arp_mode != self.last_arp_mode && self.last_arp_mode >= 0 {
                self.kill_all(0, out);
                self.last_step = -1;
            }
            // Smart bend moved: the current step plays again at once, shifted; the notes sounding are cut but the
            // first (a glide on a mono instrument) [DECOMP FUN_18000bde0 case 0x50, FUN_180009dc0]
            if r.smart_bend != self.smart_bend {
                self.smart_bend = r.smart_bend;
                if self.last_step >= 0 {
                    self.regenerate = true;
                    self.cut_but_first = true;
                }
            }
            self.keys_dirty = self.arp_count > 0;
        }
        if self.pending_program >= 0 {
            let p = self.pending_program;
            self.on_program(p, 0, out);
            self.pending_program = -1;
        }
        let r = self.current().clone(); // (the block's program; a chain or program change switches it at the next block)
        self.last_arp_mode = r.arp_mode;
        self.sample_rate = if t.sample_rate > 0.0 { t.sample_rate } else { 44100.0 };
        let bpm = t.bpm.max(1.0);
        self.block_bpm = bpm;
        let beats_per_sample = bpm / 60.0 / self.sample_rate;
        self.step_samples = self.sample_rate * 60.0 / bpm * SYNC_BEATS[r.sync.clamp(0, 12) as usize];

        // transport start / stop
        let song_beats = t.ticks / 960.0;
        if t.playing && !self.was_playing {
            self.anchored = false;
            self.restart_offset = 0.0;
            if r.restart_on == 3 {
                self.restart_offset = self.quantize_up(song_beats, &r);
                self.anchored = true;
            }
            self.free_run = 0;
            self.last_step = -1;
            self.chain_start = 0.0;
            self.last_chain_rel = -1.0;
        } else if !t.playing && self.was_playing {
            self.kill_all(0, out);
            self.held_count = 0;
            self.arp_count = 0;
            self.key_count = 0;
            self.chord_index = -1;
            self.free_run = 0;
            self.last_step = -1;
        } else if t.playing && song_beats < self.last_song_beats - 1e-6 && r.restart_on != 0 {
            // (a loop jumped back)
            self.restart_offset = self.restart_offset.min(song_beats);
        }
        self.was_playing = t.playing;

        if input.is_empty() && !self.busy() {
            self.last_song_beats = song_beats + n as f64 * beats_per_sample;
            return;
        }

        let count = input.len();
        let mut next = 0usize;
        for s in 0..n {
            while next < count && input[next].offset <= s as i32 {
                let e = input[next];
                next += 1;
                if e.typ == EventType::Program {
                    self.on_program(e.value as i32, s as i32, out);
                } else {
                    let rc = self.current().clone();
                    self.input(&e, s as i32, song_beats + s as f64 * beats_per_sample, t.playing, &rc, out);
                }
            }

            let playing_arp = self.mode(&self.current().clone()) == Mode::Arp;
            if playing_arp && self.arp_count > 0 && (t.playing || self.free_run != 0) {
                let pos = if t.playing { song_beats + s as f64 * beats_per_sample } else { self.free_beats };
                let rel = if t.playing {
                    pos - if self.current().restart_on == 0 { 0.0 } else { self.restart_offset }
                } else {
                    pos
                };
                if rel >= -1e-9 {
                    let x = self.chain_position(rel.max(0.0), s as i32, out); // (a chain may switch the program here)
                    let rc = self.current().clone();
                    let step = self.step_index(x, &rc);
                    if step != self.last_step || self.regenerate {
                        let grid = QUANTIZE_BEATS[rc.input_quantize.clamp(0, 8) as usize];
                        let cell = if grid > 0.0 { (rel / grid + 1e-9).floor() as i64 } else { -1 };
                        if self.keys_dirty && (grid <= 0.0 || cell != self.last_cell || self.key_count == 0) {
                            self.build_keys(&rc);
                            self.keys_dirty = false;
                        }
                        self.last_cell = cell;
                        self.generate(step, s as i32, &rc, out);
                        self.last_step = step;
                        self.regenerate = false;
                    }
                }
            }
            self.schedule(s as i32, out);
            if !t.playing && self.free_run != 0 {
                self.free_beats += beats_per_sample;
                if self.free_run == 2 {
                    self.tail_samples -= 1;
                    if self.tail_samples <= 0 {
                        self.free_run = 0;
                        self.free_beats = 0.0;
                        self.last_step = -1;
                    }
                }
            }
        }
        while next < count {
            let e = input[next];
            next += 1;
            if e.typ == EventType::Program {
                self.on_program(e.value as i32, (n as i32 - 1).max(0), out);
            } else {
                let rc = self.current().clone();
                self.input(&e, (n as i32 - 1).max(0), song_beats + n as f64 * beats_per_sample, t.playing, &rc, out);
            }
        }
        self.last_song_beats = song_beats + n as f64 * beats_per_sample;
    }
}

pub fn make_sequencer(fl: &[u8]) -> Sequencer {
    Sequencer::new(&parse_sequencer(fl).unwrap_or_else(default_sequencer))
}

// ---------------------------------------------------------------------------------------------------------------
// Tests (from tests/Vfx164Tests.inc and tests/Vfx165cTests.inc)

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfx::{Event, EventList, EventType, Transport};

    fn on(key: i32, offset: i32, velocity: f32) -> Event {
        Event { typ: EventType::On, offset, id: key, voice: Voice { key, velocity, ..Voice::default() }, ..Event::default() }
    }

    fn off(key: i32, offset: i32) -> Event {
        Event { typ: EventType::Off, offset, id: key, voice: Voice { key, ..Voice::default() }, ..Event::default() }
    }

    fn sequencer(s: &SequencerSettings) -> Sequencer {
        make_sequencer(&write_sequencer(s))
    }

    fn blank_program() -> SequencerSettings {
        let mut s = default_sequencer();
        s.set(SequencerSettings::CURRENT_PROGRAM, 0); // "Initial": 16 × N1, gate 90 %, 1/16
        s
    }

    #[derive(Clone, Debug)]
    struct SeqNote {
        key: i32,
        start: f64,
        length: f64,
        velocity: i32,
    }

    // Plays `input` (seconds, key, on / off) through the processor at 120 bpm / 48 kHz with the song playing from 0
    // (or stopped), and returns the notes it sent out
    fn sequence(p: &mut dyn Processor, input: &[(f64, i32, bool)], seconds: f64, playing: bool) -> Vec<SeqNote> {
        const BLOCK: usize = 480;
        const RATE: f64 = 48000.0;
        let mut notes: Vec<SeqNote> = Vec::new();
        let mut open: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
        let mut out = EventList::new();
        let mut t = Transport { sample_rate: RATE, bpm: 120.0, ticks: 0.0, playing };
        let mut at = 0i64;
        while at < (seconds * RATE) as i64 {
            let mut input_block: Vec<Event> = Vec::new();
            for &(time, key, down) in input {
                let sample = (time * RATE).round() as i64;
                if sample >= at && sample < at + BLOCK as i64 {
                    let offset = (sample - at) as i32;
                    input_block.push(if down { on(key, offset, 100.0 / 128.0) } else { off(key, offset) });
                }
            }
            t.ticks = if playing { at as f64 / RATE * 2.0 * 960.0 } else { 0.0 };
            out.clear();
            p.process(&input_block, BLOCK, &t, &mut out);
            out.sort_by_offset();
            for k in 0..out.len() {
                let e = out[k];
                let time = (at + e.offset as i64) as f64 / RATE;
                if e.typ == EventType::On {
                    let volume = (11.0f64.powf(1.28 * e.voice.velocity as f64) - 1.0) / 10.0;
                    open.insert(e.id, notes.len());
                    notes.push(SeqNote {
                        key: e.voice.key,
                        start: time,
                        length: -1.0,
                        velocity: (volume * 100.0).round() as i32,
                    });
                } else if e.typ == EventType::Off {
                    if let Some(&i) = open.get(&e.id) {
                        notes[i].length = time - notes[i].start;
                    }
                }
            }
            at += BLOCK as i64;
        }
        notes
    }

    #[derive(Clone, Debug)]
    struct Heard {
        time: f64,
        key: i32,
        on: bool,
        program: bool,
    }

    // 120 bpm / 48 kHz, the song playing from 0: the keys held from 0, `before` runs before each block
    fn play<P: Processor>(
        p: &mut P,
        keys: &[i32],
        seconds: f64,
        mut before: impl FnMut(i64, &mut Vec<Event>, &mut P),
    ) -> Vec<Heard> {
        const BLOCK: usize = 480;
        const RATE: f64 = 48000.0;
        let mut heard = Vec::new();
        let mut t = Transport { sample_rate: RATE, bpm: 120.0, ticks: 0.0, playing: true };
        let mut at = 0i64;
        while at < (seconds * RATE) as i64 {
            let mut input = Vec::new();
            if at == 0 {
                for &k in keys {
                    input.push(on(k, 0, 100.0 / 128.0));
                }
            }
            before(at, &mut input, p);
            t.ticks = at as f64 / RATE * 2.0 * 960.0;
            let mut out = EventList::new();
            p.process(&input, BLOCK, &t, &mut out);
            out.sort_by_offset();
            for k in 0..out.len() {
                let e = out[k];
                if e.typ != EventType::Prop {
                    heard.push(Heard {
                        time: (at + e.offset as i64) as f64 / RATE,
                        key: e.voice.key,
                        on: e.typ == EventType::On,
                        program: e.typ == EventType::Program,
                    });
                }
            }
            at += BLOCK as i64;
        }
        heard
    }

    // the note-on keys in [from, to) seconds, their times shifted by `shift`
    fn ons_in(h: &[Heard], from: f64, to: f64, shift: f64) -> Vec<(i64, i32)> {
        let mut v = Vec::new();
        for e in h {
            if e.on && !e.program && e.time >= from - 1e-9 && e.time < to - 1e-9 {
                v.push((((e.time + shift) * 48000.0).round() as i64, e.key));
            }
        }
        v
    }

    #[test]
    fn sequencer_state_round_trips_and_resolves_fl_params() {
        let mut s = default_sequencer();
        let bytes = write_sequencer(&s);
        let back = parse_sequencer(&bytes);
        assert!(back.as_ref() == Some(&s) && write_sequencer(back.as_ref().unwrap()) == bytes);
        assert_eq!(s.programs.len(), 128);
        assert_eq!(s.chains.len(), 16);
        // per program: Steps; global: Transpose
        s.set(SequencerSettings::CURRENT_PROGRAM, 4);
        s.set(SequencerSettings::STEPS, 12);
        s.set(SequencerSettings::TRANSPOSE_SEMITONES, 5);
        s.set(SequencerSettings::CURRENT_PROGRAM, 6);
        assert!(s.get(SequencerSettings::STEPS) != 12 && s.get(SequencerSettings::TRANSPOSE_SEMITONES) == 5);
        s.set(SequencerSettings::CURRENT_PROGRAM, 4);
        assert_eq!(s.get(SequencerSettings::STEPS), 12);
        // lanes: FL params 0x80 + 64 · lane + step
        s.set(0x100 + 3, SequencerSettings::TIE as i32);
        assert_eq!(s.current().lanes[SequencerSettings::STEP_TYPE][3] as i32, SequencerSettings::TIE as i32);
        assert_eq!(s.get(0x100 + 3), SequencerSettings::TIE as i32);
        s.set(SequencerSettings::GATE, 500);
        assert_eq!(s.get(SequencerSettings::GATE), 125);
        // pattern shift rotates the lanes of the steps in use
        s.set(SequencerSettings::STEPS, 16);
        s.current_mut().lanes[SequencerSettings::VELOCITY][0] = 127;
        shift_pattern(&mut s, 1);
        assert_eq!(s.current().lanes[SequencerSettings::VELOCITY][1], 127);
        shift_pattern(&mut s, -2);
        assert_eq!(s.current().lanes[SequencerSettings::VELOCITY][15], 127);
        assert!(parse_sequencer(&[1, 0, 0, 0]).is_none());
    }

    #[test]
    fn sequencer_plays_fl_test_vectors() {
        // T5: steps 0 = thru, transpose +2: the note passes at once and ends with its key
        let mut s = blank_program();
        s.set(SequencerSettings::STEPS, 0);
        s.set(SequencerSettings::TRANSPOSE_SEMITONES, 2);
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 60, true), (1.0, 60, false)], 1.5, true);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].key, 62);
        assert_eq!(notes[0].start, 0.0);
        assert!((notes[0].length - 1.0).abs() < 1e-3);
        assert_eq!(notes[0].velocity, 100);

        // T6 / T7: C major forced, every scale step +1: D → E, C# snaps down to C → D; 0.9 of a step long
        let mut s = blank_program();
        s.set(SequencerSettings::FORCE_KEY, 2);
        s.set(SequencerSettings::FORCE_SCALE, 2);
        for i in 0..64 {
            s.set(0x80 + i, 1);
        }
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 62, true)], 0.49, true);
        assert_eq!(notes.len(), 4);
        assert_eq!(notes[0].key, 64);
        assert_eq!(notes[3].key, 64);
        assert!((notes[0].length - 0.1125).abs() < 1e-3);
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 61, true)], 0.2, true);
        assert!(!notes.is_empty() && notes[0].key == 62);

        // T8: swing +50: odd steps half a step late
        let mut s = blank_program();
        s.set(SequencerSettings::SWING, 50);
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 60, true)], 0.55, true);
        assert_eq!(notes.len(), 5);
        let swung = [0.0, 0.1875, 0.25, 0.4375, 0.5];
        for i in 0..5 {
            assert!((notes[i].start - swung[i]).abs() < 1e-3);
        }

        // T9: output wrap 48…59: E4 plays E3
        let mut s = blank_program();
        s.set(SequencerSettings::OUTPUT_LOW, 48);
        s.set(SequencerSettings::OUTPUT_HIGH, 59);
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 64, true)], 0.2, true);
        assert!(!notes.is_empty() && notes[0].key == 52);

        // T10: a rest after a step lengthens it by a step; a tie makes it overlap the next (legato)
        let mut s = blank_program();
        s.set(0x100 + 1, SequencerSettings::REST as i32);
        s.set(0x100 + 2, SequencerSettings::TIE as i32);
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 60, true)], 0.3, true);
        assert_eq!(notes.len(), 2);
        assert!((notes[0].length - 1.9 * 0.125).abs() < 1e-3);
        assert!((notes[1].start - 0.25).abs() < 1e-4);
        s.set(0x100 + 1, SequencerSettings::TIE as i32);
        s.set(0x140 + 1, 0x08); // (N2: another key, so the tie overlaps it)
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 60, true), (0.0, 64, true)], 0.2, true);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[1].key, 64);
        assert!((notes[0].length - 1.25 * 0.125).abs() < 1e-3);

        // T11: chord normalized, every step a chord: G3 C4 E4 → C major in root position
        let mut s = blank_program();
        s.set(SequencerSettings::ORDER, 6);
        for i in 0..64 {
            s.set(0x100 + i, SequencerSettings::CHORD as i32);
        }
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 55, true), (0.0, 60, true), (0.0, 64, true)], 0.1, true);
        let mut keys: Vec<i32> = notes.iter().map(|n| n.key).collect();
        keys.sort();
        assert_eq!(keys, vec![60, 64, 67]);

        // T12: stopped: the sequencer runs on its own clock while the key is held
        let s = blank_program();
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 60, true), (0.3, 60, false)], 1.5, false);
        assert_eq!(notes.len(), 3);
        assert!((notes[2].start - 0.25).abs() < 1e-3);
        assert!(!p.busy());

        // octaves lane: bit 4 = +1 octave; key select: Fixed / Root
        let mut s = blank_program();
        s.set(0xC0, 0x10);
        s.set(0x140 + 1, 0x01);
        let mut p = sequencer(&s);
        let notes = sequence(&mut p, &[(0.0, 60, true)], 0.2, true);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].key, 72);
        assert_eq!(notes[1].key, 64);

        // Arp mode off: nothing; a stop releases what sounds
        let mut s = blank_program();
        s.set(SequencerSettings::ARP_MODE, 0);
        let mut p = sequencer(&s);
        assert!(sequence(&mut p, &[(0.0, 60, true)], 0.3, true).is_empty());
    }

    #[test]
    fn sequencer_program_change_selects_the_sequence() {
        let mut s = default_sequencer();
        s.set(SequencerSettings::CURRENT_PROGRAM, 2); // "Up 4 keys"
        let mut p = sequencer(&s);
        let up = play(&mut p, &[60, 64, 67], 1.0, |_, _, _| {});
        s.set(SequencerSettings::CURRENT_PROGRAM, 3); // "Down 4 keys"
        let mut p = sequencer(&s);
        let down = play(&mut p, &[60, 64, 67], 1.0, |_, _, _| {});
        assert!(ons_in(&up, 0.0, 0.5, 0.0) != ons_in(&down, 0.0, 0.5, 0.0));

        s.set(SequencerSettings::CURRENT_PROGRAM, 2);
        let change_at = |sample: i64| {
            move |at: i64, input: &mut Vec<Event>, _: &mut Sequencer| {
                if sample >= at && sample < at + 480 {
                    input.push(program_event(3, (sample - at) as i32));
                }
            }
        };
        // "Program change" off (FL's default): nothing changes
        let mut p = sequencer(&s);
        let ignored = play(&mut p, &[60, 64, 67], 1.0, change_at(24000));
        assert_eq!(ons_in(&ignored, 0.0, 1.0, 0.0), ons_in(&up, 0.0, 1.0, 0.0));
        // on: from the change (half a second in) the other sequence plays, on the same steps
        s.set(SequencerSettings::PROGRAM_CHANGE, 1);
        let mut p = sequencer(&s);
        let changed = play(&mut p, &[60, 64, 67], 1.0, change_at(24000));
        assert_eq!(ons_in(&changed, 0.0, 0.5, 0.0), ons_in(&up, 0.0, 0.5, 0.0));
        assert_eq!(ons_in(&changed, 0.5, 1.0, 0.0), ons_in(&down, 0.5, 1.0, 0.0));
        assert!(!ons_in(&down, 0.5, 1.0, 0.0).is_empty());
        // the host's MIDI program change (Processor::programChange) does the same at the next block
        let mut p = sequencer(&s);
        let via_host = play(&mut p, &[60, 64, 67], 1.0, |at, _, p| {
            if at == 24000 {
                p.program_change(3);
            }
        });
        assert_eq!(ons_in(&via_host, 0.5, 1.0, 0.0), ons_in(&down, 0.5, 1.0, 0.0));
        // "pass on": it goes out for the instruments after it
        s.set(SequencerSettings::PROGRAM_CHANGE, 2);
        let mut p = sequencer(&s);
        let passed = play(&mut p, &[60, 64, 67], 1.0, change_at(24000));
        assert_eq!(passed.iter().filter(|h| h.program).count(), 1);
        assert_eq!(ons_in(&passed, 0.0, 1.0, 0.0), ons_in(&up, 0.0, 1.0, 0.0));
    }

    #[test]
    fn sequencer_plays_its_chain() {
        let mut s = default_sequencer();
        s.set(SequencerSettings::CURRENT_PROGRAM, 2);
        let mut p = sequencer(&s);
        let up = play(&mut p, &[60, 64, 67], 2.0, |_, _, _| {});
        s.set(SequencerSettings::CURRENT_PROGRAM, 3);
        let mut p = sequencer(&s);
        let down = play(&mut p, &[60, 64, 67], 2.0, |_, _, _| {});
        // chain 1 = "Up 4 keys", then "Down 4 keys" (each 16 sixteenths = 2 s at 120 bpm), then again
        s.chains[0].slots = [2, -1, 3, -1, -1, -1, -1, -1];
        s.set(SequencerSettings::CURRENT_CHAIN, 0);
        s.set(SequencerSettings::CURRENT_PROGRAM, 2);
        let mut p = sequencer(&s);
        let chained = play(&mut p, &[60, 64, 67], 6.0, |_, _, _| {});
        assert_eq!(ons_in(&chained, 0.0, 2.0, 0.0), ons_in(&up, 0.0, 2.0, 0.0));
        assert_eq!(ons_in(&chained, 2.0, 4.0, -2.0), ons_in(&down, 0.0, 2.0, 0.0));
        assert_eq!(ons_in(&chained, 4.0, 6.0, -4.0), ons_in(&up, 0.0, 2.0, 0.0));
        // a program of 8 steps in the chain: it plays once (1 s), and the chain goes on
        let mut short = s.clone();
        short.programs[5] = s.programs[3].clone();
        short.programs[5].params[(SequencerSettings::STEPS - 39) as usize] = 8;
        short.chains[0].slots = [5, 2, -1, -1, -1, -1, -1, -1];
        let mut p = sequencer(&short);
        let mixed = play(&mut p, &[60, 64, 67], 3.0, |_, _, _| {});
        assert_eq!(ons_in(&mixed, 0.0, 1.0, 0.0), ons_in(&down, 0.0, 1.0, 0.0));
        assert_eq!(ons_in(&mixed, 1.0, 3.0, -1.0), ons_in(&up, 0.0, 2.0, 0.0));
        // round trip: the chain is kept in the state
        let again = parse_sequencer(&write_sequencer(&s)).unwrap();
        assert_eq!(again.chains[0].slots[2], 3);
        assert_eq!(again.get(SequencerSettings::CURRENT_CHAIN), 0);
    }

    #[test]
    fn sequencer_smart_bend_cuts_all_but_the_first() {
        let mut s = blank_program();
        for i in 0..64 {
            s.set(0x100 + i, SequencerSettings::CHORD as i32);
        }
        let mut p = sequencer(&s);
        let mut bent = s.clone();
        bent.set(SequencerSettings::SMART_BEND, 1); // (no scale: a semitone)
        let fl = write_sequencer(&bent);
        let heard = play(&mut p, &[60, 64, 67], 0.06, |at, _, p| {
            if at == 960 {
                p.configure(&fl);
            }
        });
        // block 0: the chord; block 2 (sample 960): two cut, the step plays again a semitone up
        let mut cut = Vec::new();
        let mut again = Vec::new();
        for h in &heard {
            if (h.time * 48000.0).round() as i64 == 960 {
                if h.on {
                    again.push(h.key);
                } else {
                    cut.push(h.key);
                }
            }
        }
        cut.sort();
        again.sort();
        assert_eq!(cut, vec![64, 67]); // (the first, 60, keeps sounding: a mono instrument glides from it)
        assert_eq!(again, vec![61, 65, 68]);
    }
}
