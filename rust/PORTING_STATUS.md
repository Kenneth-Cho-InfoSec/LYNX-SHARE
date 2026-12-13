# Porting status

## lynx-formats

- **ported**: `Gzip`, `Inflate` (the DEFLATE support Gzip/Zip need), `XmlLite`, `ZipLite`, `flp/Flp` (FL Studio
  project reader), `flp/FlpWrite` (its writer), `FlmFormat` (FL Studio Mobile reader + writer), `BandFormat`
  (GarageBand song reader, XML/binary property lists, EXS instrument files), the model boundary
  (`ProjectSink` / `ProjectSource` traits + the complete in-memory `MemoryProject`), `BandImport`,
  `ModuleImport` for the MOD and XM families, `FlpImport` / `FlpExport` (the .flp project mapping to and from
  the boundary), `FlmImport` / `FlmExport` (the .flm mapping on top of `FlmFormat`), and `AlsImport` /
  `AlsExport` (the Ableton Live Set XML, with the `AlsDevices` families kept as named device kinds and every
  parameter Live saved).
- **model boundary** (`src/model.rs`): song info (with metadata), markers (with FL's full action set), tracks
  (with kind, mute and arrangement), track mixer values, samples, instruments (a named kind plus every parameter,
  zones with key/velocity ranges, tune, pan, volume / panning envelopes), channels (mute/solo/volume/pan/kind),
  mixer values, mixer inserts (name, colour, flags, routes, effect slots with their named kind, state and
  parameters), patterns and notes (fine pitch, release, Mod X/Y, group, mute, slide, porta), pattern/audio/
  automation clips (with fades, gain, stretch, mute), automation lanes with a typed target, and sections. Every
  sink operation is visible through the source side; the engine's `Song` adapter can implement the same traits.
- **importers/exporters**:
  - `ModuleImport` (MOD family: ProTracker / Soundtracker; XM: FastTracker 2): header and sample headers, packed
    pattern cells, XM instrument/sample headers with delta-decoded sample data and envelopes, notes with their
    life (next note / note cut / key off), the shared order walk (position jumps, breaks, pattern loops and
    delays, speed/tempo), pattern clips and the summary.
  - `BandImport`: the track mapping (instrument / drum kit / user Sampler / audio), regions → patterns or audio
    clips, notes with drum-key routing, fader/pan/mute, markers, signature changes and the Sections lane, the
    missing-file report, and the package reader (`import_band_package`).
  - `AlsImport` / `AlsExport`: the Live set XML (gzip), track and return ordering, device chains as named kinds
    with all their parameters, MIDI / audio arrangement clips, automation envelopes linked by `PointeeId`,
    locators and the loop brace.
- **boundaries**: the C++ importers drive engine objects that are not in this crate. For `ModuleImport` the C++
  drives libxmp-lite's *player*, so tick effects (arpeggio, vibrato, pitch/volume slides, retrigger, envelopes,
  ...) are parsed and counted in the summary exactly as the C++ report classifies them, not applied; S3M / IT
  are refused with an error naming the missing libxmp player. For `BandImport` the built-in synth is a named
  preset (`InstrumentInfo::preset`) rather than engine parameter data, and the instrument/effect plugins are
  reported as not converted, as the C++ report does.
- **tested**: `cargo test -p lynx-formats` → 53 passing unit tests:
  - gzip CRC/round trip and a corrupted-byte rejection; XML DOM (entities, CDATA, BOM, UTF-8 values, errors);
    ZIP write→read round trip, the deflated foreign-writer fixture, CRC detection and truncation.
  - FLP: write→parse round trip, trial-save scrambling byte-for-byte against an independent implementation,
    automation-clip/LFO round trip, mixer-preset detection, version/record-size/control-id/readSavedVersion.
  - FLM: write→parse round trip of a full project, module registry, colour↔hue, racks-only mode.
  - GarageBand format: XML and binary plists, EXS zones, song header tempo/sample rate, `projectData`
    extraction (raw and plist-wrapped), metadata application, key names.
  - Model: every `ProjectSink` operation is visible through `ProjectSource`.
  - ModuleImport: a built MOD (sample data, instrument zone, channel, note with its cut-derived length, clip,
    tempo), order jump/break making two clips and detecting the loop, and a built XM (delta-decoded sample,
    keymap range, envelope, note velocity, clip).
  - BandImport: preset/drum classification, the fader curve inverse, a full track/region/marker import, and the
    package error path.
  - FlpImport: metadata, channels/samples/instruments (with FL's parameters), PPQ-rescaled patterns and notes,
    markers with FL actions, mixer inserts with effect slots, automation clips with their links and pattern
    control events, and every arrangement's playlist clips.
  - FlpExport: the inverse mapping and a write→parse→import round trip.
  - FlmImport: channels/racks as mixer inserts, generator and effect modules as named kinds with parameters,
    kit samples as zones, and note/drum/audio/automation lanes.
  - FlmExport: the inverse mapping and a write→parse→import round trip.
  - ALS: Live's time-signature code, its 70-colour table and VST3 id layout; a full set import (tracks, returns,
    master, devices as named kinds with every parameter and their automation target ids, MIDI and audio clips,
    automation envelopes, locators and the loop brace); and an export→parse→import round trip.
- **remaining**: `BlxImport`, `LmmsImport`, `DawProject`, and the S3M / IT decoders of `ModuleImport`; the
  device-specific DSP conversions of the ALS device families (every device is kept as its named kind with all
  its saved parameters, but only the structural/parameter mapping is done). Each is a batch of its own.

## lynx-core

`cargo test -p lynx-core`: 109 tests, all green.

Done: the foundational modules (VideoTime, Adr, FlCurve, MidiOut, MidiControls, Preferences,
NoteCurves, Timecode, TypedNumber, CountIn, AutomationModes, SortOnce, NoteNames, CowVector,
LazyFloats, MidiGenerateOptions) and the Song.h model in `src/song/`: `meter.rs`, `values.rs`,
`note.rs`, `marker.rs`, `clip.rs`, `automation.rs` (incl. AutomationLfo / Automation),
`pattern.rs` (with its step and length methods), `project.rs` (incl. PlayMode), `links.rs`
(incl. Modulator), `channel.rs` (InstrumentKind, PluginRef, sampler / synth settings, ChannelDef),
`mixer.rs` (EffectKind, EffectSlot, PatcherDoc, RackDoc, MixerTrack, Vca, MixSnapshot),
`playlist.rs`, `video.rs` (VideoTrack / VideoSettings and their helpers), and `song.rs`: the
complete `Song` struct with its defaults, arrangements, markers / sections / chords, target and
clip-list passes, performance zone, slot activity, initial values, channel removal and the mixer
insert allocation. TrackEq's conversion laws, cutFadeTicks and swingDelay are in too.

Remaining: the rest of Song.cpp (songLength, removePattern, splitClip, routing / mixer order,
effect-slot edits, automation target values, save/load and metadata, makeDefault and the export /
bounce helpers), then TempoMap, Sections, PatternBlocks, SessionIds, FadeDefaults, ValueMath,
TypedValue, ModelParams, SynthParams, ControllerProfile, SongFade, SongWrap, SongBytes, SongStats,
RangeEdit, PlaylistOps, MixerOps, RackOps, EventEdit, AutoPointEdit, History, Pdc, Scheduler,
MarkerPlan, Performance, ClipLauncher, SessionOps, TrackClips, TrackerGrid, NoteEdit.

Working notes: `rust/parity/song-port-notes.md`.

## lynx-dsp (continued)

`cargo test -p lynx-dsp` is green (136 tests).

- **ported / tested this round**:
  - `ren_dynamics.rs` (`RenDynamics.h`): the release tables, the shared `GainChain` (window
    minimum, follower, release, fixed-point boxcars), `Vox` (one-knob vocal compressor) and
    `DeEsser` (split / wide-band), with the fitted constants.
  - `effects.rs` (`Effects.h`, interface part): `EffectParams` (192 floats), `NoteMask`,
    `EffectParamInfo` / `EffectInfo` and the `Effect` trait with every method that needs no model
    type outside this crate. The slot/kind factories stay with `Song.h`.
  - `oversampler.rs` (`mixsuite::Oversampler` from `MixSuite.{h,cpp}`): the three half-band
    stages, pads and constant base-rate latency (55 samples), block-size independent.
  - `apex_limiter.rs` completed: `ApexLimiterEffect` (the `Effect` impl) with the base and
    oversampled cores, the true-peak guard, Unity / Audition / side chain / dither, the loudness
    meter, `info()` and `param_text()`; `latency_for` now takes `Oversampler::latency()`.
- **remaining**: the rest of `MixSuite.{h,cpp}` (strip effects), the rest of `Effects.{h,cpp}`,
  `SpaceVerb.h`, `EmphasisEngine.{h,cpp}`, `MinPhaseBand.h`, `EmberTape.h`, `Corrode.h`,
  `Soundboard.h`, `Platter.h`, `Timeprism.h`, `Harmonia.h`, `Diptych.h`, `AnvilBus.h`,
  `PitcherDsp.h`, `KiloheartsDsp.h`, and the large engines (`LovePhilter`, `FruityDelayBank`,
  `FruityMultiband`, `ChorusFx`, `MultibandDelayFx`, `Kepler`, `Slayer`, `Harmless`, `Harmor`,
  `Morphine`, `SytrusEngine`, `LynxDrums`, `FlangusFastDist`, `physmod/LynxModel`).

## lynx-engine

Ported and tested (`cargo test -p lynx-engine`: 69 tests, all green):

- `core/OverloadGuard.h` + `OverloadGuard.cpp` -> `overload_guard.rs`
- `core/StretchDefer.h` + `StretchDefer.cpp` -> `stretch_defer.rs`
- `core/AudioCapture.h` -> `audio_capture.rs`
- `core/WarpEngines.h` + `WarpEngines.cpp` -> `warp_engines.rs` + `fft.rs`
- `core/WorkerPool.h` + `WorkerPool.cpp` -> `worker_pool.rs`
- `core/LiveEventQueue.h` -> `live_event_queue.rs`
- `core/AudioEdit.h` + `AudioEdit.cpp` -> `audio_edit.rs`
- `core/AudioEditTools.h` + `AudioEditTools.cpp` -> `audio_edit_tools.rs`
- `third_party/signalsmith/signalsmith-stretch.h` (the stretch core) -> `time_stretch.rs`: the semantic port
  (`configure`, `process`, `exact`, latencies, `outputSeek*`, transposition with the tonality limit, formant
  factor/compensation, presets) on the port's own FFT. `audio_edit.rs` now uses it; the WSOLA fallback is gone
  (the C++ has no WSOLA path).
- `core/AudioToMidi.h` + `AudioToMidi.cpp`, the model-independent half -> `audio_to_midi.rs` (window stitching,
  model-rate resampling, Basic Pitch note creation, melody decoder, options, pitch bends, drum detector).
- `core/TimeStretch.h` + `TimeStretch.cpp` (LYNX's wrapper) -> the second half of `time_stretch.rs`: presets,
  attack splicing, Beats (Classic and Measured laws), Texture and Complex Pro, warp maps and their helpers,
  `timeStretch` / `timeStretchMapped` / `timeStretchSpan`, option keys, cancellation, and `VoicePitchShifter`.
  Boundary: a minimal documented `SampleData` / `SamplerSettings` / `WarpModeSettings` / `WarpPoint` view (only the
  fields these functions touch); lynx-core's real types replace them when Song lands.

Parity note (measured): on a 440 Hz sine stretched 1.5x with the general preset, the strongest bin of the port's
output is 440.0 Hz (0.0 cents off) at the test's 0.5 Hz DFT resolution; the C++ tests allow 3-6 Hz. The port's
stretch is a semantic port of the Signalsmith core, not its SIMD/template implementation.

### Remaining

- `ShifterStock` / `shifterstock` (the rack's pooled voice shifters and its registry) - the `VoicePitchShifter` it
  stocks is ported.
- The `Song`-facing parts of the wrapper (`copySpanInfo` carriers beyond the local view).
- `AudioToMidi.cpp`'s Song-writing half (`clipFrames`, `canPlayNotes`, `addPattern`, `addClipPattern`) - needs
  `Song`, `Pattern`, `ChannelDef`, `Clip`.
- `Recorder.cpp`, `TakeRecording.cpp`, `Comping.cpp`, `ClipLauncher.cpp`, `Performance.cpp`, `RenderAhead.cpp`,
  `Scheduler.cpp`, `RackRenderer.cpp`, `Instruments.cpp` - need the `Song`/`Rack`/`Scheduler` model.
- `src/engine` device/plugin/bridge code - JUCE / OS facing.

## lynx-dsp (round 3)

`cargo test -p lynx-dsp` is green (143 tests).

- **ported / tested this round**: `corrode.rs` (`Corrode.h`): the knob laws, the measured depth
  laws, the legacy Erosion mappings, the closed-form biquad noise gain and the `Engine` (modulated
  1 ms delay line, band-passed noise, stereo blend, 4-point Lagrange read).
- **remaining**: the rest of `MixSuite.{h,cpp}` and `Effects.{h,cpp}`, `SpaceVerb.h`,
  `EmphasisEngine.{h,cpp}`, `MinPhaseBand.h`, `EmberTape.h`, `Soundboard.h`, `Platter.h`,
  `Timeprism.h`, `Harmonia.h`, `Diptych.h`, `AnvilBus.h`, `PitcherDsp.h`, `KiloheartsDsp.h`, and
  the large engines (`LovePhilter`, `ChorusFx`, `MultibandDelayFx`, `FruityDelayBank`,
  `FruityMultiband`, `LynxDrums`, `Kepler`, `Slayer`, `Harmless`, `Harmor`, `Morphine`,
  `SytrusEngine`, `FlangusFastDist`, `physmod/LynxModel`).

## lynx-dsp (round 4: effect infrastructure)

`cargo test -p lynx-dsp` is green (149 tests).

- **ported / tested this round**:
  - `effects.rs`: the boundary views for the Song-owned types the DSP reads -
    `SlotConnections` (routed, main/side source, 8 output pairs), `LiveInput` (the audio
    thread's input channel views) and `HardwareOutput` (per-channel buses, `bus()`,
    `drain_into()`, the active flag and the cue gain), plus the existing `Effect` trait,
    `EffectParams`, `NoteMask` and `EffectInfo`.
  - `mixsuite.rs`: the shared foundations of `MixSuite.{h,cpp}` - `db_to_gain` / `gain_to_db` /
    `log_map` / `lin` / `on` / `coef`, `biquad_mag`, `OnePoleHp`, `Delay2<N>` and the `Meters`
    (gain-reduction / input / output, `peak`, `set`, `set_detector`) - with the `Oversampler`
    already in `oversampler.rs`.
- **remaining**: the five strip effects of `MixSuite.cpp` (Ridge Strip, Glow Leveler, Hush,
  Aether, Ember) and their engine dependencies (`DynamicsSuite`, `EmberClassic`, `EmberTape`,
  `ParametricEqLinear`, `VoiceMatch`, `VoxStrip`, `AnvilBus`, `Soundboard`, `Platter`,
  `Timeprism`, `Harmonia`, `Diptych`), the rest of `Effects.{h,cpp}` (the `EffectKind` /
  `EffectSlot` factory paths of `Song.h`), and `ChorusFx`.

## lynx-platform

Area: `src/ui`, `src/platform`, `src/plugin`, `src/bridge` and the pure-logic helpers they use.
`cargo test -p lynx-platform` is green with 114 tests.

- **ported**:
  - UI/i18n/menus: `i18n` (`ui/I18n.cpp`; tables embedded from `resources/i18n`), `i18n_locale`, `keytext`,
    `menu_custom` (`core/MenuCustom.h`), `menu_custom_ui` (the JUCE-free helpers of `ui/MenuCustomUi.cpp`),
    `menu_mnemonic`, `action_search` (`core/ActionSearch.h`), `action_search_ui` (the palette rows, English
    paths, recent list and footer parts of `ui/ActionSearch.cpp`), `font_preview`, `search_query`,
    `theme_palette` (`core/ThemePalette.cpp` in full: palette, contrast, buttons, menus, adjustments, dots,
    tracks, lit steps), `theme_settings` (the `.lynxtheme` JSON), `theme_look` (the pure colour / menu
    helpers of `ui/Theme.h`), `text_size`, `type_ahead`.
  - Music/editing/maths: `modal_helper` (scales, spelling, signatures, chords, key analysis of
    `core/ModalHelper.h`; the related-key and borrowed-chord panels remain), `piano_roll_tools` (chord
    progression parsing / naming / detection from `core/PianoRollTools.cpp`), `keys` (the chord part of
    `core/KeyMap`), `shortcut_manager` (the KeyPress mapping and shortcut set of `ui/ShortcutManager.cpp`),
    `modmap`, `ruler_gestures`, `value_math`, `stacked_lanes`.
  - Sync/bridge/platform: `midi_sync` (`core/MidiSync.cpp`), `pearch`, `plugin_catalog` (`combinedBits`),
    `desktop_entries` (`core/DesktopEntries.h`), `store_package` (`core/StorePackage.h`), `file_types`
    (the pure desktop-entry text of `platform/FileTypes.cpp`), `paths` (settings / documents / caches /
    plugin folders / case-insensitive resolution / ffmpeg from `platform/Paths.cpp`).
- **deduplicated**: `preferences` is not implemented here. `lynx-core` ports `core/Preferences.cpp`, and this
  crate depends on `lynx-core` and re-exports it as `lynx_platform::preferences`. `notenames`
  (`core/NoteNames.h`) and `timecode` (`core/Timecode.h`) also live in `lynx-core`; `midi_sync` keeps its MTC
  quarter-frame / full-frame helpers because they are part of `MidiSync.cpp`, not `Timecode.h`.
- **tested**: 114 unit tests from Sel168t, KeyText190uv, Issues190nq, Research190on, MidiSync165, Menus190tr,
  Bridge176a, Round190us, Theme162, Typeahead170b, Feat132, Rea153, G1menus190je, Polish190jp, Issues190qj,
  Modal190mc, ChordKey190ty, Store165, Issues274_190qr and the locale checks of tests.cpp, plus edge cases
  (chord parser, search query language, mnemonic marks, text sizes, type-ahead, theme maths, JSON escapes,
  path case matching, desktop-entry quoting, key-press mapping).
- **remaining**:
  - `src/ui`: JUCE widgets. Left pure-logic: `Theme.cpp`'s clip-look and cached drawing helpers,
    `QuickPick.cpp` (needs `AudioEngine` / `GeneratorCatalog`), `TempoTapper.cpp` (its tap maths is in
    `value_math`), `LoopInfo.cpp` (needs `core/LoopAnalysis`), drag/drop maths, and the parts of
    `ModalHelper` after the key analysis (related keys, borrowed chords, voicing).
  - `src/platform`: `NativeEmbed`, clipboard, crash guard, child hygiene and realtime helpers are OS/JUCE
    side effects; `Package.cpp` needs the Windows package identity (its pure rules are in `store_package`);
    `FileTypes.cpp`'s registry / desktop-database writes are OS side effects (its text logic is ported);
    `Paths.cpp`'s `useOwnTempFolder` needs `setenv` (unsafe in Rust 2024) and `relaunchFromAsciiPath` /
    `allowMainThreadStack` / `fileBirthSeconds` are platform syscalls.
  - `src/plugin`: `ExportProcessor.cpp`, `LinkAnchor.cpp` and the CLAP/LV2/VST3 entries need a JUCE
    `AudioProcessor` host; the entries are build glue around that adapter. `ExportCatalog.h` needs the engine's
    `EffectKind` / `InstrumentKind` / `LynxBanks`.
  - `src/bridge`: `Bridge32Main.cpp` is a JUCE/Windows process entry; its pure helpers (`PeArch`,
    `PluginCatalog::combinedBits`) are ported.
  - `ControlSurface`, `RemoteMap` and `PluginLayout` live in `src/core` (the `lynx-core` crate) and need its
    `Song` / `PluginHost` model; they are not forked here.
