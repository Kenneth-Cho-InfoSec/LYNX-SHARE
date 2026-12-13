//! The child's audio thread and one block's processing: the portable parts of `SandboxSlot::run` / `process`
//! in `engine/SandboxWorker.cpp`.
//!
//! The parent writes audio, MIDI, parameters and the transport into the shared block and signals `request`;
//! this side applies them to the plugin, runs `processBlock`, writes the plugin's MIDI / parameter output
//! back and signals `response`. The plugin is behind [`SandboxPlugin`]; the real plugin host (JUCE) is the
//! adapter.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::channel::Doorbells;
use crate::shared::{MAX_CHANNELS, MAX_MIDI, MAX_PARAMS, MAX_TIMED, Midi, Param, ParamQueue, PositionInfo, SharedBlock, read_transport};

/// A parameter change inside the block, at its sample offset (`engine/TimedParameters.h`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedParam {
    pub index: i32,
    pub value: f32,
    pub offset: i32,
}

/// The plugin the child hosts, as the audio thread sees it (`juce::AudioPluginInstance`).
pub trait SandboxPlugin {
    fn set_non_realtime(&mut self, offline: bool);
    fn prepare(&mut self, sample_rate: f64, block_size: i32);
    fn reset(&mut self);
    fn parameter_count(&self) -> usize;
    fn set_parameter(&mut self, index: usize, value: f32);
    /// Processes one block: `midi` holds the input events and the plugin's output afterwards (a JUCE
    /// `MidiBuffer`), `timed` this block's sample-accurate changes.
    fn process(&mut self, audio: &mut AudioBuffer<'_>, midi: &mut Vec<Midi>, timed: &[TimedParam]);
    fn latency_samples(&self) -> i32;
    /// The play head for this block: the parent's transport from the shared block (`getPosition`), set
    /// before every `processBlock` so a tempo-synced plugin sees it.
    fn set_play_head(&mut self, position: Option<&PositionInfo>);
}

/// Non-owning per-channel views of the shared block's audio.
pub struct AudioBuffer<'a> {
    frames: usize,
    data: Vec<&'a mut [f32]>,
}

impl<'a> AudioBuffer<'a> {
    /// Views over caller-owned channel slices (the shared block's rows, or a test's buffers).
    pub fn from_rows(data: Vec<&'a mut [f32]>, frames: usize) -> Self {
        Self { frames, data }
    }

    pub fn channels(&self) -> usize {
        self.data.len()
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn channel(&self, index: usize) -> &[f32] {
        self.data[index]
    }

    pub fn channel_mut(&mut self, index: usize) -> &mut [f32] {
        self.data[index]
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut [f32]> {
        self.data.get_mut(index).map(|row| &mut **row)
    }

    pub fn clear(&mut self) {
        for row in &mut self.data {
            row.fill(0.0);
        }
    }
}

/// One block of the child's `process()`: parameters, MIDI and audio in, the plugin, then its MIDI and
/// parameter output and its latency back.
pub fn process_block(
    shared: &mut SharedBlock,
    plugin: &mut dyn SandboxPlugin,
    sample_rate: f64,
    block_size: i32,
    channels: usize,
    changed: &ParamQueue,
    hang: bool,
) {
    if hang {
        std::thread::sleep(Duration::from_millis(3000)); // only in the timeout test
    }
    if shared.mode == 1 || shared.mode == 2 {
        plugin.set_non_realtime(shared.mode == 2);
        plugin.prepare(sample_rate, block_size); // (a VST3 takes the process mode when it is set up)
    }
    if shared.reset_first != 0 {
        plugin.reset();
    }
    let frames = shared.frames.clamp(0, block_size) as usize;

    let parameter_count = plugin.parameter_count();
    for i in 0..shared.param_count.clamp(0, MAX_PARAMS as i32) as usize {
        let Param { index, value } = shared.params[i];
        if index >= 0 && (index as usize) < parameter_count {
            plugin.set_parameter(index as usize, value);
        }
    }

    let mut midi = Vec::new();
    for i in 0..shared.midi_count.clamp(0, MAX_MIDI as i32) as usize {
        let event = shared.midi[i];
        if (1..=3).contains(&event.size) {
            midi.push(Midi {
                offset: event.offset.clamp(0, (frames as i32 - 1).max(0)),
                size: event.size,
                bytes: event.bytes,
            });
        }
    }

    let mut timed_params = [TimedParam { index: 0, value: 0.0, offset: 0 }; MAX_TIMED];
    let timed_count = shared.timed_count.clamp(0, MAX_TIMED as i32) as usize;
    for k in 0..timed_count {
        let param = shared.timed[k];
        timed_params[k] = TimedParam { index: param.index, value: param.value, offset: shared.timed_offsets[k] };
    }

    let input_channels = shared.channels.clamp(0, MAX_CHANNELS as i32) as usize;
    let channels = channels.min(MAX_CHANNELS);
    let mut rows: Vec<&mut [f32]> = Vec::with_capacity(channels);
    for (c, channel) in shared.audio[..channels].iter_mut().enumerate() {
        let row = &mut channel[..frames];
        if c >= input_channels {
            row.fill(0.0);
        }
        rows.push(row);
    }
    // the plugin's play head reads the shared transport, and a zero-frame block is not processed at all
    plugin.set_play_head(read_transport(&shared.transport).as_ref());
    if frames > 0 {
        let mut audio = AudioBuffer { frames, data: rows };
        plugin.process(&mut audio, &mut midi, &timed_params[..timed_count]);
    }

    let mut out_count = 0;
    for event in &midi {
        if (1..=3).contains(&event.size) && out_count < MAX_MIDI {
            shared.midi_out[out_count] = Midi {
                offset: event.offset.clamp(0, (frames as i32 - 1).max(0)),
                size: event.size,
                bytes: event.bytes,
            };
            out_count += 1;
        }
    }
    shared.midi_out_count = out_count as i32;
    shared.param_out_count = changed.drain(&mut shared.params_out) as i32;
    shared.latency = plugin.latency_samples();
}

/// The child's audio thread loop (`SandboxSlot::run`): wait for a block, process it, answer. Stops when
/// `stop` is set (and the wait times out). `apply_float_mode` is called before each block, as the C++ does.
pub fn run_audio_loop(
    doorbells: &dyn Doorbells,
    stop: &AtomicBool,
    wait_ms: i32,
    mut process: impl FnMut(),
) {
    while !stop.load(Ordering::Acquire) {
        if !doorbells.wait_request(wait_ms) {
            continue;
        }
        crate::entry::apply_float_mode();
        process();
        doorbells.signal_response();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::FakeDoorbells;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct FakePlugin {
        prepared: Vec<(f64, i32)>,
        offline: Option<bool>,
        resets: usize,
        params: Vec<(usize, f32)>,
        process_calls: usize,
        latency: i32,
        gain: f32,
        play_head: Option<PositionInfo>,
    }

    impl SandboxPlugin for FakePlugin {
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
            4
        }
        fn set_parameter(&mut self, index: usize, value: f32) {
            self.params.push((index, value));
        }
        fn process(&mut self, audio: &mut AudioBuffer<'_>, midi: &mut Vec<Midi>, timed: &[TimedParam]) {
            self.process_calls += 1;
            for c in 0..audio.channels() {
                for sample in audio.channel_mut(c) {
                    *sample = *sample * self.gain + timed.len() as f32;
                }
            }
            // the plugin's MIDI output replaces the input, as a MidiBuffer after processBlock
            midi.clear();
            midi.push(Midi { offset: 999, size: 3, bytes: [0x90, 60, 100] });
        }
        fn latency_samples(&self) -> i32 {
            self.latency
        }
        fn set_play_head(&mut self, position: Option<&PositionInfo>) {
            self.play_head = position.cloned();
        }
    }

    #[test]
    fn a_block_carries_parameters_midi_audio_and_output_back() {
        let mut shared = SharedBlock::new();
        shared.frames = 3;
        shared.channels = 2;
        shared.param_count = 2;
        shared.params[0] = Param { index: 1, value: 0.5 };
        shared.params[1] = Param { index: 9, value: 0.7 }; // out of range: ignored
        shared.midi_count = 2;
        shared.midi[0] = Midi { offset: 2, size: 3, bytes: [0x90, 60, 100] };
        shared.midi[1] = Midi { offset: 1, size: 0, bytes: [0; 3] }; // size 0: ignored
        shared.timed_count = 1;
        shared.timed[0] = Param { index: 2, value: 0.25 };
        shared.timed_offsets[0] = 1;
        shared.audio[0][..3].copy_from_slice(&[1.0, 2.0, 3.0]);
        shared.audio[1][..3].copy_from_slice(&[4.0, 5.0, 6.0]);
        shared.audio[2][..3].copy_from_slice(&[7.0, 7.0, 7.0]);
        let changed = ParamQueue::default();
        changed.push(1, 0.125);
        let mut plugin = FakePlugin { gain: 2.0, latency: 32, ..Default::default() };

        process_block(&mut shared, &mut plugin, 48000.0, 512, 3, &changed, false);

        assert_eq!(plugin.params, vec![(1, 0.5)]);
        assert_eq!(plugin.process_calls, 1);
        assert_eq!(plugin.prepared, vec![]); // mode 0: no re-prepare
        assert_eq!(&shared.audio[0][..3], &[3.0, 5.0, 7.0]); // *2 + one timed param
        assert_eq!(&shared.audio[1][..3], &[9.0, 11.0, 13.0]);
        // beyond shared.channels the block was zeroed before the plugin saw it (0 * 2 + one timed param)
        assert_eq!(&shared.audio[2][..3], &[1.0, 1.0, 1.0]);
        assert_eq!(shared.midi_out_count, 1);
        assert_eq!(shared.midi_out[0].offset, 2); // clamped to frames - 1
        assert_eq!(shared.midi_out[0].bytes, [0x90, 60, 100]);
        assert_eq!(shared.param_out_count, 1);
        assert_eq!(shared.params_out[0], Param { index: 1, value: 0.125 });
        assert_eq!(shared.latency, 32);
    }

    #[test]
    fn mode_and_reset_reach_the_plugin() {
        let mut shared = SharedBlock::new();
        shared.mode = 2;
        shared.reset_first = 1;
        shared.frames = 1;
        let changed = ParamQueue::default();
        let mut plugin = FakePlugin { gain: 1.0, ..Default::default() };
        process_block(&mut shared, &mut plugin, 96000.0, 256, 2, &changed, false);
        assert_eq!(plugin.offline, Some(true));
        assert_eq!(plugin.prepared, vec![(96000.0, 256)]);
        assert_eq!(plugin.resets, 1);
    }

    #[test]
    fn the_play_head_comes_from_the_shared_transport_and_zero_frames_skip_the_plugin() {
        let mut shared = SharedBlock::new();
        shared.frames = 0;
        shared.channels = 1;
        crate::shared::write_transport(&mut shared.transport, Some(&PositionInfo { bpm: Some(137.0), is_playing: true, ..Default::default() }));
        let changed = ParamQueue::default();
        let mut plugin = FakePlugin::default();
        process_block(&mut shared, &mut plugin, 48000.0, 512, 1, &changed, false);
        assert_eq!(plugin.process_calls, 0); // frames == 0: processBlock is not called
        assert_eq!(shared.midi_out_count, 0);
        assert_eq!(plugin.play_head.as_ref().and_then(|p| p.bpm), Some(137.0));
        assert!(plugin.play_head.as_ref().unwrap().is_playing);
    }

    #[test]
    fn frames_are_clamped_to_the_block_size() {
        let mut shared = SharedBlock::new();
        shared.frames = 99;
        shared.channels = 1;
        let changed = ParamQueue::default();
        let mut plugin = FakePlugin { gain: 1.0, ..Default::default() };
        process_block(&mut shared, &mut plugin, 44100.0, 4, 1, &changed, false);
        assert_eq!(plugin.process_calls, 1);
        assert_eq!(shared.midi_out_count, 1);
    }

    #[test]
    fn the_audio_loop_answers_each_request_until_stopped() {
        let doorbells = Arc::new(FakeDoorbells::default());
        let stop = Arc::new(AtomicBool::new(false));
        let blocks = Arc::new(AtomicUsize::new(0));
        doorbells.signal_request();
        let (door, halt, count) = (Arc::clone(&doorbells), Arc::clone(&stop), Arc::clone(&blocks));
        let thread = std::thread::spawn(move || {
            run_audio_loop(&*door, &halt, 1, || {
                count.fetch_add(1, Ordering::AcqRel);
            })
        });
        // wait until the one request was processed, then stop
        while blocks.load(Ordering::Acquire) == 0 {
            std::thread::yield_now();
        }
        stop.store(true, Ordering::Release);
        thread.join().unwrap();
        assert_eq!(blocks.load(Ordering::Acquire), 1);
    }
}
