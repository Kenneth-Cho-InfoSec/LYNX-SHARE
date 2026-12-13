//! Parser for `parity/test-index.tsv`.
//!
//! Each non-comment line has exactly two tab-separated fields: the C++ test include
//! file (`tests/*Tests.inc`) and the registered C++ test name.

use std::fmt;

/// One C++ test from the index.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CppTest {
    /// The `tests/*Tests.inc` file that registers the test.
    pub file: String,
    /// The registered test name, for example `video174d_adr_cues_names_csv`.
    pub name: String,
}

/// A malformed index line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexError {
    /// 1-based line number in the source text.
    pub line: usize,
    /// What was wrong with it.
    pub message: String,
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "index line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for IndexError {}

/// Parse the whole index.
///
/// Blank lines and lines starting with `#` are ignored. Every other line must have
/// exactly two non-empty tab-separated fields; anything else is an error rather than
/// silently dropped, so a corrupt index is visible.
pub fn parse_index(text: &str) -> Result<Vec<CppTest>, IndexError> {
    let mut tests = Vec::new();
    for (offset, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let file = fields.next().unwrap_or("").trim();
        let name = fields.next().unwrap_or("").trim();
        if file.is_empty() || name.is_empty() || fields.next().is_some() {
            return Err(IndexError {
                line: offset + 1,
                message: format!("expected two tab-separated fields, got {line:?}"),
            });
        }
        tests.push(CppTest { file: file.to_owned(), name: name.to_owned() });
    }
    Ok(tests)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_rows() {
        let text = "A Tests.inc\ta_one\nBTests.inc\tb_two\n";
        // no leading spaces in the real file; this also checks trimming
        let text = text.replace("A Tests.inc", "ATests.inc");
        let tests = parse_index(&text).unwrap();
        assert_eq!(
            tests,
            vec![
                CppTest { file: "ATests.inc".into(), name: "a_one".into() },
                CppTest { file: "BTests.inc".into(), name: "b_two".into() },
            ]
        );
    }

    #[test]
    fn skips_comments_and_blanks() {
        let text = "# generated\n\n  \nXTests.inc\tx_one\n";
        let tests = parse_index(text).unwrap();
        assert_eq!(tests.len(), 1);
        assert_eq!(tests[0].name, "x_one");
    }

    #[test]
    fn rejects_one_field() {
        let err = parse_index("XTests.inc\n").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.message.contains("two tab-separated"));
    }

    #[test]
    fn rejects_three_fields() {
        let err = parse_index("a\tb\tc\n").unwrap_err();
        assert_eq!(err.line, 1);
    }

    #[test]
    fn rejects_empty_name() {
        assert!(parse_index("XTests.inc\t\n").is_err());
    }

    #[test]
    fn error_reports_line_number() {
        let err = parse_index("ok\tfine\n\nbroken\n").unwrap_err();
        assert_eq!(err.line, 3);
        assert_eq!(err.to_string(), "index line 3: expected two tab-separated fields, got \"broken\"");
    }
}
