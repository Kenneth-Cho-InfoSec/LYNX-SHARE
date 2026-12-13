//! Text and Markdown rendering for the parity and audit results.

use std::collections::BTreeMap;

use crate::audit::{AuditReport, FindingKind, Severity};
use crate::diff::CrateDiff;
use crate::index::CppTest;
use crate::mapping::{MappingResult, Match, MatchKind};
use crate::rust_tests::{RustTest, crate_of};
use crate::triage::{TriageGroup, TriageReport};

/// Output flavour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    /// Plain text for a terminal.
    Text,
    /// GitHub-flavoured Markdown.
    Markdown,
    /// Machine-readable JSON for later agents.
    Json,
}

impl OutputFormat {
    /// Parse `text` / `txt` / `md` / `markdown` / `json`.
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "text" | "txt" => Some(OutputFormat::Text),
            "md" | "markdown" => Some(OutputFormat::Markdown),
            "json" => Some(OutputFormat::Json),
            _ => None,
        }
    }
}

struct ParityView<'a> {
    matched: BTreeMap<String, Vec<(&'a RustTest, &'a CppTest, &'a Match)>>,
    rust_only: BTreeMap<String, Vec<&'a RustTest>>,
    cpp_only: Vec<&'a CppTest>,
}

fn parity_view<'a>(
    result: &'a MappingResult,
    cpp: &'a [CppTest],
    rust: &'a [RustTest],
) -> ParityView<'a> {
    let mut matched: BTreeMap<String, Vec<(&RustTest, &CppTest, &Match)>> = BTreeMap::new();
    for pair in &result.matches {
        let rust_test = &rust[pair.rust_index];
        let cpp_test = &cpp[pair.cpp_index];
        matched.entry(crate_of(rust_test)).or_default().push((rust_test, cpp_test, pair));
    }
    let mut rust_only: BTreeMap<String, Vec<&RustTest>> = BTreeMap::new();
    for &index in &result.unmatched_rust {
        let rust_test = &rust[index];
        rust_only.entry(crate_of(rust_test)).or_default().push(rust_test);
    }
    let cpp_only = result.unmatched_cpp.iter().map(|&index| &cpp[index]).collect();
    ParityView { matched, rust_only, cpp_only }
}

/// Render the parity comparison, grouped per Rust crate.
pub fn format_parity(
    result: &MappingResult,
    cpp: &[CppTest],
    rust: &[RustTest],
    format: OutputFormat,
) -> String {
    format_parity_inner(result, cpp, rust, format, false)
}

/// Like [`format_parity`], but every pair also shows why it matched.
pub fn format_parity_explained(
    result: &MappingResult,
    cpp: &[CppTest],
    rust: &[RustTest],
    format: OutputFormat,
) -> String {
    format_parity_inner(result, cpp, rust, format, true)
}

fn format_parity_inner(
    result: &MappingResult,
    cpp: &[CppTest],
    rust: &[RustTest],
    format: OutputFormat,
    explain: bool,
) -> String {
    let view = parity_view(result, cpp, rust);
    match format {
        OutputFormat::Text => parity_text(&view, result, cpp.len(), rust.len(), explain),
        OutputFormat::Markdown => parity_markdown(&view, result, cpp.len(), rust.len(), explain),
        OutputFormat::Json => parity_json(result, cpp, rust, explain),
    }
}

fn explain_match(pair: &Match, result: &MappingResult) -> String {
    let significant = pair.shared.iter().filter(|token| token.len() >= 3).count();
    let how = match pair.kind {
        MatchKind::Exact => "exact test-name tokens (+100 bonus)",
        MatchKind::Tokens => "token overlap",
        MatchKind::Manual => "reviewed manual override",
    };
    format!(
        "{how}; shared [{}]; {significant} significant; score {} (min-score {}, min-shared {})",
        pair.shared.join(", "),
        pair.score,
        result.rules.min_score,
        result.rules.min_shared
    )
}

fn parity_text(
    view: &ParityView<'_>,
    result: &MappingResult,
    cpp_count: usize,
    rust_count: usize,
    explain: bool,
) -> String {
    let mut out = String::new();
    out.push_str("Parity report\n");
    out.push_str(&format!(
        "  C++ tests: {cpp_count}   Rust tests: {rust_count}\n  matched: {}   rust-only: {}   cpp-only: {}\n\n",
        result.matches.len(),
        result.unmatched_rust.len(),
        result.unmatched_cpp.len()
    ));

    out.push_str(&format!("{:<24} {:>8} {:>10}\n", "crate", "matched", "rust-only"));
    let mut crates: Vec<&String> = view.matched.keys().chain(view.rust_only.keys()).collect();
    crates.sort();
    crates.dedup();
    for krate in crates {
        let matched = view.matched.get(krate).map_or(0, Vec::len);
        let rust_only = view.rust_only.get(krate).map_or(0, Vec::len);
        out.push_str(&format!("{krate:<24} {matched:>8} {rust_only:>10}\n"));
    }

    for (krate, pairs) in &view.matched {
        out.push_str(&format!("\n{krate} matched ({})\n", pairs.len()));
        for (rust_test, cpp_test, pair) in pairs {
            out.push_str(&format!(
                "  [{:?} score={}] {}\n      -> {}  {}\n",
                pair.kind, pair.score, rust_test.path, cpp_test.file, cpp_test.name
            ));
            if explain {
                out.push_str(&format!("      why: {}\n", explain_match(pair, result)));
            }
        }
    }
    for (krate, tests) in &view.rust_only {
        out.push_str(&format!("\n{krate} Rust tests with no C++ counterpart ({})\n", tests.len()));
        for test in tests {
            out.push_str(&format!("  {}\n", test.path));
        }
    }

    out.push_str(&format!(
        "\nC++ tests with no Rust counterpart ({})\n",
        view.cpp_only.len()
    ));
    for test in &view.cpp_only {
        out.push_str(&format!("  {}  {}\n", test.file, test.name));
    }
    out
}

fn parity_markdown(
    view: &ParityView<'_>,
    result: &MappingResult,
    cpp_count: usize,
    rust_count: usize,
    explain: bool,
) -> String {
    let mut out = String::from("# Parity report\n\n");
    out.push_str(&format!(
        "C++ tests: **{cpp_count}** - Rust tests: **{rust_count}** - matched: **{}** - rust-only: **{}** - cpp-only: **{}**\n\n",
        result.matches.len(),
        result.unmatched_rust.len(),
        result.unmatched_cpp.len()
    ));

    out.push_str("| crate | matched | rust-only |\n| --- | ---: | ---: |\n");
    let mut crates: Vec<&String> = view.matched.keys().chain(view.rust_only.keys()).collect();
    crates.sort();
    crates.dedup();
    for krate in crates {
        let matched = view.matched.get(krate).map_or(0, Vec::len);
        let rust_only = view.rust_only.get(krate).map_or(0, Vec::len);
        out.push_str(&format!("| {krate} | {matched} | {rust_only} |\n"));
    }

    for (krate, pairs) in &view.matched {
        out.push_str(&format!("\n## {krate} matched\n\n"));
        for (rust_test, cpp_test, pair) in pairs {
            out.push_str(&format!(
                "- `{}` -> `{}` `{}` ({:?}, score {})\n",
                rust_test.path, cpp_test.file, cpp_test.name, pair.kind, pair.score
            ));
            if explain {
                out.push_str(&format!("  - why: {}\n", explain_match(pair, result)));
            }
        }
    }
    for (krate, tests) in &view.rust_only {
        out.push_str(&format!("\n## {krate} Rust-only\n\n"));
        for test in tests {
            out.push_str(&format!("- `{}`\n", test.path));
        }
    }

    out.push_str(&format!("\n## C++-only ({})\n\n", view.cpp_only.len()));
    for test in &view.cpp_only {
        out.push_str(&format!("- `{}` `{}`\n", test.file, test.name));
    }
    out
}

/// Render the source audit, ranked worst first.
pub fn format_audit(report: &AuditReport, format: OutputFormat) -> String {
    let severity = report.counts_by_severity();
    let summary = Severity::ALL
        .iter()
        .rev()
        .filter_map(|level| severity.get(level).map(|count| format!("{} {count}", level.label())))
        .collect::<Vec<_>>()
        .join("  ");

    let mut out = String::new();
    match format {
        OutputFormat::Text => {
            out.push_str(&format!(
                "Audit report ({} files scanned, {} findings)\n  {}\n\n",
                report.files_scanned,
                report.findings.len(),
                summary
            ));
            out.push_str("Ranked findings:\n");
            for (rank, finding) in report.findings.iter().enumerate() {
                out.push_str(&format!(
                    "  {:>3}. {:<8} {:<20} {} {}:{}  {}\n",
                    rank + 1,
                    finding.severity.label(),
                    finding.kind.label(),
                    finding.crate_name,
                    finding.file.display(),
                    finding.line,
                    finding.detail
                ));
            }
            out.push_str("\nUnsafe blocks:\n");
            for finding in report
                .findings
                .iter()
                .filter(|f| matches!(f.kind, FindingKind::UnsafeDocumented | FindingKind::UnsafeUndocumented))
            {
                let justification = match &finding.justification {
                    Some(text) if finding.kind == FindingKind::UnsafeDocumented => format!("documented: {text}"),
                    _ => "UNDOCUMENTED".to_owned(),
                };
                out.push_str(&format!(
                    "  {} {}:{}  {}\n",
                    finding.crate_name,
                    finding.file.display(),
                    finding.line,
                    justification
                ));
            }
        }
        OutputFormat::Markdown => {
            out.push_str(&format!(
                "# Audit report\n\n{} files scanned, {} findings: {}\n\n",
                report.files_scanned,
                report.findings.len(),
                summary
            ));
            out.push_str("| # | severity | kind | crate | location | detail |\n| ---: | --- | --- | --- | --- | --- |\n");
            for (rank, finding) in report.findings.iter().enumerate() {
                out.push_str(&format!(
                    "| {} | {} | {} | {} | `{}:{}` | {} |\n",
                    rank + 1,
                    finding.severity.label(),
                    finding.kind.label(),
                    finding.crate_name,
                    finding.file.display(),
                    finding.line,
                    escape_table(&finding.detail)
                ));
            }
            out.push_str("\n## Unsafe blocks\n\n");
            for finding in report
                .findings
                .iter()
                .filter(|f| matches!(f.kind, FindingKind::UnsafeDocumented | FindingKind::UnsafeUndocumented))
            {
                let justification = match &finding.justification {
                    Some(text) if finding.kind == FindingKind::UnsafeDocumented => format!("documented: {text}"),
                    _ => "**UNDOCUMENTED**".to_owned(),
                };
                out.push_str(&format!(
                    "- `{}:{}` - {}\n",
                    finding.file.display(),
                    finding.line,
                    justification
                ));
            }
        }
        OutputFormat::Json => out.push_str(&audit_json(report)),
    }
    out
}

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn quote_opt(text: Option<&str>) -> String {
    match text {
        Some(text) => quote(text),
        None => "null".to_owned(),
    }
}

fn json_strings(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|item| quote(item)).collect::<Vec<_>>().join(", "))
}

fn parity_json(result: &MappingResult, cpp: &[CppTest], rust: &[RustTest], explain: bool) -> String {
    let pairs: Vec<String> = result
        .matches
        .iter()
        .map(|pair| {
            let rust_test = &rust[pair.rust_index];
            let cpp_test = &cpp[pair.cpp_index];
            let why = if explain {
                let significant = pair.shared.iter().filter(|token| token.len() >= 3).count();
                format!(
                    ", \"why\": {{\"exact\": {}, \"significant_shared\": {}, \"min_score\": {}, \"min_shared\": {}}}",
                    pair.kind == MatchKind::Exact,
                    significant,
                    result.rules.min_score,
                    result.rules.min_shared
                )
            } else {
                String::new()
            };
            format!(
                "{{\"rust\": {}, \"crate\": {}, \"cpp_file\": {}, \"cpp\": {}, \"kind\": {}, \"score\": {}, \"shared\": {}{why}}}",
                quote(&rust_test.path),
                quote(&crate_of(rust_test)),
                quote(&cpp_test.file),
                quote(&cpp_test.name),
                quote(pair.kind.as_str()),
                pair.score,
                json_strings(&pair.shared)
            )
        })
        .collect();
    let rust_only: Vec<String> = result
        .unmatched_rust
        .iter()
        .map(|&index| {
            format!(
                "{{\"path\": {}, \"crate\": {}}}",
                quote(&rust[index].path),
                quote(&crate_of(&rust[index]))
            )
        })
        .collect();
    let cpp_only: Vec<String> = result
        .unmatched_cpp
        .iter()
        .map(|&index| {
            format!(
                "{{\"file\": {}, \"name\": {}}}",
                quote(&cpp[index].file),
                quote(&cpp[index].name)
            )
        })
        .collect();

    let mut per_crate: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for pair in &result.matches {
        per_crate.entry(crate_of(&rust[pair.rust_index])).or_default().0 += 1;
    }
    for &index in &result.unmatched_rust {
        per_crate.entry(crate_of(&rust[index])).or_default().1 += 1;
    }
    let crate_entries: Vec<String> = per_crate
        .iter()
        .map(|(krate, (matched, rust_only))| {
            format!(
                "{}: {{\"matched\": {matched}, \"rust_only\": {rust_only}}}",
                quote(krate)
            )
        })
        .collect();

    format!(
        "{{\n  \"cpp_tests\": {},\n  \"rust_tests\": {},\n  \"matched\": {},\n  \"unmatched_rust\": {},\n  \"unmatched_cpp\": {},\n  \"pairs\": [{}],\n  \"rust_only\": [{}],\n  \"cpp_only\": [{}],\n  \"per_crate\": {{{}}}\n}}\n",
        cpp.len(),
        rust.len(),
        result.matches.len(),
        result.unmatched_rust.len(),
        result.unmatched_cpp.len(),
        pairs.join(",\n    "),
        rust_only.join(",\n    "),
        cpp_only.join(",\n    "),
        crate_entries.join(", ")
    )
}

fn audit_json(report: &AuditReport) -> String {
    let findings: Vec<String> = report
        .findings
        .iter()
        .map(|finding| {
            format!(
                "{{\"kind\": {}, \"severity\": {}, \"crate\": {}, \"file\": {}, \"line\": {}, \"detail\": {}, \"justification\": {}}}",
                quote(finding.kind.label()),
                quote(finding.severity.label()),
                quote(&finding.crate_name),
                quote(&finding.file.display().to_string()),
                finding.line,
                quote(&finding.detail),
                quote_opt(finding.justification.as_deref())
            )
        })
        .collect();
    format!(
        "{{\n  \"files_scanned\": {},\n  \"findings\": [{}]\n}}\n",
        report.files_scanned,
        findings.join(",\n    ")
    )
}

/// Render the per-crate diff.
pub fn format_diff(diff: &CrateDiff, format: OutputFormat) -> String {
    match format {
        OutputFormat::Text => diff_text(diff),
        OutputFormat::Markdown => diff_markdown(diff),
        OutputFormat::Json => diff_json(diff),
    }
}

fn diff_text(diff: &CrateDiff) -> String {
    let mut out = format!(
        "Diff for crate {}\n  C++-only: {}   Rust-only: {}\n",
        diff.crate_name,
        diff.cpp_only_count(),
        diff.rust_only_count()
    );
    out.push_str(&format!("\nC++ tests with no Rust counterpart ({})\n", diff.cpp_only_count()));
    for (module, entries) in &diff.cpp_only {
        out.push_str(&format!("  module `{module}`\n"));
        for entry in entries {
            out.push_str(&format!("    {}  ({})\n", entry.name, entry.file));
        }
    }
    out.push_str(&format!(
        "\nRust tests with no C++ counterpart ({}, {} new)\n",
        diff.rust_only_count(),
        diff.new_rust_count()
    ));
    for (module, entries) in &diff.rust_only {
        out.push_str(&format!("  module `{module}`\n"));
        for entry in entries {
            out.push_str(&format!("    {}  [{}]\n", entry.path, entry.status.as_str()));
        }
    }
    out
}

fn diff_markdown(diff: &CrateDiff) -> String {
    let mut out = format!(
        "# Diff for `{}`\n\nC++-only: **{}** - Rust-only: **{}**\n",
        diff.crate_name,
        diff.cpp_only_count(),
        diff.rust_only_count()
    );
    out.push_str(&format!("\n## C++-only ({})\n", diff.cpp_only_count()));
    for (module, entries) in &diff.cpp_only {
        out.push_str(&format!("\n### `{module}`\n\n"));
        for entry in entries {
            out.push_str(&format!("- `{}` (`{}`)\n", entry.name, entry.file));
        }
    }
    out.push_str(&format!(
        "\n## Rust-only ({}, {} new)\n",
        diff.rust_only_count(),
        diff.new_rust_count()
    ));
    for (module, entries) in &diff.rust_only {
        out.push_str(&format!("\n### `{module}`\n\n"));
        for entry in entries {
            out.push_str(&format!("- `{}` [{}]\n", entry.path, entry.status.as_str()));
        }
    }
    out
}

fn diff_json(diff: &CrateDiff) -> String {
    let cpp: Vec<String> = diff
        .cpp_only
        .iter()
        .map(|(module, entries)| {
            let entries: Vec<String> = entries
                .iter()
                .map(|entry| {
                    format!("{{\"file\": {}, \"name\": {}}}", quote(&entry.file), quote(&entry.name))
                })
                .collect();
            format!("{}: [{}]", quote(module), entries.join(", "))
        })
        .collect();
    let rust: Vec<String> = diff
        .rust_only
        .iter()
        .map(|(module, entries)| {
            let entries: Vec<String> = entries
                .iter()
                .map(|entry| {
                    format!(
                        "{{\"path\": {}, \"status\": {}}}",
                        quote(&entry.path),
                        quote(entry.status.as_str())
                    )
                })
                .collect();
            format!("{}: [{}]", quote(module), entries.join(", "))
        })
        .collect();
    format!(
        "{{\n  \"crate\": {},\n  \"cpp_only\": {{{}}},\n  \"rust_only\": {{{}}}\n}}\n",
        quote(&diff.crate_name),
        cpp.join(", "),
        rust.join(", ")
    )
}

/// Render the triage of unmatched C++ tests.
pub fn format_triage(report: &TriageReport, format: OutputFormat) -> String {    match format {
        OutputFormat::Text => triage_text(report),
        OutputFormat::Markdown => triage_markdown(report),
        OutputFormat::Json => triage_json(report),
    }
}

fn triage_header(report: &TriageReport) -> String {
    format!(
        "{} C++ tests, {} Rust tests, {} matched, {} unmatched",
        report.cpp_tests, report.rust_tests, report.matched, report.unmatched_cpp
    )
}

fn display_crate(group: &TriageGroup) -> String {
    match (&group.crate_name, &group.suggested_crate) {
        (Some(krate), _) => krate.clone(),
        (None, Some(krate)) => format!("?{krate}"),
        (None, None) => "-".to_owned(),
    }
}

fn display_module(group: &TriageGroup) -> String {
    match (&group.module, &group.suggested_module) {
        (Some(module), _) => module.clone(),
        (None, Some(module)) => format!("?{module}"),
        (None, None) => "-".to_owned(),
    }
}

fn triage_text(report: &TriageReport) -> String {
    let mut out = format!("Triage report\n  {}\n\n", triage_header(report));
    out.push_str(&format!(
        "{:<40} {:<16} {:>7} {:>7} {:>7}  {:<15} {}\n",
        "C++ file", "crate", "total", "match", "unmatched", "status", "module"
    ));
    for group in &report.groups {
        out.push_str(&format!(
            "{:<40} {:<16} {:>7} {:>7} {:>7}  {:<15} {}\n",
            group.file,
            display_crate(group),
            group.total,
            group.matched,
            group.unmatched,
            group.status.as_str(),
            display_module(group)
        ));
    }
    out.push_str("\nPer crate:\n");
    out.push_str(&format!(
        "{:<24} {:>6} {:>7} {:>7} {:>9} {:>10}\n",
        "crate", "files", "total", "matched", "unmatched", "untested"
    ));
    for (krate, entry) in &report.by_crate {
        out.push_str(&format!(
            "{:<24} {:>6} {:>7} {:>7} {:>9} {:>10}\n",
            krate, entry.files, entry.total, entry.matched, entry.unmatched, entry.ported_untested
        ));
    }
    out
}

fn triage_markdown(report: &TriageReport) -> String {
    let mut out = String::from("# Parity triage\n\n");
    out.push_str(&format!("{}.\n\n", triage_header(report)));
    out.push_str("Status: `not-ported` (no Rust module), `ported-untested` (module exists, no test matched), `ported-partial` (some tests matched).\n\n");

    out.push_str("## By `tests/*Tests.inc`\n\n");
    out.push_str("Ranked by unmatched C++ cases. A `?` marks the best heuristic module when it was not accepted.\n\n");
    out.push_str("| # | C++ file | total | matched | unmatched | status | crate | module |\n");
    out.push_str("| ---: | --- | ---: | ---: | ---: | --- | --- | --- |\n");
    for (rank, group) in report.groups.iter().enumerate() {
        out.push_str(&format!(
            "| {} | `{}` | {} | {} | {} | {} | {} | {} |\n",
            rank + 1,
            group.file,
            group.total,
            group.matched,
            group.unmatched,
            group.status.as_str(),
            display_crate(group),
            display_module(group)
        ));
    }

    out.push_str("\n## By Rust crate\n\n");
    out.push_str("| crate | files | total | matched | unmatched | ported-untested | not-ported |\n");
    out.push_str("| --- | ---: | ---: | ---: | ---: | ---: | ---: |\n");
    for (krate, entry) in &report.by_crate {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} |\n",
            krate,
            entry.files,
            entry.total,
            entry.matched,
            entry.unmatched,
            entry.ported_untested,
            entry.not_ported
        ));
    }
    out
}

fn triage_json(report: &TriageReport) -> String {
    let groups: Vec<String> = report
        .groups
        .iter()
        .map(|group| {
            format!(
                "{{\"file\": {}, \"crate\": {}, \"module\": {}, \"suggested_module\": {}, \"suggested_crate\": {}, \"total\": {}, \"matched\": {}, \"unmatched\": {}, \"status\": {}}}",
                quote(&group.file),
                quote_opt(group.crate_name.as_deref()),
                quote_opt(group.module.as_deref()),
                quote_opt(group.suggested_module.as_deref()),
                quote_opt(group.suggested_crate.as_deref()),
                group.total,
                group.matched,
                group.unmatched,
                quote(group.status.as_str())
            )
        })
        .collect();
    let crates: Vec<String> = report
        .by_crate
        .iter()
        .map(|(krate, entry)| {
            format!(
                "{}: {{\"files\": {}, \"total\": {}, \"matched\": {}, \"unmatched\": {}, \"ported_untested\": {}, \"not_ported\": {}}}",
                quote(krate),
                entry.files,
                entry.total,
                entry.matched,
                entry.unmatched,
                entry.ported_untested,
                entry.not_ported
            )
        })
        .collect();
    format!(
        "{{\n  \"cpp_tests\": {},\n  \"rust_tests\": {},\n  \"matched\": {},\n  \"unmatched_cpp\": {},\n  \"groups\": [{}],\n  \"by_crate\": {{{}}}\n}}\n",
        report.cpp_tests,
        report.rust_tests,
        report.matched,
        report.unmatched_cpp,
        groups.join(",\n    "),
        crates.join(", ")
    )
}

fn escape_table(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::{AuditReport, Finding, FindingKind, Severity};
    use crate::mapping::map_tests;
    use crate::mapping::Rules;

    fn cpp(file: &str, name: &str) -> CppTest {
        CppTest { file: file.into(), name: name.into() }
    }

    fn rust(krate: &str, path: &str) -> RustTest {
        RustTest { crate_name: Some(krate.into()), path: path.into() }
    }

    #[test]
    fn parity_text_has_per_crate_sections_and_totals() {
        let cpp_tests = [
            cpp("ATests.inc", "video174d_adr_cues_names_csv"),
            cpp("BTests.inc", "only_in_cpp_long_name"),
        ];
        let rust_tests = [
            rust("lynx-core", "adr::tests::video174d_adr_cues_names_csv"),
            rust("lynx-dsp", "filters::tests::only_in_rust"),
        ];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let text = format_parity(&result, &cpp_tests, &rust_tests, OutputFormat::Text);
        assert!(text.contains("matched: 1"));
        assert!(text.contains("rust-only: 1"));
        assert!(text.contains("cpp-only: 1"));
        assert!(text.contains("lynx-core matched"));
        assert!(text.contains("lynx-dsp Rust tests with no C++ counterpart"));
        assert!(text.contains("C++ tests with no Rust counterpart"));
    }

    #[test]
    fn parity_markdown_uses_tables() {
        let cpp_tests = [cpp("ATests.inc", "shared_long_name")];
        let rust_tests = [rust("lynx-core", "m::tests::shared_long_name")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let md = format_parity(&result, &cpp_tests, &rust_tests, OutputFormat::Markdown);
        assert!(md.starts_with("# Parity report"));
        assert!(md.contains("| crate | matched | rust-only |"));
        assert!(md.contains("| lynx-core | 1 | 0 |"));
    }

    #[test]
    fn explained_output_shows_why_a_pair_matched() {
        let cpp_tests = [cpp("ATests.inc", "shared_long_name")];
        let rust_tests = [rust("lynx-core", "m::tests::shared_long_name")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());

        let text = format_parity_explained(&result, &cpp_tests, &rust_tests, OutputFormat::Text);
        assert!(text.contains("why: exact test-name tokens"));
        assert!(text.contains("min-score 5"));
        assert!(text.contains("min-shared 2"));

        let json = format_parity_explained(&result, &cpp_tests, &rust_tests, OutputFormat::Json);
        assert!(json.contains("\"why\": {"));
        assert!(json.contains("\"exact\": true"));

        let plain = format_parity(&result, &cpp_tests, &rust_tests, OutputFormat::Text);
        assert!(!plain.contains("why:"));
    }

    #[test]
    fn output_format_parses_aliases() {
        assert_eq!(OutputFormat::parse("MD"), Some(OutputFormat::Markdown));
        assert_eq!(OutputFormat::parse("txt"), Some(OutputFormat::Text));
        assert_eq!(OutputFormat::parse("JSON"), Some(OutputFormat::Json));
        assert_eq!(OutputFormat::parse("yaml"), None);
    }

    #[test]
    fn parity_json_contains_pairs_and_counts() {
        let cpp_tests = [cpp("ATests.inc", "shared_long_name"), cpp("BTests.inc", "lonely_name")];
        let rust_tests = [rust("lynx-core", "m::tests::shared_long_name")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let json = format_parity(&result, &cpp_tests, &rust_tests, OutputFormat::Json);
        assert!(json.contains("\"cpp_tests\": 2"));
        assert!(json.contains("\"rust_tests\": 1"));
        assert!(json.contains("\"kind\": \"exact\""));
        assert!(json.contains("\"per_crate\": {"));
        assert!(json.contains("\"lynx-core\": {\"matched\": 1, \"rust_only\": 0}"));
        assert!(json.contains("\"file\": \"BTests.inc\""));
    }

    #[test]
    fn audit_json_uses_null_for_missing_justification() {
        let json = format_audit(&sample_audit(), OutputFormat::Json);
        assert!(json.contains("\"files_scanned\": 2"));
        assert!(json.contains("\"justification\": null"));
        assert!(json.contains("\"justification\": \"// SAFETY: pointer is valid\""));
        assert!(json.contains("\"severity\": \"INFO\""));
    }

    fn sample_triage() -> TriageReport {
        use crate::triage::{CrateTriage, TriageGroup, TriageStatus};
        TriageReport {
            cpp_tests: 5,
            rust_tests: 2,
            matched: 1,
            unmatched_cpp: 4,
            groups: vec![
                TriageGroup {
                    file: "XTests.inc".into(),
                    crate_name: Some("lynx-core".into()),
                    module: Some("x".into()),
                    suggested_module: Some("x".into()),
                    suggested_crate: Some("lynx-core".into()),
                    total: 3,
                    matched: 1,
                    unmatched: 2,
                    status: TriageStatus::PortedPartial,
                },
                TriageGroup {
                    file: "YTests.inc".into(),
                    crate_name: None,
                    module: None,
                    suggested_module: Some("y".into()),
                    suggested_crate: Some("lynx-dsp".into()),
                    total: 1,
                    matched: 0,
                    unmatched: 1,
                    status: TriageStatus::NotPorted,
                },
            ],
            by_crate: std::collections::BTreeMap::from([
                (
                    "lynx-core".to_owned(),
                    CrateTriage { files: 1, total: 3, matched: 1, unmatched: 2, ported_untested: 0, not_ported: 0 },
                ),
                (
                    "(none)".to_owned(),
                    CrateTriage { files: 1, total: 1, matched: 0, unmatched: 1, ported_untested: 0, not_ported: 1 },
                ),
            ]),
        }
    }

    #[test]
    fn diff_formats_group_by_module() {
        use crate::diff::{CppOnly, RustOnly, RustOnlyStatus};
        let diff = CrateDiff {
            crate_name: "lynx-core".into(),
            cpp_only: std::collections::BTreeMap::from([(
                "video".into(),
                vec![CppOnly { file: "VTests.inc".into(), name: "video_beta".into() }],
            )]),
            rust_only: std::collections::BTreeMap::from([(
                "video::tests".into(),
                vec![RustOnly {
                    path: "video::tests::brand_new".into(),
                    status: RustOnlyStatus::New,
                }],
            )]),
        };
        let text = format_diff(&diff, OutputFormat::Text);
        assert!(text.contains("C++-only: 1"));
        assert!(text.contains("module `video`"));
        assert!(text.contains("video_beta  (VTests.inc)"));
        assert!(text.contains("video::tests::brand_new  [new]"));
        let markdown = format_diff(&diff, OutputFormat::Markdown);
        assert!(markdown.contains("### `video::tests`"));
        assert!(markdown.contains("1 new"));
        let json = format_diff(&diff, OutputFormat::Json);
        assert!(json.contains("\"cpp_only\": {"));
        assert!(json.contains("\"name\": \"video_beta\""));
        assert!(json.contains("\"status\": \"new\""));
    }

    #[test]
    fn triage_markdown_has_both_tables() {
        let md = format_triage(&sample_triage(), OutputFormat::Markdown);
        assert!(md.starts_with("# Parity triage"));
        assert!(md.contains("| 1 | `XTests.inc` | 3 | 1 | 2 | ported-partial | lynx-core | x |"));
        assert!(md.contains("| 2 | `YTests.inc` | 1 | 0 | 1 | not-ported | ?lynx-dsp | ?y |"));
        assert!(md.contains("| lynx-core | 1 | 3 | 1 | 2 | 0 | 0 |"));
    }

    #[test]
    fn triage_json_marks_missing_crate_and_module_as_null() {
        let json = format_triage(&sample_triage(), OutputFormat::Json);
        assert!(json.contains("\"file\": \"XTests.inc\""));
        assert!(json.contains("\"crate\": null"));
        assert!(json.contains("\"module\": null"));
        assert!(json.contains("\"suggested_module\": \"y\""));
        assert!(json.contains("\"status\": \"not-ported\""));
        assert!(json.contains("\"by_crate\": {"));
    }

    fn sample_audit() -> AuditReport {
        AuditReport {
            files_scanned: 2,
            findings: vec![
                Finding {
                    kind: FindingKind::Todo,
                    severity: Severity::High,
                    crate_name: "lynx-core".into(),
                    file: "lynx-core/src/a.rs".into(),
                    line: 3,
                    detail: "todo!()".into(),
                    justification: None,
                },
                Finding {
                    kind: FindingKind::UnsafeUndocumented,
                    severity: Severity::High,
                    crate_name: "lynx-platform".into(),
                    file: "lynx-platform/src/b.rs".into(),
                    line: 9,
                    detail: "unsafe block".into(),
                    justification: None,
                },
                Finding {
                    kind: FindingKind::UnsafeDocumented,
                    severity: Severity::Info,
                    crate_name: "lynx-platform".into(),
                    file: "lynx-platform/src/b.rs".into(),
                    line: 12,
                    detail: "unsafe block".into(),
                    justification: Some("// SAFETY: pointer is valid".into()),
                },
            ],
        }
    }

    #[test]
    fn audit_text_lists_ranked_findings_and_unsafe() {
        let text = format_audit(&sample_audit(), OutputFormat::Text);
        assert!(text.contains("2 files scanned, 3 findings"));
        assert!(text.contains("HIGH 2"));
        assert!(text.contains("INFO 1"));
        assert!(text.contains("Ranked findings:"));
        assert!(text.contains("Unsafe blocks:"));
        assert!(text.contains("UNDOCUMENTED"));
        assert!(text.contains("documented: // SAFETY: pointer is valid"));
        let todo = text.find("todo").unwrap();
        let documented = text.find("documented").unwrap();
        assert!(todo < documented);
    }

    #[test]
    fn audit_markdown_escapes_table_cells() {
        let mut report = sample_audit();
        report.findings[0].detail = "a | b".into();
        let md = format_audit(&report, OutputFormat::Markdown);
        assert!(md.contains("| 1 | HIGH | todo |"));
        assert!(md.contains("a \\| b"));
        assert!(md.contains("## Unsafe blocks"));
    }
}
