//! ADR, automated dialogue replacement: the cue list, its CSV import / export, the takes of each
//! cue, the comp, and the cue signals (streamer, punch, beeps).
//! Port of `src/core/Adr.cpp`.

use crate::videotime;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct AdrTake {
    pub number: i32, // T1, T2 …
    pub name: String,
    pub clip: u64, // the uid of its audio clip on the Playlist
    pub rating: i32,
    pub circled: bool,
    pub note: String,
    pub aligned: bool,
}

// One part of the comp: from `from` to `to` (song seconds) the cue plays take `take` (its number)
#[derive(Clone, Debug, PartialEq, Default)]
pub struct AdrCompPart {
    pub from: f64,
    pub to: f64,
    pub take: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Todo,
    Recorded,
    Approved,
    Omit,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct AdrCue {
    pub id: String,
    pub r#in: f64,
    pub out: f64,
    pub character: String,
    pub line: String,
    pub notes: String,
    pub status: Status,
    pub takes: Vec<AdrTake>,
    pub comp: Vec<AdrCompPart>,
    pub comp_clips: Vec<u64>,
    pub selected: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AdrSettings {
    pub pre_roll: f64,
    pub post_roll: f64,
    pub beeps: bool,
    pub beep_frequency: f64,
    pub streamer: bool,
    pub streamer_length: f64,
    pub streamer_colour: u32,
    pub punch: bool,
    pub cycle: bool,
    pub guide_insert: i32,
    pub headphone_output: i32,
    pub record_insert: i32,
    pub take_track: i32,
}

impl Default for AdrSettings {
    fn default() -> Self {
        Self {
            pre_roll: 3.0,
            post_roll: 1.0,
            beeps: true,
            beep_frequency: 1000.0,
            streamer: true,
            streamer_length: 2.0,
            streamer_colour: 0xFFFF_FFFF,
            punch: true,
            cycle: false,
            guide_insert: -1,
            headphone_output: -1,
            record_insert: -1,
            take_track: -1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct AdrSession {
    pub cues: Vec<AdrCue>,
    pub settings: AdrSettings,
    pub current: i32,
}

fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

fn trim(s: &str) -> &str {
    s.trim()
}

fn csv_field(s: &str) -> String {
    if !s.contains([',', '"', '\n', '\r']) {
        return s.to_string();
    }
    let mut out = String::from("\"");
    for c in s.chars() {
        if c == '"' {
            out.push('"');
        }
        out.push(c);
    }
    out.push('"');
    out
}

// Splits CSV text into rows of fields (RFC 4180 quoting) with separator `sep`
fn parse_rows(text: &str, sep: char) -> Vec<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut any = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if quoted {
            if c == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    field.push('"');
                    i += 1;
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            i += 1;
            continue;
        }
        if c == '"' {
            quoted = true;
            any = true;
        } else if c == sep {
            row.push(std::mem::take(&mut field));
            any = true;
        } else if c == '\n' || c == '\r' {
            if c == '\r' && i + 1 < chars.len() && chars[i + 1] == '\n' {
                i += 1;
            }
            if any || !field.is_empty() {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            row.clear();
            field.clear();
            any = false;
        } else {
            field.push(c);
            any = true;
        }
        i += 1;
    }
    if any || !field.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn parse_f64(s: &str) -> Option<f64> {
    // C strtod accepts a leading '+', Rust's parser does not.
    if let Some(rest) = s.strip_prefix('+') {
        return rest.parse::<f64>().ok();
    }
    s.parse::<f64>().ok()
}

fn parse_time(s: &str, rate: &videotime::Rate, start_timecode: f64) -> Option<f64> {
    let t = trim(s);
    if t.is_empty() {
        return None;
    }
    // timecode (has a separator after the first field) or plain seconds ("12.5" / "12,5")
    if t.contains([':', ';']) {
        if let Some(tc) = videotime::parse_seconds(t, rate) {
            return Some(tc - start_timecode);
        }
        return None;
    }
    let n = t.replace(',', ".");
    parse_f64(&n)
}

pub fn status_name(s: Status) -> &'static str {
    match s {
        Status::Todo => "To do",
        Status::Recorded => "Recorded",
        Status::Approved => "Approved",
        Status::Omit => "Omit",
    }
}

pub fn status_from_name(s: &str) -> Option<Status> {
    let l = lower(trim(s));
    match l.as_str() {
        "to do" | "todo" | "" => Some(Status::Todo),
        "recorded" | "done" => Some(Status::Recorded),
        "approved" | "ok" => Some(Status::Approved),
        "omit" | "omitted" | "cut" => Some(Status::Omit),
        _ => None,
    }
}

pub fn next_id(cues: &[AdrCue]) -> String {
    if cues.is_empty() {
        return "1".to_string();
    }
    // the last id's trailing number + 1, keeping its width and prefix
    let mut best = String::new();
    let mut best_value: i64 = -1;
    for c in cues {
        let bytes = c.id.as_bytes();
        let mut i = bytes.len();
        while i > 0 && bytes[i - 1].is_ascii_digit() {
            i -= 1;
        }
        if i == bytes.len() {
            continue;
        }
        let v: i64 = c.id[i..].parse().unwrap_or(0);
        if v >= best_value {
            best_value = v;
            best = c.id.clone();
        }
    }
    if best_value < 0 {
        return (cues.len() + 1).to_string();
    }
    let bytes = best.as_bytes();
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    let width = best.len() - i;
    let mut digits = (best_value + 1).to_string();
    while digits.len() < width {
        digits.insert(0, '0');
    }
    let mut id = format!("{}{}", &best[..i], digits);
    // (never a duplicate)
    while cues.iter().any(|c| c.id == id) {
        id.push('b');
    }
    id
}

pub fn take_name(cue: &AdrCue, number: i32) -> String {
    let clean = |s: &str| -> String {
        let mut out = String::new();
        for c in s.chars() {
            if c == ' ' || c == '\t' {
                out.push('-');
            } else if !"\\/:*?\"<>|".contains(c) && (c as u32) >= 32 {
                out.push(c);
            }
        }
        out
    };
    let mut name = clean(if cue.id.is_empty() { "cue" } else { &cue.id });
    if !cue.character.is_empty() {
        name += "_";
        name += &clean(&cue.character);
    }
    name + "_T" + &number.to_string()
}

pub fn next_take_number(cue: &AdrCue) -> i32 {
    let mut n = 0;
    for t in &cue.takes {
        n = n.max(t.number);
    }
    n + 1
}

pub fn sort_by_time(cues: &mut [AdrCue]) {
    cues.sort_by(|a, b| a.r#in.partial_cmp(&b.r#in).unwrap_or(std::cmp::Ordering::Equal));
}

pub fn cue_at(cues: &[AdrCue], t: f64) -> i32 {
    for (i, c) in cues.iter().enumerate() {
        if t >= c.r#in && t < c.out {
            return i as i32;
        }
    }
    -1
}

pub fn to_csv(cues: &[AdrCue], rate: &videotime::Rate, start_timecode: f64) -> String {
    let mut out = String::from("Cue,In,Out,Character,Line,Notes,Status\r\n");
    for c in cues {
        out += &format!(
            "{},{},{},{},{},{},{}\r\n",
            csv_field(&c.id),
            videotime::format_seconds(c.r#in + start_timecode, rate),
            videotime::format_seconds(c.out + start_timecode, rate),
            csv_field(&c.character),
            csv_field(&c.line),
            csv_field(&c.notes),
            status_name(c.status)
        );
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct CsvResult {
    pub cues: Vec<AdrCue>,
    pub skipped: i32,
    pub error: String,
}

pub fn from_csv(input: &str, rate: &videotime::Rate, start_timecode: f64) -> CsvResult {
    let mut r = CsvResult::default();
    let mut text = input;
    if text.as_bytes().len() >= 3
        && text.as_bytes()[0] == 0xEF
        && text.as_bytes()[1] == 0xBB
        && text.as_bytes()[2] == 0xBF
    {
        text = &text[3..];
    }
    // the separator: the one the header line has most of
    let first_line = match text.find(['\r', '\n']) {
        Some(i) => &text[..i],
        None => text,
    };
    let mut sep = ',';
    let mut most = 0usize;
    for s in [',', ';', '\t'] {
        let n = first_line.chars().filter(|&c| c == s).count();
        if n > most {
            most = n;
            sep = s;
        }
    }
    let rows = parse_rows(text, sep);
    if rows.is_empty() {
        r.error = "empty".to_string();
        return r;
    }
    let (mut c_id, mut c_in, mut c_out, mut c_char, mut c_line, mut c_notes, mut c_status) =
        (-1i32, -1i32, -1i32, -1i32, -1i32, -1i32, -1i32);
    for (i, h) in rows[0].iter().enumerate() {
        let h = lower(trim(h));
        let i = i as i32;
        match h.as_str() {
            "cue" | "id" | "cue id" | "#" | "number" => c_id = i,
            "in" | "start" | "tc in" | "timecode in" | "time in" => c_in = i,
            "out" | "end" | "tc out" | "timecode out" | "time out" => c_out = i,
            "character" | "role" | "actor" | "speaker" => c_char = i,
            "line" | "dialogue" | "dialog" | "text" => c_line = i,
            "notes" | "note" | "comment" | "comments" => c_notes = i,
            "status" => c_status = i,
            _ => {}
        }
    }
    if c_in < 0 {
        r.error = "no In column".to_string();
        return r;
    }
    let at = |row: &[String], c: i32| -> String {
        if c >= 0 && (c as usize) < row.len() {
            row[c as usize].clone()
        } else {
            String::new()
        }
    };
    for row in rows.iter().skip(1) {
        let input = parse_time(&at(row, c_in), rate, start_timecode);
        let input = match input {
            Some(v) if v >= 0.0 => v,
            _ => {
                r.skipped += 1;
                continue;
            }
        };
        let mut c = AdrCue { r#in: input, ..Default::default() };
        let out = parse_time(&at(row, c_out), rate, start_timecode);
        c.out = match out {
            Some(o) if o > c.r#in => o,
            _ => c.r#in + 2.0,
        };
        c.id = trim(&at(row, c_id)).to_string();
        if c.id.is_empty() {
            c.id = next_id(&r.cues);
        }
        c.character = trim(&at(row, c_char)).to_string();
        c.line = at(row, c_line);
        c.notes = at(row, c_notes);
        c.status = status_from_name(&at(row, c_status)).unwrap_or(Status::Todo);
        r.cues.push(c);
    }
    r
}

pub fn beep_times(input: f64) -> Vec<f64> {
    vec![input - 3.0, input - 2.0, input - 1.0]
}

pub const BEEP_LENGTH: f64 = 0.04; // 40 ms (one frame at 25 fps)

pub fn render_beep(sample_rate: f64, frequency: f64, length: f64) -> Vec<f32> {
    let n = (1.0f64).max((length * sample_rate).round()) as usize;
    let fade = std::cmp::max(1, (0.002 * sample_rate) as usize);
    let mut out = vec![0f32; n];
    const TWO_PI: f64 = 6.283185307179586;
    for i in 0..n {
        let mut g = 0.5; // −6 dBFS
        if i < fade {
            g *= i as f64 / fade as f64;
        }
        if n - 1 - i < fade {
            g *= (n - 1 - i) as f64 / fade as f64;
        }
        out[i] = (g * (TWO_PI * frequency * i as f64 / sample_rate).sin()) as f32;
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Signals {
    pub streamer: Option<f64>,
    pub punch: bool,
    pub in_line: bool,
}

pub fn signals_at(cue: &AdrCue, settings: &AdrSettings, t: f64, frame_seconds: f64) -> Signals {
    let mut s = Signals::default();
    if settings.streamer
        && settings.streamer_length > 0.0
        && t >= cue.r#in - settings.streamer_length
        && t < cue.r#in
    {
        s.streamer = Some((t - (cue.r#in - settings.streamer_length)) / settings.streamer_length);
    }
    s.punch = settings.punch && t >= cue.r#in && t < cue.r#in + 2.0 * frame_seconds;
    s.in_line = t >= cue.r#in && t < cue.out;
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct CompSpan {
    pub take: i32,
    pub from: f64,
    pub to: f64,
}

pub fn comp_spans(cue: &AdrCue) -> Vec<CompSpan> {
    let mut out: Vec<CompSpan> = Vec::new();
    let mut parts = cue.comp.clone();
    parts.sort_by(|a, b| a.from.partial_cmp(&b.from).unwrap_or(std::cmp::Ordering::Equal));
    let mut at = cue.r#in;
    let mut push = |take: i32, from: f64, to: f64| {
        let from = from.max(cue.r#in);
        let to = to.min(cue.out);
        if to <= from + 1e-9 || take <= 0 {
            return;
        }
        if let Some(last) = out.last_mut() {
            if last.take == take && (last.to - from).abs() < 1e-9 {
                last.to = to;
                return;
            }
        }
        out.push(CompSpan { take, from, to });
    };
    for p in &parts {
        if p.from > at {
            push(cue.selected, at, p.from);
        }
        push(p.take, at.max(p.from), p.to);
        at = at.max(p.to);
    }
    if at < cue.out {
        push(cue.selected, at, cue.out);
    }
    out
}

pub fn set_comp_range(cue: &mut AdrCue, from: f64, to: f64, take: i32) {
    let from = from.max(cue.r#in);
    let to = to.min(cue.out);
    if to <= from {
        return;
    }
    let mut out: Vec<AdrCompPart> = Vec::new();
    for p in &cue.comp {
        if p.to <= from || p.from >= to {
            out.push(p.clone());
            continue;
        }
        if p.from < from {
            out.push(AdrCompPart { from: p.from, to: from, take: p.take });
        }
        if p.to > to {
            out.push(AdrCompPart { from: to, to: p.to, take: p.take });
        }
    }
    out.push(AdrCompPart { from, to, take });
    out.sort_by(|a, b| a.from.partial_cmp(&b.from).unwrap_or(std::cmp::Ordering::Equal));
    // neighbours of the same take merge
    let mut merged: Vec<AdrCompPart> = Vec::new();
    for p in out {
        if let Some(last) = merged.last_mut() {
            if last.take == p.take && (last.to - p.from).abs() < 1e-9 {
                last.to = p.to;
                continue;
            }
        }
        merged.push(p);
    }
    cue.comp = merged;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(id: &str, in_: f64, out: f64) -> AdrCue {
        AdrCue { id: id.to_string(), r#in: in_, out, ..Default::default() }
    }

    #[test]
    fn video174d_adr_cues_names_csv() {
        let mut cues: Vec<AdrCue> = Vec::new();
        assert_eq!(next_id(&cues), "1");
        let mut a = cue("SC1-09", 12.0, 14.52);
        a.character = "Dr. Silva".to_string();
        a.line = "Say \"hello\", then go".to_string();
        a.notes = "softer".to_string();
        cues.push(a.clone());
        assert_eq!(next_id(&cues), "SC1-10");
        assert_eq!(take_name(&a, 3), "SC1-09_Dr.-Silva_T3");
        assert_eq!(next_take_number(&a), 1);
        a.takes.push(AdrTake { number: 4, name: "x".into(), ..Default::default() });
        assert_eq!(next_take_number(&a), 5);
        let mut b = cue("101", 2.0, 3.0);
        b.status = Status::Approved;
        cues.push(b);
        sort_by_time(&mut cues);
        assert_eq!(cues[0].id, "101");
        assert_eq!(cue_at(&cues, 13.0), 1);
        assert_eq!(cue_at(&cues, 5.0), -1);
        // CSV round trip at 25 fps from 01:00:00:00
        let rate = videotime::rate_at(2);
        let csv = to_csv(&cues, &rate, 3600.0);
        assert!(csv.contains("101,01:00:02:00,01:00:03:00,,,,Approved"));
        assert!(csv.contains("\"Say \"\"hello\"\", then go\""));
        let back = from_csv(&csv, &rate, 3600.0);
        assert!(back.error.is_empty() && back.cues.len() == 2 && back.skipped == 0);
        assert_eq!(back.cues[1].line, a.line);
        assert_eq!(back.cues[1].character, "Dr. Silva");
        assert!((back.cues[1].r#in - 12.0).abs() < 1e-6);
        assert!((back.cues[1].out - 14.52).abs() < 1e-6);
        assert_eq!(back.cues[0].status, Status::Approved);
        // other spreadsheets: semicolons, a BOM, other column names and order, seconds, a row without In
        let other = from_csv(
            "\u{feff}Role;Dialogue;Start;End\r\nAna;Oi;5,5;7\r\nBia;Tchau;;\r\nCaio;Hum;9;8\r\n",
            &rate,
            0.0,
        );
        assert!(other.error.is_empty() && other.cues.len() == 2 && other.skipped == 1);
        assert_eq!(other.cues[0].character, "Ana");
        assert!((other.cues[0].r#in - 5.5).abs() < 1e-9);
        assert!((other.cues[0].out - 7.0).abs() < 1e-9);
        assert_eq!(other.cues[0].id, "1");
        assert_eq!(other.cues[1].id, "2");
        assert!((other.cues[1].out - 11.0).abs() < 1e-9); // (Out before In: In + 2 s)
        assert!(!from_csv("a,b\n1,2\n", &rate, 0.0).error.is_empty());
    }

    #[test]
    fn video174d_adr_signals_and_comp() {
        let mut c = cue("", 10.0, 12.0);
        let s = AdrSettings::default();
        let beeps = beep_times(c.r#in);
        assert_eq!(beeps.len(), 3);
        assert_eq!(beeps[0], 7.0);
        assert_eq!(beeps[2], 9.0);
        let tone = render_beep(48000.0, 1000.0, BEEP_LENGTH);
        assert_eq!(tone.len(), 1920);
        assert!(tone[0].abs() < 1e-6);
        assert!(tone[480 + 12].abs() > 0.2);
        assert!(signals_at(&c, &s, 7.9, 0.04).streamer.is_none());
        assert!((signals_at(&c, &s, 9.0, 0.04).streamer.unwrap() - 0.5).abs() < 1e-9);
        assert!(signals_at(&c, &s, 10.02, 0.04).punch && !signals_at(&c, &s, 10.1, 0.04).punch);
        assert!(signals_at(&c, &s, 11.0, 0.04).in_line && !signals_at(&c, &s, 12.0, 0.04).in_line);
        // comp: take 1 plays, take 3 from 10.5 to 11, take 2 from 11.5 on
        c.selected = 1;
        set_comp_range(&mut c, 10.5, 11.0, 3);
        set_comp_range(&mut c, 11.5, 13.0, 2);
        let mut spans = comp_spans(&c);
        assert_eq!(spans.len(), 4);
        assert_eq!(spans[0].take, 1);
        assert_eq!(spans[1].take, 3);
        assert_eq!(spans[2].take, 1);
        assert_eq!(spans[3].take, 2);
        assert_eq!(spans[3].to, 12.0);
        // a range over the same take's neighbour merges; over another cuts it
        set_comp_range(&mut c, 10.8, 11.6, 3);
        spans = comp_spans(&c);
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[1].take, 3);
        assert!((spans[1].from - 10.5).abs() < 1e-9);
        assert!((spans[1].to - 11.6).abs() < 1e-9);
        assert_eq!(spans[2].take, 2);
        assert!((spans[2].from - 11.6).abs() < 1e-9);
    }
}
