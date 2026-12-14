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
  present and ordered.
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

`cargo test -p lynx-engine-j` → 38 passing. Cases taken from the matching C++ tests:
`RemoteProjectControlTests.cpp` (`patchSemantics` through JSON Patch; snapshot paging and hash
fencing with a toy native codec; `exactDocuments` and `transactionValidation` through
`project_codec::NativeProjectDocument`), `RemoteInstrumentEditsTests.cpp` (`instrumentEdits`,
`jsonNesting`, `jsonUtf8`, `authentication`), `RemotePatternEditsTests.cpp`
(`createAndClone`, `loopStarterReferences`, `metadataAndValidation`),
`RemotePlaylistEditsTests.cpp` (the transaction checks) and `RemoteNotesTests.inc`
(`remoteNotesRoundtrip`). The handshake/request test is a fake client over a real loopback
socket. Document-allowlist and hosted-state tests are direct policy tests, and
`project_codec`'s `exact_document_round_trip_keeps_notes_clips_and_sampler` checks the note /
clip trailers and the sampler's loop points through the native codec.

There is no `lynx-app` dev-dependency: the exact-document tests use this crate's own
`NativeProjectDocument`, so the package tests do not depend on another crate's codec being
complete.

## Boundaries

- Sockets: `Transport`; the loopback TCP implementation is provided.
- Live engine: `ControlHost` and `ProjectEngine`.
- Native project document: `ProjectDocument`.
- The message thread is the host's responsibility; dispatch is synchronous here.

## Remaining work

- Clip-envelope mapping in the secondary clip lists (the clip grid's writer and the playlist
  track versions), and the clip kind/index validation the C++ does while reading a clip list.
- The concrete AudioEngine/PluginHost/GeneratorCatalog implementations behind the control
  traits, and the application's socket listener wiring.
