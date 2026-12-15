//! Round qafix190kq (QA-9): why an export came out silent. Port of `core/ExportSilence.h`.

use crate::song::song::Song;

pub fn reason(song: &Song, pattern_only: bool) -> String {
    let notes = song.patterns.iter().any(|p| !p.notes.is_empty());
    let grid_clips = song.clip_grid.as_ref().map(|g| !g.clips.is_empty()).unwrap_or(false);
    if song.playlist.is_empty() && !notes && !grid_clips {
        return "nothing to render: the project holds no clip and no note (an empty set or template)".to_string();
    }
    if !pattern_only && song.playlist.is_empty() {
        return if grid_clips {
            "nothing to render: the song (Playlist / arrangement) is empty; the project's clips are only in the clip grid (Session view)".to_string()
        } else {
            "nothing to render: the song (Playlist / arrangement) is empty; the project's notes are only in its patterns (--pattern renders the current one)".to_string()
        };
    }
    "the render is silent (its peak stays below -60 dBFS): every clip is muted or silent, or plays through a muted or silent track".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::clip::{Clip, ClipKind};
    use crate::song::cliplauncher;
    use crate::song::note::Note;

    fn starts(s: &str, head: &str) -> bool {
        s.starts_with(head)
    }

    // qafix190kq_silent_export_says_why (the in-crate lines; the Ableton-set fixture is another slice)
    #[test]
    fn silent_export_says_why() {
        let mut empty = Song::default();
        empty.playlist.clear();
        for p in &mut empty.patterns {
            p.notes.clear();
        }
        assert!(starts(&reason(&empty, false), "nothing to render: the project holds no clip and no note"));
        // notes only in a pattern: the song is empty (the pattern export would play them)
        let mut pattern_only = empty.clone();
        if pattern_only.patterns.is_empty() {
            pattern_only.patterns.push(Default::default());
        }
        let n = Note { length: crate::song::meter::PPQ, ..Default::default() };
        pattern_only.patterns[0].notes.push(n);
        assert!(starts(&reason(&pattern_only, false), "nothing to render: the song (Playlist / arrangement) is empty; the project's notes"));
        assert!(starts(&reason(&pattern_only, true), "the render is silent"));
        // clips only in the clip grid
        let mut grid = empty.clone();
        let c = Clip { length: crate::song::meter::PPQ, ..Default::default() };
        cliplauncher::set_clip(&mut grid, 0, 0, c.clone());
        assert!(starts(
            &reason(&grid, false),
            "nothing to render: the song (Playlist / arrangement) is empty; the project's clips are only in the clip grid"
        ));
        // something in the song that plays nothing
        let mut muted = empty;
        muted.playlist.push(c);
        assert!(starts(&reason(&muted, false), "the render is silent"));
    }
}
