//! Port of the Channel Rack's MIDI import flow in `src/ui/ChannelRackComponent.cpp` (`importMidiOnChannel`): the
//! guards, the "no notes" answer and the import into a channel. The file dialog and the import window stay the host;
//! the MIDI parsing and import themselves are `lynx-midi`'s port.

use lynx_core::song::Song;
use lynx_midi::midi_import::{self, Options, ParsedMidi};

use crate::render::{WindowHost, WindowSpec};

use super::freeze;

/// What the rack does with a dropped / chosen MIDI file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MidiImportOutcome {
    /// No channel: the full "Import MIDI data" window is the host's.
    Delegated,
    /// No pattern, or the channel is gone.
    Ignored,
    /// A frozen channel plays its rendered audio: notes would not be heard.
    RefusedFrozen(String),
    /// The file could not be read.
    Unreadable(String),
    /// Every group is empty: nothing to import.
    NoNotes(String),
    /// The notes added to the channel's pattern.
    Imported(Vec<usize>),
}

/// The channel's MIDI import choices, kept between imports (FL keeps the window's choices).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelMidiImportOptions(pub Options);

/// Imports `parsed` into `channel`'s part of the current pattern. `with_window` is the host's dialog; this is the
/// decision once the options are known.
pub fn import_midi_on_channel(
    song: &mut Song,
    channel: i32,
    file_name: &str,
    parsed: Result<&ParsedMidi, String>,
    options: &Options,
) -> MidiImportOutcome {
    if channel < 0 {
        return MidiImportOutcome::Delegated;
    }
    if song.patterns.is_empty() || channel >= song.channels.size() as i32 {
        return MidiImportOutcome::Ignored;
    }
    if let Some(notice) = freeze::refuse_frozen_edit(song, channel) {
        return MidiImportOutcome::RefusedFrozen(notice);
    }
    let midi = match parsed {
        Ok(m) => m,
        Err(error) => return MidiImportOutcome::Unreadable(format!("{file_name} could not be read: {error}")),
    };
    if midi_import::groups(midi, options).is_empty() {
        return MidiImportOutcome::NoNotes(format!("{file_name} has no notes"));
    }
    match midi_import::import_into_channel(song, channel, midi, options) {
        Ok(added) => MidiImportOutcome::Imported(added),
        Err(error) => MidiImportOutcome::Unreadable(format!("{file_name} could not be read: {error}")),
    }
}

/// The "Import MIDI data" window's state (`MidiImportWindow` in `src/ui/Dialogs.cpp`): the option switches, the
/// track / channel / controller choices and the options the Accept returns. The JUCE widgets stay the host.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiImportWindow {
    pub file_name: String,
    pub piano_roll: bool,
    pub event_lane: bool,
    pub kept: Options,
    pub new_project: bool,
    pub realign: bool,
    pub time_signatures: bool,
    pub per_track: bool,
    pub mixer_tracks: bool,
    pub zero_velocity: bool,
    pub blend: bool,
    pub midi_out: bool,
    /// The track choices' ids (-1 = all tracks).
    pub track_ids: Vec<i32>,
    /// Index into `track_ids`.
    pub selected_track: usize,
    pub channels: u16,
    /// The controller choices (CC numbers; -1 = none).
    pub controller_ids: Vec<i32>,
    pub selected_controller: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionRow {
    pub id: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub on: bool,
}

impl MidiImportWindow {
    pub fn window_title() -> &'static str {
        "Import MIDI data"
    }

    pub fn new(file_name: &str, midi: &ParsedMidi, o: &Options, piano_roll: bool, event_lane: bool) -> Self {
        let mut track_ids = vec![-1];
        for t in midi_import::tracks_with_content(midi) {
            track_ids.push(t);
        }
        let selected_track = track_ids.iter().position(|&t| t == o.track).unwrap_or(0);
        let mut controller_ids = vec![-1];
        let present: std::collections::BTreeSet<u8> =
            midi.events.iter().filter(|e| (e.status & 0xF0) == 0xB0).map(|e| e.data1).collect();
        if event_lane {
            controller_ids.extend(0..128);
        } else {
            for cc in [7, 11, 10] {
                if present.contains(&(cc as u8)) || cc == o.controller {
                    controller_ids.push(cc);
                }
            }
        }
        let selected_controller = controller_ids.iter().position(|&c| c == o.controller).unwrap_or(0);
        Self {
            file_name: file_name.into(),
            piano_roll,
            event_lane,
            kept: *o,
            new_project: o.new_project,
            realign: o.realign,
            time_signatures: o.time_signatures,
            per_track: o.per_track,
            mixer_tracks: o.mixer_tracks,
            zero_velocity: o.zero_velocity_notes,
            blend: o.blend,
            midi_out: o.midi_out,
            track_ids,
            selected_track,
            channels: o.channels,
            controller_ids,
            selected_controller,
        }
    }

    pub fn window(&self) -> WindowSpec {
        WindowSpec::alert(format!("{}: {}", Self::window_title(), self.file_name), 400, 0)
    }

    /// Opens the import window on the host (the modal JUCE alert itself stays the host's).
    pub fn show(&self, host: &mut dyn WindowHost) {
        host.open_window(self.window());
    }

    /// FL's two columns of options (the Event editor has no Blend and no project options).
    pub fn option_rows(&self) -> Vec<OptionRow> {
        let row = |id, label, hint, on| OptionRow { id, label, hint, on };
        let mut out = Vec::new();
        if self.event_lane {
            out.push(row("realign", "Realign events", "Removes any silent part at the beginning", self.realign));
            out.push(row("timeSignatures", "Import time signatures", "Adds the file's time signature to the pattern's markers", self.time_signatures));
            out.push(row("zeroVelocity", "Import zero velocity notes", "Don't treat note on messages with zero velocity as note off", self.zero_velocity));
        } else if self.piano_roll {
            out.push(row("blend", "Blend with existing data", "Don't delete the channel's notes before importing", self.blend));
            out.push(row("realign", "Realign events", "Removes any silent part at the beginning", self.realign));
            out.push(row("zeroVelocity", "Import zero velocity notes", "Don't treat note on messages with zero velocity as note off", self.zero_velocity));
        } else {
            out.push(row("newProject", "Start new project", "Start a blank project, or add to the open one", self.new_project));
            out.push(row("realign", "Realign events", "Removes any silent part at the beginning", self.realign));
            out.push(row("timeSignatures", "Import time signatures", "The file's time signature becomes the new project's", self.time_signatures));
            out.push(row("perTrack", "Create one channel per track", "One channel per track, or per MIDI channel", self.per_track));
            out.push(row("mixerTracks", "Set mixer tracks for new channels", "Route new channels to consecutive mixer tracks", self.mixer_tracks));
            out.push(row("zeroVelocity", "Import zero velocity notes", "Don't treat note on messages with zero velocity as note off", self.zero_velocity));
        }
        out
    }

    pub fn track_labels(&self, midi: &ParsedMidi) -> Vec<String> {
        let mut out = vec!["All tracks".to_string()];
        for &t in &self.track_ids[1..] {
            let name = midi.track_names.get(t as usize).cloned().unwrap_or_default();
            out.push(format!("{}. {}", t + 1, if name.is_empty() { format!("Track {}", t + 1) } else { name }));
        }
        out
    }

    /// The controller choices' labels ("*" when the file has that controller).
    pub fn controller_labels(&self, midi: &ParsedMidi) -> Vec<String> {
        let present: std::collections::BTreeSet<u8> =
            midi.events.iter().filter(|e| (e.status & 0xF0) == 0xB0).map(|e| e.data1).collect();
        self.controller_ids
            .iter()
            .map(|&cc| match (self.event_lane, cc) {
                (_, -1) => if self.event_lane { "---".to_string() } else { "None".to_string() },
                (true, cc) => format!("{cc}{}", if present.contains(&(cc as u8)) { " *" } else { "" }),
                (false, 7) => "CC 7 (volume) → channel volume".to_string(),
                (false, 11) => "CC 11 (expression) → channel volume".to_string(),
                (false, 10) => "CC 10 (pan) → channel pan".to_string(),
                (false, cc) => format!("CC {cc}"),
            })
            .collect()
    }

    pub fn toggle(&mut self, id: &str, on: bool) {
        match id {
            "newProject" => self.new_project = on,
            "realign" => self.realign = on,
            "timeSignatures" => self.time_signatures = on,
            "perTrack" => self.per_track = on,
            "mixerTracks" => self.mixer_tracks = on,
            "zeroVelocity" => self.zero_velocity = on,
            "blend" => self.blend = on,
            _ => {}
        }
    }

    pub fn set_track(&mut self, track: i32) {
        self.selected_track = self.track_ids.iter().position(|&t| t == track).unwrap_or(0);
    }

    pub fn set_controller(&mut self, cc: i32) {
        self.selected_controller = self.controller_ids.iter().position(|&c| c == cc).unwrap_or(0);
    }

    /// The options Accept returns.
    pub fn options(&self) -> Options {
        let mut o = self.kept;
        if self.event_lane {
            o.time_signatures = self.time_signatures;
        } else if self.piano_roll {
            o.blend = self.blend;
        } else {
            o.new_project = self.new_project;
            o.per_track = self.per_track;
            o.time_signatures = self.time_signatures;
            o.mixer_tracks = self.mixer_tracks;
            o.midi_out = self.midi_out;
        }
        o.realign = self.realign;
        o.zero_velocity_notes = self.zero_velocity;
        o.track = self.track_ids.get(self.selected_track).copied().unwrap_or(-1);
        o.channels = self.channels;
        o.controller = self.controller_ids.get(self.selected_controller).copied().unwrap_or(-1);
        o
    }

    /// The content area's size (the option rows in two columns).
    pub fn content_size(&self) -> (i32, i32) {
        let rows = if self.piano_roll || self.event_lane { 3 } else { 4 };
        let options = self.option_rows().len() as i32;
        (440, rows * 30 + 22 + ((options + 1) / 2) * 26 + 12)
    }
}

/// The "Which channels to import?" grid's cell under a point (C++ `MidiChannelFilter`): 8 columns, the
/// second half of the height for channels 9-16.
pub fn channel_cell(x: i32, y: i32, width: i32, height: i32) -> i32 {
    if width <= 0 || height <= 0 {
        return 0;
    }
    let col = (x as f64 / (width as f64 / 8.0)) as i32;
    col.clamp(0, 7) + if y >= height / 2 { 8 } else { 0 }
}

/// A click on the channel grid: toggles the cell, or solos it (Ctrl / right click), clearing to all when
/// the soloed cell is clicked again.
pub fn toggle_channel_mask(mask: u16, cell: i32, solo: bool) -> u16 {
    let cell = cell.clamp(0, 15);
    if solo {
        if mask == (1u16 << cell) { 0xFFFF } else { 1u16 << cell }
    } else {
        mask ^ (1u16 << cell)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;
    use lynx_midi::midi_import::RawEvent;

    fn song() -> Song {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "Sampler".into(), ..Default::default() });
        s.channels.push(ChannelDef { name: "Frozen".into(), ..Default::default() });
        s.patterns.push(Default::default());
        s
    }

    fn midi() -> ParsedMidi {
        let mut m = ParsedMidi::default();
        m.events.push(RawEvent { track: 0, tick: 0, status: 0x90, data1: 60, data2: 100 });
        m.events.push(RawEvent { track: 0, tick: 480, status: 0x80, data1: 60, data2: 0 });
        m
    }

    #[test]
    fn imports_the_notes_into_the_channel() {
        let mut s = song();
        let m = midi();
        let r = import_midi_on_channel(&mut s, 0, "riff.mid", Ok(&m), &Options::default());
        assert!(matches!(r, MidiImportOutcome::Imported(ref v) if !v.is_empty()));
        assert!(!s.patterns[0].notes.is_empty());
    }

    #[test]
    fn guards_delegate_ignore_and_refuse() {
        let mut s = song();
        let m = midi();
        assert_eq!(import_midi_on_channel(&mut s, -1, "x.mid", Ok(&m), &Options::default()), MidiImportOutcome::Delegated);
        assert_eq!(import_midi_on_channel(&mut s, 9, "x.mid", Ok(&m), &Options::default()), MidiImportOutcome::Ignored);
        s.channels[1].freeze.stems.push(Default::default());
        assert!(matches!(
            import_midi_on_channel(&mut s, 1, "x.mid", Ok(&m), &Options::default()),
            MidiImportOutcome::RefusedFrozen(n) if n.starts_with("Frozen is frozen")
        ));
        let mut no_patterns = s.clone();
        no_patterns.patterns.clear();
        assert_eq!(import_midi_on_channel(&mut no_patterns, 0, "x.mid", Ok(&m), &Options::default()), MidiImportOutcome::Ignored);
    }

    #[test]
    fn unreadable_and_empty_files_are_named() {
        let mut s = song();
        let m = midi();
        assert_eq!(
            import_midi_on_channel(&mut s, 0, "bad.mid", Err("not a MIDI file".into()), &Options::default()),
            MidiImportOutcome::Unreadable("bad.mid could not be read: not a MIDI file".into())
        );
        let empty = ParsedMidi::default();
        assert_eq!(
            import_midi_on_channel(&mut s, 0, "empty.mid", Ok(&empty), &Options::default()),
            MidiImportOutcome::NoNotes("empty.mid has no notes".into())
        );
        // a track filter that selects nothing is the same answer
        let o = Options { track: 5, ..Default::default() };
        assert!(matches!(import_midi_on_channel(&mut s, 0, "riff.mid", Ok(&m), &o), MidiImportOutcome::NoNotes(_)));
    }

    #[test]
    fn the_midi_import_window_state() {
        let mut m = ParsedMidi::default();
        m.track_names = vec!["".into(), "Piano".into(), "Strings".into()];
        m.events.push(RawEvent { track: 1, tick: 0, status: 0x90, data1: 60, data2: 100 });
        m.events.push(RawEvent { track: 2, tick: 0, status: 0x91, data1: 64, data2: 90 });
        m.events.push(RawEvent { track: 1, tick: 0, status: 0xB0, data1: 7, data2: 100 });
        let o = Options::default();
        let mut w = MidiImportWindow::new("song.mid", &m, &o, false, false);
        assert_eq!(MidiImportWindow::window_title(), "Import MIDI data");
        assert_eq!(w.track_ids, vec![-1, 1, 2]);
        assert_eq!(w.track_labels(&m), vec!["All tracks", "2. Piano", "3. Strings"]);
        assert_eq!(w.controller_ids, vec![-1, 7]); // only CC 7 is in the file
        assert_eq!(w.controller_labels(&m), vec!["None", "CC 7 (volume) → channel volume"]);
        assert_eq!(w.option_rows().len(), 6);
        assert_eq!(w.content_size(), (440, 4 * 30 + 22 + 3 * 26 + 12));
        w.toggle("perTrack", false);
        w.toggle("realign", true);
        w.set_track(2);
        w.set_controller(7);
        let out = w.options();
        assert!(!out.per_track && out.realign);
        assert_eq!((out.track, out.controller), (2, 7));

        // the Piano Roll's window has three options and keeps Blend
        let mut w = MidiImportWindow::new("riff.mid", &m, &o, true, false);
        assert_eq!(w.option_rows().len(), 3);
        w.toggle("blend", true);
        assert!(w.options().blend);
        assert_eq!(w.content_size().1, 3 * 30 + 22 + 2 * 26 + 12);

        // the Event editor lists every controller, the file's starred
        let w = MidiImportWindow::new("ev.mid", &m, &o, false, true);
        assert_eq!(w.controller_ids.len(), 129);
        assert_eq!(w.controller_labels(&m)[8], "7 *");
        assert_eq!(w.controller_labels(&m)[1], "0");
        assert_eq!(w.option_rows().len(), 3);
        assert_eq!(w.controller_labels(&m)[0], "---");
    }

    #[test]
    fn the_window_opens_on_the_host_and_the_channel_grid_toggles() {
        use crate::render::FakeHost;
        let m = midi();
        let w = MidiImportWindow::new("riff.mid", &m, &Options::default(), false, false);
        let mut fake = FakeHost::default();
        w.show(&mut fake);
        assert_eq!(fake.windows.len(), 1);
        assert_eq!(fake.windows[0].title, "Import MIDI data: riff.mid");
        assert!(fake.windows[0].modal);

        assert_eq!(channel_cell(0, 0, 800, 44), 0);
        assert_eq!(channel_cell(799, 0, 800, 44), 7);
        assert_eq!(channel_cell(0, 43, 800, 44), 8);
        assert_eq!(channel_cell(799, 43, 800, 44), 15);
        assert_eq!(toggle_channel_mask(0xFFFF, 2, false), 0xFFFF & !(1 << 2));
        assert_eq!(toggle_channel_mask(0xFFFF, 2, true), 1 << 2);
        assert_eq!(toggle_channel_mask(1 << 2, 2, true), 0xFFFF);
    }
}
