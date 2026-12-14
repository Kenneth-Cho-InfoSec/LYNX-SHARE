//! Real-data checks over the checked-in parity artifacts.
//!
//! The unit tests use small hand-written inputs; these tests run the same
//! parsers and the mapping heuristic over `parity/test-index.tsv`,
//! `parity/parity-baseline.tsv` and `parity/TRIAGE.md` so a change to the
//! tokenizer, the rules or a parser cannot silently drift from the data the
//! tooling was tuned on.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use lynx_parity::{
    Baseline, CppTest, Rules, RustTest, build_gap_report, build_triage, canonical,
    format_gap_report, map_tests, parse_index, scan_cpp_source_areas, scan_crate_modules, tokenize,
};

const INDEX: &str = include_str!("../../../parity/test-index.tsv");
const BASELINE: &str = include_str!("../../../parity/parity-baseline.tsv");
const TRIAGE: &str = include_str!("../../../parity/TRIAGE.md");
const GAP_REPORT: &str = include_str!("../../../parity/GAP_REPORT.md");

fn index() -> Vec<CppTest> {
    parse_index(INDEX).expect("checked-in index must parse")
}

fn baseline() -> Baseline {
    Baseline::parse(BASELINE).expect("checked-in baseline must parse")
}

/// Every Rust test path the baseline recorded, in file order.
///
/// The baseline sorts each crate's names, so this is not the original
/// `cargo test --list` order; the mapping tests below only rely on the set.
fn baseline_rust_tests() -> Vec<RustTest> {
    let baseline = baseline();
    let mut tests = Vec::new();
    for (krate, names) in &baseline.names {
        for path in names.matched.iter().chain(&names.rust_only) {
            tests.push(RustTest { crate_name: Some(krate.clone()), path: path.clone() });
        }
    }
    tests
}

#[test]
fn the_index_parses_every_registered_case_once() {
    let cpp = index();
    assert_eq!(cpp.len(), 4682);

    let unique: BTreeSet<(&str, &str)> =
        cpp.iter().map(|test| (test.file.as_str(), test.name.as_str())).collect();
    assert_eq!(unique.len(), cpp.len(), "duplicate (file, name) rows in the index");

    for test in &cpp {
        assert!(test.file.ends_with(".inc"), "not a tests/*Tests.inc file: {}", test.file);
        assert!(!test.name.is_empty());
        assert!(!test.name.chars().any(char::is_whitespace), "{}", test.name);
    }
}

#[test]
fn every_indexed_case_tokenizes_to_something() {
    for test in index() {
        assert!(!tokenize(&test.name).is_empty(), "no tokens for {}", test.name);
    }
}

#[test]
fn tokens_are_canonical_and_canonicalization_is_idempotent() {
    for test in index() {
        for token in tokenize(&test.name) {
            assert_eq!(canonical(&token), token, "tokenizer produced a non-canonical token");
        }
    }

    // Also the reviewed spellings and every word of the override names.
    for (from, to) in lynx_parity::ALIASES {
        assert_eq!(canonical(from), *to);
        assert_eq!(canonical(to), *to);
    }
    for entry in lynx_parity::TEST_OVERRIDES {
        let (rust, cpp) = match *entry {
            lynx_parity::TestOverride::Pair { rust, cpp } => (rust, cpp),
            lynx_parity::TestOverride::Reject { rust, cpp } => (rust, cpp),
        };
        for name in [rust, cpp] {
            for token in tokenize(name) {
                assert_eq!(canonical(&token), token, "{name} -> {token}");
            }
        }
    }
}

#[test]
fn the_three_artifacts_agree_on_the_totals() {
    let cpp = index();
    let baseline = baseline();

    assert_eq!(baseline.matched(), 2092);
    assert_eq!(baseline.rust_only(), 1487);
    assert_eq!(baseline.cpp_only(), 2590);
    assert_eq!(baseline.matched() + baseline.rust_only(), 3579);
    assert_eq!(baseline.matched() + baseline.cpp_only(), cpp.len());

    let expected =
        format!(
            "{} C++ tests, {} Rust tests, {} matched, {} unmatched.",
            cpp.len(),
            baseline.matched() + baseline.rust_only(),
            baseline.matched(),
            baseline.cpp_only()
        );
    let header = TRIAGE.lines().find(|line| line.contains("C++ tests")).unwrap_or("");
    assert_eq!(header.trim(), expected);
}

#[test]
fn every_baseline_cpp_only_name_is_in_the_index() {
    let cpp: BTreeSet<(String, String)> =
        index().into_iter().map(|test| (test.file, test.name)).collect();
    for (krate, names) in &baseline().names {
        for name in &names.cpp_only {
            assert!(
                cpp.contains(&(name.file.clone(), name.name.clone())),
                "{krate}: {} / {} not in the index",
                name.file,
                name.name
            );
        }
        for path in names.matched.iter().chain(&names.rust_only) {
            assert!(!tokenize(path).is_empty(), "{krate}: no tokens for {path}");
        }
    }
}

#[test]
fn the_baseline_round_trips_through_tsv() {
    let baseline = baseline();
    let reparsed = Baseline::parse(&baseline.to_tsv()).expect("own output must parse");
    assert_eq!(baseline, reparsed);
}

#[test]
fn mapping_the_real_index_reproduces_the_baseline() {
    let cpp = index();
    let rust = baseline_rust_tests();
    let result = map_tests(&cpp, &rust, &Rules::default());

    // Deterministic: the same input gives the same pairs.
    assert_eq!(result, map_tests(&cpp, &rust, &Rules::default()));

    // One-to-one and exhaustive bookkeeping.
    assert_eq!(result.matches.len() + result.unmatched_rust.len(), rust.len());
    assert_eq!(result.matches.len() + result.unmatched_cpp.len(), cpp.len());
    let mut rust_used = BTreeSet::new();
    let mut cpp_used = BTreeSet::new();
    for pair in &result.matches {
        assert!(rust_used.insert(pair.rust_index));
        assert!(cpp_used.insert(pair.cpp_index));
        assert!(!pair.shared.is_empty() || pair.kind == lynx_parity::MatchKind::Manual);
    }

    // The mapping is stable against the checked-in baseline, which was made
    // from the same rules and the same test paths.
    assert_eq!(result.matches.len(), 2092);

    // And so is the triage: the checked-in TRIAGE.md lists one table row per
    // file that still has unmatched cases.
    let report = build_triage(&cpp, &rust, &result, &BTreeMap::new());
    assert_eq!(report.cpp_tests, cpp.len());
    assert_eq!(report.rust_tests, rust.len());
    assert_eq!(report.matched, 2092);
    assert_eq!(report.unmatched_cpp, 2590);
    assert_eq!(report.groups.len(), 712);
    assert_eq!(report.groups.iter().map(|group| group.unmatched).sum::<usize>(), 2590);
    assert_eq!(report.groups[0].file, "FxAudit173dTests.inc");
}

#[test]
fn the_gap_report_matches_the_live_index() {
    let cpp = index();
    let rust = baseline_rust_tests();
    let result = map_tests(&cpp, &rust, &Rules::default());
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates");
    let modules = scan_crate_modules(&crates_dir).expect("crates directory must scan");
    let cpp_tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests");
    let source_areas =
        scan_cpp_source_areas(&cpp_tests_dir).expect("C++ tests directory must scan");
    let triage = build_triage(&cpp, &rust, &result, &modules);
    let report = build_gap_report(&triage, &source_areas);

    // Totals come straight from the live index and mapping, not from the file.
    assert_eq!(report.cpp_tests, cpp.len());
    assert_eq!(report.matched, 2092);
    assert_eq!(report.unmatched, 2590);
    assert_eq!(report.files, 712);
    assert_eq!(report.areas.iter().map(|area| area.unmatched).sum::<usize>(), report.unmatched);
    assert_eq!(
        report.path_exists + report.path_suggested + report.path_missing,
        report.unmatched
    );

    // The checked-in report must be the live one, so it cannot go stale silently.
    assert_eq!(
        GAP_REPORT,
        format_gap_report(&report),
        "parity/GAP_REPORT.md is stale; regenerate it with \
         `cargo run -p lynx-parity -- gap --rust-tests <cargo-test-list>`"
    );
}
