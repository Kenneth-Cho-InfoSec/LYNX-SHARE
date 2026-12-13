//! The tempo at a song position, with FL's pattern Tempo events and tempo automation.
//! Port of `core/TempoMap.h`.

use super::automation::{tempo_from_value, AutomationTargetKind, PatternEvent, PatternEvents};
use super::clip::{stretched_clips_loop, Clip, ClipKind};
use super::project::PlayMode;
use super::song::Song;

// The pattern's Tempo lane with events.
pub fn tempo_lane(p: &super::pattern::Pattern) -> Option<&PatternEvents> {
    p.events
        .iter()
        .find(|lane| lane.target.kind == AutomationTargetKind::Tempo && !lane.events.is_empty())
}

pub fn has_tempo_events(song: &Song) -> bool {
    song.patterns.iter().any(|p| tempo_lane(p).is_some())
}

// The last tempo automation (the one that holds the slot), or −1.
pub fn tempo_automation(song: &Song) -> i32 {
    for i in (0..song.automations.size()).rev() {
        let a = &song.automations[i];
        if a.target.kind == AutomationTargetKind::Tempo && !a.is_live() {
            return i as i32;
        }
    }
    -1
}

// Whether the tempo can move while the song plays.
pub fn active(song: &Song) -> bool {
    if song.mode != PlayMode::Song {
        return song.current_pattern >= 0
            && (song.current_pattern as usize) < song.patterns.len()
            && tempo_lane(&song.patterns[song.current_pattern as usize]).is_some();
    }
    tempo_automation(song) >= 0 || has_tempo_events(song)
}

#[derive(Clone, Copy, Debug)]
pub struct Write {
    pub tick: f64,
    pub value: f32,
}

impl Default for Write {
    fn default() -> Self {
        Self { tick: f64::NEG_INFINITY, value: f32::NAN }
    }
}

impl Write {
    pub fn any(&self) -> bool {
        !self.value.is_nan()
    }
}

// The last event of `lane` with from <= tick <= at.
pub fn last_event(lane: &PatternEvents, at: f64, from: f64) -> Option<&PatternEvent> {
    let n = lane.events.partition_point(|e| (e.tick as f64) <= at);
    if n == 0 {
        return None;
    }
    let e = &lane.events[n - 1];
    if e.tick as f64 >= from {
        Some(e)
    } else {
        None
    }
}

// The latest Tempo event pattern clip `c` played at or before `tick`, into `best` when later.
pub fn clip_write(c: &Clip, lane: &PatternEvents, pattern_length: i64, tick: f64, best: &mut Write) {
    if tick < c.start as f64 || c.length <= 0 {
        return;
    }
    let t = tick.min(c.end() as f64 - 1.0e-6);
    let offset = c.offset as f64;
    let loops = stretched_clips_loop() && pattern_length > 0 && c.offset + c.length > pattern_length;
    if !loops {
        if let Some(e) = last_event(lane, t - c.start as f64 + offset, offset) {
            let at = c.start as f64 + e.tick as f64 - offset;
            if at > best.tick {
                *best = Write { tick: at, value: e.value };
            }
        }
        return;
    }
    // a stretched clip loops its pattern: each pass plays the events before the pattern's length,
    // the first pass from the clip's offset
    let length = pattern_length as f64;
    let pos = t - c.start as f64 + offset;
    let pass = (pos / length).floor();
    let in_pass = pos - pass * length;
    let mut e = last_event(lane, in_pass.min(length - 1.0e-6), if pass == 0.0 { offset } else { -1.0 });
    let mut at = 0.0;
    if let Some(found) = e {
        at = c.start as f64 - offset + pass * length + found.tick as f64;
    } else if pass > 0.0 {
        e = last_event(lane, length - 1.0e-6, if pass == 1.0 { offset } else { -1.0 });
        if let Some(found) = e {
            at = c.start as f64 - offset + (pass - 1.0) * length + found.tick as f64;
        }
    }
    if let Some(e) = e {
        if at > best.tick {
            *best = Write { tick: at, value: e.value };
        }
    }
}

// The clips tempo_at reads: tempo automation clips and pattern clips whose pattern has a Tempo lane.
pub fn tempo_clips(song: &Song) -> Vec<&Clip> {
    song.playlist
        .iter()
        .filter(|c| {
            (c.kind == ClipKind::Automation
                && c.automation >= 0
                && (c.automation as usize) < song.automations.size()
                && song.automations[c.automation as usize].target.kind == AutomationTargetKind::Tempo)
                || (c.kind == ClipKind::Pattern
                    && c.pattern >= 0
                    && (c.pattern as usize) < song.patterns.len()
                    && tempo_lane(&song.patterns[c.pattern as usize]).is_some())
        })
        .collect()
}

// The tempo (BPM) at `tick`: a song position in song mode, the pattern position in pattern mode.
pub fn tempo_at(song: &Song, tick: f64) -> f64 {
    let clips: Vec<&Clip> = song.playlist.iter().collect();
    tempo_at_in(song, &clips, tick)
}

// tempo_at over `playlist` (the song's playlist, or a part of it in its order that holds every clip
// `tempo_clips` gives).
pub fn tempo_at_in(song: &Song, playlist: &[&Clip], tick: f64) -> f64 {
    let base = song.bpm;
    if song.mode != PlayMode::Song {
        if song.current_pattern < 0 || (song.current_pattern as usize) >= song.patterns.len() {
            return base;
        }
        let pattern = &song.patterns[song.current_pattern as usize];
        let Some(lane) = tempo_lane(pattern) else { return base };
        let length = (pattern.effective_length(song.meter()).max(1)) as f64;
        let pass = (tick.max(0.0) / length).floor();
        let mut e = last_event(lane, tick.max(0.0) - pass * length, -1.0);
        if e.is_none() && pass > 0.0 {
            e = last_event(lane, length - 1.0e-6, -1.0); // the previous loop's last event holds
        }
        return e.map(|e| tempo_from_value(e.value)).unwrap_or(base);
    }

    // the tempo automations: inside clips the one that started last wins (same start: the lowest
    // automation); after them, the value the clip that ended last ended with; before the first clip,
    // the first clip's first value
    let mut automation = Write::default();
    if tempo_automation(song) >= 0 {
        let mut inside: Option<&Clip> = None;
        let mut ended: Option<&Clip> = None;
        let mut first: Option<&Clip> = None;
        for &c in playlist {
            if c.kind != ClipKind::Automation
                || c.automation < 0
                || (c.automation as usize) >= song.automations.size()
                || c.length <= 0
                || c.muted
                || song.is_track_muted(c.track)
            {
                continue;
            }
            let a = &song.automations[c.automation as usize];
            if a.target.kind != AutomationTargetKind::Tempo || a.is_live() {
                continue;
            }
            if first.is_none()
                || c.start < first.unwrap().start
                || (c.start == first.unwrap().start && c.automation < first.unwrap().automation)
            {
                first = Some(c);
            }
            if tick < c.start as f64 {
                continue;
            }
            if tick < c.end() as f64 {
                if inside.is_none()
                    || c.start > inside.unwrap().start
                    || (c.start == inside.unwrap().start && c.automation < inside.unwrap().automation)
                {
                    inside = Some(c);
                }
            } else if ended.is_none()
                || c.end() > ended.unwrap().end()
                || (c.end() == ended.unwrap().end() && c.start > ended.unwrap().start)
            {
                ended = Some(c);
            }
        }
        if let Some(c) = inside {
            return tempo_from_value(
                song.automations[c.automation as usize].play_at(tick - c.start as f64 + c.offset as f64, tick),
            );
        }
        if let Some(c) = ended {
            automation = Write {
                tick: c.end() as f64,
                value: song.automations[c.automation as usize]
                    .play_at((c.length + c.offset) as f64, c.end() as f64),
            };
        } else if let Some(c) = first {
            automation.value = song.automations[c.automation as usize].play_at(c.offset as f64, c.start as f64);
        }
    }

    let mut events = Write::default();
    if has_tempo_events(song) {
        for &c in playlist {
            if c.kind == ClipKind::Pattern
                && c.pattern >= 0
                && (c.pattern as usize) < song.patterns.len()
                && !c.muted
                && !song.is_track_muted(c.track)
            {
                let pattern = &song.patterns[c.pattern as usize];
                if let Some(lane) = tempo_lane(pattern) {
                    clip_write(c, lane, pattern.effective_length(song.meter()), tick, &mut events);
                }
            }
        }
    }

    if events.any() && (!automation.any() || events.tick > automation.tick) {
        return tempo_from_value(events.value);
    }
    if automation.any() {
        return tempo_from_value(automation.value);
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::{Automation, AutomationPoint, AutomationTarget};
    use crate::song::clip::Clip;
    use crate::song::pattern::Pattern;
    use crate::cowvector::CowVector;

    fn tempo_lane_with(events: Vec<(i64, f32)>) -> PatternEvents {
        PatternEvents {
            target: AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() },
            events: events.into_iter().map(|(tick, value)| PatternEvent { tick, value }).collect(),
        }
    }

    #[test]
    fn pattern_mode_loops_the_current_patterns_tempo_lane() {
        let mut song = Song::default();
        song.mode = PlayMode::Pattern;
        assert_eq!(tempo_at(&song, 0.0), 130.0);
        song.patterns.push(Pattern::default());
        song.patterns[0].events.push(tempo_lane_with(vec![(0, 0.5), (960, 1.0)]));
        assert!(active(&song));
        let v = tempo_at(&song, 100.0);
        assert!(v > 130.0 && v < 522.0);
        assert_eq!(tempo_at(&song, 960.0 + 10.0), tempo_from_value(1.0)); // second loop: the last event holds
        song.current_pattern = 9;
        assert_eq!(tempo_at(&song, 0.0), 130.0);
        assert!(!active(&song));
    }

    #[test]
    fn song_mode_reads_tempo_automation_clips() {
        let mut song = Song::default();
        song.mode = PlayMode::Song;
        assert_eq!(tempo_at(&song, 0.0), 130.0);
        song.automations.push(Automation {
            target: AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() },
            points: CowVector::from_vec(vec![
                AutomationPoint { tick: 0, value: 0.25, ..Default::default() },
                AutomationPoint { tick: 960, value: 0.75, ..Default::default() },
            ]),
            ..Default::default()
        });
        song.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: 960, ..Default::default() });
        assert!(active(&song));
        assert_eq!(tempo_at(&song, 0.0), tempo_from_value(0.25));
        let mid = tempo_at(&song, 480.0);
        assert!(mid > tempo_from_value(0.25) && mid < tempo_from_value(0.75));
        // after the clip: the value it ended with
        assert_eq!(tempo_at(&song, 5000.0), tempo_from_value(0.75));
    }
}
