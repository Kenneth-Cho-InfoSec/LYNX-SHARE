//! Parity and audit tooling for the LYNX SHARE Rust port.
//!
//! Three independent pieces:
//!
//! * [`index`] / [`rust_tests`] / [`mapping`] - compare the C++ test index with the Rust test list.
//! * [`runner`] - run the C++ oracle and the matching Rust test filter side by side.
//! * [`audit`] - scan the Rust sources for unfinished work, ignored tests and `unsafe`.
//!
//! [`report`] turns the results into text or Markdown, and `main.rs` is the CLI over all of it.

pub mod audit;
pub mod baseline;
pub mod diff;
pub mod gap;
pub mod index;
pub mod mapping;
pub mod report;
pub mod runner;
pub mod rust_tests;
pub mod triage;

pub use audit::{AuditReport, Finding, FindingKind, Severity, audit_source};
pub use baseline::{
    Baseline, BaselineCheck, BaselineNames, CppTestName, CrateBaseline, NewCppOnly, Regression,
    RegressionKind, compare_baseline,
};
pub use diff::{CppOnly, CrateDiff, RustOnly, RustOnlyStatus, build_crate_diff};
pub use gap::{
    AREAS, AreaGap, CrateGap, FileGap, GapReport, PrefixGap, RustPathKind, build_gap_report,
    crate_area, file_prefix, format_gap, format_gap_report, include_area, include_file_area,
    scan_cpp_source_areas,
};
pub use index::{CppTest, IndexError, parse_index};
pub use mapping::{
    ALIASES, MappingResult, Match, MatchKind, Rules, TEST_OVERRIDES, TestOverride, canonical,
    map_tests, map_tests_with, tokenize,
};
pub use report::{
    OutputFormat, format_audit, format_diff, format_parity, format_parity_explained,
    format_triage,
};
pub use runner::{CommandResult, RunRecord, run_and_store, run_cargo, run_oracle};
pub use rust_tests::{
    RustTest, attribute_crates, parse_rust_test_list, scan_crate_modules, test_name,
};
pub use triage::{CrateTriage, TriageGroup, TriageReport, TriageStatus, build_triage};
