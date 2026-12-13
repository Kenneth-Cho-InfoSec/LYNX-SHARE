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

## Dependencies

`lynx-core`, `lynx-core-d` (the FPC kit reader) and `lynx-midi` (the project key and FL reference scales).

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
- `QaFix190kqTests.inc` → the silent-export case moved to the canonical `lynx-engine-h` port
- `UiFl115Tests.inc`, `GranDrop165Tests.inc` → `project_contents::tests`
- `ExportSections190apTests.inc` (sections) → `export_render::tests`
- `ExportBundle184aTests.inc` → `export_bundle::tests`

`cargo test -p lynx-core-f`: 36 passed, 0 failed.

## Remaining work

- The stand-in projection itself stays in the engine; this crate only takes its presence as a boundary input.
