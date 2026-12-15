//! The Rust side of the comparison: parsing `cargo test -- --list` output and
//! attributing test paths to workspace crates.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

/// One Rust test from `cargo test -- --list`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RustTest {
    /// Workspace crate, when it could be attributed.
    pub crate_name: Option<String>,
    /// Full test path, for example `adr::tests::video174d_adr_cues_names_csv`.
    pub path: String,
}

/// Parse the output of `cargo test ... -- --list`.
///
/// Accepted lines:
///
/// * `module::tests::name: test` - plain cargo output.
/// * `# crate: lynx-core` - a header that attributes following plain lines.
/// * `lynx-core<TAB>module::tests::name: test` - per-line attribution.
///
/// `: benchmark` lines and all cargo chatter are ignored.
pub fn parse_rust_test_list(text: &str) -> Vec<RustTest> {
    let mut tests = Vec::new();
    let mut crate_hint: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("# crate:") {
            crate_hint = Some(rest.trim().to_owned());
            continue;
        }
        let Some(raw_path) = line.strip_suffix(": test").map(str::trim) else {
            continue;
        };
        if raw_path.is_empty() {
            continue;
        }
        let (crate_name, path) = match raw_path.split_once('\t') {
            Some((krate, path)) => (Some(krate.trim().to_owned()), path.trim().to_owned()),
            None => (crate_hint.clone(), raw_path.to_owned()),
        };
        if path.is_empty() || path.chars().any(char::is_whitespace) {
            continue;
        }
        tests.push(RustTest { crate_name, path });
    }
    tests
}

/// The last `::` segment, i.e. the test function name.
pub fn test_name(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// Crate name for a test, or `(unattributed)` when it could not be resolved.
pub fn crate_of(test: &RustTest) -> String {
    test.crate_name.clone().unwrap_or_else(|| "(unattributed)".to_owned())
}

/// The module path without the final test name.
pub fn module_path(path: &str) -> &str {
    path.rsplit_once("::").map(|(module, _)| module).unwrap_or("")
}

/// Split a test path into its segments.
pub fn module_segments(path: &str) -> impl Iterator<Item = &str> {
    path.split("::").filter(|segment| !segment.is_empty())
}

/// Fill in `crate_name` from a module -> crate map, when it is still unknown.
///
/// The first path segment that is present in `modules` wins. Tests that cannot be
/// attributed keep `None`.
pub fn attribute_crates(tests: &mut [RustTest], modules: &BTreeMap<String, String>) {
    for test in tests {
        if test.crate_name.is_some() {
            continue;
        }
        test.crate_name = module_segments(&test.path)
            .find_map(|segment| modules.get(&normalize_module(segment)).cloned());
    }
}

fn normalize_module(name: &str) -> String {
    name.trim().to_ascii_lowercase().replace('-', "_")
}

/// Map module names to the crate that owns them by walking `<root>/*/src`.
///
/// Directory names and file stems both count as module names, so `song::sections::...`
/// resolves through the `song` directory or the `sections` file. `lib.rs`, `main.rs`
/// and `mod.rs` stand for their parent directory. Generic names are skipped.
///
/// Collisions are resolved by the sorted crate order (first crate wins), which keeps
/// the result deterministic.
pub fn scan_crate_modules(root: &Path) -> io::Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    let mut crates: Vec<_> = fs::read_dir(root)?.collect::<Result<Vec<_>, _>>()?;
    crates.sort_by_key(|entry| entry.file_name());
    for entry in crates {
        let dir = entry.path();
        if !dir.is_dir() || !dir.join("Cargo.toml").is_file() {
            continue;
        }
        let crate_name = package_name(&dir.join("Cargo.toml")).unwrap_or_else(|| {
            dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        });
        let src = dir.join("src");
        if !src.is_dir() {
            continue;
        }
        let mut stack = vec![src];
        while let Some(directory) = stack.pop() {
            let mut entries: Vec<_> = fs::read_dir(&directory)?.collect::<Result<Vec<_>, _>>()?;
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                let path = entry.path();
                if path.is_dir() {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if !is_generic_module(name) {
                        map.entry(normalize_module(name)).or_insert_with(|| crate_name.clone());
                    }
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let module = if matches!(stem, "lib" | "main" | "mod") {
                    path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("")
                } else {
                    stem
                };
                if is_generic_module(module) {
                    continue;
                }
                map.entry(normalize_module(module)).or_insert_with(|| crate_name.clone());
            }
        }
        map.entry(normalize_module(&crate_name)).or_insert_with(|| crate_name.clone());
    }
    Ok(map)
}

fn is_generic_module(name: &str) -> bool {
    matches!(name, "" | "src" | "tests" | "test" | "benches" | "examples")
}

/// Read `name = "..."` from the `[package]` table of a manifest.
///
/// The value is a TOML string, so both spellings are read: a basic
/// string (`"lynx-demo"`, trailing comment allowed) and a literal
/// string (`'lynx-demo'`). Trimming quote characters off either end, as
/// a first cut did, kept the quotes on the literal form and left
/// trailing comment text attached to the basic form.
fn package_name(manifest: &Path) -> Option<String> {
    let text = fs::read_to_string(manifest).ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if in_package {
            if let Some(rest) = line.strip_prefix("name") {
                let rest = rest.trim_start();
                if let Some(rest) = rest.strip_prefix('=') {
                    return toml_string_value(rest.trim());
                }
            }
        }
    }
    None
}

/// The string in a TOML `key = <value>` tail: `"..."` basic (with
/// backslash escapes) or `'...'` literal. Anything after the closing
/// quote (a trailing comment) is ignored; a bare or unterminated value
/// yields `None`, so the caller falls back to the directory name.
fn toml_string_value(value: &str) -> Option<String> {
    let mut chars = value.chars();
    match chars.next()? {
        '"' => {
            let mut out = String::new();
            loop {
                match chars.next()? {
                    '"' => return Some(out),
                    '\\' => out.push(chars.next()?),
                    c => out.push(c),
                }
            }
        }
        '\'' => {
            let end = value[1..].find('\'')? + 1;
            Some(value[1..end].to_owned())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn parses_plain_list() {
        let text = "running 2 tests\nadr::tests::one: test\nadr::tests::two: test\n2 tests, 0 benchmarks\n";
        let tests = parse_rust_test_list(text);
        assert_eq!(tests.len(), 2);
        assert_eq!(tests[0].path, "adr::tests::one");
        assert_eq!(tests[0].crate_name, None);
    }

    #[test]
    fn ignores_benchmarks_and_chatter() {
        let text = "one: test\nslow: benchmark\nfiltered out: test\n";
        let tests = parse_rust_test_list(text);
        assert_eq!(tests.len(), 1);
    }

    #[test]
    fn reads_crate_header_and_inline_crate() {
        let text = "# crate: lynx-core\nadr::tests::one: test\nlynx-dsp\tfilters::tests::two: test\n";
        let tests = parse_rust_test_list(text);
        assert_eq!(tests[0].crate_name.as_deref(), Some("lynx-core"));
        assert_eq!(tests[1].crate_name.as_deref(), Some("lynx-dsp"));
        assert_eq!(tests[1].path, "filters::tests::two");
    }

    #[test]
    fn path_helpers_split_on_last_separator() {
        assert_eq!(test_name("song::sections::tests::a_b"), "a_b");
        assert_eq!(module_path("song::sections::tests::a_b"), "song::sections::tests");
        assert_eq!(module_segments("a::b::c").collect::<Vec<_>>(), ["a", "b", "c"]);
    }

    #[test]
    fn attributes_by_first_known_segment() {
        let mut modules = BTreeMap::new();
        modules.insert("song".to_owned(), "lynx-core".to_owned());
        modules.insert("sections".to_owned(), "lynx-core".to_owned());
        let mut tests = parse_rust_test_list("song::sections::tests::x: test\nunknown::tests::y: test\n");
        attribute_crates(&mut tests, &modules);
        assert_eq!(tests[0].crate_name.as_deref(), Some("lynx-core"));
        assert_eq!(tests[1].crate_name, None);
    }

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "lynx-parity-rust-tests-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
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

    #[test]
    fn package_name_reads_both_toml_string_forms() {
        let dir = TempDir::new();
        let case = |text: &str| {
            let path = dir.path().join("Cargo.toml");
            fs::write(&path, text).unwrap();
            package_name(&path)
        };
        assert_eq!(case("[package]\nname = \"lynx-demo\"\n").as_deref(), Some("lynx-demo"));
        assert_eq!(case("[package]\nname='lynx-single'\n").as_deref(), Some("lynx-single"));
        assert_eq!(
            case("[package]\nname = \"lynx-commented\" # the demo crate\n").as_deref(),
            Some("lynx-commented")
        );
        // Other tables and inherited keys are not the package name.
        assert_eq!(case("[dependencies]\nfoo = { name = \"wrong\" }\n"), None);
        assert_eq!(case("[package]\nname.workspace = true\n"), None);
        assert_eq!(
            case("[package]\nversion.workspace = true\nname = \"lynx-late\"\n").as_deref(),
            Some("lynx-late")
        );
        // An unterminated string falls back (None), never a guess.
        assert_eq!(case("[package]\nname = \"lynx-open\n"), None);
    }

    #[test]
    fn scans_module_names_from_the_tree() {
        let root = TempDir::new();
        let crate_dir = root.path().join("lynx-demo");
        fs::create_dir_all(crate_dir.join("src/song")).unwrap();
        fs::write(crate_dir.join("Cargo.toml"), "[package]\nname = \"lynx-demo\"\n").unwrap();
        fs::write(crate_dir.join("src/lib.rs"), "pub mod song;\n").unwrap();
        fs::write(crate_dir.join("src/song/sections.rs"), "").unwrap();

        let modules = scan_crate_modules(root.path()).unwrap();
        assert_eq!(modules.get("song").map(String::as_str), Some("lynx-demo"));
        assert_eq!(modules.get("sections").map(String::as_str), Some("lynx-demo"));
        assert_eq!(modules.get("lynx_demo").map(String::as_str), Some("lynx-demo"));
    }
}
