//! FL's automation clip channels in the Channel rack. Port of the row model of
//! `core/RackAutomation.h` (round 190oo, design review 2 PAT-7).
//!
//! LYNX keeps automation clips apart from the channels (`Song::automations`), so the rack shows
//! them as rows of their own between the channel rows. Where a row sits is `Automation::rack_slot`,
//! the gap it fills: above channel row `rack_slot`; -1 = after the last channel.
//!
//! Remaining in the C++ header but not ported here (they need the engine / renderer): the
//! triggered-clip playback queries (`heldFor`, `hasTriggers`, `lastTrigger`, `triggeredAt`,
//! `triggeredValue`).

use lynx_core::song::project::PlayMode;
use lynx_core::song::{clip_passes, Automation, ClipKind, Note, Song};

// FL's built-in filter group of the automation clip channels.
pub const GROUP_NAME: &str = "Automation clips";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub automation: i32, // index into Song::automations
    pub gap: i32,        // the row sits above channel row `gap` (channels.size(): after the last)
}

// The gap of automation `a`'s row (-1 and anything past the end: after the last channel).
pub fn gap_of(song: &Song, a: &Automation) -> i32 {
    let count = song.channels.size() as i32;
    if a.rack_slot < 0 || a.rack_slot > count { count } else { a.rack_slot }
}

// The automations that are FL automation clips, so they get a row: a clip with points; not a live
// controller link, not the ruler's tempo markers and not an automation lane under a Playlist track.
pub fn clip_flags(song: &Song) -> Vec<bool> {
    let mut flags = vec![true; song.automations.size()];
    for i in 0..song.automations.size() {
        let a = &song.automations[i];
        if a.is_live() || a.tempo_markers || a.points.is_empty() {
            flags[i] = false;
        }
    }
    for t in &song.playlist_tracks {
        for l in &t.lanes {
            if l.automation >= 0 && (l.automation as usize) < flags.len() {
                flags[l.automation as usize] = false;
            }
        }
    }
    flags
}

pub fn listed(song: &Song, automation: i32) -> bool {
    if automation < 0 || automation as usize >= song.automations.size() {
        return false;
    }
    clip_flags(song)[automation as usize]
}

// The automation rows in the rack's order: by gap, then in the automations' order.
pub fn rows(song: &Song) -> Vec<Row> {
    let flags = clip_flags(song);
    let mut out: Vec<Row> = Vec::new();
    for i in 0..song.automations.size() {
        if flags[i] {
            out.push(Row { automation: i as i32, gap: gap_of(song, &song.automations[i]) });
        }
    }
    out.sort_by_key(|r| r.gap); // stable
    out
}

// before[k] = how many of `rows` sit above channel row k (k = channels.size(): the "add channel"
// row).
pub fn rows_before(song: &Song, rows: &[Row]) -> Vec<i32> {
    let mut before = vec![0; song.channels.size() + 1];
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

// The whole rack top to bottom: channel rows and automation rows interleaved ("add channel" not
// included).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub automation: bool,
    pub index: i32, // a channel, or an automation
}

pub fn order(song: &Song) -> Vec<Entry> {
    let mut out = Vec::new();
    let list = rows(song);
    let mut next = 0;
    for c in 0..=song.channels.size() as i32 {
        while next < list.len() && list[next].gap == c {
            out.push(Entry { automation: true, index: list[next].automation });
            next += 1;
        }
        if c < song.channels.size() as i32 {
            out.push(Entry { automation: false, index: c });
        }
    }
    out
}

// Whether the rack shows the automation rows under its filter: "All", and FL's "Automation clips"
// group.
pub fn shown_under(song: &Song, filter: i32) -> bool {
    if filter == crate::rackfilter::ALL {
        return true;
    }
    filter >= 0 && (filter as usize) < song.channel_groups.len() && song.channel_groups[filter as usize] == GROUP_NAME
}

// `count` channels were inserted at row `index`: the rows at or below it move down with them.
pub fn channels_inserted(song: &mut Song, index: i32, count: i32) {
    for a in song.automations.edit() {
        if a.rack_slot >= index {
            a.rack_slot += count;
        }
    }
}

// Moves automation `automation`'s row past the channel row above (delta < 0) or below it; false at
// the top / bottom.
pub fn move_row(song: &mut Song, automation: i32, delta: i32) -> bool {
    if automation < 0 || automation as usize >= song.automations.size() || delta == 0 {
        return false;
    }
    let count = song.channels.size() as i32;
    let from = gap_of(song, &song.automations[automation as usize]);
    let to = (from + if delta < 0 { -1 } else { 1 }).clamp(0, count);
    if to == from {
        return false;
    }
    song.automations.edit()[automation as usize].rack_slot = to;
    true
}

// The selected channels moved one row pass an automation row next to them: that row goes to the
// block's other side and the channels keep their rows. Returns the automation and its new
// rack_slot, (-1, 0) when there is none.
pub fn pass_for(song: &Song, mut selection: Vec<i32>, delta: i32) -> (i32, i32) {
    selection.sort_unstable();
    selection.dedup();
    let count = song.channels.size() as i32;
    if selection.is_empty()
        || delta == 0
        || selection[0] < 0
        || selection[selection.len() - 1] >= count
        || selection[selection.len() - 1] - selection[0] + 1 != selection.len() as i32
    {
        return (-1, 0);
    }
    let first = selection[0];
    let last = selection[selection.len() - 1];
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

pub fn pass_row(song: &mut Song, selection: &[i32], delta: i32) -> bool {
    let (automation, slot) = pass_for(song, selection.to_vec(), delta);
    if automation < 0 {
        return false;
    }
    song.automations.edit()[automation as usize].rack_slot = slot;
    true
}

// --- FL's triggered automation clips -----------------------------------------------------
// A step / note on an automation clip row starts the clip from its beginning and plays it while
// the note is held (a step of no length plays the clip once). The engine plays them; these are the
// same rules as pure queries over the Song, for the UI (where the clip plays at `tick`).

pub fn held_for(a: &Automation, n: &Note) -> i64 {
    if n.length > 0 { n.length } else { a.length() }
}

pub fn has_triggers(song: &Song, automation: i32) -> bool {
    for p in &song.patterns {
        for n in p.auto_notes.iter() {
            if n.channel == automation {
                return true;
            }
        }
    }
    false
}

// The step / note of automation `automation` that started last at or before `tick`: its start, how
// long it has played and how long it holds the clip. start < 0: none yet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trigger {
    pub start: f64,
    pub since: f64,
    pub held: f64,
}

impl Trigger {
    pub fn playing(&self) -> bool {
        self.start >= 0.0 && self.since < self.held
    }
}

pub fn last_trigger(song: &Song, automation: i32, tick: f64) -> Trigger {
    let mut best = Trigger { start: -1.0, ..Default::default() };
    if automation < 0 || automation as usize >= song.automations.size() || song.automations[automation as usize].muted {
        return best;
    }
    let a = &song.automations[automation as usize];
    let meter = song.meter();
    {
        let mut consider = |start: f64, n: &Note, limit: f64| {
            let since = tick - start;
            if since < 0.0 || start < best.start {
                return;
            }
            best = Trigger { start, since, held: 1.0f64.max((held_for(a, n) as f64).min(limit - start)) };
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
                        consider(base - length + n.start as f64, n, 1.0e300);
                    }
                    consider(base + n.start as f64, n, 1.0e300);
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
                        consider(at as f64, n, 1.0e300);
                    }
                }
            }
        }
    }
    best
}

// The clip time the automation plays at `tick` because of a step / note (-1: none playing now).
pub fn triggered_at(song: &Song, automation: i32, tick: f64) -> f64 {
    let t = last_trigger(song, automation, tick);
    if t.playing() { t.since } else { -1.0 }
}

// The value the step / note started last gives the automation's target at `tick` (it holds the
// value it reached once the note ends), and its start; NaN / -1 when none has started yet.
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
    use lynx_core::song::links::AutomationLane;
    use lynx_core::song::{
        rackops, AutomationPoint, AutomationTarget, AutomationTargetKind, ChannelDef, Clip, ClipKind, Note,
        PlaylistTrack, PPQ,
    };
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::project::PlayMode;

    fn clip(name: &str, slot: i32) -> Automation {
        let mut a = Automation::default();
        a.name = name.to_string();
        a.points = lynx_core::cowvector::CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value: 0.2, ..Default::default() },
            AutomationPoint { tick: 4 * lynx_core::song::PPQ, value: 0.8, ..Default::default() },
        ]);
        a.rack_slot = slot;
        a
    }

    fn rack(channels: usize) -> Song {
        let mut s = Song::default();
        for c in 0..channels {
            s.channels.push(ChannelDef { name: ((b'A' + c as u8) as char).to_string(), ..Default::default() });
        }
        s
    }

    // The rack top to bottom as text: channels by name, automation rows by name in brackets.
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

    // tests/RackAutomation190ooTests.inc: rackauto190oo_old_project_rows_after_the_channels
    #[test]
    fn rackauto190oo_old_project_rows_after_the_channels() {
        let mut s = rack(3);
        assert!(rows(&s).is_empty());
        assert_eq!(rows_before(&s, &[]), vec![0, 0, 0, 0]); // (no clip: as before)
        s.automations.push(clip("x", -1));
        s.automations.push(clip("y", -1));
        assert_eq!(Automation::default().rack_slot, -1);
        assert_eq!(text(&s), "ABC[x][y]");
        assert_eq!(rows_before(&s, &rows(&s)), vec![0, 0, 0, 2]);
        // a slot past the end reads as "after the last channel"
        s.automations.edit()[0].rack_slot = 9;
        assert_eq!(text(&s), "ABC[x][y]");
    }

    // tests/RackAutomation190ooTests.inc: rackauto190oo_only_clips_get_rows
    #[test]
    fn rackauto190oo_only_clips_get_rows() {
        let mut s = rack(2);
        s.automations.push(clip("clip", 1));
        let mut live = clip("peak", 1); // a Peak Controller link: no clip
        live.source.track = 1;
        s.automations.push(live);
        let mut markers = clip("tempo", 1); // the ruler's tempo markers
        markers.target.kind = AutomationTargetKind::Tempo;
        markers.tempo_markers = true;
        s.automations.push(markers);
        s.automations.push(clip("lane", 1)); // an automation lane under a Playlist track
        s.playlist_tracks.resize(1, PlaylistTrack::default());
        s.playlist_tracks[0].lanes.push(AutomationLane { automation: 3, ..Default::default() });
        let mut empty = clip("empty", 1);
        empty.points.clear();
        s.automations.push(empty);
        assert_eq!(text(&s), "A[clip]B");
        assert!(listed(&s, 0));
        for i in 1..5 {
            assert!(!listed(&s, i));
        }
    }

    // tests/RackAutomation190ooTests.inc: rackauto190oo_rows_stay_put_while_channels_change
    #[test]
    fn rackauto190oo_rows_stay_put_while_channels_change() {
        let mut s = rack(3); // A B C
        s.automations.push(clip("x", 2)); // A B [x] C
        assert_eq!(text(&s), "AB[x]C");
        rackops::insert_channel(&mut s, 1, ChannelDef::default()); // above it
        s.channels.edit()[1].name = "N".into();
        assert_eq!(text(&s), "ANB[x]C");
        assert_eq!(s.automations[0].rack_slot, 3);
        rackops::clone_channel(&mut s, 2); // B's clone goes right under B, above the row
        assert_eq!(text(&s), "ANBB #2[x]C");
        rackops::remove_channels(&mut s, vec![0]); // a channel above it
        assert_eq!(text(&s), "NBB #2[x]C");
        assert_eq!(s.automations[0].rack_slot, 3);
        rackops::remove_channels(&mut s, vec![3]); // the channel under it: the row is now after the last
        assert_eq!(text(&s), "NBB #2[x]");
        // moving channels as a block keeps the row in its gap
        let mut t = rack(3);
        t.automations.push(clip("x", 1)); // A [x] B C
        let mut selection = vec![2];
        assert!(rackops::move_channels(&mut t, &mut selection, -1)); // C up: A [x] C B
        assert_eq!(text(&t), "A[x]CB");
    }

    // tests/RackAutomation190ooTests.inc: rackauto190oo_reorder_like_fl
    #[test]
    fn rackauto190oo_reorder_like_fl() {
        let mut s = rack(3); // A B C
        s.automations.push(clip("x", -1)); // A B C [x]
        assert!(move_row(&mut s, 0, -1) && text(&s) == "AB[x]C");
        assert!(move_row(&mut s, 0, -1) && move_row(&mut s, 0, -1) && text(&s) == "[x]ABC");
        assert!(!move_row(&mut s, 0, -1)); // (at the top)
        assert!(move_row(&mut s, 0, 1) && text(&s) == "A[x]BC");
        assert!(!move_row(&mut s, 5, 1));

        // channels moved past the row: the row goes to the block's other side
        assert!(pass_row(&mut s, &[1], -1) && text(&s) == "AB[x]C"); // B up past [x]
        let mut t = rack(3);
        t.automations.push(clip("x", 2)); // A B [x] C
        assert!(pass_row(&mut t, &[0, 1], 1) && text(&t) == "[x]ABC"); // A B down past [x]
        assert!(pass_row(&mut t, &[1, 0], -1) && text(&t) == "AB[x]C"); // and back up
        assert!(pass_row(&mut t, &[2], -1) && text(&t) == "ABC[x]"); // C up past [x]
        assert!(!pass_row(&mut t, &[0], -1)); // (nothing above A)
        assert!(!pass_row(&mut t, &[0], 1)); // (B is under A, no row)
        assert_eq!(pass_for(&t, vec![0, 2], -1).0, -1); // (not one block)
        assert!(t.channels[0].name == "A" && t.channels[1].name == "B" && t.channels[2].name == "C"); // (no channel moved)
    }

    // tests/RackAutomation190ooTests.inc: rackauto190oo_deleting_a_clip_removes_its_row
    #[test]
    fn rackauto190oo_deleting_a_clip_removes_its_row() {
        let mut s = rack(2);
        s.automations.push(clip("x", 1));
        s.automations.push(clip("y", 1));
        s.automations.push(clip("z", -1));
        assert_eq!(text(&s), "A[x][y]B[z]");
        s.remove_automation(1);
        assert_eq!(text(&s), "A[x]B[z]");
        assert_eq!(rows(&s), vec![Row { automation: 0, gap: 1 }, Row { automation: 1, gap: 2 }]);
    }

    // --- triggered automation clips -------------------------------------------------------

    fn trigger_song(mode: PlayMode) -> Song {
        let mut song = Song::make_default();
        song.mode = mode;
        song.channels.clear();
        song.channels.push(ChannelDef { name: "Tone".into(), ..Default::default() });
        song.playlist.clear();
        song.automations.clear();
        song.mixer = lynx_core::cowvector::CowVector::from_vec(Song::default_mixer(2));
        let mut a = Automation::default();
        a.name = "Duck".into();
        a.target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 0, ..Default::default() };
        a.points = lynx_core::cowvector::CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value: 0.0, ..Default::default() },
            AutomationPoint { tick: 2 * PPQ, value: 1.0, ..Default::default() },
        ]);
        song.automations.push(a);
        song.patterns.resize(1, Pattern::default());
        song.patterns[0].length_ticks = 16 * PPQ;
        let pc = Clip { kind: ClipKind::Pattern, pattern: 0, length: 16 * PPQ, ..Default::default() };
        song.playlist.push(pc);
        song.patterns.push(Pattern::default());
        song.patterns[1].length_ticks = 4 * PPQ;
        let pad = Clip { kind: ClipKind::Pattern, pattern: 1, track: 3, length: 64 * PPQ, ..Default::default() };
        song.playlist.push(pad);
        song
    }

    fn trigger(song: &mut Song, beat: f64, beats: f64) {
        let n = Note {
            start: (beat * PPQ as f64).round() as i64,
            length: (beats * PPQ as f64).round() as i64,
            channel: 0,
            ..Default::default()
        };
        song.patterns[0].auto_notes.push(n);
        song.patterns[0].sort_notes();
    }

    // The renderer's automation slot, read from the trigger queries.
    fn at(song: &Song, beat: f64) -> f32 {
        let (v, start) = triggered_value(song, 0, beat * PPQ as f64);
        if start < 0.0 { f32::NAN } else { v }
    }

    fn near(a: f32, b: f32) -> bool {
        (a.is_nan() && b.is_nan()) || (a - b).abs() < 2.0e-3
    }

    // tests/RackAutomation190owTests.inc: rackauto190ow_a_note_starts_the_clip_and_plays_it_while_held
    #[test]
    fn rackauto190ow_a_note_starts_the_clip_and_plays_it_while_held() {
        let mut song = trigger_song(PlayMode::Song);
        assert!(at(&song, 0.5).is_nan()); // nothing triggered
        trigger(&mut song, 4.0, 1.0); // a one-beat note at beat 4 (the clip is two beats long)
        assert!(at(&song, 3.5).is_nan()); // before it
        assert!(near(at(&song, 4.0), 0.0)); // the clip from its start
        assert!(near(at(&song, 4.5), 0.25));
        assert!(near(at(&song, 4.9), 0.45));
        assert!(near(at(&song, 6.0), 0.5)); // the note ended at beat 5: the value it reached holds
        assert!(near(at(&song, 12.0), 0.5));
    }

    // tests/RackAutomation190owTests.inc: rackauto190ow_a_step_plays_the_clip_once_and_a_new_one_restarts_it
    #[test]
    fn rackauto190ow_a_step_plays_the_clip_once_and_a_new_one_restarts_it() {
        let mut song = trigger_song(PlayMode::Song);
        trigger(&mut song, 4.0, 0.0); // FL's step: no length of its own, the clip plays to its end
        assert!(near(at(&song, 5.0), 0.5));
        assert!(near(at(&song, 5.9), 0.95));
        assert!(near(at(&song, 7.0), 1.0)); // past its end: the last value
        trigger(&mut song, 5.0, 0.0); // a second step a beat later starts it again
        assert!(near(at(&song, 5.5), 0.25));
        assert!(near(at(&song, 4.5), 0.25)); // (the first one before it)
    }

    // tests/RackAutomation190owTests.inc: rackauto190ow_a_note_longer_than_the_clip_holds_its_last_value
    #[test]
    fn rackauto190ow_a_note_longer_than_the_clip_holds_its_last_value() {
        let mut song = trigger_song(PlayMode::Song);
        trigger(&mut song, 2.0, 6.0);
        assert!(near(at(&song, 3.0), 0.5));
        assert!(near(at(&song, 6.0), 1.0));
        assert!(near(at(&song, 9.0), 1.0));
    }

    // tests/RackAutomation190owTests.inc: rackauto190ow_pattern_mode_plays_the_current_patterns_steps
    #[test]
    fn rackauto190ow_pattern_mode_plays_the_current_patterns_steps() {
        let mut song = trigger_song(PlayMode::Pattern);
        song.patterns[0].length_ticks = 8 * PPQ;
        song.current_pattern = 0;
        trigger(&mut song, 2.0, 0.0);
        assert!(at(&song, 1.0).is_nan()); // the first pass: before the step
        assert!(near(at(&song, 3.0), 0.5));
        assert!(near(at(&song, 6.0), 1.0));
        assert!(near(at(&song, 9.0), 1.0)); // the second pass, before the step: the pass before still holds
        assert!(near(at(&song, 11.0), 0.5)); // started again at 8 + 2
        song.patterns.push(Pattern::default());
        song.patterns[1].length_ticks = 8 * PPQ;
        song.current_pattern = song.patterns.len() as i32 - 1; // another pattern: its steps only
        assert!(at(&song, 3.0).is_nan());
    }

    // tests/RackAutomation190ooTests.inc: rackauto190oo_filter_views
    #[test]
    fn rackauto190oo_filter_views() {
        let mut s = rack(1);
        s.channel_groups = vec!["Drums".into(), GROUP_NAME.into()];
        assert!(shown_under(&s, crate::rackfilter::ALL));
        assert!(!shown_under(&s, crate::rackfilter::UNSORTED));
        assert!(!shown_under(&s, crate::rackfilter::AUDIO_CLIPS));
        assert!(!shown_under(&s, 0));
        assert!(shown_under(&s, 1)); // (FL's "Automation clips" group of an imported .flp)
    }
}
