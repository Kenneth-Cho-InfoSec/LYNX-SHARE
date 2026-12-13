//! The MIDI Out editor's model: the General MIDI program names, a knob's "Configure..." form (type, names, controller,
//! range, channel override, note-off) with its per-type ranges, the knob page indexing, and a reset's messages. Port of
//! the JUCE-free logic of `src/ui/MidiOutEditor.cpp`; the widgets and the window are host glue. The MIDI Out state is
//! `lynx_core::midiout`.

use lynx_core::midiout::{self, Control, Message, State, Type};

/// FL's GM instrument names (the same 128 standard names as "GM Instruments.txt").
pub const GM_PROGRAMS: [&str; 128] = [
    "Acoustic Grand Piano", "Bright Acoustic Piano", "Electric Grand Piano", "Honky-tonk Piano", "Electric Piano 1", "Electric Piano 2",
    "Harpsichord", "Clavi", "Celesta", "Glockenspiel", "Music Box", "Vibraphone", "Marimba", "Xylophone", "Tubular Bells", "Dulcimer",
    "Drawbar Organ", "Percussive Organ", "Rock Organ", "Church Organ", "Reed Organ", "Accordion", "Harmonica", "Tango Accordion",
    "Acoustic Guitar (nylon)", "Acoustic Guitar (steel)", "Electric Guitar (jazz)", "Electric Guitar (clean)", "Electric Guitar (muted)",
    "Overdriven Guitar", "Distortion Guitar", "Guitar harmonics", "Acoustic Bass", "Electric Bass (finger)", "Electric Bass (pick)",
    "Fretless Bass", "Slap Bass 1", "Slap Bass 2", "Synth Bass 1", "Synth Bass 2", "Violin", "Viola", "Cello", "Contrabass",
    "Tremolo Strings", "Pizzicato Strings", "Orchestral Harp", "Timpani", "String Ensemble 1", "String Ensemble 2", "SynthStrings 1",
    "SynthStrings 2", "Choir Aahs", "Voice Oohs", "Synth Voice", "Orchestra Hit", "Trumpet", "Trombone", "Tuba", "Muted Trumpet",
    "French Horn", "Brass Section", "SynthBrass 1", "SynthBrass 2", "Soprano Sax", "Alto Sax", "Tenor Sax", "Baritone Sax", "Oboe",
    "English Horn", "Bassoon", "Clarinet", "Piccolo", "Flute", "Recorder", "Pan Flute", "Blown Bottle", "Shakuhachi", "Whistle",
    "Ocarina", "Lead 1 (square)", "Lead 2 (sawtooth)", "Lead 3 (calliope)", "Lead 4 (chiff)", "Lead 5 (charang)", "Lead 6 (voice)",
    "Lead 7 (fifths)", "Lead 8 (bass + lead)", "Pad 1 (new age)", "Pad 2 (warm)", "Pad 3 (polysynth)", "Pad 4 (choir)", "Pad 5 (bowed)",
    "Pad 6 (metallic)", "Pad 7 (halo)", "Pad 8 (sweep)", "FX 1 (rain)", "FX 2 (soundtrack)", "FX 3 (crystal)", "FX 4 (atmosphere)",
    "FX 5 (brightness)", "FX 6 (goblins)", "FX 7 (echoes)", "FX 8 (sci-fi)", "Sitar", "Banjo", "Shamisen", "Koto", "Kalimba", "Bag pipe",
    "Fiddle", "Shanai", "Tinkle Bell", "Agogo", "Steel Drums", "Woodblock", "Taiko Drum", "Melodic Tom", "Synth Drum", "Reverse Cymbal",
    "Guitar Fret Noise", "Breath Noise", "Seashore", "Bird Tweet", "Telephone Ring", "Helicopter", "Applause", "Gunshot",
];

pub const KNOBS_PER_PAGE: usize = 9;
pub const PAGES: usize = 8;

/// FL's page of 3 x 3 knobs: the control index.
pub fn knob_index(page: i32, knob: i32) -> i32 {
    page * KNOBS_PER_PAGE as i32 + knob
}

/// The control a knob shows (its name, else its type and number).
pub fn knob_name(state: &State, index: i32) -> String {
    if index < 0 || index as usize >= state.controls.len() {
        return String::new();
    }
    let c = &state.controls[index as usize];
    if !c.name.is_empty() {
        c.name.clone()
    } else if c.assigned() {
        midiout::label(c)
    } else {
        String::new()
    }
}

/// What the Configure form shows for a control.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlForm {
    pub control: Control,
    pub active: bool,
}

impl ControlForm {
    pub fn new(control: Control) -> Self {
        Self { active: control.active || !control.assigned(), control }
    }

    /// The type selected in the box (0..4).
    pub fn type_index(&self) -> i32 {
        self.control.r#type as i32
    }

    pub fn set_type(&mut self, index: i32) {
        self.control.r#type = int_to_type(index);
    }

    /// The number field's limit, whether it is enabled and its caption.
    pub fn number_rules(&self) -> NumberRules {
        let t = self.control.r#type;
        NumberRules {
            max: if matches!(t, Type::Rpn | Type::Nrpn) { 16383 } else { 127 },
            enabled: t != Type::Aftertouch,
            label: if t == Type::Note { "Velocity" } else { "Controller" },
            note_off_enabled: t == Type::Note,
        }
    }

    /// The control as accepted.
    pub fn read(&self) -> Control {
        let mut c = self.control.clone();
        c.active = self.active;
        c
    }

    /// Copy / paste between the forms (one clipboard, as FL's).
    pub fn copy(&self, clipboard: &mut Option<Control>) {
        *clipboard = Some(self.read());
    }

    pub fn paste(&mut self, clipboard: &Option<Control>) -> bool {
        let Some(c) = clipboard else {
            return false;
        };
        self.control = c.clone();
        self.active = c.active || !c.assigned();
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumberRules {
    pub max: i32,
    pub enabled: bool,
    pub label: &'static str,
    pub note_off_enabled: bool,
}

pub fn int_to_type(v: i32) -> Type {
    match v.clamp(0, 4) {
        0 => Type::Cc,
        1 => Type::Rpn,
        2 => Type::Nrpn,
        3 => Type::Aftertouch,
        _ => Type::Note,
    }
}

/// A channel override's menu text (0: Default, else 1..16).
pub fn channel_text(index: i32) -> String {
    if index <= 0 { "Default".to_string() } else { index.to_string() }
}

/// The control at a knob, set.
pub fn set_control(state: &mut State, index: i32, control: Control) -> bool {
    if index < 0 || index as usize >= state.controls.len() {
        return false;
    }
    state.controls[index as usize] = control;
    true
}

/// A reset: all controllers first when asked, then pan / volume / pitch as the state says.
pub fn reset_messages(state: &State, all_controllers_first: bool) -> Vec<Message> {
    let mut out = Vec::new();
    if all_controllers_first {
        out.push(midiout::reset_all_controllers(state));
    }
    let mut held = [0i32; midiout::CONTROL_COUNT];
    out.extend(midiout::reset_messages(
        state,
        midiout::pan_value(0.5),
        midiout::volume_value(0.75),
        midiout::bend_value(0.0),
        &mut held,
    ));
    out
}

/// The editor's height: margin, the channel row, the page strip, 3 knob rows and the buttons.
pub const EDITOR_HEIGHT: i32 = 8 + 44 + 6 + 26 + 6 + (8 + 3 * 96 + 8) + 6 + 28 + 8 + 30 + 8;

/// The knob grid's cell.
pub fn knob_area(index: i32, width: i32, top: i32) -> crate::window_places::Rect {
    let row = index / 3;
    let col = index % 3;
    let w = width / 3;
    crate::window_places::Rect::new(col * w, top + row * 96, w, 96)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gm_names_are_the_128() {
        assert_eq!(GM_PROGRAMS.len(), 128);
        assert_eq!(GM_PROGRAMS[0], "Acoustic Grand Piano");
        assert_eq!(GM_PROGRAMS[127], "Gunshot");
    }

    #[test]
    fn the_number_field_follows_the_type() {
        let mut f = ControlForm::new(Control::default());
        assert_eq!(f.number_rules(), NumberRules { max: 127, enabled: true, label: "Controller", note_off_enabled: false });
        f.set_type(1); // RPN
        assert_eq!(f.number_rules().max, 16383);
        f.set_type(3); // aftertouch
        assert!(!f.number_rules().enabled);
        f.set_type(4); // note
        assert_eq!(f.number_rules().label, "Velocity");
        assert!(f.number_rules().note_off_enabled);
        assert_eq!(int_to_type(8), Type::Note);
        assert_eq!(int_to_type(-1), Type::Cc);
        assert_eq!(f.type_index(), 4);
    }

    #[test]
    fn the_form_reads_the_control_and_keeps_an_unassigned_one_active() {
        let c = Control { number: 7, min: 1, max: 100, name: "Cutoff".into(), ..Control::default() };
        let mut f = ControlForm::new(c.clone());
        assert!(!f.active); // assigned: the knob sends only when active
        assert_eq!(f.read().active, false);
        f.active = true;
        assert_eq!(f.read(), Control { active: true, ..c });
        let fresh = ControlForm::new(Control::default());
        assert!(fresh.active);
    }

    #[test]
    fn copy_and_paste_share_one_clipboard() {
        let mut clipboard = None;
        let mut a = ControlForm::new(Control { number: 10, name: "A".into(), ..Control::default() });
        a.active = true;
        a.copy(&mut clipboard);
        let mut b = ControlForm::new(Control::default());
        assert!(b.paste(&clipboard));
        assert_eq!(b.read().number, 10);
        assert!(b.active);
        assert!(!ControlForm::new(Control::default()).paste(&None));
    }

    #[test]
    fn the_knob_grid() {
        assert_eq!(knob_index(0, 0), 0);
        assert_eq!(knob_index(2, 4), 22);
        assert_eq!(knob_index(7, 8), 71);
        assert_eq!(PAGES * KNOBS_PER_PAGE, midiout::CONTROL_COUNT);
        let mut s = State::new();
        s.controls[0] = Control { number: 74, active: true, name: "Bright".into(), ..Control::default() };
        assert_eq!(knob_name(&s, 0), "Bright");
        assert_eq!(knob_name(&s, 500), "");
        assert!(set_control(&mut s, 0, Control { number: 1, ..Control::default() }));
        assert_eq!(s.controls[0].number, 1);
        assert!(!set_control(&mut s, 500, Control::default()));
    }

    #[test]
    fn a_reset_sends_messages() {
        let s = State::new();
        assert!(!reset_messages(&s, false).is_empty());
        let all = reset_messages(&s, true);
        assert!(all.len() > reset_messages(&s, false).len());
        assert_eq!(channel_text(0), "Default");
        assert_eq!(channel_text(3), "3");
        assert_eq!(knob_area(4, 300, 10), crate::window_places::Rect::new(100, 106, 100, 96));
        assert!(EDITOR_HEIGHT > 300);
    }
}
