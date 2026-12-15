# lynx-ui-o porting notes

This crate owns the project, file, export and save windows of `src/ui`:

| C++ | lines (with header) | here |
| --- | --- | --- |
| `ProjectLoading.cpp` / `.h` | 431 | `project_loading`, `load_trace` |
| `ProjectPickerView.cpp` / `.h` | 1034 | `project_picker` |
| `FileChoosers.h` | 230 | `file_chooser` |
| `ExportDialog.cpp` / `.h` | 3333 | `export_naming`, `export_dialog` |
| `FlmExportDialog.cpp` / `.h` | 178 | `flm_export` (the loss text) |
| `AlsExportDialog.cpp` / `.h` | 502 | `als_export` (the FLAC depth choice) |
| `FlStudioExportDialog.cpp` / `.h` | 308 | `fl_studio_export` (the plan line) |
| `DawProjectExport.cpp` / `.h` | 304 | `daw_project_export` (the record key, the report text) |
| `OtherAppsExport.cpp` / `.h` | 798 | `other_apps_export` (the bundle report text) |
| `SaveProjectDialog.cpp` / `.h` | 474 | `save_project`, `project_names` |
| `NewProjectDialog.cpp` / `.h` | 772 | `new_project` |
| `MissingFiles.cpp` / `.h` | 475 | `missing_files` |
| `MissingFilesDialog.cpp` / `.h` | 884 | `missing_files_dialog` |
| `SaveExtras.h` | 45 | `save_extras` |

`Render*` has no file in `src/ui`. The JUCE component, its widgets, the child process of the file dialog, the worker
threads, the plugin host and the engine calls stay with the host; the final `juce::Graphics` calls go through
`render::RenderHost`.

`cargo test -p lynx-ui-o` is green (89 tests).

## Ported

### Opening a project (`ProjectLoading.cpp`)
- `project_loading`: the importer chosen for a project file's extension (FL Studio Mobile / BandLab / tracker modules
  need no plugin scan, LMMS, Live, DAWproject, else FLP); the progress panel's box (480 px wide at most, 32 px in from
  the sides, 104 / 158 px tall) and bar (clamped, only forward); the slow-plugin wait (8 s) and its two status lines;
  the `load.log` text (the last 40000 bytes kept past 60000, the timestamp, the trace table and the memory line).
- `load_trace` from `core/LoadTrace.h`: phase timing (`begin` / `end` / `add` / `Scope`), the forward-only progress bar
  with its translated item template, the report lines and the slowest-first table, `pathRoot` and the once-per-root
  `RootProbe`.

### Slow plugin modules (`core/ModuleWarmup.cpp`)
- `module_warmup`: which modules start ahead (VST3 Waves shells, also in a bundle folder), their display name, and the
  `Registry` that starts each once per session: ready stays ready, a failure is retried on a later open, a wait reports
  the longest-starting module and its seconds, "Continue without it" skips the warming ones for this open (a skipped
  module that finishes turns ready on the next open), and the registry may be dropped while its loader thread still
  runs. `wait_template` gives the panel's "Starting {0}..." / slow-to-start line, with `Registry::SLOW_SECONDS` (8 s).

### Project picker (`ProjectPickerView.cpp`)
- `project_picker`: FL's row packing (`core/PickerView.h`: tiles at their picture's size + 2, 8 px gaps, rows spread
  over the half, capped at 32 px in a single row, generators pushed right, rows stacked with at most 16 px and the
  block centred), the tab strip's row and the three tab rectangles / hit test, name matching and the search jump,
  the tiles a project makes (pattern tiles with their bar count and channels, the add tile, sample / generator
  channel tiles with their widths from the sound's length or the picture, the sampler-first order), waveform peaks
  (one per column, 64 samples at most), the shown-tab packing, tile hit test and Up / Down stepping.

### File choosers (`FileChoosers.h`)
- `file_chooser`: the forced `LYNX_FILE_DIALOG=builtin|native`, the Linux-only "a quick empty answer means the dialog
  never showed" fallback (Windows and macOS always keep their dialogs), the native program choice (kdialog in a KDE
  session or without zenity), the PATH search without `which`, the upper-case filter patterns, the save dialog's
  `canSelectFiles`, and the quick-fail watch decision.

### Export (`ExportDialog.cpp`)
- `export_naming` is in `lynx-core-f` (`export_naming`, `export_options::stem_file_name`): this crate uses it instead of
  keeping its own copy.
- `export_dialog`: the offered formats (AAC only with an encoder), their names, and their clamp (`with_offered_formats`),
  the bit depth box index and the `$bitdepth` text, the nearest tail length, the naming context as data (`NamingInputs` →
  `export_naming::Context`, `$take` looked up in the export folder), the resolved file name, the export folder choice,
  when Export writes without the file dialog, the folders a name with `/` makes under the export folder, the video's
  origin, the window's control rules (`PanelState` → `PanelControls`: depth / bitrate boxes, stems, sections, loops,
  range, dither, normalize, "also export" toggles, WAV-only marker options), preset state management (`PresetState`,
  `PresetControls`: apply, modified detection, save, update, rename preserving current choices, delete), `fitted_options`,
  `clip_render_options`, `export_audio_now_options`, `same_as_last_target`, the "Also save" ticks' layout
  (`also_layout`: the caption beside them or on its own line, one row or two), the window's height (`mix_height`,
  `columns_height`, `wanted_height`) and the progress / done texts (`export_thread_title`, `stems_window_title`,
  `stems_done_title`, `files_done_text`, `peak_text`, `done_box_text`, `done_hint_text`).
- `export_dialog`'s render-file helpers from the same file: `render_folder` (`Music/LYNX/Renders`),
  `unique_wav` (`uniqueWav`: the legal name at the next free `.wav`), `live_render_file` (the next free WAV beside
  the freeze folder), `track_export_file` ("Export all playlist tracks": a name already claimed by this export
  goes to `"<name> (2)"`, `" (3)"`...), and `consolidation_refusal` (`explain`: FL's dialog text for an empty
  track, no selection, or tempo events; silent otherwise). Folder creation stays with the host.

### Other export windows
- `flm_export` from `FlmExportDialog.cpp`: `flm_export_loss_text`, the list after an FL Studio Mobile copy (the sound
  group, the left-out group, each line trimmed, the nothing-lost line).
- `als_export` from `AlsExportDialog.cpp`: `flac_bits`, the smallest exact 16 / 24-bit FLAC grid for a sample another app
  cannot read (full scale +1 is refused; -1 is kept).
- `fl_studio_export` from `FlStudioExportDialog.cpp`: `plan_text`, the line under the options (what is rendered or
  substituted, then what the report lists), and `export_extension` (.flp / .zip).
- `daw_project_export` from `DawProjectExport.cpp`: `record_key` (an instrument's plugin record and an effect's never
  collide) and `report_text` (the file saved, everything over or at most 30 notes and the count of the rest).
- `other_apps_export` from `OtherAppsExport.cpp`: `bundle_report_text` (the files not written first, then the written
  ones), `bundle_steps` (the progress bar's steps) and `bundle_contents_text` (what the bundle holds).
- The pure helpers left in these windows: `file_names` (JUCE's `createLegalFileName`, `hasFileExtension`,
  `withFileExtension`, `getFileNameWithoutExtension`, `getFileExtension`), the MIDI events' values (`midi_velocity`,
  `midi_channel`, `midi_note_off`, `midi_tempo_microseconds`, `midi_track_name`), a track export's name and file name,
  the contents card's height, DAWproject's embed limit, embedded sample name, sample format check and target
  extension, the FL Studio and Live report bodies, the Live set's project folder, samples folder,
  `.als`, WAV target and plain copy target, its FLAC integer samples, and FL Studio Mobile's file name, extension and
  missing-samples line.

### A new project (`NewProjectDialog.cpp`)
- `new_project`: the window's remembered settings (`new-project.txt`: show, folder as a settings path, author, folder
  switch, default template, start-up project) and their exact text; the templates folder (a chosen absolute folder, else
  `<Documents>/LYNX/Templates`) and what to write for it; the template list (FL's Default row, the built-in templates
  with the first four descriptions, the two sample rows, or the user's `.lynx` files sorted naturally), each row's
  template choice, the available choices and the choice name / file; the window's fields as data (the setup they make,
  the filled-in name that follows the folder until typed, the path note under it) and the row the list picks first.
  The window, its widgets and painting stay with the host.

### Saving a project (`SaveProjectDialog.cpp`)
- `project_names` from `core/Templates.cpp`: `legalProjectName` (with Windows' device names),
  `newProjectPath`, `projectFolderSavePath`, `freeProjectName`.
- `save_project`: `defaultProjectsFolder` (via `lynx-platform`'s `documents_folder`), `saveOpensWindow`, the window's
  fields as `SaveProjectState` (folder fallback and absolute check, the name that follows the location until typed,
  the location line, the greyed boxes), the commit decision (file where the folder goes → refuse; file exists →
  replace?; project folder not empty → use it?; else go) and the `SaveProjectRequest` the buttons produce.

### Missing files (`MissingFiles.cpp`)
- `missing_files`: `listsFailure` (one plugin listed once), the path key (separators unified, case folded), the last
  path component, one entry per path with its users, the relocation score (trailing folders in common), picking the
  best candidate by name, the streaming folder search (visited set, entry bound, cancel, match told as found), the
  search's re-placement, the relocation map and its key lookup, and the remembered folder list (parse / text / most
  recent first).
- The walk over a song (`findMissingSamples`, `applyRelocations`): every user sample of channels, zones, stand-ins,
  frozen stems, the Video Player's video (read and written through `lynx-engine-i`'s `video_player`), mixer stand-ins
  and effect slots (parallel branches and Patcher graphs at any depth), and video-track clips; each file is checked
  once; relinking is case- and separator-insensitive.
- `save_extras` from `SaveExtras.h`: the three process flags ("Always collect and save", "Export to the File name's
  folder without asking", "Save as uses the Save as window").
- `missing_files_dialog` from `ui/MissingFilesDialog.cpp` / `.h`: the window's panel state as data — the three
  pages (initial page, snapshot page index), the translated "Used by" names (`user_name_with`: the ": effect"
  suffix, "Audio clip: ", "Master", "Insert {0}" with only digits after it), still-missing / found counts, the
  summary lines (with the FL-Studio wording only for an FL project) and header height, the tab labels, the
  refresh and search status lines, what `refresh()` shows and enables (`PanelControls`, Apply / Close texts),
  skip toggling the selected rows, a hand-picked file placing its siblings, the remembered search folders the
  window searches on open (project + remembered + Browser `browser-folders.txt`, deduplicated, existing folders
  only) and the streaming search handover (`SearchHits`, `placed_by_search`, `take_matches`), plus
  `snapshot_info` (the snapshot project's exact data). Rows past the end of a page show nothing (issue #165;
  `missing_files::list_row_entry`, added with this slice). The window, widgets, painting, choosers, settings
  files and search thread stay with the host.

## UTF-8 audit
Every byte slice in the crate is either at an ASCII delimiter or guarded:
`project_names::project_folder_save_path` checks `is_char_boundary` before comparing the extension (the reported
panic; regression test `non_ascii_project_paths_do_not_panic`), `project_loading::append_load_log` moves a cut inside
a character to the next boundary, `missing_files` iterates characters for its path keys and trims separators by
`str` methods, and `load_trace::path_root` only slices just after an ASCII separator (or at a char boundary from a
`find` of an ASCII separator). `project_picker` and `file_chooser` do no string slicing. Non-ASCII regression tests:
`project_names`, `missing_files::non_ascii_paths`, `load_trace`'s path roots and `project_loading`'s log text.

## Reused, not duplicated
From `lynx-core-f`: `export_naming`, `export_options` (the `Format` / `Stems` types, `extension`, `format_name`,
`stem_file_name`), and the already-ported `export_bundle` (the bundle plan, README and its `QuickRender` boundary),
`project_safety` (autosave, backups, versions, recovery), `project_contents`, `export_silence`.
From `lynx-engine-i`: `video_player` (the Video Player state's read / write).
From `lynx-engine` (not a dependency here): `render_ahead` (the render queue).
From `lynx-engine-h`: `project_key` (the key text a naming context takes as data).
From `lynx-platform`: `paths::documents_folder` (the default projects folder), `start_page` (the recent-projects list),
plus `file_types`, `picker_look`, `export_catalog`, `export_processor`, `plugin_catalog`, `plugin_host`,
`window_places`, `i18n`. No crate under `lynx-ui-b..n` ports any of these files. Other C++ files of these areas
ported elsewhere: `engine/ProjectFile.*` in `lynx-app`, `engine/ProjectPackage.*` in `lynx-engine-d`,
`core/FileMarkers.h` in `lynx-ui-i`, `engine/RemoteFileSecurity.h` in `lynx-engine-d`.

## Tests from tests/*Tests.inc
- `tests/LoadTraceTests112.inc`: the three `loadtrace` tests (progress through stages, phase accumulation and report,
  path roots and the one-probe-per-root). The fourth test also imports an FLP, which belongs to another crate.
- `tests/LoadTests121.inc`: the four `modulewarm` tests (which modules start ahead and their display name, the registry
  starting each once and retrying a failure on a later open, the wait's seconds / slow line and skipping, and a
  registry dropped while its thread still loads).
- `tests/Q1b190rxTests.inc`: the file-dialog test's pure decisions (the platform gate, forced values, program choice,
  PATH search, upper-case filters, save flags, quick-fail watch). Its source-text checks are for the C++ tree.
- `tests/DialogsTests84.inc`: `legalProjectName`, `newProjectPath`, `freeProjectName`, `projectFolderSavePath`;
  `TemplateChoice` / `StartupProject` round trips (also in `lynx-core-f`'s `templates`). `new_project`'s remembered
  settings, template rows, available choices, names / files and natural order come from `NewProjectDialog.cpp`'s own
  edge cases (no matching `*Tests.inc` test).
- `tests/Issue159Tests.inc`: the streaming missing-file search, the re-placement from its hits and the cancel.
- `tests/Q1c190rzTests.inc`: `listsFailure` lists a plugin once.
- `tests/Q1a190rwTests.inc`: the missing-file half (the walk finds the Video Player's video and the video clip, and
  relinks all three without touching the player's other state).
- `src/Q6Check190sa.inc`: the FLAC depth choice (`flac_bits`: 16-bit audio at 16, 24-bit at 24, a decoder's floats and an
  over refused). `flm_export`'s loss text, `fl_studio_export`'s plan line, `daw_project_export`'s key / report and
  `other_apps_export`'s report, steps and contents text come from their C++ functions' cases (no matching
  `*Tests.inc` test).
- `MissingFilesDialog.cpp`'s own cases (issue #165's `missingFilesSelfTest` rows past the end, issue #159's
  streaming search status): `missing_files_dialog` tests.
- `ExportDialog.cpp`'s `uniqueWav` / `liveRenderFile` / `explain` and the taken-file loop of
  `exportAllPlaylistTracks` (no matching `*Tests.inc` test): `export_dialog` tests.

## Remaining
Still with the host: the JUCE windows and their widgets, the painting, the plugin scan / module start / rack build
threads of the load panel, the file chooser child process and the built-in chooser, the export job / encoder / stems
threads, the export presets and settings files, the sample loading and plugin pictures of the picker, the save
window's information panel and actual project writing, and the Missing files window itself (its panel state is in
`missing_files_dialog`; the search thread, choosers and settings files stay with the host). `ExportDialog`'s project key text comes from
`lynx-engine-h`'s `project_key` (passed in as data); `ProjectPickerView`'s pattern colour comes from
`PlaylistComponent::patternColour` (another crate). `ExportBundle` is not ported here because `lynx-core-f` already
has it in full.
