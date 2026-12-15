//! Port of `src/engine/Vst2Format.cpp`: VST2 plugin hosting. The VST 2.4 ABI (`AEffect`, the dispatcher
//! opcodes, the host callback) and JUCE's `AudioPluginFormat` / `AudioPluginInstance` are the SDK boundary.
//! This module ports the host logic LYNX writes around them:
//!
//! - the ABI constants and the `AEffect` parameter block ([`EffectInfo`], [`MidiEvent`], the opcodes);
//! - describing a scanned plugin ([`describe`], [`effect_is_instrument`], [`pin_name`]);
//! - which files a scan looks at and where ([`file_might_contain_vst2`], [`default_locations`]);
//! - FL Studio's wrapper state on the VST2 side: capture and restore ([`capture_wrapped_state`],
//!   [`restore_wrapped_state`]) over [`Vst2Effect`]. The wrapper byte layout itself is `lynx-core-d`'s
//!   `flwrapper`; [`StateCodec`] is that boundary.
//!
//! Windows loads DLLs and Linux `.so` files; both are the same ABI, and module loading is the host's.

// ---------------------------------------------------------------------------------------------------------------
// The VST 2.4 binary interface
// ---------------------------------------------------------------------------------------------------------------

/// `AEffect::magic`, 'VstP'.
pub const EFFECT_MAGIC: i32 = 0x5673_7450;

/// `AEffect::flags`.
pub const FLAG_HAS_EDITOR: i32 = 1 << 0;
pub const FLAG_CAN_REPLACING: i32 = 1 << 4;
pub const FLAG_PROGRAM_CHUNKS: i32 = 1 << 5;
pub const FLAG_IS_SYNTH: i32 = 1 << 8;

/// Dispatcher opcodes.
pub mod opcode {
    pub const OPEN: i32 = 0;
    pub const CLOSE: i32 = 1;
    pub const SET_PROGRAM: i32 = 2;
    pub const GET_PROGRAM: i32 = 3;
    pub const GET_PROGRAM_NAME: i32 = 5;
    pub const GET_PARAM_LABEL: i32 = 6;
    pub const GET_PARAM_DISPLAY: i32 = 7;
    pub const GET_PARAM_NAME: i32 = 8;
    pub const SET_SAMPLE_RATE: i32 = 10;
    pub const SET_BLOCK_SIZE: i32 = 11;
    pub const MAINS_CHANGED: i32 = 12;
    pub const EDIT_GET_RECT: i32 = 13;
    pub const EDIT_OPEN: i32 = 14;
    pub const EDIT_CLOSE: i32 = 15;
    pub const EDIT_IDLE: i32 = 19;
    pub const GET_CHUNK: i32 = 23;
    pub const SET_CHUNK: i32 = 24;
    pub const PROCESS_EVENTS: i32 = 25;
    pub const GET_PROGRAM_NAME_INDEXED: i32 = 29;
    pub const GET_INPUT_PROPERTIES: i32 = 33;
    pub const GET_OUTPUT_PROPERTIES: i32 = 34;
    pub const GET_PLUG_CATEGORY: i32 = 35;
    pub const GET_EFFECT_NAME: i32 = 45;
    pub const GET_VENDOR_STRING: i32 = 47;
    pub const GET_PRODUCT_STRING: i32 = 48;
    pub const GET_VENDOR_VERSION: i32 = 49;
    pub const CAN_DO: i32 = 51;
    pub const GET_TAIL_SIZE: i32 = 52;
    pub const GET_VST_VERSION: i32 = 58;
    pub const BEGIN_SET_PROGRAM: i32 = 67;
    pub const END_SET_PROGRAM: i32 = 68;
    pub const SHELL_GET_NEXT_PLUGIN: i32 = 70;
    pub const START_PROCESS: i32 = 71;
    pub const STOP_PROCESS: i32 = 72;
}

/// Host callback opcodes.
pub mod host_opcode {
    pub const AUTOMATE: i32 = 0;
    pub const VERSION: i32 = 1;
    pub const CURRENT_ID: i32 = 2;
    pub const IDLE: i32 = 3;
    pub const WANT_MIDI: i32 = 6;
    pub const GET_TIME: i32 = 7;
    pub const HOST_PROCESS_EVENTS: i32 = 8;
    pub const IO_CHANGED: i32 = 13;
    pub const SIZE_WINDOW: i32 = 15;
    pub const GET_SAMPLE_RATE: i32 = 16;
    pub const GET_BLOCK_SIZE: i32 = 17;
    pub const GET_INPUT_LATENCY: i32 = 18;
    pub const GET_OUTPUT_LATENCY: i32 = 19;
    pub const GET_CURRENT_PROCESS_LEVEL: i32 = 23;
    pub const GET_AUTOMATION_STATE: i32 = 24;
    pub const HOST_GET_VENDOR_STRING: i32 = 32;
    pub const HOST_GET_PRODUCT_STRING: i32 = 33;
    pub const HOST_GET_VENDOR_VERSION: i32 = 34;
    pub const HOST_CAN_DO: i32 = 37;
    pub const GET_LANGUAGE: i32 = 38;
    pub const GET_DIRECTORY: i32 = 41;
    pub const UPDATE_DISPLAY: i32 = 42;
    pub const BEGIN_EDIT: i32 = 43;
    pub const END_EDIT: i32 = 44;
}

pub const CATEGORY_SYNTH: i32 = 2;
pub const CATEGORY_SHELL: i32 = 10;

/// What the host answers to `audioMasterCanDo`.
pub const HOST_CAN_DO: &[&str] = &[
    "sendVstEvents",
    "sendVstMidiEvent",
    "sendVstTimeInfo",
    "receiveVstEvents",
    "receiveVstMidiEvent",
    "sizeWindow",
    "supplyIdle",
    "startStopProcess",
];

pub fn host_can_do(what: &str) -> bool {
    HOST_CAN_DO.contains(&what)
}

/// A `VstMidiEvent` (32 bytes in the ABI).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiEvent {
    /// 1: MIDI
    pub event_type: i32,
    pub byte_size: i32,
    pub delta_frames: i32,
    /// 1: real-time
    pub flags: i32,
    pub note_length: i32,
    pub note_offset: i32,
    pub data: [u8; 4],
    pub detune: i8,
    pub note_off_velocity: i8,
}

impl Default for MidiEvent {
    fn default() -> Self {
        Self {
            event_type: 1,
            byte_size: 32,
            delta_frames: 0,
            flags: 1,
            note_length: 0,
            note_offset: 0,
            data: [0; 4],
            detune: 0,
            note_off_velocity: 0,
        }
    }
}

impl MidiEvent {
    /// The ABI size of one event (the C++ `static_assert (sizeof (MidiEvent) == 32)`).
    pub const SIZE: usize = 32;

    /// MIDI bytes from a short message (at most 3 bytes; SysEx is not passed).
    pub fn from_midi(bytes: &[u8], sample_position: i32, frames: i32) -> Option<Self> {
        if bytes.is_empty() || bytes.len() > 3 {
            return None;
        }
        let mut event = MidiEvent { delta_frames: sample_position.clamp(0, (frames - 1).max(0)), ..MidiEvent::default() };
        event.data[..bytes.len()].copy_from_slice(bytes);
        Some(event)
    }
}

/// The `AEffect` fields LYNX reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectInfo {
    pub num_programs: i32,
    pub num_params: i32,
    pub num_inputs: i32,
    pub num_outputs: i32,
    pub flags: i32,
    pub initial_delay: i32,
    pub unique_id: i32,
    pub version: i32,
}

/// `VstPinProperties` (the label and flags a plugin reports for a pin).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinProperties {
    pub label: String,
    /// `kVstPinIsActive`
    pub active: bool,
}

/// A pin's label, else "Output n" / "Input n" for its pair; and whether it is active (a plugin that does not
/// answer: active).
pub fn pin_name(channel: i32, input: bool, answer: Option<PinProperties>) -> (String, bool) {
    let fallback = format!("{} {}", if input { "Input" } else { "Output" }, channel / 2 + 1);
    match answer {
        Some(pin) => {
            let text = pin.label.trim();
            (if text.is_empty() { fallback } else { text.to_string() }, pin.active)
        }
        None => (fallback, true),
    }
}

/// `effectIsInstrument`
pub fn effect_is_instrument(info: &EffectInfo, plug_category: i32) -> bool {
    info.flags & FLAG_IS_SYNTH != 0 || plug_category == CATEGORY_SYNTH
}

/// JUCE `AudioChannelSet::mono ()` / `::stereo ()`: the only layouts `busesFor` builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelSet {
    Mono,
    Stereo,
}

impl ChannelSet {
    pub fn channel_count(self) -> i32 {
        match self {
            ChannelSet::Mono => 1,
            ChannelSet::Stereo => 2,
        }
    }
}

/// One bus of `busesFor`: its name, direction, channel layout and whether it starts active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bus {
    pub name: String,
    pub is_input: bool,
    pub channel_set: ChannelSet,
    pub active: bool,
}

/// `Vst2Instance::busesFor (e, instrument)`: a non-instrument's inputs in stereo pairs (the main
/// bus always on, the second pair being the sidechain LYNX feeds), then its outputs the same way
/// (the main bus always on, the later pairs as the plugin flags their pins). A layout is stereo
/// when at least two channels remain, mono otherwise. `pin` answers a pin's properties
/// (`pin_name`'s input: `None` when the plugin does not answer).
pub fn buses_for(info: &EffectInfo, instrument: bool, pin: impl Fn(i32, bool) -> Option<PinProperties>) -> Vec<Bus> {
    fn set(channels: i32) -> ChannelSet {
        if channels >= 2 { ChannelSet::Stereo } else { ChannelSet::Mono }
    }
    let mut buses = Vec::new();
    if !instrument && info.num_inputs > 0 {
        buses.push(Bus { name: pin_name(0, true, pin(0, true)).0, is_input: true, channel_set: set(info.num_inputs), active: true });
        let mut ch = 2;
        while ch < info.num_inputs {
            buses.push(Bus { name: pin_name(ch, true, pin(ch, true)).0, is_input: true, channel_set: set(info.num_inputs - ch), active: true });
            ch += 2;
        }
    }
    if info.num_outputs > 0 {
        buses.push(Bus { name: pin_name(0, false, pin(0, false)).0, is_input: false, channel_set: set(info.num_outputs), active: true });
        let mut ch = 2;
        while ch < info.num_outputs {
            let (name, active) = pin_name(ch, false, pin(ch, false));
            buses.push(Bus { name, is_input: false, channel_set: set(info.num_outputs - ch), active });
            ch += 2;
        }
    }
    buses
}

/// LYNX's plugin description fields for a scanned VST2.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DescribedPlugin {
    pub name: String,
    pub descriptive_name: String,
    pub plugin_format_name: String,
    pub manufacturer_name: String,
    pub version: String,
    pub file_or_identifier: String,
    pub unique_id: i32,
    /// JUCE's `deprecatedUid`: the same as `unique_id` for a plain plugin, the shell sub-plugin id for a shell.
    pub deprecated_uid: i32,
    pub is_instrument: bool,
    pub category: String,
    pub num_input_channels: i32,
    pub num_output_channels: i32,
    pub has_shared_container: bool,
}

pub const FORMAT_NAME: &str = "VST";

/// `Vst2PluginFormat::canScanForPlugins`.
pub fn can_scan_for_plugins() -> bool {
    true
}

/// `Vst2PluginFormat::isTrivialToScan`: scanning a VST2 needs the module loaded, so never trivial.
pub fn is_trivial_to_scan() -> bool {
    false
}

/// `Vst2PluginFormat::requiresUnblockedMessageThreadDuringCreation`.
pub fn requires_unblocked_message_thread_during_creation() -> bool {
    false
}

/// `describe`: the effect's own name (or the shell sub-plugin's), else its product name, else the file name.
pub fn describe(info: &EffectInfo, names: &EffectNames, file: &str, shell_name: &str, shared: bool) -> DescribedPlugin {
    let mut name = if !shell_name.is_empty() { shell_name.to_string() } else { names.effect.clone() };
    if name.is_empty() {
        name = names.product.clone();
    }
    if name.is_empty() {
        name = file.rsplit(['/', '\\']).next().unwrap_or(file).rsplit_once('.').map_or_else(
            || file.rsplit(['/', '\\']).next().unwrap_or(file).to_string(),
            |(stem, _)| stem.to_string(),
        );
    }
    let is_instrument = effect_is_instrument(info, names.plug_category);
    DescribedPlugin {
        name: name.clone(),
        descriptive_name: name,
        plugin_format_name: FORMAT_NAME.to_string(),
        manufacturer_name: names.vendor.clone(),
        version: names.vendor_version.to_string(),
        file_or_identifier: file.to_string(),
        unique_id: info.unique_id,
        deprecated_uid: info.unique_id,
        is_instrument,
        category: if is_instrument { "Synth".into() } else { "Effect".into() },
        num_input_channels: info.num_inputs,
        num_output_channels: info.num_outputs,
        has_shared_container: shared,
    }
}

/// The most sub-plugins a shell is asked for (`findAllTypesForFile`'s guard).
pub const SHELL_GUARD: usize = 4096;

/// A shell's sub-plugins: `next` is `shellGetNextPlugin` (it fills the name buffer and returns the id, 0 at
/// the end). Stops at the first 0 or after [`SHELL_GUARD`], and trims each UTF-8 name.
pub fn shell_entries(mut next: impl FnMut(&mut [u8]) -> i32) -> Vec<(i32, String)> {
    let mut entries = Vec::new();
    for _ in 0..SHELL_GUARD {
        let mut name = [0u8; 256];
        let id = next(&mut name);
        if id == 0 {
            break;
        }
        let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        entries.push((id, String::from_utf8_lossy(&name[..end]).trim().to_string()));
    }
    entries
}

/// One shell sub-plugin's description: [`describe`] as a shared-container plugin named by the shell, with
/// the sub-plugin's own id in both JUCE id fields.
pub fn describe_shell_plugin(info: &EffectInfo, names: &EffectNames, file: &str, shell_name: &str, id: i32) -> DescribedPlugin {
    let mut d = describe(info, names, file, shell_name, true);
    d.unique_id = id;
    d.deprecated_uid = id;
    d
}

/// The texts a plugin reports through its dispatcher.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectNames {
    pub effect: String,
    pub product: String,
    pub vendor: String,
    pub vendor_version: i32,
    pub plug_category: i32,
}

// ---------------------------------------------------------------------------------------------------------------
// Files and folders
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Linux,
    Other,
}

/// `fileMightContainThisPluginType`: a DLL / shared object, not one inside a VST3, CLAP or LV2 bundle.
pub fn file_might_contain_vst2(path: &str, platform: Platform, exists: bool) -> bool {
    if !exists {
        return false;
    }
    match platform {
        Platform::Windows => {
            path.to_ascii_lowercase().ends_with(".dll")
                && !path.to_ascii_lowercase().contains(".vst3")
                && !path.to_ascii_lowercase().contains(".clap")
        }
        Platform::Linux => {
            path.ends_with(".so") && !path.contains(".vst3/") && !path.contains(".clap/") && !path.contains(".lv2/")
        }
        Platform::Other => false,
    }
}

/// `searchPathsForPlugins`: the listed files that may hold a VST2, in order and once each. The directory walk
/// (matching `*.dll` / `*.so`, recursive or not) is the filesystem boundary; `candidates` is what it found, and
/// `exists` says whether one is still a file.
pub fn search_paths_for_vst2(candidates: &[String], platform: Platform, exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut found = Vec::new();
    for path in candidates {
        if file_might_contain_vst2(path, platform, exists(path)) && !found.contains(path) {
            found.push(path.clone());
        }
    }
    found
}

/// `getNameOfPluginFromIdentifier`: the file name without its extension.
pub fn name_of_plugin_from_identifier(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

/// `pluginNeedsRescanning`: the file's modification time differs from the description's.
pub fn plugin_needs_rescanning(file_stamp_ms: i64, described_stamp_ms: i64) -> bool {
    file_stamp_ms != described_stamp_ms
}

/// `doesPluginStillExist`: the described file is still there.
pub fn does_plugin_still_exist(path: &str, exists: impl FnOnce(&str) -> bool) -> bool {
    exists(path)
}

/// `createPluginInstance`'s identity check: a shell's sub-plugin is opened by id, so only a plain plugin must
/// report the id it was described with.
pub fn unique_id_matches(effect_unique_id: i32, described_unique_id: i32, shared_container: bool) -> bool {
    shared_container || effect_unique_id == described_unique_id
}

/// `getDefaultLocationsToSearch`
pub fn default_locations(platform: Platform, global_applications: &str, home: &str) -> Vec<String> {
    let mut paths = Vec::new();
    match platform {
        Platform::Windows => {
            for sub in ["VSTPlugins", "Steinberg/VSTPlugins", "Common Files/VST2", "Common Files/Steinberg/VST2"] {
                paths.push(format!("{}/{sub}", global_applications.trim_end_matches(['/', '\\'])));
            }
        }
        Platform::Linux => {
            paths.push(format!("{home}/.vst"));
            for folder in ["/usr/lib/vst", "/usr/local/lib/vst", "/usr/lib64/vst", "/usr/local/lib64/vst"] {
                paths.push(folder.to_string());
            }
        }
        Platform::Other => {}
    }
    paths
}

// ---------------------------------------------------------------------------------------------------------------
// The instance: programs, tail and capabilities (`getNumPrograms` / `getCurrentProgram` /
// `setCurrentProgram` / `getProgramName` / `getTailLengthSeconds` / `acceptsMidi` /
// `producesMidi` / `hasEditor`, and the host callback's process level)
// ---------------------------------------------------------------------------------------------------------------

/// `getTailLengthSeconds`: the tail in samples over the rate, but only past one sample
/// (`samples > 1`) and at a positive rate; 0 otherwise.
pub fn tail_length_seconds(samples: isize, rate: f64) -> f64 {
    if samples > 1 && rate > 0.0 {
        samples as f64 / rate
    } else {
        0.0
    }
}

/// `getNumPrograms`: at least one program, even when the plugin reports none.
pub fn num_programs(reported: i32) -> i32 {
    reported.max(1)
}

/// `hasEditor`: the `effFlagsHasEditor` flag.
pub fn has_editor(flags: i32) -> bool {
    flags & FLAG_HAS_EDITOR != 0
}

/// `acceptsMidi`: only an instrument takes MIDI in.
pub fn accepts_midi(is_instrument: bool) -> bool {
    is_instrument
}

/// `producesMidi`: whether the plugin asked to send MIDI (`sendsMidi`).
pub fn produces_midi(sends_midi: bool) -> bool {
    sends_midi
}

/// `getCurrentProgram`: the dispatcher's answer, unclamped.
pub fn current_program(effect: &mut impl Vst2Effect) -> i32 {
    effect.dispatcher(opcode::GET_PROGRAM, 0, 0) as i32
}

/// `setCurrentProgram`: dispatched only inside the reported program range (the C++ then refreshes
/// its parameters; `true` says it dispatched). `changeProgramName` is a no-op there.
pub fn set_current_program(effect: &mut impl Vst2Effect, index: i32) -> bool {
    if index >= 0 && index < effect.info().num_programs {
        effect.dispatcher(opcode::SET_PROGRAM, index, 0);
        true
    } else {
        false
    }
}

/// `getProgramName`: the indexed name when the plugin answers it; else, for the current program
/// only, the plain program name; else nothing.
pub fn program_name(effect: &mut impl Vst2Effect, index: i32) -> String {
    if let Some(text) = effect.dispatcher_program_name(opcode::GET_PROGRAM_NAME_INDEXED, index) {
        return text;
    }
    if index == current_program(effect) {
        effect.dispatcher_text(opcode::GET_PROGRAM_NAME, index)
    } else {
        String::new()
    }
}

/// The host callback's `audioMasterGetCurrentProcessLevel`: on the audio thread 4 offline / 2
/// realtime, elsewhere 1 (the message thread).
pub fn current_process_level(on_audio_thread: bool, non_realtime: bool) -> i32 {
    if on_audio_thread {
        if non_realtime { 4 } else { 2 }
    } else {
        1
    }
}

/// `abi::transportChanged`.
pub const TIME_TRANSPORT_CHANGED: i32 = 1;
/// `abi::transportPlaying`.
pub const TIME_TRANSPORT_PLAYING: i32 = 2;
/// `abi::ppqValid`.
pub const TIME_PPQ_VALID: i32 = 1 << 9;
/// `abi::tempoValid`.
pub const TIME_TEMPO_VALID: i32 = 1 << 10;
/// `abi::barsValid`.
pub const TIME_BARS_VALID: i32 = 1 << 11;
/// `abi::timeSigValid`.
pub const TIME_SIG_VALID: i32 = 1 << 13;

/// `abi::TimeInfo`: what `audioMasterGetTime` hands the plugin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimeInfo {
    pub sample_pos: f64,
    pub sample_rate: f64,
    pub nano_seconds: f64,
    pub ppq_pos: f64,
    pub tempo: f64,
    pub bar_start_pos: f64,
    pub cycle_start_pos: f64,
    pub cycle_end_pos: f64,
    pub time_sig_numerator: i32,
    pub time_sig_denominator: i32,
    pub smpte_offset: i32,
    pub smpte_frame_rate: i32,
    pub samples_to_next_clock: i32,
    pub flags: i32,
}

/// What JUCE's play head reports for `updateTimeInfo` (`None` fields: the `Optional`s are empty).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayPosition {
    pub bpm: Option<f64>,
    pub time_in_samples: Option<i64>,
    pub ppq: Option<f64>,
    pub ppq_of_last_bar_start: Option<f64>,
    pub time_signature: Option<(i32, i32)>,
    pub is_playing: bool,
}

/// `updateTimeInfo`: 120 bpm and 4/4 (both flagged valid) at the instance's rate until a position
/// says otherwise; the position's tempo / sample position / ppq / bar start / signature replace
/// them (ppq and bar start flag themselves valid), playing flags itself, and a playing change
/// flags `transportChanged`. Returns the info and the new `wasPlaying` to store back.
pub fn update_time_info(rate: f64, position: Option<&PlayPosition>, was_playing: bool) -> (TimeInfo, bool) {
    let mut info = TimeInfo { sample_rate: rate, tempo: 120.0, time_sig_numerator: 4, time_sig_denominator: 4, flags: TIME_TEMPO_VALID | TIME_SIG_VALID, ..TimeInfo::default() };
    let mut was_playing = was_playing;
    if let Some(pos) = position {
        if let Some(bpm) = pos.bpm {
            info.tempo = bpm;
        }
        if let Some(samples) = pos.time_in_samples {
            info.sample_pos = samples as f64;
        }
        if let Some(ppq) = pos.ppq {
            info.ppq_pos = ppq;
            info.flags |= TIME_PPQ_VALID;
        }
        if let Some(bar) = pos.ppq_of_last_bar_start {
            info.bar_start_pos = bar;
            info.flags |= TIME_BARS_VALID;
        }
        if let Some((numerator, denominator)) = pos.time_signature {
            info.time_sig_numerator = numerator;
            info.time_sig_denominator = denominator;
        }
        if pos.is_playing {
            info.flags |= TIME_TRANSPORT_PLAYING;
        }
        if pos.is_playing != was_playing {
            info.flags |= TIME_TRANSPORT_CHANGED;
        }
        was_playing = pos.is_playing;
    }
    (info, was_playing)
}

/// `audioMasterHostProcessEvents` (round 190ks): the plugin's sent events worth keeping for the
/// next block's output — MIDI ones (`type == 1`; SysEx is not passed on), only when the plugin
/// may send MIDI (`sendsMidi`) and a non-null entry, up to the `room` left in the sent ring.
pub fn collect_sent_events(sends_midi: bool, offered: &[Option<MidiEvent>], room: usize) -> Vec<MidiEvent> {
    if !sends_midi {
        return Vec::new();
    }
    offered.iter().filter_map(|e| e.clone()).filter(|e| e.event_type == 1).take(room).collect()
}

/// The sent event as the block's outgoing MIDI (round 190ks): channel-voice statuses only
/// (0x80..0xf0), trimmed to the message length, at the delta clamped into the block.
pub fn sent_event_to_midi(event: &MidiEvent, frames: i32) -> Option<(Vec<u8>, i32)> {
    let status = event.data[0];
    if !(0x80..0xf0).contains(&status) {
        return None;
    }
    let len = crate::clap_format::midi_message_length(status);
    Some((event.data[..len].to_vec(), event.delta_frames.clamp(0, (frames - 1).max(0))))
}

// ---------------------------------------------------------------------------------------------------------------
// The instance: parameters and wrapper state
// ---------------------------------------------------------------------------------------------------------------

/// The calls LYNX makes into a loaded VST2. A host implements it over the `AEffect` function pointers; tests with a
/// stand-in.
pub trait Vst2Effect {
    fn info(&self) -> EffectInfo;
    /// `dispatcher` with a text buffer (`getEffectName`, `getVendorString`, ...).
    fn dispatcher_text(&mut self, opcode: i32, index: i32) -> String;
    /// `dispatcher` for the calls with no pointer result.
    fn dispatcher(&mut self, opcode: i32, index: i32, value: isize) -> isize;
    /// `effGetChunk`; `program` = the current program only, else the whole bank.
    fn get_chunk(&mut self, program: bool) -> Option<Vec<u8>>;
    /// `effSetChunk`.
    fn set_chunk(&mut self, data: &[u8], program: bool);
    fn parameter(&mut self, index: i32) -> f32;
    fn set_parameter(&mut self, index: i32, value: f32);
    /// `effCanDo` for a string (`sendVstMidiEvent`, ...).
    fn can_do(&mut self, what: &str) -> bool;
    /// `effGetProgramNameIndexed` / `effGetProgramName` with its success flag: `Some (text)` when
    /// the dispatcher answered, `None` when it returned 0. The default reads it as text.
    fn dispatcher_program_name(&mut self, opcode: i32, index: i32) -> Option<String> {
        Some(self.dispatcher_text(opcode, index))
    }
}

/// `Vst2Parameter`: one parameter of a hosted VST2, with LYNX's text and value rules. The plugin's
/// `getParameter` / `setParameter` calls are the caller's (`Vst2Effect::parameter` /
/// `set_parameter`): `set_value` returns the `(index, value)` to forward, exactly as the C++ stores
/// the value unclamped and then calls `setParameter` when the pointer is present.
#[derive(Clone, Debug, PartialEq)]
pub struct Vst2Parameter {
    pub index: i32,
    pub name: String,
    pub label: String,
    value: f32,
    default_value: f32,
}

impl Vst2Parameter {
    /// `Vst2Parameter (e, i, n, l)`: the current value is `e->getParameter (e, i)` (0 when the
    /// plugin has none), and the default is that same reading.
    pub fn new(index: i32, name: &str, label: &str, initial: Option<f32>) -> Self {
        let value = initial.unwrap_or(0.0);
        Self { index, name: name.to_string(), label: label.to_string(), value, default_value: value }
    }

    /// `getParameterID`: the index as a decimal string.
    pub fn parameter_id(&self) -> String {
        self.index.to_string()
    }
    /// `getValue`.
    pub fn value(&self) -> f32 {
        self.value
    }
    /// `setValue`: stores `v` as-is; the caller forwards `(index, v)` to the plugin's
    /// `setParameter` when it has one.
    pub fn set_value(&mut self, v: f32) -> (i32, f32) {
        self.value = v;
        (self.index, v)
    }
    /// `getDefaultValue` (the value read at construction).
    pub fn default_value(&self) -> f32 {
        self.default_value
    }
    /// `getName (maximumLength)`.
    pub fn truncated_name(&self, maximum_length: i32) -> String {
        crate::prefix_chars(&self.name, maximum_length)
    }
    /// `getLabel`.
    pub fn label(&self) -> &str {
        &self.label
    }
    /// `getValueForText`: the text's numeric prefix (`getFloatValue`), clamped to 0..1.
    pub fn value_for_text(&self, text: &str) -> f32 {
        (crate::juce_double_value(text) as f32).clamp(0.0, 1.0)
    }
    /// `getText`: the plugin formats its current value only (`display` is the pair of
    /// `effGetParamDisplay` / `effGetParamLabel` dispatcher texts, asked on the message thread when
    /// `v` is the stored value to within 1e-6); a non-empty display, with its unit, truncated to
    /// `length`. Anything else is `String (v, 3)` truncated to `length`.
    pub fn text(&self, v: f32, length: i32, on_message_thread: bool, mut display: impl FnOnce() -> (String, String)) -> String {
        if on_message_thread && (v - self.value).abs() < 1.0e-6f32 {
            let (text, unit) = display();
            if !text.is_empty() {
                let joined = if unit.is_empty() { text } else { format!("{text} {unit}") };
                return crate::prefix_chars(&joined, length);
            }
        }
        crate::prefix_chars(&format!("{v:.3}"), length)
    }
    /// `setFromPlugin`.
    pub fn set_from_plugin(&mut self, v: f32) {
        self.value = v;
    }
    /// `refresh`: re-reads the plugin's value; a plugin with no `getParameter` (`None`) leaves the
    /// stored value alone.
    pub fn refresh_from(&mut self, fresh: Option<f32>) {
        if let Some(v) = fresh {
            self.value = v;
        }
    }
}

/// FL's wrapper VST2 state, as `lynx-core-d`'s `flwrapper` parses and writes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WrappedState {
    pub version: i32,
    pub flags: u8,
    pub current_program: i32,
    pub chunk: Vec<u8>,
    pub params: Vec<f32>,
}

impl WrappedState {
    /// `flags & 1`: the parameters are every program's.
    pub fn all_programs(&self) -> bool {
        self.flags & 1 != 0
    }

    /// FL applies the chunk as a single program only for version −6 states saved without "all programs".
    pub fn chunk_is_program(&self) -> bool {
        self.version == -6 && !self.all_programs()
    }
}

/// The wrapper byte layout (`lynx-core-d`'s `flwrapper`, ported from `src/core/FlWrapper.cpp`).
pub trait StateCodec {
    fn parse(&self, bytes: &[u8]) -> Option<WrappedState>;
    fn write(&self, state: &WrappedState) -> Vec<u8>;
}

/// `getStateInformation`: the current program, the chunk (or the parameter values).
pub fn capture_wrapped_state(effect: &mut impl Vst2Effect) -> WrappedState {
    let info = effect.info();
    let mut state = WrappedState {
        version: -9,
        current_program: effect.dispatcher(opcode::GET_PROGRAM, 0, 0) as i32,
        ..WrappedState::default()
    };
    if info.flags & FLAG_PROGRAM_CHUNKS != 0 {
        state.flags = 8;
        if let Some(chunk) = effect.get_chunk(false) {
            state.chunk = chunk;
        }
    }
    if state.chunk.is_empty() {
        for i in 0..info.num_params {
            state.params.push(effect.parameter(i));
        }
    }
    let _ = info;
    state
}

/// `setStateInformation`: the chunk as a bank (or a program for old −6 states), else the parameters (per
/// program when the state holds every program's), then the current program.
pub fn restore_wrapped_state(effect: &mut impl Vst2Effect, state: &WrappedState) {
    let programs = effect.info().num_programs;
    if !state.chunk.is_empty() {
        effect.set_chunk(&state.chunk, state.chunk_is_program());
    } else if !state.params.is_empty() {
        let params = effect.info().num_params.max(1);
        let per_program = state.all_programs() && programs > 1 && state.params.len() as i32 == params * programs;
        for p in 0..(if per_program { programs } else { 1 }) {
            if per_program {
                effect.dispatcher(opcode::SET_PROGRAM, p, 0);
            }
            effect.dispatcher(opcode::BEGIN_SET_PROGRAM, 0, 0);
            let base = p * params;
            let available = (state.params.len() as i32 - base).max(0);
            for i in 0..effect.info().num_params.min(available) {
                effect.set_parameter(i, state.params[(base + i) as usize]);
            }
            effect.dispatcher(opcode::END_SET_PROGRAM, 0, 0);
        }
    }
    if state.current_program >= 0
        && state.current_program < programs
        && state.current_program != effect.dispatcher(opcode::GET_PROGRAM, 0, 0) as i32
    {
        effect.dispatcher(opcode::SET_PROGRAM, state.current_program, 0);
    }
}

/// `vst2::Info`: what preset files (.fxp / .fxb) need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub unique_id: i32,
    pub version: i32,
    pub num_programs: i32,
    pub num_params: i32,
    /// The plugin saves an opaque chunk (else its parameter values).
    pub chunks: bool,
}

pub fn info(effect: &impl Vst2Effect) -> Info {
    let e = effect.info();
    Info {
        unique_id: e.unique_id,
        version: e.version,
        num_programs: e.num_programs,
        num_params: e.num_params,
        chunks: e.flags & FLAG_PROGRAM_CHUNKS != 0,
    }
}

/// `vst2::getChunk`
pub fn get_chunk(effect: &mut impl Vst2Effect, program: bool) -> Option<Vec<u8>> {
    if effect.info().flags & FLAG_PROGRAM_CHUNKS == 0 {
        return None;
    }
    effect.get_chunk(program).filter(|c| !c.is_empty())
}

/// `vst2::setChunk`
pub fn set_chunk(effect: &mut impl Vst2Effect, data: &[u8], program: bool) -> bool {
    if effect.info().flags & FLAG_PROGRAM_CHUNKS == 0 || data.is_empty() {
        return false;
    }
    effect.set_chunk(data, program);
    true
}

// ---------------------------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn effect_info() -> EffectInfo {
        EffectInfo {
            num_programs: 2,
            num_params: 2,
            num_inputs: 2,
            num_outputs: 2,
            flags: FLAG_PROGRAM_CHUNKS,
            initial_delay: 5,
            unique_id: 0x1234,
            version: 1000,
        }
    }

    #[derive(Default)]
    struct Fake {
        info: EffectInfo,
        params: Vec<f32>,
        chunk: Option<Vec<u8>>,
        calls: Vec<String>,
        set_params: Vec<(i32, f32)>,
        program_name_answer: Option<String>,
        current_program: i32,
    }
    impl Fake {
        fn new() -> Self {
            Self { info: effect_info(), params: vec![0.1, 0.2], chunk: Some(vec![1, 2, 3]), ..Self::default() }
        }
    }
    impl Vst2Effect for Fake {
        fn info(&self) -> EffectInfo {
            self.info
        }
        fn dispatcher_text(&mut self, opcode: i32, index: i32) -> String {
            format!("{opcode}:{index}")
        }
        fn dispatcher(&mut self, opcode: i32, index: i32, value: isize) -> isize {
            self.calls.push(format!("{opcode}:{index}:{value}"));
            if opcode == opcode::GET_PROGRAM { self.current_program as isize } else { 0 }
        }
        fn get_chunk(&mut self, program: bool) -> Option<Vec<u8>> {
            self.calls.push(format!("getChunk:{program}"));
            self.chunk.clone()
        }
        fn set_chunk(&mut self, data: &[u8], program: bool) {
            self.calls.push(format!("setChunk:{program}:{}", data.len()));
        }
        fn parameter(&mut self, index: i32) -> f32 {
            self.params[index as usize]
        }
        fn set_parameter(&mut self, index: i32, value: f32) {
            self.set_params.push((index, value));
        }
        fn can_do(&mut self, what: &str) -> bool {
            what == "sendVstMidiEvent"
        }
        fn dispatcher_program_name(&mut self, opcode: i32, index: i32) -> Option<String> {
            let _ = (opcode, index);
            self.program_name_answer.clone()
        }
    }

    #[test]
    fn an_effect_is_described_from_its_reported_names() {
        let names = EffectNames {
            effect: "Fancy Verb".into(),
            product: "Product".into(),
            vendor: "Acme".into(),
            vendor_version: 42,
            plug_category: 0,
        };
        let d = describe(&effect_info(), &names, "/plugins/verb.dll", "", false);
        assert_eq!(d.name, "Fancy Verb");
        assert_eq!(d.manufacturer_name, "Acme");
        assert_eq!(d.version, "42");
        assert_eq!(d.unique_id, 0x1234);
        assert!(!d.is_instrument);
        assert_eq!(d.category, "Effect");
        assert_eq!(d.num_input_channels, 2);
        assert!(!d.has_shared_container);

        let shell = describe(&effect_info(), &names, "/plugins/verb.dll", "Sub Plugin", true);
        assert_eq!(shell.name, "Sub Plugin");
        assert!(shell.has_shared_container);

        let unnamed = EffectNames { effect: String::new(), product: String::new(), ..EffectNames::default() };
        assert_eq!(describe(&effect_info(), &unnamed, "/plugins/My Verb.dll", "", false).name, "My Verb");

        let synth_info = EffectInfo { flags: FLAG_IS_SYNTH, ..effect_info() };
        assert!(effect_is_instrument(&synth_info, 0));
        assert!(effect_is_instrument(&effect_info(), CATEGORY_SYNTH));
        assert!(!effect_is_instrument(&effect_info(), 0));
    }

    #[test]
    fn a_shell_lists_its_sub_plugins_by_id() {
        let mut ids = vec![(101, "Sub A"), (102, " Sub B "), (0, "end"), (103, "never")].into_iter();
        let entries = shell_entries(|name| {
            let (id, text) = ids.next().unwrap();
            name[..text.len()].copy_from_slice(text.as_bytes());
            id
        });
        assert_eq!(entries, vec![(101, "Sub A".to_string()), (102, "Sub B".to_string())]);
        assert_eq!(shell_entries(|_| 7).len(), SHELL_GUARD);

        let names = EffectNames { effect: "Sub".into(), vendor: "Acme".into(), vendor_version: 3, ..EffectNames::default() };
        let d = describe_shell_plugin(&effect_info(), &names, "/p/shell.dll", "Shell Name", 102);
        assert_eq!(d.name, "Shell Name");
        assert!(d.has_shared_container);
        assert_eq!((d.unique_id, d.deprecated_uid), (102, 102));
        let plain = describe(&effect_info(), &names, "/p/plain.dll", "", false);
        assert_eq!((plain.unique_id, plain.deprecated_uid), (0x1234, 0x1234));
    }

    #[test]
    fn pins_fall_back_to_their_pair_number() {
        assert_eq!(pin_name(0, false, None), ("Output 1".to_string(), true));
        assert_eq!(pin_name(2, true, None), ("Input 2".to_string(), true));
        let named = PinProperties { label: " Sidechain ".into(), active: false };
        assert_eq!(pin_name(2, true, Some(named)), ("Sidechain".to_string(), false));
        let empty = PinProperties { label: String::new(), active: true };
        assert_eq!(pin_name(0, false, Some(empty)), ("Output 1".to_string(), true));
    }

    #[test]
    fn midi_events_keep_their_shape() {
        let e = MidiEvent::from_midi(&[0x90, 60, 100], 99, 64).unwrap();
        assert_eq!(e.delta_frames, 63);
        assert_eq!(&e.data[..3], &[0x90, 60, 100]);
        assert_eq!(e.event_type, 1);
        assert_eq!(e.byte_size, 32);
        assert!(MidiEvent::from_midi(&[1, 2, 3, 4], 0, 64).is_none());
        assert!(MidiEvent::from_midi(&[], 0, 64).is_none());
        assert_eq!(MidiEvent::SIZE, 32);
    }

    #[test]
    fn vst2_files_are_filtered_by_platform() {
        assert!(file_might_contain_vst2("/p/a.dll", Platform::Windows, true));
        assert!(!file_might_contain_vst2("/p/a.dll", Platform::Windows, false));
        assert!(!file_might_contain_vst2("/p/a.vst3/x.dll", Platform::Windows, true));
        assert!(!file_might_contain_vst2("/p/a.clap/x.dll", Platform::Windows, true));
        assert!(file_might_contain_vst2("/p/a.so", Platform::Linux, true));
        assert!(!file_might_contain_vst2("/p/a.vst3/a.so", Platform::Linux, true));
        assert!(!file_might_contain_vst2("/p/a.so", Platform::Other, true));
        assert_eq!(default_locations(Platform::Windows, "C:/Program Files", "C:/Users/me")[0], "C:/Program Files/VSTPlugins");
        assert_eq!(default_locations(Platform::Linux, "", "/home/me")[0], "/home/me/.vst");
        assert!(default_locations(Platform::Other, "", "").is_empty());
        assert!(host_can_do("sendVstMidiEvent"));
        assert!(!host_can_do("somethingElse"));
    }

    #[test]
    fn scan_paths_are_filtered_named_and_rescanned() {
        let candidates: Vec<String> = ["/p/a.dll", "/p/a.dll", "/p/b.vst3/c.dll", "/p/d.clap/e.dll", "/p/f.txt", "/p/g.dll"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let found = search_paths_for_vst2(&candidates, Platform::Windows, |p| p != "/p/g.dll");
        assert_eq!(found, vec!["/p/a.dll"]);
        let linux: Vec<String> = ["/p/a.so", "/p/b.vst3/c.so", "/p/d.clap/e.so", "/p/f.lv2/g.so", "/p/h.so"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(search_paths_for_vst2(&linux, Platform::Linux, |_| true), vec!["/p/a.so", "/p/h.so"]);
        assert!(search_paths_for_vst2(&linux, Platform::Other, |_| true).is_empty());

        assert_eq!(name_of_plugin_from_identifier("/p/My Verb.dll"), "My Verb");
        assert_eq!(name_of_plugin_from_identifier("C:\\p\\a.b.so"), "a.b");
        assert_eq!(name_of_plugin_from_identifier("/p/.hidden"), ".hidden");
        assert_eq!(name_of_plugin_from_identifier("/p/plain"), "plain");

        assert!(!plugin_needs_rescanning(10, 10));
        assert!(plugin_needs_rescanning(11, 10));
        assert!(does_plugin_still_exist("/p/a.dll", |p| p == "/p/a.dll"));
        assert!(!does_plugin_still_exist("/p/b.dll", |p| p == "/p/a.dll"));

        assert!(unique_id_matches(7, 7, false));
        assert!(!unique_id_matches(7, 8, false));
        assert!(unique_id_matches(7, 8, true));
    }

    #[test]
    fn the_wrapper_state_is_captured_and_restored() {
        let mut effect = Fake::new();
        let state = capture_wrapped_state(&mut effect);
        assert_eq!(state.flags, 8);
        assert_eq!(state.chunk, vec![1, 2, 3]);
        assert!(state.params.is_empty());
        assert!(effect.calls.iter().any(|c| c == "getChunk:false"));

        // A chunk state: it is set as a bank unless it is an old −6 program state.
        effect.calls.clear();
        restore_wrapped_state(&mut effect, &state);
        assert!(effect.calls.iter().any(|c| c == "setChunk:false:3"));
        let program_state = WrappedState { version: -6, chunk: vec![4], ..state.clone() };
        restore_wrapped_state(&mut effect, &program_state);
        assert!(effect.calls.iter().any(|c| c == "setChunk:true:1"));

        // No chunk: the parameter values, per program when the state holds every program's.
        let mut effect = Fake::new();
        effect.chunk = None;
        let params = capture_wrapped_state(&mut effect);
        assert_eq!(params.params, vec![0.1, 0.2]);
        effect.set_params.clear();
        restore_wrapped_state(&mut effect, &params);
        assert_eq!(effect.set_params, vec![(0, 0.1), (1, 0.2)]);

        effect.set_params.clear();
        let all = WrappedState { flags: 1, params: vec![0.1, 0.2, 0.3, 0.4], ..params.clone() };
        restore_wrapped_state(&mut effect, &all);
        assert_eq!(effect.set_params, vec![(0, 0.1), (1, 0.2), (0, 0.3), (1, 0.4)]);
    }

    #[test]
    fn vst2_parameter_values_names_and_text() {
        // Vst2Parameter (e, i, n, l): value and default are the construction reading.
        let mut p = Vst2Parameter::new(3, "Cutoff Frequency", "Hz", Some(0.25));
        assert_eq!(p.parameter_id(), "3");
        assert_eq!(p.value(), 0.25);
        assert_eq!(p.default_value(), 0.25);
        assert_eq!(p.label(), "Hz");
        assert_eq!(p.truncated_name(6), "Cutoff");
        assert_eq!(p.truncated_name(0), "");
        assert_eq!(p.truncated_name(-1), "");
        // No getParameter: 0.
        let none = Vst2Parameter::new(0, "Gain", "", None);
        assert_eq!(none.value(), 0.0);
        assert_eq!(none.default_value(), 0.0);

        // setValue stores unclamped and hands (index, value) to setParameter.
        assert_eq!(p.set_value(1.5), (3, 1.5));
        assert_eq!(p.value(), 1.5);
        assert_eq!(p.default_value(), 0.25); // the default does not move
        p.set_from_plugin(0.5);
        assert_eq!(p.value(), 0.5);
        p.refresh_from(Some(0.75));
        assert_eq!(p.value(), 0.75);
        p.refresh_from(None); // no getParameter: untouched
        assert_eq!(p.value(), 0.75);

        // getValueForText: getFloatValue's numeric prefix, clamped.
        assert_eq!(p.value_for_text("0.5"), 0.5);
        assert_eq!(p.value_for_text("2"), 1.0);
        assert_eq!(p.value_for_text("-0.25"), 0.0);
        assert_eq!(p.value_for_text("0.25 Hz"), 0.25);
        assert_eq!(p.value_for_text("loud"), 0.0);
    }

    #[test]
    fn vst2_parameter_text_prefers_the_plugins_own_formatting() {
        let mut p = Vst2Parameter::new(1, "Level", "dB", Some(0.5));
        // On the message thread at the current value: display + unit, truncated.
        let text = p.text(0.5, 24, true, || ("-6.0".to_string(), "dB".to_string()));
        assert_eq!(text, "-6.0 dB");
        let text = p.text(0.5, 4, true, || ("-6.0".to_string(), "dB".to_string()));
        assert_eq!(text, "-6.0");
        // An empty display text falls back even on the message thread; an empty unit adds no space.
        assert_eq!(p.text(0.5, 24, true, || (String::new(), "dB".to_string())), "0.500");
        assert_eq!(p.text(0.5, 24, true, || ("half".to_string(), String::new())), "half");
        // Off the message thread or at another value the plugin is not asked (String (v, 3)).
        p.set_from_plugin(0.25);
        assert_eq!(p.text(0.5, 24, true, || panic!("plugin asked at a stale value")), "0.500");
        assert_eq!(p.text(0.25, 24, false, || panic!("plugin asked off the message thread")), "0.250");
        // Within 1e-6 counts as current; past it does not.
        assert_eq!(p.text(0.2500005, 24, true, || ("very close".to_string(), String::new())), "very close");
        assert_eq!(p.text(0.25001, 24, true, || panic!("plugin asked past 1e-6")), "0.250");
        // Truncation and the 3-decimal spelling of the fallback.
        assert_eq!(p.text(1.0, 3, false, || panic!("plugin asked")), "1.0");
        assert_eq!(p.text(0.123456, 24, false, || panic!("plugin asked")), "0.123");
        assert_eq!(p.text(0.123456, 0, false, || panic!("plugin asked")), "");
        assert_eq!(p.text(0.123456, -2, false, || panic!("plugin asked")), "");
    }

    #[test]
    fn the_vst2_format_flags_match_the_cxx() {
        // Vst2Format.h: can scan, not trivial, no unblocked message thread needed.
        assert!(can_scan_for_plugins());
        assert!(!is_trivial_to_scan());
        assert!(!requires_unblocked_message_thread_during_creation());
    }

    #[test]
    fn buses_pair_the_channels_and_take_the_pins_names_and_flags() {
        let pin = |ch: i32, input: bool| match (input, ch) {
            (true, 0) => Some(PinProperties { label: "In L/R".into(), active: false }),
            (true, 2) => Some(PinProperties { label: "Side".into(), active: false }),
            (false, 2) => Some(PinProperties { label: String::new(), active: false }),
            _ => None,
        };
        // An effect with 3 in / 3 out: stereo main buses, mono second pairs (1 channel left).
        let info = EffectInfo { num_inputs: 3, num_outputs: 3, ..effect_info() };
        let buses = buses_for(&info, false, pin);
        assert_eq!(buses.len(), 4);
        assert_eq!(buses[0].name, "In L/R");
        assert!(buses[0].is_input && buses[0].active); // input buses are always on
        assert_eq!(buses[0].channel_set, ChannelSet::Stereo);
        assert_eq!((buses[1].name.as_str(), buses[1].channel_set), ("Side", ChannelSet::Mono));
        assert_eq!(buses[2].name, "Output 1"); // no answer for pin 0: fallback, on
        assert!(buses[2].active && !buses[2].is_input);
        assert_eq!(buses[3].name, "Output 2"); // empty label falls back; the pin's flag stands
        assert!(!buses[3].active);
        assert_eq!(buses[3].channel_set.channel_count(), 1);
        // An instrument: no input buses at all, whatever it reports.
        let synth = buses_for(&info, true, pin);
        assert!(synth.iter().all(|b| !b.is_input));
        assert_eq!(synth.len(), 2);
        // Nothing reported: no buses. One channel: a mono main bus.
        let silent = EffectInfo { num_inputs: 0, num_outputs: 0, ..effect_info() };
        assert!(buses_for(&silent, false, pin).is_empty());
        let mono = EffectInfo { num_inputs: 1, num_outputs: 1, ..effect_info() };
        let buses = buses_for(&mono, false, pin);
        assert_eq!(buses.iter().map(|b| b.channel_set).collect::<Vec<_>>(), vec![ChannelSet::Mono, ChannelSet::Mono]);
    }

    #[test]
    fn programs_tail_and_capabilities_follow_the_cxx() {
        assert_eq!(tail_length_seconds(4800, 48000.0), 0.1);
        assert_eq!(tail_length_seconds(1, 48000.0), 0.0); // strictly past one sample
        assert_eq!(tail_length_seconds(0, 48000.0), 0.0);
        assert_eq!(tail_length_seconds(4800, 0.0), 0.0);
        assert_eq!(tail_length_seconds(-5, 48000.0), 0.0);
        assert_eq!(num_programs(0), 1);
        assert_eq!(num_programs(-3), 1);
        assert_eq!(num_programs(7), 7);
        assert!(has_editor(FLAG_HAS_EDITOR | FLAG_CAN_REPLACING));
        assert!(!has_editor(FLAG_CAN_REPLACING));
        assert!(accepts_midi(true) && !accepts_midi(false));
        assert!(produces_midi(true) && !produces_midi(false));
        assert_eq!(current_process_level(true, true), 4);
        assert_eq!(current_process_level(true, false), 2);
        assert_eq!(current_process_level(false, true), 1);
        assert_eq!(current_process_level(false, false), 1);

        // Programs over the trait: dispatch inside the range only, names indexed-then-current.
        let mut effect = Fake::new();
        effect.program_name_answer = Some("Indexed".into());
        effect.current_program = 1;
        assert_eq!(program_name(&mut effect, 0), "Indexed");
        effect.program_name_answer = None;
        assert_eq!(program_name(&mut effect, 1), format!("{}:1", opcode::GET_PROGRAM_NAME));
        assert_eq!(program_name(&mut effect, 0), "");
        assert!(set_current_program(&mut effect, 1));
        assert!(effect.calls.iter().any(|c| c == &format!("{}:1:0", opcode::SET_PROGRAM)));
        let before = effect.calls.len();
        assert!(!set_current_program(&mut effect, 2)); // 2 programs: index 2 is out
        assert!(!set_current_program(&mut effect, -1));
        assert_eq!(effect.calls.len(), before);
    }

    #[test]
    fn time_info_defaults_and_follows_the_play_head() {
        // No play head: the rate, 120 bpm and 4/4 (both valid), wasPlaying untouched.
        let (info, was) = update_time_info(44100.0, None, true);
        assert_eq!((info.sample_rate, info.tempo, info.time_sig_numerator, info.time_sig_denominator), (44100.0, 120.0, 4, 4));
        assert_eq!(info.flags, TIME_TEMPO_VALID | TIME_SIG_VALID);
        assert!(was);
        // A position replaces what it reports and flags the rest valid.
        let pos = PlayPosition { bpm: Some(90.0), time_in_samples: Some(48000), ppq: Some(4.0), ppq_of_last_bar_start: Some(3.0), time_signature: Some((3, 8)), is_playing: true };
        let (info, was) = update_time_info(48000.0, Some(&pos), false);
        assert_eq!(info.tempo, 90.0);
        assert_eq!(info.sample_pos, 48000.0);
        assert_eq!(info.ppq_pos, 4.0);
        assert_eq!(info.bar_start_pos, 3.0);
        assert_eq!((info.time_sig_numerator, info.time_sig_denominator), (3, 8));
        assert!(info.flags & TIME_PPQ_VALID != 0 && info.flags & TIME_BARS_VALID != 0);
        assert!(info.flags & TIME_TRANSPORT_PLAYING != 0 && info.flags & TIME_TRANSPORT_CHANGED != 0);
        assert!(was);
        // Still playing: no transport-changed flag the second block.
        let (info, was) = update_time_info(48000.0, Some(&pos), was);
        assert!(info.flags & TIME_TRANSPORT_CHANGED == 0);
        assert!(was);
        // Stopped: changed again, and an empty position keeps the defaults.
        let stopped = PlayPosition::default();
        let (info, was) = update_time_info(48000.0, Some(&stopped), was);
        assert_eq!((info.tempo, info.ppq_pos), (120.0, 0.0));
        assert!(info.flags & TIME_TRANSPORT_CHANGED != 0 && info.flags & TIME_TRANSPORT_PLAYING == 0);
        assert!(!was);
    }

    #[test]
    fn sent_plugin_midi_is_filtered_and_clamped_into_the_block() {
        let midi = |status: u8, d1: u8, d2: u8, at: i32| MidiEvent { event_type: 1, delta_frames: at, data: [status, d1, d2, 0], ..MidiEvent::default() };
        let sysex = MidiEvent { event_type: 2, ..midi(0xf0, 1, 2, 0) };
        let offered = vec![None, Some(sysex.clone()), Some(midi(0x90, 60, 64, 10)), Some(midi(0xc0, 7, 0, -3)), Some(midi(0xb0, 1, 2, 999))];
        // Only MIDI events, nulls skipped, room caps what is kept.
        assert_eq!(collect_sent_events(true, &offered, 2).len(), 2);
        assert_eq!(collect_sent_events(true, &offered, 99).len(), 3);
        assert!(collect_sent_events(false, &offered, 99).is_empty());
        // Outgoing: channel voices trimmed to their length, clamped into the block.
        assert_eq!(sent_event_to_midi(&midi(0x90, 60, 64, 10), 64), Some((vec![0x90, 60, 64], 10)));
        assert_eq!(sent_event_to_midi(&midi(0xc0, 7, 0, -3), 64), Some((vec![0xc0, 7], 0)));
        assert_eq!(sent_event_to_midi(&midi(0xb0, 1, 2, 999), 64), Some((vec![0xb0, 1, 2], 63)));
        assert_eq!(sent_event_to_midi(&midi(0xf0, 1, 2, 0), 64), None);
        assert_eq!(sent_event_to_midi(&midi(0x7f, 1, 2, 0), 64), None);
    }

    #[test]
    fn chunks_need_a_chunk_saving_plugin() {
        let mut effect = Fake::new();
        assert_eq!(info(&effect).unique_id, 0x1234);
        assert!(info(&effect).chunks);
        assert_eq!(get_chunk(&mut effect, true), Some(vec![1, 2, 3]));
        assert!(set_chunk(&mut effect, &[9], false));
        assert!(!set_chunk(&mut effect, &[], false));

        effect.info.flags = 0;
        assert!(!info(&effect).chunks);
        assert_eq!(get_chunk(&mut effect, true), None);
        assert!(!set_chunk(&mut effect, &[9], false));
    }
}
