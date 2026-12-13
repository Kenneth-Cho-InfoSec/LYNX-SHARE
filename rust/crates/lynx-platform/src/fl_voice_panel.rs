//! FL's "Envelope / instrument settings" page as a model: the five articulators and the filter (FL's own units, so a
//! block read and written back is the same bytes), the envelope and LFO graph curves as point lists, the time-knob
//! text law, the target tabs' visibility rules, the knob field mapping of refresh/apply, and the `.CHENV` preset
//! record. Port of `src/ui/FlVoicePanel.cpp` plus `src/core/FlVoiceSettings.h` / the `chenv` record of
//! `core/FlControlMenus.h`; the voice processor that plays these and the panel's painting are host glue.

use crate::window_places::Rect;
use std::path::{Path, PathBuf};

pub const TARGET_COUNT: usize = 5;
/// FL's page geometry is drawn 1.2x larger than FL's own pixels at 100 %.
pub const SCALE: f32 = 1.2;
pub const ORIGIN_Y: i32 = 76;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Target {
    Pan = 0,
    Volume = 1,
    Cutoff = 2,    // FL's "Mod X"
    Resonance = 3, // FL's "Mod Y"
    Pitch = 4,
}

impl Target {
    pub fn name(self) -> &'static str {
        match self {
            Target::Pan => "Panning",
            Target::Volume => "Volume",
            Target::Cutoff => "Mod X",
            Target::Resonance => "Mod Y",
            Target::Pitch => "Pitch",
        }
    }
    pub fn from_index(i: i32) -> Target {
        [Target::Pan, Target::Volume, Target::Cutoff, Target::Resonance, Target::Pitch][i.clamp(0, 4) as usize]
    }
    /// The amount knob's full scale for this target (pan ±64, pitch's amount in cents is 2400, the rest ±128).
    pub fn amount_full(self, lfo: bool) -> f32 {
        if self == Target::Pitch {
            2400.0
        } else if lfo && self == Target::Pan {
            64.0
        } else {
            128.0
        }
    }
    /// Panning has no envelope box (its LFO alone moves the pan); the volume envelope has no amount knob.
    pub fn has_envelope(self) -> bool {
        self != Target::Pan
    }
    pub fn envelope_knob_shown(self, knob: usize) -> bool {
        self.has_envelope() && !(knob == 6 && self == Target::Volume)
    }
}

/// One articulator: FL's 17-int record. Times are FL knob values (100 = none … 65536).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Articulator {
    pub flags: i32, // bit 0: envelope times follow tempo; bit 1: the LFO's; bit 5: global LFO
    pub envelope: bool,
    pub delay: i32,
    pub attack: i32,
    pub hold: i32,
    pub decay: i32,
    pub sustain: i32, // 0..128
    pub release: i32,
    pub amount: i32, // −128..128 (pitch: cents)
    pub lfo_delay: i32,
    pub lfo_attack: i32,
    pub lfo_amount: i32,
    pub lfo_speed: i32,
    pub lfo_shape: i32, // 0 sine, 1 triangle, 2 pulse
    pub attack_tension: i32,
    pub decay_tension: i32,
    pub release_tension: i32,
}

impl Default for Articulator {
    fn default() -> Self {
        Self {
            flags: 0,
            envelope: false,
            delay: 100,
            attack: 20000,
            hold: 20000,
            decay: 30000,
            sustain: 50,
            release: 20000,
            amount: 0,
            lfo_delay: 100,
            lfo_attack: 20000,
            lfo_amount: 0,
            lfo_speed: 32950,
            lfo_shape: 0,
            attack_tension: 0,
            decay_tension: 0,
            release_tension: 0,
        }
    }
}

impl Articulator {
    pub fn envelope_tempo(&self) -> bool {
        self.flags & 1 != 0
    }
    pub fn lfo_tempo(&self) -> bool {
        self.flags & 2 != 0
    }
    pub fn lfo_global(&self) -> bool {
        self.flags & 0x20 != 0
    }
    pub fn set_flag(&mut self, bit: i32, on: bool) {
        self.flags = if on { self.flags | bit } else { self.flags & !bit };
    }
    /// The 17-int record in FL's order (an envelope that is on reads/writes as −1).
    pub fn record(&self) -> [i32; 17] {
        [
            self.flags,
            if self.envelope { -1 } else { 0 },
            self.delay,
            self.attack,
            self.hold,
            self.decay,
            self.sustain,
            self.release,
            self.amount,
            self.lfo_delay,
            self.lfo_attack,
            self.lfo_amount,
            self.lfo_speed,
            self.lfo_shape,
            self.attack_tension,
            self.decay_tension,
            self.release_tension,
        ]
    }
    pub fn from_record(r: &[i32; 17]) -> Self {
        Self {
            flags: r[0],
            envelope: r[1] != 0,
            delay: r[2],
            attack: r[3],
            hold: r[4],
            decay: r[5],
            sustain: r[6],
            release: r[7],
            amount: r[8],
            lfo_delay: r[9],
            lfo_attack: r[10],
            lfo_amount: r[11],
            lfo_speed: r[12],
            lfo_shape: r[13],
            attack_tension: r[14],
            decay_tension: r[15],
            release_tension: r[16],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub articulators: [Articulator; TARGET_COUNT],
    pub mod_x: i32,      // 0..256
    pub mod_y: i32,      // 0..256
    pub filter_type: i32, // 0..7
}

impl Default for Settings {
    fn default() -> Self {
        Self { articulators: [Articulator::default(); TARGET_COUNT], mod_x: 256, mod_y: 0, filter_type: 0 }
    }
}

pub const FILTER_NAMES: [&str; 8] = ["Fast LP", "LP", "BP", "HP", "BS", "LP x2", "SVF LP", "SVF LP x2"];
pub const ENVELOPE_KNOB_NAMES: [&str; 7] = ["Delay", "Attack", "Hold", "Decay", "Sustain", "Release", "Amount"];
pub const LFO_KNOB_NAMES: [&str; 4] = ["Delay", "Attack", "Amount", "Speed"];
pub const SHAPE_NAMES: [&str; 3] = ["Sine", "Triangle", "Pulse"];

/// FL's time knob law (`flp::Channel::envelopeTime`): 100 (none) … 65536.
pub fn envelope_time(v: i32) -> f64 {
    if v < 101 {
        0.0
    } else {
        0.064 * (1000f64.powf(v as f64 / 65536.0) - 1.0)
    }
}

/// A time knob's text: seconds, or beats with the tempo switch (the form doubles the seconds to beats).
pub fn time_knob_text(knob_value: f64, synced: bool) -> String {
    let t = envelope_time(knob_value.round() as i32);
    if synced {
        format!("{:.3} beats", t * 2.0)
    } else {
        format!("{:.3} s", t)
    }
}

/// A time knob's typed text back to a knob value (≤ 0 means "none", 100).
pub fn time_knob_value(text: &str, synced: bool) -> f64 {
    let t: f64 = text.trim().parse().unwrap_or(0.0) / if synced { 2.0 } else { 1.0 };
    if t <= 0.0 {
        100.0
    } else {
        (65536.0 * (t / 0.064 + 1.0).ln() / 1000.0f64.ln()).clamp(101.0, 65536.0)
    }
}

/// A percent knob's text (sustain, tensions, Mod X/Y): whole percent of `full`.
pub fn percent_text(v: f64, full: f64) -> String {
    format!("{}%", (v * 100.0 / full).round() as i64)
}
pub fn percent_value(text: &str, full: f64) -> f64 {
    let n: f64 = text.trim().trim_end_matches('%').parse().unwrap_or(0.0);
    n * full / 100.0
}

/// An amount knob's text: percent, or cents on the Pitch target.
pub fn amount_text(v: f64, target: Target, lfo: bool) -> String {
    if target == Target::Pitch {
        format!("{} ct", v.round() as i64)
    } else {
        percent_text(v, target.amount_full(lfo) as f64)
    }
}

/// How wide a time knob's segment is in a graph, as a fraction of the graph (fitted to FL's shots).
pub fn graph_span(knob: i32) -> f32 {
    (((knob - 100) as f32) / 65436.0 * 0.33).clamp(0.0, 0.1)
}

/// FL's tension curve law for a graph segment (`flvp::shape` on the tension −1..1 as knob/128).
pub fn tension_shape(f: f32, tension_knob: i32) -> f32 {
    // The voice's makeTension maps the knob to a curve exponent; the panel's graph uses the shared shape:
    // tension 0 = straight. Approximated by the same power law the audio envelopes use.
    let t = (tension_knob as f32 / 128.0).clamp(-1.0, 1.0);
    if t.abs() < 1e-6 {
        f
    } else {
        let e = 1.0 + t.abs() * 4.0;
        if t > 0.0 { f.powf(e) } else { 1.0 - (1.0 - f).powf(e) }
    }
}

/// The envelope graph as (0..1 x, 0..1 value) points plus its corner nodes: delay, attack, hold, decay to the
/// sustain level, release. `level` folds the amount in (1.0 for volume, |amount|/128 clamped otherwise).
pub fn envelope_curve(a: &Articulator, level: f32) -> (Vec<(f32, f32)>, Vec<(f32, f32)>) {
    let sustain = (a.sustain as f32 / 128.0).clamp(0.0, 1.0);
    let mut points = vec![(0.0f32, 0.0f32)];
    let mut nodes = vec![(0.0f32, 0.0f32)];
    let mut x = 0.0f32;
    let segment = |points: &mut Vec<(f32, f32)>, nodes: &mut Vec<(f32, f32)>, x: &mut f32, knob: i32, from: f32, to: f32, tension: i32| {
        let span = graph_span(knob);
        const STEPS: usize = 16;
        if span > 0.5 / 272.0 {
            for i in 1..=STEPS {
                let f = i as f32 / STEPS as f32;
                let progress = if to >= from { tension_shape(f, tension) } else { 1.0 - tension_shape(1.0 - f, tension) };
                points.push((*x + span * f, from + (to - from) * progress));
            }
        } else {
            points.push((*x + span, to));
        }
        *x += span;
        nodes.push((*x, to));
    };
    segment(&mut points, &mut nodes, &mut x, a.delay, 0.0, 0.0, 0);
    segment(&mut points, &mut nodes, &mut x, a.attack, 0.0, 1.0, a.attack_tension);
    segment(&mut points, &mut nodes, &mut x, a.hold, 1.0, 1.0, 0);
    segment(&mut points, &mut nodes, &mut x, a.decay, 1.0, sustain, a.decay_tension);
    segment(&mut points, &mut nodes, &mut x, a.release, sustain, 0.0, a.release_tension);
    let scale = |pts: &mut Vec<(f32, f32)>| {
        for p in pts.iter_mut() {
            p.1 *= level;
        }
    };
    scale(&mut points);
    scale(&mut nodes);
    (points, nodes)
}

/// The envelope graph's level: the volume envelope is full height, the others scale by |amount|/128.
pub fn envelope_level(a: &Articulator, target: Target) -> f32 {
    if target == Target::Volume {
        1.0
    } else {
        ((a.amount as f32) / 128.0).abs().clamp(0.0, 1.0)
    }
}

/// The LFO graph's value at graph position `x_px` (0..width): flat before the delay, then the shape, fading in
/// over the attack; depth = amount/full clamped to −1..1.
pub fn lfo_value(a: &Articulator, full: f32, x_px: f32, width: f32) -> f32 {
    let depth = ((a.lfo_amount as f32) / full).clamp(-1.0, 1.0);
    let delay = graph_span(a.lfo_delay) * width * 2.0;
    let attack = graph_span(a.lfo_attack) * width * 2.0;
    let period = (((a.lfo_speed - 100) as f32) / 65436.0 * width).max(4.0);
    let t = x_px - delay;
    let mut wave = 0.0f32;
    if t >= 0.0 {
        let phase = (t / period).fract();
        wave = match a.lfo_shape {
            1 => {
                if phase < 0.25 {
                    phase * 4.0
                } else if phase < 0.75 {
                    2.0 - phase * 4.0
                } else {
                    phase * 4.0 - 4.0
                }
            }
            2 => {
                if phase < 0.5 { 1.0 } else { -1.0 }
            }
            _ => (phase * std::f32::consts::TAU).sin(),
        };
        if attack > 0.5 {
            wave *= (t / attack).min(1.0);
        }
    }
    depth * wave
}

/// FL's pixels at 100 % to the panel's: `(x, y-originY) * 1.2`, whole pixels.
pub fn at(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(
        (x as f32 * SCALE).round() as i32,
        ((y - ORIGIN_Y) as f32 * SCALE).round() as i32,
        (w as f32 * SCALE).round() as i32,
        (h as f32 * SCALE).round() as i32,
    )
}

pub fn around(cx: i32, cy: i32, size: i32) -> Rect {
    at(cx - size / 2, cy - size / 2, size, size)
}

/// The panel size: FL's page (572 wide, 322 tall from its top edge) at 1.2x.
pub fn panel_size() -> (i32, i32) {
    ((572.0 * SCALE).round() as i32, ((322 - ORIGIN_Y) as f32 * SCALE).round() as i32)
}

/// The knob values refresh() shows for a target, in control order.
pub fn shown_values(s: &Settings, target: Target) -> Shown {
    let a = &s.articulators[target as usize];
    Shown {
        envelope_on: a.envelope,
        envelope_tempo: a.envelope_tempo(),
        lfo_tempo: a.lfo_tempo(),
        lfo_global: a.lfo_global(),
        envelope: [a.delay, a.attack, a.hold, a.decay, a.sustain, a.release, a.amount],
        tensions: [a.attack_tension, a.decay_tension, a.release_tension],
        lfo: [a.lfo_delay, a.lfo_attack, a.lfo_amount, a.lfo_speed],
        shape: a.lfo_shape.clamp(0, 2),
        mod_x: s.mod_x,
        mod_y: s.mod_y,
        filter_type: s.filter_type.clamp(0, 7),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub envelope_on: bool,
    pub envelope_tempo: bool,
    pub lfo_tempo: bool,
    pub lfo_global: bool,
    pub envelope: [i32; 7],
    pub tensions: [i32; 3],
    pub lfo: [i32; 4],
    pub shape: i32,
    pub mod_x: i32,
    pub mod_y: i32,
    pub filter_type: i32,
}

/// apply(): write the shown values back into `current`'s target (and the filter), FL's flag bits included.
pub fn applied(current: &Settings, target: Target, shown: &Shown) -> Settings {
    let mut next = *current;
    let a = &mut next.articulators[target as usize];
    a.envelope = shown.envelope_on;
    a.set_flag(1, shown.envelope_tempo);
    a.set_flag(2, shown.lfo_tempo);
    a.set_flag(0x20, shown.lfo_global);
    a.delay = shown.envelope[0];
    a.attack = shown.envelope[1];
    a.hold = shown.envelope[2];
    a.decay = shown.envelope[3];
    a.sustain = shown.envelope[4];
    a.release = shown.envelope[5];
    a.amount = shown.envelope[6];
    a.attack_tension = shown.tensions[0];
    a.decay_tension = shown.tensions[1];
    a.release_tension = shown.tensions[2];
    a.lfo_delay = shown.lfo[0];
    a.lfo_attack = shown.lfo[1];
    a.lfo_amount = shown.lfo[2];
    a.lfo_speed = shown.lfo[3];
    a.lfo_shape = shown.shape;
    next.mod_x = shown.mod_x;
    next.mod_y = shown.mod_y;
    next.filter_type = shown.filter_type.clamp(0, 7);
    next
}

// --- .CHENV presets: the shown target's articulator record, 68 bytes (17 little-endian i32) -----------------------

pub const CHENV_SIZE: usize = 68;

pub fn chenv_write(a: &Articulator) -> Vec<u8> {
    let mut out = vec![0u8; CHENV_SIZE];
    for (i, v) in a.record().iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

pub fn chenv_read(bytes: &[u8]) -> Option<Articulator> {
    if bytes.len() < CHENV_SIZE {
        return None;
    }
    let mut r = [0i32; 17];
    for (i, slot) in r.iter_mut().enumerate() {
        *slot = i32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().ok()?);
    }
    Some(Articulator::from_record(&r))
}

/// Load a preset into the shown target; false when the file does not parse.
pub fn load_preset(current: &Settings, target: Target, bytes: &[u8]) -> Option<Settings> {
    let a = chenv_read(bytes)?;
    let mut next = *current;
    next.articulators[target as usize] = a;
    Some(next)
}

/// The preset file name for "Save as...": the typed name made legal + ".CHENV" (empty stays empty).
pub fn preset_file_name(name: &str) -> String {
    let clean = legal_file_name(name.trim());
    if clean.is_empty() {
        String::new()
    } else {
        format!("{clean}.CHENV")
    }
}

/// JUCE File::createLegalFileName's rule, as the panel uses it: illegal characters become '_'.
pub fn legal_file_name(name: &str) -> String {
    name.chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (c as u32) < 0x20 { '_' } else { c })
        .collect()
}

/// A preset file's shown name: its file name without the extension.
pub fn preset_display_name(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The folder "Save as..." writes to, under the settings folder.
pub fn preset_folder() -> PathBuf {
    crate::paths::settings_file("Presets").join("Channel envelopes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_knob_law_round_trips() {
        // flp::Channel::envelopeTime: 100 = none, 65536 = 0.064 * (1000 - 1) s
        assert_eq!(envelope_time(100), 0.0);
        assert!((envelope_time(65536) - 63.936).abs() < 1e-9);
        assert_eq!(time_knob_text(100.0, false), "0.000 s");
        for v in [200.0, 20000.0, 65536.0] {
            let back = time_knob_value(&time_knob_text(v, false), false);
            assert!((back - v).abs() < 1.0, "{v} -> {back}");
            let back_b = time_knob_value(&time_knob_text(v, true), true);
            assert!((back_b - v).abs() < 1.0, "{v} -> {back_b}");
        }
        assert_eq!(time_knob_value("0 s", false), 100.0);
        assert_eq!(time_knob_value("-3 s", false), 100.0);
        assert_eq!(percent_text(64.0, 128.0), "50%");
        assert_eq!(percent_value("25%", 256.0), 64.0);
        assert_eq!(amount_text(1200.0, Target::Pitch, true), "1200 ct");
        assert_eq!(amount_text(64.0, Target::Pan, true), "100%");
        assert_eq!(amount_text(64.0, Target::Pan, false), "50%");
    }

    #[test]
    fn articulator_record_and_flags() {
        let mut a = Articulator::default();
        a.envelope = true;
        a.set_flag(0x20, true);
        assert!(a.lfo_global() && a.envelope);
        let r = a.record();
        assert_eq!(r[1], -1); // FL writes -1 for an envelope that is on
        assert_eq!(Articulator::from_record(&r), a);
        assert_eq!(Target::Pan.amount_full(true), 64.0);
        assert_eq!(Target::Pitch.amount_full(false), 2400.0);
        assert!(!Target::Pan.has_envelope());
        assert!(!Target::Volume.envelope_knob_shown(6));
        assert!(Target::Volume.envelope_knob_shown(5));
    }

    #[test]
    fn envelope_curve_nodes_and_levels() {
        let a = Articulator { amount: 64, sustain: 64, ..Articulator::default() };
        let (pts, nodes) = envelope_curve(&a, envelope_level(&a, Target::Cutoff));
        assert_eq!(nodes.len(), 6); // start, delay, attack, hold, decay, release corners
        assert_eq!(nodes[0], (0.0, 0.0));
        // attack peak scaled by |amount|/128 = 0.5
        assert!((nodes[2].1 - 0.5).abs() < 1e-6);
        // sustain level 64/128 of the peak
        assert!((nodes[4].1 - 0.25).abs() < 1e-6);
        assert_eq!(nodes[5].1, 0.0);
        assert!((pts.last().unwrap().0 - nodes.last().unwrap().0).abs() < 1e-6);
        assert_eq!(envelope_level(&a, Target::Volume), 1.0);
        assert!((graph_span(100) - 0.0).abs() < 1e-9);
        assert!(graph_span(65536) <= 0.1);
    }

    #[test]
    fn lfo_wave_shapes_and_fade_in() {
        let mut a = Articulator { lfo_amount: 128, lfo_speed: 100 + 32768, ..Articulator::default() };
        // before the delay (delay knob 100 = none): value 0 at x=0 only for sine at phase 0
        assert_eq!(lfo_value(&a, 128.0, 0.0, 256.0), 0.0);
        a.lfo_shape = 2; // pulse: +depth right after the (zero) delay while attack fades in from 20000
        let v = lfo_value(&a, 128.0, 1.0, 256.0);
        assert!(v > 0.0 && v <= 1.0);
        a.lfo_shape = 1; // triangle rises 0 -> +1 over the first quarter period
        a.lfo_attack = 100; // no fade-in
        let period = ((32768.0f32) / 65436.0 * 256.0).max(4.0);
        let mid = lfo_value(&a, 128.0, period * 0.125, 256.0);
        assert!((mid - 0.5).abs() < 1e-5, "{mid}");
        // amount 0 stays flat
        a.lfo_amount = 0;
        assert_eq!(lfo_value(&a, 128.0, 50.0, 256.0), 0.0);
    }

    #[test]
    fn shown_applied_round_trip() {
        let mut s = Settings::default();
        s.articulators[Target::Pitch as usize].amount = 1200;
        s.filter_type = 5;
        for t in [Target::Pan, Target::Volume, Target::Cutoff, Target::Resonance, Target::Pitch] {
            let shown = shown_values(&s, t);
            assert_eq!(applied(&s, t, &shown), s);
        }
        let shown = shown_values(&s, Target::Pitch);
        assert_eq!(shown.envelope[6], 1200);
        assert_eq!(shown.filter_type, 5);
        assert_eq!(FILTER_NAMES[shown.filter_type as usize], "LP x2");
    }

    #[test]
    fn chenv_preset_bytes_round_trip() {
        let mut a = Articulator::default();
        a.envelope = true;
        a.attack = 12345;
        let bytes = chenv_write(&a);
        assert_eq!(bytes.len(), 68);
        assert_eq!(chenv_read(&bytes), Some(a));
        assert!(chenv_read(&bytes[..40]).is_none());
        let s = load_preset(&Settings::default(), Target::Volume, &bytes).expect("loads");
        assert_eq!(s.articulators[Target::Volume as usize], a);
        assert_eq!(preset_file_name("  My Env  "), "My Env.CHENV");
        assert_eq!(preset_file_name("a/b"), "a_b.CHENV");
        assert_eq!(preset_file_name("   "), "");
        assert_eq!(preset_display_name(Path::new("/x/y/My Env.CHENV")), "My Env");
    }

    #[test]
    fn panel_geometry_at_fl_pixels() {
        assert_eq!(panel_size(), (686, 295));
        assert_eq!(at(11, 115, 290, 199), Rect::new(13, 47, 348, 239));
        assert_eq!(around(36, 247, 30), at(21, 232, 30, 30));
    }
}
