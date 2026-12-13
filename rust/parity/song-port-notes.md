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
  ticksForSeconds, isVideoPath}`.
- `tempomap.rs`: the tempo at a position with pattern Tempo events and tempo automation -
  tempoLane, hasTempoEvents, tempoAutomation, active, Write, lastEvent, clipWrite, tempoClips,
  tempoAt / tempoAtIn.
- `fade_defaults.rs` (`core/FadeDefaults.h`, header only): Shape, SplitCrossfade, the ms limits,
  Defaults (+ isDefault / anyOn / its text form), the user's current settings, the shape names,
  msToTicks, setShape, fadeEdges, onImported / onRecorded, SplitFades, the active split, SplitScope
  (a guard) and applySplit.
- `patternblocks.rs` (`core/PatternBlocks.{h,cpp}`, the model / Playlist tools): blockTrack,
  lengthOf, active, normalize, playedEnd, blockAt, snapToBar, fits, place, paintRange, erase, move,
  eraseRange, eraseAnyRow, anyInRange, grabOffset, dragTarget, blocksInRange, setMuted, inArea,
  contains, indexOf, moveGroup, asClips, end, expandSong, removePattern, shiftPatterns,
  swapPatterns (slice / toClips / toClipsInEveryArrangement need RackOps / PlaylistTrackOps).
- `sections.rs` (`core/Sections.h`): defaultBars, the preset names and palette, colourOf, indexAt,
  indexOfUid, newUid, normalize, nextName, barsAfter, nearestBar, add, addRange, insertTime,
  deleteTime, isPlainMarker, markersWithSections and the Pattern lane flag (SectionOps needs
  ArrangeOps).
- `session_ids.rs` (`core/SessionIds.{h,cpp}`): the uid tag / mask / make / tagOf, next,
  newProjectId, toHex / fromHex, normalize, and `refs`: targetsChannel / targetsInsert,
  forEachChannelRef / forEachPatternRef / forEachAutomationRef / forEachInsertRef /
  forEachRowRef.
- `songstats.rs` (`core/SongStats.h`): notesAt, soundingNotes, automationClipsAt.
- `songwrap.rs` (`core/SongWrap.h`): arranged, wrapLength, playsOnPastEnd.
- `synthparams.rs` (`core/SynthParams.h`): base, the osc fields, the full knob table (count 30),
  valid / target / indexOf / oscParam / oscOf / rangeOf, skewOf, toValue / toNatural, natural /
  setNatural, get / set.
- `samplerparam.rs` (`namespace samplerparam` in `Song.cpp`): the 8 knobs, their ranges, get / set.
- `autopoints.rs` (`core/AutoPointEdit.{h,cpp}`): inBox, erase, Delta, clampMove, moved, Clipboard,
  copy, paste, thin.
- `song.rs`: the `Song` struct with every field and its C++ defaults, ScaleHighlight, InitialValue,
  SlotSendTap, SlotConnections, MAX_PLUGIN_CONNECTIONS, the row-height / comp-fade constants,
  swingDelay, and the channel / fader / surface helpers.
- `songbytes.rs` (`core/SongBytes.h`): `str`, `flat`, `Shared`, `plugin`, `patcher`, `effect`, `channel`,
  `notes`, `pattern`, `song`, `collectShared` / `songAfter`.
- `songfade.rs` (`core/SongFade.h`): the fade's name / track / seconds limits, `isFade`,
  `findAutomation`, `findClip`, `present`, `ticksFor` / `secondsOf`, `musicEnd`, `seconds`, `trackFor`,
  `points`, `Result`, `apply`, `remove`.
- `pdc.rs` (`core/Pdc.{h,cpp}`, the plan): `PdcPlan` (+ `any`), `manualLatencySamples`,
  `insertEffectsLatency`, `sideSources`, `computePdc`, `switchFadeSamples` (the audio-thread
  `DelayLine` is not ported).
- `markerplan.rs` (`core/MarkerPlan.{h,cpp}`): `MarkerJump` / `Kind`, `MarkerPlan` (+ `firstIn`),
  `transportReached` / `transportSamplesUntil`, `MarkerStep`, `markerStep`, `makeMarkerPlan`,
  and `markers`: the command flags, `MarkerCommand`, `parseCommand`, `rangeMarkerStart` /
  `rangeMarkerEnd`, `commandText`, `quantizedJumpTick`, `setAction`, `addAuto`, `placeSongLoop`,
  `signatureAt`, `addSignatureChange`, `addEvery`, `addPair`, `addJumpToNextBar`,
  `canMoveContent` / `moveContent`, `deleteInSelection`, `changeToMarkerLoop`, `actionName`,
  `actionTag`.
- `voltage.rs` (`core/VoltageController.{h,cpp}`, the data half): `Source`, `Settings` (+ FL's
  defaults), `parse` / `write`, `offsetOf` / `scaleOf`, `applyRange`, `pitchValue`, `paramName` /
  `paramValue` / `setParamValue`, `sourceName`, `outputName` (the engine instrument is not in this
  crate).
- `chordlane.rs` (`core/ChordLane.h`, the model, time commands and follow law): `wrap12`, `indexAt`,
  `indexOfUid`, `newUid`, `normalize`, `clearRange`, `put`, `insertTime`, `deleteTime`, `piece`,
  `pastePiece`, `qualityMask`, `pitchClasses`, `follow` and `playedKey` (the chord follow law).
- `scheduler.rs` (`core/Scheduler.{h,cpp}` in full): `NoteEvent`, `EventBuffer` (FL's event
  ordering), `ScheduledNotes` (voice ids, held step notes, channel move / forget / adopt, the
  due-note safety net), `ticksPerSample`, `audioClipNote`, `schedulePatternLoop`, `PlaybackLoop`,
  the host transport views, `ScheduleIndex` / `makeScheduleIndex` / `scheduleIndexLength`,
  `patternClipStopsAt`, `playedTiming`, `maxChannelShift`, `scheduleSong`, `resumeAudioClipAt`,
  `scheduleResumedAudio`, `scheduleSongAround` and `scheduleSingleClip`.
- `groove.rs` now also reads groove files: `parseAgr` / `fromGrooveElement`, on lynx-formats' XML DOM.
- `noteedit.rs` (`core/NoteEdit.{h,cpp}`, the Playlist half and folders): `trimStart`, `slip`,
  `insertTime`, `sliceInsertTime`, `trimTime`, `deleteTime`, `folderDepth`, `folderParent`,
  `folderEnd`, `folderChildren`, `isGroupHeader`, `groupHeaderOf`, `groupMembers`,
  `isFoldedAway`, `normalizeFolders`.
- `mixerops.rs` (`core/MixerOps.h`, the insert allocation): `roomForInserts`, `ensureInsert`,
  `routeChannel`.
- `arrangeops.rs` (`core/ArrangeOps.h`): `scaleLoop`, `setLoop`, `laneAutomations`, the `detail`
  helpers, `insertLaneTime`, `deleteLaneTime`, `cropped`, `TimeClip` / `Lane`, `copyTime`,
  `pasteTime`, `deleteTime`, `cutTime`, `duplicateTime`, `cropClips`, `isFolded`, `setFolded`,
  `setAllFolded`, `carryLaneAutomation`, `Group`, `groupOf`, `insertOf`, `busMembers`,
  `groupBus`, `makeGroupBus`, `leaveGroupBus`.
- `rangeedit.rs` (`core/RangeEdit.h`): `fromCorners`, `laneAutomations`, `laneOwner`,
  `RangeClip` / `Lane`, `inRange`, `copyRange`, `clearCurve`, `trackExists`, `clearRange`,
  `cutRange`, `pastedRange`, `pasteRange`, `duplicateRange`, `splitAtRange`, `moveRange`,
  `renderClips`, the Pattern layout flag.
- `history.rs` (`core/History.{h,cpp}`): `ChangeLabel`, the `same*` comparators, `noteAction`,
  `clipAction`, `deletedChannel`, `pointAction`, `describeChange`, `describeChangeText`,
  `keepProjectClock`.
- `eventedit.rs` (`core/EventEdit.{h,cpp}`): `findLane` / `findLaneMut`, `laneFor`,
  `removeEmptyLanes`, `setEvent`, `erase`, `fill`, `line`, `scale`, `randomize` (std::mt19937 as
  libstdc++ draws it), `toAutomationPoints`, and `Lfo` + `applyLfo` (the documented boundary for
  lynx-platform's Piano roll LFO curve).
- `engineparams.rs` (`core/EngineParams.h`): `EngineParam` (its range / step / unit laws) and
  `findEngineParam`.
- `controlsurface.rs` (`core/ControlSurface.{h,cpp}`, the pure part, complete): the output helpers,
  `setValue` / `syncParams` / `add` / `remove` on a Control Surface slot, `starterControls`,
  `midiValueOf`, `midiOf`, `MidiBytes`, `DashboardMidi` and `dashboardMidi`.
- `playlistops.rs` (`core/PlaylistOps.{h,cpp}` in full, as the C++ namespaces): `clipprops` (Props,
  read, apply, changeMute / changeGain, BBT format / parse, sourcesFor), `arrange` (MergeMode /
  MergePosition, clipsOf, lengthOf, positionTick, clearRange, merge, move, rename, duplicate),
  `splitat` (clipsAt, split), `trackmodes` (the mixer-track allocation, audio / instrument tracks,
  linking, linked names, assignAudioTracks, the Audio track menu, firstFreeTrack / addAudioTrack,
  instrument-track assignment and pattern, describe, routeSummary, armableInsert, meteredInsert,
  audio-track conflicts / following, header drops), `audioclips` (repairChannels, loadSampleInto,
  replaceClipSample), `autoclipplace` (Place, forNewClip, colourFor), `autolanes` (ownerTrack,
  trackFor, addLane, removeLane, clipToLane, laneToClip, lanesToClips) and `autolink` (isNeutral,
  isNeutralFree, linkedInsertOf, otherInsertsOnTrack, homeTracks, repeatedTracks, Report / Change,
  setOn, planOn, Snapshot, snapshot, followMutes, followNewContent, matchLinkedColours,
  pairedTakeTrack). MixerOps' `swapTracks` and the few app settings it needs are local,
  documented boundaries until those modules land.
- `rackops.rs` (`core/RackOps.{h,cpp}` in full): the palette, pattern operations and hygiene, the step
  sequencer, channel organisation / selection / operations, the Misc tab laws, the rack clipboard,
  step position text and the audio-clip macros. TrackClips' selector switch and CopyName are local,
  documented boundaries until those modules land.
- `trackclips.rs` (`core/TrackClips.{h,cpp}` in full): the selector switch, default-on rule,
  ownership and pencil rule, clip naming / colouring and creation, unique copies, clipboard carry /
  materialize, uses / collect, owner tracks, adopt / release, setOwnClips, identical-clip merge,
  bus tracks, and Track-only mode's follow-tracks.
- `pdc.rs` now holds the audio-thread `DelayLine` too (the live move, adopt, crossfade, process and
  mixInto).
- `noterepeat.rs`, `noteconditions.rs`, `notechance.rs`, `nolength.rs`, `stepslide.rs`, `groove.rs`,
  `clipenv.rs` and `clipops.rs`: the Scheduler's dependencies - FL's repeat rates and strikes,
  note conditions / cycles / ratchets, the stateless chance draws and probability groups, notes
  of no length, the groove pool and its maths (and its XML readers), audio clip envelopes, and
  clip joins / crossfades / fades / gain / mute tools, plus the sample-file tools (audio file
  timing, pitch / reverse, make-unique, merge, normalize, Automate and Crossfade with).
- crate root: `pianokeys.rs` (`core/PianoKeys.h`), `samplefiles.rs` (`core/SampleFiles.h`),
  `typedvalue.rs` (`core/TypedValue.h`), `layoutstyle.rs` (`core/LayoutStyle.h`),
  `undonames.rs` (`core/UndoNames.h`), `controllerprofile.rs` (`core/ControllerProfile.h`: the
  whole profile model, the file parser, the Library and the embedded built-in profiles).

## Methods done

Song.cpp: Pattern::sortNotes / hasAutoStep / toggleAutoStep / effectiveLength / hasStep /
toggleStep; TrackEq::peakQ / shelfSlope; cutFadeTicks; swingDelay; automationCurveAt /
automationSegmentShape / automationPointMode / setAutomationPointMode /
insertAutomationPoint / eraseAutomationPoint / setAutomationSegmentTension;
PatternEvents::valueAt; Automation::length / mapLive / rerange /
valueAt / playAt; Automation::Link::scaled; AutomationLfo::isDefault / cyclesPerBeat /
speedForBeats / shape / output / apply; Song::keepOnePattern /
activePattern (const and edit) / patternLengths / removePattern; Song::barsBetween / barAt /
songLength; Song::markers / sections / chords (both),
addMarker; Song::selectArrangement / addArrangement / removeArrangement;
Song::performanceZoneEnd / inPerformanceZone; forEachTarget / forEachClipList /
forEachStoredClipList / forEachBlockList; isTrackMuted; slotActive (slot and insert);
findInitialValue / setInitialValue / removeInitialValue; removeChannel / removeDeadMidiLinks;
defaultMixer / insertInUse / nextFreeInsert / claimFreeInsert;
routes / routeLevel / setRouteLevel / sendPre / setSendPre / canRoute / setRoute /
mixerOrder / soloAudible; uniqueInstances / swapEffectSlots / removeEffectSlot;
fruitySendsOf / insertInputList / insertOutputList / slotConnections;
targetValue / modulationBase / setTargetValue / targetValueAt / applyInitialValues;
tempoAt / secondsForTicks; removeAutomation / removeModulator;
makeDefault / makeExportSong / makeBounceSong / applyBounce; splitClip;
followPatternLengths; firstChannelWithNotes.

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
  - automation: the instrument-specific branches of `targetValue` / `setTargetValue` (envelope
    controller, Soundfont, the FL engines of ModelParams); the Voltage Controller's is in.
  - save/load and metadata (`Song` fields are ready for it).
- Modules still open: ModelParams (its per-engine tables),
  Performance, ClipLauncher, SessionOps, TrackerGrid; the PatternBlocks tools that need RackOps /
  PlaylistTrackOps and SectionOps; the SamplePrecompute-backed clip span of ClipOps; and the
  independent MidiImport, WavPack, OggVorbis, Mp3Decoder, RemoteMap, PluginLayout, PianoRollTools
  and Gms. ValueMath is ported in lynx-platform.
- tests/*Tests.inc is the spec; the index is rust/parity/test-index.tsv.
