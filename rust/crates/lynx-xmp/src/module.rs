//! Module data model shared by the loaders, the player and the mixer.

pub const MAX_CHANNELS: usize = 64;
pub const MAX_ENV_POINTS: usize = 32;
pub const MAX_KEYS: usize = 121;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub note: u8, // 0 = none, otherwise 1 + the period exponent note
    pub ins: u8,
    pub vol: u8, // volume column (0 = none)
    pub fxt: u8,
    pub fxp: u8,
    pub f2t: u8,
    pub f2p: u8,
}

#[derive(Clone, Debug, Default)]
pub struct Pattern {
    pub rows: usize,
    /// `tracks[channel][row]`
    pub tracks: Vec<Vec<Event>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Envelope {
    pub flg: u32,
    pub npt: usize,
    pub scl: i32,
    pub sus: usize,
    pub sue: usize,
    pub lps: usize,
    pub lpe: usize,
    pub data: [(i16, i16); MAX_ENV_POINTS],
}

pub const ENV_ON: u32 = 1;
pub const ENV_SUS: u32 = 2;
pub const ENV_LOOP: u32 = 4;
pub const ENV_FLT: u32 = 8;
pub const ENV_SLOOP: u32 = 16;
pub const ENV_CARRY: u32 = 32;

#[derive(Clone, Debug)]
pub struct Instrument {
    pub name: String,
    pub vol: i32,
    pub nsm: usize,
    pub rls: i32, // fadeout
    pub aei: Envelope,
    pub pei: Envelope,
    pub fei: Envelope,
    /// `map[key]` = sample index inside `samples` (-1 = none)
    pub map: [i16; MAX_KEYS],
    /// transpose per key (XM)
    pub xpo: [i8; MAX_KEYS],
    pub samples: Vec<usize>,
    /// sample-level tuning (XM finetune, S3M/IT c2spd-derived)
    pub fin: i32,
    pub xpo_inst: i32,
    /// IT new-note action: 0=cut, 1=continue, 2=note off, 3=fade
    pub nna: i32,
    /// IT duplicate-check type: 0=off, 1=note, 2=sample, 3=instrument
    pub dct: i32,
    /// IT duplicate-check action, converted to NNA actions (0=cut,2=off,3=fade)
    pub dca: i32,
    /// IT initial filter cutoff/resonance, raw file bytes (0x80 set flag)
    pub ifc: i32,
    pub ifr: i32,
    /// IT random volume/pan variation packed as C `sub->rvv`:
    /// low byte rv (volume swing 0..100), high byte rp (pan swing 0..64).
    pub rvv: i32,
    /// IT default pan 0..255 (dfp*4) or -1 = none
    pub dfp: i32,
    /// S3M OPL2 slot: header decoded, no PCM sample exists
    pub opl: bool,
    pub opl_regs: [u8; 12],
}

impl Default for Instrument {
    fn default() -> Self {
        Self {
            name: String::new(),
            vol: 64,
            nsm: 0,
            rls: 0,
            aei: Envelope::default(),
            pei: Envelope::default(),
            fei: Envelope::default(),
            map: [-1; MAX_KEYS],
            xpo: [0; MAX_KEYS],
            samples: Vec::new(),
            fin: 0,
            xpo_inst: 0,
            nna: 0,
            dct: 0,
            dca: 0,
            ifc: 0x80,
            ifr: 0x80,
            rvv: 0,
            dfp: -1,
            opl: false,
            opl_regs: [0; 12],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub name: String,
    /// signed 8/16-bit source samples, converted to i16
    pub data: Vec<i16>,
    pub len: usize,
    pub lps: usize,
    pub lpe: usize,
    pub flg: u32,
    pub c5spd: u32,
    pub vol: i32,
    pub pan: i32,
    /// IT sample global volume (header byte 17, clamped 0..64 in C subs).
    pub gvl: i32,
}

pub const SMP_16BIT: u32 = 1;
pub const SMP_LOOP: u32 = 2;
pub const SMP_BIDIR: u32 = 4;
pub const SMP_REVERSE: u32 = 8;
pub const SMP_FULL: u32 = 16;
pub const SMP_SLOOP: u32 = 32;
pub const SMP_SLOOP_BIDIR: u32 = 64;
pub const SMP_STEREO: u32 = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Mod,
    Xm,
    S3m,
    It,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PeriodMode {
    #[default]
    Amiga,
    Linear,
}

#[derive(Clone, Debug)]
pub struct Module {
    pub name: String,
    pub format: Format,
    pub chn: usize,
    pub pat: usize,
    pub ins: usize,
    pub smp: usize,
    pub trk: usize,
    pub ord: Vec<usize>,
    pub len: usize,
    pub rst: usize,
    pub spd: i32,
    pub bpm: i32,
    pub gvol: i32,
    pub gvolbase: i32,
    pub volbase: i32,
    pub c4rate: f64,
    pub period_mode: PeriodMode,
    pub patterns: Vec<Pattern>,
    pub instruments: Vec<Instrument>,
    pub samples: Vec<Sample>,
    /// channel default pan (0..255)
    pub chan_pan: [i32; MAX_CHANNELS],
    pub chan_vol: [i32; MAX_CHANNELS],
    pub chan_surround: [bool; MAX_CHANNELS],
    pub chan_mute: [bool; MAX_CHANNELS],
    pub linear: bool,
}

impl Default for Module {
    fn default() -> Self {
        Self {
            name: String::new(),
            format: Format::Mod,
            chn: 4,
            pat: 0,
            ins: 0,
            smp: 0,
            trk: 0,
            ord: Vec::new(),
            len: 0,
            rst: 0,
            spd: 6,
            bpm: 125,
            gvol: 64,
            gvolbase: 64,
            volbase: 64,
            c4rate: 8287.0,
            period_mode: PeriodMode::Amiga,
            patterns: Vec::new(),
            instruments: Vec::new(),
            samples: Vec::new(),
            chan_pan: [128; MAX_CHANNELS],
            chan_vol: [64; MAX_CHANNELS],
            chan_surround: [false; MAX_CHANNELS],
            chan_mute: [false; MAX_CHANNELS],
            linear: false,
        }
    }
}

impl Module {
    pub fn event(&self, pat: usize, chn: usize, row: usize) -> Event {
        self.patterns
            .get(pat)
            .and_then(|p| p.tracks.get(chn))
            .and_then(|t| t.get(row))
            .copied()
            .unwrap_or_default()
    }
}
