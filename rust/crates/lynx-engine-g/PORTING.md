# lynx-engine-g port notes

Scope: `Time*`, `Stretch*`, `Warp*`, `Scheduler*` from `src/core` and `src/engine`, checked against the rest of the
Rust workspace first. Later batches added `ClipWarp`, `AutoWarp`, `TempoDetect`, `WaveAnalysis` and the ALS warp-mode
extension.

## Ported in this crate

| C++ | Rust |
| --- | --- |
| `src/core/StretchGrip.h` | `src/stretch_grip.rs` |
| `src/core/WarpEdit.h` | `src/warp_edit.rs` |
| `src/core/WarpModes.h` | `src/warp_modes.rs` |
| `src/core/WarpTools.h` | `src/warp_tools.rs` |
| `src/core/WarpView.h` | `src/warp_view.rs` |
| `src/core/ClipWarp.h` | `src/clip_warp.rs` |
| `src/core/ClipSample.h` | `src/clip_sample.rs` (the warp switch stays in `clip_warp.rs`) |
| FL stretch panel + TIME stem (`src/core/FlpImport.cpp`, stopgap like the ALS extension) | `src/clip_sample.rs`: `apply_fl_stretch_panel`, `apply_fl_stretch_time` |
| `src/core/AutoWarp.h/.cpp` | `src/auto_warp.rs` |
| `src/core/TempoDetect.h/.cpp` (onset curve and tempo detect) | `src/tempo_detect.rs` |
| `src/core/WaveAnalysis.h/.cpp` | `src/wave_analysis.rs` |
| ALS warp-mode fields (extension, see below) | `src/als_warp_modes.rs` |
| `tests/OnsetBank190ik.h` + its detector gate | `src/onset_bank.rs` |
| `src/core/GrossBeat.h/.cpp` (state, envelopes, edits, params, names, MIDI slots) | `src/gross_beat.rs` |
| `src/core/GrossBeatLocator.h` (FL-colours locator, trail, style flag) | `src/gross_beat_locator.rs` |

`WarpModes.h`'s `copyname::next` (from `core/CopyName.h`, not ported anywhere) is implemented locally in
`warp_modes.rs`. `ClipSample.h`'s warp switch is kept as the helpers it needs (`is_warped`, `warped_beats`,
`set_warp`) in `clip_warp.rs`, re-exported by `clip_sample.rs` with the rest of the module. `TempoDetect`'s `fitBeatsOf` is ported in `tempo_detect.rs` over
`lynx-engine`'s `SampleData` view (the same one `clip_warp.rs` uses), with the `clipops::fitBeats` law and
`timePresetBeats` beside it until ClipOps carries them; a copy also lives in `lynx-ui-n`.

### ALS warp-mode extension

`lynx-formats` imports and exports ALS sessions but ignores Live's `WarpMode`, `GranularityTones`,
`GranularityTexture`, `FluctuationTexture`, `TransientResolution`, `TransientLoopMode`, `TransientEnvelope`,
`ComplexProFormants` and `ComplexProEnvelope`. `src/als_warp_modes.rs` reads those fields from the ALS XML into
`WarpModeSettings` and writes them back into an exported XML, keyed by sample path. It is a documented stopgap: it
belongs in `lynx-formats` once that crate carries the fields (only `lynx-engine-g` may be edited here). The same
stopgap now carries the clip warp markers (`WarpMarkers` SecTime/BeatTime): `read_warp_markers`,
`write_warp_markers` and `export_warp_points` (the C++ export's point list) in the same module.

## Skipped: already ported elsewhere

| C++ | Existing Rust |
| --- | --- |
| `src/core/Timecode.h` | `lynx-core/src/timecode.rs` |
| `src/core/Timeprism.h` | `lynx-dsp/src/timeprism.rs` |
| `src/core/TimeStretch.h/.cpp` | `lynx-engine/src/time_stretch.rs` |
| `src/core/StretchDefer.h/.cpp` | `lynx-engine/src/stretch_defer.rs` |
| `src/core/WarpEngines.h/.cpp` | `lynx-engine/src/warp_engines.rs` |
| `src/core/Scheduler.h/.cpp` | `lynx-core/src/song/scheduler.rs`, re-exported by `lynx-engine/src/scheduler.rs` |

## Tests

`src/tests.rs` and `src/onset_bank.rs` hold the directly matching cases from `AudioEdit190stTests.inc`,
`Warp190dbTests.inc`, `Warp190cgTests.inc`, `WarpModes190fmTests.inc`, `WaveAnalysisTests.inc`,
`AlsImport175aTests.inc`, `Warp190ikTests.inc`, `WarpLive190gxTests.inc`, `LiveScr190drTests.inc`,
`ClipEnv190giTests.inc`, `Als190ugTests.inc`, `ClipPitch164Tests.inc` (the stretch-panel/TIME rows) and
`BeatsLaw190gxTests.inc`.

`cargo test -p lynx-engine-g`: 88 passed, 0 failed. (`Livefix190jdTests.inc`'s locator case is in
`src/gross_beat_locator.rs`; `Issue32Tests.inc`'s fit-to-tempo case is in `src/tempo_detect.rs`.)

The Texture pitch readouts use a phasor recurrence instead of a trigonometric DFT per sample, so the grain test runs
in well under a second. The onset-bank gate runs the full four-variant bank (44.1 and 48 kHz, fixed seeds) and takes
about a minute in a debug build; it is one test, so the rest of the suite runs alongside it.

## Remaining work

- `Warp190ikTests`: the ALS/clip-view transposition cases run through the `als_warp_modes` stopgap (read/apply/
  write plus `export_als`), and the texture Classic-law and Beats-law cache keys are pinned in `src/tests.rs`.
  Still blocked on `lynx-formats` carrying the fields natively: `warp190cg_als_keeps_signature_changes_loop_range_and_tempo_view`
  (signature-change envelope, loop switch and tempo view in ALS import/export) and the native `als175a` warp-marker
  import/export (the stopgap's `read_warp_markers`/`write_warp_markers` cover the quantized-markers round trip).
- The render-ahead and `issue187` tempo-ramp warp cases run against `src/fake_rack.rs`'s transport model; the real
  `RackState` / `RackRenderer` / song-renderer halves are not ported (`lynx-engine` has only the transport model).
- `GrossBeat`: the pure-logic layer is ported (`src/gross_beat.rs`: state read/write, factory bank, envelope
  preparation and player, point editing, envelope files, the point clipboard, parameter mapping, slot names and
  MIDI slot selection), as are the DSP `Engine`, the `Effect` wrapper (`make`, `slot_from_fl`) and the MIDI-pick
  bridge (`MidiPicks`, `params_for_picks`) in the same file, and `GrossBeatLocator` (`src/gross_beat_locator.rs`).
  The `gb168` audio cases `new_instance_has_factory_slots_that_sound` and
  `running_effect_takes_an_edit` are in `src/gross_beat.rs`'s tests (`factory_slots_sound_as_the_cpp`,
  `running_engine_takes_an_edit_in_place`); the state / editing / naming ones are there too.
