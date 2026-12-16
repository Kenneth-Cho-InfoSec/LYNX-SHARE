# lynx-ui-h porting notes

This crate owns the non-drawing logic of `src/ui/ChannelSettings.cpp` (8,586 lines with its header) and the
`SamplerPage.h` laws that page applies. The JUCE widgets, the painting, the file dialogs and the sample
playback stay with the host; the final draw calls are behind `render::RenderHost`.

`cargo test -p lynx-ui-h` is green (221 tests).

## Duplicates skipped

- `src/ui/PatternBlocksView.cpp` / `.h`: already ported in `lynx-platform`
  (`crates/lynx-platform/src/pattern_blocks_view.rs`, 855 lines with tests from
  `tests/PatternBlocks170fTests.inc`). This crate re-exports it as `pattern_blocks_view` instead of porting it
  again.
- `src/ui/ChannelRackComponent.cpp` and `.h`: owned elsewhere. `lynx-ui-b` already ports the rack's
  decisions in `channel_rack.rs` and `rack/*` (zip, filter, layout, selection, group, loops, automation), with
  its own tests.

## Ported

### `src/core/SamplerPage.h` -> `sampler_page`
The whole header: MUL's factor and text, TIME / MUL round trips, the Mode list (index and pick),
PITCH release and turn, SMP START / LENGTH, loop START / END (clamping, Shift moving the whole loop),
CROSSFADE switching loop points on, the Declicking modes and their release times, the Content flags
(the .flp 0x8F word), the enable rules (Resample / Load regions / Load slice markers / Keep on disk), the
bit-depth box, the waveform summary, FL's waveform menu (with the items LYNX does not have marked), the two
global view switches, "Open in new ... channel" naming (via `copy_name`), Remove sample.

### `src/core/CopyName.h` -> `copy_name`
Copy numbers, the next free copy name, "Pattern n" default numbers.

### `src/ui/ChannelSettings.cpp`
- `ChannelRef` -> `channel_ref` (a Rack channel by index; a Patcher node's generator is the host's, index −1).
- `ModEnvelopeEditor`, `LfoEditor`, `ModulationPanel` -> `modulation`: row heights, the panel's size and
  the two pages' places, the envelope titles and knob ranges (amount ±10 oct / ±48 st, 0…10 s, sustain
  0…1), LFO titles / amount ranges / suffixes / shapes, its period / delay / fade-in ranges, shape clamping
  (a combo id, including the 0 of no selection), the beats-or-seconds unit, reading and writing rows
  (fields the editor does not show are kept), applying to the synth or the sampler, the window title.
- `PrecomputePanel` -> `precompute`: the toggle list with its labels and hints, the four quick-fade knobs and
  FL's nine legacy-effect knobs (ranges and defaults), the Declicking modes, `load()` / `apply()` including
  the "nothing changed" test, and the fade / trim texts.
- `SettingsPanel` -> `settings_panel`: the design sizes, every control's mapping onto `SamplerSettings`
  through `sampler_page` (loop knobs, crossfade, stretch pitch / MUL / TIME / mode, precomputed effects,
  region start / length, ADSR, filter, gain, cut, porta), the follow-ups of an edit (baked pitch moved to the
  knob, a hand-edited ADSR dropping FL's voice, the FL channel voice cleared by an envelope / filter edit,
  `cut` following "Use loop points"), the changed parameters an automation clip follows, and the page's
  texts.
- `SynthPanel` -> `synth_panel`: the built-in LYNX Synth page's composition (3 osc rows, main/second knob
  rows, wave and filter-type lists, FL-preset generator folder order, preset-box actions). Knob
  ranges/skews/ids come from `lynx_core::song::synthparams`; the module maps the panel's wiring order and
  suffixes onto them. The JUCE widgets and preset file I/O stay with the host.
- `MiscPanel` and `RootKeyboard` -> `misc`: FL's time-knob scale and its steps:ticks text, Gate / Shift
  laws, arpeggiator directions / chords / speeds and their combo ids, the sampler root-note pitch move, the
  key-region ruler, which kinds can be mono, the Key / Vol tracking row, the echo time text.
- `ChannelHeaderControls`, `EffectHeaderControls` -> `header`: the header's five knobs (ranges, PITCH
  following RANGE, ±24 st clamp, Master / insert-name texts), FL's places from the right edge, the effect ON
  LED and MIX LEVEL.
- `ChannelFrame` -> `frame`: the tab kinds and titles, which tabs a channel gets (Sampler / audio clip sheet,
  plugin sheet, Envelope / instrument or Plugin options, Misc; no Misc for a node), the instrument page
  dispatch, the model-kind list, the node-editor list, the shown tab's size under the header (one size for a
  Sampler window), page centring, the header strip layout and the preset bar's place, the title rename after
  a preset loads.
- `SettingsWindow` and the public functions -> `windows`: the open-window registry (one window per channel
  and kind), open / close / close-all, `hasChannelSettings`' list of kinds, the window titles and the
  "Align all channel editors" reference choice, following a channel that moved rows, the shot tab.

### Render glue
`render::RenderHost` is the trait a host implements for the final draw calls (rectangles, text, knobs,
LEDs, waveforms, menus, a tab): every decision above is the crate's, the drawing is the host's.

## Second batch

### `lynx-pluginmodel` wired in
`plugin_page` uses `lynx-pluginmodel`'s `pluginlayout` (the port of `core/PluginLayout.{h,cpp}` and
`core/StateParams.cpp`):
- The designed page of a generator (`instrument_layout`), its top, factor and item rectangles, the radio
  option grid and the tab segments, the item a parameter is drawn by (knob / fader first), the conditional
  show rule (`whenParam` / `when2Param` / `when3Param`), its page count, page-tab items and parameter lists.
- State-backed controls of an effect: `state_controls` reads each state parameter's name, default 0…1 value
  and raw value through `param_count` / `state_index` / `param_name` / `state_value01` / `state_raw`, and
  `state_value01` / `state_raw` convert a slot state. Tested on Vocodex.

`model_panel::plugin_layout` / `layout_knob_names` / `has_designed_page` expose the generator page from the
same layout tables. The generator saved-state offset helpers (`harmorParamOffset`, `gmsParamOffset`,
`sytrus::settingValue`, ...) are not part of `lynx-pluginmodel`; where another crate has a decoder
(`lynx-dsp-b`'s Morphine / PoiZone, `lynx-dsp-f`'s BassDrum / Drumaxx) the host supplies it, and the knob
name lists here stay the layout data.

### `window_host`
The window lifecycle behind `WindowHost`: the identity of an open window (channel, kind, instance id),
its title, docking, header collapse, stored scale, position and front time. It also ports
`core/EditorScale.h` (percent / stored / factor, the percentage of a dragged width), `ScaledContent`'s
factor and implied scale, `PageAspectConstrainer::checkBounds` (edge drags keep the page's proportions
between 40 % and 400 % and stay on screen), the preset arrows' "just brought to front" guard, the scaling
menu's items, and `alignAllChannelEditors`' reference choice and move (modulation windows are never
aligned). Tests use a recording host.

### `sample_host`
The sample and preview state behind `SampleSource` (loading a sample) and `PreviewSink` (the preview note
and the channel's play position): the display preview (root note, a second click stops, the locator follows
the voice, a note that never sounds ends after 60 polls), the File row's name / path / enabled buttons, the
sample drop target (`pluginWindowTakesSample` + the sample extensions + setting the channel's sample path).

### `wrapper_menu`
The channel ▸ menu's items this window contributes, in the C++ order, as data (`WrapperSpec` ->
`WrapperItem`): presets and "Save preset as...", "Browse presets", Help or the Sample submenu, Slicex's
"Link all parameters..." / "Browse parameters", "Route to free mixer track", Scaling, Detached, the data-set
switch, and the extra items the rack adds. Each item resolves to a `WrapperAction`; the `SavePresetDialog`
state (default name, trimmed submit, empty-name error, a failed save) is here too.

### Tests from the `.inc` files
- `tests/Sampler190dhTests.inc`: its loop-knob, time-stretching, Mode-list, content-flags and SMP
  START / LENGTH checks are ported in `sampler_page`'s tests.
- `tests/GranDrop165Tests.inc`: its pure checks (the window's drop target, the sample extensions, the
  channel's sample path) are in `sample_host`'s tests.
- `tests/U190heLinkTests.inc` checks `core/SynthParams.h` and the Song's target values, already ported and
  tested in `lynx-core`; `tests/Ui034_190vmTests.inc` and `tests/Rea167hTests.inc` render audio (engine,
  not UI decisions). `tests/PatternBlocks170fTests.inc` is with `lynx-platform`'s pattern blocks view and
  `tests/Patterns177dTests.inc` with the pattern operations.

## Third batch

The rest of the pure logic of the small ChannelSettings.cpp helpers, kept JUCE-free:

- `frame_knob`: `FrameKnob`'s shown automation value (pan, Levels adjustment, PITCH), the arc's 0…1
  value, the header look's knob / caption sizes and digit badge, the caption's two-line fit (2 px a
  side, a word break needed, 70 px of room), and the squeezed value line (the first unit only).
- `settings_panel`: the remaining page texts (fade / crossfade percentages, TRIM's dB), the waveform
  handles' drag law (Start offset; loop Start / End in frames, Shift moving the whole loop, none
  without a shown sample or while Start is disabled), FL's two-cell EffectsTargetSelect and the
  controls each cell shows.
- `sample_host`: the File row's buttons (history step, Locate, Remove).
- `misc`: `countSpec`'s integer control (5 px a value kept 60…400, 0 as "--", digits-only typed text).
- `synth_panel`: the preset box's ids, its entries (factory, "Your presets", user files, Save, Delete
  of the last one, the folder) and what a picked id does.
- `channel_ref`: `channelNameOf` ("?", "Channel n", the name).

## Fourth batch

The next pure-logic gaps of the three big ChannelSettings.cpp members:

- `model_panel`: the designed page's size (FL's layout × 1.25, at most about 1200 × 760, plus margins and
  top), the engine description's area, DrumSynth Live's 4 × 30 key cells and black-key pattern, FL's note
  names, the stepper's texts (unit text first, oversampling orders, "... note", Transistor Bass's program /
  sequence / patch numbers), a stepper drag's units, the DrumSynth patch / send / morph texts and a Drumaxx
  pad's key name.
- `settings_panel`: the page's scale and centring in FL's form units, a knob with its caption (`place`), the
  waveform's loop lines as fractions of the shown sample, the scroll bar's view, a translated File caption's
  extra width, the Sampler window's title, the Sample history menu, and the waveform menu's plan (FL's order
  and groups, each item's enabled / checked state and action, Get properties only where the system has it).
- `preset_bar`: whether the bar shows, the list's FL / bank / user composition, stepping that passes over
  unreadable presets, keeping a user preset selected by path after a disk refresh, relisting after a save or
  delete, the Save dialog's default name, the preset menu plan (folder submenus in first-appearance
  order, the root's items flat, the empty-list message, the user section, Save, Delete and Show folder),
  and the mouse-release decision (the pressed part only, undragged and armed).

## Fifth batch

- `model_panel`: `ModelPanel`'s display hit-testing that was still C++-only: BeepMap's Open / Paste file row
  (captions, drawn cells, the unreduced hit segments, the size text, the clipboard path's trim/unquote and the
  action it selects), Transistor Bass's READ / WRITE row buttons (a press in neither reads WRITE, as in the
  C++), its CLEAR / Oct + / Oct − tool column (cells, hit test, captions, octave shifts) and step-number
  lengths, and the DrumSynth Live key under a point on the reduced key display.

## Sixth batch

- `model_panel`: the remaining pure paint geometry of `ModelPanel`'s group-D displays, as data for the host
  to draw: Transistor Bass's program line (text, area, font size), its program row (name text/area, share-glyph
  dots, shared bar and lit rule, READ/WRITE captions and WRITE-lit rule, step cells, MIDI button cell/caption/
  font size, tool font size, and the 128-entry right-click list plan with its 64/65-128 split), and the
  Granulizer's waveform (400 peak columns off the sample's channels, bar rects, Sample-start line, file-name
  strip, drop text) and grain envelopes (attack/hold/spacing outline points). The parsed program/bank and the
  decoded sample stay with their owners; the host supplies the fields.

## Seventh batch

- `widgets::settings_page`: `SettingsPanel::resized()` as data — every control placed in FL form
  units (File row with its translation extra, Content toggles and Declicking combo with its extra,
  Playback knobs/toggles, Time stretching, Precomputed effects, the legacy panel over the same box,
  the waveform and scroll bar, and the LYNX extras), the six FL boxes (`SettingsGroup`: File row,
  Content, Playback, Time stretching, Precomputed effects with its caption offset 49, LYNX extras;
  Playback/extras omitted for an audio clip), the loop glyph (absent for an audio clip), the page
  scale/centring, and the resized() font sizes (captions 8.6 scaled into 8…13, text 12 into 9…17,
  via `settings_panel::caption_font_size` / `text_font_size`). `widgets::apply_effects_target` ports
  `showLegacy()` (cell 0: effects shown, legacy hidden; any target other than 1 is the effects side).
  Audio-clip controls are still placed; `hide_for_audio_clip` hides them, as in the C++ constructor.

## Eighth batch

- `widgets::settings_paint`: `SettingsPanel::paint()` as data, built from the round-3
  `SettingsLayout` — each FL box's rounded-rectangle area (`bg3`) and border (`border`): the area
  reduced a fixed 0.5 px a side, radius 3, stroke 1 (none of these scale); each caption tab's
  quadrilateral (height 19 scaled, the bottom-right slanted back by 0.45 × height, starting at the
  box's `caption_left`), its text rectangle (starting 6 scaled units in, left-centred,
  `textPrimary`) and its bold font (12.5 scaled, clamped to 10…18, via
  `settings_paint_caption_font_size`); and the loop glyph (`textSecondary`), gated on the layout
  having one (absent on an audio clip's page). Caption text widths come from the host's
  `measure` callback (`GlyphArrangement::getStringWidth` in the C++); a captionless box (the File
  row) is never measured and gets no tab. The host first fills the page `bg2` and makes the draw
  calls (`SettingsPaint` / `SettingsGroupPaint` / `SettingsCaptionTab`, in `resized` order).

## Tests

- `cargo test -p lynx-ui-h`: 221 passed.
- The tests are unit tests next to each module, written from the C++ behaviour (FL's laws and the notes in the
  source).
- Matching `tests/*Tests.inc`: `PatternBlocks170fTests.inc` is already ported with `lynx-platform`'s
  `pattern_blocks_view`. `Patterns177dTests.inc` covers pattern cleanup / sort / merge (other files, other
  crates). `Issue311ChannelControlsTests.inc` renders audio to check the engine's voice; it checks no UI
  decision and its controls live in `lynx-core` / the engine, not this crate. No `.inc` test is left
  unaccounted for.

## Remaining

The host still owns everything visual or platform-bound:

- The JUCE widget trees and their layout (`ModelPanel`'s knob grid and designed plugin pages, `SettingsPanel`'s
  waveform / file row, `SynthPanel`'s widget layout and preset file I/O, the frame's
  header, the window's title bar). The layout decisions the frame and page make are ported, `synth_panel` ports the SynthPanel control model, `misc` ports `RootKeyboard` geometry/hit-testing/interaction state, `widgets::misc_page` ports `MiscPanel::resized()`, and `widgets::settings_page` ports `SettingsPanel::resized()` while `widgets::settings_paint` ports `SettingsPanel::paint()` as host-drawable data (the group-box/tab/glyph draw calls themselves stay with the host).
- Painting and the final widget calls, the platform menus and dialogs, and the real window objects: the
  state behind them is in `window_host`, the calls are the host's.
- The generator saved-state offset decoders (`harmorParamOffset`, `gmsParamOffset`, the Sytrus / Ogun / DX10 /
  3x Osc / Granulizer / Slayer / ... helpers). They are not in `lynx-pluginmodel`; `ModelPanel`'s
  model-parameter knobs (Sakura, Drumpad, BooBass, DrumSynth, Harmless) are ported, the others are declared
  only as name lists. Where another crate has a decoder the host can supply it.
- The sample library itself (decoding files, the sample history) and the audio engine's preview voice: the
  page's state is in `sample_host` behind `SampleSource` / `PreviewSink`.
- The preset bar's file-system work (listing, loading and saving `.fst` files) and the wrapper menu's real
  callbacks; the ordering, stepping, grouping, hit-testing and the item data are ported.
