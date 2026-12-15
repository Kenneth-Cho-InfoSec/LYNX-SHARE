//! Port of `src/core/RackFilter.h`: the Channel Rack's filter (FL's "All" dropdown) with FL's two
//! built-in views.
//!
//! A channel whose type becomes "audio clip" or "automation clip" is moved into the filter group
//! "Audio clips" / "Automation clips"; every other new channel goes to the group shown, or to
//! "Unsorted" when the view is one of those two. FL 2026 shows these groups as "Audio" and
//! "Automation" and lists "All", a line, then every group A-Z. LYNX offers the same two views for
//! every project without touching the song.

use lynx_core::song::{InstrumentKind, Song};

pub const ALL: i32 = -1;
pub const AUDIO_CLIPS: i32 = -2;
pub const UNSORTED: i32 = -3;

pub fn is_builtin_name(name: &str) -> bool {
    name == "Audio" || name == "Audio clips" || name == "Unsorted"
}

pub fn group_name<'a>(song: &'a Song, channel: i32) -> Option<&'a str> {
    if channel < 0 || channel as usize >= song.channels.len() {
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
    if channel < 0 || channel as usize >= song.channels.len() {
        return false;
    }
    if song.channels[channel as usize].instrument == InstrumentKind::AudioClip {
        return true;
    }
    matches!(group_name(song, channel), Some("Audio" | "Audio clips"))
}

/// Whether `channel` is listed under `filter` (`ALL`, `AUDIO_CLIPS`, `UNSORTED` or a group index).
pub fn shows(song: &Song, channel: i32, filter: i32) -> bool {
    if filter == ALL || channel < 0 || channel as usize >= song.channels.len() {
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

/// FL 2026 (checked live): a selection under a group filter keeps only the channels the filter
/// shows. The primary channel moves to the first shown one when it is hidden; when none is shown the
/// selection stays as it was.
pub fn keep_shown(song: &Song, filter: i32, rows: &mut Vec<i32>, primary: &mut i32) {
    if filter == ALL {
        return;
    }
    let shown: Vec<i32> = rows.iter().copied().filter(|r| shows(song, *r, filter)).collect();
    if shown.is_empty() {
        return;
    }
    if !shows(song, *primary, filter) || !shown.contains(primary) {
        *primary = *shown.iter().min().expect("shown is not empty");
    }
    *rows = shown;
}

/// The name FL 2026 shows for a group (its loader's renames: "Audio clips" -> "Audio",
/// "Automation clips" -> "Automation").
pub fn shown_name(name: &str) -> String {
    match name {
        "Audio clips" => "Audio".to_owned(),
        "Automation clips" => "Automation".to_owned(),
        other => other.to_owned(),
    }
}

/// A valid filter for this song (a group index that no longer exists falls back to all).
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

/// The group a new channel joins while `filter` is shown (FL: the group shown; none for the
/// built-in views).
pub fn group_for_new_channel(filter: i32) -> i32 {
    if filter >= 0 { filter } else { -1 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::ChannelDef;

    #[test]
    fn sel168t_rack_builtin_views() {
        let mut s = Song::default();
        s.channels.resize(5, ChannelDef::default());
        s.channels[1].instrument = InstrumentKind::AudioClip;
        s.channel_groups = vec!["Drums".to_owned(), "Audio clips".to_owned(), "Unsorted".to_owned()];
        s.channels[2].group = 0; // Drums
        s.channels[3].group = 1; // FL's "Audio clips" group (an imported audio channel)
        s.channels[4].group = 2; // FL's "Unsorted" group
        s.channels[0].instrument = InstrumentKind::Sampler;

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

    #[test]
    fn q1c190rz_rack_selection_keeps_the_shown_channels() {
        let mut song = Song::make_default();
        while song.channels.len() < 5 {
            let last = song.channels.back().unwrap().clone();
            song.channels.push(last);
        }
        song.channel_groups = vec!["Grp".to_owned()];
        song.channels[1].group = 0;
        song.channels[3].group = 0;

        let mut rows = vec![0, 1, 2, 3, 4];
        let mut primary = 0;
        keep_shown(&song, 0, &mut rows, &mut primary);
        assert!(rows == vec![1, 3] && primary == 1);

        rows = vec![0, 1, 2, 3, 4];
        primary = 3;
        keep_shown(&song, 0, &mut rows, &mut primary);
        assert!(rows == vec![1, 3] && primary == 3);

        // "All" changes nothing
        rows = vec![0, 2, 4];
        primary = 2;
        keep_shown(&song, ALL, &mut rows, &mut primary);
        assert!(rows == vec![0, 2, 4] && primary == 2);

        // nothing shown is selected: the selection stays (the engine keeps a primary channel)
        rows = vec![0, 2];
        primary = 0;
        keep_shown(&song, 0, &mut rows, &mut primary);
        assert!(rows == vec![0, 2] && primary == 0);
    }

    #[test]
    fn issues190oq_builtin_names_and_shown_names() {
        let mut s = Song::default();
        s.channels.resize(3, ChannelDef::default());
        s.channel_groups = vec!["Audio".to_owned(), "Automation clips".to_owned(), "Leads".to_owned()];
        s.channels[1].group = 0;
        s.channels[2].group = 2;
        assert!(is_builtin_name("Audio") && is_builtin_name("Audio clips") && is_builtin_name("Unsorted"));
        assert!(!is_builtin_name("Automation") && !is_builtin_name("Leads"));
        assert!(shows(&s, 1, AUDIO_CLIPS) && !shows(&s, 1, UNSORTED));
        assert!(shown_name("Audio clips") == "Audio" && shown_name("Automation clips") == "Automation" && shown_name("Leads") == "Leads");
    }
}
