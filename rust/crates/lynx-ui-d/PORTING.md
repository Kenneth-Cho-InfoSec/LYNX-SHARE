# lynx-ui-d: the Piano roll

Port of the JUCE-free logic of `src/ui/PianoRollComponent.{h,cpp}` (and the helpers it leans on) into
`lynx-ui-d`. The JUCE widgets, menus, windows and the final drawing calls stay host glue; the host
implements [`pianoroll::Render`] for the drawing.

## Ported (this crate)

| Rust | C++ source | What |
|---|---|---|
| `src/pianoroll.rs` | `ui/PianoRollComponent.{h,cpp}` | Layout (grid, velocity lane, ruler, keyboard), view transform (ticks ↔ x, key ↔ y with folded rows), hit testing (notes, edges, ghosts, velocity stems), selection, the mouse state machine (move, resize right/left, box select, erase, mute, knife, paint/brush, velocity draw/line/set, ruler select/seek, pan, key select, keyboard preview), copy/paste (FL's Pattern-layout paste placement), duplicate, quantize, nudge, mute, porta, discard lengths, colour, channel stepping, the keyboard commands, the event lanes (target list and ids, draw / erase, insert controller value), and the `Render` walk. |
| `src/backgroundwave.rs` | `ui/PianoRollComponent.cpp` `paintBackgroundWave` (the pure layout) | The background waveform: ticks a peak spans at the song tempo, and one bar per pixel column (clipped to the grid and the audio, centred, 90 % of the half height, peaks clamped to -1..1). Reading the audio file and drawing stay with the host. |
| `src/noteops.rs` | `core/NoteEdit.{h,cpp}` note half, `core/NoteTools.cpp` `groupOf` / `regroup` | Sort tracking, remove, copy, paste, span, duplicate (bars), quantize / quantize full, clamped move, split (with MPE curve slicing), chop, join (with curve merge), legato, shrink, rotate, monophonic paint, note groups, notes end and the set-length growth on edits. |
| `src/keys.rs` | `core/NoteTools.{h,cpp}` scale helpers | The editor's scale list, `inScale`, `snapToScale`, `stepOnScale`, `moveKeysOnScale`, `KeyRows` (fold to scale, rows of pads) and its `step`. |
| `src/scalesnap.rs` | `core/ScaleSnap.h` | Snap to scale: draw key, scale steps between keys, step key, drag steps and moving a group by steps while keeping its shape. |
| `src/grid.rs` | `core/NoteEdit.cpp` grid helpers | `snapDown`, `snapRound`, `snapNearest`, `screenStep`, `paintStride`, and the Snap box's setting. |
| `src/cliploop.rs` | `core/ClipLoopOps.h` | The MIDI clip's span, Duplicate Loop, Crop Clip and the Velocity lane's seeded Randomize. |
| `src/drawmode.rs` | `core/DrawMode.h` | Draw Mode: the switch and its listeners, the grid cells a drag covers, the steps of one mouse move, and drawing a piece / step / freehand line into an automation point list. |
| `src/trackonly.rs` | `core/TrackOnly.h` | Track-only mode: the switch and active state, which channels want a track, follow, a clip's Piano roll / notes channel, clips following tracks, assign all / without track, and Convert project to Track-only. |
| `src/chordread.rs` | `core/ChordReadout.{h,cpp}` | Chord names (intervals, family scoring, tensions, Roman numerals, novelty) and the panel Readout (delay, note on/off, selection, tick). |
| `src/chordhelper.rs` | `ui/ChordHelper.{h,cpp}` (the model half) | The Chord helper panel's analysis: the selected keys, the context chords before them and the key hint they imply (a pattern key marker, the Piano roll's scale, a Playlist key marker over the clip, or the project key, in that order — a "Black notes" marker means no hint), the related keys and borrowed chords with the pinned relationships first, the FNV-1a recompute cache, key/extension/inversion choices, inserting a voiced chord after the selection, the hover preview's dwell-and-move stages, the row texts (key, signature, chord, movement, detail, mood, hint) and the three looks' geometry (areas, chips, stars, side items, row hit-testing, wheel scrolling, demo cells). Painting, the key/mode menus and the timer stay with the host. |

Not re-ported because they already live elsewhere: `lynx-core`'s `song::nolength`, `song::noterepeat`
and `notecurves`; `lynx-platform`'s `piano_roll_tools`, `stacked_lanes`, `event_editor`, `keys`,
`modmap` and `playlist_view::zone_at`; `lynx-editors`' `pianorolltools`.

## Tests

`cargo test -p lynx-ui-d`: 168 passed, 0 failed. They cover the scale / key-row rules (the C++
`Issue14bugsTests` / `ScaleSnap190anTests` behaviour), the note operations (`WorkflowP2Tests`' note
edits), note groups, set-length growth, and the Piano roll's geometry, hit testing, selection,
drag move / resize, Shift selection, brush run, velocity lane, keyboard chop / delete, paste
placement, knife split, right-click erase, the mute tool, ghost hit testing, the event lanes
(target list order, lane ids and kind checks, one event per grid step with the y value, erase and
empty-lane removal, insert controller value at the time selection or the pattern start) and the render walk.
The Draw Mode tests are the C++ `LiveWf190efDrawTests` cases (grid cells, steps along a move, a
flat step with the curve outside unchanged, adjacent and redrawn steps, a bent segment cut, freehand,
an empty / one-point lane, the switch and listeners), and the chord tests are
`Logger181bTests`' (basic names, novelty, Roman numerals, timing, a selection's 2 s, and the
measured FL name samples with sharps, flats and Roman names). Track-only mode's tests are
`Workflow190iuTests`, `Hotfix190qpWfTests`, `Simple190uqTests`, `Sweep190reTests` and
`Discord1124_190quTests`' (follow, assign all, Piano roll and notes channel, clips following
tracks, Convert project). The Chord helper tests are `ChordKey190tyTests`' issue-#369 progression (C, F, Dm7 reading as C Ionian ii7, the hint widening the margin, Am–Dm–E7 as V7, the selected chord's root as the tonic), `KeyRegions190nuTests`' `keys190nu_chord_helper_favourites` (the same pinned relationship in C and in G, "C:maj:5:1"), and the panel behaviours of `ChordHelper.cpp` (hint-source precedence, the recompute cache keeping the chosen key, pinning keys and chords first and only highlighting them with Pinned first off, inserting a chord after the selection with its length and mean velocity, the preview's on/off matching, the row texts, geometry and press dispatch).

The C++ Piano roll tests are largely source-text checks of the JUCE component (widgets, menus,
painting) and are host-side; the model behaviour they assert is what the Rust tests exercise.

## Remaining work

Absent (host glue unless noted):

- **Widgets and windows**: the tool strip, channel / snap / lane / scale / chord / colour boxes,
  the menus, the note inspector, the chord helper's painting and menus (its model is ported) and
  the MIDI Tools windows, the script window, the
  overview bar and scroll bars, tooltips and the hint bar.
- **MPE tab** (per-note pitch / slide / pressure curves and their lane gestures), **stacked
  controller lanes**, the **event-editor divider**, the **Live / Simple layouts**
  (Live grid, footer, velocity controls, MPE lanes), the **clip-launch
  dock's** `fitKeysToNotes` layout and Drum Rack pad rows (the pad rows themselves are modelled).
- **File I/O**: score / MIDI clipboard / MIDI import / file drop. **Audio preview**: the host sounds
  `Preview` events; there is no audio here.
- **Gestures not ported**: click-and-hold (copy / glue / cycle), edge auto-scroll, key / time zoom
  drags, the selection stretch handle, drum painting's cell walk, the listen tool's audio, knife
  hold, touch input, the magic lasso, marker menus and the scale-degree stamp. Esc always clears a
  selection / time selection when there is one. Their state fields
  are not left behind as stubs: the code for them is simply absent.

- **`src/ui/PianoRollScripts.cpp`**: the script menu / job / preview plumbing needs JUCE threads,
  file dialogs and the script engine (`core/PianoRollScript`), which is not ported in this
  workspace; nothing of it is stubbed here.
