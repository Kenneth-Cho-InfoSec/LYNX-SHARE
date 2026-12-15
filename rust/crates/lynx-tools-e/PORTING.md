# lynx-tools-e

Developer and benchmark tools from `tools/`. The crate starts from `lynx-formats`, `lynx-engine` and
`lynx-dsp` and adds the engine crate a ported tool needs (`lynx-dsp-b`, `lynx-physmod`).

## Ported here

| Tool | Source | Engine crate | Notes |
|------|--------|--------------|-------|
| `recbench` | `tools/recbench.cpp` | `lynx-engine` (`take_recording`) | The recording path without an audio device: `TakeStream` + `WavTakeWriter`. Same CLI, `RESULT` line layout and exit codes. |
| `morphinerender` | `tools/morphinerender.cpp` | `lynx-dsp-b` (`morphine`) | Same CLI, output and exit codes. Parity test runs against `build-cpp/morphinerender` (made by `scripts/build-oracles.sh`; the tool has no CMake target). |
| `bassdrumrender` | `tools/bassdrumrender.cpp` | `lynx-dsp-f` (`bass_drum`) | Same CLI, output and exit codes. Reads `sounddata` and `Noise Samples/` from the BassDrum folder as the C++ engine does. Parity test runs against `build-cpp/bassdrumrender` (made by `scripts/build-oracles.sh`). |
| `physmodrender` | `tools/physmodrender.cpp` | `lynx-physmod` (`lynx_model`) | `note`, `notes`, `bench`, `info`. Same CLI, output and exit codes. The port has no runtime CPU dispatch, so `--cpu` is accepted and ignored and the bench reports the `SSE` path; the engine's memory footprint differs with the Rust struct layout. |
| `fxfuzz` | `tools/fxfuzz.cpp` | `effect_registry` (ported effect engines) | Same CLI shape and exit codes. Fuzzes every kind the registry can build (default slot), with the editor read-outs, the parametric-EQ order/width/response graph, the same per-param/random sweeps and the state-controls loop (`StateParams` tables from `lynx-pluginmodel`: write, read, text and `acceptState`). The `fuzz111::drive` helper and its extreme-parameter / unusual-rate checks come from `tests/CrashFuzzTests111.inc`; `--replay` uses the C++ `sscanf(" [%d]=%f%n")` parser. `.fst`/`.flp` directory sources are read when present; effect kinds without an engine are reported as unavailable. |
| `fxrender` | `tools/fxrender.cpp` | `effect_registry` + `lynx-effect-registry` + `lynx-core-e` (`plugin_substitutes`) | Same CLI, WAV I/O (16/24/32-bit PCM, 32-bit float, mono/stereo), `--set`, `--text`, `--list`, `--dump`, `--rate`, `--block`, `--settle`, `--settlesong`, `--songpos`, `--ticks`, `--slotmix`, `--sub`, and exit codes. `--ff` (`FabFilterStates`) reports unavailable because that module is not ported in this crate's dependency set. |
| `wavetravellerrender` | `tools/wavetravellerrender.cpp` | `lynx-ui-k` (`wave_traveller`) | Same CLI, planar float sample input, `WT_DUMP`, event parsing and interleaved stereo float output. Parity test runs against `build-cpp/wavetravellerrender` (made by `scripts/build-oracles.sh`). |
| `bankaudit` | `tools/bankaudit.cpp` | `lynx-pluginmodel` (`bankstates::channel_for`) + `lynx-dsp-f` (`fruit_kick`, `drumaxx`, `drum_synth_live` instruments) | Same CLI, exit codes, report lines and WAV dump. The pure logic (`src/bankaudit.rs`: presets parsing, note scheduling, figures, WAV bytes) keeps the C++ operation order; the binary renders fruitkick, drumaxx and drumsynth through their ported `Instrument`s. Plucked, drumpad and sakura have no `Instrument` port yet and are reported unavailable on stderr (counted bad), like `fxrender --ff`. Fruitkick, drumaxx and drumsynth lines are pinned to the C++ oracle's output on the same presets in `tests/bankaudit.rs`. |

Timing, instruction counts, CPU path and memory footprint are measurements, so the parity tests compare the
deterministic fields (and the rendered WAV / float output byte for byte), not the timings.

Tests: `tests/recbench.rs`, `tests/recbench_parity.rs`, `tests/morphinerender.rs`, `tests/bassdrumrender.rs`,
`tests/physmodrender.rs`, `tests/physmodrender_parity.rs`, `tests/fxfuzz.rs`, `tests/fxrender.rs`,
`tests/wavetravellerrender.rs`, `tests/bankaudit.rs` (plus the module tests in `src/bankaudit.rs`).

`scripts/build-oracles.sh` builds the C++ oracle binaries of the tools without a CMake target
(`morphinerender`, `bassdrumrender`, `wavetravellerrender`) against `build-cpp/liblynx_core.a`, so their parity
tests run instead of being skipped. `blocked.md` groups the remaining tools by missing module and owning crate.

## Already ported elsewhere

| Tool | Crate |
|------|-------|
| `flpdump` | `lynx-tools` (with a C++ parity test) |
| `comparewav` | `lynx-tools` |
| `drumaxxrender` | `lynx-tools` |
| `fruitkickrender` | `lynx-tools` |
| `gmsrender` | `lynx-tools` |
| `modrender` | `lynx-tools` |
| `toxicrender` | `lynx-tools` |
| `oggdecode` | `lynx-tools-d` |
| `poizonerender` | `lynx-tools-d` |

## Blocked

Each row names the C++ module (or the part of it) the tool needs that is not ported in any crate yet.
Where a module is partly ported, the missing part is named.

### Re-checked this round

| Tool | Missing module |
|------|----------------|
| `flkeysrender` | `lynx-core-d::flkeys` is only the model side (state, `.wti`, WAV info, channel import). The DSP half of `src/core/FlKeys.cpp` - `flkeys::buildWavetable` and `flkeys::renderReference` - is not ported anywhere. |
| `modrender` | `lynx-xmp` has the module model and the XM loader only; the libxmp player and mixer (`xmp_start_player` / `xmp_play_frame` / `xmp_get_frame_info`) are not ported. |
| `bankaudit` | `core/BankStates.h`, `core/Instruments.h` (not ported). |
| `drumaxxrender` | `lynx-dsp-f::drumaxx` has the state and parameter access only; its render engine and `render_reference` are not ported. |
| `fxfuzz` | `core/Effects.h`'s factory (`makeEffect` / `makeEffectSlot`), `core/FlEffects.h`'s editor helpers (`formatEffectParam`, `plugui::*`, `peq::*`), `effectFromFlPreset` (`core/StateParams` is ported in `lynx-pluginmodel`). |
| `genfuzz` | `core/NativeEngines` (the FL engine collection), `core/RackRenderer` (only its mixer-matrix slice is ported). |
| `perfbench` | `core/RackRenderer` (only the mixer-matrix slice exists), `core/DemoSongs`, `core/LatencyTransport`, `core/LoadTrace`, `core/Meters`, `core/PerfProjects`, `core/ShowcaseSong`, `core/SynthPresets`, `core/TrackStates`. |

### Benchmarks

| Tool | Missing module |
|------|----------------|
| `nativebench` | `core/RackRenderer`, `core/NativeEngines`, `core/Instruments`, `core/SynthPresets` |

### Render tools

| Tool | Missing module |
|------|----------------|
| `alsrender` | `core/RackRenderer` (only the mixer-matrix slice is ported) |
| `bankrender` | `core/Dx10`, `core/Harmless`, `core/LynxBanks`, `core/SimSynth`, `core/PoiZone`, `core/Toxic` |
| `distructorrender` | `core/DistructorFx` |
| `dwrender` | `core/DirectWave` |
| `dx10render` | `core/Dx10` |
| `fdelayrender` | `core/FruityDelay` |
| `fruitkickrender` | `core/FruitKick` |
| `gmsrender` | `core/Gms` |
| `granulizerrender` | `core/Granulizer`, `core/FlAutoSlicer` |
| `harmorrender` | `core/Harmor`, `core/HarmorResynth`, `core/HarmlessFx` |
| `keplerrender` | `core/Kepler` |
| `minisynthrender` | `core/MiniSynth` (`lynx-plugin-d` has only the bank presets) |
| `ogunrender` | `core/Ogun` |
| `renderwav` | `core/RackRenderer` (only the mixer-matrix slice exists), `core/PluginSubstitutes`, `core/ExportOptions` |
| `simsynthrender` | `core/SimSynth` |
| `slayerrender` | `core/Slayer` |
| `tbassrender` | `core/TransistorBass` |
| `threeoscrender` | `core/ThreeOsc` |
| `toxicrender` | `core/Toxic` |
| `vocodexrender` | `core/Vocodex` |
| `wavetravellerrender` | `core/WaveTraveller` |

### Audits, fuzzers and other developer tools

| Tool | Missing module |
|------|----------------|
| `ctlaudit` | `core/NativeEngines`, `tools/CtlAudit.h` |
| `ctlwake` | `core/NativeEngines`, `tools/CtlWake.h` |
| `fxaudit` | `core/NativeEngines`, `tools/FxAudit.h` |
| `jsfx_ref` | the external `ysfx` host library (built from `third_party/ysfx`); `lynx-dsp-c` / `lynx-engine-f` have the JSFX host model but no script interpreter. |
| `loop_accuracy` | `core/KeyFollow` (nothing), `core/LoopAnalysis` and `core/TempoDetect` are ported in other crates |
| `lynxtunelab` | `core/VocalPitch`, the full `core/LynxTune` engine |
| `newtonelab` | `core/NewtoneFx`, `core/Instruments` |
| `plugexporttest` | `core/RackRenderer`, `core/LynxBanks`, `core/ModelParams`, `engine/ClapFormat`, `engine/ProjectFile`, `plugin/ExportProcessor` |
