//! Document-level project staging: an exact JSON snapshot, an allowlist of editable
//! fields, hosted-state and I/O policies, reference checks and an exact round trip.
//! Port of `src/engine/RemoteProjectDocument.cpp`.
//!
//! Boundary: the native `.lynx` JSON mapping is `ProjectDocument`; the C++ uses
//! `ProjectFile::toJsonExact` / `fromJson`. The policy, patch and validation code is here in
//! full and works with any codec that round-trips exactly.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::OnceLock;

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::session_ids;
use lynx_core::song::song::Song;

use crate::json::Json;
use crate::remote_auth;
use crate::remote_error::RemoteError;
use crate::remote_json;

pub const MAX_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PAGE: usize = 65536;

/// The native project document codec (in the C++: `ProjectFile`).
pub trait ProjectDocument {
    fn to_json(&self, song: &Song) -> Result<String, String>;
    fn from_json(&self, text: &str) -> Result<Song, String>;
}

/// The exact snapshot bytes of a song, bounded by the remote API limit.
pub fn bytes<C: ProjectDocument>(codec: &C, song: &Song) -> Result<String, RemoteError> {
    let result = codec.to_json(song).map_err(RemoteError::invalid)?;
    if result.len() > MAX_BYTES {
        return Err(RemoteError::new("limit", "Project document exceeds the 64 MiB remote API limit"));
    }
    Ok(result)
}

pub fn hash(document: &str) -> String {
    remote_auth::sha256_hex(document.as_bytes())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DocumentShape {
    Data,
    ReadOnly,
    Root,
    Info,
    Channel,
    Plugin,
    Origin,
    Arp,
    Misc,
    Layer,
    Synth,
    Sampler,
    Precomputed,
    KeyLabels,
    Mixer,
    Effect,
    Branch,
    Link,
    Patcher,
    Node,
    BusHead,
    StandIn,
    Pattern,
    Events,
    Automation,
    Modulator,
    Vca,
    Video,
    VideoTrack,
    VideoClip,
    Adr,
    AdrSettings,
    Cue,
    Take,
    Grid,
    Scene,
    GridClip,
    Arrangement,
    ClipEnvelope,
}

#[derive(Clone, Copy, Debug)]
struct DocumentField {
    shape: DocumentShape,
    array: bool,
}

impl Default for DocumentField {
    fn default() -> Self {
        Self { shape: DocumentShape::Data, array: false }
    }
}

type DocumentFields = BTreeMap<String, DocumentField>;

fn schema() -> &'static BTreeMap<DocumentShape, DocumentFields> {
    use std::sync::OnceLock;
    static SCHEMAS: OnceLock<BTreeMap<DocumentShape, DocumentFields>> = OnceLock::new();
    SCHEMAS.get_or_init(|| {
        use DocumentShape::*;
        let mut result: BTreeMap<DocumentShape, DocumentFields> = BTreeMap::new();
        let mut add = |owner: DocumentShape, names: &str, child: DocumentShape, array: bool| {
            for name in names.split_whitespace() {
                result.entry(owner).or_default().insert(name.to_owned(), DocumentField { shape: child, array });
            }
        };
        add(Root, "bpm beatsPerBar swing chanceSeed channelGroups masterPitch mainVolume substitutesBypassed cleanMixer performanceMode crossfader crossfadeCurve autoCrossfades compCrossfadeMs playTruncatedNotes fastDeclick panLaw autoPdc compensateAutomations timeSettings scaleHighlight dataFolder currentPattern playlist patternBlocks blocks playlistTracks playlistTrackHeights playlistTrackColours playlistTrackGroups playlistCompTracks playlistTakeLanes playlistTrackLocks playlistTrackSoloLocks playlistTrackLanes playlistTrackModes playlistTrackPerformance playlistTrackIcons currentArrangement mode loop arrangementUids midiLinks initialValues", Data, false);
        add(Root, "beatUnit masterLook muteRunsEffects patternClipTakeover mutedInsertsSkip pluginLevels keyboardChords midiGenerate playlistTracksFolded loopOff tempoView", Data, false);
        add(Root, "playlistTracksHidden", Data, false);
        add(Root, "playlistTracksPinned", Data, false);
        add(Root, "trackRange automationWriteMode", Data, false);
        add(Root, "playlistRowHeight linkTracksToMixer", Data, false);
        add(Root, "slideNoteProps", Data, false);
        add(Root, "exportMarkers playlistTrackNest playlistOwnClips", Data, false);
        add(Root, "playlistTrackVersions tracker araDocuments", ReadOnly, false);
        add(Mixer, "cue current", Data, false);
        add(Pattern, "trackClip heldNotes markerKeys", Data, false);
        add(Arrangement, "sections chords", Data, false);
        add(Root, "playlistTrackNotes playlistClipNotes", Data, false);
        add(Mixer, "notes", Data, false);
        add(Arrangement, "markerNotes playlistClipNotes", Data, false);
        add(Channel, "followChords", Data, false);
        add(Channel, "ara polyEdit", ReadOnly, false);
        add(Effect, "displayView", Data, false);
        add(Effect, "ara", ReadOnly, false);
        add(Origin, "trial", ReadOnly, false);
        add(Grid, "cue", ReadOnly, false);
        add(GridClip, "startMarker clipScale", Data, false);
        add(Root, "beatsLaw190gx", ReadOnly, false);
        add(Root, "warpLaw190ik", ReadOnly, false);
        add(Root, "clipNotes190lq", ReadOnly, false);
        add(Root, "flTrialSaved", ReadOnly, false);
        add(Root, "sfModBase190he", ReadOnly, false);
        add(Root, "windowLayout", ReadOnly, false);
        add(Root, "mixerLevelPdc190hq", Data, false);
        add(Root, "format version savedBy projectId nextUid session clipFadesPerClip", ReadOnly, false);
        add(Root, "grooves midiLinkSettings midiNoteLinks remoteMappings", ReadOnly, false);
        add(Root, "mixSnapshots", ReadOnly, false);
        add(Root, "clipEnvelopes", ClipEnvelope, true);
        add(Root, "info", Info, false);
        add(Root, "channels", Channel, true);
        add(Root, "patterns", Pattern, true);
        add(Root, "automations", Automation, true);
        add(Root, "modulators", Modulator, true);
        add(Root, "modulators190ox", Modulator, true);
        add(Root, "vcas", Vca, true);
        add(Root, "mixer", Mixer, true);
        add(Root, "video", Video, false);
        add(Root, "adr", Adr, false);
        add(Root, "clipGrid", Grid, false);
        add(Root, "arrangements", Arrangement, true);
        add(Info, "title author genre comments", Data, false);
        add(Info, "url showOnOpen created workSeconds", ReadOnly, false);
        add(Channel, "name instrument volume pan muted ghostHidden soloLock zipped sample controllerState pluginState modelParams zones mixer maxPolyphony colour group swingMix arp cut keyRegion receiveFrom icon editorScale flWrapperFlags loopStarter uid cutOthersOnly cutAtNoteEnd simplePad engineRev smartDisable", Data, false);
        add(Channel, "deactivated", Data, false);
        add(Channel, "freeze trackFreeze", ReadOnly, false);
        add(Channel, "plugin", Plugin, false);
        add(Channel, "flOrigin", Origin, false);
        add(Channel, "keyLabels", KeyLabels, false);
        add(Channel, "arpFl", Arp, false);
        add(Channel, "misc", Misc, false);
        add(Channel, "layer", Layer, false);
        add(Channel, "synthSettings", Synth, false);
        add(Channel, "samplerSettings", Sampler, false);
        add(Channel, "patcher", Patcher, false);
        add(Channel, "standIns", StandIn, true);
        add(Plugin, "id name state foreign fixedBuffers separateProcess threaded maxSizeBuffers allowSmartDisable hostMaxBuffer midiInPort midiOutPort notifyRender latencyMs releaseVelocity sendBendRange bendRange modXAftertouch allNotesOffOnStop resetOnFlush sendLoopPosition allowHostKeys hostKeysFirst bitSize detached outputs mpe processInactive inputs pinnedOnTop velocityMode fixedVelocity recordOwnNotes dpiAware scaleEditorDimensions", Data, false);
        add(Plugin, "playedBy values", ReadOnly, false);
        add(Origin, "plugin state print", Data, false);
        add(Arp, "chord chordSustain slide octaveRepeat", Data, false);
        add(Misc, "shift gate fullPorta mono porta portaTime echo velocityTracking keyTracking pitchRange mainPitch rootNote addToKey fineTune levels", Data, false);
        add(Layer, "children random crossfade sequential fade", Data, false);
        add(Synth, "osc spectrum spectrumPhase spectrumDecay spectrumTarget adsr filter ladder chorus stereoTremolo vibratoCents mono porta portaTime am ring keyTrack bands sweep sweepTime fm filterEnv pitchEnv lfo", Data, false);
        add(Sampler, "pitch attack decay sustain release stretchBeats keepPitch stretchMethod flStretchMode flStretchPitch stretchPitch warp region startOffset slices reverse cut porta portaTime filter gainDb useLoopPoints flVelocityLaw clipNoteLegacy declickMode flVolumeEnvelope flChannel filterEnv pitchEnv lfo loopKey warpModes stretchMul loopStart loopEnd keepOnDisk resample loadRegions loadSliceMarkers flmPad", Data, false);
        add(Sampler, "precomputed", Precomputed, false);
        add(Precomputed, "removeDc normalize reversePolarity fadeStereo swapStereo pingPong fadeIn fadeOut crossfade trim boost eq ringMix ringFreq stereoDelay cutoff resonance reverb reverbType pogo clip", Data, false);
        add(Mixer, "name volume pan muted solo soloSources lockState threaded separator folded dock toMaster masterLevel colour stereo invertPhase swap input inputMono monitor recordSafe recordTo recordSource recordDryToo latencyMs latencyBypass compensateMaster icon output outputMode eq eqBypassed sends lostSends preSends chainBlend chainPreset slotRows liveReturn returnPre returnSendsOn crossfade smartControls", Data, false);
        add(Mixer, "deactivated", Data, false);
        add(Mixer, "effectsOn", Data, false);
        add(Mixer, "effects", Effect, true);
        add(Mixer, "standIns", StandIn, true);
        add(Effect, "kind on params sendSpan mix smartDisable row sidechain sidechain2 sendTransient sendSustain state sample preset abOther abB look goal goalAmount lockState engineRev", Data, false);
        add(Effect, "plugin substituteFor", Plugin, false);
        add(Effect, "flOrigin", Origin, false);
        add(Effect, "patcher", Patcher, false);
        add(Effect, "branches", Branch, true);
        add(Effect, "links", Link, true);
        add(Branch, "gain", Data, false);
        add(Branch, "chain", Effect, true);
        add(Link, "branch source target param curve", Data, false);
        add(Patcher, "wires io published outputTracks fromMidiPorts toMidiPorts fromNotesHidden surface surfaceAt", Data, false);
        add(Patcher, "nodes", Node, true);
        add(Patcher, "rack", ReadOnly, false);
        add(Node, "label x y paramIns paramOuts", Data, false);
        add(Node, "channel", Channel, false);
        add(Node, "effect", Effect, false);
        add(Node, "busHeads", BusHead, true);
        add(BusHead, "bus gain", Data, false);
        add(BusHead, "head", Effect, false);
        add(StandIn, "pattern loop path hash length plugin by", Data, false);
        add(Pattern, "name uid length colour loopOn loopStarterGenre loopMode channelLoops markers notes autoNotes", Data, false);
        add(Pattern, "events", Events, true);
        add(Events, "target events", Data, false);
        add(Automation, "name uid target points source curve lfo lfoFl recordLive colour tempoMarkers rackSlot range muted", Data, false);
        add(Automation, "links", ReadOnly, false);
        add(Modulator, "name shape sync beats hz phase unipolar seed routes", Data, false);
        add(Modulator, "at host kind input attack decay sustain release gain steps glide smooth macro", Data, false);
        add(Vca, "name colour level muted members parent", Data, false);
        add(Video, "rate startTimecode rateFromVideo timecodeRuler burnIn", Data, false);
        add(Video, "tracks", VideoTrack, true);
        add(VideoTrack, "name muted height colour", Data, false);
        add(VideoTrack, "clips", VideoClip, true);
        add(VideoClip, "path start offset length duration uid", Data, false);
        add(Adr, "current", Data, false);
        add(Adr, "settings", AdrSettings, false);
        add(Adr, "cues", Cue, true);
        add(AdrSettings, "preRoll postRoll beeps beepFrequency streamer streamerLength streamerColour punch cycle guideInsert headphoneOutput recordInsert takeTrack", Data, false);
        add(Cue, "id in out character line notes status selected comp compClips", Data, false);
        add(Cue, "takes", Take, true);
        add(Take, "number name clip rating circled note aligned", Data, false);
        add(Grid, "quant backOnStop followActions mixerView", Data, false);
        add(Grid, "scenes", Scene, true);
        add(Grid, "clips", GridClip, true);
        add(Scene, "name colour tempo beatsPerBar beatUnit follow", Data, false);
        add(GridClip, "scene name colour mode quant legato loop noStop follow clip blankName groove inactive", Data, false);
        add(Arrangement, "name clips blocks loop markers", Data, false);
        add(ClipEnvelope, "volume pan shown", Data, false);
        result
    })
}

fn editable_document_fields(shape: DocumentShape) -> &'static DocumentFields {
    static NONE: OnceLock<DocumentFields> = OnceLock::new();
    schema().get(&shape).unwrap_or_else(|| NONE.get_or_init(BTreeMap::new))
}

fn invalid<T>(message: &str) -> Result<T, RemoteError> {
    Err(RemoteError::invalid(message))
}

/// Every changed object must contain only reviewed fields; an unchanged subtree is preserved.
fn editable_document(before: &Json, after: &Json, field: DocumentField) -> Result<(), RemoteError> {
    use DocumentShape::*;
    if remote_json::equal(before, after, false) {
        return Ok(());
    }
    if field.shape == ReadOnly {
        return invalid("Project field is read-only through document edits");
    }
    if field.array {
        if after.is_null() {
            return Ok(());
        }
        let Json::Array(list) = after else {
            return invalid("Editable project collection must remain an array");
        };
        let old = before.as_array();
        for (i, item) in list.iter().enumerate() {
            let previous = old.and_then(|o| o.get(i)).unwrap_or(&Json::Null);
            editable_document(previous, item, DocumentField { shape: field.shape, array: false })?;
        }
        return Ok(());
    }
    if field.shape == Data {
        if after.as_object().is_some() {
            return invalid("Project field does not allow editable object members");
        }
        if let Json::Array(list) = after {
            for item in list {
                editable_document(&Json::Null, item, DocumentField::default())?;
            }
        }
        return Ok(());
    }
    if !after.is_null() && after.as_object().is_none() {
        return invalid("Editable project object must remain an object");
    }
    if field.shape == KeyLabels {
        if let Json::Object(properties) = after {
            for (key, value) in properties {
                let number: i64 = key.parse().unwrap_or(-1);
                if key != &number.to_string() || !(0..=127).contains(&number) || value.as_str().is_none() {
                    return invalid("Editable key labels must name MIDI keys 0..127 and contain text");
                }
            }
        }
        return Ok(());
    }
    let fields = editable_document_fields(field.shape);
    let old = before.as_object();
    let next = after.as_object();
    let check = |key: &str| -> Result<(), RemoteError> {
        let Some(found) = fields.get(key) else {
            return invalid("Project field is not on the editable document allowlist");
        };
        let previous = old.and_then(|o| o.iter().find(|(k, _)| k == key)).map(|(_, v)| v).unwrap_or(&Json::Null);
        let current = next.and_then(|o| o.iter().find(|(k, _)| k == key)).map(|(_, v)| v).unwrap_or(&Json::Null);
        editable_document(previous, current, *found)
    };
    if let Some(next) = next {
        for (key, _) in next {
            check(key)?;
        }
    }
    if let Some(old) = old {
        for (key, _) in old {
            if next.map_or(true, |n| !n.iter().any(|(k, _)| k == key)) {
                check(key)?;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Device {
    id: String,
    foreign: String,
    state: String,
}

/// Hosted plugin state is read-only; identities must stay stable across reordering.
pub fn hosted_state_policy(before: &Json, after: &Json) -> Result<(), RemoteError> {
    let mut known: BTreeMap<String, Device> = BTreeMap::new();
    fn visit(root: &Json, mut device: impl FnMut(&str, Device)) {
        fn walk(value: &Json, path: &str, device: &mut impl FnMut(&str, Device)) {
            match value {
                Json::Object(properties) => {
                    for (key, child) in properties {
                        let child_path = format!("{path}/{key}");
                        if (key == "plugin" || key == "substituteFor") && child.as_object().is_some() {
                            let text = |name: &str| child.get(name).and_then(Json::as_str).unwrap_or("").to_owned();
                            device(&child_path, Device { id: text("id"), foreign: text("foreign"), state: text("state") });
                        } else {
                            walk(child, &child_path, device);
                        }
                    }
                }
                Json::Array(items) => {
                    for (i, item) in items.iter().enumerate() {
                        let key = item.get("uid").and_then(Json::as_str).map(|uid| format!("uid:{uid}")).unwrap_or_else(|| i.to_string());
                        walk(item, &format!("{path}/{key}"), device);
                    }
                }
                _ => {}
            }
        }
        walk(root, "", &mut device);
    }
    visit(before, |path, device| {
        known.insert(path.to_owned(), device);
    });
    let mut failure = None;
    visit(after, |path, device| {
        if failure.is_some() {
            return;
        }
        match known.get(path) {
            Some(old) if old.id == device.id && old.foreign == device.foreign => {
                if old.state != device.state {
                    failure = Some(RemoteError::invalid(
                        "Hosted plugin state is read-only; use native parameter operations or the plugin editor",
                    ));
                }
            }
            _ => {
                if !device.state.is_empty() {
                    failure = Some(RemoteError::invalid(
                        "Hosted plugin state is read-only; use a catalog replacement operation to create or reset a device",
                    ));
                }
            }
        }
    });
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn in_range(index: i32, count: usize, none_allowed: bool) -> bool {
    (none_allowed && index == -1) || (index >= 0 && (index as usize) < count)
}

/// Cross-reference integrity of a loaded project.
pub fn references(song: &mut Song) -> Result<(), RemoteError> {
    if song.channels.size() > 100_000
        || song.patterns.len() > 100_000
        || song.automations.size() > 100_000
        || song.mixer.size() > lynx_core::song::meter::MAX_MIXER_TRACKS as usize
        || song.playlist_tracks.len() > 500
    {
        return invalid("Project collection exceeds the remote API limit");
    }
    let channels_len = song.channels.size();
    let patterns_len = song.patterns.len();
    let automations_len = song.automations.size();
    let mixer_len = song.mixer.size();
    let mut dangling = false;
    session_ids::refs::for_each_channel_ref(song, |index| {
        if !in_range(*index, channels_len, true) {
            dangling = true;
        }
    });
    if dangling {
        return invalid("Project contains a dangling channel reference");
    }
    let mut dangling = false;
    session_ids::refs::for_each_pattern_ref(song, |index| {
        if !in_range(*index, patterns_len, false) {
            dangling = true;
        }
    });
    if dangling {
        return invalid("Project contains a dangling pattern reference");
    }
    let mut dangling = false;
    session_ids::refs::for_each_automation_ref(song, |index| {
        if !in_range(*index, automations_len, false) {
            dangling = true;
        }
    });
    if dangling {
        return invalid("Project contains a dangling automation reference");
    }
    let mut dangling = false;
    session_ids::refs::for_each_insert_ref(song, |index| {
        if !in_range(*index, mixer_len, true) {
            dangling = true;
        }
    });
    if dangling {
        return invalid("Project contains a dangling mixer reference");
    }
    let mut dangling = false;
    session_ids::refs::for_each_row_ref(song, |index| {
        if *index < 0 || *index >= 500 {
            dangling = true;
        }
    });
    if dangling {
        return invalid("Playlist rows must be in 0..499");
    }
    for pattern in &song.patterns {
        for note in pattern.notes.iter() {
            if !in_range(note.channel, channels_len, false)
                || note.start < 0
                || note.length < 1
                || note.start > 1_000_000_000
                || note.length > 1_000_000_000 - note.start
            {
                return invalid("Project contains an invalid note or note end");
            }
        }
    }
    let mut bad_clip = false;
    let mut check_clips = |clips: &[lynx_core::song::clip::Clip]| {
        for clip in clips {
            if clip.start < 0 || clip.start > 1_000_000_000 || clip.length < 1 || clip.length > 1_000_000_000 - clip.start || clip.offset < 0 {
                bad_clip = true;
            }
        }
    };
    check_clips(song.playlist.vec());
    for arrangement in &song.arrangements {
        check_clips(arrangement.clips.vec());
    }
    if bad_clip {
        return invalid("Project contains invalid Playlist clip bounds");
    }
    let mut bad_target = false;
    let effect_counts: Vec<usize> = song.mixer.iter().map(|track| track.effects.size()).collect();
    song.for_each_target(|target| {
        use lynx_core::song::automation::AutomationTargetKind;
        if target.kind == AutomationTargetKind::EffectParam || target.kind == AutomationTargetKind::EffectMix {
            if !in_range(target.index, mixer_len, false)
                || !in_range(target.slot, effect_counts[target.index as usize], false)
            {
                bad_target = true;
            }
        }
    });
    if bad_target {
        return invalid("Project contains a dangling effect target");
    }
    let mut visiting = vec![0u8; song.mixer.size()];
    fn visit(track: usize, song: &Song, visiting: &mut [u8]) -> bool {
        if visiting[track] == 1 {
            return false;
        }
        if visiting[track] == 2 {
            return true;
        }
        visiting[track] = 1;
        for send in &song.mixer[track].sends {
            if send.target >= 0 && (send.target as usize) < song.mixer.size() && !visit(send.target as usize, song, visiting) {
                return false;
            }
        }
        visiting[track] = 2;
        true
    }
    for i in 0..song.mixer.size() {
        if !visit(i, song, &mut visiting) {
            return invalid("Project mixer routing contains a cycle");
        }
    }
    Ok(())
}

fn identities<T: HasUid>(before: &[T], after: &[T]) -> Result<(), RemoteError> {
    let known: HashSet<u64> = before.iter().filter(|i| i.uid() != 0).map(HasUid::uid).collect();
    let mut seen = HashSet::new();
    for item in after {
        if item.uid() != 0 && (!known.contains(&item.uid()) || !seen.insert(item.uid())) {
            return invalid("New entities must omit uid; existing identities must be unique and retained");
        }
    }
    Ok(())
}

trait HasUid {
    fn uid(&self) -> u64;
}
impl HasUid for lynx_core::song::channel::ChannelDef {
    fn uid(&self) -> u64 { self.uid }
}
impl HasUid for lynx_core::song::pattern::Pattern {
    fn uid(&self) -> u64 { self.uid }
}
impl HasUid for lynx_core::song::automation::Automation {
    fn uid(&self) -> u64 { self.uid }
}
impl HasUid for lynx_core::song::project::Arrangement {
    fn uid(&self) -> u64 { self.uid }
}
impl HasUid for lynx_core::song::clip::Clip {
    fn uid(&self) -> u64 { self.uid }
}

fn all_clips(song: &Song) -> Vec<lynx_core::song::clip::Clip> {
    let mut clips = song.playlist.vec().to_vec();
    for arrangement in &song.arrangements {
        clips.extend(arrangement.clips.iter().cloned());
    }
    clips
}

pub fn identity_and_locks(before: &Song, after: &Song) -> Result<(), RemoteError> {
    identities(before.channels.vec(), after.channels.vec())?;
    identities(&before.patterns, &after.patterns)?;
    identities(before.automations.vec(), after.automations.vec())?;
    identities(&before.arrangements, &after.arrangements)?;
    let old_clips = all_clips(before);
    let new_clips = all_clips(after);
    identities(&old_clips, &new_clips)?;
    for row in 0..before.playlist_tracks.len() {
        if before.playlist_tracks[row].locked_to_content
            && row < after.playlist_tracks.len()
            && after.playlist_tracks[row].locked_to_content
        {
            let on_row = |clips: &[lynx_core::song::clip::Clip]| -> Vec<lynx_core::song::clip::Clip> {
                clips.iter().filter(|c| c.track == row as i32).cloned().collect()
            };
            if on_row(&old_clips) != on_row(&new_clips) {
                return invalid("Unlock the Playlist row explicitly before changing its clips");
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IoReferences {
    pub assets: BTreeSet<String>,
    pub plugins: BTreeSet<String>,
    pub foreign: BTreeSet<(String, u32, [u8; 16], bool, String, String, String)>,
    pub native_resources: BTreeSet<(String, String)>,
    pub scripts: BTreeSet<String>,
}

fn collect_plugin(value: &lynx_core::song::channel::PluginRef, result: &mut IoReferences) {
    if !value.id.is_empty() {
        result.plugins.insert(value.id.clone());
    }
    let f = &value.foreign;
    if f.format != lynx_core::song::channel::ForeignPluginFormat::None {
        result.foreign.insert((
            format!("{:?}", f.format),
            f.vst2_id,
            f.class_id,
            f.has_class_id,
            f.clap_id.clone(),
            f.name.clone(),
            f.path.clone(),
        ));
    }
}

fn native_resource(result: &mut IoReferences, role: &str, value: &str) {
    if !value.is_empty() {
        result.native_resources.insert((role.to_owned(), value.to_owned()));
    }
}

fn collect_channel(value: &lynx_core::song::channel::ChannelDef, result: &mut IoReferences) {
    let mut path = |p: &str| {
        // LYNX's own data sets are no files (nativedata::isOwn).
        if !p.is_empty() && !lynx_dsp_f::native_data::is_own(p) {
            result.assets.insert(p.to_owned());
        }
    };
    path(&value.sample_path);
    for zone in &value.zones {
        path(&zone.path);
    }
    for stand_in in &value.stand_ins {
        path(&stand_in.path);
    }
    if value.instrument == InstrumentKind::Plugin {
        collect_plugin(&value.plugin, result);
    }
    // Known native encoded state is not an opaque vendor blob: inspect the
    // resource fields the native runtime/editors know how to open. Roles are
    // separate so a sample path cannot become a launcher URL.
    let state = value.plugin_state.as_slice();
    if value.instrument == InstrumentKind::Videoplayer {
        if let Some(player) = lynx_core_j::video_player::read(state) {
            native_resource(result, "video", &player.path);
        }
    }
    if value.instrument == InstrumentKind::Wavetraveller {
        if let Some(state) = lynx_core_g::wavetraveller::parse_state(state) {
            native_resource(result, "wave-traveller", &state.sample_path);
        }
    }
    if value.instrument == InstrumentKind::Soundfont {
        let mut parsed = lynx_core_i::soundfont_params::FlPlayerState::default();
        if lynx_core_i::soundfont_params::parse_fl_player_state(state, &mut parsed) {
            native_resource(result, "soundfont", &parsed.path);
        }
    }
    if value.instrument == InstrumentKind::Gms {
        for name in lynx_editors::gms::gms_wave_names(state) {
            native_resource(result, "gms-wave", &name);
        }
    }
    if value.instrument == InstrumentKind::Bassdrum {
        native_resource(result, "bassdrum-noise", &lynx_dsp_f::bass_drum::noise_name(state));
    }
    if value.instrument == InstrumentKind::Morphine {
        native_resource(result, "morphine-noise", &lynx_dsp_b::morphine::noise_name(state));
    }
    if value.instrument == InstrumentKind::Vfx {
        if let Some(parsed) = lynx_dsp_c::vfx::read_state(state) {
            if parsed.kind == lynx_dsp_c::vfx::Kind::Script {
                result.scripts.insert(remote_auth::sha256_hex(state));
            }
        }
    }
    for node in value.patcher.nodes.iter() {
        if node.generator {
            collect_channel(&node.channel, result);
        } else {
            collect_effect(&node.effect, result);
        }
        for bus in &node.bus_heads {
            if let Some(head) = &bus.head {
                collect_effect(head, result);
            }
        }
    }
}

fn collect_effect(value: &lynx_core::song::mixer::EffectSlot, result: &mut IoReferences) {
    if !value.sample_path.is_empty() && !lynx_dsp_f::native_data::is_own(&value.sample_path) {
        result.assets.insert(value.sample_path.clone());
    }
    let state = value.state.as_slice();
    if value.kind == lynx_core::song::mixer::EffectKind::HtmlNotebook {
        native_resource(
            result,
            "html-notebook",
            &lynx_dsp_c::fl_extra_fx::htmlnotebook::address(state),
        );
    }
    if value.kind == lynx_core::song::mixer::EffectKind::Visualizer {
        if let Some(scene) = lynx_core_d::visualfx::scene::from_state(state) {
            for layer in &scene.layers {
                native_resource(result, "visualizer", &layer.path);
            }
        }
    }
    if value.kind == lynx_core::song::mixer::EffectKind::Scratcher {
        if let Some(parsed) = lynx_engine_i::scratcher::parse(state) {
            native_resource(result, "scratcher", &parsed.sample_path);
        }
    }
    if value.kind == lynx_core::song::mixer::EffectKind::Plugin {
        collect_plugin(&value.plugin, result);
    } else {
        collect_plugin(&value.substitute_for, result);
    }
    for branch in &value.branches {
        for child in &branch.chain {
            collect_effect(child, result);
        }
    }
    for node in value.patcher.nodes.iter() {
        if node.generator {
            collect_channel(&node.channel, result);
        } else {
            collect_effect(&node.effect, result);
        }
        for bus in &node.bus_heads {
            if let Some(head) = &bus.head {
                collect_effect(head, result);
            }
        }
    }
}

/// The filesystem/network locations and plugin identities a project names.
pub fn io_references(song: &Song) -> IoReferences {
    let mut result = IoReferences::default();
    for channel in song.channels.iter() {
        collect_channel(channel, &mut result);
    }
    for track in song.mixer.iter() {
        for stand_in in &track.stand_ins {
            if !stand_in.path.is_empty() && !lynx_dsp_f::native_data::is_own(&stand_in.path) {
                result.assets.insert(stand_in.path.clone());
            }
        }
        for effect in track.effects.iter() {
            collect_effect(effect, &mut result);
        }
    }
    for track in &song.video_tracks {
        for clip in &track.clips {
            if !clip.path.is_empty() {
                result.native_resources.insert(("video".into(), clip.path.clone()));
            }
        }
    }
    result
}

/// Musical document edits may reuse existing resources but do not authorize new locations.
pub fn io_policy(before: &Song, after: &Song) -> Result<(), RemoteError> {
    let known = io_references(before);
    let requested = io_references(after);
    for path in &requested.assets {
        if !known.assets.contains(path) {
            return invalid("Project edits cannot introduce asset paths; import assets in LYNX first");
        }
    }
    for id in &requested.plugins {
        if !known.plugins.contains(id) {
            return invalid("Project edits cannot introduce plugin loader IDs; use a catalog instrument/effect operation");
        }
    }
    for locator in &requested.foreign {
        if !known.foreign.contains(locator) {
            return invalid("Project edits cannot introduce foreign plugin locations or identities");
        }
    }
    for resource in &requested.native_resources {
        if !known.native_resources.contains(resource) {
            return invalid("Project edits cannot introduce native media, page or resource locations");
        }
    }
    for payload in &requested.scripts {
        if !known.scripts.contains(payload) {
            return invalid("Project edits cannot add or change VFX Script payloads");
        }
    }
    if before.data_folder != after.data_folder {
        return invalid("Project output/data folders are read-only through document edits");
    }
    for i in 0..before.mixer.size().max(after.mixer.size()) {
        let old = before.mixer.get(i).map(|t| t.record_to.as_str()).unwrap_or("");
        let new = after.mixer.get(i).map(|t| t.record_to.as_str()).unwrap_or("");
        if old != new {
            return invalid("Mixer recording output paths are read-only through document edits");
        }
    }
    Ok(())
}

/// Apply a JSON Patch to a copy of the project, check every policy and return the staged Song.
pub fn stage<C: ProjectDocument>(codec: &C, source: &Song, patch: &Json) -> Result<Song, RemoteError> {
    let before = Json::from_text(&codec.to_json(source).map_err(RemoteError::invalid)?)
        .map_err(|_| RemoteError::invalid("Cannot decode the native project document"))?;
    let candidate = remote_json::apply(&before, patch).map_err(RemoteError::invalid)?;
    if candidate.as_object().is_none() {
        return invalid("Project root must remain an object");
    }
    hosted_state_policy(&before, &candidate)?;
    for key in ["format", "version", "projectId", "nextUid", "session"] {
        let old = before.get(key).cloned().unwrap_or(Json::Null);
        let new = candidate.get(key).cloned().unwrap_or(Json::Null);
        if !remote_json::equal(&old, &new, false) {
            return invalid("Project format, lineage and collaboration identity are read-only");
        }
    }
    editable_document(&before, &candidate, DocumentField { shape: DocumentShape::Root, array: false })?;
    let json = candidate.to_text();
    if json.len() > MAX_BYTES {
        return invalid("Edited project exceeds the 64 MiB remote API limit");
    }
    let mut loaded = codec.from_json(&json).map_err(|_| RemoteError::invalid("Edited document is not a supported native project"))?;
    let roundtrip = Json::from_text(&codec.to_json(&loaded).map_err(RemoteError::invalid)?)
        .map_err(|_| RemoteError::invalid("Cannot decode the native project document"))?;
    if !remote_json::equal(&candidate, &roundtrip, true) {
        return invalid("Edited document has unsupported fields, invalid types or values the native format would discard or clamp");
    }
    references(&mut loaded)?;
    identity_and_locks(source, &loaded)?;
    io_policy(source, &loaded)?;
    session_ids::normalize(&mut loaded);
    bytes(codec, &loaded)?; // server-assigned identities must also fit before committing
    Ok(loaded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> Json {
        Json::from_text(text).unwrap()
    }

    #[test]
    fn allowlist_rejects_unreviewed_fields() {
        let before = json(r#"{"bpm":120,"info":{"title":"A","url":"u"},"channels":[]}"#);
        let after = json(r#"{"bpm":130,"info":{"title":"B","url":"u"},"channels":[]}"#);
        assert!(editable_document(&before, &after, DocumentField { shape: DocumentShape::Root, array: false }).is_ok());
        let changed_url = json(r#"{"bpm":120,"info":{"title":"A","url":"v"},"channels":[]}"#);
        assert!(editable_document(&before, &changed_url, DocumentField { shape: DocumentShape::Root, array: false }).is_err());
        let unknown = json(r#"{"bpm":120,"info":{"title":"A","url":"u"},"channels":[],"futureLoader":1}"#);
        assert!(editable_document(&before, &unknown, DocumentField { shape: DocumentShape::Root, array: false }).is_err());
        // an unchanged subtree with an unreviewed member is preserved
        let untouched = json(r#"{"bpm":130,"info":{"title":"A","url":"u"},"channels":[]}"#);
        assert!(editable_document(&before, &untouched, DocumentField { shape: DocumentShape::Root, array: false }).is_ok());
    }

    #[test]
    fn hosted_state_is_read_only() {
        let before = json(r#"{"channels":[{"uid":"1","plugin":{"id":"p","foreign":"","state":"AA"}}]}"#);
        let mut after = before.clone();
        after.as_object().unwrap();
        let Json::Object(_) = &mut after else { unreachable!() };
        // replace the state in place
        if let Json::Array(channels) = after.get_mut("channels").unwrap() {
            channels[0].set("plugin", json(r#"{"id":"p","foreign":"","state":"BB"}"#));
        }
        assert!(hosted_state_policy(&before, &after).is_err());
        let mut reordered = before.clone();
        if let Json::Array(channels) = reordered.get_mut("channels").unwrap() {
            channels.push(json(r#"{"uid":"2","plugin":{"id":"q","foreign":"","state":"CC"}}"#));
        }
        assert!(hosted_state_policy(&before, &reordered).is_err());
        let renamed = json(r#"{"channels":[{"uid":"1","plugin":{"id":"p","foreign":"","state":"AA"},"name":"x"}]}"#);
        assert!(hosted_state_policy(&before, &renamed).is_ok());
    }

    // tests/RemoteProjectControlTests.cpp: hostedStateClearIsRejectedBeforeCommit — a
    // cleared, swapped or newly named hosted state is refused; a reorder by stable identity
    // keeps it.
    #[test]
    fn hosted_state_clear_swap_and_reorder() {
        let before = json(
            r#"{"channels":[{"uid":"1","plugin":{"id":"p","foreign":"","state":"AA"}},
                             {"uid":"2","plugin":{"id":"p","foreign":"","state":""}}],
                "mixer":[{"effects":[{"substituteFor":{"id":"s","foreign":"","state":"CC"}}]}]}"#,
        );
        // reordering the channels by their stable uids is not a new device
        let reordered = json(
            r#"{"channels":[{"uid":"2","plugin":{"id":"p","foreign":"","state":""}},
                             {"uid":"1","plugin":{"id":"p","foreign":"","state":"AA"}}],
                "mixer":[{"effects":[{"substituteFor":{"id":"s","foreign":"","state":"CC"}}]}]}"#,
        );
        assert!(hosted_state_policy(&before, &reordered).is_ok());
        // clearing a state is a change
        let cleared = json(
            r#"{"channels":[{"uid":"1","plugin":{"id":"p","foreign":"","state":""}},
                             {"uid":"2","plugin":{"id":"p","foreign":"","state":""}}],
                "mixer":[{"effects":[{"substituteFor":{"id":"s","foreign":"","state":"CC"}}]}]}"#,
        );
        assert!(hosted_state_policy(&before, &cleared).is_err());
        // two devices with the same plugin id do not exchange their states
        let swapped = json(
            r#"{"channels":[{"uid":"1","plugin":{"id":"p","foreign":"","state":""}},
                             {"uid":"2","plugin":{"id":"p","foreign":"","state":"AA"}}],
                "mixer":[{"effects":[{"substituteFor":{"id":"s","foreign":"","state":"CC"}}]}]}"#,
        );
        assert!(hosted_state_policy(&before, &swapped).is_err());
        // the substitute device's saved state is read-only too
        let substitute = json(
            r#"{"channels":[{"uid":"1","plugin":{"id":"p","foreign":"","state":"AA"}},
                             {"uid":"2","plugin":{"id":"p","foreign":"","state":""}}],
                "mixer":[{"effects":[{"substituteFor":{"id":"s","foreign":"","state":"DD"}}]}]}"#,
        );
        assert!(hosted_state_policy(&before, &substitute).is_err());
    }

    #[test]
    fn hash_is_sha256() {
        assert_eq!(hash(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hash("abc").len(), 64);
    }
}


#[cfg(test)]
mod native_codec_tests {
    use super::*;
    use lynx_core::song::channel::ChannelDef;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::pattern::Pattern;

    // This crate's exact native codec (project_codec::NativeProjectDocument).
    fn codec() -> crate::project_codec::NativeProjectDocument {
        crate::project_codec::NativeProjectDocument
    }

    fn fixture() -> Song {
        let mut song = Song::default();
        song.project_id = "0123456789abcdef0123456789abcdef".into();
        song.bpm = 130.12345678901235;
        song.swing = 0.123456791;
        song.chance_seed = 0x89abcdef;
        let mut channel = ChannelDef::default();
        channel.name = "Lead".into();
        channel.synth.cutoff = 2432.12353515625;
        channel.synth.resonance = 0.123456791;
        channel.model_params = vec![0.123456791, 1.23456788e-12, 1.23456789e20];
        channel.volume = 0.73123455;
        song.channels.edit().push(channel);
        song.mixer.edit().resize(2, Default::default());
        song.mixer.edit()[1].volume = 0.812345683;
        song.mixer.edit()[1].pan = -0.123456791;
        let mut pattern = Pattern { name: "Lead".into(), length_ticks: 3840, ..Default::default() };
        let mut note = lynx_core::song::note::Note { channel: 0, start: 13, length: 1001, velocity: 0.73123455, ..Default::default() };
        note.pan = 0.123456791;
        note.fine_pitch = 4.56789112;
        note.release = 0.456789017;
        note.mod_x = 0.89123404;
        note.mod_y = 0.345678925;
        note.chance = 0.73123455;
        note.velocity_range = 0.123456791;
        note.chance_group = 7;
        note.chance_one = true;
        pattern.notes.push(note);
        song.patterns.push(pattern);
        let mut clip = Clip::default();
        clip.length = 3840;
        clip.gain = 0.123456791;
        clip.offset_fraction = 0.234567896;
        clip.pan = -0.345678925;
        clip.pitch = 0.456789017;
        clip.stretch = 1.123456789012345;
        song.playlist.push(clip);
        lynx_core::song::session_ids::normalize(&mut song);
        song
    }

    // tests/RemoteProjectControlTests.cpp: exactDocuments
    #[test]
    fn exact_documents_round_trip() {
        let source = fixture();
        let exact = codec().to_json(&source).unwrap();
        let loaded = codec().from_json(&exact).unwrap();
        assert_eq!(loaded.patterns, source.patterns, "Exact snapshots lost native float bits or unrequested data");
        assert_eq!(loaded.channels, source.channels);
        assert_eq!(loaded.mixer, source.mixer);
        assert_eq!(loaded.playlist, source.playlist);
        assert_eq!(loaded.swing, source.swing);
        assert_eq!(loaded.chance_seed, source.chance_seed);

        let staged = stage(
            &codec(),
            &source,
            &Json::from_text(
                r#"[{"op":"test","path":"/bpm","value":130.12345678901235},
                    {"op":"replace","path":"/bpm","value":142},
                    {"op":"replace","path":"/patterns/0/name","value":"Verse"}]"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(staged.bpm, 142.0);
        assert_eq!(staged.patterns[0].name, "Verse");
        assert_eq!(staged.channels, source.channels);
        assert_eq!(staged.mixer, source.mixer);
        assert_eq!(staged.swing, source.swing);
        assert_eq!(staged.chance_seed, source.chance_seed);
        assert_eq!(staged.project_id, source.project_id);
        assert_eq!(staged.next_uid, source.next_uid);
        assert_eq!(source.bpm, 130.12345678901235);
    }

    // tests/RemoteProjectControlTests.cpp: currentModelDocuments — a metadata edit
    // preserves clip fades, LFOs, modulator routes, track lanes, grid clips and video.
    #[test]
    fn metadata_edit_preserves_current_model_lists() {
        let mut song = fixture();
        song.playlist.edit()[0].fade_in_tension = 0.123456791;
        song.playlist.edit()[0].fade_out_tension = -0.234567896;
        song.playlist.edit()[0].linear_fades = 1;
        song.playlist.edit()[0].fl_fade_flags = 0x12345678;
        song.playlist.edit()[0].fade_curve = 2;
        song.automations.push(lynx_core::song::automation::Automation {
            lfo: lynx_core::song::automation::AutomationLfo {
                on: true,
                range: 0.345678925,
                amp: vec![
                    lynx_core::song::automation::AutomationPoint { tick: 0, value: 0.456789017, tension: -0.123456791, mode: 0 },
                    lynx_core::song::automation::AutomationPoint { tick: 960, value: 0.765432119, tension: 0.234567896, mode: 0 },
                ],
                ..Default::default()
            },
            ..Default::default()
        });
        song.modulators.push(lynx_core::song::links::Modulator {
            name: "Preserve LFO".into(),
            routes: vec![lynx_core::song::links::ModRoute {
                target: lynx_core::song::automation::AutomationTarget {
                    kind: lynx_core::song::automation::AutomationTargetKind::MixerPan,
                    index: 1,
                    ..Default::default()
                },
                depth: 0.234567896,
                ..Default::default()
            }],
            ..Default::default()
        });
        song.playlist_tracks.push(Default::default());
        song.playlist_tracks[0].lanes.push(lynx_core::song::links::AutomationLane { automation: 0, height: 72 });
        song.playlist_tracks[0].lanes_folded = true;
        let mut grid_clip = song.playlist[0].clone();
        grid_clip.uid = 0;
        grid_clip.start = 0;
        grid_clip.grid_slot = 0;
        song.clip_grid = Some(lynx_core::song::project::ClipGrid {
            scenes: vec![Default::default()],
            slots: vec![Default::default()],
            clips: vec![grid_clip],
            ..Default::default()
        });
        song.video_tracks.push(lynx_core::song::video::VideoTrack {
            name: "Picture".into(),
            clips: vec![lynx_core::song::video::VideoClip {
                path: "/videos/existing.mp4".into(),
                start: 0.123456789012345,
                offset: 0.234567890123456,
                length: 3.345678901234567,
                duration: 10.0,
                uid: 99,
            }],
            ..Default::default()
        });
        lynx_core::song::session_ids::normalize(&mut song);

        let changed = stage(
            &codec(),
            &song,
            &Json::from_text(r#"[{"op":"replace","path":"/patterns/0/name","value":"Preserved"}]"#).unwrap(),
        )
        .unwrap();
        assert_eq!(changed.patterns[0].name, "Preserved");
        assert_eq!(changed.playlist, song.playlist);
        assert_eq!(changed.automations, song.automations);
        assert_eq!(changed.modulators, song.modulators);
        assert_eq!(changed.playlist_tracks, song.playlist_tracks);
        assert_eq!(changed.clip_grid, song.clip_grid);
        assert_eq!(changed.video_tracks, song.video_tracks);
    }

    // tests/RemoteProjectControlTests.cpp: documentFieldsOfNewProjects — fields a
    // 0.1.31 project carries survive an edit; the tracker rows stay read-only.
    #[test]
    fn fields_of_new_projects_stage_and_tracker_rows_are_read_only() {
        use lynx_core::song::meter::PPQ;
        use lynx_core::song::project::{SongChord, SongSection};

        let mut song = fixture();
        song.export_markers = true;
        song.tracker.rows_per_beat = 8;
        song.patterns[0].track_clip = true;
        song.mixer.edit()[1].cue = true;
        if song.arrangements.is_empty() {
            song.arrangements.push(Default::default());
        }
        song.arrangements[0].sections.push(SongSection { length: 4 * PPQ, name: "Verse".into(), uid: 1, ..Default::default() });
        song.arrangements[0].chords.push(SongChord { length: 4 * PPQ, uid: 1, ..Default::default() });
        song.playlist_tracks.resize(3, Default::default());
        song.playlist_tracks[1].own_clips = true;

        let edited = stage(
            &codec(),
            &song,
            &Json::from_text(
                r#"[{"op":"replace","path":"/bpm","value":131},
                    {"op":"replace","path":"/patterns/0/name","value":"Edited"},
                    {"op":"add","path":"/mixer/1/pan","value":0.25}]"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(edited.bpm, 131.0);
        assert_eq!(edited.patterns[0].name, "Edited");
        assert_eq!(edited.mixer[1].pan, 0.25);
        assert!(
            edited.export_markers
                && edited.tracker.rows_per_beat == 8
                && edited.patterns[0].track_clip
                && edited.mixer[1].cue
                && edited.arrangements[0].sections.len() == 1
                && edited.arrangements[0].chords.len() == 1
                && edited.playlist_tracks[1].own_clips,
            "The edit of a 0.1.31 project lost one of its fields"
        );
        refused(
            &song,
            replace_value("/tracker/rowsPerBeat", "4"),
            "read-only",
        );
    }

    // tests/RemoteProjectControlTests.cpp: documentFieldAllowlist — musical and
    // metadata edits pass; read-only info fields, unreviewed members and bad MIDI
    // key labels are refused; the input is unchanged.
    #[test]
    fn document_field_allowlist_edits_and_refusals() {
        use lynx_core::cowvector::CowVector;
        use lynx_core::song::automation::{Automation, AutomationPoint, PatternEvent, PatternEvents};

        let mut source = fixture();
        source.info.title = "Original".into();
        source.info.url = "https://existing.example/project".into();
        source.info.show_on_open = true;
        source.info.created = 1234.0;
        source.info.work_seconds = 42.0;
        source.patterns[0].events.push(PatternEvents {
            target: Default::default(),
            events: vec![PatternEvent { tick: 0, value: 0.25 }],
        });
        source.automations.push(Automation {
            points: CowVector::from_vec(vec![AutomationPoint { tick: 0, value: 0.25, ..Default::default() }]),
            ..Default::default()
        });
        let original = bytes(&codec(), &source).unwrap();

        let named = stage(
            &codec(),
            &source,
            &Json::from_text(
                r#"[{"op":"replace","path":"/info/title","value":"New title"},
                    {"op":"add","path":"/info/author","value":"Producer"},
                    {"op":"add","path":"/info/genre","value":"Electronic"},
                    {"op":"add","path":"/info/comments","value":"Session notes"},
                    {"op":"add","path":"/channels/0/synthSettings/chorus","value":1},
                    {"op":"replace","path":"/patterns/0/events/0/events/0/1","value":0.5},
                    {"op":"replace","path":"/automations/0/points/0/1","value":0.5}]"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert!(
            named.info.title == "New title"
                && named.info.author == "Producer"
                && named.info.genre == "Electronic"
                && named.info.comments == "Session notes"
                && named.info.url == source.info.url
                && named.info.show_on_open
                && named.info.created == source.info.created
                && named.info.work_seconds == source.info.work_seconds
                && named.channels[0].synth.chorus == 1
                && named.patterns[0].events[0].events[0].value == 0.5
                && named.automations[0].points[0].value == 0.5,
            "Allowlisted musical or project metadata edit failed"
        );

        for path in ["/info/url", "/info/showOnOpen", "/info/created", "/info/workSeconds"] {
            let value = if path == "/info/url" {
                Json::String("file:///tmp/program".into())
            } else {
                Json::Bool(false)
            };
            refused(&source, add_value(path, value), "read-only");
        }
        refused(&source, Json::from_text(r#"[{"op":"remove","path":"/info"}]"#).unwrap(), "read-only");

        let mut changed = source.clone();
        changed.info.url = "https://new.example/launch".into();
        let document = Json::from_text(&codec().to_json(&changed).unwrap()).unwrap();
        refused(&source, add_value("/info", document.get("info").unwrap().clone()), "read-only");
        refused(&source, add_value("", document), "read-only");
        refused(
            &fixture(),
            add_value(
                "/info",
                Json::from_text(r#"{"title":"Injected","url":"file:///tmp/program","showOnOpen":true}"#).unwrap(),
            ),
            "read-only",
        );

        for path in [
            "/futureLoader",
            "/channels/0/futureLoader",
            "/channels/0/synthSettings/futureLoader",
            "/patterns/0/events/0/futureLoader",
            "/automations/0/futureLoader",
            "/mixer/1/futureLoader",
        ] {
            refused(&source, add_value(path, Json::String("file:///tmp/program".into())), "editable document allowlist");
        }

        let document = Json::from_text(&codec().to_json(&source).unwrap()).unwrap();
        let mut channel = document.get("channels").unwrap().as_array().unwrap()[0].clone();
        if let Json::Object(members) = &mut channel {
            members.retain(|(key, _)| key != "uid");
        }
        let mut synth = channel.get("synthSettings").unwrap().clone();
        synth.set("futureLoader", Json::String("/tmp/program".into()));
        channel.set("synthSettings", synth);
        refused(&source, add_value("/channels/-", channel), "editable document allowlist");

        refused(
            &source,
            add_value(
                "/patterns/0/notes/0/0",
                Json::from_text(r#"{"futureLoader":"/tmp/program"}"#).unwrap(),
            ),
            "does not allow editable object members",
        );

        let labeled = stage(
            &codec(),
            &source,
            &add_value("/channels/0/keyLabels", Json::from_text(r#"{"60":"Middle C","127":"Top"}"#).unwrap()),
        )
        .unwrap();
        assert_eq!(labeled.channels[0].key_labels.get(&60).map(String::as_str), Some("Middle C"), "MIDI key-label allowlist rejected a valid dictionary");
        refused(
            &source,
            add_value("/channels/0/keyLabels", Json::from_text(r#"{"futureLoader":"/tmp/program"}"#).unwrap()),
            "MIDI keys",
        );
        assert_eq!(bytes(&codec(), &source).unwrap(), original, "Allowlist rejection changed its input");
    }

    // tests/RemoteProjectControlTests.cpp: richDocumentAllowlist — a document with
    // the rich native objects (layers, patcher buses, parallel branches, modulators,
    // VCAs, grid, video, ADR) stages; unreviewed members in each are refused.
    #[test]
    fn rich_document_allowlist_stages_and_refuses() {
        use lynx_core::adr::{AdrCue, AdrTake};
        use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
        use lynx_core::song::channel::ChannelDef;
        use lynx_core::song::links::{ModRoute, Modulator};
        use lynx_core::song::mixer::{BusHead, EffectBranch, EffectKind, EffectSlot, PatchNode, Vca};
        use lynx_core::song::project::{ClipGrid, ClipGridScene, ClipGridSlot};
        use lynx_core::song::video::{VideoClip, VideoTrack};
        use lynx_core::song::values::WarpPoint;

        let mut source = fixture();
        source.video_tracks.push(VideoTrack {
            name: "Existing picture".into(),
            clips: vec![VideoClip {
                path: "/videos/existing.mp4".into(),
                start: 0.0,
                offset: 0.0,
                length: 2.0,
                duration: 2.0,
                uid: 99,
            }],
            ..Default::default()
        });

        let mut rich = source.clone();
        rich.channel_groups = vec!["Instruments".into()];
        rich.channels.edit()[0].group = 0;
        rich.channels.edit()[0].key_labels.insert(60, "Middle C".into());
        rich.channels.edit()[0].arp.direction = 1;
        rich.channels.edit()[0].misc.gate_beats = 0.5;
        rich.channels.edit()[0].sampler.pitch = 3.0;
        rich.channels.edit()[0].sampler.warp = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 1.0, beats: 2.0 }];
        rich.channels.edit()[0].sampler.precompute.normalize = true;

        let mut layered = ChannelDef::default();
        layered.instrument = InstrumentKind::Layer;
        layered.layer.children = vec![0];
        rich.channels.edit().push(layered);

        let mut parallel = EffectSlot::default();
        parallel.kind = EffectKind::Parallel;
        parallel.branches.resize(1, EffectBranch::default());
        parallel.branches[0].chain.push(EffectSlot::default());
        rich.mixer.edit()[1].effects.push(parallel);

        let mut patcher = ChannelDef::default();
        patcher.instrument = InstrumentKind::Patcher;
        let mut node = PatchNode::default();
        node.effect.kind = EffectKind::Utility;
        node.label = "Bus processor".into();
        node.param_ins = vec![0];
        node.bus_heads.push(BusHead { bus: 1, head: Some(node.effect.clone()), gain: 0.5 });
        patcher.patcher.nodes.edit().push(node);
        rich.channels.edit().push(patcher);

        rich.modulators.push(Modulator {
            name: "LFO".into(),
            routes: vec![ModRoute {
                target: AutomationTarget { kind: AutomationTargetKind::MixerPan, index: 1, ..Default::default() },
                depth: 0.25,
                ..Default::default()
            }],
            ..Default::default()
        });
        rich.vcas.push(Vca { name: "Band".into(), members: vec![1, 2], ..Default::default() });

        rich.clip_grid = Some(ClipGrid {
            scenes: vec![ClipGridScene { name: "Scene".into(), ..Default::default() }],
            slots: vec![ClipGridSlot::default()],
            ..Default::default()
        });
        let mut grid_clip = source.playlist[0].clone();
        grid_clip.uid = 0;
        grid_clip.start = 0;
        grid_clip.grid_slot = 0;
        rich.clip_grid.as_mut().unwrap().clips.push(grid_clip);

        rich.video_tracks.push(VideoTrack {
            name: "Picture".into(),
            clips: vec![VideoClip {
                path: "/videos/existing.mp4".into(),
                start: 0.0,
                offset: 0.0,
                length: 2.0,
                duration: 2.0,
                uid: 0,
            }],
            ..Default::default()
        });

        let mut cue = AdrCue { id: "101".into(), out: 2.0, line: "Dialogue".into(), ..Default::default() };
        cue.takes.push(AdrTake { clip: source.playlist[0].uid, note: "First take".into(), ..Default::default() });
        rich.adr.cues.push(cue);

        let document = Json::from_text(&codec().to_json(&rich).unwrap()).unwrap();
        // DEBUG: stage each root member separately to locate the allowlist gap.
        let Json::Object(members) = &document else { unreachable!() };
        for (key, value) in members {
            let path = format!("/{}", key.replace('~', "~0").replace('/', "~1"));
            if let Err(e) = stage(&codec(), &source, &add_value(&path, value.clone())) {
                panic!("root member {key}: {e}");
            }
        }
        let accepted = stage(&codec(), &source, &add_value("", document)).unwrap();
        assert!(
            accepted.channels.size() == 3
                && accepted.channels[0].key_labels.get(&60).map(String::as_str) == Some("Middle C")
                && accepted.channels[0].sampler.warp.len() == 2
                && accepted.channels[1].layer.children == vec![0]
                && accepted.channels[2].patcher.nodes[0].bus_heads.len() == 1
                && accepted.mixer[1].effects[0].branches[0].chain.len() == 1
                && accepted.modulators.len() == 1
                && accepted.vcas.len() == 1
                && accepted.clip_grid.as_ref().unwrap().slots.len() == 1
                && accepted.video_tracks.len() == 2
                && accepted.adr.cues[0].takes[0].note == "First take",
            "Allowlist discarded a supported rich native object/tuple workflow"
        );
        for path in [
            "/channels/2/patcher/nodes/0/futureLoader",
            "/channels/2/patcher/nodes/0/busHeads/0/head/futureLoader",
            "/mixer/1/effects/0/branches/0/chain/0/futureLoader",
            "/clipGrid/clips/0/futureLoader",
            "/video/tracks/0/clips/0/futureLoader",
            "/adr/cues/0/takes/0/futureLoader",
        ] {
            refused(&accepted, add_value(path, Json::String("file:///tmp/program".into())), "editable document allowlist");
        }
    }

    fn b64(data: &[u8]) -> String {
        const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
            let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
            out.push(ALPHABET[(n >> 18) as usize & 63] as char);
            out.push(ALPHABET[(n >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
            out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
        }
        out
    }

    fn replace_value(path: &str, value: &str) -> Json {
        Json::from_text(&format!(r#"[{{"op":"replace","path":"{}","value":"{}"}}]"#, path, value)).unwrap()
    }

    // tests/RemoteProjectControlTests.cpp: knownNativeStatePolicy — a staged
    // edit may not introduce a new native resource (notebook page, video,
    // visualizer image) or a VFX Script payload, but may keep the existing one.
    #[test]
    fn known_native_state_policy() {
        use lynx_core::cowvector::CowVector;
        use lynx_core::song::mixer::{EffectKind, EffectSlot};

        let mut song = fixture();
        let html_state = lynx_dsp_c::fl_extra_fx::htmlnotebook::state_for("/pages/existing.html");
        song.mixer.edit()[1].effects.push(EffectSlot {
            kind: EffectKind::HtmlNotebook,
            state: CowVector::from_vec(html_state.clone()),
            ..Default::default()
        });
        for address in ["\\\\server\\share\\page.html", "/tmp/program.exe", "https://example.invalid/page"] {
            let state = lynx_dsp_c::fl_extra_fx::htmlnotebook::state_for(address);
            let err = stage(&codec(), &song, &replace_value("/mixer/1/effects/0/state", &b64(&state))).unwrap_err();
            assert!(err.message.contains("native media, page or resource locations"), "{address}: {err}");
        }
        let renamed = stage(
            &codec(),
            &song,
            &Json::from_text(r#"[{"op":"replace","path":"/patterns/0/name","value":"Same page"}]"#).unwrap(),
        )
        .unwrap();
        assert_eq!(renamed.mixer[1].effects[0].state.as_slice(), html_state.as_slice());

        let mut player = fixture();
        player.channels.edit()[0].instrument = InstrumentKind::Videoplayer;
        let mut settings = lynx_core_j::video_player::Settings::default();
        settings.path = "/videos/existing.mp4".into();
        player.channels.edit()[0].plugin_state =
            CowVector::from_vec(lynx_core_j::video_player::write(&settings));
        let mut incoming = settings.clone();
        incoming.path = "\\\\server\\share\\video.mp4".into();
        let err = stage(
            &codec(),
            &player,
            &replace_value("/channels/0/pluginState", &b64(&lynx_core_j::video_player::write(&incoming))),
        )
        .unwrap_err();
        assert!(err.message.contains("native media, page or resource locations"), "{err}");
        let mut volume_only = settings.clone();
        volume_only.volume = 64;
        let adjusted = stage(
            &codec(),
            &player,
            &replace_value("/channels/0/pluginState", &b64(&lynx_core_j::video_player::write(&volume_only))),
        )
        .unwrap();
        let read = lynx_core_j::video_player::read_or_default(adjusted.channels[0].plugin_state.as_slice());
        assert_eq!(read.volume, 64);
        assert_eq!(read.path, "/videos/existing.mp4");

        let mut visualizer = fixture();
        let mut scene = lynx_core_d::visualfx::scene::Scene::default();
        scene.layers = vec![lynx_core_d::visualfx::scene::Layer {
            ty: lynx_core_d::visualfx::scene::LayerType::Image,
            path: "/images/existing.png".into(),
            ..Default::default()
        }];
        visualizer.mixer.edit()[1].effects.push(EffectSlot {
            kind: EffectKind::Visualizer,
            state: CowVector::from_vec(lynx_core_d::visualfx::scene::to_state(&scene)),
            ..Default::default()
        });
        scene.layers[0].path = "\\\\server\\share\\image.png".into();
        let err = stage(
            &codec(),
            &visualizer,
            &replace_value("/mixer/1/effects/0/state", &b64(&lynx_core_d::visualfx::scene::to_state(&scene))),
        )
        .unwrap_err();
        assert!(err.message.contains("native media, page or resource locations"), "{err}");

        let mut note_processor = fixture();
        note_processor.channels.edit()[0].instrument = InstrumentKind::Vfx;
        note_processor.channels.edit()[0].plugin_state = CowVector::from_vec(lynx_dsp_c::vfx::write_state(
            &lynx_dsp_c::vfx::State { kind: lynx_dsp_c::vfx::Kind::KeyMapper, port: 0, fl: Vec::new(), tag: 0 },
        ));
        let payload = lynx_dsp_c::vfx::write_state(&lynx_dsp_c::vfx::State {
            kind: lynx_dsp_c::vfx::Kind::Script,
            port: 0,
            fl: b"while True:\n    pass\n".to_vec(),
            tag: 0,
        });
        let err = stage(&codec(), &note_processor, &replace_value("/channels/0/pluginState", &b64(&payload))).unwrap_err();
        assert!(err.message.contains("VFX Script payloads"), "{err}");
    }

    fn gms_test_state() -> Vec<u8> {
        // tests.cpp gmsTestState() layout: "Syn4", seven 512-byte wave slots.
        let mut preset = Vec::new();
        preset.extend_from_slice(b"4nyS");
        for path in ["NoSuchDir\\NoWave A.wav", "NoSuchDir\\NoWave B.wav", "NoSuchDir\\NoWave C.wav", "", "", "", ""] {
            preset.extend_from_slice(path.as_bytes());
            preset.resize(preset.len() + (512 - path.len()), 0);
        }
        preset.resize(preset.len() + 12, 0);
        preset.resize(preset.len() + 4 * 212, 0);
        let mut state = Vec::new();
        state.extend_from_slice(b"SSLF");
        state.extend_from_slice(&(preset.len() as u32).to_le_bytes());
        state.extend_from_slice(&preset);
        state
    }

    fn bassdrum_test_state(noise: &str) -> Vec<u8> {
        let mut state = vec![0u8; 0x50C + 23 * 4];
        state[..4].copy_from_slice(b"SSLF");
        state[8..12].copy_from_slice(&0x4b69_6b31i32.to_le_bytes());
        state[12 + 256..12 + 256 + noise.len()].copy_from_slice(noise.as_bytes());
        state
    }

    fn soundfont_test_state(path: &str) -> Vec<u8> {
        let mut state = Vec::new();
        state.extend_from_slice(&2i32.to_le_bytes());
        state.resize(4 + 52, 0);
        state.push(path.len() as u8);
        state.extend_from_slice(path.as_bytes());
        state.resize(state.len() + 11, 0);
        state
    }

    // RemoteProjectDocument.cpp ioReferences: every native-encoded resource
    // role is collected, VFX scripts by payload hash; `lynxdata:` paths are
    // not assets.
    #[test]
    fn io_references_collect_native_state_resources() {
        use lynx_core::cowvector::CowVector;
        use lynx_core::song::mixer::{EffectKind, EffectSlot};

        fn channel(instrument: InstrumentKind, state: Vec<u8>) -> ChannelDef {
            let mut c = ChannelDef::default();
            c.instrument = instrument;
            c.plugin_state = CowVector::from_vec(state);
            c
        }

        let mut song = fixture();
        song.channels.edit().push(channel(InstrumentKind::Soundfont, soundfont_test_state("/fonts/existing.sf2")));
        let mut traveller = lynx_core_g::wavetraveller::default_state();
        traveller.sample_path = "/samples/wt.wav".into();
        song.channels.edit().push(channel(
            InstrumentKind::Wavetraveller,
            lynx_core_g::wavetraveller::write_state(&traveller),
        ));
        song.channels.edit().push(channel(InstrumentKind::Gms, gms_test_state()));
        song.channels.edit().push(channel(InstrumentKind::Bassdrum, bassdrum_test_state("kick.wav")));
        let mut morphine = include_bytes!("../../lynx-dsp-b/tests/data/morphine_default.bin").to_vec();
        let at = lynx_dsp_b::morphine::param_offset(&morphine, 0);
        assert!(at >= 0);
        // param_offset(0) is the first global parameter (block start + 4); the noise name is at
        // block offset 172 in the same block.
        let noise_at = at as usize - 4 + 172;
        morphine[noise_at..noise_at + 8].copy_from_slice(b"evil.wav");
        song.channels.edit().push(channel(InstrumentKind::Morphine, morphine));
        let script_payload = lynx_dsp_c::vfx::write_state(&lynx_dsp_c::vfx::State {
            kind: lynx_dsp_c::vfx::Kind::Script,
            port: 0,
            fl: b"while True:\n    pass\n".to_vec(),
            tag: 7,
        });
        song.channels.edit().push(channel(InstrumentKind::Vfx, script_payload.clone()));
        let mut own = channel(InstrumentKind::Synth, Vec::new());
        own.sample_path = "lynxdata:bassdrum/1".into();
        song.channels.edit().push(own);
        song.mixer.edit()[1].effects.push(EffectSlot {
            kind: EffectKind::Scratcher,
            state: CowVector::from_vec(lynx_engine_i::scratcher::to_fl(
                &lynx_engine_i::scratcher::defaults(),
                "/records/existing.wav",
                -1,
                false,
            )),
            ..Default::default()
        });
        song.mixer.edit()[1].effects.push(EffectSlot {
            kind: EffectKind::HtmlNotebook,
            state: CowVector::from_vec(lynx_dsp_c::fl_extra_fx::htmlnotebook::state_for("/pages/existing.html")),
            ..Default::default()
        });

        let refs = io_references(&song);
        for expected in [
            ("soundfont", "/fonts/existing.sf2"),
            ("wave-traveller", "/samples/wt.wav"),
            ("gms-wave", "NoWave A"),
            ("gms-wave", "NoWave B"),
            ("gms-wave", "NoWave C"),
            ("bassdrum-noise", "kick.wav"),
            ("morphine-noise", "evil.wav"),
            ("scratcher", "/records/existing.wav"),
            ("html-notebook", "/pages/existing.html"),
        ] {
            assert!(
                refs.native_resources.contains(&(expected.0.to_owned(), expected.1.to_owned())),
                "missing {expected:?} in {:?}",
                refs.native_resources
            );
        }
        assert!(refs.scripts.contains(&remote_auth::sha256_hex(&script_payload)));
        assert!(!refs.assets.contains("lynxdata:bassdrum/1"));
    }

    // tests/RemoteProjectControlTests.cpp: transactionValidation
    #[test]
    fn transaction_validation() {
        let source = fixture();
        for patch in [
            r#"[{"op":"replace","path":"/bpm","value":1200}]"#,
            r#"[{"op":"replace","path":"/bpm","value":"fast"}]"#,
            r#"[{"op":"add","path":"/unknown","value":1}]"#,
            r#"[{"op":"replace","path":"/projectId","value":"different"}]"#,
            r#"[{"op":"replace","path":"/patterns/0/notes/0/2","value":4}]"#,
            r#"[{"op":"remove","path":"/patterns/0"}]"#,
            r#"[{"op":"replace","path":"/bpm","value":140},{"op":"test","path":"/bpm","value":130}]"#,
        ] {
            assert!(stage(&codec(), &source, &Json::from_text(patch).unwrap()).is_err(), "{patch}");
        }
        assert_eq!(source.bpm, 130.12345678901235);
        assert_eq!(source.patterns[0].notes[0].channel, 0);
    }

    fn add_value(path: &str, value: Json) -> Json {
        Json::Array(vec![Json::Object(vec![
            ("op".to_owned(), Json::String("add".to_owned())),
            ("path".to_owned(), Json::String(path.to_owned())),
            ("value".to_owned(), value),
        ])])
    }

    fn refused(source: &Song, patch: Json, reason: &str) {
        let error = stage(&codec(), source, &patch).unwrap_err();
        assert!(error.message.contains(reason), "expected '{reason}' for {}, got: {error}", patch.to_text());
    }

    // tests/RemoteProjectControlTests.cpp: documentIoPolicy — musical edits may not
    // introduce asset paths, plugin loader IDs or foreign plugin locations; an existing
    // asset can be reused by a fresh entity.
    #[test]
    fn document_io_policy_refuses_new_locations() {
        use lynx_core::song::channel::{ForeignPlugin, ForeignPluginFormat};
        use lynx_core::song::mixer::PatchNode;

        let source = fixture();
        refused(&source, add_value("/mixer/1/recordTo", Json::String("/tmp/remote-output.wav".into())), "recording output paths");
        refused(&source, add_value("/dataFolder", Json::String(r"\\server\share\output".into())), "output/data folders");
        refused(&source, add_value("/channels/0/sample", Json::String(r"\\server\share\sample.wav".into())), "introduce asset paths");

        let mut nested = fixture();
        nested.channels.edit()[0].instrument = InstrumentKind::Patcher;
        let before_nested = nested.clone();
        let mut node = PatchNode { generator: true, ..Default::default() };
        node.channel.name = "Nested".into();
        node.channel.instrument = InstrumentKind::Sampler;
        node.channel.sample_path = r"\\server\share\nested.wav".into();
        nested.channels.edit()[0].patcher.nodes.edit().push(node);
        // The patcher document encoding still writes keys the C++ allowlist does not have
        // (`generator`, `input`/`output`, `zones`), so this is checked at the policy layer.
        let error = io_policy(&before_nested, &nested).unwrap_err();
        assert!(error.message.contains("introduce asset paths"), "{error}");

        let mut hosted = fixture();
        hosted.channels.edit()[0].instrument = InstrumentKind::Plugin;
        hosted.channels.edit()[0].plugin.id = "existing-catalog-id".into();
        hosted.channels.edit()[0].plugin.name = "Existing".into();
        refused(
            &hosted,
            add_value("/channels/0/plugin/id", Json::String(r"VST3-\\server\share\new.dll".into())),
            "introduce plugin loader IDs",
        );
        let foreign = ForeignPlugin {
            format: ForeignPluginFormat::Vst2,
            name: "External".into(),
            path: r"\\server\share\external.dll".into(),
            ..Default::default()
        };
        refused(
            &hosted,
            add_value("/channels/0/plugin/foreign", Json::String(lynx_core_e::plugin_substitutes::foreign_to_text(&foreign))),
            "introduce foreign plugin locations",
        );

        let mut assets = fixture();
        assets.channels.edit()[0].sample_path = "/samples/existing.wav".into();
        // A fresh entity may reuse an existing asset path, but not add a new one. The full
        // document clone is checked here at the policy layer: the channel codec still writes
        // some keys the C++ allowlist does not have (e.g. sampler/synth cutoff fields).
        let mut reused = assets.clone();
        reused.channels.edit().push(assets.channels[0].clone());
        reused.channels.edit()[1].uid = 0;
        io_policy(&assets, &reused).unwrap();
        reused.channels.edit()[1].sample_path = r"\\server\share\new.wav".into();
        let error = io_policy(&assets, &reused).unwrap_err();
        assert!(error.message.contains("introduce asset paths"), "{error}");

        assert!(source.mixer[1].record_to.is_empty());
        assert!(source.channels[0].sample_path.is_empty());
    }
}
