//! The ADR take list's row actions. Port of `AdrPanel::selectedTake` / `editTake` and the
//! Circle / Rate / Rename buttons in `src/ui/AdrWindow.cpp`. The list widget and the dialogs
//! stay in the host.

use lynx_core::adr::{AdrCue, AdrTake};
use lynx_core::song::Song;

// The take of the selected row (0: no cue or no row).
pub fn selected_take(cue: Option<&AdrCue>, row: i32) -> i32 {
    match cue {
        Some(c) if row >= 0 && (row as usize) < c.takes.len() => c.takes[row as usize].number,
        _ => 0,
    }
}

// Applies `change` to every take numbered `number`. False: there is no such take.
pub fn edit_take(cue: &mut AdrCue, number: i32, change: impl Fn(&mut AdrTake)) -> bool {
    let mut found = false;
    for t in &mut cue.takes {
        if t.number == number {
            change(t);
            found = true;
        }
    }
    found
}

// The Circle button: mark the take as the pick, or unmark it.
pub fn toggle_circled(cue: &mut AdrCue, number: i32) -> bool {
    edit_take(cue, number, |t| t.circled = !t.circled)
}

// The Rate button: one more star, and after five none.
pub fn cycle_rating(cue: &mut AdrCue, number: i32) -> bool {
    edit_take(cue, number, |t| t.rating = (t.rating + 1) % 6)
}

// The Rename dialog's OK: a trimmed, non-empty name renames the take and the channel of its clip.
// False: an empty name, or no such take.
pub fn rename_take(cue: &mut AdrCue, song: &mut Song, number: i32, name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() {
        return false;
    }
    let Some(clip_uid) = cue.takes.iter().find(|t| t.number == number).map(|t| t.clip) else {
        return false;
    };
    for t in &mut cue.takes {
        if t.number == number {
            t.name = name.to_string();
        }
    }
    if let Some(clip) = song.playlist.iter().find(|c| c.uid == clip_uid) {
        if clip.channel >= 0 && (clip.channel as usize) < song.channels.len() {
            song.channels[clip.channel as usize].name = name.to_string();
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::clip::Clip;

    fn cue(takes: &[(i32, u64)]) -> AdrCue {
        AdrCue {
            takes: takes.iter().map(|&(number, clip)| AdrTake { number, clip, ..Default::default() }).collect(),
            selected: takes.first().map(|t| t.0).unwrap_or(0),
            ..Default::default()
        }
    }

    #[test]
    fn the_selected_row_names_its_take() {
        let c = cue(&[(3, 10), (7, 20)]);
        assert_eq!(selected_take(Some(&c), 0), 3);
        assert_eq!(selected_take(Some(&c), 1), 7);
        assert_eq!(selected_take(Some(&c), -1), 0);
        assert_eq!(selected_take(Some(&c), 2), 0);
        assert_eq!(selected_take(None, 0), 0);
    }

    #[test]
    fn circle_and_rate_edit_the_selected_take() {
        let mut c = cue(&[(1, 10), (2, 20)]);
        assert!(toggle_circled(&mut c, 2));
        assert!(c.takes[1].circled);
        assert!(!c.takes[0].circled);
        assert!(toggle_circled(&mut c, 2));
        assert!(!c.takes[1].circled);
        // unknown take: nothing
        assert!(!toggle_circled(&mut c, 9));

        for expected in [1, 2, 3, 4, 5, 0] {
            assert!(cycle_rating(&mut c, 1));
            assert_eq!(c.takes[0].rating, expected);
        }
        assert!(!cycle_rating(&mut c, 9));
    }

    #[test]
    fn rename_touches_the_take_and_its_channel() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "old".into(), ..Default::default() });
        s.playlist.push(Clip { uid: 10, channel: 0, ..Default::default() });
        let mut c = cue(&[(1, 10)]);

        assert!(rename_take(&mut c, &mut s, 1, "  Take one  "));
        assert_eq!(c.takes[0].name, "Take one");
        assert_eq!(s.channels[0].name, "Take one");

        // an empty or blank name is ignored
        assert!(!rename_take(&mut c, &mut s, 1, "   "));
        assert_eq!(c.takes[0].name, "Take one");
        // no such take
        assert!(!rename_take(&mut c, &mut s, 9, "x"));
        // a take whose clip is gone still renames (the channel part is skipped)
        c.takes[0].clip = 99;
        assert!(rename_take(&mut c, &mut s, 1, "Two"));
        assert_eq!(c.takes[0].name, "Two");
        assert_eq!(s.channels[0].name, "Take one");
        // a clip on no channel is fine
        c.takes[0].clip = 10;
        s.playlist[0].channel = -1;
        assert!(rename_take(&mut c, &mut s, 1, "Three"));
        assert_eq!(s.channels[0].name, "Take one");
    }
}
