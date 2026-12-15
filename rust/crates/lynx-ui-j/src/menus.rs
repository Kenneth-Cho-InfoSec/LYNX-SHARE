//! The menus, dialogs and small panel facts of `src/ui/AutomationUi.cpp` as data: the automation point menu, the
//! whole-curve menu, the LFO options, the scale / type-value dialogs and the Target links panel's constants and hints.
//! The JUCE code that shows them stays host glue.

use lynx_core::midicontrols as midictl;
use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::mixer::PatcherDoc;
use lynx_core::song::Song;

use crate::automation::{mode_items, point_menu_header};
use crate::host::EffectNamer;

/// A row of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuRow {
    Header(String),
    Separator,
    Item(MenuItem),
    Submenu { label: String, rows: Vec<MenuRow> },
}

/// A menu item: its text, whether it is enabled / ticked, and what it does.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
    pub ticked: bool,
    pub action: MenuAction,
}

/// The actions the menus offer (the host turns them into edits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    DeletePoint,
    SetMode(i32),
    CopyValue,
    PasteValue,
    TypeInValue,
    StraightSegment,
    ScaleValues,
    FlipValues,
    AllSegmentsStraight,
    BipolarLfoTension,
    FrozenLfo,
    /// A shown but inert row (a placeholder label).
    NoOp,
    /// `addAutomationItem`'s rows, FL's order.
    EditEventsInPattern,
    EditEventsInPianoRoll,
    InitSongWithPosition,
    DeleteInitialValue,
    CreateAutomationClip,
    AutomateInLane,
    EditAutomationClip,
    LinkToMidiController,
    LinkToControllerSettings,
    OverrideGlobalLinkLearn,
    OverrideGlobalLinkSettings,
    /// Link to the `usize`-th row of `controller_link_menu`'s output list.
    LinkToControllerOutput(usize),
    RemoveControllerLink,
    UnlinkController,
    RemoveGlobalLink,
    /// Toggle this target's route on the `usize`-th modulator.
    ToggleModulatorRoute(usize),
    /// Make a new modulator of the `usize`-th kind (`crate::modulation::KIND_NAMES`).
    NewModulator(usize),
    OpenModulators,
}

fn item(label: impl Into<String>, enabled: bool, ticked: bool, action: MenuAction) -> MenuRow {
    MenuRow::Item(MenuItem { label: label.into(), enabled, ticked, action })
}

/// FL's point menu: Delete, the Mode block, Copy / Paste value / Type in value..., LYNX's straight segment and the
/// whole-curve submenu.
pub fn point_menu(point: i32, count: i32, current_mode: i32, copied_value: Option<f32>) -> Vec<MenuRow> {
    let mut rows = vec![
        MenuRow::Header(point_menu_header(point, count)),
        item("Delete", count > 1, false, MenuAction::DeletePoint),
        MenuRow::Header("Mode".into()),
    ];
    for m in mode_items(current_mode, point > 0) {
        rows.push(item(lynx_core::flcurve::mode_name(m.mode), m.enabled, m.ticked, MenuAction::SetMode(m.mode)));
    }
    rows.push(MenuRow::Separator);
    rows.push(item("Copy value", true, false, MenuAction::CopyValue));
    rows.push(item("Paste value", copied_value.is_some_and(|v| v >= 0.0), false, MenuAction::PasteValue));
    rows.push(item("Type in value...", true, false, MenuAction::TypeInValue));
    rows.push(MenuRow::Separator);
    rows.push(item("Straight segment (reset the curve)", true, false, MenuAction::StraightSegment));
    rows.push(MenuRow::Submenu { label: "Whole curve".into(), rows: curve_menu() });
    rows
}

/// The whole-curve submenu.
pub fn curve_menu() -> Vec<MenuRow> {
    vec![
        item("Scale the values into a range...", true, false, MenuAction::ScaleValues),
        item("Flip the values upside down", true, false, MenuAction::FlipValues),
        item("All segments straight", true, false, MenuAction::AllSegmentsStraight),
    ]
}

/// FL's LFO options arrow: bipolar tension (flags bit 2 clear) and frozen (bit 3).
pub fn lfo_options_menu(flags: i32) -> Vec<MenuRow> {
    vec![
        item("Bipolar LFO tension", true, flags & 4 == 0, MenuAction::BipolarLfoTension),
        item("Frozen LFO", true, flags & 8 != 0, MenuAction::FrozenLfo),
    ]
}

/// A field of a dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogField {
    pub id: &'static str,
    pub label: String,
    pub initial: String,
}

/// A dialog as data: title, message, fields, an optional checkbox, and the OK / Cancel buttons
/// (an empty `cancel` means the dialog has no Cancel button).
#[derive(Clone, Debug, PartialEq)]
pub struct DialogSpec {
    pub title: String,
    pub message: String,
    pub fields: Vec<DialogField>,
    pub toggle: Option<String>,
    pub ok: String,
    pub cancel: String,
}

/// The "Scale the values into a range" dialog.
pub fn scale_values_dialog() -> DialogSpec {
    DialogSpec {
        title: "Scale the values into a range".into(),
        message: "The lowest point goes to the minimum and the highest to the maximum (percent).".into(),
        fields: vec![
            DialogField { id: "min", label: "Minimum".into(), initial: "0".into() },
            DialogField { id: "max", label: "Maximum".into(), initial: "100".into() },
        ],
        toggle: None,
        ok: "OK".into(),
        cancel: "Cancel".into(),
    }
}

/// What "Type in value..." asks for: percent, or BPM for a tempo clip (not the LFO's amplitude).
pub fn type_value_dialog(tempo: bool, value: f32) -> DialogSpec {
    DialogSpec {
        title: "Point value".into(),
        message: if tempo { "BPM".into() } else { "Percent (0 to 100)".into() },
        fields: vec![DialogField {
            id: "value",
            label: String::new(),
            initial: if tempo {
                format!("{:.2}", lynx_core::song::automation::tempo_from_value(value))
            } else {
                format!("{:.1}", value * 100.0)
            },
        }],
        toggle: None,
        ok: "OK".into(),
        cancel: "Cancel".into(),
    }
}

/// The scale dialog's result: map the points' values from their lowest / highest into lo..hi (0..1).
pub fn scaled_values(values: &[f32], lo: f32, hi: f32) -> Vec<f32> {
    let lo = lo.clamp(0.0, 1.0);
    let hi = hi.clamp(0.0, 1.0);
    let Some(from) = values.iter().copied().reduce(f32::min) else {
        return Vec::new();
    };
    let span = values.iter().copied().reduce(f32::max).unwrap() - from;
    values.iter().map(|v| if span > 1e-6 { lo + (v - from) / span * (hi - lo) } else { lo }).collect()
}

/// The Target links panel's geometry (FL's 545 × 90 form).
pub const PANEL_HEIGHT: i32 = 90;
pub const CAPTION_HEIGHT: i32 = 20;
pub const BUTTON_WIDTH: i32 = 22;
pub const BUTTONS_LEFT: i32 = 76;
pub const ROW_HEIGHT: i32 = 18;

/// The buttons' hints, FL's order: add, remove, edit, locate, animate, convert, select.
pub const BUTTON_HINTS: [&str; 7] = [
    "Add target links",
    "Remove target link",
    "Edit target link",
    "Locate target link parameter",
    "Animate target link parameter",
    "Convert target to events in the current pattern",
    "Select automation clips in the playlist",
];

pub fn button_bounds(b: usize) -> (i32, i32, i32, i32) {
    (BUTTONS_LEFT + b as i32 * BUTTON_WIDTH, 0, BUTTON_WIDTH, CAPTION_HEIGHT)
}

/// The button index hit by a panel-local point, or `None`.
pub fn button_at(x: i32, y: i32) -> Option<usize> {
    (0..BUTTON_HINTS.len()).find(|&b| {
        let (bx, by, bw, bh) = button_bounds(b);
        x >= bx && x < bx + bw && y >= by && y < by + bh
    })
}

/// The first-time Add mode notice and the setting that hides it.
pub const ADD_MODE_NOTICE_TITLE: &str = "Add target links mode";
pub const ADD_MODE_NOTICE_TEXT: &str =
    "Tweak the parameters you want to link to that automation. When you are done, click the + button again.";
pub const ADD_MODE_NOTICE_HIDE_LABEL: &str = "Don't show this in the future";
pub const TARGET_LINKS_SETTINGS_FILE: &str = "target-links.txt";
pub const ADD_MODE_NOTICE_HIDE_KEY: &str = "hideAddModeNotice=1";

/// The first-time Add mode notice as a dialog (its checkbox writes `ADD_MODE_NOTICE_HIDE_KEY`).
pub fn add_mode_notice_dialog() -> DialogSpec {
    DialogSpec {
        title: ADD_MODE_NOTICE_TITLE.into(),
        message: ADD_MODE_NOTICE_TEXT.into(),
        fields: Vec::new(),
        toggle: Some(ADD_MODE_NOTICE_HIDE_LABEL.into()),
        ok: "OK".into(),
        cancel: String::new(),
    }
}

/// Whether the first-time Add mode notice should be shown for this settings file content.
pub fn add_mode_notice_visible(settings: &str) -> bool {
    !settings.contains(ADD_MODE_NOTICE_HIDE_KEY)
}

/// The settings line that hides the first-time Add mode notice.
pub fn hide_add_mode_notice_line() -> String {
    format!("{ADD_MODE_NOTICE_HIDE_KEY}\n")
}

/// The modulator rename dialog ("Rename", one text field with the current name; an empty answer renames nothing).
pub fn rename_dialog(name: &str) -> DialogSpec {
    DialogSpec {
        title: "Rename".into(),
        message: String::new(),
        fields: vec![DialogField { id: "name", label: String::new(), initial: name.into() }],
        toggle: None,
        ok: "OK".into(),
        cancel: "Cancel".into(),
    }
}

/// The host facts a parameter menu cannot read from the Song.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParameterMenuHost {
    /// The control has a current value (enables "Init song with this position").
    pub current_known: bool,
    /// The app has a piano-roll events handler (shows "Edit events in piano roll").
    pub piano_roll_handler: bool,
    /// Playlist automation lanes are shown (shows "Automate in lane").
    pub lanes_shown: bool,
    /// The CC of the target's global link, when it has one.
    pub global_link_cc: Option<i32>,
}

/// FL's "Modulate with" submenu, as the rows the parameter menu appends (empty when the target cannot
/// be modulated): the modulators (ticked and signed when routed here), a new one of each kind, and the
/// modulators window. The separator before "Modulate with" belongs to these rows.
pub fn modulation_menu(song: &Song, target: &AutomationTarget) -> Vec<MenuRow> {
    if !crate::modulation::can_modulate(song, target) {
        return Vec::new();
    }
    let mut sub = Vec::new();
    for (m, modulator) in song.modulators.iter().enumerate() {
        let route = modulator.routes.iter().find(|r| r.target == *target);
        let mut label = modulator.name.clone();
        if let Some(route) = route {
            let depth = (route.depth * 100.0).round() as i32;
            label.push_str(&format!("  ({}{}%)", if route.depth > 0.0 { "+" } else { "" }, depth));
        }
        sub.push(item(label, true, route.is_some(), MenuAction::ToggleModulatorRoute(m)));
    }
    if !song.modulators.is_empty() {
        sub.push(MenuRow::Separator);
    }
    for k in 0..crate::modulation::KIND_NAMES.len() {
        sub.push(item(format!("New {}", crate::modulation::KIND_NAMES[k]), true, false, MenuAction::NewModulator(k)));
    }
    sub.push(MenuRow::Separator);
    sub.push(item("Modulators...", true, false, MenuAction::OpenModulators));
    vec![MenuRow::Separator, MenuRow::Submenu { label: "Modulate with".into(), rows: sub }]
}

/// "Link to internal controller"'s rows: every controller output ticked when it already drives the
/// target (the clips under their "Automation clips" header), the empty-list placeholder, and the
/// remove row when a live controller link exists.
pub fn controller_link_menu(song: &Song, names: &dyn EffectNamer, target: &AutomationTarget) -> Vec<MenuRow> {
    let outputs = crate::controllers::controller_outputs(song, names);
    let current = song.automations.iter().find(|a| a.is_live() && a.target == *target);
    let mut rows = Vec::new();
    let mut clips_header = false;
    for (index, output) in outputs.iter().enumerate() {
        let ticked = if output.automation >= 0 {
            if !clips_header {
                rows.push(MenuRow::Header("Automation clips".into()));
                clips_header = true;
            }
            song.automations
                .get(output.automation as usize)
                .is_some_and(|clip| crate::clip_links::drives(clip, target))
        } else {
            current.is_some_and(|a| {
                a.source.track == output.track
                    && a.source.slot == output.slot
                    && a.source.output == output.output
                    && a.source.channel == output.channel
            })
        };
        rows.push(item(output.label.clone(), true, ticked, MenuAction::LinkToControllerOutput(index)));
    }
    if outputs.is_empty() {
        rows.push(item("(add an Envelope, Formula or Peak Controller first)", false, false, MenuAction::NoOp));
    }
    if current.is_some() {
        rows.push(MenuRow::Separator);
        rows.push(item("Remove controller link", true, false, MenuAction::RemoveControllerLink));
    }
    rows
}

/// A parameter's menu (`addAutomationItem`): FL's Automation and Remote control sections, the
/// internal-controller submenu (never for the tempo) and LYNX's "Modulate with" at the end.
pub fn parameter_menu(
    song: &Song, names: &dyn EffectNamer, target: &AutomationTarget, headers: bool, host: ParameterMenuHost,
) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    if headers {
        rows.push(MenuRow::Header("Automation".into()));
    }
    rows.push(item("Edit events in the pattern", true, false, MenuAction::EditEventsInPattern));
    if host.piano_roll_handler {
        rows.push(item("Edit events in piano roll", true, false, MenuAction::EditEventsInPianoRoll));
    }
    let initial = song.find_initial_value(target) >= 0;
    rows.push(item("Init song with this position", host.current_known, initial, MenuAction::InitSongWithPosition));
    rows.push(item("Delete initial value", initial, false, MenuAction::DeleteInitialValue));
    rows.push(item("Create automation clip", true, false, MenuAction::CreateAutomationClip));
    if host.lanes_shown {
        rows.push(item("Automate in lane", true, false, MenuAction::AutomateInLane));
    }
    // FL's "Edit automation clip...": the last non-live clip automating this control
    let clip = song
        .automations
        .iter()
        .rposition(|a| a.target == *target && !a.is_live())
        .map(|i| i as i32)
        .unwrap_or(-1);
    rows.push(item("Edit automation clip...", clip >= 0, false, MenuAction::EditAutomationClip));
    if headers {
        rows.push(MenuRow::Header("Remote control".into()));
    }
    rows.push(item("Link to MIDI controller (move a knob on the controller)", true, false, MenuAction::LinkToMidiController));
    rows.push(item("Link to controller...", true, false, MenuAction::LinkToControllerSettings));
    rows.push(item(
        "Override global link... (for all projects: move a knob on the controller)",
        true,
        false,
        MenuAction::OverrideGlobalLinkLearn,
    ));
    rows.push(item("Override global link...", true, false, MenuAction::OverrideGlobalLinkSettings));
    if target.kind != AutomationTargetKind::Tempo {
        rows.push(MenuRow::Submenu {
            label: "Link to internal controller".into(),
            rows: controller_link_menu(song, names, target),
        });
    }
    if let Some(link) = song.midi_links.iter().find(|l| l.target == *target) {
        rows.push(item(format!("Unlink controller (CC {})", link.cc), true, false, MenuAction::UnlinkController));
    }
    if let Some(cc) = host.global_link_cc {
        rows.push(item(format!("Remove global link (CC {cc})"), true, false, MenuAction::RemoveGlobalLink));
    }
    rows.extend(modulation_menu(song, target));
    rows
}

/// The MIDI parameter groups of FL's wrapper menu: CC 0–31…96–127, the common controllers, channel
/// aftertouch and pitch bend (parameter indices, in menu order).
pub fn midi_parameter_groups() -> Vec<(String, Vec<i32>)> {
    let mut groups = Vec::new();
    for group in 0..4 {
        let first = group * 32;
        groups.push((
            format!("MIDI CC {first}-{}", first + 31),
            (first..first + 32).map(|cc| midictl::CC_BASE + cc).collect(),
        ));
    }
    groups.push((
        "Common controllers".into(),
        [1, 7, 10, 11, 64, 66, 67, 74].iter().map(|cc| midictl::CC_BASE + cc).collect(),
    ));
    groups.push(("Channel aftertouch".into(), (0..16).map(|c| midictl::PRESSURE_BASE + c).collect()));
    groups.push(("Pitch bend".into(), (0..16).map(|c| midictl::PITCH_BEND_BASE + c).collect()));
    groups
}

fn param_submenu(song: &Song, names: &dyn EffectNamer, base: &AutomationTarget, param: i32, host: ParameterMenuHost, label: String) -> MenuRow {
    let target = AutomationTarget { param, ..*base };
    MenuRow::Submenu { label, rows: parameter_menu(song, names, &target, false, host) }
}

/// "Automate MIDI controller (CC, aftertouch, pitch bend)": every MIDI parameter with its own
/// parameter menu.
pub fn midi_parameter_menu(song: &Song, names: &dyn EffectNamer, base: &AutomationTarget, host: ParameterMenuHost) -> Vec<MenuRow> {
    let groups = midi_parameter_groups()
        .into_iter()
        .map(|(label, params)| MenuRow::Submenu {
            label,
            rows: params
                .into_iter()
                .map(|param| param_submenu(song, names, base, param, host, midictl::param_name(param)))
                .collect(),
        })
        .collect();
    vec![MenuRow::Submenu { label: "Automate MIDI controller (CC, aftertouch, pitch bend)".into(), rows: groups }]
}

/// How many parameters one page of the plugin parameter menu holds.
pub const PLUGIN_PARAMETERS_PER_PAGE: usize = 64;

/// "Automate plugin parameter" (the names are the plugin's, truncated like JUCE's `getName(60)`):
/// numbered parameters, paged by 64 past the first page, capped where the MIDI parameters begin,
/// followed by the MIDI wrapper menu.
pub fn plugin_parameter_menu(
    song: &Song, names: &dyn EffectNamer, base: &AutomationTarget, host: ParameterMenuHost, parameter_names: &[String],
) -> Vec<MenuRow> {
    let count = parameter_names.len().min(midictl::CC_BASE.max(0) as usize);
    let labelled = |song: &Song, names: &dyn EffectNamer, i: usize| {
        let name: String = parameter_names[i].chars().take(60).collect();
        param_submenu(song, names, base, i as i32, host, format!("{}. {name}", i + 1))
    };
    let mut rows = Vec::new();
    if count == 0 {
        rows.push(MenuRow::Submenu {
            label: "Automate plugin parameter".into(),
            rows: vec![item("(the plugin exposes no parameters)", false, false, MenuAction::NoOp)],
        });
    } else if count > PLUGIN_PARAMETERS_PER_PAGE {
        let pages = (0..count)
            .step_by(PLUGIN_PARAMETERS_PER_PAGE)
            .map(|first| {
                let last = (first + PLUGIN_PARAMETERS_PER_PAGE).min(count);
                MenuRow::Submenu {
                    label: format!("Parameters {}-{last}", first + 1),
                    rows: (first..last).map(|i| labelled(song, names, i)).collect(),
                }
            })
            .collect();
        rows.push(MenuRow::Submenu { label: "Automate plugin parameter".into(), rows: pages });
    } else {
        rows.push(MenuRow::Submenu {
            label: "Automate plugin parameter".into(),
            rows: (0..count).map(|i| labelled(song, names, i)).collect(),
        });
    }
    rows.extend(midi_parameter_menu(song, names, base, host));
    rows
}

/// The Patcher surface node id (`patchSurface`): published surface controls count as node parameters.
pub const PATCH_SURFACE: i32 = -3;

/// "Automate Patcher parameter": the document's published parameters (node-less ones skipped, except
/// the surface's), numbered by their index in the published list; nothing when it publishes none.
pub fn patcher_parameter_menu(
    song: &Song, names: &dyn EffectNamer, base: &AutomationTarget, host: ParameterMenuHost, doc: &PatcherDoc,
) -> Vec<MenuRow> {
    let rows: Vec<MenuRow> = doc
        .published
        .iter()
        .enumerate()
        .filter(|(_, p)| !(p.node < 0 && p.node != PATCH_SURFACE))
        .map(|(k, p)| param_submenu(song, names, base, k as i32, host, format!("{}. {}", k + 1, p.name)))
        .collect();
    if rows.is_empty() {
        Vec::new()
    } else {
        vec![MenuRow::Submenu { label: "Automate Patcher parameter".into(), rows }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::flcurve;

    fn labels(rows: &[MenuRow]) -> Vec<String> {
        rows.iter()
            .filter_map(|r| match r {
                MenuRow::Header(t) => Some(format!("#{t}")),
                MenuRow::Item(i) => Some(i.label.clone()),
                MenuRow::Submenu { label, .. } => Some(label.clone()),
                MenuRow::Separator => None,
            })
            .collect()
    }

    #[test]
    fn the_point_menu_is_fls() {
        let rows = point_menu(1, 14, flcurve::HOLD, Some(0.5));
        let text = labels(&rows);
        assert_eq!(text[0], "#Point 2/14");
        assert_eq!(text[1], "Delete");
        assert_eq!(text[2], "#Mode");
        assert_eq!(text[3], flcurve::mode_name(flcurve::SMOOTH));
        assert_eq!(text[4], flcurve::mode_name(flcurve::HOLD));
        assert!(text.contains(&"Paste value".to_string()));
        assert!(text.contains(&"Whole curve".to_string()));
        // the mode rows: FL's order, the current one ticked, all enabled off the first point
        let modes: Vec<&MenuItem> = rows
            .iter()
            .filter_map(|r| if let MenuRow::Item(i) = r { i.action_is_mode().then_some(i) } else { None })
            .collect();
        assert_eq!(modes.len(), 13);
        assert_eq!(modes[0].label, flcurve::mode_name(flcurve::SMOOTH));
        assert!(modes[1].ticked);
        assert!(modes.iter().all(|m| m.enabled));
        // the first point: no mode, Delete only with another point, Paste only with a copied value
        let rows = point_menu(0, 1, -1, None);
        let items: Vec<&MenuItem> = rows.iter().filter_map(|r| if let MenuRow::Item(i) = r { Some(i) } else { None }).collect();
        assert!(!items[0].enabled);
        assert!(items.iter().filter(|i| i.action_is_mode()).all(|i| !i.enabled));
        assert!(!items.iter().find(|i| i.label == "Paste value").unwrap().enabled);
        // a second point: Delete is offered, the Mode block still is not (the first point ends no segment)
        let rows = point_menu(0, 2, -1, Some(0.0));
        let items: Vec<&MenuItem> = rows.iter().filter_map(|r| if let MenuRow::Item(i) = r { Some(i) } else { None }).collect();
        assert!(items[0].enabled);
        assert!(items.iter().filter(|i| i.action_is_mode()).all(|i| !i.enabled));
        // the Paste sentinel is -1: zero is a real copied value
        assert!(items.iter().find(|i| i.label == "Paste value").unwrap().enabled);
        let rows = point_menu(0, 2, -1, Some(-0.001));
        let items: Vec<&MenuItem> = rows.iter().filter_map(|r| if let MenuRow::Item(i) = r { Some(i) } else { None }).collect();
        assert!(!items.iter().find(|i| i.label == "Paste value").unwrap().enabled);
    }

    impl MenuItem {
        fn action_is_mode(&self) -> bool {
            matches!(self.action, MenuAction::SetMode(_))
        }
    }

    #[test]
    fn the_curve_menu() {
        let rows = curve_menu();
        assert_eq!(labels(&rows), vec!["Scale the values into a range...", "Flip the values upside down", "All segments straight"]);
    }

    #[test]
    fn the_lfo_options_tick_their_flags() {
        let rows = lfo_options_menu(0);
        let items: Vec<&MenuItem> = rows.iter().filter_map(|r| if let MenuRow::Item(i) = r { Some(i) } else { None }).collect();
        assert!(items[0].ticked); // bipolar tension
        assert!(!items[1].ticked); // not frozen
        let rows = lfo_options_menu(4 | 8);
        let items: Vec<&MenuItem> = rows.iter().filter_map(|r| if let MenuRow::Item(i) = r { Some(i) } else { None }).collect();
        assert!(!items[0].ticked);
        assert!(items[1].ticked);
    }

    #[test]
    fn the_dialogs() {
        let d = scale_values_dialog();
        assert_eq!(d.fields.len(), 2);
        assert_eq!((d.fields[0].id, d.fields[0].initial.as_str()), ("min", "0"));
        assert_eq!((d.fields[1].id, d.fields[1].initial.as_str()), ("max", "100"));
        let t = type_value_dialog(false, 0.5);
        assert_eq!(t.message, "Percent (0 to 100)");
        assert_eq!(t.fields[0].initial, "50.0");
        let t = type_value_dialog(true, 0.5);
        assert_eq!(t.message, "BPM");
        assert_eq!(t.fields[0].initial, format!("{:.2}", lynx_core::song::automation::tempo_from_value(0.5)));
    }

    #[test]
    fn scaling_values() {
        let close = |got: Vec<f32>, want: &[f32]| {
            assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6));
        };
        close(scaled_values(&[0.2, 0.4, 0.6], 0.0, 1.0), &[0.0, 0.5, 1.0]);
        close(scaled_values(&[0.2, 0.4], 0.5, 1.0), &[0.5, 1.0]);
        assert_eq!(scaled_values(&[0.3, 0.3], 0.2, 0.8), vec![0.2, 0.2]); // no span: the minimum
        assert!(scaled_values(&[], 0.0, 1.0).is_empty());
        // out of range inputs are clamped
        close(scaled_values(&[0.0, 1.0], -1.0, 2.0), &[0.0, 1.0]);
    }

    fn items(rows: &[MenuRow]) -> Vec<&MenuItem> {
        rows.iter().filter_map(|r| if let MenuRow::Item(i) = r { Some(i) } else { None }).collect()
    }

    fn submenu<'a>(rows: &'a [MenuRow], label: &str) -> &'a [MenuRow] {
        rows.iter()
            .find_map(|r| if let MenuRow::Submenu { label: l, rows } = r && l == label { Some(rows.as_slice()) } else { None })
            .unwrap_or_else(|| panic!("submenu {label:?}"))
    }

    #[test]
    fn the_parameter_menu_is_fls() {
        use crate::host::VariantEffectNames;
        use lynx_core::song::automation::{AutomationLink, AutomationTargetKind};
        use lynx_core::song::links::{ModRoute, Modulator};
        let mut song = Song::default();
        song.mixer.push(Default::default()); // the Master insert the target lives on
        let target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 0, ..Default::default() };
        song.set_initial_value(target, 0.7);
        song.automations.push(Default::default()); // a clip with no target: not this control's clip
        song.automations.push(lynx_core::song::automation::Automation {
            target,
            links: vec![AutomationLink { target, ..Default::default() }],
            ..Default::default()
        });
        // a live controller link for the same control: its submenu offers "Remove controller link"
        song.automations.push(lynx_core::song::automation::Automation {
            target,
            source: lynx_core::song::automation::AutomationLiveSource { track: 0, ..Default::default() },
            ..Default::default()
        });
        song.midi_links.push(lynx_core::song::links::MidiLink { cc: 74, target, ..Default::default() });
        let mut modulator: Modulator = Default::default();
        modulator.name = "LFO 1".into();
        modulator.routes.push(ModRoute { target, depth: 0.25, base: -1.0 });
        song.modulators.push(modulator);
        let host = ParameterMenuHost { current_known: true, piano_roll_handler: true, lanes_shown: true, global_link_cc: Some(11) };
        let rows = parameter_menu(&song, &VariantEffectNames, &target, true, host);
        let text = labels(&rows);
        assert_eq!(text[0], "#Automation");
        assert!(text.contains(&"#Remote control".to_string()));
        let menu = items(&rows);
        let by_label = |label: &str| menu.iter().find(|i| i.label == label).unwrap();
        assert!(by_label("Init song with this position").ticked);
        assert!(by_label("Delete initial value").enabled);
        assert!(by_label("Edit automation clip...").enabled);
        assert!(by_label("Unlink controller (CC 74)").label.starts_with("Unlink"));
        assert!(by_label("Remove global link (CC 11)").label.contains("CC 11"));
        // the internal controller submenu ticks the output this target already follows, and shows the clips
        let links = submenu(&rows, "Link to internal controller");
        assert!(items(links).iter().any(|i| i.label == "Remove controller link"));
        // LYNX's modulation block comes last, with the routed modulator ticked and signed
        let modulate = submenu(&rows, "Modulate with");
        let mods = items(modulate);
        assert_eq!(mods[0].label, "LFO 1  (+25%)");
        assert!(mods[0].ticked);
        assert_eq!(mods[1].label, "New LFO");
        assert_eq!(mods.last().unwrap().label, "Modulators...");

        // bare host: no piano roll row, no lane row, nothing ticked, no clip, no unlink rows
        let bare = parameter_menu(&Song::default(), &VariantEffectNames, &target, false, ParameterMenuHost::default());
        let bare = items(&bare);
        assert!(bare.iter().all(|i| i.label != "Edit events in piano roll" && i.label != "Automate in lane"));
        assert!(!bare.iter().find(|i| i.label == "Init song with this position").unwrap().enabled);
        assert!(!bare.iter().find(|i| i.label == "Edit automation clip...").unwrap().enabled);
        // the tempo gets no internal-controller submenu
        let tempo = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        let rows = parameter_menu(&song, &VariantEffectNames, &tempo, false, host);
        assert!(!labels(&rows).contains(&"Link to internal controller".to_string()));
    }

    #[test]
    fn the_controller_link_menu_states() {
        use crate::host::VariantEffectNames;
        use lynx_core::song::automation::AutomationTargetKind;
        let target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, ..Default::default() };
        // no outputs: the placeholder row, disabled
        let rows = controller_link_menu(&Song::default(), &VariantEffectNames, &target);
        let only = items(&rows);
        assert_eq!(only.len(), 1);
        assert!(!only[0].enabled && only[0].label.starts_with("(add an Envelope"));
        // a clip that drives the target ticks under its header, with no remove row (it is not live)
        let mut song = Song::default();
        song.automations.push(lynx_core::song::automation::Automation {
            name: "Vol clip".into(),
            links: vec![lynx_core::song::automation::AutomationLink { target, ..Default::default() }],
            ..Default::default()
        });
        let rows = controller_link_menu(&song, &VariantEffectNames, &target);
        assert!(labels(&rows).contains(&"#Automation clips".to_string()));
        let menu = items(&rows);
        let clip_row = menu.iter().find(|i| i.label == "Vol clip").unwrap();
        assert!(clip_row.ticked);
        assert!(items(&rows).iter().all(|i| i.label != "Remove controller link"));
    }

    #[test]
    fn the_midi_plugin_and_patcher_menus() {
        use crate::host::VariantEffectNames;
        use lynx_core::song::automation::AutomationTargetKind;
        use lynx_core::song::values::PatchParam;
        let song = Song::default();
        let base = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 2, slot: 1, ..Default::default() };
        let host = ParameterMenuHost::default();

        let groups = midi_parameter_groups();
        assert_eq!(groups.len(), 7);
        assert_eq!(groups[0].0, "MIDI CC 0-31");
        assert_eq!(groups[3].0, "MIDI CC 96-127");
        assert_eq!(groups[4].1.len(), 8);
        assert_eq!(groups[5].1.len(), 16);
        assert_eq!(groups[6].1.len(), 16);
        let midi = midi_parameter_menu(&song, &VariantEffectNames, &base, host);
        let groups_rows = submenu(&midi, "Automate MIDI controller (CC, aftertouch, pitch bend)");
        assert_eq!(groups_rows.len(), 7);
        let common = submenu(groups_rows, "Common controllers");
        assert_eq!(items(common).len(), 0); // each entry is a submenu, not an item
        assert_eq!(common.len(), 8);
        assert!(matches!(common[0], MenuRow::Submenu { .. }));

        // an empty plugin: the placeholder, then the MIDI menu
        let rows = plugin_parameter_menu(&song, &VariantEffectNames, &base, host, &[]);
        let params = submenu(&rows, "Automate plugin parameter");
        assert!(!items(params)[0].enabled);
        assert_eq!(rows.len(), 2);
        // a long list pages by 64 with numbered, 60-char-truncated names
        let names: Vec<String> = (0..130).map(|i| format!("ParameterNumber{i}WithALongNameThatKeepsGoingAndGoingAndGoing")).collect();
        let rows = plugin_parameter_menu(&song, &VariantEffectNames, &base, host, &names);
        let pages = submenu(&rows, "Automate plugin parameter");
        assert_eq!(pages.len(), 3);
        assert_eq!(labels(&pages)[0], "Parameters 1-64");
        assert_eq!(labels(&pages)[2], "Parameters 129-130");
        let first_page = submenu(pages, "Parameters 1-64");
        assert_eq!(first_page.len(), 64);
        if let MenuRow::Submenu { label, .. } = &first_page[0] {
            assert!(label.starts_with("1. ParameterNumber0"), "{label}");
            assert!(label.chars().count() <= 63, "{label}");
        } else {
            panic!("a numbered submenu");
        }
        // at most CC_BASE parameters (the MIDI ones start there)
        let many: Vec<String> = vec!["P".into(); (midictl::CC_BASE as usize) + 10];
        let rows = plugin_parameter_menu(&song, &VariantEffectNames, &base, host, &many);
        let pages = submenu(&rows, "Automate plugin parameter");
        let total: usize = pages.iter().map(|p| if let MenuRow::Submenu { rows, .. } = p { rows.len() } else { 0 }).sum();
        assert_eq!(total, midictl::CC_BASE as usize);

        // Patcher: node-less entries skipped except the surface's, numbered by published index
        let mut doc = PatcherDoc::default();
        doc.published = vec![
            PatchParam { node: -1, name: "Hidden".into(), ..Default::default() },
            PatchParam { node: 4, name: "Cutoff".into(), ..Default::default() },
            PatchParam { node: PATCH_SURFACE, name: "Macro".into(), ..Default::default() },
        ];
        assert!(patcher_parameter_menu(&song, &VariantEffectNames, &base, host, &PatcherDoc::default()).is_empty());
        let rows = patcher_parameter_menu(&song, &VariantEffectNames, &base, host, &doc);
        let published = submenu(&rows, "Automate Patcher parameter");
        assert_eq!(published.len(), 2);
        if let MenuRow::Submenu { label, .. } = &published[0] {
            assert_eq!(label, "2. Cutoff");
        } else {
            panic!("a numbered submenu");
        }
    }

    #[test]
    fn the_notice_and_rename_dialogs() {
        let notice = add_mode_notice_dialog();
        assert_eq!(notice.title, ADD_MODE_NOTICE_TITLE);
        assert_eq!(notice.toggle.as_deref(), Some(ADD_MODE_NOTICE_HIDE_LABEL));
        assert_eq!(notice.cancel, "");
        assert!(notice.fields.is_empty());
        assert!(add_mode_notice_visible(""));
        assert!(add_mode_notice_visible("somethingElse=1\n"));
        assert!(!add_mode_notice_visible(hide_add_mode_notice_line().as_str()));
        assert!(!add_mode_notice_visible("x=1\nhideAddModeNotice=1\n"));
        let rename = rename_dialog("LFO 1");
        assert_eq!(rename.title, "Rename");
        assert_eq!(rename.fields[0].initial, "LFO 1");
        assert_eq!(rename.toggle, None);
    }

    #[test]
    fn the_panel_constants() {
        assert_eq!(button_bounds(0), (76, 0, 22, 20));
        assert_eq!(button_bounds(6), (76 + 6 * 22, 0, 22, 20));
        assert_eq!(BUTTON_HINTS.len(), 7);
        assert!(BUTTON_HINTS[5].starts_with("Convert"));
        assert_eq!(PANEL_HEIGHT, 90);
        // JUCE's Rectangle::contains: the left / top edge is inside, the right / bottom edge is not
        assert_eq!(button_at(76, 0), Some(0));
        assert_eq!(button_at(76 + 21, 19), Some(0));
        assert_eq!(button_at(76 + 22, 0), Some(1));
        assert_eq!(button_at(76, 20), None);
        assert_eq!(button_at(75, 0), None);
        assert_eq!(button_at(76, -1), None);
        assert_eq!(button_at(76 + 7 * 22, 0), None);
    }

    #[test]
    fn modulation_menu_follows_the_target_and_the_routes() {
        use lynx_core::song::automation::AutomationTargetKind;
        use lynx_core::song::links::{ModRoute, Modulator};
        // nothing that cannot be modulated gets the block
        for kind in [AutomationTargetKind::None, AutomationTargetKind::Tempo, AutomationTargetKind::ModulatorMacro] {
            assert!(modulation_menu(&Song::default(), &AutomationTarget { kind, ..Default::default() }).is_empty(), "{kind:?}");
        }
        let mut song = Song::default();
        song.channels.push(Default::default());
        let target = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, ..Default::default() };
        // no modulators: the separator, then the 8 new-kind rows and the window row
        let rows = modulation_menu(&song, &target);
        assert_eq!(rows[0], MenuRow::Separator);
        let sub = submenu(&rows, "Modulate with");
        assert_eq!(labels(sub).last().unwrap(), "Modulators...");
        assert_eq!(items(sub).iter().filter(|i| i.label.starts_with("New ")).count(), crate::modulation::KIND_NAMES.len());
        assert!(items(sub).iter().all(|i| !i.ticked));
        // a routed modulator is ticked with its signed depth; an unrouted one is not
        let mut routed: Modulator = Default::default();
        routed.name = "LFO 1".into();
        routed.routes.push(ModRoute { target, depth: -0.5, base: -1.0 });
        let mut free: Modulator = Default::default();
        free.name = "LFO 2".into();
        song.modulators.push(routed);
        song.modulators.push(free);
        let rows = modulation_menu(&song, &target);
        let mods = items(submenu(&rows, "Modulate with"));
        assert_eq!(mods[0].label, "LFO 1  (-50%)");
        assert!(mods[0].ticked);
        assert_eq!(mods[0].action, MenuAction::ToggleModulatorRoute(0));
        assert_eq!(mods[1].label, "LFO 2");
        assert!(!mods[1].ticked);
        assert_eq!(mods[1].action, MenuAction::ToggleModulatorRoute(1));
        assert!(matches!(mods[2].action, MenuAction::NewModulator(0)));
    }

    #[test]
    fn plugin_paging_starts_after_a_full_page() {
        use crate::host::VariantEffectNames;
        use lynx_core::song::automation::AutomationTargetKind;
        let song = Song::default();
        let base = AutomationTarget { kind: AutomationTargetKind::EffectParam, ..Default::default() };
        let host = ParameterMenuHost::default();
        // exactly one page: the parameters are listed directly
        let full: Vec<String> = (0..PLUGIN_PARAMETERS_PER_PAGE).map(|i| format!("P{i}")).collect();
        let rows = plugin_parameter_menu(&song, &VariantEffectNames, &base, host, &full);
        let direct = submenu(&rows, "Automate plugin parameter");
        assert_eq!(direct.len(), PLUGIN_PARAMETERS_PER_PAGE);
        assert!(direct.iter().all(|r| matches!(r, MenuRow::Submenu { .. })));
        // one more: two pages, the second holding only the last parameter
        let mut over = full;
        over.push("P64".into());
        let rows = plugin_parameter_menu(&song, &VariantEffectNames, &base, host, &over);
        let pages = submenu(&rows, "Automate plugin parameter");
        assert_eq!(labels(&pages), vec!["Parameters 1-64", "Parameters 65-65"]);
        assert_eq!(submenu(&pages, "Parameters 65-65").len(), 1);
    }
}
