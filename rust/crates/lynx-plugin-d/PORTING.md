# lynx-plugin-d porting notes

The remaining plugin layer after `lynx-plugin-c` and the platform crates: the ARA host adapter behind traits, bank
factory parameter tables, and the plugin scan / Plugin-database logic. Depends on `lynx-core` and `lynx-platform`.

## Already ported elsewhere (not duplicated here)

| C++ source | Rust home |
|---|---|
| `plugin/ExportCatalog.h` | `lynx-platform::export_catalog` |
| `plugin/ExportProcessor.cpp` | `lynx-platform::export_processor`, `lynx-platform::audio_host` |
| `plugin/LinkAnchor.cpp` | `lynx-platform::link_anchor` |
| `plugin/Vst3Entry.cpp`, `Lv2Entry.cpp` | `lynx-platform::plugin_host`, `lynx-plugin-c` |
| `plugin/ClapEntry.cpp` | `lynx-platform-b::clap_entry`, `lynx-plugin-c` |
| `plugin/lv2/JuceLV2Defines.h` | `lynx-platform-b::lv2_defines` |
| `core/AraLink.h`, `core/AraRegions.h` | `lynx-core` (`AraLink`), `lynx-plugin-c::ara_regions` |
| `core/PluginCatalog.cpp` (picker categories) | `lynx-platform::plugin_catalog` (bits), this crate (folders) |
| `core/FlPluginDb.cpp` | `lynx-core-d::flplugindb` |
| `core/PluginLayout*.cpp` | `lynx-pluginmodel::pluginlayout` |
| `core/LynxBanks.{h,cpp}` (registry) | `lynx-platform::lynx_banks` |
| `core/PluginPresets.{h,cpp}` | also in `lynx-core-e::plugin_presets` (and in this crate, `plugin_presets.rs`) |

## Ported here

| Rust module | C++ source | Notes |
|---|---|---|
| `scan_policy.rs` | `core/PluginScanPolicy.h` | The scan timeout that grows with the class count (`timeout_ms`, the Waves shell rule), `ChildActivity` + `child_worked` + `ChildWatch` (a child that works or shows a window gets time up to the cap; a still one ends at the old limit), `format_of_file` for the failed rows, and `lv2_stamp`. Tests are `tests/VocalLevel107Tests.inc`, `tests/Flvsti190fwTests.inc` (except the source guards) and `tests/Issue85Tests.inc`. |
| `auto_scan.rs` | `core/AutoScanPolicy.h` | `at_startup` / `on_wizard_finish`. |
| `flatpak.rs` | `core/FlatpakPlugins.h` | `running` (the `/.flatpak-info` marker or `FLATPAK_ID`) and `plugin_folder` (only in a Flatpak, only an existing folder). Test is `tests/Flatpak386Tests.inc`. |
| `plugin_folders.rs` | `core/PluginCatalog.{h,cpp}` folder section | `Folders`, `clean_folder` / `parent_folder` / `folder_leaf`, parse/format of `plugin-folders.txt`, add/rename/remove/move, `MenuFolder` + `menu_tree` / `all_items` / `root_items`, `group_heading`, and `import_fl_folders`. The picker's category tables (`categoryOf`, `flCategory`, default categories) stay with the catalog. |
| `plugin_db_folder.rs` | `core/PluginDbFolder.{h,cpp}` | The Plugin database folder: entry text (`format_entry` / `parse_entry`), `safe_file_name`, `kind_folder` / `folder_on_disk`, `refresh` (first-run migration from the settings, new built-ins, `database.index`, `Installed` written again, `Read me.txt`), `apply` (moves / renames / creates / removes), `entry_file`, `group_folder`, the session caches (`forget_session`). Tests are `tests/PluginDb190baTests.inc` (safe names, entry round trip, first run, tree-is-what-counts) plus entry/folder lookups. |
| `native_data.rs` | `core/NativeData.{h,cpp}` path rules | The own-set table (engine → name, revision), `own_path`, `has_own_set`, `own_revision`, `is_own`. The generated data itself is the engine crates'. |
| `bank_minisynth.rs` | `core/MiniSynthBank.cpp` | All 24 presets, the parameter table, the `.flms` state writer ("SSLF" + HEAD/DATA) and the channel writer. |
| `bank_bassdrum.rs` | `core/BassDrumBank.cpp` | All 20 presets, the parameter table, the `1kiK` state ("SSLF" + size + name + noise path + 23 floats) and the channel writer. |
| `bank_slayer.rs` | `core/SlayerBank.cpp` | All 18 presets, the 29-parameter table with its per-parameter maxima (`slayerParamMax` in `core/Slayer.cpp`) and the version-1 state writer (int version + 29 clamped ints, `modelParams = {0}`, own sample path when empty). |
| `ara_host.rs` | `engine/AraHost.{h,cpp}` host logic | `AraHost` over an `AraBackend` trait (the ARA SDK / JUCE objects): one document per ARA plugin, one bound instance per ARA channel, `sync` (create / keep / reset on a new sample / restore the song's archive once / place regions / bind / remove what went), `ara_plugins` (filter + natural sort), `is_ara`, `is_ara_channel` / `any_ara_channel`, archives, counts and editor selection. Tests use a fake backend. |
| `plugin_presets.rs` | `core/PluginPresets.{h,cpp}` | Hosted plugins' presets: the `.lynxpreset` text (`to_text` / `from_text`, base64 state), the safe folder name, VST2 `.fxp` / `.fxb` (`parse_fx` / `write_fx`, parameter and chunk programs / banks), `four_cc`, and the preset-load audition constants + `audition_plays`. Tests are `tests/PluginPresets162Tests.inc` and `tests/Audition190aoTests.inc`. |
| `effect_presets.rs` | `core/EffectPresets.cpp` (the pure part) | The text table parser (`[engine]`, `folder`, `keep`, comments, values, `{control} = raw`), the editor text → normalised value matching (`#0.25`, an option's exact text, the nearest shown number within the C++ tolerance), parameter lookup by folded name, and `apply` over a caller parameter block with the kept parameters. The factory data and effect state application stay outside. |
| `hot_swap.rs` | `core/HotSwap.h` | The running-instance target of an effect or channel, `exists`, `plays_sample`, the candidate by file extension, the layout rule for the default key, the Browser `Session` (begin / retarget / loaded / end / still-valid after Undo), and the swaps (`swapEffect`, `swapEffectPreset`, `presetLoadedInto`, `swapInstrument`, `swapSample`) over the caller-passed song. Tests are the matching parts of `tests/LiveBrowser190ceTests.inc`. |
| `generator_smart_disable.rs` | `core/GeneratorSmartDisable.h` | The generator smart-disable counter: the 4 s hold from the sample rate, the -96 dB silence test (a NaN counts as sound), `asleep`, `rendered` (an event or an audible block resets it) and `wake`. Test is `tests/Perf190okTests.inc`. |
| `pedal_hold.rs` | `core/PedalHold.h` | FL's foot pedal: sustain / sostenuto per channel (`mode_for`, `set_mode`, `note_on` / `note_off` with their held-back flags, `mode`, `clear`). Tests are `tests/Pedal187aTests.inc`. |
| `param_help.rs` | `core/ParamHelp.{h,cpp}` | The one-line control help: the shared and per-engine wording tables, `describe` (own wording, shared wording, then a band / voice / side / section prefix or suffix dropped), `mode_param` and `summary` (the mode's meaning from its name plus the engine's own line). Tests are `tests/Parity135vTests.inc`; the mode summary also has boundary tests around the registry's five sample texts. |
| `generator_presets.rs` | `core/GeneratorPresets.{h,cpp}` | The user's own generator presets: `kind_id` / `kind_from_id`, `engine_name` / `preset_folder_of` (the instrument engines' names and folders), `folder_name`, `can_save`, the `.lynxpreset` text (`to_text` / `from_text`, exact float bits, base64 state, zones, key labels, the synth settings and its four tables), `looks_like_preset`, `sound_of` / `same_sound`, `with_preset` / `new_channel` and `file_name_for`. Tests are the pure parts of `tests/GenPreset190fsTests.inc`. |
| `plugin_drop.rs` | `core/PluginDrop.h` | A plugin dragged onto the tracks (Issue #152 point 6, round 190hf): `generator_targets`, FL `generator_on_tracks` (selection, 20-at-once refuse, replace-instrument-track, stops at the first failure) and `effect_on_track` (first free slot of the insert the header plays through), Live `instrument_on_session_track` / `effect_on_session_track` (audio tracks refused for instruments, an audio effect makes an audio track on an empty one), plus the `detailchain::insertEffectAt` row-shifting append it uses. Tests are `tests/PluginDrop190hfTests.inc`. |
| `substitutes_match.rs` | `core/PluginSubstitutes.{h,cpp}` (matcher half) | The matcher / parameter-map half over `substitutes_data`: `map_value` (linear / curve / steps, C++ operation order), the state readers (`juce_xml_state_attributes`, `waves_plugin_name`, `waves_real_world_params`, the FL VST2 float parameters, `original_preset_name`), `plugin_identity`, `find_plugin_substitute`, `make_substitute_slot`, `substitute_effect_slot` / `restore_original_plugin` and `substitute_original_name`. Wired into the crate (it was an orphan file); its linear-map and steps test expectations were corrected to the C++ law. The named per-product translators and the project-key context stay in `lynx-core-e`, as that file's header says. |
| `bank_lynx_model.rs` | `core/LynxModelBank.cpp` | All 8 presets (one per model type, plus Vibraphone Motor and Marimba Soft Mallets), each starting from `lynx-physmod::lynx_model::preset`'s fitted table with only its listed changes. New dependency on `lynx-physmod`. |
| `bank_flkeys.rs` | `core/FlKeysBank.cpp` | All 14 presets on the documented FL Keys state (wavetable name + 15 knobs, via `lynx-core-d::flkeys::write_state`), clearing zones/model parameters and pointing at LYNX's own wavetable set. New dependency on `lynx-core-d`. |

## Not ported (and why)

- The rest of the bank factories (`HarmlessBank`, `SytrusBank`, `ToxicBank`, `OgunBank`, `HarmorBank`, `MorphineBank`,
  `PoiZoneBank`, `KeplerBank`, `HelixBank`, `DrumBanks`, `FruityDelayBank`, `GmsBank`, `Dx10Bank`,
  `GranulizerBank`, `BeepMapBank`, `SawerBank`, `SimSynthBank`, `TransistorBassBank`,
  ...): each needs its engine's default state / parameter names, which live in the engine crates. `MiniSynthBank` and
  `BassDrumBank` are here because their state layouts are written by the bank itself; `LynxModelBank` and
  `FlKeysBank` joined them once their engines' tables (`lynx-physmod`, `lynx-core-d::flkeys`) were reachable
  without a cycle. `GranulizerBank` is the next such case: the granulizer state helpers it calls
  (`granulizerNormalisedState` / `granulizerDefaultState` / `granulizerSetParam` / `granulizerSetMode`) have no
  Rust port in any crate this crate may depend on yet.
- `PluginSubstitutes.cpp` (6 489 lines): its table names LYNX effects and state translators that are ported with the
  effects (`lynx-fx`, `lynx-*`). The table (`substitutes_data`) and the matching / parameter-map logic
  (`substitutes_match`) are here; the named per-product state translators and the project-key context
  (`SubstituteContext` / `substituteContextOf`, needing the pitch-corrector state readers) stay in `lynx-core-e`.
- `RemotePlugins`: ported in `lynx-core-h::remote_plugins` and `lynx-engine-d::remote_plugins`; the other preset /
  plugin helpers (`PluginMonitor`, `PluginWarmup`, `PresetCycle`, `PresetMix`, `BankStates`, `BankTrims`,
  `SynthPresets`, `ChainPresets`) are in this crate.
- `EffectPresets`: the pure parser / value matching / `apply` are in `effect_presets.rs`; its factory
  table also builds Gross Beat's bank (`grossbeat::factoryContainer`) and the Convolver rooms /
  state-backed FL banks (`nativeslots`, `StateParams`), whose state side is not in this crate.
- The ARA SDK model objects themselves (audio sources, modifications, region sequences, playback regions, the plugin
  transport): `AraBackend` is the boundary; a JUCE host implements it. The archive encode/decode is the plugin's.
- The full `NativeData` data generators: the engine crates generate their own data.

## Testing

`cargo test -p lynx-plugin-d` → 116 tests, all green (the new batches: plugin drops onto Playlist headers and Session tracks, the substitute matcher over its table, and the LynxModel / FlKeys bank factories): parameter help (every listed control described, prefix folding, the mode summary), hosted plugin presets (`.lynxpreset` text round trip, folder names, VST2 `.fxp` / `.fxb` programs and banks, damaged files, the audition note) and the foot pedal (CC 64 / 66, sustain, sostenuto, the setting), scan policy (limits, child watch, formats, LV2 stamp), Flatpak
folders, auto-scan rules, plugin folders (clean / round trip / menu tree / root items / FL import), the Plugin database
folder (safe names, entry round trip, first-run migration, re-reading the tree, entry / group lookup), generator smart
disable (the 4 s hold, silence, events and wake), hot-swap links and swaps (targets, candidates, the
Browser session following Undo, device / preset / instrument / sample replacement), the effect preset
table (parsing, editor text matching, applying with kept parameters, user preset text), the native-data
paths, the bank factories' state writers (MiniSynth, BassDrum, Slayer), and the ARA host sync (documents / instances, a second sync, a changed
sample, archive restore once, a missing plugin, a channel without a sample, editor selection and reset).
