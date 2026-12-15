# lynx-ui-m porting notes

The C++ sources this crate owns are the `Window*`, `Menu*`, `Popup*`, `Hint*`, `Tooltip*` and notice files under
`src/ui` (about 13,500 lines with their headers), plus the pure helpers they use from `src/core`. Most of that is JUCE
window management, painting and engine wiring; this crate ports the non-drawing decisions. The JUCE components and the
final `juce::Graphics` calls stay as host glue.

`cargo test -p lynx-ui-m` is green (208 tests).

## Ported

| Rust module | C++ source | Notes |
|---|---|---|
| `window_fit.rs` | `core/WindowFit.h` | `place` (a window kept reachable on its screen), `scroll_fit` (a fixed-size content in a viewport), `aspect_content` (the aspect ratio on the CONTENT, with the dragged edge staying put). Tests are `tests/Ui163Tests.inc`, `tests/Misc164Tests.inc` and `tests/QaFix190bjTests.inc`. |
| `menu_placement.rs` | `core/MenuPlacement.h` | `place_submenu` (beside the parent's outer edge, level with the item, up only as the screen needs, left of the parent or of the item's column) and `display_for` (the display of the root menu). Tests are `tests/Polish167pTests.inc`, `tests/Menus168zTests.inc` and `tests/DanceFix190cjTests.inc`. |
| `mac_menu.rs` | `core/MacMenuBar.h` | The menu bar mode (`system_bar` / `window_row` per OS), its saved value (`clamp`) and `split` (title / shortcut for the system menu bar), on `lynx_platform::modmap::Os`. Test is `tests/Batch292Tests190sw.inc`'s issue322 case. |
| `extended_hint_panel.rs` | `ui/ExtendedHintPanel.h` | The panel's hint state (`set_hint` changes only when the hint or its live flag changes), the grip's centre and hit test (click-through elsewhere), fade, and the drag clamp that keeps it reachable. Own tests. |
| `notices.rs` | `ui/Notices.cpp` / `ui/Notices.h` | The notice queue: at most three with the newest at the bottom, same `id` replaces, a new host clears, host choice (focused showing, else showing, else first), card holds, the card's stripe, ideal height and widget geometry (text area, close and action buttons), and the lower-right card layout. Own tests.
| `wrapper_menu.rs` | `ui/WrapperMenu.h` | FL's plugin wrapper menu as a model: every item in FL's order, greyed when the window can't do it, toggles, the Channel column after a column break, and LYNX's own items last. Own tests. |
| `window_host.rs` | the JUCE window classes under all of them | The minimal host boundary: `WindowHost` (create / show / hide / close / resize / focus / DPI), `WindowSpec`, `Modality`, the `Lifecycle` state machine, centring, resize limits and on-screen fitting. A recording `FakeHost` is the host-fake for the window tests. Own tests. |
| `tool_window.rs` | `ui/ToolWindow.cpp` | Keyed tool windows (one per key, the old one closes first), centring on the main window or the screen, the 320 x 200 / 8192 resize limits, the marked focus-on-open component (depth-first search), Esc closing, and the close that gives the main window the activation back before hiding and deleting. Host-fake tests. |
| `plugin_window.rs` | `ui/PluginWindow.cpp`, `core/PinOnTop.h` | One window per plugin (an open one only comes to the front), the last-used order, the 25-editor limit, orphan closing, pinned z-order (`to_raise`), the dock / detached / DPI-unaware decisions, "Pin on top" eligibility, the crash prompt's buttons and the parameter targets. Own tests. |
| `window_owner.rs` | `ui/WindowOwner.cpp` | Keeping secondary windows owned by the main window, the editor-in-main policy (Windows only, `LYNX_EDITORS_IN_MAIN` overrides), whether a window can be drawn by the main window, `fitWindowOnScreen` (resizable clamp plus the min size, then `window_fit::place`), the typical frame, the desktop stacking order (children first, then the windows above) and `listMatches`. Own tests. |
| `lynx_windows.rs` | `ui/LynxWindows.cpp` / `.h` | An entry's identity fields, `update` keeping pid / inbox / start, the inbox path (XDG runtime dir or `/tmp`), the one-line message format (line breaks to spaces, 480-byte cap) and its parser, the live others sorted by start, and the test-mode switch. Own tests. |
| `video_media.rs` | `ui/VideoMediaWindows.cpp` | The platform-independent rules: the display aperture clamped into the coded frame, the first frame's timestamp as time 0, seek positions, row offsets (bottom-up buffers), alpha, stereo downmix, the accepted sample layout and the linear resample to i16. Media Foundation itself is Windows host glue. Own tests. |
| `plugin_monitor.rs` | `ui/PluginMonitorWindow.cpp` | The load / millisecond text and colour bands, the dropout sentence (system, slowest call, near the limit), the table's seven columns, sort keys, ideal height, "Plugins only" and the row descriptions. Own tests. |
| `plugin_preset_menu.rs` | `ui/PluginPresetMenu.cpp` | Preset file kinds and the 64 MiB read limit, the VST2 `.fxp` / `.fxb` load decision (other plugin, chunk needs in-process, parameter mismatch, bank), the preset list and current entry, and the preset menu's structure (programs in a submenu past 32, user presets, delete only inside the root, instrument-only audition). Own tests. |
| `generator_preset_menu.rs` | `ui/GeneratorPresetMenu.cpp` | Generator preset file rules (extension, exists, looks like a preset; 256 MiB read limit), the display name fallback, the saved file name, the folder path and whether a preset fits a channel's engine. Own tests. |
| `ara_menu.rs` | `ui/AraMenu.cpp` | The ARA class text in a binary, the bundle's architecture folder, clip / slot validity, `araByDefault`, the clip menu's items (plugins, insert or channel editing in use, find plugins) and the unique VST3 files to rescan. The song-side ARA rules are in `lynx-plugin-c`. Own tests. |
| `clean_voice_menu.rs` | `ui/CleanVoiceMenu.h` | The "Clean voice" menu model shared by the Simple layout's track menu and the Mixer's: the two Apply lines (enabled only for a real insert, the chain in use ticked) and Remove (only when the chain is there), plus the chain's slot count (4, or 5 with noise reduction) the no-room warning names. The chain itself is `lynx-dsp-e::clean_voice`; the `PopupMenu` and warning box are host glue. Sizes from `tests/BandlabExtras190chTests.inc`. |
| `loop_starter_window.rs` | `ui/LoopStarterWindow.cpp` | On lynx-core's `Song`: the one-shot category labels and list, the genre of a Loop Starter channel, applying a sample, the current loop pattern and its channels, which channels a dice / steps action touches (locked ones only when several), the recent-sample window, generation jobs, category eligibility, the dice selection, the selected genre and the panel height. Own tests. |
| `adr_rules.rs` | `ui/AdrWindow.cpp` | The lifecycle decisions as data: transport start/stop action, record options, finish effects, fresh-take clip detection, insert choices and cue-button enablement. Own tests. |
| `adr_window.rs` | `ui/AdrWindow.cpp` | On lynx-core's `Song` and video models: song time to ticks, timecode text and back, clip index by uid, and take resampling. The ADR session model is `lynx-core::adr`. Own tests. |
| `native_window_host.rs` | the JUCE window classes | The real `WindowHost`: Linux / BSD X11 through libX11 loaded at run time (`XOpenDisplay`, `XCreateSimpleWindow`, map / unmap, move-resize, focus, DPI from the display's mm size), a Win32 window on Windows (`cfg(windows)`) and an `NSWindow` through the Objective-C runtime on macOS (`cfg(target_os = "macos")`). Every OS call is `unsafe` with its contract documented; the host destroys its windows on `Drop`. |
| `window_pipe.rs` | `ui/LynxWindows.cpp`'s inbox / outbox | The inbox thread state machine over a `Pipe` trait: whole-line framing across reads, the 4 KiB garbage guard, stop that wakes the read and drops the partial line, and the bounded outbox with backpressure, partial writes and a broken pipe that keeps the message. `FakePipe` scripts reads and writes; its tests cover framing, garbage, teardown, backpressure and errors. |
| `file_access.rs` | the file system under the preset and window code | A documented `FileAccess` trait (exists / size / read / write / list / mkdir / delete), the LYNX preset read rules (extension, size limit) on top, saving a preset, and listing a plugin folder's presets. `MemoryFileSystem` is the fake; own tests. |
| `plugin_access.rs` | the `AudioPluginInstance` under `PluginWindow` / `PluginPresetMenu` | A documented `PluginAccess` trait (parameters, programs, instrument, VST2 id), with the rules: clamped paired parameter setting, value listing, Randomize and Hybridize on automatable parameters only, and applying a program row or handing a file row back. `FakePlugin` and tests. |
| `media_decoder.rs` | `ui/VideoMediaWindows.cpp` | The `Decoder` boundary (`Info`, `Frame`, `AudioTrack`, seek / next frame / audio): on Linux and macOS the real ffmpeg / ffprobe process decoder, on Windows the Media Foundation reader of `mf_source_reader`. Pure parts tested: ffprobe parsing, command lines and float PCM conversion. |
| `mf_source_reader.rs` | `ui/VideoMediaWindows.cpp` (the `IMFSourceReader` side) | The reader calls as a `SourceReader` trait, with the Media Foundation rules on top: stream selection, duration, audio presence, RGB32 video, the first frame's timestamp as time 0, aperture / stride / bottom-up frame conversion, and audio downmix + resample. On Windows a raw COM vtable implementation (`cfg(windows)`, documented `unsafe`, the needed GUIDs declared, `CoInitializeEx` / `MFStartup`, source reader creation, `ReadSample`, buffer lock, release and shutdown). `MockSourceReader` drives the same boundary on Linux; its tests cover origin + seek, aperture / flip / alpha, audio, and an empty file. |
| `layout.rs` | `ui/PluginMonitorWindow.cpp`, `ui/LoopStarterWindow.cpp`, `ui/AdrWindow.cpp`, `ui/MacMenuBar.cpp`, `ui/Menus190tr.inc` | The remaining layout decisions: the plugin monitor's controls / viewport / table, the Loop Starter rows, the ADR panel's two columns and button rows, macOS's usable key-equivalent rule and command ids, and the menu-bar id with the Window menu. Tests check the rectangles and splits. |
| `fl_track_menu.rs` | `core/FlTrackMenus.h` | FL 2026 fixed menu models (one-click recording, automate, add/instrument track, assign-instrument-track text, disk-recording options). Own tests plus `tests/FlPl190dxTests.inc`. |
| `fl_clip_menu.rs` | `core/FlClipMenu.h` | FL 2026 audio clip menu model (entries, fade-curve submenu, LYNX extras, shown filter), sample regions / clip windows, chop-into-regions cuts, cut-at and trim-to-range helpers, and time-based chop list. Own tests plus `tests/FlClip190dzTests.inc` and `tests/QuickWins190vtTests.inc`. |
| `dock_stack.rs` | `core/DockStack.h` | The docked-window stacking rules: the docked window of a click's ancestry, the parent-notice test for another thread's view, `needs_raise`, `list_matches`, the panel fade, physical placement (position and size rounded on their own), keeping a size within a pixel, the editors above each window, the editor rectangle rounded edge by edge and the holes clipped into a window. Tests are `tests/Win190evTests.inc`, `tests/U190heTests.inc`, `tests/U190hxTests.inc`, `tests/U190klTests.inc` and `tests/D190jyTests.inc`. |
| `docking_policy.rs` | `core/DockingPolicy.h` | Whether plugin/channel windows dock inside the main window: on by default on Windows (`LYNX_DOCKED_PLUGINS=0` turns off), off by default on Linux/BSD/macOS (`LYNX_DOCKED_PLUGINS=1` turns on). Test is `tests/Rollup028Tests.inc`. |
| `editor_limit.rs` | `core/EditorLimit.h` | FL's 25-editor limit: `oldest_beyond` (oldest stamps first, ties by order) and the registry (enabled by default, `touch` restamps, `forget`, `enforce`, `opened`). Test is `tests/Playlist189nTests.inc`. |
| `host_key_gate.rs` | `core/HostKeyGate.h` | Who owns a key in a hosted plugin's view: a taken press keeps its repeats and key-up, a repeat of a press made before the focus is nobody's new press, out-of-range keys never touch anything. Tests are `tests/Keys96Tests.inc`. |
| `control_menu.rs` | `core/FlControlMenus.h` (`mlmenu`, `samplehistory`, `chenv`, `flsamplervoice`, `sparestate`) | Multilink menu model plus its value laws (`randomize`/`humanize`) and `init_pattern`, sample-history list/step, the 68-byte .CHENV articulator record, the sampler's FL voice page on `lynx-core-d`'s `flvoice` over `SamplerSettings::fl_channel`, and the plugin spare-state A/B store. Own tests plus `tests/FlCtl190dfTests.inc` and `tests/FlFix190eyTests.inc`. |

## Already ported elsewhere (not duplicated here)

- `ui/HintBar.cpp` and `core/HintMarkup.h`: `lynx-platform::hint_bar` (the markup parser and `plain`).
- `ui/MenuCustomUi.cpp` and `ui/MenuEditorPage.cpp` plus `core/MenuCustom.h`: `lynx-platform::menu_custom`,
  `lynx-platform::menu_custom_ui` and `lynx-ui-c::menu_editor` (`tests/Menus190trTests.inc`).
- `ui/MenuCustomUi.h`'s mnemonic rule (`core/MenuMnemonic.h`): `lynx-platform::menu_mnemonic`.
- `ui/WindowClipboard.cpp`: `lynx-platform::window_clipboard`.
- `ui/WindowAudio.cpp`: `lynx-platform::window_audio`.
- `ui/WindowPlaces.h`: `lynx-platform::window_places`.
- `core/ResizeStorm.h`: `lynx-ui-r::resize_storm`.
- `ui/WrapperMenu.h`'s browse-parameters handler is host callback glue; only the menu model is ported here.
- `ui/HintBar`'s quick tips, `ui/Notices`' card widgets and `ui/ExtendedHintPanel`'s paint are JUCE drawing /
  component code.
- The ◀ ▶ preset stepping and natural name order (`core/PresetCycle.cpp`) are already in `lynx-ui-h::preset_bar`.
- The song-side ARA rules (`effectiveLink`, `araInsertSlot`, `routedAudioClipChannels`, ...) are already in
  `lynx-plugin-c::ara_regions`.
- The ADR session model (cues, takes, comping, CSV) is already in `lynx-core::adr`; the video timecode is
  `lynx-core::videotime`.
- The Loop Starter generation itself (`core/LoopStarter.h`: config, presets, sample picking, step generation,
  applying a plan) is a core model of another crate; this crate ports the window's song-side rules.

## The remaining C++ (JUCE-only host glue)

The rules above are ported; what is left in these files needs a live JUCE component, window peer or `Graphics`:

- `ui/WindowOwner.cpp`: native window ownership / chrome, the ownership keeper, key routing, images, CPU queries,
  and the calls that actually set the window bounds or raise the windows.
- `ui/LynxWindows.cpp`: the FIFO / named pipe, the inbox thread and the file writes.
- `ui/ToolWindow.cpp`, `ui/PluginWindow.cpp`, `ui/AdrWindow.cpp`, `ui/LoopStarterWindow.cpp`,
  `ui/PluginMonitorWindow.cpp`, `ui/PluginPresetMenu.cpp`, `ui/GeneratorPresetMenu.cpp`, `ui/AraMenu.cpp`,
  `ui/MacMenuBar.cpp`: the JUCE components and widgets, the plugin instances, the file system and the menus.
- `ui/VideoMediaWindows.cpp`: Media Foundation / COM decoding (Windows only).

## Not ported (and why)

- Everything that needs a live JUCE component, window peer, `PopupMenu` or `Graphics`: the host owns it.
- `ui/Notices.cpp`'s text measuring (`textHeight`) and translation (`tr`), and `WrapperMenu.h`'s `tr` calls: the host
  provides them; the models above keep the structure.

## cfg coverage

`rust/scripts/check-cfg.sh` lists every OS-gated block (`cargo`-independent; run from the workspace root):

```
$ ../../../rust/scripts/check-cfg.sh | grep lynx-ui-m
crates/lynx-ui-m/src/mf_source_reader.rs:452:#[cfg(windows)]
crates/lynx-ui-m/src/mf_source_reader.rs:845:#[cfg(windows)]
crates/lynx-ui-m/src/media_decoder.rs:130:#[cfg(not(windows))]
crates/lynx-ui-m/src/media_decoder.rs:242:#[cfg(not(windows))]
crates/lynx-ui-m/src/media_decoder.rs:245:#[cfg(not(windows))]
crates/lynx-ui-m/src/media_decoder.rs:252:#[cfg(windows)]
crates/lynx-ui-m/src/media_decoder.rs:255:#[cfg(windows)]
crates/lynx-ui-m/src/native_window_host.rs:9:#[cfg(target_os = "linux")]
crates/lynx-ui-m/src/native_window_host.rs:11:#[cfg(windows)]
crates/lynx-ui-m/src/native_window_host.rs:13:#[cfg(target_os = "macos")]
crates/lynx-ui-m/src/native_window_host.rs:18:#[cfg(target_os = "linux")]
crates/lynx-ui-m/src/native_window_host.rs:292:#[cfg(windows)]
crates/lynx-ui-m/src/native_window_host.rs:450:#[cfg(target_os = "macos")]
```

**13 OS-gated blocks in this crate:** 2 Linux (X11), 2 macOS (Cocoa), 6 `cfg(windows)` (Win32 host, Media Foundation) and 3 `cfg(not(windows))` (the ffmpeg decoder and its aliases). A Linux runner compiles the X11 and ffmpeg paths and the mock COM boundary; the Win32, Cocoa and Media Foundation branches are what the script makes visible.
