//! Port of `src/core/SearchQuery.cpp`: Browser search queries.
//!
//! Case-insensitive (ASCII) matching of file names against a small query language:
//!   kick snare        both words (AND; "AND" may also be written)
//!   kick OR snare     either side of OR (OR binds looser than AND)
//!   NOT loop / -loop  excludes names containing the word
//!   "808 kick"        the exact phrase
//!   kick*.wav, h?t    wildcards: * any run of characters, ? any one character (the whole name must match)
//! An empty query matches everything.

fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

/// Splits into tokens; a quoted phrase is one token (kept with a leading '"' marker).
fn tokens(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let flush = |current: &mut String, out: &mut Vec<String>| {
        if !current.is_empty() {
            out.push(std::mem::take(current));
        }
    };
    for c in q.chars() {
        if c == '"' {
            if quoted {
                out.push(format!("\"{current}"));
                current.clear();
                quoted = false;
            } else {
                flush(&mut current, &mut out);
                quoted = true;
            }
            continue;
        }
        if !quoted && c.is_whitespace() {
            flush(&mut current, &mut out);
            continue;
        }
        current.push(c);
    }
    if quoted {
        out.push(format!("\"{current}"));
    } else {
        flush(&mut current, &mut out);
    }
    out
}

/// Wildcard match of the whole text (* and ?), case-insensitive.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = lower(pattern).chars().collect();
    let t: Vec<char> = lower(text).chars().collect();
    let mut pi = 0;
    let mut ti = 0;
    let mut star: Option<usize> = None;
    let mut mark = 0;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Term {
    /// lower-case
    pub text: String,
    pub negated: bool,
    /// contains * or ?: matched against the whole name
    pub wildcard: bool,
}

/// Groups of AND-ed terms, OR-ed together.
pub type Query = Vec<Vec<Term>>;

pub fn parse(query: &str) -> Query {
    let mut out: Query = vec![Vec::new()];
    let mut negate_next = false;
    for token in tokens(query) {
        let phrase = token.starts_with('"');
        if !phrase && token == "OR" {
            if !out.last().unwrap().is_empty() {
                out.push(Vec::new());
            }
            continue;
        }
        if !phrase && token == "AND" {
            continue;
        }
        if !phrase && token == "NOT" {
            negate_next = true;
            continue;
        }
        let mut term = Term { negated: negate_next, ..Term::default() };
        negate_next = false;
        let mut text = if phrase { token[1..].to_owned() } else { token.clone() };
        if !phrase && text.len() > 1 && text.starts_with('-') {
            term.negated = true;
            text = text[1..].to_owned();
        }
        if text.is_empty() {
            continue;
        }
        term.text = lower(&text);
        term.wildcard = !phrase && text.contains(['*', '?']);
        out.last_mut().unwrap().push(term);
    }
    if out.last().unwrap().is_empty() && out.len() > 1 {
        out.pop();
    }
    out
}

pub fn matches_query(query: &Query, name: &str) -> bool {
    let lowered = lower(name);
    let mut any_group = false;
    for group in query {
        if group.is_empty() {
            continue;
        }
        any_group = true;
        let mut all = true;
        for term in group {
            let hit = if term.wildcard {
                wildcard_match(&term.text, &lowered)
            } else {
                lowered.contains(&term.text)
            };
            if hit == term.negated {
                all = false;
                break;
            }
        }
        if all {
            return true;
        }
    }
    !any_group
}

pub fn matches(query: &str, name: &str) -> bool {
    matches_query(&parse(query), name)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/WorkflowP2Tests.inc: p2_browser_search
    #[test]
    fn wildcards() {
        assert!(wildcard_match("kick*.wav", "Kick 01.WAV"));
        assert!(wildcard_match("h?t", "hat"));
        assert!(!wildcard_match("h?t", "heat"));
        assert!(wildcard_match("*", "anything"));
        assert!(wildcard_match("*", ""));
        assert!(!wildcard_match("?", ""));
        assert!(wildcard_match("a*b*c", "axxbxc"));
        assert!(!wildcard_match("a*b*c", "axxbx"));
    }

    #[test]
    fn query_language() {
        assert!(matches("", "anything.wav"));
        assert!(matches("kick", "Big KICK 01.wav"));
        assert!(!matches("kick", "snare.wav"));
        assert!(matches("kick 808", "808 Kick.wav"));
        assert!(!matches("kick 808", "909 Kick.wav"));
        assert!(matches("kick snare", "kick and snare"));
        assert!(!matches("kick snare", "kick"));
        assert!(matches("kick AND snare", "kick and snare"));
        assert!(matches("kick AND 808", "kick_808.wav"));
        assert!(matches("kick OR snare", "snare only"));
        assert!(matches("kick OR snare", "kick.wav"));
        assert!(!matches("kick OR snare", "hat"));
        assert!(!matches("kick -loop", "kick loop.wav"));
        assert!(matches("kick -loop", "kick one.wav"));
        assert!(!matches("kick NOT loop", "kick loop.wav"));
        assert!(matches("NOT loop", "kick"));
        assert!(!matches("NOT loop", "loop kick"));
        assert!(matches("-loop", "kick"));
        assert!(!matches("-loop", "loop"));
        assert!(matches("\"808 kick\"", "my 808 kick.wav"));
        assert!(!matches("\"808 kick\"", "kick 808.wav"));
        assert!(!matches("\"808 kick\"", "808 snare kick"));
        assert!(matches("k*k.wav", "kick.wav"));
        assert!(!matches("k*k.wav", "kick.flac"));
        assert!(matches("h?t*", "hat 01.wav"));
        assert!(matches("kick*.wav", "kick 01.wav"));
        assert!(matches("kick*", "kick drum"));
        // OR binds looser than AND
        assert!(matches("kick snare OR hat", "hat"));
        assert!(matches("kick snare OR hat", "kick snare"));
        // dangling OR does not add an empty group
        assert_eq!(parse("kick OR"), vec![vec![Term { text: "kick".into(), negated: false, wildcard: false }]]);
        // NOT applies to the next term only
        assert!(!matches("NOT kick snare", "kick"));
        assert!(matches("NOT kick snare", "snare"));
    }
}
