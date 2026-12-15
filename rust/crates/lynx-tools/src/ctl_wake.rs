//! Pure logic of `tools/CtlWake.h`: a hint's stable key, hint lookup, the context key splitter,
//! the values a control is tried at, and the verdict record.
//!
//! The wake search (`wake`) needs the instrument engines and is not here. The
//! `Control` / `Hint` callback slots are ported as optional closures: the engine-specific
//! callbacks that fill them are the engine half. `hintsFor` is in `hints`.

use std::fmt;
use std::sync::Arc;

use lynx_core::song::channel::{ChannelDef, InstrumentKind};

use crate::c_text::{atof, atoi};
use crate::ctl_audit::{flipped, Control, Pattern};

// FL's Transistor Bass program row (core/TransistorBass.h tbprog): a random setting keeps it
// and draws no number for it.
pub const TB_PROGRAM: i32 = 102;
pub const TB_PATCH: i32 = 106;

pub const WAKE_DB: f64 = -60.0;

/// A state edit the editor list cannot make (the C++ `Hint::apply`).
pub type HintApply = Arc<dyn Fn(&mut ChannelDef) + Send + Sync>;

#[derive(Clone, Default)]
pub struct Hint {
    pub note: String,
    pub sets: Vec<(i32, f32)>, // parameter index as Control::index, raw value
    pub pattern: String,      // "" or a pat: key it goes with
    pub apply: Option<HintApply>,
    pub scope: String, // "" or the name prefix of the controls the search tries it on
}

impl fmt::Debug for Hint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hint")
            .field("note", &self.note)
            .field("sets", &self.sets)
            .field("pattern", &self.pattern)
            .field("has_apply", &self.apply.is_some())
            .field("scope", &self.scope)
            .finish()
    }
}

impl Hint {
    pub fn apply(&self, d: &mut ChannelDef) {
        if let Some(f) = &self.apply {
            f(d);
        }
    }
}

#[derive(Clone, Debug)]
pub struct Verdict {
    pub control: i32,   // index into the editor list
    pub plain: f64,     // the move with the plain pattern
    pub best: f64,      // the move in the context that woke it
    pub key: String,    // "" = it moves plainly, or it never moved
    pub note: String,
}

impl Default for Verdict {
    fn default() -> Self {
        Self {
            control: 0,
            plain: -300.0,
            best: -300.0,
            key: String::new(),
            note: String::new(),
        }
    }
}

/// A hint's key: `hint:` + a hash of its note, so a survey's keys stay valid when hints are added
/// or reordered.
pub fn hint_id(note: &str) -> String {
    let mut h: u32 = 2166136261; // FNV-1a
    for ch in note.bytes() {
        h = (h ^ ch as u32).wrapping_mul(16777619);
    }
    format!("{h:08x}")
}

/// The hint a key's token names: its id, or (older surveys) its index.
pub fn find_hint(hints: &[Hint], token: &str) -> i32 {
    for (i, h) in hints.iter().enumerate() {
        if hint_id(&h.note) == token {
            return i as i32;
        }
    }
    if !token.is_empty()
        && token.len() < 6
        && token.bytes().all(|c| c.is_ascii_digit())
    {
        if let Ok(i) = token.parse::<i32>() {
            if i < hints.len() as i32 {
                return i;
            }
        }
    }
    -1
}

/// The C++ `split` (a string stream and `getline`): empty fields between separators are kept, a
/// trailing separator adds no last empty field.
pub fn split(s: &str, sep: char) -> Vec<String> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = s.split(sep).map(|p| p.to_string()).collect();
    if s.ends_with(sep) {
        out.pop();
    }
    out
}

/// A control as the context keys see it: its engine index, name, range and current value.
#[derive(Clone, Debug)]
pub struct ContextValue {
    pub index: i32,
    pub name: String,
    pub low: f32,
    pub high: f32,
    pub value: f32,
}

/// The random context's seed for iteration `k`.
pub fn rand_seed(k: i32) -> u32 {
    1730u32.wrapping_add((k as u32).wrapping_mul(7919))
}

/// The random context's next draw (the C++ LCG, top 24 bits).
pub fn rand_next(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    ((*seed >> 8) & 0xffffff) as f32 / 16777216.0
}

/// `std::ostream`'s default float text: 6 significant digits, trailing zeros dropped.
fn format_g6(v: f32) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    if !v.is_finite() {
        return format!("{v}");
    }
    let exp = (v.abs() as f64).log10().floor() as i32;
    if exp < -4 || exp >= 6 {
        let s = format!("{v:.5e}");
        let (m, e) = s.split_once('e').unwrap();
        let m = m.trim_end_matches('0').trim_end_matches('.');
        let e: i32 = e.parse().unwrap();
        format!("{m}e{}{:02}", if e < 0 { "-" } else { "+" }, e.abs())
    } else {
        let decimals = (5 - exp).max(0) as usize;
        let s = format!("{:.*}", decimals, v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// One part of a CtlWake context key that edits controls: `set:i:v`, `hint:id` or `rand:k`.
/// Returns its description, or `None` when the key does not apply.
///
/// `hint` applies the hint's parameter sets (its `apply` edit is engine half). `rand` follows the
/// C++ draw order: Transistor Bass's program row draws nothing, then every other control draws,
/// and only afterwards are the target and the master / volume / output / mute controls skipped.
pub fn context_part(
    part: &str,
    controls: &mut [ContextValue],
    target: i32,
    hints: &[Hint],
    instrument: InstrumentKind,
) -> Option<String> {
    let f = split(part, ':');
    if f.is_empty() {
        return None;
    }
    match f[0].as_str() {
        "set" if f.len() >= 3 => {
            let i = atoi(&f[1]);
            if i < 0 || i >= controls.len() as i32 || i == target {
                return None;
            }
            let v = atof(&f[2]) as f32;
            let k = &mut controls[i as usize];
            k.value = v;
            Some(format!("{} = {}", k.name, format_g6(v)))
        }
        "hint" if f.len() >= 2 => {
            let i = find_hint(hints, &f[1]);
            if i < 0 {
                return None;
            }
            let h = &hints[i as usize];
            for &(index, v) in &h.sets {
                for (j, k) in controls.iter_mut().enumerate() {
                    if k.index == index && j as i32 != target {
                        k.value = v;
                    }
                }
            }
            Some(h.note.clone())
        }
        "rand" if f.len() >= 2 => {
            let mut seed = rand_seed(atoi(&f[1]));
            for (j, k) in controls.iter_mut().enumerate() {
                if instrument == InstrumentKind::Transistorbass
                    && k.index >= TB_PROGRAM
                    && k.index <= TB_PATCH
                {
                    continue;
                }
                let lower = k.name.to_ascii_lowercase();
                let r = rand_next(&mut seed);
                if j as i32 == target
                    || lower.contains("master")
                    || lower == "volume"
                    || lower == "output"
                    || lower.contains("mute")
                {
                    continue;
                }
                k.value = k.low + r * (k.high - k.low);
            }
            Some(format!("random setting {}", f[1]))
        }
        _ => None,
    }
}

/// The `pat:` part of CtlWake's context keys: applies one key (`pat:mono`,
/// `pat:allkeys+pat:retrig`, ...) to the pattern and returns its description, or `None` when the
/// key is not a known pattern token. `set:` / `hint:` / `rand:` keys edit the instrument and are
/// the engine half.
pub fn apply_pat(key: &str, p: &mut Pattern) -> Option<String> {
    let mut texts = Vec::new();
    for part in split(key, '+') {
        let f = split(&part, ':');
        texts.push(apply_pat_token(&f, p)?);
    }
    Some(texts.join(", "))
}

fn apply_pat_token(f: &[String], p: &mut Pattern) -> Option<String> {
    if f.len() < 2 || f[0] != "pat" {
        return None;
    }
    let text = match f[1].as_str() {
        "mono" => {
            p.keys = vec![60];
            p.keys2 = vec![64];
            "a legato second note".to_string()
        }
        "bend" => {
            p.bend = 2.0;
            p.channel_pitch = 200.0;
            "the pitch wheel / PITCH knob up 2 semitones".to_string()
        }
        "mod" => {
            p.mod_wheel = 1.0;
            "the mod wheel at full".to_string()
        }
        "vel" if f.len() >= 3 => {
            p.velocity = atof(&f[2]) as f32;
            format!("velocity {}", f[2])
        }
        "rel" => {
            p.release_velocity = 0.1;
            "a note-off velocity of 0.1".to_string()
        }
        "long" => {
            p.held_blocks = 300;
            p.release_blocks = 60;
            "the notes held 3.5 s".to_string()
        }
        "gap" => {
            p.keys = vec![60];
            p.keys2 = vec![64];
            p.first_off_block = 6;
            p.second_block = 24;
            "a note, a gap, then another note".to_string()
        }
        "offline" => {
            p.offline = true;
            "rendered as an export (offline)".to_string()
        }
        "bpm" => {
            p.bpm = 97.0;
            "a tempo of 97 BPM (tempo-synced times differ from free ones at 120)".to_string()
        }
        "retrig" => {
            p.keys2 = p.keys.clone();
            p.second_block = 4;
            "the chord hit again while it sounds".to_string()
        }
        "pads" => {
            p.keys = (36..=51).collect();
            p.keys2 = p.keys.clone();
            "every pad (keys 36…51)".to_string()
        }
        "allkeys" => {
            p.keys = (0..128).collect();
            p.keys2 = p.keys.clone();
            "every key (0…127: a drum engine's pads wherever they sit)".to_string()
        }
        "overlap" => {
            p.keys = vec![60];
            p.keys2 = vec![64];
            p.second_block = 6;
            p.first_off_block = 24;
            "a second note over the first, the first let go".to_string()
        }
        "one" => {
            p.keys = vec![60];
            p.keys2.clear();
            "one key (60) alone".to_string()
        }
        "vlong" => {
            p.held_blocks = 1100;
            p.release_blocks = 60;
            "the notes held 13 s".to_string()
        }
        "low" | "high" => {
            let d = if f[1] == "low" { -24 } else { 24 };
            for k in &mut p.keys {
                *k += d;
            }
            for k in &mut p.keys2 {
                *k += d;
            }
            if f[1] == "low" {
                "the chord two octaves down".to_string()
            } else {
                "the chord two octaves up".to_string()
            }
        }
        _ => return None,
    };
    Some(text)
}

/// The context of `key`: the edited channel and pattern, plus the C++ note describing it. Returns
/// `None` when the key does not apply. The C++ `context`: `pat:` parts edit the pattern,
/// `set:` / `hint:` / `rand:` parts edit the channel through the controls.
pub fn context(
    key: &str,
    c: &ChannelDef,
    controls: &[Control],
    hints: &[Hint],
    target: i32,
    ctx: &mut ChannelDef,
    p: &mut Pattern,
) -> Option<String> {
    *ctx = c.clone();
    *p = crate::ctl_audit::pattern_for(c.instrument);
    let mut text = String::new();
    for part in split(key, '+') {
        let f = split(&part, ':');
        if f.is_empty() {
            return None;
        }
        match f[0].as_str() {
            "pat" => {
                text += &apply_pat_token(&f, p)?;
            }
            "set" if f.len() >= 3 => {
                let i = atoi(&f[1]);
                if i < 0 || i >= controls.len() as i32 || i == target {
                    return None;
                }
                let v = atof(&f[2]) as f32;
                let k = &controls[i as usize];
                if !k.set(ctx, v) {
                    return None;
                }
                text += &format!("{} = {}", k.name, format_g6(v));
            }
            "hint" if f.len() >= 2 => {
                let i = find_hint(hints, &f[1]);
                if i < 0 {
                    return None;
                }
                let h = &hints[i as usize];
                for &(index, v) in &h.sets {
                    for (j, k) in controls.iter().enumerate() {
                        if k.index == index && j as i32 != target {
                            k.set(ctx, v);
                        }
                    }
                }
                h.apply(ctx);
                text += &h.note;
            }
            "rand" if f.len() >= 2 => {
                let mut seed = rand_seed(atoi(&f[1]));
                for (j, k) in controls.iter().enumerate() {
                    // Transistor Bass's program row picks which program the others edit: keep it, draw no number.
                    if c.instrument == InstrumentKind::Transistorbass
                        && k.index >= TB_PROGRAM
                        && k.index <= TB_PATCH
                    {
                        continue;
                    }
                    let lower = k.name.to_ascii_lowercase();
                    let r = rand_next(&mut seed);
                    if j as i32 == target
                        || lower.contains("master")
                        || lower == "volume"
                        || lower == "output"
                        || lower.contains("mute")
                    {
                        continue;
                    }
                    k.set(ctx, k.low + r * (k.high - k.low));
                }
                text += &format!("random setting {}", f[1]);
            }
            _ => return None,
        }
        text += ", ";
    }
    if text.len() >= 2 {
        text.truncate(text.len() - 2);
    }
    Some(text)
}

/// The values a control is tried at from its current one: the far end, and the near end when the
/// current value is inside.
pub fn values_from(k: &Control, v: f32) -> Vec<f32> {
    let mut out = vec![flipped(k, v)];
    let other = if out[0] == k.low { k.high } else { k.low };
    if (other - v).abs() > 1e-6 * 1.0f32.max((k.high - k.low).abs()) {
        out.push(other);
    }
    // a phase's two ends are the same angle: half a cycle away too. "Phase" too, and Tetra's /
    // Helix's Filter Morph, whose two ends are both the low pass.
    let ends_with = |tail: &str| k.name.ends_with(tail);
    let helix_morph = k.name.starts_with("Filter ") && ends_with(" Morph");
    if ends_with("phase") || ends_with("Phase") || ends_with("Filter Morph") || helix_morph {
        let mid = 0.5 * (k.low + k.high);
        out.push(mid + if v < mid { 0.0 } else { -0.25 * (k.high - k.low) });
    }
    out
}

/// The bookkeeping of the C++ `moveIn`: try each value, keep the largest move, stop once one
/// passes `wakeDb`. A value whose set failed (`None`) is skipped without changing the best.
pub fn move_in<F>(values: &[f32], mut move_db: F) -> f64
where
    F: FnMut(f32) -> Option<f64>,
{
    let mut best = -300.0f64;
    for &to in values {
        if let Some(db) = move_db(to) {
            best = best.max(db);
            if best > WAKE_DB {
                break;
            }
        }
    }
    best
}

/// `moveIn` for one control: read its value, try `valuesFrom`, and render each successful set.
/// The render is the caller's (the engine half).
pub fn move_in_control<R>(k: &Control, d: &mut ChannelDef, mut render: R) -> f64
where
    R: FnMut(&ChannelDef) -> f64,
{
    let Some(v) = k.get(d) else {
        return -300.0;
    };
    let values = values_from(k, v);
    move_in(&values, |to| {
        if k.set(d, to) {
            Some(render(d))
        } else {
            None
        }
    })
}

mod hints;

pub use hints::hints_for;

#[cfg(test)]
mod tests;
