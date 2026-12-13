//! MIDI controller profiles: the file format's model and its parser. Port of
//! `core/ControllerProfile.{h,cpp}`. A profile is data only: what a device's buttons, knobs,
//! faders and pads do and what LYNX sends back.

use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum Command {
    #[default]
    Play,
    Stop,
    Record,
    Loop,
    Metronome,
    TapTempo,
    Rewind,
    Forward,
    Undo,
    PreviousPattern,
    NextPattern,
    Count,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MessageKind {
    Note,
    #[default]
    Cc,
    Bend,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ValueMode {
    #[default]
    Absolute,
    RelativeSign,
    RelativeTwos,
    RelativeOffset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Action {
    #[default]
    None,
    Command,
    Jog,
    MixerVolume,
    MixerPan,
    MixerMute,
    MixerSolo,
    MixerArm,
    MixerSelect,
    MixerTouch,
    MasterVolume,
    MasterTouch,
    MixerBankLeft,
    MixerBankRight,
    MixerStripLeft,
    MixerStripRight,
    ChannelVolume,
    ChannelPan,
    ChannelMute,
    ChannelSelect,
    ChannelBankLeft,
    ChannelBankRight,
    ChannelPrevious,
    ChannelNext,
    PluginParam,
    PluginPageLeft,
    PluginPageRight,
    PadNote,
    PadStep,
    Layer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Feedback {
    #[default]
    Command,
    MixerVolume,
    MixerPan,
    MixerMute,
    MixerSolo,
    MixerArm,
    MixerSelect,
    MasterVolume,
    ChannelVolume,
    ChannelPan,
    ChannelMute,
    ChannelSelect,
    PluginParam,
    PadStep,
    Layer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Encoding {
    #[default]
    Plain,
    RingDot,
    RingPan,
    RingWrap,
    RingSpread,
}

// "selected" as a strip: the selected mixer track / channel instead of a place in the bank.
pub const SELECTED_STRIP: i32 = -1;

// A message, or a run of them: `count` consecutive numbers (or channels), element i is strip `strip + i`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageRange {
    pub kind: MessageKind,
    pub channel: i32, // 0…15, -1 = any (inputs only)
    pub number: i32,
    pub count: i32,
    pub channel_range: bool,
}

impl Default for MessageRange {
    fn default() -> Self {
        Self { kind: MessageKind::Cc, channel: -1, number: 0, count: 1, channel_range: false }
    }
}

impl MessageRange {
    // The element (0…count - 1) a message is, or -1.
    pub fn element(&self, k: MessageKind, ch: i32, num: i32) -> i32 {
        if k != self.kind {
            return -1;
        }
        if self.channel_range {
            if self.kind != MessageKind::Bend && num != self.number {
                return -1;
            }
            let i = ch - self.channel;
            return if i >= 0 && i < self.count { i } else { -1 };
        }
        if self.channel >= 0 && ch != self.channel {
            return -1;
        }
        if self.kind == MessageKind::Bend {
            return 0;
        }
        let i = num - self.number;
        if i >= 0 && i < self.count { i } else { -1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub message: MessageRange,
    pub value: i32,  // only this data value (-1 = any)
    pub layer: i32,  // only while this layer is active (-1 = always)
    pub action: Action,
    pub arg: i32,    // Command / layer index
    pub strip: i32,  // the first element's strip
    pub mode: ValueMode,
    pub pickup: bool,
    pub step: f32,
    pub key: i32, // padNote: the first element's key
    pub line: i32,
}

impl Default for Binding {
    fn default() -> Self {
        Self {
            message: MessageRange::default(),
            value: -1,
            layer: -1,
            action: Action::None,
            arg: 0,
            strip: 0,
            mode: ValueMode::Absolute,
            pickup: true,
            step: 0.01,
            key: 60,
            line: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FeedbackLine {
    pub what: Feedback,
    pub arg: i32,
    pub strip: i32,
    pub layer: i32,
    pub message: MessageRange,
    pub on: i32,
    pub off: i32,
    pub encoding: Encoding,
    pub line: i32,
}

impl Default for FeedbackLine {
    fn default() -> Self {
        Self {
            what: Feedback::Command,
            arg: 0,
            strip: 0,
            layer: -1,
            message: MessageRange::default(),
            on: 127,
            off: 0,
            encoding: Encoding::Plain,
            line: 0,
        }
    }
}

// What a display row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DisplayText {
    #[default]
    MixerName,
    MixerVolume,
    MixerPan,
    ChannelName,
    ChannelVolume,
    ChannelPan,
    PluginParamName,
    PluginParamValue,
    SelectedMixerName,
    SelectedChannelName,
    PluginName,
    LayerName,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DisplayRow {
    pub row: i32, // 0-based
    pub layer: i32,
    pub what: DisplayText,
    pub text: String,
}

impl Default for DisplayRow {
    fn default() -> Self {
        Self { row: 0, layer: -1, what: DisplayText::MixerName, text: String::new() }
    }
}

// A SysEx text display: `write` is the message with place holders, sent once per changed cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub write: Vec<i32>, // bytes 0…255 or a token
    pub width: i32,
    pub cells: i32,
    pub rows: Vec<DisplayRow>,
}

impl Display {
    pub const POS: i32 = -1; // row × cells × width + cell × width
    pub const ROW: i32 = -2;
    pub const CELL: i32 = -3;
    pub const TEXT: i32 = -4;
}

impl Default for Display {
    fn default() -> Self {
        Self { write: Vec::new(), width: 7, cells: 8, rows: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: String,   // the file's name without its extension
    pub name: String, // as the Controller type list shows it
    pub maker: String,
    pub sources: Vec<String>,
    pub match_: Vec<String>, // port name patterns ('*' = anything; case does not matter)
    pub exclude: Vec<String>,
    pub group: String,
    pub strips: i32,
    pub layers: Vec<String>,
    pub init: Vec<Vec<u8>>,
    pub exit: Vec<Vec<u8>>,
    pub bindings: Vec<Binding>,
    pub feedback: Vec<FeedbackLine>,
    pub display: Display,
    pub user: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            maker: String::new(),
            sources: Vec::new(),
            match_: Vec::new(),
            exclude: Vec::new(),
            group: String::new(),
            strips: 8,
            layers: Vec::new(),
            init: Vec::new(),
            exit: Vec::new(),
            bindings: Vec::new(),
            feedback: Vec::new(),
            display: Display::default(),
            user: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ParseResult {
    pub profile: Profile,
    pub errors: Vec<String>,
}

impl ParseResult {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }
}

// ---- the parser ----

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}
fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}
fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_string).collect()
}
fn list(s: &str) -> Vec<String> {
    s.split(',').map(trim).filter(|x| !x.is_empty()).map(str::to_string).collect()
}
fn number(s: &str, base: u32) -> Option<i32> {
    if s.is_empty() {
        return None;
    }
    let mut text = s;
    let mut base = base;
    if text.len() > 2 && text.starts_with('0') && matches!(text.as_bytes()[1], b'x' | b'X') {
        text = &text[2..];
        base = 16;
    }
    let v = i64::from_str_radix(text.trim_start(), base).ok()?;
    if !(-100000..=100000).contains(&v) {
        return None;
    }
    Some(v as i32)
}
// "5" or "3-10": first and count
fn range(s: &str, low: i32, high: i32) -> Option<(i32, i32)> {
    let dash = s.match_indices('-').map(|(i, _)| i).find(|&i| i >= 1);
    let a = number(dash.map(|d| &s[..d]).unwrap_or(s), 10)?;
    let b = match dash {
        Some(d) => number(&s[d + 1..], 10)?,
        None => a,
    };
    if a < low || b > high || b < a {
        return None;
    }
    Some((a, b - a + 1))
}

fn named_action(name: &str) -> Option<(Action, i32)> {
    let (a, arg) = match name {
        "transport.play" => (Action::Command, Command::Play),
        "transport.stop" => (Action::Command, Command::Stop),
        "transport.record" => (Action::Command, Command::Record),
        "transport.loop" => (Action::Command, Command::Loop),
        "transport.metronome" => (Action::Command, Command::Metronome),
        "transport.tap" => (Action::Command, Command::TapTempo),
        "transport.rewind" => (Action::Command, Command::Rewind),
        "transport.forward" => (Action::Command, Command::Forward),
        "edit.undo" => (Action::Command, Command::Undo),
        "pattern.previous" => (Action::Command, Command::PreviousPattern),
        "pattern.next" => (Action::Command, Command::NextPattern),
        "transport.jog" => (Action::Jog, Command::Play),
        "mixer.volume" => (Action::MixerVolume, Command::Play),
        "mixer.pan" => (Action::MixerPan, Command::Play),
        "mixer.mute" => (Action::MixerMute, Command::Play),
        "mixer.solo" => (Action::MixerSolo, Command::Play),
        "mixer.arm" => (Action::MixerArm, Command::Play),
        "mixer.select" => (Action::MixerSelect, Command::Play),
        "mixer.touch" => (Action::MixerTouch, Command::Play),
        "master.volume" => (Action::MasterVolume, Command::Play),
        "master.touch" => (Action::MasterTouch, Command::Play),
        "mixer.bank.left" => (Action::MixerBankLeft, Command::Play),
        "mixer.bank.right" => (Action::MixerBankRight, Command::Play),
        "mixer.strip.left" => (Action::MixerStripLeft, Command::Play),
        "mixer.strip.right" => (Action::MixerStripRight, Command::Play),
        "channel.volume" => (Action::ChannelVolume, Command::Play),
        "channel.pan" => (Action::ChannelPan, Command::Play),
        "channel.mute" => (Action::ChannelMute, Command::Play),
        "channel.select" => (Action::ChannelSelect, Command::Play),
        "channel.bank.left" => (Action::ChannelBankLeft, Command::Play),
        "channel.bank.right" => (Action::ChannelBankRight, Command::Play),
        "channel.previous" => (Action::ChannelPrevious, Command::Play),
        "channel.next" => (Action::ChannelNext, Command::Play),
        "plugin.param" => (Action::PluginParam, Command::Play),
        "plugin.page.left" => (Action::PluginPageLeft, Command::Play),
        "plugin.page.right" => (Action::PluginPageRight, Command::Play),
        "pad.note" => (Action::PadNote, Command::Play),
        "pad.step" => (Action::PadStep, Command::Play),
        "layer" => (Action::Layer, Command::Play),
        "ignore" => (Action::None, Command::Play),
        _ => return None,
    };
    // only a command carries an arg; the other actions have none
    Some((a, if a == Action::Command { arg as i32 } else { 0 }))
}

fn named_feedback(name: &str) -> Option<(Feedback, i32)> {
    let (f, arg) = match name {
        "transport.play" => (Feedback::Command, Command::Play),
        "transport.stop" => (Feedback::Command, Command::Stop),
        "transport.record" => (Feedback::Command, Command::Record),
        "transport.loop" => (Feedback::Command, Command::Loop),
        "transport.metronome" => (Feedback::Command, Command::Metronome),
        "mixer.volume" => (Feedback::MixerVolume, Command::Play),
        "mixer.pan" => (Feedback::MixerPan, Command::Play),
        "mixer.mute" => (Feedback::MixerMute, Command::Play),
        "mixer.solo" => (Feedback::MixerSolo, Command::Play),
        "mixer.arm" => (Feedback::MixerArm, Command::Play),
        "mixer.select" => (Feedback::MixerSelect, Command::Play),
        "master.volume" => (Feedback::MasterVolume, Command::Play),
        "channel.volume" => (Feedback::ChannelVolume, Command::Play),
        "channel.pan" => (Feedback::ChannelPan, Command::Play),
        "channel.mute" => (Feedback::ChannelMute, Command::Play),
        "channel.select" => (Feedback::ChannelSelect, Command::Play),
        "plugin.param" => (Feedback::PluginParam, Command::Play),
        "pad.step" => (Feedback::PadStep, Command::Play),
        "layer" => (Feedback::Layer, Command::Play),
        _ => return None,
    };
    Some((f, if f == Feedback::Command { arg as i32 } else { 0 }))
}

fn named_display_text(name: &str) -> Option<DisplayText> {
    Some(match name {
        "mixer.name" => DisplayText::MixerName,
        "mixer.volume" => DisplayText::MixerVolume,
        "mixer.pan" => DisplayText::MixerPan,
        "channel.name" => DisplayText::ChannelName,
        "channel.volume" => DisplayText::ChannelVolume,
        "channel.pan" => DisplayText::ChannelPan,
        "plugin.param.name" => DisplayText::PluginParamName,
        "plugin.param.value" => DisplayText::PluginParamValue,
        "mixer.selected.name" => DisplayText::SelectedMixerName,
        "channel.selected.name" => DisplayText::SelectedChannelName,
        "plugin.name" => DisplayText::PluginName,
        "layer.name" => DisplayText::LayerName,
        _ => return None,
    })
}

fn takes_strip_action(a: Action) -> bool {
    matches!(
        a,
        Action::MixerVolume
            | Action::MixerPan
            | Action::MixerMute
            | Action::MixerSolo
            | Action::MixerArm
            | Action::MixerSelect
            | Action::MixerTouch
            | Action::ChannelVolume
            | Action::ChannelPan
            | Action::ChannelMute
            | Action::ChannelSelect
            | Action::PluginParam
            | Action::PadNote
            | Action::PadStep
    )
}

fn takes_strip_feedback(f: Feedback) -> bool {
    !matches!(f, Feedback::Command | Feedback::MasterVolume | Feedback::Layer)
}

struct Parser<'a> {
    p: &'a mut Profile,
    errors: &'a mut Vec<String>,
    line: i32,
}

impl Parser<'_> {
    fn error(&mut self, what: impl AsRef<str>) {
        self.errors.push(format!("line {}: {}", self.line, what.as_ref()));
    }

    fn layer_index(&mut self, name: &str) -> i32 {
        for (i, l) in self.p.layers.iter().enumerate() {
            if lower(l) == lower(name) {
                return i as i32;
            }
        }
        self.error(format!("unknown layer '{name}' (list it in [device] layers = ...)"));
        -1
    }

    // "note 0-7 ch 1", "cc 16", "bend ch 1-8"; leaves the words it did not use in `rest`
    fn message(&mut self, w: &[String], m: &mut MessageRange, rest: &mut Vec<String>, need_channel: bool) -> bool {
        if w.is_empty() {
            self.error("a message is missing (note, cc or bend)");
            return false;
        }
        let kind = lower(&w[0]);
        let mut i = 1;
        *m = MessageRange::default();
        m.kind = match kind.as_str() {
            "note" => MessageKind::Note,
            "cc" => MessageKind::Cc,
            "bend" => MessageKind::Bend,
            _ => {
                self.error(format!("unknown message '{}' (note, cc or bend)", w[0]));
                return false;
            }
        };
        if m.kind != MessageKind::Bend {
            let Some((first, count)) = w.get(i).and_then(|x| range(x, 0, 127)) else {
                self.error(format!("'{kind}' needs a number 0-127 or a range like 16-23"));
                return false;
            };
            m.number = first;
            m.count = count;
            i += 1;
        }
        if i + 1 < w.len() && lower(&w[i]) == "ch" {
            let Some((first, count)) = range(&w[i + 1], 1, 16) else {
                self.error("'ch' needs a MIDI channel 1-16 or a range like 1-8");
                return false;
            };
            m.channel = first - 1;
            if count > 1 {
                if m.count > 1 {
                    self.error("a line can have a range of numbers or of channels, not both");
                    return false;
                }
                m.count = count;
                m.channel_range = true;
            }
            i += 2;
        } else if need_channel {
            self.error("the MIDI channel is missing (ch 1-16)");
            return false;
        }
        *rest = w[i..].to_vec();
        true
    }

    // "1", "selected" (strips are 1-based in the file)
    fn strip(&mut self, s: &str, out: &mut i32) -> bool {
        if lower(s) == "selected" {
            *out = SELECTED_STRIP;
            return true;
        }
        if let Some(n) = number(s, 10) {
            if (1..=256).contains(&n) {
                *out = n - 1;
                return true;
            }
        }
        self.error(format!("'{s}' is not a strip (a number from 1, or 'selected')"));
        false
    }

    fn option(word: &str) -> Option<(String, String)> {
        let eq = word.find('=')?;
        if eq == 0 {
            return None;
        }
        Some((lower(&word[..eq]), word[eq + 1..].to_string()))
    }

    fn input(&mut self, lhs: &str, rhs: &str) {
        let mut b = Binding { line: self.line, ..Default::default() };
        let mut rest = Vec::new();
        if !self.message(&words(lhs), &mut b.message, &mut rest, false) {
            return;
        }
        if rest.len() == 2 && lower(&rest[0]) == "value" {
            let Some(v) = number(&rest[1], 10) else {
                return self.error("'value' needs a number 0-127");
            };
            if !(0..=127).contains(&v) {
                return self.error("'value' needs a number 0-127");
            }
            b.value = v;
        } else if !rest.is_empty() {
            return self.error(format!("unexpected '{}'", rest[0]));
        }

        let w = words(rhs);
        if w.is_empty() {
            return self.error("the action is missing");
        }
        let Some((action, arg)) = named_action(&lower(&w[0])) else {
            return self.error(format!("unknown action '{}'", w[0]));
        };
        b.action = action;
        b.arg = arg;
        if b.message.kind == MessageKind::Bend {
            b.pickup = false; // (motor faders; "pickup=on" turns it on)
        }
        let mut i = 1;
        if b.action == Action::Layer {
            if i >= w.len() {
                return self.error("'layer' needs a layer name");
            }
            b.arg = self.layer_index(&w[i]);
            i += 1;
            if b.arg < 0 {
                return;
            }
        } else if i < w.len() && Self::option(&w[i]).is_none() {
            if !takes_strip_action(b.action) {
                return self.error(format!("'{}' takes no strip", w[0]));
            }
            if !self.strip(&w[i], &mut b.strip) {
                return;
            }
            i += 1;
        }
        while i < w.len() {
            let Some((key, value)) = Self::option(&w[i]) else {
                return self.error(format!("unexpected '{}'", w[i]));
            };
            let v = lower(&value);
            match key.as_str() {
                "mode" => {
                    b.mode = match v.as_str() {
                        "abs" | "absolute" => ValueMode::Absolute,
                        "sign" => ValueMode::RelativeSign,
                        "twos" => ValueMode::RelativeTwos,
                        "offset" => ValueMode::RelativeOffset,
                        _ => return self.error(format!("unknown mode '{value}' (abs, sign, twos, offset)")),
                    }
                }
                "pickup" => {
                    if v != "on" && v != "off" {
                        return self.error("pickup is on or off");
                    }
                    b.pickup = v == "on";
                }
                "step" => match value.parse::<f32>() {
                    Ok(s) if s > 0.0 && s <= 1.0 => b.step = s,
                    _ => return self.error("step is a number above 0, up to 1"),
                },
                "layer" => {
                    b.layer = self.layer_index(&value);
                    if b.layer < 0 {
                        return;
                    }
                }
                "key" => match number(&value, 10) {
                    Some(k) if (0..=127).contains(&k) => b.key = k,
                    _ => return self.error("key is a note number 0-127"),
                },
                _ => return self.error(format!("unknown option '{key}'")),
            }
            i += 1;
        }
        if b.strip == SELECTED_STRIP && b.message.count > 1 {
            return self.error("'selected' cannot be used with a range");
        }
        self.p.bindings.push(b);
    }

    fn feedback(&mut self, lhs: &str, rhs: &str) {
        let mut f = FeedbackLine { line: self.line, ..Default::default() };
        let l = words(lhs);
        if l.is_empty() {
            return self.error("the state is missing");
        }
        let Some((what, arg)) = named_feedback(&lower(&l[0])) else {
            return self.error(format!("unknown state '{}'", l[0]));
        };
        f.what = what;
        f.arg = arg;
        if f.what == Feedback::Layer {
            if l.len() != 2 {
                return self.error("'layer' needs a layer name");
            }
            f.arg = self.layer_index(&l[1]);
            if f.arg < 0 {
                return;
            }
        } else if l.len() == 2 {
            if !takes_strip_feedback(f.what) {
                return self.error(format!("'{}' takes no strip", l[0]));
            }
            if !self.strip(&l[1], &mut f.strip) {
                return;
            }
        } else if l.len() > 2 {
            return self.error(format!("unexpected '{}'", l[2]));
        }

        let mut rest = Vec::new();
        if !self.message(&words(rhs), &mut f.message, &mut rest, true) {
            return;
        }
        for word in rest {
            let Some((key, value)) = Self::option(&word) else {
                return self.error(format!("unexpected '{word}'"));
            };
            let v = lower(&value);
            match key.as_str() {
                "on" | "off" => match number(&value, 10) {
                    Some(n) if (0..=127).contains(&n) => {
                        if key == "on" {
                            f.on = n;
                        } else {
                            f.off = n;
                        }
                    }
                    _ => return self.error(format!("{key} is a value 0-127")),
                },
                "ring" => {
                    f.encoding = match v.as_str() {
                        "dot" => Encoding::RingDot,
                        "pan" => Encoding::RingPan,
                        "wrap" => Encoding::RingWrap,
                        "spread" => Encoding::RingSpread,
                        _ => return self.error(format!("unknown ring '{value}' (dot, pan, wrap, spread)")),
                    }
                }
                "layer" => {
                    f.layer = self.layer_index(&value);
                    if f.layer < 0 {
                        return;
                    }
                }
                _ => return self.error(format!("unknown option '{key}'")),
            }
        }
        if f.strip == SELECTED_STRIP && f.message.count > 1 {
            return self.error("'selected' cannot be used with a range");
        }
        self.p.feedback.push(f);
    }

    fn bytes(&mut self, s: &str, out: &mut Vec<u8>) -> bool {
        for w in words(s) {
            match number(&w, 16) {
                Some(v) if (0..=255).contains(&v) => out.push(v as u8),
                _ => {
                    self.error(format!("'{w}' is not a byte (two hex digits)"));
                    return false;
                }
            }
        }
        if out.is_empty() {
            self.error("the bytes are missing");
        }
        !out.is_empty()
    }

    fn display(&mut self, lhs: &str, rhs: &str) {
        let l = words(&lower(lhs));
        if l.is_empty() {
            return;
        }
        if l[0] == "write" {
            self.p.display.write.clear();
            for w in words(rhs) {
                let t = lower(&w);
                let token = match t.as_str() {
                    "{pos}" => Some(Display::POS),
                    "{row}" => Some(Display::ROW),
                    "{cell}" => Some(Display::CELL),
                    "{text}" => Some(Display::TEXT),
                    _ => None,
                };
                if let Some(token) = token {
                    self.p.display.write.push(token);
                } else if let Some(v) = number(&w, 16) {
                    if (0..=255).contains(&v) {
                        self.p.display.write.push(v);
                    } else {
                        return self.error(format!("'{w}' is not a byte or {{pos}}, {{row}}, {{cell}}, {{text}}"));
                    }
                } else {
                    return self.error(format!("'{w}' is not a byte or {{pos}}, {{row}}, {{cell}}, {{text}}"));
                }
            }
        } else if l[0] == "width" || l[0] == "cells" {
            match number(trim(rhs), 10) {
                Some(n) if (1..=64).contains(&n) => {
                    if l[0] == "width" {
                        self.p.display.width = n;
                    } else {
                        self.p.display.cells = n;
                    }
                }
                _ => return self.error(format!("{} is a number 1-64", l[0])),
            }
        } else if l[0] == "row" && l.len() == 2 {
            let Some(n) = number(&l[1], 10) else {
                return self.error("'row' needs a row number from 1");
            };
            if !(1..=16).contains(&n) {
                return self.error("'row' needs a row number from 1");
            }
            let mut row = DisplayRow { row: n - 1, ..Default::default() };
            let mut value = trim(rhs).to_string();
            // an option at the end: layer=<name>
            if let Some(at) = value.rfind(" layer=") {
                row.layer = self.layer_index(trim(&value[at + 7..]));
                if row.layer < 0 {
                    return;
                }
                value = trim(&value[..at]).to_string();
            }
            if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
                row.what = DisplayText::Text;
                row.text = value[1..value.len() - 1].to_string();
            } else if let Some(what) = named_display_text(&lower(&value)) {
                row.what = what;
            } else {
                return self.error(format!("unknown display text '{value}'"));
            }
            self.p.display.rows.push(row);
        } else {
            self.error(format!("unknown display setting '{lhs}'"));
        }
    }
}

pub fn parse_profile(text: &str, id: &str, base: Option<&Library>) -> ParseResult {
    let mut result = ParseResult::default();
    result.profile.id = id.to_string();
    let mut section = String::new();
    let mut any = false;

    // The borrow of `result.profile` and `result.errors` lives in the parser, so all access goes through it.
    let mut parser = Parser { p: &mut result.profile, errors: &mut result.errors, line: 0 };

    for raw in text.split('\n') {
        parser.line += 1;
        let raw = if parser.line == 1 { raw.strip_prefix('\u{feff}').unwrap_or(raw) } else { raw };
        let mut line = trim(raw).to_string();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                parser.error("a section name ends with ']'");
                continue;
            }
            section = lower(trim(&line[1..line.len() - 1]));
            if !matches!(section.as_str(), "device" | "init" | "exit" | "input" | "feedback" | "display") {
                parser.error(format!("unknown section [{section}]"));
            }
            continue;
        }
        if section != "device" {
            // (a source or a name may hold a '#')
            if let Some(hash) = line.find(" #") {
                line = trim(&line[..hash]).to_string();
            }
        }
        let Some(eq) = line.find('=') else {
            parser.error("'=' is missing");
            continue;
        };
        let lhs = trim(&line[..eq]).to_string();
        let rhs = trim(&line[eq + 1..]).to_string();
        any = true;

        match section.as_str() {
            "device" => {
                let key = lower(&lhs);
                match key.as_str() {
                    "extends" => {
                        let parent = base.and_then(|l| l.find(&rhs));
                        let Some(parent) = parent else {
                            parser.error(format!("extends: no profile '{rhs}'"));
                            continue;
                        };
                        let name = parser.p.name.clone();
                        let maker = parser.p.maker.clone();
                        let match_ = parser.p.match_.clone();
                        let exclude = parser.p.exclude.clone();
                        let mut sources = parser.p.sources.clone();
                        *parser.p = (*parent).clone();
                        parser.p.id = id.to_string();
                        parser.p.name = name;
                        parser.p.maker = maker;
                        parser.p.match_ = match_;
                        parser.p.exclude = exclude;
                        sources.extend(parent.sources.iter().cloned());
                        parser.p.sources = sources;
                        parser.p.user = false;
                    }
                    "name" => parser.p.name = rhs,
                    "maker" => parser.p.maker = rhs,
                    "source" => parser.p.sources.push(rhs),
                    "group" => parser.p.group = rhs,
                    "match" | "exclude" => {
                        let target = if key == "match" { &mut parser.p.match_ } else { &mut parser.p.exclude };
                        target.extend(list(&rhs));
                    }
                    "layers" => {
                        if !parser.p.bindings.is_empty() || !parser.p.feedback.is_empty() || !parser.p.display.rows.is_empty() {
                            parser.error("layers must come before the lines that use them");
                        } else {
                            parser.p.layers = list(&rhs);
                        }
                    }
                    "strips" => match number(&rhs, 10) {
                        Some(n) if (1..=64).contains(&n) => parser.p.strips = n,
                        _ => parser.error("strips is a number 1-64"),
                    },
                    _ => parser.error(format!("unknown device setting '{lhs}'")),
                }
            }
            "init" | "exit" => {
                if lower(&lhs) != "send" {
                    parser.error("expected 'send = <hex bytes>'");
                    continue;
                }
                let mut bytes = Vec::new();
                if parser.bytes(&rhs, &mut bytes) {
                    if section == "init" {
                        parser.p.init.push(bytes);
                    } else {
                        parser.p.exit.push(bytes);
                    }
                }
            }
            "input" => parser.input(&lhs, &rhs),
            "feedback" => parser.feedback(&lhs, &rhs),
            "display" => parser.display(&lhs, &rhs),
            _ => parser.error("a line before the first section"),
        }
    }

    if !any {
        parser.errors.push("the file is empty".to_string());
    } else if parser.p.name.is_empty() {
        parser.errors.push("[device] name is missing".to_string());
    }
    if !parser.p.display.rows.is_empty() && parser.p.display.write.is_empty() {
        parser.errors.push("[display] write is missing".to_string());
    }
    result
}

// '*' matches any run of characters; the rest compares without case.
fn wild(pattern: &[u8], text: &[u8]) -> bool {
    let (mut pi, mut ti) = (0, 0);
    while pi < pattern.len() {
        if pattern[pi] == b'*' {
            while pi < pattern.len() && pattern[pi] == b'*' {
                pi += 1;
            }
            if pi == pattern.len() {
                return true;
            }
            while ti < text.len() {
                if wild(&pattern[pi..], &text[ti..]) {
                    return true;
                }
                ti += 1;
            }
            return false;
        }
        if ti >= text.len() || pattern[pi].to_ascii_lowercase() != text[ti].to_ascii_lowercase() {
            return false;
        }
        pi += 1;
        ti += 1;
    }
    ti == text.len()
}

// The length of the longest matching pattern without its wildcards (0 = no match).
pub fn match_score(patterns: &[String], port_name: &str) -> i32 {
    let mut best = 0;
    for pattern in patterns {
        if wild(pattern.as_bytes(), port_name.as_bytes()) {
            best = best.max(1 + pattern.bytes().filter(|&c| c != b'*').count() as i32);
        }
    }
    best
}

// The profiles LYNX knows: the built-in ones and the user's.
#[derive(Clone, Default)]
pub struct Library {
    pub profiles: Vec<Rc<Profile>>,
    pub errors: Vec<String>, // "<file>: line 3: ..." of the files that did not parse
}

impl Library {
    // Adds a file's profile (a user profile replaces a built-in one of the same id). False when it has errors.
    pub fn add(&mut self, text: &str, id: &str, user: bool) -> bool {
        let parsed = parse_profile(text, id, Some(self));
        if !parsed.ok() {
            for e in &parsed.errors {
                self.errors.push(format!("{id}: {e}"));
            }
            return false;
        }
        let mut profile = parsed.profile;
        profile.user = user;
        let made = Rc::new(profile);
        if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == id) {
            *existing = made;
            return true;
        }
        self.profiles.push(made);
        true
    }

    pub fn find(&self, id: &str) -> Option<Rc<Profile>> {
        self.profiles.iter().find(|p| p.id == id).cloned()
    }

    // The profile whose patterns match the port best (user profiles win a tie); None = a generic controller.
    pub fn detect(&self, port_name: &str) -> Option<Rc<Profile>> {
        let mut best: Option<Rc<Profile>> = None;
        let mut best_score = 0;
        for p in &self.profiles {
            if match_score(&p.exclude, port_name) > 0 {
                continue;
            }
            let score = match_score(&p.match_, port_name) * 2 + i32::from(p.user);
            if score > best_score && score >= 2 {
                best_score = score;
                best = Some(p.clone());
            }
        }
        best
    }

    // A device's profile from its setting: "" = detect by the port name, "generic" = none, else that profile.
    pub fn resolve(&self, choice: &str, port_name: &str) -> Option<Rc<Profile>> {
        if choice.is_empty() {
            return self.detect(port_name);
        }
        if choice == GENERIC_CHOICE {
            return None;
        }
        self.find(choice)
    }

    // The built-in profiles (resources/controllers, embedded at build time).
    pub fn built_in() -> Library {
        let mut lib = Library::default();
        for (id, text) in BUILT_IN_PROFILES {
            lib.add(text, id, false);
        }
        lib
    }
}

pub const GENERIC_CHOICE: &str = "generic";

// In the order tools/make_controllers.py writes them: a profile another extends comes first.
pub const BUILT_IN_PROFILES: [(&str, &str); 6] = [
    ("akai-apc-key-25-mk2", include_str!("../../../../resources/controllers/akai-apc-key-25-mk2.lynxctl")),
    ("mackie-control", include_str!("../../../../resources/controllers/mackie-control.lynxctl")),
    ("arturia-keylab-essential-mk3", include_str!("../../../../resources/controllers/arturia-keylab-essential-mk3.lynxctl")),
    ("korg-nanokontrol2", include_str!("../../../../resources/controllers/korg-nanokontrol2.lynxctl")),
    ("mackie-control-xt", include_str!("../../../../resources/controllers/mackie-control-xt.lynxctl")),
    ("novation-launchkey-mk3", include_str!("../../../../resources/controllers/novation-launchkey-mk3.lynxctl")),
];

// The output port that belongs to an input port: the same name, or the system's usual pairs.
pub fn paired_output(input_name: &str, output_names: &[String]) -> String {
    let has = |name: &str| output_names.iter().any(|o| o == name);
    if has(input_name) {
        return input_name.to_string();
    }
    let pairs: [(&str, &str); 6] = [
        ("MIDIIN", "MIDIOUT"),
        (" DAW Out", " DAW In"),
        (" MIDI Out", " MIDI In"),
        (" Out", " In"),
        (" In", " Out"),
        (" Input", " Output"),
    ];
    for (from, to) in pairs {
        let at = if from.starts_with(' ') { input_name.rfind(from) } else { input_name.find(from) };
        let Some(at) = at else { continue };
        if from.starts_with(' ') && at + from.len() != input_name.len() {
            continue; // (the direction words are the name's end)
        }
        let mut candidate = input_name.to_string();
        candidate.replace_range(at..at + from.len(), to);
        if has(&candidate) {
            return candidate;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILE: &str = "\
[device]
name = Test Pad
maker = LYNX
match = *Test*, Test Pad
strips = 4
layers = main, alt

[init]
send = F0 7E 7F 06 01 F7

[input]
note 36-39 ch 1        = mixer.volume 1
note 36-39 ch 1        = mixer.pan 1 mode=sign
cc 16 value 64         = transport.play
cc 20                  = pad.note 2 key=48
cc 21                  = ignore

[feedback]
mixer.volume 1         = cc 16 ch 1 on=127 off=0 ring=dot
transport.play         = note 60 ch 1

[display]
write = F0 00 {row} {cell} {text} F7
width = 6
row 1 = mixer.name
row 2 = \"hello\" layer=alt
";

    #[test]
    fn a_profile_parses() {
        let lib = Library::default();
        let r = parse_profile(PROFILE, "test", Some(&lib));
        assert!(r.ok(), "{:?}", r.errors);
        let p = r.profile;
        assert_eq!(p.id, "test");
        assert_eq!(p.name, "Test Pad");
        assert_eq!(p.strips, 4);
        assert_eq!(p.layers, vec!["main", "alt"]);
        assert_eq!(p.match_, vec!["*Test*", "Test Pad"]);
        assert_eq!(p.init.len(), 1);
        assert_eq!(p.init[0], vec![0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7]);
        assert_eq!(p.bindings.len(), 5);
        let b = &p.bindings[0];
        assert_eq!(b.message.kind, MessageKind::Note);
        assert_eq!((b.message.number, b.message.count, b.message.channel), (36, 4, 0));
        assert_eq!((b.action, b.strip), (Action::MixerVolume, 0));
        assert_eq!(p.bindings[1].mode, ValueMode::RelativeSign);
        assert_eq!(p.bindings[1].strip, 0); // (strips are 0-based inside)
        assert_eq!(p.bindings[2].value, 64);
        assert_eq!(p.bindings[3].key, 48);
        assert_eq!(p.feedback.len(), 2);
        assert_eq!(p.feedback[0].encoding, Encoding::RingDot);
        assert_eq!(p.display.width, 6);
        assert_eq!(p.display.write, vec![0xF0, 0x00, Display::ROW, Display::CELL, Display::TEXT, 0xF7]);
        assert_eq!(p.display.rows[0].what, DisplayText::MixerName);
        assert_eq!(p.display.rows[1].what, DisplayText::Text);
        assert_eq!(p.display.rows[1].text, "hello");
        assert_eq!(p.display.rows[1].layer, 1);
    }

    #[test]
    fn errors_are_reported_with_their_line() {
        let lib = Library::default();
        let r = parse_profile("[device]\nname = X\n[input]\ncc 1 = mixer.volum\n", "bad", Some(&lib));
        assert!(!r.ok());
        assert!(r.errors[0].starts_with("line 4:"));
        assert!(r.errors[0].contains("unknown action"));
        assert!(parse_profile("", "empty", None).errors.contains(&"the file is empty".to_string()));
        assert!(parse_profile("[device]\nmaker = X\n", "noname", None).errors.contains(&"[device] name is missing".to_string()));
        assert!(parse_profile("[display]\nrow 1 = mixer.name\n", "nodata", None).errors.contains(&"[display] write is missing".to_string()));
    }

    #[test]
    fn extends_inherits_and_overrides() {
        let mut lib = Library::default();
        assert!(lib.add("[device]\nname = Base\nmaker = M\nmatch = *Base*\nstrips = 16\n[input]\ncc 1 = mixer.volume\n", "base", false));
        let r = parse_profile("[device]\nname = Child\nmaker = Own\nextends = base\nmatch = *Child*\n", "child", Some(&lib));
        assert!(r.ok(), "{:?}", r.errors);
        let p = r.profile;
        assert_eq!(p.name, "Child");
        assert_eq!(p.maker, "Own");
        assert_eq!(p.group, "");
        assert_eq!(p.match_, vec!["*Child*"]);
        assert_eq!(p.strips, 16);
        assert_eq!(p.bindings.len(), 1);
        assert_eq!(p.sources.len(), 0);
        assert!(parse_profile("[device]\nextends = nope\n", "x", Some(&lib)).errors[0].contains("extends"));
    }

    #[test]
    fn detection_and_output_pairs() {
        let mut lib = Library::default();
        lib.add("[device]\nname = A\nmatch = *Pad*\n", "a", false);
        lib.add("[device]\nname = B\nmatch = *Pad Pro*\n", "b", false);
        lib.add("[device]\nname = C\nmatch = *Pad*\n", "c", true);
        assert_eq!(lib.find("a").unwrap().name, "A");
        assert!(lib.find("none").is_none());
        assert_eq!(lib.detect("My Pad").unwrap().id, "c"); // (a user profile wins the tie)
        assert_eq!(lib.detect("Pad Pro").unwrap().id, "b");
        assert!(lib.detect("Keyboard").is_none());
        assert_eq!(lib.resolve("", "Pad Pro").unwrap().id, "b");
        assert!(lib.resolve(GENERIC_CHOICE, "Pad Pro").is_none());
        assert_eq!(lib.resolve("a", "").unwrap().id, "a");
        assert_eq!(match_score(&["*Pad*".to_string()], "pad"), 4);
        assert_eq!(match_score(&["*Pad*".to_string()], "key"), 0);

        let outs = vec!["MIDIOUT2 (X)".to_string(), "Keyboard Out".to_string()];
        assert_eq!(paired_output("MIDIIN2 (X)", &outs), "MIDIOUT2 (X)");
        assert_eq!(paired_output("Keyboard In", &outs), "Keyboard Out");
        assert_eq!(paired_output("Keyboard Out", &outs), "Keyboard Out");
        assert_eq!(paired_output("Nothing", &outs), "");
    }

    #[test]
    fn the_built_in_profiles_parse() {
        let lib = Library::built_in();
        assert!(lib.errors.is_empty(), "{:?}", lib.errors);
        assert_eq!(lib.profiles.len(), BUILT_IN_PROFILES.len());
        // each has a name (some are chosen by hand, so a match pattern is optional)
        for p in &lib.profiles {
            assert!(!p.name.is_empty(), "{}", p.id);
            assert!(!p.user);
        }
    }
}
