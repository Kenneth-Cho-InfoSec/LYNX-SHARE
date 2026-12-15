# lynx-platform-e porting notes

Scope: the non-drawing logic of the UI **Component / Layout / Look** files. The JUCE widgets and the
final `juce::Graphics` draw calls stay in the host as glue.

No file in `src/ui` literally starts with `Component`, `Layout` or `LookAndFeel` (the tree uses names
like `ClipGridComponent.cpp`, `LiveLook.h`, `Theme.cpp`), so the scope was read as those categories
and every existing `lynx-*` crate was checked first.

## Ported here

| Rust module | C++ source | Tests |
|---|---|---|
| `src/track_header.rs` | `src/core/TrackHeaderLayout.h` (all of it) | `tests/Custom190ssTests.inc`, `custom190ss_track_header_elements_and_room` |
| `src/editor_feel.rs` | `src/core/EditorFeel.h` (all of it: edge scroll, view stack, glide, zoom anchor, selection history, keep labels) | `tests/Feel190qeTests.inc` (all cases) |
| `src/live_look.rs` | the non-drawing geometry and colours of `src/ui/LiveLook.h` (knob / mixer knob arcs, down marker rows, power / well colours) | derived from the measured numbers in the source; `LiveLook190jnTests.inc` only covers the `?` key, already ported with the key map |
| `src/clip_grid.rs` | pure layout constants, look metrics, blink/pulse math, launch/follow name tables, and geometry of `src/ui/ClipGridComponent.cpp` (scene field boxes, live-triangle, miniature step ticks and the miniature's clip blocks / playhead line, grid constants) | source-derived geometry/constant/table checks |
| `src/clip_grid_drag.rs` | the drag-description helpers of `src/ui/ClipGridComponent.cpp` (`clipGridDrag`, `playlistClipDragDescription`, `playlistClipDrag`, `playlistClipDragHolds`) | derived from the JUCE string semantics |
| `src/last_tweaked.rs` | `src/core/LastTweaked.h` (`valueText` for the portable units, `levelVolumeText`, the effect-parameter text, the synth/sampler instrument-parameter text; `ChangeFilter`) | `tests/Look162Tests.inc`, `tests/U190heLinkTests.inc`, `tests/Issue12Tests.inc` (synth/sampler units), `look162_lasttweak_value_text` (portable cases and the effect-parameter branch), `look162_plugin_change_filter` |
| `src/master_looks.rs` | `src/core/MasterLooks.cpp` (the look table, the Light/Heavy interpolation, `chain`, `apply` / `remove`, `present` / `custom` / `bypassed` / `setBypassed`, Auto level) | `tests/MasterLooks189kTests.inc`, `simple189k_looks_apply_remove_bypass` (without the FL export) |
| `src/live_grid.rs` | `src/core/LiveGrid.h` (all of it: adaptive / fixed steps, Ctrl+1 / Ctrl+2, value text, `.als` Grid) | `tests/DetailView190hrTests.inc`, `dv190hr_live_grid_steps_and_keys` |
| `src/piano_roll.rs` | the pure helpers of `src/ui/PianoRollComponent.cpp` (key names, black keys, the chord picker's interval table, `chordName`, file-extension checks, layout constants, the `tickToX`/`xToTick`/`keyToY`/`rowFor`/`yToKey` view geometry and zoom laws, the scale-box id decoding, and the bottom lane's `laneValue`/`setLaneValue`/`laneValueText`/`conditionText`) | source-derived checks; `tests/Repeats190pmTests.inc` for the ratchet/condition lane values |
| `src/chord_readout.rs` | `src/core/ChordReadout.h` (all of it: `nameKeys`, the chord families and tension spelling, `noveltyNames`, the `Readout` timing) | texts measured from a run of the C++ `ChordReadout.cpp`; header-derived timing checks |
| `src/toolbar_looks.rs` | pure decisions of `src/ui/ToolbarLooks.inc` (FL tile box, count-in toggle, metronome volume text, cycle action, Live control-bar spacing/centring, Simple name strip, view/undo toggles, backdrop stamp) | source-derived pure-decision, strip, and stamp tests |
| `src/tracker_looks.rs` | pure logic of `src/ui/TrackerComponent.cpp` (toolbar / grid constants, channel colour, digit counts and field widths, field names, column / track geometry and placeholder texts, row geometry, `hitAt`, chunk hash `mix` / `bits`) | source-derived constant, width, geometry and hit-test checks |
| `src/chord_strip_view.rs` | pure geometry of `src/ui/ChordStripView.h` (panel heights, top bar / ruler / tab / blocks / bottom areas, a block's rectangle from its ticks, the note-line box and key mapping, the key range, hover hit testing, block sub-areas; the alternatives panel's geometry and click routing, the candidate window, ruler ticks, tab width, the Names switch areas, the top-bar tooltips, the MIDI-learn gate and the `chordTypes` table) | source-derived area, tick, key, hover, alt-panel, ruler, names-switch, tooltip/gate and chord-type checks |

API notes:
- C++ default arguments are split into names: `body` (cap `FADER_MAX`) / `body_capped`,
  `smooth_speed` (24 px zone) / `smooth_speed_zoned`.
- C++ mutable globals become atomics or a `Mutex` guard: `trackheader::current()` returns a guard
  (plus `current_snapshot` / `set_current`), `keeplabels::on()` / `set_on`,
  `zoomanchor::lynx_keys()` / `set_lynx_keys`, `glide::in_tests()` / `set_in_tests`,
  `edgescroll::button_held_for_tests()` / `set_button_held_for_tests`.
- `juce::var` drag descriptions are plain strings. `String::getIntValue` / `getHexValue64` are
  reproduced (leading whitespace and sign, digits until the first other char, 0 when none).
- `Feel190qeTests.inc` also cross-checks `gesture::zoomAnchored`; that module is in `lynx-ui-j`, not a
  dependency of this crate, so the equivalent anchor invariant is checked directly.

## Already ported elsewhere (skipped)

- `core/PluginLayout.{h,cpp}`, `EngineLayouts.cpp`, `PluginLayoutSynths.cpp`: `lynx-pluginmodel`
  (`pluginlayout.rs` + generated `pluginlayout_data.rs`).
- `core/ToolbarLayout.h`: `lynx-ui-n` (`toolbar_layout.rs`).
- `core/RackLayout.h`: `lynx-core-e` and `lynx-ui-b`.
- `core/LayoutStyle.h`: `lynx-core` (`layoutstyle.rs`).
- `core/MixerLayout.h`: `lynx-platform` (`mixer_layout.rs`).
- `ui/MainComponent`, `BrowserComponent`, `ChannelRackComponent`: `lynx-ui-b`.
- `ui/MixerComponent`: `lynx-ui-f`. `ui/GroovePoolComponent`: `lynx-platform` / `lynx-ui-c`.
- `ui/AutoLookEditor`: `lynx-ui-c`. `ui/PluginSkin`: `lynx-ui-l`.
- `ui/Theme.cpp` / `ThemeSettings.cpp` / `LiveClipLook.h` / `PickerLook.h` / `SimpleLook.h`:
  `lynx-platform` (`theme_palette`, `theme_look`, `theme_text`, `theme_settings`, `live_clip_look`,
  `picker_look`, `simple_look`).
- `ui/PlaylistComponent.cpp`: `lynx-ui-b` (`playlist.rs`), `lynx-platform` (`playlist_view.rs`),
  `lynx-ui-i` (`view.rs`).

## Remaining work

- `src/ui/ClipGridComponent.cpp` / `PianoRollComponent.cpp` / `TrackerComponent.cpp`: the rest is
  entangled with the JUCE components and `AudioEngine` (widgets, menus, painting, drag state). The
  pure helpers ported above (`clip_grid_drag`, `clip_grid` scene-field/miniature/triangle geometry
  and constants, `piano_roll`, `live_grid`, `tracker_looks`) are the pieces that stand alone;
  extracting more needs the engine and UI host interfaces first.
- `src/ui/LiveLook.h`: the `juce::Graphics` draw calls (`drawKnobDirect`, `drawMixerKnob`, ...) stay
  host glue; their geometry is in `live_look.rs`.
- `src/ui/ToolbarLooks.inc`: toolbar wiring and painting (buttons, menus, `MainComponent` members); pure layout/decision helpers are in `toolbar_looks.rs`.
- `src/core/LastTweaked.h`: done — the synth / sampler instrument-parameter text uses the
  `lynx-core` tables (`synthparams` / `samplerparam`), and `value_text_song` is the full
  `valueText(song, …)` including the effect-parameter bounds checks. The context-free
  `value_text` keeps `""` for effect / instrument parameters.
- `src/core/MasterLooks.h`: the FL export of a look remains (needs `FlStateWrite` / `FlpExport`,
  which are not dependencies of this crate). The chain, apply / remove / bypass / custom and Auto
  level are ported.

## Test

`cargo test -p lynx-platform-e` -> 75 passed, 0 failed (lib).
