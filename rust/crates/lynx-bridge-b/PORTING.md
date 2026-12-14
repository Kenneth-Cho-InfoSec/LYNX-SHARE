# lynx-bridge-b porting notes

The deeper half of the 32-bit bridge and the plugin sandbox, on top of `lynx-bridge`: the real OS
channel, process supervision and the worker lifecycle. Sources: `src/engine/SandboxShared.h` (the
`SandboxChannel`), `src/engine/PluginSandbox.cpp` (process groups, deaths, teardowns), `src/engine/SandboxWorker.cpp`
(the worker lifecycle), and JUCE 8.0.4's `ValueTree` / `var` stream.

## Checked first, not repeated

- `lynx-bridge` already has the portable protocol: the message tree and its binary form, the
  `SharedBlock` / `Transport` / `ParamQueue` layout, the `Doorbells` trait with `FakeDoorbells`, the
  child's `Worker` dispatch, and the parent's `SandboxProcess` / `SandboxSession` (sequence matching,
  timeouts, death propagation). Nothing of that is copied here.
- `lynx-platform` has the bridge command line / state machine and the x87 control word
  (`Bridge32Main.cpp`'s portable parts); `lynx-platform-b` has `HelperDock`.
- `tests/Bridge176aTests.inc` is covered by `lynx-platform`'s `pearch` / `plugin_catalog` tests;
  `tests/HelperDock190urTests.inc` by `lynx-platform-b`'s `helper_dock` and `lynx-bridge`'s re-export.
  This crate does not depend on `lynx-platform-b`, so it does not repeat the helper-dock policy; the
  worker lifecycle it owns is the child process's message loop.

## Ported

- `shm.rs` - `SandboxChannel` (`engine/SandboxShared.h`): the shared block plus the two doorbells.
  - Linux / BSD: `shm_open` + `ftruncate` + `mmap` of `sem_t request, response` followed by the block,
    `sem_init(pshared = 1)`; the parent unlinks the name once the child has mapped it.
  - macOS: the same shared memory, but the doorbells are named FIFOs in the temp folder opened
    `O_RDWR | O_NONBLOCK`, one byte per ring, waited on with `poll`.
  - Windows: `CreateFileMappingW` / `MapViewOfFile` and two auto-reset events, as the JUCE branch.
  - `create` / `open` (with the block's magic check), `unlink_name`, `signal_request` /
    `signal_response`, `wait_request` / `wait_response` with a timeout, and cleanup on `Drop`.
  - `SharedBlock` is a trait here (plain data + magic) so the crate is usable without `lynx-bridge`;
    `lynx_bridge::shared::SharedBlock` implements it. The layout helpers (`block_offset`,
    `layout_len`) reproduce the C++ `struct Posix` exactly: the block at
    `round_up(2 * sizeof(sem_t), alignof(Block))` - 64 bytes on x86_64 Linux, 64 + 555120 mapped.
  - Documented deviation: the C++ waits with `sem_clockwait(CLOCK_MONOTONIC)`; `sem_clockwait`
    is not in the `libc` this crate builds against, so the wait uses `sem_timedwait` with an absolute
    `CLOCK_REALTIME` deadline (same timeout, immune to a wall-clock jump only on the C++ side).
- `wire.rs` - byte compatibility with JUCE's `ValueTree` stream (`SharedObject::writeToStream`,
  `var::writeToStream`): NUL-terminated type and property names, `writeCompressedInt`, and the var
  markers (int, int64, bool, double, string, array, binary, undefined). `Tree` keeps properties in
  insertion order like JUCE's `NamedValueSet`, so a C++ stream re-encodes to the same bytes. Decoding is
  bounds-checked (truncated data, lying lengths, trailing bytes and nesting past JUCE's 256 are refused).
- `supervise.rs` -
  - `watch_child`: the moment the child ends, via a pidfd polled with `poll` on Linux (a polling
    fallback for old kernels), a kqueue `EVFILT_PROC` on macOS, and a wait on the process handle on
    Windows; `stop` wakes and joins it (`SandboxProcess::watchChild` / `stopWatching`).
  - the death ring: `record_death` / `death_count` / `deaths` / `set_alerts`, a fixed 16-slot
    lock-free ring written from any thread (`recordDeath`, `pluginSandboxDeaths`).
  - teardowns: `retire` / `finish_teardowns` / `teardowns_running`, ending a session on its own thread
    and waiting briefly at exit (`retireSession`, `finishSandboxTeardowns`, issue #159).
- `lifecycle.rs` - `SandboxMode` and `sandbox.txt` text, `sandboxGroupFor` (vendor / folder / plugin
  type / all keys), the `"32|"` bridge key, `separate-process.txt` parsing and toggling,
  `bridge32Supported`, `bridge32Executable` (`LYNX_BRIDGE32`, else the sibling `LYNX-bridge32.exe`), and
  `GroupRegistry` (the C++ `groups()` weak map: join a live process, replace a dead one, prune ended
  ones, count alive).
- `session.rs` - `PluginSandbox.cpp`'s `SandboxSession` naming and `createSandboxedPlugin`'s decisions:
  the `"LYNX-sandbox-<pid>-<n>"` base name from the process-wide counter (first name `-1`, never reused;
  `SessionNameFactory` is the injectable counter, `next_session_name` the process-wide one), the exact
  failure strings (missing 32-bit bridge, child would not start, shared memory unavailable, no `open`
  reply, the child's own `error`), `should_watch_child` (`info.isValid() && (fresh || pid == 0)`) and
  `death_alone` (`sessions.size() == 1` for `SandboxProcess::markDead`). The session/process objects stay
  in `lynx-bridge::parent`, which takes the name as a parameter.
- `sandbox_log.rs` - `SandboxShared.h`'s diagnostics: `processTag` (one random tag per process) and
  `trace` (one line per call in `$LYNX_SANDBOX_LOG.<tag>` with the millisecond counter; off when the
  variable is unset or empty).
- `worker.rs` - the worker process lifecycle: `--<id>:<pipe>` parsing, the receive / decode /
  dispatch / send loop over a `WorkerChannel` and `MessageCodec`, and its ends (connection lost,
  `crash`, `quit`). `()` is the codec for `wire::Tree`, so the loop runs on the C++-compatible messages.
- `pipe.rs` (Unix and Windows) - the JUCE child-process pipe: `InterprocessConnection`'s 8-byte frame
  (magic `0xf2b49e2c` and the size, little-endian) over a real OS transport - a `pipe(2)` pair on Unix
  (non-blocking, waited on with `poll`) and a named pipe on Windows (`CreateNamedPipeW` / `CreateFileW`,
  `PeekNamedPipe` for readability, documented unsafe). The framing, timeout, partial reads, bad /
  oversized headers and EOF are portable and the same tests run on both; it implements
  `worker::WorkerChannel`, so `run_worker` runs the child's message loop on it. Each FIFO end
  opens in one direction (`O_RDONLY` / `O_WRONLY`; the write end when the child reads), so a peer's
  close reads as EOF instead of being hidden by an `O_RDWR` end.

### Second batch

The next batch's items were checked against `lynx-bridge` again and most are already there (it grew
while this crate was written), so they are skipped, not re-ported:

- the JUCE pipe framing and message thread: `process.rs` has the real child process but with its own
  `u32` length framing over stdio, not JUCE's `InterprocessConnection` header - `pipe.rs` here is the
  JUCE-compatible transport (the Windows named-pipe branch included), and the message-thread lifecycle
  is the `run_worker` loop over it;
- the sandbox host / proxy state machines: `remote.rs` (`RemotePlugin`, `RemoteParameter`,
  `RemoteEditorState`), `plugin.rs` (description XML), `audio.rs` (the child's audio-thread
  `process_block`), all with their own tests;
- platform child launch: `process.rs` (`StdioProcess`); `SetErrorMode` / `TerminateProcess`:
  `entry.rs`; the macOS `NSApp` activation policy: `helper_dock.rs`.

### Third batch

- `plugin_host.rs` (formats, the `AudioPluginInstance` boundary, `prepare_plugin`, state capture and the
  `PluginHostAdapter` child host) and `editor.rs` (the editor widget behind `EditorHost`) are already in
  `lynx-bridge`, so they are skipped too. `tests/plugin_host_fakes.rs` adds the cross-module tests the
  batch asked for: a fake format / instance / editor drive the format manager, the scan XML round trip,
  `prepare_plugin`'s stereo-and-no-side-input rules, base64 state capture, the adapter's `open` /
  `capture_state` / `set_state` / `show_editor` / `hide_editor`, a failed open's error, and the editor
  widget owning or floating its window with a fake host.

### Fourth batch

- `bitness.rs` - 32-bit module detection and `plugin-bits.txt` cache (`PluginSandbox.cpp`:
  `fileArch`, `moduleArch`, `BitsCache`, `hasModuleFile`, `moduleStamp`, `isModule32Bit`,
  `knownPlugin32Bit`, `isPlugin32Bit`, `refreshPluginBitness`). Builds on `lynx_platform::pearch`
  (`from_header`, `vst3_folder`, `HEADER_BYTES`), preferring 64-bit modules in multi-arch VST3 bundles
  and caching `(stamp_ms, is_32bit)` in `plugin-bits.txt`.

## Tests

`cargo test -p lynx-bridge-b` -> 79 passing:

- unit tests (62) in `src`:
  - shm: the POSIX layout against the C++ struct (offset 64, 555184 mapped on x86_64 Linux), create /
    drop unlinks, two views share the block and the doorbells, a wait times out, unlink is the parent's
    and happens once, a crashed owner's leftover name is replaced;
  - wire: a hand-written JUCE byte stream, property order, nested children, every var type, int vs int64,
    malformed streams, the depth limit;
  - supervise: a child exit callback, a missing process, stop without a callback, an invalid pid, the
    death ring's last 16 in order and alerts off, a teardown off the calling thread with its wait;
  - lifecycle: mode text, group keys, bridge group, the bridge executable (`LYNX_BRIDGE32` or the
    sibling), both path separators, the separate list, the process registry;
  - session: the `LYNX-sandbox-<pid>-<n>` name (counter from 1, unique under concurrency), the
    `createSandboxedPlugin` error strings, the watch-child truth table, `death_alone`;
  - worker: dispatch and replies until the pipe closes, crash / quit, an undecodable message, a failed
    send, the worker command line;
  - pipe: a message across the pipe, messages framed apart, the JUCE header bytes, a partial message
    waiting for the rest, a closed peer, a bad header, an oversized length, a send to a closed peer;
  - sandbox_log: the process tag is stable and in range, one appended line per message in the tagged
    file, the millisecond counter does not go back.
- `tests/message_thread.rs` (4): the worker loop on a real pipe in a thread - replies to C++-framed
  trees, several messages framed apart, the parent closing the pipe (`ConnectionLost`), a `quit`
  (`Shutdown`), a `crash` (`Crash`), and an undecodable message dropped while the loop keeps going.
- `tests/named_pipe_worker.rs` (2): a whole plugin life over the named FIFOs - open, set / get state,
  show / hide editor, then the parent's close ending the child; and `crash`.
- `tests/plugin_host_fakes.rs` (7): the format manager and scan XML, `prepare_plugin`'s
  stereo-and-no-side-input rules, state capture, the adapter's open / capture / set-state /
  show / hide editor, a failed open's error, and the editor widget owning or floating its window.
- `tests/sandbox_roundtrip.rs` (4): the parent proxy and the child audio thread together - a block
  marshalled both ways through `SharedBlock` (audio, MIDI, parameters, timed changes, transport,
  mode / reset, latency, parameter output), a missed block clearing the buffers, the stand-in editor's
  state machine, and the proxy's layout / parameter surface.

The channel tests use the real POSIX objects (two mappings of one `/dev/shm` object); the Windows and
macOS branches are cfg-gated and compile only there. The pipe tests use real `pipe(2)` descriptors.

## Remaining (OS / JUCE / plugin glue)

- The JUCE child-process pipe itself (`ChildProcessCoordinator` / `ChildProcessWorker`) and the message
  thread; this crate's `WorkerChannel` is the boundary, and `pipe.rs` is the Unix transport. The Windows
  named-pipe branch is not in this crate (JUCE's Windows pipe); `lynx-bridge::process` covers the child
  process with stdio on every platform.
- The plugin host behind `sandboxhost` (plugin formats, `preparePlugin`, state capture), the editor
  window (`SandboxWindow`, owner / DPI scaling), and the audio thread's `processBlock` with JUCE
  buffers - they need JUCE and the plugin formats. `lynx-bridge::audio` has the portable processing and
  `remote` the proxy.
- The `RemotePlugin` / `RemoteParameter` / `RemoteEditor` proxy on the parent side: ported in
  `lynx-bridge::remote`; the JUCE `AudioPluginInstance` adapter remains.
- The platform-specific child launch, `SetErrorMode` / `TerminateProcess`, and the macOS `NSApp`
  activation policy calls: `lynx-bridge::process`, `entry` and `helper_dock`.
- The Windows and macOS channel branches are ported from the C++ but only the Linux/BSD one is
  exercised by the tests here.
