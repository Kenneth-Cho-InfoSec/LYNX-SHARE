# Blocked tools

Every `tools/*.cpp` not yet ported, grouped by the exact module it is missing and the crate that should
own that module. Ported in `lynx-tools-e`: `recbench`, `morphinerender`, `bassdrumrender`,
`physmodrender`, `fxfuzz`, `fxrender`, `wavetravellerrender`, `bankaudit` (fruitkick / drumaxx /
drumsynth render; plucked / drumpad / sakura reported unavailable). Ported elsewhere: `flpdump`,
`comparewav`, `drumaxxrender`, `fruitkickrender` (`lynx-tools`), `gmsrender`, `modrender`,
`toxicrender`, `oggdecode`, `poizonerender` (`lynx-tools-d`).

| Missing module | Tools | Owning crate |
|----------------|-------|--------------|
| `core/RackRenderer` unit graph (only the mixer-matrix slice is ported) | `alsrender`, `genfuzz`, `nativebench`, `perfbench`, `plugexporttest`, `renderwav` | `lynx-engine` |
| `core/LatencyTransport` | `perfbench` | `lynx-engine` |
| `core/TrackStates` | `perfbench` | `lynx-engine` |
| `core/DemoSongs`, `core/PerfProjects`, `core/ShowcaseSong` | `perfbench` | `lynx-core` |
| `core/NativeEngines` | `ctlaudit`, `ctlwake`, `fxaudit`, `genfuzz`, `nativebench` | `lynx-core` |
| `core/Instruments` (plucked / drumpad / sakura engines) | `nativebench`, `newtonelab`, `bankaudit` (plucked/drumpad/sakura kinds; fruitkick/drumaxx/drumsynth render) | `lynx-instruments` / `lynx-engine` |
| `core/BankStates` | — (ported in `lynx-pluginmodel`; used by `bankaudit`) | `lynx-pluginmodel` |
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
| `core/FlEffects` editor helpers: `formatEffectParam` context, `plugui::*` (the `peq::*` helpers are in `lynx-effect-registry`) | `fxfuzz` | `lynx-ui-l` |
| FlKeys DSP: `buildWavetable`, `renderReference` (the model half is in `lynx-core-d`) | `flkeysrender` | `lynx-dsp` |
| `core/FruityDelay` | `fdelayrender` | `lynx-dsp` |
| `core/DirectWave` | `dwrender` | `lynx-dsp` |
| `core/Dx10` | `bankrender`, `dx10render` | `lynx-dsp` |
| `core/SimSynth` | `bankrender`, `simsynthrender` | `lynx-dsp` |
| `core/PoiZone` | `bankrender` | `lynx-dsp-b` (`poi_zone`; already used by `poizonerender`) |
| `core/Toxic` | `bankrender` | `lynx-dsp` |
| `core/Harmless`, `core/Harmor`, `core/HarmorResynth`, `core/HarmlessFx` | `bankrender`, `harmorrender` | `lynx-dsp` |
| `core/Ogun` | `ogunrender` | `lynx-dsp` |
| `core/Granulizer`, `core/FlAutoSlicer` | `granulizerrender` | `lynx-dsp` |
| `core/Kepler` | `keplerrender` | `lynx-dsp` |
| `core/MiniSynth` | `minisynthrender` | `lynx-dsp` |
| `core/Slayer` | `slayerrender` | `lynx-dsp` |
| `core/TransistorBass` | `tbassrender` | `lynx-dsp` |
| `core/ThreeOsc` | `threeoscrender` | `lynx-dsp` |
| `core/Vocodex` (the `fruity_vocoder` in `lynx-dsp-e` is a different plug-in) | `vocodexrender` | `lynx-dsp` |
| `core/DistructorFx` | `distructorrender` | `lynx-dsp` |
| JSFX script interpreter (the host model exists, the `ysfx` runtime does not) | `jsfx_ref` | `lynx-dsp-c` / `lynx-engine-f` |
| `tools/CtlAudit.h`, `tools/CtlWake.h`, `tools/FxAudit.h` | `ctlaudit`, `ctlwake`, `fxaudit` | `lynx-tools` |
| `engine/ClapFormat`, `engine/ProjectFile`, `plugin/ExportProcessor` | `plugexporttest` | `lynx-platform` / `lynx-engine-host` |

## Re-checked this round

- No tool became newly available: the recent engine-state ports are readers and parameter tables,
  not render engines (`bankaudit`'s plucked / drumpad / sakura included).
- `bassdrumrender`: unblocked by `lynx-dsp-f::bass_drum` and ported.
- `morphinerender`, `physmodrender`: already ported.
- `flkeysrender`: `lynx-core-d::flkeys` is only the model side; the DSP half is still missing.
- `modrender`, `gmsrender`, `toxicrender`: ported in `lynx-tools-d`.
- `bankaudit`: ported. Pure logic in `src/bankaudit.rs`; the binary renders fruitkick, drumaxx and
  drumsynth through their `lynx-dsp-f` `Instrument`s (lines pinned to the C++ oracle). Plucked /
  drumpad / sakura still have no `Instrument` port and are reported unavailable. Re-checked: the
  engine state that landed is model-side only (`lynx-core-d::flgenerators::sakura_params`,
  `lynx-core-d::flsynths::drumpad_params`, `lynx-dsp-f::drum_param_ranges`); no render engine exists
  in this crate's dependencies.
- `drumaxxrender`, `fruitkickrender`: the render engines are in `lynx-dsp-f` and the tools are ported in `lynx-tools`.
- `wavetravellerrender`: the engine is in `lynx-ui-k::wave_traveller`; ported here.
- `fxfuzz`: `StateParams` is now in `lynx-pluginmodel` and the EQ helpers are in `lynx-effect-registry`; the state-controls loop (write / read / text / `acceptState`) is ported, the effect factory is still missing.
- `jsfx_ref`: the JSFX host model is ported, but not the script interpreter the reference tool drives.
- `loop_accuracy`: `LoopAnalysis` and `TempoDetect` exist in other crates, `KeyFollow` does not.
