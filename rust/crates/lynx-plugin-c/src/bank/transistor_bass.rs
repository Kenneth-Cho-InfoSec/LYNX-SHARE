//! Port of `src/core/TransistorBassBank.cpp`: LYNX's own Transistor Bass bank — the 42 patch parameters, the
//! engine variant (v1 / extended / TB-303) and the two sequence presets' steps. The preset data (names,
//! categories, parameters, steps) is the C++ bank's verbatim.
//!
//! The state helpers are the pure-logic front-end of `src/core/TransistorBass.cpp` (REA_rodada57 §2.2): the
//! state writer (`transistorBassWriteState`, 128 programs), the parser behind `transistorBassStateUsable`,
//! `transistorBassParamOffset`, `transistorBassProgram`, `transistorBassBank`, the patch READ/WRITE and renames,
//! the sequence parameters (values, in-place writes, the version-0 accent byte), CLEAR / octave shift, the
//! sequence-as-notes export and the FLM module's state. The voice engine itself is not in this workspace, so —
//! as with SimSynth and Granulizer — the front-end lives here with the bank that writes its states.

use lynx_core::song::{ChannelDef, InstrumentKind, Note, TICKS_PER_STEP};
use lynx_platform::lynx_banks;

use super::{own_path_if_empty, set_plugin_state, BankPreset, ParamTable};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(usize)]
#[allow(dead_code)]
enum Param {
    Tuning = 0, Waveform, Cutoff, KeyFollow, Resonance, EnvMod, Decay, Accent, Volume, HighPass, MinDecay, PulseWidth,
    LfoRate, LfoToPw, ReverbOn, RvLowCut, RvHighCut, RvPredelay, RvPreFeedback, RvSize, RvDiffusion, RvDecay,
    RvDamping, RvWidth, RvDry, RvEarly, RvWet, DistOn, DistHp, Drive, DistTone, DistVolume, DelayOn, DelaySync,
    DelayAmount, DelayTime, DelayRight, DelayFeedback, DelayTone, DelayStereo, VcaSmooth, Pulse303,
}
const COUNT: usize = 42;

/// One sequence step: a note (−1 = rest), slide and accent flags.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub note: i32,
    pub slide: bool,
    pub accent: bool,
}

fn base() -> [f32; COUNT] {
    use Param::*;
    let mut p = [0.0f32; COUNT];
    p[Tuning as usize] = 0.5;
    p[Waveform as usize] = 1.0;
    p[Cutoff as usize] = 0.4;
    p[KeyFollow as usize] = 0.5;
    p[Resonance as usize] = 0.5;
    p[EnvMod as usize] = 0.5;
    p[Decay as usize] = 0.4;
    p[Accent as usize] = 0.6;
    p[Volume as usize] = 0.8;
    p[MinDecay as usize] = 0.5;
    p[RvLowCut as usize] = 0.08;
    p[RvHighCut as usize] = 0.35;
    p[RvPredelay as usize] = 0.08;
    p[RvSize as usize] = 0.45;
    p[RvDiffusion as usize] = 0.85;
    p[RvDecay as usize] = 0.09;
    p[RvDamping as usize] = 0.3;
    p[RvWidth as usize] = 0.5;
    p[RvDry as usize] = 361.0 / 421.0;
    p[RvEarly as usize] = 0.0;
    p[RvWet as usize] = 0.5;
    p[DistTone as usize] = 0.6;
    p[DistVolume as usize] = 0.5;
    p[Drive as usize] = 0.3;
    p[DistHp as usize] = 0.05;
    p[DelaySync as usize] = 1.0;
    p[DelayAmount as usize] = 0.35;
    p[DelayTime as usize] = 0.3;
    p[DelayRight as usize] = 1.0;
    p[DelayFeedback as usize] = 0.4;
    p[DelayTone as usize] = 0.55;
    p[DelayStereo as usize] = 0.7;
    p[VcaSmooth as usize] = 0.2;
    p
}

// ---------------------------------------------------------------------------------------------------------------
// The saved state (TransistorBass.cpp §2.2, the wrapper + engine stream REA_rodada57 documents), the writer round
// 190rh uses for the bank, and the front-end readers/writers over it.

/// The sequence page's parameter indices (the C++ `tbseq`): length and sequencer, then per step note / octave /
/// gate / slide / accent at `SEQ_FIRST_STEP + 5*i`.
pub const SEQ_LENGTH: i32 = 100;
pub const SEQ_SEQUENCER: i32 = 101;
pub const SEQ_FIRST_STEP: i32 = 110;
pub const SEQ_STEPS: i32 = 16;
/// The program row's indices (the C++ `tbprog`): the shown program, Auto Follow, and its sequence / transpose /
/// patch numbers.
pub const PROG_PROGRAM: i32 = 102;
pub const PROG_FOLLOW: i32 = 103;
pub const PROG_SEQUENCE: i32 = 104;
pub const PROG_TRANSPOSE: i32 = 105;
pub const PROG_PATCH: i32 = 106;

/// One step as the writer takes it (the C++ `TransistorBassProgram::Step`) and as a parsed program reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgramStep {
    pub note: i32,
    pub gate: bool,
    pub slide: bool,
    pub accent: bool,
}

/// The shown program: its number, the sequence transpose it applies, whether the sequencer is on, the saved
/// sequence's length and its 32 steps (the C++ `transistorBassProgram`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgramInfo {
    pub program: i32,
    pub transpose: i32,
    pub sequencer: bool,
    pub length: i32,
    pub steps: [ProgramStep; 32],
}

/// The 128 patch and sequence names, how many programs use each, and whether the shown program's working patch
/// differs from its stored copy (the C++ `transistorBassBank`).
#[derive(Clone, Debug, PartialEq)]
pub struct BankInfo {
    pub patches: [String; 128],
    pub sequences: [String; 128],
    pub patch_users: [i32; 128],
    pub sequence_users: [i32; 128],
    pub program: i32,
    pub patch: i32,
    pub sequence: i32,
    pub edited: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct RawStep {
    slide: bool,
    gate: bool,
    accent: bool,
    note: i32,
    length: f64,
    velocity: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct StepAt {
    version: usize,
    slide: usize,
    note: usize,
    gate: usize,
    accent: usize,
    end: usize,
}

#[derive(Clone, Debug)]
struct Sequence {
    steps: [RawStep; 32],
    at: [StepAt; 32],
    length_at: usize,
    length: i32,
    bpm: f64,
    shuffle: f64,
    gate_length: f64,
    internal_bpm: bool,
}

impl Default for Sequence {
    fn default() -> Self {
        Self {
            steps: [RawStep { note: 60, length: 0.5, velocity: 0.5, ..Default::default() }; 32],
            at: [StepAt::default(); 32],
            length_at: 0,
            length: 16,
            bpm: 125.0,
            shuffle: 0.0,
            gate_length: 0.66,
            internal_bpm: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ProgramFields {
    patch: i32,
    sequence: i32,
    transpose: i32,
}

#[derive(Debug)]
struct Parsed {
    usable: bool,
    version: i32,
    program: i32,
    edit_program: i32,
    follow: bool,
    seq_transpose: f32,
    sequencer_mode: i32,
    engine: i32,
    oversampling: i32,
    programs: [ProgramFields; 128],
    sequences: Vec<Sequence>,
    engine_at: usize,
    sequencer_mode_at: usize,
    program_at: usize,
    program_fields_at: [usize; 128],
    stored_at: [usize; 128],
    working_at: [usize; 128],
    patch_name_at: [usize; 128],
    working_name_at: [usize; 128],
    sequence_name_at: [usize; 128],
    patch_names: [String; 128],
    sequence_names: [String; 128],
}

impl Default for Parsed {
    fn default() -> Self {
        Self {
            usable: false,
            version: 0,
            program: 0,
            edit_program: 0,
            follow: false,
            seq_transpose: 0.0,
            sequencer_mode: 0,
            engine: 0,
            oversampling: 4,
            programs: [ProgramFields::default(); 128],
            sequences: Vec::new(),
            engine_at: 0,
            sequencer_mode_at: 0,
            program_at: 0,
            program_fields_at: [0; 128],
            stored_at: [0; 128],
            working_at: [0; 128],
            patch_name_at: [0; 128],
            working_name_at: [0; 128],
            sequence_name_at: [0; 128],
            patch_names: std::array::from_fn(|_| String::new()),
            sequence_names: std::array::from_fn(|_| String::new()),
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        if self.at + n > self.b.len() {
            self.ok = false;
            return vec![0u8; n];
        }
        let out = self.b[self.at..self.at + n].to_vec();
        self.at += n;
        out
    }
    fn get_i16(&mut self) -> i16 {
        i16::from_le_bytes(self.bytes(2).try_into().unwrap())
    }
    fn get_i32(&mut self) -> i32 {
        i32::from_le_bytes(self.bytes(4).try_into().unwrap())
    }
    fn get_u32(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes(4).try_into().unwrap())
    }
    fn get_u64(&mut self) -> u64 {
        u64::from_le_bytes(self.bytes(8).try_into().unwrap())
    }
    fn get_i8(&mut self) -> i8 {
        self.bytes(1)[0] as i8
    }
    fn get_u8(&mut self) -> u8 {
        self.bytes(1)[0]
    }
    fn get_f32(&mut self) -> f32 {
        f32::from_le_bytes(self.bytes(4).try_into().unwrap())
    }
    fn get_f64(&mut self) -> f64 {
        f64::from_le_bytes(self.bytes(8).try_into().unwrap())
    }
    fn skip_string(&mut self) {
        let n = self.get_i32();
        if n < 0 || self.at + n as usize > self.b.len() {
            self.ok = false;
        } else {
            self.at += n as usize;
        }
    }
    fn string(&mut self) -> String {
        let n = self.get_i32();
        if n < 0 || self.at + n as usize > self.b.len() {
            self.ok = false;
            return String::new();
        }
        let raw = &self.b[self.at..self.at + n as usize];
        self.at += n as usize;
        let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
        String::from_utf8_lossy(&raw[..end]).into_owned()
    }
}

/// `parseState`: the wrapper chunks (version 1–2) hold chunk 2, the engine stream (version 1…5): program and edit
/// program, 128 programs, 128 patch pairs (stored, working), 128 sequences of 32 steps, then the tail.
fn parse_state(s: &[u8]) -> Parsed {
    let mut st = Parsed::default();
    let mut r = Reader { b: s, at: 0, ok: true };
    let wrapper_version = r.get_u32(); // the presets carry 1, FL 2026 saves 2; the wrapper refuses > 2
    if !(1..=2).contains(&wrapper_version) {
        return st;
    }
    let (mut engine_at, mut engine_end) = (0usize, 0usize);
    while r.ok && r.at + 12 <= s.len() {
        let id = r.get_u32();
        let n = r.get_u64();
        if n as usize > s.len() - r.at {
            return st;
        }
        if id == 2 {
            engine_at = r.at;
            engine_end = r.at + n as usize;
        }
        r.at += n as usize;
    }
    if engine_at == 0 {
        return st;
    }
    st.engine_at = engine_at;
    let mut e = Reader { b: s, at: engine_at, ok: true };
    e.get_u32();
    let n = e.get_u64();
    if !e.ok || e.at + n as usize != engine_end {
        return st;
    }
    st.version = e.get_i16() as i32;
    if !(1..=5).contains(&st.version) {
        return st;
    }
    st.program_at = e.at;
    st.program = e.get_i32();
    st.edit_program = e.get_i32();
    st.follow = e.get_u8() != 0;
    for (k, p) in st.programs.iter_mut().enumerate() {
        e.get_i16();
        e.skip_string();
        st.program_fields_at[k] = e.at;
        p.sequence = e.get_i32();
        p.patch = e.get_i32();
        p.transpose = e.get_i32();
    }
    st.sequences = (0..128).map(|_| Sequence::default()).collect();
    for k in 0..128 {
        for c in 0..2 {
            if c == 0 {
                st.patch_name_at[k] = e.at;
            } else {
                st.working_name_at[k] = e.at;
            }
            let name = e.string();
            if c == 0 {
                st.patch_names[k] = name;
            }
            if c == 0 {
                st.stored_at[k] = e.at;
            } else {
                st.working_at[k] = e.at;
            }
            for _ in 0..100 {
                e.get_f32();
            }
        }
    }
    for (k, q) in st.sequences.iter_mut().enumerate() {
        let ver = e.get_i16();
        st.sequence_name_at[k] = e.at;
        st.sequence_names[k] = e.string();
        e.get_i16();
        q.length_at = e.at;
        q.length = e.get_i32();
        for (stp, at) in q.steps.iter_mut().zip(q.at.iter_mut()) {
            at.version = e.at;
            let sv = e.get_i16();
            at.slide = e.at;
            stp.slide = e.get_i8() > 0;
            at.note = e.at;
            stp.note = e.get_i32();
            at.gate = e.at;
            stp.gate = e.get_i8() > 0;
            stp.length = e.get_f64();
            stp.velocity = e.get_f32();
            if sv == 1 {
                at.accent = e.at;
                stp.accent = e.get_i8() > 0;
            }
            at.end = e.at;
        }
        q.bpm = e.get_f64();
        q.internal_bpm = e.get_i8() > 0;
        q.shuffle = e.get_f64();
        q.gate_length = 0.66;
        if ver > 0 {
            q.gate_length = e.get_f64();
        }
    }
    st.sequencer_mode_at = e.at;
    st.sequencer_mode = if e.get_i32() != 0 { 4 } else { 0 };
    if st.version >= 2 {
        st.seq_transpose = e.get_i32() as f32;
        e.get_i32();
        e.get_i32();
        e.get_i32();
    }
    if st.version >= 3 {
        st.oversampling = e.get_i32();
    }
    st.engine = 0;
    if st.version >= 5 {
        st.engine = e.get_i32();
    }
    st.usable = e.ok && e.at == engine_end && (0..128).contains(&st.program) && (0..128).contains(&st.edit_program);
    for p in &st.programs {
        if !(0..128).contains(&p.patch) || !(0..128).contains(&p.sequence) {
            st.usable = false;
        }
    }
    st
}

fn peek_i32(b: &[u8], at: usize) -> i32 {
    b.get(at..at + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap())).unwrap_or(0)
}
fn peek_u64(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap())).unwrap_or(0)
}
fn peek_f32(b: &[u8], at: usize) -> f32 {
    b.get(at..at + 4).map(|s| f32::from_le_bytes(s.try_into().unwrap())).unwrap_or(0.0)
}
fn poke_i32(b: &mut [u8], at: usize, v: i32) {
    if let Some(s) = b.get_mut(at..at + 4) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}
fn poke_i16(b: &mut [u8], at: usize, v: i16) {
    if let Some(s) = b.get_mut(at..at + 2) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}
fn poke_u64(b: &mut [u8], at: usize, v: u64) {
    if let Some(s) = b.get_mut(at..at + 8) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}
fn poke_f32(b: &mut [u8], at: usize, v: f32) {
    if let Some(s) = b.get_mut(at..at + 4) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}
fn poke_i8(b: &mut [u8], at: usize, v: i8) {
    if let Some(s) = b.get_mut(at..at + 1) {
        s[0] = v as u8;
    }
}
fn poke_u8(b: &mut [u8], at: usize, v: u8) {
    if let Some(s) = b.get_mut(at..at + 1) {
        s[0] = v;
    }
}

fn saved_sequence<'a>(st: &'a Parsed) -> &'a Sequence {
    &st.sequences[st.programs[st.edit_program as usize].sequence as usize]
}

/// `transistorBassStateUsable`: a state the engine can read (wrapper 1–2, engine stream 1…5, exact length).
pub fn state_usable(state: &[u8]) -> bool {
    parse_state(state).usable
}

/// `transistorBassOversampling`: the state's oversampling field (0 when unusable).
pub fn oversampling_of(state: &[u8]) -> i32 {
    let st = parse_state(state);
    if st.usable { st.oversampling } else { 0 }
}

/// `transistorBassIsFlm`: a Transistor Bass channel carrying FL Studio Mobile's module marker (modelParams[0] ≥ 0.5).
pub fn is_flm(channel: &ChannelDef) -> bool {
    channel.instrument == InstrumentKind::Transistorbass
        && channel.model_params.first().copied().unwrap_or(0.0) >= 0.5
}

/// `transistorBassParamOffset`: the byte offset of patch parameter `index` (0…41) of the edit program's working
/// patch, or −1.
pub fn param_offset(state: &[u8], index: i32) -> i32 {
    if !(0..42).contains(&index) {
        return -1;
    }
    let st = parse_state(state);
    if !st.usable {
        return -1;
    }
    (st.working_at[st.programs[st.edit_program as usize].patch as usize] + 4 * index as usize) as i32
}

/// `transistorBassWriteState`: engine stream version 5, program 60 shown, 128 programs (program k = patch k +
/// sequence k), every patch the given 42 values (the other 58 of each 100 are 0), every sequence 16 empty steps at
/// C5. With a `sequence`: its steps as sequence 60 with the sequencer on, and every program = patch 60 +
/// sequence 60 transposed by its key. Wrapper version 2 around it.
pub fn write_state(patch: &[f32; 42], oversampling: i32, engine: i32, sequence: &[ProgramStep]) -> Vec<u8> {
    let shared = !sequence.is_empty();
    let mut e: Vec<u8> = Vec::new();
    let empty_name = |e: &mut Vec<u8>| {
        e.extend_from_slice(&1i32.to_le_bytes());
        e.push(0);
    };
    e.extend_from_slice(&5i16.to_le_bytes());
    e.extend_from_slice(&60i32.to_le_bytes());
    e.extend_from_slice(&60i32.to_le_bytes());
    e.push(0);
    for k in 0..128i32 {
        e.extend_from_slice(&0i16.to_le_bytes());
        empty_name(&mut e);
        e.extend_from_slice(&(if shared { 60 } else { k }).to_le_bytes());
        e.extend_from_slice(&(if shared { 60 } else { k }).to_le_bytes());
        e.extend_from_slice(&(if shared { k - 60 } else { 0 }).to_le_bytes());
    }
    for _ in 0..128 {
        for _ in 0..2 {
            empty_name(&mut e);
            for i in 0..100 {
                let v = if i < patch.len() { patch[i] } else { 0.0f32 };
                e.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    for k in 0..128 {
        let drawn = shared && k == 60;
        e.extend_from_slice(&0i16.to_le_bytes());
        empty_name(&mut e);
        e.extend_from_slice(&0i16.to_le_bytes());
        let drawn_len = if drawn { 16.min(sequence.len()) } else { 16 };
        e.extend_from_slice(&(drawn_len as i32).to_le_bytes());
        for s in 0..32 {
            let mut step = ProgramStep { note: 60, ..Default::default() };
            if drawn && s < sequence.len() {
                step = sequence[s];
            }
            e.extend_from_slice(&1i16.to_le_bytes());
            e.push(step.slide as u8);
            e.extend_from_slice(&step.note.to_le_bytes());
            e.push(step.gate as u8);
            e.extend_from_slice(&0.0f64.to_le_bytes());
            e.extend_from_slice(&0.5f32.to_le_bytes());
            e.push(step.accent as u8);
        }
        e.extend_from_slice(&120.0f64.to_le_bytes());
        e.push(0);
        e.extend_from_slice(&0.0f64.to_le_bytes());
    }
    e.extend_from_slice(&(if shared { 4i32 } else { 0 }).to_le_bytes());
    e.extend_from_slice(&0i32.to_le_bytes());
    e.extend_from_slice(&0i32.to_le_bytes());
    e.extend_from_slice(&0.0f32.to_le_bytes());
    e.extend_from_slice(&1.0f32.to_le_bytes());
    e.extend_from_slice(&oversampling.to_le_bytes());
    e.extend_from_slice(&engine.to_le_bytes());

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&8u64.to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&((e.len() + 12) as u64).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(e.len() as u64).to_le_bytes());
    out.extend_from_slice(&e);
    out
}

/// `transistorBassFlmState`: FLM's 14 module values (0 Enable, 1 Waveform, 2 Cutoff, 3 Reso, 4 Env Mod, 5 Decay,
/// 6 Accent, 7 distortion on, 8 Drive HP, 9 Drive, 10 Drive Vol., 11 PW, 12 LFO Speed, 13 LFO->PW) on the desktop
/// patch that makes the same engine values (Drive squared on the desktop, so FLM's is square-rooted; FLM's fixed
/// volume / high-pass / min-decay / tone / clicks; tuning 1 puts a key on FLM's pitch) at oversampling 1. Empty
/// with fewer than 14 values.
pub fn flm_state(flm: &[f32]) -> Vec<u8> {
    if flm.len() < 14 {
        return Vec::new();
    }
    let v = |k: usize| {
        let x = flm[k];
        if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 }
    };
    let j: [f32; 42] = [
        1.0, v(1), v(2), 0.0, v(3), v(4), v(5), v(6), 1.0 / 3.0, 0.5, 0.5, v(11), v(12), v(13), 0.0, 0.1997, 1.0, 0.25, 0.0,
        0.4966, 1.0, 0.3025, 0.0103, 0.4959, 0.8344, 0.4959, 0.695, v(7), v(8), v(9).sqrt(), 1.0, v(10), 0.0, 1.0, 0.4444,
        0.605, 0.045, 0.2534, 0.7625, 0.5003, 0.0, 0.0,
    ];
    write_state(&j, 1, 0, &[])
}

/// `transistorBassProgram`: the edit program's number, transpose, sequencer switch, sequence length and steps.
pub fn program_info(state: &[u8]) -> Option<ProgramInfo> {
    let st = parse_state(state);
    if !st.usable {
        return None;
    }
    let edited = &st.programs[st.edit_program as usize];
    let q = saved_sequence(&st);
    let mut steps = [ProgramStep::default(); 32];
    for (i, s) in q.steps.iter().enumerate() {
        steps[i] = ProgramStep { note: s.note, gate: s.gate, slide: s.slide, accent: s.accent };
    }
    Some(ProgramInfo {
        program: st.edit_program,
        transpose: edited.transpose,
        sequencer: st.sequencer_mode != 0,
        length: q.length,
        steps,
    })
}

/// `transistorBassSelectProgram`: the state's program and edit program become `program` (0…127), in place.
pub fn select_program(state: &mut Vec<u8>, program: i32) -> bool {
    let st = parse_state(state);
    if !st.usable || !(0..128).contains(&program) || st.program_at + 4 > state.len() {
        return false;
    }
    poke_i32(state, st.program_at, program);
    poke_i32(state, st.program_at + 4, program);
    true
}

/// `transistorBassBank`: the names, user counts, the shown program's patch/sequence, and whether its working patch
/// differs from the stored copy.
pub fn bank_info(state: &[u8]) -> Option<BankInfo> {
    let st = parse_state(state);
    if !st.usable {
        return None;
    }
    let mut out = BankInfo {
        patches: st.patch_names.clone(),
        sequences: st.sequence_names.clone(),
        patch_users: [0; 128],
        sequence_users: [0; 128],
        program: st.edit_program,
        patch: st.programs[st.edit_program as usize].patch,
        sequence: st.programs[st.edit_program as usize].sequence,
        edited: false,
    };
    for p in &st.programs {
        out.patch_users[p.patch as usize] += 1;
        out.sequence_users[p.sequence as usize] += 1;
    }
    let stored = st.stored_at[out.patch as usize];
    let working = st.working_at[out.patch as usize];
    out.edited = stored != 0
        && working != 0
        && stored + 400 <= state.len()
        && working + 400 <= state.len()
        && state[stored..stored + 400] != state[working..working + 400];
    Some(out)
}

fn copy_patch(state: &mut Vec<u8>, to_working: bool) -> bool {
    let st = parse_state(state);
    if !st.usable {
        return false;
    }
    let patch = st.programs[st.edit_program as usize].patch as usize;
    let (stored, working) = (st.stored_at[patch], st.working_at[patch]);
    if stored == 0 || working == 0 || stored + 400 > state.len() || working + 400 > state.len() {
        return false;
    }
    let (dst, src) = if to_working { (working, stored) } else { (stored, working) };
    let bytes: Vec<u8> = state[src..src + 400].to_vec();
    state[dst..dst + 400].copy_from_slice(&bytes);
    true
}

/// `transistorBassReadPatch`: the stored patch back into the working copy of the shown program.
pub fn read_patch(state: &mut Vec<u8>) -> bool {
    copy_patch(state, true)
}

/// `transistorBassWritePatch`: the working copy stored for the shown program.
pub fn write_patch(state: &mut Vec<u8>) -> bool {
    copy_patch(state, false)
}

/// Replaces the string at `at` (i32 length counting the terminating 0, then the bytes), growing or shrinking the
/// two chunk sizes that hold it.
fn replace_string(b: &mut Vec<u8>, st: &Parsed, at: usize, text: &str) -> bool {
    if at == 0 || at + 4 > b.len() || st.engine_at < 8 {
        return false;
    }
    let old_length = peek_i32(b, at).max(0) as usize;
    if at + 4 + old_length > b.len() {
        return false;
    }
    let mut clean = text.to_string();
    while clean.len() > 63 {
        clean.pop();
    }
    let mut bytes = clean.into_bytes();
    bytes.push(0);
    let new_length = bytes.len();
    let delta = new_length as i64 - old_length as i64;
    b.splice(at + 4..at + 4 + old_length, bytes);
    poke_i32(b, at, new_length as i32);
    let outer = (peek_u64(b, st.engine_at - 8) as i64).wrapping_add(delta) as u64;
    poke_u64(b, st.engine_at - 8, outer);
    let inner = (peek_u64(b, st.engine_at + 4) as i64).wrapping_add(delta) as u64;
    poke_u64(b, st.engine_at + 4, inner);
    true
}

/// `transistorBassRename`: renames patch / sequence `index` (both copies of a patch), in place; the state grows or
/// shrinks and must stay readable.
pub fn rename(state: &mut Vec<u8>, patch: bool, index: i32, name: &str) -> bool {
    if !(0..128).contains(&index) {
        return false;
    }
    let st = parse_state(state);
    if !st.usable {
        return false;
    }
    let mut next = state.clone();
    let ok = if patch {
        // the working copy's name first (it sits after the stored one: its offset stays valid)
        replace_string(&mut next, &st, st.working_name_at[index as usize], name)
            && replace_string(&mut next, &st, st.patch_name_at[index as usize], name)
    } else {
        replace_string(&mut next, &st, st.sequence_name_at[index as usize], name)
    };
    if !ok || !parse_state(&next).usable {
        return false;
    }
    *state = next;
    true
}

/// A sequence parameter's raw value in a parsed state (the C++ `seqValue`).
fn seq_value(st: &Parsed, index: i32) -> Option<f32> {
    if !st.usable {
        return None;
    }
    let q = saved_sequence(st);
    let edited = &st.programs[st.edit_program as usize];
    if index == SEQ_LENGTH {
        return Some(q.length.clamp(1, 16) as f32);
    }
    if index == SEQ_SEQUENCER {
        return Some(if st.sequencer_mode != 0 { 1.0 } else { 0.0 });
    }
    match index {
        PROG_PROGRAM => return Some(st.edit_program as f32),
        PROG_FOLLOW => return Some(if st.follow { 1.0 } else { 0.0 }),
        PROG_SEQUENCE => return Some(edited.sequence as f32),
        PROG_TRANSPOSE => return Some(edited.transpose.clamp(-48, 48) as f32),
        PROG_PATCH => return Some(edited.patch as f32),
        _ => {}
    }
    if index < SEQ_FIRST_STEP || index >= SEQ_FIRST_STEP + 5 * SEQ_STEPS {
        return None;
    }
    let stp = &q.steps[((index - SEQ_FIRST_STEP) / 5) as usize];
    Some(match (index - SEQ_FIRST_STEP) % 5 {
        0 => stp.note.clamp(0, 131) as f32,
        1 => (stp.note / 12).clamp(0, 10) as f32,
        2 => stp.gate as i32 as f32,
        3 => stp.slide as i32 as f32,
        _ => stp.accent as i32 as f32,
    })
}

/// Writes a sequence parameter in place (the C++ `seqWriteInPlace`); false when the state lacks the byte (a
/// version-0 step's accent).
fn seq_write_in_place(b: &mut [u8], st: &Parsed, index: i32, raw: f32) -> bool {
    if !st.usable || !raw.is_finite() {
        return false;
    }
    let q = saved_sequence(st);
    let v = raw.round() as i32; // std::lround: half away from zero
    if index == SEQ_LENGTH {
        poke_i32(b, q.length_at, v.clamp(1, 16));
        return true;
    }
    if index == SEQ_SEQUENCER {
        poke_i32(b, st.sequencer_mode_at, if v != 0 { 1 } else { 0 });
        return true;
    }
    let fields = st.program_fields_at[st.edit_program as usize];
    match index {
        PROG_PROGRAM => {
            poke_i32(b, st.program_at, v.clamp(0, 127));
            poke_i32(b, st.program_at + 4, v.clamp(0, 127));
            return true;
        }
        PROG_FOLLOW => {
            poke_u8(b, st.program_at + 8, if v != 0 { 1 } else { 0 });
            return true;
        }
        PROG_SEQUENCE => {
            if fields == 0 {
                return false;
            }
            poke_i32(b, fields, v.clamp(0, 127));
            return true;
        }
        PROG_PATCH => {
            if fields == 0 {
                return false;
            }
            poke_i32(b, fields + 4, v.clamp(0, 127));
            return true;
        }
        PROG_TRANSPOSE => {
            if fields == 0 {
                return false;
            }
            poke_i32(b, fields + 8, v.clamp(-48, 48));
            return true;
        }
        _ => {}
    }
    if index < SEQ_FIRST_STEP || index >= SEQ_FIRST_STEP + 5 * SEQ_STEPS {
        return false;
    }
    let k = ((index - SEQ_FIRST_STEP) / 5) as usize;
    let at = &q.at[k];
    match (index - SEQ_FIRST_STEP) % 5 {
        0 => {
            poke_i32(b, at.note, v.clamp(0, 131));
            true
        }
        1 => {
            poke_i32(b, at.note, (q.steps[k].note.clamp(0, 131) % 12 + 12 * v.clamp(0, 10)).min(131));
            true
        }
        2 => {
            poke_i8(b, at.gate, i8::from(v != 0));
            true
        }
        3 => {
            poke_i8(b, at.slide, i8::from(v != 0));
            true
        }
        _ => {
            if at.accent == 0 {
                return false;
            }
            poke_i8(b, at.accent, i8::from(v != 0));
            true
        }
    }
}

/// A version-0 step becomes version 1 with its accent byte: one byte more in the engine's chunk and in the
/// wrapper's chunk holding it (the C++ `addAccentByte`).
fn add_accent_byte(b: &mut Vec<u8>, st: &Parsed, step: usize, on: bool) -> bool {
    if step >= 32 {
        return false;
    }
    let at = &saved_sequence(st).at[step];
    if at.accent != 0 || at.end == 0 || st.engine_at < 8 || at.end > b.len() {
        return false;
    }
    b.insert(at.end, on as u8);
    poke_i16(b, at.version, 1);
    let outer = peek_u64(b, st.engine_at - 8).wrapping_add(1);
    poke_u64(b, st.engine_at - 8, outer);
    let inner = peek_u64(b, st.engine_at + 4).wrapping_add(1);
    poke_u64(b, st.engine_at + 4, inner);
    true
}

/// Any parameter's raw value: patch knobs (0…41) read from the edit program's working patch, clamped to 0…1 with
/// non-finite as 0; sequence and program-row parameters as `seqValue` (the C++ `tbValue`).
pub fn param_value(state: &[u8], index: i32) -> Option<f32> {
    if (0..42).contains(&index) {
        let at = param_offset(state, index);
        if at < 0 {
            return None;
        }
        let v = peek_f32(state, at as usize);
        return Some(if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
    }
    seq_value(&parse_state(state), index)
}

/// Writes any parameter in place (the C++ `tbSetValue`): a patch knob at its offset, a sequence parameter where
/// the bytes exist, or a version-0 step's accent by growing the state by its byte.
pub fn set_param_value(state: &mut Vec<u8>, index: i32, raw: f32) -> bool {
    if (0..42).contains(&index) {
        let at = param_offset(state, index);
        if at < 0 || !raw.is_finite() {
            return false;
        }
        poke_f32(state, at as usize, raw);
        return true;
    }
    let st = parse_state(state);
    if seq_write_in_place(state, &st, index, raw) {
        return true;
    }
    let field = (index - SEQ_FIRST_STEP) % 5;
    st.usable
        && index >= SEQ_FIRST_STEP
        && field == 4
        && raw.is_finite()
        && add_accent_byte(state, &st, ((index - SEQ_FIRST_STEP) / 5) as usize, raw >= 0.5)
}

/// `transistorBassClearSequence`: gates, slides and accents off, notes C5, on the shown program's sequence.
pub fn clear_sequence(state: &mut Vec<u8>) -> bool {
    let st = parse_state(state);
    if !st.usable {
        return false;
    }
    for i in 0..SEQ_STEPS {
        let base = SEQ_FIRST_STEP + 5 * i;
        seq_write_in_place(state, &st, base, 60.0);
        seq_write_in_place(state, &st, base + 2, 0.0);
        seq_write_in_place(state, &st, base + 3, 0.0);
        seq_write_in_place(state, &st, base + 4, 0.0); // (a version-0 step has no accent: already off)
    }
    true
}

/// `transistorBassShiftSequence`: every step of the shown program's sequence moved by `octaves` (wrapped into
/// 0…131).
pub fn shift_sequence(state: &mut Vec<u8>, octaves: i32) -> bool {
    let st = parse_state(state);
    if !st.usable {
        return false;
    }
    let q = saved_sequence(&st);
    for i in 0..SEQ_STEPS as usize {
        let note = q.steps[i].note.clamp(0, 131);
        let mut next = note + 12 * octaves;
        while next > 131 {
            next -= 12;
        }
        while next < 0 {
            next += 12;
        }
        seq_write_in_place(state, &st, SEQ_FIRST_STEP + 5 * i as i32, next as f32);
    }
    true
}

/// `transistorBassSequenceNotes`: the shown program's sequence as notes — one per gated step at the step's start
/// (16ths at `song_tempo`, or the sequence's own BPM; shuffle delays the odd steps), key = note + transpose,
/// lasting the sequence's gate length (0.66 of a step) or, for a slide, until the next gated step plus an eighth
/// of a step. Velocity 1.0 on an accent (≥ 110 of 127), else 0.78. Returns the notes and the sequence length in
/// ticks (0 and no notes when unreadable).
pub fn sequence_notes(state: &[u8], song_tempo: f64) -> (Vec<Note>, i64) {
    let st = parse_state(state);
    if !st.usable {
        return (Vec::new(), 0);
    }
    let pr = &st.programs[st.edit_program as usize];
    let q = saved_sequence(&st);
    let length = q.length.clamp(1, q.steps.len() as i32);
    let tempo = if song_tempo > 0.0 { song_tempo } else { 120.0 };
    let per_step = TICKS_PER_STEP as f64 * (if q.internal_bpm && q.bpm > 0.0 { tempo / q.bpm } else { 1.0 });
    let sw = -q.shuffle * 0.5 + 1.0;
    let odd_start = if sw >= 1.0 { 1.0 / sw } else { 1.0 + (1.0 - sw) / (2.0 - sw) };
    let start_of = |step: i32| (step & !1) as f64 + if step & 1 != 0 { odd_start } else { 0.0 };
    let ticks = |steps: f64| (steps * per_step).round() as i64;
    let mut out = Vec::new();
    for i in 0..length {
        let s = &q.steps[i as usize];
        if !s.gate {
            continue;
        }
        let start = ticks(start_of(i));
        let mut end = start_of(i) + q.gate_length;
        if s.slide {
            let mut next = i + 1;
            while next < length && !q.steps[next as usize].gate {
                next += 1;
            }
            end = if next < length { start_of(next) + 0.125 } else { length as f64 };
        }
        out.push(Note {
            channel: 0,
            key: (s.note + pr.transpose).clamp(0, 127),
            start,
            length: (ticks(end) - start).max(1),
            velocity: if s.accent { 1.0 } else { 0.78 },
            ..Note::default()
        });
    }
    (out, ticks(length as f64))
}

/// The parameter table (the 42 patch floats) and the sequence steps of a saved state, in the bank's step form
/// (a gated-off step reads as note −1, a rest).
pub fn table_and_steps(state: &[u8]) -> Option<(ParamTable, Vec<Step>)> {
    let info = program_info(state)?;
    let mut pairs = Vec::with_capacity(COUNT);
    for i in 0..COUNT as i32 {
        pairs.push((i, peek_f32(state, param_offset(state, i) as usize)));
    }
    let steps = info
        .steps
        .iter()
        .take(16)
        .map(|s| Step { note: if s.gate { s.note } else { -1 }, slide: s.slide, accent: s.accent })
        .collect();
    Some((ParamTable::from_pairs(pairs), steps))
}

fn make(
    name: &str,
    category: &str,
    engine: i32,
    values: &[(Param, f32)],
    tags: &[&str],
    steps: &[Step],
) -> BankPreset {
    let mut p = base();
    for &(i, v) in values {
        p[i as usize] = v;
    }
    // the C++ make(): the patch as a state at 4x oversampling, the steps as sequence 60 (a rest is a gated-off
    // C5), then patch 60 renamed to the preset — and sequence 60 too when the preset carries steps.
    let sequence: Vec<ProgramStep> = steps
        .iter()
        .map(|s| ProgramStep { note: if s.note < 0 { 60 } else { s.note }, gate: s.note >= 0, slide: s.slide, accent: s.accent })
        .collect();
    let mut state = write_state(&p, 4, engine, &sequence);
    let _ = rename(&mut state, true, 60, name); // (program 60 = patch 60 is the one shown and played)
    if !sequence.is_empty() {
        let _ = rename(&mut state, false, 60, name);
    }
    let params = ParamTable::from_pairs((0..COUNT).map(|i| (i as i32, p[i])));
    BankPreset::new(name, category, tags.iter().map(|s| (*s).to_owned()).collect(), params, move |c: &mut ChannelDef| {
        set_plugin_state(c, state.clone());
        c.model_params.clear();
        own_path_if_empty(c, InstrumentKind::Transistorbass);
    })
}

/// `lynx::banks::transistorBassBank`.
pub fn bank() -> Vec<BankPreset> {
    use Param::*;
    let v1 = 0;
    let extended = 1;
    let tb303 = 2;
    let step = |note: i32, slide: bool, accent: bool| Step { note, slide, accent };
    vec![
        make("Acid Line", "Acid", tb303, &[(Cutoff, 0.45), (Resonance, 0.72), (EnvMod, 0.62), (Decay, 0.35), (Accent, 0.7)], &["303", "saw"], &[]),
        make("Squelch Box", "Acid", tb303, &[(Cutoff, 0.3), (Resonance, 0.92), (EnvMod, 0.8), (Decay, 0.28), (Accent, 0.85)], &["303", "resonant"], &[]),
        make("Hollow Acid", "Acid", tb303, &[(Waveform, 0.0), (Cutoff, 0.42), (Resonance, 0.78), (EnvMod, 0.6), (Decay, 0.4)], &["square"], &[]),
        make("Rubber Bite", "Acid", extended, &[(Cutoff, 0.35), (Resonance, 0.65), (EnvMod, 0.75), (Decay, 0.2), (Accent, 0.9)], &["short"], &[]),
        make("Silver Lead", "Acid", extended, &[(Tuning, 1.0), (Cutoff, 0.5), (Resonance, 0.75), (EnvMod, 0.4), (Decay, 0.55), (DelayOn, 1.0)], &["lead"], &[]),
        make("Rust Acid", "Driven", v1, &[(Cutoff, 0.4), (Resonance, 0.7), (EnvMod, 0.6), (DistOn, 1.0), (Drive, 0.34), (DistVolume, 0.90)], &["distortion"], &[]),
        make("Wall of Rat", "Driven", extended, &[(Cutoff, 0.5), (Resonance, 0.6), (EnvMod, 0.5), (DistOn, 1.0), (Drive, 0.50), (DistTone, 0.45), (DistVolume, 1.00)], &["distortion", "hard"], &[]),
        make("Fuzz Square", "Driven", tb303, &[(Waveform, 0.0), (Cutoff, 0.5), (Resonance, 0.55), (DistOn, 1.0), (Drive, 0.40), (DistVolume, 0.75)], &["distortion", "square"], &[]),
        make("Screamer Echo", "Driven", extended, &[(Tuning, 1.0), (Cutoff, 0.45), (Resonance, 0.85), (EnvMod, 0.6), (DistOn, 1.0), (Drive, 0.40), (DistVolume, 1.00), (DelayOn, 1.0), (DelayFeedback, 0.5)], &["lead", "delay"], &[]),
        make("Round Bass", "Bass", extended, &[(Volume, 1.0), (Cutoff, 0.36), (Resonance, 0.1), (EnvMod, 0.3), (Decay, 0.5), (Accent, 0.3)], &["soft"], &[]),
        make("Deep Square", "Bass", extended, &[(Waveform, 0.0), (Cutoff, 0.25), (Resonance, 0.15), (EnvMod, 0.2), (Decay, 0.6)], &["sub"], &[]),
        make("Pluck Bass", "Bass", extended, &[(Cutoff, 0.22), (Resonance, 0.3), (EnvMod, 0.6), (Decay, 0.18), (MinDecay, 0.2)], &["short"], &[]),
        make("Half Saw", "Bass", extended, &[(Waveform, 0.5), (Cutoff, 0.42), (Resonance, 0.25), (EnvMod, 0.35)], &["mixed"], &[]),
        make("Open Saw", "Bass", extended, &[(Volume, 0.6), (Cutoff, 0.8), (Resonance, 0.1), (EnvMod, 0.2), (Decay, 0.7)], &["bright"], &[]),
        make("Wide Pulse", "Bass", extended, &[(Volume, 0.6), (Waveform, 0.0), (PulseWidth, 0.55), (LfoRate, 0.12), (LfoToPw, 0.7), (Cutoff, 0.5), (Resonance, 0.2)], &["pwm"], &[]),
        make("Thin Reed", "Lead", extended, &[(Tuning, 1.0), (Waveform, 0.0), (PulseWidth, 0.8), (Cutoff, 0.6), (Resonance, 0.35), (HighPass, 0.5)], &["pwm"], &[]),
        make("Plate Lead", "Lead", extended, &[(Tuning, 1.0), (Cutoff, 0.55), (Resonance, 0.45), (EnvMod, 0.3), (Decay, 0.6), (ReverbOn, 1.0), (RvWet, 0.58), (RvDecay, 0.15)], &["reverb"], &[]),
        make("Dub Drop", "Lead", extended, &[(Cutoff, 0.35), (Resonance, 0.5), (EnvMod, 0.5), (DelayOn, 1.0), (DelayFeedback, 0.65), (DelayAmount, 0.5), (ReverbOn, 1.0)], &["delay", "dub"], &[]),
        make("Transistor Square", "303 Pulse", tb303, &[(Waveform, 0.0), (Pulse303, 1.0), (Cutoff, 0.45), (Resonance, 0.7), (EnvMod, 0.55)], &["303", "pulse"], &[]),
        make("Square Growl", "303 Pulse", v1, &[(Waveform, 0.0), (Pulse303, 1.0), (Cutoff, 0.38), (Resonance, 0.8), (EnvMod, 0.7), (DistOn, 1.0), (Drive, 0.28), (DistVolume, 0.80)], &["303", "pulse", "distortion"], &[]),
        make("Pulse and Saw", "303 Pulse", tb303, &[(Volume, 1.0), (Waveform, 0.5), (Pulse303, 1.0), (Cutoff, 0.5), (Resonance, 0.5)], &["303", "pulse"], &[]),
        make(
            "Warehouse Run",
            "Sequence",
            tb303,
            &[(Volume, 0.6), (Cutoff, 0.4), (Resonance, 0.78), (EnvMod, 0.6), (Decay, 0.3), (Accent, 0.8)],
            &["sequence"],
            &[
                step(60, false, false), step(60, false, true), step(72, true, false), step(60, false, false),
                step(-1, false, false), step(63, false, false), step(60, true, false), step(58, false, false),
                step(60, false, true), step(-1, false, false), step(60, false, false), step(67, true, true),
                step(60, false, false), step(72, false, false), step(-1, false, false), step(58, true, false),
            ],
        ),
        make(
            "Night Drive",
            "Sequence",
            extended,
            &[(Volume, 0.6), (Waveform, 0.0), (Cutoff, 0.34), (Resonance, 0.45), (EnvMod, 0.45), (DelayOn, 1.0), (DelayAmount, 0.25)],
            &["sequence", "delay"],
            &[
                step(60, false, false), step(-1, false, false), step(60, false, false), step(60, false, true),
                step(-1, false, false), step(67, false, false), step(70, true, false), step(67, false, false),
                step(60, false, false), step(-1, false, false), step(58, false, false), step(60, false, true),
                step(-1, false, false), step(63, true, false), step(65, false, false), step(67, false, false),
            ],
        ),
    ]
}

fn factory() -> Vec<lynx_banks::Preset> {
    super::platform_presets(&bank())
}

/// Registers Transistor Bass's bank with the platform registry.
pub fn register() {
    super::register(InstrumentKind::Transistorbass, factory);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32_at(state: &[u8], at: i32) -> f32 {
        f32::from_le_bytes(state[at as usize..at as usize + 4].try_into().unwrap())
    }

    /// The C++ tests' minimal state (tests/Design168qTests.inc `design168q::tbassState`): version 5, program 3
    /// shown, program k = patch k + sequence k, patch floats 0.5, sequence steps note 48+i with gates on the even
    /// steps, slide on step 2, accent on step 4 (step version 1 only), sequencer on.
    fn tbass_state(step_version: i16, bpm: f64, own_bpm: bool, shuffle: f64) -> Vec<u8> {
        let mut e: Vec<u8> = Vec::new();
        e.extend_from_slice(&5i16.to_le_bytes());
        e.extend_from_slice(&3i32.to_le_bytes()); // the current program
        e.extend_from_slice(&3i32.to_le_bytes()); // the edit program
        e.push(0); // follow
        for k in 0..128i32 {
            e.extend_from_slice(&0i16.to_le_bytes());
            e.extend_from_slice(&0i32.to_le_bytes()); // empty name
            e.extend_from_slice(&k.to_le_bytes()); // sequence
            e.extend_from_slice(&k.to_le_bytes()); // patch
            e.extend_from_slice(&0i32.to_le_bytes()); // transpose
        }
        for _ in 0..256 {
            e.extend_from_slice(&0i32.to_le_bytes());
            for _ in 0..100 {
                e.extend_from_slice(&0.5f32.to_le_bytes());
            }
        }
        for k in 0..128 {
            e.extend_from_slice(&1i16.to_le_bytes());
            e.extend_from_slice(&0i32.to_le_bytes());
            e.extend_from_slice(&0i16.to_le_bytes());
            e.extend_from_slice(&16i32.to_le_bytes());
            for i in 0..32i32 {
                e.extend_from_slice(&step_version.to_le_bytes());
                e.push((i == 2) as u8); // slide
                e.extend_from_slice(&(48 + i).to_le_bytes()); // note
                e.push((i % 2 == 0) as u8); // gate
                e.extend_from_slice(&0.5f64.to_le_bytes());
                e.extend_from_slice(&0.75f32.to_le_bytes());
                if step_version == 1 {
                    e.push((i == 4) as u8); // accent
                }
            }
            e.extend_from_slice(&bpm.to_le_bytes());
            e.push(own_bpm as u8);
            e.extend_from_slice(&shuffle.to_le_bytes());
            e.extend_from_slice(&0.66f64.to_le_bytes());
            let _ = k;
        }
        e.extend_from_slice(&1i32.to_le_bytes()); // sequencer on
        for _ in 0..4 {
            e.extend_from_slice(&0i32.to_le_bytes());
        }
        e.extend_from_slice(&4i32.to_le_bytes()); // oversampling
        e.extend_from_slice(&0i32.to_le_bytes()); // engine
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes()); // chunk id 2: the engine
        out.extend_from_slice(&((12 + e.len()) as u64).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(e.len() as u64).to_le_bytes());
        out.extend_from_slice(&e);
        out
    }

    #[test]
    fn every_preset_applies_and_reads_back_its_table() {
        let bank = bank();
        assert_eq!(bank.len(), 23);
        // the engine variant per preset, in bank order (v1 / extended / TB-303)
        let engines = [2, 2, 2, 1, 1, 0, 1, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 0, 2, 2, 1];
        for (preset, engine) in bank.iter().zip(engines) {
            let mut channel = ChannelDef { instrument: InstrumentKind::Transistorbass, ..ChannelDef::default() };
            preset.apply(&mut channel);
            let state = channel.plugin_state.vec();
            // the C++ make(): a usable state at 4x oversampling, patch 60 renamed to the preset
            assert!(state_usable(&state), "{}", preset.name);
            assert_eq!(oversampling_of(&state), 4, "{}", preset.name);
            assert_eq!(parse_state(&state).engine, engine, "{}", preset.name);
            let info = bank_info(&state).unwrap();
            assert_eq!(info.patches[60], preset.name);
            assert_eq!(info.patch, 60);
            let (read, _steps) = table_and_steps(&state).unwrap();
            assert_eq!(read, preset.params, "{}", preset.name);
            assert_eq!(channel.sample_path, "lynxdata:transistorbass/1");
            assert!(channel.model_params.is_empty());
        }
        // the two sequence presets carry their steps (sequence 60 drawn, sequencer on, renamed too)
        let run = bank.iter().find(|p| p.name == "Warehouse Run").unwrap();
        let mut channel = ChannelDef { instrument: InstrumentKind::Transistorbass, ..ChannelDef::default() };
        run.apply(&mut channel);
        let state = channel.plugin_state.vec();
        let prog = program_info(&state).unwrap();
        assert!(prog.sequencer && prog.length == 16);
        assert_eq!(bank_info(&state).unwrap().sequences[60], "Warehouse Run");
        let (_t, steps) = table_and_steps(&state).unwrap();
        assert_eq!(steps.len(), 16);
        assert_eq!(steps[2], Step { note: 72, slide: true, accent: false });
        assert_eq!(steps[4].note, -1);
        assert_eq!(steps[11], Step { note: 67, slide: true, accent: true });
        // a preset without steps: sequencer off, sequence 60 unnamed
        let mut channel = ChannelDef::default();
        bank[0].apply(&mut channel);
        let state = channel.plugin_state.vec();
        assert!(!program_info(&state).unwrap().sequencer);
        assert!(bank_info(&state).unwrap().sequences[60].is_empty());
    }

    #[test]
    fn write_state_round_trips_through_the_parser() {
        // tests/FlmEngines190uTests.inc: usable at the written oversampling, the patch at the param offsets
        let mut patch = [0.0f32; COUNT];
        patch[0] = 0.5;
        patch[2] = 0.6;
        patch[4] = 0.7;
        patch[5] = 0.5;
        patch[6] = 0.5;
        patch[8] = 0.5;
        patch[9] = 0.5;
        for (rate, want) in [(4, 4), (1, 1)] {
            let s = write_state(&patch, rate, 0, &[]);
            assert!(state_usable(&s));
            assert_eq!(oversampling_of(&s), want);
            assert_eq!(f32_at(&s, param_offset(&s, 2)), 0.6);
            assert_eq!(param_offset(&s, 42), -1);
            assert_eq!(param_offset(&s, -1), -1);
        }
        let s = write_state(&patch, 4, 2, &[]);
        let prog = program_info(&s).unwrap();
        assert_eq!((prog.program, prog.transpose, prog.length), (60, 0, 16));
        assert!(!prog.sequencer);
        assert_eq!(prog.steps[0], ProgramStep { note: 60, gate: false, slide: false, accent: false });
        let bank = bank_info(&s).unwrap();
        assert!(bank.patch_users.iter().all(|&u| u == 1));
        assert!(bank.sequence_users.iter().all(|&u| u == 1));
        assert!(!bank.edited && bank.patches.iter().all(|n| n.is_empty()));
        // a truncated stream and junk are refused
        assert!(!state_usable(&s[..100]));
        assert!(!state_usable(&[1, 2, 3]));
        assert_eq!(oversampling_of(&[]), 0);
        assert!(program_info(&[]).is_none());
        assert!(bank_info(&[]).is_none());
    }

    #[test]
    fn a_shared_sequence_follows_the_key() {
        // the writer with a sequence: every program = patch 60 + sequence 60 transposed by its key - 60
        let patch = [0.25f32; COUNT];
        let seq = [
            ProgramStep { note: 60, gate: true, slide: false, accent: false },
            ProgramStep { note: 62, gate: true, slide: true, accent: true },
            ProgramStep { note: 60, gate: false, slide: false, accent: false },
        ];
        let mut s = write_state(&patch, 4, 1, &seq);
        let prog = program_info(&s).unwrap();
        assert!(prog.sequencer && prog.length == 3 && prog.transpose == 0);
        assert_eq!(prog.steps[1], seq[1]);
        assert_eq!(prog.steps[3], ProgramStep { note: 60, gate: false, slide: false, accent: false });
        let bank = bank_info(&s).unwrap();
        assert_eq!(bank.patch_users[60], 128);
        assert_eq!(bank.sequence_users[60], 128);
        assert!(select_program(&mut s, 37));
        let prog = program_info(&s).unwrap();
        assert_eq!((prog.program, prog.transpose), (37, 37 - 60));
        assert_eq!(prog.steps[1], seq[1]);
        assert!(!select_program(&mut s, 128));
        assert!(!select_program(&mut s, -1));
        let mut junk = vec![1u8, 2, 3];
        assert!(!select_program(&mut junk, 3));
    }

    #[test]
    fn renaming_patches_and_sequences_keeps_every_value() {
        // tests/Modal190mcTests.inc: the state stays readable, every value the same
        let mut s = write_state(&base(), 4, 2, &[]);
        assert!(rename(&mut s, true, 60, "My acid line"));
        assert!(rename(&mut s, false, 60, "Seq"));
        assert!(state_usable(&s));
        let bank = bank_info(&s).unwrap();
        assert_eq!(bank.patches[60], "My acid line");
        assert_eq!(bank.sequences[60], "Seq");
        for i in 0..42 {
            assert_eq!(param_value(&s, i), Some(base()[i as usize]), "param {i}");
        }
        // names are capped at 63 bytes (the C++ substr(0, 63)); a shorter rename shrinks the state back
        let long = "x".repeat(80);
        assert!(rename(&mut s, true, 61, &long));
        assert_eq!(bank_info(&s).unwrap().patches[61].len(), 63);
        let big = s.len();
        assert!(rename(&mut s, true, 61, "y"));
        assert!(s.len() < big && state_usable(&s));
        assert_eq!(bank_info(&s).unwrap().patches[61], "y");
        assert!(!rename(&mut s, true, 128, "nope"));
        let mut junk = vec![9u8; 32];
        assert!(!rename(&mut junk, false, 0, "nope"));
    }

    #[test]
    fn read_and_write_patch_move_the_working_copy() {
        // tests/Modal190mcTests.inc: a knob edit lights WRITE (edited), READ discards, WRITE keeps
        let mut patch = base();
        patch[2] = 0.4; // cutoff
        let mut s = write_state(&patch, 4, 0, &[]);
        assert!(!bank_info(&s).unwrap().edited);
        assert!(set_param_value(&mut s, 2, 0.9));
        assert!(bank_info(&s).unwrap().edited);
        let mut read = s.clone();
        assert!(read_patch(&mut read));
        assert_eq!(param_value(&read, 2), Some(0.4));
        assert!(!bank_info(&read).unwrap().edited);
        assert!(write_patch(&mut s));
        assert_eq!(param_value(&s, 2), Some(0.9));
        assert!(!bank_info(&s).unwrap().edited);
        let mut junk = vec![1u8, 2, 3];
        assert!(!read_patch(&mut junk) && !write_patch(&mut junk));
    }

    #[test]
    fn sequence_parameters_read_write_and_grow() {
        // tests/Design168qTests.inc (design168q2_transistor_bass_sequence_parameters), step versions 1 and 0
        let step = |i: i32, field: i32| SEQ_FIRST_STEP + 5 * i + field;
        for version in [1i16, 0] {
            let mut s = tbass_state(version, 125.0, false, 0.0);
            assert!(state_usable(&s), "version {version}");
            assert_eq!(param_value(&s, SEQ_LENGTH), Some(16.0));
            assert_eq!(param_value(&s, SEQ_SEQUENCER), Some(1.0));
            assert_eq!(param_value(&s, step(0, 0)), Some(48.0));
            assert_eq!(param_value(&s, step(0, 1)), Some(4.0));
            assert_eq!(param_value(&s, step(0, 2)), Some(1.0));
            assert_eq!(param_value(&s, step(1, 2)), Some(0.0));
            assert_eq!(param_value(&s, step(2, 3)), Some(1.0));
            assert_eq!(param_value(&s, step(4, 4)), Some(if version == 1 { 1.0 } else { 0.0 }));
            // the program row of the shown (edit) program 3
            assert_eq!(param_value(&s, PROG_PROGRAM), Some(3.0));
            assert_eq!(param_value(&s, PROG_PATCH), Some(3.0));
            assert_eq!(param_value(&s, PROG_SEQUENCE), Some(3.0));
            assert_eq!(param_value(&s, PROG_TRANSPOSE), Some(0.0));
            assert_eq!(param_value(&s, PROG_FOLLOW), Some(0.0));

            assert!(set_param_value(&mut s, step(5, 0), 62.0) && param_value(&s, step(5, 0)) == Some(62.0));
            assert!(set_param_value(&mut s, step(5, 1), 6.0) && param_value(&s, step(5, 0)) == Some(74.0));
            assert!(set_param_value(&mut s, step(1, 2), 1.0) && param_value(&s, step(1, 2)) == Some(1.0));
            assert!(set_param_value(&mut s, step(7, 3), 1.0) && param_value(&s, step(7, 3)) == Some(1.0));
            assert!(set_param_value(&mut s, SEQ_LENGTH, 12.0) && param_value(&s, SEQ_LENGTH) == Some(12.0));
            assert!(set_param_value(&mut s, SEQ_SEQUENCER, 0.0) && param_value(&s, SEQ_SEQUENCER) == Some(0.0));
            // accent: a version-0 step gains its accent byte (the state grows by one, still readable)
            let size = s.len();
            assert!(set_param_value(&mut s, step(9, 4), 1.0) && param_value(&s, step(9, 4)) == Some(1.0));
            assert_eq!(s.len(), size + if version == 0 { 1 } else { 0 });
            assert!(state_usable(&s));
            assert_eq!(param_value(&s, step(5, 0)), Some(74.0));
            assert_eq!(param_value(&s, SEQ_LENGTH), Some(12.0));
            assert!(set_param_value(&mut s, step(9, 4), 0.0) && param_value(&s, step(9, 4)) == Some(0.0));

            let prog = program_info(&s).unwrap();
            assert_eq!(prog.program, 3);
            assert_eq!(prog.length, 12);
            assert!(!prog.sequencer);
            assert_eq!(prog.steps[5].note, 74);
            assert!(prog.steps[7].slide);

            // octave buttons and CLEAR
            assert!(shift_sequence(&mut s, 1) && param_value(&s, step(0, 0)) == Some(60.0));
            assert!(shift_sequence(&mut s, -2) && param_value(&s, step(0, 0)) == Some(36.0));
            assert!(clear_sequence(&mut s));
            for i in 0..SEQ_STEPS {
                assert_eq!(param_value(&s, step(i, 0)), Some(60.0));
                assert_eq!(param_value(&s, step(i, 2)), Some(0.0));
                assert_eq!(param_value(&s, step(i, 3)), Some(0.0));
                assert_eq!(param_value(&s, step(i, 4)), Some(0.0));
            }
            assert!(state_usable(&s));
        }
        let mut broken = vec![1u8, 2, 3];
        assert!(!clear_sequence(&mut broken) && !shift_sequence(&mut broken, 1));
    }

    #[test]
    fn sequence_notes_follow_the_sequences_own_laws() {
        // tests/Leftovers190nrTests.inc (leftovers190nr_transistor_bass_sequence_as_notes)
        let step_ticks = TICKS_PER_STEP as i64;
        let s = tbass_state(1, 125.0, false, 0.0);
        let (notes, len) = sequence_notes(&s, 120.0);
        assert_eq!(len, 16 * step_ticks);
        assert_eq!(notes.len(), 8); // the gated (even) steps
        for (k, n) in notes.iter().enumerate() {
            let i = (2 * k) as i64;
            let step = k * 2;
            assert_eq!(n.start, i * step_ticks);
            assert_eq!(n.key, 48 + step as i32);
            assert_eq!(n.channel, 0);
            // step 2 slides into step 4; the rest last 0.66 of a step
            let want_len = if step == 2 { 2 * step_ticks + step_ticks / 8 } else { (0.66 * TICKS_PER_STEP as f64).round() as i64 };
            assert_eq!(n.length, want_len, "note {k}");
            assert_eq!(n.velocity, if step == 4 { 1.0 } else { 0.78 });
        }
        assert!(notes[1].start + notes[1].length > notes[2].start); // the slide overlaps: it glides

        // the program's transpose moves every key; the sequence length cuts the steps
        let mut s = tbass_state(1, 125.0, false, 0.0);
        assert!(set_param_value(&mut s, PROG_TRANSPOSE, 5.0));
        assert!(set_param_value(&mut s, SEQ_LENGTH, 7.0));
        let (notes, len) = sequence_notes(&s, 120.0);
        assert_eq!(len, 7 * step_ticks);
        assert_eq!(notes.len(), 4);
        assert_eq!(notes[3].key, 48 + 6 + 5);
        // a slide on the last gated step lasts to the end of the sequence
        assert!(set_param_value(&mut s, SEQ_FIRST_STEP + 5 * 6 + 3, 1.0));
        let (notes, _len) = sequence_notes(&s, 120.0);
        assert_eq!(notes.last().unwrap().start + notes.last().unwrap().length, 7 * step_ticks);
        // no gate on: nothing; no state: nothing
        for i in 0..16 {
            set_param_value(&mut s, SEQ_FIRST_STEP + 5 * i + 2, 0.0);
        }
        assert!(sequence_notes(&s, 120.0).0.is_empty());
        assert_eq!(sequence_notes(&[], 120.0), (Vec::new(), 0));

        // its own BPM: 240 against a 120 song plays twice as fast; switched off: the song's tempo
        let (notes, len) = sequence_notes(&tbass_state(1, 240.0, true, 0.0), 120.0);
        assert_eq!(len, 8 * step_ticks);
        assert_eq!(notes[1].start, step_ticks);
        let (notes, len) = sequence_notes(&tbass_state(1, 240.0, false, 0.0), 120.0);
        assert_eq!(len, 16 * step_ticks);
        assert_eq!(notes[1].start, 2 * step_ticks);

        // shuffle: in each pair the second step moves (sw = 1 - shuffle / 2)
        for (shuffle, want) in [(0.5f64, 1.2f64), (-0.5f64, 0.8f64)] {
            let mut s = tbass_state(1, 125.0, false, shuffle);
            assert!(set_param_value(&mut s, SEQ_FIRST_STEP + 5 + 2, 1.0)); // gate step 1 too
            let (notes, _len) = sequence_notes(&s, 120.0);
            assert_eq!(notes.len(), 9);
            assert_eq!(notes[0].start, 0);
            assert_eq!(notes[1].start, (want * TICKS_PER_STEP as f64).round() as i64);
            assert_eq!(notes[2].start, 2 * step_ticks);
        }
    }

    #[test]
    fn flm_state_is_the_desktop_patch_at_one_times() {
        // tests/FlmEngines190uTests.inc: FLM's k / 100 values on the desktop patch, Drive square-rooted
        let input = [1.0f32, 0.01, 0.02, 0.03, 0.04, 0.05, 0.06, 0.07, 0.08, 0.09, 0.10, 0.11, 0.12, 0.13];
        let s = flm_state(&input);
        assert!(state_usable(&s) && oversampling_of(&s) == 1);
        assert!(!program_info(&s).unwrap().sequencer);
        let expected: [(i32, f32); 22] = [
            (0, 1.0), (1, 0.01), (2, 0.02), (3, 0.0), (4, 0.03), (5, 0.04), (6, 0.05), (7, 0.06), (8, 1.0 / 3.0),
            (9, 0.5), (10, 0.5), (11, 0.11), (12, 0.12), (13, 0.13), (14, 0.0), (27, 0.07), (28, 0.08), (29, 0.3),
            (30, 1.0), (31, 0.10), (32, 0.0), (40, 0.0),
        ];
        for (j, v) in expected {
            let got = f32_at(&s, param_offset(&s, j));
            assert!((got - v).abs() < 1e-6, "param {j}: {got} != {v}");
        }
        assert_eq!(f32_at(&s, param_offset(&s, 41)), 0.0);
        assert!(flm_state(&[1.0, 0.0, 1.0]).is_empty());
        // the FLM marker: a Transistor Bass channel whose first model parameter is on
        let flm_channel = ChannelDef {
            instrument: InstrumentKind::Transistorbass,
            model_params: vec![1.0],
            ..ChannelDef::default()
        };
        assert!(is_flm(&flm_channel));
        assert!(!is_flm(&ChannelDef::default()));
    }

    #[test]
    fn the_registry_takes_the_bank() {
        register();
        assert!(lynx_platform::lynx_banks::has_bank(InstrumentKind::Transistorbass));
        let default = lynx_platform::lynx_banks::default_channel(InstrumentKind::Transistorbass, "Transistor Bass").unwrap();
        assert_eq!(default.instrument, InstrumentKind::Transistorbass);
    }
}
