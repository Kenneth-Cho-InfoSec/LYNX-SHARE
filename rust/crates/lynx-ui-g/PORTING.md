# lynx-ui-g: Settings / Preferences / Dialog / Update panels

The models behind the Settings window, the dialogs, the splash, remote control, the About window
and the update checker. Only the final JUCE draw / window / network / OS call stays in the C++
host glue; every rule lives here, behind a small host trait where it needs files, processes,
streams or widgets.

## Ported

| Rust module | C++ source | Tests (from `tests/*Tests.inc`) |
|---|---|---|
| `dialog_rules.rs` | `core/DialogRules.h` | `DialogRules190ooTests`, `Crashes190vlTests` (issue #402 scroll area) |
| `update_check.rs` | `core/UpdateCheck.cpp` / `.h` | `Update166bTests`, `GoBack190hlTests`, `Beta190vrTests`, `Small190ghTests` (B2), `Leftovers190nrTests`, `SmallBugs190srTests` (AppImage note), `PluginExport180bTests` (plugin bundles are not app assets), `arm64_190oy` |
| `download.rs` | the download thread of `ui/Updater.cpp` (`Controller::download` / `fetchText`) | own stream tests (redirects and their limit, status codes, progress, retry ×2, stall and quick timeouts, cancel); `run_download_stream` drives the state machine over a real `ByteStream` (fake-stream tests: redirect-to-body file contents, retry, bad status, cancel); `CurlHost` is the real `DownloadHost` — the curl program with Updater.cpp's exact Linux arguments, progress polled from the file size, `sha256sum`/`shasum` for hashes (missing-curl test; the live path checked against a local HTTP server during the port) |
| `installer.rs` | the `#if JUCE_WINDOWS` part of `runApplyHelper` | own sequence tests (launch → wait → exit code → close → restart, timeout, launch failure, nonzero code) plus the NSIS/restart command lines; the OS calls are `InstallerOs`, implemented for real by `WindowsInstallerOs` (`CreateProcessW` / `WaitForSingleObject` / `GetExitCodeProcess` / `CloseHandle`) under `#[cfg(windows)]` — type-checked for `x86_64-pc-windows-gnu` standalone (the workspace check is currently blocked by unrelated breakage in `lynx-platform`'s Windows code) |
| `settings.rs` | the model of `ui/SettingsDialog.cpp`, `ui/SettingsPages.h` | own edge-case tests (pages, reset rules, find matching/count, General defaults) |
| `settings_panel.rs` | the reset bar, panel, theme page, tab bar, info page and page fields of `ui/SettingsDialog.cpp`, `ui/SettingsPages.cpp`, `ui/ThemeSettings.cpp` | own state-machine tests (reset/undo, rebuild, bottom-row widths, preset grid geometry/hit testing, colour wells and dots, drag threshold, every page's fields and enable rules, the wells'/dots'/grid's painting data, the schematic thumbnail's rects, thumbnail cache keys/sources, the import/export/image/sound chooser decisions behind `ThemeFileHost`, `SettingsTab` geometry/hit-test/dimming, and `InfoPage` normalization/genres/working time) |
| `settings_options.rs` | `collectOptions`, `indexSettingsPanel`, `loadIndex`/`saveIndex` and the cache rules of `settingsOptions` in `ui/SettingsDialog.cpp` | `Optionsux190qx` §2 (`src/Optionsux190qx.inc`, adapted to synthetic pages: at least two options a page, every indexed option found by the Settings search) plus own collector/file/cache tests (caption rules, section assignment, dedup, the `settings-index.txt` format, its stamp/page-range checks and the cached/loaded/built decision) |
| `splash.rs` | the pure parts of `ui/Splash.cpp` | own edge-case tests (options, easing, impacts, duration, the frame's look at a time, fade) |
| `dialogs.rs` | the pure parts of `ui/Dialogs.cpp` and `ui/DialogFrame.h` | own state-machine tests (semitones, message list/hidden list, button order/access letters/keys, layout + scrolling, modal open/press/exit/close, frame stacking decisions, and window construction: title row/body, sentence runs (`{0}` and FL's `|bars|`), the sign, placed parts, the one accent button, `open_dialog` starting at Opening) |
| `dialog_windows.rs` | the remaining windows of `ui/Dialogs.cpp`: `Swatches`/`NameAndColourWindow`, `RecordChoiceButton`/`RecordChoiceWindow`, `GradientPanel`/`GradientWindow`, `SamplePitchWindow` | own state-machine tests (swatch cells/hit testing/palette + F2, the one-at-a-time rename window and its accept rule, record-choice widths/heights/results, the gradient copy/swap/reset/preview bands and FL's blend law, the pitch split/field reading/clamps/answers; the snapshot pitches and colours of `Main.cpp`) |
| `remote_control.rs` | `ui/RemoteControlSettings.cpp`, the discovery record of `engine/RemoteControl.cpp` | own state tests (demo/env/file, status text, save failure, start/stop order, connection.json round trip) |
| `updater.rs` | the logic of `ui/Updater.cpp` | own state-machine tests (check outcomes, download transitions, bar data per phase, update result, AppImage note, helper arguments/install/cleanup/restart, afterStart, checked download, install/restart plans, AppImage path, the bar widget's refresh/clicks/progress throttle, the snapshot states, the bar's painting data, the release-notes runs/layout cache/scroll/clicks and its window construction) |
| `about.rs` | `MainComponent::makeAboutWindow` in `ui/MainComponent.cpp` | own model tests (version line, text blocks, buttons, layout, copy actions) |
| `files_page.rs` | `FolderList`, `FlFolderRow`, `TemplatesFolderRow` in `ui/SettingsDialog.cpp` | own state/model tests (folder list add/remove/missing/height, FL folder status description/take/find/turns, templates folder path/reset) |
| `fl_install.rs` | `core/FlInstall.cpp` / `.h` | `Noflnatives190rhTests` (`noflnatives190rh_fl_folder`: the installation from any picked folder, case-insensitive names, several installations, mounted drives, user data, the version resource, unreadable folders and parts); the file system is `FileHost`, implemented for real by `RealFiles` |
| `extras.rs` | `core/LynxExtras.h`, `core/ExtrasDefaults.h` | `Extras190amTests`, `Extras190qkTests`, `Extras190roTests`, `Extras190tiTests` |
| `fl_settings.rs` | `core/FlSettings.h` | `Settings190bxTests` (the option/file/auto-close/history parts), `Details190mrTests` (`details190mr_fl_options`) |
| `startup_guard.rs` | `core/StartupGuard.h` | `Startup190vuTests` (the decision from the last session's file and steps, the clean start's kept files and folder name, the set-aside names) |

Host traits (the only host glue left): `settings_panel::SettingsHost` (reset/undo),
`settings_panel::ThemeFileHost` (theme/image/audio files for the choosers),
`dialogs::DialogHost` (text measuring, opening the window), `about::AboutHost` (wrapped line
heights), `remote_control::RemoteControlHost` (the setting file/API) and `RemoteServerHost` (the
listener and the discovery file), `updater::InstallerHost` (files/processes/installer),
`updater::DownloadHost` (network/files/hashing; `download::CurlHost` implements it for real),
`fl_install::FileHost` (the file system the FL Studio folder check reads; `fl_install::RealFiles` implements it),
and `installer::InstallerOs` (the Windows installer calls; `installer::WindowsInstallerOs`
implements it under `#[cfg(windows)]`). `download.rs` returns `DownloadAction`s for the host to
run, and `run_download_stream` runs them over a `ByteStream` directly.

`cargo test -p lynx-ui-g`: 184 passed.

## Already ported elsewhere (skipped here)

- The `.lynxtheme` JSON of `ui/ThemeSettings.cpp` and `themes::Spec` / `themes::Palette`:
  `lynx-platform/src/theme_settings.rs` and `theme_palette.rs`.
- The Settings pages' option logic behind General / Audio / MIDI and the plugin manager:
  `lynx-core/src/preferences.rs` (`core/Preferences.cpp`).
- The Browser search language the find bar uses: `lynx-platform/src/search_query.rs`.
- The remote-control listener itself and the app's startup switch: `lynx-app/src/remote_control.rs`,
  `lynx-engine-j/src/remote_control.rs`. This crate only models the Settings-side state, the
  discovery record and the start/stop order.

## Remaining (host glue or not yet ported)

- `ui/SettingsDialog.cpp` / `SettingsPages.cpp`: the widget construction, real page layout and
  the ×/tab bar. The page fields and their enable/disable rules, the reset rules, find matching,
  the reset bar and the command-palette options index (`settings_options.rs`: the collector,
  the section assignment and the `settings-index.txt` format; walking the live pages, the
  on-disk cache file and the palette items built from the index in `MainComponent.cpp` stay
  host glue) are modelled here.
- `ui/ThemePage`: the knobs' painting and the colour picker's own painting (the wells'/dots'/
  preset-grid painting data, the schematic thumbnail, the thumbnail cache decisions and the file
  choosers' decisions are here; the JSON is in lynx-platform).
- `ui/Dialogs.cpp`: the modal windows themselves and the file-backed hidden-message state (the
  list, the runtime state machine, the dialog layout, the window construction and the rename /
  record-choice / gradient / sample-pitch windows' models are here; the MIDI import window's model
  is in `lynx-ui-b`).
- `ui/Updater.cpp`: the WebInputStream stream of the non-Linux path (the curl program covers
  Linux, as in the C++; behind `DownloadHost`/`ByteStream` either can drive it). The stream state
  machine and runner, the curl host, the Windows installer calls, the bar widget state, the
  release-notes widget and window construction, controller decisions, bar data, checked download,
  install/restart plans, helper plan and `afterStart` are here.
- `ui/Splash.cpp`: the card's painting and window/thread; the frame's numbers are here.
- `ui/RemoteControlSettings.cpp`: the real settings file and the local API server (already in
  lynx-app/lynx-engine-j).
- About: the JUCE window and its font layout; the model and layout decisions are here.
