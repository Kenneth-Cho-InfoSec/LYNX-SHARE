//! Port of the plugin extensions of `src/plugin/ClapEntry.cpp`: the CLAP ABI's plugin-side descriptors and state
//! behind traits for the host's processor. The module entry / factory is in `lynx-plugin-c`, the descriptors, events,
//! routing and transport in `lynx-platform-b`; what remains here is what the plugin says about itself and how it
//! saves / loads its state.
//!
//! `ClapPlugin`'s `extension()` fills `clap_plugin_audio_ports`, `clap_plugin_note_ports`, `clap_plugin_params`,
//! `clap_plugin_latency` and `clap_plugin_state` from a `juce::AudioProcessor`. [`ParameterHost`] and the stream
//! traits are that boundary; the layout, the parameter metadata and the state stream loop are here.
//!
//! The GUI extension and the host timer / message-loop dispatch are in [`crate::clap_gui`]; the JUCE editor and the
//! native window / message queue behind them stay host glue.

// ---------------------------------------------------------------------------------------------------------------
// Extension dispatch (`ClapPlugin::extension`)
pub const EXT_AUDIO_PORTS: &str = "clap.audio-ports";
pub const EXT_NOTE_PORTS: &str = "clap.note-ports";
pub const EXT_PARAMS: &str = "clap.params";
pub const EXT_LATENCY: &str = "clap.latency";
pub const EXT_STATE: &str = "clap.state";
pub const EXT_GUI: &str = "clap.gui";
pub const EXT_TIMER_SUPPORT: &str = "clap.timer-support";

/// An extension `extension(id)` hands out; anything else is None (the C++ returns nullptr).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginExtension {
    AudioPorts,
    NotePorts,
    Params,
    Latency,
    State,
    Gui,
    TimerSupport,
}

pub fn extension_for(id: &str) -> Option<PluginExtension> {
    Some(match id {
        EXT_AUDIO_PORTS => PluginExtension::AudioPorts,
        EXT_NOTE_PORTS => PluginExtension::NotePorts,
        EXT_PARAMS => PluginExtension::Params,
        EXT_LATENCY => PluginExtension::Latency,
        EXT_STATE => PluginExtension::State,
        EXT_GUI => PluginExtension::Gui,
        EXT_TIMER_SUPPORT => PluginExtension::TimerSupport,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Audio ports

/// `CLAP_AUDIO_PORT_IS_MAIN`.
pub const AUDIO_PORT_IS_MAIN: u32 = 1 << 0;
/// `CLAP_PORT_STEREO`.
pub const PORT_STEREO: &str = "stereo";
/// `CLAP_INVALID_ID`.
pub const INVALID_ID: u32 = u32::MAX;

/// One audio port (`clap_audio_port_info_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioPortInfo {
    pub id: u32,
    pub name: &'static str,
    pub is_main: bool,
    pub channel_count: u32,
    pub port_type: &'static str,
    pub in_place_pair: u32,
}

/// An effect has a main input and a side-chain input, an instrument none; both have one output.
pub fn audio_port_count(is_input: bool, instrument: bool) -> u32 {
    if is_input {
        if instrument { 0 } else { 2 }
    } else {
        1
    }
}

/// `clap_plugin_audio_ports.get`: the port's description, None past the end. The side-chain port is input 1; only the
/// main ports are `CLAP_AUDIO_PORT_IS_MAIN`.
pub fn audio_port_info(index: u32, is_input: bool, instrument: bool) -> Option<AudioPortInfo> {
    if index >= audio_port_count(is_input, instrument) {
        return None;
    }
    let sidechain = is_input && index == 1;
    Some(AudioPortInfo {
        id: if sidechain { 2 } else if is_input { 0 } else { 1 },
        name: if sidechain { "Sidechain" } else if is_input { "Input" } else { "Output" },
        is_main: !sidechain,
        channel_count: 2,
        port_type: PORT_STEREO,
        in_place_pair: INVALID_ID,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Note ports

/// `CLAP_NOTE_DIALECT_CLAP`.
pub const NOTE_DIALECT_CLAP: u32 = 1 << 0;
/// `CLAP_NOTE_DIALECT_MIDI`.
pub const NOTE_DIALECT_MIDI: u32 = 1 << 1;

/// One note port (`clap_note_port_info_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotePortInfo {
    pub supported_dialects: u32,
    pub preferred_dialect: u32,
    pub name: &'static str,
}

/// Only an instrument has a note input.
pub fn note_port_count(is_input: bool, instrument: bool) -> u32 {
    u32::from(is_input && instrument)
}

/// `clap_plugin_note_ports.get`: an instrument's single note input, speaking CLAP (preferred) and MIDI.
pub fn note_port_info(index: u32, is_input: bool, instrument: bool) -> Option<NotePortInfo> {
    if index != 0 || !is_input || !instrument {
        return None;
    }
    Some(NotePortInfo {
        supported_dialects: NOTE_DIALECT_CLAP | NOTE_DIALECT_MIDI,
        preferred_dialect: NOTE_DIALECT_CLAP,
        name: "Notes",
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Parameters

/// `CLAP_PARAM_IS_AUTOMATABLE`.
pub const PARAM_IS_AUTOMATABLE: u32 = 1 << 5;
/// `CLAP_NAME_SIZE`: a parameter's name buffer (`clap_param_info_t::name`).
pub const NAME_SIZE: usize = 256;

/// The processor's parameter list (JUCE's `AudioProcessorParameter`s).
pub trait ParameterHost {
    fn parameter_count(&self) -> usize;
    fn parameter_name(&self, index: usize) -> Option<String>;
    fn parameter_default_value(&self, index: usize) -> f64;
    fn parameter_value(&self, index: usize) -> f64;
    /// `getText`: the value as the plugin displays it, at most `max_length` characters.
    fn parameter_text(&self, index: usize, value: f64, max_length: usize) -> Option<String>;
    fn parameter_value_for_text(&self, index: usize, text: &str) -> f64;
}

/// One parameter (`clap_param_info_t`). Every parameter is automatable over 0..1.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    pub flags: u32,
    pub min_value: f64,
    pub max_value: f64,
    pub default_value: f64,
}

/// The first `max` bytes of `text` that still form whole UTF-8 characters.
pub fn truncate_utf8(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// `clap_plugin_params.get_info`: None past the end.
pub fn param_info(host: &impl ParameterHost, index: u32) -> Option<ParamInfo> {
    let i = index as usize;
    if i >= host.parameter_count() {
        return None;
    }
    Some(ParamInfo {
        id: index,
        name: truncate_utf8(&host.parameter_name(i)?, NAME_SIZE - 1),
        flags: PARAM_IS_AUTOMATABLE,
        min_value: 0.0,
        max_value: 1.0,
        default_value: host.parameter_default_value(i),
    })
}

/// `clap_plugin_params.get_value`.
pub fn param_value(host: &impl ParameterHost, id: u32) -> Option<f64> {
    ((id as usize) < host.parameter_count()).then(|| host.parameter_value(id as usize))
}

/// `clap_plugin_params.value_to_text`: the text fits `size` bytes, at most `size - 1` characters.
pub fn param_text(host: &impl ParameterHost, id: u32, value: f64, size: usize) -> Option<String> {
    let i = id as usize;
    if i >= host.parameter_count() || size == 0 {
        return None;
    }
    Some(truncate_utf8(&host.parameter_text(i, value, size - 1)?, size))
}

/// `clap_plugin_params.text_to_value`.
pub fn param_value_for_text(host: &impl ParameterHost, id: u32, text: &str) -> Option<f64> {
    ((id as usize) < host.parameter_count()).then(|| host.parameter_value_for_text(id as usize, text))
}

// ---------------------------------------------------------------------------------------------------------------
// Activation

/// What `activate` sets up for the processor before `prepareToPlay`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activation {
    /// an effect's input buses are all made stereo (an instrument has none)
    pub input_buses_stereo: bool,
    /// the main output is stereo
    pub output_channels: usize,
    /// the side-chain copy's channels and frames
    pub side_channels: usize,
    pub side_frames: usize,
    /// the MIDI buffer's capacity
    pub midi_capacity: usize,
}

/// `activate`: an instrument is configured 0 in / 2 out, an effect keeps its buses (all inputs stereo), and both get
/// the side-chain buffer and MIDI space.
pub fn activation(instrument: bool, max_frames: usize) -> Activation {
    Activation {
        input_buses_stereo: !instrument,
        output_channels: 2,
        side_channels: 2,
        side_frames: max_frames,
        midi_capacity: 4096,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The processor listener

/// What one parameter change must do (the C++ `audioProcessorParameterChanged`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParameterChange {
    /// the parameter is in range: its value is sent to the host
    pub marked: bool,
    /// the host's parameter extension was asked to flush
    pub request_flush: bool,
    /// the host's state extension is told the project changed (main thread only)
    pub mark_dirty: bool,
}

/// The wrapper's listener on its processor, as a state machine: a loaded state is not an edit, and host callbacks
/// happen only on the main thread where the C++ checks it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessorListener {
    loading_state: bool,
    dirty: bool,
}

impl ProcessorListener {
    pub fn new() -> Self {
        Self::default()
    }

    /// `state.load` starts: the changes that follow are the state's, not edits.
    pub fn begin_state_load(&mut self) {
        self.loading_state = true;
    }

    pub fn end_state_load(&mut self) {
        self.loading_state = false;
    }

    pub fn is_loading(&self) -> bool {
        self.loading_state
    }

    /// `audioProcessorParameterChanged`: nothing while a state loads; otherwise the value is marked (in range), the
    /// host flushes, and the project is marked dirty on the main thread.
    pub fn parameter_changed(
        &mut self,
        index: i32,
        parameter_count: usize,
        host_has_params: bool,
        host_has_state: bool,
        on_main_thread: bool,
    ) -> ParameterChange {
        if self.loading_state {
            return ParameterChange::default();
        }
        let change = ParameterChange {
            marked: index >= 0 && (index as usize) < parameter_count,
            request_flush: host_has_params,
            mark_dirty: host_has_state && on_main_thread,
        };
        self.dirty |= change.mark_dirty;
        change
    }

    /// `audioProcessorChanged`: only a latency change is passed on, on the main thread.
    pub fn latency_changed(&mut self, changed: bool, host_has_latency: bool, on_main_thread: bool) -> bool {
        changed && host_has_latency && on_main_thread
    }

    /// Takes the "project changed" flag.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Latency

/// `clap_plugin_latency.get`: the processor's latency in samples (a negative value wraps, as the C++ cast does).
pub fn latency_samples(samples: i32) -> u32 {
    samples as u32
}

// ---------------------------------------------------------------------------------------------------------------
// State

/// The host's output stream (`clap_ostream_t`).
pub trait OutputStream {
    /// Writes as much of `data` as it can; the bytes written, or <= 0 on failure.
    fn write(&mut self, data: &[u8]) -> isize;
}

/// `clap_plugin_state.save`: the processor's state, in chunks, to the host's stream. False when the stream stops
/// accepting bytes.
pub fn save_state(state: &[u8], stream: &mut impl OutputStream) -> bool {
    let mut done = 0;
    while done < state.len() {
        let n = stream.write(&state[done..]);
        if n <= 0 || n as usize > state.len() - done {
            return false; // a stream reporting more than it was offered cannot be trusted to have taken it
        }
        done += n as usize;
    }
    true
}

/// The host's input stream (`clap_istream_t`).
pub trait InputStream {
    /// Reads up to `buffer.len()` bytes; the bytes read, 0 at the end, < 0 on failure.
    fn read(&mut self, buffer: &mut [u8]) -> isize;
}

/// The C++ `state.load`'s read chunk.
pub const STATE_CHUNK: usize = 4096;

/// What loading a state did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoadedState {
    /// the processor took the state
    pub loaded: bool,
    /// the host must read the parameters again (`host_params.rescan (CLAP_PARAM_RESCAN_VALUES)`)
    pub rescan_values: bool,
}

/// `clap_plugin_state.load`: reads the host's stream to its end, then gives it to the processor. The caller sets its
/// "loading" flag around `apply` (the C++ `loadingState`: a loaded state is not an edit, so no parameter events and no
/// "project modified"). A loaded state makes the host rescan the values when it has a parameter extension.
pub fn load_state(
    stream: &mut impl InputStream,
    host_has_params: bool,
    mut apply: impl FnMut(&[u8]) -> bool,
) -> LoadedState {
    let mut all = Vec::new();
    let mut chunk = [0u8; STATE_CHUNK];
    loop {
        let n = stream.read(&mut chunk);
        if n < 0 || n as usize > chunk.len() {
            return LoadedState::default(); // a stream reporting more than the chunk cannot be trusted
        }
        if n == 0 {
            break;
        }
        all.extend_from_slice(&chunk[..n as usize]);
    }
    let loaded = apply(&all);
    LoadedState { loaded, rescan_values: loaded && host_has_params }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Params(Vec<(&'static str, f64)>);

    impl ParameterHost for Params {
        fn parameter_count(&self) -> usize {
            self.0.len()
        }
        fn parameter_name(&self, index: usize) -> Option<String> {
            self.0.get(index).map(|p| p.0.to_owned())
        }
        fn parameter_default_value(&self, index: usize) -> f64 {
            self.0.get(index).map(|p| p.1).unwrap_or(0.0)
        }
        fn parameter_value(&self, index: usize) -> f64 {
            self.0.get(index).map(|p| p.1).unwrap_or(0.0)
        }
        fn parameter_text(&self, index: usize, value: f64, max_length: usize) -> Option<String> {
            self.0.get(index).map(|_| truncate_utf8(&format!("{value:.2}"), max_length))
        }
        fn parameter_value_for_text(&self, _index: usize, text: &str) -> f64 {
            text.parse().unwrap_or(0.0)
        }
    }

    #[test]
    fn an_effect_has_a_main_input_a_sidechain_and_an_output() {
        assert_eq!(audio_port_count(true, false), 2);
        assert_eq!(audio_port_count(false, false), 1);
        let main = audio_port_info(0, true, false).unwrap();
        assert_eq!((main.id, main.name, main.is_main), (0, "Input", true));
        let side = audio_port_info(1, true, false).unwrap();
        assert_eq!((side.id, side.name, side.is_main), (2, "Sidechain", false));
        assert_eq!(side.channel_count, 2);
        assert_eq!(side.port_type, PORT_STEREO);
        assert_eq!(side.in_place_pair, INVALID_ID);
        assert_eq!(audio_port_info(0, false, false).unwrap().name, "Output");
        assert!(audio_port_info(2, true, false).is_none());
        // an instrument has only its output
        assert_eq!(audio_port_count(true, true), 0);
        assert!(audio_port_info(0, true, true).is_none());
        assert_eq!(audio_port_info(0, false, true).unwrap().name, "Output");
    }

    #[test]
    fn only_an_instrument_has_a_note_input() {
        assert_eq!(note_port_count(true, true), 1);
        assert_eq!(note_port_count(false, true), 0);
        assert_eq!(note_port_count(true, false), 0);
        let info = note_port_info(0, true, true).unwrap();
        assert_eq!(info.preferred_dialect, NOTE_DIALECT_CLAP);
        assert_eq!(info.supported_dialects, NOTE_DIALECT_CLAP | NOTE_DIALECT_MIDI);
        assert_eq!(info.name, "Notes");
        assert!(note_port_info(0, true, false).is_none());
        assert!(note_port_info(1, true, true).is_none());
    }

    #[test]
    fn parameters_are_automatable_over_zero_to_one() {
        let host = Params(vec![("Gain", 0.25), ("Mix", 0.5)]);
        let info = param_info(&host, 1).unwrap();
        assert_eq!(info, ParamInfo { id: 1, name: "Mix".to_owned(), flags: PARAM_IS_AUTOMATABLE, min_value: 0.0, max_value: 1.0, default_value: 0.5 });
        assert!(param_info(&host, 2).is_none());
        assert_eq!(param_value(&host, 0), Some(0.25));
        assert_eq!(param_value(&host, 2), None);
        assert_eq!(param_text(&host, 0, 0.5, 16).unwrap(), "0.50");
        // size - 1 characters at most ("0.50" cut to 3 = "0.5")
        assert_eq!(param_text(&host, 0, 0.5, 4).unwrap(), "0.5");
        assert!(param_text(&host, 0, 0.5, 0).is_none());
        assert_eq!(param_value_for_text(&host, 0, "0.75"), Some(0.75));
        assert_eq!(param_value_for_text(&host, 9, "0.75"), None);
        // a name never splits a UTF-8 character
        assert_eq!(truncate_utf8("éé", 3), "é");
        assert_eq!(truncate_utf8("é", 1), "");
        assert_eq!(truncate_utf8("abc", 0), "");
        assert_eq!(latency_samples(64), 64);
        assert_eq!(latency_samples(-1), INVALID_ID); // the C++ cast wraps
    }

    struct Silent;

    impl ParameterHost for Silent {
        fn parameter_count(&self) -> usize {
            1
        }
        fn parameter_name(&self, _index: usize) -> Option<String> {
            None
        }
        fn parameter_default_value(&self, _index: usize) -> f64 {
            0.0
        }
        fn parameter_value(&self, _index: usize) -> f64 {
            0.0
        }
        fn parameter_text(&self, _index: usize, _value: f64, _max_length: usize) -> Option<String> {
            None
        }
        fn parameter_value_for_text(&self, _index: usize, _text: &str) -> f64 {
            0.0
        }
    }

    #[test]
    fn a_parameter_without_a_name_or_text_has_no_info() {
        assert!(param_info(&Silent, 0).is_none());
        assert!(param_text(&Silent, 0, 0.5, 16).is_none());
    }

    #[test]
    fn extension_ids_dispatch_only_to_the_built_extensions() {
        assert_eq!(extension_for(EXT_AUDIO_PORTS), Some(PluginExtension::AudioPorts));
        assert_eq!(extension_for(EXT_NOTE_PORTS), Some(PluginExtension::NotePorts));
        assert_eq!(extension_for(EXT_PARAMS), Some(PluginExtension::Params));
        assert_eq!(extension_for(EXT_LATENCY), Some(PluginExtension::Latency));
        assert_eq!(extension_for(EXT_STATE), Some(PluginExtension::State));
        assert_eq!(extension_for(EXT_GUI), Some(PluginExtension::Gui));
        assert_eq!(extension_for(EXT_TIMER_SUPPORT), Some(PluginExtension::TimerSupport));
        assert_eq!(extension_for("clap.tail"), None);
        assert_eq!(extension_for("CLAP.GUI"), None); // ids are case-sensitive
        assert_eq!(extension_for(""), None);
    }

    struct Writer {
        chunks: Vec<usize>,
        fail_after: Option<usize>,
        written: Vec<u8>,
    }

    impl OutputStream for Writer {
        fn write(&mut self, data: &[u8]) -> isize {
            if let Some(left) = self.fail_after {
                if left == 0 {
                    return -1;
                }
                self.fail_after = Some(left - 1);
            }
            let n = self.chunks.first().copied().unwrap_or(data.len()).min(data.len());
            if n > 0 && self.chunks.len() > 1 {
                self.chunks.remove(0);
            }
            self.written.extend_from_slice(&data[..n]);
            n as isize
        }
    }

    struct Reader {
        data: Vec<u8>,
        fail: bool,
    }

    impl InputStream for Reader {
        fn read(&mut self, buffer: &mut [u8]) -> isize {
            if self.fail {
                return -1;
            }
            let n = buffer.len().min(self.data.len());
            buffer[..n].copy_from_slice(&self.data[..n]);
            self.data.drain(..n);
            n as isize
        }
    }

    #[test]
    fn a_state_is_written_in_chunks_and_read_to_the_end() {
        let state: Vec<u8> = (0..10).collect();
        let mut writer = Writer { chunks: vec![3, 4], fail_after: None, written: Vec::new() };
        assert!(save_state(&state, &mut writer));
        assert_eq!(writer.written, state);
        // a stream that refuses early fails the save
        let mut refused = Writer { chunks: vec![2], fail_after: Some(1), written: Vec::new() };
        assert!(!save_state(&state, &mut refused));

        let mut reader = Reader { data: state.clone(), fail: false };
        let mut applied = Vec::new();
        let loaded = load_state(&mut reader, true, |data| {
            applied.extend_from_slice(data);
            true
        });
        assert_eq!(applied, state);
        assert_eq!(loaded, LoadedState { loaded: true, rescan_values: true });
        // no parameter extension on the host: no rescan
        let mut reader = Reader { data: state.clone(), fail: false };
        assert_eq!(load_state(&mut reader, false, |_| true), LoadedState { loaded: true, rescan_values: false });
        // the processor refuses the state: nothing is rescanned
        let mut reader = Reader { data: state, fail: false };
        assert_eq!(load_state(&mut reader, true, |_| false), LoadedState::default());
        // a stream error: the state is not applied at all
        let mut reader = Reader { data: vec![1, 2, 3], fail: true };
        let mut called = false;
        assert_eq!(load_state(&mut reader, true, |_| { called = true; true }), LoadedState::default());
        assert!(!called);
    }

    struct OverWriter;

    impl OutputStream for OverWriter {
        fn write(&mut self, data: &[u8]) -> isize {
            (data.len() + 1) as isize // claims more than it was offered
        }
    }

    struct OverReader;

    impl InputStream for OverReader {
        fn read(&mut self, buffer: &mut [u8]) -> isize {
            (buffer.len() + 1) as isize // claims more than the chunk holds
        }
    }

    struct FailAfterOneChunk {
        reads: usize,
    }

    impl InputStream for FailAfterOneChunk {
        fn read(&mut self, buffer: &mut [u8]) -> isize {
            self.reads += 1;
            if self.reads > 1 {
                return -1;
            }
            buffer[..3].copy_from_slice(&[1, 2, 3]);
            3
        }
    }

    #[test]
    fn lying_streams_fail_the_transfer_instead_of_panicking() {
        assert!(!save_state(&[1, 2, 3], &mut OverWriter));
        let mut called = false;
        assert_eq!(load_state(&mut OverReader, true, |_| { called = true; true }), LoadedState::default());
        assert!(!called);
        // a stream that dies mid-load: the partial state is not applied either
        assert_eq!(
            load_state(&mut FailAfterOneChunk { reads: 0 }, true, |_| { called = true; true }),
            LoadedState::default()
        );
        assert!(!called);
        // an empty state saves without ever writing
        assert!(save_state(&[], &mut OverWriter));
    }

    #[test]
    fn activation_sizes_the_side_chain_and_the_midi_space() {
        let effect = activation(false, 512);
        assert!(effect.input_buses_stereo);
        assert_eq!((effect.output_channels, effect.side_channels, effect.side_frames, effect.midi_capacity), (2, 2, 512, 4096));
        // an instrument has no input bus
        let instrument = activation(true, 256);
        assert!(!instrument.input_buses_stereo);
        assert_eq!(instrument.side_frames, 256);
    }

    #[test]
    fn a_loaded_state_is_not_an_edit_and_host_callbacks_need_the_main_thread() {
        let mut listener = ProcessorListener::new();
        // a normal change: marked in range, flushed, dirty on the main thread
        let change = listener.parameter_changed(1, 3, true, true, true);
        assert_eq!(change, ParameterChange { marked: true, request_flush: true, mark_dirty: true });
        assert!(listener.take_dirty());
        assert!(!listener.take_dirty());
        // out of range: not marked, still flushed
        assert_eq!(
            listener.parameter_changed(5, 3, true, true, false),
            ParameterChange { marked: false, request_flush: true, mark_dirty: false }
        );
        assert_eq!(
            listener.parameter_changed(-1, 3, true, true, false),
            ParameterChange { marked: false, request_flush: true, mark_dirty: false }
        );
        // no host extensions: nothing to call
        assert_eq!(
            listener.parameter_changed(0, 3, false, false, true),
            ParameterChange { marked: true, request_flush: false, mark_dirty: false }
        );
        // a state load: every change is the state's
        listener.begin_state_load();
        assert!(listener.is_loading());
        assert_eq!(listener.parameter_changed(0, 3, true, true, true), ParameterChange::default());
        assert!(!listener.take_dirty());
        listener.end_state_load();
        assert!(!listener.is_loading());
        assert!(listener.parameter_changed(0, 3, true, true, true).marked);
        // latency: only a change, only with the extension, only on the main thread
        assert!(listener.latency_changed(true, true, true));
        assert!(!listener.latency_changed(false, true, true));
        assert!(!listener.latency_changed(true, false, true));
        assert!(!listener.latency_changed(true, true, false));
    }

    #[test]
    fn out_of_range_ids_are_rejected_before_they_index() {
        // the C++ casts the clap id to int; a huge id must not become a negative index.
        let host = Params(vec![("Gain", 0.5)]);
        assert!(param_info(&host, u32::MAX).is_none());
        assert_eq!(param_value(&host, u32::MAX), None);
        assert!(param_text(&host, u32::MAX, 0.5, 16).is_none());
        assert_eq!(param_value_for_text(&host, u32::MAX, "0.5"), None);
        assert!(audio_port_info(u32::MAX, true, false).is_none());
        assert!(note_port_info(u32::MAX, true, true).is_none());
    }

    #[test]
    fn state_chunks_cross_the_buffer_and_an_empty_state_is_applied() {
        // a state longer than one read chunk is read whole
        let state: Vec<u8> = (0..STATE_CHUNK + 7).map(|i| (i % 251) as u8).collect();
        let mut reader = Reader { data: state.clone(), fail: false };
        let mut applied = Vec::new();
        let loaded = load_state(&mut reader, false, |data| {
            applied.extend_from_slice(data);
            true
        });
        assert_eq!(applied, state);
        assert_eq!(loaded, LoadedState { loaded: true, rescan_values: false });

        // an empty state still reaches the processor, and a host with params rescans
        let mut reader = Reader { data: Vec::new(), fail: false };
        let mut called = false;
        assert_eq!(
            load_state(&mut reader, true, |data| {
                called = true;
                data.is_empty()
            }),
            LoadedState { loaded: true, rescan_values: true }
        );
        assert!(called);

        // a stream that writes nothing fails the save
        let mut writer = Writer { chunks: vec![0], fail_after: None, written: Vec::new() };
        assert!(!save_state(&[1, 2], &mut writer));
        // one byte at a time still saves it all (the last chunk size is reused)
        let mut writer = Writer { chunks: vec![1], fail_after: None, written: Vec::new() };
        assert!(save_state(&[1, 2, 3], &mut writer));
        assert_eq!(writer.written, vec![1, 2, 3]);
    }

    #[test]
    fn a_parameter_text_fits_the_host_buffer() {
        let host = Params(vec![("Gain", 0.5)]);
        // size 1 leaves no room for characters (the C++ asks for size - 1)
        assert_eq!(param_text(&host, 0, 0.5, 1), Some(String::new()));
        assert_eq!(param_text(&host, 0, 0.5, 2).unwrap(), "0");

        // a name is cut at a UTF-8 boundary, never inside a character
        let long = "a".repeat(300);
        assert_eq!(truncate_utf8(&long, NAME_SIZE - 1).len(), NAME_SIZE - 1);
        assert_eq!(truncate_utf8("é", 2), "é");
        assert_eq!(truncate_utf8("é", 1), "");
        assert_eq!(truncate_utf8("éé", 2), "é");
        assert_eq!(truncate_utf8("abc", 99), "abc");

        // latency wraps through u32, as the C++ cast does
        assert_eq!(latency_samples(i32::MIN), 0x8000_0000);
        assert_eq!(latency_samples(i32::MAX), i32::MAX as u32);
        assert_eq!(activation(false, 0).side_frames, 0);
    }

    #[test]
    fn a_parameter_change_is_marked_only_in_range_and_only_main_thread_is_dirty() {
        let mut listener = ProcessorListener::new();
        assert!(!listener.parameter_changed(2, 2, false, false, true).marked); // index == count
        assert!(!listener.parameter_changed(i32::MAX, 2, false, false, true).marked);
        assert!(!listener.parameter_changed(-1, 2, false, false, true).marked);
        // off the main thread a change never marks the project dirty
        let change = listener.parameter_changed(0, 2, false, true, false);
        assert!(!change.mark_dirty);
        assert!(!listener.take_dirty());
        // on the main thread, with the state extension, it does
        assert!(listener.parameter_changed(0, 2, false, true, true).mark_dirty);
        assert!(listener.take_dirty());
    }
}
