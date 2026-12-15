# lynx-dsp-f porting notes

Drum engines from `src/core`, one module per C++ translation unit (snake_case of the file stem). The
C++ tree is the reference; each port keeps the float/double types and operation order of the source
(the engines are bit-exact by design). `lynx-dsp-e` (from this workspace) provides the shared
`FlVoiceProcessor` port used by Fruit Kick.

Checked for duplicates first: none of these engines exists in `lynx-dsp` or `lynx-dsp-b`
(`lynx-dsp`'s status lists `LynxDrums` as remaining, not ported).

## Done

### `lynx_drums` (`LynxDrums.{h,cpp}` + the `DrumInstrument` engine of `Instruments.cpp`)

- The parameter index space for LYNX's Kick / Snare / Clap / Hat: `EngineParam` tables and ranges,
  the four drums' defaults (the engine's old constants), `value` / `set_value` over a channel's
  `modelParams`, `apply_value`, `settings_of`, `drum_name`.
- The four-voice engine: swept-sine body for kick/snare, filtered noise for snare/clap/hat, the
  exponential amplitude and pitch decays, per-note pan / fine pitch, `configure` / `set_parameter`.
- Tests (from `tests/LynxDrums190syTests.inc`):
  `defaults_render_bit_identical_to_the_old_engine` (the pre-190sy engine is ported verbatim as the
  reference and compared bit for bit at 44.1/48/96 kHz, two block sizes, three configure modes),
  `parameters_change_the_sound` (each control moves the render, Level 0 silences, a longer decay
  rings longer), `automation_moves_the_engine_live`, `tables_ranges_and_storage`.

### `drum_synth_live` (`DrumSynthLive.{h,cpp}`)

- The full synthesis engine: 120 patches × 38 integers, key → slot, morph (with Delphi's half-to-even
  round), `scale_params`, the two filtered noise/sine oscillators, the tone filter, the waveshaper,
  the ring-modulated second envelope, retrigger, release and the per-sample render. The optional
  recorded waveforms from `drumsynth_eng_x64.dll` are passed in as samples (never shipped); without
  them the engine runs as FL does with no waves.
- State: `key_to_slot`, `patch_gain`, `morph_fraction`, `engine_params`, `live_params` (the 0xD5
  state → modelParams, versions 2…4).
- Tests: the key mapping, a patch on its key, `patch_gain` at 128, the morph fraction's two segments
  and ends, morphing in `engine_params` (full, and the half-to-even tie rounding), a version-4
  state parse and the version-1 rejection, a version-3 state (send track −1 → 0), and a triggered
  voice that plays and decays.
  `drumsynth_live_engine_from_the_cpp_reference` ports the C++ `drumsynth_live_engine` test
  (`tests/tests.cpp`): the version-3 state, the golden samples of the reference model at 48 kHz (tolerance
  1e-5 instead of the C++ test's 2e-6 because the Rust libm differs from the C++ CRT in the last bits;
  the largest difference is 3.4e-6), the voice finishing, the silent keys, Mono vs Poly and the pan /
  channel-volume laws.
- The recorded waves and their source: the PE resource walk (type "WAVES", id 4003, first language), the
  image SHA-256 check against the decoded builds, the noise seed from the resource, LYNX's own waves as
  the fallback, and `dll_usable` / `load_waves` (`Waves`, `own_waves`, `parse_fl_waves`, `load_fl_waves`,
  `pe_image_sha256_hex`, `sha256_hex`). The `DrumSynthInstrument` wrapper (voice allocation, Mono /
  Poly / groups, the 512-sample block, cut fades, note ids) is ported too.

### `bass_drum` (`BassDrum.{h,cpp}`)

- `powf_msvc` (FL's CRT `powf`, the FMA path) with its tables and `exp_tail`, the vector sine and
  `sincosf32`, the WAV-independent `Wave`, the state `parse`, the resampler, the 42 Hz high-pass,
  the table reader, `Voice` and `Engine` (start, generate, resampler pass, drive saturator,
  high-pass, level, 23-voice chunk processing), FL's left/right mixer quirk, the wrapper's held-note
  tables and `render_reference`.
- State helpers: `parse`, `state_usable`, `noise_name`, `is_own_noise`, `take_out_own_noise`,
  `param_offset`.
- Runtime data through the file provider: `read_wave` (RIFF/WAVE, 8/16/24/32-bit and float),
  `is_own`, `data_folder`, `noise_for`, `table_for`.
- The slide half of the wrapper with `lynx-dsp-b`'s `HostSlide` / `LiveChannelPitch`: a slide note
  glides every held key, the live PITCH knob follows, and the engine reads `HostSlide::cents` per
  chunk.
- `BassDrumInstrument` on `lynx-instruments`' real `Instrument` trait + `lynx-core`'s `ChannelDef`:
  `configure` takes the plugin state, sample path and sampler pitch; `note_on/off`,
  `all_notes_off`, `render`, `set_parameter` (through `drumranges::bass_drum`), the next-note
  expression, `slide_to`, `set_channel_pitch_now`, `follows_channel_porta`, `idle`.
- Tests: `powf_matches_a_double_reference_closely`, `state_helpers`, a hit that renders and decays,
  the noise layer adding to the hit, a WAV decode with the provider, and the instrument playing,
  sliding and stopping from a `MemoryFiles` provider. `bassdrum_engine_from_the_cpp_reference` ports the
  C++ `bassdrum_engine` test's render: its synthetic state, oscillator table and noise, three notes,
  the eight golden sample pairs and the RMS.

### `fruit_kick` (`FruitKick.{h,cpp}`)

- The full engine: FL's sine table, `fpower` (Delphi Power), the six-parameter derivation (floor,
  pitch decay, amplitude decay, distortion dry/wet), voices with the shared `flvp::Proc`, trigger /
  release / release-by-note, the 512-sample wrapper block (articulator step, end fade, pan law,
  filter, gain ramp, mixing through `lynx-dsp-e`'s `mix_voice`), and `render_reference`.
- State helpers: `state_usable`, `with_channel_envelope`, `fallbacks`, `param`, `set_param`.
- `FruitKickInstrument` on the real `Instrument` trait: `configure` (state, pitch, mono, engine
  revision, the live-knob path), `note_on/off`, `all_notes_off`, `render` (the per-tick stepping and
  the host block), `set_parameter` (through `drumranges::fruit_kick`), `voice_property` for
  velocity / pan, `set_next_note_expression`, `idle`.
- Tests: `state_helpers`, the version-0 → version-1 snapshot conversion, a hit that renders and
  decays, a release starting the end fade, the C++ golden vector below, and the instrument playing,
  taking live parameters and voice properties, and finishing after the end fade.
  `fruitkick_engine_from_the_cpp_reference` ports the C++ `fruitkick_engine` test: its two synthetic
  states (A and B), the per-sample goldens and RMS of both renders, and the instrument's render against
  `renderReference` (maximum difference < 1e-6).

### `drum_param_ranges` (`DrumParamRanges.h`)

- `Range` (with `raw`), the constants and every engine's table (Fruit Kick, Plucked!, Drumpad,
  Drumaxx, BassDrum, DrumSynth Live, Sakura). Test: the mapping, rounding and the shared pad set.

### `file_provider` (the file side of the engines)

- `FileProvider` (documented trait), `NoFiles`, `MemoryFiles`, `join_path`, `read_any_separator`.
  The engines take these instead of opening files themselves; nothing of the installation is
  bundled. Test: path joining and the separator fallback.

### `host_shaper` (`hostShaper` + `fastdistfx` of `FlangusFastDist.cpp`)

- FL's host curve tables (set 0/1, curves 1…10, entries 0…8192), the live kernel (rounded index, no
  interpolation) and the file-render kernel (truncated index, linear interpolation), in place.
- Fruity Fast Dist's control half (`fast_dist`): `State` (five raw i32s), `parse`, `to_params` /
  `from_params`, `param_name` / `param_text` (the L11 level law and dB text), `gains` (post gain in
  the dry path twice) and the in-place `process` over the kernels above.
- Tests: the curves' shape and clamping, odd symmetry, bounded output and the dry path; the Fast
  Dist state/parameter round-trip, level-law pins, gains law (defaults fully wet, mix 0 fully dry)
  and `process` identity/oddness at both kernels.
- The `FastDistEffect` mixer wrapper (`make()`): slot parameters in, the live or render kernel per
  the explicit `render_kernel` flag (the C++ reads the global `offlineRendering()` per block).
  Test: the C++ test's live/render goldens through the wrapper.

### `drumaxx` (`Drumaxx.{h,cpp}`)

- State: `state_usable`, `kit_name`, `pad_name`, `param` / `set_param` (index 0…719) over FL's raw
  state ("SSLF" stream, DMS3…DMS5 tag, 256-byte kit name, 720 floats, 16 patterns, the 0x800-byte
  pad-name block, cut groups) and the version-3 EG-retrig rescale.
- The pad engine: 16 physical drum models at 38 kHz (`Pad`, `Biquad`, the CRT vector sine / `powf`,
  the delay-line membrane, SOF resonator, LOW/MID/HIGH filters, the hold/release envelope and lo-fi
  quantiser), linear resampling to the host rate, the master 8-band EQ, limiter and level
  (`Engine`), and `render_reference`.
- `DrumaxxInstrument` on the real `Instrument` trait: `configure` (state, pitch), `note_on/off`,
  `all_notes_off`, `render` (per-block channel vol/pan, per-key slide following), `set_parameter`
  (through `drumranges::drumaxx`), `set_next_note_expression`, slide / live pitch, `idle`.
- Tests: kit name and parameters, writing a parameter (and the pad-key filter the C++ test helper
  uses), a pad name, bad states, version-3 rescale, CRT math, a hit that renders and decays (and a
  pitch-offset / mid-block start), silent/unusable states, cut-group choking, and the master limiter
  bound. `drumaxx_engine_from_the_cpp_reference` ports the C++ `drumaxx_engine` goldens
  (`tests/tests.cpp`): the deterministic 16-pad kit, three renders (44.1/48/96 kHz, block 512/333/64, EQ on
  and off, cut groups, pitch offsets) with their left/right energies and six samples each, all matching.
  `drumaxx_instrument_from_the_cpp_reference` ports the test's instrument part: a pad sounds on its
  key and finishes, a key without a pad stays silent.

## Golden vectors from the C++ reference

A small harness (compiled in `/tmp` against the already-built `build-cpp/liblynx_core.a`, never
committed) renders the same input through the C++ reference and through the Rust port; the FNV-1a
hash of every output sample's bits is the test constant.

| Engine | Input | C++ hash | Rust |
| --- | --- | --- | --- |
| Fruit Kick | version-0 state, the six raw parameters `{0x80000000, 3600, 0x20000000, 0x20000000, 0, 0}`, one note (key 60, held), 48 kHz, 24000 samples, block 512, tempo 120, PPQ 96 | `02016b20a52720cb` | matches |
| BassDrum | "SSLF"/1kiK state, 23 knobs at 0.5, a 1024-point sine sounddata table, one note (key 60, held), 48 kHz, 12000 samples, block 512, no noise | `52a287c92083bda5` | matches |

Both vectors are bit-identical and asserted exactly. The only 80-bit x87 intermediate in the C++ is
law A's `cos`/`sin` of the pan angle; its result is cast to `f32`, and the `f64` path rounds to the same
`f32` for every pan/volume pair checked (286143 pairs) and for 15 randomized reference renders
(different rates, block sizes, pans, pitches, releases, noise, table shapes). An earlier note claimed
a BassDrum difference that grew from the first resonant samples; it does not reproduce with the
current engine and was stale.

DrumSynth Live and LynxDrums have no self-contained C++ reference renderer to capture from: DrumSynth
Live's engine sits behind its `Instrument` wrapper and LynxDrums' behind `DrumInstrument`, both in the
`Instruments.h` framework. LynxDrums is instead checked bit-for-bit against the pre-190sy engine
(itself the reference) at three rates.

### `native_data` generators (`NativeDataSets.cpp` + `toxicHarmonic` of `NativeWavesGms.cpp`)

- `bass_pulse_cycles`, `falling_saw`, `saw_cycle`, `bass_string`, `guitar_pick`, `guitar_chord`,
  `glide_lengths`, `triangle_cycle`, `white_noise16`, `noise_layer` and `toxic_harmonic`, with the
  level constants of `NativeData.h`. The own-set registry is the full `ownSets` table of
  `NativeData.cpp` (13 engines, all revision 1; `OWN_SETS` / `has_own_set` / `own_path` /
  `own_revision`). FL-install locating (`set_factory_data` / `factory_data` /
  `locate` of `NativeData.cpp`): a path that does not exist is matched from `Plugins\Fruity\` under
  the installation, names ignoring case, and never outside it. Tests port the C++
  `noflnatives190rh_transistor_bass_pulse_cycles` checks (zero mean, RMS band, longest first), pin
  the saw peak, the white-noise seed steps and the Toxic wave-2 gain, and port
  `noflnatives190rh_paths`' locate checks (case-insensitive match, existing path, own/empty paths,
  missing name, a path outside the installation, no installation). `gms_wave` stays in
  `lynx-editors`.

### `flangus_fast_dist` (`flangusfx` + `flangerfx` of `FlangusFastDist.cpp`)

- Fruity Flangus: eight raw controls (order/depth/speed/delay/spread/cross/dry/wet), `parse`
  (no version word), `to_params` / `from_params`, `param_name` / `param_text` (power-law
  milliseconds, percent, signed dB with FL's `-+0.0 dB` at raw −128), `control_gain` (L11 law with
  FL's sign rule), and the engine: voice set-up (spread factors, per-voice swept-delay law,
  gain normalisation, framework gain ramps in 512-frame blocks), `prepare` / `set_param` /
  `load` / `set_rate` / `set_block_size` / `flush`, and the interleaved render. The C++ voices run
  on the x87 in 80-bit `long double` (truncated index); here `f64` — the documented approximation
  `host_shaper` uses, absorbed by the C++ test's non-x86 tolerance (2e-4).
- Fruity Flanger: twelve raw controls, `parse` (version word 1; ≥2 rejected, negative accepted),
  `to_params` / `from_params`, `param_name` / `param_text` (law milliseconds/Hz, phase degrees,
  on/off), `law`, and the engine: LFO shape table (triangle+sine blend, difference table, the
  fixed-point phase accumulator), modulated stereo delay lines with damp/feedback/dry/wet/cross,
  `prepare` / `set_param` / `load` / `enable`.
- The mixer wrappers (`FlangusEffect` / `FlangerEffect`, `make()`): slot parameters fed through
  `set_param` in control order when changed, Flangus flushing once after prepare/reset, renders
  in FL's 512-frame engine calls.
- Tests port the C++ `fruity_fast_dist_flangus_flanger` test (`tests/tests.cpp`): all three
  Flangus states and both Flanger states at their golden samples (file-render Fast Dist goldens
  ride along in `host_shaper`), the state→slot→wrapper render of Flanger's import state at
  48 kHz, and Flangus's wrapper sounding (`l[2000] != 0`, the C++ check), plus parse/version,
  parameter round-trips, text/gain pins, silence and flush/enable reset laws.

## Remaining work

- LYNX's own BassDrum table / noise set and DrumSynth waves (`NativeData`) are implemented as the
  deterministic fallback in `native_data.rs` (not FL's installation data). A fuller bundled-data
  story (if ever needed) would live behind the file provider.

`cargo test -p lynx-dsp-f`: 92 unit tests + 1 doc test (green).
