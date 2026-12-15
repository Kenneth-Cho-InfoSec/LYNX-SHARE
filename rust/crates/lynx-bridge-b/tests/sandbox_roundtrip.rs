//! The parent proxy and the child audio thread together: `RemotePlugin::process_block` marshals a block
//! into the shared block, the child's `audio::process_block` (a fake `SandboxPlugin`) processes it, and the
//! proxy reads the result back. Each half is unit-tested in `lynx-bridge`; this is the whole loop.

use lynx_bridge::audio::{self, AudioBuffer, SandboxPlugin, TimedParam};
use lynx_bridge::editor::{EditorHost as _, EditorWidget, FakeEditorHost};
use lynx_bridge::message::Message;
use lynx_bridge::remote::{EditorCommand, RemoteEditorState, RemotePlugin, buses_for, hide_editor_message, show_editor_message};
use lynx_bridge::shared::{Midi, Param, ParamQueue, PositionInfo, SharedBlock};

fn opened() -> Message {
    let mut params = Message::new("params");
    params.append_child(
        Message::new("p").with("name", "Gain").with("label", "dB").with("default", 0.5).with("value", 0.75).with("steps", 0).with("id", "gain"),
    );
    params.append_child(Message::new("p").with("name", "Mode").with("steps", 2).with("discrete", true).with("id", "mode"));
    Message::new("opened")
        .with("ok", true)
        .with("ins", 2)
        .with("outs", 2)
        .with("midiIn", true)
        .with("midiOut", true)
        .with("editor", true)
        .with("tail", 1.5)
        .with("latency", 64)
        .with("pid", 123)
        .with("state", lynx_bridge::base64::encode(b"saved"))
        .with_child(params)
}

#[derive(Default)]
struct FakePlugin {
    gain: f32,
    latency: i32,
    params: Vec<(usize, f32)>,
    prepared: Vec<(f64, i32)>,
    offline: Option<bool>,
    resets: usize,
    timed: Vec<TimedParam>,
}

impl SandboxPlugin for FakePlugin {
    fn set_play_head(&mut self, _position: Option<&lynx_bridge::shared::PositionInfo>) {}
    fn set_non_realtime(&mut self, offline: bool) {
        self.offline = Some(offline);
    }
    fn prepare(&mut self, sample_rate: f64, block_size: i32) {
        self.prepared.push((sample_rate, block_size));
    }
    fn reset(&mut self) {
        self.resets += 1;
    }
    fn parameter_count(&self) -> usize {
        2
    }
    fn set_parameter(&mut self, index: usize, value: f32) {
        self.params.push((index, value));
    }
    fn process(&mut self, audio: &mut AudioBuffer<'_>, midi: &mut Vec<Midi>, timed: &[TimedParam]) {
        self.timed = timed.to_vec();
        for c in 0..audio.channels() {
            for sample in audio.channel_mut(c) {
                *sample *= self.gain;
            }
        }
        // the plugin's MIDI output after processBlock
        midi.clear();
        midi.push(Midi { offset: 999, size: 3, bytes: [0x90, 60, 100] });
    }
    fn latency_samples(&self) -> i32 {
        self.latency
    }
}

fn rows(data: &mut [Vec<f32>]) -> Vec<&mut [f32]> {
    data.iter_mut().map(|row| row.as_mut_slice()).collect()
}

#[test]
fn a_proxy_block_round_trips_through_the_child_audio_thread() {
    let remote = RemotePlugin::new(&opened(), false, "group");
    let mut shared = Box::new(SharedBlock::new());
    let mut data = vec![vec![0.5f32; 4], vec![-0.25f32; 4]];
    let mut audio = AudioBuffer::from_rows(rows(&mut data), 4);
    let mut midi = vec![Midi { offset: 1, size: 3, bytes: [0x90, 60, 100] }];
    let timed = [TimedParam { index: 0, value: 0.125, offset: 2 }];
    let transport = PositionInfo { is_playing: true, bpm: Some(140.0), ..Default::default() };

    remote.set_parameter(0, 0.75);
    remote.set_non_realtime(true);
    remote.reset();

    let mut child = FakePlugin { gain: 2.0, latency: 96, ..Default::default() };
    let changed = ParamQueue::default();
    changed.push(1, 0.5);
    let ran = remote.process_block(&mut shared, &mut audio, &mut midi, &timed, Some(&transport), true, |shared, timeout| {
        assert_eq!(timeout, 30_000); // an export waits for the child
        assert_eq!(shared.mode, 2);
        assert_eq!(shared.reset_first, 1);
        assert_eq!(shared.param_count, 1);
        assert_eq!(shared.params[0], Param { index: 0, value: 0.75 });
        assert_eq!(shared.timed_count, 1);
        assert_eq!(shared.timed_offsets[0], 2);
        assert_eq!(shared.transport.flags & lynx_bridge::shared::Transport::HAS_BPM, lynx_bridge::shared::Transport::HAS_BPM);
        audio::process_block(shared, &mut child, 48_000.0, 4096, 2, &changed, false);
        true
    });
    assert!(ran);

    // the child saw the block
    assert_eq!(child.offline, Some(true));
    assert_eq!(child.prepared, [(48_000.0, 4096)]);
    assert_eq!(child.resets, 1);
    assert_eq!(child.params, [(0, 0.75)]);
    assert_eq!(child.timed.len(), 1);
    // the audio came back through the shared block, doubled
    assert_eq!(audio.channel(0), &[1.0, 1.0, 1.0, 1.0]);
    assert_eq!(audio.channel(1), &[-0.5, -0.5, -0.5, -0.5]);
    // the plugin's MIDI output replaced the parent's buffer, its offset clamped
    assert_eq!(midi, [Midi { offset: 3, size: 3, bytes: [0x90, 60, 100] }]);
    // the parameter output reached the proxy, and so did the latency
    assert_eq!(remote.parameter(1).unwrap().value(), 0.5);
    assert_eq!(remote.latency(), 96);
}

#[test]
fn a_missed_block_clears_the_proxy_buffers() {
    let remote = RemotePlugin::new(&opened(), false, "");
    let mut shared = Box::new(SharedBlock::new());
    let mut data = vec![vec![9.0f32; 8], vec![9.0f32; 8]];
    let mut audio = AudioBuffer::from_rows(rows(&mut data), 8);
    let mut midi = vec![Midi { offset: 0, size: 3, bytes: [0x90, 60, 100] }];
    let ran = remote.process_block(&mut shared, &mut audio, &mut midi, &[], None, false, |_, timeout| {
        assert_eq!(timeout, 500); // real time: the half-second deadline
        false
    });
    assert!(!ran);
    assert_eq!(audio.channel(0), &[0.0; 8]);
    assert!(midi.is_empty());
}

#[test]
fn a_block_filters_bad_midi_and_out_of_range_timed_changes() {
    let remote = RemotePlugin::new(&opened(), false, "");
    let mut shared = Box::new(SharedBlock::new());
    let mut data = vec![vec![1.0f32; 4], vec![2.0f32; 4], vec![3.0f32; 4]];
    let mut audio = AudioBuffer::from_rows(rows(&mut data), 4);
    let mut midi = vec![
        Midi { offset: 0, size: 0, bytes: [0x90, 60, 100] }, // no status byte: dropped
        Midi { offset: 0, size: 4, bytes: [0x90, 60, 100] }, // too long: dropped
        Midi { offset: 9, size: 2, bytes: [0xB0, 7, 100] },
    ];
    let timed = [
        TimedParam { index: 0, value: 0.125, offset: -1 }, // before the block: dropped
        TimedParam { index: 0, value: 0.25, offset: 1 },
        TimedParam { index: 0, value: 0.5, offset: 4 }, // past the last frame: dropped
    ];
    let mut child = FakePlugin { gain: 1.0, ..Default::default() };
    let ran = remote.process_block(&mut shared, &mut audio, &mut midi, &timed, None, false, |shared, _| {
        assert_eq!(shared.midi_count, 1);
        assert_eq!(shared.timed_count, 1);
        assert_eq!(shared.timed_offsets[0], 1);
        assert_eq!(shared.timed[0].value, 0.25);
        audio::process_block(shared, &mut child, 48_000.0, 4096, 2, &ParamQueue::default(), false);
        true
    });
    assert!(ran);
    // the proxy copies back every channel it sent: the child slot processed two, so the third
    // keeps what the parent put there (the C++ only zeroes a channel past shared->channels)
    assert_eq!(audio.channel(2), &[3.0; 4]);
    // an in-range timed change updates the parameter the parent shows
    assert_eq!(remote.parameter(0).unwrap().value(), 0.25);
}

#[test]
fn the_state_handoff_keeps_the_last_state_across_a_timeout() {
    let remote = RemotePlugin::new(&opened(), false, "");
    let mut asked: Vec<(String, Option<String>, std::time::Duration)> = Vec::new();
    remote.set_state(b"first", |message, timeout| {
        asked.push((message.kind.clone(), message.get_str("state").map(str::to_owned), timeout));
        Some(Message::new("ok"))
    });
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, "setState");
    assert_eq!(asked[0].1.as_deref(), Some(lynx_bridge::base64::encode(b"first").as_str()));
    assert_eq!(asked[0].2, std::time::Duration::from_millis(10_000));

    // a timed-out getState keeps the last state (the C++ keeps lastState)
    assert_eq!(remote.get_state(|message, timeout| {
        asked.push((message.kind.clone(), None, timeout));
        None
    }), b"first");
    // a reply without a state property also keeps it
    assert_eq!(remote.get_state(|_, _| Some(Message::new("state"))), b"first");
    // a valid reply replaces it, and is decoded from base64
    assert_eq!(remote.get_state(|_, _| Some(Message::new("state").with("state", lynx_bridge::base64::encode(b"second")))), b"second");
    assert_eq!(asked[1].0, "getState");
}

#[test]
fn the_editor_state_machine_follows_the_stand_in() {
    let mut editor = RemoteEditorState::default();
    assert_eq!(editor.follow(true, false, 42), Some(EditorCommand::Show { owner: 42 }));
    assert_eq!(editor.follow(true, false, 42), None);
    assert_eq!(editor.follow(true, true, 42), Some(EditorCommand::Hide)); // a LYNX dialog covers it
    assert_eq!(editor.follow(true, false, 42), Some(EditorCommand::Show { owner: 42 }));
    assert_eq!(editor.follow(false, false, 42), Some(EditorCommand::Hide)); // the stand-in left the screen
    assert!(!editor.shown());
}

#[test]
fn the_editor_show_hide_round_trip_applies_the_flags_and_hides_on_close() {
    // the messages the proxy sends carry the wrapper's GUI flags
    let show = show_editor_message(77, false, true);
    assert_eq!(show.kind, "showEditor");
    assert_eq!(show.get_int("owner"), Some(77));
    assert_eq!(show.get_bool("dpiAware"), Some(false));
    assert_eq!(show.get_bool("scaleDims"), Some(true));
    assert_eq!(hide_editor_message().kind, "hideEditor");

    // the widget's window behind the fake platform host
    let mut host = FakeEditorHost::working();
    let mut widget = EditorWidget::default();
    assert!(widget.show(&mut host, "Synth", (400, 300), 77, false, true));
    assert!(widget.created && widget.visible);
    assert_eq!(widget.owner, Some(77));
    assert!(!widget.dpi_aware && widget.scale_dimensions);
    assert!(host.window_visible());
    assert_eq!(host.window_title(), "Synth");
    assert_eq!(host.window_size(), (400, 300));

    // hideEditor hides it; the window is kept for the next show
    widget.hide(&mut host);
    assert!(!widget.visible && !host.window_visible());
    assert!(widget.created);
    assert!(widget.show(&mut host, "Synth", (400, 300), 77, true, false));
    assert!(widget.dpi_aware && !widget.scale_dimensions);

    // the window's close button only hides it, as SandboxWindow::closeButtonPressed
    widget.close_button_pressed(&mut host);
    assert!(!widget.visible && !host.window_visible());
    assert!(widget.created);

    // the plugin going destroys it
    widget.close(&mut host);
    assert!(!widget.created);
}

#[test]
fn the_proxy_layout_and_parameter_surface_follow_the_child() {
    let remote = RemotePlugin::new(&opened(), true, "32|g");
    assert!(remote.bits32);
    assert_eq!(remote.pid, 123);
    assert_eq!(remote.group, "32|g");
    assert!(remote.midi_in && remote.midi_out && remote.editor);
    assert_eq!(remote.tail, 1.5);
    let gain = remote.parameter(0).unwrap();
    assert_eq!(gain.id(), "gain");
    assert_eq!(gain.text(0.25), "0.250");
    assert_eq!(gain.value_for_text(" 2.5 "), 1.0); // clamped
    assert_eq!(gain.value_for_text("nope"), 0.0);
    assert_eq!(remote.parameter(1).unwrap().num_steps(), 2);
    assert!(remote.parameter(1).unwrap().is_discrete());
    assert_eq!(buses_for(2, 2).inputs[0].channels.name(), "stereo");
}
