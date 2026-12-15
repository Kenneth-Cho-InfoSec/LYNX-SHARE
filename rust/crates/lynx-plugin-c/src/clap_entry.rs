//! Port of `src/plugin/ClapEntry.cpp` (round 180b): LYNX's plugins as CLAP, one module holding every catalog entry.
//! JUCE has no CLAP client, so the C++ is a small bridge from the CLAP ABI to a `juce::AudioProcessor`; the C ABI
//! structs and the JUCE adapter are the host/glue layer.
//!
//! What is independent of them is here: the descriptors and their feature lists, the plugin factory and module
//! entry, the event translation, the pending-parameter notifications, the audio buffer routing and the transport.
//! 32-bit float audio, as in the C++.

use lynx_core::song::EffectKind;
use lynx_platform::export_catalog::{catalog, Entry};

pub const CLAP_VERSION_MAJOR: u32 = 1;
pub const CLAP_VERSION_MINOR: u32 = 2;
pub const CLAP_VERSION_REVISION: u32 = 6;

/// `CLAP_PLUGIN_FACTORY_ID`
pub const PLUGIN_FACTORY_ID: &str = "clap.plugin-factory";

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

pub const VENDOR: &str = "Ka1-S";
pub const URL: &str = "https://lynx-share.com";
pub const DESCRIPTION: &str = "LYNX SHARE plugin";
/// `LYNX_EXPORT_VERSION`: the identity of every build (the build sets it; plugins.def carries no version).
pub const VERSION: &str = "0.1.0";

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
                Some(Taken::Param { id: param_id, value: value.clamp(0.0, 1.0) as f32 })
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
/// processor writes the output. The C++ requires a stereo output and copies channel `min(c, channels - 1)` per
/// output, so a mono input feeds both outputs (`ClapEntry.cpp` process()).
pub fn route_main(instrument: bool, frames: usize, input: Option<(&[f32], &[f32])>, out0: &mut [f32], out1: &mut [f32]) -> ProcessStatus {
    if out0.len() < frames || out1.len() < frames {
        return ProcessStatus::Error;
    }
    if instrument {
        return ProcessStatus::Continue;
    }
    match input {
        Some((l, r)) if l.len() >= frames && r.len() >= frames => {
            out0[..frames].copy_from_slice(&l[..frames]);
            out1[..frames].copy_from_slice(&r[..frames]);
        }
        Some((l, _)) if l.len() >= frames => {
            // a mono input is copied to both outputs
            out0[..frames].copy_from_slice(&l[..frames]);
            out1[..frames].copy_from_slice(&l[..frames]);
        }
        _ => {
            out0[..frames].fill(0.0);
            out1[..frames].fill(0.0);
        }
    }
    ProcessStatus::ContinueIfNotQuiet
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

/// The audio port a host sees: an effect has Input (main) and Sidechain in, an instrument none; both have one Output.
/// `index` is the port number, `is_input` the direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioPort {
    pub id: u32,
    pub name: &'static str,
    /// `CLAP_AUDIO_PORT_IS_MAIN` (1) for a main port, 0 for the side-chain
    pub flags: u32,
    pub channels: u32,
    pub stereo: bool,
    /// `CLAP_INVALID_ID`: no in-place pair
    pub in_place_pair: u32,
}

/// `CLAP_AUDIO_PORT_IS_MAIN`
pub const AUDIO_PORT_IS_MAIN: u32 = 1 << 0;
/// `CLAP_INVALID_ID`
pub const INVALID_ID: u32 = u32::MAX;

pub fn audio_port_count(instrument: bool, is_input: bool) -> u32 {
    if !is_input {
        1
    } else if instrument {
        0
    } else {
        2
    }
}

pub fn audio_port(instrument: bool, index: u32, is_input: bool) -> Option<AudioPort> {
    if index >= audio_port_count(instrument, is_input) {
        return None;
    }
    let sidechain = is_input && index == 1;
    Some(AudioPort {
        id: if sidechain { 2 } else if is_input { 0 } else { 1 },
        name: if sidechain { "Sidechain" } else if is_input { "Input" } else { "Output" },
        flags: if sidechain { 0 } else { AUDIO_PORT_IS_MAIN },
        channels: 2,
        stereo: true,
        in_place_pair: INVALID_ID,
    })
}

/// The note port: an instrument has one input ("Notes"), nothing else.
pub fn note_port_count(instrument: bool, is_input: bool) -> u32 {
    if is_input && instrument { 1 } else { 0 }
}

/// `CLAP_NOTE_DIALECT_CLAP`
pub const NOTE_DIALECT_CLAP: u32 = 1 << 0;
/// `CLAP_NOTE_DIALECT_MIDI`
pub const NOTE_DIALECT_MIDI: u32 = 1 << 1;

/// The note port a host sees (`notePorts::get`): "Notes", CLAP and MIDI dialects supported, CLAP preferred. Only
/// an instrument's input port 0 exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotePort {
    pub name: &'static str,
    pub supported_dialects: u32,
    pub preferred_dialect: u32,
}

pub fn note_port(instrument: bool, index: u32, is_input: bool) -> Option<NotePort> {
    if index != 0 || !is_input || !instrument {
        return None;
    }
    Some(NotePort {
        name: "Notes",
        supported_dialects: NOTE_DIALECT_CLAP | NOTE_DIALECT_MIDI,
        preferred_dialect: NOTE_DIALECT_CLAP,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Extensions, parameters and GUI (the C++ `extension()` dispatch and the params / gui extension tables)
/// The extension ids the bridge answers (`CLAP_EXT_*`): audio ports, note ports, params, latency, state, GUI and
/// timer support — nothing else.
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

pub const EXT_AUDIO_PORTS: &str = "clap.audio-ports";
pub const EXT_NOTE_PORTS: &str = "clap.note-ports";
pub const EXT_PARAMS: &str = "clap.params";
pub const EXT_LATENCY: &str = "clap.latency";
pub const EXT_STATE: &str = "clap.state";
pub const EXT_GUI: &str = "clap.gui";
pub const EXT_TIMER_SUPPORT: &str = "clap.timer-support";

/// `ClapPlugin::extension`: the extension table for `id`, or None for another id.
pub fn extension_for(id: &str) -> Option<Extension> {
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

/// Truncates to at most `max` bytes on a char boundary (JUCE's `copyToUTF8` into a fixed buffer).
fn truncate_bytes(text: &str, max: usize) -> String {
    let mut out = text.to_string();
    while out.len() > max {
        out.pop();
    }
    out
}

/// `CLAP_PARAM_IS_AUTOMATABLE`
pub const PARAM_IS_AUTOMATABLE: u32 = 1 << 5;

/// One parameter as the host sees it (`paramsExt::count`/`get_info`): its index is its id, automatable, 0…1, the
/// processor's default. The name fits the 256-byte CLAP buffer (255 bytes). None past the last parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    pub flags: u32,
    pub min_value: f64,
    pub max_value: f64,
    pub default_value: f64,
}

pub fn param_info(index: u32, parameter_count: usize, name: &str, default_value: f64) -> Option<ParamInfo> {
    if index as usize >= parameter_count {
        return None;
    }
    Some(ParamInfo {
        id: index,
        name: truncate_bytes(name, 255),
        flags: PARAM_IS_AUTOMATABLE,
        min_value: 0.0,
        max_value: 1.0,
        default_value,
    })
}

/// `paramsExt::value`: the parameter's current value, or None for an out-of-range id.
pub fn param_value_at(parameter_count: usize, id: u32, value_of: impl Fn(usize) -> f64) -> Option<f64> {
    if id as usize >= parameter_count {
        return None;
    }
    Some(value_of(id as usize))
}

/// `paramsExt::value_to_text`: the parameter's text for `value` (the C++ casts to float first), truncated to the
/// host's buffer (`size` bytes including the terminator). None for an out-of-range id.
pub fn param_text(parameter_count: usize, id: u32, value: f64, size: u32, text_of: impl Fn(f32) -> String) -> Option<String> {
    if id as usize >= parameter_count {
        return None;
    }
    Some(truncate_bytes(&text_of(value as f32), size.saturating_sub(1) as usize))
}

/// `paramsExt::text_to_value`: the value the parameter reads from `text`. None for an out-of-range id.
pub fn param_value_for_text(parameter_count: usize, id: u32, text: &str, parse: impl Fn(&str) -> f64) -> Option<f64> {
    if id as usize >= parameter_count {
        return None;
    }
    Some(parse(text))
}

/// The window APIs (`CLAP_WINDOW_API_*`).
pub const WINDOW_API_WIN32: &str = "win32";
pub const WINDOW_API_COCOA: &str = "cocoa";
pub const WINDOW_API_X11: &str = "x11";

/// `nativeApi`: the GUI API of this platform (win32 / cocoa, x11 everywhere else).
pub fn native_gui_api(os: &str) -> &'static str {
    match os {
        "windows" => WINDOW_API_WIN32,
        "macos" => WINDOW_API_COCOA,
        _ => WINDOW_API_X11,
    }
}

/// `guiExt::is_api_supported`: the host's API is supported when it is this platform's and not floating.
pub fn gui_api_supported(api: &str, floating: bool, native_api: &str) -> bool {
    !floating && api == native_api
}

/// `guiExt::get_preferred_api`: this platform's API, never floating.
pub fn preferred_gui_api(native_api: &'static str) -> (&'static str, bool) {
    (native_api, false)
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
// The factory and the module entry
/// The plugin factory: every catalog entry's descriptor, in catalog order.
pub struct Factory {
    descriptors: Vec<Descriptor>,
}

impl Factory {
    pub fn new() -> Self {
        Self { descriptors: descriptors() }
    }

    /// `clap_plugin_factory::get_plugin_count`
    pub fn plugin_count(&self) -> u32 {
        self.descriptors.len() as u32
    }

    /// `clap_plugin_factory::get_plugin_descriptor`: None past the end.
    pub fn descriptor(&self, index: u32) -> Option<&Descriptor> {
        self.descriptors.get(index as usize)
    }

    /// `clap_plugin_factory::create_plugin`: the catalog index and descriptor of the plugin `id` names. Making the
    /// plugin instance itself is the host's (the JUCE adapter's) side.
    pub fn find(&self, id: &str) -> Option<(usize, &Descriptor)> {
        let index = self.descriptors.iter().position(|d| d.id == id)?;
        Some((index, &self.descriptors[index]))
    }
}

impl Default for Factory {
    fn default() -> Self {
        Self::new()
    }
}

/// The CLAP module entry (the C++ `clap_entry` global).
pub struct ClapEntry {
    factory: Factory,
}

impl ClapEntry {
    pub fn new() -> Self {
        Self { factory: Factory::new() }
    }

    /// `clap_plugin_entry::init`: the module opens no resources.
    pub fn init(&self, _plugin_path: &str) -> bool {
        true
    }

    /// `clap_plugin_entry::deinit`
    pub fn deinit(&self) {}

    /// `clap_plugin_entry::get_factory`: the factory for its id, nothing for another extension.
    pub fn get_factory(&self, id: &str) -> Option<&Factory> {
        (id == PLUGIN_FACTORY_ID).then_some(&self.factory)
    }
}

impl Default for ClapEntry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> &'static Entry {
        catalog().unwrap().iter().find(|e| e.name == name).unwrap()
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
        // a mono input feeds both outputs (the C++ copies channel min(c, channels-1))
        let mut l = [9.0f32; 2];
        let mut r = [9.0f32; 2];
        assert_eq!(route_main(false, 2, Some((&[5.0, 6.0], &[])), &mut l, &mut r), ProcessStatus::ContinueIfNotQuiet);
        assert_eq!((l, r), ([5.0, 6.0], [5.0, 6.0]));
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
    fn audio_and_note_ports_follow_the_plugin_kind() {
        assert_eq!(audio_port_count(false, true), 2);
        assert_eq!(audio_port_count(true, true), 0);
        assert_eq!(audio_port_count(false, false), 1);
        let main = audio_port(false, 0, true).unwrap();
        assert_eq!((main.id, main.name), (0, "Input"));
        let side = audio_port(false, 1, true).unwrap();
        assert_eq!((side.id, side.name), (2, "Sidechain"));
        let out = audio_port(false, 0, false).unwrap();
        assert_eq!((out.id, out.name), (1, "Output"));
        assert!(audio_port(false, 2, true).is_none());
        assert!(audio_port(true, 0, true).is_none());
        assert_eq!(note_port_count(true, true), 1);
        assert_eq!(note_port_count(true, false), 0);
        assert_eq!(note_port_count(false, true), 0);
        // the C++ port info: main ports carry IS_MAIN, the side-chain none; no port pairs in place
        assert_eq!(main.flags, AUDIO_PORT_IS_MAIN);
        assert_eq!(side.flags, 0);
        assert_eq!(out.in_place_pair, INVALID_ID);
        let notes = note_port(true, 0, true).unwrap();
        assert_eq!(notes.name, "Notes");
        assert_eq!(notes.supported_dialects, NOTE_DIALECT_CLAP | NOTE_DIALECT_MIDI);
        assert_eq!(notes.preferred_dialect, NOTE_DIALECT_CLAP);
        assert!(note_port(true, 1, true).is_none());
        assert!(note_port(true, 0, false).is_none());
        assert!(note_port(false, 0, true).is_none());
    }

    #[test]
    fn extensions_params_and_gui_follow_the_cpp_tables() {
        // extension(): exactly the seven tables, by their CLAP ids
        for (id, want) in [
            (EXT_AUDIO_PORTS, Extension::AudioPorts),
            (EXT_NOTE_PORTS, Extension::NotePorts),
            (EXT_PARAMS, Extension::Params),
            (EXT_LATENCY, Extension::Latency),
            (EXT_STATE, Extension::State),
            (EXT_GUI, Extension::Gui),
            (EXT_TIMER_SUPPORT, Extension::TimerSupport),
        ] {
            assert_eq!(extension_for(id), Some(want), "{id}");
        }
        assert_eq!(extension_for("clap.audio-ports-config"), None);
        assert_eq!(extension_for(""), None);
        // paramsExt: id = index, automatable, 0..1, the default; the name fits its 256-byte buffer
        let info = param_info(2, 4, "Drive", 0.25).unwrap();
        assert_eq!((info.id, info.flags, info.min_value, info.max_value, info.default_value), (2, PARAM_IS_AUTOMATABLE, 0.0, 1.0, 0.25));
        assert!(param_info(4, 4, "Drive", 0.0).is_none());
        assert_eq!(param_info(0, 4, &"x".repeat(300), 0.0).unwrap().name.len(), 255);
        // value / text through the processor's accessors, out of range refused
        assert_eq!(param_value_at(4, 1, |i| i as f64 * 0.5), Some(0.5));
        assert_eq!(param_value_at(4, 9, |_| 0.0), None);
        assert_eq!(param_text(4, 1, 0.5, 256, |v| format!("{} %", (v * 100.0) as i32)), Some("50 %".to_owned()));
        assert_eq!(param_text(4, 9, 0.5, 256, |_| String::new()), None);
        assert_eq!(param_text(4, 1, 0.5, 3, |_| "abcdef".to_owned()), Some("ab".to_owned()));
        assert_eq!(param_value_for_text(4, 0, "75 %", |t| t.trim_end_matches(" %").parse().unwrap()), Some(75.0));
        assert_eq!(param_value_for_text(4, 42, "x", |_| 0.0), None);
        // guiExt: the platform's own API, never floating
        assert_eq!(native_gui_api("windows"), WINDOW_API_WIN32);
        assert_eq!(native_gui_api("macos"), WINDOW_API_COCOA);
        assert_eq!(native_gui_api("linux"), WINDOW_API_X11);
        assert!(gui_api_supported(WINDOW_API_X11, false, WINDOW_API_X11));
        assert!(!gui_api_supported(WINDOW_API_X11, true, WINDOW_API_X11));
        assert!(!gui_api_supported(WINDOW_API_COCOA, false, WINDOW_API_X11));
        assert_eq!(preferred_gui_api(WINDOW_API_COCOA), (WINDOW_API_COCOA, false));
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
    fn the_factory_lists_the_catalog_and_finds_by_id() {
        let factory = Factory::new();
        let entries = catalog().unwrap();
        assert_eq!(factory.plugin_count() as usize, entries.len());
        assert_eq!(factory.descriptor(0).unwrap().id, entries[0].clap_id);
        assert!(factory.descriptor(factory.plugin_count()).is_none());
        let (index, descriptor) = factory.find(&entries[3].clap_id).unwrap();
        assert_eq!(index, 3);
        assert_eq!(descriptor.name, entries[3].name);
        assert!(factory.find("com.example.not-lynx").is_none());
    }

    #[test]
    fn the_entry_exposes_only_the_plugin_factory() {
        let entry = ClapEntry::new();
        assert!(entry.init("/tmp/plugin.clap"));
        entry.deinit();
        assert!(entry.get_factory(PLUGIN_FACTORY_ID).is_some());
        assert!(entry.get_factory("clap.audio-ports").is_none());
    }
}
