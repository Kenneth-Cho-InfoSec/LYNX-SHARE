# lynx-engine-d porting notes

Second batch of `src/engine` modules that are not in `lynx-engine` or `lynx-engine-host`: the
remote-control protocol, its file security, project packages, media transfer and the checked
file writes the project/export code shares. Every module here is a working port; there are no
stubs.

## Ported

### Remote-control protocol

- `json.rs` (helper, not a C++ file) — the JSON value, parser and writer that stands in for
  `juce::var` / `juce::JSON`. Objects keep their insertion order; numbers are `f64` with the
  shortest round-trip text.
- `remote_json.rs` — `RemoteJsonLimits.h`, `RemoteJsonPatch.h`: `canonical_utf8`,
  `within_nesting_limit` (the pre-parser depth guard, quote-aware, JUCE's single-quoted strings),
  `equal` (with the model-float tolerance), depth/node/item bounds, JSON Pointer parsing and the
  `test` / `add` / `replace` / `remove` operations applied to a copy.
- `remote_auth.rs` — `RemoteAuthentication.h` plus `core/Sha256.h`: `sha256`, `hmac_sha256`,
  `digest_bytes`, `is_lower_hex`, `constant_time_equal`, the `lynx-control/1` `proof` transcript.
- `remote_files.rs` — `RemoteFileSecurity.h`: `random_token`, the private-directory/file checks,
  atomic `write_discovery`, bounded `remove_discovery_if_owned`. Three platform branches:
  - POSIX: effective uid and `0700`/`0600` modes, private temporary file, rename.
  - **Windows (`cfg(windows)`)**: the current user's SID, a protected current-user-only DACL
    (`GetSecurityInfo`, `GetSecurityDescriptorControl`, `GetAce`), reparse-point refusal,
    `BCryptGenRandom`, and a private temporary file published with `MoveFileExW`. It is
    type-checked against `x86_64-pc-windows-gnu`; it cannot be run here.
  - Other targets: std permission checks without the uid/ACL check.
- `remote_control.rs` — the transport of `RemoteControl.cpp`: the mutual `hello` / `challenge` /
  `auth` / `ready` handshake, line framing with byte and time limits, pre-parse UTF-8/nesting
  validation, the `{op, args}` request shape (never a token, op ≤ 100 characters), success /
  failure envelopes, the loopback listener and its discovery record (removed on drop only when it
  is still ours). Boundary: the operations are the `Control` trait (the C++ runs them on the
  message thread against `AudioEngine`).
- `remote_notes.rs` — `RemoteNotes.h`: `to_value` / `from_value` for a `Note`, including MPE
  curves, optional `repeat`, `ratchets`, `ratchetVelocity`, `condition`, `cycle`, `cycleMask`,
  every range/integer/boolean check and the "complete notes first" rule.
- `remote_history.rs` — `RemoteHistory.h`: `mirror_captured_hosted_states` and
  `accept_restored_state` (a `RestoredEntry` trait stands in for the C++ template fields).
- `remote_plugins.rs` — the pure model of `core/RemotePlugins.{h,cpp}`: `Param` / `Shared` with
  their limits (`MAX_SHARED`, `MAX_PARAMS`, `MAX_STEPS`, `MAX_TEXT`), `clean_shared` / `clean`,
  `find`, `value_of` / `set_value` / `clean_values`, `make_ref`, the per-guest `Limiter` and the
  editor `Outbox`. Boundary: the song-wide visitors (`forEachRef`, `refAt`, `uses`, `sanitize`,
  `valueEdits`, `toRender`, `endSession`) need the live-session model.

### Project and media I/O

- `safe_write.rs` — `SafeWrite.h`: `write_with`, `write_with_handed_stream` (the `BorrowedStream`
  furthest-end rule), `write_data`, `write_text` / `write_text_with`, `copy_file` (4 MiB blocks,
  byte count checked), `reason_of` / `reason_of_short_write` (the C++ error-text classification),
  and `CheckedFileStream` / `StreamState`. Temporary file beside the target, every write checked,
  `fsync`, size check, then rename; the target is untouched on failure. Tests include the handed
  stream cases of `src/Iox190rmCheck.inc` §6. One boundary: std has no free-space probe here, so
  a short copy with no error reports the generic reason instead of the disk-full one.
- `file_sort.rs` — `FileSort.h`: `by_time` (time read once, deterministic path-order ties).
- `project_package.rs` — `ProjectPackage.{h,cpp}`: `package_plan`, `unique_name`, `export_zip`,
  `collect_samples`, `copy_data_files`, `collect_into_project`, `extract_zip`,
  `default_extract_root`, `garage_band_package`, `legal_file_name`. Uses
  `lynx-formats`' ZIP reader/writer; extraction refuses entries outside the folder. Boundary:
  `PackageProject` (referenced samples, relocations) and a `project_bytes` closure stand in for
  `Song` + `ProjectFile::toJson`.
- `media_pack.rs` — `MediaPack.{h,cpp}`: the `LYNXFLC1` container, the PCM WAV layout checks
  (16/24-bit integer, 1..8 channels), sample conversion, header/trailer preservation, bounds, the
  10% rule and the byte-exact unpack self-check. Boundary: `FlacCodec` is JUCE's
  `FlacAudioFormat`; no FLAC codec exists in this workspace, so the tests use a run-length
  stand-in that exercises the same container and validation.

- `flstudio.rs` — the pure decisions of `FlStudio.{h,cpp}`: `FlStudioInstall` (`found`, `name`,
  `pluginDatabase`), `hasData` (the case-insensitive check outside Windows), `existingFolder`,
  the platform candidate folders (Program Files, macOS app bundles, Wine drives), `probeFlStudio`'s
  precedence (`LYNX_FL_INSTALL` > setting > registry > newest detected folder; `LYNX_NO_FL`),
  FL's user/shared data fallbacks, its VST folders, `detectFlFolders`, `flFolderVariable`,
  `flQuestion` and `same`; `findFlStudio`'s cache decisions (`Finder`: one look at a time, the
  newest turn wins, a late answer after a wait gave up is a change, a 5 s refresh, no second wait
  on a timed-out question); `readFlPluginDatabase`'s decisions (`read_plugin_database`,
  `FileStamp`, `DbFile`, `ReadStats`, `role_under`: VerifiedIDs.nfo and files over 8 MiB skipped,
  a stamp's cached entries reused, a changed file parsed and kept, the cache rewritten when a
  file changed, the old cache was damaged or its file count changed); the in-crate `.nfo` /
  `.fst` parsers (`parse_fl_plugin_nfo`, `parse_fl_plugin_fst`, `parse_fl_wrapper`,
  `FlPluginParser`, `FlPluginEntry`); and `setFlFolderSetting`'s path decisions
  (`setting_action`, `setting_text`, `setting_saved`). `FlEnv` carries the
  environment/registry/setting answers and `FlFiles` the file system, as in the C++ tests.
  Boundary: the worker thread and its mutex, the registry itself, the settings file, the
  mounted-drive scan, the cache's seal/text format and JUCE's UTF-16 text detection are the
  caller's.
- `flstudio_export.rs` — `FlStudioExport.{h,cpp}`: `optionsFor`'s decisions (`LynxOnly`,
  `fl_factory_data`, `folder_exists`, `sample_seconds` over a caller probe, `PluginRecordCache`
  for the song overload's `(id, state, instrument)` snapshot), `exportProject`'s orchestration
  (`export_project`: thaw, the plan's channels then inserts, labels and legal unique file names,
  the 32-bit float settings and the song + 4 s tail length, per-job and whole-export progress,
  cancel and "cancelled", applying the renders, the full-mixer note, then the write with the
  renders' lines leading the report), `write`'s sample-path mapping (`write_project`,
  `SamplePathMap`: a zip's unique file names, repeated paths, the missing list, and Windows'
  backslash paths for a plain export), the package writing (`write_package`, `read_samples`,
  `song_sample_paths`, `legal_file_name`, `unique_sample_name`) and `report_text`.
  `RenderHost` / `ProjectWriter` / `SampleFiles` / `ExportFlp` / `PackageWriter` are the
  caller's audio engine, `flpexport` song builders and package writer. Boundary: the
  host/FL-install/format machinery behind the C++ lambdas (see Remaining).

### Live sessions

- `live_session.rs` — the pure parts of `core/LiveSession.{h,cpp}`: protocol constants
  (`PROTOCOL_VERSION`, the version gates, `REPLAY_LIMIT`), `keeps_own_settings`,
  `misses_since` / `misses_insert_items` / `misses_live_items` / `misses_diptych`, `saved_by_of`,
  the entity `Key` (`Kind`, wire form both ways, bounds), `Permissions`, the kept-local list,
  `Patch`, `may_edit`, `owner_of`, and the `Authority` bookkeeping (`Proposal`, `Commit`,
  `Change`, `commit_patch`, `since` / `since_epoch`, `lost_commits_of`, permissions and the
  conflict map). Boundary: `PatchApplier` applies a patch (the full `apply` lives with the Song
  entity machinery), and `Authority::propose` / `set_participants`, `diff` and the `Replica`
  need that machinery.
- `live_link.rs` — the queue and state of `LiveLink.{h,cpp}`: `Event`, `State`, the shared `Link`
  (ordered outgoing queue with its byte count, incoming events, stop wake-up, timed `next`),
  `Connection` (`open` / `send` / `send_text` / `events` / `close` / `is_open` / `queued_bytes`).
  Boundary: the `Transport` trait is the WebSocket/TLS upgrade (WinHTTP / system libcurl); a fake
  transport stands in for the relay in tests.
- `remote_plugins.rs` (earlier batch) is the pure model of `core/RemotePlugins` used by
  `LiveRemotePlugins`: the limits and `clean` / `find` / values / `make_ref`, `Limiter`,
  `Outbox`, and now `Place` / `Use`, `for_each_ref` (both), `ref_at` (both), `uses`, `sanitize`,
  `value_edits` and `end_session`. Boundary: `to_render` needs `live::unplayable` and the
  stand-in helpers.
- `live_sessions.rs` — `engine/LiveSessions.{h,cpp}`'s pure decisions beyond the state machine:
  the patch/commit/permissions wire forms (`patch_to_value` / `patch_from_value` /
  `patch_round_trip`, `commit_to_value` / `commit_from_value`, `perms_to_value` /
  `perms_from_value`; the carrier serializer and `tokenize` / `detokenize` are closures),
  `proposal_from_value` + `rate_refused_commit`, `commit_recipients`, `rejection_hint`, the
  media token maps (`token_map`, `detokenize_places`, `digest`), and the throttles and unions
  (`NeedsTracker` for `updateNeeds`/`broadcastNeeds`, `PeopleBroadcaster` + `people_wire` for
  `sendPeople`, `PresenceTracker` for `sendPresence`, `PollTracker` for `pollLocal`,
  `KeptLocalNotifier` for `noteKeptLocal`), plus `has_clips` / `needs_timeline`, `RenderGate`
  and `render_plan` (`maybeRenderStandIns`'s item/signature decisions; posting the renders is
  the caller's).
- `session_pack.rs` also has `source_hash` and `freeze_source` (`SessionPack.cpp`'s mini-song
  hashes; the project serializer is a closure and `freeze::whyNotTrack` is the caller's
  verdict, asked only for a channel still on its insert).
- `live_remote_plugins.rs` — the pure parts of `engine/LiveRemotePlugins.cpp`: the
  `shared` / `rbusy` wire forms (`shared_to_value` / `shared_from_value` with the wire
  truncations before `clean`, `keys_to_value` / `keys_from_value` capped at 4096
  channel/insert parts), `share_plugin` (the host's errors verbatim; `describeForSharing`
  is a closure), `shared_messages` (listeners get the empty list; a lone guest also gets
  `rbusy`), `filtered_hosted_busy`, `handle_remote_plugins`, `admit_hosted`,
  `add_hosted_renders`, `HostedState` + `hosted_state` / `hosted_state_cached` (the stamp
  cache; `needsTimeline` and the stem `sourceHash` are closures), and the value rules
  (`captured_values` snapping within `SAME_VALUE`, `values_to_push`, `any_hosted`).
  Boundary: the running plugin instances and the host's editor window.

## Tests

`cargo test -p lynx-engine-d` → 182 passing. Cases come from the matching C++ tests where one
exists: `tests/RemoteProjectControlTests.cpp` (`patchSemantics`, `discoveryCleanup`),
`tests/RemoteInstrumentEditsTests.cpp` (`jsonNesting`, `jsonUtf8`, `authentication`),
`tests/RemoteNotesTests.inc` (`remoteNotesRoundtrip`), `tests/Remote190aiTests.inc`
(`remote190ai_values_and_what_arrives_are_bounded`) and `src/NoFl190rhCheck.inc` (the FL Studio
folder precedence and the gone folder that is passed over); the SHA-256/HMAC vectors are RFC 4231 and
the proof vectors are pinned in the C++ test. The remote-control handshake is tested with a fake
TCP client (right token, wrong token, malformed requests), and the package, media and file
modules have direct tests. The Windows branch is checked with
`cargo check -p lynx-engine-d --target x86_64-pc-windows-gnu --all-targets`.

## Skipped as already ported elsewhere

- `CrossClipboard` → `lynx-platform`.
- `StreamPrefetcher` → `lynx-engine-host`.
- The remote-control startup switch and the client → `lynx-app`, `lynx-tools`.
- A partial native project file (`.lynx`) → `lynx-app` (`project_file.rs`, the core of the document).
- The project-document staging controls (`remote_document`, `remote_project_control`, pattern /
  playlist / instrument edits) → `lynx-engine-j`.
- `SampleLibrary` → `lynx-engine-e` and `lynx-formats-d`; the FLAC decoder → `lynx-formats-d`.
- `RenderStream` → `lynx-engine-h`.
- `ProjectDowngrade` and the export pipeline (`export_song`, naming, silence, WAV extras) →
  `lynx-engine-h`; export options and project safety → `lynx-core-f`.

## Remaining work

- `ProjectFile` (the full document): the project document lives in `lynx-app` (a
  dev-dependency here would risk a cycle), so the serializer stays a closure wherever a hash
  or a wire form needs it. `SessionPack`'s `render` / `renderFreeze` / `renderSelection` need
  `ExportJob` and stay with their host.
- The `LiveSessions` manager's wiring (the relay pump, `handleMessage`'s engine calls, the
  journal writes, media transfer): the state machine and the pure decisions it calls are
  ported; the wiring needs the engine and the transport.
- The `LiveLink` HTTP request helper (the system libcurl / WinHTTP transport) and
  `LiveRemotePlugins`' running-instance half (`runningAt`, the hosted editor window).
- `FlStudioExport`'s concrete render side: `flpexport::planRenders`, `makeFreezeSong` /
  `makeInsertRenderSong`, `applyChannelRender` / `applyInsertRender`, the audio renders,
  `exportFlp` and the final file writes. `export_project` and `write`'s decisions are ported in
  `flstudio_export.rs` over `RenderHost` / `ProjectWriter` / `SampleFiles` / `ExportFlp` /
  `PackageWriter`; `optionsFor`'s decisions are there too (`fl_factory_data`, `folder_exists`,
  `sample_seconds`, `LynxOnly`, `PluginRecordCache`). The host lookup, the JUCE format probe and
  the install-dir search stay caller-supplied closures/parameters. `Exporter`/`ExportJob`
  proper also needs `AudioEngine`.
- `FlStudio`'s worker thread and file access, the plugin-cache seal/text format
  (`lynx-formats-d`), JUCE's UTF-16 text detection, and the settings file's read/write: the
  decisions they wrap are in `flstudio.rs` (`Finder`, `read_plugin_database`,
  `parse_fl_plugin_nfo` / `parse_fl_plugin_fst`, `setting_action` / `setting_saved`).
- `GeneratorCatalog`: the core instrument constructors (`natives::instrumentEngines`,
  `vfx::allKinds`, `rack::makeRack`, …) are still not in the Rust core.
- `PreviewPlayer`: the FL resampler kernel (`core/FlResampler`) is not ported, and it needs the
  audio-device graph.
- `MediaPack` FLAC: the workspace has FLAC *decoders* (`lynx-codecs`, `lynx-formats-d`) but no
  encoder, so the `FlacCodec` boundary stays until one exists.
