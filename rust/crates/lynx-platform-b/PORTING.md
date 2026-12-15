# lynx-platform-b porting notes

The remaining `src/platform` and `src/plugin` sources after `lynx-platform`. The modules already in
`lynx-platform` (`paths`, `package`, `file_types`, `clipboard`, `crash_guard`, `realtime`, `native_embed`,
`child_hygiene`, `export_catalog`, `export_processor`, `link_anchor`, `lynx_banks`, `plugin_host`, ...) are not
duplicated here; this crate adds what was missing and depends on them.

## Batch 1: platform helpers

| Rust module | C++ source | Notes |
|---|---|---|
| `cvwait.rs` | `platform/CvWait.h` | `wait_for` (predicate) and `wait_for_timeout`, on Rust's `Condvar`. The Windows libc++ spin the C++ works around does not exist in Rust's std. Tests are `tests/Lighter190laTests.inc` (already-true predicate, never early for 1/3/17 ms and a fractional timeout, notify, the no-predicate overload). |
| `power_throttling.rs` | `platform/PowerThrottling.h` | `opt_out_of_power_throttling`, `become_pro_audio_thread`, the counted `hold_process_full_speed`, `power_throttling_opt_out`. Windows: the `Set/GetThreadInformation` and `SetProcessInformation` calls are looked up at run time (as the C++ does, for old SDKs), `avrt.dll`'s Pro Audio helpers are loaded at run time, all `cfg(windows)` `unsafe` with documented safety. Elsewhere they are the C++ no-ops. The holder count is a `Holders` value with its own tests. |
| `prefault_memory.rs` | `platform/PrefaultMemory.h` | `parse_maps` / `mappings`, `new_regions` (old regions, grown regions, thread stacks, the 32 MiB / 64 MiB caps) and `populate_new` (`MADV_POPULATE_WRITE`, `cfg(target_os = "linux")` `unsafe`, `EINVAL` = a kernel before 5.14). Elsewhere `supported = false`. |
| `thread_instructions.rs` | `platform/ThreadInstructions.h` | `perf_event_open` for the calling thread's retired instructions (`cfg(target_os = "linux")` `unsafe`), `-1` when the PMU / permission is unavailable. The attr struct is declared here (`PERF_TYPE_HARDWARE`, `PERF_COUNT_HW_INSTRUCTIONS`, disabled / exclude-kernel / exclude-hv). |
| `helper_dock.rs` | `platform/HelperDock.h` and the policy table of `core/HelperDock.h` | `Policy`, `name`, `for_args`, the command-line tokenizer, `apply_helper_dock_policy` and `activation_policy_of`. macOS sets `NSApp`'s activation policy through [`crate::helper_dock_mac`] (`cfg(target_os = "macos")` `unsafe`); elsewhere only the policy is reported (`regular` / `-1`), as the C++ header's inline fallbacks. Tests are `tests/HelperDock190urTests.inc`'s policy cases. The async re-apply after `finishLaunching` is JUCE event-loop glue. |

## Batch 2: plugin layer

| Rust module | C++ source | Notes |
|---|---|---|
| `lv2_defines.rs` | `plugin/lv2/JuceLV2Defines.h` | `lv2_uri` from the CLAP id (`https://lynx-share.com/plugins/lv2/<after com.ka1-s.lynx.>`); every catalog entry has a unique URI. |
| `clap_entry.rs` | `plugin/ClapEntry.cpp` | The CLAP ABI-independent bridge: descriptors (id / name / vendor / url / version / description) from `plugins.def`, `features_of` (the full effect-kind table), the factory's `find_by_id`, `take_event` (parameter clamp and range, note-on / note-off / choke to MIDI channels 1..16, raw MIDI), `PendingParams` + `pending_events` (the processor-to-host parameter notifications, suppressed while a state is loading), `route_main` / `route_main_channels` / `route_side` (input copied to output or cleared, mono/duplicated channel clamp, instrument status, side-chain copy), the `process` output guard and side-chain branch decision, the extension table (`extension_of`, the entry's factory id, gui api support/preferred api and the native api per OS), the audio ports (effect Input + Sidechain, instrument none; one stereo Output), the note ports (instruments only, CLAP+MIDI dialects) and the parameter infos (id = index, automatable, 0..1, 255-character name), and the transport-to-playhead conversion (Q31 beat times). The CLAP C structs and the JUCE `AudioProcessor` adapter are the glue. |

`Vst3Entry.cpp` / `Lv2Entry.cpp`'s identity and `createPluginFilter` are already in
`lynx-platform::plugin_host` (the `AudioProcessorHost` trait); `LinkAnchor.cpp` is
`lynx-platform::link_anchor`; `ExportProcessor.cpp` is `lynx-platform::export_processor`; `ExportCatalog.h` is
`lynx-platform::export_catalog`.

## Batch 3: the OS side and the remaining files

| Rust module | C++ source | Notes |
|---|---|---|
| `mingw_fixes.rs` | `platform/MingwFixes.cpp` | The IID/template behaviour in Rust terms: `ComInterface` gives each COM interface its `IID`, and `ComPtr<T>` asks its *pointee* for it (`ComPtr::<Device>::iid() == Device::IID`). The MinGW `__mingw_uuidof<ComSmartPtr<IDXGIDevice>>` specialization existed only because MinGW's `__uuidof` looks at the smart pointer; Rust has no `__uuidof`, and windows-rs implements the IID per interface, so no pointer-level specialization is needed. No DXGI GUIDs are spelled out here (they belong to the windows crate); tests use two fake interfaces. |
| `os_keys_mac.rs` | `platform/OsKeysMac.mm` | The portable part is `raw_from`: virtual key codes (`key_of_code`, the Carbon `kVK_*` table) for keys without a character, otherwise the upper-case character, the shifted US key put back (`#` -> `3`), and Fn kept only for letters; plus the `Raw` fields and `Job`. `mac_do` (hide / hide others / minimise / minimise all / full screen / cycle windows) calls AppKit through the Objective-C runtime on macOS, `cfg(target_os = "macos")` `unsafe`. The `NSEvent` local monitor needs an Objective-C block and stays JUCE/AppKit glue. |
| `os_clipboard_files_mac.rs` | `platform/OsClipboardFilesMac.mm` | The pure selection rule `file_paths` (only file URLs with a path) and `change_count_text`; on macOS `mac_pasteboard_files` / `mac_pasteboard_change_count` read `NSPasteboard` through the Objective-C runtime (`cfg(target_os = "macos")` `unsafe`). The Linux/Windows clipboard readers are already `lynx-platform::clipboard`. |
| `appimage.rs` | the AppImage part of `platform/FileTypes.cpp` | `data_home`, `app_image_file_from`, `app_dir_from`, the entry / MIME / icon paths, `menu_entry_installed_at`, `manager_entry_in` (skips LYNX's entry and files over 64 KiB, uses `desktop_entries::starts_app_image`), `running_as_appimage`, `app_image_in_menu_by_manager`, `write_entry_at`, `refresh_desktop_databases`, `set_app_image_menu_entry` and the AppImage branch of `register_file_types`. The directory state machine is pure and tested in temp folders; the real paths come from `$XDG_DATA_HOME` / `$APPIMAGE` / `$APPDIR`. Linux/BSD only, `false` elsewhere. |
| `file_types_os.rs` | the OS side of `platform/FileTypes.cpp` | `project_association(exe)`: the exact registry table (`.lynx`, `.lynxpack`, `LYNX.Project`, `DefaultIcon`, `shell\open\command`), and `is_current` (the four values the C++ checks before rewriting). Writing/reading goes through advapi32 and the shell notification through shell32 (`cfg(windows)` `unsafe`); `show_file_properties` is `ShellExecuteExW` with FL's mask (`false` elsewhere). `register_file_types` follows the AppImage on Linux and writes the association on Windows (skipped in packaged / test mode). |
| `package_migration.rs` | the settings-folder migration of `platform/Package.cpp` | `migrate_from_unpackaged(target, old)` copies only the entries `store_package::migrates_from_unpackaged` keeps, never overwrites, and writes the marker once; `marker_text`, `packaged_settings_folder_from`, `local_app_data`, `unpackaged_settings_folder`, `migrate_packaged_settings`. Tested with temp folders (caches / logs / session markers skipped, existing files kept, a second run does nothing). The package identity and the relaunch are `lynx-platform::package`. |
| `crash_handlers.rs` | the portable state machines of `platform/CrashGuard.cpp` | `describe` (signal codes and NTSTATUS names), `window_fault_catchable` (the rule from `core/CrashReport.cpp`), `allocator_message` and `heap_corruption_crash`, `crash_watchdog_seconds_from` (`LYNX_CRASH_WATCHDOG_S`, `std::atoi` semantics), the `Session` breadcrumb file (header, `info.<key>=`, `plugin=`, `step=`, last 60 steps, at most 300 plugins, rewritten synchronously, removed on a clean exit), `quiet_broken_pipes` (`cfg(unix)` `unsafe` no-op SIGPIPE handler), `arm_crash_watchdog` (`cfg(unix)` `unsafe` SIGALRM), `heap_crash_file_text` (the `writeHeapCrashFile` text: the Windows exception line; elsewhere the abort line, the `C library: …` abort message and `--- frames`) and `plugin_thread_fault_where` (`pluginThreadFaults`' `file+0xoffset`, `/`-only on Unix, either separator on Windows). The signal handlers, fault guard, backtrace walkers, watchdog thread and hang watch remain OS glue; the pure text helpers are `lynx-platform::crash_guard`. |

## Batch 4: the remaining platform files

| Rust module | C++ source | Notes |
|---|---|---|
| `linux_realtime.rs` | `platform/LinuxRealtime.{h,cpp}` | The audio-thread registry: 64 slots, a device epoch, the first device thread of an epoch (the `device_thread` argument), the per-thread once-per-epoch note, `promote_pending` (device thread at priority 70, others at 65) updating the device status / priority, `status`, `device_priority`, `reset_for_new_device` and `describe`. The promotion itself is `lynx-platform::realtime::promote_thread`; `current_thread_id` is `gettid` on Linux (0 elsewhere). The registry is portable state and is tested with a fake promote function. |
| `helper_dock_mac.rs` | `platform/HelperDockMac.mm` | The AppKit side of `helper_dock`: `set_activation_policy` on `NSApp` and `activation_policy_of` on `NSRunningApplication`, through the Objective-C runtime (`cfg(target_os = "macos")`, documented `unsafe`). Only built on macOS. |
| `crash_profiler.rs` | `platform/CrashGuard.cpp` (symbolization, profiler, stall sampler) | Portable pure logic of `symbolizeOwnFrames` (`symbolize_own_frames_with`), `MainProfiler` (`clamp_profiler_params`, `profile_header_line`, `function_of`, `ProfileWindow::record_tick` / `format_window`), and `StallSampler` (`clamp_stall_interval_us`, `is_audio_thread`, `should_sample_stacks`, `watched_thread_display_name`, `format_stall_report`). |
| `window_guard.rs` | `platform/CrashGuard.cpp` (`dispatchGuarded`'s dead windows, `underDeadWindow`, `isDead`, `windowFilter`) | The faulted editor window list (16 roots, remembered once until forgotten), the owner-chain walk (at most 8 roots), the message decision (a dead editor's messages dropped, `WM_PAINT` validated) and the filter's attribution (the first frame outside Windows decides; a LYNX frame stays a crash; the window claim is a closure). `GetAncestor` / `GetWindow` / `ValidateRect` / `DispatchMessageW` and the SEH filter stay glue. |
| `crash_dispatch.rs` | `platform/CrashGuard.cpp` (`stackWordsInModules`, `insideExceptionDispatch`, `faultIsTheApps`, `watchedModuleOf`, `parkWindowsPluginThread`, `firstChance`, `formatFrames`, `moduleBacktrace`, `exceptionBacktrace`) | The Windows exception-dispatch decisions as pure functions: the module words on the stack (`rsp+0x… module+0x…`, 96 lines, nearest 32 KiB), the dispatch-under-the-fault rule, the unwalkable-fault ownership rule (first module outside the system folder is LYNX's or not), the watched-path comparison (case and separator insensitive, at a path boundary), the plugin-thread blame walk (first non-system module must be watched, no LYNX frame anywhere) and the first-chance state machine (an unwalkable fault is the app's crash or is remembered; a fault in Windows' dispatch reports the earlier one; one report, one thread at a time) and the numbered frame lines (`?` when a frame has no description), `module_backtrace_frames` (the 96-frame capture less `skip + 1`) and the `exceptionBacktrace` assembly (the Windows `exception 0x… (...) at …` and Unix `signal <n> (<name>)` headers, the unwalkable truncation at the first frame in no module, and the stack-words heading). `NtCurrentTeb`, the SEH frame, the unwind, `TerminateProcess` and the parking stay glue. |
| `crash_os.rs` | `platform/CrashGuard.cpp` (the OS machinery) | Whose fault it is (`is_runtime_library_name`, `synchronous_fault`, `in_forked_copy`, `owner_of`, `fault_is_plugins`), the thread's stack and its walk to the thread start (`on_own_stack`, the `ThreadWalk` trait, `walks_to_thread_start`), the process behind it (`process_start_time`, the `process_running_decision` rule, `process_running`), the signal installer and pass-on decision (`guarded_signals`, `install_guard_signals`, `pass_decision`), the Unix fault guard (`GuardFrame`, `run_guarded`), the crash watchdog thread (`WatchdogThread`), the UI hang watch thread (`HangWatchThread`) and the SIGPROF stack sampler. `dladdr` module tables and frame text are here too (`frame_text` names a module by its file name with either path separator). The Windows SEH walk's real `RtlVirtualUnwind` adapter and the aarch64 vDSO register fallback stay glue (`shortcut` noted in the file). |

`src/platform/OsClipboardFiles.{h,cpp}` is covered by `lynx-platform::clipboard` (the CF_HDROP list, the system
clipboard readers and which clipboard a Ctrl+V takes), and `OsClipboardFilesMac.mm` by
`lynx-platform-b::os_clipboard_files_mac`. `rust/scripts/coverage.sh` matches by base name, so those two files
still show as unmatched; the mapping above is the answer.

## Not ported (and why)

- The AppKit `NSEvent` monitor (`macInstallMonitor`) and the JUCE async policy re-apply: both need JUCE's message
  loop / an Objective-C block, which is the glue layer.
- The Windows SEH frame walk's real `RtlVirtualUnwind` adapter (its decision is `crash_os::walks_to_thread_start`), the aarch64 vDSO register fallback of the hang sampler, and the watchdog thread / hang watch's UI wiring: OS machinery. Their portable decisions, threads and text are in `crash_handlers.rs` and `crash_os.rs`.
- The native file-type registration on macOS and the Windows AppImage path: LYNX's menu entries there are the
  `.app` bundle's, as the C++ has no branch for them.
- The bank factories (`src/core/*Bank.cpp`) are the `Preset::apply` closure boundary of
  `lynx-platform::lynx_banks`; the preset data lives with the engine crates.

## Testing

`cargo test -p lynx-platform-b` → 147 tests, all green:

- `cvwait`: 3 tests (`tests/Lighter190laTests.inc`)
- `power_throttling`: 3 (+1 `cfg(windows)`; the holder count and the thread / process state masks are portable)
- `prefault_memory`: 3 (Linux branch + pure selection)
- `thread_instructions`: 2 (+1 `cfg(not(linux))`; the counter-read interpretation is portable)
- `helper_dock`: 4 (`tests/HelperDock190urTests.inc` policies, tokenizer, the AppKit policy numbers, non-mac report)
- `lv2_defines`: 2
- `clap_entry`: 14 (the factory behind `AudioProcessorHost` too, plus the extension table, audio/note port descriptors, parameter infos, the process output guard / side-chain branch, mono main input, and param changes suppressed while loading state)
- `mingw_fixes`: 2 (the IID comes from the interface, GUID text)
- `os_keys_mac`: 2 (key-code table, raw key translation)
- `os_clipboard_files_mac`: 2 (file-URL selection, change-count text)
- `appimage`: 5 (AppImage detection, app dir, manager entry, writing the entry + extras, removal)
- `file_types_os`: 4 (association table, current check, UTF-16 registry decoding, Windows-only file properties)
- `package_migration`: 4 (kept entries / no overwrite / marker, no old folder, package folder, config-home rule)
- `linux_realtime`: 4 (device priority, epoch note, new device, slot bound)
- `crash_handlers`: 25 (watched-path rules, code names, editor catch rule, allocator classification, C-library abort, end-signal text, the heap-crash file text and a plugin-thread fault's `where`,
  watchdog time, session file, caps, one-line steps, the time text, fault catch rule, watched-module prefix,
  thread-start park decision and its negative, fault count, hang state, hang file text, the file stamp, the
  watchdog's heap file, the fault probe)
- `window_guard`: 4 (dead window list, the eight-root owner cap, the message / paint decision, the filter attribution)
- `crash_dispatch`: 12 (module stack words and their caps, the own-stack and alignment checks, the dispatch-under-the-fault rule, fault ownership, the stack scan bounds, Windows watched-path matching, the Windows plugin-thread park decision, the first-chance report / remember state machine, its busy and dispatch cases, the numbered frame lines, the 96-frame `moduleBacktrace` skip, and the `exceptionBacktrace` headers with the unwalkable truncation and stack-words tail)
- `crash_os`: 19 (runtime library names, synchronous fault, fault ownership, pass-on decisions, guard signals,
  module frame text with both path separators, watchdog thread, hang watch thread, `dladdr` modules, the fault
  guard, the signal sampler, the object-safe sampler trait, the stack-pointer bounds, the thread-start walk
  through leaf frames and unwind info, its stop conditions, and the process-liveness decision)

## CI and cfg coverage

- `.github/workflows/rust.yml`: the existing `test` job (ubuntu: `cargo test --workspace`, advisory clippy) plus
  `check-cross-platform`, a matrix over `ubuntu-latest`, `windows-latest` and `macos-latest` running
  `cargo check --workspace`; ubuntu also runs `cargo test -p lynx-platform-b`. The Windows / macOS jobs are
  `continue-on-error` (the gate is ubuntu) while the cfg-gated branches are still being ported.
- `rust/scripts/check-cfg.sh` lists every `#[cfg(...)]` / `cfg!(...)` OS block with its `file:line` and a per-OS
  summary. The total moves while other crates are ported in parallel; at the time of writing it is 357
  blocks (windows 123, macOS 105, Linux 61, Unix 89), of which `lynx-platform-b` has 56 lines (it had 73 before batch 4). Run `rust/scripts/check-cfg.sh --count` for the summary alone.
- The portable logic that was still inside a cfg block is now outside it and tested on Linux: the AppKit policy
  numbers (`helper_dock`), the UTF-16 registry decoding (`file_types_os`), the power-throttling state masks
  (`power_throttling`), the `HH:MM:SS` text (`crash_handlers`), the XDG config-home rule (`package_migration`) and
  the counter-read interpretation (`thread_instructions`).
