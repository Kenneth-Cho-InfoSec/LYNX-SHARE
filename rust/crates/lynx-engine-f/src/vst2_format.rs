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
            if opcode == opcode::GET_PROGRAM { 0 } else { 0 }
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
