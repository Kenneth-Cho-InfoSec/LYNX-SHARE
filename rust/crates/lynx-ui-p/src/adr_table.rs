//! The ADR cue table's cell edits and the panel's combo box items. Port of the cue list's
//! `cellDoubleClicked` / Alt-click timecode edit and `refresh`'s insert / output choices in
//! `src/ui/AdrWindow.cpp`. The table, dialogs and combo boxes stay in the host.

use lynx_core::adr::{AdrCue, Status};
use lynx_core::song::video::{videotrack, VideoSettings};
use lynx_core::song::Song;

use crate::adr_panel::parse_timecode_text;

// A text column the double click edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueField {
    Id,
    Character,
    Line,
}

impl CueField {
    pub fn text(self, cue: &AdrCue) -> &str {
        match self {
            CueField::Id => &cue.id,
            CueField::Character => &cue.character,
            CueField::Line => &cue.line,
        }
    }

    pub fn set(self, cue: &mut AdrCue, value: &str) {
        let slot = match self {
            CueField::Id => &mut cue.id,
            CueField::Character => &mut cue.character,
            CueField::Line => &mut cue.line,
        };
        *slot = value.to_string();
    }
}

// What a double click on a column does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueCellAction {
    SeekTime(bool), // true: the in point, false: the out
    StatusMenu,
    EditText(CueField),
}

pub fn cue_cell_action(column: i32) -> CueCellAction {
    match column {
        2 => CueCellAction::SeekTime(true),
        3 => CueCellAction::SeekTime(false),
        6 => CueCellAction::StatusMenu,
        1 => CueCellAction::EditText(CueField::Id),
        4 => CueCellAction::EditText(CueField::Character),
        _ => CueCellAction::EditText(CueField::Line),
    }
}

// The status menu's entries in order, ticked for the cue's status.
pub fn status_menu(cue: &AdrCue) -> Vec<(Status, bool)> {
    [Status::Todo, Status::Recorded, Status::Approved, Status::Omit]
        .into_iter()
        .map(|s| (s, s == cue.status))
        .collect()
}

// An Alt-click on a time cell typed a timecode: an in point never goes below 0, and an out point
// always stays after the in point (2 s after it when it would not).
pub fn edit_cue_time(cue: &mut AdrCue, is_in: bool, t: f64) {
    if is_in {
        cue.r#in = t.max(0.0);
    } else {
        cue.out = t;
    }
    if cue.out <= cue.r#in {
        cue.out = cue.r#in + 2.0;
    }
}

// The same from the typed text: None when it is not a timecode.
pub fn typed_cue_time(settings: &VideoSettings, cue: &mut AdrCue, is_in: bool, text: &str) -> Option<f64> {
    let t = parse_timecode_text(settings, text)?;
    edit_cue_time(cue, is_in, t);
    Some(t)
}

// Where a double click on a time cell seeks: the cue time as song ticks (never before 0).
pub fn time_click_ticks(song: &Song, cue: &AdrCue, is_in: bool) -> i64 {
    let seconds = if is_in { cue.r#in } else { cue.out };
    videotrack::ticks_for_seconds(song, seconds.max(0.0)).round() as i64
}

// One combo box entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectItem {
    pub id: i32,
    pub text: String,
}

fn with_none(items: Vec<SelectItem>) -> Vec<SelectItem> {
    std::iter::once(SelectItem { id: 1, text: "(none)".into() }).chain(items).collect()
}

// The mixer insert choices ("(none)", then "Insert i" and the insert's name) and the id to
// select (the settings value, 0 or less: none). `mixer_names` is indexed by insert; the master at
// 0 is not offered.
pub fn insert_items(mixer_names: &[String], current: i32) -> (Vec<SelectItem>, i32) {
    let items = (1..mixer_names.len()).map(|i| {
        let name = &mixer_names[i];
        SelectItem {
            id: i as i32 + 2,
            text: if name.is_empty() {
                format!("Insert {i}")
            } else {
                format!("Insert {i} - {name}")
            },
        }
    });
    let selected = if current >= 1 { current + 2 } else { 1 };
    (with_none(items.collect()), selected)
}

// The headphone output choices: each pair of output names as "left + right" (an odd last one is
// dropped), and the id to select (-1 or less: none).
pub fn output_items(output_names: &[String], current: i32) -> (Vec<SelectItem>, i32) {
    let items = (0..output_names.len().saturating_sub(1))
        .step_by(2)
        .map(|i| SelectItem { id: i as i32 + 2, text: format!("{} + {}", output_names[i], output_names[i + 1]) });
    let selected = if current >= 0 { current + 2 } else { 1 };
    (with_none(items.collect()), selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::adr::AdrCue;
    use lynx_core::song::meter::PPQ;

    fn cue(in_: f64, out: f64) -> AdrCue {
        AdrCue { id: "C1".into(), character: "Ana".into(), line: "Hello".into(), r#in: in_, out, ..Default::default() }
    }

    #[test]
    fn a_double_click_maps_columns_to_actions() {
        assert_eq!(cue_cell_action(1), CueCellAction::EditText(CueField::Id));
        assert_eq!(cue_cell_action(4), CueCellAction::EditText(CueField::Character));
        assert_eq!(cue_cell_action(5), CueCellAction::EditText(CueField::Line));
        assert_eq!(cue_cell_action(0), CueCellAction::EditText(CueField::Line));
        assert_eq!(cue_cell_action(2), CueCellAction::SeekTime(true));
        assert_eq!(cue_cell_action(3), CueCellAction::SeekTime(false));
        assert_eq!(cue_cell_action(6), CueCellAction::StatusMenu);
    }

    #[test]
    fn a_text_cell_edit_keeps_the_typed_string() {
        let mut c = cue(0.0, 2.0);
        assert_eq!(CueField::Id.text(&c), "C1");
        CueField::Id.set(&mut c, "A7");
        assert_eq!(c.id, "A7");
        CueField::Character.set(&mut c, "");
        assert_eq!(c.character, "");
        CueField::Line.set(&mut c, "  spaced  ");
        assert_eq!(c.line, "  spaced  ");
    }

    #[test]
    fn the_status_menu_ticks_the_cue_status() {
        let mut c = cue(0.0, 2.0);
        assert_eq!(status_menu(&c)[0], (Status::Todo, true));
        c.status = Status::Approved;
        let m = status_menu(&c);
        assert_eq!(m.len(), 4);
        assert_eq!(m[2], (Status::Approved, true));
        assert!(m.iter().filter(|e| e.1).count() == 1);
    }

    #[test]
    fn a_typed_time_keeps_the_cue_ordered() {
        let mut c = cue(10.0, 12.0);
        // an out before the in: 2 s after it
        edit_cue_time(&mut c, false, 5.0);
        assert_eq!((c.r#in, c.out), (10.0, 12.0));
        edit_cue_time(&mut c, false, 11.0);
        assert_eq!(c.out, 11.0);
        // an in after the out pushes it
        edit_cue_time(&mut c, true, 20.0);
        assert_eq!((c.r#in, c.out), (20.0, 22.0));
        // an in is never negative
        edit_cue_time(&mut c, true, -3.0);
        assert_eq!((c.r#in, c.out), (0.0, 22.0));
        // an exactly equal out becomes 2 s
        edit_cue_time(&mut c, false, 0.0);
        assert_eq!(c.out, 2.0);
    }

    #[test]
    fn typed_timecode_text_edits_only_when_it_parses() {
        let settings = VideoSettings::default(); // 25 fps
        let mut c = cue(0.0, 2.0);
        assert_eq!(typed_cue_time(&settings, &mut c, true, "00:00:05:00"), Some(5.0));
        assert_eq!((c.r#in, c.out), (5.0, 7.0)); // the out followed
        assert_eq!(typed_cue_time(&settings, &mut c, false, "00:00:03:00"), Some(3.0));
        assert_eq!((c.r#in, c.out), (5.0, 7.0)); // an out before the in is refused
        assert_eq!(typed_cue_time(&settings, &mut c, false, "not a time"), None);
        assert_eq!((c.r#in, c.out), (5.0, 7.0));
    }

    #[test]
    fn a_time_double_click_seeks_to_the_cue_time() {
        let mut song = Song::default();
        song.bpm = 120.0;
        let c = cue(2.0, 4.0);
        let per_second = 120.0 / 60.0 * PPQ as f64;
        assert_eq!(time_click_ticks(&song, &c, true), (2.0 * per_second).round() as i64);
        assert_eq!(time_click_ticks(&song, &c, false), (4.0 * per_second).round() as i64);
        // a negative in point does not seek before the song
        let c = cue(-1.0, 1.0);
        assert_eq!(time_click_ticks(&song, &c, true), 0);
    }

    #[test]
    fn insert_choices_skip_the_master_and_keep_names() {
        let names = ["master".to_string(), "".to_string(), "Vocals".to_string()];
        let (items, selected) = insert_items(&names, 2);
        assert_eq!(
            items,
            vec![
                SelectItem { id: 1, text: "(none)".into() },
                SelectItem { id: 3, text: "Insert 1".into() },
                SelectItem { id: 4, text: "Insert 2 - Vocals".into() },
            ]
        );
        assert_eq!(selected, 4);
        // 0 or less selects none; the id is the insert's + 2
        assert_eq!(insert_items(&names, 0).1, 1);
        assert_eq!(insert_items(&names, -1).1, 1);
        assert_eq!(insert_items(&names, 1).1, 3);
        // only the master: just "(none)"
        let (items, selected) = insert_items(&["master".to_string()], 1);
        assert_eq!(items.len(), 1);
        assert_eq!(selected, 3); // the setting is kept even when no item has its id
    }

    #[test]
    fn output_choices_pair_the_names() {
        let names = ["L1".to_string(), "R1".to_string(), "L2".to_string(), "R2".to_string(), "L3".to_string()];
        let (items, selected) = output_items(&names, 1);
        assert_eq!(
            items,
            vec![
                SelectItem { id: 1, text: "(none)".into() },
                SelectItem { id: 2, text: "L1 + R1".into() },
                SelectItem { id: 4, text: "L2 + R2".into() }, // the odd last name is dropped
            ]
        );
        assert_eq!(selected, 3);
        assert_eq!(output_items(&names, -1).1, 1);
        assert_eq!(output_items(&names, 0).1, 2);
        // no names at all
        assert_eq!(output_items(&[], 0), (vec![SelectItem { id: 1, text: "(none)".into() }], 2));
    }
}
