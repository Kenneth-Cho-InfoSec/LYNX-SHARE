//! The small pure helpers of `src/core/DawProject.cpp`'s anonymous namespace that the model-level
//! import / export in `lynx-formats` does not expose: value parsing, number / bool text, the Playlist
//! depth, and the XML writer tree.

use lynx_core::song::Song;
use lynx_formats::xml::{escape, Element};

/// The song's ticks per quarter note (`core/BandFormat.h`).
pub const PPQ: i64 = 960;

/// Beats → LYNX ticks (`std::llround`, halfway away from zero).
pub fn ticks_of(beats: f64) -> i64 {
    (beats * PPQ as f64).round() as i64
}

/// `std::strtod`'s prefix read, with the C++ fallback: an empty or non-numeric text, or a
/// non-finite value, gives `fallback`.
pub fn number_of(s: &str, fallback: f64) -> f64 {
    if s.is_empty() {
        return fallback;
    }
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    // A hexadecimal float ("0x1.8p-2"); strtod reads it when at least one hex digit follows.
    if i + 1 < b.len() && b[i] == b'0' && (b[i + 1] == b'x' || b[i + 1] == b'X') {
        let v = hex_prefix(&b[i + 2..], neg);
        return if v.is_finite() { v } else { fallback };
    }
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return fallback;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let exp = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp {
            i = j;
        }
    }
    match s[start..i].parse::<f64>() {
        Ok(v) if v.is_finite() => v,
        _ => fallback,
    }
}

fn hex_digit(c: u8) -> Option<u32> {
    match c {
        b'0'..=b'9' => Some((c - b'0') as u32),
        b'a'..=b'f' => Some((c - b'a' + 10) as u32),
        b'A'..=b'F' => Some((c - b'A' + 10) as u32),
        _ => None,
    }
}

/// Adds one hex digit to the exact value `m * 2^e`. Once `m` is full, the digit moves into the
/// sticky bit (a nonzero digit below the kept bits) so rounding stays correct.
fn push_hex_digit(m: &mut u128, e: &mut i64, sticky: &mut bool, d: u32, fraction: bool) {
    if *m >> 124 == 0 {
        *m = (*m << 4) | d as u128;
        if fraction {
            *e -= 4;
        }
    } else {
        if d != 0 {
            *sticky = true;
        }
        if !fraction {
            *e += 4;
        }
    }
}

/// strtod's hexadecimal subject sequence (after "0x"), rounded to the nearest double.
fn hex_prefix(rest: &[u8], neg: bool) -> f64 {
    let mut m: u128 = 0;
    let mut e: i64 = 0;
    let mut sticky = false;
    let mut digits = 0usize;
    let mut j = 0usize;
    while j < rest.len() {
        match hex_digit(rest[j]) {
            Some(d) => {
                push_hex_digit(&mut m, &mut e, &mut sticky, d, false);
                digits += 1;
                j += 1;
            }
            None => break,
        }
    }
    if j < rest.len() && rest[j] == b'.' {
        let mut k = j + 1;
        let mut frac = 0usize;
        while k < rest.len() {
            match hex_digit(rest[k]) {
                Some(d) => {
                    push_hex_digit(&mut m, &mut e, &mut sticky, d, true);
                    frac += 1;
                    k += 1;
                }
                None => break,
            }
        }
        // the dot needs a digit on one side ("0x1." and "0x.8" read, "0x." does not)
        if digits > 0 || frac > 0 {
            digits += frac;
            j = k;
        }
    }
    if digits == 0 {
        // no hex digit: strtod reads just the leading "0"
        return if neg { -0.0 } else { 0.0 };
    }
    if j < rest.len() && (rest[j] == b'p' || rest[j] == b'P') {
        let mut k = j + 1;
        let mut exp_neg = false;
        if k < rest.len() && (rest[k] == b'+' || rest[k] == b'-') {
            exp_neg = rest[k] == b'-';
            k += 1;
        }
        let exp_start = k;
        while k < rest.len() && rest[k].is_ascii_digit() {
            k += 1;
        }
        if k > exp_start {
            // a huge exponent only needs to keep its sign and magnitude order
            let mut pe: i64 = 0;
            for &c in &rest[exp_start..k] {
                pe = (pe * 10 + (c - b'0') as i64).min(1_000_000_000);
            }
            if exp_neg {
                pe = -pe;
            }
            e = e.saturating_add(pe);
        }
    }
    let v = hex_to_f64(m, e, sticky);
    if neg { -v } else { v }
}

/// `m * 2^e` (plus a sticky remainder) rounded to the nearest double, ties to even.
fn hex_to_f64(m: u128, e: i64, sticky: bool) -> f64 {
    if m == 0 {
        return 0.0;
    }
    let n = (128 - m.leading_zeros()) as i64;
    let top = n - 1 + e; // exponent of the leading bit
    if top > 1023 {
        return f64::INFINITY;
    }
    // Weight of the least significant double bit: 53 significand bits, or the subnormal floor.
    let lsb = (top - 52).max(-1074);
    let drop = lsb - e;
    let (mut q, guard, tail): (u64, bool, bool) = if drop <= 0 {
        // exact: all of m is at or above the double's precision
        ((m << (-drop) as u32) as u64, false, sticky) // fits: at most 53 bits
    } else {
        let d = drop as u32;
        if d >= 129 {
            (0, false, sticky || m != 0)
        } else if d == 128 {
            (0, (m >> 127) & 1 == 1, sticky || (m & ((1u128 << 127) - 1)) != 0)
        } else {
            ((m >> d) as u64, (m >> (d - 1)) & 1 == 1, sticky || (m & ((1u128 << (d - 1)) - 1)) != 0)
        }
    };
    if guard && (tail || q & 1 == 1) {
        q += 1;
    }
    if q == 0 {
        return 0.0;
    }
    let bits = 64 - q.leading_zeros() as i64;
    let top2 = lsb + bits - 1;
    if top2 > 1023 {
        return f64::INFINITY;
    }
    if top2 < -1022 {
        // subnormal: q already counts units of 2^-1074
        f64::from_bits(q)
    } else {
        let sig = if bits > 53 { q >> 1 } else { q << (53 - bits) };
        let efield = (top2 + 1023) as u64;
        f64::from_bits((efield << 52) | (sig - (1u64 << 52)))
    }
}

/// An element attribute as a flag: `true` or `1`; a missing attribute (or element) gives `fallback`.
pub fn flag(e: Option<&Element<'_>>, attr: &str, fallback: bool) -> bool {
    match e {
        Some(e) if e.has_attr(attr) => {
            let v = e.attr(attr);
            v == "true" || v == "1"
        }
        _ => fallback,
    }
}

/// An element attribute as a number (`number_of`); a missing attribute (or element) gives `fallback`.
pub fn num(e: Option<&Element<'_>>, attr: &str, fallback: f64) -> f64 {
    match e {
        Some(e) if e.has_attr(attr) => number_of(&e.attr(attr), fallback),
        _ => fallback,
    }
}

/// A value in `lo..hi` as the 0..1 a LYNX parameter takes (`std::clamp` of the C++, so `hi == lo`
/// gives NaN at `lo`, 1 above and 0 below).
pub fn lin_value(v: f64, lo: f64, hi: f64) -> f32 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
}

/// Whether a space-separated list holds the exact word.
pub fn has_word(list: &str, word: &str) -> bool {
    // (C++ walks the list, so an empty list has no word, even an empty one)
    if list.is_empty() {
        return false;
    }
    list.split(' ').any(|w| w == word)
}

/// The file name without its extension (a leading dot is not an extension).
pub fn file_stem(path: &str) -> String {
    let mut name = path_file_name(path);
    if let Some(dot) = name.rfind('.') {
        if dot > 0 {
            name.truncate(dot);
        }
    }
    name
}

/// The last component of a path, for either separator (`pathFileName`).
pub fn path_file_name(path: &str) -> String {
    let sep = |c: char| c == '/' || c == '\\';
    let end = path.trim_end_matches(sep);
    let start = end.rfind(sep).map(|i| i + 1).unwrap_or(0);
    end[start..].to_string()
}

/// A number as XML text: `std::to_chars`' shortest round-trip representation (fixed or
/// scientific, whichever is shorter, fixed on a tie); zero and non-finite values are `0`.
pub fn num_text(v: f64) -> String {
    if !v.is_finite() || v == 0.0 {
        return "0".to_string();
    }
    // Rust's `{:e}` gives the shortest round-trip digit count; only the layout differs from
    // C++'s `std::to_chars`, so rebuild both candidate layouts and pick like it does. Reformat at
    // that count so the last digit is correctly rounded (Rust's shortest form rounds a tie
    // differently from std::to_chars).
    let shortest = format!("{v:e}");
    let (short_mantissa, _) = shortest.split_once('e').expect("float exponent form");
    let count = short_mantissa.bytes().filter(|b| b.is_ascii_digit()).count();
    let sci = format!("{:.*e}", count - 1, v);
    let (mantissa, exponent) = sci.split_once('e').expect("float exponent form");
    let exponent: i32 = exponent.parse().expect("float exponent");
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", mantissa),
    };
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }

    let mut fixed = String::from(sign);
    if exponent >= 0 {
        let whole = exponent as usize + 1;
        if digits.len() <= whole {
            // The fixed form pads with zeros, and those places can hold the exact integer for
            // free: std::to_chars keeps the shortest text, then the closest value of that length.
            let exact = format!("{:.0}", v.abs());
            if exact.len() == whole {
                fixed.push_str(&exact);
            } else {
                fixed.push_str(&digits);
                fixed.extend(std::iter::repeat('0').take(whole - digits.len()));
            }
        } else {
            fixed.push_str(&digits[..whole]);
            fixed.push('.');
            fixed.push_str(&digits[whole..]);
        }
    } else {
        fixed.push_str("0.");
        fixed.extend(std::iter::repeat('0').take((-exponent - 1) as usize));
        fixed.push_str(&digits);
    }

    let mut scientific = String::from(sign);
    scientific.push_str(&digits[..1]);
    if digits.len() > 1 {
        scientific.push('.');
        scientific.push_str(&digits[1..]);
    }
    scientific.push('e');
    scientific.push(if exponent < 0 { '-' } else { '+' });
    scientific.push_str(&format!("{:02}", exponent.abs()));

    if fixed.len() <= scientific.len() { fixed } else { scientific }
}

pub fn bool_text(b: bool) -> &'static str {
    if b { "true" } else { "false" }
}

/// A Playlist row's folder depth (a grouped track is one level plus its nest).
pub fn depth_of(song: &Song, row: i32) -> i32 {
    if row < 0 || row as usize >= song.playlist_tracks.len() {
        return 0;
    }
    let t = &song.playlist_tracks[row as usize];
    if t.grouped { 1 + t.nest.max(0) } else { 0 }
}

/// The XML writer tree of `DawProject.cpp`: two-space indents, attributes in insertion order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub text: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

impl Node {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) -> &mut Self {
        self.attrs.push((key.into(), value.into()));
        self
    }

    pub fn add(&mut self, name: impl Into<String>) -> &mut Node {
        self.kids.push(Node::new(name));
        self.kids.last_mut().unwrap()
    }

    pub fn write(&self, out: &mut String, depth: usize) {
        out.push_str(&"  ".repeat(depth));
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            out.push_str(&escape(v));
            out.push('"');
        }
        if self.kids.is_empty() && self.text.is_empty() {
            out.push_str("/>\n");
            return;
        }
        out.push('>');
        out.push_str(&escape(&self.text));
        if !self.kids.is_empty() {
            out.push('\n');
            for k in &self.kids {
                k.write(out, depth + 1);
            }
            out.push_str(&"  ".repeat(depth));
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push_str(">\n");
    }

    /// Writes the tree at `depth` and returns the text.
    pub fn to_text(&self, depth: usize) -> String {
        let mut out = String::new();
        self.write(&mut out, depth);
        out
    }
}

/// LYNX's tempo range (`minTempo` / `maxTempo` in `core/Song.h`): FL's 10 … 522 BPM.
pub const MIN_TEMPO: f64 = 10.0;
pub const MAX_TEMPO: f64 = 522.0;

/// One point handed to the tempo markers (`Imp::finishTempo`, C++ lines 1998-2031): the sorted
/// point's tick (never negative), its tempo as written (the marker layer clamps it to
/// `MIN_TEMPO..=MAX_TEMPO`), and whether the segment before it glides (the previous point in
/// sorted order was linear).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TempoMarkerInput {
    pub tick: i64,
    pub bpm: f64,
    pub glide: bool,
}

/// The outcome of `Imp::finishTempo`: a single point at beat 0 sets the song tempo (`bpm`) and
/// makes no markers; otherwise `markers` are the marker inputs, `approximated` says a tempo was
/// outside 10 … 522 BPM (clamped by the marker layer, noted by the C++), and the markers' clip
/// sits on `tempo_row` — a new `Tempo` row appended at `row_count` when the project named none
/// (`tempo_row_created`).
#[derive(Clone, Debug, PartialEq)]
pub struct TempoFinish {
    pub bpm: Option<f64>,
    pub markers: Vec<TempoMarkerInput>,
    pub approximated: bool,
    pub tempo_row: i32,
    pub tempo_row_created: bool,
}

/// `Imp::finishTempo` (DawProject.cpp lines 1998-2031) over raw `(beat, bpm, linear)` points.
/// Stable-sorted by beat; empty points change nothing.
pub fn finish_tempo(points: &[(f64, f64, bool)], tempo_row: i32, row_count: usize) -> TempoFinish {
    let mut pts: Vec<(f64, f64, bool)> = points.to_vec();
    pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = TempoFinish { bpm: None, markers: Vec::new(), approximated: false, tempo_row, tempo_row_created: false };
    if pts.is_empty() {
        return out;
    }
    if pts.len() == 1 && pts[0].0 <= 1e-9 {
        out.bpm = Some(pts[0].1.clamp(MIN_TEMPO, MAX_TEMPO));
        return out;
    }
    for (i, &p) in pts.iter().enumerate() {
        out.approximated |= p.1 < MIN_TEMPO || p.1 > MAX_TEMPO;
        let glide = i > 0 && pts[i - 1].2;
        out.markers.push(TempoMarkerInput { tick: ticks_of(p.0).max(0), bpm: p.1, glide });
    }
    if out.tempo_row < 0 {
        out.tempo_row = row_count as i32;
        out.tempo_row_created = true;
    }
    out
}

/// The `metadata.xml` fields the import keeps (`Imp::readMetadata`, C++ lines 2052-2069).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetaDataInfo {
    pub title: String,
    pub author: String,
    pub genre: String,
    pub url: String,
    pub comments: String,
}

/// `Imp::readMetadata`: the kept fields and the not-reproduced notes for the fields LYNX has no
/// place for (Album, OriginalArtist, Composer, Songwriter, Producer, Arranger, Year, Copyright —
/// noted, in that order, when non-empty, as in `DawProject190jfTests.inc`'s handmade project).
/// `None` for empty bytes, unparseable XML, or a root that is not `MetaData`.
pub fn read_metadata(bytes: &[u8]) -> Option<(MetaDataInfo, Vec<String>)> {
    use lynx_formats::xml::Document;
    if bytes.is_empty() {
        return None;
    }
    let text = String::from_utf8(bytes.to_vec()).ok()?;
    let mut doc = Document::default();
    doc.parse(text).ok()?;
    let root = doc.root().filter(|r| r.name() == "MetaData")?;
    let text_of = |name: &str| root.child(name).map(|e| e.text()).unwrap_or_default();
    let info = MetaDataInfo {
        title: text_of("Title"),
        author: text_of("Artist"),
        genre: text_of("Genre"),
        url: text_of("Website"),
        comments: text_of("Comment"),
    };
    let mut notes = Vec::new();
    for other in ["Album", "OriginalArtist", "Composer", "Songwriter", "Producer", "Arranger", "Year", "Copyright"] {
        if !text_of(other).is_empty() {
            notes.push(format!("Project info: {other}"));
        }
    }
    Some((info, notes))
}

/// An archive entry name that is not taken yet (`Exp::uniqueName`, C++ lines 2341-2355): the
/// characters `/ \\ : * ? " < > |` become `_`, an empty name is `file`, and a taken candidate gets
/// `-2`, `-3`, … before its extension (or at the end, with none). `used` holds the full entry paths.
pub fn unique_file_name(used: &mut std::collections::BTreeSet<String>, folder: &str, name: &str) -> String {
    let mut name: String = name.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    if name.is_empty() {
        name = "file".into();
    }
    let mut candidate = format!("{folder}{name}");
    let mut k = 2;
    while used.contains(&candidate) {
        candidate = match name.rfind('.') {
            Some(dot) => format!("{folder}{}-{}{}", &name[..dot], k, &name[dot..]),
            None => format!("{folder}{name}-{k}"),
        };
        k += 1;
    }
    used.insert(candidate.clone());
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_and_numbers() {
        // DawProject.cpp: ticksOf (beats * ppq, llround)
        assert_eq!(ticks_of(1.0), 960);
        assert_eq!(ticks_of(0.5), 480);
        assert_eq!(ticks_of(1.0 / 3.0), 320);
        assert_eq!(ticks_of(-0.5), -480);
        // numberOf: strtod's prefix, finite only, else the fallback
        assert_eq!(number_of("", 7.0), 7.0);
        assert_eq!(number_of("2.5", 0.0), 2.5);
        assert_eq!(number_of("  -3e2x", 0.0), -300.0);
        assert_eq!(number_of("x2", 7.0), 7.0);
        assert_eq!(number_of("inf", 7.0), 7.0);
        assert_eq!(number_of(".5", 0.0), 0.5);
        assert_eq!(number_of("1e", 7.0), 1.0); // the exponent is not read when it has no digits
    }

    #[test]
    fn flags_words_and_file_stems() {
        let mut doc = lynx_formats::xml::Document::default();
        doc.parse("<A x=\"true\" y=\"1\" z=\"no\"/>".into()).unwrap();
        let e = doc.root().unwrap();
        assert!(flag(Some(&e), "x", false));
        assert!(flag(Some(&e), "y", false));
        assert!(!flag(Some(&e), "z", true));
        assert!(flag(Some(&e), "missing", true));
        assert!(!flag(None, "x", false));

        assert!(has_word("notes audio", "audio"));
        assert!(has_word("  notes   audio ", "notes"));
        assert!(!has_word("notes audio", "aud"));
        assert!(!has_word("", "notes"));

        assert_eq!(file_stem("C:\\loops\\Kick 01.wav"), "Kick 01");
        assert_eq!(file_stem("/a/b/noext"), "noext");
        assert_eq!(file_stem("/a/b/.hidden"), ".hidden");
        assert_eq!(file_stem("/a/b/trailing/"), "trailing");
    }

    #[test]
    fn number_attr_and_linear_value() {
        let mut doc = lynx_formats::xml::Document::default();
        doc.parse("<A v=\"2.5x\" h=\"0x1.8p1\" empty=\"\" bad=\"x\" n=\"-3e2\"/>".into()).unwrap();
        let e = doc.root().unwrap();
        assert_eq!(num(Some(&e), "v", 7.0), 2.5);
        assert_eq!(num(Some(&e), "h", 7.0), 3.0);
        assert_eq!(num(Some(&e), "empty", 7.0), 7.0);
        assert_eq!(num(Some(&e), "bad", 7.0), 7.0);
        assert_eq!(num(Some(&e), "n", 7.0), -300.0);
        assert_eq!(num(Some(&e), "missing", 7.0), 7.0);
        assert_eq!(num(None, "v", 7.0), 7.0);

        assert_eq!(lin_value(0.5, 0.0, 1.0), 0.5);
        assert_eq!(lin_value(-1.0, 0.0, 1.0), 0.0);
        assert_eq!(lin_value(2.0, 0.0, 1.0), 1.0);
        assert_eq!(lin_value(5.0, 0.0, 10.0), 0.5);
        assert!(lin_value(1.0, 1.0, 1.0).is_nan()); // 0/0, as std::clamp
        assert_eq!(lin_value(2.0, 1.0, 1.0), 1.0);
        assert_eq!(lin_value(0.0, 1.0, 1.0), 0.0);
        assert!(lin_value(f64::NAN, 0.0, 1.0).is_nan());
    }

    #[test]
    fn number_text_is_the_shortest_round_trip() {
        // values and their std::to_chars output from the C++ build
        assert_eq!(num_text(0.0), "0");
        assert_eq!(num_text(-0.0), "0");
        assert_eq!(num_text(f64::NAN), "0");
        assert_eq!(num_text(1.0), "1");
        assert_eq!(num_text(0.5), "0.5");
        assert_eq!(num_text(1.0e6), "1e+06");
        assert_eq!(num_text(1.0e20), "1e+20");
        assert_eq!(num_text(1.0e-7), "1e-07");
        assert_eq!(num_text(2.0 / 3.0), "0.6666666666666666");
        assert_eq!(num_text(960.0 / 7.0), "137.14285714285714");
        for v in [0.1, -12.75, 1.0 / 3.0, 1.0e-9, 1.0e9] {
            assert_eq!(num_text(v).parse::<f64>(), Ok(v));
        }
        assert_eq!(bool_text(true), "true");
        assert_eq!(bool_text(false), "false");
    }

    #[test]
    fn playlist_depth() {
        let mut song = Song::default();
        song.playlist_tracks.push(Default::default());
        song.playlist_tracks.push(lynx_core::song::PlaylistTrack { grouped: true, nest: 2, ..Default::default() });
        song.playlist_tracks.push(lynx_core::song::PlaylistTrack { grouped: true, nest: -3, ..Default::default() });
        assert_eq!(depth_of(&song, -1), 0);
        assert_eq!(depth_of(&song, 9), 0);
        assert_eq!(depth_of(&song, 0), 0);
        assert_eq!(depth_of(&song, 1), 3);
        assert_eq!(depth_of(&song, 2), 1);
    }

    #[test]
    fn xml_writer_tree() {
        let mut root = Node::new("Project");
        root.set("version", "1.0").set("name", "a<&\"'");
        root.text = "line one\nline two".into();
        let track = root.add("Track");
        track.set("id", "id1");
        track.add("Mute").set("value", "true");
        let empty = root.add("Empty");
        empty.set("x", "1");
        let text = root.to_text(0);
        assert_eq!(
            text,
            "<Project version=\"1.0\" name=\"a&lt;&amp;&quot;&apos;\">line one&#10;line two\n  <Track id=\"id1\">\n    <Mute value=\"true\"/>\n  </Track>\n  <Empty x=\"1\"/>\n</Project>\n"
        );
        // a child-only element has no text; the empty one closes itself
        assert_eq!(Node::new("A").to_text(1), "  <A/>\n");
        let mut parsed = lynx_formats::xml::Document::default();
        parsed.parse(text).unwrap();
        assert_eq!(parsed.root().unwrap().path("Track/Mute").unwrap().attr("value"), "true");
        assert_eq!(parsed.root().unwrap().text(), "line one\nline two\n  ");
    }

    #[test]
    fn number_prefix_edges_match_strtod() {
        // strtod reads the longest numeric prefix, ignores leading space, rejects non-finite
        assert_eq!(number_of("", 7.0), 7.0);
        assert_eq!(number_of("   ", 7.0), 7.0);
        assert_eq!(number_of("+", 7.0), 7.0);
        assert_eq!(number_of(".", 7.0), 7.0);
        assert_eq!(number_of("1.", 0.0), 1.0);
        assert_eq!(number_of("1.e3", 0.0), 1000.0);
        assert_eq!(number_of("+.5e-2", 0.0), 0.005);
        assert_eq!(number_of(" 2.5 ", 0.0), 2.5);
        assert_eq!(number_of("\t3.5\n", 0.0), 3.5);
        assert_eq!(number_of("5..5", 0.0), 5.0);
        assert_eq!(number_of("1e", 0.0), 1.0);
        assert_eq!(number_of("1e+", 0.0), 1.0);
        assert_eq!(number_of("1e-", 0.0), 1.0);
        assert_eq!(number_of("1e999", 7.0), 7.0);
        assert_eq!(number_of("1e-999", 7.0), 0.0);
        assert_eq!(number_of("nan", 7.0), 7.0);
        assert_eq!(number_of("-infinity", 7.0), 7.0);
        assert_eq!(number_of("9007199254740993", 0.0), 9007199254740992.0);
        let huge = format!("1{}", "0".repeat(400));
        assert_eq!(number_of(&huge, 7.0), 7.0);
    }

    #[test]
    fn hex_number_prefix_matches_strtod() {
        // strtod output (bit patterns) from the C++ build for hexadecimal floats
        let exact: &[(&str, u64)] = &[
            ("0x1p3", 0x4020000000000000),
            ("0X1.8p-2", 0x3fd8000000000000),
            ("0x1.8", 0x3ff8000000000000),
            ("0x1p", 0x3ff0000000000000),
            ("0x", 0),
            ("0xp3", 0),
            ("0x.8p1", 0x3ff0000000000000),
            ("0x1.p3", 0x4020000000000000),
            ("0x.p3", 0),
            ("-0x1p1", 0xc000000000000000),
            ("+0x1.8p3", 0x4028000000000000),
            ("  -0x1.8p+2", 0xc018000000000000),
            ("0x1e3", 0x407e300000000000),
            ("0x1e+3", 0x403e000000000000),
            ("0x1p1000", 0x7e70000000000000),
            ("0x1p-1074", 0x0000000000000001),
            ("0x1p-1075", 0),
            ("0x1.8p-1074", 0x0000000000000002),
            ("0x1p-1076", 0),
            ("0x1.fffffffffffffp1023", 0x7fefffffffffffff),
            ("0x0.0000000000001p-1022", 0x0000000000000001),
            ("0x0.8p-1074", 0),
            ("0x1.8p-1075", 0x0000000000000001),
            ("0x1.234567890abcdef1234567890abcdefp0", 0x3ff234567890abce),
            ("0x1.234567890abcdef1234567890abcdef123456789p-100", 0x39b234567890abce),
            ("0xffffffffffffffffffffffffffffffffp-60", 0x4430000000000000),
            ("0x1p-2147483648", 0),
            ("0x1.2.3p4", 0x3ff2000000000000),
            ("0x1p3.5", 0x4020000000000000),
            ("0x1P+3", 0x4020000000000000),
            ("0x1p+3", 0x4020000000000000),
            ("0x1p-0", 0x3ff0000000000000),
            ("0x0p0", 0),
            ("0x0p999999999999999999999", 0),
            ("0x00000000000000000000000000000000000001p0", 0x3ff0000000000000),
            ("0x1fffffffffffff1p0", 0x437fffffffffffff),
            ("0x20000000000001p0", 0x4340000000000000),
            ("0x1.00000000000008p0", 0x3ff0000000000000), // a tie rounds to even
            ("0x1.000000000000081p0", 0x3ff0000000000001),
            ("0x1.00000000000018p0", 0x3ff0000000000002),
            ("0x1.0000000000000fp0", 0x3ff0000000000001),
            ("0x1.00000000000007p0", 0x3ff0000000000000),
            ("0x1p-1022", 0x0010000000000000),
            ("0x1.fffffffffffffp-1023", 0x0010000000000000), // rounds up to the smallest normal
            ("0x1p-1023", 0x0008000000000000),
            ("0x1.0000000000001p-1022", 0x0010000000000001),
            ("0x1p-1073", 0x0000000000000002),
            ("0x3p-1075", 0x0000000000000002),
            ("0x5p-1076", 0x0000000000000001),
        ];
        for &(text, bits) in exact {
            assert_eq!(number_of(text, 7.0).to_bits(), bits, "text {text:?}");
        }
        // a hex float that overflows is infinite, so the C++ fallback applies
        for text in ["0x1.fffffffffffff8p1023", "0x1p1024", "0x1p2147483648"] {
            assert_eq!(number_of(text, 7.0), 7.0, "text {text:?}");
        }
    }

    #[test]
    fn words_and_stems_edges() {
        // C++ walks the list: an empty list has no word, even an empty one
        assert!(!has_word("", ""));
        assert!(has_word(" ", ""));
        assert!(has_word(" a ", "a"));
        assert!(has_word("a  b", "b"));
        assert!(!has_word("a\tb", "b")); // only spaces separate words
        assert!(has_word("aa a", "a"));
        assert!(!has_word("aa", "a"));

        assert_eq!(file_stem(""), "");
        assert_eq!(file_stem("/"), "");
        assert_eq!(file_stem("\\"), "");
        assert_eq!(file_stem("//"), "");
        assert_eq!(file_stem("."), ".");
        assert_eq!(file_stem(".."), ".");
        assert_eq!(file_stem("a.b.c"), "a.b");
        assert_eq!(file_stem("/a/b///"), "b");
        assert_eq!(file_stem("C:\\x\\y.tar.gz"), "y.tar");
        assert_eq!(file_stem("/ü/曲 🎵.wav"), "曲 🎵");
    }

    #[test]
    fn number_text_edges_match_to_chars() {
        // std::to_chars output from the C++ build; fixed or scientific, whichever is shorter
        // (fixed wins a tie), and the closest value at that length.
        let cases: &[(f64, &str)] = &[
            (0.0, "0"),
            (-0.0, "0"),
            (f64::NAN, "0"),
            (f64::INFINITY, "0"),
            (f64::NEG_INFINITY, "0"),
            (1.0, "1"),
            (-1.0, "-1"),
            (0.5, "0.5"),
            (-0.5, "-0.5"),
            (0.1, "0.1"),
            (1.0e4, "10000"),
            (1.0e5, "1e+05"),
            (1.0e6, "1e+06"),
            (0.001, "0.001"),
            (0.0001, "1e-04"),
            (1.0e-5, "1e-05"),
            (1.0e-7, "1e-07"),
            (2.0 / 3.0, "0.6666666666666666"),
            (960.0 / 7.0, "137.14285714285714"),
            (1.0e15, "1e+15"),
            (1.0e16, "1e+16"),
            (1.0e20, "1e+20"),
            (1.0e300, "1e+300"),
            (1.0e-300, "1e-300"),
            (123456789012345.0, "123456789012345"),
            (1.2345e20, "1.2345e+20"),
            (1.2345e-20, "1.2345e-20"),
            (9007199254740993.0, "9007199254740992"),
            (f64::from_bits(1), "5e-324"),
            (f64::MIN_POSITIVE, "2.2250738585072014e-308"),
            (f64::MAX, "1.7976931348623157e+308"),
            (f64::from_bits(0xc2e6ea3c8367fff4), "-201562347225087.62"),
            (f64::from_bits(0xc371c4ddb7ecac35), "-80024498506220368"),
            (f64::from_bits(0x44278c0a6a4642e4), "217183054230199599104"),
        ];
        for &(v, text) in cases {
            assert_eq!(num_text(v), text, "value {v:?}");
            if v.is_finite() && v != 0.0 {
                assert_eq!(text.parse::<f64>(), Ok(v), "round trip {text}");
            }
        }
    }

    #[test]
    fn xml_writer_special_characters_and_unicode_round_trip() {
        let mut root = Node::new("Root");
        root.set("empty", "")
            .set("special", "a<&>\"'\n\r\t")
            .set("unicode", "héllo 世界 🎵 e\u{301}");
        let leaf = root.add("Leaf");
        leaf.set("a", "1");
        leaf.text = "text <&> \" ' \n\r\t unicode ✓".into();

        let text = root.to_text(0);
        let mut parsed = lynx_formats::xml::Document::default();
        parsed.parse(text).unwrap();
        let e = parsed.root().unwrap();
        assert_eq!(e.attr("empty"), "");
        assert!(e.has_attr("empty"));
        assert!(!flag(Some(&e), "empty", true)); // "" is not "true" or "1"
        assert_eq!(e.attr("special"), "a<&>\"'\n\r\t");
        assert_eq!(e.attr("unicode"), "héllo 世界 🎵 e\u{301}");
        let l = e.child("Leaf").unwrap();
        assert_eq!(l.attr("a"), "1");
        assert_eq!(l.text(), "text <&> \" ' \n\r\t unicode ✓");
    }

    #[test]
    fn xml_writer_empty_elements_and_attributes() {
        let mut n = Node::new("A");
        n.set("empty", "").set("quote", "\"");
        n.add("Child").set("v", "");
        assert_eq!(
            n.to_text(0),
            "<A empty=\"\" quote=\"&quot;\">\n  <Child v=\"\"/>\n</A>\n"
        );
        assert_eq!(Node::new("Leaf").to_text(0), "<Leaf/>\n");
        let mut spaced = Node::new("A");
        spaced.text = " ".into();
        assert_eq!(spaced.to_text(0), "<A> </A>\n");
        let mut mixed = Node::new("A");
        mixed.text = "t".into();
        mixed.add("B");
        assert_eq!(mixed.to_text(0), "<A>t\n  <B/>\n</A>\n");
    }

    #[test]
    fn xml_writer_deep_nesting_round_trip() {
        const DEPTH: usize = 400;
        let mut root = Node::new("N0");
        let mut cur = &mut root;
        for i in 1..DEPTH {
            cur = cur.add(format!("N{i}"));
        }
        cur.set("bottom", "yes");
        cur.text = "deep ✓".into();

        let text = root.to_text(0);
        let mut parsed = lynx_formats::xml::Document::default();
        parsed.parse(text.clone()).unwrap();
        let mut e = parsed.root().unwrap();
        for i in 1..DEPTH {
            e = e.child(&format!("N{i}")).unwrap();
        }
        assert_eq!(e.attr("bottom"), "yes");
        assert_eq!(e.text(), "deep ✓");
        // every level is indented two spaces more than its parent
        let deepest = text.lines().find(|l| l.contains("<N399")).unwrap();
        assert_eq!(deepest.len() - deepest.trim_start().len(), 2 * (DEPTH - 1));
    }

    #[test]
    fn malformed_xml_is_rejected() {
        for bad in [
            "",
            "<A>",
            "<A></B>",
            "<A/><B/>",
            "<>",
            "<A x>",
            "<A x=1>",
            "<A x=\"1>",
            "<!-- x",
            "<![CDATA[x",
            "<?xml",
            "<A></A",
        ] {
            let mut doc = lynx_formats::xml::Document::default();
            assert!(doc.parse(bad.to_string()).is_err(), "accepted {bad:?}");
        }
        // a later good parse recovers from a failed one
        let mut doc = lynx_formats::xml::Document::default();
        assert!(doc.parse("<A><B></A>".to_string()).is_err());
        doc.parse("<A><B/></A>".to_string()).unwrap();
        assert!(doc.root().unwrap().child("B").is_some());
    }

    // Ported from Imp::finishTempo (DawProject.cpp lines 1998-2031) with the handmade project's
    // tempo map of DawProject190jfTests.inc: markers at ticks 7680 / 15360, the second gliding.
    #[test]
    fn finish_tempo_single_and_markers() {
        let none = finish_tempo(&[], -1, 3);
        assert_eq!(none, TempoFinish { bpm: None, markers: vec![], approximated: false, tempo_row: -1, tempo_row_created: false });
        // one point at beat 0: the song tempo, clamped, no markers and no new row
        let one = finish_tempo(&[(0.0, 999.0, false)], -1, 3);
        assert_eq!(one.bpm, Some(MAX_TEMPO));
        assert!(one.markers.is_empty() && !one.approximated && one.tempo_row == -1);
        assert_eq!(finish_tempo(&[(0.0, 5.0, true)], 2, 3).bpm, Some(MIN_TEMPO));
        // the handmade map, given out of order: sorted, glide from the previous point's linear
        let got = finish_tempo(&[(16.0, 180.0, false), (8.0, 140.0, true)], -1, 3);
        assert_eq!(got.bpm, None);
        assert_eq!(got.markers, vec![TempoMarkerInput { tick: 7680, bpm: 140.0, glide: false }, TempoMarkerInput { tick: 15360, bpm: 180.0, glide: true }]);
        assert!(!got.approximated);
        assert_eq!((got.tempo_row, got.tempo_row_created), (3, true)); // its own "Tempo" row at the end
        // a named row is kept; a point before beat 0 lands on tick 0; out-of-range tempos are noted
        let got = finish_tempo(&[(-2.0, 600.0, false), (4.0, 120.0, false)], 1, 3);
        assert_eq!(got.markers[0].tick, 0);
        assert!(got.approximated && got.tempo_row == 1 && !got.tempo_row_created);
        // equal beats keep their order (stable sort): the glide follows the first point's linear
        let got = finish_tempo(&[(4.0, 100.0, true), (4.0, 200.0, false)], -1, 0);
        assert_eq!(got.markers.iter().map(|m| (m.bpm, m.glide)).collect::<Vec<_>>(), vec![(100.0, false), (200.0, true)]);
    }

    // Ported from Imp::readMetadata (DawProject.cpp lines 2052-2069): the handmade project's
    // Hand / Me / c info, with Album noted as not reproduced.
    #[test]
    fn read_metadata_fields_and_notes() {
        let xml = "<MetaData><Title>Hand</Title><Artist>Me</Artist><Genre>Rock</Genre><Website>example.test</Website><Comment>c</Comment><Album>Al</Album><Year>2024</Year><Composer></Composer></MetaData>";
        let (info, notes) = read_metadata(xml.as_bytes()).unwrap();
        assert_eq!(info, MetaDataInfo { title: "Hand".into(), author: "Me".into(), genre: "Rock".into(), url: "example.test".into(), comments: "c".into() });
        assert_eq!(notes, vec!["Project info: Album", "Project info: Year"]);
        assert_eq!(read_metadata(b""), None);
        assert_eq!(read_metadata(b"<Project/>"), None);
        assert_eq!(read_metadata(b"<MetaData><Title>"), None);
        let (info, notes) = read_metadata(b"<MetaData/>").unwrap();
        assert_eq!(info, MetaDataInfo::default());
        assert!(notes.is_empty());
    }

    // Ported from Exp::uniqueName (DawProject.cpp lines 2341-2355): sanitised, suffixed, remembered.
    #[test]
    fn unique_file_names() {
        let mut used = std::collections::BTreeSet::new();
        assert_eq!(unique_file_name(&mut used, "plugins/", "a/b\\c:d*e?f\"g<h>i|j.fxb"), "plugins/a_b_c_d_e_f_g_h_i_j.fxb");
        assert_eq!(unique_file_name(&mut used, "plugins/", "a_b_c_d_e_f_g_h_i_j.fxb"), "plugins/a_b_c_d_e_f_g_h_i_j-2.fxb");
        assert_eq!(unique_file_name(&mut used, "plugins/", "a_b_c_d_e_f_g_h_i_j.fxb"), "plugins/a_b_c_d_e_f_g_h_i_j-3.fxb");
        assert_eq!(unique_file_name(&mut used, "audio/", ""), "audio/file");
        assert_eq!(unique_file_name(&mut used, "audio/", "file"), "audio/file-2");
        assert_eq!(unique_file_name(&mut used, "audio/", ".wav"), "audio/.wav");
        assert_eq!(unique_file_name(&mut used, "audio/", ".wav"), "audio/-2.wav"); // the dot at 0 is the extension dot
        assert_eq!(used.len(), 7);
    }
}
