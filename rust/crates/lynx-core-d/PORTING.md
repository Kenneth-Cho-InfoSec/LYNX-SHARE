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
| `FormulaController.cpp` (pure part) | `formula.rs` | FL formula language compiler/evaluator, `seededRand`/`tension`/`fold`/`warp`, state parse/write; wired into `effect_from_fl` |
| `XyController.cpp` (pure part) | `xy.rs` | X-Y / X-Y-Z param laws, `Mover`, FL curves, `fromFl` state import; wired into `effect_from_fl` + X-Y-Z param map |
| `EdisonFx.cpp` (pure part) | `edison.rs` | Record-mode `Gate`, param laws/text, FL state parse (WAV offset, switches, noise threshold) -> `toParams`; wired into `effect_from_fl` |
| `NewtoneFx.cpp` (FL state part) | `newtone.rs` | Newtone/Newtime FL state records, project-XML tracks/notes parse, `edited` laws, slave param/text, Newtime warp map (`LXNW` + `warpFromTrack`) and beat-grid snap; wired into `effect_from_fl` |
| `VisualFx.cpp` (conversion + analysis part) | `visualfx.rs` | Wave Candy param laws + FL mode import, Fruity dB Meter / Spectroman views, Visualizer knob text, scene text format + shader-layer tables + built-in `presets()` list, ZGameEditor INI -> scene mapping; wired into `effect_from_fl`; `analysis` FFT / spectrum dB / log bands / trigger point / meter ballistics (peak, PPM, RMS, VU, BS.1770 LUFS) |
| `Effects.cpp` (`EffectInfo` tables) | `effectinfo.rs` | Every kind's name + parameter names/defaults, hidden-parameter slot overrides; `make_effect_slot` now fills defaults (plus Patcher wire, Visualizer default scene) as C++ `makeEffectSlot` does |

`FlCurve` was already in `lynx-core`.

## Left out on purpose

- **Audio engines / DSP** (kept in the DSP crates): FL Keys' wavetable build, instrument and reference
  renderer; the synth engines; every effect's `process()`.
- `FlKeys`' `buildWavetable`, `toFileSamples`, `makeFlKeysInstrument` and `renderReference`.
- Gross Beat's factory slot bank bytes on a fresh slot. The bank is procedural in the C++
  (`grossbeat::factoryState` built from envelope shapes, then `writeState` + LXGB `pack`), and the
  whole Gross Beat state model is already ported in `lynx-engine-g` (`factory_state` /
  `factory_container`); this crate cannot depend upward on the engine crate without duplicating that
  model, so a fresh Gross Beat slot's bank stays empty here and the engine fills it
  (`editable_state` falls back to the factory bank).
- The visualizer's tap and drawing (DSP/UI-side); its analysis laws are ported (`visualfx::analysis`).
  (Edison's and Newtone/Newtime's audio Processor/engine and the Newtone editor tools/analysis stay DSP-side;
  only their pure gate/params/state are ported, in `edison.rs` / `newtone.rs` / `visualfx.rs`.
  Control Surface is in `lynx-core`. Newtone's native `LXNT` track format is not ported here.)
  (The X-Y audio `Effect` wrapper stays DSP-side; its input-curve target law is `xy::targets_with_input_curves`.)
  (The Formula Controller audio effect wrapper — clock/mouse globals — is host-side; only its
  output clamp law is ported, as `formula::effect_output`.)

## Tests

`cargo test -p lynx-core-d` runs 197 unit tests. They are derived from the matching
`tests/*Tests.inc` where one exists (`Natives142Tests.inc` FL Keys import, `FlCtl190dfTests.inc`
control menus, `Keys96Tests.inc` wrapper flags, `Feat133Tests.inc` formula language/state,
`Layer164Tests.inc`/`Dash165Tests.inc`/`PatcherXyz190ptTests.inc` X-Y controllers,
`Edison190cdTests.inc` Edison gate/state, `Ntt167Tests.inc` + `tests.cpp` `newtone_state`
Newtone/Newtime state and warp, `Visual164Tests.inc`/`Visual165Tests.inc` visualizer) and
otherwise from the C++ edge cases and state round-trips.
