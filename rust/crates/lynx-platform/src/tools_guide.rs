//! Port of `src/core/ToolsGuide.h`: LYNX's own Tools guide.
//!
//! One searchable list of the main windows, the toolbar's controls, the editing tools, the
//! built-in instruments and effects and the help tools, each with what it is, when to use it, its
//! key (from the key map) and "Show me", which opens the window and rings the control with a coach
//! mark. A short tour of the main windows runs on the same coach mark.
//!
//! This module holds the hand-written part (the windows, toolbar and help rows: what / when, the
//! control each points at, the layouts that show it), the tour's stops, the saved state and the
//! search. The instruments and effects come from the plugin menus' lists and the site's catalogue
//! ([`crate::tools_guide_catalog`]), so the guide follows the app.

use crate::action_search;
use lynx_core::layoutstyle;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    Windows,
    Toolbar,
    Editing,
    Instruments,
    Effects,
    Help,
}

pub const GROUP_COUNT: usize = 6;

impl Group {
    pub const ALL: [Group; GROUP_COUNT] = [Group::Windows, Group::Toolbar, Group::Editing, Group::Instruments, Group::Effects, Group::Help];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Group::Windows => "Windows",
            Group::Toolbar => "Toolbar",
            Group::Editing => "Editing tools",
            Group::Instruments => "Instruments",
            Group::Effects => "Effects",
            Group::Help => "Help and search",
        }
    }
}

pub mod layouts {
    pub const PATTERN: u32 = 1;
    pub const CLIP_LAUNCH: u32 = 2;
    pub const SIMPLE: u32 = 4;
    pub const EVERY: u32 = 7;
}

pub fn layout_bit(style: layoutstyle::Style) -> u32 {
    match style {
        layoutstyle::Style::ClipLaunch => layouts::CLIP_LAUNCH,
        layoutstyle::Style::Simple => layouts::SIMPLE,
        layoutstyle::Style::Pattern => layouts::PATTERN,
    }
}

/// The hand-written rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// Stable ("win.playlist").
    pub id: &'static str,
    pub group: Group,
    /// English, for translation.
    pub name: &'static str,
    /// English: what it is, one sentence.
    pub what: &'static str,
    /// English: when to use it ("" = none).
    pub when: &'static str,
    /// The key-map action whose keys are shown ("" = none).
    pub action: &'static str,
    /// What Show me opens first when the target isn't on screen.
    pub open: &'static str,
    /// What Show me rings.
    pub target: &'static str,
    pub layouts: u32,
    /// `howtowin` value for "How to use..." (-1 = none).
    pub howto: i32,
}

/// `howto::Window` values (kept as ints so this module needs no UI).
pub mod howtowin {
    pub const PLAYLIST: i32 = 0;
    pub const CHANNEL_RACK: i32 = 1;
    pub const PIANO_ROLL: i32 = 2;
    pub const MIXER: i32 = 3;
    pub const BROWSER: i32 = 4;
    pub const CLIP_GRID: i32 = 5;
    pub const DEVICE_VIEW: i32 = 6;
    pub const SIMPLE: i32 = 7;
    pub const TRACKER: i32 = 8;
    pub const SETTINGS: i32 = 10;
}

pub static ITEMS: &[Item] = &[
    Item { id: "win.browser", group: Group::Windows, name: "Browser", what: "Your samples, loops, presets, plugins and projects, with a search box.", when: "To find a sound and drag it into the project.", action: "panel.browser", open: "panel:browser", target: "panel:browser", layouts: layouts::EVERY, howto: howtowin::BROWSER },
    Item { id: "win.channelRack", group: Group::Windows, name: "Channel rack", what: "The project's instruments and samples, one row each, with a step sequencer.", when: "To make a beat, and to pick the instrument the Piano roll edits.", action: "panel.channelRack", open: "panel:channelRack", target: "panel:channelRack", layouts: layouts::PATTERN, howto: howtowin::CHANNEL_RACK },
    Item { id: "win.pianoRoll", group: Group::Windows, name: "Piano roll", what: "Draws and edits the notes of one instrument in the current pattern.", when: "To write melodies, chords and bass lines.", action: "panel.pianoRoll", open: "panel:pianoRoll", target: "panel:pianoRoll", layouts: layouts::PATTERN, howto: howtowin::PIANO_ROLL },
    Item { id: "win.playlist", group: Group::Windows, name: "Playlist", what: "The song's timeline: patterns, audio and automation clips on tracks.", when: "To arrange the whole song from your patterns and sounds.", action: "panel.playlist", open: "panel:playlist", target: "panel:playlist", layouts: layouts::PATTERN | layouts::CLIP_LAUNCH, howto: howtowin::PLAYLIST },
    Item { id: "win.mixer", group: Group::Windows, name: "Mixer", what: "Inserts with effect slots and faders; every sound ends in the Master.", when: "To balance levels, add effects and send sounds to each other.", action: "panel.mixer", open: "panel:mixer", target: "panel:mixer", layouts: layouts::EVERY, howto: howtowin::MIXER },
    Item { id: "win.clipGrid", group: Group::Windows, name: "Clip grid", what: "Tracks as columns and scenes as rows: clips and scenes start in time with the song.", when: "To jam, try ideas side by side and play live.", action: "", open: "", target: "panel:clipGrid", layouts: layouts::CLIP_LAUNCH, howto: howtowin::CLIP_GRID },
    Item { id: "win.detail", group: Group::Windows, name: "Clip view and Device view", what: "Under the grid: the selected clip's notes or audio, or the selected track's instrument and effects.", when: "To edit a clip, or to add and tweak a track's devices.", action: "view.detailToggle", open: "", target: "panel:detail", layouts: layouts::CLIP_LAUNCH, howto: howtowin::DEVICE_VIEW },
    Item { id: "win.tracker", group: Group::Windows, name: "Tracker", what: "The pattern's notes as rows and channels, typed in with the computer keyboard.", when: "If you like entering notes row by row, as in a tracker.", action: "view.tracker", open: "action:view.tracker", target: "window:tracker", layouts: layouts::PATTERN, howto: howtowin::TRACKER },
    Item { id: "win.audioEditor", group: Group::Windows, name: "Audio editor", what: "Edits a recorded or imported sound: cut, fade, normalize and more.", when: "To clean up a recording or shape a sample.", action: "view.audioEditor", open: "", target: "tip:Audio editor|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "win.analyseSample", group: Group::Windows, name: "Analyse sample", what: "Finds a sample's tempo (with half and double), key with its Camelot code, length in bars and loudness, and gets audio from a link.", when: "To use a downloaded beat or loop: set the project's tempo and key from it, fit it to the project, drag it to the Playlist.", action: "tools.analyseSample", open: "action:tools.analyseSample", target: "window:analyseSample", layouts: layouts::EVERY, howto: -1 },
    Item { id: "win.pluginPicker", group: Group::Windows, name: "Plugin picker", what: "Every instrument and effect you can add, sorted by category.", when: "To see what you can add and pick one.", action: "panel.quickAdd", open: "", target: "tip:Plugin picker|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "win.settings", group: Group::Windows, name: "Settings", what: "Audio and MIDI devices, plugin folders, the look, the language and the LYNX extras.", when: "To set up your sound card, your plugins or how LYNX looks.", action: "view.settings", open: "action:view.settings", target: "window:settings", layouts: layouts::EVERY, howto: howtowin::SETTINGS },
    Item { id: "simple.addTrack", group: Group::Windows, name: "Add track", what: "Adds a track: your voice, an instrument, drums, a sampler or loops.", when: "To start a new part of the song.", action: "", open: "", target: "id:simple.addTrack", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.dock", group: Group::Windows, name: "Track dock", what: "Under the tracks: the selected track's instrument, keyboard, editor and effects.", when: "To play, edit and shape the selected track.", action: "", open: "", target: "id:simple.dock", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.loops", group: Group::Windows, name: "Loops", what: "Ready-made loops that follow the song's tempo and key.", when: "To build a song quickly: drag a loop onto the timeline.", action: "", open: "", target: "id:simple.loops|id:simple.dropLane", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.key", group: Group::Windows, name: "Song key", what: "The song's key: chords and loops follow it.", when: "Before you add chords and loops.", action: "", open: "", target: "id:toolbar.key", layouts: layouts::SIMPLE | layouts::CLIP_LAUNCH, howto: -1 },
    Item { id: "simple.keyboard", group: Group::Windows, name: "Keyboard", what: "Plays the selected track from the screen: a piano, Scale keys that stay in the song's key, or a Chord pad.", when: "To try a melody or chords before you record them.", action: "", open: "", target: "id:simple.dock.keyboard|id:simple.dock", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.editor", group: Group::Windows, name: "Editor", what: "Draws and edits the selected track's notes.", when: "To fix a wrong note or write new ones by hand.", action: "", open: "", target: "id:simple.dock.editor|id:simple.dock", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.effects", group: Group::Windows, name: "Effects", what: "The selected track's effect chain: add effects, pick presets and blend the whole chain with the dry sound.", when: "To give a track its sound: reverb, delay, distortion and more.", action: "", open: "", target: "id:simple.dock.effects|id:simple.dock", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.pads", group: Group::Windows, name: "Pads", what: "A Sampler track's 16 pads: each one holds a sound and how it plays.", when: "To build a kit or play chopped samples.", action: "", open: "", target: "id:simple.dock.pads|id:simple.dock", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.drumMachine", group: Group::Windows, name: "Drum Machine", what: "A drum track's step grid, with patterns A to H, length and swing.", when: "To program a beat step by step.", action: "", open: "", target: "id:simple.dock.steps|id:simple.dock", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.controls", group: Group::Windows, name: "Controls", what: "Eight big knobs for the track's main settings: its sound, its effects and its level.", when: "For quick changes without opening each effect.", action: "", open: "", target: "id:simple.dock.controls|id:simple.dock", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.tuner", group: Group::Windows, name: "Tuner", what: "Shows the pitch of a guitar, a bass or a voice on the selected track's input.", when: "Before you record an instrument.", action: "", open: "", target: "id:simple.tuner|id:simple.dock", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.lyrics", group: Group::Windows, name: "Lyrics and notes", what: "A text panel beside the timeline for the song's lyrics and your notes, saved with the project.", when: "To keep the words in front of you while you record.", action: "", open: "", target: "id:simple.lyrics|id:simple.addTrack", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.automation", group: Group::Windows, name: "Automation", what: "Shows a line on each track to draw how the volume, the pan or an effect changes over time.", when: "For fades, build-ups and effects that change during the song.", action: "", open: "", target: "id:simple.automation|id:simple.addTrack", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.sections", group: Group::Windows, name: "Sections", what: "Names the parts of the song (Intro, Verse, Chorus...) on a lane; a part moves or copies with everything under it.", when: "To shape the song's structure quickly.", action: "", open: "", target: "id:simple.sections|id:simple.addTrack", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.starters", group: Group::Windows, name: "Start from", what: "Ready-made beats of many genres that start a song in one click.", when: "When the project is empty and you want a quick start.", action: "", open: "", target: "id:simple.starters|id:simple.addTrack", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "simple.finish", group: Group::Windows, name: "Finish", what: "Gives the whole song a master look, then saves it as WAV or MP3.", when: "When the song is done.", action: "", open: "", target: "id:simple.finish", layouts: layouts::SIMPLE, howto: howtowin::SIMPLE },
    Item { id: "tb.play", group: Group::Toolbar, name: "Play", what: "Plays the pattern or the song; pressed again, stops where playback started.", when: "", action: "transport.playStop", open: "", target: "tip:Play|id:toolbar.play|panel:toolbarOverflow", layouts: layouts::EVERY, howto: -1 },
    Item { id: "tb.record", group: Group::Toolbar, name: "Record", what: "Records audio or notes into the project.", when: "To record your voice, an instrument or notes you play.", action: "transport.record", open: "", target: "tip:Record|id:toolbar.record|panel:toolbarOverflow", layouts: layouts::EVERY, howto: -1 },
    Item { id: "tb.mode", group: Group::Toolbar, name: "Pattern and Song mode", what: "Pattern mode plays only the pattern you're editing; Song mode plays the whole Playlist.", when: "Song mode to hear the arrangement, Pattern mode to work on one pattern.", action: "transport.toggleMode", open: "", target: "tip:Song mode|id:toolbar.songMode|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "tb.tempo", group: Group::Toolbar, name: "Tempo (BPM)", what: "The song's speed in beats per minute: drag it up or down, or double-click to type.", when: "", action: "", open: "", target: "tip:Tempo (BPM)|id:toolbar.tempo|panel:toolbarOverflow", layouts: layouts::EVERY, howto: -1 },
    Item { id: "tb.metronome", group: Group::Toolbar, name: "Metronome", what: "A click on every beat while you play or record.", when: "To stay in time while you record.", action: "transport.metronome", open: "", target: "tip:Metronome|panel:toolbarOverflow", layouts: layouts::EVERY, howto: -1 },
    Item { id: "tb.typingPiano", group: Group::Toolbar, name: "Typing keyboard to piano", what: "Plays notes from your computer keyboard: two rows of keys are a piano.", when: "When you have no MIDI keyboard.", action: "view.typingPiano", open: "", target: "tip:Typing keyboard to piano|panel:toolbarOverflow", layouts: layouts::PATTERN | layouts::CLIP_LAUNCH, howto: -1 },
    Item { id: "tb.tapTempo", group: Group::Toolbar, name: "Tempo tapper", what: "Tap in time and the tempo follows your taps.", when: "To find the tempo of a song you hear.", action: "view.tempoTapper", open: "", target: "tip:Tempo tapper|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "tb.snap", group: Group::Toolbar, name: "Snap", what: "The grid that notes and clips snap to when you draw or move them.", when: "", action: "", open: "", target: "tip:Snap|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "tb.pattern", group: Group::Toolbar, name: "Pattern", what: "The pattern you're editing: the Channel rack and the Piano roll show it, the Playlist places it.", when: "", action: "", open: "", target: "tip:Pattern|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "tb.masterVolume", group: Group::Toolbar, name: "Master volume", what: "The level of everything you hear.", when: "", action: "", open: "", target: "tip:Master volume|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "tb.cpu", group: Group::Toolbar, name: "CPU, memory and polyphony", what: "How much of the computer the project uses, and how many voices play.", when: "When the sound crackles: see what is heavy.", action: "", open: "", target: "tip:CPU, memory and polyphony|id:toolbar.cpu|panel:toolbarOverflow", layouts: layouts::PATTERN | layouts::CLIP_LAUNCH, howto: -1 },
    Item { id: "tb.output", group: Group::Toolbar, name: "Output monitor", what: "A scope and a peak meter of what you hear.", when: "", action: "", open: "", target: "tip:Output monitor|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "tb.undo", group: Group::Toolbar, name: "Undo", what: "Takes back the last change; the Undo history lists them all.", when: "", action: "edit.undo", open: "", target: "tip:Undo|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "tb.save", group: Group::Toolbar, name: "Save project", what: "Saves the project; the File menu has Save as.", when: "", action: "file.save", open: "", target: "tip:Save project|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "tb.export", group: Group::Toolbar, name: "Export audio", what: "Renders the song to an audio file you can share.", when: "When the song is done.", action: "file.export", open: "", target: "tip:Export audio|panel:toolbarOverflow", layouts: layouts::PATTERN, howto: -1 },
    Item { id: "help.palette", group: Group::Help, name: "Command palette", what: "Type a few letters to find and run any command, menu item, setting or LYNX extra.", when: "When you know what you want but not where it is.", action: "view.commandPalette", open: "action:view.commandPalette", target: "id:palette", layouts: layouts::EVERY, howto: -1 },
    Item { id: "help.hintBar", group: Group::Help, name: "Hint bar", what: "Says what the control under the mouse does, and its keys.", when: "Point at anything you don't know.", action: "", open: "", target: "panel:hintBar", layouts: layouts::EVERY, howto: -1 },
    Item { id: "help.shortcuts", group: Group::Help, name: "Shortcut sheet", what: "Every key of every window on one sheet.", when: "", action: "help.shortcuts", open: "action:help.shortcuts", target: "panel:shortcuts", layouts: layouts::EVERY, howto: -1 },
];

pub fn items() -> &'static [Item] {
    ITEMS
}

pub fn find_item(id: &str) -> Option<&'static Item> {
    items().iter().find(|i| i.id == id)
}

/// Six stops per layout, each a row's Show me; the last one says where the Tools guide is.
pub fn tour_stops(style: layoutstyle::Style) -> Vec<&'static str> {
    match style {
        layoutstyle::Style::ClipLaunch => {
            vec!["win.browser", "win.clipGrid", "win.detail", "win.playlist", "win.mixer", "help.hintBar"]
        }
        layoutstyle::Style::Simple => vec!["simple.addTrack", "simple.dock", "simple.loops", "simple.key", "simple.finish", "help.hintBar"],
        layoutstyle::Style::Pattern => {
            vec!["win.browser", "win.channelRack", "win.pianoRoll", "win.playlist", "win.mixer", "help.hintBar"]
        }
    }
}

/// What is kept in the settings folder (tools-guide.txt).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The first-run offer was shown (it is never shown again).
    pub tour_offered: bool,
    /// The tour ran to its end or was skipped.
    pub tour_done: bool,
}

pub fn serialize(s: &State) -> String {
    format!("tourOffered={}\ntourDone={}\n", s.tour_offered as i32, s.tour_done as i32)
}

pub fn parse(text: &str) -> State {
    let mut s = State::default();
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some(eq) = line.find('=') else { continue };
        let name = &line[..eq];
        let on = &line[eq + 1..] == "1";
        match name {
            "tourOffered" => s.tour_offered = on,
            "tourDone" => s.tour_done = on,
            _ => {}
        }
    }
    s
}

/// The first-run offer: once, never after it was shown or the tour was taken (Help reopens the tour any time).
pub fn should_offer(s: &State) -> bool {
    !s.tour_offered && !s.tour_done
}

/// One alternative of a target string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Locator {
    /// A component ID to search inside ("" = the whole window).
    pub scope: String,
    /// panel, window, id, tip
    pub kind: String,
    pub value: String,
}

/// Targets ("where it is"): alternatives separated by '|', the first one on screen wins. Each is
/// `panel:<id>`, `window:<key>`, `id:<componentID>` or `tip:<English>`, optionally scoped:
/// `in:<componentID>/tip:Draw`.
pub fn parse_target(target: &str) -> Vec<Locator> {
    let mut out = Vec::new();
    let mut at = 0;
    while at <= target.len() {
        let end = target[at..].find('|').map(|i| at + i).unwrap_or(target.len());
        let mut part = &target[at..end];
        at = end + 1;
        if part.is_empty() {
            continue;
        }
        let mut locator = Locator::default();
        if let Some(rest) = part.strip_prefix("in:") {
            let Some(slash) = rest.find('/') else { continue };
            locator.scope = rest[..slash].to_owned();
            part = &rest[slash + 1..];
        }
        let Some(colon) = part.find(':') else { continue };
        if colon == 0 || colon + 1 >= part.len() {
            continue;
        }
        locator.kind = part[..colon].to_owned();
        locator.value = part[colon + 1..].to_owned();
        if matches!(locator.kind.as_str(), "panel" | "window" | "id" | "tip") {
            out.push(locator);
        }
    }
    out
}

/// A row as the window lists it (the hand-written items and the generated ones).
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub id: String,
    pub group: Group,
    /// Shown name (the UI language) and its English.
    pub name: String,
    pub english: String,
    /// What it is.
    pub what: String,
    pub what_english: String,
    /// When to use it ("" = none).
    pub when: String,
    /// Instruments and effects: their category, shown as a tag.
    pub category: String,
    /// The key map's keys, as shown.
    pub keys: String,
    /// As `Item`.
    pub action: String,
    pub open: String,
    pub target: String,
    pub howto: i32,
    /// A built-in plugin's wiki page ("" = none).
    pub wiki: String,
}

/// The rows that match `query` in `group` (-1 = all groups), in list order for an empty query, else
/// best first (the command palette's matcher: accents and case folded, the UI language and English,
/// initials, loose letters).
pub fn filter(rows: &[Row], query: &str, group: i32) -> Vec<usize> {
    let mut entries = Vec::with_capacity(rows.len());
    let mut index = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        if group >= 0 && r.group.index() as i32 != group {
            continue;
        }
        entries.push(action_search::Entry::new(
            &r.id,
            &r.name,
            &r.english,
            &format!("{} | {} | {} | {}", r.what, r.what_english, r.category, r.when),
            &r.keys,
        ));
        index.push(i);
    }
    action_search::find(&entries, query, &[])
        .into_iter()
        .map(|found| index[found])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools_guide_catalog as catalog;
    use std::collections::HashSet;

    #[test]
    fn toolsguide190vg_rows_and_tour() {
        let mut ids = HashSet::new();
        for i in items() {
            // (unique ids)
            assert!(ids.insert(i.id));
            assert!(!i.name.is_empty() && !i.what.is_empty() && i.layouts != 0 && (i.layouts & !layouts::EVERY) == 0);
            assert!(!parse_target(i.target).is_empty());
            assert!(i.open.is_empty() || i.open.starts_with("panel:") || i.open.starts_with("action:"));
        }
        for s in [layoutstyle::Style::Pattern, layoutstyle::Style::ClipLaunch, layoutstyle::Style::Simple] {
            let stops = tour_stops(s);
            assert_eq!(stops.len(), 6);
            for id in stops {
                let i = find_item(id).expect("a tour stop names a row");
                assert!((i.layouts & layout_bit(s)) != 0);
            }
        }
    }

    #[test]
    fn toolsguide190vg_state_and_targets() {
        let mut s = State::default();
        assert!(should_offer(&s));
        assert_eq!(parse(&serialize(&s)), s);
        s.tour_offered = true;
        assert!(!should_offer(&s));
        assert_eq!(parse(&serialize(&s)), s);
        s.tour_done = true;
        assert_eq!(parse(&serialize(&s)), s);
        assert!(!should_offer(&parse("tourDone=1\r\n")));
        assert!(should_offer(&parse("garbage\nother=1\n")));

        let t = parse_target("tip:Plugin picker|in:pianoRoll/tip:Draw|id:mixer.slots|bogus|panel:|window:tracker|in:noslash");
        assert_eq!(t.len(), 4);
        assert!(t[0].kind == "tip" && t[0].value == "Plugin picker" && t[0].scope.is_empty());
        assert!(t[1].kind == "tip" && t[1].value == "Draw" && t[1].scope == "pianoRoll");
        assert!(t[2].kind == "id" && t[2].value == "mixer.slots");
        assert!(t[3].kind == "window" && t[3].value == "tracker");
    }

    #[test]
    fn toolsguide190vg_search() {
        let mut rows = Vec::new();
        let mut row = |id: &str, g: Group, name: &str, what: &str, category: &str| {
            let r = Row {
                id: id.to_owned(),
                group: g,
                name: name.to_owned(),
                english: name.to_owned(),
                what: what.to_owned(),
                what_english: what.to_owned(),
                category: category.to_owned(),
                ..Row::default()
            };
            rows.push(r);
        };
        row("win.mixer", Group::Windows, "Mixer", "Inserts with effect slots and faders", "");
        row("tb.metronome", Group::Toolbar, "Metronome", "A click on every beat", "");
        row("fx.atrium", Group::Effects, "Atrium", "Room and chamber reverb", "Reverb");
        row("fx.edison", Group::Effects, "Edison", "Audio recorder and editor", "Routing");
        row("gen.sakura", Group::Instruments, "Sakura", "Physical-modelling string synth", "Synths");
        assert_eq!(filter(&rows, "", -1).len(), rows.len());
        assert_eq!(filter(&rows, "", -1).first().copied(), Some(0)); // (list order for an empty query)
        assert_eq!(filter(&rows, "", Group::Effects.index() as i32).len(), 2);
        // (found by its words and its category, not only its name)
        let reverb = filter(&rows, "reverb", -1);
        assert!(reverb.len() == 1 && rows[reverb[0]].id == "fx.atrium");
        let loose = filter(&rows, "mtrnm", -1);
        assert!(loose.len() == 1 && rows[loose[0]].id == "tb.metronome");
        assert_eq!(filter(&rows, "MIXER", -1).len(), 1);
        assert!(filter(&rows, "zzqq", -1).is_empty());
        assert!(filter(&rows, "synth", Group::Effects.index() as i32).is_empty());
    }

    #[test]
    fn toolsguide190vg_catalogue() {
        let cats: HashSet<&str> = catalog::CATEGORIES.iter().map(|c| c.id).collect();
        let mut ids = HashSet::new();
        let mut n = 0;
        for p in &catalog::PLUGINS {
            n += 1;
            assert!(ids.insert(p.id));
            assert!(cats.contains(p.category));
            assert!(p.what.len() > 10);
        }
        assert!(n >= 200);
    }
}
