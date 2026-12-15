//! FL's "Import MIDI data" window as LYNX applies it. Port of `core/MidiImport.{h,cpp}`.
//!
//! Which tracks, MIDI channels and controller to import, zero-velocity notes, and the options of
//! File › Import › MIDI file. Platform-neutral: the MIDI file is read by `midi_file_io`.

use std::collections::BTreeMap;

use lynx_core::midicontrols as midictl;
use lynx_core::midiout;
use lynx_core::song::automation::{
    AutomationTarget, AutomationTargetKind, PatternEvent, PatternEvents, tempo_from_value, value_from_tempo,
};
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::meter::{TICKS_PER_STEP, meter_unit};
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::song::Song;

use crate::keyregions::{self, Key, State, StateKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawEvent {
    pub track: i32,   // the file's track (0-based, every track of the file)
    pub tick: i64,    // LYNX ticks
    pub status: u8,   // 0x80 note off, 0x90 note on, 0xB0 controller, 0xC0 program, 0xE0 pitch bend (low nibble = MIDI channel)
    pub data1: u8,
    pub data2: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyChange {
    pub tick: i64,
    pub root: i32,
    pub fl_scale: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedMidi {
    pub track_names: Vec<String>, // per file track ("" = none)
    pub events: Vec<RawEvent>,    // in time order per track
    pub bpm: f64,                // the first Set Tempo (FL's whole BPM, 10..522), 120 without one
    pub numerator: i32,
    pub denominator: i32, // the first time signature (numerator 0 = none)
    pub tempos: Vec<PatternEvent>, // every Set Tempo, in time order
    pub keys: Vec<KeyChange>,      // the key signatures, in time order
}

impl Default for ParsedMidi {
    fn default() -> Self {
        Self {
            track_names: Vec::new(),
            events: Vec::new(),
            bpm: 120.0,
            numerator: 0,
            denominator: 4,
            tempos: Vec::new(),
            keys: Vec::new(),
        }
    }
}

// FL's MIDI tempo: a whole BPM, rounded half to even, 10..522.
pub fn midi_tempo_bpm(seconds_per_quarter: f64) -> f64 {
    if !(seconds_per_quarter > 0.0) {
        return 120.0;
    }
    (60.0 / seconds_per_quarter).round_ties_even().clamp(10.0, 522.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub new_project: bool,       // Start new project
    pub per_track: bool,         // Create one channel per track (else per MIDI channel)
    pub realign: bool,           // Realign events (removes the silence before the first note)
    pub time_signatures: bool,   // Import time signatures
    pub mixer_tracks: bool,      // Set mixer tracks for new channels
    pub midi_out: bool,          // Channel type: MIDI Out (else LYNX's synth)
    pub track: i32,             // Which tracks to import? −1 = all, else the file's track
    pub channels: u16,          // Which channels to import? bit c = MIDI channel c + 1
    pub controller: i32,        // Which controller to import? −1 = none, else CC 0..127
    pub zero_velocity_notes: bool, // Import zero velocity notes
    pub blend: bool,            // Blend with existing data (piano roll import)
}

impl Default for Options {
    fn default() -> Self {
        Self {
            new_project: false,
            per_track: true,
            realign: false,
            time_signatures: true,
            mixer_tracks: true,
            midi_out: false,
            track: -1,
            channels: 0xFFFF,
            controller: -1,
            zero_velocity_notes: false,
            blend: false,
        }
    }
}

fn selected_track(o: &Options, track: i32) -> bool {
    o.track < 0 || o.track == track
}

fn selected_channel(o: &Options, midi_channel: i32) -> bool {
    (o.channels >> (midi_channel & 15)) & 1 != 0
}

struct ParsedNote {
    track: i32,
    midi_channel: i32,
    note: Note,
}

// The notes of the selected tracks / channels: note on ... note off (or note on with velocity 0)
// pairs, the oldest open note of a key first.
fn notes_of(midi: &ParsedMidi, o: &Options) -> Vec<ParsedNote> {
    let mut out: Vec<ParsedNote> = Vec::new();
    let mut open: BTreeMap<(i32, i32, i32), Vec<usize>> = BTreeMap::new(); // (track, channel, key) → indices

    fn close(list: &mut Vec<usize>, out: &mut [ParsedNote], tick: i64) -> bool {
        if list.is_empty() {
            return false;
        }
        let idx = list.remove(0);
        let n = &mut out[idx].note;
        n.length = (tick - n.start).max(1);
        true
    }

    for e in &midi.events {
        let kind = e.status & 0xF0;
        let ch = (e.status & 0x0F) as i32;
        if (kind != 0x80 && kind != 0x90) || !selected_track(o, e.track) || !selected_channel(o, ch) {
            continue;
        }
        let list = open.entry((e.track, ch, e.data1 as i32)).or_default();
        let is_on = kind == 0x90 && (e.data2 > 0 || o.zero_velocity_notes);
        if !is_on {
            close(list, &mut out, e.tick);
            continue;
        }
        if o.zero_velocity_notes {
            while close(list, &mut out, e.tick) {}
        }
        let mut note = Note { start: e.tick, length: TICKS_PER_STEP, key: e.data1 as i32 & 0x7F, velocity: e.data2 as f32 / 127.0, ..Default::default() };
        note.channel = 0;
        list.push(out.len());
        out.push(ParsedNote { track: e.track, midi_channel: ch, note });
    }
    out.sort_by_key(|p| p.note.start); // stable
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub name: String,
    pub midi_channel: i32,
    pub track: i32, // per track: the file track; per channel: −1
    pub notes: Vec<Note>,
    pub controller: Vec<PatternEvent>,
    pub midi_out_lanes: Vec<PatternEvents>,
}

pub fn tracks_with_content(midi: &ParsedMidi) -> Vec<i32> {
    let mut tracks = std::collections::BTreeSet::new();
    for e in &midi.events {
        if (e.status & 0xF0) == 0x90 || (e.status & 0xF0) == 0xB0 {
            tracks.insert(e.track);
        }
    }
    tracks.into_iter().collect()
}

fn group_for(out: &mut Vec<Group>, by_key: &mut BTreeMap<i32, usize>, midi: &ParsedMidi, o: &Options, track: i32, midi_channel: i32) -> usize {
    let key = if o.per_track { track } else { midi_channel };
    if let Some(&i) = by_key.get(&key) {
        return i;
    }
    let mut g = Group { midi_channel, track: if o.per_track { track } else { -1 }, ..Default::default() };
    if o.per_track {
        let name = midi.track_names.get(track as usize).cloned().unwrap_or_default();
        g.name = if name.is_empty() { format!("MIDI {}", track + 1) } else { name };
    } else {
        g.name = format!("MIDI channel {}", midi_channel + 1);
    }
    by_key.insert(key, out.len());
    out.push(g);
    out.len() - 1
}

pub fn groups(midi: &ParsedMidi, o: &Options) -> Vec<Group> {
    let notes = notes_of(midi, o);
    let mut out: Vec<Group> = Vec::new();
    let mut by_key: BTreeMap<i32, usize> = BTreeMap::new();
    for p in &notes {
        let i = group_for(&mut out, &mut by_key, midi, o, p.track, p.midi_channel);
        out[i].notes.push(p.note.clone());
    }

    if o.controller >= 0 {
        for e in &midi.events {
            if (e.status & 0xF0) != 0xB0 || e.data1 as i32 != o.controller || !selected_track(o, e.track) || !selected_channel(o, (e.status & 0x0F) as i32) {
                continue;
            }
            let key = if o.per_track { e.track } else { (e.status & 0x0F) as i32 };
            if let Some(&i) = by_key.get(&key) {
                let events = &mut out[i].controller;
                let value = e.data2 as f32 / 127.0;
                if events.last().is_some_and(|ev| ev.tick == e.tick) {
                    events.last_mut().unwrap().value = value;
                } else {
                    events.push(PatternEvent { tick: e.tick, value });
                }
            }
        }
    }

    if o.midi_out {
        for e in &midi.events {
            let kind = e.status & 0xF0;
            if (kind != 0xB0 && kind != 0xC0 && kind != 0xE0) || !selected_track(o, e.track) || !selected_channel(o, (e.status & 0x0F) as i32) {
                continue;
            }
            let key = if o.per_track { e.track } else { (e.status & 0x0F) as i32 };
            let Some(&i) = by_key.get(&key) else { continue };
            let mut target = AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: -1, slot: 0, param: 0 };
            let value: f32;
            if kind == 0xB0 && (e.data1 == 7 || e.data1 == 10) {
                target.kind = if e.data1 == 7 { AutomationTargetKind::ChannelVolume } else { AutomationTargetKind::ChannelPan };
                value = (e.data2 as f32 * 100.0 / 12800.0).clamp(0.0, 1.0);
            } else if kind == 0xB0 {
                target.param = midiout::import_param_for_cc(e.data1 as i32);
                if target.param < 0 {
                    continue;
                }
                value = (e.data2 & 127) as f32 / 127.0;
            } else if kind == 0xC0 {
                target.param = midiout::PROGRAM_PARAM;
                value = midiout::normal_from_program((e.data1 & 127) as i32 + 1);
            } else {
                target.param = midictl::PITCH_BEND_BASE + (e.status & 0x0F) as i32;
                value = (((e.data1 & 127) as i32) | (((e.data2 & 127) as i32) << 7)) as f32 / 16383.0;
            }
            let lanes = &mut out[i].midi_out_lanes;
            let lane = match lanes.iter().position(|l| l.target == target) {
                Some(p) => p,
                None => {
                    lanes.push(PatternEvents { target, events: Vec::new() });
                    lanes.len() - 1
                }
            };
            let events = &mut lanes[lane].events;
            if events.last().is_some_and(|ev| ev.tick == e.tick) {
                events.last_mut().unwrap().value = value;
            } else {
                events.push(PatternEvent { tick: e.tick, value });
            }
        }
    }

    out.sort_by_key(|g| if o.per_track { g.track } else { g.midi_channel }); // stable
    out
}

pub fn controller_target(cc: i32, channel: i32) -> AutomationTarget {
    let kind = if cc == 7 || cc == 11 {
        AutomationTargetKind::ChannelVolume
    } else if cc == 10 {
        AutomationTargetKind::ChannelPan
    } else {
        AutomationTargetKind::None
    };
    AutomationTarget { kind, index: channel, slot: 0, param: 0 }
}

pub fn controller_events(midi: &ParsedMidi, o: &Options) -> Vec<PatternEvent> {
    let mut out = Vec::new();
    let selected = |e: &RawEvent| (o.track < 0 || e.track == o.track) && (o.channels >> (e.status & 0x0F)) & 1 != 0;
    let mut shift = i64::MAX;
    for e in &midi.events {
        if selected(e) && (e.status & 0xF0) == 0x90 && (e.data2 > 0 || o.zero_velocity_notes) {
            shift = shift.min(e.tick);
        }
    }
    for e in &midi.events {
        if selected(e) && (e.status & 0xF0) == 0xB0 && (o.controller < 0 || e.data1 as i32 == o.controller) {
            out.push(PatternEvent { tick: e.tick, value: e.data2 as f32 / 127.0 });
        }
    }
    if out.is_empty() {
        return out;
    }
    out.sort_by_key(|e| e.tick); // stable
    if o.realign {
        shift = shift.min(out[0].tick);
        for ev in &mut out {
            ev.tick -= shift;
        }
    }
    out
}

fn realign_shift(groups: &[Group], realign: bool) -> i64 {
    if !realign {
        return 0;
    }
    let mut shift = i64::MAX;
    for g in groups {
        for n in &g.notes {
            shift = shift.min(n.start);
        }
    }
    if shift == i64::MAX { 0 } else { shift }
}

fn add_controller_lane(pattern: &mut Pattern, target: AutomationTarget, events: &[PatternEvent], shift: i64) {
    if target.kind == AutomationTargetKind::None || events.is_empty() {
        return;
    }
    let lane = match pattern.events.iter().position(|e| e.target == target) {
        Some(p) => p,
        None => {
            pattern.events.push(PatternEvents { target, events: Vec::new() });
            pattern.events.len() - 1
        }
    };
    for e in events {
        let mut e = *e;
        e.tick = (e.tick - shift).max(0);
        if target.kind == AutomationTargetKind::ChannelVolume {
            e.value = e.value.clamp(0.0, 1.0);
        }
        let pos = pattern.events[lane].events.partition_point(|a| a.tick < e.tick);
        if pos < pattern.events[lane].events.len() && pattern.events[lane].events[pos].tick == e.tick {
            pattern.events[lane].events[pos].value = e.value;
        } else {
            pattern.events[lane].events.insert(pos, e);
        }
    }
}

pub fn set_tempo_events(pattern: &mut Pattern, tempos: &[PatternEvent], shift: i64) {
    pattern.events.retain(|l| l.target.kind != AutomationTargetKind::Tempo);
    if tempos.is_empty() {
        return;
    }
    let mut lane = PatternEvents { target: AutomationTarget { kind: AutomationTargetKind::Tempo, index: 0, slot: 0, param: 0 }, events: Vec::new() };
    for t in tempos {
        let tick = (t.tick - shift).max(0);
        if lane.events.last().is_some_and(|e| e.tick >= tick) {
            lane.events.last_mut().unwrap().value = t.value;
        } else {
            lane.events.push(PatternEvent { tick, value: t.value });
        }
    }
    pattern.events.push(lane);
}

fn set_key_markers(song: &mut Song, pattern: &mut Pattern, keys: &[KeyChange], shift: i64, new_project: bool) {
    let mut at_start: Option<Key> = None;
    for k in keys {
        let key = Key { root: k.root, fl_scale: k.fl_scale };
        if !keyregions::valid_fl_scale(key.fl_scale) {
            continue;
        }
        if k.tick - shift <= 0 {
            at_start = Some(key);
        } else {
            keyregions::add_key_marker(pattern, k.tick - shift, State { kind: StateKind::Key, value: key });
        }
    }
    let Some(start) = at_start else { return };
    if new_project {
        keyregions::project_key_set(song, Some(start));
    } else if keyregions::project_key_get(song) != Some(start) {
        keyregions::add_key_marker(pattern, 0, State { kind: StateKind::Key, value: start });
    }
}

pub fn import_into(song: &mut Song, midi: &ParsedMidi, o: &Options, pattern_name: &str) -> Result<(), String> {
    let gs = groups(midi, o);
    if gs.is_empty() {
        return Err("the selection has no notes".to_string());
    }
    if o.new_project {
        *song = Song::default();
        song.bpm = midi.bpm;
        song.mixer = lynx_core::cowvector::CowVector::from_vec(Song::default_mixer(16));
        song.patterns.clear();
        if o.time_signatures && midi.numerator > 0 && meter_unit(midi.denominator) == midi.denominator {
            song.beats_per_bar = midi.numerator.clamp(1, 16);
            song.beat_unit = midi.denominator;
        }
    }
    let shift = realign_shift(&gs, o.realign);

    let mut pattern = Pattern { name: pattern_name.to_string(), ..Default::default() };
    for g in &gs {
        let mut c = ChannelDef { name: g.name.clone(), ..Default::default() };
        if o.midi_out {
            c.instrument = InstrumentKind::MidiOut;
            let mut state = midiout::import_track_state();
            state.channel = g.midi_channel & 15;
            c.plugin_state = lynx_core::cowvector::CowVector::from_vec(midiout::write(&state));
        } else {
            c.instrument = InstrumentKind::Synth;
            c.volume = 0.6;
        }
        c.mixer_track = if o.mixer_tracks { song.claim_free_insert() } else { 0 };
        song.channels.push(c);
        let channel = song.channels.size() as i32 - 1;
        for n in &g.notes {
            let mut n = n.clone();
            n.channel = channel;
            n.start = (n.start - shift).max(0);
            pattern.notes.push(n);
        }
        if o.midi_out {
            for lane in &g.midi_out_lanes {
                let mut target = lane.target;
                target.index = channel;
                add_controller_lane(&mut pattern, target, &lane.events, shift);
            }
        } else {
            add_controller_lane(&mut pattern, controller_target(o.controller, channel), &g.controller, shift);
        }
    }
    set_tempo_events(&mut pattern, &midi.tempos, shift);
    set_key_markers(song, &mut pattern, &midi.keys, shift, o.new_project);
    pattern.sort_notes();
    song.patterns.push(pattern);
    song.current_pattern = song.patterns.len() as i32 - 1;
    Ok(())
}

pub fn import_into_channel(song: &mut Song, channel: i32, midi: &ParsedMidi, o: &Options) -> Result<Vec<usize>, String> {
    if song.patterns.is_empty() || channel < 0 || channel >= song.channels.size() as i32 {
        return Err("no channel".to_string());
    }
    let merged = Options { per_track: true, ..*o };
    let gs = groups(midi, &merged);
    if gs.is_empty() {
        return Err("the selection has no notes".to_string());
    }
    let shift = realign_shift(&gs, o.realign);
    let pi = song.current_pattern.clamp(0, song.patterns.len() as i32 - 1) as usize;
    if !o.blend {
        song.patterns[pi].notes.edit().retain(|n| n.channel != channel);
    }
    let mut added: Vec<Note> = Vec::new();
    let mut controller: Vec<PatternEvent> = Vec::new();
    for g in &gs {
        for n in &g.notes {
            let mut n = n.clone();
            n.channel = channel;
            n.start = (n.start - shift).max(0);
            added.push(n);
        }
        controller.extend_from_slice(&g.controller);
    }
    controller.sort_by_key(|e| e.tick); // stable
    add_controller_lane(&mut song.patterns[pi], controller_target(o.controller, channel), &controller, shift);
    song.patterns[pi].notes.edit().extend(added.iter().cloned());
    song.patterns[pi].sort_notes();
    let mut indices = Vec::new();
    for i in 0..song.patterns[pi].notes.size() {
        let n = &song.patterns[pi].notes[i];
        if n.channel != channel {
            continue;
        }
        if let Some(pos) = added.iter().position(|a| a.start == n.start && a.key == n.key && a.length == n.length) {
            indices.push(i);
            added.remove(pos);
        }
    }
    Ok(indices)
}

// Re-exported for the file reader's tempo conversion.
pub fn tempo_value(bpm: f64) -> f32 {
    value_from_tempo(bpm)
}

pub fn tempo_bpm(value: f32) -> f64 {
    tempo_from_value(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::automation::value_from_tempo;
    use lynx_core::song::pattern::Pattern;

    const PPQ: i64 = lynx_core::song::meter::PPQ;

    fn ev(midi: &mut ParsedMidi, track: i32, tick: i64, status: u8, d1: u8, d2: u8) {
        midi.events.push(RawEvent { track, tick, status, data1: d1, data2: d2 });
    }

    // Rea146bTests.inc: rea146b_midi_import_selection
    #[test]
    fn midi_import_selection() {
        let mut midi = ParsedMidi { track_names: vec!["Conductor".into(), "Piano".into(), "Drums".into()], ..Default::default() };
        ev(&mut midi, 1, 0, 0x90, 60, 100);
        ev(&mut midi, 1, 0, 0xB0, 7, 64);
        ev(&mut midi, 1, 480, 0x90, 60, 0);
        ev(&mut midi, 1, 480, 0xB0, 7, 127);
        ev(&mut midi, 1, 960, 0x91, 62, 90);
        ev(&mut midi, 1, 1200, 0x81, 62, 0);
        ev(&mut midi, 2, 0, 0x99, 36, 120);
        ev(&mut midi, 2, 240, 0x89, 36, 0);
        assert_eq!(tracks_with_content(&midi), vec![1, 2]);

        let mut o = Options::default();
        let mut g = groups(&midi, &o);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].name, "Piano");
        assert_eq!(g[1].name, "Drums");
        assert_eq!(g[0].notes.len(), 2);
        assert_eq!(g[0].notes[0].length, 480);

        o.track = 2;
        g = groups(&midi, &o);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "Drums");

        o.track = -1;
        o.channels = !(1u16 << 1);
        g = groups(&midi, &o);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].notes.len(), 1);

        o.channels = 0xFFFF;
        o.per_track = false;
        g = groups(&midi, &o);
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].name, "MIDI channel 1");
        assert_eq!(g[2].name, "MIDI channel 10");

        o.per_track = true;
        o.zero_velocity_notes = true;
        g = groups(&midi, &o);
        assert_eq!(g[0].notes.len(), 3);
        assert_eq!(g[0].notes[1].velocity, 0.0);
        assert_eq!(g[0].notes[0].length, 480);

        o.zero_velocity_notes = false;
        o.controller = 7;
        let mut song = Song::default();
        let before = song.channels.size();
        import_into(&mut song, &midi, &o, "song").unwrap();
        assert_eq!(song.channels.size(), before + 2);
        assert_eq!(song.patterns.last().unwrap().notes.size(), 3);
        let lanes = &song.patterns.last().unwrap().events;
        assert_eq!(lanes.len(), 1);
        assert_eq!(lanes[0].target.kind, AutomationTargetKind::ChannelVolume);
        assert_eq!(lanes[0].target.index, before as i32);
        assert_eq!(lanes[0].events.len(), 2);
        assert!((lanes[0].events[1].value - 1.0).abs() < 1e-6);
        assert_eq!(lanes[0].events[1].tick, 480);

        // the piano roll's import into a channel: without Blend the channel's notes go first
        let mut roll = Song::default();
        roll.patterns.push(Pattern::default());
        roll.channels.push(ChannelDef::default());
        roll.patterns[0].notes = CowVector::from_vec(vec![
            Note { start: 0, length: 100, channel: 0, key: 50, velocity: 0.5, ..Default::default() },
            Note { start: 0, length: 100, channel: 1, key: 51, velocity: 0.5, ..Default::default() },
        ]);
        o.controller = -1;
        o.track = 1;
        let added = import_into_channel(&mut roll, 0, &midi, &o).unwrap();
        assert_eq!(added.len(), 2);
        assert_eq!(roll.patterns[0].notes.size(), 3);
        o.blend = true;
        let added = import_into_channel(&mut roll, 0, &midi, &o).unwrap();
        assert_eq!(added.len(), 2);
        assert_eq!(roll.patterns[0].notes.size(), 5);
    }

    // MidiOut167iTests.inc: midi_import_with_midi_out_channels_fills_fls_lanes
    #[test]
    fn midi_out_channels_fill_fls_lanes() {
        use lynx_core::midiout;
        let mut midi = ParsedMidi { track_names: vec!["Lead".into()], ..Default::default() };
        ev(&mut midi, 0, 0, 0xC3, 4, 0); // program 5
        ev(&mut midi, 0, 0, 0xB3, 7, 100); // volume
        ev(&mut midi, 0, 0, 0xB3, 10, 64); // pan
        ev(&mut midi, 0, 0, 0xB3, 1, 90); // mod wheel → knob 1
        ev(&mut midi, 0, 0, 0xB3, 64, 127); // damper → knob 10
        ev(&mut midi, 0, 0, 0xB3, 74, 50); // (dropped, as FL)
        ev(&mut midi, 0, 0, 0xE3, 0, 0x50); // pitch bend
        ev(&mut midi, 0, 0, 0x93, 60, 100);
        ev(&mut midi, 0, 96, 0x83, 60, 0);
        let o = Options { midi_out: true, ..Default::default() };
        let mut song = Song::default();
        import_into(&mut song, &midi, &o, "MIDI").unwrap();
        let c = song.channels.size() as i32 - 1;
        assert_eq!(song.channels[c as usize].instrument, InstrumentKind::MidiOut);
        let st = midiout::state_of(song.channels[c as usize].plugin_state.as_slice());
        assert_eq!(st.channel, 3);
        assert_eq!(st.page_names[1], "Boolean controllers");
        let lanes = &song.patterns.last().unwrap().events;
        let lane = |kind: AutomationTargetKind, param: i32| {
            lanes.iter().find(|l| {
                l.target.kind == kind && l.target.index == c && (kind != AutomationTargetKind::ChannelParam || l.target.param == param)
            })
        };
        let vol = lane(AutomationTargetKind::ChannelVolume, 0).unwrap();
        let pan = lane(AutomationTargetKind::ChannelPan, 0).unwrap();
        let modu = lane(AutomationTargetKind::ChannelParam, 1).unwrap();
        let damper = lane(AutomationTargetKind::ChannelParam, 10).unwrap();
        let program = lane(AutomationTargetKind::ChannelParam, midiout::PROGRAM_PARAM).unwrap();
        let bend = lane(AutomationTargetKind::ChannelParam, lynx_core::midicontrols::PITCH_BEND_BASE + 3).unwrap();
        assert!((vol.events[0].value - 10000.0 / 12800.0).abs() < 1e-6);
        assert!((pan.events[0].value - 6400.0 / 12800.0).abs() < 1e-6);
        assert!((modu.events[0].value - 90.0 / 127.0).abs() < 1e-6);
        assert_eq!(damper.events[0].value, 1.0);
        assert_eq!(midiout::program_from_normal(program.events[0].value), 5);
        assert!((bend.events[0].value - (0x50 << 7) as f32 / 16383.0).abs() < 1e-6);
        assert_eq!(lanes.len(), 6);
    }

    // Issues178aTests.inc: issues178a_midi_tempos_become_tempo_events
    #[test]
    fn midi_tempos_become_tempo_events() {
        assert_eq!(midi_tempo_bpm(60.0 / 120.0), 120.0);
        assert_eq!(midi_tempo_bpm(60.0 / 120.5), 120.0); // half to even
        assert_eq!(midi_tempo_bpm(60.0 / 121.5), 122.0);
        assert_eq!(midi_tempo_bpm(60.0 / 99.7), 100.0);
        assert_eq!(midi_tempo_bpm(60.0 / 4.0), 10.0);
        assert_eq!(midi_tempo_bpm(60.0 / 900.0), 522.0);

        let mut p = Pattern::default();
        p.events.push(PatternEvents {
            target: AutomationTarget { kind: AutomationTargetKind::Tempo, index: 0, slot: 0, param: 0 },
            events: vec![PatternEvent { tick: 0, value: value_from_tempo(77.0) }],
        });
        p.events.push(PatternEvents {
            target: AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, slot: 0, param: 0 },
            events: vec![PatternEvent { tick: 0, value: 0.5 }],
        });
        let tempos = vec![
            PatternEvent { tick: 0, value: value_from_tempo(120.0) },
            PatternEvent { tick: 2 * PPQ, value: value_from_tempo(140.0) },
            PatternEvent { tick: 2 * PPQ, value: value_from_tempo(141.0) },
            PatternEvent { tick: 6 * PPQ, value: value_from_tempo(90.0) },
        ];
        set_tempo_events(&mut p, &tempos, PPQ);
        assert_eq!(p.events.len(), 2);
        let lane = p.events.iter().find(|l| l.target.kind == AutomationTargetKind::Tempo).unwrap();
        assert_eq!(lane.events.len(), 3);
        assert_eq!(lane.events[0].tick, 0);
        assert!((lynx_core::song::automation::tempo_from_value(lane.events[0].value) - 120.0).abs() < 0.01);
        assert_eq!(lane.events[1].tick, PPQ);
        assert!((lynx_core::song::automation::tempo_from_value(lane.events[1].value) - 141.0).abs() < 0.01);
        assert_eq!(lane.events[2].tick, 5 * PPQ);
        set_tempo_events(&mut p, &[], 0);
        assert!(p.events.iter().all(|l| l.target.kind != AutomationTargetKind::Tempo));
        assert_eq!(p.events.len(), 1);
    }

    // Issues178aTests.inc: issues178a_event_lane_takes_the_chosen_controller
    #[test]
    fn event_lane_takes_the_chosen_controller() {
        let mut midi = ParsedMidi { track_names: vec![String::new(), "other".into()], ..Default::default() };
        let beat = PPQ;
        for i in 0..8i64 {
            ev(&mut midi, 0, beat * i + beat, 0x90, (48 + i) as u8, 100);
            ev(&mut midi, 0, beat * i + beat, 0xB0, 1, (i * 16 + 5) as u8);
        }
        ev(&mut midi, 1, 0, 0xB1, 1, 127);
        ev(&mut midi, 0, 0, 0xB0, 7, 64);

        let mut o = Options::default();
        assert_eq!(controller_events(&midi, &o).len(), 10);
        assert_eq!(controller_events(&midi, &o)[0].tick, 0);

        o.controller = 1;
        o.track = 0;
        let lane = controller_events(&midi, &o);
        assert_eq!(lane.len(), 8);
        assert_eq!(lane[0].tick, beat);
        assert!((lane[0].value - 5.0 / 127.0).abs() < 1e-6);
        assert_eq!(lane[1].tick, 2 * beat);
        assert!((lane[1].value - 21.0 / 127.0).abs() < 1e-6);

        o.realign = true;
        assert_eq!(controller_events(&midi, &o)[0].tick, 0);

        o.realign = false;
        o.track = -1;
        o.channels = 2;
        let lane = controller_events(&midi, &o);
        assert_eq!(lane.len(), 1);
        assert_eq!(lane[0].tick, 0);
        assert_eq!(lane[0].value, 1.0);

        o.controller = 74;
        assert!(controller_events(&midi, &o).is_empty());
    }

    // Follow190fgTests.inc: follow190fg_meter_round_trips_through_flp_als_and_midi (the MIDI part)
    #[test]
    fn meter_round_trips_through_midi() {
        let mut midi = ParsedMidi { numerator: 6, denominator: 8, ..Default::default() };
        ev(&mut midi, 0, 0, 0x90, 60, 100);
        ev(&mut midi, 0, PPQ, 0x80, 60, 0);
        let o = Options { new_project: true, ..Default::default() };
        let mut song = Song::default();
        import_into(&mut song, &midi, &o, "MIDI").unwrap();
        assert_eq!(song.beats_per_bar, 6);
        assert_eq!(song.beat_unit, 8);
    }

    // KeyRegions190nuTests.inc: keys190nu_midi_import_makes_key_markers
    #[test]
    fn midi_import_makes_key_markers() {
        use crate::keyregions::{self, Key, State, StateKind};
        let mut midi = ParsedMidi { track_names: vec!["Keys".into()], ..Default::default() };
        ev(&mut midi, 0, 0, 0x90, 60, 100);
        ev(&mut midi, 0, 96, 0x80, 60, 0);
        midi.keys.push(KeyChange { tick: 0, root: 2, fl_scale: keyregions::fl_scale_named("Other Dorian") });
        midi.keys.push(KeyChange { tick: 8 * PPQ, root: 0, fl_scale: keyregions::minor_scale() });

        let mut song = Song::default();
        let o = Options { new_project: true, ..Default::default() };
        import_into(&mut song, &midi, &o, "Imported").unwrap();
        assert_eq!(keyregions::project_key_get(&song), Some(Key { root: 2, fl_scale: keyregions::fl_scale_named("Other Dorian") }));
        let p = &song.patterns[song.current_pattern as usize];
        assert_eq!(p.markers.len(), 1);
        assert_eq!(keyregions::state_at(p, 8 * PPQ).value, Key { root: 0, fl_scale: keyregions::minor_scale() });

        let mut other = Song::default();
        keyregions::project_key_set(&mut other, Some(Key { root: 0, fl_scale: keyregions::major_scale() }));
        let o = Options { new_project: false, ..Default::default() };
        import_into(&mut other, &midi, &o, "Imported").unwrap();
        assert_eq!(other.patterns.last().unwrap().markers.len(), 2);
        let _ = (State { kind: StateKind::Key, value: Key { root: 0, fl_scale: 0 } },);
    }

    // core/MidiImport.cpp notesOf: the oldest open note of a (track, channel, key) closes first,
    // an unclosed note keeps ticksPerStep, and a note off with nothing open is ignored.
    #[test]
    fn note_pairing_is_fifo_per_key_track_and_channel() {
        let step = lynx_core::song::meter::TICKS_PER_STEP;
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 0, 0x90, 60, 100);
        ev(&mut midi, 0, 100, 0x90, 60, 80);
        ev(&mut midi, 0, 200, 0x80, 60, 0);
        ev(&mut midi, 0, 300, 0x80, 60, 0);
        // the same key on another channel has its own open list
        ev(&mut midi, 0, 500, 0x90, 64, 90);
        ev(&mut midi, 0, 600, 0x91, 64, 90);
        ev(&mut midi, 0, 650, 0x81, 64, 0);
        ev(&mut midi, 0, 700, 0x80, 64, 0);
        ev(&mut midi, 0, 800, 0x80, 62, 0);
        ev(&mut midi, 0, 900, 0x90, 62, 70);
        let g = groups(&midi, &Options::default());
        assert_eq!(g.len(), 1);
        let n = &g[0].notes;
        assert_eq!((n[0].start, n[0].length), (0, 200));
        assert_eq!((n[1].start, n[1].length), (100, 200));
        assert_eq!((n[2].start, n[2].length), (500, 200));
        assert_eq!((n[3].start, n[3].length), (600, 50));
        assert_eq!((n[4].start, n[4].length), (900, step));
    }

    // zeroVelocityNotes: a note on with velocity 0 ends every open note of its key, then opens one;
    // without the option it only ends the oldest.
    #[test]
    fn zero_velocity_notes_open_and_close_like_the_cpp() {
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 0, 0x90, 60, 100);
        ev(&mut midi, 0, 100, 0x90, 60, 0);
        ev(&mut midi, 0, 150, 0x80, 60, 0);
        let g = groups(&midi, &Options::default());
        assert_eq!(g[0].notes.len(), 1);
        assert_eq!(g[0].notes[0].length, 100);
        let o = Options { zero_velocity_notes: true, ..Default::default() };
        let g = groups(&midi, &o);
        assert_eq!(g[0].notes.len(), 2);
        assert_eq!(g[0].notes[0].length, 100);
        assert_eq!(g[0].notes[1].length, 50);
        assert_eq!(g[0].notes[1].velocity, 0.0);
    }

    // groups: a controller goes only into a group that has notes, and one event per tick wins.
    #[test]
    fn controller_lane_needs_a_note_group_and_keeps_one_event_per_tick() {
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 0, 0x90, 60, 100);
        ev(&mut midi, 0, 10, 0x80, 60, 0);
        ev(&mut midi, 0, 20, 0xB0, 7, 10);
        ev(&mut midi, 0, 20, 0xB0, 7, 90);
        ev(&mut midi, 1, 0, 0xB1, 7, 127);
        assert_eq!(tracks_with_content(&midi), vec![0, 1]);
        let o = Options { controller: 7, ..Default::default() };
        let g = groups(&midi, &o);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].controller.len(), 1);
        assert_eq!(g[0].controller[0].tick, 20);
        assert!((g[0].controller[0].value - 90.0 / 127.0).abs() < 1e-6);
        let o = Options { controller: 7, per_track: false, ..Default::default() };
        let g = groups(&midi, &o);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].controller.len(), 1);
    }

    // controllerEvents: realign uses the first note, or the first event when there is no note.
    #[test]
    fn controller_events_realign_to_the_first_note_or_event() {
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 40, 0xB0, 1, 10);
        ev(&mut midi, 0, 80, 0xB0, 1, 20);
        ev(&mut midi, 0, 100, 0x90, 60, 100);
        let mut o = Options { controller: 1, realign: true, ..Default::default() };
        let ticks = |m: &ParsedMidi, o: &Options| controller_events(m, o).iter().map(|e| e.tick).collect::<Vec<_>>();
        assert_eq!(ticks(&midi, &o), vec![0, 40]);
        midi.events.pop();
        assert_eq!(ticks(&midi, &o), vec![0, 40]);
        // a zero velocity note on is no note without the option
        ev(&mut midi, 0, 10, 0x90, 61, 0);
        assert_eq!(ticks(&midi, &o), vec![0, 40]);
        o.zero_velocity_notes = true;
        assert_eq!(ticks(&midi, &o), vec![30, 70]);
        o.realign = false;
        assert_eq!(ticks(&midi, &o), vec![40, 80]);
    }

    // midiTempoBpm: a non-positive or NaN value is FL's 120, and the result is clamped to 10..522.
    #[test]
    fn tempo_conversion_clamps_bad_input() {
        assert_eq!(midi_tempo_bpm(0.0), 120.0);
        assert_eq!(midi_tempo_bpm(-1.0), 120.0);
        assert_eq!(midi_tempo_bpm(f64::NAN), 120.0);
        assert_eq!(midi_tempo_bpm(f64::INFINITY), 10.0);
        assert_eq!(midi_tempo_bpm(1e-300), 522.0);
        assert_eq!(midi_tempo_bpm(60.0 / 522.0), 522.0);
    }

    // importInto: the meter is taken only for a denominator FL can name, and the numerator clamps.
    #[test]
    fn import_meter_skips_units_fl_cannot_name() {
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 0, 0x90, 60, 100);
        ev(&mut midi, 0, 10, 0x80, 60, 0);
        let meter = |midi: &ParsedMidi, o: &Options| {
            let mut song = Song::default();
            import_into(&mut song, midi, o, "M").unwrap();
            (song.beats_per_bar, song.beat_unit)
        };
        let o = Options { new_project: true, ..Default::default() };
        let mut odd = midi.clone();
        odd.numerator = 6;
        odd.denominator = 5;
        assert_eq!(meter(&odd, &o), (4, 4));
        odd.denominator = 3;
        assert_eq!(meter(&odd, &o), (4, 4));
        odd.denominator = 4;
        odd.numerator = 0;
        assert_eq!(meter(&odd, &o), (4, 4));
        odd.numerator = 20;
        assert_eq!(meter(&odd, &o), (16, 4));
        let off = Options { new_project: true, time_signatures: false, ..Default::default() };
        assert_eq!(meter(&odd, &off), (4, 4));
    }

    // importInto: the realign shift comes from the notes only; a controller clamps at 0.
    #[test]
    fn import_realign_moves_by_the_first_note_only() {
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 480, 0xB0, 7, 64);
        ev(&mut midi, 0, 960, 0x90, 60, 100);
        ev(&mut midi, 0, 1200, 0xB0, 7, 127);
        ev(&mut midi, 0, 1400, 0x80, 60, 0);
        let o = Options { realign: true, controller: 7, ..Default::default() };
        let mut song = Song::default();
        import_into(&mut song, &midi, &o, "M").unwrap();
        let p = song.patterns.last().unwrap();
        assert_eq!(p.notes[0].start, 0);
        let lane = p.events.iter().find(|l| l.target.kind == AutomationTargetKind::ChannelVolume).unwrap();
        assert_eq!(lane.events.iter().map(|e| e.tick).collect::<Vec<_>>(), vec![0, 240]);
        assert!((lane.events[0].value - 64.0 / 127.0).abs() < 1e-6);
    }

    // importIntoChannel: the controller lane is merged in tick order, a same tick replaces, and
    // without blend only the target channel's notes are removed.
    #[test]
    fn channel_import_merges_the_controller_lane_in_tick_order() {
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 0, 0x90, 60, 100);
        ev(&mut midi, 0, 10, 0x80, 60, 0);
        ev(&mut midi, 0, 50, 0xB0, 7, 10);
        ev(&mut midi, 0, 100, 0xB0, 7, 20);
        let mut song = Song::default();
        song.patterns.push(Pattern::default());
        song.channels.push(ChannelDef::default());
        song.patterns[0].notes = CowVector::from_vec(vec![
            Note { start: 0, length: 5, channel: 0, key: 40, ..Default::default() },
            Note { start: 0, length: 5, channel: 1, key: 41, ..Default::default() },
        ]);
        song.patterns[0].events.push(PatternEvents { target: controller_target(7, 0), events: vec![PatternEvent { tick: 100, value: 0.5 }] });
        let o = Options { controller: 7, ..Default::default() };
        let indices = import_into_channel(&mut song, 0, &midi, &o).unwrap();
        assert_eq!(indices.len(), 1);
        assert_eq!(song.patterns[0].notes[indices[0]].key, 60);
        assert_eq!(song.patterns[0].notes.size(), 2);
        assert!((0..song.patterns[0].notes.size()).any(|i| song.patterns[0].notes[i].channel == 1 && song.patterns[0].notes[i].key == 41));
        let lane = &song.patterns[0].events[0];
        assert_eq!(lane.events.iter().map(|e| e.tick).collect::<Vec<_>>(), vec![50, 100]);
        assert!((lane.events[0].value - 10.0 / 127.0).abs() < 1e-6);
        assert!((lane.events[1].value - 20.0 / 127.0).abs() < 1e-6);
    }

    // groups: MIDI Out lanes keep one event per tick, and each target gets its own lane.
    #[test]
    fn midi_out_lanes_keep_one_event_per_tick_and_split_targets() {
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 0, 0xB0, 1, 10);
        ev(&mut midi, 0, 0, 0xB0, 1, 20);
        ev(&mut midi, 0, 5, 0xB0, 1, 30);
        ev(&mut midi, 0, 0, 0xE0, 0, 64);
        ev(&mut midi, 0, 0, 0xE1, 0, 32);
        ev(&mut midi, 0, 10, 0x90, 60, 100);
        ev(&mut midi, 0, 20, 0x80, 60, 0);
        let o = Options { midi_out: true, ..Default::default() };
        let g = groups(&midi, &o);
        assert_eq!(g.len(), 1);
        let lanes = &g[0].midi_out_lanes;
        let modu = lanes.iter().find(|l| l.target.param == 1).unwrap();
        assert_eq!(modu.events.len(), 2);
        assert_eq!((modu.events[0].tick, (modu.events[0].value * 127.0).round() as i32), (0, 20));
        assert_eq!((modu.events[1].tick, (modu.events[1].value * 127.0).round() as i32), (5, 30));
        let base = lynx_core::midicontrols::PITCH_BEND_BASE;
        let b0 = lanes.iter().find(|l| l.target.param == base).unwrap();
        let b1 = lanes.iter().find(|l| l.target.param == base + 1).unwrap();
        assert_eq!(b0.events.len(), 1);
        assert_eq!(b1.events.len(), 1);
        assert!((b0.events[0].value - 64.0 * 128.0 / 16383.0).abs() < 1e-6);
        assert!((b1.events[0].value - 32.0 * 128.0 / 16383.0).abs() < 1e-6);
    }

    // setKeyMarkers: an invalid scale is skipped, the last key at the start wins, and a key equal
    // to the project key adds no marker.
    #[test]
    fn key_markers_skip_invalid_scales_and_keep_the_project_key() {
        // two keys at or before the start after the realign: the last one becomes the project key
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 10, 0x90, 60, 100);
        ev(&mut midi, 0, 20, 0x80, 60, 0);
        midi.keys.push(KeyChange { tick: 0, root: 5, fl_scale: 9999 });
        midi.keys.push(KeyChange { tick: 0, root: 2, fl_scale: keyregions::major_scale() });
        midi.keys.push(KeyChange { tick: 4, root: 7, fl_scale: keyregions::minor_scale() });
        let mut song = Song::default();
        let o = Options { new_project: true, realign: true, ..Default::default() };
        import_into(&mut song, &midi, &o, "K").unwrap();
        assert_eq!(keyregions::project_key_get(&song), Some(Key { root: 7, fl_scale: keyregions::minor_scale() }));
        assert!(song.patterns.last().unwrap().markers.is_empty());

        // a key equal to the project's adds no marker; a different one does, at tick 0
        let mut one = ParsedMidi::default();
        ev(&mut one, 0, 0, 0x90, 60, 100);
        ev(&mut one, 0, 10, 0x80, 60, 0);
        one.keys.push(KeyChange { tick: 0, root: 5, fl_scale: 9999 });
        one.keys.push(KeyChange { tick: 0, root: 2, fl_scale: keyregions::major_scale() });
        let mut other = Song::default();
        keyregions::project_key_set(&mut other, Some(Key { root: 2, fl_scale: keyregions::major_scale() }));
        import_into(&mut other, &one, &Options::default(), "K").unwrap();
        assert!(other.patterns.last().unwrap().markers.is_empty());
        keyregions::project_key_set(&mut other, Some(Key { root: 0, fl_scale: keyregions::minor_scale() }));
        import_into(&mut other, &one, &Options::default(), "K").unwrap();
        let markers = &other.patterns.last().unwrap().markers;
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].tick, 0);
        assert_eq!(keyregions::state_at(other.patterns.last().unwrap(), 0).value, Key { root: 2, fl_scale: keyregions::major_scale() });
    }

    // importInto / importIntoChannel: the exact errors of the C++.
    #[test]
    fn import_reports_an_empty_selection_and_a_missing_channel() {
        let mut midi = ParsedMidi::default();
        ev(&mut midi, 0, 0, 0xB0, 7, 64);
        let mut song = Song::default();
        assert_eq!(import_into(&mut song, &midi, &Options::default(), "M"), Err("the selection has no notes".to_string()));
        assert_eq!(import_into_channel(&mut song, 0, &midi, &Options::default()), Err("no channel".to_string()));
        let mut notes = ParsedMidi::default();
        ev(&mut notes, 0, 0, 0x90, 60, 100);
        song.patterns.push(Pattern::default());
        song.channels.push(ChannelDef::default());
        assert_eq!(import_into_channel(&mut song, 1, &notes, &Options::default()), Err("no channel".to_string()));
        assert!(import_into_channel(&mut song, 0, &notes, &Options::default()).unwrap().len() == 1);
    }
}
