//! Gap report: where the unmatched C++ cases sit and whether a Rust path exists.
//!
//! The triage already groups the unmatched C++ tests by include file and points
//! each group at a Rust module (accepted, merely suggested, or none). This module
//! aggregates that result by source area, by test-file prefix and by owning
//! crate, and renders `parity/GAP_REPORT.md`.
//!
//! When the triage finds no Rust crate, the area comes from the C++ sources the
//! test file includes (`tests/FooTests.inc` -> `#include "core/Bar.h"` -> `core`).
//! If a file has no direct source include, the same scan follows includes into
//! the headers they pull in, then takes the module name used most in the test
//! bodies, then the leading test-name word against the C++ source stems.
//! That attribution never counts as a Rust counterpart; it only says where the
//! C++ work lives.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::report::OutputFormat;
use crate::triage::TriageReport;

/// The source areas used in the report, in display order.
pub const AREAS: &[&str] = &[
    "core", "ui", "dsp", "engine", "formats", "plugin", "bridge", "platform", "other", "unmapped",
];

/// Whether a Rust module path exists for a C++ test file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RustPathKind {
    /// A module was accepted for the file.
    Exists,
    /// The heuristic found a module, but below the acceptance score.
    Suggested,
    /// No Rust module matched at all.
    Missing,
}

impl RustPathKind {
    /// Stable lowercase name used by the Markdown output.
    pub fn as_str(self) -> &'static str {
        match self {
            RustPathKind::Exists => "exists",
            RustPathKind::Suggested => "suggested",
            RustPathKind::Missing => "none",
        }
    }
}

/// Unmatched cases for one source area.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaGap {
    /// Source area name.
    pub area: String,
    /// Number of C++ test files in the area.
    pub files: usize,
    /// Unmatched C++ cases.
    pub unmatched: usize,
    /// Cases whose file has an accepted Rust module.
    pub path_exists: usize,
    /// Cases whose file has only a below-threshold suggestion.
    pub path_suggested: usize,
    /// Cases with no Rust path at all.
    pub path_missing: usize,
}

/// Unmatched cases for one test-file prefix inside one area.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrefixGap {
    /// Leading letters of the include file name, before the first digit.
    pub prefix: String,
    /// Source area.
    pub area: String,
    /// Number of files with this prefix and area.
    pub files: usize,
    /// Unmatched cases.
    pub unmatched: usize,
}

/// One C++ include file with unmatched cases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileGap {
    /// The `tests/*Tests.inc` file.
    pub file: String,
    /// Unmatched cases in the file.
    pub unmatched: usize,
    /// Source area.
    pub area: String,
    /// Whether a Rust path exists.
    pub path: RustPathKind,
    /// Accepted or suggested Rust crate.
    pub crate_name: Option<String>,
    /// Accepted or suggested Rust module.
    pub module: Option<String>,
}

/// Ownership totals for one Rust crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrateGap {
    /// Rust crate name.
    pub crate_name: String,
    /// Source area of the crate.
    pub area: String,
    /// Files with an accepted module in this crate.
    pub owned_files: usize,
    /// Unmatched cases in those files.
    pub owned_unmatched: usize,
    /// Files where this crate is only the best suggestion.
    pub suggested_files: usize,
    /// Unmatched cases in those files.
    pub suggested_unmatched: usize,
}

/// Aggregated gap report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GapReport {
    /// Total C++ tests in the index.
    pub cpp_tests: usize,
    /// C++ tests with a Rust counterpart.
    pub matched: usize,
    /// C++ tests without a Rust counterpart.
    pub unmatched: usize,
    /// Include files with at least one unmatched case.
    pub files: usize,
    /// Cases whose file has an accepted Rust module.
    pub path_exists: usize,
    /// Cases whose file has only a suggestion.
    pub path_suggested: usize,
    /// Cases with no Rust path.
    pub path_missing: usize,
    /// Per-area totals.
    pub areas: Vec<AreaGap>,
    /// Per-prefix totals.
    pub prefixes: Vec<PrefixGap>,
    /// The 30 worst files.
    pub top_files: Vec<FileGap>,
    /// Per-crate ownership.
    pub crates: Vec<CrateGap>,
}

/// Map a Rust crate to its source area.
pub fn crate_area(crate_name: &str) -> &'static str {
    let name = crate_name.to_ascii_lowercase();
    if name.starts_with("lynx-core") || matches!(name.as_str(), "lynx-midi" | "lynx-editors") {
        "core"
    } else if name.starts_with("lynx-ui") {
        "ui"
    } else if name.starts_with("lynx-dsp")
        || matches!(
            name.as_str(),
            "lynx-instruments" | "lynx-fx" | "lynx-physmod" | "lynx-effect-registry"
        )
    {
        "dsp"
    } else if name.starts_with("lynx-engine") || name == "lynx-app" {
        "engine"
    } else if name.starts_with("lynx-formats") || name.starts_with("lynx-codecs") || name == "lynx-xmp" {
        "formats"
    } else if name.starts_with("lynx-plugin") {
        "plugin"
    } else if name.starts_with("lynx-bridge") {
        "bridge"
    } else if name.starts_with("lynx-platform") {
        "platform"
    } else {
        "other"
    }
}

/// Leading letters of an include file name, before the first digit.
pub fn file_prefix(file: &str) -> String {
    let stem = file.strip_suffix(".inc").unwrap_or(file);
    let end = stem.find(|c: char| c.is_ascii_digit()).unwrap_or(stem.len());
    let prefix = stem[..end].trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
    if prefix.is_empty() { stem.to_owned() } else { prefix.to_owned() }
}

/// Source area of a C++ include path, from its first meaningful directory.
///
/// `core/ApexLimiter.h` is `core`, `../tools/FxAudit.h` is `other`, and
/// `../src/ui/PlaylistComponent.cpp` is `ui`. A bare file name has no area.
pub fn include_area(include: &str) -> Option<&'static str> {
    let mut parts = include
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && !matches!(*part, "." | ".." | "src"));
    let first = parts.next()?;
    let area = match first.to_ascii_lowercase().as_str() {
        "core" => "core",
        "ui" => "ui",
        "dsp" => "dsp",
        "engine" => "engine",
        "formats" | "flp" => "formats",
        "plugin" => "plugin",
        "bridge" => "bridge",
        "platform" => "platform",
        // Shared test tools and vendored headers have no single port area.
        "tools" | "third_party" => "other",
        _ => return None,
    };
    Some(area)
}

/// Dominant source area of the quoted includes in one C++ test file.
///
/// The most frequent area wins; ties keep the area that appeared first.
pub fn include_file_area(text: &str) -> Option<&'static str> {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    for include in quoted_includes(text) {
        if let Some(area) = include_area(include) {
            *counts.entry(area).or_default() += 1;
        }
    }
    dominant_area(&counts)
}

/// Quoted `#include "..."` targets, in file order.
///
/// The directive is read the way the preprocessor tokenizes it, not by
/// one fixed spelling: whitespace may appear after `#`, around
/// `include`, and before the string, the space after `include` may be
/// omitted entirely (`#include"core/X.h"`), and a block comment may sit
/// between `include` and the string. Lines that merely mention
/// `#include` in code or a string never match, because the directive
/// must start the (trimmed) line.
fn quoted_includes(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(|line| {
        let mut rest = line.trim_start();
        rest = rest.strip_prefix('#')?;
        rest = rest.trim_start();
        rest = rest.strip_prefix("include")?;
        // `include` must be a whole word, not a prefix of some other name.
        if rest.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        loop {
            rest = rest.trim_start();
            match rest.strip_prefix("/*") {
                Some(after) => rest = after.split("*/").nth(1)?,
                None => break,
            }
        }
        let rest = rest.strip_prefix('"')?;
        rest.split('"').next()
    })
}

/// Most frequent area; ties keep the area that comes first in [`AREAS`].
fn dominant_area(counts: &BTreeMap<&'static str, usize>) -> Option<&'static str> {
    counts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(area_order(b.0).cmp(&area_order(a.0))))
        .map(|(area, _)| *area)
}

/// C++ sources and headers, indexed for the fallback area attribution.
#[derive(Default)]
struct CppSources {
    /// Repository root the relative paths are read from.
    root: PathBuf,
    /// Repository-relative path of every indexed file.
    paths: BTreeSet<String>,
    /// Repository-relative path -> source area (only files with a known area).
    areas: BTreeMap<String, &'static str>,
    /// Lowercase file stem -> the areas of the files with that stem.
    stems: BTreeMap<String, BTreeSet<&'static str>>,
    /// Lowercase file stem -> its original spelling.
    stem_names: BTreeMap<String, String>,
    /// File name -> repository-relative paths.
    by_name: BTreeMap<String, Vec<String>>,
}

impl CppSources {
    /// Index `src`, `tests`, `tools` and `third_party` under `root`.
    fn scan(root: &Path) -> io::Result<Self> {
        let mut sources = CppSources { root: root.to_path_buf(), ..CppSources::default() };
        for dir in ["src", "tests", "tools", "third_party"] {
            let path = root.join(dir);
            if path.is_dir() {
                sources.collect(&path, dir)?;
            }
        }
        Ok(sources)
    }

    fn collect(&mut self, dir: &Path, rel: &str) -> io::Result<()> {
        let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let child = format!("{rel}/{name}");
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                self.collect(&path, &child)?;
            } else if file_type.is_file() && is_cpp_file(&name) {
                self.insert(child);
            }
        }
        Ok(())
    }

    fn insert(&mut self, path: String) {
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        if let Some(area) = include_area(&path) {
            // Only the project sources name modules; vendored and tool headers
            // would otherwise claim test bodies that merely use an English word.
            if path.starts_with("src/") {
                let stem = name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(&name);
                if stem.len() >= 3 {
                    let lower = stem.to_ascii_lowercase();
                    self.stem_names.entry(lower.clone()).or_insert_with(|| stem.to_owned());
                    self.stems.entry(lower).or_default().insert(area);
                }
            }
            self.areas.insert(path.clone(), area);
        }
        self.by_name.entry(name).or_default().push(path.clone());
        self.paths.insert(path);
    }

    /// Resolve one quoted include from the file that contains it.
    fn resolve(&self, include: &str, including: &str) -> Option<String> {
        let include = include.replace('\\', "/");
        let mut candidates = Vec::new();
        let base = including.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
        candidates.push(normalize(&format!("{base}/{include}")));
        for prefix in ["", "src/", "tests/", "tools/", "third_party/"] {
            candidates.push(normalize(&format!("{prefix}{include}")));
        }
        if let Some(found) = candidates.into_iter().find(|path| self.paths.contains(path)) {
            return Some(found);
        }
        let name = include.rsplit('/').next()?;
        let paths = self.by_name.get(name)?;
        if paths.len() == 1 {
            return paths.first().cloned();
        }
        paths
            .iter()
            .find(|path| self.areas.contains_key(*path))
            .or_else(|| paths.first())
            .cloned()
    }
}

fn is_cpp_file(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension).unwrap_or("");
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "h" | "hpp" | "hxx" | "hh" | "inl" | "c" | "cc" | "cpp" | "cxx" | "inc"
    )
}

/// Join and resolve `.`/`..` in a repository-relative path.
fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Area of the headers reached transitively from a file's quoted includes.
fn transitive_include_area(
    text: &str,
    sources: &CppSources,
    including: &str,
) -> Option<&'static str> {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut queue: Vec<(String, usize)> = quoted_includes(text)
        .filter_map(|include| sources.resolve(include, including).map(|path| (path, 0)))
        .collect();
    let mut seen = BTreeSet::new();
    while let Some((path, depth)) = queue.pop() {
        if depth > 8 || !seen.insert(path.clone()) {
            continue;
        }
        if let Some(area) = sources.areas.get(&path) {
            *counts.entry(*area).or_default() += 1;
        }
        let Ok(header) = fs::read_to_string(sources.root.join(&path)) else {
            continue;
        };
        for include in quoted_includes(&header) {
            if let Some(next) = sources.resolve(include, &path) {
                queue.push((next, depth + 1));
            }
        }
    }
    dominant_area(&counts)
}

/// Names of the `TEST (name)` cases in a C++ test file.
fn test_names(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut names = Vec::new();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if &bytes[i..i + 4] == b"TEST" && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut j = i + 4;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'(' {
                let start = j + 1;
                let mut depth = 1;
                let mut k = start;
                while k < bytes.len() && depth > 0 {
                    match bytes[k] {
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    k += 1;
                }
                if depth == 0 {
                    let name = text[start..k - 1].trim();
                    if !name.is_empty() {
                        names.push(name);
                    }
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }
    names
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Leading alphabetic word of a test name, lowercased (`layer164_foo` -> `layer`).
fn leading_word(name: &str) -> Option<String> {
    let word: String = name.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    (word.len() >= 4).then(|| word.to_ascii_lowercase())
}

/// Whether a source stem starts with `prefix` at a word boundary.
fn stem_matches_prefix(stem: &str, prefix: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix(prefix) else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    stem[prefix.len()..]
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Area from the leading test-name word matching a C++ source stem.
fn test_prefix_area(text: &str, sources: &CppSources) -> Option<&'static str> {
    let mut votes: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut considered = 0;
    for name in test_names(text) {
        let Some(prefix) = leading_word(name) else {
            continue;
        };
        considered += 1;
        let mut best: Option<(&str, &BTreeSet<&'static str>)> = None;
        for (stem, areas) in &sources.stems {
            let Some(original) = sources.stem_names.get(stem) else {
                continue;
            };
            if !stem_matches_prefix(original, &prefix) {
                continue;
            }
            let better = best.map_or(true, |(best_stem, best_areas)| {
                (stem.len(), areas.len(), stem.as_str())
                    < (best_stem.len(), best_areas.len(), best_stem)
            });
            if better {
                best = Some((stem.as_str(), areas));
            }
        }
        if let Some((_, areas)) = best {
            for area in areas {
                *votes.entry(area).or_default() += 1;
            }
        }
    }
    if considered == 0 {
        return None;
    }
    let mut ranked: Vec<_> = votes.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(area_order(a.0).cmp(&area_order(b.0))));
    let (area, count) = *ranked.first()?;
    let second = ranked.get(1).map(|entry| entry.1).unwrap_or(0);
    (count >= 2 && count * 2 >= considered && count > second).then_some(area)
}

/// The `TEST (name)` blocks in a C++ test file, as (name, body).
fn test_blocks(text: &str) -> Vec<(&str, &str)> {
    let bytes = text.as_bytes();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if &bytes[i..i + 4] == b"TEST" && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut j = i + 4;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'(' {
                let start = j + 1;
                let mut depth = 1;
                let mut k = start;
                while k < bytes.len() && depth > 0 {
                    match bytes[k] {
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    k += 1;
                }
                if depth == 0 {
                    let name = text[start..k - 1].trim();
                    let mut open = k;
                    while open < bytes.len() && bytes[open].is_ascii_whitespace() {
                        open += 1;
                    }
                    if open < bytes.len() && bytes[open] == b'{' {
                        if let Some(end) = matching_brace(bytes, open) {
                            blocks.push((name, &text[open + 1..end]));
                            i = end + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    blocks
}

/// Index of the `}` that closes the `{` at `open`, skipping comments and literals.
fn matching_brace(bytes: &[u8], open: usize) -> Option<usize> {
    #[derive(Clone, Copy)]
    enum State {
        Normal,
        LineComment,
        BlockComment,
        Str,
        Char,
    }
    let mut state = State::Normal;
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        let byte = bytes[i];
        match state {
            State::Normal => match byte {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                b'"' => state = State::Str,
                b'\'' => {
                    let digit_separator = i > 0
                        && i + 1 < bytes.len()
                        && bytes[i - 1].is_ascii_alphanumeric()
                        && bytes[i + 1].is_ascii_alphanumeric();
                    if !digit_separator {
                        state = State::Char;
                    }
                }
                b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                    state = State::LineComment;
                    i += 1;
                }
                b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                    state = State::BlockComment;
                    i += 1;
                }
                _ => {}
            },
            State::LineComment => {
                if byte == b'\n' {
                    state = State::Normal;
                }
            }
            State::BlockComment => {
                if byte == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    state = State::Normal;
                    i += 1;
                }
            }
            State::Str | State::Char => {
                let quote = if matches!(state, State::Str) { b'"' } else { b'\'' };
                if byte == b'\\' {
                    i += 1;
                } else if byte == quote {
                    state = State::Normal;
                }
            }
        }
        i += 1;
    }
    None
}

/// Area of the C++ module named most in the test bodies.
fn body_module_area(text: &str, sources: &CppSources) -> Option<&'static str> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for (_, body) in test_blocks(text) {
        for token in body.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            if token.len() < 5 {
                continue;
            }
            let lower = token.to_ascii_lowercase();
            if sources.stems.contains_key(&lower) {
                *counts.entry(lower).or_default() += 1;
            }
        }
    }
    let mut ranked: Vec<_> = counts.iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let (stem, count) = *ranked.first()?;
    let second = ranked.get(1).map(|(_, count)| **count).unwrap_or(0);
    if *count < 3 || *count < 2 * second {
        return None;
    }
    let areas = sources.stems.get(stem.as_str())?;
    let mut totals: BTreeMap<&'static str, usize> = BTreeMap::new();
    for (stem, count) in &counts {
        if let Some(areas) = sources.stems.get(stem.as_str()) {
            for area in areas {
                *totals.entry(area).or_default() += count;
            }
        }
    }
    areas.iter().copied().max_by(|a, b| {
        totals
            .get(a)
            .copied()
            .unwrap_or(0)
            .cmp(&totals.get(b).copied().unwrap_or(0))
            .then(area_order(b).cmp(&area_order(a)))
    })
}

/// Read every `tests/*.inc` file under `tests_dir` and attribute it to a source area.
///
/// Direct includes are tried first, then includes reached through the headers
/// they pull in, then the module named most in the test bodies, then the leading
/// test-name word. Files with no evidence are left out, so the gap report can
/// fall back to the triage crate label for them.
pub fn scan_cpp_source_areas(tests_dir: &Path) -> io::Result<BTreeMap<String, &'static str>> {
    let root = tests_dir.parent().unwrap_or(tests_dir);
    let sources = CppSources::scan(root)?;
    let mut areas = BTreeMap::new();
    let mut entries: Vec<_> = fs::read_dir(tests_dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("inc") {
            continue;
        }
        let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let text = fs::read_to_string(&path)?;
        let including = format!("tests/{file}");
        let area = include_file_area(&text)
            .or_else(|| transitive_include_area(&text, &sources, &including))
            .or_else(|| body_module_area(&text, &sources))
            .or_else(|| test_prefix_area(&text, &sources));
        if let Some(area) = area {
            areas.insert(file.to_owned(), area);
        }
    }
    Ok(areas)
}

fn area_order(area: &str) -> usize {
    AREAS.iter().position(|known| *known == area).unwrap_or(AREAS.len())
}

/// Aggregate the triage into the gap report.
///
/// `source_areas` maps a C++ test include file to the area of the C++ sources it
/// includes (see [`scan_cpp_source_areas`]). It is only consulted when the
/// triage has no Rust crate for the file, so it fills `unmapped` without
/// claiming a Rust counterpart that does not exist.
pub fn build_gap_report(
    triage: &TriageReport,
    source_areas: &BTreeMap<String, &'static str>,
) -> GapReport {
    let mut areas: BTreeMap<&'static str, AreaGap> = BTreeMap::new();
    let mut prefixes: BTreeMap<(String, &'static str), PrefixGap> = BTreeMap::new();
    let mut crates: BTreeMap<String, CrateGap> = BTreeMap::new();
    let mut top_files = Vec::new();
    let mut path_exists = 0;
    let mut path_suggested = 0;
    let mut path_missing = 0;

    for group in &triage.groups {
        let path = match (&group.crate_name, &group.suggested_crate) {
            (Some(_), _) => RustPathKind::Exists,
            (None, Some(_)) => RustPathKind::Suggested,
            (None, None) => RustPathKind::Missing,
        };
        match path {
            RustPathKind::Exists => path_exists += group.unmatched,
            RustPathKind::Suggested => path_suggested += group.unmatched,
            RustPathKind::Missing => path_missing += group.unmatched,
        }

        let target_crate = group.crate_name.as_deref().or(group.suggested_crate.as_deref());
        let area = target_crate
            .map(crate_area)
            .or_else(|| source_areas.get(&group.file).copied())
            .unwrap_or("unmapped");
        let target_module = group.module.as_deref().or(group.suggested_module.as_deref());

        let area_entry = areas.entry(area).or_insert_with(|| AreaGap {
            area: area.to_owned(),
            files: 0,
            unmatched: 0,
            path_exists: 0,
            path_suggested: 0,
            path_missing: 0,
        });
        area_entry.files += 1;
        area_entry.unmatched += group.unmatched;
        match path {
            RustPathKind::Exists => area_entry.path_exists += group.unmatched,
            RustPathKind::Suggested => area_entry.path_suggested += group.unmatched,
            RustPathKind::Missing => area_entry.path_missing += group.unmatched,
        }

        let prefix = file_prefix(&group.file);
        let prefix_entry = prefixes
            .entry((prefix.clone(), area))
            .or_insert_with(|| PrefixGap {
                prefix,
                area: area.to_owned(),
                files: 0,
                unmatched: 0,
            });
        prefix_entry.files += 1;
        prefix_entry.unmatched += group.unmatched;

        if let Some(crate_name) = &group.crate_name {
            let entry = crates.entry(crate_name.clone()).or_insert_with(|| CrateGap {
                crate_name: crate_name.clone(),
                area: crate_area(crate_name).to_owned(),
                owned_files: 0,
                owned_unmatched: 0,
                suggested_files: 0,
                suggested_unmatched: 0,
            });
            entry.owned_files += 1;
            entry.owned_unmatched += group.unmatched;
        } else if let Some(crate_name) = &group.suggested_crate {
            let entry = crates.entry(crate_name.clone()).or_insert_with(|| CrateGap {
                crate_name: crate_name.clone(),
                area: crate_area(crate_name).to_owned(),
                owned_files: 0,
                owned_unmatched: 0,
                suggested_files: 0,
                suggested_unmatched: 0,
            });
            entry.suggested_files += 1;
            entry.suggested_unmatched += group.unmatched;
        }

        top_files.push(FileGap {
            file: group.file.clone(),
            unmatched: group.unmatched,
            area: area.to_owned(),
            path,
            crate_name: target_crate.map(str::to_owned),
            module: target_module.map(str::to_owned),
        });
    }

    let mut areas: Vec<AreaGap> = areas.into_values().collect();
    areas.sort_by_key(|entry| area_order(&entry.area));

    let mut prefixes: Vec<PrefixGap> = prefixes.into_values().collect();
    prefixes.sort_by(|a, b| {
        b.unmatched
            .cmp(&a.unmatched)
            .then(b.files.cmp(&a.files))
            .then(a.prefix.cmp(&b.prefix))
            .then(a.area.cmp(&b.area))
    });

    let mut crates: Vec<CrateGap> = crates.into_values().collect();
    crates.sort_by(|a, b| {
        b.owned_unmatched
            .cmp(&a.owned_unmatched)
            .then(b.suggested_unmatched.cmp(&a.suggested_unmatched))
            .then(a.crate_name.cmp(&b.crate_name))
    });

    top_files.sort_by(|a, b| {
        b.unmatched
            .cmp(&a.unmatched)
            .then(a.file.cmp(&b.file))
    });
    top_files.truncate(30);

    GapReport {
        cpp_tests: triage.cpp_tests,
        matched: triage.matched,
        unmatched: triage.unmatched_cpp,
        files: triage.groups.len(),
        path_exists,
        path_suggested,
        path_missing,
        areas,
        prefixes,
        top_files,
        crates,
    }
}

/// Render the report as the checked-in Markdown.
pub fn format_gap_report(report: &GapReport) -> String {
    format_gap(report, OutputFormat::Markdown)
}

/// Render the gap report.
pub fn format_gap(report: &GapReport, format: OutputFormat) -> String {
    match format {
        OutputFormat::Text => gap_text(report),
        OutputFormat::Markdown => gap_markdown(report),
        OutputFormat::Json => gap_json(report),
    }
}

fn gap_markdown(report: &GapReport) -> String {
    let mut out = String::new();
    out.push_str("# Parity gap report\n\n");
    let _ = writeln!(
        out,
        "{} C++ tests: **{} matched**, **{} unmatched** across **{} files**.\n",
        report.cpp_tests, report.matched, report.unmatched, report.files
    );
    let _ = writeln!(
        out,
        "Rust path: **{}** cases have an accepted module, **{}** only a suggestion, **{}** none.\n",
        report.path_exists, report.path_suggested, report.path_missing
    );
    out.push_str(
        "Areas come from the crate the triage points at (accepted first, then the best\n\
         suggestion). When there is no crate, the area comes from the C++ sources the test\n\
         file includes. `unmapped` means neither named an area. Regenerate with\n\
         `cargo run -p lynx-parity -- gap --rust-tests <cargo-test-list>`.\n\n",
    );

    out.push_str("## By area\n\n");
    out.push_str("| Area | Files | Unmatched | Rust path exists | Suggested only | No path |\n");
    out.push_str("| --- | ---: | ---: | ---: | ---: | ---: |\n");
    for entry in &report.areas {
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} | {} | {} |",
            entry.area,
            entry.files,
            entry.unmatched,
            entry.path_exists,
            entry.path_suggested,
            entry.path_missing
        );
    }
    let _ = writeln!(
        out,
        "| **total** | **{}** | **{}** | **{}** | **{}** | **{}** |\n",
        report.files, report.unmatched, report.path_exists, report.path_suggested, report.path_missing
    );

    out.push_str("## By test-file prefix\n\n");
    out.push_str("Top 20 `(prefix, area)` pairs by unmatched cases.\n\n");
    out.push_str("| Prefix | Area | Files | Unmatched |\n");
    out.push_str("| --- | --- | ---: | ---: |\n");
    for entry in report.prefixes.iter().take(20) {
        let _ = writeln!(
            out,
            "| `{}` | `{}` | {} | {} |",
            entry.prefix, entry.area, entry.files, entry.unmatched
        );
    }
    out.push('\n');

    out.push_str("## Top 30 case files\n\n");
    out.push_str("| # | File | Unmatched | Area | Rust path | Target |\n");
    out.push_str("| ---: | --- | ---: | --- | --- | --- |\n");
    for (rank, entry) in report.top_files.iter().enumerate() {
        let target = match (&entry.crate_name, &entry.module) {
            (Some(krate), Some(module)) if entry.path == RustPathKind::Exists => {
                format!("`{krate}/{module}`")
            }
            (Some(krate), Some(module)) => format!("?`{krate}/{module}`"),
            (Some(krate), None) => format!("`{krate}`"),
            _ => "-".to_owned(),
        };
        let _ = writeln!(
            out,
            "| {} | `{}` | {} | `{}` | {} | {} |",
            rank + 1,
            entry.file,
            entry.unmatched,
            entry.area,
            entry.path.as_str(),
            target
        );
    }
    out.push('\n');

    out.push_str("## Crates owning likely targets\n\n");
    out.push_str(
        "`owns` counts files with an accepted module; `?` counts files where the crate is\n\
         only the best below-threshold suggestion.\n\n",
    );
    out.push_str("| Crate | Area | Files owned | Unmatched owned | Files ? | Unmatched ? |\n");
    out.push_str("| --- | --- | ---: | ---: | ---: | ---: |\n");
    for entry in &report.crates {
        let _ = writeln!(
            out,
            "| `{}` | `{}` | {} | {} | {} | {} |",
            entry.crate_name,
            entry.area,
            entry.owned_files,
            entry.owned_unmatched,
            entry.suggested_files,
            entry.suggested_unmatched
        );
    }
    out
}

fn gap_text(report: &GapReport) -> String {
    let mut out = String::from("Parity gap report\n");
    let _ = writeln!(
        out,
        "  {} C++ tests: {} matched, {} unmatched across {} files",
        report.cpp_tests, report.matched, report.unmatched, report.files
    );
    let _ = writeln!(
        out,
        "  Rust path: {} exists, {} suggested, {} none\n",
        report.path_exists, report.path_suggested, report.path_missing
    );
    out.push_str(&format!(
        "{:<10} {:>6} {:>10} {:>8} {:>10} {:>8}\n",
        "area", "files", "unmatched", "exists", "suggested", "none"
    ));
    for entry in &report.areas {
        let _ = writeln!(
            out,
            "{:<10} {:>6} {:>10} {:>8} {:>10} {:>8}",
            entry.area,
            entry.files,
            entry.unmatched,
            entry.path_exists,
            entry.path_suggested,
            entry.path_missing
        );
    }
    let _ = writeln!(
        out,
        "{:<10} {:>6} {:>10} {:>8} {:>10} {:>8}\n",
        "total", report.files, report.unmatched, report.path_exists, report.path_suggested, report.path_missing
    );

    out.push_str("Top files:\n");
    for (rank, entry) in report.top_files.iter().enumerate() {
        let target = match (&entry.crate_name, &entry.module) {
            (Some(krate), Some(module)) if entry.path == RustPathKind::Exists => {
                format!("{krate}/{module}")
            }
            (Some(krate), Some(module)) => format!("?{krate}/{module}"),
            (Some(krate), None) => krate.clone(),
            _ => "-".to_owned(),
        };
        let _ = writeln!(
            out,
            "{:>2}. {:<40} {:>5}  {:<8} {:<9} {}",
            rank + 1,
            entry.file,
            entry.unmatched,
            entry.area,
            entry.path.as_str(),
            target
        );
    }
    out
}

fn json_quote(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn json_opt_string(value: Option<&str>) -> String {
    value.map(json_quote).unwrap_or_else(|| "null".to_owned())
}

fn gap_json(report: &GapReport) -> String {
    let areas: Vec<String> = report
        .areas
        .iter()
        .map(|entry| {
            format!(
                "{{\"area\": {}, \"files\": {}, \"unmatched\": {}, \"path_exists\": {}, \"path_suggested\": {}, \"path_missing\": {}}}",
                json_quote(&entry.area),
                entry.files,
                entry.unmatched,
                entry.path_exists,
                entry.path_suggested,
                entry.path_missing
            )
        })
        .collect();
    let prefixes: Vec<String> = report
        .prefixes
        .iter()
        .map(|entry| {
            format!(
                "{{\"prefix\": {}, \"area\": {}, \"files\": {}, \"unmatched\": {}}}",
                json_quote(&entry.prefix),
                json_quote(&entry.area),
                entry.files,
                entry.unmatched
            )
        })
        .collect();
    let top_files: Vec<String> = report
        .top_files
        .iter()
        .map(|entry| {
            format!(
                "{{\"file\": {}, \"unmatched\": {}, \"area\": {}, \"path\": {}, \"crate\": {}, \"module\": {}}}",
                json_quote(&entry.file),
                entry.unmatched,
                json_quote(&entry.area),
                json_quote(entry.path.as_str()),
                json_opt_string(entry.crate_name.as_deref()),
                json_opt_string(entry.module.as_deref())
            )
        })
        .collect();
    let crates: Vec<String> = report
        .crates
        .iter()
        .map(|entry| {
            format!(
                "{{\"crate\": {}, \"area\": {}, \"owned_files\": {}, \"owned_unmatched\": {}, \"suggested_files\": {}, \"suggested_unmatched\": {}}}",
                json_quote(&entry.crate_name),
                json_quote(&entry.area),
                entry.owned_files,
                entry.owned_unmatched,
                entry.suggested_files,
                entry.suggested_unmatched
            )
        })
        .collect();
    format!(
        "{{\n  \"cpp_tests\": {},\n  \"matched\": {},\n  \"unmatched\": {},\n  \"files\": {},\n  \"path_exists\": {},\n  \"path_suggested\": {},\n  \"path_missing\": {},\n  \"areas\": [{}],\n  \"prefixes\": [{}],\n  \"top_files\": [{}],\n  \"crates\": [{}]\n}}\n",
        report.cpp_tests,
        report.matched,
        report.unmatched,
        report.files,
        report.path_exists,
        report.path_suggested,
        report.path_missing,
        areas.join(", "),
        prefixes.join(", "),
        top_files.join(", "),
        crates.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::CppTest;
    use crate::mapping::{Rules, map_tests};
    use crate::rust_tests::RustTest;
    use crate::triage::build_triage;

    #[test]
    fn crate_families_map_to_areas() {
        assert_eq!(crate_area("lynx-core"), "core");
        assert_eq!(crate_area("lynx-core-h"), "core");
        assert_eq!(crate_area("lynx-ui-b"), "ui");
        assert_eq!(crate_area("lynx-dsp-c"), "dsp");
        assert_eq!(crate_area("lynx-fx"), "dsp");
        assert_eq!(crate_area("lynx-engine-j"), "engine");
        assert_eq!(crate_area("lynx-formats-e"), "formats");
        assert_eq!(crate_area("lynx-codecs-c"), "formats");
        assert_eq!(crate_area("lynx-pluginmodel"), "plugin");
        assert_eq!(crate_area("lynx-bridge-b"), "bridge");
        assert_eq!(crate_area("lynx-platform-e"), "platform");
        assert_eq!(crate_area("lynx-parity"), "other");
    }

    #[test]
    fn prefixes_stop_before_the_version_digits() {
        assert_eq!(file_prefix("FxAudit173dTests.inc"), "FxAudit");
        assert_eq!(file_prefix("DawProject190jfTests.inc"), "DawProject");
        assert_eq!(file_prefix("Q1b190rxTests.inc"), "Q");
        assert_eq!(file_prefix("PlainTests.inc"), "PlainTests");
    }

    #[test]
    fn aggregates_one_group_per_path_kind() {
        let cpp = [
            CppTest { file: "VideoTests.inc".into(), name: "video_clip".into() },
            CppTest { file: "VideoTests.inc".into(), name: "video_other".into() },
            CppTest { file: "Patch165Tests.inc".into(), name: "patch_one".into() },
            CppTest { file: "LostTests.inc".into(), name: "lost_one".into() },
        ];
        let rust = [RustTest { crate_name: Some("lynx-core".into()), path: "video::tests::video_clip".into() }];
        let modules: BTreeMap<String, String> = [
            ("video".to_owned(), "lynx-core".to_owned()),
            ("patcher".to_owned(), "lynx-core-e".to_owned()),
        ]
        .into_iter()
        .collect();
        let result = map_tests(&cpp, &rust, &Rules::default());
        let triage = build_triage(&cpp, &rust, &result, &modules);
        let report = build_gap_report(&triage, &BTreeMap::new());

        assert_eq!(report.unmatched, 3);
        assert_eq!(report.files, 3);
        assert_eq!(report.path_exists, 1);
        assert_eq!(report.path_suggested, 1);
        assert_eq!(report.path_missing, 1);
        assert_eq!(report.areas.iter().map(|area| area.unmatched).sum::<usize>(), 3);
        let patch = report.top_files.iter().find(|entry| entry.file == "Patch165Tests.inc").unwrap();
        assert_eq!(patch.path, RustPathKind::Suggested);
        assert!(report.crates.iter().any(|entry| entry.crate_name == "lynx-core-e"));
    }

    #[test]
    fn includes_map_to_source_areas() {
        assert_eq!(include_area("core/ApexLimiter.h"), Some("core"));
        assert_eq!(include_area("../src/ui/PlaylistComponent.cpp"), Some("ui"));
        assert_eq!(include_area("../tools/WavReader.h"), Some("other"));
        assert_eq!(include_area("third_party/pitchnet/PolyEngine.h"), Some("other"));
        assert_eq!(include_area("lame.h"), None);

        let text = "#include \"core/ApexLimiter.h\"\n#include \"core/Loudness.h\"\n#include \"ui/Theme.h\"\n";
        assert_eq!(include_file_area(text), Some("core"));
        assert_eq!(include_file_area("// no includes\n"), None);
    }

    // The preprocessor accepts whitespace (and block comments) between
    // the directive's tokens; only exact `#include "` used to be read.
    #[test]
    fn include_directives_may_use_preprocessor_spacing() {
        for (text, want) in [
            ("#include\"core/ApexLimiter.h\"\n", Some("core")),
            ("#  include   \"core/ApexLimiter.h\"\n", Some("core")),
            ("\t# include /* the limiter */ \"ui/Theme.h\"\n", Some("ui")),
            ("#include/*x*/\"engine/Render.h\"\n", Some("engine")),
            ("#includee \"core/ApexLimiter.h\"\n", None),
            ("x = \"#include \\\"core/ApexLimiter.h\\\"\";\n", None),
            ("#include <vector>\n", None),
        ] {
            assert_eq!(include_file_area(text), want, "{text:?}");
        }
        // The canonical spelling still reads through the same path.
        assert_eq!(include_file_area("#include \"core/Loudness.h\" // note\n"), Some("core"));
    }

    #[test]
    fn source_area_fills_only_the_unmapped_groups() {
        let cpp = [
            CppTest { file: "KnownTests.inc".into(), name: "known_case".into() },
            CppTest { file: "SourcedTests.inc".into(), name: "sourced_case".into() },
            CppTest { file: "BareTests.inc".into(), name: "bare_case".into() },
        ];
        let rust: [RustTest; 0] = [];
        let modules: BTreeMap<String, String> =
            [("video".to_owned(), "lynx-core".to_owned())].into_iter().collect();
        let result = map_tests(&cpp, &rust, &Rules::default());
        let triage = build_triage(&cpp, &rust, &result, &modules);
        let sources: BTreeMap<String, &'static str> =
            [("SourcedTests.inc".to_owned(), "ui")].into_iter().collect();
        let report = build_gap_report(&triage, &sources);

        // Source attribution changes the area, never the Rust path kind.
        let sourced = report.top_files.iter().find(|entry| entry.file == "SourcedTests.inc").unwrap();
        assert_eq!(sourced.area, "ui");
        assert_eq!(sourced.path, RustPathKind::Missing);
        assert_eq!(report.path_missing, 3);
        let unmapped = report.areas.iter().find(|entry| entry.area == "unmapped").unwrap();
        assert_eq!(unmapped.files, 2);
        assert_eq!(unmapped.unmatched, 2);
    }

    #[test]
    fn paths_and_test_names_are_parsed_conservatively() {
        assert_eq!(normalize("src/core/../ui/./Panel.h"), "src/ui/Panel.h");
        assert_eq!(leading_word("layer164_case").as_deref(), Some("layer"));
        assert_eq!(leading_word("mod190ox_case"), None, "three-letter prefixes are too weak");

        assert!(stem_matches_prefix("Layer", "layer"));
        assert!(stem_matches_prefix("LayerEditor", "layer"));
        assert!(stem_matches_prefix("ModelParams", "model"));
        assert!(!stem_matches_prefix("Read", "rea"));
        assert!(!stem_matches_prefix("Recorder", "rec"));

        let text = "TEST (first) { if (x) { auto s = \"}\"; } /* } */ }\nTEST (second) { }\n";
        let names = test_names(text);
        assert_eq!(names, ["first", "second"]);
        let blocks = test_blocks(text);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].0, "first");
        assert!(blocks[0].1.contains("auto s"));
        assert_eq!(blocks[1].1.trim(), "");
    }

    #[test]
    fn source_areas_follow_headers_names_and_bodies() {
        let dir = std::env::temp_dir().join(format!("lynx-parity-gap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for sub in ["tests", "src/core", "src/ui"] {
            fs::create_dir_all(dir.join(sub)).unwrap();
        }
        // An unknown direct include resolves to a core header that pulls in ui.
        fs::write(
            dir.join("src/core/Widget.h"),
            "#include \"ui/Alpha.h\"\n#include \"ui/Beta.h\"\n",
        )
        .unwrap();
        fs::write(dir.join("src/ui/Alpha.h"), "").unwrap();
        fs::write(dir.join("src/ui/Beta.h"), "").unwrap();
        fs::write(dir.join("tests/TransTests.inc"), "#include \"Widget.h\"\n").unwrap();
        // No module in the body; the test-name word matches a source stem.
        fs::write(dir.join("src/core/Layer.h"), "").unwrap();
        fs::write(dir.join("tests/LayerTests.inc"), "TEST (layer_case) { CHECK (1); }\nTEST (layer_other_case) { CHECK (1); }\n").unwrap();
        // The module named most in the body decides.
        fs::write(dir.join("src/ui/Panel.h"), "").unwrap();
        fs::write(
            dir.join("tests/BodyTests.inc"),
            "TEST (thing_case) { lynx::Panel p; Panel q; Panel r; }\n",
        )
        .unwrap();
        fs::write(dir.join("tests/EmptyTests.inc"), "TEST (zzz_case) { CHECK (1); }\n").unwrap();

        let areas = scan_cpp_source_areas(&dir.join("tests")).unwrap();
        assert_eq!(areas.get("TransTests.inc"), Some(&"ui"), "two ui headers beat one core");
        assert_eq!(areas.get("LayerTests.inc"), Some(&"core"));
        assert_eq!(areas.get("BodyTests.inc"), Some(&"ui"));
        assert!(!areas.contains_key("EmptyTests.inc"), "no evidence, no attribution");

        fs::remove_dir_all(&dir).unwrap();
    }
}
