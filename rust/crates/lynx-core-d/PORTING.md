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
| `FpcEnvelope.{h,cpp}` (+ the envelope `Curve` of `FlCurves.inc`) | `fpc_envelope.rs` | FPC pad volume/pan envelope playback: tick/scale laws, start/step/release state machine, sustain lift, loop hold, `trace`; modes 0–12 segment shapes |
| `VoltageController.{h,cpp}` (model) | `voltage.rs` | Fruity Voltage Controller settings parse (v1–v3) / write (v3), offset/scale/range/pitch laws, FL parameter accessors and names |
| `NewtoneFx.cpp` `LXNT` native track | `newtone.rs` (`write_native` / `parse_native` / `track_of`) | LYNX's native Newtone track format, layouts 1–5, version selection (3 plain, 4 with engine/modulation, 5 fine-split), down-version writes |
| `EmphasisFx.{h,cpp}` + `EmphasizerFx.{h,cpp}` (front ends) | `emphasis.rs` (+ `emphasis::emphasizer`) | Emphasis (v1–10) and Emphasizer (v1–2) state parse, `toParams`/`rawValue`, engine values (incl. the volume-curve ceiling/output law, bit-exact) and parameter texts; wired into `effect_from_fl` (an unreadable Emphasis state keeps the limiter approximation) |
| `FlExtraFx.{h,cpp}` (pure part) | `flextra.rs` (`mute2` / `bigclock` / `tuner` / `htmlnotebook`) | Fruity Mute 2 switch/channel laws, block process law and state import; Big Clock display laws and `clockText`; Tuner reference/reactivity/bass/visual laws, state import, note names; HTML NoteBook address state (`address`/`stateFor`/`isWebAddress`), its forgiving HTML page reader (`parse`: blocks/runs, entities, script/style/comment skipping) and `inertPluginNote`; Mute 2/Tuner/NoteBook wired into `effect_from_fl` |
| `FlLegacyFx.{h,cpp}` (front end) | `fllegacy.rs` | Fruity Phase Inverter / Center / Bass Boost / 7 Band EQ / Delay (v1) state parse (version ≤ 1), `toParams`/`fromParams`, parameter texts and `phaseInverterMode`; wired into `effect_from_fl` (an unreadable state keeps the generic approximation) |
| `LowLifterFl.{h,cpp}` + `FreqShifterFl.{h,cpp}` (front ends) | `lowlifter.rs` + `freqshifter.rs` | Low Lifter (version exactly 6) and Frequency Shifter (version ≤ 4) state parse, `toParams`, engine values / frequency law and parameter texts; wired into `effect_from_fl` |
| `EquoFx.{h,cpp}` (front end) | `equo.rs` | EQUO state parse (versions 3–4: targets, 9×31×3 table, knobs, send track), `toParams`/`applyParams`, send-insert accessors and parameter texts; wired into `effect_from_fl` with FL's state bytes kept in the slot |
| `ChorusFx.{h,cpp}` (front ends) | `chorus.rs` (`fruity` / `hyper` / `vintage`) | Fruity / Hyper / Vintage Chorus state parse, `toParams`/`fromParams`, parameter names/texts, Hyper instance numbering helpers and `randState`; wired into `effect_from_fl` via `chorus::from_fl` |
| `FlangusFastDist.{h,cpp}` (front ends) | `flangus.rs` (`fastdist` / `flangus` / `flanger`) | Fast Dist / Flangus / Flanger state parse, `toParams`/`fromParams`, parameter texts, Fast Dist's level law and gains; wired into `effect_from_fl` |
| `FruityPhaser.{h,cpp}` (front end) | `phaser.rs` | Fruity Phaser state parse (version < 2) / serialize, `toParams`/`fromParams`, sweep-frequency law and parameter texts; wired into `effect_from_fl` |
| `PitchShifterFl.{h,cpp}` (front end) | `pitchshifter.rs` | Pitch Shifter state parse (versions 6–7, 13 knobs + engine/detector/tempo-sync), `normalised`/`toParams`/`fromParams` and parameter texts; wired into `effect_from_fl` |
| `MultibandDelayFx.{h,cpp}` (front end) | `mbdelay.rs` | Multiband Delay state parse (versions 1–7) / serialize, `engineValue`, global `toParams`/`applyParams` and parameter texts; wired into `effect_from_fl` with FL's state bytes kept in the slot |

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
  Control Surface is in `lynx-core`.)
  (The X-Y audio `Effect` wrapper stays DSP-side; its input-curve target law is `xy::targets_with_input_curves`.)
  (The Formula Controller audio effect wrapper — clock/mouse globals — is host-side; only its
  output clamp law is ported, as `formula::effect_output`.)

## Tests

`cargo test -p lynx-core-d` runs 262 unit tests (197 before this round's
`fpc_envelope` / `voltage` / LXNT additions and the concurrent `emphasis` / `flextra` /
`fllegacy` / `lowlifter` / `freqshifter` / `equo` / `chorus` / `flangus` / `phaser` /
`pitchshifter` / `mbdelay` batches). They are derived from the matching
`tests/*Tests.inc` where one exists (`Natives142Tests.inc` FL Keys import, `FlCtl190dfTests.inc`
control menus, `Keys96Tests.inc` wrapper flags, `Feat133Tests.inc` formula language/state,
`Layer164Tests.inc`/`Dash165Tests.inc`/`PatcherXyz190ptTests.inc` X-Y controllers,
`Edison190cdTests.inc` Edison gate/state, `Ntt167Tests.inc` + `tests.cpp` `newtone_state`
Newtone/Newtime state and warp, `Visual164Tests.inc`/`Visual165Tests.inc` visualizer, `Fpc190zTests.inc` FPC pad envelopes,
`Layer164Tests.inc`/`Dash165Tests.inc` voltage controller state/params,
`FlNewt165Tests.inc`/`Natives190kjNewtoneTests.inc`/`Newtone190lmTests.inc` native `LXNT` layouts) and
otherwise from the C++ edge cases and state round-trips.
