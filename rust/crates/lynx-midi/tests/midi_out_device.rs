//! Exhaustive MidiOut device tests (`midi_out::MidiOutInstrument`): every control type,
//! program/pan/volume/bend routing, reset/transport sequences, queue splitting and overflow,
//! hardware note / colour / source routing, plus deterministic stress properties.

use std::collections::HashMap;

use lynx_core::cowvector::CowVector;
use lynx_core::midiout::{
    self, Control, Message, State, Type, CONTROL_COUNT, PROGRAM_PARAM, RESET_ALL, RESET_CUT_NOTES,
    RESET_PROGRAM,
};
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_instruments::{HardwareMidi, Instrument};
use lynx_midi::midi_out::{make_instrument, MidiOutInstrument};

fn pack(status: i32, d1: i32, d2: i32) -> Message {
    midiout::pack(status, d1, d2)
}

fn ctrl(number: i32, ty: Type, min: i32, max: i32) -> Control {
    Control { number, active: true, r#type: ty, min, max, ..Default::default() }
}

fn channel_with(s: &State, pan: f32, volume: f32) -> ChannelDef {
    ChannelDef {
        instrument: InstrumentKind::MidiOut,
        plugin_state: CowVector::from_vec(midiout::write(s)),
        pan,
        volume,
        ..Default::default()
    }
}

fn configured(s: &State) -> MidiOutInstrument {
    let mut inst = make_instrument();
    inst.configure(&channel_with(s, 0.0, 0.78), 48000.0);
    inst
}

fn drain_msgs(inst: &mut MidiOutInstrument, chunk: usize) -> Vec<Message> {
    let mut out = Vec::new();
    for _ in 0..100_000 {
        let mut buf = vec![0u32; chunk.max(1)];
        let n = inst.take_midi_messages(&mut buf, chunk.max(1));
        out.extend_from_slice(&buf[..n]);
        if n == 0 {
            return out;
        }
    }
    panic!("midi messages never drained");
}

fn drain_hw(inst: &mut MidiOutInstrument, chunk: usize) -> Vec<HardwareMidi> {
    let mut out = Vec::new();
    for _ in 0..100_000 {
        let mut buf = vec![HardwareMidi::default(); chunk.max(1)];
        let n = inst.take_hardware_midi(&mut buf, chunk.max(1));
        out.extend_from_slice(&buf[..n]);
        if n == 0 {
            return out;
        }
    }
    panic!("hardware midi never drained");
}

fn statuses(msgs: &[HardwareMidi]) -> Vec<[u8; 3]> {
    msgs.iter().map(|m| m.bytes).collect()
}

fn approx(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

// ---------------------------------------------------------------- control types

#[test]
fn every_control_type_sends_on_its_channel() {
    // (type, number, min, max, channel override, value, expected after the initial drain)
    let cases: Vec<(Type, i32, i32, i32, i32, i32, Vec<Message>)> = vec![
        (Type::Cc, 74, 0, 127, -1, 100, vec![pack(0xB2, 74, 100)]),
        (Type::Cc, 74, 0, 127, 15, 100, vec![pack(0xBF, 74, 100)]),
        (Type::Cc, 1, 0, 16383, -1, 8193, vec![pack(0xB2, 1, 64), pack(0xB2, 33, 1)]),
        (Type::Cc, 1, 0, 16383, -1, 16383, vec![pack(0xB2, 1, 127), pack(0xB2, 33, 127)]),
        (Type::Rpn, 258, 0, 127, 15, 5, vec![pack(0xBF, 101, 2), pack(0xBF, 100, 2), pack(0xBF, 6, 5)]),
        (Type::Rpn, 258, 0, 16383, -1, 8193, vec![pack(0xB2, 101, 2), pack(0xB2, 100, 2), pack(0xB2, 6, 64), pack(0xB2, 38, 1)]),
        (Type::Nrpn, 7, 0, 127, -1, 5, vec![pack(0xB2, 99, 0), pack(0xB2, 98, 7), pack(0xB2, 6, 5)]),
        (Type::Nrpn, 7, 0, 16383, -1, 129, vec![pack(0xB2, 99, 0), pack(0xB2, 98, 7), pack(0xB2, 6, 1), pack(0xB2, 38, 1)]),
        (Type::Aftertouch, 0, 0, 127, 9, 33, vec![pack(0xD9, 33, 0)]),
        (Type::Cc, 74, 10, 20, -1, 15, vec![pack(0xB2, 74, 15)]),
    ];
    for (ty, number, min, max, ch_override, value, expected) in cases {
        let mut s = State::new();
        s.channel = 2;
        s.reset_flags = 0;
        let mut c = ctrl(number, ty, min, max);
        c.channel = ch_override;
        s.controls[0] = c;
        let mut inst = configured(&s);
        let _ = drain_msgs(&mut inst, 64); // the setup reset
        inst.set_parameter(1, midiout::normal_from_value(&s.controls[0], value));
        assert_eq!(drain_msgs(&mut inst, 64), expected, "{ty:?} #{number} val {value}");
        // the same automation again is not resent
        inst.set_parameter(1, midiout::normal_from_value(&s.controls[0], value));
        assert!(drain_msgs(&mut inst, 64).is_empty(), "{ty:?} resent");
    }

    // a narrow range's ends, and normal values outside 0..1 clamp onto them
    let mut s = State::new();
    s.channel = 2;
    s.reset_flags = 0;
    s.controls[0] = ctrl(74, Type::Cc, 10, 20);
    let mut inst = configured(&s);
    let _ = drain_msgs(&mut inst, 64);
    inst.set_parameter(1, 1.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB2, 74, 20)]);
    inst.set_parameter(1, 2.0); // clamps to the same 20: no resend
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_parameter(1, -1.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB2, 74, 10)]);
    approx(inst.parameter_value(1), 0.0);

    // an inactive assigned control sends nothing until automation switches it on (FL)
    let mut s = State::new();
    s.channel = 2;
    s.reset_flags = 0;
    let mut c = ctrl(74, Type::Cc, 0, 127);
    c.active = false;
    s.controls[0] = c;
    let mut inst = configured(&s);
    assert!(drain_msgs(&mut inst, 64).iter().all(|m| m >> 8 & 0x7f != 74));
    inst.set_parameter(1, 1.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB2, 74, 127)]);

    // an unassigned control never sends, whatever the automation does
    let mut s = State::new();
    s.channel = 2;
    s.reset_flags = 0;
    let mut inst = configured(&s);
    let _ = drain_msgs(&mut inst, 64);
    inst.set_parameter(1, 1.0);
    assert!(drain_msgs(&mut inst, 64).is_empty());
}

#[test]
fn note_type_control_holds_retriggers_and_cuts() {
    let mut s = State::new();
    s.channel = 2;
    s.reset_flags = RESET_CUT_NOTES;
    let mut c = ctrl(90, Type::Note, 0, 127); // number = velocity, value = key
    c.note_off = 0;
    s.controls[0] = c;
    s.controls[1] = ctrl(74, Type::Cc, 0, 127);
    s.values[1] = 5;
    let mut inst = configured(&s);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB2, 74, 5)]); // value 0 == note-off: no note

    let key = |k: i32| k as f32 / 127.0;
    inst.set_parameter(1, key(60));
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0x92, 60, 90)]);
    inst.set_parameter(1, key(60)); // dedup
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_parameter(1, key(62)); // the held note ends first, then the new one
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0x82, 60, 90), pack(0x92, 62, 90)]);
    inst.set_parameter(1, key(0)); // the note-off value only ends it
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0x82, 62, 90)]);

    // cut notes on stop (RESET_CUT_NOTES): the held note is ended with its velocity
    inst.set_parameter(1, key(60));
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0x92, 60, 90)]);
    inst.transport_stopped();
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0x82, 60, 90)]);
    inst.transport_stopped(); // nothing held any more
    assert!(drain_msgs(&mut inst, 64).is_empty());

    // without the option the stop sends no cut and the note stays held
    inst.set_parameter(1, key(0));
    let _ = drain_msgs(&mut inst, 64);
    inst.set_parameter(1, key(60));
    let _ = drain_msgs(&mut inst, 64);
    s.reset_flags = 0;
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.transport_stopped();
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_parameter(1, key(62));
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0x82, 60, 90), pack(0x92, 62, 90)]);

    // panic() cuts like a stop when the option is on
    s.reset_flags = RESET_CUT_NOTES;
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    let _ = drain_msgs(&mut inst, 64);
    inst.panic();
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0x82, 62, 90)]);
}

// ---------------------------------------------------------------- program / pan / volume / bend

#[test]
fn program_parameter_boundaries() {
    let mut s = State::new();
    s.channel = 1;
    s.program = 10;
    s.reset_flags = RESET_PROGRAM;
    let mut inst = configured(&s);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xC1, 9, 0)]);

    inst.set_parameter(PROGRAM_PARAM, midiout::normal_from_program(128));
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xC1, 127, 0)]);
    approx(inst.parameter_value(PROGRAM_PARAM), 1.0);
    inst.set_parameter(PROGRAM_PARAM, 1.0); // same patch: no resend
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_parameter(PROGRAM_PARAM, midiout::normal_from_program(1));
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xC1, 0, 0)]);
    inst.set_parameter(PROGRAM_PARAM, 0.0); // patch 0 sends nothing
    assert!(drain_msgs(&mut inst, 64).is_empty());
    approx(inst.parameter_value(PROGRAM_PARAM), 0.0);
    inst.set_parameter(PROGRAM_PARAM, 2.0); // clamped to 128
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xC1, 127, 0)]);
    inst.set_parameter(PROGRAM_PARAM, -3.0); // clamped to 0: nothing
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_parameter(PROGRAM_PARAM, midiout::normal_from_program(5));
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xC1, 4, 0)]);
    inst.set_parameter(PROGRAM_PARAM, f32::NAN); // rejected, state untouched
    assert!(drain_msgs(&mut inst, 64).is_empty());
    approx(inst.parameter_value(PROGRAM_PARAM), midiout::normal_from_program(5));

    // a program change through configure sends the new patch (option on)
    s.program = 20;
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xC1, 19, 0)]);

    // with the option off neither configure nor automation sends a program change
    let mut s = State::new();
    s.channel = 1;
    s.program = 10;
    s.reset_flags = 0;
    let mut inst = configured(&s);
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_parameter(PROGRAM_PARAM, midiout::normal_from_program(12));
    assert!(drain_msgs(&mut inst, 64).is_empty());
    approx(inst.parameter_value(PROGRAM_PARAM), midiout::normal_from_program(12));

    // invalid parameter indices are inert
    for k in [-2, -1, 73, 74, i32::MIN, i32::MAX] {
        approx(inst.parameter_value(k), -1.0);
        inst.set_parameter(k, 0.5);
    }
    assert!(drain_msgs(&mut inst, 64).is_empty());
}

#[test]
fn pan_volume_and_bend_send_live_and_in_reset() {
    let mut s = State::new();
    s.channel = 4;
    s.reset_flags = RESET_ALL;
    let mut inst = make_instrument();
    assert_eq!(inst.take_midi_messages(&mut [0u32; 8], 8), 0); // not configured yet
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    // first levels ride the setup reset (bend range 12, pan 64, volume 100), live bend has none yet
    assert_eq!(
        drain_msgs(&mut inst, 64),
        vec![pack(0xB4, 101, 0), pack(0xB4, 100, 0), pack(0xB4, 6, 12), pack(0xB4, 10, 64), pack(0xB4, 7, 100)]
    );

    inst.configure(&channel_with(&s, -1.0, 0.0), 48000.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB4, 10, 0), pack(0xB4, 7, 0)]);
    inst.configure(&channel_with(&s, 1.0, 1.0), 48000.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB4, 10, 127), pack(0xB4, 7, 127)]);
    inst.configure(&channel_with(&s, 1.0, 1.0), 48000.0); // unchanged
    assert!(drain_msgs(&mut inst, 64).is_empty());

    inst.set_live_pitch(0.0); // the first bend is consumed silently (the reset carries levels)
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_live_pitch(100.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xE4, 43, 69)]);
    inst.set_live_pitch(100.0);
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_live_pitch(-1200.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xE4, 0, 0)]);
    inst.set_live_pitch(1200.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xE4, 127, 127)]);
    inst.set_live_pitch(99999.0); // saturates to the same top: no resend, no overflow
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_live_pitch(-99999.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xE4, 0, 0)]);
    // non-finite pitches fall back to centre instead of overflowing
    inst.set_live_pitch(f32::INFINITY);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xE4, 0, 64)]);
    inst.set_live_pitch(f32::NAN);
    inst.set_live_pitch(1e30);
    inst.set_live_pitch(f32::NEG_INFINITY);
    assert!(drain_msgs(&mut inst, 64).is_empty());

    // "Send pan, volume and pitch" off: live changes are swallowed, a reset still sends them
    let mut s = State::new();
    s.channel = 4;
    s.reset_flags = RESET_ALL;
    s.send_pan_vol_pitch = false;
    let mut inst = configured(&s);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB4, 10, 64), pack(0xB4, 7, 100)]);
    inst.configure(&channel_with(&s, 1.0, 1.0), 48000.0);
    inst.set_live_pitch(0.0);
    inst.set_live_pitch(1200.0);
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.request_reset(false);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB4, 10, 127), pack(0xB4, 7, 127), pack(0xE4, 127, 127)]);
}

// ---------------------------------------------------------------- reset / configure

#[test]
fn reset_sequences_and_configure_rerouting() {
    let mut s = State::new();
    s.channel = 0;
    s.bank_msb = 1;
    s.bank_lsb = 2;
    s.program = 5;
    s.controls[0] = ctrl(74, Type::Cc, 0, 127);
    s.values[0] = 20;
    let mut c = ctrl(71, Type::Cc, 0, 127);
    c.active = false;
    s.controls[1] = c;
    let mut inst = configured(&s);
    // the first drain has no bend yet (none seen); after a silent first bend the reset gains it
    assert_eq!(
        drain_msgs(&mut inst, 64),
        vec![
            pack(0xB0, 101, 0), pack(0xB0, 100, 0), pack(0xB0, 6, 12),
            pack(0xB0, 0, 1), pack(0xB0, 32, 2),
            pack(0xB0, 10, 64), pack(0xB0, 7, 100),
            pack(0xC0, 4, 0), pack(0xB0, 74, 20),
        ]
    );
    inst.set_live_pitch(0.0);
    assert!(drain_msgs(&mut inst, 64).is_empty());
    let reset: Vec<Message> = vec![
        pack(0xB0, 101, 0), pack(0xB0, 100, 0), pack(0xB0, 6, 12),
        pack(0xB0, 0, 1), pack(0xB0, 32, 2),
        pack(0xB0, 10, 64), pack(0xB0, 7, 100), pack(0xE0, 0, 64),
        pack(0xC0, 4, 0), pack(0xB0, 74, 20),
    ];
    lynx_midi::midi_out::request_reset(&mut inst, true);
    let mut expect = vec![pack(0xB0, 121, 0)]; // Reset all controllers first
    expect.extend(&reset);
    assert_eq!(drain_msgs(&mut inst, 64), expect);
    inst.request_reset(false);
    assert_eq!(drain_msgs(&mut inst, 64), reset);
    inst.transport_started();
    assert_eq!(drain_msgs(&mut inst, 64), reset);
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0); // identical: nothing new
    assert!(drain_msgs(&mut inst, 64).is_empty());

    // configure alone reroutes later messages; a channel-only change sends nothing itself
    let mut s = State::new();
    s.channel = 1;
    s.reset_flags = 0;
    s.controls[0] = ctrl(74, Type::Cc, 0, 127);
    s.values[0] = 10;
    let mut inst = configured(&s);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB1, 74, 10)]);
    s.channel = 9;
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_parameter(1, 20.0 / 127.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB9, 74, 20)]);
    s.values[0] = 50; // the editor moved the knob in the song state
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB9, 74, 50)]);
    s.program = 7;
    s.reset_flags = RESET_PROGRAM;
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xC9, 6, 0)]);
    // deactivating in configure silences the knob until automation forces it back on
    s.controls[0].active = false;
    s.values[0] = 60;
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    assert!(drain_msgs(&mut inst, 64).is_empty());
    inst.set_parameter(1, 70.0 / 127.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB9, 74, 70)]);
    // an empty state replaces everything with the defaults and sends nothing
    inst.configure(&ChannelDef { instrument: InstrumentKind::MidiOut, ..Default::default() }, 48000.0);
    assert!(drain_msgs(&mut inst, 64).is_empty());
}

#[test]
fn take_midi_messages_splitting_preserves_order() {
    let mut s = State::new();
    s.channel = 5;
    s.reset_flags = 0;
    for i in 0..CONTROL_COUNT {
        s.controls[i] = ctrl((i % 128) as i32, Type::Cc, 0, 127);
        s.values[i] = i as i32;
    }
    let expected: Vec<Message> = (0..CONTROL_COUNT).map(|i| pack(0xB5, i as i32 % 128, i as i32)).collect();

    let mut whole = configured(&s);
    assert_eq!(drain_msgs(&mut whole, 1024), expected);

    let mut by_one = configured(&s);
    assert_eq!(drain_msgs(&mut by_one, 1), expected);

    // max = 0 takes nothing and loses nothing
    let mut zero = configured(&s);
    let mut buf = [0u32; 4];
    for _ in 0..3 {
        assert_eq!(zero.take_midi_messages(&mut buf, 0), 0);
    }
    assert_eq!(drain_msgs(&mut zero, 3), expected);

    // both bounds apply: the smaller of max and the output slice wins
    let mut partial = configured(&s);
    let mut small = [0u32; 5];
    assert_eq!(partial.take_midi_messages(&mut small, 100), 5);
    assert_eq!(&small, &expected[..5]);
    let mut three = [9u32; 100];
    assert_eq!(partial.take_midi_messages(&mut three, 3), 3);
    assert_eq!(&three[..3], &expected[5..8]);
    assert_eq!(drain_msgs(&mut partial, 64), expected[8..]);

    // leftovers stay ahead of messages generated later
    let mut pending = configured(&s);
    let mut five = [0u32; 5];
    assert_eq!(pending.take_midi_messages(&mut five, 5), 5);
    s.values[0] = 99;
    pending.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    let rest = drain_msgs(&mut pending, 64);
    let mut want = expected[5..].to_vec();
    want.push(pack(0xB5, 0, 99)); // control 0 again, after the queued remainder
    assert_eq!(rest, want);

    // wide RPN on every control: 72 * 4 messages, split one at a time
    let mut s = State::new();
    s.channel = 0;
    s.reset_flags = 0;
    for i in 0..CONTROL_COUNT {
        s.controls[i] = ctrl(i as i32, Type::Rpn, 0, 16383);
        s.values[i] = 1000 + i as i32;
    }
    let mut whole = configured(&s);
    let all = drain_msgs(&mut whole, 4096);
    assert_eq!(all.len(), CONTROL_COUNT * 4);
    assert_eq!(&all[..4], &[pack(0xB0, 101, 0), pack(0xB0, 100, 0), pack(0xB0, 6, 7), pack(0xB0, 38, 104)]);
    let mut by_one = configured(&s);
    assert_eq!(drain_msgs(&mut by_one, 1), all);
}

#[test]
fn extreme_control_ranges_do_not_overflow() {
    // a preset can carry any i32 min/max; converting must not panic
    let mut s = State::new();
    s.channel = 0;
    s.reset_flags = 0;
    s.controls[0] = ctrl(74, Type::Cc, i32::MIN, i32::MAX);
    s.controls[1] = ctrl(75, Type::Cc, i32::MIN, i32::MIN);
    let mut inst = configured(&s);
    let _ = drain_msgs(&mut inst, 64);
    inst.set_parameter(1, 1.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB0, 74, 127), pack(0xB0, 74 + 32, 127)]);
    approx(inst.parameter_value(1), 1.0);
    inst.set_parameter(1, 0.0);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB0, 74, 0)]);
    approx(inst.parameter_value(1), 0.0);
    inst.set_parameter(2, 0.7); // min == max: the value is stuck, readback is 0
    let _ = drain_msgs(&mut inst, 64);
    approx(inst.parameter_value(2), 0.0);
}

// ---------------------------------------------------------------- hardware notes

fn hw_instrument(s: &State) -> MidiOutInstrument {
    let mut inst = configured(s);
    inst.set_hardware_midi(true);
    inst
}

#[test]
fn hardware_velocity_mapping_and_invalid_keys() {
    let mut s = State::new();
    s.channel = 3;
    for (fl, vel, want) in [
        (false, 0.0f32, 1), (false, 0.5, 64), (false, 0.504, 64), (false, 1.0, 127),
        (false, 2.0, 127), (false, -1.0, 1), (false, f32::NAN, 1), (false, f32::INFINITY, 127),
        (true, 0.0, 1), (true, 0.5, 64), (true, 0.504, 65), (true, 1.0, 127), (true, f32::NAN, 1),
    ] {
        let mut inst = hw_instrument(&s);
        inst.set_fl_wrapper_velocity(fl);
        inst.note_on(60, vel);
        let out = drain_hw(&mut inst, 8);
        assert_eq!(statuses(&out), vec![[0x93, 60, want]], "fl={fl} vel={vel}");
        assert_eq!(out[0].size, 3);
    }
    // invalid keys produce nothing; the edges of the keyboard do
    let mut inst = hw_instrument(&s);
    for key in [-1, 128, 1000, i32::MIN, i32::MAX] {
        inst.note_on(key, 0.8);
        inst.note_off(key);
    }
    assert!(drain_hw(&mut inst, 8).is_empty());
    inst.note_on(0, 0.8);
    inst.note_on(127, 0.8);
    assert_eq!(statuses(&drain_hw(&mut inst, 8)), vec![[0x93, 0, 102], [0x93, 127, 102]]);
    inst.all_notes_off();
    assert_eq!(statuses(&drain_hw(&mut inst, 8)), vec![[0x83, 0, 0], [0x83, 127, 0]]);
}

#[test]
fn hardware_colour_routing_retrigger_and_disable() {
    // map_note_colour off: the next-note colour is ignored (and still consumed)
    let mut s = State::new();
    s.channel = 2;
    let mut inst = hw_instrument(&s);
    inst.set_next_note_colour(5);
    inst.note_on(60, 1.0);
    inst.note_on(61, 1.0);
    assert_eq!(statuses(&drain_hw(&mut inst, 8)), vec![[0x92, 60, 127], [0x92, 61, 127]]);
    // retriggering the same key/channel ends the old note first
    inst.note_on(60, 1.0);
    assert_eq!(statuses(&drain_hw(&mut inst, 8)), vec![[0x82, 60, 0], [0x92, 60, 127]]);

    // map_note_colour on: colour, masking, consumption rules
    s.map_note_colour = true;
    let mut inst = hw_instrument(&s);
    inst.set_next_note_colour(5);
    inst.note_on(60, 1.0); // colour 5
    inst.note_on(61, 1.0); // consumed: device channel 2
    inst.set_next_note_colour(20); // masked to 4
    inst.note_on(62, 1.0);
    inst.set_next_note_colour(-1); // clears
    inst.note_on(63, 1.0);
    inst.set_next_note_colour(3);
    inst.note_on(-1, 1.0); // invalid key still consumes the colour
    inst.note_on(64, 1.0);
    inst.set_next_note_colour(4);
    inst.note_off(60); // releases the colour-5 note and clears the pending colour
    inst.note_on(65, 1.0);
    assert_eq!(
        statuses(&drain_hw(&mut inst, 16)),
        vec![
            [0x95, 60, 127], [0x92, 61, 127], [0x94, 62, 127], [0x92, 63, 127],
            [0x92, 64, 127], [0x85, 60, 0], [0x92, 65, 127],
        ]
    );
    // the same key on two colours overlaps; one note-off ends both, channels ascending
    inst.set_next_note_colour(2);
    inst.note_on(66, 1.0);
    inst.set_next_note_colour(5);
    inst.note_on(66, 1.0);
    let _ = drain_hw(&mut inst, 16);
    inst.note_off(66);
    assert_eq!(statuses(&drain_hw(&mut inst, 16)), vec![[0x82, 66, 0], [0x85, 66, 0]]);

    // disabling hardware ends every held note; while disabled nothing is produced
    inst.note_on(60, 1.0);
    inst.note_on(61, 1.0);
    let _ = drain_hw(&mut inst, 16);
    inst.set_hardware_midi(false);
    assert_eq!(
        statuses(&drain_hw(&mut inst, 16)),
        vec![[0x82, 60, 0], [0x82, 61, 0], [0x82, 62, 0], [0x82, 63, 0], [0x82, 64, 0], [0x82, 65, 0]]
    );
    inst.note_on(62, 1.0);
    inst.midi_message(&[0xB2, 74, 10]);
    assert!(drain_hw(&mut inst, 16).is_empty());
    inst.set_hardware_midi(true);
    inst.note_on(62, 1.0);
    assert_eq!(statuses(&drain_hw(&mut inst, 16)), vec![[0x92, 62, 127]]);
    // transport stop and panic also end hardware notes
    inst.transport_stopped();
    assert_eq!(statuses(&drain_hw(&mut inst, 16)), vec![[0x82, 62, 0]]);
    inst.note_on(63, 1.0);
    let _ = drain_hw(&mut inst, 16);
    inst.panic();
    assert_eq!(statuses(&drain_hw(&mut inst, 16)), vec![[0x82, 63, 0]]);
}

#[test]
fn hardware_source_tags_and_sample_positions() {
    let mut s = State::new();
    s.channel = 0;
    let mut inst = hw_instrument(&s);
    inst.set_note_source(999); // clamped to a byte
    inst.begin_chunk(64);
    inst.note_on(60, 1.0);
    let (mut l, mut r) = ([0f32; 16], [0f32; 16]);
    inst.render(&mut l, &mut r, 16, 1.0, 1.0);
    inst.set_note_source(-5);
    inst.note_on(61, 1.0);
    inst.set_note_source(7);
    let mut one = [HardwareMidi::default()];
    assert_eq!(inst.take_hardware_midi(&mut one, 8), 1); // out slice bounds the take
    assert_eq!((one[0].sample, one[0].source), (0, 255));
    inst.note_on(62, 1.0); // taking reset the chunk position
    inst.begin_chunk(64);
    inst.render(&mut l, &mut r, 3, 1.0, 1.0);
    inst.note_on(63, 1.0);
    let out = drain_hw(&mut inst, 16);
    let got: Vec<(i32, u8, u8)> = out.iter().map(|m| (m.sample, m.source, m.bytes[1])).collect();
    assert_eq!(got, vec![(16, 0, 61), (0, 7, 62), (3, 7, 63)]);
}

#[test]
fn hardware_midi_message_routing_all_statuses() {
    let mut s = State::new();
    s.channel = 9;
    let mut inst = hw_instrument(&s);
    inst.set_note_source(7);
    for status in [0x80u8, 0x90, 0xA0, 0xB0, 0xC0, 0xD0, 0xE0, 0xF0] {
        inst.midi_message(&[status | 3, 0xE4, 0xE5]); // data masked to 7 bits, channel remapped
    }
    let out = drain_hw(&mut inst, 16);
    assert_eq!(statuses(&out), vec![[0xA9, 100, 101], [0xB9, 100, 101], [0xC9, 100, 0], [0xD9, 100, 0]]);
    assert_eq!(out.iter().map(|m| m.size).collect::<Vec<_>>(), vec![3, 3, 2, 2]);
    assert!(out.iter().all(|m| m.source == 7));

    // short and long inputs: truncated ones are dropped, extra bytes ignored
    inst.midi_message(&[]);
    inst.midi_message(&[0xB9]);
    inst.midi_message(&[0xC9, 41, 99, 100, 101]);
    inst.midi_message(&[0xB9, 74]);
    let out = drain_hw(&mut inst, 16);
    assert_eq!(statuses(&out), vec![[0xC9, 41, 0], [0xB9, 74, 0]]);

    // before configure the channel is 0; after configure it follows the state
    let mut inst = make_instrument();
    inst.set_hardware_midi(true);
    inst.midi_message(&[0xB7, 74, 10]);
    inst.note_on(60, 1.0);
    assert_eq!(statuses(&drain_hw(&mut inst, 8)), vec![[0xB0, 74, 10], [0x90, 60, 127]]);
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    inst.midi_message(&[0xB0, 74, 11]);
    assert_eq!(statuses(&drain_hw(&mut inst, 8)), vec![[0xB9, 74, 11]]);
}

#[test]
fn hardware_queue_overflow_drops_newest_and_recovers() {
    let mut s = State::new();
    s.channel = 0;
    let mut inst = hw_instrument(&s);
    for i in 0..600 {
        inst.midi_message(&[0xB0, (i % 128) as u8, ((i / 128) % 128) as u8]);
    }
    let out = drain_hw(&mut inst, 1024);
    assert_eq!(out.len(), 512); // the queue holds 512; the newest are dropped
    for (i, m) in out.iter().enumerate() {
        assert_eq!(m.bytes, [0xB0, (i % 128) as u8, ((i / 128) % 128) as u8], "index {i}");
    }
    inst.midi_message(&[0xB0, 1, 2]); // recovered after draining
    assert_eq!(statuses(&drain_hw(&mut inst, 8)), vec![[0xB0, 1, 2]]);

    // a note-off pushed into a full queue is lost, but its held flag is still cleared:
    // the next note-on of that key does not emit a spurious leading note-off
    inst.note_on(60, 1.0);
    for _ in 0..511 {
        inst.midi_message(&[0xB0, 7, 7]);
    }
    inst.note_off(60); // dropped (queue full)
    inst.note_on(60, 1.0); // dropped too, but re-marks the key held
    let out = drain_hw(&mut inst, 1024);
    assert_eq!(out.len(), 512);
    assert_eq!(out[0].bytes, [0x90, 60, 127]);
    assert!(out.iter().all(|m| m.bytes[0] != 0x80));
    inst.note_off(60); // pairs with the retained note-on
    assert_eq!(statuses(&drain_hw(&mut inst, 8)), vec![[0x80, 60, 0]]);

    // partial takes honour both bounds and keep FIFO order
    for v in [10u8, 20, 30] {
        inst.midi_message(&[0xB0, v, 0]);
    }
    let mut two = [HardwareMidi::default(); 2];
    assert_eq!(inst.take_hardware_midi(&mut two, 100), 2);
    assert_eq!(statuses(&two), vec![[0xB0, 10, 0], [0xB0, 20, 0]]);
    let mut wide = [HardwareMidi::default(); 8];
    assert_eq!(inst.take_hardware_midi(&mut wide, 0), 0);
    assert_eq!(inst.take_hardware_midi(&mut wide, 100), 1);
    assert_eq!(wide[0].bytes, [0xB0, 30, 0]);
}

// ---------------------------------------------------------------- stress

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % ((hi - lo) as u64)) as i64
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[(self.next() % xs.len() as u64) as usize]
    }
}

fn validate_packed(msgs: &[Message]) {
    for &m in msgs {
        let hi = (m & 0xF0) as u8;
        assert!((0x80..=0xE0).contains(&hi) && hi % 16 == 0, "bad status {m:#x}");
        assert_eq!(m >> 24, 0);
        assert!((m >> 8) & 0xFF <= 127 && (m >> 16) & 0xFF <= 127, "data byte set {m:#x}");
    }
}

/// Checks the wire invariants of one drained batch and folds note-ons/offs into `held`.
/// Returns false when the batch may have been truncated by the 512-deep queue.
fn validate_hw(msgs: &[HardwareMidi], held: &mut HashMap<(u8, u8), u32>) -> bool {
    for m in msgs {
        let hi = m.bytes[0] & 0xF0;
        assert!(matches!(hi, 0x80 | 0x90 | 0xA0 | 0xB0 | 0xC0 | 0xD0), "bad hw status {:#x}", m.bytes[0]);
        assert!(m.bytes[1] <= 127 && m.bytes[2] <= 127);
        assert_eq!(m.size, if hi == 0xC0 || hi == 0xD0 { 2 } else { 3 });
        match hi {
            0x90 => {
                let e = held.entry((m.bytes[0] & 15, m.bytes[1])).or_insert(0);
                assert_eq!(*e, 0, "note-on over a held note (ch {}, key {})", m.bytes[0] & 15, m.bytes[1]);
                assert!(m.bytes[2] >= 1, "note-on with velocity 0");
                *e = 1;
            }
            0x80 => {
                let e = held.entry((m.bytes[0] & 15, m.bytes[1])).or_insert(0);
                assert_eq!(*e, 1, "note-off without a note-on (ch {}, key {})", m.bytes[0] & 15, m.bytes[1]);
                *e = 0;
            }
            _ => {}
        }
    }
    msgs.len() < 512
}

#[test]
fn stress_random_device_operations_keep_wire_invariants() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    // a small pool of sane states to reconfigure between
    let mut pool: Vec<State> = Vec::new();
    for (ch, ty, num) in [(0, Type::Cc, 74), (3, Type::Nrpn, 7), (9, Type::Rpn, 300), (15, Type::Aftertouch, 0)] {
        let mut s = State::new();
        s.channel = ch;
        s.map_note_colour = ch % 2 == 0;
        s.reset_flags = RESET_ALL;
        s.controls[0] = ctrl(num, ty, 0, if matches!(ty, Type::Rpn | Type::Nrpn) { 16383 } else { 127 });
        s.controls[1] = ctrl(10, Type::Cc, 0, 127);
        pool.push(s);
    }
    let mut inst = make_instrument();
    inst.set_hardware_midi(true);
    let vels = [0.0f32, 0.25, 0.5, 0.504, 1.0, 2.0, -1.0, f32::NAN, f32::INFINITY];
    let mut held: HashMap<(u8, u8), u32> = HashMap::new();
    let mut poisoned = false;

    for _ in 0..4000 {
        match rng.range(0, 12) {
            0 => {
                if rng.range(0, 4) == 0 {
                    inst.set_next_note_colour(rng.range(-1, 20) as i32);
                }
                inst.note_on(rng.range(-2, 130) as i32, *rng.pick(&vels));
            }
            1 => inst.note_off(rng.range(-2, 130) as i32),
            2 => {
                let len = rng.range(0, 5) as usize;
                let bytes: Vec<u8> = (0..len).map(|_| (rng.next() & 0xFF) as u8).collect();
                inst.midi_message(&bytes);
            }
            3 => inst.set_parameter(rng.range(-2, 75) as i32, *rng.pick(&vels)),
            4 => inst.set_live_pitch(*rng.pick(&[-2400.0f32, -100.0, 0.0, 100.0, 2400.0, f32::NAN, f32::INFINITY, 1e30])),
            5 => {
                let s = rng.pick(&pool).clone();
                let pan = *rng.pick(&[-1.0f32, 0.0, 1.0, f32::NAN]);
                inst.configure(&channel_with(&s, pan, 0.78), 48000.0);
            }
            6 => match rng.range(0, 4) {
                0 => inst.transport_started(),
                1 => inst.transport_stopped(),
                2 => inst.panic(),
                _ => inst.request_reset(rng.range(0, 2) == 0),
            },
            7 => inst.all_notes_off(),
            8 => {
                let (mut l, mut r) = ([0f32; 64], [0f32; 64]);
                inst.render(&mut l, &mut r, rng.range(0, 65) as usize, 1.0, 1.0);
            }
            9 => inst.set_hardware_midi(rng.range(0, 3) != 0),
            10 => {
                inst.set_note_source(rng.range(-5, 300) as i32);
                inst.set_fl_wrapper_velocity(rng.range(0, 2) == 0);
            }
            _ => inst.set_next_note_colour(rng.range(-1, 20) as i32),
        }

        // drain a little of everything after every operation: format invariants always,
        // note pairing unless the 512-deep queue may have dropped a message
        let msgs = drain_msgs(&mut inst, rng.range(1, 10) as usize);
        validate_packed(&msgs);
        let mut drained = 0usize;
        loop {
            let batch = drain_hw(&mut inst, rng.range(1, 12) as usize);
            drained += batch.len();
            if poisoned {
                // skipped until the device is cycled below
            } else if !validate_hw(&batch, &mut held) {
                poisoned = true;
            }
            if batch.is_empty() {
                break;
            }
        }
        if drained >= 512 && !poisoned {
            poisoned = true; // the queue was full at some point: pairing is unknowable
        }
        if poisoned {
            inst.set_hardware_midi(false);
            let _ = drain_hw(&mut inst, 64);
            inst.set_hardware_midi(true);
            held.clear();
            poisoned = false;
        }
    }

    inst.all_notes_off();
    let rest = drain_hw(&mut inst, 64);
    assert!(validate_hw(&rest, &mut held) || held.is_empty());
    assert!(held.values().all(|&v| v == 0), "notes still held at the end: {held:?}");
}

#[test]
fn stress_random_states_round_trip_and_fuzzed_bytes_never_panic() {
    let mut rng = Rng(0xdead_beef_cafe_f00d);
    let alphabet: Vec<char> = "abzAZ09 -_é🎛".chars().collect();
    let rand_str = |rng: &mut Rng| -> String {
        let len = if rng.range(0, 12) == 0 { rng.range(255, 330) } else { rng.range(0, 24) } as usize;
        (0..len).map(|_| alphabet[(rng.next() % alphabet.len() as u64) as usize]).collect()
    };

    for _ in 0..300 {
        let mut s = State::new();
        s.channel = rng.range(-4, 20) as i32;
        s.reserved = rng.next() as i32;
        s.bank_msb = rng.range(-5, 200) as i32;
        s.bank_lsb = rng.range(-5, 200) as i32;
        s.page = rng.range(-3, 12) as i32;
        s.port = rng.range(-10, 300) as i32;
        s.send_pan_vol_pitch = rng.range(0, 2) == 0;
        s.map_note_colour = rng.range(0, 2) == 0;
        s.program = rng.range(-5, 135) as i32;
        s.reset_flags = rng.range(0, 64) as i32;
        s.values = std::array::from_fn(|_| rng.next() as i32);
        for c in s.controls.iter_mut() {
            if rng.range(0, 3) == 0 {
                continue;
            }
            let number = if rng.range(0, 8) == 0 { -1 } else { rng.range(0, 20000) as i32 };
            c.number = number;
            c.active = number >= 0 && rng.range(0, 2) == 0;
            c.r#type = [Type::Cc, Type::Rpn, Type::Nrpn, Type::Aftertouch, Type::Note][rng.range(0, 5) as usize];
            let (min, max) = *rng.pick(&[(0, 127), (0, 16383), (-100, 100), (50, 10), (-1000, 1000)]);
            c.min = min;
            c.max = max;
            c.channel = rng.range(-3, 20) as i32;
            c.note_off = rng.range(-5, 200) as i32;
            c.name = rand_str(&mut rng);
            c.short_name = rand_str(&mut rng);
            if number < 0 && c.name.is_empty() && c.short_name.is_empty() {
                c.name = "x".into(); // else the writer skips the record entirely
            }
        }
        for name in s.page_names.iter_mut() {
            *name = rand_str(&mut rng);
        }
        // the writer/reader pipeline normalises the clamped fields
        let mut expect = s.clone();
        expect.version = 7;
        expect.channel = expect.channel.clamp(0, 15);
        expect.port = expect.port.clamp(0, 255);
        expect.page = expect.page.clamp(0, 7);
        expect.program = expect.program.clamp(0, 128);
        expect.bank_msb = if expect.bank_msb < 0 { -1 } else { expect.bank_msb.min(127) };
        expect.bank_lsb = if expect.bank_lsb < 0 { -1 } else { expect.bank_lsb.min(127) };
        for c in expect.controls.iter_mut() {
            c.channel = if c.channel < 0 { -1 } else { c.channel.min(15) };
            if c.number < 0 {
                c.active = false;
            }
        }
        let blob = midiout::write(&s);
        assert_eq!(midiout::parse(&blob), Some(expect.clone()), "state blob round-trip");
        assert_eq!(midiout::parse(&midiout::state_from_fst(&midiout::write_fst(&s))), Some(expect));
    }

    // fuzz: truncations and byte flips of real blobs / .fst files, plus pure noise
    let mut base_state = State::new();
    base_state.channel = 6;
    base_state.controls[3] = ctrl(74, Type::Cc, 0, 127);
    base_state.controls[3].name = "Cutoff".into();
    let base_blob = midiout::write(&base_state);
    let base_fst = midiout::write_fst(&base_state);
    for _ in 0..2000 {
        let mut data: Vec<u8> = match rng.range(0, 3) {
            0 => base_blob.clone(),
            1 => base_fst.clone(),
            _ => (0..rng.range(0, 300)).map(|_| (rng.next() & 0xFF) as u8).collect(),
        };
        if rng.range(0, 2) == 0 {
            data.truncate(rng.range(0, data.len() as i64 + 1) as usize);
        }
        for _ in 0..rng.range(0, 9) {
            if !data.is_empty() {
                let i = (rng.next() % data.len() as u64) as usize;
                data[i] ^= (rng.next() & 0xFF) as u8;
            }
        }
        let from_fst = midiout::state_from_fst(&data);
        if let Some(parsed) = midiout::parse(&from_fst) {
            let mut expect = parsed.clone();
            expect.version = 7;
            assert_eq!(midiout::parse(&midiout::write(&parsed)), Some(expect));
        }
        if let Some(parsed) = midiout::parse(&data) {
            let mut expect = parsed.clone();
            expect.version = 7;
            assert_eq!(midiout::parse(&midiout::write(&parsed)), Some(expect));
        }
    }
}

#[test]
fn mapping_helpers_are_monotonic_and_round_trip() {
    for p in 0..=128 {
        assert_eq!(midiout::program_from_normal(midiout::normal_from_program(p)), p);
    }
    let mut prev = -1;
    for i in 0..=100 {
        let pan = -1.0 + i as f32 / 50.0;
        let v = midiout::pan_value(pan);
        assert!(v >= prev && (0..=127).contains(&v));
        prev = v;
    }
    assert_eq!((midiout::pan_value(-1.0), midiout::pan_value(1.0)), (0, 127));
    let mut prev = -1;
    for i in 0..=100u32 {
        let v = midiout::volume_value(i as f32 / 100.0);
        assert!(v >= prev && (0..=127).contains(&v));
        prev = v;
    }
    assert_eq!((midiout::volume_value(0.0), midiout::volume_value(1.0)), (0, 127));
    let mut prev = -1;
    for cents in (-1200..=1200).step_by(37) {
        let v = midiout::bend_value(cents as f32);
        assert!(v >= prev && (0..=16383).contains(&v));
        prev = v;
    }
    assert_eq!((midiout::bend_value(-1200.0), midiout::bend_value(1200.0)), (0, 16383));

    for (min, max) in [(0, 127), (0, 16383), (-50, 50), (10, 20)] {
        let c = ctrl(74, Type::Cc, min, max);
        assert_eq!(midiout::value_from_normal(&c, 0.0), min);
        assert_eq!(midiout::value_from_normal(&c, 1.0), max);
        for i in 0..=20 {
            let n = i as f32 / 20.0;
            let back = midiout::normal_from_value(&c, midiout::value_from_normal(&c, n));
            assert!((back - n).abs() <= 1.0 / (max - min) as f32 + 1e-6, "range {min}..{max} at {n}: {back}");
        }
    }
    let stuck = ctrl(74, Type::Cc, 42, 42);
    assert_eq!(midiout::value_from_normal(&stuck, 0.75), 42);
    assert_eq!(midiout::normal_from_value(&stuck, 42), 0.0);

    // the state-level helpers: bounds and names
    let mut s = State::new();
    s.controls[0] = ctrl(74, Type::Cc, 0, 127);
    s.values[0] = 64;
    s.controls[1] = ctrl(71, Type::Cc, 0, 127);
    s.controls[1].short_name = "Res".into();
    assert_eq!(midiout::param_name(&s, PROGRAM_PARAM), "Patch");
    assert_eq!(midiout::param_name(&s, 1), "CC 74");
    assert_eq!(midiout::param_name(&s, 2), "Res");
    assert_eq!(midiout::param_name(&s, 3), "Control 3");
    assert_eq!(midiout::param_name(&s, 73), "");
    approx(midiout::param_value(&s, 1), 64.0 / 127.0);
    assert_eq!(midiout::param_value(&s, 73), 0.0);
    assert!(midiout::set_param_value(&mut s, 2, 0.5)); // activates the control
    assert!(s.controls[1].active && s.values[1] == 64);
    assert!(!midiout::set_param_value(&mut s, 73, 0.5));
    assert!(!midiout::set_param_value(&mut s, -1, 0.5));
    assert!(midiout::set_param_value(&mut s, PROGRAM_PARAM, 0.5));
    assert_eq!(s.program, 64);
}

#[test]
fn editor_deactivation_clears_forced_control() {
    let mut s = State::new();
    s.channel = 0;
    s.reset_flags = 0;
    let mut c = ctrl(74, Type::Cc, 0, 127);
    c.active = false;
    s.controls[0] = c;
    let mut inst = configured(&s);
    let _ = drain_msgs(&mut inst, 64);

    // automation forces the inactive control on
    inst.set_parameter(1, 0.5);
    assert_eq!(drain_msgs(&mut inst, 64), vec![pack(0xB0, 74, 64)]);

    // editor enables then disables the control: forced flag clears and editor's off wins
    s.controls[0].active = true;
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    let _ = drain_msgs(&mut inst, 64);
    s.controls[0].active = false;
    s.values[0] = 90;
    inst.configure(&channel_with(&s, 0.0, 0.78), 48000.0);
    assert!(drain_msgs(&mut inst, 64).is_empty());
}
