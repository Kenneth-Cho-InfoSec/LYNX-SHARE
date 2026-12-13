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
| `ara_host.rs` | `engine/AraHost.{h,cpp}` host logic | `AraHost` over an `AraBackend` trait (the ARA SDK / JUCE objects): one document per ARA plugin, one bound instance per ARA channel, `sync` (create / keep / reset on a new sample / restore the song's archive once / place regions / bind / remove what went), `ara_plugins` (filter + natural sort), `is_ara`, `is_ara_channel` / `any_ara_channel`, archives, counts and editor selection. Tests use a fake backend. |

## Not ported (and why)

- The rest of the bank factories (`HarmlessBank`, `SytrusBank`, `ToxicBank`, `OgunBank`, `HarmorBank`, `MorphineBank`,
  `PoiZoneBank`, `KeplerBank`, `HelixBank`, `DrumBanks`, `FruityDelayBank`, `GmsBank`, `Dx10Bank`, `FlKeysBank`,
  `GranulizerBank`, `BeepMapBank`, `SawerBank`, `SlayerBank`, `SimSynthBank`, `TransistorBassBank`, `LynxModelBank`,
  ...): each needs its engine's default state / parameter names, which live in the engine crates. `MiniSynthBank` and
  `BassDrumBank` are here because their state layouts are written by the bank itself.
- `PluginSubstitutes.cpp` (6 489 lines): its table names LYNX effects and state translators that are ported with the
  effects (`lynx-fx`, `lynx-*`). The matching / parameter-map logic is not repeated here.
- `PluginPresets`, `PluginMonitor`, `PluginWarmup`, `RemotePlugins`, `PresetCycle`, `PresetMix`, `BankStates`,
  `BankTrims`, `EffectPresets`, `GeneratorPresets`, `SynthPresets`, `ChainPresets`: the preset / plugin UI and
  engine-state helpers they lean on are in other crates or not ported yet.
- The ARA SDK model objects themselves (audio sources, modifications, region sequences, playback regions, the plugin
  transport): `AraBackend` is the boundary; a JUCE host implements it. The archive encode/decode is the plugin's.
- The full `NativeData` data generators: the engine crates generate their own data.

## Testing

`cargo test -p lynx-plugin-d` → 31 tests, all green: scan policy (limits, child watch, formats, LV2 stamp), Flatpak
folders, auto-scan rules, plugin folders (clean / round trip / menu tree / root items / FL import), the Plugin database
folder (safe names, entry round trip, first-run migration, re-reading the tree, entry / group lookup), the native-data
paths, both bank factories' state writers, and the ARA host sync (documents / instances, a second sync, a changed
sample, archive restore once, a missing plugin, a channel without a sample, editor selection and reset).
