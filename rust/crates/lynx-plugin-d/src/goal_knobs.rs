//! Port of `src/core/GoalKnobs.{h,cpp}`: one-knob effects (round 190bu). A goal is a plain English word for a
//! result ("Brighter", "Room"); its knob drives several parameters of ONE ordinary LYNX effect through the table
//! here. The slot stays that effect with two small fields (`goal`, `goal_amount`), so every layout sees a normal
//! effect. Every knob at 0 leaves the sound as it was. The laws are piecewise linear over the effect's own 0..1
//! parameter values (five points: 0 / 25 / 50 / 75 / 100 %).

use lynx_core::song::{EffectKind, EffectSlot, MAX_EFFECT_PARAMS};

pub const NONE: i32 = 0;
pub const BRIGHTER: i32 = 1;
pub const ECHO: i32 = 2;
pub const PUNCH: i32 = 3;
pub const ROOM: i32 = 4;
pub const BASS: i32 = 5;
pub const LEVEL: i32 = 6;
pub const DIRTY: i32 = 7;
pub const WARM: i32 = 8;
pub const DUCK: i32 = 9;
pub const COUNT: i32 = 8; // ids 1..=8: the "+" menu's one-knob effects
pub const LAST_ID: i32 = DUCK; // every id with a table entry

/// A new slot of `kind` with the effect's default parameter values (the named ones, from the registry).
pub(crate) fn make_effect_slot(kind: EffectKind) -> EffectSlot {
    let mut slot = EffectSlot::default();
    slot.kind = kind;
    slot.enabled = true;
    for i in 0..lynx_effect_registry::param_count(kind).min(MAX_EFFECT_PARAMS) {
        slot.params[i] = lynx_effect_registry::param_default(kind, i).unwrap_or(0.0);
    }
    slot
}

struct Curve {
    param: &'static str,
    v: [f32; 5],
}

impl Curve {
    const fn three(param: &'static str, at0: f32, at50: f32, at100: f32) -> Self {
        Self { param, v: [at0, (at0 + at50) * 0.5, at50, (at50 + at100) * 0.5, at100] }
    }
    const fn five(param: &'static str, a: f32, b: f32, c: f32, d: f32, e: f32) -> Self {
        Self { param, v: [a, b, c, d, e] }
    }
}

struct Goal {
    name: &'static str,
    description: &'static str,
    kind: EffectKind,
    start: f32, // the knob's place in a new slot
    curves: &'static [Curve],
}

// Facet EQ's values, from its own laws (effect_laws / FacetEq): the Hz and dB laws and the shape encoding.
fn facet_hz(hz: f64) -> f32 {
    ((hz / 10.0).ln() / 3000f64.ln()).clamp(0.0, 1.0) as f32
}
fn facet_db(db: f64) -> f32 {
    (db / 60.0 + 0.5).clamp(0.0, 1.0) as f32
}
fn facet_shape(index: f32) -> f32 {
    index / 8.0 // Off 0, Bell 1/8, LowShelf 2/8, …
}

// Fruity Limiter's control ranges (FruityDynamics limiterMin/Max): index 8 = Comp. threshold, 9 = Ratio,
// 10 = Knee, 11 = Comp. attack, 12 = Comp. release.
const LIMITER_MIN: [i32; 18] = [0, 0, 0, 0, 1, 0, 1, 0, 0, -1000, -1000, 0, 0, 1, 0, 0, 0, 0];
const LIMITER_MAX: [i32; 18] = [2000, 1000, 2000, 10000, 8, 10000, 8, 10000, 1000, 1000, 1000, 10000, 10000, 8, 10000, 1000, 1000, 10000];
fn limiter_normalised(control: usize, raw: f64) -> f32 {
    let (lo, hi) = (LIMITER_MIN[control] as f64, LIMITER_MAX[control] as f64);
    if hi > lo {
        ((raw.round() as i32).clamp(LIMITER_MIN[control], LIMITER_MAX[control]) - LIMITER_MIN[control]) as f32
            / (hi - lo) as f32
    } else {
        0.0
    }
}

fn table() -> &'static [Goal; 9] {
    static GOALS: [Goal; 9] = [
        Goal {
            name: "Brighter",
            description: "More air and presence.",
            kind: EffectKind::Aether,
            start: 0.5,
            curves: &[
                Curve::three("Dynamic", 1.0, 1.0, 1.0),
                Curve::five("High air", 0.0, 0.03, 0.06, 0.08, 0.10),
                Curve::five("Mid air", 0.0, 0.20, 0.40, 0.52, 0.62),
                Curve::three("Air", 0.0, 0.0, 0.0),
                Curve::three("Harmonics", 0.0, 0.0, 0.0),
                Curve::five("Output", 0.5, 0.47, 0.445, 0.43, 0.42),
                Curve::three("Mix", 1.0, 1.0, 1.0),
            ],
        },
        Goal {
            name: "Echo",
            description: "A tempo-synced echo.",
            kind: EffectKind::Echoform,
            start: 0.4,
            curves: &[
                Curve::three("Mix", 0.0, 0.22, 0.38),
                Curve::three("Feedback", 0.10, 0.18, 0.28),
                Curve::three("Low cut", 0.15, 0.15, 0.15),
                Curve::three("High cut", 0.55, 0.45, 0.38),
                Curve::three("Ducking", 0.0, 0.15, 0.30),
                Curve::three("Style", 0.0, 0.0, 0.0),
                Curve::three("Sync L", 0.5, 0.5, 0.5),
                Curve::three("Note L", 0.4, 0.4, 0.4),
                Curve::three("Sync R", 0.5, 0.5, 0.5),
                Curve::three("Note R", 0.4, 0.4, 0.4),
            ],
        },
        Goal {
            name: "Punch",
            description: "Sharper hits, more snap.",
            kind: EffectKind::StrikeShaper,
            start: 0.5,
            curves: &[
                Curve::five("Attack", 0.5, 0.62, 0.74, 0.83, 0.92),
                Curve::five("Sustain", 0.5, 0.485, 0.47, 0.445, 0.42),
                Curve::three("Guard", 1.0, 1.0, 1.0),
                Curve::five("Output", 0.5, 0.49, 0.475, 0.46, 0.45),
                Curve::three("Mix", 1.0, 1.0, 1.0),
            ],
        },
        Goal {
            name: "Room",
            description: "Place the sound in a room.",
            kind: EffectKind::Atrium,
            start: 0.35,
            curves: &[
                Curve::three("Mix", 0.0, 0.20, 0.40),
                Curve::three("Decay", 0.36, 0.44, 0.50),
                Curve::three("Late size", 0.45, 0.45, 0.45),
                Curve::three("Predelay", 0.05, 0.05, 0.05),
                Curve::three("Low cut", 0.20, 0.20, 0.20),
            ],
        },
        Goal {
            name: "Bass",
            description: "Fuller low end.",
            kind: EffectKind::FacetEq,
            start: 0.5,
            curves: &[], // (built from Facet's own laws: the bass branch of each_move)
        },
        Goal {
            name: "Level",
            description: "Evens out loud and quiet parts.",
            kind: EffectKind::GlowLeveler,
            start: 0.45,
            curves: &[
                Curve::three("Auto makeup", 1.0, 1.0, 1.0),
                Curve::three("Makeup ref", 0.0, 0.0, 0.0),
                Curve::three("Voicing", 0.0, 0.0, 0.0),
                Curve::five("Peak reduction", 0.0, 0.42, 0.64, 0.74, 0.82),
                Curve::five("Gain", 0.0, 0.03, 0.075, 0.105, 0.135),
                Curve::three("Mix", 1.0, 1.0, 1.0),
            ],
        },
        Goal {
            name: "Dirty",
            description: "Grit and distortion.",
            kind: EffectKind::Ember,
            start: 0.4,
            curves: &[
                Curve::three("Style", 0.75, 0.75, 0.75),
                Curve::five("Drive", 0.0, 0.20, 0.36, 0.48, 0.58),
                Curve::five("Tone", 0.5, 0.52, 0.55, 0.58, 0.60),
                Curve::three("Low cut", 0.0, 0.0, 0.0),
                Curve::three("High cut", 1.0, 1.0, 1.0),
                Curve::three("Auto gain", 1.0, 1.0, 1.0),
                Curve::five("Output", 0.5, 0.5, 0.5, 0.49, 0.48),
                Curve::five("Mix", 0.0, 0.40, 0.70, 0.75, 0.80),
            ],
        },
        Goal {
            name: "Warm",
            description: "Gentle saturation, softer highs.",
            kind: EffectKind::Ember,
            start: 0.4,
            curves: &[
                Curve::three("Style", 0.0, 0.0, 0.0),
                Curve::three("Drive", 0.0, 0.26, 0.48),
                Curve::three("Tone", 0.5, 0.44, 0.38),
                Curve::three("Low cut", 0.0, 0.0, 0.0),
                Curve::three("High cut", 1.0, 0.90, 0.80),
                Curve::three("Auto gain", 1.0, 1.0, 1.0),
                Curve::three("Output", 0.5, 0.5, 0.5),
                Curve::three("Mix", 0.0, 1.0, 1.0),
            ],
        },
        Goal {
            name: "Duck",
            description: "Dips this track on every hit of another track (sidechain).",
            kind: EffectKind::FruityLimiter,
            start: 0.55,
            curves: &[], // (built from the limiter's own laws: the duck branch of each_move)
        },
    ];
    &GOALS
}

fn goal_of(id: i32) -> Option<&'static Goal> {
    if id >= 1 && id <= LAST_ID {
        Some(&table()[id as usize - 1])
    } else {
        None
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn at5(v: &[f32; 5], amount: f32) -> f32 {
    let x = amount.clamp(0.0, 1.0) * 4.0;
    let i = (x as i32).min(3) as usize;
    lerp(v[i], v[i + 1], x - i as f32)
}

fn param_index(kind: EffectKind, name: &str) -> i32 {
    for i in 0..lynx_effect_registry::param_count(kind) {
        if lynx_effect_registry::param_name(kind, i) == Some(name) {
            return i as i32;
        }
    }
    -1
}

fn clamp01(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

/// Every parameter goal `id` writes with its knob at `amount`, in the table's order.
fn each_move(id: i32, amount: f32, f: &mut dyn FnMut(i32, f32)) {
    let Some(g) = goal_of(id) else { return };
    let amount = clamp01(amount);
    if id == DUCK {
        // Fruity Limiter's compressor (FL's laws), at 0 / 25 / 50 / 75 / 100 %: the threshold (0 dB = the
        // compressor off: the knob at 0 leaves the track as it was), the ratio, a hard knee, 1 ms attack and
        // the release (about 150 ms at half).
        const THRESHOLD_DB: [f32; 5] = [0.0, -12.0, -24.0, -32.0, -40.0];
        const RATIO: [f32; 5] = [1.0, 3.0, 6.0, 10.0, 20.0];
        const RELEASE_MS: [f32; 5] = [120.0, 135.0, 150.0, 180.0, 220.0];
        let (ln7, ln51, ln501) = (7f64.ln(), 51f64.ln(), 501f64.ln());
        let gain = 10f64.powf(at5(&THRESHOLD_DB, amount) as f64 / 20.0);
        f(8, limiter_normalised(8, 1000.0 * (1.0 + 6.0 * gain).ln() / ln7)); // Comp. threshold (law7)
        f(9, limiter_normalised(9, 1000.0 * ((at5(&RATIO, amount) as f64 - 1.0) / 0.38 + 1.0).ln() / ln51)); // Ratio n:1
        f(10, limiter_normalised(10, 0.0)); // Knee: hard
        f(11, limiter_normalised(11, 10000.0 * 1.5f64.ln() / ln501)); // Comp. attack 1 ms
        f(12, limiter_normalised(12, 10000.0 * (1.0 + at5(&RELEASE_MS, amount) as f64 / 4.0).ln() / ln501)); // Comp. release
        return;
    }
    if id == BASS {
        // band 1 a low shelf at 90 Hz, band 3 a wide bell at 300 Hz, the output (dB at 0 / 25 / 50 / 75 / 100 %)
        const SHELF: [f32; 5] = [0.02, 2.2, 4.0, 5.6, 7.0];
        const CUT: [f32; 5] = [-0.02, -0.4, -0.8, -1.2, -1.6];
        const OUTPUT: [f32; 5] = [0.0, -0.5, -1.0, -1.6, -2.2];
        let param = |band: i32, field: i32| band * 5 + field;
        f(param(0, 0), facet_shape(2.0)); // lowShelf
        f(param(0, 1), facet_hz(90.0));
        f(param(0, 2), facet_db(at5(&SHELF, amount) as f64));
        f(param(2, 0), facet_shape(1.0)); // bell
        f(param(2, 1), facet_hz(300.0));
        f(param(2, 2), facet_db(at5(&CUT, amount) as f64));
        // (Facet's Output: ±24 dB over 0..1)
        let out = param_index(EffectKind::FacetEq, "Output");
        if out >= 0 {
            f(out, 0.5 + at5(&OUTPUT, amount) / 48.0);
        }
        return;
    }
    for c in g.curves {
        let p = param_index(g.kind, c.param);
        if p >= 0 && (p as usize) < MAX_EFFECT_PARAMS {
            f(p, clamp01(at5(&c.v, amount)));
        }
    }
}

/// The goal's English name ("" for a bad id).
pub fn name(id: i32) -> &'static str {
    goal_of(id).map(|g| g.name).unwrap_or("")
}

/// One short line about the goal.
pub fn description(id: i32) -> &'static str {
    goal_of(id).map(|g| g.description).unwrap_or("")
}

/// The effect a goal's slot holds (`Eq` for a bad id).
pub fn kind_of(id: i32) -> EffectKind {
    goal_of(id).map(|g| g.kind).unwrap_or(EffectKind::Eq)
}

/// Where the knob starts when the effect is added.
pub fn default_amount(id: i32) -> f32 {
    goal_of(id).map(|g| g.start).unwrap_or(0.5)
}

/// The id of the goal with `name` (0 when none).
pub fn id_of_name(text: &str) -> i32 {
    for id in 1..=COUNT {
        if text == name(id) {
            return id;
        }
    }
    NONE
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub param: i32,
    pub value: f32,
}

/// The parameters goal `id` writes with its knob at `amount` (0..1), in the table's order. Empty for a bad id.
pub fn mapping(id: i32, amount: f32) -> Vec<Move> {
    let mut moves = Vec::new();
    each_move(id, amount, &mut |p, v| moves.push(Move { param: p, value: v }));
    moves
}

/// The same written into `params` (the effect's other parameters untouched).
pub fn write_params(id: i32, amount: f32, params: &mut [f32]) {
    each_move(id, amount, &mut |p, v| params[p as usize] = v);
}

/// A new slot of the goal's effect with the knob at `amount` (< 0: the goal's default). An ordinary Eq slot for
/// a bad id.
pub fn make(id: i32, amount: f32) -> EffectSlot {
    let Some(g) = goal_of(id) else {
        return make_effect_slot(EffectKind::Eq);
    };
    let mut slot = make_effect_slot(g.kind);
    slot.goal = id as u8;
    set_amount(&mut slot, if amount < 0.0 { g.start } else { amount });
    slot
}

/// Turns the knob: writes the mapped parameters and `goal_amount`. Nothing happens to a slot without a goal, or
/// whose effect is not the goal's.
pub fn set_amount(slot: &mut EffectSlot, amount: f32) {
    if goal_of(slot.goal as i32).is_none() || kind_of(slot.goal as i32) != slot.kind {
        return;
    }
    slot.goal_amount = clamp01(amount);
    for m in mapping(slot.goal as i32, slot.goal_amount) {
        slot.params[m.param as usize] = m.value;
    }
}

/// The slot is still a one-knob effect: it has a goal, holds the goal's effect, and the mapped parameters are
/// where the knob put them.
pub fn active(slot: &EffectSlot) -> bool {
    let id = slot.goal as i32;
    if goal_of(id).is_none() || kind_of(id) != slot.kind {
        return false;
    }
    let mut same = true;
    each_move(id, slot.goal_amount, &mut |p, v| {
        same = same && (slot.params[p as usize] - v).abs() <= 1.0e-4;
    });
    same
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/SimpleFx190buTests.inc: simplefx190bu_goal_table
    #[test]
    fn goal_table() {
        // every parameter the table names exists in its effect
        let moves = [0usize, 7, 10, 5, 5, 7, 6, 8, 8];
        let mut names = std::collections::BTreeSet::new();
        for id in 1..=COUNT {
            let name = name(id);
            assert!(!name.is_empty() && names.insert(name), "id {id}");
            assert!(description(id).len() > 4, "id {id}");
            assert_eq!(id_of_name(name), id);
            let d = default_amount(id);
            assert!(d > 0.0 && d < 1.0, "id {id}");
            assert_eq!(mapping(id, 0.5).len(), moves[id as usize], "id {id}");
            // every value stays in 0..1 and moves one way only as the knob goes up
            let mut before = mapping(id, 0.0);
            let mut direction = vec![0i32; before.len()];
            for step in 1..=20 {
                let now = mapping(id, step as f32 / 20.0);
                assert_eq!(now.len(), before.len());
                for i in 0..now.len() {
                    assert_eq!(now[i].param, before[i].param);
                    assert!(now[i].param >= 0 && (now[i].param as usize) < MAX_EFFECT_PARAMS);
                    assert!(now[i].value >= 0.0 && now[i].value <= 1.0, "id {id} step {step}");
                    let d = if now[i].value > before[i].value + 1.0e-7 { 1 } else if now[i].value < before[i].value - 1.0e-7 { -1 } else { 0 };
                    assert!(d == 0 || direction[i] == 0 || d == direction[i], "id {id} param {}", now[i].param);
                    if d != 0 {
                        direction[i] = d;
                    }
                }
                before = now;
            }
            // the knob moves something
            assert_ne!(mapping(id, 0.0), mapping(id, 1.0), "id {id}");

            // a new slot: the goal's effect with the knob at its start
            let mut slot = make(id, -1.0);
            assert_eq!(slot.kind, kind_of(id));
            assert_eq!(slot.goal as i32, id);
            assert!(active(&slot), "id {id}");
            assert!((slot.goal_amount - default_amount(id)).abs() < 1.0e-6);
            set_amount(&mut slot, 0.8);
            assert!(active(&slot));
            assert!((slot.goal_amount - 0.8).abs() < 1.0e-6);
            for m in mapping(id, 0.8) {
                assert_eq!(slot.params[m.param as usize], m.value);
            }
            set_amount(&mut slot, 7.0); // clamped
            assert_eq!(slot.goal_amount, 1.0);
            // a parameter moved by hand: an ordinary slot, until the knob is turned again
            let moved = mapping(id, 1.0).last().unwrap().param as usize;
            slot.params[moved] = if slot.params[moved] > 0.5 { 0.1 } else { 0.9 };
            assert!(!active(&slot), "id {id}");
            set_amount(&mut slot, 0.3);
            assert!(active(&slot), "id {id}");
            // the same slot holding another effect is not a one-knob effect
            slot.kind = EffectKind::Eq;
            let params = slot.params;
            assert!(!active(&slot));
            set_amount(&mut slot, 0.9);
            assert_eq!(slot.params, params);
            assert!((slot.goal_amount - 0.3).abs() < 1.0e-6);
        }
        assert!(mapping(0, 0.5).is_empty() && mapping(LAST_ID + 1, 0.5).is_empty());
        assert!(name(0).is_empty() && id_of_name("Nope") == 0 && id_of_name("") == 0);
        let plain = make(0, -1.0);
        assert_eq!(plain.goal, 0);
        assert!(!active(&plain));
        assert!(!active(&make_effect_slot(EffectKind::Atrium)));
    }

    #[test]
    fn duck_and_bass_laws() {
        // Duck at 0 leaves the track as it was (threshold 0 dB); at half the compressor bites.
        let at0 = mapping(DUCK, 0.0);
        assert_eq!(at0.len(), 5);
        assert_eq!(at0[0].param, 8);
        let at_half = mapping(DUCK, 0.5);
        // the raw threshold goes from 0 dB to -24 dB, and the normalised value follows it down
        assert!(at_half[0].value < at0[0].value, "threshold moves down");
        // Bass writes Facet's band 1 shelf + band 3 bell + Output.
        let bass = mapping(BASS, 0.5);
        assert_eq!(bass.len(), 7);
        assert_eq!(bass[0].param, 0);
        assert!(name(DUCK) == "Duck" && kind_of(DUCK) == EffectKind::FruityLimiter);
        assert_eq!(id_of_name("Brighter"), BRIGHTER);
    }
}
