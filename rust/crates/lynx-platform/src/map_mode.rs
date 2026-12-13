//! MIDI / Key Map Mode's pure helpers: a target's stored form, the text of a computer key, a mapped element's
//! assignment ("1/19", "1/C3", "A"), a parameter's range text and a typed range back to 0..1, the mapping browser's
//! columns and rows, and a range drag. Port of the JUCE-free logic of `src/ui/MapMode.cpp`; the overlay, the browser
//! widget and the engine are host glue. The mapping model is `lynx_pluginmodel::remotemap`.

use crate::window_places::Rect;
use lynx_core::song::automation::AutomationTarget;
use lynx_core::song::links::RemoteAction;
use lynx_pluginmodel::remotemap::{self, Assigned, Mode, Target};

pub const HEADER_HEIGHT: i32 = 24;
pub const ROW_HEIGHT: i32 = 20;
pub const TITLE_HEIGHT: i32 = 26;
/// MIDI keys are stored as this plus the note.
pub const LINK_NOTE_BASE: i32 = 256;

pub fn is_note_link(number: i32) -> bool {
    (LINK_NOTE_BASE..=LINK_NOTE_BASE + 127).contains(&number)
}

/// The action from its stored number.
pub fn action_from_i32(v: i32) -> RemoteAction {
    use RemoteAction::*;
    const ALL: [RemoteAction; 22] = [
        Parameter, ClipSlot, SceneLaunch, TrackStop, StopAllClips, Play, Stop, Record, SessionRecord, Metronome, CrossfaderLeft,
        CrossfaderCentre, CrossfaderRight, SceneUp, SceneDown, LaunchSelectedScene, CancelLaunch, LaunchSelectedClip, Overdub,
        LoopSwitch, PunchIn, PunchOut,
    ];
    ALL.get(v.max(0) as usize).copied().unwrap_or(RemoteAction::Parameter)
}

/// A target as the component property stores it (7 numbers).
pub fn encode(t: &Target) -> [i32; 7] {
    [t.action as i32, t.param.kind as i32, t.param.index, t.param.slot, t.param.param, t.track, t.scene]
}

/// The target back from its 7 numbers (a shorter array is nothing).
pub fn decode(v: &[i32]) -> Option<Target> {
    if v.len() != 7 {
        return None;
    }
    Some(Target {
        action: action_from_i32(v[0]),
        param: AutomationTarget {
            kind: kind_from_i32(v[1]),
            index: v[2],
            slot: v[3],
            param: v[4],
        },
        track: v[5],
        scene: v[6],
    })
}

fn kind_from_i32(v: i32) -> lynx_core::song::automation::AutomationTargetKind {
    use lynx_core::song::automation::AutomationTargetKind::*;
    const ALL: [lynx_core::song::automation::AutomationTargetKind; 14] = [
        None, ChannelVolume, ChannelPan, ChannelParam, MixerVolume, MixerPan, EffectParam, Tempo, EffectMix, MixerSend, VcaLevel,
        ChannelAdjust, Crossfader, ModulatorMacro,
    ];
    ALL.get(v.max(0) as usize).copied().unwrap_or(None)
}

/// A computer key's name ("A", "F5", "Space").
pub fn key_text(key: i32) -> String {
    let named = match key {
        32 => Some("Space"),
        8 => Some("Backspace"),
        9 => Some("Tab"),
        13 => Some("Return"),
        27 => Some("Escape"),
        127 => Some("Delete"),
        37 => Some("Left"),
        38 => Some("Up"),
        39 => Some("Right"),
        40 => Some("Down"),
        33 => Some("Page Up"),
        34 => Some("Page Down"),
        36 => Some("Home"),
        35 => Some("End"),
        45 => Some("Insert"),
        112..=135 => return format!("F{}", key - 111),
        _ => None,
    };
    if let Some(name) = named {
        return name.to_string();
    }
    if key > 32 && key < 127 {
        return ((key as u8) as char).to_ascii_uppercase().to_string();
    }
    format!("Key {key}")
}

/// The Key column's text, "Key w" as Live writes it (letters lower case).
pub fn list_key_text(key: i32) -> String {
    let text = if key > 32 && key < 127 { ((key as u8) as char).to_ascii_lowercase().to_string() } else { key_text(key) };
    format!("Key {text}")
}

/// The label of a mapped element.
pub fn assigned_text(a: &Assigned, mode: Mode) -> String {
    if !a.found {
        return String::new();
    }
    if mode == Mode::Key {
        return key_text(a.key);
    }
    let channel = if a.channel < 0 { "*".to_string() } else { (a.channel + 1).to_string() };
    format!("{}/{}", channel, if is_note_link(a.number) { remotemap::note_text(a.number - LINK_NOTE_BASE) } else { a.number.to_string() })
}

/// A range value's text: the parameter's own, with Live's "−∞" and its pan side after the number.
pub fn range_text(own: Option<String>, fallback: String, is_pan: bool) -> String {
    let Some(text) = own else {
        return fallback;
    };
    if let Some(rest) = text.strip_prefix("-inf") {
        return format!("−∞{rest}");
    }
    if is_pan && (text.starts_with('L') || text.starts_with('R')) {
        return format!("{}{}", &text[1..], &text[..1]);
    }
    text
}

/// What the browser can ask of a parameter's values.
pub trait ParameterText {
    fn text_at(&self, target: &AutomationTarget, value: f32) -> String;
    fn tempo_value(&self, bpm: f64) -> f32;
}

/// A typed Min / Max in the parameter's own unit back to 0..1.
pub fn range_value_of(engine: &dyn ParameterText, target: &Target, typed: &str) -> Option<f32> {
    use lynx_core::song::automation::AutomationTargetKind;
    let t = typed.trim().to_uppercase();
    if target.action != RemoteAction::Parameter || t.is_empty() {
        return None;
    }
    let p = target.param;
    if p.kind == AutomationTargetKind::MixerPan || p.kind == AutomationTargetKind::ChannelPan {
        if t.starts_with('C') {
            return Some(0.5);
        }
        let amount = (digits(&t).parse::<f32>().unwrap_or(0.0) / 100.0).clamp(0.0, 1.0);
        let left = t.contains('L') || t.starts_with('-');
        return Some(0.5 + if left { -0.5 } else { 0.5 } * amount);
    }
    if p.kind == AutomationTargetKind::Tempo {
        return Some(engine.tempo_value(digits(&t).parse::<f64>().unwrap_or(0.0)).clamp(0.0, 1.0));
    }
    if t.starts_with("-INF") || t.starts_with('−') {
        return Some(0.0);
    }
    let number: String = t.replace('−', "-").chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect();
    if !number.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let wanted: f64 = number.parse().unwrap_or(0.0);
    let mut best = -1.0f32;
    let mut best_gap = 1.0e300;
    for i in 0..=1000 {
        let v = i as f32 / 1000.0;
        let shown = engine.text_at(&p, v).replace('−', "-");
        if !shown.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        let gap = (digits_signed(&shown) - wanted).abs();
        if gap < best_gap {
            best_gap = gap;
            best = v;
        }
    }
    if best < 0.0 { Some((wanted as f32 / 100.0).clamp(0.0, 1.0)) } else { Some(best) }
}

fn digits(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect()
}

fn digits_signed(text: &str) -> f64 {
    let s: String = text.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect();
    s.parse().unwrap_or(0.0)
}

/// The colour of a map mode's highlights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeColour {
    /// Key mode: orange.
    Warning,
    /// MIDI mode: blue.
    Info,
}

pub fn mode_colour(mode: Mode) -> ModeColour {
    if mode == Mode::Key { ModeColour::Warning } else { ModeColour::Info }
}

/// The browser's column widths: MIDI (Channel, Note/Control, Path, Name, Min, Max) or Key (Key, Path, Name, Min, Max).
pub fn column_widths(width: i32, mode: Mode) -> Vec<i32> {
    let range = (width / 8).clamp(40, 64);
    if mode == Mode::Key {
        let key = (width / 5).clamp(50, 72);
        let rest = (width - key - 2 * range).max(40);
        vec![key, rest * 2 / 5, rest - rest * 2 / 5, range, range]
    } else {
        let channel = (width / 12).clamp(22, 56);
        let control = (width / 9).clamp(40, 80);
        let rest = (width - channel - control - 2 * range).max(40);
        vec![channel, control, rest * 2 / 5, rest - rest * 2 / 5, range, range]
    }
}

/// The column at an x (-1: none).
pub fn column_at(widths: &[i32], x: i32) -> i32 {
    let mut left = 0;
    for (i, w) in widths.iter().enumerate() {
        if x >= left && x < left + w {
            return i as i32;
        }
        left += w;
    }
    -1
}

/// Whether a column edits Min / Max, and which one.
pub fn is_min_max_column(widths: &[i32], column: i32) -> Option<bool> {
    let count = widths.len() as i32;
    if column >= count - 2 && column >= 0 {
        Some(column == count - 1)
    } else {
        None
    }
}

/// The list row at a y (-1: none).
pub fn row_at(y: i32, count: usize) -> i32 {
    let r = (y - TITLE_HEIGHT - HEADER_HEIGHT) / ROW_HEIGHT;
    if y >= TITLE_HEIGHT + HEADER_HEIGHT && r >= 0 && (r as usize) < count {
        r
    } else {
        -1
    }
}

/// A Min / Max drag: 200 px sweep the range, Ctrl takes a tenth.
pub fn drag_range_value(drag_start: f32, distance_from_start_y: i32, fine: bool) -> f32 {
    let scale = if fine { 0.1 } else { 1.0 };
    (drag_start - distance_from_start_y as f32 / 200.0 * scale).clamp(0.0, 1.0)
}

/// The rows to remove, in the order that keeps the earlier ones' places: by link, then from the last index up.
pub fn removal_order(rows: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| if a.0 != b.0 { a.0.cmp(&b.0) } else { b.1.cmp(&a.1) });
    rows
}

/// The browser's parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub title: Rect,
    pub header: Rect,
    pub rows: Rect,
}

pub fn layout(bounds: Rect) -> Layout {
    Layout {
        title: Rect::new(bounds.x, bounds.y, bounds.w, TITLE_HEIGHT),
        header: Rect::new(bounds.x, bounds.y + TITLE_HEIGHT, bounds.w, HEADER_HEIGHT),
        rows: Rect::new(bounds.x, bounds.y + TITLE_HEIGHT + HEADER_HEIGHT, bounds.w, (bounds.h - TITLE_HEIGHT - HEADER_HEIGHT).max(0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::AutomationTargetKind;

    #[test]
    fn targets_round_trip_through_their_stored_form() {
        let t = Target::slot(3, 5);
        let back = decode(&encode(&t)).unwrap();
        assert_eq!(back, t);
        let p = Target::parameter(AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, slot: 1, param: 4 });
        assert_eq!(decode(&encode(&p)).unwrap(), p);
        assert_eq!(decode(&[1, 2, 3]), None);
        // a stored action outside the known ones reads as the first
        let mut v = encode(&t);
        v[0] = 999;
        assert_eq!(decode(&v).unwrap().action, RemoteAction::Parameter);
        assert_eq!(action_from_i32(-1), RemoteAction::Parameter);
    }

    #[test]
    fn key_names() {
        assert_eq!(key_text('a' as i32), "A");
        assert_eq!(key_text('5' as i32), "5");
        assert_eq!(key_text(32), "Space");
        assert_eq!(key_text(112), "F1");
        assert_eq!(key_text(123), "F12");
        assert_eq!(key_text(38), "Up");
        assert_eq!(key_text(9999), "Key 9999");
        assert_eq!(list_key_text('W' as i32), "Key w");
        assert_eq!(list_key_text(32), "Key Space");
    }

    #[test]
    fn assigned_labels() {
        let a = Assigned { found: true, channel: 0, number: 19, key: 0 };
        assert_eq!(assigned_text(&a, Mode::Midi), "1/19");
        let a = Assigned { found: true, channel: -1, number: LINK_NOTE_BASE + 36, key: 0 };
        assert!(assigned_text(&a, Mode::Midi).starts_with("*/C"));
        let a = Assigned { found: true, channel: 0, number: 0, key: 'a' as i32 };
        assert_eq!(assigned_text(&a, Mode::Key), "A");
        assert_eq!(assigned_text(&Assigned::default(), Mode::Key), "");
        assert!(is_note_link(LINK_NOTE_BASE) && is_note_link(LINK_NOTE_BASE + 127));
        assert!(!is_note_link(LINK_NOTE_BASE - 1) && !is_note_link(LINK_NOTE_BASE + 128));
    }

    #[test]
    fn range_text_uses_lives_forms() {
        assert_eq!(range_text(Some("-inf dB".into()), String::new(), false), "−∞ dB");
        assert_eq!(range_text(Some("L50".into()), String::new(), true), "50L");
        assert_eq!(range_text(Some("R20".into()), String::new(), true), "20R");
        assert_eq!(range_text(Some("L50".into()), String::new(), false), "L50");
        assert_eq!(range_text(None, "50%".into(), false), "50%");
    }

    struct Values;
    impl ParameterText for Values {
        fn text_at(&self, target: &AutomationTarget, value: f32) -> String {
            if target.kind == AutomationTargetKind::Tempo {
                return format!("{} BPM", (10.0 + value as f64 * 512.0).round() as i32);
            }
            format!("{} dB", (value * 24.0 - 24.0).round() as i32)
        }
        fn tempo_value(&self, bpm: f64) -> f32 {
            ((bpm - 10.0) / (522.0 - 10.0)) as f32
        }
    }

    #[test]
    fn a_typed_range_finds_the_shown_number() {
        let target = Target::parameter(AutomationTarget { kind: AutomationTargetKind::MixerVolume, ..AutomationTarget::default() });
        let v = range_value_of(&Values, &target, "-12 dB").unwrap();
        assert!((v - 0.5).abs() < 0.03, "v={v}");
        let pan = Target::parameter(AutomationTarget { kind: AutomationTargetKind::MixerPan, ..AutomationTarget::default() });
        assert_eq!(range_value_of(&Values, &pan, "C"), Some(0.5));
        assert_eq!(range_value_of(&Values, &pan, "50 L"), Some(0.25));
        assert_eq!(range_value_of(&Values, &pan, "50 R"), Some(0.75));
        let tempo = Target::parameter(AutomationTarget { kind: AutomationTargetKind::Tempo, ..AutomationTarget::default() });
        assert!((range_value_of(&Values, &tempo, "266").unwrap() - 0.5).abs() < 0.01);
        assert_eq!(range_value_of(&Values, &target, "-inf"), Some(0.0));
        assert_eq!(range_value_of(&Values, &target, "nope"), None);
        assert_eq!(range_value_of(&Values, &target, ""), None);
        // not a parameter: nothing
        assert_eq!(range_value_of(&Values, &Target::slot(0, 0), "5"), None);
    }

    #[test]
    fn columns_rows_and_colours() {
        assert_eq!(column_widths(480, Mode::Key).len(), 5);
        assert_eq!(column_widths(480, Mode::Midi).len(), 6);
        let w = column_widths(480, Mode::Midi);
        assert_eq!(w.iter().sum::<i32>(), 480);
        assert_eq!(column_at(&w, 0), 0);
        assert_eq!(column_at(&w, 479), 5);
        assert_eq!(column_at(&w, 480), -1);
        assert_eq!(is_min_max_column(&w, 4), Some(false));
        assert_eq!(is_min_max_column(&w, 5), Some(true));
        assert_eq!(is_min_max_column(&w, 3), None);
        assert_eq!(row_at(0, 3), -1);
        assert_eq!(row_at(TITLE_HEIGHT + HEADER_HEIGHT, 3), 0);
        assert_eq!(row_at(TITLE_HEIGHT + HEADER_HEIGHT + 2 * ROW_HEIGHT, 3), 2);
        assert_eq!(row_at(TITLE_HEIGHT + HEADER_HEIGHT + 3 * ROW_HEIGHT, 3), -1);
        assert_eq!(mode_colour(Mode::Key), ModeColour::Warning);
        assert_eq!(mode_colour(Mode::Midi), ModeColour::Info);
        assert_eq!(layout(Rect::new(0, 0, 300, 200)).rows.y, TITLE_HEIGHT + HEADER_HEIGHT);
    }

    #[test]
    fn a_range_drag_and_the_removal_order() {
        assert_eq!(drag_range_value(0.5, 0, false), 0.5);
        assert_eq!(drag_range_value(0.5, -100, false), 1.0);
        assert_eq!(drag_range_value(0.5, 100, false), 0.0);
        assert_eq!(drag_range_value(0.5, 100, true), 0.45);
        let order = removal_order(&[(2, 0), (1, 5), (1, 9), (2, 3)]);
        assert_eq!(order, vec![(1, 9), (1, 5), (2, 3), (2, 0)]);
    }
}
