# lynx-plugin-e porting notes

Crate for the ARA 2 host bookkeeping and the CLAP plugin extensions that were not already ported in
`lynx-plugin-c`, `lynx-platform` or `lynx-platform-b`. Depends on `lynx-core`, `lynx-platform` and
`lynx-plugin-c`.

## Ported here

- `ara_documents.rs` - the document / region / archive bookkeeping of `src/engine/AraHost.cpp` (round 190kx):
  - base64 encode / decode of a document archive (`juce::Base64`);
  - `archive_restore`: a pending archive decoded, with the plugin's own archive id when the saved one is empty;
  - `merge_pending_archives` / `archives_with_pending`: a made document keeps its state, a not-made one keeps the
    project's newest archive, and `archives()` returns the made documents' archives plus the pending ones;
  - `region_props`: ARA playback-region properties, time-stretching only when the clip is stretched and the plugin
    supports the transformation;
  - `plan_regions`: the add / update / remove diff of a channel's regions by clip uid (only add / remove make the
    renderers follow);
  - `plan_channels`: the per-document channel sync (keep, create, reset when the sample path changed, remove when no
    longer an ARA channel);
  - `ara_channels_by_plugin`: the song's ARA channels grouped by plugin, skipping plugins that already failed;
  - `playhead_time` / `instrument_idle` / `render_block_allowed`: `AraPlayHead::getPosition`'s tempo-map rewrite of
    the song's seconds/samples (only when the map is not constant and a ppq position exists), and `AraInstrument`'s
    idle and render guards (no render when stopped with the editor closed, for an empty block, a crashed binding,
    a held callback lock, or an unprepared binding).
  The ARA SDK / JUCE side (creating the model objects, binding instances, restoring / storing through the document
  controller) is the documented host boundary; the decisions are what this module ports.
- `clap_ext.rs` - the plugin extensions of `src/plugin/ClapEntry.cpp`:
  - audio ports (main input, side-chain input, output; an instrument has no input);
  - note ports (an instrument's CLAP/MIDI note input);
  - parameters (`ParameterHost` trait: info, value, value-to-text, text-to-value, 0..1 automatable);
  - latency;
  - state save / load over `OutputStream` / `InputStream` traits, including the "a loaded state is not an edit" and
    the rescan-values rules;
  - activation (input buses stereo for an effect, none for an instrument, the side-chain buffer and MIDI space);
  - the processor listener (a loaded state is not an edit, the flush request, the main-thread-only project-dirty and
    latency callbacks).
- `ara_sdk.rs` - the ARA SDK host boundary and a complete in-memory implementation:
  - the host traits (moved here when the duplicate `ara_host.rs` was deleted): `AraDocument` / `AraBinding`
    (document controller and bound instance), `AraPluginHost` (loading the plugin), `ChannelObjects`,
    `ViewSelection`, the ARA roles / content type constants, and `PlaybackController`;
  - the concrete SDK interfaces: `AudioAccess` / `AudioReader` (with `AudioBuffer` F32 / F64), `ContentAccess` /
    `ContentReader` (`ContentType` tempo entries / bar signatures, `ContentGrade`), `ModelUpdates`, `Archiving`
    with `ArchiveReader` / `ArchiveWriter`, `Renderer`, `PluginInstance`, `RegionSequence`, and `Playback`;
  - `MemorySdk` / `MemoryDocument` / `MemoryBinding`: audio sources (with their sample), audio modifications, region
    sequences, playback regions, bound instances (playback and editor renderers, plugin instance), the timeline
    content readers, the archive reader / writer, analysis state and archive restore / store. The in-memory readers
    follow the C++ host interfaces exactly: frames past a sample read as silence, only the sample's channels are
    written, and only a modification change counts as an edit (the region-change body is empty).
- `clap_gui.rs` - the GUI extension and host timer / message-loop dispatch of `src/plugin/ClapEntry.cpp` as state
  machines: the native API (win32 / cocoa / x11), create / destroy, size, parent, show / hide, the resize hints, and
  the Linux 16 ms timer with a `Clock` (a `ManualClock` in tests) and `HostTimer` / `MessageQueue` hooks. The
  scheduling edge cases are modelled: no drift (periodic from the due time), a capped catch-up after a stall (the
  rest dropped and recorded), at most 16 messages per tick even with a queue that keeps refilling, and a message
  that asks for another tick is counted and deferred, never run re-entrantly.
- `latency_transport.rs` - `src/core/LatencyTransport.h` (round 190te, issue #356): the two switches
  (`patternOn` off by default, `otherOn` on; the layout picks one), `slotLate` (a slot's lag is the PDC plan's
  `slotInput` with automatic PDC, else the active slots before it on the insert; never below 0), and the per-slot
  walk of `RackRenderer::runEffects` (`slotPositions`: each slot's lag and the position LYNX's synced effects are
  told, floored at the song's start). The renderer that sets the lag and the hosted play head
  (`lynx-instruments::host`) stay the engine's.
- `rack_reuse.rs` - the plugin-instance reuse decisions of `RackState::build` in `src/core/RackRenderer.cpp`
  (rounds 168s / 190az): `match_by_instance`, `same_plugin_processing`, `same_hosted_plugin`, the forced-rebuild
  hook, and the channel / effect-slot keep-or-create verdict against `lynx-core`'s `ChannelDef` / `EffectSlot`. A
  fake `RackState` test runs the verdicts over successive builds (first build, reopened project, reordered
  channels, one changed channel, sample rate / ARA link / forced rebuild).
- `rack_reuse.rs` also ports the hosted-plugin helpers around that branch:
  - `patcher_hosts_plugins`: whether a Patcher holds a hosted plugin anywhere, nested Patchers included (a
    Patcher that does is built from nothing at a new sample rate, issue #134);
  - `patcher_rebuilds_inside`: whether a forced rebuild (`Factories::rebuildPlugin`) touches a plugin in a
    Patcher, nested ones included (round 190ap);
  - `forget_hosted_plugin_channel` / `forget_hosted_plugin_slot`: the shape-only edit that makes the next build
    create one crashed plugin again from the song's saved state, without editing the song (round 190ao,
    `tests/Reload190aoTests.inc`);
  - `match_by_instance_with_fresh`: the build's `freshInstances` set over the instance match (a remote reset
    replaces exactly the devices it names);
  - `same_branches` / `same_slot_setup` / `same_container`: the parallel-container reuse comparison (the C++
    `sameBranches` / `sameSlotSetup` / `sameContainer`, REA round 87). A container bakes its children, their
    settings and its modulation links in when it is built, so a parallel slot keeps its running effect only when
    all of that is unchanged; editor bookkeeping (title, smart disable, the rest of the hosted plugin's saved
    state) is not part of it.
- `stretch_key.rs` - the deferred stretch render's key and deferral decision of `src/core/RackRenderer.cpp`
  (round 190un, issue #381): `stretch_request_key` (the file, kind, tempo, stretch settings and warp points,
  every warp-mode setting, the precomputed span's variant key and, for an audio clip, the PolyEdit state key -
  formatted exactly as the C++: `|%.17g` pieces, `std::to_string` in the variant key, `%.6g` in the options key)
  and `stretch_deferrable` (both sides the same sample-like channel - a sampler or audio clip with one file, no
  zones, not FLM's Slicer / DW Sampler - and the new side a stretch not already playing), with their helpers
  `stretch_options_of` / `stretch_options_key` / `preserve_division_beats` / `stretch_bakes_pitch`
  (`src/core/TimeStretch.cpp`), `variant_key` (`src/core/SamplePrecompute.h`) and `polyedit_state_key`
  (`src/core/PolyEdit.cpp`). Tests from `tests/StretchDefer190unTests.inc` (`stretch190un_request_key`).

## Skipped as already ported (duplicates)

- `src/core/AraLink.h` -> `lynx-core::song::{AraLink, AraDocumentArchive}`.
- `src/core/AraRegions.h` -> `lynx-plugin-c::ara_regions` (regions, time map, tempo entries, bar signatures, ARA
  insert rules), with `tests/Ara190kxTests.inc`.
- `src/plugin/ClapEntry.cpp`'s module entry / factory -> `lynx-plugin-c::clap_entry`; its descriptors, feature
  lists, event translation, pending parameters, audio routing and transport -> `lynx-platform-b::clap_entry`.
- `src/plugin/Vst3Entry.cpp`, `Lv2Entry.cpp` -> `lynx-plugin-c`; `ExportCatalog.h`, `ExportProcessor.cpp`,
  `LinkAnchor.cpp` -> `lynx-platform`; `lv2/JuceLV2Defines.h` -> `lynx-platform-b`.

## Overlap: which ARA host should survive

Following the ranking below, this crate's duplicate `ara_host.rs` (the `AraHostState` state machine) was deleted in
this batch; `ara_sdk` stays as the in-memory SDK and now owns the host-boundary traits.

Two ports of `src/engine/AraHost.cpp` exist: `lynx-plugin-c/src/ara_host.rs` and this crate's `ara_sdk.rs`. Ranked by
completeness:

1. **`lynx-plugin-c::ara_host`** - the broader ARA SDK boundary: `AraBackend` covers audio access,
   content access, model updates, playback, editor selection, archiving, document info and restore outcomes, and
   `Session<B>` is generic over it; it lives beside the canonical `ara_regions` and has its own tests.
2. **`lynx-plugin-e::ara_sdk`** - the host-boundary traits plus a complete in-memory SDK (`MemorySdk`) that makes
   the whole interface executable; its SDK interface set is narrower than `AraBackend`'s.

**Recommendation:** keep `lynx-plugin-c::ara_host` as the ARA host, move `ara_sdk`'s in-memory backend into it if an
executable backend is wanted, and drop `ara_sdk` from this crate after that. The ARA model (`ara_regions`) and the
host should stay in one crate.

## Remaining (not in this crate)

- The real ARA SDK dispatch (`third_party/ara`) and JUCE `ARAHostDocumentController`: the C ABI host refs, the
  document controller's edit guards and threads, and the actual plugin instances. `ara_sdk`'s in-memory
  implementation is the executable model; the C ABI objects are glue.
- The ARA host state machine (`AraHostState`): deleted here in favour of `lynx-plugin-c::ara_host` (see above).
- The JUCE `AudioProcessor` implementation itself (audio callback into the engine, editor, host parameter gestures).
- The CLAP GUI's `juce::AudioProcessorEditor` and its native window attachment, and the JUCE message loop itself
  (the scheduling state machine is ported; the queue and timer are the host's).
- `RackState` (the instruments, effects, routing and task graph) and its callers stay the engine's
  (`lynx-engine` / `lynx-core`): they need the DSP instruments and effects. Only its plugin-reuse decisions are here,
  checked against a fake rack.

## Tests

`cargo test -p lynx-plugin-e` -> 167 passing:

- ARA model / archives (17): base64 round trip and failures (padding ending a block, junk refused, empty text),
  archive restore with the archive-id fallback (and an empty saved archive), pending-archive merge / replace /
  output (the last of one plugin in a project wins, stored archives come first), stretched region properties,
  region add / update / remove, channel keep / create / reset / remove (the seen mark resets each pass), channel
  grouping by plugin (several channels per plugin, only failed plugins skipped), the playhead's tempo-map rewrite
  (ppq 0, zero sample rate, `llround` rounding), and the ARA instrument's idle / render guards.
- ARA SDK in memory (24): model objects and region sequence per channel, regions and bindings, audio readers at the
  asked precision (silence past the sample, only the sample's channels written), a mono reader, content readers over
  the timeline, model updates (only a modification change counts as an edit, an unknown source is logged), archive
  write / read (bounded reads, a zero-filled gap, an overflowing write refused), a renderer's one-of-each ordering,
  a bound plugin instance, the playback controller, a whole session over `MemorySdk`, and the C++ edge paths: fewer
  buffers than the sample's channels, a 64-bit reader refusing a 32-bit buffer, re-making a channel resetting its
  regions / binding / model objects, region edits on a missing channel, re-binding from the current model, the
  binding's editor / tempo-map / selection state, the sample-seconds guards, and the document's settings / failed
  restore / absent store / destroy. Later edges: precision checked only on the buffers a reader writes (a mono reader
  ignores a second buffer of the wrong type), an empty archive write at any position placing nothing, re-making or
  removing one channel leaving the others' objects / regions / binding alone, analysis state tracked per channel and
  content type, and a binding's unknown clip being ignored by both renderer updates.
- CLAP (17): audio ports, note ports, parameter metadata / text, latency, state save / load, activation, the
  processor listener; GUI state; timer registration; burst limit; drift / catch-up; deferred re-entrancy; an
  unstarted timer and a backwards clock; per-callback burst during catch-up; restart from now. Later edges: an
  out-of-range id rejected before it indexes, a state crossing the 4096-byte chunk and an empty state still applied,
  a stream that writes nothing failing the save, a text cut to the host buffer and at a UTF-8 boundary, latency
  wrapping through `u32`, and the parameter-change boundary (index == count, `i32::MAX`) with the dirty flag only on
  the main thread.
- Latency transport (5, from `tests/Latency356teTests.inc`): the layout picking the switch, a slot's lag with and
  without automatic PDC, the two extras' defaults, each slot's lag through the chain (summed, bypassed, probe first),
  and a synced effect's position never below the song's start.
- Low latency (6, from `tests/AudioX190aqTests.inc`): the live path, a send cycle leading back to its start, a live
  input needing an input and arm or monitor "On", and the slot-mask bounds.
- Rack reuse (21): instance-tag matching (and the build's fresh-instance override, duplicate tags, a zero usable
  count), the processing options (creation options only), running-instance / saved-state rules, the channel / slot
  verdicts, the fake-rack build sequence, a Patcher hosting a plugin (nested effect Patcher included) at a new sample
  rate, a forced rebuild reaching a Patcher's plugins, forgetting only a hosted plugin (twice is harmless and keeps
  the saved state), the forget-once-then-keep-again shape sequence, reloading a mixer slot while its neighbours and
  channels stay, undo after a reload keeping the new instance, a reload starting from the song's saved state while
  editing only the shape, a container's branch / child / link structure deciding its reuse (an extra child is not the
  same), and a container child keeping its sound fields but not its labels.
- Stretch request key (11, from `tests/StretchDefer190unTests.inc`): the whole key text of the C++ test channel
  pinned byte for byte, and every change the C++ test makes to it (tempo, warp beats, stretch method, a warp-mode
  grain, a precompute flag move it; name and volume do not), a sampler's region / loop-override variant key and
  an audio clip's PolyEdit state key, the deferral verdicts of the C++ test plus zones / no file / mixed kinds /
  FLM Slicer and DW Sampler markers, the options key's Beats law / preserve / loop / envelope and Tones / Texture
  / Complex Pro branches, the preserve divisions, the precompute list's order, the FNV state key, and the
  `%.6g` / `%.17g` / `%f` number formats.

