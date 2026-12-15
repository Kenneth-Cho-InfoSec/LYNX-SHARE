//! Pure SFZ text parser and note-name helper, ported from `core/Sfz.{h,cpp}` (`parse`, `noteNumber`,
//! `Parsed`, `ParsedRegion`). Audio decoding and the SoundFont conversion (`loadText` / `loadFile`)
//! are in [`crate::sfzload`].

use std::collections::BTreeMap;

/// One region after header inheritance (`global -> master -> group -> region`): its opcodes,
/// where the last value wins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedRegion {
    pub opcodes: BTreeMap<String, String>,
}

impl ParsedRegion {
    pub fn get(&self, name: &str, fallback: &str) -> String {
        self.opcodes
            .get(name)
            .cloned()
            .unwrap_or_else(|| fallback.to_string())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub regions: Vec<ParsedRegion>,
    pub control: BTreeMap<String, String>,
    pub unknown_headers: i32,
}

fn lower_ascii(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_uppercase() {
                (b - b'A' + b'a') as char
            } else {
                b as char
            }
        })
        .collect()
}

fn trim_ws(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n')
}

fn is_name_char(c: u8) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_' || c == b'$'
}

fn parse_leading_int(s: &str) -> Option<i32> {
    let s = trim_ws(s);
    if s.is_empty() {
        return None;
    }
    let bytes = s.as_bytes();
    let mut i = 0usize;
    if bytes[0] == b'-' || bytes[0] == b'+' {
        i = 1;
    }
    let start_digits = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start_digits {
        return None;
    }
    s[..i].parse::<i32>().ok()
}

/// `"c4" -> 60`, `"c#4"` / `"db4" -> 61`, `"60" -> 60`; `-1` when unreadable.
pub fn note_number(text_in: &str) -> i32 {
    let text = lower_ascii(trim_ws(text_in));
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return -1;
    }
    if bytes[0].is_ascii_digit() || bytes[0] == b'-' {
        return parse_leading_int(&text).unwrap_or(-1);
    }
    const BASE: [i32; 7] = [9, 11, 0, 2, 4, 5, 7]; // a b c d e f g
    if bytes[0] < b'a' || bytes[0] > b'g' {
        return -1;
    }
    let mut n = BASE[(bytes[0] - b'a') as usize];
    let mut i = 1usize;
    if i < bytes.len() && bytes[i] == b'#' {
        n += 1;
        i += 1;
    } else if i + 1 < bytes.len()
        && bytes[i] == b'b'
        && (bytes[i + 1] == b'-' || bytes[i + 1].is_ascii_digit())
    {
        n -= 1;
        i += 1;
    }
    if i >= bytes.len() {
        return -1;
    }
    let Some(octave) = parse_leading_int(&text[i..]) else {
        return -1;
    };
    n + (octave + 1) * 12 // c4 = 60
}

fn preprocess(
    text: &str,
    read_include: Option<&dyn Fn(&str) -> Option<String>>,
    defines: &mut Vec<(String, String)>,
    depth: i32,
) -> String {
    let bytes = text.as_bytes();
    let mut no_comments = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            no_comments.push('\n');
            if i < bytes.len() && bytes[i] == b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    no_comments.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            no_comments.push(' ');
            continue;
        }
        let ch = text[i..].chars().next().unwrap();
        no_comments.push(ch);
        i += ch.len_utf8();
    }

    let mut out = String::new();
    for raw_line in no_comments.lines() {
        let mut line = raw_line.to_string();
        if line.contains('$') {
            for (name, value) in defines.iter() {
                let mut at = 0usize;
                while let Some(pos) = line[at..].find(name.as_str()) {
                    let start = at + pos;
                    line.replace_range(start..start + name.len(), value);
                    at = start + value.len();
                }
            }
        }
        let t = trim_ws(&line);
        if let Some(rest) = t.strip_prefix("#define") {
            let rest = rest.trim_start();
            let mut split_idx = rest.len();
            for (idx, ch) in rest.char_indices() {
                if ch.is_whitespace() {
                    split_idx = idx;
                    break;
                }
            }
            let name = &rest[..split_idx];
            let value = trim_ws(&rest[split_idx..]).to_string();
            if name.starts_with('$') {
                defines.retain(|(k, _)| k != name);
                defines.push((name.to_string(), value));
                defines.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
            }
            continue;
        }
        if t.starts_with("#include") {
            if let (Some(q1), Some(q2)) = (t.find('"'), t.rfind('"')) {
                if q2 > q1 && depth < 16 {
                    if let Some(reader) = read_include {
                        if let Some(included) = reader(&t[q1 + 1..q2]) {
                            out.push_str(&preprocess(&included, read_include, defines, depth + 1));
                            out.push('\n');
                        }
                    }
                }
            }
            continue;
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Parses SFZ text. `read_include` returns the text of an `#include`'d file, or `None`.
pub fn parse(text: &str, read_include: Option<&dyn Fn(&str) -> Option<String>>) -> Parsed {
    let mut defines = Vec::new();
    let source = preprocess(text, read_include, &mut defines, 0);

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Header {
        None,
        Control,
        Global,
        Master,
        Group,
        Region,
        Other,
    }

    let mut out = Parsed::default();
    let mut header = Header::None;
    let mut global: BTreeMap<String, String> = BTreeMap::new();
    let mut master: BTreeMap<String, String> = BTreeMap::new();
    let mut group: BTreeMap<String, String> = BTreeMap::new();
    let mut region: BTreeMap<String, String> = BTreeMap::new();
    let mut in_region = false;

    let close_region = |in_region: &mut bool,
                        out: &mut Parsed,
                        global: &BTreeMap<String, String>,
                        master: &BTreeMap<String, String>,
                        group: &BTreeMap<String, String>,
                        region: &mut BTreeMap<String, String>| {
        if !*in_region {
            return;
        }
        let mut r = ParsedRegion {
            opcodes: global.clone(),
        };
        for (k, v) in master {
            r.opcodes.insert(k.clone(), v.clone());
        }
        for (k, v) in group {
            r.opcodes.insert(k.clone(), v.clone());
        }
        for (k, v) in region.iter() {
            r.opcodes.insert(k.clone(), v.clone());
        }
        for c in ["default_path", "note_offset", "octave_offset"] {
            if let Some(val) = out.control.get(c) {
                r.opcodes.insert(format!("__{c}"), val.clone());
            }
        }
        out.regions.push(r);
        region.clear();
        *in_region = false;
    };

    for line in source.lines() {
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let c = bytes[i];
            if c == b' ' || c == b'\t' || c == b'\r' {
                i += 1;
                continue;
            }
            if c == b'<' {
                let Some(rel_close) = line[i..].find('>') else {
                    break;
                };
                let close = i + rel_close;
                let name = lower_ascii(&line[i + 1..close]);
                close_region(&mut in_region, &mut out, &global, &master, &group, &mut region);
                match name.as_str() {
                    "region" => {
                        header = Header::Region;
                        in_region = true;
                    }
                    "group" => {
                        header = Header::Group;
                        group.clear();
                    }
                    "master" => {
                        header = Header::Master;
                        master.clear();
                        group.clear();
                    }
                    "global" => {
                        header = Header::Global;
                        global.clear();
                        master.clear();
                        group.clear();
                    }
                    "control" => {
                        header = Header::Control;
                    }
                    _ => {
                        header = Header::Other;
                        out.unknown_headers += 1;
                    }
                }
                i = close + 1;
                continue;
            }
            let Some(rel_eq) = line[i..].find('=') else {
                break;
            };
            let eq = i + rel_eq;
            let key = lower_ascii(trim_ws(&line[i..eq]));
            let mut end = eq + 1;
            let mut value_end = bytes.len();
            while end < bytes.len() {
                if bytes[end] == b'<' {
                    value_end = end;
                    break;
                }
                if bytes[end] == b' ' || bytes[end] == b'\t' {
                    let mut j = end;
                    while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                        j += 1;
                    }
                    let mut k = j;
                    while k < bytes.len() && is_name_char(bytes[k]) {
                        k += 1;
                    }
                    if k > j && k < bytes.len() && bytes[k] == b'=' {
                        value_end = end;
                        break;
                    }
                    end = j;
                    continue;
                }
                end += 1;
            }
            if !key.is_empty() {
                let value = trim_ws(&line[eq + 1..value_end]).to_string();
                match header {
                    Header::Control => {
                        out.control.insert(key, value);
                    }
                    Header::Global | Header::None => {
                        global.insert(key, value);
                    }
                    Header::Master => {
                        master.insert(key, value);
                    }
                    Header::Group => {
                        group.insert(key, value);
                    }
                    Header::Region => {
                        region.insert(key, value);
                    }
                    Header::Other => {}
                }
            }
            i = value_end;
        }
    }
    close_region(&mut in_region, &mut out, &global, &master, &group, &mut region);
    out
}

/// `isSfzPath`: more than four bytes and the last four, lower-cased, are `.sfz`.
pub fn is_sfz_path(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() > 4 && b[b.len() - 4..].eq_ignore_ascii_case(b".sfz")
}

/// What the preset browser and the Browser need without reading a sample (`sf::FontInfo`): valid when a region
/// names a sample; one preset (bank 0, program 0) named after the file. `presets` holds `(name, bank, program)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanInfo {
    pub valid: bool,
    pub name: String,
    pub presets: Vec<(String, i32, i32)>,
}

/// `scanFile` on text already read: valid when any region names a sample.
pub fn scan_text(text: &str, name: &str, read_include: Option<&dyn Fn(&str) -> Option<String>>) -> ScanInfo {
    let parsed = parse(text, read_include);
    let mut info = ScanInfo::default();
    if parsed.regions.iter().any(|r| !r.get("sample", "").is_empty()) {
        info.valid = true;
        info.name = name.to_string();
        info.presets.push((info.name.clone(), 0, 0));
    }
    info
}

fn parent_path(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(i) => &path[..i],
        None => "",
    }
}

fn stem_of(path: &str) -> String {
    let file = match path.rfind(['/', '\\']) {
        Some(i) => &path[i + 1..],
        None => path,
    };
    // std::filesystem::path::stem: the filename without its last extension
    match file.rfind('.') {
        Some(0) | None => file.to_string(),
        Some(i) => file[..i].to_string(),
    }
}

/// `scanFile`: read the file through `read_text` (the host's reader, `None` = unreadable); `#include`s are read
/// from the file's folder with `\\` turned to `/`, as the C++ does. An unreadable file scans invalid.
pub fn scan_file(path: &str, read_text: &dyn Fn(&str) -> Option<String>) -> ScanInfo {
    let Some(text) = read_text(path) else { return ScanInfo::default() };
    let folder = parent_path(path).to_string();
    let read_include = |file: &str| -> Option<String> {
        let p = file.replace('\\', "/");
        let full = if folder.is_empty() { p } else { format!("{folder}/{p}") };
        read_text(&full)
    };
    scan_text(&text, &stem_of(path), Some(&read_include))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_number_parses_names_and_numbers() {
        assert_eq!(note_number("60"), 60);
        assert_eq!(note_number("c4"), 60);
        assert_eq!(note_number("C#4"), 61);
        assert_eq!(note_number("db4"), 61);
        assert_eq!(note_number("c3"), 48);
        assert_eq!(note_number("b3"), 59);
        assert_eq!(note_number("bb3"), 58);
        assert_eq!(note_number("c-1"), 0);
        assert_eq!(note_number(""), -1);
        assert_eq!(note_number("x4"), -1);
    }

    #[test]
    fn parse_inherits_headers_and_expands_defines_and_includes() {
        let inc = |p: &str| -> Option<String> {
            if p == "inc.sfz" {
                Some("<region> sample=from inc.wav key=c4".to_string())
            } else {
                None
            }
        };
        let sfz = concat!(
            "// line comment\n",
            "#define $VEL 99\n",
            "<control> default_path=samples/\n",
            "<global> amp_veltrack=100 /* block\ncomment */\n",
            "<group> lovel=1 hivel=$VEL\n",
            "<region> sample=my kick.wav key=36\n",
            "#include \"inc.sfz\"\n",
            "<custom> foo=bar\n",
        );
        let parsed = parse(sfz, Some(&inc));
        assert_eq!(parsed.unknown_headers, 1);
        assert_eq!(parsed.regions.len(), 2);
        assert_eq!(parsed.regions[0].get("sample", ""), "my kick.wav");
        assert_eq!(parsed.regions[0].get("hivel", ""), "99");
        assert_eq!(parsed.regions[0].get("__default_path", ""), "samples/");
        assert_eq!(parsed.regions[1].get("sample", ""), "from inc.wav");
        assert_eq!(parsed.regions[1].get("key", ""), "c4");
    }

    #[test]
    fn note_number_edge_cases_follow_the_cpp() {
        // toInt reads the leading integer and ignores the rest.
        assert_eq!(note_number(" 60abc"), 60);
        assert_eq!(note_number("60 61"), 60);
        assert_eq!(note_number("c4x"), 60);
        // '+' is not a numeric start in the C++ (only a digit or '-').
        assert_eq!(note_number("+60"), -1);
        // a letter needs an octave, and only a-g are notes.
        assert_eq!(note_number("c"), -1);
        assert_eq!(note_number("b"), -1);
        assert_eq!(note_number("h4"), -1);
        // a flat needs a following '-' or digit, and shifts the note down.
        assert_eq!(note_number("cb4"), 59);
        assert_eq!(note_number("ab4"), 68);
        assert_eq!(note_number("db-1"), 1);
        assert_eq!(note_number("  C#4 "), 61);
        assert_eq!(note_number("x4"), -1);
    }

    #[test]
    fn globals_masters_groups_and_regions_merge_in_order() {
        // opcodes before any header are global ...
        let parsed = parse("amp=1\n<region> r=1\n", None);
        assert_eq!(parsed.regions[0].get("amp", ""), "1");
        // ... and a later <global> clears them.
        let parsed = parse(concat!(
            "amp=1\n",
            "<global> g=1 shared=g\n",
            "<master> m=1 shared=m\n",
            "<group> gr=1 shared=gr\n",
            "<region> r=1 shared=r\n",
            "<region> second=1\n",
        ), None);
        assert_eq!(parsed.regions.len(), 2);
        let r0 = &parsed.regions[0];
        assert_eq!(r0.get("amp", ""), "");
        for (k, v) in [("g", "1"), ("m", "1"), ("gr", "1"), ("r", "1"), ("shared", "r")] {
            assert_eq!(r0.get(k, ""), v, "{k}");
        }
        // a group stays in force for later regions; the region map is cleared per region
        let r1 = &parsed.regions[1];
        for (k, v) in [("g", "1"), ("m", "1"), ("gr", "1"), ("shared", "gr"), ("second", "1")] {
            assert_eq!(r1.get(k, ""), v, "{k}");
        }
        assert_eq!(r1.get("r", ""), "");
    }

    #[test]
    fn values_keep_spaces_until_the_next_opcode_or_header() {
        let parsed = parse("<region> sample=my kick.wav key=36 <group> gx=1\n", None);
        assert_eq!(parsed.regions.len(), 1);
        assert_eq!(parsed.regions[0].get("sample", ""), "my kick.wav");
        assert_eq!(parsed.regions[0].get("key", ""), "36");
        // the inline header ends the region and starts the group
        assert_eq!(parsed.regions[0].get("gx", ""), "");
        // keys are lowercased, both sides trimmed; a value keeps "  =x" (no name before '=')
        let parsed = parse("<REGION> KEY = 60  =x pan=-1\n", None);
        assert_eq!(parsed.regions[0].get("key", ""), "60  =x");
        assert_eq!(parsed.regions[0].get("pan", ""), "-1");
        // an opcode with an empty key is skipped
        let parsed = parse("<region> =x pan=-1\n", None);
        assert_eq!(parsed.regions[0].get("pan", ""), "-1");
        assert_eq!(parsed.regions[0].opcodes.len(), 1);
    }

    #[test]
    fn control_copies_only_the_three_region_keys() {
        let parsed = parse(concat!(
            "<control> default_path=s/ note_offset=2 octave_offset=-1 other=9\n",
            "<region> key=60\n",
        ), None);
        assert_eq!(parsed.control.get("other").map(String::as_str), Some("9"));
        let r = &parsed.regions[0];
        assert_eq!(r.get("__default_path", ""), "s/");
        assert_eq!(r.get("__note_offset", ""), "2");
        assert_eq!(r.get("__octave_offset", ""), "-1");
        assert_eq!(r.get("__other", ""), "");
    }

    #[test]
    fn comments_defines_and_includes_expand_like_the_cpp() {
        let read = |p: &str| -> Option<String> {
            match p {
                "i.sfz" => Some("<region> sample=inc.wav key=$INC\n".to_string()),
                _ => None,
            }
        };
        let parsed = parse(concat!(
            "#define $AB 12\n",
            "#define $A 3\n",
            "#define $INC c4\n",
            "<region> key=$AB // $A after a line comment\n",
            "pan=$A /* block\ncomment */ tune=$A\n",
            "#include \"i.sfz\"\n",
            "#include \"missing.sfz\"\n",
            "#include no-quotes.sfz\n",
        ), Some(&read));
        // $AB expands before $A (longest name first); the comment is gone.
        assert_eq!(parsed.regions[0].get("key", ""), "12");
        // the block comment keeps its newline, so the next line still parses.
        assert_eq!(parsed.regions[0].get("pan", ""), "3");
        assert_eq!(parsed.regions[0].get("tune", ""), "3");
        // the include reuses the defines, and its <region> closes the first one.
        assert_eq!(parsed.regions[1].get("sample", ""), "inc.wav");
        assert_eq!(parsed.regions[1].get("key", ""), "c4");
        assert_eq!(parsed.regions.len(), 2);
    }

    #[test]
    fn headers_reset_their_children_and_unknown_headers_count() {
        let parsed = parse(concat!(
            "<foo> a=1\n",
            "<region> b=2\n",
            "<GLOBAL> c=3\n",
            "<group> d=4\n",
            "<master> e=5\n",
            "<region> f=6\n",
        ), None);
        assert_eq!(parsed.unknown_headers, 1);
        assert_eq!(parsed.regions.len(), 2);
        // opcodes under an unknown header are dropped
        assert_eq!(parsed.regions[0].get("a", ""), "");
        assert_eq!(parsed.regions[0].get("b", ""), "2");
        // <master> clears the group, <global> cleared the earlier maps
        let r = &parsed.regions[1];
        assert_eq!(r.get("c", ""), "3");
        assert_eq!(r.get("e", ""), "5");
        assert_eq!(r.get("f", ""), "6");
        assert_eq!(r.get("d", ""), "");
    }

    // Sfz.cpp isSfzPath / scanFile
    #[test]
    fn is_sfz_path_edges() {
        assert!(is_sfz_path("kit.sfz"));
        assert!(is_sfz_path("/dir/Kit.SFZ"));
        assert!(is_sfz_path("a.sfz")); // five bytes: more than four
        assert!(!is_sfz_path(".sfz")); // exactly four: the C++ wants size() > 4
        assert!(!is_sfz_path("sfz"));
        assert!(!is_sfz_path("kit.sfz "));
        assert!(!is_sfz_path("kit.sf2"));
        assert!(!is_sfz_path(""));
    }

    #[test]
    fn scan_text_valid_when_a_region_names_a_sample() {
        let info = scan_text("<region> sample=kick.wav key=36", "Kit", None);
        assert!(info.valid);
        assert_eq!(info.name, "Kit");
        assert_eq!(info.presets, vec![("Kit".to_string(), 0, 0)]);
        // a sample inherited from <global> counts; no region at all does not
        let info = scan_text("<global> sample=kick.wav\n<region> key=36", "Kit", None);
        assert!(info.valid);
        let info = scan_text("<region> key=36", "Kit", None);
        assert!(!info.valid && info.name.is_empty() && info.presets.is_empty());
        let info = scan_text("", "Kit", None);
        assert!(!info.valid);
    }

    #[test]
    fn scan_file_reads_the_file_and_its_includes_from_its_folder() {
        let files = |p: &str| match p {
            "/kit/main.sfz" => Some("#include \"sub\\part.sfz\"".to_string()),
            "/kit/sub/part.sfz" => Some("<region> sample=kick.wav".to_string()),
            _ => None,
        };
        let info = scan_file("/kit/main.sfz", &files);
        assert!(info.valid);
        assert_eq!(info.name, "main");
        assert_eq!(info.presets, vec![("main".to_string(), 0, 0)]);
        // unreadable file: invalid, no name, no presets
        let info = scan_file("/kit/missing.sfz", &files);
        assert!(!info.valid && info.name.is_empty() && info.presets.is_empty());
        // a stem with several dots keeps all but the last extension; a bare filename has no folder
        let bare = |p: &str| (p == "my.kit.sfz").then(|| "<region> sample=x.wav".to_string());
        let info = scan_file("my.kit.sfz", &bare);
        assert!(info.valid && info.name == "my.kit");
    }
}
