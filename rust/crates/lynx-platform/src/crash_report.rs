//! Port of `src/core/CrashReport.{h,cpp}` (round 159): crash / freeze reports — the user's consent, the
//! anonymiser, the report JSON (schema 1) and the GitHub issue URL. Collecting the system facts, the dialog and
//! the upload are `ui/CrashReporter.cpp` (host glue, not here). What leaves the computer is exactly
//! [`build_json`]'s text: no audio, no projects, no machine name, no address; user names in paths become
//! `<user>`, file names of projects / audio become `<file>.<extension>` unless the user ticks "include file names".
//!
//! The C++ works on bytes (`std::string_view`), so the anonymising here works on `Vec<u8>` too and
//! [`Anonymiser::apply_bytes`] takes the raw bytes.

/// How a report may be sent (Settings › General: Ask / Always send / Never).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Consent {
    /// default: the start-up dialog asks every time
    #[default]
    Ask,
    /// send without asking
    Always,
    /// never send, never ask (the plain "closed unexpectedly" notice only)
    Never,
}

/// "ask" / "always" / "never"; anything else = ask. Leading spaces and trailing spaces / CR / LF are trimmed.
pub fn parse_consent(text: &str) -> Consent {
    let text = text.trim_end_matches(['\n', '\r', ' ']).trim_start_matches(' ');
    match text {
        "always" => Consent::Always,
        "never" => Consent::Never,
        _ => Consent::Ask,
    }
}

/// The stored name of a consent.
pub fn consent_name(c: Consent) -> &'static str {
    match c {
        Consent::Always => "always",
        Consent::Never => "never",
        Consent::Ask => "ask",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    AskUser,
    SendSilently,
    DontSend,
}

/// What the start after an unclean end does. A report is never sent without consent: only `always` sends unasked.
pub fn action_for(c: Consent) -> Action {
    match c {
        Consent::Always => Action::SendSilently,
        Consent::Never => Action::DontSend,
        Consent::Ask => Action::AskUser,
    }
}

// --- anonymising -------------------------------------------------------------------------------------------------

fn lower_ascii(c: u8) -> u8 {
    if c >= b'A' && c <= b'Z' { c - b'A' + b'a' } else { c }
}

fn is_alnum_ascii(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

/// A byte of a word (letters, digits, any UTF-8 byte: accented names stay whole words).
fn is_word_byte(c: u8) -> bool {
    is_alnum_ascii(c) || c >= 0x80
}

fn is_separator(c: u8) -> bool {
    c == b'\\' || c == b'/'
}

/// Characters that end a path (or a file name) in a log line.
fn is_stop(c: u8) -> bool {
    matches!(c, b'\n' | b'\r' | b'\t' | b'"' | b'\'' | b'<' | b'>' | b'|' | b'(' | b')' | b'[' | b']' | b'=' | b'*' | b'?')
}

/// What ends a file name or a path walked backwards from its extension (file names have spaces, apostrophes, brackets).
fn is_path_stop(c: u8) -> bool {
    matches!(c, b'\n' | b'\r' | b'\t' | b'"' | b'|' | b'*' | b'?' | b'=')
}

/// Lower case of byte `i` of a UTF-8 text: ASCII, and Latin-1's capitals (À..Þ = C3 80..9E, without ×) as in "Área".
fn fold_at(t: &[u8], i: usize) -> u8 {
    let c = t[i];
    if c >= b'A' && c <= b'Z' {
        return c - b'A' + b'a';
    }
    if i > 0 && t[i - 1] == 0xC3 && (0x80..=0x9E).contains(&c) && c != 0x97 {
        return c + 0x20;
    }
    c
}

fn equals_no_case(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && (0..a.len()).all(|i| fold_at(a, i) == fold_at(b, i))
}

fn find_no_case(text: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || text.len() < needle.len() {
        return None;
    }
    (from..=text.len() - needle.len()).find(|&i| equals_no_case(&text[i..i + needle.len()], needle))
}

fn find_byte(text: &[u8], byte: u8, from: usize) -> Option<usize> {
    (from..text.len()).find(|&i| text[i] == byte)
}

/// Replaces every whole-word, case-insensitive (ASCII) occurrence of `word` by `with`.
fn replace_word(text: &mut Vec<u8>, word: &[u8], with: &[u8]) {
    if word.is_empty() {
        return;
    }
    let mut at = find_no_case(text, word, 0);
    while let Some(start) = at {
        let end = start + word.len();
        let before = start == 0 || !is_word_byte(text[start - 1]);
        let after = end >= text.len() || !is_word_byte(text[end]);
        if before && after {
            text.splice(start..end, with.iter().copied());
            at = find_no_case(text, word, start + with.len());
        } else {
            at = find_no_case(text, word, end);
        }
    }
}

/// The end of the path segment starting at `from`: the next separator when there is one before the line / path ends,
/// else the next white space (so "/home/name is …" in prose does not swallow the sentence).
fn segment_end(text: &[u8], from: usize) -> usize {
    for i in from..text.len() {
        if is_separator(text[i]) {
            return i;
        }
        if is_stop(text[i]) {
            break;
        }
    }
    let mut i = from;
    while i < text.len() && !is_separator(text[i]) && !is_stop(text[i]) && text[i] != b' ' && text[i] != b',' && text[i] != b';' {
        i += 1;
    }
    i
}

/// After `marker` (case-insensitive), the next segment -> `with` (unless it is one of `keep`).
fn replace_segment_after(text: &mut Vec<u8>, marker: &[u8], with: &[u8], keep: &[&[u8]]) {
    let mut at = match find_no_case(text, marker, 0) {
        Some(a) => a,
        None => return,
    };
    loop {
        let start = at + marker.len();
        let end = segment_end(text, start);
        let segment: Vec<u8> = text[start..end].to_vec();
        let mut kept = segment.is_empty() || segment == with;
        for k in keep {
            kept = kept || equals_no_case(&segment, k);
        }
        if !kept {
            text.splice(start..end, with.iter().copied());
            at = start + with.len();
        } else {
            at = start + segment.len();
        }
        match find_no_case(text, marker, at) {
            Some(a) => at = a,
            None => break,
        }
    }
}

/// Common folders that say nothing about the person (kept in the paths of hidden files).
fn is_common_folder(segment: &[u8]) -> bool {
    if segment.is_empty() || (segment.first() == Some(&b'<') && segment.last() == Some(&b'>')) {
        return true;
    }
    if segment.len() == 2 && segment[1] == b':' {
        return true; // a drive
    }
    const COMMON: &[&[u8]] = &[
        b"users",
        b"home",
        b"documents and settings",
        b"desktop",
        b"documents",
        b"my documents",
        b"music",
        b"my music",
        b"downloads",
        b"videos",
        b"pictures",
        b"onedrive",
        b"appdata",
        b"roaming",
        b"local",
        b"localLow",
        b"temp",
        b"tmp",
        b"library",
        b"application support",
        b"lynx",
        b"autosave",
        b"projects",
        b"samples",
        b"audio",
        b"recordings",
        b"recorded",
        b"image-line",
        b"data",
        b"patches",
        b"packs",
        b"program files",
        b"program files (x86)",
        b"common files",
        b"vst3",
        b"vstplugins",
        b"public",
        b"volumes",
        b"mnt",
        b"media",
        b"run",
        b"var",
        b"c",
        b"d",
        b"e",
        // pt-BR / es / fr / de desktop and documents folders (OneDrive shows the localised names)
        "área de trabalho".as_bytes(),
        b"documentos",
        "música".as_bytes(),
        "músicas".as_bytes(),
        b"imagens",
        "vídeos".as_bytes(),
        b"escritorio",
        "escritório".as_bytes(),
        b"bureau",
        b"musique",
        b"schreibtisch",
        b"dokumente",
        b"musik",
        "téléchargements".as_bytes(),
        b"descargas",
        b"projetos",
        b"proyectos",
    ];
    if COMMON.iter().any(|c| equals_no_case(segment, c)) {
        return true;
    }
    (segment.len() >= 9 && equals_no_case(&segment[..9], b"fl studio"))
        || (segment.len() >= 11 && equals_no_case(&segment[..11], b"onedrive - ")) // (its organisation is <org> already)
}

/// The known prefixes of LYNX's own session steps before a file name ("opening project NAME.flp").
const NAME_PREFIXES: &[&[u8]] = &[
    b"project ",
    b"opening ",
    b"loading ",
    b"saving ",
    b"file ",
    b"sample ",
    b"exporting ",
    b"export ",
    b"recording ",
];

/// The start of the path whose file name begins at `name_start` (just after a separator): a drive ("C:\"), a UNC share
/// ("\\"), "~/" or a "/" after white space; `None` when none (a relative path). Never before `bound`.
/// Returns the path's start and where its first folder segment starts.
fn path_root(s: &[u8], bound: usize, name_start: usize) -> Option<(usize, usize)> {
    let mut p = name_start;
    while p > bound {
        p -= 1;
        let c = s[p];
        if is_path_stop(c) {
            return None;
        }
        let start_here = p == bound || !is_alnum_ascii(s[p - 1]);
        if p + 2 < s.len() && is_alnum_ascii(c) && !c.is_ascii_digit() && s[p + 1] == b':' && is_separator(s[p + 2]) && start_here {
            return Some((p, p + 3));
        }
        if c == b'\\' && p + 1 < s.len() && s[p + 1] == b'\\' && (p == bound || s[p - 1] == b' ') {
            return Some((p, p + 2));
        }
        if c == b'~' && p + 1 < s.len() && s[p + 1] == b'/' && (p == bound || s[p - 1] == b' ') {
            return Some((p, p + 2));
        }
        if c == b'/' && (p == bound || s[p - 1] == b' ' || s[p - 1] == b':') {
            return Some((p, p + 1));
        }
    }
    None
}

fn hide_file_names(s: &mut Vec<u8>) {
    let mut bound = 0; // never look back past the previous replacement
    let mut dot_at = find_byte(s, b'.', 0);
    while let Some(dot) = dot_at {
        if dot < bound || dot == 0 {
            dot_at = find_byte(s, b'.', dot + 1);
            continue;
        }
        let mut ext_end = dot + 1;
        while ext_end < s.len() && is_alnum_ascii(s[ext_end]) && ext_end - dot <= 9 {
            ext_end += 1;
        }
        if ext_end == dot + 1 || (ext_end < s.len() && is_word_byte(s[ext_end])) {
            dot_at = find_byte(s, b'.', dot + 1);
            continue;
        }
        let ext: Vec<u8> = s[dot + 1..ext_end].iter().map(|c| lower_ascii(*c)).collect();
        if !is_content_extension_bytes(&ext) {
            dot_at = find_byte(s, b'.', dot + 1);
            continue;
        }
        let before = s[dot - 1];
        if is_separator(before) || before == b' ' || is_path_stop(before) {
            dot_at = find_byte(s, b'.', dot + 1);
            continue;
        }

        // the name: back to a separator, a stop character, the previous replacement or the line start
        let mut start = dot;
        while start > bound
            && !is_separator(s[start - 1])
            && !is_path_stop(s[start - 1])
            && s[start - 1] != b':'
            && s[start - 1] != b'<'
            && s[start - 1] != b'>'
        {
            start -= 1;
        }
        let in_path = start > bound && is_separator(s[start - 1]);
        if !in_path {
            // a bare name in a sentence: after one of the steps' prefixes, else the whole stretch
            let mut best: Option<usize> = None;
            for prefix in NAME_PREFIXES {
                let mut at = start;
                let mut found: Option<usize> = None;
                loop {
                    match find_no_case(s, prefix, at) {
                        Some(at_found) if at_found + prefix.len() <= dot => {
                            found = Some(at_found + prefix.len());
                            at = at_found + 1;
                        }
                        _ => break,
                    }
                }
                if found.is_some_and(|f| best.is_none_or(|b| f > b)) {
                    best = found;
                }
            }
            if let Some(b) = best {
                start = b;
            }
            while start < dot && (s[start] == b' ' || s[start] == b',' || s[start] == b';') {
                start += 1;
            }
        }
        if start >= dot {
            dot_at = find_byte(s, b'.', dot + 1);
            continue;
        }

        let mut replacement: Vec<u8> = b"<file>.".to_vec();
        replacement.extend_from_slice(&s[dot + 1..ext_end]);
        let mut replace_from = start;
        if in_path {
            // the folders of this path: common ones stay, the others become <dir>
            let root_end = match path_root(s, bound, start) {
                Some((_, root_end)) => root_end,
                None => {
                    let mut root_end = start - 1;
                    while root_end > bound && !is_path_stop(s[root_end - 1]) && s[root_end - 1] != b' ' {
                        root_end -= 1;
                    }
                    root_end
                }
            };
            let mut folders: Vec<u8> = Vec::new();
            let mut seg_start = root_end;
            for i in root_end..start {
                if is_separator(s[i]) {
                    let segment = &s[seg_start..i];
                    if is_common_folder(segment) {
                        folders.extend_from_slice(segment);
                    } else {
                        folders.extend_from_slice(b"<dir>");
                    }
                    folders.push(s[i]);
                    seg_start = i + 1;
                }
            }
            let mut full = folders;
            full.extend_from_slice(&replacement);
            replacement = full;
            replace_from = root_end;
        }
        let from = replace_from;
        s.splice(from..ext_end, replacement.iter().copied());
        bound = from + replacement.len();
        dot_at = find_byte(s, b'.', bound);
    }
}

/// Project / audio / MIDI / archive extensions whose file names are hidden (lower case, no dot).
pub fn is_content_extension(e: &str) -> bool {
    is_content_extension_bytes(e.as_bytes())
}

fn is_content_extension_bytes(e: &[u8]) -> bool {
    const LIST: &[&[u8]] = &[
        b"flp", b"lynx", b"fst", b"fsc", b"zip", b"rar", b"7z", b"wav", b"wave", b"mp3", b"ogg", b"oga", b"opus", b"flac", b"aif",
        b"aiff", b"aifc", b"m4a", b"aac", b"wma", b"wv", b"caf", b"mid", b"midi", b"rx2", b"rex", b"als", b"ptx", b"cpr", b"rpp",
        b"logicx", b"song", b"sf2", b"sfz", b"nki", b"nkm", b"mp4", b"mov", b"mkv", b"avi", b"webm", b"lynxpack",
    ];
    LIST.contains(&e)
}

/// What the anonymiser masks in a text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Anonymiser {
    /// the logon name, the full name (each word of 3+ letters too)
    pub user_names: Vec<String>,
    /// the home folder(s), any slash style
    pub home_dirs: Vec<String>,
    /// the computer's name
    pub machine_names: Vec<String>,
    /// the user ticked "include file names"
    pub keep_file_names: bool,
}

impl Anonymiser {
    /// Every path's user folder -> `<user>` (`C:\Users\<user>`, `/home/<user>`, `/Users/<user>`, also other accounts'),
    /// the known names -> `<user>` / `<machine>`, UNC servers -> `\\<host>`, OneDrive for Business' organisation ->
    /// `<org>`; without `keep_file_names`, project / audio / archive file names -> `<file>.<ext>` and the folders of
    /// their paths -> `<dir>` (common folders such as Desktop, Documents, Music, OneDrive, Área de Trabalho stay).
    pub fn apply(&self, text: &str) -> String {
        self.apply_bytes(text.as_bytes())
    }

    /// [`Self::apply`] on raw bytes (invalid UTF-8 is repaired first, as in the C++).
    pub fn apply_bytes(&self, input: &[u8]) -> String {
        let mut s: Vec<u8> = repair_utf8(input).into_bytes();

        // 1. the home folder(s) as given, any slash style: the last part -> <user>
        for home in &self.home_dirs {
            let mut home = home.clone();
            while home.len() > 1 && is_separator(*home.as_bytes().last().unwrap()) {
                home.pop();
            }
            let Some(cut) = home.rfind(['\\', '/']) else { continue };
            if home.len() < 4 {
                continue;
            }
            for sep in [b'\\', b'/'] {
                let h: Vec<u8> = home.bytes().map(|c| if is_separator(c) { sep } else { c }).collect();
                let masked_len = cut + 1 + b"<user>".len();
                let mut at = find_no_case(&s, &h, 0);
                while let Some(start) = at {
                    let end = start + h.len();
                    if end < s.len() && is_word_byte(s[end]) {
                        at = find_no_case(&s, &h, end);
                        continue;
                    }
                    s.splice(start + cut + 1..start + h.len(), b"<user>".iter().copied()); // (the rest keeps its case)
                    at = find_no_case(&s, &h, start + masked_len);
                }
            }
        }

        // 2. any account's folder in a path (other users, other drives)
        for marker in [&b"\\Users\\"[..], b"/Users/", b"/home/", b"\\Documents and Settings\\"] {
            replace_segment_after(
                &mut s,
                marker,
                b"<user>",
                &[b"Public", b"Default", b"Shared", b"All Users", b"Default User"],
            );
        }
        // OneDrive for Business: "OneDrive - Company"
        replace_segment_after(&mut s, b"OneDrive - ", b"<org>", &[]);

        // 3. the names themselves anywhere (longest first, the machine before the user: "KAUAN-PC")
        let mut names: Vec<(String, &'static str)> = Vec::new();
        for m in &self.machine_names {
            if m.len() >= 3 {
                names.push((m.clone(), "<machine>"));
            }
        }
        for u in &self.user_names {
            if u.len() >= 3 {
                names.push((u.clone(), "<user>"));
            }
            // the words of a full name
            let bytes = u.as_bytes();
            let mut from = 0;
            while from < bytes.len() {
                let to = find_byte(bytes, b' ', from).unwrap_or(bytes.len());
                if to - from >= 4 && to - from < bytes.len() {
                    names.push((u[from..to].to_string(), "<user>"));
                }
                from = to + 1;
            }
        }
        names.sort_by(|a, b| b.0.len().cmp(&a.0.len())); // (stable, as the C++ `stable_sort`)
        for (name, with) in &names {
            replace_word(&mut s, name.as_bytes(), with.as_bytes());
        }

        // 4. UNC servers: \\server\share -> \\<host>\share
        let mut at = find_byte_pair(&s, b"\\\\", 0);
        while let Some(start_at) = at {
            if !(start_at > 0 && (s[start_at - 1] == b'\\' || is_word_byte(s[start_at - 1]))) {
                let start = start_at + 2;
                let mut end = start;
                while end < s.len() && !is_separator(s[end]) && !is_stop(s[end]) && s[end] != b' ' {
                    end += 1;
                }
                if end > start && &s[start..end] != b"<host>" {
                    s.splice(start..end, b"<host>".iter().copied());
                }
            }
            at = find_byte_pair(&s, b"\\\\", start_at + 2);
        }

        // 5. project / audio file names and their folders
        if !self.keep_file_names {
            hide_file_names(&mut s);
        }
        String::from_utf8_lossy(&s).into_owned()
    }
}

fn find_byte_pair(text: &[u8], pair: &[u8; 2], from: usize) -> Option<usize> {
    (from..text.len().saturating_sub(1)).find(|&i| text[i] == pair[0] && text[i + 1] == pair[1])
}

// --- JSON ----------------------------------------------------------------------------------------------------------

/// Invalid UTF-8 sequences -> U+FFFD (one per bad byte).
pub fn repair_utf8(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let c = input[i];
        let len = if c < 0x80 {
            1
        } else if (c >> 5) == 0x6 {
            2
        } else if (c >> 4) == 0xE {
            3
        } else if (c >> 3) == 0x1E {
            4
        } else {
            0
        };
        let mut ok = len > 0 && i + len <= input.len();
        let mut k = 1;
        while ok && k < len {
            ok = (input[i + k] >> 6) == 0x2;
            k += 1;
        }
        if ok && len == 2 {
            ok = c >= 0xC2; // overlong
        }
        if ok && len == 3 {
            let c1 = input[i + 1];
            ok = !(c == 0xE0 && c1 < 0xA0) && !(c == 0xED && c1 >= 0xA0); // overlong / surrogates
        }
        if ok && len == 4 {
            let c1 = input[i + 1];
            ok = c <= 0xF4 && !(c == 0xF0 && c1 < 0x90) && !(c == 0xF4 && c1 >= 0x90);
        }
        if ok {
            out.push_str(std::str::from_utf8(&input[i..i + len]).expect("checked above"));
            i += len;
        } else {
            out.push('\u{FFFD}');
            i += 1;
        }
    }
    out
}

fn truncate_bytes(text: &[u8], max_bytes: usize) -> &[u8] {
    if text.len() <= max_bytes {
        return text;
    }
    let mut n = max_bytes;
    while n > 0 && (text[n] >> 6) == 0x2 {
        // never in the middle of a character
        n -= 1;
    }
    &text[..n]
}

/// At most `max_bytes` bytes, never cutting a character.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    let bytes = truncate_bytes(text.as_bytes(), max_bytes);
    std::str::from_utf8(bytes).unwrap_or("")
}

fn truncate_to_string(text: &str, max_bytes: usize) -> String {
    String::from_utf8_lossy(truncate_bytes(text.as_bytes(), max_bytes)).into_owned()
}

/// The quoted JSON string (invalid bytes repaired first).
pub fn json_escape(text: &str) -> String {
    let repaired = repair_utf8(text.as_bytes());
    let mut out = String::with_capacity(repaired.len() + 2);
    out.push('"');
    for ch in repaired.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7F => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Lower-case UUID v4 (what the server accepts).
pub fn valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (i, &c) in bytes.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if c != b'-' {
                return false;
            }
        } else if !(c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
            return false;
        }
    }
    bytes[14] == b'4' && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
}

/// The v4 UUID text of 16 random bytes (version bits set).
pub fn format_uuid(bytes: &[u8; 16]) -> String {
    let mut v = *bytes;
    v[6] = (v[6] & 0x0F) | 0x40; // version 4
    v[8] = (v[8] & 0x3F) | 0x80; // RFC 4122 variant
    const HEX: &[u8] = b"0123456789abcdef";
    let mut out = String::with_capacity(36);
    for (i, byte) in v.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gpu {
    pub name: String,
    pub driver: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub width: i32,
    pub height: i32,
    pub scale: f64,
}

impl Default for Screen {
    fn default() -> Self {
        Self { width: 0, height: 0, scale: 1.0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginInfo {
    pub name: String,
    pub vendor: String,
    pub format: String,
    pub version: String,
}

/// One report's facts, before anonymising.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportInput {
    /// newId()-style UUID v4
    pub id: String,
    /// "crash", "hang", "unclean" (ended without a crash file) or "manual"
    pub kind: String,
    /// a test report (the server keeps it apart)
    pub test: bool,
    /// ISO 8601 time
    pub created: String,
    pub version: String,
    pub build: String,
    pub commit: String,
    pub language: String,
    pub os: String,
    pub os_version: String,
    pub cpu: String,
    pub cpu_cores: i32,
    pub memory_mb: i32,
    pub gpus: Vec<Gpu>,
    pub screens: Vec<Screen>,
    pub audio_driver: String,
    pub audio_device: String,
    pub sample_rate: f64,
    pub buffer_size: i32,
    /// file name and contents of `autosave\crash *.txt`
    pub crash_file: String,
    pub crash_text: String,
    /// file name and contents of `autosave\hang *.txt`
    pub hang_file: String,
    pub hang_text: String,
    /// the session's last steps, oldest first
    pub steps: Vec<String>,
    /// third-party plugins loaded in that session
    pub plugins: Vec<PluginInfo>,
    /// gpuRendering, pluginSandbox, ...
    pub settings: Vec<(String, bool)>,
    /// the manual report's description / optional contact
    pub user_text: String,
    pub email: String,
}

pub const MAX_STEPS: usize = 60;
/// The JSON (the server takes up to 4 MB raw / 1 MB gzip).
pub const DEFAULT_MAX_BYTES: usize = 512 * 1024;

// C's "%.6g"
fn number(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    if !v.is_finite() {
        return if v.is_nan() { "nan".to_string() } else if v > 0.0 { "inf".to_string() } else { "-inf".to_string() };
    }
    const P: i32 = 6;
    let exp = v.abs().log10().floor() as i32;
    let trim = |mut m: String| {
        if m.contains('.') {
            while m.ends_with('0') {
                m.pop();
            }
            if m.ends_with('.') {
                m.pop();
            }
        }
        m
    };
    if exp < -4 || exp >= P {
        let mantissa = v / 10f64.powi(exp);
        let m = trim(format!("{:.*}", (P - 1) as usize, mantissa));
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{m}e{sign}{:02}", exp.abs())
    } else {
        let decimals = (P - 1 - exp).max(0) as usize;
        trim(format!("{:.*}", decimals, v))
    }
}

/// Head and tail of a long text, with a marker between.
fn shorten(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    const MARKER: &str = "\n[... cut ...]\n";
    if max_bytes <= MARKER.len() + 16 {
        return truncate_to_string(text, max_bytes);
    }
    let keep = max_bytes - MARKER.len();
    let head = truncate_to_string(text, keep * 6 / 10);
    let bytes = text.as_bytes();
    let mut tail_start = text.len() - (keep - head.len());
    while tail_start < text.len() && (bytes[tail_start] >> 6) == 0x2 {
        tail_start += 1;
    }
    let mut out = head;
    out.push_str(MARKER);
    out.push_str(&text[tail_start..]);
    out
}

#[derive(Clone, Copy)]
struct Budget {
    crash: usize,
    hang: usize,
    steps: usize,
    plugins: usize,
    user: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self { crash: 200 * 1024, hang: 120 * 1024, steps: MAX_STEPS, plugins: 300, user: 16 * 1024 }
    }
}

fn build(input: &ReportInput, anonymiser: &Anonymiser, budget: &Budget, notes: &[String]) -> String {
    let str = |s: &str| json_escape(&anonymiser.apply(s));
    let raw = |s: &str| json_escape(s);
    let mut j = String::from("{\n");
    j += "  \"schema\": 1,\n";
    j += &format!("  \"id\": {},\n", raw(&input.id));
    j += &format!("  \"kind\": {},\n", raw(&input.kind));
    j += &format!("  \"test\": {},\n", if input.test { "true" } else { "false" });
    j += &format!("  \"created\": {},\n", raw(&input.created));
    j += &format!(
        "  \"app\": {{\"version\": {}, \"build\": {}, \"commit\": {}, \"language\": {}}},\n",
        raw(&input.version),
        raw(&input.build),
        raw(&input.commit),
        raw(&input.language)
    );

    j += &format!(
        "  \"system\": {{\"os\": {}, \"osVersion\": {}, \"cpu\": {}, \"cores\": {}, \"memoryMb\": {},\n    \"gpus\": [",
        str(&input.os),
        str(&input.os_version),
        str(&input.cpu),
        input.cpu_cores,
        input.memory_mb
    );
    for (i, gpu) in input.gpus.iter().take(8).enumerate() {
        j += &format!("{}{{\"name\": {}, \"driver\": {}}}", if i > 0 { ", " } else { "" }, str(&gpu.name), str(&gpu.driver));
    }
    j += "],\n    \"screens\": [";
    for (i, screen) in input.screens.iter().take(8).enumerate() {
        j += &format!(
            "{}{{\"width\": {}, \"height\": {}, \"scale\": {}}}",
            if i > 0 { ", " } else { "" },
            screen.width,
            screen.height,
            number(screen.scale)
        );
    }
    j += "]},\n";

    j += &format!(
        "  \"audio\": {{\"driver\": {}, \"device\": {}, \"sampleRate\": {}, \"bufferSize\": {}}},\n",
        str(&input.audio_driver),
        str(&input.audio_device),
        number(input.sample_rate),
        input.buffer_size
    );

    j += "  \"settings\": {";
    for (i, (name, on)) in input.settings.iter().enumerate() {
        j += &format!("{}{}: {}", if i > 0 { ", " } else { "" }, raw(name), if *on { "true" } else { "false" });
    }
    j += "},\n";

    if !input.crash_text.is_empty() || !input.crash_file.is_empty() {
        j += &format!(
            "  \"crash\": {{\"file\": {}, \"text\": {}}},\n",
            str(&input.crash_file),
            str(&shorten(&input.crash_text, budget.crash))
        );
    }
    if !input.hang_text.is_empty() || !input.hang_file.is_empty() {
        j += &format!(
            "  \"hang\": {{\"file\": {}, \"text\": {}}},\n",
            str(&input.hang_file),
            str(&shorten(&input.hang_text, budget.hang))
        );
    }

    j += "  \"steps\": [";
    let first_step = if input.steps.len() > budget.steps { input.steps.len() - budget.steps } else { 0 };
    for i in first_step..input.steps.len() {
        j += &format!("{}{}", if i > first_step { ",\n    " } else { "\n    " }, str(&truncate_to_string(&input.steps[i], 400)));
    }
    j += if input.steps.len() > first_step { "\n  ],\n" } else { "],\n" };

    j += "  \"plugins\": [";
    for (i, p) in input.plugins.iter().take(budget.plugins).enumerate() {
        j += &format!(
            "{}{{\"name\": {}, \"vendor\": {}, \"format\": {}, \"version\": {}}}",
            if i > 0 { ",\n    " } else { "\n    " },
            str(&truncate_to_string(&p.name, 200)),
            str(&truncate_to_string(&p.vendor, 200)),
            str(&truncate_to_string(&p.format, 32)),
            str(&truncate_to_string(&p.version, 64))
        );
    }
    j += if input.plugins.is_empty() { "],\n" } else { "\n  ],\n" };

    if !input.user_text.is_empty() || !input.email.is_empty() {
        j += &format!(
            "  \"user\": {{\"text\": {}, \"email\": {}}},\n",
            str(&shorten(&input.user_text, budget.user)),
            raw(&truncate_to_string(&input.email, 200))
        );
    }

    j += "  \"notes\": [";
    for (i, note) in notes.iter().enumerate() {
        j += &format!("{}{}", if i > 0 { ", " } else { "" }, raw(note));
    }
    j += "]\n}\n";
    j
}

/// The report JSON (UTF-8, invalid sequences repaired), every text through `anonymiser`, at most `max_bytes`: when
/// larger, the crash / hang texts are shortened first (head and tail kept), then the steps, plugins and user text;
/// what was cut is listed in "notes".
pub fn build_json(input: &ReportInput, anonymiser: &Anonymiser, max_bytes: usize) -> String {
    let mut budget = Budget::default();
    let mut notes: Vec<String> = Vec::new();
    let mut json = build(input, anonymiser, &budget, &notes);
    // too large: shorten step by step, saying what was cut
    for _ in 0..24 {
        if json.len() <= max_bytes {
            break;
        }
        let over = json.len() - max_bytes;
        if input.crash_text.len() > 4096 && budget.crash > 4096 {
            let current = budget.crash.min(input.crash_text.len());
            budget.crash = 4096usize.max(if current > over + 8192 { current - over - 1024 } else { current / 2 });
            notes.push("crash text shortened".to_string());
        } else if input.hang_text.len() > 4096 && budget.hang > 4096 {
            let current = budget.hang.min(input.hang_text.len());
            budget.hang = 4096usize.max(if current > over + 8192 { current - over - 1024 } else { current / 2 });
            notes.push("hang text shortened".to_string());
        } else if input.user_text.len() > 2048 && budget.user > 2048 {
            budget.user = 2048usize.max(budget.user.min(input.user_text.len()) / 2);
            notes.push("user text shortened".to_string());
        } else if input.plugins.len() > 20 && budget.plugins > 20 {
            budget.plugins = 20usize.max(budget.plugins.min(input.plugins.len()) / 2);
            notes.push("plugin list shortened".to_string());
        } else if budget.steps > 10 {
            budget.steps = 10usize.max(budget.steps / 2);
            notes.push("steps shortened".to_string());
        } else {
            budget.crash = 1024;
            budget.hang = 1024;
            budget.user = 512;
            budget.plugins = 5;
            budget.steps = 5;
            notes.push("everything shortened".to_string());
            json = build(input, anonymiser, &budget, &notes);
            break;
        }
        notes.sort();
        notes.dedup();
        json = build(input, anonymiser, &budget, &notes);
    }
    json
}

/// [`build_json`] at [`DEFAULT_MAX_BYTES`].
pub fn build_json_default(input: &ReportInput, anonymiser: &Anonymiser) -> String {
    build_json(input, anonymiser, DEFAULT_MAX_BYTES)
}

/// Issue #32 (round 174a): a "freeze" whose sampled UI stack is inside Windows' own fatal-error report (heap corruption
/// found by `free()`, or another exception Windows is reporting: RtlReportException / WER under KiUserExceptionDispatcher)
/// is the process dying, not a frozen UI. Its hang file is the only stack such a crash leaves (a fail-fast skips the
/// crash handler), so the report says "crash".
pub fn hang_is_fatal_report(hang_text: &str) -> bool {
    const MARKERS: &[&str] = &[
        "RtlReportException",
        "RtlReportCriticalFailure",
        "RtlpReportHeapFailure",
        "WerpReportFault",
        "WerReportCriticalFailure",
    ];
    MARKERS.iter().any(|m| hang_text.contains(m))
}

/// Issue #32 (round 174a): a fault inside a plugin's own editor window that LYNX caught (the editor was closed, LYNX went
/// on) is a session step "plugin editor crashed: <name> (<what> at <module+offset>), trace in autosave\<file>".
pub const EDITOR_CRASH_STEP_PREFIX: &str = "plugin editor crashed: ";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorCrashStep {
    pub plugin: String,
    pub trace_file: String,
}

/// With or without the "HH:MM:SS " time.
pub fn parse_editor_crash_step(step: &str) -> EditorCrashStep {
    let mut out = EditorCrashStep::default();
    let Some(at) = step.find(EDITOR_CRASH_STEP_PREFIX) else { return out };
    let rest = &step[at + EDITOR_CRASH_STEP_PREFIX.len()..];
    // the name ends at the last " (" before ", trace in" (a plugin name may hold parentheses itself)
    const TRACE_MARKER: &str = ", trace in autosave\\";
    let trace = rest.rfind(TRACE_MARKER);
    let details = match trace {
        Some(t) => &rest[..t],
        None => rest,
    };
    let open = details.rfind(" (");
    out.plugin = match open {
        Some(o) => details[..o].to_string(),
        None => details.to_string(),
    };
    if let Some(t) = trace {
        let mut file = &rest[t + TRACE_MARKER.len()..];
        while !file.is_empty() && matches!(file.as_bytes()[file.len() - 1], b'\r' | b'\n' | b' ') {
            file = &file[..file.len() - 1];
        }
        out.trace_file = file.to_string();
    }
    out
}

/// Whether a fault with this exception code (NTSTATUS) inside a plugin's editor window may be caught and the editor
/// closed: errors and C++ exceptions yes; debugger events, heap corruption, stack overflow and fail-fast never
/// (going on with a damaged heap or stack only moves the crash).
pub fn editor_fault_catchable(code: u32) -> bool {
    match code {
        // breakpoint, single step, heap corruption, stack overflow, fail-fast / buffer overrun, fail-fast exception,
        // a thread name for a debugger, OutputDebugString, Ctrl+C / Ctrl+Break
        0x8000_0003 | 0x8000_0004 | 0xC000_0374 | 0xC000_00FD | 0xC000_0409 | 0xC000_0602 | 0x406D_1388 | 0x4001_0006 | 0x4001_000A
        | 0x4001_0005 | 0x4001_0008 => false,
        // errors (0xC...) and C++ / other software exceptions (0xE06D7363 MSVC, 0x20474343 GCC/Clang)
        _ => (code & 0xC000_0000) == 0xC000_0000 || code == 0xE06D_7363 || code == 0x2047_4343,
    }
}

/// Whether this exception code (NTSTATUS) is a processor fault (access violation, illegal instruction, division by
/// zero...): the ones the crash handler reports straight from the first-chance hook when the faulting stack cannot
/// be walked. Never C++ exceptions, debugger events, stack overflows (no room left for a handler) or fail-fasts.
pub fn processor_fault(code: u32) -> bool {
    matches!(
        code,
        // access violation, in-page error, illegal instruction, privileged instruction, integer division by zero,
        // integer overflow, array bounds exceeded, datatype misalignment, floating point
        0xC000_0005
            | 0xC000_0006
            | 0xC000_001D
            | 0xC000_0096
            | 0xC000_0094
            | 0xC000_0095
            | 0xC000_008C
            | 0x8000_0002
            | 0xC000_008D
            | 0xC000_008E
            | 0xC000_008F
            | 0xC000_0090
            | 0xC000_0091
            | 0xC000_0092
            | 0xC000_0093
    )
}

// --- GitHub --------------------------------------------------------------------------------------------------------

/// The fields of `.github/ISSUE_TEMPLATE/bug_report.yml` (ids version, os, os-details, audio, kind, steps, expected,
/// plugins, logs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueFields {
    pub title: String,
    pub version: String,
    pub os: String,
    pub os_details: String,
    pub audio: String,
    pub kind: String,
    pub steps: String,
    pub expected: String,
    pub plugins: String,
    pub logs: String,
}

pub const ISSUE_FORM_BASE: &str = "https://github.com/Ka1-S/LYNX-SHARE/issues/new";
pub const DEFAULT_MAX_URL: usize = 8000;

/// RFC 3986 unreserved characters stay.
pub fn percent_encode(text: &str) -> String {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len() * 3);
    for &c in text.as_bytes() {
        if is_alnum_ascii(c) || matches!(c, b'-' | b'.' | b'_' | b'~') {
            out.push(c as char);
        } else {
            out.push('%');
            out.push(HEX[(c >> 4) as usize] as char);
            out.push(HEX[(c & 15) as usize] as char);
        }
    }
    out
}

/// The form's dropdown option for an OS name ("Windows 11", "macOS (Apple silicon)", "Linux (AppImage)"...; "" when unknown).
pub fn github_os_option(os: &str, arch: &str, app_image: bool) -> String {
    let has = |what: &[u8]| find_no_case(os.as_bytes(), what, 0).is_some();
    if has(b"Windows 11") {
        return "Windows 11".to_string();
    }
    if has(b"Windows 10") {
        return "Windows 10".to_string();
    }
    if has(b"Mac") || has(b"OS X") {
        return if find_no_case(arch.as_bytes(), b"arm", 0).is_some() {
            "macOS (Apple silicon)".to_string()
        } else {
            "macOS (Intel)".to_string()
        };
    }
    if has(b"Linux") {
        return if app_image { "Linux (AppImage)".to_string() } else { "Linux (tar.gz)".to_string() };
    }
    String::new()
}

/// "crash" -> "LYNX closed (crash)", "hang" -> "LYNX froze (not responding)", else "Other".
pub fn github_kind_option(kind: &str) -> String {
    match kind {
        "crash" | "unclean" => "LYNX SHARE closed (crash)".to_string(),
        "hang" => "LYNX SHARE froze (not responding)".to_string(),
        _ => "Other".to_string(),
    }
}

/// The report's title from its kind and the last step (issue #115): "Crash: " only with a crash file; a session that
/// ended without one says so instead of naming its last step a crash.
pub fn github_title(kind: &str, last_step: &str) -> String {
    match kind {
        "hang" => format!("Freeze: {last_step}"),
        "manual" => format!("Problem: {last_step}"),
        "crash" => format!("Crash: {last_step}"),
        _ if last_step.is_empty() => "Closed unexpectedly (no crash report)".to_string(),
        _ => format!("Closed unexpectedly (no crash report) after: {last_step}"),
    }
}

/// The new-issue URL with the form prefilled; at most `max_length` bytes: the longest fields (logs, steps, plugins)
/// are shortened with "…" (never inside a %-escape or a character).
pub fn github_issue_url(fields: &IssueFields, max_length: usize) -> String {
    struct Field {
        id: &'static str,
        value: String,
        shrinkable: bool,
    }
    let mut fields: Vec<Field> = vec![
        Field { id: "title", value: fields.title.clone(), shrinkable: false },
        Field { id: "version", value: fields.version.clone(), shrinkable: false },
        Field { id: "os", value: fields.os.clone(), shrinkable: false },
        Field { id: "os-details", value: fields.os_details.clone(), shrinkable: false },
        Field { id: "audio", value: fields.audio.clone(), shrinkable: false },
        Field { id: "kind", value: fields.kind.clone(), shrinkable: false },
        Field { id: "steps", value: fields.steps.clone(), shrinkable: true },
        Field { id: "expected", value: fields.expected.clone(), shrinkable: true },
        Field { id: "plugins", value: fields.plugins.clone(), shrinkable: true },
        Field { id: "logs", value: fields.logs.clone(), shrinkable: true },
    ];
    for field in &mut fields {
        if !field.shrinkable {
            field.value = truncate_to_string(&field.value, 300);
        }
    }

    let make = |fields: &[Field]| {
        let mut url = format!("{ISSUE_FORM_BASE}?template=bug_report.yml");
        for field in fields {
            if !field.value.is_empty() {
                url += &format!("&{}={}", field.id, percent_encode(&field.value));
            }
        }
        url
    };
    let mut url = make(&fields);
    for _ in 0..64 {
        if url.len() <= max_length {
            break;
        }
        // shorten the longest shrinkable field (its encoded size), by what is over plus a margin
        let mut longest: Option<usize> = None;
        let mut longest_size = 0;
        for (i, field) in fields.iter().enumerate() {
            if field.shrinkable && !field.value.is_empty() {
                let size = percent_encode(&field.value).len();
                if size > longest_size {
                    longest_size = size;
                    longest = Some(i);
                }
            }
        }
        let over = url.len() - max_length;
        match longest {
            Some(i) if fields[i].value.len() > 8 => {
                // encoded bytes per text byte of this field, to turn the excess into text bytes
                let ratio = longest_size as f64 / fields[i].value.len() as f64;
                let cut_bytes = (over as f64 / ratio) as usize + 8;
                const ELLIPSIS: &str = "\n\u{2026}";
                let value = &mut fields[i].value;
                if value.len() >= ELLIPSIS.len() && value.ends_with(ELLIPSIS) {
                    let keep = value.len() - ELLIPSIS.len();
                    value.truncate(keep);
                }
                let keep = if value.len() > cut_bytes + ELLIPSIS.len() {
                    value.len() - cut_bytes - ELLIPSIS.len()
                } else {
                    0
                };
                let shortened = format!("{}{}", truncate_to_string(value, keep), ELLIPSIS);
                *value = shortened;
            }
            _ => {
                // only the fixed fields left: cut the title and details too
                for field in &mut fields {
                    let half = field.value.len() / 2;
                    field.value = truncate_to_string(&field.value, half);
                }
            }
        }
        url = make(&fields);
    }
    if url.len() > max_length {
        // (cannot happen with sane fields; never return more than allowed)
        return format!("{ISSUE_FORM_BASE}?template=bug_report.yml");
    }
    url
}

/// [`github_issue_url`] at [`DEFAULT_MAX_URL`].
pub fn github_issue_url_default(fields: &IssueFields) -> String {
    github_issue_url(fields, DEFAULT_MAX_URL)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kauan(keep_names: bool) -> Anonymiser {
        Anonymiser {
            user_names: vec!["kauan".to_string(), "Kauan Ferreira".to_string()],
            home_dirs: vec!["C:\\Users\\kauan".to_string()],
            machine_names: vec!["KAUAN-PC".to_string()],
            keep_file_names: keep_names,
        }
    }

    fn has(text: &str, what: &str) -> bool {
        text.contains(what)
    }

    // tests/CrashReport159Tests.inc: report159_consent
    #[test]
    fn consent() {
        assert_eq!(parse_consent("always"), Consent::Always);
        assert_eq!(parse_consent("never\n"), Consent::Never);
        assert_eq!(parse_consent("ask"), Consent::Ask);
        assert_eq!(parse_consent(""), Consent::Ask); // no file yet: ask
        assert_eq!(parse_consent("yes"), Consent::Ask); // anything unknown: ask, never "send"
        assert_eq!(consent_name(Consent::Always), "always");
        assert_eq!(consent_name(Consent::Never), "never");
        for c in [Consent::Ask, Consent::Always, Consent::Never] {
            assert_eq!(parse_consent(consent_name(c)), c);
        }
        assert_eq!(action_for(Consent::Ask), Action::AskUser);
        assert_eq!(action_for(Consent::Always), Action::SendSilently);
        assert_eq!(action_for(Consent::Never), Action::DontSend);
    }

    // tests/CrashReport159Tests.inc: report159_anonymise_windows
    #[test]
    fn anonymise_windows() {
        let a = kauan(false);
        // the home folder, any case and slash style
        assert_eq!(
            a.apply("C:\\Users\\kauan\\AppData\\Roaming\\LYNX\\crash-history.log"),
            "C:\\Users\\<user>\\AppData\\Roaming\\LYNX\\crash-history.log"
        );
        assert_eq!(a.apply("c:/users/KAUAN/AppData/Roaming/LYNX"), "c:/users/<user>/AppData/Roaming/LYNX");
        // another account and another drive
        assert_eq!(a.apply("D:\\Users\\maria.souza\\Music\\x.dll"), "D:\\Users\\<user>\\Music\\x.dll");
        assert_eq!(a.apply("C:\\Users\\Public\\Documents\\VST3"), "C:\\Users\\Public\\Documents\\VST3");
        // project file names -> their extension, unknown folders -> <dir>
        assert_eq!(
            a.apply("opening C:\\Users\\kauan\\Music\\Cliente Jose\\beat final 2.flp now"),
            "opening C:\\Users\\<user>\\Music\\<dir>\\<file>.flp now"
        );
        // plugin modules stay readable
        assert_eq!(
            a.apply("C:\\Program Files\\Common Files\\VST3\\FabFilter Pro-Q 3.vst3"),
            "C:\\Program Files\\Common Files\\VST3\\FabFilter Pro-Q 3.vst3"
        );
        // the names anywhere: machine before user ("KAUAN-PC"), full name words
        assert_eq!(a.apply("host KAUAN-PC user kauan"), "host <machine> user <user>");
        assert_eq!(a.apply("Ferreira's AirPods"), "<user>'s AirPods");
        assert_eq!(a.apply("Kauanzinho"), "Kauanzinho"); // whole words only
        // UNC shares
        assert_eq!(a.apply("\\\\STUDIO-NAS\\samples\\kick.wav"), "\\\\<host>\\samples\\<file>.wav");
        // the frames of a crash file are untouched
        let frames = "10: RegisterProcTableCallback + 0x18f073\nLYNX.exe+0x1a2b3c  (juce::Timer::callTimers)\n";
        assert_eq!(a.apply(frames), frames);
        // keepFileNames: names and folders stay, the user still goes
        assert_eq!(
            kauan(true).apply("C:\\Users\\kauan\\Music\\Cliente Jose\\beat.flp"),
            "C:\\Users\\<user>\\Music\\Cliente Jose\\beat.flp"
        );
        assert!(!has(
            &a.apply("C:\\Users\\kauan\\Desktop\\a.wav, C:\\Users\\kauan\\Desktop\\b.wav"),
            "a.wav"
        ));
    }

    // tests/CrashReport159Tests.inc: report159_anonymise_onedrive_accents
    #[test]
    fn anonymise_onedrive_accents() {
        let a = kauan(false);
        // OneDrive's localised Desktop (accented), a project in a folder of the user's own
        assert_eq!(
            a.apply("C:\\Users\\kauan\\OneDrive\\Área de Trabalho\\Músicas da Luísa\\ação.flp"),
            "C:\\Users\\<user>\\OneDrive\\Área de Trabalho\\<dir>\\<file>.flp"
        );
        // OneDrive for Business: the organisation's name
        assert_eq!(
            a.apply("C:\\Users\\kauan\\OneDrive - Nexbox Ltda\\Documentos\\voz.wav"),
            "C:\\Users\\<user>\\OneDrive - <org>\\Documentos\\<file>.wav"
        );
        // an accented account name (not the known one)
        assert_eq!(
            a.apply("C:\\Users\\João Silva\\Downloads\\x.mp3"),
            "C:\\Users\\<user>\\Downloads\\<file>.mp3"
        );
        // invalid UTF-8 is repaired, not passed on
        assert_eq!(a.apply_bytes(b"abc\xC3(def"), "abc\u{FFFD}(def");
    }

    // tests/CrashReport159Tests.inc: report159_anonymise_macos_linux
    #[test]
    fn anonymise_macos_linux() {
        let a = Anonymiser {
            user_names: vec!["kauan".to_string()],
            home_dirs: vec!["/home/kauan".to_string()],
            ..Anonymiser::default()
        };
        assert_eq!(
            a.apply("/home/kauan/opt/LYNX/LYNX(+0x1234) [0x55d1]"),
            "/home/<user>/opt/LYNX/LYNX(+0x1234) [0x55d1]"
        );
        assert_eq!(
            a.apply("/Users/someone/Library/Audio/Plug-Ins/VST3/X.vst3"),
            "/Users/<user>/Library/Audio/Plug-Ins/VST3/X.vst3"
        );
        assert_eq!(a.apply("open /home/kauan/My Music/demo take.wav"), "open /home/<user>/My Music/<file>.wav");
        assert_eq!(a.apply("saved ~/Projetos/Bandas/song.lynx"), "saved ~/Projetos/<dir>/<file>.lynx");
        assert_eq!(a.apply("/mnt/d/Beats (old)/x [final].mp3"), "/mnt/d/<dir>/<file>.mp3");
        // prose after a home folder stays
        assert_eq!(a.apply("/home/x is gone"), "/home/<user> is gone");
    }

    // tests/CrashReport159Tests.inc: report159_anonymise_steps
    #[test]
    fn anonymise_steps() {
        let a = kauan(false);
        assert_eq!(
            a.apply("00:05:37 opening project Beat da Luísa (v2).flp"),
            "00:05:37 opening project <file>.flp"
        );
        assert_eq!(
            a.apply("00:05:38 loading plugin H-Delay Stereo (VST3, WaveShell1-VST3 16.0_x64.vst3)"),
            "00:05:38 loading plugin H-Delay Stereo (VST3, WaveShell1-VST3 16.0_x64.vst3)"
        );
        assert_eq!(
            a.apply("00:08:00 crashed: backtrace in autosave\\crash 2026-10-25 00-07-59.txt"),
            "00:08:00 crashed: backtrace in autosave\\crash 2026-10-25 00-07-59.txt"
        );
        assert_eq!(a.apply("Last step: RODEIOS.mp3"), "Last step: <file>.mp3");
        assert!(is_content_extension("flp") && is_content_extension("wav") && !is_content_extension("dll") && !is_content_extension("txt"));
    }

    fn payload_input() -> ReportInput {
        let mut bytes = [0u8; 16];
        for i in 0..16 {
            bytes[i] = (i * 37 + 11) as u8;
        }
        let mut input = ReportInput {
            id: format_uuid(&bytes),
            kind: "crash".to_string(),
            created: "2026-10-25T00:08:06-03:00".to_string(),
            version: "0.1.16".to_string(),
            build: "release".to_string(),
            commit: "abc1234".to_string(),
            language: "pt-BR".to_string(),
            os: "Windows 11".to_string(),
            os_version: "24H2 (26100.4061)".to_string(),
            cpu: "12th Gen Intel(R) Core(TM) i7-12650H".to_string(),
            cpu_cores: 16,
            gpus: vec![
                Gpu { name: "Intel(R) UHD Graphics".to_string(), driver: "32.0.101.7076".to_string() },
                Gpu { name: "NVIDIA GeForce RTX 3050 Laptop GPU".to_string(), driver: "32.0.15.6094".to_string() },
            ],
            screens: vec![Screen { width: 1920, height: 1080, scale: 1.25 }],
            audio_driver: "ASIO".to_string(),
            audio_device: "SSL 2 MKII ASIO Driver".to_string(),
            sample_rate: 44100.0,
            buffer_size: 256,
            crash_file: "crash 2026-10-25 00-07-59.txt".to_string(),
            crash_text: "C:\\Users\\kauan\\AppData\\x\n\"quoted\"\ttab\u{1}".to_string(),
            plugins: vec![PluginInfo {
                name: "Auto-Tune Pro".to_string(),
                vendor: "Antares".to_string(),
                format: "VST3".to_string(),
                version: "10.3.1".to_string(),
            }],
            settings: vec![("gpuRendering".to_string(), true), ("pluginSandbox".to_string(), false)],
            ..ReportInput::default()
        };
        for i in 0..80 {
            input.steps.push(format!("00:05:{i} step {i}"));
        }
        input
    }

    // tests/CrashReport159Tests.inc: report159_payload
    #[test]
    fn payload() {
        let mut input = payload_input();
        assert!(valid_id(&input.id));
        assert!(!valid_id("0F8B6A52-1C2D-4E3F-9A0B-1234567890AB"));
        assert!(!valid_id("x"));
        assert!(!valid_id("0f8b6a52-1c2d-1e3f-9a0b-1234567890ab"));
        let json = build_json_default(&input, &kauan(false));
        assert!(has(&json, "\"schema\": 1"));
        assert!(has(&json, &format!("\"id\": \"{}\"", input.id)));
        assert!(has(&json, "\"kind\": \"crash\""));
        assert!(has(&json, "\"test\": false"));
        assert!(has(&json, "C:\\\\Users\\\\<user>\\\\AppData")); // escaped backslashes, user masked
        assert!(!has(&json, "kauan"));
        assert!(has(&json, "\\\"quoted\\\"\\ttab\\u0001")); // JSON escapes
        assert!(has(&json, "\"gpuRendering\": true") && has(&json, "\"pluginSandbox\": false"));
        assert!(has(&json, "\"sampleRate\": 44100") && has(&json, "\"bufferSize\": 256") && has(&json, "\"scale\": 1.25"));
        assert!(has(&json, "RTX 3050") && has(&json, "32.0.101.7076") && has(&json, "Antares") && has(&json, "10.3.1"));
        // the last 60 steps only
        assert!(!has(&json, "step 19\"") && has(&json, "step 20\"") && has(&json, "step 79\""));
        assert!(!has(&json, "\"user\"")); // no description, no e-mail: no user section
        // a manual report with an optional e-mail
        input.kind = "manual".to_string();
        input.user_text = "It froze after I opened kauan's beat.flp".to_string();
        input.email = "someone@example.com".to_string();
        let manual = build_json_default(&input, &kauan(false));
        assert!(has(&manual, "\"email\": \"someone@example.com\"") && has(&manual, "<file>.flp") && !has(&manual, "beat"));
        // the balanced braces / brackets (a rough well-formedness check without a JSON parser)
        let (mut braces, mut brackets) = (0i32, 0i32);
        let mut in_string = false;
        for c in manual.chars() {
            if in_string {
                if c == '\\' {
                    continue;
                }
                if c == '"' {
                    in_string = false;
                }
                continue;
            }
            braces += match c {
                '{' => 1,
                '}' => -1,
                _ => 0,
            };
            brackets += match c {
                '[' => 1,
                ']' => -1,
                _ => 0,
            };
            in_string = c == '"';
        }
        assert_eq!((braces, brackets, in_string), (0, 0, false));
    }

    // tests/CrashReport159Tests.inc: report159_size_cap
    #[test]
    fn size_cap() {
        let mut big = String::new();
        for i in 0..40000 {
            big += &format!("LYNX.exe+0x{}  (frame {})\n", 100000 + i, i);
        }
        let mut input = ReportInput {
            id: "0f8b6a52-1c2d-4e3f-9a0b-1234567890ab".to_string(),
            kind: "hang".to_string(),
            version: "0.1.16".to_string(),
            crash_text: big.clone(),
            hang_text: big,
            ..ReportInput::default()
        };
        for i in 0..400 {
            input.plugins.push(PluginInfo {
                name: format!("Plugin {i}"),
                vendor: "Vendor".to_string(),
                format: "VST3".to_string(),
                version: "1.0".to_string(),
            });
        }
        let json = build_json(&input, &Anonymiser::default(), 256 * 1024);
        assert!(json.len() <= 256 * 1024);
        assert!(has(&json, "crash text shortened"));
        assert!(has(&json, "(frame 0)") && has(&json, "(frame 39999)")); // head and tail kept
        assert!(has(&json, "[... cut ...]"));
        let tiny = build_json(&input, &Anonymiser::default(), 8 * 1024);
        assert!(tiny.len() <= 8 * 1024 + 4096);
        assert!(has(&tiny, "everything shortened"));
        assert!(build_json_default(&input, &Anonymiser::default()).len() <= DEFAULT_MAX_BYTES);
        // UTF-8 is never cut inside a character
        assert_eq!(truncate_utf8("ação", 2), "a");
        assert_eq!(truncate_utf8("ação", 3), "aç");
        assert_eq!(truncate_utf8("ab", 5), "ab");
    }

    // tests/CrashReport159Tests.inc: report159_github_url
    #[test]
    fn github_url() {
        assert_eq!(percent_encode("a b&c=d/é~_.-"), "a%20b%26c%3Dd%2F%C3%A9~_.-");
        assert_eq!(github_os_option("Windows 11", "", false), "Windows 11");
        assert_eq!(github_os_option("Windows 10", "", false), "Windows 10");
        assert_eq!(github_os_option("Mac OSX 15.1", "arm64", false), "macOS (Apple silicon)");
        assert_eq!(github_os_option("Mac OSX 15.1", "x86_64", false), "macOS (Intel)");
        assert_eq!(github_os_option("Linux", "", true), "Linux (AppImage)");
        assert_eq!(github_os_option("Linux", "", false), "Linux (tar.gz)");
        assert!(github_os_option("BeOS", "", false).is_empty());
        assert_eq!(github_kind_option("crash"), "LYNX SHARE closed (crash)");
        assert_eq!(github_kind_option("hang"), "LYNX SHARE froze (not responding)");
        assert_eq!(github_kind_option("manual"), "Other");

        let mut f = IssueFields {
            title: "Crash: Auto-Tune Pro editor".to_string(),
            version: "0.1.16".to_string(),
            os: "Windows 11".to_string(),
            kind: github_kind_option("crash"),
            steps: "1. Open the editor\n2. LYNX closes".to_string(),
            ..IssueFields::default()
        };
        let url = github_issue_url_default(&f);
        assert!(url.starts_with("https://github.com/Ka1-S/LYNX-SHARE/issues/new?template=bug_report.yml&"));
        assert!(has(&url, "&os=Windows%2011") && has(&url, "&kind=LYNX%20SHARE%20closed%20%28crash%29") && has(&url, "&version=0.1.16"));
        assert!(has(&url, "&steps=1.%20Open%20the%20editor%0A2.%20LYNX%20closes"));
        assert!(!has(&url, "&logs=")); // empty fields are left out

        // a huge log is cut to fit, with an ellipsis, never inside an escape or a character
        let mut log = String::new();
        for i in 0..3000 {
            log += &format!("ação LYNX.exe+0x{}\n", i);
        }
        f.logs = log;
        f.plugins = "p".repeat(5000);
        let cut = github_issue_url(&f, 8000);
        assert!(cut.len() <= 8000);
        assert!(cut.len() > 7000); // filled up, not emptied
        assert!(has(&cut, "%0A%E2%80%A6")); // "\n…"
        assert!(has(&cut, "&os=Windows%2011")); // the fixed fields survive
        let bytes = cut.as_bytes();
        for i in 0..bytes.len() {
            if bytes[i] == b'%' {
                assert!(i + 2 < bytes.len() && bytes[i + 1].is_ascii_hexdigit() && bytes[i + 2].is_ascii_hexdigit());
            }
        }
        assert!(github_issue_url(&f, 2000).len() <= 2000);
    }

    // tests/CrashReport159Tests.inc: report174a_fatal_hang_is_crash
    #[test]
    fn fatal_hang_is_crash() {
        let dying = "LYNX UI thread not responding for 14862 ms (sample 1)\n\
                     0: ntdll.dll+0x1628a4  (ZwWaitForMultipleObjects + 0x14)\n\
                     1: ntdll.dll+0x80d66  (LdrShutdownProcess + 0xc66)\n\
                     3: ntdll.dll+0x81a48  (RtlReportException + 0x78)\n\
                     8: ntdll.dll+0x19f3d  (RtlFreeHeap + 0x6da)\n\
                     14: ucrtbase.dll+0x12d7b  (free_base + 0x1b)\n\
                     15: LYNX.exe+0x65a771\n";
        assert!(hang_is_fatal_report(dying));
        let frozen = "LYNX UI thread not responding for 4012 ms (sample 1)\n\
                      0: ntdll.dll+0x1628a4  (ZwWaitForSingleObject + 0x14)\n\
                      1: KERNELBASE.dll+0x3a1f0  (WaitForSingleObjectEx + 0x9e)\n\
                      2: LYNX.exe+0x281b71\n";
        assert!(!hang_is_fatal_report(frozen));
        assert!(!hang_is_fatal_report(""));
        assert_eq!(github_kind_option("crash"), "LYNX SHARE closed (crash)");
    }

    // tests/CrashReport159Tests.inc: report174a_editor_crash_step
    #[test]
    fn editor_crash_step() {
        let step = format!(
            "04:42:18 {EDITOR_CRASH_STEP_PREFIX}Synth (x64) (access violation at Synth.dll+0x4be460), trace in autosave\\editor-crash 2026-11-06 04-42-18.txt"
        );
        let parsed = parse_editor_crash_step(&step);
        assert_eq!(parsed.plugin, "Synth (x64)"); // a name with parentheses of its own
        assert_eq!(parsed.trace_file, "editor-crash 2026-11-06 04-42-18.txt");
        let no_time = format!("{EDITOR_CRASH_STEP_PREFIX}Meter (C++ exception at Meter.vst3+0x10)");
        let parsed = parse_editor_crash_step(&no_time);
        assert_eq!((parsed.plugin.as_str(), parsed.trace_file.as_str()), ("Meter", ""));
        assert!(parse_editor_crash_step("04:42:18 editor shown: Synth").plugin.is_empty());
        assert!(parse_editor_crash_step("").plugin.is_empty());

        // what may be caught: errors and C++ exceptions; never debugger events, heap corruption, stack overflow, fail-fast
        assert!(editor_fault_catchable(0xC000_0005)); // access violation (the reporter's synth editor)
        assert!(editor_fault_catchable(0xC000_001D)); // illegal instruction
        assert!(editor_fault_catchable(0xC000_0094)); // integer division by zero
        assert!(editor_fault_catchable(0xE06D_7363)); // MSVC C++ exception leaving the plugin
        assert!(editor_fault_catchable(0x2047_4343)); // GCC / Clang C++ exception
        assert!(!editor_fault_catchable(0xC000_0374)); // heap corruption
        assert!(!editor_fault_catchable(0xC000_00FD)); // stack overflow
        assert!(!editor_fault_catchable(0xC000_0409)); // fail-fast
        assert!(!editor_fault_catchable(0x8000_0003)); // breakpoint
        assert!(!editor_fault_catchable(0x8000_0004)); // single step
        assert!(!editor_fault_catchable(0x406D_1388)); // thread name
        assert!(!editor_fault_catchable(0x4001_0006)); // OutputDebugString
    }

    // tests/CrashReport159Tests.inc: report190ci_processor_faults_are_the_ones_reported_from_an_unwalkable_stack
    #[test]
    fn processor_faults() {
        // round 190ci: the FPC fault of the 0.1.26 release candidate was an access violation on a stack Windows could not
        // walk (a lambda without its return ran into the next function), so the crash handler never ran
        assert!(processor_fault(0xC000_0005)); // access violation
        assert!(processor_fault(0xC000_001D)); // illegal instruction
        assert!(processor_fault(0xC000_0094)); // integer division by zero
        assert!(processor_fault(0xC000_0006)); // in-page error
        assert!(!processor_fault(0x2047_4343)); // GCC / Clang C++ exception: thrown and caught all day
        assert!(!processor_fault(0xE06D_7363)); // MSVC C++ exception
        assert!(!processor_fault(0xC000_00FD)); // stack overflow: no stack left to write a report on
        assert!(!processor_fault(0xC000_0409)); // fail-fast
        assert!(!processor_fault(0xC000_0374)); // heap corruption
        assert!(!processor_fault(0x8000_0003)); // breakpoint
        assert!(!processor_fault(0x8000_0004)); // single step
        assert!(!processor_fault(0x406D_1388)); // thread name
        assert!(!processor_fault(0));
    }

    // tests/CrashReport159Tests.inc: report115_title_says_crash_only_with_a_crash_file
    #[test]
    fn title_says_crash_only_with_a_crash_file() {
        // issue #115: a session that ended without a crash file was titled "Crash: UI responding again after 6 s"
        assert_eq!(
            github_title("unclean", "UI responding again after 6 s"),
            "Closed unexpectedly (no crash report) after: UI responding again after 6 s"
        );
        assert_eq!(github_title("unclean", ""), "Closed unexpectedly (no crash report)");
        assert_eq!(
            github_title("crash", "crashed: backtrace in autosave\\crash 1.txt"),
            "Crash: crashed: backtrace in autosave\\crash 1.txt"
        );
        assert_eq!(github_title("hang", "UI not responding"), "Freeze: UI not responding");
        assert_eq!(github_title("manual", "x"), "Problem: x");
    }
}
