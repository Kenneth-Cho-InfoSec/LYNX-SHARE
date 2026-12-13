//! The Channel Rack's filter (FL's "All" dropdown) with FL's two built-in views. Port of
//! `core/RackFilter.h` (tests/Sel168tTests.inc, round 190oq).

use lynx_core::song::{InstrumentKind, Song};

pub const ALL: i32 = -1;
pub const AUDIO_CLIPS: i32 = -2;
pub const UNSORTED: i32 = -3;

pub fn is_builtin_name(name: &str) -> bool {
    name == "Audio" || name == "Audio clips" || name == "Unsorted"
}

pub fn group_name(song: &Song, channel: i32) -> Option<&str> {
    if channel < 0 || channel as usize >= song.channels.size() {
        return None;
    }
    let g = song.channels[channel as usize].group;
    if g >= 0 && (g as usize) < song.channel_groups.len() {
        Some(&song.channel_groups[g as usize])
    } else {
        None
    }
}

pub fn is_audio_clip_channel(song: &Song, channel: i32) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    if song.channels[channel as usize].instrument == InstrumentKind::AudioClip {
        return true;
    }
    matches!(group_name(song, channel), Some("Audio" | "Audio clips"))
}

// Whether `channel` is listed under `filter` (ALL, AUDIO_CLIPS, UNSORTED, or a group index).
pub fn shows(song: &Song, channel: i32, filter: i32) -> bool {
    if filter == ALL || channel < 0 || channel as usize >= song.channels.size() {
        return true;
    }
    if filter == AUDIO_CLIPS {
        return is_audio_clip_channel(song, channel);
    }
    if filter == UNSORTED {
        let name = group_name(song, channel);
        return !is_audio_clip_channel(song, channel) && (name.is_none() || name == Some("Unsorted"));
    }
    song.channels[channel as usize].group == filter
}

// A selection under a group filter keeps only the channels the filter shows (round 190rz). The
// primary channel moves to the first shown one when it is hidden; when none is shown the selection
// stays as it was.
pub fn keep_shown(song: &Song, filter: i32, rows: &mut Vec<i32>, primary: &mut i32) {
    if filter == ALL {
        return;
    }
    let shown: Vec<i32> = rows.iter().copied().filter(|&r| shows(song, r, filter)).collect();
    if shown.is_empty() {
        return;
    }
    if !shows(song, *primary, filter) || !shown.contains(primary) {
        *primary = *shown.iter().min().unwrap();
    }
    *rows = shown;
}

// The name FL 2026 shows for a group (its loader renames older projects' groups).
pub fn shown_name(name: &str) -> &str {
    match name {
        "Audio clips" => "Audio",
        "Automation clips" => "Automation",
        other => other,
    }
}

// A valid filter for this song (a group index that no longer exists falls back to ALL).
pub fn clamp(song: &Song, filter: i32) -> i32 {
    if filter == AUDIO_CLIPS || filter == UNSORTED {
        return filter;
    }
    if filter >= 0 && (filter as usize) < song.channel_groups.len() {
        filter
    } else {
        ALL
    }
}

// The group a new channel joins while `filter` is shown (none for the built-in views).
pub fn group_for_new_channel(filter: i32) -> i32 {
    if filter >= 0 { filter } else { -1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Sel168tTests.inc: sel168t_rack_builtin_views
    #[test]
    fn sel168t_rack_builtin_views() {
        let mut s = Song::default();
        s.channels.resize(5, Default::default());
        s.channels.edit()[1].instrument = InstrumentKind::AudioClip;
        s.channel_groups = vec!["Drums".into(), "Audio clips".into(), "Unsorted".into()];
        s.channels.edit()[2].group = 0; // Drums
        s.channels.edit()[3].group = 1; // FL's "Audio clips" group (an imported audio channel)
        s.channels.edit()[4].group = 2; // FL's "Unsorted" group
        s.channels.edit()[0].instrument = InstrumentKind::Sampler;

        assert!(shows(&s, 1, AUDIO_CLIPS));
        assert!(shows(&s, 3, AUDIO_CLIPS));
        assert!(!shows(&s, 0, AUDIO_CLIPS));
        assert!(!shows(&s, 2, AUDIO_CLIPS));

        assert!(shows(&s, 0, UNSORTED));
        assert!(shows(&s, 4, UNSORTED));
        assert!(!shows(&s, 1, UNSORTED)); // audio clips are hidden there, as in FL
        assert!(!shows(&s, 3, UNSORTED));
        assert!(!shows(&s, 2, UNSORTED));

        for c in 0..5 {
            assert!(shows(&s, c, ALL));
        }
        assert!(shows(&s, 2, 0) && !shows(&s, 0, 0));

        assert_eq!(clamp(&s, 7), ALL);
        assert_eq!(clamp(&s, UNSORTED), UNSORTED);
        assert_eq!(group_for_new_channel(AUDIO_CLIPS), -1);
        assert_eq!(group_for_new_channel(0), 0);
        assert!(is_builtin_name("Audio clips") && is_builtin_name("Unsorted") && !is_builtin_name("Drums"));
    }
}
