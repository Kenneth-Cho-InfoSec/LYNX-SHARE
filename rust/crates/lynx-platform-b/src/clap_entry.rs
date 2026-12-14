//! Port of `src/plugin/ClapEntry.cpp` (round 180b): LYNX's plugins as CLAP. The CLAP C ABI structs and the JUCE
//! adapter are the host/glue layer; what is independent of them is here: the descriptors and their feature lists, the
//! factory lookup, the event translation, the pending-parameter notifications and the audio buffer routing.
//!
//! 32-bit float audio, as in the C++.

use lynx_core::song::EffectKind;
use lynx_platform::export_catalog::{catalog, Entry};
use lynx_platform::plugin_host::AudioProcessorHost;

pub const CLAP_VERSION_MAJOR: u32 = 1;
pub const CLAP_VERSION_MINOR: u32 = 2;
pub const CLAP_VERSION_REVISION: u32 = 2;

pub const FEATURE_INSTRUMENT: &str = "instrument";
pub const FEATURE_AUDIO_EFFECT: &str = "audio-effect";
pub const FEATURE_SYNTHESIZER: &str = "synthesizer";
pub const FEATURE_STEREO: &str = "stereo";
pub const FEATURE_EQUALIZER: &str = "equalizer";
pub const FEATURE_DISTORTION: &str = "distortion";
pub const FEATURE_LIMITER: &str = "limiter";
pub const FEATURE_MASTERING: &str = "mastering";
pub const FEATURE_COMPRESSOR: &str = "compressor";
pub const FEATURE_GATE: &str = "gate";
pub const FEATURE_EXPANDER: &str = "expander";
pub const FEATURE_DEESSER: &str = "de-esser";
pub const FEATURE_MIXING: &str = "mixing";
pub const FEATURE_REVERB: &str = "reverb";
pub const FEATURE_DELAY: &str = "delay";
pub const FEATURE_CHORUS: &str = "chorus";
pub const FEATURE_FLANGER: &str = "flanger";
pub const FEATURE_PITCH_CORRECTION: &str = "pitch-correction";
pub const FEATURE_PITCH_SHIFTER: &str = "pitch-shifter";
pub const FEATURE_RESTORATION: &str = "restoration";
pub const FEATURE_TRANSIENT_SHAPER: &str = "transient-shaper";
pub const FEATURE_FILTER: &str = "filter";
pub const FEATURE_GLITCH: &str = "glitch";

/// The CLAP plugin descriptor of one catalog entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub url: String,
    pub manual_url: String,
    pub support_url: String,
    pub version: String,
    pub description: String,
    pub features: Vec<&'static str>,
}

pub const VENDOR: &str = "Ka1-S";
pub const URL: &str = "https://lynx-share.com";
pub const DESCRIPTION: &str = "LYNX SHARE plugin";

/// What a host files the plugin under: the main kind, then what it does, then "stereo".
pub fn features_of(e: &Entry) -> Vec<&'static str> {
    if e.instrument {
        return vec![FEATURE_INSTRUMENT, FEATURE_SYNTHESIZER, FEATURE_STEREO];
    }
    let mut what: Vec<&'static str> = Vec::new();
    match e.effect {
        Some(EffectKind::FacetEq) => what.push(FEATURE_EQUALIZER),
        Some(EffectKind::Aether) => what.extend([FEATURE_EQUALIZER, FEATURE_DISTORTION]),
        Some(EffectKind::ApexLimiter) => what.extend([FEATURE_LIMITER, FEATURE_MASTERING]),
        Some(EffectKind::CrestCompressor) | Some(EffectKind::PrismMultiband) | Some(EffectKind::GlowLeveler) => what.push(FEATURE_COMPRESSOR),
        Some(EffectKind::SentryGate) => what.extend([FEATURE_GATE, FEATURE_EXPANDER]),
        Some(EffectKind::HushDeEsser) => what.push(FEATURE_DEESSER),
        Some(EffectKind::RidgeStrip) | Some(EffectKind::KilnChannel) | Some(EffectKind::FretChannel) | Some(EffectKind::ShellChannel) => {
            what.extend([FEATURE_MIXING, FEATURE_EQUALIZER, FEATURE_COMPRESSOR])
        }
        Some(EffectKind::Ember) => what.push(FEATURE_DISTORTION),
        Some(EffectKind::EpochVerb) | Some(EffectKind::Atrium) | Some(EffectKind::FoilPlate) | Some(EffectKind::Nebula) | Some(EffectKind::Halo) => {
            what.push(FEATURE_REVERB)
        }
        Some(EffectKind::Horizon) => what.extend([FEATURE_REVERB, FEATURE_DELAY]),
        Some(EffectKind::Echoform) | Some(EffectKind::SpiralEcho) => what.push(FEATURE_DELAY),
        Some(EffectKind::LatticeMod) => what.extend([FEATURE_DELAY, FEATURE_CHORUS]),
        Some(EffectKind::Orbit) => what.extend([FEATURE_CHORUS, FEATURE_FLANGER]),
        Some(EffectKind::LynxTune) => what.push(FEATURE_PITCH_CORRECTION),
        Some(EffectKind::VoiceShift) => what.push(FEATURE_PITCH_SHIFTER),
        Some(EffectKind::GeminiDoubler) => what.push(FEATURE_CHORUS), // (a doubler: no own feature)
        Some(EffectKind::QuellDenoiser) => what.push(FEATURE_RESTORATION),
        Some(EffectKind::StrikeShaper) => what.push(FEATURE_TRANSIENT_SHAPER),
        Some(EffectKind::AnvilBus) => what.extend([FEATURE_DISTORTION, FEATURE_COMPRESSOR, FEATURE_MIXING]),
        Some(EffectKind::Corrode) => what.extend([FEATURE_DISTORTION, FEATURE_DELAY]),
        Some(EffectKind::Soundboard) => what.push(FEATURE_FILTER),
        Some(EffectKind::Platter) => what.push(FEATURE_DISTORTION),
        Some(EffectKind::Timeprism) => what.extend([FEATURE_DELAY, FEATURE_GLITCH]),
        Some(EffectKind::Harmonia) => what.push(FEATURE_FILTER),
        Some(EffectKind::Diptych) => what.push(FEATURE_CHORUS),
        _ => {}
    }
    let mut list = vec![FEATURE_AUDIO_EFFECT];
    list.extend(what);
    list.push(FEATURE_STEREO);
    list
}

/// `LYNX_EXPORT_VERSION`: the identity of every build. The build sets it from the CMake project
/// version (`project(LYNX VERSION 0.1.34 ...)`, `LYNX_EXPORT_VERSION="${PROJECT_VERSION}"`);
/// plugins.def carries no version.
pub const VERSION: &str = "0.1.34";

pub fn descriptor(e: &Entry) -> Descriptor {
    Descriptor {
        id: e.clap_id.clone(),
        name: e.name.clone(),
        vendor: VENDOR.to_owned(),
        url: URL.to_owned(),
        manual_url: String::new(),
        support_url: String::new(),
        version: VERSION.to_owned(),
        description: DESCRIPTION.to_owned(),
        features: features_of(e),
    }
}

/// Every catalog entry's descriptor, in catalog order.
pub fn descriptors() -> Vec<Descriptor> {
    catalog().map(|entries| entries.iter().map(descriptor).collect()).unwrap_or_default()
}

/// The catalog index a host's plugin id names (the factory's `create_plugin`).
pub fn find_by_id(id: &str) -> Option<usize> {
    catalog().ok()?.iter().position(|e| e.clap_id == id)
}

// ---------------------------------------------------------------------------------------------------------------
// Events
/// The CLAP core event kinds the bridge takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    ParamValue { param_id: u32, value: f64 },
    NoteOn { time: u32, channel: u16, key: u16, velocity: f64 },
    NoteOff { time: u32, channel: u16, key: u16, velocity: f64 },
    NoteChoke { time: u32, channel: u16, key: u16, velocity: f64 },
    Midi { time: u32, data: [u8; 3] },
    /// an event of another space or kind: dropped
    Other,
}

/// What taking an event does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Taken {
    /// set parameter `id` to the clamped value
    Param { id: u32, value: f32 },
    NoteOn { time: u32, channel: u8, key: u8, velocity: f32 },
    NoteOff { time: u32, channel: u8, key: u8, velocity: f32 },
    Midi { time: u32, data: [u8; 3] },
}

/// `takeEvent`: a parameter value is clamped to 0..1; notes go to MIDI channels 1..16 (CLAP's are 0..15); a note choke
/// is a note off.
pub fn take_event(event: &Event, parameter_count: usize) -> Option<Taken> {
    match *event {
        Event::ParamValue { param_id, value } => {
            if (param_id as usize) < parameter_count {
                // JUCE `jlimit(0.0, 1.0, value)`: NaN passes through (both comparisons are false),
                // where `f64::clamp` would not reproduce that.
                let clamped = if value < 0.0 { 0.0 } else if value > 1.0 { 1.0 } else { value };
                Some(Taken::Param { id: param_id, value: clamped as f32 })
            } else {
                None
            }
        }
        Event::NoteOn { time, channel, key, velocity } => Some(Taken::NoteOn {
            time,
            channel: (channel.clamp(0, 15) + 1) as u8,
            key: key.min(127) as u8,
            velocity: velocity as f32,
        }),
        Event::NoteOff { time, channel, key, velocity } | Event::NoteChoke { time, channel, key, velocity } => Some(Taken::NoteOff {
            time,
            channel: (channel.clamp(0, 15) + 1) as u8,
            key: key.min(127) as u8,
            velocity: velocity as f32,
        }),
        Event::Midi { time, data } => Some(Taken::Midi { time, data }),
        Event::Other => None,
    }
}

/// The parameters the processor changed and the host has not read back yet (the C++ `pending` atomics).
#[derive(Default)]
pub struct PendingParams {
    pending: Vec<std::sync::atomic::AtomicBool>,
}

impl PendingParams {
    pub fn new(count: usize) -> Self {
        Self { pending: (0..count).map(|_| std::sync::atomic::AtomicBool::new(false)).collect() }
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Marks parameter `index` (a processor -> host change).
    pub fn mark(&mut self, index: usize) {
        if let Some(p) = self.pending.get(index) {
            p.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    /// `audioProcessorParameterChanged`'s decision: while a state is loading the change is dropped
    /// entirely; otherwise the parameter is marked if in range, and the host is flushed either way
    /// (the C++ calls `request_flush` for any index, in range or not, once not loading).
    /// Returns whether the host would be flushed; whether anything was marked is readable from [`Self::take`].
    pub fn note_param_changed(&self, index: usize, loading_state: bool) -> bool {
        if loading_state {
            return false;
        }
        if let Some(p) = self.pending.get(index) {
            p.store(true, std::sync::atomic::Ordering::Release);
        }
        true
    }

    /// Takes the marked indices (the C++ `sendPending`'s exchange loop), in order.
    pub fn take(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, p) in self.pending.iter().enumerate() {
            if p.swap(false, std::sync::atomic::Ordering::AcqRel) {
                out.push(i);
            }
        }
        out
    }
}

/// One parameter value event for the host's output queue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamEvent {
    pub param_id: u32,
    pub value: f64,
}

/// The value events of the marked parameters (`sendPending`), with the values `value_of` reads.
pub fn pending_events(pending: &PendingParams, mut value_of: impl FnMut(usize) -> f64) -> Vec<ParamEvent> {
    pending.take().into_iter().map(|i| ParamEvent { param_id: i as u32, value: value_of(i) }).collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Process
/// CLAP's process status values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessStatus {
    Continue,
    ContinueIfNotQuiet,
    Error,
}

/// Copies the main input to the output (or clears it) and returns the status. An instrument never copies: its
/// processor writes the output. The C++ requires a stereo output.
pub fn route_main(instrument: bool, frames: usize, input: Option<(&[f32], &[f32])>, out0: &mut [f32], out1: &mut [f32]) -> ProcessStatus {
    match input {
        Some((l, r)) => route_main_channels(instrument, frames, Some(&[l, r]), out0, out1),
        None => route_main_channels(instrument, frames, None, out0, out1),
    }
}

/// [`route_main`] with any channel count: an effect's main input channel `c` is the host's channel
/// `min(c, channel_count - 1)` in the C++ `process`, so a mono main input feeds both outputs. No usable
/// input channel clears the outputs instead, as a missing input port does.
pub fn route_main_channels(
    instrument: bool,
    frames: usize,
    input: Option<&[&[f32]]>,
    out0: &mut [f32],
    out1: &mut [f32],
) -> ProcessStatus {
    if out0.len() < frames || out1.len() < frames {
        return ProcessStatus::Error;
    }
    if instrument {
        return ProcessStatus::Continue;
    }
    match input {
        Some(channels) if !channels.is_empty() && channels.iter().all(|c| c.len() >= frames) => {
            for (out, c) in [out0, out1].into_iter().zip(0..2usize) {
                let source = &channels[c.min(channels.len() - 1)];
                out[..frames].copy_from_slice(&source[..frames]);
            }
        }
        _ => {
            out0[..frames].fill(0.0);
            out1[..frames].fill(0.0);
        }
    }
    ProcessStatus::ContinueIfNotQuiet
}

/// The `process` entry guard: CLAP is handed a stereo output port or the call is an error
/// (`audio_outputs_count == 0 || data32 == nullptr || channel_count < 2`).
pub fn process_output_usable(audio_outputs_count: u32, output_has_data: bool, output_channel_count: u32) -> bool {
    audio_outputs_count > 0 && output_has_data && output_channel_count >= 2
}

/// The status `process` returns for a usable or unusable output port: an instrument keeps running
/// (`CLAP_PROCESS_CONTINUE`), an effect reports `CONTINUE_IF_NOT_QUIET`.
pub fn process_status_for(instrument: bool, output_usable: bool) -> ProcessStatus {
    if !output_usable {
        ProcessStatus::Error
    } else if instrument {
        ProcessStatus::Continue
    } else {
        ProcessStatus::ContinueIfNotQuiet
    }
}

/// The side-chain branch of `process`: only an effect with more than two input channels, whose block
/// fits the side buffer sized in `activate`, processes with the side-chain copy.
pub fn use_side_chain(instrument: bool, total_input_channels: u32, frames: usize, side_buffer_frames: usize) -> bool {
    !instrument && total_input_channels > 2 && frames <= side_buffer_frames
}

/// Copies the host's side-chain port into the plugin's side buffer (a mono side input feeds both channels); with no
/// side input the buffer is cleared. The C++ does this only for an effect with more than two input channels.
pub fn route_side(frames: usize, side: Option<(&[f32], &[f32])>, side0: &mut [f32], side1: &mut [f32]) {
    let frames = frames.min(side0.len()).min(side1.len());
    match side {
        Some((l, r)) if l.len() >= frames && r.len() >= frames => {
            side0[..frames].copy_from_slice(&l[..frames]);
            side1[..frames].copy_from_slice(&r[..frames]);
        }
        Some((l, _)) if l.len() >= frames => {
            side0[..frames].copy_from_slice(&l[..frames]);
            side1[..frames].copy_from_slice(&l[..frames]);
        }
        _ => {
            side0[..frames].fill(0.0);
            side1[..frames].fill(0.0);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Extensions and ports (`extension()` in the C++ and the `activate` layout it implies)
/// `CLAP_INVALID_ID`.
pub const INVALID_ID: u32 = u32::MAX;
/// `CLAP_AUDIO_PORT_IS_MAIN` (`1 << 0`); a side-chain port does not carry it.
pub const AUDIO_PORT_IS_MAIN: u32 = 1 << 0;
/// `CLAP_PORT_STEREO`: the port type of every port here.
pub const PORT_STEREO: &str = "stereo";
/// `CLAP_NOTE_DIALECT_CLAP` (`1 << 0`).
pub const NOTE_DIALECT_CLAP: u32 = 1 << 0;
/// `CLAP_NOTE_DIALECT_MIDI` (`1 << 1`).
pub const NOTE_DIALECT_MIDI: u32 = 1 << 1;
/// `CLAP_PARAM_IS_AUTOMATABLE` (`1 << 5`): the flag of every parameter here.
pub const PARAM_IS_AUTOMATABLE: u32 = 1 << 5;
/// `CLAP_EXT_AUDIO_PORTS`.
pub const EXT_AUDIO_PORTS: &str = "clap.audio-ports";
/// `CLAP_EXT_NOTE_PORTS`.
pub const EXT_NOTE_PORTS: &str = "clap.note-ports";
/// `CLAP_EXT_PARAMS`.
pub const EXT_PARAMS: &str = "clap.params";
/// `CLAP_EXT_LATENCY`.
pub const EXT_LATENCY: &str = "clap.latency";
/// `CLAP_EXT_STATE`.
pub const EXT_STATE: &str = "clap.state";
/// `CLAP_EXT_GUI`.
pub const EXT_GUI: &str = "clap.gui";
/// `CLAP_EXT_TIMER_SUPPORT`.
pub const EXT_TIMER_SUPPORT: &str = "clap.timer-support";
/// `CLAP_PLUGIN_FACTORY_ID`: the one id the entry's `get_factory` answers.
pub const PLUGIN_FACTORY_ID: &str = "clap.plugin-factory";
/// `CLAP_WINDOW_API_WIN32`.
pub const WINDOW_API_WIN32: &str = "win32";
/// `CLAP_WINDOW_API_COCOA`.
pub const WINDOW_API_COCOA: &str = "cocoa";
/// `CLAP_WINDOW_API_X11`.
pub const WINDOW_API_X11: &str = "x11";

/// The plugin extensions `extension()` answers; anything else is `nullptr` in the C++.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extension {
    AudioPorts,
    NotePorts,
    Params,
    Latency,
    State,
    Gui,
    TimerSupport,
}

/// `extension(id)`: the extension of an id, or None for an unknown one.
pub fn extension_of(id: &str) -> Option<Extension> {
    Some(match id {
        EXT_AUDIO_PORTS => Extension::AudioPorts,
        EXT_NOTE_PORTS => Extension::NotePorts,
        EXT_PARAMS => Extension::Params,
        EXT_LATENCY => Extension::Latency,
        EXT_STATE => Extension::State,
        EXT_GUI => Extension::Gui,
        EXT_TIMER_SUPPORT => Extension::TimerSupport,
        _ => return None,
    })
}

/// The entry's `get_factory`: only `CLAP_PLUGIN_FACTORY_ID` names the factory.
pub fn entry_gets_factory(id: &str) -> bool {
    id == PLUGIN_FACTORY_ID
}

/// `nativeApi()`: the window api of the host OS (win32 / cocoa / x11).
pub fn native_window_api() -> &'static str {
    #[cfg(windows)]
    {
        WINDOW_API_WIN32
    }
    #[cfg(target_os = "macos")]
    {
        WINDOW_API_COCOA
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        WINDOW_API_X11
    }
}

/// The gui extension's `is_api_supported`: never floating, and only the native api.
pub fn gui_api_supported(api: &str, floating: bool, native_api: &str) -> bool {
    !floating && api == native_api
}

/// The gui extension's `get_preferred_api`: the native api, never floating.
pub fn gui_preferred_api(native_api: &'static str) -> (&'static str, bool) {
    (native_api, false)
}

/// One audio port as `audio_ports.get` reports it: always stereo, never in-place paired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioPortInfo {
    pub id: u32,
    pub name: &'static str,
    pub flags: u32,
    pub channel_count: u32,
    pub port_type: &'static str,
    pub in_place_pair: u32,
}

/// `audio_ports.count`: an effect has its main input and a side-chain input; an instrument none.
/// Every plugin has one output.
pub fn audio_port_count(instrument: bool, is_input: bool) -> u32 {
    if !is_input {
        1
    } else if instrument {
        0
    } else {
        2
    }
}

/// `audio_ports.get`: None past the count. The side-chain (input 1) is "Sidechain", id 2, and is not main.
pub fn audio_port_info(instrument: bool, index: u32, is_input: bool) -> Option<AudioPortInfo> {
    if index >= audio_port_count(instrument, is_input) {
        return None;
    }
    let sidechain = is_input && index == 1;
    Some(AudioPortInfo {
        id: if sidechain { 2 } else if is_input { 0 } else { 1 },
        name: if sidechain { "Sidechain" } else if is_input { "Input" } else { "Output" },
        flags: if sidechain { 0 } else { AUDIO_PORT_IS_MAIN },
        channel_count: 2,
        port_type: PORT_STEREO,
        in_place_pair: INVALID_ID,
    })
}

/// One note port as `note_ports.get` reports it: CLAP and MIDI dialects, CLAP preferred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotePortInfo {
    pub name: &'static str,
    pub supported_dialects: u32,
    pub preferred_dialect: u32,
}

/// `note_ports.count`: only an instrument has a note input.
pub fn note_port_count(instrument: bool, is_input: bool) -> u32 {
    if is_input && instrument { 1 } else { 0 }
}

/// `note_ports.get`: index 0 of an instrument's input, and nothing else.
pub fn note_port_info(instrument: bool, index: u32, is_input: bool) -> Option<NotePortInfo> {
    if index != 0 || !is_input || !instrument {
        return None;
    }
    Some(NotePortInfo {
        name: "Notes",
        supported_dialects: NOTE_DIALECT_CLAP | NOTE_DIALECT_MIDI,
        preferred_dialect: NOTE_DIALECT_CLAP,
    })
}

/// One parameter as `params.get_info` reports it: id is its index, automatable, normalised 0..1 range.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    pub flags: u32,
    pub min_value: f64,
    pub max_value: f64,
    pub default_value: f64,
}

/// `params.get_info`: None for an index at or past the parameter count.
pub fn param_info(index: usize, name: &str, default_value: f64, parameter_count: usize) -> Option<ParamInfo> {
    if index >= parameter_count {
        return None;
    }
    Some(ParamInfo {
        id: index as u32,
        // the C++ copies into `clap_param_info_t.name[256]` (`CLAP_NAME_SIZE`) with the NUL: at most
        // 255 bytes survive, never splitting a character
        name: name.chars().take_while({ let mut used = 0usize; move |c| { used += c.len_utf8(); used <= 255 } }).collect(),
        flags: PARAM_IS_AUTOMATABLE,
        min_value: 0.0,
        max_value: 1.0,
        default_value,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Transport
/// `CLAP_BEATTIME_FACTOR`: beat times are Q31 fixed point.
pub const BEATTIME_FACTOR: f64 = (1i64 << 31) as f64;

/// The host's transport flags and values (the C++ `clap_event_transport_t`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    pub has_tempo: bool,
    pub tempo: f64,
    pub has_beats_timeline: bool,
    /// Q31 fixed point
    pub song_pos_beats: i64,
    pub is_playing: bool,
}

/// The play head JUCE sees (the C++ `PlayHead::getPosition`): None without a transport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionInfo {
    pub bpm: Option<f64>,
    pub ppq: Option<f64>,
    pub playing: bool,
}

pub fn position_info(transport: Option<&Transport>) -> Option<PositionInfo> {
    let t = transport?;
    Some(PositionInfo {
        bpm: t.has_tempo.then_some(t.tempo),
        ppq: t.has_beats_timeline.then_some(t.song_pos_beats as f64 / BEATTIME_FACTOR),
        playing: t.is_playing,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// The factory
/// The CLAP plugin factory over the catalog (`clap_plugin_factory_t` in the C++): the entry count, a descriptor per
/// index, and making the processor of an id behind the [`AudioProcessorHost`] trait.
pub struct ClapFactory<H: AudioProcessorHost> {
    host: H,
}

impl<H: AudioProcessorHost> ClapFactory<H> {
    pub fn new(host: H) -> Self {
        Self { host }
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    /// `get_plugin_count`.
    pub fn count(&self) -> usize {
        catalog().map(<[Entry]>::len).unwrap_or(0)
    }

    /// `get_plugin_descriptor`.
    pub fn descriptor_at(&self, index: usize) -> Option<Descriptor> {
        catalog().ok()?.get(index).map(descriptor)
    }

    /// The index and descriptor of a plugin id.
    pub fn descriptor_for_id(&self, id: &str) -> Option<(usize, Descriptor)> {
        let index = find_by_id(id)?;
        Some((index, self.descriptor_at(index)?))
    }

    /// `create_plugin`: the processor of the catalog entry `id`, made by the host, or None for an unknown id.
    pub fn create_plugin(&self, id: &str) -> Option<(usize, H::Processor)> {
        let index = find_by_id(id)?;
        Some((index, self.host.make_processor_at(index)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestHost(std::cell::RefCell<Vec<usize>>);
    impl AudioProcessorHost for TestHost {
        type Processor = usize;
        fn make_processor_at(&self, catalog_index: usize) -> usize {
            self.0.borrow_mut().push(catalog_index);
            catalog_index * 2
        }
    }


    fn entry(name: &str) -> &'static Entry {
        catalog().unwrap().iter().find(|e| e.name == name).unwrap()
    }

    #[test]
    fn the_factory_makes_the_processor_behind_the_host_trait() {
        let entries = catalog().unwrap();
        let factory = ClapFactory::new(TestHost(std::cell::RefCell::new(Vec::new())));
        assert_eq!(factory.count(), entries.len());
        assert_eq!(factory.descriptor_at(0).unwrap().name, entries[0].name);
        assert!(factory.descriptor_at(entries.len()).is_none());

        let id = entries[3].clap_id.clone();
        let (index, descriptor) = factory.descriptor_for_id(&id).unwrap();
        assert_eq!(index, 3);
        assert_eq!(descriptor.id, id);

        let (index, processor) = factory.create_plugin(&id).unwrap();
        assert_eq!((index, processor), (3, 6));
        assert_eq!(*factory.host().0.borrow(), vec![3]);
        assert!(factory.create_plugin("com.ka1-s.lynx.nope").is_none());
        assert!(factory.descriptor_for_id("nope").is_none());
    }

    #[test]
    fn descriptors_come_from_the_catalog() {
        let all = descriptors();
        assert_eq!(all.len(), catalog().unwrap().len());
        let eq = descriptor(entry("LYNX Facet EQ"));
        assert_eq!(eq.id, entry("LYNX Facet EQ").clap_id);
        assert_eq!(eq.vendor, "Ka1-S");
        assert_eq!(eq.version, VERSION);
        assert!(eq.features.contains(&FEATURE_EQUALIZER) && eq.features.contains(&FEATURE_STEREO));
        assert_eq!(find_by_id(&eq.id), Some(0));
        assert_eq!(find_by_id("nope"), None);
    }

    #[test]
    fn features_name_the_kind_and_what_it_does() {
        assert_eq!(features_of(entry("LYNX Facet EQ")), vec![FEATURE_AUDIO_EFFECT, FEATURE_EQUALIZER, FEATURE_STEREO]);
        assert_eq!(features_of(entry("LYNX Apex Limiter")), vec![FEATURE_AUDIO_EFFECT, FEATURE_LIMITER, FEATURE_MASTERING, FEATURE_STEREO]);
        assert_eq!(features_of(entry("LYNX Sentry Gate")), vec![FEATURE_AUDIO_EFFECT, FEATURE_GATE, FEATURE_EXPANDER, FEATURE_STEREO]);
        assert_eq!(features_of(entry("LYNX FM10")), vec![FEATURE_INSTRUMENT, FEATURE_SYNTHESIZER, FEATURE_STEREO]);
        // every entry starts with its main kind and ends with stereo
        for e in catalog().unwrap() {
            let f = features_of(e);
            assert_eq!(f[0], if e.instrument { FEATURE_INSTRUMENT } else { FEATURE_AUDIO_EFFECT });
            assert_eq!(*f.last().unwrap(), FEATURE_STEREO);
        }
    }

    #[test]
    fn events_translate_into_processor_actions() {
        assert_eq!(take_event(&Event::ParamValue { param_id: 2, value: 2.0 }, 3), Some(Taken::Param { id: 2, value: 1.0 }));
        assert_eq!(take_event(&Event::ParamValue { param_id: 2, value: -1.0 }, 3), Some(Taken::Param { id: 2, value: 0.0 }));
        assert_eq!(take_event(&Event::ParamValue { param_id: 3, value: 0.5 }, 3), None); // out of range
        assert_eq!(
            take_event(&Event::NoteOn { time: 4, channel: 0, key: 60, velocity: 0.5 }, 0),
            Some(Taken::NoteOn { time: 4, channel: 1, key: 60, velocity: 0.5 })
        );
        assert_eq!(
            take_event(&Event::NoteOff { time: 5, channel: 20, key: 61, velocity: 0.25 }, 0),
            Some(Taken::NoteOff { time: 5, channel: 16, key: 61, velocity: 0.25 })
        );
        assert_eq!(
            take_event(&Event::NoteChoke { time: 5, channel: 1, key: 62, velocity: 0.0 }, 0),
            Some(Taken::NoteOff { time: 5, channel: 2, key: 62, velocity: 0.0 })
        );
        assert_eq!(take_event(&Event::Midi { time: 3, data: [0x90, 60, 100] }, 0), Some(Taken::Midi { time: 3, data: [0x90, 60, 100] }));
        assert_eq!(take_event(&Event::Other, 3), None);
    }

    #[test]
    fn pending_parameters_are_taken_once() {
        let mut p = PendingParams::new(4);
        assert_eq!(p.len(), 4);
        p.mark(1);
        p.mark(3);
        p.mark(9); // ignored
        assert_eq!(p.take(), vec![1, 3]);
        assert!(p.take().is_empty());
        p.mark(0);
        let events = pending_events(&p, |i| i as f64 / 10.0);
        assert_eq!(events, vec![ParamEvent { param_id: 0, value: 0.0 }]);
        assert!(pending_events(&p, |_| 0.0).is_empty());
    }

    #[test]
    fn audio_routing_copies_clears_and_reports() {
        let input = ([0.5f32, -0.5, 0.25], [0.1f32, 0.2, 0.3]);
        let mut l = [9.0f32; 3];
        let mut r = [9.0f32; 3];
        assert_eq!(route_main(false, 3, Some((&input.0, &input.1)), &mut l, &mut r), ProcessStatus::ContinueIfNotQuiet);
        assert_eq!(l, [0.5, -0.5, 0.25]);
        assert_eq!(r, [0.1, 0.2, 0.3]);
        // an effect with no input plays silence
        let mut l = [9.0f32; 2];
        let mut r = [9.0f32; 2];
        assert_eq!(route_main(false, 2, None, &mut l, &mut r), ProcessStatus::ContinueIfNotQuiet);
        assert_eq!((l, r), ([0.0; 2], [0.0; 2]));
        // an instrument leaves the output to its processor
        let mut l = [9.0f32; 2];
        assert_eq!(route_main(true, 2, Some((&input.0, &input.1)), &mut l, &mut r), ProcessStatus::Continue);
        assert_eq!(l, [9.0; 2]);
        // a short output buffer is an error
        assert_eq!(route_main(false, 8, None, &mut l, &mut r), ProcessStatus::Error);

        let mut s0 = [9.0f32; 2];
        let mut s1 = [9.0f32; 2];
        route_side(2, Some((&[1.0, 2.0], &[3.0, 4.0])), &mut s0, &mut s1);
        assert_eq!((s0, s1), ([1.0, 2.0], [3.0, 4.0]));
        // a mono side input feeds both channels
        route_side(2, Some((&[5.0, 6.0], &[])), &mut s0, &mut s1);
        assert_eq!((s0, s1), ([5.0, 6.0], [5.0, 6.0]));
        // no side input: cleared
        route_side(2, None, &mut s0, &mut s1);
        assert_eq!((s0, s1), ([0.0; 2], [0.0; 2]));
    }

    #[test]
    fn the_playhead_reads_the_transport() {
        assert_eq!(position_info(None), None);
        let t = Transport {
            has_tempo: true,
            tempo: 140.0,
            has_beats_timeline: true,
            song_pos_beats: (1i64 << 31) * 2 + (1i64 << 30), // 2.5 beats
            is_playing: true,
        };
        let p = position_info(Some(&t)).unwrap();
        assert_eq!(p.bpm, Some(140.0));
        assert_eq!(p.ppq, Some(2.5));
        assert!(p.playing);
        let empty = Transport::default();
        let p = position_info(Some(&empty)).unwrap();
        assert_eq!((p.bpm, p.ppq, p.playing), (None, None, false));
    }

    #[test]
    fn extensions_are_the_seven_the_bridge_answers() {
        assert_eq!(extension_of(EXT_AUDIO_PORTS), Some(Extension::AudioPorts));
        assert_eq!(extension_of(EXT_NOTE_PORTS), Some(Extension::NotePorts));
        assert_eq!(extension_of(EXT_PARAMS), Some(Extension::Params));
        assert_eq!(extension_of(EXT_LATENCY), Some(Extension::Latency));
        assert_eq!(extension_of(EXT_STATE), Some(Extension::State));
        assert_eq!(extension_of(EXT_GUI), Some(Extension::Gui));
        assert_eq!(extension_of(EXT_TIMER_SUPPORT), Some(Extension::TimerSupport));
        assert_eq!(extension_of("clap.audio-ports-config"), None);
        assert_eq!(extension_of(""), None);
        assert!(entry_gets_factory(PLUGIN_FACTORY_ID));
        assert!(!entry_gets_factory(EXT_GUI));
        // the gui answers only its own OS's api, never floating
        assert!(gui_api_supported(WINDOW_API_X11, false, WINDOW_API_X11));
        assert!(!gui_api_supported(WINDOW_API_X11, true, WINDOW_API_X11));
        assert!(!gui_api_supported(WINDOW_API_COCOA, false, WINDOW_API_X11));
        assert_eq!(gui_preferred_api(WINDOW_API_X11), (WINDOW_API_X11, false));
        assert!(matches!(native_window_api(), WINDOW_API_WIN32 | WINDOW_API_COCOA | WINDOW_API_X11));
    }

    #[test]
    fn audio_ports_are_main_sidechain_and_output() {
        // an effect: Input (main) + Sidechain in, Output out; an instrument: Output only (activate)
        assert_eq!(audio_port_count(false, true), 2);
        assert_eq!(audio_port_count(false, false), 1);
        assert_eq!(audio_port_count(true, true), 0);
        assert_eq!(audio_port_count(true, false), 1);
        let main = audio_port_info(false, 0, true).unwrap();
        assert_eq!((main.id, main.name, main.flags, main.channel_count, main.port_type, main.in_place_pair),
                   (0, "Input", AUDIO_PORT_IS_MAIN, 2, PORT_STEREO, INVALID_ID));
        let side = audio_port_info(false, 1, true).unwrap();
        assert_eq!((side.id, side.name, side.flags), (2, "Sidechain", 0));
        let out = audio_port_info(false, 0, false).unwrap();
        assert_eq!((out.id, out.name, out.flags), (1, "Output", AUDIO_PORT_IS_MAIN));
        assert_eq!(audio_port_info(true, 0, false).unwrap().name, "Output");
        assert_eq!(audio_port_info(false, 2, true), None);
        assert_eq!(audio_port_info(false, 1, false), None);
        assert_eq!(audio_port_info(true, 0, true), None);
    }

    #[test]
    fn note_ports_exist_only_for_instruments() {
        assert_eq!(note_port_count(true, true), 1);
        assert_eq!(note_port_count(true, false), 0);
        assert_eq!(note_port_count(false, true), 0);
        let notes = note_port_info(true, 0, true).unwrap();
        assert_eq!(notes.name, "Notes");
        assert_eq!(notes.supported_dialects, NOTE_DIALECT_CLAP | NOTE_DIALECT_MIDI);
        assert_eq!(notes.preferred_dialect, NOTE_DIALECT_CLAP);
        assert_eq!(note_port_info(true, 1, true), None);
        assert_eq!(note_port_info(true, 0, false), None);
        assert_eq!(note_port_info(false, 0, true), None);
    }

    #[test]
    fn param_info_is_normalised_automatable_and_bounded() {
        let info = param_info(2, "Volume", 0.75, 4).unwrap();
        assert_eq!((info.id, info.name.as_str(), info.flags, info.min_value, info.max_value, info.default_value),
                   (2, "Volume", PARAM_IS_AUTOMATABLE, 0.0, 1.0, 0.75));
        assert_eq!(param_info(4, "Volume", 0.75, 4), None);
        assert_eq!(param_info(0, "Volume", 0.75, 0), None);
        // the name buffer holds 255 characters plus the NUL
        assert_eq!(param_info(0, &"x".repeat(300), 0.0, 1).unwrap().name.len(), 255);
    }

    #[test]
    fn process_guard_status_and_sidechain_branch_match_the_cpp() {
        assert!(process_output_usable(1, true, 2));
        assert!(!process_output_usable(0, true, 2));
        assert!(!process_output_usable(1, false, 2));
        assert!(!process_output_usable(1, true, 1));
        assert!(process_output_usable(1, true, 5));
        assert_eq!(process_status_for(true, false), ProcessStatus::Error);
        assert_eq!(process_status_for(false, false), ProcessStatus::Error);
        assert_eq!(process_status_for(true, true), ProcessStatus::Continue);
        assert_eq!(process_status_for(false, true), ProcessStatus::ContinueIfNotQuiet);
        // side-chain: effect only, more than two input channels, block fits the side buffer
        assert!(use_side_chain(false, 3, 128, 128));
        assert!(use_side_chain(false, 4, 64, 128));
        assert!(!use_side_chain(false, 2, 128, 128));
        assert!(!use_side_chain(true, 4, 128, 128));
        assert!(!use_side_chain(false, 3, 129, 128));
    }

    #[test]
    fn mono_main_input_feeds_both_outputs() {
        let mut l = [9.0f32; 2];
        let mut r = [9.0f32; 2];
        let mono: [&[f32]; 1] = [&[1.0, 2.0]];
        assert_eq!(route_main_channels(false, 2, Some(&mono), &mut l, &mut r), ProcessStatus::ContinueIfNotQuiet);
        assert_eq!((l, r), ([1.0, 2.0], [1.0, 2.0]));
        // three input channels: the first two channels reach the stereo output
        let mut l = [9.0f32; 2];
        let mut r = [9.0f32; 2];
        let tri: [&[f32]; 3] = [&[1.0, 2.0], &[3.0, 4.0], &[5.0, 6.0]];
        route_main_channels(false, 2, Some(&tri), &mut l, &mut r);
        assert_eq!((l, r), ([1.0, 2.0], [3.0, 4.0]));
        // no channel at all plays silence, as a missing input port does
        let mut l = [9.0f32; 2];
        let mut r = [9.0f32; 2];
        let none: [&[f32]; 0] = [];
        route_main_channels(false, 2, Some(&none), &mut l, &mut r);
        assert_eq!((l, r), ([0.0; 2], [0.0; 2]));
        // an instrument keeps the output, a short output is an error either way
        assert_eq!(route_main_channels(true, 2, Some(&mono), &mut l, &mut r), ProcessStatus::Continue);
        assert_eq!(route_main_channels(false, 3, Some(&mono), &mut l, &mut r), ProcessStatus::Error);
    }

    #[test]
    fn param_changes_are_suppressed_while_loading_state() {
        let mut p = PendingParams::new(3);
        // while loading, the processor-to-host change is dropped entirely (no mark, no flush)
        assert!(!p.note_param_changed(1, true));
        assert!(p.take().is_empty());
        assert!(p.note_param_changed(1, false));
        assert_eq!(p.take(), vec![1]);
        // out of range marks nothing, but the C++ still flushes the host once not loading
        assert!(p.note_param_changed(7, false));
        assert!(p.take().is_empty());
    }

    #[test]
    fn descriptor_fields_match_descriptor_of() {
        // CLAP_VERSION_INIT (third_party/clap version.h) and LYNX_EXPORT_VERSION (the CMake
        // project version, 0.1.34) are the exact values `descriptorOf` writes.
        assert_eq!((CLAP_VERSION_MAJOR, CLAP_VERSION_MINOR, CLAP_VERSION_REVISION), (1, 2, 2));
        let d = descriptor(entry("LYNX Facet EQ"));
        assert_eq!(d.name, "LYNX Facet EQ");
        assert_eq!(d.vendor, "Ka1-S");
        assert_eq!(d.url, "https://lynx-share.com");
        assert_eq!(d.manual_url, "");
        assert_eq!(d.support_url, "");
        assert_eq!(d.version, "0.1.34");
        assert_eq!(d.description, "LYNX SHARE plugin");
    }

    #[test]
    fn feature_lists_match_the_cpp_switch_for_every_kind() {
        // the full `featuresOf` switch (ClapEntry.cpp), one catalog entry per arm
        let fx = |what: &[&'static str]| -> Vec<&'static str> {
            let mut v = vec![FEATURE_AUDIO_EFFECT];
            v.extend_from_slice(what);
            v.push(FEATURE_STEREO);
            v
        };
        let cases: &[(&str, Vec<&str>)] = &[
            ("LYNX Facet EQ", fx(&[FEATURE_EQUALIZER])),
            ("LYNX Aether", fx(&[FEATURE_EQUALIZER, FEATURE_DISTORTION])),
            ("LYNX Apex Limiter", fx(&[FEATURE_LIMITER, FEATURE_MASTERING])),
            ("LYNX Crest Compressor", fx(&[FEATURE_COMPRESSOR])),
            ("LYNX Prism Multiband", fx(&[FEATURE_COMPRESSOR])),
            ("LYNX Glow Leveler", fx(&[FEATURE_COMPRESSOR])),
            ("LYNX Sentry Gate", fx(&[FEATURE_GATE, FEATURE_EXPANDER])),
            ("LYNX Hush De-esser", fx(&[FEATURE_DEESSER])),
            ("LYNX Ridge Strip", fx(&[FEATURE_MIXING, FEATURE_EQUALIZER, FEATURE_COMPRESSOR])),
            ("LYNX Kiln Channel", fx(&[FEATURE_MIXING, FEATURE_EQUALIZER, FEATURE_COMPRESSOR])),
            ("LYNX Fret Channel", fx(&[FEATURE_MIXING, FEATURE_EQUALIZER, FEATURE_COMPRESSOR])),
            ("LYNX Shell Channel", fx(&[FEATURE_MIXING, FEATURE_EQUALIZER, FEATURE_COMPRESSOR])),
            ("LYNX Ember Saturator", fx(&[FEATURE_DISTORTION])),
            ("LYNX Epoch Verb", fx(&[FEATURE_REVERB])),
            ("LYNX Atrium", fx(&[FEATURE_REVERB])),
            ("LYNX Foil Plate", fx(&[FEATURE_REVERB])),
            ("LYNX Nebula", fx(&[FEATURE_REVERB])),
            ("LYNX Halo", fx(&[FEATURE_REVERB])),
            ("LYNX Horizon", fx(&[FEATURE_REVERB, FEATURE_DELAY])),
            ("LYNX Echoform", fx(&[FEATURE_DELAY])),
            ("LYNX Spiral Echo", fx(&[FEATURE_DELAY])),
            ("LYNX Lattice Mod", fx(&[FEATURE_DELAY, FEATURE_CHORUS])),
            ("LYNX Orbit", fx(&[FEATURE_CHORUS, FEATURE_FLANGER])),
            ("LYNX Tune", fx(&[FEATURE_PITCH_CORRECTION])),
            ("LYNX Voice Shift", fx(&[FEATURE_PITCH_SHIFTER])),
            ("LYNX Gemini Doubler", fx(&[FEATURE_CHORUS])),
            ("LYNX Quell Denoiser", fx(&[FEATURE_RESTORATION])),
            ("LYNX Strike Shaper", fx(&[FEATURE_TRANSIENT_SHAPER])),
            ("LYNX Anvil Bus", fx(&[FEATURE_DISTORTION, FEATURE_COMPRESSOR, FEATURE_MIXING])),
            ("LYNX Corrode", fx(&[FEATURE_DISTORTION, FEATURE_DELAY])),
            ("LYNX Soundboard", fx(&[FEATURE_FILTER])),
            ("LYNX Platter", fx(&[FEATURE_DISTORTION])),
            ("LYNX Timeprism", fx(&[FEATURE_DELAY, FEATURE_GLITCH])),
            ("LYNX Chimefield", fx(&[FEATURE_FILTER])),
            ("LYNX Diptych", fx(&[FEATURE_CHORUS])),
        ];
        for (name, want) in cases {
            assert_eq!(&features_of(entry(name)), want, "{name}");
        }
        // every built instrument gets the instrument list, whatever its synth
        for e in catalog().unwrap() {
            if e.instrument {
                assert_eq!(features_of(e), vec![FEATURE_INSTRUMENT, FEATURE_SYNTHESIZER, FEATURE_STEREO], "{}", e.name);
            }
        }
    }

    #[test]
    fn catalog_identities_are_unique_and_lynx_named() {
        // tests/PluginExport180bTests.inc `pluginexport188b_catalog_identities_are_unique_and_lynx_named`
        use std::collections::HashSet;
        let entries = catalog().unwrap();
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        let mut effects: Vec<EffectKind> = Vec::new();
        let mut instruments = 0;
        for e in entries {
            assert!(names.insert(e.name.as_str()), "duplicate name {}", e.name);
            assert!(ids.insert(e.clap_id.as_str()), "duplicate id {}", e.clap_id);
            assert!(e.name.starts_with("LYNX "), "{}", e.name);
            assert!(e.clap_id.starts_with("com.ka1-s.lynx."), "{}", e.clap_id);
            for banned in ["Fruity", "FL ", "Image-Line", "Gross Beat", "Maximus", "Sytrus", "Harmor"] {
                assert!(!e.name.contains(banned), "{} contains {banned}", e.name);
            }
            if e.instrument {
                instruments += 1;
            } else {
                let kind = e.effect.unwrap();
                assert!(!effects.contains(&kind), "duplicate effect for {}", e.name);
                effects.push(kind);
            }
        }
        // every LYNX-named effect is in the CLAP (option C), exactly once
        for kind in [
            EffectKind::FacetEq, EffectKind::ApexLimiter, EffectKind::RidgeStrip, EffectKind::GlowLeveler,
            EffectKind::HushDeEsser, EffectKind::Aether, EffectKind::Ember, EffectKind::LynxTune,
            EffectKind::EpochVerb, EffectKind::Atrium, EffectKind::FoilPlate, EffectKind::Nebula,
            EffectKind::Halo, EffectKind::Horizon, EffectKind::Echoform, EffectKind::SpiralEcho,
            EffectKind::Orbit, EffectKind::LatticeMod, EffectKind::CrestCompressor,
            EffectKind::PrismMultiband, EffectKind::SentryGate, EffectKind::QuellDenoiser,
            EffectKind::GeminiDoubler, EffectKind::VoiceShift, EffectKind::KilnChannel,
            EffectKind::FretChannel, EffectKind::ShellChannel,
        ] {
            assert!(effects.contains(&kind), "missing {kind:?}");
        }
        assert!(instruments >= 1);
    }

    #[test]
    fn event_edges_match_jlimit_and_the_byte_layer() {
        // JUCE jlimit passes NaN through; a parameter NaN therefore reaches the processor as NaN
        match take_event(&Event::ParamValue { param_id: 0, value: f64::NAN }, 1) {
            Some(Taken::Param { id: 0, value }) => assert!(value.is_nan()),
            other => panic!("expected NaN param, got {other:?}"),
        }
        // infinities clamp to the range ends
        assert_eq!(take_event(&Event::ParamValue { param_id: 0, value: f64::INFINITY }, 1), Some(Taken::Param { id: 0, value: 1.0 }));
        assert_eq!(take_event(&Event::ParamValue { param_id: 0, value: f64::NEG_INFINITY }, 1), Some(Taken::Param { id: 0, value: 0.0 }));
        // note keys are clamped to the MIDI byte range at this layer, velocity passes through unclamped
        // (the C++ casts both to the JUCE call's float/int arguments)
        assert_eq!(
            take_event(&Event::NoteOn { time: 0, channel: 15, key: 200, velocity: 1.5 }, 0),
            Some(Taken::NoteOn { time: 0, channel: 16, key: 127, velocity: 1.5 })
        );
        assert_eq!(
            take_event(&Event::NoteOn { time: 0, channel: 9, key: 127, velocity: 0.0 }, 0),
            Some(Taken::NoteOn { time: 0, channel: 10, key: 127, velocity: 0.0 })
        );
    }

    #[test]
    fn param_info_name_is_capped_at_255_bytes() {
        assert_eq!(param_info(0, &"x".repeat(300), 0.0, 1).unwrap().name.len(), 255);
        // 'ü' is 2 bytes: 127 fit in 255 bytes (254), the 128th would split past the cap
        let name = param_info(0, &"ü".repeat(200), 0.0, 1).unwrap().name;
        assert_eq!((name.chars().count(), name.len()), (127, 254));
        assert_eq!(param_info(0, "Volume", 0.0, 1).unwrap().name, "Volume");
    }
}
