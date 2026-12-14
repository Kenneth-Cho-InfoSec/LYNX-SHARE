//! The channel "Misc" page: levels, polyphony, time, tracking, cut groups, arpeggiator, echo delay and
//! the root-note keyboard. Port of the logic of `MiscPanel` and `RootKeyboard` in
//! `src/ui/ChannelSettings.cpp` (with FL's time-knob law from `core/ChannelMiscFx.cpp`).

use crate::geom::RectF;
use lynx_core::notenames;
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::values::NoteTracking;

pub const PREFERRED_WIDTH: i32 = 800;
pub const PREFERRED_HEIGHT: i32 = 360;

/// The Gate knob's maximum: "Off" (no gate).
pub const GATE_OFF: i32 = 1446;

/// An integer control shown as a number, 0 as "--" (C++ `countSpec`): FL's empty number boxes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountSpec {
    pub name: String,
    pub maximum: i32,
    pub default_value: i32,
}

impl CountSpec {
    pub fn new(name: &str, maximum: i32, default_value: i32) -> Self {
        Self { name: name.to_owned(), maximum, default_value }
    }

    /// The drag distance that sweeps the range: 5 px a value, kept 60…400.
    pub fn pixels_for_range(&self) -> f64 {
        (5.0 * self.maximum as f64).clamp(60.0, 400.0)
    }

    /// The shown text: `custom` when the control has its own (a note name), else the number, 0 as "--".
    pub fn text(&self, v: f64, custom: Option<&dyn Fn(i32) -> String>) -> String {
        let i = v.round() as i32;
        match custom {
            Some(f) => f(i),
            None if i == 0 => "--".into(),
            None => i.to_string(),
        }
    }

    /// Reads typed text: its digits (a unit or a sign is dropped); no digit reads as 0.
    pub fn parse(&self, typed: &str) -> f64 {
        let digits: String = typed.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() { 0.0 } else { digits.parse().unwrap_or(0.0) }
    }
}
/// FL's time-knob scale (Gate and Shift).
pub fn fl_time_knob_beats(v: i32) -> f64 {
    if v <= 0 {
        return 0.0;
    }
    (27f64.powf(v as f64 / 1024.0) - 1.0) * 48.0 / 26.0 / 192.0
}

pub fn fl_time_knob_value(beats: f64) -> i32 {
    if beats <= 0.0 {
        return 0;
    }
    (1024.0 * (beats * 192.0 * 26.0 / 48.0 + 1.0).ln() / 27f64.ln()).round() as i32
}

/// The steps:ticks text of a time knob (24 ticks per step).
pub fn time_text(v: i32, maximum: i32, off_at_max: bool) -> String {
    if off_at_max && v >= maximum {
        return "Off".into();
    }
    let ticks = (fl_time_knob_beats(v) * 96.0).round() as i32;
    format!("{}:{:02}", ticks / 24, ticks % 24)
}

/// The Gate knob's value: GATE_OFF when there is no gate.
pub fn gate_knob(d: &ChannelDef) -> i32 {
    if d.misc.gate_beats > 0.0 { fl_time_knob_value(d.misc.gate_beats as f64) } else { GATE_OFF }
}

pub fn set_gate(d: &mut ChannelDef, v: i32) {
    d.misc.gate_beats = if v >= GATE_OFF { 0.0 } else { fl_time_knob_beats(v).max(1.0 / 96.0) as f32 };
}

pub fn shift_knob(d: &ChannelDef) -> i32 {
    fl_time_knob_value(d.misc.shift_beats as f64)
}

pub fn set_shift(d: &mut ChannelDef, v: i32) {
    d.misc.shift_beats = fl_time_knob_beats(v) as f32;
}

/// FL's arpeggiator directions.
pub const ARP_DIRECTIONS: [&str; 6] = ["Off", "Up", "Down", "Up and down", "Random", "Up and down (sticky)"];

/// LYNX's chord choices for the arpeggiator (the piano roll's chord stamps).
pub const ARP_CHORDS: [(&str, &[i32]); 11] = [
    ("Major", &[0, 4, 7]),
    ("Minor", &[0, 3, 7]),
    ("Dim", &[0, 3, 6]),
    ("Aug", &[0, 4, 8]),
    ("Sus2", &[0, 2, 7]),
    ("Sus4", &[0, 5, 7]),
    ("7", &[0, 4, 7, 10]),
    ("Maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("m9", &[0, 3, 7, 10, 14]),
    ("Octave", &[0, 12]),
];

/// The arpeggiator's step lengths.
pub const ARP_SPEEDS: [(&str, f32); 6] =
    [("1/4", 1.0), ("1/8", 0.5), ("1/8 triplet", 1.0 / 3.0), ("1/16", 0.25), ("1/16 triplet", 1.0 / 6.0), ("1/32", 0.125)];

/// The chord combo's id for a chord: 1 = Auto (sustain), 2 = None (octaves), 3 + its index in
/// [`ARP_CHORDS`]; 0 = a chord FL has and LYNX doesn't list.
pub fn arp_chord_id(chord: &[i32]) -> i32 {
    if chord.is_empty() {
        return 1;
    }
    if chord == [0] {
        return 2;
    }
    ARP_CHORDS.iter().position(|(_, notes)| *notes == chord).map_or(0, |i| i as i32 + 3)
}

/// The chord a combo id sets, when it is one of the listed ones.
pub fn chord_for_id(id: i32) -> Option<Vec<i32>> {
    match id {
        1 => Some(Vec::new()),
        2 => Some(vec![0]),
        _ if id >= 3 && (id - 3) < ARP_CHORDS.len() as i32 => Some(ARP_CHORDS[(id - 3) as usize].1.to_vec()),
        _ => None,
    }
}

/// The combo id the arpeggiator's step length shows (0 = not one of the list: the beats text).
pub fn arp_speed_index(step_beats: f32) -> i32 {
    ARP_SPEEDS.iter().position(|(_, b)| (b - step_beats).abs() < 1e-4).map_or(0, |i| i as i32 + 1)
}

/// FL's Root note keyboard: a sampler's sample plays at its own pitch on the root, so picking a root moves its
/// pitch by the root's change (within ±24 st) and keeps the root in 0…127.
pub fn set_root_note(d: &mut ChannelDef, key: i32) {
    if d.instrument == InstrumentKind::Sampler {
        let pitch = (d.sampler.pitch + (d.misc.root_note - key) as f32).clamp(-24.0, 24.0);
        let moved = (pitch - d.sampler.pitch).round() as i32;
        d.sampler.pitch = pitch;
        d.misc.root_note = (d.misc.root_note - moved).clamp(0, 127);
    } else {
        d.misc.root_note = key;
    }
}

/// The key-region ruler: the notes the channel plays.
pub fn set_key_region(d: &mut ChannelDef, low: i32, high: i32) {
    d.key_low = low.clamp(0, 127);
    d.key_high = high.clamp(d.key_low, 127);
}

/// The channels that make no sound of their own (or, for audio clips, nothing to make mono).
pub fn channel_has_mono(d: &ChannelDef) -> bool {
    !matches!(
        d.instrument,
        InstrumentKind::AudioClip
            | InstrumentKind::Controller
            | InstrumentKind::MidiOut
            | InstrumentKind::Layer
            | InstrumentKind::Dashboard
            | InstrumentKind::Voltage
            | InstrumentKind::Vfx
            | InstrumentKind::Videoplayer
            | InstrumentKind::Fruitydance
            | InstrumentKind::Wasp
    )
}

/// Which tracking row (Key / Vol) the page edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TrackingTarget {
    Key,
    #[default]
    Velocity,
}

pub fn tracking(d: &ChannelDef, target: TrackingTarget) -> &NoteTracking {
    match target {
        TrackingTarget::Key => &d.misc.key,
        TrackingTarget::Velocity => &d.misc.velocity,
    }
}

pub fn tracking_mut(d: &mut ChannelDef, target: TrackingTarget) -> &mut NoteTracking {
    match target {
        TrackingTarget::Key => &mut d.misc.key,
        TrackingTarget::Velocity => &mut d.misc.velocity,
    }
}

/// The Mid knob's maximum and default (FL: C5 = 60 for the key).
pub fn tracking_mid_range(target: TrackingTarget) -> (i32, i32) {
    match target {
        TrackingTarget::Key => (131, 60),
        TrackingTarget::Velocity => (128, 100),
    }
}

/// The Mid knob's text: a note name for the key, the plain number for the velocity.
pub fn tracking_mid_text(target: TrackingTarget, v: i32) -> String {
    match target {
        TrackingTarget::Key => notenames::key_name(120 - v),
        TrackingTarget::Velocity => v.to_string(),
    }
}

/// The echo Time knob (steps:ticks, 2 ticks per unit at 48 per step).
pub fn echo_time_text(v: i32) -> String {
    format!("{}:{:02}", v / 48, (v % 48) / 2)
}

/// A chord name for the arpeggiator, or FL's own chord.
pub fn arp_chord_text(chord: &[i32]) -> &'static str {
    match arp_chord_id(chord) {
        0 => "Chord from FL",
        id => match id {
            1 => "Auto (sustain)",
            2 => "None (octaves)",
            _ => ARP_CHORDS[(id - 3) as usize].0,
        },
    }
}

/// Number of white keys in MIDI 0…127.
pub const WHITE_KEY_COUNT: i32 = 75;

/// Whether MIDI key `k` is a black key.
pub fn is_black(k: i32) -> bool {
    matches!(k.rem_euclid(12), 1 | 3 | 6 | 8 | 10)
}

/// Number of white keys strictly below MIDI key `k`.
pub fn whites_before(k: i32) -> i32 {
    (0..k).filter(|&i| !is_black(i)).count() as i32
}

/// Height of the key-region ruler strip above the keyboard (0 when no region callback is attached).
pub fn ruler_height(has_region: bool) -> i32 {
    if has_region { 9 } else { 0 }
}

/// Width of one white key for a keyboard of `width` pixels.
pub fn white_width(width: f32) -> f32 {
    width / WHITE_KEY_COUNT as f32
}

/// Left x-coordinate of MIDI key `k`.
pub fn key_left(k: i32, width: f32) -> f32 {
    let w = white_width(width);
    let wb = whites_before(k) as f32;
    if is_black(k) { wb * w - w * 0.32 } else { wb * w }
}

/// Right x-coordinate of MIDI key `k`.
pub fn key_right(k: i32, width: f32) -> f32 {
    let w = white_width(width);
    if is_black(k) { key_left(k, width) + w * 0.64 } else { key_left(k, width) + w }
}

/// The key under horizontal coordinate `x` on the ruler (black keys win where they overlap).
pub fn key_at_x(x: f32, width: f32) -> i32 {
    let w = white_width(width);
    if w <= 0.0 {
        return if x < 0.0 { 0 } else { 127 };
    }
    for k in 0..128 {
        if is_black(k) && x >= key_left(k, width) && x < key_right(k, width) {
            return k;
        }
    }
    let white = (x / w).floor() as i32;
    let mut n = 0;
    for k in 0..128 {
        if !is_black(k) {
            if n == white {
                return k;
            }
            n += 1;
        }
    }
    if x < 0.0 { 0 } else { 127 }
}

/// The key under `(x, y)` in a keyboard of `(width, height)`, or `-1` if outside.
pub fn key_at(x: f32, y: f32, width: f32, height: f32, has_region: bool) -> i32 {
    let w = white_width(width);
    if w <= 0.0 {
        return -1;
    }
    let top = ruler_height(has_region) as f32;
    if y < top {
        return key_at_x(x, width);
    }
    if y < top + (height - top) * 0.6 {
        for k in 0..128 {
            if is_black(k) {
                let kx = whites_before(k) as f32 * w - w * 0.32;
                if x >= kx && x < kx + w * 0.64 {
                    return k;
                }
            }
        }
    }
    let white = (x / w).floor() as i32;
    let mut n = 0;
    for k in 0..128 {
        if !is_black(k) {
            if n == white {
                return k;
            }
            n += 1;
        }
    }
    -1
}

/// The ruler strip rectangle when key-region editing is enabled.
pub fn ruler_rect(width: f32, has_region: bool) -> Option<RectF> {
    has_region.then(|| RectF::new(0.0, 0.0, width, ruler_height(true) as f32 - 2.0))
}

/// The active key-region bar inside the ruler strip.
pub fn region_bar_rect(width: f32, region_low: i32, region_high: i32) -> RectF {
    let x0 = key_left(region_low, width);
    let x1 = key_right(region_high, width);
    let ruler_h = ruler_height(true) as f32 - 2.0;
    RectF::new(x0, 1.0, (x1 - x0).max(2.0), ruler_h - 2.0)
}

/// Whether the key region covers the entire 0…127 range.
pub fn region_is_full(region_low: i32, region_high: i32) -> bool {
    region_low <= 0 && region_high >= 127
}

/// Rectangle of white key `k`, or `None` if `k` is black or out of 0…127.
pub fn white_key_rect(k: i32, width: f32, height: f32, has_region: bool) -> Option<RectF> {
    if !(0..128).contains(&k) || is_black(k) {
        return None;
    }
    let w = white_width(width);
    let top = ruler_height(has_region) as f32;
    Some(RectF::new(whites_before(k) as f32 * w, top, w - 1.0, height - top))
}

/// Rectangle of black key `k`, or `None` if `k` is white or out of 0…127.
pub fn black_key_rect(k: i32, width: f32, height: f32, has_region: bool) -> Option<RectF> {
    if !(0..128).contains(&k) || !is_black(k) {
        return None;
    }
    let w = white_width(width);
    let top = ruler_height(has_region) as f32;
    Some(RectF::new(whites_before(k) as f32 * w - w * 0.32, top, w * 0.64, (height - top) * 0.6))
}

/// Whether key `k` draws an octave label (`C0`, `C1`, …).
pub fn shows_octave_label(k: i32, width: f32) -> bool {
    k % 12 == 0 && white_width(width) * 7.0 >= 14.0
}

/// Action emitted by [`RootKeyboardState`] on mouse input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootKeyboardAction {
    Pick(i32),
    Region(i32, i32),
}

/// Result of [`RootKeyboardState::mouse_move`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RootKeyboardMove {
    pub changed: bool,
    pub tooltip: Option<String>,
}

/// Interaction state of `RootKeyboard`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootKeyboardState {
    pub root: i32,
    pub hover: i32,
    pub drag_from: i32,
    pub region_low: i32,
    pub region_high: i32,
    pub hover_ruler: bool,
    pub has_region: bool,
}

impl Default for RootKeyboardState {
    fn default() -> Self {
        Self::new(true)
    }
}

impl RootKeyboardState {
    pub fn new(has_region: bool) -> Self {
        Self {
            root: 60,
            hover: -1,
            drag_from: -1,
            region_low: 0,
            region_high: 127,
            hover_ruler: false,
            has_region,
        }
    }

    pub fn set_root(&mut self, key: i32) {
        self.root = key;
    }

    pub fn set_region(&mut self, low: i32, high: i32) -> bool {
        if low != self.region_low || high != self.region_high {
            self.region_low = low;
            self.region_high = high;
            true
        } else {
            false
        }
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, width: f32, height: f32) -> RootKeyboardMove {
        let on_ruler = self.has_region && y < ruler_height(true) as f32;
        let k = key_at(x, y, width, height, self.has_region);
        if k != self.hover || on_ruler != self.hover_ruler {
            self.hover = k;
            self.hover_ruler = on_ruler;
            let tooltip = if on_ruler {
                format!(
                    "Key region: {} to {} (drag to set, double-click for the whole keyboard)",
                    notenames::key_name(self.region_low),
                    notenames::key_name(self.region_high)
                )
            } else if k >= 0 {
                format!("Root note: {}", notenames::key_name(k))
            } else {
                String::new()
            };
            RootKeyboardMove { changed: true, tooltip: Some(tooltip) }
        } else {
            RootKeyboardMove { changed: false, tooltip: None }
        }
    }

    pub fn mouse_exit(&mut self) {
        self.hover = -1;
    }

    pub fn mouse_down(&mut self, x: f32, y: f32, width: f32, height: f32) -> Option<RootKeyboardAction> {
        self.drag_from = -1;
        if self.has_region && y < ruler_height(true) as f32 {
            let k = key_at_x(x, width);
            self.drag_from = k;
            return (k >= 0).then_some(RootKeyboardAction::Region(k, k));
        }
        let k = key_at(x, y, width, height, self.has_region);
        (k >= 0).then_some(RootKeyboardAction::Pick(k))
    }

    pub fn mouse_drag(&self, x: f32, width: f32) -> Option<RootKeyboardAction> {
        if self.drag_from < 0 || !self.has_region {
            return None;
        }
        let k = key_at_x(x, width);
        (k >= 0).then_some(RootKeyboardAction::Region(self.drag_from.min(k), self.drag_from.max(k)))
    }

    pub fn mouse_double_click(&self, y: f32) -> Option<RootKeyboardAction> {
        (self.has_region && y < ruler_height(true) as f32).then_some(RootKeyboardAction::Region(0, 127))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::InstrumentKind;

    #[test]
    fn time_knob_round_trips() {
        for v in [1, 100, 512, 1024, 1446] {
            let beats = fl_time_knob_beats(v);
            assert_eq!(fl_time_knob_value(beats), v, "v={v}");
        }
        assert_eq!(fl_time_knob_beats(0), 0.0);
        assert_eq!(fl_time_knob_value(0.0), 0);
    }

    #[test]
    fn time_text_is_steps_and_ticks() {
        assert_eq!(time_text(0, 1024, false), "0:00");
        assert_eq!(time_text(GATE_OFF, GATE_OFF, true), "Off");
        assert_eq!(time_text(1024, 1024, false), "1:00"); // 1024 = a quarter beat = 24 ticks
    }

    #[test]
    fn gate_and_shift_follow_the_channel() {
        let mut d = ChannelDef::default();
        assert_eq!(gate_knob(&d), GATE_OFF);
        set_gate(&mut d, 512);
        assert!(d.misc.gate_beats > 0.0);
        assert_eq!(gate_knob(&d), 512);
        set_gate(&mut d, GATE_OFF);
        assert_eq!(d.misc.gate_beats, 0.0);
        set_shift(&mut d, 300);
        assert_eq!(shift_knob(&d), 300);
    }

    #[test]
    fn arp_chords_and_speeds() {
        assert_eq!(arp_chord_id(&[]), 1);
        assert_eq!(arp_chord_id(&[0]), 2);
        assert_eq!(arp_chord_id(&[0, 3, 7]), 4);
        assert_eq!(arp_chord_id(&[0, 1, 2]), 0);
        assert_eq!(chord_for_id(1), Some(vec![]));
        assert_eq!(chord_for_id(2), Some(vec![0]));
        assert_eq!(chord_for_id(3), Some(vec![0, 4, 7]));
        assert_eq!(chord_for_id(99), None);
        assert_eq!(arp_speed_index(0.25), 4);
        assert_eq!(arp_speed_index(0.3), 0);
        assert_eq!(arp_chord_text(&[0, 4, 7]), "Major");
        assert_eq!(arp_chord_text(&[0, 1, 2]), "Chord from FL");
    }

    #[test]
    fn sampler_root_moves_its_pitch() {
        let mut d = ChannelDef { instrument: InstrumentKind::Sampler, ..Default::default() };
        d.misc.root_note = 60;
        d.sampler.pitch = 0.0;
        set_root_note(&mut d, 72);
        assert_eq!(d.misc.root_note, 72);
        assert_eq!(d.sampler.pitch, -12.0);
        d.sampler.pitch = 23.0;
        set_root_note(&mut d, 0); // clamped at +24
        assert_eq!(d.sampler.pitch, 24.0);
        assert!(d.misc.root_note <= 127);
        let mut s = ChannelDef { instrument: InstrumentKind::Synth, ..Default::default() };
        set_root_note(&mut s, 48);
        assert_eq!(s.misc.root_note, 48);
        assert_eq!(s.sampler.pitch, 0.0);
    }

    #[test]
    fn key_region_is_ordered() {
        let mut d = ChannelDef::default();
        set_key_region(&mut d, 80, 20);
        assert_eq!((d.key_low, d.key_high), (80, 80));
        set_key_region(&mut d, -5, 200);
        assert_eq!((d.key_low, d.key_high), (0, 127));
    }

    #[test]
    fn mono_capability_follows_the_kind() {
        assert!(!channel_has_mono(&ChannelDef { instrument: InstrumentKind::AudioClip, ..Default::default() }));
        assert!(!channel_has_mono(&ChannelDef { instrument: InstrumentKind::Controller, ..Default::default() }));
        assert!(channel_has_mono(&ChannelDef { instrument: InstrumentKind::Sampler, ..Default::default() }));
        assert!(channel_has_mono(&ChannelDef { instrument: InstrumentKind::Threeosc, ..Default::default() }));
    }

    #[test]
    fn tracking_rows() {
        let mut d = ChannelDef::default();
        tracking_mut(&mut d, TrackingTarget::Key).pan = 0.5;
        assert_eq!(tracking(&d, TrackingTarget::Key).pan, 0.5);
        assert_eq!(tracking(&d, TrackingTarget::Velocity).pan, 0.0);
        assert_eq!(tracking_mid_range(TrackingTarget::Key), (131, 60));
        assert_eq!(tracking_mid_range(TrackingTarget::Velocity), (128, 100));
        assert_eq!(tracking_mid_text(TrackingTarget::Key, 60), "C5");
        assert_eq!(tracking_mid_text(TrackingTarget::Velocity, 100), "100");
    }

    #[test]
    fn echo_time_text_formats() {
        assert_eq!(echo_time_text(144), "3:00");
        assert_eq!(echo_time_text(145), "3:00");
        assert_eq!(echo_time_text(47), "0:23");
    }

    #[test]
    fn root_keyboard_geometry_and_hit_testing() {
        assert!(!is_black(60)); // C5
        assert!(is_black(61)); // C#5
        assert_eq!(whites_before(0), 0);
        assert_eq!(whites_before(128), WHITE_KEY_COUNT);
        let w = 750.0; // 10 px per white key
        assert_eq!(white_width(w), 10.0);
        assert_eq!(ruler_height(false), 0);
        assert_eq!(ruler_height(true), 9);
        assert!(shows_octave_label(60, w));
        assert!(!shows_octave_label(61, w));
        assert!(!shows_octave_label(60, 75.0));

        // Clicking top half of C#5 (key 61) hits 61; bottom half hits white key.
        let c5_left = key_left(60, w);
        let cs5_mid = (key_left(61, w) + key_right(61, w)) * 0.5;
        assert_eq!(key_at(c5_left + 1.0, 20.0, w, 60.0, true), 60);
        assert_eq!(key_at(cs5_mid, 15.0, w, 60.0, true), 61);
        assert_eq!(key_at(cs5_mid, 55.0, w, 60.0, true), 62);
        assert!(white_key_rect(61, w, 60.0, true).is_none());
        assert!(black_key_rect(60, w, 60.0, true).is_none());
        assert!(region_is_full(0, 127));
        assert!(!region_is_full(24, 96));
    }

    #[test]
    fn root_keyboard_mouse_interaction() {
        let mut kb = RootKeyboardState::new(true);
        let (w, h) = (750.0, 60.0);
        let mv = kb.mouse_move(10.0, 4.0, w, h);
        assert!(mv.changed);
        assert!(mv.tooltip.as_deref().unwrap().starts_with("Key region: C0 to G10"));

        // Drag on ruler sets region.
        let a = kb.mouse_down(key_left(60, w) + 1.0, 4.0, w, h);
        assert_eq!(a, Some(RootKeyboardAction::Region(60, 60)));
        let b = kb.mouse_drag(key_left(72, w) + 1.0, w);
        assert_eq!(b, Some(RootKeyboardAction::Region(60, 72)));
        assert_eq!(kb.mouse_double_click(4.0), Some(RootKeyboardAction::Region(0, 127)));

        // Click on key picks root note.
        let pick = kb.mouse_down(key_left(60, w) + 1.0, 40.0, w, h);
        assert_eq!(pick, Some(RootKeyboardAction::Pick(60)));
        kb.mouse_exit();
        assert_eq!(kb.hover, -1);
    }

    #[test]
    fn keyboard_edges_and_region_state() {
        // a zero-width keyboard: the ruler saturates, no key is hit
        assert_eq!(key_at_x(-1.0, 0.0), 0);
        assert_eq!(key_at_x(1.0, 0.0), 127);
        assert_eq!(key_at(0.0, 0.0, 0.0, 60.0, true), -1);
        // the ruler strip and the region bar
        assert_eq!(ruler_rect(100.0, false), None);
        assert_eq!(ruler_rect(100.0, true), Some(RectF::new(0.0, 0.0, 100.0, 7.0)));
        let bar = region_bar_rect(750.0, 0, 127);
        assert_eq!(bar.y, 1.0);
        assert!(bar.x <= 0.0 && bar.w > 700.0);
        assert!(region_bar_rect(750.0, 60, 60).w >= 2.0);
        // out-of-range keys draw nothing
        assert!(white_key_rect(-1, 750.0, 60.0, true).is_none());
        assert!(white_key_rect(128, 750.0, 60.0, true).is_none());
        assert!(black_key_rect(128, 750.0, 60.0, true).is_none());
        // the setters report a change once
        let mut kb = RootKeyboardState::new(false);
        kb.set_root(72);
        assert_eq!(kb.root, 72);
        assert!(!kb.set_region(0, 127)); // the initial region
        assert!(kb.set_region(24, 96));
        assert!(!kb.set_region(24, 96));
        assert_eq!((kb.region_low, kb.region_high), (24, 96));
        assert_eq!(kb.mouse_double_click(1.0), None); // no region callback
    }

    #[test]
    fn count_spec_shows_and_reads_fls_numbers() {
        let s = CountSpec::new("Maximum polyphony", 64, 0);
        assert_eq!(s.pixels_for_range(), 320.0);
        assert_eq!(CountSpec::new("n", 4, 0).pixels_for_range(), 60.0); // the 60 px floor
        assert_eq!(CountSpec::new("n", 200, 0).pixels_for_range(), 400.0); // the 400 px ceiling
        assert_eq!(s.text(0.0, None), "--");
        assert_eq!(s.text(3.4, None), "3");
        assert_eq!(s.text(3.6, None), "4");
        let note = |v: i32| format!("C{v}");
        assert_eq!(s.text(5.0, Some(&note)), "C5");
        assert_eq!(s.parse("12 steps"), 12.0);
        assert_eq!(s.parse("-7"), 7.0); // a sign is not a digit
        assert_eq!(s.parse("1,5"), 15.0);
        assert_eq!(s.parse("none"), 0.0);
        assert_eq!(s.parse("999999999999999999999999"), 1e24); // a large number still reads
    }
}
