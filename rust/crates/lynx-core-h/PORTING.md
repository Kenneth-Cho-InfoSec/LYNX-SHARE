# lynx-core-h port notes

The MIDI / controller slice of `src/core` that had no home in `lynx-core`, `lynx-midi` or
`lynx-platform`.

## Ported here

| C++ source | Rust module | Notes |
|---|---|---|
| `core/MidiOutView.h` | `src/midi_out_view.rs` | whole file (pure layout / look / readout) |
| `core/ControllerSession.{h,cpp}` | `src/controller_session.rs` | whole file: `Surface`, `Shared`, `Claims`, `Session`, `Hub`, display text helpers |
| `core/MidiTools.{h,cpp}` | `src/midi_tools.rs` | whole file: every transformation, the pattern helpers |
| `core/HeldNotes.h` | `src/held_notes.rs` | whole file: `HeldNotes`, `KeyLedger`, `InputHeldNotes` |
| `core/OwnNotes.h` | `src/own_notes.rs` | whole file: `EchoGuard`, `ECHO_SECONDS` |
| `core/LiveNote.h` | `src/live_note.rs` | whole file: `pack`, `key`, `velocity`, `on` |
| `core/LiveKeys.h` | `src/live_keys.rs` | whole file: `Command`, `command_for`, `menu_key`; `Chord` from `lynx-platform::keys`, `Style` from `lynx-core::layoutstyle` |
| `core/KeyMap.{h,cpp}` (typing-piano part) | `src/typing_piano.rs` | `typingPianoNote` + octave/root clamps, FL's 31 layouts and LYNX's generated `+ Chords`/`Chordmap` layouts (22), `parseScr`/`setUserLayouts` (thread-local registry), `chordRuleCheck`, scan-code places (`usKeyOfScanCode`/`scanCodeOfUsKey`/`physicalKey`) |
| `core/KeyMap.{h,cpp}` (rest: the remappable class and the F1 sheet) | `src/keymap.rs` | the whole pure slice: `makeActions()` + `findAction`, `KeyMap` (defaults, user chords, JSON load/save, conflicts, shadowing, shortcut sets, FL File keys, function-key bindings), `displayString`, `settingsKeyPress`, `sheet::rows`/`keysText`; platform defaults in `src/os_keys.rs` |
| `core/SessionKeys.h` | `src/session_keys.rs` | whole file: `Command`, `ALL`, `default_key_acts` (+ `_current`), `menu_key` (+ `_current`, `menu_key_on_os` for the Mac ⌘M branch); `Style`/`current` from `lynx-core::layoutstyle`, `Os`/`host_os` from `lynx-platform::modmap`. The dispatch of the keys (panel handlers in the grid / audio editor) stays app side, as in `LiveKeys` |
| `core/NoteTools.{h,cpp}` (part) | `src/note_tools.rs` | only what `MidiTools` uses: `scales`, `inScale`, `snapToScale`, `stepOnScale` |
| `core/MidiDrop.h` | `src/midi_drop.rs` | whole file; `MidiImport` groups come from `lynx-midi`, `TrackOnly` from `lynx-core` (`song::trackclips::trackonly`) |
| `core/ClipLauncher.{h,cpp}` (model subset) | `src/clip_launcher.rs` | pure grid model used by MidiDrop: `MAX_*`, `ensure_grid`, `clear_clip`, `clip_at`, `set_clip`; full launcher is in `lynx-engine` |
| `core/DetailChain.h` (pure subset) | `src/detail_chain.rs` | `Chain`, `channels_of_clip`, `insert_of_channel`, `for_track`; full version is in `lynx-ui-l` |
| `core/RemotePlugins.{h,cpp}` | `src/remote_plugins.rs` | whole file, against the Online Sessions boundary in `src/online.rs` |
| `core/LiveScales.h` (data + mapping) | `src/live_scales.rs` | `scales`, `indexOfName`, `keyFor`/`indexFor`; FL's reference table vendored in `src/note_tools.rs` (`FL_REFERENCE_SCALES`, verbatim from `lynx-engine-h`'s `project_key` — python extraction diff: 37/37 rows identical; the Song store `get`/`set`/retune stays there) |
| `core/SupportNote.h` | `src/support_note.rs` | whole file (the rules: `State`, `Choice`, `Moment`, `count_start`, `note_shown`, `choose`, `set_show`, `can_show_now`, `to_text`/`from_text`, `quiet_environment`); the card, the file and the menus are app side |
| `core/LiveRecordView.h` | `src/live_record_view.rs` | whole file: `LivePeaks` (locked growing waveform), `AudioSpan`, `audio_span` |
| `core/LiveFader.h` | `src/live_fader.rs` | whole file: `STEP`, `LOW_TABLE`, `SEND_OFFSET_DB`, `volume_db`, `volume_position`, `position_of_gain`, `gain_at` |
| `core/ItemNotes.h` | `src/item_notes.rs` | whole file: `Kind`, `Target`, `kind_id`/`kind_from_id`, `marker_at`, `valid`, `clip_note`, `get`/`set`, `uses`, `compact`, `set_clip_note`, `any_item_note`, `carry` |
| `writeLiveScale` / `liveScaleOf` (`core/AlsExport.cpp`, `core/AlsImport.cpp`) | `src/als_scale.rs` | pure XML-snippet pair: `ScaleInformation` + `InKey`/`IsInKey` write (Live 12 index form, Live 11 RootNote+name form) and parse |

## The Online Sessions boundary (`src/online.rs`)

`RemotePlugins` is part of Online Sessions, whose stack (`LiveSession`, `StandIns`,
`SessionParts`) is not in `lynx-core` yet. `online.rs` fixes the boundary it needs: the wire
model (`Kind`, `Key` with `toWire`/`fromWire`, `Patch`), the `LiveSession` trait (part
ownership, unplayable parts), the `StandIns` trait (plugin refs of a channel/insert) and the
`SessionParts` trait (media parts). `SongLiveSession`/`SongStandIns` are real implementations
over `Song` for the parts `lynx-core` models (ownership from session tags and reserved
ranges); the tests supply fakes for the rest. When the stack lands in `lynx-core`, these
traits are replaced by the real types.

## Remaining work (blocked outside this crate)

* The full .als document round trip of the project key (the second half of
  `mt190o_live_scales_and_the_project_key_in_als`). The snippet pair is ported in
  `src/als_scale.rs` and round-trip tested; the one-line formats change still needed:
  in `lynx-formats`' ALS writer, splice `als_scale::write_live_scale` into the LiveSet
  (`InKey`) and MidiClip (`IsInKey`) elements it builds — carrying the key root and FL scale
  index on its `SongInfo` model next to `key_root`/`key_minor` — and read it back with
  `als_scale::live_scale_of` in the importer.
* The rest of `NoteTools` (levels, strum/arpeggiate/flip/randomise, limit, selection
  helpers): not used by this crate. Evidence (grep, this batch): C++
  `MidiTools.cpp:168` is the only `notetools::` call in `MidiTools.{h,cpp}`/`MidiDrop.h`
  (`stepOnScale`; the `MidiTools.h:73` hit is a comment), and Rust `midi_tools.rs:249` is the
  only `note_tools::` call in this crate. The Piano Roll part is ported in
  `lynx-ui-c/src/note_tools.rs`.

## Skipped: already ported elsewhere

Checked before writing; these are duplicates and were left alone.

| C++ source | Already in |
|---|---|
| `ControllerProfile.{h,cpp}`, `ControllerProfilesData.h` | `lynx-core/src/controllerprofile.rs` |
| `MidiControls.{h,cpp}` | `lynx-core/src/midicontrols.rs` |
| `MidiGenerate.{h,cpp}`, `MidiGenerateOptions.h` | `lynx-core/src/midigen.rs` |
| `MidiOut.{h,cpp}` | `lynx-core/src/midiout.rs` |
| `MidiImport.{h,cpp}` | `lynx-midi/src/midi_import.rs` |
| `MidiSync.{h,cpp}` | `lynx-platform/src/midi_sync.rs` |
| `RemoteMap.{h,cpp}` | `lynx-pluginmodel/src/remotemap.rs` |
| `MidiPreview.h` | `lynx-ui-e/src/midi_preview.rs` |
| `core/ClipLauncher.{h,cpp}` (full player) | `lynx-engine/src/clip_launcher.rs` |
| `core/DetailChain.h` (full) | `lynx-ui-l/src/detail_chain.rs` |
| `core/ProjectKey.h` + FL reference scales | `lynx-engine-h/src/project_key.rs` |

## Tests

Ported from the matching `tests/*Tests.inc`:

| Rust test file | C++ test file |
|---|---|
| `tests/controller_session.rs` | `tests/Controller190awTests.inc` (all 8 tests) |
| `tests/held_notes.rs` | `tests/UiFixTests.inc` (the `HeldNotes.h` tests: 7) |
| `tests/own_notes.rs` | `tests/Own190ksTests.inc` (`own190ks_echo_guard_...`), plus edge tests read from `core/OwnNotes.h`: the strict `> window` boundary, an out before its in, one verdict per note on, the key range |
| `tests/midi_tools_190o.rs` | `tests/MidiTools190oTests.inc` (Ornament, replaceNotes, LiveScales/project-key mapping) |
| `tests/midi_tools_190s.rs` | `tests/MidiTools190sTests.inc` (both) |
| `tests/midi_tools_190aa.rs` | `tests/MidiTools190aaTests.inc` (all 5 tests, incl. the random-range checks) |
| `tests/midi_tools_190aa2.rs` | `tests/MidiTools190aa2Tests.inc` (all 4 tests) |
| `tests/midi_drop.rs` | `tests/Workflow190iuTests.inc` (both MidiDrop tests) |
| `tests/remote_plugins.rs` | `tests/Remote190aiTests.inc` (the pure parts; fake `LiveSession`/`StandIns`/`SessionParts` from `src/online.rs`) |
| `tests/live_scales_als.rs` | `tests/MidiTools190oTests.inc` (`mt190o_live_scales_and_the_project_key_in_als`, .als half at snippet level: model → XML → model, Live 12 set/clip + Live 11 forms) |
| `tests/live_keys.rs` | `tests/Details190ihTests.inc`, `tests/Details190ldTests.inc`, `tests/Ui034_190vmTests.inc`, `tests/QuickWins190vtTests.inc` (the `LiveKeys.h` checks; the `findAction` halves are covered by `tests/keymap.rs` and `tests/keymap_class.rs`). Hardening: exact `menu_key` for every command in all layouts, lowercase folding in every modifier group, and nearby/superset chords (Ctrl+Shift+Alt+…) staying `None` |
| `tests/session_keys.rs` | `tests/Rollup027Tests.inc` (`rollup027_ableton_style_keys_...`), `tests/Details190imTests.inc` (0 / Ctrl+E), `tests/Q5fix190rsTests.inc` (track keys) — the `SessionKeys.h` parts; the key-map halves of those tests stay with the key map. Every command's menu key and the Mac MIDI-Map branch (round 190uk) come from the header's switch |
| `tests/support_note.rs` | `tests/Donate190fqTests.inc` (the `SupportNote.h` rules: 7 tests; the app / file / menu / Ko-fi checks stay in C++) |
| `tests/live_record_view.rs` | `tests/Rec177dTests.inc` (the `liverec::audioSpan` and `liverec::LivePeaks` checks; the `takes::place` comparison needs the C++ takes module, not in this crate). Edge tests from `core/LiveRecordView.h`: `maxPeak` counts the pending frames, null channels / empty input, the half-open read window and its clamps, the pending column, the latency / wrap / pre-song-span edges |
| `tests/live_fader.rs` | the measurements in `core/LiveFader.h` (used by `tests/Als190kaTests.inc`; no direct C++ test): the numbers come from the C++ header |
| `tests/item_notes.rs` | `tests/Notes358_190tjTests.inc` (the pure `ItemNotes.h` checks: 4 tests; the window, the .lynx round trip and the 0.1.32 copy stay in C++) |
| `tests/typing_piano.rs` | `tests/Typing168tTests.inc` (notes/layouts; the `KeyMap` `part`/`playsNote` checks are in `tests/keymap_class.rs`), `tests/TypingPlace190bmTests.inc` (all 3), `tests/Issues190qoTests.inc` (the two typing tests) |
| `tests/keymap.rs` | the `findAction` checks in `tests/Details190ihTests.inc`, `tests/Details190ldTests.inc`, `tests/Feat132Tests.inc`, plus the defaults-table shape / no-conflicts checks |
| `tests/keymap_class.rs` | `tests/OsKeys190ukTests.inc` (platform defaults, reserved keys, keys.json migration), `tests/KeySheet190sjTests.inc` (the F1 sheet), `tests/Round190vqTests.inc` (shortcut set), `tests/Q5fix190rsTests.inc` (FL File keys), `tests/Issue12Tests.inc` (user keys win, secondary windows), `tests/Issues167oTests.inc` (issue23), `tests/PrefsTests.inc` (shortcut-manager helpers), the KeyMap checks of `tests/Typing168tTests.inc`; the conflicts / shadowedBy / actionsWith edge laws follow `core/KeyMap.cpp` directly |

Not ported from those files:

* `core/LiveNote.h` has no C++ test; `tests/live_note.rs` covers its packing edge cases (clamping, the serial wrap).

* the full .als document export/import of `mt190o_live_scales_and_the_project_key_in_als`
  (see "Remaining work" above; the LiveScales list, the `keyFor`/`indexFor` round trip and
  the `ScaleInformation`/`InKey` snippet round trip are ported).
* the Span / Strum / Recombine / Arpeggiate / Connect / Chop / Quantize checks of
  `MidiTools190oTests.inc`: the same tools with Live's exact notes are ported from
  `MidiTools190aaTests.inc`.

`cargo test -p lynx-core-h`: all green (141 tests: 9 unit, 8 controller, 7 HeldNotes, 7 LiveKeys, 9 SessionKeys,
7 KeyMap defaults, 20 KeyMap class/sheet/platform, 8 TypingPiano, 3 LiveScales/.als snippet, 7 LiveRecordView,
3 MidiDrop, 5 + 4 + 4 + 2 MIDI-tool, 3 OwnNotes, 3 LiveNote, 12 RemotePlugins, 7 SupportNote, 8 LiveFader,
4 ItemNotes). The LiveFader tests include the law's properties: monotone position → dB/gain, the
`position_of_gain(gain_at(p))` round trip, and the table endpoints; the RemotePlugins ones include the exact
C++ bound, limiter and outbox cases; the KeyMap class tests include the conflicts / shadowedBy / actionsWith
context laws.

## Remaining core headers

* `core/NoteTools.{h,cpp}` (rest): levels, strum/arpeggiate/flip/randomise, limit, selection
  helpers — the Piano Roll part is in `lynx-ui-c/src/note_tools.rs`; not used by this crate.
