//! A small XML reader / writer for the plugin descriptions and the scan result file
//! (`juce::XmlElement`, `juce::parseXML`).
//!
//! Only what LYNX's bridge exchanges: elements, attributes, nesting, the XML declaration, comments and
//! CDATA. Text content is skipped (the plugin XML has none). Attribute values are entity-decoded on read
//! and escaped on write.

use std::collections::BTreeMap;

/// One element: its tag, attributes and children.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XmlElement {
    pub tag: String,
    attributes: BTreeMap<String, String>,
    children: Vec<XmlElement>,
}

impl XmlElement {
    pub fn new(tag: impl Into<String>) -> Self {
        Self { tag: tag.into(), attributes: BTreeMap::new(), children: Vec::new() }
    }

    pub fn set_attribute(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.attributes.insert(name.into(), value.into());
    }

    pub fn with_attribute(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.set_attribute(name, value);
        self
    }

    pub fn get_string_attribute(&self, name: &str) -> String {
        self.attributes.get(name).cloned().unwrap_or_default()
    }

    pub fn get_string_attribute_or(&self, name: &str, fallback: &str) -> String {
        self.attributes.get(name).cloned().unwrap_or_else(|| fallback.to_owned())
    }

    pub fn get_int_attribute(&self, name: &str) -> i32 {
        juce_int_value(&self.get_string_attribute(name))
    }

    pub fn get_bool_attribute(&self, name: &str, fallback: bool) -> bool {
        match self.attributes.get(name) {
            None => fallback,
            // XmlElement::getBoolAttribute: the first non-whitespace character
            Some(text) => matches!(text.trim_start().chars().next(), Some('1' | 't' | 'y' | 'T' | 'Y')),
        }
    }

    /// `String::getHexValue32`: every hex digit, other characters skipped.
    pub fn get_hex_attribute(&self, name: &str) -> u32 {
        hex_to_u64(&self.get_string_attribute(name)) as u32
    }

    /// `getStringAttribute (name, fallback).getHexValue32()`.
    pub fn get_hex_attribute_or(&self, name: &str, fallback: &str) -> u32 {
        hex_to_u64(&self.get_string_attribute_or(name, fallback)) as u32
    }

    pub fn get_hex64_attribute(&self, name: &str) -> i64 {
        hex_to_u64(&self.get_string_attribute(name)) as i64
    }

    pub fn has_tag_name(&self, tag: &str) -> bool {
        self.tag == tag
    }

    pub fn children(&self) -> &[XmlElement] {
        &self.children
    }

    pub fn append_child(&mut self, child: XmlElement) {
        self.children.push(child);
    }

    pub fn attribute_count(&self) -> usize {
        self.attributes.len()
    }

    /// The element as text (attributes escaped, empty elements self-closed).
    pub fn to_string(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out
    }

    fn write(&self, out: &mut String, indent: usize) {
        for _ in 0..indent {
            out.push(' ');
        }
        out.push('<');
        out.push_str(&self.tag);
        for (name, value) in &self.attributes {
            out.push(' ');
            out.push_str(name);
            out.push_str("=\"");
            escape_into(out, value);
            out.push('"');
        }
        if self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        out.push('\n');
        for child in &self.children {
            child.write(out, indent + 2);
        }
        for _ in 0..indent {
            out.push(' ');
        }
        out.push_str("</");
        out.push_str(&self.tag);
        out.push('>');
    }
}

/// `String::getIntValue` (C `atoi`): skip leading whitespace, an optional sign, then digits until
/// the first other character; 0 when no digit follows.
///
/// shortcut: an overflowing number saturates at the `i32` end; `atoi`'s overflow is undefined, and
/// no LYNX attribute is that large.
fn juce_int_value(text: &str) -> i32 {
    let bytes = text.as_bytes();
    let whitespace = |b: u8| b.is_ascii_whitespace() || b == 0x0b;
    let mut i = 0;
    while i < bytes.len() && whitespace(bytes[i]) {
        i += 1;
    }
    let negative = bytes.get(i) == Some(&b'-');
    if negative || bytes.get(i) == Some(&b'+') {
        i += 1;
    }
    let mut value: i64 = 0;
    let mut any = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        any = true;
        value = value.saturating_mul(10).saturating_add(i64::from(bytes[i] - b'0'));
        i += 1;
    }
    if !any {
        return 0;
    }
    let signed = if negative { -value } else { value };
    signed.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// `CharacterFunctions::HexParser`: every hex digit of the string, shifted in; all other characters
/// are skipped, and the `u64` wraps as the C++ unsigned shifts do.
fn hex_to_u64(text: &str) -> u64 {
    let mut result = 0u64;
    for c in text.chars() {
        if let Some(digit) = c.to_digit(16) {
            result = (result << 4) | u64::from(digit);
        }
    }
    result
}

fn escape_into(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Parses one element (`juce::parseXML`); `None` on malformed input.
pub fn parse(text: &str) -> Option<XmlElement> {
    let mut parser = Parser { bytes: text.as_bytes(), at: 0 };
    parser.skip_misc();
    let root = parser.element(0)?;
    parser.skip_misc();
    (parser.at == parser.bytes.len()).then_some(root)
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

const MAX_DEPTH: usize = 256;

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        self.bytes[self.at..].starts_with(text.as_bytes())
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    /// Whitespace, the XML declaration, comments, doctype and processing instructions.
    fn skip_misc(&mut self) {
        loop {
            self.skip_whitespace();
            if self.starts_with("<?") {
                if let Some(end) = find(&self.bytes[self.at..], b"?>") {
                    self.at += end + 2;
                    continue;
                }
            } else if self.starts_with("<!--") {
                if let Some(end) = find(&self.bytes[self.at..], b"-->") {
                    self.at += end + 3;
                    continue;
                }
            } else if self.starts_with("<!DOCTYPE") || self.starts_with("<!doctype") {
                if let Some(end) = find(&self.bytes[self.at..], b">") {
                    self.at += end + 1;
                    continue;
                }
            }
            return;
        }
    }

    fn take(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.at += 1;
        Some(b)
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        (self.take()? == byte).then_some(())
    }

    fn name(&mut self) -> Option<String> {
        let start = self.at;
        while matches!(self.peek(), Some(b) if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.')) {
            self.at += 1;
        }
        (self.at > start).then(|| String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned())
    }

    fn quoted(&mut self) -> Option<String> {
        let quote = self.take()?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        let start = self.at;
        while self.peek()? != quote {
            self.at += 1;
        }
        let text = String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned();
        self.at += 1;
        Some(unescape(&text))
    }

    fn element(&mut self, depth: usize) -> Option<XmlElement> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.expect(b'<')?;
        let tag = self.name()?;
        let mut element = XmlElement::new(tag.clone());
        loop {
            self.skip_whitespace();
            match self.peek()? {
                b'/' => {
                    self.at += 1;
                    self.expect(b'>')?;
                    return Some(element);
                }
                b'>' => {
                    self.at += 1;
                    break;
                }
                _ => {
                    let name = self.name()?;
                    self.skip_whitespace();
                    self.expect(b'=')?;
                    self.skip_whitespace();
                    let value = self.quoted()?;
                    element.set_attribute(name, value);
                }
            }
        }
        loop {
            self.skip_whitespace();
            if self.starts_with("</") {
                self.at += 2;
                let closing = self.name()?;
                self.skip_whitespace();
                self.expect(b'>')?;
                return (closing == tag).then_some(element);
            }
            if self.starts_with("<!--") {
                let end = find(&self.bytes[self.at..], b"-->")?;
                self.at += end + 3;
                continue;
            }
            if self.starts_with("<![CDATA[") {
                let end = find(&self.bytes[self.at..], b"]]>")?;
                self.at += end + 3;
                continue;
            }
            if self.starts_with("<?") {
                let end = find(&self.bytes[self.at..], b"?>")?;
                self.at += end + 2;
                continue;
            }
            if self.peek()? == b'<' {
                element.children.push(self.element(depth + 1)?);
            } else {
                // text content: not used by the plugin XML
                while self.peek()? != b'<' {
                    self.at += 1;
                }
            }
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Rng;

    #[test]
    fn elements_attributes_and_children_round_trip() {
        let mut root = XmlElement::new("PLUGINS");
        root.append_child(XmlElement::new("PLUGIN").with_attribute("name", "Synth & <Co>").with_attribute("numInputs", "2"));
        let parsed = parse(&root.to_string()).unwrap();
        assert_eq!(parsed, root);
        assert_eq!(parsed.children()[0].get_string_attribute("name"), "Synth & <Co>");
        assert_eq!(parsed.children()[0].get_int_attribute("numInputs"), 2);
    }

    #[test]
    fn the_declaration_comments_and_cdata_are_skipped() {
        let text = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- a comment --><A x='1'><![CDATA[ignored]]><B/></A>";
        let a = parse(text).unwrap();
        assert_eq!(a.tag, "A");
        assert_eq!(a.get_string_attribute("x"), "1");
        assert_eq!(a.children()[0].tag, "B");
    }

    #[test]
    fn entities_decode() {
        let a = parse("<A v=\"a&amp;b&#65;&#x42;&quot;\"/>").unwrap();
        assert_eq!(a.get_string_attribute("v"), "a&bAB\"");
    }

    #[test]
    fn hex_values_follow_juce() {
        let a = parse("<A uid=\"4c585632\" time=\"ff\" none=\"zz\"/>").unwrap();
        assert_eq!(a.get_hex_attribute("uid"), 0x4c58_5632);
        assert_eq!(a.get_hex64_attribute("time"), 0xff);
        assert_eq!(a.get_hex_attribute("none"), 0);
        assert_eq!(a.get_hex_attribute("missing"), 0);
        // HexParser: every hex digit counts, other characters are skipped (not a stop)
        let b = parse("<A v=\"12zz34\" p=\"0x10\" s=\"ff ff\" w=\"1ffffffffffffffff\"/>").unwrap();
        assert_eq!(b.get_hex_attribute("v"), 0x1234);
        assert_eq!(b.get_hex_attribute("p"), 0x10);
        assert_eq!(b.get_hex_attribute("s"), 0xffff);
        // the u64 wraps as the C++ unsigned shifts do, then getHexValue32 keeps the low 32 bits
        assert_eq!(b.get_hex64_attribute("w"), 0xffff_ffff_ffff_ffffu64 as i64);
        assert_eq!(b.get_hex_attribute("w"), 0xffff_ffff);
        assert_eq!(b.get_hex_attribute_or("missing", "1a"), 0x1a);
    }

    #[test]
    fn int_values_follow_atoi() {
        // String::getIntValue is C atoi: whitespace, sign, digits, then stop
        let a = parse("<A i=\"12x\" j=\" -3 \" k=\"x12\" l=\"+7\" m=\"-\" n=\"\"/>").unwrap();
        assert_eq!(a.get_int_attribute("i"), 12);
        assert_eq!(a.get_int_attribute("j"), -3);
        assert_eq!(a.get_int_attribute("k"), 0);
        assert_eq!(a.get_int_attribute("l"), 7);
        assert_eq!(a.get_int_attribute("m"), 0);
        assert_eq!(a.get_int_attribute("n"), 0);
        assert_eq!(a.get_int_attribute("missing"), 0);
    }

    #[test]
    fn bool_attributes_follow_juce() {
        // XmlElement::getBoolAttribute: the first non-whitespace character is 1 / t / y (any case)
        let a = parse("<A one=\"1\" yes=\"true\" no=\"0\" off=\"false\" on=\"on\" upper=\"TRUE\" space=\" y\" empty=\"\"/>").unwrap();
        assert!(a.get_bool_attribute("one", false));
        assert!(a.get_bool_attribute("yes", false));
        assert!(!a.get_bool_attribute("no", true));
        assert!(!a.get_bool_attribute("off", true));
        assert!(!a.get_bool_attribute("on", true)); // "on" is not one of JUCE's true words
        assert!(a.get_bool_attribute("upper", false));
        assert!(a.get_bool_attribute("space", false));
        assert!(!a.get_bool_attribute("empty", true));
        assert!(a.get_bool_attribute("missing", true));
    }

    #[test]
    fn malformed_xml_is_refused() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("<A>"), None); // no closing tag
        assert_eq!(parse("<A></B>"), None); // mismatched
        assert_eq!(parse("<A x=\"1\">"), None);
        assert_eq!(parse("<A/><B/>"), None); // two roots
        assert_eq!(parse("<A x=1/>"), None); // unquoted
        assert_eq!(parse("text"), None);
    }

    #[test]
    fn truncated_xml_is_refused() {
        for text in [
            "<",
            "<A",
            "<A ",
            "<A x",
            "<A x=",
            "<A x=\"1",
            "<A x='1'",
            "<A x=\"1\"",
            "<A>",
            "<A><B>",
            "<A></A",
            "<A></A></A>", // trailing extra root
            "</A>",
            "<?xml version=\"1.0\"?>",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn unterminated_misc_is_refused() {
        assert_eq!(parse("<!-- open"), None);
        assert_eq!(parse("<A><!-- open</A>"), None);
        assert_eq!(parse("<A><![CDATA[open</A>"), None);
        assert_eq!(parse("<A><?pi open</A>"), None);
    }

    #[test]
    fn deeply_nested_xml_stops_at_the_depth_limit() {
        let nest = |n: usize| format!("{}{}", "<A>".repeat(n), "</A>".repeat(n));
        assert!(parse(&nest(MAX_DEPTH + 1)).is_some());
        assert_eq!(parse(&nest(MAX_DEPTH + 2)), None);
    }

    #[test]
    fn whitespace_and_text_content_are_tolerated() {
        let a = parse("  <A  x = '1'  y=\"2\" >\n  some text\n  <B />\n more </A>  ").unwrap();
        assert_eq!(a.tag, "A");
        assert_eq!(a.get_string_attribute("x"), "1");
        assert_eq!(a.get_string_attribute("y"), "2");
        assert_eq!(a.children().len(), 1);
        assert_eq!(a.children()[0].tag, "B");
        // an empty element with no children self-closes when written
        assert_eq!(parse(" <A></A> ").unwrap().to_string(), "<A/>");
    }

    #[test]
    fn unknown_and_unterminated_entities_are_kept() {
        let a = parse("<A v=\"a&unknown;b&ampc&#xZZ;\"/>").unwrap();
        assert_eq!(a.get_string_attribute("v"), "a&unknown;b&ampc&#xZZ;");
        // numeric entities that are not a character are kept too
        let a = parse("<A v=\"&#x110000;\"/>").unwrap();
        assert_eq!(a.get_string_attribute("v"), "&#x110000;");
    }

    #[test]
    fn every_escaped_character_round_trips() {
        let element = XmlElement::new("A").with_attribute("v", "&<>\"'");
        let text = element.to_string();
        assert_eq!(text, "<A v=\"&amp;&lt;&gt;&quot;&apos;\"/>");
        assert_eq!(parse(&text).unwrap().get_string_attribute("v"), "&<>\"'");
    }

    #[test]
    fn attribute_readers_fall_back_on_bad_values() {
        let a = parse("<A i=\"12x\" j=\" -3 \" b=\"\" h=\"\"/>").unwrap();
        assert_eq!(a.get_int_attribute("i"), 12); // atoi reads the leading number
        assert_eq!(a.get_int_attribute("j"), -3);
        assert_eq!(a.get_int_attribute("missing"), 0);
        assert!(!a.get_bool_attribute("b", true)); // present but not a true word
        assert!(a.get_bool_attribute("missing", true));
        assert_eq!(a.get_hex_attribute("h"), 0);
        assert_eq!(a.get_string_attribute_or("missing", "fallback"), "fallback");
    }

    fn random_name(rng: &mut Rng) -> String {
        const START: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_";
        const REST: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789-.:";
        let mut name = String::from(*rng.pick(START) as char);
        for _ in 0..rng.below(6) {
            name.push(*rng.pick(REST) as char);
        }
        name
    }

    fn random_value(rng: &mut Rng) -> String {
        // the characters that must be escaped, whitespace, and multi-byte text
        const CHARS: &[char] = &['a', 'Z', '0', ' ', '\t', '\n', '&', '<', '>', '"', '\'', '/', ';', '#', 'é', '中', '😀'];
        (0..rng.below(13)).map(|_| *rng.pick(CHARS)).collect()
    }

    fn random_element(rng: &mut Rng, depth: usize) -> XmlElement {
        let mut element = XmlElement::new(random_name(rng));
        for _ in 0..rng.below(4) {
            let name = random_name(rng);
            let value = random_value(rng);
            element.set_attribute(name, value);
        }
        if depth < 4 {
            for _ in 0..rng.below(4) {
                element.append_child(random_element(rng, depth + 1));
            }
        }
        element
    }

    #[test]
    fn generated_trees_round_trip_through_writer_and_parser() {
        let mut rng = Rng::new(0x5EED_0001);
        for _ in 0..200 {
            let tree = random_element(&mut rng, 0);
            let text = tree.to_string();
            let parsed = parse(&text).unwrap_or_else(|| panic!("generated XML did not parse: {text:?}"));
            assert_eq!(parsed, tree, "{text:?}");
            // writing the parsed tree again gives the same bytes (the writer is stable)
            assert_eq!(parsed.to_string(), text);
        }
    }

    #[test]
    fn arbitrary_input_never_panics_and_always_reparses() {
        const PIECES: &[&str] = &[
            "<", ">", "/", "A", "b", " ", "\n", "=", "\"", "'", "&", "amp;", "#65;", "<!--", "-->",
            "<![CDATA[", "]]>", "<?", "?>", "é", "😀", "1",
        ];
        let mut rng = Rng::new(0x5EED_0002);
        for _ in 0..300 {
            let text: String = (0..rng.below(24)).map(|_| *rng.pick(PIECES)).collect();
            if let Some(tree) = parse(&text) {
                assert_eq!(parse(&tree.to_string()), Some(tree), "{text:?}");
            }
        }
    }
}
