# lynx-platform-d porting notes

Scope: the files of `src/platform` and `src/plugin` that no other `lynx-*` crate had ported, per
`rust/scripts/coverage.sh` (a C++ file counts as covered when a Rust file with the same base name,
ignoring case/`_`/`-`, exists anywhere in `rust/crates`).

## Survey (before this crate's modules)

Ran from the workspace root. `src/platform` was 23/25 files, `src/plugin` 7/8. The unmatched stems were:

| C++ source | Lines | Status elsewhere |
|---|---|---|
| `src/platform/OsClipboardFiles.cpp` | 476 | Semantically present as `lynx-platform::clipboard`, but a *partial* port with a different reader (see below). |
| `src/platform/OsClipboardFiles.h` | 56 | Same. |
| `src/plugin/lv2/JuceLV2Defines.h` | 8 | Present as `lynx-platform-b::lv2_defines` (stem differs, so coverage.sh did not count it). |

Every other `src/platform` / `src/plugin` stem was already claimed (`crash_guard`, `paths`, `package`,
`file_types`, `child_hygiene`, `native_embed` in `lynx-platform`; `cvwait`, `linux_realtime`,
`mingw_fixes`, `helper_dock*`, `os_keys_mac`, `os_clipboard_files_mac`, `power_throttling`,
`prefault_memory`, `thread_instructions` in `lynx-platform-b` (partly duplicated in `lynx-engine-host`);
`clap_entry` in `lynx-platform-b`/`lynx-plugin-c`; `lv2_entry`/`vst3_entry` in `lynx-plugin-c`;
`export_catalog`/`export_processor`/`link_anchor` in `lynx-platform`). Those were not duplicated here.

## Ported here

| Rust module | C++ source | Notes |
|---|---|---|
| `src/os_clipboard_files.rs` | `src/platform/OsClipboardFiles.{h,cpp}` (all of it) | See below. |
| `src/juce_lv2_defines.rs` | `src/plugin/lv2/JuceLV2Defines.h` | `CLAP_ID_PREFIX`, `LV2_URI_PREFIX`, `lv2_suffix`, `lv2_uri` (`None` = the header's `#error`). Same terms as `lynx-platform-b::lv2_defines`; the catalog-uniqueness test is repeated here because the name is this crate's claim on the file. Plus the cmake pass's other LV2 laws (`cmake/LynxPlugins.cmake`): `lv2_class` (round 190pk: the effect class from the VST3 category, first of EQ/Dynamics/Reverb/Delay/Pitch starting a `\|`-segment, `None` = `JucePlugin_LV2Class` undefined so JUCE writes `lv2:Plugin`) and `lv2_bundle_name` (round 190ov: non-`[A-Za-z0-9]` → `-`). Plus the pass's reading of `src/plugin/plugins.def` itself: `is_cmake_built_line` (the `file(STRINGS ... REGEX "^LYNX_PLUGIN .*, [12][)]$")` filter — `built == 0`/comment/malformed lines are skipped, never fatal), `parse_cmake_plugin_line` (the parse regex — `[01]` instrument, `0x[0-9a-f]+` lowercase-only code, quoted name/CLAP id/category, `[12]` built — with cmake's `src/plugin/plugins.def: can't read: <line>` fatal as the error), `lv2_id_from_cmake_line` (the `lv2_id` REGEX REPLACE run first; on no match cmake's replace passes the whole line through, and so does this — a non-LYNX CLAP id therefore builds its URI from the line, unlike the strict `lv2_uri`), and `lv2_plan_for_line`/`lv2_plans` (the whole loop: export index counts the built (`1`/`2`) lines only, only `built == 2` gets a plan — `lynx_lv2_<index>` target, `<bundle>.lv2` directory, URI, class). |

### OsClipboardFiles: what `lynx-platform::clipboard` had and had not done

Already equivalent there: CF_HDROP decoding (wide/ANSI), `existingOnly`, the own-copy rule, the
`ospaste::choose` wiring, provider/token state, `allowInTestRun`. Missing or divergent there, ported
faithfully here:

- The native readers themselves. The sibling shells out to `wl-paste`/`xclip`/`xsel`/`pbpaste`/PowerShell
  and reads only text; the C++ reads X11 selections, `CF_HDROP` and NSPasteboard directly. Here:
  - Linux/BSD: real X11 selection requests (`XConvertSelection` → `SelectionNotify` →
    `XGetWindowProperty`, 62 tries × 4 ms, property `LYNX_FILES_SEL`, targets `text/uri-list` then
    `x-special/gnome-copied-files`; the returned bytes become text at the first NUL, as JUCE's
    `String::fromUTF8 (data, numItems)` does), over libX11 loaded at run time with `dlopen`/`dlsym` — the way
    JUCE's `X11Symbols` loads it, so no link-time `-lX11` (absent on this machine). Each read opens its
    own connection/requestor window instead of sharing JUCE's message window. The `XEvent` union is read
    at its LP64 word offsets (32-bit: no X11, the C++'s empty result). All `unsafe` is `cfg(linux/bsd)`
    with documented safety at each site.
  - Windows: `IsClipboardFormatAvailable(CF_HDROP)`, open-with-5-retries, `GetClipboardData`,
    `GlobalLock` → the portable `files_of_hdrop` decoder → `GlobalUnlock`; text via `CF_UNICODETEXT`
    then `CF_TEXT`; token = `GetClipboardSequenceNumber`. `cfg(windows)` `unsafe`, documented.
  - macOS: NSPasteboard file URLs / `changeCount` / `public.utf8-plain-text` through the Objective-C
    runtime, mirroring `lynx-platform-b::os_clipboard_files_mac`. `cfg(macos)` `unsafe`, documented.
- `filesOfText` (the sibling's `os_paste::files_of_text` differs): >1M characters → nothing (the C++
  `text.length()` is a JUCE character count, not bytes: `MAX_TEXT_CHARS`, pinned by a 2-byte-char
  comment-line test); the parsed list is
  returned only when `existingOnly(out).size() == out.size()` — all-or-nothing, *including* the quirk
  that a duplicated existing path makes the sizes differ and yields nothing. `files()` falls back to the
  clipboard's text only when the system readers name nothing.
- `changeToken`'s gates: token-provider > provider-list > `mayRead` (in a test run with no allowance the
  token is `""` — the sibling omits this gate). X11 token = owner hex, plus `|` + joined list when read;
  with no files, plus `|` + the text hash (FNV-1a here, JUCE's `hashCode64` in the C++; either is stable
  within the process, which is all the comparison needs).
- `hdropSelfTestForChecks` as an API: `build_hdrop` + `files_of_hdrop` + `hdrop_self_test_for_checks`
  (the C++ builds real `GlobalAlloc` blocks, Windows-only; the byte build is portable, so it runs and is
  tested on Linux too).
- The X11 fake owner for checks: `start_fake_owner_for_checks` (another connection owns CLIPBOARD and
  answers one target form from its own thread), `fake_owner_answers_for_checks`,
  `stop_fake_owner_for_checks`, with the desktop-display guard (`:0` + `/mnt/wslg`) as the pure
  `fake_owner_skip_reason` and the reply choice as the pure `fake_reply`. Everything else platform
  returns `"skipped: not X11"` / `0`, as the C++ does.

Deliberate small divergences (same answers in a running app):

- `LYNX_SYSTEM_CLIPBOARD` is re-read per call instead of the C++'s cached function-local `static`
  (lets checks toggle it; the app never changes it).
- Providers run under the state lock and must not call back into this module; the lock recovers from a
  panicked holder instead of propagating poison.
- The C++ is message-thread-only; here each X11 read has its own connection and the state is a `Mutex`.

Dependencies: `lynx-platform` for `os_paste` (the rules: `paths_of_text`, `is_absolute_path`, `choose`,
the `enabled` switch — `core/OsPaste.h`, already ported there), `paths::test_mode` and, in tests,
`export_catalog::catalog`. `lynx-core` (in the scaffolded `Cargo.toml`) is unused and kept as-is.

## Tests

`cargo test -p lynx-platform-d` — 28 tests: green.

- `os_clipboard_files`: HDROP self-test + decode edges (short/header-only/out-of-range `pFiles`, wide
  beyond ASCII, unterminated last name — including the C++ walk's final one-wchar name at the block end,
  which the earlier loop dropped —, odd `pFiles` offset, lone surrogate, one-byte wide list); X11 selection
  text stops at the first NUL (JUCE's `String::fromUTF8 (data, n)` range constructor, `x11::text_of_bytes`);
  `existing_only`; the text fallback incl. all-or-nothing, the
  duplicate quirk, the 1 MiB cap, and against real temp files; the paste-source table from
  `tests/UxTracks190tpTests.inc` (`uxtracks190tp_paste_source`) through `files_to_paste_from`; the
  `may_read`/test-run rules; the FNV hash constants; `fake_reply`/`fake_owner_skip_reason` tables; the
  full provider state machine in one test (process-global state — `Round190tpCheck.inc`'s checks,
  minus the JUCE UI); and, on Linux/BSD, an end-to-end X11 round trip mirroring
  `Round190tpCheck.inc`'s platform section (fake owner answers `text/uri-list`, then GNOME's form,
  then a text-only owner) whenever a display is usable — it skips, with the C++'s own reasons, on a
  desktop display or when CLIPBOARD already has an owner.
- `juce_lv2_defines`: URI derivation + every catalog entry has a unique URI; the cmake LV2 class law
  (pair order, segment-prefix and case rules, the synth and no-match `None`s, and the whole
  `plugins.def` table counted: EQ 6, Dynamics 8, Reverb 6, Delay 4, Pitch 2, none 19) and the
  bundle-name replacement (with catalog-wide uniqueness); and the cmake reading of `plugins.def`
  (STRINGS filter table incl. built-0/3, spacing, comment and trailing-space lines; the parse regex
  reading a line field-by-field and rejecting uppercase `0x`/hex, empty quoted fields, `[01]`/`[12]`
  violations and inexact separators with the exact `can't read` text; the `lv2_id` REPLACE passthrough
  on a foreign/empty-suffix id; the loop's index counting built lines only with broken built-0 lines
  skipped and broken built-2 lines fatal; and the real `plugins.def` planned end-to-end — 11 LV2
  bundles, cross-checked against `export_catalog`'s independent parse).

## Not ported / unverifiable here

- The `cfg(windows)` body is test-target checked:
  `cargo check -p lynx-platform-d --tests --target x86_64-pc-windows-gnu` is clean (warnings only,
  in other crates). The `cfg(macos)` body is checked on both Apple targets
  (`--tests --target x86_64-apple-darwin` and `aarch64-apple-darwin`: clean).
- `Round190tpCheck.inc`'s UI_half (Ctrl+V placing clips in the Playlist/Channel rack/Browser) is JUCE
  component test code, not part of `OsClipboardFiles`; the platform-layer half is covered above.
- `coverage.sh` after this port: `src/platform` 25/25, `src/plugin` 8/8 (re-run to confirm).

## Name audit (2026-12-14): `src/platform` + `src/plugin` basenames vs Rust module names

Method (read-only outside this crate): a C++ file counts covered in `rust/scripts/coverage.sh` when a
Rust file stem matches after lower-casing and stripping `_`/`-`. Semantic claim = the Rust module's
own doc line 1 naming the C++ path. Scope: `lynx-platform`, `lynx-platform-b`, `lynx-platform-d`,
`lynx-platform-e` (claims none of these files), plus `lynx-plugin-c`/`lynx-plugin-e`/`lynx-bridge`/
`lynx-engine-host` where they duplicate. Result: `src/platform` 25/25, `src/plugin` 8/8 by stem
(re-run 2026-12-14). No C++ basename is truly unported. What the stem count hides:

### Ports under a different basename (coverage false negatives if they stood alone)

| C++ file | Stem-matching Rust (what `coverage.sh` sees) | Also ported as (stem differs) |
|---|---|---|
| `src/plugin/lv2/JuceLV2Defines.h` | `lynx-platform-d/src/juce_lv2_defines.rs:1` | `lynx-platform-b/src/lv2_defines.rs:1`, `lynx-plugin-c/src/lv2_defines.rs:1` |
| `src/platform/CrashGuard.cpp` (3147 lines) | `lynx-platform/src/crash_guard.rs:1` (pure text helpers only) | `lynx-platform/src/crash_handler.rs:1`, `lynx-platform-b/src/crash_handlers.rs:1`, `lynx-platform-b/src/crash_os.rs:1`, `lynx-platform-b/src/crash_profiler.rs:1` |
| `src/platform/OsClipboardFiles.cpp` | `lynx-platform-d/src/os_clipboard_files.rs:1` | `lynx-platform/src/clipboard.rs:1` (partial, shell-out readers; see above) |
| `src/platform/FileTypes.cpp` | `lynx-platform/src/file_types.rs:1` (pure text parts) | `lynx-platform-b/src/appimage.rs:1`, `lynx-platform-b/src/file_types_os.rs:1` |
| `src/platform/Package.cpp` | `lynx-platform/src/package.rs:1` | `lynx-platform-b/src/package_migration.rs:1` (settings-folder migration) |
| `src/platform/Paths.cpp` | `lynx-platform/src/paths.rs:1` | `lynx-platform/src/platform_sys.rs:1` (statx/stack-limit layer) |
| `src/platform/LinuxRealtime.cpp` | `lynx-platform-b/src/linux_realtime.rs:1` | `lynx-platform/src/realtime.rs:1` (portable state/status) |
| `src/plugin/ClapEntry.cpp` | `lynx-platform-b/src/clap_entry.rs:1`, `lynx-plugin-c/src/clap_entry.rs:1` | `lynx-plugin-e/src/clap_gui.rs:1`, `lynx-plugin-e/src/clap_ext.rs:1`, `lynx-platform/src/plugin_host.rs:1` (entry logic) |
| `src/plugin/Lv2Entry.cpp`, `src/plugin/Vst3Entry.cpp` | `lynx-plugin-c/src/lv2_entry.rs:1`, `lynx-plugin-c/src/vst3_entry.rs:1` | `lynx-platform/src/plugin_host.rs:1` (identity + `createPluginFilter` logic) |
| `src/plugin/ExportProcessor.cpp` | `lynx-platform/src/export_processor.rs:1` | `lynx-platform/src/audio_host.rs:1` (the `AudioProcessorHost` adapter layer) |

### Duplicates under the same stem (counted once by `coverage.sh`)

- `ClapEntry.cpp`: `lynx-platform-b/src/clap_entry.rs:1` and `lynx-plugin-c/src/clap_entry.rs:1`.
- `HelperDock.h`/`HelperDockMac.mm`: `lynx-platform-b/src/helper_dock.rs:1` +
  `helper_dock_mac.rs:1`, duplicated in `lynx-bridge/src/helper_dock.rs:1` and
  `lynx-engine-host/src/helper_dock.rs:1`.
- `CvWait.h`: `lynx-platform-b/src/cvwait.rs:1` and `lynx-engine-host/src/cv_wait.rs:1`.
- `PowerThrottling.h`, `PrefaultMemory.h`, `ThreadInstructions.h`: `lynx-platform-b/src/*.rs:1`
  each, duplicated in `lynx-engine-host/src/{power_throttling,prefault_memory,thread_instructions}.rs:1`.
- `JuceLV2Defines.h`: three copies (table above).

### Stem-matched, single claim (no mismatch found)

`ChildHygiene.{h,cpp}` → `lynx-platform/src/child_hygiene.rs:1`;
`NativeEmbed.{h,cpp}` → `lynx-platform/src/native_embed.rs:1`;
`OsClipboardFilesMac.mm` → `lynx-platform-b/src/os_clipboard_files_mac.rs:1`;
`OsKeysMac.mm` → `lynx-platform-b/src/os_keys_mac.rs:1`;
`CvWait.h`, `HelperDock.h`, `MingwFixes.cpp`, `PowerThrottling.h`, `PrefaultMemory.h`,
`ThreadInstructions.h` → `lynx-platform-b/src/<stem>.rs:1` (duplicates noted above);
`ExportCatalog.h` → `lynx-platform/src/export_catalog.rs:1` (also embeds `src/plugin/plugins.def`
via `include_str!` at `export_catalog.rs:11` — `plugins.def` is data, not a counted `.cpp/.h/.mm`);
`ExportProcessor.h` → same module as its `.cpp`; `LinkAnchor.cpp` → `lynx-platform/src/link_anchor.rs:1`.

### Truly unported

None, by basename or by semantic claim. Caveat: this audit checks names/claims, not completeness —
several stem files self-describe as partial ("pure text helpers", "portable parts", "portable state";
see their line-1 docs above), with the remainder under the different basenames in the first table or
left as JUCE/OS glue in the C++'s own terms. Semantic gaps, if any, live inside those splits, not in
missing files.
