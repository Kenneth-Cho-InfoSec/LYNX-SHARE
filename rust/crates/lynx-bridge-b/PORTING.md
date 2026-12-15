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
  markers (int, int64, bool, double, string, array, binary, undefined), plus `var`'s conversions
  (`to_int` / `to_int64` / `to_double` / `to_bool` / `to_string` with JUCE's `atoi` / `atoll` /
  `readDoubleValue` string parses, `serialiseDouble`, and the `MemoryBlock` base64). `Tree` keeps properties in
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
  reply, the child's own `error`), the timeouts (open 30000, state 10000, block 500 / 30000
  non-realtime), the executable choice and missing-bridge rule, and `open_reply_error` (what a
  valid/invalid `open` reply makes of the error), `should_watch_child` (`info.isValid() && (fresh || pid == 0)`) and
  `death_alone` (`sessions.size() == 1` for `SandboxProcess::markDead`). The session/process objects stay
  in `lynx-bridge::parent`, which takes the name as a parameter.
- `sandbox_log.rs` - `SandboxShared.h`'s diagnostics: `processTag` (one random tag per process) and
  `trace` (one line per call in `$LYNX_SANDBOX_LOG.<tag>` with the millisecond counter; off when the
  variable is unset or empty).
- `worker.rs` - the worker process lifecycle: JUCE's `initialiseFromCommandLine` parse of
  `--<id>:<pipe>` (the trimmed line must start with the prefix; the pipe runs to the first space),
  `runPluginSandboxWorker`'s entry decision (`worker_entry`: not a worker, malformed, or connect),
  the coordinator's launch names (`coordinator_pipe_name`, `worker_launch_argument`), the receive /
  decode /
  dispatch / send loop over a `WorkerChannel` and `MessageCodec`, and its ends (connection lost,
  `crash`, `quit`). `()` is the codec for `wire::Tree`, so the loop runs on the C++-compatible messages.
- `pipe.rs` (Unix and Windows) - the JUCE child-process pipe: the 8-byte frame the JUCE
  `ChildProcess*Connection` classes use (magic `0x712baf04` and the size, little-endian - JUCE
  overrides `InterprocessConnection`'s default magic for these) over a real OS transport - a `pipe(2)` pair on Unix
  (non-blocking, waited on with `poll`) and a named pipe on Windows (`CreateNamedPipeW` / `CreateFileW`,
  `PeekNamedPipe` for readability, documented unsafe). The framing, timeout, partial reads, bad /
  oversized headers and EOF are portable and the same tests run on both; it implements
  `worker::WorkerChannel`, so `run_worker` runs the child's message loop on it. The JUCE special
  messages ride the same pipe (`__ipc_st` start, `__ipc_k_` kill, `__ipc_p_` ping, filtered by
  `receive_worker` / `receive_coordinator`; the ping timeout defaults to 8000 ms when the caller
  passes none, and `PingCountdown` is JUCE's decrement-first per-second countdown to a timeout).
  Each FIFO end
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

### Fifth batch

- `bitness.rs` - the cache stamp is read the JUCE way (`String::getLargeIntValue` in
  `BitsCache::loadLocked`: leading whitespace and sign skipped, digits taken until the first
  non-digit, saturating at the i64 ends where JUCE overflows), and the refresh slot:
  `try_begin_refresh` / `end_refresh` / `is_refreshing` (the C++'s one-at-a-time `refreshing`
  exchange in `refreshPluginBitness`, which the synchronous `refresh_with` now takes) and
  `wait_for_bitness` (`waitForPluginBitness`: poll every 5 ms, timeout clamped at 0).
- `lifecycle.rs` - `SandboxMode::for_enabled` (`setPluginSandboxEnabled`: on is per-plugin, off
  is in-process).
- `supervise.rs` - a death's name/group copy (`SandboxSession::setPluginName`'s `copyToUTF8` into
  `nameCopy[128]` / `groupCopy[64]`, then `recordDeath`): whole characters only, so a multi-byte
  character the fixed buffer cannot hold whole is dropped, never split.
- `wire.rs` - decoding merges a repeated property name the `NamedValueSet` way (the later value,
  at the first name's place), so a decoded tree re-encodes without repeats.
- `worker.rs` - `slot_channels` (`SandboxSlot::open`: `jmin(maxChannels, jmax(2, ins, outs))`).

### Sixth batch

- `wire.rs` - the rest of JUCE 8.0.4's `var` stream: an int64 keeps its own type (`Value::Int64`),
  so a small int64 written by the C++ (marker 6) reads back and re-encodes as an int64 instead of
  turning into an int; `From<i64>` picks the type by range as the C++ var does. Every marker also
  leaves the stream at the declared payload end (`var::readFromStream`'s `setPosition (end)`), so a
  bool or undefined var with extra payload bytes no longer shifts the properties after it.
- `host.rs` tests - the `SandboxSlot` / `SandboxWindow` decisions: an invalid base64 state is
  ignored on open; a second `showEditor` reuses the one window, moves its owner and re-applies the
  scaling flags; `hideEditor` twice hides once; a failed open makes no window.
- `bitness.rs` tests - `isPlugin32Bit` needs a VST/VST3 module and the bridge; `moduleStamp` is 0
  for a relative or missing path and the file's mtime otherwise; `BitsCache` reads its file once;
  a refresh reports a changed answer and the cache then answers without a probe.
- `supervise.rs` tests - the child watch reports once; an empty or exactly fitting death name fills
  its slot; a negative teardown wait clamps to none and two teardowns are both counted before they
  finish.
- `pipe.rs` tests - an empty message is framed but skipped on receipt; a half header waits, and a
  bad frame after a good one is refused only once the good one is delivered; a NUL in a pipe name is
  refused with the separators.
- `shm.rs` tests - a POSIX doorbell counts two signals as two waits; a timed-out wait does not eat a
  later signal; a child end's `unlink_name` is a no-op, so the parent's name still opens.
- `wire.rs` tests - compressed ints at every width round trip; empty and nested vars; an array's
  declared payload end skips padding; an unknown marker and a negative var length are refused.
- `lifecycle.rs` tests - the mode text is exact after trimming; UNC, drive-relative and root paths;
  a vendorless plugin at a drive root groups under `vendor:folder:/`.
- `worker.rs` tests - several replies to one message keep their order; the command line matches the
  exact id token (a longer id is not a prefix match, first match wins); the slot channel count
  saturates at both `i32` ends.
- `session.rs` tests - a session name formats every `i32` exactly (sign included); only pid 0 counts
  as an unknown pid for the child watch (a negative pid does not).
- `sandbox_log.rs` tests - an earlier log's text is kept (append, not truncate), the process tag is
  one for every thread, and the environment is read on each `trace` call (a new path is a new file).
- `tests/sandbox_roundtrip.rs` - one more whole-loop block: bad MIDI sizes are dropped, timed changes
  outside the block are dropped (the in-range one reaches the proxy's parameter), and a channel past
  the child slot's width keeps the parent's data, as the C++ copies back every sent channel.
- `tests/sandbox_roundtrip.rs` - the state handoff: `setState` sends the base64 state with a 10 s
  timeout, a timed-out or stateless `getState` reply keeps the last state, and a valid one replaces it.
- `tests/sandbox_roundtrip.rs` - the editor show / hide round trip through the fake host: the message
  carries owner / DPI / scale flags, the widget applies them, hide keeps the window, the close button
  only hides, and the plugin going destroys it.

### Seventh batch

- `pipe.rs` - the frame magic is the one JUCE's `ChildProcessCoordinator` / `ChildProcessWorker`
  connections actually use (`0x712baf04`, not `InterprocessConnection`'s default), and the JUCE
  special messages on the same pipe: the start/kill/ping payloads, the 8000 ms default ping timeout
  (`effective_ping_timeout_ms`), `PingCountdown` (one tick per second, decrement first, timeout
  when it runs out), and the filtered receivers (`receive_worker` drops ping/start/kill,
  `receive_coordinator` drops only ping - the coordinator answers every other message, kill
  included, as data).
- `worker.rs` - the command line is JUCE's parse, not a token search (the program name is not part
  of the string the coordinator passes; a tab does not end the pipe name), `worker_entry` is
  `runPluginSandboxWorker`'s decision before connecting, and the launch side (`coordinator_pipe_name`'s
  `"p"` + hex, `worker_launch_argument`) round-trips through it.
- `session.rs` - `createSandboxedPlugin`'s timeouts, executable choice, missing-bridge rule and
  open-reply error reading.
- `host.rs` - `SandboxSlot`'s empty-open-error fallback ("the plugin failed to open"), no window
  for `showEditor` on a plugin with no editor, and `SandboxWindow`'s events on the widget plugin
  (close button = hide only, keys forwarded as the `key` message when unused, Esc hides, the held
  key's autorepeat dropped until it is released).
- `supervise.rs` - a default `Death` / death slot is alone, as in the C++ (`alone = true`).
- `wire.rs` - `var`'s conversions for every type, with JUCE's string parses (`atoi`, `atoll`,
  `readDoubleValue`'s normalized buffer), `serialiseDouble` and the `MemoryBlock` base64 - checked
  against JUCE 8.0.4's own `serialiseDouble` test table.

All `src` modules with logic now have direct tests (`lib.rs` is only the module list and docs).

## Tests

`cargo test -p lynx-bridge-b` -> 154 passing:

- unit tests (134) in `src`:
  - shm: the POSIX layout against the C++ struct (offset 64, 555184 mapped on x86_64 Linux), create /
    drop unlinks, two views share the block and the doorbells, a wait times out, unlink is the parent's
    and happens once, a crashed owner's leftover name is replaced, a counting doorbell, a timeout that
    keeps a later signal, and a child end that leaves the name;
  - wire: a hand-written JUCE byte stream, property order, nested children, every var type, int vs int64
    (the int64 type and its marker kept), a marker-only var with extra payload bytes still leaving
    the next property readable, compressed ints at every width, empty / nested vars, an array's
    declared end, an unknown marker, a negative var length, malformed streams, the depth limit, a
    repeated property name, and `var`'s conversions for every type (the string parses, JUCE's own
    `serialiseDouble` table, the memory-block base64);
  - bitness: PE headers on disk, VST3 bundle preference, the `plugin-bits.txt` round trip, cache
    hit / stale / refresh rules, the JUCE stamp parse, one refresh at a time and its bounded wait,
    the module-format-and-bridge rule of `isPlugin32Bit`, the mtime stamp, the once-only file load
    and a refresh's changed-answer flag, the save's dirty rule and path order, a repeated path's
    last line (later tabs kept in it), a refresh probing each path once across formats, and a
    short module header read as far as it goes;
  - supervise: a child exit callback, a missing process, stop without a callback, an invalid pid, the
    death ring's last 16 in order and alerts off, a death name copied by whole characters, a teardown
    off the calling thread with its wait, one callback per watch, an empty / exact-fit name, a
    clamped wait counting two teardowns, a second stop and the drop after it, a watch stopped after
    its child ended, an idle teardown wait returning at once, and a default death being alone;
  - lifecycle: mode text, group keys, bridge group, the bridge executable (`LYNX_BRIDGE32` or the
    sibling), both path separators, the separate list, the process registry, exact mode text, UNC /
    drive-relative / root paths, and a root-file vendor folder;
  - session: the `LYNX-sandbox-<pid>-<n>` name (counter from 1, unique under concurrency), the
    `createSandboxedPlugin` error strings, the watch-child truth table, `death_alone`, the whole-int
    name format, a negative pid not counting as unknown, the open/block timeouts, the executable
    choice, and the open-reply error table;
  - worker: dispatch and replies until the pipe closes, crash / quit, an undecodable message, a failed
    send, the slot channel count, the worker command line, several ordered replies, JUCE's
    command-line parse and the worker-entry decision, the coordinator launch name round trip, and
    the channel count at the `i32` ends;
  - host: the message/tree conversion, the widget host's open / show / hide over a fake window, and the
    second show (one window, new owner, new scaling) with an invalid state ignored, plus a failed open
    making no window, an empty open error becoming "the plugin failed to open", no window for an
    editorless plugin, the window's close button and unused-key forwarding (Esc hides, autorepeat
    dropped), the conversion refusing every var the protocol never sends, and the whole plugin
    worker over a real pipe: `setState` then `getState`, a closed slot answering without a state, junk
    dropped while the loop goes on, and a `crash` ending it as a crash;
  - pipe: a message across the pipe, messages framed apart, the JUCE header bytes, a partial message
    waiting for the rest, a closed peer, a bad header, an oversized length, a send to a closed peer,
    an empty message skipped, a half header then a bad frame, a NUL in a pipe name, an empty frame
    alone consumed while the decoder waits, a payload delivered verbatim (magic / NUL bytes inside it
    are not scanned), the `MAX_MESSAGE` boundary with the magic checked before the size, and a
    blocking receive waiting for a late message, the JUCE special messages (ping/start/kill
    filtered per side, the ping timeout default and countdown);
  - sandbox_log: the process tag is stable and in range, one appended line per message in the tagged
    file, the millisecond counter does not go back and advances with time, an empty message still gets
    its line, a log in a missing directory fails quietly, an earlier log's text is kept, the tag is the
    same on every thread, the environment is read on each call, and `trace` is off until
    `LYNX_SANDBOX_LOG` names a file;
- `tests/message_thread.rs` (4): the worker loop on a real pipe in a thread - replies to C++-framed
  trees, several messages framed apart, the parent closing the pipe (`ConnectionLost`), a `quit`
  (`Shutdown`), a `crash` (`Crash`), and an undecodable message dropped while the loop keeps going.
- `tests/named_pipe_worker.rs` (2): a whole plugin life over the named FIFOs - open, set / get state,
  show / hide editor, then the parent's close ending the child; and `crash`.
- `tests/plugin_host_fakes.rs` (7): the format manager and scan XML, `prepare_plugin`'s
  stereo-and-no-side-input rules, state capture, the adapter's open / capture / set-state /
  show / hide editor, a failed open's error, and the editor widget owning or floating its window.
- `tests/sandbox_roundtrip.rs` (7): the parent proxy and the child audio thread together - a block
  marshalled both ways through `SharedBlock` (audio, MIDI, parameters, timed changes, transport,
  mode / reset, latency, parameter output), a missed block clearing the buffers, bad MIDI and
  out-of-range timed changes filtered, the state handoff keeping the last state, the editor show /
  hide round trip through the fake host, the stand-in editor's state machine, and the proxy's
  layout / parameter surface.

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
