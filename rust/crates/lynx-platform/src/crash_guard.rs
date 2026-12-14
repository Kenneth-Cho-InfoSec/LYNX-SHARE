//! Port of the pure text helpers of `src/platform/CrashGuard.cpp`: one-line session values, the end-of-process
//! signal text and the own-frame symbolizing rule. The crash handlers themselves are OS code.

/// A session value on one line (a newline or carriage return becomes a space).
pub fn one_line(text: &str) -> String {
    text.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect()
}

/// The text a session ends with for signal `sig`.
pub fn end_signal_step(sig: i32) -> String {
    #[cfg(unix)]
    {
        if sig == libc::SIGTERM {
            return "ended by SIGTERM (the system or another program asked LYNX to close)".to_owned();
        }
        if sig == libc::SIGHUP {
            return "ended by SIGHUP (the terminal or session that started LYNX closed)".to_owned();
        }
    }
    format!("ended by signal {sig}")
}

/// Names LYNX's own frames in a backtrace text: a line "LYNX.exe+0x<rva>" without a name gets
/// "  (<symbol>)" when `symbol_of` knows the address. Other lines are kept.
pub fn symbolize_own_frames(text: &str, base: u64, mut symbol_of: impl FnMut(u64) -> String) -> String {
    let mut out = String::new();
    // the C++ walks [start, '\n') while start < text.size(): a last empty line is not one
    let mut start = 0;
    while start < text.len() {
        let end = text[start..].find('\n').map(|at| start + at).unwrap_or(text.len());
        let mut line = text[start..end].to_owned();
        if let Some(at) = line.find("LYNX.exe+0x") {
            if !line.contains("  (") {
                let hex: String = line[at + 11..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
                if let Ok(offset) = u64::from_str_radix(&hex, 16) {
                    let symbol = symbol_of(base + offset);
                    if !symbol.is_empty() {
                        line += &format!("  ({symbol})");
                    }
                }
            }
        }
        out += &line;
        out.push('\n');
        start = end + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_values() {
        assert_eq!(one_line("a\nb\r\nc"), "a b  c");
        assert_eq!(one_line("plain"), "plain");
    }

    #[test]
    fn end_texts() {
        #[cfg(unix)]
        {
            assert!(end_signal_step(libc::SIGTERM).contains("SIGTERM"));
            assert!(end_signal_step(libc::SIGHUP).contains("SIGHUP"));
        }
        assert_eq!(end_signal_step(7), "ended by signal 7");
    }

    #[test]
    fn own_frames_get_names() {
        let text = "LYNX.exe+0x10\nother.dll+0x20\nLYNX.exe+0x30  (already)\n";
        let out = symbolize_own_frames(text, 0x1000, |addr| if addr == 0x1010 { "foo()".to_owned() } else { String::new() });
        assert!(out.contains("LYNX.exe+0x10  (foo())"));
        assert!(out.contains("other.dll+0x20"));
        assert!(out.contains("LYNX.exe+0x30  (already)"));
        assert!(!out.contains("LYNX.exe+0x30  (already)  ("));
        // the C++ loop ends at the end of the text: no empty line is added for a last '\n'
        assert_eq!(symbolize_own_frames("a\n", 0, |_| String::new()), "a\n");
        assert_eq!(symbolize_own_frames("a", 0, |_| String::new()), "a\n");
        assert_eq!(symbolize_own_frames("", 0, |_| String::new()), "");
    }
}
