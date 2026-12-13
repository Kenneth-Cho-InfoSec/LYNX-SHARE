//! The generic `AudioProcessorHost` adapter: the JUCE `AudioProcessor` layer of `src/plugin/ExportProcessor.cpp`
//! expressed over [`HostedProcessor`], with the host trait of [`crate::plugin_host`].
//!
//! It covers the parameter layout, prepare / release, process routing (audio, MIDI, side-chain), state save / load and
//! bus layouts. The fake host in the tests shows the contract; a JUCE host implements [`HostedProcessor`] on its
//! `AudioProcessor` wrapper.

use crate::export_processor::{buses_layout_supported, SideChain};
use crate::plugin_host::AudioProcessorHost;

/// One channel set of a bus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelSet {
    #[default]
    Disabled,
    Mono,
    Stereo,
}

impl ChannelSet {
    pub fn channels(self) -> usize {
        match self {
            ChannelSet::Disabled => 0,
            ChannelSet::Mono => 1,
            ChannelSet::Stereo => 2,
        }
    }
}

/// The host-facing bus layout: main in / out and the side-chain input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BusLayout {
    pub main_input: ChannelSet,
    pub main_output: ChannelSet,
    pub sidechain: SideChain,
}

impl BusLayout {
    pub fn supported(&self, instrument: bool) -> bool {
        buses_layout_supported(instrument, self.main_output == ChannelSet::Stereo, self.main_input == ChannelSet::Stereo, self.sidechain)
    }

    pub fn sidechain_channels(&self) -> usize {
        match self.sidechain {
            SideChain::Disabled => 0,
            SideChain::Mono => 1,
            SideChain::Stereo => 2,
        }
    }
}

/// One host parameter of the layout.
#[derive(Clone, Debug, PartialEq)]
pub struct ParameterInfo {
    pub id: String,
    pub name: String,
    /// > 0: whole steps over 0..1
    pub steps: i32,
    pub default: f32,
}

impl ParameterInfo {
    pub fn snapped(&self, v: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        if self.steps > 0 {
            (v * self.steps as f32).round() / self.steps as f32
        } else {
            v
        }
    }

    pub fn num_steps(&self) -> Option<i32> {
        (self.steps > 0).then_some(self.steps + 1)
    }
}

/// A block of audio: one sample slice per channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioBuffer {
    channels: Vec<Vec<f32>>,
}

impl AudioBuffer {
    pub fn new(channels: usize, frames: usize) -> Self {
        Self { channels: vec![vec![0.0; frames]; channels] }
    }

    pub fn from_channels(channels: Vec<Vec<f32>>) -> Self {
        Self { channels }
    }

    pub fn num_channels(&self) -> usize {
        self.channels.len()
    }

    pub fn num_frames(&self) -> usize {
        self.channels.first().map(Vec::len).unwrap_or(0)
    }

    pub fn channel(&self, i: usize) -> Option<&[f32]> {
        self.channels.get(i).map(Vec::as_slice)
    }

    pub fn channel_mut(&mut self, i: usize) -> Option<&mut [f32]> {
        self.channels.get_mut(i).map(Vec::as_mut_slice)
    }

    pub fn resize_channels(&mut self, channels: usize, frames: usize) {
        self.channels.resize(channels, Vec::new());
        for c in &mut self.channels {
            c.resize(frames, 0.0);
        }
    }

    pub fn clear(&mut self) {
        for c in &mut self.channels {
            c.fill(0.0);
        }
    }

    pub fn is_silent(&self) -> bool {
        self.channels.iter().all(|c| c.iter().all(|v| *v == 0.0))
    }
}

/// One MIDI message at a sample offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiEvent {
    pub sample_offset: usize,
    pub data: Vec<u8>,
}

/// A block's MIDI events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiBuffer {
    pub events: Vec<MidiEvent>,
}

impl MidiBuffer {
    pub fn push(&mut self, sample_offset: usize, data: impl Into<Vec<u8>>) {
        self.events.push(MidiEvent { sample_offset, data: data.into() });
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }
}

/// Everything one process call carries.
#[derive(Clone, Debug, Default)]
pub struct ProcessBuffers {
    pub audio: AudioBuffer,
    pub midi: MidiBuffer,
    /// the host's side-chain bus (its channels follow the bus layout)
    pub sidechain: AudioBuffer,
}

/// What a JUCE `AudioProcessor` provides to the adapter. The C++ wrapper's Song/engine work sits behind it.
pub trait HostedProcessor {
    fn name(&self) -> String;
    fn is_instrument(&self) -> bool;
    fn parameters(&self) -> Vec<ParameterInfo>;
    fn parameter_value(&self, id: &str) -> Option<f32>;
    fn set_parameter(&mut self, id: &str, value: f32) -> bool;
    fn bus_layout(&self) -> BusLayout;
    fn set_bus_layout(&mut self, layout: BusLayout) -> bool;
    fn prepare_to_play(&mut self, sample_rate: f64, max_block: usize);
    fn release_resources(&mut self);
    fn reset(&mut self);
    fn process(&mut self, buffers: &mut ProcessBuffers);
    fn state(&mut self) -> Vec<u8>;
    fn load_state(&mut self, data: &[u8]) -> bool;
    fn tail_seconds(&self) -> f64 {
        if self.is_instrument() { 0.0 } else { 10.0 }
    }
    fn accepts_midi(&self) -> bool {
        self.is_instrument()
    }
}

/// The host-facing adapter over one [`HostedProcessor`].
pub struct HostedAdapter<P: HostedProcessor> {
    processor: P,
    layout: Vec<ParameterInfo>,
    bus: BusLayout,
    sample_rate: f64,
    max_block: usize,
    prepared: bool,
}

impl<P: HostedProcessor> HostedAdapter<P> {
    pub fn new(processor: P) -> Self {
        let layout = processor.parameters();
        let bus = processor.bus_layout();
        Self { processor, layout, bus, sample_rate: 0.0, max_block: 0, prepared: false }
    }

    pub fn processor(&self) -> &P {
        &self.processor
    }

    pub fn processor_mut(&mut self) -> &mut P {
        &mut self.processor
    }

    pub fn name(&self) -> String {
        self.processor.name()
    }

    pub fn parameters(&self) -> &[ParameterInfo] {
        &self.layout
    }

    pub fn bus_layout(&self) -> BusLayout {
        self.bus
    }

    pub fn is_prepared(&self) -> bool {
        self.prepared
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    pub fn max_block(&self) -> usize {
        self.max_block
    }

    pub fn sidechain_channels(&self) -> usize {
        self.bus.sidechain_channels()
    }

    pub fn tail_seconds(&self) -> f64 {
        self.processor.tail_seconds()
    }

    pub fn accepts_midi(&self) -> bool {
        self.processor.accepts_midi()
    }

    /// Prepares the processor; false for a bad rate or block, in which case nothing is prepared.
    pub fn prepare(&mut self, sample_rate: f64, max_block: usize) -> bool {
        if !sample_rate.is_finite() || sample_rate <= 0.0 || max_block == 0 {
            return false;
        }
        self.processor.prepare_to_play(sample_rate, max_block);
        self.sample_rate = sample_rate;
        self.max_block = max_block;
        self.prepared = true;
        true
    }

    pub fn release(&mut self) {
        if self.prepared {
            self.processor.release_resources();
            self.prepared = false;
        }
    }

    pub fn reset(&mut self) {
        self.processor.reset();
    }

    /// Routes one block: the side-chain buffer is made to the bus layout's channel count, MIDI is dropped for a
    /// processor that takes none, and nothing runs before prepare.
    pub fn process(&mut self, buffers: &mut ProcessBuffers) -> bool {
        if !self.prepared {
            return false;
        }
        let frames = buffers.audio.num_frames();
        let channels = self.bus.sidechain_channels();
        if channels == 0 {
            buffers.sidechain = AudioBuffer::default();
        } else {
            buffers.sidechain.resize_channels(channels, frames);
        }
        if !self.processor.accepts_midi() {
            buffers.midi.clear();
        }
        self.processor.process(buffers);
        true
    }

    /// The processor's state, for the host to save.
    pub fn save_state(&mut self) -> Vec<u8> {
        self.processor.state()
    }

    /// Loads a host state; false for no data or a state the processor refuses (nothing changes then).
    pub fn load_state(&mut self, data: &[u8]) -> bool {
        if data.is_empty() {
            return false;
        }
        self.processor.load_state(data)
    }

    /// Asks for a bus layout; false when it is not supported or the processor refuses it.
    pub fn set_bus_layout(&mut self, layout: BusLayout) -> bool {
        if !layout.supported(self.processor.is_instrument()) {
            return false;
        }
        if !self.processor.set_bus_layout(layout) {
            return false;
        }
        self.bus = layout;
        true
    }

    /// Sets a parameter by id, snapped to its steps; false for an unknown id or a processor refusal.
    pub fn set_parameter(&mut self, id: &str, value: f32) -> bool {
        let Some(info) = self.layout.iter().find(|p| p.id == id) else { return false };
        let value = info.snapped(value);
        self.processor.set_parameter(id, value)
    }

    pub fn parameter_value(&self, id: &str) -> Option<f32> {
        self.processor.parameter_value(id)
    }
}

/// A host that makes processors: `create_plugin_filter` then wraps one in an adapter.
pub fn make_adapter<H: AudioProcessorHost>(host: &H, index: usize) -> HostedAdapter<H::Processor>
where
    H::Processor: HostedProcessor,
{
    HostedAdapter::new(host.make_processor_at(index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Debug)]
    struct Record {
        prepared: Vec<(f64, usize)>,
        released: usize,
        resets: usize,
        processed: Vec<(usize, usize, usize, usize)>, // channels, frames, midi, sidechain channels
        loaded: Vec<Vec<u8>>,
        refused_layout: bool,
    }

    #[derive(Clone)]
    struct FakeProcessor {
        instrument: bool,
        params: Vec<ParameterInfo>,
        values: Vec<f32>,
        bus: BusLayout,
        state: Vec<u8>,
        record: Rc<RefCell<Record>>,
    }

    impl FakeProcessor {
        fn new(instrument: bool) -> Self {
            Self {
                instrument,
                params: vec![
                    ParameterInfo { id: "gain".into(), name: "Gain".into(), steps: 0, default: 0.5 },
                    ParameterInfo { id: "mode".into(), name: "Mode".into(), steps: 4, default: 0.0 },
                ],
                values: vec![0.5, 0.0],
                bus: BusLayout { main_input: ChannelSet::Stereo, main_output: ChannelSet::Stereo, sidechain: SideChain::Stereo },
                state: b"state".to_vec(),
                record: Rc::new(RefCell::new(Record { prepared: vec![], released: 0, resets: 0, processed: vec![], loaded: vec![], refused_layout: false })),
            }
        }
        fn at(&self, id: &str) -> Option<usize> {
            self.params.iter().position(|p| p.id == id)
        }
    }

    impl HostedProcessor for FakeProcessor {
        fn name(&self) -> String {
            "Fake".into()
        }
        fn is_instrument(&self) -> bool {
            self.instrument
        }
        fn parameters(&self) -> Vec<ParameterInfo> {
            self.params.clone()
        }
        fn parameter_value(&self, id: &str) -> Option<f32> {
            self.at(id).map(|i| self.values[i])
        }
        fn set_parameter(&mut self, id: &str, value: f32) -> bool {
            match self.at(id) {
                Some(i) => {
                    self.values[i] = value;
                    true
                }
                None => false,
            }
        }
        fn bus_layout(&self) -> BusLayout {
            self.bus
        }
        fn set_bus_layout(&mut self, layout: BusLayout) -> bool {
            if self.record.borrow().refused_layout {
                return false;
            }
            self.bus = layout;
            true
        }
        fn prepare_to_play(&mut self, sample_rate: f64, max_block: usize) {
            self.record.borrow_mut().prepared.push((sample_rate, max_block));
        }
        fn release_resources(&mut self) {
            self.record.borrow_mut().released += 1;
        }
        fn reset(&mut self) {
            self.record.borrow_mut().resets += 1;
        }
        fn process(&mut self, buffers: &mut ProcessBuffers) {
            let mut r = self.record.borrow_mut();
            r.processed.push((buffers.audio.num_channels(), buffers.audio.num_frames(), buffers.midi.len(), buffers.sidechain.num_channels()));
        }
        fn state(&mut self) -> Vec<u8> {
            self.state.clone()
        }
        fn load_state(&mut self, data: &[u8]) -> bool {
            if data == b"bad" {
                return false;
            }
            self.record.borrow_mut().loaded.push(data.to_vec());
            self.state = data.to_vec();
            true
        }
    }

    struct FakeHost {
        made: RefCell<Vec<usize>>,
        processor: FakeProcessor,
    }

    impl AudioProcessorHost for FakeHost {
        type Processor = FakeProcessor;
        fn make_processor_at(&self, catalog_index: usize) -> FakeProcessor {
            self.made.borrow_mut().push(catalog_index);
            self.processor.clone()
        }
    }

    fn host(instrument: bool) -> FakeHost {
        FakeHost { made: RefCell::new(Vec::new()), processor: FakeProcessor::new(instrument) }
    }

    fn buffers(frames: usize) -> ProcessBuffers {
        ProcessBuffers { audio: AudioBuffer::new(2, frames), midi: MidiBuffer::default(), sidechain: AudioBuffer::default() }
    }

    #[test]
    fn parameter_layout_and_values() {
        let h = host(false);
        let mut a = make_adapter(&h, 3);
        assert_eq!(*h.made.borrow(), vec![3]);
        assert_eq!(a.parameters().len(), 2);
        assert_eq!(a.parameters()[1].num_steps(), Some(5));
        assert_eq!(a.parameter_value("gain"), Some(0.5));
        assert!(a.set_parameter("mode", 0.3));
        assert_eq!(a.parameter_value("mode"), Some(0.25)); // snapped to 4 steps
        assert!(!a.set_parameter("nope", 0.5));
        assert_eq!(a.parameter_value("nope"), None);
    }

    #[test]
    fn prepare_release_and_process_routing() {
        let h = host(false); // an effect: takes no MIDI
        let mut a = make_adapter(&h, 0);
        let mut b = buffers(16);
        b.midi.push(0, [0x90, 60, 100]);
        assert!(!a.process(&mut b)); // not prepared
        assert!(!a.prepare(0.0, 16));
        assert!(!a.prepare(44100.0, 0));
        assert!(a.prepare(44100.0, 512));
        assert!(a.is_prepared());
        assert_eq!((a.sample_rate(), a.max_block()), (44100.0, 512));
        assert_eq!(a.sidechain_channels(), 2);
        assert!(a.process(&mut b));
        // the side-chain was made stereo for the block, and MIDI was dropped
        assert_eq!(b.sidechain.num_channels(), 2);
        assert_eq!(b.sidechain.num_frames(), 16);
        assert!(b.midi.is_empty());
        {
            let r = h.processor.record.borrow();
            assert_eq!(r.prepared, vec![(44100.0, 512)]);
            assert_eq!(r.processed, vec![(2, 16, 0, 2)]);
        }
        a.reset();
        a.release();
        a.release(); // once
        assert!(!a.is_prepared());
        assert!(!a.process(&mut b));
        assert_eq!(h.processor.record.borrow().released, 1);
        assert_eq!(h.processor.record.borrow().resets, 1);
    }

    #[test]
    fn an_instrument_keeps_midi_and_a_disabled_sidechain_is_empty() {
        let h = host(true);
        let mut a = make_adapter(&h, 1);
        a.set_bus_layout(BusLayout { main_input: ChannelSet::Disabled, main_output: ChannelSet::Stereo, sidechain: SideChain::Disabled });
        assert!(a.prepare(48000.0, 64));
        let mut b = buffers(8);
        b.midi.push(0, [0x90, 60, 100]);
        b.sidechain = AudioBuffer::new(2, 8);
        assert!(a.process(&mut b));
        assert_eq!(b.midi.len(), 1);
        assert_eq!(b.sidechain.num_channels(), 0);
        assert_eq!(a.tail_seconds(), 0.0);
        assert!(a.accepts_midi());
        let r = h.processor.record.borrow();
        assert_eq!(r.processed, vec![(2, 8, 1, 0)]);
    }

    #[test]
    fn state_save_load() {
        let h = host(false);
        let mut a = make_adapter(&h, 0);
        assert_eq!(a.save_state(), b"state");
        assert!(!a.load_state(&[]));
        assert!(!a.load_state(b"bad"));
        assert!(a.load_state(b"new"));
        assert_eq!(a.save_state(), b"new");
        assert_eq!(h.processor.record.borrow().loaded, vec![b"new".to_vec()]);
    }

    #[test]
    fn bus_layout_rules() {
        let h = host(false);
        let mut a = make_adapter(&h, 0);
        // an effect needs a stereo main input and output
        assert!(!a.set_bus_layout(BusLayout { main_input: ChannelSet::Mono, main_output: ChannelSet::Stereo, sidechain: SideChain::Disabled }));
        assert!(!a.set_bus_layout(BusLayout { main_input: ChannelSet::Stereo, main_output: ChannelSet::Mono, sidechain: SideChain::Disabled }));
        assert!(a.set_bus_layout(BusLayout { main_input: ChannelSet::Stereo, main_output: ChannelSet::Stereo, sidechain: SideChain::Mono }));
        assert_eq!(a.bus_layout().sidechain, SideChain::Mono);
        assert_eq!(a.sidechain_channels(), 1);
        assert_eq!(a.tail_seconds(), 10.0); // an effect
        // the processor may refuse a layout that is supported
        h.processor.record.borrow_mut().refused_layout = true;
        assert!(!a.set_bus_layout(BusLayout { main_input: ChannelSet::Stereo, main_output: ChannelSet::Stereo, sidechain: SideChain::Disabled }));
        // an instrument needs only a stereo output
        let h = host(true);
        let mut a = make_adapter(&h, 0);
        assert!(a.set_bus_layout(BusLayout { main_input: ChannelSet::Disabled, main_output: ChannelSet::Stereo, sidechain: SideChain::Disabled }));
        assert_eq!(a.tail_seconds(), 0.0); // an instrument
    }
}
