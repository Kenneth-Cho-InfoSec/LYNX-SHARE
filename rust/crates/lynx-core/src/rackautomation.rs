//! FL's automation clip channels in the Channel rack (round 190oo, design review 2 PAT-7; the
//! blocker of details DE-123), and FL's triggered automation clips (round 190ow). Port of
//! `core/RackAutomation.h`.
//!
//! FL keeps every automation clip as a channel of the rack (.flp channel type 5, "automation
//! clip"): a row among the other channels, its button in the clip's colour, a curve glyph where
//! the mixer track box is, the two knobs (the clip's range), the steps; its button opens the
//! clip. LYNX keeps automation clips apart from the channels (`Song::automations`), so the rack
//! shows them as rows of their own between the channel rows and never as channels: no audio, no
//! notes, no mixer insert, not in the channel selection, the channel indices unchanged.
//!
//! Where a row sits is `Automation::rack_slot`, the gap it fills: above channel row `rack_slot`
//! (FL's channel order from the .flp); −1 = after the last channel. The model's choice: −1 is
//! what every automation of an older LYNX project and every clip made in LYNX has, so a project
//! without automation clips keeps its rack row for row, and one with clips shows them after its
//! channels, where FL appends a channel made last (FL lists every automation clip in the rack).
//! Inside one gap the rows follow the automations' order.

use crate::song::clip::{clip_passes, ClipKind};
use crate::song::note::Note;
use crate::song::project::PlayMode;
use crate::song::{Automation, Song};

/// FL's built-in filter group of the automation clip channels (REA_rodada168t §3: FL files an
/// automation clip channel under "Automation clips"; an imported .flp keeps the group's name).
pub const GROUP_NAME: &str = "Automation clips";

/// `rackfilter::all` (`core/RackFilter.h`): every channel is listed.
pub const FILTER_ALL: i32 = -1;
/// `rackfilter::audioClips`.
pub const FILTER_AUDIO_CLIPS: i32 = -2;
/// `rackfilter::unsorted`.
pub const FILTER_UNSORTED: i32 = -3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Index into `Song::automations`.
    pub automation: i32,
    /// The row sits above channel row `gap` (`channels.len()`: after the last channel).
    pub gap: i32,
}

/// The gap of automation `a`'s row (−1 and anything past the end: after the last channel).
pub fn gap_of(song: &Song, a: &Automation) -> i32 {
    let count = song.channels.len() as i32;
    if a.rack_slot < 0 || a.rack_slot > count { count } else { a.rack_slot }
}

/// The automations that are FL automation clips, so they get a row: a clip with points; not a
/// live controller link (FL's Peak / Envelope controller links are no clip), not the ruler's
/// tempo markers (round 190hq) and not an automation lane under a Playlist track (Live /
/// Bitwig style, round 177b).
pub fn clip_flags(song: &Song) -> Vec<u8> {
    let mut flags = vec![1u8; song.automations.len()];
    for i in 0..song.automations.len() {
        let a = &song.automations[i];
        if a.is_live() || a.tempo_markers || a.points.is_empty() {
            flags[i] = 0;
        }
    }
    for t in song.playlist_tracks.iter() {
        for l in &t.lanes {
            if l.automation >= 0 && (l.automation as usize) < flags.len() {
                flags[l.automation as usize] = 0;
            }
        }
    }
    flags
}

pub fn listed(song: &Song, automation: i32) -> bool {
    if automation < 0 || automation as usize >= song.automations.len() {
        return false;
    }
    clip_flags(song)[automation as usize] != 0
}

/// The automation rows in the rack's order: by gap, then in the automations' order.
pub fn rows(song: &Song) -> Vec<Row> {
    let flags = clip_flags(song);
    let mut out: Vec<Row> = (0..song.automations.len() as i32)
        .filter(|&i| flags[i as usize] != 0)
        .map(|i| Row { automation: i, gap: gap_of(song, &song.automations[i as usize]) })
        .collect();
    out.sort_by_key(|r| r.gap); // stable: automations' order inside one gap
    out
}

/// `before[k]` = how many of `rows` sit above channel row `k`
/// (`k = channels.len()`: the "add channel" row).
pub fn rows_before(song: &Song, rows: &[Row]) -> Vec<i32> {
    let mut before = vec![0i32; song.channels.len() + 1];
    for r in rows {
        if r.gap >= 0 && (r.gap as usize) < before.len() {
            before[r.gap as usize] += 1;
        }
    }
    for k in 1..before.len() {
        before[k] += before[k - 1];
    }
    before
}

/// The whole rack top to bottom: channel rows and automation rows interleaved (the "add
/// channel" row not included).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub automation: bool,
    /// A channel, or an automation.
    pub index: i32,
}

pub fn order(song: &Song) -> Vec<Entry> {
    let list = rows(song);
    let mut out = Vec::new();
    let mut next = 0usize;
    for c in 0..=song.channels.len() as i32 {
        while next < list.len() && list[next].gap == c {
            out.push(Entry { automation: true, index: list[next].automation });
            next += 1;
        }
        if (c as usize) < song.channels.len() {
            out.push(Entry { automation: false, index: c });
        }
    }
    out
}

/// Whether the rack shows the automation rows under its filter: "All", and FL's "Automation
/// clips" group (a group of that name from an imported .flp, whose channels are FL's automation
/// clips). Every other view lists channels only.
pub fn shown_under(song: &Song, filter: i32) -> bool {
    if filter == FILTER_ALL {
        return true;
    }
    filter >= 0
        && (filter as usize) < song.channel_groups.len()
        && song.channel_groups[filter as usize] == GROUP_NAME
}

// --- keeping the rows in place while the channels change --------------------------------------

/// `count` channels were inserted at row `index`: the rows at or below it move down with the
/// channels there (a channel inserted where an automation row is goes above it, as FL puts a
/// new channel right under the selected one).
pub fn channels_inserted(song: &mut Song, index: i32, count: i32) {
    for a in song.automations.edit().iter_mut() {
        if a.rack_slot >= index {
            a.rack_slot += count;
        }
    }
}

// --- moving rows (FL: an automation clip channel moves as any channel does, Alt+Up / Alt+Down) -

/// Moves automation `automation`'s row past the channel row above (delta < 0) or below it;
/// false at the top / bottom.
pub fn move_row(song: &mut Song, automation: i32, delta: i32) -> bool {
    if automation < 0 || automation as usize >= song.automations.len() || delta == 0 {
        return false;
    }
    let count = song.channels.len() as i32;
    let from = gap_of(song, &song.automations[automation as usize]);
    let to = (from + if delta < 0 { -1 } else { 1 }).clamp(0, count);
    if to == from {
        return false;
    }
    song.automations.edit()[automation as usize].rack_slot = to;
    true
}

/// The selected channels moved one row (delta < 0: up) pass an automation row next to them, as
/// FL moves channels past an automation clip channel: when the selection is one block of
/// channels and an automation row sits right above it (up) or right below it (down), that row
/// goes to the block's other side and the channels keep their rows. Returns the automation and
/// its new rack slot, `(-1, 0)` when there is none (the channels move as before, `moveChannels`).
pub fn pass_for(song: &Song, mut selection: Vec<i32>, delta: i32) -> (i32, i32) {
    selection.sort_unstable();
    selection.dedup();
    let count = song.channels.len() as i32;
    if selection.is_empty()
        || delta == 0
        || selection[0] < 0
        || *selection.last().unwrap() >= count
        || selection.last().unwrap() - selection[0] + 1 != selection.len() as i32
    {
        return (-1, 0);
    }
    let (first, last) = (selection[0], *selection.last().unwrap());
    let list = rows(song);
    if delta < 0 {
        // the lowest row right above the block goes right below it
        for r in list.iter().rev() {
            if r.gap == first {
                return (r.automation, last + 1);
            }
        }
    } else {
        // the highest row right below the block goes right above it
        for r in &list {
            if r.gap == last + 1 {
                return (r.automation, first);
            }
        }
    }
    (-1, 0)
}

pub fn pass_row(song: &mut Song, selection: Vec<i32>, delta: i32) -> bool {
    let (automation, slot) = pass_for(song, selection, delta);
    if automation < 0 {
        return false;
    }
    song.automations.edit()[automation as usize].rack_slot = slot;
    true
}

// --- FL's triggered automation clips (round 190ow, details DE-123) -----------------------------
// A step / note on an automation clip row starts the clip from its beginning and plays it while
// the note is held (FL's manual, "Triggering"; a step of no length plays the clip once). The
// engine plays them; this is the same rule for the UI: where the clip plays at `tick`.

pub fn held_for(a: &Automation, n: &Note) -> i64 {
    if n.length > 0 { n.length } else { a.length() }
}

pub fn has_triggers(song: &Song, automation: i32) -> bool {
    song.patterns.iter().any(|p| p.auto_notes.iter().any(|n| n.channel == automation))
}

/// The step / note of automation `automation` that started last at or before transport position
/// `tick` (Song mode: the Playlist's pattern clips; Pattern mode: the current pattern in its
/// loop): its start, how long it has played and how long it holds the clip. `start < 0`: none yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trigger {
    pub start: f64,
    pub since: f64,
    pub held: f64,
}

impl Default for Trigger {
    fn default() -> Self {
        Self { start: -1.0, since: 0.0, held: 0.0 }
    }
}

impl Trigger {
    pub fn playing(&self) -> bool {
        self.start >= 0.0 && self.since < self.held
    }
}

pub fn last_trigger(song: &Song, automation: i32, tick: f64) -> Trigger {
    let mut best = Trigger::default();
    if automation < 0 || automation as usize >= song.automations.len() {
        return best;
    }
    let a = &song.automations[automation as usize];
    if a.muted {
        return best;
    }
    let meter = song.meter();
    let consider = |best: &mut Trigger, start: f64, n: &Note, limit: f64| {
        let since = tick - start;
        if since < 0.0 || start < best.start {
            return;
        }
        *best = Trigger {
            start,
            since,
            held: (held_for(a, n) as f64).min(limit - start).max(1.0),
        };
    };
    if song.mode != PlayMode::Song {
        if song.current_pattern < 0 || song.current_pattern as usize >= song.patterns.len() {
            return best;
        }
        let p = &song.patterns[song.current_pattern as usize];
        let length = p.effective_length(meter).max(1) as f64;
        let base = (tick.max(0.0) / length).floor() * length;
        for n in p.auto_notes.iter() {
            if n.channel == automation && !n.muted {
                if base > 0.0 {
                    consider(&mut best, base - length + n.start as f64, n, 1.0e300);
                }
                consider(&mut best, base + n.start as f64, n, 1.0e300);
            }
        }
        return best;
    }
    for c in song.playlist.iter() {
        if c.kind != ClipKind::Pattern
            || c.pattern < 0
            || c.pattern as usize >= song.patterns.len()
            || c.muted
            || c.length <= 0
            || tick < c.start as f64
            || song.is_track_muted(c.track)
            || c.start < song.performance_zone_end()
        {
            continue;
        }
        let p = &song.patterns[c.pattern as usize];
        if p.auto_notes.is_empty() {
            continue;
        }
        let passes = clip_passes(c, p.effective_length(meter));
        for k in passes.first..=passes.last {
            for n in p.auto_notes.iter() {
                if n.channel != automation || n.muted || (passes.loops && n.start >= passes.length) {
                    continue;
                }
                let at = c.start - c.offset + if passes.loops { k * passes.length } else { 0 } + n.start;
                if at >= c.start && at < c.end() {
                    // (it plays on past the clip's end, as FL's note does)
                    consider(&mut best, at as f64, n, 1.0e300);
                }
            }
        }
    }
    best
}

/// The clip time the automation plays at `tick` because of a step / note (−1: none playing now;
/// the editor's playhead).
pub fn triggered_at(song: &Song, automation: i32, tick: f64) -> f64 {
    let t = last_trigger(song, automation, tick);
    if t.playing() { t.since } else { -1.0 }
}

/// The value the step / note started last gives the automation's target at `tick` (it holds the
/// value it reached once the note ends), and its start; `(NaN, −1)` when none has started yet
/// (the knobs on screen, AutomationDisplay).
pub fn triggered_value(song: &Song, automation: i32, tick: f64) -> (f32, f64) {
    let t = last_trigger(song, automation, tick);
    if t.start < 0.0 {
        return (f32::NAN, -1.0);
    }
    (song.automations[automation as usize].play_at(t.since.min(t.held), tick), t.start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::AutomationPoint;
    use crate::song::clip::Clip;
    use crate::song::meter::PPQ;

    fn clip(name: &str, slot: i32) -> Automation {
        let mut a = Automation::default();
        a.name = name.to_string();
        a.points.push(AutomationPoint { tick: 0, value: 0.2, tension: 0.0, ..Default::default() });
        a.points.push(AutomationPoint { tick: 4 * PPQ, value: 0.8, tension: 0.0, ..Default::default() });
        a.rack_slot = slot;
        a
    }

    fn rack(channels: i32) -> Song {
        let mut s = Song::default();
        for c in 0..channels {
            let mut ch = crate::song::channel::ChannelDef::default();
            ch.name = ((b'A' + c as u8) as char).to_string();
            s.channels.push(ch);
        }
        s
    }

    // the rack top to bottom as text: channels by name, automation rows by name in brackets
    fn text(s: &Song) -> String {
        let mut out = String::new();
        for e in order(s) {
            if e.automation {
                out.push('[');
                out.push_str(&s.automations[e.index as usize].name);
                out.push(']');
            } else {
                out.push_str(&s.channels[e.index as usize].name);
            }
        }
        out
    }

    // rackauto190oo_old_project_rows_after_the_channels
    #[test]
    fn old_project_rows_after_the_channels() {
        let mut s = rack(3);
        assert!(rows(&s).is_empty() && rows_before(&s, &[]) == vec![0, 0, 0, 0]); // (no clip: as before)
        s.automations.push(clip("x", -1));
        s.automations.push(clip("y", -1));
        assert_eq!(Automation::default().rack_slot, -1);
        assert_eq!(text(&s), "ABC[x][y]");
        assert_eq!(rows_before(&s, &rows(&s)), vec![0, 0, 0, 2]);
        // a slot past the end (a song that lost channels elsewhere) reads as "after the last channel"
        s.automations.edit()[0].rack_slot = 9;
        assert_eq!(text(&s), "ABC[x][y]");
    }

    // rackauto190oo_only_clips_get_rows
    #[test]
    fn only_clips_get_rows() {
        let mut s = rack(2);
        s.automations.push(clip("clip", 1));
        let mut live = clip("peak", 1); // a Peak Controller link: no clip
        live.source.track = 1;
        s.automations.push(live);
        let mut markers = clip("tempo", 1); // the ruler's tempo markers
        markers.tempo_markers = true;
        s.automations.push(markers);
        s.automations.push(clip("lane", 1)); // an automation lane under a Playlist track
        s.playlist_tracks.resize(1, Default::default());
        s.playlist_tracks[0].lanes.push(crate::song::links::AutomationLane { automation: 3, ..Default::default() });
        let mut empty = clip("empty", 1);
        empty.points.clear();
        s.automations.push(empty);
        assert_eq!(text(&s), "A[clip]B");
        // listed(2): tempo markers carry tempoMarkers but ALSO no tempo target is set here; clip_flags keys on tempo_markers
        assert!(listed(&s, 0) && !listed(&s, 1) && !listed(&s, 2) && !listed(&s, 3) && !listed(&s, 4));
    }

    // rackauto190oo_rows_stay_put_while_channels_change (the channels_inserted lines; insertChannel /
    // cloneChannel / removeChannel / moveChannels are RackOps and Song's own, exercised there)
    #[test]
    fn rows_stay_put_while_channels_change() {
        let mut s = rack(3); // A B C
        s.automations.push(clip("x", 2)); // A B [x] C
        assert_eq!(text(&s), "AB[x]C");
        channels_inserted(&mut s, 1, 1); // above it: the row moves down with the channels there
        assert_eq!(s.automations[0].rack_slot, 3);
        channels_inserted(&mut s, 5, 1); // below it: unchanged
        assert_eq!(s.automations[0].rack_slot, 3);
    }

    // rackauto190oo_reorder_like_fl
    #[test]
    fn reorder_like_fl() {
        let mut s = rack(3); // A B C
        s.automations.push(clip("x", -1)); // A B C [x]
        assert!(move_row(&mut s, 0, -1) && text(&s) == "AB[x]C");
        assert!(move_row(&mut s, 0, -1) && move_row(&mut s, 0, -1) && text(&s) == "[x]ABC");
        assert!(!move_row(&mut s, 0, -1)); // (at the top)
        assert!(move_row(&mut s, 0, 1) && text(&s) == "A[x]BC");
        assert!(!move_row(&mut s, 5, 1));

        // channels moved past the row (Alt+Up / Alt+Down, a drag): the row goes to the block's other side, the channels stay
        assert!(pass_row(&mut s, vec![1], -1) && text(&s) == "AB[x]C"); // B up past [x]
        let mut t = rack(3);
        t.automations.push(clip("x", 2)); // A B [x] C
        assert!(pass_row(&mut t, vec![0, 1], 1) && text(&t) == "[x]ABC"); // A B down past [x]
        assert!(pass_row(&mut t, vec![1, 0], -1) && text(&t) == "AB[x]C"); // and back up
        assert!(pass_row(&mut t, vec![2], -1) && text(&t) == "ABC[x]"); // C up past [x]
        assert!(!pass_row(&mut t, vec![0], -1)); // (nothing above A: the channels move as before, moveChannels)
        assert!(!pass_row(&mut t, vec![0], 1)); // (B is under A, no row)
        assert_eq!(pass_for(&t, vec![0, 2], -1).0, -1); // (not one block)
        assert_eq!(pass_for(&t, vec![0, 2], -1).1, 0);
        assert!(t.channels[0].name == "A" && t.channels[1].name == "B" && t.channels[2].name == "C"); // (no channel moved)
    }

    // rackauto190oo_deleting_a_clip_removes_its_row (removeAutomation is Song's own; the rows after it are these)
    #[test]
    fn deleting_a_clip_removes_its_row() {
        let mut s = rack(2);
        s.automations.push(clip("x", 1));
        s.automations.push(clip("y", 1));
        s.automations.push(clip("z", -1));
        assert_eq!(text(&s), "A[x][y]B[z]");
        s.remove_automation(1);
        assert_eq!(text(&s), "A[x]B[z]");
        assert_eq!(rows(&s), vec![Row { automation: 0, gap: 1 }, Row { automation: 1, gap: 2 }]);
    }

    // rackauto190oo_filter_views
    #[test]
    fn filter_views() {
        let mut s = rack(1);
        s.channel_groups = vec!["Drums".to_string(), GROUP_NAME.to_string()];
        assert!(shown_under(&s, FILTER_ALL));
        assert!(!shown_under(&s, FILTER_UNSORTED) && !shown_under(&s, FILTER_AUDIO_CLIPS));
        assert!(!shown_under(&s, 0) && shown_under(&s, 1)); // (FL's "Automation clips" group of an imported .flp)
    }

    // ---- triggered clips (round 190ow's pure lines; the renderer's values are the same numbers) ----

    // ra190ow::Rig, without the renderer: a constant automation 0 -> 1 over two beats, a pattern
    // clipped on the Playlist, autoNotes triggered at beat `beat` for `beats`.
    fn rig(mode: PlayMode) -> Song {
        let mut song = Song::default();
        song.mode = mode;
        let mut ch = crate::song::channel::ChannelDef::default();
        ch.name = "Tone".to_string();
        song.channels.push(ch);
        song.playlist.clear();
        let mut a = Automation::default();
        a.name = "Duck".to_string();
        a.target = crate::song::automation::AutomationTarget {
            kind: crate::song::AutomationTargetKind::MixerVolume,
            index: 0,
            slot: 0,
            param: 0,
        };
        a.points.push(AutomationPoint { tick: 0, value: 0.0, tension: 0.0, ..Default::default() });
        a.points.push(AutomationPoint { tick: 2 * PPQ, value: 1.0, tension: 0.0, ..Default::default() });
        song.automations.push(a);
        song.patterns.resize(1, Default::default());
        song.patterns[0].length_ticks = 16 * PPQ;
        let mut pc = Clip::default();
        pc.kind = ClipKind::Pattern;
        pc.pattern = 0;
        pc.length = 16 * PPQ;
        song.playlist.push(pc);
        song.patterns.push(crate::song::pattern::Pattern { length_ticks: 4 * PPQ, ..Default::default() });
        let mut pad = Clip::default();
        pad.kind = ClipKind::Pattern;
        pad.pattern = 1;
        pad.track = 3;
        pad.length = 64 * PPQ;
        song.playlist.push(pad);
        song
    }

    fn trigger(song: &mut Song, beat: f64, beats: f64) {
        song.patterns[0].auto_notes.push(Note {
            start: (beat * PPQ as f64).round() as i64,
            length: (beats * PPQ as f64).round() as i64,
            channel: 0,
            ..Default::default()
        });
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 2.0e-3
    }

    // rackauto190ow_a_note_starts_the_clip_and_plays_it_while_held (triggeredValue for the renderer's checks)
    #[test]
    fn a_note_starts_the_clip_and_plays_it_while_held() {
        let mut song = rig(PlayMode::Song);
        assert!(triggered_value(&song, 0, 0.5 * PPQ as f64).0.is_nan()); // nothing triggered
        trigger(&mut song, 4.0, 1.0); // a one-beat note at beat 4 (the clip is two beats long)
        assert!(triggered_value(&song, 0, 3.5 * PPQ as f64).0.is_nan()); // before it: the target's own value
        assert!(near(triggered_value(&song, 0, 4.0 * PPQ as f64).0, 0.0)); // the clip from its start
        assert!(near(triggered_value(&song, 0, 4.5 * PPQ as f64).0, 0.25));
        assert!(near(triggered_value(&song, 0, 4.9 * PPQ as f64).0, 0.45));
        assert!(near(triggered_value(&song, 0, 6.0 * PPQ as f64).0, 0.5)); // the note ended at beat 5: the value holds
        assert!(near(triggered_value(&song, 0, 12.0 * PPQ as f64).0, 0.5));
    }

    // rackauto190ow_a_step_plays_the_clip_once_and_a_new_one_restarts_it
    #[test]
    fn a_step_plays_the_clip_once_and_a_new_one_restarts_it() {
        let mut song = rig(PlayMode::Song);
        trigger(&mut song, 4.0, 0.0); // FL's step: no length of its own, the clip plays to its end
        assert!(near(triggered_value(&song, 0, 5.0 * PPQ as f64).0, 0.5));
        assert!(near(triggered_value(&song, 0, 5.9 * PPQ as f64).0, 0.95));
        assert!(near(triggered_value(&song, 0, 7.0 * PPQ as f64).0, 1.0)); // past its end: the last value
        trigger(&mut song, 5.0, 0.0); // a second step a beat later starts it again
        assert!(near(triggered_value(&song, 0, 5.5 * PPQ as f64).0, 0.25));
        assert!(near(triggered_value(&song, 0, 4.5 * PPQ as f64).0, 0.25)); // (the first one before it)
    }

    // rackauto190ow_a_note_longer_than_the_clip_holds_its_last_value
    #[test]
    fn a_note_longer_than_the_clip_holds_its_last_value() {
        let mut song = rig(PlayMode::Song);
        trigger(&mut song, 2.0, 6.0);
        assert!(near(triggered_value(&song, 0, 3.0 * PPQ as f64).0, 0.5));
        assert!(near(triggered_value(&song, 0, 6.0 * PPQ as f64).0, 1.0));
        assert!(near(triggered_value(&song, 0, 9.0 * PPQ as f64).0, 1.0));
    }

    // rackauto190ow_the_pattern_clip_decides_where_its_steps_play
    #[test]
    fn the_pattern_clip_decides_where_its_steps_play() {
        let mut song = rig(PlayMode::Song);
        trigger(&mut song, 4.0, 0.0);
        song.playlist.edit()[0].start = 8 * PPQ; // the pattern clip from beat 8, its first four beats cut (offset)
        song.playlist.edit()[0].offset = 2 * PPQ;
        song.playlist.edit()[0].length = 4 * PPQ;
        assert!(triggered_value(&song, 0, 9.5 * PPQ as f64).0.is_nan());
        assert!(near(triggered_value(&song, 0, 10.5 * PPQ as f64).0, 0.25)); // pattern beat 4 plays at song beat 8 - 2 + 4 = 10
        song.playlist.edit()[0].length = 3 * PPQ; // ends at beat 11
        assert!(near(triggered_value(&song, 0, 11.5 * PPQ as f64).0, 0.75));
        assert!(near(triggered_value(&song, 0, 13.0 * PPQ as f64).0, 1.0));
        assert!(triggered_value(&song, 0, 8.5 * PPQ as f64).0.is_nan()); // a step before the clip's offset never plays
        song.playlist.edit()[0].muted = true; // a muted pattern clip starts nothing
        assert!(triggered_value(&song, 0, 10.5 * PPQ as f64).0.is_nan());
    }

    // rackauto190ow_pattern_mode_plays_the_current_patterns_steps
    #[test]
    fn pattern_mode_plays_the_current_patterns_steps() {
        let mut song = rig(PlayMode::Pattern);
        song.patterns[0].length_ticks = 8 * PPQ;
        song.current_pattern = 0;
        trigger(&mut song, 2.0, 0.0);
        assert!(triggered_value(&song, 0, 1.0 * PPQ as f64).0.is_nan()); // the first pass: before the step
        assert!(near(triggered_value(&song, 0, 3.0 * PPQ as f64).0, 0.5));
        assert!(near(triggered_value(&song, 0, 6.0 * PPQ as f64).0, 1.0));
        assert!(near(triggered_value(&song, 0, 9.0 * PPQ as f64).0, 1.0)); // the second pass, before the step
        assert!(near(triggered_value(&song, 0, 11.0 * PPQ as f64).0, 0.5)); // started again at 8 + 2
        song.patterns.push(crate::song::pattern::Pattern { length_ticks: 8 * PPQ, ..Default::default() });
        song.current_pattern = song.patterns.len() as i32 - 1; // another pattern: its steps only
        assert!(triggered_value(&song, 0, 3.0 * PPQ as f64).0.is_nan());
    }

    // rackauto190ow_editor_playhead_follows_a_triggered_clip
    #[test]
    fn editor_playhead_follows_a_triggered_clip() {
        let mut song = rig(PlayMode::Song);
        trigger(&mut song, 4.0, 1.0);
        assert!(triggered_at(&song, 0, 3.0 * PPQ as f64) < 0.0);
        assert!((triggered_at(&song, 0, 4.5 * PPQ as f64) - 0.5 * PPQ as f64).abs() < 1.0);
        assert!(triggered_at(&song, 0, 5.5 * PPQ as f64) < 0.0); // the note ended: no playhead
        let v = triggered_value(&song, 0, 5.5 * PPQ as f64);
        assert!(near(v.0, 0.5) && v.1 == 4.0 * PPQ as f64); // (the knobs on screen hold the value)
        song.automations.edit()[0].muted = true;
        assert!(triggered_value(&song, 0, 4.5 * PPQ as f64).0.is_nan());
        assert!(has_triggers(&song, 0) && !has_triggers(&song, 1));
    }
}
