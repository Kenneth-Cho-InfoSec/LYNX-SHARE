//! FL plug-ins LYNX lacked until round 165g — Fruity Mute 2, Fruity Big Clock, Tuner and the
//! Fruity HTML NoteBook's address state, port of the pure part of `src/core/FlExtraFx.{h,cpp}`.
//! (Mute 2's audio `Effect` wrapper and the tuner's YIN `Analyzer` stay DSP/UI-side.)

use lynx_core::song::mixer::EffectSlot;

fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    if at + 4 > d.len() {
        return None;
    }
    Some(i32::from_le_bytes(d[at..at + 4].try_into().unwrap()))
}

/// Delphi's Round (banker's rounding at .5), as FL's plug-ins round a control value to a step.
fn round_half_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

// ================================================================================================ Fruity Mute 2

pub mod mute2 {
    use super::i32_at;
    use super::round_half_even;
    use lynx_core::song::mixer::EffectSlot;

    pub const MUTE: usize = 0;
    pub const CHANNEL: usize = 1;
    pub const COUNT: usize = 2;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(i32)]
    pub enum Channel {
        Left = 0,
        Both = 1,
        Right = 2,
    }

    /// FL: muted = value < 0.5 (sound passes at ≥ 0.5; FL's labels: On = sound, Off = muted).
    pub fn sound_on(mute_value: f32) -> bool {
        !(mute_value < 0.5)
    }

    /// FL: round(value / (1/3)) clamped to 2 (Delphi's banker's rounding).
    pub fn channel_of(value: f32) -> Channel {
        let k = round_half_even((value / (1.0f32 / 3.0f32)) as f64).clamp(0, 2);
        match k {
            0 => Channel::Left,
            1 => Channel::Both,
            _ => Channel::Right,
        }
    }

    /// The value that selects `c` (c / 3).
    pub fn channel_value(c: Channel) -> f32 {
        c as i32 as f32 / 3.0
    }

    pub fn param_text(param: i32, value: f32) -> String {
        if param == MUTE as i32 {
            return if sound_on(value) { "On".to_string() } else { "Off".to_string() };
        }
        if param == CHANNEL as i32 {
            return match channel_of(value) {
                Channel::Left => "L".to_string(),
                Channel::Both => "L + R".to_string(),
                Channel::Right => "R".to_string(),
            };
        }
        String::new()
    }

    /// FL's state (record 0xD5): i32 version (1), then both controls' raw values (i32 each).
    pub fn from_fl(state: &[u8], slot: &mut EffectSlot) -> bool {
        let (Some(version), Some(m), Some(c)) = (i32_at(state, 0), i32_at(state, 4), i32_at(state, 8)) else {
            return false;
        };
        if version > 1 {
            return false;
        }
        // the controls' raw values: the switch is 0 / 1, the channel selector 0…2 (FL's value = raw / 3 for the
        // selector, whose control spans 0…3 with the last step unused)
        slot.params[MUTE] = if m != 0 { 1.0 } else { 0.0 };
        slot.params[CHANNEL] = channel_value(match c.clamp(0, 2) {
            0 => Channel::Left,
            1 => Channel::Both,
            _ => Channel::Right,
        });
        true
    }

    /// One block, as FL's plug-in processes it: no ramp, FL switches at the block.
    pub fn process(left: &mut [f32], right: &mut [f32], mute_value: f32, channel_val: f32) {
        if sound_on(mute_value) {
            return;
        }
        let c = channel_of(channel_val);
        if c != Channel::Right {
            left.fill(0.0);
        }
        if c != Channel::Left {
            right.fill(0.0);
        }
    }
}

// ================================================================================================ Fruity Big Clock

pub mod bigclock {
    use lynx_core::song::meter::{Meter, PPQ, TICKS_PER_STEP};
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::song::Song;

    pub const DISPLAY: usize = 0;
    pub const COUNT: usize = 1;
    pub const DISPLAYS: i32 = 3;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(i32)]
    pub enum Display {
        BarBeatTick = 0,
        MinSecHundredths = 1,
        BarStepTick = 2,
    }

    pub fn display_of(value: f32) -> Display {
        let k = (value * ((DISPLAYS - 1) as f32)).round() as i32;
        match k.clamp(0, DISPLAYS - 1) {
            0 => Display::BarBeatTick,
            1 => Display::MinSecHundredths,
            _ => Display::BarStepTick,
        }
    }

    pub fn display_value(d: Display) -> f32 {
        d as i32 as f32 / (DISPLAYS - 1) as f32
    }

    /// English, for the menus.
    pub fn display_name(d: Display) -> &'static str {
        match d {
            Display::BarBeatTick => "Bar:Beat:Tick",
            Display::MinSecHundredths => "Min:Sec:Hundredths",
            Display::BarStepTick => "Bar:Step:Tick",
        }
    }

    pub fn param_text(param: i32, value: f32) -> String {
        if param == DISPLAY as i32 {
            display_name(display_of(value)).to_string()
        } else {
            String::new()
        }
    }

    /// The clock's digits at song position `ticks` (LYNX ticks, ppq per quarter note). Ticks are shown in FL's
    /// default resolution (96 per quarter note): Bar:Beat:Tick → "bar:beat:tick" (tick 0–95 of the beat),
    /// Bar:Step:Tick → "bar:step:tick" (tick 0–23 of the sixteenth), Min:Sec:Hundredths → "m:ss:cc". Bars follow
    /// the song's time signature changes in song mode; `meter` applies otherwise.
    pub fn clock_text(song: &Song, ticks_in: f64, meter: Meter, d: Display) -> String {
        let ticks = ticks_in.max(0.0);
        if d == Display::MinSecHundredths {
            let seconds = song.seconds_for_ticks(ticks as i64);
            let whole = seconds as i64;
            let hundredths = (((seconds - whole as f64) * 100.0) as i32).clamp(0, 99);
            return format!("{}:{:02}:{:02}", whole / 60, whole % 60, hundredths);
        }

        // the bar and the ticks into it (song mode: the Playlist's bars with time signature changes)
        let (bar, into_bar) = if song.mode == PlayMode::Song {
            let b = song.bar_at(ticks as i64);
            (b.number as i64, ticks - b.tick as f64)
        } else {
            let per_bar = meter.bar() as f64;
            ((ticks / per_bar) as i64 + 1, ticks % per_bar)
        };
        const FL_TICKS_PER_QUARTER: f64 = 96.0; // FL's default project resolution
        let to_fl = FL_TICKS_PER_QUARTER / PPQ as f64;
        if d == Display::BarBeatTick {
            let beat = (into_bar / PPQ as f64) as i64;
            let tick = ((into_bar - beat as f64 * PPQ as f64) * to_fl) as i64;
            format!("{}:{:02}:{:02}", bar, beat + 1, tick)
        } else {
            let step = (into_bar / TICKS_PER_STEP as f64) as i64;
            let tick = ((into_bar - step as f64 * TICKS_PER_STEP as f64) * to_fl) as i64;
            format!("{}:{:02}:{:02}", bar, step + 1, tick)
        }
    }
}

// ================================================================================================ Tuner

pub mod tuner {
    use super::i32_at;
    use lynx_core::song::mixer::EffectSlot;

    pub const REFERENCE: usize = 0;
    pub const REACTIVITY: usize = 1;
    pub const BASS: usize = 2;
    pub const VISUAL: usize = 3;
    pub const COUNT: usize = 4;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Visual {
        Basic,
        Dial,
    }

    /// 400 + 80 · value (FL's reference range 400…480 Hz).
    pub fn reference_hz(value: f32) -> f64 {
        400.0 + 80.0 * (value.clamp(0.0, 1.0) as f64)
    }

    pub fn reference_value(hz: f64) -> f32 {
        ((hz - 400.0) / 80.0).clamp(0.0, 1.0) as f32
    }

    pub fn bass_on(value: f32) -> bool {
        value >= 0.5
    }

    pub fn visual_of(value: f32) -> Visual {
        if value >= 0.5 {
            Visual::Dial
        } else {
            Visual::Basic
        }
    }

    pub fn param_text(param: i32, value: f32) -> String {
        match param {
            x if x == REFERENCE as i32 => format!("{:.1} Hz", reference_hz(value)),
            x if x == REACTIVITY as i32 => {
                if (value - 0.5f32).abs() < 0.01 {
                    "Average".to_string()
                } else {
                    format!(
                        "{} {}%",
                        if value < 0.5 { "Slow" } else { "Fast" },
                        ((value - 0.5f32).abs() * 200.0).round() as i32
                    )
                }
            }
            x if x == BASS as i32 => {
                if bass_on(value) {
                    "On".to_string()
                } else {
                    "Off".to_string()
                }
            }
            x if x == VISUAL as i32 => {
                if visual_of(value) == Visual::Dial {
                    "Dial".to_string()
                } else {
                    "Basic".to_string()
                }
            }
            _ => String::new(),
        }
    }

    /// FL's state: i32 version (1), reference (0…6000 = 400…480 Hz), reactivity (−1 slow … 1 fast), bass (0/1),
    /// visual (1 = Basic, 2 = Dial).
    pub fn from_fl(state: &[u8], slot: &mut EffectSlot) -> bool {
        let (Some(version), Some(reference), Some(react), Some(b), Some(vis)) = (
            i32_at(state, 0),
            i32_at(state, 4),
            i32_at(state, 8),
            i32_at(state, 12),
            i32_at(state, 16),
        ) else {
            return false;
        };
        if version > 1 {
            return false;
        }
        slot.params[REFERENCE] = (reference as f32 / 6000.0).clamp(0.0, 1.0);
        slot.params[REACTIVITY] = (((react as f32) + 1.0) * 0.5).clamp(0.0, 1.0);
        slot.params[BASS] = if b != 0 { 1.0 } else { 0.0 };
        slot.params[VISUAL] = if vis >= 2 { 1.0 } else { 0.0 };
        true
    }

    /// "C", "C#", … (sharps, as FL's default).
    pub fn note_name(midi_note: i32) -> &'static str {
        const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        NAMES[((midi_note % 12) + 12) as usize % 12]
    }

    /// C4 = 60.
    pub fn octave_of(midi_note: i32) -> i32 {
        (midi_note as f64 / 12.0).floor() as i32 - 1
    }
}

// ================================================================================================ Fruity HTML NoteBook

pub mod htmlnotebook {
    /// FL's state: i32 version (1), then the page's address as a Pascal short string (length byte + bytes).
    pub fn address(state: &[u8]) -> String {
        if state.len() < 5 {
            return String::new();
        }
        let n = state[4] as usize;
        if 5 + n > state.len() {
            return String::new();
        }
        String::from_utf8_lossy(&state[5..5 + n]).into_owned()
    }

    pub fn state_for(text: &str) -> Vec<u8> {
        let n = text.len().min(255);
        let mut s = vec![1, 0, 0, 0, n as u8];
        s.extend_from_slice(&text.as_bytes()[..n]);
        s
    }

    pub fn is_web_address(a: &str) -> bool {
        let lower = a.to_ascii_lowercase();
        lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.")
    }

    /// A page as LYNX shows it: blocks of text (headings, paragraphs, list items, preformatted) with links.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Block {
        pub kind: BlockKind,
        pub runs: Vec<Run>,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum BlockKind {
        Heading1,
        Heading2,
        Heading3,
        #[default]
        Paragraph,
        ListItem,
        Preformatted,
        Rule,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Run {
        pub text: String,
        pub bold: bool,
        pub italic: bool,
        pub link: String,
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Page {
        pub title: String,
        pub blocks: Vec<Block>,
    }

    fn append_utf8(out: &mut String, cp: u32) {
        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
    }

    fn decode_entities(s: &[u8]) -> String {
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            if s[i] != b'&' {
                // copy one UTF-8 char (the input is UTF-8 in)
                let rest = String::from_utf8_lossy(&s[i..]);
                let ch_len = rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                out.push_str(&rest[..ch_len.min(rest.len())]);
                i += ch_len.max(1);
                continue;
            }
            let Some(end) = s[i + 1..].iter().position(|&c| c == b';').map(|p| p + i + 1) else {
                out.push('&');
                i += 1;
                continue;
            };
            if end - i > 10 {
                out.push('&');
                i += 1;
                continue;
            }
            let name = &s[i + 1..end];
            let mut cp: u32 = 0;
            if !name.is_empty() && name[0] == b'#' {
                let hex = name.len() > 1 && (name[1] == b'x' || name[1] == b'X');
                let digits = &name[if hex { 2 } else { 1 }..];
                cp = parse_strtoul_u32(digits, if hex { 16 } else { 10 });
            } else {
                for (n, c) in [
                    (b"amp" as &[u8], '&' as u32),
                    (b"lt", '<' as u32),
                    (b"gt", '>' as u32),
                    (b"quot", '"' as u32),
                    (b"apos", '\'' as u32),
                    (b"nbsp", 0xA0),
                    (b"copy", 0xA9),
                    (b"reg", 0xAE),
                    (b"trade", 0x2122),
                    (b"mdash", 0x2014),
                    (b"ndash", 0x2013),
                    (b"hellip", 0x2026),
                    (b"laquo", 0xAB),
                    (b"raquo", 0xBB),
                    (b"bull", 0x2022),
                ] {
                    if name == n {
                        cp = c;
                    }
                }
            }
            if cp == 0 {
                out.push('&');
                i += 1;
                continue;
            }
            append_utf8(&mut out, if cp == 0xA0 { ' ' as u32 } else { cp });
            i = end + 1;
        }
        out
    }

    /// `strtoul` over the digits it consumes, taken as a u32 (the C++ casts the unsigned long to u32):
    /// leading whitespace and sign accepted, parsing stops at the first invalid digit.
    fn parse_strtoul_u32(digits: &[u8], radix: u32) -> u32 {
        let mut i = 0;
        while i < digits.len() && matches!(digits[i], b' ' | b'\t' | b'\n' | b'\x0B' | b'\x0C' | b'\r') {
            i += 1;
        }
        let mut negative = false;
        if i < digits.len() && (digits[i] == b'+' || digits[i] == b'-') {
            negative = digits[i] == b'-';
            i += 1;
        }
        let mut v: u32 = 0;
        let mut any = false;
        while i < digits.len() {
            let Some(dval) = (digits[i] as char).to_digit(radix) else { break };
            v = v.wrapping_mul(radix).wrapping_add(dval);
            any = true;
            i += 1;
        }
        if !any {
            return 0;
        }
        if negative {
            v.wrapping_neg()
        } else {
            v
        }
    }

    fn attribute(tag: &[u8], name: &str) -> String {
        let lower: Vec<u8> = tag.iter().map(|b| b.to_ascii_lowercase()).collect();
        let mut key = name.as_bytes().to_vec();
        key.push(b'=');
        let mut at = 0;
        while let Some(found) = find_subslice(&lower[at..], &key).map(|p| p + at) {
            if found > 0 && !matches!(lower[found - 1], b' ' | b'\t' | b'\n' | b'\x0B' | b'\x0C' | b'\r') {
                at = found + 1;
                continue;
            }
            let v = found + key.len();
            if v >= tag.len() {
                return String::new();
            }
            let q = tag[v];
            if q == b'"' || q == b'\'' {
                let e = tag[v + 1..].iter().position(|&c| c == q).map(|p| p + v + 1);
                let stop = e.unwrap_or(tag.len());
                return decode_entities(&tag[v + 1..stop]);
            }
            let mut e = v;
            while e < tag.len() && !matches!(tag[e], b' ' | b'\t' | b'\n' | b'\x0B' | b'\x0C' | b'\r') && tag[e] != b'>' {
                e += 1;
            }
            return decode_entities(&tag[v..e]);
        }
        String::new()
    }

    fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        if needle.is_empty() {
            return Some(0);
        }
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    struct HtmlParser {
        page: Page,
        current: Block,
        bold: bool,
        italic: bool,
        pre: bool,
        in_title: bool,
        link: String,
    }

    impl HtmlParser {
        fn flush(&mut self) {
            // trim the block's runs; drop empty blocks
            if !self.pre {
                while !self.current.runs.is_empty() && (self.current.runs[0].text.is_empty() || self.current.runs[0].text == " ") {
                    self.current.runs.remove(0);
                }
                if !self.current.runs.is_empty() && self.current.runs[0].text.starts_with(' ') {
                    self.current.runs[0].text.remove(0);
                }
                while !self.current.runs.is_empty()
                    && !self.current.runs.last().unwrap().text.is_empty()
                    && self.current.runs.last().unwrap().text.ends_with(' ')
                {
                    self.current.runs.last_mut().unwrap().text.pop();
                }
            }
            if !self.current.runs.is_empty() || self.current.kind == BlockKind::Rule {
                self.page.blocks.push(std::mem::take(&mut self.current));
            } else {
                self.current = Block::default();
            }
        }

        fn add_text(&mut self, text_in: &[u8]) {
            if text_in.is_empty() {
                return;
            }
            if self.in_title {
                self.page.title.push_str(&decode_entities(text_in));
                return;
            }
            let mut text: Vec<u8> = text_in.to_vec();
            if !self.pre {
                let mut collapsed: Vec<u8> = Vec::with_capacity(text.len());
                for &c in &text {
                    let space = matches!(c, b' ' | b'\n' | b'\r' | b'\t');
                    if space {
                        if collapsed.is_empty() || *collapsed.last().unwrap() != b' ' {
                            collapsed.push(b' ');
                        }
                    } else {
                        collapsed.push(c);
                    }
                }
                text = collapsed;
                let last_space = matches!(self.current.runs.last(), Some(r) if r.text.ends_with(' '));
                if (self.current.runs.is_empty() || last_space) && text.first() == Some(&b' ') {
                    text.remove(0);
                }
                if text.is_empty() {
                    return;
                }
            }
            let text = decode_entities(&text);
            let merge = matches!(self.current.runs.last(), Some(r) if r.bold == self.bold && r.italic == self.italic && r.link == self.link);
            if merge {
                self.current.runs.last_mut().unwrap().text.push_str(&text);
            } else {
                self.current.runs.push(Run { text, bold: self.bold, italic: self.italic, link: self.link.clone() });
            }
        }
    }

    /// A small, forgiving HTML reader: scripts and styles skipped, entities decoded, whitespace collapsed (UTF-8 in/out).
    pub fn parse(html: &str) -> Page {
        let html = html.as_bytes();
        let mut p = HtmlParser { page: Page::default(), current: Block::default(), bold: false, italic: false, pre: false, in_title: false, link: String::new() };
        let mut i = 0;
        while i < html.len() {
            let lt = html[i..].iter().position(|&c| c == b'<').map(|x| x + i);
            let (text_end, lt) = match lt {
                Some(lt) => (lt, lt),
                None => (html.len(), usize::MAX),
            };
            p.add_text(&html[i..text_end]);
            if lt == usize::MAX {
                break;
            }
            if html[lt..].starts_with(b"<!--") {
                i = match find_subslice(&html[lt + 4..], b"-->") {
                    Some(end) => lt + 4 + end + 3,
                    None => html.len(),
                };
                continue;
            }
            let Some(gt_off) = html[lt..].iter().position(|&c| c == b'>') else { break };
            let gt = lt + gt_off;
            let tag = &html[lt + 1..gt];
            i = gt + 1;
            let closing = !tag.is_empty() && tag[0] == b'/';
            let lowered: Vec<u8> = tag[closing as usize..].iter().map(|b| b.to_ascii_lowercase()).collect();
            let name_end = lowered.iter().position(|&c| matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'/')).unwrap_or(lowered.len());
            let name = String::from_utf8_lossy(&lowered[..name_end]).into_owned();

            match name.as_str() {
                "script" | "style" | "noscript" => {
                    if !closing {
                        // skip to the closing tag
                        let needle = format!("</{name}");
                        let lowered_html: Vec<u8> = html[i..].iter().map(|b| b.to_ascii_lowercase()).collect();
                        i = match find_subslice(&lowered_html, needle.as_bytes()) {
                            Some(end) => match html[i + end..].iter().position(|&c| c == b'>') {
                                Some(g) => i + end + g + 1,
                                None => html.len(),
                            },
                            None => html.len(),
                        };
                    }
                }
                "title" => p.in_title = !closing,
                "b" | "strong" => p.bold = !closing,
                "i" | "em" => p.italic = !closing,
                "a" => p.link = if closing { String::new() } else { attribute(tag, "href") },
                "br" => {
                    if p.pre {
                        p.add_text(b"\n");
                    } else {
                        p.flush();
                    }
                }
                "hr" => {
                    p.flush();
                    p.current.kind = BlockKind::Rule;
                    p.flush();
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    p.flush();
                    if !closing {
                        p.current.kind = match name.as_str() {
                            "h1" => BlockKind::Heading1,
                            "h2" => BlockKind::Heading2,
                            _ => BlockKind::Heading3,
                        };
                    }
                }
                "li" => {
                    p.flush();
                    if !closing {
                        p.current.kind = BlockKind::ListItem;
                    }
                }
                "pre" => {
                    p.flush();
                    p.pre = !closing;
                    if p.pre {
                        p.current.kind = BlockKind::Preformatted;
                    }
                }
                "p" | "div" | "ul" | "ol" | "table" | "tr" | "blockquote" | "body" | "section" | "article" | "header" | "footer" | "center" | "dd" | "dt" => p.flush(),
                "td" | "th" => p.add_text(b" "),
                "img" if !closing => {
                    let alt = attribute(tag, "alt");
                    if !alt.is_empty() {
                        p.add_text(format!("[{alt}]").as_bytes());
                    }
                }
                _ => {}
            }
        }
        p.flush();
        p.page
    }
}

/// FL plug-ins imported as inert slots / channels (no sound to reproduce here): the import report's note
/// ("" = not one of them).
pub fn inert_plugin_note(fl_plugin_name: &str) -> String {
    match fl_plugin_name {
        "Razer Chroma" => "Razer Chroma (keyboard / mouse lighting; not reproduced, the slot is left out)".to_string(),
        "ReWired" => "ReWired (ReWire is discontinued; the channel is left silent)".to_string(),
        "FL Studio Mobile Rack FX" => {
            "FL Studio Mobile Rack FX (its modules are not reproduced; the slot is left out)".to_string()
        }
        "FL Studio Mobile" | "FL Studio Mobile Rack" => {
            format!("{fl_plugin_name} (its instruments are not reproduced; played with a LYNX SHARE synth preset)")
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{bigclock, htmlnotebook, inert_plugin_note, mute2, tuner};
    use lynx_core::song::meter::{Meter, PPQ, TICKS_PER_STEP};
    use lynx_core::song::mixer::EffectKind;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::song::Song;

    fn ints(v: &[i32]) -> Vec<u8> {
        let mut out = Vec::new();
        for x in v {
            out.extend_from_slice(&x.to_le_bytes());
        }
        out
    }

    // fl165g_mute2_channels_and_switch (the running-effect half is DSP-side; process() is its block law)
    #[test]
    fn mute2_channels_and_switch() {
        assert!(mute2::sound_on(0.5) && mute2::sound_on(1.0) && !mute2::sound_on(0.49) && !mute2::sound_on(0.0));
        assert_eq!(mute2::channel_of(0.0), mute2::Channel::Left);
        assert_eq!(mute2::channel_of(1.0 / 3.0), mute2::Channel::Both);
        assert_eq!(mute2::channel_of(2.0 / 3.0), mute2::Channel::Right);
        assert_eq!(mute2::channel_of(1.0), mute2::Channel::Right);
        assert_eq!(mute2::channel_of(0.5), mute2::Channel::Right);
        assert_eq!(mute2::channel_of(0.16), mute2::Channel::Left);
        assert_eq!(mute2::param_text(mute2::MUTE as i32, 1.0), "On");
        assert_eq!(mute2::param_text(mute2::MUTE as i32, 0.0), "Off");
        assert_eq!(mute2::param_text(mute2::CHANNEL as i32, 1.0 / 3.0), "L + R");

        for c in [mute2::Channel::Left, mute2::Channel::Both, mute2::Channel::Right] {
            for m in [0.0f32, 1.0] {
                let mut l = vec![0.5f32; 64];
                let mut r = vec![-0.25f32; 64];
                mute2::process(&mut l, &mut r, m, mute2::channel_value(c));
                if m >= 0.5 {
                    assert!(l[10] != 0.0 && r[10] != 0.0 && l[63] == 0.5 && r[0] == -0.25);
                } else {
                    assert_eq!(l[10] != 0.0, c == mute2::Channel::Right);
                    assert_eq!(r[10] != 0.0, c == mute2::Channel::Left);
                }
            }
        }

        let mut slot = crate::fl_effects::make_effect_slot(EffectKind::FruityMute2);
        assert!(mute2::from_fl(&ints(&[1, 1, 0]), &mut slot));
        assert!(mute2::sound_on(slot.params[mute2::MUTE]));
        assert_eq!(mute2::channel_of(slot.params[mute2::CHANNEL]), mute2::Channel::Left);
        assert!(mute2::from_fl(&ints(&[1, 0, 2]), &mut slot));
        assert!(!mute2::sound_on(slot.params[mute2::MUTE]));
        assert_eq!(mute2::channel_of(slot.params[mute2::CHANNEL]), mute2::Channel::Right);
        assert!(!mute2::from_fl(&ints(&[1, 0]), &mut slot));
        assert!(!mute2::from_fl(&ints(&[7, 0, 0]), &mut slot));

        let fx = crate::fl_effects::effect_from_fl("Fruity Mute 2", &ints(&[1, 0, 1]), 120.0).unwrap();
        assert_eq!(fx.kind, EffectKind::FruityMute2);
        assert_eq!(mute2::channel_of(fx.params[mute2::CHANNEL]), mute2::Channel::Both);
        assert_eq!(crate::fl_effects::effect_for_fl_plugin("Fruity Mute 2"), Some(EffectKind::FruityMute2));
    }

    // fl165g_big_clock_text
    #[test]
    fn big_clock_text() {
        let mut song = Song::make_default();
        song.mode = PlayMode::Pattern;
        song.bpm = 120.0;
        let ticks = 11.0 * 4.0 * PPQ as f64 + 2.0 * PPQ as f64 + TICKS_PER_STEP as f64 + 170.0;
        let meter = Meter::new(4, 4);
        // bar 12, beat 3, step 10 (+170)
        assert_eq!(bigclock::clock_text(&song, ticks, meter, bigclock::Display::BarBeatTick), "12:03:41"); // 240 + 170 LYNX ticks = 41 FL ticks (96 ppq)
        assert_eq!(bigclock::clock_text(&song, ticks, meter, bigclock::Display::BarStepTick), "12:10:17"); // step 10 of the bar, 170 ticks = 17
        assert_eq!(bigclock::clock_text(&song, 0.0, meter, bigclock::Display::BarBeatTick), "1:01:00");
        assert_eq!(bigclock::clock_text(&song, PPQ as f64 * 2.0 * 61.5, meter, bigclock::Display::MinSecHundredths), "1:01:50"); // 123 beats at 120 BPM = 61.5 s
        assert_eq!(bigclock::display_of(bigclock::display_value(bigclock::Display::MinSecHundredths)), bigclock::Display::MinSecHundredths);
        assert_eq!(bigclock::param_text(bigclock::DISPLAY as i32, 1.0), "Bar:Step:Tick");
        let fx = crate::fl_effects::effect_from_fl("Fruity Big Clock", &[], 120.0).unwrap();
        assert_eq!(fx.kind, EffectKind::BigClock);
    }

    // fl165g_tuner_state_and_detection (the detection half is the Analyzer, DSP/UI-side)
    #[test]
    fn tuner_state_and_texts() {
        let mut slot = crate::fl_effects::make_effect_slot(EffectKind::Tuner);
        assert!(tuner::from_fl(&ints(&[1, 3000, 1, 0, 2]), &mut slot));
        assert!((tuner::reference_hz(slot.params[tuner::REFERENCE]) - 440.0).abs() < 1e-9);
        assert_eq!(slot.params[tuner::REACTIVITY], 1.0);
        assert!(!tuner::bass_on(slot.params[tuner::BASS]));
        assert_eq!(tuner::visual_of(slot.params[tuner::VISUAL]), tuner::Visual::Dial);
        assert!(tuner::from_fl(&ints(&[1, 3000, 0, 1, 1]), &mut slot));
        assert_eq!(slot.params[tuner::REACTIVITY], 0.5);
        assert!(tuner::bass_on(slot.params[tuner::BASS]));
        assert_eq!(tuner::visual_of(slot.params[tuner::VISUAL]), tuner::Visual::Basic);
        assert!(!tuner::from_fl(&ints(&[7, 3000, 0, 1, 1]), &mut slot));
        assert!(!tuner::from_fl(&ints(&[1, 3000]), &mut slot));
        assert_eq!(tuner::param_text(tuner::REFERENCE as i32, 0.5), "440.0 Hz");
        assert_eq!(tuner::param_text(tuner::REACTIVITY as i32, 0.5), "Average");
        assert_eq!(tuner::param_text(tuner::REACTIVITY as i32, 0.0), "Slow 100%");
        assert_eq!(tuner::param_text(tuner::REACTIVITY as i32, 1.0), "Fast 100%");
        assert_eq!(tuner::param_text(tuner::VISUAL as i32, 1.0), "Dial");
        assert_eq!(tuner::note_name(61), "C#");
        assert_eq!(tuner::octave_of(60), 4);
        assert_eq!(tuner::octave_of(59), 3);
        assert!((tuner::reference_hz(tuner::reference_value(432.0)) - 432.0).abs() < 1e-6); // the value is an f32 param

        let fx = crate::fl_effects::effect_from_fl("Tuner", &ints(&[1, 3000, 1, 0, 2]), 120.0).unwrap();
        assert_eq!(fx.kind, EffectKind::Tuner);
        assert!((tuner::reference_hz(fx.params[tuner::REFERENCE]) - 440.0).abs() < 1e-9);
    }

    // fl165g_html_notebook (address half) + fl165g_inert_and_project_round_trip (note half)
    #[test]
    fn html_notebook_address_and_inert_notes() {
        let mut state = vec![1u8, 0, 0, 0, 22];
        let google = "http://www.google.com/";
        state.extend_from_slice(google.as_bytes());
        assert_eq!(htmlnotebook::address(&state), google);
        assert!(htmlnotebook::is_web_address(google));
        assert!(!htmlnotebook::is_web_address("C:\\notes\\a.html"));
        assert!(htmlnotebook::is_web_address("WWW.EXAMPLE.COM"));
        assert_eq!(htmlnotebook::address(&[1, 0, 0, 0, 0]), "");
        assert_eq!(htmlnotebook::address(&[]), "");
        assert_eq!(htmlnotebook::address(&[1, 0, 0, 0, 9, b'a']), "");
        assert_eq!(htmlnotebook::state_for(google), state);

        let fx = crate::fl_effects::effect_from_fl("Fruity HTML NoteBook", &state, 120.0).unwrap();
        assert_eq!(fx.kind, EffectKind::HtmlNotebook);
        assert_eq!(htmlnotebook::address(fx.state.as_slice()), google);

        assert!(!inert_plugin_note("Razer Chroma").is_empty());
        assert!(!inert_plugin_note("ReWired").is_empty());
        assert!(!inert_plugin_note("FL Studio Mobile Rack FX").is_empty());
        assert!(inert_plugin_note("Fruity Limiter").is_empty());
        assert!(inert_plugin_note("FL Studio Mobile").contains("FL Studio Mobile"));
    }

    // fl165g_html_notebook (page half)
    #[test]
    fn html_notebook_page_parse() {
        let page = htmlnotebook::parse(
            "<html><head><title>My &amp; notes</title><style>p{color:red}</style><script>var a='<p>x</p>';</script></head>\
             <body><h1>Title</h1><p>Some   <b>bold</b>\n text &copy; <a href=\"x.html\">link</a></p>\
             <ul><li>one</li><li>two</li></ul><!-- hidden --><hr><pre>a  b\nc</pre></body></html>",
        );
        assert_eq!(page.title, "My & notes");
        assert_eq!(page.blocks.len(), 6, "{page:?}");
        use htmlnotebook::BlockKind;
        assert_eq!(page.blocks[0].kind, BlockKind::Heading1);
        assert_eq!(page.blocks[0].runs[0].text, "Title");
        let p = &page.blocks[1];
        assert_eq!(p.kind, BlockKind::Paragraph);
        assert_eq!(p.runs.len(), 4, "{p:?}");
        assert_eq!(p.runs[0].text, "Some ");
        assert!(p.runs[1].bold);
        assert_eq!(p.runs[1].text, "bold");
        assert_eq!(p.runs[2].text, " text \u{00A9} ");
        assert_eq!(p.runs[3].link, "x.html");
        assert_eq!(p.runs[3].text, "link");
        assert_eq!(page.blocks[2].kind, BlockKind::ListItem);
        assert_eq!(page.blocks[3].kind, BlockKind::ListItem);
        assert_eq!(page.blocks[3].runs[0].text, "two");
        assert_eq!(page.blocks[4].kind, BlockKind::Rule);
        assert_eq!(page.blocks[5].kind, BlockKind::Preformatted);
        assert_eq!(page.blocks[5].runs[0].text, "a  b\nc");
    }
}
