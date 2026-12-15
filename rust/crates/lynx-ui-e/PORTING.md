# lynx-ui-e porting notes

The Browser sources this crate owns: `src/ui/Browser*` **except** `BrowserComponent.cpp`
(which is `lynx-ui-b`'s). The pure models behind those files are ported here; JUCE drawing,
the tree widgets and the engine calls stay in the host.

## Ported

| Rust module | C++ source | Notes |
|---|---|---|
| `src/browser_tags.rs` | `src/core/BrowserTags.h` | `cleanTag`, `tagParent` / `tagLeaf`, `splitTags`, the `Store` (names + item → tag keys, `set` / `add` / `rename` / `remove` / `moved`, Any / All filtering with parent tags, text round trip), the `TagNode` tree, `completeQuery` (Tab completion), `#tag` query parsing and `nameHasWords`. Used by `BrowserTagsLive.inc` and `BrowserQol190qiParts.inc`. |
| `src/browser_places.rs` | `src/core/BrowserPlaces.h` | FL 2026's six tabs (ids, order, names, root and filter rules) and Live's sidebar (`Group` / `Category` / `Entry`, the Library order, places, and the category → root / filter / plugin rules). `RootKind` and `ContentFilter` are reused from `lynx-ui-b::browser::view`. Used by `BrowserTagsLive.inc`. |
| `src/browser_send.rs` | `src/core/BrowserSend.h` | "Send to selected channel or focused plugin" (`Item` / `Channel` / `Action`, `decide`) and FL's preview length (`Range`, `range`, `fadeSamples`, `fadeGain`). Used by `BrowserComponent.h`. |
| `src/browser_preview.rs` | `src/ui/BrowserComponent.cpp` (`PreviewStrip::position` / `isPlaying`) | The preview strip's progress: the MIDI player's progress, "Preview in time" (clamped, negative = finished), FL's 5 seconds from a Shift+Click start or the whole file, and the `limit`. The engine's timing and the drawing stay in the host. |
| `src/browser_double_click.rs` | `src/core/BrowserDoubleClick.h` | Whether a double click on an audio file adds a new channel: the `browser.doubleClickAdds` extra (off by default), always on in the Clip-launch layout. Pure `adds_on_double_click` plus the global switch. |
| `src/midi_preview.rs` | `src/core/MidiPreview.h` | The MIDI preview schedule (notes → timed on / off events, cap, off-before-on order) and the `Player` (`advance` / `stop` / `done`). Used by `BrowserQol190qi.inc`. |
| `src/browser_collections.rs` | `src/core/BrowserCollections.h` | The seven colour collections, their labels, item bit masks, number-key `toggle` / `label` / `clear`, the collection search, the settings text, the old starred file and moved paths; plus `BrowserComponent::collectionMatches` (the search results after the file test, tab filter, chosen types and hidden folders). Used by `BrowserComponent.h`. |
| `src/search_index.rs` | `src/core/SearchIndex.{h,cpp}` | The in-memory + file index (dirty-folder refresh, `find`, complete trees, rebuild sweep, `adopt`, text form). Identical to `lynx-core-g::searchindex`, vendored because `lynx-core-g`'s transitive `lynx-dsp` does not compile right now; dedup when it does. |
| `src/search_service.rs` | `src/core/SearchService.{h,cpp}` | The background worker: newest-first searches, partial walks that stop between folders (never killed), the re-check pass after a search, rebuilds, external-indexer reload, per-key `folder_matches` cache, `wait_idle`. Used by `BrowserComponent.cpp`'s search row. |
| `src/loop_keywords.rs` (+ `loop_keywords_vocab.rs`) | `src/core/LoopKeywords.{h,cpp}` | The 88 keyword vocabulary (generated from the C++ column tables), `describe` / `words` / `keywordsOfWords`, the `Filter` + `matches` + `keywordCounts`, tempo ranges/bounds, `tempoText` / `keyText` / `loopBars`, the button `Layout`, the factory-source hook. Its tempo/key come from the name: the `keyInName` and `explicit/bareNameTempo` slices of (unported) `KeyFollow` / `PreviewTempo` are ported here as `key_in_name` / `explicit_name_tempo` / `bare_name_tempo`; their audio detection is not. |
| `src/browser_tags_live.rs` | `src/ui/BrowserTagsLive.inc` (as data) | Tab-icon geometry per tab, the row star, `TagsButton` width/text/hint/states/actions, `TagsPanel` chip layout (wrap, tree order, Simple picked-first, empty note), mouse decisions and hints, `LiveSidebar` row tops / entry-at / selected / labels / icon names / mouse decisions / hints. |
| `src/browser_qol.rs` | `src/ui/BrowserQol190qi.inc` + `BrowserQol190qiParts.inc` (as data) | `MidiPreviewPlayer` constants, BPM floor, progress and stop decisions, `is_midi_file`, `SearchGhost` text/placement, Tab acceptance, the completion suggestion (`suggestion_tags` / `search_suggestion` / `accept_suggestion`), `FileTypesPanel` toggle logic + layout + window title/id, and `userHides` (the type filter + hidden-folder names, with the root lookup). |
| `src/browser_rows.rs` | `src/ui/BrowserComponent.cpp` (the anonymous namespace's row helpers) | The parts `lynx-ui-b::browser::component` does not port: `isAudio` / `isListed`, `lists` (the tab filter + chosen types, folders always), `iconFor`, the Current-project `Category` order / name / hint / icon, `rootColour`, and `readable` (the HSB change as ARGB). The JUCE `Icon` and `Colour` types stay in the host. |
| `src/browser_tree.rs` | `src/ui/BrowserComponent.cpp` (`rowHint`, `nothingFoundText`, `generatorRowHint`, `rowName`, `projectMatches`, `select`'s picture rows, `openSelected`, `categoryRow` / `categoryOpen` / `openProjectSections`, `showMenu`'s item branch) | Row hints (the layout / setting switches come in as data), the empty-result text, the picture-line navigation, left / right on a folder, the PROJECT tab search (History skipped, `search::matches` on the label, listing order), the Current-project section rows, and the item row menus as data. The tree, the engine and the menu callbacks stay in the host. |
| `src/browser_keys.rs` | `src/ui/BrowserComponent.cpp` (`step`, `findMatch`, `typeToJump`, `noteLocation` / `walkHistory`, `selectionKey` / `restoreSelection`, `FocusWatcher::mouseDown`, `runSearch`'s branch) | Up / Down (Shift skips folders), F3's wrapped search match, type-to-jump (on `lynx-platform::type_ahead`), the 64-place history, the selection kept across a rebuild, the click that leaves the search box, and the search route (similar, loops, tags, empty, project, collections, worker). |
| `src/browser_drop.rs` | `src/ui/BrowserComponent.cpp` (the drag descriptions, `isBrowserDrag` / `draggedFile` / `draggedPattern` / `isGeneratorDrag` / `isEffectDrag` / `draggedGenerator` / `draggedEffect`, `isInterestedInFileDrag`, `rowAt` / `dropFolderRow`) | Drag payload parsing, the plugin drag state as data, the files the Browser takes, and the folder an outside file drop lands in. |
| `src/key_follow.rs` | `src/core/KeyFollow.{h,cpp}` | `key_name`, `detect_key` (8192-point Hanning FFT, spectral peak chroma, Krumhansl–Kessler major/minor profile correlation), `loop_key_of`, `set_loop_key`, `set_follow`, `shift_of`, `asks_to_set_key`, `project_key_for`; re-exports `key_in_name` / `LoopKey` from `loop_keywords`. |
| `src/preview_tempo.rs` | `src/core/PreviewTempo.h` + `AudioEngine::previewFile`'s in-time branch | `Source`, `Found`, `off_beat`, `name_tempo`, `quick` (ACID + name), `worth_detecting`, `accept_detection` (detector threshold filter), `find_tempo` (quick then detect), `preview_action` (play / start in time / prepare), `stretch_ratio` (octave folding), `samples_to_next_beat`; re-exports `explicit_name_tempo` / `bare_name_tempo` from `loop_keywords`. |
| `src/browser_scope.rs` | `src/ui/BrowserComponent.cpp` (`searchRoots`, `showsRoot`, `activeFilter`, `FileTree::selectedRoot`, `mergedInto` / `withMerged` / `similarScope`) | Which folders a search covers: the selected folder (merged), a Live collection's folders, the places a tab / Live entry shows (Templates adds the user folder), the shown collections on STARRED, else this Browser's roots. Directory checks and the collection store come in as data. |

## Tests

`cargo test -p lynx-ui-e` runs 105 tests, all green:

- `browser190iz_*` and `picker190qi_search_tab_completion` / `picker190qi_tag_tree_and_batch`
  (`tests/Browser190izTests.inc`, `tests/Picker190qiTests.inc`)
- `browser190iz_*` for places and send / preview (`tests/Browser190izTests.inc`)
- `picker190qi_midi_preview_schedule` (`tests/Picker190qiTests.inc`)
- `live190ce_*` / `live190cy_*` for collections (`tests/LiveBrowser190ceTests.inc`)
- `browser162_*` / `browser164_*` for the search worker + index (`tests/Browser162Tests.inc`),
  plus the UTF-8 / refresh / round-trip tests carried with the vendored `search_index`
- `loops190kf_*` for loop keywords (`tests/LoopBrowser190kfTests.inc`)
- `issue323_190se_*` for double-click adds (`tests/Issues190seTests.inc`)
- the tags-live / QoL panel decisions (`BrowserTagsLive.inc`, `BrowserQol190qi.inc` behaviour),
  including `user_hides` (types, hidden folder names, the root lookup)
- the row helpers: audio / listed files, `lists` (filter + chosen types, folders), row icons, the
  Current-project categories, the root colours and the readable-colour HSB change
  (`BrowserComponent.cpp`'s anonymous namespace)
- the preview strip's progress: the MIDI player, "Preview in time", FL's 5 seconds from a
  Shift+Click start, the whole file (`PreviewStrip::position` / `isPlaying`)
- `browser190iz_*` for `collectionMatches`: a collection's search results still pass the file
  test, the tab filter, the chosen types and the hidden folders
- the row hints, empty-result text, row names, picture-line / left-right navigation, project section
  rows and item menus (`browser_tree`), and the PROJECT tab search (History skipped, query
  matching, listing order)
- `simple190ds_*` for `key_follow` (`tests/SimpleNext190dsTests.inc`)
- `audiox190aq_*` for `preview_tempo` (`tests/AudioX190aqTests.inc`)

## Already ported elsewhere (skipped)

- `src/core/BrowserView.h` and `src/core/UserFolders.h`: `lynx-ui-b::browser::{view, user_folders}`
  (`tests/BrowserView163Tests.inc`, `tests/Browser190vhTests.inc`, `tests/Issues190llTests.inc`,
  the file-types / hidden-folder half of `tests/Picker190qiTests.inc`).
- `src/ui/BrowserComponent.cpp`'s tab / saved-view / search-box / row / history logic:
  `lynx-ui-b::browser::component`.
- `src/core/SearchQuery.*`: `lynx-platform::search_query`.
- `src/core/SearchIndex.{h,cpp}` also lives in `lynx-core-g::searchindex` (identical port; see
  `search_index.rs` for why this crate vendors a copy for now).
- `src/ui/BrowserQol190qi.inc`'s "Hide folders named" dialog and file-type rows:
  `lynx-ui-b::browser::dialogs`.

## Remaining

- The actual JUCE painting/widgets of `BrowserTagsLive.inc` / `BrowserQol190qi.inc` (their data is
  above) and `BrowserComponent.h`'s widget / engine members.
- `PreviewTempo`'s audio call into `tempodetect::detect` (`TempoDetect` is ported in `lynx-engine-g` / `lynx-ui-n`); pure composition is ported (`find` with a detector callback, `accept_detection` / `find_tempo`).
- Dedup `search_index.rs` onto `lynx-core-g::searchindex` once that crate's `lynx-dsp` chain
  compiles again.
