//! Source audit for the Rust port.
//!
//! Scans every `.rs` file under a crates directory for unfinished work and risky code:
//!
//! * `todo!`, `unimplemented!` and `panic!("not implemented")`,
//! * public functions with an empty body,
//! * `#[ignore]` tests,
//! * `unsafe` blocks, `unsafe fn`s, `unsafe impl`s and `unsafe extern` blocks, together with the comment that justifies them.
//!
//! Comments and string literals are blanked before scanning, so a `todo!` mentioned
//! in documentation or a string does not count.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// How bad a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Documented `unsafe`; listed for review only.
    Info,
    /// A comment that does not clearly justify the `unsafe`.
    Low,
    /// An ignored test.
    Medium,
    /// Unfinished work or undocumented `unsafe`.
    High,
    /// Reserved for a source that cannot even be read.
    Critical,
}

impl Severity {
    /// Every level, least to most severe.
    pub const ALL: [Severity; 5] = [
        Severity::Info,
        Severity::Low,
        Severity::Medium,
        Severity::High,
        Severity::Critical,
    ];

    /// Short uppercase name used by the reports.
    pub fn label(self) -> &'static str {
        match self {
            Severity::Info => "INFO",
            Severity::Low => "LOW",
            Severity::Medium => "MEDIUM",
            Severity::High => "HIGH",
            Severity::Critical => "CRITICAL",
        }
    }
}

/// What was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingKind {
    /// `unsafe` with a justifying comment.
    UnsafeDocumented,
    /// `#[ignore]` on a test.
    IgnoredTest,
    /// `unsafe` with no comment at all.
    UnsafeUndocumented,
    /// A `pub fn` whose body is empty.
    EmptyPublicFn,
    /// `panic!("not implemented")`.
    PanicNotImplemented,
    /// `todo!`.
    Todo,
    /// `unimplemented!`.
    Unimplemented,
}

impl FindingKind {
    /// Short label used by the reports.
    pub fn label(self) -> &'static str {
        match self {
            FindingKind::UnsafeDocumented => "unsafe-documented",
            FindingKind::IgnoredTest => "ignored-test",
            FindingKind::UnsafeUndocumented => "unsafe-undocumented",
            FindingKind::EmptyPublicFn => "empty-public-fn",
            FindingKind::PanicNotImplemented => "panic-not-implemented",
            FindingKind::Todo => "todo",
            FindingKind::Unimplemented => "unimplemented",
        }
    }
}

/// One audit hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// What was found.
    pub kind: FindingKind,
    /// How bad it is.
    pub severity: Severity,
    /// Owning crate (first path component under the crates root).
    pub crate_name: String,
    /// File, relative to the crates root.
    pub file: PathBuf,
    /// 1-based line number.
    pub line: usize,
    /// Short description: symbol name or source excerpt.
    pub detail: String,
    /// The comment above an `unsafe`, when there is one.
    pub justification: Option<String>,
}

/// Everything one audit run found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditReport {
    /// All findings, already ranked worst first.
    pub findings: Vec<Finding>,
    /// Number of `.rs` files inspected.
    pub files_scanned: usize,
}

impl AuditReport {
    /// Findings worst first (also the order stored in [`AuditReport::findings`]).
    pub fn ranked(&self) -> &[Finding] {
        &self.findings
    }

    /// Count per severity.
    pub fn counts_by_severity(&self) -> BTreeMap<Severity, usize> {
        let mut counts = BTreeMap::new();
        for finding in &self.findings {
            *counts.entry(finding.severity).or_insert(0) += 1;
        }
        counts
    }

    /// Count per kind.
    pub fn counts_by_kind(&self) -> BTreeMap<FindingKind, usize> {
        let mut counts = BTreeMap::new();
        for finding in &self.findings {
            *counts.entry(finding.kind).or_insert(0) += 1;
        }
        counts
    }

    /// All findings of one kind.
    pub fn of_kind(&self, kind: FindingKind) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(move |finding| finding.kind == kind)
    }
}

/// Audit every Rust source under `root` (usually `rust/crates`).
pub fn audit_source(root: &Path) -> io::Result<AuditReport> {
    let mut files = Vec::new();
    collect_rust_files(root, &mut files)?;
    files.sort();

    let mut findings = Vec::new();
    for path in &files {
        let relative = path.strip_prefix(root).unwrap_or(path);
        let crate_name = relative
            .components()
            .next()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_else(|| "(root)".to_owned());
        let bytes = fs::read(path)?;
        let source = String::from_utf8_lossy(&bytes);
        audit_file(&source, relative, &crate_name, &mut findings);
    }

    findings.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then(a.kind.cmp(&b.kind))
            .then(a.crate_name.cmp(&b.crate_name))
            .then(a.file.cmp(&b.file))
            .then(a.line.cmp(&b.line))
    });

    Ok(AuditReport { findings, files_scanned: files.len() })
}

fn collect_rust_files(directory: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if !directory.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if matches!(name, "target" | ".git") {
                continue;
            }
            collect_rust_files(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn audit_file(source: &str, relative: &Path, crate_name: &str, findings: &mut Vec<Finding>) {
    let code = code_only(source);
    let lines = LineIndex::new(&code);
    let source_lines: Vec<&str> = source.lines().collect();
    let code_lines: Vec<&str> = code.lines().collect();

    for (index, code_line) in code_lines.iter().enumerate() {
        let line = index + 1;
        let source_line = source_lines.get(index).copied().unwrap_or("");
        let excerpt = truncate(source_line.trim(), 120);

        if contains_macro_call(code_line, "todo!") {
            findings.push(Finding {
                kind: FindingKind::Todo,
                severity: Severity::High,
                crate_name: crate_name.to_owned(),
                file: relative.to_owned(),
                line,
                detail: excerpt.clone(),
                justification: None,
            });
        }
        if contains_macro_call(code_line, "unimplemented!") {
            findings.push(Finding {
                kind: FindingKind::Unimplemented,
                severity: Severity::High,
                crate_name: crate_name.to_owned(),
                file: relative.to_owned(),
                line,
                detail: excerpt.clone(),
                justification: None,
            });
        }
        if ignore_attribute(&code_lines, index) {
            let test = next_fn_name(&code_lines, index).unwrap_or_else(|| "(unknown)".to_owned());
            findings.push(Finding {
                kind: FindingKind::IgnoredTest,
                severity: Severity::Medium,
                crate_name: crate_name.to_owned(),
                file: relative.to_owned(),
                line,
                detail: format!("ignored test {test}"),
                justification: None,
            });
        }
    }

    // `panic!` is scanned whole-file: its message literal may start lines
    // after the call. Call sites come from the blanked code (so a `panic!`
    // in a comment or string does not count); messages from the source at
    // the same byte offsets, which `code_only` preserves.
    let source_bytes = source.as_bytes();
    for at in macro_call_offsets(&code, "panic!") {
        let say_not_implemented = panic_message(source_bytes, at + "panic!".len())
            .is_some_and(|message| message.to_ascii_lowercase().contains("not implemented"));
        if say_not_implemented {
            let line = lines.line_of(at);
            let excerpt = truncate(
                source_lines.get(line - 1).copied().unwrap_or("").trim(),
                120,
            );
            findings.push(Finding {
                kind: FindingKind::PanicNotImplemented,
                severity: Severity::High,
                crate_name: crate_name.to_owned(),
                file: relative.to_owned(),
                line,
                detail: excerpt,
                justification: None,
            });
        }
    }

    for (line, name) in empty_public_fns(&code, &lines) {
        findings.push(Finding {
            kind: FindingKind::EmptyPublicFn,
            severity: Severity::High,
            crate_name: crate_name.to_owned(),
            file: relative.to_owned(),
            line,
            detail: format!("pub fn {name} has an empty body"),
            justification: None,
        });
    }

    for (line, column, kind) in unsafe_sites(&code) {
        let justification = justification_for(&source_lines, line - 1, column);
        let documented = justification.as_ref().is_some_and(|text| !text.trim().is_empty());
        let source_line = source_lines.get(line - 1).copied().unwrap_or("");
        let what = kind.label();
        findings.push(Finding {
            kind: if documented {
                FindingKind::UnsafeDocumented
            } else {
                FindingKind::UnsafeUndocumented
            },
            severity: if documented { Severity::Info } else { Severity::High },
            crate_name: crate_name.to_owned(),
            file: relative.to_owned(),
            line,
            detail: format!("{what}: {}", truncate(source_line.trim(), 100)),
            justification,
        });
    }
}

/// Byte offsets of `name!` macro calls in `line`: the name must start at an
/// identifier boundary, so `mytodo!()` or `x_unimplemented!()` are not stubs
/// (a path prefix such as `std::todo!` still counts).
fn macro_call_offsets(line: &str, name: &str) -> Vec<usize> {
    let bytes = line.as_bytes();
    let needle = name.as_bytes();
    let mut offsets = Vec::new();
    let mut index = 0;
    while index + needle.len() <= bytes.len() {
        if &bytes[index..index + needle.len()] == needle
            && (index == 0 || !is_ident_byte(bytes[index - 1]))
        {
            offsets.push(index);
            index += needle.len();
        } else {
            index += 1;
        }
    }
    offsets
}

fn contains_macro_call(line: &str, name: &str) -> bool {
    !macro_call_offsets(line, name).is_empty()
}

/// `#[ignore]` / `#[ignore = "why"]`, or `ignore` among the attribute arguments
/// of a `#[cfg_attr(...)]` (which may span lines).
/// `#[ignore]` with only whitespace between `#[` and the word, and the
/// word at an identifier boundary: `#[ignore_something]` and
/// `#[myignore]` are different (custom) attributes, not ignored tests.
fn has_ignore_attribute(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] == b'#' && bytes[index + 1] == b'[' {
            let mut cursor = index + 2;
            while bytes.get(cursor).is_some_and(|byte| byte.is_ascii_whitespace()) {
                cursor += 1;
            }
            if line[cursor..].starts_with("ignore")
                && !bytes.get(cursor + "ignore".len()).is_some_and(|byte| is_ident_byte(*byte))
            {
                return true;
            }
            index = cursor;
        } else {
            index += 1;
        }
    }
    false
}

fn ignore_attribute(code_lines: &[&str], index: usize) -> bool {
    let line = code_lines[index];
    if has_ignore_attribute(line) {
        return true;
    }
    if !line.contains("cfg_attr") {
        return false;
    }
    let mut text = line.to_owned();
    let start = line.find("cfg_attr").map_or(0, |at| at + "cfg_attr".len());
    let mut depth = paren_depth_until_closed(line, start, 0);
    let mut next = index + 1;
    while depth > 0 && next < code_lines.len() {
        text.push('\n');
        text.push_str(code_lines[next]);
        depth = paren_depth_until_closed(code_lines[next], 0, depth);
        next += 1;
    }
    cfg_attr_ignores(&text)
}

/// Add parentheses from `start`, stopping once the count returns to zero.
fn paren_depth_until_closed(text: &str, start: usize, mut depth: i32) -> i32 {
    for byte in text[start..].bytes() {
        match byte {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => continue,
        }
        if depth == 0 {
            return 0;
        }
    }
    depth
}

fn cfg_attr_ignores(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut search = 0;
    while let Some(found) = text[search..].find("cfg_attr") {
        let start = search + found;
        search = start + 1;
        if start > 0 && is_ident_byte(bytes[start - 1]) {
            continue;
        }
        let end = start + "cfg_attr".len();
        if bytes.get(end).is_some_and(|byte| is_ident_byte(*byte)) {
            continue;
        }
        let mut open = end;
        while matches!(bytes.get(open), Some(b' ') | Some(b'\t')) {
            open += 1;
        }
        if bytes.get(open) != Some(&b'(') {
            continue;
        }
        let mut depth = 0usize;
        let mut close = open;
        while close < bytes.len() {
            match bytes[close] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            close += 1;
        }
        if depth != 0 {
            continue;
        }
        // Arguments after the leading cfg predicate: a top-level `ignore`
        // word there is the ignore attribute.
        let inner = &text[open + 1..close];
        let mut depth = 0usize;
        let mut first_comma = None;
        for (at, byte) in inner.bytes().enumerate() {
            match byte {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    first_comma = Some(at);
                    break;
                }
                _ => {}
            }
        }
        if let Some(at) = first_comma
            && contains_ident(&inner[at + 1..], "ignore")
        {
            return true;
        }
    }
    false
}

fn contains_ident(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let needle = word.as_bytes();
    let mut index = 0;
    while index + needle.len() <= bytes.len() {
        if &bytes[index..index + needle.len()] == needle
            && (index == 0 || !is_ident_byte(bytes[index - 1]))
            && !bytes
                .get(index + needle.len())
                .is_some_and(|byte| is_ident_byte(*byte))
        {
            return true;
        }
        index += 1;
    }
    false
}

/// The string literal right after `panic!`, if any: whitespace and opening
/// parens may span lines, and a plain literal may itself span lines.
fn panic_message(bytes: &[u8], mut cursor: usize) -> Option<String> {
    while matches!(bytes.get(cursor), Some(b'(')) || bytes.get(cursor).is_some_and(|b| b.is_ascii_whitespace()) {
        cursor += 1;
    }
    match bytes.get(cursor) {
        Some(b'"') => {
            let mut end = cursor + 1;
            while end < bytes.len() {
                match bytes[end] {
                    b'\\' => end += 1,
                    b'"' => break,
                    _ => {}
                }
                end += 1;
            }
            Some(String::from_utf8_lossy(&bytes[cursor + 1..end.min(bytes.len())]).into_owned())
        }
        Some(b'b')
            if matches!(bytes.get(cursor + 1), Some(b'"') | Some(b'r')) =>
        {
            // `b"..."` byte string, or `br"..."`/`br#"..."#` raw byte string:
            // recurse so the quote/raw arms above handle the content.
            panic_message(bytes, cursor + 1)
        }
        Some(b'r') => {
            let (hashes, content) = raw_string_start(bytes, cursor)?;
            let end = skip_raw_string(bytes, content, hashes);
            let stop = end.saturating_sub(1 + hashes).max(content);
            Some(String::from_utf8_lossy(&bytes[content..stop]).into_owned())
        }
        _ => None,
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

/// Blank out comments and string/char literals while keeping byte offsets and newlines.
fn code_only(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = vec![b' '; bytes.len()];
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'\n' {
            out[index] = b'\n';
        }
    }
    let mut index = 0;
    let mut block_depth = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if block_depth > 0 {
            if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
                block_depth += 1;
                index += 2;
            } else if byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
                block_depth -= 1;
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            block_depth = 1;
            index += 2;
            continue;
        }
        // Raw byte/C string `br#"..."#` / `cr#"..."#` (or without hashes): at
        // the prefix letter (the `r` arm below cannot fire, its preceding byte
        // is the identifier byte `b`/`c`).
        if matches!(byte, b'b' | b'c')
            && bytes.get(index + 1) == Some(&b'r')
            && bytes.get(index.wrapping_sub(1)).is_none_or(|b| !is_ident_byte(*b))
            && let Some((hashes, content)) = raw_string_start(bytes, index + 1)
        {
            let next = skip_raw_string(bytes, content, hashes);
            placeholder(&mut out, index, next);
            index = next;
            continue;
        }
        if byte == b'r'
            && bytes.get(index.wrapping_sub(1)).is_none_or(|b| !is_ident_byte(*b))
            && let Some((hashes, content)) = raw_string_start(bytes, index)
        {
            let next = skip_raw_string(bytes, content, hashes);
            placeholder(&mut out, index, next);
            index = next;
            continue;
        }
        if byte == b'"' {
            let next = skip_string(bytes, index);
            placeholder(&mut out, index, next);
            index = next;
            continue;
        }
        if byte == b'\''
            && let Some(next) = skip_char_literal(bytes, index)
        {
            placeholder(&mut out, index, next);
            index = next;
            continue;
        }
        out[index] = byte;
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Fill a literal's bytes with a visible placeholder so a body that only returns a
/// string is not mistaken for an empty one. Newlines are preserved.
fn placeholder(out: &mut [u8], start: usize, end: usize) {
    for byte in &mut out[start..end] {
        if *byte != b'\n' {
            *byte = b'x';
        }
    }
}

fn raw_string_start(bytes: &[u8], index: usize) -> Option<(usize, usize)> {
    let mut cursor = index + 1;
    let mut hashes = 0;
    while bytes.get(cursor) == Some(&b'#') {
        hashes += 1;
        cursor += 1;
    }
    (bytes.get(cursor) == Some(&b'"')).then_some((hashes, cursor + 1))
}

fn skip_raw_string(bytes: &[u8], mut index: usize, hashes: usize) -> usize {
    while index < bytes.len() {
        if bytes[index] == b'"' {
            let end = index + 1;
            if (0..hashes).all(|offset| bytes.get(end + offset) == Some(&b'#')) {
                return end + hashes;
            }
        }
        index += 1;
    }
    bytes.len()
}

fn skip_string(bytes: &[u8], mut index: usize) -> usize {
    index += 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'"' => return index + 1,
            b'\n' => return index,
            _ => index += 1,
        }
    }
    bytes.len()
}

fn skip_char_literal(bytes: &[u8], index: usize) -> Option<usize> {
    match bytes.get(index + 1) {
        Some(b'\\') => {
            let mut cursor = index + 2;
            while cursor < bytes.len() {
                if bytes[cursor] == b'\'' {
                    return Some(cursor + 1);
                }
                cursor += 1;
            }
            None
        }
        Some(_) if bytes.get(index + 2) == Some(&b'\'') => Some(index + 3),
        _ => None,
    }
}

struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    fn new(text: &str) -> Self {
        let mut starts = vec![0];
        for (index, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(index + 1);
            }
        }
        LineIndex { starts }
    }

    fn line_of(&self, offset: usize) -> usize {
        match self.starts.binary_search(&offset) {
            Ok(index) => index + 1,
            Err(index) => index,
        }
    }
}

fn find_word(haystack: &str, word: &str, from: usize) -> Option<usize> {
    let bytes = haystack.as_bytes();
    let needle = word.as_bytes();
    let mut index = from;
    while index + needle.len() <= bytes.len() {
        if &bytes[index..index + needle.len()] == needle {
            let before_ok = index == 0 || !is_ident_byte(bytes[index - 1]);
            let after = index + needle.len();
            let after_ok = after >= bytes.len() || !is_ident_byte(bytes[after]);
            if before_ok && after_ok {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

fn next_word(bytes: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut index = from;
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    if index >= bytes.len() || !is_ident_byte(bytes[index]) {
        return None;
    }
    let start = index;
    while index < bytes.len() && is_ident_byte(bytes[index]) {
        index += 1;
    }
    Some((start, index))
}

fn next_fn_name(code_lines: &[&str], from: usize) -> Option<String> {
    for line in code_lines.iter().skip(from).take(30) {
        if let Some(position) = find_word(line, "fn", 0) {
            let rest = line[position + 2..].trim_start();
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

fn matching_brace(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, &byte) in bytes.iter().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn empty_public_fns(code: &str, lines: &LineIndex) -> Vec<(usize, String)> {
    let bytes = code.as_bytes();
    let mut found = Vec::new();
    let mut search = 0;
    while let Some(position) = find_word(code, "pub", search) {
        let mut cursor = position + 3;
        let mut is_fn = false;
        while cursor < bytes.len() {
            if bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
                continue;
            }
            // A blanked string literal (the ABI name in `extern "C"`) is a
            // run of placeholder `x`s; skip it like the unsafe-site scan
            // does, instead of reading it as an unknown word and giving up.
            if bytes[cursor] == b'x' {
                while cursor < bytes.len() && (bytes[cursor] == b'x' || bytes[cursor] == b'\n') {
                    cursor += 1;
                }
                continue;
            }
            if let Some((start, end)) = next_word(bytes, cursor) {
                match &code[start..end] {
                    "fn" => {
                        is_fn = true;
                        cursor = end;
                        break;
                    }
                    "const" | "async" | "unsafe" | "extern" | "in" | "crate" | "super" | "self" => {
                        cursor = end;
                        continue;
                    }
                    _ => break,
                }
            }
            if matches!(bytes[cursor], b'{' | b';' | b'=') {
                break;
            }
            cursor += 1;
        }
        if !is_fn {
            search = position + 3;
            continue;
        }
        let Some((name_start, name_end)) = next_word(bytes, cursor) else {
            search = cursor;
            continue;
        };
        let name = code[name_start..name_end].to_owned();
        let mut body = name_end;
        while body < bytes.len() && bytes[body] != b'{' && bytes[body] != b';' {
            body += 1;
        }
        if body < bytes.len() && bytes[body] == b'{' {
            if let Some(end) = matching_brace(bytes, body) {
                if code[body + 1..end].trim().is_empty() {
                    found.push((lines.line_of(position), name));
                }
                search = end + 1;
                continue;
            }
        }
        search = body.max(position + 3);
    }
    found
}

/// True when `fn` at `after_fn` is a definition with a body, not a function-pointer type.
fn fn_has_body(code: &str, after_fn: usize) -> bool {
    let bytes = code.as_bytes();
    let Some((_, name_end)) = next_word(bytes, after_fn) else {
        return false;
    };
    let mut cursor = name_end;
    let (mut paren, mut bracket, mut angle) = (0i32, 0i32, 0i32);
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'(' => paren += 1,
            b')' => paren -= 1,
            b'[' => bracket += 1,
            b']' => bracket -= 1,
            b'<' => angle += 1,
            b'>' => angle -= 1,
            b'{' if paren <= 0 && bracket <= 0 && angle <= 0 => return true,
            b';' if paren <= 0 && bracket <= 0 && angle <= 0 => return false,
            _ => {}
        }
        cursor += 1;
    }
    false
}

/// What kind of `unsafe` site was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnsafeSite {
    Block,
    Fn,
    Impl,
    Extern,
}

impl UnsafeSite {
    fn label(self) -> &'static str {
        match self {
            UnsafeSite::Block => "unsafe block",
            UnsafeSite::Fn => "unsafe fn",
            UnsafeSite::Impl => "unsafe impl",
            UnsafeSite::Extern => "unsafe extern",
        }
    }
}

/// `(line, column, kind)` for every `unsafe` block, `unsafe fn`, `unsafe impl`
/// or `unsafe extern` block.
fn unsafe_sites(code: &str) -> Vec<(usize, usize, UnsafeSite)> {
    let bytes = code.as_bytes();
    let lines = LineIndex::new(code);
    let mut sites = Vec::new();
    let mut search = 0;
    while let Some(position) = find_word(code, "unsafe", search) {
        let mut cursor = position + "unsafe".len();
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let kind = if bytes.get(cursor) == Some(&b'{') {
            UnsafeSite::Block
        } else if let Some((start, end)) = next_word(bytes, cursor) {
            match &code[start..end] {
                "fn" => {
                    if !fn_has_body(code, end) {
                        search = position + "unsafe".len();
                        continue;
                    }
                    UnsafeSite::Fn
                }
                "impl" => UnsafeSite::Impl,
                "extern" => {
                    // `unsafe extern "C" { ... }` is one site; otherwise
                    // `unsafe extern "C" fn ...` counts only with a body.
                    let mut look = end;
                    while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                        look += 1;
                    }
                    if bytes.get(look) == Some(&b'x') {
                        while look < bytes.len()
                            && (bytes[look] == b'x' || bytes[look] == b'\n')
                        {
                            look += 1;
                        }
                        while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                            look += 1;
                        }
                    }
                    if bytes.get(look) == Some(&b'{') {
                        UnsafeSite::Extern
                    } else {
                        let mut found = false;
                        while look < bytes.len() && bytes[look] != b'{' && bytes[look] != b';' {
                            if let Some((s, e)) = next_word(bytes, look) {
                                if &code[s..e] == "fn" {
                                    found = fn_has_body(code, e);
                                    break;
                                }
                                look = e;
                            } else {
                                look += 1;
                            }
                        }
                        if !found {
                            search = position + "unsafe".len();
                            continue;
                        }
                        UnsafeSite::Fn
                    }
                }
                _ => {
                    search = position + "unsafe".len();
                    continue;
                }
            }
        } else {
            search = position + "unsafe".len();
            continue;
        };
        let line = lines.line_of(position);
        let line_start = code[..position].rfind('\n').map(|n| n + 1).unwrap_or(0);
        sites.push((line, position - line_start, kind));
        search = position + "unsafe".len();
    }
    sites
}

fn justification_for(lines: &[&str], line_index: usize, column: usize) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(line) = lines.get(line_index) {
        let tail = line.get(column.min(line.len())..).unwrap_or("");
        if let Some(position) = tail.find("//") {
            parts.push(tail[position..].trim().to_owned());
        }
    }

    let mut collected = Vec::new();
    let mut cursor = line_index;
    while cursor > 0 {
        cursor -= 1;
        let text = lines[cursor].trim();
        if text.is_empty() {
            break;
        }
        if text.starts_with("//") {
            collected.push(text.to_owned());
            continue;
        }
        if text.starts_with("#[") {
            continue;
        }
        if text.ends_with("*/") {
            let mut block = vec![text.to_owned()];
            let mut back = cursor;
            while back > 0 && !lines[back].trim().starts_with("/*") {
                back -= 1;
                block.push(lines[back].trim().to_owned());
            }
            block.reverse();
            collected.extend(block);
            cursor = back;
            continue;
        }
        break;
    }
    collected.reverse();
    parts.extend(collected);

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "lynx-parity-audit-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }

        fn write(&self, relative: &str, text: &str) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn audit(text: &str) -> AuditReport {
        let dir = TempDir::new();
        dir.write("lynx-demo/src/lib.rs", text);
        audit_source(dir.path()).unwrap()
    }

    #[test]
    fn finds_stubs_but_not_comments_or_strings() {
        let report = audit(
            r#"
pub fn a() { todo!() }
// todo!() in a comment
pub fn b() -> &'static str { "todo!()" }
pub fn c() { unimplemented!() }
pub fn d() { panic!("not implemented") }
"#,
        );
        let kinds: Vec<_> = report.findings.iter().map(|f| f.kind).collect();
        assert_eq!(report.of_kind(FindingKind::Todo).count(), 1);
        assert_eq!(report.of_kind(FindingKind::Unimplemented).count(), 1);
        assert_eq!(report.of_kind(FindingKind::PanicNotImplemented).count(), 1);
        assert!(!kinds.iter().any(|k| *k == FindingKind::EmptyPublicFn));
    }

    #[test]
    fn stub_macro_names_need_an_identifier_boundary() {
        let report = audit(
            r#"
pub fn a() { mytodo!() }
pub fn b() { x_unimplemented!() }
pub fn c() { mypanic!("not implemented") }
pub fn d() { std::todo!() }
"#,
        );
        assert_eq!(report.of_kind(FindingKind::Todo).count(), 1, "only std::todo! counts");
        assert_eq!(report.of_kind(FindingKind::Unimplemented).count(), 0);
        assert_eq!(report.of_kind(FindingKind::PanicNotImplemented).count(), 0);
    }

    #[test]
    fn panic_message_itself_must_say_not_implemented() {
        let report = audit(
            r#"
pub fn a() { panic!("boom") } // not implemented
pub fn b() { let s = "not implemented"; panic!("boom"); }
pub fn c() { panic!("still not implemented here") }
pub fn d() { panic!(r"not implemented") }
pub fn e() { panic!(message) }
"#,
        );
        let hits: Vec<_> = report.of_kind(FindingKind::PanicNotImplemented).collect();
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(hits.iter().all(|f| f.line == 4 || f.line == 5));
    }

    #[test]
    fn reads_raw_byte_string_panic_messages() {
        let report = audit(
            r##"
pub fn a() { panic!(br"not implemented") }
pub fn b() { panic!(br#"not implemented
still going"#) }
pub fn c() { panic!(br"boom") }
pub fn d() { panic!(b"not implemented") }
"##,
        );
        let hits: Vec<_> = report.of_kind(FindingKind::PanicNotImplemented).collect();
        let lines: Vec<usize> = hits.iter().map(|f| f.line).collect();
        assert_eq!(lines, [2, 3, 6], "{hits:?}");
    }

    #[test]
    fn detects_multiline_panic_messages() {
        let report = audit(
            r#"
pub fn a() {
    panic!(
        "not implemented"
    )
}
pub fn b() { panic!(
    "still not implemented", x) }
pub fn c() {
    panic!(
        "boom" // not implemented
    )
}
pub fn d() {
    panic!(
        r"not implemented
        still going"
    )
}
pub fn e() {
    let s = "panic!";
    panic!(
        "boom"
    )
}
"#,
        );
        let hits: Vec<_> = report.of_kind(FindingKind::PanicNotImplemented).collect();
        let lines: Vec<usize> = hits.iter().map(|f| f.line).collect();
        assert_eq!(lines, [3, 7, 15], "{hits:?}");
        assert!(hits.iter().all(|f| f.severity == Severity::High));
    }

    #[test]
    fn finds_empty_public_functions_only() {
        let report = audit(
            r#"
pub fn empty() {}
pub fn full() { let _ = 1; }
pub trait T { fn declared(); }
pub fn generic<const N: usize>() -> [u8; N] { [0; N] }
pub fn with_comment() {
    // nothing yet
}
fn private_empty() {}
"#,
        );
        let empties: Vec<_> = report.of_kind(FindingKind::EmptyPublicFn).collect();
        assert_eq!(empties.len(), 2);
        assert!(empties.iter().any(|f| f.detail.contains("empty")));
        assert!(empties.iter().any(|f| f.detail.contains("with_comment")));
        assert!(!empties.iter().any(|f| f.detail.contains("declared")));
        assert!(!empties.iter().any(|f| f.detail.contains("private_empty")));
    }

    #[test]
    fn finds_empty_public_extern_fns() {
        let report = audit(
            r#"
pub extern "C" fn empty_abi() {}
pub extern "system" fn declared_abi();
pub unsafe extern "C" fn empty_unsafe_abi() {}
pub extern "C" fn full_abi() { let _ = 1; }
"#,
        );
        let empties: Vec<_> = report.of_kind(FindingKind::EmptyPublicFn).collect();
        assert_eq!(empties.len(), 2, "{empties:?}");
        assert!(empties.iter().any(|f| f.detail.contains("empty_abi")));
        assert!(empties.iter().any(|f| f.detail.contains("empty_unsafe_abi")));
    }

    #[test]
    fn attributes_ignored_tests_to_the_function() {
        let report = audit(
            r#"
#[test]
#[ignore]
fn slow_test() {}

#[ignore = "later"]
#[test]
fn another() {}
"#,
        );
        let ignored: Vec<_> = report.of_kind(FindingKind::IgnoredTest).collect();
        assert_eq!(ignored.len(), 2);
        assert!(ignored[0].detail.contains("slow_test"));
        assert!(ignored[1].detail.contains("another"));
        assert!(ignored.iter().all(|f| f.severity == Severity::Medium));
    }

    // Whitespace inside `#[ ... ]` is still the ignore attribute, and
    // an attribute sharing the fn's line names that fn; lookalike
    // custom attributes (`#[ignore_something]`, `#[ignored]`) are not.
    #[test]
    fn spaced_ignore_counts_but_lookalike_attributes_do_not() {
        let report = audit(
            r#"
#[ ignore ]
#[test]
fn spaced() {}

#[ignore_something]
#[test]
fn custom() {}

#[ignored]
fn also_custom() {}

#[test] #[ignore] fn same_line() {}
"#,
        );
        let ignored: Vec<_> = report.of_kind(FindingKind::IgnoredTest).collect();
        assert_eq!(ignored.len(), 2, "{:?}", report.findings);
        assert!(ignored[0].detail.contains("spaced"), "{:?}", ignored[0].detail);
        assert!(ignored[1].detail.contains("same_line"), "{:?}", ignored[1].detail);
    }

    #[test]
    fn counts_cfg_attr_ignore_as_an_ignored_test() {
        let report = audit(
            r#"
#[cfg_attr(feature = "slow", ignore)]
#[test]
fn conditional() {}

#[cfg_attr(
    feature = "slow",
    ignore = "later"
)]
#[test]
fn multiline() {}

#[cfg_attr(feature = "slow", doc = "ignore")]
#[test]
fn documented() {}

#[cfg_attr(feature = "ignore", allow(dead_code))]
#[test]
fn predicate() {}
"#,
        );
        let ignored: Vec<_> = report.of_kind(FindingKind::IgnoredTest).collect();
        assert_eq!(ignored.len(), 2, "{:?}", report.findings);
        assert!(ignored[0].detail.contains("conditional"));
        assert!(ignored[1].detail.contains("multiline"));
    }

    #[test]
    fn separates_documented_and_undocumented_unsafe() {
        let report = audit(
            r#"
fn a() {
    // SAFETY: the pointer comes from the caller.
    unsafe { *ptr = 1; }
}
fn b() {
    unsafe { *ptr = 2; }
}
fn c() {
    /* SAFETY: block comment */
    unsafe { *ptr = 3; }
}
"#,
        );
        let documented: Vec<_> = report.of_kind(FindingKind::UnsafeDocumented).collect();
        let undocumented: Vec<_> = report.of_kind(FindingKind::UnsafeUndocumented).collect();
        assert_eq!(documented.len(), 2);
        assert_eq!(undocumented.len(), 1);
        assert!(documented[0].justification.as_deref().unwrap().contains("SAFETY"));
        assert_eq!(undocumented[0].severity, Severity::High);
    }

    #[test]
    fn counts_unsafe_extern_block_as_a_site() {
        let report = audit(
            r#"
// SAFETY: the declarations take valid handles only.
unsafe extern "C" {
    fn documented();
}
unsafe extern "system" {
    fn undocumented();
}
unsafe extern "C" fn declared_only(x: i32);
"#,
        );
        let documented: Vec<_> = report.of_kind(FindingKind::UnsafeDocumented).collect();
        let undocumented: Vec<_> = report.of_kind(FindingKind::UnsafeUndocumented).collect();
        assert_eq!(documented.len(), 1, "{:?}", report.findings);
        assert_eq!(undocumented.len(), 1, "{:?}", report.findings);
        assert!(documented[0].detail.starts_with("unsafe extern"));
        assert!(undocumented[0].detail.starts_with("unsafe extern"));
        assert_eq!(undocumented[0].severity, Severity::High);
    }

    #[test]
    fn counts_unsafe_impl_as_a_site() {
        let report = audit(
            r#"
struct A;
// SAFETY: A holds only a plain integer.
unsafe impl Send for A {}
struct B;
unsafe impl Sync for B {}
"#,
        );
        let documented: Vec<_> = report.of_kind(FindingKind::UnsafeDocumented).collect();
        let undocumented: Vec<_> = report.of_kind(FindingKind::UnsafeUndocumented).collect();
        assert_eq!(documented.len(), 1);
        assert_eq!(undocumented.len(), 1);
        assert!(documented[0].detail.starts_with("unsafe impl"));
        assert!(undocumented[0].detail.starts_with("unsafe impl"));
        assert_eq!(undocumented[0].severity, Severity::High);
    }

    #[test]
    fn ranks_worst_first() {
        let report = audit(
            r#"
#[ignore]
#[test]
fn slow() {}
// SAFETY: fine
unsafe { x(); }
pub fn empty() {}
"#,
        );
        let severities: Vec<_> = report.findings.iter().map(|f| f.severity).collect();
        let mut sorted = severities.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(severities, sorted);
        assert_eq!(report.findings.last().unwrap().severity, Severity::Info);
    }

    #[test]
    fn code_only_handles_raw_strings_and_block_comments() {
        let source = "let a = r#\"todo! { }\"#;\n/* todo! */ let b = 1;\nlet c = 'x';\n";
        let code = code_only(source);
        assert!(!code.contains("todo!"));
        assert!(code.contains("let b = 1;"));
        assert_eq!(code.len(), source.len());
    }

    #[test]
    fn code_only_blanks_raw_byte_strings_as_one_literal() {
        let source = r####"let a = br#"todo! " still literal todo! "#;
let b = br"todo!";
let c = br###"has "## inside"###;
let d = br##"hash " # still todo! literal"##;
pub fn f() { todo!() }
"####;
        let code = code_only(source);
        assert_eq!(code.matches("todo!").count(), 1, "only the real call remains:\n{code}");
        assert!(!code.lines().next().unwrap().contains('"'), "embedded quote leaked: {code}");
        assert!(code.contains("pub fn f()"));
        assert_eq!(code.len(), source.len());

        // Audit level: a `todo!` inside either literal is not a stub, and a
        // body holding only a raw byte string is not an empty function.
        let report = audit(
            r###"
pub fn f() { let _ = br#"todo! " quoted todo! "#; }
pub fn g() { let _ = br"todo!"; }
"###,
        );
        assert_eq!(report.of_kind(FindingKind::Todo).count(), 0, "{:?}", report.findings);
        assert_eq!(report.of_kind(FindingKind::EmptyPublicFn).count(), 0);
    }

    #[test]
    fn code_only_blanks_raw_c_strings_as_one_literal() {
        let source = r####"let a = cr#"todo! " still literal todo! "#;
let b = cr"todo!";
let c = cr##"has " # inside"##;
pub fn f() { todo!() }
"####;
        let code = code_only(source);
        assert_eq!(code.matches("todo!").count(), 1, "only the real call remains:\n{code}");
        assert!(!code.lines().next().unwrap().contains('"'), "embedded quote leaked: {code}");
        assert!(code.contains("pub fn f()"));
        assert_eq!(code.len(), source.len());

        let report = audit(
            r###"
pub fn f() { let _ = cr#"todo! " quoted todo! "#; }
pub fn g() { let _ = cr"todo!"; }
"###,
        );
        assert_eq!(report.of_kind(FindingKind::Todo).count(), 0, "{:?}", report.findings);
        assert_eq!(report.of_kind(FindingKind::EmptyPublicFn).count(), 0);
    }

    #[test]
    fn reports_file_crate_and_line() {
        let report = audit("\n\npub fn empty() {}\n");
        let finding = &report.findings[0];
        assert_eq!(finding.crate_name, "lynx-demo");
        assert_eq!(finding.file, PathBuf::from("lynx-demo/src/lib.rs"));
        assert_eq!(finding.line, 3);
    }

    #[test]
    fn handles_non_ascii_source() {
        let report = audit("// ♯ sharp\npub fn empty() {}\nlet s = \"♯\";\n");
        assert_eq!(report.of_kind(FindingKind::EmptyPublicFn).count(), 1);
    }

    #[test]
    fn ignores_unsafe_function_pointer_types() {
        let report = audit(
            r#"
struct X { f: unsafe extern "C" fn(*mut u8) -> i32 }
type Alias = unsafe extern "C" fn(i32);
static G: Option<unsafe extern "system" fn() -> u32> = None;
unsafe extern "C" fn real(x: *mut u8) -> i32 { 0 }
fn block() { unsafe { } }
"#,
        );
        let unsafe_findings: Vec<_> = report
            .findings
            .iter()
            .filter(|f| matches!(f.kind, FindingKind::UnsafeDocumented | FindingKind::UnsafeUndocumented))
            .collect();
        assert_eq!(unsafe_findings.len(), 2);
        assert!(unsafe_findings.iter().any(|f| f.detail.contains("unsafe fn") && f.detail.contains("real")));
        assert!(unsafe_findings.iter().any(|f| f.detail.contains("unsafe block")));
    }
}
