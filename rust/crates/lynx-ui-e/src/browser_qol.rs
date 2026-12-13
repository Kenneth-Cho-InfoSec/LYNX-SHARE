//! The remaining halves of `src/ui/BrowserQol190qi.inc` (and the suggestion logic of
//! `BrowserQol190qiParts.inc`) as data: the MIDI preview player's timer decisions, the search
//! ghost's text and placement, the search box's Tab acceptance, the completion suggestion, and the
//! file-types panel's toggle logic and layout. The timer, the text editor, the widgets and the
//! engine stay the host's; the notes schedule is `midi_preview`, the tag completion is
//! `browser_tags::complete_query`.

use std::collections::BTreeSet;

use crate::browser_tags::{complete_query, tag_parent};
use crate::browser_tags_live::RectI;

// --- the MIDI preview player ---------------------------------------------------------------------

/// The MIDI preview's longest part unless "Full sample preview" is on (the whole file, 600 s).
pub const MIDI_PREVIEW_MAX_SECONDS: f64 = 30.0;
pub const MIDI_PREVIEW_FULL_SECONDS: f64 = 600.0;
/// The timer period: a note waits at most a few ms for its time.
pub const MIDI_PREVIEW_TIMER_MS: i32 = 4;

/// The BPM the preview plays at: the project's, but at least 10.
pub fn midi_preview_bpm(project_bpm: f64) -> f64 {
    project_bpm.max(10.0)
}

/// What `start` reports when the file has no notes (its own error if the loader gave one).
pub fn midi_preview_start_error(has_notes: bool, error: &str) -> Option<String> {
    if has_notes {
        None
    } else if error.is_empty() {
        Some("This MIDI file has no notes.".to_string())
    } else {
        Some(error.to_string())
    }
}

/// 0..1 of the preview's length while it plays, 0 when it doesn't.
pub fn midi_preview_progress(playing: bool, elapsed_ms: f64, length_ms: f64) -> f64 {
    if !playing || length_ms <= 0.0 {
        0.0
    } else {
        (elapsed_ms / length_ms).clamp(1.0e-6, 1.0)
    }
}

/// The timer stops the preview when the transport starts (or its channel goes away).
pub fn midi_preview_should_stop(transport_started: bool, channel: i32, channel_count: i32) -> bool {
    transport_started || channel >= channel_count
}

/// Is this file a MIDI file (`isMidiFile190qi`)?
pub fn is_midi_file(file_name: &str) -> bool {
    match file_name.rfind('.') {
        Some(dot) => {
            let e = &file_name[dot + 1..];
            e.eq_ignore_ascii_case("mid") || e.eq_ignore_ascii_case("midi")
        }
        None => false,
    }
}

// --- the search ghost and the box's Tab ----------------------------------------------------------

pub const SEARCH_GHOST_SUFFIX: &str = "  Tab";

/// What the ghost draws after the typed text.
pub fn ghost_text(rest: &str) -> String {
    format!("{rest}{SEARCH_GHOST_SUFFIX}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GhostPlacement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Where the ghost's text starts: at the editor's indents when nothing is typed, else right after
/// the typed text, clipped to the component's width minus 2.
pub fn ghost_placement(
    typed_empty: bool,
    left_indent: i32,
    top_indent: i32,
    font_height: i32,
    text_right: i32,
    text_y: i32,
    text_height: i32,
    component_width: i32,
) -> GhostPlacement {
    let (x, y, height) = if typed_empty {
        (left_indent, top_indent, font_height)
    } else {
        (text_right, text_y, text_height.max(1))
    };
    GhostPlacement { x, y, width: (component_width - x - 2).max(0), height }
}

/// The search box's Tab takes the completion: Tab, no modifier held, and there is one to take.
pub fn search_tab_accepts(is_tab: bool, any_modifier_down: bool, accept: bool) -> bool {
    is_tab && !any_modifier_down && accept
}

// --- the completion suggestion (BrowserQol190qiParts.inc) ----------------------------------------

/// The tag names a completion may offer: every tag plus the groups its children's names imply
/// ("Drums" of "Drums/Kick"), in first-seen order.
pub fn suggestion_tags(all_tag_names: &[String]) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for name in all_tag_names {
        if !tags.iter().any(|t| t == name) {
            tags.push(name.clone());
        }
        let mut parent = tag_parent(name);
        while !parent.is_empty() {
            if !tags.iter().any(|t| t == &parent) {
                tags.push(parent.clone());
            }
            parent = tag_parent(&parent);
        }
    }
    tags
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Suggestion {
    /// The greyed rest after the typed text ("" = nothing showing).
    pub rest: String,
    /// The whole completed query Tab would put in the box (with its own spelling).
    pub suggestion: String,
}

/// The last word's completion, only while the caret is at the end of what is typed (the caller
/// folds focus / forced / similar-file state into `caret_ready`).
pub fn search_suggestion(
    text: &str,
    caret_ready: bool,
    tab_completes: bool,
    tag_names: &[String],
    names: &[String],
) -> Suggestion {
    if !tab_completes || text.is_empty() || !caret_ready {
        return Suggestion::default();
    }
    let done = complete_query(text, &suggestion_tags(tag_names), names);
    if done.len() > text.len() {
        Suggestion { rest: done[text.len()..].to_string(), suggestion: done }
    } else {
        Suggestion::default()
    }
}

/// Tab gives the candidate's own spelling, when it still extends what is typed (case ignored).
pub fn accept_suggestion(suggestion: &str, text: &str) -> bool {
    !suggestion.is_empty()
        && suggestion.len() >= text.len()
        && suggestion.get(..text.len()).is_some_and(|head| {
            head.chars().zip(text.chars()).all(|(a, b)| a.eq_ignore_ascii_case(&b))
        })
}

// --- the file types panel ------------------------------------------------------------------------

pub const FILE_TYPES_SIZE: (i32, i32) = (470, 360);
pub const FILE_TYPES_PER_ROW: i32 = 5;
pub const FILE_TYPES_TICK_W: i32 = 84;
pub const FILE_TYPES_TICK_H: i32 = 22;

/// The window's title and id (the Sample browser has its own of both).
pub fn file_types_window(sample_browser: bool) -> (&'static str, &'static str) {
    if sample_browser {
        ("Sample browser file types", "sample-browser-types")
    } else {
        ("Browser file types", "browser-types")
    }
}

/// Is this extension ticked? (None chosen = every type.)
pub fn type_is_chosen(chosen: &BTreeSet<String>, extension: &str) -> bool {
    chosen.is_empty() || chosen.contains(extension)
}

/// The "All types" button: enabled exactly when a filter is on.
pub fn all_types_enabled(chosen: &BTreeSet<String>) -> bool {
    !chosen.is_empty()
}

/// One tick in the panel: the chosen set after toggling `extension` (`every` = all extensions;
/// all ticked again clears the filter, and the last tick cannot be unticked).
pub fn toggle_file_type(
    current: &BTreeSet<String>,
    every: &BTreeSet<String>,
    extension: &str,
) -> BTreeSet<String> {
    let mut chosen = if current.is_empty() { every.clone() } else { current.clone() };
    if chosen.contains(extension) {
        chosen.remove(extension);
    } else {
        chosen.insert(extension.to_string());
    }
    if chosen == *every {
        chosen.clear(); // (all ticked: no filter)
    }
    if chosen.is_empty() && current.len() == 1 {
        chosen = current.clone(); // (the last one unticked: keep it, an empty list helps no one)
    }
    chosen
}

#[derive(Clone, Debug)]
pub struct FileTypesLayout {
    pub note: RectI,
    pub all_button: RectI,
    pub close: RectI,
    pub titles: Vec<RectI>,
    pub ticks: Vec<Vec<RectI>>,
}

fn remove_from_top(area: &mut RectI, amount: i32) -> RectI {
    let h = amount.clamp(0, area.height);
    let r = RectI::new(area.x, area.y, area.width, h);
    area.y += h;
    area.height -= h;
    r
}

fn remove_from_bottom(area: &mut RectI, amount: i32) -> RectI {
    let h = amount.clamp(0, area.height);
    let r = RectI::new(area.x, area.y + area.height - h, area.width, h);
    area.height -= h;
    r
}

fn remove_from_right(area: &mut RectI, amount: i32) -> RectI {
    let w = amount.clamp(0, area.width);
    let r = RectI::new(area.x + area.width - w, area.y, w, area.height);
    area.width -= w;
    r
}

/// The panel's boxes at `width` x `height` (its `resized`): note on top, buttons at the bottom,
/// then per group a title and its ticks five to a row.
pub fn file_types_layout(width: i32, height: i32, group_tick_counts: &[usize]) -> FileTypesLayout {
    let mut area = RectI::new(14, 12, (width - 28).max(0), (height - 24).max(0));
    let note = remove_from_top(&mut area, 34);
    let mut bottom = remove_from_bottom(&mut area, 28);
    let close = remove_from_right(&mut bottom, 90);
    remove_from_right(&mut bottom, 8);
    let all_button = remove_from_right(&mut bottom, 110);
    remove_from_bottom(&mut area, 8);
    let mut titles = Vec::new();
    let mut ticks = Vec::new();
    for &count in group_tick_counts {
        titles.push(remove_from_top(&mut area, 20));
        let mut row = Vec::new();
        for i in 0..count {
            let i = i as i32;
            if i % FILE_TYPES_PER_ROW == 0 && i > 0 {
                remove_from_top(&mut area, 22);
            }
            row.push(RectI::new(
                area.x + i % FILE_TYPES_PER_ROW * FILE_TYPES_TICK_W,
                area.y,
                FILE_TYPES_TICK_W - 4,
                FILE_TYPES_TICK_H,
            ));
        }
        remove_from_top(&mut area, 26);
        ticks.push(row);
    }
    FileTypesLayout { note, all_button, close, titles, ticks }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn midi_preview_player_decisions() {
        assert_eq!(midi_preview_bpm(120.0), 120.0);
        assert_eq!(midi_preview_bpm(5.0), 10.0);
        assert_eq!(midi_preview_start_error(false, ""), Some("This MIDI file has no notes.".into()));
        assert_eq!(midi_preview_start_error(false, "bad file"), Some("bad file".into()));
        assert_eq!(midi_preview_start_error(true, ""), None);
        assert_eq!(midi_preview_progress(false, 500.0, 1000.0), 0.0);
        assert_eq!(midi_preview_progress(true, 500.0, 0.0), 0.0);
        assert_eq!(midi_preview_progress(true, 0.0, 1000.0), 1.0e-6);
        assert_eq!(midi_preview_progress(true, 250.0, 1000.0), 0.25);
        assert_eq!(midi_preview_progress(true, 5000.0, 1000.0), 1.0);
        assert!(midi_preview_should_stop(true, 0, 8));
        assert!(midi_preview_should_stop(false, 8, 8));
        assert!(!midi_preview_should_stop(false, 3, 8));
        assert_eq!((MIDI_PREVIEW_MAX_SECONDS, MIDI_PREVIEW_FULL_SECONDS, MIDI_PREVIEW_TIMER_MS), (30.0, 600.0, 4));
        assert!(is_midi_file("a.MID") && is_midi_file("a.midi") && !is_midi_file("a.wav") && !is_midi_file("mid"));
    }

    #[test]
    fn search_ghost_and_tab() {
        assert_eq!(ghost_text("ums"), "ums  Tab");
        assert_eq!(
            ghost_placement(true, 8, 3, 20, 999, 999, 999, 200),
            GhostPlacement { x: 8, y: 3, width: 190, height: 20 }
        );
        assert_eq!(
            ghost_placement(false, 8, 3, 20, 120, 5, 0, 200),
            GhostPlacement { x: 120, y: 5, width: 78, height: 1 }
        );
        assert_eq!(ghost_placement(false, 0, 0, 0, 500, 0, 10, 200).width, 0);
        assert!(search_tab_accepts(true, false, true));
        assert!(!search_tab_accepts(true, true, true));
        assert!(!search_tab_accepts(false, false, true));
        assert!(!search_tab_accepts(true, false, false));
    }

    #[test]
    fn search_suggestion_rest_and_accept() {
        let tags = vec!["808".to_string(), "Drums/Kick".to_string()];
        assert_eq!(suggestion_tags(&tags), ["808", "Drums/Kick", "Drums"]);
        let s = search_suggestion("#dr", true, true, &tags, &[]);
        assert_eq!((s.rest.as_str(), s.suggestion.as_str()), ("ums", "#Drums"));
        assert_eq!(search_suggestion("#DR", true, true, &tags, &[]).suggestion, "#Drums");
        assert_eq!(search_suggestion("#dr", false, true, &tags, &[]), Suggestion::default());
        assert_eq!(search_suggestion("#dr", true, false, &tags, &[]), Suggestion::default());
        assert_eq!(search_suggestion("", true, true, &tags, &[]), Suggestion::default());
        assert_eq!(search_suggestion("zz", true, true, &tags, &[]), Suggestion::default());
        assert!(accept_suggestion("#Drums", "#dr"));
        assert!(accept_suggestion("#Drums", "#DRUMS"));
        assert!(!accept_suggestion("#Drums", "dr"));
        assert!(!accept_suggestion("", ""));
    }

    #[test]
    fn file_types_toggle_keeps_the_last_tick() {
        let every = set(&["wav", "mid"]);
        // all ticked (empty = no filter): unticking one leaves just the other
        assert_eq!(toggle_file_type(&BTreeSet::new(), &every, "wav"), set(&["mid"]));
        // ticking the last missing one turns the filter off again
        assert_eq!(toggle_file_type(&set(&["mid"]), &every, "wav"), BTreeSet::new());
        // the last tick cannot be unticked
        assert_eq!(toggle_file_type(&set(&["mid"]), &every, "mid"), set(&["mid"]));
        assert!(type_is_chosen(&BTreeSet::new(), "wav") && !type_is_chosen(&set(&["mid"]), "wav"));
        assert!(!all_types_enabled(&BTreeSet::new()) && all_types_enabled(&set(&["mid"])));
        assert_eq!(file_types_window(true), ("Sample browser file types", "sample-browser-types"));
        assert_eq!(file_types_window(false), ("Browser file types", "browser-types"));
    }

    #[test]
    fn file_types_panel_layout() {
        let layout = file_types_layout(470, 360, &[2, 7]);
        assert_eq!(layout.note, RectI::new(14, 12, 442, 34));
        assert_eq!(layout.close, RectI::new(366, 320, 90, 28));
        assert_eq!(layout.all_button, RectI::new(248, 320, 110, 28));
        assert_eq!(layout.titles[0], RectI::new(14, 46, 442, 20));
        assert_eq!(layout.ticks[0], [RectI::new(14, 66, 80, 22), RectI::new(98, 66, 80, 22)]);
        // group 2 begins 26 px below group 1's row; its 6th tick wraps a row down
        assert_eq!(layout.titles[1], RectI::new(14, 92, 442, 20));
        assert_eq!(layout.ticks[1][4], RectI::new(14 + 4 * 84, 112, 80, 22));
        assert_eq!(layout.ticks[1][5], RectI::new(14, 134, 80, 22));
        assert_eq!(layout.ticks[1][6], RectI::new(98, 134, 80, 22));
    }
}
