# lynx-ui-r porting notes

`cargo test -p lynx-ui-r` has 124 passing tests when its dependencies compile; workspace builds may fail on unrelated broken crates.

## Already ported elsewhere (skipped)

- `src/ui/KeyFocus.cpp` / `KeyFocus.h` -> `lynx-platform` `src/key_focus.rs`.
- `src/core/KeyText.cpp` -> `lynx-platform` `src/keytext.rs`. Tests from `tests/KeyText190uvTests.inc`.
- `src/core/Drumaxx.cpp`, `src/core/DrumSynthLive.cpp`, `src/core/BassDrum.h` -> `lynx-dsp-f` (see its
  `PORTING.md`; Drumaxx's pad engine and BassDrum's engine are still listed there as remaining).

## Ported here

### `src/ui/KeyText.h` -> `key_text.rs`
The UI wrapper over `core/KeyText`: an action's first key from the live key map (`LiveKeyMap`, a host-owned trait
with a fake in tests), a chord, and a Windows-style shortcut column rewritten for the platform (`chordText`).
Tests from `tests/KeyText190uvTests.inc` plus the wrapper's own cases.

### `src/core/Rack.cpp` Drum Rack section -> `drum_rack.rs`
On `lynx-core`'s `PatcherDoc` / `RackDoc` / `RackChain` data, exposed as `DrumRack`:
- `makeDrumRack` / `isDrumRack`, the Live opening views, `padRow` / `rowFirstKey` and the 4 × 4 pad bank
  (`visible_pad_keys`, `set_pad_scroll`, `scroll_pads`).
- chain slots, return chains, `padChain` / `padName` / `padNames` / `filledPadKeys`, return letters and labels.
- `addPad` (with an instrument), `copyPad` (with a sample assignment), `swapPads`.
- note mapping (`setReceive` / `setPlay`), choke groups (`setChoke`), output routing (`setAudioTo`, `setSend`,
  `addReturn`, `removeReturn`), pad levels / panning / on-off (`setChainVolume`, `setChainPan`, `setActive`).
- `compile`: the pad note zones (Receive key, Play note, choke group and choke node).
- sample assignment (`assign_sample`) and kit save / load (`save_kit` / `load_kit`, the in-memory pad list;
  Live's `.als` / `.adg` files stay in `lynx-formats`).
- `sliceToDrumRack`, `slicesInRegion`, `gridSlices`, `sliceNotes`, `slicePerName`, `slicePerBeats`, and
  `addSliceTrack` (the new channel, pattern and pattern clip under the audio clip).
- Tests from `tests/DrumRack190ecTests.inc`, `tests/DrumRack190elTests.inc` and
  `tests/DrumRackSlice190ecTests.inc` (whole, not only the UI parts).

`RackHost` (in `drum_rack_shot.rs`) is implemented by `DrumRack`, and `DrumRack::apply_demo_kit` applies the demo
kit through that real API.

### `src/core/DrumParamRanges.h` -> `drum_param_ranges.rs`
Every drum / physical-model engine's raw parameter range and its 0…1 -> raw mapping, with tests.

### `src/core/DrumControls.{h,cpp}` -> `drum_controls.rs` (+ `drum_state.rs`)
Editable controls for the drum/physical-model engines (Fruit Kick, Plucked, Drumpad, Drumaxx, BassDrum, DrumSynth
Live, Sakura, Slayer): control tables (name/index/range/integer/per-part), `value`/`set_value`, `absolute_index`,
`raw_value`/`set_raw_value`, `params` (per-part expanded names), `default_part`, and the `modelparams` tables.
`drum_state.rs` holds the small state-layout helpers the controls/banks need (Fruit Kick/Drumaxx/BassDrum state
read/write, DrumSynth Live key->slot). Logic tests cover control lookup/ranges, per-part indexing, raw round trips,
param naming, and state helpers.

### `src/core/DrumBanks.cpp` (+ `BankStates` channelFor) -> `drum_banks.rs`
LYNX's own preset banks for Fruit Kick, Plucked, Drumpad, Sakura, Drumaxx and DrumSynth Live. Each preset writes a
`ChannelDef` through `channel_for` (the Rust equivalent of `bankstates::channelFor`), building plugin state/model
params for the target engine. Logic tests cover bank sizes, names, and that presets produce usable state/params.

### `src/ui/DrumRackShot.cpp` -> `drum_rack_shot.rs`
- `demo_kit_edits` + `apply_demo_kit`, `write_loop_samples` (JUCE `Random`'s LCG), `wav_pcm` (16- and 24-bit PCM),
  `PadGrid` (pad bounds and hit test), the menus, the checks.
- `DrumShotHost`: every host operation `run` needs (views, snapshots, menus, slicing, song queries) with
  `FakeApp` in tests. `run` is the whole orchestration, and the checks file is written through the host.
- 11 checks pass in the fake host's run.

### `src/ui/RoutingCablesView.cpp` pure logic -> `routing_cables_view.rs`
The gutter's layout over a `PlaylistView` host trait: row sockets (visible, non-child rows with an insert, plus the
selected track), the Master and return rows, cable ends (a row socket, else a numbered tag stacked upwards at the
foot, a tag reused for a repeated insert), lanes (shorter cables nearer the headers) and each cable's path (lines and
quadratics). Also `socket_at` / `laid_cable_at` / `insert_at` (the hit tests) and `cable_signature` (the repaint hash).
Painting, the hint bar's translated text and the mouse actions stay host glue. Tests are derived from the C++
implementation's cases.

### `src/core/RoutingCables.h` -> `routing_cables.rs`
The Playlist's routing-cable model (issue #292, round 190sw): `source_of` (a track's linked insert, else
the inserts its clips play through), `cables_of_insert` / `cables_of` (Master route, sends, level-0
sidechains, receives, sidechain inputs, "plays"), `track_of_insert`, `lanes` (shortest cable nearest the
headers) and `signature` (the repaint hash). Tests from `tests/Batch292Tests190sw.inc`.

### `src/core/RecordLoop.h` -> `record_loop.rs`
`linear` / `notes_linear` (Song-mode takes fold only with Loop record and a loop region, unless punching),
`punch_ends` (Live's separate Punch-In / Punch-Out), `pattern_linear` and `pattern_origin` (Loop record off
in Pattern mode). Tests from `tests/Toolbar170eTests.inc` and `tests/Details190lxTests.inc`.

### `src/core/ResizeStorm.h` -> `resize_storm.rs`
The burst limiter between a resizable plugin editor and its window (round 190rk): `allow` (blocked until the
editor has been quiet for the window), `is_blocked`, `refused_count`. Tests from
`tests/Plugsweep190rkTests.inc`.

### `src/core/RollingAudioLog.{h,cpp}` -> `rolling_audio_log.rs`
The audio logger's rolling ring: `set_enabled` / `set_length_seconds` / `set_sample_rate` /
`set_position`, `dump` (oldest first, ends trimmed, keeps logging), `push` from the audio thread, and
the lock-free handshake between them (`writable` / `writing`, `active` / `writing`, spill buffer,
overrun counted in `lost_frames`). Tests from `tests/Logger181bTests.inc` (the 8 `logger181b_*`
cases) plus an overrun drop-policy case and a mono case. `unsafe` is limited to the shared buffers;
the handshake gives each side exclusive access (documented in the module).

### `src/ui/EditorTools.{h,cpp}` pure logic -> `editor_tools.rs`
The shared editor helpers: `edit_tools` (name, description and single-key shortcut of every tool),
`edit_tool_id` / `edit_tool_info`, the three tool wells (`tool_group`), the `ToolStrip` order (Playlist
with Slip, Piano Roll with the drum brush), `set_tool` / `step` / the FL Playlist look swap and the ideal
width, the Mode column (`tool_mode_items`), the Zoom tool's quick-zoom menu items, the grid option table
with `grid_main_text` / `grid_resolve` / `grid_describe`, and the shared `GridState` / `EditorGlobals`
(Backspace toggle between "No snap" and the last grid, default note length). Tests are derived from the
C++ implementation's cases. JUCE drawing, icons, cursors, hint bar and the note inspector stay host glue.

### `src/core/HardwareOutput.h` -> `hardware_output.rs`
The mixer inserts' hardware output targets (round 156; issue #289, round 190sw): `output_targets` (stereo
pairs, then mono sums), `output_channels_of` / `output_available`, `output_target_name` (the Master's
default pair, "(none)", "(missing)"), `add_to_output` (the mono sum / left / right laws, adding never
overwriting), `hardware_export_layout` (the hardware-outputs export file's channels and the Master's
place in it, capped), and the `HardwareOutput` buses (`bus` / `drain_into` / `written` / `clear`, the
active flag and the cue gain). Tests from `tests/HwOut156Tests.inc` (targets, routing math, bus bounds),
`tests/HwInsert164Tests.inc` (the drain) and `tests/Batch292Tests190sw.inc` (issue289). The renderer
feeding the buses and the device callback stay host glue; `exportopts::channelCount` is
`core/ExportOptions.h`'s, ported elsewhere.

### `src/core/ActivityLight.h` -> `activity_light.rs`
Channel rack activity light (round 190ih, PLAN R4: DC-8, DE-6): `step` advances one UI frame from the
engine's per-channel note-strike counter (`strikes`), `sounding`, and the animations `fade` flag;
`shade` maps a level to the drawn shade. First look only learns the counter (opening the rack lights
nothing). Tests from `tests/Details190ihTests.inc`
(`details190ih_rack_activity_light_lights_dims_and_fades`) plus small edge cases.

### `src/core/Layer.{h,cpp}` -> `layer.rs`
FL's Layer channel on `lynx-core`'s `Song` / `ChannelDef` / `LayerSettings`: `valid_children` (valid child
channels, no self, no other Layers, no duplicates), `level_gain` (the channel gain curve), `crossfade_gain`
(FL's triangle per child, the Fade itself for one child), `pitch_cents` (the PITCH knob minus the root's
distance from C5), `pick` (every taking child, or one by Random / Sequential, skipping key regions and
zero-level children), `set_children` (sorted, deduped, non-children dropped), `set_root_note` (a sampler's
pitch compensates the root move within ±24), `split_children` / `reset_children` (one key per child, or the
whole keyboard back) with their `*_of` forms for scattered children, and `parents_of`. Tests from
`tests/Layer164Tests.inc` (the pure parts; playback through the renderer stays with `lynx-engine`).
`channelGain` is not in `lynx-core` (it has the fader curve), so `layer.rs` keeps a local copy of the same
formula, documented at the function.

### `src/core/PickerDrop.h` -> `picker_drop.rs`
Picker panel entries dragged onto the Playlist (issue #177, round 190hm): `dragged_entries` (the
picker's selection in pick order, else the pressed one), `mode_of` / `next_empty_track` (the first
unassigned track with no clip), `asks_about_instrument_track` (the one question before a non-pattern
clip would land on an instrument track), `place` (one track per entry, Shift chains them, audio tracks
take only audio clips, Yes moves to the next empty tracks, No stops there) and `current_pattern_after`
(the last dropped pattern, unchanged with Shift). Tests from `tests/PickerDrop190hmTests.inc`.

### `src/core/SerialJobs.h` -> `serial_jobs.rs`
One background thread running small jobs in posted order (issue #13, round 165r): `post` (queued, or
run at once on the caller after `stop`), `wait_idle`, `stop`, `is_idle`, and the drop that runs what is
still queued. A panicking job is caught and does not end the thread. Tests from `tests/Crash13Tests.inc`.

### `src/core/SpectrumHeat.h` -> `spectrum_heat.rs`
Parametric EQ 2's spectrum heatmap (round 166f, issue #16): `heat01` (dB over the
-96..0 range), `tilt` (music's 4.5 dB per octave around 1 kHz), `relative01`
(over 48 dB below the loudest column), `colour` (LYNX's cold to hot ramp),
`Average` (a roughly one-second power average in dB) and `strength` (Full, Top
or Bottom position). Tests from `tests/Eq166fTests.inc`.

### `src/core/OneClickRec.h` -> `one_click_rec.rs`
FL's Tools > One-click audio recording (round 190dx): `target_insert` (the selected mixer insert, else the first insert with an input, else a free one) and `plan` for the Edison and Playlist picks (armed inserts kept, otherwise arm the target, ask for an input when it has none, Song mode + Record for the Playlist, Edison-on-play for Edison). Test from `tests/FlPl190dxTests.inc`.

### `src/core/TakeCleanup.h` -> `take_cleanup.rs`
Recording takes and recorded envelopes the picker and the Browser's Current project list delete (issue #191, round 190iu): `delete_audio_clip`, `delete_automation`, `automation_uses` (clips of every list, lanes and track versions), `unused_automations` (live links never unused) and `delete_unused_automations` (last index first). Test from `tests/Workflow190iuTests.inc`, plus the `unusedAutomations` case in `tests/Tracks190peTests.inc`.

### `src/core/Details190mr.h` processing chains -> `rack_auto_select.rs`
Live's rack chain list "Auto Select" (DL-92, round 190mr): `processing_chains` (audible and soloed correctly, the selector in the chain-select zone, a sounding key in the key zone, a Drum Rack pad by Receive or any key for "All Notes", an Audio Effect Rack by the selector alone). Test from `tests/Details190mrTests.inc`. `rack::inZone` is not in `lynx-core`; the module keeps the same one-line formula, documented.

### `src/core/DynamicsHistory.h` -> `dynamics_history.rs`
FL's scrolling dynamics displays (round 190jd, live check 190iw Q7) for Fruity Limiter's analysis display and
Maximus' Monitor graph: `axis` (FL's dynamics level axis, the inverse of the plugins' law3 control law),
`COLUMN_MS` / `FL_PIXELS_PER_SECOND` (the measured ~87 px a second at 100 %), and `History` (a ring of `Column`s
fed with the slot's input / output peaks, one column per `COLUMN_MS` of playback, the gain line running on through
gaps, elapsed time clamped to one second per call, `at` / `size` / `pushed` / `capacity` / `clear`). Tests from
`tests/Livefix190jdCTests.inc` (`livefix190jd_dynamics_history`) plus edge cases (clamped gain, ring wrap,
capacity floor, `clear` keeping the pushed total). Drawing stays host glue.

### `src/core/ChordLaneOps.h` -> `chord_lane_ops.rs`
The Chord lane's commands (round 190pf): `song_notes` (the harmonic channels' notes as the Playlist clips play them,
passes included), `detect` (a chord per bar / half bar / beat, equal neighbours joined), `chord_of_weights` (the quarter-
of-strongest pitch classes through `prtools::detectChord`, weakest dropped until a shape fits), `write_chords`,
`from_keys`, `key_at` / `from_key_regions` and `degree_chords` (the key's degree chords with their numerals), and the
exports: `voicing` / `export_as_pattern` (chords as MIDI notes in a new pattern), `pad_set` (the Chord pad's set) and
`markers_with_chords` (.flp time markers). The lane model is `lynx-core`'s `song::chordlane`; the chord shapes table
(`shapes` / `make` / `name` / `fromSuffix` / `intervals`, `core/ChordLane.h`) and the `core/KeyRegions.h` helpers the
commands read (`songKeyMarkers`, `stateOf`, `degreesOf`, `diatonicChord`, `degreeNumeral`) are kept locally with the
same laws, documented in the module (this crate sees only its own Song model; `lynx-midi` carries the same KeyRegions
code for its import/export). Tests from `tests/ChordLane190pfTests.inc`: `chordlane190pf_detect_four_chord_loop`,
`chordlane190pf_key_regions_degrees_pad_and_midi`, the name/shape half of `chordlane190pf_names_shapes_and_follow` and
the `markersWithChords` half of `chordlane190pf_flp_markers` (the follow/highlight and shape-name cases are
`lynx-core`'s, the `.flp` export is `lynx-formats`').

### Test corrections
Three stale assertions now follow the C++ source: Drumaxx's control count (`38 + 4 × 16 + 13`, not
`16 × 42 + 13`), a bank preset writing the sound only (the channel's instrument kind stays as it was), and
`tagsOf` keeping a repeated extra tag.

## Remaining

- Only JUCE drawing is host glue: `DrumShotHost`'s `writePng` / `writeMenuPng` (and the `RackView` snapshot) plus
  the file writes. A real host forwards the rack calls to `DrumRack` and the view calls to `RackView`.
- `DrumRack` keeps the rack's data and the Drum Rack behaviour; building the patcher's audio / MIDI cables,
  surfaces and published parameters (`Rack::compile`'s graph half) is still with the host, as `lynx-core` has not
  ported `rack::compile` yet.
- `write_loop_samples` assumes JUCE `Random`'s `seed = seed * 1664525 + 1013904223`, `nextFloat = (seed >> 8) /
  2^24`; it is tested for length, determinism and range, not against a JUCE render.
- `src/ui/Pad*` files: none exist in the C++ tree.
