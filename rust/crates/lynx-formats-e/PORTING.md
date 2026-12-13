# Porting notes

Assigned: `src/core` `Json*`, `Xml*`, `Zip*`, `Gzip*` and the deeper `DawProject` / package handling.

## Checked first, already ported elsewhere (skipped)

- `XmlLite.cpp/.h` -> `lynx-formats::xml` (parse, Element accessors, `escape`).
- `ZipLite.cpp/.h` -> `lynx-formats::zip` (ZIP64 central directory, stored/deflated entries, CRC, writer).
- `Gzip.cpp/.h` -> `lynx-formats::gzip` + `lynx-formats::inflate` (CRC-32, decompress, stored compress).
- `DawProject.cpp` import/export -> `lynx-formats::dawproject` (model-level import/export, `is_daw_project_data`).
- `StorePackage.h` -> `lynx-platform::package`.
- `RackZip.h` -> `lynx-ui-b::rack::zip`.
- No `Json*` source exists in `src/core`, so there was nothing to port.

## Ported here

### `dawproject_ext` (the deeper `DawProject.cpp` helpers)

- `hex_bytes` / `unhex`, `float_bits` / `bits_float`, `line_escape` / `line_unescape`.
- `vst3_class_id_text` / `vst3_class_id_from_text` (via `lynx-formats::als`).
- `write_vst_preset` / `read_vst_preset` (Steinberg `.vstpreset`).
- `fl_vst3_state` / `split_fl_vst3_state` (FL's VST3 record).
- `fx_from_fl_vst2_state` / `fl_vst2_state_from_fx` (FL's VST2 record <-> `.fxp` / `.fxb`), on
  `lynx-core-d::flwrapper::{FlVst2State, parse_fl_vst2_state, write_fl_vst2_state}`.
- `pan_of_value`, `colour_text`.
- `passes_of` (a clip's loop passes).
- `TempoMap` / `TempoMapPoint` (`seconds_at`, `beat_at`, `seconds_of_segment`, `from_points` for
  `timeUnit="beats"` / `"seconds"` with hold and linear tempo ramps).
- `effect_state_text` / `effect_from_state_text` over the local `EffectState` boundary (the engine's
  `EffectSlot` and its parameter count / kind table live in other crates, so the caller passes the
  parameter count and a kind check).
- `daw_project_foreign_plugins` / `collectPlugins` over local `ForeignPlugin` / `PluginUse` boundary types.

### `plugin_presets` (`PluginPresets.cpp`)

- `Preset` with `to_text` / `from_text` (LYNX's `.lynxpreset`), `folder_name_for`.
- `FxProgram`, `FxFile` (`FxKind`), `parse_fx` / `write_fx` (VST2 `.fxp` / `.fxb`), `four_cc`.

### `dawproject_package` (the parts the model boundary drops)

- `DawProjectExtras` with `read` / `inject` / `to_archive`.
- Scenes (the clip grid): `Scene`, `SceneSlot`, `SceneClip`, nested `Lanes` track inheritance.
  A clip's slot details are kept: name, colour, content time unit, whether it loops and the Start
  marker (`playStart` inside the loop).
- Scene follow actions: `SceneFollow` (enabled, time, linked, iterations, A/B action, chances and
  jumps), read from and written to LYNX's optional `<FollowAction>` extension element.
- Audio warps: `WarpSet` / `WarpPoint`, `timeUnit` / `contentTimeUnit` (beats or seconds).
- Plug-in state files: every `plugins/…` archive entry, written back into the ZIP.
- LYNX's `<LynxExtras>` extension element keeps what DAWproject has no place for: `VcaFader`
  (name, colour, level, mute, members, parent), `ArrangementInfo` (name, loop, Pattern Blocks,
  which one is current), the current `PatternBlock`s and the `SongLoop`.
- Device mapping: `map_builtin_device` maps `Compressor` -> Crest Compressor, `Limiter` -> Apex
  Limiter, `NoiseGate` -> Sentry Gate, `Equalizer` -> Facet EQ.

### `effect_laws` (`DynamicsSuite.cpp`, `FacetEq.cpp`, `AlsDevices.cpp`)

The parameter laws (value → normalised parameter) as data, with the parameter indices:

- Crest: `STYLE`, `THRESHOLD`, `RATIO`, `ATTACK`, `RELEASE`, `AUTO_GAIN`, `OUTPUT`;
  `ratio_value`, `attack_value`, `release_value`, `style_value` (and the inverse laws).
- Sentry: `STYLE`, `THRESHOLD`, `RATIO`, `RANGE`, `ATTACK`, `RELEASE`; `attack_value`,
  `release_value` (from `AlsDevicesLot2.cpp`), `style_value`.
- Facet: band field indices (`param`), `OUTPUT_PARAM`, `POWER_PARAM0`, `PLACEMENT_PARAM0`, the
  `Shape` enum with `has_gain`, `hz_value`, `gain_value`, `q_value`, `slope_value`,
  `placement_value`, and `facet_q` (EQ Eight's Q adaptation).

`MappedDevice.normalized` is now filled for all four mapped devices: Compressor (style, voicing,
threshold, ratio, attack, release, output, auto gain), Limiter (Apex table), NoiseGate (style,
threshold, ratio, range, attack, release) and Equalizer (per band shape/freq/gain/Q/slope, power,
placement, output). Each device has its own mapping test against the C++ formulas, and
`every_mapped_device_has_a_normalized_parameter` checks that no mapped device is left empty.

### `dawproject_package` (continued)

- Tempo and time-signature automation: `TempoPoint`, `SignaturePoint` and their `timeUnit`s,
  read from `Arrangement/TempoAutomation` and `TimeSignatureAutomation` and written back inside
  `Arrangement`.

## Outside this crate: exact owning modules

These C++ DawProject features cannot be finished in `lynx-formats-e`, because the boundary type
they need is defined in another crate (which this task must not edit):

- Per-point automation interpolation / tension: the engine has them in
  `lynx-core::song::automation::AutomationPoint` (`tension`, `mode`), but
  `lynx-formats::model::AutomationLane` stores points as `(i64, f32)` and
  `lynx-formats::dawproject` reads/writes them there. Owning modules: `lynx-formats::model` and
  `lynx-formats::dawproject`; engine side `lynx-core::song::automation`.
- Clip envelopes: the engine keeps `lynx-core::song::clip::Clip::envelope` (an index, -1 = none),
  but `lynx-formats::model::ClipInfo` has no field for it and `lynx-formats::dawproject` cannot
  carry it. Owning modules: `lynx-formats::model` (`ClipInfo`) and `lynx-formats::dawproject`;
  engine side `lynx-core::song::clip`.


## Dependencies

- `lynx-core-d` provides `FlVst2State` / `parse_fl_vst2_state` / `write_fl_vst2_state`; the crate is
  edited concurrently, so its build state is checked before each delivery.
- `lynx-dsp` for `apex_limiter`'s parameter table (the only effect table ported in the workspace).


Tests are the matching checks from `tests/DawProject190jfTests.inc` (`plugin_state_files`, units,
looped clip) and `tests/PluginPresets162Tests.inc`, the law values computed from the C++ formulas,
plus round trips for every codec and for the package extras (scenes with follow actions and clip
details, warps, plug-in states, VCAs, arrangements, Pattern Blocks, song loop, tempo / time-signature
automation, device mapping), including a deterministic fixed-seed fuzz round trip of the
`LynxExtras` element. `cargo test -p lynx-formats-e` is green (28 tests).
- The `effect_laws` are checked bit-for-bit against the C++ in `build-cpp/liblynx_core.a`: a driver
  (`/tmp/law_sweep.cpp`, linked against that archive and its codec deps) prints every Crest / Sentry /
  Facet / EQ8 law over a dense 257-point sweep into `tests/golden_laws.txt` (63 laws), and
  `tests/golden_laws.rs` compares every value's exact bits. Regeneration command is in that test's header.

## Remaining work

- The Crest / Sentry / Facet DSP engines are still not ported in the Rust workspace (checked
  `lynx-dsp`, `lynx-dsp-b`, `lynx-dsp-c`, `lynx-fx`), but their parameter laws are here as data, so
  the DAWproject device mapping fills every normalised value it can compute. Only the processing
  itself is missing.
- Scene follow actions are kept through LYNX's extension element; DAWproject itself has none, and
  the launcher's runtime behaviour lives in the engine.
- Full line-by-line import/export parity remains bounded by `lynx-formats::model`. Kept here as
  extras: scenes, warps, plug-in states, VCAs, arrangements, blocks, loop and tempo / meter
  automation. Still only in the C++ side of `lynx-formats::dawproject` import (not editable from this
  crate): per-point automation interpolation / tension, clip envelopes, the exact device parameter
  laws of every LYNX device, and wiring the plug-in state files onto their devices.
- `lynx-core-d` is edited concurrently: it broke twice and was fixed again during this work. The
  dependency is kept, but a later change there can break this crate's build.
