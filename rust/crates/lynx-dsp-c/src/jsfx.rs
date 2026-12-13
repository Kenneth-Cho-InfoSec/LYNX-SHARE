//! Port of `src/core/Jsfx.{h,cpp}`: JSFX identity, file policy helpers and saved state.
//!
//! A script's id is its path relative to a JSFX root (case-folded), the plugin list's unique id is a
//! hash of that relative path plus the role (effect / generator), and a slot saves the relative id,
//! a source hash, its slider values and the script's `@serialize` data in a small tagged container.
//! The ysfx runtime and the bundled pack are not part of this crate.

/// A path with '/' separators, no "." / ".." parts and no trailing '/' (lexically).
pub fn normalise(path: &str) -> String {
    let s = path.replace('\\', "/");
    let bytes = s.as_bytes();
    let mut prefix = String::new();
    let mut at = 0usize;
    if bytes.len() >= 2 && bytes[0] == b'/' && bytes[1] == b'/' {
        prefix = "//".to_string();
        at = 2;
    } else if bytes.len() >= 2 && bytes[1] == b':' {
        prefix = s[..2].to_string();
        at = 2;
        if at < bytes.len() && bytes[at] == b'/' {
            prefix.push('/');
            at += 1;
        }
    } else if !bytes.is_empty() && bytes[0] == b'/' {
        prefix = "/".to_string();
        at = 1;
    }
    let mut parts: Vec<&str> = Vec::new();
    while at <= s.len() {
        let next = s[at..].find('/').map_or(s.len(), |i| i + at);
        let part = &s[at..next];
        if part == ".." {
            if let Some(last) = parts.last() {
                if *last != ".." {
                    parts.pop();
                } else if prefix.is_empty() {
                    parts.push(part); // a relative path that leaves its start: kept
                }
            } else if prefix.is_empty() {
                parts.push(part);
            }
        } else if !part.is_empty() && part != "." {
            parts.push(part);
        }
        at = next + 1;
    }
    let mut out = prefix;
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push('/');
        }
        out.push_str(p);
    }
    out
}

fn fold(c: u8) -> u8 {
    if c.is_ascii_uppercase() {
        c - b'A' + b'a'
    } else {
        c
    }
}

fn same_text(a: &[u8], b: &[u8], case_insensitive: bool) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).all(|(x, y)| if case_insensitive { fold(*x) == fold(*y) } else { x == y })
}

fn lower_word(s: &str) -> String {
    s.bytes().map(|c| fold(c) as char).collect()
}

/// `path` lies inside `root` (or is it). Both are normalised first.
pub fn is_inside(path: &str, root: &str, case_insensitive: bool) -> bool {
    let p = normalise(path);
    let r = normalise(root);
    if r.is_empty() || p.len() < r.len() {
        return false;
    }
    if !same_text(&p.as_bytes()[..r.len()], r.as_bytes(), case_insensitive) {
        return false;
    }
    p.len() == r.len() || r.as_bytes().last() == Some(&b'/') || p.as_bytes()[r.len()] == b'/'
}

/// The root that holds `path` (the deepest one when roots nest) and the path relative to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Located {
    pub root: i32,
    pub relative: String,
}

pub fn locate(path: &str, roots: &[String], case_insensitive: bool) -> Located {
    let mut best = Located { root: -1, relative: String::new() };
    let mut best_length = 0usize;
    let p = normalise(path);
    for (i, root) in roots.iter().enumerate() {
        let r = normalise(root);
        if r.is_empty() || !is_inside(&p, &r, case_insensitive) || p.len() == r.len() {
            continue;
        }
        if best.root < 0 || r.len() > best_length {
            best.root = i as i32;
            best_length = r.len();
            best.relative = p[if r.ends_with('/') { r.len() } else { r.len() + 1 }..].to_string();
        }
    }
    best
}

/// The plugin list's unique id of a script: FNV-1a of its role and folded relative path.
pub fn unique_id_of(relative: &str, instrument: bool) -> i32 {
    let mut h: u32 = 2166136261;
    let mut add = |c: u8| {
        h ^= c as u32;
        h = h.wrapping_mul(16777619);
    };
    for c in (if instrument { "generator:" } else { "effect:" }).bytes() {
        add(c);
    }
    for c in normalise(relative).bytes() {
        add(fold(c));
    }
    h as i32
}

/// A hash of a script's source bytes (FNV-1a 64).
pub fn source_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 14695981039346656037;
    for c in bytes {
        h ^= *c as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

/// The first bytes of an extensionless file read as a JSFX header: a "desc:" line among its first lines.
pub fn looks_like_jsfx(head: &str) -> bool {
    let b = head.as_bytes();
    let mut at = 0usize;
    for _line in 0..64 {
        if at >= b.len() {
            break;
        }
        let end = b[at..].iter().position(|c| *c == b'\n').map_or(b.len(), |i| i + at);
        let mut text = &b[at..end];
        while let Some(first) = text.first() {
            if matches!(first, b' ' | b'\t' | 0xEF | 0xBB | 0xBF) {
                text = &text[1..];
            } else {
                break;
            }
        }
        if text.len() >= 5 && same_text(&text[..5], b"desc:", true) {
            return true;
        }
        // only blank lines, comments and other header lines (key:value) may come before desc:
        if !text.is_empty() && text[0] != b'/' && text[0] != b'\r' && !text.contains(&b':') {
            return false;
        }
        if !text.is_empty() && text[0] == b'@' {
            return false;
        }
        at = end + 1;
    }
    false
}

/// A script is listed as a generator when it has no audio input, or its tags / folder say it is one.
pub fn list_as_generator(audio_inputs: i32, tags: &[String], relative: &str) -> bool {
    if audio_inputs == 0 {
        return true;
    }
    for t in tags {
        let tag = lower_word(t);
        if matches!(tag.as_str(), "instrument" | "synth" | "synthesizer" | "generator" | "midi") {
            return true;
        }
    }
    let rel = lower_word(&normalise(relative));
    let Some(slash) = rel.find('/') else {
        return false;
    };
    let folder = &rel[..slash];
    matches!(folder, "midi" | "synthesis" | "synth" | "instruments" | "generator")
}

/// ... and as an effect unless it has no audio output at all and no input either (a pure generator).
pub fn list_as_effect(audio_inputs: i32, audio_outputs: i32) -> bool {
    audio_inputs > 0 || audio_outputs == 0
}

/// What a JSFX slot saves (base64 of these bytes in the project).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedState {
    pub relative: String,
    pub source: u64,
    pub sliders: Vec<(u32, f64)>,
    pub serialized: Vec<u8>,
}

const MAGIC: [u8; 4] = *b"LJSX";
const STATE_VERSION: u32 = 1;

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn encode_state(state: &SavedState) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    put_u32(&mut out, STATE_VERSION);
    put_u32(&mut out, state.relative.len() as u32);
    out.extend_from_slice(state.relative.as_bytes());
    put_u64(&mut out, state.source);
    put_u32(&mut out, state.sliders.len() as u32);
    for (index, value) in &state.sliders {
        put_u32(&mut out, *index);
        put_u64(&mut out, value.to_bits());
    }
    put_u32(&mut out, state.serialized.len() as u32);
    out.extend_from_slice(&state.serialized);
    out
}

struct Reader<'a> {
    p: &'a [u8],
}

impl<'a> Reader<'a> {
    fn u32(&mut self) -> Option<u32> {
        if self.p.len() < 4 {
            return None;
        }
        let v = u32::from_le_bytes(self.p[..4].try_into().unwrap());
        self.p = &self.p[4..];
        Some(v)
    }
    fn u64(&mut self) -> Option<u64> {
        if self.p.len() < 8 {
            return None;
        }
        let v = u64::from_le_bytes(self.p[..8].try_into().unwrap());
        self.p = &self.p[8..];
        Some(v)
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.p.len() < n {
            return None;
        }
        let v = &self.p[..n];
        self.p = &self.p[n..];
        Some(v)
    }
}

/// False: not a LYNX JSFX state (or a damaged one); `state` is then left as it was.
pub fn decode_state(data: &[u8], state: &mut SavedState) -> bool {
    if data.len() < 8 || data[..4] != MAGIC {
        return false;
    }
    let mut r = Reader { p: &data[4..] };
    let Some(version) = r.u32() else { return false };
    if version < 1 {
        return false;
    }
    let Some(length) = r.u32() else { return false };
    let Some(relative) = r.bytes(length as usize) else { return false };
    let Ok(relative) = std::str::from_utf8(relative) else { return false };
    let Some(source) = r.u64() else { return false };
    let Some(count) = r.u32() else { return false };
    if count as usize > r.p.len() / 12 {
        return false;
    }
    let mut sliders = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let Some(index) = r.u32() else { return false };
        let Some(bits) = r.u64() else { return false };
        sliders.push((index, f64::from_bits(bits)));
    }
    let Some(length) = r.u32() else { return false };
    let Some(serialized) = r.bytes(length as usize) else { return false };
    // (a later version may add fields after these: they are skipped)
    *state = SavedState {
        relative: relative.to_string(),
        source,
        sliders,
        serialized: serialized.to_vec(),
    };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Jsfx190pjTests.inc: jsfx190pj_paths_and_ids
    #[test]
    fn paths_and_ids() {
        assert_eq!(normalise("C:\\Users\\me\\JSFX\\..\\JSFX\\a.jsfx"), "C:/Users/me/JSFX/a.jsfx");
        assert_eq!(normalise("/home/me//JSFX/./Utility/"), "/home/me/JSFX/Utility");
        assert_eq!(normalise("//server/share/x"), "//server/share/x");
        assert!(is_inside("/home/me/JSFX/Utility/v.jsfx", "/home/me/JSFX", false));
        assert!(!is_inside("/home/me/JSFXother/v.jsfx", "/home/me/JSFX", false));
        assert!(!is_inside("/home/me/JSFX/../secret.txt", "/home/me/JSFX", false)); // the ".." is resolved first
        assert!(is_inside("c:/users/ME/jsfx/a.jsfx", "C:\\Users\\me\\JSFX", true));
        assert!(!is_inside("c:/users/ME/jsfx/a.jsfx", "C:\\Users\\me\\JSFX", false));
        let roots: Vec<String> = [
            "/home/me/Documents/LYNX/JSFX",
            "/home/me/.config/LYNX/JSFX pack",
            "/home/me/.config/REAPER/Effects",
            "/home/me/.config/REAPER/Effects/Saike",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut at = locate("/home/me/.config/LYNX/JSFX pack/chokehold/Clipper/soft_clipper.jsfx", &roots, false);
        assert_eq!(at.root, 1);
        assert_eq!(at.relative, "chokehold/Clipper/soft_clipper.jsfx");
        at = locate("/home/me/.config/REAPER/Effects/Saike/Tight_Compressor.jsfx", &roots, false); // the deepest root
        assert_eq!(at.root, 3);
        assert_eq!(at.relative, "Tight_Compressor.jsfx");
        assert_eq!(locate("/tmp/x.jsfx", &roots, false).root, -1);
        assert_eq!(unique_id_of("Utility/volume.jsfx", false), unique_id_of("utility\\VOLUME.jsfx", false));
        assert_ne!(unique_id_of("Utility/volume.jsfx", false), unique_id_of("Utility/volume.jsfx", true));
        assert_ne!(unique_id_of("Utility/volume.jsfx", false), unique_id_of("Utility/volume2.jsfx", false));
        assert_ne!(source_hash(b"abc"), source_hash(b"abd"));
        assert_eq!(source_hash(b""), 14695981039346656037);
    }

    // tests/Jsfx190pjTests.inc: jsfx190pj_headers_and_roles
    #[test]
    fn headers_and_roles() {
        assert!(looks_like_jsfx("desc:Volume\nslider1:v=0<-12,12>Gain\n"));
        assert!(looks_like_jsfx("// This effect Copyright (C) 2004 and later Cockos Incorporated\n// License: LGPL\n\ndesc: 3-Band EQ\n"));
        assert!(looks_like_jsfx("\u{feff}desc:BOM first\n"));
        assert!(looks_like_jsfx("version: 1.0\nauthor: me\ndesc:Late desc\n"));
        assert!(!looks_like_jsfx("hello world\ndesc:not a header\n"));
        assert!(!looks_like_jsfx("@init\ndesc:\n"));
        assert!(!looks_like_jsfx(""));
        assert!(list_as_generator(0, &[], "x.jsfx"));
        assert!(list_as_generator(2, &["utility".into(), "synth".into()], "x.jsfx"));
        assert!(list_as_generator(2, &["MIDI".into()], "x.jsfx"));
        assert!(list_as_generator(2, &[], "midi/midi_transpose"));
        assert!(!list_as_generator(2, &["processing".into(), "gain".into()], "Utility/volume.jsfx"));
        assert!(list_as_effect(2, 2) && list_as_effect(0, 0) && !list_as_effect(0, 2));
    }

    // tests/Jsfx190pjTests.inc: jsfx190pj_saved_state
    #[test]
    fn saved_state() {
        let s = SavedState {
            relative: "chokehold/Clipper/soft_clipper.jsfx".into(),
            source: 0x0123456789abcdef,
            sliders: vec![(0, -3.5), (1, 12.0), (255, 1.0e-300)],
            serialized: vec![0x00, 0x01, 0x02, 0xff],
        };
        let bytes = encode_state(&s);
        let mut back = SavedState::default();
        assert!(decode_state(&bytes, &mut back));
        assert_eq!(back, s);
        // not ours / cut short: refused, the target left as it was
        let mut untouched = SavedState { relative: "keep".into(), ..Default::default() };
        assert!(!decode_state(b"VC2!xxxxxxxx", &mut untouched));
        assert_eq!(untouched.relative, "keep");
        for cut in 0..bytes.len() {
            assert!(!decode_state(&bytes[..cut], &mut untouched));
        }
        assert_eq!(untouched.relative, "keep");
        // a slider count that cannot fit is refused before anything is reserved
        let mut big = bytes.clone();
        let count_at = 4 + 4 + 4 + s.relative.len() + 8;
        big[count_at + 3] = 0x7f;
        assert!(!decode_state(&big, &mut untouched));
    }

    #[test]
    fn normalise_edges() {
        assert_eq!(normalise(""), "");
        assert_eq!(normalise("/"), "/");
        assert_eq!(normalise("C:"), "C:");
        assert_eq!(normalise("../x"), "../x");
        assert_eq!(normalise("a/../../x"), "../x");
        assert_eq!(normalise("/a/../.."), "/");
        assert!(!is_inside("/a/b", "", false));
        assert!(is_inside("/a/b", "/a", false));
        assert_eq!(locate("/a", &["/a".to_string()], false).root, -1); // equal to the root: not located
    }
}
