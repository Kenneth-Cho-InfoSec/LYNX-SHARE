//! The channel window's menus and dialogs as a state machine.
//!
//! Port of the dialog state of `ChannelPresetBar` (`Save preset...`) and `SettingsWindow` (the scaling
//! menu) in `src/ui/ChannelSettings.cpp`. The host shows the menus; this decides what is open, what a
//! choice means and what the window does next.

use crate::wrapper_menu::SavePresetDialog;

/// What is open over the channel window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DialogState {
    #[default]
    None,
    SavePreset(SavePresetDialog),
    Scaling { selected: i32 },
    Message { title: String, text: String },
}

/// Something the user or the host did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogEvent {
    OpenSavePreset { default_name: String },
    OpenScaling { stored: i32 },
    OpenMessage { title: String, text: String },
    SubmitPresetName,
    PickScale(i32),
    Saved { error: Option<String> },
    Cancel,
}

/// What the window must do after an event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DialogOutcome {
    #[default]
    None,
    SavePreset(String),
    SetScale(i32),
    Error(String),
}

/// The dialogs' machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogMachine {
    pub state: DialogState,
}

impl DialogMachine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handle(&mut self, event: DialogEvent) -> DialogOutcome {
        match event {
            DialogEvent::OpenSavePreset { default_name } => {
                self.state = DialogState::SavePreset(SavePresetDialog::prompt(&default_name));
                DialogOutcome::None
            }
            DialogEvent::OpenScaling { stored } => {
                self.state = DialogState::Scaling { selected: stored };
                DialogOutcome::None
            }
            DialogEvent::OpenMessage { title, text } => {
                self.state = DialogState::Message { title, text };
                DialogOutcome::None
            }
            DialogEvent::SubmitPresetName => match &mut self.state {
                DialogState::SavePreset(d) => match d.submit() {
                    Ok(name) => {
                        self.state = DialogState::None;
                        DialogOutcome::SavePreset(name)
                    }
                    Err(e) => DialogOutcome::Error(e),
                },
                _ => DialogOutcome::None,
            },
            DialogEvent::PickScale(stored) => {
                if let DialogState::Scaling { selected } = &mut self.state {
                    *selected = stored;
                    self.state = DialogState::None;
                    return DialogOutcome::SetScale(stored);
                }
                DialogOutcome::None
            }
            DialogEvent::Saved { error } => {
                if let DialogState::SavePreset(d) = &mut self.state {
                    match error {
                        Some(e) => d.failed(&e),
                        None => self.state = DialogState::None,
                    }
                }
                DialogOutcome::None
            }
            DialogEvent::Cancel => {
                self.state = DialogState::None;
                DialogOutcome::None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_preset_flow() {
        let mut m = DialogMachine::new();
        assert_eq!(m.handle(DialogEvent::OpenSavePreset { default_name: "Kick".into() }), DialogOutcome::None);
        assert!(matches!(m.state, DialogState::SavePreset(_)));
        assert_eq!(m.handle(DialogEvent::SubmitPresetName), DialogOutcome::SavePreset("Kick".into()));
        assert_eq!(m.state, DialogState::None);
        // an empty name stays open with the error
        m.handle(DialogEvent::OpenSavePreset { default_name: String::new() });
        assert_eq!(m.handle(DialogEvent::SubmitPresetName), DialogOutcome::Error("The preset needs a name".into()));
        assert!(matches!(m.state, DialogState::SavePreset(_)));
        // a failed save keeps it open
        m.handle(DialogEvent::Saved { error: Some("disk full".into()) });
        assert_eq!(m.state, DialogState::SavePreset(SavePresetDialog { open: true, name: String::new(), error: Some("disk full".into()) }));
        m.handle(DialogEvent::Saved { error: None });
        assert_eq!(m.state, DialogState::None);
    }

    #[test]
    fn scaling_flow() {
        let mut m = DialogMachine::new();
        m.handle(DialogEvent::OpenScaling { stored: 250 });
        assert_eq!(m.state, DialogState::Scaling { selected: 250 });
        assert_eq!(m.handle(DialogEvent::PickScale(100)), DialogOutcome::SetScale(100));
        assert_eq!(m.state, DialogState::None);
        assert_eq!(m.handle(DialogEvent::PickScale(100)), DialogOutcome::None);
    }

    #[test]
    fn events_do_nothing_in_the_wrong_dialog() {
        // the C++ widgets only answer their own events: a submit outside Save preset, a pick outside Scaling
        let mut m = DialogMachine::new();
        assert_eq!(m.handle(DialogEvent::SubmitPresetName), DialogOutcome::None);
        assert_eq!(m.handle(DialogEvent::PickScale(120)), DialogOutcome::None);
        assert_eq!(m.handle(DialogEvent::Saved { error: None }), DialogOutcome::None);
        assert_eq!(m.state, DialogState::None);

        m.handle(DialogEvent::OpenScaling { stored: 150 });
        let scaling = m.state.clone();
        assert_eq!(m.handle(DialogEvent::SubmitPresetName), DialogOutcome::None);
        assert_eq!(m.handle(DialogEvent::Saved { error: Some("x".into()) }), DialogOutcome::None);
        assert_eq!(m.state, scaling);

        m.handle(DialogEvent::OpenSavePreset { default_name: "A".into() });
        let save = m.state.clone();
        assert_eq!(m.handle(DialogEvent::PickScale(100)), DialogOutcome::None);
        assert_eq!(m.state, save);

        m.handle(DialogEvent::OpenMessage { title: "T".into(), text: "X".into() });
        let message = m.state.clone();
        assert_eq!(m.handle(DialogEvent::Saved { error: None }), DialogOutcome::None);
        assert_eq!(m.state, message);
    }

    #[test]
    fn openings_replace_each_other_and_cancel_closes_any_dialog() {
        let opens = [
            DialogEvent::OpenSavePreset { default_name: "Kick".into() },
            DialogEvent::OpenScaling { stored: 100 },
            DialogEvent::OpenMessage { title: "T".into(), text: "X".into() },
        ];
        for open in opens {
            let mut m = DialogMachine::new();
            m.handle(open.clone());
            assert_ne!(m.state, DialogState::None);
            m.handle(DialogEvent::OpenScaling { stored: 250 }); // the last one opened is the state
            assert_eq!(m.state, DialogState::Scaling { selected: 250 });
            m.handle(DialogEvent::Cancel);
            assert_eq!(m.state, DialogState::None);
            assert_eq!(m.handle(DialogEvent::Cancel), DialogOutcome::None);
        }

        // a failed save keeps its error until cancel, then the state is clean
        let mut m = DialogMachine::new();
        m.handle(DialogEvent::OpenSavePreset { default_name: "   ".into() });
        assert_eq!(m.handle(DialogEvent::SubmitPresetName), DialogOutcome::Error("The preset needs a name".into()));
        m.handle(DialogEvent::Saved { error: Some("disk full".into()) });
        m.handle(DialogEvent::Cancel);
        assert_eq!(m.state, DialogState::None);

        // the name is trimmed on submit
        m.handle(DialogEvent::OpenSavePreset { default_name: "  Pad  ".into() });
        assert_eq!(m.handle(DialogEvent::SubmitPresetName), DialogOutcome::SavePreset("Pad".into()));
        assert_eq!(m.state, DialogState::None);
    }

    #[test]
    fn cancel_and_messages() {
        let mut m = DialogMachine::new();
        m.handle(DialogEvent::OpenMessage { title: "Save preset".into(), text: "No room".into() });
        assert_eq!(m.state, DialogState::Message { title: "Save preset".into(), text: "No room".into() });
        m.handle(DialogEvent::Cancel);
        assert_eq!(m.state, DialogState::None);
        m.handle(DialogEvent::OpenSavePreset { default_name: "A".into() });
        m.handle(DialogEvent::Cancel);
        assert_eq!(m.state, DialogState::None);
        assert_eq!(m.handle(DialogEvent::SubmitPresetName), DialogOutcome::None);
    }
}
