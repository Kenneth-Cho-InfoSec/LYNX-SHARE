# lynx-ui-k porting notes

This crate owns the `/home/kenneth/LYNX-SHARE/src/ui` `Wave*`, `Sample*`, `Edison*` and `Audio*` files, plus the
spectrogram / editor helpers they use (`src/core/{Spectrogram,EdisonView,EdisonFx,EdisonScript,SampleProps,AudioCheck}`).
Most of that is JUCE painting and window management; this crate ports the non-drawing decisions, and the JUCE
component and the final `juce::Graphics` calls stay with the host.

Tests live in each module; run with `cargo test -p lynx-ui-k`.

Checked for duplicates first: none of these sources is ported in `lynx-platform` or `lynx-ui-b..j`. The audio-editor
model is `lynx_engine::audio_edit` (already ported), reused here by adding `lynx-engine` as a dependency;
`lynx_engine::audio_edit_tools` and `lynx_engine::audio_to_midi` cover `AudioEditorTools.cpp` / `AudioToMidi.cpp`.

## Ported

### Spectrogram (`src/core/Spectrogram.cpp`) — `spectrogram.rs`
- `compute`: columns × Hann-windowed FFT bins of the mono mix over a frame range, dB relative to the loudest cell,
  `range_db` below it is 0; the FFT is the C++ one. `colour_of`: FL's heat scale (black → purple → crimson → orange
  → yellow).

### Sample properties (`src/core/SampleProps.cpp`) — `sample_props.rs`
- tempo ↔ length (`beats_of`, `tempo_of`), the typed tempo clamp, quick estimation, the Limit menu, Round pitch,
  pitch autodetect, the form (`Form`, `form_of`), accepted rate / tempo, the 16-bit change, the channel change,
  Accept and FL's note names. Tests from `tests/Gaps190kfNativesTests.inc` (the tempo link, quick estimation,
  limit / round / pitch, Accept, 16-bit and channels). The WAV chunks those properties travel in are already in
  `lynx-engine`'s `audio_edit`.

### Sampler range keyboard (`src/ui/SampleProperties.cpp`) — `range_keyboard.rs`
- the 128 keys as 75 white ones of `1001 / 75` px, FL's black-key mask and rectangles, the key under a point (black
  first, then the white column, held to 0…127), the scroll that centres a key, and the press / drag / release laws
  (`RangeKeyboard`: a click sets the middle note, a drag the low…high range). Painting and the JUCE component stay
  with the host. No matching `tests/*Tests.inc` case, so the tests follow the C++ branches.

### Edison's view laws (`src/core/EdisonView.cpp`) — `edison_view.rs`
- the dual view's layer strengths, the time grid (seconds / beats bases, the drawn step, the line classes), snap to
  grid and to pitch period, grid-slicing on a document, the Scrub speed and its text, the region note names and
  detect-pitch-regions. Tests from `tests/Natives190kjEdisonTests.inc` (the ones that do not need Newtone's pitch
  analysis: the note-name / segment part of `pitch_regions` is ported).

### Edison as an effect (`src/core/EdisonFx.cpp`) — `edison_fx.rs`
- the parameters and their names / defaults, the mode helpers, the "open and record" preset, the maximum recording
  time, the parameter texts, the record-mode `Gate` state machine, `with_take` (append / replace, jumps as "Song
  jump" markers), and FL's saved state (`FlState`, `parse_fl_state`, `to_params`). Tests from
  `tests/Edison190cdTests.inc` for the parameters, the four gate modes, the take and the saved state.

### Edison's scripts (`src/core/EdisonScript.cpp`, `src/core/ScriptDialog.cpp`) — `edison_script.rs`
- the form types (`ControlType`, `Control`, `Form`, the typed answers), the per-script form memory
  (`remember` / `restore`), the script text normalisation (line ends, BOM, adjacent string literals joined) and the
  host API a script sees over a document: `ScriptSamples` with length, channels, rate, get / set sample, clipboard and
  file loads, `NormalizeFormat`, `ConvertToMono`, the selection, regions (get / set / add / delete) and the `op`
  operations (amp, norm, silence, sine, noise, center, reverse, polarity, swap, insert-silence, delete, trim) and
  paste modes. Tests port the script assertions that can run without Python (string joining, form memory, length /
  marker clamping, ops, paste and format conversion, regions).

### Audio clipboard (`src/ui/AudioClipboard.cpp`) — `audio_clipboard.rs`
- the shared clipboard audio, its float WAV (`wav`, `has_audio`), the "Clipboard files" folder and the unique-name
  save (`free_name`, `save`) into it.

### Audio check (`src/core/AudioCheck.cpp`) — `audio_check.rs`
- the verdict (no device / never reached / reached but not heard / works) and the alternative devices (current
  driver's other devices first, then the other drivers in the system's order, best first, at most four).

### Waveform analysis (`src/core/WaveAnalysis.cpp`) — `wave_analysis.rs`
- the multi-resolution `Summary` (per-channel min/max/RMS and three-band RMS), `query` (level choice, interpolation
  when zoomed past one column), `analyse` (the Linkwitz-Riley-style crossovers, the peak and scale, the mip levels,
  cancellation), the disk-cache format (`serialise` / `deserialise` with its validation), the band mix and the
  spectral colour. Tests from `tests/WaveAnalysisTests.inc`.

### Waveform display (`src/ui/WaveformView.cpp`) — `waveform_view.rs`
- the cache's state machine (`WaveformCacheState`: ready / pending / failed, forget while pending), the display
  geometry (`DisplayState`: view clamping, display / region x, file fraction under the mouse, handle hit test and
  position, handle drag values, locator area and move, wheel and pinch zoom around the mouse), `normalising_gain`,
  the per-pixel clean envelope (`clean_columns`) and sample-level columns (`sample_columns`), the spectrogram key,
  its analysed frame range and the row → bin mapping, and a point's colour.
- the painted paths and pixels: the clean and sample outline runs (`clean_runs` / `sample_runs`, closed per stretch
  of valid columns, with FL's silence line and its half-pixel hairline), the repaint grid snapped to the body's
  physical pixels (`visible_grid`), and the one-pixel waveform buffer (`waveform_pixels`: peak hull, RMS body,
  anti-aliased edge, level shading and spectral / classic colours).

### Audio editor spectrogram painting (`src/ui/AudioEditor.cpp`) — `audio_editor_spectrum.rs`
- the pure parts of `drawSpectrum` / `paintSpectrum`: the image size, the file range in view (through the beat axis too), the image and warped-image cache keys, the row → frequency-bin mapping (linear / logarithmic, with the bins between rows summarised), a row's value, and the column redistribution along the beats. Making and drawing the image stays with the host. No matching `tests/*Tests.inc` case, so the tests follow the C++ branches.

### Audio editor mouse hint (`src/ui/AudioEditor.cpp`) — `audio_editor_hints.rs`
- `waveHintAt` / `waveHintForSnapshot`: the time under the pointer (`mm:ss:mmm`, minutes only when there are some) and the level in the channel's lane (dB and 0…1), or no hint for empty audio, a point outside the wave area, a spectrum-only view or a bad rate. The JUCE tooltip stays with the host. No matching `tests/*Tests.inc` case, so the tests follow the C++ branches.

### Audio editor warp lane painting (`src/ui/AudioEditor.cpp`) — `audio_editor_warp_lane.rs`
- `paintWarpLane`'s decisions: the attack ticks inside the lane, the pseudo marker at the hovered attack while not dragging, and each flag's shown file time, x, selected / first fill and bar.beat label in file time, while stretching / sliding, and in the beat-time view (with the 40 px left / 2 px right margin). The JUCE drawing stays with the host. No matching `tests/*Tests.inc` case for the lane layout, so the tests follow the C++ branches.

### Audio editor envelopes, overlays and info (`src/ui/AudioEditor.cpp`) — `audio_editor_overlays.rs`
- the envelope modes and their menu (`EnvMode`, `env_mode_name`, `env_mode_menu`, `current_envelope`), the envelope
  ↔ wave-area mapping (`env_y`, `env_value`, `env_x`, `env_position`), the point / tension-handle hit tests, the
  bend and point-drag laws with their readouts (`bend_tension`, `drag_point`, `env_readout`), the painted lanes,
  sampled curve and handles (`envelope_lanes`, `envelope_curve`, `envelope_handles`), the overlay line order
  (`overlay_lines`: markers, loop, selection or cursor, playing / launched head), the record badge, the info line's
  parts and join (`info_parts`, `info_text`), and the strip's bit depth and tempo (`strip_bits`, `strip_tempo`,
  `strip_tempo_text`). The JUCE drawing stays with the host. No matching `tests/*Tests.inc` case for these layout
  decisions, so the tests follow the C++ branches.

### Audio editor painting geometry (`src/ui/AudioEditor.cpp`) — `audio_editor_paint.rs`
- the pure layout the painter draws: `lane_bounds`, FL's time-grid lines (`fl_grid_lines`, capped at 4096), the
  beat-time grid (`beat_grid_lines` with its bar flag), the beat ruler's step / tick / ticks / labels (`beat_ruler`),
  the time ruler's ticks and label hook (`time_ruler`, `time_ruler_text`), the overview's view window and wave
  (`overview_window`, `overview_columns`, `overview_line`) and the level-strip labels with their heights
  (`level_labels`). The JUCE drawing calls stay with the host. No matching `tests/*Tests.inc` case for this layout,
  so the tests follow the C++ branches.

### Audio editor clip lane (`src/ui/AudioEditor.cpp`) — `audio_editor_brace.rs`
- the content tick ↔ file frame / view x mapping through the warp axis, the warped length or the song tempo
  (`BraceScale`: `frame_of_tick`, `tick_to_x`, `x_to_tick`, `grid_ticks`), and the painting geometry: the loop
  brace box, its chevrons, the Start / End marker triangles and the played-span / marker lines (`brace_box`,
  `brace_chevrons`, `brace_markers`, `brace_lines`). The brace's marks and hit test are in `clip_brace`; JUCE
  drawing stays with the host. No matching `tests/*Tests.inc` case, so the tests follow the C++ branches.

### Audio editor markers and regions (`src/ui/AudioEditor.cpp`) — `audio_editor_markers.rs`
- the marker menu's item set, adding a marker at the cursor / selection, the numbered region name, the loop from
  the selection, "Turn into marker", Delete, `clone_region` (the span, the cleared trigger note, a marker cloned as
  a region; its name comes from the caller's FL `copyname`), FL's trigger-note caption, `set_trigger_note`, the
  "Assign all regions" walk (`next_region`, `next_assign_index`) and the "Rename all" prompts
  (`rename_all_prompt`, `rename_all_record`). The dialogs and menus stay with the host. No matching
  `tests/*Tests.inc` case for these walk / menu decisions, so the tests follow the C++ branches.

### Audio editor warp lane (`src/ui/AudioEditor.cpp`) — `audio_editor_warp.rs`
- the command decisions around the engine's warp modules: `warp_segment` (the tempo box's segment),
  `insert_points` (attacks in the selection, else its edges), `quantize_span`, `warp_bars` (`loopBars`), the
  marker drags in file time and in the beat-time view (`stretch_drag_beat`, `slide_drag_seconds`,
  `stretch_drag_beat_in_beats`, `slide_drag_seconds_in_beats`: sixteenth / attack snapping within 6 px, Alt free,
  held between neighbours), the Auto-warp and "Warp from here" analysis options (`auto_warp`, `warp_from_here`,
  `sample_from`, `warp_song_tempo_from_here`) and the 1.1.1 clip offset (`set_one_one_one`,
  `one_one_one_clip_offset`). Tests follow `Warp190cgTests.inc` / `Warp190dbTests.inc` where they cover these laws
  (the loop bars, the drag snap and clamp, the segment choice) and the C++ branches otherwise.

### Audio editor view and selection (`src/ui/AudioEditor.cpp`) — `audio_editor_view.rs`
- the view laws (`View`: `max_fpp`, `clamped` / `clampView`, `fit` / `zoomToFit`, `around` / `zoomAround`,
  `of_range` / `zoomTo`, `centred_on_overview` / `centreViewOnOverview`), the per-column peak (`frames_range`:
  exact from the samples, or the summary for wide stretches), and the Select / Zoom commands (`select_beside`,
  `select_zoomed_part`, `select_region_step` with its wrap, zoom or centre choice, `zoom_on_selection_edge`).
  The `frames_range` test follows `tests/Warp190dbTests.inc`'s peak helper; the other helpers have no matching
  `tests/*Tests.inc` case, so their tests follow the C++ branches.

### Audio editor view and time (`src/ui/AudioEditor.cpp`) — `audio_editor_time.rs`
- the time texts (`format_seconds`, `format_time` for samples / seconds / bars / automatic, FL's `bar_beat_tick`),
  the ruler step (`time_ruler_step`, about 90 px between labels, beats doubling in the bar format), the snap
  captions, region snapping within 12 px (`snap_to_regions`), marker hit testing (`marker_at`), the FL time-grid
  branch of `snapToGrid` (`snap_fl_grid`), the grid the ruler draws at a zoom (`FlGrid` / `fl_grid`: half-second
  units, or beats of a tempo-synced sample at 4 steps a beat) and the whole `snapFrame` dispatch (`snap_frame`:
  off, grid, regions, samples, zero-crossing within `max(8, 6·fpp)` frames, pitch period). The editor window and
  the other view laws stay with the host (a zoom slice is in `lynx-ui-c`; `snapToGrid`'s beat-time warp-axis
  branch needs the editor's axis, host state).

### The Clip View's warp time line (`src/core/ClipBrace.h`) — `clip_brace.rs`
- `Marks::of` (the loop brace and Start / End markers in content ticks, following Loop on / off), the dragged
  `Part`, `keep_fades`, `move_part` (the brace ends, the body, the Start / End markers, the minimum length), `nudge`
  (a grid step or the brace's length) and `snap`. Tests from `tests/Gaps190kfTests.inc` (the marks and the drags).

### Wave Traveller editor (`src/ui/WaveTravellerEditor.cpp`) — `wave_traveller_editor.rs`
- the segment type list and key names, the "customised" mark, the curve and mute strip layouts, curve hit test,
  point drag clamping (ends fixed, inner points between their neighbours), double-click remove / insert, mute strip
  clicks (toggle from a position, right-click removes the nearest) and the shaded mute spans, and the key strip's
  key under x.

### Sampler import UI (`src/ui/SamplerImportUi.cpp`) — `sampler_import_ui.rs`
- the extension checks (`handles`, `opens_as_program`), the disk `Access` (exists / size / read / read at), the
  content-addressed WAV writing under `imported-samples/<file>`, the bounded file search, the report text and the
  instrument menu entries. `Access` gained the `roots` field (`flStudioAccess().roots` in the C++ UI; the disk
  access leaves it empty for the host to fill).

### Sampler importer (`src/core/SamplerImport.cpp`) — `sampler_import.rs`
- the `msimport` entry points over this crate's `Access`: `build_state`, `state_of_file` (.dwp / .dwb
  versions 36–38, short records completed as DirectWave reads them), `find_zone_sample` with `resolve_fl_path`
  (the C++ leading-variable / POSIX-separator laws), `instrument_names`, `read_program`, `import_file`,
  `import_program`, `program_state`, `store_samples` (WAV/AIFF/NCW probing, embedded-audio storing, dropping
  zones without audio) and `wav_file`, plus the Kontakt detection / protected refusal and the GigaStudio time
  code. The pure format parsers behind them (DirectWave state, .gig, .nki, .sf2/.sf3, NCW probe) are already
  ported in `lynx-core-g` and are reused through its `Access` trait rather than duplicated; this module adapts
  the host `Access` to that trait (POSIX separator normalisation) and converts the report to `report_text`'s.
  Tests follow `tests/Formats190iiTests.inc` / `Formats190sxTests.inc` (the state round trip, the v36 record,
  the sample search, the .dwp / .gig / .sf2 imports, Kontakt protection, malformed inputs). One divergence
  remains inside `lynx-core-g`: its .dwp import resolves FL variables by substitution (anywhere in the path)
  where the C++ resolves a leading variable only — the `Bridge` separator normalisation keeps the files found
  on a POSIX host, and `find_zone_sample` here follows the C++ exactly.

### Edison session / processor (`src/core/EdisonFx.cpp` realtime half) — `edison_session.rs`
- the lock-free `Ring`, the realtime `Processor` (gate-driven recording with pre-roll, jump markers, input metering,
  clip/slave playback with 4-point Hermite interpolation) and the message-thread `Session` (take drain/apply with
  jump markers, append/replace, attach/follow path/slot, session registry, `make_processor`). Tests cover the ring,
  recording/gate behaviour, playback, take drain and session round trip.

### Wave Traveller model/engine (`src/core/WaveTraveller.cpp`) — `wave_traveller.rs`
- the per-key patch model (points, mutes, speed/envelopes, tables), curve → table building, `.spln`/state
  encode-decode, and the voice `Engine` (trigger, render, mute stepping, envelopes). Tests cover point/patch round
  trips, curve building and engine rendering.

### Audio editor tools UI logic (`src/ui/AudioEditorTools.cpp` / `.h`) — `audio_editor_tools.rs`
- `Tool` enum and `tool_title`, `CurveEditorState` (plot area geometry, screen/curve coordinate transforms,
  frequency grid ticks/labels, point and tension-handle hit testing, mouse down/drag/up/double-click editing,
  curve sampling), and the pure-logic helpers `spectrum_background`, `profile_background`, `detect_fundamental`,
  and `match_curve`.

## Reused from lynx-platform / lynx-engine
`lynx_engine::audio_edit` (the Document, markers, edits, WAV encode/decode, resampling, mono/stereo, `SampleProps`),
`lynx_engine::time_stretch::SampleData`, `lynx_engine_g::{warp_edit, warp_tools, warp_view, auto_warp}` (the warp
markers, their commands and the beat-time axis) and `lynx_platform::paths` (settings folder, settings file).

## Remaining (with the host)
- Every JUCE widget: the sample properties form, the audio check panel and window, the waveform display's painting
  (paths, images, colours), the Wave Traveller editor's widgets, the sampler import menu / dialog.
- Edison's scripting: the embedded Python VM and the `enveditor` module built on `ScriptSamples`; `Utils`, forms
  shown to the user and the built-in scripts' text.
- The sampler import's host glue: filling `Access::roots` from FL's folders (`flStudioAccess().roots`), the
  import menu / dialog and running the import off the message thread (`SamplerImportUi.cpp`).
- The Windows system clipboard in `AudioClipboard` (the host's), and EdisonScript's `delete … Copy` to the clipboard
  (a host callback).
