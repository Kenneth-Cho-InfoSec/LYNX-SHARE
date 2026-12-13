//! Per-crate diff of the two suites: C++ tests with no Rust counterpart and
//! Rust tests with no C++ counterpart, grouped by module.

use std::collections::BTreeMap;

use crate::baseline::Baseline;
use crate::index::CppTest;
use crate::mapping::MappingResult;
use crate::rust_tests::{RustTest, crate_of, module_path};
use crate::triage::TriageReport;

/// One unmatched C++ test.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CppOnly {
    /// The `tests/*Tests.inc` file.
    pub file: String,
    /// Registered C++ test name.
    pub name: String,
}

/// Whether a Rust-only test is new relative to the baseline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RustOnlyStatus {
    /// Not in the baseline's Rust-only set.
    New,
    /// Already Rust-only in the baseline.
    Existing,
    /// The baseline has no names for this crate (legacy v1).
    Unknown,
}

impl RustOnlyStatus {
    /// Stable lowercase name used by text and JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            RustOnlyStatus::New => "new",
            RustOnlyStatus::Existing => "existing",
            RustOnlyStatus::Unknown => "unknown",
        }
    }
}

/// One Rust-only test.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RustOnly {
    /// Full test path.
    pub path: String,
    /// New/existing/unknown against the baseline.
    pub status: RustOnlyStatus,
}

/// The diff for one crate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrateDiff {
    /// Crate this diff is for.
    pub crate_name: String,
    /// Unmatched C++ tests, grouped by the Rust module the triage attributed them to.
    pub cpp_only: BTreeMap<String, Vec<CppOnly>>,
    /// Rust-only tests, grouped by their module path.
    pub rust_only: BTreeMap<String, Vec<RustOnly>>,
}

impl CrateDiff {
    /// Number of unmatched C++ tests.
    pub fn cpp_only_count(&self) -> usize {
        self.cpp_only.values().map(Vec::len).sum()
    }

    /// Number of Rust-only tests.
    pub fn rust_only_count(&self) -> usize {
        self.rust_only.values().map(Vec::len).sum()
    }

    /// Number of Rust-only tests that are new against the baseline.
    pub fn new_rust_count(&self) -> usize {
        self.rust_only
            .values()
            .flatten()
            .filter(|entry| entry.status == RustOnlyStatus::New)
            .count()
    }
}

/// Build the diff for one crate.
///
/// C++ tests are attributed through the triage (so a file with no accepted module
/// lands under `(unmapped)`); Rust tests use their crate attribution. When a
/// baseline with names is supplied, Rust-only tests are marked new or existing.
pub fn build_crate_diff(
    crate_name: &str,
    cpp: &[CppTest],
    rust: &[RustTest],
    result: &MappingResult,
    triage: &TriageReport,
    baseline: Option<&Baseline>,
) -> CrateDiff {
    let mut diff = CrateDiff { crate_name: crate_name.to_owned(), ..Default::default() };

    for &index in &result.unmatched_cpp {
        let test = &cpp[index];
        let Some(group) = triage.groups.iter().find(|group| group.file == test.file) else {
            continue;
        };
        if !crate_matches(group.crate_name.as_deref(), crate_name) {
            continue;
        }
        let module = group.module.clone().unwrap_or_else(|| "(unmapped)".to_owned());
        diff.cpp_only
            .entry(module)
            .or_default()
            .push(CppOnly { file: test.file.clone(), name: test.name.clone() });
    }

    for &index in &result.unmatched_rust {
        let test = &rust[index];
        if crate_of(test) != crate_name {
            continue;
        }
        let status = match baseline.and_then(|b| b.is_new_rust_only(crate_name, &test.path)) {
            Some(true) => RustOnlyStatus::New,
            Some(false) => RustOnlyStatus::Existing,
            None => RustOnlyStatus::Unknown,
        };
        let module = module_path(&test.path);
        let module = if module.is_empty() { "(root)" } else { module };
        diff.rust_only
            .entry(module.to_owned())
            .or_default()
            .push(RustOnly { path: test.path.clone(), status });
    }

    for entries in diff.cpp_only.values_mut() {
        entries.sort();
    }
    for entries in diff.rust_only.values_mut() {
        entries.sort();
    }
    diff
}

fn crate_matches(actual: Option<&str>, wanted: &str) -> bool {
    match actual {
        Some(krate) => krate == wanted,
        None => wanted == "(none)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::{Rules, map_tests};
    use crate::triage::build_triage;
    use std::collections::BTreeMap;

    fn cpp(file: &str, name: &str) -> CppTest {
        CppTest { file: file.into(), name: name.into() }
    }

    fn rust(krate: &str, path: &str) -> RustTest {
        RustTest { crate_name: Some(krate.into()), path: path.into() }
    }

    #[test]
    fn groups_cpp_only_by_module_and_rust_only_by_module_path() {
        let cpp_tests = [
            cpp("VideoTests.inc", "video_alpha"),
            cpp("VideoTests.inc", "video_beta"),
            cpp("LostTests.inc", "lost_gamma"),
        ];
        let rust_tests = [
            rust("lynx-core", "video::tests::alpha"),
            rust("lynx-core", "video::tests::brand_new"),
            rust("lynx-dsp", "filter::tests::other_crate"),
        ];
        let modules: BTreeMap<String, String> =
            [("video".to_owned(), "lynx-core".to_owned())].into_iter().collect();
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let triage = build_triage(&cpp_tests, &rust_tests, &result, &modules);

        let diff = build_crate_diff("lynx-core", &cpp_tests, &rust_tests, &result, &triage, None);
        assert_eq!(diff.cpp_only["video"].len(), 1);
        let rust_paths: Vec<_> = diff.rust_only["video::tests"].iter().map(|e| e.path.as_str()).collect();
        assert_eq!(rust_paths, ["video::tests::brand_new"]);
        assert!(!diff.rust_only.values().flatten().any(|e| e.path.contains("other_crate")));
        assert_eq!(diff.cpp_only_count(), 1);
        assert_eq!(diff.rust_only_count(), 1);
        assert!(diff.rust_only.values().flatten().all(|e| e.status == RustOnlyStatus::Unknown));
    }

    #[test]
    fn marks_new_rust_only_against_a_name_baseline() {
        use crate::baseline::BaselineNames;
        let rust_tests = [
            rust("lynx-core", "video::tests::old"),
            rust("lynx-core", "video::tests::new"),
        ];
        let result = map_tests(&[], &rust_tests, &Rules::default());
        let triage = build_triage(&[], &rust_tests, &result, &BTreeMap::new());
        let mut baseline = Baseline::default();
        baseline.names.insert(
            "lynx-core".into(),
            BaselineNames {
                rust_only: ["video::tests::old".to_owned()].into_iter().collect(),
                ..Default::default()
            },
        );

        let diff = build_crate_diff("lynx-core", &[], &rust_tests, &result, &triage, Some(&baseline));
        let entries: BTreeMap<_, _> =
            diff.rust_only["video::tests"].iter().map(|e| (e.path.as_str(), e.status)).collect();
        assert_eq!(entries["video::tests::old"], RustOnlyStatus::Existing);
        assert_eq!(entries["video::tests::new"], RustOnlyStatus::New);
        assert_eq!(diff.new_rust_count(), 1);
    }

    #[test]
    fn unported_cpp_tests_land_in_the_none_bucket() {
        let cpp_tests = [cpp("LostTests.inc", "lost_gamma")];
        let rust_tests: [RustTest; 0] = [];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let triage = build_triage(&cpp_tests, &rust_tests, &result, &BTreeMap::new());

        let diff = build_crate_diff("(none)", &cpp_tests, &rust_tests, &result, &triage, None);
        assert_eq!(diff.cpp_only["(unmapped)"][0].name, "lost_gamma");
        assert_eq!(diff.cpp_only["(unmapped)"][0].file, "LostTests.inc");
    }
}
