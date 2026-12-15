# lynx-engine-j porting notes

Remote control, its project-document staging and the control-protocol support from
`src/engine/Remote*` / `Control*`. Every module here is a working port; there are no stubs or
`todo!()`.

## Checked first

- `RemoteAuthentication.h`, `RemoteFileSecurity.h`, `RemoteHistory.h`, `RemoteNotes.h`,
  `RemoteJsonLimits.h`, `RemoteJsonPatch.h` and `SafeWrite.h` are already ported in
  `lynx-engine-d`. Their C++ sources are not ported again.
- `CrossClipboard` is in `lynx-platform`.
- `lynx-app/src/remote_control.rs` already covers the opt-in switch and discovery path of
  `RemoteControl.cpp` / `RemoteControlSettings.cpp`.
- No `Server*` control file exists in `src/engine`.

Because workspace crates are independent, the small protocol primitives this crate's server and
document staging need are vendored unchanged from the same C++ sources: `json.rs`,
`remote_json.rs` (limits + JSON Patch), `remote_auth.rs` (SHA-256/HMAC and the proof transcript)
and `remote_notes.rs`. They are not a second port of different behaviour.

## Ported

- `remote_error.rs` — `src/engine/RemoteError.h`: the error code, message and uncertain flag.
- `remote_control.rs` — `src/engine/RemoteControl.cpp`:
  - the `lynx-control/1` framing limits (1 MiB request/response, 1 KiB handshake);
  - the mutual-authentication handshake (hello → challenge with the server proof → auth with
    the client proof → ready), constant-time proof comparison and nonce format checks;
  - request validation (nesting/UTF-8 gate, exactly `op` + `args`, no token, bounded operation
    name) and the success/failure envelope;
  - the server state machine: boot epoch, project/revision change observation (128-entry ring),
    and dispatch of `status`, `changes`, `api.describe`, `session.inspect`, `device.state`,
    `pattern.notes`, `transport.play/stop`, `tempo.set`, `mixer.set`, `channel.set`,
    `pattern.replace_notes`, `history.undo/redo`, plus the project/revision/epoch/device-hash
    fences for every mutation;
  - `Transport` is the socket boundary, with a real loopback `TcpTransport`/`TcpListener`;
    `ControlHost` is the AudioEngine boundary (song, revision, transaction, playback, undo).
- `project_codec.rs` / `remote_document.rs`'s native codec boundary: the exact `ProjectFile`
  JSON mapping from `src/engine/ProjectFile.cpp` (the core `lynx-app` mapping, plus the fields the
  remote exact-document suite reads). Notes keep their full trailer (release/mod X/mod Y, colour,
  group, chance/velocity range/chance group/play one, MPE curves, repeat, ratchets, condition,
  cycle and cycle mask), `heldNotes`, the automation rows and the pattern's own `uid`. Clips keep
  the C++ `used` ladder, their `uid`, fade curves/tensions, follow-key/key shift, groove,
  envelope index and hidden ghosts. Audio clip envelopes are saved as the renumbered
  `clipEnvelopes` list (`clipenv::usedOrder`), and `nextUid` / `arrangementUids` use the C++
  hex-uid form. The sampler's loop points keep their `-1` "none" and only load when both are
  present and ordered. A save writes `clipNotes190lq`; an older project without it puts its
  audio clip channels on LYNX's earlier note law (`clipNoteLegacy`). The root's `exportMarkers`
  and tracker view settings and the mixer track's `cue` flag are written like the C++.
  Channel MIDI key labels and the synth's C++ member shape (`adsr`, `filter`,
  `stereoTremolo`, `vibratoCents`, `portaTime`, `fm` triple) round-trip. Channel members use the
  C++ names (`samplerSettings`, `synthSettings`). An automation keeps FL's clip LFO: its
  knobs, range, amplitude points and the raw FL point record while it still matches. Its
  saved uid and colour read back unchanged.
- `remote_project_control.rs` — `src/engine/RemoteProjectControl.cpp`: the immutable, bounded
  snapshot ring (at most four / 64 MiB), base64 paging with `nextOffset`, the snapshot-ID +
  document-hash continuation, hash-fenced edits, cancellation before commit, clearing after a
  committed edit and the `uncertain` outcome when the final document cannot be inspected.
- `remote_document.rs` — `src/engine/RemoteProjectDocument.cpp`: the editable-field allowlist
  for every document shape, the hosted-plugin-state policy keyed by stable channel UIDs,
  reference/identity/lock checks, the I/O policy (asset paths, plugin IDs, foreign plugin
  locators, native video resources, output folders, recording paths) and `stage`. `stage`
  applies the patch to a copy, runs every policy, loads the candidate, requires an exact
  round trip and normalizes identities only after all checks. `ProjectDocument` is the native
  `.lynx` codec boundary.
- `remote_pattern_edits.rs` — `src/engine/RemotePatternEdits.h`: name/length validation, the
  0-or-whole-bar length rule (0..999 bars), note-truncation checks, metadata no-op detection,
  creation/cloning with Loop Starter shifting and a fresh published identity.
- `remote_instrument_edits.rs` — `src/engine/RemoteInstrumentEdits.h`: staged channel creation
  (insert or append, explicit or claimed mixer insert) and generator replacement that keeps the
  channel's preferences/identity and remaps every reference through RackOps.
- `remote_playlist_edits.rs` — `src/engine/RemotePlaylistEdits.h`: the add/update/duplicate/
  remove transaction, patch validation, track locks, clip timing/source/audio-range checks and
  fresh server-assigned clip identities.
- `controller_io.rs` — `src/engine/ControllerIo.{h,cpp}` using `controller::Hub` / `Surface` /
  `Claims` / `Library` from `lynx-core-h`: profile loading, device configuration, output
  pairing and hot-plug, the per-tick pump, and the MIDI-thread claim gate feeding an SPSC
  queue. OS MIDI output devices are `MidiOutputBackend`; the MIDI-thread handle is `MidiInput`.
- `remote_pattern_control.rs` / `remote_playlist_control.rs` /
  `remote_instrument_control.rs` / `remote_plugin_control.rs` — the request parsers and
  dispatchers of `RemotePatternControl.cpp`, `RemotePlaylistControl.cpp`,
  `RemoteInstrumentControl.cpp` and `RemotePluginControl.cpp`. Plugin instances are
  `HostedPlugin` / `PluginHost`, native effect parameters are `NativeEffects`, mixer slots are
  `MixerHost`, and the generator catalog is `InstrumentHost` + `CatalogEntry`. The server's
  `ControlHost` routes read-only calls before the revision fence and mutating calls after it,
  as the C++ dispatcher does.

## Tests

`cargo test -p lynx-engine-j` → 71 passing. Cases taken from the matching C++ tests:
`RemoteProjectControlTests.cpp` (`patchSemantics` through JSON Patch; snapshot paging and hash
fencing with a toy native codec; `exactDocuments`, `transactionValidation`, `audioClipNoteLaw190lq`,
`documentFieldsOfNewProjects` (the 0.1.31 fields survive an edit and tracker rows stay read-only),
`documentFieldAllowlist` (editable metadata/musical fields, read-only info fields, unreviewed
members and MIDI key-label validation), `noteCurvesDocuments` and `noteRepeatDocuments` through
`project_codec::NativeProjectDocument`),
`RemoteInstrumentEditsTests.cpp` (`instrumentEdits` and its automation/pattern-event remap,
`jsonNesting`, `jsonUtf8`, `authentication`), `RemotePatternEditsTests.cpp`
(`createAndClone`, `loopStarterReferences`, `metadataAndValidation`),
`RemotePlaylistEditsTests.cpp` (the transaction checks, plus the combined
add/update/duplicate/remove transaction and each action's refusals) and `RemoteNotesTests.inc`
(`remoteNotesRoundtrip`). The handshake/request test is a fake client over a real loopback
socket. `remote_playlist_control`'s `inspect_reports_clip_track_and_source_tables` covers
every clip row property and the bounded track/source tables.
`remote_document`'s `metadata_edit_preserves_current_model_lists` stages a metadata
edit over clip fades, an automation LFO, a modulator route, track lanes, a grid clip and video.
`json`'s `escapes_order_and_malformed_input` covers every escape, member order and
malformed strings/containers.
`remote_json`'s `patch_root_array_and_bounds_edges` covers array inserts, object
members, root replace/test and the patch bounds.
`remote_pattern_control`'s `set_noop_clone_and_parser_rejects` covers the no-op set,
clone staging and the name/length/index parser gates.
`remote_control`'s `status_describe_changes_and_device_state` covers the status and
api.describe capability set, changes page validation and device.state.
`remote_project_control`'s `snapshot_ring_is_bounded_and_continuations_are_fenced`
covers the four-snapshot ring, eviction, hash fencing and page bounds.
`controller_io`'s `midi_claims_take_notes_ccs_and_linked_controllers` covers the
MIDI-thread claim gate, hand-linked CCs and cleared claims.
`remote_instrument_control`'s `replace_catalog_paging_and_fences` covers catalog
paging and the replace path's parsing and commit fences.
`remote_plugin_control`'s `effect_remove_and_parameter_fences` covers effect
removal and the observed-value, playback and cancellation fences.
`remote_playlist_control`'s `inspect_pages_and_edit_rejects_bad_identities`
covers inspect paging and the edit parser's identity/action gates.
`live_host`'s `history_undo_redo_is_bounded` covers the C++ history stack's
undo/redo, redo drop and 128-step bound. Document-allowlist and hosted-state tests are direct policy tests
(`hosted_state_clear_swap_and_reorder` covers the clear/swap/reorder cases of
`hostedStateClearIsRejectedBeforeCommit`), and
`project_codec`'s `exact_document_round_trip_keeps_notes_clips_and_sampler` checks the note /
clip trailers and the sampler's loop points through the native codec; its
`secondary_clip_lists_keep_their_envelopes`, `clip_list_reading_validates_kind_indices`,
`clip_list_reading_clamps_its_trailer`, `current_model_secondary_lists_round_trip` and
`clip_writer_used_ladder` cover the clip grid and track-version envelopes, the saved-index
note rows, every clamped clip trailer field, the modulator, track-lane, grid and video lists,
the writer's used-field ladder, the Playlist track root rows (versions, locks, own clips,
notes), and the arrangement's sections and chords. `groove_pool_reading_clamps_like_the_cpp`
covers `groovePoolFromVar`: the 130 % amount ceiling, dropped zero/repeated ids, the base
enum clamp, the four amount ranges, the length floor and the clamped, stable-sorted points.
`document_io_policy_refuses_new_locations` covers `documentIoPolicy`: new recording output
paths, data folders, asset paths (also from a nested Patcher channel), plugin loader IDs and
foreign plugin locations are refused, while a fresh entity may reuse an existing asset. It
drove the codec's `plugin.foreign` text (`foreignToText`/`foreignFromText` from
`lynx-core-e`), `dataFolder`, mixer `recordTo` and the C++ Patcher node shape
(`channel`-or-`effect`, no `generator` flag).

There is no `lynx-app` dev-dependency: the exact-document tests use this crate's own
`NativeProjectDocument`, so the package tests do not depend on another crate's codec being
complete.

## Boundaries

- Sockets: `Transport`; the loopback TCP implementation is provided.
- Live engine: `ControlHost` and `ProjectEngine`.
- Native project document: `ProjectDocument`.
- The message thread is the host's responsibility; dispatch is synchronous here.

## Remaining work

- The concrete AudioEngine/PluginHost/GeneratorCatalog implementations behind the control
  traits, and the application's socket listener wiring.
