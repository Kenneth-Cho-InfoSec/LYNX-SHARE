//! Port of src/core/XmlLite.cpp: a small read-only XML DOM for project files written by other programs.

use std::ops::Range;

#[derive(Clone, Default)]
struct Node {
    name: Range<usize>,
    first_attr: u32,
    attr_count: u32,
    first_child: u32,
    next_sibling: u32, // 0 = none (node 0 is the root, never a child)
    text_begin: u32,
    text_count: u32,
}

#[derive(Clone)]
struct Attribute {
    name: Range<usize>,
    raw_value: Range<usize>,
}

#[derive(Default)]
pub struct Document {
    buffer: String,
    nodes: Vec<Node>,
    attrs: Vec<Attribute>,
    texts: Vec<Range<usize>>,
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

fn is_name_char(c: u8) -> bool {
    !is_space(c) && !matches!(c, b'/' | b'>' | b'=' | b'<' | b'"' | b'\'' | 0)
}

fn append_utf8(out: &mut String, cp: u32) {
    if let Some(c) = char::from_u32(cp) {
        out.push(c);
    }
}

impl Document {
    pub fn parse(&mut self, text: String) -> Result<(), String> {
        self.buffer = text;
        self.nodes.clear();
        self.attrs.clear();
        self.texts.clear();

        let fail = |what: &str, at: usize| Err(format!("{what} at byte {at}"));

        let s = self.buffer.as_bytes().to_vec(); // a copy so the parser can mutate self while reading
        let n = s.len();
        let mut i = 0usize;
        if n >= 3 && s[0] == 0xEF && s[1] == 0xBB && s[2] == 0xBF {
            i = 3; // UTF-8 BOM
        }

        let mut stack: Vec<u32> = Vec::new();
        let mut last_child: Vec<u32> = Vec::new();
        // texts are collected per node while it is open, then appended contiguously when it closes
        let mut pending_text: Vec<Vec<Range<usize>>> = Vec::new();
        self.nodes.reserve(n / 40);

        while i < n {
            if s[i] != b'<' {
                let start = i;
                while i < n && s[i] != b'<' {
                    i += 1;
                }
                if !stack.is_empty() {
                    let run = start..i;
                    let blank = s[run.clone()].iter().all(|&c| is_space(c));
                    if !blank {
                        pending_text.last_mut().unwrap().push(run);
                    }
                }
                continue;
            }
            if s[i..].starts_with(b"<!--") {
                let end = find(&s, b"-->", i + 4);
                let Some(end) = end else { return fail("unterminated comment", i) };
                i = end + 3;
                continue;
            }
            if s[i..].starts_with(b"<![CDATA[") {
                let end = find(&s, b"]]>", i + 9);
                let Some(end) = end else { return fail("unterminated CDATA", i) };
                if !stack.is_empty() {
                    // (CDATA: decode is a no-op unless it holds '&')
                    pending_text.last_mut().unwrap().push(i + 9..end);
                }
                i = end + 3;
                continue;
            }
            if i + 1 < n && (s[i + 1] == b'?' || s[i + 1] == b'!') {
                let end = find(&s, b">", i);
                let Some(end) = end else { return fail("unterminated declaration", i) };
                i = end + 1;
                continue;
            }
            if i + 1 < n && s[i + 1] == b'/' {
                let mut j = i + 2;
                while j < n && is_name_char(s[j]) {
                    j += 1;
                }
                let name = i + 2..j;
                if stack.is_empty() {
                    return fail("mismatched closing tag", i);
                }
                let top = *stack.last().unwrap() as usize;
                if self.buffer[self.nodes[top].name.clone()] != self.buffer[name] {
                    return fail("mismatched closing tag", i);
                }
                let end = find(&s, b">", j);
                let Some(end) = end else { return fail("unterminated closing tag", i) };
                let top = *stack.last().unwrap() as usize;
                let text_begin = self.texts.len() as u32;
                let text_count = pending_text.last().unwrap().len() as u32;
                self.texts.extend(pending_text.last().unwrap().iter().cloned());
                self.nodes[top].text_begin = text_begin;
                self.nodes[top].text_count = text_count;
                pending_text.pop();
                stack.pop();
                last_child.pop();
                i = end + 1;
                continue;
            }

            // start tag
            let mut j = i + 1;
            while j < n && is_name_char(s[j]) {
                j += 1;
            }
            if j == i + 1 {
                return fail("empty element name", i);
            }
            if stack.is_empty() && !self.nodes.is_empty() {
                return fail("more than one root element", i);
            }
            let mut node = Node { name: i + 1..j, first_attr: self.attrs.len() as u32, ..Node::default() };
            let mut self_closing = false;
            loop {
                while j < n && is_space(s[j]) {
                    j += 1;
                }
                if j >= n {
                    return fail("unterminated tag", i);
                }
                if s[j] == b'/' && j + 1 < n && s[j + 1] == b'>' {
                    self_closing = true;
                    j += 2;
                    break;
                }
                if s[j] == b'>' {
                    j += 1;
                    break;
                }
                let an = j;
                while j < n && is_name_char(s[j]) {
                    j += 1;
                }
                let attr_name = an..j;
                while j < n && is_space(s[j]) {
                    j += 1;
                }
                if attr_name.is_empty() || j >= n || s[j] != b'=' {
                    return fail("bad attribute", j);
                }
                j += 1;
                while j < n && is_space(s[j]) {
                    j += 1;
                }
                if j >= n || (s[j] != b'"' && s[j] != b'\'') {
                    return fail("unquoted attribute", j);
                }
                let quote = s[j];
                j += 1;
                let vs = j;
                while j < n && s[j] != quote {
                    j += 1;
                }
                if j >= n {
                    return fail("unterminated attribute", vs);
                }
                self.attrs.push(Attribute { name: attr_name, raw_value: vs..j });
                j += 1;
            }
            node.attr_count = self.attrs.len() as u32 - node.first_attr;
            let index = self.nodes.len() as u32;
            self.nodes.push(node);
            if let Some(&last) = last_child.last() {
                if last == 0 {
                    let parent = *stack.last().unwrap() as usize;
                    self.nodes[parent].first_child = index;
                } else {
                    self.nodes[last as usize].next_sibling = index;
                }
                *last_child.last_mut().unwrap() = index;
            }
            if !self_closing {
                stack.push(index);
                last_child.push(0);
                pending_text.push(Vec::new());
            }
            i = j;
        }
        if !stack.is_empty() {
            return fail("unclosed element", n);
        }
        if self.nodes.is_empty() {
            return fail("no root element", 0);
        }
        Ok(())
    }

    pub fn root(&self) -> Option<Element<'_>> {
        if self.nodes.is_empty() {
            None
        } else {
            Some(Element { doc: self, node: 0 })
        }
    }

    pub fn decode(raw: &str) -> String {
        if !raw.contains('&') {
            return raw.to_string();
        }
        let bytes = raw.as_bytes();
        let mut out = String::with_capacity(raw.len());
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != b'&' {
                // copy one whole UTF-8 character
                let ch = raw[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
                continue;
            }
            let semi = raw[i..].find(';').map(|p| p + i);
            let Some(semi) = semi else {
                out.push('&');
                i += 1;
                continue;
            };
            if semi - i > 12 {
                out.push('&');
                i += 1;
                continue;
            }
            let ent = &raw[i + 1..semi];
            match ent {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                _ if ent.starts_with('#') => {
                    let hex = ent.len() > 1 && (ent.as_bytes()[1] == b'x' || ent.as_bytes()[1] == b'X');
                    let digits = &ent[if hex { 2 } else { 1 }..];
                    if let Ok(cp) = u32::from_str_radix(digits, if hex { 16 } else { 10 }) {
                        append_utf8(&mut out, cp);
                    }
                }
                _ => out.push_str(&raw[i..=semi]), // unknown entity: kept as written
            }
            i = semi + 1;
        }
        out
    }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > hay.len() {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

#[derive(Clone, Copy)]
pub struct Element<'a> {
    doc: &'a Document,
    node: usize,
}

impl<'a> Element<'a> {
    pub fn name(&self) -> &'a str {
        &self.doc.buffer[self.doc.nodes[self.node].name.clone()]
    }

    pub fn has_attr(&self, a: &str) -> bool {
        let nd = &self.doc.nodes[self.node];
        (0..nd.attr_count).any(|k| &self.doc.buffer[self.doc.attrs[(nd.first_attr + k) as usize].name.clone()] == a)
    }

    pub fn attr(&self, a: &str) -> String {
        let nd = &self.doc.nodes[self.node];
        for k in 0..nd.attr_count {
            let at = &self.doc.attrs[(nd.first_attr + k) as usize];
            if &self.doc.buffer[at.name.clone()] == a {
                return Document::decode(&self.doc.buffer[at.raw_value.clone()]);
            }
        }
        String::new()
    }

    pub fn attributes(&self) -> Vec<(String, String)> {
        let nd = &self.doc.nodes[self.node];
        (0..nd.attr_count)
            .map(|k| {
                let at = &self.doc.attrs[(nd.first_attr + k) as usize];
                (self.doc.buffer[at.name.clone()].to_string(), Document::decode(&self.doc.buffer[at.raw_value.clone()]))
            })
            .collect()
    }

    pub fn text(&self) -> String {
        let nd = &self.doc.nodes[self.node];
        let mut out = String::new();
        for k in 0..nd.text_count {
            out.push_str(&Document::decode(&self.doc.buffer[self.doc.texts[(nd.text_begin + k) as usize].clone()]));
        }
        out
    }

    pub fn child(&self, child_name: &str) -> Option<Element<'a>> {
        let mut k = self.doc.nodes[self.node].first_child;
        while k != 0 {
            if &self.doc.buffer[self.doc.nodes[k as usize].name.clone()] == child_name {
                return Some(Element { doc: self.doc, node: k as usize });
            }
            k = self.doc.nodes[k as usize].next_sibling;
        }
        None
    }

    pub fn path(&self, child_path: &str) -> Option<Element<'a>> {
        let mut e = Some(*self);
        let mut p = child_path;
        while let Some(cur) = e {
            if p.is_empty() {
                return Some(cur);
            }
            let (name, rest) = match p.find('/') {
                Some(slash) => (&p[..slash], &p[slash + 1..]),
                None => (p, ""),
            };
            e = cur.child(name);
            p = rest;
        }
        None
    }

    pub fn children(&self, child_name: &str) -> Vec<Element<'a>> {
        let mut out = Vec::new();
        let mut k = self.doc.nodes[self.node].first_child;
        while k != 0 {
            if child_name.is_empty() || &self.doc.buffer[self.doc.nodes[k as usize].name.clone()] == child_name {
                out.push(Element { doc: self.doc, node: k as usize });
            }
            k = self.doc.nodes[k as usize].next_sibling;
        }
        out
    }

    pub fn find(&self, descendant_name: &str) -> Option<Element<'a>> {
        let mut todo: Vec<u32> = Vec::new();
        let mut k = self.doc.nodes[self.node].first_child;
        while k != 0 {
            todo.push(k);
            k = self.doc.nodes[k as usize].next_sibling;
        }
        todo.reverse();
        while let Some(k) = todo.pop() {
            if &self.doc.buffer[self.doc.nodes[k as usize].name.clone()] == descendant_name {
                return Some(Element { doc: self.doc, node: k as usize });
            }
            let mut kids = Vec::new();
            let mut c = self.doc.nodes[k as usize].first_child;
            while c != 0 {
                kids.push(c);
                c = self.doc.nodes[c as usize].next_sibling;
            }
            todo.extend(kids.into_iter().rev());
        }
        None
    }

    pub fn value(&self, child_path: &str, fallback: &str) -> String {
        match self.path(child_path) {
            Some(e) if e.has_attr("Value") => e.attr("Value"),
            _ => fallback.to_string(),
        }
    }

    pub fn number(&self, child_path: &str, fallback: f64) -> f64 {
        match self.path(child_path) {
            Some(e) if e.has_attr("Value") => strtod_prefix(&e.attr("Value")).unwrap_or(fallback),
            _ => fallback,
        }
    }

    pub fn boolean(&self, child_path: &str, fallback: bool) -> bool {
        match self.path(child_path) {
            Some(e) if e.has_attr("Value") => {
                let v = e.attr("Value");
                v == "true" || v == "1"
            }
            _ => fallback,
        }
    }
}

// strtod semantics: parse the longest numeric prefix, ignoring leading whitespace.
fn strtod_prefix(s: &str) -> Option<f64> {
    let t = s.trim_start();
    for end in (1..=t.len()).rev() {
        if !t.is_char_boundary(end) {
            continue;
        }
        if let Ok(v) = t[..end].parse::<f64>() {
            return Some(v);
        }
    }
    None
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_reader() {
        let mut d = Document::default();
        d.parse(
            "<?xml version=\"1.0\"?><!-- c --><A x=\"1 &amp; 2\"><B Value=\"3.5\" /><B Value=\"no\"/><C>t&lt;x<![CDATA[<raw>]]></C><D><E Value=\"true\"/></D></A>".to_string(),
        )
        .unwrap();
        let a = d.root().unwrap();
        assert_eq!(a.name(), "A");
        assert_eq!(a.attr("x"), "1 & 2");
        assert_eq!(a.children("B").len(), 2);
        assert_eq!(a.number("B", 0.0), 3.5);
        assert_eq!(a.child("C").unwrap().text(), "t<x<raw>");
        assert!(a.boolean("D/E", false));
        assert_eq!(a.find("E").unwrap().name(), "E");
        assert!(a.path("D/Z").is_none());
        assert_eq!(a.value("Missing", "fb"), "fb");

        let mut d2 = Document::default();
        assert!(d2.parse("<A><B></A>".to_string()).is_err());
        assert!(d2.parse("<A></A><B/>".to_string()).is_err());
        assert_eq!(escape("a<\"&'>"), "a&lt;&quot;&amp;&apos;&gt;");
        assert_eq!(Document::decode("&#65;&#x42;&#233;"), "ABé");
    }

    #[test]
    fn bom_and_utf8_values() {
        let mut d = Document::default();
        d.parse("\u{feff}<Root name=\"Ação\">olá</Root>".to_string()).unwrap();
        let r = d.root().unwrap();
        assert_eq!(r.attr("name"), "Ação");
        assert_eq!(r.text(), "olá");
    }
}
