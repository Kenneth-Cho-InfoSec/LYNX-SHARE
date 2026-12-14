//! Port of `core/TrackerGrid.{h,cpp}`: the tracker editor's model - a view of a pattern's own notes, lossless
//! both ways with the Piano roll. Time runs down the rows (a row = beatTicks / rowsPerBeat), each rack channel
//! (or a track group) is a track, each track has as many note columns as its notes overlap.

use std::collections::{BTreeMap, BTreeSet};

use crate::notecurves::{NoteCurveLane, NoteCurvePoint};
use crate::notenames;

use super::automation::{leveladjust, AutomationTargetKind, PatternEvents};
use super::meter::TICKS_PER_STEP;
use super::pattern::Pattern;
use super::project::TrackerSettings;
use super::{Note, Song};

// --- fx ----------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fx {
    Slide,
    Porta,
    Chance,
    Release,
    FinePitch,
    Mute,
    Cut,
    Bend,
    Volume,
}

pub const FX_KINDS: i32 = 9;

pub fn fx_letter(fx: Fx) -> char {
    match fx {
        Fx::Slide => 'G',
        Fx::Porta => 'P',
        Fx::Chance => 'Y',
        Fx::Release => 'R',
        Fx::FinePitch => 'T',
        Fx::Mute => 'M',
        Fx::Cut => 'C',
        Fx::Bend => 'B',
        Fx::Volume => 'V',
    }
}

pub fn fx_from_letter(letter: char) -> Option<Fx> {
    let c = letter.to_ascii_uppercase();
    [Fx::Slide, Fx::Porta, Fx::Chance, Fx::Release, Fx::FinePitch, Fx::Mute, Fx::Cut, Fx::Bend, Fx::Volume]
        .into_iter()
        .find(|fx| fx_letter(*fx) == c)
}

pub fn fx_description(fx: Fx) -> &'static str {
    match fx {
        Fx::Slide => "Gxx glide into this note (FL slide note); 01 on",
        Fx::Porta => "Pxx portamento from the previous note; 01 on",
        Fx::Chance => "Yxx chance the note plays, 00 to FF (FF = always)",
        Fx::Release => "Rxx release velocity, 00 to 7F",
        Fx::FinePitch => "Txx fine pitch, 80 = none, each step one cent",
        Fx::Mute => "Mxx mute the note; 01 muted",
        Fx::Cut => "Cxx the note ends inside its row, after xx ticks",
        Fx::Bend => "Bxx pitch curve: its end in semitones, 80 = the key",
        Fx::Volume => "Vxx channel volume from this row, 80 = 100 %",
    }
}

pub fn fx_active(n: &Note, fx: Fx) -> bool {
    match fx {
        Fx::Slide => n.slide,
        Fx::Porta => n.porta,
        Fx::Chance => n.chance < 1.0,
        Fx::Release => (n.release - 0.5).abs() > 1.0e-6,
        Fx::FinePitch => n.fine_pitch != 0.0,
        Fx::Mute => n.muted,
        Fx::Cut => false,
        Fx::Bend => n.curves.get().is_some_and(|c| !c.lane(NoteCurveLane::Pitch).is_empty()),
        Fx::Volume => false,
    }
}

pub fn fx_value_of(n: &Note, fx: Fx, length: i64) -> i32 {
    match fx {
        Fx::Slide => i32::from(n.slide),
        Fx::Porta => i32::from(n.porta),
        Fx::Chance => (n.chance.clamp(0.0, 1.0) * 255.0).round() as i32,
        Fx::Release => (n.release.clamp(0.0, 1.0) * 127.0).round() as i32,
        Fx::FinePitch => ((n.fine_pitch.round() as i32) + 0x80).clamp(0x08, 0xF8),
        Fx::Mute => i32::from(n.muted),
        Fx::Cut => length.max(1) as i32,
        Fx::Bend => {
            let lane = n.curves.get().map(|c| c.lane(NoteCurveLane::Pitch));
            match lane {
                Some(l) if !l.is_empty() => (((l.last().unwrap().value / 100.0).round() as i32) + 0x80).clamp(0x50, 0xB0),
                _ => 0x80,
            }
        }
        Fx::Volume => 0,
    }
}

/// The volume multiplier pattern events (channelAdjust volume) of `channel` in a pattern.
pub fn volume_lane(pattern: &Pattern, channel: i32) -> Option<&PatternEvents> {
    pattern.events.iter().find(|lane| {
        lane.target.kind == AutomationTargetKind::ChannelAdjust
            && lane.target.param == leveladjust::VOLUME
            && lane.target.index == channel
            && !lane.events.is_empty()
    })
}

pub fn volume_value_of(event_value: f32) -> i32 {
    ((event_value * 256.0).round() as i32).clamp(0, 255)
}

pub fn volume_event_value(shown: i32) -> f32 {
    shown.clamp(0, 255) as f32 / 256.0
}

fn set_fx_value(n: &mut Note, fx: Fx, v: i32, row_ticks: i64) {
    match fx {
        Fx::Slide => n.slide = v != 0,
        Fx::Porta => n.porta = v != 0,
        Fx::Chance => n.chance = v.clamp(0, 255) as f32 / 255.0,
        Fx::Release => n.release = v.clamp(0, 127) as f32 / 127.0,
        Fx::FinePitch => n.fine_pitch = (v.clamp(0x08, 0xF8) - 0x80) as f32,
        Fx::Mute => n.muted = v != 0,
        Fx::Cut => {
            let in_row = (n.start % row_ticks + row_ticks) % row_ticks;
            let room = row_ticks - in_row;
            n.length = (v as i64).clamp(1, (room - 1).max(1));
        }
        Fx::Bend => {
            let lane = n.curves.edit().lane_mut(NoteCurveLane::Pitch);
            *lane = vec![
                NoteCurvePoint { tick: 0.0, value: 0.0 },
                NoteCurvePoint { tick: row_ticks as f32, value: ((v.clamp(0x50, 0xB0) - 0x80) * 100) as f32 },
            ];
            drop(lane);
            n.curves.tidy();
        }
        Fx::Volume => {}
    }
}

fn reset_fx(n: &mut Note, fx: Fx, row_ticks: i64) {
    let d = Note::default();
    match fx {
        Fx::Slide => n.slide = d.slide,
        Fx::Porta => n.porta = d.porta,
        Fx::Chance => n.chance = d.chance,
        Fx::Release => n.release = d.release,
        Fx::FinePitch => n.fine_pitch = d.fine_pitch,
        Fx::Mute => n.muted = d.muted,
        Fx::Cut => {
            let in_row = (n.start % row_ticks + row_ticks) % row_ticks;
            n.length = row_ticks - in_row;
        }
        Fx::Bend => {
            if n.curves.has() {
                n.curves.edit().lane_mut(NoteCurveLane::Pitch).clear();
                n.curves.tidy();
            }
        }
        Fx::Volume => {}
    }
}

fn default_on_value(fx: Fx, row_ticks: i64) -> i32 {
    match fx {
        Fx::Slide | Fx::Porta | Fx::Mute => 1,
        Fx::Chance => 0x80,
        Fx::Release => 0x7F,
        Fx::FinePitch => 0x81,
        Fx::Cut => (row_ticks / 2).max(1) as i32,
        Fx::Bend => 0x81,
        Fx::Volume => 0x80,
    }
}

// the volume events in row `row` of the track's channel go; `value` >= 0: one event at the row's start takes their place
fn set_volume_row(pattern: &mut Pattern, layout: &Layout, track: i32, row: i64, value: i32) -> bool {
    if track < 0 || track as usize >= layout.tracks.len() || layout.tracks[track as usize].group || layout.tracks[track as usize].channels.is_empty() {
        return false;
    }
    let channel = layout.tracks[track as usize].channels[0];
    let lane_at = pattern.events.iter().position(|l| {
        l.target.kind == AutomationTargetKind::ChannelAdjust && l.target.param == leveladjust::VOLUME && l.target.index == channel
    });
    let lane_at = match lane_at {
        Some(i) => i,
        None => {
            if value < 0 {
                return false;
            }
            let mut target = super::automation::AutomationTarget::default();
            target.kind = AutomationTargetKind::ChannelAdjust;
            target.index = channel;
            target.param = leveladjust::VOLUME;
            pattern.events.push(PatternEvents { target, events: Vec::new() });
            pattern.events.len() - 1
        }
    };
    let from = layout.row_start(row);
    let to = from + layout.row_ticks;
    let lane = &mut pattern.events[lane_at];
    let before = lane.events.clone();
    lane.events.retain(|e| !(e.tick >= from && e.tick < to));
    if value >= 0 {
        let at = lane.events.partition_point(|e| e.tick < from);
        lane.events.insert(at, super::automation::PatternEvent { tick: from, value: volume_event_value(value) });
    }
    let changed = lane.events != before;
    if lane.events.is_empty() {
        pattern.events.remove(lane_at);
    }
    changed
}

// --- layout ------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub name: String,
    pub channels: Vec<i32>,
    pub group: bool,
    pub note_columns: i32,
    pub fx_columns: i32,
    pub volume_slot: i32,
    pub volume_rows: Vec<i32>,
}

impl Default for Track {
    fn default() -> Self {
        Self { name: String::new(), channels: Vec::new(), group: false, note_columns: 1, fx_columns: 1, volume_slot: -1, volume_rows: Vec::new() }
    }
}

/// A note placed in the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub note: i32,
    pub track: i32,
    pub column: i32,
    pub start_row: i64,
    pub off_row: i64,
    pub start_delay: i32,
    pub off_delay: i32,
    pub short_note: bool,
    pub off_shown: bool,
    pub occupied_end: i64,
}

impl Default for Placed {
    fn default() -> Self {
        Self { note: -1, track: 0, column: 0, start_row: 0, off_row: 0, start_delay: 0, off_delay: 0, short_note: false, off_shown: false, occupied_end: 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub pattern: i32,
    pub rows_per_beat: i32,
    pub rows_per_bar: i32,
    pub row_ticks: i64,
    pub rows: i64,
    pub tracks: Vec<Track>,
    pub placed: Vec<Placed>,
    pub columns: Vec<Vec<Vec<i32>>>,
    pub delay_digits: i32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            pattern: -1,
            rows_per_beat: 4,
            rows_per_bar: 16,
            row_ticks: TICKS_PER_STEP,
            rows: 16,
            tracks: Vec::new(),
            placed: Vec::new(),
            columns: Vec::new(),
            delay_digits: 2,
        }
    }
}

impl Layout {
    pub fn row_start(&self, row: i64) -> i64 {
        row * self.row_ticks
    }
    pub fn row_of(&self, tick: i64) -> i64 {
        if tick >= 0 {
            tick / self.row_ticks
        } else {
            -((-tick + self.row_ticks - 1) / self.row_ticks)
        }
    }
    pub fn track_of_channel(&self, channel: i32) -> i32 {
        for (t, tr) in self.tracks.iter().enumerate() {
            if tr.channels.contains(&channel) {
                return t as i32;
            }
        }
        -1
    }
    pub fn placed_at(&self, track: i32, column: i32, row: i64) -> Option<&Placed> {
        let list = self.columns.get(track as usize)?.get(column as usize)?;
        let at = list.partition_point(|&pi| self.placed[pi as usize].start_row < row);
        list.get(at).and_then(|&pi| (self.placed[pi as usize].start_row == row).then_some(&self.placed[pi as usize]))
    }
    pub fn sounding_at(&self, track: i32, column: i32, row: i64) -> Option<&Placed> {
        let list = self.columns.get(track as usize)?.get(column as usize)?;
        let after = list.partition_point(|&pi| self.placed[pi as usize].start_row <= row);
        if after == 0 {
            return None;
        }
        let p = &self.placed[list[after - 1] as usize];
        if row < p.occupied_end || (row == p.off_row && p.off_shown) {
            Some(p)
        } else {
            None
        }
    }
    pub fn placed_of_note(&self, note: i32) -> Option<&Placed> {
        self.placed.iter().find(|p| p.note == note)
    }
}

#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    pub rows_per_beat: i32,
    pub groups: Vec<Vec<i32>>,
    pub group_names: Vec<String>,
    pub also_show: Vec<i32>,
    pub only_channels: Option<Vec<i32>>,
    pub extra_columns: Vec<(i32, i32)>,
    pub preferred_column: Option<fn(&Note) -> i32>,
}

impl BuildOptions {
    pub fn new() -> Self {
        Self { rows_per_beat: 4, ..Default::default() }
    }
}

/// The groups of `settings` as channel indices (unknown uids dropped, a channel in one group at most).
pub fn resolve_groups(song: &Song, settings: &TrackerSettings, options: &mut BuildOptions) {
    let mut taken: BTreeSet<i32> = BTreeSet::new();
    for g in &settings.groups {
        let mut channels = Vec::new();
        for &uid in &g.channels {
            if uid == 0 {
                continue;
            }
            for c in 0..song.channels.size() as i32 {
                if song.channels[c as usize].uid == uid && taken.insert(c) {
                    channels.push(c);
                }
            }
        }
        if channels.len() >= 2 {
            options.groups.push(channels);
            options.group_names.push(g.name.clone());
        } else {
            for c in channels {
                taken.remove(&c);
            }
        }
    }
}

fn hex_digits(max_value: i64) -> i32 {
    let mut d = 1;
    let mut v = max_value;
    while v >= 16 {
        v /= 16;
        d += 1;
    }
    d
}

fn end_of(n: &Note) -> i64 {
    n.start + n.length.max(1)
}

pub fn build(song: &Song, pattern_index: i32, options: &BuildOptions) -> Layout {
    let mut layout = Layout::default();
    layout.pattern = pattern_index;
    layout.rows_per_beat = options.rows_per_beat.clamp(TrackerSettings::MIN_ROWS_PER_BEAT, TrackerSettings::MAX_ROWS_PER_BEAT);
    layout.row_ticks = (song.beat_ticks() / layout.rows_per_beat as i64).max(1);
    layout.rows_per_bar = ((song.bar_ticks() / layout.row_ticks).max(1)) as i32;
    layout.delay_digits = hex_digits(layout.row_ticks - 1).max(2);
    if pattern_index < 0 || pattern_index as usize >= song.patterns.len() {
        layout.rows = 0;
        return layout;
    }
    let pattern = &song.patterns[pattern_index as usize];
    let length = pattern.effective_length(song.meter());
    let mut last_start_row: i64 = -1;
    for n in pattern.notes.iter() {
        last_start_row = last_start_row.max(layout.row_of(n.start));
    }
    layout.rows = ((length + layout.row_ticks - 1) / layout.row_ticks).max(last_start_row + 1);

    let channel_count = song.channels.size() as i32;
    let mut track_of = vec![-1i32; channel_count.max(0) as usize];
    let mut wanted = vec![false; channel_count.max(0) as usize];
    for n in pattern.notes.iter() {
        if n.channel >= 0 && n.channel < channel_count {
            wanted[n.channel as usize] = true;
        }
    }
    for &c in &options.also_show {
        if c >= 0 && c < channel_count {
            wanted[c as usize] = true;
        }
    }
    if let Some(only) = &options.only_channels {
        wanted.iter_mut().for_each(|w| *w = false);
        for &c in only {
            if c >= 0 && c < channel_count {
                wanted[c as usize] = true;
            }
        }
    }
    let mut group_of = vec![-1i32; channel_count.max(0) as usize];
    for (g, channels) in options.groups.iter().enumerate() {
        for &c in channels {
            if c >= 0 && c < channel_count && group_of[c as usize] < 0 {
                group_of[c as usize] = g as i32;
            }
        }
    }
    let mut group_track = vec![-1i32; options.groups.len()];
    for c in 0..channel_count {
        let g = group_of[c as usize];
        if g >= 0 {
            let any = options.groups[g as usize].iter().any(|&m| m >= 0 && m < channel_count && wanted[m as usize]);
            if !any {
                continue;
            }
            if group_track[g as usize] < 0 {
                let mut t = Track::default();
                t.group = true;
                for &m in &options.groups[g as usize] {
                    if m >= 0 && m < channel_count {
                        t.channels.push(m);
                    }
                }
                t.name = if (g as usize) < options.group_names.len() && !options.group_names[g as usize].is_empty() {
                    options.group_names[g as usize].clone()
                } else {
                    song.channels[t.channels[0] as usize].name.clone()
                };
                group_track[g as usize] = layout.tracks.len() as i32;
                layout.tracks.push(t);
            }
            track_of[c as usize] = group_track[g as usize];
            continue;
        }
        if !wanted[c as usize] {
            continue;
        }
        let mut t = Track::default();
        t.channels = vec![c];
        t.name = song.channels[c as usize].name.clone();
        track_of[c as usize] = layout.tracks.len() as i32;
        layout.tracks.push(t);
    }

    let rt = layout.row_ticks;
    let mut per_track: Vec<Vec<i32>> = vec![Vec::new(); layout.tracks.len()];
    for i in 0..pattern.notes.size() as i32 {
        let c = pattern.notes[i as usize].channel;
        if c >= 0 && c < channel_count && track_of[c as usize] >= 0 {
            per_track[track_of[c as usize] as usize].push(i);
        }
    }
    layout.columns = vec![Vec::new(); layout.tracks.len()];
    for t in 0..layout.tracks.len() {
        let list = &mut per_track[t];
        list.sort_by(|&a, &b| {
            let (x, y) = (&pattern.notes[a as usize], &pattern.notes[b as usize]);
            if x.start != y.start { x.start.cmp(&y.start) } else { x.key.cmp(&y.key) }
        });
        #[derive(Clone, Copy)]
        struct ColumnEnd {
            has: bool,
            is_short: bool,
            last_row: i64,
            end_tick: i64,
        }
        let mut ends: Vec<ColumnEnd> = Vec::new();
        for &i in list.iter() {
            let n = &pattern.notes[i as usize];
            let mut p = Placed::default();
            p.note = i;
            p.track = t as i32;
            p.start_row = layout.row_of(n.start);
            p.start_delay = (n.start - p.start_row * rt) as i32;
            let end = end_of(n);
            p.off_row = layout.row_of(end);
            p.off_delay = (end - p.off_row * rt) as i32;
            p.short_note = p.off_row == p.start_row;
            p.occupied_end = if p.short_note { p.start_row + 1 } else { p.off_row + i64::from(p.off_delay > 0) };
            let fits = |e: &ColumnEnd| !e.has || p.start_row > e.last_row || (!e.is_short && p.start_row == e.last_row && n.start == e.end_tick);
            let mut column = -1i32;
            if let Some(preferred) = options.preferred_column {
                let want = preferred(n);
                if (0..64).contains(&want) {
                    if (ends.len() as i32) <= want {
                        ends.resize((want + 1) as usize, ColumnEnd { has: false, is_short: false, last_row: -1, end_tick: -1 });
                    }
                    if fits(&ends[want as usize]) {
                        column = want;
                    }
                }
            }
            for (k, e) in ends.iter().enumerate() {
                if column >= 0 {
                    break;
                }
                if fits(e) {
                    column = k as i32;
                }
            }
            if column < 0 {
                column = ends.len() as i32;
                ends.push(ColumnEnd { has: false, is_short: false, last_row: -1, end_tick: -1 });
            }
            p.column = column;
            let e = &mut ends[column as usize];
            e.has = true;
            e.is_short = p.short_note;
            e.last_row = if p.short_note { p.start_row } else { p.off_row };
            e.end_tick = end;
            let cols = &mut layout.columns[t];
            if (cols.len() as i32) <= column {
                cols.resize((column + 1) as usize, Vec::new());
            }
            cols[column as usize].push(layout.placed.len() as i32);
            layout.placed.push(p);
        }
        for col_i in 0..layout.columns[t].len() {
            for k in 0..layout.columns[t][col_i].len() {
                let pi = layout.columns[t][col_i][k];
                if layout.placed[pi as usize].short_note || layout.placed[pi as usize].off_row >= layout.rows {
                    continue;
                }
                let end = end_of(&pattern.notes[layout.placed[pi as usize].note as usize]);
                let legato = k + 1 < layout.columns[t][col_i].len()
                    && pattern.notes[layout.placed[layout.columns[t][col_i][k + 1] as usize].note as usize].start == end;
                layout.placed[pi as usize].off_shown = !legato;
            }
        }
        let cols_len = layout.columns[t].len() as i32;
        layout.tracks[t].note_columns = cols_len.max(1);
        for &(channel, extra) in &options.extra_columns {
            if layout.tracks[t].channels.contains(&channel) {
                layout.tracks[t].note_columns = layout.tracks[t].note_columns.max(cols_len + extra.max(0));
            }
        }
        let nc = layout.tracks[t].note_columns as usize;
        layout.columns[t].resize(nc, Vec::new());
    }
    let mut note_fx = vec![0i32; layout.tracks.len()];
    for p in &layout.placed {
        let n = &pattern.notes[p.note as usize];
        let count = shown_fx(p, n).len() as i32;
        layout.tracks[p.track as usize].fx_columns = layout.tracks[p.track as usize].fx_columns.max(count);
        note_fx[p.track as usize] = note_fx[p.track as usize].max(count);
    }
    for ti in 0..layout.tracks.len() {
        if layout.tracks[ti].group || layout.tracks[ti].channels.len() != 1 {
            continue;
        }
        let Some(lane) = volume_lane(pattern, layout.tracks[ti].channels[0]) else { continue };
        let mut rows = vec![-1i32; layout.rows.max(0) as usize];
        let mut any = false;
        for e in &lane.events {
            let r = layout.row_of(e.tick);
            if (0..layout.rows).contains(&r) {
                rows[r as usize] = volume_value_of(e.value);
                any = true;
            }
        }
        if !any {
            continue;
        }
        layout.tracks[ti].volume_rows = rows;
        layout.tracks[ti].volume_slot = note_fx[ti];
        layout.tracks[ti].fx_columns = layout.tracks[ti].fx_columns.max(layout.tracks[ti].volume_slot + 1);
    }
    layout
}

// --- cells -------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Note,
    Ins,
    Vol,
    Pan,
    Dly,
    FxLetter,
    FxValue,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShownColumns {
    pub pan: bool,
    pub dly: bool,
    pub fx: bool,
}

impl ShownColumns {
    pub fn new() -> Self {
        Self { pan: false, dly: true, fx: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Cursor {
    pub track: i32,
    pub column: i32,
    pub field: Field,
    pub fx_slot: i32,
    pub row: i64,
}

impl Default for Field {
    fn default() -> Self {
        Field::Note
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldSlot {
    pub field: Field,
    pub fx_slot: i32,
}

pub fn fields_of(layout: &Layout, track: i32, shown: &ShownColumns) -> Vec<FieldSlot> {
    let mut out = vec![FieldSlot { field: Field::Note, fx_slot: 0 }];
    if track < 0 || track as usize >= layout.tracks.len() {
        return out;
    }
    let t = &layout.tracks[track as usize];
    if t.group {
        out.push(FieldSlot { field: Field::Ins, fx_slot: 0 });
    }
    out.push(FieldSlot { field: Field::Vol, fx_slot: 0 });
    if shown.pan {
        out.push(FieldSlot { field: Field::Pan, fx_slot: 0 });
    }
    if shown.dly {
        out.push(FieldSlot { field: Field::Dly, fx_slot: 0 });
    }
    if shown.fx {
        for k in 0..t.fx_columns {
            out.push(FieldSlot { field: Field::FxLetter, fx_slot: k });
            out.push(FieldSlot { field: Field::FxValue, fx_slot: k });
        }
    }
    out
}

fn field_index(fields: &[FieldSlot], c: &Cursor) -> usize {
    fields
        .iter()
        .position(|s| s.field == c.field && (c.field != Field::FxLetter && c.field != Field::FxValue || s.fx_slot == c.fx_slot))
        .unwrap_or(0)
}

pub fn clamp_cursor(layout: &Layout, shown: &ShownColumns, mut c: Cursor) -> Cursor {
    if layout.tracks.is_empty() {
        return Cursor::default();
    }
    c.track = c.track.clamp(0, layout.tracks.len() as i32 - 1);
    c.column = c.column.clamp(0, layout.tracks[c.track as usize].note_columns - 1);
    c.row = c.row.clamp(0, (layout.rows - 1).max(0));
    let fields = fields_of(layout, c.track, shown);
    let i = field_index(&fields, &c);
    if fields[i].field != c.field {
        c.field = Field::Note;
        c.fx_slot = 0;
    } else {
        c.fx_slot = fields[i].fx_slot;
    }
    c
}

pub fn move_horizontal(layout: &Layout, shown: &ShownColumns, c: Cursor, direction: i32) -> Cursor {
    if layout.tracks.is_empty() {
        return c;
    }
    let mut c = clamp_cursor(layout, shown, c);
    let mut fields = fields_of(layout, c.track, shown);
    let mut i = field_index(&fields, &c) as i32 + if direction > 0 { 1 } else { -1 };
    if i < 0 {
        if c.column > 0 {
            c.column -= 1;
        } else if c.track > 0 {
            c.track -= 1;
            c.column = layout.tracks[c.track as usize].note_columns - 1;
        } else {
            return c;
        }
        fields = fields_of(layout, c.track, shown);
        i = fields.len() as i32 - 1;
    } else if i as usize >= fields.len() {
        if c.column + 1 < layout.tracks[c.track as usize].note_columns {
            c.column += 1;
        } else if c.track + 1 < layout.tracks.len() as i32 {
            c.track += 1;
            c.column = 0;
        } else {
            return c;
        }
        i = 0;
    }
    c.field = fields[i as usize].field;
    c.fx_slot = fields[i as usize].fx_slot;
    c
}

/// Text of a note's key: "C-5", "C#5" (FL's octaves: key 60 = C5).
pub fn key_text(key: i32) -> String {
    if !(0..=127).contains(&key) {
        return "???".to_string();
    }
    let mut name = notenames::pitch_name(key % 12, notenames::Style::English, false);
    if name.len() == 1 {
        name.push('-');
    }
    format!("{name}{}", key / 12)
}

pub fn number_text(value: i32, digits: i32, hex: bool) -> String {
    if value < 0 {
        return ".".repeat(digits.max(0) as usize);
    }
    if hex {
        format!("{value:0width$X}", width = digits.max(0) as usize)
    } else {
        format!("{value:0width$}", width = digits.max(0) as usize)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    Empty,
    Start,
    Sustain,
    Off,
}

#[derive(Clone, Copy, Debug)]
pub struct Cell<'a> {
    pub kind: CellKind,
    pub placed: Option<&'a Placed>,
}

pub fn cell_at(layout: &Layout, track: i32, column: i32, row: i64) -> Cell<'_> {
    if let Some(p) = layout.placed_at(track, column, row) {
        return Cell { kind: CellKind::Start, placed: Some(p) };
    }
    if let Some(p) = layout.sounding_at(track, column, row) {
        if row == p.off_row && p.off_shown {
            return Cell { kind: CellKind::Off, placed: Some(p) };
        }
        if row > p.start_row && row < p.occupied_end {
            return Cell { kind: CellKind::Sustain, placed: Some(p) };
        }
    }
    Cell { kind: CellKind::Empty, placed: None }
}

/// The fx the note shows, in slot order (the non-default fields, and Cut for a short note).
pub fn shown_fx(p: &Placed, n: &Note) -> Vec<Fx> {
    let all = [Fx::Slide, Fx::Porta, Fx::Chance, Fx::Release, Fx::FinePitch, Fx::Mute, Fx::Cut, Fx::Bend, Fx::Volume];
    let mut out: Vec<Fx> = all.into_iter().filter(|&fx| fx != Fx::Cut && fx_active(n, fx)).collect();
    if p.short_note {
        out.push(Fx::Cut);
    }
    out
}

/// The fx kinds in enum order.
pub const ALL_FX: [Fx; 9] = [Fx::Slide, Fx::Porta, Fx::Chance, Fx::Release, Fx::FinePitch, Fx::Mute, Fx::Cut, Fx::Bend, Fx::Volume];

pub fn field_value(song: &Song, layout: &Layout, p: &Placed, field: Field, fx_slot: i32) -> i32 {
    if layout.pattern < 0 || layout.pattern as usize >= song.patterns.len() {
        return -1;
    }
    let pattern = &song.patterns[layout.pattern as usize];
    if p.note < 0 || p.note as usize >= pattern.notes.size() {
        return -1;
    }
    let n = &pattern.notes[p.note as usize];
    match field {
        Field::Note => n.key,
        Field::Ins => n.channel + 1,
        Field::Vol => (n.velocity.clamp(0.0, 1.0) * 127.0).round() as i32,
        Field::Pan => ((n.pan.clamp(-1.0, 1.0) + 1.0) * 64.0).round() as i32,
        Field::Dly => {
            if p.start_delay > 0 {
                p.start_delay
            } else {
                -1
            }
        }
        Field::FxLetter | Field::FxValue => {
            let fx = shown_fx(p, n);
            if fx_slot < 0 || fx_slot as usize >= fx.len() {
                return -1;
            }
            if field == Field::FxLetter {
                fx[fx_slot as usize] as i32
            } else {
                fx_value_of(n, fx[fx_slot as usize], n.length)
            }
        }
    }
}

pub fn max_value(layout: &Layout, field: Field, fx: Option<Fx>) -> i32 {
    match field {
        Field::Vol => 127,
        Field::Pan => 128,
        Field::Dly => layout.row_ticks as i32 - 1,
        Field::Ins => 4095,
        Field::FxValue => match fx {
            Some(Fx::Cut) => layout.row_ticks as i32 - 1,
            Some(Fx::Chance | Fx::FinePitch | Fx::Bend | Fx::Volume) => 255,
            Some(Fx::Release) => 127,
            Some(_) => 1,
            None => 255,
        },
        _ => 127,
    }
}

pub fn is_volume_slot(layout: &Layout, at: &Cursor) -> bool {
    if at.track < 0
        || at.track as usize >= layout.tracks.len()
        || at.column != 0
        || (at.field != Field::FxLetter && at.field != Field::FxValue)
    {
        return false;
    }
    let slot = layout.tracks[at.track as usize].volume_slot;
    slot >= 0 && at.fx_slot == slot
}

// --- edits -------------------------------------------------------------------------------------------------------------

fn valid_note(p: &Pattern, i: i32) -> bool {
    i >= 0 && (i as usize) < p.notes.size()
}

fn insert_sorted(notes: &mut Vec<Note>, n: Note) -> i32 {
    let at = notes.partition_point(|o| o.start <= n.start);
    notes.insert(at, n);
    at as i32
}

fn erase_indices(notes: &mut Vec<Note>, mut indices: Vec<i32>) {
    indices.sort();
    indices.dedup();
    for &i in indices.iter().rev() {
        if i >= 0 && (i as usize) < notes.len() {
            notes.remove(i as usize);
        }
    }
}

// A note's start moves (its Dly): a note of the same column that ended exactly where it started keeps ending there.
fn keep_legato(pattern: &mut Pattern, layout: &Layout, moved: &Placed, old_start: i64, new_start: i64) {
    let Some(col) = layout.columns.get(moved.track as usize).and_then(|t| t.get(moved.column as usize)) else {
        return;
    };
    let col = col.clone();
    for pi in col {
        let p = layout.placed[pi as usize];
        if p.note == moved.note || !valid_note(pattern, p.note) {
            continue;
        }
        let n = &mut pattern.notes.edit()[p.note as usize];
        if n.start < new_start && end_of(n) == old_start {
            n.length = new_start - n.start;
        }
    }
}

// the first note of the column starting after row `row` (its start tick), or the pattern's end
fn next_start_in_column(layout: &Layout, pattern: &Pattern, track: i32, column: i32, row: i64) -> i64 {
    let Some(col) = layout.columns.get(track as usize).and_then(|t| t.get(column as usize)) else {
        return layout.rows * layout.row_ticks;
    };
    for &pi in col {
        let p = &layout.placed[pi as usize];
        if p.start_row > row && valid_note(pattern, p.note) {
            return pattern.notes[p.note as usize].start;
        }
    }
    (layout.rows * layout.row_ticks).max(layout.row_start(row + 1))
}

/// A note typed at the cursor. Returns the index of the typed note (-1 = nothing).
pub fn type_note(pattern: &mut Pattern, layout: &Layout, at: &Cursor, key: i32, channel: i32, velocity: f32) -> i32 {
    let key = key.clamp(0, 127);
    if let Some(p) = { let c = cell_at(layout, at.track, at.column, at.row); c.placed.filter(|_| c.kind == CellKind::Start).copied() } {
        if valid_note(pattern, p.note) {
            pattern.notes.edit()[p.note as usize].key = key;
            return p.note;
        }
    }
    let start = layout.row_start(at.row);
    if let Some(s) = layout.sounding_at(at.track, at.column, at.row).copied() {
        if valid_note(pattern, s.note) {
            let n = &mut pattern.notes.edit()[s.note as usize];
            if n.start < start && end_of(n) > start {
                n.length = start - n.start;
            }
        }
    }
    let next = next_start_in_column(layout, pattern, at.track, at.column, at.row);
    let mut n = Note::default();
    n.start = start;
    n.length = (next - start).max(1);
    n.channel = channel;
    n.key = key;
    n.velocity = velocity.clamp(0.0, 1.0);
    insert_sorted(pattern.notes.edit(), n)
}

/// OFF typed: the note sounding in the column ends at the row's start.
pub fn type_off(pattern: &mut Pattern, layout: &Layout, at: &Cursor) -> bool {
    let start = layout.row_start(at.row);
    let mut changed = false;
    let mut erase = Vec::new();
    if let Some(p) = layout.placed_at(at.track, at.column, at.row).copied() {
        if valid_note(pattern, p.note) {
            erase.push(p.note);
        }
    }
    if let Some(col) = layout.columns.get(at.track as usize).and_then(|t| t.get(at.column as usize)).cloned() {
        for pi in col {
            let p = layout.placed[pi as usize];
            if p.start_row >= at.row || !valid_note(pattern, p.note) {
                continue;
            }
            let n = &mut pattern.notes.edit()[p.note as usize];
            if end_of(n) > start {
                n.length = start - n.start;
                changed = true;
            }
        }
    }
    changed = changed || !erase.is_empty();
    erase_indices(pattern.notes.edit(), erase);
    changed
}

/// Del on a cell.
pub fn clear_cell(pattern: &mut Pattern, layout: &Layout, at: &Cursor) -> bool {
    if is_volume_slot(layout, at) {
        return set_volume_row(pattern, layout, at.track, at.row, -1);
    }
    let cell = cell_at(layout, at.track, at.column, at.row);
    let Some(placed) = cell.placed.copied() else { return false };
    if !valid_note(pattern, placed.note) {
        return false;
    }
    let row_start = layout.row_start(at.row);
    if cell.kind == CellKind::Off {
        if at.field == Field::Dly {
            if placed.off_delay == 0 {
                return false;
            }
            let n = &mut pattern.notes.edit()[placed.note as usize];
            n.length = (row_start - n.start).max(1);
            return true;
        }
        if at.field != Field::Note {
            return false;
        }
        let next = next_start_in_column(layout, pattern, at.track, at.column, at.row);
        let n = &mut pattern.notes.edit()[placed.note as usize];
        n.length = (next - n.start).max(1);
        return true;
    }
    if cell.kind != CellKind::Start {
        return false;
    }
    let default_velocity = Note::default().velocity;
    match at.field {
        Field::Note => {
            erase_indices(pattern.notes.edit(), vec![placed.note]);
            true
        }
        Field::Vol => {
            let n = &mut pattern.notes.edit()[placed.note as usize];
            if n.velocity == default_velocity {
                false
            } else {
                n.velocity = default_velocity;
                true
            }
        }
        Field::Pan => {
            let n = &mut pattern.notes.edit()[placed.note as usize];
            if n.pan == 0.0 {
                false
            } else {
                n.pan = 0.0;
                true
            }
        }
        Field::Dly => {
            let n = &mut pattern.notes.edit()[placed.note as usize];
            if n.start == row_start {
                return false;
            }
            let end = end_of(n);
            let old_start = n.start;
            n.start = row_start;
            n.length = (end - row_start).max(1);
            keep_legato(pattern, layout, &placed, old_start, row_start);
            pattern.sort_notes();
            true
        }
        Field::FxLetter | Field::FxValue => {
            let n = &pattern.notes[placed.note as usize];
            let fx = shown_fx(&placed, n);
            if at.fx_slot < 0 || at.fx_slot as usize >= fx.len() {
                return false;
            }
            let kind = fx[at.fx_slot as usize];
            reset_fx(&mut pattern.notes.edit()[placed.note as usize], kind, layout.row_ticks);
            true
        }
        Field::Ins => false,
    }
}

/// A value typed in a field of a note's start cell (or the Dly of an OFF).
pub fn set_field(pattern: &mut Pattern, layout: &Layout, at: &Cursor, value: i32, channel_count: i32) -> bool {
    if is_volume_slot(layout, at) {
        return at.field == Field::FxValue && set_volume_row(pattern, layout, at.track, at.row, value.clamp(0, 255));
    }
    let cell = cell_at(layout, at.track, at.column, at.row);
    let Some(placed) = cell.placed.copied() else { return false };
    if !valid_note(pattern, placed.note) {
        return false;
    }
    let row_start = layout.row_start(at.row);
    if cell.kind == CellKind::Off {
        if at.field != Field::Dly {
            return false;
        }
        let end = row_start + (value as i64).clamp(0, layout.row_ticks - 1);
        let n = &mut pattern.notes.edit()[placed.note as usize];
        if end <= n.start {
            return false;
        }
        n.length = end - n.start;
        return true;
    }
    if cell.kind != CellKind::Start {
        return false;
    }
    let before = pattern.notes[placed.note as usize].clone();
    let n = &mut pattern.notes.edit()[placed.note as usize];
    match at.field {
        Field::Note => n.key = value.clamp(0, 127),
        Field::Ins => {
            if value < 1 || value > channel_count {
                return false;
            }
            n.channel = value - 1;
        }
        Field::Vol => n.velocity = value.clamp(0, 127) as f32 / 127.0,
        Field::Pan => n.pan = ((value.clamp(0, 128) - 64) as f32 / 64.0).clamp(-1.0, 1.0),
        Field::Dly => {
            let end = end_of(n);
            let start = row_start + (value as i64).clamp(0, layout.row_ticks - 1);
            let old_start = n.start;
            n.start = start;
            n.length = (end - start).max(1);
            drop(n);
            keep_legato(pattern, layout, &placed, old_start, start);
            pattern.sort_notes();
            return true;
        }
        Field::FxLetter => return false,
        Field::FxValue => {
            let fx = shown_fx(&placed, n);
            if at.fx_slot < 0 || at.fx_slot as usize >= fx.len() {
                return false;
            }
            let kind = fx[at.fx_slot as usize];
            set_fx_value(n, kind, value, layout.row_ticks);
        }
    }
    *n != before
}

/// An fx letter typed in the fx slot.
pub fn set_fx_letter(pattern: &mut Pattern, layout: &Layout, at: &Cursor, fx: Fx) -> bool {
    if fx == Fx::Volume || is_volume_slot(layout, at) {
        let track = at.track.clamp(0, (layout.tracks.len() as i32 - 1).max(0));
        if fx != Fx::Volume || !is_volume_slot(layout, at) {
            return false;
        }
        let t = &layout.tracks[track as usize];
        if at.row < 0 || at.row as usize >= t.volume_rows.len() || t.volume_rows[at.row as usize] >= 0 {
            return false;
        }
        return set_volume_row(pattern, layout, at.track, at.row, default_on_value(Fx::Volume, layout.row_ticks));
    }
    let Some(p) = layout.placed_at(at.track, at.column, at.row).copied() else { return false };
    if !valid_note(pattern, p.note) {
        return false;
    }
    let n = &mut pattern.notes.edit()[p.note as usize];
    let shown = shown_fx(&p, n);
    if shown.contains(&fx) {
        return false;
    }
    if at.fx_slot >= 0 && (at.fx_slot as usize) < shown.len() {
        let old = shown[at.fx_slot as usize];
        reset_fx(n, old, layout.row_ticks);
    }
    set_fx_value(n, fx, default_on_value(fx, layout.row_ticks), layout.row_ticks);
    true
}

fn in_track(layout: &Layout, track: i32, channel: i32) -> bool {
    track >= 0 && (track as usize) < layout.tracks.len() && layout.tracks[track as usize].channels.contains(&channel)
}

// a note's curve points from `from` ticks into it move by `by` (points inside a removed span go)
fn shift_curves(n: &mut Note, from: f64, by: f64) {
    if !n.curves.has() {
        return;
    }
    let c = n.curves.edit();
    for lane in c.lanes.iter_mut() {
        if lane.is_empty() {
            continue;
        }
        let mut kept = Vec::new();
        for q in lane.iter() {
            if (q.tick as f64) < from {
                kept.push(*q);
            } else if by < 0.0 && (q.tick as f64) < from - by {
                continue;
            } else {
                kept.push(NoteCurvePoint { tick: (q.tick as f64 + by) as f32, value: q.value });
            }
        }
        *lane = kept;
    }
    n.curves.tidy();
}

fn shift_volume_events(pattern: &mut Pattern, layout: &Layout, track: i32, from: i64, drop_from: i64, by: i64) -> bool {
    if track < 0 || track as usize >= layout.tracks.len() || layout.tracks[track as usize].group {
        return false;
    }
    let mut changed = false;
    for lane in pattern.events.iter_mut() {
        if lane.target.kind != AutomationTargetKind::ChannelAdjust
            || lane.target.param != leveladjust::VOLUME
            || !in_track(layout, track, lane.target.index)
        {
            continue;
        }
        let before = lane.events.len();
        if drop_from >= 0 {
            lane.events.retain(|e| !(e.tick >= drop_from && e.tick < from));
        }
        changed = changed || lane.events.len() != before;
        for e in lane.events.iter_mut() {
            if e.tick >= from {
                e.tick += by;
                changed = true;
            }
        }
    }
    pattern.events.retain(|l| !l.events.is_empty());
    changed
}

/// Insert on the cursor's track: every note from row `row` on moves down a row.
pub fn insert_row(pattern: &mut Pattern, layout: &Layout, track: i32, row: i64) -> bool {
    let at = layout.row_start(row);
    let rt = layout.row_ticks;
    let mut changed = false;
    for n in pattern.notes.edit().iter_mut() {
        if !in_track(layout, track, n.channel) {
            continue;
        }
        if n.start >= at {
            n.start += rt;
            changed = true;
        } else if end_of(n) > at {
            n.length += rt;
            shift_curves(n, (at - n.start) as f64, rt as f64);
            changed = true;
        }
    }
    changed = shift_volume_events(pattern, layout, track, at, -1, rt) || changed;
    if changed {
        pattern.sort_notes();
    }
    changed
}

/// deleteRow removes row `row` of the track.
pub fn delete_row(pattern: &mut Pattern, layout: &Layout, track: i32, row: i64) -> bool {
    let from = layout.row_start(row);
    let rt = layout.row_ticks;
    let to = from + rt;
    let mut changed = false;
    let mut erase = Vec::new();
    for i in 0..pattern.notes.size() as i32 {
        let n = &mut pattern.notes.edit()[i as usize];
        if !in_track(layout, track, n.channel) {
            continue;
        }
        if n.start >= from && n.start < to {
            erase.push(i);
        } else if n.start >= to {
            n.start -= rt;
            changed = true;
        } else if end_of(n) > from {
            let cut = end_of(n).min(to) - from;
            n.length = (n.length - cut).max(1);
            shift_curves(n, (from - n.start) as f64, -(cut as f64));
            changed = true;
        }
    }
    changed = shift_volume_events(pattern, layout, track, to, from, -rt) || changed;
    changed = changed || !erase.is_empty();
    erase_indices(pattern.notes.edit(), erase);
    if changed {
        pattern.sort_notes();
    }
    changed
}

// --- selection ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Selection {
    pub track0: i32,
    pub column0: i32,
    pub track1: i32,
    pub column1: i32,
    pub row0: i64,
    pub row1: i64,
}

impl Selection {
    pub fn contains(&self, _layout: &Layout, track: i32, column: i32, row: i64) -> bool {
        if row < self.row0 || row > self.row1 {
            return false;
        }
        let after_start = track > self.track0 || (track == self.track0 && column >= self.column0);
        let before_end = track < self.track1 || (track == self.track1 && column <= self.column1);
        after_start && before_end
    }
    pub fn of(a: &Cursor, b: &Cursor) -> Self {
        let a_first = a.track < b.track || (a.track == b.track && a.column <= b.column);
        let (f, l) = if a_first { (a, b) } else { (b, a) };
        Self {
            track0: f.track,
            column0: f.column,
            track1: l.track,
            column1: l.column,
            row0: a.row.min(b.row),
            row1: a.row.max(b.row),
        }
    }
}

/// The notes starting inside the block (indices, sorted).
pub fn selected_notes(layout: &Layout, s: &Selection) -> Vec<i32> {
    let mut out: Vec<i32> = layout
        .placed
        .iter()
        .filter(|p| s.contains(layout, p.track, p.column, p.start_row))
        .map(|p| p.note)
        .collect();
    out.sort();
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipNote {
    pub note: Note,
    pub track: i32,
    pub column: i32,
    pub group_track: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clipboard {
    pub notes: Vec<ClipNote>,
    pub rows: i64,
    pub row_ticks: i64,
    pub tracks: i32,
}

impl Default for Clipboard {
    fn default() -> Self {
        Self { notes: Vec::new(), rows: 0, row_ticks: TICKS_PER_STEP, tracks: 1 }
    }
}

impl Clipboard {
    pub fn empty(&self) -> bool {
        self.notes.is_empty() && self.rows == 0
    }
}

pub fn copy(pattern: &Pattern, layout: &Layout, s: &Selection) -> Clipboard {
    let mut clip = Clipboard::default();
    clip.rows = s.row1 - s.row0 + 1;
    clip.row_ticks = layout.row_ticks;
    clip.tracks = s.track1 - s.track0 + 1;
    let origin = layout.row_start(s.row0);
    for p in &layout.placed {
        if s.contains(layout, p.track, p.column, p.start_row) && valid_note(pattern, p.note) {
            let mut note = pattern.notes[p.note as usize].clone();
            note.start -= origin;
            clip.notes.push(ClipNote {
                note,
                track: p.track - s.track0,
                column: p.column,
                group_track: layout.tracks[p.track as usize].group,
            });
        }
    }
    clip
}

pub fn erase(pattern: &mut Pattern, layout: &Layout, s: &Selection) -> bool {
    let notes = selected_notes(layout, s);
    erase_indices(pattern.notes.edit(), notes.clone());
    !notes.is_empty()
}

/// Pastes at the cursor's row and track. Returns the pasted notes' indices (sorted).
pub fn paste(pattern: &mut Pattern, layout: &Layout, at: &Cursor, clip: &Clipboard) -> Vec<i32> {
    let mut out = Vec::new();
    if layout.tracks.is_empty() || clip.empty() {
        return out;
    }
    let scale = layout.row_ticks as f64 / clip.row_ticks.max(1) as f64;
    let origin = layout.row_start(at.row);
    let end_tick = origin + (clip.rows as f64 * clip.row_ticks as f64 * scale).round() as i64;
    let mut erase = Vec::new();
    for t in at.track..(at.track + clip.tracks).min(layout.tracks.len() as i32) {
        for i in 0..pattern.notes.size() as i32 {
            let n = &pattern.notes[i as usize];
            if in_track(layout, t, n.channel) && n.start >= origin && n.start < end_tick {
                erase.push(i);
            }
        }
    }
    erase_indices(pattern.notes.edit(), erase);
    let mut added = Vec::new();
    for c in &clip.notes {
        let t = at.track + c.track;
        if t < 0 || t as usize >= layout.tracks.len() {
            continue;
        }
        let track = &layout.tracks[t as usize];
        let mut n = c.note.clone();
        n.start = origin + (c.note.start as f64 * scale).round() as i64;
        n.length = ((c.note.length as f64 * scale).round() as i64).max(1);
        if track.channels.len() == 1 {
            n.channel = track.channels[0];
        } else if !track.channels.contains(&n.channel) {
            n.channel = track.channels[0];
        }
        added.push(n);
    }
    for n in &added {
        insert_sorted(pattern.notes.edit(), n.clone());
    }
    for i in 0..pattern.notes.size() as i32 {
        if added.contains(&pattern.notes[i as usize]) {
            out.push(i);
        }
    }
    out
}

pub fn transpose(pattern: &mut Pattern, layout: &Layout, s: &Selection, semitones: i32) -> bool {
    let mut changed = false;
    for i in selected_notes(layout, s) {
        let n = &mut pattern.notes.edit()[i as usize];
        let key = (n.key + semitones).clamp(0, 127);
        changed = changed || key != n.key;
        n.key = key;
    }
    changed
}

/// The velocities of the notes in each column go in a straight line from the first note's to the last's.
pub fn interpolate_volume(pattern: &mut Pattern, layout: &Layout, s: &Selection) -> bool {
    let mut changed = false;
    let mut per_column: BTreeMap<(i32, i32), Vec<i32>> = BTreeMap::new();
    for p in &layout.placed {
        if s.contains(layout, p.track, p.column, p.start_row) && valid_note(pattern, p.note) {
            per_column.entry((p.track, p.column)).or_default().push(p.note);
        }
    }
    for (_key, mut list) in per_column {
        if list.len() < 3 {
            continue;
        }
        list.sort_by_key(|&i| pattern.notes[i as usize].start);
        let (first, last) = (&pattern.notes[list[0] as usize], &pattern.notes[*list.last().unwrap() as usize]);
        let (t0, t1, v0, v1) = (first.start as f64, last.start as f64, first.velocity, last.velocity);
        if t1 <= t0 {
            continue;
        }
        for &i in &list[1..list.len() - 1] {
            let n = &mut pattern.notes.edit()[i as usize];
            let v = (v0 as f64 + (v1 as f64 - v0 as f64) * ((n.start as f64 - t0) / (t1 - t0))) as f32;
            if (v - n.velocity).abs() > 1.0e-6 {
                n.velocity = v;
                changed = true;
            }
        }
    }
    changed
}

// --- text clipboard ----------------------------------------------------------------------------------------------------

const TEXT_HEADER: &str = "LYNX tracker 1";
const ENGLISH_NAMES: [&str; 12] = ["C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-"];

fn english_key(key: i32) -> String {
    if !(0..=127).contains(&key) {
        return "???".to_string();
    }
    format!("{}{}", ENGLISH_NAMES[(key % 12) as usize], key / 12)
}

fn parse_key(t: &str) -> i32 {
    if t.len() < 3 {
        return -1;
    }
    for (k, name) in ENGLISH_NAMES.iter().enumerate() {
        if t.starts_with(name) {
            let octave: i32 = t[2..].trim().parse().unwrap_or(0);
            let key = octave * 12 + k as i32;
            return if (0..=127).contains(&key) { key } else { -1 };
        }
    }
    -1
}

fn parse_hex(t: &str) -> i32 {
    if t.is_empty() || t.starts_with('.') || t.starts_with('-') {
        return -1;
    }
    i32::from_str_radix(t, 16).unwrap_or(-1)
}

/// The block as text (one line per row, "|" between tracks), as other trackers' clipboards do.
pub fn clipboard_text(song: &Song, layout: &Layout, s: &Selection, _hex: bool) -> String {
    let mut out = format!("{TEXT_HEADER} rows={} rowTicks={}\n", s.row1 - s.row0 + 1, layout.row_ticks);
    if layout.pattern < 0 || layout.pattern as usize >= song.patterns.len() {
        return out;
    }
    let pattern = &song.patterns[layout.pattern as usize];
    for row in s.row0..=s.row1 {
        let mut first_track = true;
        for t in s.track0..=s.track1.min(layout.tracks.len() as i32 - 1) {
            if t < 0 {
                continue;
            }
            if !first_track {
                out.push('|');
            }
            first_track = false;
            let c0 = if t == s.track0 { s.column0 } else { 0 };
            let c1 = if t == s.track1 { s.column1 } else { layout.tracks[t as usize].note_columns - 1 };
            for (ci, c) in (c0..=c1).enumerate() {
                if ci > 0 {
                    out.push(' ');
                }
                let cell = cell_at(layout, t, c, row);
                match cell.kind {
                    CellKind::Start => {
                        let placed = cell.placed.unwrap();
                        let n = &pattern.notes[placed.note as usize];
                        out.push_str(&english_key(n.key));
                        out.push_str(&format!(
                            " {} {} {} {} ",
                            number_text(n.channel + 1, 3, true),
                            number_text((n.velocity * 127.0).round() as i32, 2, true),
                            number_text(((n.pan + 1.0) * 64.0).round() as i32, 2, true),
                            number_text(placed.start_delay, layout.delay_digits, true)
                        ));
                        let fx = shown_fx(placed, n);
                        if fx.is_empty() {
                            out.push_str("...");
                        }
                        for (k, f) in fx.iter().enumerate() {
                            if k > 0 {
                                out.push(',');
                            }
                            out.push(fx_letter(*f));
                            out.push_str(&number_text(fx_value_of(n, *f, n.length), layout.delay_digits, true));
                        }
                    }
                    CellKind::Off => {
                        out.push_str(&format!("OFF ... .. .. {} ...", number_text(cell.placed.unwrap().off_delay, layout.delay_digits, true)));
                    }
                    _ => {
                        out.push_str(&format!("--- ... .. .. {} ...", ".".repeat(layout.delay_digits.max(0) as usize)));
                    }
                }
            }
        }
        out.push('\n');
    }
    out
}

/// And back (notes, Vol, Dly and Fx; a note's length runs to the next note or OFF of its column).
pub fn parse_clipboard_text(text: &str, row_ticks: i64) -> Option<Clipboard> {
    let mut lines = text.lines();
    let first = lines.next()?;
    if !first.starts_with(TEXT_HEADER) {
        return None;
    }
    let mut clip = Clipboard::default();
    clip.row_ticks = row_ticks;
    if let Some(at) = first.find("rowTicks=") {
        if let Ok(v) = first[at + 9..].trim().split_whitespace().next().unwrap_or("").parse::<i64>() {
            clip.row_ticks = v.max(1);
        }
    }
    let mut open: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    let mut row: i64 = 0;
    for mut line in lines {
        if line.ends_with('\r') {
            line = &line[..line.len() - 1];
        }
        let mut track = 0i32;
        for part in line.split('|') {
            let tokens: Vec<&str> = part.split_whitespace().collect();
            for column in 0..(tokens.len() / 6) as i32 {
                let t = &tokens[column as usize * 6..column as usize * 6 + 6];
                let delay = parse_hex(t[4]).max(0) as i64;
                let tick = row * clip.row_ticks + delay;
                if t[0] == "OFF" || parse_key(t[0]) >= 0 {
                    if let Some(&idx) = open.get(&(track, column)) {
                        clip.notes[idx].note.length = (tick - clip.notes[idx].note.start).max(1);
                        open.remove(&(track, column));
                    }
                }
                let k = parse_key(t[0]);
                if k >= 0 {
                    let mut c = ClipNote { note: Note::default(), track, column, group_track: false };
                    c.note.start = tick;
                    c.note.key = k;
                    let ins = parse_hex(t[1]);
                    if ins > 0 {
                        c.note.channel = ins - 1;
                    }
                    let v = parse_hex(t[2]);
                    if v >= 0 {
                        c.note.velocity = v.clamp(0, 127) as f32 / 127.0;
                    }
                    let p = parse_hex(t[3]);
                    if p >= 0 {
                        c.note.pan = ((p.clamp(0, 128) - 64) as f32 / 64.0).clamp(-1.0, 1.0);
                    }
                    let mut short_note = false;
                    for f in t[5].split(',') {
                        if f.len() >= 2 {
                            if let Some(fx) = fx_from_letter(f.chars().next().unwrap()) {
                                let v = parse_hex(&f[1..]);
                                if v < 0 {
                                    continue;
                                }
                                if fx == Fx::Cut {
                                    c.note.length = v.max(1) as i64;
                                    short_note = true;
                                } else {
                                    set_fx_value(&mut c.note, fx, v, clip.row_ticks);
                                }
                            }
                        }
                    }
                    clip.notes.push(c);
                    if !short_note {
                        open.insert((track, column), clip.notes.len() - 1);
                    }
                }
                clip.tracks = clip.tracks.max(track + 1);
            }
            track += 1;
        }
        row += 1;
    }
    clip.rows = row;
    for &idx in open.values() {
        clip.notes[idx].note.length = (row * clip.row_ticks - clip.notes[idx].note.start).max(1);
    }
    Some(clip)
}

// --- keys --------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ValueEntry {
    pub digits: i32,
    pub value: i32,
}

impl ValueEntry {
    pub fn add(&mut self, digit: i32, hex: bool, max_digits: i32, done: &mut bool) -> i32 {
        let base = if hex { 16 } else { 10 };
        if self.digits >= max_digits {
            self.reset();
        }
        self.value = self.value * base + digit;
        self.digits += 1;
        *done = self.digits >= max_digits;
        self.value
    }
    pub fn reset(&mut self) {
        self.digits = 0;
        self.value = 0;
    }
}

pub fn digit_of(key_char: char, hex: bool) -> i32 {
    if key_char.is_ascii_digit() {
        return key_char as i32 - '0' as i32;
    }
    if hex && ('A'..='F').contains(&key_char) {
        return key_char as i32 - 'A' as i32 + 10;
    }
    if hex && ('a'..='f').contains(&key_char) {
        return key_char as i32 - 'a' as i32 + 10;
    }
    -1
}

/// The row playing at pattern tick `tick` (-1 = none).
pub fn row_at(layout: &Layout, tick: f64) -> i64 {
    if tick < 0.0 || layout.rows <= 0 {
        return -1;
    }
    let row = (tick / layout.row_ticks as f64).floor() as i64;
    if row < layout.rows {
        row
    } else {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::PPQ;

    fn song_with_notes() -> Song {
        // tests from Tracker190nwTests.inc / Tracker190omTests.inc (layout + edits parts)
        let mut song = Song::default();
        song.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(4));
        for c in 0..2 {
            let mut ch = super::super::channel::ChannelDef::default();
            ch.name = format!("Ch {}", c + 1);
            song.channels.push(ch);
        }
        let mut p = Pattern::default();
        p.name = "P".to_string();
        p.length_ticks = 4 * PPQ * 4;
        let mut n1 = Note::default();
        n1.channel = 0;
        n1.key = 60;
        n1.start = 0;
        n1.length = 2 * TICKS_PER_STEP;
        let mut n2 = Note::default();
        n2.channel = 0;
        n2.key = 62;
        n2.start = 25;
        n2.length = TICKS_PER_STEP;
        let mut n3 = Note::default();
        n3.channel = 1;
        n3.key = 64;
        n3.start = TICKS_PER_STEP;
        n3.length = TICKS_PER_STEP / 2;
        n3.slide = true;
        p.notes = crate::cowvector::CowVector::from_vec(vec![n1, n2, n3]);
        song.patterns.push(p);
        song
    }

    #[test]
    fn layout_is_lossless_and_edits_work() {
        let song = song_with_notes();
        let layout = build(&song, 0, &BuildOptions::new());
        assert_eq!(layout.tracks.len(), 2);
        assert_eq!(layout.placed.len(), 3);
        for p in &layout.placed {
            let n = &song.patterns[0].notes[p.note as usize];
            assert_eq!(p.start_row * layout.row_ticks + p.start_delay as i64, n.start);
            assert_eq!(p.off_row * layout.row_ticks + p.off_delay as i64, n.start + n.length);
        }
        assert_eq!(key_text(60), "C-5");
        assert_eq!(key_text(61), "C#5");
        assert_eq!(number_text(127, 2, true), "7F");
        assert_eq!(number_text(-1, 3, true), "...");
        assert_eq!(fx_letter(Fx::Slide), 'G');
        assert_eq!(fx_from_letter('g'), Some(Fx::Slide));
        assert_eq!(row_at(&layout, 0.0), 0);
        assert_eq!(row_at(&layout, -1.0), -1);
        // type a note, clear it, type off, insert/delete a row
        let mut pattern = song.patterns[0].clone();
        let at = Cursor { track: 0, column: 1, row: 4, field: Field::Note, fx_slot: 0 };
        let idx = type_note(&mut pattern, &layout, &at, 65, 0, 0.8);
        assert!(idx >= 0);
        assert!(pattern.notes[idx as usize].key == 65);
        let mut s2 = song.clone();
        s2.patterns[0] = pattern.clone();
        let layout2 = build(&s2, 0, &BuildOptions::new());
        let placed = layout2.placed_of_note(idx).copied().unwrap();
        let at2 = Cursor { track: placed.track, column: placed.column, row: placed.start_row, field: Field::Note, fx_slot: 0 };
        assert!(clear_cell(&mut pattern, &layout2, &at2));
        let mut s3 = song.clone();
        s3.patterns[0] = pattern.clone();
        let layout3 = build(&s3, 0, &BuildOptions::new());
        assert!(insert_row(&mut pattern, &layout3, 0, 0));
        let mut s4 = song.clone();
        s4.patterns[0] = pattern.clone();
        let layout4 = build(&s4, 0, &BuildOptions::new());
        assert!(delete_row(&mut pattern, &layout4, 0, 0));
        // the fx of the slide note
        let n3 = &song.patterns[0].notes[2];
        assert!(fx_active(n3, Fx::Slide));
        assert_eq!(fx_value_of(n3, Fx::Slide, n3.length), 1);
        // selection + text clipboard round trip
        let sel = Selection { track0: 0, column0: 0, track1: 1, column1: 0, row0: 0, row1: 4 };
        assert_eq!(selected_notes(&layout, &sel).len(), 3);
        let text = clipboard_text(&song, &layout, &sel, true);
        let clip = parse_clipboard_text(&text, layout.row_ticks).unwrap();
        assert_eq!(clip.notes.len(), 3);
        assert_eq!(clip.notes[0].note.key, 60);
        // cursor moves through fields without wrapping the ends
        let shown = ShownColumns::new();
        let c = move_horizontal(&layout, &shown, Cursor::default(), 1);
        assert_eq!(c.field, Field::Vol);
        let mut entry = ValueEntry::default();
        let mut done = false;
        assert_eq!(entry.add(7, true, 2, &mut done), 7);
        assert!(!done);
        assert_eq!(entry.add(15, true, 2, &mut done), 127);
        assert!(done);
    }
}
