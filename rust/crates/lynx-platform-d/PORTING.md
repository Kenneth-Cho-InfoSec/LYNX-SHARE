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
| `src/juce_lv2_defines.rs` | `src/plugin/lv2/JuceLV2Defines.h` | `CLAP_ID_PREFIX`, `LV2_URI_PREFIX`, `lv2_suffix`, `lv2_uri` (`None` = the header's `#error`). Same terms as `lynx-platform-b::lv2_defines`; the catalog-uniqueness test is repeated here because the name is this crate's claim on the file. |

### OsClipboardFiles: what `lynx-platform::clipboard` had and had not done

Already equivalent there: CF_HDROP decoding (wide/ANSI), `existingOnly`, the own-copy rule, the
`ospaste::choose` wiring, provider/token state, `allowInTestRun`. Missing or divergent there, ported
faithfully here:

- The native readers themselves. The sibling shells out to `wl-paste`/`xclip`/`xsel`/`pbpaste`/PowerShell
  and reads only text; the C++ reads X11 selections, `CF_HDROP` and NSPasteboard directly. Here:
  - Linux/BSD: real X11 selection requests (`XConvertSelection` → `SelectionNotify` →
    `XGetWindowProperty`, 62 tries × 4 ms, property `LYNX_FILES_SEL`, targets `text/uri-list` then
    `x-special/gnome-copied-files`), over libX11 loaded at run time with `dlopen`/`dlsym` — the way
    JUCE's `X11Symbols` loads it, so no link-time `-lX11` (absent on this machine). Each read opens its
    own connection/requestor window instead of sharing JUCE's message window. The `XEvent` union is read
    at its LP64 word offsets (32-bit: no X11, the C++'s empty result). All `unsafe` is `cfg(linux/bsd)`
    with documented safety at each site.
  - Windows: `IsClipboardFormatAvailable(CF_HDROP)`, open-with-5-retries, `GetClipboardData`,
    `GlobalLock` → the portable `files_of_hdrop` decoder → `GlobalUnlock`; text via `CF_UNICODETEXT`
    then `CF_TEXT`; token = `GetClipboardSequenceNumber`. `cfg(windows)` `unsafe`, documented.
  - macOS: NSPasteboard file URLs / `changeCount` / `public.utf8-plain-text` through the Objective-C
    runtime, mirroring `lynx-platform-b::os_clipboard_files_mac`. `cfg(macos)` `unsafe`, documented.
- `filesOfText` (the sibling's `os_paste::files_of_text` differs): >1 MiB → nothing; the parsed list is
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

`cargo test -p lynx-platform-d` — TESTCOUNT (see the run output in the handover): green.

- `os_clipboard_files`: HDROP self-test + decode edges (short/header-only/out-of-range `pFiles`, wide
  beyond ASCII, unterminated last name); `existing_only`; the text fallback incl. all-or-nothing, the
  duplicate quirk, the 1 MiB cap, and against real temp files; the paste-source table from
  `tests/UxTracks190tpTests.inc` (`uxtracks190tp_paste_source`) through `files_to_paste_from`; the
  `may_read`/test-run rules; the FNV hash constants; `fake_reply`/`fake_owner_skip_reason` tables; the
  full provider state machine in one test (process-global state — `Round190tpCheck.inc`'s checks,
  minus the JUCE UI); and, on Linux/BSD, an end-to-end X11 round trip mirroring
  `Round190tpCheck.inc`'s platform section (fake owner answers `text/uri-list`, then GNOME's form,
  then a text-only owner) whenever a display is usable — it skips, with the C++'s own reasons, on a
  desktop display or when CLIPBOARD already has an owner.
- `juce_lv2_defines`: URI derivation + every catalog entry has a unique URI.

## Not ported / unverifiable here

- The `cfg(windows)` and `cfg(macos)` bodies are not compiled by this machine's Linux test run; they
  mirror the sibling ports' proven shapes (`lynx-platform-b::os_clipboard_files_mac`, the Win32
  clipboard calls) but were not build-checked. `cargo check` on Windows/macOS should confirm.
- `Round190tpCheck.inc`'s UI_half (Ctrl+V placing clips in the Playlist/Channel rack/Browser) is JUCE
  component test code, not part of `OsClipboardFiles`; the platform-layer half is covered above.
- `coverage.sh` after this port: `src/platform` 25/25, `src/plugin` 8/8 (re-run to confirm).
