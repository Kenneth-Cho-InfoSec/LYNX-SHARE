# lynx-core-d

Port of FL instrument / effect parameter and model sources from `src/core` that were not already in
`lynx-core`. The DSP engines stay in the DSP crates.

## Ported

| C++ source | Rust module | Notes |
|---|---|---|
| `FlWrapper.cpp` | `flwrapper.rs` | Wrapper records, VST3 split / parameter slots, VST2 state read/write, Processing › Connections, wrapper options, preset lookup |
| `FlPluginDb.cpp` | `flplugindb.rs` | `.nfo` / `.fst` database, matching, plugin folders, start-up cache, sample relocation. Uses `lynx-formats`' `.flp` reader |
| `FlpImport.h` path part | `flpaths.rs` | `FlPathRoots`, `resolveFlPath`, case-insensitive POSIX path lookup |
| `FlPatcher.cpp` | `flpatcher.rs` | Full graph: nodes, ports, cables, serial chain, parallel branches, series/parallel audio reduction, MIDI pin ports |
| `FlControlMenus.h` | `flcontrolmenus.rs` + `flvoice.rs` | Multilink menu, sample history, `.CHENV` presets, sampler FL-voice page, spare state |
| `FlKeys.cpp` (model) | `flkeys.rs` | State read/write, knob ranges, wavetable table encode/decode, `.wti` parser, WAV info, channel import |
| `FlSynths.cpp` | `flsynths.rs` | Harmless, Fruit Kick, MiniSynth and DX10 state -> synth settings; Love Philter state parser and map evaluation (from `FlSytrus.cpp`) |
| `FlEffects.cpp` (model) | `fl_effects.rs` | Parameter laws, plugin-name table, effect conversions (incl. `maximus_exact`, `soundgoodizer_exact`, `effect_from_fl_preset`, `effect_from_fl_with_data`, `fruity_limiter_compressor`, `love_philter_effects`), PEQ laws, parameter maps, controller constants, Patcher branch heads, plugin preset lists |
| `DistructorFx.cpp` (state/model) | `distructor.rs` | Distructor state parse/serialize, blob pack/unpack, impulses used, parameter mapping |
| `HlFx.cpp` (model) | `hlfx.rs` | Maximus v1..v3 state layout, preset/curve/envelope model |
| `FlGenerators.cpp` (model) | `flgenerators.rs` | GMS, Ogun, Sakura, Kepler, PoiZone, BassDrum, Toxic, Morphine state -> synth settings |
| `FlSytrus.cpp` (model) | `flsytrus.rs` | Sytrus and Harmor state -> synth settings |
| `ParametricEqFl.cpp` / `ParametricEqLinear.cpp` (parse/model) | `fl_exact::peqfl` | PEQ 2 / PEQ 1 state, linear-phase options, FL values -> slot parameters |
| `FruityDynamics.cpp` (parse/model) | `fl_exact::fldyn` | Limiter / Compressor state, ranges, slot parameters |
| `FruityShapers.cpp` (parse/model) | `fl_exact::flshape` | Soft Clipper, WaveShaper state read/write and parameters |
| `FruityFilters.cpp` (parse/model) | `fl_exact::flfilter` | Fast LP, Free Filter, Filter state and parameters |
| `FruityBasicFx.cpp` (parse/model) | `fl_exact::flbasic` | PanOMatic, Balance, Send, Blood Overdrive; send-span helpers |
| `FruityDelay.cpp` (parse/model) | `fl_exact::fldelay` | Delay 2 / Delay 3 state, ranges and parameters |
| `StereoFx.cpp` (parse/model) | `fl_exact::stereofx` | Stereo Shaper, Stereo Enhancer, Transient Processor, Spreader |
| `FrequencySplitter.cpp` (parse/model) | `fl_exact::fsplit` | State, engine parameters, bus use |
| `Vocodex.cpp` (state/model) | `fl_exact::vocodex` | Version, 13 maps, controls and options, control ranges, slot parameters |
| `HardcoreFx.cpp` (state/model) | `fl_exact::hardcore` | SSLF / 1RCH state, raw values, preset name, slot mapping |
| `MaximusFx.cpp` (container) | `fl_exact::maximusfx` | `Blob` pack/unpack |
| `Fpc.cpp` (support) | `fpc.rs` | FPC kit read/write, empty kit, UTF-16 text helpers |
| `FlSamplers.cpp` | `flsamplers.rs` | FPC pads, DirectWave program, Fruity Slicer / Slicex, FL Keys zones and WAV helpers |

`FlCurve` was already in `lynx-core`.

## Left out on purpose

- **Audio engines / DSP** (kept in the DSP crates): FL Keys' wavetable build, instrument and reference
  renderer; the synth engines; every effect's `process()`.
- `FlKeys`' `buildWavetable`, `toFileSamples`, `makeFlKeysInstrument` and `renderReference`.
- Full per-effect default parameter tables (`EffectInfo` in `Effects.cpp`): `make_effect_slot` gives
  the slot's kind with zeroed parameters.
- `FlEffects.cpp`'s Newtone / Newtime / Edison / Control Surface / X-Y / visualizer conversions and
  the Formula Controller state parser.

## Tests

`cargo test -p lynx-core-d` runs 109 unit tests. They are derived from the matching
`tests/*Tests.inc` where one exists (`Natives142Tests.inc` FL Keys import, `FlCtl190dfTests.inc`
control menus, `Keys96Tests.inc` wrapper flags) and otherwise from the C++ edge cases and state
round-trips.
