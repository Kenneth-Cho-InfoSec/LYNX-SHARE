# lynx-core-f porting notes

Sources from `src/core` that this crate owns, and where each stands.

## Ported

| C++ source | Rust module | Notes |
|---|---|---|
| `ProjectSafety.h` / `.cpp` | `src/project_safety.rs` | Backups and rotation, crash recovery, session markers, version names, sample packages, the Versions panel's names and labels, start-up file arguments. |
| `ExportNaming.h` | `src/export_naming.rs` | Wildcards, the window's list, folder templates and safe file names. Kept here because `export_options::stem_file_name` uses it. |
| `ExportOptions.h` / `.cpp` | `src/export_options.rs` | The pure-logic part: `Options`, enums, format lists and names, text round-trip and clamping, FL's format mask, size/bar estimates, AAC rate choice, the Kaiser decimator, stem names, presets, last export, tail handling, channel folding, duration text. Kept here because `export_render` and `export_bundle` use it. |
| `ExportOptions.h` / `.cpp` (engine-facing half) | `src/export_render.rs` | `hasSelection`, export spans and marker skips, `makeRenderSong`, `stemTracks` (including FPC pad outputs), `stemChannels`, channel-stem songs, `midiExportNotes`, marker/section splitting and file counts, WAV extra chunks (`smpl` / `acid` / `cue` / `LIST` / `tlst`) with their file readers and writers, `planStemTap` and `StemMixer`. |
| `ProjectContents.h` / `.cpp` | `src/project_contents.rs` | Patterns, samples, generators, effects and automation items. |
| `Effects.h` / `Effects.cpp` (names) | `src/effect_names.rs` | The complete `effectInfo().name` table for all 156 `EffectKind` values, used by `project_contents::effect_slot_name`. |
| `ExportBundle.h` / `.cpp` | `src/export_bundle.rs` | The plan, stem/MIDI file list, key signature, tempo/key text and README. The renderer is the `QuickRender` trait; `SongQuickRender` implements it from `lynx-core`'s Playlist. |
| `HardwareOutput.h` (pure-logic half) | `src/hardware_output.rs` | `outputTargets` / `outputChannelsOf` / `outputAvailable` / `outputTargetName`, `addToOutput`, and issue #289's `hardwareExportLayout` (the Channels = HardwareOutputs file layout `ExportOptions` refers to). The `HardwareOutput` buses are in `lynx-dsp`; the renderer stays engine-side. |
| `HardwareInsert.h` (pure-logic half) | `src/hardware_insert.rs` | Param/meter indices, `dbOf`/`gainOf`/`dbValue`, `channelOf`/`channelValue`, `roundTripOf`/`roundTripValue`, `isRouted`, `latencyOf` (the constructor's initial latency), `measuredSetup`/`setMeasuredSetup` in the slot state, `outputModeOf`, `paramText`, and the `forEachHardwareInsert` song/Patcher walk behind `countActive`/`returnsFromInput`. The `HardwareInsertFx` effect (dry delay line, per-block buses, ping) stays engine-side: it needs `LiveInput` + the `lynx-dsp` buses and a renderer. |
| `QuickRender.h` / `.cpp` | `src/quick_render.rs` | The full pure-logic surface: pattern render names/empty law, `makePatternRenderSong`, `applyPatternRender`, `planSelection` / `planTrack` (groups and every `Start`) / `planRange`, `makePlanRenderSong`, `applyConsolidation` (time-selection cuts, the grouped new track), `exportTracks` / `trackExportName`, project bones and `ticksForSeconds`. The renders themselves stay engine-side (see Remaining work). `export_bundle`'s `SongQuickRender` remains the narrow clips-only boundary its plan needs. |
| `Templates.h` / `.cpp` | `src/templates.rs` | Built-in templates, `NewProjectSetup` name/path laws (`legalProjectName`, `newProjectPath`, `projectFolderSavePath`, `freeProjectName`), `NewProjectDefaults` text round-trip and `applyNewProjectDefaults`, `linkClipLaunchStrips`, `adoptFlPluginLevels`, `TemplateChoice` / `StartupProject`. The three synth presets are spelled out from `SynthPresets.cpp` (see the module's `shortcut:` note). |

## Dependencies

`lynx-core`, `lynx-core-d` (the FPC kit reader), `lynx-core-j` (the Video Player state behind a `videoplayer` channel's sample path in `project_safety`'s walk), `lynx-dsp` (the export `Dither`) and `lynx-midi` (the project key and FL reference scales).

## Engine boundary

`plan_stem_tap` takes `StemPlanInputs`: the one fact the pure planner cannot see is whether the render projected stand-ins / frozen audio (`standins::hasAny` in the C++). The engine supplies that; everything else is planned from the `Song`.

## Removed

- `ExportSilence.h` (`src/export_silence.rs`) was an unused duplicate of `lynx-engine-h`'s canonical port and was deleted.

## Skipped as already ported

- `DawProject.h` / `.cpp` — already in `lynx-formats/src/dawproject.rs` (and `lynx-formats-e/src/dawproject_ext.rs`).
- `ProjectKey.h` — already in `lynx-midi/src/keyregions.rs`; `lynx-core` holds `ScaleHighlight`.
- `ExportDone.h` — already in `lynx-engine-h/src/export_done.rs`.
- `ExportSilence.h` — canonical in `lynx-engine-h/src/export_silence.rs`.

## Audit of Import*/Export*/Daw*/Project* sources

Every file in that family has a Rust module: `DawProject` (lynx-formats), `ExportBundle` / `ExportNaming` / `ExportOptions` / `ProjectContents` / `ProjectSafety` (here), `ExportDone` / `ExportSilence` (lynx-engine-h), `ProjectKey` (lynx-midi).

## Tests

Inline Rust tests mirror the matching C++ suites:

- `SafetyTests118.inc` → `project_safety::tests`
- `Export190kaTests.inc` → `export_options::tests`
- `Issues190ngTests.inc` → `export_naming::tests`, `export_options::tests`
- `Issues190qbTests.inc` (folders in the export name) → `export_naming::tests`
- `Details2_190tdTests.inc` (preset rename) → `export_options::tests`
- `QaFix190kqTests.inc` → the silent-export case moved to the canonical `lynx-engine-h` port
- `UiFl115Tests.inc`, `GranDrop165Tests.inc` → `project_contents::tests`; `ProjectContents.cpp` `insertName` / `playsSampleFile` / `pluginWindowTakesSample` every branch and bound → `project_contents::tests` `insert_name_and_sample_kinds_match_cpp`
- `ExportSections190apTests.inc`, `Sections190olTests.inc` (sections) → `export_render::tests`, `export_options::tests`
- `StemPass190gjTests.inc` (the tap's inputs), `Small190ghTests.inc` (extra outputs), `QuickWins190vtTests.inc` (the Current stem) → `export_render::tests`
- `DialogsTests84.inc` (options text, render ranges, stem lists, tail/mono, dither without noise shaping) → `export_options::tests`, `export_render::tests`
- `RenderKhz392Tests.inc` → `export_naming::tests`
- `Beta190vrTests.inc` (the `savedBy` version rule) → `project_safety::tests`
- `ExportBundle184aTests.inc` → `export_bundle::tests`
- `HwOut156Tests.inc` (`hwout_targets_pairs_then_monos`, `hwout_routing_math`) and `Batch292Tests190sw.inc` (`issue289_190sw_the_hardware_outputs_files_channels`) → `hardware_output::tests`
- `Iss158Tests.inc` `iss158_midi_export_writes_what_plays` → `export_render::tests`
- `DialogsTests84.inc` (new-project setup/templates, empty template, template choice text, free project names, folder save path), `Templates.cpp` trap/house contents, `Workflow163Tests.inc` (new-project defaults text round-trip/clamping and apply) → `templates::tests`
- `Design190ooTests.inc` `design190oo_cliplaunch_strips_option` → `templates::tests` (the `design190oo_extras_listed` case is `LynxExtras.h`, ported in `lynx-ui-g`)
- `Markers190svTests.inc` `markers190sv_export_range` (the `=START` / `=END` export range over `exportSpans` / `makeRenderSong`) and `Rea139Tests.inc` `rea139_midi_export_notes_follow_the_playlist` (`midiExportNotes` clip offset/cut/muted/pattern-mode) → `export_render::tests` (the parse/playback cases are `MarkerPlan.h`, in `lynx-core` / `lynx-oracle-tests`)
- `FlParity190prTests.inc` `flparity190pr_export_follows_start_skip_and_pause_markers` (`exportSpans` Start/skip following, chained skips, `makeRenderSong` offsets) and `Edit177dTests.inc` `pain177d_instruments_only_channel_stems` (`makeChannelStemSong` wet/dry, source untouched) → `export_render::tests`
- `Markers165Tests.inc` `markers165_export_plays_straight_through_like_fl` (`makeRenderSong` keeps markers, drops their actions) and the export-spans part of `Community190riTests.inc` `community190ri_marker_skips_chain` (chained skips/pause/loop spans; the playback beats are `MarkerPlan.h` in `lynx-core`) → `export_render::tests`
- `Rea167lTests.inc` `rea167l_export_wav_extras_match_fl` (FL's exact extra bytes, `wavExtras` from a song, defaults) and `rea167l_export_wav_extras_song_markers` (markers at their time, selection offset, `appendWavExtras` / `wavDataFrames`) → `export_render::tests`

- `HwInsert164Tests.inc` `hw164_params_and_defaults` (pure half: encodings, formatted param text, initial latency, active/input counts) → `hardware_insert::tests`; the audio/ping cases (`hw164_return_lines_up_with_the_dry_path`, `hw164_send_return_gains_and_mono`, `hw164_offline_passes_the_dry_signal_at_its_latency`, `hw164_ping_measures_its_own_path`) drive the ported `HardwareInsertFx` through a loop-through device in the same tests module. Its cost case is a timing print in the C++, not behavior, and is not ported
- `Rea134Tests.inc` `rea134_recording_names_like_fl` / `rea134_unused_recordings`, `Stab190rpTests.inc` `stab190rp_session_markers_per_process` (pure half), `PlugLevel190adTests.inc` (`adoptFlPluginLevels`), `Rea139Tests.inc` (`withSingleFormat`) → `project_safety::tests`, `templates::tests`, `export_options::tests`; `safeFileName` (QuickRender.cpp), `splitFolders` (ExportNaming.h) and `appendWavChunks` (ExportOptions.cpp) file law → `export_bundle::tests`, `export_naming::tests`, `export_render::tests`

`cargo test -p lynx-core-f`: 138 passed, 0 failed (133 before the `HardwareInsertFx` batch; 119 before the QuickRender batch: `Rea168eTests.inc`'s pattern-render, consolidate, export-tracks, ticks-for-seconds and project-bones cases plus `planRange` and its remaining `finish` branches; the mastering and keys cases of that file are `Mastering.h` / Keys, other crates' ports). `project_safety`'s sample walk now follows `MissingFiles.cpp`'s `forEachSample` in full (zones on every non-FLKeys channel, ThreeOsc/Soundfont sample paths, stand-ins, frozen stems, the Video Player's video, video tracks, Patcher graphs, parallel branches and bus heads; path-key dedupe and relinking), with `SafetyTests118.inc` still green. Hardware-output property tests (layout oracle + cap monotonicity/order invariance, routing per-mode/centred/superposition/short-buffer, target list + name-suffix/monotone availability, hardware-outputs file estimate/channel-count/naming) are in `hardware_output::tests`.

## Remaining work

- The stand-in projection itself stays in the engine; this crate only takes its presence as a boundary input.
- `DialogsTests84.inc` `export_mp3_encoder_frames` is not portable yet: `lynx-codecs` owns the `Mp3Encoder` port, and only its pure-logic half (`Mp3Scan`, `scan_mp3`, `plain_ascii`) exists there; the encoder class wraps `libmp3lame`.
- `Small190ghTests.inc` `small190gh_render_is_the_same_in_any_block_size` and `small190gh_channel_stems_and_top_level_insert_stems_sum_to_the_mix`, and `StemPass190gjTests.inc` `stems190gj_taps_of_one_render_equal_each_stems_own_render`, need a full renderer with taps. `lynx-engine` owns that port: `rack_render.rs` has the `RackCore` serial process slices, but not the `RackRenderer` / `RackState` / `RenderTaps` transport wrapper the C++ tests drive.
- `HwOut156Tests.inc` `hwout_renderer_feeds_buses_and_master` needs the `RackRenderer` / `RackState` wrapper that feeds monitored inserts into the `HardwareOutput` buses. Rechecked 2026-12-14: `RenderTaps` / `copy_to_render_tap` exist in `lynx-engine`'s `rack_render.rs` and `RackCore` renders serially, but there is still no `RackState::build` / `hwRoutes` / live-input-to-hardware-output feed, and `lynx-codecs`' `Mp3Encoder` is still only `scan_mp3` / `plain_ascii` (the encoder class wraps libmp3lame), so `DialogsTests84.inc` `export_mp3_encoder_frames` stays unported. `hwout_flp_import` belongs to the FLP importer (`lynx-formats`).
