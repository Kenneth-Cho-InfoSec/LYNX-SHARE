//! Port of the JUCE-free logic of `src/ui/PluginPicker.cpp` together with the catalog/picks
//! helpers it depends on (`src/core/PluginCatalog.{h,cpp}` subset and `src/core/PluginPicks.h`).
//! Windowing, list-box painting, menus and scanning are host glue.

use std::collections::{BTreeMap, BTreeSet};

use lynx_platform::plugin_catalog::combined_bits;

/// Maximum number of entries kept in the Recent plugins list.
pub const MAX_RECENT: usize = 8;

/// Prefix for built-in VFX note-effect entries in the instrument picker.
pub const BUILT_IN_PREFIX: &str = "lynx:vfx:";

// --- core/PluginCatalog --------------------------------------------------------------------------

const SYNTH: &str = "Synth";
const SAMPLER: &str = "Sampler";
const DRUM: &str = "Drum";
const KEYS: &str = "Piano & keys";
const OTHER: &str = "Other";
const DELAY_REVERB: &str = "Delay & reverb";
const DISTORTION: &str = "Distortion";
const DYNAMICS: &str = "Dynamics";
const EQ_FILTER: &str = "EQ & filter";
const MODULATION: &str = "Modulation";
const PITCH: &str = "Pitch & vocal";
const ANALYZER: &str = "Analyzer";
const VISUAL: &str = "Visual";
const UTILITY: &str = "Utility";

const GENERATOR_CATEGORIES: [&str; 5] = [SYNTH, SAMPLER, DRUM, KEYS, OTHER];
const EFFECT_CATEGORIES: [&str; 10] = [
    DELAY_REVERB,
    DISTORTION,
    DYNAMICS,
    EQ_FILTER,
    MODULATION,
    PITCH,
    ANALYZER,
    VISUAL,
    UTILITY,
    OTHER,
];

/// A plugin entry in the picker's catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub format: String,
    pub category: String,
    pub instrument: bool,
    pub renamed: String,
    pub bits: String,
}

impl CatalogEntry {
    /// Display name: the user's database rename when set, otherwise the plugin's own name.
    pub fn shown_name(&self) -> &str {
        if self.renamed.is_empty() {
            &self.name
        } else {
            &self.renamed
        }
    }
}

fn has_any(haystack: &str, words: &[&str]) -> bool {
    words.iter().any(|w| haystack.contains(w))
}

fn has_token(text: &str, words: &[&str]) -> bool {
    let mut tokens = Vec::new();
    let mut token = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphanumeric() {
            token.push(c);
        } else if !token.is_empty() {
            tokens.push(std::mem::take(&mut token));
        }
    }
    words.iter().any(|w| {
        tokens
            .iter()
            .any(|t| t.len() >= w.len() && (t.starts_with(w) || t.ends_with(w)))
    })
}

fn effect_category(declared: &str, name: &str) -> &'static str {
    for t in [declared, name] {
        if has_any(
            t,
            &[
                "visualiz",
                "visualis",
                "video",
                "milkdrop",
                "projectm",
                "plugin dance",
                "big clock",
                "notebook",
            ],
        ) || has_token(t, &["visual"])
        {
            return VISUAL;
        }
        if has_any(t, &["analy", "meter", "scope", "spectrum", "loudness", "tuner"]) {
            return ANALYZER;
        }
        if has_any(
            t,
            &["reverb", "verb", "delay", "echo", "plate", "room", "hall", "spring"],
        ) {
            return DELAY_REVERB;
        }
        if has_any(
            t,
            &["pitch", "tune", "tuning", "vocal", "voice", "formant", "alterboy", "harmon"],
        ) {
            return PITCH;
        }
        if has_any(
            t,
            &[
                "compress",
                "limit",
                "dynamic",
                "gate",
                "expander",
                "de-ess",
                "deess",
                "transient",
                "clipper",
                "maxim",
                "leveler",
                "cla-2a",
                "la-2a",
                "1176",
            ],
        ) || has_token(t, &["comp"])
        {
            return DYNAMICS;
        }
        if has_any(
            t,
            &["filter", "equal", "channel strip", "channelstrip", "sslchannel", "pro-q"],
        ) || has_token(t, &["eq"])
        {
            return EQ_FILTER;
        }
        if has_any(
            t,
            &[
                "chorus", "flang", "phase", "modulat", "tremolo", "vibrato", "doubler", "ensemble",
                "rotary", "panman", "autopan", "wider", "stereo",
            ],
        ) {
            return MODULATION;
        }
        if has_any(
            t,
            &[
                "distort",
                "drive",
                "satur",
                "decapitator",
                "tube",
                "tape",
                "crush",
                "fuzz",
                "warm",
                "exciter",
                "fresh air",
            ],
        ) || has_token(t, &["amp"])
        {
            return DISTORTION;
        }
        if has_any(
            t,
            &[
                "tools",
                "utility",
                "gain",
                "trim",
                "mono",
                "routing",
                "restoration",
                "noise",
                "spatial",
                "mute",
            ],
        ) {
            return UTILITY;
        }
    }
    OTHER
}

fn instrument_category(declared: &str, name: &str) -> &'static str {
    for t in [declared, name] {
        if has_any(t, &["drum", "beat", "kick", "808", "percussion"]) {
            return DRUM;
        }
        if has_any(t, &["sampler", "sample", "rompler", "slicer"]) {
            return SAMPLER;
        }
        if has_any(t, &["piano", "keys", "organ", "rhodes", "e-piano"]) {
            return KEYS;
        }
        if has_any(t, &["synth", "osc", "wavetable", "analog", "bass"]) {
            return SYNTH;
        }
    }
    OTHER
}

/// The picker's category of one plugin (`categories(entry.instrument)`), derived from its
/// declared category first and its original name second.
pub fn category_of(entry: &CatalogEntry) -> &'static str {
    let mut declared = entry.category.to_ascii_lowercase();
    if matches!(
        declared.as_str(),
        "instrument" | "fx" | "effect" | "audio-effect" | "synth|" | "generator"
    ) {
        declared.clear();
    }
    if entry.instrument && (declared == "synth" || declared == "instrument|synth") {
        declared.clear();
    }
    let name = entry.name.to_ascii_lowercase();
    if entry.instrument {
        instrument_category(&declared, &name)
    } else {
        effect_category(&declared, &name)
    }
}

/// The categories in the picker's order (`Other` last).
pub fn categories(instruments: bool) -> &'static [&'static str] {
    if instruments {
        &GENERATOR_CATEGORIES
    } else {
        &EFFECT_CATEGORIES
    }
}

/// Filter options for `select`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogFilter {
    pub instruments: bool,
    pub category: String,
    pub vendor: String,
    pub favourites_only: bool,
    pub query: String,
    pub favourites_first: bool,
}

impl Default for CatalogFilter {
    fn default() -> Self {
        Self {
            instruments: false,
            category: String::new(),
            vendor: String::new(),
            favourites_only: false,
            query: String::new(),
            favourites_first: true,
        }
    }
}

/// Indices into `entries` matching `filter`, sorted favourites-first (when requested), then A-Z
/// by `shown_name` (case-insensitive), then by `format`.
pub fn select(
    entries: &[CatalogEntry],
    favourites: &BTreeSet<String>,
    filter: &CatalogFilter,
) -> Vec<usize> {
    let words: Vec<String> = filter
        .query
        .to_ascii_lowercase()
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();

    let mut shown = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        if e.instrument != filter.instruments {
            continue;
        }
        if filter.favourites_only && !favourites.contains(&e.id) {
            continue;
        }
        if !filter.vendor.is_empty() && e.vendor != filter.vendor {
            continue;
        }
        let category = category_of(e);
        if !filter.category.is_empty() && category != filter.category {
            continue;
        }
        if !words.is_empty() {
            let text = format!(
                "{} {} {} {} {}",
                e.name, e.renamed, e.vendor, e.format, category
            )
            .to_ascii_lowercase();
            if !words.iter().all(|w| text.contains(w.as_str())) {
                continue;
            }
        }
        shown.push(i);
    }

    shown.sort_by(|&a, &b| {
        let x = &entries[a];
        let y = &entries[b];
        if filter.favourites_first {
            let fx = favourites.contains(&x.id);
            let fy = favourites.contains(&y.id);
            if fx != fy {
                return fy.cmp(&fx);
            }
        }
        let nx = x.shown_name().to_ascii_lowercase();
        let ny = y.shown_name().to_ascii_lowercase();
        if nx != ny {
            return nx.cmp(&ny);
        }
        x.format.cmp(&y.format)
    });
    shown
}

/// Unique non-empty vendors for `instruments` or effects, sorted A-Z (case-insensitive).
pub fn vendors(entries: &[CatalogEntry], instruments: bool) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for e in entries {
        if e.instrument == instruments && !e.vendor.is_empty() && !list.contains(&e.vendor) {
            list.push(e.vendor.clone());
        }
    }
    list.sort_by_key(|a| a.to_ascii_lowercase());
    list
}

/// Number of entries of kind `instruments` in `category` (empty = all).
pub fn count_in(entries: &[CatalogEntry], instruments: bool, category: &str) -> usize {
    entries
        .iter()
        .filter(|e| {
            e.instrument == instruments && (category.is_empty() || category_of(e) == category)
        })
        .count()
}

// --- core/PluginPicks ----------------------------------------------------------------------------

/// Inserts `key` at the front of `list`, removing any older copy and capping at `MAX_RECENT`.
/// Empty keys and keys containing `\n` are ignored.
pub fn push_recent(mut list: Vec<String>, key: &str) -> Vec<String> {
    if key.is_empty() || key.contains('\n') {
        return list;
    }
    list.retain(|k| k != key);
    list.insert(0, key.to_owned());
    list.truncate(MAX_RECENT);
    list
}

/// Parses `plugin-recent.txt` (one key per line, newest first, skipping empty/duplicate lines,
/// capped at `MAX_RECENT`).
pub fn parse_recent(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.is_empty() || out.iter().any(|k| k == line) {
            continue;
        }
        out.push(line.to_owned());
        if out.len() == MAX_RECENT {
            break;
        }
    }
    out
}

/// Formats `keys` as newline-separated lines.
pub fn format_recent(keys: &[String]) -> String {
    let mut out = String::new();
    for k in keys {
        out.push_str(k);
        out.push('\n');
    }
    out
}

/// Format preference rank: VST3 (0) > CLAP (1) > VST/VST2 (2) > anything else (3).
pub fn format_rank(format: &str) -> i32 {
    match format.to_ascii_uppercase().as_str() {
        "VST3" => 0,
        "CLAP" => 1,
        "VST" | "VST2" => 2,
        _ => 3,
    }
}

fn squash_alnum(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Grouping key for one plugin across formats: lowercased alphanumeric name (without trailing
/// `"x64"`) + vendor + instrument/effect kind.
pub fn group_key(name: &str, vendor: &str, instrument: bool) -> String {
    let mut n = squash_alnum(name);
    if n.len() > 3 && n.ends_with("x64") {
        n.truncate(n.len() - 3);
    }
    format!(
        "{}|{}|{}",
        if instrument { "i" } else { "e" },
        n,
        squash_alnum(vendor)
    )
}

/// Input item for `group_by_format`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickItem {
    pub name: String,
    pub vendor: String,
    pub format: String,
    pub instrument: bool,
}

/// A grouped row of builds of the same plugin, ordered by `format_rank`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormatGroup {
    pub members: Vec<usize>,
}

impl FormatGroup {
    pub fn preferred(&self) -> Option<usize> {
        self.members.first().copied()
    }
}

/// Groups VST3/CLAP/VST2 builds of the same plugin into one row when `merge` is true.
pub fn group_by_format(items: &[PickItem], merge: bool) -> Vec<FormatGroup> {
    let mut groups: Vec<FormatGroup> = Vec::new();
    let mut by_key: BTreeMap<String, usize> = BTreeMap::new();
    for (i, it) in items.iter().enumerate() {
        if !merge || format_rank(&it.format) > 2 || it.name.is_empty() {
            groups.push(FormatGroup { members: vec![i] });
            continue;
        }
        let key = group_key(&it.name, &it.vendor, it.instrument);
        let Some(&group_idx) = by_key.get(&key) else {
            by_key.insert(key, groups.len());
            groups.push(FormatGroup { members: vec![i] });
            continue;
        };
        let members = &mut groups[group_idx].members;
        if members
            .iter()
            .any(|&m| format_rank(&items[m].format) == format_rank(&it.format))
        {
            groups.push(FormatGroup { members: vec![i] });
            continue;
        }
        members.push(i);
        members.sort_by_key(|&a| format_rank(&items[a].format));
    }
    groups
}

// --- ui/PluginPicker -----------------------------------------------------------------------------

/// Row kind in the picker's left-hand group list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    All,
    Favourites,
    Recent,
    Category,
    Heading,
    Vendor,
}

/// One row in the picker's left-hand group list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupRow {
    pub kind: GroupKind,
    pub value: String,
    pub count: usize,
}

/// A scanned plugin build fed into `PickerState::build_entries`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawPlugin {
    pub id: String,
    pub bitness_key: String,
    pub is_32_bit: Option<bool>,
    pub name: String,
    pub vendor: String,
    pub format: String,
    pub category: String,
    pub instrument: bool,
    pub hidden: bool,
    pub renamed: String,
}

/// Pure-logic state of `PluginPicker`.
#[derive(Clone, Debug, Default)]
pub struct PickerState {
    pub entries: Vec<CatalogEntry>,
    pub members: Vec<Vec<CatalogEntry>>,
    pub shown: Vec<usize>,
    pub recent_build: Vec<String>,
    pub recent_shown: bool,
    pub group_rows: Vec<GroupRow>,
    pub group: usize,
    pub instruments: bool,
    pub total_in_kind: usize,
}

impl PickerState {
    /// Builds `entries` and `members` from scanned plugins and optional built-in VFX entries
    /// `(id_suffix, display_name)`.
    pub fn build_entries(
        &mut self,
        raw: &[RawPlugin],
        bridge32: bool,
        merge_formats: bool,
        built_ins: &[(String, String)],
    ) {
        self.entries.clear();
        self.members.clear();

        let bits = if bridge32 {
            let pairs: Vec<(String, bool)> = raw
                .iter()
                .map(|r| (r.bitness_key.clone(), r.is_32_bit.unwrap_or(false)))
                .collect();
            combined_bits(&pairs)
        } else {
            vec![String::new(); raw.len()]
        };

        let mut builds = Vec::new();
        for (i, r) in raw.iter().enumerate() {
            if bridge32 && bits[i].is_empty() {
                continue;
            }
            if r.hidden {
                continue;
            }
            builds.push(CatalogEntry {
                id: r.id.clone(),
                name: r.name.clone(),
                vendor: r.vendor.clone(),
                format: r.format.clone(),
                category: r.category.clone(),
                instrument: r.instrument,
                renamed: r.renamed.clone(),
                bits: bits[i].clone(),
            });
        }

        let items: Vec<PickItem> = builds
            .iter()
            .map(|b| PickItem {
                name: b.name.clone(),
                vendor: b.vendor.clone(),
                format: b.format.clone(),
                instrument: b.instrument,
            })
            .collect();

        for group in group_by_format(&items, merge_formats) {
            if let Some(pref) = group.preferred() {
                self.entries.push(builds[pref].clone());
                let all = group.members.into_iter().map(|m| builds[m].clone()).collect();
                self.members.push(all);
            }
        }

        for (suffix, name) in built_ins {
            let entry = CatalogEntry {
                id: format!("{BUILT_IN_PREFIX}{suffix}"),
                name: name.clone(),
                vendor: "LYNX SHARE".to_owned(),
                format: "Built-in".to_owned(),
                category: "Note effect".to_owned(),
                instrument: true,
                renamed: String::new(),
                bits: String::new(),
            };
            self.members.push(vec![entry.clone()]);
            self.entries.push(entry);
        }
    }

    /// Returns the entry index that owns build `id` (any of its formats).
    pub fn entry_with_build(&self, id: &str) -> Option<usize> {
        self.members
            .iter()
            .position(|builds| builds.iter().any(|b| b.id == id))
    }

    /// True if any build of entry `index` is in `favourites`.
    pub fn is_favourite_entry(&self, index: usize, favourites: &BTreeSet<String>) -> bool {
        self.members
            .get(index)
            .is_some_and(|builds| builds.iter().any(|b| favourites.contains(&b.id)))
    }

    /// Entry IDs that count as favourites (because at least one of their builds is starred).
    pub fn favourite_rows(&self, favourites: &BTreeSet<String>) -> BTreeSet<String> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(i, _)| self.is_favourite_entry(*i, favourites))
            .map(|(_, e)| e.id.clone())
            .collect()
    }

    /// Recent picks of the active kind still listed, newest first, as `(entry_index, build_id)`.
    pub fn recent_rows(
        &self,
        query: &str,
        recent: &[String],
        show_recent: bool,
    ) -> Vec<(usize, String)> {
        if !show_recent {
            return Vec::new();
        }
        let filter = CatalogFilter {
            instruments: self.instruments,
            query: query.to_owned(),
            favourites_first: false,
            ..Default::default()
        };
        let passing = select(&self.entries, &BTreeSet::new(), &filter);
        let mut out: Vec<(usize, String)> = Vec::new();
        for key in recent {
            let Some(entry) = self.entry_with_build(key) else {
                continue;
            };
            if !passing.contains(&entry) || out.iter().any(|(e, _)| *e == entry) {
                continue;
            }
            out.push((entry, key.clone()));
        }
        out
    }

    /// Switches between Instruments (`true`) and Effects (`false`), rebuilding `group_rows` and
    /// refreshing `shown`.
    pub fn set_kind(
        &mut self,
        instruments: bool,
        query: &str,
        favourites: &BTreeSet<String>,
        recent: &[String],
        show_recent: bool,
    ) {
        self.instruments = instruments;
        self.group_rows.clear();
        self.group_rows.push(GroupRow {
            kind: GroupKind::All,
            value: String::new(),
            count: count_in(&self.entries, instruments, ""),
        });
        let fav_count = self
            .entries
            .iter()
            .enumerate()
            .filter(|(i, e)| e.instrument == instruments && self.is_favourite_entry(*i, favourites))
            .count();
        self.group_rows.push(GroupRow {
            kind: GroupKind::Favourites,
            value: String::new(),
            count: fav_count,
        });
        if show_recent {
            let recent_count = self.recent_rows("", recent, true).len();
            self.group_rows.push(GroupRow {
                kind: GroupKind::Recent,
                value: String::new(),
                count: recent_count,
            });
        }
        self.group_rows.push(GroupRow {
            kind: GroupKind::Heading,
            value: "Categories".to_owned(),
            count: 0,
        });
        for &c in categories(instruments) {
            self.group_rows.push(GroupRow {
                kind: GroupKind::Category,
                value: c.to_owned(),
                count: count_in(&self.entries, instruments, c),
            });
        }
        self.group_rows.push(GroupRow {
            kind: GroupKind::Heading,
            value: "Vendors".to_owned(),
            count: 0,
        });
        for v in vendors(&self.entries, instruments) {
            let n = self
                .entries
                .iter()
                .filter(|e| e.instrument == instruments && e.vendor == v)
                .count();
            self.group_rows.push(GroupRow {
                kind: GroupKind::Vendor,
                value: v,
                count: n,
            });
        }
        self.group = 0;
        self.refresh(query, favourites, recent, show_recent);
    }

    /// Selects a group row (ignoring `Heading` and out-of-bounds rows) and refreshes `shown`.
    pub fn select_group(
        &mut self,
        row: usize,
        query: &str,
        favourites: &BTreeSet<String>,
        recent: &[String],
        show_recent: bool,
    ) -> bool {
        let Some(g) = self.group_rows.get(row) else {
            return false;
        };
        if g.kind == GroupKind::Heading {
            return false;
        }
        self.group = row;
        self.refresh(query, favourites, recent, show_recent);
        true
    }

    /// Recomputes `shown`, `recent_build`, `recent_shown`, and `total_in_kind`.
    pub fn refresh(
        &mut self,
        query: &str,
        favourites: &BTreeSet<String>,
        recent: &[String],
        show_recent: bool,
    ) {
        let mut filter = CatalogFilter {
            instruments: self.instruments,
            query: query.to_owned(),
            ..Default::default()
        };
        let mut is_recent = false;
        if let Some(r) = self.group_rows.get(self.group) {
            filter.favourites_only = r.kind == GroupKind::Favourites;
            match r.kind {
                GroupKind::Category => filter.category = r.value.clone(),
                GroupKind::Vendor => filter.vendor = r.value.clone(),
                GroupKind::Recent => is_recent = true,
                _ => {}
            }
        }
        self.recent_shown = is_recent;
        if self.recent_shown {
            let rows = self.recent_rows(query, recent, show_recent);
            self.shown.clear();
            self.recent_build.clear();
            for (entry, id) in rows {
                self.shown.push(entry);
                self.recent_build.push(id);
            }
        } else {
            let favs = self.favourite_rows(favourites);
            self.shown = select(&self.entries, &favs, &filter);
        }
        self.total_in_kind = count_in(&self.entries, self.instruments, "");
    }

    /// Which build of `shown[row]` a pick loads (index into `members[shown[row]]`).
    pub fn picked_build(&self, row: usize) -> usize {
        if !self.recent_shown {
            return 0;
        }
        let (Some(&entry), Some(build_id)) = (self.shown.get(row), self.recent_build.get(row))
        else {
            return 0;
        };
        let Some(builds) = self.members.get(entry) else {
            return 0;
        };
        builds.iter().position(|b| &b.id == build_id).unwrap_or(0)
    }

    /// Toggles the favourite star on `shown[row]`, updating `favourites` and the Favourites
    /// group count without re-sorting `shown`.
    pub fn toggle_favourite_at(
        &mut self,
        row: usize,
        favourites: &mut BTreeSet<String>,
    ) -> bool {
        let Some(&index) = self.shown.get(row) else {
            return false;
        };
        if self.is_favourite_entry(index, favourites) {
            if let Some(builds) = self.members.get(index) {
                for b in builds {
                    favourites.remove(&b.id);
                }
            }
        } else if let Some(entry) = self.entries.get(index) {
            favourites.insert(entry.id.clone());
        }
        let fav_count = self
            .entries
            .iter()
            .enumerate()
            .filter(|(i, e)| {
                e.instrument == self.instruments && self.is_favourite_entry(*i, favourites)
            })
            .count();
        for g in &mut self.group_rows {
            if g.kind == GroupKind::Favourites {
                g.count = fav_count;
            }
        }
        true
    }

    /// Clamped up/down row step in `shown`.
    pub fn step_selection(&self, current: Option<usize>, delta: i32) -> Option<usize> {
        if self.shown.is_empty() {
            return None;
        }
        let cur = current.unwrap_or(0) as i32;
        Some(cur.saturating_add(delta).clamp(0, self.shown.len() as i32 - 1) as usize)
    }

    /// Status line at the bottom of the picker.
    pub fn count_text(&self) -> String {
        if self.instruments {
            format!("{} of {} instruments", self.shown.len(), self.total_in_kind)
        } else {
            format!("{} of {} effects", self.shown.len(), self.total_in_kind)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(name: &str, declared: &str) -> CatalogEntry {
        CatalogEntry {
            id: name.to_owned(),
            name: name.to_owned(),
            vendor: "Vendor".to_owned(),
            format: "VST3".to_owned(),
            category: declared.to_owned(),
            instrument: false,
            ..Default::default()
        }
    }

    fn inst(name: &str, declared: &str) -> CatalogEntry {
        CatalogEntry {
            id: name.to_owned(),
            name: name.to_owned(),
            vendor: "Vendor".to_owned(),
            format: "VST3".to_owned(),
            category: declared.to_owned(),
            instrument: true,
            ..Default::default()
        }
    }

    // tests/PluginCatalogTests151.inc: rea151_plugin_catalog_categories
    #[test]
    fn catalog_categories() {
        assert_eq!(category_of(&fx("Mystery", "Fx|Reverb")), "Delay & reverb");
        assert_eq!(category_of(&fx("Mystery", "Fx|Dynamics")), "Dynamics");
        assert_eq!(category_of(&fx("Mystery", "Fx|EQ")), "EQ & filter");
        assert_eq!(category_of(&fx("Mystery", "Fx|Analyzer")), "Analyzer");
        assert_eq!(category_of(&inst("Mystery", "Instrument|Drum")), "Drum");
        assert_eq!(category_of(&inst("Mystery", "Instrument|Sampler")), "Sampler");

        assert_eq!(category_of(&fx("ValhallaVintageVerb", "Effect")), "Delay & reverb");
        assert_eq!(category_of(&fx("CLA-2A Stereo", "Effect")), "Dynamics");
        assert_eq!(category_of(&fx("Decapitator", "Effect")), "Distortion");
        assert_eq!(category_of(&fx("Little AlterBoy", "Effect")), "Pitch & vocal");
        assert_eq!(category_of(&fx("Auto-Tune Pro", "Fx")), "Pitch & vocal");
        assert_eq!(category_of(&fx("Pro-Q 3", "")), "EQ & filter");
        assert_eq!(category_of(&fx("Kirchhoff-EQ", "")), "EQ & filter");
        assert_ne!(category_of(&fx("Frequency Shifter", "")), "EQ & filter");
        assert_eq!(category_of(&fx("Doubler2 Stereo", "")), "Modulation");
        assert_eq!(category_of(&fx("PanMan", "")), "Modulation");
        assert_eq!(category_of(&fx("Unknown thing", "")), "Other");
        assert_eq!(category_of(&inst("Serum", "Synth")), "Other");
        assert_eq!(category_of(&inst("Analog Lab Synth", "Synth")), "Synth");
        assert_eq!(category_of(&inst("Battery 4 Drum", "")), "Drum");

        for expected in [
            "Delay & reverb",
            "Distortion",
            "Dynamics",
            "EQ & filter",
            "Modulation",
            "Pitch & vocal",
            "Analyzer",
            "Utility",
            "Other",
        ] {
            assert!(categories(false).contains(&expected));
        }
        assert_eq!(categories(true).last(), Some(&"Other"));
    }

    // tests/PluginCatalogTests151.inc: rea151_plugin_catalog_search_and_favourites
    #[test]
    fn catalog_search_and_favourites() {
        let all = vec![
            CatalogEntry {
                id: "a".into(),
                name: "Zeta Reverb".into(),
                vendor: "Acme".into(),
                format: "VST3".into(),
                category: "Fx|Reverb".into(),
                instrument: false,
                ..Default::default()
            },
            CatalogEntry {
                id: "b".into(),
                name: "alpha Comp".into(),
                vendor: "Acme".into(),
                format: "VST3".into(),
                category: "Fx|Dynamics".into(),
                instrument: false,
                ..Default::default()
            },
            CatalogEntry {
                id: "c".into(),
                name: "Beta Delay".into(),
                vendor: "Other Co".into(),
                format: "CLAP".into(),
                category: "".into(),
                instrument: false,
                ..Default::default()
            },
            CatalogEntry {
                id: "d".into(),
                name: "Gamma Synth".into(),
                vendor: "Acme".into(),
                format: "VST3".into(),
                category: "Instrument|Synth".into(),
                instrument: true,
                ..Default::default()
            },
            CatalogEntry {
                id: "e".into(),
                name: "alpha Comp".into(),
                vendor: "Acme".into(),
                format: "VST".into(),
                category: "".into(),
                instrument: false,
                ..Default::default()
            },
        ];
        let favourites: BTreeSet<String> = ["a".to_owned()].into_iter().collect();
        let mut f = CatalogFilter::default();

        let shown = select(&all, &favourites, &f);
        assert_eq!(shown, vec![0, 4, 1, 2]);
        f.favourites_first = false;
        assert_eq!(select(&all, &favourites, &f)[0], 4);

        f.query = "acme comp".into();
        assert_eq!(select(&all, &favourites, &f).len(), 2);
        f.query = "clap".into();
        assert_eq!(select(&all, &favourites, &f), vec![2]);
        f.query = "reverb".into();
        assert_eq!(select(&all, &favourites, &f).len(), 2);

        f.query.clear();
        f.category = "Dynamics".into();
        assert_eq!(select(&all, &favourites, &f).len(), 2);
        f.category.clear();
        f.favourites_only = true;
        assert_eq!(select(&all, &favourites, &f).len(), 1);
        f.favourites_only = false;
        f.vendor = "Other Co".into();
        assert_eq!(select(&all, &favourites, &f).len(), 1);

        f = CatalogFilter {
            instruments: true,
            ..Default::default()
        };
        assert_eq!(select(&all, &favourites, &f), vec![3]);
        assert_eq!(vendors(&all, false), vec!["Acme", "Other Co"]);
        assert_eq!(count_in(&all, false, ""), 4);
        assert_eq!(count_in(&all, false, "Dynamics"), 2);
        assert_eq!(count_in(&all, true, "Synth"), 1);
    }

    // tests/PluginCatalogTests151.inc: r165c_plugin_catalog_renamed_plugins
    #[test]
    fn catalog_renamed_plugins() {
        let all = vec![
            CatalogEntry {
                id: "a".into(),
                name: "Zeta EQ".into(),
                vendor: "Acme".into(),
                format: "VST3".into(),
                category: "Fx|EQ".into(),
                instrument: false,
                renamed: "1_EQ".into(),
                bits: String::new(),
            },
            CatalogEntry {
                id: "b".into(),
                name: "Alpha Comp".into(),
                vendor: "Acme".into(),
                format: "VST3".into(),
                category: "Fx|Dynamics".into(),
                instrument: false,
                ..Default::default()
            },
        ];
        assert_eq!(all[0].shown_name(), "1_EQ");
        assert_eq!(all[1].shown_name(), "Alpha Comp");
        assert_eq!(category_of(&all[0]), "EQ & filter");

        let mut f = CatalogFilter::default();
        let favs = BTreeSet::new();
        assert_eq!(select(&all, &favs, &f), vec![0, 1]);
        f.query = "1_eq".into();
        assert_eq!(select(&all, &favs, &f).len(), 1);
        f.query = "zeta".into();
        assert_eq!(select(&all, &favs, &f).len(), 1);
    }

    // tests/Picker190qiTests.inc: picker190qi_recent_list
    #[test]
    fn recent_list() {
        let mut r = Vec::new();
        r = push_recent(r, "a");
        r = push_recent(r, "b");
        r = push_recent(r, "a");
        assert_eq!(r, vec!["a", "b"]);
        for i in 0..10 {
            r = push_recent(r, &format!("k{i}"));
        }
        assert_eq!(r.len(), MAX_RECENT);
        assert_eq!(r.first().map(String::as_str), Some("k9"));
        assert_eq!(r.last().map(String::as_str), Some("k2"));
        assert_eq!(push_recent(r.clone(), ""), r);
        assert_eq!(push_recent(r.clone(), "x\ny"), r);
        assert_eq!(parse_recent(&format_recent(&r)), r);
        assert_eq!(parse_recent("a\r\n\nb\na\n"), vec!["a", "b"]);

        let mut many = String::new();
        for i in 0..12 {
            many.push_str(&format!("p{i}\n"));
        }
        assert_eq!(parse_recent(&many).len(), MAX_RECENT);
    }

    // tests/Picker190qiTests.inc: picker190qi_one_row_per_plugin_across_formats
    #[test]
    fn one_row_per_plugin_across_formats() {
        assert!(format_rank("VST3") < format_rank("CLAP"));
        assert!(format_rank("CLAP") < format_rank("VST"));
        assert_eq!(format_rank("vst"), format_rank("VST2"));
        assert!(format_rank("LV2") > format_rank("VST"));

        assert_eq!(
            group_key("Pro-Q 3", "FabFilter", false),
            group_key("Pro Q3", "fabfilter", false)
        );
        assert_eq!(
            group_key("Serum x64", "Xfer Records", true),
            group_key("Serum", "Xfer Records", true)
        );
        assert_ne!(
            group_key("Serum", "Xfer Records", true),
            group_key("Serum", "Xfer Records", false)
        );
        assert_ne!(
            group_key("Pro-Q 3", "FabFilter", false),
            group_key("Pro-Q 3", "Other", false)
        );

        let items = vec![
            PickItem { name: "Pro-Q 3".into(), vendor: "FabFilter".into(), format: "VST".into(), instrument: false },
            PickItem { name: "Pro-Q 3".into(), vendor: "FabFilter".into(), format: "VST3".into(), instrument: false },
            PickItem { name: "Vital".into(), vendor: "Vital Audio".into(), format: "VST3".into(), instrument: true },
            PickItem { name: "Pro-Q 3".into(), vendor: "FabFilter".into(), format: "CLAP".into(), instrument: false },
            PickItem { name: "Surge XT".into(), vendor: "Surge Synth Team".into(), format: "LV2".into(), instrument: true },
            PickItem { name: "Surge XT".into(), vendor: "Surge Synth Team".into(), format: "CLAP".into(), instrument: true },
            PickItem { name: "Pro-Q 3".into(), vendor: "FabFilter".into(), format: "VST3".into(), instrument: false },
            PickItem { name: "".into(), vendor: "".into(), format: "VST3".into(), instrument: false },
        ];
        let groups = group_by_format(&items, true);
        assert_eq!(groups.len(), 6);
        assert_eq!(groups[0].members, vec![1, 3, 0]);
        assert_eq!(groups[0].preferred(), Some(1));
        assert_eq!(groups[1].members, vec![2]);
        assert_eq!(groups[2].members, vec![4]);
        assert_eq!(groups[3].members, vec![5]);
        assert_eq!(groups[4].members, vec![6]);
        assert_eq!(groups[5].members, vec![7]);

        let mut seen: Vec<usize> = groups.iter().flat_map(|g| g.members.iter().copied()).collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..8).collect::<Vec<_>>());
        assert!(group_by_format(&[], true).is_empty());
    }

    #[test]
    fn picker_state_groups_recent_favourites_and_bridge32() {
        let raw = vec![
            RawPlugin {
                id: "proq-vst2".into(),
                bitness_key: "VST|ProQ3".into(),
                is_32_bit: Some(true),
                name: "Pro-Q 3".into(),
                vendor: "FabFilter".into(),
                format: "VST".into(),
                category: "Fx|EQ".into(),
                instrument: false,
                hidden: false,
                renamed: String::new(),
            },
            RawPlugin {
                id: "proq-vst2-64".into(),
                bitness_key: "VST|ProQ3".into(),
                is_32_bit: Some(false),
                name: "Pro-Q 3".into(),
                vendor: "FabFilter".into(),
                format: "VST".into(),
                category: "Fx|EQ".into(),
                instrument: false,
                hidden: false,
                renamed: String::new(),
            },
            RawPlugin {
                id: "proq-vst3".into(),
                bitness_key: "VST3|ProQ3".into(),
                is_32_bit: Some(false),
                name: "Pro-Q 3".into(),
                vendor: "FabFilter".into(),
                format: "VST3".into(),
                category: "Fx|EQ".into(),
                instrument: false,
                hidden: false,
                renamed: String::new(),
            },
            RawPlugin {
                id: "hidden-fx".into(),
                bitness_key: "VST3|Hidden".into(),
                is_32_bit: Some(false),
                name: "Hidden FX".into(),
                vendor: "Acme".into(),
                format: "VST3".into(),
                category: "Fx|Reverb".into(),
                instrument: false,
                hidden: true,
                renamed: String::new(),
            },
        ];

        let mut state = PickerState::default();
        state.build_entries(&raw, true, true, &[("0".into(), "VFX Sequencer".into())]);
        // proq-vst2 (32-bit of 32+64) and hidden-fx are skipped; proq-vst3 & proq-vst2-64 merge into 1 row.
        assert_eq!(state.entries.len(), 2);
        assert_eq!(state.entries[0].id, "proq-vst3");
        assert_eq!(state.members[0].len(), 2);
        assert_eq!(state.entries[1].id, "lynx:vfx:0");
        assert_eq!(state.entry_with_build("proq-vst2-64"), Some(0));

        // VST2 was starred before 0.1.32 -> the merged row still counts as a favourite.
        let mut favs: BTreeSet<String> = ["proq-vst2-64".to_owned()].into_iter().collect();
        let recent = vec!["proq-vst2-64".to_owned()];
        state.set_kind(false, "", &favs, &recent, true);
        assert_eq!(state.shown, vec![0]);
        assert_eq!(state.count_text(), "1 of 1 effects");
        assert!(state.is_favourite_entry(0, &favs));

        // Heading row cannot be selected.
        let heading_row = state
            .group_rows
            .iter()
            .position(|g| g.kind == GroupKind::Heading)
            .unwrap();
        assert!(!state.select_group(heading_row, "", &favs, &recent, true));

        // Recent group picks the exact build that was picked last (proq-vst2-64 at index 1).
        let recent_row = state
            .group_rows
            .iter()
            .position(|g| g.kind == GroupKind::Recent)
            .unwrap();
        assert!(state.select_group(recent_row, "", &favs, &recent, true));
        assert_eq!(state.picked_build(0), 1);

        // Toggling favourite off clears all builds of the row and updates the Favourites count.
        assert!(state.toggle_favourite_at(0, &mut favs));
        assert!(favs.is_empty());
        let fav_group = state
            .group_rows
            .iter()
            .find(|g| g.kind == GroupKind::Favourites)
            .unwrap();
        assert_eq!(fav_group.count, 0);

        // Instruments tab includes the built-in VFX entry.
        state.set_kind(true, "", &favs, &recent, true);
        assert_eq!(state.shown, vec![1]);
        assert_eq!(state.count_text(), "1 of 1 instruments");
    }
}
