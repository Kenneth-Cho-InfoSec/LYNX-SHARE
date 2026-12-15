//! Port of `src/core/ExportNaming.h`: wildcards in an export's file name, the list the window
//! offers, and names that every file system takes.

/// The template used when none is given.
pub const DEFAULT_TEMPLATE: &str = "$project";

/// One wildcard the export window lists: token, its meaning and an example value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Default)]
pub struct Context {
    pub project: String,
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
    pub second: i32,
    pub bpm: f64,
    /// "A minor" (empty: no key set)
    pub key: String,
    pub sample_rate: i32,
    /// "24bit", "320kbps"...
    pub bit_depth: String,
    pub format: String,
    pub track: String,
    pub pattern: String,
    /// `$take`: true when a file of that resolved name (without extension) already exists.
    pub exists: Option<Box<dyn Fn(&str) -> bool>>,
}

impl Context {
    /// A context with the C++ default member values.
    pub fn new() -> Self {
        Self {
            project: "Untitled".to_string(),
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
            format: "WAV".to_string(),
            track: "Master".to_string(),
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
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
        "December",
    ];
    if (1..=12).contains(&month) { NAMES[(month - 1) as usize].to_string() } else { String::new() }
}

/// A sample rate in kHz as people write it (44.1, 48, 88.2...).
pub fn khz_text(hz: i32) -> String {
    let mut s = (hz / 1000).to_string();
    let frac = hz % 1000;
    if frac > 0 {
        let mut digits = (1000 + frac).to_string()[1..].to_string();
        while digits.ends_with('0') {
            digits.pop();
        }
        s.push('.');
        s.push_str(&digits);
    }
    s
}

fn value_of(token: &str, c: &Context, take: i32) -> Option<String> {
    let out = match token {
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
    };
    Some(out)
}

fn is_token_char(ch: u8) -> bool {
    ch.is_ascii_alphanumeric()
}

/// `text` with every wildcard replaced; the longest wildcard after a `$` wins, `$$` is a `$`.
/// `keep` lists wildcards left as they are (the stems' `$track`).
pub fn substitute(text: &str, c: &Context, take: i32, keep: &[&str]) -> String {
    let b = text.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'$' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        if i + 1 < b.len() && b[i + 1] == b'$' {
            out.push(b'$');
            i += 2;
            continue;
        }
        let mut end = i + 1;
        while end < b.len() && is_token_char(b[end]) {
            end += 1;
        }
        let mut done = false;
        let mut len = end.saturating_sub(i + 1);
        while len > 0 && !done {
            let lower = text[i + 1..i + 1 + len].to_ascii_lowercase();
            if let Some(value) = value_of(&lower, c, take) {
                let kept = keep.iter().any(|k| k.trim_start_matches('$').eq_ignore_ascii_case(&lower));
                if kept {
                    out.extend_from_slice(&b[i..i + len + 1]);
                } else {
                    out.extend_from_slice(value.as_bytes());
                }
                i += len + 1;
                done = true;
            }
            len -= 1;
        }
        if !done {
            out.push(b'$');
            i += 1;
        }
    }
    String::from_utf8(out).expect("wildcard substitution keeps UTF-8")
}

fn truncate_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut cut = max;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    &s[..cut]
}

/// A name every file system takes; never empty ("Untitled").
pub fn sanitise(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|ch| {
            if "<>:\"/\\|?*".contains(ch) || (ch as u32) < 32 || ch as u32 == 127 { '_' } else { ch }
        })
        .collect();
    while clean.starts_with(' ') {
        clean.remove(0);
    }
    clean = truncate_utf8(&clean, 180).to_string();
    while clean.ends_with(' ') || clean.ends_with('.') {
        clean.pop();
    }
    if clean.is_empty() {
        return "Untitled".to_string();
    }
    let head = clean.split('.').next().unwrap_or("").to_ascii_uppercase();
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1",
        "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED.contains(&head.as_str()) {
        return format!("_{clean}");
    }
    clean
}

/// True when `text` holds a `$track` / `$insert` wildcard (the stems' name).
pub fn has_stem_wildcard(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'$' && (i == 0 || b[i - 1] != b'$') {
            let mut end = i + 1;
            while end < b.len() && is_token_char(b[end]) {
                end += 1;
            }
            let lower = text[i + 1..end].to_ascii_lowercase();
            if lower.starts_with("track") || lower.starts_with("insert") {
                return true;
            }
            i = end;
        } else {
            i += 1;
        }
    }
    false
}

/// Split a template into its folder parts and file name.
pub fn split_folders(templ: &str) -> Vec<&str> {
    templ.split(['/', '\\']).collect()
}

pub fn has_folders(templ: &str) -> bool {
    templ.contains(['/', '\\'])
}

fn blank(t: &str) -> bool {
    t.trim_matches(' ').is_empty()
}

/// The file name (without extension) a template gives, with its folders before it.
/// `stems`: `$track` / `$insert` stay in the file's own name for the per-stem files.
pub fn resolve(templ: &str, c: &Context, stems: bool) -> String {
    let parts: Vec<&str> = if blank(templ) { vec![DEFAULT_TEMPLATE] } else { split_folders(templ) };
    let file_index = parts.len() - 1;
    let mut file_template = parts[file_index];
    if blank(file_template) {
        file_template = DEFAULT_TEMPLATE;
    }
    let keep: &[&str] = if stems { &["$track", "$insert"] } else { &[] };
    let any_take = |t: &str| t.to_ascii_lowercase().contains("$take");
    let takes = any_take(file_template) || parts[..file_index].iter().any(|p| any_take(p));

    let build = |take: i32| {
        let mut path = String::new();
        for part in &parts[..file_index] {
            if blank(part) {
                continue;
            }
            let folder = sanitise(&substitute(part, c, take, &[]));
            if folder == "Untitled" && part.trim_matches(['.', ' ']).is_empty() {
                continue; // "." / ".." / dots only: never a step out of the export folder
            }
            path.push_str(&folder);
            path.push('/');
        }
        path.push_str(&sanitise(&substitute(file_template, c, take, keep)));
        path
    };

    let mut name = build(1);
    if takes {
        for take in 1..10000 {
            name = build(take);
            let taken = c.exists.as_ref().map(|exists| exists(&name)).unwrap_or(false);
            if !taken {
                break;
            }
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        let mut c = Context::new();
        c.project = "MySong".into();
        c.year = 2026;
        c.month = 11;
        c.day = 9;
        c.hour = 7;
        c.minute = 5;
        c.second = 3;
        c.bpm = 128.0;
        c.key = "A minor".into();
        c.sample_rate = 48000;
        c.bit_depth = "24bit".into();
        c.format = "WAV".into();
        c.track = "Master".into();
        c.pattern = "Verse".into();
        c
    }

    // Port of tests/Issues190ngTests.inc (the export-name wildcards part).
    #[test]
    fn issues190ng_215_export_name_wildcards() {
        let mut c = context();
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
        c.exists = Some(Box::new(|n: &str| n == "MySong_Take1" || n == "MySong_Take2"));
        assert_eq!(resolve("$project_Take$take", &c, false), "MySong_Take3");
        assert_eq!(resolve("$project_$track", &c, true), "MySong_$track");
        assert_eq!(resolve("$project_$track", &c, false), "MySong_Master");
        assert!(has_stem_wildcard("x_$track") && has_stem_wildcard("$Insert"));
        assert!(!has_stem_wildcard("$$track") && !has_stem_wildcard("$project"));
        assert_eq!(sanitise("a/b\\c:d*e?f\"g<h>i|j"), "a_b_c_d_e_f_g_h_i_j");
        assert_eq!(sanitise("  name. . "), "name");
        assert_eq!(sanitise("CON"), "_CON");
        assert_eq!(sanitise("nul.mix"), "_nul.mix");
        assert_eq!(sanitise("Concert"), "Concert");
        assert_eq!(sanitise(""), "Untitled");
        assert_eq!(sanitise("..."), "Untitled");
        assert_eq!(sanitise(&"x".repeat(300)).len(), 180);
        assert_eq!(sanitise(&format!("{}\u{e9}", "x".repeat(179))).len(), 179);
        for w in WILDCARDS {
            assert!(!resolve(w.token, &c, false).contains('$'), "{}", w.token);
        }
    }

    #[test]
    fn default_context_format_is_wav_like_cpp() {
        // ExportNaming.h: Context::format defaults to "WAV" (not "").
        assert_eq!(resolve("$format", &Context::new(), false), "WAV");
    }

    #[test]
    fn folders_and_defaults() {
        let c = context();
        assert_eq!(resolve("BOUNCE/$project_$date", &c, false), "BOUNCE/MySong_2026-11-09");
        assert_eq!(resolve("/BOUNCE/Mixes/$project", &c, false), "BOUNCE/Mixes/MySong");
        assert_eq!(resolve("BOUNCE/", &c, false), "BOUNCE/MySong");
        assert_eq!(khz_text(44100), "44.1");
        assert_eq!(khz_text(48000), "48");
        assert_eq!(khz_text(22050), "22.05");
    }

    // Port of tests/RenderKhz392Tests.inc.
    #[test]
    fn renderkhz392_the_sample_rate_in_khz() {
        assert_eq!(khz_text(44100), "44.1");
        assert_eq!(khz_text(48000), "48");
        assert_eq!(khz_text(88200), "88.2");
        assert_eq!(khz_text(96000), "96");
        assert_eq!(khz_text(176400), "176.4");
        assert_eq!(khz_text(192000), "192");
        assert_eq!(khz_text(22050), "22.05");
        assert_eq!(khz_text(8000), "8");
        assert_eq!(khz_text(11025), "11.025");

        let mut c = Context::new();
        c.project = "Song".into();
        c.sample_rate = 44100;
        assert_eq!(resolve("$project_$sampleratekhz", &c, false), "Song_44.1");
        assert_eq!(resolve("$project_$samplerateKHZ-kHz", &c, false), "Song_44.1-kHz");
        assert_eq!(resolve("$project_$samplerateHz", &c, false), "Song_44100Hz");
        c.sample_rate = 48000;
        assert_eq!(resolve("$sampleratekhz", &c, false), "48");

        let hz = WILDCARDS.iter().position(|w| w.token == "$samplerate");
        let khz = WILDCARDS.iter().position(|w| w.token == "$sampleratekhz");
        assert!(hz.is_some() && khz == hz.map(|i| i + 1));
    }

    // ExportNaming.h `twoDigits` / `monthName` / `bpmText` / `khzText`: the branches the render
    // tests do not reach (negative and wide numbers, out-of-range months, rounding and
    // trailing-zero trimming, rates below 1 kHz and with three-digit fractions).
    #[test]
    fn number_and_text_helpers_match_cpp_edge_cases() {
        assert_eq!((two_digits(-5).as_str(), two_digits(0).as_str(), two_digits(5).as_str()), ("00", "00", "05"));
        assert_eq!((two_digits(10).as_str(), two_digits(123).as_str()), ("10", "123"));
        assert_eq!((month_name(0).as_str(), month_name(13).as_str()), ("", ""));
        assert_eq!((month_name(1).as_str(), month_name(12).as_str()), ("January", "December"));

        assert_eq!(bpm_text(128.0), "128");
        assert_eq!(bpm_text(0.5), "0.5"); // 50 hundredths, the trailing 0 trimmed
        assert_eq!(bpm_text(128.1), "128.1"); // "128.10" -> "128.1"
        assert_eq!(bpm_text(140.25), "140.25");
        assert_eq!(bpm_text(99.999), "100"); // rounds up to the next whole BPM
        assert_eq!(bpm_text(0.0), "0");

        assert_eq!(khz_text(0), "0");
        assert_eq!(khz_text(1), "0.001");
        assert_eq!(khz_text(999), "0.999");
        assert_eq!(khz_text(1000), "1");
        assert_eq!(khz_text(1100), "1.1");
        assert_eq!(khz_text(1005), "1.005");
        assert_eq!(khz_text(44101), "44.101");
    }

    // ExportNaming.h `substitute`: the longest token after "$" wins, "$$" is "$", a lone "$"
    // stays, an unknown token keeps its "$", and `keep` matches case-insensitively.
    #[test]
    fn substitute_longest_token_and_escapes_match_cpp() {
        let c = context();
        assert_eq!(substitute("$year2$year", &c, 1, &[]), "262026");
        assert_eq!(substitute("$PROJECT", &c, 1, &[]), "MySong");
        assert_eq!(substitute("$$$project", &c, 1, &[]), "$MySong");
        assert_eq!(substitute("cost$", &c, 1, &[]), "cost$");
        assert_eq!(substitute("$unknown$year", &c, 1, &[]), "$unknown2026");
        assert_eq!(substitute("$5", &c, 1, &[]), "$5");
        // keep: the token is left exactly as typed, case included; a different token is filled.
        assert_eq!(substitute("$TRACK", &c, 1, &["$track"]), "$TRACK");
        assert_eq!(substitute("$insert", &c, 1, &["$insert"]), "$insert");
        assert_eq!(substitute("$track", &c, 1, &["$insert"]), "Master");
    }

    // ExportNaming.h `sanitise`: control characters are replaced, a reserved device name is
    // checked on the part before the first dot, and a multibyte character is never cut.
    #[test]
    fn sanitise_controls_reserved_and_utf8_boundary_match_cpp() {
        assert_eq!(sanitise("\t\n\r\u{1f}\u{7f}"), "_____");
        assert_eq!(sanitise("COM1.wav"), "_COM1.wav");
        assert_eq!(sanitise("lpt9"), "_lpt9");
        assert_eq!(sanitise("nul."), "_nul"); // the trailing dot goes first
        assert_eq!(sanitise(" . "), "Untitled");
        // 178 'x' + 'é' is exactly 180 bytes: kept whole.
        let exact = format!("{}\u{e9}", "x".repeat(178));
        assert_eq!(exact.len(), 180);
        assert_eq!(sanitise(&exact), exact);
    }

    // ExportNaming.h `hasStemWildcard`: a token that starts with "track" / "insert" counts, a
    // "$" escaped by another "$" does not, and scanning resumes after a token.
    #[test]
    fn stem_wildcard_detection_matches_cpp() {
        for text in ["$track", "$TRACK", "$trackX", "a$insert", "$project$track"] {
            assert!(has_stem_wildcard(text), "{text}");
        }
        for text in ["$project", "$$track", "$$$track", "$trac", "$"] {
            assert!(!has_stem_wildcard(text), "{text}");
        }
    }

    // ExportNaming.h `resolve`: a blank template is the default, dots-only folders are dropped,
    // "$take" is found case-insensitively in a folder too, and the search stops at 9999.
    #[test]
    fn resolve_blank_dots_take_case_and_cap_match_cpp() {
        let mut c = context();
        assert_eq!(resolve("   ", &c, false), "MySong");
        assert_eq!(resolve("  /$project", &c, false), "MySong");
        assert_eq!(resolve(".../$project", &c, false), "MySong");
        assert_eq!(resolve("Take$TAKE/$project", &c, false), "Take1/MySong");
        c.exists = Some(Box::new(|_: &str| true));
        assert_eq!(resolve("$project_Take$take", &c, false), "MySong_Take9999");
        assert_eq!(resolve("Take$take/$project", &c, false), "Take9999/MySong");
    }

    // Port of tests/Issues190qbTests.inc (issue 215: folders in the export name).
    #[test]
    fn issues190qb_215_folders_in_the_export_name() {
        let mut c = Context::new();
        c.project = "LYNX SHARE".into();
        c.year = 2026;
        c.month = 11;
        c.day = 20;
        c.bpm = 130.0;
        c.sample_rate = 48000;
        c.bit_depth = "24bit".into();
        c.format = "WAV".into();
        c.track = "Master".into();
        // the issue's two templates: without and with a folder (a leading "/" = inside the export folder)
        assert_eq!(
            resolve("$project_D$day-M$month-Y$year_$bpm-BPM_$samplerateHz-$bitdepth", &c, false),
            "LYNX SHARE_D20-M11-Y2026_130-BPM_48000Hz-24bit"
        );
        assert_eq!(
            resolve("/BOUNCE/$project_D$day-M$month-Y$year_$bpm-BPM_$samplerateHz-$bitdepth", &c, false),
            "BOUNCE/LYNX SHARE_D20-M11-Y2026_130-BPM_48000Hz-24bit"
        );
        assert_eq!(resolve("BOUNCE/$project", &c, false), "BOUNCE/LYNX SHARE");
        assert_eq!(resolve("BOUNCE\\$project", &c, false), "BOUNCE/LYNX SHARE"); // (a backslash too, always "/" out)
        // wildcards in folders, nested
        assert_eq!(resolve("Bounces/$year/$month/$project", &c, false), "Bounces/2026/11/LYNX SHARE");
        // a "/" inside a value stays a character ("_"): the template is split before the wildcards are filled
        c.project = "AC/DC".into();
        assert_eq!(resolve("$project", &c, false), "AC_DC");
        assert_eq!(resolve("$project/$project", &c, false), "AC_DC/AC_DC");
        c.project = "Song".into();
        // never out of the export folder, no empty folders
        assert_eq!(resolve("../../$project", &c, false), "Song");
        assert_eq!(resolve("./x//$project", &c, false), "x/Song");
        assert_eq!(resolve("a/ ../b/$project", &c, false), "a/b/Song");
        // unsafe characters in a folder become "_" as in a file name; a Windows device name gets "_"
        assert_eq!(resolve("Mix:es?/$project", &c, false), "Mix_es_/Song");
        assert_eq!(resolve("CON/$project", &c, false), "_CON/Song");
        // a folder alone: the project's name in it
        assert_eq!(resolve("BOUNCE/", &c, false), "BOUNCE/Song");
        assert_eq!(resolve("BOUNCE/   ", &c, false), "BOUNCE/Song");
        assert!(has_folders("a/b") && has_folders("a\\b") && !has_folders("$project_$date"));
        // stems: $track stays in the file's name; a folder takes the one-file value
        assert_eq!(resolve("Stems/$project_$track", &c, true), "Stems/Song_$track");
        assert_eq!(resolve("$track/$project", &c, true), "Master/Song");
        // the take counts with the folder: the first name (folder included) not there yet
        c.exists = Some(Box::new(|n: &str| n == "BOUNCE/Song_Take1"));
        assert_eq!(resolve("BOUNCE/$project_Take$take", &c, false), "BOUNCE/Song_Take2");
        c.exists = Some(Box::new(|n: &str| n == "Take1/Song" || n == "Take2/Song"));
        assert_eq!(resolve("Take$take/$project", &c, false), "Take3/Song");
        // without a "/" nothing changes (the 0.1.30 names)
        c.exists = None;
        assert_eq!(resolve("$project_$date", &c, false), "Song_2026-11-20");
        assert_eq!(resolve("", &c, false), "Song");
    }

    // ExportNaming.h `splitFolders`: both separators split, empty parts are kept
    // (a leading/trailing separator leaves an empty folder part, as in the C++)
    #[test]
    fn split_folders_matches_cpp() {
        assert_eq!(split_folders("Song"), vec!["Song"]);
        assert_eq!(split_folders("Stems/$project"), vec!["Stems", "$project"]);
        assert_eq!(split_folders("Stems\\Mixes\\$project"), vec!["Stems", "Mixes", "$project"]);
        assert_eq!(split_folders("a/b\\c"), vec!["a", "b", "c"]);
        assert_eq!(split_folders("/$project"), vec!["", "$project"]);
        assert_eq!(split_folders("$project/"), vec!["$project", ""]);
        assert_eq!(split_folders(""), vec![""]);
        assert_eq!(split_folders("a//b"), vec!["a", "", "b"]);
    }
}
