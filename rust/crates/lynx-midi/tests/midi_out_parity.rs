//! The MIDI Out cases of MidiOut167iTests.inc that live in this crate's reach: the state blob,
//! the knob / program / reset messages, the import layout and the Song target value. The cases
//! that need FL's real preset folder or the engine's Instrument stay in their own crates.

use lynx_core::cowvector::CowVector;
use lynx_core::midiout::{
    self, Control, Message, State, Type, CONTROL_COUNT, PROGRAM_PARAM, RESET_ALL, RESET_CUT_NOTES, RESET_PAN,
};
use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::song::Song;

fn cc(number: i32, min: i32, max: i32) -> Control {
    Control { number, active: true, min, max, ..Default::default() }
}

fn messages(s: &State, i: i32, value: i32, held: &mut i32) -> Vec<Message> {
    midiout::control_messages(s, i, value, held)
}

fn pack(status: i32, d1: i32, d2: i32) -> Message {
    midiout::pack(status, d1, d2)
}

fn channel_with(s: &State) -> ChannelDef {
    ChannelDef { instrument: InstrumentKind::MidiOut, plugin_state: CowVector::from_vec(midiout::write(s)), ..Default::default() }
}

// midi_out_state_round_trips_and_reads_old_layouts
#[test]
fn state_round_trips_and_reads_old_layouts() {
    let mut s = State::new();
    s.channel = 3;
    s.bank_msb = 2;
    s.bank_lsb = -1;
    s.page = 1;
    s.port = 7;
    s.send_pan_vol_pitch = false;
    s.map_note_colour = true;
    s.program = 42;
    s.values[10] = 99;
    let mut c = cc(74, 0, 127);
    c.name = "Cutoff".into();
    c.short_name = "Cut".into();
    s.controls[10] = c;
    let mut c = cc(300, 0, 16383);
    c.r#type = Type::Nrpn;
    c.active = false; // (FL: bit 31 of the number)
    c.channel = 9;
    s.controls[11] = c;
    s.page_names[1] = "Filter".into();
    s.reset_flags = RESET_PAN | RESET_CUT_NOTES;

    let bytes = midiout::write(&s);
    let back = midiout::parse(&bytes).unwrap();
    assert_eq!(back, s);
    // FL's writer: version 7, the header, 73 values, only the non-default controls, the page names, inverted options
    let version = i32::from_le_bytes(bytes[0..4].try_into().unwrap());
    assert_eq!((version, bytes[28], bytes[29]), (7, 0, 1));
    let records = 30 + 73 * 4;
    assert_eq!(bytes[records], 10);
    let number_at = records + 1 + 24 + 7 + 4 + 1; // the second record's number
    let number = i32::from_le_bytes(bytes[number_at..number_at + 4].try_into().unwrap());
    assert_eq!(bytes[records + 1 + 24 + 7 + 4], 11);
    assert_eq!(number as u32, 300u32 | 0x8000_0000);

    // version 1 (20 header bytes, 16-byte records, no option bytes, no reset word): FL's "Default.fst"
    let mut v1: Vec<u8> = Vec::new();
    let i32w = |v: i32, v1: &mut Vec<u8>| v1.extend_from_slice(&v.to_le_bytes());
    for v in [1, 9, -1, -1, -1, 0] {
        i32w(v, &mut v1);
    }
    i32w(0, &mut v1); // program
    for k in 0..72 {
        i32w(if k == 0 { 64 } else { 0 }, &mut v1);
    }
    v1.push(0); // control index
    for v in [1, 0, 0, 127] {
        i32w(v, &mut v1);
    }
    v1.push(3);
    v1.extend_from_slice(b"Mod");
    v1.push(1);
    v1.push(b'M');
    v1.push(0xff);
    let old = midiout::parse(&v1).unwrap();
    assert_eq!((old.channel, old.port, old.send_pan_vol_pitch, old.map_note_colour), (9, 0, true, false));
    assert_eq!(old.values[0], 64);
    assert!(old.controls[0].sends());
    assert_eq!(old.controls[0].number, 1);
    assert_eq!(old.controls[0].name, "Mod");
    assert_eq!(old.controls[0].note_off, 0);
    assert_eq!(old.controls[0].channel, -1);
    assert_eq!(old.page_names[0], "Page 1");
    assert_eq!(old.reset_flags, RESET_ALL);
    assert!(midiout::parse(&[1, 2, 3]).is_none());
    assert_eq!(midiout::state_of(&[]), State::new());
}

// midi_out_import_track_state_is_fls_miditrack_fst (the real FL file part needs FL's data folder)
#[test]
fn import_track_state_is_fls_miditrack_fst() {
    let s = midiout::import_track_state();
    assert_eq!((midiout::import_param_for_cc(1), midiout::import_param_for_cc(93), midiout::import_param_for_cc(64), midiout::import_param_for_cc(69)), (1, 6, 10, 15));
    assert_eq!((midiout::import_param_for_cc(7), midiout::import_param_for_cc(10), midiout::import_param_for_cc(74)), (-1, -1, -1));
    for cc in [1, 2, 4, 5, 91, 93, 64, 65, 66, 67, 68, 69] {
        let c = &s.controls[(midiout::import_param_for_cc(cc) - 1) as usize];
        assert_eq!(c.number, cc);
        assert!(!c.active);
        assert!(!c.name.is_empty());
    }
}

// midi_out_control_messages_are_fls
#[test]
fn control_messages_are_fls() {
    let mut s = State::new();
    s.channel = 2;
    let mut held = -1;
    s.controls[0] = cc(74, 0, 127);
    assert_eq!(messages(&s, 0, 100, &mut held), vec![pack(0xB2, 74, 100)]);
    assert_eq!(messages(&s, 0, 300, &mut held), vec![pack(0xB2, 74, 127)]); // clamped to the range
    s.controls[0].active = false;
    assert!(messages(&s, 0, 10, &mut held).is_empty());
    // 14-bit CC: MSB on the number, LSB on number + 32
    s.controls[1] = cc(1, 0, 16383);
    assert_eq!(messages(&s, 1, 8193, &mut held), vec![pack(0xB2, 1, 64), pack(0xB2, 33, 1)]);
    // RPN / NRPN with the channel override
    s.controls[2] = cc(0x0102, 0, 127);
    s.controls[2].r#type = Type::Rpn;
    s.controls[2].channel = 15;
    assert_eq!(messages(&s, 2, 5, &mut held), vec![pack(0xBF, 101, 2), pack(0xBF, 100, 2), pack(0xBF, 6, 5)]);
    s.controls[3] = cc(7, 0, 16383);
    s.controls[3].r#type = Type::Nrpn;
    assert_eq!(messages(&s, 3, 129, &mut held), vec![pack(0xB2, 99, 0), pack(0xB2, 98, 7), pack(0xB2, 6, 1), pack(0xB2, 38, 1)]);
    s.controls[4] = cc(0, 0, 127);
    s.controls[4].r#type = Type::Aftertouch;
    assert_eq!(messages(&s, 4, 33, &mut held), vec![pack(0xD2, 33, 0)]);
    // Note: the value is the key, the number the velocity; the note-off value only ends it
    s.controls[5] = cc(90, 0, 127);
    s.controls[5].r#type = Type::Note;
    s.controls[5].note_off = 0;
    held = -1;
    assert_eq!(messages(&s, 5, 60, &mut held), vec![pack(0x92, 60, 90)]);
    assert_eq!(held, 60);
    assert_eq!(messages(&s, 5, 62, &mut held), vec![pack(0x82, 60, 90), pack(0x92, 62, 90)]);
    assert_eq!(messages(&s, 5, 0, &mut held), vec![pack(0x82, 62, 90)]);
    assert_eq!(held, -1);
    assert_eq!(midiout::label(&s.controls[0]), "CC 74");
    assert_eq!(midiout::label(&s.controls[4]), "Aftertouch");
    assert!(midiout::label(&Control::default()).is_empty());
    assert_eq!(midiout::description(&s.controls[2]), "RPN 258 Chan #16");
}

// midi_out_reset_sends_fls_order
#[test]
fn reset_sends_fls_order() {
    let mut s = State::new();
    s.channel = 0;
    s.bank_msb = 1;
    s.bank_lsb = 2;
    s.program = 5;
    s.controls[0] = cc(74, 0, 127);
    s.values[0] = 20;
    s.controls[1] = cc(71, 0, 127);
    s.controls[1].active = false;
    let mut held = [-1; CONTROL_COUNT];
    let out = midiout::reset_messages(&s, 64, 100, 8192, &mut held);
    assert_eq!(
        out,
        vec![
            pack(0xB0, 101, 0),
            pack(0xB0, 100, 0),
            pack(0xB0, 6, 12),
            pack(0xB0, 0, 1),
            pack(0xB0, 32, 2),
            pack(0xB0, 10, 64),
            pack(0xB0, 7, 100),
            pack(0xE0, 0, 64),
            pack(0xC0, 4, 0),
            pack(0xB0, 74, 20),
        ]
    );
    // the options off: only the bank and the active controls
    s.reset_flags = 0;
    let out = midiout::reset_messages(&s, 64, 100, 8192, &mut held);
    assert_eq!(out, vec![pack(0xB0, 0, 1), pack(0xB0, 32, 2), pack(0xB0, 74, 20)]);
    assert_eq!(midiout::reset_all_controllers(&s), pack(0xB0, 121, 0));
    assert_eq!(midiout::pan_value(0.0), 64);
    assert_eq!(midiout::volume_value(0.78125), 100);
    assert_eq!(midiout::bend_value(0.0), 8192);
    assert_eq!(midiout::bend_value(1200.0), 16383);
}

#[test]
fn program_messages_send_the_patch() {
    let mut s = State::new();
    s.channel = 1;
    s.program = 10;
    assert_eq!(midiout::program_messages(&s), vec![pack(0xC1, 9, 0)]);
    s.program = 0;
    assert!(midiout::program_messages(&s).is_empty());
}

// the Song automation part of midi_out_instrument_sends_knobs_automation_and_reactivates
// (the Instrument itself belongs to the engine)
#[test]
fn song_target_value_activates_a_control() {
    let mut s = State::new();
    s.channel = 1;
    s.reset_flags = 0;
    s.controls[2] = cc(10, 0, 100);
    s.controls[2].active = false;
    let mut song = Song::default();
    song.channels.push(channel_with(&s));
    let t = AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: 0, slot: 0, param: 3 };
    assert_eq!(song.target_value(&t), 0.0);
    assert!(song.set_target_value(&t, 0.5));
    let after = midiout::state_of(song.channels[0].plugin_state.as_slice());
    assert_eq!(after.values[2], 50);
    assert!(after.controls[2].active);
    assert!((song.target_value(&t) - 0.5).abs() < 1e-6);
    assert_eq!(PROGRAM_PARAM, 0);
}

// midi_out_reads_every_fl_preset against a synthetic FL preset folder (48 .fst presets made
// with our own writer, every control type and edge field): FL's real folder is not needed.
// The parsed state must equal the intended state, not just round-trip through itself.
#[test]
fn midi_out_reads_every_fl_preset() {
    let dir = std::env::temp_dir().join(format!("lynx_midi_presets_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut expected_states: Vec<(String, State)> = Vec::new();
    for n in 0..48usize {
        let mut s = State::new();
        s.channel = (n % 16) as i32;
        s.bank_msb = if n % 3 == 0 { -1 } else { (n * 7 % 128) as i32 };
        s.bank_lsb = if n % 4 == 0 { -1 } else { (n * 11 % 128) as i32 };
        s.program = ((n * 37) % 129) as i32; // 0 and 128 both occur
        s.page = (n % 8) as i32;
        s.port = ((n * 53) % 256) as i32;
        s.send_pan_vol_pitch = n % 3 != 0;
        s.map_note_colour = n % 2 == 0;
        s.reset_flags = (n % 64) as i32;
        for k in 0..=(n % 6) {
            let idx = ((n * 3 + k * 17) % 72) as usize;
            let ty = [Type::Cc, Type::Rpn, Type::Nrpn, Type::Aftertouch, Type::Note][(n + k) % 5];
            let wide = matches!(ty, Type::Rpn | Type::Nrpn) && k % 2 == 0;
            let mut c = match ty {
                Type::Cc => cc(((n * 3 + k) % 128) as i32, 0, if wide { 16383 } else { 127 }),
                Type::Rpn | Type::Nrpn => cc(((n * 131 + k * 977) % 16384) as i32, 0, if wide { 16383 } else { 127 }),
                Type::Aftertouch => cc(0, 0, 127),
                Type::Note => cc((1 + (n * 7 + k) % 127) as i32, 0, 127),
            };
            c.r#type = ty;
            c.active = k % 2 == 0;
            if n % 5 == 0 {
                c.channel = ((n + k) % 16) as i32;
            }
            if ty == Type::Note {
                c.note_off = if k % 2 == 0 { 0 } else { 64 };
            }
            c.name = if n % 7 == 0 && k == 0 {
                "L".repeat(300) // >= 255 bytes: the 0xFF string-length form
            } else if n % 11 == 0 {
                format!("Café 🎛 {idx}")
            } else {
                format!("Control {idx}")
            };
            c.short_name = format!("C{idx}");
            s.controls[idx] = c;
            s.values[idx] = ((n * 5 + k * 31) % 128) as i32;
        }
        s.page_names[(n % 8) as usize] = format!("Página {}", n % 8 + 1);
        let file = dir.join(format!("preset{n:02}.fst"));
        std::fs::write(&file, midiout::write_fst(&s)).unwrap();
        expected_states.push((file.file_name().unwrap().to_str().unwrap().to_string(), s));
    }
    // a non-preset neighbour must be skipped, not misread
    std::fs::write(dir.join("notes.txt"), b"not a preset").unwrap();

    let mut seen: Vec<(String, State)> = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("fst") {
            continue;
        }
        let file = std::fs::read(&path).unwrap();
        let blob = midiout::state_from_fst(&file);
        assert!(!blob.is_empty(), "{}: no 0xD5 state in .fst", path.display());
        let s = midiout::parse(&blob).unwrap_or_else(|| panic!("{}: state did not parse", path.display()));
        seen.push((path.file_name().unwrap().to_str().unwrap().to_string(), s));
    }
    let _ = std::fs::remove_dir_all(&dir);
    seen.sort_by(|a, b| a.0.cmp(&b.0));
    expected_states.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(seen.len(), 48);
    assert!(seen.len() >= 40);
    assert_eq!(seen, expected_states);
    assert!(seen.iter().flat_map(|(_, s)| &s.controls).filter(|c| c.assigned() && !c.name.is_empty()).count() >= 100);
    assert!(seen.iter().any(|(_, s)| s.controls.iter().any(|c| c.name.len() >= 300)));
    assert!(seen.iter().any(|(_, s)| s.controls.iter().any(|c| c.r#type == Type::Note)));
    assert!(seen.iter().any(|(_, s)| s.controls.iter().any(|c| c.r#type == Type::Aftertouch)));
}
