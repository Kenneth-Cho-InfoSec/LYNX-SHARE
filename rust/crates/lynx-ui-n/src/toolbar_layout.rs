//! The user's main-toolbar layout. Port of `src/core/ToolbarLayout.h`: the panel groups, their order and
//! visibility, icon sizes, the fit / overflow rules, presets, the Simple and Live bars, and the one-line text
//! form saved in the UI options. The JUCE widgets that draw the toolbar are host glue.

use lynx_core::layoutstyle::Style;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Transport,
    Master,
    Record,
    Snap,
    Windows,
    File,
    Meters,
    Output,
    Chord,
    Multilink,
    Key,
    Link,
    Pinned,
    Worktime,
}

pub const GROUP_COUNT: usize = 14;

pub const GROUPS: [Group; GROUP_COUNT] = [
    Group::Transport,
    Group::Master,
    Group::Record,
    Group::Snap,
    Group::Windows,
    Group::File,
    Group::Meters,
    Group::Output,
    Group::Chord,
    Group::Multilink,
    Group::Key,
    Group::Link,
    Group::Pinned,
    Group::Worktime,
];

pub fn group_id(g: Group) -> &'static str {
    match g {
        Group::Transport => "transport",
        Group::Master => "master",
        Group::Record => "record",
        Group::Snap => "snap",
        Group::Windows => "windows",
        Group::File => "file",
        Group::Meters => "meters",
        Group::Output => "output",
        Group::Chord => "chord",
        Group::Multilink => "multilink",
        Group::Key => "key",
        Group::Link => "link",
        Group::Pinned => "pinned",
        Group::Worktime => "worktime",
    }
}

pub fn group_name(g: Group) -> &'static str {
    match g {
        Group::Transport => "Transport",
        Group::Master => "Master volume and pitch",
        Group::Record => "Recording options",
        Group::Snap => "Snap and pattern",
        Group::Windows => "Window shortcuts",
        Group::File => "File and undo",
        Group::Meters => "CPU, memory and polyphony",
        Group::Output => "Output monitor",
        Group::Chord => "Chord detection",
        Group::Multilink => "Multilink to controllers",
        Group::Key => "Project key",
        Group::Link => "Ableton Link",
        Group::Pinned => "Pinned actions",
        Group::Worktime => "Working time",
    }
}

pub fn group_priority(g: Group) -> i32 {
    match g {
        Group::Transport => 100,
        Group::Master => 80,
        Group::Record => 70,
        Group::Snap => 90,
        Group::Windows => 75,
        Group::File => 60,
        Group::Meters => 55,
        Group::Output => 50,
        Group::Chord => 45,
        Group::Multilink => 65,
        Group::Key => 72,
        Group::Link => 74,
        Group::Pinned => 85,
        Group::Worktime => 52,
    }
}

pub fn right_aligned(g: Group) -> bool {
    matches!(g, Group::Meters | Group::Output | Group::Chord | Group::Worktime)
}

pub fn shown_by_default(g: Group) -> bool {
    !matches!(g, Group::Multilink | Group::Key | Group::Link | Group::Pinned | Group::Worktime)
}

pub fn default_order() -> [Group; GROUP_COUNT] {
    [
        Group::Link,
        Group::Transport,
        Group::Master,
        Group::Record,
        Group::Snap,
        Group::Windows,
        Group::Multilink,
        Group::File,
        Group::Key,
        Group::Pinned,
        Group::Chord,
        Group::Worktime,
        Group::Meters,
        Group::Output,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum IconSize {
    Small,
    #[default]
    Medium,
    Large,
}

pub fn row_height(s: IconSize) -> i32 {
    match s {
        IconSize::Small => 26,
        IconSize::Medium => 31,
        IconSize::Large => 37,
    }
}
pub fn icon_fraction(_: IconSize) -> f32 {
    0.62
}
pub fn icon_max_px(s: IconSize) -> f32 {
    match s {
        IconSize::Small => 15.0,
        IconSize::Medium => 19.0,
        IconSize::Large => 22.0,
    }
}
pub fn tool_icon_px(s: IconSize) -> f32 {
    match s {
        IconSize::Small => 16.0,
        IconSize::Medium => 20.0,
        IconSize::Large => 22.0,
    }
}
pub fn tool_button_width(s: IconSize, height: i32) -> i32 {
    height
        + match s {
            IconSize::Small => 0,
            IconSize::Medium => 2,
            IconSize::Large => 4,
        }
}

pub const WIDE_WINDOW_PX: i32 = 2400;
pub fn effective_icon_size(chosen: IconSize, window_width: i32) -> IconSize {
    if chosen == IconSize::Medium && window_width >= WIDE_WINDOW_PX {
        IconSize::Large
    } else {
        chosen
    }
}

pub fn extra_gap(spare: i32, gaps: i32, max_extra: i32) -> i32 {
    if gaps <= 0 || spare <= 0 { 0 } else { max_extra.min(spare / gaps) }
}

pub const UI_SCALES: [i32; 9] = [80, 90, 100, 110, 125, 150, 175, 200, 250];
pub fn clamp_scale(percent: i32) -> i32 {
    percent.clamp(75, 250)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub group: Group,
    pub shown: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub id: String,
    pub name: String,
    pub renamed: bool,
}

pub fn resizable(g: Group) -> bool {
    matches!(g, Group::Transport | Group::Snap | Group::Output | Group::Chord | Group::Key | Group::Pinned | Group::Worktime)
}
pub const MAX_PANEL_WIDTH: i32 = 900;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub entries: Vec<Entry>,
    pub icon_size: IconSize,
    pub ui_scale: i32,
    pub separators: bool,
    pub visible: bool,
    pub one_row: bool,
    pub grouped: bool,
    pub widths: [i32; GROUP_COUNT],
    pub hint_width: i32,
    pub pins: Vec<Pin>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            icon_size: IconSize::Medium,
            ui_scale: 100,
            separators: true,
            visible: true,
            one_row: false,
            grouped: false,
            widths: [0; GROUP_COUNT],
            hint_width: 0,
            pins: Vec::new(),
        }
    }
}

impl Layout {
    pub fn width_of(&self, g: Group) -> i32 {
        if resizable(g) { self.widths[g as usize] } else { 0 }
    }
    pub fn set_width(&mut self, g: Group, px: i32) {
        if resizable(g) {
            self.widths[g as usize] = if px <= 0 { 0 } else { px.min(MAX_PANEL_WIDTH) };
        }
    }
    pub fn has_hand_widths(&self) -> bool {
        self.hint_width > 0 || self.widths.iter().any(|&w| w > 0)
    }
    pub fn pins_in_row(&self) -> bool {
        !self.pins.is_empty() && !self.is_shown(Group::Pinned)
    }
    pub fn index_of_pin(&self, id: &str) -> i32 {
        self.pins.iter().position(|p| p.id == id).map_or(-1, |i| i as i32)
    }

    pub fn make_default() -> Self {
        let mut l = Self::default();
        for g in default_order() {
            l.entries.push(Entry { group: g, shown: shown_by_default(g) });
        }
        l
    }

    pub fn is_shown(&self, g: Group) -> bool {
        self.entries.iter().find(|e| e.group == g).is_some_and(|e| e.shown)
    }
    pub fn set_shown(&mut self, g: Group, shown: bool) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.group == g) {
            e.shown = shown;
        }
    }
    pub fn index_of(&self, g: Group) -> i32 {
        self.entries.iter().position(|e| e.group == g).map_or(-1, |i| i as i32)
    }

    /// Moves a group by `delta` places (clamped); true if it moved.
    pub fn move_by(&mut self, g: Group, delta: i32) -> bool {
        let from = self.index_of(g);
        if from < 0 {
            return false;
        }
        let to = (from + delta).clamp(0, self.entries.len() as i32 - 1);
        if to == from {
            return false;
        }
        let e = self.entries.remove(from as usize);
        self.entries.insert(to as usize, e);
        true
    }

    /// Moves `g` just before `before` (None: at the end). True if the order changed.
    pub fn place_before(&mut self, g: Group, before: Option<Group>) -> bool {
        let from = self.index_of(g);
        if from < 0 || before == Some(g) {
            return false;
        }
        let old = self.entries.clone();
        let e = self.entries.remove(from as usize);
        let to = before.map_or(-1, |b| self.index_of(b));
        if to < 0 {
            self.entries.push(e);
        } else {
            self.entries.insert(to as usize, e);
        }
        self.entries.iter().zip(old.iter()).any(|(a, b)| a.group != b.group)
    }

    pub fn is_default(&self) -> bool {
        let d = Self::make_default();
        if self.icon_size != d.icon_size
            || self.ui_scale != d.ui_scale
            || self.separators != d.separators
            || self.visible != d.visible
            || self.one_row != d.one_row
            || self.grouped != d.grouped
            || self.has_hand_widths()
        {
            return false;
        }
        self.entries.iter().zip(d.entries.iter()).all(|(a, b)| a.group == b.group && a.shown == b.shown)
            && self.entries.len() == d.entries.len()
    }

    pub fn order_to_string(&self) -> String {
        let mut s = String::new();
        for e in &self.entries {
            if !s.is_empty() {
                s.push(',');
            }
            if !e.shown {
                s.push('-');
            }
            s.push_str(group_id(e.group));
        }
        s
    }

    /// Reads an order line. Unknown ids are ignored, duplicates keep the first, missing groups come back at
    /// their default place, shown as on a new toolbar.
    pub fn order_from_string(&mut self, text: &str) {
        let mut parsed: Vec<Entry> = Vec::new();
        for raw in text.split(',') {
            let mut shown = true;
            let mut item = raw.to_string();
            while item.starts_with([' ', '-']) {
                if item.starts_with('-') {
                    shown = false;
                }
                item.remove(0);
            }
            while item.ends_with([' ', '\r']) {
                item.pop();
            }
            for g in GROUPS {
                if item == group_id(g) && !parsed.iter().any(|e| e.group == g) {
                    parsed.push(Entry { group: g, shown });
                }
            }
        }

        let plain_old_default = {
            const OLD: [Group; 8] = [
                Group::Transport,
                Group::Master,
                Group::Record,
                Group::Snap,
                Group::Windows,
                Group::File,
                Group::Meters,
                Group::Output,
            ];
            parsed.is_empty()
                || (parsed.len() == OLD.len()
                    && parsed.iter().zip(OLD.iter()).all(|(e, g)| e.group == *g && e.shown))
        };

        let order = default_order();
        for (i, &group) in order.iter().enumerate() {
            if parsed.iter().any(|e| e.group == group) {
                continue;
            }
            let mut at: Option<usize> = if i == 0 { Some(0) } else { None };
            for before in (0..i).rev() {
                let previous = order[before];
                if let Some(pos) = parsed.iter().position(|e| e.group == previous) {
                    at = Some(pos + 1);
                    break;
                }
            }
            let shown = shown_by_default(group) && (group != Group::Chord || plain_old_default);
            let entry = Entry { group, shown };
            match at {
                Some(pos) => parsed.insert(pos, entry),
                None => parsed.insert(0, entry),
            }
        }
        self.entries = parsed;
    }

    pub fn icon_size_id(s: IconSize) -> &'static str {
        match s {
            IconSize::Small => "small",
            IconSize::Medium => "medium",
            IconSize::Large => "large",
        }
    }
    pub fn icon_size_from_string(s: &str) -> IconSize {
        match s {
            "small" => IconSize::Small,
            "large" => IconSize::Large,
            _ => IconSize::Medium,
        }
    }
}

/// Where a panel dragged in the edit mode lands: the first other panel whose centre is right of `x`
/// (GROUP_COUNT: at the end).
pub fn drop_before(shown: &[(Group, i32)], dragged: Group, x: i32) -> usize {
    for &(group, centre) in shown {
        if group != dragged && centre > x {
            return group as usize;
        }
    }
    GROUP_COUNT
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Standard,
    Compact,
    Minimal,
    Mixing,
    FlClassic,
}
pub const PRESET_COUNT: usize = 5;
pub const PRESETS: [Preset; PRESET_COUNT] = [Preset::Standard, Preset::Compact, Preset::Minimal, Preset::Mixing, Preset::FlClassic];

pub fn preset_name(p: Preset) -> &'static str {
    match p {
        Preset::Standard => "Default (everything)",
        Preset::Compact => "Compact",
        Preset::Minimal => "Minimal",
        Preset::Mixing => "Mixing",
        Preset::FlClassic => "FL classic (one row)",
    }
}

pub fn fl_classic_order() -> [Group; GROUP_COUNT] {
    [
        Group::Transport,
        Group::Output,
        Group::Snap,
        Group::Windows,
        Group::Meters,
        Group::Link,
        Group::Master,
        Group::Record,
        Group::Multilink,
        Group::File,
        Group::Key,
        Group::Chord,
        Group::Pinned,
        Group::Worktime,
    ]
}
pub const FL_CLASSIC_SHOWN_COUNT: usize = 5;

/// The preset applied to `from` (icon size, UI scale and the other options are kept; FL classic turns the
/// one-row toolbar on, the others off). Hand widths go; pinned actions stay.
pub fn apply_preset(mut from: Layout, p: Preset) -> Layout {
    let d = Layout::make_default();
    let pinned_panel = from.is_shown(Group::Pinned);
    from.entries = d.entries;
    from.widths = [0; GROUP_COUNT];
    from.hint_width = 0;
    from.one_row = p == Preset::FlClassic;
    let show = |from: &mut Layout, groups: &[Group]| {
        for e in &mut from.entries {
            e.shown = groups.contains(&e.group);
        }
    };
    match p {
        Preset::Compact => show(&mut from, &[Group::Transport, Group::Master, Group::Snap, Group::Windows]),
        Preset::Minimal => show(&mut from, &[Group::Transport, Group::Windows]),
        Preset::Mixing => show(&mut from, &[Group::Transport, Group::Master, Group::Windows, Group::Meters, Group::Output]),
        Preset::FlClassic => {
            from.entries.clear();
            for (i, &g) in fl_classic_order().iter().enumerate() {
                from.entries.push(Entry { group: g, shown: i < FL_CLASSIC_SHOWN_COUNT });
            }
        }
        Preset::Standard => {}
    }
    from.set_shown(Group::Pinned, pinned_panel);
    from
}

pub fn matching_preset(l: &Layout) -> usize {
    for (p, &preset) in PRESETS.iter().enumerate() {
        let a = apply_preset(l.clone(), preset);
        if a.order_to_string() == l.order_to_string() && a.one_row == l.one_row && !l.has_hand_widths() {
            return p;
        }
    }
    PRESET_COUNT
}

/// The run of right-aligned shown groups that ends the shown order; an index into `entries`, -1: none.
pub fn first_of_right_run(l: &Layout, visible: &[bool; GROUP_COUNT]) -> i32 {
    let mut first = -1;
    for i in (0..l.entries.len()).rev() {
        let g = l.entries[i].group;
        if !visible[g as usize] {
            continue;
        }
        if !right_aligned(g) {
            break;
        }
        first = i as i32;
    }
    first
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    PatternSong,
    Play,
    Stop,
    Record,
    Tempo,
    TapTempo,
    Time,
    SongPosition,
    MasterVolume,
    MasterPitch,
    Metronome,
    WaitInput,
    CountIn,
    Blend,
    TypingPiano,
    LoopRecord,
    StepEdit,
    Punch,
    RecordMenu,
    MidiLight,
    Snap,
    Pattern,
    PatternMenu,
    Playlist,
    ChannelRack,
    PianoRoll,
    Mixer,
    Browser,
    PluginPicker,
    NewFile,
    Open,
    Save,
    ExportFile,
    Undo,
    Redo,
    AudioEditor,
    Meters,
    Output,
    Chord,
    Multilink,
    Key,
    Link,
    Pinned,
    Worktime,
}
pub const ITEM_COUNT: usize = 44;

pub const ITEMS: [Item; ITEM_COUNT] = [
    Item::PatternSong,
    Item::Play,
    Item::Stop,
    Item::Record,
    Item::Tempo,
    Item::TapTempo,
    Item::Time,
    Item::SongPosition,
    Item::MasterVolume,
    Item::MasterPitch,
    Item::Metronome,
    Item::WaitInput,
    Item::CountIn,
    Item::Blend,
    Item::TypingPiano,
    Item::LoopRecord,
    Item::StepEdit,
    Item::Punch,
    Item::RecordMenu,
    Item::MidiLight,
    Item::Snap,
    Item::Pattern,
    Item::PatternMenu,
    Item::Playlist,
    Item::ChannelRack,
    Item::PianoRoll,
    Item::Mixer,
    Item::Browser,
    Item::PluginPicker,
    Item::NewFile,
    Item::Open,
    Item::Save,
    Item::ExportFile,
    Item::Undo,
    Item::Redo,
    Item::AudioEditor,
    Item::Meters,
    Item::Output,
    Item::Chord,
    Item::Multilink,
    Item::Key,
    Item::Link,
    Item::Pinned,
    Item::Worktime,
];

pub fn group_of(i: Item) -> Group {
    use Item::*;
    match i {
        PatternSong | Play | Stop | Record | Tempo | TapTempo | Time | SongPosition => Group::Transport,
        MasterVolume | MasterPitch => Group::Master,
        Metronome | WaitInput | CountIn | Blend | TypingPiano | LoopRecord | StepEdit | Punch | RecordMenu | MidiLight => Group::Record,
        Snap | Pattern | PatternMenu => Group::Snap,
        Playlist | ChannelRack | PianoRoll | Mixer | Browser | PluginPicker => Group::Windows,
        NewFile | Open | Save | ExportFile | Undo | Redo | AudioEditor => Group::File,
        Meters => Group::Meters,
        Output => Group::Output,
        Chord => Group::Chord,
        Multilink => Group::Multilink,
        Key => Group::Key,
        Pinned => Group::Pinned,
        Worktime => Group::Worktime,
        Link => Group::Link,
    }
}

pub fn item_id(i: Item) -> &'static str {
    use Item::*;
    match i {
        PatternSong => "patternSong",
        Play => "play",
        Stop => "stop",
        Record => "record",
        Tempo => "tempo",
        TapTempo => "tapTempo",
        Time => "time",
        SongPosition => "songPosition",
        MasterVolume => "masterVolume",
        MasterPitch => "masterPitch",
        Metronome => "metronome",
        WaitInput => "waitInput",
        CountIn => "countIn",
        Blend => "blend",
        TypingPiano => "typingPiano",
        LoopRecord => "loopRecord",
        StepEdit => "stepEdit",
        Punch => "punch",
        RecordMenu => "recordMenu",
        MidiLight => "midiLight",
        Snap => "snap",
        Pattern => "pattern",
        PatternMenu => "patternMenu",
        Playlist => "playlist",
        ChannelRack => "channelRack",
        PianoRoll => "pianoRoll",
        Mixer => "mixer",
        Browser => "browser",
        PluginPicker => "pluginPicker",
        NewFile => "newFile",
        Open => "open",
        Save => "save",
        ExportFile => "export",
        Undo => "undo",
        Redo => "redo",
        AudioEditor => "audioEditor",
        Meters => "meters",
        Output => "output",
        Chord => "chord",
        Multilink => "multilink",
        Key => "key",
        Link => "link",
        Pinned => "pinned",
        Worktime => "worktime",
    }
}

pub fn item_name(i: Item) -> &'static str {
    use Item::*;
    match i {
        PatternSong => "Pattern / Song",
        Play => "Play",
        Stop => "Stop",
        Record => "Record",
        Tempo => "Tempo",
        TapTempo => "Tap tempo",
        Time => "Time",
        SongPosition => "Song position",
        MasterVolume => "Master volume",
        MasterPitch => "Master pitch",
        Metronome => "Metronome",
        WaitInput => "Wait for input",
        CountIn => "Count-in",
        Blend => "Blend recorded notes",
        TypingPiano => "Typing keyboard to piano",
        LoopRecord => "Loop record",
        StepEdit => "Step edit",
        Punch => "Punch in / out",
        RecordMenu => "Recording options: what to record",
        MidiLight => "MIDI input activity",
        Snap => "Snap",
        Pattern => "Patterns",
        PatternMenu => "Pattern options",
        Playlist => "Playlist",
        ChannelRack => "Channel rack",
        PianoRoll => "Piano roll",
        Mixer => "Mixer",
        Browser => "Browser",
        PluginPicker => "Plugin picker",
        NewFile => "New",
        Open => "Open...",
        Save => "Save",
        ExportFile => "Export",
        Undo => "Undo",
        Redo => "Redo",
        AudioEditor => "Audio editor",
        Meters => "CPU, memory and polyphony",
        Output => "Output monitor",
        Chord => "Chord detection",
        Multilink => "Multilink to controllers",
        Key => "Project key",
        Link => "Ableton Link",
        Pinned => "Pinned actions",
        Worktime => "Working time",
    }
}

/// Every item of a shown group that did not fit, in toolbar order, then the single items a tighter panel
/// form left out (`dropped_inside`). Groups the user hid are not listed.
pub fn overflow_items(l: &Layout, visible: &[bool; GROUP_COUNT], dropped_inside: &[Item]) -> Vec<Item> {
    let mut out = Vec::new();
    if !l.visible {
        return out;
    }
    for e in &l.entries {
        if e.shown && !visible[e.group as usize] {
            for &i in ITEMS.iter() {
                if group_of(i) == e.group {
                    out.push(i);
                }
            }
        }
    }
    for e in &l.entries {
        if e.shown && visible[e.group as usize] {
            for &i in dropped_inside {
                if group_of(i) == e.group && !out.contains(&i) {
                    out.push(i);
                }
            }
        }
    }
    out
}

pub fn overflow_width(row_height: i32) -> i32 {
    18.max(row_height * 2 / 3)
}

pub fn one_row_height(row_height: i32) -> i32 {
    row_height + 10
}

/// Which groups are visible for `room` px: while the shown groups do not fit with `min_flexible` left for the
/// hint column, the lowest-priority shown group (never the transport) is dropped.
pub fn fit(layout: &Layout, widths: &[i32; GROUP_COUNT], gap: i32, room: i32, min_flexible: i32) -> [bool; GROUP_COUNT] {
    let mut visible = [false; GROUP_COUNT];
    for e in &layout.entries {
        visible[e.group as usize] = e.shown;
    }
    let used = |v: &[bool; GROUP_COUNT]| -> i32 {
        (0..GROUP_COUNT).map(|i| if v[i] { widths[i] + gap } else { 0 }).sum()
    };
    while used(&visible) + min_flexible > room {
        let mut lowest: i32 = -1;
        for i in 0..GROUP_COUNT {
            if visible[i] && group_priority(GROUPS[i]) < 100
                && (lowest < 0 || group_priority(GROUPS[i]) < group_priority(GROUPS[lowest as usize]))
            {
                lowest = i as i32;
            }
        }
        if lowest < 0 {
            break;
        }
        visible[lowest as usize] = false;
    }
    visible
}

/// FL's one-row toolbar drops its panels from the right end; the transport stays.
pub fn fit_from_the_right(layout: &Layout, widths: &[i32; GROUP_COUNT], gap: i32, room: i32, min_flexible: i32) -> [bool; GROUP_COUNT] {
    let mut visible = [false; GROUP_COUNT];
    for e in &layout.entries {
        visible[e.group as usize] = e.shown;
    }
    loop {
        let total: i32 = (0..GROUP_COUNT).map(|i| if visible[i] { widths[i] + gap } else { 0 }).sum();
        if total + min_flexible <= room {
            break;
        }
        let mut last: i32 = -1;
        for i in (0..layout.entries.len()).rev() {
            let g = layout.entries[i].group;
            if visible[g as usize] && g != Group::Transport {
                last = g as i32;
                break;
            }
        }
        if last < 0 {
            break;
        }
        visible[last as usize] = false;
    }
    visible
}

/// The two-row toolbar when the overflow button needs its room: the lowest-priority shown panel goes too.
pub fn drop_until_fits(
    visible: &mut [bool; GROUP_COUNT],
    widths: &[i32; GROUP_COUNT],
    gap: i32,
    room: i32,
    min_flexible: i32,
    windows_first: bool,
) {
    let priority = |i: usize| -> i32 {
        if windows_first && GROUPS[i] == Group::Windows { group_priority(Group::Record) - 1 } else { group_priority(GROUPS[i]) }
    };
    loop {
        let mut total = 0;
        let mut lowest: i32 = -1;
        for i in 0..GROUP_COUNT {
            if visible[i] {
                total += widths[i] + gap;
                if priority(i) < 100 && (lowest < 0 || priority(i) < priority(lowest as usize)) {
                    lowest = i as i32;
                }
            }
        }
        if total + min_flexible <= room || lowest < 0 {
            return;
        }
        visible[lowest as usize] = false;
    }
}

pub mod text {
    pub fn escape(input: &str) -> String {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut out = String::new();
        for c in input.chars() {
            if (c as u32) < 0x20 || matches!(c, '%' | '|' | ',' | ':' | '\t' | '\n' | '=') {
                let u = c as u32 as u8;
                out.push('%');
                out.push(HEX[(u >> 4) as usize] as char);
                out.push(HEX[(u & 15) as usize] as char);
            } else {
                out.push(c);
            }
        }
        out
    }

    /// The inverse of [`escape`]: `%XX` reads one byte, everything else its own UTF-8 bytes; a
    /// damaged sequence becomes U+FFFD.
    pub fn unescape(input: &str) -> String {
        let value = |c: u8| -> i32 {
            match c {
                b'0'..=b'9' => (c - b'0') as i32,
                b'A'..=b'F' => (c - b'A') as i32 + 10,
                b'a'..=b'f' => (c - b'a') as i32 + 10,
                _ => -1,
            }
        };
        let bytes = input.as_bytes();
        let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                let hi = value(bytes[i + 1]);
                let lo = value(bytes[i + 2]);
                if hi >= 0 && lo >= 0 {
                    out.push((hi * 16 + lo) as u8);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    pub fn split(input: &str, by: char) -> Vec<String> {
        input.split(by).map(str::to_string).collect()
    }
}

pub fn widths_to_string(l: &Layout) -> String {
    let mut s = String::new();
    let mut add = |id: &str, px: i32| {
        if px <= 0 {
            return;
        }
        if !s.is_empty() {
            s.push(',');
        }
        s.push_str(id);
        s.push(':');
        s.push_str(&px.to_string());
    };
    add("hint", l.hint_width);
    for &g in GROUPS.iter() {
        add(group_id(g), l.width_of(g));
    }
    s
}

pub fn widths_from_string(l: &mut Layout, line: &str) {
    l.widths = [0; GROUP_COUNT];
    l.hint_width = 0;
    if line.is_empty() {
        return;
    }
    for item in text::split(line, ',') {
        let parts = text::split(&item, ':');
        if parts.len() != 2
            || parts[1].is_empty()
            || parts[1].len() > 4
            || !parts[1].bytes().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let px = parts[1].parse::<i32>().unwrap_or(0).min(MAX_PANEL_WIDTH);
        if parts[0] == "hint" {
            l.hint_width = px;
        }
        for &g in GROUPS.iter() {
            if parts[0] == group_id(g) {
                l.set_width(g, px);
            }
        }
    }
}

pub fn pins_to_string(pins: &[Pin]) -> String {
    let mut s = String::new();
    for p in pins {
        if !s.is_empty() {
            s.push(',');
        }
        s.push_str(&text::escape(&p.id));
        s.push(':');
        s.push_str(&text::escape(&p.name));
        s.push(':');
        s.push_str(if p.renamed { "1" } else { "0" });
    }
    s
}

pub fn pins_from_string(line: &str) -> Vec<Pin> {
    let mut pins: Vec<Pin> = Vec::new();
    if line.is_empty() {
        return pins;
    }
    for item in text::split(line, ',') {
        let parts = text::split(&item, ':');
        if parts.len() < 2 || parts[0].is_empty() {
            continue;
        }
        let p = Pin {
            id: text::unescape(&parts[0]),
            name: text::unescape(&parts[1]),
            renamed: parts.len() > 2 && parts[2] == "1",
        };
        if !pins.iter().any(|q| q.id == p.id) {
            pins.push(p);
        }
    }
    pins
}

pub fn to_string(l: &Layout) -> String {
    format!(
        "v1|{}|{}|{}|{}|{}|{}|{}|{}",
        l.order_to_string(),
        Layout::icon_size_id(l.icon_size),
        if l.separators { "1" } else { "0" },
        if l.visible { "1" } else { "0" },
        if l.one_row { "1" } else { "0" },
        if l.grouped { "1" } else { "0" },
        widths_to_string(l),
        pins_to_string(&l.pins)
    )
}

pub fn from_string(line: &str, keep_scale: i32) -> Layout {
    let mut l = Layout::make_default();
    l.ui_scale = keep_scale;
    let parts = text::split(line, '|');
    if parts.is_empty() || parts[0] != "v1" {
        return l;
    }
    let part = |i: usize| -> String { parts.get(i).cloned().unwrap_or_default() };
    if !part(1).is_empty() {
        l.order_from_string(&part(1));
    }
    if !part(2).is_empty() {
        l.icon_size = Layout::icon_size_from_string(&part(2));
    }
    l.separators = part(3) != "0";
    l.visible = part(4) != "0";
    l.one_row = part(5) == "1";
    l.grouped = part(6) == "1";
    widths_from_string(&mut l, &part(7));
    l.pins = pins_from_string(&part(8));
    l
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserPreset {
    pub name: String,
    pub layout: Layout,
}

pub fn same_look(a: &Layout, b: &Layout) -> bool {
    a.order_to_string() == b.order_to_string()
        && a.icon_size == b.icon_size
        && a.separators == b.separators
        && a.one_row == b.one_row
        && a.grouped == b.grouped
        && a.widths == b.widths
        && a.hint_width == b.hint_width
        && a.pins == b.pins
}

pub fn matching_user_preset(presets: &[UserPreset], l: &Layout) -> i32 {
    presets.iter().position(|p| same_look(&p.layout, l)).map_or(-1, |i| i as i32)
}

pub fn apply_user_preset(from: &Layout, p: &UserPreset) -> Layout {
    let mut l = p.layout.clone();
    l.ui_scale = from.ui_scale;
    l.visible = true;
    l
}

pub fn presets_to_text(presets: &[UserPreset]) -> String {
    let mut s = String::new();
    for p in presets {
        s.push_str(&text::escape(&p.name));
        s.push('=');
        s.push_str(&to_string(&p.layout));
        s.push('\n');
    }
    s
}

pub fn presets_from_text(file: &str, keep_scale: i32) -> Vec<UserPreset> {
    let mut out: Vec<UserPreset> = Vec::new();
    for mut line in text::split(file, '\n') {
        while line.ends_with(['\r', ' ']) {
            line.pop();
        }
        let Some(eq) = line.find('=') else { continue };
        if eq == 0 {
            continue;
        }
        let name = text::unescape(&line[..eq]);
        if name.is_empty() || out.iter().any(|p| p.name == name) {
            continue;
        }
        out.push(UserPreset { name, layout: from_string(&line[eq + 1..], keep_scale) });
    }
    out
}

/// "Save preset as...": a new name is added at the end; an existing one (same text, any case) is replaced.
pub fn save_preset(presets: &mut Vec<UserPreset>, name: &str, l: &Layout) -> i32 {
    let lower = |x: &str| x.to_lowercase();
    for (i, p) in presets.iter_mut().enumerate() {
        if lower(&p.name) == lower(name) {
            *p = UserPreset { name: name.to_string(), layout: l.clone() };
            return i as i32;
        }
    }
    presets.push(UserPreset { name: name.to_string(), layout: l.clone() });
    presets.len() as i32 - 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Fl,
    Simple,
    Live,
}

pub fn look_for(s: Style) -> Look {
    match s {
        Style::Simple => Look::Simple,
        Style::ClipLaunch => Look::Live,
        Style::Pattern => Look::Fl,
    }
}

pub fn look_id(l: Look) -> &'static str {
    match l {
        Look::Simple => "simple",
        Look::Live => "live",
        Look::Fl => "",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransportStates {
    pub pause_while_playing: bool,
    pub record_blinks: bool,
    pub stop_while_playing: bool,
}

pub fn transport_states(l: Look) -> TransportStates {
    match l {
        Look::Fl => TransportStates { pause_while_playing: true, record_blinks: true, stop_while_playing: false },
        Look::Simple => TransportStates { pause_while_playing: true, record_blinks: false, stop_while_playing: true },
        Look::Live => TransportStates::default(),
    }
}

pub fn simple_shows(g: Group) -> bool {
    matches!(g, Group::Transport | Group::Master | Group::File | Group::Key | Group::Link)
}

pub mod simplebar {
    pub const CAPSULE_HEIGHT: i32 = 40;
    pub const RADIUS: i32 = 20;
    pub const SEGMENT: i32 = 44;
    pub const DIVIDER: i32 = 1;
    pub const TIME_WIDTH: i32 = 112;
    pub const TEMPO_WIDTH: i32 = 92;
    pub const SIGNATURE_WIDTH: i32 = 56;
    pub const KEY_WIDTH: i32 = 112;
    pub const STATUS_WIDTH: i32 = 172;
    pub const STATUS_HEIGHT: i32 = 24;
    pub const FINISH_WIDTH: i32 = 92;
    pub const MORE_WIDTH: i32 = 32;
    pub const GAP: i32 = 12;
    pub const CHEVRON_WIDTH: i32 = 28;
    pub const PLAY_BOX: f32 = 25.0;
    pub const STOP_BOX: f32 = 22.0;
    pub const RECORD_BOX: f32 = 24.0;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Part {
        Transport,
        Tempo,
        Key,
        Master,
        File,
        Link,
        More,
        Status,
        Finish,
        Tuner,
    }
    pub const PART_COUNT: usize = 10;
    pub const PARTS: [Part; PART_COUNT] =
        [Part::Transport, Part::Tempo, Part::Key, Part::Master, Part::File, Part::Link, Part::More, Part::Status, Part::Finish, Part::Tuner];

    pub fn priority(p: Part) -> i32 {
        match p {
            Part::Transport => 100,
            Part::Tempo => 90,
            Part::Key => 70,
            Part::Master => 40,
            Part::File => 50,
            Part::Link => 45,
            Part::More => 100,
            Part::Status => 60,
            Part::Finish => 100,
            Part::Tuner => 55,
        }
    }

    /// Which parts show: `widths` per part (0 = not wanted), `room` after the menu's minimum.
    pub fn fit(widths: &[i32; PART_COUNT], gap_px: i32, room: i32) -> [bool; PART_COUNT] {
        let mut shown = [false; PART_COUNT];
        for i in 0..PART_COUNT {
            shown[i] = widths[i] > 0;
        }
        let used = |v: &[bool; PART_COUNT]| -> i32 { (0..PART_COUNT).map(|i| if v[i] { widths[i] + gap_px } else { 0 }).sum() };
        while used(&shown) > room {
            let mut lowest: i32 = -1;
            for i in 0..PART_COUNT {
                if shown[i] && priority(PARTS[i]) < 100 && (lowest < 0 || priority(PARTS[i]) < priority(PARTS[lowest as usize])) {
                    lowest = i as i32;
                }
            }
            if lowest < 0 {
                break;
            }
            shown[lowest as usize] = false;
        }
        shown
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveState {
    Fresh,
    Unsaved,
    BackedUp,
    Saved,
}

pub fn save_state(modified: bool, has_file: bool, backed_up: bool) -> SaveState {
    if !modified {
        if has_file { SaveState::Saved } else { SaveState::Fresh }
    } else if backed_up {
        SaveState::BackedUp
    } else {
        SaveState::Unsaved
    }
}

pub mod livebar {
    pub const MENU_ROW: i32 = 23;
    pub const BAND: i32 = 38;
    pub const BOX: i32 = 17;
    pub const GAP: i32 = 2;
    pub const SECTION_GAP: i32 = 14;
    pub const LOOP_SECTION_WIDTH: i32 = 234;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Item {
        Link,
        Browser,
        Tap,
        Tempo,
        NudgeDown,
        NudgeUp,
        Signature,
        Metronome,
        Quantisation,
        Key,
        BackToArrangement,
        Position,
        Play,
        Stop,
        Record,
        Overdub,
        AutomationArm,
        ReEnableAutomation,
        Capture,
        SessionRecord,
        Punch,
        LoopSwitch,
        PunchOut,
        Draw,
        ComputerKeys,
        KeyMap,
        MidiMap,
        Cpu,
        More,
        SessionView,
        ArrangementView,
    }
    pub const ITEM_COUNT: usize = 31;
    pub const ITEMS: [Item; ITEM_COUNT] = [
        Item::Link,
        Item::Browser,
        Item::Tap,
        Item::Tempo,
        Item::NudgeDown,
        Item::NudgeUp,
        Item::Signature,
        Item::Metronome,
        Item::Quantisation,
        Item::Key,
        Item::BackToArrangement,
        Item::Position,
        Item::Play,
        Item::Stop,
        Item::Record,
        Item::Overdub,
        Item::AutomationArm,
        Item::ReEnableAutomation,
        Item::Capture,
        Item::SessionRecord,
        Item::Punch,
        Item::LoopSwitch,
        Item::PunchOut,
        Item::Draw,
        Item::ComputerKeys,
        Item::KeyMap,
        Item::MidiMap,
        Item::Cpu,
        Item::More,
        Item::SessionView,
        Item::ArrangementView,
    ];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Section {
        Left,
        Centre,
        Loop,
        Right,
    }

    pub fn section_of(i: Item) -> Section {
        if i <= Item::Key {
            Section::Left
        } else if i <= Item::SessionRecord {
            Section::Centre
        } else if i <= Item::PunchOut {
            Section::Loop
        } else {
            Section::Right
        }
    }

    pub fn default_width(i: Item) -> i32 {
        const W: [i32; ITEM_COUNT] = [
            0, 18, 25, 41, 16, 16, 41, 38, 44, 112, 20, 82, 20, 20, 20, 16, 18, 18, 16, 16, 20, 20, 20, 16, 16, 26, 30, 54, 18, 16, 16,
        ];
        W[i as usize]
    }

    pub fn priority(i: Item) -> i32 {
        const P: [i32; ITEM_COUNT] = [
            58, 42, 50, 100, 38, 38, 60, 80, 75, 70, 85, 100, 100, 100, 100, 45, 41, 42, 40, 78, 35, 36, 35, 55, 52, 30, 30, 65, 100, 100, 100,
        ];
        P[i as usize]
    }

    /// Which items show in `room`: `widths` per item (0 = not wanted).
    pub fn fit(widths: &[i32; ITEM_COUNT], room: i32) -> [bool; ITEM_COUNT] {
        let mut shown = [false; ITEM_COUNT];
        for i in 0..ITEM_COUNT {
            shown[i] = widths[i] > 0;
        }
        let used = |v: &[bool; ITEM_COUNT]| -> i32 {
            let mut total = 4 * SECTION_GAP;
            for i in 0..ITEM_COUNT {
                total += if v[i] { widths[i] + GAP } else { 0 };
            }
            total
        };
        while used(&shown) > room {
            let mut lowest: i32 = -1;
            for i in 0..ITEM_COUNT {
                if shown[i] && priority(ITEMS[i]) < 100 && (lowest < 0 || priority(ITEMS[i]) < priority(ITEMS[lowest as usize])) {
                    lowest = i as i32;
                }
            }
            if lowest < 0 {
                break;
            }
            shown[lowest as usize] = false;
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_layout_default_roundtrip() {
        let mut l = Layout::make_default();
        assert_eq!(l.entries.len(), GROUP_COUNT);
        assert!(l.is_default());
        assert_eq!(
            l.order_to_string(),
            "-link,transport,master,record,snap,windows,-multilink,file,-key,-pinned,chord,-worktime,meters,output"
        );
        l.set_shown(Group::Meters, false);
        assert!(l.move_by(Group::Output, -(GROUP_COUNT as i32 - 1)));
        assert_eq!(l.entries[0].group, Group::Output);
        assert!(!l.is_default());
        let mut back = Layout::make_default();
        back.order_from_string(&l.order_to_string());
        assert_eq!(back.order_to_string(), l.order_to_string());
        assert!(!back.is_shown(Group::Meters) && back.is_shown(Group::Output));
    }

    #[test]
    fn toolbar_layout_parse_tolerant() {
        let mut l = Layout::default();
        l.order_from_string(" snap , -record,bogus,snap,transport\r");
        assert_eq!(l.entries.len(), GROUP_COUNT);
        assert!(l.entries[0].group == Group::Link && l.entries[1].group == Group::Snap);
        assert!(!l.is_shown(Group::Record) && l.index_of(Group::Record) < l.index_of(Group::Transport));
        assert!(l.is_shown(Group::Master) && l.is_shown(Group::Output));
        assert_eq!(l.index_of(Group::Master), l.index_of(Group::Transport) + 1);
        assert_eq!(l.index_of(Group::Windows), l.index_of(Group::Snap) + 1);
        assert_eq!(l.index_of(Group::Output), l.index_of(Group::Meters) + 1);

        l.order_from_string("");
        assert_eq!(l.order_to_string(), Layout::make_default().order_to_string());
        assert_eq!(Layout::icon_size_from_string("large"), IconSize::Large);
        assert_eq!(Layout::icon_size_from_string("nonsense"), IconSize::Medium);
        assert_eq!((clamp_scale(10), clamp_scale(1000), clamp_scale(125)), (75, 250, 125));
    }

    #[test]
    fn toolbar_layout_move_clamps() {
        let mut l = Layout::make_default();
        assert!(!l.move_by(Group::Link, -1));
        assert!(l.move_by(Group::Transport, 1));
        assert!(l.entries[1].group == Group::Master && l.entries[2].group == Group::Transport);
        assert!(!l.move_by(Group::Output, 3));
    }

    #[test]
    fn toolbar_layout_fit_drops_by_priority() {
        let mut l = Layout::make_default();
        let widths = [100; GROUP_COUNT];
        let mut v = fit(&l, &widths, 10, GROUP_COUNT as i32 * 110 + 300, 300);
        for g in GROUPS {
            assert_eq!(v[g as usize], l.is_shown(g));
        }
        v = fit(&l, &widths, 10, 6 * 110 + 300, 300);
        assert!(!v[Group::Output as usize] && !v[Group::Meters as usize] && v[Group::Record as usize]);
        v = fit(&l, &widths, 10, 50, 300);
        assert!(v[Group::Transport as usize] && v.iter().filter(|b| **b).count() == 1);
        l.set_shown(Group::Snap, false);
        v = fit(&l, &widths, 10, 5000, 0);
        assert!(!v[Group::Snap as usize]);
    }

    #[test]
    fn toolbar_icon_sizes_grow() {
        assert!(row_height(IconSize::Small) < row_height(IconSize::Medium) && row_height(IconSize::Medium) < row_height(IconSize::Large));
        assert!(((row_height(IconSize::Medium) as f32 * icon_fraction(IconSize::Medium)).min(icon_max_px(IconSize::Medium)) - 19.0).abs() < 1e-6);
        assert!(icon_max_px(IconSize::Large) <= row_height(IconSize::Large) as f32 * 0.62);
        assert!(tool_icon_px(IconSize::Small) < tool_icon_px(IconSize::Large));
        assert!(tool_button_width(IconSize::Large, 22) > 22);
    }

    #[test]
    fn toolbar190iv_each_layout_style_has_its_toolbar_look() {
        assert_eq!(look_for(Style::Pattern), Look::Fl);
        assert_eq!(look_for(Style::Simple), Look::Simple);
        assert_eq!(look_for(Style::ClipLaunch), Look::Live);
        assert!(look_id(Look::Fl).is_empty());
        assert!(transport_states(Look::Fl).pause_while_playing && transport_states(Look::Fl).record_blinks);
        assert!(transport_states(Look::Simple).pause_while_playing && transport_states(Look::Simple).stop_while_playing);
        assert!(!transport_states(Look::Simple).record_blinks);
        assert!(!transport_states(Look::Live).pause_while_playing && !transport_states(Look::Live).record_blinks);
        assert!(!transport_states(Look::Live).stop_while_playing);
        assert!(!transport_states(Look::Fl).stop_while_playing);
        for g in [Group::Transport, Group::Master, Group::File, Group::Key, Group::Link] {
            assert!(simple_shows(g));
        }
        for g in [Group::Windows, Group::Meters, Group::Snap, Group::Record, Group::Output, Group::Chord, Group::Multilink] {
            assert!(!simple_shows(g));
        }
    }

    #[test]
    fn toolbar190iv_simple_bar_fits_by_priority() {
        use simplebar::*;
        let mut widths = [100; PART_COUNT];
        let mut shown = fit(&widths, GAP, PART_COUNT as i32 * (100 + GAP));
        assert!(shown.iter().all(|b| *b));
        shown = fit(&widths, GAP, 8 * (100 + GAP));
        assert!(!shown[Part::Master as usize] && shown[Part::File as usize]);
        shown = fit(&widths, GAP, 6 * (100 + GAP));
        assert!(!shown[Part::Master as usize] && !shown[Part::Link as usize] && !shown[Part::File as usize]);
        assert!(shown[Part::Status as usize] && shown[Part::Tempo as usize]);
        shown = fit(&widths, GAP, 10);
        assert!(shown[Part::Transport as usize] && shown[Part::Finish as usize]);
        widths[Part::Key as usize] = 0;
        assert!(!fit(&widths, GAP, 5000)[Part::Key as usize]);
        assert_eq!((CAPSULE_HEIGHT, RADIUS, SEGMENT), (40, 20, 44));
    }

    #[test]
    fn toolbar190iv_save_status_has_four_states() {
        assert_eq!(save_state(false, false, false), SaveState::Fresh);
        assert_eq!(save_state(false, true, false), SaveState::Saved);
        assert_eq!(save_state(true, false, false), SaveState::Unsaved);
        assert_eq!(save_state(true, true, false), SaveState::Unsaved);
        assert_eq!(save_state(true, false, true), SaveState::BackedUp);
        assert_eq!(save_state(true, true, true), SaveState::BackedUp);
    }

    #[test]
    fn toolbar190iv_live_control_bar_keeps_live_order_and_fits() {
        use livebar::*;
        assert_eq!((BAND, BOX, GAP, MENU_ROW), (38, 17, 2, 23));
        assert_eq!(section_of(Item::Tap), Section::Left);
        assert_eq!(section_of(Item::Key), Section::Left);
        assert_eq!(section_of(Item::Play), Section::Centre);
        assert_eq!(section_of(Item::SessionRecord), Section::Centre);
        assert_eq!(section_of(Item::Punch), Section::Loop);
        assert_eq!(section_of(Item::Cpu), Section::Right);
        assert_eq!(section_of(Item::ArrangementView), Section::Right);
        assert_eq!(Item::SessionView as usize + 1, Item::ArrangementView as usize);
        assert_eq!(Item::ArrangementView as usize + 1, ITEM_COUNT);

        let mut widths = [0; ITEM_COUNT];
        let mut total = 4 * SECTION_GAP;
        for i in 0..ITEM_COUNT {
            let w = if default_width(ITEMS[i]) > 0 { default_width(ITEMS[i]) } else { 40 };
            widths[i] = w;
            total += w + GAP;
        }
        let shown = fit(&widths, 1920 - 16);
        assert!(shown.iter().all(|b| *b));
        assert!(total < 1280);
        let shown = fit(&widths, 420);
        for i in [
            Item::Play,
            Item::Stop,
            Item::Record,
            Item::Position,
            Item::Tempo,
            Item::More,
            Item::SessionView,
            Item::ArrangementView,
        ] {
            assert!(shown[i as usize]);
        }
        assert!(!shown[Item::KeyMap as usize] && !shown[Item::Punch as usize]);
        let shown = fit(&widths, total - 10);
        assert!(!shown[Item::KeyMap as usize] && shown[Item::MidiMap as usize] && shown[Item::Punch as usize]);
    }

    #[test]
    fn toolbar190qg_every_item_belongs_to_one_group_in_toolbar_order() {
        let mut per_group = [0; GROUP_COUNT];
        for i in 0..ITEM_COUNT {
            let g = group_of(ITEMS[i]);
            per_group[g as usize] += 1;
            assert!(item_id(ITEMS[i]).len() > 1);
            assert!(item_name(ITEMS[i]).len() > 1);
            if i > 0 {
                assert!(group_of(ITEMS[i - 1]) == g || per_group[g as usize] == 1);
            }
        }
        for count in per_group {
            assert!(count >= 1);
        }
        assert_eq!(group_of(Item::Time), Group::Transport);
        assert_eq!(group_of(Item::SongPosition), Group::Transport);
        assert_eq!(group_of(Item::TypingPiano), Group::Record);
        assert_eq!(group_of(Item::MidiLight), Group::Record);
        assert_eq!(group_of(Item::AudioEditor), Group::File);
        assert_eq!(group_of(Item::PluginPicker), Group::Windows);
        assert_eq!(group_of(Item::Link), Group::Link);
        assert_eq!(group_of(Item::Key), Group::Key);
        assert_eq!(group_of(Item::Meters), Group::Meters);
        assert_eq!(group_of(Item::PatternMenu), Group::Snap);
        assert_eq!(group_of(Item::Playlist), Group::Windows);
        for a in 0..ITEM_COUNT {
            for b in a + 1..ITEM_COUNT {
                assert_ne!(item_id(ITEMS[a]), item_id(ITEMS[b]));
            }
        }
    }

    #[test]
    fn toolbar190qg_overflow_lists_dropped_panels_and_switches_never_hidden_ones() {
        let mut l = Layout::make_default();
        let mut visible = [false; GROUP_COUNT];
        for e in &l.entries {
            visible[e.group as usize] = e.shown;
        }
        assert!(overflow_items(&l, &visible, &[]).is_empty());
        visible[Group::Output as usize] = false;
        visible[Group::Meters as usize] = false;
        let o = overflow_items(&l, &visible, &[]);
        assert_eq!(o, vec![Item::Meters, Item::Output]);
        visible[Group::Record as usize] = false;
        let o = overflow_items(&l, &visible, &[]);
        assert_eq!(o.len(), 12);
        assert_eq!((o[0], o[9]), (Item::Metronome, Item::MidiLight));
        visible = [true; GROUP_COUNT];
        for g in [Group::Multilink, Group::Key, Group::Link] {
            visible[g as usize] = false;
        }
        let o = overflow_items(&l, &visible, &[Item::TypingPiano, Item::MidiLight, Item::AudioEditor]);
        assert_eq!(o.len(), 3);
        assert_eq!((o[0], o[2]), (Item::TypingPiano, Item::AudioEditor));
        l.set_shown(Group::File, false);
        let o = overflow_items(&l, &visible, &[Item::AudioEditor]);
        assert!(o.is_empty());
        l.visible = false;
        visible = [false; GROUP_COUNT];
        assert!(overflow_items(&l, &visible, &[]).is_empty());
    }

    #[test]
    fn toolbar190qg_fl_classic_preset_is_fl_single_line_order_on_one_row() {
        let mut base = Layout::make_default();
        base.icon_size = IconSize::Large;
        base.grouped = true;
        let fl = apply_preset(base.clone(), Preset::FlClassic);
        assert_eq!(
            fl.order_to_string(),
            "transport,output,snap,windows,meters,-link,-master,-record,-multilink,-file,-key,-chord,-pinned,-worktime"
        );
        assert!(fl.one_row && fl.icon_size == IconSize::Large && fl.grouped);
        assert_eq!(matching_preset(&fl), Preset::FlClassic as usize);
        assert!(!apply_preset(fl.clone(), Preset::Standard).one_row && !apply_preset(fl.clone(), Preset::Compact).one_row);
        let mut two_rows = fl.clone();
        two_rows.one_row = false;
        assert_eq!(matching_preset(&two_rows), PRESET_COUNT);
        assert_eq!(matching_preset(&base), Preset::Standard as usize);
        assert_eq!(preset_name(Preset::FlClassic), "FL classic (one row)");
        let mut visible = [false; GROUP_COUNT];
        for e in &fl.entries {
            visible[e.group as usize] = e.shown;
        }
        assert_eq!(first_of_right_run(&fl, &visible), 4);
        let d = Layout::make_default();
        for e in &d.entries {
            visible[e.group as usize] = e.shown;
        }
        assert_eq!(d.entries[first_of_right_run(&d, &visible) as usize].group, Group::Chord);
        visible[Group::Chord as usize] = false;
        visible[Group::Meters as usize] = false;
        visible[Group::Output as usize] = false;
        assert_eq!(first_of_right_run(&d, &visible), -1);
        assert_eq!(one_row_height(row_height(IconSize::Medium)), 41);
        assert!(overflow_width(row_height(IconSize::Small)) >= 18);
    }

    #[test]
    fn toolbar190qg_new_options_change_is_default_and_keep_old_lines() {
        let mut l = Layout::make_default();
        assert!(!l.one_row && !l.grouped && l.is_default());
        l.one_row = true;
        assert!(!l.is_default());
        l.one_row = false;
        l.grouped = true;
        assert!(!l.is_default());
        let mut r = Layout::default();
        r.order_from_string("link,transport,master,record,snap,windows,-multilink,file,-key,chord,meters,output");
        assert_eq!(
            r.order_to_string(),
            "link,transport,master,record,snap,windows,-multilink,file,-key,-pinned,chord,-worktime,meters,output"
        );
        assert!(!r.one_row && !r.grouped);
        assert_eq!(simplebar::priority(simplebar::Part::More), 100);
    }

    #[test]
    fn toolbar190qg_one_row_drops_panels_from_the_right_like_fl() {
        let fl = apply_preset(Layout::make_default(), Preset::FlClassic);
        let widths = [100; GROUP_COUNT];
        let mut v = fit_from_the_right(&fl, &widths, 0, 400, 0);
        assert!(v[Group::Transport as usize] && v[Group::Output as usize] && v[Group::Snap as usize] && v[Group::Windows as usize]);
        assert!(!v[Group::Meters as usize]);
        v = fit_from_the_right(&fl, &widths, 0, 300, 0);
        assert!(!v[Group::Windows as usize] && v[Group::Snap as usize]);
        v = fit_from_the_right(&fl, &widths, 0, 10, 0);
        assert!(v[Group::Transport as usize] && !v[Group::Output as usize] && !v[Group::Master as usize]);
        let d = Layout::make_default();
        let mut visible = [false; GROUP_COUNT];
        for e in &d.entries {
            visible[e.group as usize] = e.shown;
        }
        let shown = visible.iter().filter(|b| **b).count() as i32;
        drop_until_fits(&mut visible, &widths, 0, (shown - 1) * 100, 0, false);
        assert!(!visible[Group::Chord as usize] && visible[Group::Output as usize]);
        drop_until_fits(&mut visible, &widths, 0, 0, 0, false);
        assert!(visible[Group::Transport as usize]);
        for e in &d.entries {
            visible[e.group as usize] = e.shown;
        }
        for g in [Group::Chord, Group::Meters, Group::Output, Group::File] {
            visible[g as usize] = false;
        }
        drop_until_fits(&mut visible, &widths, 0, 400, 0, true);
        assert!(!visible[Group::Windows as usize] && visible[Group::Record as usize]);
    }

    #[test]
    fn toolbar170e2_recording_options_outlast_the_file_buttons() {
        let l = Layout::make_default();
        let widths = [100; GROUP_COUNT];
        let v = fit(&l, &widths, 10, 5 * 110 + 300, 300);
        assert!(v[Group::Record as usize] && v[Group::Snap as usize] && v[Group::Windows as usize]);
        assert!(!v[Group::File as usize] && !v[Group::Meters as usize] && !v[Group::Output as usize]);
        assert!(group_priority(Group::Record) > group_priority(Group::File));
    }

    #[test]
    fn toolbar170e3_bigger_icons_and_wide_windows() {
        assert!(icon_max_px(IconSize::Medium) >= 19.0);
        assert!(tool_icon_px(IconSize::Medium) >= 18.0);
        assert_eq!(effective_icon_size(IconSize::Medium, 3840), IconSize::Large);
        assert_eq!(effective_icon_size(IconSize::Medium, 1920), IconSize::Medium);
        assert_eq!(effective_icon_size(IconSize::Small, 3840), IconSize::Small);
        assert_eq!(effective_icon_size(IconSize::Large, 1366), IconSize::Large);
        assert_eq!((extra_gap(0, 8, 28), extra_gap(100, 0, 28)), (0, 0));
        assert_eq!(extra_gap(80, 8, 28), 10);
        assert_eq!(extra_gap(2000, 8, 28), 28);
    }

    #[test]
    fn toolbar_text_round_trip_and_presets() {
        let mut l = Layout::make_default();
        l.set_width(Group::Snap, 196);
        l.hint_width = 400;
        l.pins.push(Pin { id: "view.mixer".into(), name: "Mixer, main".into(), renamed: true });
        l.pins.push(Pin { id: "extra:café".into(), name: "Mélodie 😀".into(), renamed: false });
        let line = to_string(&l);
        let back = from_string(&line, 125);
        assert_eq!(back.order_to_string(), l.order_to_string());
        assert_eq!(back.hint_width, 400);
        assert_eq!(back.width_of(Group::Snap), 196);
        assert_eq!(back.pins, l.pins);
        assert_eq!(back.ui_scale, 125);
        assert_eq!(text::unescape(&text::escape("a,b:c|d%")), "a,b:c|d%");
        // exact round trip, non-ASCII included (a byte-wise escape used to turn UTF-8 into Latin-1)
        for s in [
            "Café",
            "naïve → 日本",
            "emoji 😀🎛️",
            "a\\b", // a lone backslash is not special
            "50% | , : = \t\n end",
            "",
        ] {
            assert_eq!(text::unescape(&text::escape(s)), s, "{s:?}");
        }
        assert_eq!(text::escape("Café"), "Café");
        // a damaged sequence becomes U+FFFD instead of panicking
        assert_eq!(text::unescape("%E9"), "\u{FFFD}");
        let mut presets = Vec::new();
        assert_eq!(save_preset(&mut presets, "Café", &l), 0);
        assert_eq!(save_preset(&mut presets, "café", &back), 0);
        assert_eq!(presets.len(), 1);
        let file = presets_to_text(&presets);
        let read = presets_from_text(&file, 100);
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].name, "café");
        assert_eq!(matching_user_preset(&read, &presets[0].layout), 0);
        assert_eq!(apply_user_preset(&l, &read[0]).visible, true);
        assert!(same_look(&l, &read[0].layout));
    }

    // tests/Details190mvTests.inc: details190mv_live_phase_nudge_items
    #[test]
    fn details190mv_live_phase_nudge_items() {
        use livebar::*;
        assert_eq!(Item::Tempo as usize + 1, Item::NudgeDown as usize);
        assert_eq!(Item::NudgeDown as usize + 1, Item::NudgeUp as usize);
        assert_eq!(section_of(Item::NudgeDown), Section::Left);
        assert_eq!(section_of(Item::NudgeUp), Section::Left);
        assert_eq!((default_width(Item::NudgeDown), default_width(Item::NudgeUp)), (16, 16));
    }

    // tests/TextFit190ooTests.inc: textfit190oo_menu_squeeze_keeps_the_panels_at_1920
    #[test]
    fn textfit190oo_menu_squeeze_keeps_the_panels_at_1920() {
        let mut widths = [0; GROUP_COUNT];
        widths[Group::Transport as usize] = 452;
        widths[Group::Master as usize] = 118;
        widths[Group::Record as usize] = 163;
        widths[Group::Snap as usize] = 204;
        widths[Group::Windows as usize] = 97;
        widths[Group::File as usize] = 97;
        widths[Group::Meters as usize] = 118;
        widths[Group::Output as usize] = 104;
        widths[Group::Chord as usize] = 88;
        let layout = Layout::make_default();
        let (room, gap, items, padding) = (1904, 12, 8, 8 * 8);
        let panels: i32 = layout.entries.iter().filter(|e| e.shown).map(|e| widths[e.group as usize] + gap).sum();
        assert_eq!(panels, 1549);
        // German's long titles: the Chord panel drops
        let before = fit(&layout, &widths, gap, room, 400);
        assert!(!before[Group::Chord as usize]);
        // the titles condensed just enough (menuSqueeze 275 / 300, >= 0.9): every panel stays
        let scale = ((room - panels - 8 - padding - items) as f64 / 300.0).clamp(0.9, 1.0);
        assert!(scale >= 0.9 && scale < 1.0);
        let hint = (300.0 * scale).ceil() as i32 + padding + 8;
        let after = fit(&layout, &widths, gap, room, hint);
        for e in &layout.entries {
            if e.shown {
                assert!(after[e.group as usize], "{:?}", e.group);
            }
        }
    }

    // tests/Custom190ssTests.inc: custom190ss_layout_text_and_user_presets
    #[test]
    fn custom190ss_layout_text_and_user_presets() {
        let mut l = apply_preset(Layout::make_default(), Preset::FlClassic);
        l.grouped = true;
        l.separators = false;
        l.icon_size = IconSize::Large;
        l.ui_scale = 150;
        l.set_width(Group::Output, 240);
        l.pins = vec![Pin { id: "view.mixer".into(), name: "Mixer".into(), renamed: false }];
        let t = to_string(&l);
        let back = from_string(&t, 125);
        assert!(same_look(&back, &l) && back.ui_scale == 125);
        assert!(back.one_row && back.grouped && !back.separators && back.icon_size == IconSize::Large && back.width_of(Group::Output) == 240);
        assert!(same_look(&from_string("junk", 100), &Layout::make_default()));
        assert!(from_string("v1|transport,windows", 100).is_shown(Group::Windows));

        let mut presets = Vec::new();
        assert_eq!(save_preset(&mut presets, "Mixing big", &l), 0);
        assert_eq!(save_preset(&mut presets, "Tracking", &Layout::make_default()), 1);
        assert_eq!(save_preset(&mut presets, "MIXING BIG", &Layout::make_default()), 0);
        assert_eq!(presets.len(), 2);
        assert_eq!(presets[0].name, "MIXING BIG");
        presets[0].layout = l.clone();
        let file = presets_to_text(&presets);
        let read = presets_from_text(&format!("{file}\n=nameless\nbroken line\nTracking=v1|transport\n"), 100);
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].name, "MIXING BIG");
        assert!(same_look(&read[0].layout, &l));
        assert_eq!(matching_user_preset(&read, &l), 0);
        assert!(matching_user_preset(&read, &apply_preset(l.clone(), Preset::Compact)) < 0);
        let mut current = Layout::make_default();
        current.ui_scale = 175;
        current.visible = false;
        let applied = apply_user_preset(&current, &read[0]);
        assert!(same_look(&applied, &l) && applied.ui_scale == 175 && applied.visible);
        let odd = vec![UserPreset { name: "a=b\nc|d".into(), layout: Layout::make_default() }];
        assert_eq!(presets_from_text(&presets_to_text(&odd), 100)[0].name, "a=b\nc|d");
    }

    // tests/Custom190ssTests.inc: custom190ss_new_panels_hidden_by_default_and_old_lines_get_them_hidden
    #[test]
    fn custom190ss_new_panels_hidden_by_default_and_old_lines_get_them_hidden() {
        let d = Layout::make_default();
        assert!(!d.is_shown(Group::Pinned) && !d.is_shown(Group::Worktime));
        assert_eq!(
            d.order_to_string(),
            "-link,transport,master,record,snap,windows,-multilink,file,-key,-pinned,chord,-worktime,meters,output"
        );
        let mut old = Layout::default();
        old.order_from_string("-link,transport,master,record,snap,windows,-multilink,file,-key,chord,meters,output");
        assert_eq!(old.order_to_string(), d.order_to_string());
        assert!(old.is_default());
        let mut custom = Layout::default();
        custom.order_from_string("transport,-master,snap,record,file,windows,output,meters");
        assert!(custom.index_of(Group::Transport) < custom.index_of(Group::Snap));
        assert!(!custom.is_shown(Group::Pinned) && !custom.is_shown(Group::Worktime));
        assert!(right_aligned(Group::Worktime) && !right_aligned(Group::Pinned));
        assert_eq!((group_id(Group::Pinned), group_id(Group::Worktime)), ("pinned", "worktime"));
        assert_eq!((group_of(Item::Pinned), group_of(Item::Worktime), group_of(Item::Link)), (Group::Pinned, Group::Worktime, Group::Link));
    }

    // tests/Custom190ssTests.inc: custom190ss_pins_text_round_trip_and_escaping
    #[test]
    fn custom190ss_pins_text_round_trip_and_escaping() {
        let pins = vec![
            Pin { id: "view.mixer".into(), name: "Mixer".into(), renamed: false },
            Pin { id: "menu:File > Export > MP3 file...".into(), name: "MP3: export, now".into(), renamed: true },
            Pin { id: "extra:playlist.wheelZones".into(), name: "Wheel | zones = 100%".into(), renamed: false },
        ];
        let text = pins_to_string(&pins);
        assert!(!text.contains('|') && !text.contains('\n'));
        assert_eq!(pins_from_string(&text), pins);
        assert_eq!(pins_from_string("view.mixer:Mixer:0,view.mixer:Again:0,:x:0").len(), 1);
        assert!(pins_from_string("").is_empty());
        assert_eq!(text::unescape("100%25 %zz %4"), "100% %zz %4");
        let mut l = Layout::make_default();
        l.pins = pins.clone();
        assert!(l.pins_in_row() && l.index_of_pin("view.mixer") == 0 && l.index_of_pin("nope") < 0);
        l.set_shown(Group::Pinned, true);
        assert!(!l.pins_in_row());
        assert!(!l.is_default());
        l.set_shown(Group::Pinned, false);
        assert!(l.is_default());
        l.set_shown(Group::Pinned, true);
        let m = apply_preset(l.clone(), Preset::Minimal);
        assert!(m.pins == pins && m.is_shown(Group::Pinned));
    }

    // tests/Custom190ssTests.inc: custom190ss_widths_by_hand_resizable_panels_only
    #[test]
    fn custom190ss_widths_by_hand_resizable_panels_only() {
        let mut l = Layout::make_default();
        l.set_width(Group::Snap, 196);
        l.set_width(Group::Record, 300);
        l.set_width(Group::Output, 5000);
        l.hint_width = 410;
        assert_eq!((l.width_of(Group::Snap), l.width_of(Group::Record), l.width_of(Group::Output)), (196, 0, MAX_PANEL_WIDTH));
        assert!(!l.is_default() && l.has_hand_widths());
        assert_eq!(widths_to_string(&l), "hint:410,snap:196,output:900");
        let mut back = Layout::make_default();
        widths_from_string(&mut back, &widths_to_string(&l));
        assert!(back.widths == l.widths && back.hint_width == 410);
        widths_from_string(&mut back, "snap:abc,record:200,hint:,output:120,zzz:5");
        assert_eq!((back.width_of(Group::Output), back.width_of(Group::Snap), back.width_of(Group::Record), back.hint_width), (120, 0, 0, 0));
        for g in [Group::Transport, Group::Snap, Group::Output] {
            assert!(resizable(g));
        }
        for g in [Group::Master, Group::Record, Group::Windows, Group::File, Group::Meters, Group::Multilink, Group::Link] {
            assert!(!resizable(g));
        }
        let p = apply_preset(l.clone(), Preset::Compact);
        assert!(!p.has_hand_widths() && matching_preset(&p) == Preset::Compact as usize);
        assert_eq!(matching_preset(&l), PRESET_COUNT);
    }

    // tests/UiFl115Tests.inc: flui115_toolbar_drop_and_place
    #[test]
    fn flui115_toolbar_drop_and_place() {
        let mut l = Layout::make_default();
        assert!(l.place_before(Group::File, Some(Group::Master)));
        assert_eq!(
            l.order_to_string(),
            "-link,transport,file,master,record,snap,windows,-multilink,-key,-pinned,chord,-worktime,meters,output"
        );
        assert!(!l.place_before(Group::File, Some(Group::Master)));
        assert!(l.place_before(Group::Transport, None));
        assert_eq!(l.entries.last().unwrap().group, Group::Transport);

        let shown = [(Group::Transport, 100), (Group::Master, 300), (Group::Snap, 500)];
        assert_eq!(drop_before(&shown, Group::Snap, 50), Group::Transport as usize);
        assert_eq!(drop_before(&shown, Group::Snap, 250), Group::Master as usize);
        assert_eq!(drop_before(&shown, Group::Master, 250), Group::Snap as usize);
        assert_eq!(drop_before(&shown, Group::Transport, 600), GROUP_COUNT);
    }

    // tests/UiFl115Tests.inc: flui115_toolbar_presets_and_flags
    #[test]
    fn flui115_toolbar_presets_and_flags() {
        let mut l = Layout::make_default();
        assert_eq!(matching_preset(&l), Preset::Standard as usize);
        l.icon_size = IconSize::Large;
        let mut c = apply_preset(l.clone(), Preset::Compact);
        assert_eq!(c.icon_size, IconSize::Large);
        assert!(c.is_shown(Group::Transport) && c.is_shown(Group::Snap) && !c.is_shown(Group::Meters) && !c.is_shown(Group::File));
        assert_eq!(matching_preset(&c), Preset::Compact as usize);
        c.set_shown(Group::File, true);
        assert_eq!(matching_preset(&c), PRESET_COUNT);
        assert_eq!(
            apply_preset(l, Preset::Minimal).order_to_string(),
            "-link,transport,-master,-record,-snap,windows,-multilink,-file,-key,-pinned,-chord,-worktime,-meters,-output"
        );
        let mut d = Layout::make_default();
        assert!(d.separators && d.visible && d.is_default());
        d.visible = false;
        assert!(!d.is_default());
    }

    // tests/Link190glTests.inc: link190gl_toolbar_group_hidden_in_fl_layout_first_in_order
    #[test]
    fn link190gl_toolbar_group_hidden_in_fl_layout_first_in_order() {
        let l = Layout::make_default();
        assert!(!l.is_shown(Group::Link));
        assert_eq!(l.entries[0].group, Group::Link);
        assert_eq!(group_id(Group::Link), "link");
        let mut old = Layout::default();
        old.order_from_string("transport,master,record,snap,windows,-multilink,file,-key,chord,meters,output");
        assert_eq!(old.entries[0].group, Group::Link);
        assert!(!old.is_shown(Group::Link));
        old.set_shown(Group::Link, true);
        let mut again = Layout::default();
        again.order_from_string(&old.order_to_string());
        assert!(again.is_shown(Group::Link));
    }

    // tests/Multilink177bTests.inc: multilink177b_switch_menu_and_toolbar (the toolbar part)
    #[test]
    fn multilink177b_switch_menu_and_toolbar() {
        let d = Layout::make_default();
        assert!(!d.is_shown(Group::Multilink) && d.is_shown(Group::Windows));
        assert!(d.order_to_string().contains("windows,-multilink,file"));
        let mut old = Layout::default();
        old.order_from_string("transport,master,record,snap,windows,file,chord,meters,output");
        assert!(!old.is_shown(Group::Multilink) && old.is_default());
        let mut shown = d.clone();
        shown.set_shown(Group::Multilink, true);
        let mut back = Layout::default();
        back.order_from_string(&shown.order_to_string());
        assert!(back.is_shown(Group::Multilink) && !back.is_default());
        assert_eq!(matching_preset(&d), Preset::Standard as usize);
        let widths = [100; GROUP_COUNT];
        let shown_count = shown.entries.iter().filter(|e| e.shown).count() as i32;
        let v = fit(&shown, &widths, 10, (shown_count - 1) * 110 + 300, 300);
        assert!(v[Group::Multilink as usize] && !v[Group::Chord as usize]);
    }

    // tests/Logger181bTests.inc: toolbar181b_chord_panel_is_on_the_default_toolbar
    #[test]
    fn toolbar181b_chord_panel_is_on_the_default_toolbar() {
        let mut d = Layout::make_default();
        assert!(d.is_shown(Group::Chord) && d.is_default());
        assert!(d.order_to_string().contains("chord,-worktime,meters"));
        let mut old = Layout::default();
        old.order_from_string("transport,master,record,snap,windows,file,meters,output");
        assert!(old.is_shown(Group::Chord) && old.is_default());
        let mut custom = Layout::default();
        custom.order_from_string("transport,-master,snap,record,file,windows,output,meters");
        assert_eq!(
            custom.order_to_string(),
            "-link,transport,-master,snap,record,file,-key,-pinned,-chord,-worktime,windows,-multilink,output,meters"
        );
        assert!(!custom.is_shown(Group::Chord));
        custom.set_shown(Group::Chord, true);
        let mut again = Layout::default();
        again.order_from_string(&custom.order_to_string());
        assert!(again.is_shown(Group::Chord));
        assert_eq!(
            again.order_to_string(),
            "-link,transport,-master,snap,record,file,-key,-pinned,chord,-worktime,windows,-multilink,output,meters"
        );
        let mut hidden = Layout::default();
        hidden.order_from_string("transport,master,record,snap,windows,file,-meters,output");
        assert!(!hidden.is_shown(Group::Chord) && !hidden.is_shown(Group::Meters) && hidden.is_shown(Group::Output));
        let mut compact = Layout::default();
        compact.order_from_string(&apply_preset(Layout::make_default(), Preset::Compact).order_to_string());
        assert_eq!(matching_preset(&compact), Preset::Compact as usize);
        d.set_shown(Group::Chord, false);
        assert!(!d.is_default());
        let mut back = Layout::default();
        back.order_from_string(&d.order_to_string());
        assert!(!back.is_shown(Group::Chord));
    }
}
