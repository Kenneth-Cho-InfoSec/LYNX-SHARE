//! Non-drawing logic of `src/ui/DemoMode.cpp` (`--demo`, the tutorial pipeline's view operations).
//!
//! Ported: the active flag, the virtual keyboard's name, the export target, the operations list, relay
//! validation, menu-text matching, `param:` targets, modifier keys, argument validation, point/rectangle
//! helpers, the drag path, export formats, MIDI event scheduling and the Mixer route checks. The JUCE
//! component search, the peer gestures, the timers and the engine calls are the host's.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether `--demo` is on.
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// The virtual MIDI input `--demo` adds.
pub const VIRTUAL_KEYBOARD_NAME: &str = "LYNX demo keyboard";

pub fn virtual_keyboard_name() -> &'static str {
    VIRTUAL_KEYBOARD_NAME
}

static EXPORT_TARGET: Mutex<Option<String>> = Mutex::new(None);

/// The file the Export window's Export... button writes instead of asking with a file dialog.
pub fn set_export_target(file: Option<String>) {
    if let Ok(mut target) = EXPORT_TARGET.lock() {
        *target = file;
    }
}

/// Takes (and clears) the export target.
pub fn take_export_target() -> Option<String> {
    EXPORT_TARGET.lock().ok().and_then(|mut target| target.take())
}

/// The operations `--demo` adds to the Remote Control API.
pub fn operations() -> &'static [&'static str] {
    &[
        "ui.window",
        "ui.find",
        "ui.click",
        "ui.hover",
        "ui.list",
        "ui.layout",
        "ui.select_track",
        "ui.show",
        "ui.welcome",
        "ui.clipmenu",
        "ui.polyeditor",
        "ui.open",
        "ui.action",
        "ui.editor",
        "ui.place",
        "ui.polynotes",
        "session.start",
        "session.status",
        "ui.export",
        "file.export",
        "file.save",
        "midi.input",
        "plugin.scan",
        "ui.drag",
        "ui.controlmenu",
        "mixer.route",
        "ui.repaint",
        "ui.type",
        "app.quit",
    ]
}

/// A relay URL a demo session may use: loopback only, with a real port.
pub fn is_local_relay(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    const PREFIXES: [&str; 5] = [
        "http://127.0.0.1:",
        "http://localhost:",
        "http://[::1]:",
        "ws://127.0.0.1:",
        "ws://localhost:",
    ];
    for prefix in PREFIXES {
        if let Some(rest) = url.strip_prefix(prefix) {
            let port = rest.split('/').next().unwrap_or("");
            return !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u32>().is_ok_and(|p| p > 0 && p < 65536);
        }
    }
    false
}

/// A menu item's text for matching: without its shortcut, its `&` mnemonics and trailing dots.
pub fn menu_text(text: &str) -> String {
    let mut text = text
        .split('\t')
        .next()
        .unwrap_or("")
        .replace('&', "")
        .trim()
        .to_string();
    while text.ends_with('.') || text.ends_with('\u{2026}') {
        text.pop();
        text = text.trim_end().to_string();
    }
    text
}

/// What a `param:` target names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomationTargetKind {
    ChannelVolume,
    ChannelPan,
    ChannelParam,
    MixerVolume,
    MixerPan,
    EffectParam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutomationTarget {
    pub kind: AutomationTargetKind,
    pub index: i32,
    pub slot: i32,
    pub param: i32,
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `param:channel.<c>.<p>`, `param:channel.<c>.volume|pan`,
/// `param:insert.<t>.<slot>.<p>`, `param:insert.<t>.volume|pan`.
pub fn parse_param_target(target: &str) -> Option<AutomationTarget> {
    let rest = target.strip_prefix("param:")?;
    let parts: Vec<&str> = rest.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() == 3 && parts[0] == "channel" && is_number(parts[1]) {
        let index = parts[1].parse().ok()?;
        return match parts[2] {
            "volume" => Some(AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index, slot: 0, param: 0 }),
            "pan" => Some(AutomationTarget { kind: AutomationTargetKind::ChannelPan, index, slot: 0, param: 0 }),
            p if is_number(p) => Some(AutomationTarget {
                kind: AutomationTargetKind::ChannelParam,
                index,
                slot: 0,
                param: p.parse().ok()?,
            }),
            _ => None,
        };
    }
    if parts.len() == 3 && parts[0] == "insert" && is_number(parts[1]) {
        let index = parts[1].parse().ok()?;
        return match parts[2] {
            "volume" => Some(AutomationTarget { kind: AutomationTargetKind::MixerVolume, index, slot: 0, param: 0 }),
            "pan" => Some(AutomationTarget { kind: AutomationTargetKind::MixerPan, index, slot: 0, param: 0 }),
            _ => None,
        };
    }
    if parts.len() == 4 && parts[0] == "insert" && parts[1..].iter().all(|p| is_number(p)) {
        return Some(AutomationTarget {
            kind: AutomationTargetKind::EffectParam,
            index: parts[1].parse().ok()?,
            slot: parts[2].parse().ok()?,
            param: parts[3].parse().ok()?,
        });
    }
    None
}

pub const SHIFT: u8 = 1 << 0;
pub const CTRL: u8 = 1 << 1;
pub const ALT: u8 = 1 << 2;
pub const CMD: u8 = 1 << 3;
pub const LEFT_BUTTON: u8 = 1 << 4;
pub const RIGHT_BUTTON: u8 = 1 << 5;

/// `"mods": ["shift", "ctrl"]` as key flags.
pub fn keys_of(mods: &[&str]) -> Result<u8, String> {
    let mut flags = 0;
    for m in mods {
        match m.to_ascii_lowercase().as_str() {
            "shift" => flags |= SHIFT,
            "ctrl" | "control" => flags |= CTRL,
            "alt" => flags |= ALT,
            "cmd" | "command" => flags |= CMD,
            _ => return Err("mods: shift, ctrl, alt or cmd".to_string()),
        }
    }
    Ok(flags)
}

/// A required or optional string argument, as the demo operations read them.
pub fn text_arg(value: Option<&str>, field: &str, required: bool) -> Result<String, String> {
    match value {
        Some(v) if !v.is_empty() => {
            if v.chars().count() > 200 {
                Err(format!("{field} is too long"))
            } else {
                Ok(v.to_string())
            }
        }
        _ if required => Err(format!("{field} must be a non-empty string")),
        _ => Ok(String::new()),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn contains(&self, p: PointF) -> bool {
        p.x >= self.x as f32
            && p.y >= self.y as f32
            && p.x < (self.x + self.width) as f32
            && p.y < (self.y + self.height) as f32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

/// A point in a rectangle: `at` as fractions of its size, else its centre.
pub fn point_in(rect: Rect, at: Option<(f64, f64)>) -> PointF {
    match at {
        Some((x, y)) => PointF {
            x: rect.x as f32 + rect.width as f32 * x.clamp(0.0, 1.0) as f32,
            y: rect.y as f32 + rect.height as f32 * y.clamp(0.0, 1.0) as f32,
        },
        None => PointF {
            x: rect.x as f32 + rect.width as f32 / 2.0,
            y: rect.y as f32 + rect.height as f32 / 2.0,
        },
    }
}

/// The drag path of `ui.drag`: press, a first small move, then smoothstep points, then the release.
pub fn drag_path(from: PointF, to: PointF, seconds: Option<f64>) -> Vec<PointF> {
    let seconds = seconds.map_or(0.6, |s| s.clamp(0.1, 10.0));
    let steps = ((seconds * 1000.0 / 16.0) as i32).max(4);
    let mut path = Vec::with_capacity(steps as usize + 3);
    path.push(from);
    path.push(PointF { x: from.x + 2.0, y: from.y + 1.0 });
    for k in 1..=steps {
        let u = k as f32 / steps as f32;
        let e = u * u * (3.0 - 2.0 * u);
        path.push(PointF {
            x: from.x + (to.x - from.x) * e,
            y: from.y + (to.y - from.y) * e,
        });
    }
    path.push(to);
    path
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioFormat {
    Wav,
    Mp3,
    Ogg,
    Flac,
    Aiff,
    M4a,
}

/// The export formats the demo operations take, by name.
pub fn format_of(name: &str) -> Result<AudioFormat, String> {
    match name.to_ascii_lowercase().as_str() {
        "wav" => Ok(AudioFormat::Wav),
        "mp3" => Ok(AudioFormat::Mp3),
        "ogg" => Ok(AudioFormat::Ogg),
        "flac" => Ok(AudioFormat::Flac),
        "aiff" => Ok(AudioFormat::Aiff),
        "m4a" => Ok(AudioFormat::M4a),
        _ => Err("format must be wav, mp3, ogg, flac, aiff or m4a".to_string()),
    }
}

/// One `midi.input` event, as a script writes it.
#[derive(Clone, Debug, Default)]
pub struct MidiEventSpec {
    pub kind: String,
    pub note: Option<i32>,
    pub velocity: Option<i32>,
    pub at: f64,
    pub length: Option<f64>,
    pub channel: Option<i32>,
    pub cc: Option<i32>,
    pub value: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiMessage {
    NoteOn { channel: u8, note: u8, velocity: u8 },
    NoteOff { channel: u8, note: u8 },
    Controller { channel: u8, cc: u8, value: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScheduledMidi {
    pub at: f64,
    pub message: MidiMessage,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MidiBatch {
    pub messages: Vec<ScheduledMidi>,
    pub seconds: f64,
}

/// `midi.input`'s events: validated, clamped and turned into note-on/off and controller messages.
pub fn parse_midi_events(events: &[MidiEventSpec]) -> Result<MidiBatch, String> {
    if events.is_empty() || events.len() > 2000 {
        return Err("events must be a list of 1-2000 events".to_string());
    }
    let mut messages = Vec::new();
    let mut last: f64 = 0.0;
    for e in events {
        let at = e.at.clamp(0.0, 600.0);
        let channel = e.channel.map_or(1, |c| c.clamp(1, 16)) as u8;
        match e.kind.as_str() {
            "note" => {
                let note = e.note.filter(|n| (0..=127).contains(n)).ok_or("a note event needs note 0-127")?;
                let velocity = e.velocity.map_or(100, |v| v.clamp(1, 127)) as u8;
                let length = e.length.map_or(0.25, |l| l.clamp(0.01, 60.0));
                messages.push(ScheduledMidi {
                    at,
                    message: MidiMessage::NoteOn { channel, note: note as u8, velocity },
                });
                messages.push(ScheduledMidi {
                    at: at + length,
                    message: MidiMessage::NoteOff { channel, note: note as u8 },
                });
                last = last.max(at + length);
            }
            "cc" => {
                let cc = e.cc.filter(|c| (0..=127).contains(c)).ok_or("a cc event needs cc 0-127")?;
                let value = e.value.unwrap_or(0).clamp(0, 127) as u8;
                messages.push(ScheduledMidi {
                    at,
                    message: MidiMessage::Controller { channel, cc: cc as u8, value },
                });
                last = last.max(at);
            }
            _ => return Err("event type must be note or cc".to_string()),
        }
    }
    Ok(MidiBatch { messages, seconds: last })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteKind {
    Route,
    RouteOnly,
    Sidechain,
    SidechainOnly,
}

/// The route kind of `mixer.route` (`route` when the script gives none).
pub fn route_kind(name: Option<&str>) -> Result<RouteKind, String> {
    match name.unwrap_or("route") {
        "route" => Ok(RouteKind::Route),
        "routeOnly" => Ok(RouteKind::RouteOnly),
        "sidechain" => Ok(RouteKind::Sidechain),
        "sidechainOnly" => Ok(RouteKind::SidechainOnly),
        _ => Err("kind must be route, routeOnly, sidechain or sidechainOnly".to_string()),
    }
}

/// Whether a route between two Mixer tracks is possible (`tracks`: the mixer's track count).
pub fn validate_route(from: i32, to: i32, kind: RouteKind, tracks: usize) -> Result<(), String> {
    if from <= 0 || from as usize >= tracks || to < 0 || to as usize >= tracks || from == to {
        return Err("from must be an insert (1...) and to another track (0 = Master)".to_string());
    }
    if matches!(kind, RouteKind::Sidechain | RouteKind::SidechainOnly) && to == 0 {
        return Err("A sidechain goes to an insert, not to the Master".to_string());
    }
    Ok(())
}

/// The send level of a route (`1.0` when the script gives none).
pub fn route_level(level: Option<f64>) -> f32 {
    level.map_or(1.0, |l| l.clamp(0.0, 1.25) as f32)
}

/// The Online Session states `session.status` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveSessionState {
    Idle,
    Starting,
    Connecting,
    Knocking,
    Loading,
    Live,
    Reconnecting,
    WaitingHost,
    Ended,
    Unknown,
}

pub fn state_name(state: LiveSessionState) -> &'static str {
    match state {
        LiveSessionState::Idle => "idle",
        LiveSessionState::Starting => "starting",
        LiveSessionState::Connecting => "connecting",
        LiveSessionState::Knocking => "knocking",
        LiveSessionState::Loading => "loading",
        LiveSessionState::Live => "live",
        LiveSessionState::Reconnecting => "reconnecting",
        LiveSessionState::WaitingHost => "waitingHost",
        LiveSessionState::Ended => "ended",
        LiveSessionState::Unknown => "unknown",
    }
}

/// The session's name: the script's (at most 40 characters), else "Host".
pub fn session_name(name: Option<&str>) -> String {
    match name {
        Some(n) if !n.is_empty() => n.chars().take(40).collect(),
        _ => "Host".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_relay_is_loopback_with_a_real_port() {
        assert!(is_local_relay("http://127.0.0.1:8080"));
        assert!(is_local_relay(" HTTP://LocalHost:1234/path "));
        assert!(is_local_relay("ws://127.0.0.1:1"));
        assert!(is_local_relay("http://[::1]:65535/"));
        assert!(!is_local_relay("http://127.0.0.1:0"));
        assert!(!is_local_relay("http://127.0.0.1:65536"));
        assert!(!is_local_relay("http://127.0.0.1:"));
        assert!(!is_local_relay("http://127.0.0.1:80x"));
        assert!(!is_local_relay("https://127.0.0.1:80"));
        assert!(!is_local_relay("http://example.com:80"));
    }

    #[test]
    fn menu_text_drops_shortcuts_mnemonics_and_dots() {
        assert_eq!(menu_text("Wave file...\tCtrl+W"), "Wave file");
        assert_eq!(menu_text("&Save\u{2026}"), "Save");
        assert_eq!(menu_text("  Open  "), "Open");
        assert_eq!(menu_text("A.B."), "A.B");
    }

    #[test]
    fn param_targets_parse_their_forms() {
        assert_eq!(
            parse_param_target("param:channel.3.volume"),
            Some(AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 3, slot: 0, param: 0 })
        );
        assert_eq!(
            parse_param_target("param:channel.2.pan"),
            Some(AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: 2, slot: 0, param: 0 })
        );
        assert_eq!(
            parse_param_target("param:channel.0.4"),
            Some(AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: 0, slot: 0, param: 4 })
        );
        assert_eq!(
            parse_param_target("param:insert.1.volume"),
            Some(AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, slot: 0, param: 0 })
        );
        assert_eq!(
            parse_param_target("param:insert.1.2.7"),
            Some(AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 2, param: 7 })
        );
        assert_eq!(parse_param_target("param:channel.x.volume"), None);
        assert_eq!(parse_param_target("param:insert.1"), None);
        assert_eq!(parse_param_target("channel.1.volume"), None);
    }

    #[test]
    fn modifier_keys() {
        assert_eq!(keys_of(&[]), Ok(0));
        assert_eq!(keys_of(&["shift", "Ctrl", "ALT", "Command"]), Ok(SHIFT | CTRL | ALT | CMD));
        assert_eq!(keys_of(&["meta"]), Err("mods: shift, ctrl, alt or cmd".to_string()));
    }

    #[test]
    fn text_arguments() {
        assert_eq!(text_arg(Some("panel"), "target", true), Ok("panel".to_string()));
        assert_eq!(
            text_arg(Some(""), "target", true),
            Err("target must be a non-empty string".to_string())
        );
        assert_eq!(text_arg(None, "under", false), Ok(String::new()));
        assert_eq!(text_arg(Some(&"x".repeat(201)), "target", true), Err("target is too long".to_string()));
    }

    #[test]
    fn points_and_drag_path() {
        let r = Rect { x: 10, y: 20, width: 100, height: 50 };
        assert_eq!(point_in(r, None), PointF { x: 60.0, y: 45.0 });
        assert_eq!(point_in(r, Some((0.5, 0.5))), PointF { x: 60.0, y: 45.0 });
        assert_eq!(point_in(r, Some((-1.0, 2.0))), PointF { x: 10.0, y: 70.0 });
        let path = drag_path(PointF { x: 0.0, y: 0.0 }, PointF { x: 100.0, y: 50.0 }, None);
        assert!(path.len() >= 6);
        assert_eq!(path[0], PointF { x: 0.0, y: 0.0 });
        assert_eq!(*path.last().unwrap(), PointF { x: 100.0, y: 50.0 });
        // smoothstep is monotonic (the first 2 px nudge is not part of the eased path)
        for pair in path[2..].windows(2) {
            assert!(pair[1].x >= pair[0].x);
        }
        // clamped seconds: 10 s is 625 steps, 0 s is the minimum of 4
        assert_eq!(drag_path(PointF::default(), PointF::default(), Some(0.0)).len(), 9);
        assert_eq!(drag_path(PointF::default(), PointF::default(), Some(100.0)).len(), 628);
    }

    #[test]
    fn export_formats() {
        assert_eq!(format_of("WAV"), Ok(AudioFormat::Wav));
        assert_eq!(format_of("m4a"), Ok(AudioFormat::M4a));
        assert!(format_of("mp4").is_err());
    }

    fn note_event() -> MidiEventSpec {
        MidiEventSpec { kind: "note".into(), note: Some(60), at: 1.0, ..Default::default() }
    }

    #[test]
    fn midi_events_are_clamped_and_scheduled() {
        let batch = parse_midi_events(&[
            MidiEventSpec { velocity: Some(0), length: Some(0.0), channel: Some(99), ..note_event() },
            MidiEventSpec { kind: "cc".into(), cc: Some(7), value: Some(999), at: -5.0, ..Default::default() },
        ])
        .unwrap();
        assert_eq!(batch.messages.len(), 3);
        assert_eq!(batch.messages[0], ScheduledMidi {
            at: 1.0,
            message: MidiMessage::NoteOn { channel: 16, note: 60, velocity: 1 }
        });
        assert_eq!(batch.messages[1].at, 1.01);
        assert_eq!(batch.messages[2], ScheduledMidi {
            at: 0.0,
            message: MidiMessage::Controller { channel: 1, cc: 7, value: 127 }
        });
        assert_eq!(batch.seconds, 1.01);
    }

    #[test]
    fn midi_events_are_validated() {
        assert!(parse_midi_events(&[]).is_err());
        let too_many = vec![note_event(); 2001];
        assert!(parse_midi_events(&too_many).is_err());
        assert_eq!(
            parse_midi_events(&[MidiEventSpec { note: Some(128), ..note_event() }]),
            Err("a note event needs note 0-127".to_string())
        );
        assert_eq!(
            parse_midi_events(&[MidiEventSpec { kind: "cc".into(), cc: Some(-1), ..Default::default() }]),
            Err("a cc event needs cc 0-127".to_string())
        );
        assert_eq!(
            parse_midi_events(&[MidiEventSpec { kind: "pitch".into(), ..Default::default() }]),
            Err("event type must be note or cc".to_string())
        );
    }

    #[test]
    fn routes_are_checked() {
        assert_eq!(validate_route(1, 0, RouteKind::Route, 4), Ok(()));
        assert!(validate_route(0, 1, RouteKind::Route, 4).is_err());
        assert!(validate_route(4, 0, RouteKind::Route, 4).is_err());
        assert!(validate_route(1, 4, RouteKind::Route, 4).is_err());
        assert!(validate_route(1, 1, RouteKind::Route, 4).is_err());
        assert!(validate_route(1, 0, RouteKind::Sidechain, 4).is_err());
        assert_eq!(validate_route(1, 2, RouteKind::SidechainOnly, 4), Ok(()));
        assert_eq!(route_kind(None), Ok(RouteKind::Route));
        assert_eq!(route_kind(Some("sidechainOnly")), Ok(RouteKind::SidechainOnly));
        assert!(route_kind(Some("send")).is_err());
        assert_eq!(route_level(None), 1.0);
        assert_eq!(route_level(Some(9.0)), 1.25);
    }

    #[test]
    fn session_names_and_states() {
        assert_eq!(session_name(None), "Host");
        assert_eq!(session_name(Some("")), "Host");
        assert_eq!(session_name(Some(&"n".repeat(50))), "n".repeat(40));
        assert_eq!(state_name(LiveSessionState::WaitingHost), "waitingHost");
        assert_eq!(state_name(LiveSessionState::Unknown), "unknown");
    }

    #[test]
    fn operations_are_listed_once() {
        let ops = operations();
        assert!(ops.contains(&"ui.find"));
        assert!(ops.contains(&"app.quit"));
        for (i, op) in ops.iter().enumerate() {
            assert!(!ops[..i].contains(op), "{op} is listed twice");
        }
    }

    #[test]
    fn active_flag_and_export_target() {
        set_active(true);
        assert!(active());
        set_active(false);
        assert!(!active());
        set_export_target(Some("/tmp/a.wav".to_string()));
        assert_eq!(take_export_target(), Some("/tmp/a.wav".to_string()));
        assert_eq!(take_export_target(), None);
    }
}
