//! The Lyrics / Notes panel's text model: lines with an optional position `[9]` / `[9.3]` and headings `[Chorus]`,
//! where a line jumps to, the line playing, the stamped / unstamped edits, search and the text export. Port of
//! `src/core/Lyrics.h` together with the pure logic of `src/ui/LyricsPanel.cpp`; the editor widget is host glue.
//!
//! The text IS the project's Comments (`Song::info.comments`), so there is one store.

use lynx_core::song::meter::PPQ;
use lynx_core::song::marker::Marker;
use lynx_core::song::Song;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// The line's bytes in the text, without its line break.
    pub begin: usize,
    pub end: usize,
    /// It starts with a position.
    pub stamped: bool,
    pub bar: i32,
    pub beat: i32,
    /// Where the line's own text starts (after the position and the blanks behind it).
    pub body_begin: usize,
    /// A heading: the body is "[Name]".
    pub section: bool,
    pub title: String,
    /// The line without its position.
    pub body: String,
}

fn blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn digit(c: u8) -> bool {
    c.is_ascii_digit()
}

fn trimmed(s: &str) -> &str {
    s.trim_matches(|c: char| c == ' ' || c == '\t' || c == '\r')
}

fn lower(c: u8) -> u8 {
    if c.is_ascii_uppercase() { c + 32 } else { c }
}

fn same_text(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(x, y)| lower(x) == lower(y))
}

/// "[12]" / "[12.3]" at the start of `s` (blanks before it allowed): its length with the blanks behind it, or 0.
fn read_stamp(s: &str, bar: &mut i32, beat: &mut i32) -> usize {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && blank(b[i]) {
        i += 1;
    }
    if i >= b.len() || b[i] != b'[' {
        return 0;
    }
    i += 1;
    let number_at = |at: &mut usize| -> Option<i32> {
        let from = *at;
        let mut v: i64 = 0;
        while *at < b.len() && digit(b[*at]) && *at - from < 6 {
            v = v * 10 + (b[*at] - b'0') as i64;
            *at += 1;
        }
        if *at > from { Some(v as i32) } else { None }
    };
    let mut q = 1;
    let Some(p) = number_at(&mut i) else {
        return 0;
    };
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let Some(n) = number_at(&mut i) else {
            return 0;
        };
        q = n;
    }
    if i >= b.len() || b[i] != b']' || p < 1 || q < 1 {
        return 0;
    }
    i += 1;
    while i < b.len() && blank(b[i]) {
        i += 1;
    }
    *bar = p;
    *beat = q;
    i
}

/// The text as lines (a text without a line break is one line; an empty text has one empty line).
pub fn parse(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut at = 0usize;
    loop {
        let nl = text[at..].find('\n').map(|p| p + at);
        let end = nl.unwrap_or(text.len());
        let mut line = Line { begin: at, end, bar: 1, beat: 1, ..Line::default() };
        let whole = &text[at..end];
        let (mut bar, mut beat) = (1, 1);
        let stamp = read_stamp(whole, &mut bar, &mut beat);
        line.bar = bar;
        line.beat = beat;
        line.stamped = stamp > 0;
        line.body_begin = at + stamp;
        let body = trimmed(&whole[stamp..]);
        line.body = body.to_string();
        if body.len() >= 3 && body.starts_with('[') && body.ends_with(']') && body.find(']') == Some(body.len() - 1) {
            let name = trimmed(&body[1..body.len() - 1]);
            let (mut b, mut q) = (0, 0);
            if !name.is_empty() && read_stamp(body, &mut b, &mut q) == 0 {
                line.section = true;
                line.title = name.to_string();
            }
        }
        lines.push(line);
        if nl.is_none() {
            break;
        }
        at = end + 1;
    }
    lines
}

/// The line that holds byte `offset` of the text.
pub fn line_at(lines: &[Line], offset: usize) -> i32 {
    for i in (0..lines.len()).rev() {
        if offset >= lines[i].begin {
            return i as i32;
        }
    }
    0
}

/// Where bar `bar`, beat `beat` (quarter notes, both from 1) is in the song, time signature changes included.
pub fn tick_of(song: &Song, bar: i32, beat: i32) -> i64 {
    let bar = bar.clamp(1, 100_000);
    let mut b = song.bar_at(0);
    let mut guard = 0;
    while b.number < bar && b.length > 0 && guard < 100_000 {
        b = song.bar_at(b.tick + b.length);
        guard += 1;
    }
    let in_bar = (beat.max(1) as i64 - 1) * PPQ as i64;
    b.tick + in_bar.min((b.length - 1).max(0))
}

/// The bar and beat of a tick (the beat it is in).
pub fn bar_beat_of(song: &Song, tick: i64) -> (i32, i32) {
    let tick = tick.max(0);
    let b = song.bar_at(tick);
    (b.number, ((tick - b.tick) / PPQ as i64) as i32 + 1)
}

/// "[9]" on the first beat of a bar, else "[9.3]".
pub fn stamp_text(bar: i32, beat: i32) -> String {
    if beat <= 1 { format!("[{bar}]") } else { format!("[{bar}.{beat}]") }
}

/// The name a line gives its marker: the heading's name, else the line's words (at most 40 bytes, cut at a blank and
/// never inside a UTF-8 character), else "Line N".
pub fn marker_name(line: &Line, index: usize) -> String {
    if line.section {
        return line.title.clone();
    }
    let mut name = line.body.clone();
    if name.len() > 40 {
        let cut = name[..40].rfind(' ');
        let cut = match cut {
            Some(c) if c >= 12 => c,
            _ => {
                let mut c = 40;
                while c > 0 && !name.is_char_boundary(c) {
                    c -= 1;
                }
                c
            }
        };
        name.truncate(cut);
    }
    if name.is_empty() {
        name = format!("Line {}", index + 1);
    }
    name
}

/// Where a click on the line goes: its own position; a heading without one, the Playlist marker of the same name.
pub fn jump_tick(song: &Song, line: &Line) -> Option<i64> {
    if line.stamped {
        return Some(tick_of(song, line.bar, line.beat));
    }
    if line.section {
        for m in song.markers_ref() {
            if !m.is_signature() && same_text(&m.name, &line.title) {
                return Some(m.tick);
            }
        }
    }
    None
}

/// The line playing at `tick`: the last one (in song order) whose place is at or before it; -1 before the first.
pub fn current_line(song: &Song, lines: &[Line], tick: i64) -> i32 {
    let mut best = -1;
    let mut best_tick = -1;
    for (i, line) in lines.iter().enumerate() {
        if let Some(at) = jump_tick(song, line) {
            if at <= tick && at >= best_tick {
                best = i as i32;
                best_tick = at;
            }
        }
    }
    best
}

/// The text with line `line_index` stamped at bar / beat.
pub fn with_stamp(text: &str, line_index: i32, bar: i32, beat: i32) -> String {
    let lines = parse(text);
    if line_index < 0 || line_index as usize >= lines.len() {
        return text.to_string();
    }
    let line = &lines[line_index as usize];
    let mut out = format!("{}{}", &text[..line.begin], stamp_text(bar, beat));
    let rest = &text[line.body_begin..line.end];
    if !rest.is_empty() {
        out.push(' ');
        out.push_str(rest);
    }
    out.push_str(&text[line.end..]);
    out
}

/// The text with line `line_index`'s position removed.
pub fn without_stamp(text: &str, line_index: i32) -> String {
    let lines = parse(text);
    if line_index < 0 || line_index as usize >= lines.len() || !lines[line_index as usize].stamped {
        return text.to_string();
    }
    let line = &lines[line_index as usize];
    format!("{}{}", &text[..line.begin], &text[line.body_begin..])
}

/// "Marker at playhead": the line takes the position of `tick` and a Playlist marker named after it is put there
/// (unless a plain marker is already there). False when the line does not exist.
pub fn mark_at_playhead(song: &mut Song, line_index: i32, tick: i64) -> bool {
    let lines = parse(&song.info.comments);
    if line_index < 0 || line_index as usize >= lines.len() {
        return false;
    }
    let (bar, beat) = bar_beat_of(song, tick);
    let at = tick_of(song, bar, beat);
    let name = marker_name(&lines[line_index as usize], line_index as usize);
    song.info.comments = with_stamp(&song.info.comments, line_index, bar, beat);
    let taken = song
        .markers_ref()
        .iter()
        .any(|m| m.tick == at && !m.is_signature() && m.action == Marker::NONE);
    if !taken {
        let mut m = Marker::default();
        m.tick = at;
        m.name = name;
        song.add_marker(m);
    }
    true
}

/// Every place `query` is in the text, as byte ranges, in order and not overlapping. ASCII letters match in either
/// case; everything else must be the same bytes.
pub fn find(text: &str, query: &str) -> Vec<(usize, usize)> {
    let mut hits = Vec::new();
    if query.is_empty() || query.len() > text.len() {
        return hits;
    }
    let mut i = 0;
    while i + query.len() <= text.len() {
        if text.is_char_boundary(i) && text.is_char_boundary(i + query.len()) && same_text(&text[i..i + query.len()], query) {
            hits.push((i, i + query.len()));
            i += query.len();
        } else {
            i += 1;
        }
    }
    hits
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stamps {
    /// As written: [9.3]
    Keep,
    /// As minutes and seconds at the project's tempo: [0:16]
    Times,
    /// Left out.
    None,
}

/// Seconds from the song's start to `tick` at the project's tempo (tempo automation not followed).
pub fn seconds_at(song: &Song, tick: i64) -> f64 {
    if song.bpm > 0.0 { tick as f64 / PPQ as f64 * 60.0 / song.bpm } else { 0.0 }
}

/// The notes as a text file: the project's title and author on top when it has them, then the text (LF breaks).
pub fn export_text(song: &Song, stamps: Stamps) -> String {
    let mut out = String::new();
    if !song.info.title.is_empty() {
        out.push_str(&song.info.title);
        out.push('\n');
    }
    if !song.info.author.is_empty() {
        out.push_str(&song.info.author);
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    let text = &song.info.comments;
    let lines = parse(text);
    for (i, line) in lines.iter().enumerate() {
        let mut raw = text[line.begin..line.end].trim_end_matches('\r').to_string();
        if line.stamped && stamps != Stamps::Keep {
            raw = text[line.body_begin..line.end].trim_end_matches('\r').to_string();
            if stamps == Stamps::Times {
                let seconds = (seconds_at(song, tick_of(song, line.bar, line.beat)) + 1.0e-6).floor() as i64;
                let time = format!("[{}:{:02}]", seconds / 60, seconds % 60);
                raw = if raw.is_empty() { time } else { format!("{time} {raw}") };
            }
        }
        out.push_str(&raw);
        if i + 1 < lines.len() {
            out.push('\n');
        }
    }
    if out.is_empty() || !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// How many words the notes hold (positions and headings not counted): the panel's footer.
pub fn word_count(text: &str) -> i32 {
    let mut words = 0;
    for line in parse(text) {
        if line.section {
            continue;
        }
        let mut inside = false;
        for c in line.body.bytes() {
            let space = c == b' ' || c == b'\t' || c == b'\r';
            if !space && !inside {
                words += 1;
            }
            inside = !space;
        }
    }
    words
}

// --- the panel's editor helpers ------------------------------------------------------------------

/// CRLF / CR become LF (what the editor's text means).
pub fn normalised(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The byte offset of every line's first character (the margin's rows).
pub fn line_start_chars(text: &str) -> Vec<usize> {
    let mut out = vec![0];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            out.push(i + 1);
        }
    }
    out
}

/// The line the caret is on.
pub fn caret_line(line_starts: &[usize], caret: usize) -> i32 {
    let mut line = 0;
    for (i, start) in line_starts.iter().enumerate() {
        if caret >= *start {
            line = i as i32;
        }
    }
    line
}

/// What "Section" inserts: a heading on its own line, before the caret's line when that line has text, else in its
/// place. Returns the caret position to insert at and the text.
pub fn section_insertion(text: &str, lines: &[Line], line_starts: &[usize], caret: usize, name: &str) -> (usize, String) {
    let at = caret_line(line_starts, caret) as usize;
    let start = line_starts.get(at).copied().unwrap_or(text.len());
    let empty = at < lines.len() && lines[at].body.is_empty() && !lines[at].stamped;
    let heading = format!("[{name}]");
    (start, if empty { heading } else { heading + "\n" })
}

/// The search's hits in the editor's text.
pub fn search_hits(text: &str, query: &str) -> Vec<(usize, usize)> {
    if query.is_empty() { Vec::new() } else { find(text, query) }
}

/// The next hit's index, wrapping in both directions.
pub fn next_hit(hit: i32, count: usize, step: i32) -> i32 {
    if count == 0 {
        return hit;
    }
    (hit + step + count as i32) % count as i32
}

/// The footer: (lines with words that are not headings, words).
pub fn footer_counts(lines: &[Line], text: &str) -> (i32, i32) {
    let written = lines.iter().filter(|l| !l.body.is_empty() && !l.section).count() as i32;
    (written, word_count(text))
}

/// What reaches the project: the editor's text without its trailing blanks.
pub fn commit_text(editor_text: &str) -> String {
    normalised(editor_text).trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s
    }

    #[test]
    fn parses_positions_and_headings() {
        let lines = parse("[9] Chorus words\n[12.3] a line\n[Chorus]\n[12]\nplain");
        assert_eq!(lines.len(), 5);
        assert!(lines[0].stamped && lines[0].bar == 9 && lines[0].beat == 1);
        assert_eq!(lines[0].body, "Chorus words");
        assert_eq!(lines[0].body_begin, 4);
        assert!(lines[1].stamped && lines[1].bar == 12 && lines[1].beat == 3);
        assert!(lines[2].section && lines[2].title == "Chorus" && !lines[2].stamped);
        assert!(lines[3].stamped && !lines[3].section); // "[12]" alone is a position, not a heading
        assert_eq!(lines[4].body, "plain");
        assert_eq!(parse("").len(), 1);
    }

    #[test]
    fn positions_map_to_ticks_and_back() {
        let s = song();
        let bar = s.bar_ticks();
        assert_eq!(tick_of(&s, 1, 1), 0);
        assert_eq!(tick_of(&s, 3, 1), 2 * bar);
        assert_eq!(tick_of(&s, 1, 2), PPQ as i64);
        assert_eq!(bar_beat_of(&s, 2 * bar + PPQ as i64), (3, 2));
        assert_eq!(stamp_text(9, 1), "[9]");
        assert_eq!(stamp_text(9, 3), "[9.3]");
        assert_eq!(line_at(&parse("a\nb\nc"), 2), 1);
    }

    #[test]
    fn headings_jump_to_markers_and_the_playing_line() {
        let mut s = song();
        let mut m = Marker::default();
        m.tick = 4 * s.bar_ticks();
        m.name = "Chorus".into();
        s.add_marker(m);
        let text = "[9] one\n[Chorus]\ntwo";
        let lines = parse(&text);
        assert_eq!(jump_tick(&s, &lines[0]), Some(8 * s.bar_ticks()));
        assert_eq!(jump_tick(&s, &lines[1]), Some(4 * s.bar_ticks()));
        assert_eq!(jump_tick(&s, &lines[2]), None);
        assert_eq!(current_line(&s, &lines, 0), -1);
        assert_eq!(current_line(&s, &lines, 5 * s.bar_ticks()), 1);
        assert_eq!(current_line(&s, &lines, 100 * s.bar_ticks()), 0);
        assert_eq!(marker_name(&lines[1], 1), "Chorus");
        assert_eq!(marker_name(&lines[2], 2), "two");
        assert_eq!(marker_name(&parse("")[0], 0), "Line 1");
    }

    #[test]
    fn long_marker_names_are_cut_at_a_blank() {
        let text = "one two three four five six seven eight nine ten";
        let name = marker_name(&parse(text)[0], 0);
        assert!(name.len() <= 40);
        assert!(!name.ends_with(' '));
        // multibyte text is never cut inside a character
        let long = "é".repeat(30);
        let name = marker_name(&parse(&long)[0], 0);
        assert!(name.len() <= 40 && name.chars().all(|c| c == 'é'));
    }

    #[test]
    fn stamps_go_on_and_off() {
        let text = "head\n[4] line\nend";
        assert_eq!(with_stamp(text, 1, 7, 2), "head\n[7.2] line\nend");
        assert_eq!(with_stamp(text, 2, 7, 2), "head\n[4] line\n[7.2] end");
        assert_eq!(without_stamp(text, 1), "head\nline\nend");
        assert_eq!(without_stamp(text, 0), text);
        assert_eq!(with_stamp(text, 9, 1, 1), text);
    }

    #[test]
    fn marker_at_playhead_stamps_once() {
        let mut s = song();
        s.info.comments = "first line\nsecond line".into();
        let tick = s.bar_ticks() + PPQ as i64;
        assert!(mark_at_playhead(&mut s, 1, tick));
        assert_eq!(s.info.comments, "first line\n[2.2] second line");
        assert_eq!(s.markers_ref().len(), 1);
        assert_eq!(s.markers_ref()[0].name, "second line");
        // the same place again: no second marker
        assert!(mark_at_playhead(&mut s, 1, tick));
        assert_eq!(s.markers_ref().len(), 1);
        assert!(!mark_at_playhead(&mut s, 9, tick));
    }

    #[test]
    fn search_is_case_insensitive_and_non_overlapping() {
        assert_eq!(find("Abc abc ABC", "abc"), vec![(0, 3), (4, 7), (8, 11)]);
        assert_eq!(find("aaaa", "aa"), vec![(0, 2), (2, 4)]);
        assert_eq!(find("x", ""), Vec::<(usize, usize)>::new());
        assert_eq!(search_hits("x", ""), Vec::new());
        assert_eq!(next_hit(0, 3, 1), 1);
        assert_eq!(next_hit(2, 3, 1), 0);
        assert_eq!(next_hit(0, 3, -1), 2);
        assert_eq!(next_hit(-1, 3, 1), 0);
    }

    #[test]
    fn export_keeps_times_or_drops_stamps() {
        let mut s = song();
        s.info.title = "T".into();
        s.info.author = "A".into();
        s.info.comments = "[3] line\nplain".into();
        let text = export_text(&s, Stamps::Keep);
        assert!(text.starts_with("T\nA\n\n[3] line\nplain\n"));
        assert!(export_text(&s, Stamps::None).contains("\nline\nplain\n"));
        let timed = export_text(&s, Stamps::Times);
        assert!(timed.contains("[0:") && timed.contains(" line"));
        // 2 bars at 120 BPM = 4 s
        assert_eq!(seconds_at(&s, 2 * s.bar_ticks()), 4.0);
    }

    #[test]
    fn word_count_skips_positions_and_headings() {
        assert_eq!(word_count("[Chorus]\n[3] one two\nthree"), 3);
        assert_eq!(word_count(""), 0);
    }

    #[test]
    fn panel_helpers() {
        let text = normalised("a\r\nbc\r\n");
        assert_eq!(text, "a\nbc\n");
        let starts = line_start_chars(&text);
        assert_eq!(starts, vec![0, 2, 5]);
        assert_eq!(caret_line(&starts, 0), 0);
        assert_eq!(caret_line(&starts, 3), 1);
        assert_eq!(caret_line(&starts, 99), 2);
        let lines = parse(&text);
        // an empty caret line gets the heading in its place, a line with text gets it before
        assert_eq!(section_insertion(&text, &lines, &starts, 5, "Chorus"), (5, "[Chorus]".to_string()));
        assert_eq!(section_insertion(&text, &lines, &starts, 0, "Verse"), (0, "[Verse]\n".to_string()));
        assert_eq!(footer_counts(&lines, &text), (2, 2));
        assert_eq!(commit_text("a\nb  \n\n"), "a\nb");
    }
}
