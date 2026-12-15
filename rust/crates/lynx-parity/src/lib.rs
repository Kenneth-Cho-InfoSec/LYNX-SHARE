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
pub use runner::{
    CommandResult, CppRunOutput, CppTestOutcome, NO_MATCH_FILTER, RunRecord, RunnerOptions,
    RustRunOutput, RustTestStatus, TestTiming, cargo_filter, format_cpp_run_output,
    format_list_output,
    format_slowest_footer, format_times_file, parse_cpp_run_output, parse_rust_run_output,
    parse_runner_options, parse_weights, read_weights_file, run_and_store,
    run_and_store_with_options, run_cargo, run_cargo_options, run_oracle, run_oracle_options,
    select_test_indices, selected_tests, shard_of, split_commas, runner_args, test_timings,
    write_times_file,
};
pub use rust_tests::{
    RustTest, attribute_crates, parse_rust_test_list, scan_crate_modules, test_name,
};
pub use triage::{CrateTriage, TriageGroup, TriageReport, TriageStatus, build_triage};
