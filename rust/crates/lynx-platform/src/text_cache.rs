//! Port of the cache keys, hashing and eviction rules of `src/ui/TextCache.h`: laid-out text kept per text, font and
//! box. JUCE's `GlyphArrangement` and the actual shaping are the host; the data held per call and the key that finds
//! it are here.

use std::collections::HashMap;
use std::sync::Arc;

pub const MAX_GLYPHS: usize = 6000;
pub const MAX_WIDTHS: usize = 4000;

/// `v` in hundredths (drawText box sizes).
pub fn hundredths(v: f32) -> i64 {
    (v as f64 * 100.0).round() as i64
}

/// `v` in thousandths (font height and scale, minimum scale).
pub fn thousandths(v: f32) -> i64 {
    (v as f64 * 1000.0).round() as i64
}

pub fn mix_hash(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(1099511628211)
}

/// One drawText / drawFittedText call: what the box and the options were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// 't' drawText, 'f' drawFittedText
    pub kind: char,
    /// drawText: hundredths; drawFittedText: whole pixels
    pub width: i64,
    pub height: i64,
    /// thousandths
    pub min_scale: i64,
    pub flags: i32,
    pub lines: i32,
    pub ellipsis: bool,
}

impl Call {
    pub fn draw_text(width: f32, height: f32, flags: i32, ellipsis: bool) -> Self {
        Self { kind: 't', width: hundredths(width), height: hundredths(height), min_scale: 0, flags, lines: 0, ellipsis }
    }

    pub fn draw_fitted(width: i32, height: i32, flags: i32, lines: i32, min_scale: f32) -> Self {
        // issue #379: the glyphs are never narrowed; a smaller scale is taken as 1
        Self { kind: 'f', width: width as i64, height: height as i64, min_scale: thousandths(1.0f32.max(min_scale)), flags, lines, ellipsis: false }
    }
}

/// The parts of a font that make two calls share an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontId {
    pub name: String,
    pub style: String,
    pub height: i64,
    pub scale: i64,
    pub underlined: bool,
}

impl FontId {
    pub fn new(name: impl Into<String>, style: impl Into<String>, height: f32, scale: f32, underlined: bool) -> Self {
        Self { name: name.into(), style: style.into(), height: thousandths(height), scale: thousandths(scale), underlined }
    }

    /// The string key of the non-hashed path ("name|style|height|scale" + "u").
    pub fn key(&self) -> String {
        format!("{}|{}|{:.3}|{:.3}{}", self.name, self.style, self.height as f64 / 1000.0, self.scale as f64 / 1000.0, if self.underlined { "u" } else { "" })
    }
}

/// Everything an entry is found by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryKey {
    pub call: Call,
    pub font: FontId,
    pub text: String,
}

fn same_call(a: &Call, b: &Call) -> bool {
    a == b
}

/// The 64-bit hash of a call's fields, font and text (FNV mixing, as the C++).
pub fn cache_hash(call: &Call, font: &FontId, text: &str) -> u64 {
    let mut h = 1469598103934665603u64;
    h = mix_hash(h, call.kind as u8 as u64);
    h = mix_hash(h, call.width as u64);
    h = mix_hash(h, call.height as u64);
    h = mix_hash(h, call.min_scale as u64);
    h = mix_hash(h, call.flags as u32 as u64);
    h = mix_hash(h, call.lines as u32 as u64);
    h = mix_hash(h, call.ellipsis as u64);
    h = mix_hash(h, font.height as u64);
    h = mix_hash(h, font.scale as u64);
    h = mix_hash(h, font.underlined as u64);
    h = mix_hash(h, text_hash(text));
    h
}

/// JUCE's `String::hashCode64` is not available here: the port hashes the UTF-8 bytes with the same FNV-style mix.
pub fn text_hash(text: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in text.as_bytes() {
        h = mix_hash(h, *b as u64);
    }
    h
}

/// The glyph cache: entries under a hash, found by all of the key's fields, cleared when it grows too large.
pub struct GlyphCache<V> {
    map: HashMap<u64, Vec<(EntryKey, Arc<V>)>>,
    max: usize,
}

impl<V> Default for GlyphCache<V> {
    fn default() -> Self {
        Self { map: HashMap::new(), max: MAX_GLYPHS }
    }
}

impl<V> GlyphCache<V> {
    pub fn with_max(max: usize) -> Self {
        Self { map: HashMap::new(), max }
    }

    pub fn len(&self) -> usize {
        self.map.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The entry for `key`, made by `make` on a miss. A hit never calls `make`.
    pub fn get_or_insert(&mut self, call: Call, font: FontId, text: &str, make: impl FnOnce() -> V) -> Arc<V> {
        let key = EntryKey { call, font, text: text.to_owned() };
        let h = cache_hash(&call, &key.font, text);
        if let Some(list) = self.map.get(&h) {
            for (e, v) in list {
                if same_call(&e.call, &key.call) && e.text == key.text && e.font.height == key.font.height && e.font.scale == key.font.scale
                    && e.font.underlined == key.font.underlined && e.font.style == key.font.style && e.font.name == key.font.name
                {
                    return v.clone();
                }
            }
        }
        if self.len() > self.max {
            self.map.clear();
        }
        let v = Arc::new(make());
        self.map.entry(h).or_default().push((key, v.clone()));
        v
    }
}

/// The width cache of `stringWidth`: per font and text, capped.
pub struct WidthCache {
    map: HashMap<u64, Vec<(FontId, String, f32)>>,
    max: usize,
}

impl Default for WidthCache {
    fn default() -> Self {
        Self { map: HashMap::new(), max: MAX_WIDTHS }
    }
}

impl WidthCache {
    pub fn len(&self) -> usize {
        self.map.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn width(&mut self, font: &FontId, text: &str, measure: impl FnOnce() -> f32) -> f32 {
        let mut h = mix_hash(mix_hash(0x9e3779b97f4a7c15, font.height as u64), font.scale as u64);
        h = mix_hash(h, text_hash(text));
        h = mix_hash(h, text_hash(&font.style));
        if let Some(list) = self.map.get(&h) {
            for (f, t, w) in list {
                if f == font && t == text {
                    return *w;
                }
            }
        }
        if self.len() > self.max {
            self.map.clear();
        }
        let w = measure();
        self.map.entry(h).or_default().push((font.clone(), text.to_owned(), w));
        w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_and_hashing() {
        assert_eq!(hundredths(12.345), 1235);
        assert_eq!(hundredths(0.1), 10);
        assert_eq!(thousandths(1.2345), 1235);
        assert_eq!(mix_hash(0, 1), 1099511628211);
        let call = Call::draw_text(100.0, 20.0, 2, true);
        let font = FontId::new("Open Sans", "Regular", 13.0, 1.0, false);
        assert_eq!(cache_hash(&call, &font, "Kick"), cache_hash(&call, &font, "Kick"));
        assert_ne!(cache_hash(&call, &font, "Kick"), cache_hash(&call, &font, "Snare"));
        // the hash leaves the family and style out (they are checked on a collision), as the C++
        let bold = FontId::new("Open Sans", "Bold", 13.0, 1.0, false);
        let mut cache = GlyphCache::<u8>::default();
        cache.get_or_insert(call, font.clone(), "Kick", || 1);
        let mut made = false;
        cache.get_or_insert(call, bold.clone(), "Kick", || {
            made = true;
            2
        });
        assert!(made); // a different style is a miss even under the same hash
        assert_ne!(cache_hash(&Call::draw_fitted(100, 20, 2, 1, 0.5), &font, "x"), cache_hash(&Call::draw_text(100.0, 20.0, 2, false), &font, "x"));
        assert_eq!(font.key(), "Open Sans|Regular|13.000|1.000");
    }

    #[test]
    fn glyph_cache_hits_and_clears() {
        let mut cache = GlyphCache::with_max(2);
        let font = FontId::new("F", "S", 10.0, 1.0, false);
        let call = Call::draw_text(10.0, 10.0, 0, false);
        let mut made = 0;
        let a = cache.get_or_insert(call, font.clone(), "a", || {
            made += 1;
            1
        });
        let b = cache.get_or_insert(call, font.clone(), "a", || {
            made += 1;
            2
        });
        assert_eq!((*a, *b, made), (1, 1, 1)); // a hit makes nothing
        cache.get_or_insert(call, font.clone(), "b", || 2);
        assert_eq!(cache.len(), 2);
        // the C++ clears only when the map is already over the limit on a miss
        cache.get_or_insert(call, font.clone(), "c", || 3);
        assert_eq!(cache.len(), 3);
        cache.get_or_insert(call, font.clone(), "d", || 4);
        assert_eq!(cache.len(), 1);
        assert!(!cache.is_empty());
    }

    #[test]
    fn width_cache_is_per_font_and_text() {
        let mut cache = WidthCache::default();
        let font = FontId::new("F", "S", 12.0, 1.0, false);
        let mut measured = 0;
        assert_eq!(cache.width(&font, "hello", || { measured += 1; 30.0 }), 30.0);
        assert_eq!(cache.width(&font, "hello", || { measured += 1; 99.0 }), 30.0);
        assert_eq!(measured, 1);
        assert_eq!(cache.width(&font, "other", || 12.0), 12.0);
        assert_eq!(cache.len(), 2);
        assert!(!cache.is_empty());
    }
}
