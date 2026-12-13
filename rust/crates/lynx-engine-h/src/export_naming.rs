//! Wildcards in the export file name. Port of `src/core/ExportNaming.h` (issue #215, round 190ng).
//!
//! The names follow REAPER's render wildcards: `$project_$year-$month-$day` -> `MySong_2026-11-19`. Stems keep
//! `$track` / `$insert` for the per-stem files; every resolved name is made safe for Windows, macOS and Linux.

pub const DEFAULT_TEMPLATE: &str = "$project";

/// One wildcard the Export window offers: the token, the English meaning and an example value.
pub struct Wildcard {
    pub token: &'static str,
    pub meaning: &'static str,
    pub example: &'static str,
}

pub const WILDCARDS: &[Wildcard] = &[
    Wildcard { token: "$project", meaning: "Project name", example: "MySong" },
    Wildcard { token: "$date", meaning: "Date (year-month-day)", example: "2026-11-19" },
    Wildcard { token: "$year", meaning: "Year", example: "2026" },
    Wildcard { token: "$year2", meaning: "Year, two digits", example: "26" },
    Wildcard { token: "$month", meaning: "Month (01-12)", example: "11" },
    Wildcard { token: "$monthname", meaning: "Month name", example: "November" },
    Wildcard { token: "$day", meaning: "Day of the month", example: "19" },
    Wildcard { token: "$time", meaning: "Time (hours-minutes)", example: "21-35" },
    Wildcard { token: "$hour", meaning: "Hour (00-23)", example: "21" },
    Wildcard { token: "$minute", meaning: "Minute", example: "35" },
    Wildcard { token: "$second", meaning: "Second", example: "07" },
    Wildcard { token: "$bpm", meaning: "Tempo (BPM)", example: "128" },
    Wildcard { token: "$key", meaning: "Project key", example: "A minor" },
    Wildcard { token: "$samplerate", meaning: "Sample rate (Hz)", example: "48000" },
    Wildcard { token: "$sampleratekhz", meaning: "Sample rate (kHz)", example: "48" },
    Wildcard { token: "$bitdepth", meaning: "Bit depth or bitrate", example: "24bit" },
    Wildcard { token: "$format", meaning: "Format", example: "WAV" },
    Wildcard { token: "$track", meaning: "Stem name (mixer track or channel; Master for one file)", example: "Master" },
    Wildcard { token: "$insert", meaning: "Mixer track of the stem (same as $track)", example: "Master" },
    Wildcard { token: "$pattern", meaning: "Current pattern", example: "Pattern 1" },
    Wildcard { token: "$take", meaning: "Take: the first number not used yet in the folder", example: "3" },
];

/// What the wildcards stand for in one export.
pub struct Context {
    pub project: String,
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
    pub second: i32,
    pub bpm: f64,
    pub key: String,
    pub sample_rate: i32,
    pub bit_depth: String,
    pub format: String,
    pub track: String,
    pub pattern: String,
    /// `$take`: true when a file of that resolved name (without extension) already exists; `None` = take 1.
    pub exists: Option<Box<dyn Fn(&str) -> bool>>,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            project: "Untitled".to_owned(),
            year: 2000,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            bpm: 120.0,
            key: String::new(),
            sample_rate: 44100,
            bit_depth: String::new(),
            format: "WAV".to_owned(),
            track: "Master".to_owned(),
            pattern: String::new(),
            exists: None,
        }
    }
}

pub fn two_digits(v: i32) -> String {
    let s = (v.max(0)).to_string();
    if s.len() < 2 { format!("0{s}") } else { s }
}

pub fn bpm_text(bpm: f64) -> String {
    let hundredths = (bpm * 100.0 + 0.5) as i64;
    let mut s = (hundredths / 100).to_string();
    let frac = hundredths % 100;
    if frac != 0 {
        s.push('.');
        s.push_str(&two_digits(frac as i32));
        if s.ends_with('0') {
            s.pop();
        }
    }
    s
}

pub fn month_name(month: i32) -> String {
    const NAMES: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
        "November", "December",
    ];
    if (1..=12).contains(&month) { NAMES[(month - 1) as usize].to_owned() } else { String::new() }
}

/// The sample rate in kHz as people write it: 44.1, 48, 88.2, 96; no trailing zeros.
pub fn khz_text(hz: i32) -> String {
    let mut s = (hz / 1000).to_string();
    let frac = hz % 1000;
    if frac > 0 {
        let mut digits = (1000 + frac).to_string()[1..].to_owned();
        while digits.ends_with('0') {
            digits.pop();
        }
        s.push('.');
        s.push_str(&digits);
    }
    s
}

/// The value of `token` (without `$`), or `false` when it is not a wildcard. `take` is the take number to use.
pub fn value_of(token: &str, c: &Context, take: i32) -> Option<String> {
    Some(match token {
        "project" => c.project.clone(),
        "date" => format!("{}-{}-{}", c.year, two_digits(c.month), two_digits(c.day)),
        "year" => c.year.to_string(),
        "year2" => two_digits(c.year % 100),
        "month" => two_digits(c.month),
        "monthname" => month_name(c.month),
        "day" => two_digits(c.day),
        "time" => format!("{}-{}", two_digits(c.hour), two_digits(c.minute)),
        "hour" => two_digits(c.hour),
        "minute" => two_digits(c.minute),
        "second" => two_digits(c.second),
        "bpm" => bpm_text(c.bpm),
        "key" => c.key.clone(),
        "samplerate" => c.sample_rate.to_string(),
        "sampleratekhz" => khz_text(c.sample_rate),
        "bitdepth" => c.bit_depth.clone(),
        "format" => c.format.clone(),
        "track" | "insert" => c.track.clone(),
        "pattern" => c.pattern.clone(),
        "take" => take.to_string(),
        _ => return None,
    })
}

pub fn is_token_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
}

/// `text` with every wildcard replaced; the longest wildcard after a `$` wins ("$year2" before "$year"),
/// "$$" is a "$"; anything else stays as typed. `keep`: wildcards left as they are (the stems' "$track").
pub fn substitute(text: &str, c: &Context, take: i32, keep: &[&str]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '$' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        if i + 1 < chars.len() && chars[i + 1] == '$' {
            out.push('$');
            i += 2;
            continue;
        }
        let mut end = i + 1;
        while end < chars.len() && is_token_char(chars[end]) {
            end += 1;
        }
        let mut done = false;
        let mut len = end - i - 1;
        while len > 0 && !done {
            let lower: String = chars[i + 1..i + 1 + len].iter().map(|ch| ch.to_ascii_lowercase()).collect();
            if let Some(value) = value_of(&lower, c, take) {
                let kept = keep.iter().any(|k| k.trim_start_matches('$') == lower);
                if kept {
                    out.extend(&chars[i..i + len + 1]);
                } else {
                    out.push_str(&value);
                }
                i += len + 1;
                done = true;
            }
            len -= 1;
        }
        if !done {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// A name every file system takes: illegal and control characters become `_`, no spaces or dots at the end,
/// no Windows device name, at most 180 bytes (cut on a UTF-8 boundary), never empty ("Untitled").
pub fn sanitise(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|ch| if "<>:\"/\\|?*".contains(ch) || (ch as u32) < 32 || ch == '\u{7f}' { '_' } else { ch })
        .collect();
    while clean.starts_with(' ') {
        clean.remove(0);
    }
    if clean.len() > 180 {
        let mut cut = 180;
        let bytes = clean.as_bytes();
        while cut > 0 && (bytes[cut] & 0xC0) == 0x80 {
            cut -= 1;
        }
        clean.truncate(cut);
    }
    while clean.ends_with(' ') || clean.ends_with('.') {
        clean.pop();
    }
    if clean.is_empty() {
        return "Untitled".to_owned();
    }
    let stem = clean.split('.').next().unwrap_or("").to_ascii_uppercase();
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
        "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED.contains(&stem.as_str()) {
        return format!("_{clean}");
    }
    clean
}

pub fn has_stem_wildcard(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == '$' && (i == 0 || chars[i - 1] != '$') {
            let mut end = i + 1;
            while end < chars.len() && is_token_char(chars[end]) {
                end += 1;
            }
            let lower: String = chars[i + 1..end].iter().map(|ch| ch.to_ascii_lowercase()).collect();
            if lower.starts_with("track") || lower.starts_with("insert") {
                return true;
            }
            i = end;
            continue;
        }
        i += 1;
    }
    false
}

/// The template split at `/` and `\` (the folders before the file name).
pub fn split_folders(templ: &str) -> Vec<&str> {
    templ.split(['/', '\\']).collect()
}

pub fn has_folders(templ: &str) -> bool {
    templ.contains('/') || templ.contains('\\')
}

fn blank(t: &str) -> bool {
    t.chars().all(|c| c == ' ')
}

fn any_take(t: &str) -> bool {
    t.to_ascii_lowercase().contains("$take")
}

/// The file name (without extension) a template gives, with its folders before it ("BOUNCE/Mixes/MySong").
/// `stems`: "$track" / "$insert" stay in the file's own name for the per-stem files. The take is the first number
/// from 1 whose name (folders included) `c.exists` doesn't report (at most 9999).
pub fn resolve(templ: &str, c: &Context, stems: bool) -> String {
    let mut parts = split_folders(if blank(templ) { DEFAULT_TEMPLATE } else { templ });
    let mut file_template = parts.pop().unwrap_or(DEFAULT_TEMPLATE);
    if blank(file_template) {
        file_template = DEFAULT_TEMPLATE;
    }
    let keep: &[&str] = if stems { &["$track", "$insert"] } else { &[] };
    let build = |take: i32| -> String {
        let mut path = String::new();
        for part in &parts {
            if blank(part) {
                continue;
            }
            let folder = sanitise(&substitute(part, c, take, &[]));
            if folder == "Untitled" && part.chars().all(|ch| ch == '.' || ch == ' ') {
                continue;
            }
            path.push_str(&folder);
            path.push('/');
        }
        path.push_str(&sanitise(&substitute(file_template, c, take, keep)));
        path
    };
    let mut takes = any_take(file_template);
    for part in &parts {
        takes = takes || any_take(part);
    }
    let mut name = build(1);
    if !takes {
        return name;
    }
    for take in 1..10000 {
        name = build(take);
        let exists = match &c.exists {
            Some(f) => f(&name),
            None => false,
        };
        if !exists {
            break;
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    // issues190ng_215_export_name_wildcards
    #[test]
    fn issues190ng_215_export_name_wildcards() {
        let mut c = Context {
            project: "MySong".into(),
            year: 2026,
            month: 11,
            day: 9,
            hour: 7,
            minute: 5,
            second: 3,
            bpm: 128.0,
            key: "A minor".into(),
            sample_rate: 48000,
            bit_depth: "24bit".into(),
            format: "WAV".into(),
            track: "Master".into(),
            pattern: "Verse".into(),
            exists: None,
        };
        assert_eq!(resolve("$project_$year-$month-$day", &c, false), "MySong_2026-11-09");
        assert_eq!(resolve("$project_$format_$samplerate", &c, false), "MySong_WAV_48000");
        assert_eq!(resolve("$date $time", &c, false), "2026-11-09 07-05");
        assert_eq!(resolve("$year2$month$day", &c, false), "261109");
        assert_eq!(resolve("$monthname", &c, false), "November");
        assert_eq!(resolve("$bpm BPM $key", &c, false), "128 BPM A minor");
        c.bpm = 87.5;
        assert_eq!(resolve("$bpm", &c, false), "87.5");
        c.bpm = 140.25;
        assert_eq!(resolve("$bpm", &c, false), "140.25");
        assert_eq!(resolve("$pattern - $bitdepth", &c, false), "Verse - 24bit");
        assert_eq!(resolve("$PROJECT", &c, false), "MySong");
        assert_eq!(resolve("$projectX $unknown $$5", &c, false), "MySongX $unknown $5");
        assert_eq!(resolve("", &c, false), "MySong");
        let seen = RefCell::new(Vec::new());
        c.exists = Some(Box::new(move |n: &str| {
            seen.borrow_mut().push(n.to_owned());
            n == "MySong_Take1" || n == "MySong_Take2"
        }));
        assert_eq!(resolve("$project_Take$take", &c, false), "MySong_Take3");
        assert_eq!(resolve("$project_$track", &c, true), "MySong_$track");
        assert_eq!(resolve("$project_$track", &c, false), "MySong_Master");
        assert!(has_stem_wildcard("x_$track"));
        assert!(has_stem_wildcard("$Insert"));
        assert!(!has_stem_wildcard("$$track"));
        assert!(!has_stem_wildcard("$project"));
        assert_eq!(sanitise("a/b\\c:d*e?f\"g<h>i|j"), "a_b_c_d_e_f_g_h_i_j");
        assert_eq!(sanitise("  name. . "), "name");
        assert_eq!(sanitise("CON"), "_CON");
        assert_eq!(sanitise("nul.mix"), "_nul.mix");
        assert_eq!(sanitise("Concert"), "Concert");
        assert_eq!(sanitise(""), "Untitled");
        assert_eq!(sanitise("..."), "Untitled");
        assert_eq!(sanitise(&"x".repeat(300)).len(), 180);
        assert_eq!(sanitise(&format!("{}é", "x".repeat(179))).len(), 179);
        for w in WILDCARDS {
            assert!(!resolve(w.token, &c, false).contains('$'), "{}", w.token);
        }
    }

    #[test]
    fn folders_and_khz() {
        let c = Context { project: "AC/DC".into(), sample_rate: 44100, ..Context::default() };
        assert_eq!(resolve("BOUNCE/$project", &c, false), "BOUNCE/AC_DC");
        assert_eq!(resolve("/BOUNCE/Mix/$project", &c, false), "BOUNCE/Mix/AC_DC");
        assert_eq!(resolve("../$project", &c, false), "AC_DC");
        assert_eq!(khz_text(44100), "44.1");
        assert_eq!(khz_text(48000), "48");
        assert_eq!(khz_text(88200), "88.2");
        assert_eq!(khz_text(22050), "22.05");
        assert_eq!(khz_text(96000), "96");
    }
}
