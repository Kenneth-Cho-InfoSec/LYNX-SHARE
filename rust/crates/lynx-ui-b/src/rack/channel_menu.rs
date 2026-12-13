//! Port of the Channel Rack's channel menu in `src/ui/ChannelRackComponent.cpp` (`buildChannelMenu`) as data: the
//! items, their enabled / checked state and their submenus. The host turns an [`Action`] into the engine call and a
//! [`MenuEntry`] into a `juce::PopupMenu` item. The engine-dependent submenus (Insert / Replace instruments, MIDI
//! input devices, plugin parameters) are the host's and are not modelled.

use lynx_core::song::pattern::{ChannelLoop, Pattern};
use lynx_core::song::values::ArpSettings;
use lynx_core::song::Song;

use super::freeze;
use super::loops;
use super::ops;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    OpenPianoRoll,
    EditInTracker,
    ToggleGraphEditor,
    Rename,
    RandomColour,
    ChangeColour,
    ChangeIcon,
    ToggleSoloLock,
    LoadSample,
    AnalyseSample,
    ToggleCutItself,
    Freeze,
    Unfreeze,
    Refreeze,
    Deactivate,
    Clone,
    CopyChannels,
    PasteChannels,
    Delete,
    AssignInstrumentTrack,
    UnassignInstrumentTrack,
    SamplerSettings,
    Pitch,
    EditSample,
    Slice,
    UndoSlice,
    SliceToDrumRack,
    SynthSettings,
    ChannelSettings,
    Misc,
    OpenPluginEditor,
    ReloadPlugin,
    ArpDirection(i32),
    ArpRange(i32),
    ArpSpeed(i32),
    ArpGate(i32),
    ArpRepeat(i32),
    CutSteps,
    CopySteps,
    PasteSteps,
    FillEach(i32),
    AdvancedFill,
    RotateLeft,
    RotateRight,
    BurnMidiCurrent,
    BurnMidiNew,
    LoopNoLoop,
    LoopStep,
    LoopBeat,
    LoopBar,
    LoopNextBeat,
    LoopNextBar,
    BurnToPattern,
    CreateSampledInstrument,
    SwingMix,
    ClearNotesInPattern,
    MoveUp,
    MoveDown,
    RouteToFreeMixerTrack,
    SortByName,
    SortByColour,
    SortByInsert,
    SortByType,
    SelectUnused,
    GroupSelected,
    TransposeSelected,
    UnlockMidi,
    /// A MIDI input device's "Any MIDI channel" (the device name).
    MidiAnyChannel(String),
    /// A MIDI input device's MIDI channel (the device name, 1..16).
    MidiChannel(String, i32),
    /// An engine command the host named (an instrument, a plugin parameter...).
    Command(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
    pub checked: bool,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Header { title: String, subtitle: String, colour: Option<u32> },
    Item(MenuItem),
    Separator,
    Submenu { label: String, items: Vec<MenuItem> },
}

/// A MIDI input device the rack can receive notes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiDevice {
    pub name: String,
    /// The MIDI channels it offers (1..16).
    pub channels: Vec<i32>,
}

/// The engine data the menu's submenus need. The host implements it over the audio engine; this crate only lays
/// the items out and decides their enabled / checked state. An empty answer leaves the submenu out.
pub trait MenuHost {
    /// "Insert": the instruments and plugins to add as a new channel.
    fn insert_items(&self) -> Vec<MenuItem> {
        Vec::new()
    }
    /// "Replace": the instruments that can replace this channel's.
    fn replace_items(&self, _channel: i32) -> Vec<MenuItem> {
        Vec::new()
    }
    /// The MIDI inputs, for "Receive notes from".
    fn midi_devices(&self) -> Vec<MidiDevice> {
        Vec::new()
    }
    /// A plugin channel's parameters.
    fn plugin_parameters(&self, _channel: i32) -> Vec<MenuItem> {
        Vec::new()
    }
}

/// What the menu reads: the song, the channel and the rack's state.
pub struct MenuState<'a> {
    pub song: &'a Song,
    pub channel: i32,
    pub selected_count: i32,
    pub graph_lanes: bool,
    pub can_paste_steps: bool,
    pub can_paste_channels: bool,
    pub plugin_down: bool,
    pub has_instrument_track: bool,
}

fn item(label: impl Into<String>, enabled: bool, checked: bool, action: Action) -> MenuEntry {
    MenuEntry::Item(MenuItem { label: label.into(), enabled, checked, action })
}

fn sub(label: impl Into<String>, items: Vec<MenuItem>) -> MenuEntry {
    MenuEntry::Submenu { label: label.into(), items }
}

fn plain(label: impl Into<String>, action: Action) -> MenuItem {
    MenuItem { label: label.into(), enabled: true, checked: false, action }
}

/// The arpeggiator submenu.
pub fn arp_menu(arp: &ArpSettings) -> Vec<MenuItem> {
    let mut out = Vec::new();
    for (d, name) in ["Off", "Up", "Down", "Up and down", "Random"].iter().enumerate() {
        out.push(MenuItem { label: (*name).into(), enabled: true, checked: arp.direction == d as i32, action: Action::ArpDirection(d as i32) });
    }
    out.push(MenuItem { label: "Range".into(), enabled: true, checked: false, action: Action::ArpRange(arp.range) });
    for o in 1..=4 {
        out.push(MenuItem {
            label: if o == 1 { "1 octave".into() } else { format!("{o} octaves") },
            enabled: true,
            checked: arp.range == o,
            action: Action::ArpRange(o),
        });
    }
    let speeds = [("1/4", 1.0f32), ("1/8", 0.5), ("1/8 triplet", 1.0 / 3.0), ("1/16", 0.25), ("1/16 triplet", 1.0 / 6.0), ("1/32", 0.125)];
    for (name, beats) in speeds {
        out.push(MenuItem {
            label: name.into(),
            enabled: true,
            checked: (arp.step_beats - beats).abs() < 1e-4,
            action: Action::ArpSpeed((beats * 1000.0) as i32),
        });
    }
    for g in [10, 25, 50, 75, 100] {
        out.push(MenuItem {
            label: format!("{g}%"),
            enabled: true,
            checked: (arp.gate - g as f32 / 100.0).abs() < 1e-4,
            action: Action::ArpGate(g),
        });
    }
    for n in 1..=4 {
        out.push(MenuItem { label: format!("{n}x"), enabled: true, checked: arp.repeat == n, action: Action::ArpRepeat(n) });
    }
    out
}

/// The Loop point submenu: the channel's setting in the active pattern.
pub fn loop_menu(pattern: &Pattern, channel: i32) -> Vec<MenuItem> {
    let setting = loops::stored_setting(pattern, channel);
    let mut out = Vec::new();
    out.push(MenuItem { label: "Don't loop".into(), enabled: true, checked: setting == ChannelLoop::DONT_LOOP && pattern.loop_on, action: Action::LoopNoLoop });
    out.push(MenuItem { label: "Step".into(), enabled: true, checked: pattern.loop_on && setting == ChannelLoop::NEXT_STEP, action: Action::LoopStep });
    out.push(MenuItem { label: "Beat".into(), enabled: true, checked: pattern.loop_on && setting == ChannelLoop::NEXT_BEAT, action: Action::LoopBeat });
    out.push(MenuItem { label: "Bar".into(), enabled: true, checked: pattern.loop_on && setting == ChannelLoop::NEXT_BAR, action: Action::LoopBar });
    out.push(MenuItem { label: "Set to next beat".into(), enabled: true, checked: false, action: Action::LoopNextBeat });
    out.push(MenuItem { label: "Set to next bar".into(), enabled: true, checked: false, action: Action::LoopNextBar });
    // "Burn to pattern": only while the channel loops
    let length = pattern.effective_length(Default::default());
    let setting = loops::effective_setting(pattern, channel);
    let loops_now = setting != ChannelLoop::DONT_LOOP
        && {
            let l = loops::loop_length(pattern, channel, setting, length, Default::default());
            l > 0 && l < length
        };
    out.push(MenuItem { label: "Burn to pattern".into(), enabled: loops_now, checked: false, action: Action::BurnToPattern });
    out
}

/// "Receive notes from": the Unlock item, then every MIDI device with its channel submenu.
pub fn receive_menu(receive_from: &str, receive_channel: i32, devices: &[MidiDevice]) -> Vec<MenuItem> {
    let mut out = vec![MenuItem {
        label: "Unlock".into(),
        enabled: !receive_from.is_empty(),
        checked: false,
        action: Action::UnlockMidi,
    }];
    for d in devices {
        let mut channels = vec![MenuItem {
            label: "Any MIDI channel".into(),
            enabled: true,
            checked: receive_from == d.name && receive_channel == 0,
            action: Action::MidiAnyChannel(d.name.clone()),
        }];
        for &m in &d.channels {
            channels.push(MenuItem {
                label: format!("MIDI channel {m}"),
                enabled: true,
                checked: receive_from == d.name && receive_channel == m,
                action: Action::MidiChannel(d.name.clone(), m),
            });
        }
        // the submenu is ticked when this device is the one locked to
        out.push(MenuItem {
            label: d.name.clone(),
            enabled: true,
            checked: receive_from == d.name,
            action: Action::Command(format!("receive:{}", d.name)),
        });
        out.extend(channels);
    }
    if !receive_from.is_empty() && !devices.iter().any(|d| d.name == receive_from) {
        out.push(MenuItem { label: format!("{receive_from} (not connected)"), enabled: false, checked: true, action: Action::Command("receive:none".into()) });
    }
    if devices.is_empty() {
        out.push(MenuItem { label: "No MIDI input device".into(), enabled: false, checked: false, action: Action::Command("receive:none".into()) });
    }
    out
}

/// The channel menu with the host's engine-dependent submenus.
pub fn build_channel_menu_with_host(st: &MenuState, host: &dyn MenuHost) -> Vec<MenuEntry> {
    let mut menu = build_channel_menu(st);
    if st.channel < 0 || st.channel as usize >= st.song.channels.size() {
        return menu;
    }
    let c = &st.song.channels[st.channel as usize];
    let insert = host.insert_items();
    if !insert.is_empty() {
        menu.push(sub("Insert", insert));
    }
    let replace = host.replace_items(st.channel);
    if !replace.is_empty() {
        menu.push(sub("Replace", replace));
    }
    let devices = host.midi_devices();
    menu.push(sub(
        if c.receive_from.is_empty() { "Receive notes from".to_string() } else { "Receive notes from (locked)".to_string() },
        receive_menu(&c.receive_from, c.receive_midi_channel, &devices),
    ));
    if c.instrument == lynx_core::song::channel::InstrumentKind::Plugin {
        let params = host.plugin_parameters(st.channel);
        if !params.is_empty() {
            menu.push(sub("Plugin parameters", params));
        }
    }
    menu
}

/// The menu's presentation seam: the host turns the entries into a `juce::PopupMenu` and hands back the
/// chosen item's action (None = dismissed). [`RecordingPresenter`] is the fake for tests and headless use.
pub trait MenuPresenter {
    fn present(&mut self, entries: &[MenuEntry]) -> Option<Action>;
}

/// Every item of the menu, submenus included, in order.
pub fn flatten_items(entries: &[MenuEntry]) -> Vec<MenuItem> {
    let mut out = Vec::new();
    for e in entries {
        match e {
            MenuEntry::Item(i) => out.push(i.clone()),
            MenuEntry::Submenu { items, .. } => out.extend(items.iter().cloned()),
            _ => {}
        }
    }
    out
}

/// Runs a menu on the host and returns the action the user picked.
pub fn run_menu(entries: &[MenuEntry], presenter: &mut dyn MenuPresenter) -> Option<Action> {
    presenter.present(entries)
}

/// A fake presenter: records the labels it was shown and answers with a canned choice (by label).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordingPresenter {
    pub shown: Vec<String>,
    pub menus: usize,
    /// The label to "click"; empty = dismiss.
    pub choose: String,
}

impl MenuPresenter for RecordingPresenter {
    fn present(&mut self, entries: &[MenuEntry]) -> Option<Action> {
        self.menus += 1;
        let items = flatten_items(entries);
        self.shown = items.iter().map(|i| i.label.clone()).collect();
        if self.choose.is_empty() {
            return None;
        }
        items.into_iter().find(|i| i.label == self.choose && i.enabled).map(|i| i.action)
    }
}

/// The channel menu, top to bottom.
pub fn build_channel_menu(st: &MenuState) -> Vec<MenuEntry> {
    let song = st.song;
    let channel = st.channel;
    if channel < 0 || channel as usize >= song.channels.size() {
        return Vec::new();
    }
    let c = &song.channels[channel as usize];
    let count = song.channels.size() as i32;
    let selected = st.selected_count.max(1);
    let frozen = c.freeze.on();
    let several = selected > 1;
    let (freeze_label, unfreeze_label, refreeze_label) = freeze::menu_labels(frozen, several);
    let pattern = song.patterns.get(song.current_pattern.max(0) as usize);
    let mut out = Vec::new();
    out.push(MenuEntry::Header {
        title: "Channel".into(),
        subtitle: c.name.clone(),
        colour: if c.colour != 0 { Some(c.colour) } else { None },
    });
    out.push(item("Piano Roll\tF7", true, false, Action::OpenPianoRoll));
    out.push(item("Edit in tracker", true, false, Action::EditInTracker));
    out.push(item("Graph editor\tCtrl+K", true, st.graph_lanes, Action::ToggleGraphEditor));
    out.push(MenuEntry::Separator);
    out.push(item("Rename, color and icon...\tF2", true, false, Action::Rename));
    out.push(item("Change color", true, false, Action::ChangeColour));
    out.push(item("Random color", true, false, Action::RandomColour));
    out.push(item("Change icon...", true, false, Action::ChangeIcon));
    out.push(item("Lock active/mute state\tShift+click", true, c.solo_lock, Action::ToggleSoloLock));
    out.push(MenuEntry::Separator);
    out.push(item("Load sample...", c.instrument != lynx_core::song::channel::InstrumentKind::AudioClip, false, Action::LoadSample));
    if !c.sample_path.is_empty() {
        out.push(item("Analyse sample...", true, false, Action::AnalyseSample));
    }
    out.push(item("Cut itself", true, ops::channel_cuts_itself(c), Action::ToggleCutItself));
    out.push(MenuEntry::Separator);
    if frozen {
        out.push(item(unfreeze_label, true, false, Action::Unfreeze));
        out.push(item(refreeze_label, true, false, Action::Refreeze));
    } else {
        out.push(item(freeze_label, true, false, Action::Freeze));
    }
    out.push(item(if c.deactivated { "Reactivate" } else { "Deactivate" }, true, c.deactivated, Action::Deactivate));
    out.push(item(if selected > 1 { format!("Clone {selected} channels") } else { "Clone\tAlt+C".into() }, true, false, Action::Clone));
    out.push(item(if selected > 1 { format!("Copy {selected} channels") } else { "Copy channel".into() }, true, false, Action::CopyChannels));
    out.push(item("Paste channels", st.can_paste_channels, false, Action::PasteChannels));
    out.push(item(
        if selected > 1 { format!("Delete {selected} channels\tAlt+Del") } else { "Delete...\tAlt+Del".into() },
        if selected > 1 { selected < count } else { count > 1 },
        false,
        Action::Delete,
    ));
    out.push(MenuEntry::Separator);
    if st.has_instrument_track {
        out.push(item("Unassign from instrument track", true, false, Action::UnassignInstrumentTrack));
    } else {
        out.push(item("Assign to new instrument track", true, false, Action::AssignInstrumentTrack));
    }
    out.push(MenuEntry::Separator);
    use lynx_core::song::channel::InstrumentKind as K;
    match c.instrument {
        K::Sampler => {
            out.push(item("Sampler settings (pitch, envelope, reverse)...", true, false, Action::SamplerSettings));
            out.push(item("Pitch... (semitones, cents, keep length)", !c.sample_path.is_empty() || !c.zones.is_empty(), false, Action::Pitch));
            out.push(item("Edit the sample in the audio editor...", !c.sample_path.is_empty(), false, Action::EditSample));
            if c.sampler.slices.is_empty() {
                out.push(item("Slice sample (slicer): one slice per key and a pattern with the loop", true, false, Action::Slice));
            } else {
                out.push(item(format!("Undo slices ({})", c.sampler.slices.len()), true, false, Action::UndoSlice));
            }
            out.push(item("Slice to Drum Rack", !c.sample_path.is_empty() && c.zones.is_empty(), false, Action::SliceToDrumRack));
        }
        K::AudioClip => out.push(item("Pitch... (semitones, cents, keep length)", !c.sample_path.is_empty(), false, Action::Pitch)),
        K::Synth => out.push(item("Synth settings (oscillators, envelope, filter)...", true, false, Action::SynthSettings)),
        _ => out.push(item("Channel settings...", true, false, Action::ChannelSettings)),
    }
    out.push(item("Miscellaneous functions (polyphony, cut groups, arpeggiator)...", true, false, Action::Misc));
    if c.instrument == K::Plugin {
        out.push(item("Open plugin editor", true, false, Action::OpenPluginEditor));
        if st.plugin_down {
            out.push(item("Reload crashed plugin", true, false, Action::ReloadPlugin));
        }
    }
    out.push(sub(if arp_on(&c.arp) { "Arpeggiator (on)" } else { "Arpeggiator" }, arp_menu(&c.arp)));
    out.push(MenuEntry::Separator);
    out.push(item("Cut\tCtrl+X", true, false, Action::CutSteps));
    out.push(item("Copy\tCtrl+C", true, false, Action::CopySteps));
    out.push(item("Paste\tCtrl+V", st.can_paste_steps, false, Action::PasteSteps));
    out.push(MenuEntry::Separator);
    out.push(item("Fill each 2 steps", true, false, Action::FillEach(2)));
    out.push(item("Fill each 4 steps", true, false, Action::FillEach(4)));
    out.push(item("Fill each 8 steps", true, false, Action::FillEach(8)));
    out.push(item("Advanced fill...", true, false, Action::AdvancedFill));
    out.push(MenuEntry::Separator);
    out.push(item("Rotate left\tShift+Ctrl+Left", true, false, Action::RotateLeft));
    out.push(item("Rotate right\tShift+Ctrl+Right", true, false, Action::RotateRight));
    out.push(MenuEntry::Separator);
    out.push(sub("Burn MIDI to", vec![plain("Current pattern", Action::BurnMidiCurrent), plain("New pattern", Action::BurnMidiNew)]));
    if let Some(p) = pattern {
        let setting = loops::stored_setting(p, channel);
        out.push(sub(
            if setting > 0 && p.loop_on { format!("Loop point ({setting} steps)") } else { "Loop point".into() },
            loop_menu(p, channel),
        ));
    }
    out.push(item(
        "Create sampled instrument...",
        c.instrument != K::AudioClip && c.instrument != K::Controller,
        false,
        Action::CreateSampledInstrument,
    ));
    out.push(MenuEntry::Separator);
    out.push(item(format!("Swing mix ({})...", (c.swing_mix * 100.0).round() as i32), true, false, Action::SwingMix));
    out.push(item("Clear notes in this pattern", true, false, Action::ClearNotesInPattern));
    out.push(MenuEntry::Separator);
    out.push(item("Move up\tAlt+Up", st.selected_count == 0 || song.channels.iter().enumerate().any(|(i, _)| i as i32 > 0), false, Action::MoveUp));
    out.push(item("Move down\tAlt+Down", true, false, Action::MoveDown));
    out.push(item("Route to free mixer track\tCtrl+L", true, false, Action::RouteToFreeMixerTrack));
    out.push(sub(
        "Sort channels",
        vec![
            plain("By name", Action::SortByName),
            plain("By color", Action::SortByColour),
            plain("By mixer insert", Action::SortByInsert),
            plain("By type", Action::SortByType),
        ],
    ));
    out.push(item("Select unused channels", true, false, Action::SelectUnused));
    out.push(item("Group selected...\tAlt+G", true, false, Action::GroupSelected));
    out.push(item("Transpose selected...", true, false, Action::TransposeSelected));
    out
}

fn arp_on(arp: &ArpSettings) -> bool {
    arp.direction != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    fn song() -> Song {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "Kick".into(), colour: 0xff112233, uid: 1, ..Default::default() });
        s.channels.push(ChannelDef { name: "Bass".into(), uid: 2, ..Default::default() });
        s.patterns.push(Pattern::default());
        s
    }

    fn find<'a>(entries: &'a [MenuEntry], action: Action) -> Option<&'a MenuItem> {
        entries.iter().find_map(|e| match e {
            MenuEntry::Item(i) if i.action == action => Some(i),
            _ => None,
        })
    }

    #[test]
    fn header_and_main_items() {
        let s = song();
        let st = MenuState {
            song: &s,
            channel: 0,
            selected_count: 1,
            graph_lanes: true,
            can_paste_steps: false,
            can_paste_channels: false,
            plugin_down: false,
            has_instrument_track: false,
        };
        let menu = build_channel_menu(&st);
        assert_eq!(menu[0], MenuEntry::Header { title: "Channel".into(), subtitle: "Kick".into(), colour: Some(0xff112233) });
        assert!(find(&menu, Action::ToggleGraphEditor).unwrap().checked);
        assert!(!find(&menu, Action::PasteChannels).unwrap().enabled);
        assert_eq!(find(&menu, Action::Clone).unwrap().label, "Clone\tAlt+C");
        assert!(find(&menu, Action::Delete).unwrap().enabled);
        assert_eq!(find(&menu, Action::Freeze).unwrap().label, "Freeze");
        assert!(find(&menu, Action::Unfreeze).is_none());
        assert_eq!(find(&menu, Action::MoveDown).unwrap().enabled, true);
    }

    #[test]
    fn a_frozen_channel_offers_unfreeze_and_refreeze() {
        let mut s = song();
        s.channels[0].freeze.stems.push(Default::default());
        let st = MenuState {
            song: &s,
            channel: 0,
            selected_count: 1,
            graph_lanes: false,
            can_paste_steps: true,
            can_paste_channels: true,
            plugin_down: false,
            has_instrument_track: true,
        };
        let menu = build_channel_menu(&st);
        assert!(find(&menu, Action::Freeze).is_none());
        assert_eq!(find(&menu, Action::Unfreeze).unwrap().label, "Unfreeze");
        assert_eq!(find(&menu, Action::Refreeze).unwrap().label, "Re-freeze");
        assert!(find(&menu, Action::PasteChannels).unwrap().enabled);
        assert_eq!(find(&menu, Action::AssignInstrumentTrack), None);
        assert!(find(&menu, Action::UnassignInstrumentTrack).is_some());
    }

    #[test]
    fn delete_needs_a_channel_left_and_the_kind_picks_the_settings() {
        let mut s = song();
        let st = MenuState {
            song: &s,
            channel: 0,
            selected_count: 2,
            graph_lanes: false,
            can_paste_steps: false,
            can_paste_channels: false,
            plugin_down: false,
            has_instrument_track: false,
        };
        assert!(!find(&build_channel_menu(&st), Action::Delete).unwrap().enabled);
        s.channels[0].instrument = lynx_core::song::channel::InstrumentKind::Sampler;
        let menu = build_channel_menu(&MenuState {
            song: &s,
            channel: 0,
            selected_count: 1,
            graph_lanes: false,
            can_paste_steps: false,
            can_paste_channels: false,
            plugin_down: false,
            has_instrument_track: false,
        });
        assert!(find(&menu, Action::SamplerSettings).is_some());
        assert!(find(&menu, Action::SynthSettings).is_none());
        assert!(find(&menu, Action::Slice).is_some());
        s.channels[0].sampler.slices.push(0.5);
        let menu = build_channel_menu(&MenuState { song: &s, channel: 0, selected_count: 1, graph_lanes: false, can_paste_steps: false, can_paste_channels: false, plugin_down: false, has_instrument_track: false });
        assert!(find(&menu, Action::UndoSlice).is_some());
    }

    #[test]
    fn the_arp_and_loop_submenus_follow_their_state() {
        let mut arp = ArpSettings::default();
        arp.direction = 2;
        arp.range = 3;
        let items = arp_menu(&arp);
        assert!(items.iter().any(|i| i.action == Action::ArpDirection(2) && i.checked));
        assert!(items.iter().any(|i| i.action == Action::ArpRange(3) && i.checked));

        let mut p = Pattern::default();
        p.length_ticks = 4 * 960;
        p.loop_on = true;
        p.notes.push(lynx_core::song::Note { channel: 0, start: 0, length: 240, key: 60, ..Default::default() });
        loops::set_setting(&mut p, 0, 4);
        let items = loop_menu(&p, 0);
        assert!(items.iter().any(|i| i.action == Action::BurnToPattern && i.enabled));
        assert!(!items.iter().any(|i| i.action == Action::LoopNoLoop && i.checked));
    }

    struct TestHost;

    impl MenuHost for TestHost {
        fn insert_items(&self) -> Vec<MenuItem> {
            vec![MenuItem { label: "3x Osc".into(), enabled: true, checked: false, action: Action::Command("insert:3xOsc".into()) }]
        }
        fn replace_items(&self, _: i32) -> Vec<MenuItem> {
            vec![MenuItem { label: "Sampler".into(), enabled: true, checked: false, action: Action::Command("replace:sampler".into()) }]
        }
        fn midi_devices(&self) -> Vec<MidiDevice> {
            vec![MidiDevice { name: "Keys".into(), channels: vec![1, 2] }, MidiDevice { name: "Pads".into(), channels: vec![10] }]
        }
        fn plugin_parameters(&self, _: i32) -> Vec<MenuItem> {
            vec![MenuItem { label: "Cutoff".into(), enabled: true, checked: false, action: Action::Command("param:cutoff".into()) }]
        }
    }

    #[test]
    fn the_receive_submenu_follows_the_lock() {
        let devices = vec![MidiDevice { name: "Keys".into(), channels: vec![1, 2] }];
        let items = receive_menu("", 0, &devices);
        assert_eq!(items[0].label, "Unlock");
        assert!(!items[0].enabled);
        assert!(items.iter().any(|i| i.label == "Any MIDI channel" && !i.checked));
        assert!(items.iter().any(|i| i.label == "MIDI channel 1" && !i.checked));
        let items = receive_menu("Keys", 2, &devices);
        assert!(items[0].enabled);
        assert!(items.iter().any(|i| i.label == "MIDI channel 2" && i.checked));
        assert!(items.iter().any(|i| i.label == "Keys" && i.checked));
        let items = receive_menu("Gone", 0, &devices);
        assert!(items.iter().any(|i| i.label == "Gone (not connected)" && !i.enabled && i.checked));
        let items = receive_menu("", 0, &[]);
        assert!(items.iter().any(|i| i.label == "No MIDI input device" && !i.enabled));
    }

    #[test]
    fn the_host_adds_insert_replace_midi_and_parameters() {
        let mut s = song();
        s.channels[0].instrument = lynx_core::song::channel::InstrumentKind::Plugin;
        s.channels[0].receive_from = "Keys".into();
        s.channels[0].receive_midi_channel = 1;
        let st = MenuState {
            song: &s,
            channel: 0,
            selected_count: 1,
            graph_lanes: false,
            can_paste_steps: false,
            can_paste_channels: false,
            plugin_down: false,
            has_instrument_track: false,
        };
        let menu = build_channel_menu_with_host(&st, &TestHost);
        let submenu = |label: &str| {
            menu.iter().find_map(|e| match e {
                MenuEntry::Submenu { label: l, items } if l == label => Some(items.clone()),
                _ => None,
            })
        };
        assert_eq!(submenu("Insert").unwrap()[0].label, "3x Osc");
        assert_eq!(submenu("Replace").unwrap()[0].label, "Sampler");
        assert_eq!(submenu("Plugin parameters").unwrap()[0].label, "Cutoff");
        let receive = submenu("Receive notes from (locked)").unwrap();
        assert!(receive.iter().any(|i| i.label == "MIDI channel 1" && i.checked));
        assert!(receive.iter().any(|i| i.label == "Pads"));

        // an empty host leaves the submenus out
        struct EmptyHost;
        impl MenuHost for EmptyHost {}
        let menu = build_channel_menu_with_host(&st, &EmptyHost);
        assert!(!menu.iter().any(|e| matches!(e, MenuEntry::Submenu { label, .. } if label == "Insert")));
        assert!(menu.iter().any(|e| matches!(e, MenuEntry::Submenu { label, .. } if label == "Receive notes from (locked)")));
    }

    #[test]
    fn a_menu_runs_on_the_presenter_and_returns_the_pick() {
        let s = song();
        let st = MenuState {
            song: &s,
            channel: 0,
            selected_count: 1,
            graph_lanes: false,
            can_paste_steps: false,
            can_paste_channels: false,
            plugin_down: false,
            has_instrument_track: false,
        };
        let menu = build_channel_menu(&st);
        let mut fake = RecordingPresenter { choose: "Freeze".into(), ..Default::default() };
        assert_eq!(run_menu(&menu, &mut fake), Some(Action::Freeze));
        assert_eq!(fake.menus, 1);
        assert!(fake.shown.iter().any(|l| l == "Piano Roll\tF7"));
        assert!(fake.shown.iter().any(|l| l == "1 octave")); // submenu items flatten in
        // a disabled item cannot be picked; an empty choice dismisses
        let mut fake = RecordingPresenter { choose: "Paste channels".into(), ..Default::default() };
        assert_eq!(run_menu(&menu, &mut fake), None);
        assert_eq!(run_menu(&menu, &mut RecordingPresenter::default()), None);
        assert_eq!(flatten_items(&menu).len(), menu.iter().map(|e| match e { MenuEntry::Item(_) => 1, MenuEntry::Submenu { items, .. } => items.len(), _ => 0 }).sum::<usize>());
    }
}
