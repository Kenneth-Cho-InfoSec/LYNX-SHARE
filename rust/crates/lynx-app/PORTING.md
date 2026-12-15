# lynx-app porting notes

The application entry point: `src/Main.cpp` (`LynxApplication`) without the GUI.

## Ported

### Entry point (`src/lib.rs` + `src/main.rs`)

- file arguments and desktop-entry field codes (`src/core/ProjectSafety.cpp`:
  `isFileArgument`, `isDesktopFieldCode`, `fileArgumentPath`, `filesInCommandLine`'s token rule);
  the first file argument is the project (D#92: a project replaces the one before it);
- `--headless` / `--no-window`: import the project and print the summary
  (title, tempo, tracks, patterns, channels), then exit;
- no `--headless`: the normal GUI start, reported as an unsupported mode (the GUI is not ported);
- `--help` / `-h`, `--version` / `-V` (the C++ app exposes the version only through JUCE's
  application metadata, so these are CLI additions);
- `--offline` (and `LYNX_OFFLINE=1`), `--demo`, `--no-plugins`, `--lang`;
- `--test-mode` / `LYNX_TEST_MODE=1` and `--profile` / `LYNX_PROFILE_DIR`
  (`src/core/TestProfile.h`; the parsing itself is `lynx_platform::paths`);
- `--open-event-test <ms> <file>` (test mode only: the file the macOS "another instance" path
  would deliver) and the C++ entry's multiple-instances-allowed behaviour (no lock file);
- unknown flags are ignored, like the C++ entry's `args.contains (...)` checks.

### Sample paths (`project_safety`, `src/core/ProjectSafety.cpp` + `src/core/MissingFiles.cpp`)

- `referenced_samples` (every user sample once each, by path key, in project order: channel
  sample kinds, zones except FL Keys, stand-ins, freeze stems, the Video Player's video from its
  plugin state via `lynx-core-j`, Patcher graphs at any depth, video tracks, mixer effects and
  their branches), `package_plan` (each file -> `samples/<name>`, names uniquified
  case-insensitively), `resolve_project_samples` (relative paths are rooted at the project folder;
  missing files are searched in the folder, `samples`, `Samples`, `Audio`, `Audio/Recorded`),
  `apply_relocations` and `path_file_name` from `MissingFiles.cpp`, and `RECORDED_SUBFOLDER`;
- `files_in_command_line` now keeps a lone first token, matching the C++ (the macOS command-line
  string carries no program name).

### Native project (`project_file.rs`, `src/engine/ProjectFile.cpp`)

- the versioned JSON document: `format` (`lynx-project`, and the older `daw-project`),
  `version` (1), `savedBy`, and the "newer version" / "not a project" errors;
- root settings: tempo, meter, FL automation PPQ, swing, chance seed, channel groups,
  master pitch, main volume, current pattern, Play mode, loop points / loop off, project id;
- project info (title, author, genre, url, comments, show-on-open, created, work time);
- channels: name, instrument id, volume, pan, mute, mixer track, sample path, polyphony,
  colour, plugin state / controller state (base64), model parameters, engine revision,
  swing mix, group and the plugin reference (id, name, state, threading, MIDI ports, bend
  range, MPE);
- patterns: name, length, draft length, colour, loop / track-clip flags, the notes'
  compact `[start, length, channel, key, velocity, pan, fine pitch, muted, slide, porta]`,
  and held step-note indices (`heldNotes`);
- Playlist clips: `[pattern, track, start, length, offset, kind, channel/automation, fade in,
  fade out, gain, muted, sub-tick offset, pan, pitch, reversed, stretch]`;
- mixer tracks: name, volume, pan, mute, solo, colour, sends and the effect chain core
  (kind id for all `EffectKind`s, on, params, mix, engine revision, row, look, display view,
  lock, ARA, goal, sidechains, transient/sustain sends, raw state (base64), sample, preset,
  title, A/B parameters, plugin reference);
- channels' sampler and synth settings: level envelopes, filter, oscillator waves,
  filter/pitch modulation envelopes `[amount, attack, hold, decay, sustain, release(, shape)]`
  and the per-target LFOs `[target, amount, period, sync, shape, delay, attack, global(, seconds)]`;
- automation lanes: name, target `[kind, index, slot, param]`, points
  `[tick, value, tension(, mode)]`, target links with their formula and scale, tempo-marker
  flag, colour, rack slot, range and mute;
- arrangements: name, loop, markers (with their notes and key/scale data), sections
  `[start, length, name, colour, uid]` and chords; the current arrangement index;
- the groove pool: amount, and each groove's id, name, base, quantize, timing, random,
  velocity, length and points;
- VCAs and Mix snapshots (`vcas`, `mixSnapshots`) and the Soundfont-mod base flag
  (`sfModBase190he`);
- video: rate id, start timecode, rate-from-video, timecode ruler, burn-in, and each video
  track's name, mute, height, colour and clips;
- the ADR session: settings, current cue and each cue's takes (status names shared with
  `lynx-core::adr`);
- ARA documents `[plugin id, archive, archive id]`;
- session participants: `me`, and each participant's tag, name, colour, insert/row ranges
  and keep-full flag;
- window layout beside the Song (`windowLayout`, `windowPlaces`): `with_window_layout`,
  `window_layout_of`, `save_with_layout` / `load_with_layout`;
- `.lynxtrack` mixer-track states (`mixer_track_state_to_json` / `..._from_json`) and their
  application to a track (`apply_mixer_track_state`: the settings and effects, routing kept):
  the track's settings and effects without routing, input, mute or solo; a channel or effect
  slot as the bytes a DAWproject stores (`channel_state_bytes` / `..._from_state_bytes`,
  `effect_state_bytes` / `..._from_state_bytes`);
- exact-number remote snapshots: `to_json_exact` keeps every model digit while ordinary saves
  round their numbers (the C++ `exactNumbers`);
- channel zones, ARP, Misc core (echo, velocity/key tracking), the four synth spectra and FL
  channel / volume-envelope / FLM pad snapshots; layer settings, simple pads, ARA links,
  poly-edit state and warp points; effect branches (recursive), links and Patcher documents
  (nodes, cables, published parameters, surface controls, zones, MIDI ports); pattern events,
  auto notes, markers and channel loops; clip grid scenes/slots/clips with follow actions,
  mixer view and cue; playlist-track headers, performance settings, automation lanes and
  versions; modulators and their routes; initial values;
- channel Misc levels (`misc.levels` [pan, volume, ModX, ModY], written only when non-neutral,
  plus echo/velocity/key tracking inside the `misc` object; the port's earlier top-level
  `echo`/`miscTracking` members still read as a fallback);
- channel Patcher documents: a `patcher`/`dashboard` channel's `patcher` is written and read
  (`patcherFromVar`/`patcherToVar` shape alongside the port's own: nodes by `channel` presence =
  generator, else effect with the utility substitution for unknown kinds; parameter ports and MIDI
  ports deduplicated/sorted/in range; C++-layout wires clamped with the host/Surface drops and the
  gone-Surface-control erase, published `[node, param, name, curve...]`, Surface size/MIDI blocks;
  the port's own wire/published/surface layouts still read). `patcher_from_json_checked` is the
  strict loader: it refuses a RackDoc document with an explicit error until cable recompilation
  is ported (the plain loader keeps the saved nodes/wires, as before);
- Patcher bus heads (`busHeads`: bus, gain, optional head effect) and RackDoc documents
  (`rack`: kind, chains with zones/nodes/mixer/gate and drum pads+sends, returns, drum view,
  macros with mappings, shown/selector, variations, morph, children, view), written when a
  Patcher is in rack mode; node indices are validated against the Patcher nodes on load. The
  saved nodes/wires are kept as written (the C++ recompiles its cables from the RackDoc);
- clip grid in the C++ shape on load: entries carrying their slot fields with the clip in an
  array, and the cue as an object (`mode`/`out`/`outMode`/`volume`); the port's own slot list
  and array cue still read and write;
- deeper playlist versions: `lockedHeight`/`ownClips`/`versionArrangement` on the track, clip
  notes (`playlistClipNotes` rows by saved-list index for the main playlist and each version,
  `Clip.note` 1-based into `Song.clip_notes`), and the C++ root rows on load
  (`playlistTrackVersions` with the active version holding only its name, `playlistTrackLocks`,
  `playlistOwnClips`, `playlistTrackNotes`, and the array-form `playlistTracks` rows);
- the C++ channel objects (`samplerSettings` / `synthSettings`, written alongside the port's own
  `sampler`/`synth` and read after them): stretch method / FL stretch fields, loop key, baked pitch,
  warpModes (the 11-number `warpmodes` list), warp pairs, region, slices, the `filter` / `gainDb`
  sampler fields, the `precomputed` effects, loop override, content/load flags and the FL snapshot
  arrays; synth osc rows (4- or 6-number), `adsr`, `filter`, ladder/chorus/tremolo/vibrato read inside
  the filter block as in C++, spectrum strings, `bands`, sweep and the `fm` triple; plus the channel
  scalars `ghostHidden`, `zipped`, `soloLock`, `keyLabels`, `cut`/`cutOthersOnly`/`cutAtNoteEnd`,
  `keyRegion`, `receiveFrom`, `icon`, `editorScale` (clamped to 40..400), `flWrapperFlags`,
  `smartDisable`, `flOrigin`, `loopStarter`, `deactivated`, `uid`, and the pre-168l Mono/Porta fallback
  from the synth/sampler settings when `misc` carries neither;
- unknown members are skipped on load;
- `withProjectExtension` (`beat.v2` -> `beat.v2.lynx`), atomic `save` (temporary file,
  rename, read back) and `load`.
- `.lynx` is wired into the headless open path; the Song is projected onto the summary model.

### Diagnostics (`diagnostics.rs`)

- `--paths <file>`: the folders LYNX reads and writes (programs, settings, documents, cache,
  plugin folders, ffmpeg, profile override, test mode);
- `--packageinfo <file>`: the package identity report (`lynx_platform::package::package_report`
  with the state, folders, settings-folder check and a write probe).

### Remote control (`remote_control.rs`)

- the opt-in switch (`LYNX_CONTROL_ENABLED`, the saved `remote-control.txt`, `--demo`), the
  discovery path (`LYNX_CONTROL_DISCOVERY`, absolute, else
  `<settings>/control/connection.json`) and its rejection message, and the listener state.
- Boundary: `start` (the CLI's switch) still reports `Unavailable` — the headless import exits
  after printing its summary rather than serving. The serving itself is in `runtime`
  (`RemoteListener::serve` over a `SongHost`, publishing the discovery record).

### Hidden flags (`test_flags.rs`)

- the 366 `--...test` / `--...shot` flag strings extracted from `src/Main.cpp`, sorted for
  lookup; the parser records the first one and dispatch reports it as an unsupported mode
  (its action drives the GUI or the audio engine).

### Runtime services (`runtime.rs`)

- documented traits for the pieces around the entry point: `AudioDevice` (`HeadlessAudio` +
  `enumerate_audio_devices`: structured ALSA cards / PCM-playback/capture / MIDI / control
  nodes (`parse_alsa_cards`, `classify_snd_node`) and PipeWire/PulseAudio sockets on Linux,
  listed without opening any device), `PluginHost` (`HeadlessPlugins`), `RemoteControlHost`,
  `CrashGuard` (`HeadlessCrashGuard::install` installs `lynx-platform`'s real crash handlers +
  watchdog into a folder; the end-of-process text and own-frame symbolizing too),
  `UpdateInstaller` (`UpdatePlan` + `HeadlessUpdater`: validates setup/folder like
  `runApplyHelper`, writes its `result.txt` beside the setup, and fails honestly — the install
  itself is Windows-only), `LiveSession` (`LiveOptions::resolve` + `HeadlessLive::validate`/
  `plan_text`: name and project-file checks before the unsupported start).
- `RemoteListener`: a real loopback socket and `ServerState` from `lynx-engine-j`'s
  remote-control server, serving the `lynx-control/1` handshake and one request per connection
  (`serve`/`serve_one`) over `SongHost`, a `ControlHost` over an owned `Song` (edits commit as
  undo steps; playback/recording are flags — there is no audio engine). `generate_token` mints
  the credential; `publish_discovery` writes the `connection.json` record (protocol, host, port,
  pid, appVersion, token; `0600` on Unix, temp+rename) and `remove_discovery` takes it down.
  `NativeProject` implements its `ProjectDocument` codec with `to_json_exact` / `from_json`,
  and the document bytes/hash are reused.
- `--devices <file>` (legacy `--dispositivos`): writes the device report and ends with
  `result=unavailable`.
- Boundary: opening a device, hosting a plugin and running a live session need the GUI, the
  audio engine or the network; the update install is Windows installer/process work. Each is an
  explicit error naming why, never a silent success. The CLI does not serve remote requests
  (the headless import exits; serving is the library's `RemoteListener::serve`).

### Updater / live session flags

- `--apply-update <setup> <folder> <pid> [project]`: the arguments are read into the helper's
  state (`apply_helper_args`, the C++ `runApplyHelper` indexing) and the mode reports what it
  would have done.
- the live flags `--live-name`, `--live-relay`, `--live-chat`, `--live-follow`, `--live-resume`
  resolve into `LiveSessionState` (`LiveOptions::resolve`, the C++
  `MainComponent::startLiveFromCommandLine`): default name, relay, chat, follow, and resume
  clearing the project file and setting auto-accept.
- Boundary: installing an update is Windows installer/process work, and a live session needs the
  GUI, the audio engine and the network; both dispatch as explicit unsupported modes.

### Clip grid pure half (`clip_grid_component.rs`, `src/ui/ClipGridComponent.cpp`)

- drag descriptions and holds, the column map (take lanes / hidden tracks), cell geometry, hover and hint
  models, the slot / header / scene / live-scene / follow / scene-field menus, grid options and selection
  bookkeeping;
- scroll clamping and reveal-selection, the drop cell, the recording scene, cell/hover rectangles, the
  rectangle select's column clamp, `filesDropped`'s first free scene, and the scene tempo / time-signature
  field boxes and hits;
- the two looks' metrics (`LookMetric`, scene-column width) and the waiting launch's blink phase / pulse;
- the groove menu's "Add a groove" submenu (`addGrooveMenuItems`: the factory bank by folder, then
  "Import a groove file..."). The JUCE component itself is not ported.

### Formats

Project import through `lynx-formats`: `.lynx` (the subset above), `.flm`, `.flp`, `.als`,
`.dawproject`, `.blx`, `.lmms` / `.mmp` / `.mmpz`, `.mod` / `.xm` / `.s3m` / `.it`.

Tests: `cargo test -p lynx-app` -> 120 tests (argument parsing, help/version text, mode
dispatch, test profile/test mode, remote-control and event-test flags, hidden-flag recognition,
updater/live dispatch and live-session state, paths/package/device reports, `.lynx` core round
trip, sampler/synth/envelopes/LFOs, effects and sends, automation lanes, arrangements/sections/
markers/grooves, video/ADR/ARA/session, window layout, `.lynxtrack`, exact snapshots and
unknown-member tolerance, the C++ `samplerSettings`/`synthSettings` load and round trip, Patcher
documents and channel extras, the C++ channel Patcher load (clamps/drops, checked loader, round
trip), clip follow/mixer view and
playlist performance, pattern channel loops, remote listener state and document codec, save/load,
headless imports of an FLM project written by `flm_export::export_flm` and a native `.lynx`
project, import errors, RackDoc/bus-head/Misc-level round trips, the C++ playlist-version and
clip-note rows, the C++ clip-grid shape, ALSA enumeration parsers, a real remote-control
handshake + status over the loopback socket with its discovery record, crash-handler install
into a temp folder, and the updater's result file; the sample-path package plan / resolve and
the C++ command-line file cases from `tests/SafetyTests118.inc`; the clip-grid geometry, scroll/reveal,
cell rectangles, scene fields, look metrics/pulse, menus (incl. Add-a-groove) and selection).

## Remaining

- The GUI: `MainComponent`, the main window, splash, dialogs, the theme and everything else
  `src/ui` drives.
- `ProjectFile.cpp` members still outside the subset: clip-grid follow edge fields (not present in
  `lynx-core`'s model yet). Rack documents are stored but not recompiled into cables on load (the
  saved wires are kept; `patcher_from_json_checked` reports that boundary as an explicit error).
- Serving remote-control requests from the CLI (library serving over `SongHost` is there; the
  headless import exits instead of serving), the real audio device, plugin formats, update
  installation (Windows-only), live-session networking, and the actions behind the hidden
  test/shot flags.
- The real MSIX identity query and package migration are Windows-only; `--paths` reports the
  ported platform folders rather than FL Studio installations.
