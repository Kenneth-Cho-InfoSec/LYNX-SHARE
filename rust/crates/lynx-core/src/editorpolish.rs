//! Playlist "make unique" and the transport seek rule: the song-side parts of
//! `core/EditorPolish.h` (round 190lk's second UI polish round, P8 and G6) that were not yet
//! in this crate. The Piano Roll stretch / ghost-notes parts of that header live in
//! `lynx-ui-d`'s `polish` module and its Playlist track-height laws in `lynx-platform`'s
//! `playlist_view`; this module is the part that edits a `Song`'s clips.
//!
//! The pattern / automation clips `clips` switch to their own copy of their pattern /
//! automation (clips sharing one source share one copy). The copy is named after the source
//! with " #2" (" #3"... when taken).

use crate::copyname;
use crate::song::clip::ClipKind;
use crate::song::rackops::new_pattern_name;
use crate::song::trackclips::new_clip_name;
use crate::song::Song;

fn copy_of(map: &[(i32, i32)], source: i32) -> i32 {
    for &(from, to) in map {
        if from == source {
            return to;
        }
    }
    -1
}

pub fn make_clips_unique(song: &mut Song, clips: &[i32]) {
    let mut patterns: Vec<(i32, i32)> = Vec::new(); // source -> copy
    let mut automations: Vec<(i32, i32)> = Vec::new();

    for &i in clips {
        if i < 0 || i as usize >= song.playlist.size() {
            continue;
        }
        let clip = song.playlist[i as usize].clone();

        if clip.kind == ClipKind::Pattern && clip.pattern >= 0 && (clip.pattern as usize) < song.patterns.len() {
            let mut to = copy_of(&patterns, clip.pattern);
            if to < 0 {
                let mut copy = song.patterns[clip.pattern as usize].clone();
                if copy.track_clip {
                    // (round 190ne: a track clip's copy is a new clip of its track, core/TrackClips.h)
                    copy.name = new_clip_name(song, clip.track);
                    copy.uid = 0;
                } else if copyname::default_pattern_number(&copy.name) != 0 {
                    // (FL: a pattern with no name shows its number)
                    copy.name = new_pattern_name(song);
                } else {
                    let name = copy.name.clone();
                    copy.name = copyname::next(&name, |n| song.patterns.iter().any(|p| p.name == n));
                }
                song.patterns.push(copy);
                to = song.patterns.len() as i32 - 1;
                patterns.push((clip.pattern, to));
            }
            song.playlist.edit()[i as usize].pattern = to;
        } else if clip.kind == ClipKind::Automation
            && clip.automation >= 0
            && (clip.automation as usize) < song.automations.size()
        {
            let mut to = copy_of(&automations, clip.automation);
            if to < 0 {
                let mut copy = song.automations[clip.automation as usize].clone();
                let name = copy.name.clone();
                copy.name = copyname::next(&name, |n| {
                    song.automations.iter().any(|a| a.name == n)
                });
                song.automations.push(copy);
                to = song.automations.size() as i32 - 1;
                automations.push((clip.automation, to));
            }
            song.playlist.edit()[i as usize].automation = to;
        }
    }

    if let Some(&(_, first)) = patterns.first() {
        song.current_pattern = first;
    }
}

/// Where Play starts after Stop. Without the option Stop goes back to the start (tick 0); with
/// it, to the position last chosen by a click on the timeline (`seek_tick`, -1 = none chosen).
pub fn stop_return_tick(remember_seek: bool, seek_tick: i64) -> i64 {
    if remember_seek && seek_tick > 0 {
        seek_tick
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::Automation;
    use crate::song::clip::Clip;
    use crate::song::pattern::Pattern;

    fn pattern_named(name: &str) -> Pattern {
        Pattern { name: name.to_string(), ..Default::default() }
    }

    // polish_make_clips_unique (tests/UiPolish2Tests.inc)
    #[test]
    fn make_clips_unique_pattern_and_automation() {
        let mut song = Song::default();
        song.patterns.push(pattern_named("Beat"));
        song.patterns.push(pattern_named("Beat #2")); // taken: the copy becomes "Beat #3"
        let c = Clip { pattern: 0, ..Default::default() };
        for _ in 0..3 {
            song.playlist.push(c.clone());
        }

        make_clips_unique(&mut song, &[1, 2]);
        assert_eq!(song.patterns.len(), 3);
        assert_eq!(song.patterns[2].name, "Beat #3");
        assert_eq!(song.playlist[0].pattern, 0);
        assert_eq!(song.playlist[1].pattern, 2);
        assert_eq!(song.playlist[2].pattern, 2); // clips sharing one source share one copy
        assert_eq!(song.current_pattern, 2);

        // automation clips get their own automation
        let mut a = Automation::default();
        a.name = "Cutoff".to_string();
        song.automations.push(a);
        let ac = Clip { kind: ClipKind::Automation, automation: 0, ..Default::default() };
        song.playlist.push(ac);
        make_clips_unique(&mut song, &[3, 99]); // out-of-range indices are ignored
        assert_eq!(song.automations.size(), 2);
        assert_eq!(song.automations[1].name, "Cutoff #2");
        assert_eq!(song.playlist[3].automation, 1);
        // an automation-only pass does not move the current pattern
        assert_eq!(song.current_pattern, 2);
    }

    #[test]
    fn make_clips_unique_default_named_and_track_clip_patterns() {
        // a pattern with no name of its own ("Pattern 1") shows its number: the copy takes the
        // next free default name
        let mut song = Song::default();
        song.patterns.push(pattern_named("Pattern 1"));
        song.playlist.push(Clip { pattern: 0, ..Default::default() });
        make_clips_unique(&mut song, &[0]);
        assert_eq!(song.patterns.len(), 2);
        assert_eq!(song.patterns[1].name, "Pattern 2");

        // a track clip's copy is a new clip of its track, with no uid yet
        let mut song = Song::default();
        let mut p = pattern_named("Beat");
        p.track_clip = true;
        p.uid = 42;
        song.patterns.push(p);
        song.playlist.push(Clip { pattern: 0, track: 1, ..Default::default() });
        make_clips_unique(&mut song, &[0]);
        assert_eq!(song.patterns.len(), 2);
        assert_eq!(song.patterns[1].uid, 0);
        assert!(song.patterns[1].name.ends_with("clip 1"), "name: {}", song.patterns[1].name);
        assert_eq!(song.playlist[0].pattern, 1);
    }

    // polish_remember_seek (tests/UiPolish2Tests.inc)
    #[test]
    fn remember_seek() {
        assert_eq!(stop_return_tick(false, 960), 0);
        assert_eq!(stop_return_tick(true, 960), 960);
        assert_eq!(stop_return_tick(true, -1), 0);
        assert_eq!(stop_return_tick(true, 0), 0);
    }
}
