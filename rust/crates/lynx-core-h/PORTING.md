# lynx-core-h port notes

The MIDI / controller slice of `src/core` that had no home in `lynx-core`, `lynx-midi` or
`lynx-platform`.

## Ported here

| C++ source | Rust module | Notes |
|---|---|---|
| `core/MidiOutView.h` | `src/midi_out_view.rs` | whole file (pure layout / look / readout) |
| `core/ControllerSession.{h,cpp}` | `src/controller_session.rs` | whole file: `Surface`, `Shared`, `Claims`, `Session`, `Hub`, display text helpers |
| `core/MidiTools.{h,cpp}` | `src/midi_tools.rs` | whole file: every transformation, the pattern helpers |
| `core/NoteTools.{h,cpp}` (part) | `src/note_tools.rs` | only what `MidiTools` uses: `scales`, `inScale`, `snapToScale`, `stepOnScale` |
| `core/MidiDrop.h` | `src/midi_drop.rs` | whole file; `MidiImport` groups come from `lynx-midi`, `TrackOnly` from `lynx-core` (`song::trackclips::trackonly`) |
| `core/ClipLauncher.{h,cpp}` (model subset) | `src/clip_launcher.rs` | pure grid model used by MidiDrop: `MAX_*`, `ensure_grid`, `clear_clip`, `clip_at`, `set_clip`; full launcher is in `lynx-engine` |
| `core/DetailChain.h` (pure subset) | `src/detail_chain.rs` | `Chain`, `channels_of_clip`, `insert_of_channel`, `for_track`; full version is in `lynx-ui-l` |
| `core/RemotePlugins.{h,cpp}` | `src/remote_plugins.rs` | whole file, against the Online Sessions boundary in `src/online.rs` |
| `core/LiveScales.h` (data + mapping) | `src/live_scales.rs` | `scales`, `indexOfName`, `keyFor`/`indexFor`; FL's reference table vendored in `src/note_tools.rs` (`FL_REFERENCE_SCALES`, verbatim from `lynx-engine-h`'s `project_key` — python extraction diff: 37/37 rows identical; the Song store `get`/`set`/retune stays there) |
| `writeLiveScale` / `liveScaleOf` (`core/AlsExport.cpp`, `core/AlsImport.cpp`) | `src/als_scale.rs` | pure XML-snippet pair: `ScaleInformation` + `InKey`/`IsInKey` write (Live 12 index form, Live 11 RootNote+name form) and parse |

## The Online Sessions boundary (`src/online.rs`)

`RemotePlugins` is part of Online Sessions, whose stack (`LiveSession`, `StandIns`,
`SessionParts`) is not in `lynx-core` yet. `online.rs` fixes the boundary it needs: the wire
model (`Kind`, `Key` with `toWire`/`fromWire`, `Patch`), the `LiveSession` trait (part
ownership, unplayable parts), the `StandIns` trait (plugin refs of a channel/insert) and the
`SessionParts` trait (media parts). `SongLiveSession`/`SongStandIns` are real implementations
over `Song` for the parts `lynx-core` models (ownership from session tags and reserved
ranges); the tests supply fakes for the rest. When the stack lands in `lynx-core`, these
traits are replaced by the real types.

## Remaining work (blocked outside this crate)

* The full .als document round trip of the project key (the second half of
  `mt190o_live_scales_and_the_project_key_in_als`). The snippet pair is ported in
  `src/als_scale.rs` and round-trip tested; the one-line formats change still needed:
  in `lynx-formats`' ALS writer, splice `als_scale::write_live_scale` into the LiveSet
  (`InKey`) and MidiClip (`IsInKey`) elements it builds — carrying the key root and FL scale
  index on its `SongInfo` model next to `key_root`/`key_minor` — and read it back with
  `als_scale::live_scale_of` in the importer.
* The rest of `NoteTools` (levels, strum/arpeggiate/flip/randomise, limit, selection
  helpers): not used by this crate. Evidence (grep, this batch): C++
  `MidiTools.cpp:168` is the only `notetools::` call in `MidiTools.{h,cpp}`/`MidiDrop.h`
  (`stepOnScale`; the `MidiTools.h:73` hit is a comment), and Rust `midi_tools.rs:249` is the
  only `note_tools::` call in this crate. The Piano Roll part is ported in
  `lynx-ui-c/src/note_tools.rs`.

## Skipped: already ported elsewhere

Checked before writing; these are duplicates and were left alone.

| C++ source | Already in |
|---|---|
| `ControllerProfile.{h,cpp}`, `ControllerProfilesData.h` | `lynx-core/src/controllerprofile.rs` |
| `MidiControls.{h,cpp}` | `lynx-core/src/midicontrols.rs` |
| `MidiGenerate.{h,cpp}`, `MidiGenerateOptions.h` | `lynx-core/src/midigen.rs` |
| `MidiOut.{h,cpp}` | `lynx-core/src/midiout.rs` |
| `MidiImport.{h,cpp}` | `lynx-midi/src/midi_import.rs` |
| `MidiSync.{h,cpp}` | `lynx-platform/src/midi_sync.rs` |
| `RemoteMap.{h,cpp}` | `lynx-pluginmodel/src/remotemap.rs` |
| `MidiPreview.h` | `lynx-ui-e/src/midi_preview.rs` |
| `core/ClipLauncher.{h,cpp}` (full player) | `lynx-engine/src/clip_launcher.rs` |
| `core/DetailChain.h` (full) | `lynx-ui-l/src/detail_chain.rs` |
| `core/ProjectKey.h` + FL reference scales | `lynx-engine-h/src/project_key.rs` |

## Tests

Ported from the matching `tests/*Tests.inc`:

| Rust test file | C++ test file |
|---|---|
| `tests/controller_session.rs` | `tests/Controller190awTests.inc` (all 8 tests) |
| `tests/midi_tools_190o.rs` | `tests/MidiTools190oTests.inc` (Ornament, replaceNotes, LiveScales/project-key mapping) |
| `tests/midi_tools_190s.rs` | `tests/MidiTools190sTests.inc` (both) |
| `tests/midi_tools_190aa.rs` | `tests/MidiTools190aaTests.inc` (all 5 tests, incl. the random-range checks) |
| `tests/midi_tools_190aa2.rs` | `tests/MidiTools190aa2Tests.inc` (all 4 tests) |
| `tests/midi_drop.rs` | `tests/Workflow190iuTests.inc` (both MidiDrop tests) |
| `tests/remote_plugins.rs` | `tests/Remote190aiTests.inc` (the pure parts; fake `LiveSession`/`StandIns`/`SessionParts` from `src/online.rs`) |
| `tests/live_scales_als.rs` | `tests/MidiTools190oTests.inc` (`mt190o_live_scales_and_the_project_key_in_als`, .als half at snippet level: model → XML → model, Live 12 set/clip + Live 11 forms) |

Not ported from those files:

* the full .als document export/import of `mt190o_live_scales_and_the_project_key_in_als`
  (see "Remaining work" above; the LiveScales list, the `keyFor`/`indexFor` round trip and
  the `ScaleInformation`/`InKey` snippet round trip are ported).
* the Span / Strum / Recombine / Arpeggiate / Connect / Chop / Quantize checks of
  `MidiTools190oTests.inc`: the same tools with Live's exact notes are ported from
  `MidiTools190aaTests.inc`.

`cargo test -p lynx-core-h -p lynx-engine-j`: both green (42 tests in this crate:
4 unit tests, 8 controller, 3 + 2 + 5 + 4 MIDI-tool, 3 MidiDrop, 10 RemotePlugins,
3 LiveScales/.als snippet tests).
