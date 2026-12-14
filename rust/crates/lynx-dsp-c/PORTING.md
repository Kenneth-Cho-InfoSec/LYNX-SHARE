# lynx-dsp-c porting notes

The remaining `src/core` effect units (`*Fx*` and the effect engines) that `lynx-dsp`, `lynx-fx` and
`lynx-dsp-b` do not carry. One Rust module per C++ translation unit, same base name in snake_case.
Floating point keeps the C++ types (`f32` / `f64`) and operation order; no FMA contraction.

## Already elsewhere (checked first, not duplicated)

| C++ source | Rust module |
|---|---|
| `core/ChorusFx.{h,cpp}` | `lynx-fx/src/chorus_fx.rs` (Fruity / Hyper / Vintage Chorus) |
| `core/FlLegacyFx.{h,cpp}` | `lynx-fx/src/fl_legacy_fx.rs` (Phase Inverter, Center, Bass Boost, 7 Band EQ, Delay 1) |
| `core/ChannelMiscFx.{h,cpp}`, `core/ConvolverFx.{h,cpp}`, `core/EquoFx.{h,cpp}`, `core/MultibandDelayFx.{h,cpp}`, `core/PocketFx*` | `lynx-fx/src/{channel_misc_fx,convolver_fx,equo_fx,multiband_delay_fx,pocket_fx}.rs` |
| `core/Effects.h` (the shared `Effect` interface, `EffectParams`, `NoteMask`, …) | `lynx-dsp/src/effects.rs` |
| `core/Effects.h`'s limiter family (`ApexLimiter`) | `lynx-dsp/src/apex_limiter.rs` |
| PoiZone's effects (`core/PoiZone.cpp` §5) | `lynx-dsp-b/src/poi_zone/fx.rs` |
| convolution primitives (`core/ConvolverFx` kernels / `MinPhase`) | `lynx-dsp/src/block_convolver.rs`, `minphase.rs` |

## Ported

| Rust module | C++ source | Notes |
|---|---|---|
| `src/jsfx.rs` | `core/Jsfx.{h,cpp}` | Path normalisation and containment, root location, the plugin-list unique id (FNV-1a of role + folded relative path), the source hash, the header test (`desc:` among the first lines, BOM / comment / `key:value` lines allowed), the generator / effect listing rules, and the saved-state container (`LJSX`, v1: relative id, source hash, slider `(index, f64)` pairs, `@serialize` bytes; every read is bounds-checked and a damaged state leaves the target untouched). The ysfx runtime and the bundled pack are outside this crate. |
| `src/stereo_fx.rs` | `core/StereoFx.{h,cpp}`, `core/SpreaderEngine.h` | Fruity Stereo Shaper, Fruity Stereo Enhancer, Transient Processor and Spreader: state parsing (0xD5 records), parameter ⇄ raw conversions, display texts, and the engines (`MatrixCore` with ramped 2×2 gains, one-channel delay and all-pass; the transient detector / saturator; the Faust-built Spreader engine with its smoothing and its finite-output guard). Every effect is an `Effect` of `lynx-dsp`. |
| `src/il_fx_kit.rs` | `core/IlFxKit.h` | The third-party DSP kit shared by Toxic Biohazard's rack and Hardcore: the MSVC CRT float re-creations (`powf`, `expf`, `sinf`, `cosf`, `tanf`, `sincosf` and their reduction / polynomial kernels, `i32` truncation, `tiny0`), the cookbook `EqBand`, the lo-fi `LpBiquad`, the two-worm `Tape` delay line, and the GMS-style `Reverb` with its early-reflection taps. |
| `src/toxic_fx.rs` | `core/ToxicFx.{h,cpp}` | Toxic Biohazard's output rack: distortion + DC blocker, two effect slots (delay, chorus, reverb, flanger, phaser, lo-fi) with their parameter map, the 8-band EQ, the sleep / silence logic and `ToxicFxRack`'s public API. |
| `src/flm_note_fx.rs` | `core/FlmNoteFx.{h,cpp}` | FLM's note effects: Transpose, Scale (33 named scales), Randomizer and the `Chain`; Note Echo and the Arpeggiator (24 modes, ranges, rhythms, swing, retrigger, latch, repeats, the random walk / bag / random modes) on the song timeline. Includes `std::mt19937` and the libstdc++ integer / real distributions and `std::shuffle`, so the random draws match a GCC build exactly. |
| `src/fruity_basic_fx.rs` | `core/FruityBasicFx.{h,cpp}` | Fruity PanOMatic, Fruity Balance, Fruity Blood Overdrive (as `Effect`s) and Fruity Send (`SendEngine`): FL's state records, parameter ⇄ raw laws, display texts, the host LFO / shaper tables, the ramped 2×2 matrix, and the send's dry tap. The `Song`-dependent helpers and the `SendEffect` raw-pointer wrapper are the documented boundary. |
| `src/emphasis_engine.rs` | `core/EmphasisEngine.{h,cpp}` | FL Studio's Emphasis look-ahead / oversampled limiter engine. |
| `src/emphasis_fx.rs` | `core/EmphasisFx.{h,cpp}` | FL Studio's Emphasis front end (state parsing, parameter ⇄ raw laws, display texts, `Effect` wrapper with 2304-sample warm-up and PDC latency). |
| `src/emphasizer_fx.rs` | `core/EmphasizerFx.{h,cpp}` | FL Studio's Emphasizer (FL 2025+) front end and limiter engine: state parsing (0xD5 v1/v2), parameter ⇄ raw laws, display texts, 8-stage peak hold / program-dependent release limiter, hard/soft clip, level matching, bypass cross-fade, and `Effect` wrapper. |
| `src/fl_extra_fx.rs` | `core/FlExtraFx.{h,cpp}` | Fruity Mute 2 (`Effect`, state parsing, banker's rounding selector), Fruity Big Clock (display parameter/names; `clockText` is `Song`-dependent), Tuner (YIN pitch `Analyzer`, note/octave/cent helpers, state parsing), Fruity HTML NoteBook (state + HTML parser), and `inert_plugin_note`. |
| `src/vfx.rs` | `core/Vfx.h`, `core/Vfx.cpp` (the shared types, settings and helpers) | The shared VFX types (voices, events, the event list, transport, processor and monitor interfaces), FL's `MapCurve` and its byte form, the settings of every VFX kind (Key Mapper, Color Mapper, Level Scaler, Keyboard Splitter, Envelope) with their FL state parse / write, the Level Scaler curve, the splitter gain and Manual mapping, the node / channel state (`State`, `readState` / `writeState`, `makeChannel`, `kindOf`, output counts and names), LYNX's built-in presets, FL preset extraction (`stateFromFlPreset`) and VFX Script's INI text. |
| `src/vfx_processors.rs` | `core/Vfx.cpp` (the processors) | Key Mapper (rows, base key, offset, the five multimodes, pitch slide), Color Mapper, Level Scaler (held-note updates, the 36 parameters, the editor's monitor), Keyboard Splitter (zones, random pick with FL's zone-1 fallback, Manual mapping) and Envelope (articulators, envelopes, LFOs, loop points, release), plus the voice table they share and the factory `makeProcessor`. The VFX Script runtime is `VfxScript.cpp`, outside this crate. |
| `src/vfx_sequencer.rs` | `core/VfxSequencer.cpp` | VFX Sequencer (FL's port of BlueARP): the full 128-program bank state (FL's chunk container, `fixp` / `fpgp` / chains / programs / lanes / unknown chunks kept), FL's parameter lookup and Pattern shift, LYNX's default bank, and the engine (held-note order, 38 chord shapes with force-scale detection, chains and their quantize, program changes, swing, wrap, rests / ties / chords / random steps, gate and velocity lanes, polyphonic octaves, smart bend, free-run clock). |
| `src/visual_fx.rs` | `core/VisualFx.{h,cpp}` (Tap/Capture, analysis, Wave Candy, Visualizer knobs) | The lock-free tap ring (atomic sample/param storage, newest-N read with zero padding), the pass-through `VisualEffect` with the video-export `Capture` (records only while playing, stops on overflow, raw armed pointer as in the C++), `isVisualKind`; the analysis namespace (radix-2 FFT, Hann `spectrumDb`, `logBands` with tilt, `triggerPoint`, the `Meter` ballistics with BS.1770 K-weighting); Wave Candy's mode/meter laws, display texts and `fromFl` state scan; the Visualizer's parameter texts. The `scene` (write/parse/state, presets, `fromZge`), `FrameAnalyzer` and `ParticleField` parts are not ported yet. |

## Tests

`cargo test -p lynx-dsp-c` runs 68 tests, all green:

- `vfx`: `map_curve_reads_flat_holds_and_tension` covers `MapCurve`'s flat curve, hold segment and tension
  bend; `script_keeps_fl_scripts_as_they_are` is `vfx_script_keeps_fl_scripts_as_they_are`
  (`tests/Vfx164Tests.inc`) without its runtime / FL-data parts, plus the `[Parameters]` placement.
- `vfx_processors`: the VFX cases of `tests/Vfx164Tests.inc` and `tests/Vfx165cTests.inc` that do not need
  FL data, a Patcher or `Song` (15 tests): the kind names and state round trip, FL's Key Mapper presets read /
  written byte for byte, Key Mapper mapping / release / base key / offset / cycles / mute / pitch slide, Color
  Mapper ports, the Level Scaler curve values and held-note updates (automation, monitor), Keyboard Splitter
  zones / random pick / zone-1 fallback / Manual mapping, the Envelope peak and pitch, and the Envelope loop
  points.
- `vfx_sequencer`: `sequencer_state_round_trips_and_resolves_fl_params`,
  `sequencer_plays_fl_test_vectors`, `sequencer_program_change_selects_the_sequence`,
  `sequencer_plays_its_chain` and `sequencer_smart_bend_cuts_all_but_the_first` are the matching
  cases of `tests/Vfx164Tests.inc` and `tests/Vfx165cTests.inc`. The factory-bank read
  (`vfx_sequencer_reads_fl_factory_bank`) needs an FL installation, and the node test needs `Song`;
  neither is in this crate.
- `jsfx`: `paths_and_ids`, `headers_and_roles`, `saved_state` are the non-runtime cases of
  `tests/Jsfx190pjTests.inc` (the bundled pack and the ysfx render need the runtime, not this crate);
  `normalise_edges` adds the empty path, a bare drive, `..` at a relative start and a path equal to
  its root.
- `stereo_fx`: state parse / parameter round trips for all four effects, the knob laws
  (`matrix_gain`, `delay_units`, `shaper_phase_hz`, `enhancer_volume`, `spreader_low_hz`), param texts,
  the right-channel delay and the "difference" output, and a finite-output run of each engine.
- `toxic_fx`: CRT math at known points, the sync table, and the rack running, sleeping after silence,
  and accepting every parameter index.
- `flm_note_fx`: the RNG against the C++ `mt19937` / `uniform_int_distribution` / `shuffle` /
  `uniform_real_distribution` sequence, transpose and scale laws, the chain, echo reps / randomness,
  and the arpeggiator's determinism.
- `fruity_basic_fx`: state parse and parameter round trips, the send spans, the texts, and every
  engine running finite.
- `visual_fx`: `visual164_tap_ring_and_pass_through`, `visual164_capture_records_only_while_playing`,
  `visual164_spectrum_and_trigger`, `visual164_meter_modes` and the parameter/`fromFl` parts of
  `visual164_wave_candy_params_and_fl_state` (`tests/Visual164Tests.inc`), without the Song-side
  effect factories. The scene round-trip, ZGE and frame cases of Visual164/165 wait for the
  unported scene half.

No `tests/*Tests.inc` matches StereoFx, ToxicFx, FlmNoteFx or FruityBasicFx, so those tests are
written from the headers' laws and the engines' edge cases (Jsfx's come from its `.inc`).

Beyond the unit tests, the two DSP ports were checked bit for bit against the C++ built from this
tree (`g++ -O2 -std=c++20`, the same deterministic input, every output float compared by its bit
pattern):

- `StereoFx.cpp` + `SpreaderEngine.h`: 2400 stereo samples through each of the four effects (6 blocks
  of 100 samples, mixed parameter values) — all bit patterns equal.
- `ToxicFx.cpp` + `IlFxKit.h`: 2560 stereo samples through the rack with both slots enabled (delay /
  chorus), all slot parameters and the EQ bands set, at 48 kHz and 133 BPM — all bit patterns equal.
- `FlmNoteFx.cpp`: the chain, `arpeggiate` (both arps, random modes) and `echo` (sync, drift) over
  four notes, plus the raw `mt19937` / distribution / `shuffle` streams — all values equal.
- `FruityBasicFx.cpp`: 8 blocks of 128 stereo samples through PanOMatic, Balance and Blood
  Overdrive, 4 blocks through `SendEngine`, and every parameter text at 0.37 / 0.61 / 0.44 / 0.73
  — all bit patterns and strings equal.

## Remaining

These `src/core` units are not ported yet. Each is either thousands of lines or pulls in further core
headers (`Song.h`, `Instruments.h`, `Scheduler.h`, `Simd.h`, `DelphiMath.h`, `WavPack` …) that this
crate does not depend on; they need their own batches.

- Effect front ends / engines: `DistructorFx`, `EdisonFx`, `HardcoreFx`, `HarmlessFx`,
  `MaximusFx` (on the Harmless engine), `NewtoneFx`, and the rest of `VisualFx` (the `scene`
  namespace, `FrameAnalyzer`, `ParticleField`; the tap/analysis/Wave Candy half is ported).
- `DistructorFx` (`Utf8Path`, `FlangusFastDist`, `FruityDelay`, `WavPack`, `NativeCabinets`),
  `EdisonFx` / `NewtoneFx` (`Instruments`, `Song`, `Scheduler`, `VocalPitch`, `AudioEdit`),
  `HardcoreFx` (`Song`, `NativeCabinets`, `Simd`), `VisualFx` (`Song` for `fromFl`):
  each needs further core headers or crates that this crate does not depend on.
- Within `FlExtraFx`, `bigclock::clockText` depends on `Song` / `Meter`.
- Within `Vfx.cpp`: the other VFX settings (Key Mapper, Color Mapper, Level Scaler, Keyboard Splitter,
  Envelope) and their processors (the Sequencer is ported), the node / channel helpers and the built-in
  presets. `VfxScript.cpp`'s Python runtime waits for `pocketpy`.
- Engine / dispatcher files: `Effects.cpp`, `Effector.cpp`, `FlEffects.cpp`, `FlmEffects.cpp`,
  `EffectPresets.cpp`, `Vfx.cpp` (the parts above), `VfxScript.cpp`.
- `ToxicFx`'s master-gain and chunking glue: `ToxicFxRack` deliberately excludes the post-rack master
  gain, and the caller does the ≤ 64-sample chunking, as in the C++ class.
- Within `FruityBasicFx`, the two `Song`-dependent helpers (`sendToTargetOf`, `saveSendSpanOf`) and
  the `SendEffect`'s raw send-output wiring belong with the song / mixer model.

No module here contains a stub or a `todo!()`: what is ported is complete, and what is not ported is
listed above.
