//! Pure logic of `tools/FxAudit.h`: the audit's test programme, its measurements and the
//! classification of an effect's controls. The rendering half (`run`, `audit`) needs the effect
//! engines and is not here.
//!
//! Ported one-to-one from the C++: the programme generator, the RMS / spectral / stereo
//! measurements, `valuesToTest`, the name filters and the status text.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;

use lynx_core::song::mixer::EffectKind;

use crate::c_text::{atof, atoi};

pub const RATE: f64 = 44100.0;
pub const BLOCK_SIZE: usize = 512;
pub const MOVED_DB: f64 = -60.0;
pub const MAX_CHOICE_TEXTS: usize = 12;
pub const MAX_STEPPED_TEXTS: usize = 64;

mod hint_data;

// ---------------------------------------------------------------------------------------------
// the programme

/// The effect's input (`l`, `r`), the side-chain (`sc_l`, `sc_r`, a kick), the second side input
/// (`sc2_l`, `sc2_r`, a saw chord: a vocoder's carrier) and the frames per part.
#[derive(Clone, Debug, Default)]
pub struct Programme {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub sc_l: Vec<f32>,
    pub sc_r: Vec<f32>,
    pub sc2_l: Vec<f32>,
    pub sc2_r: Vec<f32>,
    pub segment: i32, // frames per part (drums, pad, mix), then a tail of silence
}

impl Programme {
    pub fn frames(&self) -> i32 {
        self.l.len() as i32
    }

    /// A steady pad (switch clicks are measured here).
    pub fn pad_middle(&self) -> i32 {
        self.segment + self.segment / 2
    }
}

/// The programme itself: drums, a sustained vocal-like pad and a full mix at -18 dBFS RMS, then a
/// tail of silence. The default is `programme(0.6, 0.25)`, as in the C++ header.
pub fn programme(segment_seconds: f64, tail_seconds: f64) -> Programme {
    let mut p = Programme::default();
    p.segment = (segment_seconds * RATE) as i32;
    let tail = (tail_seconds * RATE) as i32;
    let n = (3 * p.segment + tail) as usize;
    p.l = vec![0.0; n];
    p.r = vec![0.0; n];
    p.sc_l = vec![0.0; n];
    p.sc2_l = vec![0.0; n];

    let mut seed: u32 = 173;
    let mut noise = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) as f64 / 8388608.0 - 1.0) as f32
    };

    // drums: 16ths at 120 bpm (0.125 s): kick on 0 and 3, snare on 2 and 6, hats on every 16th
    let mut dl = vec![0.0f32; n];
    let mut dr = vec![0.0f32; n];
    let mut kick = vec![0.0f32; n];
    let step = (0.125 * RATE) as i32;
    let mut hp_state = 0.0f32;
    let mut prev = 0.0f32;
    let mut at = 0;
    while at < n as i32 - tail {
        let s16 = (at / step) % 8;
        for k in 0..(0.25 * RATE) as i32 {
            if at + k >= n as i32 {
                break;
            }
            let t = k as f64 / RATE;
            let mut v = 0.0f32;
            let mut side = 0.0f32;
            if s16 == 0 || s16 == 3 {
                let ph = 2.0 * PI * (50.0 * t + 100.0 * 0.04 * (1.0 - (-t / 0.04).exp()));
                let kv = ((ph.sin()) * (-t / 0.15).exp()) as f32;
                v += kv;
                kick[(at + k) as usize] += kv;
            }
            if s16 == 2 || s16 == 6 {
                let sn = (0.5 * noise() as f64 + 0.4 * (2.0 * PI * 200.0 * t).sin()) * (-t / 0.08).exp();
                v += sn as f32;
                side += 0.15 * noise() * (-t / 0.08).exp() as f32;
            }
            if k < (0.05 * RATE) as i32 {
                let w = noise();
                hp_state = 0.6 * (hp_state + w - prev); // a crude high-pass
                prev = w;
                let env = (-t / 0.02).exp() as f32;
                v += 0.25 * hp_state * env;
                side += 0.1 * hp_state * env * if s16 % 2 == 0 { 1.0 } else { -1.0 };
            }
            dl[(at + k) as usize] += v + side;
            dr[(at + k) as usize] += v - side;
        }
        at += step;
    }

    // the pad: an "ah" vowel chord (additive saws weighted by two formants), vibrato, detuned
    // between L and R, and an "s" (6-10 kHz noise) in its middle; a 55 Hz bass under the mix
    let mut pl = vec![0.0f32; n];
    let mut pr = vec![0.0f32; n];
    let mut carrier = vec![0.0f32; n];
    let notes = [220.0, 277.18, 329.63];
    let formant = |hz: f64| {
        let f = |c: f64, w: f64| (-0.5 * ((hz - c) / w).powf(2.0)).exp();
        0.15 + f(700.0, 180.0) + 0.6 * f(1200.0, 250.0) + 0.25 * f(2600.0, 400.0)
    };
    let mut phase = vec![0.0f64; 6 * 24];
    let mut bp1 = 0.0f32;
    let mut bp2 = 0.0f32;
    for i in 0..(n as i32 - tail) {
        let i = i as usize;
        let t = i as f64 / RATE;
        let vib = 1.0 + 0.004 * (2.0 * PI * 5.0 * t).sin();
        let mut l = 0.0f64;
        let mut r = 0.0f64;
        for v in 0..3usize {
            for h in 1..=24usize {
                let base = notes[v] * h as f64 * vib;
                if base > 0.45 * RATE {
                    break;
                }
                let g = formant(base) / h as f64;
                let p_l = v * 24 + h - 1;
                let p_r = 72 + v * 24 + h - 1;
                phase[p_l] += 2.0 * PI * base / RATE;
                phase[p_r] += 2.0 * PI * base * 1.003 / RATE;
                l += g * phase[p_l].sin();
                r += g * phase[p_r].sin();
            }
        }
        let env = 1.0f64.min(t * 40.0);
        pl[i] = (l * env) as f32;
        pr[i] = (r * env) as f32;
        // the carrier: a plain saw chord
        let mut c = 0.0f64;
        for f in notes {
            c += 2.0 * ((t * f) % 1.0 - 0.5);
        }
        carrier[i] = c as f32;
        // "s": band-passed noise for 80 ms at the middle of each pad
        let w = noise();
        bp1 += 0.9 * (w - bp1);
        bp2 = 0.5 * (bp1 - bp2) + 0.5 * bp2;
        let in_pad = t % segment_seconds - 0.6 * segment_seconds;
        if in_pad > 0.0 && in_pad < 0.08 {
            pl[i] += 0.4 * (bp1 - bp2);
            pr[i] += 0.4 * (bp1 - bp2);
        }
    }

    let rms = |a: &[f32], from: i32, to: i32| {
        let mut e = 0.0f64;
        for i in from..to {
            e += a[i as usize] as f64 * a[i as usize] as f64;
        }
        (e / (to - from).max(1) as f64).sqrt()
    };
    let target = 10.0f64.powf(-18.0 / 20.0);
    let dg = target / rms(&dl, 0, p.segment).max(1e-9);
    let pg = target / rms(&pl, p.segment, 2 * p.segment).max(1e-9);
    for i in 0..n {
        let part = 3.min(i as i32 / p.segment.max(1));
        let bass = if part == 2 {
            0.5 * target * (2.0 * PI * 55.0 * i as f64 / RATE).sin()
        } else {
            0.0
        };
        if part == 0 {
            p.l[i] = (dg * dl[i] as f64) as f32;
            p.r[i] = (dg * dr[i] as f64) as f32;
        } else if part == 1 {
            p.l[i] = (pg * pl[i] as f64) as f32;
            p.r[i] = (pg * pr[i] as f64) as f32;
        } else if part == 2 {
            p.l[i] = (0.6 * (dg * dl[i] as f64 + pg * pl[i] as f64) + bass) as f32;
            p.r[i] = (0.6 * (dg * dr[i] as f64 + pg * pr[i] as f64) + bass) as f32;
        }
        p.sc_l[i] = 2.0 * kick[i]; // (a hot key: +6 dBFS kicks, over any default threshold or ceiling)
        p.sc2_l[i] = (target * 0.5 * carrier[i] as f64) as f32;
    }
    // (the right key: the kicks a 16th later at 0.7 x: a control that mixes or links the side-chain's
    // channels is heard either way, whichever channel a linked detector follows)
    let sixteenth = (RATE * 0.125).round() as usize;
    p.sc_r = vec![0.0; p.sc_l.len()];
    for i in sixteenth..p.sc_l.len() {
        p.sc_r[i] = 0.7 * p.sc_l[i - sixteenth];
    }
    p.sc2_r = p.sc2_l.clone();
    p
}

// ---------------------------------------------------------------------------------------------
// the controls

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Continuous,
    Choice,
    Toggle,
}

impl Default for Type {
    fn default() -> Self {
        Type::Continuous
    }
}

#[derive(Clone, Debug)]
pub struct Condition {
    pub param: i32,
    pub lo: f32,
    pub hi: f32,
}

impl Default for Condition {
    fn default() -> Self {
        Self {
            param: -1,
            lo: 0.0,
            hi: 1.0,
        }
    }
}

impl Condition {
    pub fn holds(&self, v: f32) -> bool {
        v >= self.lo && (v < self.hi || self.hi >= 1.0)
    }
}

#[derive(Clone, Debug)]
pub struct Control {
    pub param: i32, // plugui::paramIndex numbering (state controls after the effect's own parameters)
    pub name: String,
    pub r#type: Type,
    pub values: Vec<f32>,      // 0...1 positions to render
    pub texts: Vec<String>,    // what each value reads as
    pub state: bool,          // stored in the slot's state (core/StateParams.h)
    pub in_layout: bool,      // the editor shows it
    pub stepped: bool,        // many steps (12 of them rendered): judged like a knob (no mode checks)
    pub momentary: bool,      // a push button: the engine reacts to a flip while playing
    pub shown_when: Vec<Condition>,
    pub idle_when: Vec<Condition>,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            param: -1,
            name: String::new(),
            r#type: Type::Continuous,
            values: Vec::new(),
            texts: Vec::new(),
            state: false,
            in_layout: false,
            stepped: false,
            momentary: false,
            shown_when: Vec::new(),
            idle_when: Vec::new(),
        }
    }
}

/// One editor layout item (core/PluginLayout.h). The type tag and style bits stay opaque: the
/// registry says what they mean.
#[derive(Clone, Debug, Default)]
pub struct LayoutItem {
    pub r#type: i32,
    pub param: Option<String>,
    pub style: u32,
    pub steps: i32,
    pub when_param: Option<String>,
    pub when_min: f32,
    pub when_max: f32,
    pub when2_param: Option<String>,
    pub when2_min: f32,
    pub when2_max: f32,
    pub when3_param: Option<String>,
    pub when3_min: f32,
    pub when3_max: f32,
    pub idle_param: Option<String>,
    pub idle_min: f32,
    pub idle_max: f32,
    pub idle2_param: Option<String>,
    pub idle2_min: f32,
    pub idle2_max: f32,
}

/// The editor tables `controlsOf` reads: the effect's layout and parameter metadata. The C++
/// calls `plugui::*` for these; the caller supplies the ported tables.
pub trait ControlRegistry {
    fn layout_items(&self) -> &[LayoutItem];
    fn is_value_control(&self, item: &LayoutItem) -> bool;
    fn page_tabs(&self) -> u32;
    fn momentary(&self) -> u32;
    fn value_type(&self) -> i32;
    fn is_radio(&self, item: &LayoutItem) -> bool;
    fn is_tabs(&self, item: &LayoutItem) -> bool;
    fn is_menu(&self, item: &LayoutItem) -> bool;
    fn is_toggle(&self, item: &LayoutItem) -> bool;
    fn param_index(&self, name: &str) -> i32;
    fn state_index(&self, param: i32) -> i32;
    fn param_count(&self) -> i32;
    fn param_name(&self, param: i32) -> String;
    fn option_labels(&self, item: &LayoutItem) -> Vec<String>;
    fn option_value(&self, item: &LayoutItem, option: usize) -> f32;
}

/// Every control the editor shows for an effect (and every parameter it hides), with the values
/// to render. The C++ `controlsOf`.
pub fn controls_of(slot: &impl SlotView, registry: &impl ControlRegistry) -> Vec<Control> {
    let mut out: Vec<Control> = Vec::new();
    let mut at: HashMap<i32, usize> = HashMap::new();
    let cond = |p: &Option<String>, lo: f32, hi: f32, to: &mut Vec<Condition>| {
        if let Some(p) = p {
            let i = registry.param_index(p);
            if i >= 0 {
                to.push(Condition { param: i, lo, hi });
            }
        }
    };
    for item in registry.layout_items() {
        if !registry.is_value_control(item)
            || item.param.is_none()
            || (item.style & registry.page_tabs()) != 0
            || item.r#type == registry.value_type()
        {
            continue;
        }
        let p = registry.param_index(item.param.as_ref().unwrap());
        if p < 0 {
            continue;
        }
        let mut c = Control {
            param: p,
            name: item.param.clone().unwrap(),
            in_layout: true,
            state: registry.state_index(p) >= 0,
            ..Default::default()
        };
        cond(&item.when_param, item.when_min, item.when_max, &mut c.shown_when);
        cond(&item.when2_param, item.when2_min, item.when2_max, &mut c.shown_when);
        cond(&item.when3_param, item.when3_min, item.when3_max, &mut c.shown_when);
        cond(&item.idle_param, item.idle_min, item.idle_max, &mut c.idle_when);
        cond(&item.idle2_param, item.idle2_min, item.idle2_max, &mut c.idle_when);
        if registry.is_radio(item) || registry.is_tabs(item) || registry.is_menu(item) {
            c.r#type = Type::Choice;
            let n = registry.option_labels(item).len();
            for o in 0..n {
                c.values.push(registry.option_value(item, o));
            }
        } else if registry.is_toggle(item) {
            c.r#type = Type::Toggle;
            c.values = vec![0.0, 1.0];
            c.momentary = (item.style & registry.momentary()) != 0;
        } else if item.steps > 0 && item.steps <= MAX_CHOICE_TEXTS as i32 {
            c.r#type = Type::Choice;
            for k in 0..=item.steps {
                c.values.push(k as f32 / item.steps as f32);
            }
        }
        if let Some(&old_at) = at.get(&p) {
            // the same parameter twice (one per page / voicing): keep the richer description, merge
            // the conditions
            let old = &mut out[old_at];
            if old.r#type == Type::Continuous && c.r#type != Type::Continuous {
                old.r#type = c.r#type;
                old.values = c.values;
            }
            if old.shown_when.is_empty() || c.shown_when.is_empty() {
                old.shown_when.clear();
            }
            continue;
        }
        at.insert(p, out.len());
        out.push(c);
    }
    // the parameters the editor doesn't show (automation still reaches them)
    let count = registry.param_count();
    for p in 0..count {
        if at.contains_key(&p) {
            continue;
        }
        let c = Control {
            param: p,
            name: registry.param_name(p),
            state: registry.state_index(p) >= 0,
            ..Default::default()
        };
        at.insert(p, out.len());
        out.push(c);
    }
    // a continuous control whose value text takes few values is a choice; the values to render
    for c in &mut out {
        if c.r#type == Type::Continuous {
            let mut runs: Vec<(String, Vec<f32>)> = Vec::new();
            const SAMPLES: usize = 257;
            for k in 0..SAMPLES {
                let v = k as f32 / (SAMPLES - 1) as f32;
                let t = slot.text_of(c.param, v);
                if runs.last().map(|r| r.0.as_str()) != Some(t.as_str()) {
                    runs.push((t, Vec::new()));
                }
                runs.last_mut().unwrap().1.push(v);
                if runs.len() > MAX_STEPPED_TEXTS {
                    break;
                }
            }
            // a stepped control with many steps (a slot number...): every run would cost too much,
            // 12 spread ones
            let stepped = runs.len() <= MAX_STEPPED_TEXTS
                && runs.len() > MAX_CHOICE_TEXTS
                && runs.iter().all(|r| r.1.len() >= 2);
            if stepped {
                let picked: Vec<(String, Vec<f32>)> = (0..MAX_CHOICE_TEXTS)
                    .map(|k| {
                        let i = ((k as f64 * (runs.len() - 1) as f64)
                            / (MAX_CHOICE_TEXTS - 1) as f64)
                            .round() as usize;
                        runs[i].clone()
                    })
                    .collect();
                runs = picked;
            }
            if (runs.len() <= MAX_CHOICE_TEXTS || stepped) && runs.len() >= 2 {
                c.r#type = if runs.len() == 2 {
                    Type::Toggle
                } else {
                    Type::Choice
                };
                c.stepped = stepped;
                for (_, vs) in &runs {
                    c.values.push(if vs[0] == 0.0 {
                        0.0
                    } else if *vs.last().unwrap() == 1.0 {
                        1.0
                    } else {
                        vs[vs.len() / 2]
                    });
                }
            } else {
                c.values = vec![0.0, 0.5, 1.0];
            }
        }
        for &v in &c.values.clone() {
            c.texts.push(slot.text_of(c.param, v));
        }
    }
    out
}

/// Effects that make no sound (their output is meters, displays or control only).
pub fn is_no_sound(k: EffectKind) -> bool {
    matches!(
        k,
        EffectKind::PeakController
            | EffectKind::FormulaController
            | EffectKind::WaveCandy
            | EffectKind::Visualizer
            | EffectKind::XyController
            | EffectKind::XyzController
            | EffectKind::ControlSurface
            | EffectKind::BigClock
            | EffectKind::Tuner
            | EffectKind::HtmlNotebook
    )
}

/// Effects the audit cannot run alone: containers, hosted plugins, a device round trip, sample
/// players without a sample.
pub fn skip_reason(k: EffectKind) -> Option<&'static str> {
    match k {
        EffectKind::Plugin => Some("a hosted plugin"),
        EffectKind::Parallel => Some("a container (its children are audited on their own)"),
        EffectKind::Patcher => Some("a container (its nodes are audited on their own)"),
        EffectKind::HardwareInsert => {
            Some("needs an audio device (round trip through hardware)")
        }
        EffectKind::WaveCandy
        | EffectKind::Visualizer
        | EffectKind::BigClock
        | EffectKind::HtmlNotebook
        | EffectKind::Tuner => Some("visual only: no sound, no control output"),
        EffectKind::Edison => {
            Some("a recorder / editor: its controls act on its own recording and playback, the input passes through")
        }
        _ => None,
    }
}

/// The number of parameters a kind had when the last survey recorded its `rand:k` contexts:
/// parameters from this index on draw after all the others.
pub fn surveyed_param_count(k: EffectKind) -> i32 {
    match k {
        EffectKind::LynxTune => 95, // round 190bb: + Breathiness (95)
        _ => 1 << 30,
    }
}

/// The non-render part of the audit's run options.
#[derive(Clone, Debug, PartialEq)]
pub struct RunOptions {
    pub sidechain: bool,
    pub start_beat: f64, // the song position of the first block (beats)
    pub input_gain: f32,
    pub bpm: f64,
    pub move_param: i32, // this control jumps to move_value in the middle of the pad
    pub move_value: f32,
    pub switch_block: i32, // the slot after takes over at this block
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            sidechain: false,
            start_beat: 0.0,
            input_gain: 1.0,
            bpm: 120.0,
            move_param: -1,
            move_value: 0.0,
            switch_block: -1,
        }
    }
}

/// What a prerequisite key asks for. `Hint` / `Set` / `Rand` are resolved by the editor half.
#[derive(Clone, Debug, PartialEq)]
pub enum Prerequisite {
    Move { param: i32, value: f32 },
    Bpm(f64),
    Hot,
    Sidechain,
    Beat(f64),
    Hint(i32),
    Set { param: i32, value: f32 },
    Rand(i32),
}

/// The key parsing and the run-option writes of the C++ `prerequisite`: `move:`, `bpm:`, `hot`,
/// `sc`, `beat:`, `hint:`, `set:` and `rand:`, in that order. The returned action has the parsed
/// values; moving the context's effect slot is the editor half.
pub fn prerequisite(
    key: &str,
    target_param: i32,
    hints_len: usize,
    ro: &mut RunOptions,
) -> Option<Prerequisite> {
    if let Some(rest) = key.strip_prefix("move:") {
        let colon = rest.find(':')?;
        ro.move_param = atoi(&rest[..colon]);
        ro.move_value = atof(&rest[colon + 1..]) as f32;
        if ro.move_param == target_param {
            return None;
        }
        return Some(Prerequisite::Move {
            param: ro.move_param,
            value: ro.move_value,
        });
    }
    if let Some(v) = key.strip_prefix("bpm:") {
        ro.bpm = atof(v);
        return Some(Prerequisite::Bpm(ro.bpm));
    }
    if key == "hot" {
        ro.input_gain = 8.0;
        return Some(Prerequisite::Hot);
    }
    if key == "sc" {
        ro.sidechain = true;
        return Some(Prerequisite::Sidechain);
    }
    if let Some(v) = key.strip_prefix("beat:") {
        ro.start_beat = atof(v);
        return Some(Prerequisite::Beat(ro.start_beat));
    }
    if let Some(v) = key.strip_prefix("hint:") {
        let i = atoi(v);
        if i < 0 || i as usize >= hints_len {
            return None;
        }
        return Some(Prerequisite::Hint(i));
    }
    if let Some(rest) = key.strip_prefix("set:") {
        let colon = rest.find(':')?;
        let param = atoi(&rest[..colon]);
        let value = atof(&rest[colon + 1..]) as f32;
        if param == target_param {
            return None;
        }
        return Some(Prerequisite::Set { param, value });
    }
    if let Some(v) = key.strip_prefix("rand:") {
        return Some(Prerequisite::Rand(atoi(v)));
    }
    None
}

/// A state edit the editor list cannot make (the C++ `Hint::edit`).
pub type HintEdit = Arc<dyn Fn(&mut dyn SlotView) + Send + Sync>;

/// A prerequisite hint's data and its optional state edit.
#[derive(Clone, Default)]
pub struct Hint {
    pub note: String,
    pub sets: Vec<(i32, f32)>, // param, 0...1 value
    pub bpm: f64,             // > 0: also at this tempo
    pub sidechain: bool,      // also with the side-chain input
    pub r#move: i32,          // >= 0: this parameter jumps to move_to in the middle of the pad
    pub move_to: f32,
    pub edit: Option<HintEdit>,
}

impl std::fmt::Debug for Hint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hint")
            .field("note", &self.note)
            .field("sets", &self.sets)
            .field("bpm", &self.bpm)
            .field("sidechain", &self.sidechain)
            .field("move", &self.r#move)
            .field("move_to", &self.move_to)
            .field("has_edit", &self.edit.is_some())
            .finish()
    }
}

/// One entry of the probe-dumped `hintsFor` table.
#[derive(Clone, Debug)]
pub struct HintData {
    pub note: &'static str,
    pub sets: &'static [(i32, f32)],
    pub bpm: f64,
    pub sidechain: bool,
    pub r#move: i32,
    pub move_to: f32,
}

/// The hints for an effect kind (the C++ `hintsFor` data fields). The hints' engine state edits
/// (`Hint::edit`) are engine half: they are not in the table.
pub fn hints_for(kind: EffectKind) -> Vec<Hint> {
    hint_data::hints(kind)
        .iter()
        .map(|d| Hint {
            note: d.note.to_string(),
            sets: d.sets.to_vec(),
            bpm: d.bpm,
            sidechain: d.sidechain,
            r#move: d.r#move,
            move_to: d.move_to,
            edit: None,
        })
        .collect()
}

/// The editor slot as the prerequisite keys see it. The engine supplies the state-backed
/// parameter names / value texts and the writes; the audit decides what to write.
pub trait SlotView {
    fn param_name(&self, param: i32) -> String;
    fn text_of(&self, param: i32, value: f32) -> String;
    fn set_value(&mut self, param: i32, value: f32) -> bool;
}

/// Apply a prerequisite key: the run options (already set by `prerequisite`), then the hint's
/// settings, or the `set:` value, or the `rand:` context. Returns the C++ description.
pub fn apply_prerequisite(
    key: &str,
    target_param: i32,
    hints: &[Hint],
    ro: &mut RunOptions,
    slot: &mut impl SlotView,
    controls: &[Control],
    surveyed: i32,
) -> Option<String> {
    let action = prerequisite(key, target_param, hints.len(), ro)?;
    match action {
        Prerequisite::Move { .. } => {
            Some(format!("acts while {} moves", slot.param_name(ro.move_param)))
        }
        Prerequisite::Bpm(_) => Some(format!(
            "another tempo ({} BPM)",
            key.strip_prefix("bpm:").unwrap_or("")
        )),
        Prerequisite::Hot => Some(format!(
            "a hot input (+{:.0} dB, peaks over 0 dBFS)",
            20.0 * ro.input_gain.log10()
        )),
        Prerequisite::Sidechain => Some("a side-chain input".to_string()),
        Prerequisite::Beat(_) => Some(format!(
            "a later song position (beat {})",
            key.strip_prefix("beat:").unwrap_or("")
        )),
        Prerequisite::Hint(i) => {
            let h = &hints[i as usize];
            for &(p, v) in &h.sets {
                if p != target_param {
                    slot.set_value(p, v);
                }
            }
            if let Some(edit) = &h.edit {
                edit(slot);
            }
            if h.bpm > 0.0 {
                ro.bpm = h.bpm;
            }
            if h.sidechain {
                ro.sidechain = true;
            }
            if h.r#move >= 0 && h.r#move != target_param {
                ro.move_param = h.r#move;
                ro.move_value = h.move_to;
            }
            Some(h.note.clone())
        }
        Prerequisite::Set { param, value } => {
            slot.set_value(param, value);
            Some(format!(
                "{} = {}",
                slot.param_name(param),
                slot.text_of(param, value)
            ))
        }
        Prerequisite::Rand(want) => {
            for (j, v) in rand_prerequisite(controls, target_param, want, surveyed) {
                slot.set_value(controls[j].param, v);
            }
            Some(format!(
                "a combination of other settings (random context {want})"
            ))
        }
    }
}

/// The seed of a `rand:k` prerequisite context for `param`.
pub fn rand_prerequisite_seed(param: i32, want: i32) -> u32 {
    173u32
        .wrapping_add((param as u32).wrapping_mul(7919))
        .wrapping_add((want as u32).wrapping_mul(104729))
}

/// The `rand:k` prerequisite context: one draw per control, in the controls' order, skipping the
/// target and the master / volume / output / mute controls. Parameters from `surveyed` on draw
/// after all the others (two passes). Returns `(control index, value)`.
pub fn rand_prerequisite(
    controls: &[Control],
    target_param: i32,
    want: i32,
    surveyed: i32,
) -> Vec<(usize, f32)> {
    let mut seed = rand_prerequisite_seed(target_param, want);
    let mut rnd = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) & 0xffffff) as f32 / 16777216.0
    };
    let mut out = Vec::new();
    for late in [false, true] {
        for (j, o) in controls.iter().enumerate() {
            if o.param == target_param || keep_in_context(&o.name) || (o.param >= surveyed) != late {
                continue;
            }
            let r = rnd();
            let v = if o.r#type == Type::Continuous {
                r
            } else if o.values.is_empty() {
                0.0
            } else {
                let at = ((r * o.values.len() as f32) as i32).min(o.values.len() as i32 - 1);
                o.values[at as usize]
            };
            out.push((j, v));
        }
    }
    out
}

pub fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// Controls that set what the editor shows or how the engine runs, not the sound (meters, displays,
/// threads).
pub fn non_audio(name: &str) -> bool {
    let n = lower(name);
    for w in [
        "display",
        "meter",
        "vu ",
        "threaded",
        "loudness reset",
        "loudness target",
        "view",
        "analyzer",
    ] {
        if n.contains(w) {
            return true;
        }
    }
    n == "vu"
}

pub fn keep_in_context(name: &str) -> bool {
    let n = lower(name);
    for w in [
        "output",
        "out gain",
        "volume",
        "master",
        "mute",
        "bypass",
        "power",
        "dry/wet",
        "mix",
        "wet",
        "level",
    ] {
        if n.contains(w) {
            return true;
        }
    }
    false
}

pub fn values_to_test(c: &Control, current: f32, quick: bool) -> Vec<f32> {
    let mut vs = Vec::new();
    // (a phase knob wraps: its far end is its start, so the quick value is half a turn away)
    let phase = lower(&c.name).contains("phase");
    if c.r#type == Type::Continuous && quick {
        // the far end, and the near one too when the knob doesn't sit on it (a threshold's "off" end)
        vs.push(if phase {
            (current + 0.5) % 1.0
        } else if current > 0.5 {
            0.0
        } else {
            1.0
        });
        if !phase && current > 0.02 && current < 0.98 {
            vs.push(if current > 0.5 { 1.0 } else { 0.0 });
        }
    } else {
        for (i, &v) in c.values.iter().enumerate() {
            if (v - current).abs() <= 1e-6 {
                continue;
            }
            // (a choice option that reads as the current one is the current one)
            if c.r#type != Type::Continuous && !c.momentary && i < c.texts.len() && i < c.values.len() {
                let mut near = 0usize;
                for (k, &x) in c.values.iter().enumerate() {
                    if (x - current).abs() < (c.values[near] - current).abs() {
                        near = k;
                    }
                }
                if c.texts[near] == c.texts[i]
                    && (c.values[near] - current).abs() < 0.5 / c.values.len() as f32
                {
                    continue;
                }
            }
            vs.push(v);
        }
    }
    vs
}

// ---------------------------------------------------------------------------------------------
// rendering output and measures

#[derive(Clone, Debug)]
pub struct Output {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub send: Vec<f32>, // every send / extra output, interleaved
    pub ctl: Vec<f32>,  // control outputs 0...7 per block (every control's of a Control Surface)
    pub finite: bool,
    pub latency: i32,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            l: Vec::new(),
            r: Vec::new(),
            send: Vec::new(),
            ctl: Vec::new(),
            finite: true,
            latency: 0,
        }
    }
}

pub const PPQ: i32 = 960; // ticks per quarter note (core/Song.h)

/// One block's extra outputs: the send pair and the two extra output pairs.
#[derive(Clone, Debug, Default)]
pub struct BlockOut {
    pub send_l: Vec<f32>,
    pub send_r: Vec<f32>,
    pub extra0_l: Vec<f32>,
    pub extra0_r: Vec<f32>,
    pub extra1_l: Vec<f32>,
    pub extra1_r: Vec<f32>,
}

/// What a block's process sees besides its audio buffers.
pub struct BlockContext<'a> {
    pub tick: f64,
    pub bpm: f64,
    pub sidechain: bool,
    pub side_l: &'a [f32],
    pub side_r: &'a [f32],
    pub side2_l: &'a [f32],
    pub side2_r: &'a [f32],
}

/// The effect side of `run`: the engine half. The audit drives the blocks, the send mix and
/// the control outputs.
pub trait RunEffect {
    fn latency_samples(&self) -> i32;
    fn process(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        ctx: &BlockContext<'_>,
    ) -> BlockOut;
    fn control_output(&self, index: i32) -> f32;
    fn control_output_count(&self) -> i32 {
        8
    }
    fn move_control(&mut self, param: i32, value: f32) {
        let _ = (param, value);
    }
    fn switch(&mut self) {}
}

/// The block loop of the C++ `run`: input gain, 512-frame blocks, the move / switch points, the
/// song tick, the side-chain slices, the send mix (`send + extra0 + 0.5 * extra1`) and the
/// control outputs. The effect's DSP is `RunEffect`.
pub fn run_with(prog: &Programme, o: &RunOptions, fx: &mut impl RunEffect) -> Output {
    let mut out = Output::default();
    out.latency = fx.latency_samples();
    let n = prog.frames() as usize;
    out.l.resize(n, 0.0);
    out.r.resize(n, 0.0);
    let ticks_per_sample = o.bpm / 60.0 * PPQ as f64 / RATE;
    let mut tick = o.start_beat * PPQ as f64;
    let mut at = 0usize;
    let mut b = 0i32;
    while at < n {
        if b == o.switch_block {
            fx.switch();
        }
        if o.move_param >= 0 && b == prog.pad_middle() / BLOCK_SIZE as i32 {
            fx.move_control(o.move_param, o.move_value);
        }
        let len = BLOCK_SIZE.min(n - at);
        for k in 0..len {
            out.l[at + k] = o.input_gain * prog.l[at + k];
            out.r[at + k] = o.input_gain * prog.r[at + k];
        }
        let (side_l, side_r, side2_l, side2_r) = if o.sidechain {
            (
                &prog.sc_l[at..at + len],
                &prog.sc_r[at..at + len],
                &prog.sc2_l[at..at + len],
                &prog.sc2_r[at..at + len],
            )
        } else {
            (&[][..], &[][..], &[][..], &[][..])
        };
        let ctx = BlockContext {
            tick,
            bpm: o.bpm,
            sidechain: o.sidechain,
            side_l,
            side_r,
            side2_l,
            side2_r,
        };
        let bo = fx.process(&mut out.l[at..at + len], &mut out.r[at..at + len], &ctx);
        tick += len as f64 * ticks_per_sample;
        for k in 0..len {
            out.send.push(bo.send_l[k] + bo.extra0_l[k] + 0.5 * bo.extra1_l[k]);
            out.send.push(bo.send_r[k] + bo.extra0_r[k] + 0.5 * bo.extra1_r[k]);
        }
        let outputs = fx.control_output_count();
        for c in 0..outputs {
            out.ctl.push(fx.control_output(c));
        }
        at += len;
        b += 1;
    }
    out.latency = fx.latency_samples();
    out.finite = out
        .l
        .iter()
        .chain(out.r.iter())
        .all(|v| v.is_finite());
    out
}

pub fn rel_diff_db(a: &[f32], b: &[f32], floor_energy: f64) -> f64 {
    let mut e = 0.0f64;
    let mut reference = 0.0f64;
    let len = a.len().min(b.len());
    for i in 0..len {
        let d = a[i] as f64 - b[i] as f64;
        if d.is_finite() {
            e += d * d;
        }
        reference += b[i] as f64 * b[i] as f64;
    }
    if e == 0.0 {
        return -300.0;
    }
    10.0 * (e / reference.max(floor_energy * len.max(1) as f64)).log10()
}

pub fn rel_diff_db_default(a: &[f32], b: &[f32]) -> f64 {
    rel_diff_db(a, b, 1e-12)
}

pub fn audio_diff_db(a: &Output, b: &Output) -> f64 {
    let mut x = Vec::with_capacity(a.l.len() * 2);
    let mut y = Vec::with_capacity(b.l.len() * 2);
    x.extend_from_slice(&a.l);
    x.extend_from_slice(&a.r);
    y.extend_from_slice(&b.l);
    y.extend_from_slice(&b.r);
    rel_diff_db_default(&x, &y)
}

pub fn peak_of(o: &Output) -> f64 {
    let mut p = 0.0f64;
    for i in 0..o.l.len() {
        p = p.max(o.l[i].abs() as f64).max(o.r[i].abs() as f64);
    }
    p
}

pub fn dc_of(o: &Output) -> f64 {
    let mut sl = 0.0f64;
    let mut sr = 0.0f64;
    for i in 0..o.l.len() {
        sl += o.l[i] as f64;
        sr += o.r[i] as f64;
    }
    let n = o.l.len().max(1) as f64;
    (sl / n).abs().max((sr / n).abs())
}

#[derive(Clone, Copy, Debug)]
struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    fn add(self, o: Self) -> Self {
        Self::new(self.re + o.re, self.im + o.im)
    }
    fn sub(self, o: Self) -> Self {
        Self::new(self.re - o.re, self.im - o.im)
    }
    fn mul(self, o: Self) -> Self {
        Self::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
    fn norm(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
}

fn fft_radix2(buf: &mut [Complex]) {
    let n = buf.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            buf.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let w = Complex::new(0.0, -2.0 * PI / len as f64);
        let w = Complex::new(w.im.cos(), w.im.sin()); // std::polar(1, angle)
        let mut i = 0usize;
        while i < n {
            let mut wk = Complex::new(1.0, 0.0);
            for k in 0..len / 2 {
                let u = buf[i + k];
                let v = buf[i + k + len / 2].mul(wk);
                buf[i + k] = u.add(v);
                buf[i + k + len / 2] = u.sub(v);
                wk = wk.mul(w);
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Octave-band power (mid signal, 2048-point Hann frames): bands 31.5 Hz ... 16 kHz.
pub fn octave_bands(o: &Output) -> [f64; 10] {
    let mut bands = [0.0f64; 10];
    const N: usize = 2048;
    let mut buf = vec![Complex::new(0.0, 0.0); N];
    let mut start = 0usize;
    while start + N <= o.l.len() {
        for i in 0..N {
            let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / (N - 1) as f64).cos();
            buf[i] = Complex::new(
                w * 0.5 * (o.l[start + i] as f64 + o.r[start + i] as f64),
                0.0,
            );
        }
        fft_radix2(&mut buf);
        for k in 1..N / 2 {
            let hz = k as f64 * RATE / N as f64;
            let band = (hz / 22.3).log2().floor() as i32;
            if (0..10).contains(&band) {
                bands[band as usize] += buf[k].norm();
            }
        }
        start += N;
    }
    bands
}

/// The largest change of an octave band's level (dB), over the bands within 70 dB of the loudest.
pub fn band_diff_db(a: &[f64; 10], b: &[f64; 10]) -> f64 {
    let top = a
        .iter()
        .copied()
        .fold(0.0f64, f64::max)
        .max(b.iter().copied().fold(0.0f64, f64::max));
    let mut worst = 0.0f64;
    for i in 0..a.len() {
        if a[i].max(b[i]) > top * 1e-7 {
            worst = worst.max((10.0 * ((a[i] + 1e-30) / (b[i] + 1e-30)).log10()).abs());
        }
    }
    worst
}

/// The change of the side signal (L - R), relative to the reference's whole signal, in dB.
pub fn stereo_diff_db(a: &Output, b: &Output) -> f64 {
    let mut e = 0.0f64;
    let mut reference = 0.0f64;
    for i in 0..a.l.len().min(b.l.len()) {
        let sa = 0.5 * (a.l[i] as f64 - a.r[i] as f64);
        let sb = 0.5 * (b.l[i] as f64 - b.r[i] as f64);
        e += (sa - sb) * (sa - sb);
        reference += 0.5 * (b.l[i] as f64 * b.l[i] as f64 + b.r[i] as f64 * b.r[i] as f64);
    }
    if e == 0.0 {
        -300.0
    } else {
        10.0 * (e / reference.max(1e-12)).log10()
    }
}

/// The biggest sample step in `[from, to)` of both channels.
pub fn max_step(o: &Output, from: i32, to: i32) -> f64 {
    let mut m = 0.0f64;
    let mut i = from.max(1);
    while i < (o.l.len() as i32).min(to) {
        let at = i as usize;
        m = m
            .max((o.l[at] - o.l[at - 1]).abs() as f64)
            .max((o.r[at] - o.r[at - 1]).abs() as f64);
        i += 1;
    }
    m
}

// ---------------------------------------------------------------------------------------------
// the audit's records

#[derive(Clone, Debug)]
pub struct Change {
    pub value: f32,
    pub text: String,
    pub audio: f64,
    pub send: f64,
    pub ctl: f64,
    pub band: f64,
    pub stereo: f64,
    pub peak: f64,
    pub dc: f64,
    pub finite: bool,
    pub latency: bool, // the reported latency (PDC) changed
}

impl Default for Change {
    fn default() -> Self {
        Self {
            value: 0.0,
            text: String::new(),
            audio: -300.0,
            send: -300.0,
            ctl: -300.0,
            band: 0.0,
            stereo: -300.0,
            peak: 0.0,
            dc: 0.0,
            finite: true,
            latency: false,
        }
    }
}

pub fn threshold(noise: f64) -> f64 {
    MOVED_DB.max(noise + 10.0)
}

pub fn measure(v: &Output, base: &Output, value: f32, text: String) -> Change {
    Change {
        value,
        text,
        audio: audio_diff_db(v, base),
        send: rel_diff_db(&v.send, &base.send, 1e-10),
        ctl: rel_diff_db(&v.ctl, &base.ctl, 1e-6),
        band: band_diff_db(&octave_bands(v), &octave_bands(base)),
        stereo: stereo_diff_db(v, base),
        peak: peak_of(v),
        dc: dc_of(v),
        finite: v.finite,
        latency: v.latency != base.latency,
    }
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub control: String,
    pub text: String,
    pub what: &'static str, // "NaN", "silent", "clip", "dc", "click"
    pub value: f64,
}

#[derive(Clone, Debug)]
pub struct ControlResult {
    pub control: Control,
    pub changes: Vec<Change>, // (dependent: measured in the prerequisite's context)
    pub best_default: f64,   // dependent: the best move in the editor's default context
    pub status: Status,
    pub prerequisite: String, // dependent: what wakes it up
    pub prereq_key: String,   // ... as a key for Options::known ("" = as the editor shows it)
    pub only_new_instance: bool, // dead live, moves in a new instance
    pub best: f64,           // the largest change (dB) over the tested values and paths
}

impl Default for ControlResult {
    fn default() -> Self {
        Self {
            control: Control::default(),
            changes: Vec::new(),
            best_default: -300.0,
            status: Status::Ok,
            prerequisite: String::new(),
            prereq_key: String::new(),
            only_new_instance: false,
            best: -300.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct KindReport {
    pub name: String,
    pub skipped: Option<&'static str>,
    pub noise: f64, // the default rendered twice (non-deterministic engines)
    pub peak: f64,
    pub listed: i32, // controls the effect has (more than `controls` when sampled)
    pub controls: Vec<ControlResult>,
    pub broken: Vec<Finding>,
}

impl KindReport {
    pub fn dead(&self) -> i32 {
        self.controls
            .iter()
            .filter(|c| c.status == Status::Dead)
            .count() as i32
    }

    pub fn dependent(&self) -> i32 {
        self.controls
            .iter()
            .filter(|c| c.status == Status::Dependent)
            .count() as i32
    }
}

/// The slot reads the control sweep needs.
pub trait AuditSlot {
    fn value_of(&self, param: i32) -> f32;
    fn text_of(&self, param: i32, value: f32) -> String;
}

#[derive(Clone, Debug)]
pub struct AuditOptions {
    pub quick: bool,     // continuous controls: only the far end from the default
    pub max_controls: i32, // more than this: the state controls are sampled
    pub only: Vec<String>, // only these control names (empty = all)
    pub sound: bool,       // the effect makes sound (not a meter / display)
    pub input_dc: f64,     // the programme's own mean
}

impl Default for AuditOptions {
    fn default() -> Self {
        Self {
            quick: false,
            max_controls: 120,
            only: Vec::new(),
            sound: true,
            input_dc: 0.0,
        }
    }
}

/// A slot the audit can edit (the C++ `setValue`).
pub trait EditSlot: AuditSlot {
    /// Write a control as the editor does; false when nothing changed.
    fn set_value(&mut self, param: i32, value: f32) -> bool;
}

/// Bring a condition to `inside` (`true`: the control is shown, `false`: its idle switch is
/// off). Tries the owner's own options first, then eighths of the range. The C++ `satisfy`.
pub fn satisfy(slot: &mut impl EditSlot, controls: &[Control], k: &Condition, inside: bool) {
    if k.holds(slot.value_of(k.param)) == inside {
        return;
    }
    let mut cands: Vec<f32> = controls
        .iter()
        .find(|o| o.param == k.param)
        .map(|o| o.values.clone())
        .unwrap_or_default();
    let mut v = 0.0f32;
    while v <= 1.0001 {
        cands.push(v.min(1.0));
        v += 0.125;
    }
    for v in cands {
        if k.holds(v) == inside {
            slot.set_value(k.param, v);
            return;
        }
    }
}

/// The audit's render context: the slot type and how one render of it runs. The effect engine
/// implements this (the C++ `run` and `makeEffect`).
pub trait FxRender {
    type Slot: EditSlot + Clone;
    /// Render `built`'s effect instance with `played`'s settings. `after` takes over at
    /// `o.switch_block` (a mode switched while playing).
    fn render(
        &mut self,
        built: &Self::Slot,
        played: &Self::Slot,
        prog: &Programme,
        o: &RunOptions,
        after: Option<&Self::Slot>,
    ) -> Output;
    /// This edit makes the mixer build a new instance instead of reusing the running one
    /// (Facet EQ's resolution).
    fn wants_new_instance(&self, _c: &Control) -> bool {
        false
    }
}

/// A render with control `c` at `played`'s value (a push button: pressed while the pad plays).
/// The C++ `variant`.
pub fn variant<R: FxRender>(
    r: &mut R,
    ctx: &R::Slot,
    played: &R::Slot,
    c: &Control,
    prog: &Programme,
    o: &RunOptions,
) -> Output {
    if r.wants_new_instance(c) && !c.state {
        return r.render(played, played, prog, o, None);
    }
    if !c.momentary {
        return r.render(ctx, played, prog, o, None);
    }
    let mut o = o.clone();
    o.switch_block = prog.pad_middle() / BLOCK_SIZE as i32;
    r.render(ctx, ctx, prog, &o, Some(played))
}

/// The best change of control `c` over its values, from context `ctx`. The C++ `bestMove`.
pub fn best_move<R: FxRender>(
    r: &mut R,
    ctx: &R::Slot,
    c: &Control,
    prog: &Programme,
    o: &RunOptions,
    thr: f64,
    quick: bool,
    mut record: Option<&mut Vec<Change>>,
) -> f64 {
    let base = r.render(ctx, ctx, prog, o, None);
    let mut best = -300.0f64;
    let current = ctx.value_of(c.param);
    for v in values_to_test(c, current, quick) {
        let mut played = ctx.clone();
        if !played.set_value(c.param, v) {
            continue; // (a state control that can't be edited)
        }
        let out = variant(r, ctx, &played, c, prog, o);
        let ch = measure(&out, &base, v, ctx.text_of(c.param, v));
        best = best.max(move_of(&ch));
        match &mut record {
            Some(rec) => rec.push(ch),
            None if best > thr => break,
            None => {}
        }
    }
    best
}

/// The "click" finding of switching a choice while the pad plays. `sw` is the switched render,
/// `cbase` / `out` the two modes' own renders, `at` the switch's frame. The C++ audit's check.
pub fn click_finding(
    c: &Control,
    text: &str,
    cbase: &Output,
    out: &Output,
    sw: &Output,
    at: i32,
) -> Option<Finding> {
    if c.r#type == Type::Continuous || c.stepped || c.momentary || c.state || !out.finite {
        return None;
    }
    let jump = max_step(sw, at - 64, at + 512);
    let own = max_step(cbase, at - 2048, at + 2048).max(max_step(out, at - 2048, at + 2048));
    if jump > 0.05 && jump > 3.0 * own {
        return Some(Finding {
            control: c.name.clone(),
            text: text.to_string(),
            what: "click",
            value: 20.0 * (jump / own.max(1e-9)).log10(),
        });
    }
    None
}


fn check_output(
    rep: &mut KindReport,
    o: &Output,
    control: &str,
    text: &str,
    value: f64,
    full: bool,
    opt: &AuditOptions,
) {
    if !o.finite {
        rep.broken.push(Finding {
            control: control.to_string(),
            text: text.to_string(),
            what: "NaN",
            value,
        });
    }
    if !full || !o.finite {
        return;
    }
    let mut send_peak = 0.0f64;
    for &v in &o.send {
        send_peak = send_peak.max(v.abs() as f64);
    }
    let p = peak_of(o);
    if opt.sound && p < 1e-5 && send_peak < 1e-5 {
        rep.broken.push(Finding {
            control: control.to_string(),
            text: text.to_string(),
            what: "silent",
            value: p,
        });
    }
    if p > 2.0 {
        rep.broken.push(Finding {
            control: control.to_string(),
            text: text.to_string(),
            what: "clip",
            value: 20.0 * p.log10(),
        });
    }
    // (the programme's own mean, a kick's asymmetric decay, is not an offset the effect made)
    if dc_of(o) > opt.input_dc + 0.02 {
        rep.broken.push(Finding {
            control: control.to_string(),
            text: text.to_string(),
            what: "dc",
            value: dc_of(o),
        });
    }
}

/// The control sweep of the C++ `audit`: the sampled control list, the noise floor, the default's
/// checks, each control's values with their measured changes, and the ok / non-audio / dead
/// status. The prerequisite search and the click check need the running effect and are the
/// engine/editor half. `render(None)` is the default render, `render(Some((param, value)))` the
/// edited one.
pub fn audit_controls(
    slot: &impl AuditSlot,
    controls: &[Control],
    base: &Output,
    mut render: impl FnMut(Option<(i32, f32)>) -> Output,
    opt: &AuditOptions,
) -> KindReport {
    let mut rep = KindReport::default();
    rep.listed = controls.len() as i32;
    // big state tables: every own parameter, and an even sample of the state controls
    let used: Vec<Control> = if controls.len() > opt.max_controls as usize {
        let mut own = Vec::new();
        let mut states = Vec::new();
        for c in controls {
            if c.state {
                states.push(c.clone());
            } else {
                own.push(c.clone());
            }
        }
        let room = 8.max(opt.max_controls - own.len() as i32);
        let mut keep = own;
        for k in 0..room {
            if states.is_empty() {
                break;
            }
            let at = (k as f64 * states.len() as f64 / room as f64) as usize;
            if at < states.len() && (keep.is_empty() || keep.last().unwrap().param != states[at].param) {
                keep.push(states[at].clone());
            }
        }
        keep
    } else {
        controls.to_vec()
    };

    let a = render(None);
    rep.noise = audio_diff_db(&a, base);
    let b = render(None);
    rep.noise = rep.noise.max(rel_diff_db(&b.ctl, &base.ctl, 1e-6));
    rep.peak = peak_of(base);
    check_output(&mut rep, base, "(default)", "", 0.0, true, opt);
    let thr = threshold(rep.noise);
    for c in &used {
        if !opt.only.is_empty() && !opt.only.contains(&c.name) {
            continue;
        }
        let mut res = ControlResult {
            control: c.clone(),
            ..Default::default()
        };
        let current = slot.value_of(c.param);
        for v in values_to_test(c, current, opt.quick) {
            let out = render(Some((c.param, v)));
            let text = slot.text_of(c.param, v);
            let ch = measure(&out, base, v, text);
            res.best = res.best.max(move_of(&ch));
            res.changes.push(ch);
            check_output(
                &mut rep,
                &out,
                &c.name,
                &res.changes.last().unwrap().text,
                v as f64,
                c.r#type != Type::Continuous && !c.stepped,
                opt,
            );
        }
        if res.best <= thr && non_audio(&c.name) {
            res.status = Status::NonAudio;
        } else if res.best <= thr {
            res.status = Status::Dead;
        }
        rep.controls.push(res);
    }
    rep
}

pub fn move_of(c: &Change) -> f64 {
    c.audio
        .max(c.send)
        .max(c.ctl)
        .max(if c.latency { 0.0 } else { -300.0 })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    Dependent,
    Dead,
    NonAudio,
}

pub fn status_text(s: Status) -> &'static str {
    match s {
        Status::Ok => "ok",
        Status::Dependent => "dependent-ok",
        Status::NonAudio => "non-audio",
        Status::Dead => "DEAD",
    }
}

/// The console's field cleaner (tabs, line breaks and the TSV separator become spaces).
pub fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c == '\t' || c == '\n' || c == '|' { ' ' } else { c })
        .collect()
}

/// A comma-separated list, empty fields kept (the C++ `split` of the tool's options).
pub fn split(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at <= s.len() {
        match s[at..].find(',') {
            Some(c) => {
                out.push(s[at..at + c].to_string());
                at += c + 1;
            }
            None => {
                out.push(s[at..].to_string());
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
