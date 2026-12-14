//! Port of `src/core/TypeAhead.h`: type-to-jump in lists and menus.
//!
//! Typing while a list or a popup menu has the keyboard selects the row whose text starts with what was typed: the
//! first letter jumps, more letters typed quickly (within [`TIMEOUT_MS`]) narrow it to a longer prefix, and the same
//! letter again goes on to the next row that starts with it. Pure: the UI passes the rows' texts.

/// A pause longer than this starts a new prefix.
pub const TIMEOUT_MS: u32 = 1000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// the list or menu typed into last
    pub owner: usize,
    /// the prefix so far (lower case)
    pub typed: Vec<char>,
    pub last_ms: u32,
}

pub fn lower(c: char) -> char {
    if ('A'..='Z').contains(&c) {
        return char::from_u32(c as u32 - 'A' as u32 + 'a' as u32).unwrap();
    }
    // Latin-1 capitals (the UI lower-cases the rest before)
    if ('\u{C0}'..='\u{DE}').contains(&c) && c != '\u{D7}' {
        return char::from_u32(c as u32 + 0x20).unwrap();
    }
    c
}

/// A row's text as it is matched: lower case, without LYNX's menu accelerator marks (U+0001), cut at a tab, leading
/// spaces dropped.
pub fn key(text: &[char]) -> Vec<char> {
    let mut out = Vec::new();
    for &c in text {
        if c == '\t' {
            break;
        }
        if c == '\u{1}' || (out.is_empty() && (c == ' ' || c == '\u{A0}')) {
            continue;
        }
        out.push(lower(c));
    }
    out
}

/// The row to select after `typed` was typed into `owner` (a list of `count` rows whose selected row is `current`, -1
/// for none) at `now_ms`; -1 when nothing starts with the prefix, or when the key is not one that types.
pub fn find<F>(state: &mut State, owner: usize, typed: char, now_ms: u32, current: i32, count: i32, text_of: F) -> i32
where
    F: Fn(i32) -> Vec<char>,
{
    if count <= 0 || typed < ' ' || typed == '\u{7F}' {
        return -1;
    }
    if owner != state.owner || now_ms.wrapping_sub(state.last_ms) > TIMEOUT_MS {
        state.typed.clear();
    }
    state.owner = owner;
    state.last_ms = now_ms;
    if state.typed.is_empty() && typed == ' ' {
        return -1;
    }
    state.typed.push(lower(typed));

    // the same letter again (or once): the next row that starts with it, after the selected one
    let t = &state.typed;
    let one_letter = t.iter().all(|c| *c == t[0]);
    let prefix: Vec<char> = if one_letter { vec![t[0]] } else { t.clone() };
    let start = if one_letter { current + 1 } else if current < 0 { 0 } else { current };
    for i in 0..count {
        let row = ((start % count) + count + i) % count;
        let row_key = key(&text_of(row));
        if row_key.len() >= prefix.len() && row_key[..prefix.len()] == prefix[..] {
            return row;
        }
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Vec<char>> {
        ["Alpha", "Beta", "Bravo", "Charlie", "beta 2"].iter().map(|s| s.chars().collect()).collect()
    }

    #[test]
    fn first_letter_then_prefix_then_next_row() {
        let mut st = State::default();
        let r = rows();
        let text = |i: i32| r[i as usize].clone();
        assert_eq!(find(&mut st, 1, 'b', 0, -1, 5, text), 1);
        assert_eq!(find(&mut st, 1, 'r', 100, 1, 5, text), 2); // "br" -> Bravo
        assert_eq!(find(&mut st, 1, 'a', 200, 2, 5, text), 2); // "bra" -> Bravo
        // the same letter again goes on to the next row
        let mut st = State::default();
        assert_eq!(find(&mut st, 1, 'b', 0, -1, 5, text), 1);
        assert_eq!(find(&mut st, 1, 'b', 100, 1, 5, text), 2);
        assert_eq!(find(&mut st, 1, 'b', 200, 2, 5, text), 4);
        assert_eq!(find(&mut st, 1, 'b', 300, 4, 5, text), 1); // wraps
    }

    #[test]
    fn timeout_and_owner_start_a_new_prefix() {
        let mut st = State::default();
        let r = rows();
        let text = |i: i32| r[i as usize].clone();
        assert_eq!(find(&mut st, 1, 'b', 0, -1, 5, text), 1);
        assert_eq!(find(&mut st, 1, 'r', 1000, 1, 5, text), 2); // still "br"
        assert_eq!(find(&mut st, 1, 'r', 2001, 2, 5, text), -1); // timeout: "r" alone, no row
        let mut st = State::default();
        assert_eq!(find(&mut st, 1, 'b', 0, -1, 5, text), 1);
        assert_eq!(find(&mut st, 2, 'r', 100, 1, 5, text), -1); // another owner: "r"
    }

    #[test]
    fn keys_that_do_not_type() {
        let mut st = State::default();
        let r = rows();
        let text = |i: i32| r[i as usize].clone();
        assert_eq!(find(&mut st, 1, ' ', 0, -1, 5, text), -1); // no prefix yet
        assert_eq!(find(&mut st, 1, '\u{1}', 0, -1, 5, text), -1);
        assert_eq!(find(&mut st, 1, '\u{7F}', 0, -1, 5, text), -1);
        assert_eq!(find(&mut st, 1, 'z', 0, -1, 5, text), -1);
        assert_eq!(find(&mut st, 1, 'a', 0, -1, 0, text), -1);
    }

    #[test]
    fn row_keys_drop_marks_tabs_and_leading_spaces() {
        let k = key(&[' ', '\u{1}', 'H', 'e', 'l', 'l', 'o', '\t', 'C', 't', 'r', 'l']);
        assert_eq!(k, vec!['h', 'e', 'l', 'l', 'o']);
        assert_eq!(lower('\u{C9}'), '\u{E9}');
        assert_eq!(lower('A'), 'a');
        assert_eq!(key(&"  \u{1}\u{C9}toile\tCtrl+E".chars().collect::<Vec<_>>()), "\u{E9}toile".chars().collect::<Vec<_>>());
    }

    // tests/UserFix190ibTests.inc: userfix190ib_type_to_jump_first_letter_prefix_and_cycling
    #[test]
    fn first_letter_prefix_and_cycling_through_a_menu() {
        let items: Vec<Vec<char>> = [
            "Shift left\tShift+Left",
            "Shift right\tShift+Right",
            "Allow resizing from left",
            "Nudge clips with mouse wheel",
            "Dropping on track header locks to content",
            "Drop audio on track headers",
            "Mute\tAlt+M",
            "Cu\u{1}t",
            "Delete space\tCtrl+Del",
        ]
        .iter()
        .map(|s| s.chars().collect())
        .collect();
        let text = |i: i32| items[i as usize].clone();
        let n = items.len() as i32;
        let mut st = State::default();
        let list = 0usize;
        // "D" jumps to the first item starting with D, "D" again (a pause or not) to the next one, then around
        assert_eq!(find(&mut st, list, 'D', 1000, -1, n, text), 4);
        assert_eq!(find(&mut st, list, 'd', 1100, 4, n, text), 5);
        assert_eq!(find(&mut st, list, 'd', 1200, 5, n, text), 8);
        assert_eq!(find(&mut st, list, 'd', 1300, 8, n, text), 4);
        // a pause starts a new prefix
        assert_eq!(find(&mut st, list, 'd', 5000, 0, n, text), 4);
        assert_eq!(find(&mut st, list, 'r', 5100, 4, n, text), 4);
        assert_eq!(find(&mut st, list, 'o', 5200, 4, n, text), 4);
        assert_eq!(find(&mut st, list, 'p', 5300, 4, n, text), 4);
        assert_eq!(find(&mut st, list, ' ', 5400, 4, n, text), 5);
        assert_eq!(find(&mut st, list, 'a', 5500, 5, n, text), 5);
        // nothing starts with "dropx": no jump
        assert_eq!(find(&mut st, list, 'x', 5600, 5, n, text), -1);
        // the accelerator mark and the key text don't count
        assert_eq!(find(&mut st, list, 'c', 9000, 0, n, text), 7);
        assert_eq!(find(&mut st, list, 'u', 9100, 7, n, text), 7);
        assert_eq!(find(&mut st, list, 't', 9200, 7, n, text), 7);
        assert_eq!(find(&mut st, list, 'm', 20000, 0, n, text), 6);
        // another list starts a new prefix at once; a space or a control key alone never jumps
        let other = 1usize;
        assert_eq!(find(&mut st, other, 'n', 20100, -1, n, text), 3);
        assert_eq!(find(&mut st, list, ' ', 30000, 0, n, text), -1);
        assert_eq!(find(&mut st, list, '\r', 30100, 0, n, text), -1);
        assert_eq!(find(&mut st, list, 'a', 30200, 0, 0, text), -1);
    }
}
