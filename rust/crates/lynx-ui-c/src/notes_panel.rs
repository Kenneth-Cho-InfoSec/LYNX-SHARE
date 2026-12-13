//! Port of `src/core/ItemNotes.h` and `src/ui/NotesPanel.cpp`: the Notes window's texts (project / track / mixer insert
//! / marker / clip), the target from the selection, the pinning and the 5 Hz follow, and the type-commit state machine
//! (a pause, a focus loss or a target change writes the text into the Song). The text editor and labels are host glue.

use crate::render::{Paint, Rect};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::Song;
use lynx_platform::lyrics_panel::bar_beat_of;

// --- item notes (core/ItemNotes.h) ------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Project,
    Track,
    Insert,
    Marker,
    Clip,
}

pub const KIND_COUNT: usize = 5;
pub const ALL_KINDS: [Kind; KIND_COUNT] = [Kind::Project, Kind::Track, Kind::Insert, Kind::Marker, Kind::Clip];

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Track => "track",
            Kind::Insert => "insert",
            Kind::Marker => "marker",
            Kind::Clip => "clip",
            Kind::Project => "project",
        }
    }

    pub fn from_id(id: &str) -> Kind {
        ALL_KINDS.into_iter().find(|k| k.id() == id).unwrap_or(Kind::Project)
    }

    /// The mode drop-down's name.
    pub fn mode_name(self) -> &'static str {
        match self {
            Kind::Project => "Project",
            Kind::Track => "Track",
            Kind::Insert => "Mixer insert",
            Kind::Marker => "Marker",
            Kind::Clip => "Clip",
        }
    }
}

/// What the window edits: the kind and the item's index (`-1` = none of that kind is selected).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    pub index: i32,
}

/// The marker the notes of a playhead at `tick` belong to: the last Playlist marker at or before it.
pub fn marker_at(song: &Song, tick: i64) -> i32 {
    let mut found = -1;
    for (i, m) in song.markers_ref().iter().enumerate() {
        if m.tick > tick {
            break;
        }
        if !m.is_signature() {
            found = i as i32;
        }
    }
    found
}

pub fn valid(song: &Song, t: Target) -> bool {
    let i = t.index;
    match t.kind {
        Kind::Project => true,
        Kind::Track => i >= 0 && (i as usize) < song.playlist_tracks.len(),
        Kind::Insert => i >= 0 && (i as usize) < song.mixer.size(),
        Kind::Marker => {
            i >= 0 && (i as usize) < song.markers_ref().len() && !song.markers_ref()[i as usize].is_signature()
        }
        Kind::Clip => i >= 0 && (i as usize) < song.playlist.size(),
    }
}

pub fn clip_note<'a>(song: &'a Song, c: &Clip) -> &'a str {
    let n = c.note as usize;
    if c.note > 0 && n <= song.clip_notes.len() {
        &song.clip_notes[n - 1]
    } else {
        ""
    }
}

pub fn get(song: &Song, t: Target) -> String {
    if !valid(song, t) {
        return String::new();
    }
    let i = t.index as usize;
    match t.kind {
        Kind::Project => song.info.comments.clone(),
        Kind::Track => song.playlist_tracks[i].notes.clone(),
        Kind::Insert => song.mixer[i].notes.clone(),
        Kind::Marker => song.markers_ref()[i].notes.clone(),
        Kind::Clip => clip_note(song, &song.playlist[i]).to_string(),
    }
}

/// Every clip list of the song, read only (the Playlist, the stored arrangements, the clip grid, the track versions).
fn each_clip_list(song: &Song, mut f: impl FnMut(&[Clip])) {
    f(song.playlist.as_slice());
    for i in 0..song.arrangements.len() {
        if i as i32 != song.current_arrangement {
            f(song.arrangements[i].clips.as_slice());
        }
    }
    if let Some(grid) = &song.clip_grid {
        f(&grid.clips);
    }
    for t in &song.playlist_tracks {
        for (v, version) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                f(&version.clips);
            }
        }
    }
}

/// How many clips use entry `note` (1-based).
pub fn uses(song: &Song, note: u16) -> i32 {
    let mut n = 0;
    each_clip_list(song, |clips| n += clips.iter().filter(|c| c.note == note).count() as i32);
    n
}

/// Drops the entries no clip uses and numbers the rest again.
pub fn compact(song: &mut Song) {
    let mut remap = vec![0u16; song.clip_notes.len() + 1];
    let mut kept: Vec<String> = Vec::new();
    let original = song.clip_notes.clone();
    fn visit(clips: &mut [Clip], original: &[String], remap: &mut [u16], kept: &mut Vec<String>) {
        for c in clips.iter_mut() {
            let n = c.note as usize;
            if c.note == 0 || n > original.len() || original[n - 1].is_empty() {
                c.note = 0;
                continue;
            }
            if remap[n] == 0 {
                kept.push(original[n - 1].clone());
                remap[n] = kept.len() as u16;
            }
            c.note = remap[n];
        }
    }
    let any_note = |clips: &[Clip]| clips.iter().any(|c| c.note != 0);
    let mut remap = std::mem::take(&mut remap);
    let mut kept = std::mem::take(&mut kept);
    if any_note(song.playlist.as_slice()) {
        visit(song.playlist.edit(), &original, &mut remap, &mut kept);
    }
    for i in 0..song.arrangements.len() {
        if i as i32 != song.current_arrangement && any_note(song.arrangements[i].clips.as_slice()) {
            visit(song.arrangements[i].clips.edit(), &original, &mut remap, &mut kept);
        }
    }
    if let Some(grid) = &mut song.clip_grid {
        if any_note(&grid.clips) {
            visit(&mut grid.clips, &original, &mut remap, &mut kept);
        }
    }
    for t in &mut song.playlist_tracks {
        for v in 0..t.versions.len() {
            if v as i32 != t.active_version && any_note(t.versions[v].clips.as_slice()) {
                visit(&mut t.versions[v].clips, &original, &mut remap, &mut kept);
            }
        }
    }
    song.clip_notes = kept;
}

/// Sets clip `index`'s text: an entry only this clip uses is changed in place; a shared one gives the clip its own;
/// an empty text takes the clip's note away.
pub fn set_clip_note(song: &mut Song, index: i32, text: &str) {
    if index < 0 || index as usize >= song.playlist.size() {
        return;
    }
    let i = index as usize;
    let current = song.playlist[i].note;
    let own = current > 0 && (current as usize) <= song.clip_notes.len() && uses(song, current) == 1;
    if text.is_empty() {
        song.playlist.edit()[i].note = 0;
        if own {
            song.clip_notes[current as usize - 1].clear();
        }
        return;
    }
    if own {
        song.clip_notes[current as usize - 1] = text.into();
        return;
    }
    if song.clip_notes.len() >= 0xffff {
        compact(song);
    }
    if song.clip_notes.len() >= 0xffff {
        return; // 65535 different clip notes in use: no room for one more
    }
    song.clip_notes.push(text.into());
    song.playlist.edit()[i].note = song.clip_notes.len() as u16;
}

pub fn set(song: &mut Song, t: Target, text: &str) {
    if !valid(song, t) {
        return;
    }
    let i = t.index as usize;
    match t.kind {
        Kind::Project => song.info.comments = text.into(),
        Kind::Track => song.playlist_tracks[i].notes = text.into(),
        Kind::Insert => song.mixer.edit()[i].notes = text.into(),
        Kind::Marker => song.markers()[i].notes = text.into(),
        Kind::Clip => set_clip_note(song, t.index, text),
    }
}

/// Whether the project holds a per-item note.
pub fn any_item_note(song: &Song) -> bool {
    let mut clips = false;
    each_clip_list(song, |list| clips = clips || list.iter().any(|c| !clip_note(song, c).is_empty()));
    clips
        || song.playlist_tracks.iter().any(|t| !t.notes.is_empty())
        || song.mixer.iter().any(|t| !t.notes.is_empty())
        || song.arrangements.iter().any(|a| a.markers.iter().any(|m| !m.notes.is_empty()))
}

// --- the panel (ui/NotesPanel.cpp) -------------------------------------------------------------------------------------

pub const PANEL_WIDTH: i32 = 340;
pub const COMMIT_AFTER_MS: f64 = 700.0;
pub const DEFAULT_MODE: Kind = Kind::Track;

/// What the panel asks the main window for (the C++ `Hooks`).
pub trait Hooks {
    fn selected_track(&self) -> i32 {
        -1
    }
    fn selected_insert(&self) -> i32 {
        -1
    }
    /// the first selected Playlist clip (-1 none) and how many are selected
    fn selected_clip(&self) -> (i32, i32) {
        (-1, 0)
    }
    fn playhead_ticks(&self) -> f64 {
        0.0
    }
    fn close(&self) {}
    fn toggle_floating(&self) {}
    fn options_changed(&self) {}
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PanelLayout {
    pub title: Rect,
    pub close: Rect,
    pub float_button: Rect,
    pub mode_box: Rect,
    pub target_label: Rect,
    pub editor: Rect,
    pub footer: Rect,
}

#[derive(Clone, Debug)]
pub struct NotesPanel {
    pub mode: Kind,
    pub target: Target,
    pub edited_target: Target,
    /// "Notes..." on an item: that item until the selection changes
    pub pinned: i32,
    /// the selection when it was pinned
    pub pinned_from: i32,
    pub clip_count: i32,
    /// what the hint and the editor's empty text were last set for
    pub shown_kind: i32,
    pub shown_valid: bool,
    pub edited_at_ms: f64,
    /// what the editor was last given from the project (or last wrote to it)
    pub shown_text: String,
    pub dirty: bool,
    pub updating: bool,
    pub floating: bool,
    /// the editor's text
    pub editor_text: String,
    pub target_label: String,
    pub hint: String,
    pub empty_text: String,
    pub read_only: bool,
    pub layout: PanelLayout,
}

pub fn normalised(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

impl NotesPanel {
    pub fn new(mode: Kind) -> Self {
        Self {
            mode,
            target: Target { kind: mode, index: -1 },
            edited_target: Target::default(),
            pinned: -1,
            pinned_from: -2,
            clip_count: 0,
            shown_kind: -1,
            shown_valid: false,
            edited_at_ms: 0.0,
            shown_text: String::new(),
            dirty: false,
            updating: false,
            floating: false,
            editor_text: String::new(),
            target_label: String::new(),
            hint: String::new(),
            empty_text: String::new(),
            read_only: true,
            layout: PanelLayout::default(),
        }
    }

    pub fn text_for_snapshot(&self) -> String {
        normalised(&self.editor_text)
    }

    pub fn set_floating(&mut self, floating: bool) {
        self.floating = floating;
    }

    pub fn float_button_text(&self) -> &'static str {
        if self.floating {
            "Dock"
        } else {
            "Float"
        }
    }

    /// `setMode`: a pinned index holds until the selection moves on.
    pub fn set_mode(&mut self, kind: Kind, pinned_index: i32, song: &mut Song, hooks: &dyn Hooks) -> bool {
        let committed = self.commit(song, 0.0);
        self.mode = kind;
        self.pinned = -1;
        self.pinned_from = -2;
        if pinned_index >= 0 {
            self.pinned_from = self.target_from_selection(song, hooks).index;
            self.pinned = pinned_index;
        }
        self.follow(song, hooks) || committed
    }

    pub fn target_from_selection(&self, song: &Song, hooks: &dyn Hooks) -> Target {
        let mut t = Target { kind: self.mode, index: -1 };
        match self.mode {
            Kind::Project => t.index = 0,
            Kind::Track => t.index = hooks.selected_track(),
            Kind::Insert => t.index = hooks.selected_insert(),
            Kind::Marker => t.index = marker_at(song, hooks.playhead_ticks() as i64),
            Kind::Clip => t.index = hooks.selected_clip().0,
        }
        t
    }

    /// `follow`: the target of the mode from the selection, honouring the pin.
    pub fn follow(&mut self, song: &mut Song, hooks: &dyn Hooks) -> bool {
        let mut t = self.target_from_selection(song, hooks);
        if self.mode == Kind::Clip {
            self.clip_count = hooks.selected_clip().1;
        }
        if self.pinned >= 0 {
            if t.index == self.pinned_from {
                t.index = self.pinned;
            } else {
                self.pinned = -1; // the selection moved on: the window follows it again
            }
        }
        if !valid(song, t) {
            t.index = -1;
        }
        self.show(song, t)
    }

    /// `show`: keeps what is being typed, commits on a target change, then fills the editor from the project.
    pub fn show(&mut self, song: &mut Song, t: Target) -> bool {
        if !self.dirty && !self.updating && normalised(&self.editor_text) != self.shown_text {
            self.text_edited(0.0); // typed, with the change message still on its way: never overwrite it
        }
        if t != self.target {
            self.commit(song, 0.0); // what was typed belongs to the item it was typed for
        }
        let changed = t != self.target;
        self.target = t;
        let has = valid(song, self.target);
        if !self.dirty {
            let want = if has { get(song, self.target) } else { String::new() };
            if want != normalised(&self.editor_text) {
                self.updating = true;
                self.editor_text = want.clone();
                self.updating = false;
            }
            self.shown_text = want;
        }
        self.target_label = self.describe(song, self.target);
        if !changed && self.shown_kind == self.mode as i32 && self.shown_valid == has {
            return false; // the 5 Hz check: nothing else to do
        }
        self.shown_kind = self.mode as i32;
        self.shown_valid = has;
        self.read_only = !has;
        let (empty, hint) = match self.mode {
            Kind::Project => ("Write notes about the project here.", "The same text as Lyrics and Project info › Comments (FL Studio's Comments in .flp)."),
            Kind::Track => (
                if has { "Write notes about this track here." } else { "Select a Playlist track." },
                "Follows the selected Playlist track. Saved with the project.",
            ),
            Kind::Insert => (
                if has { "Write notes about this insert here." } else { "Select a Mixer insert." },
                "Follows the selected Mixer insert. Saved with the project.",
            ),
            Kind::Marker => (
                if has { "Write notes about this part of the song here." } else { "No marker at or before the playhead." },
                "The last Playlist marker at or before the playhead. Saved with the project.",
            ),
            Kind::Clip => (
                if has { "Write notes about this clip here." } else { "Select a clip in the Playlist." },
                "Follows the selected Playlist clip. Saved with the project.",
            ),
        };
        self.empty_text = empty.into();
        self.hint = hint.into();
        true
    }

    pub fn describe(&self, song: &Song, t: Target) -> String {
        if !valid(song, t) {
            return match t.kind {
                Kind::Track => "No track selected".into(),
                Kind::Insert => "No insert selected".into(),
                Kind::Marker => "No marker".into(),
                Kind::Clip => "No clip selected".into(),
                Kind::Project => String::new(),
            };
        }
        let i = t.index as usize;
        match t.kind {
            Kind::Project => if song.info.title.is_empty() { "This project".into() } else { song.info.title.clone() },
            Kind::Track => {
                let name = &song.playlist_tracks[i].name;
                if name.is_empty() {
                    format!("Track {}", t.index + 1)
                } else {
                    format!("{name} (track {})", t.index + 1)
                }
            }
            Kind::Insert => {
                if t.index == 0 {
                    return "Master".into();
                }
                let name = &song.mixer[i].name;
                if name.is_empty() {
                    format!("Insert {}", t.index)
                } else {
                    format!("Insert {}: {name}", t.index)
                }
            }
            Kind::Marker => {
                let m = &song.markers_ref()[i];
                let bar = bar_beat_of(song, m.tick).0;
                if m.name.is_empty() {
                    format!("Marker at bar {bar}")
                } else {
                    format!("{} (bar {bar})", m.name)
                }
            }
            Kind::Clip => {
                let c = &song.playlist[i];
                let at = |index: i32| usize::try_from(index).ok();
                let name = match c.kind {
                    ClipKind::Pattern => at(c.pattern).and_then(|i| song.patterns.get(i)).map_or("", |p| p.name.as_str()),
                    ClipKind::Audio => at(c.channel).and_then(|i| song.channels.get(i)).map_or("", |ch| ch.name.as_str()),
                    ClipKind::Automation => at(c.automation).and_then(|i| song.automations.get(i)).map_or("", |a| a.name.as_str()),
                };
                let bar = bar_beat_of(song, c.start).0;
                let mut text = if name.is_empty() { format!("Clip at bar {bar}") } else { format!("{name} at bar {bar}") };
                if self.clip_count > 1 && self.pinned < 0 {
                    text.push_str(&format!("  (1 of {} selected)", self.clip_count));
                }
                text
            }
        }
    }

    pub fn refresh(&mut self, song: &mut Song, hooks: &dyn Hooks) -> bool {
        self.follow(song, hooks)
    }

    /// The editor's text changed: remember what is being edited and when.
    pub fn text_edited(&mut self, now_ms: f64) {
        if self.updating {
            return;
        }
        if !self.dirty {
            self.edited_target = self.target;
        }
        self.dirty = true;
        self.edited_at_ms = now_ms;
    }

    /// Writes what was typed into the project (one undo step). Returns whether the song changed.
    pub fn commit(&mut self, song: &mut Song, _now_ms: f64) -> bool {
        if !self.dirty {
            return false;
        }
        self.dirty = false;
        self.shown_text = normalised(&self.editor_text);
        let t = self.edited_target;
        if valid(song, t) && self.shown_text != get(song, t) {
            set(song, t, &self.shown_text);
            return true;
        }
        false
    }

    /// The 5 Hz check: commits after a pause (or a longer one while typing in bursts), then follows the selection.
    pub fn tick(&mut self, song: &mut Song, hooks: &dyn Hooks, now_ms: f64, editor_focused: bool) -> bool {
        let quiet = now_ms - self.edited_at_ms;
        let mut changed = false;
        if self.dirty && quiet > COMMIT_AFTER_MS && !editor_focused {
            changed = self.commit(song, now_ms);
        } else if self.dirty && quiet > COMMIT_AFTER_MS * 3.0 {
            changed = self.commit(song, now_ms);
        }
        self.follow(song, hooks) || changed
    }

    /// The panel leaving its parent commits too.
    pub fn closing(&mut self, song: &mut Song) -> bool {
        self.commit(song, 0.0)
    }

    pub fn resize(&mut self, width: i32, height: i32) -> PanelLayout {
        let mut r = Rect::new(0, 0, width, height).reduced(12, 10);
        let mut head = r.remove_from_top(28);
        self.layout.title = head.remove_from_left((head.w - 140).max(0));
        self.layout.float_button = head.remove_from_right(70);
        head.remove_from_right(4);
        self.layout.close = head.remove_from_right(28);
        r.remove_from_top(6);
        self.layout.mode_box = r.remove_from_top(26);
        r.remove_from_top(6);
        self.layout.target_label = r.remove_from_top(22);
        r.remove_from_top(6);
        self.layout.footer = r.remove_from_bottom(40);
        r.remove_from_bottom(8);
        self.layout.editor = r;
        self.layout
    }

    pub fn paint(&self, p: &mut impl Paint, bg2: u32, border: u32) {
        p.fill_rect(Rect::new(0, 0, 100, 100), bg2);
        p.fill_rect(Rect::new(0, 0, 1, 100), border);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::marker::Marker;
    use lynx_core::song::playlist::PlaylistTrack;

    struct NoHooks;
    impl Hooks for NoHooks {}

    #[derive(Default)]
    struct Selection {
        track: i32,
        insert: i32,
        clip: (i32, i32),
        playhead: f64,
    }
    impl Hooks for Selection {
        fn selected_track(&self) -> i32 {
            self.track
        }
        fn selected_insert(&self) -> i32 {
            self.insert
        }
        fn selected_clip(&self) -> (i32, i32) {
            self.clip
        }
        fn playhead_ticks(&self) -> f64 {
            self.playhead
        }
    }

    fn song() -> Song {
        let mut s = Song::make_default();
        s.playlist_tracks.resize(3, PlaylistTrack::default());
        s.playlist_tracks[1].name = "Bass".into();
        s
    }

    #[test]
    fn kinds_have_stable_ids() {
        for k in ALL_KINDS {
            assert_eq!(Kind::from_id(k.id()), k);
        }
        assert_eq!(Kind::from_id("nope"), Kind::Project);
        assert_eq!(Kind::Insert.mode_name(), "Mixer insert");
    }

    #[test]
    fn marker_at_is_the_last_marker_at_or_before() {
        let mut s = song();
        s.markers().push(Marker { tick: 100, ..Marker::default() });
        s.markers().push(Marker { tick: 200, ..Marker::default() });
        let sig = Marker { tick: 150, numerator: 3, denominator: 4, ..Marker::default() };
        s.markers().push(sig);
        assert_eq!(marker_at(&s, 0), -1);
        assert_eq!(marker_at(&s, 100), 0);
        assert_eq!(marker_at(&s, 160), 0, "a signature is not a marker");
        assert_eq!(marker_at(&s, 999), 1);
    }

    #[test]
    fn targets_are_valid_only_for_existing_items() {
        let mut s = song();
        assert!(valid(&s, Target { kind: Kind::Project, index: 0 }));
        assert!(valid(&s, Target { kind: Kind::Track, index: 2 }));
        assert!(!valid(&s, Target { kind: Kind::Track, index: 3 }));
        assert!(!valid(&s, Target { kind: Kind::Insert, index: s.mixer.size() as i32 }));
        assert!(!valid(&s, Target { kind: Kind::Clip, index: 0 }));
        s.markers().push(Marker::default());
        assert!(valid(&s, Target { kind: Kind::Marker, index: 0 }));
    }

    #[test]
    fn get_and_set_round_trip_every_kind() {
        let mut s = song();
        s.info.comments = "project".into();
        s.playlist_tracks[0].notes = "track".into();
        s.mixer.edit()[1].notes = "insert".into();
        s.markers().push(Marker::default());
        s.markers()[0].notes = "marker".into();
        for (kind, index, text) in [(Kind::Project, 0, "project"), (Kind::Track, 0, "track"), (Kind::Insert, 1, "insert"), (Kind::Marker, 0, "marker")] {
            let t = Target { kind, index };
            assert_eq!(get(&s, t), text);
            set(&mut s, t, "changed");
            assert_eq!(get(&s, t), "changed");
        }
        set(&mut s, Target { kind: Kind::Project, index: 0 }, "p2");
        assert_eq!(s.info.comments, "p2");
    }

    #[test]
    fn clip_notes_are_shared_until_edited() {
        let mut s = song();
        s.playlist.edit().push(Clip::default());
        s.playlist.edit().push(Clip { note: 0, ..Clip::default() });
        set_clip_note(&mut s, 0, "first");
        assert_eq!(s.clip_notes, vec!["first".to_string()]);
        // a copy shares the entry
        s.playlist.edit()[1].note = s.playlist[0].note;
        assert_eq!(uses(&s, 1), 2);
        set_clip_note(&mut s, 0, "own");
        assert_eq!(s.clip_notes, vec!["first".to_string(), "own".to_string()], "a shared entry gives the clip its own");
        assert_eq!(s.playlist.edit()[0].note, 2);
        assert_eq!(clip_note(&s, &s.playlist[1]), "first");
        // an empty text takes the note away and clears an own entry
        set_clip_note(&mut s, 0, "");
        assert_eq!(s.playlist[0].note, 0);
        assert_eq!(s.clip_notes[1], "");
        assert!(any_item_note(&s) == false || !s.clip_notes.iter().all(|n| n.is_empty()));
    }

    #[test]
    fn compact_renumbers_used_entries() {
        let mut s = song();
        s.clip_notes = vec!["a".into(), "b".into(), "c".into()];
        s.playlist.edit().push(Clip { note: 3, ..Clip::default() });
        s.playlist.edit().push(Clip { note: 1, ..Clip::default() });
        compact(&mut s);
        assert_eq!(s.clip_notes, vec!["c".to_string(), "a".to_string()]);
        assert_eq!(s.playlist[0].note, 1);
        assert_eq!(s.playlist[1].note, 2);
    }

    #[test]
    fn project_mode_is_always_valid() {
        let mut s = song();
        let mut panel = NotesPanel::new(Kind::Project);
        let hooks = NoHooks;
        assert!(panel.follow(&mut s, &hooks));
        assert_eq!(panel.target, Target { kind: Kind::Project, index: 0 });
        assert!(!panel.read_only);
    }

    #[test]
    fn track_mode_follows_the_selection() {
        let mut s = song();
        let mut panel = NotesPanel::new(Kind::Track);
        let hooks = Selection { track: 1, ..Selection::default() };
        panel.follow(&mut s, &hooks);
        assert_eq!(panel.target.index, 1);
        assert_eq!(panel.target_label, "Bass (track 2)");
        assert!(!panel.read_only);
    }

    #[test]
    fn a_pin_holds_until_the_selection_moves() {
        let mut s = song();
        let mut panel = NotesPanel::new(Kind::Track);
        let hooks = Selection { track: 1, ..Selection::default() };
        panel.set_mode(Kind::Track, 0, &mut s, &hooks);
        assert_eq!(panel.target.index, 0, "pinned");
        panel.follow(&mut s, &hooks);
        assert_eq!(panel.target.index, 0);
        let moved = Selection { track: 2, ..Selection::default() };
        panel.follow(&mut s, &moved);
        assert_eq!(panel.pinned, -1);
        assert_eq!(panel.target.index, 2);
    }

    #[test]
    fn typing_commits_after_a_pause() {
        let mut s = song();
        let hooks = Selection { track: 1, ..Selection::default() };
        let mut panel = NotesPanel::new(Kind::Track);
        panel.follow(&mut s, &hooks);
        panel.editor_text = "hello".into();
        panel.text_edited(1000.0);
        assert!(panel.dirty);
        // a short pause with the editor focused: kept
        assert!(!panel.tick(&mut s, &hooks, 1500.0, true));
        assert!(panel.dirty);
        // a long pause: committed
        panel.tick(&mut s, &hooks, 3400.0, true);
        assert!(!panel.dirty);
        assert_eq!(s.playlist_tracks[1].notes, "hello");
        assert!(!panel.tick(&mut s, &hooks, 3500.0, false), "nothing more to do");
    }

    #[test]
    fn a_target_change_commits_the_typed_text_to_its_item() {
        let mut s = song();
        let hooks = Selection { track: 1, ..Selection::default() };
        let mut panel = NotesPanel::new(Kind::Track);
        panel.follow(&mut s, &hooks);
        panel.editor_text = "for one".into();
        panel.text_edited(10.0);
        let other = Selection { track: 2, ..Selection::default() };
        panel.follow(&mut s, &other);
        assert_eq!(s.playlist_tracks[1].notes, "for one");
        assert_eq!(s.playlist_tracks[2].notes, "");
        assert_eq!(panel.target.index, 2);
    }

    #[test]
    fn describe_names_every_kind() {
        let mut s = song();
        let panel = NotesPanel::new(Kind::Track);
        assert_eq!(panel.describe(&s, Target { kind: Kind::Track, index: 0 }), "Track 1");
        assert_eq!(panel.describe(&s, Target { kind: Kind::Insert, index: 0 }), "Master");
        assert_eq!(panel.describe(&s, Target { kind: Kind::Track, index: 99 }), "No track selected");
        s.info.title = "My song".into();
        assert_eq!(panel.describe(&s, Target { kind: Kind::Project, index: 0 }), "My song");
        s.markers().push(Marker::default());
        assert!(panel.describe(&s, Target { kind: Kind::Marker, index: 0 }).starts_with("Marker at bar"));
    }

    #[test]
    fn clip_target_counts_the_selection() {
        let mut s = song();
        s.playlist.edit().push(Clip::default());
        let hooks = Selection { clip: (0, 2), ..Selection::default() };
        let mut panel = NotesPanel::new(Kind::Clip);
        panel.follow(&mut s, &hooks);
        assert_eq!(panel.clip_count, 2);
        assert!(panel.target_label.ends_with("(1 of 2 selected)"), "{}", panel.target_label);
    }

    #[test]
    fn layout_puts_the_editor_between_the_head_and_footer() {
        let mut panel = NotesPanel::new(Kind::Track);
        let l = panel.resize(PANEL_WIDTH, 400);
        assert!(l.title.x < l.close.x);
        assert!(l.mode_box.y > l.title.y);
        assert!(l.target_label.y > l.mode_box.y);
        assert!(l.editor.y > l.target_label.y);
        assert!(l.editor.bottom() < l.footer.y);
        assert_eq!(l.footer.bottom(), 390);
    }

    #[test]
    fn float_button_text_follows_the_state() {
        let mut panel = NotesPanel::new(Kind::Track);
        assert_eq!(panel.float_button_text(), "Float");
        panel.set_floating(true);
        assert_eq!(panel.float_button_text(), "Dock");
    }
}
