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
        self.get_string_attribute(name).trim().parse().unwrap_or(0)
    }

    pub fn get_bool_attribute(&self, name: &str, fallback: bool) -> bool {
        match self.attributes.get(name).map(|s| s.trim().to_ascii_lowercase()) {
            None => fallback,
            Some(text) => matches!(text.as_str(), "1" | "true" | "yes" | "on"),
        }
    }

    /// `String::getHexValue32`: the digits of a hex string, 0 when there are none.
    pub fn get_hex_attribute(&self, name: &str) -> u32 {
        hex_to_u64(&self.get_string_attribute(name)) as u32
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

fn hex_to_u64(text: &str) -> u64 {
    let digits: String = text.trim().chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    u64::from_str_radix(&digits, 16).unwrap_or(0)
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
    }

    #[test]
    fn bool_attributes_follow_juce() {
        let a = parse("<A one=\"1\" yes=\"true\" no=\"0\" off=\"false\"/>").unwrap();
        assert!(a.get_bool_attribute("one", false));
        assert!(a.get_bool_attribute("yes", false));
        assert!(!a.get_bool_attribute("no", true));
        assert!(!a.get_bool_attribute("off", true));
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
}
