//! Port of the pure parts of `src/ui/LoopBrowserParts.inc` (included at the end of
//! `src/ui/BrowserComponent.cpp`, inside `namespace lynx`): the Loop Browser members of
//! `BrowserComponent` — the loop-lengths queue (`LoopLengths`), `simpleLoopDetail`,
//! `describeLoops`, the `loopsAnswered` pipeline, `applyLoopFilter`'s row/status composition,
//! `loopPlaces` / `loopPlaceName` and the loop setters' clamps and toggles.
//!
//! Staying in the host, as in the C++:
//! - `LoopLengths`' low-priority thread and its audio-format reader: the host pops paths with
//!   [`LoopLengths::pop_next`], reads each file's length and hands it back with
//!   [`LoopLengths::complete`], whose return says whether to send the (coalesced) change message.
//! - `factoryloops::loops()` / `factoryloops::itemOf`: LYNX's own loops come in as data
//!   (`factory_loops`) and a predicate (`is_factory`).
//! - The tag store (`tagStore()`): the names a path's tags resolve to come in as `tag_names_of`.
//! - The search service, the results tree (`updateDetails`, `setNodes`), the loop-analysis
//!   service (`loopInfoShared()`): the analysis answer comes in as [`Analysis`]; the widget and
//!   menu callbacks stay in the host (only their tick/clamp decisions are ported here).
//! `tr(...)` texts are the English source strings, as elsewhere in this crate.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use lynx_core::preset_cycle::compare_natural;
use lynx_ui_b::browser::view::RootKind;

use crate::browser_places::{tab_shows_root, Tab};
#[allow(unused_imports)] // ALL_TYPES is used by the tests through `super::*`
use crate::loop_keywords::{
    describe, find, key_text, keyword_counts, loop_bars, matches, tempo_bounds, tempo_ranges, tempo_text, type_of,
    Category, Filter, LoopInfo, Scale, TempoRange, ALL_TYPES, AUDIO, MIDI, PATTERN,
};

/// `BrowserComponent.cpp`'s `maxLoops`: the files the Loop Browser describes at most.
pub const MAX_LOOPS: i32 = 20000;

/// `loopsAnswered` analyses at most this many loops whose name gives no tempo or key.
pub const MAX_UNKNOWN_ANALYSE: usize = 2000;

/// `LoopLengths::run`: a change message is sent every this many read files (and at the end of
/// the queue).
pub const LENGTH_NOTICE_BATCH: i32 = 32;

// --- LoopLengths (the queue half) ------------------------------------------------------------------

/// The loop lengths' read queue (`LoopLengths`): paths whose length (seconds) is known, the
/// queued set (known or wait­ing), and the FIFO of paths still to read.
#[derive(Clone, Debug, Default)]
pub struct LoopLengths {
    known: HashMap<String, f64>,
    queued: HashSet<String>,
    todo: VecDeque<String>,
    since_notice: i32,
}

impl LoopLengths {
    pub fn new() -> LoopLengths {
        LoopLengths::default()
    }

    /// `seconds`: the file's length in seconds; -1 = not read yet (call `request`), 0 = unreadable.
    pub fn seconds(&self, path: &str) -> f64 {
        self.known.get(path).copied().unwrap_or(-1.0)
    }

    /// `request`: queues the paths not known or queued yet, in order. Returns how many were newly
    /// queued (the host starts the reader thread when this is non-zero and no reader is running).
    pub fn request(&mut self, paths: &[String]) -> usize {
        let mut newly = 0;
        for p in paths {
            if !self.known.contains_key(p) && self.queued.insert(p.clone()) {
                self.todo.push_back(p.clone());
                newly += 1;
            }
        }
        newly
    }

    /// Whether `path` is queued (waiting or being read).
    pub fn is_queued(&self, path: &str) -> bool {
        self.queued.contains(path)
    }

    /// The next path for the reader thread to read, in request order.
    pub fn pop_next(&mut self) -> Option<String> {
        self.todo.pop_front()
    }

    /// The reader's answer for one path: records the length (0 = unreadable) and un-queues it.
    /// Returns whether to send the change message: at the end of the queue, or every
    /// [`LENGTH_NOTICE_BATCH`] files (`last || ++sinceNotice >= 32`, with the counter reset on
    /// every notice, as in the C++).
    pub fn complete(&mut self, path: &str, secs: f64) -> bool {
        self.known.insert(path.to_string(), secs);
        self.queued.remove(path);
        let last = self.todo.is_empty();
        let notify = last || {
            self.since_notice += 1;
            self.since_notice >= LENGTH_NOTICE_BATCH
        };
        if notify {
            self.since_notice = 0;
        }
        notify
    }
}

// --- simpleLoopDetail / loopLengthsArrived ---------------------------------------------------------

/// `BrowserComponent::simpleLoopDetail`: a Simple-layout loop row's detail — "4 bars · Synth ·
/// Moody, Bright · 149bpm · B" (BandLab's shape): the length in bars at the loop's own tempo once
/// read, then its instrument and up to two moods (its keywords), then tempo and key.
///
/// `length_seconds` is `LoopLengths::seconds(path)` (-1: not read yet); `is_factory` is
/// `factoryloops::itemOf(path) != nullptr`, which suppresses the length (a LYNX loop's row is
/// built by the host). Returns the text (`" "` when there is nothing to say) and whether the
/// length is still pending. Keyword labels are the untranslated `tr(k->label)` source strings.
pub fn simple_loop_detail(info: &LoopInfo, is_factory: bool, length_seconds: f64) -> (String, bool) {
    let mut parts: Vec<String> = Vec::new();
    let mut moods: Vec<&str> = Vec::new();
    let mut instrument = "";
    let mut length_pending = false;
    if info.tempo > 0.0 && !is_factory {
        if length_seconds < 0.0 {
            length_pending = true;
        } else if loop_bars(length_seconds, info.tempo, 4) > 0 {
            let bars = loop_bars(length_seconds, info.tempo, 4);
            parts.push(if bars == 1 { "1 bar".to_string() } else { format!("{bars} bars") });
        }
    }
    for id in &info.keywords {
        if let Some(k) = find(id) {
            if k.category == Category::Instrument && instrument.is_empty() && !k.id.starts_with("all ") {
                instrument = k.label;
            } else if k.category == Category::Descriptor && moods.len() < 2 {
                moods.push(k.label);
            }
        }
    }
    if !instrument.is_empty() {
        parts.push(instrument.to_string());
    }
    if !moods.is_empty() {
        parts.push(moods.join(", "));
    }
    let tempo = tempo_text(info);
    let key = key_text(info);
    if !tempo.is_empty() {
        parts.push(format!("{tempo}bpm"));
    }
    if !key.is_empty() {
        parts.push(key);
    }
    if parts.is_empty() {
        (" ".to_string(), length_pending)
    } else {
        (parts.join(" · "), length_pending)
    }
}

/// One listed loop row's data as `applyLoopFilter` builds it (the host's tree node carries more:
/// its file, icon and -- for a factory loop -- the factory item's own look).
#[derive(Clone, Debug, PartialEq)]
pub struct LoopRow {
    pub path: String,
    /// The detail text under the file name. For a factory row this is unused as built here (the
    /// host's factory item fills its node), except that `loopLengthsArrived` may replace it.
    pub detail: String,
    /// A LYNX loop (`factoryloops::itemOf`), listed through the factory item instead of a plain file row.
    pub factory: bool,
}

/// `BrowserComponent::loopLengthsArrived`: the lengths that just arrived refresh the listed rows
/// in place. Returns how many rows changed. Guarded exactly as in the C++ (panel hidden, layout
/// not Simple, or no results view: nothing happens); the by-path map keeps the first info per
/// path (the C++ `emplace`) among the tempo-known loops; a row whose recomputed detail is still
/// pending, or unchanged, is left alone.
pub fn loop_lengths_arrived(
    rows: &mut [LoopRow],
    infos: &[LoopInfo],
    loops_shown: bool,
    simple_layout: bool,
    has_results: bool,
    is_factory: impl Fn(&str) -> bool,
    lengths: &LoopLengths,
) -> usize {
    if !loops_shown || !simple_layout || !has_results {
        return 0;
    }
    let mut by_path: HashMap<&str, &LoopInfo> = HashMap::new();
    for info in infos {
        if info.tempo > 0.0 {
            by_path.entry(info.path.as_str()).or_insert(info);
        }
    }
    let mut changed = 0;
    for row in rows.iter_mut() {
        if row.path.is_empty() {
            continue;
        }
        let Some(&info) = by_path.get(row.path.as_str()) else {
            continue;
        };
        let (detail, pending) = simple_loop_detail(info, is_factory(&info.path), lengths.seconds(&info.path));
        if pending || detail == row.detail {
            continue;
        }
        row.detail = detail;
        changed += 1;
    }
    changed
}

// --- describeLoops ---------------------------------------------------------------------------------

/// `describeLoops` (static, in `LoopBrowserParts.inc`): each listed file that is a loop
/// (`loopkeys::typeOf` of its name), described with the words below its root (the user's own
/// folder names above the root don't count). `factory` is `loopkeys::factoryKeywords`.
pub fn describe_loops(paths: &[String], root_paths: &[&str], factory: impl Fn(&str) -> Vec<String>) -> Vec<LoopInfo> {
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let file_name = match path.rfind(['/', '\\']) {
            Some(slash) => &path[slash + 1..],
            None => path.as_str(),
        };
        if type_of(file_name) == 0 {
            continue;
        }
        let mut below = path.as_str();
        for root in root_paths {
            if path.len() > root.len() && path.starts_with(root) {
                if let Some(rest) = path.get(root.len() + 1..) {
                    below = rest;
                }
                break;
            }
        }
        out.push(describe(path, below, &[], &factory(path)));
    }
    out
}

/// The tag-store half of `loopsAnswered`: the keywords a tag gives a loop (the tag's keyword and
/// the ones it implies) join the loop's keywords.
pub fn add_tag_keywords(info: &mut LoopInfo, tag_names: &[String]) {
    for name in tag_names {
        if let Some(k) = find(name) {
            info.keywords.insert(k.id.to_string());
            for a in k.also {
                info.keywords.insert(a.to_string());
            }
        }
    }
}

/// The loops `loopsAnswered` asks the analysis service about: tempo or key not known from the
/// name, not a LYNX loop, at most [`MAX_UNKNOWN_ANALYSE`] of them, in listing order.
pub fn unknown_loops(infos: &[LoopInfo], is_factory: impl Fn(&str) -> bool) -> Vec<String> {
    let mut unknown = Vec::new();
    for info in infos {
        if (!(info.tempo > 0.0) || info.key_root < 0) && !is_factory(&info.path) && unknown.len() < MAX_UNKNOWN_ANALYSE {
            unknown.push(info.path.clone());
        }
    }
    unknown
}

/// `factoryLoopsShown` (static): LYNX's own beats and sounds are listed under Show All in the
/// Simple layout only.
pub fn factory_loops_shown(place_index: i32, simple_layout: bool) -> bool {
    place_index < 0 && simple_layout
}

/// The answer `loopsAnswered` produces from one search result: the loops to list (LYNX's own
/// appended where shown, the user's tag keywords merged in, natural name order), the paths to
/// analyse, and the answer / truncated state the status line reads. `None` when the answer is
/// stale (`id != loopSearchId`) or the panel is hidden — the C++ early return. `ready` is
/// `!partial` (`loopsAnswer`).
pub struct AnsweredLoops {
    pub infos: Vec<LoopInfo>,
    pub unknown: Vec<String>,
    pub ready: bool,
    pub truncated: bool,
}

pub fn answer_loop_search(
    id: u64,
    current_id: u64,
    loops_shown: bool,
    mut infos: Vec<LoopInfo>,
    partial: bool,
    truncated: bool,
    place_index: i32,
    simple_layout: bool,
    factory_loops: Vec<LoopInfo>,
    tag_names_of: impl Fn(&str) -> Vec<String>,
    is_factory: impl Fn(&str) -> bool,
) -> Option<AnsweredLoops> {
    if id != current_id || !loops_shown {
        return None;
    }
    if factory_loops_shown(place_index, simple_layout) {
        infos.extend(factory_loops);
    }
    for info in infos.iter_mut() {
        let names = tag_names_of(&info.path);
        if !names.is_empty() {
            add_tag_keywords(info, &names);
        }
    }
    // std::stable_sort by juce::String::compareNatural on the name
    infos.sort_by(|a, b| {
        let ord = compare_natural(&a.name, &b.name);
        if ord < 0 {
            Ordering::Less
        } else if ord > 0 {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    });
    let unknown = unknown_loops(&infos, &is_factory);
    Some(AnsweredLoops { infos, unknown, ready: !partial, truncated })
}

// --- loopPlaces / loopPlaceName / the search scope -------------------------------------------------

/// One of the Browser's root folders with its display name and kind (`allRoots` / `allRootNames`
/// / `allRootKinds`, in parallel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamedRoot<'a> {
    pub path: &'a str,
    pub name: &'a str,
    pub kind: RootKind,
}

/// `BrowserComponent::loopPlaces`: the places the Loop Browser lists — the roots this Browser
/// shows (in `shown_roots`, its `roots`) whose kind the SOUNDS tab shows, plus FL's Scores
/// (`flMidi`, the pattern loops), in `all_roots` order.
pub fn loop_places<'a>(all_roots: &[NamedRoot<'a>], shown_roots: &[&str]) -> Vec<&'a str> {
    all_roots
        .iter()
        .filter(|r| shown_roots.contains(&r.path) && (tab_shows_root(Tab::Sounds, r.kind) || r.kind == RootKind::FlMidi))
        .map(|r| r.path)
        .collect()
}

/// `BrowserComponent::loopPlaceName`: the chosen place's root name, or "Show All" (no place
/// chosen, the index out of range, or the place no longer among the roots).
pub fn loop_place_name(place_index: i32, places: &[&str], all_roots: &[NamedRoot<'_>]) -> String {
    if place_index >= 0 && (place_index as usize) < places.len() {
        if let Some(root) = all_roots.iter().find(|r| r.path == places[place_index as usize]) {
            return root.name.to_string();
        }
    }
    "Show All".to_string()
}

/// The scope `runLoopSearch` searches (before the host's `withMerged`): the chosen place alone,
/// or every loop place.
pub fn loop_search_scope<'a>(places: &[&'a str], place_index: i32) -> Vec<&'a str> {
    if place_index >= 0 && (place_index as usize) < places.len() {
        vec![places[place_index as usize]]
    } else {
        places.to_vec()
    }
}

// --- The loop setters' decisions ---------------------------------------------------------------------

/// What `setLoopsShown` does beyond repainting (the repaints, `resized()`, the searches and
/// `savePrefs()` stay in the host): showing hides the tags panel (one filter panel at a time);
/// hiding clears `loopInfos` / `loopCounts` and `loopsAnswer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopsShownEffects {
    pub hide_tags_panel: bool,
    pub clear_infos: bool,
    pub clear_answer: bool,
    pub run_loop_search: bool,
    pub run_plain_search: bool,
}

/// `BrowserComponent::setLoopsShown`'s state change (`None`: already in that state, the C++ early
/// return — no searches, no save).
pub fn set_loops_shown(current: bool, shown: bool) -> Option<LoopsShownEffects> {
    if shown == current {
        return None;
    }
    Some(LoopsShownEffects {
        hide_tags_panel: shown,
        clear_infos: !shown,
        clear_answer: !shown,
        run_loop_search: shown,
        run_plain_search: !shown,
    })
}

/// `setLoopCategories`: `juce::jlimit (1, 7, mask)`.
pub fn clamped_loop_categories(mask: i32) -> i32 {
    mask.clamp(1, 7)
}

/// `setLoopTempoChoice`: `juce::jlimit (0, tempoRanges().size() - 1, choice)`.
pub fn clamped_loop_tempo_choice(choice: i32) -> i32 {
    choice.clamp(0, tempo_ranges().len() as i32 - 1)
}

/// `buildLoopTypesMenu`'s tick toggle: the type flips, but one type at least stays ticked.
pub fn toggled_loop_type(types: i32, bit: i32) -> i32 {
    let next = types ^ bit;
    if next == 0 {
        bit
    } else {
        next
    }
}

/// The type bits the Loop Types menu ticks (`audio` / `midi` / `pattern`), in menu order.
pub const LOOP_TYPE_MENU: [(i32, &str); 3] = [(AUDIO, "Audio Loops"), (MIDI, "MIDI Loops"), (PATTERN, "Pattern Loops")];

/// `buildLoopScaleMenu`'s items, in menu order.
pub const SCALE_MENU: [(Scale, &str); 5] = [
    (Scale::Any, "Any"),
    (Scale::Minor, "Minor"),
    (Scale::Major, "Major"),
    (Scale::Neither, "Neither"),
    (Scale::Both, "Good for Both"),
];

/// `showLoopTempoMenu`'s item text for one range: its label, plus the project tempo in brackets
/// for the near-the-project-tempo range (`juce::String (bpm, 0)` -- no decimals).
pub fn loop_tempo_menu_label(range: &TempoRange, bpm: f64) -> String {
    let mut name = range.label.to_string();
    if range.min < 0.0 {
        name.push_str(&format!(" ({:.0} BPM)", bpm));
    }
    name
}

// --- applyLoopFilter ---------------------------------------------------------------------------------

/// What the loop analysis (`loopInfoShared()`, `ui/LoopInfo`) knows of one file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Analysis {
    pub bpm: f64,
    /// `isLoop()`: a loop of whole beats, whose tempo is its length's.
    pub is_loop: bool,
    /// The detected key (root 0..11, minor), when the analysis found one.
    pub key: Option<AnalysedKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnalysedKey {
    pub root: i32,
    pub minor: bool,
}

/// The data `applyLoopFilter` reads (the search box text, the song's tempo and project key, the
/// panel's answer state), apart from the closures.
#[derive(Clone, Copy)]
pub struct LoopFilterInput<'a> {
    /// `loopsShown` (the C++ early return when hidden).
    pub loops_shown: bool,
    pub infos: &'a [LoopInfo],
    /// `loopFilterState` (the menu-picked keywords, scale, types, favourites-only).
    pub filter: &'a Filter,
    /// The search box's text (trimmed here, as in the C++).
    pub search_text: &'a str,
    /// `loopTempo` (already clamped by `setLoopTempoChoice`; `tempo_bounds` guards anyway).
    pub tempo_choice: i32,
    /// `engine.getSong().bpm`.
    pub bpm: f64,
    /// `projectkey::get(song)`'s root, when the project has a key.
    pub project_key_root: Option<i32>,
    /// `loopNearKey`.
    pub near_key: bool,
    /// `layoutstyle::current() == Style::simple`.
    pub simple_layout: bool,
    /// `loopsAnswer` / `loopsTruncated`.
    pub loops_answer: bool,
    pub loops_truncated: bool,
}

/// What `applyLoopFilter` computes: the loop infos with the analysis filled in (the host keeps
/// these as its `loopInfos`), the keyword-button counts, the listed rows (in order), the paths
/// whose Simple-row length is not read yet (the host hands them to `LoopLengths::request`), the
/// empty-list text ("" when rows are listed) and the status line.
#[derive(Clone, Debug, PartialEq)]
pub struct FilteredLoops {
    pub infos: Vec<LoopInfo>,
    pub counts: BTreeMap<String, i32>,
    pub rows: Vec<LoopRow>,
    pub unread: Vec<String>,
    pub empty_text: String,
    pub status_line: String,
}

/// `BrowserComponent::applyLoopFilter` (the tree, panel repaints and the lengths request stay in
/// the host): composes the effective filter (the trimmed search text, the tempo choice's bounds
/// at the song's tempo, the near-project-key root when asked), fills tempo/key from the analysis
/// where the name says nothing, counts the keyword buttons, and builds the rows -- with the
/// Simple detail, or the Tempo/Key columns detail ("120  ·  Am", or " " when both are unknown;
/// a listed non-factory row always has a file, as in the C++) -- and the status line. A factory
/// loop's row is the host's factory item; here it is only marked.
pub fn apply_loop_filter(
    input: &LoopFilterInput<'_>,
    lengths: &LoopLengths,
    favourite: impl Fn(usize) -> bool,
    analysis: impl Fn(&str) -> Option<Analysis>,
    is_factory: impl Fn(&str) -> bool,
) -> Option<FilteredLoops> {
    if !input.loops_shown {
        return None;
    }
    let mut f = input.filter.clone();
    f.text = input.search_text.trim().to_string();
    let (tempo_min, tempo_max) = tempo_bounds(input.tempo_choice, input.bpm);
    f.tempo_min = tempo_min;
    f.tempo_max = tempo_max;
    if let Some(root) = input.project_key_root {
        if input.near_key {
            f.near_key = root;
        }
    }
    let mut infos: Vec<LoopInfo> = input.infos.to_vec();
    for info in infos.iter_mut() {
        if !(info.tempo > 0.0) || info.key_root < 0 {
            if let Some(r) = analysis(&info.path) {
                if !(info.tempo > 0.0) && r.is_loop {
                    info.tempo = r.bpm;
                }
                if info.key_root < 0 {
                    if let Some(key) = r.key {
                        info.key_root = key.root;
                        info.scale = if key.minor { Scale::Minor } else { Scale::Major };
                    }
                }
            }
        }
    }
    let counts = keyword_counts(&infos, &f, &favourite);
    let mut rows = Vec::new();
    let mut unread = Vec::new();
    for (i, info) in infos.iter().enumerate() {
        if !matches(info, &f, favourite(i)) {
            continue;
        }
        if is_factory(&info.path) {
            rows.push(LoopRow { path: info.path.clone(), detail: String::new(), factory: true });
            continue;
        }
        let detail = if input.simple_layout {
            let (detail, pending) = simple_loop_detail(info, false, lengths.seconds(&info.path));
            if pending {
                unread.push(info.path.clone());
            }
            detail
        } else {
            let tempo = tempo_text(info);
            let key = key_text(info);
            if tempo.is_empty() && key.is_empty() {
                " ".to_string()
            } else if tempo.is_empty() || key.is_empty() {
                format!("{tempo}{key}")
            } else {
                format!("{tempo}  ·  {key}")
            }
        };
        rows.push(LoopRow { path: info.path.clone(), detail, factory: false });
    }
    let count = rows.len();
    let empty_text = if count > 0 {
        String::new()
    } else if infos.is_empty() {
        if input.loops_answer {
            "No loops in these places: add a sample folder (Browser options > Add folder...).".to_string()
        } else {
            "Looking for loops...".to_string()
        }
    } else {
        "No loop matches these keywords.".to_string()
    };
    let mut status_line = if count == 1 { "1 item".to_string() } else { format!("{count} items") };
    if !input.loops_answer {
        status_line.push_str("  ·  indexing...");
    } else if input.loops_truncated {
        status_line.push_str(&format!("  ·  the first {MAX_LOOPS} files searched"));
    }
    Some(FilteredLoops { infos, counts, rows, unread, empty_text, status_line })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loop_keywords::Category as KwCategory;

    fn info(path: &str, name: &str, keywords: &[&str]) -> LoopInfo {
        LoopInfo {
            path: path.to_string(),
            name: name.to_string(),
            loop_type: type_of(name),
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            ..LoopInfo::default()
        }
    }

    // LoopLengths (request dedup, seconds, the 32-file and end-of-queue notices)
    #[test]
    fn gaps190kf_loop_lengths_queue_and_notices() {
        let mut lengths = LoopLengths::new();
        assert_eq!(lengths.seconds("/a.wav"), -1.0); // not read yet
        let paths: Vec<String> = (0..40).map(|i| format!("/loop{i}.wav")).collect();
        assert_eq!(lengths.request(&paths), 40);
        assert_eq!(lengths.request(&paths), 0); // already queued: nothing new
        assert!(lengths.is_queued("/loop0.wav"));
        let mut notices = 0;
        for (i, p) in paths.iter().enumerate() {
            assert_eq!(lengths.pop_next().as_deref(), Some(p.as_str())); // FIFO
            if lengths.complete(p, 2.0) {
                notices += 1;
                // notices at the 32nd file and at the end of the queue (the 40th)
                assert!(i == 31 || i == 39, "unexpected notice after file {i}");
            }
        }
        assert_eq!(notices, 2);
        assert_eq!(lengths.pop_next(), None);
        assert_eq!(lengths.seconds("/loop7.wav"), 2.0);
        assert!(!lengths.is_queued("/loop7.wav"));
        // a known path is never queued again; an unreadable one reads 0
        assert_eq!(lengths.request(&paths), 0);
        assert_eq!(lengths.request(&["/bad.wav".to_string()]), 1);
        assert_eq!(lengths.pop_next().unwrap(), "/bad.wav");
        assert!(lengths.complete("/bad.wav", 0.0)); // last in the queue: notice
        assert_eq!(lengths.seconds("/bad.wav"), 0.0);
    }

    // simpleLoopDetail (LoopBrowserParts.inc; the BandLab "4 bars · … · 149bpm" shape)
    #[test]
    fn gaps190kf_simple_loop_detail() {
        let mut pad = info("/pad.wav", "pad", &["all drums", "dark", "electric", "synths"]);
        pad.tempo = 149.0;
        pad.key_root = 11;
        // all drums is an "all …" instrument (never the named one); synths is; dark+electric are
        // the two moods; 6.4429 s at 149 bpm is 4 bars (Details190mfTests' loopBars oracle)
        assert_eq!(
            simple_loop_detail(&pad, false, 6.4429),
            ("4 bars · Synths · Dark, Electric · 149bpm · B".to_string(), false)
        );
        // not read yet: pending, and no length part
        assert_eq!(
            simple_loop_detail(&pad, false, -1.0),
            ("Synths · Dark, Electric · 149bpm · B".to_string(), true)
        );
        // a factory loop never shows a length and is never pending
        assert_eq!(
            simple_loop_detail(&pad, true, -1.0),
            ("Synths · Dark, Electric · 149bpm · B".to_string(), false)
        );
        // one bar stays singular; under half a bar and a missing tempo say nothing
        pad.tempo = 120.0;
        assert!(simple_loop_detail(&pad, false, 2.0).0.starts_with("1 bar · "));
        assert!(simple_loop_detail(&pad, false, 0.9).0.starts_with("Synths"));
        let bare = info("/x.wav", "x", &[]);
        assert_eq!(simple_loop_detail(&bare, false, 8.0), (" ".to_string(), false));
        // genre keywords are neither the instrument nor a mood
        let genre = info("/x.wav", "x", &["trap"]);
        assert_eq!(simple_loop_detail(&genre, false, 8.0).0, " ");
    }

    // describeLoops: loops only, words from below the root, factory keywords handed in
    #[test]
    fn gaps190kf_describe_loops() {
        let paths = vec![
            "/samples/Drums/kick loop.wav".to_string(),
            "/samples/notes.txt".to_string(),
            "/samples/scores/pattern.fsc".to_string(),
            "/elsewhere/snare.wav".to_string(),
        ];
        let described = describe_loops(&paths, &["/samples"], |p| {
            if p.ends_with("snare.wav") {
                vec!["dark".to_string()]
            } else {
                Vec::new()
            }
        });
        assert_eq!(described.len(), 3); // the .txt is no loop
        assert_eq!(described[0].loop_type, type_of("kick loop.wav"));
        assert!(described[0].keywords.contains("kick") && described[0].keywords.contains("all drums"));
        assert!(!described[0].keywords.contains("samples")); // the folder above the root doesn't count
        assert_eq!(described[1].loop_type, PATTERN);
        // outside every root the whole path gives the words ("elsewhere" is no keyword, snare is)
        assert!(described[2].keywords.contains("snare") && described[2].keywords.contains("all drums"));
        assert!(described[2].keywords.contains("dark")); // the factory keywords
    }

    // loopsAnswered: stale/hidden rejected, tag keywords merged, natural sort, factory appended
    // only under Show All in Simple, unknowns capped and factory-free
    #[test]
    fn gaps190kf_answer_pipeline() {
        let is_factory = |p: &str| p.starts_with("/factory/");
        let tag_names = |p: &str| {
            if p.ends_with("loop 2.wav") {
                vec!["pads".to_string()]
            } else {
                Vec::new()
            }
        };
        let mk = |name: &str| {
            let mut i = info(&format!("/samples/{name}.wav"), name, &[]);
            i.tempo = 120.0;
            i.key_root = 0;
            i
        };
        let own = info("/factory/own.wav", "Own", &[]);
        let answer = |place_index, simple: bool| {
            answer_loop_search(
                7,
                7,
                true,
                vec![mk("Loop 10"), mk("loop 2"), mk("Loop 1")],
                false,
                true,
                place_index,
                simple,
                vec![own.clone()],
                tag_names,
                is_factory,
            )
            .unwrap()
        };
        // Simple + Show All: the factory loop joins, in natural name order
        let a = answer(-1, true);
        let names: Vec<&str> = a.infos.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Loop 1", "loop 2", "Loop 10", "Own"]);
        assert!(a.ready && a.truncated);
        // "pads" gives pads and what it implies (synths)
        let loop2 = a.infos.iter().find(|i| i.name == "loop 2").unwrap();
        assert!(loop2.keywords.contains("pads") && loop2.keywords.contains("synths"));
        assert!(a.unknown.is_empty()); // tempo and key all known
        // a chosen place, or the Pattern layout: no factory loops
        assert_eq!(answer(0, true).infos.len(), 3);
        assert_eq!(answer(-1, false).infos.len(), 3);
        // stale id and hidden panel: dropped
        assert!(answer_loop_search(6, 7, true, vec![], false, false, -1, true, vec![], tag_names, is_factory).is_none());
        assert!(answer_loop_search(7, 7, false, vec![], false, false, -1, true, vec![], tag_names, is_factory).is_none());

        // unknowns: no tempo or no key, factory excluded, capped at 2000
        let mut many: Vec<LoopInfo> = (0..2100).map(|n| info(&format!("/s/{n}.wav"), "x", &[])).collect();
        many.push(info("/factory/own.wav", "Own", &[]));
        let unknown = unknown_loops(&many, is_factory);
        assert_eq!(unknown.len(), MAX_UNKNOWN_ANALYSE);
        assert!(!unknown.iter().any(|p| p.starts_with("/factory/")));
    }

    // applyLoopFilter: analysis fill, columns detail, counts, status line, empty texts
    #[test]
    fn gaps190kf_apply_loop_filter() {
        let mut a = info("/a.wav", "Dark Pad", &["dark"]);
        a.loop_type = AUDIO;
        let mut b = info("/b.wav", "Bright", &[]);
        b.loop_type = AUDIO;
        b.tempo = 100.0;
        b.key_root = 0;
        b.scale = Scale::Major;
        let infos = vec![a, b];
        let analysis = |p: &str| {
            if p == "/a.wav" {
                Some(Analysis { bpm: 128.0, is_loop: true, key: Some(AnalysedKey { root: 9, minor: true }) })
            } else {
                None
            }
        };
        let input = LoopFilterInput {
            loops_shown: true,
            infos: &infos,
            filter: &Filter::default(),
            search_text: "  dark  ",
            tempo_choice: 0,
            bpm: 120.0,
            project_key_root: None,
            near_key: false,
            simple_layout: false,
            loops_answer: true,
            loops_truncated: false,
        };
        let lengths = LoopLengths::new();
        let out = apply_loop_filter(&input, &lengths, |_| false, analysis, |_| false).unwrap();
        // the analysis filled the pad's tempo and key; the columns detail joins them with "  ·  "
        assert_eq!(out.infos[0].tempo, 128.0);
        assert_eq!((out.infos[0].key_root, out.infos[0].scale), (9, Scale::Minor));
        assert_eq!(out.rows.len(), 1);
        assert_eq!(out.rows[0].detail, "128  ·  Am");
        assert_eq!(out.status_line, "1 item"); // the search text matched only the pad (by name)
        assert_eq!(out.counts["dark"], 1);
        assert_eq!(out.counts["synths"], 0);
        assert!(out.empty_text.is_empty() && out.unread.is_empty());

        // Simple rows: the length comes from LoopLengths; pending rows are queued unread
        let mut simple = input;
        simple.search_text = "";
        simple.simple_layout = true;
        let out = apply_loop_filter(&simple, &lengths, |_| false, analysis, |_| false).unwrap();
        assert_eq!(out.unread, ["/a.wav".to_string(), "/b.wav".to_string()]);
        assert_eq!(out.rows[0].detail, "Dark · 128bpm · Am");
        let mut lengths = LoopLengths::new();
        lengths.request(&["/a.wav".to_string()]);
        assert_eq!(lengths.pop_next().unwrap(), "/a.wav");
        lengths.complete("/a.wav", 1.875); // one bar of 4 beats at 128 bpm
        let out = apply_loop_filter(&simple, &lengths, |_| false, analysis, |_| false).unwrap();
        assert_eq!(out.rows[0].detail, "1 bar · Dark · 128bpm · Am");
        assert_eq!(out.unread, ["/b.wav".to_string()]); // 100 bpm, key C major, still unread

        // hidden panel: the C++ early return
        let mut hidden = input;
        hidden.loops_shown = false;
        assert!(apply_loop_filter(&hidden, &lengths, |_| false, analysis, |_| false).is_none());

        // the empty texts and the indexing / truncated status suffixes
        let empty = LoopFilterInput { infos: &[], ..input };
        let out = apply_loop_filter(&empty, &lengths, |_| false, analysis, |_| false).unwrap();
        assert_eq!(out.empty_text, "No loops in these places: add a sample folder (Browser options > Add folder...).");
        assert_eq!(out.status_line, "0 items");
        let mut indexing = empty;
        indexing.loops_answer = false;
        indexing.loops_truncated = true; // indexing wins over truncated, as in the C++
        let out = apply_loop_filter(&indexing, &lengths, |_| false, analysis, |_| false).unwrap();
        assert_eq!(out.empty_text, "Looking for loops...");
        assert_eq!(out.status_line, "0 items  ·  indexing...");
        let mut truncated = simple;
        truncated.loops_truncated = true;
        let out = apply_loop_filter(&truncated, &lengths, |_| false, analysis, |_| false).unwrap();
        assert_eq!(out.status_line, "2 items  ·  the first 20000 files searched");

        // no match among known loops; a non-loop type never lists
        let mut none = input;
        none.search_text = "zzz";
        let out = apply_loop_filter(&none, &lengths, |_| false, analysis, |_| false).unwrap();
        assert_eq!(out.empty_text, "No loop matches these keywords.");

        // near the project key and the tempo choice's bounds both filter
        let mut near = input;
        near.search_text = "";
        near.near_key = true;
        near.project_key_root = Some(9); // A: the pad (filled to A minor) passes, C major is 3 away
        let out = apply_loop_filter(&near, &lengths, |_| false, analysis, |_| false).unwrap();
        assert_eq!(out.rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["/a.wav"]);
        near.project_key_root = Some(0);
        let out = apply_loop_filter(&near, &lengths, |_| false, analysis, |_| false).unwrap();
        assert_eq!(out.rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["/b.wav"]);
        let mut tempo = input;
        tempo.search_text = "";
        tempo.tempo_choice = 2; // "Up to 90": neither 128 nor 100 passes
        let out = apply_loop_filter(&tempo, &lengths, |_| false, analysis, |_| false).unwrap();
        assert!(out.rows.is_empty());
        tempo.tempo_choice = 3; // "90 - 110": only the 100 bpm loop
        let out = apply_loop_filter(&tempo, &lengths, |_| false, analysis, |_| false).unwrap();
        assert_eq!(out.rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["/b.wav"]);
    }

    // loopLengthsArrived: only a Simple, shown panel's rows refresh, and only on a real change
    #[test]
    fn gaps190kf_loop_lengths_arrived() {
        let mut pad = info("/a.wav", "Dark Pad", &["dark"]);
        pad.tempo = 128.0;
        pad.key_root = 9;
        pad.scale = Scale::Minor;
        let infos = vec![pad];
        let mut lengths = LoopLengths::new();
        let mut rows = vec![
            LoopRow { path: "/a.wav".into(), detail: "Dark · 128bpm · Am".into(), factory: false },
            LoopRow { path: String::new(), detail: " ".into(), factory: false },
            LoopRow { path: "/other.wav".into(), detail: "x".into(), factory: false },
        ];
        // nothing known yet: pending, so no row changes
        assert_eq!(loop_lengths_arrived(&mut rows, &infos, true, true, true, |_| false, &lengths), 0);
        lengths.request(&["/a.wav".to_string()]);
        lengths.complete("/a.wav", 1.875);
        assert_eq!(loop_lengths_arrived(&mut rows, &infos, false, true, true, |_| false, &lengths), 0); // hidden
        assert_eq!(loop_lengths_arrived(&mut rows, &infos, true, false, true, |_| false, &lengths), 0); // not Simple
        assert_eq!(loop_lengths_arrived(&mut rows, &infos, true, true, false, |_| false, &lengths), 0); // no results
        assert_eq!(loop_lengths_arrived(&mut rows, &infos, true, true, true, |_| false, &lengths), 1);
        assert_eq!(rows[0].detail, "1 bar · Dark · 128bpm · Am");
        // a second arrival with the same detail changes nothing
        assert_eq!(loop_lengths_arrived(&mut rows, &infos, true, true, true, |_| false, &lengths), 0);
    }

    // loopPlaces / loopPlaceName / scope; the setters' clamps and toggles
    #[test]
    fn gaps190kf_places_scope_and_setters() {
        let roots = [
            NamedRoot { path: "/samples", name: "Samples", kind: RootKind::FlSamples },
            NamedRoot { path: "/presets", name: "Presets", kind: RootKind::FlPresets },
            NamedRoot { path: "/scores", name: "Scores", kind: RootKind::FlMidi },
            NamedRoot { path: "/music", name: "Music", kind: RootKind::Music },
            NamedRoot { path: "/hidden", name: "Hidden", kind: RootKind::User },
        ];
        let shown = ["/samples", "/presets", "/scores", "/music"];
        let places = loop_places(&roots, &shown);
        // the SOUNDS places plus FL's Scores (flMidi); presets are the PRESETS tab's; hidden is out
        assert_eq!(places, ["/samples", "/scores", "/music"]);
        assert_eq!(loop_place_name(1, &places, &roots), "Scores");
        assert_eq!(loop_place_name(-1, &places, &roots), "Show All");
        assert_eq!(loop_place_name(9, &places, &roots), "Show All");
        assert_eq!(loop_place_name(0, &["/gone"], &roots), "Show All"); // place no longer a root
        assert_eq!(loop_search_scope(&places, 1), ["/scores"]);
        assert_eq!(loop_search_scope(&places, -1), places);
        assert_eq!(loop_search_scope(&places, 42), places);

        // setLoopsShown: same state is a no-op; showing hides the tags panel and runs the loop
        // search; hiding clears the infos/answer and runs the plain search
        assert_eq!(set_loops_shown(true, true), None);
        assert_eq!(set_loops_shown(false, false), None);
        let show = set_loops_shown(false, true).unwrap();
        assert!(show.hide_tags_panel && show.run_loop_search && !show.clear_infos && !show.run_plain_search);
        let hide = set_loops_shown(true, false).unwrap();
        assert!(hide.clear_infos && hide.clear_answer && hide.run_plain_search && !hide.run_loop_search);

        assert_eq!(clamped_loop_categories(0), 1);
        assert_eq!(clamped_loop_categories(9), 7);
        assert_eq!(clamped_loop_tempo_choice(-1), 0);
        assert_eq!(clamped_loop_tempo_choice(99), tempo_ranges().len() as i32 - 1);

        // Loop Types: flipping the last ticked type keeps it (one type at least)
        assert_eq!(toggled_loop_type(ALL_TYPES, AUDIO), MIDI | PATTERN);
        assert_eq!(toggled_loop_type(AUDIO, AUDIO), AUDIO);
        assert_eq!(toggled_loop_type(AUDIO, MIDI), AUDIO | MIDI);
        assert_eq!(LOOP_TYPE_MENU, [(AUDIO, "Audio Loops"), (MIDI, "MIDI Loops"), (PATTERN, "Pattern Loops")]);
        assert_eq!(SCALE_MENU[4], (Scale::Both, "Good for Both"));
        assert_eq!(SCALE_MENU[0], (Scale::Any, "Any"));

        // the tempo menu's near-the-project-tempo entry reads the song's tempo, no decimals
        assert_eq!(loop_tempo_menu_label(&tempo_ranges()[1], 120.4), "Near the project tempo (120 BPM)");
        assert_eq!(loop_tempo_menu_label(&tempo_ranges()[3], 120.4), "90 - 110");
    }

    #[test]
    fn gaps190kf_vocabulary_sanity() {
        // the detail's instrument/mood distinction reads the same vocabulary the panel shows
        let synths = find("synths").unwrap();
        assert_eq!(synths.category, KwCategory::Instrument);
        assert_eq!(find("dark").unwrap().category, KwCategory::Descriptor);
        assert!(find("all drums").unwrap().id.starts_with("all "));
    }
}
