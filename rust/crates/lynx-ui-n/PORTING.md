# lynx-ui-n porting notes

Owned C++ sources: `src/ui/Time*`, `Tempo*`, `Transport*`, `Toolbar*`, `Status*` and the meter / clock
display files (`WideMeterPaint.h`, `DynamicsDisplays.*`, `DesignDisplays.inc`). There are no `Time*`,
`Transport*` or `Status*` files in `src/ui`; the time display lives in `Toolbar.cpp`.

`cargo test -p lynx-ui-n` is green (133 tests).

## Ported

### Toolbar layout (`src/core/ToolbarLayout.h`, used by `src/ui/Toolbar.*`)
`toolbar_layout`: the panel groups and their ids / names / priorities, the default order and visibility,
`Layout` (move, place before, default test, order line parse / write), drop targets, presets and matching,
the right-hand run, every toolbar `Item` with its group and name, the overflow list, `fit` /
`fitFromTheRight` / `dropUntilFits`, the widths / pins / whole-layout text form, user presets, the per-look
`Look`, transport states and Simple-bar group list, the Simple capsule parts and their fit, the four save
states, and Live's control-bar items, sections, widths and fit. Tests from `tests/UiToolbarTests.inc`,
`tests/Toolbar190ivTests.inc`, `tests/Toolbar190qgTests.inc` and the toolbar parts of
`tests/Toolbar170eTests.inc`.

### Tempo dialog (`src/ui/TempoDetectionDialog.*`, `src/core/TempoDialog.h`)
`tempo_dialog`: FL's four ranges, the button list and their order, the BPM text, the beats of a length, the
title, and what each button does (apply / re-detect a range / type in). Test from
`tests/FlFix190eyTests.inc`.

### Tempo detection (`src/core/TempoDetect.cpp`)
`tempo_detect`: the onset-strength curve (three bands, local-mean removal, triangular blur), the
autocorrelation, the harmonic comb with its octave weighting, the long-lag refinement, confidence and the
snap to a whole-beat loop length. Test from `tests/Rea153Tests.inc`.

`fitBeatsOf` is ported too, with `clipops::fitBeats` and `timePresetBeats` (`src/core/ClipOps.h`, which no
other crate had): the ACID beats win, else the detected tempo in the octave nearest the project, else a
power-of-two loop; the last detections are kept by a small fingerprint cache. It reads
`lynx_engine::time_stretch::SampleData`. `detect_of` runs a range re-detection through a sample. Tests from
`tests/Issue32Tests.inc` and the dialog's range re-detection.

### Tempo tapper (`src/ui/TempoTapper.cpp`)
`tempo_tapper_panel`: the reset countdown, the state text, the snapshot tap times, the tempo a tap sets, what a
tap asks the engine to do (wait-playback start, nearest-beat seek, mute beats), the held-nudge state, the
panel's own state (taps, last tempo, the Apply tempo / Sync / Mute boxes, the flash, the 30 Hz tick), and the
engine edits behind a `TapperHost` trait (follow the tempo, seek, start the wait playback, mute, nudge
without undo). The tap
maths, `TapTempo`, the remembered "Apply tempo" switch, the mute beats, the nearest beat and the nudge already
live in `lynx-platform` and are reused, not duplicated.

### Tempo detection dialog state (`src/ui/TempoDetectionDialog.cpp`)
`tempo_dialog::DialogState`: the estimate, the sample length, the buttons, which one was pressed, what a
press gives (apply, re-detect a range with its options, type in, or "no steady tempo" staying open), and what
the window does with it (close, open the text box, show the notice, stay).

### Timer while showing (`src/ui/TimerWhileShowing.h`)
`timer_while_showing`: the shown test over the view and its parents (a minimised window still runs).

### Time display (`TimeDisplay`, `SecondaryTime`, `SongPositionBar` in `src/ui/Toolbar.cpp`)
`time_display`: FL's bar:step:tick and bar:beat:step (with the Playlist's signatures), the loop length, the
playhead wrap, the click's mode cycle, the captions, the count-in texts (FL, Live, Simple), the clock text and
SMPTE; the second readout's unit (resolve, mode, caption, next unit, saved int); the repaint rules (ticks-only
within 100 ms); the seconds-for-ticks sum kept between calls; the right-click menu rows; and the song
position bar's seek and wheel maths.

### Transport and editing (`src/core/TransportEdit.h`)
`transport_edit`: partial quantize of ticks, note starts and clip starts; the Piano Roll's playhead in Pattern
and Song mode (and a Loop-record-off take) and the ruler's seek target; Follow (paged, continuous, inside a
loop); and the Stop / Space / Shift+Space / play-button targets, plus the W-to-start extra. Tests from
`tests/Transport162Tests.inc` and the `patternPlayhead` test of `tests/Toolbar170eTests.inc`.

### Scale control (`src/core/LiveScaleControl.h`)
`livescale`: the three parts of Live's key box, their split and the part under a click. Test from
`tests/Lanes190ooTests.inc`.

### Small toolbar widgets (`src/ui/Toolbar.cpp`)
`toolbar_misc`: the pinned-action chip width / ideal width / layout / hit test / drag target / drop / run
state and its press / drag / release state machine, the working-time text, the Link text and its drop-down, the master pitch texts (cents / Hz and the
cents <-> Hz tuning), the master slider rail, its value, dB text and meter falloff, the launch-quantisation
names, the "Last saved" status text, the MIDI activity light's update and beat blink, the chord panel's empty
test, the CPU panel's smoothing, history, refresh ticks, peak-mark x and right-click menu. The key panel's
pure part is here too: when Live's three-part box shows, the hovered part, each part's hint (and the key
menu's), and the "No scale" / "Key" / "none" text each look paints without a key.
`performance_meter`: the bar/graph geometry, the paint-change signature, the realtime underrun state/count,
the glitch/peak-mark change test, and the hint strip's text / value / menu flag for the CPU, RAM and
polyphony areas (smart tip, underruns, missed blocks, heaviest plugins, dropout and driver tips, peak, the
live/ahead split and the graph note).

### Output monitor (`src/ui/Toolbar.cpp`)
`output_monitor`: the scope's silence floor and NaN guard, the meter's fast attack / smooth fall, one-second
hold, two-second clip light, per-side bars and peak values, the silence that stops the repaints, the
settled picture, the long view's timed column scroll, the spectrum's Hann window, radix-2 FFT, magnitudes,
log-band edges and folding with its fast-up / smooth-fall ballistics, the overlay's wanted test and frame
bookkeeping, the right-click menu rows, the three display modes, the stereo bars / peak-value geometry and
their split, the dB scale under the pointer, the hint strip's three areas, the press handling (values reset /
next display / menu) and the snapshot side and scope setters. Checks from `DetailsShot190kn.inc` and
`DetailsShot190mv.inc`.

### Toolbar gestures (`src/ui/Toolbar.cpp`)
`toolbar_gestures`: the press / release state machines of the output monitor, the Link toggle, the key panel,
the master knob, the pinned actions (including its chip hover and hint text) and the time display. `toolbar_edit`: the edit overlay's press (resize /
menu / drag), moving a panel among the shown ones, the width drag, the drop on the toolbar or the tray, the
grip positions, and the overflow menu's 15 Hz live-control refresh.

### Toolbar overflow (`src/ui/ToolbarOverflow.inc`)
`toolbar_overflow`: the overflow list's consecutive sections, the "»" button's hint names (a whole panel when
all its items overflowed, else each switch, no name twice, plus the second time readout) and its tooltip, the
menu rows (a header per section, the entries, the second readout's Transport section, the separator and
"Customize toolbar..."), and each item's row kind: Pattern/Song pair, live widget (tempo, time, song position,
master, Link), submenu (recording options, snap, patterns, pattern options, pinned actions), plain icon row
or the item's own toggle. The live widgets and menu actions are host glue.

### Live display history (`src/core/LiveHistory.h`)
`livehistory::History`: the fixed-clock columns of a scrolling live display, with straight-line fills for late
calls, newest value and indexed access. Tests from `tests/U190klTests.inc`.

### Meter / clock displays
- `dynamics_displays` from `DynamicsDisplays.{h,cpp}`: the rolling meter history, the live / painted display
  lists, the dB and log-frequency mapping, the crossover hit tests and the painted value texts.
- `design_displays` entries in `dynamics_displays`: which designed displays exist and which are live.
- `dynamics_displays` paint geometry as data (the rest of `DynamicsDisplays.cpp` short of the
  `juce::Graphics` calls): `crossover_value_at` with the shared Prism/Ember 30 Hz … 18 kHz log law
  (`crossover_hz` / `crossover_value`), the `crestsceq` / `emberbands` ids in `paint_handles`
  (emberbands only for an Ember slot, neither live), the frequency tick list, band edges / areas,
  a Prism band's live gain and gain bar and both band alphas, the ±24 / ±18 dB response-curve points,
  the `grhistory` fill/line polygons and threshold line, and the `crestmeters` columns with their
  dB scale and the `levels` rows (clip/mid/low bands). The slot-side values (band counts, crossover
  frequencies, threshold dB, meter reads) stay with the host / DSP crates and are passed in.

## Reused from other crates

- `lynx-platform`: `wide_meter_paint` (all of `ui/WideMeterPaint.h`), `tempo_tapper` (the remembered
  switch and mute beats), `value_math` (tap tempo, nearest beat, nudged tempo, tempo clamps), `frame_ticker`
  (`fall_for`).
- `lynx-engine`: `time_stretch::SampleData` for `fitBeatsOf`.
- `lynx-core`: `timecode`, `countin`, `markerplan::markers`, `layoutstyle`, `song` (Song, Meter, PPQ,
  `TICKS_PER_STEP`, `fader_gain`).

## Text audit

The byte-wise `text::escape` / `unescape` round trip was the only Latin-1 assumption: it turned UTF-8 into
mojibake. It now escapes by character and unescapes bytes back through UTF-8 (damaged input becomes U+FFFD);
`drop_last_characters` cuts whole characters too. The order line, width line, pin line, preset file, item ids
and the display texts were checked: they split on ASCII delimiters or use whole substrings, so they are safe.
Regression tests cover Café, CJK, emoji, a lone backslash, the delimiters, damaged bytes, pin names and preset
names.

## Remaining work

- `Toolbar.cpp`: the output monitor's overlay platform timing, the menus' live actions (the overflow menu's
  rows and grouping are ported), the master knob's `ValueSpec` wiring and gestures, the performance meter's
  realtime hint and paint signature, the key panel's paint, the anchored pinned-bar interaction, the toolbar
  edit mode and the overflow menu's live controls. These are mostly JUCE widget wiring; the pure decisions
  already ported are listed above.
- `TempoDetectionDialog`: the JUCE window (the button outcomes and the range re-detection through the sample
  are ported).
- `TempoTapper`: the tool window's JUCE wiring (the engine edits are behind `TapperHost`).
- `DynamicsDisplays.cpp` / `DesignDisplays.inc`: the `juce::Graphics` paints (their mapping, hit-test and
  band/meter/history geometry helpers are ported; the Prism/Ember/crest slot reads that feed them stay
  with the DSP crates).

The JUCE components, windows and every final `juce::Graphics` call stay in the host as glue.
