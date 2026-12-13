//! The logic behind the Settings window's General, Audio and MIDI pages and the Plugin manager.
//! Port of `src/core/Preferences.cpp`.

use std::collections::{BTreeMap, BTreeSet};

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

// C std::stoi: leading whitespace, optional sign, digits; fallback when none or on overflow.
fn to_int(s: &str, fallback: i32) -> i32 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    let mut sign = 1i64;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let start = i;
    let mut v = 0i64;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v * 10 + (b[i] - b'0') as i64;
        if v > i32::MAX as i64 + 1 {
            return fallback;
        }
        i += 1;
    }
    if i == start {
        return fallback;
    }
    let v = sign * v;
    if v < i32::MIN as i64 || v > i32::MAX as i64 {
        return fallback;
    }
    v as i32
}

// --- "key=value" settings files ---

pub fn parse_key_values(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.split('\n') {
        let Some(eq) = line.find('=') else { continue };
        let key = trim(&line[..eq]);
        if !key.is_empty() {
            out.insert(key.to_string(), trim(&line[eq + 1..]).to_string());
        }
    }
    out
}

pub fn encode_settings_path(path: &str) -> String {
    match path.chars().last() {
        Some(' ') | Some('\t') => format!("{path}/"),
        _ => path.to_string(),
    }
}

pub fn decode_settings_path(value: &str) -> String {
    let b = value.as_bytes();
    if b.len() > 1 && b[b.len() - 1] == b'/' && (b[b.len() - 2] == b' ' || b[b.len() - 2] == b'\t') {
        return value[..value.len() - 1].to_string();
    }
    value.to_string()
}

// --- autosave ---

pub fn autosave_intervals() -> Vec<i32> {
    vec![0, 1, 2, 5, 10, 15, 30]
}

pub fn clamp_autosave_minutes(minutes: i32) -> i32 {
    if minutes <= 0 {
        return 0;
    }
    let list = autosave_intervals();
    let mut best = list[1];
    for m in list {
        if m > 0 && (m - minutes).abs() < (best - minutes).abs() {
            best = m;
        }
    }
    best
}

pub fn clamp_autosave_keep(keep: i32) -> i32 {
    keep.clamp(1, 100)
}

pub const DEFAULT_AUTOSAVE_MINUTES: i32 = 2;
pub const DEFAULT_AUTOSAVE_KEEP: i32 = 10;
pub const BACKUP_QUIET_MS: f64 = 5000.0;
pub const DEFAULT_BACKUP_LONGEST_WAIT_MINUTES: i32 = 10;
pub const BACKUP_LONGEST_WAIT_CHOICES: [i32; 6] = [5, 10, 15, 20, 30, 60];

pub fn clamp_backup_longest_wait(minutes: i32) -> i32 {
    let mut best = DEFAULT_BACKUP_LONGEST_WAIT_MINUTES;
    let mut best_gap = 1 << 30;
    for c in BACKUP_LONGEST_WAIT_CHOICES {
        let gap = if c > minutes { c - minutes } else { minutes - c };
        if gap < best_gap {
            best = c;
            best_gap = gap;
        }
    }
    best
}

pub fn backup_may_run(
    recording: bool,
    playing: bool,
    ms_since_midi: f64,
    wait_for_quiet: bool,
    ms_since_backup: f64,
    longest_wait_ms: f64,
) -> bool {
    if recording {
        return false;
    }
    if ms_since_backup >= longest_wait_ms {
        return true;
    }
    !wait_for_quiet || (!playing && ms_since_midi >= BACKUP_QUIET_MS)
}

pub fn midi_means_playing(status: u8) -> bool {
    (0x80..0xF0).contains(&status)
}

pub fn backup_name(stem: &str, year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32) -> String {
    format!("{stem} ({year:04}-{month:02}-{day:02} {hour:02}.{minute:02}.{second:02})")
}

pub fn is_backup_of(name: &str, stem: &str) -> bool {
    if name == stem {
        return true;
    }
    const STAMP_LENGTH: usize = 22;
    if name.len() != stem.len() + STAMP_LENGTH || !name.starts_with(stem) {
        return false;
    }
    let stamp = &name[stem.len()..];
    let pattern = b" (dddd-dd-dd dd.dd.dd)";
    let sb = stamp.as_bytes();
    for i in 0..STAMP_LENGTH {
        if pattern[i] == b'd' {
            if !sb[i].is_ascii_digit() {
                return false;
            }
        } else if sb[i] != pattern[i] {
            return false;
        }
    }
    true
}

pub fn backups_to_remove(names: &[String], stem: &str, keep: i32) -> Vec<String> {
    let mut mine: Vec<String> = names.iter().filter(|n| is_backup_of(n, stem)).cloned().collect();
    // the plain "stem" (an older version's single backup) counts as the oldest
    mine.sort_by(|a, b| {
        if (a == stem) != (b == stem) {
            return if a == stem { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
        }
        a.cmp(b)
    });
    let k = clamp_autosave_keep(keep) as usize;
    if mine.len() <= k {
        return Vec::new();
    }
    let cut = mine.len() - k;
    mine.truncate(cut);
    mine
}

pub fn clamp_undo_levels(levels: i32) -> i32 {
    levels.clamp(10, 1000)
}

pub const DEFAULT_UNDO_LEVELS: i32 = 100;

// --- audio ---

pub fn buffer_latency_ms(buffer_samples: i32, sample_rate: f64) -> f64 {
    if sample_rate > 0.0 {
        1000.0 * buffer_samples as f64 / sample_rate
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverKind {
    WasapiShared,
    WasapiLowLatency,
    WasapiExclusive,
    DirectSound,
    Asio,
    LynxAsio,
    CoreAudio,
    Alsa,
    Jack,
    Pipewire,
    Other,
}

pub fn driver_kind(type_name: &str) -> DriverKind {
    match type_name {
        "Windows Audio" => DriverKind::WasapiShared,
        "Windows Audio (Low Latency Mode)" => DriverKind::WasapiLowLatency,
        "Windows Audio (Exclusive Mode)" => DriverKind::WasapiExclusive,
        "DirectSound" => DriverKind::DirectSound,
        "ASIO" => DriverKind::Asio,
        "LYNX ASIO" => DriverKind::LynxAsio,
        "CoreAudio" => DriverKind::CoreAudio,
        "ALSA" => DriverKind::Alsa,
        "JACK" => DriverKind::Jack,
        "PipeWire" => DriverKind::Pipewire,
        _ => DriverKind::Other,
    }
}

pub fn usable_buffer_sizes(kind: DriverKind, offered: &[i32], device_period: i32) -> Vec<i32> {
    if kind != DriverKind::WasapiShared || device_period <= 0 {
        return offered.to_vec();
    }
    let kept: Vec<i32> = offered.iter().copied().filter(|&s| s >= device_period).collect();
    if kept.is_empty() {
        offered.to_vec()
    } else {
        kept
    }
}

pub fn safe_buffer_size(available: &[i32], current: i32, sample_rate: f64) -> i32 {
    let target = if sample_rate > 50000.0 {
        if sample_rate > 100000.0 {
            2048
        } else {
            1024
        }
    } else {
        512
    };
    if current >= target {
        return current;
    }
    let mut best = 0;
    let mut largest = 0;
    for &b in available {
        largest = largest.max(b);
        if b >= target && (best == 0 || b < best) {
            best = b;
        }
    }
    if best == 0 {
        best = largest.max(current);
    }
    best
}

pub fn suggested_asio_driver(current_type_name: &str, asio_devices: &[String]) -> String {
    let kind = driver_kind(current_type_name);
    if (kind != DriverKind::WasapiShared && kind != DriverKind::WasapiLowLatency && kind != DriverKind::DirectSound)
        || asio_devices.is_empty()
    {
        return String::new();
    }
    let is_wrapper = |name: &str| {
        let n = lower(name);
        n.contains("asio4all") || n.contains("fl studio asio") || n.contains("generic low latency") || n.contains("lynx")
    };
    for d in asio_devices {
        if !is_wrapper(d) {
            return d.clone();
        }
    }
    for d in asio_devices {
        if lower(d).contains("lynx") {
            return d.clone();
        }
    }
    asio_devices[0].clone()
}

// --- Linux audio ---

pub fn preferred_linux_driver(types_with_devices: &[(String, bool)]) -> String {
    for wanted in ["PipeWire", "JACK", "ALSA"] {
        for (name, has_devices) in types_with_devices {
            if name == wanted && *has_devices {
                return name.clone();
            }
        }
    }
    for (name, has_devices) in types_with_devices {
        if *has_devices {
            return name.clone();
        }
    }
    String::new()
}

pub fn pipewire_latency(frames: i32, sample_rate: i32) -> String {
    format!("{}/{}", frames.max(1), sample_rate.max(1))
}

pub fn pipewire_channel_name(position: &str, index: i32) -> String {
    if position.is_empty() {
        return format!("Channel {}", index + 1);
    }
    if position.starts_with("AUX") && position.len() > 3 && position[3..].bytes().all(|c| c.is_ascii_digit()) {
        return format!("Aux {}", to_int(&position[3..], 0) + 1);
    }
    const NAMES: [(&str, &str); 16] = [
        ("MONO", "Mono"),
        ("FL", "Left"),
        ("FR", "Right"),
        ("FC", "Center"),
        ("LFE", "LFE"),
        ("SL", "Side left"),
        ("SR", "Side right"),
        ("RL", "Rear left"),
        ("RR", "Rear right"),
        ("RC", "Rear center"),
        ("FLC", "Front left center"),
        ("FRC", "Front right center"),
        ("TFL", "Top front left"),
        ("TFR", "Top front right"),
        ("TRL", "Top rear left"),
        ("TRR", "Top rear right"),
    ];
    for (code, name) in NAMES {
        if position == code {
            return name.to_string();
        }
    }
    position.to_string()
}

pub fn pipewire_default_name(json: &str) -> String {
    // {"name":"value"} as WirePlumber writes it; values are plain node names (no escapes in practice, but \" is kept)
    let b = json.as_bytes();
    let Some(key) = json.find("\"name\"") else { return String::new() };
    let Some(mut at) = json[key + 6..].find(':').map(|i| i + key + 6) else { return String::new() };
    let Some(q) = json[at..].find('"').map(|i| i + at) else { return String::new() };
    at = q;
    let mut out: Vec<u8> = Vec::new();
    let mut i = at + 1;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 1;
            out.push(b[i]);
        } else if b[i] == b'"' {
            return String::from_utf8_lossy(&out).into_owned();
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::new()
}

pub fn unique_device_names(descriptions: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: BTreeMap<String, i32> = BTreeMap::new();
    for d in descriptions {
        let n = seen.entry(d.clone()).or_insert(0);
        *n += 1;
        out.push(if *n == 1 { d.clone() } else { format!("{d} ({n})") });
    }
    out
}

// --- MIDI ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VelocityCurve {
    Linear,
    Soft,
    Hard,
    Fixed,
}

pub fn map_velocity(velocity: f32, curve: VelocityCurve) -> f32 {
    let v = velocity.clamp(0.0, 1.0);
    if v <= 0.0 {
        return 0.0;
    }
    match curve {
        VelocityCurve::Soft => v.powf(0.6),
        VelocityCurve::Hard => v.powf(1.7),
        VelocityCurve::Fixed => 1.0,
        VelocityCurve::Linear => v,
    }
}

pub const PLUGIN_VELOCITY_FOLLOW: i32 = 0;
pub const PLUGIN_VELOCITY_FIXED: i32 = VelocityCurve::Fixed as i32 + 1;
pub const DEFAULT_FIXED_VELOCITY: i32 = 100;

pub fn clamp_plugin_velocity_mode(mode: i32) -> i32 {
    if mode < 0 || mode > PLUGIN_VELOCITY_FIXED {
        PLUGIN_VELOCITY_FOLLOW
    } else {
        mode
    }
}

pub fn clamp_fixed_velocity(velocity: i32) -> i32 {
    velocity.clamp(1, 127)
}

pub fn map_plugin_velocity(velocity: f32, mode: i32, fixed_velocity: i32, global: VelocityCurve) -> f32 {
    let mode = clamp_plugin_velocity_mode(mode);
    if mode == PLUGIN_VELOCITY_FOLLOW {
        return map_velocity(velocity, global);
    }
    if velocity <= 0.0 {
        return 0.0;
    }
    if mode == PLUGIN_VELOCITY_FIXED {
        return clamp_fixed_velocity(fixed_velocity) as f32 / 127.0;
    }
    let curve = match mode - 1 {
        1 => VelocityCurve::Soft,
        2 => VelocityCurve::Hard,
        3 => VelocityCurve::Fixed,
        _ => VelocityCurve::Linear,
    };
    map_velocity(velocity, curve)
}

#[derive(Clone, Debug, PartialEq)]
pub struct MidiInputPrefs {
    pub name: String,
    pub enabled: bool,
    pub midi_channel: i32,
    pub target: i32,
    pub controller: String,
    pub mpe: bool,
    pub mpe_members: i32,
    pub mpe_bend_range: i32,
    pub port: i32,
}

impl Default for MidiInputPrefs {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            midi_channel: 0,
            target: -1,
            controller: String::new(),
            mpe: false,
            mpe_members: 15,
            mpe_bend_range: 48,
            port: -1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GlobalLink {
    pub cc: i32,
    pub channel: i32,
    pub kind: i32,
    pub index: i32,
    pub slot: i32,
    pub param: i32,
    pub port: i32,
    pub formula: String,
    pub smooth: bool,
    pub smoothing: i32,
    pub mode: i32,
    pub min: f32,
    pub max: f32,
}

impl Default for GlobalLink {
    fn default() -> Self {
        Self {
            cc: 0,
            channel: -1,
            kind: 0,
            index: 0,
            slot: 0,
            param: 0,
            port: -1,
            formula: String::new(),
            smooth: false,
            smoothing: 469,
            mode: 0,
            min: 0.0,
            max: 1.0,
        }
    }
}

impl GlobalLink {
    pub fn has_settings(&self) -> bool {
        self.port >= 0 || !self.formula.is_empty() || self.smooth || self.smoothing != 469 || self.mode != 0
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct GlobalMapping {
    pub channel: i32,
    pub number: i32,
    pub port: i32,
    pub action: i32,
    pub scene: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MidiOutputPrefs {
    pub name: String,
    pub master_sync: bool,
    pub sync_type: String,
    pub offset_ms: i32,
    pub all_notes_off: bool,
    pub port: i32,
}

impl Default for MidiOutputPrefs {
    fn default() -> Self {
        Self {
            name: String::new(),
            master_sync: false,
            sync_type: "clock".to_string(),
            offset_ms: 0,
            all_notes_off: false,
            port: -1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MidiPrefs {
    pub inputs: Vec<MidiInputPrefs>,
    pub outputs: Vec<MidiOutputPrefs>,
    pub clock_input: String,
    pub clock_offset_ms: i32,
    pub global_links: Vec<GlobalLink>,
    pub global_mappings: Vec<GlobalMapping>,
    pub velocity: VelocityCurve,
    pub pickup: bool,
    pub foot_pedal_note_off: bool,
    pub song_marker_jump_channel: i32,
    pub performance_channel: i32,
    pub gamepad: bool,
    pub link: bool,
    pub link_start_stop_sync: bool,
}

impl Default for MidiPrefs {
    fn default() -> Self {
        Self {
            inputs: Vec::new(),
            outputs: Vec::new(),
            clock_input: String::new(),
            clock_offset_ms: 0,
            global_links: Vec::new(),
            global_mappings: Vec::new(),
            velocity: VelocityCurve::Linear,
            pickup: false,
            foot_pedal_note_off: true,
            song_marker_jump_channel: 0,
            performance_channel: 0,
            gamepad: false,
            link: false,
            link_start_stop_sync: false,
        }
    }
}

// (ported from core/ControllerProfile.cpp: the system's usual pairs of names for the two directions of one port)
fn paired_output(input_name: &str, output_names: &[String]) -> String {
    let has = |name: &str| output_names.iter().any(|n| n == name);
    if has(input_name) {
        return input_name.to_string();
    }
    const PAIRS: [(&str, &str); 6] = [
        ("MIDIIN", "MIDIOUT"),
        (" DAW Out", " DAW In"),
        (" MIDI Out", " MIDI In"),
        (" Out", " In"),
        (" In", " Out"),
        (" Input", " Output"),
    ];
    for (from, to) in PAIRS {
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

impl MidiPrefs {
    pub fn input(&self, name: &str) -> MidiInputPrefs {
        if let Some(i) = self.inputs.iter().find(|i| i.name == name) {
            return i.clone();
        }
        MidiInputPrefs { name: name.to_string(), ..Default::default() }
    }

    pub fn set_input(&mut self, input: &MidiInputPrefs) {
        let defaults = MidiInputPrefs { name: input.name.clone(), ..Default::default() };
        self.inputs.retain(|i| i.name != input.name);
        if *input != defaults {
            self.inputs.push(input.clone());
        }
    }

    pub fn output(&self, name: &str) -> MidiOutputPrefs {
        if let Some(o) = self.outputs.iter().find(|o| o.name == name) {
            return o.clone();
        }
        MidiOutputPrefs { name: name.to_string(), ..Default::default() }
    }

    pub fn set_output(&mut self, output: &MidiOutputPrefs) {
        let defaults = MidiOutputPrefs { name: output.name.clone(), ..Default::default() };
        self.outputs.retain(|o| o.name != output.name);
        if *output != defaults {
            self.outputs.push(output.clone());
        }
    }

    pub fn inherited_output_port(&self, name: &str) -> i32 {
        let names = [name.to_string()];
        for i in &self.inputs {
            if i.port >= 0 && paired_output(&i.name, &names) == name {
                return i.port.min(255);
            }
        }
        -1
    }

    pub fn output_port(&self, name: &str) -> i32 {
        let own = self.output(name).port;
        if own >= 0 {
            own.min(255)
        } else {
            self.inherited_output_port(name)
        }
    }

    pub fn accepts(&self, device: &str, channel: i32) -> bool {
        let i = self.input(device);
        i.enabled && (i.midi_channel == 0 || i.midi_channel == channel)
    }

    pub fn to_text(&self) -> String {
        let curve_name = match self.velocity {
            VelocityCurve::Soft => "soft",
            VelocityCurve::Hard => "hard",
            VelocityCurve::Fixed => "fixed",
            VelocityCurve::Linear => "linear",
        };
        let mut out = format!(
            "velocity={curve_name}\npickup={}\nfootPedal={}\n",
            if self.pickup { "1" } else { "0" },
            if self.foot_pedal_note_off { "1" } else { "0" }
        );
        if self.song_marker_jump_channel > 0 {
            out += &format!("songMarkerJump={}\n", self.song_marker_jump_channel);
        }
        if self.performance_channel != 0 {
            out += &format!("performanceChannel={}\n", self.performance_channel);
        }
        if self.gamepad {
            out += "gamepad=1\n";
        }
        if self.link {
            out += "abletonLink=1\n";
        }
        if self.link_start_stop_sync {
            out += "abletonLinkStartStopSync=1\n";
        }
        for i in &self.inputs {
            out += &format!(
                "input={}|{}|{}|{}\n",
                if i.enabled { "1" } else { "0" },
                i.midi_channel,
                i.target,
                i.name
            );
            if i.mpe {
                out += &format!("inputmpe={}|{}|{}\n", i.mpe_members, i.mpe_bend_range, i.name);
            }
            if i.port >= 0 {
                out += &format!("inputport={}|{}\n", i.port, i.name);
            }
        }
        for i in &self.inputs {
            if !i.controller.is_empty() {
                out += &format!("controller={}|{}\n", i.controller, i.name);
            }
        }
        for o in &self.outputs {
            out += &format!(
                "output={}|{}|{}|{}|{}\n",
                if o.master_sync { "1" } else { "0" },
                o.sync_type,
                o.offset_ms,
                if o.all_notes_off { "1" } else { "0" },
                o.name
            );
        }
        for o in &self.outputs {
            if o.port >= 0 {
                out += &format!("outputport={}|{}\n", o.port, o.name);
            }
        }
        if !self.clock_input.is_empty() || self.clock_offset_ms != 0 {
            out += &format!("clockin={}|{}\n", self.clock_offset_ms, self.clock_input);
        }
        for l in &self.global_links {
            let note = (256..=383).contains(&l.cc);
            out += &format!(
                "{}={}|{}|{}|{}|{}|{}\n",
                if note { "notelink" } else { "link" },
                if note { l.cc - 256 } else { l.cc },
                l.channel,
                l.kind,
                l.index,
                l.slot,
                l.param
            );
            if l.has_settings() {
                let formula = l.formula.replace('\n', " ").replace('\r', " ");
                out += &format!(
                    "linkset={}|{}|{}|{}\n",
                    l.port,
                    if l.smooth { "1" } else { "0" },
                    l.smoothing,
                    formula
                );
            }
            if l.mode != 0 {
                out += &format!("linkmode={}\n", l.mode);
            }
            if l.min != 0.0 || l.max != 1.0 {
                out += &format!("linkrange={}|{}\n", format_g6(l.min as f64), format_g6(l.max as f64));
            }
        }
        for m in &self.global_mappings {
            out += &format!(
                "globalmap={}|{}|{}|{}|{}\n",
                m.action, m.channel, m.number, m.port, m.scene
            );
        }
        out
    }

    pub fn from_text(text: &str) -> MidiPrefs {
        let mut p = MidiPrefs::default();
        let mut last_link_kept = false;
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let Some(eq) = line.find('=') else { continue };
            let key = trim(&line[..eq]);
            let value = &line[eq + 1..];
            match key {
                "velocity" => {
                    let v = trim(value);
                    p.velocity = match v {
                        "soft" => VelocityCurve::Soft,
                        "hard" => VelocityCurve::Hard,
                        "fixed" => VelocityCurve::Fixed,
                        _ => VelocityCurve::Linear,
                    };
                }
                "pickup" => p.pickup = trim(value) == "1",
                "footPedal" => p.foot_pedal_note_off = trim(value) != "0",
                "songMarkerJump" => p.song_marker_jump_channel = to_int(trim(value), 0).clamp(0, 16),
                "performanceChannel" => p.performance_channel = to_int(trim(value), 0).clamp(0, 16),
                "gamepad" => p.gamepad = trim(value) == "1",
                "abletonLink" => p.link = trim(value) == "1",
                "abletonLinkStartStopSync" => p.link_start_stop_sync = trim(value) == "1",
                "input" => {
                    let parts = split(value, '|', 4);
                    if parts.len() != 4 || parts[3].is_empty() {
                        continue;
                    }
                    let mut i = MidiInputPrefs {
                        enabled: trim(&parts[0]) != "0",
                        midi_channel: to_int(trim(&parts[1]), 0).clamp(0, 16),
                        target: (-1).max(to_int(trim(&parts[2]), -1)),
                        name: parts[3].clone(),
                        ..Default::default()
                    };
                    i.controller = p.input(&i.name).controller;
                    p.set_input(&i);
                }
                "controller" => {
                    let parts = split(value, '|', 2);
                    if parts.len() != 2 || parts[1].is_empty() {
                        continue;
                    }
                    let mut i = p.input(&parts[1]);
                    i.controller = trim(&parts[0]).to_string();
                    p.set_input(&i);
                }
                "inputmpe" => {
                    let parts = split(value, '|', 3);
                    if parts.len() != 3 || parts[2].is_empty() {
                        continue;
                    }
                    let mut i = p.input(&parts[2]);
                    i.name = parts[2].clone();
                    i.mpe = true;
                    i.mpe_members = to_int(trim(&parts[0]), 15).clamp(1, 15);
                    i.mpe_bend_range = to_int(trim(&parts[1]), 48).clamp(1, 96);
                    p.set_input(&i);
                }
                "inputport" => {
                    let parts = split(value, '|', 2);
                    if parts.len() != 2 || parts[1].is_empty() {
                        continue;
                    }
                    let mut i = p.input(&parts[1]);
                    i.name = parts[1].clone();
                    i.port = to_int(trim(&parts[0]), -1).clamp(-1, 255);
                    p.set_input(&i);
                }
                "linkset" => {
                    let parts = split(value, '|', 4);
                    if parts.len() != 4 || !last_link_kept {
                        continue;
                    }
                    let l = p.global_links.last_mut().unwrap();
                    l.port = to_int(trim(&parts[0]), -1).clamp(-1, 255);
                    l.smooth = trim(&parts[1]) == "1";
                    l.smoothing = to_int(trim(&parts[2]), 469).clamp(-1024, 1024);
                    l.formula = trim(&parts[3]).to_string();
                }
                "linkmode" => {
                    if last_link_kept {
                        p.global_links.last_mut().unwrap().mode = to_int(trim(value), 0).clamp(0, 4);
                    }
                }
                "linkrange" => {
                    let parts = split(value, '|', 2);
                    if parts.len() != 2 || !last_link_kept {
                        continue;
                    }
                    let number = |t: &str, fallback: f32| {
                        let v = parse_f64_prefix(t);
                        match v {
                            Some(v) if v.is_finite() => (v as f32).clamp(0.0, 1.0),
                            _ => fallback,
                        }
                    };
                    let l = p.global_links.last_mut().unwrap();
                    l.min = number(trim(&parts[0]), 0.0);
                    l.max = number(trim(&parts[1]), 1.0);
                }
                "output" => {
                    let parts = split(value, '|', 5);
                    if parts.len() != 5 || parts[4].is_empty() {
                        continue;
                    }
                    let o = MidiOutputPrefs {
                        master_sync: trim(&parts[0]) == "1",
                        sync_type: trim(&parts[1]).to_string(),
                        offset_ms: to_int(trim(&parts[2]), 0).clamp(-1000, 1000),
                        all_notes_off: trim(&parts[3]) == "1",
                        name: parts[4].clone(),
                        port: p.output(&parts[4]).port,
                    };
                    p.set_output(&o);
                }
                "outputport" => {
                    let parts = split(value, '|', 2);
                    if parts.len() != 2 || parts[1].is_empty() {
                        continue;
                    }
                    let mut o = p.output(&parts[1]);
                    o.port = to_int(trim(&parts[0]), -1).clamp(-1, 255);
                    p.set_output(&o);
                }
                "clockin" => {
                    let parts = split(value, '|', 2);
                    if parts.len() != 2 {
                        continue;
                    }
                    p.clock_offset_ms = to_int(trim(&parts[0]), 0).clamp(-1000, 1000);
                    p.clock_input = parts[1].clone();
                }
                "link" | "notelink" => {
                    let parts = split(value, '|', 6);
                    if parts.len() != 6 {
                        last_link_kept = false;
                        continue;
                    }
                    let l = GlobalLink {
                        cc: to_int(trim(&parts[0]), 0).clamp(0, 127) + if key == "notelink" { 256 } else { 0 },
                        channel: to_int(trim(&parts[1]), -1).clamp(-1, 15),
                        kind: 0.max(to_int(trim(&parts[2]), 0)),
                        index: to_int(trim(&parts[3]), 0),
                        slot: to_int(trim(&parts[4]), 0),
                        param: to_int(trim(&parts[5]), 0),
                        ..Default::default()
                    };
                    last_link_kept = l.kind > 0 && l.kind <= 11;
                    if last_link_kept {
                        p.global_links.push(l);
                    }
                }
                "globalmap" => {
                    let parts = split(value, '|', 5);
                    if parts.len() != 5 {
                        continue;
                    }
                    let m = GlobalMapping {
                        action: to_int(trim(&parts[0]), 0),
                        channel: to_int(trim(&parts[1]), -1).clamp(-1, 15),
                        number: to_int(trim(&parts[2]), -1),
                        port: to_int(trim(&parts[3]), -1).clamp(-1, 255),
                        scene: (-1).max(to_int(trim(&parts[4]), -1)),
                    };
                    let action = m.action == 2 || (4..=16).contains(&m.action) || (18..=21).contains(&m.action);
                    let number = (0..128).contains(&m.number) || (256..384).contains(&m.number);
                    if action
                        && number
                        && (m.action != 2 || m.scene >= 0)
                        && !p.global_mappings.iter().any(|x| *x == m)
                    {
                        p.global_mappings.push(m);
                    }
                }
                _ => {}
            }
        }
        p
    }
}

// device names may hold '=' or '|'; they are written last on the line
fn split(s: &str, sep: char, max_parts: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut start = 0;
    while parts.len() + 1 < max_parts {
        let Some(p) = s[start..].find(sep) else { break };
        let p = start + p;
        parts.push(s[start..p].to_string());
        start = p + 1;
    }
    parts.push(s[start..].to_string());
    parts
}

fn parse_f64_prefix(s: &str) -> Option<f64> {
    let t = s.trim_start();
    if t.is_empty() {
        return None;
    }
    // the longest prefix that parses, like strtod
    let mut best: Option<f64> = None;
    for end in 1..=t.len() {
        if !t.is_char_boundary(end) {
            continue;
        }
        if let Ok(v) = t[..end].parse::<f64>() {
            best = Some(v);
        }
    }
    best
}

// C's "%.6g"
fn format_g6(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    if !v.is_finite() {
        return if v.is_nan() {
            "nan".to_string()
        } else if v > 0.0 {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    const P: i32 = 6;
    let sci = format!("{:e}", v); // e.g. "1.23457e-1" (Rust's shortest, round first)
    // re-round to P significant digits
    let exp = v.abs().log10().floor() as i32;
    if exp < -4 || exp >= P {
        let mantissa = v / 10f64.powi(exp);
        let mut m = format!("{:.*}", (P - 1) as usize, mantissa);
        if m.contains('.') {
            while m.ends_with('0') {
                m.pop();
            }
            if m.ends_with('.') {
                m.pop();
            }
        }
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{m}e{sign}{:02}", exp.abs())
    } else {
        let decimals = (P - 1 - exp).max(0) as usize;
        let mut s = format!("{:.*}", decimals, v);
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        let _ = sci;
        s
    }
}

pub fn pickup_reached(parameter: f32, previous: f32, incoming: f32, tolerance: f32) -> bool {
    if (incoming - parameter).abs() <= tolerance {
        return true;
    }
    if previous < 0.0 {
        return false;
    }
    // crossed it between the last value and this one
    (previous - parameter) * (incoming - parameter) < 0.0
}

#[derive(Clone, Debug, Default)]
pub struct PickupState {
    pub caught: bool,
    pub last_controller: f32,
    pub last_set: f32,
}

impl PickupState {
    pub fn new() -> Self {
        Self { caught: false, last_controller: -1.0, last_set: -1.0 }
    }
}

pub fn pickup_update(state: &mut PickupState, parameter: f32, incoming: f32, tolerance: f32) -> bool {
    if state.caught && (parameter - state.last_set).abs() > tolerance {
        state.caught = false; // moved by the mouse, automation or an undo
    }
    if !state.caught {
        state.caught = pickup_reached(parameter, state.last_controller, incoming, tolerance);
    }
    state.last_controller = incoming;
    if state.caught {
        state.last_set = incoming;
    }
    state.caught
}

pub const DEFAULT_PICKUP_TOLERANCE: f32 = 1.5 / 127.0;

// --- plugin manager ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PluginStatus {
    #[default]
    Ok,
    Failed,
    MissingFile,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginRow {
    pub name: String,
    pub vendor: String,
    pub format: String,
    pub category: String,
    pub file: String,
    pub id: String,
    pub instrument: bool,
    pub status: PluginStatus,
    pub favourite: bool,
    pub bits: String,
    pub separate: bool,
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginFilter {
    All,
    Instruments,
    Effects,
    Favourites,
    Failed,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginSort {
    Name,
    Vendor,
    Format,
    Type,
    Status,
}

pub fn visible_plugins(
    rows: &[PluginRow],
    query: &str,
    filter: PluginFilter,
    sort: PluginSort,
    descending: bool,
) -> Vec<i32> {
    let words: Vec<String> = lower(query).split_whitespace().map(|w| w.to_string()).collect();

    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        match filter {
            PluginFilter::Instruments => {
                if !r.instrument || r.status == PluginStatus::Failed {
                    continue;
                }
            }
            PluginFilter::Effects => {
                if r.instrument || r.status == PluginStatus::Failed {
                    continue;
                }
            }
            PluginFilter::Favourites => {
                if !r.favourite {
                    continue;
                }
            }
            PluginFilter::Failed => {
                if r.status == PluginStatus::Ok {
                    continue;
                }
            }
            PluginFilter::Hidden => {
                if !r.hidden {
                    continue;
                }
            }
            PluginFilter::All => {}
        }

        let hay = lower(&format!("{}\n{}\n{}\n{}\n{}", r.name, r.vendor, r.format, r.category, r.file));
        if words.iter().all(|w| hay.contains(w.as_str())) {
            out.push(i as i32);
        }
    }

    let key = |i: i32| -> String {
        let r = &rows[i as usize];
        match sort {
            PluginSort::Vendor => lower(&r.vendor),
            PluginSort::Format => lower(&r.format),
            PluginSort::Type => if r.instrument { "0" } else { "1" }.to_string(),
            PluginSort::Status => (r.status as i32).to_string(),
            PluginSort::Name => lower(&r.name),
        }
    };

    out.sort_by(|&a, &b| {
        let ka = key(a);
        let kb = key(b);
        if ka != kb {
            return if descending { kb.cmp(&ka) } else { ka.cmp(&kb) };
        }
        lower(&rows[a as usize].name).cmp(&lower(&rows[b as usize].name))
    });
    out
}

pub fn parse_favourites(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in text.split('\n') {
        let t = trim(line);
        if !t.is_empty() {
            out.insert(t.to_string());
        }
    }
    out
}

pub fn format_favourites(ids: &BTreeSet<String>) -> String {
    ids.iter().map(|id| format!("{id}\n")).collect()
}

pub fn parse_plugin_names(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.split('\n') {
        let Some(tab) = line.find('\t') else { continue };
        let key = trim(&line[..tab]);
        let name = trim(&line[tab + 1..]);
        if !key.is_empty() && !name.is_empty() {
            out.insert(key.to_string(), name.to_string());
        }
    }
    out
}

pub fn format_plugin_names(names: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (key, name) in names {
        if !key.is_empty() && !name.is_empty() && !key.contains(['\t', '\n']) && !name.contains(['\t', '\n']) {
            out += &format!("{key}\t{name}\n");
        }
    }
    out
}

pub fn unique_type_ahead(labels: &[String], typed: char) -> i32 {
    if typed == '\0' || typed.is_whitespace() {
        return -1;
    }
    let mut found = -1;
    for (i, label) in labels.iter().enumerate() {
        if !label.is_empty() && label.chars().next().unwrap().to_ascii_lowercase() == typed.to_ascii_lowercase() {
            if found >= 0 {
                return -1; // several: ambiguous
            }
            found = i as i32;
        }
    }
    found
}

pub fn next_type_ahead(labels: &[String], selectable: &[bool], current: i32, typed: char) -> i32 {
    if typed == '\0' || typed.is_whitespace() || labels.is_empty() {
        return -1;
    }
    let n = labels.len() as i32;
    let start = if current >= 0 && current < n { current + 1 } else { 0 };
    for k in 0..n {
        let i = (start + k) % n;
        if (i as usize) < selectable.len() && !selectable[i as usize] {
            continue;
        }
        let label = &labels[i as usize];
        if let Some(first) = label.find(|c: char| c != ' ') {
            let c = label[first..].chars().next().unwrap();
            if c.to_ascii_lowercase() == typed.to_ascii_lowercase() {
                return i;
            }
        }
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_key_values() {
        let kv = parse_key_values("a=1\n  b = two words \r\nnoequals\n=x\na=3\nc=\n");
        assert_eq!(kv.len(), 3);
        assert_eq!(kv["a"], "3");
        assert_eq!(kv["b"], "two words");
        assert!(kv["c"].is_empty());
    }

    #[test]
    fn prefs_paths_keep_a_trailing_space() {
        let spaced = "/Users/me/Desktop/all in mac ssd/lunx ";
        assert_eq!(encode_settings_path(spaced), format!("{spaced}/"));
        assert_eq!(decode_settings_path(&encode_settings_path(spaced)), spaced);
        let kv = parse_key_values(&format!("show=1\nfolder={}\nownFolder=1\n", encode_settings_path(spaced)));
        assert_eq!(decode_settings_path(&kv["folder"]), spaced);
        assert_eq!(encode_settings_path("/Users/me/Music"), "/Users/me/Music");
        assert_eq!(decode_settings_path("/Users/me/Music"), "/Users/me/Music");
        assert_eq!(encode_settings_path("C:\\"), "C:\\");
        assert_eq!(decode_settings_path("C:\\"), "C:\\");
    }

    #[test]
    fn prefs_autosave_choices_and_backup_rotation() {
        assert_eq!(clamp_autosave_minutes(0), 0);
        assert_eq!(clamp_autosave_minutes(-5), 0);
        assert_eq!(clamp_autosave_minutes(2), 2);
        assert_eq!(clamp_autosave_minutes(4), 5);
        assert_eq!(clamp_autosave_minutes(999), 30);
        assert_eq!(clamp_autosave_minutes(3), 2);
        assert_eq!(clamp_autosave_keep(0), 1);
        assert_eq!(clamp_autosave_keep(500), 100);
        assert_eq!(clamp_autosave_keep(7), 7);

        let a = backup_name("Night Drive", 2026, 10, 16, 9, 5, 3);
        assert_eq!(a, "Night Drive (2026-10-16 09.05.03)");
        assert!(is_backup_of(&a, "Night Drive"));
        assert!(is_backup_of("Night Drive", "Night Drive"));
        assert!(!is_backup_of("Night Drive 2 (2026-10-16 09.05.03)", "Night Drive"));
        assert!(!is_backup_of("Night Drive (2026-10-16 09.05.0x)", "Night Drive"));
        assert!(!is_backup_of("Night (2026-10-16 09.05.03)", "Night Drive"));

        let names: Vec<String> = vec![
            backup_name("Song", 2026, 10, 16, 10, 0, 0),
            backup_name("Song", 2026, 10, 15, 23, 59, 0),
            "Song".to_string(),
            backup_name("Other", 2026, 1, 1, 0, 0, 0),
            backup_name("Song", 2026, 10, 16, 11, 0, 0),
        ];
        let gone = backups_to_remove(&names, "Song", 2);
        assert_eq!(gone.len(), 2);
        assert_eq!(gone[0], "Song");
        assert_eq!(gone[1], backup_name("Song", 2026, 10, 15, 23, 59, 0));
        assert!(backups_to_remove(&names, "Song", 10).is_empty());
        assert!(backups_to_remove(&names, "Other", 1).is_empty());
        assert_eq!(clamp_undo_levels(1), 10);
        assert_eq!(clamp_undo_levels(5000), 1000);
        assert_eq!(clamp_undo_levels(250), 250);
        assert!((buffer_latency_ms(480, 48000.0) - 10.0).abs() < 1e-9);
        assert_eq!(buffer_latency_ms(256, 0.0), 0.0);
    }

    #[test]
    fn prefs_midi_velocity_curves_and_device_settings() {
        assert_eq!(map_velocity(0.5, VelocityCurve::Linear), 0.5);
        assert!(map_velocity(0.5, VelocityCurve::Soft) > 0.6);
        assert!(map_velocity(0.5, VelocityCurve::Hard) < 0.35);
        assert_eq!(map_velocity(0.2, VelocityCurve::Fixed), 1.0);
        assert_eq!(map_velocity(0.0, VelocityCurve::Fixed), 0.0);
        assert_eq!(map_velocity(1.0, VelocityCurve::Soft), 1.0);
        assert_eq!(map_velocity(1.0, VelocityCurve::Hard), 1.0);
        assert_eq!(map_velocity(2.0, VelocityCurve::Linear), 1.0);

        let mut p = MidiPrefs::default();
        assert!(p.accepts("Keystation 49", 3));
        let mut k = MidiInputPrefs { name: "Keystation 49".into(), midi_channel: 2, target: 4, ..Default::default() };
        p.set_input(&k);
        let pads = MidiInputPrefs { name: "Pads | MPD=218".into(), enabled: false, ..Default::default() };
        p.set_input(&pads);
        p.velocity = VelocityCurve::Soft;
        p.pickup = true;
        assert_eq!(p.inputs.len(), 2);
        assert!(p.accepts("Keystation 49", 2));
        assert!(!p.accepts("Keystation 49", 3));
        assert!(!p.accepts("Pads | MPD=218", 1));
        assert_eq!(p.input("Keystation 49").target, 4);
        assert_eq!(p.input("Other").target, -1);

        let back = MidiPrefs::from_text(&p.to_text());
        assert_eq!(back, p);
        assert!(!back.input("Pads | MPD=218").enabled);

        k.midi_channel = 0;
        k.target = -1;
        p.set_input(&k);
        assert_eq!(p.inputs.len(), 1);
        assert_eq!(MidiPrefs::from_text("input=1|99|-7|X\ninput=junk\nvelocity=hard\n").input("X").midi_channel, 16);
        assert_eq!(MidiPrefs::from_text("velocity=hard").velocity, VelocityCurve::Hard);
    }

    #[test]
    fn prefs_midi_pickup() {
        assert!(!pickup_reached(0.5, -1.0, 0.1, DEFAULT_PICKUP_TOLERANCE));
        assert!(pickup_reached(0.5, -1.0, 0.5, DEFAULT_PICKUP_TOLERANCE));
        assert!(!pickup_reached(0.5, 0.1, 0.3, DEFAULT_PICKUP_TOLERANCE));
        assert!(pickup_reached(0.5, 0.3, 0.7, DEFAULT_PICKUP_TOLERANCE));
        assert!(pickup_reached(0.5, 0.9, 0.2, DEFAULT_PICKUP_TOLERANCE));
        assert!(pickup_reached(0.5, 0.2, 0.505, DEFAULT_PICKUP_TOLERANCE));

        let mut st = PickupState::new();
        assert!(!pickup_update(&mut st, 0.5, 0.1, DEFAULT_PICKUP_TOLERANCE));
        assert!(!pickup_update(&mut st, 0.5, 0.3, DEFAULT_PICKUP_TOLERANCE));
        assert!(pickup_update(&mut st, 0.5, 0.6, DEFAULT_PICKUP_TOLERANCE));
        assert!(pickup_update(&mut st, 0.6, 0.9, DEFAULT_PICKUP_TOLERANCE));
        assert!(pickup_update(&mut st, 0.9, 0.2, DEFAULT_PICKUP_TOLERANCE));
        assert!(!pickup_update(&mut st, 0.8, 0.25, DEFAULT_PICKUP_TOLERANCE));
        assert!(pickup_update(&mut st, 0.8, 0.85, DEFAULT_PICKUP_TOLERANCE));
    }

    #[test]
    fn prefs_plugin_manager_filter_and_favourites() {
        let rows = vec![
            PluginRow {
                name: "Serum".into(),
                vendor: "Xfer Records".into(),
                format: "VST3".into(),
                category: "Synth".into(),
                file: "C:\\VST3\\Serum.vst3".into(),
                id: "s".into(),
                instrument: true,
                status: PluginStatus::Ok,
                favourite: true,
                ..Default::default()
            },
            PluginRow {
                name: "Pro-Q 3".into(),
                vendor: "FabFilter".into(),
                format: "VST3".into(),
                category: "EQ".into(),
                file: "C:\\VST3\\Pro-Q 3.vst3".into(),
                id: "q".into(),
                ..Default::default()
            },
            PluginRow {
                name: "Broken".into(),
                format: "CLAP".into(),
                file: "C:\\CLAP\\Broken.clap".into(),
                status: PluginStatus::Failed,
                ..Default::default()
            },
            PluginRow {
                name: "Analog Lab".into(),
                vendor: "Arturia".into(),
                format: "CLAP".into(),
                category: "Synth".into(),
                file: "C:\\CLAP\\Analog Lab.clap".into(),
                id: "a".into(),
                instrument: true,
                status: PluginStatus::MissingFile,
                ..Default::default()
            },
        ];
        assert_eq!(visible_plugins(&rows, "", PluginFilter::All, PluginSort::Name, false), vec![3, 2, 1, 0]);
        assert_eq!(visible_plugins(&rows, "", PluginFilter::Instruments, PluginSort::Name, false), vec![3, 0]);
        assert_eq!(visible_plugins(&rows, "", PluginFilter::Effects, PluginSort::Name, false), vec![1]);
        assert_eq!(visible_plugins(&rows, "", PluginFilter::Favourites, PluginSort::Name, false), vec![0]);
        assert_eq!(visible_plugins(&rows, "", PluginFilter::Failed, PluginSort::Name, false), vec![3, 2]);
        assert_eq!(visible_plugins(&rows, "fab vst3", PluginFilter::All, PluginSort::Name, false), vec![1]);
        assert_eq!(visible_plugins(&rows, "SYNTH", PluginFilter::All, PluginSort::Vendor, false), vec![3, 0]);
        assert_eq!(visible_plugins(&rows, "", PluginFilter::All, PluginSort::Format, false), vec![3, 2, 1, 0]);
        assert_eq!(visible_plugins(&rows, "", PluginFilter::All, PluginSort::Name, true), vec![0, 1, 2, 3]);
        assert_eq!(visible_plugins(&rows, "", PluginFilter::All, PluginSort::Status, false), vec![1, 0, 2, 3]);

        let fav: BTreeSet<String> = ["VST3-Serum-1".to_string(), "CLAP-x".to_string()].into_iter().collect();
        assert_eq!(parse_favourites(&format_favourites(&fav)), fav);
        assert_eq!(parse_favourites("\n  a \r\n\nb\n").len(), 2);
    }
}
