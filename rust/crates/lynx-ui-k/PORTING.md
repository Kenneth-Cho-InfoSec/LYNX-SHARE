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
  instrument menu entries.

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
`lynx_engine::time_stretch::SampleData`, and `lynx_platform::paths` (settings folder, settings file).

## Remaining (with the host)
- Every JUCE widget: the sample properties form, the audio check panel and window, the waveform display's painting
  (paths, images, colours), the Wave Traveller editor's widgets, the sampler import menu / dialog.
- Edison's scripting: the embedded Python VM and the `enveditor` module built on `ScriptSamples`; `Utils`, forms
  shown to the user and the built-in scripts' text.
- The sampler importer itself (`src/core/SamplerImport.cpp`): the .dwp / .dwb / .gig / .nki / .sf2 readers.
- The Windows system clipboard in `AudioClipboard` (the host's), and EdisonScript's `delete … Copy` to the clipboard
  (a host callback).
