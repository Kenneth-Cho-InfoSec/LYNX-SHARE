# Blocked tools

Every `tools/*.cpp` not yet ported, grouped by the exact module it is missing and the crate that should
own that module. Ported in `lynx-tools-e`: `recbench`, `morphinerender`, `bassdrumrender`,
`physmodrender`. Ported elsewhere: `flpdump`, `comparewav` (`lynx-tools`), `oggdecode`,
`poizonerender` (`lynx-tools-d`).

| Missing module | Tools | Owning crate |
|----------------|-------|--------------|
| `core/RackRenderer` unit graph (only the mixer-matrix slice is ported) | `alsrender`, `genfuzz`, `nativebench`, `perfbench`, `plugexporttest`, `renderwav` | `lynx-engine` |
| `core/LatencyTransport` | `perfbench` | `lynx-engine` |
| `core/TrackStates` | `perfbench` | `lynx-engine` |
| `core/DemoSongs`, `core/PerfProjects`, `core/ShowcaseSong` | `perfbench` | `lynx-core` |
| `core/NativeEngines` | `ctlaudit`, `ctlwake`, `fxaudit`, `genfuzz`, `nativebench` | `lynx-core` |
| `core/Instruments` | `bankaudit`, `nativebench`, `newtonelab` | `lynx-core` |
| `core/BankStates` | `bankaudit` | `lynx-core` |
| `core/SynthPresets` | `nativebench`, `perfbench` | `lynx-core` |
| `core/KeyFollow` | `loop_accuracy` | `lynx-core` |
| `core/LynxTune` (the full engine), `core/VocalPitch` | `lynxtunelab` | `lynx-core` + `lynx-dsp` |
| `core/NewtoneFx` | `newtonelab` | `lynx-dsp` |
| `effectFromFlPreset` | `fxfuzz` | `lynx-core` |
| `core/PluginSubstitutes` | `renderwav` | `lynx-core` |
| `core/ModelParams` | `plugexporttest` | `lynx-core` |
| `core/LynxBanks` | `bankrender`, `plugexporttest` | `lynx-core` |
| `core/ExportOptions` | `renderwav` | `lynx-core-f` (`export_options`) |
| `makeEffect` / `makeEffectSlot` (the `core/Effects` factory) | `fxfuzz` | `lynx-dsp` (`effects`) |
| `core/FlEffects` editor helpers: `formatEffectParam`, `plugui::*`, `peq::*` | `fxfuzz` | `lynx-ui-l` |
| FlKeys DSP: `buildWavetable`, `renderReference` (the model half is in `lynx-core-d`) | `flkeysrender` | `lynx-dsp` |
| Drumaxx render engine (`lynx-dsp-f::drumaxx` has state/params only) | `drumaxxrender` | `lynx-dsp-f` |
| `core/FruityDelay` | `fdelayrender` | `lynx-dsp` |
| `core/DirectWave` | `dwrender` | `lynx-dsp` |
| `core/Dx10` | `bankrender`, `dx10render` | `lynx-dsp` |
| `core/SimSynth` | `bankrender`, `simsynthrender` | `lynx-dsp` |
| `core/PoiZone` | `bankrender` | `lynx-dsp-b` (`poi_zone`; already used by `poizonerender`) |
| `core/Toxic` | `bankrender`, `toxicrender` | `lynx-dsp` |
| `core/Harmless`, `core/Harmor`, `core/HarmorResynth`, `core/HarmlessFx` | `bankrender`, `harmorrender` | `lynx-dsp` |
| `core/Ogun` | `ogunrender` | `lynx-dsp` |
| `core/Gms` | `gmsrender` | `lynx-dsp` |
| `core/Granulizer`, `core/FlAutoSlicer` | `granulizerrender` | `lynx-dsp` |
| `core/Kepler` | `keplerrender` | `lynx-dsp` |
| `core/MiniSynth` | `minisynthrender` | `lynx-dsp` |
| `core/FruitKick` | `fruitkickrender` | `lynx-dsp` |
| `core/Slayer` | `slayerrender` | `lynx-dsp` |
| `core/TransistorBass` | `tbassrender` | `lynx-dsp` |
| `core/ThreeOsc` | `threeoscrender` | `lynx-dsp` |
| `core/Vocodex` (the `fruity_vocoder` in `lynx-dsp-e` is a different plug-in) | `vocodexrender` | `lynx-dsp` |
| `core/WaveTraveller` | `wavetravellerrender` | `lynx-dsp` |
| `core/DistructorFx` | `distructorrender` | `lynx-dsp` |
| libxmp player and mixer (`xmp_start_player`, `xmp_play_frame`, frame info) | `modrender` | `lynx-xmp` |
| JSFX script interpreter (the host model exists, the `ysfx` runtime does not) | `jsfx_ref` | `lynx-dsp-c` / `lynx-engine-f` |
| `tools/CtlAudit.h`, `tools/CtlWake.h`, `tools/FxAudit.h` | `ctlaudit`, `ctlwake`, `fxaudit` | `lynx-tools` |
| `engine/ClapFormat`, `engine/ProjectFile`, `plugin/ExportProcessor` | `plugexporttest` | `lynx-platform` / `lynx-engine-host` |

## Re-checked this round

- `bassdrumrender`: unblocked by `lynx-dsp-f::bass_drum` and ported.
- `morphinerender`, `physmodrender`: already ported.
- `flkeysrender`: `lynx-core-d::flkeys` is only the model side; the DSP half is still missing.
- `modrender`: `lynx-xmp` has the module model and XM loader only, no player.
- `bankaudit`: `BankStates` and `Instruments` are still not ported.
- `drumaxxrender`: `lynx-dsp-f::drumaxx` still has no render engine.
- `fxfuzz`: `StateParams` is now in `lynx-pluginmodel`, but the effect factory and EQ/editor helpers are missing.
- `jsfx_ref`: the JSFX host model is ported, but not the script interpreter the reference tool drives.
- `loop_accuracy`: `LoopAnalysis` and `TempoDetect` exist in other crates, `KeyFollow` does not.
