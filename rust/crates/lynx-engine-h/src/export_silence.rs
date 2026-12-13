//! Why an export came out silent. Port of `src/core/ExportSilence.h` (round qafix190kq, QA-9 of 0.1.30).

use lynx_core::song::song::Song;

/// The reason an export of `song` has nothing to render, or the silent-render explanation.
pub fn reason(song: &Song, pattern_only: bool) -> String {
    let notes = song.patterns.iter().any(|p| !p.notes.is_empty());
    let grid_clips = song.clip_grid.as_ref().is_some_and(|g| !g.clips.is_empty());
    if song.playlist.is_empty() && !notes && !grid_clips {
        return "nothing to render: the project holds no clip and no note (an empty set or template)".to_owned();
    }
    if !pattern_only && song.playlist.is_empty() {
        return if grid_clips {
            "nothing to render: the song (Playlist / arrangement) is empty; the project's clips are only in the clip grid (Session view)".to_owned()
        } else {
            "nothing to render: the song (Playlist / arrangement) is empty; the project's notes are only in its patterns (--pattern renders the current one)".to_owned()
        };
    }
    "the render is silent (its peak stays below -60 dBFS): every clip is muted or silent, or plays through a muted or silent track".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::pattern::Pattern;
    use lynx_core::song::note::Note;

    #[test]
    fn empty_project() {
        let s = Song::default();
        assert!(reason(&s, false).starts_with("nothing to render: the project holds no clip and no note"));
    }

    #[test]
    fn notes_only() {
        let mut s = Song::default();
        let mut p = Pattern::default();
        let mut n = Note::default();
        n.start = 0;
        p.notes.push(n);
        s.patterns.push(p);
        assert!(reason(&s, false).contains("only in its patterns"));
        assert!(reason(&s, true).contains("silent"));
    }

    #[test]
    fn clip_in_playlist() {
        let mut s = Song::default();
        s.playlist.push(Default::default());
        assert!(reason(&s, false).contains("silent"));
    }
}
