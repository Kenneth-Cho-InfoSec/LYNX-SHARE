//! Oracle-driven checks: the C++ suite under `tests/*Tests.inc` is the source of truth.
//! `parity_index_matches_the_cpp_test_corpus` keeps `parity/test-index.tsv` in step with the
//! `TEST (...)` registrations, and `groove_classic_swing_matches_the_cpp_checks` reads the
//! expected values out of `Groove190fmTests.inc` and runs them against the Rust Groove code.

use lynx_core::song::groove::{apply, classic_swing_steps, factory_bank};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    // rust/crates/lynx-oracle-tests -> rust/crates -> rust -> the C++ tree
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn read(rel: &str) -> String {
    let path = repo_root().join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

/// Names registered by `TEST (name)` in a C++ test file.
fn cpp_test_names(source: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut rest = source;
    while let Some(at) = rest.find("TEST") {
        rest = &rest[at + 4..];
        let trimmed = rest.trim_start();
        let Some(after) = trimmed.strip_prefix('(') else { continue };
        let name: String = after
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            names.insert(name);
        }
    }
    names
}

#[test]
fn parity_index_matches_the_cpp_test_corpus() {
    let index = read("rust/parity/test-index.tsv");
    let mut by_file: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for (line_no, line) in index.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let (file, name) = line
            .split_once('\t')
            .unwrap_or_else(|| panic!("test-index.tsv:{} is not file<TAB>name", line_no + 1));
        assert!(
            seen.insert((file.to_string(), name.to_string())),
            "test-index.tsv:{} repeats {file} {name}",
            line_no + 1
        );
        by_file.entry(file.to_string()).or_default().insert(name.to_string());
    }
    assert!(!by_file.is_empty(), "the index is empty");

    for (file, indexed) in &by_file {
        let source = read(&format!("tests/{file}"));
        let registered = cpp_test_names(&source);
        let missing: Vec<_> = indexed.difference(&registered).collect();
        let extra: Vec<_> = registered.difference(indexed).collect();
        assert!(missing.is_empty(), "{file}: indexed but not registered: {missing:?}");
        assert!(extra.is_empty(), "{file}: registered but not indexed: {extra:?}");
    }
}

/// The integer after `std::vector<int> {` in the C++ file.
fn int_vector(source: &str) -> Vec<i32> {
    let at = source.find("std::vector<int> {").expect("the C++ steps vector");
    let body = &source[at + "std::vector<int> {".len()..];
    let body = &body[..body.find('}').expect("vector end")];
    body.split(',')
        .map(|v| v.trim().parse().expect("an int"))
        .collect()
}

/// `480 + 341` and `278` style integer expressions.
fn int_expr(text: &str) -> i64 {
    text.split('+').map(|term| term.trim().parse::<i64>().expect("an int term")).sum()
}

#[test]
fn groove_classic_swing_matches_the_cpp_checks() {
    let source = read("tests/Groove190fmTests.inc");
    assert_eq!(classic_swing_steps(), int_vector(&source).as_slice());

    // `const auto* s58 = named ("Swing 16ths 58 %");` -> the groove of that name
    let mut named: BTreeMap<String, String> = BTreeMap::new();
    for line in source.lines() {
        let Some((lhs, rhs)) = line.split_once("= named (\"") else { continue };
        let var = lhs.trim().trim_start_matches("const auto*").trim().to_string();
        let name = rhs.split('"').next().unwrap_or("").to_string();
        named.insert(var, name);
    }
    let bank = factory_bank();
    let groove = |var: &str| {
        let name = named.get(var).unwrap_or_else(|| panic!("no name for {var}"));
        bank.iter()
            .find(|e| &e.groove.name == name)
            .map(|e| &e.groove)
            .unwrap_or_else(|| panic!("the bank has no {name}"))
    };

    // `CHECK (groove::apply (*s58, 1.0f, 240, 0.8f, 0).start == 278);`
    let mut checked = 0;
    for line in source.lines() {
        let Some((call, want)) = line.split_once(".start ==") else { continue };
        let Some(args) = call.split_once("groove::apply (").map(|(_, rest)| rest) else { continue };
        let args: Vec<&str> = args.split(',').map(str::trim).collect();
        assert_eq!(args.len(), 5, "unexpected apply call: {line}");
        let var = args[0].trim_start_matches('*');
        if !named.contains_key(var) {
            continue; // another case's groove, not one of the named classic swings
        }
        let amount: f32 = args[1].trim_end_matches('f').parse().expect("amount");
        let start: i64 = args[2].parse().expect("start");
        let velocity: f32 = args[3].trim_end_matches('f').parse().expect("velocity");
        let bits: u32 = args[4].trim_end_matches(')').parse().expect("bits");
        let want = int_expr(want.split(')').next().unwrap_or(""));
        let got = apply(groove(var), amount, start, velocity, bits).start;
        assert_eq!(got, want, "{line}");
        checked += 1;
    }
    assert!(checked >= 7, "only {checked} apply checks were read from the C++ file");
}
