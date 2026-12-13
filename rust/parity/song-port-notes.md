# Song port notes

Source: `src/core/Song.h` (3606 lines), `src/core/Song.cpp` (2616 lines).
Rust: `crates/lynx-core/src/song/`.

## Types done

- `meter.rs`: Meter, meterUnit, fader rail helpers, PPQ / TICKS_PER_STEP, MAX_MIXER_TRACKS,
  UNITY_FADER, MAX_FADER_GAIN.
- `values.rs`: InstanceTag, PluginOutputRoute, SamplePrecompute, WarpPoint, StretchMethod,
  WarpModeSettings, ModEnvelope, ChannelLfo / LfoTarget, ArpSettings, Waveform / SynthOscillator,
  SurfaceControl (+ Kind / Midi), RackZone, PatchZone, PatchWire (+ Kind), PatchParam, patch pin
  helpers, EchoSettings, NoteTracking, LevelAdjust, FlOrigin, StandIn, FreezeState, MixerSend,
  LostSend, TrackEq.
- `note.rs`: Note.
- `marker.rs`: Marker (+ its action constants).
- `clip.rs`: ClipKind, Clip, ClipPasses, clipPasses, patternTickInClip, stretched-clip flag,
  cutFadeTicks.
- `automation.rs`: AutomationTargetKind, leveladjust, tempo mapping, AutomationTarget,
  PatternEvent(s), AutomationPoint, AutomationLfo (+ Fl), Automation, AutomationLiveSource,
  AutomationLink.
- `pattern.rs`: RackLoopMode, ChannelLoop, Pattern (setLength, sortNotes, hasAutoStep,
  toggleAutoStep, effectiveLength, hasStep, toggleStep).
- `project.rs`: OutputMode + output constants, PlayMode, Bar, PatternBlock, SongSection, TrackRange,
  SongChord, Arrangement, GrooveBase / GroovePoint / Groove / GroovePool, LaunchQuant / LaunchMode /
  FollowKind / ClipFollow / ClipGridSlot / ClipGridScene / SessionMixerView / SessionCue / ClipGrid,
  ProjectInfo (+ resetWorkTime / clearProjectClock), session constants / SessionParticipant /
  SessionInfo, MasterLookSettings, TrackerGroup / TrackerSettings.
- `links.rs`: MidiLink, RemoteAction, RemoteSource / RemoteMapping, PlaylistTrackMode,
  TrackPerformance (+ Press / Motion / Sync), AutomationLane, ClipEnvelope, KeyboardChord,
  ModShape, ModKind, ModRoute, Modulator.
- `channel.rs`: InstrumentKind, ForeignPlugin (+ Format), PluginRef (with the C++ subset
  comparison), SampleZone, SamplerSettings, SynthSettings, ChannelMisc, LayerSettings, SimplePad,
  AraLink, AraDocumentArchive, ChannelDef, CHANNEL_PITCH_PARAM.
- `mixer.rs`: EffectKind (all 164 kinds) + LAST_EFFECT_KIND + the slot constants, EffectBranch,
  EffectLink, EffectSlot, PatchNode / BusHead, PatcherDoc, RackMapping / RackTarget, RackMacro,
  RackVariation, RackSend, RackChain, RackDoc / RackKind, InputMonitor, MixerDock, RecordSource,
  LatencyBypass, CrossfadeAssign, MAX_TRACK_LATENCY_MS, MixerTrack, Vca, MixSnapshotInsert /
  MixSnapshot + MAX_MIX_SNAPSHOTS, fruitySendTarget / slotSendTarget.
- `playlist.rs`: TrackVersion, PlaylistTrack.
- `video.rs`: VideoClip, VideoTrack, VideoSettings and `videotrack::{Showing, showing,
  timecodeOf, songOf, addClip, moveClip, trimStart, trimEnd, splitClip, snapToFrame, videoEnd,
  isVideoPath}` (`TempoMap` / `ticksForSeconds` wait for the Song's tempo methods).
- `tempomap.rs`: the tempo at a position with pattern Tempo events and tempo automation -
  tempoLane, hasTempoEvents, tempoAutomation, active, Write, lastEvent, clipWrite, tempoClips,
  tempoAt / tempoAtIn.
- `fade_defaults.rs` (`core/FadeDefaults.h`, header only): Shape, SplitCrossfade, the ms limits,
  Defaults (+ isDefault / anyOn / its text form), the user's current settings, the shape names,
  msToTicks, setShape, fadeEdges, onImported / onRecorded, SplitFades, the active split, SplitScope
  (a guard) and applySplit.
- `song.rs`: the `Song` struct with every field and its C++ defaults, ScaleHighlight, InitialValue,
  SlotSendTap, SlotConnections, MAX_PLUGIN_CONNECTIONS, the row-height / comp-fade constants,
  swingDelay.

## Methods done

Song.cpp: Pattern::sortNotes / hasAutoStep / toggleAutoStep / effectiveLength / hasStep /
toggleStep; TrackEq::peakQ / shelfSlope; cutFadeTicks; swingDelay; automationCurveAt /
automationSegmentShape; PatternEvents::valueAt; Automation::length / mapLive / rerange /
valueAt / playAt; Automation::Link::scaled; AutomationLfo::isDefault / cyclesPerBeat /
speedForBeats / shape / output / apply; Song::keepOnePattern /
activePattern (const and edit) / patternLengths; Song::markers / sections / chords (both),
addMarker; Song::selectArrangement / addArrangement / removeArrangement;
Song::performanceZoneEnd / inPerformanceZone; forEachTarget / forEachClipList /
forEachStoredClipList / forEachBlockList; isTrackMuted; slotActive (slot and insert);
findInitialValue / setInitialValue / removeInitialValue; removeChannel / removeDeadMidiLinks;
defaultMixer / insertInUse / nextFreeInsert / claimFreeInsert; Song::tempoAt / secondsForTicks /
targetValueAt; splitClip; followPatternLengths; firstChannelWithNotes.

Inline Song.h methods: Meter::beat/bar, fader rail helpers, SamplePrecompute::legacy/any,
ArpSettings::enabled, SurfaceControl::outputs, PluginOutputRoute::isActive, patch pin helpers,
EchoSettings::enabled, LevelAdjust::neutral, FlOrigin::empty, FreezeState::on,
TrackEq::hasBoostOrCut/active, Note flags, Marker::isSignature, Clip::end/effectiveFadeIn/Out,
Pattern::setLength, MidiLink helpers, TrackPerformance::isDefault,
SamplerSettings::bakesPitch/moveBakedPitchToKnob/hasLoopOverride, PluginRef::outputRoute,
ChannelDef::hasKeyRegion/inKeyRegion/setSmartDisable, EffectSlot::isSubstitute,
PatcherDoc::surfaceOutput/surfaceOutputs/isRack/empty, AraLink::active, Automation::isLive/reranged,
fruitySendTarget, slotSendTarget, Song::meter/barTicks/beatTicks/hasLoop/loopPlays.

## Next

- Song.cpp groups still open:
  - tracks/patterns/clips: `Song::songLength` (needs PatternBlocks::end), `Song::removePattern`
    (needs patternblocks::removePattern), the `Song::makeDefault` / `makeExportSong` /
    `makeBounceSong` / `applyBounce` group; splitClip, followPatternLengths and
    firstChannelWithNotes are in.
  - playlist: arrangement save/restore beyond select/add/remove, barsBetween / barAt, pattern
    blocks, PlaylistOps helpers.
  - mixer/rack: canRoute / setRoute / routes / routeLevel / setRouteLevel / sendPre / setSendPre /
    mixerOrder / soloAudible / swapEffectSlots / uniqueInstances / removeEffectSlot /
    fruitySendsOf / insertInputList / insertOutputList / slotConnections.
  - automation: targetValue / modulationBase / setTargetValue / targetValueAt / tempoAt /
    secondsForTicks, applyInitialValues, removeAutomation, removeModulator; the curve and LFO
    basics are done (automationCurveAt, segment shape, AutomationLfo shape / output / apply,
    PatternEvents::valueAt, Link::scaled).
  - save/load and metadata (`Song` fields are ready for it).
- Then Song-dependent modules: TempoMap, Sections, PatternBlocks, SessionIds, FadeDefaults,
  ValueMath, TypedValue, ModelParams, SynthParams, ControllerProfile, SongFade, SongWrap,
  SongBytes, SongStats, RangeEdit, PlaylistOps, MixerOps, RackOps, EventEdit, AutoPointEdit,
  History, Pdc, Scheduler, MarkerPlan, Performance, ClipLauncher, SessionOps, TrackClips,
  TrackerGrid, NoteEdit.
- tests/*Tests.inc is the spec; the index is rust/parity/test-index.tsv.
