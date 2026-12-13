//! Small read-only measurements of a Song for the toolbar's meters. Port of `core/SongStats.h`.

use super::clip::ClipKind;
use super::meter::TICKS_PER_STEP;
use super::pattern::Pattern;
use super::project::PlayMode;
use super::song::Song;

// Notes of `pattern` that sound at `local_tick` (a step note lasts at least one step).
pub fn notes_at(song: &Song, pattern: &Pattern, local_tick: f64) -> i32 {
    let mut count = 0;
    for n in pattern.notes.iter() {
        if n.start as f64 > local_tick {
            break; // sorted by start
        }
        let end = (n.start + n.length.max(TICKS_PER_STEP)) as f64;
        if !n.muted
            && local_tick < end
            && n.channel >= 0
            && (n.channel as usize) < song.channels.size()
            && !song.channels[n.channel as usize].muted
        {
            count += 1;
        }
    }
    count
}

// How many notes the song plays at `tick` (the polyphony meter): in pattern mode the current pattern
// (looped), in song mode every unmuted pattern clip under the playhead plus one per audio clip.
pub fn sounding_notes(song: &Song, tick: f64) -> i32 {
    if song.patterns.is_empty() || tick < 0.0 {
        return 0;
    }
    if song.mode == PlayMode::Pattern {
        let current = song.current_pattern.clamp(0, song.patterns.len() as i32 - 1) as usize;
        let pattern = &song.patterns[current];
        let length = pattern.effective_length(song.meter()).max(1) as f64;
        return notes_at(song, pattern, tick % length);
    }
    let mut count = 0;
    for clip in song.playlist.iter() {
        if clip.muted
            || song.is_track_muted(clip.track)
            || tick < clip.start as f64
            || tick >= clip.end() as f64
        {
            continue;
        }
        match clip.kind {
            ClipKind::Audio => count += 1,
            ClipKind::Pattern if clip.pattern >= 0 && (clip.pattern as usize) < song.patterns.len() => {
                count += notes_at(song, &song.patterns[clip.pattern as usize], tick - clip.start as f64 + clip.offset as f64)
            }
            _ => {}
        }
    }
    count
}

// The unmuted automation clips under the playhead in song mode (FL's polyphony counts them too).
pub fn automation_clips_at(song: &Song, tick: f64) -> i32 {
    if song.mode != PlayMode::Song || tick < 0.0 {
        return 0;
    }
    song.playlist
        .iter()
        .filter(|c| {
            c.kind == ClipKind::Automation
                && !c.muted
                && !song.is_track_muted(c.track)
                && tick >= c.start as f64
                && tick < c.end() as f64
        })
        .count() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::clip::Clip;
    use crate::song::note::Note;

    #[test]
    fn sounding_notes_counts_the_pattern_and_the_playlist() {
        let mut s = Song::default();
        s.channels.push(Default::default());
        s.patterns.push(Pattern::default());
        s.patterns[0].notes.push(Note { start: 0, length: 100, channel: 0, ..Default::default() });
        s.patterns[0].notes.push(Note { start: 50, length: 100, channel: 0, ..Default::default() });
        assert_eq!(sounding_notes(&s, 10.0), 1);
        assert_eq!(sounding_notes(&s, 60.0), 2);
        // a muted channel or note is not heard
        s.channels.edit()[0].muted = true;
        assert_eq!(sounding_notes(&s, 60.0), 0);
        // song mode: clips under the playhead; audio clips count once
        s.mode = PlayMode::Song;
        s.playlist.push(Clip { start: 0, length: 100, pattern: 0, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Audio, start: 0, length: 100, ..Default::default() });
        assert_eq!(sounding_notes(&s, 60.0), 1); // (the pattern's channel is muted; the audio clip counts)
        assert_eq!(sounding_notes(&s, 200.0), 0);
        // automation clips at the playhead
        s.playlist.push(Clip { kind: ClipKind::Automation, start: 0, length: 100, ..Default::default() });
        assert_eq!(automation_clips_at(&s, 60.0), 1);
        assert_eq!(automation_clips_at(&s, 200.0), 0);
        s.mode = PlayMode::Pattern;
        assert_eq!(automation_clips_at(&s, 60.0), 0);
    }
}
