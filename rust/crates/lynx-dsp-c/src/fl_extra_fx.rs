//! Port of `src/core/FlExtraFx.{h,cpp}`: Fruity Mute 2, Fruity Big Clock (parameter/display
//! metadata; `clockText` is `Song`-dependent and omitted), Tuner (YIN pitch analyzer),
//! Fruity HTML NoteBook (state + HTML parser), and `inert_plugin_note`.

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams};

fn i32_at(s: &[u8], at: usize) -> Option<i32> {
    let bytes = s.get(at..at + 4)?;
    Some(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Delphi's Round (banker's rounding at .5), as FL's plugins round a control value to a step.
fn round_half_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

// ================================================================================================ Fruity Mute 2
pub mod mute2 {
    use super::*;

    pub const MUTE: usize = 0;
    pub const CHANNEL: usize = 1;
    pub const COUNT: usize = 2;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Channel {
        Left = 0,
        Both = 1,
        Right = 2,
    }

    pub fn sound_on(mute_value: f32) -> bool {
        !(mute_value < 0.5)
    }

    pub fn channel_of(value: f32) -> Channel {
        let k = round_half_even((value / (1.0f32 / 3.0f32)) as f64).clamp(0, 2);
        match k {
            0 => Channel::Left,
            1 => Channel::Both,
            _ => Channel::Right,
        }
    }

    pub fn channel_value(c: Channel) -> f32 {
        (c as i32) as f32 / 3.0
    }

    pub fn param_text(param: usize, value: f32) -> String {
        if param == MUTE {
            return if sound_on(value) { "On" } else { "Off" }.to_string();
        }
        if param == CHANNEL {
            return match channel_of(value) {
                Channel::Left => "L",
                Channel::Both => "L + R",
                Channel::Right => "R",
            }
            .to_string();
        }
        String::new()
    }

    pub fn parse(state: &[u8]) -> Option<[f32; COUNT]> {
        let version = i32_at(state, 0)?;
        let m = i32_at(state, 4)?;
        let c = i32_at(state, 8)?;
        if version > 1 {
            return None;
        }
        let ch = match c.clamp(0, 2) {
            0 => Channel::Left,
            1 => Channel::Both,
            _ => Channel::Right,
        };
        Some([if m != 0 { 1.0 } else { 0.0 }, channel_value(ch)])
    }

    pub fn process(left: &mut [f32], right: &mut [f32], n: usize, mute_value: f32, channel_val: f32) {
        if sound_on(mute_value) {
            return;
        }
        let c = channel_of(channel_val);
        if c != Channel::Right {
            left[..n].fill(0.0);
        }
        if c != Channel::Left {
            right[..n].fill(0.0);
        }
    }

    pub struct Mute2Effect;

    impl Effect for Mute2Effect {
        fn prepare(&mut self, _sample_rate: f64) {}
        fn reset(&mut self) {}
        fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
            process(left, right, n, params[MUTE], params[CHANNEL]);
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    pub fn make() -> Box<dyn Effect> {
        Box::new(Mute2Effect)
    }
}

// ================================================================================================ Fruity Big Clock
pub mod bigclock {
    pub const DISPLAY: usize = 0;
    pub const COUNT: usize = 1;
    pub const DISPLAYS: usize = 3;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Display {
        BarBeatTick = 0,
        MinSecHundredths = 1,
        BarStepTick = 2,
    }

    pub fn display_of(value: f32) -> Display {
        let idx = ((value * ((DISPLAYS - 1) as f32)).round() as i32).clamp(0, (DISPLAYS - 1) as i32);
        match idx {
            0 => Display::BarBeatTick,
            1 => Display::MinSecHundredths,
            _ => Display::BarStepTick,
        }
    }

    pub fn display_value(d: Display) -> f32 {
        (d as i32) as f32 / (DISPLAYS - 1) as f32
    }

    pub fn display_name(d: Display) -> &'static str {
        match d {
            Display::BarBeatTick => "Bar:Beat:Tick",
            Display::MinSecHundredths => "Min:Sec:Hundredths",
            Display::BarStepTick => "Bar:Step:Tick",
        }
    }

    pub fn param_text(param: usize, value: f32) -> String {
        if param == DISPLAY {
            display_name(display_of(value)).to_string()
        } else {
            String::new()
        }
    }
}

// ================================================================================================ Tuner
pub mod tuner {
    use super::*;

    pub const REFERENCE: usize = 0;
    pub const REACTIVITY: usize = 1;
    pub const BASS: usize = 2;
    pub const VISUAL: usize = 3;
    pub const COUNT: usize = 4;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Visual {
        Basic = 0,
        Dial = 1,
    }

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

    pub fn param_text(param: usize, value: f32) -> String {
        match param {
            REFERENCE => format!("{:.1} Hz", reference_hz(value)),
            REACTIVITY => {
                if (value - 0.5).abs() < 0.01 {
                    "Average".to_string()
                } else {
                    let side = if value < 0.5 { "Slow" } else { "Fast" };
                    let pct = ((value - 0.5).abs() * 200.0).round() as i32;
                    format!("{side} {pct}%")
                }
            }
            BASS => if bass_on(value) { "On" } else { "Off" }.to_string(),
            VISUAL => if visual_of(value) == Visual::Dial { "Dial" } else { "Basic" }.to_string(),
            _ => String::new(),
        }
    }

    pub fn parse(state: &[u8]) -> Option<[f32; COUNT]> {
        let version = i32_at(state, 0)?;
        let r = i32_at(state, 4)?;
        let react = i32_at(state, 8)?;
        let b = i32_at(state, 12)?;
        let vis = i32_at(state, 16)?;
        if version > 1 {
            return None;
        }
        Some([
            ((r as f32) / 6000.0).clamp(0.0, 1.0),
            (((react as f32) + 1.0) * 0.5).clamp(0.0, 1.0),
            if b != 0 { 1.0 } else { 0.0 },
            if vis >= 2 { 1.0 } else { 0.0 },
        ])
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Reading {
        pub valid: bool,
        pub hz: f64,
        pub note: i32,
        pub cents: f64,
        pub level: f32,
    }

    impl Default for Reading {
        fn default() -> Self {
            Self {
                valid: false,
                hz: 0.0,
                note: 69,
                cents: 0.0,
                level: 0.0,
            }
        }
    }

    const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

    pub fn note_name(midi_note: i32) -> &'static str {
        NOTE_NAMES[midi_note.rem_euclid(12) as usize]
    }

    pub fn octave_of(midi_note: i32) -> i32 {
        ((midi_note as f64) / 12.0).floor() as i32 - 1
    }

    pub struct Analyzer {
        sr: f64,
        a4: f64,
        react: f32,
        bass: bool,
        ring: Vec<f32>,
        written: usize,
        since_last: usize,
        frame: Vec<f32>,
        d: Vec<f32>,
        smoothed_note: f64,
        unvoiced: i32,
        recent: [f64; 5],
        recent_count: usize,
        shown: Reading,
    }

    impl Analyzer {
        pub fn new() -> Self {
            let mut a = Self {
                sr: 48000.0,
                a4: 440.0,
                react: 1.0,
                bass: false,
                ring: Vec::new(),
                written: 0,
                since_last: 0,
                frame: Vec::new(),
                d: Vec::new(),
                smoothed_note: -1.0,
                unvoiced: 0,
                recent: [0.0; 5],
                recent_count: 0,
                shown: Reading::default(),
            };
            a.prepare(48000.0);
            a
        }

        pub fn prepare(&mut self, sample_rate: f64) {
            self.sr = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
            self.ring.clear();
            self.ring.resize(1usize << 15, 0.0);
            self.written = 0;
            self.since_last = 0;
            self.smoothed_note = -1.0;
            self.unvoiced = 0;
            self.recent_count = 0;
            self.shown = Reading::default();
        }

        pub fn set_options(&mut self, reference_hz_value: f64, reactivity_value: f32, bass_value: bool) {
            self.a4 = reference_hz_value;
            self.react = reactivity_value.clamp(0.0, 1.0);
            self.bass = bass_value;
        }

        pub fn reading(&self) -> Reading {
            self.shown
        }

        fn fmin(&self) -> f64 {
            if self.bass {
                21.83
            } else {
                43.65
            }
        }

        fn fmax(&self) -> f64 {
            2637.0 * (8372.0f64 / 2637.0f64).powf(self.react as f64)
        }

        fn hop(&self) -> usize {
            let secs = if self.bass {
                0.1
            } else {
                0.0213 + 0.02 * (1.0 - self.react as f64)
            };
            (self.sr * secs).max(256.0) as usize
        }

        pub fn push(&mut self, mono: &[f32]) {
            let mask = self.ring.len() - 1;
            for (i, &s) in mono.iter().enumerate() {
                self.ring[(self.written + i) & mask] = s;
            }
            self.written += mono.len();
            self.since_last += mono.len();
            let hop = self.hop();
            if self.since_last < hop {
                return;
            }
            self.since_last = 0;

            let tau_max = (((self.sr / self.fmin()).ceil() as i32) + 2).min((self.ring.len() / 2) as i32 - 4);
            let tau_min = ((self.sr / self.fmax()).floor() as i32).max(2);
            let window = tau_max.clamp(256, 1536);
            let total = (window + tau_max + 2) as usize;
            if self.written < total {
                return;
            }
            self.frame.resize(total, 0.0);
            for i in 0..total {
                self.frame[i] = self.ring[(self.written - total + i) & mask];
            }

            let mut energy = 0.0f64;
            for j in 0..(window as usize) {
                let v = self.frame[j] as f64;
                energy += v * v;
            }
            let rms = (energy / (window as f64)).sqrt() as f32;

            self.d.clear();
            self.d.resize((tau_max + 2) as usize, 1.0);
            let mut running = 0.0f64;
            let mut best: i32 = -1;
            let mut best_value = 1.0f32;
            for tau in 1..=(tau_max + 1) {
                let mut sum = 0.0f64;
                let t = tau as usize;
                for j in 0..(window as usize) {
                    let diff = (self.frame[j] as f64) - (self.frame[j + t] as f64);
                    sum += diff * diff;
                }
                running += sum;
                self.d[t] = if running > 0.0 {
                    ((sum * (tau as f64)) / running) as f32
                } else {
                    1.0
                };
            }

            const THRESHOLD: f32 = 0.15;
            let mut tau = tau_min;
            while tau <= tau_max {
                if self.d[tau as usize] < THRESHOLD {
                    while tau + 1 <= tau_max && self.d[(tau + 1) as usize] < self.d[tau as usize] {
                        tau += 1;
                    }
                    best = tau;
                    best_value = self.d[tau as usize];
                    break;
                }
                tau += 1;
            }
            if best < 0 {
                for t in tau_min..=tau_max {
                    if self.d[t as usize] < best_value {
                        best_value = self.d[t as usize];
                        best = t;
                    }
                }
            }

            let voiced = best > 0 && best_value < 0.3 && rms > 0.0005;
            if !voiced {
                self.unvoiced += 1;
                if (self.unvoiced as f64) * (hop as f64) / self.sr > 0.35 {
                    self.shown.valid = false;
                    self.smoothed_note = -1.0;
                    self.recent_count = 0;
                }
                self.shown.level = rms;
                return;
            }
            self.unvoiced = 0;

            let mut tau_f = best as f64;
            if best > 1 && best < tau_max {
                let b = best as usize;
                let s0 = self.d[b - 1] as f64;
                let s1 = self.d[b] as f64;
                let s2 = self.d[b + 1] as f64;
                let den = s0 + s2 - 2.0 * s1;
                if den.abs() > 1e-12 {
                    tau_f += (0.5 * (s0 - s2) / den).clamp(-1.0, 1.0);
                }
            }
            if tau_f < 64.0 {
                let multiple = ((128.0 / tau_f) as i32).min(((tau_max - 2) as f64 / tau_f) as i32);
                if multiple >= 2 {
                    let mut at = (tau_f * (multiple as f64)).round() as i32;
                    for k in (at - 2)..=(at + 2) {
                        if k > 1 && k < tau_max && self.d[k as usize] < self.d[at as usize] {
                            at = k;
                        }
                    }
                    let a = at as usize;
                    let s0 = self.d[a - 1] as f64;
                    let s1 = self.d[a] as f64;
                    let s2 = self.d[a + 1] as f64;
                    let den = s0 + s2 - 2.0 * s1;
                    if s1 < 0.3 && den.abs() > 1e-12 {
                        tau_f = ((at as f64) + (0.5 * (s0 - s2) / den).clamp(-1.0, 1.0)) / (multiple as f64);
                    }
                }
            }

            let hz = self.sr / tau_f;
            let note = 69.0 + 12.0 * (hz / self.a4).log2();

            let idx = self.recent_count % self.recent.len();
            self.recent[idx] = note;
            self.recent_count += 1;
            let mut target = note;
            if self.react < 0.5 && self.recent_count >= 3 {
                let count = self.recent_count.min(self.recent.len());
                let mut sorted = self.recent;
                sorted[..count].sort_by(|a, b| a.total_cmp(b));
                target = sorted[count / 2];
            }
            let time_constant = 0.03 + 0.27 * (1.0 - self.react as f64);
            let alpha = 1.0 - (-(hop as f64) / (self.sr * time_constant)).exp();
            if self.smoothed_note < 0.0 || (target - self.smoothed_note).abs() > 0.75 {
                self.smoothed_note = target;
            } else {
                self.smoothed_note += alpha * (target - self.smoothed_note);
            }

            self.shown.valid = true;
            self.shown.note = self.smoothed_note.round() as i32;
            self.shown.cents = ((self.smoothed_note - self.shown.note as f64) * 100.0).clamp(-50.0, 50.0);
            self.shown.hz = self.a4 * 2.0f64.powf((self.smoothed_note - 69.0) / 12.0);
            self.shown.level = rms;
        }
    }

    impl Default for Analyzer {
        fn default() -> Self {
            Self::new()
        }
    }
}

// ================================================================================================ Fruity HTML NoteBook
pub mod htmlnotebook {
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
        let mut s = Vec::with_capacity(5 + n);
        s.extend_from_slice(&[1, 0, 0, 0, n as u8]);
        s.extend_from_slice(&text.as_bytes()[..n]);
        s
    }

    pub fn is_web_address(a: &str) -> bool {
        let lower = a.to_ascii_lowercase();
        lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.")
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BlockKind {
        Heading1,
        Heading2,
        Heading3,
        Paragraph,
        ListItem,
        Preformatted,
        Rule,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Run {
        pub text: String,
        pub bold: bool,
        pub italic: bool,
        pub link: String,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Block {
        pub kind: BlockKind,
        pub runs: Vec<Run>,
    }

    impl Default for Block {
        fn default() -> Self {
            Self {
                kind: BlockKind::Paragraph,
                runs: Vec::new(),
            }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Page {
        pub title: String,
        pub blocks: Vec<Block>,
    }

    fn decode_entities(s: &str) -> String {
        const NAMED: [(&str, u32); 15] = [
            ("amp", b'&' as u32),
            ("lt", b'<' as u32),
            ("gt", b'>' as u32),
            ("quot", b'"' as u32),
            ("apos", b'\'' as u32),
            ("nbsp", 0xA0),
            ("copy", 0xA9),
            ("reg", 0xAE),
            ("trade", 0x2122),
            ("mdash", 0x2014),
            ("ndash", 0x2013),
            ("hellip", 0x2026),
            ("laquo", 0xAB),
            ("raquo", 0xBB),
            ("bull", 0x2022),
        ];

        let mut out = String::with_capacity(s.len());
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'&' {
                let ch = s[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
                continue;
            }
            let Some(rel_end) = s[i..].find(';') else {
                out.push('&');
                i += 1;
                continue;
            };
            if rel_end > 10 {
                out.push('&');
                i += 1;
                continue;
            }
            let end = i + rel_end;
            let name = &s[i + 1..end];
            let mut cp: u32 = 0;
            if let Some(rest) = name.strip_prefix('#') {
                if let Some(hex) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
                    let digits: String = hex.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
                    if !digits.is_empty() {
                        cp = u32::from_str_radix(&digits, 16).unwrap_or(0);
                    }
                } else {
                    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if !digits.is_empty() {
                        cp = digits.parse::<u32>().unwrap_or(0);
                    }
                }
            } else {
                for &(n, c) in &NAMED {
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
            let resolved = if cp == 0xA0 { ' ' as u32 } else { cp };
            if let Some(ch) = char::from_u32(resolved) {
                out.push(ch);
            }
            i = end + 1;
        }
        out
    }

    fn attribute(tag: &str, name: &str) -> String {
        let lower = tag.to_ascii_lowercase();
        let key = format!("{name}=");
        let mut search_from = 0;
        while let Some(rel) = lower[search_from..].find(&key) {
            let at = search_from + rel;
            if at > 0 && !lower.as_bytes()[at - 1].is_ascii_whitespace() {
                search_from = at + 1;
                continue;
            }
            let v = at + key.len();
            if v >= tag.len() {
                return String::new();
            }
            let q = tag.as_bytes()[v];
            if q == b'"' || q == b'\'' {
                let q_ch = q as char;
                return match tag[v + 1..].find(q_ch) {
                    Some(e) => decode_entities(&tag[v + 1..v + 1 + e]),
                    None => decode_entities(&tag[v + 1..]),
                };
            }
            let mut e = v;
            while e < tag.len() && !tag.as_bytes()[e].is_ascii_whitespace() && tag.as_bytes()[e] != b'>' {
                e += 1;
            }
            return decode_entities(&tag[v..e]);
        }
        String::new()
    }

    pub fn parse(html: &str) -> Page {
        let mut page = Page::default();
        let mut current = Block::default();
        let mut bold = false;
        let mut italic = false;
        let mut pre = false;
        let mut in_title = false;
        let mut link = String::new();

        let flush = |page: &mut Page, current: &mut Block, pre: bool| {
            if !pre {
                while current.runs.first().is_some_and(|r| r.text.is_empty() || r.text == " ") {
                    current.runs.remove(0);
                }
                if let Some(first) = current.runs.first_mut() {
                    if first.text.starts_with(' ') {
                        first.text.remove(0);
                    }
                }
                while current.runs.last().is_some_and(|r| r.text.ends_with(' ')) {
                    if let Some(last) = current.runs.last_mut() {
                        last.text.pop();
                    }
                }
            }
            if !current.runs.is_empty() || current.kind == BlockKind::Rule {
                page.blocks.push(std::mem::take(current));
            } else {
                *current = Block::default();
            }
        };

        let add_text = |page: &mut Page,
                        current: &mut Block,
                        in_title: bool,
                        pre: bool,
                        bold: bool,
                        italic: bool,
                        link: &str,
                        raw: &str| {
            if raw.is_empty() {
                return;
            }
            if in_title {
                page.title.push_str(&decode_entities(raw));
                return;
            }
            let mut text = if !pre {
                let mut collapsed = String::with_capacity(raw.len());
                for ch in raw.chars() {
                    if matches!(ch, ' ' | '\n' | '\r' | '\t') {
                        if !collapsed.ends_with(' ') {
                            collapsed.push(' ');
                        }
                    } else {
                        collapsed.push(ch);
                    }
                }
                let last_space = current.runs.last().is_some_and(|r| r.text.ends_with(' '));
                if (current.runs.is_empty() || last_space) && collapsed.starts_with(' ') {
                    collapsed.remove(0);
                }
                if collapsed.is_empty() {
                    return;
                }
                collapsed
            } else {
                raw.to_string()
            };
            text = decode_entities(&text);
            if let Some(last) = current.runs.last_mut() {
                if last.bold == bold && last.italic == italic && last.link == link {
                    last.text.push_str(&text);
                    return;
                }
            }
            current.runs.push(Run {
                text,
                bold,
                italic,
                link: link.to_string(),
            });
        };

        let mut i = 0;
        while i < html.len() {
            let lt = html[i..].find('<').map(|rel| i + rel);
            let slice_end = lt.unwrap_or(html.len());
            add_text(
                &mut page,
                &mut current,
                in_title,
                pre,
                bold,
                italic,
                &link,
                &html[i..slice_end],
            );
            let Some(lt) = lt else {
                break;
            };
            if html[lt..].starts_with("<!--") {
                i = match html[lt + 4..].find("-->") {
                    Some(end) => lt + 4 + end + 3,
                    None => html.len(),
                };
                continue;
            }
            let Some(rel_gt) = html[lt..].find('>') else {
                break;
            };
            let gt = lt + rel_gt;
            let tag = &html[lt + 1..gt];
            i = gt + 1;
            let closing = tag.starts_with('/');
            let name_raw = if closing { &tag[1..] } else { tag }.to_ascii_lowercase();
            let name = match name_raw.find([' ', '\t', '\r', '\n', '/']) {
                Some(pos) => &name_raw[..pos],
                None => &name_raw,
            };

            if name == "script" || name == "style" || name == "noscript" {
                if !closing {
                    let close_pat = format!("</{name}");
                    let lower_rest = html[i..].to_ascii_lowercase();
                    i = match lower_rest.find(&close_pat) {
                        Some(rel_end) => {
                            let end_pos = i + rel_end;
                            match html[end_pos..].find('>') {
                                Some(rel_gt2) => end_pos + rel_gt2 + 1,
                                None => html.len(),
                            }
                        }
                        None => html.len(),
                    };
                }
                continue;
            }
            if name == "title" {
                in_title = !closing;
                continue;
            }
            match name {
                "b" | "strong" => bold = !closing,
                "i" | "em" => italic = !closing,
                "a" => {
                    link = if closing {
                        String::new()
                    } else {
                        attribute(tag, "href")
                    };
                }
                "br" => {
                    if pre {
                        add_text(&mut page, &mut current, in_title, pre, bold, italic, &link, "\n");
                    } else {
                        flush(&mut page, &mut current, pre);
                    }
                }
                "hr" => {
                    flush(&mut page, &mut current, pre);
                    current.kind = BlockKind::Rule;
                    flush(&mut page, &mut current, pre);
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    flush(&mut page, &mut current, pre);
                    if !closing {
                        current.kind = match name {
                            "h1" => BlockKind::Heading1,
                            "h2" => BlockKind::Heading2,
                            _ => BlockKind::Heading3,
                        };
                    }
                }
                "li" => {
                    flush(&mut page, &mut current, pre);
                    if !closing {
                        current.kind = BlockKind::ListItem;
                    }
                }
                "pre" => {
                    flush(&mut page, &mut current, pre);
                    pre = !closing;
                    if pre {
                        current.kind = BlockKind::Preformatted;
                    }
                }
                "p" | "div" | "ul" | "ol" | "table" | "tr" | "blockquote" | "body" | "section" | "article" | "header"
                | "footer" | "center" | "dd" | "dt" => {
                    flush(&mut page, &mut current, pre);
                }
                "td" | "th" => {
                    add_text(&mut page, &mut current, in_title, pre, bold, italic, &link, " ");
                }
                "img" if !closing => {
                    let alt = attribute(tag, "alt");
                    if !alt.is_empty() {
                        let text = format!("[{alt}]");
                        add_text(&mut page, &mut current, in_title, pre, bold, italic, &link, &text);
                    }
                }
                _ => {}
            }
        }
        flush(&mut page, &mut current, pre);
        page
    }
}

pub fn inert_plugin_note(fl_plugin_name: &str) -> String {
    match fl_plugin_name {
        "Razer Chroma" => "Razer Chroma (keyboard / mouse lighting; not reproduced, the slot is left out)".to_string(),
        "ReWired" => "ReWired (ReWire is discontinued; the channel is left silent)".to_string(),
        "FL Studio Mobile Rack FX" => "FL Studio Mobile Rack FX (its modules are not reproduced; the slot is left out)".to_string(),
        "FL Studio Mobile" | "FL Studio Mobile Rack" => {
            format!("{fl_plugin_name} (its instruments are not reproduced; played with a LYNX SHARE synth preset)")
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(v: &[i32]) -> Vec<u8> {
        let mut out = Vec::with_capacity(v.len() * 4);
        for &x in v {
            out.extend_from_slice(&x.to_le_bytes());
        }
        out
    }

    #[test]
    fn fl165g_mute2_channels_and_switch() {
        use mute2::*;
        assert!(sound_on(0.5) && sound_on(1.0) && !sound_on(0.49) && !sound_on(0.0));
        assert_eq!(channel_of(0.0), Channel::Left);
        assert_eq!(channel_of(1.0 / 3.0), Channel::Both);
        assert_eq!(channel_of(2.0 / 3.0), Channel::Right);
        assert_eq!(channel_of(1.0), Channel::Right);
        assert_eq!(channel_of(0.5), Channel::Right);
        assert_eq!(channel_of(0.16), Channel::Left);
        assert_eq!(param_text(MUTE, 1.0), "On");
        assert_eq!(param_text(MUTE, 0.0), "Off");
        assert_eq!(param_text(CHANNEL, 1.0 / 3.0), "L + R");

        for c in [Channel::Left, Channel::Both, Channel::Right] {
            for m in [0.0f32, 1.0f32] {
                let mut l = vec![0.5f32; 64];
                let mut r = vec![-0.25f32; 64];
                process(&mut l, &mut r, 64, m, channel_value(c));
                let l_on = l[10] != 0.0;
                let r_on = r[10] != 0.0;
                if m >= 0.5 {
                    assert!(l_on && r_on && l[63] == 0.5 && r[0] == -0.25);
                } else {
                    assert_eq!(l_on, c == Channel::Right);
                    assert_eq!(r_on, c == Channel::Left);
                }
            }
        }

        let p1 = parse(&ints(&[1, 1, 0])).unwrap();
        assert!(sound_on(p1[MUTE]) && channel_of(p1[CHANNEL]) == Channel::Left);
        let p2 = parse(&ints(&[1, 0, 2])).unwrap();
        assert!(!sound_on(p2[MUTE]) && channel_of(p2[CHANNEL]) == Channel::Right);
        assert!(parse(&ints(&[1, 0])).is_none());
        assert!(parse(&ints(&[7, 0, 0])).is_none());

        let mut fx = make();
        fx.prepare(48000.0);
        let mut p: EffectParams = [0.0f32; 192];
        p[MUTE] = 0.0;
        p[CHANNEL] = channel_value(Channel::Left);
        let mut l = vec![1.0f32; 32];
        let mut r = vec![1.0f32; 32];
        fx.process(&mut l, &mut r, 32, &p, 120.0);
        assert_eq!(l[5], 0.0);
        assert_eq!(r[5], 1.0);
    }

    #[test]
    fn fl165g_big_clock_metadata() {
        use bigclock::*;
        assert_eq!(display_of(display_value(Display::MinSecHundredths)), Display::MinSecHundredths);
        assert_eq!(param_text(DISPLAY, 1.0), "Bar:Step:Tick");
        assert_eq!(display_name(Display::BarBeatTick), "Bar:Beat:Tick");
        assert_eq!(display_name(Display::MinSecHundredths), "Min:Sec:Hundredths");
    }

    #[test]
    fn fl165g_tuner_state_and_detection() {
        use tuner::*;
        let p1 = parse(&ints(&[1, 3000, 1, 0, 2])).unwrap();
        assert!((reference_hz(p1[REFERENCE]) - 440.0).abs() < 1e-9);
        assert_eq!(p1[REACTIVITY], 1.0);
        assert!(!bass_on(p1[BASS]));
        assert_eq!(visual_of(p1[VISUAL]), Visual::Dial);

        let p2 = parse(&ints(&[1, 3000, 0, 1, 1])).unwrap();
        assert_eq!(p2[REACTIVITY], 0.5);
        assert!(bass_on(p2[BASS]));
        assert_eq!(visual_of(p2[VISUAL]), Visual::Basic);

        assert_eq!(param_text(REFERENCE, 0.5), "440.0 Hz");
        assert_eq!(param_text(REACTIVITY, 0.5), "Average");
        assert_eq!(param_text(VISUAL, 1.0), "Dial");
        assert_eq!(note_name(61), "C#");
        assert_eq!(octave_of(60), 4);
        assert_eq!(octave_of(59), 3);

        let cases: [(f64, f32, bool, f64, i32, f64); 9] = [
            (440.0, 1.0, false, 440.0, 69, 0.0),
            (442.3, 1.0, false, 440.0, 69, 9.0),
            (82.41, 0.0, false, 440.0, 40, 0.0),
            (55.0, 0.5, false, 440.0, 33, 0.0),
            (30.87, 1.0, true, 440.0, 23, 0.0),
            (2093.0, 0.0, false, 440.0, 96, 0.0),
            (4186.0, 1.0, false, 440.0, 108, 0.0),
            (432.0, 1.0, false, 432.0, 69, 0.0),
            (261.63, 0.3, false, 440.0, 60, 0.0),
        ];
        for (hz, react, is_bass, a4, note, cents) in cases {
            let mut a = Analyzer::new();
            a.prepare(48000.0);
            a.set_options(a4, react, is_bass);
            let mut block = vec![0.0f32; 256];
            let mut phase = 0.0f64;
            for _ in 0..(48000 * 2 / 256) {
                for x in &mut block {
                    *x = (0.3 * phase.sin() + 0.1 * (2.0 * phase).sin()) as f32;
                    phase += 2.0 * std::f64::consts::PI * hz / 48000.0;
                }
                a.push(&block);
            }
            let r = a.reading();
            assert!(r.valid && r.note == note && (r.cents - cents).abs() < 2.0, "hz={hz}: {r:?}");
        }

        // silence clears the display
        let mut a = Analyzer::new();
        a.prepare(48000.0);
        let zero = vec![0.0f32; 48000];
        a.push(&zero);
        assert!(!a.reading().valid);
    }

    #[test]
    fn fl165g_html_notebook() {
        use htmlnotebook::*;
        let google = "http://www.google.com/";
        let mut state = vec![1, 0, 0, 0, 22];
        state.extend_from_slice(google.as_bytes());
        assert_eq!(address(&state), google);
        assert!(is_web_address(google));
        assert!(!is_web_address("C:\\notes\\a.html"));
        assert!(address(&[1, 0, 0, 0, 0]).is_empty());
        assert!(address(&[]).is_empty());
        assert!(address(&[1, 0, 0, 0, 9, b'a']).is_empty());
        assert_eq!(state_for(google), state);

        let page = parse(
            "<html><head><title>My &amp; notes</title><style>p{color:red}</style><script>var a='<p>x</p>';</script></head>\
             <body><h1>Title</h1><p>Some   <b>bold</b>\n text &copy; <a href=\"x.html\">link</a></p>\
             <ul><li>one</li><li>two</li></ul><!-- hidden --><hr><pre>a  b\nc</pre></body></html>",
        );
        assert_eq!(page.title, "My & notes");
        assert_eq!(page.blocks.len(), 6);
        assert_eq!(page.blocks[0].kind, BlockKind::Heading1);
        assert_eq!(page.blocks[0].runs[0].text, "Title");
        let p = &page.blocks[1];
        assert_eq!(p.kind, BlockKind::Paragraph);
        assert_eq!(p.runs.len(), 4);
        assert_eq!(p.runs[0].text, "Some ");
        assert!(p.runs[1].bold && p.runs[1].text == "bold");
        assert_eq!(p.runs[2].text, " text \u{a9} ");
        assert_eq!(p.runs[3].link, "x.html");
        assert_eq!(p.runs[3].text, "link");
        assert_eq!(page.blocks[2].kind, BlockKind::ListItem);
        assert_eq!(page.blocks[3].kind, BlockKind::ListItem);
        assert_eq!(page.blocks[3].runs[0].text, "two");
        assert_eq!(page.blocks[4].kind, BlockKind::Rule);
        assert_eq!(page.blocks[5].kind, BlockKind::Preformatted);
        assert_eq!(page.blocks[5].runs[0].text, "a  b\nc");
    }

    #[test]
    fn fl165g_inert_notes() {
        assert!(!inert_plugin_note("Razer Chroma").is_empty());
        assert!(!inert_plugin_note("ReWired").is_empty());
        assert!(!inert_plugin_note("FL Studio Mobile Rack FX").is_empty());
        assert!(inert_plugin_note("Fruity Limiter").is_empty());
    }
}
