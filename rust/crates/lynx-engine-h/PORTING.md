# lynx-engine-h porting notes

Export / project-key / naming / offline-render-end modules from `src/engine` and `src/core` that are not already in
`lynx-engine`, `lynx-engine-d`, `lynx-engine-e..g` or `lynx-app`. Every module is a working port; there are no stubs.

## Checked first (already ported elsewhere, skipped)

- `src/flp/Flp.*`, `FlpWrite.*` → `lynx-formats` (`flp.rs`, `flp_write.rs`, `flp_import.rs`, `flp_export.rs`).
- `src/engine/ProjectFile.*` → `lynx-app` (`project_file.rs`).
- `src/engine/SafeWrite.h`, `FileSort.h`, `RemoteJson*`, `RemoteAuthentication.h`, `RemoteFileSecurity.h`,
  `RemoteNotes.h`, `RemoteHistory.h`, `ProjectPackage.*`, `MediaPack.*` → `lynx-engine-d`.
- `src/core/ProjectContents.*`, `ProjectSafety.*` → `lynx-core-f` (`project_contents.rs`, `project_safety.rs`).
- `src/core/RenderAhead.*` → `lynx-engine` (`render_ahead.rs`).

## Overlapping export ports: which home should survive

`lynx-core-f` also holds its own `export_naming.rs`, `export_options.rs` and `export_silence.rs`, written
concurrently with this crate's. Compared side by side, this crate's are the more complete:

- `export_naming`: same functions plus public `is_token_char` and `value_of` (core-f keeps those private);
- `export_options`: same functions plus `legal_name`, `section_base_name` and `section_options` (and it is the one
  the `export_song` / `wav_extras` ports build on);
- `export_silence`: same public `reason`, with more direct tests.

**Recommendation: the export modules live in `lynx-engine-h` and `lynx-core-f` drops its three copies** (`export_naming`,
`export_options`, `export_silence`). `lynx-core-f` keeps `project_contents` and `project_safety`, which only it has.
This crate must not depend on `lynx-core-f` just to share them, so the duplication stays until that crate is edited;
one copy of each header is the goal, not two.

## Ported

- `export_naming.rs` — `src/core/ExportNaming.h` (issue #215): the wildcard list, `Context`, the value text
  (`bpm_text`, `month_name`, `khz_text`), `substitute` (longest match after `$`, `$$` = `$`, `keep` for stems),
  `sanitise` (illegal/control characters, trailing spaces and dots, Windows device names, 180-byte UTF-8 limit),
  `has_stem_wildcard`, `split_folders` / `has_folders` and `resolve` (folders, `$take`, stems).
- `export_options.rs` — the JUCE-free part of `src/core/ExportOptions.{h,cpp}`:
  - the enums and `Options`, the choice lists, `extension` / `format_name`;
  - `formats_of`, `fl_format_bit`, `fl_last_exported_mask`, `with_fl_last_exported`, `with_single_format`;
  - `file_bits`, `uses_dither`, `mp3_sample_rate`, `aac_decimation` / `aac_sample_rate` and `decimate`;
  - `clamped`, `to_text` / `from_text`, `length_in_bars`, `estimated_bytes`;
  - `legal_name`, `stem_file_name`, `section_options`, `section_base_name`;
  - presets and "same as last time" (`clean_preset_name`, `presets_to_text` / `presets_from_text`, `with_preset`,
    `without_preset`, `with_preset_renamed`, `last_export_to_text` / `last_export_from_text`, `same_as_last_file`);
  - post-processing (`apply_tail`, `normalize_gain`, `to_channels`, `channel_count`, `format_duration`).
- `export_song.rs` — the song- and mixer-walking half of `ExportOptions.cpp`:
  - `has_selection`, `export_spans`, `export_spans_fl_actions` (FL's Start / skip actions, then LYNX's =START / =END);
  - `make_render_song` (Pattern Blocks, the selection or marker spans with clips cut at their edges, silence when
    nothing is in the range, repeated passes, the tail, effects / polyphony switches, marker actions made plain);
  - `stem_tracks` / `stem_tracks_only`, `stem_channels`, `make_channel_stem_song`;
  - `marker_sections`, `make_section_song`, `exports_sections`, `lane_sections`, `export_sections`, `file_count`;
  - `pattern_clip_stops_at` and `midi_export_notes` (FL's MIDI export of the Playlist).
- `wav_extras.rs` — FL's extra data in exported WAV files: `WavExtras` / `Cue`, `wav_extras` (markers, tempo, meter,
  music length), `wav_extra_chunks` (smpl / acid / cue / LIST adtl / tlst), `append_wav_chunks`, `wav_data_frames`
  and `append_wav_extras`.
- `session_pack.rs` — slice of `src/engine/SessionPack.{h,cpp}`: the package manifest (`Manifest`, `MediaEntry`,
  `PluginIdentity`, `SessionParticipant` from `lynx-core`) with its compact JSON round trip, `media_entry`, and the
  archive packing / unpacking over `lynx-formats`' ZIP reader and writer (`pack_entries`, `pack_archive`,
  `unpack_archive`, which checks every media entry the manifest lists). Also the stand-in planning and rendering
  (`plan_renders`, `render_stand_ins`, `apply_rendered`, `sound_end`), the per-channel/insert renders that feed them,
  `fresh_for_export`, `resolve_plugins`, `source_hash`, `tail_ticks`, the JUCE ZIP layout (`pack_archive_juce`) and
  media de-duplication (`dedupe_media`). Choosing a song's media files is not here.
- `session_parts.rs` — `src/core/SessionParts.{h,cpp}` (Online Sessions, round 168a): `invite`, `guest_copy`,
  `extract`, `merge` / `MergeReport` and `keep_only_part`, plus `owner_of_channel`. A part is the participant's own
  channels/patterns/notes/automations/clips/inserts/rows plus stubs of referenced host entities; merge replaces that
  area by uid and moves reserved inserts/rows when the host used them meanwhile.
- `stem_split.rs` — `src/core/StemSplit.h` ("Extract stems from sample", issue #27): the segment constants, the
  `Model` / `WhenDone` / `Options` form state with its text round trip, the pinned model files, `wanted_stems` /
  `passes_for` / `download_bytes`, the thread count (and Limit CPU / Safe mode), `num_segments`, the overlap-add
  separation (`separate_into` / `separate`, a graph is a closure) and `add_stem_clips` (stems on new Playlist tracks
  with their channels, grouping, new inserts and the source mute). The ONNX graph itself is the UI's.
- `stem_mixer.rs` — `StemTap` / `StemMixer` / `plan_stem_tap` of `src/core/ExportOptions.{h,cpp}`: the Master a stem
  render adds up (its own channels, then each tapped insert at its route level through its delay) reproduced from the
  shared render's taps, block by block, over `lynx-core`'s `DelayLine`.
- `exporter.rs` — slice of `src/engine/Exporter.{h,cpp}`: `ExportSettings` (the short form of the command line,
  the self-test and "Render to audio"), `to_options` (format, bits, dither, rate, range, tail), `export_extension`,
  `tail_seconds_for`, `tail_ticks_for` (the render's music / loop ticks and the tail's ticks at the tempo there),
  `export_music_seconds`, `Options::realtime` (the options a real-time bounce changes), `formats_writable` (M4A needs
  the system AAC encoder, passed in), `can_replace` / `in_use_message` / `replace_target` (round 162, issue #9: a finished temporary file replaces
  its target, or the old file stands), `ogg_quality_index`,
  `song_hosts_plugins` and `StemRunStats`; `ExportJob::new` clamps its options as the C++ constructor does. Also the
  pure orchestration of `runStemExport`: `run_stem_export` over a `StemRunHost` trait (caller-passed pass / job making
  and running), `StemJobRequest` and `stem_per_pass` (the 2 GB batching, streamed files unlimited): which targets share
  a pass, the mix probe and its length, the separate fallback, cancellation points, progress / status / done. The
  concrete host (the engine and the file writer) is the app's; the live-plugin hold is not here.
- `project_downgrade.rs` — `src/engine/ProjectDowngrade.cpp`: a `Json` document value (parse, serialize,
  object order kept), `RELEASES`, `Loss` / `Copy` and `copy_name`, `to_release_0133` (Diptych flattening and target
  detachment), `to_release_0132` (`own_data_sets`, `draftLength`, `playlistTracksPinned`, clip index 26, slot `title`,
  `heldNotes`, DirectWave `0x4C59` zone record stripping, LYNX drum `modelParams` / target checking, Slicex
  automation, `item_notes_for_0132`, and `effectsOn`), `for_release_through_0132`, and `no_length_rule_of` /
  `lynx_drum_kind`. Also the whole 0.1.32 → 0.1.31 step (`to_release_0131`, with `slots_for_0131` and
  `note_repeats_for_0131`: rows past 10 and their automation, ratchets as their strikes, dropped Conditions, channel
  Pitch / 3x Osc automation, Effector's newer Kilohearts laws, engineRev 5 note behaviour, controller links, and the
  engine revision caps), two 0.1.31 → 0.1.30 parts (`key_markers_for_0130`: key marker keys dropped;
  `jsfx_for_0130`: JSFX slots emptied and JSFX channels turned into empty Samplers) and the whole 0.1.28 → 0.1.27 step
  (`to_release_0127`: Anvil Bus flattening, cut/pad/warp/freeze settings, clip groove and envelope fields,
  multi-target automation links, and the song keys). `project_downgrade/chain.rs` holds the full release chain:
  `to_release_0130` (the 0.1.31 rollup parts, LYNX Model / newer effects / Helix round 4 / Sections / Chord lane and
  the rest of the 0.1.30 step), the 0.1.30 → 0.1.28 rollup step, `to_release_0128`, and `for_release` (steps newest
  first, then the `savedBy` / `copiedFrom` stamp). `lynx-app` is a dev-dependency (no cycle), so `item_notes_for_0132`
  is tested on a real `.lynx` written by `lynx_app::project_file::to_json` and the result is loaded back by `from_json`.
- `export_checks.rs` — the pure decisions of `src/engine/Export397Test.cpp`, `ExportParityTest.cpp` and
  `RenderAgainTest.cpp`: the `Audio` measures (RMS, audible, max difference, first sound), the dB text and "where two
  renders part", the kept playback file name and the keep / render-ahead switches, the 397 measured window, file tag,
  regression cases, −90 dB depth rule and result line, the render-again songs (exact notes, Song mode) and its
  "again must be audible and equal" condition, the tests' export options (`parity_options`,
  `render_again_options`), the parity diagnosis switches (`LYNX_EXPORTPARITY_CHANNELS` / `_NOAUTO` /
  `_ENGAGE_AT` / `_RELEASE_AT`, with JUCE's `getDoubleValue` prefix parsing), and the 397 report's measures
  (`Export397Measure` over `EXPORT397_BAND_CENTRES`: the mid's Welch octave bands, side/mid, RMS and peak),
  `best_lag`, `null_depth`, the aligned playback (`export397_aligned`) and its row/header text. Engines, devices,
  files and logs stay the app's.
- `export_done.rs` — `src/core/ExportDone.h`: the two LYNX extras and the chime hook.
- `export_silence.rs` — `src/core/ExportSilence.h`: why an export came out silent.
- `project_key.rs` — `src/core/ProjectKey.h` plus FL's reference scale table and LYNX's scale list from
  `src/core/NoteTools.cpp`: `get` / `set` over `Song::scale_highlight`, clip scales, intervals, `is_minor`,
  `loop_shift`, `retune_clip` / `retune_followers`, `lynx_scale`, `contains`, names and `common_first`.
- `render_stream.rs` — `src/engine/RenderStream.h` with `src/core/Dither.h`, `src/core/SoftClip.h` and
  `src/core/TailSilence.h`: the overs clamp, the legacy tanh soft clip (reference only), peak, dither, PDC trim,
  writer / capture, the held-back blocks and `set_total`, and the half-second silence that ends the tail. JUCE's
  `AudioFormatWriter` is the `Writer` trait.

## Tests

`cargo test -p lynx-engine-h` → 49 passing before this batch; the new `slots_for_0131` and `to_release_0127` tests are
derived from `ProjectDowngrade.cpp`'s step comments. The full crate test run is blocked in the workspace by compile
errors in the `lynx-app` dev-dependency (`crates/lynx-app/src/project_file.rs`), not by this crate; the downgrade
module's tests pass in a scratch crate against `lynx-core`. They come from the matching C++ tests:
`tests/Issues190ngTests.inc` (export name wildcards, the template kept with the choices),
`tests/Export190kaTests.inc` (formats, settings round trip, size estimate and FL mask, AAC rates, decimation),
`tests/ExportSections190apTests.inc` (markers cut the song, each section renders as a selection, file names and
counts), `tests/ProjectKey184aTests.inc` (get/set, scales), `tests/Rea139Tests.inc` (MIDI export notes follow the
Playlist), `tests/Rea167lTests.inc` (WAV extras byte for byte against FL's render, song markers, appending to a
file), `tests/StemSplitTests.inc` (overlap-add rebuilds the signal, cancel stops at the segment, the clips land on
aligned new tracks, the thread count leaves cores for audio) and `tests/Stems190jrTests.inc` (passes and downloads,
the options text, six outputs and the placement options). `export_done`, `export_silence`, `render_stream`, `session_pack` and the `exporter` / `ProjectDowngrade` slices (there
is no matching .inc for those) have small direct tests (the exporter's: format writability, target replacement and
its message, OGG quality index, plugin hosting, option clamping, and the stem run's batching, one-pass targets, mix
probe, separate fallback, cancellation and standalone jobs against a fake host), and `export_checks`'s measures,
file names, switches, 397 window / cases / depth rule / result, render-again songs and condition; the downgrade tests run on generated project documents and the
package tests pack and unpack a real ZIP. The ZIP layout test checks the entry names and order against the C++
  writer: media stored first, then project.lynx and manifest.json; `lynx-formats`' writer stores every entry, while the
  C++ writer deflates the two JSON entries (compression level 9) - the only difference. A fixture ZIP with JUCE's
  layout (media stored, both JSON entries deflated) pins the names, order and methods, and our reader extracts the
  deflated project from it.

## Boundaries

- `planStemTap` (one-pass stem tap planning) needs the rack renderer's PDC plan, audible set, closure of the routing
  and `RackRenderer` (for its test); not here. `StemMixer` itself is ported.
- `stem_tracks` counts the inserts fed by channels, Patcher output tracks, Fruity sends and mixer routes. The `Song`
  model cannot express a hosted plugin's extra output routes (`PluginRef` has no outputs) or FPC pad outputs (no FPC
  kit reader), so they are not counted. `PatcherDoc::output_tracks` is counted.
- `includes_current_stem` / `current_stem_song`: the Mixer's "Current track" is not in the `Song` model.
- `Exporter`, `FlStudioExport`, `Export397Test`, `ExportParityTest`, `RenderAgainTest` render through the full
  `AudioEngine` and plugin hosting: not here.
- `ProjectDowngrade`'s `for_release` works on the JSON document. Track versions are cut to the active one directly
  in the document; the automation curves only the dropped versions' lanes used are removed too, with their clips and
  lanes renumbered (the C++ does that through `Song::remove_automation`; this port mirrors it on the document, since
  the project document codec lives in `lynx-app`).
- `SessionPack`'s stand-ins (rendering them through `PluginHost`) are not here; the manifest and the ZIP are
  (`lynx-formats`' ZIP reader/writer).
- `Exporter`'s `ExportJob`, `LiveExportHold`, the stem passes and the real-time bounce need the full `AudioEngine`.
- `RenderStream` takes channel slices; the JUCE audio buffer is the caller's.

## Remaining work

- `Exporter` / `FlStudioExport` / `Export397Test` / `ExportParityTest` / `RenderAgainTest`, `planStemTap` / `StemMixer`.
- `Exporter`'s live render job wiring and the `src/ui` export / project dialogs.
