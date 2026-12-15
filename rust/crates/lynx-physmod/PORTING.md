# lynx-physmod porting notes

Source: `src/core/physmod` (LYNX Model, round 190nn), plus the LYNX Model
entries of `LynxModelBank.cpp`, `ModelParams`, `NativeEngines`, `PluginCatalog`
and `GeneratorPresets`.

## Ported here

| C++ | Rust |
| --- | --- |
| `LynxModel.h` / `LynxModel.cpp` (tables, interpolation, strike law, engine) | `src/lynx_model.rs` |
| `tables/*.inc` (the compiled-in LPM tables) | `src/tables/<instrument>.rs` |
| `LynxModelInstrument` (end of `LynxModel.cpp`) | `src/instrument.rs` |
| `LynxModelBank.cpp` | `src/banks.rs` |
| the LynxModel part of `ModelParams.{h,cpp}` | `src/model_params.rs` |
| the LYNX Model entries of `NativeEngines` / `PluginCatalog` | `src/catalog.rs`, `src/natives.rs` |
| the LYNX Model part of `GeneratorPresets.cpp` | `src/genpresets.rs` |
| the LYNX Model preset import from FL's `.fst` (`NativeEngines` / `FlWrapper` / `FlpImport`) | `src/fl_preset.rs` |
| `tests/LynxModel190niTests.inc` | `tests/parity.rs` (`lynxmodel190ni_*`) |
| `tests/LynxModel190nlTests.inc` | `tests/parity.rs` (`lynxmodel190nl_*`) |
| `tests/LynxModel190nmTests.inc` | `tests/parity.rs` (`lynxmodel190nm_*`) |
| `tests/LynxModel190nnTests.inc` | `tests/parity.rs` (`lynxmodel190nn_*`) |
| the modal core's SSE/AVX comparison (`lynxmodel190ni_simd_paths_same_bits`) | `tests/parity.rs` (`lynxmodel190ni_simd_paths_same_bits`, on `lynx_dsp::physmod::modal_bank` via the `lynx_model` re-exports; the port has no runtime dispatch, so `run_modes` and `run_modes_baseline` are one path and `modes_use_avx()` is false) |
| the pure logic of `ui/LynxModelEditor.cpp` (`Page`, `BarView`, `ModelRow`, knob defaults) | `src/editor.rs` |
| `lynx::banks::withPreset` / `pathOf` / `indexOfPath` / `relativeOf` for this bank | `src/banks.rs` |
| `lynx::natives::presetFolderOf` / the no-FL half of `available` | `src/catalog.rs` (`preset_folder_of`, `available_without_fl`) |

## Already ported elsewhere

`ModalBank.h` / `ModalBank.cpp` is `lynx-dsp`'s `physmod::modal_bank`
(`ModalBank`, `run_modes`, `run_modes_baseline`, `modal_energy`,
`modes_use_avx`). This crate reuses it and only re-exports the size constants.
The SSE/AVX dispatch and the `simd_paths_same_bits` test belong to that port.

`LiveChannelPitch` (`core/HostSlide.h`) is `lynx-dsp-b`'s `host_slide`, reused by
the instrument wrapper.

## Type notes

`lynx-core` has `ChannelDef`, `InstrumentKind` and `EngineParam`, and they are
used directly here. It has no `Instrument` trait yet (in the C++ that lives in
`core/Instruments.h` with the engine), so `src/instrument.rs` defines the subset
of that interface the wrapper overrides and implements it for
`LynxModelInstrument`. There is also no `SynthParams` type in `lynx-core`; the
closest real types are `EngineParam` (the parameter table) and
`ChannelDef::synth` (`SynthSettings`), and the wrapper uses `EngineParam`.

## Semantics notes

- Same float types and operation order as the C++ (`float` = `f32`,
  `double` = `f64`); the golden vectors below match the C++ renders.
- `Engine::set_table` stores a clone of the table (the C++ keeps a pointer);
  the engine never mutates a table, so behaviour is identical.
- The index sorts in `interpolate` use a faithful port of libstdc++'s
  `std::sort` (introsort: median-of-three partition, heapsort fallback,
  threshold-16 final insertion sort), so ties come out in exactly the C++ order.
  A unit test compares the order with libstdc++ 15's output on tied inputs.
- `render_reference` takes `i32` length and block, as the C++ `int`: a negative
  length renders nothing (empty output), and the block is clamped to
  1…`MAX_BLOCK`.
- `model_params::set_raw_value` stores through the C++ round trip
  `raw (normalised (raw))` (clamped to the parameter's range, stepped
  parameters snapped), and `set_value01` refuses non-finite values, as
  `ModelParams.cpp` does.
- `param_text` formats through a port of the C++ `fixed` (snprintf `%.*f`),
  including its lower-case `inf`/`nan` spellings.
- `catalog::fl_category` matches LYNX Model on the squashed name
  (`plugincatalog::squash`, ASCII alphanumerics lower-cased), so
  `lynx-model` lands in "Synth special" too; unknown names keep this
  crate's Synth/Effect fallback (the full folder tables are the
  PluginCatalog port's).
- `genpresets` tokenises on the C++ stream's whitespace set (space, tab,
  newline, vertical tab, form feed, CR) and trims the generator id with
  `trim`'s set (space, tab, CR, LF), not Unicode whitespace.
- `natives::make_channel` starts LYNX Model from LYNX's own bank's first preset;
  importing FL's user default `.fst` preset is `fl_preset` (below).

## FL `.fst` preset import

`src/fl_preset.rs` reads a channel-preset `.fst` and maps its LYNX Model state
into `ChannelDef::model_params` and the bank preset with the same sound.

The boundary is with already-ported code: the model-independent half is
`lynx-formats` (FL's chunked event reader/writer, `flp::parse_project` /
`flp_write::write_project`) and `lynx-core-d` (the Fruity Wrapper record,
`flwrapper::parse_fl_wrapper`). This crate owns the LYNX Model payload and its
mapping. The C++ has no writer for a LYNX Model `.fst` (LYNX Model is not an FL
engine), so the payload is LYNX's own: `"LYNXMODEL1"`, a `u16` count and that
many little-endian f32 bit patterns. It is accepted directly, inside a wrapper
record's state, or after FL's `"SSLF" + u32 size` prefix. Tests write a synthetic
`.fst` with FL's project writer, round-trip the exact bits, and feed truncated /
bad-magic / bad-count payloads that must be refused without panicking.
`natives::channel_from_preset_file` is the `channelFromPresetFile` entry point
(the user-default path); `make_channel` keeps the C++ behaviour of starting LYNX
Model from its bank (the C++ engine entry has no FL preset folder).

## Golden vectors

`golden_marimba_key60`, `golden_vibraphone_key72` and `golden_kalimba_key69`
compare selected samples against renders from the C++ reference
(`build-cpp/physmodrender note <out.wav> <model> <key> 0.8 0.25`, 48 kHz,
marimba/vibraphone/kalimba presets). Tolerance is `1e-8 + 1e-5 * |value|`; the
values agree to the last bits in practice.

## Golden vectors and tolerance

`tests/golden.rs` renders 61 cases and compares each with the C++ reference
(`build-cpp/physmodrender`'s engine sources, `-O3 -ffp-contract=off`; verified
against a fresh rebuild of those sources). The cases
cover all 8 bank presets at 44.1, 48 and 96 kHz; block sizes 1, 17, 32, 64, 255
and 256; velocities 0.2, 0.5, 0.8 and 1.0; strike positions 0, 0.25, 0.75 and 1
(including both ends of the kalimba tine); held and released notes; retriggers
(same key, two keys, and one starting inside a block); long held renders
(including 2 s); and ±50 and ±100 cents. Each case stores 16 decimated left-channel samples, the peak and
four segment RMS values. LYNX Model has no loop mode: the "looping" coverage is
long held notes across many blocks and repeated notes (retriggers).

Tolerance: `|got - want| <= 1e-5 + 1e-5 * |want|`.

Measured maximum absolute error per case (the `tolerance_table_is_current`
test asserts this table is current):

| case | max abs error |
| --- | --- |
| preset_marimba_48k | 4.886e-11 |
| preset_vibraphone_48k | 4.922e-10 |
| preset_xylophone_48k | 3.645e-10 |
| preset_glockenspiel_48k | 3.596e-10 |
| preset_tubularbells_48k | 4.878e-11 |
| preset_kalimba_48k | 4.797e-10 |
| preset_vibraphone_motor_48k | 2.996e-10 |
| preset_marimba_soft_48k | 4.740e-11 |
| preset_marimba_44k | 4.972e-11 |
| preset_vibraphone_44k | 4.730e-10 |
| preset_xylophone_44k | 4.695e-10 |
| preset_glockenspiel_44k | 2.036e-10 |
| preset_tubularbells_44k | 4.082e-11 |
| preset_kalimba_44k | 4.954e-10 |
| preset_vibraphone_motor_44k | 5.000e-10 |
| preset_marimba_soft_44k | 3.729e-11 |
| preset_marimba_96k | 4.797e-11 |
| preset_vibraphone_96k | 4.663e-10 |
| preset_xylophone_96k | 4.346e-10 |
| preset_glockenspiel_96k | 3.651e-10 |
| preset_tubularbells_96k | 3.699e-11 |
| preset_kalimba_96k | 4.937e-10 |
| preset_vibraphone_motor_96k | 3.829e-10 |
| preset_marimba_soft_96k | 4.865e-11 |
| block_1 | 4.506e-11 |
| block_17 | 4.689e-11 |
| block_64 | 4.689e-11 |
| block_255 | 4.689e-11 |
| block_256 | 4.689e-11 |
| vel_0.2_block_32 | 4.648e-11 |
| vel_0.2_block_256 | 4.648e-11 |
| vel_0.5_block_32 | 4.338e-11 |
| vel_0.5_block_256 | 4.338e-11 |
| vel_1.0_block_32 | 4.742e-10 |
| vel_1.0_block_256 | 4.742e-10 |
| position_0.0 | 4.989e-11 |
| position_0.25 | 4.886e-11 |
| position_0.75 | 4.830e-11 |
| position_1.0 | 2.633e-10 |
| release_0_0.05 | 5.000e-11 |
| release_0_0.15 | 5.000e-11 |
| release_1_0.05 | 1.595e-10 |
| release_1_0.15 | 2.129e-10 |
| release_5_0.05 | 4.852e-10 |
| release_5_0.15 | 4.852e-10 |
| long_marimba_64 | 4.886e-11 |
| long_kalimba_64 | 4.594e-10 |
| motor_32 | 2.534e-10 |
| retrigger_same | 4.794e-11 |
| retrigger_two_keys | 4.764e-11 |
| cents_minus | 4.681e-11 |
| cents_plus | 4.730e-11 |
| xylo_soft_pos | 4.856e-12 |
| xylo_hard_pos | 8.342e-11 |
| block_32 | 4.936e-12 |
| long_marimba_2s | 4.516e-12 |
| retrigger_offblock | 4.306e-12 |
| kalimba_position_0.0 | 4.430e-11 |
| kalimba_position_1.0 | 3.419e-11 |
| cents_minus_100 | 4.764e-12 |
| cents_plus_100 | 4.905e-11 |

## Fuzz-style damage tests

`tests/fuzz.rs` feeds the LPM parser every truncation of each of the six
built-in tables, header counts that point past the end, bad magic and trailing
garbage, 500 random byte flips on two tables (marimba and kalimba) and random
noise behind the `LPM1` magic. It does the same to the `.fst` payload: every
truncation, bad counts (0, 12, 1000, 65535), 500 byte flips and random bytes as
both a payload and a whole `.fst`; sampled truncations and 300 byte flips of a
whole written `.fst` (a cut trailing chunk may still parse, but then the
channel's parameter state must be full-size); every truncation and byte flips
of the plugin state in each of its three forms (direct payload, Fruity Wrapper
record, `SSLF` prefix), plus `SSLF` sizes that disagree with the blob. Every
damaged payload must be refused (a flip that only changes a value may still
parse) and none may panic.

## Test changes for speed

The test helper `partial` advances the DFT phasor by complex rotation instead
of calling `std::polar` per sample. It is the same sum, and the property tests'
tolerances are unaffected; this keeps the full suite at ~1.3 s in a debug build.
