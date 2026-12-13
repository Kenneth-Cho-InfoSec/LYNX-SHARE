//! Checked-in parity baseline and regression comparison.
//!
//! The baseline is a TSV with per-crate counts plus optional name rows:
//!
//! ```text
//! # lynx-parity baseline v2
//! lynx-core	252	48	174
//! M	lynx-core	adr::tests::video174d_adr_cues_names_csv
//! R	lynx-core	song::video::tests::adding_cuts_what_it_covers
//! P	lynx-core	Video174dTests.inc	video174d_adr_cues_names_csv
//! ```
//!
//! The count rows are exactly the old v1 format, so a v1 file still parses and
//! checks. Name rows are what let `--diff` tell a genuinely new Rust test from a
//! pre-existing Rust-only one, and let `--fail-on-new-cpp-only` name the new C++
//! tests. `M` = matched Rust path, `R` = Rust-only path, `P` = C++-only test.

use std::collections::{BTreeMap, BTreeSet};

use crate::index::CppTest;
use crate::mapping::MappingResult;
use crate::rust_tests::{RustTest, crate_of};
use crate::triage::TriageReport;

/// A C++ test identity in the baseline.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CppTestName {
    /// The `tests/*Tests.inc` file.
    pub file: String,
    /// Registered test name.
    pub name: String,
}

/// Name rows for one crate (v2 baselines only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BaselineNames {
    /// Rust test paths that matched.
    pub matched: BTreeSet<String>,
    /// Rust test paths with no C++ counterpart.
    pub rust_only: BTreeSet<String>,
    /// C++ tests with no Rust counterpart.
    pub cpp_only: BTreeSet<CppTestName>,
}

/// One crate's baseline counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CrateBaseline {
    /// Tests matched to a C++ counterpart.
    pub matched: usize,
    /// Rust tests with no C++ counterpart.
    pub rust_only: usize,
    /// C++ tests with no Rust counterpart (attributed through the triage).
    pub cpp_only: usize,
}

/// The whole baseline, keyed by crate name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Baseline {
    /// Per-crate counts (present in both v1 and v2).
    pub per_crate: BTreeMap<String, CrateBaseline>,
    /// Per-crate names (v2 only).
    pub names: BTreeMap<String, BaselineNames>,
}

impl Baseline {
    /// Build the baseline from the index, mapping result, Rust tests and triage.
    pub fn from_data(
        cpp: &[CppTest],
        result: &MappingResult,
        rust: &[RustTest],
        triage: &TriageReport,
    ) -> Self {
        let mut names: BTreeMap<String, BaselineNames> = BTreeMap::new();
        for pair in &result.matches {
            let krate = crate_of(&rust[pair.rust_index]);
            names.entry(krate).or_default().matched.insert(rust[pair.rust_index].path.clone());
        }
        for &index in &result.unmatched_rust {
            let krate = crate_of(&rust[index]);
            names.entry(krate).or_default().rust_only.insert(rust[index].path.clone());
        }

        let group_crate: BTreeMap<&str, &str> = triage
            .groups
            .iter()
            .map(|group| {
                (group.file.as_str(), group.crate_name.as_deref().unwrap_or("(none)"))
            })
            .collect();
        for &index in &result.unmatched_cpp {
            let test = &cpp[index];
            let krate = group_crate.get(test.file.as_str()).copied().unwrap_or("(none)");
            names.entry(krate.to_owned()).or_default().cpp_only.insert(CppTestName {
                file: test.file.clone(),
                name: test.name.clone(),
            });
        }

        let per_crate = names
            .iter()
            .map(|(krate, entry)| {
                (
                    krate.clone(),
                    CrateBaseline {
                        matched: entry.matched.len(),
                        rust_only: entry.rust_only.len(),
                        cpp_only: entry.cpp_only.len(),
                    },
                )
            })
            .collect();
        Baseline { per_crate, names }
    }

    /// Total matched.
    pub fn matched(&self) -> usize {
        self.per_crate.values().map(|entry| entry.matched).sum()
    }

    /// Total Rust-only.
    pub fn rust_only(&self) -> usize {
        self.per_crate.values().map(|entry| entry.rust_only).sum()
    }

    /// Total C++-only.
    pub fn cpp_only(&self) -> usize {
        self.per_crate.values().map(|entry| entry.cpp_only).sum()
    }

    /// True when at least one name row was loaded.
    pub fn has_names(&self) -> bool {
        !self.names.is_empty()
    }

    /// Whether a Rust-only test is new relative to this baseline.
    ///
    /// `None` means the baseline has no names for that crate (legacy v1).
    pub fn is_new_rust_only(&self, krate: &str, path: &str) -> Option<bool> {
        self.names.get(krate).map(|names| !names.rust_only.contains(path))
    }

    /// Parse the TSV form (v1 counts or v2 counts + names).
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut baseline = Baseline::default();
        for (offset, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split('\t').collect();
            let line_number = offset + 1;
            match fields.as_slice() {
                ["M", krate, path] => {
                    baseline.names.entry((*krate).to_owned()).or_default().matched.insert((*path).to_owned());
                }
                ["R", krate, path] => {
                    baseline.names.entry((*krate).to_owned()).or_default().rust_only.insert((*path).to_owned());
                }
                ["P", krate, file, name] => {
                    baseline.names.entry((*krate).to_owned()).or_default().cpp_only.insert(CppTestName {
                        file: (*file).to_owned(),
                        name: (*name).to_owned(),
                    });
                }
                [krate, matched, rust_only, cpp_only] => {
                    let number = |field: &str| {
                        field.parse::<usize>().map_err(|_| {
                            format!("baseline line {line_number}: {field:?} is not a number")
                        })
                    };
                    let entry = CrateBaseline {
                        matched: number(matched)?,
                        rust_only: number(rust_only)?,
                        cpp_only: number(cpp_only)?,
                    };
                    if baseline.per_crate.insert((*krate).to_owned(), entry).is_some() {
                        return Err(format!(
                            "baseline line {line_number}: duplicate crate {krate:?}"
                        ));
                    }
                }
                _ => {
                    return Err(format!(
                        "baseline line {line_number}: expected 4 fields or a name row, got {}",
                        fields.len()
                    ))
                }
            }
        }
        Ok(baseline)
    }

    /// Render the TSV form (sorted by crate, then by name).
    pub fn to_tsv(&self) -> String {
        let mut out = String::from("# lynx-parity baseline v2\n# crate\tmatched\trust-only\tc++-only\n");
        for (krate, entry) in &self.per_crate {
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                krate, entry.matched, entry.rust_only, entry.cpp_only
            ));
        }
        out.push_str("# M matched Rust path, R Rust-only path, P C++-only file + name\n");
        for (krate, names) in &self.names {
            for path in &names.matched {
                out.push_str(&format!("M\t{krate}\t{path}\n"));
            }
            for path in &names.rust_only {
                out.push_str(&format!("R\t{krate}\t{path}\n"));
            }
            for test in &names.cpp_only {
                out.push_str(&format!("P\t{krate}\t{}\t{}\n", test.file, test.name));
            }
        }
        out
    }
}

/// What regressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegressionKind {
    /// Fewer tests matched than the baseline.
    MatchedDropped,
    /// More Rust tests have no C++ counterpart than the baseline.
    RustOnlyGrew,
}

impl RegressionKind {
    /// Stable lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            RegressionKind::MatchedDropped => "matched-dropped",
            RegressionKind::RustOnlyGrew => "rust-only-grew",
        }
    }
}

/// One regression against the baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Regression {
    /// Crate it happened in.
    pub crate_name: String,
    /// What kind.
    pub kind: RegressionKind,
    /// Baseline value.
    pub baseline: usize,
    /// Current value.
    pub current: usize,
}

/// A C++ test that is C++-only now but was not in the baseline.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NewCppOnly {
    /// Crate the C++ test is attributed to.
    pub crate_name: String,
    /// Test identity.
    pub test: CppTestName,
}

/// Result of comparing the checked-in baseline with the current numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BaselineCheck {
    /// Regressions that should fail the check.
    pub regressions: Vec<Regression>,
    /// Changes that are informational only.
    pub notes: Vec<String>,
    /// C++ tests that lost their Rust counterpart since the baseline.
    pub new_cpp_only: Vec<NewCppOnly>,
}

impl BaselineCheck {
    /// True when nothing regressed.
    pub fn ok(&self) -> bool {
        self.regressions.is_empty()
    }

    /// Human-readable summary.
    pub fn format(&self) -> String {
        let mut out = if self.ok() {
            String::from("Baseline check: OK\n")
        } else {
            String::from("Baseline check: FAILED\n")
        };
        for regression in &self.regressions {
            out.push_str(&format!(
                "  {}: {} ({} -> {})\n",
                regression.crate_name,
                regression.kind.as_str(),
                regression.baseline,
                regression.current
            ));
        }
        for new in &self.new_cpp_only {
            out.push_str(&format!(
                "  new-cpp-only: {}  {}  {}\n",
                new.crate_name, new.test.file, new.test.name
            ));
        }
        for note in &self.notes {
            out.push_str(&format!("  note: {note}\n"));
        }
        out
    }
}

/// Compare a checked-in baseline with the current numbers.
pub fn compare_baseline(baseline: &Baseline, current: &Baseline) -> BaselineCheck {
    let mut check = BaselineCheck::default();
    for (krate, expected) in &baseline.per_crate {
        let Some(now) = current.per_crate.get(krate) else {
            check.notes.push(format!("{krate}: missing from the current run"));
            continue;
        };
        if now.matched < expected.matched {
            check.regressions.push(Regression {
                crate_name: krate.clone(),
                kind: RegressionKind::MatchedDropped,
                baseline: expected.matched,
                current: now.matched,
            });
        }
        if now.rust_only > expected.rust_only {
            check.regressions.push(Regression {
                crate_name: krate.clone(),
                kind: RegressionKind::RustOnlyGrew,
                baseline: expected.rust_only,
                current: now.rust_only,
            });
        }
        if now.cpp_only != expected.cpp_only {
            check.notes.push(format!(
                "{krate}: c++-only changed {} -> {}",
                expected.cpp_only, now.cpp_only
            ));
        }
    }
    for krate in current.per_crate.keys() {
        if !baseline.per_crate.contains_key(krate) {
            check.notes.push(format!("{krate}: new crate, not in the baseline"));
        }
    }

    for (krate, names) in &current.names {
        match baseline.names.get(krate) {
            Some(expected) => {
                for test in &names.cpp_only {
                    if !expected.cpp_only.contains(test) {
                        check.new_cpp_only.push(NewCppOnly {
                            crate_name: krate.clone(),
                            test: test.clone(),
                        });
                    }
                }
            }
            None => {
                // v1 baseline: no names, fall back to the count difference.
                let expected = baseline.per_crate.get(krate).map_or(0, |entry| entry.cpp_only);
                let now = current.per_crate.get(krate).map_or(0, |entry| entry.cpp_only);
                if now > expected {
                    check.new_cpp_only.push(NewCppOnly {
                        crate_name: krate.clone(),
                        test: CppTestName {
                            file: "(unknown)".to_owned(),
                            name: format!("+{} unnamed", now - expected),
                        },
                    });
                }
            }
        }
    }
    check
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::{Rules, map_tests};
    use crate::triage::build_triage;

    fn baseline(rows: &[(&str, usize, usize, usize)]) -> Baseline {
        Baseline {
            per_crate: rows
                .iter()
                .map(|(krate, matched, rust_only, cpp_only)| {
                    (
                        (*krate).to_owned(),
                        CrateBaseline { matched: *matched, rust_only: *rust_only, cpp_only: *cpp_only },
                    )
                })
                .collect(),
            names: BTreeMap::new(),
        }
    }

    fn named(matched: &[&str], rust_only: &[&str], cpp_only: &[(&str, &str)]) -> BaselineNames {
        BaselineNames {
            matched: matched.iter().map(|s| (*s).to_owned()).collect(),
            rust_only: rust_only.iter().map(|s| (*s).to_owned()).collect(),
            cpp_only: cpp_only
                .iter()
                .map(|(file, name)| CppTestName { file: (*file).to_owned(), name: (*name).to_owned() })
                .collect(),
        }
    }

    #[test]
    fn legacy_count_tsv_still_parses() {
        let text = "# header\n\nlynx-core\t10\t2\t5\nlynx-dsp\t3\t0\t1\n";
        let parsed = Baseline::parse(text).unwrap();
        assert_eq!(parsed.per_crate.len(), 2);
        assert!(!parsed.has_names());
        assert_eq!(parsed.matched(), 13);
        assert_eq!(parsed.rust_only(), 2);
        assert_eq!(parsed.cpp_only(), 6);
        assert_eq!(parsed.is_new_rust_only("lynx-core", "anything"), None);
    }

    #[test]
    fn name_rows_round_trip() {
        let mut original = baseline(&[("lynx-core", 2, 1, 1)]);
        original.names.insert(
            "lynx-core".into(),
            named(
                &["a::tests::one", "a::tests::two"],
                &["b::tests::only"],
                &[("BTests.inc", "b_only")],
            ),
        );
        let parsed = Baseline::parse(&original.to_tsv()).unwrap();
        assert_eq!(parsed, original);
        assert!(parsed.has_names());
        assert_eq!(parsed.is_new_rust_only("lynx-core", "b::tests::only"), Some(false));
        assert_eq!(parsed.is_new_rust_only("lynx-core", "b::tests::new"), Some(true));
    }

    #[test]
    fn parse_skips_comments_and_rejects_bad_rows() {
        let text = "# header\n\nlynx-core\t1\t2\t3\n";
        assert_eq!(Baseline::parse(text).unwrap().per_crate.len(), 1);
        assert!(Baseline::parse("too\tfew\n").is_err());
        assert!(Baseline::parse("a\t1\tx\t3\n").is_err());
        assert!(Baseline::parse("a\t1\t2\t3\na\t1\t2\t3\n").is_err());
        assert!(Baseline::parse("M\tcrate\n").is_err());
    }

    #[test]
    fn check_is_ok_when_nothing_dropped() {
        let expected = baseline(&[("lynx-core", 10, 2, 5)]);
        let current = baseline(&[("lynx-core", 12, 1, 4)]);
        let check = compare_baseline(&expected, &current);
        assert!(check.ok());
        assert!(check.format().contains("Baseline check: OK"));
        assert!(check.notes.iter().any(|note| note.contains("c++-only changed 5 -> 4")));
    }

    #[test]
    fn check_fails_when_matches_drop() {
        let expected = baseline(&[("lynx-core", 10, 2, 5)]);
        let current = baseline(&[("lynx-core", 9, 2, 5)]);
        let check = compare_baseline(&expected, &current);
        assert!(!check.ok());
        assert_eq!(
            check.regressions,
            vec![Regression {
                crate_name: "lynx-core".into(),
                kind: RegressionKind::MatchedDropped,
                baseline: 10,
                current: 9,
            }]
        );
        assert!(check.format().contains("matched-dropped (10 -> 9)"));
    }

    #[test]
    fn check_fails_when_rust_only_grows() {
        let expected = baseline(&[("lynx-core", 10, 2, 5)]);
        let current = baseline(&[("lynx-core", 10, 3, 5)]);
        let check = compare_baseline(&expected, &current);
        assert!(!check.ok());
        assert_eq!(check.regressions[0].kind, RegressionKind::RustOnlyGrew);
        assert_eq!(check.regressions[0].baseline, 2);
        assert_eq!(check.regressions[0].current, 3);
    }

    #[test]
    fn check_notes_new_and_missing_crates() {
        let expected = baseline(&[("lynx-core", 10, 2, 5)]);
        let current = baseline(&[("lynx-dsp", 1, 0, 0)]);
        let check = compare_baseline(&expected, &current);
        assert!(check.ok());
        assert!(check.notes.iter().any(|note| note.contains("lynx-core: missing")));
        assert!(check.notes.iter().any(|note| note.contains("lynx-dsp: new crate")));
    }

    #[test]
    fn new_cpp_only_tests_are_detected_by_name() {
        let mut expected = baseline(&[("lynx-core", 1, 1, 1)]);
        expected.names.insert("lynx-core".into(), named(&["m"], &["r"], &[("ATests.inc", "old_cpp")]));
        let mut current = baseline(&[("lynx-core", 1, 1, 2)]);
        current.names.insert(
            "lynx-core".into(),
            named(&["m"], &["r"], &[("ATests.inc", "old_cpp"), ("BTests.inc", "new_cpp")]),
        );
        let check = compare_baseline(&expected, &current);
        assert_eq!(
            check.new_cpp_only,
            vec![NewCppOnly {
                crate_name: "lynx-core".into(),
                test: CppTestName { file: "BTests.inc".into(), name: "new_cpp".into() },
            }]
        );
        assert!(check.format().contains("new-cpp-only: lynx-core  BTests.inc  new_cpp"));
    }

    #[test]
    fn legacy_baseline_falls_back_to_cpp_only_counts() {
        let expected = baseline(&[("lynx-core", 1, 1, 1)]);
        let mut current = baseline(&[("lynx-core", 1, 1, 2)]);
        current.names.insert("lynx-core".into(), named(&[], &[], &[]));
        let check = compare_baseline(&expected, &current);
        assert_eq!(check.new_cpp_only.len(), 1);
        assert_eq!(check.new_cpp_only[0].test.name, "+1 unnamed");
    }

    #[test]
    fn from_data_matches_the_mapping_totals_and_records_names() {
        let cpp = [CppTest { file: "ATests.inc".into(), name: "shared_long_name".into() }];
        let rust = [RustTest {
            crate_name: Some("lynx-core".into()),
            path: "m::tests::shared_long_name".into(),
        }];
        let result = map_tests(&cpp, &rust, &Rules::default());
        let triage = build_triage(&cpp, &rust, &result, &BTreeMap::new());
        let built = Baseline::from_data(&cpp, &result, &rust, &triage);
        assert_eq!(built.matched(), result.matches.len());
        assert_eq!(built.rust_only(), result.unmatched_rust.len());
        assert_eq!(built.cpp_only(), result.unmatched_cpp.len());
        assert_eq!(built.per_crate["lynx-core"].matched, 1);
        assert!(built.names["lynx-core"].matched.contains("m::tests::shared_long_name"));
    }
}
