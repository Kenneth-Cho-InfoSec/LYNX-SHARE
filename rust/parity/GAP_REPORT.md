# Parity gap report

4682 C++ tests: **2092 matched**, **2590 unmatched** across **712 files**.

Rust path: **1532** cases have an accepted module, **121** only a suggestion, **937** none.

Areas come from the crate the triage points at (accepted first, then the best
suggestion). When there is no crate, the area comes from the C++ sources the test
file includes. `unmapped` means neither named an area. Regenerate with
`cargo run -p lynx-parity -- gap --rust-tests <cargo-test-list>`.

## By area

| Area | Files | Unmatched | Rust path exists | Suggested only | No path |
| --- | ---: | ---: | ---: | ---: | ---: |
| `core` | 291 | 1018 | 258 | 3 | 757 |
| `ui` | 128 | 429 | 401 | 27 | 1 |
| `dsp` | 73 | 265 | 259 | 6 | 0 |
| `engine` | 30 | 107 | 100 | 7 | 0 |
| `formats` | 35 | 116 | 115 | 0 | 1 |
| `plugin` | 28 | 111 | 69 | 42 | 0 |
| `bridge` | 13 | 43 | 35 | 8 | 0 |
| `platform` | 47 | 154 | 126 | 28 | 0 |
| `other` | 12 | 173 | 169 | 0 | 4 |
| `unmapped` | 55 | 174 | 0 | 0 | 174 |
| **total** | **712** | **2590** | **1532** | **121** | **937** |

## By test-file prefix

Top 20 `(prefix, area)` pairs by unmatched cases.

| Prefix | Area | Files | Unmatched |
| --- | --- | ---: | ---: |
| `Parity` | `core` | 65 | 246 |
| `FxAudit` | `other` | 1 | 120 |
| `Rea` | `core` | 14 | 76 |
| `Parity` | `unmapped` | 19 | 69 |
| `Issues` | `core` | 16 | 48 |
| `FlmImport` | `formats` | 13 | 36 |
| `Details` | `ui` | 14 | 35 |
| `Helix` | `plugin` | 5 | 34 |
| `Rea` | `unmapped` | 6 | 25 |
| `Issue` | `unmapped` | 10 | 24 |
| `Issue` | `core` | 9 | 24 |
| `Slicex` | `core` | 7 | 24 |
| `Rec` | `core` | 5 | 24 |
| `Vfx` | `dsp` | 2 | 23 |
| `Rack` | `engine` | 4 | 22 |
| `Q` | `core` | 5 | 21 |
| `AlsDevices` | `formats` | 5 | 20 |
| `Tracker` | `ui` | 3 | 18 |
| `MidiTools` | `core` | 4 | 17 |
| `Tune` | `other` | 4 | 17 |

## Top 30 case files

| # | File | Unmatched | Area | Rust path | Target |
| ---: | --- | ---: | --- | --- | --- |
| 1 | `FxAudit173dTests.inc` | 120 | `other` | exists | `lynx-tools/fx_audit` |
| 2 | `WorkflowP2Tests.inc` | 17 | `core` | none | - |
| 3 | `Vfx164Tests.inc` | 14 | `dsp` | exists | `lynx-dsp-c/vfx` |
| 4 | `CtlWake173dTests.inc` | 13 | `other` | exists | `lynx-tools/ctl_wake` |
| 5 | `Layer164Tests.inc` | 13 | `ui` | exists | `lynx-ui-r/layer` |
| 6 | `Parity135fTests.inc` | 12 | `core` | none | - |
| 7 | `SoundFont158Tests.inc` | 12 | `core` | none | - |
| 8 | `AlsImport175aTests.inc` | 11 | `formats` | exists | `lynx-formats/als_import` |
| 9 | `Helix190mlTests.inc` | 11 | `plugin` | exists | `lynx-plugin-c/helix` |
| 10 | `Tracker190nwTests.inc` | 11 | `ui` | exists | `lynx-ui-i/track_ops` |
| 11 | `LiveBrowser190ceTests.inc` | 10 | `ui` | exists | `lynx-ui-e/browser_tags_live` |
| 12 | `PianoRollScript190Tests.inc` | 10 | `platform` | exists | `lynx-platform-e/piano_roll` |
| 13 | `Rea167kTests.inc` | 10 | `core` | none | - |
| 14 | `SimpleTracks184aTests.inc` | 10 | `ui` | exists | `lynx-ui-i/track_ops` |
| 15 | `UiFixTests.inc` | 10 | `core` | none | - |
| 16 | `Fled190eeTests.inc` | 9 | `core` | none | - |
| 17 | `Hotfix01313Tests.inc` | 9 | `core` | none | - |
| 18 | `LiveScr190drTests.inc` | 9 | `platform` | exists | `lynx-platform-e/live_grid` |
| 19 | `Lmms190txTests.inc` | 9 | `formats` | exists | `lynx-formats/lmms_import` |
| 20 | `MidiGenerate190fmTests.inc` | 9 | `core` | exists | `lynx-core/midiout` |
| 21 | `MixerLatency165Tests.inc` | 9 | `ui` | exists | `lynx-ui-b/mix` |
| 22 | `Parity150Tests.inc` | 9 | `unmapped` | none | - |
| 23 | `Rack165Tests.inc` | 9 | `engine` | exists | `lynx-app/rack` |
| 24 | `Rea167lTests.inc` | 9 | `core` | none | - |
| 25 | `Rec168kTests.inc` | 9 | `core` | exists | `lynx-core/one_click_rec` |
| 26 | `SimpleNext190dsTests.inc` | 9 | `ui` | exists | `lynx-ui-i/simple_auto` |
| 27 | `Tune120Tests.inc` | 9 | `other` | exists | `lynx-tools-d/lynx_tune` |
| 28 | `Vfx165cTests.inc` | 9 | `dsp` | exists | `lynx-dsp-c/vfx` |
| 29 | `CrashReport159Tests.inc` | 8 | `platform` | exists | `lynx-platform/crash_handler` |
| 30 | `DynamicsTests108.inc` | 8 | `dsp` | exists | `lynx-dsp/ren_dynamics` |

## Crates owning likely targets

`owns` counts files with an accepted module; `?` counts files where the crate is
only the best below-threshold suggestion.

| Crate | Area | Files owned | Unmatched owned | Files ? | Unmatched ? |
| --- | --- | ---: | ---: | ---: | ---: |
| `lynx-tools` | `other` | 3 | 139 | 0 | 0 |
| `lynx-core` | `core` | 37 | 126 | 2 | 3 |
| `lynx-formats` | `formats` | 34 | 115 | 0 | 0 |
| `lynx-ui-i` | `ui` | 17 | 100 | 0 | 0 |
| `lynx-ui-b` | `ui` | 30 | 85 | 0 | 0 |
| `lynx-dsp` | `dsp` | 22 | 76 | 1 | 5 |
| `lynx-ui-c` | `ui` | 25 | 73 | 0 | 0 |
| `lynx-platform` | `platform` | 22 | 63 | 2 | 3 |
| `lynx-platform-e` | `platform` | 10 | 56 | 9 | 25 |
| `lynx-dsp-b` | `dsp` | 15 | 49 | 1 | 1 |
| `lynx-plugin-c` | `plugin` | 9 | 48 | 12 | 42 |
| `lynx-core-h` | `core` | 10 | 39 | 0 | 0 |
| `lynx-fx` | `dsp` | 9 | 37 | 0 | 0 |
| `lynx-dsp-c` | `dsp` | 6 | 35 | 0 | 0 |
| `lynx-instruments` | `dsp` | 9 | 34 | 0 | 0 |
| `lynx-ui-r` | `ui` | 7 | 31 | 0 | 0 |
| `lynx-tools-d` | `other` | 7 | 30 | 0 | 0 |
| `lynx-app` | `engine` | 6 | 28 | 1 | 2 |
| `lynx-engine` | `engine` | 6 | 24 | 1 | 3 |
| `lynx-editors` | `core` | 7 | 24 | 0 | 0 |
| `lynx-ui-k` | `ui` | 8 | 22 | 0 | 0 |
| `lynx-core-d` | `core` | 8 | 21 | 0 | 0 |
| `lynx-bridge` | `bridge` | 7 | 20 | 2 | 8 |
| `lynx-core-e` | `core` | 8 | 20 | 0 | 0 |
| `lynx-ui-d` | `ui` | 6 | 18 | 1 | 1 |
| `lynx-dsp-e` | `dsp` | 6 | 17 | 0 | 0 |
| `lynx-ui-g` | `ui` | 6 | 16 | 0 | 0 |
| `lynx-bridge-b` | `bridge` | 4 | 15 | 0 | 0 |
| `lynx-plugin-d` | `plugin` | 4 | 14 | 0 | 0 |
| `lynx-engine-g` | `engine` | 4 | 13 | 0 | 0 |
| `lynx-engine-i` | `engine` | 4 | 13 | 0 | 0 |
| `lynx-ui-q` | `ui` | 2 | 13 | 0 | 0 |
| `lynx-engine-e` | `engine` | 3 | 12 | 0 | 0 |
| `lynx-midi` | `core` | 4 | 12 | 0 | 0 |
| `lynx-ui-e` | `ui` | 2 | 12 | 0 | 0 |
| `lynx-ui-o` | `ui` | 3 | 11 | 0 | 0 |
| `lynx-engine-h` | `engine` | 4 | 10 | 0 | 0 |
| `lynx-platform-b` | `platform` | 4 | 7 | 0 | 0 |
| `lynx-plugin-e` | `plugin` | 3 | 7 | 0 | 0 |
| `lynx-core-g` | `core` | 2 | 6 | 0 | 0 |
| `lynx-dsp-f` | `dsp` | 2 | 6 | 0 | 0 |
| `lynx-ui-m` | `ui` | 2 | 6 | 0 | 0 |
| `lynx-core-i` | `core` | 3 | 5 | 0 | 0 |
| `lynx-physmod` | `dsp` | 2 | 5 | 0 | 0 |
| `lynx-ui-n` | `ui` | 1 | 5 | 0 | 0 |
| `lynx-ui-l` | `ui` | 2 | 4 | 11 | 26 |
| `lynx-core-f` | `core` | 1 | 3 | 0 | 0 |
| `lynx-ui-j` | `ui` | 3 | 3 | 0 | 0 |
| `lynx-core-j` | `core` | 1 | 2 | 0 | 0 |
| `lynx-ui-h` | `ui` | 1 | 2 | 0 | 0 |
| `lynx-engine-host` | `engine` | 0 | 0 | 1 | 2 |
