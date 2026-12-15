//! Browser search queries (round 190io, docs/WORKFLOW_FL.md P2): case-insensitive (ASCII)
//! matching of file names against a small query language (AND, OR, NOT / -, phrases, * and ?
//! wildcards). Port of `core/SearchQuery.{h,cpp}`.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Term {
    pub text: String,     // lower-case
    pub negated: bool,
    pub wildcard: bool, // contains * or ?: matched against the whole name
}

// Groups of AND-ed terms, OR-ed together.
pub type Query = Vec<Vec<Term>>;

fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

// Splits into tokens; a quoted phrase is one token (kept with a leading '"' marker).
fn tokens(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    fn flush(current: &mut String, out: &mut Vec<String>) {
        if !current.is_empty() {
            out.push(std::mem::take(current));
        }
    }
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
        if !quoted && c.is_ascii_whitespace() {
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

// Wildcard match of the whole text (* and ?), case-insensitive.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = lower(pattern).chars().collect();
    let t: Vec<char> = lower(text).chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if star.is_some() {
            pi = star.unwrap() + 1;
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
        let mut term = Term { negated: negate_next, ..Default::default() };
        negate_next = false;
        let mut text = if phrase { token[1..].to_string() } else { token };
        if !phrase && text.chars().count() > 1 && text.starts_with('-') {
            term.negated = true;
            text = text[1..].to_string();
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
            let hit = if term.wildcard { wildcard_match(&term.text, &lowered) } else { lowered.contains(&term.text) };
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

    // p2_browser_search
    #[test]
    fn browser_search() {
        assert!(matches("", "anything.wav"));
        assert!(matches("kick", "Big KICK 01.wav") && !matches("kick", "snare.wav"));
        assert!(matches("kick 808", "808 Kick.wav") && !matches("kick 808", "909 Kick.wav"));
        assert!(matches("kick AND 808", "kick_808.wav"));
        assert!(matches("kick OR snare", "snare.wav") && matches("kick OR snare", "kick.wav") && !matches("kick OR snare", "hat.wav"));
        assert!(!matches("kick -loop", "kick loop.wav") && matches("kick -loop", "kick one.wav"));
        assert!(!matches("kick NOT loop", "kick loop.wav"));
        assert!(matches("\"808 kick\"", "my 808 kick.wav") && !matches("\"808 kick\"", "kick 808.wav"));
        assert!(matches("k*k.wav", "kick.wav") && !matches("k*k.wav", "kick.flac") && matches("h?t*", "hat 01.wav"));
        assert!(wildcard_match("*", "") && !wildcard_match("?", ""));
    }
}
