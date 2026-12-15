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
- `handleDemoOp`'s component-free argument reading: `locate_target` (`menu:` / `text:` / `row:` /
  `panelmenu:` / `settings` / `window:` / `devices`), `controlmenu_target`, `list_limit`,
  `layout_style`, `show_panel`, `welcome_choice`, `cell_selector` and `type_plan`.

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
- `channel_menu`: the "Loop Starter ›" submenu (Sound: replace sample / generate steps / locked; the one-shot categories) with its actions.

Not ported: opening the window, the JUCE controls / layout / painting, the file-system configuration
loading, the FL sample library, the random source and the window's glue to `loopstarter::generate` /
`pickSample` / `generateSteps` / `apply` / `sendToPlaylist` (the generator itself is in `loop_starter.rs`).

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
- `places_menu`, `loop_place_name`, `scale_menu`, `tempo_menu`, `types_menu` (the popup menus' items and
  actions), `loop_categories`, `tempo_choice`.
- `factory_loops_shown`, `describe_loops` (the place-relative words of each loop file), `loop_row_detail`.
- `apply_analysis` (tempo / key filled from the analysis), `unknown_loops` (the capped request list),
  `loop_items_line`, `empty_loops_text`.
- `build_loop_filter` and `apply_loop_filter`: the row building of `applyLoopFilter` (the text / tempo /
  near-key filter, the analysis fill, the keyword counts, the matching rows with their details, the unread
  Simple lengths and the list's message / item line), over `lynx-ui-e::loop_keywords`' `LoopInfo`,
  `Filter`, `matches` and `keywordCounts`.
- `loop_places`: the places the view lists (the SOUNDS tab's roots plus FL's Scores, in root order).
- `loop_lengths_arrived`: the Simple rows updated in place when a loop length arrives.
- `loops_answered` (after its id / shown guard): `merge_factory_loops` (LYNX's own content, only where it is
  listed), `apply_tag_keywords` (a tag that names a keyword gives it and what it implies) and the analysis
  request decision (`unknown_loops`, now over any `AnalysisCandidate`: `LoopInfoView` or `LoopInfo`).
  The stable sort by name is the caller's `sort_by_name`: JUCE's `compareNatural` is the boundary, not
  ported here (other crates already have four Rust implementations).
- `cell_centre`, `keyword_centre`, `num_loops_shown`.

Not ported: painting (icons, colours, fonts), popup menus, prefs, the Browser's search service, the
transport of `LoopLengths` (its state machine is in `loop_lengths.rs`), tag / collection stores and the file tree.

### `src/core/LoopStarter.cpp` / `.h` -> `src/loop_starter.rs`

The generator's pure logic:

- `FlRand` (`next_int`, `uniform`, `triangular`, `shuffle`) and the step-token tables
  (`velocity_of_token`, `shift_of_token`, `octave_of_token`, `semitone_of_token`, `repeat_proportion_of_token`).
- The small JSON reader, `parse_config` (genres, kit weights, tempo range, content, the template's kit slots)
  and `builtin_config`.
- `parse_presets`, `builtin_presets`, `preset_file_name`, `lane_notes` (per-bar variants, shift / octave /
  note / velocity tokens, FL's note repeat).
- `classify_sample`, `fallback_categories`, `Library`, `builtin_drum_for`.
- `pick_tempo`, `suggested_tempo`, `pick_sample`, `generate_steps`, `set_blanks`, `generate`.
- `next_pattern_name`, `apply`, `kit_channels`, `kit_pattern`, `channels_of`, `set_channel_notes`,
  `send_to_playlist`.

Not ported: reading the FL installation's files from disk (the caller passes their contents), the JUCE
sample decoding and the window glue.

### `src/ui/LoopBrowserParts.inc` (`LoopLengths`) -> `src/loop_lengths.rs`

The reader's state machine without JUCE: `seconds` (unknown = -1, unreadable = 0), `request` (no path
twice, known paths skipped), `take_job`, `finish` (stores the result, tells the rows every 32 files and at
the end of the queue), `cancel` and `waiting`. The host owns the thread, the mutex, the change
broadcaster and the audio format reader.

## Duplicates found in other crates (skipped)

- `src/ui/LoopInfo.cpp`'s `rowText`, the cache text and `Shared::request` filtering are already in
  `lynx-platform::loop_info` (`row_text`, `request_paths`, `to_text` / `from_text`, `Cache`).
- `LoopStarterWindow` as a tool-window kind is already in `lynx-ui-m::window_host`.

## Matching tests

- `tests/LoopBrowser190kfTests.inc` tests `core/LoopKeywords` (vocabulary, `describe`, filters). That core
  module is ported in `lynx-ui-e::loop_keywords`; the row building here is tested against its
  `matches` / `keywordCounts`, and the panel-side helpers it exercises (`Layout`, `Scale`, `tempoBounds`,
  `rootDistance`, `loopBars`, `tempoText`, `keyText`) are ported with tests.
- `tests/LoopStarter168bTests.inc` tests `core/LoopStarter` (`FlRand`, step tokens, presets, generation). The
  pure logic is ported in `loop_starter.rs` with the same checks (the FL-installation test aside: it needs
  the FL files, which this crate does not read).
- `tests/Demo190bmTests.inc` tests `core/ShowcaseSong` (the demo project's mix), not `DemoMode`; there is no
  `DemoMode` test file.
- `tests/LoopAnalysis190kxTests.inc` covers `LoopAnalysis`, already in `lynx-platform::loop_info`.
- `tests/LoopWrap167qTests.inc` and `tests/Cliploop190ufTests.inc` are clip looping, unrelated to the Loop
  Browser.

## Test output

```
$ cargo test -p lynx-ui-q
running 106 tests
test result: ok. 106 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

## Remaining work

- The JUCE halves of all three files: painting, child controls, menus, prefs, timers and window opening.
- The Loop Browser's search / tag stores and file tree; `LoopLengths`' thread and audio reader.
- The Loop Starter's configuration loading from the FL installation and the sample decoding.
- DemoMode's component search, peer gestures, MIDI injection, export / save, plugin scan and live session.
