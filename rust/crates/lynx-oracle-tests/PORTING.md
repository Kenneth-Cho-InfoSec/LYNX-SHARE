# lynx-oracle-tests porting notes

Integration tests translated from the C++ oracle suite (`tests/*Tests.inc`, mapped with
`parity/test-index.tsv`) into this crate's `tests/` directory.

## Translated

| Rust test file | C++ source | Cases translated |
|---|---|---|
| `stretch_defer.rs` | `StretchDefer190unTests.inc` | the queue's debounce, superseded-render cancel and result-across-publish rules |
| `groove.rs` | `Groove190fmTests.inc` | `groove190fm_classic_swing_grooves_follow_the_published_steps`, and the commit/extract half of `groove190fm_commit_and_extract_on_playlist_clips` |
| `note_chance.rs` | `NoteChance187cTests.inc` | velocity-range distribution, probability groups (play all / play one), reproducible seeded draws |
| `lmms_import.rs` | `Lmms190txTests.inc` | the container/error checks of `lmms190tx_container_and_errors` |
| `controller_profiles.rs` | `ControllerProfiles190awTests.inc` | the profile checks of `controller190aw_builtin_profiles_parse_and_match_their_files` |
| `fixed_block.rs` | `FixedBlockTests118.inc` | whole-block calls and instrument mode / positions |
| `clip_env.rs` | `ClipEnv190giTests.inc` | gain law, trim/split/own mapping, show/reset/save order, baking to automation |
| `markers.rs` | `Markers165Tests.inc`, `Markers190svTests.inc` | the transport helper (skip/pause/loop/start/quantized jump), plan rules, marker commands, command markers |
| `pattern_blocks.rs` | `PatternBlocks170fTests.inc` | place/paint/erase, played spans, signature bars, move/grab, expand into clips, undo labels, and the `scheduleSong` note ons of the song-mode and blocks+clips cases |
| `comping.rs` | `Comp177Tests.inc` | groups and loop takes, swipe crossfades and back |
| `audio_edit_tools.rs` | `AudioEditToolsTests.inc` | envelope point tools, smooth/filter/sequence, event-edit points |
| `session_ids.rs` | `Session168aTests.inc` | `session168a_uids_normalize` |
| `undo_sp.rs` | `Undo190spTests.inc` | CowVector copies and sharing |
| `range_edit.rs` | `AutoModes190paTests.inc` (RangeEdit cases) | delete on chosen tracks, copy/paste/duplicate, split/move/lane |
| `flp_writer.rs` | `FlpExport171eTests.inc` | the writer reads back (channels, patterns, arrangement, mixer) |
| `playlist.rs` | `Playlist189eTests.inc` | slice insert, trim, time shift |
| `track_clips.rs` | `TrackClips190neTests.inc` | switch default per layout, new clip and the pattern selector |
| `playlist_crossfade.rs` | `Playlist189nTests.inc` | crossfade neighbours, create crossfades, selection, Crossfade selected, Normalize gains |
| `blx_import190jr.rs` | `Blx190jrTests.inc` | JSON/key parsing, MIDI reader, simple track import, missing/found sample files |
| `cpp_oracle.rs` | `Groove190fmTests.inc` + `parity/test-index.tsv` | the Classic swing expected values read from the C++ source, and the index/corpus check (every indexed name is a `TEST (...)` and the reverse) |
| `link_sync_oracle.rs` | `Link190glTests.inc` | quantum/phase/phase-error/next-beat and toggle text read from the C++ source; `follow`, the four tempo-arbiter rules, network-tempo identity (`60e6/545455`) and the MidiPrefs link round trip, mirroring the C++ CHECKs |
| `render_ahead_plan.rs` | `RenderAhead190gqTests.inc` | sub-block plan (loop wrap, song end, pattern mode, marker/pending jumps), expected numbers read from the C++ CHECK lines |
| `tracker_grid.rs` | `Tracker190nwTests.inc` | the editor-model cases: lossless layout, chord / legato / short-note columns, key entry and OFF values, value entry and row insert/delete, selection copy / paste / transpose / interpolate / erase, the text clipboard round trip |
| `true_peak190am.rs` | `TruePeak190amTests.inc` | `extras190am_true_peak_clears_to_silence` (the seeded loud run, `clear()`, then silence) |
| `typeahead170b.rs` | `Typeahead170bTests.inc` | `typeahead170b_letters_step_through_the_items_starting_with_them` (`next_type_ahead` over a categorized menu) |
| `wheel190vy.rs` | `Wheel190vyTests.inc` | `issue437_a_wheel_gesture_begins_after_a_pause` (`WheelGestureLatch` 300 ms rule, incl. the clock-back case) |
| `layout_style184a.rs` | `LayoutStyle184aTests.inc` | all three cases (ids/combo round trip with the exact strings and empty/unknown defaults, workspace files, settings-reader key order) |
| `gain_reduction177d.rs` | `Mixer177dTests.inc` | `pain177d_gain_reduction_meter_only_for_lynx_dynamics` (`reports_gain_reduction` kind lists) |
| `meter_peak_hold.rs` | `UiRackMixerTests.inc` | `meter_peak_hold` (bar fall, hold line, louder-restart, clip latch/reset, negative-as-silence; C++ tick defaults passed explicitly) |
| `keys117.rs` | `Keys117Tests.inc` | `keys117_typing_piano_plays_from_lynx_windows_unless_a_text_field_types` (secondary-window predicate + 'z'/'a' layout handover) |
| `als_colours190ig.rs` | `AlsColours190igTests.inc` | `als190ig_live_colour_table` (the 13 measured swatches, chooser-row greys, 0..70 round trip through `colour_index`) |
| `pdc_current190my.rs` | `Details190myTests.inc` | `details190my_current_track_pdc` (Current track's latency under no source, a selected insert, the Master, C itself, and bypassed) |
| `pin190ao.rs` | `Pin190aoTests.inc` | all three cases (`to_raise` empty/covered/loop-free, `PluginRef::pinned` off by default and part of equality) |
| `browser190vh.rs` | `Browser190vhTests.inc` | the browser-listing, file-types-menu Audio group and chooser wildcard/list cases (every sample extension listed, M4A/AAC included) |
| `hwheel254.rs` | `HWheel254Tests.inc` | `hwheel254_notches_of_the_horizontal_wheel_only` (Windows/X11 notch signs, non-notch rejections, piece/whole path through `normalise_wheel`, 1.5 beats) |
| `keymap_views.rs` | `Gap169kAlignTests.inc`, `LiveLook190jnTests.inc` | `gap169k_align_channel_editors_key` (Shift/Ctrl/plain F12 window actions) and `livelook190jn_info_view_key_is_free_and_global` (Shift+/ in every focus, plain / unbound) |

## Not translated (needs something the Rust side does not expose)

- `StretchDefer190unTests.inc`: `stretch190un_build_keeps_the_instrument_while_the_stretch_renders` needs
  `RackState` internals; `stretch190un_request_key` uses `stretchRequestKey` / `stretchDeferrable`, which are
  not part of the Rust API. `stretch190un_cancel_scope` is already covered by lynx-engine's unit tests.
- `Groove190fmTests.inc`: the scheduler/ALS/clip-grid cases (`play`, `slots of a target`, Live set reading and
  writing) need other modules; the scheduler comparison in the commit case is skipped.
- `NoteChance187cTests.inc`: the .als round trips (ALS exporter/importer), the render case (`RackRenderer`) and
  `nc187c_group_tools` (`notetools` is not ported).
- `Lmms190txTests.inc`: the file-name helpers and `lmmsCreatorVersion` are not in the Rust API; the preset
  rejection has no matching Rust check. The remaining cases assert engine-side mixer/channel fields that the
  model boundary does not expose.
- `ControllerProfiles190awTests.inc`: the embedded-text-vs-files check (the Rust build uses `include_str!`)
  and the Mackie/hub interaction case (needs the hardware surface and hub).
- `FixedBlockTests118.inc`: `underrun_count_prefers_the_driver` (`RtStats` is not ported).
- `ClipEnv190giTests.inc`: the render cases (`RackRenderer`), the FLP/ALS round trips (other modules) and the
  Shift+drag stretch (`PlaylistTrackOps` is not ported here).
- `Markers165Tests.inc`: the `.flp` demo import (needs a file outside the repo) and the export case
  (`exportopts::makeRenderSong` is not ported).
- `PatternBlocks170fTests.inc`: the cases that render (`RackState`'s built song), the export
  options, the key map, and the pattern-list edits whose Song operations (`insertPattern`, `movePattern`,
  `clonePattern`) are not part of this API. (The `scheduleSong` note ons are translated through
  `expand_song`.)
- `AutoModes190paTests.inc` (RangeEdit): the render-plan half (`quickrender` is not ported).
- `FlpExport171eTests.inc`: the other cases drive the whole `Song -> .flp` conversion and `flpexport`
  helpers that are not public in the Rust module.
- `Playlist189eTests.inc`: the track-shift half (`clipops::shift_clips_track` is not ported), source
  selection (`clips_of_source` is not ported) and the header-drop cases (a separate track-modes API).
- `TrackClips190neTests.inc`: the cases that need the engine, ProjectFile or the ALS/FLP exporters.
- `Playlist189nTests.inc`: the piano-roll paint mode and editor-slot cases (UI layer).
- `Comp177Tests.inc`: the remaining cases need renders, the FLP/ALS importers or the app's undo labels.
- `Markers190svTests.inc`: `markers190sv_export_range` (`exportopts` is not ported).
- `AudioEditToolsTests.inc`: the rendering / spectral cases (sample documents and DSP fixtures beyond a simple setup).
- `Session168aTests.inc`: the parts, stand-ins and SHA-256 streaming cases (`SessionParts` / `StandIns` are not
  ported); the guest-copy check inside the translated case is skipped for the same reason.
- `Undo190spTests.inc`: the history / byte-count cases need SongBytes' internals. The C++ writes through
  `a[0] = 9`; the Rust `IndexMut` goes through the read-only `access` path, so the test uses `edit()`, the
  documented write path (the sharing assertions are unchanged).
- `Blx190jrTests.inc`: `blx190jr_region_loop` and the `regionloop::run_of` check need `core/RegionLoop.h`, which
  is not ported yet; `BlxImportOptions.relocations` and `blxSampleFile` are not exposed on the Rust API.
  The array-wrapped revision (`[revision]`) is accepted by the C++ parser but not by the Rust `find_revision`,
  which does not descend JSON arrays; the test is kept as `blx190jr_json_and_keys_array_wrapped` (ignored).
  The C++ `channel.samplePath` check is read through the channel's sampler zone, where the Rust model keeps it.

## Investigated, nothing new added

- `Pdc188e` / `Pdc190hq`: the cases drive `RackState` / `RackRenderer`; `compute_pdc` and the delay line are
  already covered by lynx-core's unit tests.
- `DawProject190jf`: most helpers (`colourOf`, VST preset/state text) are private in the Rust module; the ZIP
  cases are already covered by `zip.rs`'s unit tests.
- `Rea153` (Piano roll chord tools): its chord-detection case is already translated in
  `piano_roll_tools.rs`'s unit tests.
- `FlmImport190bs`: the C++ fixtures are raw FLM bytes built with test-only helpers; the Rust importer takes
  a parsed `FlmProject`, so each case would need a hand-built project rather than a translation.
- `Tracker190nw` / `Tracker190ob` / `Tracker190om`: the editor model is translated in `tracker_grid.rs`; the module-import cases (`.mod`, `.xm`, `.s3m`, `.it`) and the FLP export round trip need the importers / exporter, and the later rounds' summary and automation cases need the module import report.
- `FlmGmsynth190ab` (Gms): the FLM GMSynth engine and its data files are not ported.
- `PianoRollScript190`: `PianoRollScript` is not ported (only the UI crate's porting note mentions it).
- `Link190glTests.inc`: `link190gl_toolbar_group_hidden_in_fl_layout_first_in_order` needs `lynx-ui-n`'s
  `toolbar_layout`; it is already a unit test there, so it is not duplicated here.
- `RenderAhead190gqTests.inc`: the partition and bit-exactness cases need a built `RackState` and renderer.
- `AlsColours190igTests.inc`: `als190ig_import_colours_follow_the_layout` needs the C++ rich-set fixture builder and a full `.als` import; the `alsColour` approximation-palette leg of the table case has no Rust port (`lynx-formats` exposes only Live's table).
- `Browser190vhTests.inc`: `browser190vh_the_simple_folder_plan_keeps_m4a_and_aac_audio` needs `simpletracks::folderPlan`, which is not ported yet.
- `TruePeak190amTests.inc` / `LayoutStyle184aTests.inc` / `HWheel254Tests.inc` / `Keys117Tests.inc`: the parts of these cases already pinned by the owning crates' unit tests (loudness gate bound and bit-exact vectors, layout ids round trip, wheel notch signs, two `secondary_window_plays_note` rows) are not duplicated beyond what the translations above add.
