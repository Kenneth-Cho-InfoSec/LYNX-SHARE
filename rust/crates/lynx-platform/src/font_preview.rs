//! Port of `src/core/FontPreview.h`: an interface-font list drawn in each family, with a small LRU of loaded faces.

use std::collections::HashMap;

/// `glyph_of(codepoint)`: the face's nominal glyph for the code point, or None. Spaces and other blanks are not needed.
pub fn shows_own_name<F>(name: &[char], mut glyph_of: F) -> bool
where
    F: FnMut(char) -> Option<u32>,
{
    let mut letters = 0;
    for &c in name {
        if matches!(c, ' ' | '\t' | '\u{00A0}' | '\u{3000}') {
            continue;
        }
        let Some(glyph) = glyph_of(c) else { return false };
        if glyph == 0 {
            return false; // (glyph 0 is .notdef)
        }
        if ('\u{20}'..='\u{FF}').contains(&c) {
            let twin = glyph_of(char::from_u32(0xF000 + c as u32).unwrap_or('\u{FFFD}'));
            if twin == Some(glyph) {
                return false; // a symbol-encoded font: its letters are pictures
            }
        }
        letters += 1;
    }
    letters > 0
}

/// A cache of at most `capacity` entries, the least recently used one dropped first.
pub struct Lru<V> {
    capacity: usize,
    order: Vec<String>, // most recently used first
    values: HashMap<String, V>,
}

impl<V> Lru<V> {
    pub fn new(capacity: usize) -> Self {
        Self { capacity: capacity.max(1), order: Vec::new(), values: HashMap::new() }
    }

    /// The entry for `key`, now the most recently used one; None when there is none.
    pub fn find(&mut self, key: &str) -> Option<&mut V> {
        if !self.values.contains_key(key) {
            return None;
        }
        self.order.retain(|k| k != key);
        self.order.insert(0, key.to_owned());
        self.values.get_mut(key)
    }

    pub fn put(&mut self, key: &str, value: V) -> &mut V {
        if self.values.contains_key(key) {
            self.order.retain(|k| k != key);
            self.order.insert(0, key.to_owned());
            let v = self.values.get_mut(key).unwrap();
            *v = value;
            return v;
        }
        self.order.insert(0, key.to_owned());
        self.values.insert(key.to_owned(), value);
        while self.order.len() > self.capacity {
            let old = self.order.pop().unwrap();
            self.values.remove(&old);
        }
        self.values.get_mut(key).unwrap()
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.values.clear();
    }
}

/// The faces the Interface font list keeps.
pub const CACHE_SIZE: usize = 96;

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Round190usTests.inc
    #[test]
    fn a_face_shows_its_own_name_unless_it_cannot() {
        let text = |c: char| if c < '\u{E000}' { Some(c as u32 + 3) } else { None };
        let symbol = |c: char| {
            if ('\u{F020}'..='\u{F0FF}').contains(&c) {
                Some(c as u32 - 0xF000 + 3)
            } else if ('\u{20}'..='\u{FF}').contains(&c) {
                Some(c as u32 + 3)
            } else {
                None
            }
        };
        let notdef = |c: char| if c == 'q' { Some(0) } else { Some(c as u32) };
        let nerd = |c: char| Some(c as u32 + 7);
        let chars = |s: &str| s.chars().collect::<Vec<_>>();
        assert!(shows_own_name(&chars("Ubuntu Sans"), text));
        assert!(shows_own_name(&chars("微软雅黑"), text));
        assert!(!shows_own_name(&chars("Wingdings 3"), symbol));
        assert!(!shows_own_name(&chars("Noto Sans Syriac"), |c| if c >= '\u{0700}' { Some(5) } else { None }));
        assert!(shows_own_name(&chars("Box"), notdef));
        assert!(!shows_own_name(&chars("Quq"), notdef));
        assert!(shows_own_name(&chars("Hack Nerd Font"), nerd));
        assert!(!shows_own_name(&chars(""), text));
    }

    #[test]
    fn the_face_cache_drops_the_least_recently_drawn() {
        let mut lru: Lru<i32> = Lru::new(3);
        lru.put("a", 1);
        lru.put("b", 2);
        lru.put("c", 3);
        assert!(lru.find("a").is_some()); // a drawn again
        lru.put("d", 4); // b goes
        assert_eq!(lru.len(), 3);
        assert!(lru.find("b").is_none());
        assert_eq!(lru.find("a"), Some(&mut 1));
        lru.put("a", 7);
        assert!(lru.len() == 3 && lru.find("a") == Some(&mut 7));
        lru.clear();
        assert!(lru.len() == 0 && lru.find("c").is_none());
    }

    #[test]
    fn capacity_zero_is_one() {
        let mut lru: Lru<i32> = Lru::new(0);
        lru.put("a", 1);
        lru.put("b", 2);
        assert_eq!(lru.len(), 1);
        assert!(lru.find("a").is_none() && lru.find("b") == Some(&mut 2));
    }
}
