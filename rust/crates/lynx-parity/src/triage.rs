//! Triage of unmatched C++ tests: which `tests/*Tests.inc` groups still have no
//! Rust counterpart, whether a Rust module exists for them at all, and where the
//! work sits per crate.

use std::collections::BTreeMap;

use crate::index::CppTest;
use crate::mapping::{MappingResult, tokenize};
use crate::rust_tests::RustTest;

/// Whether a C++ test file has a Rust module behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TriageStatus {
    /// No Rust module matched the test file.
    NotPorted,
    /// A module exists but none of the file's tests matched.
    PortedUntested,
    /// A module exists and some, but not all, tests matched.
    PortedPartial,
}

impl TriageStatus {
    /// Stable lowercase name used by text and JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            TriageStatus::NotPorted => "not-ported",
            TriageStatus::PortedUntested => "ported-untested",
            TriageStatus::PortedPartial => "ported-partial",
        }
    }
}

/// Reviewed per-file decision that wins over the heuristic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverrideTarget {
    /// Redirect to a known crate/module.
    Module {
        /// Owning crate.
        crate_name: &'static str,
        /// Rust module.
        module: &'static str,
    },
    /// Reviewed as cross-cutting: no single Rust module owns the file.
    None,
}

/// Reviewed overrides for files the heuristic mis-attributes.
///
/// Keys are exact `tests/*Tests.inc` names, or a prefix ending in `*`.
pub const FILE_OVERRIDES: &[(&str, OverrideTarget)] = &[
    // Cross-cutting parity/regression suites: they exercise many modules, and the
    // `Parity`/`Audit` words used to pull them onto the tooling crate.
    ("Parity*", OverrideTarget::None),
    ("Audit*", OverrideTarget::None),
    // FL-parity sweeps (Sytrus/Harmor parameters, FLP import, effect raw
    // ranges, slide notes): cross-engine, and "parity" alone pulled them
    // onto this crate's own `lynx_parity` module.
    ("FlParity*", OverrideTarget::None),
    // Coverage-gap rounds (`gap190og`, `gaps190kf`, ...): clip loops,
    // picker selection, clip braces across the app; "gap" here is this
    // crate's gap-report module only by coincidence of name.
    ("Gap*", OverrideTarget::None),
    // The controller audit (`tools/CtlAudit.h`): every FL-native
    // generator's controls against its render, not this crate's source
    // audit.
    ("CtlAudit*", OverrideTarget::None),
    // Playlist scheduling buckets are the engine scheduler's
    // `ScheduleIndex`; "index" is not this crate's test index.
    (
        "SchedIndex190gpTests.inc",
        OverrideTarget::Module { crate_name: "lynx-engine", module: "scheduler" },
    ),
    // Crash reports belong to the platform crash handler, not to this crate's report.rs.
    (
        "CrashReport159Tests.inc",
        OverrideTarget::Module { crate_name: "lynx-platform", module: "crash_handler" },
    ),
    // SoundFont is a sample bank, not the text-font preview module.
    ("SoundFont158Tests.inc", OverrideTarget::None),
    // Apex is the limiter; "Fix" was all it shared with mingw_fixes.
    ("ApexFix190coTests.inc", OverrideTarget::Module { crate_name: "lynx-dsp", module: "apex_limiter" }),
    // Pattern lifecycle tests, not a generic "fix".
    ("Fix190eaTests.inc", OverrideTarget::Module { crate_name: "lynx-core", module: "pattern" }),
    // FLM note import belongs to the FLM importer, not core note code.
    ("FlmNotes190abTests.inc", OverrideTarget::Module { crate_name: "lynx-formats", module: "flm_import" }),
    // FL clip fade rendering; delete_fade is about removing fades.
    ("FlFades180dTests.inc", OverrideTarget::Module { crate_name: "lynx-core", module: "fade_defaults" }),
    // Automation/clip lanes are stacked_lanes, not the chord lane.
    ("Lanes177bTests.inc", OverrideTarget::Module { crate_name: "lynx-platform", module: "stacked_lanes" }),
    ("Lanes190ooTests.inc", OverrideTarget::Module { crate_name: "lynx-platform", module: "stacked_lanes" }),
    // Scene capture/duplicate is clip-launcher behaviour, not a "look".
    ("LiveWf190efScenesTests.inc", OverrideTarget::Module { crate_name: "lynx-engine", module: "clip_launcher" }),
    // Performance mode has its own module.
    ("PerfMode165Tests.inc", OverrideTarget::Module { crate_name: "lynx-engine", module: "performance" }),
    // Slot copy on a mixer strip belongs to the channel rack.
    ("SlotCopy190uaTests.inc", OverrideTarget::Module { crate_name: "lynx-ui-b", module: "channel_rack" }),
    // "Looks" here are plugin presets, not the theme.
    ("MasterLooks189kTests.inc", OverrideTarget::Module { crate_name: "lynx-core-e", module: "plugin_presets" }),
    // UI look/colour tests belong to theme_look.
    ("UiLook90Tests.inc", OverrideTarget::Module { crate_name: "lynx-platform", module: "theme_look" }),
    // Key guessing is musical key handling, not keyboard keys.
    ("KeyGuess184aTests.inc", OverrideTarget::Module { crate_name: "lynx-midi", module: "keyregions" }),
    // DirectWave is one of the FL samplers; the shared token was "wave".
    ("DirectWave190ajTests.inc", OverrideTarget::Module { crate_name: "lynx-core-d", module: "flsamplers" }),
    // Cross-cutting QA/regression fix suites: no single module owns them.
    ("QaFix190bjTests.inc", OverrideTarget::None),
    ("QaFix190bjATests.inc", OverrideTarget::None),
    ("QaFix190kqTests.inc", OverrideTarget::None),
    // The DAWproject import report's lists, not this crate's report.rs.
    ("QaFix190kqReportTests.inc", OverrideTarget::None),
    // Mixed user-reported fixes across settings, piano roll and browser.
    ("UserFix190ibTests.inc", OverrideTarget::None),
    // FL compatibility fixes across sampler, slices and crossfades.
    ("FlFix190eyTests.inc", OverrideTarget::None),
    // Qt5/UI fixes across selection, playlist and routing.
    ("Q5fix190rsTests.inc", OverrideTarget::None),
    // Held-note and interaction fixes across the UI.
    ("UiFixTests.inc", OverrideTarget::None),
    // The tools guide is documentation/tour content.
    ("ToolsGuide190vgTests.inc", OverrideTarget::None),
];

/// Look up the reviewed override for a C++ test file.
pub fn file_override(file: &str) -> Option<OverrideTarget> {
    FILE_OVERRIDES
        .iter()
        .find(|(key, _)| match key.strip_suffix('*') {
            Some(prefix) => file.starts_with(prefix),
            None => *key == file,
        })
        .map(|(_, target)| *target)
}

/// A Rust module that plausibly corresponds to a C++ test file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleMatch {
    /// Module name.
    pub module: String,
    /// Owning crate.
    pub crate_name: String,
    /// Match score; 2 or more is accepted.
    pub score: u32,
}

/// Minimum score for a module suggestion to be accepted.
pub const MODULE_MATCH_SCORE: u32 = 2;

/// One C++ test file with unmatched cases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriageGroup {
    /// The `tests/*Tests.inc` file.
    pub file: String,
    /// Crate owning the accepted Rust module, when one was found.
    pub crate_name: Option<String>,
    /// Accepted Rust module, when one was found.
    pub module: Option<String>,
    /// Best Rust module the heuristic saw, even below the acceptance threshold.
    pub suggested_module: Option<String>,
    /// Crate of [`TriageGroup::suggested_module`].
    pub suggested_crate: Option<String>,
    /// All C++ tests in the file.
    pub total: usize,
    /// How many of them the heuristic matched.
    pub matched: usize,
    /// How many are still unmatched.
    pub unmatched: usize,
    /// Ported/not-ported classification.
    pub status: TriageStatus,
}

/// Aggregated triage numbers for one Rust crate (or `(none)`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrateTriage {
    /// Number of C++ test files attributed to the crate.
    pub files: usize,
    /// All C++ tests in those files.
    pub total: usize,
    /// Matched C++ tests.
    pub matched: usize,
    /// Unmatched C++ tests.
    pub unmatched: usize,
    /// Files whose module exists but matched nothing.
    pub ported_untested: usize,
    /// Files with no Rust module.
    pub not_ported: usize,
}

/// The complete triage result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TriageReport {
    /// Total C++ tests in the index.
    pub cpp_tests: usize,
    /// Total Rust tests considered.
    pub rust_tests: usize,
    /// C++ tests matched by the heuristic.
    pub matched: usize,
    /// C++ tests left unmatched.
    pub unmatched_cpp: usize,
    /// Files with at least one unmatched test, ranked.
    pub groups: Vec<TriageGroup>,
    /// Per-crate totals, keyed by crate name (`(none)` when unported).
    pub by_crate: BTreeMap<String, CrateTriage>,
}

/// Build the triage from the index, the Rust tests, the mapping result and the
/// module -> crate map produced by [`crate::rust_tests::scan_crate_modules`].
pub fn build_triage(
    cpp: &[CppTest],
    rust: &[RustTest],
    result: &MappingResult,
    modules: &BTreeMap<String, String>,
) -> TriageReport {
    let mut cpp_matched = vec![false; cpp.len()];
    for pair in &result.matches {
        cpp_matched[pair.cpp_index] = true;
    }

    let mut by_file: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, test) in cpp.iter().enumerate() {
        by_file.entry(test.file.as_str()).or_default().push(index);
    }

    let mut groups = Vec::new();
    for (file, indices) in by_file {
        let total = indices.len();
        let matched = indices.iter().filter(|&&index| cpp_matched[index]).count();
        let unmatched = total - matched;
        if unmatched == 0 {
            continue;
        }
        let best = best_module(file, modules);
        let (accepted, suggested) = match file_override(file) {
            Some(OverrideTarget::Module { crate_name, module }) => {
                let found = ModuleMatch {
                    module: module.to_owned(),
                    crate_name: crate_name.to_owned(),
                    score: u32::MAX,
                };
                (Some(found.clone()), Some(found))
            }
            Some(OverrideTarget::None) => (None, None),
            None => {
                let accepted = best.clone().filter(|found| found.score >= MODULE_MATCH_SCORE);
                (accepted, best)
            }
        };
        let crate_name = accepted.as_ref().map(|found| found.crate_name.clone());
        let module = accepted.as_ref().map(|found| found.module.clone());
        let suggested_module = suggested.as_ref().map(|found| found.module.clone());
        let suggested_crate = suggested.as_ref().map(|found| found.crate_name.clone());
        let status = match (&accepted, matched) {
            (None, _) => TriageStatus::NotPorted,
            (Some(_), 0) => TriageStatus::PortedUntested,
            (Some(_), _) => TriageStatus::PortedPartial,
        };
        groups.push(TriageGroup {
            file: file.to_owned(),
            crate_name,
            module,
            suggested_module,
            suggested_crate,
            total,
            matched,
            unmatched,
            status,
        });
    }

    groups.sort_by(|a, b| {
        b.unmatched
            .cmp(&a.unmatched)
            .then(b.total.cmp(&a.total))
            .then(a.file.cmp(&b.file))
    });

    let mut by_crate: BTreeMap<String, CrateTriage> = BTreeMap::new();
    for group in &groups {
        let key = group.crate_name.clone().unwrap_or_else(|| "(none)".to_owned());
        let entry = by_crate.entry(key).or_default();
        entry.files += 1;
        entry.total += group.total;
        entry.matched += group.matched;
        entry.unmatched += group.unmatched;
        match group.status {
            TriageStatus::NotPorted => entry.not_ported += 1,
            TriageStatus::PortedUntested => entry.ported_untested += 1,
            TriageStatus::PortedPartial => {}
        }
    }

    TriageReport {
        cpp_tests: cpp.len(),
        rust_tests: rust.len(),
        matched: result.matches.len(),
        unmatched_cpp: result.unmatched_cpp.len(),
        groups,
        by_crate,
    }
}

/// Pick the module whose tokens best match a C++ test file stem.
///
/// Exact tokens score by length (3+ chars = 2 or 3); a shared prefix of 6+ chars
/// scores 2. Any positive score is kept as a suggestion; [`MODULE_MATCH_SCORE`]
/// (2) is what makes it an accepted attribution.
fn best_module(file: &str, modules: &BTreeMap<String, String>) -> Option<ModuleMatch> {
    let stem = file.strip_suffix(".inc").unwrap_or(file);
    let file_tokens = tokenize(stem);
    let mut best: Option<ModuleMatch> = None;
    for (module, crate_name) in modules {
        let module_tokens = tokenize(module);
        let score = module_score(&file_tokens, &module_tokens);
        if score == 0 {
            continue;
        }
        let candidate = ModuleMatch { module: module.clone(), crate_name: crate_name.clone(), score };
        best = match best {
            Some(current)
                if current.score > candidate.score
                    || (current.score == candidate.score
                        && current.module.len() <= candidate.module.len()) =>
            {
                Some(current)
            }
            _ => Some(candidate),
        };
    }
    best
}

fn module_score(file: &[String], module: &[String]) -> u32 {
    let mut score = 0;
    for left in file {
        for right in module {
            if left == right {
                score += match right.len() {
                    0..=2 => 1,
                    3..=4 => 2,
                    5..=7 => 3,
                    _ => 4,
                };
            } else {
                let (short, long) = if left.len() <= right.len() { (left, right) } else { (right, left) };
                if short.len() >= 4 && long.starts_with(short.as_str()) {
                    score += if short.len() >= 6 { 2 } else { 1 };
                }
            }
        }
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::{Rules, map_tests};

    fn cpp(file: &str, name: &str) -> CppTest {
        CppTest { file: file.into(), name: name.into() }
    }

    fn rust(krate: &str, path: &str) -> RustTest {
        RustTest { crate_name: Some(krate.into()), path: path.into() }
    }

    fn modules(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(module, krate)| ((*module).to_owned(), (*krate).to_owned())).collect()
    }

    #[test]
    fn groups_and_ranks_files_by_unmatched_cases() {
        let cpp_tests = [
            cpp("TrackerTests.inc", "tracker_clip"),
            cpp("TrackerTests.inc", "tracker_note"),
            cpp("UnknownTests.inc", "unknown_one"),
            cpp("UnknownTests.inc", "unknown_two"),
            cpp("VideoTests.inc", "video_one"),
        ];
        let rust_tests = [rust("lynx-core", "track::tests::tracker_clip")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let report = build_triage(&cpp_tests, &rust_tests, &result, &modules(&[
            ("track_icons", "lynx-core"),
            ("video", "lynx-core"),
        ]));

        assert_eq!(report.cpp_tests, 5);
        assert_eq!(report.groups.len(), 3);
        assert_eq!(report.groups[0].file, "UnknownTests.inc");
        assert_eq!(report.groups[0].unmatched, 2);
        assert_eq!(report.groups[0].status, TriageStatus::NotPorted);
        assert_eq!(report.groups[1].file, "TrackerTests.inc");
        assert_eq!(report.groups[1].matched, 1);
        assert_eq!(report.groups[1].unmatched, 1);
        assert_eq!(report.groups[1].status, TriageStatus::PortedPartial);
        assert_eq!(report.groups[2].file, "VideoTests.inc");
        assert_eq!(report.groups[2].status, TriageStatus::PortedUntested);
    }

    #[test]
    fn aggregates_per_crate() {
        let cpp_tests = [cpp("VideoTests.inc", "video_one"), cpp("LostTests.inc", "lost_one")];
        let rust_tests = [rust("lynx-core", "video::tests::other")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let report = build_triage(&cpp_tests, &rust_tests, &result, &modules(&[("video", "lynx-core")]));

        let core = &report.by_crate["lynx-core"];
        assert_eq!(core.files, 1);
        assert_eq!(core.unmatched, 1);
        assert_eq!(core.ported_untested, 1);
        let none = &report.by_crate["(none)"];
        assert_eq!(none.not_ported, 1);
    }

    #[test]
    fn module_matching_uses_aliases_and_prefixes() {
        let map = modules(&[("effects", "lynx-dsp"), ("controllerprofile", "lynx-platform")]);
        assert_eq!(best_module("FxTests.inc", &map).map(|m| m.module).as_deref(), Some("effects"));
        assert_eq!(
            best_module("ControllerProfiles190awTests.inc", &map)
                .map(|m| m.module)
                .as_deref(),
            Some("controllerprofile")
        );
        assert_eq!(best_module("CompletelyUnknownTests.inc", &map), None);
    }

    #[test]
    fn overrides_win_over_the_heuristic() {
        let map = modules(&[
            ("lynx_parity", "lynx-parity"),
            ("report", "lynx-parity"),
            ("gap", "lynx-parity"),
            ("index", "lynx-parity"),
            ("crash_handler", "lynx-platform"),
        ]);
        assert_eq!(file_override("Parity135fTests.inc"), Some(OverrideTarget::None));
        // Word collisions with this crate's own module names: the FL-parity
        // and coverage-gap rounds are cross-cutting, the controller audit
        // belongs to the tools, and the schedule index to the scheduler.
        for file in [
            "FlParity190piTests.inc",
            "FlParity190prTests.inc",
            "FlParity190tcTests.inc",
            "Gap169kTests.inc",
            "Gap190ogTests.inc",
            "Gaps190kfTests.inc",
            "CtlAudit170i3Tests.inc",
            "QaFix190kqReportTests.inc",
        ] {
            assert_eq!(file_override(file), Some(OverrideTarget::None), "{file}");
        }
        assert_eq!(
            file_override("SchedIndex190gpTests.inc"),
            Some(OverrideTarget::Module { crate_name: "lynx-engine", module: "scheduler" })
        );
        assert_eq!(
            file_override("CrashReport159Tests.inc"),
            Some(OverrideTarget::Module { crate_name: "lynx-platform", module: "crash_handler" })
        );
        assert_eq!(file_override("UnrelatedTests.inc"), None);

        let cpp_tests = [
            cpp("Parity135fTests.inc", "parity_loudness_case"),
            cpp("CrashReport159Tests.inc", "crash_report_written"),
            cpp("Gap190ogTests.inc", "gap190og_crop_clip_keeps_only_the_loop"),
            cpp("SchedIndex190gpTests.inc", "s190gp_schedule_buckets_same_events"),
        ];
        let rust_tests: [RustTest; 0] = [];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let report = build_triage(&cpp_tests, &rust_tests, &result, &map);

        let parity = report.groups.iter().find(|g| g.file == "Parity135fTests.inc").unwrap();
        assert_eq!(parity.status, TriageStatus::NotPorted);
        assert_eq!(parity.crate_name, None);
        assert_eq!(parity.module, None);
        assert_eq!(parity.suggested_module, None);

        let crash = report.groups.iter().find(|g| g.file == "CrashReport159Tests.inc").unwrap();
        assert_eq!(crash.crate_name.as_deref(), Some("lynx-platform"));
        assert_eq!(crash.module.as_deref(), Some("crash_handler"));

        // Even with a `gap` module present, a coverage-gap round is
        // cross-cutting; the schedule index lands on the engine scheduler.
        let gap = report.groups.iter().find(|g| g.file == "Gap190ogTests.inc").unwrap();
        assert_eq!(gap.status, TriageStatus::NotPorted);
        assert_eq!(gap.crate_name, None);
        assert_eq!(gap.suggested_module, None);
        let sched = report.groups.iter().find(|g| g.file == "SchedIndex190gpTests.inc").unwrap();
        assert_eq!(sched.crate_name.as_deref(), Some("lynx-engine"));
        assert_eq!(sched.module.as_deref(), Some("scheduler"));
    }

    #[test]
    fn every_reviewed_override_is_exercised() {
        let mut keys = std::collections::BTreeSet::new();
        for (key, target) in FILE_OVERRIDES {
            assert!(keys.insert(*key), "duplicate override key {key}");
            let file = match key.strip_suffix('*') {
                Some(prefix) => format!("{prefix}0Tests.inc"),
                None => (*key).to_owned(),
            };
            assert_eq!(file_override(&file), Some(*target), "override {key} for {file}");
        }
    }

    #[test]
    fn unported_group_keeps_a_below_threshold_suggestion() {
        let map = modules(&[("trackclips", "lynx-core")]);
        let cpp_tests = [cpp("TrackTests.inc", "track_case")];
        let rust_tests: [RustTest; 0] = [];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let report = build_triage(&cpp_tests, &rust_tests, &result, &map);
        let group = &report.groups[0];
        assert_eq!(group.status, TriageStatus::NotPorted);
        assert_eq!(group.module, None);
        assert_eq!(group.suggested_module.as_deref(), Some("trackclips"));
        assert_eq!(group.suggested_crate.as_deref(), Some("lynx-core"));
    }

    #[test]
    fn fully_matched_files_are_not_listed() {
        let cpp_tests = [cpp("VideoTests.inc", "video_clip")];
        let rust_tests = [rust("lynx-core", "video::tests::video_clip")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let report = build_triage(&cpp_tests, &rust_tests, &result, &modules(&[("video", "lynx-core")]));
        assert!(report.groups.is_empty());
        assert!(report.by_crate.is_empty());
    }

    #[test]
    fn status_names_are_stable() {
        assert_eq!(TriageStatus::NotPorted.as_str(), "not-ported");
        assert_eq!(TriageStatus::PortedUntested.as_str(), "ported-untested");
        assert_eq!(TriageStatus::PortedPartial.as_str(), "ported-partial");
    }
}
