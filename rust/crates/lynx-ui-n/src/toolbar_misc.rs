//! The small decisions of the toolbar widgets in `src/ui/Toolbar.cpp` that are not drawing: the pinned-actions
//! chip layout, the working-time and Link texts, the master slider's geometry and meter falloff, the MIDI
//! activity light and the CPU panel's smoothing / history. The JUCE components and their `paint` are host glue.

use crate::livescale;
use crate::toolbar_layout::{group_name, livebar, simplebar, Group, Look};
use lynx_core::song::meter::{meter_unit, UNITY_FADER};
use lynx_core::song::project::{ClipGrid, LaunchQuant};
use lynx_core::song::song::{fader_gain, Song};
use lynx_platform::modmap::Os;
use lynx_platform::os_keys_ui::without_mac_midi_map_key;
use lynx_platform::value_control::{fader_spec, wheel_value, Mods, ValueSpec};
use lynx_platform::value_math::nudged_tempo;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, p: (i32, i32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }
}

// --- pinned actions (round 190ss #352) -----------------------------------------------------------------

/// A chip's width from its text: 36…220 px, 18 px around the text.
pub fn chip_width(text_width: f32) -> i32 {
    (text_width.round() as i32 + 18).clamp(36, 220)
}

/// The panel's ideal width: one row (the caption's lead) or two rows, top and bottom.
pub fn pinned_ideal_width(chip_widths: &[i32], rows: i32, caption: bool) -> i32 {
    let lead = if rows == 1 && caption { 64 } else { 0 };
    if rows == 1 {
        let w = lead + chip_widths.iter().map(|w| w + 6).sum::<i32>();
        return if chip_widths.is_empty() { 120 } else { w };
    }
    let mut top = 0;
    let mut bottom = 0;
    for (i, w) in chip_widths.iter().enumerate() {
        if i % 2 == 0 {
            top += w + 4;
        } else {
            bottom += w + 4;
        }
    }
    if chip_widths.is_empty() { 120 } else { 60.max(top.max(bottom)) }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinnedLayout {
    pub chips: Vec<Rect>,
    pub more_chip: Rect,
    pub first_cut: i32,
}

/// The chips in `width` x `height` (one or two rows), and the "»" chip where they stop fitting.
pub fn pinned_layout(chip_widths: &[i32], rows: i32, width: i32, height: i32, caption: bool) -> PinnedLayout {
    let rows = rows.clamp(1, 2);
    let mut out = PinnedLayout { first_cut: -1, ..PinnedLayout::default() };
    let h = if rows == 1 { 24.min(height - 4) } else { 12.max((height - 6) / 2) };
    let lead = if rows == 1 && caption { 64 } else { 0 };
    let mut x = lead;
    let mut x2 = 0;
    for (i, &wanted) in chip_widths.iter().enumerate() {
        let w = wanted.min(36.max(width - lead - if chip_widths.len() > 1 { 30 } else { 0 }));
        if rows == 1 {
            out.chips.push(Rect::new(x, (height - h) / 2, w, h));
            x += w + 6;
        } else if i % 2 == 0 {
            out.chips.push(Rect::new(x, 2, w, h));
            x += w + 4;
        } else {
            out.chips.push(Rect::new(x2, 4 + h, w, h));
            x2 += w + 4;
        }
    }
    const MORE_WIDTH: i32 = 26;
    for i in 0..out.chips.len() {
        if out.chips[i].right() > width - if i + 1 < out.chips.len() { MORE_WIDTH + 4 } else { 0 } {
            out.first_cut = i as i32;
            break;
        }
    }
    if out.first_cut >= 0 {
        let last = out.chips[out.first_cut as usize];
        out.more_chip = Rect::new(last.x.min(width - MORE_WIDTH), last.y, MORE_WIDTH, last.h);
        if rows == 2 && out.first_cut as usize + 1 < out.chips.len() {
            out.more_chip.x = width - MORE_WIDTH;
        }
    }
    out
}

pub fn pinned_chip_bounds(layout: &PinnedLayout, index: i32) -> Option<Rect> {
    if index >= 0 && (index as usize) < layout.chips.len() && (layout.first_cut < 0 || index < layout.first_cut) {
        Some(layout.chips[index as usize])
    } else {
        None
    }
}

pub fn pinned_chip_at(layout: &PinnedLayout, p: (i32, i32)) -> i32 {
    for (i, chip) in layout.chips.iter().enumerate() {
        if chip.contains(p) && (layout.first_cut < 0 || (i as i32) < layout.first_cut) {
            return i as i32;
        }
    }
    -1
}

// --- small widget texts --------------------------------------------------------------------------------

/// The working time: "1:23:45", "0:12:05".
pub fn work_time_text(seconds: f64) -> String {
    let s = seconds.max(0.0) as i64;
    format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// Ableton Link's switch: "Link" while off, else the peer count ("0 Links", "1 Link", "2 Links").
pub fn link_text(on: bool, peers: i32) -> String {
    if !on {
        "Link".to_string()
    } else if peers == 1 {
        "1 Link".to_string()
    } else {
        format!("{peers} Links")
    }
}

/// Master pitch in cents: "+50 cents", "-100 cents", "0 cents".
pub fn cents_text(cents: f64) -> String {
    let c = cents.round() as i32;
    format!("{}{} cents", if c > 0 { "+" } else { "" }, c)
}

/// The Master pitch (Hz) box: a whole number, else two decimals.
pub fn hz_text(hz: f64) -> String {
    if (hz - hz.round()).abs() < 0.005 { format!("{}", hz.round() as i32) } else { format!("{hz:.2}") }
}

/// The dB text right of the master slider: "no mixer", "-inf dB" or "+0.0 dB".
pub fn master_db_text(available: bool, value01: f64) -> String {
    if !available {
        return "no mixer".to_string();
    }
    let gain = fader_gain(value01.clamp(0.0, 1.0) as f32);
    let db = if gain > 0.0 { 20.0 * (gain as f64).log10() } else { -100.0 };
    if db <= -99.0 {
        "-inf dB".to_string()
    } else {
        let r = (db * 10.0).round() / 10.0;
        format!("{}{:.1} dB", if r >= 0.0 { "+" } else { "" }, if r == 0.0 { 0.0 } else { r })
    }
}

/// The slider's rail: 26 px for the speaker and 66 px for the value are taken, the rail is 11 px tall.
pub fn master_rail(width: i32, height: i32) -> Rect {
    let w = (width - 26 - 66).max(0);
    Rect::new(26, (height - 11) / 2, w, 11)
}

/// BandLab's meter fall: a rise is at once, a fall covers the rail in ~0.6 s.
pub fn meter_fall(shown: f32, target: f32, dt: f64) -> f32 {
    if target >= shown { target } else { target.max(shown - (dt / 0.6) as f32) }
}

// --- master pitch (cents <-> Hz) ------------------------------------------------------------------------

pub const MASTER_PITCH_MIN_CENTS: f64 = -1200.0;
pub const MASTER_PITCH_MAX_CENTS: f64 = 1200.0;

/// The tuning of A in Hz for the knob's cents (±1200 cents = 220…880 Hz).
pub fn hz_of_cents(cents: f64) -> f64 {
    440.0 * 2.0f64.powf(cents.clamp(MASTER_PITCH_MIN_CENTS, MASTER_PITCH_MAX_CENTS) / 1200.0)
}

/// The cents for a tuning in Hz (0 for no pitch).
pub fn cents_of_hz(hz: f64) -> f64 {
    if hz > 0.0 { (1200.0 * (hz / 440.0).log2()).clamp(MASTER_PITCH_MIN_CENTS, MASTER_PITCH_MAX_CENTS) } else { 0.0 }
}

/// A value's place on a knob or rail, 0…1.
pub fn value01(value: f64, minimum: f64, maximum: f64) -> f64 {
    if maximum <= minimum { 0.0 } else { ((value - minimum) / (maximum - minimum)).clamp(0.0, 1.0) }
}

/// The slider value under x (a press on the rail follows the mouse).
pub fn rail_value(x: f32, rail: Rect) -> f64 {
    (((x - rail.x as f32) / (rail.w.max(1) as f32)) as f64).clamp(0.0, 1.0)
}

/// A press counts as a rail press within 8 px sideways and 6 px vertically of the rail.
pub fn master_rail_hit(x: f32, y: f32, rail: Rect) -> bool {
    let hit = Rect::new(rail.x - 8, rail.y - 6, rail.w + 16, rail.h + 12);
    x >= hit.x as f32 && x < hit.right() as f32 && y >= hit.y as f32 && y < hit.bottom() as f32
}

/// The master knob has a value when it is pitch, the monitor volume, or the song has a mixer.
pub fn master_available(pitch: bool, monitor: bool, mixer_empty: bool) -> bool {
    pitch || monitor || !mixer_empty
}

/// The knob's value: the pitch, the monitor volume, or the first mixer channel's (unity without a mixer).
pub fn master_value(pitch: bool, monitor: bool, mixer_empty: bool, master_pitch: f64, main_volume: f64, mixer_volume: f64) -> f64 {
    if pitch {
        master_pitch
    } else if monitor {
        main_volume
    } else if mixer_empty {
        UNITY_FADER as f64
    } else {
        mixer_volume
    }
}

/// Where the master knob's edit goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterSetTarget {
    Pitch,
    MainVolume,
    MixerLevel,
}

pub fn master_set_target(pitch: bool, monitor: bool) -> MasterSetTarget {
    if pitch {
        MasterSetTarget::Pitch
    } else if monitor {
        MasterSetTarget::MainVolume
    } else {
        MasterSetTarget::MixerLevel
    }
}

/// The value to write (clamped), or `None` when it is unchanged (within 1e-9).
pub fn master_value_to_set(current: f64, value: f64, minimum: f64, maximum: f64) -> Option<f64> {
    let value = value.clamp(minimum, maximum);
    if (value - current).abs() < 1e-9 { None } else { Some(value) }
}

/// A pitch drag: whole semitones (100 cents) unless Shift is held.
pub fn master_pitch_drag(value: f64, shift: bool) -> f64 {
    if shift { value } else { (value / 100.0).round() * 100.0 }
}

/// A wheel notch on the pitch knob: 100 cents, or 1 cent with Ctrl; up is up unless the wheel is reversed.
pub fn master_pitch_wheel(value: f64, delta_x: f64, delta_y: f64, reversed: bool, ctrl: bool) -> Option<f64> {
    let delta = if delta_y.abs() >= delta_x.abs() { delta_y } else { -delta_x };
    if delta == 0.0 {
        return None;
    }
    let direction = (if delta > 0.0 { 1.0 } else { -1.0 }) * (if reversed { -1.0 } else { 1.0 });
    Some((value + direction * (if ctrl { 1.0 } else { 100.0 })).clamp(MASTER_PITCH_MIN_CENTS, MASTER_PITCH_MAX_CENTS))
}

/// A wheel notch: the pitch knob's own law, else the usual value-control wheel.
pub fn master_wheel(
    pitch: bool,
    value: f64,
    delta_x: f64,
    delta_y: f64,
    reversed: bool,
    mods: Mods,
    spec: &ValueSpec,
    wheel_scrolling: bool,
) -> Option<f64> {
    if pitch {
        master_pitch_wheel(value, delta_x, delta_y, reversed, mods.ctrl)
    } else {
        wheel_value(value, delta_y, delta_x, reversed, mods, spec, wheel_scrolling)
    }
}

/// A double-click opens the type-in box for a value that can be edited and is neither a menu nor a reset click.
pub fn master_type_in(available: bool, popup: bool, reset: bool) -> bool {
    available && !popup && !reset
}

/// The pitch type-in box asks for the tuning of A: cents shown as Hz.
pub fn master_type_in_text(cents: f64) -> String {
    hz_text(hz_of_cents(cents))
}

/// The typed Hz back as cents.
pub fn master_type_in_value(hz: f64) -> f64 {
    cents_of_hz(hz)
}

// --- the master knob's ValueSpec ------------------------------------------------------------------------

/// Master volume (the Master insert's fader) or, outside Simple, FL's main monitor volume.
pub fn master_volume_spec(monitor: bool) -> ValueSpec {
    fader_spec(if monitor { "Main volume" } else { "Master volume" }, UNITY_FADER as f64)
}

/// Master pitch in cents (±1200 = ±one octave).
pub fn master_pitch_spec() -> ValueSpec {
    let mut s = ValueSpec::new("Master pitch", MASTER_PITCH_MIN_CENTS, MASTER_PITCH_MAX_CENTS, 0.0);
    s.pixels_for_range = 360.0;
    s.to_text = Some(|v| cents_text(v));
    s.from_text = Some(|t| {
        let number: String = t.chars().filter(|c| matches!(c, '+' | '-' | '0'..='9' | '.')).collect();
        if number.is_empty() { None } else { number.parse().ok() }
    });
    s
}

/// The pitch knob's type-in box: the tuning of A in Hz.
pub fn master_pitch_hz_spec() -> ValueSpec {
    let mut s = ValueSpec::new("Master pitch (Hz)", 220.0, 880.0, 440.0);
    s.to_text = Some(|v| hz_text(v));
    s.from_text = Some(|t| {
        let number: String = t.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
        if number.is_empty() {
            return None;
        }
        let v: f64 = number.parse().ok()?;
        if v <= 0.0 { None } else { Some(v.clamp(220.0, 880.0)) }
    });
    s
}

// --- launch quantisation (the Clip-launch footer box) -------------------------------------------------

/// The launch quantisations the footer box lists, Global left out, in FL's order.
pub const GLOBAL_QUANT_NAMES: [(LaunchQuant, &str); 14] = [
    (LaunchQuant::None, "None"),
    (LaunchQuant::Bars8, "8 bars"),
    (LaunchQuant::Bars4, "4 bars"),
    (LaunchQuant::Bars2, "2 bars"),
    (LaunchQuant::Bar, "1 bar"),
    (LaunchQuant::Half, "1/2"),
    (LaunchQuant::HalfTriplet, "1/2T"),
    (LaunchQuant::Quarter, "1/4"),
    (LaunchQuant::QuarterTriplet, "1/4T"),
    (LaunchQuant::Eighth, "1/8"),
    (LaunchQuant::EighthTriplet, "1/8T"),
    (LaunchQuant::Sixteenth, "1/16"),
    (LaunchQuant::SixteenthTriplet, "1/16T"),
    (LaunchQuant::ThirtySecond, "1/32"),
];

/// The box's text; "" for Global (it is not in the box).
pub fn quant_name(q: LaunchQuant) -> &'static str {
    GLOBAL_QUANT_NAMES.iter().find(|(value, _)| *value == q).map_or("", |(_, name)| name)
}

/// Whether the name is shown translated (the words) or as is (the fractions).
pub fn quant_name_translated(q: LaunchQuant) -> bool {
    matches!(q, LaunchQuant::None | LaunchQuant::Bars8 | LaunchQuant::Bars4 | LaunchQuant::Bars2 | LaunchQuant::Bar)
}

/// The song's global launch quantisation.
pub fn global_quant_of(song: &Song) -> LaunchQuant {
    song.clip_grid.as_ref().map_or(ClipGrid::default().global_quant, |g| g.global_quant)
}

// --- status messages ------------------------------------------------------------------------------------

/// The Simple workflow's "Last saved" line: the file holds everything, nothing to save yet, unsaved, or the
/// backup's age in minutes.
pub fn save_status_text(modified: bool, has_file: bool, backup_ms: i64, now_ms: i64) -> String {
    if !modified {
        return if has_file { "All changes saved".to_string() } else { "Nothing to save yet".to_string() };
    }
    if backup_ms <= 0 {
        return "Not saved yet".to_string();
    }
    let minutes = (now_ms - backup_ms) / 60000;
    if minutes < 1 {
        "Backed up just now".to_string()
    } else {
        format!("Backed up {minutes} min ago")
    }
}

// --- pinned actions: drag and run state ----------------------------------------------------------------

/// Where a dragged chip would land: the first chip centre right of `x`, else the end.
pub fn pinned_drag_target(centres: &[i32], x: i32) -> i32 {
    for (i, &centre) in centres.iter().enumerate() {
        if x < centre {
            return i as i32;
        }
    }
    centres.len() as i32
}

/// The move on release (from, to) after the insert index `to`; None when it would not move.
pub fn pinned_drop(from: i32, to: i32) -> Option<(i32, i32)> {
    if to >= 0 && to != from && to != from + 1 {
        Some((from, if to > from { to - 1 } else { to }))
    } else {
        None
    }
}

/// Whether the chip at `index` can run (an unknown state can).
pub fn pinned_can_run(states_enabled: &[bool], index: i32) -> bool {
    index < 0 || states_enabled.get(index as usize).copied().unwrap_or(true)
}

/// The chip hover index: the "more" chip is -2, a chip is its index, none is -1 (`PinnedBar::mouseMove`).
pub fn pinned_hover(chip: i32, more: bool) -> i32 {
    if more { -2 } else { chip }
}

/// What a press on the pinned bar asks for (`PinnedBar::mouseDown`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinnedPress {
    /// The "»" chip: open the menu of the chips from this index on.
    More(i32),
    /// A chip's right-click menu.
    Menu(i32),
    /// The bar's right-click menu.
    BarMenu,
    /// Hold this chip: it may run on release or start a drag.
    Hold(i32),
}

pub fn pinned_press(more_hit: bool, first_cut: i32, chip: i32, popup: bool) -> PinnedPress {
    if more_hit {
        return PinnedPress::More(first_cut);
    }
    if popup {
        return if chip >= 0 { PinnedPress::Menu(chip) } else { PinnedPress::BarMenu };
    }
    PinnedPress::Hold(chip)
}

/// The drag state after a mouse-drag event: `dragging` and the insert index, and whether the bar repaints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinnedDrag {
    pub dragging: bool,
    pub drag_to: i32,
    pub changed: bool,
}

/// One drag event (`PinnedBar::mouseDrag`): a held chip starts dragging after 5 px, then the insert index
/// follows the first chip centre right of `x`.
pub fn pinned_drag(pressed: i32, dragging: bool, distance: i32, x: i32, centres: &[i32], drag_to: i32) -> PinnedDrag {
    if pressed < 0 || (!dragging && distance < 5) {
        return PinnedDrag { dragging, drag_to, changed: false };
    }
    let to = pinned_drag_target(centres, x);
    PinnedDrag { dragging: true, drag_to: to, changed: to != drag_to }
}

/// What a release on the pinned bar does (`PinnedBar::mouseUp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinnedRelease {
    Nothing,
    /// Move the chip `from` to `to`.
    Move(i32, i32),
    /// Run the chip.
    Run(i32),
}

/// One release (`PinnedBar::mouseUp`): a drag moves, else a press on the same chip runs it when it can.
pub fn pinned_release(pressed: i32, dragging: bool, drag_to: i32, chip_under: i32, popup: bool, can_run: bool) -> PinnedRelease {
    if dragging {
        return match pinned_drop(pressed, drag_to) {
            Some((from, to)) => PinnedRelease::Move(from, to),
            None => PinnedRelease::Nothing,
        };
    }
    if pressed >= 0 && pressed == chip_under && !popup && can_run {
        PinnedRelease::Run(pressed)
    } else {
        PinnedRelease::Nothing
    }
}

/// One pinned chip's state as the hint reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinnedChipState {
    pub enabled: bool,
    pub lit: bool,
    pub why: String,
}

/// The pinned bar's hint (`PinnedBar::hintAt`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinnedHint {
    pub text: String,
    pub value: String,
    pub has_menu: bool,
}

pub fn pinned_hint(more: bool, chip: i32, state: Option<&PinnedChipState>, name: &str) -> PinnedHint {
    if more {
        return PinnedHint {
            text: "More pinned actions: the ones this row has no room for".to_string(),
            value: String::new(),
            has_menu: true,
        };
    }
    if chip < 0 {
        return PinnedHint {
            text: "Pinned actions: right-click a row of the command palette › Pin to toolbar to add one  [RMB] pinned actions menu".to_string(),
            value: String::new(),
            has_menu: true,
        };
    }
    let st = state.cloned().unwrap_or_default();
    if !st.enabled {
        let mut text = format!("{name}: can't run now");
        if !st.why.is_empty() {
            text.push_str(&format!(" ({})", st.why));
        }
        return PinnedHint { text, value: String::new(), has_menu: true };
    }
    PinnedHint {
        text: format!("Pinned: {name}  [LMB] run  drag to move  [RMB] rename, unpin"),
        value: if st.lit { "on".to_string() } else { String::new() },
        has_menu: true,
    }
}

// --- menus ----------------------------------------------------------------------------------------------

/// A row of the Link toggle's drop-down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkMenuEntry {
    Item { label: &'static str, checked: bool },
    Separator,
}

pub fn link_menu(link_on: bool) -> Vec<LinkMenuEntry> {
    vec![
        LinkMenuEntry::Item { label: "Link", checked: link_on },
        LinkMenuEntry::Separator,
        LinkMenuEntry::Item { label: "Configure Link...", checked: false },
    ]
}

/// A row of the CPU panel's right-click menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PerfMenuEntry {
    Header(&'static str),
    Item { label: String, checked: bool, enabled: bool },
    Separator,
}

/// `refresh`: 0 Slow, 1 Medium, 2 Fast. `second_view`: 0 the voice count, 1 FPS.
pub fn performance_menu(
    refresh: i32,
    second_view: i32,
    handles: Option<(i32, i32)>,
    threads: Option<i32>,
    monitor_enabled: bool,
) -> Vec<PerfMenuEntry> {
    let mut out = vec![PerfMenuEntry::Header("Refresh")];
    for (id, name) in [(0, "Slow"), (1, "Medium"), (2, "Fast")] {
        out.push(PerfMenuEntry::Item { label: name.into(), checked: refresh == id, enabled: true });
    }
    out.push(PerfMenuEntry::Header("Misc"));
    out.push(PerfMenuEntry::Item { label: "View voice count".into(), checked: second_view == 0, enabled: true });
    out.push(PerfMenuEntry::Item { label: "View FPS".into(), checked: second_view == 1, enabled: true });
    if let Some((gdi, user)) = handles {
        if gdi >= 0 {
            out.push(PerfMenuEntry::Item { label: format!("Handles: {gdi} (GDI) / {user} (USER)"), checked: false, enabled: false });
        }
    }
    if let Some(threads) = threads {
        if threads > 0 {
            out.push(PerfMenuEntry::Item { label: format!("Threads: {threads}"), checked: false, enabled: false });
        }
    }
    out.push(PerfMenuEntry::Separator);
    out.push(PerfMenuEntry::Item { label: "Plugin performance monitor...".into(), checked: false, enabled: monitor_enabled });
    out
}

// --- CPU panel marks -----------------------------------------------------------------------------------

/// The x of the peak mark, in the bar's pixels doubled (+1 above 85 % so the two marks never merge), -1 for none.
pub fn peak_mark_x(box_width: f32, peak: f64) -> i32 {
    if peak <= 0.0 {
        return -1;
    }
    (box_width * peak.clamp(0.0, 1.0) as f32).round() as i32 * 2 + if peak < 0.85 { 0 } else { 1 }
}

// --- MIDI activity light -------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    Unhandled,
    Project,
    Global,
    Beat,
    Bar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Light {
    pub kind: LightKind,
    pub lit_frames: i32,
}

impl Default for LightKind {
    fn default() -> Self {
        LightKind::Unhandled
    }
}

/// One update (~30 a second): a new message lights it for 6 frames; a project link's colour wins over a global
/// link's, which wins over "unhandled" while it is still lit.
pub fn light_update(light: Light, count: u32, last_count: u32, project: u32, last_project: u32, global: u32, last_global: u32, seen: bool) -> Light {
    let was_lit = light.lit_frames > 0;
    let mut out = light;
    if seen && (count != last_count || project != last_project || global != last_global) {
        out.lit_frames = 6;
        out.kind = if project != last_project {
            LightKind::Project
        } else if global != last_global {
            LightKind::Global
        } else if matches!(light.kind, LightKind::Project | LightKind::Global) && was_lit {
            light.kind
        } else {
            LightKind::Unhandled
        };
    } else if light.lit_frames > 0 {
        out.lit_frames -= 1;
    }
    out
}

/// FL's MIDI Sync blink: blue at a bar, a short blink at a beat.
pub fn light_beat(light: Light, bar_start: bool) -> Light {
    if light.lit_frames > 0
        && matches!(light.kind, LightKind::Project | LightKind::Global | LightKind::Unhandled)
        && light.lit_frames > 3
    {
        return light;
    }
    Light { kind: if bar_start { LightKind::Bar } else { LightKind::Beat }, lit_frames: 3 }
}

// --- chord panel ---------------------------------------------------------------------------------------

/// The chord panel's readout is empty: nothing detected ("---").
pub fn chord_empty(text: &str) -> bool {
    text.trim().is_empty() || text.chars().filter(|c| *c != '-' && *c != ' ').next().is_none()
}

// --- CPU panel -----------------------------------------------------------------------------------------

pub const HISTORY_SIZE: usize = 96;

/// The smoothed load: the first value as is, then 80 % old + 20 % new.
pub fn smoothed_cpu(previous: f64, cpu01: f64) -> f64 {
    if previous <= 0.0 { cpu01 } else { previous * 0.8 + cpu01 * 0.2 }
}

/// One point per update, the newest at the end; returns the new count.
pub fn push_history(history: &mut [f32; HISTORY_SIZE], count: usize, cpu01: f64) -> usize {
    history.rotate_left(1);
    history[HISTORY_SIZE - 1] = cpu01.clamp(0.0, 1.0) as f32;
    (count + 1).min(HISTORY_SIZE)
}

/// The refresh rate's ticks of the main 30 Hz timer: Slow 16, Medium 8, Fast 4.
pub fn refresh_ticks(refresh: i32) -> i32 {
    match refresh {
        0 => 16,
        2 => 4,
        _ => 8,
    }
}

// --- Live's phase nudge (`PhaseNudge` in `src/ui/Toolbar.cpp`) --------------------------------------------

/// Temporary tempo-nudge state while holding Live's phase-nudge button (`PhaseNudge`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhaseNudgeState {
    pub faster: bool,
    pub held: bool,
    pub base_bpm: f64,
}

impl PhaseNudgeState {
    pub fn new(faster: bool) -> Self {
        Self { faster, held: false, base_bpm: 0.0 }
    }

    /// Left-button press when not already held: remembers `current_bpm` and returns the nudged BPM (±4%).
    pub fn press(&mut self, left_button: bool, current_bpm: f64) -> Option<f64> {
        if !left_button || self.held {
            return None;
        }
        self.held = true;
        self.base_bpm = current_bpm;
        Some(nudged_tempo(current_bpm, self.faster, 4.0))
    }

    /// Release: restores the remembered base BPM when held.
    pub fn release(&mut self) -> Option<f64> {
        if !self.held {
            return None;
        }
        self.held = false;
        Some(self.base_bpm)
    }

    pub fn hint(&self) -> &'static str {
        if self.faster {
            "Phase Nudge Up: Temporarily increase song tempo to synchronize to external music."
        } else {
            "Phase Nudge Down: Temporarily decrease song tempo to synchronize to external music."
        }
    }

    /// Which of the four upright bars are drawn heavier (the two on the side it nudges toward).
    pub fn heavy_bars(&self) -> [bool; 4] {
        [!self.faster, !self.faster, self.faster, self.faster]
    }
}

// --- Time signature box (`SignatureBox` in `src/ui/Toolbar.cpp`) -----------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignatureMenuEntry {
    Item { label: String, value: i32, checked: bool },
    Separator,
}

/// The signature at the song's start: a signature marker at tick 0 wins over `song.beats_per_bar / beat_unit`.
pub fn signature_at_start(song: &Song) -> (i32, i32) {
    let mut at_zero = None;
    for m in song.markers_ref() {
        if m.is_signature() && m.tick == 0 {
            at_zero = Some((m.numerator, m.denominator));
        }
    }
    at_zero.unwrap_or_else(|| (song.beats_per_bar.max(1), meter_unit(song.beat_unit)))
}

/// The displayed signature text (`SignatureBox::text`).
pub fn signature_text(look: Look, song: &Song) -> String {
    if look == Look::Simple {
        let (n, d) = signature_at_start(song);
        format!("{n} / {d}")
    } else {
        format!("{} / {}", song.beats_per_bar, song.beat_unit)
    }
}

/// Two-number signature key used by `SignatureBox::update` to detect changes.
pub fn signature_key(look: Look, song: &Song) -> i32 {
    let (n, d) = if look == Look::Simple { signature_at_start(song) } else { (song.beats_per_bar, song.beat_unit) };
    n * 1000 + d
}

/// Simple-look click target: `Some(true)` = numerator (left of "/"), `Some(false)` = denominator (right),
/// `None` = narrow middle deadzone (`|x - width/2| <= 3`).
pub fn signature_simple_click(x: i32, width: i32) -> Option<bool> {
    let centre = width / 2;
    if (x - centre).abs() <= 3 {
        None
    } else {
        Some(x < centre)
    }
}

pub fn signature_hint(look: Look) -> &'static str {
    if look == Look::Simple {
        "Song time signature at the start; right-click the timeline's ruler to change it from a bar on"
    } else {
        "Song time signature"
    }
}

/// The time-signature menu for `SignatureBox::makeMenu`.
pub fn signature_menu(look: Look, song: &Song) -> Vec<SignatureMenuEntry> {
    if look == Look::Simple {
        return signature_simple_menu(true, song);
    }
    [2, 3, 4, 5, 6, 7, 8, 9, 12]
        .into_iter()
        .map(|beats| SignatureMenuEntry::Item {
            label: format!("{beats}/4"),
            value: beats,
            checked: song.beats_per_bar == beats && song.beat_unit == 4,
        })
        .collect()
}

/// The Simple-look numerator or denominator menu (`SignatureBox::simpleMenu`).
pub fn signature_simple_menu(numerator: bool, song: &Song) -> Vec<SignatureMenuEntry> {
    let now = signature_at_start(song);
    let mut entries = Vec::new();
    if numerator {
        for n in 1..=16 {
            if n == 7 {
                entries.push(SignatureMenuEntry::Separator);
            }
            entries.push(SignatureMenuEntry::Item { label: n.to_string(), value: n, checked: now.0 == n });
        }
    } else {
        for d in [1, 2, 4, 8] {
            entries.push(SignatureMenuEntry::Item { label: d.to_string(), value: d, checked: now.1 == d });
        }
        entries.push(SignatureMenuEntry::Separator);
        entries.push(SignatureMenuEntry::Item { label: "16".to_string(), value: 16, checked: now.1 == 16 });
    }
    entries
}

// --- Key panel (`KeyPanel` in `src/ui/Toolbar.cpp`) -----------------------------------------------------

/// Live's three-part scale box is shown only in the Live look and when the extras switch is on.
pub fn key_three_parts(look: Look, scale_shown: bool) -> bool {
    look == Look::Live && scale_shown
}

/// The part under the mouse, or `None` outside the three-part box.
pub fn key_hover_part(three_parts: bool, x: i32, width: i32) -> Option<livescale::Part> {
    if three_parts { Some(livescale::part_at(x, width)) } else { None }
}

/// The hint strip's content for the key panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyHint {
    pub text: String,
    pub value: String,
    pub has_menu: bool,
}

/// `KeyPanel::hintAt`: the hovered part's hint, else the key menu's.
pub fn key_hint(three_parts: bool, scale_on: bool, root: &str, mode: &str, x: i32, width: i32) -> KeyHint {
    if three_parts {
        match livescale::part_at(x, width) {
            livescale::Part::Toggle => {
                return KeyHint {
                    text: "Scale: on, the project key is used; off, no key. Right-click for the Key menu".to_string(),
                    value: if scale_on { "On" } else { "Off" }.to_string(),
                    has_menu: true,
                };
            }
            livescale::Part::Root => {
                return KeyHint { text: "Root".to_string(), value: root.to_string(), has_menu: true };
            }
            livescale::Part::Mode => {
                return KeyHint { text: "Scale".to_string(), value: mode.to_string(), has_menu: true };
            }
        }
    }
    KeyHint {
        text: "Project key: the scale the song is in. Click to choose it, or to guess it from the notes".to_string(),
        value: String::new(),
        has_menu: false,
    }
}

/// The key text each look paints when there is no key: Live's "No scale", Simple's "Key", the FL box's "none".
pub fn key_panel_shown(look: Look, text: &str) -> &str {
    if !text.is_empty() {
        return text;
    }
    match look {
        Look::Live => "No scale",
        Look::Simple => "Key",
        Look::Fl => "none",
    }
}

// --- Look overflow / dropped-item names (`src/ui/ToolbarOverflow.inc`) ------------------------------------

/// Overflow-menu label for a Live control-bar item (`liveItemText`).
pub fn live_item_text(item: livebar::Item, display_os: Os) -> String {
    use livebar::Item as I;
    match item {
        I::Link => "Ableton Link".into(),
        I::Browser => "Browser".into(),
        I::Tap => "Tap tempo".into(),
        I::NudgeDown => "Nudge the tempo down".into(),
        I::NudgeUp => "Nudge the tempo up".into(),
        I::Signature => "Time signature".into(),
        I::Metronome => "Metronome".into(),
        I::Quantisation => "Launch quantization".into(),
        I::Key => "Project key".into(),
        I::BackToArrangement => "Back to Playlist".into(),
        I::Overdub => "Blend recorded notes".into(),
        I::AutomationArm => "Automation Arm".into(),
        I::ReEnableAutomation => "Re-Enable Automation".into(),
        I::Capture => "Capture MIDI: the notes just played without recording into the pattern".into(),
        I::SessionRecord => "Session Record".into(),
        I::Punch => "Punch-In".into(),
        I::LoopSwitch => "Loop".into(),
        I::PunchOut => "Punch-Out".into(),
        I::Draw => "Draw Mode".into(),
        I::ComputerKeys => "Typing keyboard to piano".into(),
        I::KeyMap => "Key Map Mode: map computer keys to clips, scenes, buttons and controls (Ctrl+K)".into(),
        I::MidiMap => without_mac_midi_map_key(
            "MIDI Map Mode: map MIDI controls to clips, scenes, buttons and controls (Ctrl+M)",
            display_os,
        ),
        I::Cpu => "CPU, memory and polyphony".into(),
        I::Tempo
        | I::Position
        | I::Play
        | I::Stop
        | I::Record
        | I::More
        | I::SessionView
        | I::ArrangementView => String::new(),
    }
}

/// Overflow-menu label for a Simple top-bar part (`simplePartText`).
pub fn simple_part_text(part: simplebar::Part) -> &'static str {
    use simplebar::Part as P;
    match part {
        P::Tempo => "Tempo",
        P::Key => "Project key",
        P::Master => "Master volume",
        P::File => group_name(Group::File),
        P::Link => "Ableton Link",
        P::Status => "Save",
        P::Tuner => "Tuner",
        P::Transport | P::More | P::Finish => "",
    }
}

/// Names of wanted items that did not fit in the Live or Simple bar (`MainComponent::lookDroppedNames`).
pub fn look_dropped_names(
    look: Look,
    live_wanted: &[bool; livebar::ITEM_COUNT],
    live_shown: &[bool; livebar::ITEM_COUNT],
    simple_wanted: &[bool; simplebar::PART_COUNT],
    simple_shown: &[bool; simplebar::PART_COUNT],
    display_os: Os,
) -> Vec<String> {
    let mut names = Vec::new();
    match look {
        Look::Live => {
            for (i, item) in livebar::ITEMS.iter().enumerate() {
                if live_wanted[i] && !live_shown[i] {
                    names.push(live_item_text(*item, display_os));
                }
            }
        }
        Look::Simple => {
            for (i, part) in simplebar::PARTS.iter().enumerate() {
                if simple_wanted[i] && !simple_shown[i] {
                    names.push(simple_part_text(*part).to_string());
                    if *part == simplebar::Part::Master {
                        names.push("Master pitch".to_string());
                    }
                }
            }
        }
        Look::Fl => {}
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_chips_fit_and_cut_into_more() {
        assert_eq!(chip_width(10.0), 36);
        assert_eq!(chip_width(100.0), 118);
        assert_eq!(chip_width(1000.0), 220);
        assert_eq!(pinned_ideal_width(&[], 1, true), 120);
        assert_eq!(pinned_ideal_width(&[100, 50], 1, true), 64 + 106 + 56);
        assert_eq!(pinned_ideal_width(&[100, 50], 2, false), 104);
        let l = pinned_layout(&[100, 100, 100], 1, 250, 24, true);
        assert_eq!(l.chips.len(), 3);
        assert_eq!(l.first_cut, 1); // the second chip runs past the » room
        assert_eq!(l.more_chip, Rect::new(170, 2, 26, 20));
        assert_eq!(pinned_chip_bounds(&l, 0), Some(Rect::new(64, 2, 100, 20)));
        assert_eq!(pinned_chip_bounds(&l, 1), None);
        assert_eq!(pinned_chip_at(&l, (100, 10)), 0);
        assert_eq!(pinned_chip_at(&l, (180, 10)), -1);
        // two rows put the chips top, bottom, top...
        let two = pinned_layout(&[60, 60, 60], 2, 400, 40, false);
        assert_eq!(two.chips[0], Rect::new(0, 2, 60, 17));
        assert_eq!(two.chips[1], Rect::new(0, 21, 60, 17));
        assert_eq!(two.chips[2], Rect::new(64, 2, 60, 17));
    }

    #[test]
    fn widget_texts() {
        assert_eq!(work_time_text(0.0), "0:00:00");
        assert_eq!(work_time_text(5025.0), "1:23:45");
        assert_eq!(work_time_text(725.0), "0:12:05");
        assert_eq!(link_text(false, 0), "Link");
        assert_eq!(link_text(true, 0), "0 Links");
        assert_eq!(link_text(true, 1), "1 Link");
        assert_eq!(link_text(true, 2), "2 Links");
        assert_eq!(cents_text(50.4), "+50 cents");
        assert_eq!(cents_text(-100.0), "-100 cents");
        assert_eq!(cents_text(0.0), "0 cents");
        assert_eq!(hz_text(440.0), "440");
        assert_eq!(hz_text(440.5), "440.50");
        assert_eq!(master_db_text(false, 1.0), "no mixer");
        assert_eq!(master_db_text(true, 0.0), "-inf dB");
    }

    #[test]
    fn rail_and_meter_fall() {
        assert_eq!(master_rail(196, 20), Rect::new(26, 4, 104, 11));
        assert_eq!(meter_fall(1.0, 0.0, 0.3), 0.5);
        assert_eq!(meter_fall(0.2, 0.8, 0.1), 0.8);
        assert_eq!(meter_fall(0.2, 0.0, 1.0), 0.0);
    }

    #[test]
    fn midi_light_and_chord_hint() {
        let l = light_update(Light::default(), 5, 4, 0, 0, 0, 0, true);
        assert_eq!(l, Light { kind: LightKind::Unhandled, lit_frames: 6 });
        let l = light_update(l, 6, 5, 1, 0, 0, 0, true);
        assert_eq!(l.kind, LightKind::Project);
        let l = light_update(l, 6, 6, 1, 1, 0, 0, true);
        assert_eq!(l.lit_frames, 5);
        assert_eq!(light_beat(l, true), l); // incoming MIDI stays readable
        assert_eq!(light_beat(Light::default(), true).kind, LightKind::Bar);
        assert_eq!(light_beat(Light { kind: LightKind::Beat, lit_frames: 1 }, false).kind, LightKind::Beat);
        assert!(chord_empty("---"));
        assert!(chord_empty("  "));
        assert!(!chord_empty("Am7"));
    }

    #[test]
    fn quant_names_and_save_status() {
        assert_eq!(quant_name(LaunchQuant::Bar), "1 bar");
        assert_eq!(quant_name(LaunchQuant::HalfTriplet), "1/2T");
        assert_eq!(quant_name(LaunchQuant::Global), "");
        assert!(quant_name_translated(LaunchQuant::None));
        assert!(!quant_name_translated(LaunchQuant::Quarter));
        let mut song = Song::make_default();
        assert_eq!(global_quant_of(&song), ClipGrid::default().global_quant);
        let mut grid = ClipGrid::default();
        grid.global_quant = LaunchQuant::Eighth;
        song.clip_grid = Some(grid);
        assert_eq!(global_quant_of(&song), LaunchQuant::Eighth);

        assert_eq!(save_status_text(false, true, 0, 0), "All changes saved");
        assert_eq!(save_status_text(false, false, 0, 0), "Nothing to save yet");
        assert_eq!(save_status_text(true, true, 0, 0), "Not saved yet");
        assert_eq!(save_status_text(true, true, 1000, 1000 + 30_000), "Backed up just now");
        assert_eq!(save_status_text(true, true, 1000, 1000 + 2 * 60_000 + 5), "Backed up 2 min ago");
    }

    #[test]
    fn master_knob_specs() {
        let v = master_volume_spec(false);
        assert_eq!(v.name, "Master volume");
        assert_eq!(master_volume_spec(true).name, "Main volume");
        assert!(v.text(UNITY_FADER as f64).ends_with("dB"));
        assert_eq!(v.parse("-inf"), Some(0.0));
        let p = master_pitch_spec();
        assert_eq!((p.name.as_str(), p.minimum, p.maximum, p.default_value, p.pixels_for_range), ("Master pitch", -1200.0, 1200.0, 0.0, 360.0));
        assert_eq!(p.text(0.0), "0 cents");
        assert_eq!(p.text(-100.0), "-100 cents");
        assert_eq!(p.parse("+50"), Some(50.0));
        assert_eq!(p.parse("junk"), None);
        let h = master_pitch_hz_spec();
        assert_eq!((h.name.as_str(), h.minimum, h.maximum, h.default_value), ("Master pitch (Hz)", 220.0, 880.0, 440.0));
        assert_eq!(h.text(440.0), "440");
        assert_eq!(h.text(432.5), "432.50");
        assert_eq!(h.parse("432"), Some(432.0));
        assert_eq!(h.parse("100"), Some(220.0));
        assert_eq!(h.parse(""), None);
        assert_eq!(h.parse("0"), None);
    }

    #[test]
    fn menu_rows() {
        assert_eq!(
            link_menu(true),
            vec![
                LinkMenuEntry::Item { label: "Link", checked: true },
                LinkMenuEntry::Separator,
                LinkMenuEntry::Item { label: "Configure Link...", checked: false }
            ]
        );
        let m = performance_menu(1, 1, Some((753, 569)), Some(41), true);
        assert_eq!(m[0], PerfMenuEntry::Header("Refresh"));
        assert_eq!(m[2], PerfMenuEntry::Item { label: "Medium".into(), checked: true, enabled: true });
        assert!(m.contains(&PerfMenuEntry::Item { label: "View FPS".into(), checked: true, enabled: true }));
        assert!(m.contains(&PerfMenuEntry::Item { label: "Handles: 753 (GDI) / 569 (USER)".into(), checked: false, enabled: false }));
        assert!(m.contains(&PerfMenuEntry::Item { label: "Threads: 41".into(), checked: false, enabled: false }));
        assert_eq!(
            m.last(),
            Some(&PerfMenuEntry::Item { label: "Plugin performance monitor...".into(), checked: false, enabled: true })
        );
        // no handle count where the OS has none; no threads: no lines
        let m = performance_menu(0, 0, Some((-1, -1)), Some(0), false);
        assert!(!m.iter().any(|e| matches!(e, PerfMenuEntry::Item { label, .. } if label.starts_with("Handles") || label.starts_with("Threads"))));
    }

    #[test]
    fn master_pitch_and_rail() {
        assert!((hz_of_cents(0.0) - 440.0).abs() < 1e-9);
        assert!((hz_of_cents(1200.0) - 880.0).abs() < 1e-9 && (hz_of_cents(-1200.0) - 220.0).abs() < 1e-9);
        assert!((cents_of_hz(432.0) - (-31.7667)).abs() < 1e-3);
        assert!((cents_of_hz(hz_of_cents(-37.0)) + 37.0).abs() < 1e-9);
        assert_eq!(cents_of_hz(5000.0), 1200.0);
        assert_eq!(cents_of_hz(0.0), 0.0);
        assert_eq!(value01(5.0, 0.0, 10.0), 0.5);
        assert_eq!(value01(-5.0, 0.0, 10.0), 0.0);
        assert_eq!(value01(5.0, 10.0, 10.0), 0.0);
        let rail = master_rail(196, 20);
        assert_eq!(rail_value(26.0, rail), 0.0);
        assert_eq!(rail_value(78.0, rail), 0.5);
        assert_eq!(rail_value(999.0, rail), 1.0);
    }

    #[test]
    fn master_knob_value_and_edit_target() {
        assert!(master_available(true, false, true));
        assert!(master_available(false, true, true));
        assert!(master_available(false, false, false));
        assert!(!master_available(false, false, true));
        assert_eq!(master_value(true, false, true, 25.0, 0.5, 0.7), 25.0);
        assert_eq!(master_value(false, true, true, 25.0, 0.5, 0.7), 0.5);
        assert_eq!(master_value(false, false, true, 25.0, 0.5, 0.7), UNITY_FADER as f64);
        assert_eq!(master_value(false, false, false, 25.0, 0.5, 0.7), 0.7);
        assert_eq!(master_set_target(true, false), MasterSetTarget::Pitch);
        assert_eq!(master_set_target(false, true), MasterSetTarget::MainVolume);
        assert_eq!(master_set_target(false, false), MasterSetTarget::MixerLevel);
        assert_eq!(master_value_to_set(0.5, 0.7, 0.0, 1.0), Some(0.7));
        assert_eq!(master_value_to_set(0.5, 0.5 + 1e-10, 0.0, 1.0), None);
        assert_eq!(master_value_to_set(0.5, 2.0, 0.0, 1.0), Some(1.0));
    }

    #[test]
    fn master_pitch_drag_and_wheel() {
        assert_eq!(master_pitch_drag(1234.0, false), 1200.0);
        assert_eq!(master_pitch_drag(1250.0, false), 1300.0);
        assert_eq!(master_pitch_drag(-50.0, false), -100.0);
        assert_eq!(master_pitch_drag(1234.0, true), 1234.0);
        assert_eq!(master_pitch_wheel(0.0, 0.0, 1.0, false, false), Some(100.0));
        assert_eq!(master_pitch_wheel(0.0, 0.0, 1.0, false, true), Some(1.0));
        assert_eq!(master_pitch_wheel(0.0, 0.0, 1.0, true, false), Some(-100.0));
        assert_eq!(master_pitch_wheel(0.0, -1.0, 0.0, false, false), Some(100.0));
        assert_eq!(master_pitch_wheel(0.0, 0.0, 0.0, false, false), None);
        assert_eq!(master_pitch_wheel(1150.0, 0.0, 1.0, false, false), Some(1200.0));

        let fader = master_volume_spec(false);
        let mods = Mods::default();
        assert!(master_wheel(false, 0.5, 0.0, 1.0, false, mods, &fader, false).is_some());
        assert_eq!(master_wheel(false, 0.5, 0.0, 1.0, false, mods, &fader, true), None);
        assert_eq!(master_wheel(true, 0.0, 0.0, 1.0, false, mods, &fader, true), Some(100.0));
    }

    #[test]
    fn master_rail_hit_and_type_in() {
        let rail = master_rail(196, 20);
        assert!(master_rail_hit(26.0, 4.0, rail));
        assert!(master_rail_hit(18.0, -2.0, rail));
        assert!(!master_rail_hit(17.0, 4.0, rail));
        assert!(master_rail_hit(137.0, 20.0, rail));
        assert!(!master_rail_hit(138.0, 20.0, rail));
        assert!(!master_rail_hit(26.0, 21.0, rail));
        assert!(master_type_in(true, false, false));
        assert!(!master_type_in(false, false, false));
        assert!(!master_type_in(true, true, false));
        assert!(!master_type_in(true, false, true));
        assert_eq!(master_type_in_text(0.0), "440");
        assert_eq!(master_type_in_text(1200.0), "880");
        assert_eq!(master_type_in_text(-1200.0), "220");
        assert!((master_type_in_value(440.0)).abs() < 1e-9);
        assert!((master_type_in_value(880.0) - 1200.0).abs() < 1e-9);
    }

    #[test]
    fn pinned_drag_and_run() {
        assert_eq!(pinned_drag_target(&[10, 30, 50], 0), 0);
        assert_eq!(pinned_drag_target(&[10, 30, 50], 35), 2);
        assert_eq!(pinned_drag_target(&[10, 30, 50], 99), 3);
        assert_eq!(pinned_drop(1, 3), Some((1, 2)));
        assert_eq!(pinned_drop(3, 1), Some((3, 1)));
        assert_eq!(pinned_drop(1, 2), None);
        assert_eq!(pinned_drop(1, 1), None);
        assert_eq!(pinned_drop(1, -1), None);
        assert!(pinned_can_run(&[true, false], 0));
        assert!(!pinned_can_run(&[true, false], 1));
        assert!(pinned_can_run(&[true, false], 9));
        assert_eq!(peak_mark_x(100.0, 0.0), -1);
        assert_eq!(peak_mark_x(100.0, 0.5), 100);
        assert_eq!(peak_mark_x(100.0, 0.9), 181);
    }

    #[test]
    fn pinned_press_routes_to_more_menu_or_hold() {
        // the » chip wins even over a right-click
        assert_eq!(pinned_press(true, 2, 0, true), PinnedPress::More(2));
        assert_eq!(pinned_press(true, -1, -1, false), PinnedPress::More(-1));
        assert_eq!(pinned_press(false, -1, 3, true), PinnedPress::Menu(3));
        assert_eq!(pinned_press(false, -1, -1, true), PinnedPress::BarMenu);
        assert_eq!(pinned_press(false, -1, 3, false), PinnedPress::Hold(3));
        assert_eq!(pinned_press(false, -1, -1, false), PinnedPress::Hold(-1));
    }

    #[test]
    fn pinned_drag_threshold_and_release_decisions() {
        let centres = [10, 30, 50];
        // nothing held: no drag
        assert_eq!(pinned_drag(-1, false, 99, 40, &centres, -1), PinnedDrag { dragging: false, drag_to: -1, changed: false });
        // under 5 px: still a press
        assert_eq!(pinned_drag(1, false, 4, 40, &centres, -1).dragging, false);
        // 5 px starts the drag; the index is the first centre right of x
        let d = pinned_drag(1, false, 5, 40, &centres, -1);
        assert_eq!(d, PinnedDrag { dragging: true, drag_to: 2, changed: true });
        // the same index again: no repaint; past every centre: the end
        assert!(!pinned_drag(1, true, 0, 40, &centres, 2).changed);
        assert_eq!(pinned_drag(1, true, 0, 99, &centres, 2).drag_to, 3);
        // release after a drag moves (or not, for the chip's own slot)
        assert_eq!(pinned_release(1, true, 3, 1, false, true), PinnedRelease::Move(1, 2));
        assert_eq!(pinned_release(1, true, 2, 1, false, true), PinnedRelease::Nothing);
        assert_eq!(pinned_release(1, true, -1, 1, false, true), PinnedRelease::Nothing);
        // release without a drag runs the same chip, unless disabled, right-clicked or elsewhere
        assert_eq!(pinned_release(1, false, -1, 1, false, true), PinnedRelease::Run(1));
        assert_eq!(pinned_release(1, false, -1, 1, false, false), PinnedRelease::Nothing);
        assert_eq!(pinned_release(1, false, -1, 1, true, true), PinnedRelease::Nothing);
        assert_eq!(pinned_release(1, false, -1, 2, false, true), PinnedRelease::Nothing);
        assert_eq!(pinned_release(-1, false, -1, -1, false, true), PinnedRelease::Nothing);
    }

    #[test]
    fn pinned_hover_and_hint_follow_the_cpp_branches() {
        assert_eq!(pinned_hover(3, false), 3);
        assert_eq!(pinned_hover(3, true), -2);
        let more = pinned_hint(true, -1, None, "");
        assert!(more.text.starts_with("More pinned actions"));
        assert!(more.has_menu && more.value.is_empty());
        let none = pinned_hint(false, -1, None, "");
        assert!(none.text.starts_with("Pinned actions: right-click"));
        assert!(none.has_menu);
        let off = PinnedChipState { enabled: false, lit: false, why: "no song".to_string() };
        let hint = pinned_hint(false, 0, Some(&off), "Save");
        assert_eq!(hint.text, "Save: can't run now (no song)");
        assert!(hint.has_menu && hint.value.is_empty());
        let on = PinnedChipState { enabled: true, lit: true, why: String::new() };
        let hint = pinned_hint(false, 0, Some(&on), "Save");
        assert_eq!(hint.text, "Pinned: Save  [LMB] run  drag to move  [RMB] rename, unpin");
        assert_eq!(hint.value, "on");
        assert!(hint.has_menu);
    }

    #[test]
    fn cpu_smoothing_and_history() {
        assert_eq!(smoothed_cpu(0.0, 0.4), 0.4);
        assert!((smoothed_cpu(0.4, 0.9) - 0.5).abs() < 1e-9);
        let mut h = [0.0f32; HISTORY_SIZE];
        let mut count = 0;
        count = push_history(&mut h, count, 0.5);
        count = push_history(&mut h, count, 0.75);
        assert_eq!(count, 2);
        assert_eq!(h[HISTORY_SIZE - 1], 0.75);
        assert_eq!(h[HISTORY_SIZE - 2], 0.5);
        assert_eq!(refresh_ticks(0), 16);
        assert_eq!(refresh_ticks(1), 8);
        assert_eq!(refresh_ticks(2), 4);
    }

    #[test]
    fn phase_nudge_press_release_and_bars() {
        let mut up = PhaseNudgeState::new(true);
        assert_eq!(up.heavy_bars(), [false, false, true, true]);
        assert_eq!(up.press(false, 100.0), None);
        assert!(!up.held);
        let nudged = up.press(true, 100.0).unwrap();
        assert!((nudged - 104.0).abs() < 1e-9);
        assert!(up.held);
        assert_eq!(up.press(true, 104.0), None);
        assert_eq!(up.release(), Some(100.0));
        assert!(!up.held);
        assert_eq!(up.release(), None);

        let mut down = PhaseNudgeState::new(false);
        assert_eq!(down.heavy_bars(), [true, true, false, false]);
        let nudged = down.press(true, 100.0).unwrap();
        assert!((nudged - 96.0).abs() < 1e-9);
        assert_eq!(down.release(), Some(100.0));
        assert!(up.hint().contains("increase"));
        assert!(down.hint().contains("decrease"));
    }

    #[test]
    fn key_panel_parts_and_hints() {
        assert!(key_three_parts(Look::Live, true));
        assert!(!key_three_parts(Look::Live, false));
        assert!(!key_three_parts(Look::Simple, true));

        // split(145): switch 0..18, root 20..72, mode 74..145
        assert_eq!(key_hover_part(true, 0, 145), Some(livescale::Part::Toggle));
        assert_eq!(key_hover_part(true, 18, 145), Some(livescale::Part::Root));
        assert_eq!(key_hover_part(true, 72, 145), Some(livescale::Part::Mode));
        assert_eq!(key_hover_part(false, 0, 145), None);

        let t = key_hint(true, true, "C", "minor", 0, 145);
        assert_eq!(t.text, "Scale: on, the project key is used; off, no key. Right-click for the Key menu");
        assert_eq!(t.value, "On");
        assert!(t.has_menu);
        assert_eq!(key_hint(true, false, "C", "minor", 0, 145).value, "Off");
        assert_eq!(key_hint(true, true, "C", "minor", 18, 145), KeyHint { text: "Root".into(), value: "C".into(), has_menu: true });
        assert_eq!(key_hint(true, true, "C", "minor", 72, 145), KeyHint { text: "Scale".into(), value: "minor".into(), has_menu: true });
        let menu = key_hint(false, true, "C", "minor", 0, 145);
        assert!(menu.text.starts_with("Project key:"));
        assert!(menu.value.is_empty() && !menu.has_menu);

        assert_eq!(key_panel_shown(Look::Live, ""), "No scale");
        assert_eq!(key_panel_shown(Look::Simple, ""), "Key");
        assert_eq!(key_panel_shown(Look::Fl, ""), "none");
        assert_eq!(key_panel_shown(Look::Fl, "C minor"), "C minor");
    }

    #[test]
    fn signature_box_text_clicks_and_menus() {
        use lynx_core::song::marker::Marker;

        let mut song = Song::make_default();
        assert_eq!(signature_text(Look::Live, &song), "4 / 4");
        assert_eq!(signature_text(Look::Simple, &song), "4 / 4");
        assert_eq!(signature_key(Look::Simple, &song), 4004);

        song.markers().push(Marker { tick: 0, numerator: 6, denominator: 8, ..Default::default() });
        assert_eq!(signature_at_start(&song), (6, 8));
        assert_eq!(signature_text(Look::Simple, &song), "6 / 8");
        assert_eq!(signature_text(Look::Fl, &song), "4 / 4");
        assert_eq!(signature_key(Look::Simple, &song), 6008);

        assert_eq!(signature_simple_click(28, 56), None);
        assert_eq!(signature_simple_click(25, 56), None);
        assert_eq!(signature_simple_click(24, 56), Some(true));
        assert_eq!(signature_simple_click(32, 56), Some(false));
        assert!(signature_hint(Look::Simple).contains("ruler"));
        assert_eq!(signature_hint(Look::Live), "Song time signature");

        let live_menu = signature_menu(Look::Live, &song);
        assert_eq!(live_menu.len(), 9);
        assert_eq!(live_menu[2], SignatureMenuEntry::Item { label: "4/4".into(), value: 4, checked: true });

        let num_menu = signature_simple_menu(true, &song);
        assert_eq!(num_menu.len(), 17); // 16 numbers + 1 separator after 6
        assert_eq!(num_menu[6], SignatureMenuEntry::Separator);
        assert_eq!(num_menu[5], SignatureMenuEntry::Item { label: "6".into(), value: 6, checked: true });

        let den_menu = signature_simple_menu(false, &song);
        assert_eq!(den_menu.len(), 6); // 1, 2, 4, 8, separator, 16
        assert_eq!(den_menu[4], SignatureMenuEntry::Separator);
        assert_eq!(den_menu[3], SignatureMenuEntry::Item { label: "8".into(), value: 8, checked: true });
    }

    #[test]
    fn overflow_look_dropped_names() {
        let mut live_wanted = [false; livebar::ITEM_COUNT];
        let live_shown = [false; livebar::ITEM_COUNT];
        let mut simple_wanted = [false; simplebar::PART_COUNT];
        let simple_shown = [false; simplebar::PART_COUNT];

        let midi_idx = livebar::ITEMS.iter().position(|&i| i == livebar::Item::MidiMap).unwrap();
        let cpu_idx = livebar::ITEMS.iter().position(|&i| i == livebar::Item::Cpu).unwrap();
        live_wanted[midi_idx] = true;
        live_wanted[cpu_idx] = true;
        let dropped_win = look_dropped_names(Look::Live, &live_wanted, &live_shown, &simple_wanted, &simple_shown, Os::Windows);
        assert_eq!(dropped_win.len(), 2);
        assert!(dropped_win[0].contains("(Ctrl+M)"));
        assert_eq!(dropped_win[1], "CPU, memory and polyphony");
        let dropped_mac = look_dropped_names(Look::Live, &live_wanted, &live_shown, &simple_wanted, &simple_shown, Os::Mac);
        assert!(!dropped_mac[0].contains("(Ctrl+M)"));

        let master_idx = simplebar::PARTS.iter().position(|&p| p == simplebar::Part::Master).unwrap();
        let link_idx = simplebar::PARTS.iter().position(|&p| p == simplebar::Part::Link).unwrap();
        simple_wanted[master_idx] = true;
        simple_wanted[link_idx] = true;
        let dropped_simple = look_dropped_names(Look::Simple, &live_wanted, &live_shown, &simple_wanted, &simple_shown, Os::Linux);
        assert_eq!(dropped_simple, vec!["Master volume", "Master pitch", "Ableton Link"]);
        assert!(look_dropped_names(Look::Fl, &live_wanted, &live_shown, &simple_wanted, &simple_shown, Os::Linux).is_empty());
    }
}
