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
  - `ara_channels_by_plugin`: the song's ARA channels grouped by plugin, skipping plugins that already failed.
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
    content readers, the archive reader / writer, analysis state and archive restore / store.
- `clap_gui.rs` - the GUI extension and host timer / message-loop dispatch of `src/plugin/ClapEntry.cpp` as state
  machines: the native API (win32 / cocoa / x11), create / destroy, size, parent, show / hide, the resize hints, and
  the Linux 16 ms timer with a `Clock` (a `ManualClock` in tests) and `HostTimer` / `MessageQueue` hooks. The
  scheduling edge cases are modelled: no drift (periodic from the due time), a capped catch-up after a stall (the
  rest dropped and recorded), at most 16 messages per tick even with a queue that keeps refilling, and a message
  that asks for another tick is counted and deferred, never run re-entrantly.
- `rack_reuse.rs` - the plugin-instance reuse decisions of `RackState::build` in `src/core/RackRenderer.cpp`
  (rounds 168s / 190az): `match_by_instance`, `same_plugin_processing`, `same_hosted_plugin`, the forced-rebuild
  hook, and the channel / effect-slot keep-or-create verdict against `lynx-core`'s `ChannelDef` / `EffectSlot`. A
  fake `RackState` test runs the verdicts over successive builds (first build, reopened project, reordered
  channels, one changed channel, sample rate / ARA link / forced rebuild).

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

`cargo test -p lynx-plugin-e` -> 40 passing:

- ARA model / archives (7): base64 round trip and failures, archive restore with the archive-id fallback,
  pending-archive merge / replace / output, stretched region properties, region add / update / remove, channel
  keep / create / reset / remove, channel grouping by plugin.
- ARA SDK in memory (9): model objects and region sequence per channel, regions and bindings, audio readers at the
  asked precision, content readers over the timeline, model updates, archive write / read, a bound plugin
  instance, the playback controller, and a whole session over `MemorySdk`.
- CLAP (13): audio ports, note ports, parameter metadata / text, latency, state save / load, activation, the
  processor listener; GUI state; timer registration; burst limit; drift / catch-up; deferred re-entrancy; an
  unstarted timer and a backwards clock; per-callback burst during catch-up; restart from now.
- Rack reuse (5): instance-tag matching, the processing options, running-instance / saved-state rules, the
  channel / slot verdicts, and the fake-rack build sequence.

