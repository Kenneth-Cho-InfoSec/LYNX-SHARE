//! The "audio device is used by another window" link: which window holds the saved audio device, the bar's text, what
//! a received verb does and when this window reopens the device. Port of the pure decisions of `src/ui/WindowAudio.cpp`;
//! opening the device, the JUCE device manager, the inter-window messages and the bar widget are host glue.

/// An audio device: its type and name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub kind: String,
    pub name: String,
}

impl Device {
    pub fn is_empty(&self) -> bool {
        self.kind.is_empty() && self.name.is_empty()
    }

    /// "Type: Name" (or the one that is there).
    pub fn shown(&self) -> String {
        if self.name.is_empty() {
            return self.kind.clone();
        }
        if self.kind.is_empty() {
            return self.name.clone();
        }
        format!("{}: {}", self.kind, self.name)
    }
}

/// The saved audio setup, as the settings XML stores it (the MIDI parts are not read back here).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub device_type: String,
    pub output_name: String,
    pub input_name: String,
    pub default_midi_output: Option<String>,
    pub midi_inputs: Vec<String>,
}

impl Setup {
    /// The device the setup plays through: the output, else the input.
    pub fn device(&self) -> Device {
        let name = if self.output_name.is_empty() { self.input_name.clone() } else { self.output_name.clone() };
        Device { kind: self.device_type.clone(), name }
    }

    /// The setup without its MIDI parts (the engine opens MIDI itself, as at the start).
    pub fn without_midi(&self) -> Setup {
        Setup { default_midi_output: None, midi_inputs: Vec::new(), ..self.clone() }
    }
}

/// Another LYNX window, as the cross-window registry knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowEntry {
    pub pid: i32,
    pub device: Device,
    pub project: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Received {
    ReleaseAudio,
    AudioReleased,
    AudioBusy,
    Bye,
    Hello,
}

pub fn received_of(verb: &str) -> Option<Received> {
    match verb {
        "release-audio" => Some(Received::ReleaseAudio),
        "audio-released" => Some(Received::AudioReleased),
        "audio-busy" => Some(Received::AudioBusy),
        "bye" => Some(Received::Bye),
        "hello" | "changed" => Some(Received::Hello),
        _ => None,
    }
}

/// What a received verb does here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceivedAction {
    Nothing,
    /// The other window is busy recording / rendering: post the hint.
    BusyHint,
    /// It let the device go for us: reopen it.
    Reopen,
    /// Refresh the link (the window is gone or changed).
    Refresh,
    /// Evaluate who holds the device.
    Evaluate,
    /// Another window asked for the device: stop playing, close it and answer "audio-released".
    LetGo,
}

pub fn received_action(verb: Received, from: i32, asked: i32) -> ReceivedAction {
    match verb {
        Received::ReleaseAudio => ReceivedAction::LetGo, // the caller checks its own recording state first
        Received::AudioReleased => {
            if asked == from {
                ReceivedAction::Reopen
            } else {
                ReceivedAction::Nothing
            }
        }
        Received::AudioBusy => ReceivedAction::BusyHint,
        Received::Bye => ReceivedAction::Refresh,
        Received::Hello => ReceivedAction::Evaluate,
    }
}

/// The window that already plays through `wanted` (not this one).
pub fn holder_of(wanted: &Device, now: &Device, others: &[WindowEntry]) -> Option<WindowEntry> {
    if wanted.is_empty() || now == wanted {
        return None;
    }
    others.iter().find(|e| &e.device == wanted).cloned()
}

/// The bar's text while another window holds the device.
pub fn bar_text(wanted: &Device, project: &str) -> String {
    let project = if project.is_empty() { "Untitled" } else { project };
    format!(
        "{} plays in another LYNX SHARE window ({}): only one program can use this audio device at a time.",
        wanted.shown(),
        project
    )
}

/// Whether "Make this window the one that plays" can reopen at once (nobody holds it).
pub fn play_here_reopens(holder_pid: i32) -> bool {
    holder_pid == 0
}

/// After the window that had the device went away: this one, which let it go, plays again.
pub fn should_reopen(gave: bool, holder_pid: i32, asked: i32, wanted: &Device, others: &[WindowEntry]) -> bool {
    gave && holder_pid == 0 && asked == 0 && !others.iter().any(|e| &e.device == wanted)
}

/// The bar's text when reopening failed.
pub fn open_error_text(wanted: &Device) -> String {
    format!("Could not open the audio device {}. Settings › Audio chooses another one.", wanted.shown())
}

/// The state the link keeps (its fields, for tests).
#[derive(Clone, Debug, Default)]
pub struct LinkState {
    pub wanted: Option<Setup>,
    pub holder_pid: i32,
    pub asked: i32,
    pub gave: bool,
    pub saving_off: bool,
    pub bar_shown: bool,
}

impl LinkState {
    /// A device change: who holds the device now, and whether the bar shows.
    pub fn evaluate(&mut self, now: &Device, others: &[WindowEntry]) -> Option<WindowEntry> {
        let wanted = self.wanted.as_ref().map(Setup::device).unwrap_or_default();
        let holder = holder_of(&wanted, now, others);
        self.holder_pid = holder.as_ref().map(|e| e.pid).unwrap_or(0);
        if self.holder_pid != 0 && !self.saving_off {
            self.keep_saved_setup();
        }
        self.bar_shown = self.holder_pid != 0;
        holder
    }

    /// The stand-in device this window opened never replaces the saved setup.
    pub fn keep_saved_setup(&mut self) -> bool {
        if self.saving_off {
            return false;
        }
        self.saving_off = true;
        true
    }

    /// A verb from another window: what to do.
    pub fn receive(&mut self, verb: &str, from: i32, recording: bool) -> ReceivedAction {
        let Some(verb) = received_of(verb) else {
            return ReceivedAction::Nothing;
        };
        if verb == Received::ReleaseAudio {
            if recording {
                return ReceivedAction::Nothing; // the caller answers "audio-busy"
            }
            self.gave = true;
            return ReceivedAction::LetGo;
        }
        let action = received_action(verb, from, self.asked);
        if verb == Received::AudioReleased {
            self.asked = 0;
        }
        action
    }

    /// "Make this window the one that plays": either reopen now or ask the holder to let go.
    pub fn play_here(&mut self, send_ok: bool) -> PlayHere {
        if play_here_reopens(self.holder_pid) {
            return PlayHere::Reopen;
        }
        self.asked = self.holder_pid;
        if send_ok { PlayHere::Asked(self.holder_pid) } else { PlayHere::SendFailed }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayHere {
    Reopen,
    Asked(i32),
    SendFailed,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Setup {
        Setup {
            device_type: "ALSA".into(),
            output_name: "Speakers".into(),
            input_name: "Mic".into(),
            default_midi_output: Some("Midi".into()),
            midi_inputs: vec!["Keys".into()],
        }
    }

    #[test]
    fn a_setup_names_its_device() {
        let s = setup();
        assert_eq!(s.device(), Device { kind: "ALSA".into(), name: "Speakers".into() });
        let input_only = Setup { output_name: String::new(), ..s.clone() };
        assert_eq!(input_only.device().name, "Mic");
        assert_eq!(Device { kind: "ALSA".into(), name: String::new() }.shown(), "ALSA");
        assert_eq!(Device { kind: String::new(), name: "Speakers".into() }.shown(), "Speakers");
        let bare = s.without_midi();
        assert_eq!(bare.default_midi_output, None);
        assert!(bare.midi_inputs.is_empty());
        assert_eq!(bare.device(), s.device());
    }

    #[test]
    fn the_holder_is_the_window_with_the_saved_device() {
        let wanted = Device { kind: "ALSA".into(), name: "Speakers".into() };
        let others = vec![WindowEntry { pid: 42, device: wanted.clone(), project: "Album".into() }];
        assert_eq!(holder_of(&wanted, &Device::default(), &others).unwrap().pid, 42);
        // this window already has it
        assert_eq!(holder_of(&wanted, &wanted, &others), None);
        assert_eq!(holder_of(&Device::default(), &Device::default(), &others), None);
        assert_eq!(bar_text(&wanted, "Album"), "ALSA: Speakers plays in another LYNX SHARE window (Album): only one program can use this audio device at a time.");
        assert!(bar_text(&wanted, "").contains("(Untitled)"));
    }

    #[test]
    fn received_verbs_decide() {
        assert_eq!(received_of("release-audio"), Some(Received::ReleaseAudio));
        assert_eq!(received_of("hello"), Some(Received::Hello));
        assert_eq!(received_of("nope"), None);
        assert_eq!(received_action(Received::AudioReleased, 7, 7), ReceivedAction::Reopen);
        assert_eq!(received_action(Received::AudioReleased, 7, 8), ReceivedAction::Nothing);
        assert_eq!(received_action(Received::AudioBusy, 7, 8), ReceivedAction::BusyHint);
        assert_eq!(received_action(Received::Bye, 7, 8), ReceivedAction::Refresh);
        assert_eq!(received_action(Received::Hello, 7, 8), ReceivedAction::Evaluate);
    }

    #[test]
    fn the_link_state_machine() {
        let wanted = Device { kind: "ALSA".into(), name: "Speakers".into() };
        let others = vec![WindowEntry { pid: 42, device: wanted.clone(), project: "Album".into() }];
        let mut link = LinkState { wanted: Some(setup()), ..LinkState::default() };
        let holder = link.evaluate(&Device::default(), &others).unwrap();
        assert_eq!(holder.pid, 42);
        assert_eq!(link.holder_pid, 42);
        assert!(link.bar_shown);
        assert!(link.saving_off); // it keeps the saved setup while another window holds it
        // ask it to let go
        assert_eq!(link.play_here(true), PlayHere::Asked(42));
        assert_eq!(link.asked, 42);
        // it answered
        assert_eq!(link.receive("audio-released", 42, false), ReceivedAction::Reopen);
        assert_eq!(link.asked, 0);
        // a busy holder
        assert_eq!(link.receive("release-audio", 42, true), ReceivedAction::Nothing);
        assert_eq!(link.receive("release-audio", 42, false), ReceivedAction::LetGo);
        assert!(link.gave);
        // nobody holds it: play here reopens at once
        link.holder_pid = 0;
        assert_eq!(link.play_here(true), PlayHere::Reopen);
        // after the other window went away, a window that let it go plays again
        assert!(should_reopen(true, 0, 0, &wanted, &[]));
        assert!(!should_reopen(false, 0, 0, &wanted, &[]));
        assert!(!should_reopen(true, 42, 0, &wanted, &[]));
        assert!(!should_reopen(true, 0, 0, &wanted, &others));
        assert!(open_error_text(&wanted).starts_with("Could not open the audio device ALSA: Speakers"));
    }
}
