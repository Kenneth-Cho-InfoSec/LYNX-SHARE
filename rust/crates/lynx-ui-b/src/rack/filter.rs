//! Port of `src/core/RackFilter.h`: the Channel Rack's filter (FL's "All" dropdown) with its two built-in views.

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::Song;

pub const ALL: i32 = -1;
pub const AUDIO_CLIPS: i32 = -2;
pub const UNSORTED: i32 = -3;

pub fn is_builtin_name(name: &str) -> bool {
    name == "Audio" || name == "Audio clips" || name == "Unsorted"
}

fn group_name<'a>(song: &'a Song, channel: i32) -> Option<&'a str> {
    if channel < 0 || channel as usize >= song.channels.size() {
        return None;
    }
    let g = song.channels[channel as usize].group;
    if g >= 0 && (g as usize) < song.channel_groups.len() { Some(&song.channel_groups[g as usize]) } else { None }
}

pub fn is_audio_clip_channel(song: &Song, channel: i32) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    if song.channels[channel as usize].instrument == InstrumentKind::AudioClip {
        return true;
    }
    matches!(group_name(song, channel), Some("Audio") | Some("Audio clips"))
}

/// Whether `channel` is listed under `filter` (all, audioClips, unsorted, or a group index).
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

/// A selection under a group filter keeps only the channels the filter shows. The primary channel moves to the first
/// shown one when it is hidden; when none is shown the selection stays as it was.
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

/// The name FL 2026 shows for a group (its loader's renames).
pub fn shown_name(name: &str) -> String {
    match name {
        "Audio clips" => "Audio".into(),
        "Automation clips" => "Automation".into(),
        _ => name.into(),
    }
}

/// A valid filter for this song (a group index that no longer exists falls back to all).
pub fn clamp(song: &Song, filter: i32) -> i32 {
    if filter == AUDIO_CLIPS || filter == UNSORTED {
        return filter;
    }
    if filter >= 0 && (filter as usize) < song.channel_groups.len() { filter } else { ALL }
}

/// The group a new channel joins while `filter` is shown.
pub fn group_for_new_channel(filter: i32) -> i32 {
    if filter >= 0 { filter } else { -1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190oqTests.inc
    #[test]
    fn issues190oq_246_rack_groups_as_fl_2026_names_them() {
        let mut s = Song::default();
        s.channels.resize(3, Default::default());
        s.channel_groups = vec!["Audio".into(), "Automation clips".into(), "Leads".into()];
        s.channels[1].group = 0;
        s.channels[2].group = 2;
        assert!(is_builtin_name("Audio") && is_builtin_name("Audio clips") && is_builtin_name("Unsorted"));
        assert!(!is_builtin_name("Automation") && !is_builtin_name("Leads"));
        assert!(shows(&s, 1, AUDIO_CLIPS) && !shows(&s, 1, UNSORTED));
        assert_eq!(shown_name("Audio clips"), "Audio");
        assert_eq!(shown_name("Automation clips"), "Automation");
        assert_eq!(shown_name("Leads"), "Leads");
    }

    // tests/Sel168tTests.inc
    #[test]
    fn sel168t_rack_builtin_views() {
        let mut s = Song::default();
        s.channels.resize(5, Default::default());
        s.channels[1].instrument = InstrumentKind::AudioClip;
        s.channel_groups = vec!["Drums".into(), "Audio clips".into(), "Unsorted".into()];
        s.channels[2].group = 0;
        s.channels[3].group = 1;
        s.channels[4].group = 2;
        s.channels[0].instrument = InstrumentKind::Sampler;

        assert!(shows(&s, 1, AUDIO_CLIPS) && shows(&s, 3, AUDIO_CLIPS));
        assert!(!shows(&s, 0, AUDIO_CLIPS) && !shows(&s, 2, AUDIO_CLIPS));

        assert!(shows(&s, 0, UNSORTED) && shows(&s, 4, UNSORTED));
        assert!(!shows(&s, 1, UNSORTED) && !shows(&s, 3, UNSORTED) && !shows(&s, 2, UNSORTED));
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

    // tests/Q1c190rzTests.inc
    #[test]
    fn q1c190rz_rack_selection_keeps_the_shown_channels() {
        let mut song = Song::default();
        song.channels.resize(5, Default::default());
        song.channel_groups = vec!["Grp".into()];
        song.channels[1].group = 0;
        song.channels[3].group = 0;

        let mut rows = vec![0, 1, 2, 3, 4];
        let mut primary = 0;
        keep_shown(&song, 0, &mut rows, &mut primary);
        assert_eq!((rows.clone(), primary), (vec![1, 3], 1));

        rows = vec![0, 1, 2, 3, 4];
        primary = 3;
        keep_shown(&song, 0, &mut rows, &mut primary);
        assert_eq!((rows.clone(), primary), (vec![1, 3], 3));

        rows = vec![0, 2, 4];
        primary = 2;
        keep_shown(&song, ALL, &mut rows, &mut primary);
        assert_eq!((rows.clone(), primary), (vec![0, 2, 4], 2));

        rows = vec![0, 2];
        primary = 0;
        keep_shown(&song, 0, &mut rows, &mut primary);
        assert_eq!((rows.clone(), primary), (vec![0, 2], 0));
    }
}
