//! The Piano roll's Chord helper panel logic, without JUCE. Port of the pure model half of
//! `src/ui/ChordHelper.{h,cpp}` (round 190mc, issue #369 round 190ty, favourites round 190nu):
//! selecting a chord shows the key it implies with the chords before it, the related keys and the
//! chords they lend; hovering previews the move, clicking inserts a chord after the selection.
//!
//! The C++ panel reads its editor through callbacks (`Target()`, the engine's song, live notes);
//! here the caller passes the `Song` and `Target` in, and previews go to an [`AudioPreview`] sink.
//! Painting, menus and timers are host glue: the preview's 30 Hz tick is [`Panel::timer_tick`],
//! the key/mode menus come back as [`Press::KeyMenu`] / [`Press::ModeMenu`], and the app-wide
//! favourites list the C++ keeps in statics is a field the host seeds and persists.

use lynx_core::layoutstyle::Style;
use lynx_core::notenames;
use lynx_core::projectkey;
use lynx_core::song::clip::ClipKind;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::{Clip, Marker, Note, Song};
use lynx_platform::modal_helper::{self, Analysis, Borrowed, Extension, Inversion, KeyHint, Mode, RelatedKey, Scale};
use lynx_platform::simple_look;
use lynx_platform::window_places::Rect;

use crate::keyregions::{self, Key as RegionKey, StateKind};
use crate::keys;
use crate::preview::AudioPreview;

// --- the three looks ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// The Pattern layout: LYNX's FL-style tool window.
    #[default]
    Fl,
    /// The Clip-launch layout: Live 12.4's dark greys, square rows.
    Live,
    /// The Simple layout: rounded cards, larger rows, the red accent.
    Simple,
}

/// The look the shown layout uses (the Clip-launch layout's Live look only while the Live look is active).
pub fn look_now(style: Style, live_look_active: bool) -> Look {
    match style {
        Style::ClipLaunch => if live_look_active { Look::Live } else { Look::Fl },
        Style::Simple => Look::Simple,
        Style::Pattern => Look::Fl,
    }
}

/// The panel's preferred size per look; the Simple look grows with Large controls.
pub fn preferred_size(look: Look) -> (i32, i32) {
    preferred_size_with(look, simple_look::large_controls())
}

pub fn preferred_size_with(look: Look, large_controls: bool) -> (i32, i32) {
    match look {
        Look::Live => (940, 400),
        Look::Simple => (1060, if large_controls { 560 } else { 500 }),
        Look::Fl => (980, 470),
    }
}

/// The numeric part of a look's palette (the colours are the host theme's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub row_h: i32,
    pub head_h: i32,
    pub gap: i32,
    pub radius: f32,
}

pub fn metrics(look: Look) -> Metrics {
    metrics_with(look, simple_look::large_controls())
}

pub fn metrics_with(look: Look, large_controls: bool) -> Metrics {
    match look {
        Look::Live => Metrics { row_h: 32, head_h: 17, gap: 2, radius: 0.0 },
        Look::Simple => Metrics { row_h: if large_controls { 50 } else { 42 }, head_h: 26, gap: 10, radius: 10.0 },
        Look::Fl => Metrics { row_h: 40, head_h: 22, gap: 8, radius: 3.0 },
    }
}

// --- the target ----------------------------------------------------------------------------------

/// What the panel works on: the editor's pattern, its channel and the selected notes (indices into
/// the pattern), plus the Piano roll's own scale when one is chosen (not Automatic).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    pub pattern: i32,
    pub channel: i32,
    pub selected: Vec<i32>,
    pub editor_scale: Option<KeyHint>,
}

/// Where the key hint came from: none, a key marker of the pattern, the Piano roll's scale, a
/// Playlist key marker over the clip, or the project key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HintSource {
    #[default]
    None,
    PatternMarker,
    PianoRollScale,
    PlaylistMarker,
    ProjectKey,
}

impl HintSource {
    fn code(self) -> i64 {
        self as i64
    }
}

/// The sorted, deduplicated keys of the selected notes that sound (not muted, this channel).
pub fn selected_keys(song: &Song, target: &Target) -> Vec<i32> {
    let mut out = Vec::new();
    if target.pattern < 0 || target.pattern >= song.patterns.len() as i32 {
        return out;
    }
    let notes = &song.patterns[target.pattern as usize].notes;
    for &i in &target.selected {
        if i >= 0 && (i as usize) < notes.size() {
            let n = &notes[i as usize];
            if !n.muted && n.channel == target.channel {
                out.push(n.key);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The key state in force at `tick` among a marker list (the Playlist half of `keyregions::stateAt`).
pub fn state_at_markers(markers: &[Marker], tick: i64) -> keyregions::State {
    let mut found: Option<&Marker> = None;
    for m in markers {
        if keyregions::is_key_marker(m) && m.tick <= tick && found.is_none_or(|f| m.tick >= f.tick) {
            found = Some(m);
        }
    }
    found.map(keyregions::state_of).unwrap_or_default()
}

fn degrees(k: RegionKey) -> KeyHint {
    KeyHint::new(k.root, keyregions::intervals(k).to_vec())
}

// --- what a press did (the host shows the menus) -------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    None,
    KeyMenu,
    ModeMenu,
    Audition(bool),
    PinnedFirst(bool),
    PinKey(i32),
    PinChord(i32),
    Inversion(Inversion),
    Extension(Extension),
    KeyRow(i32),
    /// The chord was inserted; these are the fresh note indices (the new selection).
    Inserted(Vec<i32>),
}

// --- the panel -----------------------------------------------------------------------------------

pub struct Panel<S: AudioPreview = Vec<(i32, i32, f32, bool)>> {
    look: Look,
    large_controls: bool,
    width: i32,
    height: i32,
    sink: S,

    result: Analysis,
    keys: Vec<RelatedKey>,
    chords: Vec<Borrowed>,
    current_keys: Vec<i32>,
    seen: u64,
    key_row: i32,
    hovered_key: i32,
    hovered_chord: i32,
    hovered_side: i32,
    key_scroll: i32,
    chord_scroll: i32,
    forced_tonic: Option<i32>,
    forced_mode: Option<Mode>,
    tonic_from_chord: bool,
    hint: Option<KeyHint>,
    hint_from: HintSource,
    extension: Extension,
    inversion: Inversion,
    audition: bool,
    compute_count: i32,

    /// The app-wide pinned relationships (the C++ statics), as favourite ids.
    pub favourites: Vec<String>,
    pub pinned_first: bool,

    // the preview: after a short dwell on a row, the selected chord, then the hovered one
    preview_row: i32,
    preview_stage: i32,
    preview_ticks: i32,
    preview_running: bool,
    sounding: Vec<i32>,
    sounding_channel: i32,
}

pub type ChordHelperPanel<S = Vec<(i32, i32, f32, bool)>> = Panel<S>;

impl<S: AudioPreview> Panel<S> {
    pub fn new(look: Look, sink: S) -> Self {
        let large_controls = simple_look::large_controls();
        let (width, height) = preferred_size_with(look, large_controls);
        Self {
            look,
            large_controls,
            width,
            height,
            sink,
            result: Analysis::default(),
            keys: Vec::new(),
            chords: Vec::new(),
            current_keys: Vec::new(),
            seen: 0,
            key_row: 0,
            hovered_key: -1,
            hovered_chord: -1,
            hovered_side: -1,
            key_scroll: 0,
            chord_scroll: 0,
            forced_tonic: None,
            forced_mode: None,
            tonic_from_chord: false,
            hint: None,
            hint_from: HintSource::None,
            extension: Extension::Triad,
            inversion: Inversion::VoiceLed,
            audition: true,
            compute_count: 0,
            favourites: Vec::new(),
            pinned_first: true,
            preview_row: -1,
            preview_stage: 0,
            preview_ticks: 0,
            preview_running: false,
            sounding: Vec::new(),
            sounding_channel: -1,
        }
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    pub fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
    }

    pub fn look(&self) -> Look {
        self.look
    }

    pub fn set_size(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
    }

    pub fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    pub fn metrics(&self) -> Metrics {
        metrics_with(self.look, self.large_controls)
    }

    pub fn row_height(&self) -> i32 {
        self.metrics().row_h
    }

    pub fn head_height(&self) -> i32 {
        self.metrics().head_h
    }

    pub fn analysis(&self) -> &Analysis {
        &self.result
    }

    pub fn related_keys(&self) -> &[RelatedKey] {
        &self.keys
    }

    pub fn borrowed_chords(&self) -> &[Borrowed] {
        &self.chords
    }

    pub fn current_keys(&self) -> &[i32] {
        &self.current_keys
    }

    pub fn selected_key_row(&self) -> i32 {
        self.key_row
    }

    pub fn key_hint(&self) -> Option<&KeyHint> {
        self.hint.as_ref()
    }

    pub fn hint_source(&self) -> HintSource {
        self.hint_from
    }

    /// How often the analysis ran.
    pub fn computations(&self) -> i32 {
        self.compute_count
    }

    pub fn extension(&self) -> Extension {
        self.extension
    }

    pub fn inversion(&self) -> Inversion {
        self.inversion
    }

    pub fn audition(&self) -> bool {
        self.audition
    }

    pub fn set_audition(&mut self, on: bool) {
        self.audition = on;
        if !on {
            self.stop_preview();
        }
    }

    pub fn forced_tonic(&self) -> Option<i32> {
        self.forced_tonic
    }

    pub fn forced_mode(&self) -> Option<Mode> {
        self.forced_mode
    }

    pub fn tonic_from_chord(&self) -> bool {
        self.tonic_from_chord
    }

    pub fn hovered_key(&self) -> i32 {
        self.hovered_key
    }

    pub fn hovered_chord(&self) -> i32 {
        self.hovered_chord
    }

    pub fn hovered_side(&self) -> i32 {
        self.hovered_side
    }

    pub fn key_scroll(&self) -> i32 {
        self.key_scroll
    }

    pub fn chord_scroll(&self) -> i32 {
        self.chord_scroll
    }

    // --- the analysis ----------------------------------------------------------------------------

    /// Recompute from the editor's selection (unless nothing it reads changed and `force` is off).
    pub fn compute(&mut self, song: &Song, target: &Target, force: bool) {
        let now = selected_keys(song, target);
        let mut from = i64::MAX;
        let mut context: Vec<Vec<i32>> = Vec::new();
        if target.pattern >= 0 && target.pattern < song.patterns.len() as i32 {
            let pattern = &song.patterns[target.pattern as usize];
            let notes = &pattern.notes;
            for &i in &target.selected {
                if i >= 0 && (i as usize) < notes.size() {
                    from = from.min(notes[i as usize].start);
                }
            }
            if !now.is_empty() {
                let held: Vec<Note> = notes.iter().cloned().collect();
                context = modal_helper::context_chords(&held, target.channel, from, 4, &target.selected);
            }
        }
        // what this analysis reads: the keys, the context, the project key and the user's choices (FNV-1a)
        let mut h: u64 = 1469598103934665603;
        let mut mix = |v: i64| {
            h ^= v as u64;
            h = h.wrapping_mul(1099511628211);
        };
        for &k in &now {
            mix(k as i64);
        }
        mix(-1);
        for c in &context {
            for &k in c {
                mix(k as i64);
            }
            mix(-2);
        }
        // the key hint, the scale the user chose where the selection starts: a key marker of the
        // pattern (a "Black notes" one: none), else the Piano roll's own scale, else a Playlist key
        // marker over the first clip of this pattern that plays that point, else the project key
        let mut next_hint: Option<KeyHint> = None;
        let mut next_from = HintSource::None;
        if !now.is_empty() && target.pattern >= 0 && target.pattern < song.patterns.len() as i32 {
            let pattern = &song.patterns[target.pattern as usize];
            let state = keyregions::state_at(pattern, from);
            if state.kind == StateKind::Key {
                next_hint = Some(degrees(state.value));
                next_from = HintSource::PatternMarker;
            } else if state.kind == StateKind::Editor {
                if let Some(es) = &target.editor_scale {
                    if es.valid() {
                        next_hint = Some(es.clone());
                        next_from = HintSource::PianoRollScale;
                    }
                }
                if next_hint.is_none() && !song.markers_ref().is_empty() {
                    let mut clip: Option<&Clip> = None;
                    for c in song.playlist.iter() {
                        if c.kind == ClipKind::Pattern
                            && c.pattern == target.pattern
                            && !c.muted
                            && from >= c.offset
                            && from < c.offset + c.length
                            && clip.is_none_or(|best| c.start < best.start)
                        {
                            clip = Some(c);
                        }
                    }
                    if let Some(clip) = clip {
                        let at = state_at_markers(song.markers_ref(), clip.start + (from - clip.offset));
                        if at.kind == StateKind::Key {
                            next_hint = Some(degrees(at.value));
                            next_from = HintSource::PlaylistMarker;
                        }
                    }
                }
                if next_hint.is_none() {
                    if let Some(pk) = projectkey::get(song) {
                        next_hint = Some(degrees(RegionKey { root: pk.root, fl_scale: pk.fl_scale }));
                        next_from = HintSource::ProjectKey;
                    }
                }
            }
        }
        if let Some(hint) = &next_hint {
            if !hint.valid() {
                next_hint = None;
                next_from = HintSource::None;
            }
        }
        mix(match &next_hint {
            Some(hint) => hint.tonic as i64 * 1000 + next_from.code(),
            None => -3,
        });
        if let Some(hint) = &next_hint {
            for &v in &hint.steps {
                mix(v as i64);
            }
        }
        let chord_root = if now.is_empty() { None } else { Some(modal_helper::chord_of_keys(&now).root) };
        let tonic = if self.tonic_from_chord { chord_root } else { self.forced_tonic };
        mix(tonic.unwrap_or(-4) as i64);
        mix(if self.tonic_from_chord { 1 } else { 0 });
        mix(self.forced_mode.map(|m| m as i64).unwrap_or(-5));
        mix(self.extension as i64);
        if !force && h == self.seen {
            return;
        }
        self.seen = h;
        self.compute_count += 1;
        self.current_keys = now;
        self.hint = next_hint;
        self.hint_from = next_from;
        let previous_source = if self.key_row >= 0 && (self.key_row as usize) < self.keys.len() {
            Some(self.keys[self.key_row as usize].scale)
        } else {
            None
        };
        self.result = modal_helper::analyse(&self.current_keys.clone(), &context, self.hint.clone(), tonic, self.forced_mode);
        self.keys = modal_helper::related_keys(&self.result);
        if self.pinned_first {
            let home = self.result.key;
            let favourites = self.favourites.clone();
            modal_helper::pinned_first(&mut self.keys, |k| favourites.iter().any(|f| f == &modal_helper::favourite_id_key(&home, k)));
        }
        self.key_row = 0; // (the most common source, rank 1, even when pinned keys stand above it)
        for (i, k) in self.keys.iter().enumerate() {
            if k.rank == 1 {
                self.key_row = i as i32;
            }
        }
        if let Some(previous) = previous_source {
            // (the same related key stays chosen while it is still listed)
            for (i, k) in self.keys.iter().enumerate() {
                if k.scale == previous {
                    self.key_row = i as i32;
                }
            }
        }
        self.chords = if self.keys.is_empty() {
            Vec::new()
        } else {
            modal_helper::borrowed_chords_ext(&self.result, &self.keys[self.key_row as usize], self.extension)
        };
        self.order();
        self.hovered_chord = -1;
        self.chord_scroll = 0;
        self.stop_preview();
    }

    pub fn refresh(&mut self, song: &Song, target: &Target) {
        self.compute(song, target, false);
    }

    pub fn select_key_row(&mut self, row: i32) {
        if row < 0 || row >= self.keys.len() as i32 {
            return;
        }
        self.key_row = row;
        self.chords = modal_helper::borrowed_chords_ext(&self.result, &self.keys[row as usize], self.extension);
        self.order();
        self.chord_scroll = 0;
        self.hovered_chord = -1;
        self.stop_preview();
    }

    pub fn set_extension(&mut self, extension: Extension) {
        self.extension = extension;
        if self.key_row >= 0 && (self.key_row as usize) < self.keys.len() {
            self.chords = modal_helper::borrowed_chords_ext(&self.result, &self.keys[self.key_row as usize], extension);
        }
        self.order();
    }

    // --- favourites ------------------------------------------------------------------------------

    fn is_favourite(&self, id: &str) -> bool {
        self.favourites.iter().any(|f| f == id)
    }

    fn toggle_favourite(&mut self, id: String) {
        if let Some(at) = self.favourites.iter().position(|f| *f == id) {
            self.favourites.remove(at);
        } else {
            self.favourites.push(id);
        }
    }

    pub fn is_pinned_key(&self, row: i32) -> bool {
        self.result.valid
            && row >= 0
            && (row as usize) < self.keys.len()
            && self.is_favourite(&modal_helper::favourite_id_key(&self.result.key, &self.keys[row as usize]))
    }

    pub fn is_pinned_chord(&self, row: i32) -> bool {
        self.result.valid
            && row >= 0
            && (row as usize) < self.chords.len()
            && self.is_favourite(&modal_helper::favourite_id_chord(&self.result.key, &self.chords[row as usize]))
    }

    /// The pinned chords first (the related keys are put in order by `compute`).
    fn order(&mut self) {
        if self.pinned_first && self.result.valid {
            let home = self.result.key;
            let favourites = self.favourites.clone();
            modal_helper::pinned_first(&mut self.chords, |b| favourites.iter().any(|f| f == &modal_helper::favourite_id_chord(&home, b)));
        }
    }

    pub fn toggle_pin_key(&mut self, song: &Song, target: &Target, row: i32) {
        if row < 0 || row >= self.keys.len() as i32 || !self.result.valid {
            return;
        }
        let id = modal_helper::favourite_id_key(&self.result.key, &self.keys[row as usize]);
        self.toggle_favourite(id);
        self.compute(song, target, true); // (the order changes; the chosen key stays chosen)
    }

    pub fn toggle_pin_chord(&mut self, song: &Song, target: &Target, row: i32) {
        if row < 0 || row >= self.chords.len() as i32 || !self.result.valid {
            return;
        }
        let id = modal_helper::favourite_id_chord(&self.result.key, &self.chords[row as usize]);
        self.toggle_favourite(id);
        if self.pinned_first {
            self.compute(song, target, true);
        }
    }

    pub fn set_pinned_first(&mut self, song: &Song, target: &Target, on: bool) {
        self.pinned_first = on;
        self.compute(song, target, true);
    }

    pub fn set_inversion(&mut self, inversion: Inversion) {
        self.inversion = inversion;
    }

    pub fn override_key(&mut self, song: &Song, target: &Target, tonic: Option<i32>, mode: Option<Mode>) {
        self.forced_tonic = tonic;
        self.forced_mode = mode;
        if tonic.is_some() {
            self.tonic_from_chord = false;
        }
        self.compute(song, target, true);
    }

    pub fn set_tonic_from_chord(&mut self, song: &Song, target: &Target, on: bool) {
        self.tonic_from_chord = on;
        if on {
            self.forced_tonic = None;
        }
        self.compute(song, target, true);
    }

    // --- inserting a chord -----------------------------------------------------------------------

    pub fn voiced_chord(&self, row: i32) -> Vec<i32> {
        if row < 0 || row >= self.chords.len() as i32 {
            return Vec::new();
        }
        modal_helper::voice(&self.chords[row as usize].chord, &self.current_keys, self.inversion)
    }

    /// Inserts chord `row` after the selection: the selection's length and mean velocity, voice-led
    /// from it; the new chord becomes the selection, so the next chord follows on from it. Returns
    /// the fresh notes' indices, or `None` when there is nothing to insert.
    pub fn insert_chord_row(&mut self, song: &mut Song, target: &Target, row: i32) -> Option<Vec<i32>> {
        let keys_to_write = self.voiced_chord(row);
        if keys_to_write.is_empty()
            || target.pattern < 0
            || target.pattern >= song.patterns.len() as i32
            || self.current_keys.is_empty()
        {
            return None;
        }
        let (start, end, length, vel) = {
            let notes = &song.patterns[target.pattern as usize].notes;
            let mut start = i64::MAX;
            let mut end: i64 = 0;
            let mut velocity = 0.0f64;
            let mut count = 0i32;
            for &i in &target.selected {
                if i >= 0 && (i as usize) < notes.size() && notes[i as usize].channel == target.channel {
                    let n = &notes[i as usize];
                    start = start.min(n.start);
                    end = end.max(n.start + n.length);
                    velocity += n.velocity as f64;
                    count += 1;
                }
            }
            if count == 0 {
                return None;
            }
            (start, end, (end - start).max(1), (velocity / count as f64) as f32)
        };
        let _ = start;
        self.stop_preview();
        let mut added: Vec<Note> = Vec::new();
        for &k in &keys_to_write {
            let mut n = Note::default();
            n.start = end;
            n.length = length;
            n.channel = target.channel;
            n.key = k;
            n.velocity = vel;
            added.push(n);
        }
        // (the pattern grows to its notes, as a drawn note makes it)
        {
            let pattern = &mut song.patterns[target.pattern as usize];
            if pattern.length_ticks > 0 && added[0].start + added[0].length > pattern.length_ticks {
                pattern.length_ticks = 0;
            }
            pattern.notes.edit().extend(added);
        }
        // the new notes, wherever the edit put them
        let mut fresh: Vec<i32> = Vec::new();
        {
            let notes = &song.patterns[target.pattern as usize].notes;
            for i in 0..notes.size() {
                let n = &notes[i];
                if n.start == end && n.length == length && n.channel == target.channel && keys_to_write.contains(&n.key) {
                    fresh.push(i as i32);
                }
            }
        }
        let mut next_target = target.clone();
        next_target.selected = fresh.clone();
        self.compute(song, &next_target, true);
        Some(fresh)
    }

    // --- preview -----------------------------------------------------------------------------------

    pub fn start_preview(&mut self, row: i32) {
        self.stop_preview();
        if !self.audition || row < 0 || row >= self.chords.len() as i32 || self.current_keys.is_empty() {
            return;
        }
        self.preview_row = row;
        self.preview_stage = 0;
        self.preview_ticks = 8; // (a quarter second of dwell before anything sounds)
        self.preview_running = true;
    }

    pub fn stop_preview(&mut self) {
        let sounding = std::mem::take(&mut self.sounding);
        for k in sounding {
            self.sink.live_note(self.sounding_channel, k, 0.0, false);
        }
        self.preview_row = -1;
        self.preview_stage = 0;
        self.preview_running = false;
    }

    pub fn preview_running(&self) -> bool {
        self.preview_running
    }

    /// One 30 Hz timer tick: the dwell, then the selected chord, then the hovered one.
    pub fn timer_tick(&mut self, target: &Target) {
        if !self.preview_running {
            return;
        }
        self.preview_ticks -= 1;
        if self.preview_ticks > 0 {
            return;
        }
        let sounding = std::mem::take(&mut self.sounding);
        for k in sounding {
            self.sink.live_note(self.sounding_channel, k, 0.0, false);
        }
        self.sounding_channel = target.channel;
        if self.preview_stage == 0 || self.preview_stage == 1 {
            // the move: the selected chord, then the hovered one
            let stage = self.preview_stage;
            let keys_now = if stage == 0 { self.current_keys.clone() } else { self.voiced_chord(self.preview_row) };
            for k in keys_now {
                if (0..=127).contains(&k) {
                    self.sink.live_note(self.sounding_channel, k, 0.75, true);
                    self.sounding.push(k);
                }
            }
            self.preview_ticks = if stage == 0 { 14 } else { 24 };
            self.preview_stage += 1;
            return;
        }
        self.stop_preview();
    }

    // --- geometry ------------------------------------------------------------------------------------

    fn bounds(&self) -> Rect {
        Rect { x: 0, y: 0, w: self.width, h: self.height }
    }

    fn reduced(&self, dx: i32, dy: i32) -> Rect {
        let b = self.bounds();
        Rect { x: b.x + dx, y: b.y + dy, w: b.w - 2 * dx, h: b.h - 2 * dy }
    }

    pub fn header_area(&self) -> Rect {
        let m = self.metrics();
        let r = self.reduced(m.gap, m.gap);
        let h = match self.look {
            Look::Simple => 44,
            Look::Live => 30,
            Look::Fl => 36,
        };
        Rect { h, ..r }
    }

    pub fn hint_area(&self) -> Rect {
        let m = self.metrics();
        let r = self.reduced(m.gap, 0);
        let h = if self.look == Look::Live { 18 } else { 24 };
        Rect { y: r.y + r.h - h, h, ..r }
    }

    fn body_area(&self) -> Rect {
        let m = self.metrics();
        let mut r = self.reduced(m.gap, 0);
        r.y = self.header_area().y + self.header_area().h + m.gap;
        r.h = self.hint_area().y - 2 - r.y;
        r
    }

    pub fn side_area(&self) -> Rect {
        let r = self.body_area();
        let w = if self.look == Look::Simple { 150 } else { 136 };
        Rect { x: r.x + r.w - w, w, ..r }
    }

    pub fn keys_area(&self) -> Rect {
        let r = self.body_area();
        let w = match self.look {
            Look::Simple => 300,
            Look::Live => 270,
            Look::Fl => 290,
        };
        Rect { w, ..r }
    }

    pub fn chords_area(&self) -> Rect {
        let m = self.metrics();
        let mut r = self.body_area();
        r.x = self.keys_area().x + self.keys_area().w + m.gap;
        r.w = self.side_area().x - m.gap - r.x;
        r
    }

    pub fn key_chip(&self) -> Rect {
        let h = self.header_area();
        let chip_h = match self.look {
            Look::Simple => 32,
            Look::Live => 18,
            Look::Fl => 24,
        };
        let w = if self.look == Look::Simple { 64 } else { 56 };
        Rect { x: h.x + 44, y: h.y + h.h / 2 - chip_h / 2, w, h: chip_h }
    }

    pub fn mode_chip(&self) -> Rect {
        let k = self.key_chip();
        let w = if self.look == Look::Simple { 150 } else { 132 };
        Rect { x: k.x + k.w + 54, w, ..k }
    }

    pub fn audition_box(&self) -> Rect {
        let h = self.header_area();
        let k = self.key_chip();
        Rect { x: h.x + h.w - 150, y: k.y, w: 150, h: k.h }
    }

    /// A row's pin, at its right end (the row of list `area` scrolled by `scroll`).
    pub fn star_of(&self, area: Rect, row: i32, scroll: i32) -> Rect {
        let y = area.y + self.head_height() + (row - scroll) * self.row_height();
        let size = if self.look == Look::Simple { 22 } else { 18 };
        let inset = if self.look == Look::Simple { 10 } else { 6 };
        Rect { x: area.x + area.w - size - inset, y: y + (self.row_height() - size) / 2, w: size, h: size }
    }

    /// "Pinned first", on the hint line's right end.
    pub fn pinned_box(&self) -> Rect {
        let hint = self.hint_area();
        Rect { x: hint.x + hint.w - 130, w: 130, ..hint }
    }

    fn row_at(&self, area: Rect, count: usize, scroll: i32, x: i32, y: i32) -> i32 {
        if !contains(area, x, y) || y < area.y + self.head_height() {
            return -1;
        }
        let row = (y - area.y - self.head_height()) / self.row_height() + scroll;
        if row >= 0 && row < count as i32 { row } else { -1 }
    }

    pub fn key_row_at(&self, x: i32, y: i32) -> i32 {
        self.row_at(self.keys_area(), self.keys.len(), self.key_scroll, x, y)
    }

    pub fn chord_row_at(&self, x: i32, y: i32) -> i32 {
        self.row_at(self.chords_area(), self.chords.len(), self.chord_scroll, x, y)
    }

    /// Row 0 = the related keys, row 1 = the chords; column = the row of that list.
    pub fn demo_cell_bounds(&self, row: i32, column: i32) -> Rect {
        let (area, count, scroll) = match row {
            0 => (self.keys_area(), self.keys.len(), self.key_scroll),
            1 => (self.chords_area(), self.chords.len(), self.chord_scroll),
            _ => return Rect::default(),
        };
        let shown = column - scroll;
        if area.is_empty() || column < 0 || column >= count as i32 || shown < 0 {
            return Rect::default();
        }
        let cell = Rect { x: area.x, y: area.y + self.head_height() + shown * self.row_height(), w: area.w, h: self.row_height() };
        intersect(cell, area)
    }

    pub fn side_item(&self, id: i32) -> Rect {
        let mut a = self.side_area();
        let line = match self.look {
            Look::Simple => 30,
            Look::Live => 18,
            Look::Fl => 22,
        };
        // removeFromTop(headHeight) leaves the rest below the header row
        a.y += self.head_height();
        a.h -= self.head_height();
        if id < 10 {
            return Rect { y: a.y + 2 + id * line, h: line, ..a };
        }
        a.y += 5 * line + 8 + self.head_height();
        a.h -= 5 * line + 8 + self.head_height();
        Rect { y: a.y + 2 + (id - 10) * line, h: line, ..a }
    }

    /// 0…4 inversions, 10…15 extensions, −1 none.
    pub fn side_item_at(&self, x: i32, y: i32) -> i32 {
        for i in 0..5 {
            if contains(self.side_item(i), x, y) {
                return i;
            }
        }
        for i in 0..6 {
            if contains(self.side_item(10 + i), x, y) {
                return 10 + i;
            }
        }
        -1
    }

    // --- texts ----------------------------------------------------------------------------------------

    pub fn key_text(&self, s: Scale) -> String {
        let tonic = modal_helper::spelled_name(&modal_helper::spell_degree(&s, 0), modal_helper::current_style());
        match s.mode {
            Mode::Ionian => format!("{tonic} major"),
            Mode::Aeolian => format!("{tonic} minor"),
            mode => format!("{tonic} {}", modal_helper::mode_name(mode)),
        }
    }

    pub fn signature_text(&self, s: Scale) -> String {
        let sig = modal_helper::signature_of(&s);
        let names: Vec<String> = sig.notes.iter().map(|n| modal_helper::spelled_name(n, modal_helper::current_style())).collect();
        let joined = names.join(", ");
        let mut text = if sig.notes.is_empty() {
            "No sharps or flats".to_string()
        } else if sig.sharps > 0 {
            if sig.sharps == 1 { format!("1 sharp ({joined})") } else { format!("{} sharps ({joined})", sig.sharps) }
        } else if sig.flats == 1 {
            format!("1 flat ({joined})")
        } else {
            format!("{} flats ({joined})", sig.flats)
        };
        if let Some(raised) = &sig.raised {
            text += &format!(" + {}", modal_helper::spelled_name(raised, modal_helper::current_style()));
        }
        text
    }

    pub fn chord_text(&self, b: &Borrowed) -> String {
        format!("{}{}", modal_helper::spelled_name(&b.root, modal_helper::current_style()), modal_helper::chord_suffix(&b.chord.intervals))
    }

    pub fn movement_text(&self, b: &Borrowed) -> String {
        if b.movement.up == 0 {
            return "Same root".to_string();
        }
        let up = modal_helper::interval_name(b.movement.up);
        let down = modal_helper::interval_name(b.movement.down);
        if b.movement.up == 6 {
            return "A tritone up or down".to_string();
        }
        if b.movement.up_first {
            format!("Up a {up} (or down a {down})")
        } else {
            format!("Down a {down} (or up a {up})")
        }
    }

    pub fn detail_text(&self, b: &Borrowed) -> String {
        let mut text = if b.quality != self.result.quality {
            format!("{} \u{2192} {}", modal_helper::quality_name(self.result.quality), modal_helper::quality_name(b.quality))
        } else {
            format!("same quality ({})", modal_helper::quality_name(b.quality))
        };
        text += "  \u{b7}  ";
        text += &match b.common_tones {
            0 => "no common tones".to_string(),
            1 => "1 common tone".to_string(),
            n => format!("{n} common tones"),
        };
        if !b.target.is_empty() && b.secondary_dominant {
            text += &format!("  \u{b7}  leads to {}", b.target);
        }
        text
    }

    pub fn mood_text(&self, b: &Borrowed) -> String {
        let text = b.mood.join(", ");
        let mut chars = text.chars();
        match chars.next() {
            None => String::new(),
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        }
    }

    /// " · with the scale C Major (Ionian)": the key hint the reading used, empty without one.
    pub fn hint_text(&self) -> String {
        let (hint, _) = match (&self.hint, self.hint_from) {
            (Some(h), source) if source != HintSource::None && self.result.valid => (h, source),
            _ => return String::new(),
        };
        // (the name the Piano roll's scale box shows, "Major"; else FL's reference scale name)
        let mut scale_name: Option<&str> = None;
        for s in &keys::SCALES[1..] {
            if s.intervals == hint.steps.as_slice() {
                scale_name = Some(s.name);
                break;
            }
        }
        if scale_name.is_none() {
            for s in keys::FL_REFERENCE_SCALES {
                if s.intervals == hint.steps.as_slice() {
                    scale_name = Some(s.name);
                    break;
                }
            }
        }
        let Some(scale_name) = scale_name else { return String::new() };
        let root_name = notenames::pitch_name_current(hint.tonic);
        format!(" \u{b7} with the scale {root_name} {scale_name}")
    }

    /// The mode menu's order: the church modes that hold the chord first, best fit first.
    pub fn mode_menu_order(&self) -> Vec<Mode> {
        let mut order: Vec<usize> = (0..modal_helper::CHURCH_MODES).collect();
        order.sort_by(|&x, &y| self.result.mode_score[y].partial_cmp(&self.result.mode_score[x]).unwrap_or(std::cmp::Ordering::Equal));
        order.iter().map(|&m| modal_helper::ALL_MODES[m]).collect()
    }

    /// The tonic names the key menu lists, in the result key's mode.
    pub fn tonic_names(&self) -> Vec<String> {
        (0..12)
            .map(|t| modal_helper::spelled_name(&modal_helper::spell_degree(&Scale { tonic: t, mode: self.result.key.mode }, 0), modal_helper::current_style()))
            .collect()
    }

    // --- mouse -----------------------------------------------------------------------------------------

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        let k = self.key_row_at(x, y);
        let c = self.chord_row_at(x, y);
        let s = self.side_item_at(x, y);
        if k != self.hovered_key || s != self.hovered_side {
            self.hovered_key = k;
            self.hovered_side = s;
        }
        if c != self.hovered_chord {
            self.hovered_chord = c;
            if c >= 0 {
                self.start_preview(c);
            } else {
                self.stop_preview();
            }
        }
    }

    pub fn mouse_exit(&mut self) {
        self.hovered_key = -1;
        self.hovered_chord = -1;
        self.hovered_side = -1;
        self.stop_preview();
    }

    pub fn mouse_wheel(&mut self, x: i32, y: i32, delta_y: f64) {
        let step = if delta_y < 0.0 { 1 } else if delta_y > 0.0 { -1 } else { 0 };
        let clamp_scroll = |value: i32, count: usize, area: Rect, head_h: i32, row_h: i32| -> i32 {
            let shown = (area.h - head_h) / row_h.max(1);
            value.clamp(0, (count as i32 - shown).max(0))
        };
        if contains(self.keys_area(), x, y) {
            let (head_h, row_h) = (self.head_height(), self.row_height());
            let area = self.keys_area();
            let count = self.keys.len();
            self.key_scroll = clamp_scroll(self.key_scroll + step, count, area, head_h, row_h);
        } else if contains(self.chords_area(), x, y) {
            let (head_h, row_h) = (self.head_height(), self.row_height());
            let area = self.chords_area();
            let count = self.chords.len();
            self.chord_scroll = clamp_scroll(self.chord_scroll + step, count, area, head_h, row_h);
        }
    }

    /// One press, in the C++ order. The key/mode menus themselves are host glue.
    pub fn mouse_down(&mut self, song: &mut Song, target: &Target, x: i32, y: i32) -> Press {
        if contains(self.key_chip(), x, y) && self.result.valid {
            return Press::KeyMenu;
        }
        if contains(self.mode_chip(), x, y) && self.result.valid {
            return Press::ModeMenu;
        }
        if contains(self.audition_box(), x, y) {
            self.set_audition(!self.audition);
            return Press::Audition(self.audition);
        }
        if contains(self.pinned_box(), x, y) {
            let on = !self.pinned_first;
            self.set_pinned_first(song, target, on);
            return Press::PinnedFirst(on);
        }
        let k = self.key_row_at(x, y);
        if k >= 0 && contains(self.star_of(self.keys_area(), k, self.key_scroll), x, y) {
            self.toggle_pin_key(song, target, k);
            return Press::PinKey(k);
        }
        let c = self.chord_row_at(x, y);
        if c >= 0 && contains(self.star_of(self.chords_area(), c, self.chord_scroll), x, y) {
            self.toggle_pin_chord(song, target, c);
            return Press::PinChord(c);
        }
        let s = self.side_item_at(x, y);
        if s >= 0 {
            if s < 10 {
                let inversion = inversion_from_id(s);
                self.set_inversion(inversion);
                return Press::Inversion(inversion);
            }
            let extension = extension_from_id(s - 10);
            self.set_extension(extension);
            return Press::Extension(extension);
        }
        if k >= 0 {
            self.select_key_row(k);
            return Press::KeyRow(k);
        }
        if c >= 0 {
            if let Some(fresh) = self.insert_chord_row(song, target, c) {
                return Press::Inserted(fresh);
            }
        }
        Press::None
    }
}

fn contains(r: Rect, x: i32, y: i32) -> bool {
    r.w > 0 && r.h > 0 && x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.w).min(b.x + b.w);
    let bottom = (a.y + a.h).min(b.y + b.h);
    if right <= x || bottom <= y {
        Rect::default()
    } else {
        Rect { x, y, w: right - x, h: bottom - y }
    }
}

fn inversion_from_id(id: i32) -> Inversion {
    match id {
        1 => Inversion::Root,
        2 => Inversion::First,
        3 => Inversion::Second,
        4 => Inversion::Third,
        _ => Inversion::VoiceLed,
    }
}

fn extension_from_id(index: i32) -> Extension {
    match index {
        1 => Extension::Seventh,
        2 => Extension::Ninth,
        3 => Extension::Sus2,
        4 => Extension::Sus4,
        5 => Extension::Add9,
        _ => Extension::Triad,
    }
}

/// The pattern of `pattern_index` in `song`, for tests and hosts building a target.
pub fn pattern_of<'a>(song: &'a Song, pattern_index: i32) -> Option<&'a Pattern> {
    if pattern_index >= 0 && (pattern_index as usize) < song.patterns.len() {
        Some(&song.patterns[pattern_index as usize])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Clip;
    use lynx_core::song::ScaleHighlight;
    use modal_helper::Quality;

    const BAR: i64 = 4 * 480;

    fn note(key: i32, start: i64, channel: i32) -> Note {
        Note { key, start, length: BAR, channel, velocity: 0.5, ..Note::default() }
    }

    fn add_chord(pattern: &mut Pattern, root: i32, intervals: &[i32], at: i64, channel: i32) -> Vec<i32> {
        let mut out = Vec::new();
        for &iv in intervals {
            pattern.notes.edit().push(note(root + iv, at, channel));
            out.push(pattern.notes.size() as i32 - 1);
        }
        out
    }

    fn maj(p: &mut Pattern, root: i32, at: i64) -> Vec<i32> {
        add_chord(p, root, &[0, 4, 7], at, 0)
    }

    fn song_with_c_f_dm7() -> (Song, Target) {
        let mut song = Song::default();
        let mut pattern = Pattern::default();
        maj(&mut pattern, 60, 0);
        maj(&mut pattern, 65, BAR);
        let selected = add_chord(&mut pattern, 62, &[0, 3, 7, 10], 2 * BAR, 0);
        song.patterns.push(pattern);
        (song, Target { pattern: 0, channel: 0, selected, editor_scale: None })
    }

    fn panel() -> Panel {
        Panel::new(Look::Fl, Vec::new())
    }

    fn is_c_ionian(p: &Panel) -> bool {
        p.result.valid && p.result.key == Scale { tonic: 0, mode: Mode::Ionian }
    }

    // ChordKey190tyTests.inc: chordkey190ty_issue369_c_f_dm7_is_c_major_ii7 (through the panel)
    #[test]
    fn issue369_progression_reads_c_major_ii7() {
        let (song, target) = song_with_c_f_dm7();
        let mut p = panel();
        p.compute(&song, &target, true);
        assert!(is_c_ionian(&p), "{:?}", p.result.key);
        assert_eq!(p.result.context_chords, 2);
        assert_eq!(modal_helper::numeral(&p.result.key, p.result.chord.root, p.result.quality), "ii");
        assert_eq!(modal_helper::numeral_figure(&p.result.key, &p.result.chord, p.result.quality), "ii7");
        assert!(p.result.runner_up.is_some() && p.result.score > p.result.runner_up_score);
        assert!(!p.keys.is_empty());
        assert_eq!(p.keys[0].scale, Scale { tonic: 0, mode: Mode::Aeolian });
        assert!(!p.chords.is_empty());
        assert_eq!(p.chords[0].numeral, "iv");
        assert_eq!(p.chords[0].chord.root, 5);
        assert_eq!(p.chords[0].movement.up, 3);
        // the header's "the selected chord's root" keeps the helper's first rule: D as the tonic, Dm7 = i7
        p.set_tonic_from_chord(&song, &target, true);
        assert_eq!(p.result.key.tonic, 2);
        assert!(p.result.forced_tonic);
        assert_eq!(modal_helper::numeral_figure(&p.result.key, &p.result.chord, p.result.quality), "i7");
    }

    // ChordKey190tyTests.inc: the hinted margin, and the minor-key / mixolydian readings
    #[test]
    fn hint_widens_the_margin_and_minor_reads() {
        let (song, mut target) = song_with_c_f_dm7();
        let mut p = panel();
        p.compute(&song, &target, true);
        let plain_margin = p.result.score - p.result.runner_up_score;
        target.editor_scale = Some(KeyHint::new(0, vec![0, 2, 4, 5, 7, 9, 11]));
        p.compute(&song, &target, true);
        assert!(is_c_ionian(&p) && p.result.hinted);
        assert!(p.result.score - p.result.runner_up_score > plain_margin);
        assert_eq!(p.hint_source(), HintSource::PianoRollScale);

        // Am Dm E7: A minor, E7 = V7
        let mut song = Song::default();
        let mut pattern = Pattern::default();
        add_chord(&mut pattern, 57, &[0, 3, 7], 0, 0);
        add_chord(&mut pattern, 62, &[0, 3, 7], BAR, 0);
        let selected = add_chord(&mut pattern, 64, &[0, 4, 7, 10], 2 * BAR, 0);
        song.patterns.push(pattern);
        let target = Target { pattern: 0, channel: 0, selected, editor_scale: None };
        let mut p = panel();
        p.compute(&song, &target, true);
        assert_eq!(p.result.key, Scale { tonic: 9, mode: Mode::Aeolian });
        assert_eq!(modal_helper::numeral_figure(&p.result.key, &p.result.chord, p.result.quality), "V7");
    }

    // ChordHelper.cpp compute(): the hint sources in order (round 190ty)
    #[test]
    fn hint_sources_pattern_editor_playlist_project() {
        let major = keys::fl_scale_named("Major (Ionian)");
        let minor = keys::fl_scale_named("Minor Natural (Aeolian)");
        let key_state = |root: i32, scale: i32| keyregions::State { kind: StateKind::Key, value: RegionKey { root, fl_scale: scale } };

        // a pattern key marker wins over everything else
        let (mut song, target) = song_with_c_f_dm7();
        keyregions::add_key_marker(&mut song.patterns[0], 0, key_state(0, major));
        let mut p = panel();
        p.compute(&song, &target, true);
        assert_eq!(p.hint_source(), HintSource::PatternMarker);
        assert_eq!(p.hint.as_ref().unwrap().tonic, 0);
        assert_eq!(p.hint.as_ref().unwrap().steps, vec![0, 2, 4, 5, 7, 9, 11]);

        // a "Black notes" pattern marker: no hint at all, even with an editor scale set
        let (mut song, target) = song_with_c_f_dm7();
        keyregions::add_key_marker(&mut song.patterns[0], 0, keyregions::State { kind: StateKind::None, value: RegionKey::default() });
        let mut target2 = target.clone();
        target2.editor_scale = Some(KeyHint::new(0, vec![0, 2, 4, 5, 7, 9, 11]));
        let mut p = panel();
        p.compute(&song, &target2, true);
        assert_eq!(p.hint_source(), HintSource::None);
        assert!(p.hint.is_none());

        // the editor's scale, then a Playlist marker over the clip, then the project key
        let (mut song, target) = song_with_c_f_dm7();
        song.scale_highlight = ScaleHighlight { scale: major, root: 7 };
        song.playlist.edit().push(Clip { kind: ClipKind::Pattern, pattern: 0, start: 10_000, offset: 0, length: 20_000, ..Clip::default() });
        let from = 2 * BAR;
        song.markers().push(keyregions::key_marker(10_000 + from, key_state(5, minor)));
        let mut with_editor = target.clone();
        with_editor.editor_scale = Some(KeyHint::new(0, vec![0, 2, 4, 5, 7, 9, 11]));
        let mut p = panel();
        p.compute(&song, &with_editor, true);
        assert_eq!(p.hint_source(), HintSource::PianoRollScale);

        let mut p = panel();
        p.compute(&song, &target, true);
        assert_eq!(p.hint_source(), HintSource::PlaylistMarker);
        assert_eq!(p.hint.as_ref().unwrap().tonic, 5);

        // no clip marker in force: the project key (G major here)
        song.markers().clear();
        let mut p = panel();
        p.compute(&song, &target, true);
        assert_eq!(p.hint_source(), HintSource::ProjectKey);
        assert_eq!(p.hint.as_ref().unwrap().tonic, 7);

        // an empty editor hint is no hint: it falls through to the project key
        let mut empty = target.clone();
        empty.editor_scale = Some(KeyHint::default());
        let mut p = panel();
        p.compute(&song, &empty, true);
        assert_eq!(p.hint_source(), HintSource::ProjectKey);
    }

    // ChordHelper.cpp compute(): the FNV cache and the chosen related key surviving a recompute
    #[test]
    fn compute_caches_and_keeps_the_chosen_key() {
        let (song, target) = song_with_c_f_dm7();
        let mut p = panel();
        p.compute(&song, &target, true);
        assert_eq!(p.computations(), 1);
        p.refresh(&song, &target);
        assert_eq!(p.computations(), 1);
        p.compute(&song, &target, true);
        assert_eq!(p.computations(), 2);

        // choose a non-first related key; a forced recompute keeps it chosen
        let chosen = p.keys[2].scale;
        p.select_key_row(2);
        assert_eq!(p.keys[p.key_row as usize].scale, chosen);
        let first_chords = p.chords.clone();
        p.compute(&song, &target, true);
        assert_eq!(p.keys[p.key_row as usize].scale, chosen);
        assert_eq!(p.chords, first_chords);
        // out-of-range rows are ignored
        let before = p.key_row;
        p.select_key_row(99);
        p.select_key_row(-1);
        assert_eq!(p.key_row, before);
    }

    // KeyRegions190nuTests.inc: keys190nu_chord_helper_favourites (through the panel)
    #[test]
    fn pinned_keys_and_chords_float_first() {
        let mut song = Song::default();
        let mut pattern = Pattern::default();
        let selected = add_chord(&mut pattern, 60, &[0, 4, 7], 0, 0);
        song.patterns.push(pattern);
        let target = Target { pattern: 0, channel: 0, selected, editor_scale: None };
        let mut p = panel();
        p.compute(&song, &target, true);
        assert_eq!(p.result.key, Scale { tonic: 0, mode: Mode::Ionian });
        // C major's first borrowed chord is iv (Fm): the measured favourite id
        assert_eq!(modal_helper::favourite_id_chord(&p.result.key, &p.chords[0]), "C:maj:5:1");
        assert_eq!(p.chords[0].quality, Quality::Minor);

        // pin the third related key: with Pinned first it floats to row 0 on the recompute
        let pinned_scale = p.keys[2].scale;
        let pinned_id = modal_helper::favourite_id_key(&p.result.key, &p.keys[2]);
        p.toggle_pin_key(&song, &target, 2);
        assert!(p.favourites.contains(&pinned_id));
        assert_eq!(p.keys[0].scale, pinned_scale);
        assert!(p.is_pinned_key(0));
        // pinning it again unpins it (and the rank-1 key is row 0 again)
        p.toggle_pin_key(&song, &target, 0);
        assert!(!p.favourites.contains(&pinned_id));

        // pin the third borrowed chord
        let chord_id = modal_helper::favourite_id_chord(&p.result.key, &p.chords[2]);
        p.toggle_pin_chord(&song, &target, 2);
        assert!(p.is_pinned_chord(0));
        assert_eq!(modal_helper::favourite_id_chord(&p.result.key, &p.chords[0]), chord_id);

        // Pinned first off: only highlighted, the ranked order is back
        let ranked = p.chords.iter().map(|b| (b.chord.root, b.quality)).collect::<Vec<_>>();
        p.set_pinned_first(&song, &target, false);
        let at = p.chords.iter().position(|b| modal_helper::favourite_id_chord(&p.result.key, b) == chord_id).unwrap();
        assert_eq!(at, 2);
        assert!(p.is_pinned_chord(at as i32));
        let _ = ranked;

        // the same relationship in G major is the same favourite (no fixed key)
        let mut song = Song::default();
        let mut pattern = Pattern::default();
        let selected = add_chord(&mut pattern, 67, &[0, 4, 7], 0, 0);
        song.patterns.push(pattern);
        let target = Target { pattern: 0, channel: 0, selected, editor_scale: None };
        let mut p = panel();
        p.compute(&song, &target, true);
        p.favourites = vec![chord_id.clone()];
        assert!(!p.chords.is_empty());
        let _ = p.chords[0].clone();
        p.compute(&song, &target, true);
        assert!(p.is_pinned_chord(0));
    }

    // ChordHelper.cpp insertChordRow()
    #[test]
    fn inserting_a_chord_appends_it_after_the_selection() {
        let mut song = Song::default();
        let mut pattern = Pattern::default();
        pattern.length_ticks = 100;
        let selected = add_chord(&mut pattern, 60, &[0, 4, 7], 0, 0);
        song.patterns.push(pattern);
        let target = Target { pattern: 0, channel: 0, selected, editor_scale: None };
        let mut p = panel();
        p.compute(&song, &target, true);
        let voiced = p.voiced_chord(0);
        assert!(!voiced.is_empty());
        let before = song.patterns[0].notes.size();

        let fresh = p.insert_chord_row(&mut song, &target, 0).expect("insert works");
        assert_eq!(fresh.len(), voiced.len());
        assert_eq!(fresh[0] as usize, before);
        let notes = &song.patterns[0].notes;
        assert_eq!(notes.size(), before + voiced.len());
        for (i, &k) in fresh.iter().zip(&voiced) {
            let n = &notes[*i as usize];
            assert_eq!(n.key, k);
            assert_eq!(n.start, BAR);
            assert_eq!(n.length, BAR);
            assert_eq!(n.channel, 0);
            assert_eq!(n.velocity, 0.5);
        }
        // the pattern grew to its notes
        assert_eq!(song.patterns[0].length_ticks, 0);
        // and the panel recomputed on the inserted chord
        assert_eq!(p.current_keys, voiced);

        // bad rows and an empty selection insert nothing
        let count = song.patterns[0].notes.size();
        assert!(p.insert_chord_row(&mut song, &target, 99).is_none());
        let empty = Target { pattern: 0, channel: 0, selected: vec![], editor_scale: None };
        assert!(p.insert_chord_row(&mut song, &empty, 0).is_none());
        assert_eq!(song.patterns[0].notes.size(), count);
    }

    // ChordHelper.cpp startPreview/timerCallback/stopPreview
    #[test]
    fn preview_plays_the_move_then_stops_clean() {
        let (song, target) = song_with_c_f_dm7();
        let mut p = panel();
        p.compute(&song, &target, true);
        assert!(!p.chords.is_empty());
        p.start_preview(0);
        assert!(p.preview_running());
        let voiced = p.voiced_chord(0);

        for _ in 0..8 {
            p.timer_tick(&target);
        }
        // the selected chord is sounding at 0.75
        let ons: Vec<_> = p.sink().iter().filter(|e| e.3).cloned().collect();
        assert_eq!(ons.len(), target.selected.len());
        assert!(ons.iter().all(|e| e.2 == 0.75 && e.1 >= 0 && e.1 <= 127));

        for _ in 0..14 {
            p.timer_tick(&target);
        }
        // every selected note got its off, the borrowed chord is sounding
        let offs = p.sink().iter().filter(|e| !e.3).count();
        assert_eq!(offs, target.selected.len());
        let on_keys: Vec<i32> = p.sink().iter().filter(|e| e.3).skip(target.selected.len()).map(|e| e.1).collect();
        assert_eq!(on_keys, voiced);

        for _ in 0..24 {
            p.timer_tick(&target);
        }
        assert!(!p.preview_running());
        // every on matched by exactly one off, same channel and key
        let mut on: Vec<(i32, i32)> = p.sink().iter().filter(|e| e.3).map(|e| (e.0, e.1)).collect();
        let mut off: Vec<(i32, i32)> = p.sink().iter().filter(|e| !e.3).map(|e| (e.0, e.1)).collect();
        on.sort();
        off.sort();
        assert_eq!(on, off);

        // audition off: nothing starts; a stopped preview sends no second wave of offs
        p.set_audition(false);
        let sent = p.sink().len();
        p.start_preview(0);
        assert!(!p.preview_running());
        p.stop_preview();
        assert_eq!(p.sink().len(), sent);
    }

    // ChordHelper.cpp selectedKeys()
    #[test]
    fn selected_keys_skip_muted_other_channels_and_bad_indices() {
        let mut song = Song::default();
        let mut pattern = Pattern::default();
        let a = add_chord(&mut pattern, 60, &[0, 4, 7], 0, 0);
        let mut muted = note(72, 0, 0);
        muted.muted = true;
        pattern.notes.edit().push(muted);
        let muted_i = pattern.notes.size() as i32 - 1;
        pattern.notes.edit().push(note(65, 0, 1));
        let other_i = pattern.notes.size() as i32 - 1;
        song.patterns.push(pattern);
        let mut selected = a.clone();
        selected.push(muted_i);
        selected.push(other_i);
        selected.push(99);
        selected.push(-1);
        selected.push(a[0]); // a duplicate
        let target = Target { pattern: 0, channel: 0, selected, editor_scale: None };
        assert_eq!(selected_keys(&song, &target), vec![60, 64, 67]);
        let bad = Target { pattern: 5, channel: 0, selected: vec![0], editor_scale: None };
        assert!(selected_keys(&song, &bad).is_empty());
    }

    // ChordHelper.cpp texts (keyText/signatureText/chordText/movementText/detailText/hintText)
    #[test]
    fn row_texts_match_the_cpp_strings() {
        let (song, mut target) = song_with_c_f_dm7();
        target.editor_scale = Some(KeyHint::new(0, vec![0, 2, 4, 5, 7, 9, 11]));
        let mut p = panel();
        p.compute(&song, &target, true);
        assert_eq!(p.key_text(Scale { tonic: 0, mode: Mode::Ionian }), "C major");
        assert_eq!(p.key_text(Scale { tonic: 9, mode: Mode::Aeolian }), "A minor");
        assert_eq!(p.key_text(Scale { tonic: 2, mode: Mode::Dorian }), "D Dorian");
        assert_eq!(p.signature_text(Scale { tonic: 0, mode: Mode::Ionian }), "No sharps or flats");
        assert_eq!(p.signature_text(Scale { tonic: 7, mode: Mode::Ionian }), "1 sharp (F\u{266f})");
        assert_eq!(p.signature_text(Scale { tonic: 5, mode: Mode::Ionian }), "1 flat (B\u{266d})");
        assert_eq!(p.hint_text(), " \u{b7} with the scale C Major");

        // Dm9's borrowed iv from C: Fm
        let b = &p.chords[0];
        assert_eq!(p.chord_text(b), "Fm");
        assert_eq!(p.movement_text(b), "Up a Minor 3rd (or down a Major 6th)");

        // a plain C-major selection: detail and mood of its iv
        let mut song = Song::default();
        let mut pattern = Pattern::default();
        let selected = add_chord(&mut pattern, 60, &[0, 4, 7], 0, 0);
        song.patterns.push(pattern);
        let target = Target { pattern: 0, channel: 0, selected, editor_scale: None };
        let mut p = panel();
        p.compute(&song, &target, true);
        let b = p.chords[0].clone();
        assert_eq!(p.detail_text(&b), "major \u{2192} minor  \u{b7}  1 common tone");
        let mood = p.mood_text(&b);
        assert!(mood.chars().next().is_some_and(|c| c.is_uppercase()), "{mood}");
        assert!(!mood.is_empty());

        // a tritone movement and a same-root movement
        let mut tritone = b.clone();
        tritone.movement = modal_helper::movement(0, 6);
        assert_eq!(p.movement_text(&tritone), "A tritone up or down");
        let mut same = b.clone();
        same.movement = modal_helper::movement(0, 0);
        assert_eq!(p.movement_text(&same), "Same root");
    }

    // ChordHelper.cpp geometry + mouseWheelMove/mouseMove dispatch areas
    #[test]
    fn geometry_areas_rows_and_side_items() {
        assert_eq!(preferred_size_with(Look::Fl, false), (980, 470));
        assert_eq!(preferred_size_with(Look::Live, false), (940, 400));
        assert_eq!(preferred_size_with(Look::Simple, false), (1060, 500));
        assert_eq!(preferred_size_with(Look::Simple, true), (1060, 560));
        assert_eq!(look_now(Style::ClipLaunch, true), Look::Live);
        assert_eq!(look_now(Style::ClipLaunch, false), Look::Fl);
        assert_eq!(look_now(Style::Simple, true), Look::Simple);
        assert_eq!(look_now(Style::Pattern, true), Look::Fl);
        assert_eq!(metrics_with(Look::Live, false), Metrics { row_h: 32, head_h: 17, gap: 2, radius: 0.0 });
        assert_eq!(metrics_with(Look::Simple, true).row_h, 50);

        let (song, target) = song_with_c_f_dm7();
        let mut p = panel();
        p.set_size(980, 470);
        p.compute(&song, &target, true);
        let m = p.metrics();
        assert_eq!((m.row_h, m.head_h, m.gap), (40, 22, 8));
        let header = p.header_area();
        assert_eq!((header.x, header.y, header.w, header.h), (8, 8, 964, 36));
        let keys = p.keys_area();
        assert_eq!((keys.x, keys.y, keys.w), (8, 52, 290));
        let side = p.side_area();
        assert_eq!((side.x, side.w), (836, 136));
        let chords = p.chords_area();
        assert_eq!(chords.x, keys.x + keys.w + m.gap);
        assert_eq!(chords.x + chords.w, side.x - m.gap);
        assert_eq!(p.hint_area().h, 24);
        assert_eq!(p.pinned_box().w, 130);
        // row 0 of each list sits under its head row
        assert_eq!(p.key_row_at(keys.x + 4, keys.y + m.head_h + 4), 0);
        assert_eq!(p.key_row_at(keys.x + 4, keys.y + 4), -1);
        assert_eq!(p.chord_row_at(chords.x + 4, chords.y + m.head_h + 4), 0);
        assert_eq!(p.key_row_at(0, 0), -1);
        // side items: inversions 0..4, extensions 10..
        assert_eq!(p.side_item_at(side.x + 4, side.y + m.head_h + 4), 0);
        assert_eq!(p.side_item_at(side.x + 4, side.y + m.head_h + 22 + 4), 1);
        assert!(p.side_item_at(side.x + 4, side.y + m.head_h + 5 * 22 + 8 + m.head_h + 4) >= 10);
        // chips
        assert_eq!(p.key_chip().x, header.x + 44);
        assert_eq!(p.mode_chip().x, p.key_chip().x + p.key_chip().w + 54);
        assert_eq!(p.audition_box().x, header.x + header.w - 150);
        // demo cells: row 0 col 1 is the second key row, clipped to the area
        let cell = p.demo_cell_bounds(0, 1);
        assert_eq!(cell.y, keys.y + m.head_h + m.row_h);
        assert_eq!(p.demo_cell_bounds(2, 0), Rect::default());
        assert_eq!(p.demo_cell_bounds(0, 9999), Rect::default());
    }

    // ChordHelper.cpp mouseDown/mouseMove/mouseWheelMove dispatch
    #[test]
    fn presses_dispatch_in_cpp_order() {
        let (mut song, target) = song_with_c_f_dm7();
        let mut p = panel();
        p.set_size(980, 470);
        p.compute(&song, &target, true);

        let kc = p.key_chip();
        assert_eq!(p.mouse_down(&mut song, &target, kc.x + 2, kc.y + 2), Press::KeyMenu);
        let mc = p.mode_chip();
        assert_eq!(p.mouse_down(&mut song, &target, mc.x + 2, mc.y + 2), Press::ModeMenu);

        let ab = p.audition_box();
        assert_eq!(p.mouse_down(&mut song, &target, ab.x + 2, ab.y + 2), Press::Audition(false));
        assert!(!p.preview_running());
        assert_eq!(p.mouse_down(&mut song, &target, ab.x + 2, ab.y + 2), Press::Audition(true));

        // a key row selects the key; a side item sets the inversion
        let keys = p.keys_area();
        let y = keys.y + p.head_height() + 4;
        assert_eq!(p.mouse_down(&mut song, &target, keys.x + 4, y), Press::KeyRow(0));
        let side = p.side_item(1);
        assert_eq!(p.mouse_down(&mut song, &target, side.x + 2, side.y + 2), Press::Inversion(Inversion::Root));

        // hovering a chord row starts its preview, leaving stops it
        let chords_area = p.chords_area();
        let cy = chords_area.y + p.head_height() + 4;
        p.mouse_move(chords_area.x + 4, cy);
        assert_eq!(p.hovered_chord(), 0);
        assert!(p.preview_running());
        p.mouse_exit();
        assert_eq!(p.hovered_chord(), -1);
        assert!(!p.preview_running());

        // the wheel scrolls the list under the mouse, clamped at both ends
        for _ in 0..100 {
            p.mouse_wheel(keys.x + 4, y, -1.0);
        }
        assert!(p.key_scroll() > 0);
        for _ in 0..200 {
            p.mouse_wheel(keys.x + 4, y, 1.0);
        }
        assert_eq!(p.key_scroll(), 0);

        // clicking a chord row's star pins it instead of inserting
        let star = p.star_of(p.chords_area(), 0, p.chord_scroll());
        assert_eq!(p.mouse_down(&mut song, &target, star.x + 2, star.y + 2), Press::PinChord(0));
        assert!(p.is_pinned_chord(0));
    }

    // ChordHelper.cpp showModeMenu order / showKeyMenu tonic names
    #[test]
    fn mode_menu_order_is_best_first_and_tonics_are_spelled() {
        let (song, target) = song_with_c_f_dm7();
        let mut p = panel();
        p.compute(&song, &target, true);
        let order = p.mode_menu_order();
        assert_eq!(order.len(), 7);
        let mut uniq = order.clone();
        uniq.sort_by_key(|m| *m as usize);
        uniq.dedup();
        assert_eq!(uniq.len(), 7);
        let scores: Vec<f64> = order.iter().map(|m| p.result.mode_score[*m as usize]).collect();
        assert!(scores.windows(2).all(|w| w[0] >= w[1]));
        let names = p.tonic_names();
        assert_eq!(names.len(), 12);
        assert_eq!(names[0], "C");
    }
}
