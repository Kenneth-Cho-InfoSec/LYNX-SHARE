//! The audio editor's marker and region commands.
//!
//! Port of the pure parts of `src/ui/AudioEditor.cpp`: `addMarkerAtCursor`, `addRegionFromSelection`,
//! `setLoopFromSelection`, the `markerMenu` item set, `turn into marker` / `Delete`, `cloneRegion` (its name comes
//! from the caller, FL's `copyname`), the region trigger-note walk (`triggerKeyName`, `setTriggerNote`, `assignStep`)
//! and the "Rename all" prompts. The dialogs, menus and painting stay with the host.

use lynx_engine::audio_edit as ae;

/// The items of a marker's menu, in FL's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerCommand {
    Rename,
    SetInfo,
    TriggerNote,
    CloneAsRegion,
    Select,
    ZoomOn,
    SendToNewSampler,
    SetLoop,
    TurnIntoMarker,
    Delete,
}

/// `markerMenu`: the region-only items come between the clone and Delete.
pub fn marker_menu(m: &ae::Marker) -> Vec<MarkerCommand> {
    let mut items = vec![MarkerCommand::Rename, MarkerCommand::SetInfo, MarkerCommand::TriggerNote, MarkerCommand::CloneAsRegion];
    if m.is_region() {
        items.extend([
            MarkerCommand::Select,
            MarkerCommand::ZoomOn,
            MarkerCommand::SendToNewSampler,
            MarkerCommand::SetLoop,
            MarkerCommand::TurnIntoMarker,
        ]);
    }
    items.push(MarkerCommand::Delete);
    items
}

/// `addMarkerAtCursor`: a marker at the selection's start (or the cursor). False on empty audio.
pub fn add_marker_at_cursor(doc: &mut ae::Document, cursor: i64, selection: ae::Range) -> bool {
    if doc.audio.empty() {
        return false;
    }
    let at = if selection.empty() { cursor } else { selection.start };
    ae::add_marker(doc, at, "");
    true
}

/// `addRegionFromSelection`: a region named "Region <n>" (n counts the regions already there). `None` without a
/// selection.
pub fn add_region_from_selection(doc: &mut ae::Document, selection: ae::Range) -> Option<String> {
    if selection.empty() {
        return None;
    }
    let n = doc.markers.iter().filter(|m| m.is_region()).count() + 1;
    let name = format!("Region {n}");
    ae::add_region(doc, selection, &name);
    Some(name)
}

/// `setLoopFromSelection`: the selection as the loop. False without one.
pub fn set_loop_from_selection(doc: &mut ae::Document, selection: ae::Range) -> bool {
    if selection.empty() {
        return false;
    }
    ae::set_loop(doc, selection);
    true
}

/// "Turn into marker": a region's end goes back to its start.
pub fn turn_into_marker(doc: &mut ae::Document, index: usize) -> bool {
    let Some(m) = doc.markers.get_mut(index) else { return false };
    m.end = m.start;
    true
}

/// The marker menu's Delete.
pub fn delete_marker(doc: &mut ae::Document, index: usize) -> bool {
    if index >= doc.markers.len() {
        return false;
    }
    doc.markers.remove(index);
    true
}

/// `cloneRegion`: the copy after `index`, named by `next_name` (FL's `copyname::next`), its trigger note cleared and,
/// for a plain marker cloned "as region", ending at the next marker or the file's end.
pub fn clone_region(doc: &mut ae::Document, index: usize, next_name: impl Fn(&str) -> String) -> bool {
    let Some(m) = doc.markers.get(index) else { return false };
    let mut copy = m.clone();
    if copy.name.is_empty() {
        copy.name = if copy.is_region() { "Region".into() } else { "Marker".into() };
    }
    copy.name = next_name(&copy.name);
    copy.key_num = -1;
    if !copy.is_region() {
        copy.end = doc.audio.frames();
        for other in &doc.markers {
            if other.start > copy.start {
                copy.end = copy.end.min(other.start);
            }
        }
    }
    doc.markers.insert(index + 1, copy);
    true
}

/// FL's trigger-note caption (`triggerKeyName`): the note name with C5 = 60 and the octave appended.
pub fn trigger_key_name(key: i32) -> String {
    crate::edison_view::region_note_name(key)
}

/// What setting a trigger note did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerNoteEdit {
    /// Bad index, or already that key.
    Unchanged,
    /// Set during the "Assign all regions" walk: the walk is one undo step.
    ChangedByWalk,
    /// Set on its own: commit it now.
    Changed,
}

/// `setTriggerNote`: set marker `index`'s key. `walking` is `assignWalk >= 0`.
pub fn set_trigger_note(doc: &mut ae::Document, index: usize, key: i32, walking: bool) -> TriggerNoteEdit {
    let Some(m) = doc.markers.get_mut(index) else { return TriggerNoteEdit::Unchanged };
    if m.key_num == key {
        return TriggerNoteEdit::Unchanged;
    }
    m.key_num = key;
    if walking {
        TriggerNoteEdit::ChangedByWalk
    } else {
        TriggerNoteEdit::Changed
    }
}

/// `assignStep`'s next region: from `from` on, or none when the walk was cancelled (`assignWalk == -2`) or there is
/// no region left.
pub fn next_region(markers: &[ae::Marker], from: i64, cancelled: bool) -> Option<usize> {
    if cancelled {
        return None;
    }
    (from.max(0) as usize..markers.len()).find(|&i| markers[i].is_region())
}

/// `assignStep`'s follow-up after a marker's menu closed: the next index to ask about, or the marker count when the
/// walk was cancelled (which ends it).
pub fn next_assign_index(asked: usize, cancelled: bool, marker_count: usize) -> usize {
    if cancelled {
        marker_count
    } else {
        asked + 1
    }
}

/// One "Rename all" prompt: the marker, the selection it shows (a region's span) and the dialog's title / text.
#[derive(Clone, Debug, PartialEq)]
pub struct RenamePrompt {
    pub index: usize,
    pub selection: ae::Range,
    pub title: String,
    pub name: String,
}

/// `renameAllMarkers`' prompt for `index`; `None` when the round is over (the host commits if anything changed).
pub fn rename_all_prompt(markers: &[ae::Marker], selection: ae::Range, index: usize) -> Option<RenamePrompt> {
    let m = markers.get(index)?;
    Some(RenamePrompt {
        index,
        selection: if m.is_region() { ae::Range::new(m.start, m.end) } else { selection },
        title: format!("Rename ({}/{})", index + 1, markers.len()),
        name: m.name.clone(),
    })
}

/// `renameAllMarkers`' answer: the new name recorded; true when it differs from the old one (so the round commits).
pub fn rename_all_record(doc: &mut ae::Document, index: usize, name: &str) -> bool {
    let Some(m) = doc.markers.get_mut(index) else { return false };
    let differs = m.name != name;
    m.name = name.to_string();
    differs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(frames: usize) -> ae::Document {
        let mut d = ae::Document::new();
        d.audio = ae::Audio { channels: vec![vec![0.0; frames]], sample_rate: 44100.0 };
        d
    }

    fn marker(start: i64, end: i64, name: &str) -> ae::Marker {
        ae::Marker { start, end, name: name.into(), ..ae::Marker::default() }
    }

    #[test]
    fn a_region_has_the_extra_menu_items() {
        let plain = marker_menu(&marker(10, 10, ""));
        assert_eq!(plain, [MarkerCommand::Rename, MarkerCommand::SetInfo, MarkerCommand::TriggerNote, MarkerCommand::CloneAsRegion, MarkerCommand::Delete]);
        let region = marker_menu(&marker(10, 20, ""));
        assert_eq!(
            region,
            [
                MarkerCommand::Rename,
                MarkerCommand::SetInfo,
                MarkerCommand::TriggerNote,
                MarkerCommand::CloneAsRegion,
                MarkerCommand::Select,
                MarkerCommand::ZoomOn,
                MarkerCommand::SendToNewSampler,
                MarkerCommand::SetLoop,
                MarkerCommand::TurnIntoMarker,
                MarkerCommand::Delete
            ]
        );
    }

    #[test]
    fn a_marker_goes_at_the_selection_or_the_cursor() {
        let mut d = doc(1000);
        assert!(add_marker_at_cursor(&mut d, 300, ae::Range::new(100, 200)));
        assert_eq!((d.markers[0].start, d.markers[0].end), (100, 100));
        assert!(add_marker_at_cursor(&mut d, 300, ae::Range::new(0, 0)));
        assert_eq!(d.markers[1].start, 300);
        // held to the file
        assert!(add_marker_at_cursor(&mut d, 9000, ae::Range::new(0, 0)));
        assert_eq!(d.markers[2].start, 1000);
        let mut empty = ae::Document::new();
        assert!(!add_marker_at_cursor(&mut empty, 0, ae::Range::new(0, 0)));
    }

    #[test]
    fn regions_are_numbered_and_need_a_selection() {
        let mut d = doc(1000);
        assert_eq!(add_region_from_selection(&mut d, ae::Range::new(10, 20)), Some("Region 1".into()));
        d.markers.push(marker(50, 60, "named"));
        assert_eq!(add_region_from_selection(&mut d, ae::Range::new(30, 40)), Some("Region 3".into()));
        assert_eq!(add_region_from_selection(&mut d, ae::Range::new(70, 70)), None);
        assert_eq!(d.markers.len(), 3);
    }

    #[test]
    fn the_loop_comes_from_the_selection() {
        let mut d = doc(1000);
        assert!(!set_loop_from_selection(&mut d, ae::Range::new(5, 5)));
        assert!(set_loop_from_selection(&mut d, ae::Range::new(5, 50)));
        assert_eq!((d.loop_start, d.loop_end), (5, 50));
    }

    #[test]
    fn a_region_turns_into_a_marker_or_is_deleted() {
        let mut d = doc(1000);
        d.markers = vec![marker(10, 20, "a"), marker(30, 40, "b")];
        assert!(turn_into_marker(&mut d, 0));
        assert_eq!((d.markers[0].start, d.markers[0].end), (10, 10));
        assert!(!turn_into_marker(&mut d, 9));
        assert!(delete_marker(&mut d, 1));
        assert_eq!(d.markers.len(), 1);
        assert!(!delete_marker(&mut d, 1));
    }

    #[test]
    fn cloning_keeps_the_span_and_clears_the_key() {
        let mut d = doc(500);
        d.markers = vec![marker(10, 20, "A"), marker(100, 100, "B"), marker(300, 300, "C")];
        d.markers[0].key_num = 36;
        assert!(clone_region(&mut d, 0, |n| format!("{n} #2")));
        assert_eq!(d.markers.len(), 4);
        assert_eq!(d.markers[1].name, "A #2");
        assert_eq!((d.markers[1].start, d.markers[1].end, d.markers[1].key_num), (10, 20, -1));
        // a marker cloned as a region runs to the next marker
        assert!(clone_region(&mut d, 2, |n| format!("{n} #2")));
        assert_eq!(d.markers[3].name, "B #2");
        assert_eq!((d.markers[3].start, d.markers[3].end), (100, 300));
        // the last one runs to the file's end
        assert!(clone_region(&mut d, 4, |n| format!("{n} #2")));
        assert_eq!(d.markers[5].end, 500);
        // the unnamed default
        d.markers.push(marker(10, 10, ""));
        let last = d.markers.len() - 1;
        clone_region(&mut d, last, |n| format!("{n} #2"));
        assert_eq!(d.markers.last().unwrap().name, "Marker #2");
        assert!(!clone_region(&mut d, 99, |n| n.to_string()));
    }

    #[test]
    fn trigger_note_names_and_edits() {
        assert_eq!(trigger_key_name(60), "C5");
        assert_eq!(trigger_key_name(61), "C#5");
        assert_eq!(trigger_key_name(0), "C0");
        assert_eq!(trigger_key_name(127), "G10");
        let mut d = doc(100);
        d.markers = vec![marker(0, 10, "a")];
        assert_eq!(set_trigger_note(&mut d, 0, 60, false), TriggerNoteEdit::Changed);
        assert_eq!(d.markers[0].key_num, 60);
        assert_eq!(set_trigger_note(&mut d, 0, 60, true), TriggerNoteEdit::Unchanged);
        assert_eq!(set_trigger_note(&mut d, 0, 61, true), TriggerNoteEdit::ChangedByWalk);
        assert_eq!(set_trigger_note(&mut d, 9, 61, false), TriggerNoteEdit::Unchanged);
    }

    #[test]
    fn the_assign_walk_visits_each_region() {
        let markers = [marker(0, 1, ""), marker(2, 3, ""), marker(4, 4, ""), marker(5, 6, "")];
        assert_eq!(next_region(&markers, 0, false), Some(0));
        assert_eq!(next_region(&markers, 1, false), Some(1));
        assert_eq!(next_region(&markers, 2, false), Some(3));
        assert_eq!(next_region(&markers, 4, false), None);
        assert_eq!(next_region(&markers, -5, false), Some(0));
        assert_eq!(next_region(&markers, 0, true), None, "Cancel all");
        assert_eq!(next_assign_index(2, false, 4), 3);
        assert_eq!(next_assign_index(2, true, 4), 4);
    }

    #[test]
    fn rename_all_prompts_regions_with_their_span() {
        let markers = [marker(0, 10, "a"), marker(20, 20, "b")];
        let sel = ae::Range::new(50, 60);
        let p = rename_all_prompt(&markers, sel, 0).unwrap();
        assert_eq!((p.index, p.selection, p.name), (0, ae::Range::new(0, 10), "a".to_string()));
        assert_eq!(p.title, "Rename (1/2)");
        // a plain marker keeps the selection
        assert_eq!(rename_all_prompt(&markers, sel, 1).unwrap().selection, sel);
        assert_eq!(rename_all_prompt(&markers, sel, 2), None);
        let mut d = doc(100);
        d.markers = vec![marker(0, 10, "a")];
        assert!(!rename_all_record(&mut d, 0, "a"));
        assert!(rename_all_record(&mut d, 0, "new"));
        assert_eq!(d.markers[0].name, "new");
        assert!(!rename_all_record(&mut d, 9, "x"));
    }
}
