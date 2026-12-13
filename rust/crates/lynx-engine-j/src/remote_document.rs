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

fn collect_channel(value: &lynx_core::song::channel::ChannelDef, result: &mut IoReferences) {
    let mut path = |p: &str| {
        if !p.is_empty() {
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
    if !value.sample_path.is_empty() {
        result.assets.insert(value.sample_path.clone());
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
            if !stand_in.path.is_empty() {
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

    // lynx-app's ProjectFile codec; it does not depend on this crate, so the dev-dependency
    // is not a cycle.
    struct AppCodec;
    impl ProjectDocument for AppCodec {
        fn to_json(&self, song: &Song) -> Result<String, String> {
            Ok(lynx_app::project_file::to_json_exact(song))
        }
        fn from_json(&self, text: &str) -> Result<Song, String> {
            lynx_app::project_file::from_json(text)
        }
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
        let ordinary = lynx_app::project_file::to_json(&source, false);
        let exact = lynx_app::project_file::to_json_exact(&source);
        assert_ne!(exact, ordinary, "Exact snapshots still use rounded save numbers");
        assert_eq!(lynx_app::project_file::to_json(&source, false), ordinary, "Exact serialization changed later ordinary saves");
        let loaded = lynx_app::project_file::from_json(&exact).unwrap();
        assert_eq!(loaded.patterns, source.patterns, "Exact snapshots lost native float bits or unrequested data");
        assert_eq!(loaded.channels, source.channels);
        assert_eq!(loaded.mixer, source.mixer);
        assert_eq!(loaded.playlist, source.playlist);
        assert_eq!(loaded.swing, source.swing);
        assert_eq!(loaded.chance_seed, source.chance_seed);

        let staged = stage(
            &AppCodec,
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
            assert!(stage(&AppCodec, &source, &Json::from_text(patch).unwrap()).is_err(), "{patch}");
        }
        assert_eq!(source.bpm, 130.12345678901235);
        assert_eq!(source.patterns[0].notes[0].channel, 0);
    }
}
