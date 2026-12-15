# lynx-core-e porting notes

Reference: `/home/kenneth/LYNX-SHARE/src/core` (C++), tests in `/home/kenneth/LYNX-SHARE/tests`.
This crate depends on `lynx-core`, `lynx-core-d` and `lynx-plugin-d`.

## Ported

| Module | C++ source | Notes |
|--------|------------|-------|
| `racklayout.rs` | `RackLayout.h` | the "+ add channel" box and its hit test |
| `rackgroup.rs` | `RackGroup.h` | the two selection switches, `acts`, `Group::follow` |
| `rackfilter.rs` | `RackFilter.h` | built-in views, `shows`, `keepShown`, `shownName`, `clamp`, `groupForNewChannel` |
| `rackauto.rs` | `RackAutomation.h` | gaps, clip flags, rows / rowsBefore / order, filter view, channel inserts, row moves and block passes; the trigger queries (`heldFor`, `hasTriggers`, `lastTrigger`, `triggeredAt`, `triggeredValue`) |
| `rackselection.rs` | `RackSelection190ta.h` | gradient / all colours, mute, swing mix, mixer tracks of a selection |
| `rackzip.rs` | `RackZip.h` | the zipped-channel strip layout, hit tests and bar shading |
| `mixerops.rs` | `MixerOps.{h,cpp}` | fader law, VCA faders, `remapTrackReferences` (and the insert remap it needs), `swapTracks`, `moveTracks`, `insertTracks` / `insertTrack`, `deleteTrack`, `linkChannels`, `removeUnusedTrailingInserts`, `gradientColourStep`, `insertLinked`/`insertNonEmpty`/`unusedTracks`/`trimTracks`/`trimUnusedTracks` (round 190jv, incl. the plugin/channel side-routing test), `hiddenUnusedInserts` (round 190am), `revealedAfterDelete`/`selectionAfterDelete` (round 190ng), `neighbourTrack` (round 190nq), `deleteTracks`/`reconnectLostSend`/`removeLostSends`/`playlistTracksLinkedTo` (round 186c), `displayOrder`/`groupOf`/`canFold`/`groupBus`/`foldView`/`toggleFold`/`foldAll`/`createGroup`/`autoColorGroup`/`gradientColour`/`setSeparator`/`dockTracks` (rounds 146a/149/177a), `playlistOrderInserts`/`playlistGroupInserts`/`followPlaylistGroups`/`arrangeLikePlaylist` (round 186c), the routing menu (`routeSelectedTo`/`switchSelectedRoute`/`routeToSelected`/`loopingRoutes`/`createSubmix`) and latency/insert-count helpers (rounds 165f/190fl/190rx), `assignNewAudioTracks`/`unassignAudioTracks` (round 177a), `firstTrackFreeIn`/`insertDisplayName`/`placeRenderedFiles` (round 167a), `moveEffectSlot` (round 170b), `openSampleInMasterEditor` (round 190gw) |
| `simpletracks.rs` | `SimpleTracks.{h,cpp}` | the Simple-workflow track kinds (names/colours/icons), `nextEmptyTrack`/`appendTrack`/`rowsShown`/`anyTrack`, `addTrack` (Voice/Guitar/Bass/Audio audio tracks, Instrument/Sampler, Drums/Pads kit groups, on a copy so errors leave the song alone), `rename`/`recolour`/`kindOf`/`insertOf`, `ensurePattern`/`patternOf`/`editorPattern`, `loopBeats`/`tempoInName`, `isEmptySong`, `folderPlan`/`stemTrackName`, the shared Reverb/Echo sends and `resetLevels`, and Duck-under (`duckSlot`/`setDuck`/`setDuckAmount`) (rounds 184a/190ds/190fo/190ot/190p/190qu/190uq) |
| `patcher.rs` | `Patcher.{h,cpp}` (document half) | node ports (incl. the VFX branch: `VfxKind`/`vfx_kind_of`/`vfx_read_state`/`vfx_write_state`, output counts, `shownMidiOutputs`, `vfxHostPorts`), bus heads, structure comparison, layer children, aux output tracks, hardware-I/O check, node / cable / Surface / parameter-port editing, MIDI pins and routes |
| `patcherize.rs` | `Patcherize.{h,cpp}` | channel and slot patcherize, `slotsForAll` |
| `drum_split.rs` | `FlpImport.cpp` | `drumPadChannel` / `splitDrumChannel` (kit split, notes, loops, clips, layers, targets, rack rows) |
| `plugin_db_folder.rs` | `PluginDbFolder.{h,cpp}` | `safeFileName`, `kindFolder`, `folderOnDisk`, entry text format / parse, and the tree: `refresh`, `apply`, `entryFile`, `groupFolder`, `Installed`, `database.index`, migration and the `FileSystem` trait (`StdFileSystem` + `MemoryFileSystem`) |
| `foreign_state.rs` | `PluginSubstitutes.cpp` (state readers) | `xmlUnescape`, JUCE XML attributes, Waves `<PluginName>` / `<Parameters>` / RealWorld values |
| `plugin_presets.rs` | `PluginPresets.{h,cpp}` | preset text file, folder names, VST2 `.fxp` / `.fxb` parse / write, audition rule |
| `plugin_substitutes.rs` | `PluginSubstitutes.{h,cpp}` (model + table/matcher/translation) | entry / parameter-map / identity types, table parser, built-in table + global registry (`plugin_substitutes` / `register_plugin_substitutes` / `find_plugin_substitute`), `map_value`, `plugin_identity` (via `lynx-core-d`), matching by VST2/VST3/CLAP/Waves-shell name and by names, `make_substitute_slot` (VST2/XML/Waves param maps + replaced/default presets), substitute/restore, lossless `foreign_to_text`/`foreign_from_text`, `fresh_air_amounts`, `auto_tune_pro_params`, `soundtoys_preset_hash`, `soundtoys_state_hash`, `VocalScale` / `vocal_scale_mask`, `auto_tune_pro_key`, `auto_tune_pro_note_edits`, `waves_tune_scale`, `pitch_corrector_scale`, `SubstituteContext` / `substitute_context_of` / `substitute_effect_slot_with_context`, and the Waves Renaissance Compressor / DeEsser / CLA-2A / L2 / SSLComp (+ Crest bus) translators (`translate_waves_rcomp`, `translate_waves_deesser`, `translate_waves_cla_2a`, `translate_waves_l2`, `translate_waves_sslcomp`, `translate_waves_sslcomp_bus`, rounds 113/190jh/190kt), the round-190mm (dyn) family (`translate_waves_rvox`, `translate_waves_rdeesser`, `translate_waves_c6`, `translate_waves_api2500`, `translate_waves_maxxbass`, `translate_waves_rbass`, `translate_waves_vitamin` — Compressor's Vox/API laws, Hush's Renaissance law, Prism's C4 law plus its C6 floating bands, Low Lifter's bass law, Aether's Vitamin law), and `translate_waves_ns1` (Quell's matched/zero/NS1 laws), `translate_waves_s1_imager` (Stereo Shaper matrix), `translate_waves_cla76` (Crest's FET law, round 190ky), `translate_waves_doubler` (Gemini Doubler) |
| `soundtoys.rs` (+ `soundtoys_tables.rs`) | `PluginSubstitutes.cpp` Soundtoys sections | round-135 known states, round-136 Decapitator/PanMan/AlterBoy/EchoBoy translators, round-190kv factory-preset tables |
| `plugin_scan_policy.rs` | `PluginScanPolicy.h` | scan timeouts, `ChildWatch`, failed-row format, LV2 stamp |

## Duplicates skipped (already in `lynx-core`)

- `Song.h`'s mixer / Patcher / rack model: `song/mixer.rs` (EffectSlot, PatchNode,
  PatcherDoc, RackDoc, MixerTrack, Vca, MixSnapshot), `song/values.rs` (PatchWire,
  PatchZone, PatchParam, SurfaceControl and the patch pin helpers).
- `RackOps.{h,cpp}`: `song/rackops.rs`.
- `MixerOps` insert allocation: `song/mixerops.rs`.
- `VoltageController`: `song/voltage.rs`.
- `MixerLayout.h` and `PluginCatalog` are in `lynx-platform`; `PluginLayout` / `RemoteMap` are in
  `lynx-pluginmodel`.

## Boundaries (documented in the code)

- `patcher.rs`: a Script node's control outputs are not counted (`script::describe` runs the
  script's `createDialog` on the Python thread); `effectInfo(kind).name` is not in lynx-core (a
  built-in node without a label is named by its `EffectKind` variant). The VFX header/count half
  (`VfxKind`, `vfx_read_state`/`vfx_write_state`, `vfx_kind_of`), the Keyboard Controller
  check (`lynx-core-d::flsytrus::parse_keyboard_controller`), the Hardware Insert round-trip and
  the Atrium dense switch in `sameEffectSetup` are ported.
- `patcher.rs` graph runtime: the process loop, latency planning, wire delay and VFX note routing
  need the `Effect` / `Instrument` traits of the dsp crates. `GRAPH_CAPACITY` and
  `usesHardwareIo` are the model-only parts.
- `mixerops.rs`: the FL-origin state rewrite (`flpexport::fingerprint`, `patchOriginTracks`) and
  the Transporter send parameter are not ported (the origin model is in the formats crate, the
  parameter index in the dsp crate).
- `plugin_db_folder.rs`: the tree is built on `Folders` from `lynx-plugin-d::plugin_folders`
  (the C++ header says `plugincatalog`; the Rust split put it there). All disk access goes through
  the `FileSystem` trait (`StdFileSystem` for the real one, `MemoryFileSystem` for tests). The C++
  `installedLater` writer thread is synchronous here: same final tree, no UI-thread offload.
- `plugin_presets.rs`: the VST3 `.vstpreset` path goes through the host (UI).
- `plugin_substitutes.rs`: the table parser needs `effectKindNamed(name)` and
  `paramNamed(kind, name)` from `core/Effects.cpp` (the effect registry). No Rust crate has them
  yet (`lynx-core-f::effect_names` only maps kind -> name). The WaveShell branch of the matcher
  needs `wavesPluginName` (JUCE XML state), and the parameter translation needs the VST2 / XML /
  Waves readers. `splitFlVst3State` comes from `lynx-core-d`.
- `rackauto.rs` trigger queries are pure over `Song`; the renderer only reads them, so the tests
  use a small `at()` helper standing in for its automation slot.

## Tests

Each test carries the name of the C++ case it comes from. `cargo test -p lynx-core-e`: 152 passed.

Cases left out because their dependency is not in this crate:
- `Patcher141Tests.inc` graph / render cases (the DSP is in the dsp crates).
- `PerfMode165Tests.inc` patcherize render comparisons (the document checks are ported).
- `RackAutomation190oo` `.flp` import (the drum-kit split is now ported in `drum_split.rs`).
- `RackAutomation190ow` cases that need the renderer's automation-clip playback (the trigger
  queries themselves are tested).
- `PluginSubstitutes` cases: the table parser and matcher need the effect registry and the
  foreign-plugin state parsers.

## Remaining work

- `PluginSubstitutes.{h,cpp}`: most named state translators (`entry.translator`) are known to the parser but not run yet — the remaining Waves translators, the FabFilter registry, and the fitted-map / Slim EQ translators need their DSP parameter laws. Run so far: the Soundtoys family (`soundtoys.rs`, incl. known-state and factory tables), `fresh-air`, `auto-tune-pro`, `waves-tune`, `waves-rcomp`, `waves-deesser`, `waves-cla-2a`, `waves-l2`, `waves-sslcomp`, `waves-sslcomp-bus`, the round-190mm (dyn) family (`waves-rvox`, `waves-rdeesser`, `waves-c6`, `waves-api-2500`, `waves-maxxbass`, `waves-rbass`, `waves-vitamin`), `waves-ns1`, `waves-s1-imager`, `waves-cla-76`, `waves-doubler`, `waves-h-delay`, `waves-supertap`, `waves-rchannel`, `waves-atlas`, `waves-ar-plates`, `waves-reverb`. Still named-but-not-run: `waves-api-550`, `waves-scheps-omni`, `ssl-vocalstrip-2`, `ssl-drumstrip`, `ssl-guitarstrip`, `harrison-strip`, `vcc-channel`, `lustrous-plates`, `slate-infinity-eq`, `eiosis-aireq`, `fitted-map`, `kilohearts`. Pure readers & context ported: `fresh_air_amounts`, `auto_tune_pro_params`, `soundtoys_preset_hash`, `soundtoys_state_hash`, `auto_tune_pro_key`, `auto_tune_pro_note_edits`, `waves_tune_scale`, `pitch_corrector_scale`, `SubstituteContext`, `substitute_context_of`.
- `Patcher` graph runtime and VFX routing: needs the dsp crates' `Effect` / `Instrument` traits.
  A Script node's control outputs need `script::describe` (the Python thread).
- Render / `.flp` import tests (engine / importer dev-dependencies).
