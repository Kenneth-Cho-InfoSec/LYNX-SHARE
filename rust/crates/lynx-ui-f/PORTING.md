# lynx-ui-f

The `Mixer*` files of `src/ui` except `MixerComponent.cpp` (owned by `lynx-ui-b`).

## Ported

- `src/ui/MixerComponent.h` → `src/mixer_component.rs`: the pure header logic - the strip constants, the VCA
  and Current pseudo strips (`vca_strip` / `vca_index`), the extras' heights (correlation bar, peak value box),
  the EQ control codes (`is_eq_param` / `is_eq_point`), FL's insert-list choice and row metrics, the strip
  widths (Master, Current, a folded group's tab) and the title bar's widths, and the meter level a strip shows.
  Also the title bar's pure models: the mixer layout drop-down items in FL's order (`layout_menu_items`), and
  the S / M switch chips' look and bounds (`ChipLook` / `chip_look` / `chip_bounds`).
  The meter extras: the waveform view's history (`MeterWaves`: 512 rows at 70 a second, the loudest peak a row,
  the rows since sound, the 16-row clamp, the dirty union of the live wells) and the correlation / peak-value
  frame (`Extras`: the 15 Hz turn, the ~300 ms correlation smoothing from the tap's sums, the tenth-of-a-dB
  peak values, the shown values and the boxes to repaint). The loudness panel's plate, Reset and bar areas.
- `src/core/MasterLoudness.h` → `src/loudness.rs`: the single-threaded `MasterLoudness` model over `lynx-dsp`'s
  `Meter` (off measures nothing, a fresh measurement on enable / reset / rate change, a publish every 100 ms),
  its `Reading`, `measured` and `format_loudness` (`--.-`, never `-0.0`), and the panel's scale: the LUFS bar
  position, its 6 LU ticks and labels where the text fits, the short-term fill, the integrated line and the
  title / caption / value boxes.
- The `EffectsPanel` model the header declares → `src/effects_panel.rs`:
  - FL's effect slot list: `effect_row_count`, 10 rows in view of up to 25, the first row in view, the slot /
    mix / LED / arrow bounds, the list, its scroll bar and the "+" tab, scrolling, reveal, hit testing, the drag
    target and the wheel law (through `lynx-platform`'s `slot_wheel_steps`);
  - the input row above the slots: the arm switch and input source box bounds (the Master's box lines up with the
    slots) and what a point is over (`arm_bounds` / `input_box_bounds` / `input_at`);
  - the selected effect's editor: the knob grid (3 or 4 columns, rows fitted to the height), the effect's
    bottom edge, the volume gate's 32 step bars and the step / level under a point, the vocoder's band count,
    band bars and snapped levels, LYNX Tune's note keyboard (key rectangles, the black keys on top, the
    toggled parameter), the knob under a point, the mix knob under a point, the title row above the
    selected effect's controls and the FX switch's bounds;
  - the "+" tab's menu items and their enabled states, the drop target of an effect dragged over the list
    (replace / empty row / append), the slot under a drag, and the in-place rename's title rule;
  - FL's FX slot menu as data (`slot_menu`): every item in FL's order with its greyed / ticked state;
  - the panel's decisions as data behind `PanelHost`: which editor a slot opens (`open_editor` / `toggle_editor`
    → `SlotAction`, the parametric EQ's own window), whether a slot's spare state is its kind, the A/B compare
    and source-sample submenus' rows, and the EQ wheel decisions (`eq_wheel_action`, `eq_level_after`);
  - a press on a slot row (`slot_press` → `SlotPress`: the add menu / effect search of an empty row, the arrow,
    rename, mix knob, Alt+click delete, menu, LED lock / solo / bypass, the name's drag), dragging the slot list
    (`press_slot` / `drag_slot_to` / `release_slot`) and the scroll bar's thumb (`scroll_thumb_to`);
  - the A/B spare states (`SpareStates`: store / flip keeping the LED / forget) and the source sample
    (`SourceSample`: its menu rows, choose, remove);
  - the EQ window's gestures: the title bar's fold / bypass press and the user's fold choice, a left drag in
    the graph (`eq_from_graph`: log frequency and level) and the right drag's level alone (`eq_level_drag`).
- `src/core/SlotCopy.h` → `src/slot_copy.rs`: dragging a mixer effect onto another insert - `Mode`
  (FL's preset / LYNX's exact copy), `first_free_row`, `copy_of` (a new device, the side input dropped when it
  would be its own insert, FL's knob / LED / lock / A/B defaults), `Result` and `put` (onto a row, a filled slot
  replaced, onto itself nothing, a full insert). `insert_effect_at_row` and `move_effect_to_row` keep the row
  bookkeeping (effects reordered by row, rows tidied, the slots' automations following them) until
  `lynx-core` ports `MixerOps`.
- `src/ui/SlotCopyDrag.h` → `src/slot_drag.rs`: the `Payload` (the effect's identity, mode, name, a whole
  track), `payload_for` / `track_payload_for`, finding the source again after the chain changed, the `Target`
  trait and `drop_at`, the draggable menu item as data (`MenuItem` / `menu_item`), the menu item's 5 px drag
  start (`DragItem`), the running drag's timer (`Drag::tick`: follow / Escape cancels / a released button drops),
  the "mixer.slotDragCopy" extra (on by default), the ghost window's state and the hint bar's data
  (`Drag::follow` / `Drag::hint`, `Drag::ghost`), the component-tree target search as a pure walk
  (`TargetTree` / `target_in`, and a real `ComponentTree` with JUCE's deepest-child hit test), and the drop's
  engine calls behind the `CopyEngine` trait (`apply` → `ApplyOutcome` with the `UndoName`, the frozen-track
  notice and FL's full-insert error). `EngineCopy` is the real `CopyEngine` over the documented `AudioEngine`
  trait (song, one named undo edit, live slot, frozen insert, mixer-state load, notice, message box), and
  `apply_on` runs a drop on it and shows the notice or the `MessageBox` (`MessageBox::error` /
  `confirm_delete`, the remembered-choice rule `should_ask`). `HintBar` keeps the posted hint and its timeout.
- `src/ui/MixerComponent.h` / `.cpp`'s `MixerStrips` geometry → `src/strip.rs`: the rows layout for every
  layout and height (insert list, name column, knobs, switches, fader, icon rows, read-out, extras), the strip's
  areas (header, name, icon, arm, effect-slots / latency icons, input, pan / stereo, polarity / swap, mute /
  solo, fader, meter, gain reduction, rail, route / send / arrow, insert list), what is under a point
  (`Part` / `part_at`, the VCA strips' parts, their meter, shown level, note and fader contract: `vca_meter` /
  `vca_shown_level` / `vca_note` / `vca_spec`), the fader rail press state machine (steps towards the mouse,
  then one every ~64 ms while held), the fold chevron and a folded tab's level, the Current track's strip,
  meter, plug and arm icons, the audio-linked track icon (`linked_to_audio_track`), the wheel's scroll point
  search, and the pure predicates `is_sending`, `is_silenced`,
  `gain_reduction` and `pointing_hand`. Also the hint tip's area per part (`tip_area`), the thin level bars
  beside a Wide name (`name_bars`) and the insert list's first row / item under a point (`inserts_first` /
  `inserts_item_at`) over `lynx-platform`'s row metrics.
- `src/ui/MixerComponent.h` / `.cpp`'s `MixerStrips` dock layout → `src/mixer_component.rs`: `dock_layout`
  places the strips left to right (the Current track's strip and the VCA block left of the Master, the loudness panel
  right of it, the "+" button ending the middle block, FL's gaps between dock blocks and before a separator group),
  and `DockLayout` gives `pin_offset` (the pinned left / right blocks follow the scroll), `strip_x` (the Current and
  VCA strips follow the Master's dock) and `track_at` (the pinned blocks are hit before the scrolled middle).
- `src/ui/MixerBasicsCheck.h` → `src/mixer_basics_check.rs`: its laws as a `run()` check.
- `src/ui/SlotWatch.h` → `src/slot_watch.rs`: `SlotGoneWatcher` (watches a mixer slot's `EffectKind` and fires once
  when the slot or track is removed or replaced by a different effect kind) and `SlotWatchRegistry`
  (`is_window_open`, `close_window`, `tick` per engine).
- `src/geom.rs`: the `Rectangle<int>` arithmetic (JUCE's rules) the models share.
- `MixerComponent.cpp`'s free helpers → `src/mixer_helpers.rs`: `allEffects` in menu order (`addable_effects`, 153
  kinds) with `is_fl_effect` (FL's from the Formula Controller on, the outboard insert excepted) and the
  `addableEffectName` / `addableEffectAvailable` suffixes over a host-supplied `NativeEffectInfo`; `faderToDb`;
  the send knob's contract (`sendSpec`) and a meter level's colour zone (`meterZoneColour`, the theme's thresholds
  and colours as plain values);
  the stereo-separation text and its parse (`stereoSpec`'s lambdas); the hardware-output target names and
  `mixeroutput`'s label / custom flag (`output_target_name`, `output_label`, over `outputAvailable`); FL's track
  latency texts and unit conversions (`manualLatencyText`, the DelayMenu's auto figure, "Set from"); and
  `mixerinput`'s texts as data (`issue_text` / `recording_explanation` over a local `InputIssue` view,
  `arm_hint`, `double_monitoring_insert`).

## Already ported elsewhere (skipped here)

- `src/ui/MixerComponent.cpp` - `lynx-ui-b` (`mix/mixer.rs`).
- `src/ui/MixerRowsView.cpp` / `.h` - `lynx-platform` (`mixer_rows_view`).
- `core/MixerOps.h`, `core/MixerLayout.h`, `core/StripInserts.h`, `core/TrackInserts.h`, `ui/ValueControl.*`,
  `Song.h`'s meter / fader helpers - `lynx-core` / `lynx-platform`.

## Where the rest of `MixerComponent.cpp` belongs

Everything below is `MixerStrips` / `MixerComponent` behaviour that needs the live engine, the JUCE widgets or
the window system. It stays in `lynx-ui-b`'s `MixerComponent.cpp` port (`mix/mixer.rs`), not here:

| `MixerComponent.cpp` | Why it is not pure |
|---|---|
| `routeSelection`, `showSendMenu`, `buildSendMenu`, `addPreFaderItem`, `showMenu`, `buildMenu`, `runMenuItem` | engine routing edits, popup menus, undo |
| `insertsMouseDown/Drag/Up/Wheel`, `insertsItemAt`, `insertsFirst`, `paintStripInserts`, `paintFlInsertList`, `insertActions` | slot edits, drag state, painting (the geometry is here: `Strip::inserts_area`) |
| the loudness panel (`loudnessArea`, `paintLoudness*`, `showLoudnessMenu`, `resetLoudness`) | painting and the menu (the readings, scale and boxes are here: `loudness`) |
| `MeterCache`, `paintMeterLevels`, `liveFrame`, `advanceWaves`, `advanceExtras`, `paintMeterWave` | the meters' live data and the cached picture |
| multi-selection (`dragSelectTo`, `setSelection`, `moveSelected`, `linkSelectedChannels`, `selectLinkedChannels`) | engine channel links (selection sorting itself is already in `lynx-ui-b`) |
| header drag reorder, `deleteTracks`, `trimUnusedTracks`, `askInsertCount`, `askInsertMultiple`, `selectCurrent`, the VCA menus | engine edits and dialogs |
- `HitContext` here takes those decisions as plain values (`sending`, `route`, `send_route`, `has_input_source`,
  `fold_tab`, `fold_head`), so `part_at` is the same code the host drives.

## Tested

`cargo test -p lynx-ui-f` → 160 passing:

- the VCA pseudo strips, the extras' heights, the EQ codes, the strip widths and fold tabs, the insert-list
  choice, the title widths and shown levels;
- the slot list: 10 rows by default and the "+" tab adding rows, the wheel (plain, trackpad accumulation,
  inertia), the hit areas, the drag target, the row count (10, asked, an effect keeps its row, 25 at most), the
  "+" tab menu, the drop targets, the rename title;
- the EQ section: heights and bounds, fitting the view (fold, then scroll), the handles, the control under a
  point, the wheel decisions and the level step;
- the editor: the 3 / 4 column knob grid, the effect's bottom edge, the gate's steps and knobs, the vocoder's
  bands and snapped levels, the tune keyboard, the rhythmic envelope's points in use, `knob_at`;
- the slot menu's order and greyed / ticked items, the editor window by kind, toggling it, the spare state, the
  submenus' rows;
- the strip rows (every layout, the extras, FL's Extra large icon split), the areas, hit testing, the polarity
  / swap room, the rail press law (immediate step, held steps by time, release), the folded tab's level, a VCA
  strip's parts, its meter, shown level, note and fader spec (nested and muted VCAs, a short rail), the Current
  strip, meter, plug and arm icons, the audio-linked track icon, the wheel scroll point, and `is_silenced` /
  `gain_reduction` / `pointing_hand` / `is_sending`;
- the dock layout: the Master first in the middle block, the Current and VCA columns and the loudness panel around it,
  the pinned left / right blocks over the scrolled middle (their offsets and hit order), hidden strips taking no room,
  and a separator group's line;
- slot copy (from `tests/SlotCopy190uaTests.inc`): the first free row, FL's preset copy, the exact copy, filling
  / replacing a slot, onto itself, the same insert, the Master, a full insert, the side input dropped on its own
  insert, a hosted plugin's state;
- slot drag: the payload's name, a whole track's, the source found again by identity, the menu item's text /
  key / enabled, the 5 px drag start, the timer's follow / cancel / drop, a drop reaching a target, the extra on,
  the ghost's position / visibility and the hint text, the target found up a fake component tree, and `apply`
  with a fake engine (a copy, a replace, onto itself, a full insert's error, a frozen insert's notice, a source
  gone, the live plugin state, a whole track's state load);
- the real `ComponentTree` hit test and target walk (the deepest / last painted child, the point in the target's
  coordinates), the `EngineCopy` + `apply_on` path on a fake `AudioEngine` (the undo step, the frozen notice,
  the error box), the message boxes and the remembered-choice rule, the hint bar's timeout, and the ghost
  window's fields;
- the panel's presses (name / mix / arrow / LED with Shift, Ctrl, Alt, the menu, Alt+click delete, an empty row,
  a middle click), the slot drag's release, the scroll thumb, the A/B spares, the source sample, the EQ title
  bar, the graph drag and the level drag;
- the input row's arm switch / box bounds and hit test (an insert, the Master without an arm, a narrow box);
- the editor area beyond the knob grid: the gate's eight patterns writing their 32 steps, the vocoder band
  menu's reset / brighter / darker tilts, `Editor::press_at` (plugin / parametric EQ / facet EQ / native-editor
  buttons, the band and gate strips' drag-vs-menu, the tune keys), and the parametric EQ window's pure view
  (the hz / dB / Q / slope conversions, `peq_band_at` within 12 px skipping Off bands, the band menu's types and
  FL orders or slope stages, the Key notes, the band reset, `peq_band_text`, the display settings);
- the ghost window's widget state (show / move / hide), the hint bar's expiry and drag posting, the message
  box's answer (only an accepted choice is remembered), and a drop found through the real `ComponentTree`
  copying on the fake `AudioEngine` end to end;
- the mixer layout menu's order / selection / separators, the S/M chip look (lit wins, else restore, else hidden)
  and the chip bounds inside the title-bar area;
- the meter waveform history (a row per 70th of a second, the loudest peak, the frame cleared, the 16-row clamp,
  the quiet count after 512 silent rows, the dirty union skipping hidden / folded strips), the extras frame
  (the 15 Hz turn, correlation smoothing and its dead zone, one-sided input, tenth-of-a-dB peaks, pending values,
  repaint boxes), the loudness panel's areas, the hint tip areas, the Wide name bars and the insert-list row glue;
- the basics check passes, and each law on its own;
- slot watch: a stopped watcher never fires, the registry ticks only its engine's watchers, closing picks the last
  matching window, unregister closes nothing, and a missing slot's window stays open until closed;
- the free helpers (`mixer_helpers`): the addable list's order / length / uniqueness and the FL boundary, the
  name suffixes, `faderToDb` (∞ below 0.0001, 0.0 at 0.8, +5.6 at the top), the send knob (120 px, FL's wheel law,
  the 0 dB stop), a meter level's colour at and around the yellow / red thresholds (red first, silence, a crossed
  pair), the stereo text round trip
  (wider / narrower / Mono / parse rejections), the output targets (Master default pair, mono badges, missing
  channels), the latency texts and unit conversions (clamp, the auto snap, "Set from" refusing negative), the
  recording notice texts and dialog buttons, the arm hint, and the double-monitoring pick.

## Remaining

- `EffectsPanel`'s window contents beyond the knob grid are modelled as decisions: the gate patterns, the
  vocoder level menu, `Editor::press_at` and the parametric EQ window's pure view (`peq_*` in
  `effects_panel.rs`). Painting the windows, the spectrum analyser and applying a band menu's `(param, value)`
  changes stay the host's; the slot menu's actions likewise act on the `PanelHost` decisions given.
- `slotdrag`'s JUCE side is the host's: `Desktop::findComponentAt` feeding the `ComponentTree`, the ghost
  component itself (a picture window), the hint bar widget, the message box widget and the real `AudioEngine`
  implementation of the `AudioEngine` trait (`AudioEngine::liveEffectSlot`, `freeze::frozenByInsert`, the
  `NamedEdit` around `editSongStructural`, `ProjectFile::applyMixerTrackState`). `slot_copy` / `slot_drag`
  carry the decisions as data, and the fake engine in the tests shows the contract.
- `MixerStrips`' behaviour in the table above is `lynx-ui-b`'s. The loudness panel's painting and menu stay the
  host's; this crate has the plate / Reset / bar areas, the readings and the scale's ticks (`loudness`). The
  meters' live tap (`takeCorrelationSums`, the held peaks) is the host's too:
  `Extras` and `MeterWaves` take those values as plain inputs.
- The `Mixer*.inc` C++ tests mostly target `core/MixerOps.h` and the engine's delay compensation (other
  crates); the UI-side ones are selftests and the slot copy tests (`SlotCopy190uaTests.inc` here).
- `strip.rs`'s VCA chain laws (`vcas_of`, `vca_reach`, `vca_gain`) are a local copy of `MixerOps`' (in
  `lynx-core-e`, which this crate does not depend on); fold them into `lynx-core`'s when it exports them.
