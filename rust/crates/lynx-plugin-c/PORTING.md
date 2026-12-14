# lynx-plugin-c porting notes

Crate for the plugin sources: the VST3 / CLAP / LV2 entries, the ARA host and model, the bank factories whose
engines are in this workspace, and the shared `AudioProcessorHost` the entries ask for their processor.

## Ported here

### Plugin entries

- `vst3_entry.rs` — `src/plugin/Vst3Entry.cpp`: the VST3 build's flags (`JUCE_VST3_CAN_REPLACE_VST2` off, ARA off,
  component flags 0), the shared identity, `JucePlugin_VSTUniqueID` = `JucePlugin_PluginCode`, and
  `createPluginFilter` → `AudioProcessorHost::make_processor_at (LYNX_EXPORT_INDEX)`.
- `lv2_entry.rs` — `src/plugin/Lv2Entry.cpp`: the LV2 build's flags and identity, `JucePlugin_LV2URI` from
  `lv2_defines`, and `createPluginFilter`.
- `clap_entry.rs` — `src/plugin/ClapEntry.cpp`: descriptors and feature lists, the event translation, the pending
  parameter notifications, the main / side-chain audio routing, the audio / note port descriptions, the transport
  and play head, the plugin factory (count / descriptor / create-by-id) and the module entry's init / deinit /
  get_factory. The CLAP ABI structs and the JUCE adapter are glue.
- `lv2_defines.rs` — `src/plugin/lv2/JuceLV2Defines.h`: `https://lynx-share.com/plugins/lv2/<id after
  com.ka1-s.lynx.>`.

### ARA

- `ara_regions.rs` — `src/core/AraRegions.h`: the ARA model of an audio clip channel (regions, source / modification
  ids, the tempo-map `TimeMap` with seconds↔ticks, tempo entries and bar signatures), the ARA-on-a-mixer-insert
  rules (`ara_insert_slot`, `insert_link`, `effective_link`, `insert_channels`, `project_inserts`, routed channels)
  and the ARA channel predicates.
- `ara_host.rs` — the portable logic of `src/engine/AraHost.{h,cpp}` behind the documented `AraBackend` trait:
  - the document registry (one document per plugin id, the failed set, pending archives) and `sync`'s diffing of
    the song's ARA channels: channels by plugin, path changes, model-object creation, region placement / update /
    removal, binding, removal of channels that left ARA and of empty documents;
  - the region rules: only playing clips, sample-end clipping, time-stretch only when the plugin supports it;
  - archives given back once to a fresh document, and pending archives kept for documents not made;
  - the timeline (tempo entries and bar signatures) reported only when it changed, and the play-head map;
  - audio access (`read_audio_samples`, with its refusal and zero-fill rules), content readers, model updates,
    playback requests, editor selections and the analysis heartbeat.

  `AraBackend` is the ARA SDK / JUCE side (handles are opaque ids): document controller, model objects, instance
  binding, renderer registries, archive store / restore and selection notification. The tests' `Fake` is a complete
  in-memory backend (documents, channels, regions with their properties, bindings and renderer sets, play-head maps,
  edit nesting), so the whole state machine runs end to end and its result is checked as a model, not only as calls.

### Bank factories

- `bank/mod.rs` — the factory shape: a preset is its name, menu folder, search words and an engine parameter table
  (`ParamTable`: index → value), plus what writes it into a channel. `BankPreset::as_platform_preset` is the
  `lynx-platform` `lynx_banks::Preset::apply` boundary; `register` puts a bank in the registry.
- `bank/trims.rs` — `src/core/BankTrims.{h,inc}`: the per-preset loudness trim, its table parsed from the C++ include.
- `bank/dx10.rs` — `src/core/Dx10Bank.cpp` in full: the 15 DX10 presets and their 22-knob state encoding. The table
  is the knobs after the state's 16-bit quantization, so factory → apply → read-back is exact.
- `bank/bass_drum.rs` — `src/core/BassDrumBank.cpp` in full: the 20 BassDrum presets on the documented "SSLF" state
  layout, checked against `lynx-dsp-f`'s `bass_drum` reader.
- `bank/drum_synth.rs` — the DrumSynth Live kits of `src/core/DrumBanks.cpp` and the DrumSynth part of
  `src/core/BankStates.cpp`: patches of 38 integers laid over the 120 slots with `lynx-dsp-f`'s
  `drum_synth_live` constants, one-octave kits repeated every 12 keys.
- `bank/gms.rs` — `src/core/GmsBank.cpp` in full: the 21 GMS presets on the documented "SSLF" + "Syn4" state
  layout (path slots, 212 parameters, preset name) with per-preset `BankTrims` level trim.
- `bank/kepler.rs` — `src/core/KeplerBank.cpp` in full: the 22 Kepler presets ("Kepler-1") and 20 Kepler Exo
  presets ("Kepler-2") on their wrapped parameter streams.
- `bank/mini_synth.rs` — `src/core/MiniSynthBank.cpp` in full: the 24 MiniSynth presets on the documented "SSLF" +
  `.flms` (`HEAD`/`DATA`/`0rev`) state layout.
- `bank/morphine.rs` — `src/core/MorphineBank.cpp` in full: the 24 Morphine presets, their Mor0 chunk writer and
  the A-parameter table read back from the state.
- `bank/poi_zone.rs` — `src/core/PoiZoneBank.cpp` in full: the 24 PoiZone presets, built on `lynx-dsp-b`'s
  `poi_zone::default_state` and written at its `param_offset`s; the table is the resulting 156 parameter values and
  `apply` rebuilds the state from it.
- `bank/sawer.rs` — `src/core/SawerBank.cpp` in full: the 24 Sawer presets on the documented "SSLF" + "1rwS"
  96-parameter state layout.
- `bank/slayer.rs` — `src/core/SlayerBank.cpp` in full: the 18 FL Slayer presets on the version-1 29-integer state
  layout clamped to `PARAM_MAX`.
- `bank/transistor_bass.rs` — `src/core/TransistorBassBank.cpp` in full: the 23 Transistor Bass presets (42 patch
  floats, engine variant, and the two sequence presets' 16 steps).
- `bank/beep_map.rs` — `src/core/BeepMapBank.cpp` in full: the 21 BeepMap presets, each drawing its picture
  (harmonics or log-scale notes) and encoding version 0, the 15 settings and a bottom-up 24-bit BMP stream.
- `bank/fruit_kick.rs` — `src/core/DrumBanks.cpp`'s Fruit Kick bank and the Fruit Kick part of
  `src/core/BankStates.cpp`: the 16 presets as six raw integers written into a version-0 state, checked against
  `lynx-dsp-f`'s `fruit_kick` reader.
- `bank/fl_keys.rs` — `src/core/FlKeysBank.cpp` in full: the 14 FL Keys presets on `lynx-core-d`'s
  `flkeys::State` (wavetable name + 15 knobs) through its `write_state` / `parse_state`.
- `bank/harmless.rs` — `src/core/HarmlessBank.cpp` in full: the 21 Harmless presets as raw `modelParams` on
  `lynx-dsp-b`'s `harmless_default_model_params`.
- `bank/toxic.rs` — `src/core/ToxicBank.cpp` in full: the 27 Toxic Biohazard presets on `lynx-dsp-b`'s Toxic
  state - the panel laws, drawn spectra from harmonic recipes, envelopes, filters, unison / mono, effects.
- `bank/plucked.rs` — `src/core/DrumBanks.cpp`'s Plucked! bank and the Plucked! part of `src/core/BankStates.cpp`:
  the 12 presets as five raw integers written as the plugin state.
- `bank/drumpad.rs` — `src/core/DrumBanks.cpp`'s Drumpad bank and the Drumpad part of `src/core/BankStates.cpp`:
  the 17 presets as 38 voice values written as model parameters.
- `bank/sakura.rs` — `src/core/DrumBanks.cpp`'s Sakura bank and the Sakura part of `src/core/BankStates.cpp`: the
  16 presets as 114 values in the first 114 of 146 model parameters.
- `bank/drumaxx.rs`, `bank/lynx_drums.rs` — also present (the Drumaxx kits of `DrumBanks.cpp` / `BankStates.cpp` and
  the LYNX drums banks), not listed in older copies of this note.
- `bank/bank_states.rs` — `src/core/BankStates.{h,cpp}` itself: `fruitKickState`, `pluckedState`, the full
  `drumaxxState` (pad names, mute, master/limiter/EQ), and `channelFor`'s kind dispatch. The bank `make` helpers
  above inline the same encoders, as `DrumBanks.cpp` does via `channelFor`.

## Sweep of `src/plugin`

Every file has a Rust home:

| C++ | Rust |
| --- | --- |
| `Vst3Entry.cpp` | `vst3_entry.rs` |
| `Lv2Entry.cpp` | `lv2_entry.rs` |
| `ClapEntry.cpp` | `clap_entry.rs` |
| `LinkAnchor.cpp` | `lynx-platform` `link_anchor` (skipped duplicate) |
| `ExportCatalog.h` | `lynx-platform` `export_catalog` (skipped duplicate) |
| `ExportProcessor.cpp` | `lynx-platform` `export_processor` (skipped duplicate) |
| `lv2/JuceLV2Defines.h` | `lv2_defines.rs` |
| `plugins.def` | `lynx-platform` `export_catalog` (parsed from the file) |

## Remaining (not in this crate)

- The JUCE plugin adapters themselves (audio callback into the engine, editor, host parameter gestures) and the ARA
  document / instance objects of `AraHost.cpp`; the state machine they drive is ported here behind `AraBackend`.
- LYNX Model's bank: ported with its engine in `lynx-physmod` (`src/banks.rs`), not duplicated here.
- The other bank factories (`Harmor`, `Helix`, `Ogun`, `SimSynth`, `Sytrus`, `FruityDelay`, `Granulizer`): their
  presets are encoded with engine-specific state writers whose engines are not ported in `lynx-dsp` /
  `lynx-dsp-b` / `lynx-dsp-f` / `lynx-fx` / `lynx-physmod` yet (SimSynth's `defaultState` / `setHostParam`
  helpers are not in the workspace either).

## Tests

`cargo test -p lynx-plugin-c` → 80 passing before this batch; the Fruit Kick bank adds 3 tests (validated in a
scratch crate while the workspace's shared crates are mid-port by other owners):

- ARA regions (`tests/Ara190kxTests.inc`): regions follow the clips (muted clips, clip-grid clips, other channels
  and muted Playlist tracks left out), regions end with the sample, stretched clips, ids, tempo entries, seconds per
  tick and the ARA link in channel equality; tempo-map interpolation and bar signatures; ARA inserts feeding the
  channels routed to them.
- ARA host (the in-memory `AraBackend` fake): document / channel / region / binding creation, a no-op second sync,
  a moved clip's region update, removal around release / prepare, a channel leaving ARA, missing plugins and archive
  restore, rejected archives, pending archives, tempo changes, refused bindings, editor selections, analysis polling
  and instrument sample-rate changes, plus audio access, content readers, model updates and playback requests. One
  end-to-end test walks sync → move → remove → tempo change → leave ARA and checks the in-memory model (regions,
  renderer sets, prepared state, maps, balanced edits) after each step.
- CLAP: descriptors and features, events, pending parameters, audio routing, ports, transport, factory and entry.
- VST3 / LV2 entries and LV2 URIs.
- DX10, BassDrum, DrumSynth, Morphine, PoiZone, BeepMap, Fruit Kick, FL Keys, Harmless and Toxic banks: every preset
  applies and reads back its parameter table, names are unique, a known preset's values are checked, and the
  platform registry takes each bank.
