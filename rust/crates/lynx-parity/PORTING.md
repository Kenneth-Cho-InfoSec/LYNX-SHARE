# lynx-parity

Parity and audit tooling for the Rust port. It is a normal library plus a
`lynx-parity` binary; `cargo test -p lynx-parity` covers the parsers, the
matching rules, the audit rules and the report formatting.

This crate is tooling, not a port of a C++ translation unit.

## Layout

| file | what it does |
| --- | --- |
| `src/index.rs` | parses `parity/test-index.tsv` (C++ test file -> C++ test name) |
| `src/rust_tests.rs` | parses `cargo test -- --list`, maps module names to crates |
| `src/mapping.rs` | the Rust -> C++ matching heuristics, alias table and plural folding |
| `src/triage.rs` | groups unmatched C++ files, marks ported/not-ported |
| `src/baseline.rs` | checked-in parity baseline and regression comparison |
| `src/diff.rs` | per-crate C++-only / Rust-only listing |
| `src/audit.rs` | scans the crates for unfinished work, ignored tests and `unsafe` |
| `src/report.rs` | text/Markdown/JSON rendering |
| `src/runner.rs` | runs the oracle and `cargo test`, stores and parses both results; C++ runner `--filter`/`--shard`/`--weights` selection |
| `src/main.rs` | the CLI |

## Parity mapping rules

The two suites share no identifier space, so names are compared as token sets.
The rules (`mapping.rs` module docs) are:

1. Tokenize: split camelCase, letter/digit boundaries and non-alphanumeric
   characters, lowercase, then drop English filler words, `test`/`tests`/`inc`,
   one-character tokens and pure numbers. Version numbers such as `190` never
   decide a match.
2. Fold reviewed aliases (`ALIASES` in `mapping.rs`): tracker/track, FL-style
   abbreviations (`pat`, `chan`, `ins`, `smp`, `env`, `seq`, `mix`, `auto`),
   `fx`/`effects` -> `effect`, and joined module spellings (`midiout` -> `midi`).
   Then fold plurals (`tracks` -> `track`, `processes` -> `process`) while leaving
   words that only look plural (`bass`, `status`, `analysis`, `alias`) alone, and
   conservatively fold gerunds (`matching` -> `match`, `recordings` -> `record`).
   Gerund stems shorter than 4 characters are refused, so `mapping`/`settings`/
   `running` stay distinct from `map`/`set`/`run`. Tokens are deduplicated after
   folding.
3. Score shared tokens by length: 3-4 chars = 2, 5-7 = 3, 8+ = 4. The Rust side
   uses the whole path (module segments plus test name).
4. An exact match between the Rust test name tokens and the C++ name tokens gets
   a +100 bonus.
5. A pair needs at least `--min-shared` shared tokens of 3+ characters (default 2)
   and, for token matches, `--min-score` points (default 5).
6. Candidates are assigned greedily, best first, one-to-one. Ties break on the
   lower Rust index, then the lower C++ index, so the output is stable.
7. The reviewed `TEST_OVERRIDES` table is applied last: `Pair` forces a
   reviewed-correct weak match (`MatchKind::Manual`) and `Reject` forbids a
   coincidence. Every entry is exercised by a test.

Crate attribution (for grouping the report) walks `crates/*/src`: every directory
name and file stem is a module name owned by that crate; `lib.rs`/`main.rs`/`mod.rs`
stand for their directory. Tests that cannot be attributed are reported under
`(unattributed)`. Colliding module names resolve to the first crate in sorted order.

The heuristic is intentionally conservative about short names and will still
produce occasional weak pairs; each match prints its kind and score so a reviewer
can judge it.

## Triage

`triage` takes the same index and Rust test list, keeps only C++ files with
unmatched cases and ranks them by the number of unmatched tests. For each file it
looks for a Rust module whose tokens match the file stem (exact tokens score by
length, a shared prefix of 6+ chars scores 2) and classifies it:

| status | meaning |
| --- | --- |
| `not-ported` | no Rust module was accepted for the file |
| `ported-untested` | a module exists but no test from the file matched |
| `ported-partial` | a module exists and some tests matched |

A `?` in the crate/module columns is the best heuristic suggestion when it did
not reach the acceptance score. Reviewed `FILE_OVERRIDES` win over the heuristic
(exact file names or a prefix ending in `*`): cross-cutting `Parity*`/`Audit*`
suites are marked as having no single module, `CrashReport159Tests.inc` goes to
`lynx-platform/crash_handler`, and `SoundFont158Tests.inc` is not the text-font
preview. The table also redirects files the heuristic put on a merely shared word:
Apex limiter tests to `lynx-dsp/apex_limiter`, pattern lifecycle to
`lynx-core/pattern`, FLM note import to `lynx-formats/flm_import`, FL clip fades to
`lynx-core/fade_defaults`, lane tests to `lynx-platform/stacked_lanes`, live
scene capture to `lynx-engine/clip_launcher`, performance mode to
`lynx-engine/performance`, slot copy to `lynx-ui-b/channel_rack`, plugin "looks"
to `lynx-core-e/plugin_presets`, UI looks to `lynx-platform/theme_look`, key
guessing to `lynx-midi/keyregions` and DirectWave to `lynx-core-d/flsamplers`.
Mixed QA/user/FL/Qt/UI fix suites are marked as cross-cutting. Every table entry
is exercised by a test. Files whose names collide with this crate's own modules
are covered too: the FL-parity sweeps (`FlParity*`), the coverage-gap rounds
(`Gap*`/`Gaps*`) and the controller audit (`CtlAudit*`, `tools/CtlAudit.h`)
are cross-cutting, `QaFix190kqReportTests.inc` is the DAWproject import
report, and `SchedIndex190gpTests.inc` goes to `lynx-engine/scheduler` (the
`ScheduleIndex` buckets), so no C++ file is attributed to `lynx-parity`.
The C++ runner's text formats are read the way the C++ reads them:
`--shard` goes through `sscanf("%d/%d%c")` (each `%d` skips whitespace and
takes a sign, the `/` must follow immediately, any trailing character
fails) and the `--weights` file through `while (in >> name >> ms)` (`>>
double` consumes only the numeric prefix, and the first failed extraction
ends the read). The output side is the mirror pair: `format_list_output`
for `--list` (one name per line) and `format_cpp_run_output` for the
`main` print loop (name, `FAILED` lines, `time %.0f ms` — rounding
half-to-even, unlike the `--times` file's `llround` — slowest footer,
checks line), each round-tripping through `parse_cpp_run_output`.

`rust/parity/TRIAGE.md` is the checked-in Markdown output (regenerate with
`cargo run -p lynx-parity -- triage --rust-tests <file>`). The same data is
aggregated per Rust crate, with `(none)` for unported files.

## Baseline

`rust/parity/parity-baseline.tsv` is the checked-in snapshot. It starts with the
old v1 count rows (`crate`, `matched`, `rust-only`, `c++-only`), so a v1 file still
parses and checks, followed by v2 name rows: `M` matched Rust path, `R` Rust-only
path, `P` C++-only include file + test name. `--check` fails when a crate's matched
count drops or its Rust-only count grows; C++-only changes are printed as notes.
`--fail-on-new-cpp-only` additionally fails when a C++ test is C++-only now but was
not in the baseline (a v1 baseline falls back to a count increase).
`--write-baseline` refreshes it. The comparison lives in `baseline.rs` and is
unit-tested, including v1 compatibility and name-based detection.

A CI job runs, from `rust/`:

```sh
cargo test -p lynx-parity
cargo run -p lynx-parity -- report --rust-tests /tmp/rust-tests.txt --check --fail-on-new-cpp-only
```

It fails on a dropped match, unexpected Rust-only growth, or a newly unported C++
test.

## Diff

`--diff <crate>` lists all C++ test names with no Rust counterpart for that crate
(grouped by the module the triage attributed them to, with their include file)
and all Rust-only tests grouped by module path, marked `new`, `existing` or
`unknown` against the name-based baseline. It supports text, Markdown and JSON.

## JSON output

`report`, `triage` and `audit` accept `--json` (or `--format json`). `report` and
`audit` print JSON to stdout; `triage` writes `parity/TRIAGE.json` by default and
`--out -` prints it. The JSON is hand-written (no serde dependency) with stable
keys: counts, pair/group arrays and per-crate maps.

## Audit rules

Comments and string/char literals are blanked before scanning, so a `todo!` in
documentation or a string does not count. Stub macro names must start at an
identifier boundary (`mytodo!` is not a stub; `std::todo!` is), and a
`panic!` counts only when its own string message says "not implemented" --
the phrase in a trailing comment or an earlier string on the line does not.
The message literal may start (and span) lines after the call.

| finding | severity |
| --- | --- |
| `todo!`, `unimplemented!`, `panic!("not implemented")` | HIGH |
| `pub fn` with an empty body | HIGH |
| `unsafe` block/fn with no comment | HIGH |
| `#[ignore]` test (whitespace inside `#[ ... ]` counts, lookalike
custom attributes do not; also `ignore` inside `#[cfg_attr(...)]`) | MEDIUM |
| `unsafe` with a comment | INFO |

`unsafe` sites are `unsafe { ... }` blocks, `unsafe fn` definitions with a body,
`unsafe impl` items and `unsafe extern` blocks; function-pointer types such as
`unsafe extern "C" fn(i32)` are not counted. The
justification is the contiguous comment above the site (block comments included,
attributes skipped) plus a trailing comment on the same line.

## CLI

Run from `rust/`:

```sh
# Rust test list
cargo test -p lynx-core -- --list > /tmp/rust-tests.txt

# compare
cargo run -p lynx-parity -- report --rust-tests /tmp/rust-tests.txt
cargo run -p lynx-parity -- report --rust-tests /tmp/rust-tests.txt --json
cargo run -p lynx-parity -- report --rust-tests /tmp/rust-tests.txt --explain

# baseline and per-crate diff
cargo run -p lynx-parity -- report --rust-tests /tmp/rust-tests.txt --check
cargo run -p lynx-parity -- report --rust-tests /tmp/rust-tests.txt --write-baseline
cargo run -p lynx-parity -- report --rust-tests /tmp/rust-tests.txt --diff lynx-core

# triage unmatched C++ files (writes parity/TRIAGE.md)
cargo run -p lynx-parity -- triage --rust-tests /tmp/rust-tests.txt
cargo run -p lynx-parity -- triage --rust-tests /tmp/rust-tests.txt --json --out -

# run both suites for one filter and keep the logs side by side
cargo run -p lynx-parity -- run --crate lynx-core --filter video174d --out parity-logs

# C++ runner options pass through (--filter/--exclude repeatable, --shard i/n,
# --weights/--times <file>, --no-times, --list, positional FL Data folder;
# LYNX_TEST adds a filter group). Richer-than-plain-filter options reach the
# oracle as full runner argv, so the oracle script must forward "$@" (the
# checked-in scripts/oracle.sh joins its arguments into one --filter value
# and only accepts the plain single-filter form). The Rust side receives
# the single plain filter when there is one, else the whole crate's tests.
cargo run -p lynx-parity -- run --crate lynx-core --filter video174d --shard 1/2 --out parity-logs

# source audit
cargo run -p lynx-parity -- audit
cargo run -p lynx-parity -- audit --format markdown
```

`report` and `triage` also accept `--index`, `--crates-dir`, `--min-score` and
`--min-shared`. `triage` accepts `--out`. `run` accepts `--oracle`,
`--rust-dir` and the C++ runner options above (parsed by
`parse_runner_options`, errors match the C++ harness). `--rust-tests -`
reads stdin.

## Snapshot (2026-12-13)

Against the checked-in index (4,682 C++ tests) and 1,636 Rust tests from the
crates that build: 1,155 matched, 481 Rust-only, 3,527 C++-only.

Audit of 1,033 files: 318 documented `unsafe`, 157 undocumented `unsafe`, 14 empty
public functions, 3 `#[ignore]` tests, and no
`todo!`/`unimplemented!`/`panic!("not implemented")`.

## Limits

- The audit is a lightweight source scanner, not a compiler; it does not resolve
  macros or types.
- `run` stores the raw stdout/stderr of both suites plus `summary.md`.
  `summary.md` also carries the parsed per-test counts: C++ test names,
  their `FAILED` lines, times and the `<n> checks, <m> failures` footer
  (`parse_cpp_run_output`), and the Rust `... ok/FAILED/ignored` lines with
  the summed `test result:` totals (`parse_rust_run_output`). Parsing is
  line-based, so a test's own output that mimics those lines can confuse it.
  The cargo side only receives a plain single filter (`cargo_filter`);
  `--exclude`/`--shard`/several groups run the whole crate there. An
  empty filter group (`--filter ""` or `--filter ,`) is the exception:
  it matches nothing in the C++ runner, so cargo receives the
  impossible-substring sentinel `NO_MATCH_FILTER` instead of the whole
  crate (the oracle still gets the real empty `--filter` via full argv).
  `summary.md` re-renders the slowest-tests footer (`format_slowest_footer`,
  top 15) and `store` writes the `--times` file (`format_times_file`) when
  `--times <file>` is set, both from the parsed per-test times; with
  `--no-times` the C++ runner still times its tests and writes the file
  itself, so `store` preserves an existing oracle-written file rather
  than overwriting it with the (timeless) parsed form. Weights files
  are read through `read_weights_file`, mirroring `shardOf`'s open: an
  unreadable file is an empty map (index-modulo sharding).
- C++ tests have no crate, so C++-only tests are listed globally rather than per
  crate.
- Alias and plural folding is a reviewed heuristic, not a dictionary: unusual
  spellings can still miss, and a file stem may match a module for the wrong
  reason (the triage shows the chosen module so it can be checked).
