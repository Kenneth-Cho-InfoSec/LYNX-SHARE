//! Pure logic of `tools/CtlAudit.h`: the render comparison measures, the control flip, the
//! pattern's defaults and the audit's result records.
//!
//! The rendering half (`Player`, `render`, `audit`, `stillDead`) needs the instrument engines and
//! is not here.

use std::fmt;
use std::sync::Arc;

use lynx_core::song::channel::{ChannelDef, InstrumentKind};

/// The reading and writing callbacks a control's owner supplies (the C++ `std::function`s).
pub type ControlGet = Arc<dyn Fn(&ChannelDef) -> Option<f32> + Send + Sync>;
pub type ControlSet = Arc<dyn Fn(&mut ChannelDef, f32) -> bool + Send + Sync>;

/// One editor control of a channel: its range and the callbacks that read and write it.
#[derive(Clone)]
pub struct Control {
    pub index: i32,
    pub name: String,
    pub low: f32,
    pub high: f32,
    pub get: Option<ControlGet>,
    pub set: Option<ControlSet>,
    pub automatable: bool,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            index: 0,
            name: String::new(),
            low: 0.0,
            high: 1.0,
            get: None,
            set: None,
            automatable: true,
        }
    }
}

impl fmt::Debug for Control {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Control")
            .field("index", &self.index)
            .field("name", &self.name)
            .field("low", &self.low)
            .field("high", &self.high)
            .field("has_get", &self.get.is_some())
            .field("has_set", &self.set.is_some())
            .field("automatable", &self.automatable)
            .finish()
    }
}

impl Control {
    pub fn get(&self, d: &ChannelDef) -> Option<f32> {
        self.get.as_ref().and_then(|f| f(d))
    }

    /// The C++ `k.set (ctx, v)`'s success value: false when the owner supplied no setter.
    pub fn set(&self, d: &mut ChannelDef, v: f32) -> bool {
        match &self.set {
            Some(f) => f(d, v),
            None => false,
        }
    }
}

/// The hook the editor's knob runs after a successful set (the C++ `flAccess` global and
/// `natives::followControl`). The caller supplies it: loading FL's preset files is the engine half.
pub type FollowControl = Arc<dyn Fn(&mut ChannelDef, i32) + Send + Sync>;

/// The listed parameters (`core/ModelParams.h`) of the channel's engine, as the designed editor
/// builds its knobs. The C++ `modelControls`.
pub fn model_controls(c: &ChannelDef, follow: Option<&FollowControl>) -> Vec<Control> {
    use lynx_core::song::modelparams::{raw_value, set_raw_value, table_of};

    let mut out = Vec::new();
    let Some(table) = table_of(c.instrument) else {
        return out;
    };
    for p in &table.params {
        let index = p.index;
        let follow = follow.cloned();
        out.push(Control {
            index,
            name: p.name.clone(),
            low: p.low,
            high: p.high,
            get: Some(Arc::new(move |d: &ChannelDef| raw_value(d, index))),
            set: Some(Arc::new(move |d: &mut ChannelDef, raw: f32| {
                let ok = set_raw_value(d, index, raw);
                if ok {
                    if let Some(f) = &follow {
                        f(d, index); // (as the editor's knob does)
                    }
                }
                ok
            })),
            automatable: true,
        });
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    State,
    Live,
    Automation,
}

#[derive(Clone, Debug)]
pub struct Result {
    pub name: String,
    pub index: i32,
    pub from: f32,
    pub to: f32,
    pub state: f64,
    pub live: f64,
    pub automation: f64, // dB vs the unedited render (-300: no change)
    pub rebuilt: bool,   // the live edit replaced the instrument instead of configuring it
    pub automatable: bool,
}

impl Default for Result {
    fn default() -> Self {
        Self {
            name: String::new(),
            index: 0,
            from: 0.0,
            to: 0.0,
            state: -300.0,
            live: -300.0,
            automation: -300.0,
            rebuilt: false,
            automatable: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Report {
    pub base_peak: f64,
    pub noise: f64, // the unedited pattern rendered twice
    pub results: Vec<Result>,
}

impl Default for Report {
    fn default() -> Self {
        Self {
            base_peak: 0.0,
            noise: -300.0,
            results: Vec::new(),
        }
    }
}

pub const MOVED_DB: f64 = -100.0;

/// Relative RMS difference in dB (-300 = identical, 0 = as loud as the reference).
pub fn diff_db(a: &[f32], b: &[f32]) -> f64 {
    let mut e = 0.0f64;
    let mut n = 0.0f64;
    let len = a.len().min(b.len());
    for i in 0..len {
        let d = a[i] as f64 - b[i] as f64;
        e += d * d;
        n += b[i] as f64 * b[i] as f64;
    }
    if a.len() != b.len() {
        return 0.0;
    }
    if e == 0.0 {
        return -300.0;
    }
    10.0 * (e / n.max(1e-30)).log10()
}

pub fn peak(a: &[f32]) -> f64 {
    let mut p = 0.0f64;
    for &v in a {
        p = p.max(v.abs() as f64);
    }
    p
}

/// The far end of the control's range from its current value.
pub fn flipped(k: &Control, v: f32) -> f32 {
    if v - k.low > 0.5 * (k.high - k.low) {
        k.low
    } else {
        k.high
    }
}

pub fn moved(db: f64, noise: f64) -> bool {
    db > MOVED_DB.max(noise + 20.0)
}

/// The note pattern the audit plays.
#[derive(Clone, Debug)]
pub struct Pattern {
    pub keys: Vec<i32>,
    pub keys2: Vec<i32>, // a second chord after the edit
    pub second_block: i32,
    pub velocity: f32,
    pub rate: f64,
    pub held_blocks: i32,    // 512-sample blocks with the keys down
    pub release_blocks: i32, // then released
    pub edit_block: i32,     // the live / automation edit lands here
    pub bpm: f64,
    // round 173d2: the performance a control may need (defaults: none of it)
    pub bend: f32,           // the pitch wheel (semitones) from bend_block on
    pub channel_pitch: f32,  // the channel's PITCH knob (cents) from bend_block on
    pub bend_block: i32,
    pub mod_wheel: f32,      // CC 1 before the first note, >= 0 = sent
    pub release_velocity: f32, // the note-off velocity, >= 0 = sent
    pub offline: bool,       // rendered as an export
    pub first_off_block: i32, // >= 0: the first keys are released here
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            keys: vec![48, 60, 64, 67],
            keys2: vec![50, 62, 65, 69],
            second_block: 16,
            velocity: 0.8,
            rate: 44100.0,
            held_blocks: 40,
            release_blocks: 30,
            edit_block: 8,
            bpm: 120.0,
            bend: 0.0,
            channel_pitch: 0.0,
            bend_block: 12,
            mod_wheel: -1.0,
            release_velocity: -1.0,
            offline: false,
            first_off_block: -1,
        }
    }
}

/// The pattern for an engine: drum engines play their pads.
pub fn pattern_for(kind: InstrumentKind) -> Pattern {
    let mut p = Pattern::default();
    match kind {
        InstrumentKind::Drumaxx => {
            p.keys = vec![36, 37, 38, 42, 43, 44, 45, 49]; // (FL's Default Kit's pads, hit again after the edit)
            p.keys2 = p.keys.clone();
        }
        InstrumentKind::Drumpad | InstrumentKind::Bassdrum | InstrumentKind::Fruitkick => {
            p.keys = vec![60];
            p.keys2 = vec![60];
        }
        _ => {}
    }
    p
}

#[cfg(test)]
mod tests;
