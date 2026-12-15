# lynx-bridge porting notes

The 32-bit plugin bridge and the plugin sandbox's worker IPC: `src/bridge/Bridge32Main.cpp`,
`src/engine/SandboxWorker.cpp`, `src/engine/SandboxShared.h`, the portable parts of
`src/engine/PluginSandbox.cpp`, `src/platform/HelperDock` and the bridge's application entry.

## Ported

- `message.rs` — the sandbox's messages (`juce::ValueTree`): a type name, named properties and child
  trees, with the four value types the protocol uses (bool, int, double, string). **The stream is
  JUCE's own**: NUL-terminated strings, `writeCompressedInt`, and the `var` markers (int 1, bool 2/3,
  double 4, string 5, int64 6), read back with the same bounds checks and the 256-level nesting limit
  (`juce_ValueTree.cpp`, `juce_Variant.cpp`, `juce_OutputStream.cpp`). A Rust bridge and a C++ LYNX
  can therefore exchange messages; property order is canonical (sorted) where JUCE keeps insertion
  order, which its reader does not care about.
- `shared.rs` — `engine/SandboxShared.h`: `SharedBlock`, `Midi`, `Param`, `Transport` (flag bits and
  `write_transport` / `read_transport`), the multi-producer `ParamQueue`, and the diagnostics
  (`processTag` / `trace`: `LYNX_SANDBOX_LOG` appends `<ms> <what>` lines to `<path>.<tag>`, wired into
  the parent's and child's steps). The layout matches the
  C++: `transport` at 40, `Transport` 64 bytes, `midi` at 104, `Midi` / `Param` 8 bytes, the whole
  block 555120 bytes (also on 32-bit x86).
- `channel.rs` — the doorbell trait (`request` parent -> child, `response` child -> parent) and an
  in-memory implementation for tests.
- `os_channel.rs` (`cfg(unix | windows)`) — the real `SandboxChannel`:
  - Linux / BSD: `/dev/shm` object + two process-shared semaphores (`shm_open`, `mmap`, `sem_init`,
    `sem_post`, `sem_timedwait`), zeroing the 555 KB block in place;
  - macOS: the same shared memory with named-FIFO doorbells (`mkfifo`, non-blocking `O_RDWR`,
    `poll` / `read` / `write`);
  - Windows: a named file mapping and two auto-reset events (`CreateFileMappingW`,
    `MapViewOfFile`, `CreateEventW`, `SetEvent`, `WaitForSingleObject`).
  Every `unsafe` OS call is documented at its site. Only the Linux branch is built and tested on this
  host.
- `child.rs` — `engine/SandboxWorker.cpp`'s message loop: `SandboxHost` (the `sandboxhost` hooks),
  `Worker` with the `open` / `close` / `getState` / `setState` / `hang` / `showEditor` / `hideEditor` /
  `crash` dispatch, the `opened` reply (channels, MIDI, editor, tail, latency, pid, state, the `params`
  child tree), replies carrying the request's `seq`, an unopened slot still answering `getState` /
  `setState`, `Control::Crash` / `::Quit`, and the 16..4096 block-size clamp.
- `audio.rs` — `SandboxSlot::run` / `process`: `SandboxPlugin` (the plugin adapter), non-owning
  `AudioBuffer` views, and `process_block` (mode / reset, parameter changes, MIDI in, timed parameters,
  per-channel audio with channels beyond the parent's zeroed, the plugin, MIDI / parameter output back,
  latency). `run_audio_loop` is the audio thread's wait / process / answer loop with the x87 call.
- `parent.rs` — the portable parent side of `engine/PluginSandbox.cpp`: `SandboxProcess` (pipe,
  sequence-matched ask / reply, one request at a time, timeout marks dead, connection loss wakes a
  waiting request, death to every session, `watch_exit` and `read_messages` for the started process),
  `SandboxSession` (slot, doorbells, block handshake, `close` on drop, `set_plugin_name` and the
  death record on `mark_dead` / `mark_dead_reported`), `create_sandboxed_plugin` (the group join, the
  32-bit bridge checks and the `open` ask, with the C++ error strings; the launcher and the session's
  shared memory are the injected OS boundaries), and the session naming (`LYNX-sandbox-<pid>-<n>`).
  `ProcessLauncher`, `LaunchSpec`, `Launched`, `ExitWatch` and `MessageLink` are the OS boundary.
- `process.rs` — the real `ProcessLauncher` / `ExitWatch` over `std::process::Child`: length-prefixed
  frames on stdin / stdout, a reader thread decoding the child's messages, `try_wait` / `wait` / `kill`
  (the pid watch). The child is started as `--<worker-id>:stdio`.
- `remote.rs` + `base64.rs` — the parent proxy: `RemoteParameter` (value, default, steps, discrete, id,
  text), `RemotePlugin` (the opened reply, state ask / keep, set state, pending mode / reset, and
  `process_block` marshalling both ways), `buses_for` / `ChannelSet` / `BusesProperties`, and the
  stand-in editor's show / hide state (`RemoteEditorState`, `EditorCommand`, the editor messages),
  its `dialogOpen` predicate and destructor hide, and its `resized` geometry (`remote_editor_layout`:
  380x96, the 220x28 button centred in the bottom strip of the 8-inset bounds).
  Base64 is JUCE's `MemoryBlock` encoding. A proxy built with `with_session` owns its `SandboxSession`,
  which grounds the C++ queries on an instance (`is_dead`, `hang_for_test` / `crash_for_test`,
  `set_editor_scaling`, `is_bridged32`, `process_id`, and the free `sandbox_group_of` /
  `is_sandboxed_plugin[_dead]` / `sandboxed_plugin_process_id` / `set_sandboxed_editor_scaling` /
  `hang|crash_sandboxed_plugin_for_test` helpers, with `None` for a plugin that is no proxy).
- `plugin_host.rs` — the child host's format manager and `createRightInstance` (`engine/PluginHost.cpp`,
  used by `sandboxhost::open`): a shell handing out another plugin than the one asked for is created
  again (VST3 only, three retries, the wrong instances kept alive until the right one exists, the
  `plugin_mismatch` trace lines via `create_right_instance_traced`); a non-VST3 mismatch is returned
  as it came up, and a still-wrong VST3 fails with the C++ error string. An instance reports its name
  through `AudioPluginInstance::instance_name` (`None` keeps the plain accept behaviour).
- `xml.rs` + `plugin.rs` — `juce::XmlElement` / `parseXML` for the plugin XML (tags, attributes,
  entities, declaration, comments, CDATA, depth limit) and `PluginDescription` with JUCE's exact
  attribute names (`createXml` / `loadFromXml`), plus the scan's `<PLUGINS>` result file.
- `entry.rs` — the application entry's portable and OS parts: `apply_float_mode` (the x87 control word,
  inline asm on 32-bit x86 only), `suppress_error_boxes` (`SetErrorMode`, Windows), `terminate_process`
  (`TerminateProcess`, Windows; a normal exit elsewhere), and `execute`, which drives the state machine
  against `BridgeServices` (the scan and the sandbox worker) and returns the exit code.
- `sandbox.rs` — `PluginSandbox.cpp` pure-logic policy & state: `SandboxMode` (`sandbox.txt`),
  `sandbox_group_for` (`perPlugin`, `perVendor` with folder fallback, `perPluginType`, `allTogether`),
  `separate-process.txt` (`parse_separate_list`, `format_separate_list`, `plugin_always_separate`,
  `set_plugin_always_separate`), `BitsCache` (`plugin-bits.txt`), the 16-slot `DeathLog` /
  `SandboxDeath` (`plugin_sandbox_death_count`, `plugin_sandbox_deaths`, `set_plugin_sandbox_alerts`),
  and the death-prompt decisions over those records (`can_always_run_separately`,
  `fresh_sandbox_death_count`, `sandbox_death_companions`, `sandbox_death_log_tail`,
  `sandbox_death_choice`, `crash_prompt_choice` — MainComponent's prompt, minus its window).
- `editor.rs`'s macOS follow decisions (`SandboxWorker.cpp`'s `followLynx` poll): `lynx_front_window`
  (the parent's frontmost normal window) and `mac_follow_decision` (float while LYNX or the child is
  frontmost, else drop just above LYNX's window); the NSWorkspace/CGWindowList/objc glue is macOS-only.
- `parent.rs`'s `ProcessGroups` / `Retirements` — the round-190jg group registry (a plugin joins its
  group's live process; the key is `32|<group>` for a 32-bit plugin; ended entries are pruned;
  `sandboxProcessCount`) and the issue-#159 session retirements (`retireSession` on a named thread,
  `finishSandboxTeardowns` with its timeout, `sandboxTeardownsRunning`).

`ProcessLauncher` and `ExitWatch` (in `parent.rs`) are the only OS boundaries for the child process;
`Doorbells` is the one for the shared-memory signalling. Everything else the protocol needs is
portable.

## Deduplicated

- `src/bridge/Bridge32Main.cpp`'s portable helpers are already in `lynx-platform`'s `bridge` module
  (x87 control word, command-line tokenizing, `--scan-one` arguments, `BridgeMachine` /
  `BridgeMode` / `BridgeAction`). `lynx-bridge::bridge32_main` (aliased as `bridge`) re-exports them.
  The C++ TU's module now has the TU's name, so `scripts/coverage.sh` reports `src/bridge` 1/1. The matching
  `Bridge176aTests.inc` (PE machine, VST3 bundle folders, combined bits) is already covered by
  `lynx-platform` (`pearch`, `plugin_catalog`).
- `src/platform/HelperDock` is in `helper_dock` here (policy table, `for_args`, tokenizing, macOS
  activation policy). The same portable policy is also in `lynx-platform-b`; it is kept here because
  this crate must build on its own while that crate has an unrelated compile error.
  `HelperDock190urTests.inc`'s policy checks run here, plus the argument-order precedence, the exact
  sandbox prefix and the tokenizer's quote / escape edges.
- `lynx-engine-host` has no sandbox / bridge module, so nothing there was skipped.

## Tests

`cargo test -p lynx-bridge` → 222 passing. They cover:

- message: every value type, nested children, the exact JUCE bytes (bool / int / int64 / negative
  compressed int), C++ getter conversions, malformed input, depth limit;
- shared: C++ layout and size, transport round trip and flags, parameter queue order / bounds, the
  `LYNX_SANDBOX_LOG` trace file (tag, path, timestamped appends);
- channel / os_channel: kept signals (accumulated per side, the two sides independent), a waiting side
  woken, timeout and a negative timeout, the `Arc` handle forwarding every call (`childAttached`
  included), a real `/dev/shm` channel shared by parent and child handles (block contents and both
  doorbells), a missing channel;
- child: open reply and parameters, failed open, get / set state, unopened slot answers, close, hang,
  editor show / hide, crash / lost connection, command-line check (the C++ substring match), the
  block-size clamp at both ends and its default, a reopen replacing its slot (a failed one keeping
  it), a missing `slot` property as slot 0, unknown messages never answered, editor defaults and the
  per-slot flags, each reply's own sequence, and a modeled random message stream, and the slot's audio
  channel count from the opened plugin's in / out counts (at least stereo, at most 32);
- audio: one block's parameters / MIDI / timed changes / audio / output / latency, mode and reset, frame
  clamping, the audio loop;
- parent (fake pipe): sequence matching (a stale reply is ignored), timeout marks the process dead,
  connection loss wakes a request, `key` goes to the UI, block response / timeout, death propagation,
  `close` on session drop, slot on requests, the launcher boundary, watching the child,
  `create_sandboxed_plugin` (group join without a second child, a joined process adopting the reply's
  pid, the 32-bit bridge as its own group, the C++ error strings), session naming, and the death
  records (a group's crash vs one plugin's hang, `alone` after the other session ended, `closing`
  suppressing the record but not the wake-up), the message reader taking the pipe once, a dead
  process never signalling a block, the sequence wrapping like the C++ int, concurrent group starts
  creating one process, and the process controls without an exit watch;
- process (real child, `cat`): a message echoed through the pipe, the process watched to its exit, the
  launcher's incoming side, the worker launch spec;
- remote: the opened reply, parameter values / text, state ask / keep / set, a full block both ways,
  a missed block, bus layouts, the stand-in editor, and a session-owning proxy's queries; the
  processBlock edges: an empty block, the frame / channel clamp, MIDI and parameter indices out of
  range, a timed change's offset and index, the one-block mode / reset / parameter queue, an empty
  state, a dead session refusing the block, the extra buffer channels cleared only over the block's
  frames, and the parameter / channel-set edges (including JUCE's default step count and its
  `readDoubleValue` text parser: nan / inf, leading zeros, a second point, exponent edges);
- base64: RFC 4648 vectors and every byte;
- xml / plugin: element round trip, declaration / comments / CDATA, entities, hex / bool attributes
  with JUCE's exact value readers (`HexParser` skips non-hex characters, `getIntValue` is `atoi`, a
  bool is its first non-whitespace character), malformed XML, the JUCE attribute names, empty
  strings, the scan result, and the identifier string / duplicate rules (JUCE's `hashCode` suffix,
  unique or deprecated id, case-insensitive matching);
- entry: scan, plugin host success / failure, an incomplete `--scan-one`, the float-mode call; and the
  application lifecycle (`Bridge32Application`): `initialise` once, `shutdown` without it, the worker
  runner only for its command line (stopping on crash or a closed pipe), `start_worker`'s incoming-side
  boundary and launch error, the scan services' command-line gate and a failed result write;
- editor / death prompt: the macOS follow poll (float/normal/above-LYNX, front-window pick), fresh
  death counts, group companions, log tails, prompt-result choices, `canAlwaysRunSeparately`;
- plugin host: the format manager, the prepare rules, and `createRightInstance`'s shell retry (a
  wrong VST3 name created again with the wrong ones kept alive, three retries then the C++ error, a
  non-VST3 mismatch returned as-is, a failed retry propagated, a nameless instance accepted);
- bridge: the re-exported state machine.
- bridge32test (`Bridge32Test.cpp` over `TestBridge`): the fixed play head (137 BPM, playing, beat 8,
  3/4) the harness gives the first bridged instance, and the report's scan / open / render / automation
  / state / editor / crash steps, through the fake bridge and plugin.

## Remaining (adapters and other OS branches)

- The JUCE plugin host adapter (`AudioPluginInstance` over `SandboxPlugin`, `PluginHost`'s format
  manager, `Vst2Format` / `VST3PluginFormat`) and the real editor window / `RemoteEditor` widget.
- The bridge's `JUCEApplication` entry and the plugin scan behind `BridgeServices::scan`; the
  `--bridge32test` harness's real VST2 / JUCE side (`Bridge32Test.cpp`: its decidable steps and report
  are in `bridge32_test.rs`).
- The Windows and macOS branches of `os_channel`, `entry` and the process launch are `cfg`-gated and
  are not built on this Linux host; their OS calls are documented where they are.
- Applying the x87 control word around every plugin call on 32-bit x86 hardware, and the pidfd /
  kqueue / Windows process wait (here `ExitWatch` uses the child handle).
- The death alert prompt in LYNX's main window (the records themselves are written here) and the
  plugin proxy's JUCE parameter listeners.
