//! The modulators window's pure decisions from `src/ui/AutomationUi.cpp`: the next modulator's name, where it sits,
//! the defaults of each kind, its first route and adding it to the song. The rows, knobs and painting stay host glue.
//!
//! `Modulator::make` / `canModulate` / `isHostedTarget` are not in `lynx-core` yet, so the editor-side copies live
//! here; they move to `lynx-core::song::links` when it ports them.

use lynx_core::midicontrols as midictl;
use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::links::{ModKind, ModRoute, ModShape, Modulator};
use lynx_core::song::mixer::EffectKind;
use lynx_core::song::Song;
use lynx_platform::window_places::Rect;

pub const SHAPE_NAMES: [&str; 7] = ["Sine", "Triangle", "Saw up", "Saw down", "Square", "Random", "Smooth random"];
pub const KIND_NAMES: [&str; 8] = [
    "LFO",
    "Envelope follower",
    "ADSR envelope",
    "Steps",
    "Random",
    "Macro",
    "Keytrack",
    "Velocity",
];
/// A new modulator's name (data, not translated).
pub const BASE_NAMES: [&str; 8] = ["LFO", "Follower", "Envelope", "Steps", "Random", "Macro", "Keytrack", "Velocity"];
/// The synced rates offered (quarter notes per cycle / per step).
pub const RATES: [f64; 10] = [0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];

pub fn kind_name(kind: ModKind) -> &'static str {
    KIND_NAMES[kind as usize]
}

pub fn shape_name(shape: ModShape) -> &'static str {
    SHAPE_NAMES[shape as usize]
}

/// A new modulator's name: the first free "<base> N".
pub fn next_modulator_name(song: &Song, kind: ModKind) -> String {
    let base = BASE_NAMES[kind as usize];
    let mut n = 1;
    loop {
        let name = format!("{base} {n}");
        if !song.modulators.iter().any(|m| m.name == name) {
            return name;
        }
        n += 1;
    }
}

/// Where a new modulator for `t` sits: the channel or the insert the control belongs to.
pub fn host_for(t: &AutomationTarget) -> AutomationTarget {
    let kind = match t.kind {
        AutomationTargetKind::ChannelVolume
        | AutomationTargetKind::ChannelPan
        | AutomationTargetKind::ChannelParam
        | AutomationTargetKind::ChannelAdjust => AutomationTargetKind::ChannelVolume,
        AutomationTargetKind::MixerVolume
        | AutomationTargetKind::MixerPan
        | AutomationTargetKind::EffectParam
        | AutomationTargetKind::EffectMix
        | AutomationTargetKind::MixerSend => AutomationTargetKind::MixerVolume,
        _ => return AutomationTarget::default(),
    };
    AutomationTarget { kind, index: t.index, slot: 0, param: 0 }
}

/// A target of a hosted plugin (its parameters keep their base in the route).
pub fn is_hosted_target(song: &Song, t: &AutomationTarget) -> bool {
    match t.kind {
        AutomationTargetKind::EffectParam => song
            .mixer
            .get(t.index.max(0) as usize)
            .filter(|_| t.index >= 0 && t.slot >= 0)
            .and_then(|track| track.effects.get(t.slot as usize))
            .is_some_and(|fx| matches!(fx.kind, EffectKind::Plugin | EffectKind::Patcher)),
        AutomationTargetKind::ChannelParam => song
            .channels
            .get(t.index.max(0) as usize)
            .filter(|_| t.index >= 0)
            .is_some_and(|ch| matches!(ch.instrument, InstrumentKind::Plugin | InstrumentKind::Patcher)),
        _ => false,
    }
}

/// LYNX's modulators can move this control (hosted plugin parameters too; not their MIDI controls, not a macro).
pub fn can_modulate(song: &Song, t: &AutomationTarget) -> bool {
    if t.kind == AutomationTargetKind::ModulatorMacro {
        return false;
    }
    if is_hosted_target(song, t) {
        return t.param >= 0 && !midictl::is_midi_param(t.param);
    }
    if t.kind == AutomationTargetKind::None || t.kind == AutomationTargetKind::Tempo || song.target_value(t) < 0.0 {
        return false;
    }
    true
}

/// The route a menu or a drop makes: 25 %, a hosted plugin's base from its value now.
pub fn new_route(song: &Song, target: AutomationTarget, current_value: f32) -> ModRoute {
    let base = if is_hosted_target(song, &target) { current_value.clamp(0.0, 1.0) } else { -1.0 };
    ModRoute { target, depth: 0.25, base }
}

/// A modulator of `kind` with its kind's defaults (FL's / LYNX's).
pub fn make_modulator(kind: ModKind) -> Modulator {
    let mut m = Modulator { kind, ..Default::default() };
    match kind {
        ModKind::Lfo => {}
        ModKind::Follower | ModKind::Envelope => m.unipolar = true,
        ModKind::Steps => {
            m.beats = 0.25; // 1/16 per step
            m.steps = vec![1.0, -0.5, 0.5, -1.0, 0.75, -0.25, 0.25, -0.75];
        }
        ModKind::Random => m.beats = 0.25,
        ModKind::Macro => m.unipolar = true,
        ModKind::Keytrack => {}
        ModKind::Velocity => m.unipolar = true,
    }
    m
}

/// Adds a modulator of `kind`, optionally routed to `target` and placed where it is; its index.
pub fn add_modulator(song: &mut Song, kind: ModKind, target: Option<AutomationTarget>, current_value: f32) -> i32 {
    let name = next_modulator_name(song, kind);
    let mut m = make_modulator(kind);
    m.name = name;
    m.seed = song.modulators.len() as u32 + 1;
    if let Some(t) = target {
        m.routes.push(new_route(song, t, current_value));
        m.host = host_for(&t);
    }
    song.modulators.push(m);
    song.modulators.len() as i32 - 1
}

/// A hash of (seed, step) to -1..1: the same output at the same position, whatever was played before.
pub fn mod_noise(seed: u32, step: i64) -> f32 {
    let low = step as u32 as u64;
    let high = (step >> 32) as u32 as u64;
    let mut x = (low.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((seed as u64) << 32)) | high;
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    ((x >> 11) as f64 / 9_007_199_254_740_992.0 * 2.0 - 1.0) as f32
}

/// The modulator's waveform at `cycles`: -1..1 (0..1 unipolar).
pub fn modulator_output(m: &Modulator, cycles: f64) -> f32 {
    let c = cycles + m.phase as f64;
    let whole = c.floor();
    let f = (c - whole) as f32;
    let y = match m.shape {
        ModShape::Sine => (f * std::f32::consts::TAU).sin(),
        ModShape::Triangle => {
            if f < 0.25 {
                f * 4.0
            } else if f < 0.75 {
                2.0 - f * 4.0
            } else {
                f * 4.0 - 4.0
            }
        }
        ModShape::SawUp => f * 2.0 - 1.0,
        ModShape::SawDown => 1.0 - f * 2.0,
        ModShape::Square => if f < 0.5 { 1.0 } else { -1.0 },
        ModShape::Random => mod_noise(m.seed, whole as i64),
        ModShape::SmoothRandom => {
            let a = mod_noise(m.seed, whole as i64);
            let b = mod_noise(m.seed, whole as i64 + 1);
            let s = f * f * (3.0 - 2.0 * f);
            a + (b - a) * s
        }
    };
    if m.unipolar { (y + 1.0) * 0.5 } else { y }
}

/// The steps / random modulator at `steps_in` steps, with glide / smoothing.
pub fn step_output(m: &Modulator, steps_in: f64) -> f32 {
    let c = steps_in + m.phase as f64;
    let whole = c.floor();
    let f = (c - whole) as f32;
    let mut y;
    if m.kind == ModKind::Steps {
        let count = m.steps.len() as i64;
        if count == 0 {
            return 0.0;
        }
        let at = |k: i64| m.steps[(((k % count) + count) % count) as usize].clamp(-1.0, 1.0);
        let a = at(whole as i64);
        y = a;
        // glide: the last `glide` of the step slides to the next value (an S curve)
        if m.glide > 0.0 && f > 1.0 - m.glide {
            let u = (f - (1.0 - m.glide)) / m.glide;
            let s = u * u * (3.0 - 2.0 * u);
            y = a + (at(whole as i64 + 1) - a) * s;
        }
    } else {
        let a = mod_noise(m.seed, whole as i64);
        y = a;
        if m.smooth > 0.0 && f > 1.0 - m.smooth {
            let u = (f - (1.0 - m.smooth)) / m.smooth;
            let s = u * u * (3.0 - 2.0 * u);
            y = a + (mod_noise(m.seed, whole as i64 + 1) - a) * s;
        }
    }
    if m.unipolar { (y + 1.0) * 0.5 } else { y }
}

/// Whether the modulator's output is the same at the same song position every time.
pub fn deterministic(m: &Modulator) -> bool {
    match m.kind {
        ModKind::Lfo | ModKind::Steps | ModKind::Random => m.sync,
        ModKind::Macro => true,
        ModKind::Follower | ModKind::Envelope | ModKind::Keytrack | ModKind::Velocity => false,
    }
}

/// The envelope / follower state of a modulator.
pub mod modenv {
    use super::Modulator;

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct State {
        pub stage: i32,
        pub level: f32,
    }

    // a one-pole's share of the way to its target after `seconds` with time constant `ms` (0 ms: all of it)
    fn approach(ms: f32, seconds: f64) -> f32 {
        if ms <= 0.05 { 1.0 } else { (1.0 - (-seconds * 1000.0 / ms as f64).exp()) as f32 }
    }

    /// The ADSR envelope: a linear attack, exponential decay / release, as the synths' own.
    pub fn envelope(m: &Modulator, s: &mut State, gate: bool, trigger: bool, seconds: f64) {
        if trigger {
            s.stage = 1;
        } else if !gate && (1..=3).contains(&s.stage) {
            s.stage = 4;
        }
        match s.stage {
            1 => {
                let step = if m.attack <= 0.05 { 1.0 } else { (seconds * 1000.0 / m.attack as f64) as f32 };
                s.level = (s.level + step).min(1.0);
                if s.level >= 1.0 {
                    s.stage = 2;
                }
            }
            2 | 3 => {
                let target = m.sustain.clamp(0.0, 1.0);
                s.level += (target - s.level) * approach(m.decay, seconds);
                if (s.level - target).abs() < 1.0e-4 {
                    s.level = target;
                    s.stage = 3;
                }
            }
            4 => {
                s.level += (0.0 - s.level) * approach(m.release, seconds);
                if s.level < 1.0e-5 {
                    s.level = 0.0;
                    s.stage = 0;
                }
            }
            _ => {}
        }
    }

    /// The envelope follower: the peak (with the modulator's gain) through the attack / release times.
    pub fn follow(m: &Modulator, s: &mut State, peak: f32, seconds: f64) {
        let input = (peak * 10.0f32.powf(m.gain / 20.0)).clamp(0.0, 1.0);
        s.level += (input - s.level) * approach(if input > s.level { m.attack } else { m.release }, seconds);
    }
}

pub const MOD_HEAD_HEIGHT: i32 = 34;
pub const MOD_CONTROL_HEIGHT: i32 = 60;
pub const MOD_ROUTE_HEIGHT: i32 = 52;
pub const HOST_CHANNEL_BASE: i32 = 100;
pub const HOST_INSERT_BASE: i32 = 100_000;

/// Mixer insert label for modulator host/source lists: "Master", track name, or "Insert N".
pub fn insert_label(song: &Song, track: i32) -> String {
    if track == 0 {
        return "Master".into();
    }
    if track > 0 {
        if let Some(t) = song.mixer.get(track as usize) {
            if !t.name.is_empty() {
                return t.name.clone();
            }
        }
    }
    format!("Insert {track}")
}

/// Channel label for modulator host/source lists: channel name, or "?" when out of range.
pub fn channel_label(song: &Song, channel: i32) -> String {
    if channel >= 0 {
        if let Some(c) = song.channels.get(channel as usize) {
            return c.name.clone();
        }
    }
    "?".into()
}

/// Human-readable placement name for a modulator's `host` target.
pub fn place_name(song: &Song, host: &AutomationTarget) -> String {
    match host.kind {
        AutomationTargetKind::ChannelVolume => channel_label(song, host.index),
        AutomationTargetKind::MixerVolume => insert_label(song, host.index),
        _ => "Not placed".into(),
    }
}

/// Preferred row height in `ModulatorsPanel` for `m`.
pub fn mod_wanted_height(m: Option<&Modulator>) -> i32 {
    let routes = m.map_or(0, |m| m.routes.len() as i32).max(1);
    MOD_HEAD_HEIGHT + MOD_CONTROL_HEIGHT + MOD_ROUTE_HEIGHT * routes + 8
}

/// Visibility and tooltip state of a `ModulatorRow`'s controls for a given modulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModRowControls {
    pub shape: bool,
    pub sync: bool,
    pub rate: bool,
    pub hz: bool,
    pub phase: bool,
    pub step_count: bool,
    pub glide: bool,
    pub smooth: bool,
    pub source: bool,
    pub attack: bool,
    pub release: bool,
    pub decay: bool,
    pub sustain: bool,
    pub gain: bool,
    pub macro_knob: bool,
    pub unipolar: bool,
    pub rate_tooltip: &'static str,
}

/// Computes which controls are visible in `ModulatorRow` for `m`.
pub fn mod_row_controls(m: &Modulator) -> ModRowControls {
    let k = m.kind;
    let rated = matches!(k, ModKind::Lfo | ModKind::Steps | ModKind::Random);
    ModRowControls {
        shape: k == ModKind::Lfo,
        sync: rated,
        rate: rated && m.sync,
        hz: rated && !m.sync,
        phase: k == ModKind::Lfo,
        step_count: k == ModKind::Steps,
        glide: k == ModKind::Steps,
        smooth: k == ModKind::Random,
        source: matches!(k, ModKind::Follower | ModKind::Envelope | ModKind::Keytrack | ModKind::Velocity),
        attack: matches!(k, ModKind::Follower | ModKind::Envelope),
        release: matches!(k, ModKind::Follower | ModKind::Envelope),
        decay: k == ModKind::Envelope,
        sustain: k == ModKind::Envelope,
        gain: k == ModKind::Follower,
        macro_knob: k == ModKind::Macro,
        unipolar: k != ModKind::Envelope,
        rate_tooltip: if k == ModKind::Lfo { "Cycle length" } else { "Step length" },
    }
}

/// An entry in a modulator combo box (section header or selectable item).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComboOption {
    Section(&'static str),
    Item { id: i32, label: String },
}

/// Options for the "Where the modulator sits" combo box.
pub fn host_options(song: &Song) -> Vec<ComboOption> {
    let mut out = vec![
        ComboOption::Item { id: 1, label: "Not placed".into() },
        ComboOption::Section("Channels"),
    ];
    let max_channels = (HOST_INSERT_BASE - HOST_CHANNEL_BASE) as usize;
    for c in 0..song.channels.len().min(max_channels) {
        out.push(ComboOption::Item { id: HOST_CHANNEL_BASE + c as i32, label: channel_label(song, c as i32) });
    }
    out.push(ComboOption::Section("Mixer"));
    for t in 0..song.mixer.len() {
        out.push(ComboOption::Item { id: HOST_INSERT_BASE + t as i32, label: insert_label(song, t as i32) });
    }
    out
}

/// Selected combo ID for `m.host`.
pub fn selected_host_id(m: &Modulator) -> i32 {
    match m.host.kind {
        AutomationTargetKind::ChannelVolume => HOST_CHANNEL_BASE + m.host.index,
        AutomationTargetKind::MixerVolume => HOST_INSERT_BASE + m.host.index,
        _ => 1,
    }
}

/// Maps a selected host combo ID back to an `AutomationTarget`.
pub fn host_from_id(id: i32) -> AutomationTarget {
    if id >= HOST_INSERT_BASE {
        AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: id - HOST_INSERT_BASE, ..Default::default() }
    } else if id >= HOST_CHANNEL_BASE {
        AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: id - HOST_CHANNEL_BASE, ..Default::default() }
    } else {
        AutomationTarget::default()
    }
}

/// Options for the modulator's input source combo box (mixer inserts for Follower, channels otherwise).
pub fn source_options(song: &Song, kind: ModKind) -> Vec<ComboOption> {
    let mut out = vec![ComboOption::Item { id: 1, label: "Where it sits".into() }];
    if kind == ModKind::Follower {
        for t in 0..song.mixer.len() {
            out.push(ComboOption::Item { id: t as i32 + 2, label: insert_label(song, t as i32) });
        }
    } else {
        for c in 0..song.channels.len() {
            out.push(ComboOption::Item { id: c as i32 + 2, label: channel_label(song, c as i32) });
        }
    }
    out
}

/// Selected combo ID for `m.input`.
pub fn selected_source_id(m: &Modulator) -> i32 {
    if m.input.kind != AutomationTargetKind::None { m.input.index + 2 } else { 1 }
}

/// Maps a selected source combo ID back to an `AutomationTarget` (`None` when `id <= 0`).
pub fn source_from_id(kind: ModKind, id: i32) -> Option<AutomationTarget> {
    if id <= 0 {
        return None;
    }
    if id >= 2 {
        let target_kind = if kind == ModKind::Follower {
            AutomationTargetKind::MixerVolume
        } else {
            AutomationTargetKind::ChannelVolume
        };
        Some(AutomationTarget { kind: target_kind, index: id - 2, ..Default::default() })
    } else {
        Some(AutomationTarget::default())
    }
}

/// Maps a mouse position inside `scope` to `(step_index, value_in_-1..1)` for step-sequencer drawing.
pub fn step_from_point(scope: Rect, count: usize, x: f32, y: f32) -> Option<(usize, f32)> {
    if count == 0 {
        return None;
    }
    let w = (scope.w as f32).max(1.0);
    let h = (scope.h as f32).max(1.0);
    let k = (((x - scope.x as f32) / w * count as f32) as i32).clamp(0, count as i32 - 1) as usize;
    let v = (1.0 - 2.0 * (y - scope.y as f32) / h).clamp(-1.0, 1.0);
    Some((k, v))
}

/// Caption shown inside the modulator row's scope box for non-waveform modulator kinds.
pub fn scope_caption(song: &Song, m: &Modulator) -> String {
    let where_notes = || {
        let c = if m.input.kind == AutomationTargetKind::ChannelVolume {
            m.input.index
        } else if m.host.kind == AutomationTargetKind::ChannelVolume {
            m.host.index
        } else {
            -1
        };
        if c >= 0 { channel_label(song, c) } else { "(place it on a channel)".into() }
    };
    match m.kind {
        ModKind::Envelope => where_notes(),
        ModKind::Follower => {
            let t = if m.input.kind == AutomationTargetKind::MixerVolume {
                m.input.index
            } else if m.host.kind == AutomationTargetKind::MixerVolume {
                m.host.index
            } else if m.host.kind == AutomationTargetKind::ChannelVolume {
                song.channels.get(m.host.index.max(0) as usize).filter(|_| m.host.index >= 0).map_or(-1, |ch| ch.mixer_track)
            } else {
                -1
            };
            if t >= 0 {
                format!("Follows the level of {}", insert_label(song, t))
            } else {
                "(place it on an insert)".into()
            }
        }
        ModKind::Macro => "Move or automate the Macro knob: every target follows it".into(),
        ModKind::Keytrack => format!("The last note's key on {} (C5 = centre)", where_notes()),
        ModKind::Velocity => format!("The last note's velocity on {}", where_notes()),
        ModKind::Lfo | ModKind::Steps | ModKind::Random => String::new(),
    }
}

/// Millisecond / second time knob text (e.g. "5.0 ms", "300 ms", "1.50 s").
pub fn ms_text(v: f64) -> String {
    if v < 1000.0 {
        if v < 10.0 { format!("{v:.1} ms") } else { format!("{v:.0} ms") }
    } else {
        format!("{:.2} s", v / 1000.0)
    }
}

/// Percentage knob text (rounded integer + "%").
pub fn pct_text(v: f64) -> String {
    format!("{}%", v.round() as i32)
}

/// Free-running rate knob text ("0.50 Hz", "2.5 Hz").
pub fn hz_text(v: f64) -> String {
    if v < 1.0 { format!("{v:.2} Hz") } else { format!("{v:.1} Hz") }
}

/// Phase knob text ("0°".."359°").
pub fn phase_text(v: f64) -> String {
    format!("{}°", v as i32)
}

/// Gain knob text ("+6.0 dB", "0.0 dB", "-12.0 dB").
pub fn gain_text(v: f64) -> String {
    if v > 0.0 { format!("+{v:.1} dB") } else { format!("{v:.1} dB") }
}

/// Route depth knob text ("+25%", "0%", "-50%").
pub fn depth_text(v: f64) -> String {
    let iv = v as i32;
    if iv > 0 { format!("+{iv}%") } else { format!("{iv}%") }
}

// ---------------------------------------------------------------------------
// ModulatorRow / ModulatorsPanel: knob specs, row & panel layouts, scope geometry
// (the rest of `AutomationUi.cpp`'s modulator window: msSpec/pctSpec at ~1908,
// ModulatorRow at ~1983, paintScope at ~2349, ModulatorsPanel at ~2482).

fn m_take_left(r: &mut Rect, w: i32) -> Rect {
    let w = w.min(r.w).max(0);
    let out = Rect::new(r.x, r.y, w, r.h);
    r.x += w;
    r.w -= w;
    out
}

fn m_take_right(r: &mut Rect, w: i32) -> Rect {
    let w = w.min(r.w).max(0);
    let out = Rect::new(r.x + r.w - w, r.y, w, r.h);
    r.w -= w;
    out
}

fn m_take_top(r: &mut Rect, h: i32) -> Rect {
    let h = h.min(r.h).max(0);
    let out = Rect::new(r.x, r.y, r.w, h);
    r.y += h;
    r.h -= h;
    out
}

fn m_reduced(r: Rect, dx: i32, dy: i32) -> Rect {
    Rect::new(r.x + dx, r.y + dy, (r.w - 2 * dx).max(0), (r.h - 2 * dy).max(0))
}

fn m_centre(r: Rect, w: i32, h: i32) -> Rect {
    Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)
}

fn m_trimmed_right(r: Rect, dx: i32) -> Rect {
    Rect::new(r.x, r.y, (r.w - dx).max(0), r.h)
}

/// One of `ModulatorRow`'s ten knobs (`msSpec` / `pctSpec` / the inline specs in its constructor).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModKnob {
    Hz,
    Phase,
    Attack,
    Decay,
    Sustain,
    Release,
    Gain,
    Glide,
    Smooth,
    Macro,
}

/// A knob's spec as the C++ `ui::ValueSpec` literals state it. `pixels_for_range` is 200 only for the
/// `msSpec` knobs, 0 elsewhere (the C++ leaves the default).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModKnobSpec {
    pub id: ModKnob,
    pub name: &'static str,
    pub minimum: f64,
    pub maximum: f64,
    pub default: f64,
    pub interval: f64,
    pub pixels_for_range: f64,
}

pub const MOD_KNOBS: [ModKnobSpec; 10] = [
    ModKnobSpec { id: ModKnob::Hz, name: "Rate", minimum: 0.01, maximum: 20.0, default: 1.0, interval: 0.0, pixels_for_range: 0.0 },
    ModKnobSpec { id: ModKnob::Phase, name: "Phase", minimum: 0.0, maximum: 359.0, default: 0.0, interval: 1.0, pixels_for_range: 0.0 },
    ModKnobSpec { id: ModKnob::Attack, name: "Attack", minimum: 0.0, maximum: 2000.0, default: 10.0, interval: 0.0, pixels_for_range: 200.0 },
    ModKnobSpec { id: ModKnob::Decay, name: "Decay", minimum: 0.0, maximum: 5000.0, default: 300.0, interval: 0.0, pixels_for_range: 200.0 },
    ModKnobSpec { id: ModKnob::Sustain, name: "Sustain", minimum: 0.0, maximum: 100.0, default: 60.0, interval: 1.0, pixels_for_range: 0.0 },
    ModKnobSpec { id: ModKnob::Release, name: "Release", minimum: 0.0, maximum: 5000.0, default: 250.0, interval: 0.0, pixels_for_range: 200.0 },
    ModKnobSpec { id: ModKnob::Gain, name: "Gain", minimum: -24.0, maximum: 24.0, default: 0.0, interval: 0.0, pixels_for_range: 0.0 },
    ModKnobSpec { id: ModKnob::Glide, name: "Glide", minimum: 0.0, maximum: 100.0, default: 0.0, interval: 1.0, pixels_for_range: 0.0 },
    ModKnobSpec { id: ModKnob::Smooth, name: "Smooth", minimum: 0.0, maximum: 100.0, default: 0.0, interval: 1.0, pixels_for_range: 0.0 },
    ModKnobSpec { id: ModKnob::Macro, name: "Macro", minimum: 0.0, maximum: 100.0, default: 0.0, interval: 0.0, pixels_for_range: 0.0 },
];

pub fn mod_knob_spec(id: ModKnob) -> ModKnobSpec {
    MOD_KNOBS.iter().copied().find(|s| s.id == id).unwrap()
}

/// The knob's text for a display value (`toText` of its spec): Hz for Rate, degrees for Phase (truncated),
/// `msSpec`'s text for the times, `pctSpec`'s rounded percent, and the signed dB for Gain.
pub fn mod_knob_text(id: ModKnob, v: f64) -> String {
    match id {
        ModKnob::Hz => hz_text(v),
        ModKnob::Phase => phase_text(v),
        ModKnob::Attack | ModKnob::Decay | ModKnob::Release => ms_text(v),
        ModKnob::Sustain | ModKnob::Glide | ModKnob::Smooth | ModKnob::Macro => pct_text(v),
        ModKnob::Gain => gain_text(v),
    }
}

/// The knob's display value of `m` (the C++ getters: phase in degrees, the percents scaled ×100).
pub fn mod_knob_value(m: &Modulator, id: ModKnob) -> f64 {
    match id {
        ModKnob::Hz => m.hz,
        ModKnob::Phase => m.phase as f64 * 360.0,
        ModKnob::Attack => m.attack as f64,
        ModKnob::Decay => m.decay as f64,
        ModKnob::Sustain => m.sustain as f64 * 100.0,
        ModKnob::Release => m.release as f64,
        ModKnob::Gain => m.gain as f64,
        ModKnob::Glide => m.glide as f64 * 100.0,
        ModKnob::Smooth => m.smooth as f64 * 100.0,
        ModKnob::Macro => m.macro_value as f64 * 100.0,
    }
}

/// Writes a turned knob's display value into `m` (the C++ setters, cast back to `f32`).
pub fn set_mod_knob_value(m: &mut Modulator, id: ModKnob, v: f64) {
    match id {
        ModKnob::Hz => m.hz = v,
        ModKnob::Phase => m.phase = (v / 360.0) as f32,
        ModKnob::Attack => m.attack = v as f32,
        ModKnob::Decay => m.decay = v as f32,
        ModKnob::Sustain => m.sustain = (v / 100.0) as f32,
        ModKnob::Release => m.release = v as f32,
        ModKnob::Gain => m.gain = v as f32,
        ModKnob::Glide => m.glide = (v / 100.0) as f32,
        ModKnob::Smooth => m.smooth = (v / 100.0) as f32,
        ModKnob::Macro => m.macro_value = (v / 100.0) as f32,
    }
}

/// The Macro knob's automatable target (`macroSpec.target`): this modulator's own macro, for its index.
pub fn macro_knob_target(index: i32) -> AutomationTarget {
    AutomationTarget { kind: AutomationTargetKind::ModulatorMacro, index, slot: 0, param: 0 }
}

/// A route's depth knob spec (`Depth`, −100…100 %, step 1, truncated-int text).
pub const ROUTE_DEPTH_MIN: f64 = -100.0;
pub const ROUTE_DEPTH_MAX: f64 = 100.0;
/// A route's base knob: `pctSpec("Base", 50)` with its interval cleared.
pub const ROUTE_BASE_DEFAULT: f64 = 50.0;

/// A route depth knob's display value (`routes[r].depth * 100`, 0 when the route is gone).
pub fn route_depth_value(m: &Modulator, r: usize) -> f64 {
    m.routes.get(r).map_or(0.0, |route| route.depth as f64 * 100.0)
}

pub fn set_route_depth_value(m: &mut Modulator, r: usize, v: f64) {
    if let Some(route) = m.routes.get_mut(r) {
        route.depth = (v / 100.0) as f32;
    }
}

/// A route base knob's display value (`max(0, base) * 100`, 0 when the route is gone).
pub fn route_base_value(m: &Modulator, r: usize) -> f64 {
    m.routes.get(r).map_or(0.0, |route| route.base.max(0.0) as f64 * 100.0)
}

pub fn set_route_base_value(m: &mut Modulator, r: usize, v: f64) {
    if let Some(route) = m.routes.get_mut(r) {
        route.base = (v / 100.0) as f32;
    }
}

/// Whether a route's base knob shows (`routes[r].base >= 0`: only a hosted plugin's parameter has one).
pub fn route_base_visible(m: &Modulator, r: usize) -> bool {
    m.routes.get(r).is_some_and(|route| route.base >= 0.0)
}

/// The rate combo's selected id: `r + 1` for the rate within 1e-6 of `m.beats`, else 0 (nothing selected).
pub fn rate_selected_id(m: &Modulator) -> i32 {
    let mut id = 0;
    for (r, rate) in RATES.iter().enumerate() {
        if (rate - m.beats).abs() < 1.0e-6 {
            id = r as i32 + 1;
        }
    }
    id
}

/// `steps.resize (n, 0)` with `n` clamped to 1…32 (the step-count combo's change).
pub fn resize_steps(m: &mut Modulator, n: i32) {
    m.steps.resize(n.clamp(1, 32) as usize, 0.0);
}

/// The step-count combo's selected id: the step count clamped to 1…32.
pub fn step_count_selected_id(m: &Modulator) -> i32 {
    (m.steps.len() as i32).clamp(1, 32)
}

/// One route line of a `ModulatorRow`: its remove ×, depth knob and base knob rectangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModRouteLayout {
    pub remove: Rect,
    pub depth: Rect,
    pub base: Rect,
    pub base_visible: bool,
}

/// Every control rectangle of a `ModulatorRow` (`resized()`), from its local bounds. Invisible controls
/// keep the default (empty) rect and consume no width, exactly as the C++ `box`/`dial` lambdas skip them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModRowLayout {
    pub handle: Rect,
    pub name: Rect,
    pub kind_area: Rect,
    pub host: Rect,
    pub remove: Rect,
    pub assign: Rect,
    pub source: Rect,
    pub shape: Rect,
    pub step_count: Rect,
    pub sync: Rect,
    pub rate: Rect,
    pub hz: Rect,
    pub phase: Rect,
    pub attack: Rect,
    pub decay: Rect,
    pub sustain: Rect,
    pub release: Rect,
    pub gain: Rect,
    pub glide: Rect,
    pub smooth: Rect,
    pub macro_knob: Rect,
    pub unipolar: Rect,
    pub scope: Rect,
    pub routes: Vec<ModRouteLayout>,
}

pub fn mod_row_layout(bounds: Rect, m: &Modulator) -> ModRowLayout {
    let c = mod_row_controls(m);
    let mut out = ModRowLayout {
        handle: Rect::default(), name: Rect::default(), kind_area: Rect::default(), host: Rect::default(),
        remove: Rect::default(), assign: Rect::default(), source: Rect::default(), shape: Rect::default(),
        step_count: Rect::default(), sync: Rect::default(), rate: Rect::default(), hz: Rect::default(),
        phase: Rect::default(), attack: Rect::default(), decay: Rect::default(), sustain: Rect::default(),
        release: Rect::default(), gain: Rect::default(), glide: Rect::default(), smooth: Rect::default(),
        macro_knob: Rect::default(), unipolar: Rect::default(), scope: Rect::default(), routes: Vec::new(),
    };
    // the head row
    let mut head = m_reduced(m_take_top(&mut bounds.clone(), MOD_HEAD_HEIGHT), 6, 4);
    out.handle = m_take_left(&mut head, 20);
    m_take_left(&mut head, 4);
    let name_box = m_take_left(&mut head, 96);
    out.name = m_centre(name_box, 96, 24);
    m_take_left(&mut head, 6);
    out.kind_area = m_take_left(&mut head, 124);
    m_take_left(&mut head, 6);
    let host_box = m_take_left(&mut head, 150);
    out.host = m_centre(host_box, 150, 24);
    let remove_box = m_take_right(&mut head, 26);
    out.remove = m_centre(remove_box, 26, 24);
    m_take_right(&mut head, 6);
    let assign_box = m_take_right(&mut head, 70);
    out.assign = m_centre(assign_box, 70, 24);
    // the control row: combos (height 24, centred), dials (52 wide, full height), 6/4 px gaps
    let mut row = m_reduced(m_take_top(&mut bounds.clone(), MOD_HEAD_HEIGHT + MOD_CONTROL_HEIGHT), 6, 2);
    // (bounds was cloned above for the head; recompute the control strip from the original)
    let _ = &mut row;
    let mut row = {
        let mut b = bounds;
        let mut top = m_take_top(&mut b, MOD_HEAD_HEIGHT);
        let _ = &mut top;
        m_reduced(m_take_top(&mut b, MOD_CONTROL_HEIGHT), 6, 2)
    };
    let mut bx = |r: &mut Rect, w: i32, visible: bool| -> Rect {
        if !visible {
            return Rect::default();
        }
        let taken = m_take_left(r, w);
        let out = m_centre(taken, w, 24);
        m_take_left(r, 6);
        out
    };
    let mut dial = |r: &mut Rect, visible: bool| -> Rect {
        if !visible {
            return Rect::default();
        }
        let out = m_take_left(r, 52);
        m_take_left(r, 4);
        out
    };
    out.source = bx(&mut row, 150, c.source);
    out.shape = bx(&mut row, 120, c.shape);
    out.step_count = bx(&mut row, 56, c.step_count);
    out.sync = bx(&mut row, 48, c.sync);
    out.rate = bx(&mut row, 80, c.rate);
    out.hz = dial(&mut row, c.hz);
    out.phase = dial(&mut row, c.phase);
    out.attack = dial(&mut row, c.attack);
    out.decay = dial(&mut row, c.decay);
    out.sustain = dial(&mut row, c.sustain);
    out.release = dial(&mut row, c.release);
    out.gain = dial(&mut row, c.gain);
    out.glide = dial(&mut row, c.glide);
    out.smooth = dial(&mut row, c.smooth);
    out.macro_knob = dial(&mut row, c.macro_knob);
    out.unipolar = bx(&mut row, 44, c.unipolar);
    out.scope = m_reduced(row, 0, 4);
    // the route lines
    let mut routes_area = {
        let mut b = bounds;
        m_take_top(&mut b, MOD_HEAD_HEIGHT + MOD_CONTROL_HEIGHT);
        m_reduced(b, 6, 0)
    };
    for r in 0..m.routes.len() {
        let mut line = m_take_top(&mut routes_area, MOD_ROUTE_HEIGHT);
        let remove_box = m_take_right(&mut line, 24);
        let remove = m_centre(remove_box, 24, 20);
        let depth = m_take_right(&mut line, 52);
        let base_box = m_take_right(&mut line, 56);
        let base = m_trimmed_right(base_box, 4);
        out.routes.push(ModRouteLayout { remove, depth, base, base_visible: route_base_visible(m, r) });
    }
    out
}

/// The `ModulatorsPanel`'s default size.
pub const MOD_PANEL_WIDTH: i32 = 860;
pub const MOD_PANEL_HEIGHT: i32 = 420;
/// The "+ Add modulator" button's size in the panel head.
pub const MOD_PANEL_ADD_WIDTH: i32 = 160;
pub const MOD_PANEL_ADD_HEIGHT: i32 = 28;

/// The panel's boxes: the Add button (top-left of the 8 px-reduced bounds) and the viewport under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModPanelLayout {
    pub add: Rect,
    pub viewport: Rect,
}

pub fn mod_panel_layout(bounds: Rect) -> ModPanelLayout {
    let mut area = m_reduced(bounds, 8, 8);
    let add = m_take_left(&mut m_take_top(&mut area, MOD_PANEL_ADD_HEIGHT), MOD_PANEL_ADD_WIDTH);
    m_take_top(&mut area, 6);
    ModPanelLayout { add, viewport: area }
}

/// The empty panel's centred text area (`withTrimmedTop (44).reduced (16)`).
pub fn mod_panel_empty_text(bounds: Rect) -> Rect {
    let mut b = bounds;
    m_take_top(&mut b, 44);
    m_reduced(b, 16, 16)
}

/// `layoutList`: each row at the viewport width minus the scrollbar, stacked with a 6 px gap;
/// returns the row rects and the list's total height.
pub fn mod_panel_rows(viewport_width: i32, scrollbar_thickness: i32, heights: &[i32]) -> (Vec<Rect>, i32) {
    let w = viewport_width - scrollbar_thickness;
    let mut y = 0;
    let mut rects = Vec::with_capacity(heights.len());
    for &h in heights {
        rects.push(Rect::new(0, y, w, h));
        y += h + 6;
    }
    (rects, y)
}

/// `paintScope`'s `yOf`: an output value to a y inside the scope rect (3 px inset top and bottom;
/// a unipolar 0..1 value maps straight, a bipolar −1..1 value is folded to 0..1 first).
pub fn scope_y(scope: Rect, unipolar: bool, v: f32) -> f32 {
    let bottom = (scope.y + scope.h) as f32;
    let scaled = if unipolar { v } else { (v + 1.0) * 0.5 };
    bottom - 3.0 - scaled * (scope.h as f32 - 6.0)
}

/// The LFO / Random scope polyline: one sample per pixel across the width, spanning 1 cycle (LFO) or
/// 8 steps (Random). Each point is `(x, y)` in scope coordinates.
pub fn scope_waveform_points(scope: Rect, m: &Modulator) -> Vec<(f32, f32)> {
    let span = if m.kind == ModKind::Lfo { 1.0 } else { 8.0 };
    let width = (scope.w as f32).max(1.0);
    let mut out = Vec::new();
    for x in 0..=(scope.w as i32) {
        let at = span * x as f64 / width as f64;
        let v = if m.kind == ModKind::Lfo { modulator_output(m, at) } else { step_output(m, at) };
        out.push((scope.x as f32 + x as f32, scope_y(scope, m.unipolar, v)));
    }
    // the C++ loops `x <= (int) width`; a negative width never enters, so mirror that
    if scope.w < 0 { out.clear(); }
    out
}

/// One filled step column of the Steps scope drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScopeStepBar {
    pub rect: (f32, f32, f32, f32), // left, top, right, bottom
    pub alpha: f32,
}

/// The Steps scope bars: each step's column from the zero line to its value (a unipolar step is first
/// folded to 0..1, then `yOf` maps it again — the C++ does both), alternating alpha by group of four.
pub fn scope_step_bars(scope: Rect, m: &Modulator) -> Vec<ScopeStepBar> {
    if m.steps.is_empty() {
        return Vec::new();
    }
    let count = m.steps.len() as f32;
    let w = scope.w as f32 / count;
    let zero = scope_y(scope, m.unipolar, 0.0);
    let x0 = scope.x as f32;
    m.steps.iter().enumerate().map(|(k, &step)| {
        let v = if m.unipolar { (step + 1.0) * 0.5 } else { step };
        let y = scope_y(scope, m.unipolar, v);
        let left = x0 + w * k as f32 + 1.0;
        let right = x0 + w * (k as f32 + 1.0) - 1.0;
        ScopeStepBar { rect: (left, y.min(zero), right, y.max(zero) + 1.0), alpha: if (k / 4) % 2 == 0 { 0.75 } else { 0.5 } }
    }).collect()
}

/// The ADSR scope path's anchor and control points (attack corner, decay corner, sustain hold,
/// release corner), in scope coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScopeEnvelope {
    pub start: (f32, f32),
    pub attack_top: (f32, f32),
    pub decay_control: (f32, f32),
    pub decay_end: (f32, f32),
    pub hold_end: (f32, f32),
    pub release_control: (f32, f32),
    pub end: (f32, f32),
}

/// `paintScope`'s envelope geometry: total time scaled by 1.25, attack/decay proportional,
/// a held stretch of 20 % of the width, then the release curve to the end.
pub fn scope_envelope(scope: Rect, m: &Modulator) -> ScopeEnvelope {
    let total = (m.attack + m.decay + m.release).max(1.0) * 1.25;
    let x0 = scope.x as f32 + 3.0;
    let w = scope.w as f32 - 6.0;
    let xa = x0 + w * m.attack / total;
    let xd = xa + w * m.decay / total;
    let xs = xd + w * 0.2;
    let y = |v: f32| scope_y(scope, m.unipolar, v);
    ScopeEnvelope {
        start: (x0, y(0.0)),
        attack_top: (xa, y(1.0)),
        decay_control: ((xa + xd) * 0.5, y(m.sustain)),
        decay_end: (xd, y(m.sustain)),
        hold_end: (xs, y(m.sustain)),
        release_control: (xs + (x0 + w - xs) * 0.25, y(0.0)),
        end: (x0 + w, y(0.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_the_first_free() {
        let mut s = Song::default();
        assert_eq!(next_modulator_name(&s, ModKind::Lfo), "LFO 1");
        s.modulators.push(Modulator { name: "LFO 1".into(), ..Default::default() });
        s.modulators.push(Modulator { name: "LFO 2".into(), ..Default::default() });
        assert_eq!(next_modulator_name(&s, ModKind::Lfo), "LFO 3");
        assert_eq!(next_modulator_name(&s, ModKind::Macro), "Macro 1");
    }

    #[test]
    fn hosting_follows_the_control() {
        let t = AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: 3, ..Default::default() };
        assert_eq!(host_for(&t), AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 3, ..Default::default() });
        let t = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 2, slot: 1, param: 4 };
        assert_eq!(host_for(&t), AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, ..Default::default() });
        assert_eq!(host_for(&AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() }), AutomationTarget::default());
    }

    #[test]
    fn kinds_have_their_defaults() {
        assert!(!make_modulator(ModKind::Lfo).unipolar);
        assert!(make_modulator(ModKind::Envelope).unipolar);
        let steps = make_modulator(ModKind::Steps);
        assert_eq!(steps.steps.len(), 8);
        assert_eq!(steps.beats, 0.25);
        assert_eq!(make_modulator(ModKind::Macro).kind, ModKind::Macro);
    }

    #[test]
    fn adding_routes_and_places() {
        let mut s = Song::default();
        let t = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, ..Default::default() };
        let i = add_modulator(&mut s, ModKind::Lfo, Some(t), -1.0);
        assert_eq!(i, 0);
        assert_eq!(s.modulators[0].name, "LFO 1");
        assert_eq!(s.modulators[0].seed, 1);
        assert_eq!(s.modulators[0].routes.len(), 1);
        assert_eq!(s.modulators[0].routes[0].target, t);
        assert_eq!(s.modulators[0].routes[0].depth, 0.25);
        assert_eq!(s.modulators[0].host, AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, ..Default::default() });
        let j = add_modulator(&mut s, ModKind::Lfo, None, 0.0);
        assert_eq!(j, 1);
        assert_eq!(s.modulators[1].name, "LFO 2");
        assert!(s.modulators[1].routes.is_empty());
    }

    #[test]
    fn the_waveform_and_its_polarity() {
        let m = Modulator { shape: ModShape::Sine, ..Default::default() };
        assert!((modulator_output(&m, 0.0) - 0.0).abs() < 1e-6);
        assert!((modulator_output(&m, 0.25) - 1.0).abs() < 1e-6);
        assert!((modulator_output(&m, 0.75) + 1.0).abs() < 1e-6);
        let u = Modulator { unipolar: true, ..m.clone() };
        assert!((modulator_output(&u, 0.0) - 0.5).abs() < 1e-6);
        assert!((modulator_output(&u, 0.25) - 1.0).abs() < 1e-6);
        let sq = Modulator { shape: ModShape::Square, ..Default::default() };
        assert_eq!(modulator_output(&sq, 0.1), 1.0);
        assert_eq!(modulator_output(&sq, 0.6), -1.0);
        // a phase moves the wave
        let phased = Modulator { phase: 0.25, ..m.clone() };
        assert!((modulator_output(&phased, 0.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn noise_is_repeatable_and_bounded() {
        for step in [-1000i64, -1, 0, 1, 123456789] {
            let a = mod_noise(7, step);
            assert_eq!(a, mod_noise(7, step));
            assert!((-1.0..=1.0).contains(&a));
        }
        assert_ne!(mod_noise(7, 1), mod_noise(8, 1));
        let smooth = Modulator { shape: ModShape::SmoothRandom, seed: 3, ..Default::default() };
        let v = modulator_output(&smooth, 4.5);
        assert!((-1.0..=1.0).contains(&v));
    }

    #[test]
    fn step_modulators_glide() {
        let m = Modulator { kind: ModKind::Steps, steps: vec![1.0, -1.0], glide: 0.0, ..Default::default() };
        assert_eq!(step_output(&m, 0.0), 1.0);
        assert_eq!(step_output(&m, 1.0), -1.0);
        assert_eq!(step_output(&m, 2.0), 1.0); // wraps
        let g = Modulator { glide: 0.5, ..m.clone() };
        // half way through the glide, the S curve is half way between the two values
        assert!((step_output(&g, 1.75) - 0.0).abs() < 1e-6);
        let empty = Modulator { kind: ModKind::Steps, ..Default::default() };
        assert_eq!(step_output(&empty, 0.0), 0.0);
        let uni = Modulator { unipolar: true, kind: ModKind::Steps, steps: vec![1.0], ..Default::default() };
        assert_eq!(step_output(&uni, 0.0), 1.0);
    }

    #[test]
    fn which_modulators_are_deterministic() {
        assert!(deterministic(&Modulator { kind: ModKind::Lfo, sync: true, ..Default::default() }));
        assert!(!deterministic(&Modulator { kind: ModKind::Lfo, sync: false, ..Default::default() }));
        assert!(deterministic(&Modulator { kind: ModKind::Macro, ..Default::default() }));
        assert!(!deterministic(&Modulator { kind: ModKind::Envelope, ..Default::default() }));
        assert!(!deterministic(&Modulator { kind: ModKind::Keytrack, ..Default::default() }));
    }

    #[test]
    fn the_envelope_attacks_sustains_and_releases() {
        use modenv::{envelope, State};
        let m = Modulator { attack: 100.0, decay: 0.0, sustain: 0.5, release: 0.0, ..Default::default() };
        let mut s = State::default();
        envelope(&m, &mut s, true, true, 0.0);
        assert_eq!(s.stage, 1);
        envelope(&m, &mut s, true, false, 0.05);
        assert!((s.level - 0.5).abs() < 1e-6);
        envelope(&m, &mut s, true, false, 0.05);
        assert_eq!(s.stage, 2);
        envelope(&m, &mut s, true, false, 1.0); // decay 0: straight to the sustain
        assert!((s.level - 0.5).abs() < 1e-6);
        envelope(&m, &mut s, false, false, 1.0); // release 0: gone
        assert_eq!(s.stage, 0);
        assert_eq!(s.level, 0.0);
    }

    #[test]
    fn the_follower_follows_the_peak_with_gain() {
        use modenv::{follow, State};
        let m = Modulator { attack: 0.0, release: 0.0, gain: 6.0, ..Default::default() };
        let mut s = State::default();
        follow(&m, &mut s, 0.5, 0.01);
        assert!((s.level - (0.5 * 10.0f32.powf(0.3)).min(1.0)).abs() < 1e-6);
        let slow = Modulator { attack: 1000.0, release: 1000.0, ..Default::default() };
        let mut s = State::default();
        follow(&slow, &mut s, 1.0, 0.001);
        assert!(s.level > 0.0 && s.level < 0.01);
    }

    #[test]
    fn macros_and_tempo_are_not_modulated() {
        let s = Song::default();
        assert!(!can_modulate(&s, &AutomationTarget { kind: AutomationTargetKind::ModulatorMacro, ..Default::default() }));
        assert!(!can_modulate(&s, &AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() }));
        assert!(!can_modulate(&s, &AutomationTarget::default()));
    }

    #[test]
    fn mod_row_labels_and_placement() {
        let mut s = Song::default();
        assert_eq!(insert_label(&s, 0), "Master");
        assert_eq!(insert_label(&s, 3), "Insert 3");
        if s.mixer.len() > 1 {
            s.mixer[1].name = "Drums".into();
        }
        if s.mixer.len() > 1 {
            assert_eq!(insert_label(&s, 1), "Drums");
        }
        assert_eq!(channel_label(&s, -1), "?");
        assert_eq!(channel_label(&s, 999), "?");
        if !s.channels.is_empty() {
            assert_eq!(channel_label(&s, 0), s.channels[0].name);
            let ch_host = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, ..Default::default() };
            assert_eq!(place_name(&s, &ch_host), s.channels[0].name);
        }
        assert_eq!(place_name(&s, &AutomationTarget::default()), "Not placed");
        assert_eq!(place_name(&s, &AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 0, ..Default::default() }), "Master");
    }

    #[test]
    fn mod_row_controls_and_height() {
        let lfo_sync = make_modulator(ModKind::Lfo);
        let c = mod_row_controls(&lfo_sync);
        assert!(c.shape && c.sync && c.rate && !c.hz && c.phase && c.unipolar);
        assert!(!c.step_count && !c.glide && !c.smooth && !c.source && !c.attack && !c.macro_knob);
        assert_eq!(c.rate_tooltip, "Cycle length");

        let mut lfo_free = lfo_sync.clone();
        lfo_free.sync = false;
        let cf = mod_row_controls(&lfo_free);
        assert!(!cf.rate && cf.hz);

        let steps = make_modulator(ModKind::Steps);
        let cs = mod_row_controls(&steps);
        assert!(cs.step_count && cs.glide && cs.sync && cs.rate && !cs.shape && !cs.phase);
        assert_eq!(cs.rate_tooltip, "Step length");

        let env = make_modulator(ModKind::Envelope);
        let ce = mod_row_controls(&env);
        assert!(ce.source && ce.attack && ce.decay && ce.sustain && ce.release && !ce.unipolar && !ce.sync);

        let fol = make_modulator(ModKind::Follower);
        let cfol = mod_row_controls(&fol);
        assert!(cfol.source && cfol.attack && cfol.release && cfol.gain && cfol.unipolar && !cfol.decay);

        let mac = make_modulator(ModKind::Macro);
        assert!(mod_row_controls(&mac).macro_knob);

        assert_eq!(mod_wanted_height(None), 34 + 60 + 52 + 8);
        let mut two_routes = make_modulator(ModKind::Lfo);
        two_routes.routes.push(ModRoute::default());
        two_routes.routes.push(ModRoute::default());
        assert_eq!(mod_wanted_height(Some(&two_routes)), 34 + 60 + 52 * 2 + 8);
    }

    #[test]
    fn mod_row_host_and_source_round_trip() {
        let mut s = Song::default();
        let mut m = make_modulator(ModKind::Follower);
        assert_eq!(selected_host_id(&m), 1);
        assert_eq!(host_from_id(1), AutomationTarget::default());
        let ch = host_from_id(HOST_CHANNEL_BASE + 2);
        assert_eq!(ch, AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 2, ..Default::default() });
        m.host = ch;
        assert_eq!(selected_host_id(&m), HOST_CHANNEL_BASE + 2);
        let ins = host_from_id(HOST_INSERT_BASE + 4);
        assert_eq!(ins, AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 4, ..Default::default() });
        m.host = ins;
        assert_eq!(selected_host_id(&m), HOST_INSERT_BASE + 4);

        let opts = host_options(&s);
        assert_eq!(opts[0], ComboOption::Item { id: 1, label: "Not placed".into() });
        assert_eq!(opts[1], ComboOption::Section("Channels"));

        assert_eq!(selected_source_id(&m), 1);
        assert_eq!(source_from_id(ModKind::Follower, 0), None);
        assert_eq!(source_from_id(ModKind::Follower, 1), Some(AutomationTarget::default()));
        let src = source_from_id(ModKind::Follower, 3).unwrap();
        assert_eq!(src, AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, ..Default::default() });
        m.input = src;
        assert_eq!(selected_source_id(&m), 3);

        let note_src = source_from_id(ModKind::Envelope, 2).unwrap();
        assert_eq!(note_src, AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, ..Default::default() });
        let f_opts = source_options(&s, ModKind::Follower);
        assert_eq!(f_opts[0], ComboOption::Item { id: 1, label: "Where it sits".into() });
        if !s.mixer.is_empty() {
            assert_eq!(f_opts[1], ComboOption::Item { id: 2, label: "Master".into() });
        }
        s.channels.clear();
        assert_eq!(source_options(&s, ModKind::Envelope).len(), 1);
    }

    #[test]
    fn mod_row_step_drawing_captions_and_value_texts() {
        let scope = Rect::new(10, 20, 80, 40);
        assert_eq!(step_from_point(scope, 0, 15.0, 30.0), None);
        assert_eq!(step_from_point(scope, 8, 10.0, 20.0), Some((0, 1.0)));
        assert_eq!(step_from_point(scope, 8, 90.0, 60.0), Some((7, -1.0)));
        let mid = step_from_point(scope, 8, 35.0, 40.0).unwrap();
        assert_eq!(mid.0, 2);
        assert!((mid.1 - 0.0).abs() < 1e-6);

        let s = Song::default();
        let mut fol = make_modulator(ModKind::Follower);
        assert_eq!(scope_caption(&s, &fol), "(place it on an insert)");
        fol.host = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 0, ..Default::default() };
        assert_eq!(scope_caption(&s, &fol), "Follows the level of Master");
        let env = make_modulator(ModKind::Envelope);
        assert_eq!(scope_caption(&s, &env), "(place it on a channel)");
        let mac = make_modulator(ModKind::Macro);
        assert_eq!(scope_caption(&s, &mac), "Move or automate the Macro knob: every target follows it");
        let key = make_modulator(ModKind::Keytrack);
        assert_eq!(scope_caption(&s, &key), "The last note's key on (place it on a channel) (C5 = centre)");
        let vel = make_modulator(ModKind::Velocity);
        assert_eq!(scope_caption(&s, &vel), "The last note's velocity on (place it on a channel)");
        assert_eq!(scope_caption(&s, &make_modulator(ModKind::Lfo)), "");

        assert_eq!(ms_text(5.5), "5.5 ms");
        assert_eq!(ms_text(250.0), "250 ms");
        assert_eq!(ms_text(1500.0), "1.50 s");
        assert_eq!(pct_text(59.6), "60%");
        assert_eq!(hz_text(0.25), "0.25 Hz");
        assert_eq!(hz_text(2.5), "2.5 Hz");
        assert_eq!(phase_text(90.0), "90°");
        assert_eq!(gain_text(6.0), "+6.0 dB");
        assert_eq!(gain_text(-3.5), "-3.5 dB");
        assert_eq!(depth_text(25.0), "+25%");
        assert_eq!(depth_text(-50.0), "-50%");
    }

    #[test]
    fn hosted_targets_routes_and_seeds() {
        use lynx_core::song::channel::ChannelDef;
        use lynx_core::song::mixer::EffectSlot;
        let mut s = Song::default();
        s.channels.push(ChannelDef { instrument: InstrumentKind::Plugin, ..Default::default() });
        s.mixer.resize(1, Default::default());
        s.mixer[0].effects.push(EffectSlot { kind: EffectKind::Plugin, ..Default::default() });
        let ch = AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: 0, param: 0, ..Default::default() };
        let fx = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 0, slot: 0, param: 0 };
        assert!(is_hosted_target(&s, &ch) && is_hosted_target(&s, &fx));
        assert!(can_modulate(&s, &ch) && can_modulate(&s, &fx));
        // a hosted MIDI control cannot be modulated, and a missing slot / channel is not hosted
        let midi = AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: 0, param: midictl::CC_BASE, ..Default::default() };
        assert!(is_hosted_target(&s, &midi) && !can_modulate(&s, &midi));
        assert!(!is_hosted_target(&s, &AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 0, slot: 9, param: 0 }));
        assert!(!is_hosted_target(&s, &AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: 9, param: 0, ..Default::default() }));
        // a hosted route takes the control's value as its base, every other route -1
        assert_eq!(new_route(&s, ch, 0.7).base, 0.7);
        assert_eq!(new_route(&s, ch, -1.0).base, 0.0);
        assert_eq!(new_route(&s, AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, ..Default::default() }, 0.7).base, -1.0);
        // the seed is the position in the list + 1
        let i = add_modulator(&mut s, ModKind::Lfo, None, 0.0);
        let j = add_modulator(&mut s, ModKind::Random, None, 0.0);
        assert_eq!((i, j), (0, 1));
        assert_eq!((s.modulators[0].seed, s.modulators[1].seed), (1, 2));
    }

    #[test]
    fn every_shape_is_bounded_and_periodic() {
        let shapes = [
            ModShape::Sine,
            ModShape::Triangle,
            ModShape::SawUp,
            ModShape::SawDown,
            ModShape::Square,
            ModShape::Random,
            ModShape::SmoothRandom,
        ];
        for shape in shapes {
            for unipolar in [false, true] {
                let m = Modulator { shape, seed: 7, unipolar, ..Default::default() };
                for c in [-2.0, -0.25, 0.0, 0.25, 0.5, 0.75, 1.25, 2.0] {
                    let y = modulator_output(&m, c);
                    assert!((-1.0..=1.0).contains(&y), "{shape:?} {unipolar} at {c}: {y}");
                    // the periodic waves repeat after one cycle; the random ones step to new noise
                    if !matches!(shape, ModShape::Random | ModShape::SmoothRandom) {
                        assert!((y - modulator_output(&m, c + 1.0)).abs() < 1e-5, "{shape:?} repeats at {c}");
                    }
                }
            }
        }
        // the random modulator's smoothing stays on the segment between its two steps
        let smooth = Modulator { kind: ModKind::Random, smooth: 0.5, seed: 3, ..Default::default() };
        for k in -2..3 {
            let a = mod_noise(3, k);
            let b = mod_noise(3, k + 1);
            let y = step_output(&smooth, k as f64 + 0.9);
            assert!(y >= a.min(b) - 1e-6 && y <= a.max(b) + 1e-6);
        }
    }

    // C++-derived tests from tests/Mod177bTests.inc & tests/Mod190oxTests.inc
    #[test]
    fn mod177b_shapes_and_mod190ox_reference() {
        let mut m = Modulator::default();
        assert!((modulator_output(&m, 0.25) - 1.0).abs() < 1e-4);
        assert!((modulator_output(&m, 0.75) + 1.0).abs() < 1e-4);
        m.shape = ModShape::Triangle;
        assert!(modulator_output(&m, 0.0).abs() < 1e-4);
        assert!((modulator_output(&m, 0.25) - 1.0).abs() < 1e-4);
        assert!((modulator_output(&m, 0.75) + 1.0).abs() < 1e-4);
        m.shape = ModShape::Square;
        assert_eq!(modulator_output(&m, 0.1), 1.0);
        assert_eq!(modulator_output(&m, 0.6), -1.0);
        m.phase = 0.5;
        assert_eq!(modulator_output(&m, 0.1), -1.0);
        m.phase = 0.0;
        m.unipolar = true;
        assert_eq!(modulator_output(&m, 0.1), 1.0);
        assert_eq!(modulator_output(&m, 0.6), 0.0);
        m.unipolar = false;
        m.shape = ModShape::SmoothRandom;
        assert!((modulator_output(&m, 4.0 - 1e-6) - modulator_output(&m, 4.0)).abs() < 1e-3);

        let mut steps = make_modulator(ModKind::Steps);
        assert!(steps.steps.len() == 8 && steps.beats == 0.25 && deterministic(&steps));
        steps.steps = vec![1.0, -1.0, 0.5];
        assert_eq!(step_output(&steps, 0.2), 1.0);
        assert_eq!(step_output(&steps, 1.5), -1.0);
        assert_eq!(step_output(&steps, 2.9), 0.5);
        assert_eq!(step_output(&steps, 3.1), 1.0);
        assert_eq!(kind_name(ModKind::Envelope), "ADSR envelope");
    }

    // C++-derived test from tests/Mod190oxTests.inc (mod190ox_envelope_and_follower_reference)
    #[test]
    fn mod190ox_envelope_and_follower_reference() {
        use modenv::{envelope, follow, State};

        let mut env = make_modulator(ModKind::Envelope);
        env.attack = 10.0;
        env.decay = 100.0;
        env.sustain = 0.5;
        env.release = 50.0;
        let mut s = State::default();
        // attack: linear, 1 in 10 ms (1 ms steps)
        envelope(&env, &mut s, true, true, 0.001);
        assert!((s.level - 0.1).abs() < 1.0e-5 && s.stage == 1);
        for _ in 0..4 {
            envelope(&env, &mut s, true, false, 0.001);
        }
        assert!((s.level - 0.5).abs() < 1.0e-4);
        for _ in 0..5 {
            envelope(&env, &mut s, true, false, 0.001);
        }
        assert!(s.level == 1.0 && s.stage == 2);
        // decay: exponential towards sustain, time constant 100 ms
        envelope(&env, &mut s, true, false, 0.1);
        assert!((s.level - (0.5 + 0.5 * (-1.0f32).exp())).abs() < 1.0e-4);
        for _ in 0..100 {
            envelope(&env, &mut s, true, false, 0.05);
        }
        assert!((s.level - 0.5).abs() < 1.0e-3);
        // release: towards 0 with 50 ms; then idle
        envelope(&env, &mut s, false, false, 0.05);
        assert!(s.stage == 4 && (s.level - 0.5 * (-1.0f32).exp()).abs() < 2.0e-3);
        for _ in 0..40 {
            envelope(&env, &mut s, false, false, 0.05);
        }
        assert!(s.level == 0.0 && s.stage == 0);
        // a new note retriggers from where it is
        envelope(&env, &mut s, true, true, 0.005);
        assert!(s.stage == 1 && (s.level - 0.5).abs() < 1.0e-4);

        let mut f = make_modulator(ModKind::Follower);
        f.attack = 10.0;
        f.release = 100.0;
        f.gain = 6.0;
        let mut fs = State::default();
        follow(&f, &mut fs, 0.25, 0.01);
        let input = 0.25 * 10.0f32.powf(6.0 / 20.0);
        assert!((fs.level - input * (1.0 - (-1.0f32).exp())).abs() < 1.0e-4);
        for _ in 0..50 {
            follow(&f, &mut fs, 0.25, 0.01);
        }
        assert!((fs.level - input).abs() < 1.0e-4);
        let top = fs.level;
        follow(&f, &mut fs, 0.0, 0.1);
        assert!((fs.level - top * (-1.0f32).exp()).abs() < 1.0e-4);
    }
}
