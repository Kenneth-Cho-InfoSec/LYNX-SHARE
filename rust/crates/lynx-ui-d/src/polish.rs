//! Editor maths of the UI polish rounds. Port of `src/core/EditorPolish.h` (the Piano roll half):
//! the selection's stretch, drum-paint cells and the hollow ghost notes of the other clips.

use lynx_core::song::clip::{stretched_clips_loop, ClipKind};
use lynx_core::song::pattern::Pattern;
use lynx_core::song::{Note, Song};

/// Scales `originals` in time around `anchor`: a note at `anchor + d` starts at `anchor + d * factor`, and
/// its length is scaled too (at least `minimum_length`).
pub fn stretch_notes(originals: &[Note], anchor: i64, old_end: i64, new_end: i64, minimum_length: i64) -> Vec<Note> {
    let mut out = originals.to_vec();
    let old_span = old_end - anchor;
    if old_span <= 0 {
        return out;
    }
    let factor = new_end.max(minimum_length).saturating_sub(anchor) as f64 / old_span as f64;
    for n in &mut out {
        let start = anchor + ((n.start - anchor) as f64 * factor).round() as i64;
        let end = anchor + ((n.start + n.length - anchor) as f64 * factor).round() as i64;
        n.start = start.max(0);
        n.length = (end - n.start).max(minimum_length);
    }
    out
}

/// True when the channel already has a note on `key` starting inside the cell.
pub fn has_note_in_cell(pattern: &Pattern, channel: i32, key: i32, cell_start: i64, cell: i64) -> bool {
    let cell = cell.max(1);
    pattern.notes.iter().any(|n| n.channel == channel && n.key == key && n.start >= cell_start && n.start < cell_start + cell)
}

/// The song tick of the pattern's tick 0 as it plays in the Playlist (its first unmuted clip), or none.
pub fn pattern_song_origin(song: &Song, pattern: i32) -> Option<i64> {
    let mut home: Option<&lynx_core::song::Clip> = None;
    for c in song.playlist.iter() {
        if c.kind == ClipKind::Pattern && c.pattern == pattern && !c.muted && home.map(|h| c.start < h.start).unwrap_or(true) {
            home = Some(c);
        }
    }
    home.map(|h| h.start - h.offset)
}

/// The number the ruler prints for `bar` of the pattern, for a song origin (0 or less before the first bar).
pub fn song_bar_number(origin: i64, bar: i64, bar_ticks: i64) -> i64 {
    if bar_ticks <= 0 {
        return bar + 1;
    }
    (origin + bar * bar_ticks).div_euclid(bar_ticks) + 1
}

/// The notes of `channel` that play at the same time as the first Playlist clip of `pattern`, from other
/// pattern clips, mapped into `pattern`'s own time (FL draws these hollow). `other_channels`: the notes of
/// every other channel in those clips instead.
pub fn clip_ghost_notes(song: &Song, pattern: i32, channel: i32, limit: usize, other_channels: bool) -> Vec<Note> {
    let mut out = Vec::new();
    let mut home: Option<&lynx_core::song::Clip> = None;
    for c in song.playlist.iter() {
        if c.kind == ClipKind::Pattern && c.pattern == pattern && !c.muted && home.map(|h| c.start < h.start).unwrap_or(true) {
            home = Some(c);
        }
    }
    let Some(home) = home else { return out };
    let home_origin = home.start - home.offset;

    for c in song.playlist.iter() {
        if c.kind != ClipKind::Pattern
            || c.pattern == pattern
            || c.muted
            || c.pattern < 0
            || c.pattern as usize >= song.patterns.len()
            || c.ghosts_hidden
        {
            continue;
        }
        let (from, to) = (c.start.max(home.start), (c.start + c.length).min(home.start + home.length));
        if from >= to {
            continue;
        }
        let other = &song.patterns[c.pattern as usize];
        let origin = c.start - c.offset;
        let length = other.effective_length(song.meter()).max(1);
        let loops = stretched_clips_loop() && c.offset + c.length > length;
        let first_pass = if loops { ((from - origin) / length - 1).max(0) } else { 0 };
        let mut pass = first_pass;
        loop {
            for n in other.notes.iter() {
                if (if other_channels { n.channel == channel } else { n.channel != channel }) || (loops && n.start >= length) {
                    continue;
                }
                let at = origin + pass * length + n.start;
                if at < from || at >= to {
                    continue;
                }
                let mut ghost = n.clone();
                ghost.start = at - home_origin;
                ghost.length = n.length.min(to - at);
                out.push(ghost);
                if out.len() >= limit {
                    return out;
                }
            }
            pass += 1;
            if !(pass == first_pass || (loops && origin + pass * length < to)) {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Clip;

    fn pattern_with(notes: &[(i64, i64, i32, i32)]) -> Pattern {
        let mut p = Pattern::default();
        for &(start, length, key, channel) in notes {
            p.notes.push(Note { start, length, key, channel, ..Default::default() });
        }
        p
    }

    #[test]
    fn stretch_scales_start_and_length() {
        let notes = vec![
            Note { start: 100, length: 50, ..Default::default() },
            Note { start: 200, length: 100, ..Default::default() },
        ];
        let out = stretch_notes(&notes, 100, 300, 500, 1);
        assert_eq!(out[0].start, 100);
        assert_eq!(out[0].length, 100); // 50 * 2
        assert_eq!(out[1].start, 300);
        assert_eq!(out[1].length, 200);
        // a negative anchor start is clamped
        let clamped = stretch_notes(&notes, 0, 300, 1, 1);
        assert!(clamped.iter().all(|n| n.start >= 0 && n.length >= 1));
    }

    #[test]
    fn cells_and_bars() {
        let p = pattern_with(&[(0, 10, 60, 0), (40, 10, 60, 0)]);
        assert!(has_note_in_cell(&p, 0, 60, 0, 40));
        assert!(has_note_in_cell(&p, 0, 60, 40, 40));
        assert!(!has_note_in_cell(&p, 0, 60, 20, 10));
        assert!(!has_note_in_cell(&p, 1, 60, 0, 40));
        assert_eq!(song_bar_number(0, 0, 768), 1);
        assert_eq!(song_bar_number(-768, 0, 768), 0);
        assert_eq!(song_bar_number(768, 1, 768), 3);
    }

    #[test]
    fn ghosts_from_the_other_clips() {
        let mut song = Song::default();
        song.patterns.push(pattern_with(&[(0, 100, 60, 0)]));
        song.patterns.push(pattern_with(&[(0, 100, 64, 1)]));
        song.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, start: 0, length: 1000, ..Default::default() });
        song.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 1, start: 100, length: 500, ..Default::default() });
        // the other clip's notes of the same channel only
        assert!(clip_ghost_notes(&song, 0, 0, 2000, false).is_empty());
        // "every OTHER channel": channel 1 is the one asked for
        let ghosts = clip_ghost_notes(&song, 0, 0, 2000, true);
        assert_eq!(ghosts.len(), 1);
        assert_eq!(ghosts[0].key, 64);
        assert_eq!(ghosts[0].start, 100);
        song.playlist.edit()[1].ghosts_hidden = true;
        assert!(clip_ghost_notes(&song, 0, 0, 2000, true).is_empty());
    }
}
