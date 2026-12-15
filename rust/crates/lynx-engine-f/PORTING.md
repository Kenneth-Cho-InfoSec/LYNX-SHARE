# lynx-engine-f: plugin hosting

Port of the plugin-hosting files of `src/engine`. SDKs stay outside: the logic around them is ported, and
each SDK call site is a documented host trait or a documented input.

## Modules

| C++ | Rust | What is ported |
|-----|------|----------------|
| `JsfxFormat.cpp`, `core/Jsfx.cpp` (its pure logic) | `jsfx` | identity (normalise, locate, unique id, source hash), header detection, roots, file policy, scanning, the scanned-script description build (`Header::from_reported` trimming / file-stem name fallback, `find_all_types_for_file`: category from first tag else parent folder, manufacturer else "JSFX", per-role unique id, effect-then-generator listings, `name_of_plugin_from_identifier`, `plugin_needs_rescanning`), saved state, slider curves / text / steps, the `Instance` queue / read-back / state / latency, the panel reads (`script_changed` / `instance_has_gfx` / `latency`) and `set_slider_value` through the slider's parameter, the `.rpl` bank programs (`Bank` / `BankPreset`, `num_programs` / `current_program` / `program_name` / `set_current_program` loading the preset's state, zero tail, MIDI in and out), the format flags (trivial to scan: PluginHost scans these in its own process), and the `--selftest` reference render (`test_input`, `hash_floats`, `compare_render`) |
| `PluginSandbox.cpp` | `plugin_sandbox` | sandbox mode, process groups, the always-separate list, the 32-bit module cache, the PE architecture reader, the death log, the running group registry, the teardown-thread bookkeeping and process-death marking |
| `PluginHost.cpp` | `plugin_host` | crash log, module identity, VST3 class-id hashes, `HostedParameterChanges`, `TimedParameterQueue`, FL's fixed block size and `FixedBlock`, the session-wide fixed-block setting (`setFixedPluginBlock` / `fixedPluginBlock`), the scan decision, the blacklist retry / needs-scan / LV2-stamp decisions, the listed-inside-bundle and module-file decisions, `scan-empty.txt` / `scan-misses.txt` persistence, the scan candidate filter, `filesToScanFor`, the background scan's scheduling state (start / progress / cancel / finish) and its save cadence, the scan orchestration (`scan` / `scanFiles` / `scanJsfx`, `forgetFile` / `forgetAll`) over a host trait, the plugin list XML round-trip (through `lynx-bridge`'s `PluginDescription` codec), `other_build` / `build_for`, `played_elsewhere` / `is_installed`, `portable_identity` / `find_by_identity`, `apply_values` / `read_values`, `find_foreign`, and CLAP FL wrapper state conversion |
| `PluginHost.cpp` (`PluginInstrument` / `PluginEffect`) | `plugin_instance` | note/pitch laws (`HostNotePitch.h`), MPE laws (`Mpe.h`), sent-key and note-tag bookkeeping, MPE member channels, the bounded MIDI queue and its recovery, pitch bend / slides, note expressions, MIDI / own-note / hardware output collection, effect latency / tail and parameters, `midiControlValue` on both wrappers, `followsChannelPorta`, and `RenderState::aux_output_count` (`auxOutputCount`: every output only while `anyAux`) |
| `ClapFormat.cpp` | `clap_format` | descriptor identity (JUCE hash and description), the description's descriptor-id lookup, the state-context scope, remote pages (parameter-id -> index, 64-page cap, failed `get` skipped) / voice info (extension + message-thread + successful `get`), the probed-extension list and the `--clapext` description text, the format's file / folder / rescan decisions (`fileMightContainThisPluginType`, `findAllTypesForFile`, `searchPathsForPlugins`, `getDefaultLocationsToSearch`, `getNameOfPluginFromIdentifier`, `pluginNeedsRescanning`), the deferred teardown queue, preset file filtering, `ClapParameter` (plain <-> normalised, stepped `getNumSteps`, automatable/discrete flags, truncated name, `getValueForText`), the `EventList` byte pool (8-aligned slots, full-pool/offset drops, stable `sortByTime`) and `makeEvent` headers, the audio-port channel counts (`mainPortChannels` / `furtherPortChannels`), the format flags and `addPluginFormats` order, the note-expression dialect state (`setClapNoteExpressions`, issue #108), tail declaration and the thread-pool counters / worker-count and pool-split decisions, MIDI in (`MidiTranslator` = `addMidi`: CLAP-dialect notes, held-note release on all-notes-off / choke on all-sound-off, member-channel note expressions via `mpe_note_expression` / `mpe_bend_cents` from `core/Mpe.h`, raw fallback past 3 bytes dropped), MIDI and parameter out (`translate_output_event` = `outEvents.try_push`), sample-accurate timed parameters (`timed_parameter_events`), the transport (`fill_transport`, 2^31 beat / second scaling), the preset crawl receiver (`PresetCrawl::begin_preset` / `add_plugin_id`, file-stem name fallback, the 8192 cap; `own_presets`) and its programs (`num_programs` / `current_program` / `program_name` / `can_set_program`, the `from_location` arguments, `tail_length_seconds` with `u32::MAX` infinite), and the buses (`buses_for`, the Sidechain bus and `is_buses_layout_supported`) |
| `Vst2Format.cpp` | `vst2_format` | ABI constants and MIDI event, describing a plugin, pin names, file filtering and default folders, the scan path filter / identifier name / rescan and still-exist decisions, the shell sub-plugin enumeration and description, the instance id check, FL wrapper state capture / restore, preset chunk access, `Vst2Parameter` (stored/default value, unclamped `setValue` forwarding, `getValueForText`, and `getText`: the plugin's own display+unit only on the message thread at the current value, else `String (v, 3)`), the format flags, `busesFor` (stereo-paired input / output buses from the pins' names and flags), the instance programs and tail (`num_programs`, `current_program` / `set_current_program` over `Vst2Effect`, `program_name` indexed-then-current, `tail_length_seconds` past-one-sample, `has_editor`, `accepts_midi` / `produces_midi`, `current_process_level`), `update_time_info` (120 bpm / 4/4 defaults under the play head, transport-changed on a playing change), and the plugin's sent MIDI (`collect_sent_events`, `sent_event_to_midi`) |
| `AraHost.cpp` | `ara_host` | ARA plugin list, channel grouping, pending archives, region diff, playback-region properties, sample clipping, cleanup, editor view selections and archive merging |
| `SandboxWorker.cpp`, `PluginSandbox.cpp` (the proxy / child loop) | `sandbox_proxy` | the group pool (join or launch, prune), the parent proxy (open, state, parameters, block handshake, death, retirement) and the child side (slots, message loop over the bridge-b wire) |

## Reuse instead of a second port

`lynx-plugin-d` is a dependency (the batch asked for it for `scan_policy`). It already holds complete ports
of two of the batch's subjects, so they are reused, not duplicated:

- `lynx_plugin_d::ara_host` (`AraHost` / `AraBackend`): the ARA document controller and binding lifecycle,
  including archive restore on a fresh document. `ara_host` here keeps the pure model decisions around it
  and has an integration test that drives the ported lifecycle with a recording backend.
- `lynx_plugin_d::scan_policy` (`ChildWatch`, `timeout_ms`, `format_of_file`, `lv2_stamp`): the scan limits
  and child watch. `plugin_host::scan_decision` is the decision LYNX makes with it.

The sandbox child protocol (message tree, shared block, parent / child dispatch, process supervision) is
already ported in `lynx-bridge` and `lynx-bridge-b`; `plugin_sandbox` here is the policy and bookkeeping
around it, not a second protocol.

Already ported elsewhere, not repeated:

- `src/plugin/*Entry.cpp` (LYNX's own VST3 / CLAP / LV2 builds): `lynx-plugin-c` and
  `lynx-platform::plugin_host`.
- `core/AraRegions.h`: `lynx-plugin-c::ara_regions` (its `regionsOf` output is an input here).
- The device / stream layer: `lynx-engine-host`.

## The host boundary

- `jsfx::JsfxRuntime`: one running ysfx instance (init, process, sliders, MIDI, state, PDC).
- `jsfx::Header::from_reported`: the name / author / tags / pin counts ysfx reports for a loaded script
  (`ysfx_get_name` etc.); the trim and file-stem fallback around them are ported.
- `plugin_sandbox::{SandboxFiles, ArchReader, TeardownSpawner}`: settings files and module dates, module
  headers, and where a teardown thread comes from.
- `plugin_host::HostedInstance` (in `plugin_instance`): the JUCE `AudioPluginInstance` calls the wrappers make.
- `clap_format::Teardown`: deactivate / destroy of one CLAP instance on the message thread.
- `vst2_format::{Vst2Effect, StateCodec}`: the `AEffect` function pointers, and FL's wrapper byte layout
  (`lynx-core-d::flwrapper`).
- ARA model objects come from `lynx-plugin-d::ara_host::AraBackend`; `ara_host` takes plain regions and
  channel state and returns the host's decisions.

## Tests

`cargo test -p lynx-engine-f` -> 175 passing.

- From `tests/Jsfx190pjTests.inc`: `jsfx190pj_paths_and_ids`, `jsfx190pj_headers_and_roles`,
  `jsfx190pj_saved_state` (the bundled-pack and ysfx-runtime cases need the embedded pack / ysfx).
- From `tests/Ara190kxTests.inc`: the region-set rules (diff, stretch flags, clipping, grouping), plus the
  ported document lifecycle with a recording backend.
- From `tests/Bridge176aTests.inc`: PE header architecture detection, non-PE rejection, and Steinberg VST3 bundle folder names.
- From `Vst2Format.cpp`'s format class: the search-path filter (bundles excluded, once each), the identifier name, the rescan and still-exist decisions, the shell sub-plugin enumeration (guard, trimmed UTF-8 names, shared description with the sub-plugin id), and the instance id check (a shell's sub-plugin is exempt).
- Fake-host tests for every new piece: the JSFX slider curves and instance queue, the reference render, the
  sandbox settings / bitness cache / group registry / teardown threads / death marking, the scan decision,
  blacklist retry / needs-scan / LV2 stamp / listed-inside / module file, candidate filter, `filesToScanFor` and persistence, the
  background scan state and save cadence, the scan orchestration, the plugin list XML round-trip, the VST2 wrapper state, the CLAP state context and teardown queue, and the plugin
  instrument / effect MIDI state machine, the effect latency / declared-tail law and the connection modes, and the
  generator smart-disable hold / idle query.
- From `JsfxFormat.cpp`'s `--selftest` scan checks: the bundled soft clipper's id and fields, the MIDI
  chord trigger listed as effect and generator, the test-signal generator only, the hand-written
  gain/synth scripts' manufacturer/category fallbacks, and the extensionless REAPER-style file.
- From `src/engine/HostingTests.cpp` (`--clapext`, the LYNX Test Ext plugin): the CLAP remote-page
  parameter indexes (1, 0, empty), voice info 3 of 16 with overlapping notes, and the description text
  naming every offered extension; plus the CLAP format's file / stem / scan-path / default-folder decisions.
- Fake-host tests for the block-level translations: CLAP MIDI in (notes, held-note release, note expressions, raw fallback) and out (parameter updates, note-on velocity-0-as-off, raw MIDI trimming), timed-parameter clamping into the block, `fillTransport` (defaults, signature clamp, loop seconds at the overridden tempo), the preset crawl receiver (ids by ABI, stem fallback, 8192 cap) with `own_presets` and the program / tail laws, the CLAP buses and sidechain layout law, `busesFor`'s pin pairing for VST2, its program naming (indexed, then current-only) and tail law, `updateTimeInfo`'s defaults and transport-changed flag, its sent-MIDI filter and clamp, and the JSFX bank programs loading their states.
- The hosted-parameter wrappers and format-level decisions: `ClapParameter` conversions / steps / text,
  the `EventList` pool (alignment, drops at the byte and offset caps, stable time sort) and event headers,
  the CLAP audio-port counts and thread-pool counters (the test plugin's one request carrying 8 tasks),
  the note-expression dialect law, `Vst2Parameter`'s plugin-formatted text rule (message thread, current
  value within 1e-6, else three decimals), the JSFX / VST2 / CLAP format flags, and the JSFX panel reads
  with `setSliderValue`'s clamp through the slider's curve, and `PluginHost::suggestedFolders`
  (the standard folders unconditionally, then FL's existing VST and database folders).

## Remaining

- The JUCE `AudioPluginFormat` / `AudioPluginInstance` adapters (JSFX, CLAP, VST2) and the sandbox child
  protocol / proxy instance: SDK and OS objects (the protocol is in `lynx-bridge`).
- `PluginHost`'s JUCE scan process, background scan, plugin list XML and blacklist calls: JUCE. The portable
  policy and file formats are ported.
- The `PluginInstrument` render graph (buffer routing, fixed blocks into the plugin, side inputs): JUCE and
  `lynx-engine`'s audio code. The MIDI / note state machine is ported.
- `--selftest` / `--jsfxbench` end to end: they need a real ysfx build. The reference-render flow and the
  bench line are ported.
- `JsfxPackData.h` / `JsfxReference.h`: generated data, not logic. The pack source (`resources/jsfx`) and
  upstream ysfx headers are present, but making the data needs zlib deflate (`tools/make_jsfx_pack.py`) and a
  built upstream ysfx renderer for the reference; this crate has neither, so the data is not generated.
- `ClapTeardownTest.cpp` / `AraTest.cpp` end to end: their pure rules are covered; the rest needs real plugins.
