# lynx-ui-q: porting notes

Owned `src/ui` files: `Loop*`, `Starter*`, `Demo*`.

## Ported here

### `src/ui/DemoMode.cpp` / `.h` -> `src/demo_mode.rs`

The non-drawing state and decisions of `--demo`:

- `active` / `set_active`, the virtual keyboard's name, the export target (`set_export_target` / `take_export_target`).
- `operations()`: the operations `--demo` adds to the Remote Control API.
- `is_local_relay`: loopback relay URLs only (`http` / `ws`, a real port).
- `menu_text`: a menu item's text without shortcut, `&` mnemonics or trailing dots.
- `parse_param_target`: `param:channel.<c>.<p>|volume|pan` and `param:insert.<t>[.<slot>].<p>|volume|pan`.
- `keys_of`: `mods` to key flags (`SHIFT`, `CTRL`, `ALT`, `CMD`).
- `text_arg`: the required / optional string arguments (non-empty, at most 200 characters).
- `Rect`, `PointF`, `point_in`, `drag_path` (the smoothstep path of `ui.drag`).
- `format_of`: the export formats.
- `parse_midi_events`: `midi.input` validation, clamping and note-on/off / controller scheduling.
- `route_kind`, `validate_route`, `route_level`: `mixer.route`.
- `LiveSessionState` / `state_name`, `session_name`.

Not ported (JUCE / engine glue): component lookup and description, peer gestures, timers, popup menus,
clip / poly editor windows, export and save, plugin scanning, the live session manager.

### `src/ui/LoopStarterWindow.cpp` / `.h` -> `src/loop_starter_window.rs`

- `category_label`, `categories_for` (the genre's kit, then the usual categories).
- `current_loop_pattern`, `channels_here`, `genre_of`.
- `builtin_drum_for`, `apply_sample`.
- `remember_recent` (the re-roll's sample memory), `dice_channels` (selected vs all, the single-channel rule),
  `replace_targets` (locked channels stay when replacing many).
- `ideal_height`, `shown_key` (the change key), `info_text`, `next_pattern_name`.
- `row_name`, `row_tooltip`, `item_index`.

Not ported: opening the window, the JUCE controls / layout / painting, the file-system configuration
loading, the FL sample library, the random source and `loopstarter::generate` / `pickSample` / `generateSteps`
/ `apply` / `sendToPlaylist` (the core generator; it needs the FL preset data and the song edit model).

### `src/ui/LoopBrowserPanel.inc` + `src/ui/LoopBrowserParts.inc` -> `src/loop_browser.rs`

The panel's non-drawing logic and the pure `core/LoopKeywords` helpers it calls:

- Sizes (`PAD`, `ROW_H`, `CAT_H`, `KEY_H`, `KEY_PITCH`, `COLUMNS`, `HEADER_H`), `Rect`, `Point`.
- `height_for` (the grid's rows that fit and its scroll), `layout` (every box and visible keyword button),
  `cell_at`, `grid_cells`, `grid_rows`.
- Mouse reducers: `mouse_down`, `mouse_up` (click to pick / unpick, dimmed keywords, drag to swap),
  `wheel`, `category_mask`, `types_toggle`.
- `Layout` (the keyword layout): `swap`, `place`, `to_text`, `from_text`.
- `Scale` and `scale_name`, `AUDIO` / `MIDI` / `PATTERN` / `ALL_TYPES`.
- `tempo_ranges`, `tempo_bounds`, `root_distance`, `loop_bars`, `tempo_text`, `key_text`.
- `simple_loop_detail`: the Simple layout's "4 bars · Synth · Moody, Bright · 149bpm · B" row.

Not ported: painting (icons, colours, fonts), popup menus, prefs, the Browser's search service, the
`LoopLengths` background thread (JUCE audio format readers), tag / collection stores and the file tree.

## Duplicates found in other crates (skipped)

- `src/ui/LoopInfo.cpp`'s `rowText`, the cache text and `Shared::request` filtering are already in
  `lynx-platform::loop_info` (`row_text`, `request_paths`, `to_text` / `from_text`, `Cache`).
- `LoopStarterWindow` as a tool-window kind is already in `lynx-ui-m::window_host`.

## Matching tests

- `tests/LoopBrowser190kfTests.inc` tests `core/LoopKeywords` (vocabulary, `describe`, filters). That core
  module is not one of the owned `src/ui` files and is not ported here; the panel-side helpers it exercises
  (`Layout`, `Scale`, `tempoBounds`, `rootDistance`, `loopBars`, `tempoText`, `keyText`) are ported with tests.
- `tests/LoopStarter168bTests.inc` tests `core/LoopStarter` (`FlRand`, step tokens, presets, generation). That
  is the generator behind the window, not the window's UI logic; it is not ported here.
- `tests/Demo190bmTests.inc` tests `core/ShowcaseSong` (the demo project's mix), not `DemoMode`; there is no
  `DemoMode` test file.
- `tests/LoopAnalysis190kxTests.inc` covers `LoopAnalysis`, already in `lynx-platform::loop_info`.
- `tests/LoopWrap167qTests.inc` and `tests/Cliploop190ufTests.inc` are clip looping, unrelated to the Loop
  Browser.

## Test output

```
$ cargo test -p lynx-ui-q
running 36 tests
test result: ok. 36 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

## Remaining work

- The JUCE halves of all three files: painting, child controls, menus, prefs, timers and window opening.
- The Loop Browser's `LoopLengths` reader thread and its Browser / search / tag stores.
- The Loop Starter's configuration loading, sample library, random source and core generator.
- DemoMode's component search, peer gestures, MIDI injection, export / save, plugin scan and live session.
