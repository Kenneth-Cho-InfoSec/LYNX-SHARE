# lynx-ui-c

Port of the LYNX SHARE C++ UI sources that this crate owns (`src/ui`), on top of `lynx-core` and `lynx-platform`.
The final `juce::Graphics` / `juce::Component` call is left to the host behind the small traits in `src/render.rs`
and in each module.

## First round (10 files)

| C++ source | Rust module | What is ported |
|---|---|---|
| `ui/ColourPicker.cpp` | `colour_picker` | H/S/V model, wheel / strip hit maths, slider and hex entry, before/after preview geometry, the picker pop-up's OK/Cancel/Escape state machine, the "Change color" menu data |
| `ui/TrackIcons.cpp` + `core/TrackIcons.h` | `track_icons` | The icon set (FL index + English name per icon), FL index ⇄ icon mapping with the "closest icon" fallbacks, the picker's word search (English or translated, word starts only), the grid's layout, hit testing, hover / pick, and the picker's search / Enter behaviour |
| `ui/GroovePoolComponent.cpp` | `groove_pool` | Column layout and hit testing, row / scroll maths, the value drag (2 px per percent), double-click defaults, delete key, base menu ranges, the factory-groove menu grouping, pool height (the groove model is `lynx-core`'s) |
| `ui/MenuEditorPage.cpp` | `menu_editor` | The menu box (main + context menus and their submenus), the rows from `menu_custom`'s store, show/hide, move, separators, colour, reset, button enabled states, Alt+Up/Down and Space, clicks in the check box, submenu double click, layout |
| `ui/AutoLookEditor.cpp` + `core/AutoLook.h` | `auto_look` | The name rules (contains / starts with / is, targets), matching and first-match lookup, follow-after-rename (only names the edit actually added), apply-to-project, the settings text, and the editor's row edits and layout |
| `ui/NotesPanel.cpp` + `core/ItemNotes.h` | `notes_panel` | The notes targets (project / track / insert / marker / clip), validity, clip-note sharing and compaction, the pinned follow, describe texts, and the type-commit state machine (pause, focus loss, target change) |
| `ui/SampleProperties.cpp` + `core/SampleProps.h` | `sample_properties` | Tempo ↔ length, quick tempo estimation, Limit, pitch rounding, detected pitch, accepted rate / tempo, 16-bit conversion, channel changes, Accept, the form model, the sampler keyboard's key geometry / hit testing / range drag, and the DFM control table |
| `ui/AudioCheck.cpp` + `core/AudioCheck.h` | `audio_check` | The four verdicts, the "try next" device ranking per OS, the level bar's dB scale, the panel's stage machine, advice texts, snapshot states, height and layout |
| `ui/HowTo.cpp` | `how_to` | The guide table (id, title, Learn slug and four/five steps per window), the language-aware lynx-share.com URLs, the card height from measured line heights, the button layout, the step rows, and the anchor area rule |
| `ui/Notices.cpp` | `notices` | The notice card model (stripe by kind, hold time, hover keeps it, height, buttons), the queue (id replaces, at most three, a host switch clears), the lower-right stacking, and the two worded notices |
| `ui/DeleteFade.cpp` | `delete_fade` | Ghost colour (HSL lightness clamped 0.55..0.80), opacity curve/lifetime, add/widen/256-cap guards, dirty-area union, tick prune, freeze-for-snapshot, and draw commands (grow, fill/stroke alpha) |

`src/render.rs` holds the rendering seam: `Rect` (the JUCE `Rectangle<int>` operations the ports use), the `Paint`
trait (rects, rounded rects, circles, wedges, gradients, text) and `NullPaint` for headless tests. `track_icons` adds
its own `DrawsTrackIcon` trait for the one glyph-drawing call.

## Large components, slice by slice

| C++ source | Rust module | This slice | Still to port |
|---|---|---|---|
| `ui/PianoRollComponent.cpp` (+ `core/NoteTools.h`, `core/NoteEdit.h`, `core/EditorGestures.h`, `core/NoteConditions.h`, `core/EventPaneSplit.h`) | `piano_roll`, `note_tools`, `event_pane` | Key rows (scales, folding, Drum Rack pads, step), grid / snap / screen step, the roll's tick-key geometry, keyboard hit test and click velocity, selection (sorted, unique, channel-scoped), note hit testing and hover zones, ghost notes, stretch handle, mute / porta edits, the note-property lanes (velocity, pan, fine pitch, release, Mod X/Y, Chance, velocity range, ratchets, ratchet velocity, condition presets, MPE slide / pressure), lane value texts, lane painting, zoom (time and key, anchored), scroll clamping, press-action laws, the knife, channel stepping, operation / discard-lengths rules, the Ratchets / Condition menu data, the press routing (keyboard / ruler / velocity / grid / zoom wheel / divider), selection and box-select modes, ruler and key-range selection, the move / resize / left-resize deltas with their locks, the erase / mute / knife / paint / drum-paint drags, the velocity lane drags and line values, hold timing (ring at 390 ms, fire at 750 ms) and the right-hold knife rule; `note_tools` has chord grouping, strum, arpeggiate, flip, repeat, the selection helpers and the note / chance groups; `event_pane` has FL's divider fraction, snap and 46 px rule, alternate / default places, the settings text and the stacked-lane rectangles | the MPE curve editing, scripting, the note inspector, ghost-channel menus, the channel box menu, chord / scale stamps in the paint path, the glue / copy hold effects, and the paint bodies |
| `ui/Theme.cpp` (+ `core/ThemePalette.h`, `core/ThemePalette.cpp`) | `theme` | `Palette` derivation from accent + background, WCAG contrast floors, unified `button_look` state language, `with_grid_intensity`, `menu_colours`, `tall_menu_break`, `lit_step_colour`, `with_adjustments`, `with_dots`, `adjusted_palette`, `default_track_colour`, `muted_accent`, `parse_hex` / `to_hex`, `built_in_themes` | JUCE LookAndFeel / Component painting glue in `ui/Theme.cpp` |
| `ui/SessionMixer.cpp` (+ `core/SessionMixer.h`, `core/HardwareOutput.h`'s `outputChannelsOf`, `core/Rack.cpp`'s volume taper) | `session_mixer` | the layout model (returns, Sends rows, classic + Live section heights, wanted height, return columns, View › Mixer Controls menu) and the strip model (volume dB box, Track Activator, exclusive Solo/Cue + Cue output separateness and tapers, Monitor buttons, Audio To with loop refusal, return letters/titles, return send enable + Pre/Post, send knobs, Track Delay) | `strip_of` (needs `detailchain::forTrack`), the strips' painting and drags |

## Tests

`cargo test -p lynx-ui-c` → **274 passing**, 0 failing. They are derived from the matching C++ checks where those
exist (`Mixer168hTests.inc` for the icon mapping, `Issues190ngTests.inc` for the icon search, `Issues190odTests.inc`
for the auto-look rules, `EvPane190fzTests.inc` for the event pane, `Details190lxTests.inc` for the graph lanes,
`Curves190bwTests.inc` for FL's level scaling, `Rea143aTests.inc` for the Euclidean and humanize tools,
`Gaps190kfNativesTests.inc` for the sample properties, the audio check and notes tests,
`LiveScr190drTests.inc` / `ClipLaunch190kcTests.inc` / `Rack190ncTests.inc` for the session mixer,
`Toolbar170eTests.inc` for `step_edit`'s step writer and step length) and
otherwise assert the ported laws directly (layout, clamping, drag values, state machines, round trips).

`src/step_edit.rs` ports `core/StepEdit.h` (the Step edit note writer and `stepLength`); it is editor input
logic used by the piano roll, kept here with it. `src/session_ring.rs` ports `core/SessionRing.h` (the
controller pad matrix's ring: clamping, moving, paging, hit test and reveal). `src/insert_mark.rs` ports
`core/InsertMark.h` (Live's insert marker pulse colour and its bars.beats.sixteenths / m:ss:ms texts).
`src/smart_tempo.rs` ports the pure slice of `ui/SmartTempo190pf.h`: the preview graph's axis
bounds (floored/ceiled ±2), plot rect, bar columns, smoothed line points and bar labels; the
window's beats-per-bar clamp, downbeat shift and pulse tempo factors, Smooth slider/row layout,
the replan text (blocked / no bars / BPM range, the 0.5 ms on-the-downbeat wording, the unwarp
sentence) and Follow's enabled state; plus `smartTempoAudio`'s mono mix and clip guards. The
analysis/plan is `lynx-engine-i`'s `smart_tempo` (arriving here as `PlanSummary`); the AlertWindow
and sample loading stay host glue. Tests from `tests/ChordLane190pfTests.inc`'s Smart Tempo cases.

## Notes

- These core models are not ported in `lynx-core` yet, so this crate carries them until they are: `trackicons`
  (`TrackIcons.h`), `autolook` (`AutoLook.h`), `sampleprops` (`SampleProps.h`), `itemnotes` (`ItemNotes.h`),
  `audiocheck` (`AudioCheck.h`) and `howto` (`HowTo.cpp`'s table). Each is a plain data / function model with no
  JUCE, so moving it to `lynx-core` later is a straight move.
- `GroovePool`, `NotesPanel`, `ItemNotes` and `AutoLook` interact with `lynx-core`'s `Song` directly.
- The Piano Roll slice carries `noteRows` / `scales` (`NoteTools.h`), the grid helpers and quick note operations
  (`NoteEdit.h`) and the condition preset table (`NoteConditions.h`), all in `piano_roll`, until `lynx-core` has them.
  It reuses `lynx-core`'s `Note`, `Pattern`, `pianokeys` and `nolength`, and `lynx-platform`'s `zone_at`.

## Remaining

The large component files of `src/ui` are still to port, largest first: `ChannelSettings.cpp`, `PluginEditors.cpp`, `AudioEditor.cpp`, `ProEditors.cpp`, `ClipGridComponent.cpp`,
`DetailView.cpp`, `SettingsPages.cpp`, `SlicexEditor.cpp`, `RackEditor.cpp`, `SimpleDock.cpp`, `VisualEditors.cpp`,
`Toolbar.cpp`, `ExportDialog.cpp`, `NewtoneEditor.cpp`, `PluginWindow.cpp`, `HelixEditor.cpp`,
`VfxEditors.cpp`, `PatcherEditor.cpp`, `AutomationUi.cpp`, `DirectWaveEditor.cpp`, `SettingsDialog.cpp`,
`FacetEqEditor.cpp`, `TrackerComponent.cpp`, `Icons.cpp`, `MidiToolsPanel.cpp`,
`NoteToolDialogs.cpp`, `PolyEditor.cpp`, `AudioEditorTools.cpp`, `ControllerEditors.cpp`, `Workspace.cpp`,
`WindowOwner.cpp`, `ThemeSettings.cpp`, `MotionOverlay.cpp`, `PluginSkin.cpp`, `SimpleWorkflow.cpp`, `DemoMode.cpp`,
`FlExtraEditors.cpp`, `DanceView.cpp`, `Updater.cpp`, `ClipAudioPanel.cpp`, `NativeChild.cpp`, `AdrWindow.cpp`,
`VideoTracks.cpp`, `EventEditor.cpp`, `Controllers164.cpp`, `WorkflowExtras.cpp`, `SoundFontEditor.cpp`,
`EditorTools.cpp`, `FruitySlicerEditor.cpp`, `TouchKeyboard.cpp`, `PluginPickerView.cpp`, `ChordHelper.cpp`, …
