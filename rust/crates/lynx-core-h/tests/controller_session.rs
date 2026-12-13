//! Round 190aw: the MIDI controller layer (core/ControllerProfile.h, core/ControllerSession.h).
//! Port of `tests/Controller190awTests.inc`: no hardware, the tests feed the bytes a device
//! sends and check what reaches the Surface and which bytes go back.

use std::collections::BTreeSet;
use std::rc::Rc;

use lynx_core::controllerprofile::{
    self as cp, Action, Command, Display, Encoding, Library, MessageKind, Profile, ValueMode, GENERIC_CHOICE,
};
use lynx_core::preferences::{MidiInputPrefs, MidiPrefs};
use lynx_core_h::controller_session::{
    Claims, Hub, Param, Session, Shared, Surface, Switch, display_ascii, pan_text, volume_text,
    Device,
};

#[derive(Clone)]
struct Track {
    name: String,
    volume: f32,
    pan: f32,
    mute: bool,
    solo: bool,
    arm: bool,
}

impl Default for Track {
    fn default() -> Self {
        Self { name: String::new(), volume: 0.8, pan: 0.5, mute: false, solo: false, arm: false }
    }
}

// LYNX as the layer sees it, with a log of what was asked of it.
#[derive(Default)]
struct FakeSurface {
    tracks: Vec<Track>, // 0 = Master
    rack: Vec<Track>,
    params: Vec<f32>,
    steps_on: Vec<bool>,
    selected_track: i32,
    selected: i32,
    playing: bool,
    recording: bool,
    pattern_mode: bool,
    click: bool,
    links: BTreeSet<(i32, i32)>, // (cc, channel) linked by hand
    log: Vec<String>,
}

impl FakeSurface {
    fn new(inserts: i32, channel_count: i32, param_count: i32) -> Self {
        let mut tracks = vec![Track::default(); (inserts + 1) as usize];
        tracks[0].name = "Master".into();
        for i in 1..=inserts {
            tracks[i as usize].name = format!("Insert {i}");
        }
        let mut rack = vec![Track::default(); channel_count as usize];
        for (i, t) in rack.iter_mut().enumerate() {
            t.name = format!("Chan {}", i + 1);
        }
        Self {
            tracks,
            rack,
            params: vec![0.25; param_count as usize],
            steps_on: vec![false; 16],
            selected_track: 1,
            selected: 0,
            playing: false,
            recording: false,
            pattern_mode: true,
            click: false,
            links: BTreeSet::new(),
            log: Vec::new(),
        }
    }

    fn f(v: f32) -> String {
        format!("{v:.3}")
    }
    fn did(&self, what: &str) -> bool {
        self.log.iter().any(|m| m == what)
    }
}

impl Surface for FakeSurface {
    fn command(&mut self, c: Command) {
        self.log.push(format!("command {}", c as i32));
        match c {
            Command::Play => self.playing = !self.playing,
            Command::Stop => self.playing = false,
            Command::Record => self.recording = !self.recording,
            Command::Loop => self.pattern_mode = !self.pattern_mode,
            Command::Metronome => self.click = !self.click,
            _ => {}
        }
    }
    fn lit(&self, c: Command) -> bool {
        match c {
            Command::Play => self.playing,
            Command::Stop => !self.playing,
            Command::Record => self.recording,
            Command::Loop => self.pattern_mode,
            Command::Metronome => self.click,
            _ => false,
        }
    }
    fn jog(&mut self, steps: i32) {
        self.log.push(format!("jog {steps}"));
    }

    fn mixer_tracks(&self) -> i32 {
        self.tracks.len() as i32
    }
    fn selected_mixer_track(&self) -> i32 {
        self.selected_track
    }
    fn select_mixer_track(&mut self, t: i32) {
        self.selected_track = t;
        self.log.push(format!("select track {t}"));
    }
    fn mixer_name(&self, t: i32) -> String {
        self.tracks[t as usize].name.clone()
    }
    fn mixer_value(&self, t: i32, p: Param) -> f32 {
        let k = &self.tracks[t as usize];
        if p == Param::Volume { k.volume } else { k.pan }
    }
    fn set_mixer_value(&mut self, t: i32, p: Param, v: f32) {
        let k = &mut self.tracks[t as usize];
        if p == Param::Volume { k.volume = v } else { k.pan = v }
        self.log.push(format!("{} {} {}", if p == Param::Volume { "volume" } else { "pan" }, t, Self::f(v)));
    }
    fn mixer_switch(&self, t: i32, s: Switch) -> bool {
        let k = &self.tracks[t as usize];
        match s {
            Switch::Mute => k.mute,
            Switch::Solo => k.solo,
            Switch::Arm => k.arm,
        }
    }
    fn set_mixer_switch(&mut self, t: i32, s: Switch, on: bool) {
        let k = &mut self.tracks[t as usize];
        match s {
            Switch::Mute => k.mute = on,
            Switch::Solo => k.solo = on,
            Switch::Arm => k.arm = on,
        }
        let what = match s {
            Switch::Mute => "mute",
            Switch::Solo => "solo",
            Switch::Arm => "arm",
        };
        self.log.push(format!("{what} {t} {}", if on { "on" } else { "off" }));
    }

    fn channels(&self) -> i32 {
        self.rack.len() as i32
    }
    fn selected_channel(&self) -> i32 {
        self.selected
    }
    fn select_channel(&mut self, c: i32) {
        self.selected = c;
        self.log.push(format!("select channel {c}"));
    }
    fn channel_name(&self, c: i32) -> String {
        self.rack[c as usize].name.clone()
    }
    fn channel_value(&self, c: i32, p: Param) -> f32 {
        let k = &self.rack[c as usize];
        if p == Param::Volume { k.volume } else { k.pan }
    }
    fn set_channel_value(&mut self, c: i32, p: Param, v: f32) {
        let k = &mut self.rack[c as usize];
        if p == Param::Volume { k.volume = v } else { k.pan = v }
        self.log.push(format!(
            "{} {} {}",
            if p == Param::Volume { "channel volume" } else { "channel pan" },
            c,
            Self::f(v)
        ));
    }
    fn channel_muted(&self, c: i32) -> bool {
        self.rack[c as usize].mute
    }
    fn set_channel_muted(&mut self, c: i32, m: bool) {
        self.rack[c as usize].mute = m;
        self.log.push(format!("channel mute {c} {}", if m { "on" } else { "off" }));
    }

    fn plugin_name(&self) -> String {
        "Synth".into()
    }
    fn plugin_params(&self) -> i32 {
        self.params.len() as i32
    }
    fn plugin_param_name(&self, i: i32) -> String {
        format!("Par {}", i + 1)
    }
    fn plugin_param(&self, i: i32) -> f32 {
        self.params[i as usize]
    }
    fn set_plugin_param(&mut self, i: i32, v: f32) {
        self.params[i as usize] = v;
        self.log.push(format!("param {i} {}", Self::f(v)));
    }

    fn play_note(&mut self, key: i32, velocity: f32, on: bool) {
        self.log.push(format!(
            "{} {} {}",
            if on { "note on" } else { "note off" },
            key,
            Self::f(velocity)
        ));
    }
    fn steps(&self) -> i32 {
        self.steps_on.len() as i32
    }
    fn step(&self, i: i32) -> bool {
        self.steps_on[i as usize]
    }
    fn set_step(&mut self, i: i32, on: bool) {
        self.steps_on[i as usize] = on;
        self.log.push(format!("step {i} {}", if on { "on" } else { "off" }));
    }

    fn linked_by_hand(&self, cc: i32, channel: i32) -> bool {
        self.links.contains(&(cc, channel)) || self.links.contains(&(cc, -1))
    }
}

// what was sent to a device, as hex ("90 5E 7F")
#[derive(Default)]
struct Wire {
    messages: Vec<String>,
}

impl Wire {
    fn push(&mut self, bytes: &[u8]) {
        let text = bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
        self.messages.push(text);
    }
    fn sender(&mut self) -> impl FnMut(&[u8]) + '_ {
        move |bytes| self.push(bytes)
    }
    fn has(&self, m: &str) -> bool {
        self.messages.iter().any(|x| x == m)
    }
    fn count(&self, prefix: &str) -> i32 {
        self.messages.iter().filter(|m| m.starts_with(prefix)).count() as i32
    }
    fn clear(&mut self) {
        self.messages.clear();
    }
}

fn feed(s: &mut Session, surface: &mut FakeSurface, shared: &mut Shared, bytes: &[u8]) -> bool {
    s.input(bytes, surface, shared)
}

// the text a display sysex carries after its header ("F0 00 00 66 14 12 <pos>")
fn lcd_text(hex_message: &str, header_bytes: usize) -> String {
    let mut out = String::new();
    for (i, byte) in hex_message.split_whitespace().enumerate() {
        if i >= header_bytes && byte != "F7" {
            out.push(u8::from_str_radix(byte, 16).unwrap() as char);
        }
    }
    out
}

const MOTOR_PROFILE: &str = r#"# test profile
[device]
name = Test motor surface
maker = Test
source = written for the tests
match = Test Control*, *Motor*
exclude = *XT*
group = test
strips = 8
layers = pan, plugin

[init]
send = F0 00 00 66 14 00 F7

[exit]
send = F0 00 00 66 14 08 F7

[input]
bend ch 1-8 = mixer.volume
bend ch 9 = master.volume
note 104-111 = mixer.touch
note 112 = master.touch
cc 16-23 ch 1 = mixer.pan mode=sign step=0.02 layer=pan
cc 16-23 ch 1 = plugin.param mode=sign step=0.01 layer=plugin
cc 60 ch 1 = transport.jog mode=sign
note 0-7 ch 1 = mixer.arm
note 8-15 ch 1 = mixer.solo
note 16-23 ch 1 = mixer.mute
note 24-31 ch 1 = mixer.select
note 42 ch 1 = layer pan
note 43 ch 1 = layer plugin
note 46 ch 1 = mixer.bank.left
note 47 ch 1 = mixer.bank.right
note 48 ch 1 = mixer.strip.left
note 49 ch 1 = mixer.strip.right
note 44 ch 1 = plugin.page.left
note 45 ch 1 = plugin.page.right
note 86 ch 1 = transport.loop
note 89 ch 1 = transport.metronome
note 93 ch 1 = transport.stop
note 94 ch 1 = transport.play
note 95 ch 1 = transport.record

[feedback]
mixer.volume = bend ch 1-8
master.volume = bend ch 9
mixer.pan = cc 48-55 ch 1 ring=pan layer=pan
plugin.param = cc 48-55 ch 1 ring=wrap layer=plugin
mixer.arm = note 0-7 ch 1
mixer.solo = note 8-15 ch 1
mixer.mute = note 16-23 ch 1
mixer.select = note 24-31 ch 1
layer pan = note 42 ch 1
layer plugin = note 43 ch 1
transport.loop = note 86 ch 1
transport.metronome = note 89 ch 1
transport.stop = note 93 ch 1
transport.play = note 94 ch 1
transport.record = note 95 ch 1

[display]
write = F0 00 00 66 14 12 {pos} {text} F7
width = 7
cells = 8
row 1 = mixer.name layer=pan
row 2 = mixer.pan layer=pan
row 1 = plugin.param.name layer=plugin
row 2 = plugin.param.value layer=plugin
"#;

const KNOB_PROFILE: &str = r#"[device]
name = Test knob box
match = Knob Box*

[input]
cc 0-7 ch 1 = mixer.volume          # sliders
cc 16-23 ch 1 = plugin.param        # knobs
cc 32-39 ch 1 = mixer.solo
cc 58 ch 1 = mixer.bank.left
cc 59 ch 1 = mixer.bank.right
cc 41 ch 1 = transport.play
cc 70 = channel.volume selected
note 36-43 ch 10 = pad.step
note 60-67 ch 10 = pad.note key=36
cc 9 ch 16 value 2 = transport.record
note 98 ch 1 = ignore               # a shift key
cc 0-127 ch 16 = ignore             # everything else on the control channel

[feedback]
mixer.solo = cc 32-39 ch 1
transport.play = cc 41 ch 1
pad.step = note 36-43 ch 10 on=3 off=1
"#;

fn profile_of(text: &str, id: &str) -> Rc<Profile> {
    let parsed = cp::parse_profile(text, id, None);
    for e in &parsed.errors {
        println!("  profile {id}: {e}");
    }
    Rc::new(parsed.profile)
}

#[test]
fn profile_file_parses_and_reports_errors_by_line() {
    let parsed = cp::parse_profile(MOTOR_PROFILE, "motor", None);
    assert!(parsed.ok());
    let p = &parsed.profile;
    assert!(p.id == "motor" && p.name == "Test motor surface" && p.maker == "Test" && p.group == "test" && p.strips == 8);
    assert!(p.sources.len() == 1 && p.match_.len() == 2 && p.exclude.len() == 1 && p.layers.len() == 2);
    assert!(p.init.len() == 1 && p.init[0].len() == 7 && p.init[0][5] == 0x00 && p.exit.len() == 1 && p.exit[0][5] == 0x08);
    assert!(p.bindings.len() == 24 && p.feedback.len() == 15 && p.display.rows.len() == 4);

    // ranges: 8 pitch bends over channels, 8 notes over numbers
    let faders = &p.bindings[0];
    assert!(faders.message.kind == MessageKind::Bend && faders.message.channel_range && faders.message.count == 8 && faders.action == Action::MixerVolume);
    assert!(!faders.pickup); // (a pitch-bend fader is a motor fader unless the file says pickup=on)
    assert!(faders.message.element(MessageKind::Bend, 3, 0) == 3 && faders.message.element(MessageKind::Bend, 8, 0) == -1);
    let pots = &p.bindings[4];
    assert!(pots.mode == ValueMode::RelativeSign && pots.layer == 0 && (pots.step - 0.02).abs() < 1e-6 && pots.message.channel == 0);
    assert!(pots.message.element(MessageKind::Cc, 0, 18) == 2
        && pots.message.element(MessageKind::Cc, 1, 18) == -1
        && pots.message.element(MessageKind::Note, 0, 18) == -1);
    assert!(p.bindings[5].layer == 1 && p.bindings[5].action == Action::PluginParam);
    assert!(p.feedback[2].encoding == Encoding::RingPan && p.feedback[2].layer == 0 && p.feedback[3].encoding == Encoding::RingWrap);
    assert!(p.display.width == 7 && p.display.cells == 8 && p.display.write.len() == 9 && p.display.write[6] == Display::POS
        && p.display.write[7] == Display::TEXT && p.display.write[8] == 0xF7);

    // the knob box: any channel, a value filter, 'selected', inline comments, LED values
    let knobs = cp::parse_profile(KNOB_PROFILE, "knobs", None);
    assert!(knobs.ok());
    assert!(knobs.profile.bindings.len() == 12 && knobs.profile.group.is_empty());
    assert!(knobs.profile.bindings[0].pickup && knobs.profile.bindings[0].mode == ValueMode::Absolute);
    assert!(knobs.profile.bindings[6].message.channel == -1 && knobs.profile.bindings[6].strip == cp::SELECTED_STRIP);
    assert!(knobs.profile.bindings[8].key == 36 && knobs.profile.bindings[9].value == 2 && knobs.profile.bindings[9].message.channel == 15);
    assert!(knobs.profile.feedback[2].on == 3 && knobs.profile.feedback[2].off == 1);

    // errors name their line; a file with errors is not a profile
    let bad = cp::parse_profile(
        "[device]\nname = Bad\n[input]\ncc 200 = mixer.volume\ncc 7 = mixer.volum\nnote 1-4 ch 1-4 = mixer.mute\n\
         cc 1 = transport.play 3\ncc 2 = mixer.pan mode=fast\ncc 3 = layer nowhere\n[feedback]\nmixer.mute = note 5\n[nonsense]\n",
        "bad",
        None,
    );
    assert!(!bad.ok());
    assert_eq!(bad.errors.len(), 8, "{:?}", bad.errors);
    let starts_with = |i: usize, prefix: &str| i < bad.errors.len() && bad.errors[i].starts_with(prefix);
    assert!(starts_with(0, "line 4:")
        && starts_with(1, "line 5: unknown action 'mixer.volum'")
        && starts_with(2, "line 6:")
        && starts_with(3, "line 7:")
        && starts_with(4, "line 8:")
        && starts_with(5, "line 9:")
        && starts_with(6, "line 11:")
        && starts_with(7, "line 12:"));
    assert!(!cp::parse_profile("", "empty", None).ok());
    assert!(!cp::parse_profile("[device]\nmaker = Nobody\n", "noname", None).ok());
    assert!(!cp::parse_profile("[device]\nname = X\n[display]\nrow 1 = mixer.name\n", "nowrite", None).ok());

    // a library: the user's file replaces a built-in of the same id; a broken file is left out with its errors;
    // extends takes the parent's maps and its own name and patterns
    let mut lib = Library::default();
    assert!(lib.add(MOTOR_PROFILE, "motor", false) && lib.add(KNOB_PROFILE, "knobs", false));
    assert!(!lib.add("[device]\nname = Broken\n[input]\ncc x = mixer.pan\n", "broken", true)
        && lib.profiles.len() == 2
        && lib.errors.len() == 1
        && lib.errors[0].starts_with("broken: line 4:"));
    assert!(lib.add(
        "[device]\nname = Clone keyboard\nmatch = Clone 49*\nextends = motor\nsource = the clone's manual\n",
        "clone",
        true
    ));
    let clone = lib.find("clone").unwrap();
    assert!(clone.name == "Clone keyboard" && clone.user && clone.bindings.len() == 24 && clone.match_.len() == 1
        && clone.match_[0] == "Clone 49*" && clone.sources.len() == 2 && clone.group == "test");
    assert!(!lib.add("[device]\nname = Orphan\nextends = nothing\n", "orphan", true));
    assert!(lib.add(&format!("{KNOB_PROFILE}\n[device]\nname = My knob box\n"), "knobs", true)
        && lib.profiles.len() == 3
        && lib.find("knobs").unwrap().name == "My knob box"
        && lib.find("knobs").unwrap().user);
}

#[test]
fn detects_by_port_name_and_follows_the_setting() {
    let mut lib = Library::default();
    lib.add(MOTOR_PROFILE, "motor", false);
    lib.add(KNOB_PROFILE, "knobs", false);
    lib.add("[device]\nname = Motor XT\nmatch = *Control XT*\nextends = motor\n", "motor-xt", false);

    assert!(cp::match_score(&["Test Control*".to_string()], "test control usb") > 0
        && cp::match_score(&["Test Control*".to_string()], "My Test Control") == 0);
    assert!(cp::match_score(&["*Motor*".to_string(), "Big Motor Desk".to_string()], "Big Motor Desk")
        > cp::match_score(&["*Motor*".to_string()], "Big Motor Desk"));
    assert!(cp::match_score(&[], "anything") == 0 && cp::match_score(&["*".to_string()], "anything") > 0);

    assert!(lib.detect("Test Control") == lib.find("motor"));
    assert!(lib.detect("Test Control XT") == lib.find("motor-xt")); // (excluded by the first, matched by the second)
    assert!(lib.detect("KNOB BOX 2") == lib.find("knobs"));
    assert!(lib.detect("Some Piano").is_none());

    // the setting: "" detects, "generic" turns the profile off, an id forces it (also on a port that does not match)
    assert!(lib.resolve("", "Test Control") == lib.find("motor"));
    assert!(lib.resolve(GENERIC_CHOICE, "Test Control").is_none());
    assert!(lib.resolve("knobs", "Some Piano") == lib.find("knobs"));
    assert!(lib.resolve("gone", "Test Control").is_none());

    // a user profile wins a tie against a built-in one
    lib.add("[device]\nname = Mine\nmatch = Knob Box*\n[input]\ncc 1 = transport.play\n", "mine", true);
    assert!(lib.detect("Knob Box") == lib.find("mine"));

    // the output port of an input port
    let outs: Vec<String> = ["Launch 49", "MIDIOUT2 (Launch 49)", "Desk DAW In", "Box MIDI In", "Thing Out", "Other"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(cp::paired_output("Launch 49", &outs), "Launch 49");
    assert_eq!(cp::paired_output("MIDIIN2 (Launch 49)", &outs), "MIDIOUT2 (Launch 49)");
    assert_eq!(cp::paired_output("Desk DAW Out", &outs), "Desk DAW In");
    assert_eq!(cp::paired_output("Box MIDI Out", &outs), "Box MIDI In");
    assert_eq!(cp::paired_output("Thing In", &outs), "Thing Out");
    assert!(cp::paired_output("Nothing", &outs).is_empty() && cp::paired_output("", &outs).is_empty());
}

#[test]
fn motor_faders_vpots_leds_and_lcd_round_trip() {
    let mut lynx = FakeSurface::new(20, 4, 20);
    lynx.tracks[2].mute = true;
    lynx.tracks[3].pan = 0.0;
    lynx.selected_track = 4;
    let mut shared = Shared::default();
    let mut s = Session::new(profile_of(MOTOR_PROFILE, "motor"), 0);
    let mut wire = Wire::default();

    // opening: the init message, then every fader, ring, LED and display cell
    s.open(&lynx, &shared, &mut wire.sender());
    assert!(!wire.messages.is_empty() && wire.messages[0] == "F0 00 00 66 14 00 F7");
    // insert 1 at 0.8: 0.8 × 1023 = 818 → << 4 = 13088 = 0x3320 → LSB 0x20, MSB 0x66
    assert!(wire.has("E0 20 66") && wire.has("E7 20 66") && wire.has("E8 20 66"));
    assert!(wire.has("90 11 7F") && wire.has("90 10 00")); // mute LED of strip 2 on, strip 1 off
    assert!(wire.has("90 1B 7F") && wire.has("90 18 00")); // select LED of strip 4
    assert!(wire.has("B0 30 16") && wire.has("B0 32 11")); // rings: centre (0x10 | 6), strip 3 hard left (0x10 | 1)
    assert!(wire.has("90 2A 7F") && wire.has("90 2B 00")); // the pan layer's LED
    assert!(wire.has("90 5D 7F") && wire.has("90 5E 00") && wire.has("90 56 7F")); // stopped, not playing, pattern mode
    assert_eq!(wire.count("F0 00 00 66 14 12"), 16);
    let lcd = |pos: u32, wire: &Wire| {
        let head = format!("F0 00 00 66 14 12 {pos:02X} ");
        for m in &wire.messages {
            if m.starts_with(&head) {
                return lcd_text(m, 7);
            }
        }
        "<none>".to_string()
    };
    assert_eq!(lcd(0, &wire), "Insert ");
    assert_eq!(lcd(7, &wire), "Insert ");
    assert_eq!(lcd(56, &wire), "C      ");
    assert_eq!(lcd(56 + 14, &wire), "L100   ");

    // nothing changed: nothing is sent
    wire.clear();
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.messages.is_empty());

    // a fader moves on the device (touch, move, release): LYNX follows, sends nothing while it is held and the
    // position once it is let go
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 104, 127]));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xE0, 0x00, 0x40])); // 8192 / 16383
    assert!(lynx.did("volume 1 0.500") && (lynx.tracks[1].volume - 0.50003).abs() < 1e-3);
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.messages.is_empty());
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 104, 0]));
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.messages.len() == 1 && wire.messages[0] == "E0 00 40"); // 0.50003 × 1023 = 512 → 8192

    // a fader moved in LYNX (mouse, automation): the motor follows; the master too
    wire.clear();
    lynx.tracks[5].volume = 1.0;
    lynx.tracks[0].volume = 0.0;
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.messages.len() == 2 && wire.has("E4 70 7F") && wire.has("E8 00 00"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xE8, 0x7F, 0x7F]) && lynx.did("volume 0 1.000"));

    // V-Pot: 3 ticks clockwise, then 1 counter-clockwise (bit 6), on strip 2: the pan moves by its step, the ring follows
    wire.clear();
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 17, 0x03]));
    assert!((lynx.tracks[2].pan - 0.56).abs() < 1e-5);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 17, 0x41]));
    assert!((lynx.tracks[2].pan - 0.54).abs() < 1e-5);
    lynx.tracks[2].pan = 1.0;
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.has("B0 31 1B")); // hard right: 0x10 | 11
    assert!(wire.count("F0 00 00 66 14 12 3F") == 1 && lcd_text(wire.messages.last().unwrap(), 7) == "R100   "); // row 2, cell 2: 56 + 7

    // buttons: press toggles, release does nothing; the LED shows LYNX's state, also when LYNX changed it
    wire.clear();
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 16, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 16, 0])
        && feed(&mut s, &mut lynx, &mut shared, &[0x80, 16, 64]));
    assert!(lynx.log.len() == 1 && lynx.did("mute 1 on"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 8 + 2, 127]) && lynx.did("solo 3 on"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 0 + 7, 127]) && lynx.did("arm 8 on"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 24 + 5, 127]) && lynx.did("select track 6"));
    lynx.tracks[2].mute = false; // (unmuted with the mouse)
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.has("90 10 7F") && wire.has("90 11 00") && wire.has("90 0A 7F") && wire.has("90 07 7F") && wire.has("90 1D 7F") && wire.has("90 1B 00"));
    assert_eq!(wire.messages.len(), 6);

    // transport
    wire.clear();
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 94, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 95, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 89, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 86, 127]));
    assert!(lynx.playing && lynx.recording && lynx.click && !lynx.pattern_mode);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 60, 0x01])
        && feed(&mut s, &mut lynx, &mut shared, &[0xB0, 60, 0x42])
        && lynx.did("jog 1")
        && lynx.did("jog -2"));
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.has("90 5E 7F") && wire.has("90 5D 00") && wire.has("90 5F 7F") && wire.has("90 59 7F") && wire.has("90 56 00") && wire.messages.len() == 5);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 93, 127]) && !lynx.playing);

    // what the profile does not name is not taken (it plays as before)
    assert!(!feed(&mut s, &mut lynx, &mut shared, &[0x90, 60, 100])
        && !feed(&mut s, &mut lynx, &mut shared, &[0xB0, 1, 64])
        && !feed(&mut s, &mut lynx, &mut shared, &[0xD0, 50])
        && !feed(&mut s, &mut lynx, &mut shared, &[0xEA, 0, 64]));
    let claims = Claims::new(s.profile());
    let note60 = [0x90, 60, 100];
    let play = [0x90, 94, 127];
    let play_off = [0x80, 94, 0];
    let bend1 = [0xE0, 0, 64];
    let bend11 = [0xEA, 0, 64];
    let pot = [0xB0, 16, 1];
    let pot_other = [0xB1, 16, 1];
    let pressure = [0xD0, 9];
    assert!(!claims.has(&note60) && claims.has(&play) && claims.has(&play_off) && claims.has(&bend1) && !claims.has(&bend11)
        && claims.has(&pot) && !claims.has(&pot_other) && !claims.has(&pressure) && !claims.has(&[]));

    // closing: LEDs and rings off, the display blank, faders left where they are, then the exit message
    wire.clear();
    s.close(&mut wire.sender());
    assert!(wire.has("90 10 00") && wire.has("90 5F 00") && wire.has("B0 31 00") && wire.count("E") == 0);
    assert!(wire.count("F0 00 00 66 14 12") == 16 && wire.messages.last().unwrap() == "F0 00 00 66 14 08 F7");
    wire.clear();
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.messages.is_empty());
}

#[test]
fn bank_switching_layers_and_pages() {
    let mut lynx = FakeSurface::new(20, 4, 20);
    lynx.tracks[9].mute = true;
    lynx.tracks[9].name = "Voz Líder ♪".into(); // an accent and a sign no display has
    let mut shared = Shared::default();
    let mut s = Session::new(profile_of(MOTOR_PROFILE, "motor"), 0);
    let mut wire = Wire::default();
    s.open(&lynx, &shared, &mut wire.sender());

    // bank right: the strips are inserts 9…16; LEDs and names follow
    wire.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 47, 127]) && shared.mixer_bank == 8);
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.has("90 10 7F")); // strip 1 = insert 9, muted
    assert!(wire.count("F0 00 00 66 14 12 00") == 1);
    for m in &wire.messages {
        if m.starts_with("F0 00 00 66 14 12 00") {
            assert_eq!(lcd_text(m, 7), "Voz Li ");
        }
    }
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 16 + 1, 127]) && lynx.did("mute 10 on"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xE2, 0x7F, 0x7F]) && lynx.did("volume 11 1.000"));

    // bank right again: inserts 17…20, the other strips are empty (off, blank, and do nothing)
    wire.clear();
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 47, 127]) && shared.mixer_bank == 16);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 47, 127]) && shared.mixer_bank == 16); // (no further bank)
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.has("B0 34 00") && wire.has("E4 00 00")); // strip 5: ring off, fader down
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 16 + 4, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0xE4, 0, 64])
        && lynx.log.is_empty());
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 16 + 3, 127]) && lynx.did("mute 20 on"));

    // one strip left, bank left twice, and no further
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 48, 127]) && shared.mixer_bank == 15);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 46, 127])
        && shared.mixer_bank == 7
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 46, 127])
        && shared.mixer_bank == 0);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 49, 127])
        && shared.mixer_bank == 1
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 48, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 48, 127])
        && shared.mixer_bank == 0);

    // the plug-in layer: the V-Pots turn the focused plugin's parameters, the rings and the display show them
    wire.clear();
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 43, 127]) && shared.layer == 1);
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.has("90 2B 7F") && wire.has("90 2A 00"));
    assert!(wire.has("B0 30 24")); // 0.25: wrap mode 0x20 | (1 + round (2.5) = 4)
    assert!(wire.count("F0 00 00 66 14 12") == 16);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 18, 0x05]) && lynx.did("param 2 0.300") && lynx.tracks[3].pan == 0.5);
    // next page: parameters 9…16, then 17…20, and no fourth page
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 45, 127]) && shared.page == 1);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 16, 0x41]) && lynx.did("param 8 0.240"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 45, 127])
        && shared.page == 2
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 45, 127])
        && shared.page == 2);
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 16 + 5, 0x01]) && lynx.log.is_empty()); // (parameter 22 does not exist)
    wire.clear();
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.has("B0 35 00"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 44, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 44, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0x90, 44, 127])
        && shared.page == 0);
    // back to pan
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 42, 127]) && shared.layer == 0);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 18, 0x05]) && (lynx.tracks[3].pan - 0.6).abs() < 1e-5);

    assert_eq!(display_ascii("Ação é ñ", 8), "Acao e n");
    assert_eq!(display_ascii("abc", 5), "abc  ");
    assert_eq!(display_ascii("日本", 3), "?? ");
    assert!(display_ascii("x", 0).is_empty());
    assert_eq!(pan_text(0.5), "C");
    assert_eq!(pan_text(0.0), "L100");
    assert_eq!(pan_text(0.75), "R50");
    assert_eq!(volume_text(0.8), "80%");
}

#[test]
fn extender_takes_the_next_strips_and_shares_the_bank() {
    use std::collections::BTreeMap;

    let mut lynx = FakeSurface::new(40, 4, 20);
    for i in 1..lynx.tracks.len() {
        lynx.tracks[i].name = format!("T{i}");
    }
    let mut lib = Library::default();
    lib.add(MOTOR_PROFILE, "motor", false);
    lib.add("[device]\nname = Motor XT\nmatch = *Control XT*\nextends = motor\n", "motor-xt", false);
    lib.add(KNOB_PROFILE, "knobs", false);

    let mut hub = Hub::default();
    let mut wires: BTreeMap<String, Wire> = BTreeMap::new();
    fn device_send(wires: &mut BTreeMap<String, Wire>, input: &str, bytes: &[u8]) {
        wires.entry(input.to_string()).or_default().push(bytes);
    }

    hub.configure(
        &[
            Device { input: "Test Control".into(), profile: lib.detect("Test Control") },
            Device { input: "Test Control XT".into(), profile: lib.detect("Test Control XT") },
            Device { input: "Piano".into(), profile: lib.detect("Piano") },
            Device { input: "Knob Box".into(), profile: lib.detect("Knob Box") },
        ],
        &lynx,
        &mut |input, bytes| device_send(&mut wires, input, bytes),
    );
    assert!(hub.has("Test Control") && hub.has("Test Control XT") && hub.has("Knob Box") && !hub.has("Piano"));
    assert!(hub.session("Test Control").unwrap().unit_offset() == 0 && hub.session("Test Control XT").unwrap().unit_offset() == 8);
    assert!(hub.shared("test").is_some() && hub.shared("test").unwrap().strips == 16);
    assert!(wires["Test Control"].has("F0 00 00 66 14 00 F7")
        && wires["Test Control XT"].has("F0 00 00 66 14 00 F7")
        && wires.get("Piano").map_or(true, |w| w.messages.is_empty()));

    // a device without a profile (generic) is not taken
    assert!(!hub.input("Piano", &[0x90, 94, 127], &mut lynx)
        && !hub.input("Piano", &[0xB0, 16, 1], &mut lynx)
        && lynx.log.is_empty());

    // the extender's strip 1 is insert 9
    assert!(hub.input("Test Control XT", &[0x90, 16, 127], &mut lynx) && lynx.did("mute 9 on"));
    assert!(hub.input("Test Control", &[0x90, 16, 127], &mut lynx) && lynx.did("mute 1 on"));
    // bank right on the main unit moves both by 16
    for w in wires.values_mut() {
        w.clear();
    }
    lynx.log.clear();
    assert!(hub.input("Test Control", &[0x90, 47, 127], &mut lynx) && hub.shared("test").unwrap().mixer_bank == 16);
    assert!(hub.input("Test Control XT", &[0x90, 16 + 7, 127], &mut lynx) && lynx.did("mute 32 on"));
    hub.refresh(&lynx, &mut |input, bytes| device_send(&mut wires, input, bytes));
    assert!(wires["Test Control XT"].has("90 17 7F") && wires["Test Control"].count("F0 00 00 66 14 12") == 8);
    // the knob box has its own bank
    assert!(hub.input("Knob Box", &[0xB0, 32, 127], &mut lynx) && lynx.did("solo 1 on"));

    // the extender is unplugged: it gets its closing messages, the main unit keeps its bank
    for w in wires.values_mut() {
        w.clear();
    }
    hub.configure(
        &[
            Device { input: "Test Control".into(), profile: lib.find("motor") },
            Device { input: "Knob Box".into(), profile: lib.find("knobs") },
        ],
        &lynx,
        &mut |input, bytes| device_send(&mut wires, input, bytes),
    );
    assert!(!hub.has("Test Control XT")
        && wires["Test Control XT"].messages.last().unwrap() == "F0 00 00 66 14 08 F7"
        && wires["Test Control"].messages.is_empty());
    assert!(hub.shared("test").unwrap().mixer_bank == 16 && hub.shared("test").unwrap().strips == 8);
    // the setting changes to "Generic controller": the session goes
    hub.configure(&[Device { input: "Knob Box".into(), profile: lib.find("knobs") }], &lynx, &mut |input, bytes| device_send(&mut wires, input, bytes));
    assert!(!hub.has("Test Control")
        && wires["Test Control"].messages.last().unwrap() == "F0 00 00 66 14 08 F7"
        && hub.shared("test").is_none());
    hub.close_all(&mut |input, bytes| device_send(&mut wires, input, bytes));
    assert!(!hub.has("Knob Box"));
}

#[test]
fn soft_takeover_for_knobs_and_sliders_without_motors() {
    let mut lynx = FakeSurface::new(20, 4, 20);
    let mut shared = Shared::default();
    let mut s = Session::new(profile_of(KNOB_PROFILE, "knobs"), 0);
    let mut wire = Wire::default();
    s.open(&lynx, &shared, &mut wire.sender());

    // slider 1 sits at 20 while insert 1 is at 0.8 (102): it moves nothing until it reaches the value
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 0, 20])
        && feed(&mut s, &mut lynx, &mut shared, &[0xB0, 0, 60])
        && feed(&mut s, &mut lynx, &mut shared, &[0xB0, 0, 90]));
    assert!(lynx.log.is_empty() && lynx.tracks[1].volume == 0.8);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 0, 104])); // crossed 0.8: caught
    assert!(lynx.did("volume 1 0.819"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 0, 30]) && (lynx.tracks[1].volume - 30.0 / 127.0).abs() < 1e-5); // and it stays caught

    // the value moved in LYNX: the slider has to reach it again
    lynx.tracks[1].volume = 0.9;
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 0, 31]) && lynx.log.is_empty());
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 0, 115]) && lynx.did("volume 1 0.906"));

    // bank right: slider 1 is now insert 9 (0.8) and must be caught again; a slider that lands on the value is caught at once
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 59, 127]) && shared.mixer_bank == 8);
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 0, 120]) && lynx.log.is_empty() && lynx.tracks[9].volume == 0.8);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 0, 101]) && lynx.did("volume 9 0.795"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 1, 102]) && lynx.did("volume 10 0.803")); // 102 / 127 is within a step of 0.8

    // knobs on the focused plugin's parameters (0.25 = 32): the same rule
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 16, 100]) && lynx.log.is_empty());
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 16, 31]) && lynx.did("param 0 0.244"));
    // the selected channel's volume, from any MIDI channel
    lynx.selected = 2;
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB5, 70, 102]) && lynx.did("channel volume 2 0.803"));

    // CC buttons with LEDs, pads as steps and as notes, a value filter
    wire.clear();
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 41, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0xB0, 41, 0])
        && lynx.playing);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x99, 36 + 4, 90])
        && feed(&mut s, &mut lynx, &mut shared, &[0x89, 36 + 4, 0])
        && lynx.did("step 4 on")
        && lynx.steps_on[4]);
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x99, 62, 127])
        && lynx.did("note on 38 1.000")
        && feed(&mut s, &mut lynx, &mut shared, &[0x89, 62, 0])
        && lynx.did("note off 38 0.000"));
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xBF, 9, 1])
        && !lynx.recording
        && feed(&mut s, &mut lynx, &mut shared, &[0xBF, 9, 2])
        && lynx.recording);
    // ignored controls are taken (they do not play) and do nothing; the first matching line wins
    lynx.log.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0x90, 98, 127])
        && feed(&mut s, &mut lynx, &mut shared, &[0xBF, 74, 127])
        && lynx.log.is_empty());
    assert!(Claims::new(s.profile()).has(&[0x90, 98, 127]) && !feed(&mut s, &mut lynx, &mut shared, &[0x91, 98, 127]));
    s.refresh(&lynx, &shared, &mut wire.sender());
    assert!(wire.has("B0 29 7F") && wire.has("99 28 03") && wire.messages.len() == 2);
}

#[test]
fn links_made_by_hand_come_first() {
    let mut lynx = FakeSurface::new(20, 4, 20);
    let mut shared = Shared::default();
    let mut s = Session::new(profile_of(KNOB_PROFILE, "knobs"), 0);
    let mut wire = Wire::default();
    s.open(&lynx, &shared, &mut wire.sender());

    // CC 16 on channel 1 is linked by hand (Link to MIDI controller): the profile leaves it to the link
    lynx.links.insert((16, 0));
    lynx.log.clear();
    assert!(!feed(&mut s, &mut lynx, &mut shared, &[0xB0, 16, 32]) && lynx.log.is_empty());
    // the next knob still belongs to the profile
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 17, 32]) && lynx.did("param 1 0.252"));
    // a link on any channel
    lynx.links.insert((41, -1));
    assert!(!feed(&mut s, &mut lynx, &mut shared, &[0xB0, 41, 127]) && !lynx.playing);
    // the link is removed: the profile has the control again
    lynx.links.clear();
    assert!(feed(&mut s, &mut lynx, &mut shared, &[0xB0, 41, 127]) && lynx.playing);
}

#[test]
fn old_settings_and_generic_devices_behave_as_before() {
    // a settings file written before controller types existed: every device detects, nothing else changes
    let old = "velocity=soft\npickup=1\nfootPedal=1\ninput=1|2|4|Keystation 49\ninput=0|0|-1|Pads | MPD=218\nlink=7|-1|4|0|0|0\n";
    let p = MidiPrefs::from_text(old);
    assert!(p.inputs.len() == 2
        && p.input("Keystation 49").controller.is_empty()
        && p.input("Keystation 49").midi_channel == 2
        && p.input("Keystation 49").target == 4
        && !p.input("Pads | MPD=218").enabled
        && p.global_links.len() == 1
        && p.pickup);
    assert_eq!(p.to_text(), old); // (and it is written back byte for byte)
    assert_eq!(MidiPrefs::from_text(&MidiPrefs::default().to_text()), MidiPrefs::default());

    // the controller type is kept per device, also for a device with no other setting and a name with '|' and '='
    let mut q = p.clone();
    let mut input = q.input("Keystation 49");
    input.controller = "mackie-control".into();
    q.set_input(&input);
    let box_ = MidiInputPrefs { name: "Box | A=B".into(), controller: GENERIC_CHOICE.into(), ..Default::default() };
    q.set_input(&box_);
    assert!(q.inputs.len() == 3);
    let back = MidiPrefs::from_text(&q.to_text());
    assert!(back == q
        && back.input("Keystation 49").controller == "mackie-control"
        && back.input("Keystation 49").target == 4
        && back.input("Box | A=B").controller == GENERIC_CHOICE
        && back.input("Box | A=B").enabled
        && back.input("Other").controller.is_empty());
    // back to "detect": the device leaves the list again
    let mut box_ = box_;
    box_.controller.clear();
    q.set_input(&box_);
    assert!(q.inputs.len() == 2 && !q.to_text().contains("Box"));
    // (the lines in either order)
    assert!(MidiPrefs::from_text("controller=knobs|Dev\ninput=1|3|-1|Dev\n").input("Dev").controller == "knobs"
        && MidiPrefs::from_text("controller=knobs|Dev\ninput=1|3|-1|Dev\n").input("Dev").midi_channel == 3);

    // LYNX ships no profile that takes a plain keyboard: with the built-in library a device nobody knows is generic
    let built_in = Library::built_in();
    assert!(built_in.errors.is_empty());
    assert!(built_in.resolve("", "Keystation 49").is_none() && built_in.resolve("", "USB MIDI Interface").is_none() && built_in.resolve("", "").is_none());
    assert!(built_in.resolve(GENERIC_CHOICE, "Mackie Control").is_none());

    // the MIDI thread's test: a generic device's messages are never taken; a profile takes its own controls only, and
    // not the controllers a MIDI link uses (those keep moving their parameter exactly as before)
    let none = Claims::default();
    let cc7 = [0xB0, 7, 100];
    let cc16 = [0xB0, 16, 100];
    let cc70 = [0xB3, 70, 1];
    let note = [0x90, 60, 100];
    let bend = [0xE0, 0, 64];
    assert!(!none.takes(&cc7, 0, 0) && !none.takes(&note, 0, 0) && !none.takes(&bend, 0, 0));
    let knobs = Claims::new(&profile_of(KNOB_PROFILE, "knobs"));
    assert!(knobs.takes(&cc7, 0, 0) && knobs.takes(&cc16, 0, 0) && knobs.takes(&cc70, 0, 0) && !knobs.takes(&note, 0, 0) && !knobs.takes(&bend, 0, 0));
    assert!(!knobs.takes(&cc7, 1 << 7, 0) && knobs.takes(&cc16, 1 << 7, 0));
    assert!(!knobs.takes(&cc70, 0, 1 << (70 - 64)) && knobs.takes(&cc70, 1 << 6, 0));

    // a Hub without devices, or with generic ones only, takes nothing and sends nothing
    let mut lynx = FakeSurface::new(20, 4, 20);
    let mut hub = Hub::default();
    let mut sent_any = false;
    let mut send = |_: &str, _: &[u8]| sent_any = true;
    hub.configure(
        &[
            Device { input: "Keystation 49".into(), profile: None },
            Device { input: "Pads".into(), profile: built_in.resolve("", "Pads") },
        ],
        &lynx,
        &mut send,
    );
    hub.refresh(&lynx, &mut send);
    assert!(!hub.has("Keystation 49") && !hub.input("Keystation 49", &cc7, &mut lynx) && !hub.input("Pads", &note, &mut lynx) && lynx.log.is_empty() && !sent_any);
}
