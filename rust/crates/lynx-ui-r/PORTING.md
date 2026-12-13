# lynx-ui-r porting notes

`cargo test -p lynx-ui-r` passes for this crate's own tests; workspace builds may fail on unrelated broken crates.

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

## Remaining

- Only JUCE drawing is host glue: `DrumShotHost`'s `writePng` / `writeMenuPng` (and the `RackView` snapshot) plus
  the file writes. A real host forwards the rack calls to `DrumRack` and the view calls to `RackView`.
- `DrumRack` keeps the rack's data and the Drum Rack behaviour; building the patcher's audio / MIDI cables,
  surfaces and published parameters (`Rack::compile`'s graph half) is still with the host, as `lynx-core` has not
  ported `rack::compile` yet.
- `write_loop_samples` assumes JUCE `Random`'s `seed = seed * 1664525 + 1013904223`, `nextFloat = (seed >> 8) /
  2^24`; it is tested for length, determinism and range, not against a JUCE render.
- `src/ui/Pad*` files: none exist in the C++ tree.
