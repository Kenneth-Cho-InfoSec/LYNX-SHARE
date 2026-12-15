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

### `dawproject_files` (`Imp::locateFile`'s external-file lookup)

- `external_file_candidates`: the C++ order - the saved relocation, the path itself, the path under
  the project (when relative), then the bare file name under the project.
- `locate_external_file`: the first candidate that exists, with the C++'s "relocated" flag only for
  the bare name (and only when it differs from the path).
- `FileResolver::resolve`: `resolveFile`'s once-per-path cache (`"x|"` / `"e|"` + path), the embedded
  file saved through the caller's `save_embedded` (or a `notReproduced` note), and `FileReport`
  (`missing_samples`, `relocated_samples`, `missing_files` with their users, `relocated_files`).
  `add_missing_file` is `MissingFiles.cpp`'s path-keyed list. The ZIP extraction itself stays at the
  caller (`Imp::embedded`).
- `embedded_file`: `Imp::embedded`'s pure part over `lynx_formats::zip::Reader` - an entry by its full
  name (an existing empty entry is not missing), or a `notReproduced` note naming the file kind and
  path when it is missing or unreadable. The caller still owns the ZIP bytes.
- `import_daw_project_with_files`: the whole real import
  (`lynx_formats::dawproject::import_daw_project_into`) with every sample's `<File path external>`
  reference resolved through the resolver: external files by relocation / project folder / bare name,
  embedded ones read from the ZIP and saved; an unresolved sample keeps no path and no data (the
  C++ channel has no sample). Missing / relocated counters go into the returned `FileReport` and the
  `FlpImportReport`.

### `dawproject_helpers` (the rest of `DawProject.cpp`'s anonymous namespace)

- `ticks_of`, `number_of` (strtod's prefix read, decimal and hexadecimal floats), `num`, `flag`,
  `has_word`, `file_stem`, `lin_value`, `num_text` (std::to_chars' shortest round-trip text, fixed or
  scientific), `bool_text`, `depth_of` (a Playlist row's folder depth).
- `Node`: the XML writer tree (attributes in order, two-space indents, text and children).
- `finish_tempo` (`Imp::finishTempo`): the sorted marker inputs (glide from the previous point),
  the single-at-beat-0 tempo, the out-of-range note, and the markers' row (a new `Tempo` row appended
  when the project named none). `MIN_TEMPO` / `MAX_TEMPO` are `core/Song.h`'s 10 … 522.
- `read_metadata` (`Imp::readMetadata`): the kept `metadata.xml` fields plus the not-reproduced
  `Project info: …` notes for Album / OriginalArtist / Composer / Songwriter / Producer / Arranger /
  Year / Copyright when non-empty (the field copy itself is already in `lynx-formats::dawproject`).
- `unique_file_name` (`Exp::uniqueName`): sanitised archive entry names with `-2`, `-3`, … suffixes.

### `dawproject_windows` (`Imp`'s timeline geometry in `DawProject.cpp`)

- `Win` / `Scope` with `to_beats` / `span_beats` (seconds follow the tempo map at the top level,
  the project tempo inside a clip).
- `expand_clip_wins` (`readClip`): a clip's windows crossed with its loop passes, the clip's fades
  at the played head/tail, a parent window's fade where the window cut the content, mute/name/colour.
- `point_through_wins` (`readPoints`): the first window holding a beat, shifted by its offset.
- `notes_bounds` / `pattern_clip_geometries` (`readNotes`) and `audio_clip_geometries` with
  `clean_warp_marks` / `warp_content_end` (`readAudio`): bounds, negative-start trims, the fractional
  sample offset, fades clamped into the clip, and the warp-mark cleaning (non-advancing marks drop,
  `b0` shift, `(0,0)` anchor, end extension at the last slope).
- `Law` / `LawTarget` / `map_value` (`mapValue`): fader, pan, tempo and range laws; plus
  `signature_initial` and `finish_signatures` (the rest of `finishSignatures`: the song meter a
  qualifying beat-0 point sets, and the clamped markers the other points become).
- `vst2_id_of` (in `dawproject_ext.rs`, `pluginOf`): a VST2 `deviceID` as a whole `strtoll` number
  (decimal, hex only for an exact `0x` prefix, saturating), else a 4-character four-CC. The foreign
  plug-in scan now uses it instead of a plain decimal parse.
- `plugin_state_of` / `plugin_of` (`Imp::stateOf` / `Imp::pluginOf`): a device's state file converted
  to FL's record (`.vstpreset` → FL VST3 record, supplying a missing class id unless the file's is zero;
  `.fxp` / `.fxb` → FL VST2 record, a program chunk noted, the id taken from the file when the XML has
  none; a CLAP stream kept raw), with external states noted and dropped. `ForeignPlugin` gained the
  `state` field and a `None` format.
- `plugin_device_state` / `plugin_device_parameters` (`Exp::pluginDevice`): the export switch back
  (tag, deviceID text, extension — a program/parameter `.fxp` vs a bank `.fxb` — and the converted
  state bytes, noted when a state cannot be carried over), and the automated-index → `parameterID`
  mapping through FL record 4 slots.
- `append_vst3_param_slots` / `device_parameters` (`Imp::deviceParameters`): a device's listed
  parameters as range-law targets (channel or effect slot; a BoolParameter forced to 0..1; the C++
  default name), the explained list (no parameterID, device on/off), and for a VST3 the ParamIDs
  appended to its state as FL record 4 with targets addressed by slot index.

### `plugin_presets` (`PluginPresets.cpp`)

- `Preset` with `to_text` / `from_text` (LYNX's `.lynxpreset`), `folder_name_for`.
- `FxProgram`, `FxFile` (`FxKind`), `parse_fx` / `write_fx` (VST2 `.fxp` / `.fxb`), `four_cc`.

### `dawproject_package` (the parts the model boundary drops)

- `DawProjectExtras` with `read` / `inject` / `to_archive`.
- `colour_of` (`#rrggbb` as `0xFFRRGGBB`, exactly the C++ read: no trim, hex digits only).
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
  `Arrangement`. Injected before `<LynxExtras>`, so the project's own `<Arrangement>` is the one
  found, never LYNX's extras arrangement.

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
`LynxExtras` element, plus the DAWproject helper edge cases (strtod prefixes including hexadecimal
floats checked bit-for-bit against C strtod over 50,000 generated strings, to_chars number text
checked against the C++ build over 199,902 doubles, special characters and unicode, empty
attributes, 400-level nesting, malformed XML) and the colour text / hex parse edges.
`cargo test -p lynx-formats-e` is green (77 tests: 73 unit + golden laws + tempo-map oracle + windows oracle + DAWproject parity). The unit tests added since include `plugin_of` / `device_parameters` / `plugin_device_state` (the `plugin_state_files` and handmade cases), `finish_tempo` / `read_metadata` / `unique_file_name`, and `finish_signatures`.
The parity test exports a saved `MemoryProject`, injects LYNX's extras (VCA, alternate arrangement, pattern blocks, song loop, tempo / meter automation), reads them back and imports the project: the model's title, artist, tempo, track, pattern notes, clip and marker survive. It found that tempo automation injected after `<LynxExtras>` landed in LYNX's extras `<Arrangement>` instead of the project's; injection is now ordered before the extension element.
The external-file lookup and report follow `DawProject190jfTests.inc`: an embedded file is saved under
its bare name (or noted when there is nowhere to save it), a relative file found under the project is
not counted as relocated, a missing one is listed once with every user, and a saved relocation is tried
first; the embedded extraction reads its entry from the project ZIP and notes only a missing one. A
whole import is checked end to end on a one-clip container: embedded saved, external found under the
project, missing left without path / data and reported, and a saved relocation.
The window geometry is checked against `DawProject190jfTests.inc`'s handmade looped clip (the four
passes' start/length/offset ticks), its units (the `mapValue` laws) and the `finishSignatures` 7/8
initial point, plus computed cases for the warp cleaning and the audio/pattern clip trims.
- `TempoMap` is checked bit-for-bit against the C++ oracle: a g++ harness includes the `TempoMap`
  struct sliced verbatim from `src/core/DawProject.cpp` and the `TempoAutomation` import loop, runs
  1,500 random tempo maps per operation through `secondsAt`, `beatAt`, `secondsOfSegment` and
  `from_points`, and `tests/tempo_map_oracle.rs` compares every f64 bit against
  `tests/data/tempo_map_oracle_vectors.txt`.
- The `dawproject_windows` laws are checked the same way against
  `tests/data/dawproject_windows_oracle_vectors.txt` (9,800 cases: scope conversion, clip-window
  expansion, point windows, notes bounds/pattern geometry, warp cleaning, audio geometry,
  `mapValue`, signature rule), compared bit-for-bit by `tests/windows_oracle.rs`.
- All three vector files are committed with their generator: `tests/oracle/generate.sh` slices the
  structs and one-line laws verbatim from the C++ tree at generation time (Imp bodies that need
  Song types are transcribed in the harnesses, citing C++ lines), drives cases from a fixed-seed
  splitmix64 (golden laws: a fixed 257-point grid), and prints exact bits. Re-run it after any
  C++ change to these helpers; see `tests/oracle/README.md`. Verified byte-reproducible (two runs,
  identical hashes).
- The `effect_laws` are checked bit-for-bit against the C++: `tests/oracle/golden_laws.cpp` prints
  every Crest / Sentry / Facet / EQ8 law over a dense 257-point sweep into `tests/golden_laws.txt`
  (63 laws), with each law sliced verbatim from `DynamicsSuite.cpp`, `FacetEq.cpp`,
  `AlsDevices.cpp` / `AlsDevicesLot2.cpp` into its real namespace (no prebuilt archive linked),
  and `tests/golden_laws.rs` compares every value's exact bits. Regeneration is byte-identical to
  the committed table.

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
  laws of every LYNX device, and wiring the plug-in state files / device parameters (ported here as
  `plugin_of` / `device_parameters`) onto their devices in the model import.
- `lynx-core-d` is edited concurrently: it broke twice and was fixed again during this work. The
  dependency is kept, but a later change there can break this crate's build.
- Blocker (cross-crate, `lynx-core-d::flwrapper::write_fl_vst2_state`): the writer always emits
  version −9, so a −6 program-chunk state built by `fl_vst2_state_from_fx` re-reads as a bank chunk
  and `plugin_device_state` exports it as `.fxb` instead of the C++ `.fxp`. Owning module:
  `lynx-core_d::flwrapper` (write the state's own version, as C++ `writeFlVst2State` does). The
  export test hand-builds a −6 record to cover the `.fxp` branch meanwhile.
- Dependencies were also broken transiently during this work by concurrent edits in `lynx-core`
  (e.g. `meters.rs`, `zlibpack.rs`) and `lynx-dsp` (`api560.rs`); each was fixed by its owner and
  the crate was re-verified green afterwards. No cross-crate edits were made.
